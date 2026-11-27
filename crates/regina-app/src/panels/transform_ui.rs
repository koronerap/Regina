//! Özellikler paneli: Dönüşüm ve Kırpma (kadraj) bölümleri.

use super::canvas_tools::{AlignHow, set_anchor_keep_visual};
use super::inspector::{anim_f32_ex, anim_vec2, drag_num, key_menu, value_menu_vec2};
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use crate::widgets::UiExt;
use crate::widgets::{color_edit, icon_small, keyframe_button, row, section};
use egui::{RichText, Ui};
use regina_core::*;
use regina_engine::eval;

/// Bölümlerin istediği, panel çizildikten sonra yapılacak işler.
pub enum TransformAction {
    Align(AlignHow),
    CropMode,
}

/// Kırpma için en-boy ön ayarları: (etiket, oran; `None` = serbest, 0 = orijinal, -1 = tuval).
const ASPECTS: [(&str, f32); 9] = [
    ("Serbest", f32::NAN),
    ("Orijinal", 0.0),
    ("Tuval oranı", -1.0),
    ("1:1", 1.0),
    ("4:5", 0.8),
    ("9:16", 9.0 / 16.0),
    ("16:9", 16.0 / 9.0),
    ("4:3", 4.0 / 3.0),
    ("21:9", 21.0 / 9.0),
];

/// Kırpılmış alanın içerik pikseli cinsinden en-boy oranını `ratio`'ya getirir (merkez korunur).
pub fn apply_crop_aspect(crop: &mut Crop, local: Time, content: Vec2, ratio: f32) {
    if ratio.is_nan() {
        return;
    }
    if ratio == 0.0 {
        for e in crop.edges_mut() {
            e.set(local, 0.0);
        }
        return;
    }
    let c0 = crop.eval(local);
    let (cw, ch) = (content.x.max(1.0), content.y.max(1.0));
    let (vw, vh) = if cw / ch > ratio { (ch * ratio / cw, 1.0) } else { (1.0, cw / (ratio * ch)) };
    let cx = (c0.left + 1.0 - c0.right) * 0.5;
    let cy = (c0.top + 1.0 - c0.bottom) * 0.5;
    let l = (cx - vw * 0.5).clamp(0.0, 1.0 - vw);
    let t = (cy - vh * 0.5).clamp(0.0, 1.0 - vh);
    crop.left.set(local, l);
    crop.right.set(local, (1.0 - vw - l).max(0.0));
    crop.top.set(local, t);
    crop.bottom.set(local, (1.0 - vh - t).max(0.0));
}

/// Kırpılan alanı tuvale sığdırır (`fill = false`) veya tuvali doldurur: ölçek ve konum
/// ayarlanır, kırpılan alanın merkezi tuvalin merkezine gelir.
pub fn fit_crop_to_canvas(project: &Project, c: &mut Clip, local: Time, fill: bool) {
    let canvas = project.settings.size();
    let t = c.start + local;
    let Some((_, content)) = eval::clip_bounds(project, c, t) else { return };
    let px = match &c.source {
        ClipSource::Media { .. } => eval::fit_scale(c.fit, content, canvas),
        _ => Vec2::ONE,
    };
    let cr = c.crop.eval(local);
    let vis = cr.visible() * content * px;
    if vis.x < 1e-3 || vis.y < 1e-3 {
        return;
    }
    let sx = canvas.x / vis.x;
    let sy = canvas.y / vis.y;
    let s = if fill { sx.max(sy) } else { sx.min(sy) };
    c.transform.scale.set(local, Vec2::splat(s));
    // Kırpılan alanın merkezini tuval merkezine taşı (döndürme hesaba katılır)
    let cc = Vec2::new((cr.left + 1.0 - cr.right) * 0.5, (cr.top + 1.0 - cr.bottom) * 0.5);
    let off = (cc - c.transform.anchor) * content * px * s;
    let rot = c.transform.rotation.eval(local).to_radians();
    let (sn, cs) = rot.sin_cos();
    let rotated = Vec2::new(off.x * cs - off.y * sn, off.x * sn + off.y * cs);
    c.transform.set_pos(local, -rotated);
}

/// Ölçek satırı: oran kilitliyken tek alan, değilse genişlik / yükseklik.
fn scale_row(ui: &mut Ui, c: &mut Clip, local: Time, tol: Time, nav: &mut Option<Time>) {
    row(ui, tr("Ölçek"), |ui| {
        let a = &mut c.transform.scale;
        let linked = &mut c.transform.scale_linked;
        if crate::widgets::modified_dot(ui, a.is_animated() || a.value != Vec2::ONE) {
            *a = Animatable::constant(Vec2::ONE);
        }
        let key = a.key_near(local, tol);
        if keyframe_button(ui, a.is_animated(), key.is_some()).clicked() {
            if ui.input(|i| i.modifiers.alt) || !a.is_animated() {
                a.toggle_animation(local);
            } else if let Some(i) = key {
                a.remove_key(i);
            } else {
                let v = a.eval(local);
                a.set_key(local, v);
            }
        }
        let cur = a.eval(local) * 100.0;
        let mut v = cur;
        let resp = if *linked {
            let mut s = v.x;
            let r =
                ui.num(drag_num(ui, &mut s, 0.5).range(1.0..=2000.0).suffix(" %").max_decimals(1));
            if r.changed() {
                v = if cur.x.abs() > 1e-4 { cur * (s / cur.x) } else { Vec2::splat(s) };
            }
            r
        } else {
            let rx = ui
                .num(
                    drag_num(ui, &mut v.x, 0.5)
                        .range(1.0..=2000.0)
                        .prefix(format!("{} ", tr("G")))
                        .suffix(" %")
                        .max_decimals(1),
                )
                .on_hover_text(tr("Genişlik"));
            ui.num(
                drag_num(ui, &mut v.y, 0.5)
                    .range(1.0..=2000.0)
                    .prefix(format!("{} ", tr("Y")))
                    .suffix(" %")
                    .max_decimals(1),
            )
            .on_hover_text(tr("Yükseklik"));
            rx
        };
        if v != cur {
            a.set(local, (v / 100.0).clamp(Vec2::splat(0.01), Vec2::splat(20.0)));
        }
        value_menu_vec2(&resp, a, local, Some(Vec2::ONE));
        let (icon, tip) = if *linked {
            (icons::LINKED, tr("Oranı koru (açık): genişlik ve yükseklik birlikte değişir"))
        } else {
            (icons::UNLINKED, tr("Oranı koru (kapalı): genişlik ve yükseklik ayrı"))
        };
        if icon_small(ui, icon, tip).clicked() {
            *linked = !*linked;
        }
        let (prev, next) = (a.prev_key_before(local), a.next_key_after(local));
        let animated = a.is_animated();
        key_menu(ui, animated, prev, next, nav, key.map(|i| &mut a.keys[i].interp), "scale");
    });
}

/// 3×3 hızlı bağlantı noktası seçici.
fn anchor_picker(ui: &mut Ui, cur: Vec2) -> Option<Vec2> {
    let mut out = None;
    let size = egui::vec2(36.0, 36.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_stroke(
        rect.shrink(3.0),
        2,
        egui::Stroke::new(1.0, theme::bg_3()),
        egui::StrokeKind::Inside,
    );
    for (iy, y) in [0.0f32, 0.5, 1.0].into_iter().enumerate() {
        for (ix, x) in [0.0f32, 0.5, 1.0].into_iter().enumerate() {
            let c = rect.min + egui::vec2(6.0 + x * 24.0, 6.0 + y * 24.0);
            let r = egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0));
            let id = ui.scope_id().with(("anchor-pick", ix, iy));
            let resp = ui.interact(r, id, egui::Sense::click());
            let on = (cur.x - x).abs() < 1e-3 && (cur.y - y).abs() < 1e-3;
            let col = if on {
                theme::accent()
            } else if resp.hovered() {
                theme::text()
            } else {
                theme::text_dim()
            };
            p.circle_filled(c, if on { 4.0 } else { 3.0 }, col);
            let name = format!("{} {:.0}% {:.0}%", tr("Bağlantı noktası"), x * 100.0, y * 100.0);
            if resp.on_hover_text(&name).accessible_name(&name).clicked() {
                out = Some(Vec2::new(x, y));
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn transform_section(
    ui: &mut Ui,
    c: &mut Clip,
    local: Time,
    tol: Time,
    nav: &mut Option<Time>,
    project: &Project,
    selected: usize,
    actions: &mut Vec<TransformAction>,
) {
    let t = c.start + local;
    section(ui, tr("Dönüşüm"), true, |ui| {
        // Konum (boyutlar ayrıysa X ve Y ayrı izler)
        let mut toggle_sep = false;
        if let Some([px, py]) = &mut c.transform.position_xy {
            anim_f32_ex(
                ui,
                tr("Konum X"),
                px,
                local,
                tol,
                -100_000.0..=100_000.0,
                1.0,
                "",
                1.0,
                nav,
                Some(0.0),
            );
            anim_f32_ex(
                ui,
                tr("Konum Y"),
                py,
                local,
                tol,
                -100_000.0..=100_000.0,
                1.0,
                "",
                1.0,
                nav,
                Some(0.0),
            );
            if ui
                .small_button(tr("Boyutları birleştir"))
                .on_hover_text(tr("X ve Y izlerini tek konum izine birleştirir"))
                .clicked()
            {
                toggle_sep = true;
            }
        } else {
            row(ui, tr("Konum"), |ui| {
                let a = &mut c.transform.position;
                if crate::widgets::modified_dot(ui, a.is_animated() || a.value != Vec2::ZERO) {
                    *a = Animatable::constant(Vec2::ZERO);
                }
                let key = a.key_near(local, tol);
                if keyframe_button(ui, a.is_animated(), key.is_some()).clicked() {
                    if ui.input(|i| i.modifiers.alt) || !a.is_animated() {
                        a.toggle_animation(local);
                    } else if let Some(i) = key {
                        a.remove_key(i);
                    } else {
                        let v = a.eval(local);
                        a.set_key(local, v);
                    }
                }
                let mut v = a.eval(local);
                let rx = ui.num(drag_num(ui, &mut v.x, 1.0).prefix("X ").max_decimals(1));
                let ry = ui.num(drag_num(ui, &mut v.y, 1.0).prefix("Y ").max_decimals(1));
                if rx.changed() || ry.changed() {
                    a.set(local, v);
                }
                value_menu_vec2(&rx, a, local, Some(Vec2::ZERO));
                value_menu_vec2(&ry, a, local, Some(Vec2::ZERO));
                let (prev, next) = (a.prev_key_before(local), a.next_key_after(local));
                let animated = a.is_animated();
                key_menu(ui, animated, prev, next, nav, key.map(|i| &mut a.keys[i].interp), "pos");
                rx.context_menu(|ui| {
                    if ui.button(tr("Boyutları ayır (X / Y ayrı keyframe)")).clicked() {
                        toggle_sep = true;
                        ui.close();
                    }
                });
                if ui.available_width() >= 26.0
                    && crate::widgets::icon_small(
                        ui,
                        crate::icons::SPLIT_DIMENSIONS,
                        tr("Boyutları ayır (X / Y ayrı keyframe)"),
                    )
                    .clicked()
                {
                    toggle_sep = true;
                }
            });
        }
        if toggle_sep {
            let on = c.transform.position_xy.is_none();
            c.transform.set_separate(on);
        }
        scale_row(ui, c, local, tol, nav);
        anim_f32_ex(
            ui,
            tr("Döndürme"),
            &mut c.transform.rotation,
            local,
            tol,
            -3600.0..=3600.0,
            0.5,
            "°",
            1.0,
            nav,
            Some(0.0),
        );
        anim_vec2(ui, tr("Eğme"), &mut c.transform.skew, local, tol, 1.0, nav, "skew");
        // Bağlantı noktası
        row(ui, tr("Bağlantı noktası"), |ui| {
            let mut v = c.transform.anchor * 100.0;
            let rx =
                ui.num(drag_num(ui, &mut v.x, 0.5).range(-200.0..=300.0).prefix("X ").suffix(" %"));
            let ry =
                ui.num(drag_num(ui, &mut v.y, 0.5).range(-200.0..=300.0).prefix("Y ").suffix(" %"));
            let mut new = None;
            if rx.changed() || ry.changed() {
                new = Some(v / 100.0);
            }
            if let Some(p) = anchor_picker(ui, c.transform.anchor) {
                new = Some(p);
            }
            if let Some(n) = new {
                set_anchor_keep_visual(project, c, n, t);
            }
        });
        row(ui, tr("Sığdırma"), |ui| {
            egui::ComboBox::from_id_salt("fit").selected_text(tr(c.fit.label())).show_ui(
                ui,
                |ui| {
                    for f in FitMode::ALL {
                        ui.selectable_value(&mut c.fit, f, tr(f.label()));
                    }
                },
            );
        });
        row(ui, tr("Çevir"), |ui| {
            ui.toggle_value(&mut c.transform.flip_h, RichText::new(icons::FLIP_H).size(15.0))
                .on_hover_text(tr("Yatay çevir"))
                .accessible_name(tr("Yatay çevir"));
            ui.toggle_value(&mut c.transform.flip_v, RichText::new(icons::FLIP_V).size(15.0))
                .on_hover_text(tr("Dikey çevir"))
                .accessible_name(tr("Dikey çevir"));
        });
        // Hizalama
        row(ui, tr("Hizala"), |ui| {
            let base = if selected > 1 { tr("seçime") } else { tr("tuvale") };
            for (icon, how, name) in [
                (icons::ALIGN_LEFT, AlignHow::Left, "Sola"),
                (icons::ALIGN_CENTER_H, AlignHow::CenterH, "Yatay ortaya"),
                (icons::ALIGN_RIGHT, AlignHow::Right, "Sağa"),
                (icons::ALIGN_TOP, AlignHow::Top, "Üste"),
                (icons::ALIGN_CENTER_V, AlignHow::CenterV, "Dikey ortaya"),
                (icons::ALIGN_BOTTOM, AlignHow::Bottom, "Alta"),
            ] {
                let tip = format!("{} {}", tr(name), base);
                if icon_small(ui, icon, &tip).clicked() {
                    actions.push(TransformAction::Align(how));
                }
            }
            if selected >= 3 {
                if icon_small(ui, icons::DISTRIBUTE_H, tr("Yatayda eşit dağıt")).clicked() {
                    actions.push(TransformAction::Align(AlignHow::DistributeH));
                }
                if icon_small(ui, icons::DISTRIBUTE_V, tr("Dikeyde eşit dağıt")).clicked() {
                    actions.push(TransformAction::Align(AlignHow::DistributeV));
                }
            }
        });
        // Ebeveyn
        let candidates: Vec<(ClipId, String)> = project
            .sequence
            .video_tracks
            .iter()
            .flat_map(|tr| tr.clips.iter())
            .filter(|o| o.id != c.id && o.is_visual())
            .filter(|o| !is_descendant(project, o.id, c.id))
            .map(|o| (o.id, o.name.clone()))
            .collect();
        row(ui, tr("Ebeveyn"), |ui| {
            let current = c
                .transform
                .parent
                .and_then(|p| candidates.iter().find(|(id, _)| *id == p))
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| tr("Yok").to_string());
            egui::ComboBox::from_id_salt("parent")
                .selected_text(current)
                .width(150.0)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(c.transform.parent.is_none(), tr("Yok")).clicked() {
                        c.transform.parent = None;
                    }
                    for (id, name) in &candidates {
                        if ui.selectable_label(c.transform.parent == Some(*id), name).clicked() {
                            c.transform.parent = Some(*id);
                        }
                    }
                })
                .response
                .on_hover_text(tr("Bu klip ebeveyninin konum, döndürme ve ölçeğini izler"))
                .accessible_name(tr("Ebeveyn"));
        });
        // Köşe sabitleme
        let mut pin = c.transform.corner_pin.is_some();
        if ui
            .checkbox(&mut pin, tr("Köşe sabitleme (perspektif)"))
            .on_hover_text(tr("Dört köşeyi önizlemede sürükleyerek perspektif verin"))
            .changed()
        {
            c.transform.corner_pin = pin.then(CornerPin::default);
        }
        if let Some(cp) = &mut c.transform.corner_pin {
            for (i, name) in ["Sol üst", "Sağ üst", "Sağ alt", "Sol alt"].iter().enumerate() {
                anim_vec2(
                    ui,
                    tr(name),
                    &mut cp.corners[i],
                    local,
                    tol,
                    100.0,
                    nav,
                    &format!("pin{i}"),
                );
            }
        }
        ui.horizontal(|ui| {
            if ui.button(tr("Sıfırla")).clicked() {
                let parent = c.transform.parent;
                c.transform = Transform { parent, ..Transform::default() };
            }
            if ui.button(tr("Ortala")).clicked() {
                c.transform.position = Animatable::constant(Vec2::ZERO);
            }
        });
    });
}

/// `id` klibi `ancestor_of`'un ebeveyn zincirinde mi (döngü önleme)?
fn is_descendant(project: &Project, id: ClipId, ancestor_of: ClipId) -> bool {
    let mut cur = project.sequence.clip(id).and_then(|c| c.transform.parent);
    let mut n = 0;
    while let Some(p) = cur {
        if p == ancestor_of {
            return true;
        }
        n += 1;
        if n > 16 {
            break;
        }
        cur = project.sequence.clip(p).and_then(|c| c.transform.parent);
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub fn crop_section(
    ui: &mut Ui,
    c: &mut Clip,
    local: Time,
    tol: Time,
    nav: &mut Option<Time>,
    project: &Project,
    cropping: bool,
    actions: &mut Vec<TransformAction>,
) {
    let t = c.start + local;
    let content = eval::clip_bounds(project, c, t).map(|b| b.1).unwrap_or(project.settings.size());
    let open = !c.crop.is_none() || cropping;
    section(ui, tr("Kırpma (kadraj)"), open, |ui| {
        let px_id = egui::Id::unique("crop-unit-px");
        let mut px = ui.data(|d| d.get_temp::<bool>(px_id)).unwrap_or(false);
        ui.horizontal(|ui| {
            if ui
                .selectable_label(cropping, icons::label(icons::CROP, tr("Önizlemede kırp")))
                .on_hover_text(tr(
                    "Kırpma kipi (Shift+C): kenarları sürükleyin, içini sürükleyerek kaydırın",
                ))
                .clicked()
            {
                actions.push(TransformAction::CropMode);
            }
            ui.separator();
            ui.selectable_value(&mut px, false, "%");
            ui.selectable_value(&mut px, true, "px");
        });
        ui.data_mut(|d| d.insert_temp(px_id, px));
        let edges =
            [("Sol", content.x), ("Sağ", content.x), ("Üst", content.y), ("Alt", content.y)];
        for (e, (name, dim)) in c.crop.edges_mut().into_iter().zip(edges) {
            let (mul, suffix, speed) = if px { (dim, " px", 1.0) } else { (100.0, " %", 0.2) };
            anim_f32_ex(
                ui,
                tr(name),
                e,
                local,
                tol,
                0.0..=0.95,
                speed,
                suffix,
                mul,
                nav,
                Some(0.0),
            );
        }
        row(ui, tr("Oran"), |ui| {
            egui::ComboBox::from_id_salt("crop-aspect")
                .selected_text(tr("Ön ayar seç…"))
                .width(140.0)
                .show_ui(ui, |ui| {
                    for (name, r) in ASPECTS {
                        if ui.selectable_label(false, tr(name)).clicked() {
                            let ratio = if r == -1.0 {
                                let s = project.settings.size();
                                s.x / s.y.max(1.0)
                            } else {
                                r
                            };
                            apply_crop_aspect(&mut c.crop, local, content, ratio);
                        }
                    }
                })
                .response
                .accessible_name(tr("Kırpma oranı"));
        });
        row(ui, tr("Biçim"), |ui| {
            ui.checkbox(&mut c.crop.ellipse, tr("Elips / daire"));
            if ui.button(tr("Daire")).on_hover_text(tr("1:1 kırp ve elips yap")).clicked() {
                apply_crop_aspect(&mut c.crop, local, content, 1.0);
                c.crop.ellipse = true;
            }
        });
        row(ui, tr("Köşe"), |ui| {
            let mut r = c.crop.radius * 100.0;
            if ui.num(drag_num(ui, &mut r, 0.5).range(0.0..=100.0).suffix(" %")).changed() {
                c.crop.radius = r / 100.0;
            }
        });
        row(ui, tr("Yumuşatma"), |ui| {
            let mut f = c.crop.feather * 100.0;
            if ui.num(drag_num(ui, &mut f, 0.5).range(0.0..=100.0).suffix(" %")).changed() {
                c.crop.feather = f / 100.0;
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button(tr("Tuvale sığdır"))
                .on_hover_text(tr("Kırpılan alanı tuvale sığdırır"))
                .clicked()
            {
                fit_crop_to_canvas(project, c, local, false);
            }
            if ui
                .button(tr("Tuvali doldur"))
                .on_hover_text(tr("Kırpılan alan tuvali doldurur"))
                .clicked()
            {
                fit_crop_to_canvas(project, c, local, true);
            }
            if ui.button(tr("Sıfırla")).clicked() {
                c.crop = Crop::default();
            }
        });
        // Kenarlık
        let mut has = c.border.is_some();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut has, tr("Kenarlık")).changed() {
                c.border = has.then(Border::default);
            }
            if let Some(b) = &mut c.border {
                color_edit(ui, &mut b.color);
                ui.num(drag_num(ui, &mut b.width, 0.2).range(0.0..=200.0).suffix(" px"));
                ui.checkbox(&mut b.outside, tr("Dışta"))
                    .on_hover_text(tr("Kenarlığı şeklin dışına çiz (varsayılan: içine)"));
            }
        });
    });
}
