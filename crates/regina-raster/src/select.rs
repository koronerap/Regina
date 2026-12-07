//! Seçim maskeleri: şekiller (dikdörtgen, elips, çokgen / kement), birleştirme işlemleri,
//! ters çevirme, kenar yumuşatma, büyütme / daraltma ve ekran için dış hat.
//!
//! Belgede seçim `Option<Mask>`'tır: `None` "seçim yok" (her şey düzenlenebilir) demektir.

use crate::rect::IRect;
use crate::tile::{Mask, TILE};
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelOp {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

pub fn rect(w: u32, h: u32, r: IRect) -> Mask {
    let mut m = Mask::new(w, h);
    let r = r.intersect(&m.bounds());
    if !r.is_empty() {
        m.write_rect(&r, &vec![255u8; (r.w * r.h) as usize]);
    }
    m
}

/// Kenarı yumuşatılmış elips (dikdörtgene içten teğet).
pub fn ellipse(w: u32, h: u32, r: IRect) -> Mask {
    let mut m = Mask::new(w, h);
    let rr = r.intersect(&m.bounds());
    if rr.is_empty() {
        return m;
    }
    let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    let (ax, ay) = ((r.w as f32 / 2.0).max(0.5), (r.h as f32 / 2.0).max(0.5));
    let mut data = vec![0u8; (rr.w * rr.h) as usize];
    for y in 0..rr.h {
        for x in 0..rr.w {
            // 4×4 alt örnekleme
            let mut n = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = (rr.x + x) as f32 + (sx as f32 + 0.5) / 4.0;
                    let py = (rr.y + y) as f32 + (sy as f32 + 0.5) / 4.0;
                    let (u, v) = ((px - cx) / ax, (py - cy) / ay);
                    if u * u + v * v <= 1.0 {
                        n += 1;
                    }
                }
            }
            data[(y * rr.w + x) as usize] = (n * 255 / 16) as u8;
        }
    }
    m.write_rect(&rr, &data);
    m.prune();
    m
}

/// Çift-tek kurallı çokgen (kement / çokgen kement), dikeyde 4 alt satır, yatayda kesirli kapsama.
pub fn polygon(w: u32, h: u32, pts: &[(f32, f32)]) -> Mask {
    let mut m = Mask::new(w, h);
    if pts.len() < 3 {
        return m;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in pts {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let r = IRect::new(
        x0.floor() as i32,
        y0.floor() as i32,
        (x1 - x0).ceil() as i32 + 2,
        (y1 - y0).ceil() as i32 + 2,
    )
    .intersect(&m.bounds());
    if r.is_empty() {
        return m;
    }
    let mut cov = vec![0f32; (r.w * r.h) as usize];
    const SUB: usize = 4;
    for y in 0..r.h {
        for s in 0..SUB {
            let sy = (r.y + y) as f32 + (s as f32 + 0.5) / SUB as f32;
            let mut xs: Vec<f32> = Vec::new();
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                if (a.1 <= sy && b.1 > sy) || (b.1 <= sy && a.1 > sy) {
                    xs.push(a.0 + (sy - a.1) / (b.1 - a.1) * (b.0 - a.0));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.chunks_exact(2) {
                let (sa, sb) =
                    ((pair[0] - r.x as f32).max(0.0), (pair[1] - r.x as f32).min(r.w as f32));
                if sb <= sa {
                    continue;
                }
                let (ia, ib) = (sa.floor() as i32, (sb.ceil() as i32).min(r.w));
                for x in ia..ib {
                    let lo = sa.max(x as f32);
                    let hi = sb.min(x as f32 + 1.0);
                    if hi > lo {
                        cov[(y * r.w + x) as usize] += (hi - lo) / SUB as f32;
                    }
                }
            }
        }
    }
    let data: Vec<u8> = cov.iter().map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect();
    m.write_rect(&r, &data);
    m.prune();
    m
}

/// İki seçimi birleştirir. `current == None` "seçim yok"tur.
pub fn combine(current: Option<&Mask>, shape: &Mask, op: SelOp) -> Mask {
    let (w, h) = (shape.width(), shape.height());
    match (op, current) {
        (SelOp::Replace, _) => shape.clone(),
        (SelOp::Add, None) | (SelOp::Intersect, None) => shape.clone(),
        (SelOp::Subtract, None) => invert(shape),
        (_, Some(cur)) => {
            let mut out = Mask::new(w, h);
            let r = shape.bounds();
            let a = cur.read_rect(&r);
            let b = shape.read_rect(&r);
            let data: Vec<u8> = a
                .iter()
                .zip(&b)
                .map(|(&a, &b)| match op {
                    SelOp::Add => a.max(b),
                    SelOp::Subtract => ((a as u16 * (255 - b as u16)) / 255) as u8,
                    SelOp::Intersect => a.min(b),
                    SelOp::Replace => b,
                })
                .collect();
            out.write_rect(&r, &data);
            out.prune();
            out
        }
    }
}

pub fn invert(m: &Mask) -> Mask {
    let r = m.bounds();
    let data: Vec<u8> = m.read_rect(&r).iter().map(|v| 255 - v).collect();
    let mut out = Mask::new(m.width(), m.height());
    out.write_rect(&r, &data);
    out.prune();
    out
}

/// Ayrılabilir kutu bulanıklığı (3 geçiş ≈ Gauss) ile kenar yumuşatma.
pub fn feather(m: &Mask, radius: f32) -> Mask {
    if radius < 0.5 {
        return m.clone();
    }
    let rad = radius.round() as i32;
    let r = m
        .content_bounds()
        .map(|b| b.expand(rad * 3).intersect(&m.bounds()))
        .unwrap_or(IRect::EMPTY);
    if r.is_empty() {
        return m.clone();
    }
    let mut buf: Vec<f32> = m.read_rect(&r).iter().map(|v| *v as f32).collect();
    let br = ((radius / 1.7).round() as i32).max(1);
    for _ in 0..3 {
        box_blur_1d(&mut buf, r.w as usize, r.h as usize, br as usize, true);
        box_blur_1d(&mut buf, r.w as usize, r.h as usize, br as usize, false);
    }
    let mut out = m.clone();
    let data: Vec<u8> = buf.iter().map(|v| v.round().clamp(0.0, 255.0) as u8).collect();
    out.write_rect(&r, &data);
    out.prune();
    out
}

/// Tek boyutlu kutu bulanıklığı (yatay ya da dikey), kenarlar uzatılır.
pub(crate) fn box_blur_1d(buf: &mut [f32], w: usize, h: usize, r: usize, horizontal: bool) {
    let (n, lines) = if horizontal { (w, h) } else { (h, w) };
    let idx = |line: usize, i: usize| if horizontal { line * w + i } else { i * w + line };
    let mut tmp = vec![0f32; n];
    let k = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let get = |i: isize, buf: &[f32]| buf[idx(line, i.clamp(0, n as isize - 1) as usize)];
        let mut acc = 0.0;
        for i in -(r as isize)..=(r as isize) {
            acc += get(i, buf);
        }
        for (i, t) in tmp.iter_mut().enumerate() {
            *t = acc * k;
            acc += get(i as isize + r as isize + 1, buf) - get(i as isize - r as isize, buf);
        }
        for (i, t) in tmp.iter().enumerate() {
            buf[idx(line, i)] = *t;
        }
    }
}

/// Seçimi `radius` kadar büyütür (pozitif) ya da daraltır (negatif); kare çekirdek.
pub fn grow(m: &Mask, radius: i32) -> Mask {
    if radius == 0 {
        return m.clone();
    }
    let rad = radius.unsigned_abs() as i32;
    let r = if radius > 0 {
        m.content_bounds().map(|b| b.expand(rad).intersect(&m.bounds())).unwrap_or(IRect::EMPTY)
    } else {
        m.bounds()
    };
    if r.is_empty() {
        return m.clone();
    }
    let mut buf = m.read_rect(&r);
    let (w, h) = (r.w as usize, r.h as usize);
    for horizontal in [true, false] {
        let (n, lines) = if horizontal { (w, h) } else { (h, w) };
        let mut line_buf = vec![0u8; n];
        for line in 0..lines {
            let at = |i: usize| if horizontal { line * w + i } else { i * w + line };
            for (i, out) in line_buf.iter_mut().enumerate() {
                let lo = i.saturating_sub(rad as usize);
                let hi = (i + rad as usize).min(n - 1);
                let mut v = if radius > 0 { 0u8 } else { 255u8 };
                for j in lo..=hi {
                    let s = buf[at(j)];
                    v = if radius > 0 { v.max(s) } else { v.min(s) };
                }
                // Daraltmada kenarın dışı seçilmemiş sayılır
                if radius < 0 && (i < rad as usize || i + rad as usize >= n) {
                    v = 0;
                }
                *out = v;
            }
            for (i, v) in line_buf.iter().enumerate() {
                buf[at(i)] = *v;
            }
        }
    }
    let mut out = m.clone();
    out.write_rect(&r, &buf);
    out.prune();
    out
}

/// Hızlı seçim: fırça noktalarının altındaki renklerden başlayıp benzer ve kenarla ayrılmamış
/// bitişik pikselleri seçer (bölge büyütme). `points`: fırça merkezleri, `size`: çap.
pub fn quick(img: &crate::tile::Tiled<4>, points: &[(f32, f32)], size: f32) -> Mask {
    let (w, h) = (img.width(), img.height());
    let mut out = Mask::new(w, h);
    let r = (size * 0.5).max(1.0);
    // Büyüme alanı: vuruşun çevresi
    let mut area = IRect::EMPTY;
    for &(x, y) in points {
        area = area.union(&IRect::new(
            (x - r) as i32 - 1,
            (y - r) as i32 - 1,
            (2.0 * r) as i32 + 3,
            (2.0 * r) as i32 + 3,
        ));
    }
    let reach = (size * 8.0).max(256.0) as i32;
    let area = area.expand(reach).intersect(&img.bounds());
    if area.is_empty() {
        return out;
    }
    let (aw, ah) = (area.w as usize, area.h as usize);
    let raw = img.read_rect(&area);
    let col = |i: usize| -> [f32; 3] {
        let a = raw[i * 4 + 3] as f32 / 255.0;
        // Saydam pikseller beyazın üstünde görünür gibi
        let f = |c: u8| c as f32 * a + 255.0 * (1.0 - a);
        [f(raw[i * 4]), f(raw[i * 4 + 1]), f(raw[i * 4 + 2])]
    };
    let d2 = |a: [f32; 3], b: [f32; 3]| {
        (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
    };
    // Tohumlar: fırçanın altındaki pikseller
    let mut sel = vec![false; aw * ah];
    let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    let mut seeds: Vec<[f32; 3]> = Vec::new();
    for &(cx, cy) in points {
        let (x0, y0) =
            (((cx - r).floor() as i32).max(area.x), ((cy - r).floor() as i32).max(area.y));
        let (x1, y1) = (
            ((cx + r).ceil() as i32).min(area.right() - 1),
            ((cy + r).ceil() as i32).min(area.bottom() - 1),
        );
        for y in y0..=y1 {
            for x in x0..=x1 {
                if (x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2) > r * r {
                    continue;
                }
                let i = (y - area.y) as usize * aw + (x - area.x) as usize;
                if !sel[i] {
                    sel[i] = true;
                    queue.push_back(i);
                    seeds.push(col(i));
                }
            }
        }
    }
    if seeds.is_empty() {
        return out;
    }
    // Renk kümeleri (k-ortalama, en çok 6 merkez)
    let k = seeds.len().min(6);
    let mut cent: Vec<[f32; 3]> = (0..k).map(|j| seeds[j * seeds.len() / k]).collect();
    for _ in 0..6 {
        let mut acc = vec![[0.0f32; 4]; k];
        for s in &seeds {
            let j =
                (0..k).min_by(|&a, &b| d2(*s, cent[a]).total_cmp(&d2(*s, cent[b]))).unwrap_or(0);
            acc[j][0] += s[0];
            acc[j][1] += s[1];
            acc[j][2] += s[2];
            acc[j][3] += 1.0;
        }
        for (c, a) in cent.iter_mut().zip(&acc) {
            if a[3] > 0.0 {
                *c = [a[0] / a[3], a[1] / a[3], a[2] / a[3]];
            }
        }
    }
    // Eşik: tohumların kümelerine ortalama uzaklığından uyarlanır
    let spread = seeds
        .iter()
        .map(|s| cent.iter().map(|c| d2(*s, *c)).fold(f32::MAX, f32::min).sqrt())
        .sum::<f32>()
        / seeds.len() as f32;
    let tol = (spread * 2.5 + 28.0).min(110.0);
    let tol2 = tol * tol;
    let edge2 = (tol * 0.8).powi(2);
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % aw, i / aw);
        let ci = col(i);
        let mut visit = |j: usize| {
            if sel[j] {
                return;
            }
            let cj = col(j);
            // Komşular arası sert geçiş (kenar) büyümeyi durdurur
            if d2(ci, cj) > edge2 {
                return;
            }
            if cent.iter().any(|c| d2(cj, *c) <= tol2) {
                sel[j] = true;
                queue.push_back(j);
            }
        };
        if x > 0 {
            visit(i - 1);
        }
        if x + 1 < aw {
            visit(i + 1);
        }
        if y > 0 {
            visit(i - aw);
        }
        if y + 1 < ah {
            visit(i + aw);
        }
    }
    let data: Vec<u8> = sel.iter().map(|b| if *b { 255 } else { 0 }).collect();
    out.write_rect(&area, &data);
    out.prune();
    // Delikleri kapat (büyüt + daralt), kenarı hafif yumuşat
    let closed = grow(&grow(&out, 2), -2);
    let mut m = combine(Some(&closed), &out, SelOp::Add);
    m = feather(&m, 0.8);
    m
}

/// Kenarı iyileştir: seçimi görüntünün kenarlarına göre yumuşatır (yönlendirilmiş filtre,
/// He vd. 2010). `radius`: kenar arama yarıçapı, `smooth` 0..1 pürüzsüzlük, `feather` piksel,
/// `contrast` 0..1 kenarı sertleştirir, `shift` -1..1 kenarı dışa (+) / içe (−) 10 piksele dek
/// kaydırır.
pub fn refine(
    m: &Mask,
    guide: &crate::tile::Tiled<4>,
    radius: f32,
    smooth: f32,
    feather_px: f32,
    contrast: f32,
    shift: f32,
) -> Mask {
    let rad = radius.clamp(0.0, 250.0).round() as i32;
    // Kenar kaydırma: ±10 piksel büyüt / daralt
    let px = (shift.clamp(-1.0, 1.0) * 10.0).round() as i32;
    let shifted;
    let m = if px != 0 {
        shifted = grow(m, px);
        &shifted
    } else {
        m
    };
    let Some(b) = m.content_bounds() else { return m.clone() };
    let r = b.expand(rad * 2 + 4).intersect(&m.bounds());
    let (w, h) = (r.w as usize, r.h as usize);
    let mut p: Vec<f32> = m.read_rect(&r).iter().map(|v| *v as f32 / 255.0).collect();
    if rad >= 1 {
        let g = guide.read_rect(&r);
        let i_: Vec<f32> = g
            .chunks_exact(4)
            .map(|c| (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32) / 255.0)
            .collect();
        let bf = |v: &[f32]| -> Vec<f32> {
            let mut o = v.to_vec();
            box_blur_1d(&mut o, w, h, rad as usize, true);
            box_blur_1d(&mut o, w, h, rad as usize, false);
            o
        };
        let mean_i = bf(&i_);
        let mean_p = bf(&p);
        let ii: Vec<f32> = i_.iter().map(|v| v * v).collect();
        let ip: Vec<f32> = i_.iter().zip(&p).map(|(a, b)| a * b).collect();
        let corr_i = bf(&ii);
        let corr_ip = bf(&ip);
        let eps = (0.02 + smooth.clamp(0.0, 1.0) * 0.2).powi(2);
        let mut a = vec![0.0f32; w * h];
        let mut bb = vec![0.0f32; w * h];
        for k in 0..w * h {
            let var = corr_i[k] - mean_i[k] * mean_i[k];
            let cov = corr_ip[k] - mean_i[k] * mean_p[k];
            a[k] = cov / (var + eps);
            bb[k] = mean_p[k] - a[k] * mean_i[k];
        }
        let ma = bf(&a);
        let mb = bf(&bb);
        for k in 0..w * h {
            p[k] = (ma[k] * i_[k] + mb[k]).clamp(0.0, 1.0);
        }
    }
    // Sertleştir: eşik etrafında doğrusal germe
    let c = 1.0 + contrast.clamp(0.0, 1.0) * 12.0;
    for v in p.iter_mut() {
        *v = ((*v - 0.5) * c + 0.5).clamp(0.0, 1.0);
    }
    if feather_px >= 0.5 {
        let br = ((feather_px / 1.7).round() as usize).max(1);
        for _ in 0..3 {
            box_blur_1d(&mut p, w, h, br, true);
            box_blur_1d(&mut p, w, h, br, false);
        }
    }
    let mut out = m.clone();
    let data: Vec<u8> = p.iter().map(|v| (v * 255.0).round() as u8).collect();
    out.write_rect(&r, &data);
    out.prune();
    out
}

/// Ekran için dış hat: `step` piksellik ızgarada seçili (≥ 128) ve seçilmemiş hücreler arasındaki
/// kenarlar (tuval koordinatlarında doğru parçaları).
pub fn outline(m: &Mask, step: u32) -> Vec<((f32, f32), (f32, f32))> {
    let step = step.max(1) as i32;
    let Some(b) = m.content_bounds() else { return Vec::new() };
    let r = b.expand(step).intersect(&m.bounds());
    let gw = (r.w + step - 1) / step + 1;
    let gh = (r.h + step - 1) / step + 1;
    let on = |gx: i32, gy: i32| -> bool {
        if gx < 0 || gy < 0 || gx >= gw - 1 || gy >= gh - 1 {
            return false;
        }
        m.get(r.x + gx * step + step / 2, r.y + gy * step + step / 2)[0] >= 128
    };
    let s = step as f32;
    let mut segs = Vec::new();
    for gy in -1..gh {
        for gx in -1..gw {
            let a = on(gx, gy);
            let (x, y) = ((r.x + gx * step) as f32, (r.y + gy * step) as f32);
            if a != on(gx + 1, gy) {
                segs.push(((x + s, y), (x + s, y + s)));
            }
            if a != on(gx, gy + 1) {
                segs.push(((x, y + s), (x + s, y + s)));
            }
        }
    }
    let _ = TILE;
    segs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_and_ops() {
        let a = rect(100, 100, IRect::new(10, 10, 40, 40));
        let b = rect(100, 100, IRect::new(30, 30, 40, 40));
        let u = combine(Some(&a), &b, SelOp::Add);
        assert_eq!(u.get(15, 15), [255]);
        assert_eq!(u.get(65, 65), [255]);
        let i = combine(Some(&a), &b, SelOp::Intersect);
        assert_eq!(i.get(15, 15), [0]);
        assert_eq!(i.get(40, 40), [255]);
        let s = combine(Some(&a), &b, SelOp::Subtract);
        assert_eq!(s.get(40, 40), [0]);
        assert_eq!(s.get(15, 15), [255]);
        let inv = invert(&a);
        assert_eq!(inv.get(5, 5), [255]);
        assert_eq!(inv.get(20, 20), [0]);
        let e = ellipse(100, 100, IRect::new(0, 0, 100, 100));
        assert_eq!(e.get(50, 50), [255]);
        assert_eq!(e.get(1, 1), [0]);
        let tri = polygon(100, 100, &[(0.0, 0.0), (100.0, 0.0), (0.0, 100.0)]);
        assert_eq!(tri.get(10, 10), [255]);
        assert_eq!(tri.get(90, 90), [0]);
    }

    #[test]
    fn feather_grow_shrink_outline() {
        let a = rect(100, 100, IRect::new(40, 40, 20, 20));
        let f = feather(&a, 4.0);
        let edge = f.get(40, 50)[0];
        assert!(edge > 60 && edge < 200, "yumuşak kenar: {edge}");
        let g = grow(&a, 5);
        assert_eq!(g.get(36, 50), [255]);
        let s = grow(&a, -5);
        assert_eq!(s.get(42, 50), [0]);
        assert_eq!(s.get(50, 50), [255]);
        let segs = outline(&a, 1);
        assert_eq!(segs.len(), 80, "20×20 karenin çevresi");
    }

    #[test]
    fn quick_select_grows_to_edges() {
        use crate::tile::Tiled;
        // Gri zemin üstünde dokulu kırmızı daire; fırça dairenin içinde
        let mut img = Tiled::<4>::filled(120, 120, [200, 200, 200, 255]);
        for y in 0..120 {
            for x in 0..120 {
                let d = ((x as f32 - 60.0).powi(2) + (y as f32 - 60.0).powi(2)).sqrt();
                if d < 35.0 {
                    let n = ((x * 7 + y * 13) % 20) as u8;
                    img.set(x, y, [180 + n, 30 + n, 30, 255]);
                }
            }
        }
        let m = quick(&img, &[(55.0, 55.0), (65.0, 60.0)], 10.0);
        assert_eq!(m.get(60, 60)[0], 255);
        assert_eq!(m.get(60, 30)[0], 255, "dairenin kenarına kadar büyüdü");
        assert_eq!(m.get(10, 10)[0], 0, "zemin seçilmedi");
        assert_eq!(m.get(60, 98)[0], 0);
    }

    #[test]
    fn refine_follows_guide_edges() {
        use crate::tile::Tiled;
        // Görüntüde kenar x = 50'de; kaba seçim x = 44'te bitiyor
        let mut img = Tiled::<4>::filled(100, 60, [20, 20, 20, 255]);
        for y in 0..60 {
            for x in 50..100 {
                img.set(x, y, [230, 230, 230, 255]);
            }
        }
        let rough = rect(100, 60, IRect::new(0, 0, 47, 60));
        let m = refine(&rough, &img, 8.0, 0.0, 0.0, 0.5, 0.0);
        assert!(m.get(20, 30)[0] > 200, "iç seçili: {}", m.get(20, 30)[0]);
        assert!(m.get(80, 30)[0] < 40, "dış seçilmedi: {}", m.get(80, 30)[0]);
        // Kenar görüntü kenarına çekildi: 47..49 arası seçili kaldı
        assert!(m.get(48, 30)[0] > 128, "kenar görüntüye uydu: {}", m.get(48, 30)[0]);
        // Kaydırma: içe
        let shrunk = refine(&rough, &img, 0.0, 0.0, 0.0, 0.0, -1.0);
        assert!(shrunk.get(46, 30)[0] < shrunk.get(30, 30)[0]);
        // Yumuşatma kenarı yumuşatır
        let soft = refine(&rough, &img, 0.0, 0.0, 6.0, 0.0, 0.0);
        let e = soft.get(46, 30)[0];
        assert!(e > 20 && e < 235, "yumuşak kenar: {e}");
    }
}
