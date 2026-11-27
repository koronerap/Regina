//! cpal ses çıkışı.
//!
//! Mikser iş parçacığı kilitsiz halka tampona (rtrb) yazar; cpal geri çağrısı okur ve
//! çalınan kare sayısını sayar. Bu sayaç oynatma sırasında ana saattir.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Çıkışla paylaşılan durum.
#[derive(Default)]
pub struct OutputShared {
    /// Cihaza teslim edilen stereo kare sayısı.
    pub frames_played: AtomicU64,
    /// Tamponda veri yokken sessizlik basılan kare sayısı.
    pub underruns: AtomicU64,
    /// Geri çağrı → hoparlör gecikmesi (µs).
    pub latency_us: AtomicU64,
    /// true iken geri çağrı tamponu boşaltır ve bayrağı indirir.
    pub flush: AtomicBool,
    /// Son bloğun tepe seviyesi (f32 bitleri).
    pub peak_l: AtomicU32,
    pub peak_r: AtomicU32,
}

pub struct AudioOutput {
    _stream: cpal::Stream,
    sample_rate: u32,
    channels: u16,
    producer: rtrb::Producer<f32>,
    shared: Arc<OutputShared>,
    device_name: String,
}

impl AudioOutput {
    /// Varsayılan çıkış cihazını açar.
    pub fn open() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("ses çıkış cihazı bulunamadı")?;
        let device_name =
            device.description().map(|d| d.to_string()).unwrap_or_else(|_| "?".into());
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let sample_rate = supported.sample_rate();
        let channels = supported.channels();
        let config = supported.config();
        // ~0.75 sn'lik tampon
        let (producer, consumer) = rtrb::RingBuffer::<f32>::new((sample_rate as usize) * 2 * 3 / 4);
        let shared = Arc::new(OutputShared::default());
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&device, config, consumer, shared.clone()),
            cpal::SampleFormat::I16 => build::<i16>(&device, config, consumer, shared.clone()),
            cpal::SampleFormat::U16 => build::<u16>(&device, config, consumer, shared.clone()),
            cpal::SampleFormat::I32 => build::<i32>(&device, config, consumer, shared.clone()),
            other => return Err(format!("desteklenmeyen örnek biçimi: {other:?}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        tracing::info!("ses çıkışı: {device_name}, {sample_rate} Hz, {channels} kanal");
        Ok(AudioOutput { _stream: stream, sample_rate, channels, producer, shared, device_name })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    pub fn shared(&self) -> Arc<OutputShared> {
        self.shared.clone()
    }

    /// Tamponda yer olan stereo kare sayısı.
    pub fn free_frames(&self) -> usize {
        self.producer.slots() / 2
    }

    /// Tamponda bekleyen (henüz çalınmamış) kare sayısı.
    pub fn queued_frames(&self) -> usize {
        (self.producer.buffer().capacity() - self.producer.slots()) / 2
    }

    /// Stereo iç içe örnekleri ekler; eklenen kare sayısını döndürür.
    pub fn push(&mut self, data: &[f32]) -> usize {
        let frames = (self.producer.slots() / 2).min(data.len() / 2);
        let n = frames * 2;
        if n == 0 {
            return 0;
        }
        if let Ok(mut chunk) = self.producer.write_chunk_uninit(n) {
            let (a, b) = chunk.as_mut_slices();
            for (dst, src) in a.iter_mut().chain(b.iter_mut()).zip(&data[..n]) {
                dst.write(*src);
            }
            unsafe { chunk.commit_all() };
        }
        frames
    }

    /// Tamponu boşaltmasını ister ve (en fazla 200 ms) bekler.
    pub fn flush(&self) {
        self.shared.flush.store(true, Ordering::SeqCst);
        let t = std::time::Instant::now();
        while self.shared.flush.load(Ordering::SeqCst) && t.elapsed().as_millis() < 200 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.shared.flush.store(false, Ordering::SeqCst);
    }

    pub fn frames_played(&self) -> u64 {
        self.shared.frames_played.load(Ordering::Relaxed)
    }

    pub fn latency_secs(&self) -> f64 {
        self.shared.latency_us.load(Ordering::Relaxed) as f64 / 1e6
    }
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut consumer: rtrb::Consumer<f32>,
    shared: Arc<OutputShared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                // Boşaltma isteğinde tık sesi olmaması için kalan sesi kısa bir solmayla kapat.
                let flushing = shared.flush.load(Ordering::Acquire);
                let buf_frames = data.len() / channels.max(1);
                let fade =
                    if flushing { (consumer.slots() / 2).min(256).min(buf_frames) } else { 0 };
                let ts = info.timestamp();
                if let Some(lat) = ts.playback.checked_duration_since(ts.callback) {
                    shared.latency_us.store(lat.as_micros() as u64, Ordering::Relaxed);
                }
                let mut played = 0u64;
                let mut under = 0u64;
                let mut pl = 0f32;
                let mut pr = 0f32;
                for (index, frame) in data.chunks_mut(channels.max(1)).enumerate() {
                    let (mut l, mut r) = if flushing && index >= fade {
                        (0.0, 0.0)
                    } else if consumer.slots() >= 2 {
                        played += 1;
                        (consumer.pop().unwrap_or(0.0), consumer.pop().unwrap_or(0.0))
                    } else {
                        under += 1;
                        (0.0, 0.0)
                    };
                    if flushing && index < fade {
                        let g = 1.0 - (index + 1) as f32 / fade as f32;
                        l *= g;
                        r *= g;
                    }
                    pl = pl.max(l.abs());
                    pr = pr.max(r.abs());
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
                if flushing {
                    let n = consumer.slots();
                    if let Ok(chunk) = consumer.read_chunk(n) {
                        chunk.commit_all();
                    }
                    shared.flush.store(false, Ordering::Release);
                }
                shared.frames_played.fetch_add(played, Ordering::Relaxed);
                shared.underruns.fetch_add(under, Ordering::Relaxed);
                shared.peak_l.store(pl.to_bits(), Ordering::Relaxed);
                shared.peak_r.store(pr.to_bits(), Ordering::Relaxed);
            },
            |e| tracing::warn!("ses akışı hatası: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}
