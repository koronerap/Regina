//! Profesyonel kurgu komutları: sekanslar, iç içe sekans, multicam, eşleşen kare.

use crate::app::ReginaApp;
use crate::i18n::tr;
use regina_core::seq;
use regina_core::*;
use regina_media::audio::PcmFile;

/// Senkronlama için genlik zarfı örnek hızı (Hz).
const ENV_RATE: f64 = 100.0;
/// Senkronlamada incelenen en uzun süre (sn).
const SYNC_WINDOW_SECS: f64 = 90.0;

/// PCM'den 100 Hz ortalama mutlak genlik zarfı.
pub fn envelope(pcm: &PcmFile, max_secs: f64) -> Vec<f32> {
    let rate = pcm.sample_rate() as f64;
    let s = pcm.samples();
    let frames = (s.len() / 2).min((max_secs * rate) as usize);
    let win = (rate / ENV_RATE).max(1.0) as usize;
    (0..frames / win)
        .map(|i| {
            let a = i * win;
            let sum: f32 = (a..a + win).map(|f| (s[f * 2].abs() + s[f * 2 + 1].abs()) * 0.5).sum();
            sum / win as f32
        })
        .collect()
}

impl ReginaApp {
    /// Seçili klipleri yeni bir sekansa taşır.
    pub(crate) fn nest_selection(&mut self) {
        let ids = self.ed.selection.clone();
        if ids.is_empty() {
            self.toasts.warn(tr("Önce klip seçin"));
            return;
        }
        let name = seq::unique_sequence_name(&self.ed.project, tr("İç içe sekans"));
        if let Some((_, nested)) =
            self.ed.apply(tr("İç içe sekans yap"), |p| seq::nest_clips(p, &ids, name.clone()))
        {
            self.ed.selection = nested;
        }
    }

    /// Yeni boş sekans oluşturur ve ona geçer.
    pub(crate) fn new_sequence(&mut self) {
        let name = seq::unique_sequence_name(&self.ed.project, tr("Sekans"));
        let id = self.ed.apply(tr("Yeni sekans"), |p| Ok(seq::new_sequence(p, name.clone())));
        if let Some(id) = id {
            self.switch_to_sequence(id);
        }
    }

    /// Etkin sekansı değiştirir (geri alınabilir değildir; görünüm değişikliğidir).
    pub(crate) fn switch_to_sequence(&mut self, id: SequenceId) {
        if self.ed.project.sequence.id == id {
            return;
        }
        if self.playback.is_playing() {
            self.toggle_play();
        }
        // Sekans başına oynatma kafasını hatırla
        let cur = self.ed.project.sequence.id;
        self.seq_playheads.insert(cur, self.ed.playhead);
        if self.ed.project.switch_sequence(id) {
            self.ed.selection.clear();
            self.ed.selected_transition = None;
            self.ed.in_point = None;
            self.ed.out_point = None;
            self.ed.touch();
            let t = self.seq_playheads.get(&id).copied().unwrap_or(Time::ZERO);
            self.seek(t, false);
            self.tl.request_fit = true;
        }
    }

    pub(crate) fn delete_sequence(&mut self, id: SequenceId) {
        self.ed.apply(tr("Sekansı sil"), |p| seq::delete_sequence(p, id));
    }

    /// İç içe klibin sekansını açar.
    pub(crate) fn open_nested(&mut self, clip: ClipId) {
        let Some(c) = self.ed.project.sequence.clip(clip) else { return };
        let Some(sid) = c.nested() else { return };
        let inner_t = c.source_time_at(self.ed.playhead.clamp_to(c.start, c.end() - Time(1)));
        self.switch_to_sequence(sid);
        self.seek(inner_t, false);
    }

    /// Oynatma kafasındaki (veya seçili) klibin kaynağını aynı karede kaynak monitöründe açar.
    pub(crate) fn match_frame(&mut self) {
        let t = self.ed.playhead;
        let seq = &self.ed.project.sequence;
        let selected = self
            .ed
            .selection
            .iter()
            .filter_map(|id| seq.clip(*id))
            .find(|c| c.contains(t) && c.asset().is_some())
            .cloned();
        let clip = selected.or_else(|| {
            seq.video_tracks
                .iter()
                .rev()
                .chain(seq.audio_tracks.iter())
                .filter_map(|tr| tr.clip_at(t))
                .find(|c| c.asset().is_some())
                .cloned()
        });
        let Some(c) = clip else {
            self.toasts.warn(tr("Oynatma kafasında medya klibi yok"));
            return;
        };
        let Some(aid) = c.asset() else { return };
        let st = c.source_time_at(t);
        self.open_in_source(aid);
        self.source.playhead = st;
    }

    /// Multicam klibinde oynatma kafasından itibaren açıyı değiştirir (canlı kesme).
    pub(crate) fn switch_angle_at_playhead(&mut self, angle: usize) {
        let t = self.ed.playhead;
        let seq = &self.ed.project.sequence;
        let target = seq
            .video_tracks
            .iter()
            .filter_map(|tr| tr.clip_at(t))
            .find(|c| matches!(c.source, ClipSource::Nested { angle: Some(_), .. }))
            .map(|c| c.id);
        let Some(id) = target else { return };
        let fps = self.ed.fps();
        let at = fps.snap_round(t);
        if let Some(new_id) = self.ed.apply(&format!("{} {}", tr("Açı"), angle + 1), |p| {
            seq::switch_angle(p, id, at, angle)
        }) {
            self.ed.select_only(new_id);
        }
    }

    /// Seçili varlıklardan multicam sekansı oluşturur (ses dalga formuyla senkronlar).
    pub(crate) fn create_multicam(&mut self, assets: &[AssetId], sync_audio: bool) {
        let list: Vec<AssetId> = assets
            .iter()
            .copied()
            .filter(|a| self.ed.project.asset(*a).is_some_and(|x| x.has_video()))
            .collect();
        if list.len() < 2 {
            self.toasts.warn(tr("Multicam için en az iki video seçin"));
            return;
        }
        let mut offsets = vec![0.0f64; list.len()];
        if sync_audio {
            let envs: Option<Vec<Vec<f32>>> = list
                .iter()
                .map(|a| self.store.pcm(*a).map(|p| envelope(&p, SYNC_WINDOW_SECS)))
                .collect();
            match envs {
                Some(envs) if envs.iter().all(|e| e.len() > 50) => {
                    offsets = seq::sync_offsets(&envs, ENV_RATE, 20.0);
                }
                _ => self.toasts.warn(tr("Ses henüz hazır değil; açılar başlangıçtan hizalandı")),
            }
        }
        let angles: Vec<(AssetId, Time)> =
            list.iter().zip(offsets.iter()).map(|(a, o)| (*a, Time::from_seconds(*o))).collect();
        let Some(v) = self.ed.project.sequence.video_tracks.first().map(|t| t.id) else { return };
        let a = self.ed.project.sequence.audio_tracks.first().map(|t| t.id);
        let name = seq::unique_sequence_name(&self.ed.project, "Multicam");
        let at = self.ed.playhead;
        if let Some((_, ids)) = self.ed.apply(tr("Multicam oluştur"), |p| {
            seq::create_multicam(p, &angles, name.clone(), v, a, at)
        }) {
            self.ed.selection = ids;
            self.toasts.success(tr("Multicam oluşturuldu: 1–9 tuşlarıyla açı değiştirin"));
        }
    }

    /// Sekans sekmeleri (timeline araç çubuğunun solunda, aynı satırda — Ö10).
    pub(crate) fn sequence_bar(&mut self, ui: &mut egui::Ui) {
        let active = self.ed.project.sequence.id;
        let list: Vec<(SequenceId, String)> =
            self.ed.project.all_sequences().map(|s| (s.id, s.name.clone())).collect();
        let mut switch = None;
        let mut delete = None;
        let mut rename: Option<(SequenceId, String)> = None;
        {
            for (id, name) in &list {
                let resp = ui.selectable_label(
                    *id == active,
                    crate::icons::label(crate::icons::SEQUENCE, name),
                );
                if resp.clicked() {
                    switch = Some(*id);
                }
                let id = *id;
                let mut n = name.clone();
                resp.context_menu(|ui| {
                    ui.label(tr("Ad"));
                    if ui.text_edit_singleline(&mut n).changed() {
                        rename = Some((id, n.clone()));
                    }
                    if id != active && ui.button(tr("Timeline'a ekle")).clicked() {
                        self.pending_sequence_place = Some(id);
                        ui.close();
                    }
                    if id != active && ui.button(tr("Sekansı sil")).clicked() {
                        delete = Some(id);
                        ui.close();
                    }
                });
            }
            if crate::widgets::icon_small(ui, crate::icons::PLUS, tr("Yeni sekans")).clicked() {
                self.new_sequence();
            }
        }
        if let Some(id) = switch {
            self.switch_to_sequence(id);
        }
        if let Some((id, n)) = rename {
            self.ed.apply_coalesced(
                tr("Sekansı yeniden adlandır"),
                id.as_u64() ^ 0x0053_4551,
                |p| {
                    if p.sequence.id == id {
                        p.sequence.name = n.clone();
                    } else if let Some(s) = p.sequences.iter_mut().find(|s| s.id == id) {
                        s.name = n.clone();
                    }
                },
            );
        }
        if let Some(id) = delete {
            self.delete_sequence(id);
        }
        if let Some(id) = self.pending_sequence_place.take() {
            self.place_sequence_at(id, self.ed.playhead, None);
        }
    }

    /// Bir sekansı iç içe klip olarak yerleştirir.
    pub(crate) fn place_sequence_at(
        &mut self,
        id: SequenceId,
        t: Time,
        row: Option<(TrackKind, usize)>,
    ) {
        let seq_ = &self.ed.project.sequence;
        let vi = match row {
            Some((TrackKind::Video, i)) => i,
            _ => 0,
        };
        let v = seq_.video_tracks.get(vi).map(|t| t.id);
        let a = seq_.audio_tracks.first().map(|t| t.id);
        if let Some(ids) =
            self.ed.apply(tr("Sekansı yerleştir"), |p| seq::place_sequence(p, id, v, a, t))
        {
            self.ed.selection = ids;
        }
    }
}
