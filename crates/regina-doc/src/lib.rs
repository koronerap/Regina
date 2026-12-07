//! Regina belge çerçevesi (Faz 9).
//!
//! Video projesi, görsel belgesi ve ses belgesi aynı altyapıyı paylaşır:
//!
//! - [`DocId`] ve [`DocKind`]: açık belgelerin kimliği ve türü.
//! - [`History`]: anlık görüntü (snapshot) tabanlı geri al / yinele. Belgeler büyük verilerini
//!   `Arc` ile paylaşılan parçalarda (döşeme, ses parçası) tuttuğu için bir anlık görüntü yalnız
//!   işaretçi kopyalar; değişen parça `Arc::make_mut` ile kopyalanır (yazma-anında-kopya).
//! - [`package`]: ZIP + `manifest.json` + bloblardan oluşan ortak paket biçimi
//!   (`.rimage`, `.raudio`; video projesi sonraki adımda taşınır).

pub mod history;
pub mod package;

pub use history::History;

use serde::{Deserialize, Serialize};
use std::fmt;

/// Açık bir belgenin kimliği (oturum boyunca ve pakette kalıcı).
#[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocId(pub uuid::Uuid);

impl DocId {
    pub fn new() -> Self {
        DocId(uuid::Uuid::new_v4())
    }
}

impl Default for DocId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for DocId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DocId({})", &self.0.simple().to_string()[..8])
    }
}

/// Belge türü.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DocKind {
    Video,
    Image,
    Audio,
    /// Çok kanallı ses oturumu (DAW); `.raudio` uzantısını ses belgesiyle paylaşır.
    Session,
}

impl DocKind {
    /// Dosya uzantısı (K2).
    pub fn extension(self) -> &'static str {
        match self {
            DocKind::Video => "regina",
            DocKind::Image => "rimage",
            DocKind::Audio | DocKind::Session => "raudio",
        }
    }

    pub fn from_extension(ext: &str) -> Option<DocKind> {
        match ext.to_ascii_lowercase().as_str() {
            "regina" => Some(DocKind::Video),
            "rimage" => Some(DocKind::Image),
            "raudio" => Some(DocKind::Audio),
            _ => None,
        }
    }
}

/// Belge hataları.
#[derive(Debug, thiserror::Error)]
pub enum DocError {
    #[error("dosya hatası: {0}")]
    Io(#[from] std::io::Error),
    #[error("paket hatası: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("biçim hatası: {0}")]
    Json(#[from] serde_json::Error),
    #[error("geçersiz paket: {0}")]
    Invalid(String),
}
