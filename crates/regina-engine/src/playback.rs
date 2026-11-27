//! Oynatma saati ve ses iş parçacığı.
//!
//! Oynatma sırasında ana saat ses çıkışıdır: cihaza teslim edilen örnek sayısı ve bildirilen
//! gecikmeden konum hesaplanır; video karesi bu konuma göre seçilir. Ses cihazı yoksa duvar
//! saati kullanılır.

use parking_lot::Mutex;
use regina_audio::{AudioOutput, Mixer, PcmSource};
use regina_core::{Project, Time};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Tamponda tutulacak ön miksaj süresi.
const LEAD: Duration = Duration::from_millis(120);
const CHUNK_FRAMES: usize = 512;

struct State {
    playing: bool,
    /// Oynatmanın başladığı timeline zamanı.
    start: Time,
    /// O anda cihazın çaldığı kare sayısı.
    base_frames: u64,
    /// Duvar saati yedeği.
    started_at: Instant,
    /// Sıradaki miks konumu.
    mix_pos: Time,
    project: Arc<Project>,
    /// Scrub önizlemesi: bu zamana kadar kısa ses çal.
    scrub_until: Option<Instant>,
    generation: u64,
    /// Oynatma hızı (JKL shuttle). 1 dışındaki hızlarda ses çalınmaz, saat duvar saatidir.
    rate: f64,
}

/// Track / bus / ana çıkış tepe seviyeleri (mikser paneli için).
pub type SharedLevels = Arc<Mutex<std::collections::HashMap<u64, (f32, f32)>>>;

pub struct Playback {
    state: Arc<Mutex<State>>,
    levels: SharedLevels,
    output: Arc<Mutex<Option<AudioOutput>>>,
    alive: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    sample_rate: u32,
    has_device: bool,
}

impl Playback {
    /// `audio` false ise ses cihazı hiç açılmaz (testler, sessiz mod); saat duvar saatidir.
    pub fn new(
        project: Arc<Project>,
        sources: Arc<dyn PcmSource + Send + Sync>,
        audio: bool,
    ) -> Self {
        let output = if !audio {
            None
        } else {
            match AudioOutput::open() {
                Ok(o) => Some(o),
                Err(e) => {
                    tracing::warn!("ses çıkışı açılamadı, sessiz modda devam: {e}");
                    None
                }
            }
        };
        let sample_rate = output.as_ref().map(|o| o.sample_rate()).unwrap_or(48_000);
        let has_device = output.is_some();
        let state = Arc::new(Mutex::new(State {
            playing: false,
            start: Time::ZERO,
            base_frames: 0,
            started_at: Instant::now(),
            mix_pos: Time::ZERO,
            project,
            scrub_until: None,
            generation: 0,
            rate: 1.0,
        }));
        let output = Arc::new(Mutex::new(output));
        let alive = Arc::new(AtomicBool::new(true));
        let levels: SharedLevels = Arc::default();
        let thread = {
            let state = state.clone();
            let output = output.clone();
            let alive = alive.clone();
            let levels = levels.clone();
            std::thread::Builder::new()
                .name("regina-audio".into())
                .spawn(move || audio_thread(state, output, sources, alive, sample_rate, levels))
                .ok()
        };
        Playback { state, levels, output, alive, thread, sample_rate, has_device }
    }

    pub fn has_device(&self) -> bool {
        self.has_device
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn device_name(&self) -> Option<String> {
        self.output.lock().as_ref().map(|o| o.device_name().to_string())
    }

    pub fn set_project(&self, project: Arc<Project>) {
        self.state.lock().project = project;
    }

    pub fn is_playing(&self) -> bool {
        self.state.lock().playing
    }

    pub fn play(&self, at: Time) {
        self.play_at_rate(at, 1.0);
    }

    /// Belirli hızda oynatır (negatif: geri). 1 dışındaki hızlar sessizdir.
    pub fn play_at_rate(&self, at: Time, rate: f64) {
        let base = self.reset_output();
        let mut s = self.state.lock();
        s.rate = if rate.abs() < 1e-3 { 1.0 } else { rate };
        s.playing = true;
        s.start = at;
        s.mix_pos = at;
        s.base_frames = base;
        s.started_at = Instant::now();
        s.scrub_until = None;
        s.generation += 1;
    }

    pub fn pause(&self) {
        let pos = self.position();
        let mut s = self.state.lock();
        if s.playing {
            s.playing = false;
            s.start = pos;
            s.rate = 1.0;
            s.generation += 1;
        }
        drop(s);
        self.reset_output();
    }

    /// Oynatma sırasında konum değiştirme.
    pub fn seek(&self, at: Time) {
        let playing = self.is_playing();
        if playing {
            let rate = self.rate();
            self.play_at_rate(at, rate);
        } else {
            self.state.lock().start = at;
        }
    }

    /// Duraklatılmışken kısa bir ses parçası çalar (scrub sesi).
    pub fn scrub(&self, at: Time) {
        if self.is_playing() || !self.has_device {
            return;
        }
        let base = self.reset_output();
        let mut s = self.state.lock();
        s.mix_pos = at;
        s.start = at;
        s.base_frames = base;
        s.scrub_until = Some(Instant::now() + Duration::from_millis(70));
        s.generation += 1;
    }

    fn reset_output(&self) -> u64 {
        let out = self.output.lock();
        match out.as_ref() {
            Some(o) => {
                o.flush();
                o.frames_played()
            }
            None => 0,
        }
    }

    /// Geçerli oynatma hızı.
    pub fn rate(&self) -> f64 {
        self.state.lock().rate
    }

    /// Şu anki oynatma konumu.
    pub fn position(&self) -> Time {
        let s = self.state.lock();
        if !s.playing {
            return s.start;
        }
        if (s.rate - 1.0).abs() > 1e-6 {
            let secs = s.started_at.elapsed().as_secs_f64() * s.rate;
            return (s.start + Time::from_seconds(secs)).max(Time::ZERO);
        }
        let out = self.output.lock();
        match out.as_ref() {
            Some(o) => {
                let played = o.frames_played().saturating_sub(s.base_frames) as f64;
                let secs = (played / o.sample_rate() as f64 - o.latency_secs()).max(0.0);
                s.start + Time::from_seconds(secs)
            }
            None => s.start + Time::from_seconds(s.started_at.elapsed().as_secs_f64()),
        }
    }

    /// Son çalınan bloğun track / bus seviyeleri.
    pub fn track_levels(&self) -> std::collections::HashMap<u64, (f32, f32)> {
        if !self.is_playing() {
            return Default::default();
        }
        self.levels.lock().clone()
    }

    /// Çıkış seviye metresi (tepe L, R).
    pub fn meter(&self) -> (f32, f32) {
        let out = self.output.lock();
        match out.as_ref() {
            Some(o) => {
                let sh = o.shared();
                (
                    f32::from_bits(sh.peak_l.load(Ordering::Relaxed)),
                    f32::from_bits(sh.peak_r.load(Ordering::Relaxed)),
                )
            }
            None => (0.0, 0.0),
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn audio_thread(
    state: Arc<Mutex<State>>,
    output: Arc<Mutex<Option<AudioOutput>>>,
    sources: Arc<dyn PcmSource + Send + Sync>,
    alive: Arc<AtomicBool>,
    rate: u32,
    levels: SharedLevels,
) {
    let mut mixer = Mixer::new();
    let mut buf = vec![0f32; CHUNK_FRAMES * 2];
    let mut last_gen = u64::MAX;
    let mut fade_in = false;
    let lead_frames = (LEAD.as_secs_f64() * rate as f64) as usize;
    while alive.load(Ordering::SeqCst) {
        let (active, project, pos, generation) = {
            let mut s = state.lock();
            let scrubbing = s.scrub_until.is_some_and(|t| Instant::now() < t);
            if !scrubbing {
                s.scrub_until = None;
            }
            let normal = (s.rate - 1.0).abs() < 1e-6;
            ((s.playing && normal) || scrubbing, s.project.clone(), s.mix_pos, s.generation)
        };
        if generation != last_gen {
            mixer.reset();
            last_gen = generation;
            fade_in = true;
        }
        if !active {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let mut out = output.lock();
        let Some(o) = out.as_mut() else {
            drop(out);
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        if o.queued_frames() >= lead_frames || o.free_frames() < CHUNK_FRAMES {
            drop(out);
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        mixer.mix(&project, sources.as_ref(), pos, &mut buf, rate);
        {
            let mut lv = levels.lock();
            lv.clone_from(&mixer.levels);
        }
        if fade_in {
            // Başlangıçta tık sesi olmaması için ~5 ms'lik yumuşak giriş
            let n = 256.min(buf.len() / 2);
            for i in 0..n {
                let g = i as f32 / n as f32;
                buf[i * 2] *= g;
                buf[i * 2 + 1] *= g;
            }
            fade_in = false;
        }
        let pushed = o.push(&buf);
        drop(out);
        let mut s = state.lock();
        if s.generation == generation {
            s.mix_pos = pos + Time::from_samples(pushed as i64, rate);
        }
    }
}
