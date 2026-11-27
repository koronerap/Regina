//! Geri al / yinele.
//!
//! Anlık görüntü (snapshot) tabanlıdır: her düzenlemeden önce projenin bir kopyası
//! saklanır. Proje modeli küçük olduğu için (birkaç KB–MB) bu yöntem ucuz ve
//! hataya kapalıdır. Sürekli işlemler (kaydırıcı sürükleme vb.) aynı `coalesce` anahtarıyla
//! tek bir adımda birleştirilir.

use crate::model::Project;

#[derive(Clone, Debug)]
struct Entry {
    label: String,
    snapshot: Project,
}

#[derive(Debug)]
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    max_entries: usize,
    /// Açık birleştirme anahtarı: aynı anahtarla gelen kayıtlar yeni adım oluşturmaz.
    open_coalesce: Option<u64>,
    /// Her değişiklikte artan sayaç (kaydedilmemiş değişiklik takibi için).
    revision: u64,
}

impl Default for History {
    fn default() -> Self {
        History::new(200)
    }
}

impl History {
    pub fn new(max_entries: usize) -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            max_entries,
            open_coalesce: None,
            revision: 0,
        }
    }

    /// Değişiklikten **önce** çağrılır: mevcut durumu geri alma yığınına kaydeder.
    pub fn record(&mut self, before: &Project, label: impl Into<String>) {
        self.open_coalesce = None;
        self.push(before, label.into());
    }

    /// Sürekli düzenlemeler için: aynı anahtarla art arda gelen kayıtlar tek adımdır.
    /// Etkileşim bittiğinde [`History::seal`] çağrılmalıdır.
    pub fn record_coalesced(&mut self, before: &Project, label: impl Into<String>, key: u64) {
        if self.open_coalesce == Some(key) {
            self.revision += 1;
            return;
        }
        self.open_coalesce = Some(key);
        self.push(before, label.into());
    }

    /// Açık birleştirmeyi kapatır.
    pub fn seal(&mut self) {
        self.open_coalesce = None;
    }

    fn push(&mut self, before: &Project, label: String) {
        self.undo.push(Entry { label, snapshot: before.clone() });
        if self.undo.len() > self.max_entries {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.revision += 1;
    }

    /// Son değişikliği geri alır. Geri alınan işlemin adını döndürür.
    pub fn undo(&mut self, current: &mut Project) -> Option<String> {
        self.open_coalesce = None;
        let entry = self.undo.pop()?;
        let redo_snapshot = std::mem::replace(current, entry.snapshot);
        self.redo.push(Entry { label: entry.label.clone(), snapshot: redo_snapshot });
        self.revision += 1;
        Some(entry.label)
    }

    /// Geri alınan değişikliği yineler.
    pub fn redo(&mut self, current: &mut Project) -> Option<String> {
        self.open_coalesce = None;
        let entry = self.redo.pop()?;
        let undo_snapshot = std::mem::replace(current, entry.snapshot);
        self.undo.push(Entry { label: entry.label.clone(), snapshot: undo_snapshot });
        self.revision += 1;
        Some(entry.label)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|e| e.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|e| e.label.as_str())
    }

    /// Geçmiş paneli için adım adları (eskiden yeniye).
    pub fn undo_labels(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().map(|e| e.label.as_str())
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open_coalesce = None;
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_roundtrip() {
        let mut h = History::default();
        let mut p = Project::default();
        h.record(&p, "Ad değiştir");
        p.name = "Yeni".into();
        assert_eq!(h.undo(&mut p).as_deref(), Some("Ad değiştir"));
        assert_eq!(p.name, "Adsız proje");
        assert_eq!(h.redo(&mut p).as_deref(), Some("Ad değiştir"));
        assert_eq!(p.name, "Yeni");
    }

    #[test]
    fn coalesce_merges_steps() {
        let mut h = History::default();
        let mut p = Project::default();
        for i in 0..10 {
            h.record_coalesced(&p, "Kaydırıcı", 42);
            p.name = format!("{i}");
        }
        h.seal();
        assert_eq!(h.undo_labels().count(), 1);
        h.undo(&mut p);
        assert_eq!(p.name, "Adsız proje");
    }

    #[test]
    fn new_record_clears_redo() {
        let mut h = History::default();
        let mut p = Project::default();
        h.record(&p, "a");
        p.name = "a".into();
        h.undo(&mut p);
        assert!(h.can_redo());
        h.record(&p, "b");
        assert!(!h.can_redo());
    }
}
