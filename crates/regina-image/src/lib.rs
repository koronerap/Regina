//! # regina-image
//!
//! Görsel düzenleyicinin belge modeli (Faz 10). Arayüzden bağımsızdır: komut satırı, ajanlar
//! ve uygulama aynı modeli kullanır.
//!
//! - Katmanlar alttan üste sıralıdır; grup katmanları kendi alt listesini taşır.
//! - Piksel verisi [`regina_raster::Tiled`] döşemelerindedir; belge kopyalamak ucuzdur (döşemeler
//!   `Arc` ile paylaşılır), bu yüzden geri alma geçmişi anlık görüntülerle çalışır.
//! - Metin, dolgu ve vektör katmanları parametriktir; çizimleri [`render::RenderCache`]'te
//!   tutulur. Vektör katmanı [`regina_vector`] şekillerini taşır (piksel + vektör aynı belgede).

pub mod actions;
pub mod command;
pub mod file;
pub mod render;

pub use regina_raster::fx::LayerStyle;
pub use regina_raster::{BlendMode, IRect, Image, Mask, Rgba};
pub use regina_vector::{self as vector, VectorLayer};

use regina_core::TextData;
use regina_raster::adjust::Adjustment;
use regina_raster::fill::GradientKind;
use serde::{Deserialize, Serialize};

/// Katman kimliği.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LayerId(pub uuid::Uuid);

impl LayerId {
    pub fn new() -> Self {
        LayerId(uuid::Uuid::new_v4())
    }
}

impl Default for LayerId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for LayerId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Metin katmanı: videodaki metin stiliyle aynı veri; `x`, `y` metin kutusunun sol-üst köşesi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextLayer {
    pub data: TextData,
    pub x: f32,
    pub y: f32,
}

/// Dolgu katmanı.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Fill {
    Solid { color: Rgba },
    Gradient { kind: GradientKind, from: (f32, f32), to: (f32, f32), start: Rgba, end: Rgba },
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayerKind {
    Pixel(Image),
    Text(Box<TextLayer>),
    Fill(Fill),
    /// Vektör şekilleri.
    Vector(Box<VectorLayer>),
    /// Ayar katmanı: altındaki katmanları yıkıcı olmadan değiştirir.
    Adjustment(Adjustment),
    /// Alt katmanlar (alttan üste).
    Group(Vec<Layer>),
}

impl LayerKind {
    pub fn label(&self) -> &'static str {
        match self {
            LayerKind::Pixel(_) => "Piksel",
            LayerKind::Text(_) => "Metin",
            LayerKind::Fill(_) => "Dolgu",
            LayerKind::Vector(_) => "Vektör",
            LayerKind::Adjustment(_) => "Ayar",
            LayerKind::Group(_) => "Grup",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    /// Kilitli katman düzenlenemez (taşınamaz, boyanamaz).
    pub locked: bool,
    pub opacity: f32,
    pub blend: BlendMode,
    /// Alttaki katmana kırpılır.
    pub clip: bool,
    /// Katman maskesi (255 = görünür).
    pub mask: Option<Mask>,
    pub mask_enabled: bool,
    /// Katman stili (gölge, ışıma, kontur, kaplama, kabartma).
    pub style: LayerStyle,
    pub kind: LayerKind,
}

impl Layer {
    pub fn new(name: impl Into<String>, kind: LayerKind) -> Self {
        Layer {
            id: LayerId::new(),
            name: name.into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            clip: false,
            mask: None,
            mask_enabled: true,
            style: LayerStyle::default(),
            kind,
        }
    }

    pub fn pixel(name: impl Into<String>, img: Image) -> Self {
        Self::new(name, LayerKind::Pixel(img))
    }

    pub fn pixels(&self) -> Option<&Image> {
        match &self.kind {
            LayerKind::Pixel(i) => Some(i),
            _ => None,
        }
    }

    pub fn pixels_mut(&mut self) -> Option<&mut Image> {
        match &mut self.kind {
            LayerKind::Pixel(i) => Some(i),
            _ => None,
        }
    }

    pub fn vector(&self) -> Option<&VectorLayer> {
        match &self.kind {
            LayerKind::Vector(v) => Some(v),
            _ => None,
        }
    }

    pub fn vector_mut(&mut self) -> Option<&mut VectorLayer> {
        match &mut self.kind {
            LayerKind::Vector(v) => Some(v),
            _ => None,
        }
    }

    pub fn children(&self) -> Option<&Vec<Layer>> {
        match &self.kind {
            LayerKind::Group(c) => Some(c),
            _ => None,
        }
    }

    pub fn is_group(&self) -> bool {
        matches!(self.kind, LayerKind::Group(_))
    }
}

/// Dışa aktarma dilimi: tuvalin adlandırılmış bir dikdörtgeni, bir ya da birkaç ölçekte
/// (@1x, @2x…) ve bir biçimde yazılır.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slice {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Ölçekler (1 = @1x). Boşsa yalnız @1x.
    #[serde(default = "default_scales")]
    pub scales: Vec<f32>,
    /// `png`, `jpg`, `webp`, `svg` ya da `pdf`.
    #[serde(default = "default_slice_format")]
    pub format: String,
}

fn default_scales() -> Vec<f32> {
    vec![1.0]
}

fn default_slice_format() -> String {
    "png".into()
}

impl Slice {
    pub fn rect(&self) -> IRect {
        IRect::new(self.x, self.y, self.w, self.h)
    }

    /// Ölçeğin dosya adı eki: 1 → "", 2 → "@2x", 1.5 → "@1.5x".
    pub fn suffix(scale: f32) -> String {
        if (scale - 1.0).abs() < 1e-4 {
            String::new()
        } else if (scale - scale.round()).abs() < 1e-4 {
            format!("@{}x", scale.round() as i32)
        } else {
            format!("@{scale}x")
        }
    }
}

/// Dilim biçimleri.
pub const SLICE_FORMATS: [&str; 5] = ["png", "jpg", "webp", "svg", "pdf"];

/// Cetvel kılavuzu: dikey (`vertical`, `pos` = x) ya da yatay (`pos` = y), belge pikseli.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub vertical: bool,
    pub pos: f32,
}

/// Görsel belgesi.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageDoc {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Alttan üste.
    pub layers: Vec<Layer>,
    pub active: Option<LayerId>,
    /// Seçim maskesi; `None` = seçim yok (her şey).
    pub selection: Option<Mask>,
    /// Baskı çözünürlüğü (piksel / inç).
    pub dpi: f32,
    /// Dışa aktarma dilimleri.
    pub slices: Vec<Slice>,
    /// Cetvel kılavuzları.
    pub guides: Vec<Guide>,
}

/// En büyük tuval kenarı.
pub const MAX_SIDE: u32 = 30_000;

impl ImageDoc {
    /// Boş belge: tek bir "Arka plan" katmanı (`background` verilirse dolu).
    pub fn new(name: impl Into<String>, width: u32, height: u32, background: Option<Rgba>) -> Self {
        let (w, h) = (width.clamp(1, MAX_SIDE), height.clamp(1, MAX_SIDE));
        let img = match background {
            Some(c) => Image::filled(w, h, c),
            None => Image::new(w, h),
        };
        let layer = Layer::pixel("Arka plan", img);
        let active = Some(layer.id);
        ImageDoc {
            name: name.into(),
            width: w,
            height: h,
            layers: vec![layer],
            active,
            selection: None,
            dpi: 72.0,
            slices: Vec::new(),
            guides: Vec::new(),
        }
    }

    /// Tek katmanlı belge (dosyadan açılan görsel).
    pub fn from_image(name: impl Into<String>, img: Image) -> Self {
        let layer = Layer::pixel("Arka plan", img);
        ImageDoc {
            name: name.into(),
            width: layer.pixels().map(|i| i.width()).unwrap_or(1),
            height: layer.pixels().map(|i| i.height()).unwrap_or(1),
            active: Some(layer.id),
            layers: vec![layer],
            selection: None,
            dpi: 72.0,
            slices: Vec::new(),
            guides: Vec::new(),
        }
    }

    /// Dilimi adından ya da 1'den başlayan sırasından bulur.
    pub fn slice_index(&self, spec: &str) -> Result<usize, String> {
        if let Some(i) = self.slices.iter().position(|s| s.name == spec) {
            return Ok(i);
        }
        match spec.parse::<usize>() {
            Ok(n) if n >= 1 && n <= self.slices.len() => Ok(n - 1),
            _ => Err(format!("dilim bulunamadı: {spec}")),
        }
    }

    pub fn bounds(&self) -> IRect {
        IRect::new(0, 0, self.width as i32, self.height as i32)
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        fn find(v: &[Layer], id: LayerId) -> Option<&Layer> {
            for l in v {
                if l.id == id {
                    return Some(l);
                }
                if let LayerKind::Group(c) = &l.kind {
                    if let Some(f) = find(c, id) {
                        return Some(f);
                    }
                }
            }
            None
        }
        find(&self.layers, id)
    }

    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        fn find(v: &mut [Layer], id: LayerId) -> Option<&mut Layer> {
            for l in v {
                if l.id == id {
                    return Some(l);
                }
                if let LayerKind::Group(c) = &mut l.kind {
                    if let Some(f) = find(c, id) {
                        return Some(f);
                    }
                }
            }
            None
        }
        find(&mut self.layers, id)
    }

    pub fn active_layer(&self) -> Option<&Layer> {
        self.active.and_then(|id| self.layer(id))
    }

    pub fn active_layer_mut(&mut self) -> Option<&mut Layer> {
        let id = self.active?;
        self.layer_mut(id)
    }

    /// Katmanın ebeveyni: `Some(None)` kök, `None` bulunamadı.
    pub fn parent_of(&self, id: LayerId) -> Option<Option<LayerId>> {
        fn walk(v: &[Layer], parent: Option<LayerId>, id: LayerId) -> Option<Option<LayerId>> {
            for l in v {
                if l.id == id {
                    return Some(parent);
                }
                if let LayerKind::Group(c) = &l.kind {
                    if let Some(p) = walk(c, Some(l.id), id) {
                        return Some(p);
                    }
                }
            }
            None
        }
        walk(&self.layers, None, id)
    }

    /// Bir ebeveynin alt listesi (`None` = kök).
    pub fn siblings_mut(&mut self, parent: Option<LayerId>) -> Option<&mut Vec<Layer>> {
        match parent {
            None => Some(&mut self.layers),
            Some(p) => match &mut self.layer_mut(p)?.kind {
                LayerKind::Group(c) => Some(c),
                _ => None,
            },
        }
    }

    pub fn siblings(&self, parent: Option<LayerId>) -> Option<&Vec<Layer>> {
        match parent {
            None => Some(&self.layers),
            Some(p) => self.layer(p)?.children(),
        }
    }

    /// Katmanı ağaçtan çıkarır: (katman, ebeveyn, indeks).
    pub fn take(&mut self, id: LayerId) -> Option<(Layer, Option<LayerId>, usize)> {
        let parent = self.parent_of(id)?;
        let sib = self.siblings_mut(parent)?;
        let i = sib.iter().position(|l| l.id == id)?;
        Some((sib.remove(i), parent, i))
    }

    /// Katmanı `parent` altında `index` konumuna ekler (taşan indeks en üste).
    pub fn insert(&mut self, layer: Layer, parent: Option<LayerId>, index: usize) -> bool {
        match self.siblings_mut(parent) {
            Some(sib) => {
                let i = index.min(sib.len());
                sib.insert(i, layer);
                true
            }
            None => false,
        }
    }

    /// Yeni katmanı etkin katmanın üstüne ekler ve etkin yapar.
    pub fn add_above_active(&mut self, layer: Layer) -> LayerId {
        let id = layer.id;
        let place = self.active.and_then(|a| {
            let parent = self.parent_of(a)?;
            let i = self.siblings(parent)?.iter().position(|l| l.id == a)?;
            Some((parent, i + 1))
        });
        let (parent, index) = place.unwrap_or((None, self.layers.len()));
        self.insert(layer, parent, index);
        self.active = Some(id);
        id
    }

    /// Arayüz listesi: üstten alta, (derinlik, katman).
    pub fn flat(&self) -> Vec<(usize, &Layer)> {
        fn walk<'a>(v: &'a [Layer], depth: usize, out: &mut Vec<(usize, &'a Layer)>) {
            for l in v.iter().rev() {
                out.push((depth, l));
                if let LayerKind::Group(c) = &l.kind {
                    walk(c, depth + 1, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.layers, 0, &mut out);
        out
    }

    /// Bütün katmanlar (ağaç sırasıyla) için değiştirici geçiş.
    pub fn for_each_layer_mut(&mut self, f: &mut dyn FnMut(&mut Layer)) {
        fn walk(v: &mut [Layer], f: &mut dyn FnMut(&mut Layer)) {
            for l in v {
                f(l);
                if let LayerKind::Group(c) = &mut l.kind {
                    walk(c, f);
                }
            }
        }
        walk(&mut self.layers, f);
    }

    pub fn layer_count(&self) -> usize {
        self.flat().len()
    }

    /// Belgede kullanılmayan bir katman adı ("Katman 3").
    pub fn next_layer_name(&self, base: &str) -> String {
        let names: Vec<&str> = self.flat().iter().map(|(_, l)| l.name.as_str()).collect();
        (1..)
            .map(|n| format!("{base} {n}"))
            .find(|n| !names.contains(&n.as_str()))
            .unwrap_or_else(|| base.to_string())
    }

    /// Bellek kullanımı (piksel ve maske döşemeleri, paylaşılanlar dahil).
    pub fn memory_bytes(&self) -> usize {
        let mut n = self.selection.as_ref().map(|s| s.memory_bytes()).unwrap_or(0);
        for (_, l) in self.flat() {
            if let Some(p) = l.pixels() {
                n += p.memory_bytes();
            }
            if let Some(m) = &l.mask {
                n += m.memory_bytes();
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_insert_take_and_flat_order() {
        let mut d = ImageDoc::new("t", 64, 64, Some([255, 255, 255, 255]));
        let bg = d.layers[0].id;
        let a = d.add_above_active(Layer::pixel("A", Image::new(64, 64)));
        let g = d.add_above_active(Layer::new("G", LayerKind::Group(vec![])));
        let (la, _, _) = d.take(a).expect("al");
        assert!(d.insert(la, Some(g), 0));
        assert_eq!(d.parent_of(a), Some(Some(g)));
        let flat: Vec<_> = d.flat().iter().map(|(depth, l)| (*depth, l.name.clone())).collect();
        assert_eq!(
            flat,
            vec![(0, "G".to_string()), (1, "A".to_string()), (0, "Arka plan".to_string())]
        );
        assert_eq!(d.parent_of(bg), Some(None));
        assert_eq!(d.next_layer_name("Katman"), "Katman 1");
    }
}
