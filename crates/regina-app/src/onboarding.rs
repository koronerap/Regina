//! Yeni kullanıcı deneyimi: ilk çalıştırma turu, proje küçük resimleri (başlangıç ekranı),
//! yazdırılabilir kısayol özeti ve Hakkında penceresi.

use crate::app::ReginaApp;
use crate::dock::Tab;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use egui::{Color32, RichText, Stroke};
use std::path::{Path, PathBuf};

/// Tur adımları: (hedef panel, başlık, açıklama).
const TOUR: [(Tab, &str, &str); 5] = [
    (
        Tab::Library,
        "Medya kütüphanesi",
        "Video, ses ve görselleri buraya sürükleyin veya İçe Aktar'a tıklayın. Metin, geçiş, efekt ve şekiller de bu panelin sekmelerinde.",
    ),
    (
        Tab::Timeline,
        "Zaman çizelgesi",
        "Klipleri buraya sürükleyin. Kenarlardan kırpın, S ile bölün; araçlar (V B T Y U R C) üstteki çubukta.",
    ),
    (
        Tab::Program,
        "Program monitörü",
        "Seçili klibi tutamaçlarla taşıyın, ölçekleyin (kenarlar tek eksen), döndürün. Shift+C kırpma kipini açar.",
    ),
    (
        Tab::Inspector,
        "Özellikler",
        "Konum, ölçek, kırpma, efekt ve ses ayarları. Elmas düğmesiyle keyframe ekleyin; sayı alanlarına 1920/2 gibi ifadeler yazabilirsiniz.",
    ),
    (
        Tab::Program,
        "Komut paleti ve dışa aktarma",
        "Ctrl+Shift+P ile her komutu arayın. Bitince üst çubuktaki Dışa Aktar düğmesine basın.",
    ),
];

fn thumbs_dir() -> PathBuf {
    regina_engine::store::default_cache_dir().join("project-thumbs")
}

/// Proje dosyasının küçük resim yolu.
pub fn project_thumb_path(project: &Path) -> PathBuf {
    let key = regina_engine::store::file_key(project);
    thumbs_dir().join(format!("{key}.png"))
}

impl ReginaApp {
    /// Kaydedilen projenin önizleme karesini küçük resim olarak saklar (başlangıç ekranı).
    pub(crate) fn save_project_thumbnail(&mut self, path: &Path) {
        let Some(r) = self.renderer.as_mut() else { return };
        let Some((w, h)) = r.output_size() else { return };
        let Some(px) = r.read_output() else { return };
        let Some(img) = image::RgbaImage::from_raw(w, h, px) else { return };
        let tw = 320u32;
        let th = ((h as f32 / w.max(1) as f32) * tw as f32).round().max(1.0) as u32;
        let small = image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle);
        let _ = std::fs::create_dir_all(thumbs_dir());
        let _ = small.save(project_thumb_path(path));
        self.textures.forget_project_thumb(path);
    }

    pub(crate) fn start_tour(&mut self) {
        self.tour_step = Some(0);
        if let Some(d) = self.dock.as_mut() {
            crate::dock::focus_tab(d, TOUR[0].0);
        }
    }

    /// İlk çalıştırma turu: hedef paneli çerçeveler, yanında açıklama kartı gösterir.
    pub(crate) fn tour_ui(&mut self, ctx: &egui::Context) {
        let Some(step) = self.tour_step else {
            if !self.prefs.tour_done && !self.dialogs.start_screen && self.dialogs.recover.is_none()
            {
                self.prefs.tour_done = true;
                self.start_tour();
            }
            return;
        };
        let Some((tab, title, text)) = TOUR.get(step).copied() else {
            self.tour_step = None;
            return;
        };
        let target = self.panel_rects.get(&tab).copied().unwrap_or(ctx.content_rect().shrink(80.0));
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("tour-hl"),
        ));
        painter.rect_stroke(
            target.shrink(2.0),
            6,
            Stroke::new(3.0, theme::accent()),
            egui::StrokeKind::Inside,
        );
        let screen = ctx.content_rect();
        let card_w = 340.0;
        let mut pos = egui::pos2(target.right() - card_w - 16.0, target.bottom() - 170.0);
        pos.x = pos.x.clamp(screen.left() + 8.0, screen.right() - card_w - 8.0);
        pos.y = pos.y.clamp(screen.top() + 40.0, screen.bottom() - 180.0);
        let mut next = false;
        let mut skip = false;
        egui::Area::new(egui::Id::unique("tour-card"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .stroke(Stroke::new(1.5, theme::accent()))
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.set_width(card_w - 24.0);
                        ui.label(
                            RichText::new(format!("{}/{}  ·  {}", step + 1, TOUR.len(), tr(title)))
                                .family(theme::semibold())
                                .color(theme::accent()),
                        );
                        ui.add_space(4.0);
                        ui.label(tr(text));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let last = step + 1 == TOUR.len();
                            if ui.button(if last { tr("Bitir") } else { tr("İleri") }).clicked() {
                                next = true;
                            }
                            if !last && ui.button(tr("Turu atla")).clicked() {
                                skip = true;
                            }
                        });
                    });
            });
        if skip {
            self.tour_step = None;
        } else if next {
            let n = step + 1;
            if n < TOUR.len() {
                self.tour_step = Some(n);
                if let Some(d) = self.dock.as_mut() {
                    crate::dock::focus_tab(d, TOUR[n].0);
                }
            } else {
                self.tour_step = None;
            }
        }
    }

    /// Yazdırılabilir kısayol özetini (HTML) geçici klasöre yazıp varsayılan tarayıcıda açar.
    pub(crate) fn export_shortcut_sheet(&mut self) {
        let mut rows = String::new();
        for cmd in crate::keymap::Cmd::all() {
            let keys: Vec<String> = self.keymap.bindings(cmd).iter().map(|b| b.display()).collect();
            if keys.is_empty() {
                continue;
            }
            rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td></tr>\n",
                html_escape(&cmd.label()),
                keys.iter()
                    .map(|k| format!("<kbd>{}</kbd>", html_escape(k)))
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
        let html = format!(
            "<!doctype html><html lang=\"tr\"><meta charset=\"utf-8\"><title>Regina — {}</title>\
<style>body{{font-family:Segoe UI,Inter,sans-serif;margin:24px;color:#222}}h1{{font-size:20px}}\
table{{border-collapse:collapse;width:100%;columns:2}}td{{padding:4px 8px;border-bottom:1px solid #ddd;font-size:13px}}\
kbd{{background:#f1f3f5;border:1px solid #ccd;border-radius:4px;padding:1px 6px;font-family:Consolas,monospace;font-size:12px}}\
@media print{{body{{margin:8mm}}}}</style><h1>Regina {} — {}</h1><table>{}</table></html>",
            tr("Kısayollar"),
            env!("CARGO_PKG_VERSION"),
            tr("Kısayollar"),
            rows
        );
        let path = std::env::temp_dir().join("regina-kisayollar.html");
        match std::fs::write(&path, html) {
            Ok(()) => crate::panels::library::open_with_default(&path),
            Err(e) => self.toasts.error(format!("{e}")),
        }
    }

    /// Hakkında penceresinin içeriği (logo, sürüm, bileşenler ve lisanslar).
    pub(crate) fn about_contents(&mut self, ui: &mut egui::Ui, gpu: &str) {
        let tex = self
            .about_logo
            .get_or_insert_with(|| {
                let img =
                    egui::ColorImage::from_rgba_unmultiplied([96, 96], &crate::app_icon::rgba(96));
                ui.ctx().load_texture("regina-logo", img, egui::TextureOptions::LINEAR)
            })
            .clone();
        ui.horizontal(|ui| {
            ui.image((tex.id(), egui::vec2(64.0, 64.0)));
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Regina")
                        .size(24.0)
                        .family(theme::semibold())
                        .color(theme::accent()),
                );
                ui.label(format!("{} {}", tr("Sürüm"), env!("CARGO_PKG_VERSION")));
                ui.label(
                    RichText::new(tr("Rust ile yazılmış video düzenleyici"))
                        .color(theme::text_dim()),
                );
            });
        });
        ui.add_space(8.0);
        ui.label(RichText::new(format!("GPU: {gpu}")).small());
        ui.label(RichText::new(regina_media::ffmpeg_version()).small());
        if let Some(dev) = self.playback.device_name() {
            ui.label(RichText::new(format!("{}: {dev}", tr("Ses"))).small());
        }
        ui.add_space(8.0);
        ui.label(RichText::new(tr("Bileşenler ve lisanslar")).family(theme::semibold()));
        egui::Grid::new("licenses").num_columns(2).spacing([16.0, 2.0]).show(ui, |ui| {
            for (name, lic) in [
                ("Regina", "GPL-3.0-or-later"),
                ("FFmpeg (libx264, libx265)", "GPL-3.0"),
                ("egui / eframe / egui_dock", "MIT / Apache-2.0"),
                ("wgpu", "MIT / Apache-2.0"),
                ("cosmic-text", "MIT / Apache-2.0"),
                ("Rhai", "MIT / Apache-2.0"),
                ("Phosphor Icons", "MIT"),
                ("Inter", "SIL OFL 1.1"),
                ("Fira Mono", "SIL OFL 1.1"),
            ] {
                ui.label(RichText::new(name).small());
                ui.label(RichText::new(lic).small().color(theme::text_dim()));
                ui.end_row();
            }
        });
        ui.label(
            RichText::new(tr("Lisans metinleri kurulum klasöründeki licenses klasöründedir."))
                .small()
                .color(theme::text_dim()),
        );
        crate::widgets::dialog_footer(ui, |ui| {
            if ui.button(icons::label(icons::COPY, tr("Sistem bilgisini kopyala"))).clicked() {
                let mut info = vec![
                    format!("Regina {}", env!("CARGO_PKG_VERSION")),
                    format!("GPU: {gpu}"),
                    regina_media::ffmpeg_version(),
                    format!("OS: {} {}", std::env::consts::OS, std::env::consts::ARCH),
                ];
                if let Some(dev) = self.playback.device_name() {
                    info.push(format!("Audio: {dev}"));
                }
                ui.ctx().copy_text(info.join("\n"));
                self.toasts.info(tr("Sistem bilgisi panoya kopyalandı"));
            }
            if ui.button(icons::label(icons::FOLDER, tr("Lisans klasörünü aç"))).clicked() {
                let dir = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join("licenses")))
                    .unwrap_or_default();
                crate::panels::library::reveal(&dir);
            }
        });
        let _ = (icons::INFO, Color32::WHITE);
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
