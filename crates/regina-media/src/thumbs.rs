//! Küçük resimler ve film şeritleri.

use crate::still::{downscale, load_image};
use crate::video::{VideoDecoder, VideoFrame, rotate_frame};
use crate::{Result, is_image_path};
use regina_core::Time;
use std::path::Path;

/// Tek bir küçük resim: video için `at` anından (varsayılan %10), görsel için kendisi.
pub fn thumbnail(
    path: &Path,
    at: Option<Time>,
    duration: Option<Time>,
    rotation: i32,
    max: (u32, u32),
) -> Result<VideoFrame> {
    if is_image_path(path) {
        return load_image(path, Some(max));
    }
    let mut dec = VideoDecoder::open(path, Some(max))?;
    let t = at
        .unwrap_or_else(|| duration.map(|d| d / 10).unwrap_or(Time::ZERO).min(Time::from_secs(3)));
    let frame = dec
        .frame_at(t)?
        .map(|f| (*f).clone())
        .ok_or_else(|| crate::MediaError::Unsupported("kare yok".into()))?;
    let frame = rotate_frame(&frame, rotation);
    Ok(downscale(&frame, max.0, max.1))
}

/// Eşit aralıklı `count` küçük resim (timeline film şeridi için).
pub fn filmstrip(
    path: &Path,
    duration: Time,
    count: usize,
    rotation: i32,
    max: (u32, u32),
    mut cancel: impl FnMut() -> bool,
) -> Result<Vec<(Time, VideoFrame)>> {
    let mut out = Vec::with_capacity(count);
    if is_image_path(path) {
        let f = load_image(path, Some(max))?;
        out.push((Time::ZERO, f));
        return Ok(out);
    }
    let mut dec = VideoDecoder::open(path, Some(max))?;
    let count = count.max(1);
    for i in 0..count {
        if cancel() {
            return Err(crate::MediaError::Cancelled);
        }
        let t = Time(duration.0 / count as i64 * i as i64);
        if let Some(f) = dec.frame_at(t)? {
            let f = rotate_frame(&f, rotation);
            out.push((t, downscale(&f, max.0, max.1)));
        }
    }
    Ok(out)
}
