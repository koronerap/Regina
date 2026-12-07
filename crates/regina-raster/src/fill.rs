//! Dolgu kovası, renk benzerliği maskesi (sihirli değnek) ve degradeler.

use crate::blend::{BlendMode, composite, to_f, to_u8};
use crate::rect::IRect;
use crate::tile::{Mask, Rgba, Tiled};
use serde::{Deserialize, Serialize};

#[inline]
fn close(a: Rgba, b: Rgba, tol: u8) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| x.abs_diff(*y) <= tol)
}

/// Başlangıç pikseline renkçe yakın pikseller: `contiguous` ise yalnız bitişik bölge (taşma
/// dolgusu), değilse bütün tuval.
pub fn similar_mask(img: &Tiled<4>, x: i32, y: i32, tolerance: u8, contiguous: bool) -> Mask {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let mut out = Mask::new(img.width(), img.height());
    if !img.bounds().contains(x, y) {
        return out;
    }
    let raw = img.to_raw();
    let px = |x: i32, y: i32| {
        let i = ((y * w + x) * 4) as usize;
        [raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]
    };
    let seed = px(x, y);
    let mut sel = vec![0u8; (w * h) as usize];
    if contiguous {
        // Satır taramalı taşma dolgusu
        let mut stack = vec![(x, y)];
        while let Some((sx, sy)) = stack.pop() {
            let idx = |x: i32| (sy * w + x) as usize;
            if sel[idx(sx)] != 0 || !close(px(sx, sy), seed, tolerance) {
                continue;
            }
            let mut l = sx;
            while l > 0 && sel[idx(l - 1)] == 0 && close(px(l - 1, sy), seed, tolerance) {
                l -= 1;
            }
            let mut r = sx;
            while r + 1 < w && sel[idx(r + 1)] == 0 && close(px(r + 1, sy), seed, tolerance) {
                r += 1;
            }
            for xx in l..=r {
                sel[idx(xx)] = 255;
            }
            for ny in [sy - 1, sy + 1] {
                if ny < 0 || ny >= h {
                    continue;
                }
                let mut xx = l;
                while xx <= r {
                    let i = (ny * w + xx) as usize;
                    if sel[i] == 0 && close(px(xx, ny), seed, tolerance) {
                        stack.push((xx, ny));
                        // aynı açıklığı bir kez it
                        while xx <= r && close(px(xx, ny), seed, tolerance) {
                            xx += 1;
                        }
                    } else {
                        xx += 1;
                    }
                }
            }
        }
    } else {
        for yy in 0..h {
            for xx in 0..w {
                if close(px(xx, yy), seed, tolerance) {
                    sel[(yy * w + xx) as usize] = 255;
                }
            }
        }
    }
    out.write_rect(&img.bounds(), &sel);
    out.prune();
    out
}

/// Maskenin kapsadığı yeri renkle doldurur (seçimle kesişir).
pub fn fill_mask(
    layer: &mut Tiled<4>,
    mask: &Mask,
    sel: Option<&Mask>,
    color: Rgba,
    opacity: f32,
) -> IRect {
    let Some(r) = mask.content_bounds() else { return IRect::EMPTY };
    let m = mask.read_rect(&r);
    let s = sel.map(|s| s.read_rect(&r));
    let mut px = layer.read_rect(&r);
    let src = to_f(color);
    for i in 0..m.len() {
        let mut a = m[i] as f32 / 255.0 * opacity;
        if let Some(s) = &s {
            a *= s[i] as f32 / 255.0;
        }
        if a <= 0.0 {
            continue;
        }
        let b = to_f([px[i * 4], px[i * 4 + 1], px[i * 4 + 2], px[i * 4 + 3]]);
        px[i * 4..i * 4 + 4].copy_from_slice(&to_u8(composite(BlendMode::Normal, b, src, a)));
    }
    layer.write_rect(&r, &px);
    r
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientKind {
    #[default]
    Linear,
    Radial,
    Angle,
    Reflected,
    Diamond,
}

impl GradientKind {
    pub const ALL: [GradientKind; 5] = [
        GradientKind::Linear,
        GradientKind::Radial,
        GradientKind::Angle,
        GradientKind::Reflected,
        GradientKind::Diamond,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GradientKind::Linear => "Doğrusal",
            GradientKind::Radial => "Radyal",
            GradientKind::Angle => "Açısal",
            GradientKind::Reflected => "Yansımalı",
            GradientKind::Diamond => "Elmas",
        }
    }
}

/// `p0 → p1` arasında `c0 → c1` degradesini katmana boyar (seçimle sınırlı).
pub fn fill_gradient(
    layer: &mut Tiled<4>,
    sel: Option<&Mask>,
    kind: GradientKind,
    p0: (f32, f32),
    p1: (f32, f32),
    c0: Rgba,
    c1: Rgba,
    opacity: f32,
) -> IRect {
    let r = sel.and_then(|s| s.content_bounds()).unwrap_or(layer.bounds());
    let s = sel.map(|s| s.read_rect(&r));
    let mut px = layer.read_rect(&r);
    let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    let len = len2.sqrt();
    let (f0, f1) = (to_f(c0), to_f(c1));
    for y in 0..r.h {
        for x in 0..r.w {
            let i = (y * r.w + x) as usize;
            let mut a = opacity;
            if let Some(s) = &s {
                a *= s[i] as f32 / 255.0;
            }
            if a <= 0.0 {
                continue;
            }
            let (qx, qy) = ((r.x + x) as f32 + 0.5 - p0.0, (r.y + y) as f32 + 0.5 - p0.1);
            let t = match kind {
                GradientKind::Linear => (qx * dx + qy * dy) / len2,
                GradientKind::Reflected => ((qx * dx + qy * dy) / len2).abs(),
                GradientKind::Radial => (qx * qx + qy * qy).sqrt() / len,
                GradientKind::Diamond => {
                    // Eksen p0→p1 yönünde döndürülmüş elmas
                    let (ux, uy) = (dx / len, dy / len);
                    let (u, v) = (qx * ux + qy * uy, -qx * uy + qy * ux);
                    (u.abs() + v.abs()) / len
                }
                GradientKind::Angle => {
                    let a0 = dy.atan2(dx);
                    let a = qy.atan2(qx);
                    let mut d = (a - a0) / std::f32::consts::TAU;
                    d -= d.floor();
                    d
                }
            }
            .clamp(0.0, 1.0);
            let c = [
                f0[0] + (f1[0] - f0[0]) * t,
                f0[1] + (f1[1] - f0[1]) * t,
                f0[2] + (f1[2] - f0[2]) * t,
                f0[3] + (f1[3] - f0[3]) * t,
            ];
            let b = to_f([px[i * 4], px[i * 4 + 1], px[i * 4 + 2], px[i * 4 + 3]]);
            px[i * 4..i * 4 + 4].copy_from_slice(&to_u8(composite(BlendMode::Normal, b, c, a)));
        }
    }
    layer.write_rect(&r, &px);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flood_fill_stops_at_borders() {
        let mut img = Tiled::<4>::filled(50, 50, [255, 255, 255, 255]);
        for y in 0..50 {
            img.set(25, y, [0, 0, 0, 255]);
        }
        let m = similar_mask(&img, 5, 5, 10, true);
        assert_eq!(m.get(10, 10), [255]);
        assert_eq!(m.get(25, 10), [0], "sınır");
        assert_eq!(m.get(40, 10), [0], "bitişik değil");
        let all = similar_mask(&img, 5, 5, 10, false);
        assert_eq!(all.get(40, 10), [255], "bitişik olmayan kip");
        let mut layer = img.clone();
        fill_mask(&mut layer, &m, None, [255, 0, 0, 255], 1.0);
        assert_eq!(layer.get(10, 10), [255, 0, 0, 255]);
        assert_eq!(layer.get(40, 10), [255, 255, 255, 255]);
    }

    #[test]
    fn linear_gradient_endpoints() {
        let mut layer = Tiled::<4>::new(101, 10);
        fill_gradient(
            &mut layer,
            None,
            GradientKind::Linear,
            (0.0, 5.0),
            (101.0, 5.0),
            [0, 0, 0, 255],
            [255, 255, 255, 255],
            1.0,
        );
        assert!(layer.get(0, 5)[0] < 5);
        assert!(layer.get(100, 5)[0] > 250);
        let mid = layer.get(50, 5)[0];
        assert!((120..=135).contains(&mid), "{mid}");
    }
}
