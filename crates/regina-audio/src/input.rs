//! cpal ses girişi (kayıt).
//!
//! Giriş geri çağrısı bellek ayırmaz: örnekleri kilitsiz halka tampona (rtrb) f32 olarak yazar
//! ve tepe düzeyini atomik olarak yayınlar. Tüketici (kaydedici iş parçacığı) tamponu boşaltır.

use cpal::SizedSample;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Girişle paylaşılan durum.
#[derive(Default)]
pub struct InputShared {
    /// Son bloğun kanal başına tepe düzeyi (f32 bitleri; ilk iki kanal).
    pub peak: [AtomicU32; 2],
    /// Tampon dolduğu için atılan örnek sayısı.
    pub dropped: AtomicU64,
}

/// Açık giriş akışı. Akış (`cpal::Stream`) bazı platformlarda iş parçacıkları arasında
/// taşınamaz: oluşturulduğu iş parçacığında tutulmalıdır.
pub struct AudioInput {
    _stream: cpal::Stream,
    sample_rate: u32,
    channels: u16,
    device_name: String,
    shared: Arc<InputShared>,
}

fn device_name(d: &cpal::Device) -> String {
    d.description().map(|d| d.to_string()).unwrap_or_else(|_| "?".into())
}

/// Giriş cihazlarının adları (varsayılan başta).
pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut out = Vec::new();
    if let Some(d) = host.default_input_device() {
        out.push(device_name(&d));
    }
    if let Ok(list) = host.input_devices() {
        for d in list {
            let n = device_name(&d);
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

impl AudioInput {
    /// Adı verilen (yoksa varsayılan) giriş cihazını açar. Örnekler `consumer`a iç içe yazılır.
    pub fn open(
        name: Option<&str>,
        seconds: f32,
    ) -> Result<(AudioInput, rtrb::Consumer<f32>), String> {
        let host = cpal::default_host();
        let device = match name {
            Some(n) => host
                .input_devices()
                .map_err(|e| e.to_string())?
                .find(|d| device_name(d) == n)
                .or_else(|| host.default_input_device()),
            None => host.default_input_device(),
        }
        .ok_or("ses giriş cihazı bulunamadı")?;
        let supported = device.default_input_config().map_err(|e| e.to_string())?;
        let sample_rate = supported.sample_rate();
        let channels = supported.channels();
        let config = supported.config();
        let cap = (sample_rate as f32 * channels as f32 * seconds.max(0.5)) as usize;
        let (producer, consumer) = rtrb::RingBuffer::<f32>::new(cap);
        let shared = Arc::new(InputShared::default());
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&device, config, producer, shared.clone()),
            cpal::SampleFormat::I16 => build::<i16>(&device, config, producer, shared.clone()),
            cpal::SampleFormat::I32 => build::<i32>(&device, config, producer, shared.clone()),
            cpal::SampleFormat::U16 => build::<u16>(&device, config, producer, shared.clone()),
            other => return Err(format!("desteklenmeyen örnek biçimi: {other:?}")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        let device_name = device_name(&device);
        tracing::info!("ses girişi: {device_name}, {sample_rate} Hz, {channels} kanal");
        Ok((AudioInput { _stream: stream, sample_rate, channels, device_name, shared }, consumer))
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

    pub fn shared(&self) -> Arc<InputShared> {
        self.shared.clone()
    }
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut producer: rtrb::Producer<f32>,
    shared: Arc<InputShared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: cpal::FromSample<T>,
{
    let channels = config.channels as usize;
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _| {
                let mut peak = [0.0f32; 2];
                let n = data.len().min(producer.slots());
                if let Ok(mut chunk) = producer.write_chunk_uninit(n) {
                    let (a, b) = chunk.as_mut_slices();
                    for (i, (dst, src)) in a.iter_mut().chain(b.iter_mut()).zip(data).enumerate() {
                        let v: f32 = src.to_sample();
                        let c = (i % channels.max(1)).min(1);
                        peak[c] = peak[c].max(v.abs());
                        dst.write(v);
                    }
                    unsafe { chunk.commit_all() };
                }
                if n < data.len() {
                    shared.dropped.fetch_add((data.len() - n) as u64, Ordering::Relaxed);
                }
                shared.peak[0].store(peak[0].to_bits(), Ordering::Relaxed);
                shared.peak[1].store(peak[1].to_bits(), Ordering::Relaxed);
            },
            |e| tracing::warn!("ses giriş akışı hatası: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}
