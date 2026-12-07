//! Araçların üzerinde çalıştığı video belgesi oturumu.
//!
//! Hem başsız oturum ([`crate::headless::HeadlessSession`]) hem de açık uygulamadaki
//! düzenleyici bu arayüzü uygular; böylece araçların tek bir uygulaması vardır.

use crate::daw_tools::SeqSession;
use crate::image_tools::ImageSession;
use crate::wave_tools::WaveSession;
use regina_core::{ClipId, MediaAsset, Project, Time};
use regina_media::encode::ExportSettings;
use std::path::PathBuf;

pub trait VideoSession {
    /// "live" (açık uygulama) ya da "headless".
    fn mode(&self) -> &'static str;
    /// Etkin çalışma alanı: "video", "image", "audio" ya da "music".
    fn workspace(&self) -> &'static str {
        "video"
    }
    fn project(&self) -> &Project;
    /// Her düzenleme ve geri almada artan sayaç (eşzamanlılık denetimi için).
    fn revision(&self) -> u64;
    fn path(&self) -> Option<PathBuf>;
    fn is_dirty(&self) -> bool;
    /// Düzenlenmiş projeyi tek bir geri alma adımı olarak uygular.
    fn commit(&mut self, label: &str, project: Project);
    fn undo(&mut self) -> Option<String>;
    fn redo(&mut self) -> Option<String>;
    /// En yeni başta.
    fn undo_labels(&self) -> Vec<String>;
    fn redo_label(&self) -> Option<String>;
    fn playhead(&self) -> Time;
    fn set_playhead(&mut self, t: Time);
    fn selection(&self) -> Vec<ClipId>;
    fn set_selection(&mut self, ids: Vec<ClipId>);
    fn save(&mut self, path: Option<PathBuf>) -> Result<PathBuf, String>;
    fn open(&mut self, path: PathBuf) -> Result<(), String>;
    fn new_project(&mut self, project: Project) -> Result<(), String>;
    /// Yeni medya varlığı eklendi (uygulama önbellek işlerini başlatır).
    fn asset_added(&mut self, _asset: &MediaAsset) {}
    /// Var olan varlığın dosyası yeniden yazıldı (uygulama önbellekleri yenilenir).
    fn asset_changed(&mut self, _asset: &MediaAsset) {}
    /// `t` anındaki kareyi PNG olarak (en fazla `max_width` genişlikte) döndürür.
    fn render_frame(&mut self, t: Time, max_width: u32) -> Result<Vec<u8>, String>;
    /// Dışa aktarma: başsız oturumda biter, uygulamada arka plan işi olarak başlar.
    fn export(&mut self, settings: ExportSettings, range: (Time, Time)) -> Result<String, String>;
    /// Açık görsel belgeleri (görsel düzenleyici araçları); yoksa `None`.
    fn images(&mut self) -> Option<&mut dyn ImageSession> {
        None
    }
    /// Açık ses belgeleri (ses düzenleyici araçları); yoksa `None`.
    fn waves(&mut self) -> Option<&mut dyn WaveSession> {
        None
    }
    /// Açık çok kanallı ses oturumları (DAW araçları); yoksa `None`.
    fn sessions(&mut self) -> Option<&mut dyn SeqSession> {
        None
    }
}
