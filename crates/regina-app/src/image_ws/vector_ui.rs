//! Vektör ve Dışa aktar persona'larının yan panelleri: şekil listesi, görünüm (çoklu dolgu /
//! çizgi, degrade, kesikli çizgi, uçlar, ok uçları), dönüşüm alanları ve dilimler.

use super::panels::color_button;
use super::vector::{active_vector, sanitize, selected_shapes};
use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use crate::widgets::{self, UiExt};
use egui::{RichText, Ui};
use regina_image::LayerId;
use regina_image::command::{ImageCommand, SlicePatch, apply as apply_cmd};
use regina_image::vector::command::{ShapePatch, VectorCommand};
use regina_image::vector::kurbo::Rect as KRect;
use regina_image::vector::{
    Arrow, Cap, FillRule, FillStyle, Join, Paint, Shape, ShapeId, Stop, StrokeStyle, geom,
};

/// Geçmiş birleştirme anahtarı.
fn key(layer: LayerId, field: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    layer.hash(&mut h);
    field.hash(&mut h);
    "vector".hash(&mut h);
    h.finish()
}

fn cap_label(c: Cap) -> &'static str {
    match c {
        Cap::Butt => tr("Düz"),
        Cap::Round => tr("Yuvarlak"),
        Cap::Square => tr("Kare"),
    }
}

fn join_label(j: Join) -> &'static str {
    match j {
        Join::Miter => tr("Sivri"),
        Join::Round => tr("Yuvarlak"),
        Join::Bevel => tr("Kesik"),
    }
}

fn arrow_label(a: Arrow) -> &'static str {
    match a {
        Arrow::None => tr("Yok"),
        Arrow::Triangle => tr("Üçgen"),
        Arrow::Open => tr("Açık ok"),
        Arrow::Circle => tr("Daire"),
        Arrow::Square => tr("Kare"),
        Arrow::Bar => tr("Çubuk"),
    }
}

/// Kesikli çizgi hazır ayarları (çizgi genişliğinin katı).
const DASHES: [(&str, &[f64]); 5] = [
    ("Düz çizgi", &[]),
    ("Kesikli", &[4.0, 2.0]),
    ("Uzun kesikli", &[8.0, 4.0]),
    ("Noktalı", &[0.01, 2.0]),
    ("Nokta-çizgi", &[8.0, 3.0, 0.01, 3.0]),
];

fn dash_index(s: &StrokeStyle) -> usize {
    if s.dash.is_empty() {
        return 0;
    }
    let w = s.width.max(1e-6);
    DASHES
        .iter()
        .position(|(_, d)| {
            d.len() == s.dash.len() && d.iter().zip(&s.dash).all(|(a, b)| (a * w - b).abs() < 0.05)
        })
        .unwrap_or(usize::MAX)
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum PaintKind {
    Solid,
    Linear,
    Radial,
}

fn paint_kind(p: &Paint) -> PaintKind {
    match p {
        Paint::Solid { .. } => PaintKind::Solid,
        Paint::Linear { .. } => PaintKind::Linear,
        Paint::Radial { .. } => PaintKind::Radial,
    }
}

/// Boyayı yeni türe çevirir (degrade şeklin sınırlarına yayılır).
fn convert_paint(p: &Paint, to: PaintKind, b: KRect) -> Paint {
    let c = p.main_color();
    let end = match p {
        Paint::Linear { stops, .. } | Paint::Radial { stops, .. } => {
            stops.last().map(|s| s.color).unwrap_or([255, 255, 255, 255])
        }
        Paint::Solid { .. } => [255, 255, 255, 255],
    };
    let stops = vec![Stop { offset: 0.0, color: c }, Stop { offset: 1.0, color: end }];
    let m = b.center();
    match to {
        PaintKind::Solid => Paint::Solid { color: c },
        PaintKind::Linear => Paint::Linear { from: [b.x0, m.y], to: [b.x1, m.y], stops },
        PaintKind::Radial => Paint::Radial {
            center: [m.x, m.y],
            radius: (b.width().max(b.height()) / 2.0).max(1.0),
            stops,
        },
    }
}

/// Doğrusal degradenin açısı (derece).
fn linear_angle(from: [f64; 2], to: [f64; 2]) -> f64 {
    (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees()
}

fn set_linear_angle(from: &mut [f64; 2], to: &mut [f64; 2], deg: f64, b: KRect) {
    let c = b.center();
    let a = deg.to_radians();
    let (dx, dy) = (a.cos(), a.sin());
    // Sınır kutusunu kaplayan yarı uzunluk
    let half = (b.width() * dx.abs() + b.height() * dy.abs()) / 2.0;
    *from = [c.x - dx * half, c.y - dy * half];
    *to = [c.x + dx * half, c.y + dy * half];
}

/// Boya düzenleyici: tür, renk(ler), doğrusalda açı. Değiştiyse `true`.
fn paint_ui(ui: &mut Ui, id: &str, p: &mut Paint, b: KRect) -> bool {
    let mut changed = false;
    let mut kind = paint_kind(p);
    egui::ComboBox::from_id_salt(id)
        .width(92.0)
        .selected_text(match kind {
            PaintKind::Solid => tr("Düz renk"),
            PaintKind::Linear => tr("Doğrusal"),
            PaintKind::Radial => tr("Dairesel"),
        })
        .show_ui(ui, |ui| {
            for (k, l) in [
                (PaintKind::Solid, tr("Düz renk")),
                (PaintKind::Linear, tr("Doğrusal")),
                (PaintKind::Radial, tr("Dairesel")),
            ] {
                ui.selectable_value(&mut kind, k, l);
            }
        });
    if kind != paint_kind(p) {
        *p = convert_paint(p, kind, b);
        changed = true;
    }
    match p {
        Paint::Solid { color } => {
            changed |= color_button(ui, color, tr("Renk"));
        }
        Paint::Linear { from, to, stops } => {
            if let Some(s) = stops.first_mut() {
                changed |= color_button(ui, &mut s.color, tr("Başlangıç rengi"));
            }
            if let Some(s) = stops.last_mut() {
                changed |= color_button(ui, &mut s.color, tr("Bitiş rengi"));
            }
            let mut a = linear_angle(*from, *to);
            if ui
                .num(widgets::dv(&mut a).range(-180.0..=180.0).suffix("°").speed(1.0))
                .on_hover_text(tr("Degrade açısı"))
                .changed()
            {
                set_linear_angle(from, to, a, b);
                changed = true;
            }
        }
        Paint::Radial { stops, .. } => {
            if let Some(s) = stops.first_mut() {
                changed |= color_button(ui, &mut s.color, tr("İç renk"));
            }
            if let Some(s) = stops.last_mut() {
                changed |= color_button(ui, &mut s.color, tr("Dış renk"));
            }
        }
    }
    changed
}

/// Seçili şekillere uygulanan düzenleme (geçmişte birleşir).
fn apply_patch(
    tab: &mut super::ImageTab,
    layer: LayerId,
    sel: &[ShapeId],
    field: &str,
    patch: ShapePatch,
) {
    let cmds: Vec<VectorCommand> = sel
        .iter()
        .map(|id| VectorCommand::SetShape { shape: id.to_string(), patch: patch.clone() })
        .collect();
    let cmd = ImageCommand::Vector { layer: Some(layer.to_string()), commands: cmds };
    tab.history.apply_coalesced(&mut tab.doc, "Şekli düzenle", key(layer, field), |d| {
        let _ = apply_cmd(d, &cmd);
    });
    tab.touch();
}

fn apply_vector(tab: &mut super::ImageTab, layer: LayerId, field: &str, cmd: VectorCommand) {
    let label = cmd.label();
    let cmd = ImageCommand::Vector { layer: Some(layer.to_string()), commands: vec![cmd] };
    tab.history.apply_coalesced(&mut tab.doc, label, key(layer, field), |d| {
        let _ = apply_cmd(d, &cmd);
    });
    tab.touch();
}

impl ReginaApp {
    /// Etkin vektör katmanının şekil listesi (üstten alta).
    pub(crate) fn vector_shapes_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.img.tab_mut() else { return };
        sanitize(tab);
        let Some(layer) = active_vector(&tab.doc) else { return };
        let shapes: Vec<(ShapeId, String, &'static str, bool, bool)> = tab
            .doc
            .layer(layer)
            .and_then(|l| l.vector())
            .map(|v| {
                v.shapes
                    .iter()
                    .rev()
                    .map(|s| (s.id, s.name.clone(), kind_icon(s), s.visible, s.locked))
                    .collect()
            })
            .unwrap_or_default();
        if shapes.is_empty() {
            ui.label(
                RichText::new(tr("Katman boş: Şekil, Kalem ya da Kurşun kalem aracıyla çizin"))
                    .color(theme::text_dim()),
            );
            return;
        }
        let mut patch: Option<(ShapeId, ShapePatch)> = None;
        let shift = ui.input(|i| i.modifiers.shift);
        let row_h = theme::metrics().list_row_h;
        egui::Frame::new()
            .fill(theme::bg_0())
            .corner_radius(theme::RADIUS_S)
            .inner_margin(egui::Margin::same(2))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("vec-shapes").max_height(row_h * 8.0).show(
                    ui,
                    |ui| {
                        for (id, name, icon, visible, locked) in shapes {
                            let on = tab.vsel.contains(&id);
                            ui.horizontal(|ui| {
                                ui.set_min_height(row_h);
                                let (vi, vt) = if visible {
                                    (icons::VISIBLE, tr("Gizle"))
                                } else {
                                    (icons::HIDDEN, tr("Göster"))
                                };
                                if widgets::icon_small(ui, vi, vt).clicked() {
                                    patch = Some((
                                        id,
                                        ShapePatch {
                                            visible: Some(!visible),
                                            ..Default::default()
                                        },
                                    ));
                                }
                                let (li, lt) = if locked {
                                    (icons::LOCK, tr("Kilidi aç"))
                                } else {
                                    (icons::UNLOCK, tr("Kilitle"))
                                };
                                if widgets::icon_small(ui, li, lt).clicked() {
                                    patch = Some((
                                        id,
                                        ShapePatch { locked: Some(!locked), ..Default::default() },
                                    ));
                                }
                                ui.label(RichText::new(icon).color(theme::text_dim()));
                                let text = if on {
                                    RichText::new(&name).color(theme::text()).strong()
                                } else {
                                    RichText::new(&name).color(theme::text_dim())
                                };
                                let r = ui.add(
                                    egui::Button::selectable(on, text)
                                        .min_size(egui::vec2(ui.available_width(), row_h - 4.0)),
                                );
                                if r.clicked() {
                                    if shift {
                                        if let Some(i) = tab.vsel.iter().position(|s| *s == id) {
                                            tab.vsel.remove(i);
                                        } else {
                                            tab.vsel.push(id);
                                        }
                                    } else {
                                        tab.vsel = vec![id];
                                    }
                                    tab.vnode = None;
                                }
                            });
                        }
                    },
                );
            });
        if let Some((id, p)) = patch {
            let _ = tab.run(vec![ImageCommand::Vector {
                layer: Some(layer.to_string()),
                commands: vec![VectorCommand::SetShape { shape: id.to_string(), patch: p }],
            }]);
        }
    }

    /// Seçili şekillerin görünümü ve dönüşümü.
    pub(crate) fn vector_appearance_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.img.tab_mut() else { return };
        sanitize(tab);
        let Some(layer) = active_vector(&tab.doc) else { return };
        let sel = tab.vsel.clone();
        let shapes: Vec<Shape> =
            selected_shapes(&tab.doc, &sel).into_iter().cloned().collect::<Vec<_>>();
        let Some(first) = shapes.first().cloned() else {
            ui.label(RichText::new(tr("Şekil seçilmedi")).color(theme::text_dim()));
            return;
        };
        let bounds = geom::union_bounds(shapes.iter()).unwrap_or(first.bounds());
        if shapes.len() > 1 {
            ui.label(
                RichText::new(format!("{} {}", shapes.len(), tr("şekil seçili")))
                    .color(theme::text_dim()),
            );
        }

        // Ad ve opaklık
        if shapes.len() == 1 {
            let mut name = first.name.clone();
            widgets::row(ui, tr("Ad"), |ui| {
                if ui.add(egui::TextEdit::singleline(&mut name).desired_width(150.0)).changed() {
                    apply_patch(
                        tab,
                        layer,
                        &sel,
                        "name",
                        ShapePatch { name: Some(name.clone()), ..Default::default() },
                    );
                }
            });
        }
        let mut op = first.opacity * 100.0;
        widgets::row(ui, tr("Opaklık"), |ui| {
            if ui
                .add(egui::Slider::new(&mut op, 0.0..=100.0).suffix("%").fixed_decimals(0))
                .changed()
            {
                apply_patch(
                    tab,
                    layer,
                    &sel,
                    "opacity",
                    ShapePatch { opacity: Some(op / 100.0), ..Default::default() },
                );
            }
        });

        // Dönüşüm: seçimin sınırları
        let (mut x, mut y, mut w, mut h) = (bounds.x0, bounds.y0, bounds.width(), bounds.height());
        let mut xform: Option<VectorCommand> = None;
        let shape_ids: Vec<String> = sel.iter().map(|s| s.to_string()).collect();
        widgets::row(ui, tr("Konum"), |ui| {
            let cx = ui.num(widgets::dv(&mut x).prefix("x ").speed(1.0)).changed();
            let cy = ui.num(widgets::dv(&mut y).prefix("y ").speed(1.0)).changed();
            if cx || cy {
                xform = Some(VectorCommand::TransformShapes {
                    shapes: shape_ids.clone(),
                    dx: x - bounds.x0,
                    dy: y - bounds.y0,
                    sx: 1.0,
                    sy: 1.0,
                    rotate: 0.0,
                    origin: None,
                });
            }
        });
        widgets::row(ui, tr("Boyut"), |ui| {
            let cw = ui.num(widgets::dv(&mut w).prefix("G ").range(0.1..=100_000.0)).changed();
            let ch = ui.num(widgets::dv(&mut h).prefix("Y ").range(0.1..=100_000.0)).changed();
            if (cw || ch) && bounds.width() > 1e-6 && bounds.height() > 1e-6 {
                xform = Some(VectorCommand::TransformShapes {
                    shapes: shape_ids.clone(),
                    dx: 0.0,
                    dy: 0.0,
                    sx: w / bounds.width(),
                    sy: h / bounds.height(),
                    rotate: 0.0,
                    origin: Some([bounds.x0, bounds.y0]),
                });
            }
        });
        let mut rot = 0.0f64;
        widgets::row(ui, tr("Döndür"), |ui| {
            if ui
                .num(widgets::dv(&mut rot).suffix("°").speed(1.0))
                .on_hover_text(tr("Sürükleyerek döndürün"))
                .changed()
            {
                xform = Some(VectorCommand::TransformShapes {
                    shapes: shape_ids.clone(),
                    dx: 0.0,
                    dy: 0.0,
                    sx: 1.0,
                    sy: 1.0,
                    rotate: rot,
                    origin: None,
                });
            }
        });
        if let Some(c) = xform {
            apply_vector(tab, layer, "xform", c);
        }

        // Dolgular
        ui.add_space(4.0);
        ui.label(RichText::new(tr("Dolgular")).family(theme::semibold()));
        let mut fills = first.fills.clone();
        let mut fills_changed = false;
        let mut remove: Option<usize> = None;
        for (i, f) in fills.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                fills_changed |= widgets::toggle(ui, &mut f.enabled, tr("Açık")).changed();
                fills_changed |= paint_ui(ui, &format!("vec-fill-{i}"), &mut f.paint, bounds);
                let mut o = f.opacity * 100.0;
                if ui
                    .num(widgets::dv(&mut o).range(0.0..=100.0).suffix("%"))
                    .on_hover_text(tr("Opaklık"))
                    .changed()
                {
                    f.opacity = o / 100.0;
                    fills_changed = true;
                }
                let eo = f.rule == FillRule::EvenOdd;
                if widgets::icon_toggle(ui, eo, icons::BOOL_EXCLUDE, tr("Çift-tek dolgu kuralı"))
                    .clicked()
                {
                    f.rule = if eo { FillRule::NonZero } else { FillRule::EvenOdd };
                    fills_changed = true;
                }
                if widgets::icon_small(ui, icons::DELETE, tr("Dolguyu kaldır")).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            fills.remove(i);
            fills_changed = true;
        }
        if ui.small_button(format!("{}  {}", icons::PLUS, tr("Dolgu ekle"))).clicked() {
            fills.push(FillStyle::solid(self.img.opts.vfill));
            fills_changed = true;
        }
        let Some(tab) = self.img.tab_mut() else { return };
        if fills_changed {
            apply_patch(
                tab,
                layer,
                &sel,
                "fills",
                ShapePatch { fills: Some(fills), ..Default::default() },
            );
        }

        // Çizgiler
        ui.add_space(4.0);
        ui.label(RichText::new(tr("Çizgiler")).family(theme::semibold()));
        let mut strokes = first.strokes.clone();
        let mut strokes_changed = false;
        let mut remove: Option<usize> = None;
        for (i, s) in strokes.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                strokes_changed |= widgets::toggle(ui, &mut s.enabled, tr("Açık")).changed();
                strokes_changed |= paint_ui(ui, &format!("vec-stroke-{i}"), &mut s.paint, bounds);
                strokes_changed |= ui
                    .num(widgets::dv(&mut s.width).range(0.0..=1000.0).suffix(" px").speed(0.2))
                    .on_hover_text(tr("Genişlik"))
                    .changed();
                if widgets::icon_small(ui, icons::DELETE, tr("Çizgiyi kaldır")).clicked() {
                    remove = Some(i);
                }
            });
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                egui::ComboBox::from_id_salt(format!("vec-cap-{i}"))
                    .width(80.0)
                    .selected_text(cap_label(s.cap))
                    .show_ui(ui, |ui| {
                        for c in [Cap::Butt, Cap::Round, Cap::Square] {
                            strokes_changed |=
                                ui.selectable_value(&mut s.cap, c, cap_label(c)).changed();
                        }
                    })
                    .response
                    .on_hover_text(tr("Uç"));
                egui::ComboBox::from_id_salt(format!("vec-join-{i}"))
                    .width(80.0)
                    .selected_text(join_label(s.join))
                    .show_ui(ui, |ui| {
                        for j in [Join::Miter, Join::Round, Join::Bevel] {
                            strokes_changed |=
                                ui.selectable_value(&mut s.join, j, join_label(j)).changed();
                        }
                    })
                    .response
                    .on_hover_text(tr("Köşe"));
                let di = dash_index(s);
                egui::ComboBox::from_id_salt(format!("vec-dash-{i}"))
                    .width(96.0)
                    .selected_text(DASHES.get(di).map(|d| tr(d.0)).unwrap_or(tr("Özel")))
                    .show_ui(ui, |ui| {
                        for (k, (label, pat)) in DASHES.iter().enumerate() {
                            if ui.selectable_label(di == k, tr(label)).clicked() {
                                let w = s.width.max(0.1);
                                s.dash = pat.iter().map(|v| v * w).collect();
                                if pat.iter().any(|v| *v < 0.1) {
                                    s.cap = Cap::Round;
                                }
                                strokes_changed = true;
                            }
                        }
                    })
                    .response
                    .on_hover_text(tr("Kesik deseni"));
            });
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.label(tr("Oklar"));
                for (salt, a) in [("s", &mut s.start_arrow), ("e", &mut s.end_arrow)] {
                    egui::ComboBox::from_id_salt(format!("vec-arrow-{salt}-{i}"))
                        .width(80.0)
                        .selected_text(arrow_label(*a))
                        .show_ui(ui, |ui| {
                            for k in Arrow::ALL {
                                strokes_changed |=
                                    ui.selectable_value(a, k, arrow_label(k)).changed();
                            }
                        })
                        .response
                        .on_hover_text(if salt == "s" {
                            tr("Başlangıç oku")
                        } else {
                            tr("Bitiş oku")
                        });
                }
            });
        }
        if let Some(i) = remove {
            strokes.remove(i);
            strokes_changed = true;
        }
        if ui.small_button(format!("{}  {}", icons::PLUS, tr("Çizgi ekle"))).clicked() {
            let o = &self.img.opts;
            strokes.push(StrokeStyle::solid(o.vstroke, o.vstroke_w as f64));
            strokes_changed = true;
        }
        let Some(tab) = self.img.tab_mut() else { return };
        if strokes_changed {
            apply_patch(
                tab,
                layer,
                &sel,
                "strokes",
                ShapePatch { strokes: Some(strokes), ..Default::default() },
            );
        }
    }

    /// Dışa aktar persona'sı: dilim listesi.
    pub(crate) fn slices_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.img.tab_mut() else { return };
        sanitize(tab);
        let mut cmds: Vec<ImageCommand> = Vec::new();
        let slices = tab.doc.slices.clone();
        if slices.is_empty() {
            ui.label(
                RichText::new(tr("Dilim yok: Dilim aracıyla tuvalde sürükleyin"))
                    .color(theme::text_dim()),
            );
        }
        for (i, s) in slices.iter().enumerate() {
            let on = tab.slice_sel == Some(i);
            let frame = egui::Frame::new()
                .fill(if on { theme::bg_2() } else { theme::bg_0() })
                .corner_radius(theme::RADIUS_S)
                .inner_margin(egui::Margin::same(4));
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut name = s.name.clone();
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(120.0));
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Dilim adı"))
                    });
                    if r.gained_focus() || r.clicked() {
                        tab.slice_sel = Some(i);
                    }
                    if r.lost_focus() && name.trim() != s.name && !name.trim().is_empty() {
                        cmds.push(ImageCommand::SetSlice {
                            slice: s.name.clone(),
                            patch: SlicePatch {
                                name: Some(name.trim().to_string()),
                                ..Default::default()
                            },
                        });
                    }
                    egui::ComboBox::from_id_salt(format!("slice-fmt-{i}"))
                        .width(64.0)
                        .selected_text(s.format.to_uppercase())
                        .show_ui(ui, |ui| {
                            for f in regina_image::SLICE_FORMATS {
                                if ui.selectable_label(s.format == f, f.to_uppercase()).clicked() {
                                    cmds.push(ImageCommand::SetSlice {
                                        slice: s.name.clone(),
                                        patch: SlicePatch {
                                            format: Some(f.to_string()),
                                            ..Default::default()
                                        },
                                    });
                                }
                            }
                        })
                        .response
                        .on_hover_text(tr("Biçim"));
                    if widgets::icon_small(ui, icons::DELETE, tr("Dilimi sil")).clicked() {
                        cmds.push(ImageCommand::DeleteSlice { slice: s.name.clone() });
                    }
                });
                ui.horizontal(|ui| {
                    let (mut x, mut y, mut w, mut h) = (s.x, s.y, s.w, s.h);
                    let mut ch = false;
                    ch |= ui.num(widgets::dv(&mut x).prefix("x ")).changed();
                    ch |= ui.num(widgets::dv(&mut y).prefix("y ")).changed();
                    ch |= ui.num(widgets::dv(&mut w).prefix("G ").range(1..=100_000)).changed();
                    ch |= ui.num(widgets::dv(&mut h).prefix("Y ").range(1..=100_000)).changed();
                    if ch {
                        let c = ImageCommand::SetSlice {
                            slice: s.name.clone(),
                            patch: SlicePatch {
                                x: Some(x),
                                y: Some(y),
                                w: Some(w),
                                h: Some(h),
                                ..Default::default()
                            },
                        };
                        let k = slice_key(i);
                        tab.history.apply_coalesced(&mut tab.doc, "Dilimi düzenle", k, |d| {
                            let _ = apply_cmd(d, &c);
                        });
                        tab.touch();
                    }
                });
                if !matches!(s.format.as_str(), "svg" | "pdf") {
                    ui.horizontal(|ui| {
                        for sc in [1.0f32, 1.5, 2.0, 3.0, 4.0] {
                            let has = s.scales.iter().any(|v| (v - sc).abs() < 1e-4);
                            let label = format!("@{sc}x");
                            if ui.add(egui::Button::selectable(has, label)).clicked() {
                                let mut scales: Vec<f32> = s
                                    .scales
                                    .iter()
                                    .copied()
                                    .filter(|v| (v - sc).abs() >= 1e-4)
                                    .collect();
                                if !has {
                                    scales.push(sc);
                                    scales.sort_by(|a, b| a.total_cmp(b));
                                }
                                if scales.is_empty() {
                                    scales.push(1.0);
                                }
                                cmds.push(ImageCommand::SetSlice {
                                    slice: s.name.clone(),
                                    patch: SlicePatch {
                                        scales: Some(scales),
                                        ..Default::default()
                                    },
                                });
                            }
                        }
                    });
                }
            });
            ui.add_space(2.0);
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(format!("{}  {}", icons::PLUS, tr("Katmandan dilim")))
                .on_hover_text(tr("Etkin katmanın içerik sınırlarından"))
                .clicked()
            {
                cmds.push(ImageCommand::AddSlice {
                    name: tab
                        .doc
                        .active_layer()
                        .map(|l| l.name.clone())
                        .filter(|n| !tab.doc.slices.iter().any(|s| s.name == *n)),
                    x: 0,
                    y: 0,
                    w: 0,
                    h: 0,
                    layer: Some("active".into()),
                    scales: Some(vec![1.0, 2.0]),
                    format: None,
                });
            }
            if ui.button(format!("{}  {}", icons::PLUS, tr("Bütün tuval"))).clicked() {
                let (w, h) = (tab.doc.width as i32, tab.doc.height as i32);
                cmds.push(ImageCommand::AddSlice {
                    name: None,
                    x: 0,
                    y: 0,
                    w,
                    h,
                    layer: None,
                    scales: Some(vec![1.0, 2.0]),
                    format: None,
                });
            }
        });
        let export = ui
            .add_enabled(
                !slices.is_empty(),
                egui::Button::new(format!("{}  {}", icons::EXPORT, tr("Dilimleri dışa aktar…"))),
            )
            .clicked();
        if !cmds.is_empty() {
            let _ = self.image_run(cmds);
        }
        if export {
            self.export_slices_dialog();
        }
    }
}

fn slice_key(i: usize) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("slice", i).hash(&mut h);
    h.finish()
}

fn kind_icon(s: &Shape) -> &'static str {
    use regina_image::vector::Geometry as G;
    match s.geometry {
        G::Rect { .. } => icons::RECTANGLE,
        G::Ellipse { .. } => icons::ELLIPSE,
        G::Polygon { .. } => icons::POLYGON,
        G::Star { .. } => icons::STAR,
        G::Line { .. } => icons::LINE,
        G::Path { .. } => icons::TOOL_NODE,
    }
}
