//! Yeni kullanıcı deneyimi: ilk çalıştırma turu, proje küçük resimleri (başlangıç ekranı),
//! yazdırılabilir kısayol özeti ve Hakkında penceresi.

use crate::app::ReginaApp;
use crate::dock::Tab;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use egui::{Color32, RichText, Stroke};
use std::path::{Path, PathBuf};

/// Proje sayfası: çevrim içi kılavuz ve hata bildirimi.
const REPO_README: &str = "https://github.com/koronerap/Regina#readme";
const REPO_ISSUES: &str = "https://github.com/koronerap/Regina/issues/new";

/// Tur adımları: (hedef panel, başlık, açıklama).
const TOUR: [(Tab, &str, &str); 5] = [
    (
        Tab::Library,
        "Medya kütüphanesi",
        "Video, ses ve görselleri buraya sürükleyin veya İçe aktar düğmesine tıklayın. Metin, geçiş, efekt ve şekiller de bu panelin sekmelerinde.",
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
        "Ctrl+Shift+P ile her komutu arayın. Bitince üst çubuktaki Dışa aktar düğmesine basın.",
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

    /// İlk çalıştırma turu (Ö40): hedef dışını karartır, hedefi 6 px boşlukla çerçeveler; açıklama
    /// balonu hedefin *dışında*, en çok yer olan tarafta durur ve okla hedefi gösterir. "İleri"
    /// birincil, "Geri" / "Atla" bağlantı; nokta ilerleme; →/Enter ileri, ← geri, Esc atla.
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
        let screen = ctx.content_rect();
        let target =
            self.panel_rects.get(&tab).copied().unwrap_or(screen.shrink(80.0)).intersect(screen);
        let ring = target.expand(6.0).intersect(screen.shrink(2.0));
        // Karartma: halkanın dışındaki dört dikdörtgen
        // Karartma panellerin üstünde, balonun (ön plan) altında
        let painter = ctx
            .layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("tour-dim")));
        let dim = Color32::from_black_alpha(140);
        for r in [
            egui::Rect::from_min_max(screen.min, egui::pos2(screen.right(), ring.top())),
            egui::Rect::from_min_max(egui::pos2(screen.left(), ring.bottom()), screen.max),
            egui::Rect::from_min_max(
                egui::pos2(screen.left(), ring.top()),
                egui::pos2(ring.left(), ring.bottom()),
            ),
            egui::Rect::from_min_max(
                egui::pos2(ring.right(), ring.top()),
                egui::pos2(screen.right(), ring.bottom()),
            ),
        ] {
            if r.is_positive() {
                painter.rect_filled(r, 0, dim);
            }
        }
        painter.rect_stroke(
            ring,
            theme::RADIUS_L,
            Stroke::new(2.0, theme::accent()),
            egui::StrokeKind::Outside,
        );
        // Balon yerleşimi: hedefin sağı, solu, altı, üstü — sığan ilk taraf; hiçbiri sığmazsa
        // hedefin içinde sağ alt köşe.
        let card_w = 320.0;
        let card_h = 190.0;
        let gap = 14.0;
        let fits_x = |x: f32| x >= screen.left() + 8.0 && x + card_w <= screen.right() - 8.0;
        let fits_y = |y: f32| y >= screen.top() + 8.0 && y + card_h <= screen.bottom() - 8.0;
        let cy = (ring.center().y - card_h / 2.0)
            .clamp(screen.top() + 8.0, screen.bottom() - card_h - 8.0);
        let cx = (ring.center().x - card_w / 2.0)
            .clamp(screen.left() + 8.0, screen.right() - card_w - 8.0);
        let (pos, side) = if fits_x(ring.right() + gap) {
            (egui::pos2(ring.right() + gap, cy), 0)
        } else if fits_x(ring.left() - gap - card_w) {
            (egui::pos2(ring.left() - gap - card_w, cy), 1)
        } else if fits_y(ring.bottom() + gap) {
            (egui::pos2(cx, ring.bottom() + gap), 2)
        } else if fits_y(ring.top() - gap - card_h) {
            (egui::pos2(cx, ring.top() - gap - card_h), 3)
        } else {
            (egui::pos2(ring.right() - card_w - 16.0, ring.bottom() - card_h - 16.0), 4)
        };
        let mut next = false;
        let mut back = false;
        let mut skip = false;
        let (k_next, k_back, k_skip) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::Escape),
            )
        });
        let last = step + 1 == TOUR.len();
        let card = egui::Area::new(egui::Id::unique("tour-card"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::same(theme::SPACE_5 as i8))
                    .show(ui, |ui| {
                        ui.set_width(card_w - 2.0 * theme::SPACE_5);
                        ui.label(
                            RichText::new(tr(title))
                                .size(theme::SIZE_HEADING)
                                .family(theme::semibold()),
                        );
                        ui.add_space(theme::SPACE_2);
                        ui.add(egui::Label::new(RichText::new(tr(text)).color(theme::text_dim())).wrap());
                        ui.add_space(theme::SPACE_4);
                        ui.horizontal(|ui| {
                            // Nokta ilerleme
                            for i in 0..TOUR.len() {
                                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                                let col = if i == step { theme::accent() } else { theme::border_strong() };
                                ui.painter().circle_filled(r.center(), if i == step { 4.0 } else { 3.0 }, col);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let label = if last { tr("Bitir") } else { tr("İleri") };
                                if crate::widgets::primary_button(ui, label).clicked() {
                                    next = true;
                                }
                                if step > 0
                                    && ui.add(egui::Button::new(tr("Geri")).frame(false)).clicked()
                                {
                                    back = true;
                                }
                                if !last
                                    && ui
                                        .add(egui::Button::new(
                                            RichText::new(tr("Atla")).color(theme::text_dim()),
                                        ).frame(false))
                                        .on_hover_text(tr("Turu kapatır; Yardım menüsünden yeniden başlatılabilir"))
                                        .clicked()
                                {
                                    skip = true;
                                }
                            });
                        });
                    });
            });
        // Ok: balondan hedefe doğru küçük üçgen
        let c = card.response.rect;
        let card_painter = ctx.layer_painter(card.response.layer_id);
        let arrow = |tip: egui::Pos2, a: egui::Pos2, b: egui::Pos2| {
            card_painter.add(egui::Shape::convex_polygon(
                vec![tip, a, b],
                theme::bg_1(),
                Stroke::new(1.0, theme::border_strong()),
            ));
        };
        let ay = ring.center().y.clamp(c.top() + 16.0, c.bottom() - 16.0);
        let ax = ring.center().x.clamp(c.left() + 16.0, c.right() - 16.0);
        match side {
            0 => arrow(
                egui::pos2(c.left() - 9.0, ay),
                egui::pos2(c.left() + 1.0, ay - 8.0),
                egui::pos2(c.left() + 1.0, ay + 8.0),
            ),
            1 => arrow(
                egui::pos2(c.right() + 9.0, ay),
                egui::pos2(c.right() - 1.0, ay - 8.0),
                egui::pos2(c.right() - 1.0, ay + 8.0),
            ),
            2 => arrow(
                egui::pos2(ax, c.top() - 9.0),
                egui::pos2(ax - 8.0, c.top() + 1.0),
                egui::pos2(ax + 8.0, c.top() + 1.0),
            ),
            3 => arrow(
                egui::pos2(ax, c.bottom() + 9.0),
                egui::pos2(ax - 8.0, c.bottom() - 1.0),
                egui::pos2(ax + 8.0, c.bottom() - 1.0),
            ),
            _ => {}
        }
        let next = next || k_next;
        let back = back || (k_back && step > 0);
        let skip = skip || k_skip;
        let goto = |app: &mut Self, n: usize| {
            app.tour_step = Some(n);
            if let Some(d) = app.dock.as_mut() {
                crate::dock::focus_tab(d, TOUR[n].0);
            }
        };
        if skip {
            self.tour_step = None;
        } else if back {
            goto(self, step - 1);
        } else if next {
            if last {
                self.tour_step = None;
            } else {
                goto(self, step + 1);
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
    /// Hata bildirimi için sistem bilgisi (sürüm, GPU, FFmpeg, işletim sistemi, ses aygıtı).
    pub(crate) fn system_info(&self) -> String {
        let mut info = vec![
            format!("Regina {}", env!("CARGO_PKG_VERSION")),
            format!("GPU: {}", self.gpu_info),
            regina_media::ffmpeg_version(),
            format!("OS: {} {}", std::env::consts::OS, std::env::consts::ARCH),
        ];
        if let Some(dev) = self.playback.device_name() {
            info.push(format!("Audio: {dev}"));
        }
        info.join("\n")
    }

    /// Kullanım kılavuzu: Türkçede kurulum klasöründeki yerel kopya, yoksa çevrim içi README.
    pub(crate) fn open_user_guide(&mut self) {
        let local = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("kullanim.md")))
            .filter(|p| p.exists() && crate::i18n::language() == crate::i18n::Language::Turkish);
        match local {
            Some(p) => crate::panels::library::open_with_default(&p),
            None => crate::panels::library::open_with_default(Path::new(REPO_README)),
        }
    }

    /// Sorun bildir: sistem bilgisini panoya kopyalar, günlük klasörünü ve hata bildirim
    /// sayfasını açar.
    pub(crate) fn report_issue(&mut self, ctx: &egui::Context) {
        ctx.copy_text(self.system_info());
        let dir = dirs::data_dir().unwrap_or_default().join("Regina").join("logs");
        crate::panels::library::reveal(&dir);
        crate::panels::library::open_with_default(Path::new(REPO_ISSUES));
        self.toasts.info(tr(
            "Sistem bilgisi panoya kopyalandı; hata kaydına yapıştırıp son günlüğü ekleyin",
        ));
    }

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
                ui.ctx().copy_text(self.system_info());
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

/// Bağlamsal ipuçları (8.16): (kimlik, metin). Her biri ilk kullanımda bir kez gösterilir;
/// Yardım → "İpuçlarını yeniden göster" sıfırlar.
const TIPS: [(&str, &str); 4] = [
    ("first_clip", "İpucu: S ile oynatma kafasında bölün, klibin kenarından sürükleyerek kırpın."),
    (
        "first_keyframe",
        "İpucu: Shift+K keyframe şeritlerini açar; keyframe'leri timeline'da da sürükleyebilirsiniz.",
    ),
    (
        "color_workspace",
        "İpucu: Renk panelinden düzeltme ekleyin, sonucu skoplarla denetleyin; Önce / sonra ile karşılaştırın.",
    ),
    (
        "template",
        "İpucu: Şablonun metinlerini ve medyasını Özellikler'deki hızlı düzenleme panelinden değiştirin.",
    ),
];

impl ReginaApp {
    /// Koşulu sağlanan ve henüz gösterilmemiş ilk ipucunu bir kez gösterir. Proje her
    /// değiştiğinde ya da çalışma alanı değiştiğinde değerlendirilir (her karede değil).
    pub(crate) fn contextual_tips(&mut self) {
        if !self.tips_enabled {
            return;
        }
        // İki ipucu arasında en az 8 sn
        if self.tips_last.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(8)) {
            return;
        }
        let key = (self.ed.generation(), self.prefs.workspace as u8);
        if self.tips_key == Some(key) {
            return;
        }
        self.tips_key = Some(key);
        let seq = &self.ed.project.sequence;
        let has_clip = seq.all_clips().next().is_some();
        let has_key = seq.all_clips().any(|c| {
            let t = &c.transform;
            t.position.is_animated() || t.scale.is_animated() || t.rotation.is_animated()
        });
        let cond = |id: &str| match id {
            "first_clip" => has_clip && self.ed.project.template.is_none(),
            "first_keyframe" => has_key,
            "color_workspace" => self.prefs.workspace == crate::dock::Workspace::Color,
            "template" => self.ed.project.template.is_some() && !self.template_panel_hidden,
            _ => false,
        };
        let Some((id, text)) =
            TIPS.iter().find(|(id, _)| cond(id) && !self.prefs.seen_tips.iter().any(|s| s == id))
        else {
            return;
        };
        self.prefs.seen_tips.push(id.to_string());
        self.prefs.save();
        self.toasts.info(tr(text));
        // Bekleyen başka ipucu varsa süre dolunca yeniden değerlendirilir
        self.tips_last = Some(std::time::Instant::now());
        self.tips_key = None;
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
