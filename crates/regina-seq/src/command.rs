//! Oturum komutları (K12).
//!
//! Her düzenleme serileşebilir bir [`SeqCommand`]'dır; arayüz, betikler, komut satırı ve
//! ajanlar aynı komutları kullanır. Konumlar saniye (`12.5`), ölçü (`{"bar": 5}`, 1'den başlar,
//! kesirli olabilir), vuruş (`{"beat": 16}`) ya da örnek (`{"sample": 48000}`) olarak verilir.
//! Kanallar kimlik, ad, 1'den başlayan sıra ya da `"master"` ile; klipler kimlik, kısa kimlik ya
//! da adla anılır.

use regina_core::{AudioEffect, AudioEffectKind, EffectId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::graph::PluginFactory;
use crate::midi::PitchArg;
use crate::model::{
    AutoLane, AutoMode, AutoPoint, AutoTarget, Channel, Clip, ClipId, FadeShape, InputSel, Insert,
    MAX_DB, MIN_DB, MarkerId, Monitor, Output, SendId, SeqMarker, Session, Source, Take, TakeGroup,
    Track, TrackKind, TrackRef, VideoRef,
};
pub use crate::music::{ChordArg, NoteArg, NotePatch, PatternPatch, ZoneArg};
use crate::tempo::TempoPoint;

/// Zaman çizelgesi konumu.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Pos {
    Secs(f64),
    Bar { bar: f64 },
    Beat { beat: f64 },
    Sample { sample: i64 },
}

impl Pos {
    pub fn resolve(&self, s: &Session) -> i64 {
        let r = s.sample_rate;
        match *self {
            Pos::Secs(t) => s.samples(t),
            Pos::Bar { bar } => s.tempo.samples_at_beat(s.tempo.beat_at_bar(bar), r),
            Pos::Beat { beat } => s.tempo.samples_at_beat(beat, r),
            Pos::Sample { sample } => sample,
        }
    }
}

/// Süre (vuruş / ölçü cinsinden olanlar başlangıç konumundaki tempoyla).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Dur {
    Secs(f64),
    Beats { beats: f64 },
    Bars { bars: f64 },
    Samples { samples: i64 },
}

impl Dur {
    pub fn resolve(&self, s: &Session, at: i64) -> i64 {
        let r = s.sample_rate;
        match *self {
            Dur::Secs(t) => s.samples(t),
            Dur::Samples { samples } => samples,
            Dur::Beats { beats } => {
                let b0 = s.tempo.beat_at_samples(at, r);
                s.tempo.samples_at_beat(b0 + beats, r) - at
            }
            Dur::Bars { bars } => {
                let b0 = s.tempo.beat_at_samples(at, r);
                let q = s.tempo.at_beat(b0).quarters_per_bar();
                s.tempo.samples_at_beat(b0 + bars * q, r) - at
            }
        }
    }
}

/// Eklenti başvurusu (CLAP ya da VST3 dosyası ve eklenti kimliği).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginRef {
    pub path: String,
    #[serde(default)]
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_db: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mute: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solo: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<Monitor>,
    /// "master", "none" ya da bus / klasör kanalı.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Klasör kanalı; boş dize klasörden çıkarır.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<InputSel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClipPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Pos>,
    /// Kaynaktaki başlangıç (saniye ya da süre).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Dur>,
    /// MIDI klibi: desende başladığı vuruş (baştan kırpma).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat_offset: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<Dur>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<Dur>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<Dur>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_in_shape: Option<FadeShape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_out_shape: Option<FadeShape>,
    /// Zaman esnetme oranı (perde korunur); klibin kapsadığı kaynak bölgesi aynı kalır.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch: Option<f64>,
    /// Başka kanala taşı.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InsertPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, f32>,
    /// Yan zincir kanalı; boş dize kaldırır.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SendPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_db: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_fader: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mute: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

/// Otomasyon hedefi argümanı: "volume" / "pan" / "mute", `{"send": "<gönderim ya da hedef
/// kanal>"}`, `{"insert": "<insert>", "param": "threshold"}` ya da enstrüman parametresi
/// `{"instrument": "cutoff"}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TargetArg {
    Simple(String),
    Send {
        send: String,
    },
    Param {
        insert: String,
        param: String,
    },
    /// Enstrüman parametresi: `{"instrument": "cutoff"}`.
    Inst {
        instrument: String,
    },
}

/// Otomasyon noktası argümanı: `[saniye, değer]` ya da `{"at": konum, "value": v, "step": b}`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PointArg {
    Pair(f64, f32),
    Full {
        at: Pos,
        value: f32,
        #[serde(default)]
        step: bool,
    },
}

fn default_kind() -> TrackKind {
    TrackKind::Audio
}

fn yes() -> bool {
    true
}

fn q_grid() -> f64 {
    0.25
}

fn one_f() -> f64 {
    1.0
}

fn octave4() -> i32 {
    4
}

/// Oturum komutu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SeqCommand {
    AddTrack {
        #[serde(default = "default_kind")]
        kind: TrackKind,
        #[serde(default)]
        name: Option<String>,
        /// 0'dan başlayan konum (varsayılan: sona).
        #[serde(default)]
        index: Option<usize>,
        #[serde(default)]
        parent: Option<String>,
    },
    DeleteTrack {
        track: String,
    },
    SetTrack {
        track: String,
        patch: TrackPatch,
    },
    MoveTrack {
        track: String,
        index: usize,
    },
    /// Ses dosyasını kaynak olarak yükler ve klip ekler (kanal yoksa yeni ses kanalı).
    ImportAudio {
        path: String,
        #[serde(default)]
        track: Option<String>,
        #[serde(default)]
        at: Option<Pos>,
        #[serde(default)]
        name: Option<String>,
    },
    /// Var olan kaynaktan (ya da başka bir klibin kaynağından) klip.
    AddClip {
        /// Kaynak kimliği ya da kaynağı kullanılacak klip.
        source: String,
        track: String,
        at: Pos,
        #[serde(default)]
        offset: Option<Dur>,
        #[serde(default)]
        length: Option<Dur>,
    },
    SetClip {
        clip: String,
        patch: ClipPatch,
    },
    /// Klipleri `by` kadar ya da ilki `to`ya gelecek şekilde kaydırır.
    MoveClips {
        clips: Vec<String>,
        #[serde(default)]
        by: Option<f64>,
        #[serde(default)]
        to: Option<Pos>,
        #[serde(default)]
        track: Option<String>,
    },
    /// `at` konumunu kesen klipleri böler (liste ya da kanal verilmezse bütün kanallarda).
    SplitClips {
        at: Pos,
        #[serde(default)]
        clips: Option<Vec<String>>,
        #[serde(default)]
        track: Option<String>,
    },
    DeleteClips {
        clips: Vec<String>,
    },
    DuplicateClips {
        clips: Vec<String>,
        /// Kaydırma (varsayılan: seçimin uzunluğu, hemen arkasına).
        #[serde(default)]
        by: Option<f64>,
    },
    /// İki örtüşen klip arasında çapraz geçiş.
    Crossfade {
        a: String,
        b: String,
        #[serde(default)]
        shape: Option<FadeShape>,
    },
    /// Take grubunda bu klibi çalınan yapar.
    SelectTake {
        clip: String,
    },
    AddInsert {
        track: String,
        /// "eq", "compressor", "limiter", "reverb", "de_esser", "gate", "spectral_denoise",
        /// "hum_removal" ya da "plugin".
        effect: String,
        #[serde(default)]
        plugin: Option<PluginRef>,
        #[serde(default)]
        index: Option<usize>,
        #[serde(default)]
        params: BTreeMap<String, f32>,
        #[serde(default)]
        sidechain: Option<String>,
    },
    SetInsert {
        track: String,
        insert: String,
        patch: InsertPatch,
    },
    RemoveInsert {
        track: String,
        insert: String,
    },
    MoveInsert {
        track: String,
        insert: String,
        index: usize,
    },
    AddSend {
        track: String,
        target: String,
        #[serde(default)]
        level_db: Option<f32>,
        #[serde(default)]
        pre_fader: bool,
    },
    SetSend {
        track: String,
        send: String,
        patch: SendPatch,
    },
    RemoveSend {
        track: String,
        send: String,
    },
    SetTempo {
        #[serde(default)]
        bpm: Option<f64>,
        #[serde(default)]
        at: Option<Pos>,
        #[serde(default)]
        num: Option<u8>,
        #[serde(default)]
        den: Option<u8>,
    },
    RemoveTempo {
        /// 1'den başlayan nokta sırası (ilk nokta silinemez).
        index: usize,
    },
    AddAutomation {
        track: String,
        target: TargetArg,
        points: Vec<PointArg>,
        /// Noktaların aralığındaki eski noktaları sil.
        #[serde(default = "yes")]
        replace: bool,
    },
    ClearAutomation {
        track: String,
        target: TargetArg,
        #[serde(default)]
        from: Option<Pos>,
        #[serde(default)]
        to: Option<Pos>,
    },
    SetAutomationMode {
        track: String,
        #[serde(default)]
        target: Option<TargetArg>,
        mode: AutoMode,
    },
    SetLoop {
        #[serde(default)]
        start: Option<Pos>,
        #[serde(default)]
        end: Option<Pos>,
        #[serde(default)]
        on: Option<bool>,
    },
    SetPunch {
        #[serde(default)]
        start: Option<Pos>,
        #[serde(default)]
        end: Option<Pos>,
        #[serde(default)]
        on: Option<bool>,
    },
    AddMarker {
        at: Pos,
        #[serde(default)]
        name: String,
    },
    DeleteMarker {
        marker: String,
    },
    SetVideo {
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        offset: Option<Pos>,
    },
    SetMetronome {
        on: bool,
    },
    /// Kanalın kliplerini ve insert'lerini bir kaynağa işler (işlemci tasarrufu).
    FreezeTrack {
        track: String,
    },
    UnfreezeTrack {
        track: String,
    },
    Rename {
        name: String,
    },
    // --- Faz 15: MIDI ve müzik (uygulama `music` modülünde) ---
    /// Enstrüman kanalının enstrümanı: tür, ön ayar, parametreler, örnek bölgeleri.
    SetInstrument {
        track: String,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        preset: Option<String>,
        #[serde(default)]
        params: BTreeMap<String, f32>,
        #[serde(default)]
        plugin: Option<PluginRef>,
        #[serde(default)]
        samples: Vec<ZoneArg>,
        #[serde(default)]
        clear_samples: bool,
    },
    /// Enstrüman kanalına MIDI klibi (yeni desen ya da var olan desenin bağlı kopyası).
    AddMidiClip {
        track: String,
        at: Pos,
        #[serde(default)]
        length: Option<Dur>,
        #[serde(default)]
        name: Option<String>,
        /// Var olan desen (ad / kimlik) ya da deseni kullanılacak klip.
        #[serde(default)]
        pattern: Option<String>,
        /// Desen döngü uzunluğu (vuruş).
        #[serde(default)]
        loop_beats: Option<f64>,
        #[serde(default)]
        notes: Vec<NoteArg>,
    },
    AddNotes {
        clip: String,
        notes: Vec<NoteArg>,
        /// Eski notaları sil.
        #[serde(default)]
        replace: bool,
    },
    DeleteNotes {
        clip: String,
        #[serde(default)]
        select: Option<Vec<usize>>,
        #[serde(default)]
        from: Option<f64>,
        #[serde(default)]
        to: Option<f64>,
        #[serde(default)]
        pitches: Option<Vec<PitchArg>>,
    },
    SetNotes {
        clip: String,
        #[serde(default)]
        select: Option<Vec<usize>>,
        #[serde(default)]
        from: Option<f64>,
        #[serde(default)]
        to: Option<f64>,
        #[serde(default)]
        pitches: Option<Vec<PitchArg>>,
        patch: NotePatch,
    },
    Quantize {
        clip: String,
        /// Vuruş (0.25 = on altılık).
        #[serde(default = "q_grid")]
        grid: f64,
        #[serde(default = "one_f")]
        strength: f64,
        #[serde(default)]
        swing: f64,
        #[serde(default)]
        ends: bool,
        #[serde(default)]
        select: Option<Vec<usize>>,
        #[serde(default)]
        from: Option<f64>,
        #[serde(default)]
        to: Option<f64>,
        #[serde(default)]
        pitches: Option<Vec<PitchArg>>,
    },
    SplitNotes {
        clip: String,
        at: f64,
        #[serde(default)]
        select: Option<Vec<usize>>,
        #[serde(default)]
        from: Option<f64>,
        #[serde(default)]
        to: Option<f64>,
        #[serde(default)]
        pitches: Option<Vec<PitchArg>>,
    },
    MergeNotes {
        clip: String,
        #[serde(default)]
        select: Option<Vec<usize>>,
        #[serde(default)]
        from: Option<f64>,
        #[serde(default)]
        to: Option<f64>,
        #[serde(default)]
        pitches: Option<Vec<PitchArg>>,
    },
    AddChords {
        clip: String,
        #[serde(default)]
        chords: Vec<ChordArg>,
        /// "Am F C G" (boşluk, virgül ya da | ile).
        #[serde(default)]
        progression: Option<String>,
        /// İlk akorun vuruşu (klibin başından).
        #[serde(default)]
        at: f64,
        /// Akor başına vuruş (varsayılan bir ölçü).
        #[serde(default)]
        every: Option<f64>,
        #[serde(default = "octave4")]
        octave: i32,
        #[serde(default)]
        vel: Option<u8>,
        /// Arpej adımı (vuruş).
        #[serde(default)]
        arp: Option<f64>,
        /// Kök notayı bir oktav aşağıda ekle.
        #[serde(default)]
        bass: bool,
        /// Akorlar arasında en az hareket.
        #[serde(default)]
        voice_lead: bool,
    },
    SetCc {
        clip: String,
        cc: u8,
        /// `[vuruş, değer]` çiftleri.
        points: Vec<(f64, u8)>,
        #[serde(default = "yes")]
        replace: bool,
    },
    MakeUnique {
        clip: String,
    },
    SetPattern {
        pattern: String,
        patch: PatternPatch,
    },
    DeletePattern {
        pattern: String,
    },
    ImportMidi {
        path: String,
        #[serde(default)]
        at: Option<Pos>,
        /// Dosyanın tempo haritasını oturuma uygula.
        #[serde(default)]
        tempo: bool,
        /// Bütün parçalar bu kanala (varsayılan: parça başına yeni enstrüman kanalı).
        #[serde(default)]
        track: Option<String>,
    },
    /// Ses klibini tempoya uydurur (kaynak temposu verilmezse algılanır).
    WarpClip {
        clip: String,
        #[serde(default)]
        bpm: Option<f64>,
        #[serde(default = "yes")]
        on: bool,
    },
    /// Ses klibini vuruşlarından (ya da ızgaradan) dilimler.
    SliceClip {
        clip: String,
        /// Vuruş ızgarası; yoksa vuruş (transient) algılama.
        #[serde(default)]
        grid: Option<f64>,
        #[serde(default)]
        sensitivity: Option<f64>,
        /// Dilimleri örnekleyiciye yerleştir ve sırayı çalan MIDI klibi ekle.
        #[serde(default)]
        to_sampler: bool,
    },
    SetCountIn {
        bars: u8,
    },
    SetKey {
        #[serde(default)]
        key: Option<String>,
        #[serde(default)]
        scale: Option<String>,
    },
}

/// Komut hatası.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandError {
    pub index: usize,
    pub message: String,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "komut {}: {}", self.index + 1, self.message)
    }
}

/// Uygulama bağlamı.
#[derive(Default)]
pub struct Ctx<'a> {
    pub plugins: Option<&'a PluginFactory>,
}

impl SeqCommand {
    pub fn label(&self) -> &'static str {
        use SeqCommand as C;
        match self {
            C::AddTrack { .. } => "Kanal ekle",
            C::DeleteTrack { .. } => "Kanalı sil",
            C::SetTrack { .. } => "Kanal ayarı",
            C::MoveTrack { .. } => "Kanalı taşı",
            C::ImportAudio { .. } => "Ses içe aktar",
            C::AddClip { .. } => "Klip ekle",
            C::SetClip { .. } => "Klip ayarı",
            C::MoveClips { .. } => "Klipleri taşı",
            C::SplitClips { .. } => "Böl",
            C::DeleteClips { .. } => "Klipleri sil",
            C::DuplicateClips { .. } => "Çoğalt",
            C::Crossfade { .. } => "Çapraz geçiş",
            C::SelectTake { .. } => "Take seç",
            C::AddInsert { .. } => "Efekt ekle",
            C::SetInsert { .. } => "Efekt ayarı",
            C::RemoveInsert { .. } => "Efekti kaldır",
            C::MoveInsert { .. } => "Efekt sırası",
            C::AddSend { .. } => "Gönderim ekle",
            C::SetSend { .. } => "Gönderim ayarı",
            C::RemoveSend { .. } => "Gönderimi kaldır",
            C::SetTempo { .. } => "Tempo",
            C::RemoveTempo { .. } => "Tempo noktasını sil",
            C::AddAutomation { .. } => "Otomasyon",
            C::ClearAutomation { .. } => "Otomasyonu temizle",
            C::SetAutomationMode { .. } => "Otomasyon kipi",
            C::SetLoop { .. } => "Döngü",
            C::SetPunch { .. } => "Punch",
            C::AddMarker { .. } => "İşaretçi ekle",
            C::DeleteMarker { .. } => "İşaretçiyi sil",
            C::SetVideo { .. } => "Video bağla",
            C::SetMetronome { .. } => "Metronom",
            C::FreezeTrack { .. } => "Kanalı dondur",
            C::UnfreezeTrack { .. } => "Kanalı çöz",
            C::Rename { .. } => "Yeniden adlandır",
            C::SetInstrument { .. } => "Enstrüman",
            C::AddMidiClip { .. } => "MIDI klibi ekle",
            C::AddNotes { .. } => "Nota ekle",
            C::DeleteNotes { .. } => "Notaları sil",
            C::SetNotes { .. } => "Notaları düzenle",
            C::Quantize { .. } => "Quantize",
            C::SplitNotes { .. } => "Notaları böl",
            C::MergeNotes { .. } => "Notaları birleştir",
            C::AddChords { .. } => "Akor ekle",
            C::SetCc { .. } => "CC",
            C::MakeUnique { .. } => "Deseni ayır",
            C::SetPattern { .. } => "Desen ayarı",
            C::DeletePattern { .. } => "Deseni sil",
            C::ImportMidi { .. } => "MIDI içe aktar",
            C::WarpClip { .. } => "Tempoya uydur",
            C::SliceClip { .. } => "Dilimle",
            C::SetCountIn { .. } => "Sayım",
            C::SetKey { .. } => "Ton",
        }
    }
}

/// Bütün etiketler (çeviri denetimi için).
pub const LABELS: &[&str] = &[
    "Kanal ekle",
    "Kanalı sil",
    "Kanal ayarı",
    "Kanalı taşı",
    "Ses içe aktar",
    "Klip ekle",
    "Klip ayarı",
    "Klipleri taşı",
    "Böl",
    "Klipleri sil",
    "Çoğalt",
    "Çapraz geçiş",
    "Take seç",
    "Efekt ekle",
    "Efekt ayarı",
    "Efekti kaldır",
    "Efekt sırası",
    "Gönderim ekle",
    "Gönderim ayarı",
    "Gönderimi kaldır",
    "Tempo",
    "Tempo noktasını sil",
    "Otomasyon",
    "Otomasyonu temizle",
    "Otomasyon kipi",
    "Döngü",
    "Punch",
    "İşaretçi ekle",
    "İşaretçiyi sil",
    "Video bağla",
    "Metronom",
    "Kanalı dondur",
    "Kanalı çöz",
    "Yeniden adlandır",
    "Enstrüman",
    "MIDI klibi ekle",
    "Nota ekle",
    "Notaları sil",
    "Notaları düzenle",
    "Quantize",
    "Notaları böl",
    "Notaları birleştir",
    "Akor ekle",
    "CC",
    "Deseni ayır",
    "Desen ayarı",
    "Deseni sil",
    "MIDI içe aktar",
    "Tempoya uydur",
    "Dilimle",
    "Sayım",
    "Ton",
    "Oturumu düzenle",
    "Kayıt",
    "MIDI kaydı",
];

/// Komut listesinin geçmiş etiketi.
pub fn label_for(cmds: &[SeqCommand]) -> String {
    match cmds {
        [one] => one.label().to_string(),
        _ => "Oturumu düzenle".to_string(),
    }
}

type R<T> = Result<T, String>;

pub(crate) fn track_idx(s: &Session, r: &str) -> R<usize> {
    match s.resolve(r) {
        Some(TrackRef::Track(i)) => Ok(i),
        Some(TrackRef::Master) => Err("bu işlem master kanalında yapılamaz".into()),
        None => Err(format!("kanal bulunamadı: {r}")),
    }
}

/// Kanalın mikser bölümü (master dahil).
fn channel_mut<'a>(s: &'a mut Session, r: &str) -> R<&'a mut Channel> {
    match s.resolve(r) {
        Some(TrackRef::Master) => Ok(&mut s.master),
        Some(TrackRef::Track(i)) => Ok(&mut s.tracks[i].ch),
        None => Err(format!("kanal bulunamadı: {r}")),
    }
}

fn channel<'a>(s: &'a Session, r: &str) -> R<&'a Channel> {
    match s.resolve(r) {
        Some(TrackRef::Master) => Ok(&s.master),
        Some(TrackRef::Track(i)) => Ok(&s.tracks[i].ch),
        None => Err(format!("kanal bulunamadı: {r}")),
    }
}

pub fn clip_idx(s: &Session, r: &str) -> R<(usize, usize)> {
    s.resolve_clip(r).ok_or_else(|| format!("klip bulunamadı: {r}"))
}

/// Insert başvurusu: kimlik, kısa kimlik, 1'den başlayan sıra ya da efekt türü adı.
fn insert_idx(ch: &Channel, r: &str) -> R<usize> {
    let r = r.trim();
    if let Ok(u) = uuid::Uuid::parse_str(r)
        && let Some(i) = ch.inserts.iter().position(|x| x.effect.id.0 == u)
    {
        return Ok(i);
    }
    if let Some(i) =
        ch.inserts.iter().position(|x| x.effect.id.0.simple().to_string().starts_with(r))
        && r.len() >= 6
    {
        return Ok(i);
    }
    if let Ok(n) = r.parse::<usize>()
        && n >= 1
        && n <= ch.inserts.len()
    {
        return Ok(n - 1);
    }
    if let Some(k) = parse_kind(r)
        && let Some(i) = ch.inserts.iter().position(|x| x.effect.kind == k)
    {
        return Ok(i);
    }
    Err(format!("efekt bulunamadı: {r}"))
}

fn send_idx(s: &Session, ch: &Channel, r: &str) -> R<usize> {
    let r = r.trim();
    if let Ok(u) = uuid::Uuid::parse_str(r)
        && let Some(i) = ch.sends.iter().position(|x| x.id.0 == u)
    {
        return Ok(i);
    }
    if let Some(i) = ch.sends.iter().position(|x| x.id.short() == r) {
        return Ok(i);
    }
    // Hedef kanalın adı / sırası
    if let Some(TrackRef::Track(t)) = s.resolve(r) {
        let id = s.tracks[t].id;
        if let Some(i) = ch.sends.iter().position(|x| x.target == id) {
            return Ok(i);
        }
    }
    if let Ok(n) = r.parse::<usize>()
        && n >= 1
        && n <= ch.sends.len()
    {
        return Ok(n - 1);
    }
    Err(format!("gönderim bulunamadı: {r}"))
}

/// Efekt türü adı.
pub fn parse_kind(name: &str) -> Option<AudioEffectKind> {
    let n = name.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    Some(match n.as_str() {
        "eq" | "equalizer" => AudioEffectKind::Eq,
        "compressor" | "comp" => AudioEffectKind::Compressor,
        "limiter" => AudioEffectKind::Limiter,
        "reverb" => AudioEffectKind::Reverb,
        "de_esser" | "deesser" => AudioEffectKind::DeEsser,
        "gate" | "noise_gate" => AudioEffectKind::Gate,
        "spectral_denoise" | "denoise" => AudioEffectKind::SpectralDenoise,
        "hum_removal" | "hum" => AudioEffectKind::HumRemoval,
        "plugin" | "clap" | "vst3" => AudioEffectKind::Plugin,
        _ => return None,
    })
}

/// Efekt türünün komut adı.
pub fn kind_name(k: AudioEffectKind) -> &'static str {
    match k {
        AudioEffectKind::Eq => "eq",
        AudioEffectKind::Compressor => "compressor",
        AudioEffectKind::Limiter => "limiter",
        AudioEffectKind::Reverb => "reverb",
        AudioEffectKind::DeEsser => "de_esser",
        AudioEffectKind::Gate => "gate",
        AudioEffectKind::SpectralDenoise => "spectral_denoise",
        AudioEffectKind::HumRemoval => "hum_removal",
        AudioEffectKind::Plugin => "plugin",
    }
}

fn resolve_target(s: &Session, r: &str, t: &TargetArg) -> R<AutoTarget> {
    Ok(match t {
        TargetArg::Simple(n) => match n.to_ascii_lowercase().as_str() {
            "volume" | "ses" => AutoTarget::Volume,
            "pan" => AutoTarget::Pan,
            "mute" => AutoTarget::Mute,
            other => return Err(format!("bilinmeyen otomasyon hedefi: {other}")),
        },
        TargetArg::Send { send } => {
            let ch = channel(s, r)?;
            let i = send_idx(s, ch, send)?;
            AutoTarget::Send { send: ch.sends[i].id }
        }
        TargetArg::Param { insert, param } => {
            let ch = channel(s, r)?;
            let i = insert_idx(ch, insert)?;
            AutoTarget::Param { insert: ch.inserts[i].effect.id, key: param.clone() }
        }
        TargetArg::Inst { instrument } => {
            let Some(TrackRef::Track(i)) = s.resolve(r) else {
                return Err(format!("enstrüman kanalı bulunamadı: {r}"));
            };
            let inst = s.tracks[i].instrument.as_ref().ok_or("kanalda enstrüman yok")?;
            if inst.kind != crate::model::InstrumentKind::Plugin
                && crate::instruments::param_def(inst.kind, instrument).is_none()
            {
                return Err(format!("bilinmeyen enstrüman parametresi: {instrument}"));
            }
            AutoTarget::Instrument { key: instrument.clone() }
        }
    })
}

fn lanes_mut<'a>(s: &'a mut Session, r: &str) -> R<&'a mut Vec<AutoLane>> {
    match s.resolve(r) {
        Some(TrackRef::Master) => Ok(&mut s.master_automation),
        Some(TrackRef::Track(i)) => Ok(&mut s.tracks[i].automation),
        None => Err(format!("kanal bulunamadı: {r}")),
    }
}

fn lane_mut<'a>(lanes: &'a mut Vec<AutoLane>, target: &AutoTarget) -> &'a mut AutoLane {
    if let Some(i) = lanes.iter().position(|l| &l.target == target) {
        return &mut lanes[i];
    }
    lanes.push(AutoLane::new(target.clone()));
    lanes.last_mut().expect("az önce eklendi")
}

fn clamp_value(target: &AutoTarget, v: f32) -> f32 {
    let (lo, hi) = target.range();
    v.clamp(lo, hi)
}

fn check_output(s: &Session, i: usize, out: Output) -> R<()> {
    if let Output::Track(id) = out {
        let j = s.track_index(id).ok_or("çıkış kanalı bulunamadı")?;
        if j == i {
            return Err("kanal kendisine çıkış veremez".into());
        }
        if !s.tracks[j].kind.is_bus() {
            return Err("çıkış yalnız bus ya da klasör kanalı olabilir".into());
        }
        if s.reaches(j, i) {
            return Err("bu yönlendirme bir döngü oluşturur".into());
        }
    }
    Ok(())
}

fn parse_output(s: &Session, r: &str) -> R<Output> {
    let r = r.trim();
    if r.eq_ignore_ascii_case("none") || r.is_empty() {
        return Ok(Output::None);
    }
    match s.resolve(r) {
        Some(TrackRef::Master) => Ok(Output::Master),
        Some(TrackRef::Track(i)) => Ok(Output::Track(s.tracks[i].id)),
        None => Err(format!("kanal bulunamadı: {r}")),
    }
}

/// Ses dosyasını oturum hızında kaynağa çevirir.
pub fn load_source(path: &std::path::Path, rate: u32) -> R<Source> {
    let mut doc = regina_wave::file::open(path).map_err(|e| e.to_string())?;
    if doc.sample_rate != rate {
        regina_wave::ops::resample(&mut doc, rate);
    }
    if doc.has_rack() {
        doc = doc.rendered();
    }
    let mut src = Source::new(doc.name.clone(), doc.channels.into_iter().take(2).collect());
    src.path = Some(path.to_path_buf());
    Ok(src)
}

pub(crate) fn split_one(s: &Session, c: &Clip, at: i64) -> Option<(Clip, Clip)> {
    if at <= c.start || at >= c.end() {
        return None;
    }
    if c.is_midi() {
        let (b0, _) = s.clip_beats(c);
        let mut left = c.clone();
        let mut right = c.clone();
        left.length = at - c.start;
        right.id = ClipId::new();
        right.start = at;
        right.length = c.end() - at;
        right.beat_offset = c.beat_offset + s.tempo.beat_at_samples(at, s.sample_rate) - b0;
        return Some((left, right));
    }
    let mut left = c.clone();
    let mut right = c.clone();
    left.length = at - c.start;
    left.fade_out = 0;
    left.fade_in = left.fade_in.min(left.length);
    right.id = ClipId::new();
    right.start = at;
    right.offset = c.offset + ((at - c.start) as f64 / c.stretch).round() as i64;
    right.length = c.end() - at;
    right.fade_in = 0;
    right.fade_out = right.fade_out.min(right.length);
    Some((left, right))
}

fn apply_one(s: &mut Session, cmd: &SeqCommand, ctx: &Ctx) -> R<Value> {
    use SeqCommand as C;
    match cmd {
        C::AddTrack { kind, name, index, parent } => {
            let n = s.tracks.iter().filter(|t| t.kind == *kind).count() + 1;
            let default = match kind {
                TrackKind::Audio => format!("Ses {n}"),
                TrackKind::Instrument => format!("Enstrüman {n}"),
                TrackKind::Bus => format!("Bus {n}"),
                TrackKind::Folder => format!("Klasör {n}"),
            };
            let mut t = Track::new(name.clone().unwrap_or(default), *kind);
            t.color = s.next_color();
            if let Some(p) = parent {
                let pi = track_idx(s, p)?;
                if s.tracks[pi].kind != TrackKind::Folder {
                    return Err("üst kanal klasör olmalı".into());
                }
                t.parent = Some(s.tracks[pi].id);
            }
            let id = t.id;
            let at = index.unwrap_or(s.tracks.len()).min(s.tracks.len());
            s.tracks.insert(at, t);
            Ok(json!({"track": id.to_string(), "index": at + 1}))
        }
        C::DeleteTrack { track } => {
            let i = track_idx(s, track)?;
            let id = s.tracks[i].id;
            s.tracks.remove(i);
            // Başvuruları temizle
            for t in &mut s.tracks {
                if t.parent == Some(id) {
                    t.parent = None;
                }
                if t.ch.output == Output::Track(id) {
                    t.ch.output = Output::Master;
                }
                t.ch.sends.retain(|x| x.target != id);
                for ins in &mut t.ch.inserts {
                    if ins.sidechain == Some(id) {
                        ins.sidechain = None;
                    }
                }
            }
            for ins in &mut s.master.inserts {
                if ins.sidechain == Some(id) {
                    ins.sidechain = None;
                }
            }
            s.prune_sources();
            Ok(json!({"deleted": id.to_string()}))
        }
        C::SetTrack { track, patch } => {
            if let Some(TrackRef::Master) = s.resolve(track) {
                let m = &mut s.master;
                if let Some(v) = patch.volume_db {
                    m.volume_db = v.clamp(MIN_DB, MAX_DB);
                }
                if let Some(v) = patch.pan {
                    m.pan = v.clamp(-1.0, 1.0);
                }
                if let Some(v) = patch.mute {
                    m.mute = v;
                }
                if let Some(v) = patch.phase {
                    m.phase = v;
                }
                return Ok(json!({"track": "master"}));
            }
            let i = track_idx(s, track)?;
            if let Some(o) = &patch.output {
                let out = parse_output(s, o)?;
                check_output(s, i, out)?;
                s.tracks[i].ch.output = out;
            }
            if let Some(p) = &patch.parent {
                if p.trim().is_empty() {
                    s.tracks[i].parent = None;
                } else {
                    let pi = track_idx(s, p)?;
                    if s.tracks[pi].kind != TrackKind::Folder || pi == i {
                        return Err("üst kanal başka bir klasör olmalı".into());
                    }
                    if s.reaches(pi, i) {
                        return Err("bu yönlendirme bir döngü oluşturur".into());
                    }
                    s.tracks[i].parent = Some(s.tracks[pi].id);
                }
            }
            let t = &mut s.tracks[i];
            if let Some(n) = &patch.name {
                let n = n.trim();
                if n.is_empty() {
                    return Err("ad boş olamaz".into());
                }
                t.name = n.to_string();
            }
            if let Some(c) = patch.color {
                t.color = c;
            }
            if let Some(v) = patch.volume_db {
                t.ch.volume_db = v.clamp(MIN_DB, MAX_DB);
            }
            if let Some(v) = patch.pan {
                t.ch.pan = v.clamp(-1.0, 1.0);
            }
            if let Some(v) = patch.mute {
                t.ch.mute = v;
            }
            if let Some(v) = patch.solo {
                t.ch.solo = v;
            }
            if let Some(v) = patch.phase {
                t.ch.phase = v;
            }
            if let Some(v) = patch.arm {
                if v && !t.kind.has_clips() {
                    return Err("yalnız ses kanalları kayda hazırlanabilir".into());
                }
                t.arm = v;
            }
            if let Some(v) = patch.monitor {
                t.monitor = v;
            }
            if let Some(v) = patch.input {
                t.input = v;
            }
            if let Some(v) = patch.height {
                t.height = v.clamp(32.0, 400.0);
            }
            if let Some(v) = patch.collapsed {
                t.collapsed = v;
            }
            Ok(json!({"track": t.id.to_string()}))
        }
        C::MoveTrack { track, index } => {
            let i = track_idx(s, track)?;
            let t = s.tracks.remove(i);
            let at = (*index).min(s.tracks.len());
            s.tracks.insert(at, t);
            Ok(json!({"index": at + 1}))
        }
        C::ImportAudio { path, track, at, name } => {
            let src = load_source(std::path::Path::new(path), s.sample_rate)?;
            let ti = match track {
                Some(r) => track_idx(s, r)?,
                None => {
                    let mut t = Track::new(
                        name.clone().unwrap_or_else(|| src.name.clone()),
                        TrackKind::Audio,
                    );
                    t.color = s.next_color();
                    s.tracks.push(t);
                    s.tracks.len() - 1
                }
            };
            if !s.tracks[ti].kind.has_clips() {
                return Err("klip yalnız ses kanalına eklenebilir".into());
            }
            let start = at.map(|p| p.resolve(s)).unwrap_or(0).max(0);
            let mut clip = Clip::new(&src, start);
            if let Some(n) = name {
                clip.name = n.clone();
            }
            let (cid, sid, len) = (clip.id, src.id, clip.length);
            s.sources.insert(src);
            let t = &mut s.tracks[ti];
            t.clips.push(clip);
            t.sort_clips();
            Ok(json!({
                "clip": cid.to_string(),
                "track": t.id.to_string(),
                "source": sid.to_string(),
                "length": len as f64 / s.sample_rate as f64,
            }))
        }
        C::AddClip { source, track, at, offset, length } => {
            let sid = match uuid::Uuid::parse_str(source.trim()) {
                Ok(u) if s.sources.get(crate::model::SourceId(u)).is_some() => {
                    crate::model::SourceId(u)
                }
                _ => {
                    let (ti, ci) = clip_idx(s, source)?;
                    s.tracks[ti].clips[ci].source
                }
            };
            let src = s.sources.get(sid).ok_or("kaynak bulunamadı")?.clone();
            let ti = track_idx(s, track)?;
            if !s.tracks[ti].kind.has_clips() {
                return Err("klip yalnız ses kanalına eklenebilir".into());
            }
            let start = at.resolve(s).max(0);
            let mut c = Clip::new(&src, start);
            if let Some(o) = offset {
                c.offset = o.resolve(s, start).clamp(0, src.frames());
            }
            c.length = match length {
                Some(l) => l.resolve(s, start).clamp(1, c.max_length(src.frames()).max(1)),
                None => c.max_length(src.frames()),
            };
            let id = c.id;
            s.tracks[ti].clips.push(c);
            s.tracks[ti].sort_clips();
            Ok(json!({"clip": id.to_string()}))
        }
        C::SetClip { clip, patch } => {
            let (mut ti, ci) = clip_idx(s, clip)?;
            let mut c = s.tracks[ti].clips[ci].clone();
            let src_frames = if c.is_midi() {
                if patch.stretch.is_some() || patch.offset.is_some() {
                    return Err("MIDI klibinde stretch / offset yok (beat_offset kullanın)".into());
                }
                i64::MAX / 4
            } else {
                s.sources.get(c.source).map(|x| x.frames()).ok_or("kaynak bulunamadı")?
            };
            if let Some(b) = patch.beat_offset {
                if !c.is_midi() {
                    return Err("beat_offset yalnız MIDI klibinde".into());
                }
                c.beat_offset = b.max(0.0);
            }
            if let Some(n) = &patch.name {
                c.name = n.clone();
            }
            if let Some(st) = patch.stretch {
                let st = st.clamp(0.25, 4.0);
                c.length = ((c.length as f64) * st / c.stretch).round() as i64;
                c.fade_in = ((c.fade_in as f64) * st / c.stretch).round() as i64;
                c.fade_out = ((c.fade_out as f64) * st / c.stretch).round() as i64;
                c.stretch = st;
            }
            if let Some(p) = patch.start {
                c.start = p.resolve(s).max(0);
            }
            if let Some(o) = patch.offset {
                c.offset = o.resolve(s, c.start).clamp(0, src_frames);
            }
            let max_len = if c.is_midi() { i64::MAX / 4 } else { c.max_length(src_frames).max(1) };
            if let Some(l) = patch.length {
                c.length = l.resolve(s, c.start).clamp(1, max_len);
            }
            c.length = c.length.clamp(1, max_len);
            if let Some(g) = patch.gain_db {
                c.gain_db = g.clamp(MIN_DB, 24.0);
            }
            if let Some(m) = patch.muted {
                c.muted = m;
            }
            if let Some(f) = patch.fade_in {
                c.fade_in = f.resolve(s, c.start).clamp(0, c.length);
            }
            if let Some(f) = patch.fade_out {
                c.fade_out = f.resolve(s, c.start).clamp(0, c.length);
            }
            if let Some(sh) = patch.fade_in_shape {
                c.fade_in_shape = sh;
            }
            if let Some(sh) = patch.fade_out_shape {
                c.fade_out_shape = sh;
            }
            s.tracks[ti].clips.remove(ci);
            if let Some(tr) = &patch.track {
                let nt = track_idx(s, tr)?;
                if !s.tracks[nt].kind.has_clips() {
                    return Err("klip yalnız ses kanalına taşınabilir".into());
                }
                ti = nt;
                c.take = None;
            }
            let id = c.id;
            s.tracks[ti].clips.push(c);
            s.tracks[ti].sort_clips();
            Ok(json!({"clip": id.to_string()}))
        }
        C::MoveClips { clips, by, to, track } => {
            let mut idx = Vec::new();
            for r in clips {
                idx.push(clip_idx(s, r)?);
            }
            if idx.is_empty() {
                return Ok(json!({"moved": 0}));
            }
            let first = idx.iter().map(|(t, c)| s.tracks[*t].clips[*c].start).min().unwrap_or(0);
            let delta = match (by, to) {
                (_, Some(p)) => p.resolve(s) - first,
                (Some(b), None) => s.samples(*b),
                (None, None) => 0,
            };
            let delta = delta.max(-first);
            let dest = match track {
                Some(r) => {
                    let d = track_idx(s, r)?;
                    if !s.tracks[d].kind.has_clips() {
                        return Err("klip yalnız ses kanalına taşınabilir".into());
                    }
                    Some(d)
                }
                None => None,
            };
            let ids: Vec<ClipId> = idx.iter().map(|(t, c)| s.tracks[*t].clips[*c].id).collect();
            let mut moved = Vec::new();
            for id in &ids {
                if let Some((ti, ci)) = s.find_clip(*id) {
                    let mut c = s.tracks[ti].clips.remove(ci);
                    c.start += delta;
                    if dest.is_some_and(|d| d != ti) {
                        c.take = None;
                    }
                    moved.push((dest.unwrap_or(ti), c));
                }
            }
            for (ti, c) in moved {
                s.tracks[ti].clips.push(c);
                s.tracks[ti].sort_clips();
            }
            Ok(json!({"moved": ids.len(), "by": delta as f64 / s.sample_rate as f64}))
        }
        C::SplitClips { at, clips, track } => {
            let t = at.resolve(s);
            let only_track = match track {
                Some(r) => Some(track_idx(s, r)?),
                None => None,
            };
            let mut targets: Vec<ClipId> = Vec::new();
            match clips {
                Some(list) => {
                    for r in list {
                        let (ti, ci) = clip_idx(s, r)?;
                        targets.push(s.tracks[ti].clips[ci].id);
                    }
                }
                None => {
                    for (ti, tr) in s.tracks.iter().enumerate() {
                        if only_track.is_some_and(|o| o != ti) {
                            continue;
                        }
                        targets.extend(
                            tr.clips.iter().filter(|c| c.start < t && c.end() > t).map(|c| c.id),
                        );
                    }
                }
            }
            // Take grubunun öteki take'leri de aynı yerden bölünür
            let mut groups: Vec<(usize, TakeGroup)> = Vec::new();
            for id in &targets {
                if let Some((ti, ci)) = s.find_clip(*id)
                    && let Some(tk) = s.tracks[ti].clips[ci].take
                    && !groups.contains(&(ti, tk.group))
                {
                    groups.push((ti, tk.group));
                }
            }
            for (ti, g) in &groups {
                for c in &s.tracks[*ti].clips {
                    if c.take.is_some_and(|x| x.group == *g) && !targets.contains(&c.id) {
                        targets.push(c.id);
                    }
                }
            }
            let new_groups: Vec<(TakeGroup, TakeGroup)> =
                groups.iter().map(|(_, g)| (*g, TakeGroup::new())).collect();
            let mut out = Vec::new();
            for id in targets {
                let Some((ti, ci)) = s.find_clip(id) else { continue };
                let Some((l, mut r)) = split_one(s, &s.tracks[ti].clips[ci], t) else { continue };
                if let Some(tk) = &mut r.take
                    && let Some((_, ng)) = new_groups.iter().find(|(o, _)| *o == tk.group)
                {
                    tk.group = *ng;
                }
                out.push(r.id.to_string());
                s.tracks[ti].clips[ci] = l;
                s.tracks[ti].clips.push(r);
                s.tracks[ti].sort_clips();
            }
            Ok(json!({"new_clips": out}))
        }
        C::DeleteClips { clips } => {
            let mut ids = Vec::new();
            for r in clips {
                let (ti, ci) = clip_idx(s, r)?;
                ids.push(s.tracks[ti].clips[ci].id);
            }
            for id in &ids {
                if let Some((ti, ci)) = s.find_clip(*id) {
                    let c = s.tracks[ti].clips.remove(ci);
                    // Etkin take silinirse gruptaki bir başkası etkin olur
                    if let Some(tk) = c.take.filter(|t| t.active)
                        && let Some(o) = s.tracks[ti]
                            .clips
                            .iter_mut()
                            .find(|o| o.take.is_some_and(|x| x.group == tk.group))
                        && let Some(ot) = &mut o.take
                    {
                        ot.active = true;
                    }
                }
            }
            s.prune_sources();
            Ok(json!({"deleted": ids.len()}))
        }
        C::DuplicateClips { clips, by } => {
            let mut idx = Vec::new();
            for r in clips {
                idx.push(clip_idx(s, r)?);
            }
            if idx.is_empty() {
                return Ok(json!({"clips": []}));
            }
            let lo = idx.iter().map(|(t, c)| s.tracks[*t].clips[*c].start).min().unwrap_or(0);
            let hi = idx.iter().map(|(t, c)| s.tracks[*t].clips[*c].end()).max().unwrap_or(0);
            let delta = by.map(|b| s.samples(b)).unwrap_or(hi - lo).max(-lo);
            let mut out = Vec::new();
            let copies: Vec<(usize, Clip)> = idx
                .iter()
                .map(|(t, c)| {
                    let mut n = s.tracks[*t].clips[*c].clone();
                    n.id = ClipId::new();
                    n.start += delta;
                    n.take = None;
                    (*t, n)
                })
                .collect();
            for (t, c) in copies {
                out.push(c.id.to_string());
                s.tracks[t].clips.push(c);
                s.tracks[t].sort_clips();
            }
            Ok(json!({"clips": out}))
        }
        C::Crossfade { a, b, shape } => {
            let (ta, ca) = clip_idx(s, a)?;
            let (tb, cb) = clip_idx(s, b)?;
            if ta != tb {
                return Err("çapraz geçiş için klipler aynı kanalda olmalı".into());
            }
            let (x, y) = {
                let (p, q) = (&s.tracks[ta].clips[ca], &s.tracks[tb].clips[cb]);
                if p.start <= q.start { (ca, cb) } else { (cb, ca) }
            };
            let (first_end, second_start) =
                (s.tracks[ta].clips[x].end(), s.tracks[ta].clips[y].start);
            let overlap = first_end - second_start;
            if overlap <= 0 {
                return Err("klipler örtüşmüyor: önce birini diğerinin üstüne kaydırın".into());
            }
            let sh = shape.unwrap_or(FadeShape::EqualPower);
            let t = &mut s.tracks[ta];
            let ov1 = overlap.min(t.clips[x].length);
            t.clips[x].fade_out = ov1;
            t.clips[x].fade_out_shape = sh;
            let ov2 = overlap.min(t.clips[y].length);
            t.clips[y].fade_in = ov2;
            t.clips[y].fade_in_shape = sh;
            Ok(json!({"length": overlap as f64 / s.sample_rate as f64}))
        }
        C::SelectTake { clip } => {
            let (ti, ci) = clip_idx(s, clip)?;
            let Some(tk) = s.tracks[ti].clips[ci].take else {
                return Err("klip bir take grubunda değil".into());
            };
            let id = s.tracks[ti].clips[ci].id;
            for c in &mut s.tracks[ti].clips {
                if let Some(t) = &mut c.take
                    && t.group == tk.group
                {
                    t.active = c.id == id;
                }
            }
            Ok(json!({"take": tk.index}))
        }
        C::AddInsert { track, effect, plugin, index, params, sidechain } => {
            let kind = parse_kind(effect).ok_or_else(|| format!("bilinmeyen efekt: {effect}"))?;
            let mut e = AudioEffect::new(kind);
            if kind == AudioEffectKind::Plugin {
                let p = plugin.as_ref().ok_or("eklenti için plugin.path gerekli")?;
                e.plugin = Some((PathBuf::from(&p.path), p.id.clone()));
            }
            for (k, v) in params {
                if !v.is_finite() {
                    return Err(format!("geçersiz parametre: {k}"));
                }
                e.params.insert(k.clone(), *v);
            }
            let sc = match sidechain {
                Some(r) if !r.trim().is_empty() => {
                    let ki = track_idx(s, r)?;
                    Some(s.tracks[ki].id)
                }
                _ => None,
            };
            if let (Some(k), Some(TrackRef::Track(i))) = (sc, s.resolve(track))
                && (s.tracks[i].id == k || s.reaches(i, s.track_index(k).unwrap_or(i)))
            {
                return Err("yan zincir bir döngü oluşturur".into());
            }
            let id = e.id;
            let ch = channel_mut(s, track)?;
            let at = index.unwrap_or(ch.inserts.len()).min(ch.inserts.len());
            ch.inserts.insert(at, Insert { effect: e, sidechain: sc });
            Ok(json!({"insert": id.0.to_string(), "index": at + 1}))
        }
        C::SetInsert { track, insert, patch } => {
            let sc = match &patch.sidechain {
                Some(r) if r.trim().is_empty() => Some(None),
                Some(r) => {
                    let ki = track_idx(s, r)?;
                    if let Some(TrackRef::Track(i)) = s.resolve(track)
                        && (ki == i || s.reaches(i, ki))
                    {
                        return Err("yan zincir bir döngü oluşturur".into());
                    }
                    Some(Some(s.tracks[ki].id))
                }
                None => None,
            };
            let ch = channel_mut(s, track)?;
            let i = insert_idx(ch, insert)?;
            let ins = &mut ch.inserts[i];
            if let Some(e) = patch.enabled {
                ins.effect.enabled = e;
            }
            for (k, v) in &patch.params {
                if !v.is_finite() {
                    return Err(format!("geçersiz parametre: {k}"));
                }
                let v = match ins.effect.kind.params().iter().find(|p| p.key == k) {
                    Some(p) => v.clamp(p.min, p.max),
                    None => *v,
                };
                ins.effect.params.insert(k.clone(), v);
            }
            if let Some(sc) = sc {
                ins.sidechain = sc;
            }
            Ok(json!({"insert": ins.effect.id.0.to_string()}))
        }
        C::RemoveInsert { track, insert } => {
            let ch = channel_mut(s, track)?;
            let i = insert_idx(ch, insert)?;
            let id = ch.inserts.remove(i).effect.id;
            // Parametre otomasyonu da gider
            let target_lanes = lanes_mut(s, track)?;
            target_lanes.retain(
                |l| !matches!(&l.target, AutoTarget::Param { insert, .. } if *insert == id),
            );
            Ok(json!({"removed": id.0.to_string()}))
        }
        C::MoveInsert { track, insert, index } => {
            let ch = channel_mut(s, track)?;
            let i = insert_idx(ch, insert)?;
            let e = ch.inserts.remove(i);
            let at = (*index).min(ch.inserts.len());
            ch.inserts.insert(at, e);
            Ok(json!({"index": at + 1}))
        }
        C::AddSend { track, target, level_db, pre_fader } => {
            let i = track_idx(s, track)?;
            let j = track_idx(s, target)?;
            if !s.tracks[j].kind.is_bus() {
                return Err("gönderim hedefi bus ya da klasör kanalı olmalı".into());
            }
            if i == j || s.reaches(j, i) {
                return Err("bu gönderim bir döngü oluşturur".into());
            }
            let id = SendId::new();
            let target = s.tracks[j].id;
            s.tracks[i].ch.sends.push(crate::model::Send {
                id,
                target,
                level_db: level_db.unwrap_or(-6.0).clamp(MIN_DB, MAX_DB),
                pre_fader: *pre_fader,
                mute: false,
            });
            Ok(json!({"send": id.to_string()}))
        }
        C::SetSend { track, send, patch } => {
            let i = track_idx(s, track)?;
            let k = send_idx(s, &s.tracks[i].ch, send)?;
            if let Some(tg) = &patch.target {
                let j = track_idx(s, tg)?;
                if !s.tracks[j].kind.is_bus() || i == j || s.reaches(j, i) {
                    return Err("geçersiz gönderim hedefi".into());
                }
                s.tracks[i].ch.sends[k].target = s.tracks[j].id;
            }
            let x = &mut s.tracks[i].ch.sends[k];
            if let Some(v) = patch.level_db {
                x.level_db = v.clamp(MIN_DB, MAX_DB);
            }
            if let Some(v) = patch.pre_fader {
                x.pre_fader = v;
            }
            if let Some(v) = patch.mute {
                x.mute = v;
            }
            Ok(json!({"send": x.id.to_string()}))
        }
        C::RemoveSend { track, send } => {
            let i = track_idx(s, track)?;
            let k = send_idx(s, &s.tracks[i].ch, send)?;
            let id = s.tracks[i].ch.sends.remove(k).id;
            s.tracks[i]
                .automation
                .retain(|l| !matches!(&l.target, AutoTarget::Send { send } if *send == id));
            Ok(json!({"removed": id.to_string()}))
        }
        C::SetTempo { bpm, at, num, den } => {
            let pos = at.map(|p| p.resolve(s)).unwrap_or(0).max(0);
            let beat = if pos == 0 { 0.0 } else { s.tempo.beat_at_samples(pos, s.sample_rate) };
            let cur = *s.tempo.at_beat(beat);
            let p = TempoPoint {
                beat,
                bpm: bpm.unwrap_or(cur.bpm),
                num: num.unwrap_or(cur.num),
                den: den.unwrap_or(cur.den),
            };
            if !p.bpm.is_finite() || p.bpm <= 0.0 {
                return Err("geçersiz tempo".into());
            }
            let old = s.tempo.clone();
            s.tempo.set(p);
            crate::music::follow_tempo(s, &old);
            Ok(json!({"bpm": s.tempo.at_beat(beat).bpm, "beat": beat}))
        }
        C::RemoveTempo { index } => {
            if *index <= 1 || *index > s.tempo.points.len() {
                return Err("bu tempo noktası silinemez".into());
            }
            let old = s.tempo.clone();
            s.tempo.points.remove(index - 1);
            crate::music::follow_tempo(s, &old);
            Ok(json!({"points": s.tempo.points.len()}))
        }
        C::AddAutomation { track, target, points, replace } => {
            let tg = resolve_target(s, track, target)?;
            let mut pts: Vec<AutoPoint> = points
                .iter()
                .map(|p| match *p {
                    PointArg::Pair(t, v) => AutoPoint {
                        pos: s.samples(t).max(0),
                        value: clamp_value(&tg, v),
                        step: false,
                    },
                    PointArg::Full { at, value, step } => AutoPoint {
                        pos: at.resolve(s).max(0),
                        value: clamp_value(&tg, value),
                        step,
                    },
                })
                .collect();
            if pts.iter().any(|p| !p.value.is_finite()) {
                return Err("geçersiz otomasyon değeri".into());
            }
            pts.sort_by_key(|p| p.pos);
            let lanes = lanes_mut(s, track)?;
            let lane = lane_mut(lanes, &tg);
            if *replace && let (Some(a), Some(b)) = (pts.first(), pts.last()) {
                let (a, b) = (a.pos, b.pos);
                lane.points.retain(|p| p.pos < a || p.pos > b);
            }
            lane.points.extend(pts);
            lane.tidy();
            if lane.mode == AutoMode::Off {
                lane.mode = AutoMode::Read;
            }
            Ok(json!({"points": lane.points.len()}))
        }
        C::ClearAutomation { track, target, from, to } => {
            let tg = resolve_target(s, track, target)?;
            let a = from.map(|p| p.resolve(s)).unwrap_or(i64::MIN);
            let b = to.map(|p| p.resolve(s)).unwrap_or(i64::MAX);
            let lanes = lanes_mut(s, track)?;
            if let Some(l) = lanes.iter_mut().find(|l| l.target == tg) {
                l.points.retain(|p| p.pos < a || p.pos > b);
            }
            lanes.retain(|l| !l.points.is_empty() || l.target == AutoTarget::Volume);
            Ok(json!({"ok": true}))
        }
        C::SetAutomationMode { track, target, mode } => {
            let tg = match target {
                Some(t) => Some(resolve_target(s, track, t)?),
                None => None,
            };
            let lanes = lanes_mut(s, track)?;
            match tg {
                Some(t) => lane_mut(lanes, &t).mode = *mode,
                None => {
                    if lanes.is_empty() {
                        lanes.push(AutoLane::new(AutoTarget::Volume));
                    }
                    for l in lanes.iter_mut() {
                        l.mode = *mode;
                    }
                }
            }
            Ok(json!({"mode": mode}))
        }
        C::SetLoop { start, end, on } => {
            let (a0, b0) = s.loop_range.unwrap_or((0, s.samples(4.0)));
            let a = start.map(|p| p.resolve(s)).unwrap_or(a0).max(0);
            let b = end.map(|p| p.resolve(s)).unwrap_or(b0);
            if b <= a {
                return Err("döngü sonu başından sonra olmalı".into());
            }
            s.loop_range = Some((a, b));
            if let Some(o) = on {
                s.loop_on = *o;
            } else if start.is_some() || end.is_some() {
                s.loop_on = true;
            }
            Ok(json!({"start": s.secs(a), "end": s.secs(b), "on": s.loop_on}))
        }
        C::SetPunch { start, end, on } => {
            let (a0, b0) = s.punch_range.unwrap_or((0, s.samples(4.0)));
            let a = start.map(|p| p.resolve(s)).unwrap_or(a0).max(0);
            let b = end.map(|p| p.resolve(s)).unwrap_or(b0);
            if b <= a {
                return Err("punch sonu başından sonra olmalı".into());
            }
            s.punch_range = Some((a, b));
            if let Some(o) = on {
                s.punch_on = *o;
            } else if start.is_some() || end.is_some() {
                s.punch_on = true;
            }
            Ok(json!({"start": s.secs(a), "end": s.secs(b), "on": s.punch_on}))
        }
        C::AddMarker { at, name } => {
            let id = MarkerId::new();
            let pos = at.resolve(s).max(0);
            let name = if name.trim().is_empty() {
                format!("İşaretçi {}", s.markers.len() + 1)
            } else {
                name.clone()
            };
            s.markers.push(SeqMarker { id, pos, name });
            s.markers.sort_by_key(|m| m.pos);
            Ok(json!({"marker": id.to_string()}))
        }
        C::DeleteMarker { marker } => {
            let r = marker.trim();
            let i = s
                .markers
                .iter()
                .position(|m| {
                    m.id.to_string() == r || m.id.short() == r || m.name.eq_ignore_ascii_case(r)
                })
                .or_else(|| {
                    r.parse::<usize>()
                        .ok()
                        .filter(|n| *n >= 1 && *n <= s.markers.len())
                        .map(|n| n - 1)
                })
                .ok_or_else(|| format!("işaretçi bulunamadı: {r}"))?;
            s.markers.remove(i);
            Ok(json!({"ok": true}))
        }
        C::SetVideo { path, offset } => {
            match path {
                Some(p) if p.trim().is_empty() => s.video = None,
                Some(p) => {
                    let off = offset.map(|o| o.resolve(s)).unwrap_or(0);
                    s.video = Some(VideoRef { path: PathBuf::from(p), offset: off });
                }
                None => {
                    if let (Some(v), Some(o)) = (&mut s.video, offset) {
                        let off = o.resolve(&Session::new("", s.sample_rate));
                        v.offset = off;
                    }
                }
            }
            Ok(json!({"video": s.video.as_ref().map(|v| v.path.display().to_string())}))
        }
        C::SetMetronome { on } => {
            s.metronome = *on;
            Ok(json!({"metronome": on}))
        }
        C::FreezeTrack { track } => {
            let i = track_idx(s, track)?;
            if !s.tracks[i].kind.has_clips() {
                return Err("yalnız ses kanalları dondurulabilir".into());
            }
            if s.tracks[i].frozen.is_some() {
                return Ok(json!({"frozen": true}));
            }
            let (src, start) = crate::render::freeze(s, i, ctx.plugins)?;
            let sid = s.sources.insert(src);
            s.tracks[i].frozen = Some(crate::model::Frozen { source: sid, start });
            Ok(json!({"frozen": true, "source": sid.to_string()}))
        }
        C::UnfreezeTrack { track } => {
            let i = track_idx(s, track)?;
            s.tracks[i].frozen = None;
            s.prune_sources();
            Ok(json!({"frozen": false}))
        }
        C::Rename { name } => {
            let n = name.trim();
            if n.is_empty() {
                return Err("ad boş olamaz".into());
            }
            s.name = n.to_string();
            Ok(json!({"name": n}))
        }
        _ => crate::music::apply(s, cmd).unwrap_or_else(|| Err("bilinmeyen komut".into())),
    }
}

/// Komutları sırayla uygular; hata olursa oturum değişmeden kalır.
pub fn apply_all_with(
    s: &mut Session,
    cmds: &[SeqCommand],
    ctx: &Ctx,
) -> Result<Vec<Value>, CommandError> {
    let before = s.clone();
    let mut out = Vec::with_capacity(cmds.len());
    for (index, c) in cmds.iter().enumerate() {
        match apply_one(s, c, ctx) {
            Ok(v) => out.push(v),
            Err(message) => {
                *s = before;
                return Err(CommandError { index, message });
            }
        }
    }
    Ok(out)
}

pub fn apply_all(s: &mut Session, cmds: &[SeqCommand]) -> Result<Vec<Value>, CommandError> {
    apply_all_with(s, cmds, &Ctx::default())
}

/// Kaydedilen take'leri kayda hazır kanallara klip olarak ekler. Döngü kaydında aynı aralığın
/// turları bir take grubu olur (son tur çalınır).
pub fn add_recording(
    s: &mut Session,
    armed: &[(crate::model::TrackId, usize, bool)],
    takes: &[crate::engine::RecTake],
    in_channels: usize,
) -> Vec<ClipId> {
    let ch = in_channels.max(1);
    let mut out = Vec::new();
    let mut stamp = 1;
    for (tid, c0, stereo) in armed {
        let Some(ti) = s.track_index(*tid) else { continue };
        let group = (takes.len() > 1).then(TakeGroup::new);
        for (k, take) in takes.iter().enumerate() {
            let frames = take.data.len() / ch;
            if frames == 0 {
                continue;
            }
            let a = (*c0).min(ch - 1);
            let b = if *stereo { (*c0 + 1).min(ch - 1) } else { a };
            let left: Vec<f32> = (0..frames).map(|f| take.data[f * ch + a]).collect();
            let mut chans = vec![regina_wave::samples::Samples::from_vec(left)];
            if *stereo && b != a {
                let right: Vec<f32> = (0..frames).map(|f| take.data[f * ch + b]).collect();
                chans.push(regina_wave::samples::Samples::from_vec(right));
            }
            let name = format!("{} kayıt {stamp}", s.tracks[ti].name);
            stamp += 1;
            let src = Source::new(name, chans);
            let mut clip = Clip::new(&src, take.start);
            if let Some(g) = group {
                clip.take =
                    Some(Take { group: g, index: k as u32 + 1, active: k + 1 == takes.len() });
            }
            out.push(clip.id);
            s.sources.insert(src);
            s.tracks[ti].clips.push(clip);
        }
        s.tracks[ti].sort_clips();
    }
    out
}

/// İnsert'in kimliği (UI kısayolu).
pub fn insert_id(ch: &Channel, r: &str) -> Option<EffectId> {
    insert_idx(ch, r).ok().map(|i| ch.inserts[i].effect.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize) -> Source {
        let data: Vec<f32> = (0..frames).map(|i| (i as f32 * 0.01).sin()).collect();
        Source::from_interleaved("ton", 1, &data)
    }

    fn cmds(j: &str) -> Vec<SeqCommand> {
        serde_json::from_str(j).expect("geçerli komutlar")
    }

    #[test]
    fn tracks_clips_split_crossfade_and_takes() {
        let mut s = Session::new("t", 48_000);
        let src = tone(96_000);
        let sid = s.sources.insert(src.clone());
        let out = apply_all(
            &mut s,
            &cmds(
                r#"[{"op":"add_track","name":"Vokal"},
                    {"op":"add_track","kind":"bus","name":"Yankı"},
                    {"op":"add_send","track":"Vokal","target":"Yankı","level_db":-12},
                    {"op":"add_insert","track":"Yankı","effect":"reverb"},
                    {"op":"set_track","track":"Vokal","patch":{"volume_db":-3,"pan":0.25}}]"#,
            ),
        )
        .expect("uygula");
        assert_eq!(out.len(), 5);
        assert_eq!(s.tracks[0].ch.sends.len(), 1);
        assert_eq!(s.tracks[1].ch.inserts[0].effect.kind, AudioEffectKind::Reverb);
        // Klip: 1. ölçüde (0 sn) 2 sn uzunluk
        let j = format!(
            r#"[{{"op":"add_clip","source":"{sid}","track":"Vokal","at":{{"bar":1}}}},
                {{"op":"split_clips","at":1.0}}]"#
        );
        let r = apply_all(&mut s, &cmds(&j)).expect("böl");
        let right = r[1]["new_clips"][0].as_str().expect("yeni klip").to_string();
        assert_eq!(s.tracks[0].clips.len(), 2);
        assert_eq!(s.tracks[0].clips[1].offset, 48_000);
        // Örtüşme yok → çapraz geçiş hata verir; sağ klibi 0.25 sn sola kaydırınca olur
        let left = s.tracks[0].clips[0].id.to_string();
        let bad = apply_all(
            &mut s,
            &cmds(&format!(r#"[{{"op":"crossfade","a":"{left}","b":"{right}"}}]"#)),
        );
        assert!(bad.is_err());
        apply_all(
            &mut s,
            &cmds(&format!(
                r#"[{{"op":"move_clips","clips":["{right}"],"by":-0.25}},
                    {{"op":"crossfade","a":"{left}","b":"{right}"}}]"#
            )),
        )
        .expect("çapraz geçiş");
        assert_eq!(s.tracks[0].clips[0].fade_out, 12_000);
        assert_eq!(s.tracks[0].clips[1].fade_in, 12_000);
        assert_eq!(s.tracks[0].clips[1].fade_in_shape, FadeShape::EqualPower);
        // Döngü yönlendirmesi reddedilir
        assert!(
            apply_all(
                &mut s,
                &cmds(r#"[{"op":"set_track","track":"Yankı","patch":{"output":"Vokal"}}]"#)
            )
            .is_err()
        );
        // Hata olunca hiçbir şey değişmez (hepsi ya da hiçbiri)
        let before = s.clone();
        assert!(
            apply_all(
                &mut s,
                &cmds(r#"[{"op":"rename","name":"Yeni"},{"op":"delete_track","track":"yok"}]"#)
            )
            .is_err()
        );
        assert_eq!(s, before);
        // Take'ler: iki tur kayıt
        let tid = s.tracks[0].id;
        let takes = vec![
            crate::engine::RecTake { start: 0, data: vec![0.1; 100] },
            crate::engine::RecTake { start: 0, data: vec![0.2; 100] },
        ];
        let ids = add_recording(&mut s, &[(tid, 0, false)], &takes, 1);
        assert_eq!(ids.len(), 2);
        let active: Vec<bool> =
            s.tracks[0].clips.iter().filter_map(|c| c.take.map(|t| t.active)).collect();
        assert_eq!(active.iter().filter(|a| **a).count(), 1);
        apply_all(&mut s, &cmds(&format!(r#"[{{"op":"select_take","clip":"{}"}}]"#, ids[0])))
            .expect("take");
        let (ti, ci) = s.find_clip(ids[0]).expect("klip");
        assert!(s.tracks[ti].clips[ci].take.is_some_and(|t| t.active));
    }

    #[test]
    fn automation_tempo_loop_and_positions() {
        let mut s = Session::new("t", 48_000);
        apply_all(
            &mut s,
            &cmds(
                r#"[{"op":"add_track","name":"A"},
                    {"op":"add_insert","track":"A","effect":"compressor"},
                    {"op":"set_tempo","bpm":90},
                    {"op":"add_automation","track":"A","target":"volume","points":[[0,-10],[2,0]]},
                    {"op":"add_automation","track":"A","target":{"insert":"compressor","param":"threshold"},"points":[{"at":{"bar":2},"value":-30}]},
                    {"op":"set_loop","start":{"bar":1},"end":{"bar":3}},
                    {"op":"add_marker","at":{"beat":4},"name":"Nakarat"}]"#,
            ),
        )
        .expect("uygula");
        let t = &s.tracks[0];
        assert_eq!(t.automation.len(), 2);
        assert_eq!(t.automation[0].value_at(48_000), Some(-5.0));
        // 90 BPM: 2. ölçü 4 vuruş = 2.666 sn
        let bar2 = (4.0 * 60.0 / 90.0 * 48_000.0f64).round() as i64;
        assert_eq!(t.automation[1].points[0].pos, bar2);
        assert_eq!(s.loop_range, Some((0, bar2 * 2)));
        assert!(s.loop_on);
        assert_eq!(s.markers[0].pos, bar2);
        // Aralık dışı değer kırpılır
        apply_all(
            &mut s,
            &cmds(r#"[{"op":"add_automation","track":"A","target":"pan","points":[[1,5]]}]"#),
        )
        .expect("pan");
        assert_eq!(s.tracks[0].lane(&AutoTarget::Pan).and_then(|l| l.value_at(0)), Some(1.0));
        // Insert silinince parametre otomasyonu da gider
        apply_all(&mut s, &cmds(r#"[{"op":"remove_insert","track":"A","insert":"1"}]"#))
            .expect("sil");
        assert!(
            s.tracks[0].automation.iter().all(|l| !matches!(l.target, AutoTarget::Param { .. }))
        );
        // Serileştirme gidiş-dönüşü
        let all = cmds(
            r#"[{"op":"set_clip","clip":"x","patch":{"stretch":1.5,"fade_in":{"beats":1}}},
                {"op":"set_automation_mode","track":"A","mode":"touch"},
                {"op":"set_punch","start":1,"end":2}]"#,
        );
        let back: Vec<SeqCommand> =
            serde_json::from_str(&serde_json::to_string(&all).expect("json")).expect("geri");
        assert_eq!(all, back);
    }
}
