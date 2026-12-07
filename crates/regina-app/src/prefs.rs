//! Kullanıcı tercihleri (`%APPDATA%\Regina\prefs.json`).

use crate::i18n::Language;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PreviewQuality {
    #[default]
    Auto,
    Full,
    Half,
    Quarter,
}

impl PreviewQuality {
    pub const ALL: [PreviewQuality; 4] =
        [PreviewQuality::Auto, PreviewQuality::Full, PreviewQuality::Half, PreviewQuality::Quarter];

    pub fn label(self) -> &'static str {
        match self {
            PreviewQuality::Auto => "Otomatik",
            PreviewQuality::Full => "Tam",
            PreviewQuality::Half => "Yarım",
            PreviewQuality::Quarter => "Çeyrek",
        }
    }

    pub fn factor(self) -> f32 {
        match self {
            PreviewQuality::Auto | PreviewQuality::Full => 1.0,
            PreviewQuality::Half => 0.5,
            PreviewQuality::Quarter => 0.25,
        }
    }
}

/// Kullanıcının kaydettiği efekt yığını.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EffectPreset {
    pub name: String,
    pub effects: Vec<regina_core::Effect>,
}

/// Varsayılan yerleşim düzeltildiğinde artırılır.
pub const LAYOUT_REV: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub language: Language,
    pub recent: Vec<PathBuf>,
    pub autosave_secs: u32,
    pub preview_quality: PreviewQuality,
    /// Önizlemede de hareket bulanıklığı (proje ayarında açıksa).
    #[serde(default)]
    pub preview_motion_blur: bool,
    /// Sık kullanılan efektler (kütüphanede yıldızlı, en üstte).
    #[serde(default)]
    pub fav_effects: Vec<String>,
    pub use_proxies: bool,
    pub snapping: bool,
    pub show_start_screen: bool,
    pub scrub_audio: bool,
    pub last_export_dir: Option<PathBuf>,
    pub last_import_dir: Option<PathBuf>,
    pub hardware_encode: bool,
    /// Donanım ile video çözme (D3D11VA, kopyalayarak).
    pub hardware_decode: bool,
    /// Otomatik altyazı: whisper.cpp aracı, model dosyası ve dil ("" = otomatik).
    pub whisper_cli: Option<PathBuf>,
    pub whisper_model: Option<PathBuf>,
    pub caption_language: String,
    pub default_image_secs: f32,
    pub show_filmstrips: bool,
    pub show_waveforms: bool,
    pub effect_presets: Vec<EffectPreset>,
    /// "Özellikleri yapıştır" penceresinde son seçilen gruplar.
    pub paste_attrs: regina_core::edit::AttrMask,
    /// Arayüz teması.
    pub theme: crate::theme::ThemeChoice,
    /// Boşluk yoğunluğu.
    pub density: crate::theme::Density,
    /// Panel gövdelerinin iç boşluğu.
    pub panel_padding: crate::theme::PanelPadding,
    /// Yüksek kontrast (kenarlıklar ve soluk metin güçlenir).
    pub high_contrast: bool,
    /// Gösterilmiş bağlamsal ipuçları (her biri bir kez).
    pub seen_tips: Vec<String>,
    /// Yapay zeka ajanlarının erişim düzeyi (canlı köprü).
    pub agent_access: crate::agent::AgentAccess,
    /// Uygulama içi Asistan modeli (Faz 16).
    pub assistant_model: String,
    /// Araçların döndürdüğü görüntüler Asistan'la modele gönderilir.
    pub assistant_send_images: bool,
    /// Son açılan görseller (Faz 10).
    pub recent_images: Vec<PathBuf>,
    /// Görsel dışa aktarımında JPEG kalitesi.
    pub image_jpeg_quality: u8,
    /// Son "Yeni görsel" boyutu.
    pub last_image_size: (u32, u32),
    /// Son açılan ses belgeleri (Faz 11).
    pub recent_audio: Vec<PathBuf>,
    /// Ses düzenleyicide kayıplı biçimlerin bit hızı (bps).
    pub audio_bitrate: u32,
    /// DAW ses cihazı (Faz 14).
    pub daw_audio: regina_seq::device::DeviceConfig,
    /// DAW: ızgaraya yaslama.
    pub daw_snap: bool,
    /// Arayüz ölçeği (egui yakınlaştırma çarpanı, 0.8–2.0).
    pub ui_scale: f32,
    /// Animasyonları kapat.
    pub reduce_motion: bool,
    /// İlk çalıştırma turu tamamlandı mı?
    pub tour_done: bool,
    /// Kullanıcının adlandırdığı yerleşimler.
    pub custom_layouts: Vec<(String, egui_dock::DockState<crate::dock::Tab>)>,
    /// Etkin çalışma alanı ve son panel yerleşimi.
    pub workspace: crate::dock::Workspace,
    pub dock: Option<egui_dock::DockState<crate::dock::Tab>>,
    /// Yerleşim düzeltme sürümü: eski sürümlerin hatalı varsayılan yerleşimi bir kez sıfırlanır.
    /// Dosyada yoksa 0 (eski sürüm) sayılır.
    #[serde(default)]
    pub layout_rev: u32,
    /// Kullanıcının kaydettiği çalışma alanı yerleşimleri.
    pub saved_layouts: Vec<(crate::dock::Workspace, egui_dock::DockState<crate::dock::Tab>)>,
    /// Özelleştirilmiş kısayollar: komut kimliği → bağlamalar ("Ctrl+Shift+S").
    pub shortcuts: std::collections::BTreeMap<String, Vec<String>>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            // İlk açılışta sistem dili; testler her zaman Türkçe
            language: if cfg!(test) { Language::Turkish } else { Language::system() },
            recent: Vec::new(),
            autosave_secs: 60,
            preview_quality: PreviewQuality::Auto,
            preview_motion_blur: false,
            fav_effects: Vec::new(),
            use_proxies: false,
            snapping: true,
            show_start_screen: true,
            scrub_audio: true,
            last_export_dir: None,
            last_import_dir: None,
            hardware_encode: false,
            hardware_decode: false,
            whisper_cli: None,
            whisper_model: None,
            caption_language: "tr".into(),
            default_image_secs: 5.0,
            show_filmstrips: true,
            show_waveforms: true,
            effect_presets: Vec::new(),
            paste_attrs: Default::default(),
            theme: Default::default(),
            density: Default::default(),
            panel_padding: Default::default(),
            high_contrast: false,
            seen_tips: Vec::new(),
            agent_access: crate::agent::AgentAccess::default(),
            assistant_model: regina_agent::assistant::DEFAULT_MODEL.to_string(),
            assistant_send_images: true,
            recent_images: Vec::new(),
            image_jpeg_quality: 90,
            last_image_size: (1920, 1080),
            recent_audio: Vec::new(),
            audio_bitrate: 192_000,
            daw_audio: Default::default(),
            daw_snap: true,
            ui_scale: 1.0,
            reduce_motion: false,
            tour_done: false,
            custom_layouts: Vec::new(),
            workspace: crate::dock::Workspace::Edit,
            dock: None,
            layout_rev: LAYOUT_REV,
            saved_layouts: Vec::new(),
            shortcuts: std::collections::BTreeMap::new(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("Regina")
}

pub fn autosave_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Regina").join("autosave")
}

impl Prefs {
    fn path() -> PathBuf {
        config_dir().join("prefs.json")
    }

    pub fn load() -> Self {
        // Testler kullanıcının tercihlerinden etkilenmesin
        if cfg!(test) {
            return Prefs::default();
        }
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if cfg!(test) {
            return;
        }
        let _ = std::fs::create_dir_all(config_dir());
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), t);
        }
    }

    pub fn add_recent_image(&mut self, path: &Path) {
        self.recent_images.retain(|p| p != path);
        self.recent_images.insert(0, path.to_path_buf());
        self.recent_images.truncate(12);
    }

    pub fn add_recent_audio(&mut self, path: &Path) {
        self.recent_audio.retain(|p| p != path);
        self.recent_audio.insert(0, path.to_path_buf());
        self.recent_audio.truncate(12);
    }

    pub fn add_recent(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(12);
    }
}
