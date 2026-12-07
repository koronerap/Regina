//! Görsel kipinin menü çubuğu ve klavye kısayolları.

use super::dialogs::{self, ImageDialog, NumberKind};
use super::{Tool, canvas};
use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::widgets::{MenuItem as Mi, submenu};
use egui::{Key, Modifiers, Ui};
use regina_image::command::{Direction, ImageCommand};

impl ReginaApp {
    pub(crate) fn image_menu_bar(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tr("Dosya"), |ui| self.image_file_menu(ui));
            ui.menu_button(tr("Düzen"), |ui| self.image_edit_menu(ui));
            ui.menu_button(tr("Görsel"), |ui| self.image_image_menu(ui));
            ui.menu_button(tr("Katman"), |ui| self.image_layer_menu(ui));
            ui.menu_button(tr("Vektör"), |ui| self.image_vector_menu(ui));
            ui.menu_button(tr("Seç"), |ui| self.image_select_menu(ui));
            ui.menu_button(tr("Ayarlar"), |ui| {
                for a in dialogs::adjustments() {
                    let label = if dialogs::is_instant(&a) {
                        tr(a.label()).to_string()
                    } else {
                        format!("{}…", tr(a.label()))
                    };
                    if Mi::new(&label).show(ui) {
                        self.open_adjustment(a);
                    }
                }
            });
            ui.menu_button(tr("Filtre"), |ui| {
                for f in dialogs::filters() {
                    if Mi::new(&format!("{}…", tr(f.label()))).show(ui) {
                        self.open_filter(f);
                    }
                }
                ui.separator();
                if Mi::new(tr("LUT uygula…")).icon(icons::LUT).show(ui) {
                    self.apply_lut_dialog();
                }
                if Mi::new(tr("Sıvılaştır…")).icon(icons::LIQUIFY).shortcut("Ctrl+Shift+X").show(ui)
                {
                    self.begin_liquify();
                }
            });
            ui.menu_button(tr("Görünüm"), |ui| self.image_view_menu(ui));
            ui.menu_button(tr("Yardım"), |ui| self.help_menu(ui));
        });
    }

    fn image_file_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Yeni görsel…")).icon(icons::NEW_FILE).shortcut("Ctrl+N").show(ui) {
            self.new_image_dialog();
        }
        if Mi::new(tr("Görsel aç…")).icon(icons::OPEN_FILE).shortcut("Ctrl+O").show(ui) {
            self.open_image_dialog();
        }
        submenu(ui, "", tr("Son görseller"), |ui| {
            let recent = self.prefs.recent_images.clone();
            if recent.is_empty() {
                let _ = Mi::new(tr("Henüz görsel yok")).enabled(false, "").ui(ui);
            }
            for p in recent.into_iter().take(12) {
                let name =
                    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let tip = p.display().to_string();
                if Mi::new(&name).tip(&tip).show(ui) {
                    self.open_image(&p);
                }
            }
        });
        ui.separator();
        if Mi::new(tr("Kaydet")).icon(icons::SAVE_FILE).shortcut("Ctrl+S").show(ui) {
            self.save_image(false);
        }
        if Mi::new(tr("Farklı kaydet…")).shortcut("Ctrl+Shift+S").show(ui) {
            self.save_image(true);
        }
        if Mi::new(tr("Dışa aktar…")).icon(icons::EXPORT).shortcut("Ctrl+Shift+E").show(ui) {
            self.export_image();
        }
        ui.separator();
        submenu(ui, icons::ACTIONS, tr("Eylemler"), |ui| {
            if self.img.recording.is_some() {
                if Mi::new(tr("Kaydı durdur")).icon(icons::STOP).show(ui) {
                    self.stop_action_recording();
                }
            } else if Mi::new(tr("Yeni eylem kaydet")).icon(icons::RECORD).show(ui) {
                self.start_action_recording();
            }
            let names: Vec<String> =
                self.img.actions.actions.iter().map(|a| a.name.clone()).collect();
            if !names.is_empty() {
                ui.separator();
            }
            let can = self.img.tab().is_some() && self.img.recording.is_none();
            for (i, n) in names.iter().enumerate() {
                if Mi::new(n).icon(icons::PLAY).enabled(can, tr("Önce bir görsel açın")).show(ui)
                {
                    self.play_action(i);
                }
            }
        });
        if Mi::new(tr("Toplu işlem…")).icon(icons::BATCH).show(ui) {
            self.image_batch_dialog();
        }
        ui.separator();
        if Mi::new(tr("Görseli kapat")).shortcut("Ctrl+W").show(ui) {
            if let Some(i) = self.img.active {
                self.close_image(i);
            }
        }
        if Mi::new(tr("Video projesine dön")).icon(icons::PROJECT).show(ui) {
            self.img.active = None;
            self.wave.active = None;
            self.daw.active = None;
        }
    }

    fn image_edit_menu(&mut self, ui: &mut Ui) {
        let (undo, redo) = self
            .img
            .tab()
            .map(|t| {
                (t.history.undo_label().map(String::from), t.history.redo_label().map(String::from))
            })
            .unwrap_or((None, None));
        let undo_label = match &undo {
            Some(l) => format!("{} {}", tr("Geri al:"), crate::i18n::tr_str(l)),
            None => tr("Geri al").to_string(),
        };
        if Mi::new(&undo_label)
            .icon(icons::UNDO)
            .shortcut("Ctrl+Z")
            .enabled(undo.is_some(), tr("Geri alınacak adım yok"))
            .show(ui)
        {
            self.image_undo();
        }
        let redo_label = match &redo {
            Some(l) => format!("{} {}", tr("Yinele:"), crate::i18n::tr_str(l)),
            None => tr("Yinele").to_string(),
        };
        if Mi::new(&redo_label)
            .icon(icons::REDO)
            .shortcut("Ctrl+Shift+Z")
            .enabled(redo.is_some(), tr("Yinelenecek adım yok"))
            .show(ui)
        {
            self.image_redo();
        }
        ui.separator();
        if Mi::new(tr("Kes")).shortcut("Ctrl+X").show(ui) {
            self.image_copy(ui.ctx(), true);
        }
        if Mi::new(tr("Kopyala")).icon(icons::COPY).shortcut("Ctrl+C").show(ui) {
            self.image_copy(ui.ctx(), false);
        }
        if Mi::new(tr("Yeni katman olarak yapıştır")).icon(icons::PASTE).shortcut("Ctrl+V").show(ui)
        {
            self.image_paste();
        }
        ui.separator();
        if Mi::new(tr("Ön plan rengiyle doldur"))
            .icon(icons::TOOL_BUCKET)
            .shortcut("Alt+Backspace")
            .show(ui)
        {
            let c = self.img.fg;
            self.image_run1(ImageCommand::Fill { color: c, opacity: None, layer: None });
        }
        if Mi::new(tr("Arka plan rengiyle doldur")).shortcut("Ctrl+Backspace").show(ui) {
            let c = self.img.bg;
            self.image_run1(ImageCommand::Fill { color: c, opacity: None, layer: None });
        }
        let has_sel = self.img.tab().is_some_and(|t| t.doc.selection.is_some());
        if Mi::new(tr("İçerik duyarlı dolgu"))
            .icon(icons::CONTENT_FILL)
            .shortcut("Shift+F5")
            .enabled(has_sel, tr("Önce doldurulacak bölgeyi seçin"))
            .show(ui)
        {
            self.image_run1(ImageCommand::ContentAwareFill { margin: None, layer: None });
        }
        if Mi::new(tr("Seçimi sil")).icon(icons::DELETE).shortcut("Delete").show(ui) {
            self.image_run1(ImageCommand::Clear { layer: None });
        }
    }

    fn image_image_menu(&mut self, ui: &mut Ui) {
        let (w, h) = self.img.tab().map(|t| (t.doc.width, t.doc.height)).unwrap_or((1, 1));
        if Mi::new(tr("Görsel boyutu…")).shortcut("Ctrl+Alt+I").show(ui) {
            self.img.dialog = Some(ImageDialog::ImageSize { w, h, keep: true, orig: (w, h) });
        }
        if Mi::new(tr("Tuval boyutu…")).shortcut("Ctrl+Alt+C").show(ui) {
            self.img.dialog = Some(ImageDialog::CanvasSize { w, h, anchor: Default::default() });
        }
        let has_sel = self.img.tab().is_some_and(|t| t.doc.selection.is_some());
        if Mi::new(tr("Seçime kırp")).icon(icons::CROP).enabled(has_sel, tr("Seçim yok")).show(ui)
        {
            self.image_run1(ImageCommand::CropToSelection);
            self.image_fit();
        }
        ui.separator();
        if Mi::new(tr("90° saat yönünde döndür")).icon(icons::ROTATE_CW).show(ui) {
            self.image_run1(ImageCommand::Rotate { quarters: 1 });
            self.image_fit();
        }
        if Mi::new(tr("90° saat yönünün tersine döndür")).icon(icons::ROTATE_CCW).show(ui) {
            self.image_run1(ImageCommand::Rotate { quarters: 3 });
            self.image_fit();
        }
        if Mi::new(tr("180° döndür")).show(ui) {
            self.image_run1(ImageCommand::Rotate { quarters: 2 });
        }
        if Mi::new(tr("Yatay çevir")).icon(icons::FLIP_H).show(ui) {
            self.image_run1(ImageCommand::Flip { horizontal: true, layer: None });
        }
        if Mi::new(tr("Dikey çevir")).icon(icons::FLIP_V).show(ui) {
            self.image_run1(ImageCommand::Flip { horizontal: false, layer: None });
        }
        ui.separator();
        if Mi::new(tr("Düzleştir")).show(ui) {
            self.image_run1(ImageCommand::Flatten);
        }
    }

    fn image_layer_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Yeni katman")).icon(icons::PLUS).shortcut("Ctrl+Shift+N").show(ui) {
            self.image_run1(ImageCommand::NewLayer { name: None, fill: None });
        }
        if Mi::new(tr("Yeni grup")).icon(icons::LAYER_GROUP).show(ui) {
            self.image_run1(ImageCommand::NewGroup { name: None });
        }
        submenu(ui, icons::SOLID_COLOR, tr("Yeni dolgu katmanı"), |ui| {
            if Mi::new(tr("Düz renk")).show(ui) {
                let c = self.img.fg;
                self.image_run1(ImageCommand::AddFill {
                    fill: regina_image::Fill::Solid { color: c },
                    name: None,
                });
            }
            if Mi::new(tr("Degrade")).show(ui) {
                let (w, h) = self
                    .img
                    .tab()
                    .map(|t| (t.doc.width as f32, t.doc.height as f32))
                    .unwrap_or((1.0, 1.0));
                let (start, end) = (self.img.fg, self.img.bg);
                self.image_run1(ImageCommand::AddFill {
                    fill: regina_image::Fill::Gradient {
                        kind: Default::default(),
                        from: (0.0, h / 2.0),
                        to: (w, h / 2.0),
                        start,
                        end,
                    },
                    name: None,
                });
            }
        });
        submenu(ui, icons::ADJUSTMENT, tr("Yeni ayar katmanı"), |ui| {
            for a in super::dialogs::adjustments() {
                if Mi::new(tr(a.label())).show(ui) {
                    self.image_run1(ImageCommand::AddAdjustmentLayer {
                        adjustment: a,
                        name: None,
                        clip: false,
                    });
                }
            }
        });
        if Mi::new(tr("Katman stili…")).icon(icons::EFFECT).show(ui) {
            self.open_layer_style();
        }
        if Mi::new(tr("Katmanı çoğalt")).icon(icons::COPY).shortcut("Ctrl+J").show(ui) {
            self.image_run1(ImageCommand::DuplicateLayer { layer: None });
        }
        if Mi::new(tr("Katmanı sil")).icon(icons::DELETE).show(ui) {
            self.image_run1(ImageCommand::DeleteLayer { layer: None });
        }
        ui.separator();
        if Mi::new(tr("Aşağı birleştir")).shortcut("Ctrl+E").show(ui) {
            self.image_run1(ImageCommand::MergeDown { layer: None });
        }
        if Mi::new(tr("Rasterleştir")).show(ui) {
            self.image_run1(ImageCommand::RasterizeLayer { layer: None });
        }
        if Mi::new(tr("Grubu çöz")).show(ui) {
            self.image_run1(ImageCommand::Ungroup { layer: None });
        }
        ui.separator();
        submenu(ui, icons::MASK, tr("Katman maskesi"), |ui| {
            if Mi::new(tr("Tümünü göster")).show(ui) {
                self.image_run1(ImageCommand::AddMask {
                    layer: None,
                    from_selection: false,
                    hide: false,
                });
            }
            if Mi::new(tr("Tümünü gizle")).show(ui) {
                self.image_run1(ImageCommand::AddMask {
                    layer: None,
                    from_selection: false,
                    hide: true,
                });
            }
            if Mi::new(tr("Seçimi göster")).show(ui) {
                self.image_run1(ImageCommand::AddMask {
                    layer: None,
                    from_selection: true,
                    hide: false,
                });
            }
            ui.separator();
            if Mi::new(tr("Maskeyi uygula")).show(ui) {
                self.image_run1(ImageCommand::DeleteMask { layer: None, apply: true });
            }
            if Mi::new(tr("Maskeyi sil")).show(ui) {
                self.image_run1(ImageCommand::DeleteMask { layer: None, apply: false });
            }
        });
        submenu(ui, "", tr("Sıra"), |ui| {
            for (label, d, key) in [
                (tr("En üste getir"), Direction::Top, "Ctrl+Shift+]"),
                (tr("Yukarı taşı"), Direction::Up, "Ctrl+]"),
                (tr("Aşağı taşı"), Direction::Down, "Ctrl+["),
                (tr("En alta gönder"), Direction::Bottom, "Ctrl+Shift+["),
            ] {
                if Mi::new(label).shortcut(key).show(ui) {
                    self.image_run1(ImageCommand::MoveLayer { layer: None, direction: d });
                }
            }
        });
        submenu(ui, "", tr("Katmanı dönüştür"), |ui| {
            if Mi::new(tr("Serbest dönüştür")).shortcut("Ctrl+T").show(ui) {
                self.begin_free_transform();
            }
            if Mi::new(tr("Perspektif")).icon(icons::PERSPECTIVE).show(ui) {
                self.begin_transform_mode(super::canvas::XformMode::Perspective);
            }
            if Mi::new(tr("Çarpıt")).icon(icons::WARP).show(ui) {
                self.begin_transform_mode(super::canvas::XformMode::Warp);
            }
            if Mi::new(tr("Yatay çevir")).icon(icons::FLIP_H).show(ui) {
                self.image_run1(ImageCommand::Flip {
                    horizontal: true,
                    layer: Some("active".into()),
                });
            }
            if Mi::new(tr("Dikey çevir")).icon(icons::FLIP_V).show(ui) {
                self.image_run1(ImageCommand::Flip {
                    horizontal: false,
                    layer: Some("active".into()),
                });
            }
        });
        ui.separator();
        if Mi::new(tr("Dosyadan görsel yerleştir…")).icon(icons::IMPORT).show(ui) {
            self.image_place_dialog();
        }
        // Ortak varlık kütüphanesi: video projesindeki görseller
        let assets: Vec<(String, std::path::PathBuf)> = self
            .ed
            .project
            .media
            .iter()
            .filter(|a| a.kind == regina_core::MediaKind::Image)
            .map(|a| (a.name.clone(), a.path.clone()))
            .collect();
        submenu(ui, icons::IMAGE, tr("Kütüphaneden yerleştir"), |ui| {
            if assets.is_empty() {
                let _ = Mi::new(tr("Projede görsel yok")).enabled(false, "").ui(ui);
            }
            for (name, path) in assets {
                if Mi::new(&name).tip(&path.display().to_string()).show(ui) {
                    self.image_run1(ImageCommand::PlaceImage {
                        path: path.display().to_string(),
                        x: None,
                        y: None,
                        name: Some(name),
                    });
                }
            }
        });
    }

    fn image_select_menu(&mut self, ui: &mut Ui) {
        if Mi::new(tr("Tümü")).icon(icons::SELECT_ALL).shortcut("Ctrl+A").show(ui) {
            self.image_run1(ImageCommand::SelectAll);
        }
        if Mi::new(tr("Seçimi kaldır")).icon(icons::SELECT_NONE).shortcut("Ctrl+D").show(ui) {
            self.image_run1(ImageCommand::SelectNone);
        }
        if Mi::new(tr("Ters çevir")).icon(icons::SELECT_INVERT).shortcut("Ctrl+Shift+I").show(ui) {
            self.image_run1(ImageCommand::SelectInvert);
        }
        ui.separator();
        if Mi::new(tr("Katman saydamlığından")).show(ui) {
            self.image_run1(ImageCommand::SelectLayerAlpha {
                layer: None,
                mode: Default::default(),
            });
        }
        if Mi::new(tr("Yumuşat…")).shortcut("Shift+F6").show(ui) {
            self.img.dialog = Some(ImageDialog::Number { kind: NumberKind::Feather, value: 4.0 });
        }
        if Mi::new(tr("Büyüt / daralt…")).show(ui) {
            self.img.dialog = Some(ImageDialog::Number { kind: NumberKind::Grow, value: 4.0 });
        }
        ui.separator();
        let has_sel = self.img.tab().is_some_and(|t| t.doc.selection.is_some());
        if Mi::new(tr("Kenarı iyileştir…"))
            .icon(icons::REFINE_EDGE)
            .shortcut("Ctrl+Alt+R")
            .enabled(has_sel, tr("Önce iyileştirilecek bir seçim yapın"))
            .show(ui)
        {
            self.open_refine_edge();
        }
        let qm = self.img.tab().is_some_and(|t| t.quick_mask);
        if Mi::new(tr("Hızlı maske kipi"))
            .icon(icons::QUICK_MASK)
            .shortcut("Q")
            .checked(qm)
            .show(ui)
        {
            self.toggle_quick_mask();
        }
    }

    fn image_view_menu(&mut self, ui: &mut Ui) {
        self.assistant_menu_item(ui);
        if Mi::new(tr("Yakınlaştır")).icon(icons::PLUS).shortcut("Ctrl+=").show(ui) {
            self.image_zoom(true);
        }
        if Mi::new(tr("Uzaklaştır")).icon(icons::MINUS).shortcut("Ctrl+-").show(ui) {
            self.image_zoom(false);
        }
        if Mi::new(tr("Pencereye sığdır")).icon(icons::FIT).shortcut("Ctrl+0").show(ui) {
            self.image_fit();
        }
        if Mi::new(tr("Gerçek boyut")).shortcut("Ctrl+1").show(ui) {
            if let Some(t) = self.img.tab_mut() {
                t.zoom = 1.0;
                t.pan = egui::Vec2::ZERO;
            }
        }
        ui.separator();
        let v = self.img.view_opts;
        if Mi::new(tr("Cetveller")).icon(icons::RULER).shortcut("Ctrl+R").checked(v.rulers).show(ui)
        {
            self.img.view_opts.rulers = !v.rulers;
        }
        if Mi::new(tr("Kılavuzlar")).shortcut("Ctrl+;").checked(v.guides).show(ui) {
            self.img.view_opts.guides = !v.guides;
        }
        if Mi::new(tr("Piksel ızgarası"))
            .icon(icons::PIXEL_GRID)
            .shortcut("Ctrl+'")
            .checked(v.pixel_grid)
            .show(ui)
        {
            self.img.view_opts.pixel_grid = !v.pixel_grid;
        }
        if Mi::new(tr("Kılavuzlara yasla")).shortcut("Ctrl+Shift+;").checked(v.snap).show(ui) {
            self.img.view_opts.snap = !v.snap;
        }
        let has_guides = self.img.tab().is_some_and(|t| !t.doc.guides.is_empty());
        if Mi::new(tr("Kılavuzları temizle"))
            .enabled(has_guides, tr("Belgede kılavuz yok"))
            .show(ui)
        {
            self.image_run1(ImageCommand::ClearGuides);
        }
    }

    pub(crate) fn image_place_dialog(&mut self) {
        let dlg = crate::fsdialog::FileDialog::new()
            .set_title(tr("Görsel yerleştir"))
            .add_filter(tr("Görsel"), &regina_raster::io::READ_EXTENSIONS);
        if let Some(p) = dlg.pick_file() {
            self.image_run1(ImageCommand::PlaceImage {
                path: p.display().to_string(),
                x: None,
                y: None,
                name: None,
            });
        }
    }

    pub(crate) fn image_undo(&mut self) {
        if let Some(t) = self.img.tab_mut() {
            if let Some(l) = t.undo() {
                self.toasts.info(format!("{} {}", tr("Geri alındı:"), crate::i18n::tr_str(&l)));
            }
        }
    }

    pub(crate) fn image_redo(&mut self) {
        if let Some(t) = self.img.tab_mut() {
            if let Some(l) = t.redo() {
                self.toasts.info(format!("{} {}", tr("Yinelendi:"), crate::i18n::tr_str(&l)));
            }
        }
    }

    pub(crate) fn image_fit(&mut self) {
        if let Some(t) = self.img.tab_mut() {
            t.fit_pending = true;
        }
    }

    pub(crate) fn image_zoom(&mut self, up: bool) {
        if let Some(t) = self.img.tab_mut() {
            t.zoom = canvas::zoom_step(t.zoom, up);
        }
    }

    /// Görsel kipinin kısayolları. İşlenmeyen genel kısayollar (komut paleti, tam ekran)
    /// video tuş haritasına bırakılır.
    pub(crate) fn image_shortcuts(&mut self, ctx: &egui::Context, events: &[(Key, Modifiers)]) {
        // Boşluk basılıyken El aracı
        let space = ctx.input(|i| i.key_down(Key::Space));
        let text_focus = ctx.egui_wants_keyboard_input();
        self.img.space_pan = space && !text_focus;
        if self.img.dialog.is_some() {
            return;
        }
        for &(key, m) in events {
            let cmd = m.command;
            let handled = if cmd {
                self.image_ctrl_key(ctx, key, m)
            } else if text_focus {
                false
            } else {
                self.image_plain_key(key, m)
            };
            if handled {
                if cmd {
                    ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(m, key)));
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

    fn image_ctrl_key(&mut self, ctx: &egui::Context, key: Key, m: Modifiers) -> bool {
        if self.vector_ctrl_key(key, m) {
            return true;
        }
        let shift = m.shift;
        match key {
            Key::Z if shift => self.image_redo(),
            Key::Z => self.image_undo(),
            Key::Y => self.image_redo(),
            Key::S if shift => {
                self.save_image(true);
            }
            Key::S => {
                self.save_image(false);
            }
            Key::E if shift => self.export_image(),
            Key::E => self.image_run1(ImageCommand::MergeDown { layer: None }),
            Key::O => self.open_image_dialog(),
            Key::N if shift => self.image_run1(ImageCommand::NewLayer { name: None, fill: None }),
            Key::N => self.new_image_dialog(),
            Key::W => {
                if let Some(i) = self.img.active {
                    self.close_image(i);
                }
            }
            Key::A => self.image_run1(ImageCommand::SelectAll),
            Key::D => self.image_run1(ImageCommand::SelectNone),
            Key::I if shift => self.image_run1(ImageCommand::SelectInvert),
            Key::C => self.image_copy(ctx, false),
            Key::X if shift => self.begin_liquify(),
            Key::R if m.alt => self.open_refine_edge(),
            Key::R if !shift => self.img.view_opts.rulers = !self.img.view_opts.rulers,
            Key::Semicolon if shift => self.img.view_opts.snap = !self.img.view_opts.snap,
            Key::Semicolon => self.img.view_opts.guides = !self.img.view_opts.guides,
            Key::Quote => self.img.view_opts.pixel_grid = !self.img.view_opts.pixel_grid,
            Key::X => self.image_copy(ctx, true),
            Key::V => self.image_paste(),
            Key::J => self.image_run1(ImageCommand::DuplicateLayer { layer: None }),
            Key::T => self.begin_free_transform(),
            Key::Backspace => {
                let c = self.img.bg;
                self.image_run1(ImageCommand::Fill { color: c, opacity: None, layer: None });
            }
            Key::Num0 => self.image_fit(),
            Key::Num1 => {
                if let Some(t) = self.img.tab_mut() {
                    t.zoom = 1.0;
                    t.pan = egui::Vec2::ZERO;
                }
            }
            Key::Equals | Key::Plus => self.image_zoom(true),
            Key::Minus => self.image_zoom(false),
            Key::CloseBracket => self.image_run1(ImageCommand::MoveLayer {
                layer: None,
                direction: if shift { Direction::Top } else { Direction::Up },
            }),
            Key::OpenBracket => self.image_run1(ImageCommand::MoveLayer {
                layer: None,
                direction: if shift { Direction::Bottom } else { Direction::Down },
            }),
            _ => return false,
        }
        true
    }

    fn image_plain_key(&mut self, key: Key, m: Modifiers) -> bool {
        // Araç kısayolları; aynı tuş grubun diğer aracına geçer. Önce etkin persona'nın
        // araçları; yoksa aracın persona'sına geçilir.
        if !m.alt && !m.shift {
            let persona = self.img.persona;
            let mut group: Vec<Tool> =
                persona.tools().iter().copied().filter(|t| t.key() == key).collect();
            if group.is_empty() {
                group = Tool::ALL.into_iter().filter(|t| t.key() == key).collect();
            }
            if !group.is_empty() {
                let cur = self.img.tool;
                let next = match group.iter().position(|t| *t == cur) {
                    Some(i) => group[(i + 1) % group.len()],
                    None => group[0],
                };
                if !self.img.persona.tools().contains(&next) {
                    self.set_persona(next.home());
                }
                self.img.tool = next;
                return true;
            }
        }
        if self.vector_plain_key(key, m) {
            return true;
        }
        match key {
            Key::Q if !m.alt && !m.shift => self.toggle_quick_mask(),
            Key::F5 if m.shift => {
                if self.img.tab().is_some_and(|t| t.doc.selection.is_some()) {
                    self.image_run1(ImageCommand::ContentAwareFill { margin: None, layer: None });
                } else {
                    self.toasts.warn(tr("Önce doldurulacak bölgeyi seçin"));
                }
            }
            Key::X if !m.alt => std::mem::swap(&mut self.img.fg, &mut self.img.bg),
            Key::D => {
                self.img.fg = [0, 0, 0, 255];
                self.img.bg = [255, 255, 255, 255];
            }
            Key::Delete | Key::Backspace if m.alt => {
                let c = self.img.fg;
                self.image_run1(ImageCommand::Fill { color: c, opacity: None, layer: None });
            }
            Key::Delete | Key::Backspace => self.image_run1(ImageCommand::Clear { layer: None }),
            Key::OpenBracket | Key::CloseBracket => {
                let up = key == Key::CloseBracket;
                let liquify = self.img.tab().is_some_and(|t| t.liquify.is_some());
                let o = &mut self.img.opts;
                let size = match self.img.tool {
                    _ if liquify => &mut o.liquify_size,
                    Tool::Eraser => &mut o.eraser.size,
                    t if t.is_retouch() => &mut o.retouch.size,
                    _ => &mut o.brush.size,
                };
                let step = (*size * 0.15).max(1.0);
                *size = if up { *size + step } else { *size - step }.clamp(1.0, 2000.0);
            }
            Key::Enter if self.img.tab().is_some_and(|t| t.liquify.is_some()) => {
                self.apply_liquify()
            }
            Key::Escape if self.img.tab().is_some_and(|t| t.liquify.is_some()) => {
                self.cancel_liquify()
            }
            Key::Enter if self.img.tab().is_some_and(|t| t.xform.is_some()) => {
                self.apply_free_transform()
            }
            Key::Escape if self.img.tab().is_some_and(|t| t.xform.is_some()) => {
                self.cancel_free_transform()
            }
            Key::Enter if self.img.tool == Tool::Crop => self.apply_crop(),
            Key::Escape => {
                if let Some(t) = self.img.tab_mut() {
                    if t.crop_rect.take().is_none() {
                        t.drag = canvas::Drag::None;
                    }
                    t.touch();
                }
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
                if self.img.tool == Tool::Move =>
            {
                let s = if m.shift { 10 } else { 1 };
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-s, 0),
                    Key::ArrowRight => (s, 0),
                    Key::ArrowUp => (0, -s),
                    _ => (0, s),
                };
                self.image_run1(ImageCommand::OffsetLayer { layer: None, dx, dy });
            }
            _ => return false,
        }
        true
    }
}
