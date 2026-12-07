//! Ses düzenleyicisinin oynatıcısı.
//!
//! Ayrı bir besleme iş parçacığı belgenin anlık görüntüsünden (parçalar paylaşıldığı için ucuz)
//! okur, efekt rafını belge hızında canlı uygular (ön dinleme), cihaz hızına doğrusal
//! aradeğerlemeyle çevirir ve çıkışın halka tamponuna yazar. Ses geri çağrısının kendisi
//! (regina-audio) bellek ayırmaz; besleme iş parçacığı tamponlarını yeniden kullanır.
//! Testlerde ses cihazı açılmaz: oynatma durumu yalnız taklit edilir.

use regina_core::AudioEffect;
use regina_wave::WaveDoc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};

/// Oynatma isteği.
pub struct PlayRequest {
    pub doc: WaveDoc,
    pub from: usize,
    pub to: usize,
    pub looped: bool,
    pub rack: Vec<AudioEffect>,
}

enum Cmd {
    Play(Box<PlayRequest>),
    Rack(Vec<AudioEffect>),
    Stop,
    Quit,
}

#[derive(Default)]
pub struct PlayerShared {
    pub playing: AtomicBool,
    /// Duyulan kare (belge hızında).
    pub pos: AtomicU64,
    pub peak: [AtomicU32; 2],
    pub error: Mutex<Option<String>>,
}

#[derive(Default)]
pub struct WavePlayer {
    pub shared: Arc<PlayerShared>,
    tx: Option<mpsc::Sender<Cmd>>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Oynatılan belgenin sekmesi (uid).
    pub tab: Option<u64>,
}

impl Drop for WavePlayer {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Cmd::Quit);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl WavePlayer {
    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn position(&self) -> usize {
        self.shared.pos.load(Ordering::Relaxed) as usize
    }

    pub fn peaks(&self) -> [f32; 2] {
        [
            f32::from_bits(self.shared.peak[0].load(Ordering::Relaxed)),
            f32::from_bits(self.shared.peak[1].load(Ordering::Relaxed)),
        ]
    }

    pub fn take_error(&self) -> Option<String> {
        self.shared.error.lock().ok().and_then(|mut e| e.take())
    }

    pub fn play(&mut self, tab: u64, req: PlayRequest) {
        self.tab = Some(tab);
        self.shared.pos.store(req.from as u64, Ordering::Relaxed);
        self.shared.playing.store(true, Ordering::Relaxed);
        if cfg!(test) {
            return;
        }
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel();
            let shared = self.shared.clone();
            self.thread = std::thread::Builder::new()
                .name("regina-wave-player".into())
                .spawn(move || feeder(rx, shared))
                .ok();
            self.tx = Some(tx);
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Play(Box::new(req)));
        }
    }

    /// Çalarken efekt rafını günceller (canlı ön dinleme).
    pub fn set_rack(&self, rack: Vec<AudioEffect>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Rack(rack));
        }
    }

    pub fn stop(&mut self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Stop);
        }
    }
}

struct State {
    req: PlayRequest,
    bank: regina_audio::dsp::DspBank,
    /// Sıradaki okunacak kaynak karesi.
    src_next: usize,
    /// İşlenmiş kaynak (stereo iç içe, belge hızında) ve kesirli okuma konumu.
    src: Vec<f32>,
    frac: f64,
    /// Tüketilen kaynak kare sayısı (döngüden bağımsız, artan).
    consumed: f64,
    /// Kaynak bitti (döngüsüzde son kare okundu).
    ended: bool,
    out: Vec<f32>,
}

fn feeder(rx: mpsc::Receiver<Cmd>, shared: Arc<PlayerShared>) {
    let mut output: Option<regina_audio::AudioOutput> = None;
    let mut st: Option<State> = None;
    loop {
        let wait = if st.is_some() { 4 } else { 200 };
        match rx.recv_timeout(std::time::Duration::from_millis(wait)) {
            Ok(Cmd::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Cmd::Stop) => {
                st = None;
                if let Some(o) = &output {
                    o.flush();
                }
                shared.playing.store(false, Ordering::Relaxed);
            }
            Ok(Cmd::Play(req)) => {
                if output.is_none() {
                    match regina_audio::AudioOutput::open() {
                        Ok(o) => output = Some(o),
                        Err(e) => {
                            if let Ok(mut g) = shared.error.lock() {
                                *g = Some(e);
                            }
                            shared.playing.store(false, Ordering::Relaxed);
                            continue;
                        }
                    }
                }
                if let Some(o) = &output {
                    o.flush();
                }
                let from = req.from;
                st = Some(State {
                    req: *req,
                    bank: regina_audio::dsp::DspBank::with_plugins(Box::new(
                        regina_audio::clap::ClapProcessor::default(),
                    )),
                    src_next: from,
                    src: Vec::with_capacity(8192),
                    frac: 0.0,
                    consumed: 0.0,
                    ended: false,
                    out: Vec::with_capacity(16384),
                });
            }
            Ok(Cmd::Rack(rack)) => {
                if let Some(s) = st.as_mut() {
                    s.req.rack = rack;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let (Some(s), Some(o)) = (st.as_mut(), output.as_mut()) else { continue };
        if !shared.playing.load(Ordering::Relaxed) {
            st = None;
            o.flush();
            continue;
        }
        let dev_rate = o.sample_rate() as f64;
        let step = s.req.doc.sample_rate as f64 / dev_rate;
        // ~150 ms ileride tut
        let target = (dev_rate * 0.15) as usize;
        let queued = o.queued_frames();
        let want = target.saturating_sub(queued).min(o.free_frames());
        if want > 0 {
            fill(s, want, step);
            let n = o.push(&s.out);
            let mut pk = [0.0f32; 2];
            for f in s.out[..n * 2].chunks_exact(2) {
                pk[0] = pk[0].max(f[0].abs());
                pk[1] = pk[1].max(f[1].abs());
            }
            shared.peak[0].store(pk[0].to_bits(), Ordering::Relaxed);
            shared.peak[1].store(pk[1].to_bits(), Ordering::Relaxed);
        }
        // Duyulan konum
        let len = s.req.to.saturating_sub(s.req.from).max(1) as f64;
        let heard = (s.consumed - o.queued_frames() as f64 * step).max(0.0);
        let pos = if s.req.looped {
            s.req.from as f64 + heard % len
        } else {
            (s.req.from as f64 + heard).min(s.req.to as f64)
        };
        shared.pos.store(pos as u64, Ordering::Relaxed);
        if s.ended && !s.req.looped && heard >= len {
            shared.playing.store(false, Ordering::Relaxed);
            st = None;
        }
    }
}

/// `want` cihaz karesi üretir (`s.out`, stereo iç içe).
fn fill(s: &mut State, want: usize, step: f64) {
    s.out.clear();
    // Gereken kaynak kare sayısı (+2 aradeğerleme payı)
    let need = (s.frac + want as f64 * step).ceil() as usize + 2;
    while s.src.len() / 2 < need && !(s.ended && s.src_next >= s.req.to) {
        let block = 1024usize;
        let doc = &s.req.doc;
        let end = (s.src_next + block).min(s.req.to.min(doc.frames()));
        if end <= s.src_next {
            if s.req.looped && s.req.to > s.req.from {
                s.src_next = s.req.from;
                continue;
            }
            s.ended = true;
            // Sona sessizlik ekle: kalan aradeğerleme payı için
            s.src.extend_from_slice(&[0.0; 8]);
            break;
        }
        let l = doc.channels[0].read(s.src_next, end);
        let r =
            if doc.channel_count() > 1 { doc.channels[1].read(s.src_next, end) } else { l.clone() };
        let start = s.src.len();
        for (a, b) in l.iter().zip(&r) {
            s.src.push(*a);
            s.src.push(*b);
        }
        if !s.req.rack.is_empty() {
            let rate = doc.sample_rate;
            s.bank.process(&s.req.rack, &mut s.src[start..], rate);
        }
        s.src_next = end;
    }
    let avail = s.src.len() / 2;
    for _ in 0..want {
        let i = s.frac.floor() as usize;
        if i + 1 >= avail {
            break;
        }
        let t = (s.frac - i as f64) as f32;
        let (l0, r0) = (s.src[i * 2], s.src[i * 2 + 1]);
        let (l1, r1) = (s.src[i * 2 + 2], s.src[i * 2 + 3]);
        s.out.push(l0 + (l1 - l0) * t);
        s.out.push(r0 + (r1 - r0) * t);
        s.frac += step;
    }
    // Tüketilen kareleri at
    let drop = (s.frac.floor() as usize).min(avail.saturating_sub(1));
    if drop > 0 {
        s.src.drain(..drop * 2);
        s.frac -= drop as f64;
        s.consumed += drop as f64;
    }
}
