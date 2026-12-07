//! Dışa aktarma: RGBA kareler ve f32 stereo sesten video dosyası üretir.

use crate::{MediaError, Result, init};
use ffmpeg::software::scaling;
use ffmpeg_next as ffmpeg;
use regina_core::Rational;
use std::path::{Path, PathBuf};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VideoCodec {
    H264,
    H265,
    Vp9,
    Av1,
    ProRes,
    Gif,
}

impl VideoCodec {
    pub const ALL: [VideoCodec; 6] = [
        VideoCodec::H264,
        VideoCodec::H265,
        VideoCodec::Vp9,
        VideoCodec::Av1,
        VideoCodec::ProRes,
        VideoCodec::Gif,
    ];

    pub fn label(self) -> &'static str {
        match self {
            VideoCodec::H264 => "H.264 (en uyumlu)",
            VideoCodec::H265 => "H.265 / HEVC (küçük dosya)",
            VideoCodec::Vp9 => "VP9 (WebM)",
            VideoCodec::Av1 => "AV1 (en verimli)",
            VideoCodec::ProRes => "Apple ProRes (kurgu)",
            VideoCodec::Gif => "GIF animasyonu",
        }
    }

    /// Önerilen dosya uzantısı.
    pub fn extension(self) -> &'static str {
        match self {
            VideoCodec::H264 | VideoCodec::H265 | VideoCodec::Av1 => "mp4",
            VideoCodec::Vp9 => "webm",
            VideoCodec::ProRes => "mov",
            VideoCodec::Gif => "gif",
        }
    }

    fn candidates(self, hardware: bool) -> Vec<&'static str> {
        let (sw, hw): (&[&str], &[&str]) = match self {
            VideoCodec::H264 => {
                (&["libx264", "libopenh264"], &["h264_nvenc", "h264_qsv", "h264_amf", "h264_mf"])
            }
            VideoCodec::H265 => {
                (&["libx265", "libkvazaar"], &["hevc_nvenc", "hevc_qsv", "hevc_amf", "hevc_mf"])
            }
            VideoCodec::Vp9 => (&["libvpx-vp9"], &["vp9_qsv"]),
            VideoCodec::Av1 => {
                (&["libsvtav1", "libaom-av1", "librav1e"], &["av1_nvenc", "av1_qsv", "av1_amf"])
            }
            VideoCodec::ProRes => (&["prores_ks", "prores"], &[]),
            VideoCodec::Gif => (&["gif"], &[]),
        };
        let mut v: Vec<&str> = Vec::new();
        if hardware {
            v.extend_from_slice(hw);
            v.extend_from_slice(sw);
        } else {
            v.extend_from_slice(sw);
            v.extend_from_slice(hw);
        }
        v
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AudioCodec {
    Aac,
    Mp3,
    Opus,
    Pcm16,
    Flac,
}

impl AudioCodec {
    pub const ALL: [AudioCodec; 5] =
        [AudioCodec::Aac, AudioCodec::Mp3, AudioCodec::Opus, AudioCodec::Pcm16, AudioCodec::Flac];

    pub fn label(self) -> &'static str {
        match self {
            AudioCodec::Aac => "AAC",
            AudioCodec::Mp3 => "MP3",
            AudioCodec::Opus => "Opus",
            AudioCodec::Pcm16 => "WAV (PCM 16-bit)",
            AudioCodec::Flac => "FLAC (kayıpsız)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            AudioCodec::Aac => "m4a",
            AudioCodec::Mp3 => "mp3",
            AudioCodec::Opus => "ogg",
            AudioCodec::Pcm16 => "wav",
            AudioCodec::Flac => "flac",
        }
    }

    fn candidates(self) -> &'static [&'static str] {
        match self {
            AudioCodec::Aac => &["aac", "aac_mf"],
            AudioCodec::Mp3 => &["libmp3lame", "mp3_mf"],
            AudioCodec::Opus => &["libopus", "opus"],
            AudioCodec::Pcm16 => &["pcm_s16le"],
            AudioCodec::Flac => &["flac"],
        }
    }
}

/// Dışa aktarma renk biçimi.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExportColor {
    /// 8-bit Rec.709 SDR.
    #[default]
    Sdr8,
    /// 10-bit Rec.709 SDR.
    Sdr10,
    /// 10-bit Rec.2100 PQ (HDR10).
    HdrPq,
    /// 10-bit Rec.2100 HLG.
    HdrHlg,
}

impl ExportColor {
    pub const ALL: [ExportColor; 4] =
        [ExportColor::Sdr8, ExportColor::Sdr10, ExportColor::HdrPq, ExportColor::HdrHlg];

    pub fn label(self) -> &'static str {
        match self {
            ExportColor::Sdr8 => "SDR 8-bit (Rec.709)",
            ExportColor::Sdr10 => "SDR 10-bit (Rec.709)",
            ExportColor::HdrPq => "HDR10 PQ (Rec.2100, 10-bit)",
            ExportColor::HdrHlg => "HDR HLG (Rec.2100, 10-bit)",
        }
    }

    pub fn ten_bit(self) -> bool {
        self != ExportColor::Sdr8
    }

    pub fn hdr(self) -> bool {
        matches!(self, ExportColor::HdrPq | ExportColor::HdrHlg)
    }
}

/// Kodlama hızı / kalite dengesi.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum EncodeSpeed {
    Fast,
    #[default]
    Balanced,
    Quality,
}

impl EncodeSpeed {
    pub fn label(self) -> &'static str {
        match self {
            EncodeSpeed::Fast => "Hızlı",
            EncodeSpeed::Balanced => "Dengeli",
            EncodeSpeed::Quality => "En iyi kalite",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExportSettings {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: Rational,
    pub video: Option<VideoCodec>,
    pub audio: Option<AudioCodec>,
    /// CRF benzeri kalite değeri (düşük = daha iyi). H.264 için 18–28 arası tipik.
    pub crf: u8,
    /// Sabit hedef bit hızı (bps). Verilirse CRF yerine kullanılır.
    pub video_bitrate: Option<u64>,
    pub audio_bitrate: u64,
    pub sample_rate: u32,
    /// Ses kanalı sayısı: 1 (mono) ya da 2 (stereo). `push_audio` bu kadar kanallı iç içe veri bekler.
    pub audio_channels: u16,
    pub speed: EncodeSpeed,
    /// Önce donanım kodlayıcılarını dene.
    pub hardware: bool,
    /// Anahtar kare aralığı (kare). `None` = 2 saniye.
    pub keyframe_interval: Option<u32>,
    /// Renk biçimi (bit derinliği, SDR / HDR).
    pub color: ExportColor,
    /// Ses yüksekliği hedefi (LUFS); verilirse dışa aktarmadan önce ölçülüp kazanç uygulanır.
    pub loudness_target: Option<f32>,
    /// Akıllı render: uygunsa yeniden kodlamadan paket kopyala.
    pub smart: bool,
}

impl ExportSettings {
    pub fn new(path: impl Into<PathBuf>, width: u32, height: u32, fps: Rational) -> Self {
        ExportSettings {
            path: path.into(),
            width,
            height,
            fps,
            video: Some(VideoCodec::H264),
            audio: Some(AudioCodec::Aac),
            crf: 20,
            video_bitrate: None,
            audio_bitrate: 192_000,
            sample_rate: 48_000,
            audio_channels: 2,
            speed: EncodeSpeed::Balanced,
            hardware: false,
            keyframe_interval: None,
            color: ExportColor::Sdr8,
            loudness_target: None,
            smart: false,
        }
    }
}

struct VideoOut {
    enc: ffmpeg::encoder::Video,
    stream_index: usize,
    enc_tb: ffmpeg::Rational,
    scaler: Option<scaling::Context>,
    scaler16: Option<scaling::Context>,
    src16: Option<ffmpeg::frame::Video>,
    src: ffmpeg::frame::Video,
    dst: ffmpeg::frame::Video,
    pix: ffmpeg::format::Pixel,
    next_pts: i64,
    name: String,
}

struct AudioOut {
    enc: ffmpeg::encoder::Audio,
    stream_index: usize,
    enc_tb: ffmpeg::Rational,
    frame_size: usize,
    pending: Vec<f32>,
    format: ffmpeg::format::Sample,
    next_pts: i64,
    name: String,
    channels: usize,
}

/// Video/ses kodlayıcı ve mux.
pub struct Exporter {
    octx: ffmpeg::format::context::Output,
    video: Option<VideoOut>,
    audio: Option<AudioOut>,
    settings: ExportSettings,
}

impl Exporter {
    pub fn new(settings: ExportSettings) -> Result<Self> {
        init();
        if let Some(dir) = settings.path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir)?;
            }
        }
        let mut octx = ffmpeg::format::output(&settings.path)?;
        let global_header = octx.format().flags().contains(ffmpeg::format::Flags::GLOBAL_HEADER);

        let mut video = None;
        if let Some(vc) = settings.video {
            let (enc, codec, pix, name) = open_video_encoder(vc, &settings, global_header)?;
            let mut ost = octx.add_stream(codec)?;
            ost.set_parameters(&enc);
            let enc_tb = ffmpeg::Rational::new(settings.fps.den, settings.fps.num);
            ost.set_time_base(enc_tb);
            let stream_index = ost.index();
            video = Some(VideoOut {
                enc,
                stream_index,
                enc_tb,
                scaler: None,
                scaler16: None,
                src16: None,
                src: ffmpeg::frame::Video::new(
                    ffmpeg::format::Pixel::RGBA,
                    settings.width,
                    settings.height,
                ),
                dst: ffmpeg::frame::Video::new(pix, settings.width, settings.height),
                pix,
                next_pts: 0,
                name,
            });
        }

        let mut audio = None;
        if let Some(ac) = settings.audio {
            let (enc, codec, format, name) = open_audio_encoder(ac, &settings, global_header)?;
            let mut ost = octx.add_stream(codec)?;
            ost.set_parameters(&enc);
            let enc_tb = ffmpeg::Rational::new(1, settings.sample_rate as i32);
            ost.set_time_base(enc_tb);
            let stream_index = ost.index();
            let fs = enc.frame_size() as usize;
            audio = Some(AudioOut {
                frame_size: if fs == 0 { 1024 } else { fs },
                enc,
                stream_index,
                enc_tb,
                pending: Vec::new(),
                format,
                next_pts: 0,
                name,
                channels: if settings.audio_channels == 1 { 1 } else { 2 },
            });
        }
        if video.is_none() && audio.is_none() {
            return Err(MediaError::Unsupported("ne video ne ses seçildi".into()));
        }

        let mut opts = ffmpeg::Dictionary::new();
        let ext = extension(&settings.path);
        if matches!(ext.as_str(), "mp4" | "mov" | "m4a") {
            opts.set("movflags", "+faststart");
        }
        octx.write_header_with(opts)?;
        Ok(Exporter { octx, video, audio, settings })
    }

    /// Kullanılan kodlayıcı adları (bilgi için).
    pub fn encoder_names(&self) -> (Option<String>, Option<String>) {
        (self.video.as_ref().map(|v| v.name.clone()), self.audio.as_ref().map(|a| a.name.clone()))
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// Bir RGBA kare ekler (boyut ayarlardaki boyutla aynı olmalı).
    pub fn push_video(&mut self, rgba: &[u8]) -> Result<()> {
        let (w, h) = (self.settings.width, self.settings.height);
        let Some(v) = self.video.as_mut() else { return Ok(()) };
        // RGBA kaynağı satır hizalı frame'e kopyala
        {
            let stride = v.src.stride(0);
            let row = (w * 4) as usize;
            let data = v.src.data_mut(0);
            for y in 0..h as usize {
                let s = &rgba[y * row..(y + 1) * row];
                data[y * stride..y * stride + row].copy_from_slice(s);
            }
        }
        if v.pix == ffmpeg::format::Pixel::PAL8 {
            quantize_pal8(&v.src, &mut v.dst, w, h);
        } else {
            if v.scaler.is_none() {
                let mut sc = scaling::Context::get(
                    ffmpeg::format::Pixel::RGBA,
                    w,
                    h,
                    v.pix,
                    w,
                    h,
                    scaling::Flags::BICUBIC
                        | scaling::Flags::ACCURATE_RND
                        | scaling::Flags::FULL_CHR_H_INT,
                )?;
                set_yuv_matrix(&mut sc, self.settings.color);
                v.scaler = Some(sc);
            }
            if let Some(sc) = v.scaler.as_mut() {
                sc.run(&v.src, &mut v.dst)?;
            }
        }
        v.dst.set_pts(Some(v.next_pts));
        v.next_pts += 1;
        v.enc.send_frame(&v.dst)?;
        self.drain_video()
    }

    /// 16-bit RGBA kare ekler (10-bit / HDR dışa aktarma; değerler 0..65535, kodlanmış sinyal).
    pub fn push_video16(&mut self, rgba: &[u16]) -> Result<()> {
        let (w, h) = (self.settings.width, self.settings.height);
        let color = self.settings.color;
        let Some(v) = self.video.as_mut() else { return Ok(()) };
        let src = v.src16.get_or_insert_with(|| {
            ffmpeg::frame::Video::new(ffmpeg::format::Pixel::RGBA64LE, w, h)
        });
        {
            let stride = src.stride(0);
            let row = (w * 4) as usize;
            let data = src.data_mut(0);
            for y in 0..h as usize {
                let s = &rgba[y * row..(y + 1) * row];
                let d = &mut data[y * stride..y * stride + row * 2];
                for (i, px) in s.iter().enumerate() {
                    let b = px.to_le_bytes();
                    d[i * 2] = b[0];
                    d[i * 2 + 1] = b[1];
                }
            }
        }
        if v.scaler16.is_none() {
            let mut sc = scaling::Context::get(
                ffmpeg::format::Pixel::RGBA64LE,
                w,
                h,
                v.pix,
                w,
                h,
                scaling::Flags::BICUBIC
                    | scaling::Flags::ACCURATE_RND
                    | scaling::Flags::FULL_CHR_H_INT,
            )?;
            set_yuv_matrix(&mut sc, color);
            v.scaler16 = Some(sc);
        }
        if let (Some(sc), Some(src)) = (v.scaler16.as_mut(), v.src16.as_ref()) {
            sc.run(src, &mut v.dst)?;
        }
        v.dst.set_pts(Some(v.next_pts));
        v.next_pts += 1;
        v.enc.send_frame(&v.dst)?;
        self.drain_video()
    }

    /// 16-bit kare girişi mi bekleniyor (10-bit / HDR).
    pub fn wants_16bit(&self) -> bool {
        self.settings.color.ten_bit()
    }

    /// f32 iç içe ses örnekleri ekler (`audio_channels` kanallı; varsayılan stereo).
    pub fn push_audio(&mut self, samples: &[f32]) -> Result<()> {
        let Some(a) = self.audio.as_mut() else { return Ok(()) };
        a.pending.extend_from_slice(samples);
        let chunk = a.frame_size * a.channels;
        while a.pending.len() >= chunk {
            let block: Vec<f32> = a.pending.drain(..chunk).collect();
            Self::encode_audio_block(a, &block, self.settings.sample_rate)?;
            Self::drain_audio_inner(a, &mut self.octx)?;
        }
        Ok(())
    }

    fn encode_audio_block(a: &mut AudioOut, block: &[f32], rate: u32) -> Result<()> {
        let n = block.len() / a.channels;
        let layout = if a.channels == 1 {
            ffmpeg::ChannelLayout::MONO
        } else {
            ffmpeg::ChannelLayout::STEREO
        };
        let mut frame = ffmpeg::frame::Audio::new(a.format, n, layout);
        frame.set_rate(rate);
        fill_audio_frame(&mut frame, a.format, block, a.channels);
        frame.set_pts(Some(a.next_pts));
        a.next_pts += n as i64;
        a.enc.send_frame(&frame)?;
        Ok(())
    }

    fn drain_video(&mut self) -> Result<()> {
        let Some(v) = self.video.as_mut() else { return Ok(()) };
        let stream_tb = self.octx.stream(v.stream_index).map(|s| s.time_base()).unwrap_or(v.enc_tb);
        let mut pkt = ffmpeg::Packet::empty();
        while v.enc.receive_packet(&mut pkt).is_ok() {
            pkt.set_stream(v.stream_index);
            // Son karenin kırpılmaması için her paketin süresi 1 kare.
            if pkt.duration() <= 0 {
                pkt.set_duration(1);
            }
            pkt.rescale_ts(v.enc_tb, stream_tb);
            pkt.write_interleaved(&mut self.octx)?;
        }
        Ok(())
    }

    fn drain_audio_inner(
        a: &mut AudioOut,
        octx: &mut ffmpeg::format::context::Output,
    ) -> Result<()> {
        let stream_tb = octx.stream(a.stream_index).map(|s| s.time_base()).unwrap_or(a.enc_tb);
        let mut pkt = ffmpeg::Packet::empty();
        while a.enc.receive_packet(&mut pkt).is_ok() {
            pkt.set_stream(a.stream_index);
            pkt.rescale_ts(a.enc_tb, stream_tb);
            pkt.write_interleaved(octx)?;
        }
        Ok(())
    }

    /// Kodlayıcıları boşaltır ve dosyayı kapatır.
    pub fn finish(mut self) -> Result<()> {
        if let Some(a) = self.audio.as_mut() {
            if !a.pending.is_empty() {
                // Son bloğu sessizlikle tamamla (sabit kare boyutlu kodlayıcılar için)
                let chunk = a.frame_size * a.channels;
                let mut block = std::mem::take(&mut a.pending);
                if a.name != "pcm_s16le" && a.name != "flac" {
                    block.resize(chunk, 0.0);
                }
                Self::encode_audio_block(a, &block, self.settings.sample_rate)?;
            }
            a.enc.send_eof()?;
            Self::drain_audio_inner(a, &mut self.octx)?;
        }
        if let Some(v) = self.video.as_mut() {
            v.enc.send_eof()?;
        }
        self.drain_video()?;
        self.octx.write_trailer()?;
        Ok(())
    }
}

fn extension(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn open_video_encoder(
    vc: VideoCodec,
    s: &ExportSettings,
    global_header: bool,
) -> Result<(ffmpeg::encoder::Video, ffmpeg::Codec, ffmpeg::format::Pixel, String)> {
    let mut last_err: Option<String> = None;
    for name in vc.candidates(s.hardware) {
        let Some(codec) = ffmpeg::encoder::find_by_name(name) else { continue };
        let pix = choose_pixel_format(vc, &codec, s.color.ten_bit());
        if s.color.ten_bit() && !is_high_bit_depth(pix) {
            last_err = Some(format!("{name}: 10-bit desteklenmiyor"));
            continue;
        }
        let ctx = ffmpeg::codec::context::Context::new_with_codec(codec);
        let mut enc = match ctx.encoder().video() {
            Ok(e) => e,
            Err(e) => {
                last_err = Some(e.to_string());
                continue;
            }
        };
        enc.set_width(s.width);
        enc.set_height(s.height);
        enc.set_format(pix);
        if vc != VideoCodec::Gif {
            set_color_tags(&mut enc, s.color);
        }
        enc.set_time_base(ffmpeg::Rational::new(s.fps.den, s.fps.num));
        enc.set_frame_rate(Some(ffmpeg::Rational::new(s.fps.num, s.fps.den)));
        if vc != VideoCodec::Gif {
            enc.set_gop(
                s.keyframe_interval.unwrap_or((s.fps.as_f64() * 2.0).round().max(1.0) as u32),
            );
        }
        if global_header {
            enc.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
        }
        if let Some(br) = s.video_bitrate {
            enc.set_bit_rate(br as usize);
        }
        let mut opts = ffmpeg::Dictionary::new();
        let crf = s.crf.to_string();
        match name {
            "libx264" | "libx265" => {
                if s.video_bitrate.is_none() {
                    opts.set("crf", &crf);
                }
                opts.set(
                    "preset",
                    match s.speed {
                        EncodeSpeed::Fast => "veryfast",
                        EncodeSpeed::Balanced => "medium",
                        EncodeSpeed::Quality => "slow",
                    },
                );
                if name == "libx265" {
                    opts.set("tag", "hvc1");
                    let params = match s.color {
                        // HDR10 statik meta verisi (Rec.2020 primerleri, 1000 nit)
                        ExportColor::HdrPq => {
                            "log-level=error:hdr10=1:repeat-headers=1:\
master-display=G(8500,39850)B(6550,2300)R(35400,14600)WP(15635,16450)L(10000000,1):max-cll=1000,400"
                        }
                        ExportColor::HdrHlg => "log-level=error:repeat-headers=1",
                        _ => "log-level=error",
                    };
                    opts.set("x265-params", params);
                }
            }
            "libsvtav1" => {
                if s.video_bitrate.is_none() {
                    opts.set("crf", &(s.crf as u32 + 10).min(63).to_string());
                }
                opts.set(
                    "preset",
                    match s.speed {
                        EncodeSpeed::Fast => "10",
                        EncodeSpeed::Balanced => "8",
                        EncodeSpeed::Quality => "5",
                    },
                );
            }
            "libaom-av1" => {
                opts.set("crf", &(s.crf as u32 + 10).min(63).to_string());
                opts.set("cpu-used", "6");
                if s.video_bitrate.is_none() {
                    enc.set_bit_rate(0);
                }
            }
            "libvpx-vp9" => {
                if s.video_bitrate.is_none() {
                    opts.set("crf", &(s.crf as u32 + 11).min(63).to_string());
                    opts.set("b", "0");
                }
                opts.set("row-mt", "1");
                opts.set(
                    "deadline",
                    if s.speed == EncodeSpeed::Quality { "good" } else { "realtime" },
                );
                opts.set("cpu-used", if s.speed == EncodeSpeed::Fast { "8" } else { "4" });
            }
            n if n.ends_with("_nvenc") => {
                if s.video_bitrate.is_none() {
                    opts.set("rc", "vbr");
                    opts.set("cq", &(s.crf as u32 + 3).to_string());
                }
                opts.set("preset", "p5");
            }
            n if n.ends_with("_qsv") => {
                if s.video_bitrate.is_none() {
                    opts.set("global_quality", &(s.crf as u32 + 2).to_string());
                }
            }
            n if n.ends_with("_amf") => {
                if s.video_bitrate.is_none() {
                    opts.set("rc", "cqp");
                    opts.set("qp_i", &crf);
                    opts.set("qp_p", &crf);
                }
            }
            n if n.ends_with("_mf") => {
                if s.video_bitrate.is_none() {
                    // Media Foundation CRF desteklemez: çözünürlüğe göre bit hızı
                    let px = (s.width * s.height) as f64 * s.fps.as_f64();
                    enc.set_bit_rate((px * 0.12) as usize);
                }
                opts.set("hw_encoding", "1");
            }
            "prores_ks" => {
                opts.set("profile", "3");
            }
            _ => {}
        }
        match enc.open_with(opts) {
            Ok(opened) => {
                tracing::info!("video kodlayıcı: {name} ({pix:?})");
                return Ok((opened, codec, pix, name.to_string()));
            }
            Err(e) => {
                tracing::debug!("{name} açılamadı: {e}");
                last_err = Some(format!("{name}: {e}"));
            }
        }
    }
    Err(MediaError::EncoderNotFound(last_err.unwrap_or_else(|| format!("{vc:?}"))))
}

fn is_high_bit_depth(p: ffmpeg::format::Pixel) -> bool {
    use ffmpeg::format::Pixel;
    matches!(
        p,
        Pixel::YUV420P10LE
            | Pixel::YUV420P10
            | Pixel::P010LE
            | Pixel::YUV422P10LE
            | Pixel::YUV422P10
    )
}

/// Kodlayıcı bağlamına renk etiketlerini yazar (primerler, transfer, matris, aralık).
fn set_color_tags(enc: &mut ffmpeg::encoder::video::Video, color: ExportColor) {
    use ffmpeg::ffi::{
        AVColorPrimaries, AVColorRange, AVColorSpace, AVColorTransferCharacteristic,
    };
    let (pri, trc, spc) = match color {
        ExportColor::HdrPq => (
            AVColorPrimaries::AVCOL_PRI_BT2020,
            AVColorTransferCharacteristic::AVCOL_TRC_SMPTE2084,
            AVColorSpace::AVCOL_SPC_BT2020_NCL,
        ),
        ExportColor::HdrHlg => (
            AVColorPrimaries::AVCOL_PRI_BT2020,
            AVColorTransferCharacteristic::AVCOL_TRC_ARIB_STD_B67,
            AVColorSpace::AVCOL_SPC_BT2020_NCL,
        ),
        _ => (
            AVColorPrimaries::AVCOL_PRI_BT709,
            AVColorTransferCharacteristic::AVCOL_TRC_BT709,
            AVColorSpace::AVCOL_SPC_BT709,
        ),
    };
    // SAFETY: kodlayıcı bağlamı geçerli ve henüz açılmadı; alanlar düz C enum'larıdır.
    unsafe {
        let ctx = enc.as_mut_ptr();
        (*ctx).color_primaries = pri;
        (*ctx).color_trc = trc;
        (*ctx).colorspace = spc;
        (*ctx).color_range = AVColorRange::AVCOL_RANGE_MPEG;
    }
}

/// RGB → YUV dönüşümünde doğru matrisi (BT.709 / BT.2020) ve sınırlı aralığı kullan.
fn set_yuv_matrix(sc: &mut scaling::Context, color: ExportColor) {
    let cs = if color.hdr() { ffmpeg::ffi::SWS_CS_BT2020 } else { ffmpeg::ffi::SWS_CS_ITU709 };
    // SAFETY: bağlam geçerli; katsayı tabloları FFmpeg'in statik dizileridir.
    unsafe {
        let table = ffmpeg::ffi::sws_getCoefficients(cs);
        ffmpeg::ffi::sws_setColorspaceDetails(
            sc.as_mut_ptr(),
            ffmpeg::ffi::sws_getCoefficients(ffmpeg::ffi::SWS_CS_DEFAULT),
            1,
            table,
            0,
            0,
            1 << 16,
            1 << 16,
        );
    }
}

fn choose_pixel_format(
    vc: VideoCodec,
    codec: &ffmpeg::Codec,
    ten_bit: bool,
) -> ffmpeg::format::Pixel {
    use ffmpeg::format::Pixel;
    let supported: Vec<Pixel> =
        codec.video().ok().and_then(|v| v.formats().map(|f| f.collect())).unwrap_or_default();
    let prefs: &[Pixel] = match vc {
        VideoCodec::ProRes => &[Pixel::YUV422P10LE, Pixel::YUV422P10],
        VideoCodec::Gif => &[Pixel::PAL8, Pixel::RGB8, Pixel::BGR8],
        _ if ten_bit => &[Pixel::YUV420P10LE, Pixel::P010LE],
        _ => &[Pixel::YUV420P, Pixel::NV12],
    };
    for p in prefs {
        if supported.is_empty() || supported.contains(p) {
            return *p;
        }
    }
    supported.first().copied().unwrap_or(Pixel::YUV420P)
}

fn open_audio_encoder(
    ac: AudioCodec,
    s: &ExportSettings,
    global_header: bool,
) -> Result<(ffmpeg::encoder::Audio, ffmpeg::Codec, ffmpeg::format::Sample, String)> {
    use ffmpeg::format::Sample;
    use ffmpeg::format::sample::Type;
    let mut last_err = None;
    for name in ac.candidates() {
        let Some(codec) = ffmpeg::encoder::find_by_name(name) else { continue };
        let supported: Vec<Sample> =
            codec.audio().ok().and_then(|a| a.formats().map(|f| f.collect())).unwrap_or_default();
        let prefs = [
            Sample::F32(Type::Planar),
            Sample::F32(Type::Packed),
            Sample::I16(Type::Packed),
            Sample::I16(Type::Planar),
            Sample::I32(Type::Packed),
            Sample::I32(Type::Planar),
        ];
        let format = prefs
            .iter()
            .copied()
            .find(|p| supported.is_empty() || supported.contains(p))
            .unwrap_or(Sample::F32(Type::Planar));
        let ctx = ffmpeg::codec::context::Context::new_with_codec(codec);
        let mut enc = match ctx.encoder().audio() {
            Ok(e) => e,
            Err(e) => {
                last_err = Some(e.to_string());
                continue;
            }
        };
        let rate = if ac == AudioCodec::Opus { 48_000 } else { s.sample_rate };
        enc.set_rate(rate as i32);
        enc.set_channel_layout(if s.audio_channels == 1 {
            ffmpeg::ChannelLayout::MONO
        } else {
            ffmpeg::ChannelLayout::STEREO
        });
        enc.set_format(format);
        enc.set_time_base(ffmpeg::Rational::new(1, rate as i32));
        if !matches!(ac, AudioCodec::Pcm16 | AudioCodec::Flac) {
            enc.set_bit_rate(s.audio_bitrate as usize);
        }
        if global_header {
            enc.set_flags(ffmpeg::codec::Flags::GLOBAL_HEADER);
        }
        match enc.open_with(ffmpeg::Dictionary::new()) {
            Ok(opened) => {
                tracing::info!("ses kodlayıcı: {name} ({format:?})");
                return Ok((opened, codec, format, name.to_string()));
            }
            Err(e) => last_err = Some(format!("{name}: {e}")),
        }
    }
    Err(MediaError::EncoderNotFound(last_err.unwrap_or_else(|| format!("{ac:?}"))))
}

/// f32 iç içe (`chans` kanallı) örnekleri kodlayıcının istediği biçime yazar.
fn fill_audio_frame(
    frame: &mut ffmpeg::frame::Audio,
    format: ffmpeg::format::Sample,
    block: &[f32],
    chans: usize,
) {
    use ffmpeg::format::Sample;
    use ffmpeg::format::sample::Type;
    let n = block.len() / chans;
    let to_i16 = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
    let to_i32 = |v: f32| (v.clamp(-1.0, 1.0) as f64 * 2_147_483_647.0) as i32;
    match format {
        Sample::F32(Type::Packed) => {
            let d = frame.data_mut(0);
            for (i, v) in block.iter().enumerate() {
                d[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        Sample::F32(Type::Planar) => {
            for ch in 0..chans {
                let d = frame.data_mut(ch);
                for i in 0..n {
                    d[i * 4..i * 4 + 4].copy_from_slice(&block[i * chans + ch].to_le_bytes());
                }
            }
        }
        Sample::I16(Type::Packed) => {
            let d = frame.data_mut(0);
            for (i, v) in block.iter().enumerate() {
                d[i * 2..i * 2 + 2].copy_from_slice(&to_i16(*v).to_le_bytes());
            }
        }
        Sample::I16(Type::Planar) => {
            for ch in 0..chans {
                let d = frame.data_mut(ch);
                for i in 0..n {
                    d[i * 2..i * 2 + 2]
                        .copy_from_slice(&to_i16(block[i * chans + ch]).to_le_bytes());
                }
            }
        }
        Sample::I32(Type::Packed) => {
            let d = frame.data_mut(0);
            for (i, v) in block.iter().enumerate() {
                d[i * 4..i * 4 + 4].copy_from_slice(&to_i32(*v).to_le_bytes());
            }
        }
        Sample::I32(Type::Planar) => {
            for ch in 0..chans {
                let d = frame.data_mut(ch);
                for i in 0..n {
                    d[i * 4..i * 4 + 4]
                        .copy_from_slice(&to_i32(block[i * chans + ch]).to_le_bytes());
                }
            }
        }
        _ => {}
    }
}

/// GIF için RGBA → 256 renkli sabit palet (6×7×6) + sıralı titreşim (ordered dithering).
fn quantize_pal8(src: &ffmpeg::frame::Video, dst: &mut ffmpeg::frame::Video, w: u32, h: u32) {
    const BAYER: [[f32; 4]; 4] = [
        [0.0, 8.0, 2.0, 10.0],
        [12.0, 4.0, 14.0, 6.0],
        [3.0, 11.0, 1.0, 9.0],
        [15.0, 7.0, 13.0, 5.0],
    ];
    let (rl, gl, bl) = (6u32, 7u32, 6u32);
    let sstride = src.stride(0);
    let dstride = dst.stride(0);
    let sdata = src.data(0).to_vec();
    {
        let ddata = dst.data_mut(0);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let s = y * sstride + x * 4;
                let t = (BAYER[y % 4][x % 4] / 16.0) - 0.5;
                let q = |v: u8, levels: u32| -> u32 {
                    let f = v as f32 / 255.0 * (levels - 1) as f32 + t;
                    (f.round().clamp(0.0, (levels - 1) as f32)) as u32
                };
                let r = q(sdata[s], rl);
                let g = q(sdata[s + 1], gl);
                let b = q(sdata[s + 2], bl);
                ddata[y * dstride + x] = (r * gl * bl + g * bl + b) as u8;
            }
        }
    }
    // ffmpeg-next PAL8 palet düzlemine erişim vermiyor; ham işaretçiyle yaz.
    let pal: &mut [u8] = unsafe {
        let ptr = (*dst.as_mut_ptr()).data[1];
        if ptr.is_null() {
            return;
        }
        std::slice::from_raw_parts_mut(ptr, 1024)
    };
    for i in 0..256u32 {
        let (r, g, b) = if i < rl * gl * bl {
            let r = i / (gl * bl);
            let g = (i / bl) % gl;
            let b = i % bl;
            (r * 255 / (rl - 1), g * 255 / (gl - 1), b * 255 / (bl - 1))
        } else {
            (0, 0, 0)
        };
        let argb: u32 = 0xff00_0000 | (r << 16) | (g << 8) | b;
        let k = i as usize * 4;
        if k + 4 <= pal.len() {
            pal[k..k + 4].copy_from_slice(&argb.to_le_bytes());
        }
    }
}
