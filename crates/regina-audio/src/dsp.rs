//! Ses efektleri: EQ, kompresör, limitör, yankı ve de-esser.
//!
//! Tümü stereo iç içe (`[L, R, L, R, ...]`) f32 tamponlar üzerinde yerinde çalışır ve
//! durumlarını efekt kimliğine göre saklar; atlama/arama sonrası `reset` ile sıfırlanır.

use regina_core::{AudioEffect, AudioEffectKind, EffectId};
use std::collections::HashMap;
use std::f64::consts::PI;

#[inline]
fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[inline]
fn lin_to_db(v: f32) -> f32 {
    20.0 * v.max(1e-9).log10()
}

/// Zaman sabitinden (ms) tek kutuplu yumuşatma katsayısı.
fn coeff(ms: f32, rate: f32) -> f32 {
    if ms <= 0.0 { 0.0 } else { (-1.0 / (ms * 0.001 * rate)).exp() }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FilterKind {
    LowShelf,
    HighShelf,
    Peaking,
    HighPass,
    BandPass,
    Notch,
}

/// RBJ biquad (devrik direkt form II), kanal başına durum.
#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z: [[f64; 2]; 2],
}

impl Biquad {
    pub fn new(kind: FilterKind, rate: f32, f0: f32, q: f32, gain_db: f32) -> Self {
        let mut b = Biquad::default();
        b.set(kind, rate, f0, q, gain_db);
        b
    }

    pub fn set(&mut self, kind: FilterKind, rate: f32, f0: f32, q: f32, gain_db: f32) {
        let fs = rate as f64;
        let f0 = (f0 as f64).clamp(1.0, fs * 0.49);
        let q = (q as f64).max(0.05);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let w0 = 2.0 * PI * f0 / fs;
        let (sn, cs) = w0.sin_cos();
        let alpha = sn / (2.0 * q);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::Peaking => (
                1.0 + alpha * a,
                -2.0 * cs,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cs,
                1.0 - alpha / a,
            ),
            FilterKind::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cs + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cs),
                    a * ((a + 1.0) - (a - 1.0) * cs - s),
                    (a + 1.0) + (a - 1.0) * cs + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cs),
                    (a + 1.0) + (a - 1.0) * cs - s,
                )
            }
            FilterKind::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cs + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cs),
                    a * ((a + 1.0) + (a - 1.0) * cs - s),
                    (a + 1.0) - (a - 1.0) * cs + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cs),
                    (a + 1.0) - (a - 1.0) * cs - s,
                )
            }
            FilterKind::HighPass => (
                (1.0 + cs) / 2.0,
                -(1.0 + cs),
                (1.0 + cs) / 2.0,
                1.0 + alpha,
                -2.0 * cs,
                1.0 - alpha,
            ),
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
            FilterKind::Notch => (1.0, -2.0 * cs, 1.0, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
        };
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    /// Ham katsayılarla (K ağırlıklandırma gibi önceden hesaplanmış filtreler).
    pub fn from_coeffs(b: [f64; 3], a: [f64; 2]) -> Self {
        Biquad { b0: b[0], b1: b[1], b2: b[2], a1: a[0], a2: a[1], z: [[0.0; 2]; 2] }
    }

    #[inline]
    pub fn run(&mut self, ch: usize, x: f32) -> f32 {
        let x = x as f64;
        let z = &mut self.z[ch];
        let y = self.b0 * x + z[0];
        z[0] = self.b1 * x - self.a1 * y + z[1];
        z[1] = self.b2 * x - self.a2 * y;
        y as f32
    }

    pub fn reset(&mut self) {
        self.z = [[0.0; 2]; 2];
    }
}

/// 3 bantlı EQ + alçak kesim.
#[derive(Clone, Debug)]
pub struct Eq {
    key: [u32; 8],
    hpf: Option<Biquad>,
    low: Biquad,
    mid: Biquad,
    high: Biquad,
}

impl Eq {
    fn new() -> Self {
        Eq {
            key: [u32::MAX; 8],
            hpf: None,
            low: Biquad::default(),
            mid: Biquad::default(),
            high: Biquad::default(),
        }
    }

    fn configure(&mut self, e: &AudioEffect, rate: f32) {
        let vals = [
            "hpf",
            "low_freq",
            "low_gain",
            "mid_freq",
            "mid_gain",
            "mid_q",
            "high_freq",
            "high_gain",
        ]
        .map(|k| e.param(k));
        let key = vals.map(f32::to_bits);
        if key == self.key {
            return;
        }
        self.key = key;
        let [hpf, lf, lg, mf, mg, mq, hf, hg] = vals;
        self.hpf = (hpf > 1.0).then(|| {
            let mut b = self.hpf.unwrap_or_default();
            b.set(FilterKind::HighPass, rate, hpf, std::f32::consts::FRAC_1_SQRT_2, 0.0);
            b
        });
        self.low.set(FilterKind::LowShelf, rate, lf, std::f32::consts::FRAC_1_SQRT_2, lg);
        self.mid.set(FilterKind::Peaking, rate, mf, mq, mg);
        self.high.set(FilterKind::HighShelf, rate, hf, std::f32::consts::FRAC_1_SQRT_2, hg);
    }

    fn process(&mut self, buf: &mut [f32]) {
        for frame in buf.chunks_exact_mut(2) {
            for (ch, s) in frame.iter_mut().enumerate() {
                let mut x = *s;
                if let Some(h) = &mut self.hpf {
                    x = h.run(ch, x);
                }
                x = self.low.run(ch, x);
                x = self.mid.run(ch, x);
                *s = self.high.run(ch, x);
            }
        }
    }
}

/// Kompresör (ileri beslemeli, stereo bağlı, yumuşak dizli).
#[derive(Clone, Debug, Default)]
pub struct Compressor {
    /// Anlık kazanç azaltma (dB, ≤ 0).
    gr: f32,
}

/// Kazanç hesaplayıcı: giriş seviyesine (dB) göre hedef kazanç değişimi (dB).
pub fn compressor_gain(level_db: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    let over = level_db - threshold;
    let slope = 1.0 / ratio.max(1.0) - 1.0;
    if knee > 0.0 && 2.0 * over.abs() <= knee {
        slope * (over + knee / 2.0).powi(2) / (2.0 * knee)
    } else if over > 0.0 {
        slope * over
    } else {
        0.0
    }
}

impl Compressor {
    /// `key`: yan zincir (algılama bu sinyalden; yoksa girişin kendisinden).
    fn process(&mut self, e: &AudioEffect, buf: &mut [f32], key: Option<&[f32]>, rate: f32) {
        let thr = e.param("threshold");
        let ratio = e.param("ratio");
        let knee = e.param("knee");
        let makeup = e.param("makeup");
        let att = coeff(e.param("attack"), rate);
        let rel = coeff(e.param("release"), rate);
        for (i, frame) in buf.chunks_exact_mut(2).enumerate() {
            let det = key.and_then(|k| k.get(i * 2..i * 2 + 2)).unwrap_or(frame);
            let peak = det[0].abs().max(det[1].abs());
            let target = compressor_gain(lin_to_db(peak), thr, ratio, knee);
            let c = if target < self.gr { att } else { rel };
            self.gr = target + (self.gr - target) * c;
            let g = db_to_lin(self.gr + makeup);
            frame[0] *= g;
            frame[1] *= g;
        }
    }

    /// Son kazanç azaltma (mikser göstergesi için).
    pub fn reduction_db(&self) -> f32 {
        self.gr
    }
}

/// Tepe limitörü: anlık atak, çıktı hiçbir zaman tavanı aşmaz.
#[derive(Clone, Debug)]
pub struct Limiter {
    g: f32,
}

impl Default for Limiter {
    fn default() -> Self {
        Limiter { g: 1.0 }
    }
}

impl Limiter {
    fn process(&mut self, e: &AudioEffect, buf: &mut [f32], rate: f32) {
        let ceiling = db_to_lin(e.param("ceiling"));
        let rel = coeff(e.param("release"), rate);
        for frame in buf.chunks_exact_mut(2) {
            let peak = frame[0].abs().max(frame[1].abs());
            let target = if peak > ceiling { ceiling / peak } else { 1.0 };
            self.g = if target < self.g { target } else { target + (self.g - target) * rel };
            frame[0] = (frame[0] * self.g).clamp(-ceiling, ceiling);
            frame[1] = (frame[1] * self.g).clamp(-ceiling, ceiling);
        }
    }
}

/// Freeverb (Schroeder-Moorer): 8 tarak + 4 tüm-geçiren filtre, kanal başına.
#[derive(Clone, Debug)]
pub struct Reverb {
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
}

#[derive(Clone, Debug)]
struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

#[derive(Clone, Debug)]
struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

const COMB_TUNING: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNING: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;

impl Reverb {
    fn new(rate: f32) -> Self {
        let k = rate / 44_100.0;
        let mk = |spread: usize| {
            (
                COMB_TUNING
                    .iter()
                    .map(|n| Comb {
                        buf: vec![0.0; (((n + spread) as f32) * k) as usize + 1],
                        pos: 0,
                        store: 0.0,
                    })
                    .collect::<Vec<_>>(),
                ALLPASS_TUNING
                    .iter()
                    .map(|n| Allpass {
                        buf: vec![0.0; (((n + spread) as f32) * k) as usize + 1],
                        pos: 0,
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let (cl, al) = mk(0);
        let (cr, ar) = mk(STEREO_SPREAD);
        Reverb { combs: [cl, cr], allpasses: [al, ar] }
    }

    fn process(&mut self, e: &AudioEffect, buf: &mut [f32]) {
        let feedback = e.param("room") * 0.28 + 0.7;
        let damp = e.param("damping") * 0.4;
        let wet = e.param("wet");
        let width = e.param("width");
        let wet1 = wet * 3.0 * (width / 2.0 + 0.5);
        let wet2 = wet * 3.0 * ((1.0 - width) / 2.0);
        let dry = 1.0 - wet * 0.5;
        for frame in buf.chunks_exact_mut(2) {
            let input = (frame[0] + frame[1]) * 0.015;
            let mut outs = [0f32; 2];
            for (ch, out) in outs.iter_mut().enumerate() {
                let mut acc = 0.0;
                for c in &mut self.combs[ch] {
                    let y = c.buf[c.pos];
                    c.store = y * (1.0 - damp) + c.store * damp;
                    c.buf[c.pos] = input + c.store * feedback;
                    c.pos = (c.pos + 1) % c.buf.len();
                    acc += y;
                }
                for a in &mut self.allpasses[ch] {
                    let b = a.buf[a.pos];
                    let y = -acc + b;
                    a.buf[a.pos] = acc + b * 0.5;
                    a.pos = (a.pos + 1) % a.buf.len();
                    acc = y;
                }
                *out = acc;
            }
            let (l, r) = (frame[0], frame[1]);
            frame[0] = l * dry + outs[0] * wet1 + outs[1] * wet2;
            frame[1] = r * dry + outs[1] * wet1 + outs[0] * wet2;
        }
    }
}

/// De-esser: yan zincirde sibilans bandını izler, yalnızca tiz bandı kısar.
#[derive(Clone, Debug)]
pub struct DeEsser {
    key: (u32, u32),
    detect: Biquad,
    split: Biquad,
    env: f32,
    gr: f32,
}

impl DeEsser {
    fn new() -> Self {
        DeEsser {
            key: (u32::MAX, 0),
            detect: Biquad::default(),
            split: Biquad::default(),
            env: 0.0,
            gr: 0.0,
        }
    }

    fn process(&mut self, e: &AudioEffect, buf: &mut [f32], rate: f32) {
        let freq = e.param("freq");
        let key = (freq.to_bits(), rate.to_bits());
        if key != self.key {
            self.key = key;
            self.detect.set(FilterKind::BandPass, rate, freq, 2.0, 0.0);
            self.gr = 0.0;
            self.split.set(
                FilterKind::HighShelf,
                rate,
                freq * 0.8,
                std::f32::consts::FRAC_1_SQRT_2,
                0.0,
            );
        }
        let thr = e.param("threshold");
        let max_red = e.param("reduction");
        let att = coeff(1.0, rate);
        let rel = coeff(60.0, rate);
        for (i, frame) in buf.chunks_exact_mut(2).enumerate() {
            let side = self.detect.run(0, frame[0]).abs().max(self.detect.run(1, frame[1]).abs());
            let c = if side > self.env { att } else { rel };
            self.env = side + (self.env - side) * c;
            // Dinamik tiz raf: kazanç her 32 örnekte güncellenir
            if i % 32 == 0 {
                let over = (lin_to_db(self.env) - thr).max(0.0);
                let gr = -over.min(max_red);
                if (gr - self.gr).abs() > 0.05 {
                    self.gr = gr;
                    self.split.set(
                        FilterKind::HighShelf,
                        rate,
                        freq * 0.8,
                        std::f32::consts::FRAC_1_SQRT_2,
                        gr,
                    );
                }
            }
            for (ch, s) in frame.iter_mut().enumerate() {
                *s = self.split.run(ch, *s);
            }
        }
    }
}

/// Bir efekt örneğinin durumu.
#[derive(Clone, Debug)]
pub enum DspState {
    Eq(Box<Eq>),
    Compressor(Compressor),
    Limiter(Limiter),
    Reverb(Box<Reverb>),
    DeEsser(Box<DeEsser>),
    Gate(Gate),
    Denoise(Box<crate::spectral::SpectralDenoiser>),
    Hum(Box<crate::spectral::HumRemover>),
    Bypass,
}

/// Gürültü kapısı: zarf eşiğin altına inince kazanç "azaltma" seviyesine iner.
#[derive(Clone, Debug)]
pub struct Gate {
    env: f32,
    g: f32,
}

impl Default for Gate {
    fn default() -> Self {
        Gate { env: 0.0, g: 1.0 }
    }
}

impl Gate {
    fn process(&mut self, e: &AudioEffect, buf: &mut [f32], key: Option<&[f32]>, rate: f32) {
        let thr = db_to_lin(e.param("threshold"));
        let floor = db_to_lin(e.param("range"));
        let att = coeff(e.param("attack"), rate);
        let rel = coeff(e.param("release"), rate);
        // Zarf: anlık yükselme, ~30 ms sönüm
        let decay = coeff(30.0, rate);
        for (i, frame) in buf.chunks_exact_mut(2).enumerate() {
            let det = key.and_then(|k| k.get(i * 2..i * 2 + 2)).unwrap_or(frame);
            let peak = det[0].abs().max(det[1].abs());
            self.env = if peak > self.env { peak } else { self.env * decay };
            let target = if self.env >= thr { 1.0 } else { floor };
            let c = if target > self.g { att } else { rel };
            self.g = target + (self.g - target) * c;
            frame[0] *= self.g;
            frame[1] *= self.g;
        }
    }
}

impl DspState {
    fn new(kind: AudioEffectKind, rate: f32) -> Self {
        match kind {
            AudioEffectKind::Eq => DspState::Eq(Box::new(Eq::new())),
            AudioEffectKind::Compressor => DspState::Compressor(Compressor::default()),
            AudioEffectKind::Limiter => DspState::Limiter(Limiter::default()),
            AudioEffectKind::Reverb => DspState::Reverb(Box::new(Reverb::new(rate))),
            AudioEffectKind::DeEsser => DspState::DeEsser(Box::new(DeEsser::new())),
            AudioEffectKind::Plugin => DspState::Bypass,
            AudioEffectKind::Gate => DspState::Gate(Gate::default()),
            AudioEffectKind::SpectralDenoise => {
                DspState::Denoise(Box::new(crate::spectral::SpectralDenoiser::new(rate)))
            }
            AudioEffectKind::HumRemoval => DspState::Hum(Box::default()),
        }
    }
}

/// Efekt zincirlerinin durumlarını tutar.
#[derive(Default)]
pub struct DspBank {
    states: HashMap<EffectId, (AudioEffectKind, u32, DspState)>,
    /// Eklenti işleyicisi (CLAP); yoksa eklentiler atlanır.
    pub plugins: Option<Box<dyn PluginProcessor>>,
}

/// Harici eklenti işleme arayüzü.
pub trait PluginProcessor: Send {
    /// `buf` stereo iç içe; başarısızsa dokunmadan bırakır.
    fn process(&mut self, effect: &AudioEffect, buf: &mut [f32], rate: u32);
    fn reset(&mut self) {}
}

impl DspBank {
    pub fn with_plugins(p: Box<dyn PluginProcessor>) -> Self {
        DspBank { states: HashMap::new(), plugins: Some(p) }
    }

    pub fn reset(&mut self) {
        self.states.clear();
        if let Some(p) = &mut self.plugins {
            p.reset();
        }
    }

    /// Zinciri sırayla uygular.
    pub fn process(&mut self, chain: &[AudioEffect], buf: &mut [f32], rate: u32) {
        self.process_keyed(chain, buf, None, rate);
    }

    /// Zinciri uygular; kompresör ve kapı algılamayı `key` sinyalinden yapar (yan zincir).
    pub fn process_keyed(
        &mut self,
        chain: &[AudioEffect],
        buf: &mut [f32],
        key: Option<&[f32]>,
        rate: u32,
    ) {
        let r = rate as f32;
        for e in chain.iter().filter(|e| e.enabled) {
            if e.kind == AudioEffectKind::Plugin {
                if let Some(p) = &mut self.plugins {
                    let mix = e.param("mix").clamp(0.0, 1.0);
                    if mix >= 0.999 {
                        p.process(e, buf, rate);
                    } else {
                        let dry = buf.to_vec();
                        p.process(e, buf, rate);
                        for (w, d) in buf.iter_mut().zip(dry) {
                            *w = d + (*w - d) * mix;
                        }
                    }
                }
                continue;
            }
            let entry =
                self.states.entry(e.id).or_insert_with(|| (e.kind, rate, DspState::new(e.kind, r)));
            if entry.0 != e.kind || entry.1 != rate {
                *entry = (e.kind, rate, DspState::new(e.kind, r));
            }
            match &mut entry.2 {
                DspState::Eq(eq) => {
                    eq.configure(e, r);
                    eq.process(buf);
                }
                DspState::Compressor(c) => c.process(e, buf, key, r),
                DspState::Limiter(l) => l.process(e, buf, r),
                DspState::Reverb(rv) => rv.process(e, buf),
                DspState::DeEsser(d) => d.process(e, buf, r),
                DspState::Gate(g) => g.process(e, buf, key, r),
                DspState::Denoise(d) => {
                    d.process(buf, e.param("reduction"), e.param("sensitivity"))
                }
                DspState::Hum(h) => h.process(
                    buf,
                    r,
                    if e.param("freq") >= 55.0 { 60.0 } else { 50.0 },
                    e.param("harmonics").round() as u32,
                    e.param("q"),
                ),
                DspState::Bypass => {}
            }
        }
    }

    /// Bir kompresör/de-esser örneğinin güncel kazanç azaltması (dB).
    pub fn reduction_db(&self, id: EffectId) -> Option<f32> {
        match &self.states.get(&id)?.2 {
            DspState::Compressor(c) => Some(c.reduction_db()),
            DspState::DeEsser(d) => Some(d.gr),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn sine(freq: f32, amp: f32, secs: f32) -> Vec<f32> {
        let n = (RATE as f32 * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * freq * i as f32 / RATE as f32).sin() * amp;
                [v, v]
            })
            .collect()
    }

    fn rms_tail(buf: &[f32]) -> f32 {
        let tail = &buf[buf.len() / 2..];
        (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt()
    }

    fn fx(kind: AudioEffectKind, set: &[(&str, f32)]) -> AudioEffect {
        let mut e = AudioEffect::new(kind);
        for (k, v) in set {
            e.params.insert((*k).into(), *v);
        }
        e
    }

    #[test]
    fn eq_boosts_and_cuts_bands() {
        let mut bank = DspBank::default();
        let e = fx(AudioEffectKind::Eq, &[("mid_freq", 1000.0), ("mid_gain", 12.0)]);
        let mut b = sine(1000.0, 0.1, 0.5);
        let before = rms_tail(&b);
        bank.process(std::slice::from_ref(&e), &mut b, RATE);
        let gain = 20.0 * (rms_tail(&b) / before).log10();
        assert!((gain - 12.0).abs() < 0.3, "orta bant {gain}");
        // Uzaktaki frekans etkilenmez
        let mut bank = DspBank::default();
        let mut b = sine(60.0, 0.1, 0.5);
        bank.process(std::slice::from_ref(&e), &mut b, RATE);
        let g2 = 20.0 * (rms_tail(&b) / 0.1 * 2f32.sqrt()).log10();
        assert!(g2.abs() < 0.5, "60 Hz {g2}");
        // Alçak kesim 40 Hz'i bastırır
        let mut bank = DspBank::default();
        let hp = fx(AudioEffectKind::Eq, &[("hpf", 200.0)]);
        let mut b = sine(40.0, 0.1, 1.0);
        bank.process(std::slice::from_ref(&hp), &mut b, RATE);
        assert!(rms_tail(&b) < 0.1 / 2f32.sqrt() * 0.1, "hpf");
    }

    #[test]
    fn compressor_reduces_loud_signal() {
        assert_eq!(compressor_gain(-30.0, -18.0, 4.0, 0.0), 0.0);
        assert!((compressor_gain(-6.0, -18.0, 4.0, 0.0) + 9.0).abs() < 1e-4);
        let mut bank = DspBank::default();
        let e = fx(
            AudioEffectKind::Compressor,
            &[("threshold", -20.0), ("ratio", 4.0), ("knee", 0.0), ("attack", 1.0)],
        );
        // −6 dBFS tepe sinüs: 14 dB aşım → ~10.5 dB azaltma
        let mut b = sine(200.0, 0.5, 1.0);
        bank.process(std::slice::from_ref(&e), &mut b, RATE);
        let peak = b[b.len() / 2..].iter().fold(0f32, |m, v| m.max(v.abs()));
        let peak_db = lin_to_db(peak);
        assert!(peak_db < -12.0 && peak_db > -19.0, "tepe {peak_db}");
        assert!(bank.reduction_db(e.id).is_some_and(|g| g < -5.0));
    }

    #[test]
    fn limiter_never_exceeds_ceiling() {
        let mut bank = DspBank::default();
        let e = fx(AudioEffectKind::Limiter, &[("ceiling", -3.0)]);
        let mut b = sine(440.0, 1.5, 0.3);
        bank.process(std::slice::from_ref(&e), &mut b, RATE);
        let ceil = db_to_lin(-3.0);
        assert!(b.iter().all(|v| v.abs() <= ceil + 1e-6));
        assert!(b.iter().fold(0f32, |m, v| m.max(v.abs())) > ceil * 0.95);
    }

    #[test]
    fn reverb_produces_tail() {
        let mut bank = DspBank::default();
        let e = fx(AudioEffectKind::Reverb, &[("wet", 0.5)]);
        // Kısa bir dürtü, sonra sessizlik
        let mut b = vec![0f32; RATE as usize * 2];
        b[0] = 1.0;
        b[1] = 1.0;
        bank.process(std::slice::from_ref(&e), &mut b, RATE);
        let tail: f32 =
            b[(RATE as usize / 4) * 2..(RATE as usize / 2) * 2].iter().map(|v| v.abs()).sum();
        assert!(tail > 0.01, "kuyruk {tail}");
        assert!(b.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn de_esser_cuts_sibilance_only() {
        let e = fx(
            AudioEffectKind::DeEsser,
            &[("freq", 6000.0), ("threshold", -30.0), ("reduction", 12.0)],
        );
        let mut bank = DspBank::default();
        let mut s = sine(7000.0, 0.3, 0.5);
        let before = rms_tail(&s);
        bank.process(std::slice::from_ref(&e), &mut s, RATE);
        let cut = 20.0 * (rms_tail(&s) / before).log10();
        assert!(cut < -6.0, "sibilans {cut}");
        let mut bank = DspBank::default();
        let mut v = sine(300.0, 0.3, 0.5);
        let before = rms_tail(&v);
        bank.process(std::slice::from_ref(&e), &mut v, RATE);
        let keep = 20.0 * (rms_tail(&v) / before).log10();
        assert!(keep.abs() < 0.5, "ses tonu {keep}");
    }
}
