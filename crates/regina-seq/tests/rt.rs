//! Gerçek zamanlı yol testleri: bellek ayırmama, gecikme telafisi (PDC), yan zincir.

use regina_core::AudioEffect;
use regina_seq::Session;
use regina_seq::command::{Ctx, SeqCommand, apply_all, apply_all_with};
use regina_seq::engine;
use regina_seq::graph::{InsertProc, PluginFactory};
use regina_seq::model::Source;
use regina_seq::render::{RenderOpts, bounce};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

// ---------------------------------------------------------------------------
// Ayırma sayan ayırıcı (yalnız işaretli iş parçacığında sayar)
// ---------------------------------------------------------------------------

struct Counting;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static WATCH: Cell<bool> = const { Cell::new(false) };
}

fn watching() -> bool {
    WATCH.try_with(|w| w.get()).unwrap_or(false)
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if watching() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: sistem ayırıcısına aynen iletilir.
        unsafe { System.alloc(l) }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if watching() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: sistem ayırıcısına aynen iletilir.
        unsafe { System.dealloc(p, l) }
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if watching() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: sistem ayırıcısına aynen iletilir.
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn counted<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCS.load(Ordering::Relaxed);
    WATCH.with(|w| w.set(true));
    let r = f();
    WATCH.with(|w| w.set(false));
    (r, ALLOCS.load(Ordering::Relaxed) - before)
}

fn cmds(j: &str) -> Vec<SeqCommand> {
    serde_json::from_str(j).expect("komutlar")
}

fn noise(frames: usize, ch: usize, seed: u32) -> Source {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    let data: Vec<f32> = (0..frames * ch)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 - 0.5) * 0.6
        })
        .collect();
    Source::from_interleaved("gürültü", ch, &data)
}

/// Gecikmeli sahte eklenti: sinyali `lat` kare geciktirir ve bunu bildirir.
struct DelayPlugin {
    buf: Vec<f32>,
    pos: usize,
    lat: u32,
}

impl InsertProc for DelayPlugin {
    fn process(&mut self, _e: &AudioEffect, buf: &mut [f32], _k: Option<&[f32]>, _r: u32) {
        let len = self.buf.len();
        if len == 0 {
            return;
        }
        for s in buf.iter_mut() {
            std::mem::swap(&mut self.buf[self.pos], s);
            self.pos = (self.pos + 1) % len;
        }
    }

    fn latency(&self) -> u32 {
        self.lat
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
    }
}

fn delay_factory(e: &AudioEffect, _rate: u32) -> Option<Box<dyn InsertProc>> {
    let lat = e.params.get("latency").copied().unwrap_or(0.0) as u32;
    Some(Box::new(DelayPlugin { buf: vec![0.0; lat as usize * 2], pos: 0, lat }))
}

/// Her yerleşik efekt, yan zincir, gönderimler, klasör, otomasyon, metronom, döngü, kayıt.
fn busy_session() -> Session {
    let mut s = Session::new("yoğun", 48_000);
    let a = s.sources.insert(noise(48_000 * 3, 2, 1));
    let b = s.sources.insert(noise(48_000 * 3, 1, 2));
    let c = s.sources.insert(noise(48_000 * 3, 2, 3));
    let j = format!(
        r#"[{{"op":"add_track","name":"Davul"}},
            {{"op":"add_track","name":"Bas"}},
            {{"op":"add_track","kind":"folder","name":"Grup"}},
            {{"op":"add_track","name":"Vokal","parent":"Grup"}},
            {{"op":"add_track","kind":"bus","name":"Yankı"}},
            {{"op":"add_clip","source":"{a}","track":"Davul","at":0}},
            {{"op":"add_clip","source":"{b}","track":"Bas","at":0.3}},
            {{"op":"add_clip","source":"{c}","track":"Vokal","at":0.1}},
            {{"op":"add_clip","source":"{c}","track":"Vokal","at":2.0}},
                        {{"op":"add_insert","track":"Davul","effect":"eq"}},
            {{"op":"add_insert","track":"Davul","effect":"gate"}},
            {{"op":"add_insert","track":"Bas","effect":"compressor","sidechain":"Davul"}},
            {{"op":"add_insert","track":"Vokal","effect":"de_esser"}},
            {{"op":"add_insert","track":"Vokal","effect":"hum_removal"}},
            {{"op":"add_insert","track":"Vokal","effect":"spectral_denoise"}},
            {{"op":"add_insert","track":"Grup","effect":"compressor"}},
            {{"op":"add_insert","track":"Yankı","effect":"reverb"}},
            {{"op":"add_insert","track":"master","effect":"limiter"}},
            {{"op":"add_send","track":"Vokal","target":"Yankı","level_db":-8}},
            {{"op":"add_send","track":"Davul","target":"Yankı","level_db":-12,"pre_fader":true}},
            {{"op":"add_automation","track":"Vokal","target":"volume","points":[[0,-20],[1.5,0],[2.5,-6]]}},
            {{"op":"add_automation","track":"Davul","target":"pan","points":[[0,-1],[3,1]]}},
            {{"op":"add_automation","track":"Bas","target":"mute","points":[{{"at":1.0,"value":1,"step":true}},{{"at":1.2,"value":0,"step":true}}]}},
            {{"op":"add_automation","track":"Vokal","target":{{"send":"Yankı"}},"points":[[0,-30],[3,0]]}},
            {{"op":"add_automation","track":"Yankı","target":{{"insert":"reverb","param":"mix"}},"points":[[0,0.1],[3,0.6]]}},
            {{"op":"add_automation","track":"master","target":"volume","points":[[0,-1],[3,-3]]}},
            {{"op":"set_tempo","bpm":128}},
            {{"op":"set_tempo","bpm":90,"at":{{"bar":3}},"num":3}},
            {{"op":"set_metronome","on":true}},
            {{"op":"set_loop","start":0.5,"end":1.7}},
            {{"op":"set_punch","start":0.6,"end":1.2}},
            {{"op":"set_track","track":"Bas","patch":{{"arm":true,"input":{{"channel":0,"stereo":true}}}}}}]"#
    );
    apply_all(&mut s, &cmds(&j)).expect("oturum");
    let v = s.tracks.iter_mut().find(|t| t.name == "Vokal").expect("vokal");
    let c = &mut v.clips[1];
    c.fade_in = 9600;
    c.fade_out = 14_400;
    c.gain_db = -3.0;
    s
}

#[test]
fn realtime_process_never_allocates() {
    let mut s = busy_session();
    let (mut prod, cons) = rtrb::RingBuffer::<f32>::new(48_000 * 2);
    let (mut h, mut e) = engine::pair(48_000, Some(cons), 2);
    h.update(&s, 1, None);
    h.play();
    h.record(true);
    let mut out = vec![0.0f32; 2 * 480];
    let mut total = 0;
    let feed = vec![0.1f32; 480 * 2];
    for round in 0..60 {
        // Giriş cihazı gibi besle
        let _ = prod.write_chunk_uninit(feed.len()).map(|mut c| {
            let (a, b) = c.as_mut_slices();
            for (d, v) in a.iter_mut().chain(b.iter_mut()).zip(&feed) {
                d.write(*v);
            }
            // SAFETY: bütün yuvalar yazıldı.
            unsafe { c.commit_all() };
        });
        // Arada düzenleme: yeni grafik ses iş parçacığına gider (devralma)
        if round % 15 == 7 {
            s.tracks[0].ch.volume_db -= 1.0;
            h.update(&s, 100 + round, None);
        }
        if round == 40 {
            h.locate(12_000);
        }
        // Ayrı blok boyları (döngü / punch sınırları blok içine düşer)
        let n = [480usize, 128, 333, 64][round as usize % 4];
        let ((), a) = counted(|| e.process(&mut out[..n * 2]));
        total += a;
        assert!(out[..n * 2].iter().all(|v| v.is_finite()));
        h.collect();
    }
    assert_eq!(total, 0, "ses iş parçacığı {total} kez bellek ayırdı");
    assert!(e.position() > 0);
    h.stop();
    e.process(&mut out);
    h.collect();
}

#[test]
fn plugin_latency_is_compensated() {
    let mut s = Session::new("pdc", 48_000);
    let imp: Vec<f32> = (0..1000).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
    let src = s.sources.insert(Source::from_interleaved("darbe", 1, &imp));
    let f: &PluginFactory = &delay_factory;
    let ctx = Ctx { plugins: Some(f) };
    apply_all_with(
        &mut s,
        &cmds(&format!(
            r#"[{{"op":"add_track","name":"A"}},
                {{"op":"add_track","name":"B"}},
                {{"op":"add_track","kind":"bus","name":"Bus"}},
                {{"op":"add_clip","source":"{src}","track":"A","at":{{"sample":500}}}},
                {{"op":"add_clip","source":"{src}","track":"B","at":{{"sample":500}}}},
                {{"op":"add_insert","track":"A","effect":"plugin","plugin":{{"path":"sahte"}},"params":{{"latency":100}}}},
                {{"op":"set_track","track":"B","patch":{{"output":"Bus"}}}},
                {{"op":"add_insert","track":"Bus","effect":"plugin","plugin":{{"path":"sahte"}},"params":{{"latency":37}}}},
                {{"op":"add_insert","track":"master","effect":"plugin","plugin":{{"path":"sahte"}},"params":{{"latency":11}}}}]"#
        )),
        &ctx,
    )
    .expect("oturum");
    let opts = RenderOpts { plugins: Some(f), ..Default::default() };
    let doc = bounce(&s, Some((0, 2000)), &opts).expect("bounce");
    let l = doc.channels[0].to_vec();
    // İki darbe aynı karede (500) toplanır: gecikmeler (100 / 37 + 11) telafi edildi
    let peak = l
        .iter()
        .enumerate()
        .fold((0, 0.0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m });
    assert_eq!(peak.0, 500, "darbe {} karesinde", peak.0);
    let both = l[500];
    let nonzero = l.iter().filter(|v| v.abs() > 1e-6).count();
    assert_eq!(nonzero, 1, "darbeler ayrı karelere düştü");
    assert!(both > 0.9, "{both}");
    // Motor gecikmeyi bildirir
    let (mut h, mut e) = engine::pair(48_000, None, 0);
    h.update(&s, 1, Some(f));
    let mut out = vec![0.0f32; 64];
    e.process(&mut out);
    assert_eq!(h.latency(), 111);
    // Yeniden derlemede örnekler devralınır, gecikme bilgisi kaybolmaz
    let mut s2 = s.clone();
    s2.tracks[0].ch.volume_db = -1.0;
    h.update(&s2, 2, Some(f));
    e.process(&mut out);
    assert_eq!(h.latency(), 111);
    h.collect();
}

#[test]
fn sidechain_ducks_the_keyed_track() {
    let mut s = Session::new("sc", 48_000);
    let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.03).sin() * 0.25).collect();
    let pad = s.sources.insert(Source::from_interleaved("ped", 1, &tone));
    let kick: Vec<f32> = (0..12_000).map(|i| (i as f32 * 0.01).sin() * 0.9).collect();
    let k = s.sources.insert(Source::from_interleaved("davul", 1, &kick));
    apply_all(
        &mut s,
        &cmds(&format!(
            r#"[{{"op":"add_track","name":"Ped"}},
                {{"op":"add_track","name":"Davul"}},
                {{"op":"add_clip","source":"{pad}","track":"Ped","at":0}},
                {{"op":"add_clip","source":"{k}","track":"Davul","at":0.5}},
                {{"op":"set_track","track":"Davul","patch":{{"mute":true}}}},
                {{"op":"add_insert","track":"Ped","effect":"compressor","sidechain":"Davul",
                  "params":{{"threshold":-30,"ratio":20,"attack":0.5,"release":50}}}}]"#
        )),
    )
    .expect("oturum");
    let doc = bounce(&s, Some((0, 48_000)), &RenderOpts::default()).expect("bounce");
    let l = doc.channels[0].to_vec();
    let rms =
        |a: usize, b: usize| (l[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32).sqrt();
    let quiet = rms(4_000, 20_000);
    let ducked = rms(26_000, 34_000);
    // Davul susturulmuş olsa da anahtar sinyali işler; ped davul sırasında kısılır
    assert!(ducked < quiet * 0.5, "kısılma yok: {quiet} → {ducked}");
    // Yan zincir kaldırılınca kısılma olmaz
    apply_all(
        &mut s,
        &cmds(r#"[{"op":"set_insert","track":"Ped","insert":"1","patch":{"sidechain":""}}]"#),
    )
    .expect("kaldır");
    let doc = bounce(&s, Some((0, 48_000)), &RenderOpts::default()).expect("bounce");
    let l2 = doc.channels[0].to_vec();
    let rms2 =
        |a: usize, b: usize| (l2[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32).sqrt();
    // Anahtarsız kompresör pedin kendisini dinler: davul sırasında ek kısılma olmaz
    let (x, y) = (rms2(4_000, 20_000), rms2(26_000, 34_000));
    assert!(y > x * 0.8 && y < x * 1.25, "{x} → {y}");
}
