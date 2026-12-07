//! PDF dışa aktarma (`pdf-writer`). Tek sayfa; vektör katmanları vektör olarak (düz renk ve
//! degrade dolgu / çizgi, kesikli çizgi, opaklık), diğer katmanlar sıkıştırılmış görsel
//! (alfa maskesiyle) olarak yazılır.
//!
//! Sınırlar: degrade duraklarının alfası yok sayılır (şekil / dolgu opaklığı uygulanır);
//! katman karışım modları ve maskeler PDF'te karşılıksız (katman normal biçimde yazılır).

use crate::geom::{affine_scale, arrow_paths};
use crate::{Cap, FillRule, Join, Paint, Shape};
use kurbo::{Affine, BezPath, PathEl};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};

/// PDF sayfasına girecek öğe (alttan üste).
pub enum PdfItem<'a> {
    Vector {
        shapes: &'a [Shape],
        opacity: f32,
    },
    /// Düz alfa RGBA8.
    Raster {
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        rgba: &'a [u8],
        opacity: f32,
    },
}

struct Writer {
    pdf: Pdf,
    next: i32,
    gstates: Vec<(String, Ref)>,
    shadings: Vec<(String, Ref)>,
    images: Vec<(String, Ref)>,
}

impl Writer {
    fn alloc(&mut self) -> Ref {
        self.next += 1;
        Ref::new(self.next)
    }

    /// Opaklık için grafik durumu adı.
    fn alpha(&mut self, fill: f32, stroke: f32) -> String {
        let key =
            format!("GA{}_{}", (fill * 1000.0).round() as i32, (stroke * 1000.0).round() as i32);
        if !self.gstates.iter().any(|(n, _)| *n == key) {
            let id = self.alloc();
            self.pdf.ext_graphics(id).non_stroking_alpha(fill).stroking_alpha(stroke);
            self.gstates.push((key.clone(), id));
        }
        key
    }

    /// Degrade gölgelemesi (yerel boya uzayında).
    fn shading(&mut self, p: &Paint) -> Option<String> {
        let (stops, axial, coords) = match p {
            Paint::Solid { .. } => return None,
            Paint::Linear { from, to, stops } => {
                (stops, true, vec![from[0] as f32, from[1] as f32, to[0] as f32, to[1] as f32])
            }
            Paint::Radial { center, radius, stops } => (
                stops,
                false,
                vec![
                    center[0] as f32,
                    center[1] as f32,
                    0.0,
                    center[0] as f32,
                    center[1] as f32,
                    *radius as f32,
                ],
            ),
        };
        let mut st: Vec<(f32, [f32; 3])> = stops
            .iter()
            .map(|s| {
                (
                    s.offset.clamp(0.0, 1.0),
                    [
                        s.color[0] as f32 / 255.0,
                        s.color[1] as f32 / 255.0,
                        s.color[2] as f32 / 255.0,
                    ],
                )
            })
            .collect();
        st.sort_by(|a, b| a.0.total_cmp(&b.0));
        if st.is_empty() {
            return None;
        }
        if st.len() == 1 {
            st.push((1.0, st[0].1));
        }
        if st[0].0 > 0.0 {
            st.insert(0, (0.0, st[0].1));
        }
        if let Some(last) = st.last().copied() {
            if last.0 < 1.0 {
                st.push((1.0, last.1));
            }
        }
        // Parça başına üstel (n = 1) işlev, gerekirse dikiş işleviyle birleştirilir.
        let mut parts = Vec::new();
        for w in st.windows(2) {
            let id = self.alloc();
            self.pdf.exponential_function(id).domain([0.0, 1.0]).c0(w[0].1).c1(w[1].1).n(1.0);
            parts.push(id);
        }
        let func = if parts.len() == 1 {
            parts[0]
        } else {
            let id = self.alloc();
            let bounds: Vec<f32> = st[1..st.len() - 1].iter().map(|s| s.0).collect();
            let encode: Vec<f32> = parts.iter().flat_map(|_| [0.0, 1.0]).collect();
            self.pdf
                .stitching_function(id)
                .domain([0.0, 1.0])
                .functions(parts.iter().copied())
                .bounds(bounds)
                .encode(encode);
            id
        };
        let id = self.alloc();
        let mut sh = self.pdf.function_shading(id);
        sh.shading_type(if axial {
            pdf_writer::types::FunctionShadingType::Axial
        } else {
            pdf_writer::types::FunctionShadingType::Radial
        });
        sh.color_space().device_rgb();
        sh.function(func).coords(coords).extend([true, true]);
        sh.finish();
        let name = format!("SH{}", self.shadings.len() + 1);
        self.shadings.push((name.clone(), id));
        Some(name)
    }
}

fn path_ops(c: &mut Content, p: &BezPath) {
    for el in p.elements() {
        match *el {
            PathEl::MoveTo(a) => {
                c.move_to(a.x as f32, a.y as f32);
            }
            PathEl::LineTo(a) => {
                c.line_to(a.x as f32, a.y as f32);
            }
            PathEl::QuadTo(_, a) => {
                // PDF'te kuadratik yok; yollar önce `cubicify` ile kübikleştirilir.
                c.line_to(a.x as f32, a.y as f32);
            }
            PathEl::CurveTo(c1, c2, a) => {
                c.cubic_to(
                    c1.x as f32,
                    c1.y as f32,
                    c2.x as f32,
                    c2.y as f32,
                    a.x as f32,
                    a.y as f32,
                );
            }
            PathEl::ClosePath => {
                c.close_path();
            }
        }
    }
}

fn coeffs(a: Affine) -> [f32; 6] {
    a.as_coeffs().map(|v| v as f32)
}

fn draw_shape(w: &mut Writer, c: &mut Content, s: &Shape, layer_opacity: f32) {
    // Kuadratikleri doğru kübiğe çevirmek için yolu kurbo ile kübikleştir.
    let local = cubicify(&s.geometry.to_path());
    let t = coeffs(s.affine());
    let base_op = layer_opacity * s.opacity;
    for f in s.fills.iter().filter(|f| f.enabled && f.opacity > 0.0) {
        let alpha = match &f.paint {
            Paint::Solid { color } => color[3] as f32 / 255.0,
            _ => 1.0,
        } * f.opacity
            * base_op;
        c.save_state();
        let gs = w.alpha(alpha, alpha);
        c.set_parameters(Name(gs.as_bytes()));
        c.transform(t);
        path_ops(c, &local);
        match &f.paint {
            Paint::Solid { color } => {
                c.set_fill_rgb(
                    color[0] as f32 / 255.0,
                    color[1] as f32 / 255.0,
                    color[2] as f32 / 255.0,
                );
                if f.rule == FillRule::EvenOdd {
                    c.fill_even_odd();
                } else {
                    c.fill_nonzero();
                }
            }
            p => {
                if f.rule == FillRule::EvenOdd {
                    c.clip_even_odd();
                } else {
                    c.clip_nonzero();
                }
                c.end_path();
                if let Some(name) = w.shading(p) {
                    c.shading(Name(name.as_bytes()));
                }
            }
        }
        c.restore_state();
    }
    for st in s.strokes.iter().filter(|st| st.enabled && st.opacity > 0.0 && st.width > 0.0) {
        let alpha = match &st.paint {
            Paint::Solid { color } => color[3] as f32 / 255.0,
            _ => 1.0,
        } * st.opacity
            * base_op;
        let gs = w.alpha(alpha, alpha);
        let color = st.paint.main_color();
        let rgb = [color[0] as f32 / 255.0, color[1] as f32 / 255.0, color[2] as f32 / 255.0];
        c.save_state();
        c.set_parameters(Name(gs.as_bytes()));
        c.transform(t);
        c.set_line_width(st.width as f32);
        c.set_line_cap(match st.cap {
            Cap::Butt => pdf_writer::types::LineCapStyle::ButtCap,
            Cap::Round => pdf_writer::types::LineCapStyle::RoundCap,
            Cap::Square => pdf_writer::types::LineCapStyle::ProjectingSquareCap,
        });
        c.set_line_join(match st.join {
            Join::Miter => pdf_writer::types::LineJoinStyle::MiterJoin,
            Join::Round => pdf_writer::types::LineJoinStyle::RoundJoin,
            Join::Bevel => pdf_writer::types::LineJoinStyle::BevelJoin,
        });
        c.set_miter_limit(st.miter.max(1.0) as f32);
        if !st.dash.is_empty() {
            c.set_dash_pattern(st.dash.iter().map(|v| *v as f32), st.dash_offset as f32);
        }
        c.set_stroke_rgb(rgb[0], rgb[1], rgb[2]);
        path_ops(c, &local);
        c.stroke();
        c.restore_state();
        // Ok başları tuval koordinatlarında dolgu.
        let arrows = arrow_paths(&s.path(), st, affine_scale(s.affine()));
        if !arrows.is_empty() {
            c.save_state();
            c.set_parameters(Name(gs.as_bytes()));
            c.set_fill_rgb(rgb[0], rgb[1], rgb[2]);
            for a in &arrows {
                path_ops(c, &cubicify(a));
            }
            c.fill_nonzero();
            c.restore_state();
        }
    }
}

/// Kuadratik segmentleri eşdeğer kübiklere çevirir.
fn cubicify(p: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut last = kurbo::Point::ZERO;
    let mut start = kurbo::Point::ZERO;
    for el in p.elements() {
        match *el {
            PathEl::MoveTo(a) => {
                out.move_to(a);
                last = a;
                start = a;
            }
            PathEl::LineTo(a) => {
                out.line_to(a);
                last = a;
            }
            PathEl::QuadTo(q, a) => {
                let c1 = last + (q - last) * (2.0 / 3.0);
                let c2 = a + (q - a) * (2.0 / 3.0);
                out.curve_to(c1, c2, a);
                last = a;
            }
            PathEl::CurveTo(c1, c2, a) => {
                out.curve_to(c1, c2, a);
                last = a;
            }
            PathEl::ClosePath => {
                out.close_path();
                last = start;
            }
        }
    }
    out
}

fn deflate(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

/// Tek sayfalık PDF. `width` × `height` tuval pikseli, `dpi` baskı çözünürlüğü (sayfa boyutu).
pub fn export_pdf(items: &[PdfItem], width: u32, height: u32, dpi: f32) -> Vec<u8> {
    let scale = 72.0 / dpi.max(1.0);
    let (wpt, hpt) = (width as f32 * scale, height as f32 * scale);
    let mut w = Writer {
        pdf: Pdf::new(),
        next: 4,
        gstates: Vec::new(),
        shadings: Vec::new(),
        images: Vec::new(),
    };
    let (catalog, tree, page, content_id) = (Ref::new(1), Ref::new(2), Ref::new(3), Ref::new(4));
    let mut c = Content::new();
    // Tuval koordinatları (y aşağı) → PDF (y yukarı, punto).
    c.transform([scale, 0.0, 0.0, -scale, 0.0, hpt]);
    for item in items {
        match item {
            PdfItem::Vector { shapes, opacity } => {
                for s in shapes.iter().filter(|s| s.visible) {
                    draw_shape(&mut w, &mut c, s, *opacity);
                }
            }
            PdfItem::Raster { x, y, w: iw, h: ih, rgba, opacity } => {
                if *iw == 0 || *ih == 0 {
                    continue;
                }
                let n = (*iw * *ih) as usize;
                let mut rgb = Vec::with_capacity(n * 3);
                let mut alpha = Vec::with_capacity(n);
                for px in rgba.chunks_exact(4).take(n) {
                    rgb.extend_from_slice(&px[..3]);
                    alpha.push(px[3]);
                }
                let (rgb, alpha) = (deflate(&rgb), deflate(&alpha));
                let mask_id = w.alloc();
                {
                    let mut m = w.pdf.image_xobject(mask_id, &alpha);
                    m.filter(Filter::FlateDecode);
                    m.width(*iw as i32).height(*ih as i32).bits_per_component(8);
                    m.color_space().device_gray();
                }
                let img_id = w.alloc();
                {
                    let mut im = w.pdf.image_xobject(img_id, &rgb);
                    im.filter(Filter::FlateDecode);
                    im.width(*iw as i32).height(*ih as i32).bits_per_component(8);
                    im.color_space().device_rgb();
                    im.s_mask(mask_id);
                }
                let name = format!("IM{}", w.images.len() + 1);
                w.images.push((name.clone(), img_id));
                let gs = w.alpha(*opacity, *opacity);
                c.save_state();
                c.set_parameters(Name(gs.as_bytes()));
                // Görsel birim kareye çizilir; y ekseni tuvalde aşağı olduğundan çevrilir.
                c.transform([
                    *iw as f32,
                    0.0,
                    0.0,
                    -(*ih as f32),
                    *x as f32,
                    (*y + *ih as i32) as f32,
                ]);
                c.x_object(Name(name.as_bytes()));
                c.restore_state();
            }
        }
    }
    let content = c.finish();
    w.pdf.catalog(catalog).pages(tree);
    w.pdf.pages(tree).kids([page]).count(1);
    {
        let mut p = w.pdf.page(page);
        p.media_box(Rect::new(0.0, 0.0, wpt, hpt));
        p.parent(tree);
        p.contents(content_id);
        let mut res = p.resources();
        {
            let mut g = res.ext_g_states();
            for (n, id) in &w.gstates {
                g.pair(Name(n.as_bytes()), *id);
            }
        }
        {
            let mut s = res.shadings();
            for (n, id) in &w.shadings {
                s.pair(Name(n.as_bytes()), *id);
            }
        }
        {
            let mut x = res.x_objects();
            for (n, id) in &w.images {
                x.pair(Name(n.as_bytes()), *id);
            }
        }
    }
    w.pdf.stream(content_id, &deflate(&content)).filter(Filter::FlateDecode);
    w.pdf.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FillStyle, Geometry, Stop};

    #[test]
    fn writes_vector_gradient_and_raster_page() {
        let mut s =
            Shape::new("k", Geometry::Rect { x: 10.0, y: 10.0, w: 80.0, h: 40.0, radius: 6.0 })
                .with_stroke([0, 0, 0, 255], 2.0);
        s.fills.push(FillStyle {
            paint: Paint::Linear {
                from: [10.0, 0.0],
                to: [90.0, 0.0],
                stops: vec![
                    Stop { offset: 0.0, color: [255, 0, 0, 255] },
                    Stop { offset: 0.5, color: [0, 255, 0, 255] },
                    Stop { offset: 1.0, color: [0, 0, 255, 255] },
                ],
            },
            opacity: 0.8,
            rule: FillRule::NonZero,
            enabled: true,
        });
        let shapes = vec![s];
        let raster = vec![255u8; 4 * 4 * 4];
        let pdf = export_pdf(
            &[
                PdfItem::Raster { x: 0, y: 0, w: 4, h: 4, rgba: &raster, opacity: 1.0 },
                PdfItem::Vector { shapes: &shapes, opacity: 1.0 },
            ],
            100,
            60,
            72.0,
        );
        assert!(pdf.starts_with(b"%PDF-"));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/ShadingType 2"));
        assert!(text.contains("/FunctionType 3"), "üç duraklı degrade dikiş işlevi");
        assert!(text.contains("/SMask"));
        assert!(text.contains("/MediaBox [0 0 100 60]"));
        assert!(text.trim_end().ends_with("%%EOF"));
    }
}
