//! Başlangıç ekranı (Faz 8C, Ö5): tam pencere karşılama görünümü.
//!
//! Solda 220 px'lik ray (logo, gezinme, ikincil eylemler), sağda en çok 1080 px genişlikte
//! ortalanmış içerik: yeni proje kartları, şablonlar, son projeler. Kartlarda önizleme alanı ile
//! yazı ayrı kutulardadır; hiçbir şey birbirine binmez.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::{icons, theme};
use egui::{Align2, FontId, Rect, RichText, Sense, Ui, pos2, vec2};
use regina_core::{ProjectSettings, Rational};
use std::path::{Path, PathBuf};

/// Başlangıç ekranının sayfası.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WelcomePage {
    #[default]
    Home,
    Templates,
    Learn,
}

#[derive(Default)]
pub struct WelcomeState {
    pub page: WelcomePage,
    /// Bütün ön ayarlar açık mı ("Tümünü gör")?
    pub all_presets: bool,
    /// Son projelerde arama.
    pub search: String,
    /// Şablon galerisi kategori süzgeci (0 = tümü, son = benim şablonlarım).
    pub template_cat: usize,
    /// Şablon galerisinde arama.
    pub template_search: String,
    /// Oran süzgeci: 0 tümü, 1 yatay, 2 dikey, 3 kare.
    pub template_aspect: usize,
    logo: Option<egui::TextureHandle>,
}

/// Bir proje ön ayarı: ad, platform açıklaması, çözünürlük, kare hızı.
#[derive(Clone, Copy)]
struct Preset {
    name: &'static str,
    note: &'static str,
    w: u32,
    h: u32,
    fps: Rational,
}

const fn preset(name: &'static str, note: &'static str, w: u32, h: u32, fps: Rational) -> Preset {
    Preset { name, note, w, h, fps }
}

/// Tek satırdaki hızlı başlangıç kartları.
const QUICK: [Preset; 4] = [
    preset("16:9", "YouTube", 1920, 1080, Rational::FPS_30),
    preset("9:16", "Shorts · Reels · TikTok", 1080, 1920, Rational::FPS_30),
    preset("1:1", "Kare", 1080, 1080, Rational::FPS_30),
    preset("4:5", "Instagram gönderi", 1080, 1350, Rational::FPS_30),
];

/// "Tümünü gör" ile açılan gruplar.
const GROUPS: [(&str, &[Preset]); 4] = [
    (
        "Yatay (16:9)",
        &[
            preset("4K UHD", "16:9", 3840, 2160, Rational::FPS_30),
            preset("1440p", "16:9", 2560, 1440, Rational::FPS_30),
            preset("1080p", "16:9", 1920, 1080, Rational::FPS_30),
            preset("720p", "16:9", 1280, 720, Rational::FPS_30),
        ],
    ),
    (
        "Dikey ve kare",
        &[
            preset("9:16", "Shorts · Reels · TikTok · hikâye", 1080, 1920, Rational::FPS_30),
            preset("1:1", "Kare", 1080, 1080, Rational::FPS_30),
            preset("4:5", "Instagram gönderi", 1080, 1350, Rational::FPS_30),
        ],
    ),
    (
        "Sinema ve klasik",
        &[
            preset("21:9", "Sinema", 2560, 1080, Rational::FPS_24),
            preset("2.39:1", "Geniş sinema", 2560, 1072, Rational::FPS_24),
            preset("4:3", "Klasik", 1440, 1080, Rational::FPS_30),
            preset("2:3", "Pinterest", 1080, 1620, Rational::FPS_30),
        ],
    ),
    (
        "Yayın",
        &[
            preset("1080p60", "Twitch · canlı yayın", 1920, 1080, Rational::FPS_60),
            preset("720p60", "Canlı yayın", 1280, 720, Rational::FPS_60),
        ],
    ),
];

const RAIL_W: f32 = 220.0;
const CONTENT_MAX: f32 = 1080.0;
const PRESET_CARD: egui::Vec2 = egui::Vec2::new(148.0, 150.0);
const PRESET_PREVIEW_H: f32 = 84.0;
const RECENT_CARD: egui::Vec2 = egui::Vec2::new(208.0, 158.0);
const RECENT_THUMB_H: f32 = 117.0;

impl ReginaApp {
    /// Başlangıç ekranını bütün pencereye çizer.
    pub(crate) fn welcome_ui(&mut self, ui: &mut Ui) {
        let close = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if close {
            self.dialogs.start_screen = false;
            return;
        }
        // Videoyu bırakınca yeni proje + içe aktarma
        let dropped: Vec<PathBuf> =
            ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            self.new_project(ProjectSettings::default());
            self.import_paths(dropped, None);
            self.dialogs.start_screen = false;
            return;
        }
        let full = ui.max_rect();
        let rail = Rect::from_min_size(full.min, vec2(RAIL_W, full.height()));
        ui.painter().rect_filled(rail, 0, theme::bg_0());
        ui.painter().vline(
            rail.right(),
            rail.y_range(),
            egui::Stroke::new(1.0, theme::border_subtle()),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(rail.shrink(theme::SPACE_6)), |ui| {
            self.welcome_rail(ui);
        });
        let content = Rect::from_min_max(pos2(rail.right(), full.top()), full.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let w = (ui.available_width() - 2.0 * theme::SPACE_7).min(CONTENT_MAX);
                let pad = ((ui.available_width() - w) / 2.0).max(theme::SPACE_7);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.add_space(theme::SPACE_7);
                        match self.welcome.page {
                            WelcomePage::Home => self.welcome_home(ui),
                            WelcomePage::Templates => self.welcome_templates(ui, true),
                            WelcomePage::Learn => self.welcome_learn(ui),
                        }
                        ui.add_space(theme::SPACE_7);
                    });
                });
            });
        });
        ui.allocate_rect(full, Sense::hover());
    }

    fn welcome_rail(&mut self, ui: &mut Ui) {
        let logo = self
            .welcome
            .logo
            .get_or_insert_with(|| {
                let px = crate::app_icon::rgba(64);
                let img = egui::ColorImage::from_rgba_unmultiplied([64, 64], &px);
                ui.ctx().load_texture("regina-logo", img, egui::TextureOptions::LINEAR)
            })
            .clone();
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&logo).fit_to_exact_size(vec2(32.0, 32.0)));
            ui.vertical(|ui| {
                ui.label(RichText::new("Regina").size(theme::SIZE_TITLE).family(theme::semibold()));
                ui.label(
                    RichText::new(format!("{} {}", tr("Sürüm"), env!("CARGO_PKG_VERSION")))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_dim()),
                );
            });
        });
        ui.add_space(theme::SPACE_7);
        for (page, icon, label) in [
            (WelcomePage::Home, icons::HOME, tr("Ana sayfa")),
            (WelcomePage::Templates, icons::TEMPLATE, tr("Şablonlar")),
            (WelcomePage::Learn, icons::LEARN, tr("Öğren")),
        ] {
            if nav_item(ui, self.welcome.page == page, icon, label).clicked() {
                self.welcome.page = page;
            }
        }
        ui.add_space(theme::SPACE_5);
        ui.separator();
        ui.add_space(theme::SPACE_5);
        let bw = ui.available_width();
        if ui
            .add(
                egui::Button::new(icons::label(icons::OPEN, tr("Proje aç…")))
                    .min_size(vec2(bw, 32.0)),
            )
            .clicked()
        {
            self.open_project_dialog();
            self.dialogs.start_screen = false;
        }
        // Görsel düzenleyici (Faz 10)
        if ui
            .add(
                egui::Button::new(icons::label(icons::IMAGE_DOC, tr("Yeni görsel…")))
                    .min_size(vec2(bw, 32.0)),
            )
            .clicked()
        {
            self.new_image_dialog();
        }
        if ui
            .add(
                egui::Button::new(icons::label(icons::IMAGE, tr("Görsel aç…")))
                    .min_size(vec2(bw, 32.0)),
            )
            .clicked()
        {
            self.open_image_dialog();
        }
        // Ses düzenleyici (Faz 11)
        let half = (bw - theme::SPACE_2) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::SPACE_2;
            if ui
                .add(
                    egui::Button::new(icons::label(icons::AUDIO, tr("Yeni ses…")))
                        .min_size(vec2(half, 32.0)),
                )
                .clicked()
            {
                self.new_wave_dialog();
            }
            if ui
                .add(
                    egui::Button::new(icons::label(icons::MUSIC, tr("Ses aç…")))
                        .min_size(vec2(half, 32.0)),
                )
                .clicked()
            {
                self.open_wave_dialog();
            }
        });
        // Çok kanallı ses oturumu (Faz 14)
        if ui
            .add(
                egui::Button::new(icons::label(icons::MUSIC, tr("Yeni ses oturumu (DAW)…")))
                    .min_size(vec2(bw, 32.0)),
            )
            .clicked()
        {
            self.new_session_dialog();
        }
        if ui
            .add(
                egui::Button::new(RichText::new(icons::label(icons::RECORD, tr("Ekran kaydı"))))
                    .min_size(vec2(bw, 32.0)),
            )
            .clicked()
        {
            self.dialogs.start_screen = false;
            self.open_record_dialog();
        }
        // Altta: ayarlar, açılışta göster, düzenleyiciye geç
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(tr("Düzenleyiciye geç")).color(theme::accent()),
                    )
                    .frame(false),
                )
                .on_hover_text(tr("Boş bir projeyle düzenleyiciyi aç (Esc)"))
                .clicked()
            {
                self.dialogs.start_screen = false;
            }
            ui.checkbox(&mut self.prefs.show_start_screen, tr("Açılışta göster"));
            if ui
                .add(egui::Button::new(icons::label(icons::SETTINGS, tr("Ayarlar"))).frame(false))
                .clicked()
            {
                self.dialogs.preferences = true;
            }
        });
    }

    fn welcome_home(&mut self, ui: &mut Ui) {
        // Yeni proje
        if section_header(
            ui,
            tr("Yeni proje"),
            Some(if self.welcome.all_presets {
                tr("Daha az göster")
            } else {
                tr("Tümünü gör")
            }),
        ) {
            self.welcome.all_presets = !self.welcome.all_presets;
        }
        if self.welcome.all_presets {
            for (group, presets) in GROUPS {
                ui.label(RichText::new(tr(group)).color(theme::text_dim()));
                ui.add_space(theme::SPACE_2);
                self.preset_row(ui, presets, false);
                ui.add_space(theme::SPACE_5);
            }
        } else {
            self.preset_row(ui, &QUICK, true);
        }
        ui.add_space(theme::SPACE_8);
        self.welcome_templates(ui, false);
        ui.add_space(theme::SPACE_8);
        self.welcome_recent(ui);
    }

    fn preset_row(&mut self, ui: &mut Ui, presets: &[Preset], custom: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(theme::SPACE_5, theme::SPACE_5);
            for p in presets {
                let fps = p.fps.as_f64();
                let sub = format!("{}×{} · {:.0} fps", p.w, p.h, fps);
                let resp = preset_card(ui, Some((p.w, p.h)), p.name, tr(p.note), &sub);
                if resp.clicked() {
                    let s = ProjectSettings {
                        width: p.w,
                        height: p.h,
                        fps: p.fps,
                        ..ProjectSettings::default()
                    };
                    self.new_project(s);
                    self.dialogs.start_screen = false;
                }
            }
            if custom {
                let resp = preset_card(ui, None, tr("Özel…"), tr("Çözünürlük ve FPS"), "");
                if resp.clicked() {
                    self.new_project(ProjectSettings::default());
                    self.dialogs.start_screen = false;
                    self.open_project_settings();
                }
            }
        });
    }

    fn welcome_templates(&mut self, ui: &mut Ui, page: bool) {
        use crate::templates::{BUILTINS, CATEGORIES};
        let user = crate::project_tools::list_templates();
        let more = (!page).then(|| tr("Tümünü gör"));
        if section_header(ui, tr("Şablonlar"), more) {
            self.welcome.page = WelcomePage::Templates;
        }
        let mine = CATEGORIES.len() + 1;
        if page {
            // Kategori süzgeci: Tümü, kategoriler, Benim şablonlarım
            let mut opts: Vec<(usize, &str)> = vec![(0, tr("Tümü"))];
            opts.extend(CATEGORIES.iter().enumerate().map(|(i, c)| (i + 1, tr(c))));
            opts.push((mine, tr("Benim şablonlarım")));
            crate::widgets::segmented(ui, &mut self.welcome.template_cat, &opts);
            ui.add_space(theme::SPACE_3);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.welcome.template_search)
                        .hint_text(icons::label(icons::SEARCH, tr("Şablonlarda ara")))
                        .desired_width(220.0),
                )
                .accessible_name(tr("Şablonlarda ara"));
                ui.add_space(theme::SPACE_4);
                let aspects =
                    [(0, tr("Tüm oranlar")), (1, tr("Yatay")), (2, tr("Dikey")), (3, tr("Kare"))];
                crate::widgets::segmented(ui, &mut self.welcome.template_aspect, &aspects);
            });
            ui.add_space(theme::SPACE_5);
        }
        let cat = if page { self.welcome.template_cat } else { 0 };
        let q =
            if page { self.welcome.template_search.trim().to_lowercase() } else { String::new() };
        let aspect = if page { self.welcome.template_aspect } else { 0 };
        let aspect_ok = |w: u32, h: u32| match aspect {
            1 => w > h,
            2 => h > w,
            3 => w == h,
            _ => true,
        };
        let text_ok =
            |parts: &[&str]| q.is_empty() || parts.iter().any(|p| p.to_lowercase().contains(&q));
        let builtins: Vec<&crate::templates::Builtin> = BUILTINS
            .iter()
            .filter(|b| cat == 0 || (cat <= CATEGORIES.len() && b.category == CATEGORIES[cat - 1]))
            .filter(|b| aspect_ok(b.size.0, b.size.1))
            .filter(|b| text_ok(&[tr(b.name), tr(b.description), tr(b.category)]))
            .take(if page { usize::MAX } else { 4 })
            .collect();
        let show_builtins = cat != mine;
        let mut open_builtin = None;
        if page && show_builtins && builtins.is_empty() {
            empty_note(
                ui,
                icons::SEARCH,
                tr("Eşleşen şablon yok"),
                tr("Aramayı ya da süzgeçleri değiştirmeyi deneyin."),
            );
        }
        if show_builtins && !builtins.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(theme::SPACE_5, theme::SPACE_5);
                for b in &builtins {
                    if template_card(ui, b).clicked() {
                        open_builtin = Some(b.id);
                    }
                }
            });
        }
        if let Some(id) = open_builtin {
            if let Some(b) = BUILTINS.iter().find(|b| b.id == id) {
                self.new_from_builtin(b);
                self.dialogs.start_screen = false;
            }
            return;
        }
        if !(page && (cat == 0 || cat == mine)) {
            return;
        }
        ui.add_space(theme::SPACE_6);
        ui.label(RichText::new(tr("Benim şablonlarım")).color(theme::text_dim()));
        ui.add_space(theme::SPACE_2);
        let user: Vec<PathBuf> = user
            .into_iter()
            .filter(|t| text_ok(&[&t.file_stem().unwrap_or_default().to_string_lossy()]))
            .collect();
        if user.is_empty() && !q.is_empty() {
            return;
        }
        if user.is_empty() {
            empty_note(
                ui,
                icons::TEMPLATE,
                tr("Henüz şablon yok"),
                tr(
                    "Bir projeyi Dosya → Proje → Şablon olarak kaydet ile şablona dönüştürebilirsiniz.",
                ),
            );
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(theme::SPACE_5, theme::SPACE_5);
            for t in user {
                let name =
                    t.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let resp = recent_card(ui, None, &name, tr("Şablon"), true);
                if resp.clicked() {
                    self.new_from_template(&t);
                    self.dialogs.start_screen = false;
                }
            }
        });
    }

    fn welcome_recent(&mut self, ui: &mut Ui) {
        let has = !self.prefs.recent.is_empty();
        let clear = section_header(ui, tr("Son projeler"), has.then(|| tr("Listeyi temizle")));
        if clear {
            self.prefs.recent.clear();
            self.prefs.save();
        }
        if !has {
            empty_note(
                ui,
                icons::PROJECT,
                tr("Henüz proje yok"),
                tr(
                    "Yukarıdan bir boyut seçerek ya da bir videoyu bu pencereye bırakarak başlayın.",
                ),
            );
            if ui.button(icons::label(icons::LEARN, tr("İlk adımlar turunu başlat"))).clicked() {
                self.dialogs.start_screen = false;
                self.start_tour();
            }
            return;
        }
        if self.prefs.recent.len() > 8 {
            ui.add(
                egui::TextEdit::singleline(&mut self.welcome.search)
                    .hint_text(icons::label(icons::SEARCH, tr("Son projelerde ara")))
                    .desired_width(240.0),
            )
            .accessible_name(tr("Son projelerde ara"));
            ui.add_space(theme::SPACE_4);
        }
        let q = self.welcome.search.to_lowercase();
        let recent: Vec<PathBuf> = self
            .prefs
            .recent
            .iter()
            .filter(|p| q.is_empty() || p.to_string_lossy().to_lowercase().contains(&q))
            .cloned()
            .collect();
        let now = crate::project_tools::now_secs();
        let mut remove = None;
        let mut relink: Option<PathBuf> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(theme::SPACE_5, theme::SPACE_5);
            for p in recent {
                let exists = p.exists();
                let name =
                    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let meta = if exists {
                    modified_secs(&p)
                        .map(|t| crate::project_tools::relative_age(now, t))
                        .unwrap_or_default()
                } else {
                    tr("Bulunamadı").to_string()
                };
                let thumb = self.textures.project_thumb(ui.ctx(), &p);
                let resp = recent_card(ui, thumb.as_ref(), &name, &meta, exists)
                    .on_hover_text(p.display().to_string());
                if resp.clicked() {
                    if exists {
                        self.open_project(&p);
                        self.dialogs.start_screen = false;
                    } else {
                        relink = Some(p.clone());
                    }
                }
                resp.context_menu(|ui| {
                    if exists && ui.button(tr("Aç")).clicked() {
                        self.open_project(&p);
                        self.dialogs.start_screen = false;
                        ui.close();
                    }
                    if !exists && ui.button(tr("Bul…")).clicked() {
                        relink = Some(p.clone());
                        ui.close();
                    }
                    if exists && ui.button(tr("Klasörde göster")).clicked() {
                        if let Some(dir) = p.parent() {
                            crate::panels::library::open_with_default(dir);
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(RichText::new(tr("Listeden kaldır")).color(theme::danger()))
                        .clicked()
                    {
                        remove = Some(p.clone());
                        ui.close();
                    }
                });
            }
        });
        if let Some(p) = remove {
            self.prefs.recent.retain(|x| *x != p);
            self.prefs.save();
        }
        if let Some(old) = relink {
            if let Some(new) = crate::fsdialog::FileDialog::new()
                .add_filter("Regina", &[regina_core::project_file::EXTENSION])
                .pick_file()
            {
                for r in self.prefs.recent.iter_mut() {
                    if *r == old {
                        *r = new.clone();
                    }
                }
                self.prefs.save();
            }
        }
    }

    fn welcome_learn(&mut self, ui: &mut Ui) {
        section_header(ui, tr("Öğren"), None);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(theme::SPACE_5, theme::SPACE_5);
            if learn_card(ui, icons::LEARN, tr("İlk adımlar turu"), tr("5 adımda arayüzü tanıyın"))
                .clicked()
            {
                self.dialogs.start_screen = false;
                self.start_tour();
            }
            if learn_card(
                ui,
                icons::KEYBOARD,
                tr("Kısayol kartı"),
                tr("Yazdırılabilir kısayol özeti"),
            )
            .clicked()
            {
                self.export_shortcut_sheet();
            }
            if learn_card(
                ui,
                icons::RECORD,
                tr("Ekran kaydı"),
                tr("Ekranı ve sesi kaydedip düzenleyin"),
            )
            .clicked()
            {
                self.dialogs.start_screen = false;
                self.open_record_dialog();
            }
        });
    }
}

/// Dosyanın değiştirilme zamanı (Unix saniye).
fn modified_secs(p: &Path) -> Option<u64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    m.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// Bölüm başlığı: solda başlık, sağda isteğe bağlı bağlantı. Bağlantıya tıklandıysa `true`.
fn section_header(ui: &mut Ui, title: &str, link: Option<&str>) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(theme::SIZE_HEADING).family(theme::semibold()));
        if let Some(l) = link {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clicked = ui
                    .add(egui::Button::new(RichText::new(l).color(theme::accent())).frame(false))
                    .clicked();
            });
        }
    });
    ui.add_space(theme::SPACE_4);
    clicked
}

/// Boş durum notu: simge, başlık, bir cümle.
fn empty_note(ui: &mut Ui, icon: &str, title: &str, text: &str) {
    egui::Frame::new()
        .fill(theme::bg_2())
        .corner_radius(theme::RADIUS_M)
        .inner_margin(egui::Margin::same(theme::SPACE_5 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().min(520.0));
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon).size(24.0).color(theme::text_faint()));
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).family(theme::semibold()));
                    ui.add(
                        egui::Label::new(
                            RichText::new(text).size(theme::SIZE_SMALL).color(theme::text_dim()),
                        )
                        .wrap(),
                    );
                });
            });
        });
}

/// Sol ray gezinme öğesi.
fn nav_item(ui: &mut Ui, on: bool, icon: &str, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, label));
    let bg = if on {
        Some(theme::accent_bg())
    } else if resp.hovered() {
        Some(theme::bg_3())
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().rect_filled(rect, theme::RADIUS_S, bg);
    }
    let color = if on { theme::text() } else { theme::text_dim() };
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        icon,
        FontId::proportional(16.0),
        if on { theme::accent() } else { color },
    );
    ui.painter().text(
        pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(theme::SIZE_BODY),
        color,
    );
    if resp.has_focus() {
        crate::widgets::focus_ring(ui, rect, theme::RADIUS_S);
    }
    resp
}

/// Kart zemini: üzerine gelince kenarlık belirginleşir; odakta halka.
fn card_frame(ui: &Ui, rect: Rect, resp: &egui::Response) {
    let hovered = resp.hovered();
    ui.painter().rect(
        rect,
        theme::RADIUS_M,
        theme::bg_2(),
        egui::Stroke::new(1.0, if hovered { theme::border_strong() } else { theme::border() }),
        egui::StrokeKind::Inside,
    );
    if resp.has_focus() {
        crate::widgets::focus_ring(ui, rect, theme::RADIUS_M);
    }
}

/// Metni genişliğe sığdırır ("…" ile).
fn elide(ui: &Ui, text: &str, font: &FontId, max_w: f32) -> String {
    let w =
        |t: &str| ui.painter().layout_no_wrap(t.to_owned(), font.clone(), theme::text()).size().x;
    if w(text) <= max_w {
        return text.to_owned();
    }
    let mut out = String::new();
    for ch in text.chars() {
        if w(&format!("{out}{ch}…")) > max_w {
            break;
        }
        out.push(ch);
    }
    format!("{out}…")
}

/// Yeni proje kartı (148×132): üstte en-boy önizlemesi kendi alanında, altta ad ve ayrıntı.
fn preset_card(
    ui: &mut Ui,
    aspect: Option<(u32, u32)>,
    name: &str,
    note: &str,
    sub: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(PRESET_CARD, Sense::click());
    let label = format!("{name} {note} {sub}");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    card_frame(ui, rect, &resp);
    let preview = Rect::from_min_size(rect.min, vec2(rect.width(), PRESET_PREVIEW_H));
    ui.painter().rect_filled(
        preview.shrink(1.0),
        egui::CornerRadius { nw: theme::RADIUS_M, ne: theme::RADIUS_M, sw: 0, se: 0 },
        theme::bg_0(),
    );
    match aspect {
        Some((w, h)) => {
            let (w, h) = (w as f32, h as f32);
            let s = (72.0 / w).min(56.0 / h);
            let r = Rect::from_center_size(preview.center(), vec2(w * s, h * s));
            ui.painter().rect(
                r,
                theme::RADIUS_XS,
                theme::accent_bg(),
                egui::Stroke::new(1.5, theme::accent()),
                egui::StrokeKind::Inside,
            );
        }
        None => {
            ui.painter().text(
                preview.center(),
                Align2::CENTER_CENTER,
                icons::PLUS,
                FontId::proportional(24.0),
                theme::text_dim(),
            );
        }
    }
    let x = rect.left() + theme::SPACE_4;
    let maxw = rect.width() - 2.0 * theme::SPACE_4;
    let f1 = FontId::new(theme::SIZE_BODY, theme::semibold());
    ui.painter().text(
        pos2(x, preview.bottom() + 8.0),
        Align2::LEFT_TOP,
        elide(ui, name, &f1, maxw),
        f1,
        theme::text(),
    );
    let f2 = FontId::proportional(theme::SIZE_SMALL);
    ui.painter().text(
        pos2(x, preview.bottom() + 26.0),
        Align2::LEFT_TOP,
        elide(ui, note, &f2, maxw),
        f2.clone(),
        theme::text_dim(),
    );
    ui.painter().text(
        pos2(x, preview.bottom() + 42.0),
        Align2::LEFT_TOP,
        elide(ui, sub, &f2, maxw),
        f2,
        theme::text_faint(),
    );
    let tip = if note.is_empty() { name.to_owned() } else { format!("{name} · {note}  {sub}") };
    resp.on_hover_text(tip)
}

/// Son proje / şablon kartı (208×158): küçük resim, ad ve tek satır ayrıntı; kayıp projede
/// küçük resim soluk ve sağ üstte uyarı rozeti (yazının üstüne binmez).
fn recent_card(
    ui: &mut Ui,
    thumb: Option<&egui::TextureHandle>,
    name: &str,
    meta: &str,
    exists: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(RECENT_CARD, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    card_frame(ui, rect, &resp);
    let img = Rect::from_min_size(rect.min, vec2(rect.width(), RECENT_THUMB_H)).shrink(1.0);
    let tint = if exists { egui::Color32::WHITE } else { egui::Color32::from_white_alpha(100) };
    match thumb {
        Some(t) => {
            ui.painter().image(
                t.id(),
                img,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                tint,
            );
        }
        None => {
            ui.painter().rect_filled(
                img,
                egui::CornerRadius { nw: theme::RADIUS_M, ne: theme::RADIUS_M, sw: 0, se: 0 },
                theme::bg_0(),
            );
            ui.painter().text(
                img.center(),
                Align2::CENTER_CENTER,
                icons::PROJECT,
                FontId::proportional(28.0),
                theme::text_faint(),
            );
        }
    }
    if !exists {
        let badge =
            Rect::from_min_size(pos2(img.right() - 28.0, img.top() + 8.0), vec2(20.0, 20.0));
        ui.painter().rect_filled(badge, theme::RADIUS_XS, theme::warning_bg());
        ui.painter().text(
            badge.center(),
            Align2::CENTER_CENTER,
            icons::WARNING,
            FontId::proportional(13.0),
            theme::warning(),
        );
    }
    let x = rect.left() + theme::SPACE_4;
    let maxw = rect.width() - 2.0 * theme::SPACE_4;
    let f1 = FontId::new(theme::SIZE_BODY, theme::semibold());
    ui.painter().text(
        pos2(x, img.bottom() + 6.0),
        Align2::LEFT_TOP,
        elide(ui, name, &f1, maxw),
        f1,
        if exists { theme::text() } else { theme::text_dim() },
    );
    let f2 = FontId::proportional(theme::SIZE_SMALL);
    ui.painter().text(
        pos2(x, img.bottom() + 23.0),
        Align2::LEFT_TOP,
        elide(ui, meta, &f2, maxw),
        f2,
        if exists { theme::text_dim() } else { theme::warning() },
    );
    resp
}

/// Öğren kartı: simge, başlık, bir cümle.
fn learn_card(ui: &mut Ui, icon: &str, title: &str, text: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(240.0, 88.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    card_frame(ui, rect, &resp);
    ui.painter().text(
        pos2(rect.left() + 16.0, rect.top() + 18.0),
        Align2::LEFT_TOP,
        icon,
        FontId::proportional(22.0),
        theme::accent(),
    );
    let f1 = FontId::new(theme::SIZE_BODY, theme::semibold());
    ui.painter().text(
        pos2(rect.left() + 52.0, rect.top() + 18.0),
        Align2::LEFT_TOP,
        title,
        f1,
        theme::text(),
    );
    let f2 = FontId::proportional(theme::SIZE_SMALL);
    let t = elide(ui, text, &f2, rect.width() - 68.0);
    ui.painter().text(
        pos2(rect.left() + 52.0, rect.top() + 40.0),
        Align2::LEFT_TOP,
        t,
        f2,
        theme::text_dim(),
    );
    resp
}

/// En-boy oranının adı (16:9, 9:16, 1:1, 4:5, 21:9, 4:3); bilinmiyorsa "G×Y".
fn aspect_label(w: u32, h: u32) -> String {
    let r = w as f32 / h.max(1) as f32;
    for (a, b, name) in [
        (16.0, 9.0, "16:9"),
        (9.0, 16.0, "9:16"),
        (1.0, 1.0, "1:1"),
        (4.0, 5.0, "4:5"),
        (21.0, 9.0, "21:9"),
        (2560.0, 1080.0, "21:9"),
        (4.0, 3.0, "4:3"),
    ] {
        if (r - a / b).abs() < 0.02 {
            return name.to_string();
        }
    }
    format!("{w}×{h}")
}

/// Yerleşik şablon kartı (208×158): durağan önizleme (zemin rengi, oran çerçevesi, vurgu çizgisi
/// ve şablon adı), altında ad ve "oran · süre".
fn template_card(ui: &mut Ui, b: &crate::templates::Builtin) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(RECENT_CARD, Sense::click());
    let name = tr(b.name);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    card_frame(ui, rect, &resp);
    let thumb = Rect::from_min_size(rect.min, vec2(rect.width(), RECENT_THUMB_H)).shrink(1.0);
    let p = ui.painter();
    p.rect_filled(
        thumb,
        egui::CornerRadius { nw: theme::RADIUS_M, ne: theme::RADIUS_M, sw: 0, se: 0 },
        theme::bg_0(),
    );
    let (w, h) = (b.size.0 as f32, b.size.1 as f32);
    let s = ((thumb.width() - 16.0) / w).min((thumb.height() - 12.0) / h);
    let frame = Rect::from_center_size(thumb.center(), vec2(w * s, h * s));
    let to32 = crate::widgets::to_color32;
    p.rect_filled(frame, theme::RADIUS_XS, to32(b.bg));
    p.rect_filled(
        Rect::from_center_size(frame.center() + vec2(0.0, 10.0), vec2(frame.width() * 0.45, 3.0)),
        1,
        to32(b.accent),
    );
    let fsz = (frame.height() * 0.13).clamp(8.0, 13.0);
    let title = elide(ui, name, &FontId::new(fsz, theme::semibold()), frame.width() - 8.0);
    p.text(
        frame.center() - vec2(0.0, 2.0),
        Align2::CENTER_BOTTOM,
        title,
        FontId::new(fsz, theme::semibold()),
        egui::Color32::WHITE,
    );
    let x = rect.left() + theme::SPACE_4;
    let maxw = rect.width() - 2.0 * theme::SPACE_4;
    let f1 = FontId::new(theme::SIZE_BODY, theme::semibold());
    p.text(
        pos2(x, thumb.bottom() + 6.0),
        Align2::LEFT_TOP,
        elide(ui, name, &f1, maxw),
        f1,
        theme::text(),
    );
    let meta = format!(
        "{} · {:.0} {}  ·  {}",
        aspect_label(b.size.0, b.size.1),
        b.secs,
        tr("sn"),
        tr(b.category)
    );
    let f2 = FontId::proportional(theme::SIZE_SMALL);
    p.text(
        pos2(x, thumb.bottom() + 23.0),
        Align2::LEFT_TOP,
        elide(ui, &meta, &f2, maxw),
        f2,
        theme::text_dim(),
    );
    resp.on_hover_text(tr(b.description))
}
