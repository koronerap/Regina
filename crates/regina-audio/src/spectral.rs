//! Spektral gürültü azaltma ve uğultu (50 / 60 Hz) giderme.
//!
//! Spektral kapı: 1024 örneklik Hann pencereli STFT (%75 örtüşme). Gürültü tabanı her frekans
//! kutusu için "en az istatistik" ile öğrenilir (yumuşatılmış gücün son ~1,5 sn'deki en küçüğü);
//! gürültü tabanının çok üstünde olmayan kutular kısılır (Wiener benzeri kazanç, zamanda
//! yumuşatılmış, en çok `reduction` dB). Ayrı bir gürültü profili kaydetmeye gerek yoktur.

use std::f32::consts::PI;

const N: usize = 1024;
const HOP: usize = N / 4;
const BINS: usize = N / 2 + 1;

/// Yerinde radix-2 FFT (karmaşık; `inverse` ise 1/N ölçeklemesiz ters dönüşüm).
pub fn fft(re: &mut [f32], im: &mut [f32], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    // Bit ters sıralama
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * PI / len as f32 * if inverse { 1.0 } else { -1.0 };
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < n {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (ar, ai) = (re[i + k], im[i + k]);
                let (br, bi) = (re[i + k + len / 2], im[i + k + len / 2]);
                let (tr, ti) = (br * cr - bi * ci, br * ci + bi * cr);
                re[i + k] = ar + tr;
                im[i + k] = ai + ti;
                re[i + k + len / 2] = ar - tr;
                im[i + k + len / 2] = ai - ti;
                let nc = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nc;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Tek kanallı spektral kapı durumu.
#[derive(Clone, Debug)]
struct Channel {
    /// Giriş halkası (son N örnek); `in_pos` en eski örnek.
    input: Vec<f32>,
    in_pos: usize,
    /// Çıkış örtüşme-toplama tamponu.
    output: Vec<f32>,
    /// Bir sonraki STFT'ye kalan örnek sayısı.
    countdown: usize,
    /// Çıkış okuma konumu.
    out_pos: usize,
    smooth_power: Vec<f32>,
    /// Gürültü tabanı tahmini.
    noise: Vec<f32>,
    /// En az istatistik: alt pencere en küçükleri.
    min_cur: Vec<f32>,
    min_prev: Vec<f32>,
    frames_in_window: usize,
    gain: Vec<f32>,
    /// Çalışma tamponları (ses iş parçacığında bellek ayrılmasın).
    re: Vec<f32>,
    im: Vec<f32>,
    ms: Vec<f32>,
    win: Vec<f32>,
}

impl Channel {
    fn new() -> Self {
        Channel {
            input: vec![0.0; N],
            in_pos: 0,
            output: vec![0.0; N],
            countdown: HOP,
            out_pos: 0,
            smooth_power: vec![0.0; BINS],
            noise: vec![1e-9; BINS],
            min_cur: vec![f32::MAX; BINS],
            min_prev: vec![f32::MAX; BINS],
            frames_in_window: 0,
            gain: vec![1.0; BINS],
            re: vec![0.0; N],
            im: vec![0.0; N],
            ms: vec![0.0; BINS],
            win: Vec::with_capacity(25),
        }
    }
}

/// Stereo spektral gürültü azaltıcı.
#[derive(Clone, Debug)]
pub struct SpectralDenoiser {
    ch: [Channel; 2],
    window: Vec<f32>,
    rate: f32,
}

impl SpectralDenoiser {
    pub fn new(rate: f32) -> Self {
        let window = (0..N).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / N as f32).cos()).collect();
        SpectralDenoiser { ch: [Channel::new(), Channel::new()], window, rate }
    }

    /// `reduction_db`: en çok kısma; `sensitivity` 0..1 (yüksek = daha çok kutu gürültü sayılır).
    pub fn process(&mut self, buf: &mut [f32], reduction_db: f32, sensitivity: f32) {
        let floor = 10f32.powf(-reduction_db.max(0.0) / 20.0);
        let over = 1.0 + sensitivity.clamp(0.0, 1.0) * 5.0;
        // ~1,5 sn'lik en az istatistik penceresi (iki alt pencere)
        let sub_frames = ((0.75 * self.rate) / HOP as f32).max(4.0) as usize;
        let frames = buf.len() / 2;
        for c in 0..2 {
            for f in 0..frames {
                let x = buf[f * 2 + c];
                let ch = &mut self.ch[c];
                // Halkaya yaz (en eski örneğin yerine)
                ch.input[ch.in_pos] = x;
                ch.in_pos = (ch.in_pos + 1) % N;
                // Çıkış: N örnek gecikmeli
                let y = ch.output[ch.out_pos];
                ch.output[ch.out_pos] = 0.0;
                ch.out_pos = (ch.out_pos + 1) % N;
                buf[f * 2 + c] = y;
                ch.countdown -= 1;
                if ch.countdown == 0 {
                    ch.countdown = HOP;
                    Self::frame(ch, &self.window, floor, over, sub_frames);
                }
            }
        }
    }

    fn frame(ch: &mut Channel, window: &[f32], floor: f32, over: f32, sub_frames: usize) {
        let mut re = std::mem::take(&mut ch.re);
        let mut im = std::mem::take(&mut ch.im);
        for i in 0..N {
            re[i] = ch.input[(ch.in_pos + i) % N] * window[i];
        }
        im.fill(0.0);
        fft(&mut re, &mut im, false);
        for k in 0..BINS {
            let p = re[k] * re[k] + im[k] * im[k];
            ch.smooth_power[k] = 0.7 * ch.smooth_power[k] + 0.3 * p;
            ch.min_cur[k] = ch.min_cur[k].min(ch.smooth_power[k]);
        }
        // Gürültü tabanı: en az istatistik, komşu kutuların ortancasıyla sınırlı (sürekli tonlar
        // ve armonikler gürültü sayılmasın)
        let mut ms = std::mem::take(&mut ch.ms);
        let mut win = std::mem::take(&mut ch.win);
        for k in 0..BINS {
            ms[k] = ch.min_cur[k].min(ch.min_prev[k]).max(1e-12);
        }
        for k in 0..BINS {
            win.clear();
            win.extend_from_slice(&ms[k.saturating_sub(12)..(k + 13).min(BINS)]);
            let mid = win.len() / 2;
            let med = *win.select_nth_unstable_by(mid, |a, b| a.total_cmp(b)).1;
            ch.noise[k] = ms[k].min(med * 3.0) * 1.5;
        }
        ch.ms = ms;
        ch.win = win;
        for k in 0..BINS {
            let sp = ch.smooth_power[k];
            // Wiener benzeri kazanç, zamanda yumuşatılmış (müzikal gürültüyü azaltır)
            let snr = (sp / (ch.noise[k] * over)).max(0.0);
            let g = (1.0 - 1.0 / snr.max(1e-6)).clamp(floor, 1.0);
            ch.gain[k] = if g > ch.gain[k] {
                0.5 * ch.gain[k] + 0.5 * g
            } else {
                0.8 * ch.gain[k] + 0.2 * g
            };
        }
        ch.frames_in_window += 1;
        if ch.frames_in_window >= sub_frames {
            ch.frames_in_window = 0;
            std::mem::swap(&mut ch.min_prev, &mut ch.min_cur);
            ch.min_cur.fill(f32::MAX);
        }
        for k in 0..BINS {
            let g = ch.gain[k];
            re[k] *= g;
            im[k] *= g;
            if k > 0 && k < N / 2 {
                re[N - k] = re[k];
                im[N - k] = -im[k];
            }
        }
        fft(&mut re, &mut im, true);
        // Hann analiz + %75 örtüşme toplama: ölçek 1/(N * 1.5)
        let norm = 1.0 / (N as f32 * 1.5);
        for i in 0..N {
            let idx = (ch.out_pos + i) % N;
            ch.output[idx] += re[i] * norm * window[i];
        }
        ch.re = re;
        ch.im = im;
    }
}

/// 50 / 60 Hz uğultu ve harmoniklerini çentik filtrelerle giderir.
#[derive(Clone, Debug)]
pub struct HumRemover {
    notches: Vec<crate::dsp::Biquad>,
    config: (f32, u32, f32),
}

impl HumRemover {
    pub fn new() -> Self {
        HumRemover { notches: Vec::with_capacity(12), config: (0.0, 0, 0.0) }
    }

    pub fn process(&mut self, buf: &mut [f32], rate: f32, freq: f32, harmonics: u32, q: f32) {
        let cfg = (freq, harmonics, q);
        if cfg != self.config {
            self.config = cfg;
            // Kapasite önceden ayrılı: otomasyonla değişse de ses iş parçacığında ayırmaz
            self.notches.clear();
            self.notches.extend(
                (1..=harmonics.clamp(1, 12))
                    .map(|h| freq * h as f32)
                    .filter(|f| *f < rate * 0.45)
                    .map(|f| {
                        crate::dsp::Biquad::new(
                            crate::dsp::FilterKind::Notch,
                            rate,
                            f,
                            q.max(1.0),
                            0.0,
                        )
                    }),
            );
        }
        for frame in buf.chunks_exact_mut(2) {
            for n in &mut self.notches {
                frame[0] = n.run(0, frame[0]);
                frame[1] = n.run(1, frame[1]);
            }
        }
    }
}

impl Default for HumRemover {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_roundtrip() {
        let mut re: Vec<f32> = (0..64).map(|i| ((i * 7) % 13) as f32 - 6.0).collect();
        let orig = re.clone();
        let mut im = vec![0.0; 64];
        fft(&mut re, &mut im, false);
        fft(&mut re, &mut im, true);
        for (a, b) in re.iter().zip(orig.iter()) {
            assert!((a / 64.0 - b).abs() < 1e-3);
        }
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn denoiser_reduces_steady_noise_and_keeps_tone() {
        let rate = 48_000.0;
        let n = 48_000 * 3;
        let mut seed = 7u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            ((seed >> 16) as f32 / 65536.0 - 0.5) * 0.1
        };
        // Yalnız gürültü
        let mut only = vec![0.0f32; n * 2];
        for v in only.iter_mut() {
            *v = noise();
        }
        let before = rms(&only[n..]);
        let mut d = SpectralDenoiser::new(rate);
        d.process(&mut only, 18.0, 0.5);
        let after = rms(&only[n..]);
        assert!(after < before * 0.4, "gürültü azalmalı: {before} → {after}");
        // Gürültü + güçlü ton: ton korunur
        let mut mix = vec![0.0f32; n * 2];
        for f in 0..n {
            let t = (2.0 * PI * 440.0 * f as f32 / rate).sin() * 0.5;
            mix[f * 2] = t + noise();
            mix[f * 2 + 1] = t + noise();
        }
        let mut d = SpectralDenoiser::new(rate);
        d.process(&mut mix, 18.0, 0.5);
        let tone = rms(&mix[n..]);
        assert!(tone > 0.25, "ton korunmalı: {tone}");
    }

    #[test]
    fn hum_remover_notches_50hz() {
        let rate = 48_000.0;
        let n = 48_000;
        let mut buf = vec![0.0f32; n * 2];
        for f in 0..n {
            let v = (2.0 * PI * 50.0 * f as f32 / rate).sin() * 0.5;
            buf[f * 2] = v;
            buf[f * 2 + 1] = v;
        }
        let mut h = HumRemover::new();
        h.process(&mut buf, rate, 50.0, 4, 30.0);
        let out = rms(&buf[n..]);
        assert!(out < 0.05, "uğultu kalmamalı: {out}");
    }
}
