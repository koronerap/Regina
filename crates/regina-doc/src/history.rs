//! Anlık görüntü tabanlı geri al / yinele.
//!
//! Her adım belgenin işlemden *önceki* durumunu saklar. Belge `Clone` ucuz olmalıdır: büyük
//! veriler `Arc` ile paylaşılan parçalardadır (bkz. crate belgesi). Aynı anahtarla art arda gelen
//! işlemler (sürükleme, fırça vuruşu) tek adımda birleşir; `seal` birleştirmeyi bitirir.

/// Geçmiş adımı.
#[derive(Clone)]
struct Step<D> {
    label: String,
    before: D,
}

/// Geri al geçmişi.
pub struct History<D: Clone> {
    undo: Vec<Step<D>>,
    redo: Vec<Step<D>>,
    /// Birleştirilmekte olan adımın anahtarı.
    open_key: Option<u64>,
    /// Belgenin her değişikliğinde artar (ajanlar "beklenen revizyon" ile yazar).
    revision: u64,
    /// Kaydedildiği andaki revizyon.
    saved_revision: u64,
    limit: usize,
}

impl<D: Clone> Default for History<D> {
    fn default() -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            open_key: None,
            revision: 0,
            saved_revision: 0,
            limit: 200,
        }
    }
}

impl<D: Clone> History<D> {
    pub fn with_limit(limit: usize) -> Self {
        History { limit: limit.max(1), ..Default::default() }
    }

    /// `doc` üzerinde `f`'i çalıştırır; başarılıysa adım olarak kaydeder. Hata dönerse belge
    /// eski haline getirilir.
    pub fn apply<E>(
        &mut self,
        doc: &mut D,
        label: impl Into<String>,
        f: impl FnOnce(&mut D) -> Result<(), E>,
    ) -> Result<(), E> {
        let before = doc.clone();
        match f(doc) {
            Ok(()) => {
                self.push(label.into(), before);
                self.open_key = None;
                Ok(())
            }
            Err(e) => {
                *doc = before;
                Err(e)
            }
        }
    }

    /// Aynı `key` ile art arda çağrılar tek adımda birleşir (sürükleme, fırça vuruşu).
    pub fn apply_coalesced(
        &mut self,
        doc: &mut D,
        label: impl Into<String>,
        key: u64,
        f: impl FnOnce(&mut D),
    ) {
        if self.open_key == Some(key) {
            f(doc);
            self.redo.clear();
            self.revision += 1;
            return;
        }
        let before = doc.clone();
        f(doc);
        self.push(label.into(), before);
        self.open_key = Some(key);
    }

    /// Dışarıda yapılmış bir değişikliği, değişiklikten önceki durumla kaydeder (fırça vuruşu
    /// gibi etkileşim boyunca belgeyi doğrudan değiştiren araçlar için).
    pub fn record(&mut self, before: D, label: impl Into<String>) {
        self.push(label.into(), before);
        self.open_key = None;
    }

    /// Yinelenebilir adımların adları (en yakın sonda).
    pub fn redo_labels(&self) -> impl Iterator<Item = &str> {
        self.redo.iter().map(|s| s.label.as_str())
    }

    /// Bütün geçmişi siler (yeni belge açıldı).
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open_key = None;
        self.revision += 1;
        self.saved_revision = self.revision;
    }

    /// Birleştirmeyi bitirir (fare bırakıldı).
    pub fn seal(&mut self) {
        self.open_key = None;
    }

    fn push(&mut self, label: String, before: D) {
        self.undo.push(Step { label, before });
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.revision += 1;
    }

    /// Geri alır; geri alınan adımın adını döner.
    pub fn undo(&mut self, doc: &mut D) -> Option<String> {
        let step = self.undo.pop()?;
        let after = std::mem::replace(doc, step.before);
        self.redo.push(Step { label: step.label.clone(), before: after });
        self.open_key = None;
        self.revision += 1;
        Some(step.label)
    }

    /// Yineler; yinelenen adımın adını döner.
    pub fn redo(&mut self, doc: &mut D) -> Option<String> {
        let step = self.redo.pop()?;
        let before = std::mem::replace(doc, step.before);
        self.undo.push(Step { label: step.label.clone(), before });
        self.open_key = None;
        self.revision += 1;
        Some(step.label)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    /// Geri alınabilir adımların adları (eskiden yeniye).
    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().map(|s| s.label.as_str())
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_roundtrip_and_failed_apply_restores() {
        let mut doc = vec![1];
        let mut h: History<Vec<i32>> = History::default();
        h.apply(&mut doc, "ekle", |d| {
            d.push(2);
            Ok::<_, ()>(())
        })
        .expect("uygula");
        assert_eq!(doc, vec![1, 2]);
        assert!(h.is_dirty());
        let r = h.apply(&mut doc, "hata", |d| {
            d.push(99);
            Err("olmadı")
        });
        assert!(r.is_err());
        assert_eq!(doc, vec![1, 2], "hatada eski hal");
        assert_eq!(h.undo(&mut doc).as_deref(), Some("ekle"));
        assert_eq!(doc, vec![1]);
        assert_eq!(h.redo(&mut doc).as_deref(), Some("ekle"));
        assert_eq!(doc, vec![1, 2]);
        h.mark_saved();
        assert!(!h.is_dirty());
    }

    #[test]
    fn coalesced_steps_merge_until_sealed() {
        let mut doc = 0;
        let mut h: History<i32> = History::default();
        for _ in 0..5 {
            h.apply_coalesced(&mut doc, "sürükle", 7, |d| *d += 1);
        }
        h.seal();
        h.apply_coalesced(&mut doc, "sürükle", 7, |d| *d += 1);
        assert_eq!(doc, 6);
        h.undo(&mut doc);
        assert_eq!(doc, 5);
        h.undo(&mut doc);
        assert_eq!(doc, 0, "ilk beş adım tek adım");
        assert!(!h.can_undo());
    }
}
