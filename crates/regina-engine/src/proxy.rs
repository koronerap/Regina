//! Proxy (düzenleme kopyası) üretimi: 540p, kısa GOP'lu H.264 — hızlı seek ve scrub için.

use regina_core::MediaAsset;
use regina_media::VideoDecoder;
use regina_media::encode::{EncodeSpeed, ExportSettings, Exporter, VideoCodec};
use std::path::Path;

pub fn make_proxy(
    src: &Path,
    out: &Path,
    asset: &MediaAsset,
    mut progress: impl FnMut(f32) -> bool,
) -> Result<(), String> {
    let mut dec = VideoDecoder::open(src, Some((960, 540))).map_err(|e| e.to_string())?;
    let first = dec.next_frame().map_err(|e| e.to_string())?.ok_or("kare yok")?;
    let (w, h) = (first.width & !1, first.height & !1);
    let fps = asset.video.as_ref().map(|v| v.fps).unwrap_or_default();
    let tmp = out.with_extension("tmp.mp4");
    let mut s = ExportSettings::new(&tmp, w, h, fps);
    s.video = Some(VideoCodec::H264);
    s.audio = None;
    s.crf = 23;
    s.speed = EncodeSpeed::Fast;
    s.keyframe_interval = Some(10);
    let mut ex = Exporter::new(s).map_err(|e| e.to_string())?;
    let total = asset.duration.map(|d| d.as_seconds() * fps.as_f64()).unwrap_or(1.0).max(1.0);
    let mut n = 0f64;
    let push = |ex: &mut Exporter, f: &regina_media::VideoFrame| -> Result<(), String> {
        if f.width == w && f.height == h {
            ex.push_video(&f.data).map_err(|e| e.to_string())
        } else {
            // Tek sayılı boyutları kırp
            let mut buf = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                let start = (y * f.width * 4) as usize;
                buf.extend_from_slice(&f.data[start..start + (w * 4) as usize]);
            }
            ex.push_video(&buf).map_err(|e| e.to_string())
        }
    };
    push(&mut ex, &first)?;
    while let Some(f) = dec.next_frame().map_err(|e| e.to_string())? {
        push(&mut ex, &f)?;
        n += 1.0;
        if n as u64 % 30 == 0 && !progress((n / total) as f32) {
            return Err("iptal edildi".into());
        }
    }
    ex.finish().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, out).map_err(|e| e.to_string())?;
    Ok(())
}
