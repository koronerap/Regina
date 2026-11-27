//! Şekil ve açıklama rasterlaştırma (tiny-skia).

use crate::RasterImage;
use regina_core::{Color, ShapeData, ShapeKind, TextAlign, TextData};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

fn paint(color: Color) -> Paint<'static> {
    let mut p = Paint::default();
    let [r, g, b, a] = color.to_rgba8();
    p.set_color_rgba8(r, g, b, a);
    p.anti_alias = true;
    p
}

fn round_rect(pb: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.01 {
        if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
            pb.push_rect(rect);
        }
        return;
    }
    const K: f32 = 0.552_284_8;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + r * K, y, x + w, y + r - r * K, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + r * K, x + w - r + r * K, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - r * K, y + h, x, y + h - r + r * K, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - r * K, x + r - r * K, y, x + r, y);
    pb.close();
}

/// Bir şekli rasterlaştırır. Görüntü boyutu = şekil boyutu × ölçek + çizgi payı.
/// Dönüş: (görüntü, şeklin görüntü içindeki sol-üst köşesi).
pub fn rasterize_shape(shape: &ShapeData, scale: f32) -> (RasterImage, (f32, f32)) {
    let scale = scale.max(0.05);
    let stroke_w = shape.stroke.as_ref().map(|s| s.width * scale).unwrap_or(0.0);
    let is_line = matches!(shape.kind, ShapeKind::Arrow | ShapeKind::Line);
    let size_w = (shape.size.x * scale).max(1.0);
    let size_h = if is_line { stroke_w.max(1.0) * 4.0 } else { (shape.size.y * scale).max(1.0) };
    let tail = if shape.kind == ShapeKind::Callout { size_h * 0.35 } else { 0.0 };
    let margin = (stroke_w * 2.0).ceil() + 2.0;
    let w = (size_w + margin * 2.0).ceil() as u32;
    let h = (size_h + tail + margin * 2.0).ceil() as u32;
    let Some(mut pm) = Pixmap::new(w.max(1), h.max(1)) else {
        return (RasterImage { width: 1, height: 1, data: vec![0; 4] }, (0.0, 0.0));
    };
    let (x, y) = (margin, margin);
    let mut pb = PathBuilder::new();
    match shape.kind {
        ShapeKind::Rectangle | ShapeKind::BlurRegion | ShapeKind::Spotlight => {
            round_rect(&mut pb, x, y, size_w, size_h, shape.corner_radius * scale)
        }
        ShapeKind::Ellipse => {
            if let Some(r) = tiny_skia::Rect::from_xywh(x, y, size_w, size_h) {
                pb.push_oval(r);
            }
        }
        ShapeKind::Line | ShapeKind::Arrow => {
            let cy = y + size_h * 0.5;
            let head =
                if shape.kind == ShapeKind::Arrow { (stroke_w * 3.0).max(12.0) } else { 0.0 };
            pb.move_to(x, cy);
            pb.line_to(x + size_w - head * 0.6, cy);
        }
        ShapeKind::Callout => {
            round_rect(&mut pb, x, y, size_w, size_h, shape.corner_radius * scale);
            // Kuyruk
            let bx = x + size_w * 0.25;
            pb.move_to(bx, y + size_h - 1.0);
            pb.line_to(bx - tail * 0.4, y + size_h + tail);
            pb.line_to(bx + tail * 0.6, y + size_h - 1.0);
            pb.close();
        }
    }
    if let Some(path) = pb.finish() {
        if !is_line {
            if let Some(fill) = shape.fill {
                pm.fill_path(&path, &paint(fill), FillRule::Winding, Transform::identity(), None);
            }
        }
        if let Some(st) = &shape.stroke {
            let stroke = Stroke {
                width: stroke_w.max(0.5),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            pm.stroke_path(&path, &paint(st.color), &stroke, Transform::identity(), None);
        }
    }
    // Ok başı
    if shape.kind == ShapeKind::Arrow {
        if let Some(st) = &shape.stroke {
            let cy = y + size_h * 0.5;
            let head = (stroke_w * 3.0).max(12.0);
            let tip = x + size_w;
            let mut hb = PathBuilder::new();
            hb.move_to(tip, cy);
            hb.line_to(tip - head, cy - head * 0.6);
            hb.line_to(tip - head, cy + head * 0.6);
            hb.close();
            if let Some(hp) = hb.finish() {
                pm.fill_path(&hp, &paint(st.color), FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    // tiny-skia ön-çarpılmış RGBA verir; düz alfaya çevir.
    let mut data = pm.take();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as f32 / 255.0;
        if a > 0.0 && a < 1.0 {
            px[0] = (px[0] as f32 / a).min(255.0) as u8;
            px[1] = (px[1] as f32 / a).min(255.0) as u8;
            px[2] = (px[2] as f32 / a).min(255.0) as u8;
        }
    }
    let mut img = RasterImage { width: w, height: h, data };

    // Balon metni
    if shape.kind == ShapeKind::Callout && !shape.text.is_empty() {
        let td = TextData {
            text: shape.text.clone(),
            font_size: shape.font_size,
            color: shape.text_color,
            bold: false,
            align: TextAlign::Center,
            wrap_width: Some((shape.size.x - 24.0).max(10.0)),
            shadow: None,
            ..TextData::default()
        };
        let tr = crate::text::rasterize_text(&td, scale, None);
        let ox = (x + (size_w - tr.content_size.0) * 0.5 - tr.content_origin.0).round() as i64;
        let oy = (y + (size_h - tr.content_size.1) * 0.5 - tr.content_origin.1).round() as i64;
        blit_over(&mut img, &tr.image, ox, oy);
    }
    (img, (margin, margin))
}

/// `src`'yi `dst` üzerine (düz alfa) yerleştirir.
pub fn blit_over(dst: &mut RasterImage, src: &RasterImage, ox: i64, oy: i64) {
    for sy in 0..src.height as i64 {
        let dy = oy + sy;
        if dy < 0 || dy >= dst.height as i64 {
            continue;
        }
        for sx in 0..src.width as i64 {
            let dx = ox + sx;
            if dx < 0 || dx >= dst.width as i64 {
                continue;
            }
            let si = ((sy * src.width as i64 + sx) * 4) as usize;
            let di = ((dy * dst.width as i64 + dx) * 4) as usize;
            let sa = src.data[si + 3] as f32 / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let da = dst.data[di + 3] as f32 / 255.0;
            let oa = sa + da * (1.0 - sa);
            for c in 0..3 {
                let s = src.data[si + c] as f32;
                let d = dst.data[di + c] as f32;
                dst.data[di + c] = ((s * sa + d * da * (1.0 - sa)) / oa.max(1e-5)).min(255.0) as u8;
            }
            dst.data[di + 3] = (oa * 255.0) as u8;
        }
    }
}

/// Yumuşak daire (imleç vurgusu için).
pub fn soft_circle(size: u32, color: Color, ring: bool) -> RasterImage {
    let mut data = vec![0u8; (size * size * 4) as usize];
    let c = size as f32 * 0.5;
    let [r, g, b, a] = color.to_rgba8();
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt() / c;
            let alpha = if ring {
                (1.0 - ((d - 0.85).abs() / 0.12)).clamp(0.0, 1.0)
            } else {
                (1.0 - d).clamp(0.0, 1.0).powf(0.6)
            };
            let i = ((y * size + x) * 4) as usize;
            data[i] = r;
            data[i + 1] = g;
            data[i + 2] = b;
            data[i + 3] = (alpha * a as f32) as u8;
        }
    }
    RasterImage { width: size, height: size, data }
}
