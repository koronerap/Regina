//! # regina-engine
//!
//! Oynatma motoru ve arka plan işleri:
//! - [`store::MediaStore`]: uyumlanmış ses, küçük resim, film şeridi, dalga formu, proxy
//! - [`frames::FrameServer`]: önizleme için asenkron, önden çözen decoder şeritleri
//! - [`eval`]: (proje, zaman) → GPU kare tarifi
//! - [`playback::Playback`]: ses tabanlı ana saat
//! - [`export`]: dışa aktarma işi

pub mod beats;
pub mod cursor;
pub mod eval;
pub mod export;
pub mod frames;
pub mod jobs;
pub mod motion;
pub mod playback;
pub mod proxy;
pub mod record;
pub mod render_cache;
pub mod scopes;
pub mod script;
pub mod smart;
pub mod smart_tools;
pub mod store;

pub use eval::{EvalOptions, FrameProvider, build_frame};
pub use export::{ExportJob, ExportReport, start_export};
pub use frames::FrameServer;
pub use playback::Playback;
pub use store::{DerivedKind, MediaStore, StoreEvent};
