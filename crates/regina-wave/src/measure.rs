//! Ölçüm: tepe, RMS, DC kayması, kırpılan örnekler ve ses yüksekliği (BS.1770 / EBU R128).

use crate::WaveDoc;
use crate::ops::gain_to_db;
use regina_audio::loudness::{LoudnessMeter, LoudnessReport};
use serde::Serialize;

/// Bir kanalın istatistikleri.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ChannelStats {
    pub name: String,
    pub peak_db: f32,
    pub rms_db: f32,
    pub dc_offset: f32,
    /// |örnek| ≥ 0,999 olan örnek sayısı.
    pub clipped: usize,
    pub min: f32,
    pub max: f32,
}

/// Aralık istatistikleri.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Stats {
    pub start: f64,
    pub end: f64,
    pub channels: Vec<ChannelStats>,
    /// Entegre ses yüksekliği (LUFS); ölçülemeyecek kadar kısa / sessizse `None`.
    pub integrated_lufs: Option<f64>,
    /// Ses yüksekliği aralığı (LU).
    pub loudness_range: f64,
    /// Gerçek tepe (dBTP).
    pub true_peak_db: f64,
    /// En yüksek kısa süreli (3 sn) ses yüksekliği.
    pub max_short_term: Option<f64>,
    /// En yüksek anlık (400 ms) ses yüksekliği.
    pub max_momentary: Option<f64>,
    /// Faz korelasyonu (stereo).
    pub correlation: Option<f32>,
}

fn finite(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

/// Ses yüksekliği ölçeri belgeden besler. Mono kanal BS.1770'e göre tek kanal sayılır;
/// ikiden çok kanalda ilk iki kanal ölçülür.
pub fn loudness_meter(
    doc: &WaveDoc,
    a: usize,
    b: usize,
    mut each: impl FnMut(&LoudnessMeter),
) -> LoudnessMeter {
    let mut m = LoudnessMeter::new(doc.sample_rate);
    let step = (doc.sample_rate as usize / 10).max(1);
    let mut i = a;
    while i < b {
        let e = (i + step).min(b);
        let l = doc.channels[0].read(i, e);
        let r =
            if doc.channel_count() > 1 { doc.channels[1].read(i, e) } else { vec![0.0; l.len()] };
        let buf: Vec<f32> = l.iter().zip(&r).flat_map(|(x, y)| [*x, *y]).collect();
        m.push(&buf);
        each(&m);
        i = e;
    }
    m
}

/// Ses yüksekliği özeti.
pub fn loudness(doc: &WaveDoc, a: usize, b: usize) -> LoudnessReport {
    loudness_meter(doc, a, b, |_| {}).report()
}

/// `[a, b)` aralığının istatistikleri.
pub fn analyze(doc: &WaveDoc, a: usize, b: usize) -> Stats {
    let b = b.min(doc.frames());
    let a = a.min(b);
    let channels = (0..doc.channel_count())
        .map(|c| {
            let s = doc.channels[c].read(a, b);
            let n = s.len().max(1) as f64;
            let sum: f64 = s.iter().map(|v| *v as f64).sum();
            let sq: f64 = s.iter().map(|v| (*v as f64) * (*v as f64)).sum();
            let (lo, hi) = doc.channels[c].min_max(a, b);
            ChannelStats {
                name: doc.channel_name(c),
                peak_db: gain_to_db(lo.abs().max(hi.abs())),
                rms_db: gain_to_db((sq / n).sqrt() as f32),
                dc_offset: (sum / n) as f32,
                clipped: s.iter().filter(|v| v.abs() >= 0.999).count(),
                min: lo,
                max: hi,
            }
        })
        .collect();
    let mut max_st = f64::NEG_INFINITY;
    let mut max_m = f64::NEG_INFINITY;
    let m = loudness_meter(doc, a, b, |m| {
        max_st = max_st.max(m.short_term());
        max_m = max_m.max(m.momentary());
    });
    let r = m.report();
    Stats {
        start: doc.secs(a),
        end: doc.secs(b),
        channels,
        integrated_lufs: finite(r.integrated),
        loudness_range: r.range,
        true_peak_db: r.true_peak,
        max_short_term: finite(max_st),
        max_momentary: finite(max_m),
        correlation: correlation(doc, a, b),
    }
}

/// Faz korelasyonu (-1 ters faz … 0 ilişkisiz … +1 mono uyumlu); ilk iki kanal. Mono ya da
/// sessizse `None`.
pub fn correlation(doc: &WaveDoc, a: usize, b: usize) -> Option<f32> {
    if doc.channel_count() < 2 {
        return None;
    }
    let (mut lr, mut ll, mut rr) = (0.0f64, 0.0f64, 0.0f64);
    let step = 1 << 16;
    let mut i = a;
    while i < b {
        let e = (i + step).min(b);
        let l = doc.channels[0].read(i, e);
        let r = doc.channels[1].read(i, e);
        for (x, y) in l.iter().zip(&r) {
            let (x, y) = (*x as f64, *y as f64);
            lr += x * y;
            ll += x * x;
            rr += y * y;
        }
        i = e;
    }
    let d = (ll * rr).sqrt();
    (d > 1e-12).then(|| (lr / d) as f32)
}

/// Sessiz bölgeleri bulur: `threshold_db` altında en az `min_secs` süren aralıklar (kare).
pub fn find_silence(
    doc: &WaveDoc,
    a: usize,
    b: usize,
    threshold_db: f32,
    min_secs: f64,
) -> Vec<(usize, usize)> {
    let win = (doc.sample_rate as usize / 100).max(1); // 10 ms
    let th = 10f32.powf(threshold_db / 20.0);
    let min_len = (min_secs * doc.sample_rate as f64) as usize;
    let mut out = Vec::new();
    let mut run: Option<usize> = None;
    let mut i = a;
    while i < b {
        let e = (i + win).min(b);
        let quiet = (0..doc.channel_count()).all(|c| {
            let (lo, hi) = doc.channels[c].min_max(i, e);
            lo.abs().max(hi.abs()) < th
        });
        match (quiet, run) {
            (true, None) => run = Some(i),
            (false, Some(s)) => {
                if i - s >= min_len {
                    out.push((s, i));
                }
                run = None;
            }
            _ => {}
        }
        i = e;
    }
    if let Some(s) = run {
        if b - s >= min_len {
            out.push((s, b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_and_loudness_of_a_sine() {
        // 1 kHz, -20 dBFS stereo sinüs: BS.1770'e göre yaklaşık -20 LUFS (stereo +3, K süzgeci ~0)
        let rate = 48_000;
        let amp = 10f32.powf(-20.0 / 20.0);
        let v: Vec<f32> = (0..rate * 5)
            .flat_map(|i| {
                let s = (i as f32 / rate as f32 * 1000.0 * std::f32::consts::TAU).sin() * amp;
                [s, s]
            })
            .collect();
        let d = WaveDoc::from_interleaved("t", rate as u32, 2, &v);
        let s = analyze(&d, 0, d.frames());
        assert!((s.channels[0].peak_db + 20.0).abs() < 0.1);
        assert!((s.channels[0].rms_db + 23.01).abs() < 0.1);
        let l = s.integrated_lufs.expect("ölçülmeli");
        assert!((l + 20.0).abs() < 0.5, "{l}");
        assert_eq!(s.channels[1].clipped, 0);
        assert!(s.correlation.is_some_and(|c| c > 0.999));
    }

    #[test]
    fn silence_is_found() {
        let mut v = vec![0.5f32; 48_000];
        v[10_000..30_000].fill(0.0);
        let d = WaveDoc::from_interleaved("t", 48_000, 1, &v);
        let r = find_silence(&d, 0, d.frames(), -60.0, 0.2);
        assert_eq!(r.len(), 1);
        assert!(
            (r[0].0 as i64 - 10_000).abs() <= 480 && (r[0].1 as i64 - 30_000).abs() <= 480,
            "{r:?}"
        );
    }
}
