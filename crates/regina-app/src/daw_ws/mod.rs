//! Çok kanallı ses oturumu (DAW) çalışma alanı (Faz 14).
//!
//! Oturumlar (`regina_seq::Session`) görsel ve ses belgelerinin yanında sekme olarak açılır.
//! Her oturum kendi geçmişini taşır; ses verisi kaynaklarda `Arc` ile paylaşıldığından geri alma
//! anlık görüntüleri ucuzdur. Düzenlemeler `regina_seq::command::SeqCommand` ile (ajan ve komut
//! satırıyla aynı yol) ya da sürükleme gibi sürekli etkileşimlerde doğrudan, birleştirilmiş tek
//! geri alma adımıyla yapılır. Çalma / kayıt `regina_seq::engine` motoruyla, ses cihazında.

pub mod arrange;
pub mod dialogs;
pub mod instrument;
pub mod menus;
pub mod mixer;
pub mod piano;

use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use regina_core::EffectId;
use regina_doc::History;
use regina_seq::command::{Ctx, SeqCommand, apply_all_with, label_for};
use regina_seq::device::Device;
use regina_seq::engine::EngineHandle;
use regina_seq::graph::PluginFactory;
use regina_seq::model::{AutoTarget, Clip, Source, SourceId};
use regina_seq::{ClipId, Session, TrackId, TrackKind};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Uygulamanın eklenti fabrikası (CLAP / VST3).
pub fn plugin_factory() -> &'static PluginFactory {
    &regina_seq::plugins::host_factory
}

/// Açık oturum.
pub struct DawTab {
    pub uid: u64,
    pub session: Session,
    pub history: History<Session>,
    pub path: Option<PathBuf>,
    /// Değişiklik sayacı (motor grafiği bununla yenilenir).
    pub stamp: u64,
    pub view: arrange::ArrangeView,
    pub sel_clips: Vec<ClipId>,
    pub sel_track: Option<TrackId>,
    /// Düzenleme imleci / durmuşken çalma başı (örnek).
    pub cursor: i64,
    /// Zaman seçimi (örnek).
    pub time_sel: Option<(i64, i64)>,
    /// Kanalın altında gösterilen otomasyon şeridi.
    pub lanes: HashMap<TrackId, AutoTarget>,
}

impl DawTab {
    pub fn new(uid: u64, session: Session, path: Option<PathBuf>) -> Self {
        DawTab {
            uid,
            session,
            history: History::with_limit(100),
            path,
            stamp: 1,
            view: Default::default(),
            sel_clips: Vec::new(),
            sel_track: None,
            cursor: 0,
            time_sel: None,
            lanes: HashMap::new(),
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    pub fn title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.session.name.clone());
        if self.is_dirty() { format!("{name} •") } else { name }
    }

    /// Değişiklikten sonra: sayaç ve seçim tutarlılığı.
    pub fn touch(&mut self) {
        self.stamp += 1;
        let s = &self.session;
        self.sel_clips.retain(|c| s.find_clip(*c).is_some());
        if self.sel_track.is_some_and(|t| s.track_index(t).is_none()) {
            self.sel_track = None;
        }
        self.lanes.retain(|t, _| s.track_index(*t).is_some());
    }

    /// Komutları tek geri alma adımı olarak uygular.
    pub fn run(&mut self, cmds: Vec<SeqCommand>) -> Result<Vec<Value>, String> {
        let label = label_for(&cmds);
        self.run_labeled(&label, cmds)
    }

    pub fn run_labeled(
        &mut self,
        label: &str,
        cmds: Vec<SeqCommand>,
    ) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        let ctx = Ctx { plugins: Some(plugin_factory()) };
        let res = self.history.apply(&mut self.session, label, |s| {
            out = apply_all_with(s, &cmds, &ctx)?;
            Ok::<(), regina_seq::command::CommandError>(())
        });
        self.history.seal();
        self.touch();
        res.map(|_| out).map_err(|e| e.message)
    }

    /// Sürekli etkileşim: aynı `key` ile art arda değişiklikler tek adımda birleşir.
    pub fn edit(&mut self, label: &str, key: u64, f: impl FnOnce(&mut Session)) {
        self.history.apply_coalesced(&mut self.session, label, key, f);
        self.touch();
    }

    /// Tek seferlik doğrudan değişiklik (kendi adımı).
    pub fn edit_once(&mut self, label: &str, f: impl FnOnce(&mut Session)) {
        let _ = self.history.apply(&mut self.session, label, |s| {
            f(s);
            Ok::<(), ()>(())
        });
        self.history.seal();
        self.touch();
    }

    pub fn undo(&mut self) -> Option<String> {
        let l = self.history.undo(&mut self.session);
        self.touch();
        l
    }

    pub fn redo(&mut self) -> Option<String> {
        let l = self.history.redo(&mut self.session);
        self.touch();
        l
    }

    /// Seçili kanal (yoksa ilk ses kanalı).
    pub fn target_track(&self) -> Option<usize> {
        self.sel_track
            .and_then(|t| self.session.track_index(t))
            .or_else(|| self.session.tracks.iter().position(|t| t.kind.has_clips()))
    }

    /// Dışa aktarma / döngü için aralık: zaman seçimi, yoksa döngü, yoksa oturum.
    pub fn range(&self) -> (i64, i64) {
        if let Some(r) = self.time_sel.filter(|(a, b)| b > a) {
            return r;
        }
        (0, self.session.end().max(1))
    }
}

/// Açık ses cihazı ve motor.
pub struct DawAudio {
    pub device: Device,
    pub handle: EngineHandle,
    /// Motorun çaldığı oturum sekmesi.
    pub tab: u64,
    /// Motorun çalıştığı oturum hızı.
    pub rate: u32,
    pub with_input: bool,
    /// Açık MIDI girişi (klavye / kontrolcü).
    pub midi_in: Option<regina_seq::midi_io::MidiInput>,
    /// Canlı MIDI'nin son gönderilen hedefi.
    pub midi_target: Option<TrackId>,
}

/// Süren kayıt.
pub struct RecState {
    pub tab: u64,
    /// Durduruldu: toplayıcı iş parçacığı halkaları boşaltsın diye kısa süre beklenir.
    pub stopping: Option<Instant>,
    /// Kaydın başladığı konum (sayım sonrası).
    pub start: i64,
}

/// Panodaki klipler (göreli kanal sırası, klip) ve kaynakları.
#[derive(Clone)]
pub struct ClipBoard {
    pub clips: Vec<(usize, Clip)>,
    pub sources: Vec<Arc<Source>>,
    /// MIDI kliplerinin desenleri.
    pub patterns: Vec<regina_seq::Pattern>,
    /// En erken klibin başlangıcı.
    pub start: i64,
}

/// DAW çalışma alanının uygulama durumu.
pub struct DawWorkspace {
    pub tabs: Vec<DawTab>,
    pub active: Option<usize>,
    pub dialog: Option<dialogs::DawDialog>,
    pub audio: Option<DawAudio>,
    pub show_mixer: bool,
    pub show_inspector: bool,
    /// Çalarken görünüm çalma başını izler.
    pub follow: bool,
    pub clipboard: Option<ClipBoard>,
    /// Taranmış eklentiler (ilk istekte).
    pub plugins: Option<Vec<regina_audio::clap::PluginInfo>>,
    pub export: Option<dialogs::ExportJob>,
    pub recording: Option<RecState>,
    /// Eklenti parametre bilgileri (insert penceresi; ilk açılışta okunur).
    pub plugin_params:
        HashMap<EffectId, Result<(Vec<regina_audio::clap::ParamInfo>, Vec<f64>, u32), String>>,
    /// Ölçer göstergeleri (yavaş düşen tepe).
    pub meters: HashMap<Option<TrackId>, [f32; 2]>,
    /// Alttaki MIDI düzenleyicisi (piyano rulosu / adım sıralayıcı).
    pub editor: Option<piano::Editor>,
    /// Kopyalanan notalar.
    pub note_clip: Vec<regina_seq::Note>,
    /// Desenler paneli (deneysel).
    pub show_patterns: bool,
    next_uid: u64,
}

impl Default for DawWorkspace {
    fn default() -> Self {
        DawWorkspace {
            tabs: Vec::new(),
            active: None,
            dialog: None,
            audio: None,
            show_mixer: true,
            show_inspector: true,
            follow: true,
            clipboard: None,
            plugins: None,
            export: None,
            recording: None,
            plugin_params: HashMap::new(),
            meters: HashMap::new(),
            editor: None,
            note_clip: Vec::new(),
            show_patterns: false,
            next_uid: 1,
        }
    }
}

impl DawWorkspace {
    pub fn tab(&self) -> Option<&DawTab> {
        self.active.and_then(|i| self.tabs.get(i))
    }

    pub fn tab_mut(&mut self) -> Option<&mut DawTab> {
        self.active.and_then(|i| self.tabs.get_mut(i))
    }

    pub fn is_active(&self) -> bool {
        self.tab().is_some()
    }

    pub fn open_session(&mut self, s: Session, path: Option<PathBuf>) -> usize {
        let uid = self.next_uid;
        self.next_uid += 1;
        let mut tab = DawTab::new(uid, s, path);
        tab.history.mark_saved();
        tab.view.request_fit = true;
        self.tabs.push(tab);
        let i = self.tabs.len() - 1;
        self.active = Some(i);
        i
    }

    pub fn close(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let uid = self.tabs[i].uid;
        if self.audio.as_ref().is_some_and(|a| a.tab == uid) {
            self.stop_engine();
        }
        self.tabs.remove(i);
        self.active = match self.active {
            Some(a) if a == i => {
                if self.tabs.is_empty() {
                    None
                } else {
                    Some(i.min(self.tabs.len() - 1))
                }
            }
            Some(a) if a > i => Some(a - 1),
            other => other,
        };
        if self.tabs.is_empty() {
            // Cihaz kapanır (başka uygulamalar kullanabilsin)
            self.audio = None;
        }
    }

    pub fn find_path(&self, path: &Path) -> Option<usize> {
        self.tabs.iter().position(|t| t.path.as_deref() == Some(path))
    }

    pub fn by_uid(&self, uid: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.uid == uid)
    }

    pub fn first_dirty(&self) -> Option<usize> {
        self.tabs.iter().position(|t| t.is_dirty())
    }

    /// Motor bu sekmeyi mi çalıyor.
    pub fn engine_for(&self, uid: u64) -> Option<&DawAudio> {
        self.audio.as_ref().filter(|a| a.tab == uid)
    }

    pub fn is_playing(&self) -> bool {
        self.audio.as_ref().is_some_and(|a| a.handle.is_playing())
    }

    /// Etkin sekmenin çalma başı (çalıyorsa motordan, yoksa imleç).
    pub fn playhead(&self) -> i64 {
        let Some(t) = self.tab() else { return 0 };
        match self.engine_for(t.uid) {
            Some(a) if a.handle.is_playing() => a.handle.position(),
            _ => t.cursor,
        }
    }

    pub fn stop_engine(&mut self) {
        if let Some(a) = &mut self.audio {
            a.handle.stop();
        }
    }
}

/// Bir oturumun motor anahtarı (sekme + değişiklik sayacı).
fn engine_stamp(uid: u64, stamp: u64) -> u64 {
    (uid << 40) ^ stamp
}

/// Oturum dosyası filtreleri.
pub fn session_filters() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![(tr("Regina ses oturumu"), vec!["raudio"])]
}

impl ReginaApp {
    /// Oturum sekmesini etkin yapar (diğer belgeler arkaya geçer).
    pub(crate) fn activate_daw(&mut self, i: Option<usize>) {
        self.daw.active = i;
        if i.is_some() {
            self.img.active = None;
            self.wave.active = None;
            self.dialogs.start_screen = false;
        }
    }

    /// Etkin oturumda komut çalıştırır; hatayı bildirir.
    pub(crate) fn daw_run(&mut self, cmds: Vec<SeqCommand>) -> Option<Vec<Value>> {
        let tab = self.daw.tab_mut()?;
        match tab.run(cmds) {
            Ok(v) => Some(v),
            Err(e) => {
                self.toasts.warn(tr_str(&e));
                None
            }
        }
    }

    pub(crate) fn daw_run1(&mut self, cmd: SeqCommand) {
        let _ = self.daw_run(vec![cmd]);
    }

    pub(crate) fn new_session_dialog(&mut self) {
        self.dialogs.start_screen = false;
        self.daw.dialog = Some(dialogs::DawDialog::new_session());
    }

    /// Yeni oturum: bir ses kanalıyla başlar.
    pub(crate) fn create_session(&mut self, name: &str, rate: u32, bpm: f64, num: u8, den: u8) {
        let mut s = Session::new(name, rate);
        s.tempo = regina_seq::TempoMap::new(bpm, num, den);
        let _ = regina_seq::command::apply_all(
            &mut s,
            &[SeqCommand::AddTrack {
                kind: TrackKind::Audio,
                name: None,
                index: None,
                parent: None,
            }],
        );
        let i = self.daw.open_session(s, None);
        if let Some(t) = self.daw.tabs.get_mut(i) {
            t.sel_track = t.session.tracks.first().map(|t| t.id);
        }
        self.activate_daw(Some(i));
    }

    pub(crate) fn open_session_dialog(&mut self) {
        let mut dlg = crate::fsdialog::FileDialog::new().set_title(tr("Oturum aç"));
        for (name, exts) in session_filters() {
            dlg = dlg.add_filter(name, &exts);
        }
        if let Some(d) = &self.prefs.last_import_dir {
            dlg = dlg.set_directory(d);
        }
        if let Some(p) = dlg.pick_file() {
            self.open_session_path(&p);
        }
    }

    /// Oturum dosyasını açar (zaten açıksa o sekmeye geçer).
    pub(crate) fn open_session_path(&mut self, path: &Path) -> bool {
        if let Some(i) = self.daw.find_path(path) {
            self.activate_daw(Some(i));
            return true;
        }
        match regina_seq::file::open(path) {
            Ok(s) => {
                let i = self.daw.open_session(s, Some(path.to_path_buf()));
                self.activate_daw(Some(i));
                if let Some(d) = path.parent() {
                    self.prefs.last_import_dir = Some(d.to_path_buf());
                }
                self.prefs.add_recent_audio(path);
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {}", tr("Oturum açılamadı"), tr_str(&e)));
                false
            }
        }
    }

    /// Etkin oturumu kaydeder.
    pub(crate) fn save_session(&mut self, save_as: bool) -> bool {
        let Some(tab) = self.daw.tab() else { return false };
        let target = if save_as || tab.path.is_none() {
            let dlg = crate::fsdialog::FileDialog::new()
                .set_title(tr("Oturumu kaydet"))
                .set_file_name(format!(
                    "{}.raudio",
                    regina_wave::file::safe_name(&tab.session.name)
                ))
                .add_filter(tr("Regina ses oturumu"), &["raudio"]);
            match dlg.save_file() {
                Some(p) => p,
                None => return false,
            }
        } else {
            tab.path.clone().unwrap_or_default()
        };
        self.save_session_to(&target)
    }

    pub(crate) fn save_session_to(&mut self, path: &Path) -> bool {
        let Some(tab) = self.daw.tab_mut() else { return false };
        let path =
            if path.extension().is_none() { path.with_extension("raudio") } else { path.into() };
        match regina_seq::file::save(&tab.session, &path) {
            Ok(()) => {
                tab.path = Some(path.clone());
                tab.history.mark_saved();
                self.prefs.add_recent_audio(&path);
                self.toasts.success(tr("Oturum kaydedildi"));
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Kaydedilemedi")));
                false
            }
        }
    }

    pub(crate) fn close_session(&mut self, i: usize) {
        if self.daw.tabs.get(i).is_some_and(|t| t.is_dirty()) {
            self.activate_daw(Some(i));
            self.daw.dialog = Some(dialogs::DawDialog::ConfirmClose { index: i, quit: false });
        } else {
            self.daw.close(i);
        }
    }

    /// Ses dosyalarını oturuma aktarır (seçili kanala, imleçten; kanal yoksa yeni kanallar).
    pub(crate) fn daw_import_dialog(&mut self) {
        let mut dlg = crate::fsdialog::FileDialog::new().set_title(tr("Ses içe aktar"));
        for (name, exts) in crate::wave_ws::open_filters() {
            dlg = dlg.add_filter(name, &exts);
        }
        if let Some(d) = &self.prefs.last_import_dir {
            dlg = dlg.set_directory(d);
        }
        if let Some(paths) = dlg.pick_files() {
            if let Some(d) = paths.first().and_then(|p| p.parent()) {
                self.prefs.last_import_dir = Some(d.to_path_buf());
            }
            self.daw_import(paths, None, None);
        }
    }

    /// Dosyaları içe aktarır: `track` verilirse ilk dosya o kanala, sonrakiler yeni kanallara.
    pub(crate) fn daw_import(
        &mut self,
        paths: Vec<PathBuf>,
        track: Option<TrackId>,
        at: Option<i64>,
    ) {
        let Some(tab) = self.daw.tab() else { return };
        let at = at.unwrap_or(tab.cursor);
        let mut track = track.or_else(|| {
            tab.target_track()
                .filter(|i| tab.session.tracks[*i].clips.is_empty())
                .map(|i| tab.session.tracks[i].id)
        });
        let mut cmds = Vec::new();
        for p in paths {
            if regina_seq::file::is_session(&p) {
                self.toasts.warn(tr("Oturum dosyası başka bir oturuma aktarılamaz"));
                continue;
            }
            cmds.push(SeqCommand::ImportAudio {
                path: p.display().to_string(),
                track: track.take().map(|t| t.to_string()),
                at: Some(regina_seq::command::Pos::Sample { sample: at }),
                name: None,
            });
        }
        if cmds.is_empty() {
            return;
        }
        if let Some(out) = self.daw_run(cmds)
            && let Some(t) = self.daw.tab_mut()
        {
            t.sel_clips = out
                .iter()
                .filter_map(|v| v["clip"].as_str())
                .filter_map(|c| t.session.resolve_clip(c))
                .map(|(ti, ci)| t.session.tracks[ti].clips[ci].id)
                .collect();
            t.view.request_fit =
                t.session.tracks.iter().map(|t| t.clips.len()).sum::<usize>() == t.sel_clips.len();
        }
    }

    // --- Motor ---

    /// Cihazı (gerekirse girişle) açar; başarısızsa bildirir.
    pub(crate) fn daw_ensure_audio(&mut self, need_input: bool) -> bool {
        let Some(tab) = self.daw.tab() else { return false };
        let (uid, rate) = (tab.uid, tab.session.sample_rate);
        if let Some(a) = &self.daw.audio
            && a.rate == rate
            && (a.with_input || !need_input)
        {
            if a.tab != uid {
                self.daw.stop_engine();
                if let Some(a) = &mut self.daw.audio {
                    a.tab = uid;
                }
            }
            return true;
        }
        if cfg!(test) {
            return false;
        }
        // Eski cihaz önce kapanmalı (aynı cihaz iki kez açılmasın)
        self.daw.audio = None;
        let mut cfg = self.prefs.daw_audio.clone();
        cfg.use_input |= need_input;
        match regina_seq::device::open(&cfg, rate) {
            Ok((device, handle)) => {
                let with_input = device.in_channels > 0;
                if need_input && !with_input {
                    self.toasts.warn(tr("Giriş cihazı açılamadı; kayıt yapılamaz"));
                }
                let midi_in = match cfg.midi_input.as_deref().filter(|n| !n.is_empty()) {
                    Some(name) => match regina_seq::midi_io::open(name, handle.midi_tx.clone()) {
                        Ok(m) => Some(m),
                        Err(e) => {
                            self.toasts.warn(format!("{}: {e}", tr("MIDI girişi açılamadı")));
                            None
                        }
                    },
                    None => None,
                };
                self.daw.audio = Some(DawAudio {
                    device,
                    handle,
                    tab: uid,
                    rate,
                    with_input,
                    midi_in,
                    midi_target: None,
                });
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Ses cihazı açılamadı")));
                false
            }
        }
    }

    /// Her kare: motoru oturumla eşitler, kaydı ve dışa aktarmayı izler.
    pub(crate) fn daw_tick(&mut self, ctx: &egui::Context) {
        self.poll_daw_export(ctx);
        if let Some(rec) = &self.daw.recording
            && let Some(t0) = rec.stopping
            && t0.elapsed().as_millis() > 150
        {
            self.daw_finish_recording();
        }
        let Some(uid) = self.daw.audio.as_ref().map(|a| a.tab) else { return };
        let idx = self.daw.by_uid(uid);
        let Some(a) = self.daw.audio.as_mut() else { return };
        let Some(i) = idx else {
            a.handle.stop();
            return;
        };
        let tab = &self.daw.tabs[i];
        a.handle.update(&tab.session, engine_stamp(tab.uid, tab.stamp), Some(plugin_factory()));
        a.handle.collect();
        // Canlı MIDI: düzenlenen klibin kanalı, yoksa seçili enstrüman kanalı
        let want =
            self.daw.editor.as_ref().and_then(|e| piano::editor_track(&tab.session, e)).or_else(
                || {
                    tab.sel_track.filter(|id| {
                        tab.session.track(*id).is_some_and(|t| t.kind == TrackKind::Instrument)
                    })
                },
            );
        if a.midi_target != want {
            a.handle.set_midi_target(want);
            a.midi_target = want;
        }
        if a.handle.is_playing() {
            ctx.request_repaint();
        } else if self.daw.recording.as_ref().is_some_and(|r| r.stopping.is_none()) {
            // Motor kendiliğinden durdu (ör. cihaz hatası)
            if let Some(r) = &mut self.daw.recording {
                r.stopping = Some(Instant::now());
            }
        }
    }

    pub(crate) fn daw_toggle_play(&mut self) {
        if self.daw.is_playing() {
            self.daw_stop();
        } else {
            self.daw_play();
        }
    }

    pub(crate) fn daw_play(&mut self) {
        let need_input = self.daw.tab().is_some_and(|t| t.session.tracks.iter().any(|x| x.arm))
            && self.prefs.daw_audio.use_input;
        if !self.daw_ensure_audio(need_input) {
            return;
        }
        // Diğer çıkışlar susar
        self.wave.player.stop();
        if self.playback.is_playing() {
            self.toggle_play();
        }
        let Some(tab) = self.daw.tab() else { return };
        let (uid, stamp, from) = (tab.uid, tab.stamp, tab.cursor);
        let Some(a) = self.daw.audio.as_mut() else { return };
        let tab = &self.daw.tabs[self.daw.active.unwrap_or(0)];
        a.handle.update(&tab.session, engine_stamp(uid, stamp), Some(plugin_factory()));
        a.handle.locate(from);
        a.handle.play();
    }

    pub(crate) fn daw_stop(&mut self) {
        let Some(a) = self.daw.audio.as_mut() else { return };
        let was = a.handle.is_playing();
        a.handle.stop();
        let pos = a.handle.position();
        let uid = a.tab;
        if self.daw.recording.as_ref().is_some_and(|r| r.stopping.is_none()) {
            if let Some(r) = &mut self.daw.recording {
                r.stopping = Some(Instant::now());
            }
        }
        if was && let Some(i) = self.daw.by_uid(uid) {
            self.daw.tabs[i].cursor = pos;
        }
    }

    /// Çalma başını taşır (çalarken motor da atlar).
    pub(crate) fn daw_locate(&mut self, pos: i64) {
        let pos = pos.max(0);
        let Some(tab) = self.daw.tab_mut() else { return };
        tab.cursor = pos;
        let uid = tab.uid;
        if let Some(a) = self.daw.audio.as_mut().filter(|a| a.tab == uid) {
            a.handle.locate(pos);
        }
    }

    pub(crate) fn daw_toggle_record(&mut self) {
        if self.daw.recording.as_ref().is_some_and(|r| r.stopping.is_none()) {
            self.daw_stop();
            return;
        }
        let Some(tab) = self.daw.tab() else { return };
        let armed = |k: TrackKind| tab.session.tracks.iter().any(|t| t.arm && t.kind == k);
        let (audio, midi) = (armed(TrackKind::Audio), armed(TrackKind::Instrument));
        if !audio && !midi {
            self.toasts.info(tr("Önce bir kanalı kayda hazırlayın (Shift+R)"));
            return;
        }
        if !self.daw_ensure_audio(audio) {
            return;
        }
        if audio && !self.daw.audio.as_ref().is_some_and(|a| a.with_input) {
            if !midi {
                self.toasts.error(tr("Giriş cihazı yok; kayıt yapılamaz"));
                return;
            }
            self.toasts.warn(tr("Giriş cihazı yok; yalnız MIDI kaydedilecek"));
        }
        self.daw_stop();
        let Some(tab) = self.daw.tab() else { return };
        let (uid, stamp, at) = (tab.uid, tab.stamp, tab.cursor);
        // Sayım: kayıttan önce metronomla ölçüler
        let s = &tab.session;
        let bars = s.count_in.min(8) as f64;
        let pre = if bars > 0.0 {
            let b = s.tempo.beat_at_samples(at, s.sample_rate);
            let q = s.tempo.at_beat(b).quarters_per_bar();
            let secs = bars * q * 60.0 / s.tempo.bpm_at_beat(b).max(1.0);
            (secs * s.sample_rate as f64).round() as i64
        } else {
            0
        };
        self.daw.recording = Some(RecState { tab: uid, stopping: None, start: at });
        if pre > 0 {
            self.wave.player.stop();
            if self.playback.is_playing() {
                self.toggle_play();
            }
            let Some(i) = self.daw.active else { return };
            let Some(a) = self.daw.audio.as_mut() else { return };
            let tab = &self.daw.tabs[i];
            a.handle.update(&tab.session, engine_stamp(uid, stamp), Some(plugin_factory()));
            a.handle.record_from(at - pre, at);
        } else {
            if let Some(a) = self.daw.audio.as_mut() {
                a.handle.record(true);
            }
            self.daw_play();
        }
    }

    /// Kaydı oturuma ekler (gecikme telafisiyle).
    fn daw_finish_recording(&mut self) {
        let Some(rec) = self.daw.recording.take() else { return };
        let Some(a) = self.daw.audio.as_mut() else { return };
        a.handle.record(false);
        let mut takes = a.handle.take_recording();
        let midi = a.handle.take_midi();
        let armed_midi = a.handle.armed_midi.clone();
        let armed = a.handle.armed.clone();
        let ch = a.handle.in_channels.max(1);
        let lat = a.handle.latency() as i64;
        let Some(i) = self.daw.by_uid(rec.tab) else { return };
        // Duyulan çıkış grafiğin gecikmesi kadar geride: kayıt o kadar öne alınır
        for t in &mut takes {
            t.start -= lat;
            if t.start < 0 {
                let cut = ((-t.start) as usize * ch).min(t.data.len());
                t.data.drain(..cut);
                t.start = 0;
            }
        }
        takes.retain(|t| t.data.len() >= ch);
        let tab = &mut self.daw.tabs[i];
        let mut ids = Vec::new();
        if !takes.is_empty() && !armed.is_empty() {
            let _ = tab.history.apply(&mut tab.session, "Kayıt", |s| {
                ids = regina_seq::command::add_recording(s, &armed, &takes, ch);
                Ok::<(), ()>(())
            });
            tab.history.seal();
            let secs: f64 = takes.iter().map(|t| (t.data.len() / ch) as f64).sum::<f64>()
                / tab.session.sample_rate as f64;
            self.toasts.success(format!("{} {:.1} {}", tr("Kaydedildi:"), secs, tr("sn")));
        }
        if !midi.is_empty() && !armed_midi.is_empty() {
            let lr = if tab.session.loop_on { tab.session.loop_range } else { None };
            let mut new = Vec::new();
            let _ = tab.history.apply(&mut tab.session, "MIDI kaydı", |s| {
                new = regina_seq::music::add_midi_recording(s, &armed_midi, &midi, rec.start, lr);
                Ok::<(), ()>(())
            });
            tab.history.seal();
            if !new.is_empty() {
                self.toasts.success(format!("{} {}", tr("MIDI kaydedildi:"), new.len()));
            }
            ids.extend(new);
        }
        let tab = &mut self.daw.tabs[i];
        tab.touch();
        if !ids.is_empty() {
            tab.sel_clips = ids;
        }
    }

    // --- Pano ---

    pub(crate) fn daw_copy(&mut self, cut: bool) {
        let Some(tab) = self.daw.tab() else { return };
        let s = &tab.session;
        let mut items: Vec<(usize, Clip)> = tab
            .sel_clips
            .iter()
            .filter_map(|id| s.find_clip(*id))
            .map(|(ti, ci)| (ti, s.tracks[ti].clips[ci].clone()))
            .collect();
        if items.is_empty() {
            return;
        }
        let first_track = items.iter().map(|(t, _)| *t).min().unwrap_or(0);
        let start = items.iter().map(|(_, c)| c.start).min().unwrap_or(0);
        let mut sources: Vec<Arc<Source>> = Vec::new();
        let mut patterns: Vec<regina_seq::Pattern> = Vec::new();
        for (t, c) in &mut items {
            *t -= first_track;
            if let Some(src) = s.sources.get(c.source)
                && !sources.iter().any(|x| x.id == src.id)
            {
                sources.push(src.clone());
            }
            if let Some(p) = c.pattern.and_then(|id| s.pattern(id))
                && !patterns.iter().any(|x| x.id == p.id)
            {
                patterns.push(p.clone());
            }
        }
        let ids: Vec<String> = items.iter().map(|(_, c)| c.id.to_string()).collect();
        self.daw.clipboard = Some(ClipBoard { clips: items, sources, patterns, start });
        if cut {
            self.daw_run1(SeqCommand::DeleteClips { clips: ids });
        }
    }

    /// Yapıştır: seçili kanaldan başlayarak imlece.
    pub(crate) fn daw_paste(&mut self) {
        let Some(cb) = self.daw.clipboard.clone() else {
            self.toasts.info(tr("Pano boş"));
            return;
        };
        let Some(tab) = self.daw.tab_mut() else { return };
        let base = tab.target_track().unwrap_or(0);
        let at = tab.cursor;
        let audio_tracks: Vec<usize> = tab
            .session
            .tracks
            .iter()
            .enumerate()
            .filter(|(i, t)| *i >= base && t.kind.has_clips())
            .map(|(i, _)| i)
            .collect();
        if audio_tracks.is_empty() {
            return;
        }
        let mut new_ids = Vec::new();
        tab.edit_once("Yapıştır", |s| {
            for src in &cb.sources {
                s.sources.0.entry(src.id).or_insert_with(|| src.clone());
            }
            for p in &cb.patterns {
                if s.pattern(p.id).is_none() {
                    s.patterns.push(p.clone());
                }
            }
            for (rel, c) in &cb.clips {
                // MIDI klibi enstrüman kanalına, ses klibi ses kanalına
                let want = if c.is_midi() { TrackKind::Instrument } else { TrackKind::Audio };
                let from = (*rel).min(audio_tracks.len() - 1);
                let Some(ti) = audio_tracks[from..]
                    .iter()
                    .chain(audio_tracks[..from].iter())
                    .copied()
                    .find(|t| s.tracks[*t].kind == want)
                else {
                    continue;
                };
                let mut n = c.clone();
                n.id = ClipId::new();
                n.start = at + (c.start - cb.start);
                n.take = None;
                new_ids.push(n.id);
                s.tracks[ti].clips.push(n);
                s.tracks[ti].sort_clips();
            }
        });
        tab.sel_clips = new_ids;
    }

    /// Seçili klipleri çalma başından böler (seçim yoksa seçili kanalda / her yerde).
    pub(crate) fn daw_split(&mut self) {
        let at = self.daw.playhead();
        let Some(tab) = self.daw.tab() else { return };
        let clips: Option<Vec<String>> = if tab.sel_clips.is_empty() {
            None
        } else {
            Some(tab.sel_clips.iter().map(|c| c.to_string()).collect())
        };
        self.daw_run1(SeqCommand::SplitClips {
            at: regina_seq::command::Pos::Sample { sample: at },
            clips,
            track: None,
        });
    }

    pub(crate) fn daw_delete(&mut self) {
        let Some(tab) = self.daw.tab() else { return };
        if tab.sel_clips.is_empty() {
            return;
        }
        let clips = tab.sel_clips.iter().map(|c| c.to_string()).collect();
        self.daw_run1(SeqCommand::DeleteClips { clips });
    }

    pub(crate) fn daw_duplicate(&mut self) {
        let Some(tab) = self.daw.tab() else { return };
        if tab.sel_clips.is_empty() {
            return;
        }
        let clips = tab.sel_clips.iter().map(|c| c.to_string()).collect();
        if let Some(out) = self.daw_run(vec![SeqCommand::DuplicateClips { clips, by: None }])
            && let Some(t) = self.daw.tab_mut()
        {
            t.sel_clips = out[0]["clips"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str())
                        .filter_map(|c| t.session.resolve_clip(c))
                        .map(|(ti, ci)| t.session.tracks[ti].clips[ci].id)
                        .collect()
                })
                .unwrap_or_default();
        }
    }

    pub(crate) fn daw_undo(&mut self) {
        if let Some(t) = self.daw.tab_mut()
            && let Some(l) = t.undo()
        {
            let msg = format!("{} {}", tr("Geri alındı:"), tr_str(&l));
            self.toasts.info(msg);
        }
    }

    pub(crate) fn daw_redo(&mut self) {
        if let Some(t) = self.daw.tab_mut()
            && let Some(l) = t.redo()
        {
            let msg = format!("{} {}", tr("Yinelendi:"), tr_str(&l));
            self.toasts.info(msg);
        }
    }

    pub(crate) fn daw_add_track(&mut self, kind: TrackKind) {
        let index = self
            .daw
            .tab()
            .and_then(|t| t.sel_track.and_then(|id| t.session.track_index(id)))
            .map(|i| i + 1);
        if let Some(out) =
            self.daw_run(vec![SeqCommand::AddTrack { kind, name: None, index, parent: None }])
            && let Some(t) = self.daw.tab_mut()
            && let Some(id) = out[0]["track"].as_str()
            && let Some(regina_seq::model::TrackRef::Track(i)) = t.session.resolve(id)
        {
            t.sel_track = Some(t.session.tracks[i].id);
        }
    }

    pub(crate) fn daw_import_midi_dialog(&mut self) {
        let mut dlg = crate::fsdialog::FileDialog::new()
            .set_title(tr("MIDI dosyası içe aktar"))
            .add_filter(tr("MIDI dosyası"), &["mid", "midi"]);
        if let Some(d) = &self.prefs.last_import_dir {
            dlg = dlg.set_directory(d);
        }
        if let Some(p) = dlg.pick_file() {
            if let Some(d) = p.parent() {
                self.prefs.last_import_dir = Some(d.to_path_buf());
            }
            self.daw_import_midi(&p, None);
        }
    }

    /// MIDI dosyasını içe aktarır (konum verilmezse imleçten).
    pub(crate) fn daw_import_midi(&mut self, path: &Path, at: Option<i64>) {
        let Some(tab) = self.daw.tab() else { return };
        let at = at.unwrap_or(tab.cursor);
        let empty = tab.session.tracks.iter().all(|t| t.clips.is_empty());
        if let Some(out) = self.daw_run(vec![SeqCommand::ImportMidi {
            path: path.display().to_string(),
            at: Some(regina_seq::command::Pos::Sample { sample: at }),
            tempo: empty,
            track: None,
        }]) && let Some(t) = self.daw.tab_mut()
        {
            t.view.request_fit = empty;
            let n = out[0]["parts"].as_array().map(|a| a.len()).unwrap_or(0);
            self.toasts.success(format!("{} {n}", tr("MIDI içe aktarıldı; kanal:")));
        }
    }

    pub(crate) fn daw_export_midi_dialog(&mut self) {
        let Some(tab) = self.daw.tab() else { return };
        let bytes = match regina_seq::music::export_smf(&tab.session, None) {
            Ok(b) => b,
            Err(e) => {
                self.toasts.warn(tr_str(&e));
                return;
            }
        };
        let dlg = crate::fsdialog::FileDialog::new()
            .set_title(tr("MIDI olarak dışa aktar"))
            .set_file_name(format!("{}.mid", regina_wave::file::safe_name(&tab.session.name)))
            .add_filter(tr("MIDI dosyası"), &["mid"]);
        if let Some(p) = dlg.save_file() {
            let p = if p.extension().is_none() { p.with_extension("mid") } else { p };
            match std::fs::write(&p, bytes) {
                Ok(()) => self.toasts.success(tr("MIDI dosyası kaydedildi")),
                Err(e) => self.toasts.error(format!("{}: {e}", tr("Kaydedilemedi"))),
            }
        }
    }

    /// Enstrüman kanalına bir ölçülük boş MIDI klibi ekler ve düzenleyicide açar.
    pub(crate) fn daw_new_midi_clip(&mut self, track: TrackId, at: i64) {
        let Some(out) = self.daw_run(vec![SeqCommand::AddMidiClip {
            track: track.to_string(),
            at: regina_seq::command::Pos::Sample { sample: at },
            length: None,
            name: None,
            pattern: None,
            loop_beats: None,
            notes: Vec::new(),
        }]) else {
            return;
        };
        let clip = out[0]["clip"].as_str().and_then(|c| {
            let t = self.daw.tab()?;
            let (ti, ci) = t.session.resolve_clip(c)?;
            Some(t.session.tracks[ti].clips[ci].id)
        });
        if let Some(c) = clip {
            self.open_editor(c);
        }
    }

    /// Seçili enstrüman kanalına (yoksa ilk enstrüman kanalına, o da yoksa yeni kanala) çalma
    /// başında MIDI klibi.
    pub(crate) fn daw_add_midi_here(&mut self) {
        let Some(tab) = self.daw.tab() else { return };
        let at = tab.cursor;
        let s = &tab.session;
        let track = tab
            .sel_track
            .filter(|id| s.track(*id).is_some_and(|t| t.kind == TrackKind::Instrument))
            .or_else(|| s.tracks.iter().find(|t| t.kind == TrackKind::Instrument).map(|t| t.id));
        let track = match track {
            Some(t) => t,
            None => {
                self.daw_add_track(TrackKind::Instrument);
                match self.daw.tab().and_then(|t| t.sel_track) {
                    Some(t) => t,
                    None => return,
                }
            }
        };
        self.daw_new_midi_clip(track, at);
    }

    /// Eklenti listesi (ilk istekte taranır).
    pub(crate) fn daw_plugins(&mut self) -> &[regina_audio::clap::PluginInfo] {
        if self.daw.plugins.is_none() {
            self.daw.plugins =
                Some(if cfg!(test) { Vec::new() } else { regina_seq::plugins::scan_all() });
        }
        self.daw.plugins.as_deref().unwrap_or_default()
    }

    /// Kaynağın kullanılıp kullanılmadığı (tanı).
    #[allow(dead_code)]
    pub(crate) fn daw_source_used(&self, id: SourceId) -> bool {
        self.daw.tab().is_some_and(|t| {
            t.session.tracks.iter().any(|tr| tr.clips.iter().any(|c| c.source == id))
        })
    }
}
