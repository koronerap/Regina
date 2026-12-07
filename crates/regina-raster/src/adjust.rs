//! Görüntü ayarları: parlaklık / kontrast, seviyeler, eğriler, ton / doygunluk, renk dengesi,
//! pozlama, canlılık, siyah-beyaz, ters çevir, posterleştir, eşik.
//!
//! Hepsi seçime saygılıdır (sonuç seçim kapsamıyla özgün piksele karıştırılır) ve döşemeler
//! paralel işlenir. Faz 13'te aynı fonksiyonlar ayar katmanlarını çalıştırır.

use crate::tile::{Mask, Tiled};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Bir ayar ve parametreleri (komut / betik / ajan için serileşir).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Adjustment {
    BrightnessContrast {
        brightness: f32,
        contrast: f32,
    },
    Levels {
        in_black: u8,
        in_white: u8,
        gamma: f32,
        out_black: u8,
        out_white: u8,
    },
    /// Ana eğri kontrol noktaları (0..255, artan x).
    Curves {
        points: Vec<(u8, u8)>,
    },
    HueSaturation {
        hue: f32,
        saturation: f32,
        lightness: f32,
    },
    ColorBalance {
        shadows: [f32; 3],
        midtones: [f32; 3],
        highlights: [f32; 3],
    },
    Exposure {
        exposure: f32,
        offset: f32,
        gamma: f32,
    },
    Vibrance {
        vibrance: f32,
        saturation: f32,
    },
    BlackWhite,
    Invert,
    Posterize {
        levels: u8,
    },
    Threshold {
        level: u8,
    },
}

impl Adjustment {
    pub fn label(&self) -> &'static str {
        match self {
            Adjustment::BrightnessContrast { .. } => "Parlaklık / kontrast",
            Adjustment::Levels { .. } => "Seviyeler",
            Adjustment::Curves { .. } => "Eğriler",
            Adjustment::HueSaturation { .. } => "Ton / doygunluk",
            Adjustment::ColorBalance { .. } => "Renk dengesi",
            Adjustment::Exposure { .. } => "Pozlama",
            Adjustment::Vibrance { .. } => "Canlılık",
            Adjustment::BlackWhite => "Siyah-beyaz",
            Adjustment::Invert => "Ters çevir",
            Adjustment::Posterize { .. } => "Posterleştir",
            Adjustment::Threshold { .. } => "Eşik",
        }
    }
}

#[inline]
fn srgb_to_lin(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

#[inline]
fn lin_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.max(0.0).powf(1.0 / 2.4) - 0.055 }
}

fn rgb_to_hsl(c: [f32; 3]) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    let l = (mx + mn) / 2.0;
    if (mx - mn).abs() < 1e-6 {
        return [0.0, 0.0, l];
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == c[0] {
        (c[1] - c[2]) / d + if c[1] < c[2] { 6.0 } else { 0.0 }
    } else if mx == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    [h / 6.0, s, l]
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    if s <= 0.0 {
        return [l; 3];
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f32| {
        t -= t.floor();
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0)]
}

/// Monoton kübik olmayan, Catmull-Rom tabanlı eğri LUT'u (uçlar kenetlenir).
pub fn curve_lut(points: &[(u8, u8)]) -> [u8; 256] {
    let mut pts: Vec<(f32, f32)> = points.iter().map(|&(x, y)| (x as f32, y as f32)).collect();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    pts.dedup_by(|a, b| a.0 == b.0);
    if pts.is_empty() {
        pts = vec![(0.0, 0.0), (255.0, 255.0)];
    }
    if pts.len() == 1 {
        let v = pts[0].1.clamp(0.0, 255.0) as u8;
        return [v; 256];
    }
    let mut lut = [0u8; 256];
    for (x, out) in lut.iter_mut().enumerate() {
        let x = x as f32;
        let y = if x <= pts[0].0 {
            pts[0].1
        } else if x >= pts[pts.len() - 1].0 {
            pts[pts.len() - 1].1
        } else {
            let i = pts.windows(2).position(|w| x >= w[0].0 && x <= w[1].0).unwrap_or(0);
            let (p1, p2) = (pts[i], pts[i + 1]);
            // Uçlarda hayalet nokta doğrusal uzatmayla: iki noktalı eğri doğru kalır
            let p0 = if i > 0 { pts[i - 1] } else { (2.0 * p1.0 - p2.0, 2.0 * p1.1 - p2.1) };
            let p3 =
                if i + 2 < pts.len() { pts[i + 2] } else { (2.0 * p2.0 - p1.0, 2.0 * p2.1 - p1.1) };
            let t = (x - p1.0) / (p2.0 - p1.0).max(1e-6);
            let (t2, t3) = (t * t, t * t * t);
            0.5 * (2.0 * p1.1
                + (-p0.1 + p2.1) * t
                + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
                + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3)
        };
        *out = y.round().clamp(0.0, 255.0) as u8;
    }
    lut
}

fn build_lut(f: impl Fn(f32) -> f32) -> [u8; 256] {
    let mut lut = [0u8; 256];
    for (i, o) in lut.iter_mut().enumerate() {
        *o = (f(i as f32 / 255.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    lut
}

/// Ayarı tek piksele uygulayan fonksiyon (düz alfa 0..1; alfa korunur).
pub fn pixel_fn(adj: &Adjustment) -> Box<dyn Fn([f32; 3]) -> [f32; 3] + Sync + Send> {
    match adj.clone() {
        Adjustment::BrightnessContrast { brightness, contrast } => {
            let c = contrast.clamp(-1.0, 1.0);
            let k = if c >= 0.0 { 1.0 / (1.0 - c * 0.99) } else { 1.0 + c };
            let lut = build_lut(move |v| (v + brightness * 0.5 - 0.5) * k + 0.5);
            Box::new(move |c| lut3(&lut, c))
        }
        Adjustment::Levels { in_black, in_white, gamma, out_black, out_white } => {
            let (ib, iw) = (
                in_black as f32 / 255.0,
                (in_white.max(in_black.saturating_add(1))) as f32 / 255.0,
            );
            let (ob, ow) = (out_black as f32 / 255.0, out_white as f32 / 255.0);
            let g = gamma.max(0.01);
            let lut = build_lut(move |v| {
                let t = ((v - ib) / (iw - ib)).clamp(0.0, 1.0).powf(1.0 / g);
                ob + (ow - ob) * t
            });
            Box::new(move |c| lut3(&lut, c))
        }
        Adjustment::Curves { points } => {
            let lut = curve_lut(&points);
            Box::new(move |c| lut3(&lut, c))
        }
        Adjustment::HueSaturation { hue, saturation, lightness } => Box::new(move |c| {
            let [h, s, l] = rgb_to_hsl(c);
            let h = h + hue / 360.0;
            let s = (s * (1.0 + saturation)).clamp(0.0, 1.0);
            let l =
                if lightness >= 0.0 { l + (1.0 - l) * lightness } else { l * (1.0 + lightness) };
            hsl_to_rgb(h, s, l)
        }),
        Adjustment::ColorBalance { shadows, midtones, highlights } => Box::new(move |c| {
            let l = (c[0] + c[1] + c[2]) / 3.0;
            let ws = (1.0 - l * 2.0).clamp(0.0, 1.0);
            let wh = (l * 2.0 - 1.0).clamp(0.0, 1.0);
            let wm = 1.0 - ws - wh;
            let mut o = c;
            for i in 0..3 {
                o[i] = (c[i] + (shadows[i] * ws + midtones[i] * wm + highlights[i] * wh) * 0.5)
                    .clamp(0.0, 1.0);
            }
            o
        }),
        Adjustment::Exposure { exposure, offset, gamma } => {
            let k = 2f32.powf(exposure);
            let g = gamma.max(0.01);
            let lut = build_lut(move |v| {
                lin_to_srgb((srgb_to_lin(v) * k + offset).max(0.0).powf(1.0 / g))
            });
            Box::new(move |c| lut3(&lut, c))
        }
        Adjustment::Vibrance { vibrance, saturation } => Box::new(move |c| {
            let [h, s, l] = rgb_to_hsl(c);
            // Canlılık: az doygun renklere daha çok etki eder
            let s = (s + vibrance * (1.0 - s) * s.max(0.15)).clamp(0.0, 1.0);
            hsl_to_rgb(h, (s * (1.0 + saturation)).clamp(0.0, 1.0), l)
        }),
        Adjustment::BlackWhite => Box::new(|c| {
            let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            [y; 3]
        }),
        Adjustment::Invert => Box::new(|c| [1.0 - c[0], 1.0 - c[1], 1.0 - c[2]]),
        Adjustment::Posterize { levels } => {
            let n = levels.max(2) as f32 - 1.0;
            Box::new(move |c| {
                [(c[0] * n).round() / n, (c[1] * n).round() / n, (c[2] * n).round() / n]
            })
        }
        Adjustment::Threshold { level } => {
            let t = level as f32 / 255.0;
            Box::new(move |c| {
                let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                [if y >= t { 1.0 } else { 0.0 }; 3]
            })
        }
    }
}

#[inline]
fn lut3(lut: &[u8; 256], c: [f32; 3]) -> [f32; 3] {
    let q = |v: f32| lut[(v.clamp(0.0, 1.0) * 255.0).round() as usize] as f32 / 255.0;
    [q(c[0]), q(c[1]), q(c[2])]
}

/// Ayarı katmana uygular (seçim kapsamıyla karıştırarak).
pub fn apply(img: &mut Tiled<4>, sel: Option<&Mask>, adj: &Adjustment) {
    map_pixels(img, sel, pixel_fn(adj).as_ref());
}

/// Her piksele `f`'i uygular; döşemeler paralel, seçim dışı korunur.
pub fn map_pixels(
    img: &mut Tiled<4>,
    sel: Option<&Mask>,
    f: &(dyn Fn([f32; 3]) -> [f32; 3] + Sync),
) {
    let keys = img.tile_keys();
    let results: Vec<((u32, u32), Vec<u8>)> = keys
        .par_iter()
        .filter_map(|&(tx, ty)| {
            let r = img.tile_rect(tx, ty);
            let mut px = img.read_rect(&r);
            let m = sel.map(|s| s.read_rect(&r));
            if m.as_ref().is_some_and(|m| m.iter().all(|v| *v == 0)) {
                return None;
            }
            for i in 0..px.len() / 4 {
                if px[i * 4 + 3] == 0 {
                    continue;
                }
                let k = m.as_ref().map(|m| m[i] as f32 / 255.0).unwrap_or(1.0);
                if k <= 0.0 {
                    continue;
                }
                let c = [
                    px[i * 4] as f32 / 255.0,
                    px[i * 4 + 1] as f32 / 255.0,
                    px[i * 4 + 2] as f32 / 255.0,
                ];
                let o = f(c);
                for ch in 0..3 {
                    let v = c[ch] + (o[ch] - c[ch]) * k;
                    px[i * 4 + ch] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
            Some(((tx, ty), px))
        })
        .collect();
    for ((tx, ty), px) in results {
        let r = img.tile_rect(tx, ty);
        img.write_rect(&r, &px);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invert_levels_curves_and_selection() {
        let mut img = Tiled::<4>::filled(300, 10, [100, 150, 200, 255]);
        apply(&mut img, None, &Adjustment::Invert);
        assert_eq!(img.get(5, 5), [155, 105, 55, 255]);
        let lut = curve_lut(&[(0, 0), (255, 255)]);
        assert_eq!(lut[77], 77, "kimlik eğrisi");
        let lut = curve_lut(&[(0, 255), (255, 0)]);
        assert_eq!(lut[0], 255);
        let mut img = Tiled::<4>::filled(10, 10, [128, 128, 128, 255]);
        apply(
            &mut img,
            None,
            &Adjustment::Levels {
                in_black: 128,
                in_white: 255,
                gamma: 1.0,
                out_black: 0,
                out_white: 255,
            },
        );
        assert_eq!(img.get(1, 1)[0], 0);
        // Seçim dışı değişmez
        let mut img = Tiled::<4>::filled(300, 10, [100, 100, 100, 255]);
        let mut sel = Mask::new(300, 10);
        sel.set(0, 0, [255]);
        apply(&mut img, Some(&sel), &Adjustment::Invert);
        assert_eq!(img.get(0, 0)[0], 155);
        assert_eq!(img.get(200, 5)[0], 100);
    }

    #[test]
    fn hue_saturation_roundtrip_and_bw() {
        let c = [0.8, 0.3, 0.1];
        let [h, s, l] = rgb_to_hsl(c);
        let back = hsl_to_rgb(h, s, l);
        assert!(back.iter().zip(c).all(|(a, b)| (a - b).abs() < 1e-4));
        let mut img = Tiled::<4>::filled(4, 4, [200, 40, 40, 255]);
        apply(&mut img, None, &Adjustment::BlackWhite);
        let p = img.get(0, 0);
        assert!(p[0] == p[1] && p[1] == p[2]);
        let mut img = Tiled::<4>::filled(4, 4, [200, 40, 40, 255]);
        apply(
            &mut img,
            None,
            &Adjustment::HueSaturation { hue: 120.0, saturation: 0.0, lightness: 0.0 },
        );
        let p = img.get(0, 0);
        assert!(p[1] > p[0] && p[1] > p[2], "kırmızı → yeşil: {p:?}");
    }
}
