//! # regina-media
//!
//! FFmpeg tabanlı medya katmanı:
//! - [`probe`]: dosya bilgisi (süre, akışlar, çözünürlük, FPS, döndürme)
//! - [`video::VideoDecoder`]: kare-doğru seek ile RGBA kare üretimi
//! - [`audio`]: sesi proje formatına (f32 stereo) dönüştürüp disk önbelleğine yazma
//! - [`still`]: görsel dosyaları
//! - [`thumbs`]: küçük resim ve dalga formu
//! - [`encode::Exporter`]: video + ses kodlama ve mux

pub mod audio;
pub mod encode;
pub mod probe;
pub mod remux;
pub mod still;
pub mod thumbs;
pub mod video;

pub use ffmpeg_next as ffmpeg;
pub use probe::{ProbeResult, probe};
pub use video::{VideoDecoder, VideoFrame};

use std::sync::Once;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MediaError {
    #[error("FFmpeg hatası: {0}")]
    Ffmpeg(#[from] ffmpeg_next::Error),
    #[error("dosyada uygun akış yok")]
    NoStream,
    #[error("desteklenmeyen biçim: {0}")]
    Unsupported(String),
    #[error("dosya hatası: {0}")]
    Io(#[from] std::io::Error),
    #[error("görsel okunamadı: {0}")]
    Image(#[from] image::ImageError),
    #[error("işlem iptal edildi")]
    Cancelled,
    #[error("kodlayıcı bulunamadı: {0}")]
    EncoderNotFound(String),
}

pub type Result<T> = std::result::Result<T, MediaError>;

static INIT: Once = Once::new();

/// FFmpeg'i başlatır (birden çok kez çağrılabilir).
pub fn init() {
    INIT.call_once(|| {
        if let Err(e) = ffmpeg_next::init() {
            tracing::error!("FFmpeg başlatılamadı: {e}");
        }
        ffmpeg_next::util::log::set_level(ffmpeg_next::util::log::Level::Error);
    });
}

/// FFmpeg sürüm bilgisi (hakkında penceresi için).
pub fn ffmpeg_version() -> String {
    let v = unsafe { ffmpeg_next::ffi::avformat_version() };
    format!("libavformat {}.{}.{}", v >> 16, (v >> 8) & 0xff, v & 0xff)
}

/// Uzantıya göre görsel dosyası mı?
pub fn is_image_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "tif" | "tiff"
            )
        })
        .unwrap_or(false)
}

/// İçe aktarma diyaloğu için desteklenen uzantılar.
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mov", "mkv", "webm", "avi", "m4v", "mts", "m2ts", "ts", "wmv", "flv", "3gp", "mpg",
    "mpeg",
];
pub const AUDIO_EXTENSIONS: &[&str] =
    &["mp3", "wav", "m4a", "aac", "flac", "ogg", "opus", "wma", "aiff"];
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"];
