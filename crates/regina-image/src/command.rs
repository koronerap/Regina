//! Görsel belgesi komutları (K12): her düzenleme serileşebilir bir komuttur. Arayüz, betikler ve
//! ajanlar aynı komutları kullanır; `apply_all` ya hep ya hiç uygular.
//!
//! Katman göstergesi (`layer`): katman kimliği (UUID), katman adı ya da `"active"`. Boş bırakılırsa
//! etkin katman. Koordinatlar tuval pikselidir, renkler `[r, g, b, a]` (0..255).

use crate::render::{RenderCache, layer_pixels};
use crate::{Fill, ImageDoc, Layer, LayerId, LayerKind, MAX_SIDE, Slice, TextLayer, VectorLayer};
use regina_core::{Color, TextData};
use regina_raster::adjust::Adjustment;
use regina_raster::brush::{BrushSettings, Stroke};
use regina_raster::composite::{LayerRef, Node, composite_all};
use regina_raster::fill::GradientKind;
use regina_raster::filter::Filter;
use regina_raster::liquify::LiquifyStroke;
use regina_raster::retouch::{RetouchMode, RetouchStroke, content_aware_fill, spot_heal};
use regina_raster::select::{self, SelOp};
use regina_raster::transform::{self, Affine};
use regina_raster::{BlendMode, IRect, Image, Mask, Rgba};
use regina_vector::command::{Ctx as VectorCtx, VectorCommand, apply_affine as vector_affine};
use regina_vector::kurbo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Piksel katmanını bozan dönüşüm (perspektif ya da ızgara çarpıtma).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Warp {
    /// Kaynak dikdörtgen `src` (`[x, y, w, h]`, varsayılan: katman içeriğinin sınırları) köşeleri
    /// `corners` (sol-üst, sağ-üst, sağ-alt, sol-alt) olan dörtgene eşlenir.
    Perspective {
        #[serde(default)]
        src: Option<[i32; 4]>,
        corners: [(f32, f32); 4],
    },
    /// Kaynak dikdörtgen `cols × rows` hücreye bölünür; `points` düğümlerin (satır satır,
    /// `(cols+1)·(rows+1)` adet) hedef konumlarıdır. Yüzey düğümlerden yumuşakça geçer.
    Mesh {
        #[serde(default)]
        src: Option<[i32; 4]>,
        cols: usize,
        rows: usize,
        points: Vec<(f32, f32)>,
    },
}

/// Tuval büyütmede eski içeriğin yeri.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    fn factors(self) -> (f32, f32) {
        match self {
            Anchor::TopLeft => (0.0, 0.0),
            Anchor::Top => (0.5, 0.0),
            Anchor::TopRight => (1.0, 0.0),
            Anchor::Left => (0.0, 0.5),
            Anchor::Center => (0.5, 0.5),
            Anchor::Right => (1.0, 0.5),
            Anchor::BottomLeft => (0.0, 1.0),
            Anchor::Bottom => (0.5, 1.0),
            Anchor::BottomRight => (1.0, 1.0),
        }
    }
}

/// Katman sırası değişikliği.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
    Top,
    Bottom,
}

/// Katman özellik yaması (verilmeyen alanlar değişmez).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayerPatch {
    pub name: Option<String>,
    pub visible: Option<bool>,
    pub locked: Option<bool>,
    pub opacity: Option<f32>,
    pub blend: Option<BlendMode>,
    pub clip: Option<bool>,
    pub mask_enabled: Option<bool>,
    /// Metin katmanı konumu.
    pub x: Option<f32>,
    pub y: Option<f32>,
    /// Metin katmanı: `TextData` alanları için JSON birleştirme yaması (`text`, `font_size`, `color`…).
    pub text: Option<Value>,
    /// Dolgu katmanı: yeni dolgu.
    pub fill: Option<Fill>,
    /// Ayar katmanı: yeni ayar.
    pub adjustment: Option<Adjustment>,
}

fn default_tolerance() -> u8 {
    32
}

fn yes() -> bool {
    true
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ImageCommand {
    // ---- Katmanlar ----
    /// Boş (ya da `fill` rengiyle dolu) piksel katmanı, etkin katmanın üstüne.
    NewLayer {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        fill: Option<Rgba>,
    },
    NewGroup {
        #[serde(default)]
        name: Option<String>,
    },
    AddText {
        text: String,
        x: f32,
        y: f32,
        #[serde(default)]
        font_size: Option<f32>,
        #[serde(default)]
        color: Option<Rgba>,
        #[serde(default)]
        font_family: Option<String>,
        #[serde(default)]
        bold: Option<bool>,
        #[serde(default)]
        name: Option<String>,
    },
    AddFill {
        fill: Fill,
        #[serde(default)]
        name: Option<String>,
    },
    /// Katman stilini bütünüyle değiştirir (verilmeyen efekt kapanır).
    SetLayerStyle {
        #[serde(default)]
        layer: Option<String>,
        #[serde(default)]
        style: crate::LayerStyle,
    },
    /// Yıkıcı olmayan ayar katmanı, etkin katmanın üstüne. `clip` ile yalnız alttaki katmanı etkiler.
    AddAdjustmentLayer {
        adjustment: Adjustment,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        clip: bool,
    },
    DeleteLayer {
        #[serde(default)]
        layer: Option<String>,
    },
    DuplicateLayer {
        #[serde(default)]
        layer: Option<String>,
    },
    MoveLayer {
        #[serde(default)]
        layer: Option<String>,
        direction: Direction,
    },
    /// Katmanı `parent` grubunun (boşsa kök) `index` konumuna taşır (0 = en alt).
    ReorderLayer {
        layer: String,
        #[serde(default)]
        parent: Option<String>,
        index: usize,
    },
    GroupLayers {
        layers: Vec<String>,
        #[serde(default)]
        name: Option<String>,
    },
    Ungroup {
        #[serde(default)]
        layer: Option<String>,
    },
    SetLayer {
        #[serde(default)]
        layer: Option<String>,
        patch: LayerPatch,
    },
    SelectLayer {
        layer: String,
    },
    MergeDown {
        #[serde(default)]
        layer: Option<String>,
    },
    Flatten,
    RasterizeLayer {
        #[serde(default)]
        layer: Option<String>,
    },
    /// Katman maskesi ekler: seçimden ya da tamamen görünür / gizli.
    AddMask {
        #[serde(default)]
        layer: Option<String>,
        #[serde(default)]
        from_selection: bool,
        #[serde(default)]
        hide: bool,
    },
    DeleteMask {
        #[serde(default)]
        layer: Option<String>,
        /// Maskeyi piksellere uygula.
        #[serde(default)]
        apply: bool,
    },
    OffsetLayer {
        #[serde(default)]
        layer: Option<String>,
        dx: i32,
        dy: i32,
    },

    // ---- Seçim ----
    SelectRect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        #[serde(default)]
        mode: SelOp,
    },
    SelectEllipse {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        #[serde(default)]
        mode: SelOp,
    },
    SelectPolygon {
        points: Vec<(f32, f32)>,
        #[serde(default)]
        mode: SelOp,
    },
    SelectAll,
    SelectNone,
    SelectInvert,
    /// Sihirli değnek: (x, y) rengine benzer pikseller.
    SelectColor {
        x: i32,
        y: i32,
        #[serde(default = "default_tolerance")]
        tolerance: u8,
        #[serde(default = "yes")]
        contiguous: bool,
        /// Bütün görünür katmanlardan örnekle.
        #[serde(default)]
        sample_merged: bool,
        #[serde(default)]
        mode: SelOp,
    },
    /// Hızlı seçim: fırça noktalarının altındaki renklerden kenarlara dek büyüyen bölge.
    QuickSelect {
        points: Vec<(f32, f32)>,
        #[serde(default = "quick_size")]
        size: f32,
        #[serde(default)]
        sample_merged: bool,
        #[serde(default)]
        mode: SelOp,
    },
    /// Kenarı iyileştir: seçimi görüntünün kenarlarına göre yumuşatır / sertleştirir / kaydırır.
    RefineSelection {
        /// Kenar arama yarıçapı (piksel).
        #[serde(default = "refine_radius")]
        radius: f32,
        /// 0..1 pürüzsüzlük.
        #[serde(default)]
        smooth: f32,
        /// Kenar yumuşatma (piksel).
        #[serde(default)]
        feather: f32,
        /// 0..1 kenarı sertleştirir.
        #[serde(default)]
        contrast: f32,
        /// -1..1: kenarı içe (−) / dışa (+) 10 piksele dek kaydırır.
        #[serde(default)]
        shift: f32,
    },
    /// Katmanın saydamlığından seçim.
    SelectLayerAlpha {
        #[serde(default)]
        layer: Option<String>,
        #[serde(default)]
        mode: SelOp,
    },
    Feather {
        radius: f32,
    },
    /// Seçimi büyütür (eksi değer daraltır).
    GrowSelection {
        radius: i32,
    },

    // ---- Boyama ----
    /// Seçimi (yoksa katmanın tamamını) renkle doldurur.
    Fill {
        color: Rgba,
        #[serde(default)]
        opacity: Option<f32>,
        #[serde(default)]
        layer: Option<String>,
    },
    /// Boya kovası.
    BucketFill {
        x: i32,
        y: i32,
        color: Rgba,
        #[serde(default = "default_tolerance")]
        tolerance: u8,
        #[serde(default = "yes")]
        contiguous: bool,
        #[serde(default)]
        sample_merged: bool,
        #[serde(default)]
        layer: Option<String>,
    },
    /// Seçimdeki pikselleri siler (saydam yapar).
    Clear {
        #[serde(default)]
        layer: Option<String>,
    },
    Gradient {
        #[serde(default)]
        kind: GradientKind,
        from: (f32, f32),
        to: (f32, f32),
        start: Rgba,
        end: Rgba,
        #[serde(default)]
        opacity: Option<f32>,
        #[serde(default)]
        layer: Option<String>,
    },
    /// Fırça vuruşu: `points` = `[x, y]` ya da `[x, y, basınç]`.
    StrokePath {
        points: Vec<Vec<f32>>,
        #[serde(default)]
        brush: BrushSettings,
        #[serde(default)]
        layer: Option<String>,
    },
    Adjust {
        adjustment: Adjustment,
        #[serde(default)]
        layer: Option<String>,
    },
    Filter {
        filter: Filter,
        #[serde(default)]
        layer: Option<String>,
    },
    /// `.cube` 3D LUT'u seçime (ya da katmanın tamamına) uygular; `intensity` 0..1 karışım.
    ApplyLut {
        path: String,
        #[serde(default = "one")]
        intensity: f32,
        #[serde(default)]
        layer: Option<String>,
    },
    /// Rötuş fırçası vuruşu: klon damgası, iyileştirme fırçası, yak / soldur, bulanıklaştır /
    /// keskinleştir. `points` = `[x, y]` ya da `[x, y, basınç]`; `sample_merged`: klon kaynağı
    /// bütün katmanların birleşimi.
    Retouch {
        mode: RetouchMode,
        points: Vec<Vec<f32>>,
        #[serde(default)]
        brush: BrushSettings,
        #[serde(default)]
        sample_merged: bool,
        #[serde(default)]
        layer: Option<String>,
    },
    /// Leke giderme: vuruşun örttüğü bölgeyi çevresinden sentezler.
    SpotHeal {
        points: Vec<Vec<f32>>,
        #[serde(default = "spot_size")]
        size: f32,
        #[serde(default)]
        layer: Option<String>,
    },
    /// İçerik duyarlı dolgu: seçili bölgeyi çevresindeki dokudan sentezler (PatchMatch).
    /// `margin`: örnek alınacak çevre genişliği (varsayılan: seçimin büyük kenarı).
    ContentAwareFill {
        #[serde(default)]
        margin: Option<u32>,
        #[serde(default)]
        layer: Option<String>,
    },

    // ---- Görsel ----
    ResizeImage {
        width: u32,
        height: u32,
    },
    ResizeCanvas {
        width: u32,
        height: u32,
        #[serde(default)]
        anchor: Anchor,
    },
    Crop {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    },
    CropToSelection,
    /// Görseli saat yönünde 90°'nin katları kadar döndürür.
    Rotate {
        quarters: u32,
    },
    /// `layer` verilirse yalnız o katman, yoksa bütün görsel.
    Flip {
        horizontal: bool,
        #[serde(default)]
        layer: Option<String>,
    },
    /// Afin dönüşüm `[a, b, c, d, e, f]`: x' = a·x + c·y + e, y' = b·x + d·y + f.
    TransformLayer {
        #[serde(default)]
        layer: Option<String>,
        matrix: Affine,
    },
    /// Perspektif ya da ızgara çarpıtma (piksel katmanı; maske de aynı biçimde bozulur).
    WarpLayer {
        #[serde(default)]
        layer: Option<String>,
        warp: Warp,
    },
    /// Sıvılaştır: fırça vuruşlarıyla pikselleri it / döndür / sıkıştır / şişir / geri yükle.
    Liquify {
        #[serde(default)]
        layer: Option<String>,
        strokes: Vec<LiquifyStroke>,
    },
    /// Dosyadaki görseli yeni katman olarak yerleştirir (varsayılan: ortalanmış).
    PlaceImage {
        path: String,
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(default)]
        name: Option<String>,
    },
    Rename {
        name: String,
    },
    SetDpi {
        dpi: f32,
    },

    // ---- Vektör ----
    /// Boş vektör katmanı, etkin katmanın üstüne.
    AddVectorLayer {
        #[serde(default)]
        name: Option<String>,
    },
    /// Vektör katmanındaki şekiller üzerinde komutlar (hepsi ya da hiçbiri). `layer` boşsa etkin
    /// katman; etkin katman vektör değilse ve `commands` şekil ekliyorsa yeni vektör katmanı açılır.
    Vector {
        #[serde(default)]
        layer: Option<String>,
        commands: Vec<VectorCommand>,
    },
    /// SVG dosyasını yeni vektör katmanı olarak içe aktarır.
    ImportSvg {
        path: String,
        #[serde(default)]
        name: Option<String>,
    },

    // ---- Kılavuzlar ----
    /// Cetvel kılavuzu ekler: `vertical` ise `pos` x, değilse y (belge pikseli).
    AddGuide {
        vertical: bool,
        pos: f32,
    },
    /// Kılavuzu yeni konuma taşır (sıra `guides` listesindeki).
    MoveGuide {
        index: usize,
        pos: f32,
    },
    DeleteGuide {
        index: usize,
    },
    ClearGuides,

    // ---- Dilimler ----
    /// Dışa aktarma dilimi ekler. `layer` verilirse dikdörtgen katmanın içerik sınırlarıdır.
    AddSlice {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        x: i32,
        #[serde(default)]
        y: i32,
        #[serde(default)]
        w: i32,
        #[serde(default)]
        h: i32,
        #[serde(default)]
        layer: Option<String>,
        #[serde(default)]
        scales: Option<Vec<f32>>,
        #[serde(default)]
        format: Option<String>,
    },
    SetSlice {
        slice: String,
        patch: SlicePatch,
    },
    DeleteSlice {
        slice: String,
    },
}

/// Dilim değişikliği: yalnız verilen alanlar değişir.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlicePatch {
    pub name: Option<String>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub w: Option<i32>,
    pub h: Option<i32>,
    pub scales: Option<Vec<f32>>,
    pub format: Option<String>,
}

impl ImageCommand {
    /// Geçmiş etiketi (Türkçe; arayüz `tr_str` ile çevirir).
    pub fn label(&self) -> &'static str {
        use ImageCommand as C;
        match self {
            C::NewLayer { .. } => "Yeni katman",
            C::NewGroup { .. } => "Yeni grup",
            C::AddText { .. } => "Metin ekle",
            C::AddFill { .. } => "Dolgu katmanı",
            C::AddAdjustmentLayer { .. } => "Ayar katmanı",
            C::SetLayerStyle { .. } => "Katman stili",
            C::DeleteLayer { .. } => "Katmanı sil",
            C::DuplicateLayer { .. } => "Katmanı çoğalt",
            C::MoveLayer { .. } | C::ReorderLayer { .. } => "Katman sırası",
            C::GroupLayers { .. } => "Katmanları grupla",
            C::Ungroup { .. } => "Grubu çöz",
            C::SetLayer { .. } => "Katman özellikleri",
            C::SelectLayer { .. } => "Katman seç",
            C::MergeDown { .. } => "Aşağı birleştir",
            C::Flatten => "Düzleştir",
            C::RasterizeLayer { .. } => "Rasterleştir",
            C::AddMask { .. } => "Katman maskesi ekle",
            C::DeleteMask { .. } => "Katman maskesini sil",
            C::OffsetLayer { .. } => "Taşı",
            C::SelectRect { .. } | C::SelectEllipse { .. } | C::SelectPolygon { .. } => "Seçim",
            C::SelectAll => "Tümünü seç",
            C::SelectNone => "Seçimi kaldır",
            C::SelectInvert => "Seçimi ters çevir",
            C::SelectColor { .. } => "Sihirli değnek",
            C::QuickSelect { .. } => "Hızlı seçim",
            C::RefineSelection { .. } => "Kenarı iyileştir",
            C::SelectLayerAlpha { .. } => "Katman saydamlığından seç",
            C::Feather { .. } => "Seçimi yumuşat",
            C::GrowSelection { .. } => "Seçimi büyüt / daralt",
            C::Fill { .. } => "Doldur",
            C::BucketFill { .. } => "Boya kovası",
            C::Clear { .. } => "Sil",
            C::Gradient { .. } => "Degrade",
            C::StrokePath { .. } => "Fırça",
            C::Adjust { .. } => "Ayar",
            C::Filter { .. } => "Filtre",
            C::ApplyLut { .. } => "LUT uygula",
            C::Retouch { mode, .. } => mode.label(),
            C::SpotHeal { .. } => "Leke giderme",
            C::ContentAwareFill { .. } => "İçerik duyarlı dolgu",
            C::ResizeImage { .. } => "Görsel boyutu",
            C::ResizeCanvas { .. } => "Tuval boyutu",
            C::Crop { .. } | C::CropToSelection => "Kırp",
            C::Rotate { .. } => "Döndür",
            C::Flip { .. } => "Çevir",
            C::TransformLayer { .. } => "Serbest dönüştür",
            C::WarpLayer { warp: Warp::Perspective { .. }, .. } => "Perspektif",
            C::WarpLayer { warp: Warp::Mesh { .. }, .. } => "Çarpıt",
            C::Liquify { .. } => "Sıvılaştır",
            C::PlaceImage { .. } => "Görsel yerleştir",
            C::Rename { .. } => "Yeniden adlandır",
            C::SetDpi { .. } => "Çözünürlük",
            C::AddVectorLayer { .. } => "Vektör katmanı",
            C::Vector { commands, .. } => match commands.as_slice() {
                [one] => one.label(),
                _ => "Vektör düzenle",
            },
            C::ImportSvg { .. } => "SVG içe aktar",
            C::AddGuide { .. } => "Kılavuz ekle",
            C::MoveGuide { .. } => "Kılavuzu taşı",
            C::DeleteGuide { .. } => "Kılavuzu sil",
            C::ClearGuides => "Kılavuzları temizle",
            C::AddSlice { .. } => "Dilim ekle",
            C::SetSlice { .. } => "Dilimi düzenle",
            C::DeleteSlice { .. } => "Dilimi sil",
        }
    }
}

/// Bütün komut etiketleri (çeviri testi için).
pub const LABELS: &[&str] = &[
    "Yeni katman",
    "Yeni grup",
    "Metin ekle",
    "Dolgu katmanı",
    "Ayar katmanı",
    "Katman stili",
    "Katmanı sil",
    "Katmanı çoğalt",
    "Katman sırası",
    "Katmanları grupla",
    "Grubu çöz",
    "Katman özellikleri",
    "Katman seç",
    "Aşağı birleştir",
    "Düzleştir",
    "Rasterleştir",
    "Katman maskesi ekle",
    "Katman maskesini sil",
    "Taşı",
    "Seçim",
    "Tümünü seç",
    "Seçimi kaldır",
    "Seçimi ters çevir",
    "Sihirli değnek",
    "Hızlı seçim",
    "Kenarı iyileştir",
    "Katman saydamlığından seç",
    "Seçimi yumuşat",
    "Seçimi büyüt / daralt",
    "Doldur",
    "Boya kovası",
    "Sil",
    "Degrade",
    "Fırça",
    "Ayar",
    "Filtre",
    "LUT uygula",
    "Klon damgası",
    "İyileştirme fırçası",
    "Soldur",
    "Yak",
    "Bulanıklaştır",
    "Keskinleştir",
    "Leke giderme",
    "İçerik duyarlı dolgu",
    "Görsel boyutu",
    "Tuval boyutu",
    "Kırp",
    "Döndür",
    "Çevir",
    "Serbest dönüştür",
    "Perspektif",
    "Çarpıt",
    "Sıvılaştır",
    "Görsel yerleştir",
    "Yeniden adlandır",
    "Çözünürlük",
    "Vektör katmanı",
    "Vektör düzenle",
    "SVG içe aktar",
    "Kılavuz ekle",
    "Kılavuzu taşı",
    "Kılavuzu sil",
    "Kılavuzları temizle",
    "Dilim ekle",
    "Dilimi düzenle",
    "Dilimi sil",
];

/// Bir komut listesinin geçmiş etiketi.
pub fn label_for(cmds: &[ImageCommand]) -> String {
    match cmds {
        [] => "Düzenle".into(),
        [one] => one.label().into(),
        [first, ..] => {
            if cmds.iter().all(|c| c.label() == first.label()) {
                first.label().into()
            } else {
                "Düzenle".into()
            }
        }
    }
}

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

impl std::error::Error for CommandError {}

/// Komutları sırayla uygular; biri başarısız olursa belge değişmez.
pub fn apply_all(doc: &mut ImageDoc, cmds: &[ImageCommand]) -> Result<Vec<Value>, CommandError> {
    let mut work = doc.clone();
    let mut out = Vec::with_capacity(cmds.len());
    for (index, c) in cmds.iter().enumerate() {
        match apply(&mut work, c) {
            Ok(v) => out.push(v),
            Err(message) => return Err(CommandError { index, message }),
        }
    }
    *doc = work;
    Ok(out)
}

/// Katman göstergesini çözer (`None` / `"active"` = etkin katman).
/// 3D LUT'tan üç doğrusal örnekleme (girdi ve çıktı 0..1).
fn sample_lut(lut: &regina_render::lut::Lut3d, c: [f32; 3]) -> [f32; 3] {
    let n = lut.size as usize;
    let m = (n - 1) as f32;
    let pos = c.map(|v| v.clamp(0.0, 1.0) * m);
    let i0 = pos.map(|p| (p.floor() as usize).min(n - 1));
    let i1 = i0.map(|i| (i + 1).min(n - 1));
    let f = [pos[0] - i0[0] as f32, pos[1] - i0[1] as f32, pos[2] - i0[2] as f32];
    let at = |r: usize, g: usize, b: usize, ch: usize| {
        lut.data.get(((b * n + g) * n + r) * 4 + ch).copied().unwrap_or(0) as f32 / 255.0
    };
    let mut out = [0.0; 3];
    for (ch, o) in out.iter_mut().enumerate() {
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let c00 = lerp(at(i0[0], i0[1], i0[2], ch), at(i1[0], i0[1], i0[2], ch), f[0]);
        let c10 = lerp(at(i0[0], i1[1], i0[2], ch), at(i1[0], i1[1], i0[2], ch), f[0]);
        let c01 = lerp(at(i0[0], i0[1], i1[2], ch), at(i1[0], i0[1], i1[2], ch), f[0]);
        let c11 = lerp(at(i0[0], i1[1], i1[2], ch), at(i1[0], i1[1], i1[2], ch), f[0]);
        *o = lerp(lerp(c00, c10, f[1]), lerp(c01, c11, f[1]), f[2]);
    }
    out
}

pub fn resolve_layer(doc: &ImageDoc, spec: Option<&str>) -> Result<LayerId, String> {
    let spec = spec.map(str::trim).filter(|s| !s.is_empty() && *s != "active");
    match spec {
        None => doc
            .active
            .filter(|id| doc.layer(*id).is_some())
            .ok_or_else(|| "etkin katman yok".into()),
        Some(s) => {
            if let Ok(u) = uuid::Uuid::parse_str(s) {
                if doc.layer(LayerId(u)).is_some() {
                    return Ok(LayerId(u));
                }
            }
            let flat = doc.flat();
            let lower = s.to_lowercase();
            flat.iter()
                .find(|(_, l)| l.name == s)
                .or_else(|| flat.iter().find(|(_, l)| l.name.to_lowercase() == lower))
                .map(|(_, l)| l.id)
                .ok_or_else(|| format!("katman bulunamadı: {s}"))
        }
    }
}

fn editable(doc: &ImageDoc, id: LayerId) -> Result<(), String> {
    let l = doc.layer(id).ok_or("katman yok")?;
    if l.locked {
        return Err(format!("katman kilitli: {}", l.name));
    }
    Ok(())
}

/// Piksel katmanını düzenlemek için hazırlar: kilit ve tür denetimi.
fn pixel_layer(doc: &ImageDoc, spec: Option<&str>) -> Result<LayerId, String> {
    let id = resolve_layer(doc, spec)?;
    editable(doc, id)?;
    let l = doc.layer(id).ok_or("katman yok")?;
    match l.kind {
        LayerKind::Pixel(_) => Ok(id),
        _ => Err(format!(
            "\"{}\" bir {} katmanı; önce rasterize_layer ile piksele çevirin",
            l.name,
            l.kind.label().to_lowercase()
        )),
    }
}

/// Piksel ya da vektör katmanı (dönüştürme ve çevirme ikisinde de çalışır).
fn vector_or_pixel_layer(doc: &ImageDoc, spec: Option<&str>) -> Result<LayerId, String> {
    let id = resolve_layer(doc, spec)?;
    if doc.layer(id).is_some_and(|l| matches!(l.kind, LayerKind::Vector(_))) {
        editable(doc, id)?;
        return Ok(id);
    }
    pixel_layer(doc, spec)
}

fn quick_size() -> f32 {
    20.0
}

fn refine_radius() -> f32 {
    6.0
}

fn spot_size() -> f32 {
    20.0
}

/// `[x, y]` / `[x, y, basınç]` listesini `(x, y, basınç)` dizisine çevirir.
fn parse_points(points: &[Vec<f32>]) -> Result<Vec<(f32, f32, f32)>, String> {
    if points.is_empty() {
        return Err("nokta listesi boş".into());
    }
    points
        .iter()
        .map(|p| match p.as_slice() {
            [x, y] => Ok((*x, *y, 1.0)),
            [x, y, pr, ..] => Ok((*x, *y, *pr)),
            _ => Err("her nokta [x, y] ya da [x, y, basınç] olmalı".to_string()),
        })
        .collect()
}

fn pixels_of(doc: &mut ImageDoc, id: LayerId) -> &mut Image {
    match doc.layer_mut(id).map(|l| &mut l.kind) {
        Some(LayerKind::Pixel(i)) => i,
        _ => unreachable!("pixel_layer denetledi"),
    }
}

fn set_selection(doc: &mut ImageDoc, shape: Mask, mode: SelOp) {
    let m = select::combine(doc.selection.as_ref(), &shape, mode);
    doc.selection = if m.is_empty() { None } else { Some(m) };
}

/// Katmanın saydamlık kanalı.
pub fn alpha_mask(img: &Image) -> Mask {
    let mut m = Mask::new(img.width(), img.height());
    for (tx, ty) in img.tile_keys() {
        let r = img.tile_rect(tx, ty);
        let px = img.read_rect(&r);
        let a: Vec<u8> = px.chunks_exact(4).map(|p| p[3]).collect();
        if a.iter().any(|v| *v != 0) {
            m.write_rect(&r, &a);
        }
    }
    m
}

/// Tek kanallı maskeyi yeniden boyutlar.
fn resize_mask(m: &Mask, nw: u32, nh: u32) -> Mask {
    let r = m.bounds();
    let rgba: Vec<u8> = m.read_rect(&r).iter().flat_map(|v| [*v, *v, *v, 255]).collect();
    let big = Image::from_raw(m.width(), m.height(), &rgba);
    let small = transform::resize(&big, nw, nh);
    let data: Vec<u8> = small.to_raw().chunks_exact(4).map(|p| p[0]).collect();
    let mut out = Mask::from_raw(nw, nh, &data);
    out.prune();
    out
}

fn new_ids(layer: &mut Layer) {
    layer.id = LayerId::new();
    if let LayerKind::Group(c) = &mut layer.kind {
        for l in c {
            new_ids(l);
        }
    }
}

fn is_descendant(doc: &ImageDoc, ancestor: LayerId, id: LayerId) -> bool {
    let mut cur = doc.parent_of(id).flatten();
    while let Some(p) = cur {
        if p == ancestor {
            return true;
        }
        cur = doc.parent_of(p).flatten();
    }
    false
}

fn text_data(
    text: &str,
    font_size: Option<f32>,
    color: Option<Rgba>,
    family: Option<&str>,
    bold: Option<bool>,
) -> TextData {
    let mut d = TextData { text: text.to_string(), ..TextData::default() };
    if let Some(s) = font_size {
        d.font_size = s.clamp(1.0, 2000.0);
    }
    if let Some(c) = color {
        d.color = Color::from_rgba8(c[0], c[1], c[2], c[3]);
    }
    if let Some(f) = family {
        d.font_family = f.to_string();
    }
    if let Some(b) = bold {
        d.bold = b;
    }
    d
}

/// Nokta eşlemesinden afin matris (üç noktadan; eşleme afin olmalı).
fn affine_from_points(pt: &dyn Fn((f32, f32)) -> (f32, f32)) -> kurbo::Affine {
    let o = pt((0.0, 0.0));
    let ex = pt((1.0, 0.0));
    let ey = pt((0.0, 1.0));
    kurbo::Affine::new([
        (ex.0 - o.0) as f64,
        (ex.1 - o.1) as f64,
        (ey.0 - o.0) as f64,
        (ey.1 - o.1) as f64,
        o.0 as f64,
        o.1 as f64,
    ])
}

/// Vektör katmanının bütün şekillerine afin dönüşüm.
fn transform_vector(v: &mut VectorLayer, m: kurbo::Affine) {
    for s in &mut v.shapes {
        vector_affine(s, m);
    }
}

/// Bütün katmanlarda geometrik dönüşüm: piksel ve maskeler `img`, `mask` ile; metin ve degrade
/// noktaları `pt` ile. `rasterize_text`: metin katmanları önce piksele çevrilir (döndürme / çevirme).
fn transform_all(
    doc: &mut ImageDoc,
    nw: u32,
    nh: u32,
    img: &dyn Fn(&Image) -> Image,
    mask: &dyn Fn(&Mask) -> Mask,
    pt: &dyn Fn((f32, f32)) -> (f32, f32),
    rasterize_text: bool,
    text_scale: f32,
) {
    let (w, h) = (doc.width, doc.height);
    doc.for_each_layer_mut(&mut |l| {
        if rasterize_text {
            if let LayerKind::Text(_) = l.kind {
                if let Some(p) = layer_pixels(l, w, h) {
                    l.kind = LayerKind::Pixel(p);
                }
            }
        }
        match &mut l.kind {
            LayerKind::Pixel(p) => *p = img(p),
            LayerKind::Text(t) => {
                let (x, y) = pt((t.x, t.y));
                t.x = x;
                t.y = y;
                if (text_scale - 1.0).abs() > 1e-4 {
                    t.data.font_size = (t.data.font_size * text_scale).max(1.0);
                    if let Some(ww) = &mut t.data.wrap_width {
                        *ww *= text_scale;
                    }
                }
            }
            LayerKind::Fill(Fill::Gradient { from, to, .. }) => {
                *from = pt(*from);
                *to = pt(*to);
            }
            LayerKind::Fill(Fill::Solid { .. })
            | LayerKind::Group(_)
            | LayerKind::Adjustment(_) => {}
            LayerKind::Vector(v) => {
                let m = affine_from_points(pt);
                for s in &mut v.shapes {
                    vector_affine(s, m);
                    if (text_scale - 1.0).abs() > 1e-4 {
                        for st in &mut s.strokes {
                            st.width *= text_scale as f64;
                        }
                    }
                }
            }
        }
        if let Some(m) = &mut l.mask {
            *m = mask(m);
        }
    });
    if let Some(s) = &doc.selection {
        let m = mask(s);
        doc.selection = if m.is_empty() { None } else { Some(m) };
    }
    for s in &mut doc.slices {
        let (x0, y0, x1, y1) = (s.x as f32, s.y as f32, (s.x + s.w) as f32, (s.y + s.h) as f32);
        let pts = [pt((x0, y0)), pt((x1, y0)), pt((x0, y1)), pt((x1, y1))];
        let minx = pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min).round() as i32;
        let miny = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min).round() as i32;
        let maxx = pts.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max).round() as i32;
        let maxy = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max).round() as i32;
        (s.x, s.y, s.w, s.h) = (minx, miny, (maxx - minx).max(1), (maxy - miny).max(1));
    }
    // Kılavuzlar: doğru üzerindeki iki nokta eşlenir; 90° döndürmede eksen değişir
    for g in &mut doc.guides {
        let (a, b) = if g.vertical {
            (pt((g.pos, 0.0)), pt((g.pos, h as f32)))
        } else {
            (pt((0.0, g.pos)), pt((w as f32, g.pos)))
        };
        if (a.0 - b.0).abs() < 0.01 {
            *g = crate::Guide { vertical: true, pos: a.0 };
        } else {
            *g = crate::Guide { vertical: false, pos: a.1 };
        }
    }
    doc.width = nw;
    doc.height = nh;
}

fn check_slice(s: &Slice) -> Result<(), String> {
    if s.w < 1 || s.h < 1 {
        return Err("dilim boyutu en az 1 piksel olmalı".into());
    }
    if !crate::SLICE_FORMATS.contains(&s.format.as_str()) {
        return Err(format!(
            "bilinmeyen dilim biçimi: {} ({})",
            s.format,
            crate::SLICE_FORMATS.join(", ")
        ));
    }
    if s.scales.iter().any(|v| !(0.05..=16.0).contains(v)) {
        return Err("dilim ölçeği 0,05…16 olmalı".into());
    }
    Ok(())
}

fn check_size(w: u32, h: u32) -> Result<(), String> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("boyut 1…{MAX_SIDE} piksel olmalı ({w}×{h})"));
    }
    Ok(())
}

/// Örnekleme kaynağı: etkin katman ya da birleştirilmiş görüntü.
fn sample_source(doc: &ImageDoc, layer: Option<&str>, merged: bool) -> Result<Image, String> {
    if merged {
        return Ok(crate::render::flatten(doc));
    }
    let id = resolve_layer(doc, layer)?;
    let l = doc.layer(id).ok_or("katman yok")?;
    match layer_pixels(l, doc.width, doc.height) {
        Some(p) => Ok(p),
        None => crate::render::flatten_layer(doc, id).ok_or_else(|| "katman yok".into()),
    }
}

fn rect_in(doc: &ImageDoc, x: i32, y: i32, w: i32, h: i32) -> Result<IRect, String> {
    let r = IRect::new(x, y, w, h).intersect(&doc.bounds());
    if r.is_empty() {
        return Err("dikdörtgen tuvalin dışında ya da boş".into());
    }
    Ok(r)
}

/// Tek bir komutu uygular. Hata olursa belge yarım değişmiş olabilir; `apply_all` kullanın.
pub fn apply(doc: &mut ImageDoc, cmd: &ImageCommand) -> Result<Value, String> {
    use ImageCommand as C;
    let (w, h) = (doc.width, doc.height);
    match cmd {
        C::NewLayer { name, fill } => {
            let name = name.clone().unwrap_or_else(|| doc.next_layer_name("Katman"));
            let img = match fill {
                Some(c) => Image::filled(w, h, *c),
                None => Image::new(w, h),
            };
            let id = doc.add_above_active(Layer::pixel(name, img));
            Ok(json!({"layer": id}))
        }
        C::NewGroup { name } => {
            let name = name.clone().unwrap_or_else(|| doc.next_layer_name("Grup"));
            let id = doc.add_above_active(Layer::new(name, LayerKind::Group(vec![])));
            Ok(json!({"layer": id}))
        }
        C::AddText { text, x, y, font_size, color, font_family, bold, name } => {
            let data = text_data(text, *font_size, *color, font_family.as_deref(), *bold);
            let name = name.clone().unwrap_or_else(|| {
                let first: String = text.lines().next().unwrap_or("").chars().take(24).collect();
                if first.trim().is_empty() { doc.next_layer_name("Metin") } else { first }
            });
            let id = doc.add_above_active(Layer::new(
                name,
                LayerKind::Text(Box::new(TextLayer { data, x: *x, y: *y })),
            ));
            Ok(json!({"layer": id}))
        }
        C::AddFill { fill, name } => {
            let name = name.clone().unwrap_or_else(|| doc.next_layer_name("Dolgu"));
            let id = doc.add_above_active(Layer::new(name, LayerKind::Fill(fill.clone())));
            Ok(json!({"layer": id}))
        }
        C::SetLayerStyle { layer, style } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            let l = doc.layer_mut(id).ok_or("katman yok")?;
            if matches!(l.kind, LayerKind::Group(_) | LayerKind::Adjustment(_)) {
                return Err("grup ve ayar katmanlarına stil uygulanamaz".into());
            }
            for (v, name) in [
                (style.drop_shadow.as_ref().map(|s| s.size), "drop_shadow.size"),
                (style.outer_glow.as_ref().map(|s| s.size), "outer_glow.size"),
                (style.inner_glow.as_ref().map(|s| s.size), "inner_glow.size"),
                (style.inner_shadow.as_ref().map(|s| s.size), "inner_shadow.size"),
                (style.stroke.as_ref().map(|s| s.size), "stroke.size"),
                (style.bevel.as_ref().map(|s| s.size), "bevel.size"),
                (style.drop_shadow.as_ref().map(|s| s.distance.abs()), "drop_shadow.distance"),
            ] {
                if let Some(v) = v {
                    if !(0.0..=250.0).contains(&v) {
                        return Err(format!("{name} 0..250 olmalı"));
                    }
                }
            }
            l.style = style.clone();
            Ok(Value::Null)
        }
        C::AddAdjustmentLayer { adjustment, name, clip } => {
            let name = name.clone().unwrap_or_else(|| doc.next_layer_name(adjustment.label()));
            let mut l = Layer::new(name, LayerKind::Adjustment(adjustment.clone()));
            l.clip = *clip;
            let id = doc.add_above_active(l);
            Ok(json!({"layer": id}))
        }
        C::DeleteLayer { layer } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            if doc.layer_count() <= 1 {
                return Err("son katman silinemez".into());
            }
            let (_, parent, index) = doc.take(id).ok_or("katman yok")?;
            if doc.active.is_some_and(|a| a == id || doc.layer(a).is_none()) {
                let sib = doc.siblings(parent).cloned().unwrap_or_default();
                doc.active = sib
                    .get(index.saturating_sub(1))
                    .or_else(|| sib.get(index))
                    .map(|l| l.id)
                    .or(parent)
                    .or_else(|| doc.layers.last().map(|l| l.id));
            }
            Ok(Value::Null)
        }
        C::DuplicateLayer { layer } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            let mut copy = doc.layer(id).cloned().ok_or("katman yok")?;
            new_ids(&mut copy);
            copy.name = format!("{} kopya", copy.name);
            doc.active = Some(id);
            let nid = doc.add_above_active(copy);
            Ok(json!({"layer": nid}))
        }
        C::MoveLayer { layer, direction } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            let parent = doc.parent_of(id).ok_or("katman yok")?;
            let sib = doc.siblings_mut(parent).ok_or("katman yok")?;
            let i = sib.iter().position(|l| l.id == id).ok_or("katman yok")?;
            let n = sib.len();
            let j = match direction {
                Direction::Up => (i + 1).min(n - 1),
                Direction::Down => i.saturating_sub(1),
                Direction::Top => n - 1,
                Direction::Bottom => 0,
            };
            let l = sib.remove(i);
            sib.insert(j, l);
            Ok(json!({"index": j}))
        }
        C::ReorderLayer { layer, parent, index } => {
            let id = resolve_layer(doc, Some(layer))?;
            let parent = match parent.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                None => None,
                Some(p) => {
                    let pid = resolve_layer(doc, Some(p))?;
                    if pid == id || is_descendant(doc, id, pid) {
                        return Err("katman kendi içine taşınamaz".into());
                    }
                    if !doc.layer(pid).is_some_and(|l| l.is_group()) {
                        return Err("hedef bir grup değil".into());
                    }
                    Some(pid)
                }
            };
            let (l, _, _) = doc.take(id).ok_or("katman yok")?;
            doc.insert(l, parent, *index);
            Ok(Value::Null)
        }
        C::GroupLayers { layers, name } => {
            if layers.is_empty() {
                return Err("katman listesi boş".into());
            }
            let mut ids = Vec::new();
            for s in layers {
                let id = resolve_layer(doc, Some(s))?;
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            for a in &ids {
                for b in &ids {
                    if a != b && is_descendant(doc, *a, *b) {
                        return Err("bir grup ve içindeki katman birlikte gruplanamaz".into());
                    }
                }
            }
            // Ağaç sırasına göre (üstten alta) diz; en üstteki katmanın yerine grup gelir
            let order: Vec<LayerId> =
                doc.flat().iter().map(|(_, l)| l.id).filter(|id| ids.contains(id)).collect();
            let top = order[0];
            let mut children = Vec::new();
            for id in order.iter().skip(1) {
                let (l, _, _) = doc.take(*id).ok_or("katman yok")?;
                children.push(l);
            }
            let (top_layer, parent, index) = doc.take(top).ok_or("katman yok")?;
            children.insert(0, top_layer);
            children.reverse(); // alttan üste
            let name = name.clone().unwrap_or_else(|| doc.next_layer_name("Grup"));
            let g = Layer::new(name, LayerKind::Group(children));
            let gid = g.id;
            doc.insert(g, parent, index);
            doc.active = Some(gid);
            Ok(json!({"layer": gid}))
        }
        C::Ungroup { layer } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            if !doc.layer(id).is_some_and(|l| l.is_group()) {
                return Err("katman bir grup değil".into());
            }
            let (g, parent, index) = doc.take(id).ok_or("katman yok")?;
            let LayerKind::Group(children) = g.kind else { unreachable!() };
            let top = children.last().map(|l| l.id);
            for (k, c) in children.into_iter().enumerate() {
                doc.insert(c, parent, index + k);
            }
            doc.active = top.or(parent);
            Ok(Value::Null)
        }
        C::SetLayer { layer, patch } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            let l = doc.layer_mut(id).ok_or("katman yok")?;
            if let Some(v) = &patch.name {
                l.name = v.clone();
            }
            if let Some(v) = patch.visible {
                l.visible = v;
            }
            if let Some(v) = patch.locked {
                l.locked = v;
            }
            if let Some(v) = patch.opacity {
                l.opacity = v.clamp(0.0, 1.0);
            }
            if let Some(v) = patch.blend {
                l.blend = v;
            }
            if let Some(v) = patch.clip {
                l.clip = v;
            }
            if let Some(v) = patch.mask_enabled {
                l.mask_enabled = v;
            }
            let content = patch.x.is_some()
                || patch.y.is_some()
                || patch.text.is_some()
                || patch.fill.is_some()
                || patch.adjustment.is_some();
            if content && l.locked {
                return Err(format!("katman kilitli: {}", l.name));
            }
            match &mut l.kind {
                LayerKind::Text(t) => {
                    if let Some(x) = patch.x {
                        t.x = x;
                    }
                    if let Some(y) = patch.y {
                        t.y = y;
                    }
                    if let Some(p) = &patch.text {
                        let mut v = serde_json::to_value(&t.data).map_err(|e| e.to_string())?;
                        regina_core::command::merge_patch(&mut v, p);
                        t.data =
                            serde_json::from_value(v).map_err(|e| format!("metin yaması: {e}"))?;
                    }
                    if patch.fill.is_some() {
                        return Err("dolgu yalnız dolgu katmanında".into());
                    }
                }
                LayerKind::Fill(f) => {
                    if let Some(nf) = &patch.fill {
                        *f = nf.clone();
                    }
                    if patch.text.is_some() || patch.x.is_some() || patch.y.is_some() {
                        return Err("metin alanları yalnız metin katmanında".into());
                    }
                    if patch.adjustment.is_some() {
                        return Err("ayar yalnız ayar katmanında".into());
                    }
                }
                LayerKind::Adjustment(a) => {
                    if let Some(na) = &patch.adjustment {
                        *a = na.clone();
                    }
                    if content && patch.adjustment.is_none() {
                        return Err("ayar katmanında yalnız `adjustment` değişir".into());
                    }
                }
                _ => {
                    if content {
                        return Err("bu alanlar yalnız metin / dolgu / ayar katmanında".into());
                    }
                }
            }
            Ok(Value::Null)
        }
        C::SelectLayer { layer } => {
            let id = resolve_layer(doc, Some(layer))?;
            doc.active = Some(id);
            Ok(json!({"layer": id}))
        }
        C::MergeDown { layer } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            let parent = doc.parent_of(id).ok_or("katman yok")?;
            let sib = doc.siblings(parent).ok_or("katman yok")?;
            let i = sib.iter().position(|l| l.id == id).ok_or("katman yok")?;
            if i == 0 {
                return Err("altta birleştirilecek katman yok".into());
            }
            let below = sib[i - 1].clone();
            let top = sib[i].clone();
            if matches!(below.kind, LayerKind::Adjustment(_)) {
                return Err(
                    "ayar katmanının üstüne birleştirilemez; ayarı alttaki katmana birleştirin"
                        .into(),
                );
            }
            editable(doc, below.id)?;
            let mut base = below.clone();
            base.opacity = 1.0;
            base.blend = BlendMode::Normal;
            base.visible = true;
            let mut cache = RenderCache::new();
            cache.prepare(doc);
            let pair = [base, top];
            let merged = composite_all(&cache.nodes_of(&pair, None), w, h);
            let (_, _, _) = doc.take(id).ok_or("katman yok")?;
            let b = doc.layer_mut(below.id).ok_or("katman yok")?;
            b.kind = LayerKind::Pixel(merged);
            b.mask = None;
            b.style = crate::LayerStyle::default();
            b.clip = below.clip;
            doc.active = Some(below.id);
            Ok(json!({"layer": below.id}))
        }
        C::Flatten => {
            // Düzleştirme beyaz zemine birleştirir (Photoshop gibi)
            let flat = crate::render::flatten(doc);
            let bg = Image::filled(w, h, [255, 255, 255, 255]);
            let out = composite_all(&[plain(&bg), plain(&flat)], w, h);
            let l = Layer::pixel("Arka plan", out);
            doc.active = Some(l.id);
            doc.layers = vec![l];
            Ok(Value::Null)
        }
        C::RasterizeLayer { layer } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            editable(doc, id)?;
            let l = doc.layer(id).ok_or("katman yok")?;
            let styled = l.style.is_active();
            let img = match &l.kind {
                LayerKind::Pixel(_) if !styled => return Ok(Value::Null),
                LayerKind::Pixel(p) => p.clone(),
                LayerKind::Group(children) => {
                    let mut cache = RenderCache::new();
                    cache.prepare(doc);
                    composite_all(&cache.nodes_of(children, None), w, h)
                }
                LayerKind::Adjustment(_) => {
                    return Err(
                        "ayar katmanı rasterleştirilemez; alttaki katmanla birleştirin".into()
                    );
                }
                _ => layer_pixels(l, w, h).ok_or("katman yok")?,
            };
            // Stil (ve stilin içerdiği maske) piksellere işlenir
            let img = if styled { crate::render::styled(l, img) } else { img };
            let lm = doc.layer_mut(id).ok_or("katman yok")?;
            lm.kind = LayerKind::Pixel(img);
            if styled {
                lm.style = crate::LayerStyle::default();
                lm.mask = None;
            }
            Ok(Value::Null)
        }
        C::AddMask { layer, from_selection, hide } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            editable(doc, id)?;
            let m = if *from_selection {
                doc.selection.clone().unwrap_or_else(|| Mask::filled(w, h, [255]))
            } else if *hide {
                Mask::new(w, h)
            } else {
                Mask::filled(w, h, [255])
            };
            let l = doc.layer_mut(id).ok_or("katman yok")?;
            l.mask = Some(m);
            l.mask_enabled = true;
            Ok(Value::Null)
        }
        C::DeleteMask { layer, apply } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            editable(doc, id)?;
            let l = doc.layer_mut(id).ok_or("katman yok")?;
            let Some(m) = l.mask.take() else { return Err("katmanın maskesi yok".into()) };
            if *apply {
                match &mut l.kind {
                    LayerKind::Pixel(img) => {
                        for (tx, ty) in img.tile_keys() {
                            let r = img.tile_rect(tx, ty);
                            let mut px = img.read_rect(&r);
                            let mv = m.read_rect(&r);
                            for (p, a) in px.chunks_exact_mut(4).zip(mv) {
                                p[3] = ((p[3] as u16 * a as u16) / 255) as u8;
                            }
                            img.write_rect(&r, &px);
                        }
                        img.prune();
                    }
                    _ => return Err("maske yalnız piksel katmanına uygulanabilir".into()),
                }
            }
            Ok(Value::Null)
        }
        C::OffsetLayer { layer, dx, dy } => {
            let id = resolve_layer(doc, layer.as_deref())?;
            editable(doc, id)?;
            let (dx, dy) = (*dx, *dy);
            fn shift(l: &mut Layer, dx: i32, dy: i32) {
                match &mut l.kind {
                    LayerKind::Pixel(p) => *p = transform::translate(p, dx, dy),
                    LayerKind::Text(t) => {
                        t.x += dx as f32;
                        t.y += dy as f32;
                    }
                    LayerKind::Fill(Fill::Gradient { from, to, .. }) => {
                        from.0 += dx as f32;
                        from.1 += dy as f32;
                        to.0 += dx as f32;
                        to.1 += dy as f32;
                    }
                    LayerKind::Fill(Fill::Solid { .. }) | LayerKind::Adjustment(_) => {}
                    LayerKind::Vector(v) => {
                        transform_vector(v, kurbo::Affine::translate((dx as f64, dy as f64)))
                    }
                    LayerKind::Group(c) => {
                        for k in c {
                            shift(k, dx, dy);
                        }
                    }
                }
                if let Some(m) = &mut l.mask {
                    *m = transform::translate(m, dx, dy);
                }
            }
            shift(doc.layer_mut(id).ok_or("katman yok")?, dx, dy);
            Ok(Value::Null)
        }

        // ---- Seçim ----
        C::SelectRect { x, y, w: rw, h: rh, mode } => {
            set_selection(doc, select::rect(w, h, IRect::new(*x, *y, *rw, *rh)), *mode);
            Ok(Value::Null)
        }
        C::SelectEllipse { x, y, w: rw, h: rh, mode } => {
            set_selection(doc, select::ellipse(w, h, IRect::new(*x, *y, *rw, *rh)), *mode);
            Ok(Value::Null)
        }
        C::SelectPolygon { points, mode } => {
            if points.len() < 3 {
                return Err("çokgen en az 3 nokta ister".into());
            }
            set_selection(doc, select::polygon(w, h, points), *mode);
            Ok(Value::Null)
        }
        C::SelectAll => {
            doc.selection = Some(Mask::filled(w, h, [255]));
            Ok(Value::Null)
        }
        C::SelectNone => {
            doc.selection = None;
            Ok(Value::Null)
        }
        C::SelectInvert => {
            if let Some(s) = &doc.selection {
                let m = select::invert(s);
                doc.selection = if m.is_empty() { None } else { Some(m) };
            }
            Ok(Value::Null)
        }
        C::QuickSelect { points, size, sample_merged, mode } => {
            if points.is_empty() {
                return Err("nokta listesi boş".into());
            }
            let src = sample_source(doc, None, *sample_merged)?;
            let size = if size.is_finite() { size.clamp(1.0, 1000.0) } else { quick_size() };
            let m = select::quick(&src, points, size);
            set_selection(doc, m, *mode);
            Ok(Value::Null)
        }
        C::RefineSelection { radius, smooth, feather, contrast, shift } => {
            let sel = doc.selection.clone().ok_or("iyileştirilecek seçim yok")?;
            let guide = crate::render::flatten(doc);
            let f = |v: f32, d: f32| if v.is_finite() { v } else { d };
            let m = select::refine(
                &sel,
                &guide,
                f(*radius, refine_radius()),
                f(*smooth, 0.0),
                f(*feather, 0.0),
                f(*contrast, 0.0),
                f(*shift, 0.0),
            );
            doc.selection = if m.is_empty() { None } else { Some(m) };
            Ok(Value::Null)
        }
        C::SelectColor { x, y, tolerance, contiguous, sample_merged, mode } => {
            if !doc.bounds().contains(*x, *y) {
                return Err("nokta tuvalin dışında".into());
            }
            let src = sample_source(doc, None, *sample_merged)?;
            let m = regina_raster::fill::similar_mask(&src, *x, *y, *tolerance, *contiguous);
            set_selection(doc, m, *mode);
            Ok(Value::Null)
        }
        C::SelectLayerAlpha { layer, mode } => {
            let src = sample_source(doc, layer.as_deref(), false)?;
            set_selection(doc, alpha_mask(&src), *mode);
            Ok(Value::Null)
        }
        C::Feather { radius } => {
            if let Some(s) = &doc.selection {
                doc.selection = Some(select::feather(s, radius.clamp(0.0, 500.0)));
            }
            Ok(Value::Null)
        }
        C::GrowSelection { radius } => {
            if let Some(s) = &doc.selection {
                let m = select::grow(s, (*radius).clamp(-500, 500));
                doc.selection = if m.is_empty() { None } else { Some(m) };
            }
            Ok(Value::Null)
        }

        // ---- Boyama ----
        C::Fill { color, opacity, layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            let mask = doc.selection.clone().unwrap_or_else(|| Mask::filled(w, h, [255]));
            let img = pixels_of(doc, id);
            regina_raster::fill::fill_mask(
                img,
                &mask,
                None,
                *color,
                opacity.unwrap_or(1.0).clamp(0.0, 1.0),
            );
            Ok(Value::Null)
        }
        C::BucketFill { x, y, color, tolerance, contiguous, sample_merged, layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            if !doc.bounds().contains(*x, *y) {
                return Err("nokta tuvalin dışında".into());
            }
            let src = sample_source(doc, Some(&id.to_string()), *sample_merged)?;
            let m = regina_raster::fill::similar_mask(&src, *x, *y, *tolerance, *contiguous);
            let sel = doc.selection.clone();
            let img = pixels_of(doc, id);
            regina_raster::fill::fill_mask(img, &m, sel.as_ref(), *color, 1.0);
            Ok(Value::Null)
        }
        C::Clear { layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            let sel = doc.selection.clone();
            let img = pixels_of(doc, id);
            match sel {
                None => *img = Image::new(w, h),
                Some(s) => {
                    let Some(r) = s.content_bounds() else { return Ok(Value::Null) };
                    let mut px = img.read_rect(&r);
                    let sv = s.read_rect(&r);
                    for (p, a) in px.chunks_exact_mut(4).zip(sv) {
                        p[3] = ((p[3] as u16 * (255 - a as u16)) / 255) as u8;
                        if p[3] == 0 {
                            p[..3].fill(0);
                        }
                    }
                    img.write_rect(&r, &px);
                    img.prune();
                }
            }
            Ok(Value::Null)
        }
        C::Gradient { kind, from, to, start, end, opacity, layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            let sel = doc.selection.clone();
            let img = pixels_of(doc, id);
            regina_raster::fill::fill_gradient(
                img,
                sel.as_ref(),
                *kind,
                *from,
                *to,
                *start,
                *end,
                opacity.unwrap_or(1.0).clamp(0.0, 1.0),
            );
            Ok(Value::Null)
        }
        C::StrokePath { points, brush, layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            if points.is_empty() {
                return Err("nokta listesi boş".into());
            }
            let mut b = brush.clone();
            b.size = b.size.clamp(0.5, 5000.0);
            let sel = doc.selection.clone();
            let img = pixels_of(doc, id);
            let mut stroke = Stroke::begin(img, b);
            for p in points {
                if p.len() < 2 {
                    return Err("her nokta [x, y] ya da [x, y, basınç] olmalı".into());
                }
                let pressure = p.get(2).copied().unwrap_or(1.0);
                stroke.add_point(img, sel.as_ref(), p[0], p[1], pressure);
            }
            Ok(Value::Null)
        }
        C::Retouch { mode, points, brush, sample_merged, layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            let pts = parse_points(points)?;
            let mut b = brush.clone();
            b.size = b.size.clamp(0.5, 5000.0);
            let sel = doc.selection.clone();
            let source =
                (*sample_merged && mode.offset().is_some()).then(|| crate::render::flatten(doc));
            let img = pixels_of(doc, id);
            let mut stroke = RetouchStroke::begin(img, source.as_ref(), &b, mode.clone());
            for (x, y, p) in pts {
                stroke.add_point(img, sel.as_ref(), x, y, p);
            }
            stroke.finish(img, sel.as_ref());
            Ok(Value::Null)
        }
        C::SpotHeal { points, size, layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            let pts = parse_points(points)?;
            let b = BrushSettings {
                size: if size.is_finite() { size.clamp(1.0, 1000.0) } else { spot_size() },
                hardness: 0.7,
                ..Default::default()
            };
            let sel = doc.selection.clone();
            spot_heal(pixels_of(doc, id), sel.as_ref(), &pts, &b);
            Ok(Value::Null)
        }
        C::ContentAwareFill { margin, layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            let sel = doc
                .selection
                .clone()
                .ok_or("içerik duyarlı dolgu için önce doldurulacak bölgeyi seçin")?;
            let hb = sel.content_bounds().ok_or("seçim boş")?;
            let m = margin.map_or(hb.w.max(hb.h), |m| m.min(4000) as i32).max(8);
            if content_aware_fill(pixels_of(doc, id), &sel, m).is_empty() {
                return Err("seçimin çevresinde örnek alınacak piksel yok".into());
            }
            Ok(Value::Null)
        }
        C::Adjust { adjustment, layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            let sel = doc.selection.clone();
            regina_raster::adjust::apply(pixels_of(doc, id), sel.as_ref(), adjustment);
            Ok(Value::Null)
        }
        C::Filter { filter, layer } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            let sel = doc.selection.clone();
            regina_raster::filter::apply(pixels_of(doc, id), sel.as_ref(), filter);
            Ok(Value::Null)
        }
        C::ApplyLut { path, intensity, layer } => {
            let lut = regina_render::lut::load_cube(std::path::Path::new(path))
                .map_err(|e| format!("LUT okunamadı ({path}): {e}"))?;
            let id = pixel_layer(doc, layer.as_deref())?;
            let sel = doc.selection.clone();
            let k = intensity.clamp(0.0, 1.0);
            regina_raster::adjust::map_pixels(pixels_of(doc, id), sel.as_ref(), &|c| {
                let o = sample_lut(&lut, c);
                [0, 1, 2].map(|i| c[i] + (o[i] - c[i]) * k)
            });
            Ok(Value::Null)
        }

        // ---- Görsel ----
        C::ResizeImage { width, height } => {
            check_size(*width, *height)?;
            let (nw, nh) = (*width, *height);
            let (sx, sy) = (nw as f32 / w as f32, nh as f32 / h as f32);
            transform_all(
                doc,
                nw,
                nh,
                &|i| transform::resize(i, nw, nh),
                &|m| resize_mask(m, nw, nh),
                &|(x, y)| (x * sx, y * sy),
                false,
                (sx * sy).sqrt(),
            );
            Ok(Value::Null)
        }
        C::ResizeCanvas { width, height, anchor } => {
            check_size(*width, *height)?;
            let (nw, nh) = (*width, *height);
            let (ax, ay) = anchor.factors();
            let ox = ((nw as f32 - w as f32) * ax).round() as i32;
            let oy = ((nh as f32 - h as f32) * ay).round() as i32;
            transform_all(
                doc,
                nw,
                nh,
                &|i| transform::canvas_resize(i, nw, nh, ox, oy),
                &|m| transform::canvas_resize(m, nw, nh, ox, oy),
                &|(x, y)| (x + ox as f32, y + oy as f32),
                false,
                1.0,
            );
            Ok(Value::Null)
        }
        C::Crop { x, y, w: rw, h: rh } => {
            let r = rect_in(doc, *x, *y, *rw, *rh)?;
            crop_to(doc, r);
            Ok(Value::Null)
        }
        C::CropToSelection => {
            let r = doc.selection.as_ref().and_then(|s| s.content_bounds()).ok_or("seçim yok")?;
            crop_to(doc, r);
            Ok(Value::Null)
        }
        C::Rotate { quarters } => {
            let q = quarters % 4;
            if q == 0 {
                return Ok(Value::Null);
            }
            let (fw, fh) = (w as f32, h as f32);
            let (nw, nh) = if q % 2 == 1 { (h, w) } else { (w, h) };
            transform_all(
                doc,
                nw,
                nh,
                &|i| transform::rotate90(i, q),
                &|m| transform::rotate90(m, q),
                &|(x, y)| match q {
                    1 => (fh - y, x),
                    2 => (fw - x, fh - y),
                    _ => (y, fw - x),
                },
                true,
                1.0,
            );
            Ok(Value::Null)
        }
        C::Flip { horizontal, layer } => {
            let hz = *horizontal;
            let (fw, fh) = (w as f32, h as f32);
            match layer {
                None => {
                    transform_all(
                        doc,
                        w,
                        h,
                        &|i| transform::flip(i, hz),
                        &|m| transform::flip(m, hz),
                        &|(x, y)| if hz { (fw - x, y) } else { (x, fh - y) },
                        true,
                        1.0,
                    );
                }
                Some(s) => {
                    let id = vector_or_pixel_layer(doc, Some(s))?;
                    let l = doc.layer_mut(id).ok_or("katman yok")?;
                    match &mut l.kind {
                        LayerKind::Pixel(p) => *p = transform::flip(p, hz),
                        LayerKind::Vector(v) => transform_vector(
                            v,
                            if hz {
                                kurbo::Affine::new([-1.0, 0.0, 0.0, 1.0, fw as f64, 0.0])
                            } else {
                                kurbo::Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, fh as f64])
                            },
                        ),
                        _ => {}
                    }
                    if let Some(m) = &mut l.mask {
                        *m = transform::flip(m, hz);
                    }
                }
            }
            Ok(Value::Null)
        }
        C::TransformLayer { layer, matrix } => {
            let id = vector_or_pixel_layer(doc, layer.as_deref())?;
            if transform::invert_affine(*matrix).is_none() {
                return Err("dönüşüm matrisi tersinir değil".into());
            }
            let l = doc.layer_mut(id).ok_or("katman yok")?;
            match &mut l.kind {
                LayerKind::Pixel(p) => *p = transform::affine(p, *matrix),
                LayerKind::Vector(v) => {
                    transform_vector(v, kurbo::Affine::new(matrix.map(|x| x as f64)))
                }
                _ => {}
            }
            if let Some(m) = &mut l.mask {
                let rgba: Vec<u8> = m.to_raw().iter().flat_map(|v| [*v, *v, *v, *v]).collect();
                let t = transform::affine(&Image::from_raw(m.width(), m.height(), &rgba), *matrix);
                let data: Vec<u8> = t.to_raw().chunks_exact(4).map(|p| p[3]).collect();
                *m = Mask::from_raw(m.width(), m.height(), &data);
                m.prune();
            }
            Ok(Value::Null)
        }
        C::PlaceImage { path, x, y, name } => {
            let p = std::path::Path::new(path);
            let src = regina_raster::io::load(p)?;
            let (iw, ih) = (src.width() as i32, src.height() as i32);
            let px = x.unwrap_or((w as i32 - iw) / 2);
            let py = y.unwrap_or((h as i32 - ih) / 2);
            let mut img = Image::new(w, h);
            let r = IRect::new(px, py, iw, ih);
            if !r.intersect(&img.bounds()).is_empty() {
                img.write_rect(&r, &src.to_raw());
                img.prune();
            }
            let name = name.clone().unwrap_or_else(|| {
                p.file_stem().and_then(|s| s.to_str()).unwrap_or("Görsel").to_string()
            });
            let id = doc.add_above_active(Layer::pixel(name, img));
            Ok(json!({"layer": id, "width": iw, "height": ih}))
        }
        C::Rename { name } => {
            doc.name = name.clone();
            Ok(Value::Null)
        }
        C::SetDpi { dpi } => {
            doc.dpi = dpi.clamp(1.0, 10_000.0);
            Ok(Value::Null)
        }
        C::WarpLayer { layer, warp } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            let content = doc
                .layer(id)
                .and_then(|l| l.pixels())
                .and_then(|p| p.content_bounds())
                .ok_or("katmanda dönüştürülecek piksel yok")?;
            let rect_of = |r: &Option<[i32; 4]>| -> Result<IRect, String> {
                let r = r.map_or(content, |[x, y, w, h]| IRect::new(x, y, w, h));
                if r.w < 1 || r.h < 1 {
                    return Err("kaynak dikdörtgen boş".into());
                }
                Ok(r)
            };
            let finite =
                |pts: &[(f32, f32)]| pts.iter().all(|p| p.0.is_finite() && p.1.is_finite());
            let f: Box<dyn Fn(&Image) -> Image> = match warp {
                Warp::Perspective { src, corners } => {
                    let r = rect_of(src)?;
                    if !finite(corners) || transform::square_to_quad(*corners).is_none() {
                        return Err("köşeler geçerli bir dörtgen oluşturmuyor".into());
                    }
                    let c = *corners;
                    Box::new(move |img| transform::perspective(img, r, c))
                }
                Warp::Mesh { src, cols, rows, points } => {
                    let r = rect_of(src)?;
                    if !(1..=16).contains(cols) || !(1..=16).contains(rows) {
                        return Err("ızgara 1..16 hücre olmalı".into());
                    }
                    if points.len() != (cols + 1) * (rows + 1) || !finite(points) {
                        return Err(format!(
                            "{} düğüm gerekli ({}×{})",
                            (cols + 1) * (rows + 1),
                            cols + 1,
                            rows + 1
                        ));
                    }
                    let (c, rw, p) = (*cols, *rows, points.clone());
                    Box::new(move |img| transform::mesh_warp(img, r, c, rw, &p))
                }
            };
            let l = doc.layer_mut(id).ok_or("katman yok")?;
            if let LayerKind::Pixel(p) = &mut l.kind {
                *p = f(p);
            }
            if let Some(m) = &mut l.mask {
                let rgba: Vec<u8> = m.to_raw().iter().flat_map(|v| [*v, *v, *v, *v]).collect();
                let t = f(&Image::from_raw(m.width(), m.height(), &rgba));
                let data: Vec<u8> = t.to_raw().chunks_exact(4).map(|p| p[3]).collect();
                *m = Mask::from_raw(m.width(), m.height(), &data);
            }
            Ok(Value::Null)
        }
        C::Liquify { layer, strokes } => {
            let id = pixel_layer(doc, layer.as_deref())?;
            if strokes.iter().any(|s| s.points.is_empty()) {
                return Err("vuruşun nokta listesi boş".into());
            }
            let clean: Vec<LiquifyStroke> = strokes
                .iter()
                .map(|s| LiquifyStroke {
                    size: if s.size.is_finite() { s.size.clamp(2.0, 2000.0) } else { 60.0 },
                    strength: if s.strength.is_finite() { s.strength.clamp(0.0, 1.0) } else { 0.5 },
                    ..s.clone()
                })
                .collect();
            regina_raster::liquify::apply(pixels_of(doc, id), &clean);
            Ok(Value::Null)
        }

        // ---- Vektör ----
        C::AddVectorLayer { name } => {
            let name = name.clone().unwrap_or_else(|| doc.next_layer_name("Vektör"));
            let id = doc.add_above_active(Layer::new(name, LayerKind::Vector(Box::default())));
            Ok(json!({"layer": id}))
        }
        C::Vector { layer, commands } => {
            let target = match layer {
                Some(s) => Some(resolve_layer(doc, Some(s))?),
                None => doc.active,
            };
            let is_vector = |doc: &ImageDoc, id: LayerId| {
                doc.layer(id).is_some_and(|l| matches!(l.kind, LayerKind::Vector(_)))
            };
            let id = match target {
                Some(id) if is_vector(doc, id) => id,
                Some(id) if layer.is_some() => {
                    let l = doc.layer(id).ok_or("katman yok")?;
                    return Err(format!(
                        "\"{}\" bir {} katmanı, vektör değil",
                        l.name,
                        l.kind.label().to_lowercase()
                    ));
                }
                _ => {
                    if !commands.iter().any(|c| matches!(c, VectorCommand::AddShape { .. })) {
                        return Err("etkin katman vektör değil; layer verin".into());
                    }
                    let name = doc.next_layer_name("Vektör");
                    doc.add_above_active(Layer::new(name, LayerKind::Vector(Box::default())))
                }
            };
            editable(doc, id)?;
            let ctx = VectorCtx { canvas: (w as f64, h as f64) };
            let Some(LayerKind::Vector(v)) = doc.layer_mut(id).map(|l| &mut l.kind) else {
                unreachable!("vektör katmanı denetlendi")
            };
            let results = regina_vector::command::apply_all(v, commands, &ctx)
                .map_err(|e| format!("vektör komutu {}: {}", e.index + 1, e.message))?;
            Ok(json!({"layer": id, "results": results}))
        }
        C::ImportSvg { path, name } => {
            let p = std::path::Path::new(path);
            let data = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
            let imp = regina_vector::svg::import_svg(&data)?;
            let count = imp.shapes.len();
            let name = name.clone().unwrap_or_else(|| {
                p.file_stem().and_then(|s| s.to_str()).unwrap_or("SVG").to_string()
            });
            let id = doc.add_above_active(Layer::new(
                name,
                LayerKind::Vector(Box::new(VectorLayer { shapes: imp.shapes })),
            ));
            Ok(json!({"layer": id, "shapes": count, "skipped": imp.skipped}))
        }

        // ---- Dilimler ----
        C::AddGuide { vertical, pos } => {
            if !pos.is_finite() {
                return Err("geçersiz kılavuz konumu".into());
            }
            doc.guides.push(crate::Guide { vertical: *vertical, pos: *pos });
            Ok(json!({"index": doc.guides.len() - 1}))
        }
        C::MoveGuide { index, pos } => {
            let g = doc.guides.get_mut(*index).ok_or_else(|| format!("kılavuz yok: {index}"))?;
            if !pos.is_finite() {
                return Err("geçersiz kılavuz konumu".into());
            }
            g.pos = *pos;
            Ok(Value::Null)
        }
        C::DeleteGuide { index } => {
            if *index >= doc.guides.len() {
                return Err(format!("kılavuz yok: {index}"));
            }
            doc.guides.remove(*index);
            Ok(Value::Null)
        }
        C::ClearGuides => {
            doc.guides.clear();
            Ok(Value::Null)
        }
        C::AddSlice { name, x, y, w: sw, h: sh, layer, scales, format } => {
            let r = match layer {
                Some(spec) => {
                    let id = resolve_layer(doc, Some(spec))?;
                    let l = doc.layer(id).ok_or("katman yok")?;
                    crate::render::flatten_layer(doc, l.id)
                        .and_then(|i| i.content_bounds())
                        .ok_or("katman boş")?
                }
                None => IRect::new(*x, *y, *sw, *sh),
            };
            let n = doc.slices.len() + 1;
            let name = name.clone().unwrap_or_else(|| {
                let mut k = n;
                loop {
                    let cand = format!("Dilim {k}");
                    if !doc.slices.iter().any(|s| s.name == cand) {
                        break cand;
                    }
                    k += 1;
                }
            });
            if doc.slices.iter().any(|s| s.name == name) {
                return Err(format!("bu adda dilim var: {name}"));
            }
            let s = Slice {
                name,
                x: r.x,
                y: r.y,
                w: r.w,
                h: r.h,
                scales: scales.clone().unwrap_or_else(|| vec![1.0]),
                format: format.clone().unwrap_or_else(|| "png".into()),
            };
            check_slice(&s)?;
            let index = doc.slices.len();
            let out = json!({"slice": s.name, "index": index + 1});
            doc.slices.push(s);
            Ok(out)
        }
        C::SetSlice { slice, patch } => {
            let i = doc.slice_index(slice)?;
            let mut s = doc.slices[i].clone();
            if let Some(n) = &patch.name {
                if doc.slices.iter().enumerate().any(|(j, o)| j != i && o.name == *n) {
                    return Err(format!("bu adda dilim var: {n}"));
                }
                s.name = n.clone();
            }
            if let Some(v) = patch.x {
                s.x = v;
            }
            if let Some(v) = patch.y {
                s.y = v;
            }
            if let Some(v) = patch.w {
                s.w = v;
            }
            if let Some(v) = patch.h {
                s.h = v;
            }
            if let Some(v) = &patch.scales {
                s.scales = v.clone();
            }
            if let Some(v) = &patch.format {
                s.format = v.to_ascii_lowercase();
            }
            check_slice(&s)?;
            doc.slices[i] = s;
            Ok(Value::Null)
        }
        C::DeleteSlice { slice } => {
            let i = doc.slice_index(slice)?;
            doc.slices.remove(i);
            Ok(Value::Null)
        }
    }
}

fn plain(image: &Image) -> Node<'_> {
    Node::Layer(LayerRef {
        image,
        mask: None,
        opacity: 1.0,
        blend: BlendMode::Normal,
        visible: true,
        clip: false,
        offset: (0, 0),
    })
}

fn crop_to(doc: &mut ImageDoc, r: IRect) {
    let (nw, nh) = (r.w as u32, r.h as u32);
    transform_all(
        doc,
        nw,
        nh,
        &|i| transform::crop(i, r),
        &|m| transform::crop(m, r),
        &|(x, y)| (x - r.x as f32, y - r.y as f32),
        false,
        1.0,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(doc: &mut ImageDoc, json: &str) -> Vec<Value> {
        let cmds: Vec<ImageCommand> = serde_json::from_str(json).expect("json");
        apply_all(doc, &cmds).expect("uygula")
    }

    #[test]
    fn layer_style_renders_saves_and_rasterizes() {
        let mut d = ImageDoc::new("t", 80, 60, None);
        run(
            &mut d,
            r#"[
                {"op": "new_layer", "name": "Kare"},
                {"op": "select_rect", "x": 20, "y": 20, "w": 30, "h": 20},
                {"op": "fill", "color": [255, 255, 255, 255]},
                {"op": "select_none"},
                {"op": "set_layer_style", "style": {"stroke": {"color": [255, 0, 0, 255], "size": 3}, "drop_shadow": {"distance": 6, "size": 0}}}
            ]"#,
        );
        let id = d.active.expect("etkin");
        let flat = crate::render::flatten(&d);
        assert_eq!(flat.get(35, 30), [255, 255, 255, 255], "içerik");
        assert_eq!(flat.get(18, 30), [255, 0, 0, 255], "kontur");
        assert_eq!(flat.get(51, 44), [0, 0, 0, 191], "gölge sağ altta");
        // Piksel değişince stil yeniden çizilir (önbellek içerik sürümüyle)
        let mut cache = RenderCache::new();
        cache.prepare(&d);
        run(
            &mut d,
            r#"[{"op": "select_rect", "x": 60, "y": 5, "w": 5, "h": 5}, {"op": "fill", "color": [255, 255, 255, 255]}, {"op": "select_none"}]"#,
        );
        assert!(cache.prepare(&d), "stilli piksel katmanı yeniden çizilmeli");
        assert_eq!(composite_all(&cache.nodes(&d, None), 80, 60).get(58, 7), [255, 0, 0, 255]);
        // Grup ve ayar katmanına stil yok; rasterleştir stili işler
        let cmd = |j: &str| serde_json::from_str::<ImageCommand>(j).expect("json");
        assert!(
            apply(&mut d, &cmd(r#"{"op": "set_layer_style", "style": {"stroke": {"size": 999}}}"#))
                .is_err()
        );
        run(&mut d, r#"[{"op": "rasterize_layer"}]"#);
        let l = d.layer(id).expect("katman");
        assert!(!l.style.is_active());
        assert_eq!(l.pixels().map(|p| p.get(18, 30)), Some([255, 0, 0, 255]));
        assert_eq!(crate::render::flatten(&d), flat_after(&d));
        fn flat_after(d: &ImageDoc) -> Image {
            crate::render::flatten(d)
        }
    }

    #[test]
    fn adjustment_layer_is_non_destructive() {
        let mut d = ImageDoc::new("t", 64, 32, Some([100, 100, 100, 255]));
        let bg = d.layers[0].id;
        let out = run(
            &mut d,
            r#"[
                {"op": "new_layer", "name": "Üst"},
                {"op": "select_rect", "x": 0, "y": 0, "w": 32, "h": 32},
                {"op": "fill", "color": [200, 0, 0, 255]},
                {"op": "select_none"},
                {"op": "add_adjustment_layer", "adjustment": {"type": "invert"}, "clip": true}
            ]"#,
        );
        let adj = out[4]["layer"].as_str().expect("katman").to_string();
        let flat = crate::render::flatten(&d);
        assert_eq!(flat.get(5, 5), [55, 255, 255, 255], "kırpılmış ayar üst katmanı çevirir");
        assert_eq!(flat.get(50, 5), [100, 100, 100, 255], "taban dışı değişmez");
        // Ayarı düzenlemek pikselleri değiştirmez, yalnız sonucu
        run(
            &mut d,
            &format!(
                r#"[{{"op": "set_layer", "layer": "{adj}", "patch": {{"adjustment": {{"type": "posterize", "levels": 2}}, "clip": false}}}}]"#
            ),
        );
        assert_eq!(
            d.layer(bg).and_then(|l| l.pixels()).map(|p| p.get(50, 5)),
            Some([100, 100, 100, 255])
        );
        let flat = crate::render::flatten(&d);
        assert_eq!(flat.get(50, 5), [0, 0, 0, 255], "kırpılmamış ayar her şeyi etkiler");
        // Ayar katmanı rasterleştirilemez, üstüne birleştirilemez; alttakine birleştirilir
        let cmd = |j: &str| serde_json::from_str::<ImageCommand>(j).expect("json");
        assert!(
            apply(&mut d, &cmd(&format!(r#"{{"op": "rasterize_layer", "layer": "{adj}"}}"#)))
                .is_err()
        );
        assert!(apply(&mut d, &cmd(&format!(r#"{{"op": "set_layer", "layer": "{adj}", "patch": {{"fill": {{"type": "solid", "color": [0, 0, 0, 255]}}}}}}"#))).is_err());
        run(&mut d, &format!(r#"[{{"op": "merge_down", "layer": "{adj}"}}]"#));
        let top = d.layers.last().expect("katman");
        assert_eq!(top.name, "Üst");
        assert_eq!(
            top.pixels().map(|p| p.get(5, 5)),
            Some([255, 0, 0, 255]),
            "ayar piksele işlendi"
        );
    }

    #[test]
    fn retouch_commands() {
        let mut d = ImageDoc::new("t", 96, 64, Some([200, 200, 200, 255]));
        // Kırmızı kare + koyu leke
        run(
            &mut d,
            r#"[
                {"op": "select_rect", "x": 4, "y": 4, "w": 12, "h": 12},
                {"op": "fill", "color": [255, 0, 0, 255]},
                {"op": "select_rect", "x": 60, "y": 40, "w": 4, "h": 4},
                {"op": "fill", "color": [10, 10, 10, 255]},
                {"op": "select_none"}
            ]"#,
        );
        // Klon: kareyi (10, 10) → (40, 10)
        run(
            &mut d,
            r#"[{"op": "retouch", "mode": {"type": "clone", "dx": -30, "dy": 0}, "points": [[40, 10]], "brush": {"size": 6, "hardness": 1.0}}]"#,
        );
        let px = |d: &ImageDoc, x, y| d.layers[0].pixels().map(|p| p.get(x, y)).unwrap_or_default();
        assert_eq!(px(&d, 40, 10), [255, 0, 0, 255]);
        // Yak: koyulaştırır; soldur: açar
        run(
            &mut d,
            r#"[{"op": "retouch", "mode": {"type": "burn", "exposure": 0.8}, "points": [[80, 10]], "brush": {"size": 6}},
                {"op": "retouch", "mode": {"type": "dodge", "range": "highlights"}, "points": [[80, 30]], "brush": {"size": 6}}]"#,
        );
        assert!(px(&d, 80, 10)[0] < 180);
        assert!(px(&d, 80, 30)[0] > 205);
        // Leke giderme
        run(&mut d, r#"[{"op": "spot_heal", "points": [[62, 42]], "size": 10}]"#);
        let p = px(&d, 61, 41);
        assert!((p[0] as i32 - 200).abs() < 15, "leke gitti: {p:?}");
        // İçerik duyarlı dolgu seçim ister; seçimle kırmızı kare kaybolur
        let cmd = |j: &str| serde_json::from_str::<ImageCommand>(j).expect("json");
        assert!(apply(&mut d, &cmd(r#"{"op": "content_aware_fill"}"#)).is_err());
        run(
            &mut d,
            r#"[{"op": "select_rect", "x": 3, "y": 3, "w": 14, "h": 14},
                {"op": "content_aware_fill"}]"#,
        );
        let p = px(&d, 10, 10);
        assert!((p[0] as i32 - p[1] as i32).abs() < 20, "kare gitti: {p:?}");
        let labels: Vec<&str> = [
            cmd(r#"{"op": "retouch", "mode": {"type": "heal", "dx": 1, "dy": 1}, "points": [[1, 1]]}"#),
            cmd(r#"{"op": "spot_heal", "points": [[1, 1]]}"#),
            cmd(r#"{"op": "content_aware_fill"}"#),
        ]
        .iter()
        .map(|c| c.label())
        .collect();
        assert_eq!(labels, ["İyileştirme fırçası", "Leke giderme", "İçerik duyarlı dolgu"]);
        assert!(labels.iter().all(|l| LABELS.contains(l)));
    }

    #[test]
    fn warp_and_liquify_commands() {
        let mut d = ImageDoc::new("t", 100, 100, None);
        run(
            &mut d,
            r#"[
                {"op": "select_rect", "x": 20, "y": 20, "w": 40, "h": 40},
                {"op": "fill", "color": [0, 0, 255, 255]},
                {"op": "select_none"},
                {"op": "warp_layer", "warp": {"type": "perspective", "corners": [[30, 20], [50, 20], [80, 80], [0, 80]]}}
            ]"#,
        );
        let px = |d: &ImageDoc, x, y| d.layers[0].pixels().map(|p| p.get(x, y)).unwrap_or_default();
        assert_eq!(px(&d, 22, 22)[3], 0, "üst köşe daraldı");
        assert_eq!(px(&d, 40, 50), [0, 0, 255, 255]);
        assert!(px(&d, 5, 78)[3] > 0, "alt köşe genişledi");
        let cmd = |j: &str| serde_json::from_str::<ImageCommand>(j).expect("json");
        // Izgara: düğüm sayısı denetlenir
        assert!(
            apply(&mut d, &cmd(r#"{"op": "warp_layer", "warp": {"type": "mesh", "cols": 1, "rows": 1, "points": [[0, 0]]}}"#))
                .is_err()
        );
        let mut d2 = ImageDoc::new("t", 100, 100, None);
        run(
            &mut d2,
            r#"[
                {"op": "select_rect", "x": 20, "y": 20, "w": 40, "h": 40},
                {"op": "fill", "color": [0, 0, 255, 255]},
                {"op": "select_none"},
                {"op": "warp_layer", "warp": {"type": "mesh", "cols": 1, "rows": 1, "points": [[20, 20], [60, 20], [20, 60], [90, 90]]}}
            ]"#,
        );
        assert!(px(&d2, 80, 80)[3] > 0, "sağ alt düğüm çekildi");
        // Sıvılaştır: mavi alan sağa itilir
        let mut d3 = ImageDoc::new("t", 100, 100, Some([255, 255, 255, 255]));
        run(
            &mut d3,
            r#"[
                {"op": "select_rect", "x": 40, "y": 40, "w": 20, "h": 20},
                {"op": "fill", "color": [0, 0, 255, 255]},
                {"op": "select_none"},
                {"op": "liquify", "strokes": [{"mode": "push", "size": 50, "strength": 1, "points": [[50, 50], [65, 50], [80, 50]]}]}
            ]"#,
        );
        assert!(px(&d3, 64, 50)[2] > 200 && px(&d3, 64, 50)[0] < 100, "{:?}", px(&d3, 64, 50));
        let labels: Vec<&str> = [
            cmd(r#"{"op": "warp_layer", "warp": {"type": "perspective", "corners": [[0, 0], [1, 0], [1, 1], [0, 1]]}}"#),
            cmd(r#"{"op": "warp_layer", "warp": {"type": "mesh", "cols": 1, "rows": 1, "points": []}}"#),
            cmd(r#"{"op": "liquify", "strokes": []}"#),
        ]
        .iter()
        .map(|c| c.label())
        .collect();
        assert_eq!(labels, ["Perspektif", "Çarpıt", "Sıvılaştır"]);
        assert!(labels.iter().all(|l| LABELS.contains(l)));
    }

    #[test]
    fn guides_follow_transforms() {
        let mut d = ImageDoc::new("a", 100, 50, Some([255, 255, 255, 255]));
        let cmds: Vec<ImageCommand> = serde_json::from_str(
            r#"[{"op": "add_guide", "vertical": true, "pos": 20},
                {"op": "add_guide", "vertical": false, "pos": 10},
                {"op": "move_guide", "index": 1, "pos": 15},
                {"op": "resize_image", "width": 200, "height": 100}]"#,
        )
        .expect("json");
        apply_all(&mut d, &cmds).expect("uygula");
        assert_eq!(
            d.guides,
            [
                crate::Guide { vertical: true, pos: 40.0 },
                crate::Guide { vertical: false, pos: 30.0 }
            ]
        );
        // 90° döndürme eksenleri değiştirir
        apply(&mut d, &ImageCommand::Rotate { quarters: 1 }).expect("döndür");
        assert!(!d.guides[0].vertical && d.guides[1].vertical, "{:?}", d.guides);
        assert!(apply(&mut d, &ImageCommand::DeleteGuide { index: 5 }).is_err());
        apply(&mut d, &ImageCommand::ClearGuides).expect("temizle");
        assert!(d.guides.is_empty());
    }

    #[test]
    fn apply_lut_inverts_and_blends() {
        let dir = std::env::temp_dir().join(format!("regina-lut-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("klasör");
        // Ters çeviren 2³ LUT
        let mut cube = String::from(
            "LUT_3D_SIZE 2
",
        );
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    cube.push_str(&format!(
                        "{} {} {}
",
                        1 - r,
                        1 - g,
                        1 - b
                    ));
                }
            }
        }
        let p = dir.join("ters.cube");
        std::fs::write(&p, cube).expect("yaz");
        let mut d = ImageDoc::new("a", 8, 8, Some([200, 100, 50, 255]));
        let path = p.to_string_lossy().to_string();
        apply(&mut d, &ImageCommand::ApplyLut { path: path.clone(), intensity: 1.0, layer: None })
            .expect("lut");
        let px = crate::render::flatten(&d).get(3, 3);
        assert!((px[0] as i32 - 55).abs() <= 1 && (px[1] as i32 - 155).abs() <= 1, "{px:?}");
        apply(&mut d, &ImageCommand::ApplyLut { path, intensity: 0.5, layer: None }).expect("lut");
        let px = crate::render::flatten(&d).get(3, 3);
        assert!((px[0] as i32 - 128).abs() <= 2, "{px:?}");
        let bad = ImageCommand::ApplyLut { path: "yok.cube".into(), intensity: 1.0, layer: None };
        assert!(apply(&mut d, &bad).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quick_select_and_refine_commands() {
        let mut d = ImageDoc::new("t", 120, 80, Some([220, 220, 220, 255]));
        run(
            &mut d,
            r#"[
                {"op": "select_rect", "x": 30, "y": 20, "w": 50, "h": 40},
                {"op": "fill", "color": [200, 30, 30, 255]},
                {"op": "select_none"},
                {"op": "quick_select", "points": [[50, 40], [60, 40]], "size": 8}
            ]"#,
        );
        let sel = d.selection.clone().expect("seçim");
        assert_eq!(sel.get(35, 25)[0], 255, "kırmızı alan seçildi");
        assert_eq!(sel.get(10, 10)[0], 0);
        // Çıkarma kipi
        run(&mut d, r#"[{"op": "quick_select", "points": [[10, 10]], "size": 6, "mode": "add"}]"#);
        assert_eq!(d.selection.as_ref().map(|s| s.get(100, 70)[0]), Some(255), "zemin eklendi");
        // Kenarı iyileştir yumuşatır
        run(
            &mut d,
            r#"[{"op": "select_rect", "x": 30, "y": 20, "w": 50, "h": 40},
                {"op": "refine_selection", "radius": 4, "feather": 4}]"#,
        );
        let e = d.selection.as_ref().map(|s| s.get(30, 40)[0]).expect("seçim");
        assert!(e > 10 && e < 245, "yumuşak kenar: {e}");
        let cmd = |j: &str| serde_json::from_str::<ImageCommand>(j).expect("json");
        run(&mut d, r#"[{"op": "select_none"}]"#);
        assert!(apply(&mut d, &cmd(r#"{"op": "refine_selection"}"#)).is_err());
        assert_eq!(cmd(r#"{"op": "quick_select", "points": [[1, 1]]}"#).label(), "Hızlı seçim");
        assert!(LABELS.contains(&"Kenarı iyileştir"));
    }

    #[test]
    fn vector_layer_commands() {
        let mut d = ImageDoc::new("t", 200, 100, Some([255, 255, 255, 255]));
        // Etkin katman piksel; şekil ekleyen komut yeni vektör katmanı açar
        let out = run(
            &mut d,
            r#"[
                {"op": "vector", "commands": [
                    {"op": "add_shape", "geometry": {"type": "rect", "x": 10, "y": 10, "w": 40, "h": 20}, "fill": [255, 0, 0, 255], "name": "Kutu"},
                    {"op": "add_shape", "geometry": {"type": "line", "x1": 0, "y1": 80, "x2": 100, "y2": 80}, "stroke": [0, 0, 255, 255], "stroke_width": 4}
                ]}
            ]"#,
        );
        let id: LayerId = serde_json::from_value(out[0]["layer"].clone()).expect("katman");
        assert_eq!(d.layer_count(), 2);
        let px = |d: &ImageDoc, x, y| {
            let l = d.layer(id).expect("katman");
            layer_pixels(l, d.width, d.height).expect("piksel").get(x, y)
        };
        assert_eq!(px(&d, 30, 20), [255, 0, 0, 255]);
        assert_eq!(px(&d, 30, 50)[3], 0);
        // Katmanı taşı: şekiller kayar, vektör kalır
        run(&mut d, r#"[{"op": "offset_layer", "dx": 100, "dy": 0}]"#);
        assert_eq!(px(&d, 130, 20), [255, 0, 0, 255]);
        assert_eq!(px(&d, 30, 20)[3], 0);
        // Belge yatay çevrilir: x → 200 − x
        run(&mut d, r#"[{"op": "flip", "horizontal": true}]"#);
        assert!(matches!(d.layer(id).map(|l| &l.kind), Some(LayerKind::Vector(_))));
        assert_eq!(px(&d, 70, 20), [255, 0, 0, 255]);
        // Görsel boyutunu yarıya indir: çizgi kalınlığı da yarıya iner
        run(&mut d, r#"[{"op": "resize_image", "width": 100, "height": 50}]"#);
        let v = d.layer(id).and_then(|l| l.vector()).expect("vektör");
        assert!((v.shapes[1].strokes[0].width - 2.0).abs() < 1e-6, "{:?}", v.shapes[1].strokes);
        assert_eq!(px(&d, 35, 10), [255, 0, 0, 255]);
        // Serbest dönüştür ve hatalı komut: hepsi ya da hiçbiri
        run(&mut d, r#"[{"op": "transform_layer", "matrix": [1, 0, 0, 1, 0, 20]}]"#);
        assert_eq!(px(&d, 35, 30), [255, 0, 0, 255]);
        let before = d.clone();
        let bad: Vec<ImageCommand> = serde_json::from_str(
            r#"[{"op": "vector", "commands": [
                {"op": "delete_shapes", "shapes": ["Kutu"]},
                {"op": "delete_shapes", "shapes": ["Yok"]}
            ]}]"#,
        )
        .expect("json");
        assert!(apply_all(&mut d, &bad).is_err());
        assert_eq!(d, before);
        // Vektör olmayan katmana vektör komutu
        let bg = d.layers[0].id;
        let wrong = ImageCommand::Vector { layer: Some(bg.to_string()), commands: vec![] };
        assert!(apply(&mut d.clone(), &wrong).is_err());
        assert_eq!(ImageCommand::AddVectorLayer { name: None }.label(), "Vektör katmanı");
    }

    #[test]
    fn slices_follow_canvas_and_export_scaled() {
        let mut d = ImageDoc::new("t", 100, 50, Some([255, 255, 255, 255]));
        run(
            &mut d,
            r#"[
                {"op": "vector", "commands": [
                    {"op": "add_shape", "geometry": {"type": "ellipse", "cx": 25, "cy": 25, "rx": 20, "ry": 20}, "fill": [255, 0, 0, 255]}
                ]},
                {"op": "add_slice", "name": "Logo", "x": 0, "y": 0, "w": 50, "h": 50, "scales": [1, 2]},
                {"op": "add_slice", "layer": "active", "format": "svg"},
                {"op": "set_slice", "slice": "2", "patch": {"name": "Daire"}}
            ]"#,
        );
        assert_eq!(d.slices.len(), 2);
        assert_eq!(d.slices[1].name, "Daire");
        assert!(d.slices[1].w >= 40 && d.slices[1].w <= 44, "{:?}", d.slices[1]);
        // Biçim ve boyut denetimi; hata belgeyi değiştirmez
        let before = d.clone();
        let bad: Vec<ImageCommand> = serde_json::from_str(
            r#"[{"op": "set_slice", "slice": "Logo", "patch": {"format": "gif"}}]"#,
        )
        .expect("json");
        assert!(apply_all(&mut d, &bad).is_err());
        assert_eq!(d, before);
        // @2x: vektör keskin çizilir; ortası kırmızı, köşe beyaz
        let s2 = crate::file::slice_doc(&d, &d.slices[0], 2.0).expect("dilim");
        assert_eq!((s2.width, s2.height), (100, 100));
        let flat = crate::render::flatten(&s2);
        assert_eq!(flat.get(50, 50), [255, 0, 0, 255]);
        assert_eq!(flat.get(2, 2), [255, 255, 255, 255]);
        // Görsel boyutu yarıya: dilimler de ölçeklenir
        run(&mut d, r#"[{"op": "resize_image", "width": 50, "height": 25}]"#);
        assert_eq!((d.slices[0].w, d.slices[0].h), (25, 25));
        // Dosyalar
        let dir = std::env::temp_dir().join(format!("regina-slices-{}", uuid::Uuid::new_v4()));
        let files = crate::file::export_slices(&d, &dir).expect("dışa aktar");
        let names: Vec<String> = files
            .iter()
            .map(|p| p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string())
            .collect();
        assert_eq!(names, ["Logo.png", "Logo@2x.png", "Daire.svg"]);
        let _ = std::fs::remove_dir_all(&dir);
        run(&mut d, r#"[{"op": "delete_slice", "slice": "Logo"}]"#);
        assert_eq!(d.slices.len(), 1);
    }

    #[test]
    fn json_roundtrip_and_layer_ops() {
        let mut d = ImageDoc::new("t", 64, 48, Some([255, 255, 255, 255]));
        let out = run(
            &mut d,
            r#"[
                {"op": "new_layer", "name": "Boya"},
                {"op": "select_rect", "x": 0, "y": 0, "w": 32, "h": 48},
                {"op": "fill", "color": [255, 0, 0, 255]},
                {"op": "select_none"},
                {"op": "add_text", "text": "Merhaba", "x": 4, "y": 4, "font_size": 12},
                {"op": "set_layer", "layer": "Boya", "patch": {"opacity": 0.5, "blend": "multiply"}},
                {"op": "adjust", "layer": "Boya", "adjustment": {"type": "invert"}},
                {"op": "filter", "layer": "Boya", "filter": {"type": "gaussian_blur", "radius": 1.0}}
            ]"#,
        );
        assert_eq!(out.len(), 8);
        assert_eq!(d.layer_count(), 3);
        let boya = resolve_layer(&d, Some("Boya")).expect("Boya");
        let l = d.layer(boya).expect("katman");
        assert_eq!(l.blend, BlendMode::Multiply);
        // Kırmızı → ters çevrilmiş camgöbeği; sağ yarı saydam kaldı
        assert_eq!(l.pixels().map(|p| p.get(5, 20)), Some([0, 255, 255, 255]));
        assert_eq!(l.pixels().map(|p| p.get(60, 20)[3]), Some(0));
        // Etkin katman metin; piksel işlemi hata verir ve belge değişmez
        let before = d.clone();
        let err =
            apply_all(&mut d, &[ImageCommand::Fill { color: [0; 4], opacity: None, layer: None }]);
        assert!(err.is_err());
        assert_eq!(d, before);
    }

    #[test]
    fn group_merge_and_flatten() {
        let mut d = ImageDoc::new("t", 16, 16, Some([0, 0, 0, 255]));
        run(
            &mut d,
            r#"[
                {"op": "new_layer", "name": "A", "fill": [255, 0, 0, 255]},
                {"op": "new_layer", "name": "B"},
                {"op": "group_layers", "layers": ["A", "B"], "name": "G"},
                {"op": "ungroup", "layer": "G"},
                {"op": "select_layer", "layer": "A"},
                {"op": "merge_down"}
            ]"#,
        );
        assert_eq!(d.layer_count(), 2);
        let bg = d.layers[0].pixels().expect("piksel");
        assert_eq!(bg.get(3, 3), [255, 0, 0, 255]);
        run(&mut d, r#"[{"op": "flatten"}]"#);
        assert_eq!(d.layer_count(), 1);
    }

    #[test]
    fn rotate_crop_resize_keep_text_positions() {
        let mut d = ImageDoc::new("t", 100, 50, None);
        run(
            &mut d,
            r#"[
                {"op": "add_fill", "fill": {"type": "gradient", "kind": "linear", "from": [0, 0], "to": [100, 0], "start": [0,0,0,255], "end": [255,255,255,255]}},
                {"op": "rotate", "quarters": 1},
                {"op": "resize_canvas", "width": 60, "height": 120, "anchor": "top_left"},
                {"op": "crop", "x": 0, "y": 10, "w": 50, "h": 80},
                {"op": "resize_image", "width": 25, "height": 40}
            ]"#,
        );
        assert_eq!((d.width, d.height), (25, 40));
        let Some(LayerKind::Fill(Fill::Gradient { from, to, .. })) =
            d.active_layer().map(|l| &l.kind)
        else {
            panic!("dolgu");
        };
        // (0,0) → döndür (50,0) → kırp (50,-10) → ölçek (25,-5)
        assert!((from.0 - 25.0).abs() < 0.01 && (from.1 + 5.0).abs() < 0.01, "{from:?}");
        assert!((to.0 - 25.0).abs() < 0.01 && (to.1 - 45.0).abs() < 0.01, "{to:?}");
    }

    #[test]
    fn stroke_and_bucket_fill() {
        let mut d = ImageDoc::new("t", 64, 64, Some([255, 255, 255, 255]));
        run(
            &mut d,
            r#"[
                {"op": "stroke_path", "points": [[0, 32], [64, 32]], "brush": {"size": 6, "hardness": 1.0, "color": [0, 0, 0, 255]}},
                {"op": "bucket_fill", "x": 5, "y": 5, "color": [0, 0, 255, 255], "tolerance": 10}
            ]"#,
        );
        let p = d.layers[0].pixels().expect("piksel");
        assert_eq!(p.get(5, 5), [0, 0, 255, 255]);
        assert_eq!(p.get(5, 60), [255, 255, 255, 255]);
        assert_eq!(p.get(10, 32), [0, 0, 0, 255]);
    }
}
