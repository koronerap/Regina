//! Diyaloglar: dışa aktarma, proje ayarları, tercihler, başlangıç ekranı ve diğerleri.

use crate::app::{PendingAction, ReginaApp};
use crate::i18n::{tr, trf};
use crate::icons;
use crate::theme;
use crate::widgets::UiExt;
use crate::widgets::{color_edit, row};
use egui::RichText;
use regina_core::time::format_clock;
use regina_core::*;
use regina_media::encode::{AudioCodec, EncodeSpeed, ExportSettings, VideoCodec};
use std::path::PathBuf;

#[derive(Clone)]
pub struct ExportPreset {
    pub name: &'static str,
    pub video: Option<VideoCodec>,
    pub audio: Option<AudioCodec>,
    /// Kısa kenar (piksel); 0 = proje.
    pub short_side: u32,
    pub fps: Option<Rational>,
    pub crf: u8,
}

pub fn export_presets() -> Vec<ExportPreset> {
    vec![
        ExportPreset {
            name: "YouTube 1080p",
            video: Some(VideoCodec::H264),
            audio: Some(AudioCodec::Aac),
            short_side: 1080,
            fps: None,
            crf: 20,
        },
        ExportPreset {
            name: "YouTube 4K",
            video: Some(VideoCodec::H264),
            audio: Some(AudioCodec::Aac),
            short_side: 2160,
            fps: None,
            crf: 20,
        },
        ExportPreset {
            name: "TikTok / Reels / Shorts",
            video: Some(VideoCodec::H264),
            audio: Some(AudioCodec::Aac),
            short_side: 1080,
            fps: Some(Rational::FPS_30),
            crf: 21,
        },
        ExportPreset {
            name: "Instagram",
            video: Some(VideoCodec::H264),
            audio: Some(AudioCodec::Aac),
            short_side: 1080,
            fps: Some(Rational::FPS_30),
            crf: 21,
        },
        ExportPreset {
            name: "Küçük dosya (HEVC)",
            video: Some(VideoCodec::H265),
            audio: Some(AudioCodec::Aac),
            short_side: 1080,
            fps: None,
            crf: 24,
        },
        ExportPreset {
            name: "Kurgu kalitesi (ProRes)",
            video: Some(VideoCodec::ProRes),
            audio: Some(AudioCodec::Pcm16),
            short_side: 0,
            fps: None,
            crf: 10,
        },
        ExportPreset {
            name: "Web (VP9 / WebM)",
            video: Some(VideoCodec::Vp9),
            audio: Some(AudioCodec::Opus),
            short_side: 1080,
            fps: None,
            crf: 22,
        },
        ExportPreset {
            name: "AV1",
            video: Some(VideoCodec::Av1),
            audio: Some(AudioCodec::Opus),
            short_side: 1080,
            fps: None,
            crf: 24,
        },
        ExportPreset {
            name: "GIF animasyonu",
            video: Some(VideoCodec::Gif),
            audio: None,
            short_side: 360,
            fps: Some(Rational::new(15, 1)),
            crf: 20,
        },
        ExportPreset {
            name: "Yalnızca ses (MP3)",
            video: None,
            audio: Some(AudioCodec::Mp3),
            short_side: 0,
            fps: None,
            crf: 20,
        },
        ExportPreset {
            name: "Yalnızca ses (WAV)",
            video: None,
            audio: Some(AudioCodec::Pcm16),
            short_side: 0,
            fps: None,
            crf: 20,
        },
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportRange {
    All,
    InOut,
    /// Seçili kliplerin kapsadığı aralık.
    Selection,
    /// İşaretçiler arasındaki her bölüm ayrı dosya.
    Markers,
}

#[derive(Clone)]
pub struct ExportDialog {
    pub preset: usize,
    pub video: Option<VideoCodec>,
    pub audio: Option<AudioCodec>,
    pub short_side: u32,
    pub fps: Rational,
    pub crf: u8,
    pub speed: EncodeSpeed,
    pub hardware: bool,
    pub range: ExportRange,
    pub path: PathBuf,
    pub color: regina_media::encode::ExportColor,
    /// Ses yüksekliği hedefi (LUFS).
    pub loudness: Option<f32>,
    /// Akıllı render (yalnızca kesimler: yeniden kodlamadan kopyala).
    pub smart: bool,
    /// Altyazı track'ini görüntüye yak; kapalıysa gizlenir ve yanına .srt yazılır.
    pub burn_captions: bool,
    /// Aynı adlı dosyanın üzerine yazmak onaylandı.
    pub overwrite: bool,
}

/// Kısa kenara göre projenin en-boy oranını koruyan çift sayılı boyut.
pub fn export_size(settings: &ProjectSettings, short_side: u32) -> (u32, u32) {
    let (w, h) = (settings.width as f64, settings.height as f64);
    if short_side == 0 {
        return (settings.width & !1, settings.height & !1);
    }
    let s = short_side as f64 / w.min(h);
    let ew = ((w * s / 2.0).round() * 2.0).max(2.0) as u32;
    let eh = ((h * s / 2.0).round() * 2.0).max(2.0) as u32;
    (ew, eh)
}

impl ExportDialog {
    pub fn new(
        project: &Project,
        path: Option<&std::path::Path>,
        export_dir: Option<&std::path::Path>,
        hardware: bool,
    ) -> Self {
        let preset = 0;
        let p = &export_presets()[preset];
        let dir = export_dir
            .map(|d| d.to_path_buf())
            .or_else(|| path.and_then(|p| p.parent()).map(|p| p.to_path_buf()))
            .or_else(dirs::video_dir)
            .unwrap_or_else(std::env::temp_dir);
        let stem = path
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| project.name.clone());
        let mut d = ExportDialog {
            preset,
            video: p.video,
            audio: p.audio,
            short_side: p
                .short_side
                .min(project.settings.width.min(project.settings.height))
                .max(2),
            fps: project.settings.fps,
            crf: p.crf,
            speed: EncodeSpeed::Balanced,
            hardware,
            range: ExportRange::All,
            path: dir.join(format!("{stem}.mp4")),
            color: regina_media::encode::ExportColor::Sdr8,
            loudness: None,
            smart: false,
            burn_captions: true,
            overwrite: false,
        };
        d.fix_extension();
        d
    }

    fn apply_preset(&mut self, i: usize, project: &Project) {
        let p = &export_presets()[i];
        self.preset = i;
        self.video = p.video;
        self.audio = p.audio;
        self.short_side = if p.short_side == 0 {
            project.settings.width.min(project.settings.height)
        } else {
            p.short_side
        };
        self.fps = p.fps.unwrap_or(project.settings.fps);
        self.crf = p.crf;
        self.fix_extension();
    }

    fn fix_extension(&mut self) {
        let ext = match (self.video, self.audio) {
            (Some(v), _) => v.extension(),
            (None, Some(a)) => a.extension(),
            _ => "mp4",
        };
        self.path.set_extension(ext);
    }

    pub fn settings(&self, project: &Project) -> ExportSettings {
        let (w, h) = export_size(&project.settings, self.short_side);
        let mut s = ExportSettings::new(&self.path, w, h, self.fps);
        s.video = self.video;
        s.audio = self.audio;
        s.crf = self.crf;
        s.speed = self.speed;
        s.hardware = self.hardware;
        s.loudness_target = self.loudness;
        s.smart = self.smart;
        s.color = if self.video == Some(VideoCodec::Gif) {
            regina_media::encode::ExportColor::Sdr8
        } else {
            self.color
        };
        s.sample_rate = if self.audio == Some(AudioCodec::Opus) {
            48_000
        } else {
            project.settings.sample_rate
        };
        if self.video == Some(VideoCodec::Gif) {
            s.audio = None;
        }
        s
    }
}

pub struct ProjectSettingsDialog {
    pub name: String,
    pub settings: ProjectSettings,
    pub magnetic: bool,
}

#[derive(Default)]
pub struct Dialogs {
    pub export: Option<ExportDialog>,
    pub project_settings: Option<ProjectSettingsDialog>,
    pub preferences: bool,
    /// Ayarlar: seçili kategori ve arama.
    pub settings_cat: crate::settings_ui::SettingsCat,
    pub settings_search: String,
    pub shortcuts: bool,
    /// Kısayol düzenleyicisi tuş bekliyor.
    pub capture: Option<crate::keymap::Cmd>,
    pub shortcut_filter: String,
    /// Kısayollar: yalnız değiştirilenleri göster.
    pub shortcut_modified_only: bool,
    /// Atanmak istenen kısayol başka komutta: (komut, tuş, diğer komut).
    pub shortcut_conflict: Option<(crate::keymap::Cmd, crate::keymap::Binding, crate::keymap::Cmd)>,
    pub about: bool,
    pub start_screen: bool,
    pub missing_media: bool,
    pub confirm: Option<PendingAction>,
    pub recover: Option<PathBuf>,
    /// Özellikleri yapıştır: seçilen gruplar.
    pub paste_attrs: Option<regina_core::edit::AttrMask>,
    /// Kayıp medya penceresi açıkken listelenenler (bulunanlar da kalır).
    pub missing_seen: Vec<AssetId>,
}

impl ReginaApp {
    pub(crate) fn dialogs_ui(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.export_dialog_ui(ctx);
        self.export_progress_ui(ctx);
        self.version_history_ui(ctx);
        self.project_settings_ui(ctx);
        self.preferences_ui(ctx);
        self.shortcuts_ui(ctx);
        self.paste_attributes_ui(ctx);
        self.about_ui(ctx, frame);
        self.missing_media_ui(ctx);
        self.confirm_ui(ctx);
        self.recover_ui(ctx);
        self.prompt_ui(ctx);
        self.preset_prompt_ui(ctx);
        self.record_dialog_ui(ctx);
    }

    fn export_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.export.take() else { return };
        let mut open = true;
        let mut enqueue = false;
        let mut start = false;
        crate::widgets::dialog_window(tr("Dışa aktar"), ctx)
            .resizable(false)
            .fixed_size([720.0, 560.0])
            .open(&mut open)
            .show(ctx, |ui| {
                let project = self.ed.project.clone();
                crate::widgets::set_label_column_max(ui, 120.0);
                // Ön ayar kartları
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(theme::SPACE_2, theme::SPACE_2);
                    for (i, p) in export_presets().iter().enumerate() {
                        let icon = match (p.video, p.audio) {
                            (None, _) => icons::AUDIO,
                            (Some(VideoCodec::Gif), _) => icons::IMAGE,
                            _ => icons::VIDEO,
                        };
                        if preset_card(ui, d.preset == i, icon, tr(p.name)).clicked() {
                            d.apply_preset(i, &project);
                        }
                    }
                });
                ui.add_space(theme::SPACE_3);
                ui.separator();
                let parts = self.export_parts(d.range, &d.path);
                let total = parts.iter().fold(Time::ZERO, |acc, (a, b, _)| acc + (*b - *a));
                ui.horizontal_top(|ui| {
                    // Sol: ayarlar
                    egui::ScrollArea::vertical()
                        .id_salt("export-body")
                        .max_height(400.0)
                        .max_width(460.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(440.0);
                                self.export_settings_ui(ui, &mut d, &project);
                            });
                        });
                    ui.separator();
                    // Sağ: özet kartı
                    ui.vertical(|ui| {
                        ui.set_width(220.0);
                        export_summary(ui, &d, &project, total, parts.len());
                    });
                });
                crate::widgets::dialog_footer(ui, |ui| {
                    let empty = self.ed.duration().is_zero();
                    let blocked = empty || (d.path.exists() && !d.overwrite);
                    let r = ui.add_enabled_ui(!blocked, |ui| {
                        crate::widgets::primary_button(ui, tr("Dışa aktar"))
                    });
                    if r.inner.clicked() {
                        start = true;
                    }
                    if ui
                        .add_enabled(!blocked, egui::Button::new(tr("Kuyruğa ekle")))
                        .on_hover_text(tr(
                            "Arka planda sırayla dışa aktar; düzenlemeye devam edebilirsiniz",
                        ))
                        .clicked()
                    {
                        enqueue = true;
                    }
                    if empty {
                        ui.label(RichText::new(tr("Zaman çizelgesi boş")).color(theme::warning()));
                    }
                });
            });
        let parts = self.export_parts(d.range, &d.path);
        // Birden çok dosya (işaretçi bölümleri) her zaman kuyruğa gider
        if enqueue || (start && parts.len() > 1) {
            self.prefs.last_export_dir = d.path.parent().map(|p| p.to_path_buf());
            let n = parts.len();
            for (a, b, path) in parts {
                let mut dd = d.clone();
                dd.path = path;
                let settings = dd.settings(&self.ed.project);
                let project = self.project_for_export(d.burn_captions, &dd.path, (a, b));
                self.enqueue_export_project(project, settings, (a, b));
            }
            self.show_jobs();
            if n > 1 {
                self.toasts
                    .info(crate::i18n::trf("{} bölüm dışa aktarma kuyruğuna eklendi", &[&n]));
            }
            return;
        }
        if start {
            let Some((a, b, path)) = parts.into_iter().next() else { return };
            let mut dd = d.clone();
            dd.path = path;
            let settings = dd.settings(&self.ed.project);
            self.prefs.last_export_dir = d.path.parent().map(|p| p.to_path_buf());
            self.prefs.hardware_encode = d.hardware;
            let project = self.project_for_export(d.burn_captions, &dd.path, (a, b));
            self.start_export_project(project, settings, (a, b));
            return;
        }
        if open {
            self.dialogs.export = Some(d);
        }
    }

    fn export_progress_ui(&mut self, ctx: &egui::Context) {
        let Some(job) = self.export_job.as_mut() else { return };
        if let Some(result) = job.take_result() {
            let path = job.path.clone();
            self.export_job = None;
            match result {
                Ok(r) => {
                    let enc = [r.video_encoder.clone(), r.audio_encoder.clone()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" + ");
                    self.toasts.success(format!(
                        "{} ({:.1} sn, {})",
                        tr("Dışa aktarma tamamlandı"),
                        r.seconds,
                        enc
                    ));
                    self.last_export = Some(path);
                    self.export_background = false;
                    self.toasts.with_action(
                        crate::widgets::ToastKind::Success,
                        tr("Dosya hazır"),
                        tr("Klasörde göster"),
                        crate::widgets::ToastAction::RevealLastExport,
                    );
                    if let Some(n) = r.note {
                        self.toasts.info(n);
                    }
                }
                Err(e) => {
                    if e.contains("iptal") {
                        let _ = std::fs::remove_file(&path);
                        self.toasts.info(tr("Dışa aktarma iptal edildi"));
                    } else {
                        self.toasts.error(format!("{}: {e}", tr("Dışa aktarma başarısız")));
                    }
                }
            }
            return;
        }
        if self.export_background {
            // İş merkezinde sürüyor
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        let p = job.progress();
        let eta = job.eta_secs();
        let el = job.started.elapsed().as_secs_f64();
        let done = job.done.load(std::sync::atomic::Ordering::Relaxed);
        let fps = (el > 0.5 && done > 0).then(|| done as f64 / el);
        let mut cancel = false;
        let mut background = false;
        egui::Modal::new(egui::Id::unique("export-progress")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                RichText::new(tr("Dışa aktarılıyor…"))
                    .size(theme::SIZE_HEADING)
                    .family(theme::semibold()),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(job.path.display().to_string())
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_dim()),
                )
                .truncate(),
            );
            ui.add_space(theme::SPACE_4);
            ui.add(egui::ProgressBar::new(p).show_percentage().animate(true));
            ui.add_space(theme::SPACE_2);
            let mut parts = vec![format!("{} / {} {}", done, job.total, tr("kare"))];
            if let Some(f) = fps {
                parts.push(format!("{f:.0} fps"));
            }
            if let Some(e) = eta {
                parts.push(format!(
                    "{}: {}",
                    tr("Kalan süre"),
                    format_clock(Time::from_seconds(e))
                ));
            }
            ui.label(RichText::new(parts.join("  ·  ")).color(theme::text_dim()));
            crate::widgets::dialog_footer(ui, |ui| {
                if ui
                    .button(tr("Arka planda devam et"))
                    .on_hover_text(tr("Pencere kapanır; ilerleme İş merkezinde görünür"))
                    .clicked()
                {
                    background = true;
                }
                if ui.button(tr("İptal")).clicked() {
                    cancel = true;
                }
            });
        });
        if background {
            self.export_background = true;
            self.show_jobs();
            return;
        }
        if cancel {
            job.cancel();
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }

    fn project_settings_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialogs.project_settings.take() else { return };
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new(tr("Proje ayarları"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                row(ui, tr("Ad"), |ui| {
                    ui.text_edit_singleline(&mut d.name);
                });
                ui.label(RichText::new(tr("En-boy oranı")).color(theme::text_dim()));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(theme::SPACE_3, theme::SPACE_3);
                    for p in ASPECT_PRESETS {
                        let sel = d.settings.width == p.width && d.settings.height == p.height;
                        let label = tr(p.label);
                        // Kart adı kısa: parantezli açıklama ipucuna gider
                        let (short, tip) = match label.split_once(" (") {
                            Some((a, b)) => (a, b.trim_end_matches(')')),
                            None => (label, ""),
                        };
                        let r = crate::widgets::aspect_card(ui, sel, short, p.width, p.height);
                        let r = if tip.is_empty() { r } else { r.on_hover_text(tip) };
                        if r.clicked() {
                            d.settings.width = p.width;
                            d.settings.height = p.height;
                        }
                    }
                });
                ui.add_space(theme::SPACE_3);
                row(ui, tr("Çözünürlük"), |ui| {
                    ui.num(
                        crate::widgets::dv(&mut d.settings.width).range(16..=8192).suffix(" px"),
                    );
                    ui.label("×");
                    ui.num(
                        crate::widgets::dv(&mut d.settings.height).range(16..=8192).suffix(" px"),
                    );
                });
                row(ui, tr("Kare hızı"), |ui| {
                    egui::ComboBox::from_id_salt("proj-fps")
                        .selected_text(format!("{} fps", d.settings.fps))
                        .show_ui(ui, |ui| {
                            for f in Rational::COMMON_FPS {
                                ui.selectable_value(&mut d.settings.fps, f, format!("{f} fps"));
                            }
                        });
                });
                row(ui, tr("Arka plan"), |ui| {
                    color_edit(ui, &mut d.settings.background);
                });
                ui.checkbox(&mut d.magnetic, tr("Mıknatıslı ana track")).on_hover_text(tr(
                    "Ana track'teki klipler arada boşluk kalmadan birbirine yapışır",
                ));
                ui.checkbox(&mut d.settings.linear_light, tr("Doğrusal ışıkta kompozisyon"))
                    .on_hover_text(tr("Opaklık, karışım ve bulanıklık fiziksel olarak doğru ışık toplamıyla hesaplanır"));
                let mut mb = d.settings.motion_blur.is_some();
                if ui
                    .checkbox(&mut mb, tr("Hareket bulanıklığı"))
                    .on_hover_text(tr("Animasyonlu dönüşümlerde alt kare örnekleme; dışa aktarmada uygulanır, önizlemede Görünüm menüsünden açılır"))
                    .changed()
                {
                    d.settings.motion_blur = mb.then(MotionBlur::default);
                }
                if let Some(m) = &mut d.settings.motion_blur {
                    row(ui, tr("Deklanşör açısı"), |ui| {
                        ui.add(egui::Slider::new(&mut m.shutter, 0.0..=720.0).suffix("°"));
                    });
                    row(ui, tr("Örnek sayısı"), |ui| {
                        ui.add(egui::Slider::new(&mut m.samples, 2..=32));
                    });
                }
                let cur = &self.ed.project.settings;
                let resized = cur.width != d.settings.width || cur.height != d.settings.height;
                if resized && self.ed.project.sequence.all_clips().next().is_some() {
                    ui.add_space(theme::SPACE_3);
                    crate::widgets::banner(
                        ui,
                        crate::widgets::BannerKind::Warning,
                        tr("Tuval boyutu değişiyor: bütün sekanslara uygulanır; klip konumlarını kontrol edin."),
                        &[],
                        false,
                    );
                }
                crate::widgets::dialog_footer(ui, |ui| {
                    if crate::widgets::primary_button(ui, tr("Uygula")).clicked() {
                        apply = true;
                    }
                    if ui.button(tr("İptal")).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            return;
        }
        if apply {
            d.settings.width &= !1;
            d.settings.height &= !1;
            let (name, settings, magnetic) = (d.name.clone(), d.settings.clone(), d.magnetic);
            self.ed.apply(tr("Proje ayarları"), |p| {
                p.name = name;
                p.settings = settings;
                p.sequence.magnetic_main_track = magnetic;
                regina_core::edit::normalize(p);
                Ok(())
            });
            return;
        }
        if open {
            self.dialogs.project_settings = Some(d);
        }
    }

    fn shortcuts_ui(&mut self, ctx: &egui::Context) {
        if !self.dialogs.shortcuts {
            return;
        }
        use crate::keymap::Cmd;
        let mut open = true;
        let mut remove: Option<(Cmd, crate::keymap::Binding)> = None;
        let mut reset_one = None;
        let mut reset_all = false;
        let mut force: Option<(Cmd, crate::keymap::Binding)> = None;
        crate::widgets::dialog_window(tr("Kısayollar"), ctx)
            .default_size([760.0, 600.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.dialogs.shortcut_filter)
                            .hint_text(icons::label(icons::SEARCH, tr("Komut ya da tuş ara")))
                            .desired_width(220.0),
                    )
                    .accessible_name(tr("Kısayollarda ara"));
                    crate::widgets::toggle(
                        ui,
                        &mut self.dialogs.shortcut_modified_only,
                        tr("Yalnız değiştirilenler"),
                    );
                    ui.label(tr("Yalnız değiştirilenler"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr("Tümünü varsayılana döndür")).clicked() {
                            reset_all = true;
                        }
                        egui::ComboBox::from_id_salt("kb-preset")
                            .selected_text(tr("Hazır düzen…"))
                            .show_ui(ui, |ui| {
                                for p in crate::kb_map::Preset::ALL {
                                    if ui.selectable_label(false, tr(p.label())).clicked() {
                                        self.prefs.shortcuts = p.overrides();
                                        self.keymap =
                                            crate::keymap::Keymap::new(&self.prefs.shortcuts);
                                        self.toasts.success(format!(
                                            "{}: {}",
                                            tr("Kısayol düzeni"),
                                            tr(p.label())
                                        ));
                                    }
                                }
                            })
                            .response
                            .accessible_name(tr("Hazır kısayol düzeni"));
                    });
                });
                egui::CollapsingHeader::new(tr("Klavye haritası")).default_open(false).show(
                    ui,
                    |ui| {
                        let id = egui::Id::unique("kb-mods");
                        let mut m = ui.data(|d| d.get_temp::<[bool; 3]>(id)).unwrap_or_default();
                        ui.horizontal(|ui| {
                            ui.toggle_value(&mut m[0], "Ctrl");
                            ui.toggle_value(&mut m[1], "Shift");
                            ui.toggle_value(&mut m[2], "Alt");
                        });
                        ui.data_mut(|d| d.insert_temp(id, m));
                        crate::kb_map::keyboard_map(ui, &self.keymap, m[0], m[1], m[2]);
                    },
                );
                if let Some(cmd) = self.dialogs.capture {
                    crate::widgets::banner(
                        ui,
                        crate::widgets::BannerKind::Info,
                        &format!("{}: {}", cmd.label(), tr("bir tuşa basın (Esc: iptal)")),
                        &[],
                        false,
                    );
                }
                if let Some((cmd, b, other)) = self.dialogs.shortcut_conflict {
                    let text =
                        format!("{} {} — {}", b.display(), tr("zaten şu komutta:"), other.label());
                    match crate::widgets::banner(
                        ui,
                        crate::widgets::BannerKind::Warning,
                        &text,
                        &[tr("Yine de ata"), tr("Vazgeç")],
                        false,
                    ) {
                        Some(0) => {
                            force = Some((cmd, b));
                            self.dialogs.shortcut_conflict = None;
                        }
                        Some(_) => self.dialogs.shortcut_conflict = None,
                        None => {}
                    }
                }
                ui.add_space(theme::SPACE_2);
                let filter = self.dialogs.shortcut_filter.to_lowercase();
                let only_mod = self.dialogs.shortcut_modified_only;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for cat in Cmd::CATEGORIES {
                        let cmds: Vec<Cmd> = Cmd::all()
                            .into_iter()
                            .filter(|c| c.category() == cat)
                            .filter(|c| !only_mod || self.prefs.shortcuts.contains_key(&c.id()))
                            .filter(|c| {
                                let text: Vec<String> =
                                    self.keymap.bindings(*c).iter().map(|b| b.format()).collect();
                                filter.is_empty()
                                    || c.label().to_lowercase().contains(&filter)
                                    || text.iter().any(|t| t.to_lowercase().contains(&filter))
                            })
                            .collect();
                        if cmds.is_empty() {
                            continue;
                        }
                        ui.add_space(theme::SPACE_3);
                        ui.label(
                            RichText::new(tr(cat))
                                .size(theme::SIZE_HEADING)
                                .family(theme::semibold()),
                        );
                        egui::Grid::new(("shortcuts", cat))
                            .striped(true)
                            .num_columns(4)
                            .min_col_width(0.0)
                            .spacing([theme::SPACE_4, theme::SPACE_2])
                            .show(ui, |ui| {
                                for cmd in cmds {
                                    let modified = self.prefs.shortcuts.contains_key(&cmd.id());
                                    // Değiştirilmiş: nokta (tıklayınca varsayılana döner)
                                    if crate::widgets::modified_dot(ui, modified) {
                                        reset_one = Some(cmd);
                                    }
                                    let label = cmd.label();
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(300.0, theme::metrics().row_h),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_min_width(300.0);
                                            ui.add(egui::Label::new(&label).truncate());
                                        },
                                    );
                                    ui.horizontal(|ui| {
                                        ui.set_min_width(220.0);
                                        for b in self.keymap.bindings(cmd) {
                                            if ui
                                                .button(
                                                    RichText::new(b.display())
                                                        .monospace()
                                                        .color(theme::accent()),
                                                )
                                                .on_hover_text(tr("Kaldırmak için tıklayın"))
                                                .clicked()
                                            {
                                                remove = Some((cmd, b));
                                            }
                                        }
                                    });
                                    // Sabit sütunda: ekle ve sıfırla
                                    ui.horizontal(|ui| {
                                        if crate::widgets::icon_small(
                                            ui,
                                            icons::PLUS,
                                            tr("Kısayol ekle"),
                                        )
                                        .clicked()
                                        {
                                            self.dialogs.capture = Some(cmd);
                                            self.dialogs.shortcut_conflict = None;
                                        }
                                        ui.add_enabled_ui(modified, |ui| {
                                            if crate::widgets::icon_small(
                                                ui,
                                                icons::RESET,
                                                tr("Varsayılan"),
                                            )
                                            .clicked()
                                            {
                                                reset_one = Some(cmd);
                                            }
                                        });
                                    });
                                    ui.end_row();
                                }
                            });
                    }
                });
            });
        if let Some((cmd, b)) = force {
            self.bind_key(cmd, b);
        }
        if let Some((cmd, b)) = remove {
            let rest: Vec<_> = self.keymap.bindings(cmd).into_iter().filter(|x| *x != b).collect();
            crate::keymap::set_bindings(&mut self.prefs.shortcuts, cmd, rest);
        }
        if let Some(cmd) = reset_one {
            self.prefs.shortcuts.remove(&cmd.id());
        }
        if reset_all {
            self.prefs.shortcuts.clear();
        }
        if remove.is_some() || reset_one.is_some() || reset_all {
            self.keymap = crate::keymap::Keymap::new(&self.prefs.shortcuts);
        }
        if !open {
            self.dialogs.shortcuts = false;
            self.dialogs.capture = None;
            self.dialogs.shortcut_conflict = None;
            self.prefs.save();
        }
    }

    fn about_ui(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !self.dialogs.about {
            return;
        }
        let mut open = true;
        let gpu = frame
            .wgpu_render_state()
            .map(|rs| {
                let i = rs.adapter.get_info();
                format!("{} ({:?})", i.name, i.backend)
            })
            .unwrap_or_else(|| "—".to_string());
        crate::widgets::dialog_window(tr("Hakkında"), ctx)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| self.about_contents(ui, &gpu));
        if !open {
            self.dialogs.about = false;
        }
    }

    fn missing_media_ui(&mut self, ctx: &egui::Context) {
        if !self.dialogs.missing_media {
            return;
        }
        let missing: Vec<MediaAsset> =
            self.ed.project.media.iter().filter(|a| a.missing).cloned().collect();
        if missing.is_empty() && self.dialogs.missing_seen.is_empty() {
            self.dialogs.missing_media = false;
            return;
        }
        // Pencere açıkken bulunanlar da listede kalır (yeşil tik)
        for a in &missing {
            if !self.dialogs.missing_seen.contains(&a.id) {
                self.dialogs.missing_seen.push(a.id);
            }
        }
        let rows: Vec<MediaAsset> = self
            .dialogs
            .missing_seen
            .iter()
            .filter_map(|id| self.ed.project.asset(*id).cloned())
            .collect();
        let found = rows.iter().filter(|a| !a.missing).count();
        let mut open = true;
        crate::widgets::dialog_window(icons::label(icons::WARNING, tr("Kayıp medya")), ctx)
            .open(&mut open)
            .default_width(560.0)
            .show(ctx, |ui| {
                crate::widgets::banner(
                    ui,
                    crate::widgets::BannerKind::Info,
                    &trf(
                        "{} dosya bulunamadı. Yeniden bağlayabilir veya bir klasörde aratabilirsiniz.",
                        &[&missing.len()],
                    ),
                    &[],
                    false,
                );
                ui.add_space(theme::SPACE_3);
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    egui::Grid::new("missing-media")
                        .num_columns(4)
                        .striped(true)
                        .spacing([theme::SPACE_5, theme::SPACE_3])
                        .show(ui, |ui| {
                            for h in [tr("Ad"), tr("Son bilinen yol"), tr("Durum"), ""] {
                                ui.label(RichText::new(h).size(theme::SIZE_SMALL).color(theme::text_dim()));
                            }
                            ui.end_row();
                            for a in &rows {
                                ui.label(RichText::new(&a.name).family(theme::semibold()));
                                let path = a.path.display().to_string();
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&path).size(theme::SIZE_SMALL).color(theme::text_dim()),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&path);
                                if a.missing {
                                    ui.label(RichText::new(tr("Bulunamadı")).color(theme::warning()));
                                    if ui.button(tr("Yeniden bağla…")).clicked() {
                                        self.relink_asset(a.id);
                                    }
                                } else {
                                    ui.label(
                                        RichText::new(icons::label(icons::CHECK, tr("Bulundu")))
                                            .color(theme::success()),
                                    );
                                    ui.label("");
                                }
                                ui.end_row();
                            }
                        });
                });
                crate::widgets::dialog_footer(ui, |ui| {
                    if crate::widgets::primary_button(ui, tr("Tümünü klasörde ara…")).clicked() {
                        if let Some(dir) = crate::fsdialog::FileDialog::new().pick_folder() {
                            self.search_missing_in(&dir);
                        }
                    }
                    if found > 0 {
                        ui.label(
                            RichText::new(trf("{} / {} bulundu", &[&found, &rows.len()]))
                                .color(theme::text_dim()),
                        );
                    }
                });
            });
        if !open {
            self.dialogs.missing_media = false;
            self.dialogs.missing_seen.clear();
        }
    }

    fn confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(action) = self.dialogs.confirm.clone() else { return };
        let mut choice = None;
        egui::Modal::new(egui::Id::unique("confirm-unsaved")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(
                RichText::new(tr("Kaydedilmemiş değişiklikler var"))
                    .size(theme::SIZE_HEADING)
                    .family(theme::semibold()),
            );
            ui.label(
                RichText::new(tr("Kaydetmezseniz son kayıttan sonraki değişiklikler kaybolur."))
                    .color(theme::text_dim()),
            );
            crate::widgets::dialog_footer(ui, |ui| {
                if crate::widgets::primary_button(ui, tr("Kaydet")).clicked() {
                    choice = Some(0);
                }
                if ui
                    .button(RichText::new(tr("Değişiklikleri at")).color(theme::danger()))
                    .clicked()
                {
                    choice = Some(1);
                }
                if ui.button(tr("İptal")).clicked() {
                    choice = Some(2);
                }
            });
        });
        match choice {
            Some(0) => {
                self.dialogs.confirm = None;
                if self.save_project(false) {
                    self.run_pending(action);
                }
            }
            Some(1) => {
                self.dialogs.confirm = None;
                self.ed.mark_saved();
                self.run_pending(action);
            }
            Some(_) => self.dialogs.confirm = None,
            None => {}
        }
    }

    fn recover_ui(&mut self, ctx: &egui::Context) {
        let Some(path) = self.dialogs.recover.clone() else { return };
        let mut choice = None;
        egui::Modal::new(egui::Id::unique("recover")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(tr("Otomatik kayıt bulundu"));
            ui.label(tr("Regina beklenmedik şekilde kapanmış olabilir. Son otomatik kaydı açmak ister misiniz?"));
            ui.label(RichText::new(path.display().to_string()).small().color(theme::text_dim()));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new(tr("Kurtar")).strong()).clicked() {
                    choice = Some(true);
                }
                if ui.button(tr("Yoksay")).clicked() {
                    choice = Some(false);
                }
            });
        });
        if let Some(c) = choice {
            self.dialogs.recover = None;
            if c {
                self.recover_autosave(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    fn preset_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some((effects, mut name)) = self.preset_prompt.take() else { return };
        let mut done = false;
        let mut keep = true;
        egui::Modal::new(egui::Id::unique("effect-preset-name")).show(ctx, |ui| {
            ui.label(tr("Ön ayar adı"));
            let r = ui.text_edit_singleline(&mut name);
            r.request_focus();
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                done = true;
            }
            ui.horizontal(|ui| {
                if ui.button(tr("Kaydet")).clicked() {
                    done = true;
                }
                if ui.button(tr("İptal")).clicked() {
                    keep = false;
                }
            });
        });
        if done && !name.trim().is_empty() {
            self.prefs
                .effect_presets
                .push(crate::prefs::EffectPreset { name: name.trim().to_string(), effects });
            self.prefs.save();
            self.toasts.success(tr("Efekt ön ayarı kaydedildi"));
        } else if keep && !done {
            self.preset_prompt = Some((effects, name));
        }
    }
}

impl ReginaApp {
    /// "Özellikleri yapıştır" penceresini açar (panodaki ilk klip kaynak, seçim hedef).
    pub(crate) fn open_paste_attributes(&mut self) {
        if self.ed.clipboard.is_empty() {
            self.toasts
                .info(tr("Önce özelliklerini kopyalamak istediğiniz klibi kopyalayın (Ctrl+C)"));
            return;
        }
        if self.ed.selection.is_empty() {
            self.toasts.info(tr("Özelliklerin yapıştırılacağı klipleri seçin"));
            return;
        }
        self.dialogs.paste_attrs = Some(self.prefs.paste_attrs);
    }

    fn paste_attributes_ui(&mut self, ctx: &egui::Context) {
        let Some(mut m) = self.dialogs.paste_attrs else { return };
        let mut open = true;
        let mut apply = false;
        egui::Window::new(tr("Özellikleri yapıştır"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                if let Some(c) = self.ed.clipboard.first().map(|c| c.clip.clone()) {
                    egui::Frame::new()
                        .fill(theme::bg_2())
                        .corner_radius(theme::RADIUS_M)
                        .inner_margin(egui::Margin::same(theme::SPACE_3 as i8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let icon = if c.is_text() {
                                    icons::TEXT
                                } else if c.is_audio() {
                                    icons::AUDIO
                                } else {
                                    icons::VIDEO
                                };
                                ui.label(RichText::new(icon).size(18.0).color(theme::accent()));
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&c.name).family(theme::semibold()));
                                    ui.label(
                                        RichText::new(trf(
                                            "{} klibe uygulanacak",
                                            &[&self.ed.selection.len()],
                                        ))
                                        .size(theme::SIZE_SMALL)
                                        .color(theme::text_dim()),
                                    );
                                });
                            });
                        });
                }
                ui.add_space(theme::SPACE_3);
                ui.label(RichText::new(tr("Yapıştırılacak gruplar")).color(theme::text_dim()));
                ui.checkbox(&mut m.transform, tr("Dönüşüm (konum, ölçek, döndürme, sığdırma)"));
                ui.checkbox(&mut m.crop, tr("Kırpma"));
                ui.checkbox(&mut m.opacity, tr("Opaklık ve karışım modu"));
                ui.checkbox(&mut m.effects, tr("Efektler"));
                ui.checkbox(&mut m.masks, tr("Maskeler"));
                ui.checkbox(&mut m.style, tr("Stil (kenarlık)"));
                ui.checkbox(&mut m.speed, tr("Hız"));
                ui.checkbox(&mut m.audio, tr("Ses (seviye, normalleştirme, gürültü azaltma)"));
                let any = m.transform
                    || m.crop
                    || m.opacity
                    || m.effects
                    || m.masks
                    || m.style
                    || m.speed
                    || m.audio;
                crate::widgets::dialog_footer(ui, |ui| {
                    let r = ui.add_enabled_ui(any, |ui| {
                        crate::widgets::primary_button(ui, tr("Yapıştır"))
                    });
                    if r.inner.clicked() {
                        apply = true;
                    }
                    if ui.button(tr("İptal")).clicked() {
                        self.dialogs.paste_attrs = None;
                    }
                });
            });
        if self.dialogs.paste_attrs.is_some() {
            self.dialogs.paste_attrs = if open { Some(m) } else { None };
        }
        if apply {
            self.prefs.paste_attrs = m;
            self.dialogs.paste_attrs = None;
            if let Some(src) = self.ed.clipboard.first().map(|c| c.clip.clone()) {
                let targets = self.ed.selection.clone();
                self.ed.apply(tr("Özellikleri yapıştır"), |p| {
                    regina_core::edit::paste_attributes(p, &src, &targets, m)
                });
            }
        }
    }
}

impl ReginaApp {
    /// Dışa Aktar penceresinin sol sütunu: Video, Ses, Aralık, Çıktı, Gelişmiş.
    fn export_settings_ui(&mut self, ui: &mut egui::Ui, d: &mut ExportDialog, project: &Project) {
        let head = |ui: &mut egui::Ui, t: &str| {
            ui.add_space(theme::SPACE_3);
            ui.label(RichText::new(t).size(theme::SIZE_HEADING).family(theme::semibold()));
            ui.add_space(theme::SPACE_1);
        };
        if let Some(vc) = d.video {
            head(ui, tr("Video"));
            let mut v = vc;
            row(ui, tr("Codec"), |ui| {
                egui::ComboBox::from_id_salt("export-vcodec")
                    .width(240.0)
                    .selected_text(tr(v.label()))
                    .show_ui(ui, |ui| {
                        for c in VideoCodec::ALL {
                            ui.selectable_value(&mut v, c, tr(c.label()));
                        }
                    });
            });
            if v != vc {
                d.video = Some(v);
                if v == VideoCodec::Gif {
                    d.audio = None;
                } else if d.audio.is_none() {
                    d.audio = Some(AudioCodec::Aac);
                }
                d.fix_extension();
            }
            let (w, h) = export_size(&project.settings, d.short_side);
            row(ui, tr("Çözünürlük"), |ui| {
                egui::ComboBox::from_id_salt("export-res")
                    .selected_text(format!("{w} × {h}"))
                    .show_ui(ui, |ui| {
                        for s in [2160u32, 1440, 1080, 720, 540, 480, 360] {
                            let (ew, eh) = export_size(&project.settings, s);
                            ui.selectable_value(&mut d.short_side, s, format!("{ew} × {eh}"));
                        }
                    });
            });
            row(ui, tr("Kare hızı"), |ui| {
                egui::ComboBox::from_id_salt("export-fps")
                    .selected_text(format!("{} fps", d.fps))
                    .show_ui(ui, |ui| {
                        for f in Rational::COMMON_FPS
                            .iter()
                            .chain([Rational::new(15, 1), Rational::new(12, 1)].iter())
                        {
                            ui.selectable_value(&mut d.fps, *f, format!("{f} fps"));
                        }
                    });
            });
            if v != VideoCodec::Gif && v != VideoCodec::ProRes {
                row(ui, tr("Kalite"), |ui| {
                    let mut q = 51 - d.crf as i32;
                    ui.add(egui::Slider::new(&mut q, 18..=36).show_value(false));
                    d.crf = (51 - q) as u8;
                    let label = match d.crf {
                        0..=17 => tr("Kayıpsıza yakın"),
                        18..=21 => tr("Yüksek"),
                        22..=26 => tr("Orta"),
                        _ => tr("Düşük"),
                    };
                    ui.label(label);
                });
                row(ui, tr("Kodlama hızı"), |ui| {
                    let opts: Vec<_> =
                        [EncodeSpeed::Fast, EncodeSpeed::Balanced, EncodeSpeed::Quality]
                            .iter()
                            .map(|s| (*s, tr(s.label())))
                            .collect();
                    crate::widgets::segmented(ui, &mut d.speed, &opts);
                });
            }
        }
        if let Some(ac) = d.audio {
            head(ui, tr("Ses"));
            let mut a = ac;
            row(ui, tr("Codec"), |ui| {
                egui::ComboBox::from_id_salt("export-acodec")
                    .width(240.0)
                    .selected_text(tr(a.label()))
                    .show_ui(ui, |ui| {
                        for c in AudioCodec::ALL {
                            ui.selectable_value(&mut a, c, tr(c.label()));
                        }
                    });
            });
            if a != ac {
                d.audio = Some(a);
                if d.video.is_none() {
                    d.fix_extension();
                }
            }
            row(ui, tr("Ses yüksekliği"), |ui| {
                let label = match d.loudness {
                    None => tr("Değiştirme").to_string(),
                    Some(v) => format!("{v} LUFS"),
                };
                egui::ComboBox::from_id_salt("export-loudness").selected_text(label).show_ui(
                    ui,
                    |ui| {
                        ui.selectable_value(&mut d.loudness, None, tr("Değiştirme"));
                        for (n, v) in regina_audio::loudness::TARGETS {
                            ui.selectable_value(
                                &mut d.loudness,
                                Some(v),
                                format!("{} ({v} LUFS)", tr(n)),
                            );
                        }
                    },
                );
            });
        }
        head(ui, tr("Aralık"));
        row(ui, tr("Bölüm"), |ui| {
            let has_io = self.ed.in_point.is_some() || self.ed.out_point.is_some();
            let has_sel = !self.ed.selection.is_empty();
            let has_markers = !self.ed.project.sequence.markers.is_empty();
            let opts = [
                (ExportRange::All, tr("Tümü"), true),
                (ExportRange::InOut, tr("Giriş–çıkış arası"), has_io),
                (ExportRange::Selection, tr("Seçili klipler"), has_sel),
                (ExportRange::Markers, tr("İşaretçi bölümleri"), has_markers),
            ];
            let cur = opts.iter().find(|o| o.0 == d.range).map(|o| o.1).unwrap_or_default();
            egui::ComboBox::from_id_salt("export-range").width(240.0).selected_text(cur).show_ui(
                ui,
                |ui| {
                    for (r, label, ok) in opts {
                        ui.add_enabled_ui(ok, |ui| {
                            ui.selectable_value(&mut d.range, r, label);
                        });
                    }
                },
            );
        });
        let empty = regina_core::edit::empty_placeholders(&self.ed.project).len();
        if empty > 0 {
            crate::widgets::banner(
                ui,
                crate::widgets::BannerKind::Warning,
                &trf("{} yer tutucu boş; dışa aktarmada saydam çizilir", &[&empty]),
                &[],
                false,
            );
        }
        head(ui, tr("Çıktı"));
        let folder = d.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        row(ui, tr("Klasör"), |ui| {
            let f = folder.display().to_string();
            ui.add_sized(
                [250.0, theme::metrics().control_h],
                egui::Label::new(RichText::new(&f).color(theme::text_dim())).truncate(),
            )
            .on_hover_text(&f);
            if ui.button(tr("Seç…")).clicked() {
                if let Some(dir) =
                    crate::fsdialog::FileDialog::new().set_directory(&folder).pick_folder()
                {
                    let name = d.path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
                    d.path = dir.join(name);
                    d.overwrite = false;
                }
            }
        });
        row(ui, tr("Dosya adı"), |ui| {
            let mut name =
                d.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if ui
                .add(egui::TextEdit::singleline(&mut name).desired_width(250.0))
                .accessible_name(tr("Dosya adı"))
                .changed()
            {
                d.path = folder.join(name);
                d.overwrite = false;
            }
        });
        if d.path.exists() && !d.overwrite {
            match crate::widgets::banner(
                ui,
                crate::widgets::BannerKind::Warning,
                tr("Bu adla bir dosya var."),
                &[tr("Üzerine yaz"), tr("Yeni ad")],
                false,
            ) {
                Some(0) => d.overwrite = true,
                Some(_) => {
                    d.path = unique_path(&d.path);
                }
                None => {}
            }
        }
        let has_captions = self
            .ed
            .project
            .sequence
            .video_tracks
            .iter()
            .any(|t| t.name == crate::subtitles::SUBTITLE_TRACK && !t.clips.is_empty());
        if d.video.is_some() || has_captions {
            ui.add_space(theme::SPACE_3);
            egui::CollapsingHeader::new(RichText::new(tr("Gelişmiş")).family(theme::semibold()))
                .id_salt("export-advanced")
                .default_open(false)
                .show(ui, |ui| {
                    if let Some(v) = d.video {
                        if v != VideoCodec::Gif && v != VideoCodec::ProRes {
                            ui.checkbox(&mut d.hardware, tr("Donanım hızlandırma (NVENC / QSV / AMF)"));
                            ui.checkbox(&mut d.smart, tr("Akıllı render (uygunsa yeniden kodlamadan kopyala)"))
                                .on_hover_text(tr("Yalnızca anahtar karelere hizalı kesimler ve değiştirilmemiş klipler için; aksi halde normal dışa aktarılır"));
                            row(ui, tr("Renk"), |ui| {
                                egui::ComboBox::from_id_salt("export-color")
                                    .selected_text(tr(d.color.label()))
                                    .show_ui(ui, |ui| {
                                        for c in regina_media::encode::ExportColor::ALL {
                                            ui.selectable_value(&mut d.color, c, tr(c.label()));
                                        }
                                    });
                            });
                            if d.color.hdr() && d.video == Some(VideoCodec::H264) {
                                crate::widgets::banner(
                                    ui,
                                    crate::widgets::BannerKind::Warning,
                                    tr("HDR için H.265 / AV1 önerilir"),
                                    &[],
                                    false,
                                );
                            }
                        }
                    }
                    if has_captions {
                        ui.checkbox(&mut d.burn_captions, tr("Altyazıyı görüntüye yak"))
                            .on_hover_text(tr(
                                "Kapalıysa altyazı track'i gizlenir ve çıktının yanına aynı adla .srt yazılır",
                            ));
                    }
                });
        }
    }
}

/// Dışa aktarma ön ayar kartı: simge + ad (sığmazsa kısaltılır, tam adı ipucunda).
fn preset_card(ui: &mut egui::Ui, selected: bool, icon: &str, name: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(132.0, 40.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
    let p = ui.painter();
    let (fill, stroke) = if selected {
        (theme::accent_bg(), egui::Stroke::new(1.5, theme::accent()))
    } else if resp.hovered() {
        (theme::bg_3(), egui::Stroke::new(1.0, theme::border_strong()))
    } else {
        (theme::bg_2(), egui::Stroke::new(1.0, theme::border()))
    };
    p.rect(rect, theme::RADIUS_M, fill, stroke, egui::StrokeKind::Inside);
    p.text(
        egui::pos2(rect.left() + 16.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(15.0),
        if selected { theme::accent() } else { theme::text_dim() },
    );
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_string(),
        egui::FontId::proportional(theme::SIZE_SMALL),
        theme::text(),
    );
    job.wrap.max_width = rect.width() - 36.0;
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = false;
    job.wrap.overflow_character = Some('…');
    let g = p.layout_job(job);
    let clipped = g.rows.len() > 1 && g.size().x > rect.width() - 36.0;
    p.galley(egui::pos2(rect.left() + 30.0, rect.center().y - g.size().y / 2.0), g, theme::text());
    if resp.has_focus() {
        crate::widgets::focus_ring(ui, rect, theme::RADIUS_M);
    }
    if clipped { resp.on_hover_text(name) } else { resp }
}

/// Sağdaki özet kartı: tahmini boyut, süre, codec, çözünürlük, bit hızı, çıktı yolu.
fn export_summary(
    ui: &mut egui::Ui,
    d: &ExportDialog,
    project: &Project,
    total: Time,
    files: usize,
) {
    egui::Frame::new()
        .fill(theme::bg_2())
        .corner_radius(theme::RADIUS_M)
        .inner_margin(egui::Margin::same(theme::SPACE_4 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tr("Özet")).family(theme::semibold()));
            ui.add_space(theme::SPACE_2);
            let secs = total.as_seconds().max(0.0);
            let kbps = estimate_kbps(d, project);
            let mb = kbps * secs / 8.0 / 1024.0;
            let line = |ui: &mut egui::Ui, k: &str, v: String| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(k).size(theme::SIZE_SMALL).color(theme::text_dim()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(v).size(theme::SIZE_SMALL));
                    });
                });
            };
            ui.label(
                RichText::new(format!(
                    "≈ {}",
                    crate::widgets::human_bytes((mb * 1024.0 * 1024.0) as u64)
                ))
                .size(theme::SIZE_TITLE)
                .family(theme::semibold()),
            );
            ui.label(
                RichText::new(tr("tahmini dosya boyutu"))
                    .size(theme::SIZE_SMALL)
                    .color(theme::text_dim()),
            );
            ui.add_space(theme::SPACE_3);
            line(ui, tr("Süre"), format_clock(total));
            if files > 1 {
                line(ui, tr("Dosya"), files.to_string());
            }
            if let Some(v) = d.video {
                let (w, h) = export_size(&project.settings, d.short_side);
                line(ui, tr("Video"), tr(v.label()).to_string());
                line(ui, tr("Boyut"), format!("{w} × {h} · {} fps", d.fps));
            }
            if let Some(a) = d.audio {
                line(ui, tr("Ses"), tr(a.label()).to_string());
            }
            line(ui, tr("Bit hızı"), format!("≈ {:.1} Mbit/sn", kbps / 1000.0));
            ui.add_space(theme::SPACE_3);
            let path = d.path.display().to_string();
            ui.add(
                egui::Label::new(
                    RichText::new(&path).size(theme::SIZE_SMALL).color(theme::text_dim()),
                )
                .wrap(),
            );
        });
}

/// Kaba bit hızı tahmini (kbit/sn): piksel başına bit, CRF ile üstel ölçeklenir.
fn estimate_kbps(d: &ExportDialog, project: &Project) -> f64 {
    let audio = match d.audio {
        None => 0.0,
        Some(AudioCodec::Pcm16) => 1536.0,
        Some(AudioCodec::Flac) => 900.0,
        Some(AudioCodec::Opus) => 128.0,
        Some(_) => 192.0,
    };
    let Some(v) = d.video else { return audio };
    let (w, h) = export_size(&project.settings, d.short_side);
    let pps = w as f64 * h as f64 * d.fps.as_f64();
    let bpp = match v {
        VideoCodec::ProRes => 2.4,
        VideoCodec::Gif => 0.6,
        _ => {
            let base = 0.1 * 2f64.powf((20.0 - d.crf as f64) / 6.0);
            if matches!(v, VideoCodec::H264) { base } else { base * 0.6 }
        }
    };
    pps * bpp / 1000.0 + audio
}

/// "ad.mp4" varsa "ad (2).mp4", "ad (3).mp4"…
fn unique_path(p: &std::path::Path) -> PathBuf {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    (2..1000)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|c| !c.exists())
        .unwrap_or_else(|| p.to_path_buf())
}
