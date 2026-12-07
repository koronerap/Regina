//! Regina piksel motoru (Faz 10).
//!
//! - [`Tiled`]: 256×256 seyrek döşemeli kanal tamponu. `Tiled<4>` = RGBA8 katman pikselleri
//!   (düz alfa, sRGB), `Tiled<1>` = 8-bit seçim maskesi. Döşemeler `Arc` ile paylaşılır: belge
//!   anlık görüntüsü (geri al) yalnız işaretçi kopyalar, değişen döşeme `Arc::make_mut` ile kopyalanır.
//! - [`blend`]: 27 karışım modu (W3C Compositing formülleri, 8-bit için sRGB uzayında, Photoshop gibi).
//! - [`composite`]: katman ağacını (gruplar, kırpma maskeleri, katman maskeleri) bir dikdörtgene
//!   birleştirir; döşemeler paralel.
//! - [`brush`], [`fill`], [`select`], [`transform`], [`adjust`], [`filter`], [`fx`] (katman
//!   stilleri), [`retouch`] (klon, iyileştirme, içerik duyarlı doldurma), [`io`].

pub mod adjust;
pub mod blend;
pub mod brush;
pub mod color;
pub mod composite;
pub mod fill;
pub mod filter;
pub mod fx;
pub mod io;
pub mod liquify;
pub mod rect;
pub mod retouch;
pub mod select;
pub mod tile;
pub mod transform;

pub use blend::BlendMode;
pub use rect::IRect;
pub use tile::{Mask, Rgba, TILE, Tiled};

/// RGBA8 katman görüntüsü.
pub type Image = Tiled<4>;
