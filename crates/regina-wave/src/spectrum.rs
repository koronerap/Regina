//! Spektrum: spektrogram (görüntüleme), ortalama frekans analizi ve spektral düzenleme
//! (zaman-frekans dikdörtgenini kısma).

use crate::WaveDoc;
use regina_audio::spectral::fft;
use std::f32::consts::PI;

fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / n as f32).cos()).collect()
}

/// Kanalların ortalaması (`ch` boşsa hepsi), `[a, b)`; sınırların dışı sıfır.
fn mono_read(doc: &WaveDoc, ch: &[usize], a: i64, b: i64) -> Vec<f32> {
    let len = doc.frames() as i64;
    let n = (b - a).max(0) as usize;
    let mut out = vec![0.0f32; n];
    let lo = a.clamp(0, len);
    let hi = b.clamp(0, len);
    if lo >= hi {
        return out;
    }
    let chans: Vec<usize> =
        if ch.is_empty() { (0..doc.channel_count()).collect() } else { ch.to_vec() };
    let k = 1.0 / chans.len().max(1) as f32;
    for c in chans {
        let s = doc.channels[c].read(lo as usize, hi as usize);
        let off = (lo - a) as usize;
        for (i, v) in s.iter().enumerate() {
            out[off + i] += v * k;
        }
    }
    out
}

/// Spektrogram: `cols` sütun × `rows` satır dB değeri; satır 0 en düşük frekans.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spectrogram {
    pub cols: usize,
    pub rows: usize,
    pub db: Vec<f32>,
    pub max_hz: f32,
    pub log_freq: bool,
}

impl Spectrogram {
    pub fn at(&self, col: usize, row: usize) -> f32 {
        self.db[row * self.cols + col]
    }

    /// Satırın frekansı (Hz).
    pub fn row_hz(&self, row: f32) -> f32 {
        row_to_hz(row / self.rows.max(1) as f32, self.max_hz, self.log_freq)
    }
}

const LOG_MIN_HZ: f32 = 20.0;

/// 0..1 konum → frekans.
pub fn row_to_hz(t: f32, max_hz: f32, log: bool) -> f32 {
    if log {
        LOG_MIN_HZ * (max_hz / LOG_MIN_HZ).powf(t.clamp(0.0, 1.0))
    } else {
        t.clamp(0.0, 1.0) * max_hz
    }
}

/// Frekans → 0..1 konum.
pub fn hz_to_row(hz: f32, max_hz: f32, log: bool) -> f32 {
    if log {
        ((hz.max(LOG_MIN_HZ) / LOG_MIN_HZ).ln() / (max_hz / LOG_MIN_HZ).ln()).clamp(0.0, 1.0)
    } else {
        (hz / max_hz).clamp(0.0, 1.0)
    }
}

/// `[a, b)` aralığının spektrogramı. `fft_size` 2'nin kuvveti (256..16384).
#[allow(clippy::too_many_arguments)]
pub fn spectrogram(
    doc: &WaveDoc,
    ch: &[usize],
    a: usize,
    b: usize,
    cols: usize,
    rows: usize,
    fft_size: usize,
    log_freq: bool,
) -> Spectrogram {
    let n = fft_size.clamp(256, 16_384).next_power_of_two();
    let cols = cols.max(1);
    let rows = rows.max(1);
    let max_hz = doc.sample_rate as f32 / 2.0;
    let win = hann(n);
    let bins = n / 2 + 1;
    // Pencere kazancı: tam ölçekli sinüs ≈ 0 dB
    let norm = 2.0 / win.iter().sum::<f32>();
    let span = b.saturating_sub(a).max(1) as f64;
    let mut out = vec![-160.0f32; cols * rows];
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    let mut mag = vec![0.0f32; bins];
    // Satır → kutu aralığı
    let row_bins: Vec<(usize, usize)> = (0..rows)
        .map(|r| {
            let f0 = row_to_hz(r as f32 / rows as f32, max_hz, log_freq);
            let f1 = row_to_hz((r + 1) as f32 / rows as f32, max_hz, log_freq);
            let b0 = ((f0 / max_hz) * (bins - 1) as f32).floor() as usize;
            let b1 = ((f1 / max_hz) * (bins - 1) as f32).ceil() as usize;
            (b0.min(bins - 1), b1.clamp(b0 + 1, bins))
        })
        .collect();
    for c in 0..cols {
        let center = a as f64 + (c as f64 + 0.5) / cols as f64 * span;
        let start = center as i64 - (n / 2) as i64;
        let s = mono_read(doc, ch, start, start + n as i64);
        for i in 0..n {
            re[i] = s[i] * win[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im, false);
        for k in 0..bins {
            mag[k] = (re[k] * re[k] + im[k] * im[k]).sqrt() * norm;
        }
        for (r, (b0, b1)) in row_bins.iter().enumerate() {
            let m = mag[*b0..*b1].iter().copied().fold(0.0f32, f32::max);
            out[r * cols + c] = 20.0 * m.max(1e-8).log10();
        }
    }
    Spectrogram { cols, rows, db: out, max_hz, log_freq }
}

/// dB → renk (koyu mor → kırmızı → sarı → beyaz); `floor_db` altı siyah.
pub fn colorize(db: f32, floor_db: f32) -> [u8; 4] {
    let t = ((db - floor_db) / -floor_db).clamp(0.0, 1.0);
    const STOPS: [(f32, [f32; 3]); 6] = [
        (0.0, [0.0, 0.0, 0.0]),
        (0.2, [0.12, 0.02, 0.32]),
        (0.45, [0.55, 0.05, 0.45]),
        (0.65, [0.92, 0.25, 0.15]),
        (0.85, [1.0, 0.75, 0.1]),
        (1.0, [1.0, 1.0, 0.9]),
    ];
    let mut i = 0;
    while i + 2 < STOPS.len() && t > STOPS[i + 1].0 {
        i += 1;
    }
    let (t0, c0) = STOPS[i];
    let (t1, c1) = STOPS[i + 1];
    let k = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
    let ch = |j: usize| ((c0[j] + (c1[j] - c0[j]) * k) * 255.0).round() as u8;
    [ch(0), ch(1), ch(2), 255]
}

/// RGBA görüntü (satır 0 üstte = en yüksek frekans).
pub fn spectrogram_rgba(s: &Spectrogram, floor_db: f32) -> Vec<u8> {
    let mut px = vec![0u8; s.cols * s.rows * 4];
    for r in 0..s.rows {
        let y = s.rows - 1 - r;
        for c in 0..s.cols {
            let o = (y * s.cols + c) * 4;
            px[o..o + 4].copy_from_slice(&colorize(s.at(c, r), floor_db));
        }
    }
    px
}

/// Ortalama güç spektrumu (dB, `fft_size / 2 + 1` kutu) — frekans analizi paneli.
pub fn average_spectrum(
    doc: &WaveDoc,
    ch: &[usize],
    a: usize,
    b: usize,
    fft_size: usize,
) -> Vec<f32> {
    let n = fft_size.clamp(256, 32_768).next_power_of_two();
    let win = hann(n);
    let norm = 2.0 / win.iter().sum::<f32>();
    let bins = n / 2 + 1;
    let mut acc = vec![0.0f64; bins];
    let mut count = 0usize;
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    let hop = n / 2;
    let mut i = a as i64;
    // Çok uzun aralıklarda en çok ~400 pencere (eşit aralıklı)
    let windows = (b.saturating_sub(a) / hop).max(1);
    let stride = windows.div_ceil(400).max(1) as i64 * hop as i64;
    while i < b as i64 || count == 0 {
        let s = mono_read(doc, ch, i, i + n as i64);
        for k in 0..n {
            re[k] = s[k] * win[k];
            im[k] = 0.0;
        }
        fft(&mut re, &mut im, false);
        for k in 0..bins {
            let m = (re[k] * re[k] + im[k] * im[k]).sqrt() * norm;
            acc[k] += (m * m) as f64;
        }
        count += 1;
        i += stride;
        if count > 1000 {
            break;
        }
    }
    acc.iter().map(|p| (10.0 * (p / count as f64).max(1e-16).log10()) as f32).collect()
}

/// Spektral düzenleme: `[a, b)` zamanında `[low_hz, high_hz]` bandını `db` kadar değiştirir
/// (eksi = kısma). Kenarlar yumuşatılır; aralık dışı değişmez.
#[allow(clippy::too_many_arguments)]
pub fn attenuate(
    doc: &mut WaveDoc,
    a: usize,
    b: usize,
    ch: &[usize],
    low_hz: f32,
    high_hz: f32,
    db: f32,
) {
    let n = 2048usize;
    let hop = n / 4;
    let len = doc.frames();
    if a >= b || len == 0 {
        return;
    }
    let rate = doc.sample_rate as f32;
    let bins = n / 2 + 1;
    let (lo, hi) = (low_hz.min(high_hz).max(0.0), high_hz.max(low_hz).min(rate / 2.0));
    let g = 10f32.powf(db / 20.0);
    let bin_hz = rate / n as f32;
    // Frekans kazancı (kenarlarda bir kutu yumuşak)
    let fgain: Vec<f32> = (0..bins)
        .map(|k| {
            let f = k as f32 * bin_hz;
            let inside = if f < lo - bin_hz || f > hi + bin_hz {
                0.0
            } else if f < lo {
                (f - (lo - bin_hz)) / bin_hz
            } else if f > hi {
                ((hi + bin_hz) - f) / bin_hz
            } else {
                1.0
            };
            1.0 + (g - 1.0) * inside
        })
        .collect();
    let win = hann(n);
    // Zaman kenarı: aralığın ilk / son 10 ms'sinde yumuşak geçiş
    let ramp = ((rate * 0.01) as usize).max(1);
    let tgain = |center: i64| -> f32 {
        let c = center as f32;
        let (af, bf) = (a as f32, b as f32);
        if c < af || c >= bf {
            0.0
        } else {
            ((c - af) / ramp as f32).min((bf - c) / ramp as f32).clamp(0.0, 1.0)
        }
    };
    let start = a as i64 - n as i64;
    let end = b as i64 + n as i64;
    let total = (end - start) as usize;
    let chans = crate::ops::chans(doc, Some(ch));
    for c in chans {
        let src = {
            let lo = start.max(0) as usize;
            let hi = (end as usize).min(len);
            let mut v = vec![0.0f32; total];
            let s = doc.channels[c].read(lo, hi);
            let off = (lo as i64 - start) as usize;
            v[off..off + s.len()].copy_from_slice(&s);
            v
        };
        let mut out = vec![0.0f32; total];
        let mut wsum = vec![0.0f32; total];
        let mut re = vec![0.0f32; n];
        let mut im = vec![0.0f32; n];
        let mut pos = 0usize;
        while pos + n <= total {
            let center = start + (pos + n / 2) as i64;
            let tg = tgain(center);
            for i in 0..n {
                re[i] = src[pos + i] * win[i];
                im[i] = 0.0;
            }
            if tg > 0.0 {
                fft(&mut re, &mut im, false);
                for k in 0..bins {
                    let gk = 1.0 + (fgain[k] - 1.0) * tg;
                    re[k] *= gk;
                    im[k] *= gk;
                    if k > 0 && k < n / 2 {
                        re[n - k] *= gk;
                        im[n - k] *= gk;
                    }
                }
                fft(&mut re, &mut im, true);
                for v in re.iter_mut() {
                    *v /= n as f32;
                }
            }
            for i in 0..n {
                out[pos + i] += re[i] * win[i];
                wsum[pos + i] += win[i] * win[i];
            }
            pos += hop;
        }
        // Yalnız aralığa (± yarım pencere) yaz: dışarısı birebir aynı kalır
        let wa = a.saturating_sub(n / 2);
        let wb = (b + n / 2).min(len);
        let data: Vec<f32> = (wa..wb)
            .map(|f| {
                let i = (f as i64 - start) as usize;
                if wsum[i] > 1e-3 { out[i] / wsum[i] } else { src[i] }
            })
            .collect();
        doc.channels[c].write(wa, &data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tones(rate: u32, secs: f32, hz: &[f32]) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize)
            .map(|i| {
                hz.iter()
                    .map(|h| (i as f32 / rate as f32 * h * std::f32::consts::TAU).sin() * 0.3)
                    .sum()
            })
            .collect()
    }

    fn band_db(doc: &WaveDoc, a: usize, b: usize, hz: f32) -> f32 {
        let s = average_spectrum(doc, &[], a, b, 4096);
        let k = (hz / (doc.sample_rate as f32 / 4096.0)).round() as usize;
        s[k.saturating_sub(2)..k + 3].iter().copied().fold(f32::MIN, f32::max)
    }

    #[test]
    fn spectrogram_finds_tone() {
        let d = WaveDoc::from_interleaved("t", 48_000, 1, &tones(48_000, 1.0, &[3000.0]));
        let s = spectrogram(&d, &[], 0, d.frames(), 8, 96, 2048, false);
        let col: Vec<f32> = (0..s.rows).map(|r| s.at(4, r)).collect();
        let best =
            col.iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1)).map(|x| x.0).unwrap_or(0);
        let hz = s.row_hz(best as f32 + 0.5);
        assert!((hz - 3000.0).abs() < 300.0, "{hz}");
        assert!(col[best] > -16.0 && col[best] < -6.0, "{}", col[best]);
        assert_eq!(spectrogram_rgba(&s, -100.0).len(), 8 * 96 * 4);
    }

    #[test]
    fn attenuate_removes_band_only_inside() {
        let src = tones(48_000, 1.0, &[500.0, 5000.0]);
        let mut d = WaveDoc::from_interleaved("t", 48_000, 1, &src);
        let before5 = band_db(&d, 16_000, 32_000, 5000.0);
        let before500 = band_db(&d, 16_000, 32_000, 500.0);
        attenuate(&mut d, 12_000, 36_000, &[], 4000.0, 6000.0, -40.0);
        let after5 = band_db(&d, 16_000, 32_000, 5000.0);
        let after500 = band_db(&d, 16_000, 32_000, 500.0);
        assert!(before5 - after5 > 25.0, "{before5} → {after5}");
        assert!((before500 - after500).abs() < 0.5, "{before500} → {after500}");
        // Aralık dışı birebir aynı
        let out = d.channels[0].to_vec();
        assert_eq!(out[..10_000], src[..10_000]);
        assert_eq!(out[40_000..], src[40_000..]);
    }
}
