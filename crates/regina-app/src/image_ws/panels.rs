//! Görsel çalışma alanının panelleri: araç kutusu, araç seçenekleri, katmanlar, özellikler,
//! geçmiş, belge sekmeleri ve durum çubuğu.

use super::canvas::XformMode;
use super::{Tool, canvas};
use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::icons;
use crate::theme;
use crate::widgets::{self, UiExt};
use egui::{Color32, RichText, Ui};
use regina_image::command::{Direction, ImageCommand, LayerPatch};
use regina_image::{Fill, LayerId, LayerKind, Rgba};
use regina_raster::BlendMode;
use regina_raster::fill::GradientKind;
use regina_raster::liquify::LiquifyMode;
use regina_raster::select::SelOp;

fn c32(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

fn rgba(c: Color32) -> Rgba {
    c.to_srgba_unmultiplied()
}

/// Bir alanı (katman, alan) için birleştirme anahtarı.
fn key(layer: LayerId, field: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    layer.hash(&mut h);
    field.hash(&mut h);
    h.finish()
}

/// Renk düğmesi (sRGB, düz alfa).
pub(super) fn color_button(ui: &mut Ui, c: &mut Rgba, label: &str) -> bool {
    let mut col = c32(*c);
    let r = egui::color_picker::color_edit_button_srgba(
        ui,
        &mut col,
        egui::color_picker::Alpha::OnlyBlend,
    )
    .on_hover_text(label);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if r.changed() {
        *c = rgba(col);
        true
    } else {
        false
    }
}

pub fn blend_label(b: BlendMode) -> &'static str {
    tr(b.label())
}

pub fn gradient_label(g: GradientKind) -> &'static str {
    tr(g.label())
}

impl ReginaApp {
    /// Belge sekmeleri (video projesi + açık görseller).
    pub(crate) fn doc_tabs_ui(&mut self, ui: &mut Ui) {
        let mut activate: Option<Option<usize>> = None;
        let mut close: Option<usize> = None;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let video_on = self.img.active.is_none()
                && self.wave.active.is_none()
                && self.daw.active.is_none();
            let title = format!("{}  {}", icons::PROJECT, self.ed.project.name);
            if ui
                .add(egui::Button::selectable(video_on, title))
                .on_hover_text(tr("Video projesi"))
                .clicked()
            {
                activate = Some(None);
            }
            for (i, t) in self.img.tabs.iter().enumerate() {
                let on = self.img.active == Some(i);
                ui.separator();
                let resp = ui
                    .add(egui::Button::selectable(
                        on,
                        format!("{}  {}", icons::IMAGE_DOC, t.title()),
                    ))
                    .on_hover_text(
                        t.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
                    );
                if resp.clicked() {
                    activate = Some(Some(i));
                }
                if resp.middle_clicked() {
                    close = Some(i);
                }
                if widgets::icon_small(ui, icons::CLOSE, tr("Kapat")).clicked() {
                    close = Some(i);
                }
            }
            self.wave_doc_tabs_ui(ui);
            self.daw_doc_tabs_ui(ui);
            ui.separator();
            ui.menu_button(format!("{}  {}", icons::PLUS, tr("Yeni")), |ui| {
                if widgets::MenuItem::new(tr("Yeni görsel…")).icon(icons::NEW_FILE).show(ui) {
                    self.new_image_dialog();
                }
                if widgets::MenuItem::new(tr("Görsel aç…")).icon(icons::OPEN_FILE).show(ui) {
                    self.open_image_dialog();
                }
                ui.separator();
                if widgets::MenuItem::new(tr("Yeni ses…")).icon(icons::AUDIO).show(ui) {
                    self.new_wave_dialog();
                }
                if widgets::MenuItem::new(tr("Ses aç…")).icon(icons::OPEN_FILE).show(ui) {
                    self.open_wave_dialog();
                }
                ui.separator();
                if widgets::MenuItem::new(tr("Yeni ses oturumu (DAW)…")).icon(icons::MUSIC).show(ui)
                {
                    self.new_session_dialog();
                }
                if widgets::MenuItem::new(tr("Oturum aç…")).icon(icons::OPEN_FILE).show(ui) {
                    self.open_session_dialog();
                }
            })
            .response
            .on_hover_text(tr("Yeni belge"));
        });
        if let Some(a) = activate {
            self.img.active = a;
            if a.is_none() {
                self.wave.active = None;
                self.daw.active = None;
            }
        }
        if let Some(i) = close {
            self.close_image(i);
        }
    }

    /// Görsel çalışma alanı: araç kutusu, seçenekler, tuval ve paneller.
    pub(crate) fn image_workspace_ui(&mut self, ui: &mut Ui) {
        egui::Panel::top("img-options")
            .exact_size(theme::metrics().toolbar_h + 4.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_1())
                    .inner_margin(egui::Margin::symmetric(8, 0))
                    .stroke(egui::Stroke::new(1.0, theme::border_subtle())),
            )
            .show(ui, |ui| self.image_options_ui(ui));
        self.link_bar_ui(ui, crate::links::DocKind::Image);
        egui::Panel::left("img-tools")
            .exact_size(theme::metrics().tool_button + 16.0)
            .resizable(false)
            .frame(
                egui::Frame::new().fill(theme::bg_1()).inner_margin(egui::Margin::symmetric(4, 6)),
            )
            .show(ui, |ui| self.image_tools_ui(ui));
        egui::Panel::right("img-panels")
            .default_size(290.0)
            .size_range(220.0..=520.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(theme::bg_1()).inner_margin(egui::Margin::same(8)))
            .show(ui, |ui| self.image_side_ui(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::bg_0()))
            .show(ui, |ui| self.image_canvas_ui(ui));
    }

    fn image_tools_ui(&mut self, ui: &mut Ui) {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let persona = self.img.persona;
            for &t in persona.tools() {
                if matches!(t, Tool::Brush | Tool::Eyedropper | Tool::Hand | Tool::Text) {
                    ui.add_space(4.0);
                }
                let tip = format!("{} ({})", t.label(), t.key_name());
                if widgets::icon_toggle(ui, self.img.tool == t, t.icon(), &tip).clicked() {
                    self.img.tool = t;
                }
            }
            ui.add_space(10.0);
            color_button(ui, &mut self.img.fg, tr("Ön plan rengi"));
            color_button(ui, &mut self.img.bg, tr("Arka plan rengi"));
            if widgets::icon_small(ui, icons::SWAP_COLORS, tr("Renkleri değiştir (X)")).clicked()
            {
                std::mem::swap(&mut self.img.fg, &mut self.img.bg);
            }
            if widgets::icon_small(ui, icons::RESET, tr("Varsayılan renkler (D)")).clicked() {
                self.img.fg = [0, 0, 0, 255];
                self.img.bg = [255, 255, 255, 255];
            }
        });
    }

    fn image_options_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            // Persona: Piksel / Vektör / Dışa aktar
            let mut persona = self.img.persona;
            let opts: Vec<(super::vector::Persona, &str)> =
                super::vector::Persona::ALL.iter().map(|p| (*p, p.label())).collect();
            if widgets::segmented(ui, &mut persona, &opts) {
                self.set_persona(persona);
            }
            ui.separator();
            let tool = self.img.tool;
            ui.label(
                RichText::new(format!("{}  {}", tool.icon(), tool.label()))
                    .family(theme::semibold()),
            );
            ui.separator();
            if self.img.tab().is_some_and(|t| t.liquify.is_some()) {
                ui.label(RichText::new(tr("Sıvılaştır")).family(theme::semibold()));
                let o = &mut self.img.opts;
                let modes: Vec<(LiquifyMode, &str)> =
                    LiquifyMode::ALL.iter().map(|m| (*m, tr(m.label()))).collect();
                widgets::segmented(ui, &mut o.liquify_mode, &modes);
                let l = ui.label(tr("Boyut"));
                ui.num(widgets::dv(&mut o.liquify_size).range(4.0..=2000.0).suffix(" px").speed(0.5))
                    .labelled_by(l.id);
                percent_ui(ui, tr("Güç"), &mut o.liquify_strength);
                ui.separator();
                if ui.button(tr("Uygula")).clicked() {
                    self.apply_liquify();
                }
                if ui.button(tr("İptal")).clicked() {
                    self.cancel_liquify();
                }
                ui.label(
                    RichText::new(tr("Fırçayla sürükleyin; [ ] boyut. Enter uygular, Esc iptal eder"))
                        .color(theme::text_dim()),
                );
                return;
            }
            if let Some(mode) = self.img.tab().and_then(|t| t.xform.as_ref()).map(|x| x.mode) {
                ui.label(RichText::new(tr("Dönüştür")).family(theme::semibold()));
                let mut m = mode;
                let modes: Vec<(XformMode, &str)> =
                    XformMode::ALL.iter().map(|m| (*m, m.label())).collect();
                if widgets::segmented(ui, &mut m, &modes) {
                    if let Some(t) = self.img.tab_mut() {
                        if let Some(x) = t.xform.as_mut() {
                            x.set_mode(m);
                        }
                        canvas::update_xform_preview(t);
                    }
                }
                if ui.button(tr("Uygula")).clicked() {
                    self.apply_free_transform();
                }
                if ui.button(tr("İptal")).clicked() {
                    self.cancel_free_transform();
                }
                let hint = match mode {
                    XformMode::Free => tr(
                        "İçeriği sürükleyin: taşı; tutamaçlar: ölçekle (Shift oranı korur); dışarısı: döndür (Shift 15°). Enter uygular, Esc iptal eder",
                    ),
                    XformMode::Perspective => tr(
                        "Köşeleri ayrı ayrı sürükleyin; içerisi: taşı. Enter uygular, Esc iptal eder",
                    ),
                    XformMode::Warp => tr(
                        "Izgara düğümlerini sürükleyin; içerisi: taşı. Enter uygular, Esc iptal eder",
                    ),
                };
                ui.label(RichText::new(hint).color(theme::text_dim()));
                return;
            }
            if tool.on_vector_canvas() {
                self.vector_options_ui(ui, tool);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.image_zoom_ui(ui)
                });
                return;
            }
            if self.img.tab().is_some_and(|t| t.quick_mask) {
                ui.label(
                    RichText::new(format!("{}  {}", icons::QUICK_MASK, tr("Hızlı maske")))
                        .color(theme::accent()),
                )
                .on_hover_text(tr(
                    "Beyaz boya seçer, siyah boya seçimden çıkarır, silgi seçer. Q ile çıkın",
                ));
                ui.separator();
            }
            let opts = &mut self.img.opts;
            match tool {
                Tool::Brush | Tool::Eraser => {
                    let b = if tool == Tool::Brush { &mut opts.brush } else { &mut opts.eraser };
                    let l = ui.label(tr("Boyut"));
                    ui.num(widgets::dv(&mut b.size).range(1.0..=2000.0).suffix(" px").speed(0.5))
                        .labelled_by(l.id);
                    let mut hard = b.hardness * 100.0;
                    let l = ui.label(tr("Sertlik"));
                    if ui
                        .num(widgets::dv(&mut hard).range(0.0..=100.0).suffix("%"))
                        .labelled_by(l.id)
                        .changed()
                    {
                        b.hardness = hard / 100.0;
                    }
                    let mut op = b.opacity * 100.0;
                    let l = ui.label(tr("Opaklık"));
                    if ui
                        .num(widgets::dv(&mut op).range(1.0..=100.0).suffix("%"))
                        .labelled_by(l.id)
                        .changed()
                    {
                        b.opacity = op / 100.0;
                    }
                    let mut flow = b.flow * 100.0;
                    let l = ui.label(tr("Akış"));
                    if ui
                        .num(widgets::dv(&mut flow).range(1.0..=100.0).suffix("%"))
                        .labelled_by(l.id)
                        .changed()
                    {
                        b.flow = flow / 100.0;
                    }
                    ui.separator();
                    widgets::toggle(ui, &mut b.pressure_size, tr("Basınç boyutu etkiler"));
                    ui.label(RichText::new(tr("Basınç → boyut")).color(theme::text_dim()));
                    ui.separator();
                    smoothing_ui(ui, &mut opts.smoothing);
                }
                t if t.is_retouch() => {
                    let spot = t == Tool::SpotHeal;
                    retouch_brush_ui(ui, &mut opts.retouch, !spot);
                    if !spot {
                        smoothing_ui(ui, &mut opts.smoothing);
                    }
                    ui.separator();
                    match t {
                        Tool::CloneStamp | Tool::Heal => {
                            widgets::toggle(
                                ui,
                                &mut opts.sample_merged,
                                tr("Bütün katmanlardan örnekle"),
                            );
                            ui.label(tr("Bütün katmanlar"));
                            ui.label(
                                RichText::new(tr("Alt + tıklama: kaynak noktası"))
                                    .color(theme::text_dim()),
                            );
                        }
                        Tool::Dodge | Tool::Burn => {
                            let l = ui.label(tr("Aralık"));
                            egui::ComboBox::from_id_salt("img-tone-range")
                                .selected_text(tr(opts.tone_range.label()))
                                .show_ui(ui, |ui| {
                                    for r in regina_raster::retouch::ToneRange::ALL {
                                        ui.selectable_value(&mut opts.tone_range, r, tr(r.label()));
                                    }
                                })
                                .response
                                .labelled_by(l.id);
                            percent_ui(ui, tr("Pozlama"), &mut opts.exposure);
                        }
                        Tool::Blur | Tool::Sharpen => percent_ui(ui, tr("Güç"), &mut opts.strength),
                        _ => {
                            ui.label(
                                RichText::new(tr(
                                    "Lekenin üzerini boyayın; çevresindeki dokudan yeniden oluşturulur",
                                ))
                                .color(theme::text_dim()),
                            );
                        }
                    }
                }
                Tool::Marquee
                | Tool::EllipseSelect
                | Tool::Lasso
                | Tool::Wand
                | Tool::QuickSelect => {
                    widgets::segmented(
                        ui,
                        &mut opts.sel_mode,
                        &[
                            (SelOp::Replace, tr("Yeni")),
                            (SelOp::Add, tr("Ekle")),
                            (SelOp::Subtract, tr("Çıkar")),
                            (SelOp::Intersect, tr("Kesişim")),
                        ],
                    );
                    if tool == Tool::Wand {
                        ui.separator();
                        tolerance_ui(ui, opts);
                    }
                    if tool == Tool::QuickSelect {
                        ui.separator();
                        let l = ui.label(tr("Boyut"));
                        ui.num(widgets::dv(&mut opts.quick_size).range(1.0..=1000.0).suffix(" px"))
                            .labelled_by(l.id);
                        widgets::toggle(ui, &mut opts.sample_merged, tr("Bütün katmanlardan örnekle"));
                        ui.label(tr("Bütün katmanlar"));
                        ui.label(
                            RichText::new(tr(
                                "Nesnenin üzerinde sürükleyin: seçim kenarlara dek büyür; Alt çıkarır",
                            ))
                            .color(theme::text_dim()),
                        );
                    }
                }
                Tool::Bucket => tolerance_ui(ui, opts),
                Tool::Gradient => {
                    widgets::row(ui, tr("Tür"), |ui| {
                        egui::ComboBox::from_id_salt("img-grad-kind")
                            .selected_text(gradient_label(opts.gradient))
                            .show_ui(ui, |ui| {
                                for k in GradientKind::ALL {
                                    ui.selectable_value(&mut opts.gradient, k, gradient_label(k));
                                }
                            });
                    });
                    ui.label(
                        RichText::new(tr("Ön plan → arka plan rengi; Shift: 45°"))
                            .color(theme::text_dim()),
                    );
                }
                Tool::Eyedropper => {
                    widgets::toggle(ui, &mut opts.sample_merged, tr("Bütün katmanlardan örnekle"));
                    ui.label(tr("Bütün katmanlar"));
                    ui.label(
                        RichText::new(tr("Alt + tıklama: arka plan rengi"))
                            .color(theme::text_dim()),
                    );
                }
                Tool::Text => {
                    let l = ui.label(tr("Yazı boyutu"));
                    ui.num(widgets::dv(&mut opts.text_size).range(4.0..=1000.0).suffix(" px"))
                        .labelled_by(l.id);
                    ui.label(
                        RichText::new(tr("Tıklayın: yeni metin; metne tıklayın: düzenle"))
                            .color(theme::text_dim()),
                    );
                }
                Tool::Crop => {
                    let has = self.img.tab().is_some_and(|t| t.crop_rect.is_some());
                    if ui.add_enabled(has, egui::Button::new(tr("Kırp"))).clicked() {
                        self.apply_crop();
                    }
                    if ui.add_enabled(has, egui::Button::new(tr("İptal"))).clicked() {
                        if let Some(t) = self.img.tab_mut() {
                            t.crop_rect = None;
                        }
                    }
                    ui.label(
                        RichText::new(tr("Sürükleyin; Enter ya da çift tıklama uygular"))
                            .color(theme::text_dim()),
                    );
                }
                Tool::Move => {
                    ui.label(
                        RichText::new(tr("Etkin katmanı sürükleyin; ok tuşları 1 px, Shift 10 px"))
                            .color(theme::text_dim()),
                    );
                }
                Tool::Hand => {
                    ui.label(
                        RichText::new(tr(
                            "Sürükleyerek kaydırın; Boşluk tuşu her araçta El'e geçer",
                        ))
                        .color(theme::text_dim()),
                    );
                }
                _ => {}
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.image_zoom_ui(ui)
            });
        });
    }

    fn image_zoom_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.img.tab_mut() else { return };
        if widgets::icon_small(ui, icons::FIT, tr("Pencereye sığdır (Ctrl+0)")).clicked() {
            tab.fit_pending = true;
        }
        if ui.small_button("100%").on_hover_text(tr("Gerçek boyut (Ctrl+1)")).clicked() {
            tab.zoom = 1.0;
            tab.pan = egui::Vec2::ZERO;
        }
        if widgets::icon_small(ui, icons::PLUS, tr("Yakınlaştır")).clicked() {
            tab.zoom = canvas::zoom_step(tab.zoom, true);
        }
        ui.label(RichText::new(format!("{:.0}%", tab.zoom * 100.0)).monospace());
        if widgets::icon_small(ui, icons::MINUS, tr("Uzaklaştır")).clicked() {
            tab.zoom = canvas::zoom_step(tab.zoom, false);
        }
    }

    pub(crate) fn apply_crop(&mut self) {
        let Some(r) = self.img.tab_mut().and_then(|t| t.crop_rect.take()) else { return };
        self.image_run1(ImageCommand::Crop { x: r.x, y: r.y, w: r.w, h: r.h });
        if let Some(t) = self.img.tab_mut() {
            t.fit_pending = true;
        }
    }

    fn image_side_ui(&mut self, ui: &mut Ui) {
        let avail = ui.available_height();
        egui::ScrollArea::vertical().id_salt("img-side").auto_shrink([false, false]).show(
            ui,
            |ui| {
                ui.set_min_height(avail);
                widgets::section(ui, tr("Katmanlar"), true, |ui| self.layers_ui(ui));
                let kind =
                    self.img.tab().and_then(|t| t.doc.active_layer()).map(|l| match l.kind {
                        LayerKind::Text(_) => 1,
                        LayerKind::Fill(_) => 2,
                        LayerKind::Vector(_) => 3,
                        LayerKind::Adjustment(_) => 4,
                        _ => 0,
                    });
                if matches!(kind, Some(1 | 2 | 4)) {
                    widgets::section(ui, tr("Özellikler"), true, |ui| self.layer_props_ui(ui));
                }
                if kind == Some(3) {
                    widgets::section(ui, tr("Şekiller"), true, |ui| self.vector_shapes_ui(ui));
                    if self.img.tab().is_some_and(|t| !t.vsel.is_empty()) {
                        widgets::section(ui, tr("Görünüm"), true, |ui| {
                            self.vector_appearance_ui(ui)
                        });
                    }
                }
                if self.img.persona == super::vector::Persona::Export
                    || self.img.tab().is_some_and(|t| !t.doc.slices.is_empty())
                {
                    let open = self.img.persona == super::vector::Persona::Export;
                    widgets::section(ui, tr("Dilimler"), open, |ui| self.slices_ui(ui));
                }
                widgets::section(ui, tr("Eylemler"), false, |ui| self.image_actions_ui(ui));
                widgets::section(ui, tr("Geçmiş"), true, |ui| self.image_history_ui(ui));
            },
        );
    }

    fn layers_ui(&mut self, ui: &mut Ui) {
        let Some(ai) = self.img.active else { return };
        let mut cmds: Vec<ImageCommand> = Vec::new();
        let mut select: Option<LayerId> = None;
        let mut open_style: Option<LayerId> = None;
        let rename_id = egui::Id::unique("img-layer-rename");
        let mut rename: Option<(LayerId, String)> = ui.data(|d| d.get_temp(rename_id));
        let mut rename_done: Option<(LayerId, String)> = None;
        {
            let tab = &mut self.img.tabs[ai];
            // Etkin katmanın karışım modu ve opaklığı
            if let Some(l) = tab.doc.active_layer() {
                let id = l.id;
                let mut blend = l.blend;
                let mut op = l.opacity * 100.0;
                let locked = l.locked;
                ui.horizontal(|ui| {
                    widgets::row(ui, tr("Karışım"), |ui| {
                        egui::ComboBox::from_id_salt("img-blend")
                            .width(130.0)
                            .selected_text(blend_label(blend))
                            .show_ui(ui, |ui| {
                                for b in BlendMode::ALL {
                                    if b.starts_group() && b != BlendMode::Normal {
                                        ui.separator();
                                    }
                                    ui.selectable_value(&mut blend, b, blend_label(b));
                                }
                            });
                    });
                });
                if blend != l.blend {
                    cmds.push(ImageCommand::SetLayer {
                        layer: Some(id.to_string()),
                        patch: LayerPatch { blend: Some(blend), ..Default::default() },
                    });
                }
                widgets::row(ui, tr("Opaklık"), |ui| {
                    let r = ui
                        .add(egui::Slider::new(&mut op, 0.0..=100.0).suffix("%").fixed_decimals(0));
                    if r.changed() {
                        tab.history.apply_coalesced(
                            &mut tab.doc,
                            "Katman özellikleri",
                            key(id, "opacity"),
                            |d| {
                                if let Some(l) = d.layer_mut(id) {
                                    l.opacity = op / 100.0;
                                }
                            },
                        );
                        tab.touch();
                    }
                });
                let _ = locked;
            }
            ui.add_space(4.0);
            #[allow(clippy::type_complexity)]
            let rows: Vec<(
                usize,
                LayerId,
                String,
                bool,
                bool,
                bool,
                bool,
                &'static str,
                bool,
            )> = tab
                .doc
                .flat()
                .iter()
                .map(|(depth, l)| {
                    let icon = match l.kind {
                        LayerKind::Pixel(_) => icons::IMAGE,
                        LayerKind::Text(_) => icons::TEXT,
                        LayerKind::Fill(_) => icons::SOLID_COLOR,
                        LayerKind::Group(_) => icons::LAYER_GROUP,
                        LayerKind::Vector(_) => icons::VECTOR_LAYER,
                        LayerKind::Adjustment(_) => icons::ADJUSTMENT,
                    };
                    (
                        *depth,
                        l.id,
                        l.name.clone(),
                        l.visible,
                        l.locked,
                        l.mask.is_some(),
                        l.clip,
                        icon,
                        l.style.is_active(),
                    )
                })
                .collect();
            let active = tab.doc.active;
            let row_h = theme::metrics().list_row_h;
            egui::Frame::new()
                .fill(theme::bg_0())
                .corner_radius(theme::RADIUS_S)
                .inner_margin(egui::Margin::same(2))
                .show(ui, |ui| {
                    ui.set_min_height(row_h * 6.0);
                    for (depth, id, name, visible, locked, has_mask, clip, icon, styled) in rows {
                        let on = active == Some(id);
                        ui.horizontal(|ui| {
                            ui.set_min_height(row_h);
                            let vis_icon = if visible { icons::VISIBLE } else { icons::HIDDEN };
                            let vis_tip = if visible { tr("Gizle") } else { tr("Göster") };
                            if widgets::icon_small(ui, vis_icon, vis_tip).clicked() {
                                cmds.push(ImageCommand::SetLayer {
                                    layer: Some(id.to_string()),
                                    patch: LayerPatch {
                                        visible: Some(!visible),
                                        ..Default::default()
                                    },
                                });
                            }
                            let lock_icon = if locked { icons::LOCK } else { icons::UNLOCK };
                            let lock_tip = if locked { tr("Kilidi aç") } else { tr("Kilitle") };
                            if widgets::icon_small(ui, lock_icon, lock_tip).clicked() {
                                cmds.push(ImageCommand::SetLayer {
                                    layer: Some(id.to_string()),
                                    patch: LayerPatch {
                                        locked: Some(!locked),
                                        ..Default::default()
                                    },
                                });
                            }
                            ui.add_space(depth as f32 * 14.0);
                            if clip {
                                ui.label(RichText::new(icons::CLIPPED).color(theme::text_dim()));
                            }
                            ui.label(RichText::new(icon).color(theme::text_dim()));
                            if rename.as_ref().is_some_and(|(r, _)| *r == id) {
                                let text = &mut rename.as_mut().expect("az önce").1;
                                let r =
                                    ui.add(egui::TextEdit::singleline(text).desired_width(140.0));
                                r.request_focus();
                                if r.lost_focus() {
                                    if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                        rename_done = Some((id, text.clone()));
                                    }
                                    rename_done.get_or_insert((id, String::new()));
                                }
                            } else {
                                let text = if on {
                                    RichText::new(&name).color(theme::text()).strong()
                                } else {
                                    RichText::new(&name).color(theme::text_dim())
                                };
                                let r =
                                    ui.add(egui::Button::selectable(on, text).min_size(
                                        egui::vec2(ui.available_width() - 24.0, row_h - 4.0),
                                    ))
                                    .on_hover_text(tr("Çift tıklama: yeniden adlandır"));
                                if r.clicked() {
                                    select = Some(id);
                                }
                                if r.double_clicked() {
                                    rename = Some((id, name.clone()));
                                }
                                r.context_menu(|ui| {
                                    if widgets::MenuItem::new(tr("Yeniden adlandır")).show(ui) {
                                        rename = Some((id, name.clone()));
                                    }
                                    if widgets::MenuItem::new(tr("Katmanı çoğalt")).show(ui) {
                                        cmds.push(ImageCommand::DuplicateLayer {
                                            layer: Some(id.to_string()),
                                        });
                                    }
                                    if widgets::MenuItem::new(tr("Katman stili…"))
                                        .icon(icons::EFFECT)
                                        .show(ui)
                                    {
                                        open_style = Some(id);
                                    }
                                    if styled
                                        && widgets::MenuItem::new(tr("Stili temizle")).show(ui)
                                    {
                                        cmds.push(ImageCommand::SetLayerStyle {
                                            layer: Some(id.to_string()),
                                            style: Default::default(),
                                        });
                                    }
                                    if widgets::MenuItem::new(tr("Rasterleştir")).show(ui) {
                                        cmds.push(ImageCommand::RasterizeLayer {
                                            layer: Some(id.to_string()),
                                        });
                                    }
                                    if widgets::MenuItem::new(tr("Alttakine kırp"))
                                        .checked(clip)
                                        .show(ui)
                                    {
                                        cmds.push(ImageCommand::SetLayer {
                                            layer: Some(id.to_string()),
                                            patch: LayerPatch {
                                                clip: Some(!clip),
                                                ..Default::default()
                                            },
                                        });
                                    }
                                    ui.separator();
                                    if widgets::MenuItem::new(tr("Katmanı sil")).danger().show(ui)
                                    {
                                        cmds.push(ImageCommand::DeleteLayer {
                                            layer: Some(id.to_string()),
                                        });
                                    }
                                });
                            }
                            if has_mask {
                                ui.label(RichText::new(icons::MASK).color(theme::text_dim()))
                                    .on_hover_text(tr("Katman maskesi"));
                            }
                            if styled
                                && widgets::icon_small(ui, icons::EFFECT, tr("Katman stili…"))
                                    .clicked()
                            {
                                open_style = Some(id);
                            }
                        });
                    }
                });
        }
        // Alt araç çubuğu
        ui.horizontal(|ui| {
            if widgets::icon_small(ui, icons::PLUS, tr("Yeni katman (Ctrl+Shift+N)")).clicked() {
                cmds.push(ImageCommand::NewLayer { name: None, fill: None });
            }
            if widgets::icon_small(ui, icons::LAYER_GROUP, tr("Yeni grup")).clicked() {
                cmds.push(ImageCommand::NewGroup { name: None });
            }
            if widgets::icon_small(ui, icons::COPY, tr("Katmanı çoğalt (Ctrl+J)")).clicked() {
                cmds.push(ImageCommand::DuplicateLayer { layer: None });
            }
            if widgets::icon_small(ui, icons::MASK, tr("Katman maskesi ekle")).clicked() {
                let from_sel = self.img.tab().is_some_and(|t| t.doc.selection.is_some());
                cmds.push(ImageCommand::AddMask {
                    layer: None,
                    from_selection: from_sel,
                    hide: false,
                });
            }
            let adj = widgets::icon_small(ui, icons::ADJUSTMENT, tr("Yeni ayar katmanı"));
            egui::Popup::menu(&adj).show(|ui| {
                for a in super::dialogs::adjustments() {
                    if ui.button(tr(a.label())).clicked() {
                        cmds.push(ImageCommand::AddAdjustmentLayer {
                            adjustment: a,
                            name: None,
                            clip: false,
                        });
                    }
                }
            });
            if widgets::icon_small(ui, icons::MOVE_UP, tr("Yukarı taşı")).clicked() {
                cmds.push(ImageCommand::MoveLayer { layer: None, direction: Direction::Up });
            }
            if widgets::icon_small(ui, icons::MOVE_DOWN, tr("Aşağı taşı")).clicked() {
                cmds.push(ImageCommand::MoveLayer { layer: None, direction: Direction::Down });
            }
            if widgets::icon_small(ui, icons::DELETE, tr("Katmanı sil")).clicked() {
                cmds.push(ImageCommand::DeleteLayer { layer: None });
            }
        });
        ui.data_mut(|d| match &rename {
            Some(r) if rename_done.is_none() => {
                d.insert_temp(rename_id, r.clone());
            }
            _ => {
                d.remove::<(LayerId, String)>(rename_id);
            }
        });
        if let Some((id, name)) = rename_done {
            if !name.trim().is_empty() {
                cmds.push(ImageCommand::SetLayer {
                    layer: Some(id.to_string()),
                    patch: LayerPatch { name: Some(name.trim().to_string()), ..Default::default() },
                });
            }
        }
        if let Some(id) = select {
            if let Some(t) = self.img.tab_mut() {
                t.doc.active = Some(id);
                t.touch();
            }
        }
        if !cmds.is_empty() {
            let _ = self.image_run(cmds);
        }
        if let Some(id) = open_style {
            if let Some(t) = self.img.tab_mut() {
                t.doc.active = Some(id);
                t.touch();
            }
            self.open_layer_style();
        }
    }

    fn layer_props_ui(&mut self, ui: &mut Ui) {
        let fonts = self.font_names();
        let Some(tab) = self.img.tab_mut() else { return };
        let Some(id) = tab.doc.active else { return };
        let Some(layer) = tab.doc.layer(id) else { return };
        if layer.locked {
            ui.label(RichText::new(tr("Katman kilitli")).color(theme::text_dim()));
            return;
        }
        let mut kind = layer.kind.clone();
        let mut changed: Option<&'static str> = None;
        match &mut kind {
            LayerKind::Text(t) => {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut t.data.text)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr("Metin")),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, tr("Metin"))
                });
                if tab.focus_text {
                    r.request_focus();
                    tab.focus_text = false;
                }
                if r.changed() {
                    changed = Some("text");
                }
                widgets::row(ui, tr("Yazı tipi"), |ui| {
                    egui::ComboBox::from_id_salt("img-font")
                        .width(160.0)
                        .selected_text(t.data.font_family.clone())
                        .show_ui(ui, |ui| {
                            for f in &fonts {
                                if ui.selectable_label(t.data.font_family == *f, f).clicked() {
                                    t.data.font_family = f.clone();
                                    changed = Some("font");
                                }
                            }
                        });
                });
                widgets::row(ui, tr("Boyut"), |ui| {
                    if ui
                        .num(widgets::dv(&mut t.data.font_size).range(1.0..=2000.0).suffix(" px"))
                        .changed()
                    {
                        changed = Some("size");
                    }
                });
                widgets::row(ui, tr("Renk"), |ui| {
                    if widgets::color_edit(ui, &mut t.data.color).changed() {
                        changed = Some("color");
                    }
                });
                ui.horizontal(|ui| {
                    if widgets::icon_toggle(ui, t.data.bold, icons::BOLD, tr("Kalın")).clicked() {
                        t.data.bold = !t.data.bold;
                        changed = Some("bold");
                    }
                    if widgets::icon_toggle(ui, t.data.italic, icons::ITALIC, tr("İtalik"))
                        .clicked()
                    {
                        t.data.italic = !t.data.italic;
                        changed = Some("italic");
                    }
                    ui.separator();
                    use regina_core::TextAlign;
                    for (a, icon, tip) in [
                        (TextAlign::Left, icons::ALIGN_TEXT_LEFT, tr("Sola hizala")),
                        (TextAlign::Center, icons::ALIGN_TEXT_CENTER, tr("Ortala")),
                        (TextAlign::Right, icons::ALIGN_TEXT_RIGHT, tr("Sağa hizala")),
                    ] {
                        if widgets::icon_toggle(ui, t.data.align == a, icon, tip).clicked() {
                            t.data.align = a;
                            changed = Some("align");
                        }
                    }
                });
                widgets::row(ui, tr("Konum"), |ui| {
                    if ui.num(widgets::dv(&mut t.x).prefix("x ")).changed() {
                        changed = Some("x");
                    }
                    if ui.num(widgets::dv(&mut t.y).prefix("y ")).changed() {
                        changed = Some("y");
                    }
                });
            }
            LayerKind::Fill(f) => {
                let mut is_grad = matches!(f, Fill::Gradient { .. });
                widgets::row(ui, tr("Tür"), |ui| {
                    if widgets::segmented(
                        ui,
                        &mut is_grad,
                        &[(false, tr("Düz renk")), (true, tr("Degrade"))],
                    ) {
                        let c = match f {
                            Fill::Solid { color } => *color,
                            Fill::Gradient { start, .. } => *start,
                        };
                        *f = if is_grad {
                            Fill::Gradient {
                                kind: GradientKind::Linear,
                                from: (0.0, 0.0),
                                to: (tab.doc.width as f32, 0.0),
                                start: c,
                                end: [255, 255, 255, 255],
                            }
                        } else {
                            Fill::Solid { color: c }
                        };
                        changed = Some("fill-kind");
                    }
                });
                match f {
                    Fill::Solid { color } => {
                        widgets::row(ui, tr("Renk"), |ui| {
                            if color_button(ui, color, tr("Renk")) {
                                changed = Some("fill-color");
                            }
                        });
                    }
                    Fill::Gradient { kind, start, end, .. } => {
                        widgets::row(ui, tr("Degrade türü"), |ui| {
                            egui::ComboBox::from_id_salt("img-fill-grad")
                                .selected_text(gradient_label(*kind))
                                .show_ui(ui, |ui| {
                                    for k in GradientKind::ALL {
                                        if ui
                                            .selectable_label(*kind == k, gradient_label(k))
                                            .clicked()
                                        {
                                            *kind = k;
                                            changed = Some("fill-grad");
                                        }
                                    }
                                });
                        });
                        widgets::row(ui, tr("Renkler"), |ui| {
                            if color_button(ui, start, tr("Başlangıç rengi")) {
                                changed = Some("fill-start");
                            }
                            if color_button(ui, end, tr("Bitiş rengi")) {
                                changed = Some("fill-end");
                            }
                        });
                    }
                }
            }
            LayerKind::Adjustment(a) => {
                ui.label(RichText::new(tr(a.label())).strong());
                if super::dialogs::is_instant(a) {
                    ui.label(
                        RichText::new(tr("Bu ayarın değiştirilecek bir değeri yok"))
                            .color(theme::text_dim()),
                    );
                } else if super::dialogs::adjustment_ui(ui, a) {
                    changed = Some("adjust");
                }
                ui.label(
                    RichText::new(tr(
                        "Altındaki katmanları değiştirir; maske ve opaklık etkiyi sınırlar",
                    ))
                    .small()
                    .color(theme::text_faint()),
                );
            }
            _ => {}
        }
        if let Some(field) = changed {
            tab.history.apply_coalesced(&mut tab.doc, "Katman özellikleri", key(id, field), |d| {
                if let Some(l) = d.layer_mut(id) {
                    l.kind = kind;
                }
            });
            tab.touch();
        }
    }

    fn image_history_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.img.tab_mut() else { return };
        let undo: Vec<String> = tab.history.labels().map(|s| s.to_string()).collect();
        let redo: Vec<String> = tab.history.redo_labels().map(|s| s.to_string()).collect();
        let mut jump: Option<(usize, usize)> = None;
        let n = undo.len();
        egui::Frame::new()
            .fill(theme::bg_0())
            .corner_radius(theme::RADIUS_S)
            .inner_margin(egui::Margin::same(4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if ui
                    .add(egui::Button::selectable(
                        n == 0,
                        format!("{}  {}", icons::IMAGE_DOC, tr("Açılış")),
                    ))
                    .clicked()
                {
                    jump = Some((n, 0));
                }
                for (i, l) in undo.iter().enumerate() {
                    let on = i + 1 == n;
                    if ui.add(egui::Button::selectable(on, tr_str(l))).clicked() && !on {
                        jump = Some((n - i - 1, 0));
                    }
                }
                // Yinelenebilir adımlar (en yakın sonda): soluk
                for (k, l) in redo.iter().rev().enumerate() {
                    if ui
                        .add(egui::Button::selectable(
                            false,
                            RichText::new(tr_str(l)).color(theme::text_faint()),
                        ))
                        .clicked()
                    {
                        jump = Some((0, k + 1));
                    }
                }
            });
        if let Some((u, r)) = jump {
            tab.jump(u, r);
        }
    }

    /// Durum çubuğu (görsel kipinde).
    pub(crate) fn image_status_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.img.tab() else { return };
        let d = &tab.doc;
        ui.horizontal_centered(|ui| {
            let dim = |s: String| RichText::new(s).size(theme::SIZE_SMALL).color(theme::text_dim());
            ui.label(dim(format!("{}×{} px", d.width, d.height)));
            ui.separator();
            ui.label(dim(format!("{:.0}%", tab.zoom * 100.0)));
            ui.separator();
            if let Some((x, y)) = tab.cursor {
                ui.label(dim(format!("x {x}  y {y}")));
                ui.separator();
            }
            if let Some(l) = d.active_layer() {
                ui.label(dim(format!("{}: {}", tr(l.kind.label()), l.name)));
                ui.separator();
            }
            if let Some(b) = d.selection.as_ref().and_then(|s| s.content_bounds()) {
                ui.label(dim(format!("{} {}×{}", tr("Seçim"), b.w, b.h)));
                ui.separator();
            }
            ui.label(dim(format!("{} {}", d.layer_count(), tr("katman"))));
            ui.separator();
            ui.label(dim(widgets::human_bytes(d.memory_bytes() as u64)));
        });
    }

    /// Yazı tipi adları (metin katmanı seçicisi).
    pub(crate) fn font_names(&mut self) -> Vec<String> {
        if self.fonts.is_none() {
            let mut v: Vec<String> = regina_render::text::font_families();
            v.sort();
            v.dedup();
            self.fonts = Some(v);
        }
        let mut v = vec!["Sans".to_string(), "Serif".to_string(), "Mono".to_string()];
        v.extend(self.fonts.clone().unwrap_or_default());
        v
    }
}

fn tolerance_ui(ui: &mut Ui, opts: &mut super::ToolOptions) {
    let l = ui.label(tr("Tolerans"));
    ui.num(widgets::dv(&mut opts.tolerance).range(0..=255)).labelled_by(l.id);
    widgets::toggle(ui, &mut opts.contiguous, tr("Bitişik"));
    ui.label(tr("Bitişik"));
    widgets::toggle(ui, &mut opts.sample_merged, tr("Bütün katmanlardan örnekle"));
    ui.label(tr("Bütün katmanlar"));
}

/// Rötuş fırçasının boyutu (ve istenirse sertlik / opaklık).
fn retouch_brush_ui(ui: &mut Ui, b: &mut regina_raster::brush::BrushSettings, full: bool) {
    let l = ui.label(tr("Boyut"));
    ui.num(widgets::dv(&mut b.size).range(1.0..=2000.0).suffix(" px").speed(0.5)).labelled_by(l.id);
    if full {
        let mut hard = b.hardness * 100.0;
        let l = ui.label(tr("Sertlik"));
        if ui.num(widgets::dv(&mut hard).range(0.0..=100.0).suffix("%")).labelled_by(l.id).changed()
        {
            b.hardness = hard / 100.0;
        }
        percent_ui(ui, tr("Opaklık"), &mut b.opacity);
    }
}

/// Vuruş yumuşatma (0: kapalı).
fn smoothing_ui(ui: &mut Ui, v: &mut f32) {
    let mut p = *v * 100.0;
    let l = ui.label(tr("Yumuşatma"));
    if ui
        .num(widgets::dv(&mut p).range(0.0..=100.0).suffix("%"))
        .labelled_by(l.id)
        .on_hover_text(tr(
            "Titrek elle çizilen vuruşları düzgünleştirir; fırça imlecin biraz gerisinden gelir",
        ))
        .changed()
    {
        *v = p / 100.0;
    }
}

/// 0..1 değeri yüzde olarak düzenler.
fn percent_ui(ui: &mut Ui, label: &str, v: &mut f32) {
    let mut p = *v * 100.0;
    let l = ui.label(label);
    if ui.num(widgets::dv(&mut p).range(1.0..=100.0).suffix("%")).labelled_by(l.id).changed() {
        *v = p / 100.0;
    }
}
