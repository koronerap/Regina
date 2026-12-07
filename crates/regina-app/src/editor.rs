//! Düzenleyici durumu: proje, geçmiş, seçim, oynatma kafası.

use regina_core::edit::{ClipboardItem, EditResult};
use regina_core::history::History;
use regina_core::*;
use std::path::PathBuf;
use std::sync::Arc;

pub struct Editor {
    pub project: Project,
    pub path: Option<PathBuf>,
    pub history: History,
    saved_revision: u64,
    pub selection: Vec<ClipId>,
    pub selected_transition: Option<TransitionId>,
    pub playhead: Time,
    pub clipboard: Vec<ClipboardItem>,
    /// Giriş/çıkış noktaları (dışa aktarma aralığı, döngü).
    pub in_point: Option<Time>,
    pub out_point: Option<Time>,
    generation: u64,
    arc: Arc<Project>,
    arc_generation: u64,
    /// Son hata (bildirim için).
    pub last_error: Option<String>,
}

impl Editor {
    pub fn new(project: Project, path: Option<PathBuf>) -> Self {
        let arc = Arc::new(project.clone());
        Editor {
            project,
            path,
            history: History::default(),
            saved_revision: 0,
            selection: Vec::new(),
            selected_transition: None,
            playhead: Time::ZERO,
            clipboard: Vec::new(),
            in_point: None,
            out_point: None,
            generation: 1,
            arc,
            arc_generation: 1,
            last_error: None,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.history.revision() != self.saved_revision
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.history.revision();
    }

    /// Projeyi değiştiren her şey bu sayacı artırır.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn touch(&mut self) {
        self.generation += 1;
    }

    /// Bir düzenleme işlemi uygular; başarılıysa geri alma geçmişine kaydeder.
    pub fn apply<R>(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Project) -> EditResult<R>,
    ) -> Option<R> {
        let before = self.project.clone();
        match f(&mut self.project) {
            Ok(r) => {
                self.history.record(&before, label);
                self.touch();
                self.prune_selection();
                Some(r)
            }
            Err(e) => {
                self.project = before;
                if e != regina_core::edit::EditError::Nothing {
                    self.last_error = Some(e.to_string());
                }
                None
            }
        }
    }

    /// Sürekli düzenlemeler (kaydırıcı vb.) için birleştirilmiş kayıt.
    pub fn apply_coalesced(&mut self, label: &str, key: u64, f: impl FnOnce(&mut Project)) {
        self.history.record_coalesced(&self.project, label, key);
        f(&mut self.project);
        self.touch();
    }

    /// Önceden alınmış bir "önce" durumuyla kayıt (sürükleme sonu).
    pub fn commit_from(&mut self, before: &Project, label: &str) {
        if before != &self.project {
            self.history.record(before, label);
            self.touch();
        }
    }

    /// Dışarıda düzenlenmiş projeyi tek bir geri alma adımı olarak uygular (ajan araçları).
    pub fn replace_project(&mut self, label: &str, project: Project) {
        let before = std::mem::replace(&mut self.project, project);
        if before != self.project {
            self.history.record(&before, label);
            self.touch();
            self.prune_selection();
        }
    }

    pub fn undo(&mut self) -> Option<String> {
        let r = self.history.undo(&mut self.project);
        self.touch();
        self.prune_selection();
        r
    }

    pub fn redo(&mut self) -> Option<String> {
        let r = self.history.redo(&mut self.project);
        self.touch();
        self.prune_selection();
        r
    }

    fn prune_selection(&mut self) {
        let seq = &self.project.sequence;
        self.selection.retain(|id| seq.clip(*id).is_some());
        if let Some(t) = self.selected_transition {
            if seq.transition(t).is_none() {
                self.selected_transition = None;
            }
        }
    }

    /// Oynatma iş parçacığı için güncel anlık görüntü.
    pub fn arc(&mut self) -> Arc<Project> {
        if self.arc_generation != self.generation {
            self.arc = Arc::new(self.project.clone());
            self.arc_generation = self.generation;
        }
        self.arc.clone()
    }

    /// Klibi seçer; klip bir gruptaysa grubun diğer üyeleri de seçilir (tıklanan başta kalır).
    pub fn select_only(&mut self, id: ClipId) {
        let mut sel = vec![id];
        for m in self.project.sequence.group_members(id) {
            if m != id {
                sel.push(m);
            }
        }
        self.selection = sel;
        self.selected_transition = None;
    }

    pub fn is_selected(&self, id: ClipId) -> bool {
        self.selection.contains(&id)
    }

    pub fn primary_clip(&self) -> Option<&Clip> {
        self.selection.first().and_then(|id| self.project.sequence.clip(*id))
    }

    pub fn duration(&self) -> Time {
        self.project.duration()
    }

    /// Dışa aktarma / döngü aralığı.
    pub fn range(&self) -> (Time, Time) {
        let end = self.duration();
        let a = self.in_point.unwrap_or(Time::ZERO).min(end);
        let b = self.out_point.unwrap_or(end).min(end).max(a);
        (a, b)
    }

    pub fn fps(&self) -> Rational {
        self.project.settings.fps
    }

    pub fn frame_duration(&self) -> Time {
        self.project.settings.fps.frame_duration()
    }

    pub fn title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.project.name.clone());
        format!("{}{} — Regina", if self.is_dirty() { "● " } else { "" }, name)
    }
}

/// Bir klip değişkenini kararlı bir sayıya çevirir (birleştirme anahtarı için).
pub fn key_of(id: ClipId, field: &str) -> u64 {
    id.as_u64() ^ regina_render::hash_bytes(field.as_bytes())
}
