//! SVG içe aktarma (`usvg`) ve dışa aktarma (kendi yazıcımız).
//!
//! İçe aktarma: yollar, düz renk ve degrade dolgu / çizgiler, kesikli çizgiler, grup opaklığı
//! (şekillere çarpılır), metinler (yazı tipleriyle yola dönüşür). Desen dolgular orta grıye,
//! gömülü görseller ve filtreler atlanır (sayısı raporlanır).

use crate::geom::subpaths_to_path;
use crate::{
    Arrow, Cap, FillRule, FillStyle, Geometry, Join, Paint, Rgba, Shape, Stop, StrokeStyle,
};
use kurbo::{Affine, BezPath, PathEl};
use std::fmt::Write as _;

/// İçe aktarılan SVG.
#[derive(Clone, Debug)]
pub struct SvgImport {
    pub width: f64,
    pub height: f64,
    pub shapes: Vec<Shape>,
    /// Atlanan öğeler (görsel, desen, filtre…).
    pub skipped: usize,
}

fn to_affine(t: usvg::Transform) -> Affine {
    Affine::new([t.sx as f64, t.ky as f64, t.kx as f64, t.sy as f64, t.tx as f64, t.ty as f64])
}

fn to_bez(p: &usvg::tiny_skia_path::Path) -> BezPath {
    use usvg::tiny_skia_path::PathSegment as S;
    let mut b = BezPath::new();
    for s in p.segments() {
        match s {
            S::MoveTo(a) => b.move_to((a.x as f64, a.y as f64)),
            S::LineTo(a) => b.line_to((a.x as f64, a.y as f64)),
            S::QuadTo(c, a) => b.quad_to((c.x as f64, c.y as f64), (a.x as f64, a.y as f64)),
            S::CubicTo(c1, c2, a) => b.curve_to(
                (c1.x as f64, c1.y as f64),
                (c2.x as f64, c2.y as f64),
                (a.x as f64, a.y as f64),
            ),
            S::Close => b.close_path(),
        }
    }
    b
}

fn rgba(c: usvg::Color, opacity: f32) -> Rgba {
    [c.red, c.green, c.blue, (opacity.clamp(0.0, 1.0) * 255.0).round() as u8]
}

fn stops(base: &usvg::BaseGradient) -> Vec<Stop> {
    base.stops()
        .iter()
        .map(|s| Stop { offset: s.offset().get(), color: rgba(s.color(), s.opacity().get()) })
        .collect()
}

/// usvg boyası → bizim boyamız (`skipped` desen sayısını artırır).
fn paint(p: &usvg::Paint, skipped: &mut usize) -> Paint {
    match p {
        usvg::Paint::Color(c) => Paint::solid(rgba(*c, 1.0)),
        usvg::Paint::LinearGradient(g) => {
            let t = to_affine(g.transform());
            let a = t * kurbo::Point::new(g.x1() as f64, g.y1() as f64);
            let b = t * kurbo::Point::new(g.x2() as f64, g.y2() as f64);
            Paint::Linear { from: [a.x, a.y], to: [b.x, b.y], stops: stops(g) }
        }
        usvg::Paint::RadialGradient(g) => {
            let t = to_affine(g.transform());
            let c = t * kurbo::Point::new(g.cx() as f64, g.cy() as f64);
            Paint::Radial {
                center: [c.x, c.y],
                radius: g.r().get() as f64 * crate::geom::affine_scale(t),
                stops: stops(g),
            }
        }
        usvg::Paint::Pattern(_) => {
            *skipped += 1;
            Paint::solid([128, 128, 128, 255])
        }
    }
}

fn walk(g: &usvg::Group, opacity: f32, out: &mut Vec<Shape>, skipped: &mut usize) {
    let op = opacity * g.opacity().get();
    if !g.filters().is_empty() || g.mask().is_some() {
        *skipped += 1;
    }
    for node in g.children() {
        match node {
            usvg::Node::Group(c) => walk(c, op, out, skipped),
            usvg::Node::Path(p) => {
                if !p.is_visible() {
                    continue;
                }
                let mut s = Shape::new(
                    if p.id().is_empty() { "Yol".to_string() } else { p.id().to_string() },
                    Geometry::Path { subpaths: crate::geom::path_to_subpaths(&to_bez(p.data())) },
                );
                s.set_affine(to_affine(p.abs_transform()));
                s.opacity = op;
                if let Some(f) = p.fill() {
                    s.fills.push(FillStyle {
                        paint: paint(f.paint(), skipped),
                        opacity: f.opacity().get(),
                        rule: match f.rule() {
                            usvg::FillRule::NonZero => FillRule::NonZero,
                            usvg::FillRule::EvenOdd => FillRule::EvenOdd,
                        },
                        enabled: true,
                    });
                }
                if let Some(st) = p.stroke() {
                    s.strokes.push(StrokeStyle {
                        paint: paint(st.paint(), skipped),
                        width: st.width().get() as f64,
                        opacity: st.opacity().get(),
                        cap: match st.linecap() {
                            usvg::LineCap::Butt => Cap::Butt,
                            usvg::LineCap::Round => Cap::Round,
                            usvg::LineCap::Square => Cap::Square,
                        },
                        join: match st.linejoin() {
                            usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => Join::Miter,
                            usvg::LineJoin::Round => Join::Round,
                            usvg::LineJoin::Bevel => Join::Bevel,
                        },
                        miter: st.miterlimit().get() as f64,
                        dash: st
                            .dasharray()
                            .map(|d| d.iter().map(|v| *v as f64).collect())
                            .unwrap_or_default(),
                        dash_offset: st.dashoffset() as f64,
                        start_arrow: Arrow::None,
                        end_arrow: Arrow::None,
                        enabled: true,
                    });
                }
                if s.fills.is_empty() && s.strokes.is_empty() {
                    continue;
                }
                out.push(s);
            }
            usvg::Node::Text(t) => walk(t.flattened(), op, out, skipped),
            usvg::Node::Image(_) => *skipped += 1,
        }
    }
}

/// SVG verisini şekillere çevirir.
pub fn import_svg(data: &[u8]) -> Result<SvgImport, String> {
    let mut opt = usvg::Options::default();
    // Sistem yazı tiplerini yüklemek yavaş; yalnız metin içeren dosyalarda.
    if data.windows(5).any(|w| w == b"<text") {
        opt.fontdb_mut().load_system_fonts();
    }
    let tree = usvg::Tree::from_data(data, &opt).map_err(|e| format!("SVG okunamadı: {e}"))?;
    let mut shapes = Vec::new();
    let mut skipped = 0;
    walk(tree.root(), 1.0, &mut shapes, &mut skipped);
    // Adları tekilleştir.
    let mut seen = std::collections::HashMap::<String, usize>::new();
    for s in &mut shapes {
        let n = seen.entry(s.name.clone()).or_insert(0);
        *n += 1;
        if *n > 1 || s.name == "Yol" {
            s.name = format!("{} {}", s.name, n);
        }
    }
    Ok(SvgImport {
        width: tree.size().width() as f64,
        height: tree.size().height() as f64,
        shapes,
        skipped,
    })
}

// ---------------------------------------------------------------------------
// Dışa aktarma
// ---------------------------------------------------------------------------

fn hex(c: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn num(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    if r == r.trunc() { format!("{}", r as i64) } else { format!("{r}") }
}

pub(crate) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// SVG yol verisi.
pub fn path_data(p: &BezPath) -> String {
    let mut d = String::new();
    for el in p.elements() {
        let _ = match el {
            PathEl::MoveTo(a) => write!(d, "M{} {}", num(a.x), num(a.y)),
            PathEl::LineTo(a) => write!(d, "L{} {}", num(a.x), num(a.y)),
            PathEl::QuadTo(c, a) => {
                write!(d, "Q{} {} {} {}", num(c.x), num(c.y), num(a.x), num(a.y))
            }
            PathEl::CurveTo(c1, c2, a) => write!(
                d,
                "C{} {} {} {} {} {}",
                num(c1.x),
                num(c1.y),
                num(c2.x),
                num(c2.y),
                num(a.x),
                num(a.y)
            ),
            PathEl::ClosePath => write!(d, "Z"),
        };
    }
    d
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

/// Birden çok katmanı tek SVG'ye yazar.
#[derive(Default)]
pub struct SvgWriter {
    defs: String,
    body: String,
    next: usize,
}

impl SvgWriter {
    pub fn new() -> Self {
        Self::default()
    }

    fn paint_ref(&mut self, p: &Paint) -> (String, Option<f32>) {
        let stops = |s: &[Stop]| {
            let mut out = String::new();
            for st in s {
                let _ = write!(
                    out,
                    r#"<stop offset="{}" stop-color="{}" stop-opacity="{}"/>"#,
                    num(st.offset as f64),
                    hex(st.color),
                    num(st.color[3] as f64 / 255.0)
                );
            }
            out
        };
        match p {
            Paint::Solid { color } => (hex(*color), Some(color[3] as f32 / 255.0)),
            Paint::Linear { from, to, stops: s } => {
                self.next += 1;
                let id = format!("g{}", self.next);
                let _ = write!(
                    self.defs,
                    r#"<linearGradient id="{id}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">{}</linearGradient>"#,
                    num(from[0]),
                    num(from[1]),
                    num(to[0]),
                    num(to[1]),
                    stops(s)
                );
                (format!("url(#{id})"), None)
            }
            Paint::Radial { center, radius, stops: s } => {
                self.next += 1;
                let id = format!("g{}", self.next);
                let _ = write!(
                    self.defs,
                    r#"<radialGradient id="{id}" gradientUnits="userSpaceOnUse" cx="{}" cy="{}" r="{}">{}</radialGradient>"#,
                    num(center[0]),
                    num(center[1]),
                    num(*radius),
                    stops(s)
                );
                (format!("url(#{id})"), None)
            }
        }
    }

    /// Bir vektör katmanını grup olarak ekler.
    pub fn add_shapes(&mut self, shapes: &[Shape], opacity: f32, name: &str) {
        let _ = write!(self.body, r#"<g id="{}""#, xml_escape(name));
        if opacity < 0.999 {
            let _ = write!(self.body, r#" opacity="{}""#, num(opacity as f64));
        }
        self.body.push('>');
        for s in shapes.iter().filter(|s| s.visible) {
            let d = path_data(&s.geometry.to_path());
            let mut attrs = String::new();
            if s.transform != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
                let t = s.transform;
                let _ = write!(
                    attrs,
                    r#" transform="matrix({} {} {} {} {} {})""#,
                    num(t[0]),
                    num(t[1]),
                    num(t[2]),
                    num(t[3]),
                    num(t[4]),
                    num(t[5])
                );
            }
            if s.opacity < 0.999 {
                let _ = write!(attrs, r#" opacity="{}""#, num(s.opacity as f64));
            }
            let _ = write!(self.body, r#"<g id="{}"{attrs}>"#, xml_escape(&s.name));
            for f in s.fills.iter().filter(|f| f.enabled) {
                let (fill, a) = self.paint_ref(&f.paint);
                let op = a.unwrap_or(1.0) * f.opacity;
                let rule = if f.rule == FillRule::EvenOdd { r#" fill-rule="evenodd""# } else { "" };
                let _ = write!(
                    self.body,
                    r#"<path d="{d}" fill="{fill}" fill-opacity="{}"{rule}/>"#,
                    num(op as f64)
                );
            }
            for st in s.strokes.iter().filter(|st| st.enabled && st.width > 0.0) {
                let (stroke, a) = self.paint_ref(&st.paint);
                let op = a.unwrap_or(1.0) * st.opacity;
                let cap = match st.cap {
                    Cap::Butt => "butt",
                    Cap::Round => "round",
                    Cap::Square => "square",
                };
                let join = match st.join {
                    Join::Miter => "miter",
                    Join::Round => "round",
                    Join::Bevel => "bevel",
                };
                let mut extra = String::new();
                if !st.dash.is_empty() {
                    let dash: Vec<String> = st.dash.iter().map(|v| num(*v)).collect();
                    let _ = write!(
                        extra,
                        r#" stroke-dasharray="{}" stroke-dashoffset="{}""#,
                        dash.join(" "),
                        num(st.dash_offset)
                    );
                }
                let _ = write!(
                    self.body,
                    r#"<path d="{d}" fill="none" stroke="{stroke}" stroke-opacity="{}" stroke-width="{}" stroke-linecap="{cap}" stroke-linejoin="{join}" stroke-miterlimit="{}"{extra}/>"#,
                    num(op as f64),
                    num(st.width),
                    num(st.miter)
                );
                // Ok başları dolgu yolu olarak (tuval koordinatlarında; dönüşüm dışında).
                let arrows =
                    crate::geom::arrow_paths(&s.path(), st, crate::geom::affine_scale(s.affine()));
                if !arrows.is_empty() {
                    let inv = s.affine().inverse();
                    let mut ap = BezPath::new();
                    for a in arrows {
                        ap.extend(a.iter());
                    }
                    ap.apply_affine(inv);
                    let _ = write!(
                        self.body,
                        r#"<path d="{}" fill="{stroke}" fill-opacity="{}"/>"#,
                        path_data(&ap),
                        num(op as f64)
                    );
                }
            }
            self.body.push_str("</g>");
        }
        self.body.push_str("</g>");
    }

    /// Raster katmanı gömülü PNG olarak ekler.
    pub fn add_image(
        &mut self,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        png: &[u8],
        opacity: f32,
        name: &str,
    ) {
        let op = if opacity < 0.999 {
            format!(r#" opacity="{}""#, num(opacity as f64))
        } else {
            String::new()
        };
        let _ = write!(
            self.body,
            r#"<image id="{}" x="{x}" y="{y}" width="{w}" height="{h}"{op} href="data:image/png;base64,{}"/>"#,
            xml_escape(name),
            b64(png)
        );
    }

    pub fn finish(self, width: u32, height: u32) -> String {
        let mut s = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#
        );
        if !self.defs.is_empty() {
            let _ = write!(s, "<defs>{}</defs>", self.defs);
        }
        s.push_str(&self.body);
        s.push_str("</svg>\n");
        s
    }
}

/// Tek katmanlık SVG.
pub fn export_svg(shapes: &[Shape], width: u32, height: u32) -> String {
    let mut w = SvgWriter::new();
    w.add_shapes(shapes, 1.0, "Vektör");
    w.finish(width, height)
}

/// Düğümlü yolun SVG verisi (hata ayıklama ve testler için).
pub fn subpaths_data(subpaths: &[crate::Subpath]) -> String {
    path_data(&subpaths_to_path(subpaths))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::render_shapes;

    #[test]
    fn svg_roundtrip_is_visually_equal() {
        let mut shapes = vec![
            Shape::new("Kutu", Geometry::Rect { x: 10.0, y: 10.0, w: 60.0, h: 40.0, radius: 8.0 })
                .with_fill([200, 30, 30, 255])
                .with_stroke([0, 0, 0, 255], 3.0),
            Shape::new("Daire", Geometry::Ellipse { cx: 100.0, cy: 50.0, rx: 25.0, ry: 25.0 }),
        ];
        shapes[1].fills.push(FillStyle {
            paint: Paint::Linear {
                from: [75.0, 50.0],
                to: [125.0, 50.0],
                stops: vec![
                    Stop { offset: 0.0, color: [0, 0, 255, 255] },
                    Stop { offset: 1.0, color: [0, 255, 0, 255] },
                ],
            },
            opacity: 1.0,
            rule: FillRule::NonZero,
            enabled: true,
        });
        shapes[1].set_affine(Affine::rotate_about(0.4, kurbo::Point::new(100.0, 50.0)));
        let mut dashed = StrokeStyle::solid([0, 0, 0, 255], 2.0);
        dashed.dash = vec![6.0, 4.0];
        shapes.push(
            Shape::new("Çizgi", Geometry::Line { x1: 10.0, y1: 80.0, x2: 140.0, y2: 80.0 })
                .with_stroke([0, 0, 0, 255], 2.0),
        );
        shapes[2].strokes = vec![dashed];
        let svg = export_svg(&shapes, 160, 100);
        let back = import_svg(svg.as_bytes()).expect("geri okuma");
        assert_eq!(back.skipped, 0);
        assert_eq!((back.width, back.height), (160.0, 100.0));
        assert_eq!(back.shapes.len(), 4, "dolgu ve çizgi ayrı yollar");
        let a = render_shapes(&shapes, Affine::IDENTITY, 160, 100);
        let b = render_shapes(&back.shapes, Affine::IDENTITY, 160, 100);
        let diff: u64 = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y) as u64).sum();
        let mean = diff as f64 / a.len() as f64;
        assert!(mean < 1.0, "ortalama fark {mean}");
    }

    #[test]
    fn imports_groups_text_and_skips_images() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50">
            <g opacity="0.5" transform="translate(10 0)"><rect id="r" x="0" y="0" width="20" height="20" fill="red"/></g>
            <image x="0" y="0" width="10" height="10" href="data:image/png;base64,iVBORw0KGgo="/>
            <circle cx="70" cy="25" r="10" fill="none" stroke="#00f" stroke-width="4"/>
        </svg>"##;
        let r = import_svg(svg).expect("okuma");
        assert_eq!(r.shapes.len(), 2);
        assert_eq!(r.shapes[0].name, "r");
        assert!((r.shapes[0].opacity - 0.5).abs() < 1e-6);
        assert_eq!(r.shapes[0].bounds().x0, 10.0);
        assert_eq!(r.shapes[1].strokes[0].width, 4.0);
        assert!(r.skipped <= 1);
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"f"), "Zg==");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
    }
}
