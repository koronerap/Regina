//! Oturum modeli: kanallar, klipler, mikser, otomasyon.
//!
//! Konumlar ve uzunluklar oturum hızında örnek (kare) cinsindendir. Ses verisi kaynaklarda
//! ([`Source`]) durur, klipler kaynağa kimlikle bağlanır; kaynaklar `Arc` ile paylaşıldığından
//! oturum kopyası (geri alma anlık görüntüsü) ucuzdur.

use regina_core::{AudioEffect, EffectId};
use regina_wave::samples::Samples;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::tempo::TempoMap;

macro_rules! id_type {
    ($name:ident, $tag:literal) => {
        #[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub uuid::Uuid);

        impl $name {
            pub fn new() -> Self {
                $name(uuid::Uuid::new_v4())
            }

            pub fn short(&self) -> String {
                self.0.simple().to_string()[..8].to_string()
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", $tag, self.short())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
}

id_type!(TrackId, "Track");
id_type!(ClipId, "Clip");
id_type!(SourceId, "Source");
id_type!(SendId, "Send");
id_type!(MarkerId, "Marker");
id_type!(TakeGroup, "Takes");
id_type!(PatternId, "Pattern");

/// Ses verisi (oturum hızında, kanal başına).
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub id: SourceId,
    pub name: String,
    /// İçe aktarıldığı dosya (bilgi amaçlı; veri pakette saklanır).
    pub path: Option<PathBuf>,
    pub channels: Vec<Samples>,
}

impl Source {
    pub fn new(name: impl Into<String>, channels: Vec<Samples>) -> Self {
        Source { id: SourceId::new(), name: name.into(), path: None, channels }
    }

    /// İç içe örneklerden.
    pub fn from_interleaved(name: impl Into<String>, channels: usize, data: &[f32]) -> Self {
        let n = channels.max(1);
        let frames = data.len() / n;
        let chans =
            (0..n).map(|c| Samples::from_vec((0..frames).map(|f| data[f * n + c]).collect()));
        Source::new(name, chans.collect())
    }

    pub fn frames(&self) -> i64 {
        self.channels.first().map(|c| c.len() as i64).unwrap_or(0)
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }

    pub fn memory_bytes(&self) -> usize {
        self.channels.iter().map(|c| c.memory_bytes()).sum()
    }
}

/// Oturumun kaynakları (kimliğe göre). Eşitlik önce işaretçiyle karşılaştırılır.
#[derive(Clone, Debug, Default)]
pub struct Sources(pub BTreeMap<SourceId, Arc<Source>>);

impl PartialEq for Sources {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self.0.iter().zip(&other.0).all(|((ka, a), (kb, b))| {
                ka == kb && (Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref())
            })
    }
}

impl Sources {
    pub fn get(&self, id: SourceId) -> Option<&Arc<Source>> {
        self.0.get(&id)
    }

    pub fn insert(&mut self, s: Source) -> SourceId {
        let id = s.id;
        self.0.insert(id, Arc::new(s));
        id
    }
}

/// Kanal türü.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// Ses klipleri çalar, kaydedilir.
    Audio,
    /// MIDI + enstrüman (Faz 15).
    Instrument,
    /// Gönderim / çıkış hedefi; kendi klibi yoktur.
    Bus,
    /// Alt kanalları toplar (bus gibi davranır), görünümde katlanır.
    Folder,
}

impl TrackKind {
    pub fn label(self) -> &'static str {
        match self {
            TrackKind::Audio => "Ses kanalı",
            TrackKind::Instrument => "Enstrüman kanalı",
            TrackKind::Bus => "Bus",
            TrackKind::Folder => "Klasör",
        }
    }

    /// Başka kanallardan girdi alabilir mi.
    pub fn is_bus(self) -> bool {
        matches!(self, TrackKind::Bus | TrackKind::Folder)
    }

    pub fn has_clips(self) -> bool {
        matches!(self, TrackKind::Audio | TrackKind::Instrument)
    }
}

/// Kanal çıkışı.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    #[default]
    Master,
    /// Bir bus ya da klasör kanalı.
    Track(TrackId),
    /// Hiçbir yere (yalnız gönderimler duyulur).
    None,
}

/// Gönderim (aux send).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Send {
    pub id: SendId,
    pub target: TrackId,
    #[serde(default)]
    pub level_db: f32,
    /// true: fader öncesi (efektlerden sonra), false: fader sonrası.
    #[serde(default)]
    pub pre_fader: bool,
    #[serde(default)]
    pub mute: bool,
}

/// Insert efekti. `effect.id` insert kimliğidir.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Insert {
    pub effect: AudioEffect,
    /// Yan zincir (sidechain): kompresör / kapı algılamayı bu kanalın sinyalinden yapar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<TrackId>,
}

impl Insert {
    pub fn new(effect: AudioEffect) -> Self {
        Insert { effect, sidechain: None }
    }

    pub fn id(&self) -> EffectId {
        self.effect.id
    }
}

/// MIDI notası. Konum ve uzunluk vuruş (çeyrek nota) cinsinden, desenin başına göre.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub pitch: u8,
    pub vel: u8,
    pub beat: f64,
    pub len: f64,
}

impl Note {
    pub fn end(&self) -> f64 {
        self.beat + self.len
    }
}

/// Denetleyici (CC) noktası; konum vuruş cinsinden, desenin başına göre.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CcPoint {
    pub cc: u8,
    pub beat: f64,
    pub value: u8,
}

/// Nota deseni. Birden çok MIDI klibi aynı deseni çalabilir (bağlı kopyalar, FL tarzı desen
/// kipi); klip desenden uzunsa desen `length` vuruşta bir döner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub id: PatternId,
    pub name: String,
    /// Döngü uzunluğu (vuruş).
    pub length: f64,
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cc: Vec<CcPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
}

impl Pattern {
    pub fn new(name: impl Into<String>, length: f64) -> Self {
        Pattern {
            id: PatternId::new(),
            name: name.into(),
            length: length.max(1.0 / 64.0),
            notes: Vec::new(),
            cc: Vec::new(),
            color: None,
        }
    }

    /// Notaları başlangıca (sonra perdeye) göre sıralar, geçersizleri atar.
    pub fn tidy(&mut self) {
        self.notes.retain(|n| n.beat.is_finite() && n.len.is_finite() && n.len > 0.0);
        for n in &mut self.notes {
            n.pitch = n.pitch.min(127);
            n.vel = n.vel.clamp(1, 127);
            n.beat = n.beat.max(0.0);
        }
        crate::midi::sort_notes(&mut self.notes);
        self.cc.retain(|c| c.beat.is_finite());
        for c in &mut self.cc {
            c.beat = c.beat.max(0.0);
            c.value = c.value.min(127);
        }
        self.cc.sort_by(|a, b| a.cc.cmp(&b.cc).then(a.beat.total_cmp(&b.beat)));
    }

    /// Son notanın bittiği vuruş.
    pub fn content_end(&self) -> f64 {
        self.notes.iter().map(|n| n.end()).fold(0.0, f64::max)
    }
}

/// Enstrüman türü.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstrumentKind {
    /// Çıkarımlı synth.
    #[default]
    Synth,
    /// Örnekleyici (bölgeler).
    Sampler,
    /// Davul makinesi (sentezlenmiş set + örnek padleri).
    Drums,
    /// CLAP / VST3 enstrümanı.
    Plugin,
}

impl InstrumentKind {
    pub const ALL: [InstrumentKind; 4] = [
        InstrumentKind::Synth,
        InstrumentKind::Sampler,
        InstrumentKind::Drums,
        InstrumentKind::Plugin,
    ];

    pub fn label(self) -> &'static str {
        match self {
            InstrumentKind::Synth => "Synth",
            InstrumentKind::Sampler => "Örnekleyici",
            InstrumentKind::Drums => "Davul makinesi",
            InstrumentKind::Plugin => "Eklenti enstrümanı",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            InstrumentKind::Synth => "synth",
            InstrumentKind::Sampler => "sampler",
            InstrumentKind::Drums => "drums",
            InstrumentKind::Plugin => "plugin",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "synth" => Some(InstrumentKind::Synth),
            "sampler" => Some(InstrumentKind::Sampler),
            "drums" | "drum" | "drum_machine" => Some(InstrumentKind::Drums),
            "plugin" => Some(InstrumentKind::Plugin),
            _ => None,
        }
    }
}

/// Örnekleyici bölgesi: bir kaynağın bir nota aralığına yerleşimi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub source: SourceId,
    #[serde(default)]
    pub name: String,
    /// Örneğin kendi perdesindeki nota.
    pub root: u8,
    pub lo: u8,
    pub hi: u8,
    /// Kaynakta başlangıç / bitiş karesi (`end` 0 ise sonuna dek).
    #[serde(default)]
    pub start: i64,
    #[serde(default)]
    pub end: i64,
    #[serde(default)]
    pub gain_db: f32,
    /// Nota bırakılınca durmaz, sonuna dek çalar.
    #[serde(default)]
    pub one_shot: bool,
    /// Basılı tutuldukça döner.
    #[serde(default)]
    pub looped: bool,
}

/// Enstrüman kanalının enstrümanı.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Instrument {
    /// Grafikte işleyicinin devralınması için kimlik.
    pub id: EffectId,
    pub kind: InstrumentKind,
    /// Parametreler (yerleşiklerde `instruments::param_defs` anahtarları, eklentide `p<kimlik>`).
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<Zone>,
    /// Eklenti: (dosya yolu, eklenti kimliği).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<(PathBuf, String)>,
    /// Son uygulanan ön ayarın adı (bilgi).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub preset: String,
}

impl Instrument {
    pub fn new(kind: InstrumentKind) -> Self {
        Instrument {
            id: EffectId::new(),
            kind,
            params: BTreeMap::new(),
            zones: Vec::new(),
            plugin: None,
            preset: String::new(),
        }
    }

    /// Parametre değeri (yoksa varsayılan).
    pub fn param(&self, key: &str) -> f32 {
        if let Some(v) = self.params.get(key) {
            return *v;
        }
        crate::instruments::param_def(self.kind, key).map(|d| d.default).unwrap_or(0.0)
    }

    /// Görünen ad.
    pub fn title(&self) -> String {
        match (&self.plugin, self.kind) {
            (Some((p, _)), InstrumentKind::Plugin) => p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.kind.label().into()),
            _ if !self.preset.is_empty() => format!("{} ({})", self.kind.label(), self.preset),
            _ => self.kind.label().into(),
        }
    }
}

/// Mikser kanalı.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    #[serde(default)]
    pub volume_db: f32,
    /// -1 (sol) .. 1 (sağ).
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    /// Faz ters çevir.
    #[serde(default)]
    pub phase: bool,
    #[serde(default)]
    pub inserts: Vec<Insert>,
    #[serde(default)]
    pub sends: Vec<Send>,
    #[serde(default)]
    pub output: Output,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            phase: false,
            inserts: Vec::new(),
            sends: Vec::new(),
            output: Output::Master,
        }
    }
}

pub const MIN_DB: f32 = -96.0;
pub const MAX_DB: f32 = 12.0;

/// dB → doğrusal kazanç (`MIN_DB` ve altı sessizlik).
pub fn db_gain(db: f32) -> f32 {
    if db <= MIN_DB { 0.0 } else { 10f32.powf(db / 20.0) }
}

/// Solma eğrisi.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeShape {
    #[default]
    Linear,
    /// Eşit güç (çapraz geçişte ses düşmez).
    EqualPower,
    /// S eğrisi.
    Smooth,
}

impl FadeShape {
    /// 0..1 ilerlemede kazanç (artan).
    pub fn gain(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            FadeShape::Linear => x,
            FadeShape::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
            FadeShape::Smooth => x * x * (3.0 - 2.0 * x),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FadeShape::Linear => "Doğrusal",
            FadeShape::EqualPower => "Eşit güç",
            FadeShape::Smooth => "Yumuşak (S)",
        }
    }
}

/// Take bilgisi (döngü kaydı).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Take {
    pub group: TakeGroup,
    /// 1'den başlayan take numarası.
    pub index: u32,
    /// Gruptaki çalınan take.
    pub active: bool,
}

fn one() -> f64 {
    1.0
}

/// Ses klibi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub name: String,
    pub source: SourceId,
    /// Zaman çizelgesindeki başlangıç.
    pub start: i64,
    /// Kaynaktaki başlangıç (esnetilmemiş kaynak karesi).
    #[serde(default)]
    pub offset: i64,
    /// Zaman çizelgesindeki uzunluk.
    pub length: i64,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub fade_in: i64,
    #[serde(default)]
    pub fade_out: i64,
    #[serde(default)]
    pub fade_in_shape: FadeShape,
    #[serde(default)]
    pub fade_out_shape: FadeShape,
    /// Zaman esnetme oranı (>1 uzatır); perde korunur.
    #[serde(default = "one")]
    pub stretch: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<Take>,
    /// MIDI klibi: çaldığı desen (`source` boş kimliktir).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<PatternId>,
    /// MIDI klibinin desende başladığı vuruş (baştan kırpma).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub beat_offset: f64,
    /// Ses klibi tempoya uydurulmuş (warp): kaynağın kendi temposu (BPM). Tempo değişince
    /// klip vuruşlarında kalır ve `stretch` yeniden hesaplanır.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp: Option<f64>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl Clip {
    pub fn new(source: &Source, start: i64) -> Self {
        Clip {
            id: ClipId::new(),
            name: source.name.clone(),
            source: source.id,
            start,
            offset: 0,
            length: source.frames(),
            gain_db: 0.0,
            muted: false,
            fade_in: 0,
            fade_out: 0,
            fade_in_shape: FadeShape::Linear,
            fade_out_shape: FadeShape::Linear,
            stretch: 1.0,
            take: None,
            pattern: None,
            beat_offset: 0.0,
            warp: None,
        }
    }

    /// Deseni çalan MIDI klibi.
    pub fn midi(pattern: &Pattern, start: i64, length: i64) -> Self {
        Clip {
            id: ClipId::new(),
            name: pattern.name.clone(),
            source: SourceId(uuid::Uuid::nil()),
            start,
            offset: 0,
            length: length.max(1),
            gain_db: 0.0,
            muted: false,
            fade_in: 0,
            fade_out: 0,
            fade_in_shape: FadeShape::Linear,
            fade_out_shape: FadeShape::Linear,
            stretch: 1.0,
            take: None,
            pattern: Some(pattern.id),
            beat_offset: 0.0,
            warp: None,
        }
    }

    pub fn is_midi(&self) -> bool {
        self.pattern.is_some()
    }

    pub fn end(&self) -> i64 {
        self.start + self.length
    }

    /// Çalınıyor mu (sessiz değil ve take grubunda etkin).
    pub fn plays(&self) -> bool {
        !self.muted && self.take.is_none_or(|t| t.active)
    }

    /// Kaynakta okunabilecek en çok zaman çizelgesi uzunluğu.
    pub fn max_length(&self, src_frames: i64) -> i64 {
        (((src_frames - self.offset).max(0)) as f64 * self.stretch).floor() as i64
    }
}

/// Otomasyonun hedefi.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AutoTarget {
    /// dB.
    Volume,
    /// -1..1.
    Pan,
    /// 0 / 1.
    Mute,
    /// Gönderim seviyesi (dB).
    Send { send: SendId },
    /// Insert parametresi (efektin kendi biriminde).
    Param { insert: EffectId, key: String },
    /// Enstrüman parametresi (kendi biriminde).
    Instrument { key: String },
}

impl AutoTarget {
    pub fn label(&self) -> String {
        match self {
            AutoTarget::Volume => "Ses".into(),
            AutoTarget::Pan => "Pan".into(),
            AutoTarget::Mute => "Sustur".into(),
            AutoTarget::Send { .. } => "Gönderim".into(),
            AutoTarget::Param { key, .. } | AutoTarget::Instrument { key } => key.clone(),
        }
    }

    /// Değer aralığı.
    pub fn range(&self) -> (f32, f32) {
        match self {
            AutoTarget::Volume | AutoTarget::Send { .. } => (-60.0, MAX_DB),
            AutoTarget::Pan => (-1.0, 1.0),
            AutoTarget::Mute => (0.0, 1.0),
            AutoTarget::Param { .. } | AutoTarget::Instrument { .. } => (f32::MIN, f32::MAX),
        }
    }
}

/// Otomasyon kipi.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoMode {
    /// Otomasyon yok sayılır.
    Off,
    /// Çalar.
    #[default]
    Read,
    /// Denetime dokunulduğu sürece yazar, bırakınca okur.
    Touch,
    /// Dokunulduktan sonra durdurulana dek son değeri yazar.
    Latch,
    /// Çalma boyunca her zaman yazar.
    Write,
}

impl AutoMode {
    pub const ALL: [AutoMode; 5] =
        [AutoMode::Off, AutoMode::Read, AutoMode::Touch, AutoMode::Latch, AutoMode::Write];

    pub fn label(self) -> &'static str {
        match self {
            AutoMode::Off => "Kapalı",
            AutoMode::Read => "Oku",
            AutoMode::Touch => "Dokunma",
            AutoMode::Latch => "Mandal",
            AutoMode::Write => "Yaz",
        }
    }
}

/// Otomasyon noktası.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoPoint {
    pub pos: i64,
    pub value: f32,
    /// true: bu noktadan sonrakine dek sabit (basamak).
    #[serde(default)]
    pub step: bool,
}

/// Otomasyon şeridi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoLane {
    pub target: AutoTarget,
    #[serde(default)]
    pub points: Vec<AutoPoint>,
    #[serde(default)]
    pub mode: AutoMode,
    #[serde(default = "yes")]
    pub visible: bool,
}

fn yes() -> bool {
    true
}

impl AutoLane {
    pub fn new(target: AutoTarget) -> Self {
        AutoLane { target, points: Vec::new(), mode: AutoMode::Read, visible: true }
    }

    pub fn tidy(&mut self) {
        self.points.retain(|p| p.value.is_finite());
        self.points.sort_by_key(|p| p.pos);
        self.points.dedup_by_key(|p| p.pos);
    }

    /// `pos` konumundaki değer (nokta yoksa `None`).
    pub fn value_at(&self, pos: i64) -> Option<f32> {
        value_at(&self.points, pos)
    }
}

/// Sıralı noktalarda `pos` değeri.
pub fn value_at(points: &[AutoPoint], pos: i64) -> Option<f32> {
    let first = points.first()?;
    if pos <= first.pos {
        return Some(first.value);
    }
    let i = points.partition_point(|p| p.pos <= pos);
    let a = points[i - 1];
    let Some(b) = points.get(i) else { return Some(a.value) };
    if a.step || b.pos == a.pos {
        return Some(a.value);
    }
    let t = (pos - a.pos) as f32 / (b.pos - a.pos) as f32;
    Some(a.value + (b.value - a.value) * t)
}

/// Kayıt girişi: aygıt giriş kanalı (0'dan) ve stereo mu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InputSel {
    pub channel: u16,
    #[serde(default)]
    pub stereo: bool,
}

/// Giriş izleme.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Monitor {
    /// Kayda hazırken duyulur.
    #[default]
    Auto,
    On,
    Off,
}

/// Dondurulmuş kanal: klipler ve insert'ler bu kaynağa işlenmiştir.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frozen {
    pub source: SourceId,
    pub start: i64,
}

fn default_height() -> f32 {
    72.0
}

/// Kanal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub kind: TrackKind,
    #[serde(default)]
    pub color: [u8; 3],
    /// Üst klasör kanalı.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<TrackId>,
    /// Başlangıca göre sıralı.
    #[serde(default)]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub ch: Channel,
    #[serde(default)]
    pub automation: Vec<AutoLane>,
    #[serde(default)]
    pub input: InputSel,
    #[serde(default)]
    pub arm: bool,
    #[serde(default)]
    pub monitor: Monitor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<Frozen>,
    /// Klasör katlı mı (görünüm).
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default = "default_height")]
    pub height: f32,
    /// Enstrüman kanalının enstrümanı.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument: Option<Instrument>,
}

/// Kanal renk paleti.
pub const COLORS: [[u8; 3]; 8] = [
    [79, 140, 255],
    [255, 140, 66],
    [92, 200, 120],
    [220, 90, 160],
    [240, 200, 70],
    [150, 110, 240],
    [70, 200, 210],
    [230, 80, 80],
];

impl Track {
    pub fn new(name: impl Into<String>, kind: TrackKind) -> Self {
        Track {
            id: TrackId::new(),
            name: name.into(),
            kind,
            color: COLORS[0],
            parent: None,
            clips: Vec::new(),
            ch: Channel::default(),
            automation: Vec::new(),
            input: InputSel::default(),
            arm: false,
            monitor: Monitor::Auto,
            frozen: None,
            collapsed: false,
            height: default_height(),
            instrument: (kind == TrackKind::Instrument)
                .then(|| Instrument::new(InstrumentKind::Synth)),
        }
    }

    pub fn sort_clips(&mut self) {
        self.clips.sort_by_key(|c| (c.start, c.id));
    }

    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn lane(&self, target: &AutoTarget) -> Option<&AutoLane> {
        self.automation.iter().find(|l| &l.target == target)
    }

    pub fn lane_mut(&mut self, target: &AutoTarget) -> &mut AutoLane {
        if let Some(i) = self.automation.iter().position(|l| &l.target == target) {
            return &mut self.automation[i];
        }
        self.automation.push(AutoLane::new(target.clone()));
        self.automation.last_mut().expect("az önce eklendi")
    }

    pub fn end(&self) -> i64 {
        self.clips.iter().map(|c| c.end()).max().unwrap_or(0)
    }
}

/// Oturum işaretçisi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeqMarker {
    pub id: MarkerId,
    pub pos: i64,
    #[serde(default)]
    pub name: String,
}

/// Bağlı video (görüntüye müzik).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoRef {
    pub path: PathBuf,
    /// Videonun oturumda başladığı konum.
    #[serde(default)]
    pub offset: i64,
}

/// Çok kanallı ses oturumu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub name: String,
    pub sample_rate: u32,
    #[serde(default)]
    pub tempo: TempoMap,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub master: Channel,
    #[serde(default)]
    pub master_automation: Vec<AutoLane>,
    #[serde(default)]
    pub markers: Vec<SeqMarker>,
    #[serde(default)]
    pub loop_range: Option<(i64, i64)>,
    #[serde(default)]
    pub loop_on: bool,
    #[serde(default)]
    pub punch_range: Option<(i64, i64)>,
    #[serde(default)]
    pub punch_on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoRef>,
    /// Metronom (çalma ve kayıtta).
    #[serde(default)]
    pub metronome: bool,
    /// MIDI desenleri.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<Pattern>,
    /// Kayıttan önce sayım (ölçü; 0 kapalı).
    #[serde(default)]
    pub count_in: u8,
    /// Şarkının tonu: (perde sınıfı 0 = C, gam adı); piyano rulosunda ölçek yardımı.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<(u8, String)>,
    #[serde(skip)]
    pub sources: Sources,
}

/// Kanal başvurusu çözümü.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackRef {
    Master,
    Track(usize),
}

impl Session {
    pub fn new(name: impl Into<String>, sample_rate: u32) -> Self {
        let mut master = Channel { output: Output::None, ..Default::default() };
        master.output = Output::None;
        Session {
            name: name.into(),
            sample_rate: sample_rate.clamp(regina_wave::MIN_RATE, regina_wave::MAX_RATE),
            tempo: TempoMap::default(),
            tracks: Vec::new(),
            master,
            master_automation: Vec::new(),
            markers: Vec::new(),
            loop_range: None,
            loop_on: false,
            punch_range: None,
            punch_on: false,
            video: None,
            metronome: false,
            patterns: Vec::new(),
            count_in: 0,
            key: None,
            sources: Sources::default(),
        }
    }

    pub fn pattern(&self, id: PatternId) -> Option<&Pattern> {
        self.patterns.iter().find(|p| p.id == id)
    }

    pub fn pattern_mut(&mut self, id: PatternId) -> Option<&mut Pattern> {
        self.patterns.iter_mut().find(|p| p.id == id)
    }

    /// Desen başvurusu: kimlik, kısa kimlik ya da ad.
    pub fn resolve_pattern(&self, r: &str) -> Option<usize> {
        let r = r.trim();
        if let Ok(u) = uuid::Uuid::parse_str(r) {
            return self.patterns.iter().position(|p| p.id.0 == u);
        }
        self.patterns
            .iter()
            .position(|p| p.id.short() == r)
            .or_else(|| self.patterns.iter().position(|p| p.name.eq_ignore_ascii_case(r)))
    }

    /// Deseni çalan klip sayısı.
    pub fn pattern_uses(&self, id: PatternId) -> usize {
        self.tracks.iter().flat_map(|t| &t.clips).filter(|c| c.pattern == Some(id)).count()
    }

    /// Yeni desen adı ("Desen 3").
    pub fn next_pattern_name(&self) -> String {
        let mut i = self.patterns.len() + 1;
        loop {
            let n = format!("Desen {i}");
            if !self.patterns.iter().any(|p| p.name == n) {
                return n;
            }
            i += 1;
        }
    }

    /// MIDI klibinin desen vuruşu cinsinden başlangıcı ve zaman çizelgesindeki vuruş aralığı.
    pub fn clip_beats(&self, c: &Clip) -> (f64, f64) {
        let r = self.sample_rate;
        (self.tempo.beat_at_samples(c.start, r), self.tempo.beat_at_samples(c.end(), r))
    }

    pub fn secs(&self, samples: i64) -> f64 {
        samples as f64 / self.sample_rate as f64
    }

    pub fn samples(&self, secs: f64) -> i64 {
        (secs * self.sample_rate as f64).round() as i64
    }

    pub fn track_index(&self, id: TrackId) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    /// Kanal: kimlik, ad (büyük / küçük harf duyarsız), 1'den başlayan sıra ya da "master".
    pub fn resolve(&self, r: &str) -> Option<TrackRef> {
        let r = r.trim();
        if r.eq_ignore_ascii_case("master") || r.eq_ignore_ascii_case("ana") {
            return Some(TrackRef::Master);
        }
        if let Ok(u) = uuid::Uuid::parse_str(r) {
            return self.track_index(TrackId(u)).map(TrackRef::Track);
        }
        if let Some(i) = self.tracks.iter().position(|t| t.id.short() == r) {
            return Some(TrackRef::Track(i));
        }
        if let Some(i) = self.tracks.iter().position(|t| t.name.eq_ignore_ascii_case(r)) {
            return Some(TrackRef::Track(i));
        }
        r.parse::<usize>()
            .ok()
            .filter(|i| *i >= 1 && *i <= self.tracks.len())
            .map(|i| TrackRef::Track(i - 1))
    }

    /// Klibi bulur: (kanal sırası, klip sırası).
    pub fn find_clip(&self, id: ClipId) -> Option<(usize, usize)> {
        self.tracks
            .iter()
            .enumerate()
            .find_map(|(ti, t)| t.clips.iter().position(|c| c.id == id).map(|ci| (ti, ci)))
    }

    /// Klip başvurusu: kimlik, kısa kimlik ya da ad.
    pub fn resolve_clip(&self, r: &str) -> Option<(usize, usize)> {
        let r = r.trim();
        if let Ok(u) = uuid::Uuid::parse_str(r) {
            return self.find_clip(ClipId(u));
        }
        for (ti, t) in self.tracks.iter().enumerate() {
            if let Some(ci) = t.clips.iter().position(|c| c.id.short() == r) {
                return Some((ti, ci));
            }
        }
        for (ti, t) in self.tracks.iter().enumerate() {
            if let Some(ci) = t.clips.iter().position(|c| c.name.eq_ignore_ascii_case(r)) {
                return Some((ti, ci));
            }
        }
        None
    }

    /// En son klibin bittiği yer.
    pub fn end(&self) -> i64 {
        self.tracks.iter().map(|t| t.end()).max().unwrap_or(0)
    }

    /// Kanalın sinyalinin gittiği kanal (`None` = master ya da hiçbir yer; bkz. `routes_to_master`).
    pub fn destination(&self, i: usize) -> Option<usize> {
        let t = &self.tracks[i];
        match t.ch.output {
            Output::Track(id) => self.track_index(id).filter(|j| *j != i),
            Output::Master => t
                .parent
                .and_then(|p| self.track_index(p))
                .filter(|j| *j != i && self.tracks[*j].kind == TrackKind::Folder),
            Output::None => None,
        }
    }

    pub fn routes_to_master(&self, i: usize) -> bool {
        self.destination(i).is_none() && self.tracks[i].ch.output != Output::None
    }

    /// `from` kanalından `to` kanalına sinyal yolu var mı (çıkış, gönderim, yan zincir).
    pub fn reaches(&self, from: usize, to: usize) -> bool {
        let mut seen = vec![false; self.tracks.len()];
        let mut stack = vec![from];
        while let Some(i) = stack.pop() {
            if i == to {
                return true;
            }
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            stack.extend(self.edges_from(i));
        }
        false
    }

    /// Kanalın sinyal gönderdiği kanallar.
    pub fn edges_from(&self, i: usize) -> Vec<usize> {
        let mut v = Vec::new();
        if let Some(d) = self.destination(i) {
            v.push(d);
        }
        let t = &self.tracks[i];
        for s in &t.ch.sends {
            if let Some(j) = self.track_index(s.target) {
                v.push(j);
            }
        }
        // Yan zincir: bu kanalın sinyalini kullanan kanallar
        for (j, o) in self.tracks.iter().enumerate() {
            if o.ch.inserts.iter().any(|ins| ins.sidechain == Some(t.id)) {
                v.push(j);
            }
        }
        v.retain(|j| *j != i);
        v
    }

    /// Kanalların işlenme sırası: her kaynak, sinyal gönderdiği kanaldan önce. Döngü
    /// oluşturan bağlantılar varsa o kanallar sona eklenir (döngü yok sayılır).
    pub fn process_order(&self) -> Vec<usize> {
        let n = self.tracks.len();
        let mut indeg = vec![0usize; n];
        let edges: Vec<Vec<usize>> = (0..n).map(|i| self.edges_from(i)).collect();
        for e in &edges {
            for &j in e {
                indeg[j] += 1;
            }
        }
        let mut queue: std::collections::VecDeque<usize> =
            (0..n).filter(|i| indeg[*i] == 0).collect();
        let mut out = Vec::with_capacity(n);
        while let Some(i) = queue.pop_front() {
            out.push(i);
            for &j in &edges[i] {
                indeg[j] -= 1;
                if indeg[j] == 0 {
                    queue.push_back(j);
                }
            }
        }
        if out.len() < n {
            for i in 0..n {
                if !out.contains(&i) {
                    out.push(i);
                }
            }
        }
        out
    }

    /// Solo durumuna göre duyulabilirlik: solo yoksa hepsi; varsa solo kanallar, onların
    /// sinyal yolundaki kanallar ve onlara sinyal gönderenler.
    pub fn audible(&self) -> Vec<bool> {
        let n = self.tracks.len();
        let solos: Vec<usize> = (0..n).filter(|i| self.tracks[*i].ch.solo).collect();
        if solos.is_empty() {
            return vec![true; n];
        }
        let mut on = vec![false; n];
        for &s in &solos {
            for (i, flag) in on.iter_mut().enumerate() {
                if i == s || self.reaches(i, s) || self.reaches(s, i) {
                    *flag = true;
                }
            }
        }
        on
    }

    /// Kaynakların kullanılmayanlarını atar (kliplerde ve dondurulmuş kanallarda olmayan).
    pub fn prune_sources(&mut self) {
        let mut used = std::collections::BTreeSet::new();
        for t in &self.tracks {
            for c in &t.clips {
                used.insert(c.source);
            }
            if let Some(f) = t.frozen {
                used.insert(f.source);
            }
            if let Some(i) = &t.instrument {
                for z in &i.zones {
                    used.insert(z.source);
                }
            }
        }
        self.sources.0.retain(|k, _| used.contains(k));
    }

    /// Bellekteki ses verisi (bayt).
    pub fn memory_bytes(&self) -> usize {
        self.sources.0.values().map(|s| s.memory_bytes()).sum()
    }

    /// Yeni kanala sıradaki paletten renk.
    pub fn next_color(&self) -> [u8; 3] {
        COLORS[self.tracks.len() % COLORS.len()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automation_interpolates_and_steps() {
        let pts = [
            AutoPoint { pos: 0, value: 0.0, step: false },
            AutoPoint { pos: 100, value: 10.0, step: true },
            AutoPoint { pos: 200, value: 20.0, step: false },
        ];
        assert_eq!(value_at(&pts, -5), Some(0.0));
        assert_eq!(value_at(&pts, 50), Some(5.0));
        assert_eq!(value_at(&pts, 150), Some(10.0));
        assert_eq!(value_at(&pts, 500), Some(20.0));
        assert_eq!(value_at(&[], 5), None);
    }

    #[test]
    fn routing_order_solo_and_cycles() {
        let mut s = Session::new("t", 48_000);
        let a = Track::new("Vokal", TrackKind::Audio);
        let b = Track::new("Yankı", TrackKind::Bus);
        let mut f = Track::new("Davullar", TrackKind::Folder);
        f.collapsed = false;
        let mut k = Track::new("Kick", TrackKind::Audio);
        k.parent = Some(f.id);
        let mut a = a;
        a.ch.sends.push(Send {
            id: SendId::new(),
            target: b.id,
            level_db: -6.0,
            pre_fader: false,
            mute: false,
        });
        s.tracks = vec![a, b, f, k];
        // Kick klasöre gider, vokal bus'a gönderir
        assert_eq!(s.destination(3), Some(2));
        let order = s.process_order();
        let pos = |i: usize| order.iter().position(|x| *x == i).expect("sırada");
        assert!(pos(0) < pos(1));
        assert!(pos(3) < pos(2));
        // Bus solo: vokal de duyulur, kick duyulmaz
        s.tracks[1].ch.solo = true;
        let aud = s.audible();
        assert_eq!(aud, vec![true, true, false, false]);
        // Döngü: bus vokale çıkış verirse yine de bütün kanallar sıralanır
        let vid = s.tracks[0].id;
        s.tracks[1].ch.output = Output::Track(vid);
        assert!(s.reaches(0, 0) || s.reaches(1, 0));
        assert_eq!(s.process_order().len(), 4);
        // Başvurular
        assert_eq!(s.resolve("vokal"), Some(TrackRef::Track(0)));
        assert_eq!(s.resolve("2"), Some(TrackRef::Track(1)));
        assert_eq!(s.resolve("Master"), Some(TrackRef::Master));
        assert_eq!(s.resolve("9"), None);
    }
}
