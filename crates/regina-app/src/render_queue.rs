//! Render kuyruğu: dışa aktarmalar sırayla arka planda çalışır, arayüz kilitlenmez.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use egui::RichText;
use regina_core::time::format_clock;
use regina_core::*;
use regina_engine::ExportJob;
use regina_media::encode::ExportSettings;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub enum QueueStatus {
    Waiting,
    Running,
    Done { seconds: f64 },
    Failed(String),
    Cancelled,
}

pub struct QueueItem {
    pub id: u64,
    pub name: String,
    pub project: Project,
    pub settings: ExportSettings,
    pub range: (Time, Time),
    pub status: QueueStatus,
}

impl QueueItem {
    pub fn path(&self) -> &PathBuf {
        &self.settings.path
    }
}

#[derive(Default)]
pub struct RenderQueue {
    pub items: Vec<QueueItem>,
    pub job: Option<(u64, ExportJob)>,
    next_id: u64,
    /// Kuyruk duraklatıldı mı (yeni iş başlatma).
    pub paused: bool,
}

impl RenderQueue {
    pub fn push(
        &mut self,
        name: String,
        project: Project,
        settings: ExportSettings,
        range: (Time, Time),
    ) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.items.push(QueueItem {
            id,
            name,
            project,
            settings,
            range,
            status: QueueStatus::Waiting,
        });
        id
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn pending(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i.status, QueueStatus::Waiting | QueueStatus::Running))
            .count()
    }

    /// Çalışan işin ilerlemesi (0..1).
    pub fn progress(&self) -> Option<f32> {
        self.job.as_ref().map(|(_, j)| j.progress())
    }
}

impl ReginaApp {
    /// Geçerli projeyi verilen ayarlarla kuyruğa ekler.
    pub(crate) fn enqueue_export_project(
        &mut self,
        project: Project,
        settings: ExportSettings,
        range: (Time, Time),
    ) {
        let name =
            settings.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.queue.push(name, project, settings, range);
        self.toasts.info(tr("Dışa aktarma kuyruğuna eklendi (İş merkezi)"));
    }

    /// Kuyruğu ilerletir: biten işi kaydeder, sıradakini başlatır.
    pub(crate) fn poll_queue(&mut self) {
        if let Some((id, job)) = self.queue.job.as_mut() {
            let id = *id;
            if let Some(result) = job.take_result() {
                let status = match result {
                    Ok(r) => QueueStatus::Done { seconds: r.seconds },
                    Err(e) if e.contains("iptal") => QueueStatus::Cancelled,
                    Err(e) => QueueStatus::Failed(e),
                };
                if let Some(it) = self.queue.items.iter_mut().find(|i| i.id == id) {
                    if status == QueueStatus::Cancelled {
                        let _ = std::fs::remove_file(it.path());
                    }
                    match &status {
                        QueueStatus::Done { .. } => self.toasts.success(format!(
                            "{}: {}",
                            tr("Dışa aktarma tamamlandı"),
                            it.name
                        )),
                        QueueStatus::Failed(e) => self.toasts.error(format!("{}: {e}", it.name)),
                        _ => {}
                    }
                    it.status = status;
                }
                self.queue.job = None;
            }
        }
        // Tek seferde bir dışa aktarma (doğrudan dışa aktarma da GPU'yu kullanır)
        if self.queue.job.is_none() && self.export_job.is_none() && !self.queue.paused {
            let Some((device, queue)) = self.gpu.clone() else { return };
            if let Some(it) = self.queue.items.iter_mut().find(|i| i.status == QueueStatus::Waiting)
            {
                it.status = QueueStatus::Running;
                let job = regina_engine::start_export(
                    it.project.clone(),
                    it.settings.clone(),
                    it.range,
                    device,
                    queue,
                    self.store.clone(),
                );
                self.queue.job = Some((it.id, job));
            }
        }
    }

    /// Kuyruk satırları İş merkezinde (K7): bekleyen ve çalışanlar, ardından bugün bitenler.
    pub(crate) fn queue_rows(&mut self, ui: &mut egui::Ui) {
        let mut cancel = None;
        let mut remove = None;
        let mut retry = None;
        let running = self.queue.job.as_ref().map(|(id, j)| (*id, j.progress(), j.eta_secs()));
        let active: Vec<usize> = (0..self.queue.items.len())
            .filter(|i| {
                matches!(self.queue.items[*i].status, QueueStatus::Waiting | QueueStatus::Running)
            })
            .collect();
        let finished: Vec<usize> =
            (0..self.queue.items.len()).filter(|i| !active.contains(i)).collect();
        for i in active {
            let it = &self.queue.items[i];
            let (p, eta) =
                running.filter(|r| r.0 == it.id).map(|r| (Some(r.1), r.2)).unwrap_or((None, None));
            let status = match (&it.status, eta) {
                (QueueStatus::Running, Some(e)) => {
                    format!("{}: {}", tr("Kalan süre"), format_clock(Time::from_seconds(e)))
                }
                (QueueStatus::Running, None) => tr("Başlıyor…").to_string(),
                _ => tr("Bekliyor").to_string(),
            };
            let path = it.path().display().to_string();
            job_row(ui, icons::EXPORT, &it.name, &path, &status, p, |ui| {
                if it.status == QueueStatus::Running {
                    if ui.button(tr("İptal")).clicked() {
                        cancel = Some(it.id);
                    }
                } else if crate::widgets::icon_small(ui, icons::CLOSE, tr("Kuyruktan çıkar"))
                    .clicked()
                {
                    remove = Some(it.id);
                }
            });
        }
        if !finished.is_empty() {
            ui.add_space(theme::SPACE_4);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr("Bugün")).size(theme::SIZE_SMALL).color(theme::text_dim()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(tr("Bitenleri temizle")).clicked() {
                        self.queue.items.retain(|i| {
                            matches!(i.status, QueueStatus::Waiting | QueueStatus::Running)
                        });
                    }
                });
            });
            for i in finished {
                let Some(it) = self.queue.items.get(i) else { break };
                let (icon, status, col) = match &it.status {
                    QueueStatus::Done { seconds } => (
                        icons::DONE,
                        format!("{} · {:.1} sn", tr("Tamamlandı"), seconds),
                        theme::success(),
                    ),
                    QueueStatus::Failed(e) => {
                        (icons::ERROR, format!("{}: {e}", tr("Hata")), theme::danger())
                    }
                    _ => (icons::CLOSE, tr("İptal edildi").to_string(), theme::warning()),
                };
                let path = it.path().clone();
                let done = matches!(it.status, QueueStatus::Done { .. });
                let id = it.id;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon).color(col));
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(RichText::new(&it.name)).truncate())
                            .on_hover_text(path.display().to_string());
                        ui.add(
                            egui::Label::new(
                                RichText::new(&status)
                                    .size(theme::SIZE_SMALL)
                                    .color(theme::text_dim()),
                            )
                            .truncate(),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::widgets::icon_small(ui, icons::CLOSE, tr("Listeden kaldır"))
                            .clicked()
                        {
                            remove = Some(id);
                        }
                        if done {
                            if crate::widgets::icon_small(
                                ui,
                                icons::FOLDER_OPEN,
                                tr("Klasörde göster"),
                            )
                            .clicked()
                            {
                                crate::panels::library::reveal(&path);
                            }
                        } else if ui.small_button(tr("Yeniden dene")).clicked() {
                            retry = Some(id);
                        }
                    });
                });
            }
        }
        if let Some(id) = cancel {
            if let Some((jid, job)) = &self.queue.job {
                if *jid == id {
                    job.cancel();
                }
            }
        }
        if let Some(id) = remove {
            self.queue.items.retain(|i| i.id != id);
        }
        if let Some(id) = retry {
            if let Some(it) = self.queue.items.iter_mut().find(|i| i.id == id) {
                it.status = QueueStatus::Waiting;
            }
        }
        if self.queue.job.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

/// İş satırı: simge, ad, durum metni, ilerleme çubuğu ve sağda eylem düğmeleri.
pub(crate) fn job_row(
    ui: &mut egui::Ui,
    icon: &str,
    name: &str,
    tip: &str,
    status: &str,
    progress: Option<f32>,
    actions: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).size(16.0).color(theme::accent()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            actions(ui);
            ui.add_space(theme::SPACE_2);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                let r = ui.add(
                    egui::Label::new(RichText::new(name).family(theme::semibold())).truncate(),
                );
                if !tip.is_empty() {
                    r.on_hover_text(tip);
                }
                if let Some(p) = progress {
                    ui.add(egui::ProgressBar::new(p).show_percentage().desired_height(14.0));
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(status).size(theme::SIZE_SMALL).color(theme::text_dim()),
                    )
                    .truncate(),
                );
            });
        });
    });
    ui.add_space(theme::SPACE_3);
}
