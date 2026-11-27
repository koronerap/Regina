//! Ritim (vuruş) algılama: müzik klibindeki vuruşları bulup işaretçi koymak için.
//!
//! Yöntem: 1024 örneklik pencerelerde enerji zarfı → logaritmik enerji farkı (başlangıç
//! gücü / onset) → yerel ortalama + standart sapma eşiği → en az 0,22 sn aralıklı tepe
//! seçimi. Tempo, başlangıç gücünün öz ilintisinden (60–200 BPM) tahmin edilir.

/// Stereo iç içe örneklerden vuruş zamanlarını (saniye, kaynak başına göreli) bulur.
/// `start` / `end`: incelenecek aralık (saniye).
pub fn detect_beats(stereo: &[f32], rate: u32, start: f64, end: f64) -> BeatResult {
    let rate_f = rate.max(1) as f64;
    let frames = stereo.len() / 2;
    let a = ((start.max(0.0) * rate_f) as usize).min(frames);
    let b = ((end.max(start) * rate_f) as usize).min(frames);
    const HOP: usize = 512;
    const WIN: usize = 1024;
    let mut energy: Vec<f32> = Vec::new();
    let mut i = a;
    while i + WIN <= b {
        let mut e = 0.0f32;
        for f in i..i + WIN {
            let s = 0.5 * (stereo[f * 2] + stereo[f * 2 + 1]);
            e += s * s;
        }
        energy.push((e / WIN as f32 + 1e-9).ln());
        i += HOP;
    }
    let hop_s = HOP as f64 / rate_f;
    if energy.len() < 8 {
        return BeatResult::default();
    }
    // Başlangıç gücü: pozitif log-enerji farkı
    let mut onset = vec![0.0f32; energy.len()];
    for k in 1..energy.len() {
        onset[k] = (energy[k] - energy[k - 1]).max(0.0);
    }
    // Uyarlanır eşik (±1 sn pencere)
    let half = ((1.0 / hop_s) as usize).max(2);
    let mut peaks: Vec<usize> = Vec::new();
    let min_gap = ((0.22 / hop_s) as usize).max(1);
    for k in 1..onset.len().saturating_sub(1) {
        let lo = k.saturating_sub(half);
        let hi = (k + half).min(onset.len());
        let w = &onset[lo..hi];
        let mean = w.iter().sum::<f32>() / w.len() as f32;
        let var = w.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / w.len() as f32;
        let thr = mean + 1.2 * var.sqrt() + 0.02;
        if onset[k] > thr && onset[k] >= onset[k - 1] && onset[k] >= onset[k + 1] {
            if let Some(&last) = peaks.last() {
                if k - last < min_gap {
                    if onset[k] > onset[last] {
                        peaks.pop();
                    } else {
                        continue;
                    }
                }
            }
            peaks.push(k);
        }
    }
    // Tempo: öz ilinti (60..200 BPM)
    let lag_min = ((60.0 / 200.0) / hop_s).round() as usize;
    let lag_max = (1.0 / hop_s).round() as usize;
    let mut best = (0usize, 0.0f32);
    for lag in lag_min.max(1)..=lag_max.min(onset.len() / 2) {
        let mut acc = 0.0f32;
        for k in lag..onset.len() {
            acc += onset[k] * onset[k - lag];
        }
        acc /= (onset.len() - lag) as f32;
        if acc > best.1 {
            best = (lag, acc);
        }
    }
    let bpm = if best.0 > 0 { 60.0 / (best.0 as f64 * hop_s) } else { 0.0 };
    let times: Vec<f64> = peaks
        .iter()
        .map(|k| start + (*k as f64 + 0.5) * hop_s + WIN as f64 / rate_f * 0.25)
        .collect();
    BeatResult { times, bpm }
}

/// Algılama sonucu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BeatResult {
    /// Vuruş zamanları (saniye).
    pub times: Vec<f64>,
    /// Tahmini tempo (0 = bulunamadı).
    pub bpm: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_clicks_at_120_bpm() {
        let rate = 48_000u32;
        let secs = 6.0;
        let n = (rate as f64 * secs) as usize;
        let mut s = vec![0.0f32; n * 2];
        // Hafif gürültü + her 0,5 sn'de bir 20 ms'lik vuruş
        let mut seed = 1u32;
        for f in 0..n {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let noise = ((seed >> 16) as f32 / 65536.0 - 0.5) * 0.01;
            let t = f as f64 / rate as f64;
            let ph = t % 0.5;
            let click = if ph < 0.02 { (1.0 - ph / 0.02) as f32 * 0.8 } else { 0.0 };
            let v = noise + click * ((f as f32) * 0.3).sin();
            s[f * 2] = v;
            s[f * 2 + 1] = v;
        }
        let r = detect_beats(&s, rate, 0.0, secs);
        assert!(r.times.len() >= 9 && r.times.len() <= 13, "vuruş sayısı: {:?}", r.times);
        for t in &r.times {
            let d = (t % 0.5).min(0.5 - t % 0.5);
            assert!(d < 0.05, "vuruş ızgaraya yakın olmalı: {t}");
        }
        assert!((r.bpm - 120.0).abs() < 6.0, "tempo: {}", r.bpm);
    }

    #[test]
    fn silence_has_no_beats() {
        let s = vec![0.0f32; 48_000 * 2 * 2];
        assert!(detect_beats(&s, 48_000, 0.0, 2.0).times.is_empty());
    }
}
