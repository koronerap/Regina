//! # regina-render
//!
//! wgpu tabanlı compositor. Motor (`regina-engine`) her kare için bir [`FrameDesc`] üretir;
//! [`Renderer`] bunu GPU'da birleştirir. Önizleme ve dışa aktarma aynı yolu kullanır.
//!
//! - Tuval ön-çarpılmış alfa tutar, harmanlama gama uzayındadır (tüketici editörleri gibi).
//! - Her katman bir tam ekran geçişle (ping-pong) birleştirilir: dönüşüm, kırpma, köşe
//!   yuvarlama, karışım modları ve kenar yumuşatma shader'da yapılır.
//! - Geçişler, iki alt kompozisyonu (A ve B) birleştiren ayrı bir geçiştir.

mod gpu;
pub mod lut;
pub mod mask;
pub mod plugin;
pub mod shapes;
pub mod text;

pub use eframe::wgpu;
pub use glam::{Affine2, Vec2};
pub use gpu::{RenderStats, Renderer, headless_device};

use regina_core::{BlendMode, Color, CropRect, EffectKind, OutputTransform, TransitionKind};
use regina_media::VideoFrame;
use std::path::PathBuf;
use std::sync::Arc;

/// CPU'da üretilmiş düz alfalı RGBA görüntü (metin, şekil...).
#[derive(Clone, Debug)]
pub struct RasterImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Clone)]
pub enum LayerContent {
    /// Video karesi. `slot`: aynı kaynağın ardışık karelerinin yükleneceği doku yuvası;
    /// `version`: kare kimliği (değişince yeniden yüklenir).
    Frame { slot: u64, version: u64, frame: Arc<VideoFrame> },
    /// Raster görüntü; `key` içerik özeti.
    Image { key: u64, image: Arc<RasterImage> },
    /// Katman alanını dolduran düz renk.
    Solid(Color),
    /// Alt kompozisyon (iç içe sekans): öğeler tuval boyutunda saydam bir hedefe çizilir,
    /// sonra katman olarak (ön-çarpılmış) birleştirilir.
    Precomp(Vec<Item>),
}

/// Katman maskesi: katman alanına gerilen alfa görüntüsü.
#[derive(Clone)]
pub struct LayerMask {
    pub key: u64,
    pub image: Arc<RasterImage>,
}

/// Bir efekt geçişi (parametreler shader sırasıyla).
#[derive(Clone, Debug)]
pub struct EffectPass {
    pub kind: EffectKind,
    pub params: [f32; 24],
    pub lut: Option<PathBuf>,
    /// Özel shader kimliği (ör. kaynak renk dönüşümü); `None` = türün kendi kimliği.
    pub custom: Option<f32>,
    /// WGSL eklentisi kaynağı (varsa bu geçiş eklenti hattıyla çizilir).
    pub plugin: Option<Arc<str>>,
}

/// Shader'daki özel geçiş kimlikleri.
pub mod pass_id {
    /// Ön-çarpımı geri al.
    pub const UNPREMULTIPLY: f32 = 12.0;
    /// Transfer + gamut dönüşümü (kaynak renk uzayı → çalışma uzayı).
    pub const TRANSFER: f32 = 13.0;
    /// Çıktı dönüşümü (SDR / PQ / HLG).
    pub const OUTPUT: f32 = 15.0;
}

/// Bir kaynak renk uzayını çalışma uzayına (ekran kodlu Rec.709) çeviren efekt geçişi.
pub fn input_transform_pass(cs: regina_core::ColorSpace) -> Option<EffectPass> {
    use regina_core::color::{Gamut, gamut_matrix};
    if !cs.needs_transform() {
        return None;
    }
    let m = gamut_matrix(cs.gamut(), Gamut::Rec709);
    let mut p = [0f32; 24];
    p[0] = cs.transfer() as u8 as f32;
    p[1] = 0.0; // çıkış: ekran kodlu (sRGB)
    p[2] = 1.0; // ölçek
    p[3] = 1.0; // vurgu yumuşatma (SDR'ye sığdır)
    for (i, row) in m.iter().enumerate() {
        p[4 + i * 4] = row[0];
        p[5 + i * 4] = row[1];
        p[6 + i * 4] = row[2];
    }
    Some(EffectPass {
        kind: EffectKind::ColorAdjust,
        params: p,
        lut: None,
        custom: Some(pass_id::TRANSFER),
        plugin: None,
    })
}

/// Kompozisyon renk ayarları.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColorPipeline {
    /// Doğrusal ışıkta kompozisyon.
    pub linear: bool,
    /// Çıktı dönüşümü.
    pub output: OutputTransform,
}

#[derive(Clone)]
pub struct Layer {
    pub content: LayerContent,
    /// Katmanın kendi piksel boyutu (döndürme uygulanmış görüntü boyutu).
    pub size: Vec2,
    /// Katman pikseli → çıktı pikseli.
    pub transform: Affine2,
    pub opacity: f32,
    pub blend: BlendMode,
    pub crop: CropRect,
    pub corner_radius: f32,
    pub feather: f32,
    /// Kırpılmış alanı elips biçiminde göster.
    pub ellipse: bool,
    /// Kenarlık: renk ve kalınlık (katman px).
    pub border: Option<(Color, f32)>,
    /// Gölge (içerik alfasını izler, katmanın altına çizilir).
    pub shadow: Option<LayerShadow>,
    /// Dış ışıma.
    pub glow: Option<LayerGlow>,
    /// Perspektif (köşe sabitleme): katman px → çıktı px homografisi. Varsa `transform` yerine
    /// kullanılır.
    pub homography: Option<glam::Mat3>,
    pub flip_h: bool,
    pub flip_v: bool,
    /// Kaynak dokunun saat yönünde döndürmesi (0/90/180/270).
    pub rotation: i32,
    pub effects: Vec<EffectPass>,
    /// İsteğe bağlı maske (katman alanında).
    pub mask: Option<LayerMask>,
}

impl Layer {
    pub fn new(content: LayerContent, size: Vec2, transform: Affine2) -> Self {
        Layer {
            content,
            size,
            transform,
            opacity: 1.0,
            blend: BlendMode::Normal,
            crop: CropRect::default(),
            corner_radius: 0.0,
            feather: 0.0,
            ellipse: false,
            border: None,
            shadow: None,
            glow: None,
            homography: None,
            flip_h: false,
            flip_v: false,
            rotation: 0,
            effects: Vec::new(),
            mask: None,
        }
    }
}

/// Katman gölgesi.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerShadow {
    /// Düz renk; alfa = gölge opaklığı.
    pub color: Color,
    /// Kayma (çıktı px).
    pub offset: Vec2,
    /// Yumuşaklık yarıçapı (katman px).
    pub blur: f32,
}

/// Dış ışıma.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerGlow {
    /// Düz renk; alfa = güç.
    pub color: Color,
    /// Yarıçap (katman px).
    pub radius: f32,
}

#[derive(Clone)]
pub enum Item {
    Layer(Layer),
    /// İki alt kompozisyon arasında geçiş.
    Transition {
        a: Vec<Item>,
        b: Vec<Item>,
        kind: TransitionKind,
        progress: f32,
    },
    /// Altındaki görüntüyü belirtilen alanda bulanıklaştırır.
    BlurRegion {
        transform: Affine2,
        size: Vec2,
        radius: f32,
        corner_radius: f32,
    },
    /// Alan dışını karartır.
    Spotlight {
        transform: Affine2,
        size: Vec2,
        dim: f32,
        corner_radius: f32,
        feather: f32,
    },
    /// Saydam bir alt kompozisyon (ör. grup opaklığı); `opacity` ile birleştirilir.
    Group {
        items: Vec<Item>,
        opacity: f32,
    },
    /// Ayarlama katmanı: `layer.effects` altındaki tuvale uygulanır; sonuç katmanın şekli,
    /// maskesi ve opaklığıyla karıştırılır (`layer.content` kullanılmaz).
    Adjustment(Layer),
}

/// Bir karenin tam tarifi.
#[derive(Clone)]
pub struct FrameDesc {
    pub width: u32,
    pub height: u32,
    pub background: Color,
    pub items: Vec<Item>,
    /// Gren gibi zamanla değişen efektler için tohum.
    pub seed: f32,
    pub color: ColorPipeline,
}

impl FrameDesc {
    pub fn empty(width: u32, height: u32, background: Color) -> Self {
        FrameDesc {
            width,
            height,
            background,
            items: Vec::new(),
            seed: 0.0,
            color: ColorPipeline::default(),
        }
    }
}

/// Efekt parametrelerini shader dizisine paketler.
pub fn pack_effect_params(kind: EffectKind, get: impl Fn(&str) -> f32) -> [f32; 24] {
    let mut out = [0f32; 24];
    for (i, p) in kind.params().iter().enumerate().take(24) {
        out[i] = get(p.key);
    }
    out
}

/// İçerik özeti için basit FNV-1a karma.
pub fn hash_bytes(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}
