//! Ses yüksekliği ölçümü (ITU-R BS.1770-4 / EBU R128): anlık, kısa süreli, entegre
//! LUFS, ses yüksekliği aralığı (LRA) ve gerçek tepe (dBTP).

use crate::dsp::Biquad;
use std::f64::consts::PI;

/// Yayın / platform hedefleri.
pub const TARGETS: [(&str, f32); 4] = [
    ("Yayın (EBU R128)", -23.0),
    ("Akış (YouTube, Spotify)", -14.0),
    ("Apple / podcast", -16.0),
    ("Netflix diyalog", -27.0),
];

/// K ağırlıklandırma filtreleri (libebur128 ile aynı analog prototip, her örnek hızı için).
fn k_weighting(rate: f64) -> (Biquad, Biquad) {
    // Ön filtre: yüksek raf
    let f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (PI * f0 / rate).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let pre = Biquad::from_coeffs(
        [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    // RLB yüksek geçiren
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (PI * f0 / rate).tan();
    let d = 1.0 + k / q + k * k;
    let rlb =
        Biquad::from_coeffs([1.0, -2.0, 1.0], [2.0 * (k * k - 1.0) / d, (1.0 - k / q + k * k) / d]);
    (pre, rlb)
}

fn power_to_lufs(p: f64) -> f64 {
    if p <= 0.0 { f64::NEG_INFINITY } else { -0.691 + 10.0 * p.log10() }
}

/// 4× aşırı örneklemeli gerçek tepe dedektörü (pencereli sinc).
struct TruePeak {
    taps: Vec<[f32; 4]>,
    hist: [Vec<f32>; 2],
    pos: usize,
    peak: f32,
}

impl TruePeak {
    fn new() -> Self {
        let n = 12; // faz başına musluk
        let mut taps = vec![[0f32; 4]; n];
        for (i, t) in taps.iter_mut().enumerate() {
            for (ph, v) in t.iter_mut().enumerate() {
                let x = (i as f64 - n as f64 / 2.0) + ph as f64 / 4.0;
                let sinc = if x.abs() < 1e-9 { 1.0 } else { (PI * x).sin() / (PI * x) };
                let w = 0.5 + 0.5 * (PI * x / (n as f64 / 2.0 + 1.0)).cos();
                *v = (sinc * w) as f32;
            }
        }
        // Her fazın DC kazancı 1 olsun
        for ph in 0..4 {
            let sum: f32 = taps.iter().map(|t| t[ph]).sum();
            for t in taps.iter_mut() {
                t[ph] /= sum;
            }
        }
        TruePeak { hist: [vec![0.0; n], vec![0.0; n]], taps, pos: 0, peak: 0.0 }
    }

    fn push(&mut self, l: f32, r: f32) {
        let n = self.taps.len();
        self.hist[0][self.pos] = l;
        self.hist[1][self.pos] = r;
        self.pos = (self.pos + 1) % n;
        for ch in 0..2 {
            let h = &self.hist[ch];
            for ph in 0..4 {
                let mut acc = 0f32;
                for (i, t) in self.taps.iter().enumerate() {
                    acc += h[(self.pos + i) % n] * t[ph];
                }
                self.peak = self.peak.max(acc.abs());
            }
        }
    }
}

/// Akışlı ses yüksekliği ölçer (stereo).
pub struct LoudnessMeter {
    rate: u32,
    filters: [(Biquad, Biquad); 2],
    /// 100 ms'lik alt blokların ortalama gücü.
    sub_blocks: Vec<f64>,
    acc: f64,
    acc_n: usize,
    sub_len: usize,
    true_peak: TruePeak,
    sample_peak: f32,
}

impl LoudnessMeter {
    pub fn new(rate: u32) -> Self {
        let f = k_weighting(rate as f64);
        LoudnessMeter {
            rate,
            filters: [f, f],
            sub_blocks: Vec::new(),
            acc: 0.0,
            acc_n: 0,
            sub_len: (rate as usize / 10).max(1),
            true_peak: TruePeak::new(),
            sample_peak: 0.0,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Stereo iç içe örnekler ekler.
    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.chunks_exact(2) {
            let mut p = 0.0;
            for (ch, s) in frame.iter().enumerate() {
                let (pre, rlb) = &mut self.filters[ch];
                let y = rlb.run(0, pre.run(0, *s)) as f64;
                p += y * y;
            }
            self.acc += p;
            self.acc_n += 1;
            if self.acc_n == self.sub_len {
                self.sub_blocks.push(self.acc / self.sub_len as f64);
                self.acc = 0.0;
                self.acc_n = 0;
            }
            self.sample_peak = self.sample_peak.max(frame[0].abs()).max(frame[1].abs());
            self.true_peak.push(frame[0], frame[1]);
        }
    }

    /// `n` alt bloktan (×100 ms) kayan pencere güçleri.
    fn windows(&self, n: usize) -> Vec<f64> {
        if self.sub_blocks.len() < n {
            return Vec::new();
        }
        (0..=self.sub_blocks.len() - n)
            .map(|i| self.sub_blocks[i..i + n].iter().sum::<f64>() / n as f64)
            .collect()
    }

    /// Anlık (400 ms) ses yüksekliği.
    pub fn momentary(&self) -> f64 {
        self.windows(4).last().map(|p| power_to_lufs(*p)).unwrap_or(f64::NEG_INFINITY)
    }

    /// Kısa süreli (3 sn) ses yüksekliği.
    pub fn short_term(&self) -> f64 {
        self.windows(30).last().map(|p| power_to_lufs(*p)).unwrap_or(f64::NEG_INFINITY)
    }

    /// Entegre (geçitli) ses yüksekliği, LUFS.
    pub fn integrated(&self) -> f64 {
        let blocks = self.windows(4);
        let abs: Vec<f64> = blocks.into_iter().filter(|p| power_to_lufs(*p) > -70.0).collect();
        if abs.is_empty() {
            return f64::NEG_INFINITY;
        }
        let ungated = power_to_lufs(abs.iter().sum::<f64>() / abs.len() as f64);
        let rel: Vec<f64> =
            abs.into_iter().filter(|p| power_to_lufs(*p) > ungated - 10.0).collect();
        if rel.is_empty() {
            return f64::NEG_INFINITY;
        }
        power_to_lufs(rel.iter().sum::<f64>() / rel.len() as f64)
    }

    /// Ses yüksekliği aralığı (LRA), LU.
    pub fn loudness_range(&self) -> f64 {
        let st: Vec<f64> =
            self.windows(30).into_iter().map(power_to_lufs).filter(|l| *l > -70.0).collect();
        if st.len() < 2 {
            return 0.0;
        }
        let mean_p =
            st.iter().map(|l| 10f64.powf((l + 0.691) / 10.0)).sum::<f64>() / st.len() as f64;
        let gate = power_to_lufs(mean_p) - 20.0;
        let mut v: Vec<f64> = st.into_iter().filter(|l| *l > gate).collect();
        if v.len() < 2 {
            return 0.0;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        let pct = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
        pct(0.95) - pct(0.10)
    }

    /// Gerçek tepe (dBTP).
    pub fn true_peak_db(&self) -> f64 {
        20.0 * (self.true_peak.peak.max(self.sample_peak).max(1e-9) as f64).log10()
    }
}

/// Bir ölçüm özeti.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoudnessReport {
    pub integrated: f64,
    pub range: f64,
    pub true_peak: f64,
}

impl LoudnessMeter {
    pub fn report(&self) -> LoudnessReport {
        LoudnessReport {
            integrated: self.integrated(),
            range: self.loudness_range(),
            true_peak: self.true_peak_db(),
        }
    }
}

/// Hedefe ulaşmak için gereken kazanç (dB); gerçek tepe tavanını (dBTP) aşmayacak şekilde sınırlar.
pub fn normalization_gain(report: &LoudnessReport, target: f64, peak_ceiling: f64) -> f64 {
    if !report.integrated.is_finite() {
        return 0.0;
    }
    let g = target - report.integrated;
    g.min(peak_ceiling - report.true_peak)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, freq: f64, dbfs: f64, secs: f64) -> Vec<f32> {
        let amp = 10f64.powf(dbfs / 20.0);
        let n = (rate as f64 * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let v = ((2.0 * PI * freq * i as f64 / rate as f64).sin() * amp) as f32;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn ebu_reference_sine_reads_minus_23() {
        // EBU Tech 3341 test 1: stereo 1 kHz, −23 dBFS → −23.0 LUFS (±0.1)
        for rate in [44_100u32, 48_000] {
            let mut m = LoudnessMeter::new(rate);
            m.push(&sine(rate, 1000.0, -23.0, 20.0));
            let i = m.integrated();
            assert!((i + 23.0).abs() < 0.1, "{rate}: {i}");
            assert!((m.momentary() + 23.0).abs() < 0.1);
            assert!((m.short_term() + 23.0).abs() < 0.1);
            assert!(m.loudness_range() < 0.1);
        }
    }

    #[test]
    fn gating_ignores_silence_and_true_peak() {
        let rate = 48_000;
        let mut m = LoudnessMeter::new(rate);
        let mut s = sine(rate, 1000.0, -20.0, 10.0);
        s.extend(vec![0.0; rate as usize * 2 * 10]);
        m.push(&s);
        assert!((m.integrated() + 20.0).abs() < 0.15, "{}", m.integrated());
        // 0 dBFS sinüsün gerçek tepesi ≈ 0 dBTP
        let mut m = LoudnessMeter::new(rate);
        m.push(&sine(rate, 997.0, 0.0, 1.0));
        assert!(m.true_peak_db().abs() < 0.3, "{}", m.true_peak_db());
        let r = LoudnessReport { integrated: -20.0, range: 0.0, true_peak: -3.0 };
        assert!((normalization_gain(&r, -14.0, -1.0) - 2.0).abs() < 1e-9, "tepe sınırı");
        assert!((normalization_gain(&r, -23.0, -1.0) + 3.0).abs() < 1e-9);
    }
}
