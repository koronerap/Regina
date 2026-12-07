//! Başsız oturum: pencere açmadan bir proje dosyası üzerinde çalışır (komut satırı, MCP).
//!
//! Kareler başsız GPU cihazında çizilir; cihaz ilk ihtiyaçta açılır. Otomatik kayıt açıksa
//! her düzenlemeden sonra proje dosyaya yazılır.

use crate::daw_tools::{SeqSession, SessionDocs};
use crate::image_tools::{ImageDocs, ImageSession};
use crate::session::VideoSession;
use crate::wave_tools::{WaveDocs, WaveSession};
use regina_core::history::History;
use regina_core::{ClipId, Project, ProjectSettings, Time, project_file};
use regina_engine::eval::SyncProvider;
use regina_engine::{EvalOptions, MediaStore, build_frame, start_export};
use regina_media::encode::ExportSettings;
use regina_render::{Renderer, wgpu};
use std::path::PathBuf;
use std::sync::Arc;

pub struct HeadlessSession {
    project: Project,
    path: Option<PathBuf>,
    history: History,
    saved_revision: u64,
    playhead: Time,
    selection: Vec<ClipId>,
    /// Her düzenlemeden sonra dosyaya yaz (yol varsa).
    pub autosave: bool,
    /// İlerleme iletileri (stderr) için.
    pub verbose: bool,
    gpu: Option<(wgpu::Device, wgpu::Queue)>,
    renderer: Option<Renderer>,
    provider: SyncProvider,
    /// Açık görsel belgeleri (görsel araçları).
    pub images: ImageDocs,
    /// Açık ses belgeleri (ses araçları).
    pub waves: WaveDocs,
    /// Açık çok kanallı ses oturumları (DAW araçları).
    pub sessions: SessionDocs,
}

impl Default for HeadlessSession {
    fn default() -> Self {
        Self::new(Project::new("Adsız proje", ProjectSettings::default()), None)
    }
}

impl HeadlessSession {
    pub fn new(project: Project, path: Option<PathBuf>) -> Self {
        HeadlessSession {
            project,
            path,
            history: History::default(),
            saved_revision: 0,
            playhead: Time::ZERO,
            selection: Vec::new(),
            autosave: true,
            verbose: false,
            gpu: None,
            renderer: None,
            provider: SyncProvider::default(),
            images: ImageDocs::default(),
            waves: WaveDocs::default(),
            sessions: SessionDocs::default(),
        }
    }

    /// Proje dosyasını açar.
    pub fn open_file(path: PathBuf) -> Result<Self, String> {
        let p = project_file::load(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self::new(p, Some(path)))
    }

    fn gpu(&mut self) -> Result<(wgpu::Device, wgpu::Queue), String> {
        if self.gpu.is_none() {
            self.gpu = Some(
                regina_render::headless_device().ok_or("GPU cihazı açılamadı (başsız render)")?,
            );
        }
        self.gpu.clone().ok_or_else(|| "GPU yok".into())
    }

    fn autosave_now(&mut self) {
        if self.autosave {
            if let Some(p) = self.path.clone() {
                match project_file::save(&self.project, &p) {
                    Ok(()) => self.saved_revision = self.history.revision(),
                    Err(e) => tracing::warn!("otomatik kayıt başarısız: {e}"),
                }
            }
        }
    }

    fn prune_selection(&mut self) {
        let seq = &self.project.sequence;
        self.selection.retain(|id| seq.clip(*id).is_some());
    }
}

fn with_extension(mut p: PathBuf) -> PathBuf {
    if p.extension().is_none_or(|e| e != project_file::EXTENSION) {
        p.set_extension(project_file::EXTENSION);
    }
    p
}

/// RGBA → PNG.
pub fn encode_png(w: u32, h: u32, rgba: Vec<u8>) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or("görüntü boyutu uyuşmuyor")?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

impl VideoSession for HeadlessSession {
    fn images(&mut self) -> Option<&mut dyn ImageSession> {
        Some(&mut self.images)
    }

    fn waves(&mut self) -> Option<&mut dyn WaveSession> {
        Some(&mut self.waves)
    }

    fn sessions(&mut self) -> Option<&mut dyn SeqSession> {
        Some(&mut self.sessions)
    }

    fn mode(&self) -> &'static str {
        "headless"
    }

    fn project(&self) -> &Project {
        &self.project
    }

    fn revision(&self) -> u64 {
        self.history.revision()
    }

    fn path(&self) -> Option<PathBuf> {
        self.path.clone()
    }

    fn is_dirty(&self) -> bool {
        self.history.revision() != self.saved_revision
    }

    fn commit(&mut self, label: &str, project: Project) {
        let before = std::mem::replace(&mut self.project, project);
        self.history.record(&before, label);
        self.prune_selection();
        self.autosave_now();
    }

    fn undo(&mut self) -> Option<String> {
        let r = self.history.undo(&mut self.project);
        if r.is_some() {
            self.prune_selection();
            self.autosave_now();
        }
        r
    }

    fn redo(&mut self) -> Option<String> {
        let r = self.history.redo(&mut self.project);
        if r.is_some() {
            self.prune_selection();
            self.autosave_now();
        }
        r
    }

    fn undo_labels(&self) -> Vec<String> {
        self.history.undo_labels().map(str::to_string).collect()
    }

    fn redo_label(&self) -> Option<String> {
        self.history.redo_label().map(str::to_string)
    }

    fn playhead(&self) -> Time {
        self.playhead
    }

    fn set_playhead(&mut self, t: Time) {
        self.playhead = t;
    }

    fn selection(&self) -> Vec<ClipId> {
        self.selection.clone()
    }

    fn set_selection(&mut self, ids: Vec<ClipId>) {
        self.selection = ids;
    }

    fn save(&mut self, path: Option<PathBuf>) -> Result<PathBuf, String> {
        let p = path
            .map(with_extension)
            .or_else(|| self.path.clone())
            .ok_or("kayıt yolu yok: path verin")?;
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        project_file::save(&self.project, &p).map_err(|e| e.to_string())?;
        self.path = Some(p.clone());
        self.saved_revision = self.history.revision();
        Ok(p)
    }

    fn open(&mut self, path: PathBuf) -> Result<(), String> {
        let p = project_file::load(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.project = p;
        self.path = Some(path);
        self.history.clear();
        self.saved_revision = self.history.revision();
        self.selection.clear();
        self.playhead = Time::ZERO;
        Ok(())
    }

    fn new_project(&mut self, project: Project) -> Result<(), String> {
        self.project = project;
        self.path = None;
        self.history.clear();
        self.saved_revision = self.history.revision();
        self.selection.clear();
        self.playhead = Time::ZERO;
        Ok(())
    }

    fn render_frame(&mut self, t: Time, max_width: u32) -> Result<Vec<u8>, String> {
        let (dev, queue) = self.gpu()?;
        let scale = (max_width as f32 / self.project.settings.width.max(1) as f32).min(1.0);
        let renderer = self.renderer.get_or_insert_with(|| Renderer::new(dev, queue));
        let desc = build_frame(
            &self.project,
            t,
            &EvalOptions { scale, playing: false, motion_blur: true, placeholders: false },
            &mut self.provider,
        );
        renderer.render(&desc);
        let rgba = renderer.read_output().ok_or("GPU çıktısı okunamadı")?;
        encode_png(desc.width, desc.height, rgba)
    }

    fn export(&mut self, settings: ExportSettings, range: (Time, Time)) -> Result<String, String> {
        let (dev, queue) = self.gpu()?;
        let store = MediaStore::new(
            regina_engine::store::default_cache_dir(),
            self.project.settings.sample_rate,
            Arc::new(|| {}),
        );
        let path = settings.path.clone();
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let mut job = start_export(self.project.clone(), settings, range, dev, queue, store);
        let mut last = -1i32;
        loop {
            if let Some(r) = job.take_result() {
                let rep = r?;
                return Ok(format!(
                    "Dışa aktarıldı: {} ({} kare, {:.1} sn{})",
                    rep.path.display(),
                    rep.frames,
                    rep.seconds,
                    rep.video_encoder.map(|e| format!(", {e}")).unwrap_or_default()
                ));
            }
            let pct = (job.progress() * 100.0) as i32;
            if self.verbose && pct / 10 != last / 10 {
                eprintln!("dışa aktarılıyor… %{pct}");
                last = pct;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools;
    use serde_json::json;

    #[test]
    fn tools_edit_undo_and_save_headless() {
        let dir = std::env::temp_dir().join(format!("regina-agent-{}", uuid::Uuid::new_v4()));
        let path = dir.join("deneme.regina");
        let mut s = HeadlessSession::default();
        let out =
            tools::call(&mut s, "project_new", &json!({"name": "Ajan", "fps": 25, "path": path}))
                .expect("araç");
        assert!(!out.is_error, "{out:?}");
        let out = tools::call(
            &mut s,
            "video_apply",
            &json!({"commands": [
                {"op": "add_color", "color": [1, 0, 0, 1], "at": 0, "duration": 4, "track": "V1"},
                {"op": "add_marker", "at": 1, "name": "A"},
            ]}),
        )
        .expect("araç");
        assert!(!out.is_error, "{out:?}");
        assert_eq!(s.project().sequence.video_tracks[0].clips.len(), 1);
        assert!(!s.is_dirty(), "otomatik kayıt");
        let saved = project_file::load(&path).expect("dosya");
        assert_eq!(saved.sequence.markers.len(), 1);

        // Revizyon denetimi
        let out = tools::call(
            &mut s,
            "video_apply",
            &json!({"commands": [{"op": "rename", "name": "x"}], "expected_revision": 0}),
        )
        .expect("araç");
        assert!(out.is_error);

        // Deneme çalıştırması projeyi değiştirmez
        let rev = s.revision();
        let out = tools::call(
            &mut s,
            "video_apply",
            &json!({"commands": [{"op": "split", "at": 2}], "dry_run": true}),
        )
        .expect("araç");
        assert!(!out.is_error);
        assert_eq!(s.revision(), rev);
        assert_eq!(s.project().sequence.video_tracks[0].clips.len(), 1);

        let out = tools::call(&mut s, "history_undo", &json!({})).expect("araç");
        assert!(!out.is_error);
        assert!(s.project().sequence.markers.is_empty());
        let list = tools::call(&mut s, "timeline_list", &json!({"track": "V1"})).expect("araç");
        assert!(!list.is_error);
        assert!(tools::call(&mut s, "yok_boyle_arac", &json!({})).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
