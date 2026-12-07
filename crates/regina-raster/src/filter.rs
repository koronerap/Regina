//! CPU filtreleri: Gauss bulanıklığı, keskinleştirme (keskinlik maskesi), gürültü ekle, mozaik.
//!
//! GPU'da çalışan video efektlerinin tamamı da görsel filtresi olarak kullanılır (uygulama
//! katmanı); bunlar GPU olmadan da çalışan temel filtrelerdir. Seçime saygılıdır.

use crate::rect::IRect;
use crate::select::box_blur_1d;
use crate::tile::{Mask, Tiled};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Filter {
    GaussianBlur { radius: f32 },
    UnsharpMask { amount: f32, radius: f32, threshold: u8 },
    AddNoise { amount: f32, monochrome: bool, seed: u32 },
    Pixelate { cell: u32 },
}

impl Filter {
    pub fn label(&self) -> &'static str {
        match self {
            Filter::GaussianBlur { .. } => "Gauss bulanıklığı",
            Filter::UnsharpMask { .. } => "Keskinleştir (keskinlik maskesi)",
            Filter::AddNoise { .. } => "Gürültü ekle",
            Filter::Pixelate { .. } => "Mozaik",
        }
    }
}

/// İşlenecek bölge: seçim ya da içerik sınırları, `pad` kadar genişletilmiş.
fn work_rect(img: &Tiled<4>, sel: Option<&Mask>, pad: i32) -> IRect {
    let base = match sel {
        Some(s) => s.content_bounds(),
        None => img.content_bounds(),
    };
    base.map(|b| b.expand(pad).intersect(&img.bounds())).unwrap_or(IRect::EMPTY)
}

/// Önceden çarpılmış f32 tamponla çalışır, sonucu seçim kapsamıyla karıştırıp yazar.
fn process(
    img: &mut Tiled<4>,
    sel: Option<&Mask>,
    pad: i32,
    f: impl FnOnce(&mut [f32], usize, usize, IRect),
) {
    let r = work_rect(img, sel, pad);
    if r.is_empty() {
        return;
    }
    let src = img.read_rect(&r);
    let mut buf: Vec<f32> = Vec::with_capacity(src.len());
    for p in src.chunks_exact(4) {
        let a = p[3] as f32 / 255.0;
        buf.extend_from_slice(&[p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, p[3] as f32]);
    }
    f(&mut buf, r.w as usize, r.h as usize, r);
    let m = sel.map(|s| s.read_rect(&r));
    let mut out = src.clone();
    for i in 0..src.len() / 4 {
        let k = m.as_ref().map(|m| m[i] as f32 / 255.0).unwrap_or(1.0);
        if k <= 0.0 {
            continue;
        }
        let a = buf[i * 4 + 3];
        let new = if a <= 0.5 {
            [0.0; 4]
        } else {
            [buf[i * 4] * 255.0 / a, buf[i * 4 + 1] * 255.0 / a, buf[i * 4 + 2] * 255.0 / a, a]
        };
        for c in 0..4 {
            let old = src[i * 4 + c] as f32;
            out[i * 4 + c] = (old + (new[c] - old) * k).round().clamp(0.0, 255.0) as u8;
        }
    }
    img.write_rect(&r, &out);
    img.prune();
}

fn blur_channels(buf: &mut [f32], w: usize, h: usize, radius: f32) {
    let br = ((radius / 1.7).round() as usize).max(1);
    let mut plane = vec![0f32; w * h];
    for c in 0..4 {
        for (i, v) in plane.iter_mut().enumerate() {
            *v = buf[i * 4 + c];
        }
        for _ in 0..3 {
            box_blur_1d(&mut plane, w, h, br, true);
            box_blur_1d(&mut plane, w, h, br, false);
        }
        for (i, v) in plane.iter().enumerate() {
            buf[i * 4 + c] = *v;
        }
    }
}

pub fn apply(img: &mut Tiled<4>, sel: Option<&Mask>, filter: &Filter) {
    match *filter {
        Filter::GaussianBlur { radius } => {
            if radius < 0.5 {
                return;
            }
            process(img, sel, (radius * 3.0) as i32, |buf, w, h, _| {
                blur_channels(buf, w, h, radius)
            });
        }
        Filter::UnsharpMask { amount, radius, threshold } => {
            process(img, sel, (radius * 3.0) as i32, |buf, w, h, _| {
                let orig = buf.to_vec();
                let mut blurred = buf.to_vec();
                blur_channels(&mut blurred, w, h, radius.max(0.5));
                for i in 0..w * h {
                    for c in 0..3 {
                        let d = orig[i * 4 + c] - blurred[i * 4 + c];
                        if d.abs() >= threshold as f32 * orig[i * 4 + 3] / 255.0 {
                            buf[i * 4 + c] =
                                (orig[i * 4 + c] + d * amount).clamp(0.0, orig[i * 4 + 3]);
                        }
                    }
                }
            });
        }
        Filter::AddNoise { amount, monochrome, seed } => {
            process(img, sel, 0, |buf, w, h, r| {
                for y in 0..h {
                    for x in 0..w {
                        let i = y * w + x;
                        let a = buf[i * 4 + 3];
                        if a <= 0.0 {
                            continue;
                        }
                        for c in 0..3 {
                            let ch = if monochrome { 0 } else { c as u32 };
                            let n = noise(
                                (r.x + x as i32) as u32,
                                (r.y + y as i32) as u32,
                                seed.wrapping_add(ch * 7919),
                            );
                            buf[i * 4 + c] = (buf[i * 4 + c] + n * amount * a).clamp(0.0, a);
                        }
                    }
                }
            });
        }
        Filter::Pixelate { cell } => {
            let cell = cell.max(2) as usize;
            process(img, sel, cell as i32, |buf, w, h, r| {
                // Hücreler tuval ızgarasına hizalı
                let ox = (r.x as usize) % cell;
                let oy = (r.y as usize) % cell;
                let mut y0 = 0usize;
                while y0 < h {
                    let y1 = if y0 == 0 { (cell - oy).min(h) } else { (y0 + cell).min(h) };
                    let mut x0 = 0usize;
                    while x0 < w {
                        let x1 = if x0 == 0 { (cell - ox).min(w) } else { (x0 + cell).min(w) };
                        let mut acc = [0f32; 4];
                        let n = ((y1 - y0) * (x1 - x0)) as f32;
                        for y in y0..y1 {
                            for x in x0..x1 {
                                for c in 0..4 {
                                    acc[c] += buf[(y * w + x) * 4 + c];
                                }
                            }
                        }
                        for y in y0..y1 {
                            for x in x0..x1 {
                                for c in 0..4 {
                                    buf[(y * w + x) * 4 + c] = acc[c] / n;
                                }
                            }
                        }
                        x0 = x1;
                    }
                    y0 = y1;
                }
            });
        }
    }
}

/// -0.5..0.5 arası kararlı gürültü.
fn noise(x: u32, y: u32, seed: u32) -> f32 {
    let mut h =
        x.wrapping_mul(0x8DA6_B343) ^ y.wrapping_mul(0xD816_3841) ^ seed.wrapping_mul(0xCB1A_B31F);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5BD1_E995);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0 - 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_spreads_and_keeps_flat_areas() {
        let mut img = Tiled::<4>::filled(60, 60, [255, 255, 255, 255]);
        for y in 0..60 {
            for x in 30..60 {
                img.set(x, y, [0, 0, 0, 255]);
            }
        }
        apply(&mut img, None, &Filter::GaussianBlur { radius: 4.0 });
        let edge = img.get(30, 30)[0];
        assert!(edge > 40 && edge < 200, "kenar yumuşadı: {edge}");
        assert!(img.get(2, 30)[0] > 250, "düz alan aynı");
    }

    #[test]
    fn pixelate_and_noise_respect_alpha() {
        let mut img = Tiled::<4>::new(16, 16);
        img.set(0, 0, [255, 0, 0, 255]);
        apply(&mut img, None, &Filter::Pixelate { cell: 4 });
        assert_eq!(img.get(1, 1), img.get(0, 0));
        let mut img = Tiled::<4>::new(16, 16);
        img.set(3, 3, [100, 100, 100, 255]);
        apply(&mut img, None, &Filter::AddNoise { amount: 0.5, monochrome: true, seed: 1 });
        assert_eq!(img.get(10, 10)[3], 0, "saydam alan saydam kalır");
    }
}
