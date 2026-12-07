//! Gerçek zamanlı işleme grafiği.
//!
//! [`Graph::build`] oturumu arayüz iş parçacığında düz bir işleme planına derler: kanallar sinyal
//! sırasına göre dizilir (kaynak, gittiği bus'tan önce), bütün tamponlar ve efekt durumları
//! önceden ayrılır. [`Graph::process`] ses iş parçacığında çalışır ve **bellek ayırmaz**.
//!
//! - Eklenti gecikmesi telafisi (PDC): her kanalın çıkış gecikmesi hesaplanır; bir hedefe giden
//!   her bağlantı (çıkış ya da gönderim) hedefin en geç girdisine eşitlenecek kadar gecikme
//!   hattından geçer.
//! - Yeni grafik geldiğinde eklenti / efekt durumları eskisinden devralınır
//!   ([`Graph::adopt`]); yankı kuyrukları ve eklenti örnekleri düzenlemede kesilmez.

use regina_audio::dsp::DspBank;
use regina_core::{AudioEffect, AudioEffectKind, EffectId};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::instruments::{InstrumentProc, NoteEv, TimedEv, create_builtin, sort_events};
use crate::model::{
    AutoMode, AutoPoint, AutoTarget, Clip, FadeShape, Instrument, InstrumentKind, Output, Pattern,
    Session, Source, TrackId, TrackKind, db_gain, value_at,
};
use crate::tempo::TempoMap;

/// Ses iş parçacığında bir seferde işlenen en çok kare.
pub const MAX_BLOCK: usize = 512;
/// Kazanç yumuşatma adımı (kare).
const SEG: usize = 32;

/// Insert işleyicisi (yerleşik efekt ya da eklenti örneği).
pub trait InsertProc: Send {
    /// `buf` stereo iç içe; `key` yan zincir sinyali (aynı uzunlukta).
    fn process(&mut self, effect: &AudioEffect, buf: &mut [f32], key: Option<&[f32]>, rate: u32);
    /// Gecikme (kare).
    fn latency(&self) -> u32 {
        0
    }
    fn reset(&mut self) {}
    /// Enstrüman eklentisi: `events` nota olaylarıyla `buf`a işler (efektlerde olaylar yok
    /// sayılır).
    fn process_notes(
        &mut self,
        effect: &AudioEffect,
        events: &[TimedEv],
        buf: &mut [f32],
        rate: u32,
    ) {
        let _ = events;
        self.process(effect, buf, None, rate);
    }
}

/// Eklenti enstrümanı: eklenti örneğini nota olaylarıyla çalıştırır.
struct PluginInstrument {
    proc: Box<dyn InsertProc>,
    rate: u32,
}

impl InstrumentProc for PluginInstrument {
    fn process(
        &mut self,
        _inst: &Instrument,
        fx: Option<&AudioEffect>,
        events: &[TimedEv],
        out: &mut [f32],
    ) {
        if let Some(fx) = fx {
            self.proc.process_notes(fx, events, out, self.rate);
        }
    }

    fn latency(&self) -> u32 {
        self.proc.latency()
    }
}

/// Eklenti enstrümanının efekt tanımı (eklenti fabrikası ve parametre olayları için).
pub fn instrument_effect(inst: &Instrument) -> AudioEffect {
    let mut fx = AudioEffect::new(AudioEffectKind::Plugin);
    fx.id = inst.id;
    fx.params = inst.params.clone();
    fx.plugin = inst.plugin.clone();
    fx
}

/// Enstrümanın işleyici imzası: tür, bölgeler ya da eklenti değişince yeni işleyici gerekir.
pub fn instrument_sig(inst: &Instrument) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}|{:?}|{:?}", inst.kind, inst.zones, inst.plugin).hash(&mut h);
    h.finish()
}

/// Enstrüman işleyicisi oluşturur (ana iş parçacığı); eklenti açılamazsa `None`.
pub fn create_instrument(
    inst: &Instrument,
    s: &Session,
    rate: u32,
    plugins: Option<&PluginFactory>,
) -> Option<Box<dyn InstrumentProc>> {
    if inst.kind == InstrumentKind::Plugin {
        let fx = instrument_effect(inst);
        let proc = plugins.and_then(|f| f(&fx, rate))?;
        return Some(Box::new(PluginInstrument { proc, rate }));
    }
    create_builtin(inst, &s.sources, rate)
}

/// Yerleşik efekt: tek efektlik [`DspBank`].
pub struct BuiltinProc {
    bank: DspBank,
}

impl BuiltinProc {
    /// Durumu ses iş parçacığına gitmeden önce oluşturur.
    pub fn new(effect: &AudioEffect, rate: u32) -> Self {
        let mut bank = DspBank::default();
        bank.process(std::slice::from_ref(effect), &mut [], rate);
        BuiltinProc { bank }
    }
}

impl InsertProc for BuiltinProc {
    fn process(&mut self, effect: &AudioEffect, buf: &mut [f32], key: Option<&[f32]>, rate: u32) {
        self.bank.process_keyed(std::slice::from_ref(effect), buf, key, rate);
    }

    // `reset` yok: `DspBank::reset` durumları silip yeniden ayırır (ses iş parçacığında
    // olmaz); konum değişince yankı / dinamik kuyrukları doğal olarak söner.
}

/// Eklenti örneği oluşturucu (uygulama CLAP / VST3 barındırıcısını verir).
pub type PluginFactory = dyn Fn(&AudioEffect, u32) -> Option<Box<dyn InsertProc>> + Sync;

/// Efekt için işleyici; eklenti açılamazsa `None` (atlanır).
pub fn create_proc(
    effect: &AudioEffect,
    rate: u32,
    plugins: Option<&PluginFactory>,
) -> Option<Box<dyn InsertProc>> {
    if effect.kind == AudioEffectKind::Plugin {
        plugins.and_then(|f| f(effect, rate))
    } else {
        Some(Box::new(BuiltinProc::new(effect, rate)))
    }
}

/// Grafiği derleme ayarları.
pub struct BuildOpts<'a> {
    pub rate: u32,
    /// Ses iş parçacığında örneği yaşayan insert'ler: yeni işleyici oluşturulmaz, eskisinden
    /// devralınır.
    pub live: &'a HashMap<EffectId, u32>,
    pub plugins: Option<&'a PluginFactory>,
    /// Esnetilmiş kaynak (klip oranına göre); `None` ise esnetme yok sayılır.
    pub stretched: Option<&'a dyn Fn(&Arc<Source>, f64) -> Arc<Source>>,
    /// Yalnız bu kanal (stem / dondurma); diğerleri susar.
    pub only: Option<TrackId>,
    /// Dondurma: kanalın fader öncesi sinyali master'a doğrudan, master işlenmeden.
    pub freeze: bool,
    /// Master insert'lerini atla (master'sız stem).
    pub bypass_master: bool,
    /// Kayda hazır kanalların girişleri (izleme).
    pub monitor_inputs: bool,
    /// Ses iş parçacığında yaşayan enstrümanlar ve imzaları: aynı imzada yeni işleyici
    /// oluşturulmaz, eskisinden devralınır.
    pub live_inst: Option<&'a HashMap<EffectId, u64>>,
}

impl<'a> BuildOpts<'a> {
    pub fn new(rate: u32, live: &'a HashMap<EffectId, u32>) -> Self {
        BuildOpts {
            rate,
            live,
            plugins: None,
            stretched: None,
            only: None,
            freeze: false,
            bypass_master: false,
            monitor_inputs: true,
            live_inst: None,
        }
    }
}

struct GClip {
    data: Arc<Source>,
    start: i64,
    end: i64,
    /// `start` anındaki kaynak karesi.
    src0: i64,
    gain: f32,
    fade_in: i64,
    fade_out: i64,
    fin: FadeShape,
    fout: FadeShape,
}

struct GInsert {
    id: EffectId,
    effect: AudioEffect,
    /// Yan zincir kaynağı (grafikteki kanal sırası).
    key: Option<usize>,
    proc: Option<Box<dyn InsertProc>>,
    /// Bildirilen gecikme (devralınan işleyicide derleme anındaki değer).
    latency: u32,
}

enum AutoKind {
    Volume,
    Pan,
    Mute,
    /// Hedef listesindeki gönderim.
    Send(usize),
    /// Insert sırası ve parametre anahtarı.
    Param(usize, String),
    /// Enstrüman parametresi.
    Inst(String),
}

struct GAuto {
    kind: AutoKind,
    points: Vec<AutoPoint>,
}

#[derive(Clone, Copy, PartialEq)]
enum Dest {
    Track(usize),
    Master,
}

/// Stereo gecikme hattı.
struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    fn new(frames: usize) -> Self {
        Delay { buf: vec![0.0; frames * 2], pos: 0 }
    }

    fn frames(&self) -> usize {
        self.buf.len() / 2
    }

    /// `io` yerinde gecikir.
    fn run(&mut self, io: &mut [f32]) {
        if self.buf.is_empty() {
            return;
        }
        let len = self.buf.len();
        for s in io.iter_mut() {
            std::mem::swap(&mut self.buf[self.pos], s);
            self.pos += 1;
            if self.pos == len {
                self.pos = 0;
            }
        }
    }
}

struct GDest {
    to: Dest,
    /// Kanalın gönderim listesindeki sırası (otomasyon için); çıkış bağlantısında `None`.
    send: Option<usize>,
    gain_db: f32,
    /// Fader öncesi.
    pre: bool,
    mute: bool,
    delay: Delay,
}

/// Kanal ölçerleri (son okumadan beri tepe; f32 bitleri).
pub struct Meters {
    pub ids: Vec<TrackId>,
    pub peaks: Vec<[AtomicU32; 2]>,
    pub master: [AtomicU32; 2],
}

impl Meters {
    fn new(ids: Vec<TrackId>) -> Self {
        let peaks = ids.iter().map(|_| [AtomicU32::new(0), AtomicU32::new(0)]).collect();
        Meters { ids, peaks, master: [AtomicU32::new(0), AtomicU32::new(0)] }
    }

    /// Tepeyi okur ve sıfırlar.
    pub fn take(&self, id: Option<TrackId>) -> [f32; 2] {
        let p = match id {
            None => &self.master,
            Some(id) => match self.ids.iter().position(|i| *i == id) {
                Some(i) => &self.peaks[i],
                None => return [0.0; 2],
            },
        };
        [
            f32::from_bits(p[0].swap(0, Ordering::Relaxed)),
            f32::from_bits(p[1].swap(0, Ordering::Relaxed)),
        ]
    }
}

fn store_peak(cell: &[AtomicU32; 2], buf: &[f32]) {
    let (mut l, mut r) = (0f32, 0f32);
    for f in buf.chunks_exact(2) {
        l = l.max(f[0].abs());
        r = r.max(f[1].abs());
    }
    // Pozitif f32'lerin bit sırası sayı sırasıyla aynı
    cell[0].fetch_max(l.to_bits(), Ordering::Relaxed);
    cell[1].fetch_max(r.to_bits(), Ordering::Relaxed);
}

/// Zamanlanmış nota (zaman çizelgesi karesi).
#[derive(Clone, Copy)]
struct GNote {
    start: i64,
    end: i64,
    key: u8,
    vel: u8,
}

/// Grafikteki enstrüman.
struct GInst {
    id: EffectId,
    sig: u64,
    inst: Instrument,
    /// Eklenti enstrümanının efekt tanımı.
    fx: Option<AudioEffect>,
    proc: Option<Box<dyn InstrumentProc>>,
    latency: u32,
}

/// Blok başına en çok olay.
const MAX_EVENTS: usize = 1024;

struct GTrack {
    id: TrackId,
    clips: Vec<GClip>,
    inst: Option<GInst>,
    /// Başlangıca göre sıralı notalar.
    notes: Vec<GNote>,
    /// Bitişe göre sıralı (bitiş, nota).
    offs: Vec<(i64, u8)>,
    /// Konuma göre sıralı (konum, cc, değer).
    ccs: Vec<(i64, u8, u8)>,
    /// Nota verisinin imzası (devralmada değiştiyse çalan notalar yenilenir).
    notes_sig: u64,
    events: Vec<TimedEv>,
    /// Kesintisiz çalmada sıradaki blokun konumu.
    next_pos: i64,
    was_playing: bool,
    /// Canlı MIDI girişini alır (kayda hazır ya da izlemede).
    live_in: bool,
    /// İzlenen giriş: (ilk kanal, stereo).
    input: Option<(usize, bool)>,
    inserts: Vec<GInsert>,
    vol_db: f32,
    pan: f32,
    mute: bool,
    phase: bool,
    autos: Vec<GAuto>,
    dests: Vec<GDest>,
    buf: Vec<f32>,
    /// Başka kanalların yan zinciri için fader sonrası kopya.
    key_buf: Vec<f32>,
    is_key: bool,
    /// Yumuşatılmış kazanç (L, R).
    gain: [f32; 2],
}

/// Giriş tamponu (iç içe, `channels` kanal).
pub struct InputBuf<'a> {
    pub channels: usize,
    pub data: &'a [f32],
}

/// Metronom tıkı.
struct Click {
    remaining: usize,
    phase: f32,
    freq: f32,
    amp: f32,
}

/// Derlenmiş grafik.
pub struct Graph {
    pub rate: u32,
    tracks: Vec<GTrack>,
    master: GTrack,
    pub meters: Arc<Meters>,
    tmp_l: Vec<f32>,
    tmp_r: Vec<f32>,
    scratch: Vec<f32>,
    /// Toplam çıkış gecikmesi (kare).
    pub latency: u32,
    pub loop_range: Option<(i64, i64)>,
    pub punch_range: Option<(i64, i64)>,
    pub metronome: bool,
    tempo: TempoMap,
    click: Click,
    /// Grafikteki insert'ler ve gecikmeleri (devralma ve sonraki derlemenin PDC'si için).
    pub insert_ids: Vec<(EffectId, u32)>,
    /// Kayda hazır kanallar: (kimlik, giriş kanalı, stereo).
    pub armed: Vec<(TrackId, usize, bool)>,
    /// Kayda hazır enstrüman kanalları (MIDI kaydı).
    pub armed_midi: Vec<TrackId>,
    /// Grafikteki enstrümanlar ve imzaları (sonraki derlemede devralma için).
    pub inst_sigs: Vec<(EffectId, u64)>,
    /// Bu blokun canlı MIDI olayları (motor doldurur, `process` boşaltır).
    live: Vec<TimedEv>,
    /// Hiçbir enstrüman kanalı kayda hazır / izlemede değilse canlı MIDI'nin gittiği kanal.
    pub midi_target: Option<TrackId>,
    /// Sayım: metronom ayarından bağımsız tıklar.
    pub force_click: bool,
    /// Bağlantı döngüsü nedeniyle yok sayılan kanal sayısı.
    pub cycles: usize,
}

fn fade_gain(c: &GClip, t: i64) -> f32 {
    let mut g = c.gain;
    if c.fade_in > 0 && t - c.start < c.fade_in {
        g *= c.fin.gain((t - c.start) as f32 / c.fade_in as f32);
    }
    if c.fade_out > 0 && c.end - t <= c.fade_out {
        g *= c.fout.gain((c.end - t) as f32 / c.fade_out as f32);
    }
    g
}

/// Klipleri `buf`a ekler (`pos`tan `n` kare).
fn render_clips(
    clips: &[GClip],
    pos: i64,
    n: usize,
    buf: &mut [f32],
    tmp_l: &mut [f32],
    tmp_r: &mut [f32],
) {
    let end = pos + n as i64;
    let hi = clips.partition_point(|c| c.start < end);
    for c in &clips[..hi] {
        if c.end <= pos {
            continue;
        }
        let a = c.start.max(pos);
        let b = c.end.min(end);
        let len = (b - a) as usize;
        let off = (a - pos) as usize;
        let src = (c.src0 + (a - c.start)).max(0) as usize;
        let chans = &c.data.channels;
        if chans.is_empty() {
            continue;
        }
        chans[0].read_into(src, &mut tmp_l[..len]);
        let stereo = chans.len() > 1;
        if stereo {
            chans[1].read_into(src, &mut tmp_r[..len]);
        }
        for i in 0..len {
            let g = fade_gain(c, a + i as i64);
            let l = tmp_l[i] * g;
            let r = if stereo { tmp_r[i] * g } else { l };
            buf[(off + i) * 2] += l;
            buf[(off + i) * 2 + 1] += r;
        }
    }
}

/// Denge pan'ı: merkezde iki kanal birim kazançta.
fn pan_gains(pan: f32) -> [f32; 2] {
    let p = pan.clamp(-1.0, 1.0);
    [if p > 0.0 { 1.0 - p } else { 1.0 }, if p < 0.0 { 1.0 + p } else { 1.0 }]
}

impl GTrack {
    fn new(id: TrackId) -> Self {
        GTrack {
            id,
            clips: Vec::new(),
            inst: None,
            notes: Vec::new(),
            offs: Vec::new(),
            ccs: Vec::new(),
            notes_sig: 0,
            events: Vec::new(),
            next_pos: i64::MIN,
            was_playing: false,
            live_in: false,
            input: None,
            inserts: Vec::new(),
            vol_db: 0.0,
            pan: 0.0,
            mute: false,
            phase: false,
            autos: Vec::new(),
            dests: Vec::new(),
            buf: vec![0.0; MAX_BLOCK * 2],
            key_buf: Vec::new(),
            is_key: false,
            gain: [1.0, 1.0],
        }
    }

    fn insert_latency(&self) -> u32 {
        self.inserts.iter().filter(|i| i.effect.enabled).map(|i| i.latency).sum::<u32>()
            + self.inst.as_ref().map(|i| i.latency).unwrap_or(0)
    }

    /// Bu blokun nota olaylarını toplar ve enstrümanı çalar (`buf` sıfırlanmış).
    fn run_instrument(
        &mut self,
        buf: &mut [f32],
        pos: i64,
        playing: bool,
        live: Option<&[TimedEv]>,
    ) {
        let Some(gi) = &mut self.inst else { return };
        let n = buf.len() / 2;
        let end = pos + n as i64;
        let ev = &mut self.events;
        ev.clear();
        let mut push = |e: TimedEv| {
            if ev.len() < MAX_EVENTS {
                ev.push(e);
            }
        };
        if playing {
            if !self.was_playing || pos != self.next_pos {
                // Konum atlaması: çalanlar susar, bu anda basılı olması gereken notalar başlar
                push(TimedEv { frame: 0, ev: NoteEv::AllOff });
                let hi = self.notes.partition_point(|x| x.start < pos);
                for x in self.notes[..hi].iter().filter(|x| x.end > pos) {
                    push(TimedEv { frame: 0, ev: NoteEv::On { key: x.key, vel: x.vel } });
                }
            }
            let lo = self.offs.partition_point(|o| o.0 < pos);
            for o in self.offs[lo..].iter().take_while(|o| o.0 < end) {
                push(TimedEv { frame: (o.0 - pos) as u32, ev: NoteEv::Off { key: o.1 } });
            }
            let lo = self.ccs.partition_point(|c| c.0 < pos);
            for c in self.ccs[lo..].iter().take_while(|c| c.0 < end) {
                push(TimedEv { frame: (c.0 - pos) as u32, ev: NoteEv::Cc { cc: c.1, value: c.2 } });
            }
            let lo = self.notes.partition_point(|x| x.start < pos);
            for x in self.notes[lo..].iter().take_while(|x| x.start < end) {
                push(TimedEv {
                    frame: (x.start - pos) as u32,
                    ev: NoteEv::On { key: x.key, vel: x.vel },
                });
            }
            self.next_pos = end;
        } else if self.was_playing {
            push(TimedEv { frame: 0, ev: NoteEv::AllOff });
        }
        self.was_playing = playing;
        if let Some(l) = live {
            for e in l {
                push(*e);
            }
        }
        sort_events(ev);
        if let Some(p) = &mut gi.proc {
            p.process(&gi.inst, gi.fx.as_ref(), ev, buf);
        }
    }

    /// Kanal `at` anında susturulmuş mu (otomasyon dahil).
    fn muted_at(&self, at: i64, playing: bool) -> bool {
        self.mute
            || (playing
                && self.autos.iter().any(|a| {
                    matches!(a.kind, AutoKind::Mute)
                        && value_at(&a.points, at).is_some_and(|v| v >= 0.5)
                }))
    }

    /// Otomasyonlu hedef kazancı (`at` konumunda).
    fn target_gain(&self, at: i64, playing: bool) -> [f32; 2] {
        let mut vol = self.vol_db;
        let mut pan = self.pan;
        let mut mute = self.mute;
        if playing {
            for a in &self.autos {
                match a.kind {
                    AutoKind::Volume => vol = value_at(&a.points, at).unwrap_or(vol),
                    AutoKind::Pan => pan = value_at(&a.points, at).unwrap_or(pan),
                    AutoKind::Mute => mute |= value_at(&a.points, at).is_some_and(|v| v >= 0.5),
                    _ => {}
                }
            }
        }
        if mute {
            return [0.0, 0.0];
        }
        let g = db_gain(vol) * if self.phase { -1.0 } else { 1.0 };
        let p = pan_gains(pan);
        [g * p[0], g * p[1]]
    }

    /// Gönderim ve parametre otomasyonu (blok başında).
    fn apply_block_automation(&mut self, at: i64) {
        for a in &self.autos {
            match &a.kind {
                AutoKind::Send(i) => {
                    if let (Some(v), Some(d)) = (
                        value_at(&a.points, at),
                        self.dests.iter_mut().find(|d| d.send == Some(*i)),
                    ) {
                        d.gain_db = v;
                    }
                }
                AutoKind::Param(i, key) => {
                    if let (Some(v), Some(ins)) =
                        (value_at(&a.points, at), self.inserts.get_mut(*i))
                        && let Some(p) = ins.effect.params.get_mut(key.as_str())
                    {
                        *p = v;
                    }
                }
                AutoKind::Inst(key) => {
                    if let (Some(v), Some(gi)) = (value_at(&a.points, at), self.inst.as_mut()) {
                        if let Some(p) = gi.inst.params.get_mut(key.as_str()) {
                            *p = v;
                        }
                        if let Some(p) =
                            gi.fx.as_mut().and_then(|fx| fx.params.get_mut(key.as_str()))
                        {
                            *p = v;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Fader + pan (yumuşatılmış).
    fn apply_fader(&mut self, pos: i64, n: usize, playing: bool) {
        let mut i = 0;
        while i < n {
            let m = SEG.min(n - i);
            let target = self.target_gain(pos + (i + m) as i64, playing);
            let [g0l, g0r] = self.gain;
            for k in 0..m {
                let t = (k + 1) as f32 / m as f32;
                let gl = g0l + (target[0] - g0l) * t;
                let gr = g0r + (target[1] - g0r) * t;
                self.buf[(i + k) * 2] *= gl;
                self.buf[(i + k) * 2 + 1] *= gr;
            }
            self.gain = target;
            i += m;
        }
    }
}

/// Kaynak verisinin `src0`ı ve (gerekirse esnetilmiş) verisi.
fn clip_data(src: &Arc<Source>, offset: i64, stretch: f64, opts: &BuildOpts) -> (Arc<Source>, i64) {
    if (stretch - 1.0).abs() > 1e-6
        && let Some(f) = opts.stretched
    {
        return (f(src, stretch), (offset as f64 * stretch).round() as i64);
    }
    (src.clone(), offset)
}

/// MIDI kliplerinin notalarını zaman çizelgesi karelerine çevirir.
fn compile_notes<'a>(s: &Session, clips: impl Iterator<Item = &'a Clip>, g: &mut GTrack) {
    use std::hash::{Hash, Hasher};
    let rate = s.sample_rate;
    for c in clips {
        let Some(p) = c.pattern.and_then(|id| s.pattern(id)) else { continue };
        clip_notes(
            s,
            c,
            p,
            &mut |start, end, key, vel| {
                let start = s.tempo.samples_at_beat(start, rate);
                let end = s.tempo.samples_at_beat(end, rate).max(start + 1);
                g.notes.push(GNote { start, end, key, vel });
            },
            &mut |at, cc, value| {
                g.ccs.push((s.tempo.samples_at_beat(at, rate), cc, value));
            },
        );
    }
    g.notes.sort_by_key(|x| (x.start, x.key));
    g.offs = g.notes.iter().map(|x| (x.end, x.key)).collect();
    g.offs.sort_unstable();
    g.ccs.sort_unstable();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for x in &g.notes {
        (x.start, x.end, x.key, x.vel).hash(&mut h);
    }
    g.ccs.hash(&mut h);
    g.notes_sig = h.finish();
    let cap = MAX_EVENTS;
    g.events = Vec::with_capacity(cap);
}

/// Klibin çaldığı notalar zaman çizelgesi vuruşunda: `note(başlangıç, bitiş, perde, hız)`,
/// `cc(konum, cc, değer)`. Desen klipte `length` vuruşta bir döner.
pub fn clip_notes(
    s: &Session,
    c: &Clip,
    p: &Pattern,
    note: &mut dyn FnMut(f64, f64, u8, u8),
    cc: &mut dyn FnMut(f64, u8, u8),
) {
    let (b0, b1) = s.clip_beats(c);
    let span = b1 - b0;
    if span <= 0.0 {
        return;
    }
    let len = if p.length > 0.0 { p.length } else { f64::INFINITY };
    let off = c.beat_offset.max(0.0);
    let (k0, k1) = if len.is_finite() {
        ((off / len).floor() as i64, ((off + span) / len).ceil() as i64)
    } else {
        (0, 1)
    };
    for k in k0..k1.min(k0 + 100_000) {
        let base = if len.is_finite() { k as f64 * len } else { 0.0 };
        for n in &p.notes {
            if n.beat >= len {
                continue;
            }
            let nb = base + n.beat;
            if nb < off - 1e-9 || nb >= off + span - 1e-9 {
                continue;
            }
            let ne = (base + (n.beat + n.len).min(len)).min(off + span);
            note(b0 + nb - off, b0 + ne - off, n.pitch, n.vel);
        }
        for x in &p.cc {
            if x.beat >= len {
                continue;
            }
            let at = base + x.beat;
            if at >= off - 1e-9 && at < off + span {
                cc(b0 + at - off, x.cc, x.value);
            }
        }
    }
}

fn make_inst(
    inst: &Instrument,
    s: &Session,
    opts: &BuildOpts,
    sigs: &mut Vec<(EffectId, u64)>,
) -> GInst {
    let sig = instrument_sig(inst);
    sigs.push((inst.id, sig));
    let live = opts.live_inst.and_then(|m| m.get(&inst.id)).is_some_and(|x| *x == sig);
    let proc = if live { None } else { create_instrument(inst, s, opts.rate, opts.plugins) };
    let latency = proc.as_ref().map(|p| p.latency()).unwrap_or(0);
    GInst {
        id: inst.id,
        sig,
        inst: inst.clone(),
        fx: (inst.kind == InstrumentKind::Plugin).then(|| instrument_effect(inst)),
        proc,
        latency,
    }
}

impl Graph {
    /// Oturumu derler.
    pub fn build(s: &Session, opts: &BuildOpts) -> Graph {
        let order = s.process_order();
        let audible = s.audible();
        let pos_of = |i: usize| order.iter().position(|x| *x == i);
        let ids: Vec<TrackId> = order.iter().map(|&i| s.tracks[i].id).collect();
        let mut insert_ids = Vec::new();
        let mut armed = Vec::new();
        let mut armed_midi = Vec::new();
        let mut inst_sigs = Vec::new();
        let mut make_inserts = |chain: &[crate::model::Insert], ins_out: &mut Vec<GInsert>| {
            for ins in chain {
                let id = ins.effect.id;
                let (proc, latency) = match opts.live.get(&id) {
                    Some(l) => (None, *l),
                    None => {
                        let p = create_proc(&ins.effect, opts.rate, opts.plugins);
                        let l = p.as_ref().map(|p| p.latency()).unwrap_or(0);
                        (p, l)
                    }
                };
                insert_ids.push((id, latency));
                let key = ins.sidechain.and_then(|k| s.track_index(k)).and_then(pos_of);
                ins_out.push(GInsert { id, effect: ins.effect.clone(), key, proc, latency });
            }
        };
        let mut tracks: Vec<GTrack> = Vec::with_capacity(order.len());
        for &i in &order {
            let t = &s.tracks[i];
            let mut g = GTrack::new(t.id);
            g.vol_db = t.ch.volume_db;
            g.pan = t.ch.pan;
            g.phase = t.ch.phase;
            // Stem / dondurma: solo yok sayılır; hedef kanal susturulmuş olsa da işlenir
            g.mute = match opts.only {
                Some(o) if o == t.id => false,
                Some(_) => t.ch.mute,
                None => t.ch.mute || !audible[i],
            };
            if t.kind.has_clips() {
                if let Some(f) = t.frozen.filter(|_| !opts.freeze) {
                    if let Some(src) = s.sources.get(f.source) {
                        g.clips.push(GClip {
                            data: src.clone(),
                            start: f.start,
                            end: f.start + src.frames(),
                            src0: 0,
                            gain: 1.0,
                            fade_in: 0,
                            fade_out: 0,
                            fin: FadeShape::Linear,
                            fout: FadeShape::Linear,
                        });
                    }
                } else {
                    for c in t.clips.iter().filter(|c| c.plays()) {
                        let Some(src) = s.sources.get(c.source) else { continue };
                        let (data, src0) = clip_data(src, c.offset, c.stretch, opts);
                        g.clips.push(GClip {
                            data,
                            start: c.start,
                            end: c.end(),
                            src0,
                            gain: db_gain(c.gain_db),
                            fade_in: c.fade_in.min(c.length),
                            fade_out: c.fade_out.min(c.length),
                            fin: c.fade_in_shape,
                            fout: c.fade_out_shape,
                        });
                    }
                    g.clips.sort_by_key(|c| c.start);
                    if t.kind == TrackKind::Instrument {
                        compile_notes(s, t.clips.iter().filter(|c| c.plays()), &mut g);
                        if let Some(inst) = &t.instrument {
                            g.inst = Some(make_inst(inst, s, opts, &mut inst_sigs));
                            g.live_in = t.arm || t.monitor == crate::model::Monitor::On;
                        }
                    }
                }
                if t.kind == TrackKind::Instrument {
                    if t.arm {
                        armed_midi.push(t.id);
                    }
                } else if t.arm || t.monitor == crate::model::Monitor::On {
                    let monitor = opts.monitor_inputs
                        && (t.monitor == crate::model::Monitor::On
                            || (t.arm && t.monitor == crate::model::Monitor::Auto));
                    if monitor {
                        g.input = Some((t.input.channel as usize, t.input.stereo));
                    }
                    if t.arm {
                        armed.push((t.id, t.input.channel as usize, t.input.stereo));
                    }
                }
            }
            if t.frozen.is_none() || opts.freeze {
                make_inserts(&t.ch.inserts, &mut g.inserts);
            }
            // Hedefler: önce gönderimler (otomasyon sırası), sonra çıkış
            for (si, snd) in t.ch.sends.iter().enumerate() {
                let Some(j) = s.track_index(snd.target).and_then(pos_of) else { continue };
                g.dests.push(GDest {
                    to: Dest::Track(j),
                    send: Some(si),
                    gain_db: snd.level_db,
                    pre: snd.pre_fader,
                    mute: snd.mute,
                    delay: Delay::new(0),
                });
            }
            if let Some(o) = opts.only {
                // Yalnız hedef kanalın sinyali master'a ulaşır: diğerlerinin master
                // bağlantıları kesilir, hedefin çıkışı (dondurmada fader öncesi) master'a gider.
                if o == t.id {
                    g.dests.clear();
                    g.dests.push(GDest {
                        to: Dest::Master,
                        send: None,
                        gain_db: 0.0,
                        pre: opts.freeze,
                        mute: false,
                        delay: Delay::new(0),
                    });
                } else if let Some(d) = s.destination(i).and_then(pos_of) {
                    g.dests.push(GDest {
                        to: Dest::Track(d),
                        send: None,
                        gain_db: 0.0,
                        pre: false,
                        mute: false,
                        delay: Delay::new(0),
                    });
                }
            } else if let Some(d) = s.destination(i) {
                if let Some(j) = pos_of(d) {
                    g.dests.push(GDest {
                        to: Dest::Track(j),
                        send: None,
                        gain_db: 0.0,
                        pre: false,
                        mute: false,
                        delay: Delay::new(0),
                    });
                }
            } else if t.ch.output == Output::Master || t.parent.is_some() {
                g.dests.push(GDest {
                    to: Dest::Master,
                    send: None,
                    gain_db: 0.0,
                    pre: false,
                    mute: false,
                    delay: Delay::new(0),
                });
            }
            // Otomasyon
            for lane in
                t.automation.iter().filter(|l| l.mode != AutoMode::Off && !l.points.is_empty())
            {
                let kind = match &lane.target {
                    AutoTarget::Volume => AutoKind::Volume,
                    AutoTarget::Pan => AutoKind::Pan,
                    AutoTarget::Mute => AutoKind::Mute,
                    AutoTarget::Send { send } => {
                        match t.ch.sends.iter().position(|x| x.id == *send) {
                            Some(k) => AutoKind::Send(k),
                            None => continue,
                        }
                    }
                    AutoTarget::Instrument { key } => match g.inst.as_mut() {
                        Some(gi) => {
                            // Anahtar haritada olsun (ses iş parçacığında eklenmesin)
                            if !gi.inst.params.contains_key(key) {
                                let v = gi.inst.param(key);
                                gi.inst.params.insert(key.clone(), v);
                            }
                            if let Some(fx) = gi.fx.as_mut()
                                && !fx.params.contains_key(key)
                            {
                                let v = gi.inst.param(key);
                                fx.params.insert(key.clone(), v);
                            }
                            AutoKind::Inst(key.clone())
                        }
                        None => continue,
                    },
                    AutoTarget::Param { insert, key } => {
                        match g.inserts.iter().position(|x| x.id == *insert) {
                            Some(k) => {
                                // Anahtar haritada olsun (ses iş parçacığında eklenmesin)
                                let e = &mut g.inserts[k].effect;
                                if !e.params.contains_key(key) {
                                    let v = e.param(key);
                                    e.params.insert(key.clone(), v);
                                }
                                AutoKind::Param(k, key.clone())
                            }
                            None => continue,
                        }
                    }
                };
                g.autos.push(GAuto { kind, points: lane.points.clone() });
            }
            tracks.push(g);
        }
        // Yan zincir kaynakları
        let keys: Vec<usize> =
            tracks.iter().flat_map(|t| t.inserts.iter().filter_map(|i| i.key)).collect();
        for k in keys {
            if let Some(t) = tracks.get_mut(k) {
                t.is_key = true;
                if t.key_buf.is_empty() {
                    t.key_buf = vec![0.0; MAX_BLOCK * 2];
                }
            }
        }
        // Master
        let mut master = GTrack::new(TrackId(uuid::Uuid::nil()));
        master.vol_db = s.master.volume_db;
        master.pan = s.master.pan;
        master.mute = s.master.mute;
        master.phase = s.master.phase;
        if !opts.bypass_master && !opts.freeze {
            make_inserts(&s.master.inserts, &mut master.inserts);
            for lane in s
                .master_automation
                .iter()
                .filter(|l| l.mode != AutoMode::Off && !l.points.is_empty())
            {
                let kind = match &lane.target {
                    AutoTarget::Volume => AutoKind::Volume,
                    AutoTarget::Pan => AutoKind::Pan,
                    AutoTarget::Mute => AutoKind::Mute,
                    AutoTarget::Param { insert, key } => {
                        match master.inserts.iter().position(|x| x.id == *insert) {
                            Some(k) => {
                                let e = &mut master.inserts[k].effect;
                                if !e.params.contains_key(key) {
                                    let v = e.param(key);
                                    e.params.insert(key.clone(), v);
                                }
                                AutoKind::Param(k, key.clone())
                            }
                            None => continue,
                        }
                    }
                    AutoTarget::Send { .. } | AutoTarget::Instrument { .. } => continue,
                };
                master.autos.push(GAuto { kind, points: lane.points.clone() });
            }
        }
        if opts.freeze {
            master.vol_db = 0.0;
            master.pan = 0.0;
            master.mute = false;
            master.phase = false;
        }
        // Gecikme telafisi
        let n = tracks.len();
        let mut lat_in = vec![0u32; n];
        let mut lat_out = vec![0u32; n];
        let mut master_in = 0u32;
        for k in 0..n {
            lat_out[k] = lat_in[k] + tracks[k].insert_latency();
            for d in &tracks[k].dests {
                match d.to {
                    Dest::Track(j) if j > k => lat_in[j] = lat_in[j].max(lat_out[k]),
                    Dest::Master => master_in = master_in.max(lat_out[k]),
                    _ => {}
                }
            }
        }
        for (k, t) in tracks.iter_mut().enumerate() {
            for d in &mut t.dests {
                let need = match d.to {
                    Dest::Track(j) if j > k => lat_in[j],
                    Dest::Master => master_in,
                    _ => lat_out[k],
                };
                d.delay = Delay::new(need.saturating_sub(lat_out[k]) as usize);
            }
        }
        // Sırası geride kalan hedefler (döngü) kesilir
        let mut cycles = 0;
        for (k, t) in tracks.iter_mut().enumerate() {
            let before = t.dests.len();
            t.dests.retain(|d| !matches!(d.to, Dest::Track(j) if j <= k));
            cycles += before - t.dests.len();
            for i in &mut t.inserts {
                if i.key.is_some_and(|j| j >= k) {
                    i.key = None;
                }
            }
        }
        let latency = master_in + master.insert_latency();
        let meters = Arc::new(Meters::new(ids));
        Graph {
            rate: opts.rate,
            tracks,
            master,
            meters,
            tmp_l: vec![0.0; MAX_BLOCK],
            tmp_r: vec![0.0; MAX_BLOCK],
            scratch: vec![0.0; MAX_BLOCK * 2],
            latency,
            loop_range: if s.loop_on { s.loop_range.filter(|(a, b)| b > a) } else { None },
            punch_range: if s.punch_on { s.punch_range.filter(|(a, b)| b > a) } else { None },
            metronome: s.metronome,
            tempo: s.tempo.clone(),
            click: Click { remaining: 0, phase: 0.0, freq: 1000.0, amp: 0.0 },
            insert_ids,
            armed,
            armed_midi,
            inst_sigs,
            live: Vec::with_capacity(256),
            midi_target: None,
            force_click: false,
            cycles,
        }
    }

    /// Canlı MIDI olayı ekler (ses iş parçacığı; kapasite doluysa atılır).
    pub fn push_live(&mut self, ev: TimedEv) {
        if self.live.len() < self.live.capacity() {
            self.live.push(ev);
        }
    }

    /// Eski grafiğin efekt durumlarını ve eklenti örneklerini devralır (ses iş parçacığında;
    /// bellek ayırmaz). Değiş tokuş edilenler eski grafikte kalır ve onunla birlikte atılır.
    pub fn adopt(&mut self, old: &mut Graph) {
        self.midi_target = old.midi_target;
        let Graph { tracks, master, click, .. } = self;
        let adopt_track = |new: &mut GTrack, old: &mut GTrack| {
            new.gain = old.gain;
            new.was_playing = old.was_playing;
            // Nota verisi değişmediyse çalma kesintisiz sürer; değiştiyse sıradaki blokta
            // çalanlar susturulup basılı olması gerekenler yeniden başlar
            new.next_pos = if new.notes_sig == old.notes_sig { old.next_pos } else { i64::MIN };
            if let (Some(ni), Some(oi)) = (new.inst.as_mut(), old.inst.as_mut())
                && ni.proc.is_none()
                && oi.id == ni.id
                && oi.sig == ni.sig
            {
                std::mem::swap(&mut ni.proc, &mut oi.proc);
            }
            for ni in &mut new.inserts {
                if let Some(oi) = old.inserts.iter_mut().find(|o| o.id == ni.id)
                    && oi.proc.is_some()
                    && oi.effect.kind == ni.effect.kind
                {
                    std::mem::swap(&mut ni.proc, &mut oi.proc);
                }
            }
        };
        for nt in tracks.iter_mut() {
            if let Some(ot) = old.tracks.iter_mut().find(|o| o.id == nt.id) {
                adopt_track(nt, ot);
            } else {
                // Insert başka kanala taşınmış olabilir
                for ot in old.tracks.iter_mut() {
                    for ni in &mut nt.inserts {
                        if ni.proc.is_none()
                            && let Some(oi) = ot.inserts.iter_mut().find(|o| o.id == ni.id)
                        {
                            std::mem::swap(&mut ni.proc, &mut oi.proc);
                        }
                    }
                }
            }
        }
        adopt_track(master, &mut old.master);
        click.remaining = old.click.remaining;
        click.phase = old.click.phase;
        click.freq = old.click.freq;
        click.amp = old.click.amp;
    }

    /// Bütün efekt durumlarını sıfırlar (konum atlamasında kuyruklar kesilsin).
    pub fn reset(&mut self) {
        for t in self.tracks.iter_mut().chain(std::iter::once(&mut self.master)) {
            for i in &mut t.inserts {
                if let Some(p) = &mut i.proc {
                    p.reset();
                }
            }
            for d in &mut t.dests {
                d.delay.buf.fill(0.0);
            }
        }
    }

    /// Bir blok işler: `out` stereo iç içe (`n = out.len() / 2 ≤ MAX_BLOCK`), `pos` blokun
    /// zaman çizelgesindeki başı. Çalmıyorken klipler ve otomasyon susar, efekt kuyrukları ve
    /// giriş izleme sürer.
    pub fn process(
        &mut self,
        out: &mut [f32],
        pos: i64,
        playing: bool,
        input: Option<&InputBuf>,
        click: bool,
    ) {
        let n = (out.len() / 2).min(MAX_BLOCK);
        let rate = self.rate;
        for t in &mut self.tracks {
            t.buf[..n * 2].fill(0.0);
        }
        self.master.buf[..n * 2].fill(0.0);
        let count = self.tracks.len();
        let any_live = self.tracks.iter().any(|t| t.live_in);
        for k in 0..count {
            let (before, rest) = self.tracks.split_at_mut(k);
            let (cur, after) = rest.split_at_mut(1);
            let t = &mut cur[0];
            let mut buf = std::mem::take(&mut t.buf);
            // 1. Klipler, enstrüman ve giriş
            if playing {
                render_clips(&t.clips, pos, n, &mut buf, &mut self.tmp_l, &mut self.tmp_r);
            }
            if t.inst.is_some() {
                if playing {
                    t.apply_block_automation(pos);
                }
                let live = (t.live_in || (!any_live && self.midi_target == Some(t.id)))
                    .then_some(&self.live[..]);
                t.run_instrument(&mut buf[..n * 2], pos, playing, live);
            }
            if let (Some((ch, stereo)), Some(inp)) = (t.input, input)
                && inp.channels > 0
            {
                let c0 = ch.min(inp.channels - 1);
                let c1 = if stereo { (ch + 1).min(inp.channels - 1) } else { c0 };
                for f in 0..n.min(inp.data.len() / inp.channels) {
                    buf[f * 2] += inp.data[f * inp.channels + c0];
                    buf[f * 2 + 1] += inp.data[f * inp.channels + c1];
                }
            }
            // 2. Insert'ler
            if playing && t.inst.is_none() {
                t.apply_block_automation(pos);
            }
            for ins in &mut t.inserts {
                if !ins.effect.enabled {
                    continue;
                }
                let key = ins.key.and_then(|j| before.get(j)).map(|kt| &kt.key_buf[..n * 2]);
                if let Some(p) = &mut ins.proc {
                    p.process(&ins.effect, &mut buf[..n * 2], key, rate);
                }
            }
            // Yan zincir anahtarı: insert sonrası, fader ve susturma öncesi (susturulmuş
            // "hayalet" kanal da tetikler)
            if t.is_key {
                t.key_buf[..n * 2].copy_from_slice(&buf[..n * 2]);
            }
            // 3. Fader öncesi gönderimler (susturma bunları da keser)
            if !t.muted_at(pos, playing) {
                for d in t.dests.iter_mut().filter(|d| d.pre) {
                    send_to(d, &buf[..n * 2], &mut self.scratch, after, k, &mut self.master.buf);
                }
            }
            // 4. Fader / pan
            t.buf = buf;
            t.apply_fader(pos, n, playing);
            let buf = std::mem::take(&mut t.buf);
            store_peak(&self.meters.peaks[k], &buf[..n * 2]);
            // 5. Çıkış ve fader sonrası gönderimler
            for d in t.dests.iter_mut().filter(|d| !d.pre) {
                send_to(d, &buf[..n * 2], &mut self.scratch, after, k, &mut self.master.buf);
            }
            t.buf = buf;
        }
        // Master
        let m = &mut self.master;
        if playing {
            m.apply_block_automation(pos);
        }
        let mut buf = std::mem::take(&mut m.buf);
        for ins in &mut m.inserts {
            if ins.effect.enabled
                && let Some(p) = &mut ins.proc
            {
                p.process(&ins.effect, &mut buf[..n * 2], None, rate);
            }
        }
        m.buf = buf;
        m.apply_fader(pos, n, playing);
        store_peak(&self.meters.master, &m.buf[..n * 2]);
        out[..n * 2].copy_from_slice(&m.buf[..n * 2]);
        if click && (self.metronome || self.force_click) && playing {
            self.add_click(&mut out[..n * 2], pos);
        }
        self.live.clear();
    }

    /// Metronom tıklarını ekler.
    fn add_click(&mut self, out: &mut [f32], pos: i64) {
        let n = out.len() / 2;
        let rate = self.rate;
        let b0 = self.tempo.beat_at_samples(pos, rate);
        let b1 = self.tempo.beat_at_samples(pos + n as i64, rate);
        let mut next_beat = b0.ceil();
        let len = (rate as f32 * 0.03) as usize;
        for f in 0..n {
            if next_beat < b1 {
                let at = self.tempo.samples_at_beat(next_beat, rate) - pos;
                if at <= f as i64 {
                    let accent = self.tempo.bar_beat(next_beat).beat == 1;
                    self.click = Click {
                        remaining: len,
                        phase: 0.0,
                        freq: if accent { 1600.0 } else { 1000.0 },
                        amp: if accent { 0.5 } else { 0.32 },
                    };
                    next_beat += 1.0;
                }
            }
            if self.click.remaining > 0 {
                let env = self.click.remaining as f32 / len.max(1) as f32;
                let v = (self.click.phase * std::f32::consts::TAU).sin() * self.click.amp * env;
                self.click.phase = (self.click.phase + self.click.freq / rate as f32).fract();
                self.click.remaining -= 1;
                out[f * 2] += v;
                out[f * 2 + 1] += v;
            }
        }
    }

    /// Kanal sayısı (master hariç).
    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    /// Bağlantılardaki toplam gecikme hattı uzunluğu (test / tanı).
    pub fn delay_frames(&self) -> usize {
        self.tracks.iter().flat_map(|t| t.dests.iter()).map(|d| d.delay.frames()).sum()
    }
}

/// Bir hedefe gönderir (gecikme + kazanç); `after` k'den sonraki kanallar.
fn send_to(
    d: &mut GDest,
    src: &[f32],
    scratch: &mut [f32],
    after: &mut [GTrack],
    k: usize,
    master: &mut [f32],
) {
    if d.mute {
        return;
    }
    let g = db_gain(d.gain_db);
    if g == 0.0 {
        return;
    }
    let len = src.len();
    let s = &mut scratch[..len];
    s.copy_from_slice(src);
    d.delay.run(s);
    let target: &mut [f32] = match d.to {
        Dest::Master => &mut master[..len],
        Dest::Track(j) => match after.get_mut(j.wrapping_sub(k + 1)) {
            Some(t) => &mut t.buf[..len],
            None => return,
        },
    };
    for (o, v) in target.iter_mut().zip(s.iter()) {
        *o += v * g;
    }
}

/// Kanal başına grafiğe girmeyen bilgi: bir kanalın grafikteki türü.
pub fn kind_has_input(kind: TrackKind) -> bool {
    kind.has_clips()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{SeqCommand, apply_all};
    use crate::model::{Clip, Source};

    /// Faz 14 kabulü: 48 kHz / 64 örneklik bloklarda 32 kanal (her birinde EQ ve gönderim, dokuzunda
    /// kompresör) ve yankı bus'ı. Sürüm derlemesinde gerçek zamandan en az 4 kat hızlı olmalı.
    #[test]
    fn thirty_two_tracks_in_small_blocks_beat_real_time() {
        let rate = 48_000u32;
        let frames = rate as usize * 2;
        let mut s = Session::new("yük", rate);
        let data: Vec<f32> = (0..frames).map(|i| (i as f32 * 0.031).sin() * 0.2).collect();
        let src = Source::from_interleaved("ton", 1, &data);
        let mut cmds: Vec<SeqCommand> = serde_json::from_str(
            r#"[{"op":"add_track","kind":"bus","name":"Yankı"},
                {"op":"add_insert","track":"Yankı","effect":"reverb"}]"#,
        )
        .expect("komutlar");
        for i in 0..32 {
            let name = format!("K{i}");
            let mut more: Vec<SeqCommand> = serde_json::from_value(serde_json::json!([
                {"op": "add_track", "name": name},
                {"op": "add_insert", "track": name, "effect": "eq", "params": {"hpf": 60, "mid_gain": 3}},
                {"op": "add_send", "track": name, "target": "Yankı", "level_db": -12},
            ]))
            .expect("komutlar");
            if i < 9 {
                more.push(
                    serde_json::from_value(serde_json::json!(
                        {"op": "add_insert", "track": name, "effect": "compressor"}
                    ))
                    .expect("komut"),
                );
            }
            cmds.extend(more);
        }
        apply_all(&mut s, &cmds).expect("uygula");
        s.sources.insert(src.clone());
        for t in s.tracks.iter_mut().filter(|t| t.kind == TrackKind::Audio) {
            t.clips.push(Clip::new(&src, 0));
        }
        let live = HashMap::new();
        let mut g = Graph::build(&s, &BuildOpts::new(rate, &live));
        assert_eq!(g.track_count(), 33);
        let mut out = vec![0.0f32; 64 * 2];
        let mut peak = 0.0f32;
        let t0 = std::time::Instant::now();
        let mut pos = 0i64;
        while pos < frames as i64 {
            g.process(&mut out, pos, true, None, false);
            peak = out.iter().fold(peak, |m, x| m.max(x.abs()));
            pos += 64;
        }
        let rt = (frames as f64 / rate as f64) / t0.elapsed().as_secs_f64().max(1e-9);
        eprintln!("32 kanal, 64 örneklik blok: gerçek zamanın {rt:.1} katı");
        assert!(out.iter().all(|x| x.is_finite()));
        assert!(peak > 0.01, "karışım sessiz");
        if !cfg!(debug_assertions) {
            assert!(rt > 4.0, "gerçek zamanın yalnız {rt:.1} katı");
        }
    }
}
