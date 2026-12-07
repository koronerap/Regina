//! Karışım modları (W3C Compositing and Blending Level 1 + Photoshop'un ek modları).
//!
//! 8-bit belgelerde Photoshop gibi sRGB (gama) uzayında karıştırılır. Renkler 0..1, düz alfa.

use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Dissolve,
    Darken,
    Multiply,
    ColorBurn,
    LinearBurn,
    DarkerColor,
    Lighten,
    Screen,
    ColorDodge,
    LinearDodge,
    LighterColor,
    Overlay,
    SoftLight,
    HardLight,
    VividLight,
    LinearLight,
    PinLight,
    HardMix,
    Difference,
    Exclusion,
    Subtract,
    Divide,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    /// Menü sırası (Photoshop gruplarıyla).
    pub const ALL: [BlendMode; 27] = [
        BlendMode::Normal,
        BlendMode::Dissolve,
        BlendMode::Darken,
        BlendMode::Multiply,
        BlendMode::ColorBurn,
        BlendMode::LinearBurn,
        BlendMode::DarkerColor,
        BlendMode::Lighten,
        BlendMode::Screen,
        BlendMode::ColorDodge,
        BlendMode::LinearDodge,
        BlendMode::LighterColor,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::HardLight,
        BlendMode::VividLight,
        BlendMode::LinearLight,
        BlendMode::PinLight,
        BlendMode::HardMix,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Subtract,
        BlendMode::Divide,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];

    /// Arayüz adı (Türkçe anahtar; çeviri uygulamada).
    pub fn label(self) -> &'static str {
        use BlendMode::*;
        match self {
            Normal => "Normal",
            Dissolve => "Dağıt",
            Darken => "Koyulaştır",
            Multiply => "Çarp",
            ColorBurn => "Renk yanığı",
            LinearBurn => "Doğrusal yanık",
            DarkerColor => "Koyu renk",
            Lighten => "Açıklaştır",
            Screen => "Ekran",
            ColorDodge => "Renk soldurma",
            LinearDodge => "Doğrusal soldurma (Ekle)",
            LighterColor => "Açık renk",
            Overlay => "Bindirme",
            SoftLight => "Yumuşak ışık",
            HardLight => "Sert ışık",
            VividLight => "Canlı ışık",
            LinearLight => "Doğrusal ışık",
            PinLight => "İğne ışık",
            HardMix => "Sert karışım",
            Difference => "Fark",
            Exclusion => "Dışlama",
            Subtract => "Çıkar",
            Divide => "Böl",
            Hue => "Ton",
            Saturation => "Doygunluk",
            Color => "Renk",
            Luminosity => "Parlaklık",
        }
    }

    /// Menüde bu moddan önce ayırıcı var mı (Photoshop grupları).
    pub fn starts_group(self) -> bool {
        use BlendMode::*;
        matches!(self, Darken | Lighten | Overlay | Difference | Hue)
    }
}

#[inline]
fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn clip_color(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut o = c;
    if n < 0.0 {
        for v in &mut o {
            *v = l + (*v - l) * l / (l - n).max(1e-6);
        }
    }
    if x > 1.0 {
        for v in &mut o {
            *v = l + (*v - l) * (1.0 - l) / (x - l).max(1e-6);
        }
    }
    o
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (mut i_max, mut i_min) = (0, 0);
    for i in 1..3 {
        if c[i] > c[i_max] {
            i_max = i;
        }
        if c[i] < c[i_min] {
            i_min = i;
        }
    }
    if i_max == i_min {
        return [0.0; 3];
    }
    let i_mid = 3 - i_max - i_min;
    let mut o = [0.0; 3];
    let range = c[i_max] - c[i_min];
    o[i_mid] = (c[i_mid] - c[i_min]) * s / range;
    o[i_max] = s;
    o[i_min] = 0.0;
    o
}

#[inline]
fn separable(mode: BlendMode, b: f32, s: f32) -> f32 {
    use BlendMode::*;
    match mode {
        Normal | Dissolve => s,
        Darken => b.min(s),
        Multiply => b * s,
        ColorBurn => {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - b) / s).min(1.0)
            }
        }
        LinearBurn => (b + s - 1.0).max(0.0),
        Lighten => b.max(s),
        Screen => b + s - b * s,
        ColorDodge => {
            if b <= 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }
        LinearDodge => (b + s).min(1.0),
        Overlay => hard_light(s, b),
        SoftLight => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        HardLight => hard_light(b, s),
        VividLight => {
            if s <= 0.5 {
                separable(ColorBurn, b, 2.0 * s)
            } else {
                separable(ColorDodge, b, 2.0 * (s - 0.5))
            }
        }
        LinearLight => (b + 2.0 * s - 1.0).clamp(0.0, 1.0),
        PinLight => {
            if s <= 0.5 {
                b.min(2.0 * s)
            } else {
                b.max(2.0 * s - 1.0)
            }
        }
        HardMix => {
            if separable(VividLight, b, s) < 0.5 {
                0.0
            } else {
                1.0
            }
        }
        Difference => (b - s).abs(),
        Exclusion => b + s - 2.0 * b * s,
        Subtract => (b - s).max(0.0),
        Divide => {
            if s <= 0.0 {
                if b > 0.0 { 1.0 } else { 0.0 }
            } else {
                (b / s).min(1.0)
            }
        }
        DarkerColor | LighterColor | Hue | Saturation | Color | Luminosity => s,
    }
}

#[inline]
fn hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 { b * 2.0 * s } else { separable(BlendMode::Screen, b, 2.0 * s - 1.0) }
}

/// Karışım fonksiyonu B(Cb, Cs): yalnız renk, alfa ayrı işlenir.
pub fn blend_rgb(mode: BlendMode, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    use BlendMode::*;
    match mode {
        Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        Color => set_lum(s, lum(b)),
        Luminosity => set_lum(b, lum(s)),
        DarkerColor => {
            if lum(s) < lum(b) {
                s
            } else {
                b
            }
        }
        LighterColor => {
            if lum(s) > lum(b) {
                s
            } else {
                b
            }
        }
        _ => {
            [separable(mode, b[0], s[0]), separable(mode, b[1], s[1]), separable(mode, b[2], s[2])]
        }
    }
}

/// Kaynağı (`src`, düz alfa) zeminin (`dst`) üstüne verilen modla ve opaklıkla birleştirir.
/// W3C: `Cs' = (1 - αb)·Cs + αb·B(Cb, Cs)`, ardından kaynak-üstüne (source-over).
#[inline]
pub fn composite(mode: BlendMode, dst: [f32; 4], src: [f32; 4], opacity: f32) -> [f32; 4] {
    let a_s = src[3] * opacity;
    if a_s <= 0.0 {
        return dst;
    }
    let a_b = dst[3];
    let a_o = a_s + a_b * (1.0 - a_s);
    if a_o <= 0.0 {
        return [0.0; 4];
    }
    let cb = [dst[0], dst[1], dst[2]];
    let cs = [src[0], src[1], src[2]];
    let mixed = if a_b > 0.0 && mode != BlendMode::Normal {
        let bl = blend_rgb(mode, cb, cs);
        [
            (1.0 - a_b) * cs[0] + a_b * bl[0],
            (1.0 - a_b) * cs[1] + a_b * bl[1],
            (1.0 - a_b) * cs[2] + a_b * bl[2],
        ]
    } else {
        cs
    };
    let k = 1.0 / a_o;
    [
        (a_s * mixed[0] + a_b * cb[0] * (1.0 - a_s)) * k,
        (a_s * mixed[1] + a_b * cb[1] * (1.0 - a_s)) * k,
        (a_s * mixed[2] + a_b * cb[2] * (1.0 - a_s)) * k,
        a_o,
    ]
}

#[inline]
pub fn to_f(p: [u8; 4]) -> [f32; 4] {
    const K: f32 = 1.0 / 255.0;
    [p[0] as f32 * K, p[1] as f32 * K, p[2] as f32 * K, p[3] as f32 * K]
}

#[inline]
pub fn to_u8(p: [f32; 4]) -> [u8; 4] {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [q(p[0]), q(p[1]), q(p[2]), q(p[3])]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn normal_over_and_opacity() {
        let red = [1.0, 0.0, 0.0, 1.0];
        let blue = [0.0, 0.0, 1.0, 1.0];
        assert!(approx(composite(BlendMode::Normal, blue, red, 1.0), red));
        assert!(approx(composite(BlendMode::Normal, blue, red, 0.5), [0.5, 0.0, 0.5, 1.0]));
        // Saydam zemin üstünde mod etkisizdir (kaynak olduğu gibi)
        assert!(approx(composite(BlendMode::Multiply, [0.0; 4], red, 1.0), red));
    }

    #[test]
    fn known_mode_values() {
        let b = [0.5, 0.5, 0.5];
        let s = [0.5, 0.5, 0.5];
        assert!((blend_rgb(BlendMode::Multiply, b, s)[0] - 0.25).abs() < 1e-4);
        assert!((blend_rgb(BlendMode::Screen, b, s)[0] - 0.75).abs() < 1e-4);
        assert!((blend_rgb(BlendMode::Difference, [0.8; 3], [0.3; 3])[0] - 0.5).abs() < 1e-4);
        assert!((blend_rgb(BlendMode::LinearDodge, [0.7; 3], [0.6; 3])[0] - 1.0).abs() < 1e-4);
        // Parlaklık modu: zeminin rengi, kaynağın parlaklığı
        let out = blend_rgb(BlendMode::Luminosity, [1.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        assert!((lum(out) - 1.0).abs() < 1e-3);
        // Her mod 0..1 içinde kalır
        for m in BlendMode::ALL {
            for bv in [0.0, 0.2, 0.5, 0.9, 1.0] {
                for sv in [0.0, 0.3, 0.5, 0.8, 1.0] {
                    let o = blend_rgb(m, [bv, 1.0 - bv, 0.5], [sv, 0.4, 1.0 - sv]);
                    assert!(o.iter().all(|v| (-1e-4..=1.0001).contains(v)), "{m:?} {o:?}");
                }
            }
        }
    }
}
