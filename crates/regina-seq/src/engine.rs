//! Gerçek zamanlı motor.
//!
//! [`Engine`] ses iş parçacığında (cpal geri çağrısında) yaşar; arayüz [`EngineHandle`] ile
//! kilitsiz halka tamponlar (rtrb) üzerinden konuşur:
//!
//! - arayüz → motor: yeni grafik, çal / durdur / konumlan / kayıt,
//! - motor → arayüz: eski grafikler (arayüz iş parçacığında atılır; ses iş parçacığı bellek
//!   bırakmaz), kayıt blokları.
//!
//! Konum, çalma durumu, işlemci yükü ve kayıt taşmaları atomiklerle paylaşılır.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use regina_core::EffectId;

use crate::graph::{BuildOpts, Graph, InputBuf, MAX_BLOCK, Meters, PluginFactory};
use crate::instruments::{TimedEv, parse_midi};
use crate::model::{Session, Source, SourceId, TrackId};

/// Arayüzden motora.
pub enum Msg {
    Graph(Box<Graph>),
    Play,
    Stop,
    Locate(i64),
    Record(bool),
    /// Sayımlı kayıt: `start`tan çalmaya başlar (eksi olabilir), kayıt `rec_at`ta başlar.
    RecordFrom {
        start: i64,
        rec_at: i64,
    },
    /// Kayda hazır enstrüman kanalı yokken canlı MIDI'nin gittiği kanal.
    MidiTarget(Option<TrackId>),
}

/// Ham MIDI iletisi (3 bayt; kısa iletilerde fazlası sıfır).
pub type RawMidi = [u8; 3];

/// Kaydedilen MIDI olayı: zaman çizelgesi konumu ve ileti.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecMidi {
    pub pos: i64,
    pub msg: RawMidi,
}

/// Paylaşılan durum.
#[derive(Default)]
pub struct Shared {
    pub pos: AtomicI64,
    pub playing: AtomicBool,
    pub recording: AtomicBool,
    /// Son geri çağrının işleme süresi / ses süresi (f32 bitleri).
    pub load: AtomicU32,
    /// Giriş verisi yetişmeyen bloklar.
    pub input_underruns: AtomicU64,
    /// Kayıt tamponu dolduğu için düşen kare.
    pub rec_overflow: AtomicU64,
    /// Grafiğin çıkış gecikmesi (kare).
    pub latency: AtomicU32,
}

/// Kaydedilen blok: konum ve kare sayısı (örnekler ayrı halkada, bütün giriş kanalları).
#[derive(Clone, Copy, Debug)]
pub struct RecBlock {
    pub pos: i64,
    pub frames: u32,
}

/// Ses iş parçacığı tarafı.
pub struct Engine {
    graph: Option<Box<Graph>>,
    rx: rtrb::Consumer<Msg>,
    trash: rtrb::Producer<Box<Graph>>,
    shared: Arc<Shared>,
    pos: i64,
    playing: bool,
    recording: bool,
    input: Option<rtrb::Consumer<f32>>,
    in_channels: usize,
    in_buf: Vec<f32>,
    rec_samples: rtrb::Producer<f32>,
    rec_blocks: rtrb::Producer<RecBlock>,
    /// Canlı MIDI girişi (MIDI aygıtı iş parçacığı yazar).
    midi_in: rtrb::Consumer<RawMidi>,
    rec_midi: rtrb::Producer<RecMidi>,
    midi_target: Option<TrackId>,
    /// Sayımlı kayıtta kaydın başladığı konum (öncesi yalnız tık).
    rec_from: i64,
    /// Metronom çıkışa karışsın mı (çevrimdışıda kapalı).
    pub click: bool,
}

impl Engine {
    fn drain(&mut self) {
        while let Ok(m) = self.rx.pop() {
            match m {
                Msg::Graph(mut g) => {
                    if let Some(old) = self.graph.as_mut() {
                        g.adopt(old);
                    }
                    g.midi_target = self.midi_target;
                    self.shared.latency.store(g.latency, Ordering::Relaxed);
                    if let Some(old) = self.graph.replace(g) {
                        // Doluysa ses iş parçacığında atılır (olmamalı: kapasite geniş)
                        let _ = self.trash.push(old);
                    }
                }
                Msg::Play => self.playing = true,
                Msg::Stop => {
                    self.playing = false;
                    self.recording = false;
                    self.rec_from = i64::MIN;
                }
                Msg::Locate(p) => {
                    self.pos = p.max(0);
                    if let Some(g) = &mut self.graph {
                        g.reset();
                    }
                }
                Msg::Record(on) => {
                    self.recording = on;
                    if !on {
                        self.rec_from = i64::MIN;
                    }
                }
                Msg::RecordFrom { start, rec_at } => {
                    self.pos = start;
                    self.rec_from = rec_at;
                    self.recording = true;
                    self.playing = true;
                    if let Some(g) = &mut self.graph {
                        g.reset();
                    }
                }
                Msg::MidiTarget(t) => {
                    self.midi_target = t;
                    if let Some(g) = &mut self.graph {
                        g.midi_target = t;
                    }
                }
            }
        }
        self.shared.playing.store(self.playing, Ordering::Relaxed);
        self.shared.recording.store(self.recording, Ordering::Relaxed);
    }

    /// Girişten `n` kare okur (yetişmezse sıfır).
    fn read_input(&mut self, n: usize) -> bool {
        let ch = self.in_channels;
        let Some(cons) = &mut self.input else { return false };
        if ch == 0 {
            return false;
        }
        let want = n * ch;
        // Gecikme birikmesin: çok veri biriktiyse eskileri at
        let excess = cons.slots().saturating_sub(want * 8);
        if excess > 0
            && let Ok(c) = cons.read_chunk(excess - excess % ch)
        {
            c.commit_all();
        }
        let have = cons.slots().min(want);
        let have = have - have % ch;
        if let Ok(c) = cons.read_chunk(have) {
            let (a, b) = c.as_slices();
            self.in_buf[..a.len()].copy_from_slice(a);
            self.in_buf[a.len()..a.len() + b.len()].copy_from_slice(b);
            c.commit_all();
        }
        if have < want {
            self.in_buf[have..want].fill(0.0);
            self.shared.input_underruns.fetch_add(1, Ordering::Relaxed);
        }
        true
    }

    /// `out` stereo iç içe; istenen her uzunlukta çalışır.
    pub fn process(&mut self, out: &mut [f32]) {
        self.drain();
        // Canlı MIDI: bu geri çağrının ilk blokunun başına
        let rec_on = self.recording && self.playing && self.pos >= self.rec_from;
        let mut k = 0;
        while k < 256 {
            let Ok(m) = self.midi_in.pop() else { break };
            k += 1;
            if let (Some(ev), Some(g)) = (parse_midi(m), self.graph.as_mut()) {
                g.push_live(TimedEv { frame: 0, ev });
            }
            if rec_on && self.rec_midi.push(RecMidi { pos: self.pos, msg: m }).is_err() {
                self.shared.rec_overflow.fetch_add(1, Ordering::Relaxed);
            }
        }
        let total = out.len() / 2;
        let mut done = 0;
        while done < total {
            let mut n = (total - done).min(MAX_BLOCK);
            let (loop_r, punch_r) = match &self.graph {
                Some(g) => (g.loop_range, g.punch_range),
                None => (None, None),
            };
            if self.playing {
                let mut cut = |edge: i64| {
                    if self.pos < edge && self.pos + n as i64 > edge {
                        n = (edge - self.pos) as usize;
                    }
                };
                if let Some((_, b)) = loop_r {
                    cut(b);
                }
                if self.recording
                    && let Some((a, b)) = punch_r
                {
                    cut(a);
                    cut(b);
                }
            }
            let has_input = self.read_input(n);
            let block = &mut out[done * 2..(done + n) * 2];
            match &mut self.graph {
                Some(g) => {
                    g.force_click = self.recording && self.pos < self.rec_from;
                    let inp = has_input.then(|| InputBuf {
                        channels: self.in_channels,
                        data: &self.in_buf[..n * self.in_channels],
                    });
                    g.process(block, self.pos, self.playing, inp.as_ref(), self.click);
                }
                None => block.fill(0.0),
            }
            // Kayıt
            if self.recording && self.playing && has_input && self.pos >= self.rec_from {
                let inside = punch_r.is_none_or(|(a, b)| self.pos >= a && self.pos < b);
                if inside {
                    let need = n * self.in_channels;
                    if self.rec_samples.slots() >= need && self.rec_blocks.slots() >= 1 {
                        if let Ok(mut c) = self.rec_samples.write_chunk_uninit(need) {
                            let (a, b) = c.as_mut_slices();
                            let src = &self.in_buf[..need];
                            for (d, s) in a.iter_mut().chain(b.iter_mut()).zip(src) {
                                d.write(*s);
                            }
                            // SAFETY: bütün yuvalar yazıldı.
                            unsafe { c.commit_all() };
                        }
                        let _ = self.rec_blocks.push(RecBlock { pos: self.pos, frames: n as u32 });
                    } else {
                        self.shared.rec_overflow.fetch_add(n as u64, Ordering::Relaxed);
                    }
                }
            }
            if self.playing {
                let started = self.pos;
                self.pos += n as i64;
                if let Some((a, b)) = loop_r
                    && started < b
                    && self.pos >= b
                {
                    self.pos = a;
                }
            }
            done += n;
        }
        self.shared.pos.store(self.pos, Ordering::Relaxed);
    }

    pub fn position(&self) -> i64 {
        self.pos
    }

    pub fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }
}

/// Bir kaydın kesintisiz parçası (döngüde her tur ayrı take).
#[derive(Clone, Debug, Default)]
pub struct RecTake {
    pub start: i64,
    /// İç içe, `channels` kanal.
    pub data: Vec<f32>,
}

#[derive(Default)]
struct RecState {
    takes: Vec<RecTake>,
    next: Option<i64>,
    midi: Vec<RecMidi>,
}

/// Kayıt halkalarını arka planda boşaltan iş parçacığı.
struct Collector {
    state: Arc<Mutex<RecState>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Collector {
    fn start(
        mut samples: rtrb::Consumer<f32>,
        mut blocks: rtrb::Consumer<RecBlock>,
        mut midi: rtrb::Consumer<RecMidi>,
        channels: usize,
    ) -> Self {
        let state = Arc::new(Mutex::new(RecState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (state.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("regina-seq-rec".into())
            .spawn(move || {
                let ch = channels.max(1);
                let mut tmp = Vec::new();
                loop {
                    let done = sp.load(Ordering::Relaxed);
                    while let Ok(b) = blocks.pop() {
                        let need = b.frames as usize * ch;
                        tmp.clear();
                        while tmp.len() < need {
                            let k = samples.slots().min(need - tmp.len());
                            if k == 0 {
                                std::thread::sleep(std::time::Duration::from_millis(1));
                                continue;
                            }
                            if let Ok(c) = samples.read_chunk(k) {
                                let (x, y) = c.as_slices();
                                tmp.extend_from_slice(x);
                                tmp.extend_from_slice(y);
                                c.commit_all();
                            }
                        }
                        if let Ok(mut g) = st.lock() {
                            let cont = g.next == Some(b.pos);
                            if !cont || g.takes.is_empty() {
                                g.takes.push(RecTake { start: b.pos, data: Vec::new() });
                            }
                            if let Some(t) = g.takes.last_mut() {
                                t.data.extend_from_slice(&tmp);
                            }
                            g.next = Some(b.pos + b.frames as i64);
                        }
                    }
                    if !midi.is_empty()
                        && let Ok(mut g) = st.lock()
                    {
                        while let Ok(m) = midi.pop() {
                            g.midi.push(m);
                        }
                    }
                    if done {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            })
            .ok();
        Collector { state, stop, thread }
    }
}

impl Drop for Collector {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Arayüz tarafı.
pub struct EngineHandle {
    tx: rtrb::Producer<Msg>,
    trash: rtrb::Consumer<Box<Graph>>,
    pub shared: Arc<Shared>,
    pub meters: Option<Arc<Meters>>,
    live: HashMap<EffectId, u32>,
    pub rate: u32,
    pub in_channels: usize,
    stamp: Option<u64>,
    collector: Collector,
    stretch_cache: HashMap<(SourceId, u64), Arc<Source>>,
    /// Son grafiğin kayda hazır kanalları.
    pub armed: Vec<(TrackId, usize, bool)>,
    /// Son grafiğin kayda hazır enstrüman kanalları.
    pub armed_midi: Vec<TrackId>,
    pub cycles: usize,
    /// Canlı MIDI girişi (MIDI aygıtı geri çağrısı yazar).
    pub midi_tx: Arc<Mutex<rtrb::Producer<RawMidi>>>,
    live_inst: HashMap<EffectId, u64>,
}

/// Motor çifti: `input` cihaz girişinin halkası (yoksa kayıt / izleme yok).
pub fn pair(
    rate: u32,
    input: Option<rtrb::Consumer<f32>>,
    in_channels: usize,
) -> (EngineHandle, Engine) {
    let (tx, rx) = rtrb::RingBuffer::new(256);
    let (trash_tx, trash_rx) = rtrb::RingBuffer::new(256);
    let shared = Arc::new(Shared::default());
    let ch = if input.is_some() { in_channels.max(1) } else { 0 };
    // ~20 sn kayıt tamponu (arka plan iş parçacığı sürekli boşaltır)
    let (rs_tx, rs_rx) = rtrb::RingBuffer::new((rate as usize * ch.max(1) * 20).max(MAX_BLOCK * 8));
    let (rb_tx, rb_rx) = rtrb::RingBuffer::new(16_384);
    let (mi_tx, mi_rx) = rtrb::RingBuffer::new(1024);
    let (rm_tx, rm_rx) = rtrb::RingBuffer::new(16_384);
    let engine = Engine {
        graph: None,
        rx,
        trash: trash_tx,
        shared: shared.clone(),
        pos: 0,
        playing: false,
        recording: false,
        input,
        in_channels: ch,
        in_buf: vec![0.0; MAX_BLOCK * ch.max(1)],
        rec_samples: rs_tx,
        rec_blocks: rb_tx,
        midi_in: mi_rx,
        rec_midi: rm_tx,
        midi_target: None,
        rec_from: i64::MIN,
        click: true,
    };
    let handle = EngineHandle {
        tx,
        trash: trash_rx,
        shared,
        meters: None,
        live: HashMap::new(),
        rate,
        in_channels: ch,
        stamp: None,
        collector: Collector::start(rs_rx, rb_rx, rm_rx, ch),
        stretch_cache: HashMap::new(),
        armed: Vec::new(),
        armed_midi: Vec::new(),
        cycles: 0,
        midi_tx: Arc::new(Mutex::new(mi_tx)),
        live_inst: HashMap::new(),
    };
    (handle, engine)
}

/// Esnetilmiş kaynak (perde korunur; signalsmith-stretch).
pub fn stretch_source(src: &Source, ratio: f64, rate: u32) -> Source {
    let ratio = ratio.clamp(0.25, 4.0);
    let chans = src
        .channels
        .iter()
        .map(|c| {
            let v = c.to_vec();
            regina_wave::samples::Samples::from_vec(stretch_vec(&v, ratio, rate))
        })
        .collect();
    Source { id: src.id, name: src.name.clone(), path: src.path.clone(), channels: chans }
}

fn stretch_vec(v: &[f32], ratio: f64, rate: u32) -> Vec<f32> {
    let out_len = (v.len() as f64 * ratio).round() as usize;
    if v.is_empty() || out_len == 0 {
        return Vec::new();
    }
    let mut st = signalsmith_stretch::Stretch::preset_default(1, rate);
    let mut out = vec![0.0f32; out_len];
    st.exact(v, &mut out);
    out
}

impl EngineHandle {
    fn send(&mut self, m: Msg) {
        if self.tx.push(m).is_err() {
            tracing::warn!("motor mesaj kuyruğu dolu");
        }
    }

    /// Oturum değiştiyse (`stamp` farklıysa) grafiği yeniden derleyip gönderir.
    pub fn update(&mut self, s: &Session, stamp: u64, plugins: Option<&PluginFactory>) {
        self.collect();
        if self.stamp == Some(stamp) {
            return;
        }
        self.stamp = Some(stamp);
        self.rebuild(s, plugins);
    }

    /// Grafiği koşulsuz derler.
    pub fn rebuild(&mut self, s: &Session, plugins: Option<&PluginFactory>) {
        let rate = self.rate;
        // Esnetme önbelleği: kullanılmayanlar atılır
        let mut wanted: HashSet<(SourceId, u64)> = HashSet::new();
        for t in &s.tracks {
            for c in &t.clips {
                if (c.stretch - 1.0).abs() > 1e-6 {
                    let key = (c.source, c.stretch.to_bits());
                    wanted.insert(key);
                    if !self.stretch_cache.contains_key(&key)
                        && let Some(src) = s.sources.get(c.source)
                    {
                        let st = Arc::new(stretch_source(src, c.stretch, rate));
                        self.stretch_cache.insert(key, st);
                    }
                }
            }
        }
        self.stretch_cache.retain(|k, _| wanted.contains(k));
        let cache = &self.stretch_cache;
        let stretched = |src: &Arc<Source>, ratio: f64| -> Arc<Source> {
            cache.get(&(src.id, ratio.to_bits())).cloned().unwrap_or_else(|| src.clone())
        };
        let mut opts = BuildOpts::new(rate, &self.live);
        opts.plugins = plugins;
        opts.stretched = Some(&stretched);
        opts.monitor_inputs = self.in_channels > 0;
        opts.live_inst = Some(&self.live_inst);
        let g = Graph::build(s, &opts);
        self.live = g.insert_ids.iter().copied().collect();
        self.live_inst = g.inst_sigs.iter().copied().collect();
        self.meters = Some(g.meters.clone());
        self.armed = g.armed.clone();
        self.armed_midi = g.armed_midi.clone();
        self.cycles = g.cycles;
        self.send(Msg::Graph(Box::new(g)));
    }

    /// Ses iş parçacığından dönen eski grafikleri atar.
    pub fn collect(&mut self) {
        while let Ok(g) = self.trash.pop() {
            drop(g);
        }
    }

    pub fn play(&mut self) {
        self.send(Msg::Play);
    }

    pub fn stop(&mut self) {
        self.send(Msg::Stop);
    }

    pub fn locate(&mut self, pos: i64) {
        self.send(Msg::Locate(pos));
        self.shared.pos.store(pos.max(0), Ordering::Relaxed);
    }

    pub fn record(&mut self, on: bool) {
        if on {
            self.take_recording();
            self.take_midi();
        }
        self.send(Msg::Record(on));
    }

    /// Sayımlı kayıt: `start`tan çalar, kayıt `rec_at`ta başlar.
    pub fn record_from(&mut self, start: i64, rec_at: i64) {
        self.take_recording();
        self.take_midi();
        self.send(Msg::RecordFrom { start, rec_at });
        self.shared.pos.store(start, Ordering::Relaxed);
    }

    /// Canlı MIDI'nin gideceği kanal (kayda hazır enstrüman kanalı yokken).
    pub fn set_midi_target(&mut self, t: Option<TrackId>) {
        self.send(Msg::MidiTarget(t));
    }

    /// Canlı MIDI iletisi gönderir (ekran klavyesi, test).
    pub fn send_midi(&self, m: RawMidi) {
        if let Ok(mut tx) = self.midi_tx.lock() {
            let _ = tx.push(m);
        }
    }

    /// Kaydedilen MIDI olaylarını alır ve sıfırlar.
    pub fn take_midi(&mut self) -> Vec<RecMidi> {
        match self.collector.state.lock() {
            Ok(mut g) => std::mem::take(&mut g.midi),
            Err(_) => Vec::new(),
        }
    }

    pub fn position(&self) -> i64 {
        self.shared.pos.load(Ordering::Relaxed)
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn is_recording(&self) -> bool {
        self.shared.recording.load(Ordering::Relaxed)
    }

    pub fn load(&self) -> f32 {
        f32::from_bits(self.shared.load.load(Ordering::Relaxed))
    }

    pub fn latency(&self) -> u32 {
        self.shared.latency.load(Ordering::Relaxed)
    }

    /// Kanal tepe ölçümü (son okumadan beri); `None` = master.
    pub fn meter(&self, id: Option<TrackId>) -> [f32; 2] {
        self.meters.as_ref().map(|m| m.take(id)).unwrap_or([0.0; 2])
    }

    /// Kaydedilenleri alır ve sıfırlar.
    pub fn take_recording(&mut self) -> Vec<RecTake> {
        match self.collector.state.lock() {
            Ok(mut g) => {
                g.next = None;
                std::mem::take(&mut g.takes)
            }
            Err(_) => Vec::new(),
        }
    }

    /// Kayıt sürüyorken kaydedilen süre (kare).
    pub fn recorded_frames(&self) -> i64 {
        let ch = self.in_channels.max(1);
        self.collector
            .state
            .lock()
            .map(|g| g.takes.iter().map(|t| (t.data.len() / ch) as i64).sum())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, Track, TrackKind};

    fn session_with_tone(frames: usize) -> Session {
        let mut s = Session::new("t", 48_000);
        let data: Vec<f32> = (0..frames).map(|i| ((i as f32) * 0.05).sin() * 0.5).collect();
        let src = Source::from_interleaved("ton", 1, &data);
        let mut t = Track::new("A", TrackKind::Audio);
        t.clips.push(Clip::new(&src, 100));
        s.sources.insert(src);
        s.tracks.push(t);
        s
    }

    #[test]
    fn engine_plays_loops_and_swaps_graphs() {
        let mut s = session_with_tone(2000);
        let (mut h, mut e) = pair(48_000, None, 0);
        e.click = false;
        h.update(&s, 1, None);
        let mut out = vec![0.0f32; 2 * 256];
        e.process(&mut out);
        assert!(out.iter().all(|v| *v == 0.0), "dururken sessiz");
        h.play();
        e.process(&mut out);
        assert_eq!(e.position(), 256);
        // Klip 100. karede başlar
        assert_eq!(out[2 * 99], 0.0);
        assert!(out[2 * 150].abs() > 0.0);
        // Döngü: 300..400
        s.loop_range = Some((300, 400));
        s.loop_on = true;
        h.update(&s, 2, None);
        e.process(&mut out);
        // 256→400 (144 kare), 300→400 (100), 300→312 (12)
        assert_eq!(e.position(), 312);
        h.stop();
        e.process(&mut out);
        assert!(!h.is_playing());
        h.collect();
    }
}
