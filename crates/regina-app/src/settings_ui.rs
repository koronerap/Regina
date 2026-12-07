//! Ayarlar penceresi (8.13).
//!
//! - Solda kategori listesi, üstte arama: arama bütün kategorilerde süzer; eşleşen ayarlar
//!   kategori başlıklarıyla ve solda vurgu çizgisiyle gösterilir.
//! - Her ayarın altında bir satırlık soluk açıklama; birimler etikette ("… (sn)").
//! - Kategori başına "Varsayılanlara dön". Değişiklikler anında uygulanır (Uygula düğmesi yok);
//!   pencere kapanınca tercih dosyasına yazılır.

use crate::app::ReginaApp;
use crate::i18n::{Language, tr};
use crate::icons;
use crate::prefs::{Prefs, PreviewQuality};
use crate::theme;
use crate::widgets::{UiExt, human_bytes, row};
use egui::{RichText, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsCat {
    #[default]
    General,
    Appearance,
    Playback,
    Timeline,
    Captions,
    Performance,
    Storage,
    Agents,
}

impl SettingsCat {
    pub const ALL: [SettingsCat; 8] = [
        SettingsCat::General,
        SettingsCat::Appearance,
        SettingsCat::Playback,
        SettingsCat::Timeline,
        SettingsCat::Captions,
        SettingsCat::Performance,
        SettingsCat::Storage,
        SettingsCat::Agents,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsCat::General => tr("Genel"),
            SettingsCat::Appearance => tr("Görünüm"),
            SettingsCat::Playback => tr("Önizleme ve oynatma"),
            SettingsCat::Timeline => tr("Zaman çizelgesi"),
            SettingsCat::Captions => tr("Altyazı (whisper.cpp)"),
            SettingsCat::Performance => tr("Performans ve GPU"),
            SettingsCat::Storage => tr("Önbellek ve dosyalar"),
            SettingsCat::Agents => tr("Yapay zeka ajanları"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            SettingsCat::General => icons::SETTINGS,
            SettingsCat::Appearance => icons::SUN,
            SettingsCat::Playback => icons::PLAY,
            SettingsCat::Timeline => icons::TIMELINE,
            SettingsCat::Captions => icons::CAPTIONS,
            SettingsCat::Performance => icons::SPEED,
            SettingsCat::Storage => icons::FOLDER,
            SettingsCat::Agents => icons::AGENT,
        }
    }
}

/// Arama sırasında henüz çizilmemiş kategori başlığı (ilk eşleşen ayardan önce çizilir).
fn pending_header_id() -> egui::Id {
    egui::Id::unique("settings-pending-header")
}

/// Bir ayar: etiket + denetim satırı, altında soluk açıklama. Arama varsa ve etiket / açıklama
/// eşleşmiyorsa çizilmez; eşleşiyorsa solda vurgu çizgisi alır.
fn setting(ui: &mut Ui, q: &str, label: &str, desc: &str, add: impl FnOnce(&mut Ui)) {
    let hit = q.is_empty()
        || label.to_lowercase().contains(q)
        || (!desc.is_empty() && desc.to_lowercase().contains(q));
    if !hit {
        return;
    }
    if let Some(h) = ui.data_mut(|d| d.remove_temp::<String>(pending_header_id())) {
        ui.add_space(theme::SPACE_4);
        ui.label(RichText::new(h).size(theme::SIZE_HEADING).family(theme::semibold()));
        ui.add_space(theme::SPACE_2);
    }
    let r = ui.scope(|ui| {
        row(ui, label, add);
        if !desc.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(desc).size(theme::SIZE_SMALL).color(theme::text_dim()),
                )
                .wrap(),
            );
        }
    });
    if !q.is_empty() {
        let rect = r.response.rect;
        ui.painter().vline(
            rect.left() - theme::SPACE_3,
            rect.y_range(),
            egui::Stroke::new(2.0, theme::accent()),
        );
    }
    ui.add_space(theme::SPACE_4);
}

/// Bir anahtar ayarı (toggle).
fn switch(ui: &mut Ui, q: &str, label: &str, desc: &str, on: &mut bool) -> bool {
    let mut changed = false;
    setting(ui, q, label, desc, |ui| {
        changed = crate::widgets::toggle(ui, on, label).changed();
    });
    changed
}

impl ReginaApp {
    pub(crate) fn preferences_ui(&mut self, ctx: &egui::Context) {
        if !self.dialogs.preferences {
            return;
        }
        let mut open = true;
        crate::widgets::dialog_window(tr("Ayarlar"), ctx)
            .resizable(false)
            .fixed_size([720.0, 480.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    // Kategori listesi
                    ui.vertical(|ui| {
                        ui.set_width(190.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.dialogs.settings_search)
                                .hint_text(icons::label(icons::SEARCH, tr("Ayarlarda ara")))
                                .desired_width(f32::INFINITY),
                        )
                        .accessible_name(tr("Ayarlarda ara"));
                        ui.add_space(theme::SPACE_3);
                        let searching = !self.dialogs.settings_search.trim().is_empty();
                        for c in SettingsCat::ALL {
                            let sel = !searching && self.dialogs.settings_cat == c;
                            let r = ui.add(
                                egui::Button::selectable(
                                    sel,
                                    (icons::label(c.icon(), c.label()), egui::Atom::grow()),
                                )
                                .min_size(egui::vec2(190.0, theme::metrics().list_row_h + 4.0)),
                            );
                            if r.clicked() {
                                self.dialogs.settings_cat = c;
                                self.dialogs.settings_search.clear();
                            }
                        }
                        ui.add_space(theme::SPACE_3);
                        ui.separator();
                        if ui
                            .add(
                                egui::Button::new((
                                    icons::label(icons::KEYBOARD, tr("Kısayollar…")),
                                    egui::Atom::grow(),
                                ))
                                .frame(false)
                                .min_size(egui::vec2(190.0, theme::metrics().list_row_h + 4.0)),
                            )
                            .clicked()
                        {
                            self.dialogs.shortcuts = true;
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("settings-body")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.add_space(theme::SPACE_2);
                                ui.horizontal(|ui| {
                                    ui.add_space(theme::SPACE_4);
                                    ui.vertical(|ui| self.settings_body(ui));
                                });
                            });
                    });
                });
            });
        if !open {
            self.dialogs.preferences = false;
            self.prefs.save();
        }
    }

    fn settings_body(&mut self, ui: &mut Ui) {
        crate::widgets::set_label_column_max(ui, 230.0);
        let q = self.dialogs.settings_search.trim().to_lowercase();
        if q.is_empty() {
            let c = self.dialogs.settings_cat;
            ui.label(RichText::new(c.label()).size(theme::SIZE_HEADING).family(theme::semibold()));
            ui.add_space(theme::SPACE_4);
            self.settings_cat_ui(ui, c, "");
            if c != SettingsCat::Storage {
                ui.add_space(theme::SPACE_4);
                if ui
                    .button(icons::label(icons::RESET, tr("Varsayılanlara dön")))
                    .on_hover_text(tr(
                        "Bu kategorideki ayarları ilk kurulumdaki değerlerine döndürür",
                    ))
                    .clicked()
                {
                    self.reset_settings(c);
                }
            }
            return;
        }
        let before = ui.min_rect().bottom();
        for c in SettingsCat::ALL {
            ui.data_mut(|d| d.insert_temp(pending_header_id(), c.label().to_string()));
            self.settings_cat_ui(ui, c, &q);
        }
        ui.data_mut(|d| d.remove_temp::<String>(pending_header_id()));
        if ui.min_rect().bottom() <= before + 1.0 {
            ui.add_space(theme::SPACE_6);
            ui.label(RichText::new(tr("Eşleşen ayar yok")).color(theme::text_dim()));
        }
    }

    fn settings_cat_ui(&mut self, ui: &mut Ui, cat: SettingsCat, q: &str) {
        match cat {
            SettingsCat::General => {
                setting(
                    ui,
                    q,
                    tr("Dil"),
                    tr("Arayüz dili; değişiklik hemen uygulanır."),
                    |ui| {
                        let mut lang = self.prefs.language;
                        egui::ComboBox::from_id_salt("lang").selected_text(lang.label()).show_ui(
                            ui,
                            |ui| {
                                for l in Language::ALL {
                                    ui.selectable_value(&mut lang, l, l.label());
                                }
                            },
                        );
                        if lang != self.prefs.language {
                            self.prefs.language = lang;
                            crate::i18n::set_language(lang);
                        }
                    },
                );
                setting(
                    ui,
                    q,
                    tr("Otomatik kayıt (sn)"),
                    tr("Kurtarma kopyası bu aralıkla yazılır; 0 kapatır."),
                    |ui| {
                        ui.num(crate::widgets::dv(&mut self.prefs.autosave_secs).range(0..=3600));
                    },
                );
                switch(
                    ui,
                    q,
                    tr("Başlangıç ekranı"),
                    tr("Açılışta şablonları ve son projeleri gösterir."),
                    &mut self.prefs.show_start_screen,
                );
            }
            SettingsCat::Appearance => {
                setting(
                    ui,
                    q,
                    tr("Tema"),
                    tr("Sistem: Windows açık / koyu ayarını izler."),
                    |ui| {
                        let opts: Vec<_> =
                            theme::ThemeChoice::ALL.iter().map(|t| (*t, tr(t.label()))).collect();
                        if crate::widgets::segmented(ui, &mut self.prefs.theme, &opts) {
                            self.theme_dirty = true;
                        }
                    },
                );
                setting(
                    ui,
                    q,
                    tr("Yoğunluk"),
                    tr("Sıkı: düğmeler ve satırlar daha alçak, ekrana daha çok şey sığar."),
                    |ui| {
                        let opts: Vec<_> =
                            theme::Density::ALL.iter().map(|d| (*d, tr(d.label()))).collect();
                        if crate::widgets::segmented(ui, &mut self.prefs.density, &opts) {
                            self.theme_dirty = true;
                        }
                    },
                );
                setting(
                    ui,
                    q,
                    tr("Panel iç boşluğu"),
                    tr("Panellerin kenarı ile içeriği arasındaki boşluk (0 / 4 / 8 / 12 px)."),
                    |ui| {
                        let opts: Vec<_> =
                            theme::PanelPadding::ALL.iter().map(|p| (*p, tr(p.label()))).collect();
                        if crate::widgets::segmented(ui, &mut self.prefs.panel_padding, &opts) {
                            theme::set_panel_padding(self.prefs.panel_padding);
                            self.theme_dirty = true;
                        }
                    },
                );
                setting(
                    ui,
                    q,
                    tr("Arayüz ölçeği (%)"),
                    tr("Kısayollar: Ctrl+Shift+= / Ctrl+Shift+− / Ctrl+Shift+0"),
                    |ui| {
                        let mut pct = self.prefs.ui_scale * 100.0;
                        if ui
                            .add(
                                egui::Slider::new(&mut pct, 80.0..=200.0).step_by(5.0).suffix(" %"),
                            )
                            .changed()
                        {
                            self.prefs.ui_scale = pct / 100.0;
                            self.theme_dirty = true;
                        }
                    },
                );
                if switch(
                    ui,
                    q,
                    tr("Yüksek kontrast"),
                    tr(
                        "Kenarlıklar ve soluk metinler belirginleşir; düşük görme ve parlak ortamlar için.",
                    ),
                    &mut self.prefs.high_contrast,
                ) {
                    self.theme_dirty = true;
                }
                if switch(
                    ui,
                    q,
                    tr("Hareketi azalt"),
                    tr("Geçiş ve açılma animasyonlarını kapatır."),
                    &mut self.prefs.reduce_motion,
                ) {
                    self.theme_dirty = true;
                }
            }
            SettingsCat::Playback => {
                setting(
                    ui,
                    q,
                    tr("Önizleme kalitesi"),
                    tr("Otomatik: oynatırken düşük, dururken tam çözünürlük."),
                    |ui| {
                        let opts: Vec<_> =
                            PreviewQuality::ALL.iter().map(|q| (*q, tr(q.label()))).collect();
                        crate::widgets::segmented(ui, &mut self.prefs.preview_quality, &opts);
                    },
                );
                if switch(
                    ui,
                    q,
                    tr("Proxy medya kullan"),
                    tr(
                        "Varsa düşük çözünürlüklü kopyalarla oynatır; dışa aktarma her zaman özgün dosyayı kullanır.",
                    ),
                    &mut self.prefs.use_proxies,
                ) {
                    self.frames.clear();
                }
                switch(
                    ui,
                    q,
                    tr("Sürüklerken ses"),
                    tr("Oynatma kafasını sürüklerken sesi kısa parçalar halinde çalar."),
                    &mut self.prefs.scrub_audio,
                );
                switch(
                    ui,
                    q,
                    tr("Önizlemede hareket bulanıklığı"),
                    tr("Proje ayarlarında açıksa duraklatılmış önizlemede de uygulanır."),
                    &mut self.prefs.preview_motion_blur,
                );
            }
            SettingsCat::Timeline => {
                switch(
                    ui,
                    q,
                    tr("Yapışma"),
                    tr(
                        "Klipler sürüklenirken kenarlara, işaretçilere ve oynatma kafasına yapışır.",
                    ),
                    &mut self.prefs.snapping,
                );
                switch(
                    ui,
                    q,
                    tr("Klip küçük resimleri"),
                    tr("Video kliplerinde film şeridi çizer."),
                    &mut self.prefs.show_filmstrips,
                );
                switch(
                    ui,
                    q,
                    tr("Ses dalga formları"),
                    tr("Ses kliplerinde dalga formu çizer."),
                    &mut self.prefs.show_waveforms,
                );
                setting(
                    ui,
                    q,
                    tr("Görsel süresi (sn)"),
                    tr("Timeline'a eklenen fotoğrafların varsayılan süresi."),
                    |ui| {
                        ui.num(
                            crate::widgets::dv(&mut self.prefs.default_image_secs)
                                .range(0.5..=60.0)
                                .speed(0.1),
                        );
                    },
                );
            }
            SettingsCat::Captions => {
                let name = |p: &Option<std::path::PathBuf>| {
                    p.as_ref()
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                        .unwrap_or_else(|| tr("Seçilmedi").to_string())
                };
                let (cli, model) = (name(&self.prefs.whisper_cli), name(&self.prefs.whisper_model));
                setting(
                    ui,
                    q,
                    tr("Araç"),
                    tr("whisper.cpp komut satırı aracı (whisper-cli.exe)."),
                    |ui| {
                        let l = ui.label(cli);
                        if let Some(f) = &self.prefs.whisper_cli {
                            l.on_hover_text(f.display().to_string());
                        }
                        if ui.button(tr("Araç…")).clicked() {
                            if let Some(p) = crate::fsdialog::FileDialog::new()
                                .add_filter("whisper-cli", &["exe", "cmd", "bat"])
                                .pick_file()
                            {
                                self.prefs.whisper_cli = Some(p);
                            }
                        }
                    },
                );
                setting(
                    ui,
                    q,
                    tr("Model"),
                    tr("ggml / gguf model dosyası; büyük model daha doğru ama yavaştır."),
                    |ui| {
                        let l = ui.label(model);
                        if let Some(f) = &self.prefs.whisper_model {
                            l.on_hover_text(f.display().to_string());
                        }
                        if ui.button(tr("Model…")).clicked() {
                            if let Some(p) = crate::fsdialog::FileDialog::new()
                                .add_filter("ggml", &["bin", "gguf"])
                                .pick_file()
                            {
                                if self.prefs.whisper_cli.is_none() {
                                    self.prefs.whisper_cli =
                                        p.parent().and_then(crate::captions::guess_cli);
                                }
                                self.prefs.whisper_model = Some(p);
                            }
                        }
                    },
                );
                setting(ui, q, tr("Altyazı dili"), tr("tr, en, de… (boş = otomatik)"), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.prefs.caption_language)
                            .desired_width(60.0),
                    )
                    .accessible_name(tr("Altyazı dili"));
                });
            }
            SettingsCat::Performance => {
                if switch(
                    ui,
                    q,
                    tr("Donanım ile video çözme"),
                    tr(
                        "D3D11VA: GPU ile çözüp sistem belleğine kopyalar; sorun olursa yazılıma düşer.",
                    ),
                    &mut self.prefs.hardware_decode,
                ) {
                    regina_media::video::set_hardware_decode(self.prefs.hardware_decode);
                    self.frames.clear();
                }
                switch(
                    ui,
                    q,
                    tr("Donanım ile kodlama"),
                    tr("Dışa aktarmada NVENC / QSV / AMF varsayılan olarak açık gelir."),
                    &mut self.prefs.hardware_encode,
                );
                setting(
                    ui,
                    q,
                    tr("CLAP ses eklentileri"),
                    tr("Standart CLAP klasörlerindeki eklentileri yükleyip mikserde listeler."),
                    |ui| {
                        let label = if self.mixer.scanned {
                            format!("{} ({})", tr("Yeniden tara"), self.mixer.plugins.len())
                        } else {
                            tr("Tara").to_string()
                        };
                        if ui.button(label).clicked() {
                            self.mixer.plugins =
                                regina_audio::clap::scan(&regina_audio::clap::search_dirs());
                            self.mixer.scanned = true;
                            self.toasts.info(format!(
                                "{} {}",
                                self.mixer.plugins.len(),
                                tr("CLAP eklentisi bulundu")
                            ));
                        }
                    },
                );
                setting(
                    ui,
                    q,
                    tr("Görüntü efekti eklentileri"),
                    tr("Eklenti klasöründeki görüntü efektlerini yeniden yükler."),
                    |ui| {
                        let label =
                            format!("{} ({})", tr("Yeniden tara"), self.effect_plugins.len());
                        if ui.button(label).clicked() {
                            self.refresh_effect_plugins();
                        }
                    },
                );
            }
            SettingsCat::Storage => {
                let dir = self.store.cache_dir().display().to_string();
                setting(ui, q, tr("Önbellek klasörü"), &dir, |ui| {
                    ui.label(human_bytes(self.cache_size));
                    if ui.button(tr("Boyutu hesapla")).clicked() {
                        self.cache_size = self.store.cache_size();
                    }
                });
                setting(
                    ui,
                    q,
                    tr("Önbelleği temizle"),
                    tr(
                        "Küçük resim, dalga formu ve proxy dosyalarını siler; gerektiğinde yeniden üretilir.",
                    ),
                    |ui| {
                        if ui.button(tr("Temizle")).clicked() {
                            self.store.clear_disk_cache();
                            self.cache_size = self.store.cache_size();
                            self.toasts.info(tr("Önbellek temizlendi"));
                        }
                    },
                );
                setting(
                    ui,
                    q,
                    tr("Önizleme render önbelleği"),
                    tr("Render edilmiş önizleme bölümlerini bellekten atar."),
                    |ui| {
                        let n = self.render_cache.len();
                        if ui
                            .add_enabled(
                                n > 0,
                                egui::Button::new(format!("{} ({n})", tr("Temizle"))),
                            )
                            .clicked()
                        {
                            self.clear_render_cache();
                        }
                    },
                );
                for kind in crate::library::LibKind::ALL {
                    let n = crate::library::list(kind).len();
                    let help = format!("{} {} · {}", n, tr("öğe"), kind.help());
                    setting(ui, q, kind.label(), &help, |ui| {
                        if ui
                            .button(tr("Klasörü aç"))
                            .on_hover_text(crate::library::dir(kind).display().to_string())
                            .clicked()
                        {
                            crate::library::open(kind);
                        }
                    });
                }
                setting(
                    ui,
                    q,
                    tr("Günlük dosyaları"),
                    tr("Hata bildirirken bu klasördeki son günlüğü ekleyin."),
                    |ui| {
                        if ui.button(tr("Klasörü aç")).clicked() {
                            let dir =
                                dirs::data_dir().unwrap_or_default().join("Regina").join("logs");
                            crate::panels::library::reveal(&dir);
                        }
                    },
                );
            }
            SettingsCat::Agents => {
                let help = self.prefs.agent_access.help();
                setting(ui, q, tr("Ajan erişimi"), help, |ui| self.agent_access_combo(ui));
                let status = self.agent_status_text();
                setting(ui, q, tr("Bağlantı"), &status, |ui| {
                    if ui.button(icons::label(icons::AGENT, tr("Ajan etkinliği"))).clicked() {
                        self.dialogs.preferences = false;
                        self.open_agent_panel();
                    }
                });
                if q.is_empty() {
                    ui.add_space(theme::SPACE_3);
                    self.agent_connect_ui(ui);
                    ui.add_space(theme::SPACE_4);
                    ui.label(RichText::new(tr("Uygulama içi Asistan")).family(theme::semibold()));
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr("Asistan, kendi Anthropic API anahtarınızla Claude'a bağlanır ve açık belgelerde aynı araçları kullanır. Düzenleme ve dosya yazma her seferinde onay ister."))
                                .size(theme::SIZE_SMALL)
                                .color(theme::text_dim()),
                        )
                        .wrap(),
                    );
                    ui.add_space(theme::SPACE_2);
                    self.assistant_settings_ui(ui);
                }
            }
        }
    }

    /// Bir kategorinin ayarlarını ilk kurulum değerlerine döndürür.
    fn reset_settings(&mut self, cat: SettingsCat) {
        let d = Prefs::default();
        let p = &mut self.prefs;
        match cat {
            SettingsCat::General => {
                p.language = d.language;
                crate::i18n::set_language(d.language);
                p.autosave_secs = d.autosave_secs;
                p.show_start_screen = d.show_start_screen;
            }
            SettingsCat::Appearance => {
                p.theme = d.theme;
                p.density = d.density;
                p.panel_padding = d.panel_padding;
                p.ui_scale = d.ui_scale;
                p.reduce_motion = d.reduce_motion;
                p.high_contrast = d.high_contrast;
                theme::set_panel_padding(d.panel_padding);
                self.theme_dirty = true;
            }
            SettingsCat::Playback => {
                p.preview_quality = d.preview_quality;
                p.use_proxies = d.use_proxies;
                p.scrub_audio = d.scrub_audio;
                p.preview_motion_blur = d.preview_motion_blur;
                self.frames.clear();
            }
            SettingsCat::Timeline => {
                p.snapping = d.snapping;
                p.show_filmstrips = d.show_filmstrips;
                p.show_waveforms = d.show_waveforms;
                p.default_image_secs = d.default_image_secs;
            }
            SettingsCat::Captions => {
                p.whisper_cli = d.whisper_cli;
                p.whisper_model = d.whisper_model;
                p.caption_language = d.caption_language;
            }
            SettingsCat::Performance => {
                p.hardware_decode = d.hardware_decode;
                p.hardware_encode = d.hardware_encode;
                regina_media::video::set_hardware_decode(d.hardware_decode);
                self.frames.clear();
            }
            SettingsCat::Storage => {}
            SettingsCat::Agents => {
                p.agent_access = d.agent_access;
                self.agent.allowed.clear();
            }
        }
        self.toasts.info(tr("Ayarlar varsayılanlara döndü"));
    }
}
