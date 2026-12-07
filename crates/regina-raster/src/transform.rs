//! Geometrik dönüştürmeler: çevir, döndür, taşı, kırp, tuval boyutu, yeniden örnekleme ve serbest
//! (afin) dönüştürme. Örnekleme önceden çarpılmış alfayla yapılır (kenarda koyu saçak olmaz).

use crate::rect::IRect;
use crate::tile::Tiled;

/// Yatay ya da dikey çevirir.
pub fn flip<const C: usize>(img: &Tiled<C>, horizontal: bool) -> Tiled<C> {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let src = img.to_raw();
    let mut dst = vec![0u8; src.len()];
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = if horizontal { (w - 1 - x, y) } else { (x, h - 1 - y) };
            let s = ((sy * w + sx) as usize) * C;
            let d = ((y * w + x) as usize) * C;
            dst[d..d + C].copy_from_slice(&src[s..s + C]);
        }
    }
    Tiled::from_raw(w as u32, h as u32, &dst)
}

/// Saat yönünde 90°'nin katları kadar döndürür (`quarters` 1, 2, 3).
pub fn rotate90<const C: usize>(img: &Tiled<C>, quarters: u32) -> Tiled<C> {
    let q = quarters % 4;
    if q == 0 {
        return img.clone();
    }
    let (w, h) = (img.width() as i32, img.height() as i32);
    let (nw, nh) = if q % 2 == 1 { (h, w) } else { (w, h) };
    let src = img.to_raw();
    let mut dst = vec![0u8; src.len()];
    for y in 0..nh {
        for x in 0..nw {
            let (sx, sy) = match q {
                1 => (y, h - 1 - x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (w - 1 - y, x),
            };
            let s = ((sy * w + sx) as usize) * C;
            let d = ((y * nw + x) as usize) * C;
            dst[d..d + C].copy_from_slice(&src[s..s + C]);
        }
    }
    Tiled::from_raw(nw as u32, nh as u32, &dst)
}

/// İçeriği kaydırır (taşıma aracı); tuval boyutu aynı kalır, dışa taşan kesilir.
pub fn translate<const C: usize>(img: &Tiled<C>, dx: i32, dy: i32) -> Tiled<C> {
    canvas_resize(img, img.width(), img.height(), dx, dy)
}

/// Yeni tuval boyutu; eski içerik (`ox`, `oy`) konumuna yerleşir.
pub fn canvas_resize<const C: usize>(
    img: &Tiled<C>,
    nw: u32,
    nh: u32,
    ox: i32,
    oy: i32,
) -> Tiled<C> {
    let mut out = Tiled::<C>::new(nw, nh);
    let dst_r =
        IRect::new(ox, oy, img.width() as i32, img.height() as i32).intersect(&out.bounds());
    if dst_r.is_empty() {
        return out;
    }
    let src_r = IRect::new(dst_r.x - ox, dst_r.y - oy, dst_r.w, dst_r.h);
    let data = img.read_rect(&src_r);
    out.write_rect(&dst_r, &data);
    out.prune();
    out
}

/// Kırpma: `r` yeni tuval olur.
pub fn crop<const C: usize>(img: &Tiled<C>, r: IRect) -> Tiled<C> {
    canvas_resize(img, r.w.max(1) as u32, r.h.max(1) as u32, -r.x, -r.y)
}

fn premul(raw: &[u8]) -> Vec<f32> {
    let mut v = Vec::with_capacity(raw.len());
    for p in raw.chunks_exact(4) {
        let a = p[3] as f32 / 255.0;
        v.extend_from_slice(&[p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, p[3] as f32]);
    }
    v
}

fn unpremul(px: [f32; 4]) -> [u8; 4] {
    let a = px[3];
    if a <= 0.5 {
        return [0; 4];
    }
    let k = 255.0 / a;
    [
        (px[0] * k).round().clamp(0.0, 255.0) as u8,
        (px[1] * k).round().clamp(0.0, 255.0) as u8,
        (px[2] * k).round().clamp(0.0, 255.0) as u8,
        a.round().clamp(0.0, 255.0) as u8,
    ]
}

/// Yeniden örnekleme (görüntü boyutu): küçültmede alan ortalaması, büyütmede çift doğrusal.
pub fn resize(img: &Tiled<4>, nw: u32, nh: u32) -> Tiled<4> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let (nw, nh) = (nw.max(1) as usize, nh.max(1) as usize);
    let src = premul(&img.to_raw());
    let mut out = vec![0u8; nw * nh * 4];
    let (sx, sy) = (w as f32 / nw as f32, h as f32 / nh as f32);
    for y in 0..nh {
        for x in 0..nw {
            let px = if sx > 1.0 || sy > 1.0 {
                // Alan ortalaması
                let (x0, x1) =
                    ((x as f32 * sx) as usize, (((x + 1) as f32 * sx).ceil() as usize).min(w));
                let (y0, y1) =
                    ((y as f32 * sy) as usize, (((y + 1) as f32 * sy).ceil() as usize).min(h));
                let mut acc = [0f32; 4];
                let mut n = 0.0;
                for yy in y0..y1.max(y0 + 1).min(h) {
                    for xx in x0..x1.max(x0 + 1).min(w) {
                        let i = (yy * w + xx) * 4;
                        for c in 0..4 {
                            acc[c] += src[i + c];
                        }
                        n += 1.0;
                    }
                }
                [acc[0] / n, acc[1] / n, acc[2] / n, acc[3] / n]
            } else {
                bilinear(&src, w, h, (x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5)
            };
            out[(y * nw + x) * 4..(y * nw + x) * 4 + 4].copy_from_slice(&unpremul(px));
        }
    }
    Tiled::from_raw(nw as u32, nh as u32, &out)
}

fn bilinear(src: &[f32], w: usize, h: usize, fx: f32, fy: f32) -> [f32; 4] {
    let x0 = fx.floor();
    let y0 = fy.floor();
    let (tx, ty) = (fx - x0, fy - y0);
    let get = |x: f32, y: f32| -> [f32; 4] {
        if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 {
            return [0.0; 4];
        }
        let i = (y as usize * w + x as usize) * 4;
        [src[i], src[i + 1], src[i + 2], src[i + 3]]
    };
    let (a, b, c, d) = (get(x0, y0), get(x0 + 1.0, y0), get(x0, y0 + 1.0), get(x0 + 1.0, y0 + 1.0));
    let mut o = [0f32; 4];
    for k in 0..4 {
        let top = a[k] + (b[k] - a[k]) * tx;
        let bot = c[k] + (d[k] - c[k]) * tx;
        o[k] = top + (bot - top) * ty;
    }
    o
}

/// Afin matris: `[a, b, c, d, e, f]` → `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
pub type Affine = [f32; 6];

pub fn invert_affine(m: Affine) -> Option<Affine> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let a = m[3] * inv;
    let b = -m[1] * inv;
    let c = -m[2] * inv;
    let d = m[0] * inv;
    let e = -(a * m[4] + c * m[5]);
    let f = -(b * m[4] + d * m[5]);
    Some([a, b, c, d, e, f])
}

/// Serbest dönüştürme: `m` kaynak → hedef. Hedef tuval aynı boyutta.
pub fn affine(img: &Tiled<4>, m: Affine) -> Tiled<4> {
    let Some(inv) = invert_affine(m) else { return Tiled::new(img.width(), img.height()) };
    let (w, h) = (img.width() as usize, img.height() as usize);
    let src = premul(&img.to_raw());
    // Hedefte etkilenen bölge: kaynak içerik sınırlarının dönüştürülmüş köşeleri
    let Some(b) = img.content_bounds() else { return img.clone() };
    let corners = [
        (b.x as f32, b.y as f32),
        (b.right() as f32, b.y as f32),
        (b.x as f32, b.bottom() as f32),
        (b.right() as f32, b.bottom() as f32),
    ];
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in corners {
        let (tx, ty) = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        x0 = x0.min(tx);
        y0 = y0.min(ty);
        x1 = x1.max(tx);
        y1 = y1.max(ty);
    }
    let r = IRect::new(
        x0.floor() as i32 - 1,
        y0.floor() as i32 - 1,
        (x1 - x0).ceil() as i32 + 3,
        (y1 - y0).ceil() as i32 + 3,
    )
    .intersect(&img.bounds());
    let mut out = Tiled::<4>::new(img.width(), img.height());
    if r.is_empty() {
        return out;
    }
    let mut data = vec![0u8; (r.w * r.h * 4) as usize];
    for y in 0..r.h {
        for x in 0..r.w {
            let (dx, dy) = ((r.x + x) as f32 + 0.5, (r.y + y) as f32 + 0.5);
            let sx = inv[0] * dx + inv[2] * dy + inv[4] - 0.5;
            let sy = inv[1] * dx + inv[3] * dy + inv[5] - 0.5;
            let px = bilinear(&src, w, h, sx, sy);
            let i = ((y * r.w + x) * 4) as usize;
            data[i..i + 4].copy_from_slice(&unpremul(px));
        }
    }
    out.write_rect(&r, &data);
    out.prune();
    out
}

/// 3×3 izdüşüm matrisi (satır düzeni): `(x, y, 1)` → `(X, Y, W)`.
pub type Homography = [f32; 9];

/// Birim kareyi (`(0,0) (1,0) (1,1) (0,1)`) dörtgene eşleyen homografi (Heckbert).
pub fn square_to_quad(q: [(f32, f32); 4]) -> Option<Homography> {
    let [(x0, y0), (x1, y1), (x2, y2), (x3, y3)] = q;
    let (dx1, dx2, dx3) = (x1 - x2, x3 - x2, x0 - x1 + x2 - x3);
    let (dy1, dy2, dy3) = (y1 - y2, y3 - y2, y0 - y1 + y2 - y3);
    let (g, h) = if dx3.abs() < 1e-6 && dy3.abs() < 1e-6 {
        (0.0, 0.0)
    } else {
        let det = dx1 * dy2 - dx2 * dy1;
        if det.abs() < 1e-9 {
            return None;
        }
        ((dx3 * dy2 - dx2 * dy3) / det, (dx1 * dy3 - dx3 * dy1) / det)
    };
    let m =
        [x1 - x0 + g * x1, x3 - x0 + h * x3, x0, y1 - y0 + g * y1, y3 - y0 + h * y3, y0, g, h, 1.0];
    invert_h(m).map(|_| m)
}

/// 3×3 matrisin tersi.
pub fn invert_h(m: Homography) -> Option<Homography> {
    let [a, b, c, d, e, f, g, h, i] = m;
    let (ca, cb, cc) = (e * i - f * h, -(d * i - f * g), d * h - e * g);
    let det = a * ca + b * cb + c * cc;
    if det.abs() < 1e-12 {
        return None;
    }
    let k = 1.0 / det;
    Some([
        ca * k,
        -(b * i - c * h) * k,
        (b * f - c * e) * k,
        cb * k,
        (a * i - c * g) * k,
        -(a * f - c * d) * k,
        cc * k,
        -(a * h - b * g) * k,
        (a * e - b * d) * k,
    ])
}

/// `m` ile noktayı eşler (`W` ≤ 0 ise `None`: ufkun ötesi).
pub fn apply_h(m: &Homography, x: f32, y: f32) -> Option<(f32, f32)> {
    let w = m[6] * x + m[7] * y + m[8];
    if w <= 1e-9 {
        return None;
    }
    Some(((m[0] * x + m[1] * y + m[2]) / w, (m[3] * x + m[4] * y + m[5]) / w))
}

fn bounds_of(pts: impl Iterator<Item = (f32, f32)>, img: &IRect) -> IRect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in pts {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    if x0 > x1 {
        return IRect::EMPTY;
    }
    IRect::new(
        x0.floor() as i32 - 1,
        y0.floor() as i32 - 1,
        (x1 - x0).ceil() as i32 + 3,
        (y1 - y0).ceil() as i32 + 3,
    )
    .intersect(img)
}

/// Perspektif (köşelerden bozma): `src` dikdörtgeni, köşeleri (sol-üst, sağ-üst, sağ-alt,
/// sol-alt) `dst` olan dörtgene eşlenir. Hedef tuval aynı boyutta; `src` dışı saydam olur.
pub fn perspective(img: &Tiled<4>, src: IRect, dst: [(f32, f32); 4]) -> Tiled<4> {
    let mut out = Tiled::<4>::new(img.width(), img.height());
    let Some(m) = square_to_quad(dst) else { return out };
    let Some(inv) = invert_h(m) else { return out };
    let r = bounds_of(dst.into_iter(), &img.bounds());
    if r.is_empty() || src.is_empty() {
        return out;
    }
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = premul(&img.to_raw());
    let mut data = vec![0u8; (r.w * r.h * 4) as usize];
    let eps = 1.0 / src.w.max(src.h) as f32;
    for y in 0..r.h {
        for x in 0..r.w {
            let (dx, dy) = ((r.x + x) as f32 + 0.5, (r.y + y) as f32 + 0.5);
            let Some((u, v)) = apply_h(&inv, dx, dy) else { continue };
            if u < -eps || v < -eps || u > 1.0 + eps || v > 1.0 + eps {
                continue;
            }
            let sx = src.x as f32 + u * src.w as f32 - 0.5;
            let sy = src.y as f32 + v * src.h as f32 - 0.5;
            let i = ((y * r.w + x) * 4) as usize;
            data[i..i + 4].copy_from_slice(&unpremul(bilinear(&raw, w, h, sx, sy)));
        }
    }
    out.write_rect(&r, &data);
    out.prune();
    out
}

/// Catmull-Rom ağırlıkları.
fn cr(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

/// Izgara yüzeyinin `(gu, gv)` (ızgara birimi) noktası: Catmull-Rom, düğümlerden geçer.
pub fn mesh_point(pts: &[(f32, f32)], cols: usize, rows: usize, gu: f32, gv: f32) -> (f32, f32) {
    let n = cols + 1;
    let at = |i: isize, j: isize| -> (f32, f32) {
        // Kenarda doğrusal uzatma: yüzey kenarda düz kalır
        let ci = i.clamp(0, cols as isize);
        let cj = j.clamp(0, rows as isize);
        let p = pts[cj as usize * n + ci as usize];
        let (ex, ey) = (i - ci, j - cj);
        if ex == 0 && ey == 0 {
            return p;
        }
        let qi = (ci - ex.signum()).clamp(0, cols as isize);
        let qj = (cj - ey.signum()).clamp(0, rows as isize);
        let q = pts[qj as usize * n + qi as usize];
        (2.0 * p.0 - q.0, 2.0 * p.1 - q.1)
    };
    let i = (gu.floor() as isize).clamp(0, cols.saturating_sub(1) as isize);
    let j = (gv.floor() as isize).clamp(0, rows.saturating_sub(1) as isize);
    let (wu, wv) = (cr(gu - i as f32), cr(gv - j as f32));
    let (mut x, mut y) = (0.0, 0.0);
    for (b, kv) in wv.iter().enumerate() {
        for (a, ku) in wu.iter().enumerate() {
            let p = at(i - 1 + a as isize, j - 1 + b as isize);
            x += p.0 * ku * kv;
            y += p.1 * ku * kv;
        }
    }
    (x, y)
}

/// Izgara çarpıtma: `src` dikdörtgeni `cols × rows` hücreye bölünür; `pts` (satır satır,
/// `(cols+1)·(rows+1)` düğüm) düğümlerin hedef konumlarıdır. Yüzey düğümlerden yumuşakça geçer.
pub fn mesh_warp(
    img: &Tiled<4>,
    src: IRect,
    cols: usize,
    rows: usize,
    pts: &[(f32, f32)],
) -> Tiled<4> {
    let mut out = Tiled::<4>::new(img.width(), img.height());
    if cols == 0 || rows == 0 || pts.len() != (cols + 1) * (rows + 1) || src.is_empty() {
        return out;
    }
    // İnce üçgen ağı: her hücre SUB × SUB parçaya
    const SUB: usize = 8;
    let (nu, nv) = (cols * SUB, rows * SUB);
    let mut dst = Vec::with_capacity((nu + 1) * (nv + 1));
    for b in 0..=nv {
        for a in 0..=nu {
            dst.push(mesh_point(pts, cols, rows, a as f32 / SUB as f32, b as f32 / SUB as f32));
        }
    }
    let r = bounds_of(dst.iter().copied(), &img.bounds());
    if r.is_empty() {
        return out;
    }
    let (w, h) = (img.width() as usize, img.height() as usize);
    let raw = premul(&img.to_raw());
    let mut data = vec![0u8; (r.w * r.h * 4) as usize];
    let srcp = |a: usize, b: usize| -> (f32, f32) {
        (
            src.x as f32 + src.w as f32 * a as f32 / nu as f32,
            src.y as f32 + src.h as f32 * b as f32 / nv as f32,
        )
    };
    let idx = |a: usize, b: usize| b * (nu + 1) + a;
    for b in 0..nv {
        for a in 0..nu {
            let quad = [(a, b), (a + 1, b), (a + 1, b + 1), (a, b + 1)];
            for tri in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                let p: Vec<(f32, f32)> = tri.iter().map(|&(i, j)| dst[idx(i, j)]).collect();
                let s: Vec<(f32, f32)> = tri.iter().map(|&(i, j)| srcp(i, j)).collect();
                let den =
                    (p[1].1 - p[2].1) * (p[0].0 - p[2].0) + (p[2].0 - p[1].0) * (p[0].1 - p[2].1);
                if den.abs() < 1e-9 {
                    continue;
                }
                let tb = bounds_of(p.iter().copied(), &r);
                for y in tb.y..tb.bottom() {
                    for x in tb.x..tb.right() {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        let l0 = ((p[1].1 - p[2].1) * (px - p[2].0)
                            + (p[2].0 - p[1].0) * (py - p[2].1))
                            / den;
                        let l1 = ((p[2].1 - p[0].1) * (px - p[2].0)
                            + (p[0].0 - p[2].0) * (py - p[2].1))
                            / den;
                        let l2 = 1.0 - l0 - l1;
                        const E: f32 = -1e-4;
                        if l0 < E || l1 < E || l2 < E {
                            continue;
                        }
                        let sx = l0 * s[0].0 + l1 * s[1].0 + l2 * s[2].0 - 0.5;
                        let sy = l0 * s[0].1 + l1 * s[1].1 + l2 * s[2].1 - 0.5;
                        let i = (((y - r.y) * r.w + (x - r.x)) * 4) as usize;
                        data[i..i + 4].copy_from_slice(&unpremul(bilinear(&raw, w, h, sx, sy)));
                    }
                }
            }
        }
    }
    out.write_rect(&r, &data);
    out.prune();
    out
}

/// `src` dikdörtgeninin `cols × rows` düzgün ızgara düğümleri (dönüşümsüz başlangıç).
pub fn mesh_identity(src: IRect, cols: usize, rows: usize) -> Vec<(f32, f32)> {
    let mut v = Vec::with_capacity((cols + 1) * (rows + 1));
    for j in 0..=rows {
        for i in 0..=cols {
            v.push((
                src.x as f32 + src.w as f32 * i as f32 / cols.max(1) as f32,
                src.y as f32 + src.h as f32 * j as f32 / rows.max(1) as f32,
            ));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_rotate_translate_crop() {
        let mut img = Tiled::<4>::new(4, 2);
        img.set(0, 0, [9, 9, 9, 255]);
        assert_eq!(flip(&img, true).get(3, 0), [9, 9, 9, 255]);
        assert_eq!(flip(&img, false).get(0, 1), [9, 9, 9, 255]);
        let r = rotate90(&img, 1);
        assert_eq!((r.width(), r.height()), (2, 4));
        assert_eq!(r.get(1, 0), [9, 9, 9, 255]);
        assert_eq!(rotate90(&rotate90(&img, 1), 3), img);
        assert_eq!(translate(&img, 2, 1).get(2, 1), [9, 9, 9, 255]);
        let c = crop(&translate(&img, 2, 1), IRect::new(2, 1, 2, 1));
        assert_eq!((c.width(), c.height()), (2, 1));
        assert_eq!(c.get(0, 0), [9, 9, 9, 255]);
    }

    #[test]
    fn resize_keeps_color_without_dark_fringe() {
        let img = Tiled::<4>::filled(100, 100, [200, 100, 50, 255]);
        let small = resize(&img, 25, 25);
        assert_eq!(small.get(12, 12), [200, 100, 50, 255]);
        let big = resize(&img, 300, 300);
        assert_eq!(big.get(150, 150), [200, 100, 50, 255]);
        // Saydam komşu, kırmızı kenarı koyulaştırmaz
        let mut dot = Tiled::<4>::new(10, 10);
        for y in 0..10 {
            for x in 0..5 {
                dot.set(x, y, [255, 0, 0, 255]);
            }
        }
        let half = resize(&dot, 5, 5);
        let p = half.get(2, 2);
        assert!(p[0] > 240 && p[3] > 100, "{p:?}");
    }

    #[test]
    fn affine_translation_matches_translate() {
        let mut img = Tiled::<4>::new(50, 50);
        img.set(10, 10, [1, 2, 3, 255]);
        let moved = affine(&img, [1.0, 0.0, 0.0, 1.0, 5.0, 7.0]);
        assert_eq!(moved.get(15, 17), [1, 2, 3, 255]);
    }

    #[test]
    fn perspective_maps_corners_and_identity() {
        let mut img = Tiled::<4>::new(100, 100);
        for y in 20..40 {
            for x in 20..40 {
                img.set(x, y, [200, 0, 0, 255]);
            }
        }
        img.set(20, 20, [0, 0, 255, 255]);
        let src = IRect::new(20, 20, 20, 20);
        // Kimlik dörtgeni: aynı görüntü
        let same = perspective(&img, src, [(20.0, 20.0), (40.0, 20.0), (40.0, 40.0), (20.0, 40.0)]);
        assert_eq!(same.get(30, 30), [200, 0, 0, 255]);
        assert_eq!(same.get(20, 20), [0, 0, 255, 255]);
        assert_eq!(same.get(45, 30)[3], 0);
        // Yamuk: üst kenar daralır
        let t = perspective(&img, src, [(28.0, 10.0), (52.0, 10.0), (80.0, 90.0), (0.0, 90.0)]);
        assert_eq!(t.get(40, 50)[0], 200);
        assert_eq!(t.get(10, 15)[3], 0, "üst köşe dışı saydam");
        assert!(t.get(3, 88)[3] > 0, "alt sol köşe dolu");
        let h = square_to_quad([(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]).expect("h");
        let p = apply_h(&h, 0.5, 0.5).expect("p");
        assert!((p.0 - 1.0).abs() < 1e-5 && (p.1 - 1.0).abs() < 1e-5);
    }

    #[test]
    fn mesh_warp_identity_and_bulge() {
        let mut img = Tiled::<4>::new(64, 64);
        for y in 8..56 {
            for x in 8..56 {
                let v = if (x / 8 + y / 8) % 2 == 0 { 255 } else { 0 };
                img.set(x, y, [v, v, v, 255]);
            }
        }
        let src = IRect::new(8, 8, 48, 48);
        let pts = mesh_identity(src, 3, 3);
        let same = mesh_warp(&img, src, 3, 3, &pts);
        for (x, y) in [(10, 10), (20, 33), (50, 50), (30, 12)] {
            assert_eq!(same.get(x, y), img.get(x, y), "({x},{y})");
        }
        // Yüzey düğümlerden geçer
        let mut moved = pts.clone();
        moved[5] = (moved[5].0 + 6.0, moved[5].1 + 4.0); // (1, 1) düğümü
        let p = mesh_point(&moved, 3, 3, 1.0, 1.0);
        assert!((p.0 - moved[5].0).abs() < 1e-4 && (p.1 - moved[5].1).abs() < 1e-4);
        let w = mesh_warp(&img, src, 3, 3, &moved);
        assert_eq!(w.get(32, 32)[3], 255);
        assert_ne!(w.to_raw(), same.to_raw());
    }
}
