//! vello_cpu ile çizim (ADR 0002). Çıktı düz alfa sRGB RGBA8'dir (piksel motoruyla aynı).

use crate::geom::{affine_scale, arrow_paths, kurbo_stroke};
use crate::{FillRule, Paint, Rgba, Shape, VectorLayer};
use kurbo::{Affine, Rect};
use vello_cpu::peniko::{self, Color};
use vello_cpu::{Pixmap, RenderContext, RenderSettings, Resources};

/// Bir dikdörtgene çizilmiş vektör içeriği.
#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// Düz alfa RGBA8, satır satır.
    pub rgba: Vec<u8>,
}

fn color(c: Rgba, opacity: f32) -> Color {
    let a = (c[3] as f32 * opacity.clamp(0.0, 1.0)).round() as u8;
    Color::from_rgba8(c[0], c[1], c[2], a)
}

fn paint_of(p: &Paint, opacity: f32) -> vello_cpu::PaintType {
    let stops = |stops: &[crate::Stop]| -> Vec<(f32, Color)> {
        let mut v: Vec<(f32, Color)> =
            stops.iter().map(|s| (s.offset.clamp(0.0, 1.0), color(s.color, opacity))).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        if v.is_empty() {
            v.push((0.0, Color::from_rgba8(0, 0, 0, 0)));
        }
        if v.len() == 1 {
            v.push((1.0, v[0].1));
        }
        v
    };
    match p {
        Paint::Solid { color: c } => color(*c, opacity).into(),
        Paint::Linear { from, to, stops: s } => {
            let st = stops(s);
            peniko::Gradient::new_linear((from[0], from[1]), (to[0], to[1]))
                .with_stops(st.as_slice())
                .into()
        }
        Paint::Radial { center, radius, stops: s } => {
            let st = stops(s);
            peniko::Gradient::new_radial((center[0], center[1]), radius.max(0.01) as f32)
                .with_stops(st.as_slice())
                .into()
        }
    }
}

/// Şekilleri `ctx`'e çizer; `view` tuval → hedef dönüşümü.
fn draw_shapes(ctx: &mut RenderContext, shapes: &[Shape], view: Affine) {
    for s in shapes.iter().filter(|s| s.visible) {
        let local = s.geometry.to_path();
        let t = view * s.affine();
        let layered = s.opacity < 0.999;
        if layered {
            ctx.set_transform(Affine::IDENTITY);
            ctx.push_opacity_layer(s.opacity.clamp(0.0, 1.0));
        }
        ctx.set_transform(t);
        ctx.reset_paint_transform();
        for f in s.fills.iter().filter(|f| f.enabled && f.opacity > 0.0) {
            ctx.set_fill_rule(match f.rule {
                FillRule::NonZero => peniko::Fill::NonZero,
                FillRule::EvenOdd => peniko::Fill::EvenOdd,
            });
            ctx.set_paint(paint_of(&f.paint, f.opacity));
            ctx.fill_path(&local);
        }
        for st in s.strokes.iter().filter(|st| st.enabled && st.opacity > 0.0 && st.width > 0.0) {
            ctx.set_transform(t);
            ctx.set_stroke(kurbo_stroke(st, 1.0));
            ctx.set_paint(paint_of(&st.paint, st.opacity));
            ctx.stroke_path(&local);
            let arrows = arrow_paths(&s.path(), st, affine_scale(s.affine()));
            if !arrows.is_empty() {
                // Ok başları tuval koordinatlarında üretildi.
                ctx.set_transform(view);
                ctx.set_fill_rule(peniko::Fill::NonZero);
                // Degrade boyada ok başı, yolun dönüşümüyle aynı boya uzayını kullanır.
                ctx.set_paint_transform(s.affine());
                ctx.set_paint(paint_of(&st.paint, st.opacity));
                for a in &arrows {
                    ctx.fill_path(a);
                }
                ctx.reset_paint_transform();
            }
        }
        if layered {
            ctx.pop_layer();
        }
    }
}

fn unpremultiply(data: &mut [u8]) {
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

fn settings_for(pixels: u64, shapes: usize) -> RenderSettings {
    let threads = if pixels > 4_000_000 && shapes > 50 {
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).saturating_sub(1).min(8)
            as u16
    } else {
        0
    };
    RenderSettings { num_threads: threads, ..Default::default() }
}

/// Şekilleri `w`×`h` hedefe çizer (saydam zemin). `view` tuval → hedef dönüşümü (ör. ölçek).
pub fn render_shapes(shapes: &[Shape], view: Affine, w: u32, h: u32) -> Vec<u8> {
    let (w16, h16) = (w.clamp(1, u16::MAX as u32) as u16, h.clamp(1, u16::MAX as u32) as u16);
    let mut ctx =
        RenderContext::new_with(w16, h16, settings_for(w as u64 * h as u64, shapes.len()));
    draw_shapes(&mut ctx, shapes, view);
    ctx.flush();
    let mut pm = Pixmap::new(w16, h16);
    ctx.render(&mut pm, &mut Resources::new());
    let mut out = pm.data_as_u8_slice().to_vec();
    unpremultiply(&mut out);
    out
}

/// Görünür şekillerin tuvaldeki çizim alanı (tuvale kırpılmış).
pub fn layer_area(
    layer: &VectorLayer,
    canvas_w: u32,
    canvas_h: u32,
) -> Option<(i32, i32, u32, u32)> {
    let r = layer
        .shapes
        .iter()
        .filter(|s| s.visible)
        .map(|s| s.visual_bounds())
        .reduce(|a, b| a.union(b))?;
    let r = r.intersect(Rect::new(0.0, 0.0, canvas_w as f64, canvas_h as f64));
    let (x0, y0) = (r.x0.floor().max(0.0) as i32, r.y0.floor().max(0.0) as i32);
    let (x1, y1) = (r.x1.ceil() as i32, r.y1.ceil() as i32);
    if x1 <= x0 || y1 <= y0 || !r.is_finite() {
        return None;
    }
    Some((x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
}

/// Vektör katmanını tuval boyutunda çizer; yalnız içeriğin kapladığı dikdörtgen döner.
pub fn render_layer(layer: &VectorLayer, canvas_w: u32, canvas_h: u32) -> Option<Raster> {
    let (x, y, w, h) = layer_area(layer, canvas_w, canvas_h)?;
    let rgba = render_shapes(&layer.shapes, Affine::translate((-x as f64, -y as f64)), w, h);
    Some(Raster { x, y, w, h, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arrow, Geometry, Shape, Stop, StrokeStyle};

    fn px(r: &Raster, x: i32, y: i32) -> [u8; 4] {
        let i = (((y - r.y) as u32 * r.w + (x - r.x) as u32) * 4) as usize;
        [r.rgba[i], r.rgba[i + 1], r.rgba[i + 2], r.rgba[i + 3]]
    }

    #[test]
    fn fills_strokes_opacity_and_area() {
        let mut l = VectorLayer::default();
        l.shapes.push(
            Shape::new("k", Geometry::Rect { x: 10.0, y: 10.0, w: 40.0, h: 30.0, radius: 0.0 })
                .with_fill([255, 0, 0, 255])
                .with_stroke([0, 0, 255, 255], 4.0),
        );
        let mut half =
            Shape::new("y", Geometry::Ellipse { cx: 80.0, cy: 25.0, rx: 10.0, ry: 10.0 })
                .with_fill([0, 255, 0, 255]);
        half.opacity = 0.5;
        l.shapes.push(half);
        let r = render_layer(&l, 200, 100).expect("çizim");
        assert!(r.x <= 8 && r.y <= 8 && r.x + r.w as i32 >= 91);
        assert_eq!(px(&r, 30, 25), [255, 0, 0, 255]);
        assert_eq!(px(&r, 10, 25), [0, 0, 255, 255]);
        let g = px(&r, 80, 25);
        assert!(g[1] == 255 && (120..=135).contains(&g[3]), "{g:?}");
        assert_eq!(px(&r, 65, 25)[3], 0);
    }

    #[test]
    fn gradient_dash_arrow_and_transform() {
        let mut s =
            Shape::new("g", Geometry::Rect { x: 0.0, y: 0.0, w: 100.0, h: 10.0, radius: 0.0 });
        s.fills.push(crate::FillStyle {
            paint: Paint::Linear {
                from: [0.0, 0.0],
                to: [100.0, 0.0],
                stops: vec![
                    Stop { offset: 0.0, color: [0, 0, 0, 255] },
                    Stop { offset: 1.0, color: [255, 255, 255, 255] },
                ],
            },
            opacity: 1.0,
            rule: FillRule::NonZero,
            enabled: true,
        });
        s.set_affine(Affine::translate((10.0, 10.0)));
        let mut line = Shape::new("l", Geometry::Line { x1: 10.0, y1: 50.0, x2: 110.0, y2: 50.0 });
        let mut st = StrokeStyle::solid([0, 0, 0, 255], 2.0);
        st.dash = vec![10.0, 10.0];
        st.end_arrow = Arrow::Triangle;
        line.strokes.push(st);
        let l = VectorLayer { shapes: vec![s, line] };
        let r = render_layer(&l, 200, 100).expect("çizim");
        let left = px(&r, 12, 15)[0];
        let right = px(&r, 105, 15)[0];
        assert!(left < 30 && right > 220, "{left} {right}");
        // Kesikli: ilk boşluk 20..30 arası.
        assert!(px(&r, 15, 50)[3] > 200);
        assert_eq!(px(&r, 25, 50)[3], 0);
        // Ok başı çizgiden geniş.
        assert!(px(&r, 107, 51)[3] > 200);
        assert_eq!(px(&r, 60, 53)[3], 0, "çizginin kendisi ince");
    }
}
