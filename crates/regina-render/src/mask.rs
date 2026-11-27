//! Klip maskelerinin alfa görüntüsüne rasterlaştırılması (tiny-skia + kutu bulanıklığı).

use crate::RasterImage;
use glam::Vec2;
use regina_core::MaskKind;
use tiny_skia::{FillRule, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// Belirli bir anda değerlendirilmiş maske.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskShape {
    pub kind: MaskKind,
    /// İçerik alanına göre 0..1
    pub center: Vec2,
    pub size: Vec2,
    pub rotation: f32,
    /// İçerik pikseli
    pub feather: f32,
    pub invert: bool,
    pub opacity: f32,
    pub points: Vec<Vec2>,
    /// Bezier tutamaçları: nokta başına (giriş, çıkış) göreli kayma.
    pub handles: Vec<[Vec2; 2]>,
    /// Genişletme (+) / daraltma (−), içerik pikseli.
    pub expand: f32,
}

/// Maskeleri `content` boyutundaki katman için tek bir alfa görüntüsünde birleştirir.
/// Tersine çevrilmemiş maskeler birleşim (max), tersine çevrilmişler çıkarma olarak uygulanır.
/// Görüntü en uzun kenarı `max_dim` olacak şekilde küçültülür.
pub fn rasterize_masks(shapes: &[MaskShape], content: Vec2, max_dim: u32) -> RasterImage {
    let longest = content.x.max(content.y).max(1.0);
    let scale = (max_dim as f32 / longest).min(1.0);
    let w = ((content.x * scale).round() as u32).max(1);
    let h = ((content.y * scale).round() as u32).max(1);
    let n = (w * h) as usize;
    let any_add = shapes.iter().any(|s| !s.invert);
    let mut acc = vec![if any_add { 0.0f32 } else { 1.0 }; n];
    for s in shapes {
        let alpha = shape_alpha(s, w, h, scale);
        let op = s.opacity.clamp(0.0, 1.0);
        for (a, v) in acc.iter_mut().zip(alpha.iter()) {
            let v = v * op;
            if s.invert {
                *a *= 1.0 - v;
            } else {
                *a = a.max(v);
            }
        }
    }
    let mut data = vec![255u8; n * 4];
    for (i, a) in acc.iter().enumerate() {
        data[i * 4 + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    RasterImage { width: w, height: h, data }
}

fn shape_alpha(s: &MaskShape, w: u32, h: u32, scale: f32) -> Vec<f32> {
    let n = (w * h) as usize;
    let Some(mut pm) = Pixmap::new(w, h) else { return vec![0.0; n] };
    let (fw, fh) = (w as f32, h as f32);
    let cx = s.center.x * fw;
    let cy = s.center.y * fh;
    let sw = (s.size.x * fw).max(0.5);
    let sh = (s.size.y * fh).max(0.5);
    let mut pb = PathBuilder::new();
    match s.kind {
        MaskKind::Rectangle => {
            if let Some(r) = tiny_skia::Rect::from_xywh(-sw * 0.5, -sh * 0.5, sw, sh) {
                pb.push_rect(r);
            }
        }
        MaskKind::Ellipse => {
            if let Some(r) = tiny_skia::Rect::from_xywh(-sw * 0.5, -sh * 0.5, sw, sh) {
                pb.push_oval(r);
            }
        }
        MaskKind::Bezier if s.points.len() >= 2 => {
            // Noktalar ve tutamaçlar içerik alanında (çokgenle aynı ölçek)
            let kx = fw * (s.size.x / 0.6);
            let ky = fh * (s.size.y / 0.6);
            let map = |p: Vec2| ((p.x - 0.5) * kx, (p.y - 0.5) * ky);
            let hv = |v: Vec2| (v.x * kx, v.y * ky);
            let n = s.points.len();
            let (x0, y0) = map(s.points[0]);
            pb.move_to(x0, y0);
            for i in 0..n {
                let j = (i + 1) % n;
                let (ax, ay) = map(s.points[i]);
                let (bx, by) = map(s.points[j]);
                let out = s.handles.get(i).map(|h| hv(h[1])).unwrap_or((0.0, 0.0));
                let inn = s.handles.get(j).map(|h| hv(h[0])).unwrap_or((0.0, 0.0));
                pb.cubic_to(ax + out.0, ay + out.1, bx + inn.0, by + inn.1, bx, by);
            }
            pb.close();
        }
        MaskKind::Polygon | MaskKind::Bezier => {
            // Noktalar içerik alanında; merkez/boyut ölçek-kaydırma olarak uygulanır
            for (i, p) in s.points.iter().enumerate() {
                let x = (p.x - 0.5) * fw * (s.size.x / 0.6);
                let y = (p.y - 0.5) * fh * (s.size.y / 0.6);
                if i == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            pb.close();
        }
    }
    let mut ring: Option<Vec<f32>> = None;
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        paint.anti_alias = true;
        let tr = Transform::from_translate(cx, cy).pre_rotate(s.rotation);
        pm.fill_path(&path, &paint, FillRule::EvenOdd, tr, None);
        // Genişletme / daraltma: kenar boyunca 2×|expand| kalınlığında yuvarlak birleşimli çizgi
        let e = s.expand * scale;
        if e.abs() >= 0.25 {
            if let Some(mut sp) = Pixmap::new(w, h) {
                let stroke = Stroke {
                    width: 2.0 * e.abs(),
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                sp.stroke_path(&path, &paint, &stroke, tr, None);
                ring = Some(sp.data().chunks_exact(4).map(|p| p[3] as f32 / 255.0).collect());
            }
        }
    }
    let mut a: Vec<f32> = pm.data().chunks_exact(4).map(|p| p[3] as f32 / 255.0).collect();
    if let Some(ring) = ring {
        let grow = s.expand > 0.0;
        for (v, r) in a.iter_mut().zip(ring) {
            *v = if grow { v.max(r) } else { *v * (1.0 - r) };
        }
    }
    let r = (s.feather * scale * 0.5).round() as usize;
    if r > 0 {
        for _ in 0..3 {
            box_blur(&mut a, w as usize, h as usize, r);
        }
    }
    a
}

/// Ayrılabilir kutu bulanıklığı (yerinde).
fn box_blur(a: &mut [f32], w: usize, h: usize, r: usize) {
    let mut tmp = vec![0.0f32; a.len()];
    let norm = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = &a[y * w..(y + 1) * w];
        let mut sum: f32 = (0..=r).map(|i| row[i.min(w - 1)]).sum::<f32>() + row[0] * r as f32;
        for x in 0..w {
            tmp[y * w + x] = sum * norm;
            let add = row[(x + r + 1).min(w - 1)];
            let sub = row[x.saturating_sub(r)];
            sum += add - sub;
        }
    }
    for x in 0..w {
        let col = |y: usize| tmp[y * w + x];
        let mut sum: f32 = (0..=r).map(|i| col(i.min(h - 1))).sum::<f32>() + col(0) * r as f32;
        for y in 0..h {
            a[y * w + x] = sum * norm;
            let add = col((y + r + 1).min(h - 1));
            let sub = col(y.saturating_sub(r));
            sum += add - sub;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(kind: MaskKind) -> MaskShape {
        MaskShape {
            kind,
            center: Vec2::new(0.5, 0.5),
            size: Vec2::new(0.5, 0.5),
            rotation: 0.0,
            feather: 0.0,
            invert: false,
            opacity: 1.0,
            points: Vec::new(),
            handles: Vec::new(),
            expand: 0.0,
        }
    }

    fn alpha(img: &RasterImage, x: u32, y: u32) -> u8 {
        img.data[((y * img.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn rectangle_inside_outside() {
        let img = rasterize_masks(&[shape(MaskKind::Rectangle)], Vec2::new(100.0, 100.0), 256);
        assert_eq!((img.width, img.height), (100, 100));
        assert_eq!(alpha(&img, 50, 50), 255);
        assert_eq!(alpha(&img, 5, 5), 0);
    }

    #[test]
    fn invert_and_feather() {
        let mut s = shape(MaskKind::Ellipse);
        s.invert = true;
        let img = rasterize_masks(&[s.clone()], Vec2::new(200.0, 100.0), 100);
        assert_eq!((img.width, img.height), (100, 50));
        assert_eq!(alpha(&img, 50, 25), 0);
        assert_eq!(alpha(&img, 2, 2), 255);
        s.invert = false;
        s.feather = 40.0;
        let img = rasterize_masks(&[s], Vec2::new(200.0, 100.0), 100);
        let edge = alpha(&img, 25, 25);
        assert!(edge > 10 && edge < 245, "yumuşak kenar: {edge}");
    }

    #[test]
    fn bezier_curves_and_expand() {
        // Dört nokta + yuvarlak tutamaçlar ≈ daire; köşeler dışarıda kalır
        let m = regina_core::Mask::new(MaskKind::Bezier);
        let mut s = shape(MaskKind::Bezier);
        s.points = m.points.clone();
        s.handles = m.handles.clone();
        s.size = Vec2::new(0.6, 0.6);
        let img = rasterize_masks(&[s.clone()], Vec2::new(100.0, 100.0), 256);
        assert_eq!(alpha(&img, 50, 50), 255);
        assert_eq!(alpha(&img, 25, 25), 0, "eğri kenar köşeyi kesmeli");
        // Genişletme kenar dışını kaplar, daraltma içini aşındırır
        let edge_out = (50, 15);
        assert_eq!(alpha(&img, edge_out.0, edge_out.1), 0);
        s.expand = 8.0;
        let grown = rasterize_masks(&[s.clone()], Vec2::new(100.0, 100.0), 256);
        assert!(alpha(&grown, edge_out.0, edge_out.1) > 200);
        s.expand = -8.0;
        let shrunk = rasterize_masks(&[s], Vec2::new(100.0, 100.0), 256);
        assert_eq!(alpha(&shrunk, 50, 24), 0);
        assert_eq!(alpha(&shrunk, 50, 50), 255);
    }
}
