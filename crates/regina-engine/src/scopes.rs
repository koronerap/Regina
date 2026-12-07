//! Video skopları: waveform, RGB parade, vektörskop ve histogram.
//!
//! Girdi, önizleme çıktısının RGBA8 kopyasıdır (ekran kodlu Rec.709). Çıktılar doğrudan
//! arayüzde çizilebilecek RGBA görüntüler veya kutu sayılarıdır.

/// Skop türleri.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum ScopeKind {
    #[default]
    Waveform,
    Parade,
    Vectorscope,
    Histogram,
}

impl ScopeKind {
    pub const ALL: [ScopeKind; 4] =
        [ScopeKind::Waveform, ScopeKind::Parade, ScopeKind::Vectorscope, ScopeKind::Histogram];

    pub fn label(self) -> &'static str {
        match self {
            ScopeKind::Waveform => "Dalga biçimi (parlaklık)",
            ScopeKind::Parade => "RGB sütunları",
            ScopeKind::Vectorscope => "Vektörskop",
            ScopeKind::Histogram => "Histogram",
        }
    }
}

/// Bir RGBA görüntüsü.
#[derive(Clone, Debug)]
pub struct ScopeImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[inline]
fn luma(r: u8, g: u8, b: u8) -> f32 {
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.0
}

/// Örnekleme adımı: büyük karelerde her pikseli işlememek için.
fn step_for(w: usize, h: usize) -> usize {
    ((w * h) as f64 / 250_000.0).sqrt().ceil().max(1.0) as usize
}

/// Sayım ızgarasını parlaklık görüntüsüne çevirir (karekök ölçekli).
fn counts_to_image(
    counts: &[u32],
    w: usize,
    h: usize,
    tint: impl Fn(usize) -> [f32; 3],
) -> ScopeImage {
    let max = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
    let mut rgba = vec![0u8; w * h * 4];
    for (i, c) in counts.iter().enumerate() {
        if *c == 0 {
            continue;
        }
        let v = ((*c as f32 / max).sqrt() * 1.6).min(1.0);
        let t = tint(i % w);
        rgba[i * 4] = (t[0] * v * 255.0) as u8;
        rgba[i * 4 + 1] = (t[1] * v * 255.0) as u8;
        rgba[i * 4 + 2] = (t[2] * v * 255.0) as u8;
        rgba[i * 4 + 3] = (v * 255.0).max(40.0) as u8;
    }
    ScopeImage { width: w, height: h, rgba }
}

/// Luma waveform: x = görüntü sütunu, y = parlaklık (üst = %100).
pub fn waveform(rgba: &[u8], w: usize, h: usize, out_w: usize, out_h: usize) -> ScopeImage {
    let mut counts = vec![0u32; out_w * out_h];
    let step = step_for(w, h);
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            let l = luma(rgba[i], rgba[i + 1], rgba[i + 2]);
            let ox = x * out_w / w.max(1);
            let oy = ((1.0 - l) * (out_h - 1) as f32).round() as usize;
            counts[oy.min(out_h - 1) * out_w + ox.min(out_w - 1)] += 1;
        }
    }
    counts_to_image(&counts, out_w, out_h, |_| [0.55, 1.0, 0.6])
}

/// RGB parade: kanallar yan yana üç waveform.
pub fn parade(rgba: &[u8], w: usize, h: usize, out_w: usize, out_h: usize) -> ScopeImage {
    let third = (out_w / 3).max(1);
    let out_w = third * 3;
    let mut counts = vec![0u32; out_w * out_h];
    let step = step_for(w, h);
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            let ox = x * third / w.max(1);
            for ch in 0..3 {
                let v = rgba[i + ch] as f32 / 255.0;
                let oy = ((1.0 - v) * (out_h - 1) as f32).round() as usize;
                counts[oy.min(out_h - 1) * out_w + ch * third + ox.min(third - 1)] += 1;
            }
        }
    }
    counts_to_image(&counts, out_w, out_h, move |x| match x / third {
        0 => [1.0, 0.35, 0.35],
        1 => [0.35, 1.0, 0.45],
        _ => [0.4, 0.55, 1.0],
    })
}

/// Rec.709 renk farkı (Cb, Cr), -0.5..0.5.
pub fn cbcr(r: f32, g: f32, b: f32) -> (f32, f32) {
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    ((b - y) / 1.8556, (r - y) / 1.5748)
}

/// Vektörskop: merkez = renksiz, açı = ton, uzaklık = doygunluk.
pub fn vectorscope(rgba: &[u8], w: usize, h: usize, size: usize) -> ScopeImage {
    let mut counts = vec![0u32; size * size];
    let step = step_for(w, h);
    let half = size as f32 * 0.5;
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            let (cb, cr) = cbcr(
                rgba[i] as f32 / 255.0,
                rgba[i + 1] as f32 / 255.0,
                rgba[i + 2] as f32 / 255.0,
            );
            // ±0.5 tam daireye
            let px = (half + cb * 2.0 * (half - 1.0)).round() as isize;
            let py = (half - cr * 2.0 * (half - 1.0)).round() as isize;
            if px >= 0 && py >= 0 && (px as usize) < size && (py as usize) < size {
                counts[py as usize * size + px as usize] += 1;
            }
        }
    }
    counts_to_image(&counts, size, size, |_| [0.9, 0.95, 0.9])
}

/// Kanal histogramları: [R, G, B, Luma] × 256 kutu.
pub fn histogram(rgba: &[u8], w: usize, h: usize) -> [[u32; 256]; 4] {
    let mut out = [[0u32; 256]; 4];
    let step = step_for(w, h);
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            for ch in 0..3 {
                out[ch][rgba[i + ch] as usize] += 1;
            }
            let l = (luma(rgba[i], rgba[i + 1], rgba[i + 2]) * 255.0).round() as usize;
            out[3][l.min(255)] += 1;
        }
    }
    out
}

/// Vektörskop hedef kutuları: %75 renk çubuklarının (R, Mg, B, Cy, G, Yl) konumları (Cb, Cr).
pub fn vectorscope_targets() -> [(&'static str, f32, f32); 6] {
    let t = |r: f32, g: f32, b: f32| cbcr(r * 0.75, g * 0.75, b * 0.75);
    let (r, mg, b, cy, g, yl) = (
        t(1.0, 0.0, 0.0),
        t(1.0, 0.0, 1.0),
        t(0.0, 0.0, 1.0),
        t(0.0, 1.0, 1.0),
        t(0.0, 1.0, 0.0),
        t(1.0, 1.0, 0.0),
    );
    [
        ("R", r.0, r.1),
        ("Mg", mg.0, mg.1),
        ("B", b.0, b.1),
        ("Cy", cy.0, cy.1),
        ("G", g.0, g.1),
        ("Yl", yl.0, yl.1),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let c = f(x, y);
                v.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        v
    }

    fn lit(img: &ScopeImage, x: usize, y: usize) -> bool {
        img.rgba[(y * img.width + x) * 4 + 3] > 0
    }

    #[test]
    fn waveform_places_black_and_white() {
        // Sol yarı siyah, sağ yarı beyaz
        let img = image(100, 50, |x, _| if x < 50 { [0, 0, 0] } else { [255, 255, 255] });
        let wf = waveform(&img, 100, 50, 100, 64);
        assert!(lit(&wf, 10, 63), "siyah altta");
        assert!(lit(&wf, 80, 0), "beyaz üstte");
        assert!(!lit(&wf, 10, 0) && !lit(&wf, 80, 63));
    }

    #[test]
    fn parade_separates_channels() {
        let img = image(60, 30, |_, _| [255, 0, 128]);
        let p = parade(&img, 60, 30, 90, 64);
        assert!(lit(&p, 10, 0), "R tepede");
        assert!(lit(&p, 40, 63), "G dipte");
        let mid = (63.0f32 * (1.0 - 128.0 / 255.0)).round() as usize;
        assert!(lit(&p, 70, mid), "B ortada");
    }

    #[test]
    fn vectorscope_and_histogram() {
        let grey = image(40, 40, |_, _| [128, 128, 128]);
        let v = vectorscope(&grey, 40, 40, 65);
        let c = 32.5f32.round() as usize;
        assert!(lit(&v, c, c), "gri merkezde");
        let red = image(40, 40, |_, _| [191, 0, 0]);
        let v = vectorscope(&red, 40, 40, 65);
        let (_, cb, cr) = vectorscope_targets()[0];
        let px = (32.5 + cb * 2.0 * 31.5).round() as usize;
        let py = (32.5 - cr * 2.0 * 31.5).round() as usize;
        assert!(lit(&v, px, py), "kırmızı %75 hedefinde");
        let h = histogram(&red, 40, 40);
        assert_eq!(h[0][191], 1600);
        assert_eq!(h[1][0], 1600);
    }
}
