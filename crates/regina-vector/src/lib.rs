//! # regina-vector
//!
//! Vektör katmanlarının modeli (Faz 12). Vektör içerik ayrı bir belge türü değil, görsel
//! belgesinin (`.rimage`) bir katman türüdür: piksel ve vektör aynı belgede yaşar (Affinity
//! "persona" mantığı, K2'deki üç uzantı korunur).
//!
//! - Bir [`VectorLayer`] alttan üste sıralı [`Shape`] listesidir.
//! - Şekil geometrisi parametrik ([`Geometry::Rect`], [`Geometry::Ellipse`], çokgen, yıldız,
//!   çizgi) ya da düğümlü yoldur ([`Geometry::Path`]); her şekil bir afin dönüşüm taşır.
//! - Görünüm: birden çok dolgu ve çizgi (düz renk, doğrusal / dairesel degrade), kesikli
//!   çizgi, uçlar, birleşimler, ok uçları, şekil opaklığı.
//! - Çizim [`render`] ile `vello_cpu` üzerinden yapılır (K3, `docs/adr/0002-vektor-cizici.md`).
//! - Bütün düzenlemeler serileşebilir [`command::VectorCommand`] komutlarıdır (K12).
//!
//! Koordinatlar tuval pikselidir (y aşağı), renkler düz alfa sRGB `[r, g, b, a]`.

pub mod boolean;
pub mod command;
pub mod geom;
pub mod pdf;
pub mod render;
pub mod svg;

pub use kurbo;
use kurbo::{Affine, BezPath, Point};
use serde::{Deserialize, Serialize};

/// Düz alfa sRGB renk.
pub type Rgba = [u8; 4];

/// Şekil kimliği.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShapeId(pub uuid::Uuid);

impl ShapeId {
    pub fn new() -> Self {
        ShapeId(uuid::Uuid::new_v4())
    }
}

impl Default for ShapeId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for ShapeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn yes() -> bool {
    true
}

fn one() -> f32 {
    1.0
}

/// Yol düğümü: bağlantı noktası ve (varsa) giriş / çıkış tutamakları, mutlak koordinatlarla.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub p: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h_in: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h_out: Option<[f64; 2]>,
    /// Düzgün düğüm: bir tutamak taşınınca diğeri karşı yönde hizalı kalır.
    #[serde(default, skip_serializing_if = "is_false")]
    pub smooth: bool,
}

impl Node {
    pub fn corner(x: f64, y: f64) -> Self {
        Node { p: [x, y], h_in: None, h_out: None, smooth: false }
    }

    pub fn point(&self) -> Point {
        Point::new(self.p[0], self.p[1])
    }
}

/// Alt yol: açık ya da kapalı düğüm dizisi.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subpath {
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub closed: bool,
}

/// Şekil geometrisi (şeklin yerel koordinatlarında; [`Shape::transform`] sonra uygulanır).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Geometry {
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        /// Köşe yarıçapı.
        #[serde(default)]
        radius: f64,
    },
    Ellipse {
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
    },
    /// Düzgün çokgen (`radius` köşe yarıçapı, `rotation` derece; 0 = üstte bir köşe).
    Polygon {
        cx: f64,
        cy: f64,
        radius: f64,
        sides: u32,
        #[serde(default)]
        rotation: f64,
    },
    /// Yıldız: `points` uç, dış ve iç yarıçap.
    Star {
        cx: f64,
        cy: f64,
        outer: f64,
        inner: f64,
        points: u32,
        #[serde(default)]
        rotation: f64,
    },
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    Path {
        subpaths: Vec<Subpath>,
    },
}

/// Degrade durağı.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    /// 0..1
    pub offset: f32,
    pub color: Rgba,
}

/// Boya (şeklin yerel koordinatlarında).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Paint {
    Solid { color: Rgba },
    Linear { from: [f64; 2], to: [f64; 2], stops: Vec<Stop> },
    Radial { center: [f64; 2], radius: f64, stops: Vec<Stop> },
}

impl Paint {
    pub fn solid(color: Rgba) -> Self {
        Paint::Solid { color }
    }

    /// Arayüz ve küçük önizlemeler için temsilî renk.
    pub fn main_color(&self) -> Rgba {
        match self {
            Paint::Solid { color } => *color,
            Paint::Linear { stops, .. } | Paint::Radial { stops, .. } => {
                stops.first().map(|s| s.color).unwrap_or([0, 0, 0, 255])
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FillStyle {
    pub paint: Paint,
    #[serde(default = "one")]
    pub opacity: f32,
    #[serde(default)]
    pub rule: FillRule,
    #[serde(default = "yes")]
    pub enabled: bool,
}

impl FillStyle {
    pub fn solid(color: Rgba) -> Self {
        FillStyle {
            paint: Paint::solid(color),
            opacity: 1.0,
            rule: FillRule::NonZero,
            enabled: true,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Join {
    #[default]
    Miter,
    Round,
    Bevel,
}

/// Açık yolların uçlarına eklenen ok başları.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrow {
    #[default]
    None,
    /// Dolu üçgen.
    Triangle,
    /// Açık ok (iki çizgi).
    Open,
    Circle,
    Square,
    /// Dik çizgi.
    Bar,
}

impl Arrow {
    pub const ALL: [Arrow; 6] =
        [Arrow::None, Arrow::Triangle, Arrow::Open, Arrow::Circle, Arrow::Square, Arrow::Bar];
}

fn default_miter() -> f64 {
    4.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StrokeStyle {
    pub paint: Paint,
    pub width: f64,
    #[serde(default = "one")]
    pub opacity: f32,
    #[serde(default)]
    pub cap: Cap,
    #[serde(default)]
    pub join: Join,
    #[serde(default = "default_miter")]
    pub miter: f64,
    /// Kesikli çizgi deseni (çizgi, boşluk, …; piksel). Boş = düz.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dash: Vec<f64>,
    #[serde(default)]
    pub dash_offset: f64,
    #[serde(default, skip_serializing_if = "is_none_arrow")]
    pub start_arrow: Arrow,
    #[serde(default, skip_serializing_if = "is_none_arrow")]
    pub end_arrow: Arrow,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn is_none_arrow(a: &Arrow) -> bool {
    *a == Arrow::None
}

impl StrokeStyle {
    pub fn solid(color: Rgba, width: f64) -> Self {
        StrokeStyle {
            paint: Paint::solid(color),
            width,
            opacity: 1.0,
            cap: Cap::Butt,
            join: Join::Miter,
            miter: 4.0,
            dash: Vec::new(),
            dash_offset: 0.0,
            start_arrow: Arrow::None,
            end_arrow: Arrow::None,
            enabled: true,
        }
    }
}

const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn identity() -> [f64; 6] {
    IDENTITY
}

fn is_identity(t: &[f64; 6]) -> bool {
    *t == IDENTITY
}

/// Vektör şekli.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub id: ShapeId,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    pub geometry: Geometry,
    /// Afin dönüşüm `[a, b, c, d, e, f]`: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
    #[serde(default = "identity", skip_serializing_if = "is_identity")]
    pub transform: [f64; 6],
    /// Alttan üste.
    #[serde(default)]
    pub fills: Vec<FillStyle>,
    /// Alttan üste (dolguların üstünde).
    #[serde(default)]
    pub strokes: Vec<StrokeStyle>,
    #[serde(default = "one")]
    pub opacity: f32,
}

impl Shape {
    pub fn new(name: impl Into<String>, geometry: Geometry) -> Self {
        Shape {
            id: ShapeId::new(),
            name: name.into(),
            visible: true,
            locked: false,
            geometry,
            transform: IDENTITY,
            fills: Vec::new(),
            strokes: Vec::new(),
            opacity: 1.0,
        }
    }

    pub fn with_fill(mut self, color: Rgba) -> Self {
        self.fills.push(FillStyle::solid(color));
        self
    }

    pub fn with_stroke(mut self, color: Rgba, width: f64) -> Self {
        self.strokes.push(StrokeStyle::solid(color, width));
        self
    }

    pub fn affine(&self) -> Affine {
        Affine::new(self.transform)
    }

    pub fn set_affine(&mut self, a: Affine) {
        self.transform = a.as_coeffs();
    }

    /// Dönüşüm uygulanmış yol (tuval koordinatları).
    pub fn path(&self) -> BezPath {
        let mut p = self.geometry.to_path();
        if !is_identity(&self.transform) {
            p.apply_affine(self.affine());
        }
        p
    }

    /// Şekil türünün okunur adı.
    pub fn kind_label(&self) -> &'static str {
        self.geometry.label()
    }
}

/// Vektör katmanı: alttan üste şekiller.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VectorLayer {
    pub shapes: Vec<Shape>,
}

impl VectorLayer {
    pub fn shape(&self, id: ShapeId) -> Option<&Shape> {
        self.shapes.iter().find(|s| s.id == id)
    }

    pub fn shape_mut(&mut self, id: ShapeId) -> Option<&mut Shape> {
        self.shapes.iter_mut().find(|s| s.id == id)
    }

    pub fn index_of(&self, id: ShapeId) -> Option<usize> {
        self.shapes.iter().position(|s| s.id == id)
    }

    /// Belgede kullanılmayan bir şekil adı ("Dikdörtgen 2").
    pub fn next_name(&self, base: &str) -> String {
        (1..)
            .map(|n| format!("{base} {n}"))
            .find(|n| !self.shapes.iter().any(|s| &s.name == n))
            .unwrap_or_else(|| base.to_string())
    }

    /// Şekil göstergesi: kimlik (UUID), ad (büyük / küçük harf duyarsız) ya da 1'den başlayan
    /// sıra numarası (alttan).
    pub fn resolve(&self, spec: &str) -> Result<ShapeId, String> {
        let s = spec.trim();
        if let Ok(u) = uuid::Uuid::parse_str(s) {
            if self.shapes.iter().any(|x| x.id.0 == u) {
                return Ok(ShapeId(u));
            }
        }
        if let Some(x) = self.shapes.iter().find(|x| x.name.eq_ignore_ascii_case(s)) {
            return Ok(x.id);
        }
        if let Ok(n) = s.parse::<usize>() {
            if n >= 1 && n <= self.shapes.len() {
                return Ok(self.shapes[n - 1].id);
            }
        }
        Err(format!("şekil bulunamadı: {spec}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip_and_resolve() {
        let mut l = VectorLayer::default();
        l.shapes.push(
            Shape::new("Kutu", Geometry::Rect { x: 1.0, y: 2.0, w: 30.0, h: 20.0, radius: 4.0 })
                .with_fill([255, 0, 0, 255])
                .with_stroke([0, 0, 0, 255], 2.0),
        );
        l.shapes.push(Shape::new(
            "Yol",
            Geometry::Path {
                subpaths: vec![Subpath {
                    nodes: vec![Node::corner(0.0, 0.0), Node::corner(10.0, 0.0)],
                    closed: false,
                }],
            },
        ));
        let json = serde_json::to_string(&l).expect("json");
        let back: VectorLayer = serde_json::from_str(&json).expect("geri");
        assert_eq!(back, l);
        assert_eq!(l.resolve("kutu").expect("ad"), l.shapes[0].id);
        assert_eq!(l.resolve("2").expect("sıra"), l.shapes[1].id);
        assert!(l.resolve("yok").is_err());
        assert_eq!(l.next_name("Kutu"), "Kutu 1");
    }
}
