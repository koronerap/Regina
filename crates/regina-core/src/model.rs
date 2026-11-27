//! Proje veri modeli.
//!
//! Model saf veridir: IO, GPU veya iş parçacığı içermez. Tüm değişiklikler
//! [`crate::edit`] modülündeki işlemlerle yapılır ve [`crate::history`] ile geri alınabilir.
//!
//! Yeni alanlar eklenirken `#[serde(default)]` kullanılır; böylece eski proje dosyaları
//! açılmaya devam eder.

use crate::anim::Animatable;
use crate::id::*;
use crate::time::{Rational, Time};
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Proje dosya formatının güncel sürümü.
pub const FORMAT_VERSION: u32 = 2;

// ---------------------------------------------------------------------------
// Renk
// ---------------------------------------------------------------------------

/// sRGB uzayında, 0..1 aralığında RGBA renk (ön-çarpılmamış).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Default for Color {
    fn default() -> Self {
        Color::WHITE
    }
}

impl Color {
    pub const WHITE: Color = Color::rgb(1.0, 1.0, 1.0);
    pub const BLACK: Color = Color::rgb(0.0, 0.0, 0.0);
    pub const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    pub const GREEN: Color = Color::rgb(0.0, 1.0, 0.0);

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Color { r, g, b, a: 1.0 }
    }

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Color { r, g, b, a }
    }

    pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0)
    }

    pub fn to_rgba8(self) -> [u8; 4] {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [c(self.r), c(self.g), c(self.b), c(self.a)]
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Color { a, ..self }
    }
}

// ---------------------------------------------------------------------------
// Proje
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSettings {
    pub width: u32,
    pub height: u32,
    pub fps: Rational,
    pub sample_rate: u32,
    #[serde(default = "default_background")]
    pub background: Color,
    /// Doğrusal ışıkta kompozisyon (karışımlar ve opaklık fiziksel olarak doğru).
    #[serde(default)]
    pub linear_light: bool,
    /// Hareket bulanıklığı (animasyonlu dönüşümlerde alt kare örnekleme).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_blur: Option<MotionBlur>,
}

/// Hareket bulanıklığı: deklanşör açısı (360° = bir kare süresi) ve örnek sayısı.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionBlur {
    pub shutter: f32,
    pub samples: u32,
}

impl Default for MotionBlur {
    fn default() -> Self {
        MotionBlur { shutter: 180.0, samples: 8 }
    }
}

fn default_background() -> Color {
    Color::BLACK
}

impl Default for ProjectSettings {
    fn default() -> Self {
        ProjectSettings {
            width: 1920,
            height: 1080,
            fps: Rational::FPS_30,
            sample_rate: 48_000,
            background: Color::BLACK,
            linear_light: false,
            motion_blur: None,
        }
    }
}

impl ProjectSettings {
    pub fn aspect(&self) -> f32 {
        self.width as f32 / self.height.max(1) as f32
    }

    pub fn size(&self) -> Vec2 {
        Vec2::new(self.width as f32, self.height as f32)
    }
}

/// En-boy oranı ön ayarları.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AspectPreset {
    pub label: &'static str,
    pub width: u32,
    pub height: u32,
}

pub const ASPECT_PRESETS: [AspectPreset; 6] = [
    AspectPreset { label: "16:9 (YouTube)", width: 1920, height: 1080 },
    AspectPreset { label: "9:16 (TikTok, Reels, Shorts)", width: 1080, height: 1920 },
    AspectPreset { label: "1:1 (Instagram)", width: 1080, height: 1080 },
    AspectPreset { label: "4:5 (Instagram dikey)", width: 1080, height: 1350 },
    AspectPreset { label: "21:9 (Sinema)", width: 2560, height: 1080 },
    AspectPreset { label: "4K 16:9", width: 3840, height: 2160 },
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub format_version: u32,
    pub name: String,
    pub settings: ProjectSettings,
    pub media: Vec<MediaAsset>,
    /// Etkin sekans.
    pub sequence: Sequence,
    /// Diğer (etkin olmayan) sekanslar; iç içe sekans ve multicam kaynakları.
    #[serde(default)]
    pub sequences: Vec<Sequence>,
    /// Proje paneli klasörleri ("Çekimler/Gün 1" gibi yollar).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bins: Vec<String>,
    /// Varlık başına düzenleme meta verisi (klasör, etiketler, notlar, puan).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub asset_meta: BTreeMap<AssetId, AssetMeta>,
    /// Önizleme kılavuz çizgileri (tuval pikseli).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    /// Kütüphanedeki alt klipler.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subclips: Vec<Subclip>,
    /// Şablondan açılan projede yayımlanan (hızlı düzenlenebilir) alanlar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<TemplateInfo>,
}

/// Şablon bilgisi: ad, kategori ve hızlı düzenleme panelinin alanları (Ö11).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateInfo {
    pub name: String,
    pub category: String,
    pub description: String,
    pub fields: Vec<TemplateField>,
}

/// Şablonun düzenlenebilir bir alanı; bir ya da birden çok klibe bağlıdır.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TemplateField {
    pub label: String,
    pub kind: TemplateFieldKind,
    pub clips: Vec<ClipId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemplateFieldKind {
    /// Metin klibinin yazısı.
    Text,
    /// Medya yer tutucusu.
    Media,
    /// Tema rengi: bağlı metin, şekil ve renk kliplerinin rengi birlikte değişir.
    Accent,
}

/// Kaynağın bir aralığına işaret eden kütüphane öğesi (yeni medya kopyası oluşturmaz).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subclip {
    pub id: SubclipId,
    pub name: String,
    pub asset: AssetId,
    /// Kaynak giriş / çıkış zamanı.
    pub source_in: Time,
    pub source_out: Time,
}

impl Subclip {
    pub fn duration(&self) -> Time {
        (self.source_out - self.source_in).max(Time(1))
    }
}

/// Önizlemedeki bir kılavuz çizgisi.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    /// Dikey çizgi (x sabit) mi, yatay (y sabit) mı?
    pub vertical: bool,
    /// Tuval pikseli cinsinden konum.
    pub pos: f32,
}

/// Proje panelinde bir varlığın düzen bilgisi.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssetMeta {
    /// Klasör yolu; boş = kök.
    pub bin: String,
    pub tags: Vec<String>,
    pub notes: String,
    /// 0..=5
    pub rating: u8,
    /// Kaynak renk uzayı yorumu (`None` = Rec.709 SDR).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_space: Option<crate::color::ColorSpace>,
}

impl Default for Project {
    fn default() -> Self {
        Project::new("Adsız proje", ProjectSettings::default())
    }
}

impl Project {
    pub fn new(name: impl Into<String>, settings: ProjectSettings) -> Self {
        Project {
            format_version: FORMAT_VERSION,
            name: name.into(),
            settings,
            media: Vec::new(),
            sequence: Sequence::new_default(),
            sequences: Vec::new(),
            bins: Vec::new(),
            asset_meta: BTreeMap::new(),
            guides: Vec::new(),
            subclips: Vec::new(),
            template: None,
        }
    }

    /// Varlığın meta verisi (yoksa varsayılan).
    pub fn meta(&self, id: AssetId) -> AssetMeta {
        self.asset_meta.get(&id).cloned().unwrap_or_default()
    }

    /// Varlığın meta verisini değiştirir; varsayılana dönerse kaydı siler.
    pub fn set_meta(&mut self, id: AssetId, meta: AssetMeta) {
        if meta == AssetMeta::default() {
            self.asset_meta.remove(&id);
        } else {
            self.asset_meta.insert(id, meta);
        }
    }

    /// Kimliğe göre sekans (etkin veya değil).
    pub fn sequence_by_id(&self, id: SequenceId) -> Option<&Sequence> {
        if self.sequence.id == id {
            return Some(&self.sequence);
        }
        self.sequences.iter().find(|s| s.id == id)
    }

    /// Tüm sekanslar: önce etkin olan.
    pub fn all_sequences(&self) -> impl Iterator<Item = &Sequence> {
        std::iter::once(&self.sequence).chain(self.sequences.iter())
    }

    /// Etkin sekansı değiştirir.
    pub fn switch_sequence(&mut self, id: SequenceId) -> bool {
        if self.sequence.id == id {
            return true;
        }
        let Some(i) = self.sequences.iter().position(|s| s.id == id) else { return false };
        std::mem::swap(&mut self.sequence, &mut self.sequences[i]);
        true
    }

    pub fn asset(&self, id: AssetId) -> Option<&MediaAsset> {
        self.media.iter().find(|a| a.id == id)
    }

    pub fn asset_mut(&mut self, id: AssetId) -> Option<&mut MediaAsset> {
        self.media.iter_mut().find(|a| a.id == id)
    }

    pub fn duration(&self) -> Time {
        self.sequence.duration()
    }

    /// Bir varlığın timeline'da kullanılıp kullanılmadığı.
    pub fn asset_in_use(&self, id: AssetId) -> bool {
        self.all_sequences().any(|s| s.all_clips().any(|c| c.asset() == Some(id)))
    }
}

// ---------------------------------------------------------------------------
// Medya
// ---------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub fps: Rational,
    pub codec: String,
    pub pixel_format: String,
    /// Görüntülenirken uygulanacak saat yönünde döndürme (derece; 0/90/180/270).
    #[serde(default)]
    pub rotation: i32,
    #[serde(default)]
    pub has_alpha: bool,
    /// Değişken kare hızı şüphesi.
    #[serde(default)]
    pub variable_fps: bool,
}

impl VideoInfo {
    /// Döndürme uygulandıktan sonraki görüntü boyutu.
    pub fn display_size(&self) -> (u32, u32) {
        if self.rotation.rem_euclid(180) == 90 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub codec: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaAsset {
    pub id: AssetId,
    pub name: String,
    /// Mutlak yol.
    pub path: PathBuf,
    /// Proje dosyasına göreli yol (taşınabilirlik için; kaydederken güncellenir).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<String>,
    pub kind: MediaKind,
    /// Görsellerde `None` (sınırsız).
    pub duration: Option<Time>,
    pub video: Option<VideoInfo>,
    pub audio: Option<AudioInfo>,
    /// Dosya boyutu (bayt).
    #[serde(default)]
    pub file_size: u64,
    /// Düzenleme için üretilmiş düşük çözünürlüklü kopya.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<PathBuf>,
    /// Ekran kaydı imleç verisi (JSON yan dosyası).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_track: Option<PathBuf>,
    /// Çalışma zamanı: dosya bulunamadı.
    #[serde(skip)]
    pub missing: bool,
}

impl MediaAsset {
    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// Timeline'a eklenirken kullanılacak varsayılan süre.
    pub fn default_clip_duration(&self) -> Time {
        self.duration.unwrap_or(Time::from_secs(5))
    }
}

// ---------------------------------------------------------------------------
// Sekans ve track'ler
// ---------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: MarkerId,
    pub time: Time,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_marker_color")]
    pub color: Color,
    /// Serbest not.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

fn default_marker_color() -> Color {
    Color::rgb(0.95, 0.75, 0.2)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    pub id: SequenceId,
    pub name: String,
    /// Alttan üste: `video_tracks[0]` = V1 (en altta çizilir).
    pub video_tracks: Vec<Track>,
    /// `audio_tracks[0]` = A1.
    pub audio_tracks: Vec<Track>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    /// CapCut tarzı mıknatıslı ana track (V1'de boşluk bırakılmaz).
    #[serde(default)]
    pub magnetic_main_track: bool,
    /// Ses bus'ları (alt miksler).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buses: Vec<Bus>,
    /// Ana çıkış.
    #[serde(default)]
    pub master: MasterBus,
}

/// Ses alt miksi: track'ler buraya yönlendirilir, sonra ana çıkışa gider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bus {
    pub id: BusId,
    pub name: String,
    #[serde(default)]
    pub volume_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<AudioEffect>,
}

impl Bus {
    pub fn new(name: impl Into<String>) -> Self {
        Bus {
            id: BusId::new(),
            name: name.into(),
            volume_db: 0.0,
            pan: 0.0,
            muted: false,
            effects: Vec::new(),
        }
    }
}

/// Ana çıkış bus'ı.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MasterBus {
    pub volume_db: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<AudioEffect>,
}

impl Sequence {
    pub fn new_default() -> Self {
        Sequence {
            id: SequenceId::new(),
            name: "Sekans 1".into(),
            video_tracks: vec![Track::new(TrackKind::Video, "V1")],
            audio_tracks: vec![
                Track::new(TrackKind::Audio, "A1"),
                Track::new(TrackKind::Audio, "A2"),
            ],
            markers: Vec::new(),
            magnetic_main_track: false,
            buses: Vec::new(),
            master: MasterBus::default(),
        }
    }

    pub fn tracks(&self) -> impl Iterator<Item = &Track> {
        self.video_tracks.iter().chain(self.audio_tracks.iter())
    }

    pub fn tracks_mut(&mut self) -> impl Iterator<Item = &mut Track> {
        self.video_tracks.iter_mut().chain(self.audio_tracks.iter_mut())
    }

    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks_mut().find(|t| t.id == id)
    }

    /// (tür, indeks) döndürür.
    pub fn track_position(&self, id: TrackId) -> Option<(TrackKind, usize)> {
        if let Some(i) = self.video_tracks.iter().position(|t| t.id == id) {
            return Some((TrackKind::Video, i));
        }
        self.audio_tracks.iter().position(|t| t.id == id).map(|i| (TrackKind::Audio, i))
    }

    pub fn tracks_of(&self, kind: TrackKind) -> &Vec<Track> {
        match kind {
            TrackKind::Video => &self.video_tracks,
            TrackKind::Audio => &self.audio_tracks,
        }
    }

    pub fn tracks_of_mut(&mut self, kind: TrackKind) -> &mut Vec<Track> {
        match kind {
            TrackKind::Video => &mut self.video_tracks,
            TrackKind::Audio => &mut self.audio_tracks,
        }
    }

    pub fn all_clips(&self) -> impl Iterator<Item = &Clip> {
        self.tracks().flat_map(|t| t.clips.iter())
    }

    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.all_clips().find(|c| c.id == id)
    }

    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut Clip> {
        self.tracks_mut().flat_map(|t| t.clips.iter_mut()).find(|c| c.id == id)
    }

    /// Klibin bulunduğu track.
    pub fn track_of_clip(&self, id: ClipId) -> Option<&Track> {
        self.tracks().find(|t| t.clips.iter().any(|c| c.id == id))
    }

    pub fn track_id_of_clip(&self, id: ClipId) -> Option<TrackId> {
        self.track_of_clip(id).map(|t| t.id)
    }

    /// Aynı bağlantı grubundaki tüm klipler (kendisi dahil).
    pub fn linked_clips(&self, id: ClipId) -> Vec<ClipId> {
        let Some(clip) = self.clip(id) else { return Vec::new() };
        match clip.link {
            Some(link) => self.all_clips().filter(|c| c.link == Some(link)).map(|c| c.id).collect(),
            None => vec![id],
        }
    }

    /// Bağlantıları ve klip gruplarını da içerecek şekilde seçimi genişletir.
    pub fn expand_links(&self, ids: &[ClipId]) -> Vec<ClipId> {
        let mut out: Vec<ClipId> = Vec::new();
        let groups: Vec<GroupId> = ids.iter().filter_map(|id| self.clip(*id)?.group).collect();
        let grouped: Vec<ClipId> = if groups.is_empty() {
            Vec::new()
        } else {
            self.all_clips()
                .filter(|c| c.group.is_some_and(|g| groups.contains(&g)))
                .map(|c| c.id)
                .collect()
        };
        for id in ids.iter().chain(grouped.iter()) {
            for l in self.linked_clips(*id) {
                if !out.contains(&l) {
                    out.push(l);
                }
            }
        }
        out
    }

    /// Klibin grubundaki tüm klipler (kendisi dahil; grup yoksa yalnızca kendisi).
    pub fn group_members(&self, id: ClipId) -> Vec<ClipId> {
        match self.clip(id).and_then(|c| c.group) {
            Some(g) => self.all_clips().filter(|c| c.group == Some(g)).map(|c| c.id).collect(),
            None => vec![id],
        }
    }

    pub fn duration(&self) -> Time {
        self.all_clips().map(|c| c.end()).max().unwrap_or(Time::ZERO)
    }

    /// Yapışma (snapping) noktaları: klip kenarları, işaretçiler ve 0.
    pub fn snap_points(&self, exclude: &[ClipId]) -> Vec<Time> {
        let mut pts = vec![Time::ZERO];
        for c in self.all_clips().filter(|c| !exclude.contains(&c.id)) {
            pts.push(c.start);
            pts.push(c.end());
            pts.extend(c.markers.iter().filter_map(|m| crate::edit::clip_marker_time(c, m)));
        }
        pts.extend(self.markers.iter().map(|m| m.time));
        pts.sort();
        pts.dedup();
        pts
    }

    pub fn transition(&self, id: TransitionId) -> Option<&Transition> {
        self.tracks().flat_map(|t| t.transitions.iter()).find(|tr| tr.id == id)
    }

    pub fn transition_mut(&mut self, id: TransitionId) -> Option<&mut Transition> {
        self.tracks_mut().flat_map(|t| t.transitions.iter_mut()).find(|tr| tr.id == id)
    }

    /// Track'te solo açıksa sadece solo track'ler duyulur.
    pub fn any_audio_solo(&self) -> bool {
        self.audio_tracks.iter().any(|t| t.solo)
    }

    pub fn any_video_solo(&self) -> bool {
        self.video_tracks.iter().any(|t| t.solo)
    }

    /// Bir video track'inin görüntüde gösterilip gösterilmeyeceği.
    pub fn video_track_visible(&self, track: &Track) -> bool {
        !track.hidden && (!self.any_video_solo() || track.solo)
    }

    /// Bir ses track'inin duyulup duyulmayacağı.
    pub fn audio_track_audible(&self, track: &Track) -> bool {
        !track.muted && (!self.any_audio_solo() || track.solo)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub kind: TrackKind,
    pub name: String,
    /// Ses track'leri için sessiz.
    #[serde(default)]
    pub muted: bool,
    /// Video track'leri için gizli.
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub solo: bool,
    /// Senkron kilidi: boşluk açan/kapatan işlemler bu track'i de kaydırır.
    #[serde(default = "default_true")]
    pub sync_lock: bool,
    /// Track ses seviyesi (dB).
    #[serde(default)]
    pub volume_db: f32,
    /// -1 (sol) .. 1 (sağ)
    #[serde(default)]
    pub pan: f32,
    /// Ses track'i efekt zinciri (EQ, kompresör...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_effects: Vec<AudioEffect>,
    /// Çıkış bus'ı (`None` = ana çıkış).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<BusId>,
    /// Başlıkta ve kliplerde gösterilen track rengi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Başlangıç zamanına göre sıralı, çakışmasız.
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub transitions: Vec<Transition>,
}

impl Track {
    pub fn new(kind: TrackKind, name: impl Into<String>) -> Self {
        Track {
            id: TrackId::new(),
            kind,
            name: name.into(),
            muted: false,
            hidden: false,
            locked: false,
            solo: false,
            sync_lock: true,
            volume_db: 0.0,
            pan: 0.0,
            audio_effects: Vec::new(),
            bus: None,
            color: None,
            clips: Vec::new(),
            transitions: Vec::new(),
        }
    }

    pub fn sort(&mut self) {
        self.clips.sort_by_key(|c| (c.start, c.end()));
    }

    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn clip_index(&self, id: ClipId) -> Option<usize> {
        self.clips.iter().position(|c| c.id == id)
    }

    /// `t` anında aktif klip.
    pub fn clip_at(&self, t: Time) -> Option<&Clip> {
        // Klipler sıralı: ikili arama
        let idx = self.clips.partition_point(|c| c.start <= t);
        if idx == 0 {
            return None;
        }
        let c = &self.clips[idx - 1];
        if c.contains(t) { Some(c) } else { None }
    }

    /// Aralıkla kesişen klipler.
    pub fn clips_in(&self, start: Time, end: Time) -> impl Iterator<Item = &Clip> {
        self.clips.iter().filter(move |c| c.start < end && c.end() > start)
    }

    /// `[start, end)` aralığı boş mu?
    pub fn is_free(&self, start: Time, end: Time, ignore: &[ClipId]) -> bool {
        !self.clips.iter().any(|c| !ignore.contains(&c.id) && c.start < end && c.end() > start)
    }

    pub fn end(&self) -> Time {
        self.clips.last().map(|c| c.end()).unwrap_or(Time::ZERO)
    }

    /// Klibin solundaki ve sağındaki komşu klipler.
    pub fn neighbors(&self, id: ClipId) -> (Option<&Clip>, Option<&Clip>) {
        match self.clip_index(id) {
            Some(i) => (if i > 0 { self.clips.get(i - 1) } else { None }, self.clips.get(i + 1)),
            None => (None, None),
        }
    }

    pub fn transition_between(&self, left: ClipId, right: ClipId) -> Option<&Transition> {
        self.transitions.iter().find(|t| t.left == left && t.right == right)
    }

    /// Klibe bağlı geçişler.
    pub fn transitions_of(&self, clip: ClipId) -> impl Iterator<Item = &Transition> {
        self.transitions.iter().filter(move |t| t.left == clip || t.right == clip)
    }
}

// ---------------------------------------------------------------------------
// Klipler
// ---------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MediaStream {
    Video,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClipSource {
    /// Medya dosyasının video (veya görsel) ya da ses akışı.
    Media {
        asset: AssetId,
        stream: MediaStream,
    },
    Text(TextData),
    Color(Color),
    Shape(ShapeData),
    /// İç içe sekans (görüntü veya ses akışı). Multicam'de `angle`, gösterilecek video track'idir.
    Nested {
        sequence: SequenceId,
        stream: MediaStream,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        angle: Option<usize>,
    },
    /// Ayarlama katmanı: efektleri altındaki tüm görüntüye uygulanır.
    Adjustment,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FitMode {
    /// Tamamı görünsün (kenarlarda boşluk olabilir).
    #[default]
    Fit,
    /// Tuvali doldur (taşan kısımlar kırpılır).
    Fill,
    /// Oranı bozarak tuvale uzat.
    Stretch,
    /// Orijinal piksel boyutu.
    Original,
}

impl FitMode {
    pub const ALL: [FitMode; 4] =
        [FitMode::Fit, FitMode::Fill, FitMode::Stretch, FitMode::Original];

    pub fn label(self) -> &'static str {
        match self {
            FitMode::Fit => "Sığdır",
            FitMode::Fill => "Doldur",
            FitMode::Stretch => "Uzat",
            FitMode::Original => "Orijinal boyut",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Add,
    Darken,
    Lighten,
}

impl BlendMode {
    pub const ALL: [BlendMode; 7] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Add,
        BlendMode::Darken,
        BlendMode::Lighten,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Multiply => "Çarp",
            BlendMode::Screen => "Ekran",
            BlendMode::Overlay => "Kaplama",
            BlendMode::Add => "Ekle",
            BlendMode::Darken => "Koyulaştır",
            BlendMode::Lighten => "Açıklaştır",
        }
    }

    pub fn index(self) -> u32 {
        BlendMode::ALL.iter().position(|b| *b == self).unwrap_or(0) as u32
    }
}

/// Klibin tuval üzerindeki yerleşimi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Tuval merkezine göre piksel cinsinden konum (proje çözünürlüğünde).
    pub position: Animatable<Vec2>,
    /// Ölçek: x = genişlik, y = yükseklik (1.0 = %100). Format 1'deki tek sayılık ölçek
    /// yüklenirken iki eksene kopyalanır (bkz. `project_file::migrate`).
    pub scale: Animatable<Vec2>,
    /// "Oranı koru": arayüzde genişlik ve yükseklik birlikte değişir.
    #[serde(default = "yes")]
    pub scale_linked: bool,
    /// Derece, saat yönünde.
    pub rotation: Animatable<f32>,
    /// Eğme (derece): x = yatay eğme, y = dikey eğme.
    #[serde(default = "zero_vec2", skip_serializing_if = "is_zero_vec2")]
    pub skew: Animatable<Vec2>,
    /// Bağlantı noktası (0..1, klibin kendi alanında). Varsayılan merkez.
    #[serde(default = "default_anchor")]
    pub anchor: Vec2,
    #[serde(default)]
    pub flip_h: bool,
    #[serde(default)]
    pub flip_v: bool,
    /// Köşe sabitleme (perspektif): dört köşenin içerik boyutuna göre kesirli kayması.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner_pin: Option<CornerPin>,
    /// Ebeveyn klip: bu klibin dönüşümü ebeveynin dönüşümüyle birleştirilir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ClipId>,
    /// Konumda boyutları ayır: X ve Y ayrı keyframe izleri (`position` yerine kullanılır).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_xy: Option<[Animatable<f32>; 2]>,
}

fn default_anchor() -> Vec2 {
    Vec2::splat(0.5)
}

fn yes() -> bool {
    true
}

fn zero_vec2() -> Animatable<Vec2> {
    Animatable::constant(Vec2::ZERO)
}

fn is_zero_vec2(a: &Animatable<Vec2>) -> bool {
    a.keys.is_empty() && a.value == Vec2::ZERO
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            position: Animatable::constant(Vec2::ZERO),
            scale: Animatable::constant(Vec2::ONE),
            scale_linked: true,
            rotation: Animatable::constant(0.0),
            skew: zero_vec2(),
            anchor: default_anchor(),
            flip_h: false,
            flip_v: false,
            corner_pin: None,
            parent: None,
            position_xy: None,
        }
    }
}

impl Transform {
    /// Klip içi zamandaki konum (ayrı boyutlar ve uzamsal bezier yol dahil).
    pub fn pos(&self, local: Time) -> Vec2 {
        match &self.position_xy {
            Some([x, y]) => Vec2::new(x.eval(local), y.eval(local)),
            None => self.position.eval_path(local),
        }
    }

    /// Konumu ayarlar (animasyonluysa keyframe oluşturur / günceller).
    pub fn set_pos(&mut self, local: Time, v: Vec2) {
        match &mut self.position_xy {
            Some([x, y]) => {
                x.set(local, v.x);
                y.set(local, v.y);
            }
            None => self.position.set(local, v),
        }
    }

    /// Konum animasyonlu mu (iki iz için de)?
    pub fn pos_animated(&self) -> bool {
        match &self.position_xy {
            Some([x, y]) => x.is_animated() || y.is_animated(),
            None => self.position.is_animated(),
        }
    }

    /// Boyutları ayır / birleştir. Ayırırken her keyframe iki ize kopyalanır; birleştirirken
    /// iki izin keyframe zamanlarının birleşiminde değer alınır.
    pub fn set_separate(&mut self, on: bool) {
        match (on, self.position_xy.is_some()) {
            (true, false) => {
                let p = &self.position;
                let mk = |f: fn(Vec2) -> f32| {
                    let mut a = Animatable::constant(f(p.value));
                    for k in &p.keys {
                        a.set_key(k.time, f(k.value));
                        if let Ok(i) = a.keys.binary_search_by_key(&k.time, |x| x.time) {
                            a.keys[i].interp = k.interp;
                        }
                    }
                    a
                };
                self.position_xy = Some([mk(|v| v.x), mk(|v| v.y)]);
            }
            (false, true) => {
                if let Some([x, y]) = self.position_xy.take() {
                    let mut times: Vec<Time> =
                        x.keys.iter().chain(y.keys.iter()).map(|k| k.time).collect();
                    times.sort();
                    times.dedup();
                    let mut p = Animatable::constant(Vec2::new(x.value, y.value));
                    for t in times {
                        p.set_key(t, Vec2::new(x.eval(t), y.eval(t)));
                    }
                    self.position = p;
                }
            }
            _ => {}
        }
    }

    /// Tüm keyframe'leri kaydırır.
    pub fn shift(&mut self, delta: Time) {
        if let Some([x, y]) = &mut self.position_xy {
            x.shift(delta);
            y.shift(delta);
        }
        self.position.shift(delta);
        self.scale.shift(delta);
        self.rotation.shift(delta);
        self.skew.shift(delta);
        if let Some(cp) = &mut self.corner_pin {
            for c in &mut cp.corners {
                c.shift(delta);
            }
        }
    }
}

/// Köşe sabitleme: sol üst, sağ üst, sağ alt, sol alt köşelerin kayması (içerik boyutuna
/// göre kesir; (0,0) = köşe yerinde).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CornerPin {
    pub corners: [Animatable<Vec2>; 4],
}

impl Default for CornerPin {
    fn default() -> Self {
        CornerPin { corners: std::array::from_fn(|_| Animatable::constant(Vec2::ZERO)) }
    }
}

impl CornerPin {
    /// Belirli bir andaki köşe konumları (içerik kesirleri, 0..1 dikdörtgene göre).
    pub fn eval(&self, local: Time) -> [Vec2; 4] {
        let base =
            [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0)];
        std::array::from_fn(|i| base[i] + self.corners[i].eval(local))
    }
}

/// Kırpmanın belirli bir andaki değeri (0..1 kesirler, kaynağın kendi boyutuna göre).
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CropRect {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl CropRect {
    pub fn is_none(&self) -> bool {
        self.left == 0.0 && self.right == 0.0 && self.top == 0.0 && self.bottom == 0.0
    }

    /// Görünür alanın genişlik / yükseklik kesri.
    pub fn visible(&self) -> Vec2 {
        Vec2::new((1.0 - self.left - self.right).max(0.0), (1.0 - self.top - self.bottom).max(0.0))
    }
}

/// Kenarlardan kırpma (keyframe'lenebilir) ve şekilli kırpma.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Crop {
    pub left: Animatable<f32>,
    pub right: Animatable<f32>,
    pub top: Animatable<f32>,
    pub bottom: Animatable<f32>,
    /// Köşe yuvarlama: kırpılan alanın kısa kenarının yarısına oran (0..1; 1 = tam yuvarlak).
    pub radius: f32,
    /// Kenar yumuşatma: kısa kenarın yarısına oran (0..1).
    pub feather: f32,
    /// Elips / daire biçiminde kırp.
    pub ellipse: bool,
}

impl Default for Crop {
    fn default() -> Self {
        Crop {
            left: Animatable::constant(0.0),
            right: Animatable::constant(0.0),
            top: Animatable::constant(0.0),
            bottom: Animatable::constant(0.0),
            radius: 0.0,
            feather: 0.0,
            ellipse: false,
        }
    }
}

impl Crop {
    /// Sabit kenar değerleriyle kırpma.
    pub fn edges(left: f32, right: f32, top: f32, bottom: f32) -> Self {
        Crop {
            left: Animatable::constant(left),
            right: Animatable::constant(right),
            top: Animatable::constant(top),
            bottom: Animatable::constant(bottom),
            ..Crop::default()
        }
    }

    pub fn eval(&self, local: Time) -> CropRect {
        let c = |a: &Animatable<f32>| a.eval(local).clamp(0.0, 0.99);
        let mut r = CropRect {
            left: c(&self.left),
            right: c(&self.right),
            top: c(&self.top),
            bottom: c(&self.bottom),
        };
        // Karşılıklı kenarlar üst üste binmesin
        if r.left + r.right > 0.99 {
            let k = 0.99 / (r.left + r.right);
            r.left *= k;
            r.right *= k;
        }
        if r.top + r.bottom > 0.99 {
            let k = 0.99 / (r.top + r.bottom);
            r.top *= k;
            r.bottom *= k;
        }
        r
    }

    pub fn is_animated(&self) -> bool {
        self.left.is_animated()
            || self.right.is_animated()
            || self.top.is_animated()
            || self.bottom.is_animated()
    }

    /// Hiçbir kırpma / biçim yok mu?
    pub fn is_none(&self) -> bool {
        !self.is_animated()
            && self.eval(Time::ZERO).is_none()
            && self.radius == 0.0
            && self.feather == 0.0
            && !self.ellipse
    }

    pub fn edges_mut(&mut self) -> [&mut Animatable<f32>; 4] {
        [&mut self.left, &mut self.right, &mut self.top, &mut self.bottom]
    }

    pub fn shift(&mut self, delta: Time) {
        for e in self.edges_mut() {
            e.shift(delta);
        }
    }
}

/// Klibin çevresine çizilen kenarlık (kırpılmış / şekilli alanı izler).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Border {
    pub color: Color,
    /// Tuval pikseli.
    pub width: f32,
    /// Şeklin dışına çiz (varsayılan: içine).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
}

impl Default for Border {
    fn default() -> Self {
        Border { color: Color::WHITE, width: 6.0, outside: false }
    }
}

/// Gölge (drop shadow): katmanın kırpılmış / döndürülmüş şeklini izler.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DropShadow {
    pub color: Color,
    /// 0..1
    pub opacity: Animatable<f32>,
    /// Işık yönü (derece): 0 = sağa, 90 = aşağı düşer.
    pub angle: Animatable<f32>,
    /// Uzaklık (tuval pikseli).
    pub distance: Animatable<f32>,
    /// Yumuşaklık (tuval pikseli).
    pub softness: Animatable<f32>,
}

impl Default for DropShadow {
    fn default() -> Self {
        DropShadow {
            color: Color::BLACK,
            opacity: Animatable::constant(0.6),
            angle: Animatable::constant(45.0),
            distance: Animatable::constant(14.0),
            softness: Animatable::constant(18.0),
        }
    }
}

impl DropShadow {
    /// Klip içi zamandaki kayma vektörü (tuval pikseli).
    pub fn offset(&self, local: Time) -> glam::Vec2 {
        let a = self.angle.eval(local).to_radians();
        glam::Vec2::new(a.cos(), a.sin()) * self.distance.eval(local)
    }
}

/// Dış ışıma.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Glow {
    pub color: Color,
    /// Yarıçap (tuval pikseli).
    pub radius: Animatable<f32>,
    /// Güç (0..2).
    pub strength: Animatable<f32>,
}

impl Default for Glow {
    fn default() -> Self {
        Glow {
            color: Color::rgb(1.0, 0.85, 0.35),
            radius: Animatable::constant(24.0),
            strength: Animatable::constant(1.0),
        }
    }
}

/// Klip tuvali doldurmuyorsa arkasına çizilen dolgu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BackgroundFill {
    /// Aynı görüntünün tuvali dolduracak şekilde büyütülmüş, bulanık kopyası.
    Blur {
        /// 0..1
        amount: f32,
        /// Karartma 0..1
        dim: f32,
    },
    Color(Color),
    /// Kütüphanedeki bir görsel (tuvali dolduracak şekilde).
    Image(AssetId),
}

impl BackgroundFill {
    pub fn blur() -> Self {
        BackgroundFill::Blur { amount: 0.6, dim: 0.15 }
    }

    pub fn label(&self) -> &'static str {
        match self {
            BackgroundFill::Blur { .. } => "Bulanık kopya",
            BackgroundFill::Color(_) => "Düz renk",
            BackgroundFill::Image(_) => "Görsel",
        }
    }
}

/// Klip giriş/çıkış animasyonları (özellikle metin için).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnimationKind {
    Fade,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    Zoom,
    Pop,
    Typewriter,
    Wipe,
    /// Büyükten normale (girişte) / normalden büyüğe (çıkışta).
    ZoomOut,
    /// Dönerek giriş / çıkış.
    Spin,
    /// Sallanarak (sönümlü sağa-sola dönme).
    Shake,
    /// Bulanıktan netleşme.
    BlurIn,
}

impl AnimationKind {
    pub const ALL: [AnimationKind; 13] = [
        AnimationKind::Fade,
        AnimationKind::SlideLeft,
        AnimationKind::SlideRight,
        AnimationKind::SlideUp,
        AnimationKind::SlideDown,
        AnimationKind::Zoom,
        AnimationKind::ZoomOut,
        AnimationKind::Pop,
        AnimationKind::Spin,
        AnimationKind::Shake,
        AnimationKind::BlurIn,
        AnimationKind::Typewriter,
        AnimationKind::Wipe,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AnimationKind::Fade => "Solma",
            AnimationKind::SlideLeft => "Sola kay",
            AnimationKind::SlideRight => "Sağa kay",
            AnimationKind::SlideUp => "Yukarı kay",
            AnimationKind::SlideDown => "Aşağı kay",
            AnimationKind::Zoom => "Yakınlaş",
            AnimationKind::Pop => "Zıpla",
            AnimationKind::Typewriter => "Daktilo",
            AnimationKind::Wipe => "Silme",
            AnimationKind::ZoomOut => "Uzaklaş",
            AnimationKind::Spin => "Dönerek",
            AnimationKind::Shake => "Sallan",
            AnimationKind::BlurIn => "Bulanıktan netleş",
        }
    }
}

/// Klip boyunca tekrarlanan döngü animasyonu.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LoopKind {
    /// Nabız gibi büyüyüp küçülme.
    Pulse,
    /// Sağa sola hafif dönme.
    Wobble,
    /// Sürekli dönme.
    Spin,
    /// Yukarı aşağı süzülme.
    Float,
    /// Yanıp sönme.
    Blink,
}

impl LoopKind {
    pub const ALL: [LoopKind; 5] =
        [LoopKind::Pulse, LoopKind::Wobble, LoopKind::Spin, LoopKind::Float, LoopKind::Blink];

    pub fn label(self) -> &'static str {
        match self {
            LoopKind::Pulse => "Nabız",
            LoopKind::Wobble => "Sallanma",
            LoopKind::Spin => "Dönme",
            LoopKind::Float => "Süzülme",
            LoopKind::Blink => "Yanıp sönme",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoopAnimation {
    pub kind: LoopKind,
    /// Bir döngünün süresi.
    pub period: Time,
    /// Şiddet (0..2, 1 = varsayılan).
    pub amount: f32,
}

impl LoopAnimation {
    pub fn new(kind: LoopKind) -> Self {
        LoopAnimation { kind, period: Time::from_millis(1200), amount: 1.0 }
    }
}

/// Klibe bağlı işaretçi: kaynak zamanına bağlıdır, klip taşınınca birlikte gider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipMarker {
    pub id: MarkerId,
    /// Kaynak (klip içeriği) zamanı.
    pub time: Time,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_marker_color")]
    pub color: Color,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipAnimation {
    pub kind: AnimationKind,
    pub duration: Time,
}

/// Ekran kayıtları için imleç efektleri.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CursorFx {
    /// İmlecin çevresinde yarı saydam vurgu dairesi.
    pub highlight: bool,
    pub highlight_color: Color,
    pub highlight_radius: f32,
    /// Tıklamalarda genişleyen halka.
    pub click_rings: bool,
    pub ring_color: Color,
    /// Spot ışığı: imleç dışını karart.
    pub spotlight: bool,
    pub spotlight_dim: f32,
}

impl Default for CursorFx {
    fn default() -> Self {
        CursorFx {
            highlight: true,
            highlight_color: Color::rgba(1.0, 0.9, 0.2, 0.35),
            highlight_radius: 36.0,
            click_rings: true,
            ring_color: Color::rgba(1.0, 0.3, 0.2, 0.9),
            spotlight: false,
            spotlight_dim: 0.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    pub id: ClipId,
    pub name: String,
    pub source: ClipSource,
    /// Timeline'daki başlangıç.
    pub start: Time,
    /// Timeline'daki süre.
    pub duration: Time,
    /// Kaynaktaki başlangıç (yalnızca medya klipleri için anlamlı).
    pub source_in: Time,
    /// Oynatma hızı. 1.0 normal, 0.0 = kare dondurma.
    pub speed: f64,
    pub reverse: bool,
    /// Ses hızlandırıldığında perdeyi koru.
    pub preserve_pitch: bool,
    /// Hız rampası: klip içi zamana göre hız eğrisi. Varsa `speed` yerine kullanılır.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_ramp: Option<Animatable<f32>>,
    pub link: Option<LinkId>,
    pub enabled: bool,
    /// Timeline'da gösterilecek renk etiketi.
    pub label_color: Option<Color>,

    // --- Görüntü ---
    pub transform: Transform,
    pub opacity: Animatable<f32>,
    pub blend: BlendMode,
    pub crop: Crop,
    /// Kenarlık.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<Border>,
    /// Gölge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow: Option<DropShadow>,
    /// Dış ışıma.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glow: Option<Glow>,
    /// Tuvali doldurmayan klibin arkasındaki dolgu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<BackgroundFill>,
    pub fit: FitMode,
    pub effects: Vec<Effect>,
    /// Efekt yığını dönüşümden (konum / ölçek / döndürme / kırpma) sonra, ekran uzayında
    /// uygulanır.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub effects_after_transform: bool,
    pub anim_in: Option<ClipAnimation>,
    pub anim_out: Option<ClipAnimation>,
    /// Klip boyunca tekrarlanan animasyon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anim_loop: Option<LoopAnimation>,
    /// Klip grubu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<GroupId>,
    /// Klibe bağlı işaretçiler.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<ClipMarker>,
    /// Şablon yer tutucusu (etiket): medyayı bekleyen klip. Önizlemede kesikli çerçeveyle
    /// görünür, dışa aktarmada çizilmez; üstüne medya bırakılınca kaynak değişir.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    pub cursor_fx: Option<CursorFx>,
    /// Maskeler (klibin kendi alanında).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<Mask>,
    /// Görüntü sabitleme verisi (analizden).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stabilize: Option<Stabilization>,

    // --- Ses ---
    /// Klip ses seviyesi (dB).
    pub volume_db: Animatable<f32>,
    pub muted: bool,
    /// Giriş/çıkış solması (ses kliplerinde ses seviyesi, görüntü kliplerinde opaklık).
    pub fade_in: Time,
    pub fade_out: Time,
    /// Arka plan müziği gibi kısılacak klip (otomatik kısma için).
    pub duck_target: bool,
    /// Normalleştirme için hesaplanan ek kazanç (dB).
    pub normalize_gain_db: f32,
    /// Basit gürültü azaltma (0 = kapalı, 1 = güçlü).
    pub denoise: f32,
    /// Klip kazancı (dB): seviye otomasyonundan bağımsız, ondan önce uygulanır.
    pub clip_gain_db: f32,
    /// Klip pan (-1 sol .. 1 sağ).
    pub audio_pan: f32,
    /// Kanal eşleme.
    pub channel_map: ChannelMap,
    /// Faz ters çevirme.
    pub invert_phase: bool,
    /// Klip ses efekt zinciri (klip taşınınca birlikte gider).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub audio_effects: Vec<AudioEffect>,
}

/// Klip ses kanallarının eşlenmesi.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChannelMap {
    #[default]
    Stereo,
    /// Sol + sağ ortalaması iki kanala.
    Mono,
    /// Yalnız sol kanal iki kanala.
    LeftOnly,
    /// Yalnız sağ kanal iki kanala.
    RightOnly,
    /// Sol ↔ sağ.
    Swap,
}

impl ChannelMap {
    pub const ALL: [ChannelMap; 5] = [
        ChannelMap::Stereo,
        ChannelMap::Mono,
        ChannelMap::LeftOnly,
        ChannelMap::RightOnly,
        ChannelMap::Swap,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ChannelMap::Stereo => "Stereo",
            ChannelMap::Mono => "Mono (sol + sağ)",
            ChannelMap::LeftOnly => "Yalnız sol kanal",
            ChannelMap::RightOnly => "Yalnız sağ kanal",
            ChannelMap::Swap => "Kanalları değiştir",
        }
    }

    /// Bir stereo örneği eşler.
    pub fn apply(self, l: f32, r: f32) -> (f32, f32) {
        match self {
            ChannelMap::Stereo => (l, r),
            ChannelMap::Mono => {
                let m = 0.5 * (l + r);
                (m, m)
            }
            ChannelMap::LeftOnly => (l, l),
            ChannelMap::RightOnly => (r, r),
            ChannelMap::Swap => (r, l),
        }
    }
}

/// Ses çapraz geçişinin kazanç eğrisi.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CrossfadeCurve {
    /// Eşit güç (sinüs / kosinüs): seviye ortada düşmez.
    #[default]
    EqualPower,
    /// Sabit kazanç (doğrusal).
    ConstantGain,
    /// Üstel (dB'de doğrusal): giren ses yavaş başlar.
    Exponential,
}

impl CrossfadeCurve {
    pub const ALL: [CrossfadeCurve; 3] =
        [CrossfadeCurve::EqualPower, CrossfadeCurve::ConstantGain, CrossfadeCurve::Exponential];

    pub fn label(self) -> &'static str {
        match self {
            CrossfadeCurve::EqualPower => "Eşit güç",
            CrossfadeCurve::ConstantGain => "Sabit kazanç",
            CrossfadeCurve::Exponential => "Üstel",
        }
    }

    /// İlerlemeye (0..1) göre giren (`true`) / çıkan sesin kazancı.
    pub fn gain(self, p: f32, incoming: bool) -> f32 {
        let p = p.clamp(0.0, 1.0);
        let x = if incoming { p } else { 1.0 - p };
        match self {
            CrossfadeCurve::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
            CrossfadeCurve::ConstantGain => x,
            CrossfadeCurve::Exponential => {
                if x <= 0.0 {
                    0.0
                } else {
                    10f32.powf(-60.0 * (1.0 - x) / 20.0)
                }
            }
        }
    }
}

impl Default for Clip {
    fn default() -> Self {
        Clip {
            id: ClipId::new(),
            name: String::new(),
            source: ClipSource::Color(Color::BLACK),
            start: Time::ZERO,
            duration: Time::from_secs(5),
            source_in: Time::ZERO,
            speed: 1.0,
            reverse: false,
            preserve_pitch: true,
            speed_ramp: None,
            link: None,
            enabled: true,
            label_color: None,
            transform: Transform::default(),
            opacity: Animatable::constant(1.0),
            blend: BlendMode::Normal,
            crop: Crop::default(),
            border: None,
            shadow: None,
            glow: None,
            background: None,
            fit: FitMode::Fit,
            effects: Vec::new(),
            effects_after_transform: false,
            anim_in: None,
            anim_out: None,
            anim_loop: None,
            group: None,
            markers: Vec::new(),
            placeholder: None,
            cursor_fx: None,
            masks: Vec::new(),
            stabilize: None,
            volume_db: Animatable::constant(0.0),
            muted: false,
            fade_in: Time::ZERO,
            fade_out: Time::ZERO,
            duck_target: false,
            normalize_gain_db: 0.0,
            denoise: 0.0,
            clip_gain_db: 0.0,
            audio_pan: 0.0,
            channel_map: ChannelMap::Stereo,
            invert_phase: false,
            audio_effects: Vec::new(),
        }
    }
}

impl Clip {
    pub fn new(name: impl Into<String>, source: ClipSource, start: Time, duration: Time) -> Self {
        Clip { name: name.into(), source, start, duration, ..Clip::default() }
    }

    #[inline]
    pub fn end(&self) -> Time {
        self.start + self.duration
    }

    #[inline]
    pub fn contains(&self, t: Time) -> bool {
        t >= self.start && t < self.end()
    }

    /// Timeline zamanını klip içi zamana çevirir.
    #[inline]
    pub fn local(&self, t: Time) -> Time {
        t - self.start
    }

    pub fn asset(&self) -> Option<AssetId> {
        match &self.source {
            ClipSource::Media { asset, .. } => Some(*asset),
            _ => None,
        }
    }

    pub fn stream(&self) -> Option<MediaStream> {
        match &self.source {
            ClipSource::Media { stream, .. } => Some(*stream),
            _ => None,
        }
    }

    pub fn is_audio(&self) -> bool {
        matches!(
            self.source,
            ClipSource::Media { stream: MediaStream::Audio, .. }
                | ClipSource::Nested { stream: MediaStream::Audio, .. }
        )
    }

    /// İç içe sekans kimliği.
    pub fn nested(&self) -> Option<SequenceId> {
        match &self.source {
            ClipSource::Nested { sequence, .. } => Some(*sequence),
            _ => None,
        }
    }

    pub fn is_visual(&self) -> bool {
        !self.is_audio()
    }

    pub fn is_text(&self) -> bool {
        matches!(self.source, ClipSource::Text(_))
    }

    pub fn is_freeze(&self) -> bool {
        self.speed == 0.0 && self.speed_ramp.is_none()
    }

    /// Klip içi `local` zamana kadar tüketilen kaynak süresi (hız ve rampa dahil).
    pub fn source_offset(&self, local: Time) -> Time {
        if let Some(r) = &self.speed_ramp {
            return Time::from_seconds(r.integral(local));
        }
        if self.is_freeze() {
            return Time::ZERO;
        }
        local.mul_f64(self.speed)
    }

    /// Klip içi zamandaki anlık hız.
    pub fn speed_at(&self, local: Time) -> f64 {
        match &self.speed_ramp {
            Some(r) => r.eval(local).max(0.01) as f64,
            None => self.speed,
        }
    }

    /// Klibin tükettiği kaynak süresi.
    pub fn source_span(&self) -> Time {
        self.source_offset(self.duration)
    }

    pub fn source_out(&self) -> Time {
        self.source_in + self.source_span()
    }

    /// Timeline zamanı `t` için kaynak dosyadaki zaman.
    pub fn source_time_at(&self, t: Time) -> Time {
        let local = self.local(t).clamp_to(Time::ZERO, self.duration);
        if self.is_freeze() {
            return self.source_in;
        }
        let d = self.source_offset(local);
        if self.reverse {
            // Ters oynatmada son kareden başla.
            (self.source_out() - d - Time(1)).max(self.source_in)
        } else {
            self.source_in + d
        }
    }

    /// Kaynak zamanının timeline'daki karşılığı (klip dışındaysa `None`). Hız rampasında
    /// yaklaşık değer verir.
    pub fn timeline_time_of_source(&self, st: Time) -> Option<Time> {
        if self.is_freeze() {
            return None;
        }
        let span = self.source_span();
        let d = if self.reverse { self.source_out() - st } else { st - self.source_in };
        if d.is_negative() || d > span {
            return None;
        }
        let local = if self.speed_ramp.is_some() {
            // İkiye bölme: source_offset monoton artar
            let (mut lo, mut hi) = (Time::ZERO, self.duration);
            for _ in 0..40 {
                let mid = Time((lo.0 + hi.0) / 2);
                if self.source_offset(mid) < d {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            hi
        } else {
            d.mul_f64(1.0 / self.speed.max(1e-6))
        };
        Some(self.start + local.min(self.duration))
    }

    /// Giriş/çıkış solmasına göre 0..1 çarpan.
    pub fn fade_factor(&self, t: Time) -> f32 {
        let local = self.local(t);
        let mut f = 1.0f32;
        if self.fade_in.is_positive() && local < self.fade_in {
            f = f.min((local.0 as f64 / self.fade_in.0 as f64) as f32);
        }
        let remaining = self.end() - t;
        if self.fade_out.is_positive() && remaining < self.fade_out {
            f = f.min((remaining.0 as f64 / self.fade_out.0 as f64) as f32);
        }
        f.clamp(0.0, 1.0)
    }

    /// Bu klibin kaynağında kırpma için kullanılabilecek en geniş aralık.
    /// `None` = sınırsız (görsel, metin, renk).
    pub fn max_source_duration(&self, project: &Project) -> Option<Time> {
        match &self.source {
            ClipSource::Media { asset, .. } => project.asset(*asset).and_then(|a| a.duration),
            ClipSource::Nested { sequence, .. } => {
                project.sequence_by_id(*sequence).map(|s| s.duration().max(Time(1)))
            }
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&TextData> {
        match &self.source {
            ClipSource::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn text_mut(&mut self) -> Option<&mut TextData> {
        match &mut self.source {
            ClipSource::Text(t) => Some(t),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Metin ve şekiller
// ---------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextOutline {
    pub color: Color,
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextShadow {
    pub color: Color,
    pub offset: Vec2,
    pub blur: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextBackground {
    pub color: Color,
    pub padding: f32,
    pub radius: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextData {
    pub text: String,
    pub font_family: String,
    /// Proje çözünürlüğünde piksel.
    pub font_size: f32,
    pub color: Color,
    pub bold: bool,
    pub italic: bool,
    pub align: TextAlign,
    pub line_height: f32,
    pub letter_spacing: f32,
    /// Satır kaydırma genişliği (piksel); `None` = kaydırma yok.
    pub wrap_width: Option<f32>,
    pub outline: Option<TextOutline>,
    pub shadow: Option<TextShadow>,
    pub background: Option<TextBackground>,
    /// Aynı kutuda farklı stiller (renk / kalınlık / eğiklik), karakter aralıklarıyla.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<TextSpan>,
    /// Degrade dolgu (stil aralığı rengi olmayan harflere).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gradient: Option<TextGradient>,
    /// Eğri üzerinde metin: toplam yay açısı (derece; + yukarı kemer, − aşağı).
    pub arc: f32,
    /// Harf harf / kelime kelime animasyon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub char_anim: Option<CharAnimation>,
    /// Karaoke: kelimeler klip boyunca sırayla bu renge boyanır.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub karaoke: Option<Color>,
}

/// Metnin bir bölümünün stili. `start..end` karakter (Unicode skaler) indeksleri.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextSpan {
    pub start: usize,
    pub end: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
}

/// İki renkli doğrusal degrade.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextGradient {
    pub start: Color,
    pub end: Color,
    /// Derece: 0 = soldan sağa, 90 = yukarıdan aşağı.
    pub angle: f32,
}

impl Default for TextGradient {
    fn default() -> Self {
        TextGradient {
            start: Color::rgb(1.0, 0.85, 0.3),
            end: Color::rgb(1.0, 0.35, 0.45),
            angle: 90.0,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CharAnimUnit {
    #[default]
    Letter,
    Word,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CharAnimKind {
    #[default]
    Fade,
    /// Aşağıdan yükselerek.
    Rise,
    /// Yukarıdan düşerek.
    Drop,
    /// Zıplayarak.
    Pop,
}

impl CharAnimKind {
    pub const ALL: [CharAnimKind; 4] =
        [CharAnimKind::Fade, CharAnimKind::Rise, CharAnimKind::Drop, CharAnimKind::Pop];

    pub fn label(self) -> &'static str {
        match self {
            CharAnimKind::Fade => "Belirerek",
            CharAnimKind::Rise => "Yükselerek",
            CharAnimKind::Drop => "Düşerek",
            CharAnimKind::Pop => "Zıplayarak",
        }
    }
}

/// Harf / kelime animasyonu: her birim `stagger` gecikmeyle `duration` sürede belirir.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CharAnimation {
    pub unit: CharAnimUnit,
    pub kind: CharAnimKind,
    /// Birimler arası gecikme (sn).
    pub stagger: f32,
    /// Birim başına süre (sn).
    pub duration: f32,
}

impl Default for CharAnimation {
    fn default() -> Self {
        CharAnimation {
            unit: CharAnimUnit::Letter,
            kind: CharAnimKind::Rise,
            stagger: 0.05,
            duration: 0.4,
        }
    }
}

impl CharAnimation {
    /// Tüm birimlerin bitiş zamanı (sn).
    pub fn total(&self, text: &str) -> f32 {
        let n = match self.unit {
            CharAnimUnit::Letter => text.chars().filter(|c| !c.is_whitespace()).count(),
            CharAnimUnit::Word => text.split_whitespace().count(),
        };
        n.saturating_sub(1) as f32 * self.stagger.max(0.0) + self.duration
    }
}

impl Default for TextData {
    fn default() -> Self {
        TextData {
            text: "Başlık".into(),
            font_family: "Sans".into(),
            font_size: 96.0,
            color: Color::WHITE,
            bold: true,
            italic: false,
            align: TextAlign::Center,
            line_height: 1.2,
            letter_spacing: 0.0,
            wrap_width: None,
            outline: None,
            shadow: Some(TextShadow {
                color: Color::rgba(0.0, 0.0, 0.0, 0.6),
                offset: Vec2::new(3.0, 3.0),
                blur: 6.0,
            }),
            background: None,
            spans: Vec::new(),
            gradient: None,
            arc: 0.0,
            char_anim: None,
            karaoke: None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Arrow,
    Line,
    /// Konuşma balonu.
    Callout,
    /// Altındaki görüntüyü bulanıklaştıran alan.
    BlurRegion,
    /// Alan dışını karartan vurgu.
    Spotlight,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 7] = [
        ShapeKind::Rectangle,
        ShapeKind::Ellipse,
        ShapeKind::Arrow,
        ShapeKind::Line,
        ShapeKind::Callout,
        ShapeKind::BlurRegion,
        ShapeKind::Spotlight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Rectangle => "Dikdörtgen",
            ShapeKind::Ellipse => "Elips",
            ShapeKind::Arrow => "Ok",
            ShapeKind::Line => "Çizgi",
            ShapeKind::Callout => "Konuşma balonu",
            ShapeKind::BlurRegion => "Bulanıklaştırma alanı",
            ShapeKind::Spotlight => "Spot ışığı",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShapeData {
    pub kind: ShapeKind,
    /// Piksel cinsinden boyut.
    pub size: Vec2,
    pub fill: Option<Color>,
    pub stroke: Option<TextOutline>,
    pub corner_radius: f32,
    /// Balon içi metin.
    pub text: String,
    pub text_color: Color,
    pub font_size: f32,
    /// Bulanıklaştırma alanı için yarıçap / spot ışığı için karartma oranı.
    pub strength: f32,
}

impl Default for ShapeData {
    fn default() -> Self {
        ShapeData {
            kind: ShapeKind::Rectangle,
            size: Vec2::new(400.0, 240.0),
            fill: None,
            stroke: Some(TextOutline { color: Color::rgb(1.0, 0.25, 0.2), width: 8.0 }),
            corner_radius: 12.0,
            text: String::new(),
            text_color: Color::BLACK,
            font_size: 48.0,
            strength: 0.6,
        }
    }
}

impl ShapeData {
    pub fn new(kind: ShapeKind) -> Self {
        let mut s = ShapeData { kind, ..ShapeData::default() };
        match kind {
            ShapeKind::Arrow | ShapeKind::Line => {
                s.size = Vec2::new(360.0, 0.0);
                s.stroke = Some(TextOutline { color: Color::rgb(1.0, 0.25, 0.2), width: 12.0 });
            }
            ShapeKind::Callout => {
                s.fill = Some(Color::WHITE);
                s.stroke = Some(TextOutline { color: Color::BLACK, width: 4.0 });
                s.text = "Not".into();
                s.size = Vec2::new(420.0, 200.0);
            }
            ShapeKind::BlurRegion => {
                s.stroke = None;
                s.strength = 24.0;
            }
            ShapeKind::Spotlight => {
                s.stroke = None;
                s.strength = 0.6;
                s.corner_radius = 24.0;
            }
            ShapeKind::Ellipse | ShapeKind::Rectangle => {}
        }
        s
    }
}

// ---------------------------------------------------------------------------
// Efektler
// ---------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectKind {
    ColorAdjust,
    Lut,
    BlackWhite,
    Sepia,
    Invert,
    GaussianBlur,
    Sharpen,
    Vignette,
    Grain,
    ChromaKey,
    Pixelate,
    /// Renk tekerlekleri: lift / gamma / gain.
    ColorWheels,
    /// RGB eğrileri (ana + kanal başına 5 nokta).
    Curves,
    /// HSL ikincil düzeltme: bir renk aralığını seçip değiştirir.
    HslSecondary,
    /// WGSL eklenti efekti (`Effect::resource` = eklenti dosyası; parametreler başlıktan).
    Plugin,
    /// Fark anahtarı: temiz plakadan (boş arka plan karesi) farklı pikseller kalır.
    DifferenceKey,
    LightLeak,
    ChromaticAberration,
    Glitch,
    Vhs,
    CameraShake,
    DirectionalBlur,
    RadialBlur,
    ZoomBlur,
    EdgeDetect,
    Posterize,
    Duotone,
    ColorIsolate,
    Mirror,
    Tile,
}

/// Bir efekt parametresinin tanımı.
#[derive(Copy, Clone, Debug)]
pub struct ParamDef {
    pub key: &'static str,
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

macro_rules! params {
    ($($e:expr),* $(,)?) => {{
        const P: &[ParamDef] = &[$($e),*];
        P
    }};
}

const fn p(key: &'static str, label: &'static str, min: f32, max: f32, default: f32) -> ParamDef {
    ParamDef { key, label, min, max, default }
}

impl EffectKind {
    pub const ALL: [EffectKind; 29] = [
        EffectKind::ColorAdjust,
        EffectKind::Lut,
        EffectKind::BlackWhite,
        EffectKind::Sepia,
        EffectKind::Invert,
        EffectKind::GaussianBlur,
        EffectKind::Sharpen,
        EffectKind::Vignette,
        EffectKind::Grain,
        EffectKind::ChromaKey,
        EffectKind::Pixelate,
        EffectKind::ColorWheels,
        EffectKind::Curves,
        EffectKind::HslSecondary,
        EffectKind::DifferenceKey,
        EffectKind::LightLeak,
        EffectKind::ChromaticAberration,
        EffectKind::Glitch,
        EffectKind::Vhs,
        EffectKind::CameraShake,
        EffectKind::DirectionalBlur,
        EffectKind::RadialBlur,
        EffectKind::ZoomBlur,
        EffectKind::EdgeDetect,
        EffectKind::Posterize,
        EffectKind::Duotone,
        EffectKind::ColorIsolate,
        EffectKind::Mirror,
        EffectKind::Tile,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::ColorAdjust => "Renk ayarı",
            EffectKind::Lut => "LUT",
            EffectKind::BlackWhite => "Siyah-beyaz",
            EffectKind::Sepia => "Sepya",
            EffectKind::Invert => "Ters çevir",
            EffectKind::GaussianBlur => "Bulanıklık",
            EffectKind::Sharpen => "Keskinleştir",
            EffectKind::Vignette => "Vinyet",
            EffectKind::Grain => "Gren",
            EffectKind::ChromaKey => "Chroma key (yeşil perde)",
            EffectKind::Pixelate => "Mozaik",
            EffectKind::ColorWheels => "Renk tekerlekleri",
            EffectKind::Curves => "Eğriler",
            EffectKind::HslSecondary => "HSL ikincil",
            EffectKind::Plugin => "Eklenti efekti",
            EffectKind::DifferenceKey => "Arka plan kaldır (fark anahtarı)",
            EffectKind::LightLeak => "Işık sızması",
            EffectKind::ChromaticAberration => "Kromatik sapma",
            EffectKind::Glitch => "Glitch",
            EffectKind::Vhs => "VHS",
            EffectKind::CameraShake => "Kamera sallanması",
            EffectKind::DirectionalBlur => "Yönlü bulanıklık",
            EffectKind::RadialBlur => "Dönen bulanıklık",
            EffectKind::ZoomBlur => "Yakınlaşma bulanıklığı",
            EffectKind::EdgeDetect => "Kenar algılama",
            EffectKind::Posterize => "Posterize",
            EffectKind::Duotone => "İki ton",
            EffectKind::ColorIsolate => "Tek rengi bırak",
            EffectKind::Mirror => "Ayna",
            EffectKind::Tile => "Döşeme",
        }
    }

    pub fn params(self) -> &'static [ParamDef] {
        match self {
            EffectKind::ColorAdjust => params![
                p("exposure", "Pozlama", -3.0, 3.0, 0.0),
                p("brightness", "Parlaklık", -1.0, 1.0, 0.0),
                p("contrast", "Kontrast", -1.0, 1.0, 0.0),
                p("saturation", "Doygunluk", -1.0, 1.0, 0.0),
                p("vibrance", "Canlılık", -1.0, 1.0, 0.0),
                p("temperature", "Sıcaklık", -1.0, 1.0, 0.0),
                p("tint", "Ton", -1.0, 1.0, 0.0),
                p("highlights", "Açık tonlar", -1.0, 1.0, 0.0),
                p("shadows", "Koyu tonlar", -1.0, 1.0, 0.0),
                p("gamma", "Gama", 0.2, 3.0, 1.0),
            ],
            EffectKind::Lut => params![p("intensity", "Yoğunluk", 0.0, 1.0, 1.0)],
            EffectKind::BlackWhite => params![p("amount", "Miktar", 0.0, 1.0, 1.0)],
            EffectKind::Sepia => params![p("amount", "Miktar", 0.0, 1.0, 1.0)],
            EffectKind::Invert => params![p("amount", "Miktar", 0.0, 1.0, 1.0)],
            EffectKind::GaussianBlur => params![p("radius", "Yarıçap", 0.0, 64.0, 8.0)],
            EffectKind::Sharpen => params![p("amount", "Miktar", 0.0, 3.0, 0.6)],
            EffectKind::Vignette => params![
                p("amount", "Miktar", 0.0, 1.0, 0.5),
                p("size", "Boyut", 0.1, 1.5, 0.75),
                p("softness", "Yumuşaklık", 0.01, 1.0, 0.45),
            ],
            EffectKind::Grain => {
                params![p("amount", "Miktar", 0.0, 1.0, 0.15), p("size", "Boyut", 0.5, 4.0, 1.0),]
            }
            EffectKind::ChromaKey => params![
                p("key_r", "Anahtar kırmızı", 0.0, 1.0, 0.0),
                p("key_g", "Anahtar yeşil", 0.0, 1.0, 1.0),
                p("key_b", "Anahtar mavi", 0.0, 1.0, 0.0),
                p("similarity", "Benzerlik", 0.0, 1.0, 0.35),
                p("smoothness", "Yumuşaklık", 0.0, 1.0, 0.1),
                p("spill", "Taşma bastırma", 0.0, 1.0, 0.5),
            ],
            EffectKind::Pixelate => params![p("size", "Blok boyutu", 2.0, 128.0, 16.0)],
            EffectKind::ColorWheels => params![
                p("lift_r", "Lift R", -1.0, 1.0, 0.0),
                p("lift_g", "Lift G", -1.0, 1.0, 0.0),
                p("lift_b", "Lift B", -1.0, 1.0, 0.0),
                p("lift_y", "Lift", -1.0, 1.0, 0.0),
                p("gamma_r", "Gamma R", -1.0, 1.0, 0.0),
                p("gamma_g", "Gamma G", -1.0, 1.0, 0.0),
                p("gamma_b", "Gamma B", -1.0, 1.0, 0.0),
                p("gamma_y", "Gamma", -1.0, 1.0, 0.0),
                p("gain_r", "Gain R", -1.0, 1.0, 0.0),
                p("gain_g", "Gain G", -1.0, 1.0, 0.0),
                p("gain_b", "Gain B", -1.0, 1.0, 0.0),
                p("gain_y", "Gain", -1.0, 1.0, 0.0),
            ],
            EffectKind::Curves => params![
                p("m0", "Ana 0", 0.0, 1.0, 0.0),
                p("m1", "Ana 1", 0.0, 1.0, 0.25),
                p("m2", "Ana 2", 0.0, 1.0, 0.5),
                p("m3", "Ana 3", 0.0, 1.0, 0.75),
                p("m4", "Ana 4", 0.0, 1.0, 1.0),
                p("r0", "Kırmızı 0", 0.0, 1.0, 0.0),
                p("r1", "Kırmızı 1", 0.0, 1.0, 0.25),
                p("r2", "Kırmızı 2", 0.0, 1.0, 0.5),
                p("r3", "Kırmızı 3", 0.0, 1.0, 0.75),
                p("r4", "Kırmızı 4", 0.0, 1.0, 1.0),
                p("g0", "Yeşil 0", 0.0, 1.0, 0.0),
                p("g1", "Yeşil 1", 0.0, 1.0, 0.25),
                p("g2", "Yeşil 2", 0.0, 1.0, 0.5),
                p("g3", "Yeşil 3", 0.0, 1.0, 0.75),
                p("g4", "Yeşil 4", 0.0, 1.0, 1.0),
                p("b0", "Mavi 0", 0.0, 1.0, 0.0),
                p("b1", "Mavi 1", 0.0, 1.0, 0.25),
                p("b2", "Mavi 2", 0.0, 1.0, 0.5),
                p("b3", "Mavi 3", 0.0, 1.0, 0.75),
                p("b4", "Mavi 4", 0.0, 1.0, 1.0),
            ],
            EffectKind::HslSecondary => params![
                p("hue", "Ton merkezi", 0.0, 360.0, 120.0),
                p("hue_width", "Ton genişliği", 1.0, 180.0, 30.0),
                p("sat_min", "En az doygunluk", 0.0, 1.0, 0.15),
                p("lum_min", "En az parlaklık", 0.0, 1.0, 0.05),
                p("lum_max", "En çok parlaklık", 0.0, 1.0, 0.95),
                p("softness", "Yumuşaklık", 0.0, 1.0, 0.25),
                p("hue_shift", "Ton kaydır", -180.0, 180.0, 0.0),
                p("sat", "Doygunluk", -1.0, 1.0, 0.0),
                p("lum", "Parlaklık", -1.0, 1.0, 0.0),
                p("show_mask", "Maskeyi göster", 0.0, 1.0, 0.0),
            ],
            EffectKind::Plugin => params![],
            EffectKind::DifferenceKey => params![
                p("threshold", "Eşik", 0.0, 1.0, 0.12),
                p("softness", "Yumuşaklık", 0.0, 1.0, 0.08),
                p("show_mask", "Maskeyi göster", 0.0, 1.0, 0.0),
            ],
            EffectKind::LightLeak => params![
                p("amount", "Miktar", 0.0, 1.0, 0.6),
                p("hue", "Ton", 0.0, 360.0, 30.0),
                p("speed", "Hız", 0.0, 3.0, 1.0),
                p("size", "Boyut", 0.2, 2.0, 1.0),
            ],
            EffectKind::ChromaticAberration => params![
                p("amount", "Miktar (px)", 0.0, 40.0, 6.0),
                p("angle", "Açı", 0.0, 360.0, 0.0),
            ],
            EffectKind::Glitch => params![
                p("amount", "Miktar", 0.0, 1.0, 0.5),
                p("rows", "Şerit sayısı", 2.0, 60.0, 18.0),
                p("speed", "Hız", 0.0, 30.0, 12.0),
            ],
            EffectKind::Vhs => params![
                p("amount", "Miktar", 0.0, 1.0, 0.7),
                p("noise", "Parazit", 0.0, 1.0, 0.3),
                p("scanlines", "Tarama çizgileri", 0.0, 1.0, 0.5),
            ],
            EffectKind::CameraShake => params![
                p("amount", "Miktar (px)", 0.0, 100.0, 12.0),
                p("speed", "Hız (Hz)", 0.1, 20.0, 4.0),
                p("rotation", "Döndürme (°)", 0.0, 10.0, 1.0),
            ],
            EffectKind::DirectionalBlur => params![
                p("length", "Uzunluk (px)", 0.0, 200.0, 30.0),
                p("angle", "Açı", 0.0, 360.0, 0.0),
            ],
            EffectKind::RadialBlur => params![
                p("angle", "Açı (°)", 0.0, 45.0, 6.0),
                p("center_x", "Merkez X", 0.0, 1.0, 0.5),
                p("center_y", "Merkez Y", 0.0, 1.0, 0.5),
            ],
            EffectKind::ZoomBlur => params![
                p("amount", "Miktar", 0.0, 1.0, 0.25),
                p("center_x", "Merkez X", 0.0, 1.0, 0.5),
                p("center_y", "Merkez Y", 0.0, 1.0, 0.5),
            ],
            EffectKind::EdgeDetect => params![
                p("amount", "Miktar", 0.0, 1.0, 1.0),
                p("invert", "Ters (açık zemin)", 0.0, 1.0, 0.0),
            ],
            EffectKind::Posterize => params![p("levels", "Seviye", 2.0, 32.0, 6.0)],
            EffectKind::Duotone => params![
                p("amount", "Miktar", 0.0, 1.0, 1.0),
                p("dark_r", "Koyu: kırmızı", 0.0, 1.0, 0.1),
                p("dark_g", "Koyu: yeşil", 0.0, 1.0, 0.05),
                p("dark_b", "Koyu: mavi", 0.0, 1.0, 0.35),
                p("light_r", "Açık: kırmızı", 0.0, 1.0, 1.0),
                p("light_g", "Açık: yeşil", 0.0, 1.0, 0.75),
                p("light_b", "Açık: mavi", 0.0, 1.0, 0.4),
            ],
            EffectKind::ColorIsolate => params![
                p("hue", "Ton", 0.0, 360.0, 0.0),
                p("width", "Genişlik", 5.0, 180.0, 40.0),
                p("softness", "Yumuşaklık", 0.0, 1.0, 0.3),
                p("amount", "Miktar", 0.0, 1.0, 1.0),
            ],
            EffectKind::Mirror => {
                params![p("mode", "Yön (0 sol, 1 sağ, 2 üst, 3 alt)", 0.0, 3.0, 0.0)]
            }
            EffectKind::Tile => {
                params![p("count", "Sayı", 1.0, 8.0, 2.0), p("mirror", "Aynalı", 0.0, 1.0, 0.0),]
            }
        }
    }

    /// Kaynak dosya (LUT) gerektiriyor mu?
    pub fn needs_resource(self) -> bool {
        matches!(self, EffectKind::Lut)
    }

    /// Referans görüntü (temiz plaka) kullanıyor mu?
    pub fn needs_plate(self) -> bool {
        matches!(self, EffectKind::DifferenceKey)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub id: EffectId,
    pub kind: EffectKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub params: BTreeMap<String, Animatable<f32>>,
    /// LUT dosyası vb.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<PathBuf>,
}

fn default_true() -> bool {
    true
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        let params = kind
            .params()
            .iter()
            .map(|p| (p.key.to_string(), Animatable::constant(p.default)))
            .collect();
        Effect { id: EffectId::new(), kind, enabled: true, params, resource: None }
    }

    /// Parametre değeri (eksikse varsayılan).
    pub fn param(&self, key: &str, local: Time) -> f32 {
        if let Some(a) = self.params.get(key) {
            return a.eval(local);
        }
        self.kind.params().iter().find(|p| p.key == key).map(|p| p.default).unwrap_or(0.0)
    }

    pub fn reset(&mut self) {
        let fresh = Effect::new(self.kind);
        self.params = fresh.params;
    }
}

/// Ses efekti türleri.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AudioEffectKind {
    /// 3 bantlı parametrik EQ + alçak kesim.
    Eq,
    Compressor,
    Limiter,
    Reverb,
    DeEsser,
    /// Harici CLAP eklentisi (`AudioEffect::plugin` yolu ve kimliği).
    Plugin,
    /// Gürültü kapısı: eşiğin altındaki sesi kısar.
    Gate,
    /// Spektral gürültü azaltma (gürültü tabanını kendisi öğrenir).
    SpectralDenoise,
    /// 50 / 60 Hz uğultu ve harmoniklerini giderme.
    HumRemoval,
}

impl AudioEffectKind {
    pub const BUILTIN: [AudioEffectKind; 8] = [
        AudioEffectKind::SpectralDenoise,
        AudioEffectKind::HumRemoval,
        AudioEffectKind::Eq,
        AudioEffectKind::Compressor,
        AudioEffectKind::Gate,
        AudioEffectKind::Limiter,
        AudioEffectKind::Reverb,
        AudioEffectKind::DeEsser,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AudioEffectKind::Eq => "Ekolayzer (EQ)",
            AudioEffectKind::Compressor => "Kompresör",
            AudioEffectKind::Limiter => "Limitör",
            AudioEffectKind::Reverb => "Yankı (reverb)",
            AudioEffectKind::DeEsser => "De-esser",
            AudioEffectKind::Plugin => "CLAP eklentisi",
            AudioEffectKind::Gate => "Gürültü kapısı",
            AudioEffectKind::SpectralDenoise => "Spektral gürültü azaltma",
            AudioEffectKind::HumRemoval => "Uğultu giderme (50 / 60 Hz)",
        }
    }

    pub fn params(self) -> &'static [ParamDef] {
        match self {
            AudioEffectKind::Eq => params![
                p("hpf", "Alçak kesim (Hz, 0 = kapalı)", 0.0, 400.0, 0.0),
                p("low_freq", "Bas frekansı", 30.0, 500.0, 100.0),
                p("low_gain", "Bas (dB)", -18.0, 18.0, 0.0),
                p("mid_freq", "Orta frekans", 200.0, 8000.0, 1000.0),
                p("mid_gain", "Orta (dB)", -18.0, 18.0, 0.0),
                p("mid_q", "Orta Q", 0.3, 8.0, 1.0),
                p("high_freq", "Tiz frekansı", 2000.0, 16000.0, 8000.0),
                p("high_gain", "Tiz (dB)", -18.0, 18.0, 0.0),
            ],
            AudioEffectKind::Compressor => params![
                p("threshold", "Eşik (dB)", -60.0, 0.0, -18.0),
                p("ratio", "Oran", 1.0, 20.0, 4.0),
                p("attack", "Atak (ms)", 0.1, 200.0, 10.0),
                p("release", "Bırakma (ms)", 10.0, 2000.0, 150.0),
                p("knee", "Diz (dB)", 0.0, 12.0, 6.0),
                p("makeup", "Kazanç (dB)", 0.0, 24.0, 0.0),
            ],
            AudioEffectKind::Limiter => params![
                p("ceiling", "Tavan (dB)", -12.0, 0.0, -1.0),
                p("release", "Bırakma (ms)", 1.0, 1000.0, 60.0),
            ],
            AudioEffectKind::Reverb => params![
                p("room", "Oda boyutu", 0.0, 1.0, 0.5),
                p("damping", "Sönümleme", 0.0, 1.0, 0.5),
                p("wet", "Islak", 0.0, 1.0, 0.25),
                p("width", "Genişlik", 0.0, 1.0, 1.0),
            ],
            AudioEffectKind::DeEsser => params![
                p("freq", "Frekans", 2000.0, 12000.0, 6000.0),
                p("threshold", "Eşik (dB)", -60.0, 0.0, -30.0),
                p("reduction", "En çok azaltma (dB)", 0.0, 24.0, 8.0),
            ],
            AudioEffectKind::Plugin => params![p("mix", "Karışım", 0.0, 1.0, 1.0)],
            AudioEffectKind::Gate => params![
                p("threshold", "Eşik (dB)", -80.0, 0.0, -45.0),
                p("attack", "Atak (ms)", 0.1, 50.0, 2.0),
                p("release", "Bırakma (ms)", 10.0, 1000.0, 150.0),
                p("range", "Azaltma (dB)", -80.0, 0.0, -60.0),
            ],
            AudioEffectKind::SpectralDenoise => params![
                p("reduction", "En çok azaltma (dB)", 0.0, 40.0, 14.0),
                p("sensitivity", "Hassasiyet", 0.0, 1.0, 0.5),
            ],
            AudioEffectKind::HumRemoval => params![
                p("freq", "Şebeke frekansı (Hz)", 50.0, 60.0, 50.0),
                p("harmonics", "Harmonik sayısı", 1.0, 12.0, 6.0),
                p("q", "Darlık (Q)", 5.0, 80.0, 30.0),
            ],
        }
    }

    /// "Konuşmayı iyileştir" hazır zinciri: uğultu, gürültü, alçak kesim + parlaklık, kompresör,
    /// de-esser, limitör.
    pub fn voice_chain() -> Vec<AudioEffect> {
        let mut eq = AudioEffect::new(AudioEffectKind::Eq);
        eq.params.insert("hpf".into(), 80.0);
        eq.params.insert("mid_freq".into(), 3500.0);
        eq.params.insert("mid_gain".into(), 2.5);
        eq.params.insert("low_gain".into(), -1.5);
        let mut comp = AudioEffect::new(AudioEffectKind::Compressor);
        comp.params.insert("threshold".into(), -22.0);
        comp.params.insert("ratio".into(), 3.0);
        comp.params.insert("makeup".into(), 4.0);
        vec![
            AudioEffect::new(AudioEffectKind::HumRemoval),
            AudioEffect::new(AudioEffectKind::SpectralDenoise),
            eq,
            comp,
            AudioEffect::new(AudioEffectKind::DeEsser),
            AudioEffect::new(AudioEffectKind::Limiter),
        ]
    }
}

/// Ses efekti örneği (track, bus veya ana çıkışta).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioEffect {
    pub id: EffectId,
    pub kind: AudioEffectKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    /// CLAP eklentisi: (dosya yolu, eklenti kimliği).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<(PathBuf, String)>,
}

impl AudioEffect {
    pub fn new(kind: AudioEffectKind) -> Self {
        let params = kind.params().iter().map(|p| (p.key.to_string(), p.default)).collect();
        AudioEffect { id: EffectId::new(), kind, enabled: true, params, plugin: None }
    }

    pub fn param(&self, key: &str) -> f32 {
        self.params.get(key).copied().unwrap_or_else(|| {
            self.kind.params().iter().find(|p| p.key == key).map(|p| p.default).unwrap_or(0.0)
        })
    }
}

// ---------------------------------------------------------------------------
// Geçişler
// ---------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransitionKind {
    Dissolve,
    DipToBlack,
    DipToWhite,
    WipeLeft,
    WipeRight,
    WipeUp,
    WipeDown,
    SlideLeft,
    SlideRight,
    PushLeft,
    PushRight,
    ZoomIn,
    CircleOpen,
    Blur,
    Swirl,
    Spin,
    PageSlide,
    LightBurst,
    Glitch,
    SlideBlur,
    /// Konuşan kafa atlama kesimi: iki kare hizalanarak geçilir.
    MorphCut,
}

impl TransitionKind {
    pub const ALL: [TransitionKind; 21] = [
        TransitionKind::Dissolve,
        TransitionKind::DipToBlack,
        TransitionKind::DipToWhite,
        TransitionKind::WipeLeft,
        TransitionKind::WipeRight,
        TransitionKind::WipeUp,
        TransitionKind::WipeDown,
        TransitionKind::SlideLeft,
        TransitionKind::SlideRight,
        TransitionKind::PushLeft,
        TransitionKind::PushRight,
        TransitionKind::ZoomIn,
        TransitionKind::CircleOpen,
        TransitionKind::Blur,
        TransitionKind::Swirl,
        TransitionKind::Spin,
        TransitionKind::PageSlide,
        TransitionKind::LightBurst,
        TransitionKind::Glitch,
        TransitionKind::SlideBlur,
        TransitionKind::MorphCut,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TransitionKind::Dissolve => "Çapraz geçiş",
            TransitionKind::DipToBlack => "Siyaha geçiş",
            TransitionKind::DipToWhite => "Beyaza geçiş",
            TransitionKind::WipeLeft => "Silme (sola)",
            TransitionKind::WipeRight => "Silme (sağa)",
            TransitionKind::WipeUp => "Silme (yukarı)",
            TransitionKind::WipeDown => "Silme (aşağı)",
            TransitionKind::SlideLeft => "Kaydır (sola)",
            TransitionKind::SlideRight => "Kaydır (sağa)",
            TransitionKind::PushLeft => "İt (sola)",
            TransitionKind::PushRight => "İt (sağa)",
            TransitionKind::ZoomIn => "Yakınlaşma",
            TransitionKind::CircleOpen => "Daire açılış",
            TransitionKind::Blur => "Bulanık geçiş",
            TransitionKind::Swirl => "Girdap",
            TransitionKind::Spin => "Döndürerek",
            TransitionKind::PageSlide => "Sayfa kaydırma",
            TransitionKind::LightBurst => "Işık patlaması",
            TransitionKind::Glitch => "Glitch geçişi",
            TransitionKind::SlideBlur => "Kayan bulanık",
            TransitionKind::MorphCut => "Morph cut (konuşan kafa)",
        }
    }

    pub fn index(self) -> u32 {
        TransitionKind::ALL.iter().position(|k| *k == self).unwrap_or(0) as u32
    }
}

/// Aynı track'te bitişik iki klip arasındaki geçiş. Geçiş, kesim noktasının
/// ortasına yerleşir: soldaki klip `duration/2` kadar uzatılmış, sağdaki o kadar
/// erken başlamış gibi işlenir (kaynakta yeterli malzeme yoksa kenar kare dondurulur).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub id: TransitionId,
    pub kind: TransitionKind,
    pub duration: Time,
    pub left: ClipId,
    pub right: ClipId,
    /// Ses track'lerinde çapraz geçiş eğrisi.
    #[serde(default, skip_serializing_if = "is_default_curve")]
    pub audio_curve: CrossfadeCurve,
}

fn is_default_curve(c: &CrossfadeCurve) -> bool {
    *c == CrossfadeCurve::EqualPower
}

impl Transition {
    pub fn new(kind: TransitionKind, duration: Time, left: ClipId, right: ClipId) -> Self {
        Transition {
            id: TransitionId::new(),
            kind,
            duration,
            left,
            right,
            audio_curve: CrossfadeCurve::EqualPower,
        }
    }

    /// Kesim noktasına göre geçişin timeline aralığı.
    pub fn range(&self, cut: Time) -> (Time, Time) {
        let half = self.duration / 2;
        (cut - half, cut - half + self.duration)
    }
}

// ---------------------------------------------------------------------------
// Maskeler
// ---------------------------------------------------------------------------

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaskKind {
    Rectangle,
    Ellipse,
    /// Normalleştirilmiş noktalarla çokgen.
    Polygon,
    /// Bezier eğrili kenarlar (kalem aracı).
    Bezier,
}

impl MaskKind {
    pub const ALL: [MaskKind; 4] =
        [MaskKind::Rectangle, MaskKind::Ellipse, MaskKind::Polygon, MaskKind::Bezier];

    pub fn label(self) -> &'static str {
        match self {
            MaskKind::Rectangle => "Dikdörtgen",
            MaskKind::Ellipse => "Elips",
            MaskKind::Polygon => "Çokgen",
            MaskKind::Bezier => "Bezier (kalem)",
        }
    }
}

/// Klip maskesi. Konum ve boyut klibin içerik alanına göre 0..1 kesirlerdir.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub kind: MaskKind,
    pub center: Animatable<Vec2>,
    pub size: Animatable<Vec2>,
    /// Derece
    #[serde(default)]
    pub rotation: f32,
    /// Kenar yumuşatma (içerik pikseli)
    #[serde(default)]
    pub feather: f32,
    #[serde(default)]
    pub invert: bool,
    #[serde(default = "default_one")]
    pub opacity: f32,
    /// Çokgen noktaları (0..1)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Vec2>,
    /// Bezier tutamaçları: her nokta için (giriş, çıkış) göreli kayma (0..1 uzayında).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handles: Vec<[Vec2; 2]>,
    /// Maske genişletme (+) / daraltma (−), içerik pikseli.
    #[serde(default)]
    pub expand: f32,
}

fn default_one() -> f32 {
    1.0
}

impl Mask {
    pub fn new(kind: MaskKind) -> Self {
        let points = match kind {
            MaskKind::Polygon => {
                vec![Vec2::new(0.5, 0.2), Vec2::new(0.8, 0.75), Vec2::new(0.2, 0.75)]
            }
            MaskKind::Bezier => vec![
                Vec2::new(0.5, 0.2),
                Vec2::new(0.8, 0.5),
                Vec2::new(0.5, 0.8),
                Vec2::new(0.2, 0.5),
            ],
            _ => Vec::new(),
        };
        let handles = if kind == MaskKind::Bezier {
            // Daireye yakın başlangıç: teğetler komşu yönünde
            vec![
                [Vec2::new(-0.16, 0.0), Vec2::new(0.16, 0.0)],
                [Vec2::new(0.0, -0.16), Vec2::new(0.0, 0.16)],
                [Vec2::new(0.16, 0.0), Vec2::new(-0.16, 0.0)],
                [Vec2::new(0.0, 0.16), Vec2::new(0.0, -0.16)],
            ]
        } else {
            Vec::new()
        };
        Mask {
            kind,
            center: Animatable::constant(Vec2::new(0.5, 0.5)),
            size: Animatable::constant(Vec2::new(0.6, 0.6)),
            rotation: 0.0,
            feather: 20.0,
            invert: false,
            opacity: 1.0,
            points,
            handles,
            expand: 0.0,
        }
    }
}

// ---------------------------------------------------------------------------
// Görüntü sabitleme
// ---------------------------------------------------------------------------

/// Bir kaynak karesinin sabitleme düzeltmesi.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StabilizeSample {
    /// Kaynak dosyadaki zaman.
    pub time: Time,
    /// İçeriğe uygulanacak kaydırma (görüntü pikseli).
    pub offset: Vec2,
}

/// Klibin sabitleme verisi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stabilization {
    pub samples: Vec<StabilizeSample>,
    /// Kenar boşluklarını gizlemek için yakınlaştırma (≥ 1).
    pub zoom: f32,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Stabilization {
    /// Kaynak zamanındaki düzeltme (doğrusal ara değer).
    pub fn offset_at(&self, t: Time) -> Vec2 {
        let s = &self.samples;
        if s.is_empty() {
            return Vec2::ZERO;
        }
        let i = s.partition_point(|x| x.time <= t);
        if i == 0 {
            return s[0].offset;
        }
        if i >= s.len() {
            return s[s.len() - 1].offset;
        }
        let (a, b) = (s[i - 1], s[i]);
        let span = (b.time - a.time).0.max(1) as f32;
        let f = ((t - a.time).0 as f32 / span).clamp(0.0, 1.0);
        a.offset + (b.offset - a.offset) * f
    }
}
