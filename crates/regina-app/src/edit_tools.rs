//! Faz 7D kurgu komutları: kaldır / çıkar, düzenleme noktasını genişlet, araya yapıştır,
//! klip grupları, klip işaretçileri, kaynağı değiştir, alt klip, ritim algılama, track
//! hedefleri ve keyframe panosu.

use crate::app::ReginaApp;
use crate::i18n::{tr, trf};
use regina_core::edit;
use regina_core::keys;
use regina_core::*;

impl ReginaApp {
    /// `;` kaldır (boşluk kalır) / `'` çıkar (sonrakiler kayar): sekansın I / O aralığı.
    pub(crate) fn lift_extract(&mut self, extract: bool) {
        let (a, b) = match (self.ed.in_point, self.ed.out_point) {
            (Some(a), Some(b)) if b > a => (a, b),
            (Some(a), None) if self.ed.duration() > a => (a, self.ed.duration()),
            (None, Some(b)) if b > Time::ZERO => (Time::ZERO, b),
            _ => {
                self.toasts.warn(tr("Önce I / O ile bir aralık belirleyin"));
                return;
            }
        };
        let label = if extract { tr("Ayıkla") } else { tr("Kaldır") };
        let ok = self
            .ed
            .apply(label, |p| {
                if extract { edit::extract_range(p, a, b) } else { edit::lift_range(p, a, b) }
            })
            .is_some();
        if ok {
            self.ed.selection.clear();
            if extract {
                self.ed.in_point = None;
                self.ed.out_point = None;
                self.seek(a, false);
            }
        } else {
            self.toasts.info(tr("Aralıkta kaldırılacak klip yok"));
        }
    }

    /// `E`: seçili klibin yakın kenarını oynatma kafasına taşır.
    pub(crate) fn extend_edit(&mut self) {
        let t = self.ed.playhead;
        let Some(id) = self.ed.primary_clip().map(|c| c.id) else {
            self.toasts.info(tr("Önce bir klip seçin"));
            return;
        };
        self.ed.apply(tr("Düzenleme noktasını genişlet"), |p| edit::extend_edit(p, id, t));
    }

    /// `Ctrl+Shift+V`: pano içeriği kadar boşluk açıp oynatma kafasına yapıştırır.
    pub(crate) fn paste_insert(&mut self) {
        if self.ed.clipboard.is_empty() {
            return;
        }
        let items = self.ed.clipboard.clone();
        let at = self.ed.playhead;
        let (Some(a), Some(b)) =
            (items.iter().map(|i| i.clip.start).min(), items.iter().map(|i| i.clip.end()).max())
        else {
            return;
        };
        let len = b - a;
        let ids = self.ed.apply(tr("Araya yapıştır"), |p| {
            let mut tracks: Vec<TrackId> =
                p.sequence.tracks().filter(|t| t.sync_lock && !t.locked).map(|t| t.id).collect();
            for it in &items {
                let list = p.sequence.tracks_of(it.kind);
                if let Some(t) = list.get(it.track_index.min(list.len().saturating_sub(1))) {
                    if !tracks.contains(&t.id) {
                        tracks.push(t.id);
                    }
                }
            }
            regina_core::pro::ripple_insert_space(p, at, len, &tracks);
            edit::paste_clips(p, &items, at)
        });
        if let Some(ids) = ids {
            self.ed.selection = ids;
        }
    }

    pub(crate) fn group_selection(&mut self, group: bool) {
        let ids = self.ed.selection.clone();
        let ok = if group {
            self.ed.apply(tr("Klipleri grupla"), |p| edit::group_clips(p, &ids).map(|_| ()))
        } else {
            self.ed.apply(tr("Grubu çöz"), |p| edit::ungroup_clips(p, &ids))
        };
        if ok.is_none() {
            self.ed.last_error = None;
            self.toasts.info(if group {
                tr("Gruplamak için en az iki klip seçin")
            } else {
                tr("Seçimde grup yok")
            });
        }
    }

    /// `Shift+M`: oynatma kafasındaki (tercihen seçili) klibe işaretçi ekler.
    pub(crate) fn add_clip_marker(&mut self) {
        let t = self.ed.fps().snap_round(self.ed.playhead);
        let seq = &self.ed.project.sequence;
        let id = self
            .ed
            .selection
            .iter()
            .copied()
            .find(|id| seq.clip(*id).is_some_and(|c| c.contains(t)))
            .or_else(|| {
                seq.video_tracks
                    .iter()
                    .rev()
                    .chain(seq.audio_tracks.iter())
                    .find_map(|tr| tr.clip_at(t))
                    .map(|c| c.id)
            });
        let Some(id) = id else {
            self.toasts.info(tr("Oynatma kafasında klip yok"));
            return;
        };
        self.ed.apply(tr("Klip işaretçisi ekle"), |p| {
            edit::add_clip_marker(p, id, t, "").map(|_| ())
        });
    }

    /// Klibin kaynağını değiştirir (kütüphanede seçili medya veya verilen varlık).
    pub(crate) fn replace_edit(&mut self, clip: Option<ClipId>, asset: Option<AssetId>) {
        let Some(asset) = asset.or_else(|| self.lib.selected.first().copied()) else {
            self.toasts.warn(tr("Kütüphanede bir medya seçin"));
            return;
        };
        let Some(id) = clip.or_else(|| self.ed.primary_clip().map(|c| c.id)) else {
            self.toasts.info(tr("Önce bir klip seçin"));
            return;
        };
        // Kaynak monitöründe aynı medya açıksa In noktası kullanılır
        let si = (self.source.asset == Some(asset)).then_some(self.source.in_point).flatten();
        if self
            .ed
            .apply(tr("Kaynağı değiştir"), |p| edit::replace_source(p, id, asset, si))
            .is_some()
        {
            self.store_ensure_all();
        }
    }

    fn store_ensure_all(&mut self) {
        for a in &self.ed.project.media {
            self.store.ensure(a);
        }
    }

    /// `Ctrl+U`: kaynak monitöründeki I / O aralığından kütüphaneye alt klip ekler.
    pub(crate) fn create_subclip(&mut self) {
        let Some(aid) = self.source.asset else {
            self.toasts.warn(tr("Önce kaynak monitöründe bir klip açın"));
            return;
        };
        let Some(asset) = self.ed.project.asset(aid).cloned() else { return };
        let len = asset.duration.unwrap_or(Time::from_secs(5));
        let a = self.source.in_point.unwrap_or(Time::ZERO).min(len);
        let b = self.source.out_point.unwrap_or(len).min(len);
        if b <= a {
            self.toasts.warn(tr("Çıkış noktası girişten sonra olmalı"));
            return;
        }
        let n = self.ed.project.subclips.iter().filter(|s| s.asset == aid).count() + 1;
        let sc = Subclip {
            id: SubclipId::new(),
            name: format!("{} ({} {n})", asset.name, tr("alt klip")),
            asset: aid,
            source_in: a,
            source_out: b,
        };
        let name = sc.name.clone();
        self.ed.apply(tr("Alt klip oluştur"), |p| {
            p.subclips.push(sc);
            Ok(())
        });
        self.toasts.success(format!("{}: {name}", tr("Alt klip oluşturuldu")));
    }

    /// Alt klibi timeline'a yerleştirir (üzerine yazar).
    pub(crate) fn place_subclip(
        &mut self,
        id: SubclipId,
        t: Time,
        row: Option<(TrackKind, usize)>,
    ) {
        let Some(sc) = self.ed.project.subclips.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        let Some(asset) = self.ed.project.asset(sc.asset).cloned() else { return };
        let seq = &self.ed.project.sequence;
        let vt = asset.has_video().then(|| match row {
            Some((TrackKind::Video, i)) => seq.video_tracks.get(i).map(|t| t.id),
            _ => seq.video_tracks.get(self.source.target_v).map(|t| t.id),
        });
        let at = asset.has_audio().then(|| match row {
            Some((TrackKind::Audio, i)) => seq.audio_tracks.get(i).map(|t| t.id),
            _ => seq.audio_tracks.get(self.source.target_a).map(|t| t.id),
        });
        let (vt, at) = (vt.flatten(), at.flatten());
        if let Some(ids) = self.ed.apply(&format!("{} {}", tr("Ekle:"), sc.name), |p| {
            regina_core::pro::place_range(
                p,
                sc.asset,
                sc.source_in,
                sc.source_out,
                vt,
                at,
                t,
                None,
                regina_core::pro::PlaceMode::Overwrite,
            )
        }) {
            self.ed.selection = ids;
        }
    }

    /// Müzik klibinde vuruşları bulup sekans işaretçisi ekler.
    pub(crate) fn detect_beats(&mut self, id: ClipId) {
        let Some(c) = self.ed.project.sequence.clip(id).cloned() else { return };
        let Some(aid) = c.asset() else {
            self.toasts.warn(tr("Ritim algılama için bir ses klibi seçin"));
            return;
        };
        let Some(pcm) = self.store.pcm(aid) else {
            self.toasts.info(tr("Ses hazırlanıyor; biraz sonra tekrar deneyin"));
            return;
        };
        let (a, b) = (c.source_in.min(c.source_out()), c.source_in.max(c.source_out()));
        let r = regina_engine::beats::detect_beats(
            pcm.samples(),
            pcm.sample_rate(),
            a.as_seconds(),
            b.as_seconds(),
        );
        let times: Vec<Time> = r
            .times
            .iter()
            .filter_map(|s| c.timeline_time_of_source(Time::from_seconds(*s)))
            .map(|t| self.ed.fps().snap_round(t))
            .collect();
        if times.is_empty() {
            self.toasts.info(tr("Belirgin vuruş bulunamadı"));
            return;
        }
        let tol = self.ed.frame_duration();
        let mut added = 0;
        self.ed.apply(tr("Ritim işaretçileri"), |p| {
            added = edit::add_beat_markers(p, &times, tol);
            Ok(())
        });
        self.toasts
            .success(trf("{} vuruş işaretlendi (≈{} BPM)", &[&added, &(r.bpm.round() as i64)]));
    }

    /// Tüm track'leri daraltır; hepsi zaten darsa varsayılana döndürür.
    pub(crate) fn toggle_track_heights(&mut self) {
        let ids: Vec<TrackId> = self.ed.project.sequence.tracks().map(|t| t.id).collect();
        let all_small = !ids.is_empty()
            && ids.iter().all(|id| self.tl.heights.get(id).is_some_and(|h| *h <= 31.0));
        if all_small {
            self.tl.heights.clear();
        } else {
            for id in ids {
                self.tl.heights.insert(id, 30.0);
            }
        }
    }

    /// Kaynak monitörü hedef track'i (Alt+1…4 video, Alt+Shift+1…4 ses).
    pub(crate) fn target_track(&mut self, kind: TrackKind, n: u8) {
        let i = n.saturating_sub(1) as usize;
        match kind {
            TrackKind::Video if i < self.ed.project.sequence.video_tracks.len() => {
                if self.source.target_v == i && self.source.use_video {
                    self.source.use_video = false;
                } else {
                    self.source.target_v = i;
                    self.source.use_video = true;
                }
            }
            TrackKind::Audio if i < self.ed.project.sequence.audio_tracks.len() => {
                if self.source.target_a == i && self.source.use_audio {
                    self.source.use_audio = false;
                } else {
                    self.source.target_a = i;
                    self.source.use_audio = true;
                }
            }
            _ => self.toasts.info(tr("Böyle bir track yok")),
        }
    }

    /// Görsel kliplere giriş animasyonu ve / veya döngü animasyonu uygular.
    pub(crate) fn apply_clip_animation(
        &mut self,
        ids: &[ClipId],
        anim_in: Option<AnimationKind>,
        anim_loop: Option<LoopKind>,
    ) {
        let ids = ids.to_vec();
        let r = self.ed.apply(tr("Animasyon"), |p| {
            let mut any = false;
            for id in &ids {
                let Some(c) = p.sequence.clip_mut(*id) else { continue };
                if !c.is_visual() {
                    continue;
                }
                if let Some(k) = anim_in {
                    let d = c.anim_in.map(|a| a.duration).unwrap_or(Time::from_millis(600));
                    c.anim_in = Some(ClipAnimation { kind: k, duration: d.min(c.duration) });
                }
                if let Some(k) = anim_loop {
                    c.anim_loop = Some(
                        c.anim_loop
                            .map_or(LoopAnimation::new(k), |l| LoopAnimation { kind: k, ..l }),
                    );
                }
                any = true;
            }
            if any { Ok(()) } else { Err(edit::EditError::WrongTrackKind) }
        });
        if r.is_none() {
            self.ed.last_error = None;
            self.toasts.info(tr("Animasyon yalnızca görsel kliplere uygulanır"));
        }
    }

    /// Klibin kaynak aralığının ses yüksekliğini ölçüp klip kazancını hedefe (LUFS) ayarlar.
    pub(crate) fn normalize_clip_loudness(&mut self, id: ClipId, target: f32) {
        let Some(c) = self.ed.project.sequence.clip(id).cloned() else { return };
        let Some(aid) = c.asset() else { return };
        let Some(pcm) = self.store.pcm(aid) else {
            self.toasts.info(tr("Ses hazırlanıyor; biraz sonra tekrar deneyin"));
            return;
        };
        let rate = pcm.sample_rate();
        let samples = pcm.samples();
        let a = (c.source_in.min(c.source_out()).to_samples(rate).max(0) as usize * 2)
            .min(samples.len());
        let b = (c.source_in.max(c.source_out()).to_samples(rate).max(0) as usize * 2)
            .min(samples.len());
        let mut meter = regina_audio::loudness::LoudnessMeter::new(rate);
        meter.push(&samples[a..b]);
        let report = meter.report();
        if !report.integrated.is_finite() {
            self.toasts.info(tr("Klipte ölçülebilir ses yok"));
            return;
        }
        let g = regina_audio::loudness::normalization_gain(&report, target as f64, -1.0) as f32;
        let g = g.clamp(-48.0, 24.0);
        self.ed.apply(tr("Klip sesini normalleştir"), |p| {
            for cid in p.sequence.linked_clips(id) {
                if let Some(cm) = p.sequence.clip_mut(cid) {
                    if cm.is_audio() {
                        cm.clip_gain_db = g;
                    }
                }
            }
            Ok(())
        });
        self.toasts.success(format!(
            "{} {:.1} LUFS → {:.0} LUFS ({:+.1} dB)",
            tr("Ses yüksekliği"),
            report.integrated,
            target,
            g
        ));
    }

    // ---- Keyframe panosu ----

    /// Seçili keyframe'leri (yoksa birincil klibin tümünü) panoya kopyalar.
    pub(crate) fn copy_keys(&mut self) -> bool {
        let Some(cid) = self.tl.key_sel.first().map(|k| k.0) else { return false };
        let Some(c) = self.ed.project.sequence.clip(cid) else { return false };
        let sel: Vec<keys::KeySel> =
            self.tl.key_sel.iter().filter(|k| k.0 == cid).map(|k| (k.1.clone(), k.2)).collect();
        let cb = keys::copy_keys(c, &sel, self.ed.frame_duration() / 2);
        if cb.is_empty() {
            return false;
        }
        self.toasts.info(trf("{} keyframe kopyalandı", &[&cb.count()]));
        self.key_clipboard = Some(cb);
        self.clipboard_keys = true;
        true
    }

    /// Kopyalanan keyframe'leri seçili klibe oynatma kafasından itibaren yapıştırır.
    pub(crate) fn paste_keys(&mut self) -> bool {
        if !self.clipboard_keys {
            return false;
        }
        let Some(cb) = self.key_clipboard.clone() else { return false };
        let Some(c) = self.ed.primary_clip() else { return false };
        let (id, at) = (c.id, (self.ed.playhead - c.start).clamp_to(Time::ZERO, c.duration));
        let mut n = 0;
        self.ed.apply(tr("Keyframe yapıştır"), |p| {
            let c = p.sequence.clip_mut(id).ok_or(edit::EditError::ClipNotFound)?;
            n = keys::paste_keys(c, &cb, at);
            Ok(())
        });
        if n == 0 {
            self.toasts.info(tr("Bu klipte eşleşen özellik yok"));
        }
        true
    }

    pub(crate) fn delete_selected_keys(&mut self) {
        let sel = std::mem::take(&mut self.tl.key_sel);
        let tol = self.ed.frame_duration() / 2;
        self.ed.apply(tr("Keyframe sil"), |p| {
            for cid in sel.iter().map(|k| k.0).collect::<std::collections::BTreeSet<_>>() {
                let mine: Vec<keys::KeySel> =
                    sel.iter().filter(|k| k.0 == cid).map(|k| (k.1.clone(), k.2)).collect();
                if let Some(c) = p.sequence.clip_mut(cid) {
                    keys::delete_keys(c, &mine, tol);
                }
            }
            Ok(())
        });
    }

    pub(crate) fn reverse_selected_keys(&mut self) {
        if self.tl.key_sel.len() < 2 {
            self.toasts.info(tr("Ters çevirmek için en az iki keyframe seçin"));
            return;
        }
        let sel = self.tl.key_sel.clone();
        self.ed.apply(tr("Keyframe'leri ters çevir"), |p| {
            for cid in sel.iter().map(|k| k.0).collect::<std::collections::BTreeSet<_>>() {
                let mine: Vec<keys::KeySel> =
                    sel.iter().filter(|k| k.0 == cid).map(|k| (k.1.clone(), k.2)).collect();
                if let Some(c) = p.sequence.clip_mut(cid) {
                    keys::reverse_selected(c, &mine);
                }
            }
            Ok(())
        });
        self.tl.key_sel.clear();
    }

    /// Seçili keyframe'lerin eğrisini / gezici bayrağını değiştirir.
    pub(crate) fn set_selected_key_flags(&mut self, interp: Option<Interp>, roving: Option<bool>) {
        let sel = self.tl.key_sel.clone();
        let tol = self.ed.frame_duration() / 2;
        self.ed.apply(tr("Keyframe eğrisi"), |p| {
            for cid in sel.iter().map(|k| k.0).collect::<std::collections::BTreeSet<_>>() {
                let mine: Vec<keys::KeySel> =
                    sel.iter().filter(|k| k.0 == cid).map(|k| (k.1.clone(), k.2)).collect();
                if let Some(c) = p.sequence.clip_mut(cid) {
                    keys::set_key_flags(c, &mine, tol, interp, roving);
                }
            }
            Ok(())
        });
    }
}
