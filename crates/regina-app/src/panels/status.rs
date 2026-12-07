//! Üst araç çubuğu, alt durum çubuğu, iş merkezi paneli ve bildirim geçmişi.

use crate::app::ReginaApp;
use crate::i18n::{tr, trf};
use crate::icons;
use crate::keymap::Cmd;
use crate::theme;
use crate::widgets::icon_small;
use egui::{RichText, Ui};
use regina_core::Time;
use regina_core::time::format_clock;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Önizleme kare hızı ölçümü.
#[derive(Default)]
pub struct PreviewStats {
    /// Son bir saniyede yeni kare çizilen anlar.
    shown: VecDeque<Instant>,
    /// Oynatma sırasında atlanan (gösterilemeyen) kare sayısı.
    pub dropped: u64,
    last_frame: Option<i64>,
}

impl PreviewStats {
    /// Oynatmada gösterilen kare numarasını bildirir; atlanan kareleri sayar.
    pub fn frame_shown(&mut self, frame: i64, playing: bool) {
        let now = Instant::now();
        if let (Some(prev), true) = (self.last_frame, playing) {
            let gap = frame - prev;
            if gap > 1 {
                self.dropped += (gap - 1) as u64;
            }
        }
        if self.last_frame != Some(frame) {
            self.shown.push_back(now);
        }
        self.last_frame = Some(frame);
        while self.shown.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1)) {
            self.shown.pop_front();
        }
    }

    pub fn fps(&self) -> usize {
        self.shown.len()
    }

    pub fn reset(&mut self) {
        self.dropped = 0;
        self.shown.clear();
        self.last_frame = None;
    }
}

fn ago(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        tr("az önce").to_string()
    } else if s < 3600 {
        trf("{} dk önce", &[&(s / 60)])
    } else {
        trf("{} sa önce", &[&(s / 3600)])
    }
}

impl ReginaApp {
    /// Tema / yoğunluk / ölçek değiştiyse (veya sistem teması değiştiyse) yeniden uygular.
    pub(crate) fn apply_theme_if_needed(&mut self, ctx: &egui::Context) {
        let sys = ctx.system_theme();
        let follow = self.prefs.theme == crate::theme::ThemeChoice::System;
        if !self.theme_dirty && !(follow && sys != self.last_system_theme) {
            return;
        }
        self.theme_dirty = false;
        self.last_system_theme = sys;
        crate::theme::set_high_contrast(self.prefs.high_contrast);
        crate::theme::configure(
            ctx,
            self.prefs.theme,
            self.prefs.density,
            self.prefs.reduce_motion,
        );
        crate::theme::set_panel_padding(self.prefs.panel_padding);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let z = self.prefs.ui_scale.clamp(0.8, 2.0);
        if (ctx.zoom_factor() - z).abs() > 1e-3 {
            ctx.set_zoom_factor(z);
        }
    }

    /// İpucu metni + kısayol (keymap'ten; kullanıcı değiştirince güncellenir).
    pub(crate) fn tip(&self, label: &str, cmd: Cmd) -> String {
        let h = self.keymap.hint(cmd);
        if h.is_empty() { label.to_string() } else { format!("{label} ({h})") }
    }

    /// Menü öğesi: etiket + sağda kısayol; tıklanınca komutu çalıştırır.
    pub(crate) fn menu_cmd(&mut self, ui: &mut Ui, cmd: Cmd) {
        let label = cmd.label();
        let why = self.cmd_unavailable(cmd);
        let item = crate::widgets::MenuItem::new(&label)
            .shortcut(self.keymap.hint(cmd))
            .enabled(why.is_none(), why.unwrap_or_default());
        if item.show(ui) {
            self.run_command(cmd);
        }
    }

    /// Menünün altındaki ince araç çubuğu.
    /// Üst çubuğun menülerden sonraki kısmı (Ö18, K2, K14): ortada çalışma alanı seçici (bitişik
    /// grup), sağda "Ekran kaydı" (hayalet) ve "Dışa aktar" (birincil). Proje adı ve kaydedilmemiş
    /// işareti pencere başlığında; geri al / yinele / kaydet Düzen ve Dosya menülerinde. Genişlikler
    /// önceden ölçülür: dar pencerede seçici ortalanmaz, öğeler hiçbir zaman üst üste binmez.
    pub(crate) fn topbar_tail(&mut self, ui: &mut Ui) {
        use crate::dock::Workspace;
        let font = egui::TextStyle::Button.resolve(ui.style());
        let measure = |ui: &Ui, t: &str| {
            ui.painter().layout_no_wrap(t.to_owned(), font.clone(), theme::text()).size().x
        };
        let labels: Vec<(Workspace, String)> = Workspace::ALL
            .iter()
            .map(|ws| {
                let icon = match ws {
                    Workspace::Edit => icons::TIMELINE,
                    Workspace::Color => icons::COLOR,
                    Workspace::Audio => icons::MIXER,
                };
                (*ws, icons::label(icon, tr(ws.label())))
            })
            .collect();
        let seg_w: f32 = labels.iter().map(|(_, l)| measure(ui, l) + 2.0 * theme::SPACE_4).sum();
        let rec = self.record.is_recording();
        let rec_txt = if rec {
            icons::label(icons::RECORD, &self.record.elapsed_label())
        } else {
            icons::label(icons::RECORD, tr("Ekran kaydı"))
        };
        let exp_txt = icons::label(icons::EXPORT, tr("Dışa aktar"));
        let right_w = measure(ui, &rec_txt) + measure(ui, &exp_txt) + 4.0 * theme::SPACE_4 + 16.0;
        let full = ui.max_rect();
        let cursor = ui.cursor().min.x;
        let centered = full.center().x - seg_w / 2.0 - cursor;
        let room = full.right() - cursor - seg_w - right_w;
        if centered > theme::SPACE_5 && centered < room {
            ui.add_space(centered);
        } else {
            ui.add_space(theme::SPACE_5);
        }
        let opts: Vec<(Workspace, &str)> = labels.iter().map(|(w, l)| (*w, l.as_str())).collect();
        let mut ws = self.prefs.workspace;
        if crate::widgets::segmented(ui, &mut ws, &opts) && ws != self.prefs.workspace {
            self.save_workspace();
            self.set_workspace(ws);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(theme::SPACE_2);
            if crate::widgets::primary_button(ui, &exp_txt)
                .on_hover_text(self.tip(tr("Dışa aktar"), Cmd::Export))
                .clicked()
            {
                self.run_command(Cmd::Export);
            }
            if ui
                .add(
                    egui::Button::new(RichText::new(rec_txt).color(theme::danger()))
                        .frame_when_inactive(false),
                )
                .on_hover_text(tr("Ekran / kamera kaydı"))
                .clicked()
            {
                self.open_record_dialog();
            }
        });
    }

    /// En alttaki durum çubuğu.
    pub(crate) fn status_bar_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            let dim = theme::text_dim();
            // Arka plan işleri
            let jobs = self.store.pending_jobs() + self.pending_imports;
            let queue = self.queue.pending();
            if jobs > 0 || queue > 0 {
                ui.add(egui::Spinner::new().size(12.0));
                let mut parts = Vec::new();
                if jobs > 0 {
                    parts.push(trf("{} medya işi", &[&jobs]));
                }
                if queue > 0 {
                    let p = self.queue.progress().unwrap_or(0.0);
                    parts.push(trf("dışa aktarma %{}", &[&format!("{:.0}", p * 100.0)]));
                }
                if ui
                    .link(RichText::new(parts.join(" · ")).small().color(dim))
                    .on_hover_text(tr("İş merkezini aç"))
                    .clicked()
                {
                    if let Some(d) = self.dock.as_mut() {
                        crate::dock::focus_tab(d, crate::dock::Tab::Jobs);
                    }
                }
                ui.ctx().request_repaint_after(Duration::from_millis(300));
            } else {
                ui.label(RichText::new(icons::label(icons::CHECK, tr("Hazır"))).small().color(dim));
            }
            ui.separator();
            // Ajan köprüsü: açıkken görünür; etkinlik ya da onay bekleyen istek varsa vurgulu
            if self.agent.server.is_some() {
                let busy = self.agent.pending.is_some()
                    || self.agent.last_activity.is_some_and(|t| t.elapsed().as_secs() < 5);
                let col = if self.agent.pending.is_some() {
                    theme::warning()
                } else if busy {
                    theme::accent()
                } else {
                    dim
                };
                if ui
                    .link(RichText::new(icons::label(icons::AGENT, tr("Ajan"))).small().color(col))
                    .on_hover_text(self.agent_status_text())
                    .clicked()
                {
                    self.open_agent_panel();
                }
                if busy {
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
                ui.separator();
            }
            // Önizleme kare hızı
            let fps_target = self.ed.fps().as_f64();
            if self.playback.is_playing() {
                let shown = self.preview_stats.fps();
                let col = if (shown as f64) < fps_target * 0.85 { theme::warning() } else { dim };
                ui.label(
                    RichText::new(format!(
                        "{} {}/{:.0} fps · {} {}",
                        tr("Önizleme"),
                        shown,
                        fps_target,
                        self.preview_stats.dropped,
                        tr("kare atlandı")
                    ))
                    .small()
                    .color(col),
                );
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            } else {
                let q = format!("{} {}", tr("Önizleme:"), tr(self.prefs.preview_quality.label()));
                let r = ui
                    .add(egui::Button::new(RichText::new(q).small().color(dim)).frame(false))
                    .on_hover_text(tr("Önizleme çözünürlüğü"));
                egui::Popup::menu(&r).show(|ui| {
                    for q in crate::prefs::PreviewQuality::ALL {
                        if ui
                            .selectable_label(self.prefs.preview_quality == q, tr(q.label()))
                            .clicked()
                        {
                            self.prefs.preview_quality = q;
                            ui.close();
                        }
                    }
                });
            }
            if self.prefs.hardware_decode {
                ui.separator();
                ui.label(RichText::new(tr("Donanım çözme açık")).small().color(dim));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Bildirim geçmişi
                let n = self.toasts.history().len();
                let bell = icon_small(ui, icons::BELL, &trf("Bildirimler ({})", &[&n]));
                egui::Popup::from_toggle_button_response(&bell).show(|ui| {
                    ui.set_min_width(320.0);
                    if self.toasts.history().is_empty() {
                        ui.label(RichText::new(tr("Bildirim yok")).color(dim));
                    }
                    for (kind, text, when) in self.toasts.history().iter().rev().take(30) {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(crate::widgets::toast_icon(*kind))
                                    .color(crate::widgets::toast_color(*kind)),
                            );
                            ui.label(RichText::new(text).small());
                            ui.label(RichText::new(ago(when.elapsed())).small().color(dim));
                        });
                    }
                });
                ui.separator();
                let saved = match (self.ed.is_dirty(), self.last_saved) {
                    (false, Some(t)) => format!("{} {}", tr("Kaydedildi"), ago(t.elapsed())),
                    (false, None) => tr("Kaydedildi").to_string(),
                    (true, _) => tr("Kaydedilmedi").to_string(),
                };
                ui.label(RichText::new(saved).small().color(dim));
                ui.separator();
                let s = &self.ed.project.settings;
                ui.label(
                    RichText::new(format!("{}×{} · {:.2} fps", s.width, s.height, s.fps.as_f64()))
                        .small()
                        .color(dim),
                );
                // Önbellek yalnız büyüdüğünde göze çarpar (Ö20)
                if self.cache_size > 1_000_000_000 {
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            tr("Önbellek"),
                            crate::widgets::human_bytes(self.cache_size)
                        ))
                        .small()
                        .color(theme::warning()),
                    )
                    .on_hover_text(tr("Ayarlar → Önbellek bölümünden temizlenebilir"));
                }
            });
        });
    }

    /// İş merkezi: medya işleri, dışa aktarma kuyruğu, başarısız işler.
    pub(crate) fn jobs_ui(&mut self, ui: &mut Ui) {
        let pending = self.store.pending_list();
        let failed = self.store.failed_list();
        let export = self.export_job.as_ref().map(|j| {
            let name =
                j.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            (name, j.path.display().to_string(), j.progress(), j.eta_secs(), export_fps(j))
        });
        let nothing = pending.is_empty()
            && failed.is_empty()
            && self.queue.is_empty()
            && export.is_none()
            && self.analysis.is_none();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if nothing {
                crate::widgets::empty_state(
                    ui,
                    icons::JOBS,
                    tr("Şu an çalışan iş yok"),
                    tr("Dışa aktarma, proxy, dalga formu ve analiz işleri burada görünür."),
                );
                return;
            }
            // Doğrudan dışa aktarma (arka plana alındıysa da)
            if let Some((name, path, p, eta, fps)) = export {
                let mut status = match eta {
                    Some(e) => {
                        format!("{}: {}", tr("Kalan süre"), format_clock(Time::from_seconds(e)))
                    }
                    None => tr("Başlıyor…").to_string(),
                };
                if let Some(f) = fps {
                    status.push_str(&format!("  ·  {f:.0} fps"));
                }
                let mut cancel = false;
                crate::render_queue::job_row(
                    ui,
                    icons::EXPORT,
                    &name,
                    &path,
                    &status,
                    Some(p),
                    |ui| {
                        if ui.button(tr("İptal")).clicked() {
                            cancel = true;
                        }
                    },
                );
                if cancel {
                    if let Some(j) = &self.export_job {
                        j.cancel();
                    }
                }
            }
            if let Some(a) = &self.analysis {
                let p = a.progress.fraction();
                crate::render_queue::job_row(
                    ui,
                    icons::SPEED,
                    tr("Analiz"),
                    "",
                    tr("Çalışıyor…"),
                    Some(p),
                    |_| {},
                );
            }
            self.queue_rows(ui);
            for (id, kind, prog) in pending {
                let name = self.ed.project.asset(id).map(|a| a.name.clone()).unwrap_or_default();
                let p = (prog > 0.0).then_some(prog);
                crate::render_queue::job_row(
                    ui,
                    icons::REFRESH,
                    &name,
                    "",
                    tr(job_label(kind)),
                    p,
                    |ui| {
                        ui.add(egui::Spinner::new().size(12.0));
                    },
                );
            }
            if !failed.is_empty() {
                ui.add_space(theme::SPACE_3);
                ui.label(
                    RichText::new(tr("Başarısız")).size(theme::SIZE_SMALL).color(theme::danger()),
                );
                for (id, kind) in failed {
                    let asset = self.ed.project.asset(id).cloned();
                    let name = asset.as_ref().map(|a| a.name.clone()).unwrap_or_default();
                    let mut again = false;
                    crate::render_queue::job_row(
                        ui,
                        icons::ERROR,
                        &name,
                        "",
                        tr(job_label(kind)),
                        None,
                        |ui| {
                            if asset.is_some() && ui.small_button(tr("Yeniden dene")).clicked() {
                                again = true;
                            }
                        },
                    );
                    if let (true, Some(a)) = (again, &asset) {
                        self.store.retry(a, kind);
                    }
                }
            }
            if !self.queue.is_empty() {
                ui.add_space(theme::SPACE_3);
                crate::widgets::toggle(ui, &mut self.queue.paused, tr("Kuyruğu duraklat"));
                ui.label(
                    RichText::new(tr("Kuyruğu duraklat"))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_dim()),
                );
            }
        });
    }
}

/// Dışa aktarma hızı (kare / sn).
fn export_fps(j: &regina_engine::ExportJob) -> Option<f64> {
    let el = j.started.elapsed().as_secs_f64();
    let done = j.done.load(std::sync::atomic::Ordering::Relaxed) as f64;
    (el > 0.5 && done > 0.0).then(|| done / el)
}

fn job_label(kind: regina_engine::DerivedKind) -> &'static str {
    use regina_engine::DerivedKind::*;
    match kind {
        Audio => "ses dönüştürme",
        Thumbnail => "küçük resim",
        Filmstrip => "film şeridi",
        Peaks => "dalga formu",
        Proxy => "proxy",
    }
}
