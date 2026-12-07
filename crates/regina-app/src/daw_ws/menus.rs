//! DAW kipinin menü çubuğu, klavye kısayolları, durum çubuğu ve belge sekmeleri.

use super::dialogs::DawDialog;
use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use crate::wave_ws::view::fmt_time;
use crate::widgets::{self, MenuItem as Mi, submenu};
use egui::{Key, Modifiers, RichText, Ui};
use regina_seq::TrackKind;
use regina_seq::command::{Pos, SeqCommand};

impl ReginaApp {
    pub(crate) fn daw_menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr("Dosya"), |ui| self.daw_file_menu(ui));
            ui.menu_button(tr("Düzen"), |ui| self.daw_edit_menu(ui));
            ui.menu_button(tr("Kanal"), |ui| self.daw_track_menu(ui));
            ui.menu_button(tr("Ekle"), |ui| self.daw_insert_menu(ui));
            ui.menu_button(tr("Aktarım"), |ui| self.daw_transport_menu(ui));
            ui.menu_button(tr("Görünüm"), |ui| self.daw_view_menu(ui));
            ui.menu_button(tr("Yardım"), |ui| self.help_menu(ui));
        });
    }

    fn daw_file_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Yeni oturum…")).icon(icons::NEW_FILE).shortcut("Ctrl+N").show(ui) {
            self.new_session_dialog();
        }
        if Mi::new(tr("Oturum aç…")).icon(icons::OPEN_FILE).shortcut("Ctrl+O").show(ui) {
            self.open_session_dialog();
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
            self.save_session(false);
        }
        if Mi::new(tr("Farklı kaydet…")).shortcut("Ctrl+Shift+S").show(ui) {
            self.save_session(true);
        }
        ui.separator();
        if Mi::new(tr("Ses içe aktar…")).icon(icons::IMPORT).shortcut("Ctrl+I").show(ui) {
            self.daw_import_dialog();
        }
        if Mi::new(tr("MIDI dosyası içe aktar…"))
            .icon(icons::PIANO)
            .tip(tr("Her parça yeni bir enstrüman kanalına (10. kanal davul makinesine)"))
            .show(ui)
        {
            self.daw_import_midi_dialog();
        }
        if Mi::new(tr("Karışımı dışa aktar…")).icon(icons::EXPORT).shortcut("Ctrl+E").show(ui)
        {
            self.daw_export_dialog(false);
        }
        if Mi::new(tr("Stem'leri dışa aktar…")).shortcut("Ctrl+Shift+E").show(ui) {
            self.daw_export_dialog(true);
        }
        let in_video = self.daw_mix_asset().is_some();
        let label = if in_video {
            tr("Videodaki karışımı güncelle")
        } else {
            tr("Karışımı videoya yerleştir")
        };
        if Mi::new(label)
            .icon(icons::VIDEO)
            .tip(tr("Oturumu işleyip video projesinin ses kanalına koyar; tekrarlandığında aynı klip güncellenir"))
            .show(ui)
        {
            self.daw_mix_to_video();
        }
        let has_midi = self
            .daw
            .tab()
            .is_some_and(|t| t.session.tracks.iter().any(|x| x.clips.iter().any(|c| c.is_midi())));
        if Mi::new(tr("MIDI olarak dışa aktar…"))
            .enabled(has_midi, tr("Oturumda MIDI klibi yok"))
            .show(ui)
        {
            self.daw_export_midi_dialog();
        }
        ui.separator();
        if Mi::new(tr("Oturumu kapat")).shortcut("Ctrl+W").show(ui)
            && let Some(i) = self.daw.active
        {
            self.close_session(i);
        }
        if Mi::new(tr("Video projesine dön")).icon(icons::PROJECT).show(ui) {
            self.activate_daw(None);
        }
    }

    fn daw_edit_menu(&mut self, ui: &mut Ui) {
        let (undo, redo) = self
            .daw
            .tab()
            .map(|t| {
                (
                    t.history.undo_label().map(str::to_string),
                    t.history.redo_label().map(str::to_string),
                )
            })
            .unwrap_or((None, None));
        let ul = match &undo {
            Some(l) => format!("{} {}", tr("Geri al:"), crate::i18n::tr_str(l)),
            None => tr("Geri al").to_string(),
        };
        if Mi::new(&ul).icon(icons::UNDO).shortcut("Ctrl+Z").enabled(undo.is_some(), "").show(ui) {
            self.daw_undo();
        }
        let rl = match &redo {
            Some(l) => format!("{} {}", tr("Yinele:"), crate::i18n::tr_str(l)),
            None => tr("Yinele").to_string(),
        };
        if Mi::new(&rl).icon(icons::REDO).shortcut("Ctrl+Y").enabled(redo.is_some(), "").show(ui) {
            self.daw_redo();
        }
        ui.separator();
        let has_sel = self.daw.tab().is_some_and(|t| !t.sel_clips.is_empty());
        let why = tr("Önce bir klip seçin");
        if Mi::new(tr("Kes")).shortcut("Ctrl+X").enabled(has_sel, why).show(ui) {
            self.daw_copy(true);
        }
        if Mi::new(tr("Kopyala"))
            .icon(icons::COPY)
            .shortcut("Ctrl+C")
            .enabled(has_sel, why)
            .show(ui)
        {
            self.daw_copy(false);
        }
        if Mi::new(tr("Yapıştır"))
            .icon(icons::PASTE)
            .shortcut("Ctrl+V")
            .enabled(self.daw.clipboard.is_some(), tr("Pano boş"))
            .show(ui)
        {
            self.daw_paste();
        }
        if Mi::new(tr("Çoğalt")).shortcut("Ctrl+D").enabled(has_sel, why).show(ui) {
            self.daw_duplicate();
        }
        if Mi::new(tr("Çalma başından böl")).icon(icons::SPLIT).shortcut("S").show(ui) {
            self.daw_split();
        }
        if Mi::new(tr("Sil")).icon(icons::DELETE).shortcut("Del").enabled(has_sel, why).show(ui) {
            self.daw_delete();
        }
        ui.separator();
        if Mi::new(tr("Bütün klipleri seç")).shortcut("Ctrl+A").show(ui) {
            self.daw_select_all();
        }
        let two = self.daw.tab().is_some_and(|t| t.sel_clips.len() == 2);
        if Mi::new(tr("Çapraz geçiş")).enabled(two, tr("Üst üste binen iki klip seçin")).show(ui)
            && let Some(t) = self.daw.tab()
        {
            let (a, b) = (t.sel_clips[0].to_string(), t.sel_clips[1].to_string());
            self.daw_run1(SeqCommand::Crossfade {
                a,
                b,
                shape: Some(regina_seq::model::FadeShape::EqualPower),
            });
        }
    }

    fn daw_track_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Ses kanalı ekle")).icon(icons::AUDIO).shortcut("Ctrl+T").show(ui) {
            self.daw_add_track(TrackKind::Audio);
        }
        if Mi::new(tr("Enstrüman kanalı ekle")).icon(icons::PIANO).shortcut("Ctrl+Shift+T").show(ui)
        {
            self.daw_add_track(TrackKind::Instrument);
        }
        if Mi::new(tr("Bus ekle")).icon(icons::MIXER).show(ui) {
            self.daw_add_track(TrackKind::Bus);
        }
        if Mi::new(tr("Klasör ekle")).icon(icons::FOLDER).show(ui) {
            self.daw_add_track(TrackKind::Folder);
        }
        ui.separator();
        let sel = self.daw.tab().and_then(|t| {
            t.sel_track
                .and_then(|id| t.session.track(id))
                .map(|x| (x.id, x.name.clone(), x.kind, x.frozen.is_some(), x.arm))
        });
        let why = tr("Önce bir kanal seçin");
        let has = sel.is_some();
        if Mi::new(tr("Yeniden adlandır…")).enabled(has, why).show(ui)
            && let Some((id, name, ..)) = &sel
        {
            self.daw.dialog = Some(DawDialog::RenameTrack { track: *id, name: name.clone() });
        }
        if Mi::new(tr("Kayda hazırla"))
            .shortcut("Shift+R")
            .checked(sel.as_ref().is_some_and(|x| x.4))
            .enabled(has, why)
            .show(ui)
            && let Some((id, _, _, _, arm)) = &sel
        {
            self.daw_run1(SeqCommand::SetTrack {
                track: id.to_string(),
                patch: regina_seq::command::TrackPatch { arm: Some(!arm), ..Default::default() },
            });
        }
        let can_freeze = sel.as_ref().is_some_and(|x| x.2.has_clips());
        let frozen = sel.as_ref().is_some_and(|x| x.3);
        if Mi::new(if frozen { tr("Dondurmayı çöz") } else { tr("Dondur") })
            .icon(icons::FREEZE)
            .enabled(can_freeze, why)
            .show(ui)
            && let Some((id, ..)) = &sel
        {
            let track = id.to_string();
            self.daw_run1(if frozen {
                SeqCommand::UnfreezeTrack { track }
            } else {
                SeqCommand::FreezeTrack { track }
            });
        }
        if Mi::new(tr("Yukarı taşı")).icon(icons::MOVE_UP).enabled(has, why).show(ui) {
            self.daw_move_track(-1);
        }
        if Mi::new(tr("Aşağı taşı")).icon(icons::MOVE_DOWN).enabled(has, why).show(ui) {
            self.daw_move_track(1);
        }
        ui.separator();
        if Mi::new(tr("Kanalı sil")).icon(icons::DELETE).danger().enabled(has, why).show(ui)
            && let Some((id, ..)) = &sel
        {
            self.daw_run1(SeqCommand::DeleteTrack { track: id.to_string() });
        }
    }

    fn daw_insert_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Ses dosyası…")).icon(icons::IMPORT).shortcut("Ctrl+I").show(ui) {
            self.daw_import_dialog();
        }
        if Mi::new(tr("MIDI klibi"))
            .icon(icons::PIANO)
            .shortcut("Ctrl+M")
            .tip(tr("Seçili enstrüman kanalına çalma başında boş bir ölçü (kanal yoksa eklenir)"))
            .show(ui)
        {
            self.daw_add_midi_here();
        }
        if Mi::new(tr("MIDI dosyası…")).show(ui) {
            self.daw_import_midi_dialog();
        }
        ui.menu_button(icons::label(icons::FOLDER, tr("Kitaplıktan örnek")), |ui| {
            use crate::library::{LibKind, dir, display_name, list_in};
            let base = dir(LibKind::Samples);
            let files = list_in(&base, LibKind::Samples);
            if files.is_empty() {
                ui.label(
                    RichText::new(tr("Kitaplıkta ses örneği yok"))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_dim()),
                );
            }
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for p in files.iter().take(300) {
                    if ui.button(display_name(&base, p)).clicked() {
                        self.daw_import(vec![p.clone()], None, None);
                        ui.close();
                    }
                }
            });
            ui.separator();
            if ui.button(tr("Kitaplık klasörünü aç")).clicked() {
                crate::library::open(LibKind::Samples);
                ui.close();
            }
        });
        if Mi::new(tr("Çalma başına işaretçi")).icon(icons::MARKER).shortcut("M").show(ui) {
            self.daw_add_marker();
        }
        if Mi::new(tr("Çalma başına tempo noktası")).icon(icons::BEAT).show(ui)
            && let Some(t) = self.daw.tab()
        {
            let pos = self.daw.playhead();
            let s = &t.session;
            let bpm = s.tempo.bpm_at_beat(s.tempo.beat_at_samples(pos, s.sample_rate));
            self.daw_run1(SeqCommand::SetTempo {
                bpm: Some(bpm),
                at: Some(Pos::Sample { sample: pos }),
                num: None,
                den: None,
            });
        }
        ui.separator();
        if Mi::new(tr("Video bağla…"))
            .icon(icons::VIDEO)
            .tip(tr("Görüntüye müzik: oturum videoyla birlikte saklanır"))
            .show(ui)
        {
            let mut dlg = crate::fsdialog::FileDialog::new().set_title(tr("Video bağla"));
            dlg = dlg.add_filter(tr("Video"), &["mp4", "mov", "mkv", "webm", "avi", "m4v"]);
            if let Some(p) = dlg.pick_file() {
                self.daw_run1(SeqCommand::SetVideo {
                    path: Some(p.display().to_string()),
                    offset: None,
                });
            }
        }
    }

    fn daw_transport_menu(&mut self, ui: &mut Ui) {
        let playing = self.daw.is_playing();
        if Mi::new(if playing { tr("Durdur") } else { tr("Çal") })
            .icon(if playing { icons::PAUSE } else { icons::PLAY })
            .shortcut("Space")
            .show(ui)
        {
            self.daw_toggle_play();
        }
        if Mi::new(tr("Kayıt")).icon(icons::RECORD).shortcut("R").show(ui) {
            self.daw_toggle_record();
        }
        if Mi::new(tr("Başa git")).icon(icons::GO_START).shortcut("Home").show(ui) {
            self.daw_locate(0);
        }
        if Mi::new(tr("Sona git")).icon(icons::GO_END).shortcut("End").show(ui) {
            let end = self.daw.tab().map(|t| t.session.end()).unwrap_or(0);
            self.daw_locate(end);
        }
        ui.separator();
        let (loop_on, metro, punch) = self
            .daw
            .tab()
            .map(|t| (t.session.loop_on, t.session.metronome, t.session.punch_on))
            .unwrap_or_default();
        if Mi::new(tr("Döngü")).icon(icons::LOOP).shortcut("L").checked(loop_on).show(ui) {
            self.daw_toggle_loop();
        }
        if Mi::new(tr("Seçimi döngü yap"))
            .enabled(
                self.daw.tab().is_some_and(|t| t.time_sel.is_some()),
                tr("Önce bir zaman aralığı seçin"),
            )
            .show(ui)
            && let Some((a, b)) = self.daw.tab().and_then(|t| t.time_sel)
        {
            self.daw_run1(SeqCommand::SetLoop {
                start: Some(Pos::Sample { sample: a }),
                end: Some(Pos::Sample { sample: b }),
                on: Some(true),
            });
        }
        if Mi::new(tr("Metronom")).icon(icons::BEAT).shortcut("K").checked(metro).show(ui) {
            self.daw_run1(SeqCommand::SetMetronome { on: !metro });
        }
        if Mi::new("Punch").checked(punch).show(ui) {
            self.daw_run1(SeqCommand::SetPunch { start: None, end: None, on: Some(!punch) });
        }
        if Mi::new(tr("Çalarken görünümü izle")).checked(self.daw.follow).show(ui) {
            self.daw.follow = !self.daw.follow;
        }
        let count_in = self.daw.tab().map(|t| t.session.count_in).unwrap_or(0);
        submenu(ui, icons::BEAT, tr("Kayıttan önce sayım"), |ui| {
            for (n, label) in
                [(0u8, tr("Kapalı")), (1, tr("1 ölçü")), (2, tr("2 ölçü")), (4, tr("4 ölçü"))]
            {
                if Mi::new(label).checked(count_in == n).show(ui) {
                    self.daw_run1(SeqCommand::SetCountIn { bars: n });
                }
            }
        });
        ui.separator();
        if Mi::new(tr("Ses cihazı…")).icon(icons::SETTINGS).show(ui) {
            self.daw.dialog = Some(DawDialog::audio_settings(&self.prefs));
        }
    }

    fn daw_view_menu(&mut self, ui: &mut Ui) {
        self.assistant_menu_item(ui);
        if Mi::new(tr("Mikser"))
            .icon(icons::MIXER)
            .shortcut("X")
            .checked(self.daw.show_mixer)
            .show(ui)
        {
            self.daw.show_mixer = !self.daw.show_mixer;
        }
        if Mi::new(tr("Denetçi")).icon(icons::PROPERTIES).checked(self.daw.show_inspector).show(ui)
        {
            self.daw.show_inspector = !self.daw.show_inspector;
        }
        let midi_sel = self.daw.tab().and_then(|t| {
            t.sel_clips
                .iter()
                .find(|id| {
                    t.session
                        .find_clip(**id)
                        .is_some_and(|(a, b)| t.session.tracks[a].clips[b].is_midi())
                })
                .copied()
        });
        if Mi::new(tr("MIDI düzenleyici"))
            .icon(icons::PIANO)
            .checked(self.daw.editor.is_some())
            .enabled(
                self.daw.editor.is_some() || midi_sel.is_some(),
                tr("Önce bir MIDI klibi seçin"),
            )
            .show(ui)
        {
            if self.daw.editor.is_some() {
                self.daw.editor = None;
            } else if let Some(c) = midi_sel {
                self.open_editor(c);
            }
        }
        if Mi::new(tr("Desenler (deneysel)"))
            .icon(icons::GRID_VIEW)
            .checked(self.daw.show_patterns)
            .show(ui)
        {
            self.daw.show_patterns = !self.daw.show_patterns;
        }
        ui.separator();
        if Mi::new(tr("Yakınlaştır")).icon(icons::PLUS).shortcut("+").show(ui) {
            self.daw_zoom(true);
        }
        if Mi::new(tr("Uzaklaştır")).icon(icons::MINUS).shortcut("-").show(ui) {
            self.daw_zoom(false);
        }
        if Mi::new(tr("Oturumu sığdır")).icon(icons::FIT).shortcut("Ctrl+0").show(ui)
            && let Some(t) = self.daw.tab_mut()
        {
            t.view.request_fit = true;
        }
        if Mi::new(tr("Izgaraya yasla")).icon(icons::SNAP).checked(self.prefs.daw_snap).show(ui) {
            self.prefs.daw_snap = !self.prefs.daw_snap;
        }
    }

    pub(crate) fn daw_select_all(&mut self) {
        if let Some(t) = self.daw.tab_mut() {
            t.sel_clips =
                t.session.tracks.iter().flat_map(|x| x.clips.iter().map(|c| c.id)).collect();
        }
    }

    pub(crate) fn daw_add_marker(&mut self) {
        let at = self.daw.playhead();
        self.daw_run1(SeqCommand::AddMarker {
            at: Pos::Sample { sample: at },
            name: String::new(),
        });
    }

    pub(crate) fn daw_toggle_loop(&mut self) {
        let Some(t) = self.daw.tab() else { return };
        let s = &t.session;
        let cmd = if s.loop_range.is_none() {
            let (a, b) = t.range();
            SeqCommand::SetLoop {
                start: Some(Pos::Sample { sample: a }),
                end: Some(Pos::Sample { sample: b }),
                on: Some(true),
            }
        } else {
            SeqCommand::SetLoop { start: None, end: None, on: Some(!s.loop_on) }
        };
        self.daw_run1(cmd);
    }

    fn daw_move_track(&mut self, dir: isize) {
        let Some(t) = self.daw.tab() else { return };
        let Some(id) = t.sel_track else { return };
        let Some(i) = t.session.track_index(id) else { return };
        let to = i as isize + dir;
        if to < 0 || to as usize >= t.session.tracks.len() {
            return;
        }
        self.daw_run1(SeqCommand::MoveTrack { track: id.to_string(), index: to as usize });
    }

    // --- Kısayollar ---

    pub(crate) fn daw_shortcuts(&mut self, ctx: &egui::Context, events: &[(Key, Modifiers)]) {
        if self.daw.dialog.is_some() {
            return;
        }
        let text_focus = ctx.egui_wants_keyboard_input();
        for &(key, m) in events {
            let cmd = m.command;
            if (!text_focus || cmd) && self.editor_key(key, m) {
                if cmd {
                    ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(m, key)));
                } else {
                    ctx.input_mut(|i| i.consume_key(m, key));
                }
                continue;
            }
            let handled = if cmd {
                self.daw_ctrl_key(key, m)
            } else if text_focus {
                false
            } else {
                self.daw_plain_key(key, m)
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
            if let Some(c) = self.keymap.lookup(b)
                && matches!(
                    c,
                    crate::keymap::Cmd::CommandPalette
                        | crate::keymap::Cmd::Fullscreen
                        | crate::keymap::Cmd::UiZoomIn
                        | crate::keymap::Cmd::UiZoomOut
                        | crate::keymap::Cmd::UiZoomReset
                )
            {
                self.run_command(c);
            }
        }
    }

    fn daw_ctrl_key(&mut self, key: Key, m: Modifiers) -> bool {
        let shift = m.shift;
        match key {
            Key::Z if shift => self.daw_redo(),
            Key::Z => self.daw_undo(),
            Key::Y => self.daw_redo(),
            Key::S if shift => {
                self.save_session(true);
            }
            Key::S => {
                self.save_session(false);
            }
            Key::E if shift => self.daw_export_dialog(true),
            Key::E => self.daw_export_dialog(false),
            Key::I => self.daw_import_dialog(),
            Key::O => self.open_session_dialog(),
            Key::N => self.new_session_dialog(),
            Key::T if shift => self.daw_add_track(TrackKind::Instrument),
            Key::T => self.daw_add_track(TrackKind::Audio),
            Key::M => self.daw_add_midi_here(),
            Key::W => {
                if let Some(i) = self.daw.active {
                    self.close_session(i);
                }
            }
            Key::A => self.daw_select_all(),
            Key::C => self.daw_copy(false),
            Key::X => self.daw_copy(true),
            Key::V => self.daw_paste(),
            Key::D => self.daw_duplicate(),
            Key::Num0 => {
                if let Some(t) = self.daw.tab_mut() {
                    t.view.request_fit = true;
                }
            }
            Key::Equals | Key::Plus => self.daw_zoom(true),
            Key::Minus => self.daw_zoom(false),
            _ => return false,
        }
        true
    }

    fn daw_plain_key(&mut self, key: Key, m: Modifiers) -> bool {
        match key {
            Key::Space => self.daw_toggle_play(),
            Key::Home => self.daw_locate(0),
            Key::End => {
                let end = self.daw.tab().map(|t| t.session.end()).unwrap_or(0);
                self.daw_locate(end);
            }
            Key::Delete | Key::Backspace => self.daw_delete(),
            Key::Escape => {
                if self.daw.is_playing() {
                    self.daw_stop();
                } else if let Some(t) = self.daw.tab_mut() {
                    t.sel_clips.clear();
                    t.time_sel = None;
                }
            }
            Key::R if m.shift => {
                if let Some(t) = self.daw.tab()
                    && let Some(id) = t.sel_track
                    && let Some(tr) = t.session.track(id)
                {
                    let arm = tr.arm;
                    self.daw_run1(SeqCommand::SetTrack {
                        track: id.to_string(),
                        patch: regina_seq::command::TrackPatch {
                            arm: Some(!arm),
                            ..Default::default()
                        },
                    });
                }
            }
            Key::R => self.daw_toggle_record(),
            Key::S => self.daw_split(),
            Key::L => self.daw_toggle_loop(),
            Key::K => {
                let on = self.daw.tab().is_some_and(|t| t.session.metronome);
                self.daw_run1(SeqCommand::SetMetronome { on: !on });
            }
            Key::M => self.daw_add_marker(),
            Key::X => self.daw.show_mixer = !self.daw.show_mixer,
            Key::Equals | Key::Plus => self.daw_zoom(true),
            Key::Minus => self.daw_zoom(false),
            _ => return false,
        }
        true
    }

    /// Durum çubuğu (DAW kipinde).
    pub(crate) fn daw_status_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.daw.tab() else { return };
        let s = &tab.session;
        let dim = |x: String| RichText::new(x).size(theme::SIZE_SMALL).color(theme::text_dim());
        ui.horizontal_centered(|ui| {
            ui.label(dim(format!("{} Hz", s.sample_rate)));
            ui.separator();
            ui.label(dim(format!("{} {}", s.tracks.len(), tr("kanal"))));
            ui.separator();
            ui.label(dim(format!("{} {}", tr("Süre"), fmt_time(s.secs(s.end()), 2))));
            ui.separator();
            ui.label(dim(format!("{} {}", tr("İmleç"), super::arrange::bar_label(s, tab.cursor))));
            if let Some((a, b)) = tab.time_sel {
                ui.separator();
                ui.label(dim(format!("{} {}", tr("Seçim"), fmt_time(s.secs(b - a), 3))));
            }
            if !tab.sel_clips.is_empty() {
                ui.separator();
                ui.label(dim(format!("{} {}", tab.sel_clips.len(), tr("klip seçili"))));
            }
            ui.separator();
            ui.label(dim(widgets::human_bytes(s.memory_bytes() as u64)));
            if let Some(a) = &self.daw.audio
                && a.handle.cycles > 0
            {
                ui.separator();
                ui.label(
                    RichText::new(tr("Yönlendirmede döngü var; bazı bağlantılar yok sayıldı"))
                        .size(theme::SIZE_SMALL)
                        .color(theme::warning()),
                );
            }
            if let Some(m) = self.daw.audio.as_ref().and_then(|a| a.midi_in.as_ref()) {
                ui.separator();
                ui.label(dim(format!("{} {}", icons::PIANO, m.name)));
            }
            if s.video.is_some() {
                ui.separator();
                ui.label(
                    RichText::new(format!("{} {}", icons::VIDEO, tr("Video bağlı")))
                        .size(theme::SIZE_SMALL)
                        .color(theme::accent()),
                );
            }
        });
    }

    /// Belge sekmelerine oturum sekmelerini ekler.
    pub(crate) fn daw_doc_tabs_ui(&mut self, ui: &mut Ui) {
        let mut activate: Option<usize> = None;
        let mut close: Option<usize> = None;
        let front = self.img.active.is_none() && self.wave.active.is_none();
        for (i, t) in self.daw.tabs.iter().enumerate() {
            let on = front && self.daw.active == Some(i);
            ui.separator();
            let resp = ui
                .add(egui::Button::selectable(on, format!("{}  {}", icons::MUSIC, t.title())))
                .on_hover_text(
                    t.path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| tr("Ses oturumu").to_string()),
                );
            if resp.clicked() {
                activate = Some(i);
            }
            if resp.middle_clicked() {
                close = Some(i);
            }
            if widgets::icon_small(ui, icons::CLOSE, tr("Kapat")).clicked() {
                close = Some(i);
            }
        }
        if let Some(i) = activate {
            self.activate_daw(Some(i));
        }
        if let Some(i) = close {
            self.close_session(i);
        }
    }
}
