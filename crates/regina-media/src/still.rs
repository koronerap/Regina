//! Görsel (PNG/JPG/WebP...) dosyaları.

use crate::Result;
use crate::video::VideoFrame;
use regina_core::Time;
use std::path::Path;

/// Görseli RGBA kare olarak yükler; `max_size` verilirse küçültür.
pub fn load_image(path: &Path, max_size: Option<(u32, u32)>) -> Result<VideoFrame> {
    let img = image::open(path)?;
    let img = match max_size {
        Some((mw, mh)) if img.width() > mw || img.height() > mh => {
            img.resize(mw, mh, image::imageops::FilterType::Triangle)
        }
        _ => img,
    };
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(VideoFrame {
        width: w,
        height: h,
        pts: Time::ZERO,
        duration: Time::MAX,
        data: rgba.into_raw(),
    })
}

/// RGBA kareyi PNG olarak kaydeder.
pub fn save_png(path: &Path, frame: &VideoFrame) -> Result<()> {
    let img = image::RgbaImage::from_raw(frame.width, frame.height, frame.data.clone())
        .ok_or_else(|| crate::MediaError::Unsupported("geçersiz kare boyutu".into()))?;
    img.save_with_format(path, image::ImageFormat::Png)?;
    Ok(())
}

/// RGBA veriyi verilen kutuya sığacak şekilde küçültür (en-boy korunur).
pub fn downscale(frame: &VideoFrame, max_w: u32, max_h: u32) -> VideoFrame {
    if frame.width <= max_w && frame.height <= max_h {
        return frame.clone();
    }
    let Some(img) = image::RgbaImage::from_raw(frame.width, frame.height, frame.data.clone())
    else {
        return frame.clone();
    };
    let s = (max_w as f32 / frame.width as f32).min(max_h as f32 / frame.height as f32);
    let nw = ((frame.width as f32 * s).round() as u32).max(1);
    let nh = ((frame.height as f32 * s).round() as u32).max(1);
    let small = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
    VideoFrame {
        width: nw,
        height: nh,
        pts: frame.pts,
        duration: frame.duration,
        data: small.into_raw(),
    }
}
