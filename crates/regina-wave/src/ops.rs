//! Belge üzerindeki ses işlemleri: kazanç, geçişler (fade), normalleştirme, ters çevirme, efekt
//! zinciri, onarım ve zaman esnetme. Hepsi `[a, b)` kare aralığı ve kanal listesiyle çalışır;
//! komutlar ([`crate::command`]) bunların üzerine kuruludur.

use crate::WaveDoc;
use regina_audio::dsp::DspBank;
use regina_core::{AudioEffect, AudioEffectKind};
use serde::{Deserialize, Serialize};

/// Geçiş eğrisi.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    #[default]
    Linear,
    /// Logaritmik (kulakta doğal; hızlı başlar).
    Log,
    /// Üstel (yavaş başlar).
    Exp,
    /// S eğrisi (iki ucu yumuşak).
    SCurve,
    /// Eşit güç (sinüs): çapraz geçişlerde ses düşmez.
    EqualPower,
}

impl Curve {
    pub const ALL: [Curve; 5] =
        [Curve::Linear, Curve::Log, Curve::Exp, Curve::SCurve, Curve::EqualPower];

    pub fn label(self) -> &'static str {
        match self {
            Curve::Linear => "Doğrusal",
            Curve::Log => "Logaritmik",
            Curve::Exp => "Üstel",
            Curve::SCurve => "S eğrisi",
            Curve::EqualPower => "Eşit güç",
        }
    }

    /// `t` 0..1 → kazanç 0..1 (giriş geçişi).
    pub fn gain(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Curve::Linear => t,
            Curve::Log => (1.0 - (1.0 - t).powi(3)).clamp(0.0, 1.0),
            Curve::Exp => t * t * t,
            Curve::SCurve => t * t * (3.0 - 2.0 * t),
            Curve::EqualPower => (t * std::f32::consts::FRAC_PI_2).sin(),
        }
    }
}

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-9).log10()
}

/// Seçili kanalların listesi (`None` = hepsi); geçersiz dizinler atlanır.
pub fn chans(doc: &WaveDoc, sel: Option<&[usize]>) -> Vec<usize> {
    match sel {
        Some(v) if !v.is_empty() => {
            let mut v: Vec<usize> =
                v.iter().copied().filter(|c| *c < doc.channel_count()).collect();
            v.sort_unstable();
            v.dedup();
            v
        }
        _ => (0..doc.channel_count()).collect(),
    }
}

/// Her seçili kanalın `[a, b)` örneklerini `f` ile değiştirir (uzunluk aynı kalır).
pub fn map_channels(
    doc: &mut WaveDoc,
    a: usize,
    b: usize,
    ch: &[usize],
    mut f: impl FnMut(usize, &mut [f32]),
) {
    for &c in ch {
        let mut buf = doc.channels[c].read(a, b);
        f(c, &mut buf);
        doc.channels[c].write(a, &buf);
    }
}

pub fn gain(doc: &mut WaveDoc, a: usize, b: usize, ch: &[usize], db: f32) {
    let g = db_to_gain(db);
    map_channels(doc, a, b, ch, |_, s| s.iter_mut().for_each(|v| *v *= g));
}

/// Giriş (`fade_in`) ya da çıkış geçişi.
pub fn fade(doc: &mut WaveDoc, a: usize, b: usize, ch: &[usize], fade_in: bool, curve: Curve) {
    let n = b.saturating_sub(a).max(1) as f32;
    map_channels(doc, a, b, ch, |_, s| {
        for (i, v) in s.iter_mut().enumerate() {
            let t = (i as f32 + 0.5) / n;
            *v *= curve.gain(if fade_in { t } else { 1.0 - t });
        }
    });
}

/// Aralıktaki en yüksek mutlak örnek (kanallar boyunca).
pub fn peak(doc: &WaveDoc, a: usize, b: usize, ch: &[usize]) -> f32 {
    ch.iter()
        .map(|&c| {
            let (lo, hi) = doc.channels[c].min_max(a, b);
            lo.abs().max(hi.abs())
        })
        .fold(0.0, f32::max)
}

/// Tepeyi `peak_db`ye getirir; `independent` ise her kanal ayrı. Uygulanan kazançları (dB) döner.
pub fn normalize(
    doc: &mut WaveDoc,
    a: usize,
    b: usize,
    ch: &[usize],
    peak_db: f32,
    independent: bool,
) -> Vec<f32> {
    let target = db_to_gain(peak_db.min(0.0));
    let groups: Vec<Vec<usize>> =
        if independent { ch.iter().map(|c| vec![*c]).collect() } else { vec![ch.to_vec()] };
    let mut out = Vec::new();
    for g in groups {
        let p = peak(doc, a, b, &g);
        if p <= 1e-9 {
            out.push(0.0);
            continue;
        }
        let db = gain_to_db(target / p);
        gain(doc, a, b, &g, db);
        out.push(db);
    }
    out
}

pub fn reverse(doc: &mut WaveDoc, a: usize, b: usize, ch: &[usize]) {
    map_channels(doc, a, b, ch, |_, s| s.reverse());
}

pub fn invert(doc: &mut WaveDoc, a: usize, b: usize, ch: &[usize]) {
    map_channels(doc, a, b, ch, |_, s| s.iter_mut().for_each(|v| *v = -*v));
}

/// Doğru akım kaymasını (ortalama) kaldırır.
pub fn remove_dc(doc: &mut WaveDoc, a: usize, b: usize, ch: &[usize]) {
    map_channels(doc, a, b, ch, |_, s| {
        if s.is_empty() {
            return;
        }
        let mean = s.iter().map(|v| *v as f64).sum::<f64>() / s.len() as f64;
        s.iter_mut().for_each(|v| *v -= mean as f32);
    });
}

pub fn silence(doc: &mut WaveDoc, a: usize, b: usize, ch: &[usize]) {
    map_channels(doc, a, b, ch, |_, s| s.fill(0.0));
}

/// Bütün kanallara `frames` uzunluğunda sessizlik ekler.
pub fn insert_silence(doc: &mut WaveDoc, at: usize, frames: usize) {
    let z = vec![0.0; frames];
    for c in &mut doc.channels {
        c.splice(at, at, &z);
    }
    shift_markers(doc, at, frames as i64);
}

/// `[a, b)` aralığını bütün kanallardan siler.
pub fn delete(doc: &mut WaveDoc, a: usize, b: usize) {
    for c in &mut doc.channels {
        c.splice(a, b, &[]);
    }
    let n = (b - a) as u64;
    doc.markers.retain(|m| {
        !(m.start >= a as u64 && m.start < b as u64 && m.end.is_none_or(|e| e <= b as u64))
    });
    let fix = |x: u64| {
        if x >= b as u64 {
            x - n
        } else if x > a as u64 {
            a as u64
        } else {
            x
        }
    };
    for m in &mut doc.markers {
        m.start = fix(m.start);
        m.end = m.end.map(fix);
    }
    doc.tidy_markers();
}

/// Yalnız `[a, b)` kalır.
pub fn trim(doc: &mut WaveDoc, a: usize, b: usize) {
    let len = doc.frames();
    delete(doc, b, len);
    delete(doc, 0, a);
}

/// `at` konumuna iç içe örnekler ekler (kanal sayısı uyarlanır).
pub fn insert_interleaved(doc: &mut WaveDoc, at: usize, data: &[f32], src_channels: usize) {
    let n = src_channels.max(1);
    let frames = data.len() / n;
    let dst = doc.channel_count();
    for c in 0..dst {
        let col: Vec<f32> = (0..frames)
            .map(|f| match (n, dst) {
                (1, _) => data[f * n],
                (_, 1) => (0..n).map(|k| data[f * n + k]).sum::<f32>() / n as f32,
                _ => data[f * n + c.min(n - 1)],
            })
            .collect();
        doc.channels[c].splice(at, at, &col);
    }
    shift_markers(doc, at, frames as i64);
}

fn shift_markers(doc: &mut WaveDoc, at: usize, by: i64) {
    let f = |x: u64| if x >= at as u64 { (x as i64 + by).max(0) as u64 } else { x };
    for m in &mut doc.markers {
        m.start = f(m.start);
        m.end = m.end.map(f);
    }
    doc.tidy_markers();
}

/// Kanal işlemleri.
pub fn mix_to_mono(doc: &mut WaveDoc) {
    if doc.channel_count() < 2 {
        return;
    }
    let n = doc.channel_count() as f32;
    let len = doc.frames();
    let mut acc = vec![0.0f32; len];
    for c in &doc.channels {
        for (a, v) in acc.iter_mut().zip(c.to_vec()) {
            *a += v / n;
        }
    }
    doc.channels = vec![crate::samples::Samples::from_vec(acc)];
}

pub fn mono_to_stereo(doc: &mut WaveDoc) {
    if doc.channel_count() == 1 {
        let c = doc.channels[0].clone();
        doc.channels.push(c);
    }
}

pub fn swap_channels(doc: &mut WaveDoc) {
    if doc.channel_count() >= 2 {
        doc.channels.swap(0, 1);
    }
}

// ---------------------------------------------------------------------------
// Efekt zinciri (mikserdeki DSP ile aynı)
// ---------------------------------------------------------------------------

/// Zincirin örnek gecikmesi (spektral gürültü azaltma 1024 örnek geciktirir).
pub fn chain_latency(chain: &[AudioEffect]) -> usize {
    chain.iter().filter(|e| e.enabled && e.kind == AudioEffectKind::SpectralDenoise).count() * 1024
}

/// Efekt zincirini aralığa yıkıcı olarak uygular. Uyarlanabilir efektler (gürültü azaltma,
/// kompresör) ısınsın diye aralıktan önceki en çok `warmup` kare de işlenir ama yazılmaz;
/// gecikme telafi edilir. Kanallar ikişer ikişer (stereo) işlenir.
pub fn apply_chain(
    doc: &mut WaveDoc,
    a: usize,
    b: usize,
    ch: &[usize],
    chain: &[AudioEffect],
    plugins: Option<Box<dyn regina_audio::dsp::PluginProcessor>>,
) {
    if a >= b || chain.iter().all(|e| !e.enabled) {
        return;
    }
    let rate = doc.sample_rate;
    let lat = chain_latency(chain);
    // Gürültü azaltma gürültü tabanını ~1,5 sn'de öğrenir: daha uzun ısınma
    let warm_secs = if lat > 0 { 2.0 } else { 0.5 };
    let warm = ((rate as f32 * warm_secs) as usize).min(a);
    let start = a - warm;
    let len = doc.frames();
    let mut bank = match plugins {
        Some(p) => DspBank::with_plugins(p),
        None => DspBank::default(),
    };
    // Kanal çiftleri
    let mut pairs: Vec<(usize, Option<usize>)> = Vec::new();
    let mut i = 0;
    while i < ch.len() {
        pairs.push((ch[i], ch.get(i + 1).copied()));
        i += 2;
    }
    for (l, r) in pairs {
        bank.reset();
        let left = doc.channels[l].read(start, b);
        let right = r.map(|r| doc.channels[r].read(start, b)).unwrap_or_else(|| left.clone());
        let n = left.len();
        // Gecikme kadar sonrasını da besle (aralıktan sonrası ya da sessizlik)
        let tail_l = doc.channels[l].read(b, (b + lat).min(len));
        let tail_r = r
            .map(|r| doc.channels[r].read(b, (b + lat).min(len)))
            .unwrap_or_else(|| tail_l.clone());
        let total = n + lat;
        let mut buf = vec![0.0f32; total * 2];
        for f in 0..total {
            let (x, y) = if f < n {
                (left[f], right[f])
            } else {
                (
                    tail_l.get(f - n).copied().unwrap_or(0.0),
                    tail_r.get(f - n).copied().unwrap_or(0.0),
                )
            };
            buf[f * 2] = x;
            buf[f * 2 + 1] = y;
        }
        // Bloklar halinde işle (gerçek zamanlı DSP gibi)
        for block in buf.chunks_mut(2048) {
            bank.process(chain, block, rate);
        }
        let out_l: Vec<f32> = (warm..n).map(|f| buf[(f + lat) * 2]).collect();
        doc.channels[l].write(a, &out_l);
        if let Some(r) = r {
            let out_r: Vec<f32> = (warm..n).map(|f| buf[(f + lat) * 2 + 1]).collect();
            doc.channels[r].write(a, &out_r);
        }
    }
}

// ---------------------------------------------------------------------------
// Onarım
// ---------------------------------------------------------------------------

/// Tık / çıtırtı giderme: ikinci türevi yerel gürültü düzeyinin çok üstüne çıkan kısa bölgeler
/// komşu örneklerden kübik olarak yeniden kurulur. Düzeltilen tık sayısını döner.
pub fn declick(doc: &mut WaveDoc, a: usize, b: usize, ch: &[usize], sensitivity: f32) -> usize {
    let k = 12.0 - sensitivity.clamp(0.0, 1.0) * 8.0;
    let mut fixed = 0;
    map_channels(doc, a, b, ch, |_, s| {
        let n = s.len();
        if n < 32 {
            return;
        }
        let d2: Vec<f32> =
            (0..n)
                .map(|i| {
                    if i == 0 || i + 1 >= n {
                        0.0
                    } else {
                        (s[i + 1] - 2.0 * s[i] + s[i - 1]).abs()
                    }
                })
                .collect();
        // Kayan ortalama mutlak ikinci türev (256 örnek)
        let w = 256usize;
        let mut prefix = vec![0.0f64; n + 1];
        for i in 0..n {
            prefix[i + 1] = prefix[i] + d2[i] as f64;
        }
        let local = |i: usize| -> f32 {
            let lo = i.saturating_sub(w / 2);
            let hi = (i + w / 2).min(n);
            ((prefix[hi] - prefix[lo]) / (hi - lo).max(1) as f64) as f32
        };
        let mut i = 2;
        while i + 2 < n {
            let base = local(i).max(1e-5);
            if d2[i] > base * k {
                // Tık bölgesinin sonu (en çok 64 örnek)
                let mut j = i;
                while j + 1 < n && j - i < 64 && d2[j + 1] > base * k * 0.5 {
                    j += 1;
                }
                let lo = i.saturating_sub(2);
                let hi = (j + 2).min(n - 1);
                cubic_fill(s, lo, hi);
                fixed += 1;
                i = hi + 1;
            } else {
                i += 1;
            }
        }
    });
    fixed
}

/// `s[lo]` ile `s[hi]` arasını iki yandaki eğimlerle kübik Hermite eğrisiyle doldurur.
fn cubic_fill(s: &mut [f32], lo: usize, hi: usize) {
    if hi <= lo + 1 {
        return;
    }
    let p0 = s[lo];
    let p1 = s[hi];
    let m0 = if lo > 0 { s[lo] - s[lo - 1] } else { 0.0 };
    let m1 = if hi + 1 < s.len() { s[hi + 1] - s[hi] } else { 0.0 };
    let len = (hi - lo) as f32;
    for (k, v) in s.iter_mut().enumerate().take(hi).skip(lo + 1) {
        let t = (k - lo) as f32 / len;
        let (t2, t3) = (t * t, t * t * t);
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        *v = h00 * p0 + h10 * m0 * len + h01 * p1 + h11 * m1 * len;
    }
}

/// Kırpılma onarımı: `threshold` üstündeki ardışık örnekler kübik eğriyle yeniden kurulur;
/// sonra aralık tepe taşmasın diye hafifçe kısılır. Onarılan bölge sayısını döner.
pub fn declip(doc: &mut WaveDoc, a: usize, b: usize, ch: &[usize], threshold: f32) -> usize {
    let th = threshold.clamp(0.1, 1.0);
    let mut fixed = 0;
    let mut max_after = 0.0f32;
    map_channels(doc, a, b, ch, |_, s| {
        let n = s.len();
        let mut i = 1;
        while i + 1 < n {
            if s[i].abs() >= th && s[i - 1].abs() < th * 1.0001 {
                let mut j = i;
                while j + 1 < n && s[j + 1].abs() >= th && s[j + 1].signum() == s[i].signum() {
                    j += 1;
                }
                if j > i {
                    cubic_fill(s, i - 1, (j + 1).min(n - 1));
                    fixed += 1;
                }
                i = j + 1;
            } else {
                i += 1;
            }
        }
        max_after = s.iter().fold(max_after, |m, v| m.max(v.abs()));
    });
    if max_after > 1.0 {
        gain(doc, a, b, ch, gain_to_db(0.99 / max_after));
    }
    fixed
}

/// Nefes / düşük düzeyli bölümleri kısar: kısa pencerelerde RMS `threshold_db` altında ve
/// konuşmaya göre kısa olan bölgeler `reduction_db` kadar kısılır (yumuşak geçişle).
pub fn reduce_quiet(
    doc: &mut WaveDoc,
    a: usize,
    b: usize,
    ch: &[usize],
    threshold_db: f32,
    reduction_db: f32,
) -> usize {
    let rate = doc.sample_rate as usize;
    let win = (rate / 100).max(16); // 10 ms
    let len = b.saturating_sub(a);
    if len < win * 4 {
        return 0;
    }
    // Kanallar boyunca RMS
    let parts: Vec<Vec<f32>> = ch.iter().map(|&c| doc.channels[c].read(a, b)).collect();
    let nw = len / win;
    let th = db_to_gain(threshold_db);
    let quiet: Vec<bool> = (0..nw)
        .map(|w| {
            let mut acc = 0.0f64;
            for p in &parts {
                for v in &p[w * win..(w + 1) * win] {
                    acc += (*v as f64) * (*v as f64);
                }
            }
            ((acc / (win * parts.len().max(1)) as f64).sqrt() as f32) < th
        })
        .collect();
    // Kazanç zarfı, 20 ms yumuşatma
    let g_low = db_to_gain(-reduction_db.abs());
    let mut env = vec![1.0f32; len];
    for (w, q) in quiet.iter().enumerate() {
        if *q {
            env[w * win..(w + 1) * win].fill(g_low);
        }
    }
    let smooth = (rate / 50).max(1);
    let mut cur = 1.0f32;
    let k = 1.0 / smooth as f32;
    for v in env.iter_mut() {
        cur += (*v - cur) * k;
        *v = cur;
    }
    let regions = quiet.windows(2).filter(|w| !w[0] && w[1]).count() + usize::from(quiet[0]);
    map_channels(doc, a, b, ch, |_, s| {
        for (v, g) in s.iter_mut().zip(&env) {
            *v *= g;
        }
    });
    regions
}

// ---------------------------------------------------------------------------
// Zaman esnetme ve perde (Signalsmith Stretch, K7)
// ---------------------------------------------------------------------------

/// `[a, b)` aralığını `tempo` hızıyla (2 = iki kat hızlı, yarı uzunluk) ve `semitones` perde
/// kaydırmasıyla yeniden üretir. Uzunluk değişir; yeni uzunluğu (kare) döner.
pub fn stretch(doc: &mut WaveDoc, a: usize, b: usize, tempo: f64, semitones: f32) -> usize {
    let n = doc.channel_count();
    let input = doc.interleaved(a, b);
    let in_frames = input.len() / n.max(1);
    let tempo = tempo.clamp(0.1, 10.0);
    let out_frames = ((in_frames as f64) / tempo).round().max(1.0) as usize;
    if in_frames == 0 {
        return 0;
    }
    let mut st = signalsmith_stretch::Stretch::preset_default(n as u32, doc.sample_rate);
    st.set_transpose_factor_semitones(semitones, None);
    let mut out = vec![0.0f32; out_frames * n];
    st.exact(&input, &mut out);
    for c in 0..n {
        let col: Vec<f32> = (0..out_frames).map(|f| out[f * n + c]).collect();
        doc.channels[c].splice(a, b, &col);
    }
    // İşaretçiler: aralıktan sonrası kayar, içindekiler ölçeklenir
    let (a64, b64) = (a as u64, b as u64);
    let k = out_frames as f64 / in_frames as f64;
    let f = |x: u64| {
        if x >= b64 {
            (x as i64 + out_frames as i64 - in_frames as i64).max(0) as u64
        } else if x > a64 {
            a64 + ((x - a64) as f64 * k).round() as u64
        } else {
            x
        }
    };
    for m in &mut doc.markers {
        m.start = f(m.start);
        m.end = m.end.map(f);
    }
    doc.tidy_markers();
    out_frames
}

// ---------------------------------------------------------------------------
// Örnekleme hızı dönüşümü
// ---------------------------------------------------------------------------

/// Belgenin örnekleme hızını değiştirir (pencereli sinc). Süre korunur, işaretçiler ölçeklenir.
pub fn resample(doc: &mut WaveDoc, new_rate: u32) {
    let new_rate = new_rate.clamp(crate::MIN_RATE, crate::MAX_RATE);
    if new_rate == doc.sample_rate {
        return;
    }
    let ratio = new_rate as f64 / doc.sample_rate as f64;
    for c in &mut doc.channels {
        *c = crate::samples::Samples::from_vec(resample_vec(&c.to_vec(), ratio));
    }
    let f = |x: u64| (x as f64 * ratio).round() as u64;
    for m in &mut doc.markers {
        m.start = f(m.start);
        m.end = m.end.map(f);
    }
    doc.sample_rate = new_rate;
    doc.tidy_markers();
}

/// `ratio` = yeni hız / eski hız. Blackman pencereli sinc; indirmede kesim yeni Nyquist'e iner.
pub fn resample_vec(src: &[f32], ratio: f64) -> Vec<f32> {
    const HALF: f64 = 16.0;
    const OS: usize = 256;
    let out_len = (src.len() as f64 * ratio).round() as usize;
    if src.is_empty() || out_len == 0 {
        return Vec::new();
    }
    let cutoff = ratio.min(1.0) * 0.97;
    let taps = (HALF / cutoff).ceil();
    // Çekirdek tablosu |x| ∈ [0, taps]
    let table: Vec<f64> = (0..=(taps as usize * OS + 1))
        .map(|k| {
            let x = k as f64 / OS as f64;
            if x >= taps {
                return 0.0;
            }
            let s = if x == 0.0 {
                1.0
            } else {
                (std::f64::consts::PI * x * cutoff).sin() / (std::f64::consts::PI * x * cutoff)
            };
            let w = 0.42
                + 0.5 * (std::f64::consts::PI * x / taps).cos()
                + 0.08 * (2.0 * std::f64::consts::PI * x / taps).cos();
            s * w
        })
        .collect();
    let kernel = |x: f64| {
        let p = x.abs() * OS as f64;
        let i = p as usize;
        if i + 1 >= table.len() {
            return 0.0;
        }
        let f = p - i as f64;
        table[i] * (1.0 - f) + table[i + 1] * f
    };
    let n = src.len() as i64;
    let t = taps as i64;
    (0..out_len)
        .map(|j| {
            let pos = j as f64 / ratio;
            let i0 = pos.floor() as i64;
            let mut acc = 0.0f64;
            let mut wsum = 0.0f64;
            for i in (i0 - t + 1)..=(i0 + t) {
                let w = kernel(pos - i as f64);
                wsum += w;
                if (0..n).contains(&i) {
                    acc += w * src[i as usize] as f64;
                }
            }
            if wsum.abs() > 1e-9 { (acc / wsum) as f32 } else { 0.0 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_keeps_pitch_and_duration() {
        let mut d = mono(sine(48_000, 1.0, 1000.0, 0.5));
        d.markers.push(crate::Marker {
            id: Default::default(),
            name: "m".into(),
            start: 24_000,
            end: None,
        });
        resample(&mut d, 44_100);
        assert_eq!(d.sample_rate, 44_100);
        assert_eq!(d.frames(), 44_100);
        assert_eq!(d.markers[0].start, 22_050);
        let s = d.channels[0].read(2000, 42_000);
        let zc = s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let hz = zc as f32 / (40_000.0 / 44_100.0);
        assert!((hz - 1000.0).abs() < 5.0, "{hz}");
        let p = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((p - 0.5).abs() < 0.01, "{p}");
    }

    fn sine(rate: u32, secs: f32, hz: f32, amp: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize)
            .map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * amp)
            .collect()
    }

    fn mono(v: Vec<f32>) -> WaveDoc {
        WaveDoc::from_interleaved("t", 48_000, 1, &v)
    }

    #[test]
    fn gain_fade_normalize() {
        let mut d = mono(sine(48_000, 1.0, 440.0, 0.25));
        let all = chans(&d, None);
        normalize(&mut d, 0, 48_000, &all, -1.0, false);
        let p = peak(&d, 0, 48_000, &all);
        assert!((gain_to_db(p) + 1.0).abs() < 0.05, "{p}");
        fade(&mut d, 0, 4800, &all, true, Curve::Linear);
        assert!(d.channels[0].get(0).abs() < 1e-3);
        gain(&mut d, 0, 48_000, &all, -6.0206);
        let p2 = peak(&d, 4800, 48_000, &all);
        assert!((p2 - p / 2.0).abs() < 1e-3);
    }

    #[test]
    fn delete_insert_and_markers() {
        let mut d = mono(vec![1.0; 1000]);
        d.markers.push(crate::Marker {
            id: Default::default(),
            name: "a".into(),
            start: 800,
            end: None,
        });
        d.markers.push(crate::Marker {
            id: Default::default(),
            name: "r".into(),
            start: 100,
            end: Some(900),
        });
        delete(&mut d, 200, 300);
        assert_eq!(d.frames(), 900);
        let a = d.markers.iter().find(|m| m.name == "a").expect("a");
        assert_eq!(a.start, 700);
        let r = d.markers.iter().find(|m| m.name == "r").expect("r");
        assert_eq!((r.start, r.end), (100, Some(800)));
        insert_silence(&mut d, 0, 50);
        assert_eq!(d.frames(), 950);
        assert_eq!(d.channels[0].get(10), 0.0);
        assert_eq!(d.markers.iter().find(|m| m.name == "a").expect("a").start, 750);
        trim(&mut d, 50, 150);
        assert_eq!(d.frames(), 100);
    }

    #[test]
    fn chain_with_latency_is_compensated() {
        // Kısma 0 dB: gürültü azaltma birim süzgeç olur; gecikme telafisiyle çıktı girdiye eşit
        let src = sine(48_000, 0.5, 300.0, 0.5);
        let mut d = WaveDoc::from_interleaved("t", 48_000, 1, &src);
        let mut e = AudioEffect::new(AudioEffectKind::SpectralDenoise);
        e.params.insert("reduction".into(), 0.0);
        let all = chans(&d, None);
        apply_chain(&mut d, 4800, 19_200, &all, &[e], None);
        let out = d.channels[0].to_vec();
        let err = (6000..18_000).map(|i| (out[i] - src[i]).abs()).fold(0.0f32, f32::max);
        assert!(err < 0.02, "gecikme telafisi hatalı: {err}");
    }

    #[test]
    fn declick_and_declip_repair() {
        let mut v = sine(48_000, 0.2, 220.0, 0.3);
        v[5000] = 0.95;
        v[5001] = -0.9;
        let mut d = mono(v.clone());
        let all = chans(&d, None);
        let n = declick(&mut d, 0, v.len(), &all, 0.5);
        assert!(n >= 1);
        let fixed = d.channels[0].get(5000);
        assert!((fixed - v[4999]).abs() < 0.1, "{fixed}");
        // Kırpılmış sinüs
        let clipped: Vec<f32> =
            sine(48_000, 0.1, 100.0, 1.4).iter().map(|v| v.clamp(-1.0, 1.0)).collect();
        let mut d = mono(clipped);
        let regions = declip(&mut d, 0, 4800, &all, 0.99);
        assert!(regions >= 2, "{regions}");
        assert!(peak(&d, 0, 4800, &all) <= 1.0);
    }

    #[test]
    fn stretch_changes_length_keeps_pitch() {
        let mut d = mono(sine(48_000, 1.0, 440.0, 0.5));
        let n = stretch(&mut d, 0, 48_000, 2.0, 0.0);
        assert!((n as i64 - 24_000).abs() <= 1, "{n}");
        assert_eq!(d.frames(), n);
        // Sıfır geçişlerinden frekans ~440 Hz kalmalı
        let s = d.channels[0].read(4000, 20_000);
        let zc = s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let hz = zc as f32 / (16_000.0 / 48_000.0);
        assert!((hz - 440.0).abs() < 20.0, "{hz}");
    }
}
