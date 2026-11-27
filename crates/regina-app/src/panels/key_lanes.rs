//! Timeline keyframe şeritleri: seçili kliplerin animasyonlu özellikleri track'in altında
//! ayrı şeritlerde gösterilir. Tıkla / Shift+tıkla seçer, sürükleyerek zamanda kaydırır,
//! Alt+sürükleme seçimi ilk keyframe'e göre zamanda ölçekler, boş alanda dikdörtgen seçim.

use super::timeline::Row;
use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::theme;
use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use regina_core::keys::{self, KeyProp};
use regina_core::*;
use std::collections::HashMap;

/// Bir şeridin yüksekliği.
pub(crate) const LANE_H: f32 = 16.0;

/// Seçili keyframe: (klip, özellik, klip içi zaman).
pub(crate) type KeyEntry = (ClipId, KeyProp, Time);

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum LaneDrag {
    Move {
        base: Project,
        sel: Vec<KeyEntry>,
        /// Tutulan keyframe'in timeline zamanı.
        grab: Time,
        start_x: f32,
        /// Alt: zamanda ölçekle (ilk keyframe sabit).
        scale: bool,
        pivot: Time,
        /// Son uygulanan dönüşüm (bırakınca seçim güncellenir): (kayma, ölçek).
        last: (Time, f64),
    },
    Marquee {
        start: Pos2,
        base_sel: Vec<KeyEntry>,
    },
}

/// Şerit başlığı: efekt parametrelerinde "Efekt: parametre".
pub(crate) fn lane_label(c: &Clip, p: &KeyProp) -> String {
    if let KeyProp::Effect(id, k) = p {
        let e = c.effects.iter().find(|e| e.id == *id);
        let el = e.map(|e| tr(e.kind.label())).unwrap_or("");
        let pl = e
            .and_then(|e| e.kind.params().iter().find(|d| d.key == k.as_str()))
            .map(|d| tr(d.label).to_string())
            .unwrap_or_else(|| k.clone());
        return format!("{el}: {pl}");
    }
    tr(p.label()).to_string()
}

fn map_time(t: Time, pivot: Time, dt: Time, f: f64) -> Time {
    if (f - 1.0).abs() > 1e-9 { pivot + (t - pivot).mul_f64(f) } else { t + dt }
}

impl ReginaApp {
    /// Bu karede gösterilecek şeritleri hesaplar (track → etiketler).
    pub(crate) fn compute_key_lanes(&mut self) {
        self.tl.lane_labels.clear();
        if !self.tl.key_lanes {
            self.tl.key_sel.clear();
            return;
        }
        let seq = &self.ed.project.sequence;
        // Seçimde olmayan kliplerin keyframe seçimi atılır
        let sel = self.ed.selection.clone();
        self.tl.key_sel.retain(|k| sel.contains(&k.0));
        for tr in seq.tracks() {
            let mut labels: Vec<String> = Vec::new();
            for c in tr.clips.iter().filter(|c| sel.contains(&c.id)) {
                for p in keys::animated_props(c) {
                    let l = lane_label(c, &p);
                    if !labels.contains(&l) {
                        labels.push(l);
                    }
                }
            }
            if !labels.is_empty() {
                self.tl.lane_labels.insert(tr.id, labels);
            }
        }
    }

    /// Track başına şerit alanı yüksekliği.
    pub(crate) fn lane_extra(&self) -> HashMap<TrackId, f32> {
        self.tl.lane_labels.iter().map(|(id, l)| (*id, l.len() as f32 * LANE_H + 4.0)).collect()
    }

    /// İşaretçi bir şerit alanında mı: (satır, şerit).
    pub(crate) fn lane_hit(&self, pos: Pos2, lanes: &Rect, rows: &[Row]) -> Option<(usize, usize)> {
        if !lanes.contains(pos) {
            return None;
        }
        for (ri, r) in rows.iter().enumerate() {
            let top = r.top + r.height;
            if r.extra > 0.0 && pos.y >= top && pos.y < top + r.extra {
                let li = ((pos.y - top - 2.0) / LANE_H).floor().max(0.0) as usize;
                let tid = self.ed.project.sequence.tracks_of(r.kind)[r.index].id;
                let n = self.tl.lane_labels.get(&tid).map(|l| l.len()).unwrap_or(0);
                return Some((ri, li.min(n.saturating_sub(1))));
            }
        }
        None
    }

    /// İşaretçinin altındaki keyframe.
    fn lane_key_at(&self, pos: Pos2, lanes: &Rect, rows: &[Row]) -> Option<KeyEntry> {
        let (ri, li) = self.lane_hit(pos, lanes, rows)?;
        let r = rows[ri];
        let tr = &self.ed.project.sequence.tracks_of(r.kind)[r.index];
        let label = self.tl.lane_labels.get(&tr.id)?.get(li)?;
        let mut best: Option<(f32, KeyEntry)> = None;
        for c in tr.clips.iter().filter(|c| self.ed.is_selected(c.id)) {
            for (p, a) in keys::anims(c) {
                if !a.is_animated() || lane_label(c, &p) != *label {
                    continue;
                }
                for t in a.times() {
                    let d = (self.tl_x(c.start + t, lanes) - pos.x).abs();
                    if d < 6.0 && best.as_ref().is_none_or(|b| d < b.0) {
                        best = Some((d, (c.id, p.clone(), t)));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    fn tl_x(&self, t: Time, lanes: &Rect) -> f32 {
        lanes.left() + ((t.as_seconds() - self.tl.scroll_secs) as f32) * self.tl.px_per_sec
    }

    /// Şeritleri çizer (`header`: başlık sütunundaki şerit adları).
    pub(crate) fn draw_key_lanes(&self, ui: &Ui, lanes: &Rect, header: &Rect, rows: &[Row]) {
        if self.tl.lane_labels.is_empty() {
            return;
        }
        let lp = ui.painter_at(*lanes);
        let hp = ui.painter_at(*header);
        let seq = &self.ed.project.sequence;
        for r in rows.iter().filter(|r| r.extra > 0.0) {
            let tr = &seq.tracks_of(r.kind)[r.index];
            let Some(labels) = self.tl.lane_labels.get(&tr.id) else { continue };
            let top = r.top + r.height;
            let area = Rect::from_min_size(pos2(lanes.left(), top), vec2(lanes.width(), r.extra));
            if area.bottom() < lanes.top() || area.top() > lanes.bottom() {
                continue;
            }
            lp.rect_filled(area, 0, theme::mix(theme::bg_0(), theme::bg_1(), 0.7));
            let harea =
                Rect::from_min_size(pos2(header.left(), top), vec2(header.width(), r.extra));
            hp.rect_filled(harea, 0, theme::mix(theme::bg_1(), theme::bg_0(), 0.4));
            for (li, label) in labels.iter().enumerate() {
                let y = top + 2.0 + li as f32 * LANE_H + LANE_H * 0.5;
                lp.hline(
                    lanes.left()..=lanes.right(),
                    y + LANE_H * 0.5,
                    Stroke::new(1.0, theme::bg_1()),
                );
                hp.with_clip_rect(harea).text(
                    pos2(header.left() + 14.0, y),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(10.5),
                    theme::text_dim(),
                );
            }
            for c in tr.clips.iter().filter(|c| self.ed.is_selected(c.id)) {
                let x0 = self.tl_x(c.start, lanes);
                let x1 = self.tl_x(c.end(), lanes);
                lp.rect_filled(
                    Rect::from_min_max(pos2(x0, area.top() + 1.0), pos2(x1, area.bottom() - 1.0)),
                    2,
                    theme::accent().gamma_multiply(0.08),
                );
                for (p, a) in keys::anims(c) {
                    if !a.is_animated() {
                        continue;
                    }
                    let label = lane_label(c, &p);
                    let Some(li) = labels.iter().position(|l| *l == label) else { continue };
                    let y = top + 2.0 + li as f32 * LANE_H + LANE_H * 0.5;
                    let infos = a.key_infos();
                    // Keyframe'ler arası bağlantı çizgisi
                    if infos.len() > 1 {
                        let xa = self.tl_x(c.start + infos[0].0, lanes);
                        let xb = self.tl_x(c.start + infos[infos.len() - 1].0, lanes);
                        lp.line_segment(
                            [pos2(xa, y), pos2(xb, y)],
                            Stroke::new(1.0, theme::text_dim().gamma_multiply(0.5)),
                        );
                    }
                    for (t, interp, roving) in infos {
                        let x = self.tl_x(c.start + t, lanes);
                        if x < lanes.left() - 6.0 || x > lanes.right() + 6.0 {
                            continue;
                        }
                        let sel =
                            self.tl.key_sel.iter().any(|k| k.0 == c.id && k.1 == p && k.2 == t);
                        let fill = if sel { theme::accent() } else { theme::warning() };
                        let stroke = Stroke::new(1.0, Color32::BLACK);
                        let s = 4.5;
                        if roving {
                            lp.circle(pos2(x, y), 2.5, fill, stroke);
                            continue;
                        }
                        match interp {
                            Interp::Hold => {
                                lp.rect(
                                    Rect::from_center_size(pos2(x, y), vec2(s * 1.7, s * 1.7)),
                                    1,
                                    fill,
                                    stroke,
                                    StrokeKind::Middle,
                                );
                            }
                            Interp::Linear => {
                                lp.add(Shape::convex_polygon(
                                    vec![
                                        pos2(x, y - s),
                                        pos2(x + s, y),
                                        pos2(x, y + s),
                                        pos2(x - s, y),
                                    ],
                                    fill,
                                    stroke,
                                ));
                            }
                            _ => {
                                lp.circle(pos2(x, y), s, fill, stroke);
                            }
                        }
                    }
                }
            }
        }
        if let Some(LaneDrag::Marquee { start, .. }) = &self.tl.lane_drag {
            if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
                lp.rect(
                    Rect::from_two_pos(*start, p),
                    2,
                    theme::accent().gamma_multiply(0.15),
                    Stroke::new(1.0, theme::accent()),
                    StrokeKind::Inside,
                );
            }
        }
    }

    /// Şerit etkileşimi. İşaretçi bir şeritteyse `true` (timeline kendi işlemini atlar).
    pub(crate) fn key_lanes_interaction(
        &mut self,
        ui: &Ui,
        resp: &egui::Response,
        lanes: &Rect,
        rows: &[Row],
    ) {
        if self.tl.lane_labels.is_empty() {
            self.tl.lane_drag = None;
            return;
        }
        let mods = ui.input(|i| i.modifiers);
        let fd = self.ed.frame_duration();
        let tol = fd / 2;
        if resp.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
            if self.lane_hit(origin, lanes, rows).is_some() {
                match self.lane_key_at(origin, lanes, rows) {
                    Some(e) => {
                        if !self.tl.key_sel.contains(&e) {
                            if mods.shift || mods.command {
                                self.tl.key_sel.push(e.clone());
                            } else {
                                self.tl.key_sel = vec![e.clone()];
                            }
                        }
                        let seq = &self.ed.project.sequence;
                        let tl_time =
                            |k: &KeyEntry| seq.clip(k.0).map(|c| c.start + k.2).unwrap_or(k.2);
                        let grab = tl_time(&e);
                        let pivot = self.tl.key_sel.iter().map(tl_time).min().unwrap_or(grab);
                        self.tl.lane_drag = Some(LaneDrag::Move {
                            base: self.ed.project.clone(),
                            sel: self.tl.key_sel.clone(),
                            grab,
                            start_x: origin.x,
                            scale: mods.alt,
                            pivot,
                            last: (Time::ZERO, 1.0),
                        });
                    }
                    None => {
                        let base_sel = if mods.shift || mods.command {
                            self.tl.key_sel.clone()
                        } else {
                            Vec::new()
                        };
                        self.tl.lane_drag = Some(LaneDrag::Marquee { start: origin, base_sel });
                    }
                }
            }
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if let (true, Some(p), Some(drag)) = (resp.dragged(), pointer, self.tl.lane_drag.clone()) {
            match drag {
                LaneDrag::Move { base, sel, grab, start_x, scale, pivot, .. } => {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    let raw = Time::from_seconds(((p.x - start_x) / self.tl.px_per_sec) as f64);
                    let new_grab = self.ed.fps().snap_round(grab + raw);
                    let dt = new_grab - grab;
                    let f = if scale && (grab - pivot).is_positive() {
                        ((new_grab - pivot).0 as f64 / (grab - pivot).0 as f64).max(0.0)
                    } else {
                        1.0
                    };
                    let mut proj = base.clone();
                    let fps = self.ed.fps();
                    for cid in sel.iter().map(|k| k.0).collect::<std::collections::BTreeSet<_>>() {
                        let mine: Vec<keys::KeySel> =
                            sel.iter().filter(|k| k.0 == cid).map(|k| (k.1.clone(), k.2)).collect();
                        if let Some(c) = proj.sequence.clip_mut(cid) {
                            let (cs, dur) = (c.start, c.duration);
                            keys::retime_keys(c, &mine, tol, move |t| {
                                let nt = map_time(cs + t, pivot, dt, f) - cs;
                                fps.snap_round(nt).clamp_to(Time::ZERO, dur)
                            });
                        }
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                    if let Some(LaneDrag::Move { last, .. }) = &mut self.tl.lane_drag {
                        *last = (dt, f);
                    }
                    self.tl.drag_info = Some(if scale {
                        format!("× {:.2}", f)
                    } else {
                        let sign = if dt.0 < 0 { "−" } else { "+" };
                        format!("{sign}{}", regina_core::time::format_timecode(dt.abs(), fps))
                    });
                }
                LaneDrag::Marquee { start, base_sel } => {
                    let r = Rect::from_two_pos(start, p);
                    let mut sel = base_sel.clone();
                    let seq = &self.ed.project.sequence;
                    for row in rows.iter().filter(|r| r.extra > 0.0) {
                        let tr = &seq.tracks_of(row.kind)[row.index];
                        let Some(labels) = self.tl.lane_labels.get(&tr.id) else { continue };
                        let top = row.top + row.height;
                        for c in tr.clips.iter().filter(|c| self.ed.is_selected(c.id)) {
                            for (prop, a) in keys::anims(c) {
                                let label = lane_label(c, &prop);
                                let Some(li) = labels.iter().position(|l| *l == label) else {
                                    continue;
                                };
                                let y = top + 2.0 + li as f32 * LANE_H + LANE_H * 0.5;
                                for t in a.times() {
                                    let x = self.tl_x(c.start + t, lanes);
                                    let e = (c.id, prop.clone(), t);
                                    if r.contains(pos2(x, y)) && !sel.contains(&e) {
                                        sel.push(e);
                                    }
                                }
                            }
                        }
                    }
                    self.tl.key_sel = sel;
                }
            }
        }
        if resp.drag_stopped() {
            if let Some(d) = self.tl.lane_drag.take() {
                self.tl.drag_info = None;
                if let LaneDrag::Move { base, sel, pivot, last: (dt, f), .. } = d {
                    let seq = &base.sequence;
                    let fps = self.ed.fps();
                    self.tl.key_sel = sel
                        .into_iter()
                        .map(|(cid, p, t)| {
                            let (cs, dur) =
                                seq.clip(cid).map(|c| (c.start, c.duration)).unwrap_or_default();
                            let nt = fps
                                .snap_round(map_time(cs + t, pivot, dt, f) - cs)
                                .clamp_to(Time::ZERO, dur);
                            (cid, p, nt)
                        })
                        .collect();
                    self.ed.commit_from(&base, tr("Keyframe taşı"));
                }
            }
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                if self.lane_hit(p, lanes, rows).is_some() {
                    match self.lane_key_at(p, lanes, rows) {
                        Some(e) => {
                            if mods.shift || mods.command {
                                if let Some(i) = self.tl.key_sel.iter().position(|k| *k == e) {
                                    self.tl.key_sel.remove(i);
                                } else {
                                    self.tl.key_sel.push(e.clone());
                                }
                            } else {
                                self.tl.key_sel = vec![e.clone()];
                            }
                            if let Some(c) = self.ed.project.sequence.clip(e.0) {
                                let at = c.start + e.2;
                                self.seek(at, false);
                            }
                        }
                        None => {
                            if !(mods.shift || mods.command) {
                                self.tl.key_sel.clear();
                            }
                        }
                    }
                }
            }
        }
        if resp.secondary_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                if let Some(e) = self.lane_key_at(p, lanes, rows) {
                    if !self.tl.key_sel.contains(&e) {
                        self.tl.key_sel = vec![e];
                    }
                }
            }
        }
    }

    /// Şerit sağ tık menüsü.
    pub(crate) fn key_lane_menu(&mut self, ui: &mut Ui) {
        let n = self.tl.key_sel.len();
        if n == 0 {
            ui.label(egui::RichText::new(tr("Keyframe seçili değil")).color(theme::text_dim()));
            if self.clipboard_keys && ui.button(tr("Keyframe yapıştır")).clicked() {
                self.paste_keys();
                ui.close();
            }
            return;
        }
        ui.label(egui::RichText::new(crate::i18n::trf("{} keyframe", &[&n])).strong());
        ui.menu_button(tr("Eğri"), |ui| {
            for i in Interp::ALL {
                if ui.button(tr(i.label())).clicked() {
                    self.set_selected_key_flags(Some(i), None);
                    ui.close();
                }
            }
            ui.separator();
            ui.label(
                egui::RichText::new(tr("Hazır yumuşatmalar")).small().color(theme::text_dim()),
            );
            for (name, i) in Interp::PRESETS {
                if ui.button(tr(name)).clicked() {
                    self.set_selected_key_flags(Some(i), None);
                    ui.close();
                }
            }
        });
        let roving = self.selected_keys_roving();
        if ui.checkbox(&mut roving.clone(), tr("Gezici (eşit hız)")).clicked() {
            self.set_selected_key_flags(None, Some(!roving));
            ui.close();
        }
        if ui.button(tr("Zamanda ters çevir")).clicked() {
            self.reverse_selected_keys();
            ui.close();
        }
        ui.separator();
        if ui.button(tr("Kopyala")).clicked() {
            self.copy_keys();
            ui.close();
        }
        if self.clipboard_keys && ui.button(tr("Keyframe yapıştır")).clicked() {
            self.paste_keys();
            ui.close();
        }
        if ui.button(tr("Sil")).clicked() {
            self.delete_selected_keys();
            ui.close();
        }
    }

    fn selected_keys_roving(&self) -> bool {
        let seq = &self.ed.project.sequence;
        self.tl.key_sel.iter().any(|(cid, p, t)| {
            seq.clip(*cid).is_some_and(|c| {
                keys::anims(c)
                    .into_iter()
                    .any(|(q, a)| q == *p && a.key_infos().iter().any(|(kt, _, r)| kt == t && *r))
            })
        })
    }
}
