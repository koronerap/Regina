//! Ses: kaynak dosyayı proje formatına (f32, stereo, sabit örnek hızı) dönüştürüp
//! disk önbelleğine yazar ve bellek eşlemeli (mmap) olarak rastgele erişim sağlar.
//!
//! Bu "uyumlanmış ses" (conformed audio) yaklaşımı, ses için seek, scrub, ters oynatma,
//! hız değişimi ve dalga formunu basit ve kare-doğru hale getirir.

use crate::{MediaError, Result, init};
use ffmpeg_next as ffmpeg;
use memmap2::Mmap;
use regina_core::Time;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

/// Önbellek dosyalarında kanal sayısı (her zaman stereo).
pub const CHANNELS: usize = 2;

/// Önbellek dosyası başlığı: sihirli sayı + örnek hızı.
const MAGIC: &[u8; 8] = b"RGNPCM01";
const HEADER_LEN: usize = 16;

/// Kaynak dosyanın ses akışını çözüp `out` dosyasına f32 stereo olarak yazar.
///
/// `progress(oran)` false dönerse işlem iptal edilir. Yazılan kare (stereo örnek çifti)
/// sayısını döndürür.
pub fn conform_audio(
    path: &Path,
    out: &Path,
    sample_rate: u32,
    mut progress: impl FnMut(f32) -> bool,
) -> Result<u64> {
    init();
    let mut input = ffmpeg::format::input(path)?;
    let stream = input.streams().best(ffmpeg::media::Type::Audio).ok_or(MediaError::NoStream)?;
    let stream_index = stream.index();
    let tb = stream.time_base();
    let ctx = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
    let mut decoder = ctx.decoder().audio()?;
    let container_start = unsafe { (*input.as_ptr()).start_time };
    let container_start = if container_start == ffmpeg::ffi::AV_NOPTS_VALUE {
        Time::ZERO
    } else {
        Time::from_timebase(container_start, 1, ffmpeg::ffi::AV_TIME_BASE)
    };
    let total = if input.duration() > 0 {
        Time::from_timebase(input.duration(), 1, ffmpeg::ffi::AV_TIME_BASE)
    } else {
        Time::ZERO
    };

    let tmp = out.with_extension("tmp");
    let file = File::create(&tmp)?;
    let mut w = BufWriter::with_capacity(1 << 20, file);
    w.write_all(MAGIC)?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&[0u8; 4])?;

    let mut resampler: Option<ffmpeg::software::resampling::Context> = None;
    let mut written: u64 = 0;
    let mut first = true;
    let mut frame = ffmpeg::frame::Audio::empty();
    let mut out_frame = ffmpeg::frame::Audio::empty();
    let mut packet = ffmpeg::Packet::empty();
    let mut last_report = 0u64;
    let mut eof_sent = false;

    fn write_samples(
        w: &mut BufWriter<File>,
        f: &ffmpeg::frame::Audio,
        written: &mut u64,
    ) -> Result<()> {
        let n = f.samples();
        if n == 0 {
            return Ok(());
        }
        // Paketlenmiş f32 stereo: plane 0 içinde n*2 örnek.
        let data = f.data(0);
        let bytes = n * CHANNELS * 4;
        w.write_all(&data[..bytes.min(data.len())])?;
        *written += n as u64;
        Ok(())
    }

    'outer: loop {
        // Çözülmüş kareleri boşalt
        loop {
            match decoder.receive_frame(&mut frame) {
                Ok(()) => {
                    if first {
                        first = false;
                        // Ses kabın başından geç başlıyorsa başa sessizlik ekle (A/V senkronu).
                        if let Some(ts) = frame.timestamp().or(frame.pts()) {
                            let t = Time::from_timebase(ts, tb.numerator(), tb.denominator())
                                - container_start;
                            if t.is_positive() && t < Time::from_secs(30) {
                                let pad = t.to_samples(sample_rate) as usize;
                                let zeros = vec![0u8; pad * CHANNELS * 4];
                                w.write_all(&zeros)?;
                                written += pad as u64;
                            }
                        }
                    }
                    let layout = if frame.channel_layout().is_empty() {
                        ffmpeg::ChannelLayout::default(frame.channels() as i32)
                    } else {
                        frame.channel_layout()
                    };
                    frame.set_channel_layout(layout);
                    if resampler.is_none() {
                        resampler = Some(ffmpeg::software::resampling::Context::get(
                            frame.format(),
                            layout,
                            frame.rate(),
                            ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Packed),
                            ffmpeg::ChannelLayout::STEREO,
                            sample_rate,
                        )?);
                    }
                    if let Some(rs) = resampler.as_mut() {
                        rs.run(&frame, &mut out_frame)?;
                        write_samples(&mut w, &out_frame, &mut written)?;
                    }
                }
                Err(ffmpeg::Error::Eof) => break 'outer,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    if eof_sent {
                        break 'outer;
                    }
                    break;
                }
                Err(e) => {
                    tracing::debug!("ses çözme hatası atlandı: {e}");
                    if eof_sent {
                        break 'outer;
                    }
                    break;
                }
            }
        }
        match packet.read(&mut input) {
            Ok(()) => {
                if packet.stream() == stream_index {
                    let _ = decoder.send_packet(&packet);
                    if total.is_positive() && written - last_report > sample_rate as u64 {
                        last_report = written;
                        let done = Time::from_samples(written as i64, sample_rate);
                        let ratio = (done.as_seconds() / total.as_seconds()).clamp(0.0, 1.0) as f32;
                        if !progress(ratio) {
                            drop(w);
                            let _ = std::fs::remove_file(&tmp);
                            return Err(MediaError::Cancelled);
                        }
                    }
                }
            }
            Err(_) => {
                let _ = decoder.send_eof();
                eof_sent = true;
            }
        }
    }

    // Yeniden örnekleyicide kalanları boşalt
    if let Some(rs) = resampler.as_mut() {
        while let Ok(Some(_)) = rs.flush(&mut out_frame) {
            if out_frame.samples() == 0 {
                break;
            }
            write_samples(&mut w, &out_frame, &mut written)?;
        }
    }
    w.flush()?;
    drop(w);
    if out.exists() {
        let _ = std::fs::remove_file(out);
    }
    std::fs::rename(&tmp, out)?;
    progress(1.0);
    Ok(written)
}

/// Özgün örnekleme hızında ve kanal sayısında çözülmüş ses (ses düzenleyicisi için).
#[derive(Clone, Debug, Default)]
pub struct DecodedAudio {
    pub sample_rate: u32,
    pub channels: usize,
    /// İç içe f32 örnekler.
    pub samples: Vec<f32>,
}

impl DecodedAudio {
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }
}

/// Dosyanın en iyi ses akışını özgün hızında çözer; kanal sayısı `max_channels` ile sınırlanır
/// (fazlası FFmpeg ile o düzene indirilir). `progress(oran)` false dönerse iptal edilir.
pub fn decode_audio(
    path: &Path,
    max_channels: usize,
    mut progress: impl FnMut(f32) -> bool,
) -> Result<DecodedAudio> {
    init();
    let mut input = ffmpeg::format::input(path)?;
    let stream = input.streams().best(ffmpeg::media::Type::Audio).ok_or(MediaError::NoStream)?;
    let stream_index = stream.index();
    let ctx = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
    let mut decoder = ctx.decoder().audio()?;
    let total_secs = if input.duration() > 0 {
        input.duration() as f64 / ffmpeg::ffi::AV_TIME_BASE as f64
    } else {
        0.0
    };
    let mut out = DecodedAudio::default();
    let mut resampler: Option<ffmpeg::software::resampling::Context> = None;
    let mut frame = ffmpeg::frame::Audio::empty();
    let mut out_frame = ffmpeg::frame::Audio::empty();
    let mut packet = ffmpeg::Packet::empty();
    let mut eof_sent = false;
    let mut last_report = 0usize;

    fn take(out: &mut DecodedAudio, f: &ffmpeg::frame::Audio) {
        let n = f.samples() * out.channels;
        if n == 0 {
            return;
        }
        let data = f.data(0);
        let bytes = (n * 4).min(data.len());
        out.samples.extend(
            data[..bytes].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])),
        );
    }

    'outer: loop {
        loop {
            match decoder.receive_frame(&mut frame) {
                Ok(()) => {
                    let layout = if frame.channel_layout().is_empty() {
                        ffmpeg::ChannelLayout::default(frame.channels() as i32)
                    } else {
                        frame.channel_layout()
                    };
                    frame.set_channel_layout(layout);
                    if resampler.is_none() {
                        let ch = (frame.channels() as usize).clamp(1, max_channels.max(1));
                        let out_layout = if ch == frame.channels() as usize {
                            layout
                        } else {
                            ffmpeg::ChannelLayout::default(ch as i32)
                        };
                        out.channels = ch;
                        out.sample_rate = frame.rate();
                        resampler = Some(ffmpeg::software::resampling::Context::get(
                            frame.format(),
                            layout,
                            frame.rate(),
                            ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Packed),
                            out_layout,
                            frame.rate(),
                        )?);
                    }
                    if let Some(rs) = resampler.as_mut() {
                        rs.run(&frame, &mut out_frame)?;
                        take(&mut out, &out_frame);
                    }
                }
                Err(ffmpeg::Error::Eof) => break 'outer,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    if eof_sent {
                        break 'outer;
                    }
                    break;
                }
                Err(e) => {
                    tracing::debug!("ses çözme hatası atlandı: {e}");
                    if eof_sent {
                        break 'outer;
                    }
                    break;
                }
            }
        }
        match packet.read(&mut input) {
            Ok(()) => {
                if packet.stream() == stream_index {
                    let _ = decoder.send_packet(&packet);
                    let rate = out.sample_rate.max(1) as usize;
                    let frames = out.frames();
                    if total_secs > 0.0 && frames - last_report > rate {
                        last_report = frames;
                        let ratio = (frames as f64 / rate as f64 / total_secs).clamp(0.0, 1.0);
                        if !progress(ratio as f32) {
                            return Err(MediaError::Cancelled);
                        }
                    }
                }
            }
            Err(_) => {
                let _ = decoder.send_eof();
                eof_sent = true;
            }
        }
    }
    if let Some(rs) = resampler.as_mut() {
        while let Ok(Some(_)) = rs.flush(&mut out_frame) {
            if out_frame.samples() == 0 {
                break;
            }
            take(&mut out, &out_frame);
        }
    }
    if out.channels == 0 {
        return Err(MediaError::NoStream);
    }
    progress(1.0);
    Ok(out)
}

/// Bellek eşlemeli uyumlanmış ses dosyası.
pub struct PcmFile {
    path: PathBuf,
    mmap: Mmap,
    sample_rate: u32,
}

impl std::fmt::Debug for PcmFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcmFile").field("path", &self.path).field("frames", &self.frames()).finish()
    }
}

impl PcmFile {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let mmap = unsafe { Mmap::map(&file)? };
        if mmap.len() < HEADER_LEN || &mmap[..8] != MAGIC {
            return Err(MediaError::Unsupported("geçersiz ses önbelleği".into()));
        }
        let sample_rate = u32::from_le_bytes([mmap[8], mmap[9], mmap[10], mmap[11]]);
        Ok(PcmFile { path: path.to_path_buf(), mmap, sample_rate })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Tüm örnekler (stereo, iç içe).
    pub fn samples(&self) -> &[f32] {
        let bytes = &self.mmap[HEADER_LEN..];
        let n = bytes.len() / 4;
        // mmap sayfa hizalı, başlık 16 bayt: f32 hizalaması güvenli.
        unsafe { std::slice::from_raw_parts(bytes.as_ptr() as *const f32, n) }
    }

    /// Stereo kare sayısı.
    pub fn frames(&self) -> usize {
        self.samples().len() / CHANNELS
    }

    pub fn duration(&self) -> Time {
        Time::from_samples(self.frames() as i64, self.sample_rate)
    }

    /// `start` karesinden itibaren `out` tamponunu doldurur (stereo, iç içe). Dosya
    /// dışında kalan kısımlar sıfırla doldurulur.
    pub fn read(&self, start: i64, out: &mut [f32]) {
        let s = self.samples();
        let frames = out.len() / CHANNELS;
        let total = (s.len() / CHANNELS) as i64;
        for i in 0..frames {
            let f = start + i as i64;
            let (l, r) = if f >= 0 && f < total {
                let k = f as usize * CHANNELS;
                (s[k], s[k + 1])
            } else {
                (0.0, 0.0)
            };
            out[i * 2] = l;
            out[i * 2 + 1] = r;
        }
    }

    /// Belirli bir karedeki örnek (doğrusal enterpolasyon, kesirli konum).
    #[inline]
    pub fn sample_at(&self, pos: f64) -> (f32, f32) {
        let s = self.samples();
        let total = s.len() / CHANNELS;
        if pos < 0.0 || total == 0 {
            return (0.0, 0.0);
        }
        let i = pos.floor() as usize;
        if i >= total {
            return (0.0, 0.0);
        }
        let frac = (pos - i as f64) as f32;
        let a = (s[i * 2], s[i * 2 + 1]);
        if i + 1 >= total || frac == 0.0 {
            return a;
        }
        let b = (s[(i + 1) * 2], s[(i + 1) * 2 + 1]);
        (a.0 + (b.0 - a.0) * frac, a.1 + (b.1 - a.1) * frac)
    }

    /// Dalga formu için tepe değerleri: her `frames_per_peak` kare için (min, max) mono.
    pub fn peaks(&self, frames_per_peak: usize) -> Vec<[f32; 2]> {
        let s = self.samples();
        let fpp = frames_per_peak.max(1);
        let mut out = Vec::with_capacity(s.len() / CHANNELS / fpp + 1);
        for chunk in s.chunks(fpp * CHANNELS) {
            let mut lo = 0.0f32;
            let mut hi = 0.0f32;
            for pair in chunk.chunks_exact(CHANNELS) {
                let m = (pair[0] + pair[1]) * 0.5;
                lo = lo.min(m);
                hi = hi.max(m);
            }
            out.push([lo, hi]);
        }
        out
    }

    /// Tepe genliği ve RMS (normalleştirme için).
    pub fn levels(&self, start: i64, frames: i64) -> (f32, f32) {
        let s = self.samples();
        let total = (s.len() / CHANNELS) as i64;
        let a = start.clamp(0, total) as usize;
        let b = (start + frames).clamp(0, total) as usize;
        let mut peak = 0.0f32;
        let mut sum = 0.0f64;
        for v in &s[a * CHANNELS..b * CHANNELS] {
            peak = peak.max(v.abs());
            sum += (*v as f64) * (*v as f64);
        }
        let n = ((b - a) * CHANNELS).max(1);
        (peak, (sum / n as f64).sqrt() as f32)
    }
}

/// Doğrudan bir uyumlanmış ses dosyası yazar (testler ve kayıt için).
pub fn write_pcm_file(path: &Path, sample_rate: u32, samples: &[f32]) -> Result<()> {
    let mut w = BufWriter::new(File::create(path)?);
    w.write_all(MAGIC)?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&[0u8; 4])?;
    for s in samples {
        w.write_all(&s.to_le_bytes())?;
    }
    w.flush()?;
    Ok(())
}

/// Basit bir WAV (PCM s16) dosyası yazar — test ve kayıt için.
pub fn write_wav(path: &Path, samples: &[f32], sample_rate: u32, channels: u16) -> Result<()> {
    let mut w = BufWriter::new(File::create(path)?);
    let data_len = (samples.len() * 2) as u32;
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data_len).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&(sample_rate * channels as u32 * 2).to_le_bytes())?;
    w.write_all(&(channels * 2).to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_len.to_le_bytes())?;
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        w.write_all(&v.to_le_bytes())?;
    }
    w.flush()?;
    Ok(())
}

/// Akış halinde WAV (PCM 16-bit) yazıcı: boyut alanları kapatılırken düzeltilir.
pub struct WavStreamWriter {
    w: BufWriter<File>,
    channels: u16,
    data_bytes: u32,
}

impl WavStreamWriter {
    pub fn create(path: &Path, sample_rate: u32, channels: u16) -> Result<Self> {
        let mut w = BufWriter::new(File::create(path)?);
        w.write_all(b"RIFF")?;
        w.write_all(&0u32.to_le_bytes())?;
        w.write_all(b"WAVEfmt ")?;
        w.write_all(&16u32.to_le_bytes())?;
        w.write_all(&1u16.to_le_bytes())?;
        w.write_all(&channels.to_le_bytes())?;
        w.write_all(&sample_rate.to_le_bytes())?;
        w.write_all(&(sample_rate * channels as u32 * 2).to_le_bytes())?;
        w.write_all(&(channels * 2).to_le_bytes())?;
        w.write_all(&16u16.to_le_bytes())?;
        w.write_all(b"data")?;
        w.write_all(&0u32.to_le_bytes())?;
        Ok(WavStreamWriter { w, channels, data_bytes: 0 })
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// İç içe f32 örnekler yazar.
    pub fn write(&mut self, samples: &[f32]) -> Result<()> {
        for s in samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            self.w.write_all(&v.to_le_bytes())?;
        }
        self.data_bytes = self.data_bytes.saturating_add((samples.len() * 2) as u32);
        Ok(())
    }

    /// Kare (tüm kanallar) sayısı.
    pub fn frames_written(&self) -> u64 {
        self.data_bytes as u64 / (self.channels as u64 * 2)
    }

    pub fn finish(mut self) -> Result<()> {
        use std::io::{Seek, SeekFrom};
        self.w.flush()?;
        let mut f = self.w.into_inner().map_err(|e| MediaError::Io(e.into_error()))?;
        f.seek(SeekFrom::Start(4))?;
        f.write_all(&(36 + self.data_bytes).to_le_bytes())?;
        f.seek(SeekFrom::Start(40))?;
        f.write_all(&self.data_bytes.to_le_bytes())?;
        f.flush()?;
        Ok(())
    }
}
