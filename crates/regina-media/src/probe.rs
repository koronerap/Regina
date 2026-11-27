//! Medya dosyası bilgisi.

use crate::{MediaError, Result, init, is_image_path};
use ffmpeg_next as ffmpeg;
use regina_core::{AudioInfo, MediaKind, Rational, Time, VideoInfo};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct ProbeResult {
    pub kind: MediaKind,
    pub duration: Option<Time>,
    pub video: Option<VideoInfo>,
    pub audio: Option<AudioInfo>,
    pub file_size: u64,
    pub container: String,
    /// Videonun renk etiketleri (`color_primaries`, `color_trc`), FFmpeg adlarıyla.
    pub color_tags: Option<(String, String)>,
}

impl ProbeResult {
    /// Etiketlerden tahmin edilen renk uzayı (Rec.709 ise `None`).
    pub fn color_space(&self) -> Option<regina_core::ColorSpace> {
        let (p, t) = self.color_tags.as_ref()?;
        regina_core::ColorSpace::from_tags(p, t)
    }
}

/// Bir dosyanın türünü ve akış bilgilerini okur.
pub fn probe(path: &Path) -> Result<ProbeResult> {
    let file_size = std::fs::metadata(path)?.len();
    if is_image_path(path) {
        let (w, h) = image::image_dimensions(path)?;
        let has_alpha = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "webp" | "gif"));
        return Ok(ProbeResult {
            kind: MediaKind::Image,
            duration: None,
            video: Some(VideoInfo {
                width: w,
                height: h,
                fps: Rational::FPS_30,
                codec: "image".into(),
                pixel_format: "rgba".into(),
                rotation: 0,
                has_alpha,
                variable_fps: false,
            }),
            audio: None,
            file_size,
            container: "image".into(),
            color_tags: None,
        });
    }

    init();
    let input = ffmpeg::format::input(path)?;
    let container = input.format().name().to_string();

    let mut video = None;
    let mut color_tags = None;
    if let Some(stream) = best_video_stream(&input) {
        let params = stream.parameters();
        // SAFETY: parametre işaretçisi akış yaşadıkça geçerlidir; yalnızca okunur.
        unsafe {
            let par = params.as_ptr();
            let name = |p: *const std::os::raw::c_char| {
                if p.is_null() {
                    String::new()
                } else {
                    std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            color_tags = Some((
                name(ffmpeg::ffi::av_color_primaries_name((*par).color_primaries)),
                name(ffmpeg::ffi::av_color_transfer_name((*par).color_trc)),
            ));
        }
        let ctx = ffmpeg::codec::context::Context::from_parameters(params)?;
        let dec = ctx.decoder().video()?;
        let fps = stream_fps(&stream);
        let r = stream.rate();
        let avg = stream.avg_frame_rate();
        let variable_fps = r.numerator() > 0
            && avg.numerator() > 0
            && (f64::from(r) - f64::from(avg)).abs() > 0.01 * f64::from(r);
        let pix = dec.format();
        video = Some(VideoInfo {
            width: dec.width(),
            height: dec.height(),
            fps,
            codec: dec.codec().map(|c| c.name().to_string()).unwrap_or_else(|| "?".into()),
            pixel_format: format!("{pix:?}").to_lowercase(),
            rotation: stream_rotation(&stream),
            has_alpha: pixel_has_alpha(pix),
            variable_fps,
        });
    }

    let mut audio = None;
    if let Some(stream) = input.streams().best(ffmpeg::media::Type::Audio) {
        let ctx = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
        let dec = ctx.decoder().audio()?;
        audio = Some(AudioInfo {
            sample_rate: dec.rate(),
            channels: dec.channels(),
            codec: dec.codec().map(|c| c.name().to_string()).unwrap_or_else(|| "?".into()),
        });
    }

    if video.is_none() && audio.is_none() {
        return Err(MediaError::NoStream);
    }

    let mut duration = None;
    if input.duration() > 0 {
        duration = Some(Time::from_timebase(input.duration(), 1, ffmpeg::ffi::AV_TIME_BASE));
    }
    if duration.is_none() {
        for s in input.streams() {
            if s.duration() > 0 {
                let tb = s.time_base();
                let d = Time::from_timebase(s.duration(), tb.numerator(), tb.denominator());
                duration = Some(duration.map_or(d, |x: Time| x.max(d)));
            }
        }
    }
    let kind = if video.is_some() { MediaKind::Video } else { MediaKind::Audio };
    // Süresi bilinmeyen tek kareli video (ör. kapak resmi) → görsel gibi davran.
    let duration = match (kind, duration) {
        (MediaKind::Video, None) => Some(Time::from_secs(5)),
        (_, d) => d,
    };
    Ok(ProbeResult { kind, duration, video, audio, file_size, container, color_tags })
}

/// Kapak resmi (attached picture) olmayan en iyi video akışı.
pub(crate) fn best_video_stream(
    input: &ffmpeg::format::context::Input,
) -> Option<ffmpeg::Stream<'_>> {
    let best = input.streams().best(ffmpeg::media::Type::Video)?;
    if best.disposition().contains(ffmpeg::format::stream::Disposition::ATTACHED_PIC) {
        return input.streams().find(|s| {
            s.parameters().medium() == ffmpeg::media::Type::Video
                && !s.disposition().contains(ffmpeg::format::stream::Disposition::ATTACHED_PIC)
        });
    }
    Some(best)
}

pub(crate) fn stream_fps(stream: &ffmpeg::Stream) -> Rational {
    let avg = stream.avg_frame_rate();
    let r = if avg.numerator() > 0 && avg.denominator() > 0 { avg } else { stream.rate() };
    if r.numerator() <= 0 || r.denominator() <= 0 {
        return Rational::FPS_30;
    }
    // Yaygın NTSC hızlarına yuvarla (ör. 2997/100 → 30000/1001)
    let v = f64::from(r);
    for common in Rational::COMMON_FPS {
        if (common.as_f64() - v).abs() < 0.005 {
            return common;
        }
    }
    Rational::new(r.numerator(), r.denominator())
}

/// Ekran döndürme metadatası (saat yönünde derece; 0/90/180/270).
pub(crate) fn stream_rotation(stream: &ffmpeg::Stream) -> i32 {
    // ffmpeg-next'in yan veri dönüştürücüsü bilinmeyen türlerde panikliyor; doğrudan FFI kullan.
    unsafe {
        let par = (*stream.as_ptr()).codecpar;
        if par.is_null() {
            return 0;
        }
        let sd = ffmpeg::ffi::av_packet_side_data_get(
            (*par).coded_side_data,
            (*par).nb_coded_side_data,
            ffmpeg::ffi::AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX,
        );
        if sd.is_null() || (*sd).size < 36 {
            return 0;
        }
        let angle = ffmpeg::ffi::av_display_rotation_get((*sd).data as *const i32);
        if angle.is_nan() {
            return 0;
        }
        // av_display_rotation_get saat yönünün tersine açı döndürür.
        let cw = (-angle).round() as i32;
        (((cw + 45).rem_euclid(360)) / 90) * 90
    }
}

pub(crate) fn pixel_has_alpha(pix: ffmpeg::format::Pixel) -> bool {
    use ffmpeg::format::Pixel;
    matches!(
        pix,
        Pixel::RGBA
            | Pixel::BGRA
            | Pixel::ARGB
            | Pixel::ABGR
            | Pixel::YUVA420P
            | Pixel::YUVA422P
            | Pixel::YUVA444P
            | Pixel::YUVA444P10LE
            | Pixel::YUVA422P10LE
            | Pixel::RGBA64LE
            | Pixel::PAL8
            | Pixel::GBRAP
    )
}
