//! Ses kipinin menü çubuğu, klavye kısayolları ve küçük düzenleme yardımcıları.

use super::dialogs::{OpKind, WaveDialog};
use super::{ViewMode, WaveTool};
use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::icons;
use crate::widgets::{MenuItem as Mi, submenu};
use egui::{Key, Modifiers, Ui};
use regina_core::AudioEffectKind;
use regina_wave::command::WaveCommand;
use serde_json::{Value, json};

impl ReginaApp {
    pub(crate) fn wave_menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr("Dosya"), |ui| self.wave_file_menu(ui));
            ui.menu_button(tr("Düzen"), |ui| self.wave_edit_menu(ui));
            ui.menu_button(tr("Efektler"), |ui| self.wave_effects_menu(ui));
            ui.menu_button(tr("Onarım"), |ui| self.wave_repair_menu(ui));
            ui.menu_button(tr("Kanallar"), |ui| self.wave_channels_menu(ui));
            ui.menu_button(tr("Görünüm"), |ui| self.wave_view_menu(ui));
            ui.menu_button(tr("Kayıt"), |ui| self.wave_record_menu(ui));
            ui.menu_button(tr("Yardım"), |ui| self.help_menu(ui));
        });
    }

    fn wave_file_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Yeni ses…")).icon(icons::NEW_FILE).shortcut("Ctrl+N").show(ui) {
            self.new_wave_dialog();
        }
        if Mi::new(tr("Ses aç…")).icon(icons::OPEN_FILE).shortcut("Ctrl+O").show(ui) {
            self.open_wave_dialog();
        }
        submenu(ui, "", tr("Son sesler"), |ui| {
            let recent = self.prefs.recent_audio.clone();
            if recent.is_empty() {
                let _ = Mi::new(tr("Henüz ses yok")).enabled(false, "").ui(ui);
            }
            for p in recent.into_iter().take(12) {
                let name =
                    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let tip = p.display().to_string();
                if Mi::new(&name).tip(&tip).show(ui) {
                    self.open_wave(&p);
                }
            }
        });
        ui.separator();
        if Mi::new(tr("Kaydet")).icon(icons::SAVE_FILE).shortcut("Ctrl+S").show(ui) {
            self.save_wave(false);
        }
        if Mi::new(tr("Farklı kaydet…")).shortcut("Ctrl+Shift+S").show(ui) {
            self.save_wave(true);
        }
        let has_sel = self.wave.tab().is_some_and(|t| t.sel.is_some());
        if Mi::new(tr("Seçimi dışa aktar…"))
            .icon(icons::EXPORT)
            .shortcut("Ctrl+Shift+E")
            .enabled(has_sel, tr("Önce bir aralık seçin"))
            .show(ui)
        {
            self.wave_export_selection();
        }
        if Mi::new(tr("Bölgeleri dışa aktar…")).show(ui) {
            self.wave.dialog =
                Some(WaveDialog::ExportRegions { format: regina_wave::file::AudioFormat::Wav24 });
        }
        if Mi::new(tr("Toplu işlem…")).icon(icons::QUEUE).show(ui) {
            self.wave_batch_dialog();
        }
        ui.separator();
        if Mi::new(tr("Sesi kapat")).shortcut("Ctrl+W").show(ui) {
            if let Some(i) = self.wave.active {
                self.close_wave(i);
            }
        }
        if Mi::new(tr("Video projesine dön")).icon(icons::PROJECT).show(ui) {
            self.activate_wave(None);
        }
    }

    fn wave_edit_menu(&mut self, ui: &mut Ui) {
        let (undo, redo) = self
            .wave
            .tab()
            .map(|t| {
                (t.history.undo_label().map(String::from), t.history.redo_label().map(String::from))
            })
            .unwrap_or((None, None));
        let undo_label = match &undo {
            Some(l) => format!("{} {}", tr("Geri al:"), tr_str(l)),
            None => tr("Geri al").to_string(),
        };
        if Mi::new(&undo_label)
            .icon(icons::UNDO)
            .shortcut("Ctrl+Z")
            .enabled(undo.is_some(), tr("Geri alınacak adım yok"))
            .show(ui)
        {
            self.wave_undo();
        }
        let redo_label = match &redo {
            Some(l) => format!("{} {}", tr("Yinele:"), tr_str(l)),
            None => tr("Yinele").to_string(),
        };
        if Mi::new(&redo_label)
            .icon(icons::REDO)
            .shortcut("Ctrl+Shift+Z")
            .enabled(redo.is_some(), tr("Yinelenecek adım yok"))
            .show(ui)
        {
            self.wave_redo();
        }
        ui.separator();
        let has_sel = self.wave.tab().is_some_and(|t| t.sel.is_some());
        let need = tr("Önce bir aralık seçin");
        if Mi::new(tr("Kes")).shortcut("Ctrl+X").enabled(has_sel, need).show(ui) {
            self.wave_copy(true);
        }
        if Mi::new(tr("Kopyala")).icon(icons::COPY).shortcut("Ctrl+C").show(ui) {
            self.wave_copy(false);
        }
        if Mi::new(tr("Yapıştır"))
            .icon(icons::PASTE)
            .shortcut("Ctrl+V")
            .enabled(self.wave.clipboard.is_some(), tr("Pano boş"))
            .show(ui)
        {
            self.wave_paste();
        }
        if Mi::new(tr("Sil")).icon(icons::DELETE).shortcut("Del").enabled(has_sel, need).show(ui) {
            self.wave_delete();
        }
        if Mi::new(tr("Seçime kırp"))
            .icon(icons::CROP)
            .shortcut("Ctrl+T")
            .enabled(has_sel, need)
            .show(ui)
        {
            self.wave_trim();
        }
        if Mi::new(tr("Sessizleştir")).shortcut("Ctrl+L").enabled(has_sel, need).show(ui) {
            self.wave_scoped("silence", json!({}));
        }
        ui.separator();
        if Mi::new(tr("Sessizlik ekle…")).show(ui) {
            self.wave_open_op(OpKind::InsertSilence);
        }
        if Mi::new(tr("Dosya ekle…")).icon(icons::IMPORT).show(ui) {
            self.wave_insert_file_dialog();
        }
        if Mi::new(tr("Sessizlikleri kısalt…")).show(ui) {
            self.wave_open_op(OpKind::StripSilence);
        }
        ui.separator();
        if Mi::new(tr("Tümünü seç")).icon(icons::SELECT_ALL).shortcut("Ctrl+A").show(ui) {
            self.wave_select_all();
        }
        if Mi::new(tr("Seçimi kaldır")).icon(icons::SELECT_NONE).shortcut("Esc").show(ui) {
            if let Some(t) = self.wave.tab_mut() {
                t.sel = None;
                t.spec_sel = None;
            }
        }
        ui.separator();
        if Mi::new(tr("İşaretçi ekle")).icon(icons::MARKER).shortcut("M").show(ui) {
            self.wave_add_marker();
        }
        if Mi::new(tr("Seçimden bölge oluştur"))
            .icon(icons::CLIP_MARKER)
            .shortcut("Shift+M")
            .enabled(has_sel, need)
            .show(ui)
        {
            self.wave_add_region();
        }
    }

    fn wave_effects_menu(&mut self, ui: &mut Ui) {
        for k in
            [OpKind::Gain, OpKind::FadeIn, OpKind::FadeOut, OpKind::Normalize, OpKind::Loudness]
        {
            if Mi::new(&format!("{}…", k.label())).show(ui) {
                self.wave_open_op(k);
            }
        }
        ui.separator();
        for (op, label) in [
            ("reverse", tr("Ters çevir")),
            ("invert", tr("Fazı ters çevir")),
            ("remove_dc", tr("DC kaymasını kaldır")),
        ] {
            if Mi::new(label).show(ui) {
                self.wave_scoped(op, json!({}));
            }
        }
        ui.separator();
        if Mi::new(&format!("{}…", OpKind::Stretch.label())).icon(icons::SPEED).show(ui) {
            self.wave_open_op(OpKind::Stretch);
        }
        if Mi::new(&format!("{}…", OpKind::Resample.label())).show(ui) {
            self.wave_open_op(OpKind::Resample);
        }
        ui.separator();
        submenu(ui, icons::EFFECT, tr("Efekt uygula"), |ui| {
            for k in AudioEffectKind::BUILTIN {
                if Mi::new(&format!("{}…", tr(k.label()))).show(ui) {
                    self.wave_open_op(OpKind::Effect(k));
                }
            }
        });
        let has_rack = self.wave.tab().is_some_and(|t| t.doc.has_rack());
        if Mi::new(tr("Efekt rafını uygula"))
            .enabled(has_rack, tr("Raf boş: sağ panelden efekt ekleyin"))
            .show(ui)
        {
            let (start, end) = self.wave_sel_opt();
            self.wave_stop();
            self.wave_run1(WaveCommand::ApplyRack { start, end });
        }
    }

    fn wave_repair_menu(&mut self, ui: &mut Ui) {
        for k in
            [OpKind::Denoise, OpKind::Dehum, OpKind::Declick, OpKind::Declip, OpKind::ReduceQuiet]
        {
            if Mi::new(&format!("{}…", k.label())).show(ui) {
                self.wave_open_op(k);
            }
        }
        ui.separator();
        let has_spec = self.wave.tab().is_some_and(|t| t.spec_sel.is_some());
        if Mi::new(&format!("{}…", OpKind::SpectralSuppress.label()))
            .icon(icons::TOOL_MARQUEE)
            .enabled(has_spec, tr("Spektral araçla bir alan seçin"))
            .show(ui)
        {
            self.wave_open_op(OpKind::SpectralSuppress);
        }
        if Mi::new(tr("Podcast temizliği"))
            .tip(tr("Uğultu giderme, gürültü azaltma, tık giderme, uzun sessizlikleri kısaltma ve −16 LUFS"))
            .show(ui)
        {
            self.wave_podcast_cleanup();
        }
    }

    fn wave_channels_menu(&mut self, ui: &mut Ui) {
        let n = self.wave.tab().map(|t| t.doc.channel_count()).unwrap_or(0);
        if Mi::new(tr("Monoya indir")).enabled(n > 1, tr("Belge zaten mono")).show(ui) {
            self.wave_run1(WaveCommand::MixToMono);
        }
        if Mi::new(tr("Stereoya çevir")).enabled(n == 1, tr("Yalnız mono belgede")).show(ui) {
            self.wave_run1(WaveCommand::MonoToStereo);
        }
        if Mi::new(tr("Kanalları değiştir")).enabled(n == 2, tr("Yalnız stereo belgede")).show(ui)
        {
            self.wave_run1(WaveCommand::SwapChannels);
        }
        if n > 1 {
            submenu(ui, "", tr("Kanalı kaldır"), |ui| {
                for c in 0..n {
                    let name =
                        self.wave.tab().map(|t| tr_str(&t.doc.channel_name(c))).unwrap_or_default();
                    if Mi::new(&name).show(ui) {
                        self.wave_run1(WaveCommand::RemoveChannel { channel: c });
                    }
                }
            });
            ui.separator();
            let states: Vec<(String, bool)> = self
                .wave
                .tab()
                .map(|t| {
                    (0..n)
                        .map(|c| {
                            (
                                tr_str(&t.doc.channel_name(c)),
                                t.channel_on.get(c).copied().unwrap_or(true),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            for (c, (name, on)) in states.into_iter().enumerate() {
                let label = format!("{} {name}", tr("Düzenle:"));
                if Mi::new(&label).checked(on).show(ui) {
                    if let Some(t) = self.wave.tab_mut() {
                        if let Some(v) = t.channel_on.get_mut(c) {
                            *v = !*v;
                        }
                        if t.channel_on.iter().all(|v| !*v) {
                            t.channel_on.iter_mut().for_each(|v| *v = true);
                        }
                    }
                }
            }
        }
    }

    fn wave_view_menu(&mut self, ui: &mut Ui) {
        self.assistant_menu_item(ui);
        for (m, label) in [
            (ViewMode::Waveform, tr("Dalga formu")),
            (ViewMode::Spectral, tr("Spektrogram")),
            (ViewMode::Both, tr("Dalga formu ve spektrogram")),
        ] {
            if Mi::new(label).checked(self.wave.mode == m).show(ui) {
                self.wave.mode = m;
            }
        }
        if Mi::new(tr("Logaritmik frekans ekseni")).checked(self.wave.spec_log).show(ui) {
            self.wave.spec_log = !self.wave.spec_log;
        }
        submenu(ui, "", tr("Spektrogram tabanı"), |ui| {
            for db in [-80.0f32, -100.0, -120.0] {
                if Mi::new(&format!("{db:.0} dB")).checked(self.wave.spec_floor == db).show(ui) {
                    self.wave.spec_floor = db;
                }
            }
        });
        ui.separator();
        if Mi::new(tr("Zaman seçimi aracı")).checked(self.wave.tool == WaveTool::Time).show(ui) {
            self.wave.tool = WaveTool::Time;
        }
        if Mi::new(tr("Spektral seçim aracı"))
            .checked(self.wave.tool == WaveTool::Spectral)
            .show(ui)
        {
            self.wave.tool = WaveTool::Spectral;
            if self.wave.mode == ViewMode::Waveform {
                self.wave.mode = ViewMode::Both;
            }
        }
        ui.separator();
        if Mi::new(tr("Yakınlaştır")).icon(icons::PLUS).shortcut("Ctrl+=").show(ui) {
            self.wave_zoom(true);
        }
        if Mi::new(tr("Uzaklaştır")).icon(icons::MINUS).shortcut("Ctrl+-").show(ui) {
            self.wave_zoom(false);
        }
        if Mi::new(tr("Bütün dosya")).icon(icons::FIT).shortcut("Ctrl+0").show(ui) {
            self.wave_fit();
        }
        if Mi::new(tr("Seçime yakınlaştır")).icon(icons::ZOOM).shortcut("Ctrl+E").show(ui) {
            self.wave_zoom_sel();
        }
        if Mi::new(tr("Genliği büyüt")).shortcut("Alt+tekerlek").show(ui) {
            if let Some(t) = self.wave.tab_mut() {
                t.view.vzoom = (t.view.vzoom * 2.0).min(64.0);
            }
        }
        if Mi::new(tr("Genliği sıfırla")).show(ui) {
            if let Some(t) = self.wave.tab_mut() {
                t.view.vzoom = 1.0;
            }
        }
        ui.separator();
        if Mi::new(tr("Oynatmayı izle")).checked(self.wave.follow).show(ui) {
            self.wave.follow = !self.wave.follow;
        }
        if Mi::new(tr("Seçimi döngüyle çal")).checked(self.wave.looped).shortcut("L").show(ui) {
            self.wave.looped = !self.wave.looped;
        }
    }

    fn wave_record_menu(&mut self, ui: &mut Ui) {
        let rec = self.wave.recorder.is_some();
        let label = if rec { tr("Kaydı durdur") } else { tr("Kaydı başlat") };
        if Mi::new(label).icon(icons::RECORD).shortcut("R").show(ui) {
            self.wave_toggle_record();
        }
        ui.label(
            egui::RichText::new(tr(
                "Seçim varsa yerine kaydedilir (punch-in), yoksa imlece eklenir.",
            ))
            .size(crate::theme::SIZE_SMALL)
            .color(crate::theme::text_dim()),
        );
        ui.separator();
        submenu(ui, icons::MIC, tr("Giriş cihazı"), |ui| {
            let cur = self.wave.input_device.clone();
            if Mi::new(tr("Varsayılan")).checked(cur.is_none()).show(ui) {
                self.wave.input_device = None;
            }
            let list = if cfg!(test) { Vec::new() } else { regina_audio::input::input_devices() };
            for d in list {
                if Mi::new(&d).checked(cur.as_deref() == Some(d.as_str())).show(ui) {
                    self.wave.input_device = Some(d.clone());
                }
            }
        });
    }

    // --- Yardımcılar ---

    /// Seçim (saniye) ya da bütün belge için `None`.
    pub(crate) fn wave_sel_opt(&self) -> (Option<f64>, Option<f64>) {
        self.wave
            .tab()
            .and_then(|t| t.sel_secs())
            .map(|(a, b)| (Some(a), Some(b)))
            .unwrap_or((None, None))
    }

    /// Seçime ve düzenlenen kanallara göre kapsamlanmış komut çalıştırır.
    pub(crate) fn wave_scoped(&mut self, op: &str, params: Value) {
        let Some(tab) = self.wave.tab() else { return };
        let mut m = match params {
            Value::Object(m) => m,
            _ => Default::default(),
        };
        m.insert("op".into(), json!(op));
        if let Some((a, b)) = tab.sel_secs() {
            m.insert("start".into(), json!(a));
            m.insert("end".into(), json!(b));
        }
        if OpKind::takes_channels(op) {
            if let Some(ch) = tab.channels_arg() {
                m.insert("channels".into(), json!(ch));
            }
        }
        match serde_json::from_value::<WaveCommand>(Value::Object(m)) {
            Ok(c) => self.wave_run1(c),
            Err(e) => self.toasts.error(e.to_string()),
        }
    }

    pub(crate) fn wave_delete(&mut self) {
        let Some(tab) = self.wave.tab() else { return };
        let Some((a, b)) = tab.sel else { return };
        let (s, e) = (tab.doc.secs(a), tab.doc.secs(b));
        self.wave_run1(WaveCommand::Delete { start: s, end: e });
        if let Some(t) = self.wave.tab_mut() {
            t.sel = None;
            t.cursor = a;
        }
    }

    pub(crate) fn wave_trim(&mut self) {
        let Some(tab) = self.wave.tab() else { return };
        let Some((a, b)) = tab.sel else { return };
        let (s, e) = (tab.doc.secs(a), tab.doc.secs(b));
        self.wave_run1(WaveCommand::Trim { start: s, end: e });
        if let Some(t) = self.wave.tab_mut() {
            t.sel = None;
            t.cursor = 0;
            let n = t.doc.frames();
            t.view.fit(n);
        }
    }

    pub(crate) fn wave_add_marker(&mut self) {
        let Some(tab) = self.wave.tab() else { return };
        let f = if self.wave.playing_here() { self.wave.player.position() } else { tab.cursor };
        let at = tab.doc.secs(f);
        self.wave_run1(WaveCommand::AddMarker { at, name: None });
    }

    pub(crate) fn wave_add_region(&mut self) {
        let (Some(start), Some(end)) = self.wave_sel_opt() else { return };
        let k = self
            .wave
            .tab()
            .map(|t| t.doc.markers.iter().filter(|m| m.is_region()).count())
            .unwrap_or(0);
        self.wave_run1(WaveCommand::AddRegion {
            start,
            end,
            name: Some(format!("{} {}", tr("Bölge"), k + 1)),
        });
    }

    pub(crate) fn wave_select_all(&mut self) {
        if let Some(t) = self.wave.tab_mut() {
            let n = t.doc.frames();
            t.sel = (n > 0).then_some((0, n));
        }
    }

    pub(crate) fn wave_undo(&mut self) {
        self.wave_stop();
        if let Some(t) = self.wave.tab_mut() {
            if let Some(l) = t.undo() {
                self.toasts.info(format!("{} {}", tr("Geri alındı:"), tr_str(&l)));
            }
        }
    }

    pub(crate) fn wave_redo(&mut self) {
        self.wave_stop();
        if let Some(t) = self.wave.tab_mut() {
            if let Some(l) = t.redo() {
                self.toasts.info(format!("{} {}", tr("Yinelendi:"), tr_str(&l)));
            }
        }
    }

    pub(crate) fn wave_zoom(&mut self, zoom_in: bool) {
        if let Some(t) = self.wave.tab_mut() {
            let n = t.doc.frames();
            let w = t.view.width / 2.0;
            t.view.zoom_at(if zoom_in { 2.0 } else { 0.5 }, w, n);
        }
    }

    pub(crate) fn wave_fit(&mut self) {
        if let Some(t) = self.wave.tab_mut() {
            let n = t.doc.frames();
            t.view.fit(n);
        }
    }

    pub(crate) fn wave_zoom_sel(&mut self) {
        if let Some(t) = self.wave.tab_mut() {
            let n = t.doc.frames();
            match t.sel {
                Some((a, b)) => t.view.zoom_to(a, b, n),
                None => t.view.fit(n),
            }
        }
    }

    /// Başa / sona git.
    pub(crate) fn wave_go(&mut self, end: bool) {
        let playing = self.wave.playing_here();
        if let Some(t) = self.wave.tab_mut() {
            let n = t.doc.frames();
            t.cursor = if end { n } else { 0 };
            t.sel = None;
            t.view.follow(t.cursor, n);
        }
        if playing && !end {
            self.wave_play(false);
        } else if playing {
            self.wave_stop();
        }
    }

    pub(crate) fn wave_export_selection(&mut self) {
        let Some(tab) = self.wave.tab() else { return };
        let Some((a, b)) = tab.sel else { return };
        let part = tab.doc.slice(a, b);
        let stem = format!("{} {}", tab.doc.name, tr("seçim"));
        let Some(path) = crate::fsdialog::FileDialog::new()
            .set_title(tr("Seçimi dışa aktar"))
            .set_file_name(format!("{}.wav", regina_wave::file::safe_name(&stem)))
            .add_filter("WAV", &["wav"])
            .add_filter("FLAC", &["flac"])
            .add_filter("MP3", &["mp3"])
            .add_filter("AAC / M4A", &["m4a"])
            .add_filter("Ogg / Opus", &["ogg"])
            .add_filter(tr("Regina ses belgesi"), &["raudio"])
            .save_file()
        else {
            return;
        };
        let Some(format) = regina_wave::file::AudioFormat::from_path(&path) else {
            self.toasts.error(tr("Bilinmeyen ses biçimi"));
            return;
        };
        let opts = regina_wave::file::SaveOptions { format, bitrate: self.prefs.audio_bitrate };
        match regina_wave::file::save(&part, &path, opts) {
            Ok(()) => self.toasts.success(tr("Seçim dışa aktarıldı")),
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Dışa aktarılamadı"))),
        }
    }

    pub(crate) fn wave_insert_file_dialog(&mut self) {
        let mut d = crate::fsdialog::FileDialog::new().set_title(tr("Dosya ekle"));
        for (name, exts) in super::open_filters() {
            d = d.add_filter(name, &exts);
        }
        let Some(p) = d.pick_file() else { return };
        let at = self.wave.tab().map(|t| t.doc.secs(t.cursor));
        self.wave_run1(WaveCommand::InsertFile { path: p.display().to_string(), at });
    }

    /// Konuşma kaydı için hazır temizlik zinciri (tek geri alma adımı).
    pub(crate) fn wave_podcast_cleanup(&mut self) {
        let cmds: Result<Vec<WaveCommand>, _> = [
            json!({"op": "dehum"}),
            json!({"op": "denoise", "reduction_db": 12.0}),
            json!({"op": "declick"}),
            json!({"op": "strip_silence"}),
            json!({"op": "loudness", "target_lufs": -16.0}),
        ]
        .into_iter()
        .map(serde_json::from_value)
        .collect();
        match cmds {
            Ok(c) => {
                self.wave_stop();
                if let Some(t) = self.wave.tab_mut() {
                    match t.run_labeled("Podcast temizliği", c) {
                        Ok(_) => self.toasts.success(tr("Podcast temizliği uygulandı")),
                        Err(e) => self.toasts.warn(tr_str(&e)),
                    }
                }
            }
            Err(e) => self.toasts.error(e.to_string()),
        }
    }

    // --- Kısayollar ---

    pub(crate) fn wave_shortcuts(&mut self, ctx: &egui::Context, events: &[(Key, Modifiers)]) {
        if self.wave.dialog.is_some() {
            return;
        }
        let text_focus = ctx.egui_wants_keyboard_input();
        for &(key, m) in events {
            let cmd = m.command;
            let handled = if cmd {
                self.wave_ctrl_key(key, m)
            } else if text_focus {
                false
            } else {
                self.wave_plain_key(key, m)
            };
            if handled {
                if cmd {
                    ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(m, key)));
                } else {
                    ctx.input_mut(|i| i.consume_key(m, key));
                }
                continue;
            }
            let b = crate::keymap::Binding::from_input(key, m);
            if let Some(c) = self.keymap.lookup(b) {
                if matches!(
                    c,
                    crate::keymap::Cmd::CommandPalette
                        | crate::keymap::Cmd::Fullscreen
                        | crate::keymap::Cmd::UiZoomIn
                        | crate::keymap::Cmd::UiZoomOut
                        | crate::keymap::Cmd::UiZoomReset
                ) {
                    self.run_command(c);
                }
            }
        }
    }

    fn wave_ctrl_key(&mut self, key: Key, m: Modifiers) -> bool {
        let shift = m.shift;
        match key {
            Key::Z if shift => self.wave_redo(),
            Key::Z => self.wave_undo(),
            Key::Y => self.wave_redo(),
            Key::S if shift => {
                self.save_wave(true);
            }
            Key::S => {
                self.save_wave(false);
            }
            Key::E if shift => self.wave_export_selection(),
            Key::E => self.wave_zoom_sel(),
            Key::O => self.open_wave_dialog(),
            Key::N => self.new_wave_dialog(),
            Key::W => {
                if let Some(i) = self.wave.active {
                    self.close_wave(i);
                }
            }
            Key::A => self.wave_select_all(),
            Key::C => self.wave_copy(false),
            Key::X => self.wave_copy(true),
            Key::V => self.wave_paste(),
            Key::T => self.wave_trim(),
            Key::L => self.wave_scoped("silence", json!({})),
            Key::Num0 => self.wave_fit(),
            Key::Equals | Key::Plus => self.wave_zoom(true),
            Key::Minus => self.wave_zoom(false),
            _ => return false,
        }
        true
    }

    fn wave_plain_key(&mut self, key: Key, m: Modifiers) -> bool {
        match key {
            Key::Space => self.wave_toggle_play(),
            Key::Home => self.wave_go(false),
            Key::End => self.wave_go(true),
            Key::Delete | Key::Backspace => self.wave_delete(),
            Key::Escape => {
                if self.wave.player.is_playing() {
                    self.wave_stop();
                } else if let Some(t) = self.wave.tab_mut() {
                    t.sel = None;
                    t.spec_sel = None;
                }
            }
            Key::M if m.shift => self.wave_add_region(),
            Key::M => self.wave_add_marker(),
            Key::R => self.wave_toggle_record(),
            Key::L => self.wave.looped = !self.wave.looped,
            Key::S if !m.shift => self.wave.tool = WaveTool::Spectral,
            Key::V if !m.shift => self.wave.tool = WaveTool::Time,
            Key::Equals | Key::Plus => self.wave_zoom(true),
            Key::Minus => self.wave_zoom(false),
            _ => return false,
        }
        true
    }
}
