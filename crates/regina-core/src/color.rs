//! Renk yönetimi: kaynak renk uzayları, gamut dönüşüm matrisleri ve transfer fonksiyonları.
//!
//! OCIO yapılandırması yerine yaygın kamera / yayın uzayları yerleşik olarak tanımlıdır.
//! Çalışma uzayı doğrusal Rec.709 primerleridir; SDR referans beyazı 1.0'dır
//! (HDR'de 203 nit, BT.2408).

use serde::{Deserialize, Serialize};

/// SDR referans beyazının HDR'deki parlaklığı (nit), BT.2408.
pub const REFERENCE_WHITE_NITS: f32 = 203.0;

/// Kaynak renk uzayı (primerler + transfer).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ColorSpace {
    /// Rec.709 / sRGB benzeri SDR video (varsayılan).
    #[default]
    Rec709,
    Srgb,
    DisplayP3,
    Rec2020,
    Rec2100Pq,
    Rec2100Hlg,
    SLog3SGamut3Cine,
    LogC3Awg3,
    VLogVGamut,
    LinearRec709,
}

/// Renk primerleri (D65 beyaz noktası).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Gamut {
    Rec709,
    Rec2020,
    P3D65,
    SGamut3Cine,
    AwG3,
    VGamut,
}

/// Transfer fonksiyonu kodları (shader ile aynı).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Transfer {
    Srgb = 0,
    Bt1886 = 1,
    Pq = 2,
    Hlg = 3,
    SLog3 = 4,
    LogC3 = 5,
    VLog = 6,
    Linear = 7,
}

impl ColorSpace {
    pub const ALL: [ColorSpace; 10] = [
        ColorSpace::Rec709,
        ColorSpace::Srgb,
        ColorSpace::DisplayP3,
        ColorSpace::Rec2020,
        ColorSpace::Rec2100Pq,
        ColorSpace::Rec2100Hlg,
        ColorSpace::SLog3SGamut3Cine,
        ColorSpace::LogC3Awg3,
        ColorSpace::VLogVGamut,
        ColorSpace::LinearRec709,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ColorSpace::Rec709 => "Rec.709 (SDR)",
            ColorSpace::Srgb => "sRGB",
            ColorSpace::DisplayP3 => "Display P3",
            ColorSpace::Rec2020 => "Rec.2020 (SDR)",
            ColorSpace::Rec2100Pq => "Rec.2100 PQ (HDR10)",
            ColorSpace::Rec2100Hlg => "Rec.2100 HLG",
            ColorSpace::SLog3SGamut3Cine => "Sony S-Log3 / S-Gamut3.Cine",
            ColorSpace::LogC3Awg3 => "ARRI LogC3 / AWG3",
            ColorSpace::VLogVGamut => "Panasonic V-Log / V-Gamut",
            ColorSpace::LinearRec709 => "Doğrusal Rec.709",
        }
    }

    pub fn gamut(self) -> Gamut {
        match self {
            ColorSpace::Rec709 | ColorSpace::Srgb | ColorSpace::LinearRec709 => Gamut::Rec709,
            ColorSpace::DisplayP3 => Gamut::P3D65,
            ColorSpace::Rec2020 | ColorSpace::Rec2100Pq | ColorSpace::Rec2100Hlg => Gamut::Rec2020,
            ColorSpace::SLog3SGamut3Cine => Gamut::SGamut3Cine,
            ColorSpace::LogC3Awg3 => Gamut::AwG3,
            ColorSpace::VLogVGamut => Gamut::VGamut,
        }
    }

    pub fn transfer(self) -> Transfer {
        match self {
            ColorSpace::Srgb | ColorSpace::DisplayP3 => Transfer::Srgb,
            ColorSpace::Rec709 | ColorSpace::Rec2020 => Transfer::Bt1886,
            ColorSpace::Rec2100Pq => Transfer::Pq,
            ColorSpace::Rec2100Hlg => Transfer::Hlg,
            ColorSpace::SLog3SGamut3Cine => Transfer::SLog3,
            ColorSpace::LogC3Awg3 => Transfer::LogC3,
            ColorSpace::VLogVGamut => Transfer::VLog,
            ColorSpace::LinearRec709 => Transfer::Linear,
        }
    }

    pub fn is_hdr(self) -> bool {
        matches!(self, ColorSpace::Rec2100Pq | ColorSpace::Rec2100Hlg)
    }

    pub fn is_log(self) -> bool {
        matches!(
            self,
            ColorSpace::SLog3SGamut3Cine | ColorSpace::LogC3Awg3 | ColorSpace::VLogVGamut
        )
    }

    /// Çalışma uzayına dönüşüm gerekli mi (Rec.709 / sRGB ekranda olduğu gibi gösterilir).
    pub fn needs_transform(self) -> bool {
        !matches!(self, ColorSpace::Rec709 | ColorSpace::Srgb)
    }

    /// FFmpeg renk etiketlerinden tahmin (`color_primaries`, `color_trc` adları).
    pub fn from_tags(primaries: &str, transfer: &str) -> Option<ColorSpace> {
        let p = primaries.to_ascii_lowercase();
        let t = transfer.to_ascii_lowercase();
        if t.contains("smpte2084") || t.contains("pq") {
            return Some(ColorSpace::Rec2100Pq);
        }
        if t.contains("arib") || t.contains("hlg") || t.contains("b67") {
            return Some(ColorSpace::Rec2100Hlg);
        }
        if t.contains("linear") {
            return Some(ColorSpace::LinearRec709);
        }
        if p.contains("2020") {
            return Some(ColorSpace::Rec2020);
        }
        if p.contains("smpte432") || p.contains("p3") {
            return Some(ColorSpace::DisplayP3);
        }
        if t.contains("iec61966") || t.contains("srgb") {
            return Some(ColorSpace::Srgb);
        }
        None
    }
}

type Mat3 = [[f32; 3]; 3];

fn primaries(g: Gamut) -> [(f64, f64); 3] {
    match g {
        Gamut::Rec709 => [(0.64, 0.33), (0.30, 0.60), (0.15, 0.06)],
        Gamut::Rec2020 => [(0.708, 0.292), (0.170, 0.797), (0.131, 0.046)],
        Gamut::P3D65 => [(0.680, 0.320), (0.265, 0.690), (0.150, 0.060)],
        Gamut::SGamut3Cine => [(0.766, 0.275), (0.225, 0.800), (0.089, -0.087)],
        Gamut::AwG3 => [(0.684, 0.313), (0.221, 0.848), (0.0861, -0.102)],
        Gamut::VGamut => [(0.730, 0.280), (0.165, 0.840), (0.100, -0.030)],
    }
}

const D65: (f64, f64) = (0.3127, 0.3290);

fn inv3(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    let k = 1.0 / det;
    [
        [(e * i - f * h) * k, (c * h - b * i) * k, (b * f - c * e) * k],
        [(f * g - d * i) * k, (a * i - c * g) * k, (c * d - a * f) * k],
        [(d * h - e * g) * k, (b * g - a * h) * k, (a * e - b * d) * k],
    ]
}

fn mul3(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

/// Primerlerden RGB → XYZ matrisi.
fn rgb_to_xyz(g: Gamut) -> [[f64; 3]; 3] {
    let p = primaries(g);
    let xyz = |(x, y): (f64, f64)| [x / y, 1.0, (1.0 - x - y) / y];
    let (r, gg, b) = (xyz(p[0]), xyz(p[1]), xyz(p[2]));
    let m = [[r[0], gg[0], b[0]], [r[1], gg[1], b[1]], [r[2], gg[2], b[2]]];
    let w = xyz(D65);
    let mi = inv3(m);
    let s = [
        mi[0][0] * w[0] + mi[0][1] * w[1] + mi[0][2] * w[2],
        mi[1][0] * w[0] + mi[1][1] * w[1] + mi[1][2] * w[2],
        mi[2][0] * w[0] + mi[2][1] * w[1] + mi[2][2] * w[2],
    ];
    let mut out = m;
    for row in &mut out {
        for (j, v) in row.iter_mut().enumerate() {
            *v *= s[j];
        }
    }
    out
}

/// `from` gamutundan `to` gamutuna doğrusal RGB matrisi.
pub fn gamut_matrix(from: Gamut, to: Gamut) -> Mat3 {
    let m = mul3(inv3(rgb_to_xyz(to)), rgb_to_xyz(from));
    m.map(|r| r.map(|v| v as f32))
}

// --- Transfer fonksiyonları (CPU eşdeğerleri; shader ile aynı formüller) ---

pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.max(0.0).powf(1.0 / 2.4) - 0.055 }
}

const PQ_M1: f32 = 0.159_301_76;
const PQ_M2: f32 = 78.843_75;
const PQ_C1: f32 = 0.835_937_5;
const PQ_C2: f32 = 18.851_563;
const PQ_C3: f32 = 18.6875;

/// PQ kodlama: mutlak parlaklık (nit) → sinyal.
pub fn pq_encode(nits: f32) -> f32 {
    let y = (nits / 10_000.0).clamp(0.0, 1.0).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
}

/// PQ çözme: sinyal → nit.
pub fn pq_decode(e: f32) -> f32 {
    let p = e.clamp(0.0, 1.0).powf(1.0 / PQ_M2);
    ((p - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1) * 10_000.0
}

const HLG_A: f32 = 0.178_832_77;
const HLG_B: f32 = 0.284_668_92;
const HLG_C: f32 = 0.559_910_7;

/// HLG OETF: sahne ışığı (0..1) → sinyal.
pub fn hlg_oetf(e: f32) -> f32 {
    let e = e.max(0.0);
    if e <= 1.0 / 12.0 { (3.0 * e).sqrt() } else { HLG_A * (12.0 * e - HLG_B).ln() + HLG_C }
}

pub fn hlg_inverse_oetf(v: f32) -> f32 {
    if v <= 0.5 { v * v / 3.0 } else { (((v - HLG_C) / HLG_A).exp() + HLG_B) / 12.0 }
}

/// Sony S-Log3 → sahne doğrusal.
pub fn slog3_to_linear(x: f32) -> f32 {
    if x >= 171.210_3 / 1023.0 {
        10f32.powf((x * 1023.0 - 420.0) / 261.5) * (0.18 + 0.01) - 0.01
    } else {
        (x * 1023.0 - 95.0) * 0.01125 / (171.210_3 - 95.0)
    }
}

/// ARRI LogC3 (EI 800) → sahne doğrusal.
pub fn logc3_to_linear(x: f32) -> f32 {
    let (cut, a, b, c, d, e, f) =
        (0.010_591, 5.555_556, 0.052_272, 0.247_190, 0.385_537, 5.367_655, 0.092_809);
    if x > e * cut + f { (10f32.powf((x - d) / c) - b) / a } else { (x - f) / e }
}

/// Panasonic V-Log → sahne doğrusal.
pub fn vlog_to_linear(x: f32) -> f32 {
    let (b, c, d) = (0.008_73, 0.241_514, 0.598_206);
    if x < 0.181 { (x - 0.125) / 5.6 } else { 10f32.powf((x - d) / c) - b }
}

/// Bir kaynak değerini çalışma uzayına (doğrusal, SDR beyaz = 1) çevirir (yalnızca transfer).
pub fn decode(t: Transfer, v: f32) -> f32 {
    match t {
        Transfer::Srgb => srgb_to_linear(v),
        Transfer::Bt1886 => v.max(0.0).powf(2.4),
        Transfer::Pq => pq_decode(v) / REFERENCE_WHITE_NITS,
        // 1000 nit ekran, sistem gaması 1.2 (kanal başına yaklaşık OOTF)
        Transfer::Hlg => hlg_inverse_oetf(v).powf(1.2) * 1000.0 / REFERENCE_WHITE_NITS,
        Transfer::SLog3 => slog3_to_linear(v),
        Transfer::LogC3 => logc3_to_linear(v),
        Transfer::VLog => vlog_to_linear(v),
        Transfer::Linear => v,
    }
}

/// Dışa aktarma çıktı dönüşümü.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum OutputTransform {
    /// Rec.709 SDR (önizleme ve standart dışa aktarma).
    #[default]
    Sdr,
    /// Rec.2100 PQ (HDR10).
    Pq,
    /// Rec.2100 HLG.
    Hlg,
}

impl OutputTransform {
    pub fn code(self) -> f32 {
        match self {
            OutputTransform::Sdr => 0.0,
            OutputTransform::Pq => 1.0,
            OutputTransform::Hlg => 2.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn rec2020_to_709_matches_reference() {
        let m = gamut_matrix(Gamut::Rec2020, Gamut::Rec709);
        // ITU-R BT.2087 ters matrisi
        let r =
            [[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]];
        for i in 0..3 {
            for j in 0..3 {
                assert!(close(m[i][j], r[i][j], 2e-3), "{i}{j}: {} vs {}", m[i][j], r[i][j]);
            }
        }
        // Beyaz korunur
        let id = gamut_matrix(Gamut::Rec709, Gamut::Rec709);
        for (i, row) in id.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                assert!(close(*v, if i == j { 1.0 } else { 0.0 }, 1e-5));
            }
        }
        for g in [Gamut::P3D65, Gamut::SGamut3Cine, Gamut::AwG3, Gamut::VGamut] {
            let m = gamut_matrix(g, Gamut::Rec709);
            for row in m {
                assert!(close(row.iter().sum::<f32>(), 1.0, 1e-4), "{g:?} beyaz");
            }
        }
    }

    #[test]
    fn transfer_functions_roundtrip_and_reference_points() {
        for v in [0.0, 0.01, 0.2, 0.5, 0.9, 1.0] {
            assert!(close(linear_to_srgb(srgb_to_linear(v)), v, 1e-5));
            assert!(close(hlg_oetf(hlg_inverse_oetf(v)), v, 1e-4));
        }
        // BT.2408: referans beyaz 203 nit ≈ %58 PQ, %75 HLG
        assert!(close(pq_encode(203.0), 0.58, 0.01), "{}", pq_encode(203.0));
        assert!(close(pq_decode(pq_encode(1000.0)), 1000.0, 1.0));
        let scene = (0.203f32).powf(1.0 / 1.2);
        assert!(close(hlg_oetf(scene), 0.75, 0.01), "{}", hlg_oetf(scene));
        // Kamera log eğrileri: %18 gri kod değerleri
        assert!(close(slog3_to_linear(420.0 / 1023.0), 0.18, 1e-3));
        assert!(close(logc3_to_linear(0.391), 0.18, 3e-3), "{}", logc3_to_linear(0.391));
        assert!(close(vlog_to_linear(0.423), 0.18, 3e-3), "{}", vlog_to_linear(0.423));
        assert!(close(decode(Transfer::Pq, pq_encode(203.0)), 1.0, 1e-3));
    }

    #[test]
    fn tags_detection() {
        assert_eq!(ColorSpace::from_tags("bt2020", "smpte2084"), Some(ColorSpace::Rec2100Pq));
        assert_eq!(ColorSpace::from_tags("bt2020", "arib-std-b67"), Some(ColorSpace::Rec2100Hlg));
        assert_eq!(ColorSpace::from_tags("bt2020", "bt2020-10"), Some(ColorSpace::Rec2020));
        assert_eq!(ColorSpace::from_tags("bt709", "bt709"), None);
    }
}
