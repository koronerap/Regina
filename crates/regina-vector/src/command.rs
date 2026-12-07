//! Vektör katmanı komutları (K12). Görsel belgesinde `{"op": "vector", "layer": …, "commands":
//! […]}` içinde çalışırlar; arayüz, komut satırı ve ajanlar aynı komutları kullanır.
//!
//! Şekil göstergesi: kimlik (UUID), ad ya da 1'den başlayan sıra numarası (alttan).

use crate::boolean::{BoolOp, combine};
use crate::geom::{outline_stroke, path_to_subpaths, union_bounds};
use crate::{
    FillRule, FillStyle, Geometry, Paint, Rgba, Shape, ShapeId, StrokeStyle, Subpath, VectorLayer,
};
use kurbo::{Affine, Point, Rect, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn one() -> f64 {
    1.0
}

/// Şekil özellik yaması (verilmeyen alanlar değişmez).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShapePatch {
    pub name: Option<String>,
    pub visible: Option<bool>,
    pub locked: Option<bool>,
    pub opacity: Option<f32>,
    pub geometry: Option<Geometry>,
    pub transform: Option<[f64; 6]>,
    pub fills: Option<Vec<FillStyle>>,
    pub strokes: Option<Vec<StrokeStyle>>,
    /// Kısayol: tek düz renk dolgu (alfa 0 = dolguyu kaldır).
    pub fill: Option<Rgba>,
    /// Kısayol: tek düz renk çizgi (alfa 0 = çizgiyi kaldır).
    pub stroke: Option<Rgba>,
    /// Kısayol: bütün çizgilerin kalınlığı.
    pub stroke_width: Option<f64>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrange {
    /// En üste.
    Front,
    /// En alta.
    Back,
    /// Bir üste.
    Forward,
    /// Bir alta.
    Backward,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    /// Yatayda ortala.
    Center,
    Right,
    Top,
    /// Dikeyde ortala.
    Middle,
    Bottom,
}

impl Align {
    pub const ALL: [Align; 6] =
        [Align::Left, Align::Center, Align::Right, Align::Top, Align::Middle, Align::Bottom];

    pub fn label(self) -> &'static str {
        match self {
            Align::Left => "Sola hizala",
            Align::Center => "Yatayda ortala",
            Align::Right => "Sağa hizala",
            Align::Top => "Üste hizala",
            Align::Middle => "Dikeyde ortala",
            Align::Bottom => "Alta hizala",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlignTo {
    /// Seçimin sınırlarına (tek şekilde tuvale).
    #[default]
    Selection,
    Canvas,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum VectorCommand {
    /// Şekil ekler (en üste). `fill` / `stroke` kısayolları ya da tam `fills` / `strokes`.
    AddShape {
        geometry: Geometry,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        fill: Option<Rgba>,
        #[serde(default)]
        stroke: Option<Rgba>,
        #[serde(default)]
        stroke_width: Option<f64>,
        #[serde(default)]
        fills: Option<Vec<FillStyle>>,
        #[serde(default)]
        strokes: Option<Vec<StrokeStyle>>,
        #[serde(default)]
        opacity: Option<f32>,
        #[serde(default)]
        transform: Option<[f64; 6]>,
    },
    SetShape {
        shape: String,
        patch: ShapePatch,
    },
    DeleteShapes {
        shapes: Vec<String>,
    },
    /// Kopyalar (`dx`, `dy` kaydırmayla), kopyalar asılların üstüne gelir.
    DuplicateShapes {
        shapes: Vec<String>,
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
    },
    /// Taşı, ölçekle, döndür. `origin` yoksa şekillerin ortak sınırlarının merkezi.
    TransformShapes {
        shapes: Vec<String>,
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
        #[serde(default = "one")]
        sx: f64,
        #[serde(default = "one")]
        sy: f64,
        /// Derece (saat yönü).
        #[serde(default)]
        rotate: f64,
        #[serde(default)]
        origin: Option<[f64; 2]>,
    },
    /// Yatay ya da dikey çevir (sınırların merkezinde).
    Flip {
        shapes: Vec<String>,
        horizontal: bool,
    },
    Arrange {
        shape: String,
        to: Arrange,
    },
    /// Boole işlemi: şekiller tek bir yola dönüşür; sonuç en alttaki şeklin görünümünü ve
    /// yerini alır. Çıkarmada en alttaki taban şekildir.
    Boolean {
        shapes: Vec<String>,
        mode: BoolOp,
        #[serde(default)]
        name: Option<String>,
    },
    Align {
        shapes: Vec<String>,
        align: Align,
        #[serde(default)]
        to: AlignTo,
    },
    /// Eşit aralıkla dağıt (en az üç şekil).
    Distribute {
        shapes: Vec<String>,
        axis: Axis,
    },
    /// Parametrik şekilleri düğümlü yola dönüştürür (dönüşüm geometriye işlenir).
    ConvertToPath {
        shapes: Vec<String>,
    },
    /// Çizgileri dolgu şekline çevirir (çizgi rengi dolgu olur).
    OutlineStroke {
        shapes: Vec<String>,
    },
    /// Düğüm düzenleme: yolun alt yollarını değiştirir (şekil yola dönüşür; tuval
    /// koordinatları).
    SetNodes {
        shape: String,
        subpaths: Vec<Subpath>,
    },
}

impl VectorCommand {
    pub fn label(&self) -> &'static str {
        use VectorCommand as C;
        match self {
            C::AddShape { .. } => "Şekil ekle",
            C::SetShape { .. } => "Şekli düzenle",
            C::DeleteShapes { .. } => "Şekilleri sil",
            C::DuplicateShapes { .. } => "Şekilleri çoğalt",
            C::TransformShapes { .. } => "Şekilleri dönüştür",
            C::Flip { .. } => "Çevir",
            C::Arrange { .. } => "Şekil sırası",
            C::Boolean { mode, .. } => mode.label(),
            C::Align { .. } => "Hizala",
            C::Distribute { .. } => "Dağıt",
            C::ConvertToPath { .. } => "Yola dönüştür",
            C::OutlineStroke { .. } => "Çizgiyi dış hatta çevir",
            C::SetNodes { .. } => "Düğümleri düzenle",
        }
    }
}

/// Bütün komut etiketleri (çeviri testi için; boole etiketleri `BoolOp::label`).
pub const LABELS: &[&str] = &[
    "Şekil ekle",
    "Şekli düzenle",
    "Şekilleri sil",
    "Şekilleri çoğalt",
    "Şekilleri dönüştür",
    "Çevir",
    "Şekil sırası",
    "Hizala",
    "Dağıt",
    "Yola dönüştür",
    "Çizgiyi dış hatta çevir",
    "Düğümleri düzenle",
];

/// Komut bağlamı.
#[derive(Copy, Clone, Debug)]
pub struct Ctx {
    /// Tuval boyutu (hizalama için).
    pub canvas: (f64, f64),
}

fn resolve_all(layer: &VectorLayer, specs: &[String]) -> Result<Vec<ShapeId>, String> {
    if specs.is_empty() {
        return Err("şekil verilmedi".into());
    }
    let mut out = Vec::new();
    for s in specs {
        let id = layer.resolve(s)?;
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

fn unlocked(layer: &VectorLayer, ids: &[ShapeId]) -> Result<(), String> {
    for id in ids {
        if layer.shape(*id).is_some_and(|s| s.locked) {
            let name = layer.shape(*id).map(|s| s.name.clone()).unwrap_or_default();
            return Err(format!("şekil kilitli: {name}"));
        }
    }
    Ok(())
}

/// Boyaya afin uygular (degrade noktaları).
pub fn transform_paint(p: &mut Paint, a: Affine) {
    match p {
        Paint::Solid { .. } => {}
        Paint::Linear { from, to, .. } => {
            let f = a * Point::new(from[0], from[1]);
            let t = a * Point::new(to[0], to[1]);
            *from = [f.x, f.y];
            *to = [t.x, t.y];
        }
        Paint::Radial { center, radius, .. } => {
            let c = a * Point::new(center[0], center[1]);
            *center = [c.x, c.y];
            *radius *= crate::geom::affine_scale(a);
        }
    }
}

/// Şekle tuval uzayında afin uygular: mümkünse geometriye işler (dikdörtgen dikdörtgen
/// kalır, çizgi kalınlığı değişmez), değilse dönüşüme ekler.
pub fn apply_affine(s: &mut Shape, m: Affine) {
    let c = m.as_coeffs();
    let axis_aligned = c[1].abs() < 1e-12 && c[2].abs() < 1e-12;
    let identity = s.transform == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let bakeable = identity
        && (axis_aligned || matches!(s.geometry, Geometry::Path { .. } | Geometry::Line { .. }));
    if bakeable {
        s.geometry = s.geometry.transformed(m);
        for f in &mut s.fills {
            transform_paint(&mut f.paint, m);
        }
        for st in &mut s.strokes {
            transform_paint(&mut st.paint, m);
        }
    } else {
        s.set_affine(m * s.affine());
    }
}

fn bounds_of(layer: &VectorLayer, ids: &[ShapeId]) -> Option<Rect> {
    union_bounds(ids.iter().filter_map(|id| layer.shape(*id)))
}

/// Geometriyi dönüşümüyle birlikte tuval koordinatlarında düğümlü yola çevirir.
fn baked_path(s: &Shape) -> Vec<Subpath> {
    path_to_subpaths(&s.path())
}

pub fn apply(layer: &mut VectorLayer, cmd: &VectorCommand, ctx: &Ctx) -> Result<Value, String> {
    use VectorCommand as C;
    match cmd {
        C::AddShape {
            geometry,
            name,
            fill,
            stroke,
            stroke_width,
            fills,
            strokes,
            opacity,
            transform,
        } => {
            let base = name.clone().unwrap_or_else(|| layer.next_name(geometry.label()));
            let mut s = Shape::new(base, geometry.clone());
            if let Some(f) = fills {
                s.fills = f.clone();
            } else if let Some(c) = fill {
                s.fills.push(FillStyle::solid(*c));
            }
            if let Some(st) = strokes {
                s.strokes = st.clone();
            } else if stroke.is_some() || stroke_width.is_some() {
                s.strokes.push(StrokeStyle::solid(
                    stroke.unwrap_or([0, 0, 0, 255]),
                    stroke_width.unwrap_or(2.0).max(0.0),
                ));
            }
            if s.fills.is_empty() && s.strokes.is_empty() {
                // Görünmez şekil eklemek yerine varsayılan: siyah çizgi (çizgi) / gri dolgu.
                if matches!(geometry, Geometry::Line { .. }) {
                    s.strokes.push(StrokeStyle::solid([0, 0, 0, 255], 2.0));
                } else {
                    s.fills.push(FillStyle::solid([128, 128, 128, 255]));
                }
            }
            if let Some(o) = opacity {
                s.opacity = o.clamp(0.0, 1.0);
            }
            if let Some(t) = transform {
                s.transform = *t;
            }
            let id = s.id;
            layer.shapes.push(s);
            Ok(json!({ "shape": id.to_string() }))
        }
        C::SetShape { shape, patch } => {
            let id = layer.resolve(shape)?;
            let s = layer.shape_mut(id).ok_or("şekil yok")?;
            if s.locked
                && patch.locked != Some(false)
                && (patch.geometry.is_some() || patch.transform.is_some())
            {
                return Err(format!("şekil kilitli: {}", s.name));
            }
            if let Some(v) = &patch.name {
                s.name = v.clone();
            }
            if let Some(v) = patch.visible {
                s.visible = v;
            }
            if let Some(v) = patch.locked {
                s.locked = v;
            }
            if let Some(v) = patch.opacity {
                s.opacity = v.clamp(0.0, 1.0);
            }
            if let Some(v) = &patch.geometry {
                s.geometry = v.clone();
            }
            if let Some(v) = patch.transform {
                s.transform = v;
            }
            if let Some(v) = &patch.fills {
                s.fills = v.clone();
            }
            if let Some(v) = &patch.strokes {
                s.strokes = v.clone();
            }
            if let Some(c) = patch.fill {
                if c[3] == 0 {
                    s.fills.clear();
                } else if let Some(f) = s.fills.first_mut() {
                    f.paint = Paint::solid(c);
                    f.enabled = true;
                } else {
                    s.fills.push(FillStyle::solid(c));
                }
            }
            if let Some(c) = patch.stroke {
                if c[3] == 0 {
                    s.strokes.clear();
                } else if let Some(st) = s.strokes.first_mut() {
                    st.paint = Paint::solid(c);
                    st.enabled = true;
                } else {
                    s.strokes.push(StrokeStyle::solid(c, patch.stroke_width.unwrap_or(2.0)));
                }
            }
            if let Some(w) = patch.stroke_width {
                for st in &mut s.strokes {
                    st.width = w.max(0.0);
                }
            }
            Ok(Value::Null)
        }
        C::DeleteShapes { shapes } => {
            let ids = resolve_all(layer, shapes)?;
            unlocked(layer, &ids)?;
            layer.shapes.retain(|s| !ids.contains(&s.id));
            Ok(json!({ "deleted": ids.len() }))
        }
        C::DuplicateShapes { shapes, dx, dy } => {
            let ids = resolve_all(layer, shapes)?;
            let mut new_ids = Vec::new();
            let mut copies = Vec::new();
            for s in layer.shapes.iter().filter(|s| ids.contains(&s.id)) {
                let mut c = s.clone();
                c.id = ShapeId::new();
                c.locked = false;
                apply_affine(&mut c, Affine::translate((*dx, *dy)));
                new_ids.push(c.id.to_string());
                copies.push(c);
            }
            for c in copies {
                let name = layer.next_name(&c.name);
                layer.shapes.push(Shape { name, ..c });
            }
            Ok(json!({ "shapes": new_ids }))
        }
        C::TransformShapes { shapes, dx, dy, sx, sy, rotate, origin } => {
            let ids = resolve_all(layer, shapes)?;
            unlocked(layer, &ids)?;
            if !(sx.is_finite() && sy.is_finite()) || sx.abs() < 1e-6 || sy.abs() < 1e-6 {
                return Err("geçersiz ölçek".into());
            }
            let o = match origin {
                Some(o) => Point::new(o[0], o[1]),
                None => bounds_of(layer, &ids).map(|r| r.center()).unwrap_or(Point::ZERO),
            };
            let m = Affine::translate((*dx, *dy))
                * Affine::translate(o.to_vec2())
                * Affine::rotate(rotate.to_radians())
                * Affine::scale_non_uniform(*sx, *sy)
                * Affine::translate(-o.to_vec2());
            for id in &ids {
                if let Some(s) = layer.shape_mut(*id) {
                    apply_affine(s, m);
                }
            }
            Ok(Value::Null)
        }
        C::Flip { shapes, horizontal } => {
            let ids = resolve_all(layer, shapes)?;
            unlocked(layer, &ids)?;
            let c = bounds_of(layer, &ids).map(|r| r.center()).unwrap_or(Point::ZERO);
            let (fx, fy) = if *horizontal { (-1.0, 1.0) } else { (1.0, -1.0) };
            let m = Affine::translate(c.to_vec2())
                * Affine::scale_non_uniform(fx, fy)
                * Affine::translate(-c.to_vec2());
            for id in &ids {
                if let Some(s) = layer.shape_mut(*id) {
                    apply_affine(s, m);
                }
            }
            Ok(Value::Null)
        }
        C::Arrange { shape, to } => {
            let id = layer.resolve(shape)?;
            let i = layer.index_of(id).ok_or("şekil yok")?;
            let n = layer.shapes.len();
            let j = match to {
                Arrange::Front => n - 1,
                Arrange::Back => 0,
                Arrange::Forward => (i + 1).min(n - 1),
                Arrange::Backward => i.saturating_sub(1),
            };
            let s = layer.shapes.remove(i);
            layer.shapes.insert(j, s);
            Ok(json!({ "index": j }))
        }
        C::Boolean { shapes, mode, name } => {
            let ids = resolve_all(layer, shapes)?;
            unlocked(layer, &ids)?;
            if ids.len() < 2 {
                return Err("boole işlemi için en az iki şekil gerekli".into());
            }
            // Z sırasına göre (alttan üste).
            let mut ordered: Vec<(usize, ShapeId)> =
                ids.iter().filter_map(|id| layer.index_of(*id).map(|i| (i, *id))).collect();
            ordered.sort_by_key(|(i, _)| *i);
            let paths: Vec<_> =
                ordered.iter().filter_map(|(_, id)| layer.shape(*id).map(|s| s.path())).collect();
            let result = combine(&paths, *mode)?;
            let base_index = ordered[0].0;
            let base = layer.shape(ordered[0].1).cloned().ok_or("şekil yok")?;
            let mut s = Shape {
                id: ShapeId::new(),
                name: name.clone().unwrap_or_else(|| base.name.clone()),
                geometry: Geometry::Path { subpaths: path_to_subpaths(&result) },
                transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                ..base.clone()
            };
            // Görünüm tabandan gelir; degradeler tuval uzayına taşınır.
            let a = base.affine();
            for f in &mut s.fills {
                transform_paint(&mut f.paint, a);
                f.rule = FillRule::EvenOdd;
            }
            for st in &mut s.strokes {
                transform_paint(&mut st.paint, a);
            }
            if s.fills.is_empty() {
                s.fills.push(FillStyle {
                    rule: FillRule::EvenOdd,
                    ..FillStyle::solid([128, 128, 128, 255])
                });
            }
            let new_id = s.id;
            layer.shapes.retain(|x| !ids.contains(&x.id));
            let at = base_index.min(layer.shapes.len());
            layer.shapes.insert(at, s);
            Ok(json!({ "shape": new_id.to_string() }))
        }
        C::Align { shapes, align, to } => {
            let ids = resolve_all(layer, shapes)?;
            unlocked(layer, &ids)?;
            let target = match (to, ids.len()) {
                (AlignTo::Canvas, _) | (_, 1) => Rect::new(0.0, 0.0, ctx.canvas.0, ctx.canvas.1),
                _ => bounds_of(layer, &ids).ok_or("şekil yok")?,
            };
            for id in &ids {
                let Some(s) = layer.shape_mut(*id) else { continue };
                let b = s.bounds();
                let d = match align {
                    Align::Left => Vec2::new(target.x0 - b.x0, 0.0),
                    Align::Center => Vec2::new(target.center().x - b.center().x, 0.0),
                    Align::Right => Vec2::new(target.x1 - b.x1, 0.0),
                    Align::Top => Vec2::new(0.0, target.y0 - b.y0),
                    Align::Middle => Vec2::new(0.0, target.center().y - b.center().y),
                    Align::Bottom => Vec2::new(0.0, target.y1 - b.y1),
                };
                apply_affine(s, Affine::translate(d));
            }
            Ok(Value::Null)
        }
        C::Distribute { shapes, axis } => {
            let ids = resolve_all(layer, shapes)?;
            unlocked(layer, &ids)?;
            if ids.len() < 3 {
                return Err("dağıtmak için en az üç şekil gerekli".into());
            }
            let mut items: Vec<(ShapeId, Rect)> =
                ids.iter().filter_map(|id| layer.shape(*id).map(|s| (*id, s.bounds()))).collect();
            let horizontal = *axis == Axis::Horizontal;
            items.sort_by(|a, b| {
                let (ka, kb) = if horizontal { (a.1.x0, b.1.x0) } else { (a.1.y0, b.1.y0) };
                ka.total_cmp(&kb)
            });
            let (start, end) = if horizontal {
                (items[0].1.x0, items.iter().map(|i| i.1.x1).fold(f64::MIN, f64::max))
            } else {
                (items[0].1.y0, items.iter().map(|i| i.1.y1).fold(f64::MIN, f64::max))
            };
            let total: f64 =
                items.iter().map(|i| if horizontal { i.1.width() } else { i.1.height() }).sum();
            let gap = (end - start - total) / (items.len() - 1) as f64;
            let mut pos = start;
            for (id, r) in &items {
                let d = if horizontal {
                    Vec2::new(pos - r.x0, 0.0)
                } else {
                    Vec2::new(0.0, pos - r.y0)
                };
                pos += (if horizontal { r.width() } else { r.height() }) + gap;
                if let Some(s) = layer.shape_mut(*id) {
                    apply_affine(s, Affine::translate(d));
                }
            }
            Ok(Value::Null)
        }
        C::ConvertToPath { shapes } => {
            let ids = resolve_all(layer, shapes)?;
            unlocked(layer, &ids)?;
            for id in &ids {
                if let Some(s) = layer.shape_mut(*id) {
                    let a = s.affine();
                    let subs = baked_path(s);
                    for f in &mut s.fills {
                        transform_paint(&mut f.paint, a);
                    }
                    for st in &mut s.strokes {
                        transform_paint(&mut st.paint, a);
                        st.width *= crate::geom::affine_scale(a);
                    }
                    s.geometry = Geometry::Path { subpaths: subs };
                    s.transform = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                }
            }
            Ok(Value::Null)
        }
        C::OutlineStroke { shapes } => {
            let ids = resolve_all(layer, shapes)?;
            unlocked(layer, &ids)?;
            let mut created = Vec::new();
            for id in &ids {
                let Some(i) = layer.index_of(*id) else { continue };
                let s = layer.shapes[i].clone();
                let strokes: Vec<StrokeStyle> =
                    s.strokes.iter().filter(|st| st.enabled).cloned().collect();
                if strokes.is_empty() {
                    continue;
                }
                let a = s.affine();
                let mut outs = Vec::new();
                for st in &strokes {
                    let path = outline_stroke(&s, st);
                    let mut paint = st.paint.clone();
                    transform_paint(&mut paint, a);
                    let o = Shape {
                        id: ShapeId::new(),
                        name: format!("{} (çizgi)", s.name),
                        geometry: Geometry::Path { subpaths: path_to_subpaths(&path) },
                        transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                        fills: vec![FillStyle {
                            paint,
                            opacity: st.opacity,
                            rule: FillRule::NonZero,
                            enabled: true,
                        }],
                        strokes: Vec::new(),
                        ..s.clone()
                    };
                    created.push(o.id.to_string());
                    outs.push(o);
                }
                // Asıl şekil yalnız dolguyla kalır (dolgusu yoksa silinir).
                let keep_fill = s.fills.iter().any(|f| f.enabled);
                if keep_fill {
                    layer.shapes[i].strokes.clear();
                    for (k, o) in outs.into_iter().enumerate() {
                        layer.shapes.insert(i + 1 + k, o);
                    }
                } else {
                    layer.shapes.remove(i);
                    for (k, o) in outs.into_iter().enumerate() {
                        layer.shapes.insert(i + k, o);
                    }
                }
            }
            if created.is_empty() {
                return Err("seçili şekillerde çizgi yok".into());
            }
            Ok(json!({ "shapes": created }))
        }
        C::SetNodes { shape, subpaths } => {
            let id = layer.resolve(shape)?;
            unlocked(layer, &[id])?;
            if subpaths.iter().all(|s| s.nodes.is_empty()) {
                return Err("yolda düğüm yok".into());
            }
            for s in subpaths {
                for n in &s.nodes {
                    let ok = n.p.iter().all(|v| v.is_finite())
                        && n.h_in.is_none_or(|h| h.iter().all(|v| v.is_finite()))
                        && n.h_out.is_none_or(|h| h.iter().all(|v| v.is_finite()));
                    if !ok {
                        return Err("geçersiz düğüm koordinatı".into());
                    }
                }
            }
            let s = layer.shape_mut(id).ok_or("şekil yok")?;
            if s.transform != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
                let a = s.affine();
                for f in &mut s.fills {
                    transform_paint(&mut f.paint, a);
                }
                for st in &mut s.strokes {
                    transform_paint(&mut st.paint, a);
                    st.width *= crate::geom::affine_scale(a);
                }
                s.transform = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
            }
            s.geometry = Geometry::Path { subpaths: subpaths.clone() };
            Ok(Value::Null)
        }
    }
}

/// Komut hatası: kaçıncı komutta, neden.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandError {
    pub index: usize,
    pub message: String,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "komut {}: {}", self.index + 1, self.message)
    }
}

/// Komutları sırayla uygular; biri başarısız olursa katman değişmez (hep ya hiç).
pub fn apply_all(
    layer: &mut VectorLayer,
    cmds: &[VectorCommand],
    ctx: &Ctx,
) -> Result<Vec<Value>, CommandError> {
    let mut work = layer.clone();
    let mut out = Vec::with_capacity(cmds.len());
    for (i, c) in cmds.iter().enumerate() {
        out.push(apply(&mut work, c, ctx).map_err(|message| CommandError { index: i, message })?);
    }
    *layer = work;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTX: Ctx = Ctx { canvas: (200.0, 100.0) };

    fn layer_with(cmds: serde_json::Value) -> (VectorLayer, Vec<Value>) {
        let cmds: Vec<VectorCommand> = serde_json::from_value(cmds).expect("komutlar");
        let mut l = VectorLayer::default();
        let r = apply_all(&mut l, &cmds, &CTX).expect("uygulanmalı");
        (l, r)
    }

    #[test]
    fn add_transform_align_distribute() {
        let (mut l, _) = layer_with(json!([
            {"op": "add_shape", "geometry": {"type": "rect", "x": 0, "y": 0, "w": 10, "h": 10}, "fill": [255, 0, 0, 255]},
            {"op": "add_shape", "geometry": {"type": "ellipse", "cx": 50, "cy": 50, "rx": 5, "ry": 5}},
            {"op": "add_shape", "geometry": {"type": "rect", "x": 100, "y": 20, "w": 20, "h": 10}, "name": "Son"}
        ]));
        assert_eq!(l.shapes.len(), 3);
        assert_eq!(l.shapes[0].name, "Dikdörtgen 1");
        assert_eq!(l.shapes[1].fills.len(), 1, "varsayılan dolgu");
        apply_all(
            &mut l,
            &serde_json::from_value::<Vec<VectorCommand>>(json!([
                {"op": "align", "shapes": ["1", "2", "son"], "align": "top"},
                {"op": "distribute", "shapes": ["1", "2", "3"], "axis": "horizontal"},
                {"op": "transform_shapes", "shapes": ["1"], "sx": 2, "sy": 2, "origin": [0, 0]}
            ]))
            .expect("komutlar"),
            &CTX,
        )
        .expect("uygulanmalı");
        for s in &l.shapes[..2] {
            assert!((s.bounds().y0 - 0.0).abs() < 1e-6 || s.bounds().y0 < 1e-6);
        }
        assert_eq!(
            l.shapes[0].geometry,
            Geometry::Rect { x: 0.0, y: 0.0, w: 20.0, h: 20.0, radius: 0.0 }
        );
        // Dağıtma: aralıklar eşit (ölçeklemeden önce 10 | 10 | 20 genişlik, 0..120).
        let c = l.shapes[1].bounds();
        assert!((c.x0 - 50.0).abs() < 1e-6, "{c:?}");
    }

    #[test]
    fn rotate_keeps_rect_and_boolean_replaces() {
        let (mut l, _) = layer_with(json!([
            {"op": "add_shape", "geometry": {"type": "rect", "x": 0, "y": 0, "w": 20, "h": 20}, "fill": [0, 0, 255, 255]},
            {"op": "add_shape", "geometry": {"type": "rect", "x": 10, "y": 0, "w": 20, "h": 20}, "fill": [255, 0, 0, 255]},
            {"op": "transform_shapes", "shapes": ["2"], "rotate": 90}
        ]));
        assert!(matches!(l.shapes[1].geometry, Geometry::Rect { .. }));
        assert_ne!(l.shapes[1].transform, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let r = apply_all(
            &mut l,
            &[VectorCommand::Boolean {
                shapes: vec!["1".into(), "2".into()],
                mode: BoolOp::Union,
                name: None,
            }],
            &CTX,
        )
        .expect("birleşim");
        assert_eq!(l.shapes.len(), 1);
        assert_eq!(l.shapes[0].fills[0].paint, Paint::solid([0, 0, 255, 255]), "tabanın görünümü");
        assert_eq!(r[0]["shape"], l.shapes[0].id.to_string());
        let b = l.shapes[0].bounds();
        assert!((b.width() - 30.0).abs() < 1e-3, "{b:?}");
    }

    #[test]
    fn outline_stroke_and_locked_and_atomic() {
        let (mut l, _) = layer_with(json!([
            {"op": "add_shape", "geometry": {"type": "line", "x1": 0, "y1": 10, "x2": 100, "y2": 10}, "stroke": [0, 0, 0, 255], "stroke_width": 6}
        ]));
        apply_all(&mut l, &[VectorCommand::OutlineStroke { shapes: vec!["1".into()] }], &CTX)
            .expect("dış hat");
        assert_eq!(l.shapes.len(), 1);
        assert!(l.shapes[0].strokes.is_empty());
        let b = l.shapes[0].bounds();
        assert!((b.height() - 6.0).abs() < 0.1, "{b:?}");

        l.shapes[0].locked = true;
        let before = l.clone();
        let err = apply_all(
            &mut l,
            &[
                VectorCommand::SetShape {
                    shape: "1".into(),
                    patch: ShapePatch { opacity: Some(0.5), ..Default::default() },
                },
                VectorCommand::DeleteShapes { shapes: vec!["1".into()] },
            ],
            &CTX,
        )
        .expect_err("kilitli");
        assert_eq!(err.index, 1);
        assert_eq!(l, before, "hep ya hiç");
    }

    #[test]
    fn set_nodes_bakes_transform() {
        let (mut l, _) = layer_with(json!([
            {"op": "add_shape", "geometry": {"type": "ellipse", "cx": 0, "cy": 0, "rx": 10, "ry": 10}, "transform": [2, 0, 0, 2, 50, 50]}
        ]));
        let subs = crate::geom::path_to_subpaths(&l.shapes[0].path());
        apply_all(&mut l, &[VectorCommand::SetNodes { shape: "1".into(), subpaths: subs }], &CTX)
            .expect("düğümler");
        let b = l.shapes[0].bounds();
        assert!((b.x0 - 30.0).abs() < 1e-6 && (b.x1 - 70.0).abs() < 1e-6, "{b:?}");
        assert!(matches!(l.shapes[0].geometry, Geometry::Path { .. }));
    }
}
