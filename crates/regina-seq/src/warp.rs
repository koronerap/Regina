//! Ses esnetme yardımcıları (Faz 15): vuruş (transient) algılama ve tempo tahmini.
//!
//! Algılama tek kanala indirgenmiş sinyalin ilk farkının (yüksek frekans ağırlıklı) kısa
//! pencerelerdeki enerjisinden yenilik eğrisi çıkarır; eşiği aşan yerel tepeler vuruştur.
//! Tempo, yenilik eğrisinin özilintisinden (60–200 BPM aralığında) tahmin edilir.

use crate::model::Source;

/// Pencere adımı (kare).
const HOP: usize = 256;

/// Kaynağın `[start, end)` aralığında yenilik eğrisi (adım başına bir değer).
fn novelty(src: &Source, start: i64, end: i64) -> Vec<f32> {
    let frames = src.frames();
    let a = start.clamp(0, frames) as usize;
    let b = end.clamp(0, frames) as usize;
    if b <= a + HOP * 4 || src.channels.is_empty() {
        return Vec::new();
    }
    let n = b - a;
    let mut mono = vec![0.0f32; n];
    let mut tmp = vec![0.0f32; n];
    for c in &src.channels {
        c.read_into(a, &mut tmp);
        for (m, t) in mono.iter_mut().zip(&tmp) {
            *m += *t;
        }
    }
    let k = 1.0 / src.channels.len() as f32;
    let mut prev = 0.0f32;
    let mut energy = Vec::with_capacity(n / HOP + 1);
    for chunk in mono.chunks(HOP) {
        let mut e = 0.0f32;
        for x in chunk {
            let v = x * k;
            let d = v - prev;
            prev = v;
            e += d * d;
        }
        energy.push((1.0 + 1000.0 * e / chunk.len() as f32).ln());
    }
    // Yükselen enerji: kısa geçmişin ortalamasının üstü
    let mut nov = vec![0.0f32; energy.len()];
    for i in 1..energy.len() {
        let lo = i.saturating_sub(8);
        let mean = energy[lo..i].iter().sum::<f32>() / (i - lo) as f32;
        nov[i] = (energy[i] - mean).max(0.0);
    }
    nov
}

/// Vuruş konumları (kaynak karesi). `sensitivity` 0..1 (1 = daha çok vuruş).
pub fn onsets(src: &Source, start: i64, end: i64, rate: u32, sensitivity: f64) -> Vec<i64> {
    let nov = novelty(src, start, end);
    if nov.is_empty() {
        return Vec::new();
    }
    let mean = nov.iter().sum::<f32>() / nov.len() as f32;
    let var = nov.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / nov.len() as f32;
    let k = 2.2 - 1.8 * sensitivity.clamp(0.0, 1.0) as f32;
    let thr = mean + k * var.sqrt();
    let min_gap = ((rate as f32 * 0.05) / HOP as f32).ceil() as usize;
    let mut out = Vec::new();
    let mut last: Option<usize> = None;
    for i in 1..nov.len() {
        let lo = i.saturating_sub(3);
        let hi = (i + 4).min(nov.len());
        let peak = nov[i] >= thr && nov[lo..hi].iter().all(|v| *v <= nov[i]);
        if peak && last.is_none_or(|l| i - l >= min_gap) {
            out.push(start.max(0) + (i * HOP) as i64);
            last = Some(i);
        }
    }
    out
}

/// Tempo tahmini (BPM, 80–160 aralığına katlanır); belirgin bir nabız yoksa `None`.
pub fn detect_bpm(src: &Source, start: i64, end: i64, rate: u32) -> Option<f64> {
    let nov = novelty(src, start, end);
    if nov.len() < 64 {
        return None;
    }
    let mean = nov.iter().sum::<f32>() / nov.len() as f32;
    let x: Vec<f32> = nov.iter().map(|v| v - mean).collect();
    let hop_s = HOP as f64 / rate as f64;
    let lag_of = |bpm: f64| (60.0 / bpm / hop_s).round() as usize;
    let (lo, hi) = (lag_of(200.0).max(1), lag_of(60.0).min(x.len() / 2));
    if hi <= lo {
        return None;
    }
    let ac = |lag: usize| -> f64 {
        x.iter().zip(&x[lag..]).map(|(a, b)| (*a * *b) as f64).sum::<f64>() / (x.len() - lag) as f64
    };
    let zero = x.iter().map(|v| (*v * *v) as f64).sum::<f64>() / x.len() as f64;
    if zero <= 0.0 {
        return None;
    }
    let mut best = (0usize, f64::MIN);
    for lag in lo..=hi {
        // Kesirli gecikme için komşularla ağırlık
        let v = ac(lag) + 0.5 * (ac(lag * 2).max(0.0));
        if v > best.1 {
            best = (lag, v);
        }
    }
    if best.0 == 0 || best.1 < zero * 0.05 {
        return None;
    }
    // Parabolik yaklaşım
    let l = best.0 as f64;
    let (a, b, c) = (ac(best.0 - 1), ac(best.0), ac(best.0 + 1));
    let den = a - 2.0 * b + c;
    let shift = if den.abs() > 1e-12 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
    let mut bpm = 60.0 / ((l + shift) * hop_s);
    while bpm < 80.0 {
        bpm *= 2.0;
    }
    while bpm > 160.0 {
        bpm /= 2.0;
    }
    Some((bpm * 100.0).round() / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `bpm` temposunda tıklar (kısa gürültü patlamaları).
    fn clicks(bpm: f64, secs: f64, rate: u32) -> Source {
        let n = (secs * rate as f64) as usize;
        let period = (60.0 / bpm * rate as f64) as usize;
        let mut s = 0x1234_5678u32;
        let data: Vec<f32> = (0..n)
            .map(|i| {
                let t = i % period;
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                let r = (s as f32 / u32::MAX as f32) * 2.0 - 1.0;
                if t < 600 { r * (1.0 - t as f32 / 600.0) } else { 0.0 }
            })
            .collect();
        Source::from_interleaved("tık", 1, &data)
    }

    #[test]
    fn finds_clicks_and_tempo() {
        let rate = 48_000;
        let src = clicks(120.0, 8.0, rate);
        let on = onsets(&src, 0, src.frames(), rate, 0.5);
        assert!((15..=17).contains(&on.len()), "16 vuruş beklenirdi: {}", on.len());
        // İlk vuruşlar yarım saniye arayla
        assert!((on[1] - on[0] - 24_000).abs() < 600, "{:?}", &on[..3]);
        let bpm = detect_bpm(&src, 0, src.frames(), rate).expect("tempo");
        assert!((bpm - 120.0).abs() < 1.5, "tempo {bpm}");
        let src = clicks(96.0, 10.0, rate);
        let bpm = detect_bpm(&src, 0, src.frames(), rate).expect("tempo");
        assert!((bpm - 96.0).abs() < 1.5, "tempo {bpm}");
    }
}
