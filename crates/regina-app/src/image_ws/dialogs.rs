//! Görsel düzenleyici pencereleri: yeni görsel, görsel / tuval boyutu, ayarlar ve filtreler
//! (canlı önizlemeli), seçim yumuşatma / büyütme, kapatma onayı.

use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::prefs::Prefs;
use crate::widgets::{self, UiExt};
use crate::{icons, theme};
use egui::{RichText, Ui};
use regina_image::command::{Anchor, ImageCommand};
use regina_image::{LayerId, LayerStyle, MAX_SIDE, Rgba};
use regina_raster::adjust::Adjustment;
use regina_raster::filter::Filter;

#[derive(Clone, Debug, PartialEq)]
pub enum NumberKind {
    Feather,
    Grow,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ImageDialog {
    New {
        name: String,
        w: u32,
        h: u32,
        bg: usize,
    },
    ImageSize {
        w: u32,
        h: u32,
        keep: bool,
        orig: (u32, u32),
    },
    CanvasSize {
        w: u32,
        h: u32,
        anchor: Anchor,
    },
    Adjust {
        adj: Adjustment,
        error: Option<String>,
    },
    Filter {
        filter: Filter,
        error: Option<String>,
    },
    Number {
        kind: NumberKind,
        value: f32,
    },
    ConfirmClose {
        index: usize,
        quit: bool,
    },
    /// Kenarı iyileştir (canlı önizleme: seçim kırmızı örtüyle).
    Refine {
        radius: f32,
        smooth: f32,
        feather: f32,
        contrast: f32,
        shift: f32,
        error: Option<String>,
    },
    /// Katman stili (canlı önizlemeli). `sel`: seçili efekt.
    Style {
        layer: LayerId,
        style: LayerStyle,
        sel: usize,
        error: Option<String>,
    },
}

impl ImageDialog {
    pub fn new_image(prefs: &Prefs) -> Self {
        let (w, h) = prefs.last_image_size;
        ImageDialog::New { name: tr("Adsız").to_string(), w, h, bg: 0 }
    }
}

/// Ayar menüsündeki öğeler (varsayılan parametrelerle).
pub fn adjustments() -> Vec<Adjustment> {
    vec![
        Adjustment::BrightnessContrast { brightness: 0.0, contrast: 0.0 },
        Adjustment::Levels { in_black: 0, in_white: 255, gamma: 1.0, out_black: 0, out_white: 255 },
        Adjustment::Curves { points: vec![(0, 0), (64, 64), (192, 192), (255, 255)] },
        Adjustment::HueSaturation { hue: 0.0, saturation: 0.0, lightness: 0.0 },
        Adjustment::ColorBalance { shadows: [0.0; 3], midtones: [0.0; 3], highlights: [0.0; 3] },
        Adjustment::Exposure { exposure: 0.0, offset: 0.0, gamma: 1.0 },
        Adjustment::Vibrance { vibrance: 0.0, saturation: 0.0 },
        Adjustment::BlackWhite,
        Adjustment::Invert,
        Adjustment::Posterize { levels: 6 },
        Adjustment::Threshold { level: 128 },
    ]
}

/// Parametresiz ayarlar pencere açmadan uygulanır.
pub fn is_instant(a: &Adjustment) -> bool {
    matches!(a, Adjustment::BlackWhite | Adjustment::Invert)
}

pub fn filters() -> Vec<Filter> {
    vec![
        Filter::GaussianBlur { radius: 4.0 },
        Filter::UnsharpMask { amount: 1.0, radius: 2.0, threshold: 0 },
        Filter::AddNoise { amount: 0.1, monochrome: false, seed: 1 },
        Filter::Pixelate { cell: 8 },
    ]
}

fn slider(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    let mut changed = false;
    widgets::row(ui, label, |ui| {
        changed = ui.add(egui::Slider::new(v, range)).changed();
    });
    changed
}

fn slider_u8(ui: &mut Ui, label: &str, v: &mut u8, range: std::ops::RangeInclusive<u8>) -> bool {
    let mut changed = false;
    widgets::row(ui, label, |ui| {
        changed = ui.add(egui::Slider::new(v, range)).changed();
    });
    changed
}

/// Ayar parametreleri; değiştiyse `true`.
pub(super) fn adjustment_ui(ui: &mut Ui, adj: &mut Adjustment) -> bool {
    let mut c = false;
    match adj {
        Adjustment::BrightnessContrast { brightness, contrast } => {
            c |= slider(ui, tr("Parlaklık"), brightness, -1.0..=1.0);
            c |= slider(ui, tr("Kontrast"), contrast, -1.0..=1.0);
        }
        Adjustment::Levels { in_black, in_white, gamma, out_black, out_white } => {
            c |= slider_u8(ui, tr("Giriş siyahı"), in_black, 0..=254);
            c |= slider(ui, tr("Gama"), gamma, 0.1..=5.0);
            c |= slider_u8(ui, tr("Giriş beyazı"), in_white, 1..=255);
            c |= slider_u8(ui, tr("Çıkış siyahı"), out_black, 0..=255);
            c |= slider_u8(ui, tr("Çıkış beyazı"), out_white, 0..=255);
            if *in_white <= *in_black {
                *in_white = in_black.saturating_add(1);
            }
        }
        Adjustment::Curves { points } => {
            ui.label(
                RichText::new(tr("Noktaları sürükleyin (giriş → çıkış)")).color(theme::text_dim()),
            );
            c |= curve_editor(ui, points);
        }
        Adjustment::HueSaturation { hue, saturation, lightness } => {
            c |= slider(ui, tr("Ton"), hue, -180.0..=180.0);
            c |= slider(ui, tr("Doygunluk"), saturation, -1.0..=1.0);
            c |= slider(ui, tr("Açıklık"), lightness, -1.0..=1.0);
        }
        Adjustment::ColorBalance { shadows, midtones, highlights } => {
            for (title, arr) in [
                (tr("Gölgeler"), shadows),
                (tr("Orta tonlar"), midtones),
                (tr("Vurgular"), highlights),
            ] {
                ui.label(RichText::new(title).family(theme::semibold()));
                c |= slider(ui, tr("Camgöbeği / kırmızı"), &mut arr[0], -1.0..=1.0);
                c |= slider(ui, tr("Macenta / yeşil"), &mut arr[1], -1.0..=1.0);
                c |= slider(ui, tr("Sarı / mavi"), &mut arr[2], -1.0..=1.0);
            }
        }
        Adjustment::Exposure { exposure, offset, gamma } => {
            c |= slider(ui, tr("Pozlama"), exposure, -5.0..=5.0);
            c |= slider(ui, tr("Kaydırma"), offset, -0.5..=0.5);
            c |= slider(ui, tr("Gama"), gamma, 0.1..=5.0);
        }
        Adjustment::Vibrance { vibrance, saturation } => {
            c |= slider(ui, tr("Canlılık"), vibrance, -1.0..=1.0);
            c |= slider(ui, tr("Doygunluk"), saturation, -1.0..=1.0);
        }
        Adjustment::Posterize { levels } => {
            c |= slider_u8(ui, tr("Seviye"), levels, 2..=64);
        }
        Adjustment::Threshold { level } => {
            c |= slider_u8(ui, tr("Eşik"), level, 0..=255);
        }
        Adjustment::BlackWhite | Adjustment::Invert => {}
    }
    c
}

fn filter_ui(ui: &mut Ui, f: &mut Filter) -> bool {
    let mut c = false;
    match f {
        Filter::GaussianBlur { radius } => c |= slider(ui, tr("Yarıçap"), radius, 0.0..=250.0),
        Filter::UnsharpMask { amount, radius, threshold } => {
            c |= slider(ui, tr("Miktar"), amount, 0.0..=5.0);
            c |= slider(ui, tr("Yarıçap"), radius, 0.1..=100.0);
            c |= slider_u8(ui, tr("Eşik"), threshold, 0..=255);
        }
        Filter::AddNoise { amount, monochrome, seed } => {
            c |= slider(ui, tr("Miktar"), amount, 0.0..=1.0);
            widgets::row(ui, tr("Tek renkli"), |ui| {
                c |= widgets::toggle(ui, monochrome, tr("Tek renkli")).changed();
            });
            widgets::row(ui, tr("Tohum"), |ui| {
                c |= ui.num(widgets::dv(seed)).changed();
            });
        }
        Filter::Pixelate { cell } => {
            widgets::row(ui, tr("Hücre boyutu"), |ui| {
                c |= ui.add(egui::Slider::new(cell, 2..=200).suffix(" px")).changed();
            });
        }
    }
    c
}

/// Basit eğri düzenleyici: 256×256 alan, sürüklenebilir noktalar.
fn curve_editor(ui: &mut Ui, points: &mut Vec<(u8, u8)>) -> bool {
    let size = egui::vec2(256.0, 256.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr("Eğri")));
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, theme::bg_0());
    for k in 1..4 {
        let f = k as f32 / 4.0;
        let s = egui::Stroke::new(1.0, theme::border_subtle());
        p.line_segment(
            [rect.lerp_inside(egui::vec2(f, 0.0)), rect.lerp_inside(egui::vec2(f, 1.0))],
            s,
        );
        p.line_segment(
            [rect.lerp_inside(egui::vec2(0.0, f)), rect.lerp_inside(egui::vec2(1.0, f))],
            s,
        );
    }
    let to_screen =
        |(x, y): (u8, u8)| rect.lerp_inside(egui::vec2(x as f32 / 255.0, 1.0 - y as f32 / 255.0));
    let lut = regina_raster::adjust::curve_lut(points);
    let line: Vec<egui::Pos2> =
        (0..=255u8).step_by(3).map(|x| to_screen((x, lut[x as usize]))).collect();
    p.add(egui::Shape::line(line, egui::Stroke::new(1.5, theme::accent())));
    let mut changed = false;
    let drag_id = resp.id.with("pt");
    let mut dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id));
    if resp.drag_started() {
        if let Some(pos) = resp.interact_pointer_pos() {
            dragging = points
                .iter()
                .enumerate()
                .map(|(i, pt)| (i, to_screen(*pt).distance(pos)))
                .filter(|(_, d)| *d < 10.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i);
        }
    }
    if resp.dragged() {
        if let (Some(i), Some(pos)) = (dragging, resp.interact_pointer_pos()) {
            let v = (pos - rect.min) / rect.size();
            let x = (v.x.clamp(0.0, 1.0) * 255.0).round() as u8;
            let y = ((1.0 - v.y).clamp(0.0, 1.0) * 255.0).round() as u8;
            // Uç noktalar x'te sabit
            let n = points.len();
            let x = if i == 0 {
                0
            } else if i + 1 == n {
                255
            } else {
                x.clamp(points[i - 1].0.saturating_add(1), points[i + 1].0.saturating_sub(1))
            };
            points[i] = (x, y);
            changed = true;
        }
    }
    if resp.drag_stopped() {
        dragging = None;
    }
    if resp.double_clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let v = (pos - rect.min) / rect.size();
            let x = (v.x.clamp(0.0, 1.0) * 255.0).round() as u8;
            let y = ((1.0 - v.y).clamp(0.0, 1.0) * 255.0).round() as u8;
            if !points.iter().any(|p| p.0 == x) {
                points.push((x, y));
                points.sort_by_key(|p| p.0);
                changed = true;
            }
        }
    }
    ui.data_mut(|d| match dragging {
        Some(i) => {
            d.insert_temp(drag_id, i);
        }
        None => {
            d.remove::<usize>(drag_id);
        }
    });
    for pt in points.iter() {
        p.circle_filled(to_screen(*pt), 4.0, theme::text());
    }
    changed
}

impl ReginaApp {
    /// Etkin katmana ayar / filtre önizlemesi uygular.
    fn image_preview(&mut self, cmd: ImageCommand) -> Option<String> {
        let tab = self.img.tab_mut()?;
        let mut p = tab.doc.clone();
        let res = regina_image::command::apply(&mut p, &cmd);
        match res {
            Ok(_) => {
                tab.preview = Some(p);
                tab.touch();
                None
            }
            Err(e) => {
                tab.preview = None;
                tab.touch();
                Some(tr_str(&e))
            }
        }
    }

    pub(crate) fn open_adjustment(&mut self, adj: Adjustment) {
        if is_instant(&adj) {
            self.image_run1(ImageCommand::Adjust { adjustment: adj, layer: None });
            return;
        }
        let error =
            self.image_preview(ImageCommand::Adjust { adjustment: adj.clone(), layer: None });
        self.img.dialog = Some(ImageDialog::Adjust { adj, error });
    }

    /// Etkin katmanın stilini düzenleyen pencere.
    pub(crate) fn open_layer_style(&mut self) {
        let Some(l) = self.img.tab().and_then(|t| t.doc.active_layer()) else { return };
        if matches!(
            l.kind,
            regina_image::LayerKind::Group(_) | regina_image::LayerKind::Adjustment(_)
        ) {
            self.toasts.warn(tr("Grup ve ayar katmanlarına stil uygulanamaz"));
            return;
        }
        let (layer, style) = (l.id, l.style.clone());
        let sel = (0..super::style_ui::EFFECTS.len())
            .find(|i| match i {
                0 => style.drop_shadow.is_some(),
                1 => style.inner_shadow.is_some(),
                2 => style.outer_glow.is_some(),
                3 => style.inner_glow.is_some(),
                4 => style.bevel.is_some(),
                5 => style.color_overlay.is_some(),
                6 => style.gradient_overlay.is_some(),
                _ => style.stroke.is_some(),
            })
            .unwrap_or(0);
        self.img.dialog = Some(ImageDialog::Style { layer, style, sel, error: None });
    }

    /// Kenarı iyileştir penceresi (seçim gerekir).
    pub(crate) fn open_refine_edge(&mut self) {
        if !self.img.tab().is_some_and(|t| t.doc.selection.is_some()) {
            self.toasts.warn(tr("Önce iyileştirilecek bir seçim yapın"));
            return;
        }
        let (radius, smooth, feather, contrast, shift) = (6.0, 0.0, 0.0, 0.0, 0.0);
        let error = self.image_preview(ImageCommand::RefineSelection {
            radius,
            smooth,
            feather,
            contrast,
            shift,
        });
        self.img.dialog =
            Some(ImageDialog::Refine { radius, smooth, feather, contrast, shift, error });
    }

    pub(crate) fn open_filter(&mut self, filter: Filter) {
        let error =
            self.image_preview(ImageCommand::Filter { filter: filter.clone(), layer: None });
        self.img.dialog = Some(ImageDialog::Filter { filter, error });
    }

    fn cancel_preview(&mut self) {
        if let Some(t) = self.img.tab_mut() {
            if t.preview.take().is_some() {
                t.touch();
            }
        }
    }

    pub(crate) fn image_dialogs_ui(&mut self, ctx: &egui::Context) {
        let Some(mut dlg) = self.img.dialog.take() else { return };
        // `None`: açık kalır; `Some(true)`: Tamam; `Some(false)`: İptal
        let mut result: Option<bool> = None;
        let mut preview_cmd: Option<ImageCommand> = None;
        let title = match &dlg {
            ImageDialog::New { .. } => tr("Yeni görsel").to_string(),
            ImageDialog::ImageSize { .. } => tr("Görsel boyutu").to_string(),
            ImageDialog::CanvasSize { .. } => tr("Tuval boyutu").to_string(),
            ImageDialog::Adjust { adj, .. } => tr(adj.label()).to_string(),
            ImageDialog::Filter { filter, .. } => tr(filter.label()).to_string(),
            ImageDialog::Number { kind: NumberKind::Feather, .. } => {
                tr("Seçimi yumuşat").to_string()
            }
            ImageDialog::Number { kind: NumberKind::Grow, .. } => {
                tr("Seçimi büyüt / daralt").to_string()
            }
            ImageDialog::ConfirmClose { .. } => tr("Kaydedilmemiş değişiklikler var").to_string(),
            ImageDialog::Style { .. } => tr("Katman stili").to_string(),
            ImageDialog::Refine { .. } => tr("Kenarı iyileştir").to_string(),
        };
        let close_name = match &dlg {
            ImageDialog::ConfirmClose { index, .. } => {
                self.img.tabs.get(*index).map(|t| t.title()).unwrap_or_default()
            }
            _ => String::new(),
        };
        let mut confirm_choice: Option<u8> = None;
        let modal = egui::Modal::new(egui::Id::unique("image-dialog")).show(ctx, |ui| {
            ui.set_width(if matches!(dlg, ImageDialog::Style { .. }) { 520.0 } else { 380.0 });
            ui.label(RichText::new(&title).size(theme::SIZE_HEADING).family(theme::semibold()));
            ui.add_space(theme::SPACE_4);
            match &mut dlg {
                ImageDialog::New { name, w, h, bg } => {
                    widgets::row(ui, tr("Ad"), |ui| {
                        ui.add(egui::TextEdit::singleline(name).desired_width(200.0));
                    });
                    widgets::row(ui, tr("Genişlik"), |ui| {
                        ui.num(widgets::dv(w).range(1..=MAX_SIDE).suffix(" px"));
                    });
                    widgets::row(ui, tr("Yükseklik"), |ui| {
                        ui.num(widgets::dv(h).range(1..=MAX_SIDE).suffix(" px"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (label, pw, ph) in [
                            ("1920×1080", 1920, 1080),
                            ("1080×1080", 1080, 1080),
                            ("1080×1920", 1080, 1920),
                            ("A4 300 dpi", 2480, 3508),
                            ("800×600", 800, 600),
                        ] {
                            if ui.small_button(label).clicked() {
                                *w = pw;
                                *h = ph;
                            }
                        }
                    });
                    widgets::row(ui, tr("Arka plan"), |ui| {
                        egui::ComboBox::from_id_salt("img-new-bg")
                            .selected_text(match bg {
                                1 => tr("Saydam"),
                                2 => tr("Ön plan rengi"),
                                3 => tr("Arka plan rengi"),
                                _ => tr("Beyaz"),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(bg, 0, tr("Beyaz"));
                                ui.selectable_value(bg, 1, tr("Saydam"));
                                ui.selectable_value(bg, 2, tr("Ön plan rengi"));
                                ui.selectable_value(bg, 3, tr("Arka plan rengi"));
                            });
                    });
                    let mb = (*w as u64) * (*h as u64) * 4;
                    ui.label(RichText::new(widgets::human_bytes(mb)).color(theme::text_dim()));
                }
                ImageDialog::ImageSize { w, h, keep, orig } => {
                    let (ow, oh) = (*orig).max((1, 1));
                    let (pw, ph) = (*w, *h);
                    widgets::row(ui, tr("Genişlik"), |ui| {
                        ui.num(widgets::dv(w).range(1..=MAX_SIDE).suffix(" px"));
                    });
                    widgets::row(ui, tr("Yükseklik"), |ui| {
                        ui.num(widgets::dv(h).range(1..=MAX_SIDE).suffix(" px"));
                    });
                    widgets::row(ui, tr("Oranı koru"), |ui| {
                        widgets::toggle(ui, keep, tr("Oranı koru"));
                    });
                    if *keep {
                        if *w != pw {
                            *h = ((*w as f32) * oh as f32 / ow as f32).round().max(1.0) as u32;
                        } else if *h != ph {
                            *w = ((*h as f32) * ow as f32 / oh as f32).round().max(1.0) as u32;
                        }
                    }
                    ui.horizontal(|ui| {
                        for pct in [25u32, 50, 200] {
                            if ui.small_button(format!("{pct}%")).clicked() {
                                *w = (ow * pct / 100).max(1);
                                *h = (oh * pct / 100).max(1);
                            }
                        }
                    });
                    ui.label(
                        RichText::new(format!("{} {ow}×{oh}", tr("Şimdiki:")))
                            .color(theme::text_dim()),
                    );
                }
                ImageDialog::CanvasSize { w, h, anchor } => {
                    widgets::row(ui, tr("Genişlik"), |ui| {
                        ui.num(widgets::dv(w).range(1..=MAX_SIDE).suffix(" px"));
                    });
                    widgets::row(ui, tr("Yükseklik"), |ui| {
                        ui.num(widgets::dv(h).range(1..=MAX_SIDE).suffix(" px"));
                    });
                    widgets::row(ui, tr("Bağlantı"), |ui| {
                        egui::Grid::new("img-anchor").spacing([2.0, 2.0]).show(ui, |ui| {
                            use Anchor::*;
                            for row in [
                                [TopLeft, Top, TopRight],
                                [Left, Center, Right],
                                [BottomLeft, Bottom, BottomRight],
                            ] {
                                for a in row {
                                    let on = *anchor == a;
                                    let name = anchor_name(a);
                                    let resp =
                                        ui.add(
                                            egui::Button::selectable(
                                                on,
                                                if on {
                                                    icons::ANCHOR_ON
                                                } else {
                                                    icons::ANCHOR_OFF
                                                },
                                            )
                                            .min_size(egui::vec2(22.0, 22.0)),
                                        )
                                        .on_hover_text(
                                            format!("{}: {name}", tr("Eski içeriğin yeri")),
                                        );
                                    resp.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::Role::Button,
                                            true,
                                            on,
                                            name,
                                        )
                                    });
                                    if resp.clicked() {
                                        *anchor = a;
                                    }
                                }
                                ui.end_row();
                            }
                        });
                    });
                }
                ImageDialog::Adjust { adj, error } => {
                    if adjustment_ui(ui, adj) {
                        preview_cmd =
                            Some(ImageCommand::Adjust { adjustment: adj.clone(), layer: None });
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::warning()));
                    }
                }
                ImageDialog::Filter { filter, error } => {
                    if filter_ui(ui, filter) {
                        preview_cmd =
                            Some(ImageCommand::Filter { filter: filter.clone(), layer: None });
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::warning()));
                    }
                }
                ImageDialog::Style { layer, style, sel, error } => {
                    if super::style_ui::style_ui(ui, style, sel) {
                        preview_cmd = Some(ImageCommand::SetLayerStyle {
                            layer: Some(layer.to_string()),
                            style: style.clone(),
                        });
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::warning()));
                    }
                }
                ImageDialog::Refine { radius, smooth, feather, contrast, shift, error } => {
                    let mut ch = false;
                    let mut slider = |ui: &mut Ui,
                                      label: &str,
                                      v: &mut f32,
                                      r: std::ops::RangeInclusive<f32>,
                                      suffix: &str| {
                        widgets::row(ui, label, |ui| {
                            ch |= ui.add(egui::Slider::new(v, r).suffix(suffix)).changed();
                        });
                    };
                    slider(ui, tr("Yarıçap"), radius, 0.0..=100.0, " px");
                    slider(ui, tr("Pürüzsüzlük"), smooth, 0.0..=1.0, "");
                    slider(ui, tr("Yumuşatma"), feather, 0.0..=50.0, " px");
                    slider(ui, tr("Kontrast"), contrast, 0.0..=1.0, "");
                    slider(ui, tr("Kenarı kaydır"), shift, -1.0..=1.0, "");
                    ui.label(
                        RichText::new(tr(
                            "Kırmızı: seçilmeyen alan. Yarıçap saç gibi ince kenarları yakalar",
                        ))
                        .color(theme::text_dim()),
                    );
                    if ch {
                        preview_cmd = Some(ImageCommand::RefineSelection {
                            radius: *radius,
                            smooth: *smooth,
                            feather: *feather,
                            contrast: *contrast,
                            shift: *shift,
                        });
                    }
                    if let Some(e) = error {
                        ui.label(RichText::new(e.as_str()).color(theme::warning()));
                    }
                }
                ImageDialog::Number { kind, value } => {
                    let (label, range) = match kind {
                        NumberKind::Feather => (tr("Yarıçap"), 0.0..=250.0),
                        NumberKind::Grow => (tr("Piksel (eksi: daralt)"), -250.0..=250.0),
                    };
                    widgets::row(ui, label, |ui| {
                        ui.num(widgets::dv(value).range(range).suffix(" px"));
                    });
                }
                ImageDialog::ConfirmClose { .. } => {
                    ui.label(
                        RichText::new(format!(
                            "{} \"{}\"",
                            tr("Kaydetmezseniz son kayıttan sonraki değişiklikler kaybolur:"),
                            close_name
                        ))
                        .color(theme::text_dim()),
                    );
                    widgets::dialog_footer(ui, |ui| {
                        if widgets::primary_button(ui, tr("Kaydet")).clicked() {
                            confirm_choice = Some(0);
                        }
                        if ui
                            .button(RichText::new(tr("Değişiklikleri at")).color(theme::danger()))
                            .clicked()
                        {
                            confirm_choice = Some(1);
                        }
                        if ui.button(tr("İptal")).clicked() {
                            confirm_choice = Some(2);
                        }
                    });
                    return;
                }
            }
            let ok_enabled = !matches!(
                &dlg,
                ImageDialog::Adjust { error: Some(_), .. }
                    | ImageDialog::Filter { error: Some(_), .. }
                    | ImageDialog::Style { error: Some(_), .. }
                    | ImageDialog::Refine { error: Some(_), .. }
            );
            widgets::dialog_footer(ui, |ui| {
                if ui.add_enabled(ok_enabled, egui::Button::new(tr("Tamam"))).clicked() {
                    result = Some(true);
                }
                if ui.button(tr("İptal")).clicked() {
                    result = Some(false);
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) && ok_enabled {
                result = Some(true);
            }
        });
        if modal.should_close() && result.is_none() && confirm_choice.is_none() {
            result = Some(false);
            confirm_choice = Some(2);
        }

        if let ImageDialog::ConfirmClose { index, quit } = dlg {
            match confirm_choice {
                Some(0) => {
                    self.img.active = Some(index);
                    if self.save_image(false) {
                        self.img.close(index);
                        if quit {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
                Some(1) => {
                    self.img.close(index);
                    if quit {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                Some(_) => {}
                None => self.img.dialog = Some(ImageDialog::ConfirmClose { index, quit }),
            }
            return;
        }

        if let Some(cmd) = preview_cmd {
            let err = self.image_preview(cmd);
            match &mut dlg {
                ImageDialog::Adjust { error, .. }
                | ImageDialog::Filter { error, .. }
                | ImageDialog::Style { error, .. }
                | ImageDialog::Refine { error, .. } => *error = err,
                _ => {}
            }
        }
        match result {
            None => self.img.dialog = Some(dlg),
            Some(false) => self.cancel_preview(),
            Some(true) => {
                self.cancel_preview();
                match dlg {
                    ImageDialog::New { name, w, h, bg } => {
                        let color: Option<Rgba> = match bg {
                            1 => None,
                            2 => Some(self.img.fg),
                            3 => Some(self.img.bg),
                            _ => Some([255, 255, 255, 255]),
                        };
                        self.prefs.last_image_size = (w, h);
                        let name =
                            if name.trim().is_empty() { tr("Adsız").to_string() } else { name };
                        self.create_image(&name, w, h, color);
                    }
                    ImageDialog::ImageSize { w, h, .. } => {
                        self.image_run1(ImageCommand::ResizeImage { width: w, height: h });
                        if let Some(t) = self.img.tab_mut() {
                            t.fit_pending = true;
                        }
                    }
                    ImageDialog::CanvasSize { w, h, anchor } => {
                        self.image_run1(ImageCommand::ResizeCanvas { width: w, height: h, anchor });
                        if let Some(t) = self.img.tab_mut() {
                            t.fit_pending = true;
                        }
                    }
                    ImageDialog::Adjust { adj, .. } => {
                        self.image_run1(ImageCommand::Adjust { adjustment: adj, layer: None });
                    }
                    ImageDialog::Filter { filter, .. } => {
                        self.image_run1(ImageCommand::Filter { filter, layer: None });
                    }
                    ImageDialog::Number { kind: NumberKind::Feather, value } => {
                        self.image_run1(ImageCommand::Feather { radius: value });
                    }
                    ImageDialog::Number { kind: NumberKind::Grow, value } => {
                        self.image_run1(ImageCommand::GrowSelection {
                            radius: value.round() as i32,
                        });
                    }
                    ImageDialog::Style { layer, style, .. } => {
                        self.image_run1(ImageCommand::SetLayerStyle {
                            layer: Some(layer.to_string()),
                            style,
                        });
                    }
                    ImageDialog::Refine { radius, smooth, feather, contrast, shift, .. } => {
                        self.image_run1(ImageCommand::RefineSelection {
                            radius,
                            smooth,
                            feather,
                            contrast,
                            shift,
                        });
                    }
                    ImageDialog::ConfirmClose { .. } => {}
                }
            }
        }
    }
}

/// Tuval çapasının adı (ekran okuyucu, ipucu).
fn anchor_name(a: Anchor) -> &'static str {
    match a {
        Anchor::TopLeft => tr("Sol üst"),
        Anchor::Top => tr("Üst"),
        Anchor::TopRight => tr("Sağ üst"),
        Anchor::Left => tr("Sol"),
        Anchor::Center => tr("Orta"),
        Anchor::Right => tr("Sağ"),
        Anchor::BottomLeft => tr("Sol alt"),
        Anchor::Bottom => tr("Alt"),
        Anchor::BottomRight => tr("Sağ alt"),
    }
}
