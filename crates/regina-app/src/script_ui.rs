//! Betik konsolu (Rhai): projeyi otomatikleştiren betikleri yazma, kaydetme ve çalıştırma.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use egui::RichText;
use regina_engine::script;
use std::path::PathBuf;

pub struct ScriptState {
    pub code: String,
    pub log: Vec<(bool, String)>,
    pub file: Option<PathBuf>,
}

impl Default for ScriptState {
    fn default() -> Self {
        ScriptState { code: script::EXAMPLES[0].1.to_string(), log: Vec::new(), file: None }
    }
}

fn scripts_dir() -> PathBuf {
    if cfg!(test) {
        std::env::temp_dir().join("regina-test-scripts")
    } else {
        crate::prefs::config_dir().join("scripts")
    }
}

impl ReginaApp {
    /// Konsoldaki betiği çalıştırır; tüm değişiklikler tek geri alma adımıdır.
    pub(crate) fn run_script(&mut self) {
        let code = self.script.code.clone();
        let mut report = script::ScriptReport::default();
        self.ed.apply(tr("Betik"), |p| {
            report = script::run(p, &code);
            if report.changed { Ok(()) } else { Err(regina_core::edit::EditError::Nothing) }
        });
        self.ed.last_error = None;
        for l in report.log {
            self.script.log.push((false, l));
        }
        match report.error {
            Some(e) => self.script.log.push((true, e)),
            None => self.script.log.push((
                false,
                format!(
                    "{} {}",
                    icons::CHECK,
                    if report.changed {
                        tr("tamamlandı (Ctrl+Z ile geri alınabilir)")
                    } else {
                        tr("tamamlandı, değişiklik yok")
                    }
                ),
            )),
        }
        let n = self.script.log.len();
        if n > 500 {
            self.script.log.drain(..n - 500);
        }
    }

    /// Betik konsolu paneli (K12): solda düzenleyici ve çıktı, sağda aranabilir işlev listesi.
    pub(crate) fn script_panel_ui(&mut self, ui: &mut egui::Ui) {
        let mut run = false;
        let mut side = ui.available_width() > 620.0;
        egui::Panel::right("script-functions")
            .resizable(false)
            .exact_size(if side { 200.0 } else { 0.0 })
            .show_separator_line(side)
            .show_collapsible(ui, &mut side, |ui| self.script_functions(ui));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("script-examples")
                    .selected_text(tr("Örnekler"))
                    .show_ui(ui, |ui| {
                        for (name, code) in script::EXAMPLES {
                            if ui.selectable_label(false, tr(name)).clicked() {
                                self.script.code = code.to_string();
                                self.script.file = None;
                            }
                        }
                    })
                    .response
                    .accessible_name(tr("Örnek betikler"));
                if ui.button(tr("Aç…")).clicked() {
                    let dir = scripts_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    if let Some(p) = crate::fsdialog::FileDialog::new()
                        .add_filter("Rhai", &["rhai"])
                        .set_directory(&dir)
                        .pick_file()
                    {
                        if let Ok(t) = std::fs::read_to_string(&p) {
                            self.script.code = t;
                            self.script.file = Some(p);
                        }
                    }
                }
                if ui.button(tr("Kaydet…")).clicked() {
                    let dir = scripts_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let target = self.script.file.clone().or_else(|| {
                        crate::fsdialog::FileDialog::new()
                            .add_filter("Rhai", &["rhai"])
                            .set_directory(&dir)
                            .set_file_name("betik.rhai")
                            .save_file()
                    });
                    if let Some(p) = target {
                        match std::fs::write(&p, &self.script.code) {
                            Ok(()) => self.script.file = Some(p),
                            Err(e) => self.toasts.error(e.to_string()),
                        }
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new(format!(
                                "{}  {}  (Ctrl+Enter)",
                                icons::PLAY,
                                tr("Çalıştır")
                            ))
                            .strong(),
                        )
                        .clicked()
                    {
                        run = true;
                    }
                });
            });
            // Satır numaralı düzenleyici: solda sabit genişlikte numara sütunu
            let lines = self.script.code.lines().count().max(1)
                + usize::from(self.script.code.ends_with('\n'));
            let numbers: String =
                (1..=lines.max(14)).map(|n| format!("{n:>3}")).collect::<Vec<_>>().join("\n");
            let resp = egui::ScrollArea::vertical()
                .id_salt("script-editor")
                .max_height((ui.available_height() - 140.0).max(160.0))
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(numbers).monospace().color(theme::text_faint()),
                            )
                            .selectable(false),
                        );
                        let editor = egui::TextEdit::multiline(&mut self.script.code)
                            .code_editor()
                            .desired_rows(14)
                            .desired_width(f32::INFINITY);
                        ui.add(editor).accessible_name(tr("Betik"))
                    })
                    .inner
                })
                .inner;
            if resp.has_focus()
                && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter))
            {
                run = true;
            }
            ui.separator();
            egui::ScrollArea::vertical().max_height(140.0).stick_to_bottom(true).show(ui, |ui| {
                for (is_err, line) in &self.script.log {
                    let col = if *is_err { theme::danger() } else { theme::text() };
                    ui.label(RichText::new(line).monospace().color(col));
                }
            });
            if ui.small_button(tr("Çıktıyı temizle")).clicked() {
                self.script.log.clear();
            }
        });
        if run {
            self.run_script();
        }
    }

    /// Aranabilir işlev listesi; tıklanan işlev düzenleyicinin sonuna eklenir.
    fn script_functions(&mut self, ui: &mut egui::Ui) {
        let id = egui::Id::unique("script-fn-search");
        let mut q = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
        ui.add(
            egui::TextEdit::singleline(&mut q)
                .hint_text(icons::label(icons::SEARCH, tr("İşlev ara")))
                .desired_width(f32::INFINITY),
        )
        .accessible_name(tr("İşlev ara"));
        let ql = q.to_lowercase();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for f in SCRIPT_FUNCTIONS {
                if !ql.is_empty() && !f.to_lowercase().contains(&ql) {
                    continue;
                }
                if ui
                    .add(egui::Button::new(RichText::new(*f).monospace()).frame(false))
                    .on_hover_text(tr("Düzenleyiciye ekle"))
                    .clicked()
                {
                    if !self.script.code.ends_with('\n') && !self.script.code.is_empty() {
                        self.script.code.push('\n');
                    }
                    self.script.code.push_str(f);
                }
            }
        });
        ui.data_mut(|d| d.insert_temp(id, q));
    }
}

/// Betik işlevleri (yan liste; `regina_engine::script` ile aynı adlar).
const SCRIPT_FUNCTIONS: &[&str] = &[
    "clips()",
    "clips_at(sn)",
    "media()",
    "markers()",
    "duration()",
    "fps()",
    "add_marker(sn, ad)",
    "split(sn)",
    "split_clip(id, sn)",
    "delete(id)",
    "move_clip(id, sn)",
    "set_speed(id, hız)",
    "set_volume(id, db)",
    "set_opacity(id, değer)",
    "set_position(id, x, y)",
    "set_scale(id, ölçek)",
    "set_scale_xy(id, x, y)",
    "set_rotation(id, derece)",
    "set_crop(id, sol, üst, sağ, alt)",
    "rename(id, ad)",
    "add_effect(id, ad)",
    "add_text(metin, sn, süre)",
    "add_media(yol, sn)",
    "close_gaps()",
    "print(değer)",
];
