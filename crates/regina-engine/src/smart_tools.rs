//! Akıllı kurgu araçları: sahne değişimi algılama, sessizlik algılama, otomatik yeniden
//! çerçeveleme (ilgi merkezi takibi).

use crate::motion::{Luma, Progress, decode_luma};
use regina_core::*;
use regina_media::audio::PcmFile;
use std::path::Path;

fn histogram(l: &Luma) -> [f32; 32] {
    let mut h = [0f32; 32];
    for v in &l.data {
        h[((v.clamp(0.0, 0.999)) * 32.0) as usize] += 1.0;
    }
    let n = l.data.len().max(1) as f32;
    h.map(|x| x / n)
}

/// Ardışık iki kare arasındaki değişim ölçüsü (0..~2): histogram farkı + ortalama piksel farkı.
pub fn frame_difference(a: &Luma, b: &Luma) -> f32 {
    let (ha, hb) = (histogram(a), histogram(b));
    let hist: f32 = ha.iter().zip(hb.iter()).map(|(x, y)| (x - y).abs()).sum::<f32>() * 0.5;
    let px = if a.data.len() == b.data.len() && !a.data.is_empty() {
        a.data.iter().zip(b.data.iter()).map(|(x, y)| (x - y).abs()).sum::<f32>()
            / a.data.len() as f32
    } else {
        0.0
    };
    hist + px * 2.0
}

/// Fark dizisinden kesim indeksleri: uyarlanır eşik (yerel medyan × k) ve en kısa sahne süresi.
pub fn pick_cuts(diffs: &[f32], sensitivity: f32, min_gap: usize) -> Vec<usize> {
    let k = 6.0 - 4.0 * sensitivity.clamp(0.0, 1.0);
    let floor = 0.12 * (1.2 - sensitivity.clamp(0.0, 1.0));
    let mut cuts: Vec<usize> = Vec::new();
    for i in 0..diffs.len() {
        let lo = i.saturating_sub(15);
        let hi = (i + 16).min(diffs.len());
        let mut window: Vec<f32> = diffs[lo..hi].to_vec();
        window.sort_by(|a, b| a.total_cmp(b));
        let median = window[window.len() / 2];
        let d = diffs[i];
        let local_max = diffs[lo..hi].iter().all(|x| *x <= d);
        if d > floor && d > median * k + 0.02 && local_max {
            if cuts.last().is_some_and(|l| i - l < min_gap) {
                continue;
            }
            cuts.push(i);
        }
    }
    cuts
}

/// Kaynağın `[a, b)` aralığında sahne değişimlerini bulur. Dönüş: kesim anları (kaynak zamanı;
/// yeni sahnenin ilk karesi).
pub fn detect_scenes(
    path: &Path,
    a: Time,
    b: Time,
    sensitivity: f32,
    progress: &Progress,
) -> Result<Vec<Time>, String> {
    let (frames, _, _) = decode_luma(path, a, b, 160, progress)?;
    if frames.len() < 2 {
        return Ok(Vec::new());
    }
    let diffs: Vec<f32> = frames.windows(2).map(|w| frame_difference(&w[0].1, &w[1].1)).collect();
    let fps_gap = frames.len().clamp(1, 15);
    Ok(pick_cuts(&diffs, sensitivity, fps_gap).into_iter().map(|i| frames[i + 1].0).collect())
}

/// Sessiz aralıklar (kaynak zamanı). `threshold_db` altında en az `min_len` süren bölümler;
/// her iki uçta `pad` kadar ses bırakılır.
pub fn detect_silence(
    pcm: &PcmFile,
    a: Time,
    b: Time,
    threshold_db: f32,
    min_len: Time,
    pad: Time,
) -> Vec<(Time, Time)> {
    let rate = pcm.sample_rate();
    let s = pcm.samples();
    let win = (rate as usize / 100).max(1); // 10 ms
    let start = a.to_samples(rate).max(0) as usize;
    let end = (b.to_samples(rate).max(0) as usize).min(s.len() / 2);
    let thr = 10f32.powf(threshold_db / 20.0);
    let mut out = Vec::new();
    let mut run_start: Option<usize> = None;
    let mut i = start;
    let flush = |rs: usize, re: usize, out: &mut Vec<(Time, Time)>| {
        let ta = Time::from_samples(rs as i64, rate) + pad;
        let tb = Time::from_samples(re as i64, rate) - pad;
        if tb - ta >= min_len - pad * 2 && tb > ta {
            out.push((ta, tb));
        }
    };
    while i < end {
        let j = (i + win).min(end);
        let mut acc = 0f32;
        for f in i..j {
            let (l, r) = (s[f * 2], s[f * 2 + 1]);
            acc += (l * l + r * r) * 0.5;
        }
        let rms = (acc / (j - i).max(1) as f32).sqrt();
        if rms < thr {
            run_start.get_or_insert(i);
        } else if let Some(rs) = run_start.take() {
            flush(rs, i, &mut out);
        }
        i = j;
    }
    if let Some(rs) = run_start {
        flush(rs, end, &mut out);
    }
    out
}

/// Otomatik yeniden çerçeveleme için kare başına ilgi merkezi (x, 0..1): kenar enerjisi ve
/// hareketin ağırlıklı ortalaması, yumuşatılmış.
pub fn interest_path(frames: &[(Time, Luma)], smooth_radius: usize) -> Vec<(Time, f32)> {
    let mut raw = Vec::with_capacity(frames.len());
    for (i, (t, l)) in frames.iter().enumerate() {
        let prev = if i > 0 { Some(&frames[i - 1].1) } else { None };
        let mut wsum = 0f32;
        let mut xsum = 0f32;
        for y in 1..l.h.saturating_sub(1) {
            for x in 1..l.w.saturating_sub(1) {
                let gx = l.at(x as isize + 1, y as isize) - l.at(x as isize - 1, y as isize);
                let gy = l.at(x as isize, y as isize + 1) - l.at(x as isize, y as isize - 1);
                let mut w = (gx * gx + gy * gy).sqrt();
                if let Some(p) = prev {
                    w += (l.at(x as isize, y as isize) - p.at(x as isize, y as isize)).abs() * 4.0;
                }
                wsum += w;
                xsum += w * x as f32;
            }
        }
        let cx = if wsum > 1e-6 { xsum / wsum / l.w.max(1) as f32 } else { 0.5 };
        raw.push((*t, cx));
    }
    let xs: Vec<(f32, f32)> = raw.iter().map(|(_, x)| (*x, 0.0)).collect();
    let sm = crate::motion::smooth_path(&xs, smooth_radius);
    raw.iter().zip(sm).map(|((t, _), (x, _))| (*t, x)).collect()
}

/// Kaynağı analiz edip ilgi merkezi yolunu döndürür.
pub fn analyze_reframe(
    path: &Path,
    a: Time,
    b: Time,
    progress: &Progress,
) -> Result<Vec<(Time, f32)>, String> {
    let (frames, _, _) = decode_luma(path, a, b, 160, progress)?;
    Ok(interest_path(&frames, 12))
}

/// Yatay ilgi merkezinden klip konumu (proje px): içerik `content_w` genişliğinde ve `fill`
/// ölçekle tuvali dolduruyor; merkez kadrajda kalacak şekilde kaydır, kenarları aşma.
pub fn reframe_offset(center_x: f32, content_w: f32, scale: f32, canvas_w: f32) -> f32 {
    let shown = content_w * scale;
    let max_off = ((shown - canvas_w) / 2.0).max(0.0);
    ((0.5 - center_x) * shown).clamp(-max_off, max_off)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(v: f32) -> Luma {
        let mut l = Luma::new(32, 24);
        for (i, p) in l.data.iter_mut().enumerate() {
            *p = v + ((i * 7) % 13) as f32 * 0.005;
        }
        l
    }

    #[test]
    fn cuts_detected_between_shots() {
        let mut diffs = Vec::new();
        let shots = [0.2, 0.2, 0.2, 0.8, 0.8, 0.8, 0.4, 0.4];
        let frames: Vec<Luma> =
            shots.iter().flat_map(|v| std::iter::repeat_n(*v, 10)).map(flat).collect();
        for w in frames.windows(2) {
            diffs.push(frame_difference(&w[0], &w[1]));
        }
        let cuts = pick_cuts(&diffs, 0.5, 5);
        // Çekim değişimleri: 0.2→0.8 (29. fark) ve 0.8→0.4 (59. fark)
        assert_eq!(cuts, vec![29, 59], "{cuts:?}");
    }

    #[test]
    fn reframe_offset_clamps_to_edges() {
        // 1920 genişlik, dikey 1080x1920 tuvale 1.777 ölçekle doldurulmuş
        let s = 1920.0 / 1080.0;
        assert_eq!(reframe_offset(0.5, 1920.0, s, 1080.0), 0.0);
        let left = reframe_offset(0.0, 1920.0, s, 1080.0);
        let max = (1920.0 * s - 1080.0) / 2.0;
        assert!((left - max).abs() < 1e-3);
        assert!(reframe_offset(0.75, 1920.0, s, 1080.0) < 0.0);
    }
}
