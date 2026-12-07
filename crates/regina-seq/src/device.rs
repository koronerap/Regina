//! Ses cihazı: cpal ana bilgisayarı (Windows'ta WASAPI; derlemede açılırsa ASIO, Linux'ta ALSA /
//! JACK, macOS'ta CoreAudio), giriş / çıkış cihazı ve tampon boyutu.
//!
//! Motor cpal çıkış geri çağrısında doğrudan çalışır (araya tampon girmez): gecikme yalnız cihaz
//! tamponu kadardır. Cihaz hızı oturum hızından farklıysa çıkış ve giriş doğrusal ara
//! değerlemeyle dönüştürülür.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::engine::{self, Engine, EngineHandle};

/// Cihaz ayarları (tercihlerde saklanır).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceConfig {
    /// cpal ana bilgisayarı adı ("WASAPI", "ASIO", "JACK", "ALSA", "CoreAudio").
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub input: Option<String>,
    /// Tampon boyutu (kare); `None` = cihazın varsayılanı.
    #[serde(default)]
    pub buffer: Option<u32>,
    /// Kayıt ve izleme için giriş açılsın mı.
    #[serde(default)]
    pub use_input: bool,
    /// MIDI giriş aygıtı (klavye / kontrolcü); `None` = kapalı.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_input: Option<String>,
}

/// Kullanılabilir ana bilgisayarlar.
pub fn hosts() -> Vec<String> {
    cpal::available_hosts().iter().map(|h| h.name().to_string()).collect()
}

fn host(name: Option<&str>) -> cpal::Host {
    if let Some(n) = name
        && let Some(id) = cpal::available_hosts().into_iter().find(|h| h.name() == n)
        && let Ok(h) = cpal::host_from_id(id)
    {
        return h;
    }
    cpal::default_host()
}

fn device_name(d: &cpal::Device) -> String {
    d.description().map(|x| x.to_string()).unwrap_or_else(|_| "?".into())
}

/// Çıkış cihazlarının adları.
pub fn outputs(host_name: Option<&str>) -> Vec<String> {
    host(host_name)
        .output_devices()
        .map(|it| it.map(|d| device_name(&d)).collect())
        .unwrap_or_default()
}

/// Giriş cihazlarının adları.
pub fn inputs(host_name: Option<&str>) -> Vec<String> {
    host(host_name)
        .input_devices()
        .map(|it| it.map(|d| device_name(&d)).collect())
        .unwrap_or_default()
}

/// Çıkış cihazının desteklediği tampon aralığı.
pub fn buffer_range(cfg: &DeviceConfig) -> Option<(u32, u32)> {
    let h = host(cfg.host.as_deref());
    let d = find_output(&h, cfg.output.as_deref())?;
    match d.default_output_config().ok()?.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } => Some((*min, *max)),
        cpal::SupportedBufferSize::Unknown => None,
    }
}

fn find_output(h: &cpal::Host, name: Option<&str>) -> Option<cpal::Device> {
    if let Some(n) = name
        && let Ok(mut it) = h.output_devices()
        && let Some(d) = it.find(|d| device_name(d) == n)
    {
        return Some(d);
    }
    h.default_output_device()
}

fn find_input(h: &cpal::Host, name: Option<&str>) -> Option<cpal::Device> {
    if let Some(n) = name
        && let Ok(mut it) = h.input_devices()
        && let Some(d) = it.find(|d| device_name(d) == n)
    {
        return Some(d);
    }
    h.default_input_device()
}

/// Açık cihaz (düşürülünce akışlar kapanır).
pub struct Device {
    _out: cpal::Stream,
    _in: Option<cpal::Stream>,
    pub host: String,
    pub output: String,
    pub input: Option<String>,
    pub rate: u32,
    pub buffer: Option<u32>,
    pub in_channels: usize,
}

/// İstenen hızı destekleyen yapılandırma (yoksa cihazın varsayılanı).
fn pick_config(
    configs: Vec<cpal::SupportedStreamConfigRange>,
    default: cpal::SupportedStreamConfig,
    rate: u32,
) -> cpal::SupportedStreamConfig {
    let score = |c: &cpal::SupportedStreamConfigRange| {
        (c.sample_format() == cpal::SampleFormat::F32) as u8 * 2 + (c.channels() >= 2) as u8
    };
    let mut ok: Vec<_> = configs.into_iter().filter(|c| c.contains_rate(rate)).collect();
    ok.sort_by_key(|c| std::cmp::Reverse(score(c)));
    ok.into_iter().next().map(|c| c.with_sample_rate(rate)).unwrap_or(default)
}

fn buffer_size(supported: &cpal::SupportedBufferSize, want: Option<u32>) -> cpal::BufferSize {
    match (want, supported) {
        (Some(n), cpal::SupportedBufferSize::Range { min, max }) => {
            cpal::BufferSize::Fixed(n.clamp(*min, *max))
        }
        (Some(n), cpal::SupportedBufferSize::Unknown) => cpal::BufferSize::Fixed(n),
        (None, _) => cpal::BufferSize::Default,
    }
}

/// Cihazı açar ve motoru içine yerleştirir.
pub fn open(cfg: &DeviceConfig, session_rate: u32) -> Result<(Device, EngineHandle), String> {
    let h = host(cfg.host.as_deref());
    let host_name = h.id().name().to_string();
    let out_dev = find_output(&h, cfg.output.as_deref()).ok_or("ses çıkış cihazı bulunamadı")?;
    let out_name = device_name(&out_dev);
    let default = out_dev.default_output_config().map_err(|e| e.to_string())?;
    let configs: Vec<_> =
        out_dev.supported_output_configs().map(|it| it.collect()).unwrap_or_default();
    let supported = pick_config(configs, default, session_rate);
    let dev_rate = supported.sample_rate();
    let mut config = supported.config();
    config.buffer_size = buffer_size(supported.buffer_size(), cfg.buffer);
    let buffer = match config.buffer_size {
        cpal::BufferSize::Fixed(n) => Some(n),
        cpal::BufferSize::Default => None,
    };
    // Giriş
    let mut in_stream = None;
    let mut in_name = None;
    let mut in_cons = None;
    let mut in_channels = 0;
    if cfg.use_input
        && let Some(in_dev) = find_input(&h, cfg.input.as_deref())
    {
        match open_input(&in_dev, dev_rate, session_rate, cfg.buffer) {
            Ok((s, cons, ch)) => {
                in_name = Some(device_name(&in_dev));
                in_stream = Some(s);
                in_cons = Some(cons);
                in_channels = ch;
            }
            Err(e) => tracing::warn!("ses girişi açılamadı: {e}"),
        }
    }
    let (handle, engine) = engine::pair(session_rate, in_cons, in_channels);
    let out = match supported.sample_format() {
        cpal::SampleFormat::F32 => build_out::<f32>(&out_dev, config, engine, session_rate),
        cpal::SampleFormat::I16 => build_out::<i16>(&out_dev, config, engine, session_rate),
        cpal::SampleFormat::U16 => build_out::<u16>(&out_dev, config, engine, session_rate),
        cpal::SampleFormat::I32 => build_out::<i32>(&out_dev, config, engine, session_rate),
        other => return Err(format!("desteklenmeyen örnek biçimi: {other:?}")),
    }?;
    out.play().map_err(|e| e.to_string())?;
    if let Some(s) = &in_stream {
        s.play().map_err(|e| e.to_string())?;
    }
    tracing::info!(
        "DAW cihazı: {host_name} / {out_name}, {dev_rate} Hz, tampon {buffer:?}, giriş {in_name:?}"
    );
    Ok((
        Device {
            _out: out,
            _in: in_stream,
            host: host_name,
            output: out_name,
            input: in_name,
            rate: dev_rate,
            buffer,
            in_channels,
        },
        handle,
    ))
}

/// Doğrusal ara değerlemeli akış dönüştürücü (çıkış: motor hızından cihaz hızına).
struct OutResampler {
    /// Motor hızında stereo kareler.
    src: Vec<f32>,
    len: usize,
    pos: f64,
    step: f64,
}

impl OutResampler {
    fn new(engine_rate: u32, dev_rate: u32) -> Self {
        OutResampler {
            src: vec![0.0; 2 * 1024],
            len: 0,
            pos: 0.0,
            step: engine_rate as f64 / dev_rate.max(1) as f64,
        }
    }

    /// Bir stereo kare üretir.
    fn next(&mut self, engine: &mut Engine) -> (f32, f32) {
        let mut i = self.pos as usize;
        while i + 1 >= self.len {
            // Tüketilenleri at, motordan 256 kare daha iste
            let keep = self.len.saturating_sub(i);
            self.src.copy_within(i * 2..(i + keep) * 2, 0);
            self.pos -= i as f64;
            self.len = keep;
            let add = 256.min(self.src.len() / 2 - self.len);
            engine.process(&mut self.src[self.len * 2..(self.len + add) * 2]);
            self.len += add;
            i = self.pos as usize;
        }
        let t = (self.pos - i as f64) as f32;
        let l = self.src[i * 2] + (self.src[i * 2 + 2] - self.src[i * 2]) * t;
        let r = self.src[i * 2 + 1] + (self.src[i * 2 + 3] - self.src[i * 2 + 1]) * t;
        self.pos += self.step;
        (l, r)
    }
}

fn build_out<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut engine: Engine,
    engine_rate: u32,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let dev_rate = config.sample_rate;
    let shared = engine_shared(&engine);
    let same = dev_rate == engine_rate;
    let mut tmp = vec![0.0f32; 2 * 2048];
    let mut rs = OutResampler::new(engine_rate, dev_rate);
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _info: &cpal::OutputCallbackInfo| {
                let t0 = Instant::now();
                let frames = data.len() / channels.max(1);
                let mut done = 0;
                while done < frames {
                    let m = (frames - done).min(tmp.len() / 2);
                    if same {
                        engine.process(&mut tmp[..m * 2]);
                    } else {
                        for f in 0..m {
                            let (l, r) = rs.next(&mut engine);
                            tmp[f * 2] = l;
                            tmp[f * 2 + 1] = r;
                        }
                    }
                    for f in 0..m {
                        let frame = &mut data[(done + f) * channels..(done + f + 1) * channels];
                        let (l, r) = (tmp[f * 2], tmp[f * 2 + 1]);
                        match frame.len() {
                            1 => frame[0] = T::from_sample((l + r) * 0.5),
                            _ => {
                                frame[0] = T::from_sample(l);
                                frame[1] = T::from_sample(r);
                                for s in frame.iter_mut().skip(2) {
                                    *s = T::from_sample(0.0f32);
                                }
                            }
                        }
                    }
                    done += m;
                }
                let budget = frames as f32 / dev_rate.max(1) as f32;
                let load = t0.elapsed().as_secs_f32() / budget.max(1e-6);
                shared.load.store(load.to_bits(), Ordering::Relaxed);
            },
            |e| tracing::warn!("DAW çıkış akışı hatası: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

fn engine_shared(e: &Engine) -> std::sync::Arc<engine::Shared> {
    e.shared()
}

fn open_input(
    device: &cpal::Device,
    want_rate: u32,
    engine_rate: u32,
    buffer: Option<u32>,
) -> Result<(cpal::Stream, rtrb::Consumer<f32>, usize), String> {
    let default = device.default_input_config().map_err(|e| e.to_string())?;
    let configs: Vec<_> =
        device.supported_input_configs().map(|it| it.collect()).unwrap_or_default();
    let supported = pick_config(configs, default, want_rate);
    let mut config = supported.config();
    config.buffer_size = buffer_size(supported.buffer_size(), buffer);
    let ch = config.channels as usize;
    let rate = config.sample_rate;
    let (prod, cons) = rtrb::RingBuffer::<f32>::new((engine_rate as usize * ch * 2).max(8192));
    let s = match supported.sample_format() {
        cpal::SampleFormat::F32 => build_in::<f32>(device, config, prod, rate, engine_rate),
        cpal::SampleFormat::I16 => build_in::<i16>(device, config, prod, rate, engine_rate),
        cpal::SampleFormat::U16 => build_in::<u16>(device, config, prod, rate, engine_rate),
        cpal::SampleFormat::I32 => build_in::<i32>(device, config, prod, rate, engine_rate),
        other => return Err(format!("desteklenmeyen giriş biçimi: {other:?}")),
    }?;
    Ok((s, cons, ch))
}

fn build_in<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut prod: rtrb::Producer<f32>,
    dev_rate: u32,
    engine_rate: u32,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let ch = config.channels as usize;
    let step = dev_rate as f64 / engine_rate.max(1) as f64;
    let same = dev_rate == engine_rate;
    // Hız dönüştürme durumu: önceki kare ve kesirli konum
    let mut prev = vec![0.0f32; ch.max(1)];
    let mut cur = vec![0.0f32; ch.max(1)];
    let mut pos = 0.0f64;
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                if same {
                    let n = prod.slots().min(data.len());
                    let n = n - n % ch.max(1);
                    if let Ok(mut c) = prod.write_chunk_uninit(n) {
                        let (a, b) = c.as_mut_slices();
                        for (d, s) in a.iter_mut().chain(b.iter_mut()).zip(data) {
                            d.write(<f32 as FromSample<T>>::from_sample_(*s));
                        }
                        // SAFETY: bütün yuvalar yazıldı.
                        unsafe { c.commit_all() };
                    }
                    return;
                }
                for frame in data.chunks_exact(ch.max(1)) {
                    std::mem::swap(&mut prev, &mut cur);
                    for (c, s) in cur.iter_mut().zip(frame) {
                        *c = <f32 as FromSample<T>>::from_sample_(*s);
                    }
                    // `pos` önceki kare ile bu kare arasında [0, 1)
                    while pos < 1.0 {
                        // Halka doluysa kare düşer (konum yine ilerler)
                        if prod.slots() >= ch {
                            let t = pos as f32;
                            for c in 0..ch {
                                let _ = prod.push(prev[c] + (cur[c] - prev[c]) * t);
                            }
                        }
                        pos += step;
                    }
                    pos -= 1.0;
                }
            },
            |e| tracing::warn!("DAW giriş akışı hatası: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}
