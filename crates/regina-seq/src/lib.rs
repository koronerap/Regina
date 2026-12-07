//! # regina-seq
//!
//! Regina'nın çok kanallı ses oturumu (DAW, Faz 14). Arayüzden bağımsızdır: uygulama, komut
//! satırı ve ajanlar aynı modeli ve aynı motoru kullanır.
//!
//! - [`model::Session`]: tempo / ölçü haritası, kanallar (ses, enstrüman, bus, klasör), klipler,
//!   mikser (insert, gönderim, yönlendirme), otomasyon şeritleri, işaretçiler, döngü ve punch.
//!   Konumlar modelde örnek (oturum hızında kare) olarak tutulur.
//! - [`command::SeqCommand`]: bütün düzenlemeler serileşebilir komutlardır (geri alma, ajan).
//! - [`graph::Graph`]: oturumdan derlenen gerçek zamanlı işleme grafiği. Ses iş parçacığında
//!   bellek ayırmaz; eklenti gecikmesi her bağlantıda gecikme hattıyla telafi edilir (PDC).
//! - [`engine`]: kilitsiz (rtrb) mesajlaşmayla grafiği ses cihazında çalan motor, kayıt.
//! - [`render`]: çevrimdışı bounce, stem ve kanal dondurma.
//! - [`plugins`]: CLAP ve VST3 eklenti örnekleri (gecikme bildirimli, ayırmasız işleme).
//! - [`file`]: `.raudio` paketinde oturum (K2).
//! - [`midi`]: nota adları, akorlar, gamlar, quantize, standart MIDI dosyası (Faz 15).
//! - [`instruments`]: yerleşik synth, örnekleyici ve davul makinesi (Faz 15).

pub mod command;
pub mod device;
pub mod engine;
pub mod file;
pub mod graph;
pub mod instruments;
pub mod midi;
pub mod midi_io;
pub mod model;
pub mod music;
pub mod plugins;
pub mod render;
pub mod tempo;
pub mod warp;

pub use model::{
    Clip, ClipId, Instrument, InstrumentKind, Note, Pattern, PatternId, Session, SourceId, Track,
    TrackId, TrackKind,
};
pub use tempo::TempoMap;

/// Varsayılan oturum hızı.
pub const DEFAULT_RATE: u32 = 48_000;
