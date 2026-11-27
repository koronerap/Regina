//! Sekans ses miksajı.
//!
//! Kaynaklar uyumlanmış PCM dosyalarıdır (bkz. `regina_media::audio`). Mikser istenen çıkış
//! örnek hızında, rastgele erişimli ve durumsuz çalışır (yalnızca kısma/kapı zarfları durum
//! tutar); bu sayede önizleme, scrub ve dışa aktarma aynı kodu kullanır.

use regina_core::*;
use regina_media::audio::PcmFile;
use std::collections::HashMap;
use std::sync::Arc;

/// Varlık → PCM dosyası.
pub trait PcmSource {
    fn pcm(&self, asset: AssetId) -> Option<Arc<PcmFile>>;
}

impl PcmSource for HashMap<AssetId, Arc<PcmFile>> {
    fn pcm(&self, asset: AssetId) -> Option<Arc<PcmFile>> {
        self.get(&asset).cloned()
    }
}

pub fn db_to_gain(db: f32) -> f32 {
    if db <= -96.0 { 0.0 } else { 10f32.powf(db / 20.0) }
}

pub fn gain_to_db(g: f32) -> f32 {
    if g <= 1e-6 { -96.0 } else { 20.0 * g.log10() }
}

/// Bir bloğun tepe seviyeleri.
#[derive(Copy, Clone, Debug, Default)]
pub struct Levels {
    pub peak_l: f32,
    pub peak_r: f32,
}

/// Perde korumalı germe için tane (grain) boyutu (PCM karesi).
const GRAIN: f64 = 2048.0;
const HOP: f64 = GRAIN / 2.0;
/// Kazançların yeniden hesaplandığı alt blok uzunluğu.
const SUB_BLOCK: usize = 32;
/// Otomatik kısma miktarı.
const DUCK_DB: f32 = -14.0;

pub struct Mixer {
    duck_gain: f32,
    gate_env: HashMap<ClipId, f32>,
    /// İç içe sekans klipleri için alt mikserler.
    nested: HashMap<ClipId, Mixer>,
    /// Track / bus / ana çıkış efekt durumları.
    pub dsp: crate::dsp::DspBank,
    scratch: Vec<f32>,
    clip_scratch: Vec<f32>,
    /// Son bloğun tepe seviyeleri: track / bus kimliği (`as_u64`) → (L, R); ana çıkış = 0.
    pub levels: HashMap<u64, (f32, f32)>,
}

/// Ana çıkışın seviye anahtarı.
pub const MASTER_LEVEL_KEY: u64 = 0;

fn peaks(buf: &[f32]) -> (f32, f32) {
    buf.chunks_exact(2).fold((0f32, 0f32), |(l, r), f| (l.max(f[0].abs()), r.max(f[1].abs())))
}

fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (angle.cos() * std::f32::consts::SQRT_2, angle.sin() * std::f32::consts::SQRT_2)
}

/// İç içe sekans derinlik sınırı.
const MAX_NEST_DEPTH: u32 = 8;

/// Bir klibin örnek kaynağı: uyumlanmış PCM ya da iç içe sekanstan miks edilmiş tampon.
enum SampleSrc {
    Pcm(Arc<PcmFile>),
    /// Stereo iç içe tampon; `offset` tamponun ilk örneğinin kaynak konumu (örnek).
    Buffer {
        data: Vec<f32>,
        offset: f64,
        rate: f64,
    },
}

impl SampleSrc {
    fn rate(&self) -> f64 {
        match self {
            SampleSrc::Pcm(p) => p.sample_rate() as f64,
            SampleSrc::Buffer { rate, .. } => *rate,
        }
    }

    fn sample_at(&self, pos: f64) -> (f32, f32) {
        match self {
            SampleSrc::Pcm(p) => p.sample_at(pos),
            SampleSrc::Buffer { data, offset, .. } => {
                let x = pos - offset;
                let n = data.len() / 2;
                if x < 0.0 || n == 0 {
                    return (0.0, 0.0);
                }
                let i = x.floor() as usize;
                if i + 1 >= n {
                    return if i < n { (data[i * 2], data[i * 2 + 1]) } else { (0.0, 0.0) };
                }
                let f = (x - i as f64) as f32;
                let l = data[i * 2] + (data[i * 2 + 2] - data[i * 2]) * f;
                let r = data[i * 2 + 1] + (data[i * 2 + 3] - data[i * 2 + 1]) * f;
                (l, r)
            }
        }
    }
}

/// Bir klibin geçişlerle uzatılmış etkin aralığı ve geçiş bilgileri.
struct ClipSpan<'a> {
    clip: &'a Clip,
    start: Time,
    end: Time,
    /// (geçiş başı, süre, eğri) — bu klip sağ taraftaysa giriş çapraz geçişi
    xfade_in: Option<(Time, Time, CrossfadeCurve)>,
    /// bu klip sol taraftaysa çıkış çapraz geçişi
    xfade_out: Option<(Time, Time, CrossfadeCurve)>,
}

fn spans(track: &Track) -> Vec<ClipSpan<'_>> {
    track
        .clips
        .iter()
        .map(|c| {
            let mut s =
                ClipSpan { clip: c, start: c.start, end: c.end(), xfade_in: None, xfade_out: None };
            for tr in track.transitions_of(c.id) {
                let (a, _) = tr.range(if tr.right == c.id { c.start } else { c.end() });
                if tr.right == c.id {
                    s.start = a;
                    s.xfade_in = Some((a, tr.duration, tr.audio_curve));
                } else if tr.left == c.id {
                    s.end = a + tr.duration;
                    s.xfade_out = Some((a, tr.duration, tr.audio_curve));
                }
            }
            s
        })
        .collect()
}

impl Default for Mixer {
    fn default() -> Self {
        Mixer::new()
    }
}

impl Mixer {
    pub fn new() -> Self {
        Mixer {
            duck_gain: 1.0,
            gate_env: HashMap::new(),
            nested: HashMap::new(),
            dsp: crate::dsp::DspBank::with_plugins(Box::new(crate::clap::ClapProcessor::default())),
            scratch: Vec::new(),
            clip_scratch: Vec::new(),
            levels: HashMap::new(),
        }
    }

    /// Kısma/kapı durumunu sıfırlar (seek sonrası).
    pub fn reset(&mut self) {
        self.duck_gain = 1.0;
        self.gate_env.clear();
        self.nested.clear();
        self.dsp.reset();
    }

    /// `start` zamanından başlayarak `out` tamponunu (stereo, iç içe) doldurur.
    pub fn mix(
        &mut self,
        project: &Project,
        sources: &dyn PcmSource,
        start: Time,
        out: &mut [f32],
        out_rate: u32,
    ) -> Levels {
        self.mix_sequence(project, &project.sequence, sources, start, out, out_rate, 0)
    }

    /// Belirli bir sekansı miksler (iç içe sekanslar özyinelemeli).
    #[allow(clippy::too_many_arguments)]
    fn mix_sequence(
        &mut self,
        project: &Project,
        seq: &Sequence,
        sources: &dyn PcmSource,
        start: Time,
        out: &mut [f32],
        out_rate: u32,
        depth: u32,
    ) -> Levels {
        out.fill(0.0);
        let frames = out.len() / 2;
        if frames == 0 || out_rate == 0 {
            return Levels::default();
        }
        let end = start + Time::from_samples(frames as i64, out_rate);
        let any_solo = seq.any_audio_solo();
        let start_s = start.as_seconds();
        let inv_rate = 1.0 / out_rate as f64;

        // Otomatik kısma: bu blokta kısma hedefi olmayan bir ses çalıyor mu?
        let mut voice_active = false;
        let mut has_targets = false;
        for tr in &seq.audio_tracks {
            if tr.muted || (any_solo && !tr.solo) {
                continue;
            }
            for c in tr.clips_in(start, end) {
                if c.muted || !c.enabled {
                    continue;
                }
                if c.duck_target {
                    has_targets = true;
                } else {
                    voice_active = true;
                }
            }
        }
        let duck_target = if voice_active && has_targets { db_to_gain(DUCK_DB) } else { 1.0 };
        let duck_from = self.duck_gain;
        // Saldırı ~80 ms, bırakma ~400 ms
        let block_secs = frames as f32 / out_rate as f32;
        let tau = if duck_target < duck_from { 0.08 } else { 0.4 };
        let k = 1.0 - (-block_secs / tau).exp();
        let duck_to = duck_from + (duck_target - duck_from) * k;
        self.duck_gain = duck_to;

        let mut bus_bufs: HashMap<BusId, Vec<f32>> =
            seq.buses.iter().map(|b| (b.id, vec![0.0f32; frames * 2])).collect();
        for tr in &seq.audio_tracks {
            if tr.muted || (any_solo && !tr.solo) {
                self.levels.insert(tr.id.as_u64(), (0.0, 0.0));
                continue;
            }
            let track_gain = db_to_gain(tr.volume_db);
            let (pan_l, pan_r) = pan_gains(tr.pan);
            let mut tb = std::mem::take(&mut self.scratch);
            tb.clear();
            tb.resize(frames * 2, 0.0);

            for span in spans(tr) {
                if span.end <= start || span.start >= end {
                    continue;
                }
                let c = span.clip;
                if c.muted || !c.enabled || c.is_freeze() {
                    continue;
                }
                let clip_start = c.start.as_seconds();
                let src_in = c.source_in.as_seconds();
                let src_out = c.source_out().as_seconds();
                let speed = c.speed.max(1e-6);
                let ramp = c.speed_ramp.is_some();
                let pcm = match &c.source {
                    ClipSource::Nested { sequence, stream: MediaStream::Audio, .. } => {
                        if depth >= MAX_NEST_DEPTH {
                            continue;
                        }
                        let Some(nseq) = project.sequence_by_id(*sequence) else { continue };
                        // Bu blokta gereken kaynak aralığı (sn)
                        let pos = |t: Time| -> f64 {
                            let d = c.source_offset(t - c.start).as_seconds();
                            if c.reverse { src_out - d } else { src_in + d }
                        };
                        let a = pos(span.start.max(start));
                        let b = pos(span.end.min(end));
                        let pad = GRAIN / out_rate as f64 * speed + 0.02;
                        let lo = (a.min(b) - pad).max(0.0);
                        let hi = a.max(b) + pad;
                        let n = ((hi - lo) * out_rate as f64).ceil() as usize + 2;
                        let mut buf = vec![0.0f32; n * 2];
                        let sub = self.nested.entry(c.id).or_default();
                        sub.mix_sequence(
                            project,
                            nseq,
                            sources,
                            Time::from_seconds(lo),
                            &mut buf,
                            out_rate,
                            depth + 1,
                        );
                        SampleSrc::Buffer {
                            data: buf,
                            offset: lo * out_rate as f64,
                            rate: out_rate as f64,
                        }
                    }
                    _ => {
                        let Some(asset) = c.asset() else { continue };
                        let Some(pcm) = sources.pcm(asset) else { continue };
                        SampleSrc::Pcm(pcm)
                    }
                };
                let pcm_rate = pcm.rate();
                let stretch = !ramp && c.preserve_pitch && (speed - 1.0).abs() > 0.01 && !c.reverse;
                // Rampada kaynak konumu (sn) klip içi zamanın fonksiyonu; alt blok uçlarında hesaplanır.
                let ramp_src = |t: Time| -> f64 {
                    let d = c.source_offset(t - c.start).as_seconds();
                    if c.reverse { src_out - d } else { src_in + d }
                };
                let gate_amount = c.denoise.clamp(0.0, 1.0);
                let mut env = *self.gate_env.get(&c.id).unwrap_or(&0.0);

                let gain_at = |t: Time| -> f32 {
                    let local = t - c.start;
                    let mut g =
                        db_to_gain(c.volume_db.eval(local) + c.normalize_gain_db + c.clip_gain_db)
                            * track_gain;
                    g *= c.fade_factor(t.clamp_to(c.start, c.end() - Time(1)));
                    if let Some((a, d, curve)) = span.xfade_in {
                        let p = ((t - a).as_seconds() / d.as_seconds().max(1e-6)).clamp(0.0, 1.0);
                        g *= curve.gain(p as f32, true);
                    }
                    if let Some((a, d, curve)) = span.xfade_out {
                        let p = ((t - a).as_seconds() / d.as_seconds().max(1e-6)).clamp(0.0, 1.0);
                        g *= curve.gain(p as f32, false);
                    }
                    g
                };
                // Klip tamponu: kanal eşleme, faz, pan ve klip efektleri burada uygulanır
                let mut cb = std::mem::take(&mut self.clip_scratch);
                cb.clear();
                cb.resize(frames * 2, 0.0);
                let (cpan_l, cpan_r) = pan_gains(c.audio_pan);
                let phase = if c.invert_phase { -1.0f32 } else { 1.0 };
                let cmap = c.channel_map;

                let mut i = 0usize;
                while i < frames {
                    let n = SUB_BLOCK.min(frames - i);
                    let t_a = start + Time::from_samples(i as i64, out_rate);
                    let t_b = start + Time::from_samples((i + n) as i64, out_rate);
                    let g_a = gain_at(t_a);
                    let g_b = gain_at(t_b);
                    let (rs_a, rs_b) =
                        if ramp { (ramp_src(t_a), ramp_src(t_b)) } else { (0.0, 0.0) };
                    let duck_a = if c.duck_target {
                        duck_from + (duck_to - duck_from) * (i as f32 / frames as f32)
                    } else {
                        1.0
                    };
                    let duck_b = if c.duck_target {
                        duck_from + (duck_to - duck_from) * ((i + n) as f32 / frames as f32)
                    } else {
                        1.0
                    };
                    for j in 0..n {
                        let f = i + j;
                        let t = start_s + f as f64 * inv_rate;
                        let ts = Time::from_seconds(t);
                        if ts < span.start || ts >= span.end {
                            continue;
                        }
                        let local = t - clip_start;
                        let (l, r) = if ramp {
                            let frac = j as f64 / n as f64;
                            pcm.sample_at((rs_a + (rs_b - rs_a) * frac) * pcm_rate)
                        } else if stretch {
                            // Granüler zaman germe: tane başlangıçları hızla ilerler, içerik 1x okunur.
                            let nloc = local * pcm_rate;
                            let k = (nloc / HOP).floor();
                            let mut acc = (0.0f32, 0.0f32);
                            for g in [k - 1.0, k] {
                                let off = nloc - g * HOP;
                                if !(0.0..GRAIN).contains(&off) {
                                    continue;
                                }
                                let w = 0.5 - 0.5 * (std::f64::consts::TAU * off / GRAIN).cos();
                                let pos = src_in * pcm_rate + g * HOP * speed + off;
                                if pos / pcm_rate > src_out + 0.05 {
                                    continue;
                                }
                                let s = pcm.sample_at(pos);
                                acc.0 += s.0 * w as f32;
                                acc.1 += s.1 * w as f32;
                            }
                            acc
                        } else {
                            let src_t = if c.reverse {
                                src_out - local * speed
                            } else {
                                src_in + local * speed
                            };
                            pcm.sample_at(src_t * pcm_rate)
                        };
                        let frac = j as f32 / n as f32;
                        let mut g =
                            (g_a + (g_b - g_a) * frac) * (duck_a + (duck_b - duck_a) * frac);
                        if gate_amount > 0.0 {
                            let lvl = l.abs().max(r.abs());
                            let coef = if lvl > env { 0.01 } else { 0.0005 };
                            env += (lvl - env) * coef;
                            let threshold = 0.004 + gate_amount * 0.06;
                            let gate = (env / threshold).clamp(0.0, 1.0);
                            g *= gate * gate;
                        }
                        let (l, r) = cmap.apply(l, r);
                        cb[f * 2] = l * g * phase * cpan_l;
                        cb[f * 2 + 1] = r * g * phase * cpan_r;
                    }
                    i += n;
                }
                if gate_amount > 0.0 {
                    self.gate_env.insert(c.id, env);
                }
                if !c.audio_effects.is_empty() {
                    self.dsp.process(&c.audio_effects, &mut cb, out_rate);
                }
                for (d, s) in tb.chunks_exact_mut(2).zip(cb.chunks_exact(2)) {
                    d[0] += s[0] * pan_l;
                    d[1] += s[1] * pan_r;
                }
                self.clip_scratch = cb;
            }
            // Track efektleri, ölçüm ve yönlendirme
            if !tr.audio_effects.is_empty() {
                self.dsp.process(&tr.audio_effects, &mut tb, out_rate);
            }
            self.levels.insert(tr.id.as_u64(), peaks(&tb));
            let dst = match tr.bus.and_then(|b| bus_bufs.get_mut(&b)) {
                Some(b) => b,
                None => &mut *out,
            };
            for (d, s) in dst.iter_mut().zip(tb.iter()) {
                *d += *s;
            }
            self.scratch = tb;
        }
        // Bus'lar → ana çıkış
        for bus in &seq.buses {
            let Some(mut bb) = bus_bufs.remove(&bus.id) else { continue };
            if bus.muted {
                self.levels.insert(bus.id.as_u64(), (0.0, 0.0));
                continue;
            }
            let g = db_to_gain(bus.volume_db);
            let (pl, pr) = pan_gains(bus.pan);
            for f in bb.chunks_exact_mut(2) {
                f[0] *= g * pl;
                f[1] *= g * pr;
            }
            if !bus.effects.is_empty() {
                self.dsp.process(&bus.effects, &mut bb, out_rate);
            }
            self.levels.insert(bus.id.as_u64(), peaks(&bb));
            for (d, s) in out.iter_mut().zip(bb.iter()) {
                *d += *s;
            }
        }
        // Ana çıkış
        let mg = db_to_gain(seq.master.volume_db);
        if (mg - 1.0).abs() > 1e-6 {
            for v in out.iter_mut() {
                *v *= mg;
            }
        }
        if !seq.master.effects.is_empty() {
            self.dsp.process(&seq.master.effects, out, out_rate);
        }
        if depth == 0 {
            self.levels.insert(MASTER_LEVEL_KEY, peaks(out));
        }

        let mut levels = Levels::default();
        for frame in out.chunks_exact_mut(2) {
            frame[0] = soft_clip(frame[0]);
            frame[1] = soft_clip(frame[1]);
            levels.peak_l = levels.peak_l.max(frame[0].abs());
            levels.peak_r = levels.peak_r.max(frame[1].abs());
        }
        levels
    }
}

/// Yumuşak sınırlayıcı: 0.9'un üstünü yuvarlar, ±1'i aşmaz.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.9 {
        return x;
    }
    let over = a - 0.9;
    let y = 0.9 + 0.1 * (over / 0.1).tanh();
    y.copysign(x)
}

/// Normalleştirme için gereken kazancı hesaplar (hedef tepe −1 dBFS).
pub fn normalization_gain_db(pcm: &PcmFile, start: Time, duration: Time) -> f32 {
    let rate = pcm.sample_rate();
    let (peak, _) = pcm.levels(start.to_samples(rate), duration.to_samples(rate));
    if peak <= 1e-5 {
        return 0.0;
    }
    (-1.0 - gain_to_db(peak)).clamp(-24.0, 24.0)
}
