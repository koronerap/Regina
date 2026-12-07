//! # regina-core
//!
//! Regina video düzenleyicisinin saf veri modeli: zaman, kimlikler, proje / sekans /
//! track / klip yapıları, keyframe animasyonu, düzenleme işlemleri ve geri al geçmişi.
//!
//! Bu crate IO, GPU veya iş parçacığı içermez; bu sayede tamamen birim testlerle
//! doğrulanabilir.

pub mod anim;
pub mod color;
pub mod command;
pub mod edit;
pub mod history;
pub mod id;
pub mod interchange;
pub mod keys;
pub mod model;
pub mod pro;
pub mod project_file;
pub mod seq;
pub mod time;

pub use anim::{Animatable, Interp, Keyframe};
pub use color::{ColorSpace, OutputTransform};
pub use glam::Vec2;
pub use id::*;
pub use model::*;
pub use time::{Rational, TICKS_PER_SECOND, Time};
