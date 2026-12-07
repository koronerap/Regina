//! Ana menüler (8.12): Dosya, Düzen, Klip, Sekans, Görünüm, Araçlar, Yardım.
//!
//! Öğeler [`MenuItem`] ile çizilir: solda sabit simge / onay sütunu (simge yalnız araç
//! çubuklarında karşılığı olan işlerde, K6), sağda kısayol, tehlikeli öğeler kırmızı ve grubun
//! en altında. Seçim gerektiren öğeler seçim yokken soluk görünür; ipucu nedenini söyler.

use crate::app::{PendingAction, ReginaApp};
use crate::i18n::tr;
use crate::icons;
use crate::keymap::Cmd;
use crate::widgets::{MenuItem as Mi, menu_group, submenu};
use egui::Ui;
use regina_core::{SequenceId, TrackKind, edit};

/// Metin isteme penceresinin ne için açıldığı.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PromptFor {
    RenameTrack(regina_core::TrackId),
    RenameSequence(SequenceId),
    SaveLayout,
}

/// Tek satırlık ad isteyen küçük pencere (yeniden adlandırma, yerleşimi farklı kaydet).
#[derive(Clone, Debug)]
pub struct TextPrompt {
    pub what: PromptFor,
    pub title: String,
    pub label: String,
    pub value: String,
    pub focus: bool,
}

impl TextPrompt {
    pub fn new(what: PromptFor, title: &str, label: &str, value: String) -> Self {
        TextPrompt { what, title: title.into(), label: label.into(), value, focus: true }
    }
}

impl ReginaApp {
    fn key(&self, c: Cmd) -> String {
        self.keymap.hint(c)
    }

    pub(crate) fn menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr("Dosya"), |ui| self.file_menu(ui));
            ui.menu_button(tr("Düzen"), |ui| self.edit_menu(ui));
            ui.menu_button(tr("Klip"), |ui| self.clip_menu(ui));
            ui.menu_button(tr("Sekans"), |ui| self.sequence_menu(ui));
            ui.menu_button(tr("Görünüm"), |ui| self.view_menu(ui));
            ui.menu_button(tr("Araçlar"), |ui| self.tools_menu(ui));
            ui.menu_button(tr("Pencere"), |ui| self.window_menu(ui));
            ui.menu_button(tr("Yardım"), |ui| self.help_menu(ui));
            if !self.dialogs.start_screen && !self.preview_fullscreen {
                self.topbar_tail(ui);
            }
        });
    }

    fn file_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Yeni proje")).icon(icons::NEW_FILE).shortcut(self.key(Cmd::New)).show(ui) {
            self.dialogs.start_screen = true;
        }
        if Mi::new(tr("Aç…")).icon(icons::OPEN_FILE).shortcut(self.key(Cmd::Open)).show(ui) {
            self.request(PendingAction::OpenDialog);
        }
        submenu(ui, "", tr("Son projeler"), |ui| {
            let recent = self.prefs.recent.clone();
            if recent.is_empty() {
                let _ = Mi::new(tr("Henüz proje yok")).enabled(false, "").ui(ui);
            }
            for p in recent.into_iter().take(12) {
                let name =
                    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let tip = p.display().to_string();
                if Mi::new(&name).tip(&tip).show(ui) {
                    self.request(PendingAction::Open(p));
                }
            }
        });
        submenu(ui, icons::AUDIO, tr("Görsel ve ses belgeleri"), |ui| {
            if Mi::new(tr("Yeni görsel…")).icon(icons::IMAGE_DOC).show(ui) {
                self.new_image_dialog();
            }
            if Mi::new(tr("Görsel aç…")).icon(icons::IMAGE).show(ui) {
                self.open_image_dialog();
            }
            ui.separator();
            if Mi::new(tr("Yeni ses…")).icon(icons::AUDIO).show(ui) {
                self.new_wave_dialog();
            }
            if Mi::new(tr("Ses aç…")).icon(icons::MUSIC).show(ui) {
                self.open_wave_dialog();
            }
            ui.separator();
            if Mi::new(tr("Yeni ses oturumu (DAW)…")).icon(icons::MUSIC).show(ui) {
                self.new_session_dialog();
            }
            if Mi::new(tr("Oturum aç…")).icon(icons::OPEN_FILE).show(ui) {
                self.open_session_dialog();
            }
        });
        ui.separator();
        if Mi::new(tr("Kaydet")).icon(icons::SAVE_FILE).shortcut(self.key(Cmd::Save)).show(ui) {
            self.save_project(false);
        }
        if Mi::new(tr("Farklı kaydet…")).shortcut(self.key(Cmd::SaveAs)).show(ui) {
            self.save_project(true);
        }
        if Mi::new(tr("Sürüm geçmişi…")).show(ui) {
            self.show_history = true;
        }
        submenu(ui, "", tr("Proje"), |ui| {
            if Mi::new(tr("Projeyi paketle…"))
                .tip(tr("Kullanılan medyayı tek klasöre kopyalar, yolları günceller"))
                .show(ui)
            {
                self.package_project_dialog();
            }
            if Mi::new(tr("Şablon olarak kaydet")).icon(icons::TEMPLATE).show(ui) {
                self.save_as_template();
            }
            if Mi::new(tr("Proje ayarları…")).show(ui) {
                self.open_project_settings();
            }
        });
        ui.separator();
        submenu(ui, icons::IMPORT, tr("İçe aktar"), |ui| {
            if Mi::new(tr("Medya…")).icon(icons::IMPORT).shortcut(self.key(Cmd::Import)).show(ui)
            {
                self.import_dialog();
            }
            if Mi::new(tr("Altyazı (SRT)…")).icon(icons::CAPTIONS).show(ui) {
                self.import_srt();
            }
            if Mi::new(tr("Zaman çizelgesi (OTIO / XML / EDL)…")).show(ui) {
                self.import_timeline_dialog();
            }
        });
        submenu(ui, icons::EXPORT, tr("Dışa aktar"), |ui| {
            if Mi::new(tr("Video…")).icon(icons::EXPORT).shortcut(self.key(Cmd::Export)).show(ui)
            {
                self.open_export();
            }
            if Mi::new(tr("Kare olarak kaydet…")).show(ui) {
                self.export_frame();
            }
            if Mi::new(tr("Kareyi kütüphaneye ekle")).show(ui) {
                self.capture_frame_to_library();
            }
            ui.separator();
            submenu(ui, icons::CAPTIONS, tr("Altyazı"), |ui| {
                for f in crate::subtitles::CaptionFormat::ALL {
                    if Mi::new(&format!("{}…", f.label())).show(ui) {
                        self.export_captions(f);
                    }
                }
            });
            submenu(ui, "", tr("Zaman çizelgesi"), |ui| {
                for f in regina_core::interchange::Format::ALL {
                    if Mi::new(tr(f.label())).show(ui) {
                        self.export_timeline_dialog(f);
                    }
                }
            });
        });
        ui.separator();
        if Mi::new(tr("Ayarlar…")).icon(icons::SETTINGS).show(ui) {
            self.dialogs.preferences = true;
        }
        if Mi::new(tr("Çıkış")).show(ui) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn edit_menu(&mut self, ui: &mut Ui) {
        let h = &self.ed.history;
        let undo = h
            .undo_label()
            .map(|l| format!("{}: {l}", tr("Geri al")))
            .unwrap_or_else(|| tr("Geri al").into());
        let redo = h
            .redo_label()
            .map(|l| format!("{}: {l}", tr("Yinele")))
            .unwrap_or_else(|| tr("Yinele").into());
        let (can_undo, can_redo) = (h.can_undo(), h.can_redo());
        if Mi::new(&undo)
            .icon(icons::UNDO)
            .shortcut(self.key(Cmd::Undo))
            .enabled(can_undo, tr("Geri alınacak bir işlem yok"))
            .show(ui)
        {
            self.undo();
        }
        if Mi::new(&redo)
            .icon(icons::REDO)
            .shortcut(self.key(Cmd::Redo))
            .enabled(can_redo, tr("Yinelenecek bir işlem yok"))
            .show(ui)
        {
            self.redo();
        }
        submenu(ui, "", tr("Geçmiş"), |ui| {
            let labels: Vec<String> = self.ed.history.undo_labels().map(String::from).collect();
            if labels.is_empty() {
                let _ = Mi::new(tr("Boş")).enabled(false, "").ui(ui);
            }
            for (i, l) in labels.iter().enumerate().rev().take(30) {
                ui.label(format!("{}. {l}", i + 1));
            }
        });
        ui.separator();
        let sel = !self.ed.selection.is_empty();
        let need = tr("Önce bir klip seçin");
        if Mi::new(tr("Kes")).shortcut(self.key(Cmd::Cut)).enabled(sel, need).show(ui) {
            self.cut();
        }
        if Mi::new(tr("Kopyala"))
            .icon(icons::COPY)
            .shortcut(self.key(Cmd::Copy))
            .enabled(sel, need)
            .show(ui)
        {
            self.copy();
        }
        let clip = !self.ed.clipboard.is_empty();
        if Mi::new(tr("Yapıştır"))
            .icon(icons::PASTE)
            .shortcut(self.key(Cmd::Paste))
            .enabled(clip, tr("Pano boş"))
            .show(ui)
        {
            self.paste();
        }
        if Mi::new(tr("Çoğalt")).shortcut(self.key(Cmd::Duplicate)).enabled(sel, need).show(ui) {
            self.duplicate();
        }
        ui.separator();
        if Mi::new(tr("Tümünü seç")).shortcut(self.key(Cmd::SelectAll)).show(ui) {
            self.select_all();
        }
        if Mi::new(tr("Seçimi kaldır"))
            .shortcut(self.key(Cmd::Deselect))
            .enabled(sel, tr("Seçili klip yok"))
            .show(ui)
        {
            self.ed.selection.clear();
            self.ed.selected_transition = None;
        }
        ui.separator();
        if Mi::new(tr("Sil"))
            .icon(icons::DELETE)
            .shortcut(self.key(Cmd::Delete))
            .enabled(sel, need)
            .danger()
            .show(ui)
        {
            self.delete_selection(false);
        }
        if Mi::new(tr("Boşluğu kapatarak sil"))
            .icon(icons::RIPPLE_DELETE)
            .shortcut(self.key(Cmd::RippleDelete))
            .enabled(sel, need)
            .danger()
            .show(ui)
        {
            self.delete_selection(true);
        }
    }

    fn clip_menu(&mut self, ui: &mut Ui) {
        let sel = !self.ed.selection.is_empty();
        let need = tr("Önce bir klip seçin");
        let seq = &self.ed.project.sequence;
        let clips: Vec<&regina_core::Clip> =
            self.ed.selection.iter().filter_map(|id| seq.clip(*id)).collect();
        let linked = clips.iter().any(|c| c.link.is_some());
        let grouped = clips.iter().any(|c| c.group.is_some());
        let audio = clips.iter().any(|c| c.is_audio());
        let enabled = clips.first().map(|c| c.enabled).unwrap_or(true);
        let many = clips.len() > 1;
        if Mi::new(tr("Oynatma kafasında böl"))
            .icon(icons::SPLIT)
            .shortcut(self.key(Cmd::Split))
            .show(ui)
        {
            self.split_at_playhead();
        }
        if Mi::new(tr("Kare dondur")).icon(icons::FREEZE).enabled(sel, need).show(ui) {
            self.freeze_frame();
        }
        if Mi::new(tr("Hız…")).icon(icons::SPEED).enabled(sel, need).show(ui) {
            self.focus_inspector_search(tr("Hız"));
        }
        if Mi::new(if enabled { tr("Devre dışı bırak") } else { tr("Etkinleştir") })
            .enabled(sel, need)
            .show(ui)
        {
            self.toggle_enabled_selection();
        }
        ui.separator();
        if grouped {
            if Mi::new(tr("Grubu çöz"))
                .icon(icons::UNGROUP)
                .shortcut(self.key(Cmd::UngroupClips))
                .show(ui)
            {
                self.group_selection(false);
            }
        } else if Mi::new(tr("Klipleri grupla"))
            .icon(icons::GROUP)
            .shortcut(self.key(Cmd::GroupClips))
            .enabled(many, tr("En az iki klip seçin"))
            .show(ui)
        {
            self.group_selection(true);
        }
        if linked {
            if Mi::new(tr("Ses ve görüntüyü ayır")).icon(icons::UNLINKED).show(ui) {
                let ids = self.ed.selection.clone();
                self.ed.apply(tr("Bağı kopar"), |p| edit::unlink(p, &ids));
            }
        } else if Mi::new(tr("Bağla"))
            .icon(icons::LINKED)
            .enabled(many, tr("En az iki klip seçin"))
            .show(ui)
        {
            let ids = self.ed.selection.clone();
            self.ed.apply(tr("Bağla"), |p| edit::link(p, &ids));
        }
        if Mi::new(tr("Klip işaretçisi ekle"))
            .icon(icons::CLIP_MARKER)
            .shortcut(self.key(Cmd::AddClipMarker))
            .enabled(sel, need)
            .show(ui)
        {
            self.add_clip_marker();
        }
        if Mi::new(tr("Kaynağı değiştir"))
            .icon(icons::REPLACE)
            .shortcut(self.key(Cmd::ReplaceEdit))
            .enabled(
                sel && !self.lib.selected.is_empty(),
                tr("Bir klip ve kütüphanede bir medya seçin"),
            )
            .tip(tr("Seçili klibin kaynağını kütüphanede seçili medyayla değiştirir"))
            .show(ui)
        {
            self.replace_edit(None, None);
        }
        if Mi::new(tr("Ses seviyesini normalleştir"))
            .enabled(audio, tr("Bir ses klibi seçin"))
            .show(ui)
        {
            self.normalize_selection();
        }
        ui.separator();
        for cmd in [Cmd::Nest, Cmd::CreateSubclip, Cmd::MatchFrame, Cmd::PasteAttributes] {
            self.menu_cmd(ui, cmd);
        }
        submenu(ui, "", tr("Kaynaktan yerleştir"), |ui| {
            for cmd in [Cmd::Insert, Cmd::Overwrite, Cmd::ReplaceEdit] {
                self.menu_cmd(ui, cmd);
            }
        });
        ui.separator();
        self.menu_cmd(ui, Cmd::MarkIn);
        self.menu_cmd(ui, Cmd::MarkOut);
        self.menu_cmd(ui, Cmd::ClearInOut);
    }

    fn sequence_menu(&mut self, ui: &mut Ui) {
        let active = self.ed.project.sequence.id;
        let count = self.ed.project.all_sequences().count();
        if Mi::new(tr("Yeni sekans")).icon(icons::SEQUENCE).show(ui) {
            self.new_sequence();
        }
        if Mi::new(tr("Sekansı yeniden adlandır…")).show(ui) {
            let name = self.ed.project.sequence.name.clone();
            self.prompt = Some(TextPrompt::new(
                PromptFor::RenameSequence(active),
                tr("Sekansı yeniden adlandır"),
                tr("Sekans adı"),
                name,
            ));
        }
        if Mi::new(tr("Sekansı çoğalt")).show(ui) {
            self.duplicate_sequence(active);
        }
        ui.separator();
        if Mi::new(tr("Video track'i ekle")).icon(icons::VIDEO).show(ui) {
            self.add_track_cmd(TrackKind::Video);
        }
        if Mi::new(tr("Ses track'i ekle")).icon(icons::AUDIO).show(ui) {
            self.add_track_cmd(TrackKind::Audio);
        }
        if Mi::new(tr("Tüm boşlukları kapat")).show(ui) {
            let ids: Vec<regina_core::TrackId> =
                self.ed.project.sequence.tracks().map(|t| t.id).collect();
            self.ed.apply(tr("Tüm boşlukları kapat"), |p| {
                for id in &ids {
                    let _ = edit::close_all_gaps(p, *id);
                }
                Ok(())
            });
        }
        ui.separator();
        if Mi::new(tr("İşaretçi ekle"))
            .icon(icons::MARKER)
            .shortcut(self.key(Cmd::AddMarker))
            .show(ui)
        {
            self.add_marker();
        }
        let beat_clip = self.ed.primary_clip().filter(|c| c.is_audio() && c.asset().is_some());
        let beat_clip = beat_clip.map(|c| c.id);
        if Mi::new(tr("Ritimleri bul ve işaretle"))
            .icon(icons::BEAT)
            .enabled(beat_clip.is_some(), tr("Bir müzik / ses klibi seçin"))
            .show(ui)
        {
            if let Some(id) = beat_clip {
                self.detect_beats(id);
            }
        }
        ui.separator();
        menu_group(ui, tr("Sekanslar"));
        let list: Vec<(SequenceId, String)> =
            self.ed.project.all_sequences().map(|s| (s.id, s.name.clone())).collect();
        for (id, name) in list {
            if Mi::new(&name).checked(id == active).show(ui) {
                self.switch_to_sequence(id);
            }
        }
        ui.separator();
        if Mi::new(tr("Sekansı sil"))
            .icon(icons::DELETE)
            .enabled(count > 1, tr("Projede tek sekans var"))
            .danger()
            .show(ui)
        {
            self.delete_active_sequence();
        }
    }

    fn view_menu(&mut self, ui: &mut Ui) {
        self.assistant_menu_item(ui);
        menu_group(ui, tr("Önizleme"));
        if Mi::new(tr("Tam ekran önizleme"))
            .icon(icons::FULLSCREEN)
            .shortcut(self.key(Cmd::Fullscreen))
            .show(ui)
        {
            self.preview_fullscreen = !self.preview_fullscreen;
        }
        if Mi::new(tr("Izgara ve güvenli alan")).checked(self.show_grid).show(ui) {
            self.show_grid = !self.show_grid;
        }
        if Mi::new(tr("Cetveller"))
            .checked(self.show_rulers)
            .shortcut(self.key(Cmd::ToggleRulers))
            .show(ui)
        {
            self.show_rulers = !self.show_rulers;
        }
        if Mi::new(tr("Kılavuzları göster")).checked(self.guides_visible).show(ui) {
            self.guides_visible = !self.guides_visible;
        }
        if Mi::new(tr("Kılavuzları kilitle")).checked(self.guides_locked).show(ui) {
            self.guides_locked = !self.guides_locked;
        }
        if Mi::new(tr("Önizlemede yapışma")).checked(self.snap_preview).show(ui) {
            self.snap_preview = !self.snap_preview;
        }
        if Mi::new(tr("Kılavuzları temizle"))
            .enabled(!self.ed.project.guides.is_empty(), tr("Kılavuz yok"))
            .show(ui)
        {
            self.ed.apply(tr("Kılavuzları temizle"), |p| {
                p.guides.clear();
                Ok(())
            });
        }
        if Mi::new(tr("Önizlemede hareket bulanıklığı"))
            .checked(self.prefs.preview_motion_blur)
            .tip(tr("Proje ayarlarında açıksa duraklatılmış önizlemede de uygulanır"))
            .show(ui)
        {
            self.prefs.preview_motion_blur = !self.prefs.preview_motion_blur;
        }
        if Mi::new(tr("Proxy medya kullan")).checked(self.prefs.use_proxies).show(ui) {
            self.prefs.use_proxies = !self.prefs.use_proxies;
            self.frames.clear();
        }
        if Mi::new(tr("Performans katmanı")).checked(self.perf_overlay).show(ui) {
            self.perf_overlay = !self.perf_overlay;
        }
        ui.separator();
        menu_group(ui, tr("Zaman çizelgesi"));
        if Mi::new(tr("Tamamını sığdır")).icon(icons::FIT_TIMELINE).show(ui) {
            self.zoom_to_fit();
        }
        if Mi::new(tr("Keyframe şeritleri"))
            .checked(self.tl.key_lanes)
            .shortcut(self.key(Cmd::ToggleKeyLanes))
            .show(ui)
        {
            self.tl.key_lanes = !self.tl.key_lanes;
        }
        if Mi::new(tr("Lastik bant"))
            .checked(self.tl.rubber_band)
            .shortcut(self.key(Cmd::ToggleRubberBand))
            .show(ui)
        {
            self.tl.rubber_band = !self.tl.rubber_band;
        }
        self.menu_cmd(ui, Cmd::ToggleTrackHeights);
        ui.separator();
        menu_group(ui, tr("Önizleme render'ı"));
        if Mi::new(tr("Ağır bölümleri render et")).shortcut(self.key(Cmd::RenderPreview)).show(ui)
        {
            self.render_preview_range(false);
        }
        if Mi::new(tr("Tümünü render et")).show(ui) {
            self.render_preview_range(true);
        }
        let cached = self.render_cache.len();
        if Mi::new(&format!("{} ({cached})", tr("Önizleme önbelleğini temizle")))
            .enabled(cached > 0, tr("Önbellek boş"))
            .show(ui)
        {
            self.clear_render_cache();
        }
        ui.separator();
        submenu(ui, "", tr("Arayüz ölçeği"), |ui| {
            for cmd in [Cmd::UiZoomIn, Cmd::UiZoomOut, Cmd::UiZoomReset] {
                self.menu_cmd(ui, cmd);
            }
        });
    }

    fn tools_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Ekran kaydı…")).icon(icons::RECORD).show(ui) {
            self.open_record_dialog();
        }
        ui.separator();
        menu_group(ui, tr("Akıllı araçlar"));
        let busy = self.captions.rx.is_some();
        if Mi::new(tr("Otomatik altyazı oluştur…"))
            .icon(icons::CAPTIONS)
            .enabled(!busy, tr("Altyazı işi sürüyor"))
            .tip(tr("whisper.cpp ile yerel konuşma tanıma"))
            .show(ui)
        {
            self.start_auto_captions();
        }
        let primary = self.ed.primary_clip().map(|c| (c.id, c.is_audio(), c.asset().is_some()));
        let video = primary.filter(|(_, a, m)| !a && *m).map(|p| p.0);
        let audio = primary.filter(|(_, a, m)| *a && *m).map(|p| p.0);
        if Mi::new(tr("Sahneleri algıla ve böl"))
            .enabled(video.is_some(), tr("Bir video klibi seçin"))
            .show(ui)
        {
            if let Some(id) = video {
                self.start_scene_detect(id);
            }
        }
        if Mi::new(tr("Ritimleri bul ve işaretle"))
            .icon(icons::BEAT)
            .enabled(audio.is_some(), tr("Bir müzik / ses klibi seçin"))
            .show(ui)
        {
            if let Some(id) = audio {
                self.detect_beats(id);
            }
        }
        let proxies: Vec<regina_core::AssetId> = self
            .lib
            .selected
            .iter()
            .copied()
            .filter(|id| {
                self.ed.project.asset(*id).is_some_and(|a| a.kind == regina_core::MediaKind::Video)
            })
            .collect();
        if Mi::new(tr("Proxy oluştur"))
            .enabled(!proxies.is_empty(), tr("Kütüphanede bir video seçin"))
            .show(ui)
        {
            for id in proxies {
                if let Some(a) = self.ed.project.asset(id).cloned() {
                    self.store.make_proxy(&a);
                }
            }
            self.toasts.info(tr("Proxy oluşturuluyor…"));
        }
        ui.separator();
        menu_group(ui, tr("Gelişmiş"));
        if Mi::new(tr("Betik konsolu")).icon(icons::SCRIPT).show(ui) {
            self.show_script_console();
        }
        if Mi::new(tr("Efekt eklentilerini yeniden tara")).icon(icons::REFRESH).show(ui) {
            self.refresh_effect_plugins();
            self.toasts.info(format!("{} {}", self.effect_plugins.len(), tr("eklenti")));
        }
        let pending = self.queue.pending();
        let label = if pending > 0 {
            format!("{} ({pending})", tr("Dışa aktarma kuyruğu"))
        } else {
            tr("Dışa aktarma kuyruğu").to_string()
        };
        if Mi::new(&label).icon(icons::QUEUE).show(ui) {
            self.show_jobs();
        }
    }

    pub(crate) fn help_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Komut paleti"))
            .icon(icons::COMMAND)
            .shortcut(self.key(Cmd::CommandPalette))
            .show(ui)
        {
            self.palette.show();
        }
        if Mi::new(tr("Kısayollar")).icon(icons::KEYBOARD).show(ui) {
            self.dialogs.shortcuts = true;
        }
        if Mi::new(tr("Kısayol özeti (yazdırılabilir)")).show(ui) {
            self.export_shortcut_sheet();
        }
        if Mi::new(tr("İlk adımlar turunu başlat")).icon(icons::LEARN).show(ui) {
            self.start_tour();
        }
        if Mi::new(tr("Örnek projeyi aç")).show(ui) {
            self.open_sample_project();
        }
        if Mi::new(tr("Kullanım kılavuzu")).show(ui) {
            self.open_user_guide();
        }
        if Mi::new(tr("İpuçlarını yeniden göster"))
            .tip(tr("Daha önce kapatılan bağlamsal ipuçları yeniden gösterilir"))
            .show(ui)
        {
            self.prefs.seen_tips.clear();
            self.prefs.save();
        }
        ui.separator();
        if Mi::new(tr("Sorun bildir…"))
            .tip(tr("Sistem bilgisini panoya kopyalar, günlük klasörünü ve hata bildirim sayfasını açar"))
            .show(ui)
        {
            self.report_issue(ui.ctx());
        }
        if Mi::new(tr("Hakkında")).icon(icons::INFO).show(ui) {
            self.dialogs.about = true;
        }
    }

    /// Komut şu an kullanılamıyorsa nedeni (menüde soluk öğe, palette soluk satır).
    pub(crate) fn cmd_unavailable(&self, cmd: Cmd) -> Option<&'static str> {
        let sel = !self.ed.selection.is_empty();
        let many = self.ed.selection.len() > 1;
        let clip = !self.ed.clipboard.is_empty();
        let range = self.ed.in_point.is_some() && self.ed.out_point.is_some();
        match cmd {
            Cmd::Undo if !self.ed.history.can_undo() => Some(tr("Geri alınacak bir işlem yok")),
            Cmd::Redo if !self.ed.history.can_redo() => Some(tr("Yinelenecek bir işlem yok")),
            Cmd::Paste | Cmd::PasteInsert if !clip => Some(tr("Pano boş")),
            Cmd::PasteAttributes if !clip => Some(tr("Pano boş")),
            Cmd::PasteAttributes if !sel => Some(tr("Önce bir klip seçin")),
            Cmd::Delete
            | Cmd::RippleDelete
            | Cmd::Copy
            | Cmd::Cut
            | Cmd::Duplicate
            | Cmd::Nest
            | Cmd::AddClipMarker
                if !sel =>
            {
                Some(tr("Önce bir klip seçin"))
            }
            Cmd::GroupClips if !many => Some(tr("En az iki klip seçin")),
            Cmd::Lift | Cmd::Extract if !range => Some(tr("Önce giriş ve çıkış noktası koyun")),
            _ => None,
        }
    }

    /// Seçili kliplerin etkinliğini tersine çevirir (ilk klibe göre).
    pub(crate) fn toggle_enabled_selection(&mut self) {
        let enabled = self.ed.primary_clip().map(|c| c.enabled).unwrap_or(true);
        let ids = self.ed.selection.clone();
        let label = if enabled { tr("Devre dışı bırak") } else { tr("Etkinleştir") };
        self.ed.apply(label, |p| {
            for id in &ids {
                if let Some(c) = p.sequence.clip_mut(*id) {
                    c.enabled = !enabled;
                }
            }
            Ok(())
        });
    }

    /// Özellikler panelini öne getirir ve aramaya `query` yazar (ör. "Hız…" menüsü).
    pub(crate) fn focus_inspector_search(&mut self, query: &str) {
        self.insp_search = query.to_string();
        if let Some(d) = self.dock.as_mut() {
            crate::dock::focus_tab(d, crate::dock::Tab::Inspector);
        }
    }

    /// İş merkezini (dışa aktarma kuyruğu dahil) öne getirir (K7).
    pub(crate) fn show_jobs(&mut self) {
        if let Some(d) = self.dock.as_mut() {
            crate::dock::focus_tab(d, crate::dock::Tab::Jobs);
        }
    }

    /// Betik konsolu panelini açar ve öne getirir (K12).
    pub(crate) fn show_script_console(&mut self) {
        if let Some(d) = self.dock.as_mut() {
            if !crate::dock::has_tab(d, crate::dock::Tab::Script) {
                crate::dock::toggle_tab(d, crate::dock::Tab::Script);
            }
            crate::dock::focus_tab(d, crate::dock::Tab::Script);
        }
    }

    /// Sekansı yeni kimliklerle çoğaltır ve kopyaya geçer.
    pub(crate) fn duplicate_sequence(&mut self, id: SequenceId) {
        let base = self
            .ed
            .project
            .sequence_by_id(id)
            .map(|s| format!("{} {}", s.name, tr("kopya")))
            .unwrap_or_default();
        let name = regina_core::seq::unique_sequence_name(&self.ed.project, &base);
        if let Some(new) = self.ed.apply(tr("Sekansı çoğalt"), |p| {
            regina_core::seq::duplicate_sequence(p, id, name.clone())
        }) {
            self.switch_to_sequence(new);
        }
    }

    /// Etkin sekansı siler: önce başka bir sekansa geçilir.
    pub(crate) fn delete_active_sequence(&mut self) {
        let active = self.ed.project.sequence.id;
        let Some(other) = self.ed.project.all_sequences().map(|s| s.id).find(|s| *s != active)
        else {
            return;
        };
        self.switch_to_sequence(other);
        self.delete_sequence(active);
    }

    /// Ad isteme penceresi (yeniden adlandırma, yerleşimi farklı kaydet).
    pub(crate) fn prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(mut p) = self.prompt.take() else { return };
        let mut done = false;
        let mut keep = true;
        egui::Modal::new(egui::Id::unique("text-prompt")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.label(
                egui::RichText::new(&p.title)
                    .size(crate::theme::SIZE_HEADING)
                    .family(crate::theme::semibold()),
            );
            ui.add_space(crate::theme::SPACE_4);
            ui.label(&p.label);
            let r = ui.add(egui::TextEdit::singleline(&mut p.value).desired_width(f32::INFINITY));
            let r = r.accessible_name(&p.label);
            if p.focus {
                r.request_focus();
                p.focus = false;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                done = true;
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                keep = false;
            }
            ui.add_space(crate::theme::SPACE_5);
            let ok = !p.value.trim().is_empty();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let primary = match p.what {
                    PromptFor::SaveLayout => tr("Kaydet"),
                    _ => tr("Yeniden adlandır"),
                };
                if ui
                    .add_enabled_ui(ok, |ui| crate::widgets::primary_button(ui, primary))
                    .inner
                    .clicked()
                {
                    done = true;
                }
                if ui.button(tr("İptal")).clicked() {
                    keep = false;
                }
            });
        });
        let value = p.value.trim().to_string();
        if done && !value.is_empty() {
            match p.what {
                PromptFor::RenameTrack(id) => {
                    self.ed.apply(tr("Yeniden adlandır"), |pr| {
                        let t = pr.sequence.track_mut(id).ok_or(edit::EditError::TrackNotFound)?;
                        t.name = value.clone();
                        Ok(())
                    });
                }
                PromptFor::RenameSequence(id) => {
                    self.ed.apply(tr("Sekansı yeniden adlandır"), |pr| {
                        if pr.sequence.id == id {
                            pr.sequence.name = value.clone();
                        } else if let Some(s) = pr.sequences.iter_mut().find(|s| s.id == id) {
                            s.name = value.clone();
                        }
                        Ok(())
                    });
                }
                PromptFor::SaveLayout => self.save_custom_layout(&value),
            }
        } else if keep && !done {
            self.prompt = Some(p);
        }
    }
}
