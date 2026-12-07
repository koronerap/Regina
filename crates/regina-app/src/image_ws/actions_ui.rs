//! Eylemler paneli (kayıt / oynatma) ve toplu işlem penceresi.
//!
//! Kayıt açıkken etkin görselde çalışan her komut (menü, panel, araç) eyleme eklenir; fırça
//! vuruşları komut değil piksel anlık görüntüsü olduğu için kaydedilmez. Eylemler
//! `<ayar klasörü>/eylemler.ractions` dosyasında saklanır.

use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::widgets::{self, UiExt};
use crate::{icons, theme};
use egui::{RichText, Ui};
use regina_image::actions::{self, Action, ActionSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Toplu işlem çıktı biçimleri; ilki "girdiyle aynı".
pub const FORMATS: [&str; 9] = ["", "png", "jpg", "webp", "tif", "bmp", "gif", "rimage", "ora"];

/// Toplu işlem ayarları.
#[derive(Clone, Debug)]
pub struct BatchDialog {
    pub files: Vec<PathBuf>,
    pub out: Option<PathBuf>,
    /// Eylem kümesindeki sıra.
    pub action: usize,
    /// `FORMATS` sırası.
    pub format: usize,
    pub quality: u8,
}

/// Süren toplu işlem.
pub struct BatchJob {
    pub total: usize,
    pub done: Arc<AtomicUsize>,
    pub cancel: Arc<AtomicBool>,
    pub rx: std::sync::mpsc::Receiver<Vec<(PathBuf, Result<PathBuf, String>)>>,
}

/// Eylem kümesinin dosyası.
pub fn actions_path() -> PathBuf {
    crate::prefs::config_dir().join("eylemler.ractions")
}

/// Kayıtlı eylemler (testlerde kullanıcı dosyası okunmaz).
pub fn load_actions() -> ActionSet {
    if cfg!(test) {
        return ActionSet::default();
    }
    ActionSet::load(&actions_path()).unwrap_or_default()
}

impl ReginaApp {
    fn save_actions(&mut self) {
        if cfg!(test) {
            return;
        }
        if let Err(e) = self.img.actions.save(&actions_path()) {
            self.toasts.warn(e);
        }
    }

    /// Yeni eylem kaydını başlatır.
    pub(crate) fn start_action_recording(&mut self) {
        let name = self.img.actions.unique_name(tr("Eylem"));
        self.img.recording = Some(Action::new(name));
        for t in &mut self.img.tabs {
            t.journal.clear();
            t.journaling = true;
        }
    }

    /// Kaydı bitirir; boş değilse eylem kümesine ekler ve seçer.
    pub(crate) fn stop_action_recording(&mut self) {
        self.drain_action_journal();
        for t in &mut self.img.tabs {
            t.journaling = false;
        }
        let Some(a) = self.img.recording.take() else { return };
        if a.steps.is_empty() {
            self.toasts.info(tr("Kayıt boş; eylem eklenmedi"));
            return;
        }
        self.img.actions.actions.push(a);
        self.img.action_sel = Some(self.img.actions.actions.len() - 1);
        self.save_actions();
    }

    /// Sekmelerin bu karede çalıştırdığı komutları kayda aktarır (kayıt yoksa atar).
    pub(crate) fn drain_action_journal(&mut self) {
        let rec = &mut self.img.recording;
        for t in &mut self.img.tabs {
            if t.journal.is_empty() {
                continue;
            }
            let steps = std::mem::take(&mut t.journal);
            if let Some(a) = rec.as_mut() {
                a.steps.extend(steps);
            }
        }
    }

    /// Eylemi etkin görsele tek geçmiş adımı olarak uygular.
    pub(crate) fn play_action(&mut self, i: usize) {
        let Some(a) = self.img.actions.actions.get(i).cloned() else { return };
        if self.img.recording.is_some() {
            self.toasts.warn(tr("Kayıt sürerken eylem oynatılamaz"));
            return;
        }
        let Some(tab) = self.img.tab_mut() else {
            self.toasts.warn(tr("Önce bir görsel açın"));
            return;
        };
        if a.steps.is_empty() {
            self.toasts.warn(tr("Eylem boş"));
            return;
        }
        let r = tab.run_labeled(&a.name, a.steps);
        tab.journal.clear();
        if let Err(e) = r {
            self.toasts.warn(format!("{}: {}", a.name, tr_str(&e)));
        }
    }

    fn import_actions(&mut self) {
        let Some(p) = crate::fsdialog::FileDialog::new()
            .set_title(tr("Eylemleri içe aktar"))
            .add_filter(tr("Regina eylemleri"), &[actions::EXTENSION, "json"])
            .pick_file()
        else {
            return;
        };
        match ActionSet::load(&p) {
            Ok(set) => {
                let n = self.img.actions.merge(set);
                self.toasts.info(format!("{n} {}", tr("eylem içe aktarıldı")));
                self.save_actions();
            }
            Err(e) => self.toasts.warn(e),
        }
    }

    fn export_actions(&mut self) {
        let Some(p) = crate::fsdialog::FileDialog::new()
            .set_title(tr("Eylemleri dışa aktar"))
            .add_filter(tr("Regina eylemleri"), &[actions::EXTENSION])
            .set_file_name("eylemler.ractions")
            .save_file()
        else {
            return;
        };
        let p = if p.extension().is_none() { p.with_extension(actions::EXTENSION) } else { p };
        match self.img.actions.save(&p) {
            Ok(()) => self.toasts.info(format!("{} {}", tr("Kaydedildi:"), p.display())),
            Err(e) => self.toasts.warn(e),
        }
    }

    /// Eylemler bölümü.
    pub(crate) fn image_actions_ui(&mut self, ui: &mut Ui) {
        self.drain_action_journal();
        let mut play: Option<usize> = None;
        let mut delete: Option<usize> = None;
        let mut del_step: Option<(usize, usize)> = None;
        let mut rename: Option<(usize, String)> = None;
        let recording = self.img.recording.is_some();
        ui.horizontal(|ui| {
            if recording {
                let n = self.img.recording.as_ref().map_or(0, |a| a.steps.len());
                ui.label(
                    RichText::new(format!("{}  {} ({n})", icons::RECORD, tr("Kaydediliyor")))
                        .color(theme::danger()),
                );
                if widgets::icon_small(ui, icons::STOP, tr("Kaydı durdur")).clicked() {
                    self.stop_action_recording();
                }
            } else {
                if widgets::icon_small(ui, icons::RECORD, tr("Yeni eylem kaydet")).clicked() {
                    self.start_action_recording();
                }
                let sel = self.img.action_sel.filter(|i| *i < self.img.actions.actions.len());
                let can_play = sel.is_some() && self.img.tab().is_some();
                let r = ui.add_enabled_ui(can_play, |ui| {
                    widgets::icon_small(ui, icons::PLAY, tr("Seçili eylemi oynat"))
                });
                if r.inner.clicked() {
                    play = sel;
                }
                let r = ui.add_enabled_ui(sel.is_some(), |ui| {
                    widgets::icon_small(ui, icons::DELETE, tr("Seçili eylemi sil"))
                });
                if r.inner.clicked() {
                    delete = sel;
                }
                if widgets::icon_small(ui, icons::IMPORT, tr("Eylemleri içe aktar…")).clicked() {
                    self.import_actions();
                }
                if !self.img.actions.actions.is_empty()
                    && widgets::icon_small(ui, icons::EXPORT, tr("Eylemleri dışa aktar…")).clicked()
                {
                    self.export_actions();
                }
                if widgets::icon_small(ui, icons::BATCH, tr("Toplu işlem…")).clicked() {
                    self.image_batch_dialog();
                }
            }
        });
        if self.img.actions.actions.is_empty() && !recording {
            ui.label(
                RichText::new(tr(
                    "Kayda basın, görsele uygulayacağınız ayar, filtre ve boyut işlemleri eyleme eklenir; sonra tek tıkla ya da toplu işlemle yeniden uygulayın",
                ))
                .size(theme::SIZE_SMALL)
                .color(theme::text_dim()),
            );
        }
        let sel = self.img.action_sel;
        let mut new_sel: Option<usize> = None;
        for (i, a) in self.img.actions.actions.iter().enumerate() {
            let on = sel == Some(i);
            let id = ui.make_persistent_id(("img-action", i));
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                .show_header(ui, |ui| {
                    let r = ui.add(egui::Button::selectable(
                        on,
                        format!("{}  {}  ({})", icons::ACTIONS, a.name, a.steps.len()),
                    ));
                    if r.clicked() {
                        new_sel = Some(i);
                    }
                    if r.double_clicked() {
                        play = Some(i);
                    }
                    r.context_menu(|ui| {
                        let mut name = a.name.clone();
                        let l = ui.label(tr("Ad"));
                        if ui.text_edit_singleline(&mut name).labelled_by(l.id).changed() {
                            rename = Some((i, name));
                        }
                        if ui.button(tr("Sil")).clicked() {
                            delete = Some(i);
                            ui.close();
                        }
                    });
                })
                .body(|ui| {
                    for (k, s) in a.steps.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(tr_str(&regina_image::command::label_for(
                                    std::slice::from_ref(s),
                                )))
                                .size(theme::SIZE_SMALL),
                            );
                            if widgets::icon_small(ui, icons::CLOSE, tr("Adımı sil")).clicked() {
                                del_step = Some((i, k));
                            }
                        });
                    }
                });
        }
        if new_sel.is_some() {
            self.img.action_sel = new_sel;
        }
        let mut changed = false;
        if let Some((i, name)) = rename {
            if let Some(a) = self.img.actions.actions.get_mut(i) {
                if !name.trim().is_empty() {
                    a.name = name;
                    changed = true;
                }
            }
        }
        if let Some((i, k)) = del_step {
            if let Some(a) = self.img.actions.actions.get_mut(i) {
                if k < a.steps.len() {
                    a.steps.remove(k);
                    changed = true;
                }
            }
        }
        if let Some(i) = delete {
            if i < self.img.actions.actions.len() {
                self.img.actions.actions.remove(i);
                self.img.action_sel = None;
                changed = true;
            }
        }
        if changed {
            self.save_actions();
        }
        if let Some(i) = play {
            self.play_action(i);
        }
        if let Some(job) = &self.img.batch {
            let d = job.done.load(Ordering::Relaxed);
            ui.horizontal(|ui| {
                ui.add(
                    egui::ProgressBar::new(d as f32 / job.total.max(1) as f32)
                        .text(format!("{} {d}/{}", tr("Toplu işlem"), job.total))
                        .desired_width(160.0),
                );
                if ui.small_button(tr("Toplu işlemi durdur")).clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    /// `.cube` dosyası seçtirip etkin katmana (seçime) uygular.
    pub(crate) fn apply_lut_dialog(&mut self) {
        if self.img.tab().is_none() {
            return;
        }
        let Some(p) = crate::fsdialog::FileDialog::new()
            .set_title(tr("LUT uygula"))
            .add_filter("LUT (.cube)", &["cube"])
            .pick_file()
        else {
            return;
        };
        self.image_run1(regina_image::command::ImageCommand::ApplyLut {
            path: p.to_string_lossy().to_string(),
            intensity: 1.0,
            layer: None,
        });
    }

    /// Toplu işlem penceresini açar.
    pub(crate) fn image_batch_dialog(&mut self) {
        if self.img.actions.actions.is_empty() {
            self.toasts.warn(tr("Önce bir eylem kaydedin"));
            return;
        }
        if self.img.batch.is_some() {
            self.toasts.warn(tr("Bir toplu işlem zaten sürüyor"));
            return;
        }
        let action = self.img.action_sel.filter(|i| *i < self.img.actions.actions.len());
        self.img.batch_dialog = Some(BatchDialog {
            files: Vec::new(),
            out: None,
            action: action.unwrap_or(0),
            format: 0,
            quality: 90,
        });
    }

    /// Toplu işlem penceresi.
    pub(crate) fn image_batch_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut b) = self.img.batch_dialog.take() else { return };
        let mut result: Option<bool> = None;
        let mut pick: u8 = 0;
        let names: Vec<String> = self.img.actions.actions.iter().map(|a| a.name.clone()).collect();
        let modal = egui::Modal::new(egui::Id::unique("image-batch-dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                RichText::new(tr("Toplu işlem"))
                    .size(theme::SIZE_HEADING)
                    .family(theme::semibold()),
            );
            ui.add_space(theme::SPACE_8);
            widgets::row(ui, tr("Eylem"), |ui| {
                let cur = names.get(b.action).cloned().unwrap_or_default();
                egui::ComboBox::from_id_salt("img-batch-action").selected_text(cur).show_ui(
                    ui,
                    |ui| {
                        for (i, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut b.action, i, n);
                        }
                    },
                );
            });
            ui.horizontal(|ui| {
                if ui.button(tr("Dosya ekle…")).clicked() {
                    pick = 1;
                }
                if ui.button(tr("Klasör ekle…")).clicked() {
                    pick = 2;
                }
                if !b.files.is_empty() && ui.button(tr("Temizle")).clicked() {
                    b.files.clear();
                }
            });
            ui.label(
                RichText::new(format!("{} {}", b.files.len(), tr("dosya")))
                    .color(theme::text_dim()),
            );
            egui::ScrollArea::vertical().max_height(90.0).show(ui, |ui| {
                for f in &b.files {
                    ui.label(
                        RichText::new(
                            f.file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default(),
                        )
                        .size(theme::SIZE_SMALL),
                    );
                }
            });
            widgets::row(ui, tr("Biçim"), |ui| {
                let label = |i: usize| -> String {
                    match FORMATS[i] {
                        "" => tr("Girdiyle aynı").to_string(),
                        f => f.to_uppercase(),
                    }
                };
                egui::ComboBox::from_id_salt("img-batch-format")
                    .selected_text(label(b.format))
                    .show_ui(ui, |ui| {
                        for i in 0..FORMATS.len() {
                            ui.selectable_value(&mut b.format, i, label(i));
                        }
                    });
            });
            if matches!(FORMATS[b.format], "jpg" | "webp") {
                widgets::row(ui, tr("Kalite"), |ui| {
                    ui.num(widgets::dv(&mut b.quality).range(1..=100));
                });
            }
            widgets::row(ui, tr("Çıktı klasörü"), |ui| {
                let label = b
                    .out
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| tr("Seçilmedi").to_string());
                if ui.button(label).clicked() {
                    pick = 3;
                }
            });
            ui.label(
                RichText::new(tr("Girdi dosyalarının üzerine asla yazılmaz."))
                    .size(theme::SIZE_SMALL)
                    .color(theme::text_dim()),
            );
            let ok = !b.files.is_empty() && b.out.is_some();
            widgets::dialog_footer(ui, |ui| {
                if ui.add_enabled(ok, egui::Button::new(tr("Başlat"))).clicked() {
                    result = Some(true);
                }
                if ui.button(tr("İptal")).clicked() {
                    result = Some(false);
                }
            });
        });
        if modal.should_close() && result.is_none() {
            result = Some(false);
        }
        match pick {
            1 => {
                let mut d = crate::fsdialog::FileDialog::new().set_title(tr("Görseller"));
                for (name, exts) in super::open_filters() {
                    d = d.add_filter(name, &exts);
                }
                for f in d.pick_files().unwrap_or_default() {
                    if !b.files.contains(&f) {
                        b.files.push(f);
                    }
                }
            }
            2 => {
                if let Some(dir) =
                    crate::fsdialog::FileDialog::new().set_title(tr("Klasör")).pick_folder()
                {
                    for f in actions::images_in(&dir) {
                        if !b.files.contains(&f) {
                            b.files.push(f);
                        }
                    }
                }
            }
            3 => {
                if let Some(d) =
                    crate::fsdialog::FileDialog::new().set_title(tr("Çıktı klasörü")).pick_folder()
                {
                    b.out = Some(d);
                }
            }
            _ => {}
        }
        match result {
            Some(true) => {
                if let Err(e) = self.start_image_batch(&b) {
                    self.toasts.warn(e);
                    self.img.batch_dialog = Some(b);
                }
            }
            Some(false) => {}
            None => self.img.batch_dialog = Some(b),
        }
    }

    /// Toplu işlemi arka planda başlatır.
    pub(crate) fn start_image_batch(&mut self, b: &BatchDialog) -> Result<(), String> {
        let a = self.img.actions.actions.get(b.action).ok_or_else(|| tr("Eylem seçin"))?;
        if a.steps.is_empty() {
            return Err(tr("Eylem boş").to_string());
        }
        let out = b.out.clone().ok_or_else(|| tr("Çıktı klasörü seçin").to_string())?;
        if b.files.is_empty() {
            return Err(tr("İşlenecek dosya yok").to_string());
        }
        let (files, steps, quality) = (b.files.clone(), a.steps.clone(), b.quality);
        let ext = Some(FORMATS[b.format]).filter(|f| !f.is_empty()).map(str::to_string);
        let done = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (d2, c2) = (done.clone(), cancel.clone());
        let total = files.len();
        std::thread::Builder::new()
            .name("regina-image-batch".into())
            .spawn(move || {
                let r = actions::batch(&files, &out, &steps, ext.as_deref(), quality, |i, _| {
                    d2.store(i, Ordering::Relaxed);
                    !c2.load(Ordering::Relaxed)
                });
                let _ = tx.send(r);
            })
            .map_err(|e| e.to_string())?;
        self.img.batch = Some(BatchJob { total, done, cancel, rx });
        self.toasts.info(format!("{} {total} {}", tr("Toplu işlem başladı:"), tr("dosya")));
        Ok(())
    }

    /// Toplu işlemin bitişini denetler; her karede çağrılır.
    pub(crate) fn poll_image_batch(&mut self) {
        self.drain_action_journal();
        let Some(job) = &self.img.batch else { return };
        match job.rx.try_recv() {
            Ok(results) => {
                let ok = results.iter().filter(|r| r.1.is_ok()).count();
                let failed: Vec<String> = results
                    .iter()
                    .filter_map(|(p, r)| {
                        r.as_ref().err().map(|e| {
                            let n = p
                                .file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                            format!("{n}: {}", tr_str(e))
                        })
                    })
                    .collect();
                if failed.is_empty() {
                    self.toasts.success(format!(
                        "{} {ok} {}",
                        tr("Toplu işlem bitti:"),
                        tr("dosya")
                    ));
                } else {
                    self.toasts.warn(format!(
                        "{} {ok}/{} — {}",
                        tr("Toplu işlem bitti:"),
                        results.len(),
                        failed.join("; ")
                    ));
                }
                self.img.batch = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.img.batch = None,
        }
    }
}
