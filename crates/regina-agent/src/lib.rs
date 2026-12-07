//! # regina-agent
//!
//! Yapay zeka ajanlarının Regina ile çalışması için kit (Faz 9):
//!
//! - [`tools`]: araç kataloğu (ad, açıklama, JSON şeması, izin sınıfı) ve araç çağrıları
//! - [`session`]: araçların üzerinde çalıştığı belge oturumu soyutlaması
//! - [`image_tools`]: görsel düzenleyici araçları ve başsız görsel belgeleri (Faz 10)
//! - [`wave_tools`]: ses düzenleyici araçları ve başsız ses belgeleri (Faz 11)
//! - [`daw_tools`]: çok kanallı ses oturumu (DAW) araçları ve başsız oturumlar (Faz 14)
//! - [`headless`]: pencere açmadan proje dosyası üzerinde çalışan oturum (komut satırı)
//! - [`bridge`]: açık uygulamaya yerel, belirteçli TCP köprüsü
//! - [`mcp`]: Model Context Protocol sunucusu (stdio, JSON-RPC 2.0)
//! - [`assistant`]: uygulama içi Asistan için Claude Messages API istemcisi (Faz 16)
//!
//! Araç açıklamaları ve şemalar İngilizcedir: modeller tarafından okunurlar.

pub mod assistant;
pub mod b64;
pub mod bridge;
pub mod daw_tools;
pub mod headless;
pub mod image_tools;
pub mod mcp;
pub mod session;
pub mod tools;
pub mod vector_tools;
pub mod wave_tools;

pub use daw_tools::{SeqInfo, SeqSession, SeqView, SessionDocs};
pub use image_tools::{ImageDocs, ImageInfo, ImageSession};
pub use session::VideoSession;
pub use tools::{Content, ToolClass, ToolDef, ToolOutput};
pub use wave_tools::{WaveDocs, WaveInfo, WaveSession};
