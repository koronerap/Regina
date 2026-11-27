//! Önizleme tuvali araçları: dönüşüm tutamaçları (iki eksenli ölçek, döndürme, bağlantı
//! noktası, köşe sabitleme), kırpma kipi, akıllı yapışma, cetvel ve kılavuzlar, hizalama ve
//! ok tuşlarıyla itme.
//!
//! Koordinatlar: "içerik" = klibin kendi alanı (katman px, `clip_bounds` boyutu), "tuval" =
//! proje pikseli, "ekran" = egui noktası. Tuval → ekran: `disp.min + c * fit`.

use crate::app::ReginaApp;
use crate::editor::key_of;
use crate::i18n::tr;
use crate::panels::preview::{CanvasDrag, CanvasDragKind};
use crate::theme;
use egui::{
    Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use regina_core::*;
use regina_engine::eval;
use regina_render::{Affine2, Vec2 as GVec2};

/// Hizalama ve dağıtma.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignHow {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
    DistributeH,
    DistributeV,
}

/// Bir klibin `t` anındaki tuval geometrisi.
pub struct Geo {
    pub m: Affine2,
    pub size: GVec2,
    pub crop: CropRect,
    pub local: Time,
}

impl Geo {
    pub fn lo_hi(&self) -> (GVec2, GVec2) {
        let lo = GVec2::new(self.crop.left * self.size.x, self.crop.top * self.size.y);
        let hi = GVec2::new(
            self.size.x * (1.0 - self.crop.right),
            self.size.y * (1.0 - self.crop.bottom),
        );
        (lo, hi)
    }

    /// Tutamacın içerik koordinatı: 0..3 köşe (sol üst, sağ üst, sağ alt, sol alt),
    /// 4..7 kenar ortası (üst, sağ, alt, sol). `full`: kırpılmamış alan.
    pub fn handle(&self, h: u8, full: bool) -> GVec2 {
        let (lo, hi) = if full { (GVec2::ZERO, self.size) } else { self.lo_hi() };
        let mid = (lo + hi) * 0.5;
        match h {
            0 => lo,
            1 => GVec2::new(hi.x, lo.y),
            2 => hi,
            3 => GVec2::new(lo.x, hi.y),
            4 => GVec2::new(mid.x, lo.y),
            5 => GVec2::new(hi.x, mid.y),
            6 => GVec2::new(mid.x, hi.y),
            _ => GVec2::new(lo.x, mid.y),
        }
    }

    pub fn opposite(h: u8) -> u8 {
        if h < 4 { (h + 2) % 4 } else { 4 + (h - 4 + 2) % 4 }
    }

    pub fn canvas(&self, u: GVec2) -> GVec2 {
        self.m.transform_point2(u)
    }

    pub fn to_content(&self, c: GVec2) -> GVec2 {
        self.m.inverse().transform_point2(c)
    }

    pub fn quad(&self, full: bool) -> [GVec2; 4] {
        [0u8, 1, 2, 3].map(|h| self.canvas(self.handle(h, full)))
    }

    /// Görünür alanın tuvaldeki eksen hizalı sınırları (min, max).
    pub fn aabb(&self) -> (GVec2, GVec2) {
        let q = self.quad(false);
        let mut lo = q[0];
        let mut hi = q[0];
        for p in &q[1..] {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        (lo, hi)
    }
}

pub fn geo(project: &Project, clip: &Clip, t: Time) -> Option<Geo> {
    if !clip.is_visual() {
        return None;
    }
    let (m, size) = eval::clip_bounds(project, clip, t)?;
    let local = (t - clip.start).clamp_to(Time::ZERO, clip.duration);
    Some(Geo { m, size, crop: clip.crop.eval(local), local })
}

/// Tuval uzayındaki bir farkı klibin konum uzayına (ebeveyn dönüşümü altında) çevirir.
pub fn to_position_space(project: &Project, clip: &Clip, t: Time, d: GVec2) -> GVec2 {
    let pm = eval::parent_matrix(&project.sequence, clip, t, project.settings.size());
    pm.matrix2.inverse() * d
}

fn shift_all(a: &mut Animatable<GVec2>, d: GVec2) {
    a.value += d;
    for k in &mut a.keys {
        k.value += d;
    }
}

/// Bağlantı noktasını görüntüyü yerinde tutarak değiştirir (konum telafi edilir).
pub fn set_anchor_keep_visual(project: &Project, clip: &mut Clip, new: GVec2, t: Time) {
    let Some(g) = geo(project, clip, t) else {
        clip.transform.anchor = new;
        return;
    };
    let old = clip.transform.anchor;
    let d_canvas = g.canvas(new * g.size) - g.canvas(old * g.size);
    let d = to_position_space(project, clip, t, d_canvas);
    shift_all(&mut clip.transform.position, d);
    clip.transform.anchor = new;
}

fn to_screen(disp: Rect, fit: f32, c: GVec2) -> Pos2 {
    pos2(disp.left() + c.x * fit, disp.top() + c.y * fit)
}

fn to_canvas(disp: Rect, fit: f32, p: Pos2) -> GVec2 {
    GVec2::new((p.x - disp.left()) / fit, (p.y - disp.top()) / fit)
}

/// Tutamaç yönüne göre yeniden boyutlandırma imleci.
fn resize_cursor(dir: egui::Vec2) -> CursorIcon {
    let a = dir.y.atan2(dir.x).to_degrees().rem_euclid(180.0);
    if !(22.5..157.5).contains(&a) {
        CursorIcon::ResizeHorizontal
    } else if (67.5..112.5).contains(&a) {
        CursorIcon::ResizeVertical
    } else if a < 90.0 {
        CursorIcon::ResizeNwSe
    } else {
        CursorIcon::ResizeNeSw
    }
}

/// En yakın yapışma hedefi: adaylardan birini hedeflerden birine taşıyan fark.
fn snap_axis(cands: [f32; 3], targets: &[f32], thr: f32) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32)> = None;
    for c in cands {
        for &t in targets {
            let d = t - c;
            if d.abs() <= thr && best.is_none_or(|(bd, _)| d.abs() < bd.abs()) {
                best = Some((d, t));
            }
        }
    }
    best
}

/// Kutucuklu küçük bilgi etiketi (sürükleme sırasında).
fn info_label(painter: &Painter, at: Pos2, text: String) {
    let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), Color32::WHITE);
    let r = Rect::from_min_size(at + vec2(14.0, 14.0), galley.size() + vec2(12.0, 6.0));
    painter.rect_filled(r, 4, Color32::from_black_alpha(200));
    painter.galley(r.min + vec2(6.0, 3.0), galley, Color32::WHITE);
}

impl ReginaApp {
    /// Seçili tek görsel klip ve geometrisi.
    fn selected_geo(&self) -> Option<(Clip, Geo)> {
        let t = self.ed.playhead;
        let c = self.ed.primary_clip()?;
        if !c.is_visual() || !c.contains(t) || self.ed.selection.len() != 1 {
            return None;
        }
        let g = geo(&self.ed.project, c, t)?;
        Some((c.clone(), g))
    }

    /// Yapışma çizgileri (tuval px): tuval kenarları / merkezi, güvenli alanlar, üçler kuralı,
    /// kılavuzlar ve diğer görünür kliplerin kenar / merkezleri.
    fn snap_lines(&self, exclude: ClipId) -> (Vec<f32>, Vec<f32>) {
        let s = self.ed.project.settings.size();
        let frac = [0.0, 0.5, 1.0, 0.05, 0.95, 0.1, 0.9, 1.0 / 3.0, 2.0 / 3.0];
        let mut xs: Vec<f32> = frac.iter().map(|f| f * s.x).collect();
        let mut ys: Vec<f32> = frac.iter().map(|f| f * s.y).collect();
        for g in &self.ed.project.guides {
            if g.vertical { xs.push(g.pos) } else { ys.push(g.pos) }
        }
        let t = self.ed.playhead;
        let seq = &self.ed.project.sequence;
        for track in &seq.video_tracks {
            if !seq.video_track_visible(track) {
                continue;
            }
            if let Some(c) = track.clip_at(t).filter(|c| c.id != exclude) {
                if let Some(g) = geo(&self.ed.project, c, t) {
                    let (lo, hi) = g.aabb();
                    xs.extend([lo.x, (lo.x + hi.x) * 0.5, hi.x]);
                    ys.extend([lo.y, (lo.y + hi.y) * 0.5, hi.y]);
                }
            }
        }
        (xs, ys)
    }

    /// Dönüşüm, kırpma ve köşe sabitleme tutamaçları. İşaretçi bir tutamacın veya klibin
    /// üzerindeyse `true` döner (tıklama seçimi değiştirmesin diye).
    pub(crate) fn transform_gizmo(
        &mut self,
        ui: &mut Ui,
        resp: &Response,
        painter: &Painter,
        disp: Rect,
        fit: f32,
    ) -> bool {
        let Some((clip, g)) = self.selected_geo() else {
            if self.crop_mode.is_some() && self.canvas_drag.is_none() {
                self.crop_mode = None;
            }
            return false;
        };
        if self.crop_mode.as_ref().is_some_and(|(id, _)| *id != clip.id) {
            self.crop_mode = None;
        }
        let cropping = self.crop_mode.as_ref().is_some_and(|(id, _)| *id == clip.id);
        let sc = |u: GVec2| to_screen(disp, fit, g.canvas(u));
        let accent = if cropping { theme::warning() } else { theme::accent() };
        let stroke = Stroke::new(1.5, accent);

        // --- Çizim ---
        let vq: Vec<Pos2> = (0..4u8).map(|h| sc(g.handle(h, false))).collect();
        if cropping {
            let fq: Vec<Pos2> = (0..4u8).map(|h| sc(g.handle(h, true))).collect();
            let shade = Color32::from_black_alpha(150);
            for i in 0..4 {
                let j = (i + 1) % 4;
                painter.add(Shape::convex_polygon(
                    vec![fq[i], fq[j], vq[j], vq[i]],
                    shade,
                    Stroke::NONE,
                ));
            }
            for i in 0..4 {
                painter.line_segment([fq[i], fq[(i + 1) % 4]], Stroke::new(1.0, theme::text_dim()));
            }
            // Üçler kuralı (kırpma çerçevesi içinde)
            let thin = Stroke::new(1.0, Color32::from_white_alpha(60));
            for k in [1.0 / 3.0, 2.0 / 3.0] {
                painter
                    .line_segment([vq[0] + (vq[1] - vq[0]) * k, vq[3] + (vq[2] - vq[3]) * k], thin);
                painter
                    .line_segment([vq[0] + (vq[3] - vq[0]) * k, vq[1] + (vq[2] - vq[1]) * k], thin);
            }
        }
        for i in 0..4 {
            painter.line_segment([vq[i], vq[(i + 1) % 4]], stroke);
        }
        let handles: Vec<Pos2> = (0..8u8).map(|h| sc(g.handle(h, false))).collect();
        for (i, p) in handles.iter().enumerate() {
            let s = if i < 4 { 9.0 } else { 7.0 };
            painter.rect(
                Rect::from_center_size(*p, vec2(s, s)),
                1,
                if cropping { theme::warning() } else { Color32::WHITE },
                stroke,
                StrokeKind::Inside,
            );
        }
        let center = sc((g.handle(0, false) + g.handle(2, false)) * 0.5);
        let anchor_s = sc(clip.transform.anchor * g.size);
        let top_mid = handles[4];
        let up = (top_mid - center).normalized();
        let rot_handle = top_mid + up * 22.0;
        if !cropping {
            painter.line_segment([top_mid, rot_handle], stroke);
            painter.circle(rot_handle, 5.5, Color32::WHITE, stroke);
            // Bağlantı noktası
            let a = Stroke::new(1.5, theme::warning());
            painter.circle_stroke(anchor_s, 5.0, a);
            painter.line_segment([anchor_s - vec2(9.0, 0.0), anchor_s + vec2(9.0, 0.0)], a);
            painter.line_segment([anchor_s - vec2(0.0, 9.0), anchor_s + vec2(0.0, 9.0)], a);
        }
        // Köşe sabitleme
        let pins: Option<[Pos2; 4]> = clip.transform.corner_pin.as_ref().map(|cp| {
            let pts = cp.eval(g.local);
            pts.map(|p| sc(p * g.size))
        });
        if let (Some(pq), false) = (pins, cropping) {
            let ps = Stroke::new(1.5, theme::success());
            for i in 0..4 {
                painter.line_segment([pq[i], pq[(i + 1) % 4]], ps);
                painter.circle(pq[i], 6.0, Color32::from_black_alpha(160), ps);
            }
        }
        // Hareket yolu (konum animasyonu)
        if !cropping && clip.transform.position.is_animated() {
            self.draw_motion_path(painter, &clip, disp, fit);
        }

        // --- Üzerine gelme ---
        let alt = ui.input(|i| i.modifiers.alt);
        let ctrl = ui.input(|i| i.modifiers.command);
        let pick = |p: Pos2| -> Option<CanvasDragKind> {
            if !cropping {
                if p.distance(rot_handle) < 9.0 {
                    return Some(CanvasDragKind::Rotate {
                        start_rot: clip.transform.rotation.eval(g.local),
                        center: anchor_s,
                        start_angle: (p - anchor_s).angle(),
                    });
                }
                if let Some(pq) = pins {
                    if let Some(i) = pq.iter().position(|c| c.distance(p) < 9.0) {
                        return Some(CanvasDragKind::Pin { corner: i as u8 });
                    }
                }
                if alt && p.distance(anchor_s) < 10.0 {
                    return Some(CanvasDragKind::Anchor);
                }
            }
            if let Some(h) = handles.iter().position(|c| c.distance(p) < 9.0) {
                let h = h as u8;
                return Some(if cropping || (ctrl && h >= 4) {
                    CanvasDragKind::CropEdge { handle: h }
                } else {
                    CanvasDragKind::Scale { handle: h }
                });
            }
            let vq4 = [vq[0], vq[1], vq[2], vq[3]];
            if super::preview::point_in_quad(p, &vq4) {
                return Some(if cropping {
                    CanvasDragKind::CropPan
                } else {
                    CanvasDragKind::Move { start_pos: clip.transform.pos(g.local) }
                });
            }
            None
        };
        let mut over = false;
        if let Some(p) = resp.hover_pos() {
            if self.canvas_drag.is_none() {
                if let Some(k) = pick(p) {
                    over = true;
                    let icon = match k {
                        CanvasDragKind::Rotate { .. } => CursorIcon::Alias,
                        CanvasDragKind::Scale { handle } | CanvasDragKind::CropEdge { handle } => {
                            resize_cursor(handles[handle as usize] - center)
                        }
                        CanvasDragKind::Anchor | CanvasDragKind::Pin { .. } => {
                            CursorIcon::Crosshair
                        }
                        _ => CursorIcon::Move,
                    };
                    ui.ctx().set_cursor_icon(icon);
                }
            }
        }

        // --- Sürükleme başlangıcı ---
        if resp.drag_started() && self.canvas_drag.is_none() {
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                if let Some(kind) = pick(origin) {
                    self.canvas_drag = Some(CanvasDrag { clip: clip.id, kind, origin });
                    self.canvas_drag_start = Some(clip.clone());
                }
            }
        }

        // --- Sürükleme ---
        let pointer = ui.input(|i| i.pointer.interact_pos());
        if let (true, Some(drag), Some(p), Some(start)) =
            (resp.dragged(), self.canvas_drag, pointer, self.canvas_drag_start.clone())
        {
            if drag.clip == clip.id {
                let mods = ui.input(|i| i.modifiers);
                self.gizmo_drag(drag, &start, p, mods, painter, disp, fit);
                over = true;
            }
        }
        over || self.canvas_drag.is_some()
    }

    #[allow(clippy::too_many_arguments)]
    fn gizmo_drag(
        &mut self,
        drag: CanvasDrag,
        start: &Clip,
        p: Pos2,
        mods: egui::Modifiers,
        painter: &Painter,
        disp: Rect,
        fit: f32,
    ) {
        let t = self.ed.playhead;
        let id = start.id;
        let Some(g) = geo(&self.ed.project, start, t) else { return };
        let local = g.local;
        let pc = to_canvas(disp, fit, p);
        match drag.kind {
            CanvasDragKind::Move { start_pos } => {
                let mut d = to_canvas(disp, fit, p) - to_canvas(disp, fit, drag.origin);
                if self.snap_preview && !mods.command {
                    let (lo, hi) = g.aabb();
                    let (xs, ys) = self.snap_lines(id);
                    let thr = 8.0 / fit;
                    let cx = [lo.x + d.x, (lo.x + hi.x) * 0.5 + d.x, hi.x + d.x];
                    let cy = [lo.y + d.y, (lo.y + hi.y) * 0.5 + d.y, hi.y + d.y];
                    let line = Stroke::new(1.0, theme::warning());
                    if let Some((dx, tx)) = snap_axis(cx, &xs, thr) {
                        d.x += dx;
                        let x = disp.left() + tx * fit;
                        painter.vline(x, disp.top()..=disp.bottom(), line);
                    }
                    if let Some((dy, ty)) = snap_axis(cy, &ys, thr) {
                        d.y += dy;
                        let y = disp.top() + ty * fit;
                        painter.hline(disp.left()..=disp.right(), y, line);
                    }
                }
                let dp = to_position_space(&self.ed.project, start, t, d);
                let np = start_pos + dp;
                info_label(painter, p, format!("X {:.0}  Y {:.0}", np.x, np.y));
                self.ed.apply_coalesced(tr("Konum"), key_of(id, "canvas-pos"), |pr| {
                    if let Some(c) = pr.sequence.clip_mut(id) {
                        c.transform.set_pos(local, np);
                    }
                });
            }
            CanvasDragKind::Scale { handle } => {
                let corner = handle < 4;
                let uh = g.handle(handle, false);
                let uf = if mods.alt {
                    start.transform.anchor * g.size
                } else {
                    g.handle(Geo::opposite(handle), false)
                };
                let du = uh - uf;
                let mf = g.canvas(uf);
                let w = g.m.matrix2.inverse() * (pc - mf);
                let s0 = start.transform.scale.eval(local);
                let linked = start.transform.scale_linked;
                let ratio_axis = |i: usize| {
                    let (num, den) = if i == 0 { (w.x, du.x) } else { (w.y, du.y) };
                    if den.abs() > 1e-4 { num / den } else { 1.0 }
                };
                let ratio = if corner {
                    if linked != mods.shift {
                        let k = w.dot(du) / du.length_squared().max(1e-6);
                        GVec2::splat(k)
                    } else {
                        GVec2::new(ratio_axis(0), ratio_axis(1))
                    }
                } else {
                    let axis = if handle == 4 || handle == 6 { 1 } else { 0 };
                    let r = ratio_axis(axis);
                    if linked {
                        GVec2::splat(r)
                    } else if axis == 0 {
                        GVec2::new(r, 1.0)
                    } else {
                        GVec2::new(1.0, r)
                    }
                };
                let mut s1 = (s0 * ratio).clamp(GVec2::splat(0.01), GVec2::splat(20.0));
                // Yuvarlak ölçeklere yapış (%25 / %50 / %100 / %200)
                if self.snap_preview && !mods.command && (s1.x - s1.y).abs() < 1e-4 {
                    for v in [0.25f32, 0.5, 1.0, 2.0] {
                        if (s1.x - v).abs() / v < 0.025 {
                            s1 = GVec2::splat(v);
                        }
                    }
                }
                // Sabit noktayı yerinde tut
                let mut probe = start.clone();
                probe.transform.scale.set(local, s1);
                let pos0 = start.transform.pos(local);
                let np = match geo(&self.ed.project, &probe, t) {
                    Some(g1) => {
                        pos0 + to_position_space(&self.ed.project, start, t, mf - g1.canvas(uf))
                    }
                    None => pos0,
                };
                let (lo, hi) = g.lo_hi();
                let px = (hi - lo) * s1 / s0.max(GVec2::splat(1e-6));
                let lin = g.m.matrix2;
                let shown = GVec2::new(
                    (lin * GVec2::new(px.x, 0.0)).length(),
                    (lin * GVec2::new(0.0, px.y)).length(),
                );
                info_label(
                    painter,
                    p,
                    format!(
                        "G {:.0} % × Y {:.0} %  ·  {:.0} × {:.0} px",
                        s1.x * 100.0,
                        s1.y * 100.0,
                        shown.x,
                        shown.y
                    ),
                );
                self.ed.apply_coalesced(tr("Ölçek"), key_of(id, "canvas-scale"), |pr| {
                    if let Some(c) = pr.sequence.clip_mut(id) {
                        c.transform.scale.set(local, s1);
                        c.transform.set_pos(local, np);
                    }
                });
            }
            CanvasDragKind::Rotate { start_rot, center, start_angle } => {
                let a = (p - center).angle();
                let mut r = start_rot + (a - start_angle).to_degrees();
                if mods.shift {
                    r = (r / 15.0).round() * 15.0;
                }
                info_label(painter, p, format!("{r:.1}°"));
                self.ed.apply_coalesced(tr("Döndürme"), key_of(id, "canvas-rot"), |pr| {
                    if let Some(c) = pr.sequence.clip_mut(id) {
                        c.transform.rotation.set(local, r);
                    }
                });
            }
            CanvasDragKind::Anchor => {
                let mut u = g.to_content(pc) / g.size.max(GVec2::ONE);
                for v in [&mut u.x, &mut u.y] {
                    for s in [0.0f32, 0.5, 1.0] {
                        if (*v - s).abs() < 0.03 {
                            *v = s;
                        }
                    }
                }
                let mut nc = start.clone();
                set_anchor_keep_visual(&self.ed.project, &mut nc, u, t);
                info_label(painter, p, format!("{:.0} % · {:.0} %", u.x * 100.0, u.y * 100.0));
                let tr_new = nc.transform.clone();
                self.ed.apply_coalesced(
                    tr("Bağlantı noktası"),
                    key_of(id, "canvas-anchor"),
                    |pr| {
                        if let Some(c) = pr.sequence.clip_mut(id) {
                            c.transform = tr_new.clone();
                        }
                    },
                );
            }
            CanvasDragKind::Pin { corner } => {
                let base = [GVec2::ZERO, GVec2::X, GVec2::ONE, GVec2::Y];
                let i = corner as usize;
                let off = g.to_content(pc) / g.size.max(GVec2::ONE) - base[i];
                self.ed.apply_coalesced(tr("Köşe sabitleme"), key_of(id, "canvas-pin"), |pr| {
                    if let Some(cp) =
                        pr.sequence.clip_mut(id).and_then(|c| c.transform.corner_pin.as_mut())
                    {
                        cp.corners[i].set(local, off);
                    }
                });
            }
            CanvasDragKind::CropEdge { handle } => {
                let mut u = g.to_content(pc) / g.size.max(GVec2::ONE);
                // Kenarlar kaynağın ortasına yapışır
                if self.snap_preview && !mods.command {
                    for v in [&mut u.x, &mut u.y] {
                        if (*v - 0.5).abs() < 0.015 {
                            *v = 0.5;
                        }
                    }
                }
                let c0 = start.crop.eval(local);
                let (mut l, mut r, mut tp, mut b) = (c0.left, c0.right, c0.top, c0.bottom);
                let min_vis = 0.02;
                let (left, right, top, bottom) = match handle {
                    0 => (true, false, true, false),
                    1 => (false, true, true, false),
                    2 => (false, true, false, true),
                    3 => (true, false, false, true),
                    4 => (false, false, true, false),
                    5 => (false, true, false, false),
                    6 => (false, false, false, true),
                    _ => (true, false, false, false),
                };
                if left {
                    l = u.x.clamp(0.0, 1.0 - r - min_vis);
                    if mods.alt {
                        r = l.min(1.0 - l - min_vis);
                    }
                }
                if right {
                    r = (1.0 - u.x).clamp(0.0, 1.0 - l - min_vis);
                    if mods.alt {
                        l = r.min(1.0 - r - min_vis);
                    }
                }
                if top {
                    tp = u.y.clamp(0.0, 1.0 - b - min_vis);
                    if mods.alt {
                        b = tp.min(1.0 - tp - min_vis);
                    }
                }
                if bottom {
                    b = (1.0 - u.y).clamp(0.0, 1.0 - tp - min_vis);
                    if mods.alt {
                        tp = b.min(1.0 - b - min_vis);
                    }
                }
                // Shift: başlangıçtaki en-boy oranını koru (yatay kenar esas alınır)
                if mods.shift {
                    let aspect0 = ((1.0 - c0.left - c0.right) * g.size.x)
                        / ((1.0 - c0.top - c0.bottom) * g.size.y).max(1e-3);
                    if left || right {
                        let vis_w = (1.0 - l - r) * g.size.x;
                        let vis_h = (vis_w / aspect0 / g.size.y).clamp(min_vis, 1.0);
                        let cy = (c0.top + 1.0 - c0.bottom) * 0.5;
                        tp = (cy - vis_h * 0.5).clamp(0.0, 1.0 - vis_h);
                        b = 1.0 - vis_h - tp;
                    } else {
                        let vis_h = (1.0 - tp - b) * g.size.y;
                        let vis_w = (vis_h * aspect0 / g.size.x).clamp(min_vis, 1.0);
                        let cx = (c0.left + 1.0 - c0.right) * 0.5;
                        l = (cx - vis_w * 0.5).clamp(0.0, 1.0 - vis_w);
                        r = 1.0 - vis_w - l;
                    }
                }
                let vis = GVec2::new((1.0 - l - r) * g.size.x, (1.0 - tp - b) * g.size.y);
                info_label(painter, p, format!("{:.0} × {:.0} px", vis.x, vis.y));
                self.set_crop_edges(id, local, [l, r, tp, b]);
            }
            CanvasDragKind::CropPan => {
                let u0 = g.to_content(to_canvas(disp, fit, drag.origin)) / g.size.max(GVec2::ONE);
                let u1 = g.to_content(pc) / g.size.max(GVec2::ONE);
                let c0 = start.crop.eval(local);
                let dx = (u1.x - u0.x).clamp(-c0.left, c0.right);
                let dy = (u1.y - u0.y).clamp(-c0.top, c0.bottom);
                self.set_crop_edges(
                    id,
                    local,
                    [c0.left + dx, c0.right - dx, c0.top + dy, c0.bottom - dy],
                );
            }
            CanvasDragKind::PathKey { key, start: v0 } => {
                let d = pc - to_canvas(disp, fit, drag.origin);
                let nv = v0 + to_position_space(&self.ed.project, start, t, d);
                self.ed.apply_coalesced(tr("Hareket yolu"), key_of(id, "canvas-path"), |pr| {
                    if let Some(k) = pr
                        .sequence
                        .clip_mut(id)
                        .and_then(|c| c.transform.position.keys.get_mut(key))
                    {
                        k.value = nv;
                    }
                });
            }
            CanvasDragKind::PathTangent { key, out, start: t0 } => {
                let d = to_position_space(
                    &self.ed.project,
                    start,
                    t,
                    pc - to_canvas(disp, fit, drag.origin),
                );
                let corner = self.alt_held;
                self.ed.apply_coalesced(tr("Hareket yolu"), key_of(id, "canvas-path-tan"), |pr| {
                    if let Some(k) = pr
                        .sequence
                        .clip_mut(id)
                        .and_then(|c| c.transform.position.keys.get_mut(key))
                    {
                        let mut tn = t0;
                        let (me, other) = if out { (0, 2) } else { (2, 0) };
                        tn[me] = t0[me] + d.x;
                        tn[me + 1] = t0[me + 1] + d.y;
                        if !corner {
                            // Yumuşak: karşı tutamaç ters yönde, kendi uzunluğunu korur
                            let len =
                                (tn[other] * tn[other] + tn[other + 1] * tn[other + 1]).sqrt();
                            let dir = Vec2::new(tn[me], tn[me + 1]);
                            let l = dir.length().max(1e-4);
                            let o = -dir / l * if len > 1e-3 { len } else { l };
                            tn[other] = o.x;
                            tn[other + 1] = o.y;
                        }
                        k.tangents = Some(tn);
                    }
                });
            }
            CanvasDragKind::MaskCenter { .. }
            | CanvasDragKind::MaskPoint { .. }
            | CanvasDragKind::MaskHandle { .. } => {}
        }
    }

    /// Hareket yolu keyframe'inde yumuşak (otomatik) teğet ↔ köşe (teğetsiz) geçişi.
    pub(crate) fn toggle_path_smooth(&mut self, key: usize) {
        let Some(id) = self.ed.primary_clip().map(|c| c.id) else { return };
        self.ed.apply(tr("Hareket yolu"), |pr| {
            let c = pr.sequence.clip_mut(id).ok_or(regina_core::edit::EditError::ClipNotFound)?;
            let a = &mut c.transform.position;
            let smooth = a.smooth_tangents(key);
            if let Some(k) = a.keys.get_mut(key) {
                k.tangents = if k.tangents.is_some() { None } else { Some(smooth) };
            }
            Ok(())
        });
    }

    /// Kırpma kenarlarını (sol, sağ, üst, alt) keyframe'lere saygılı biçimde yazar.
    pub(crate) fn set_crop_edges(&mut self, id: ClipId, local: Time, v: [f32; 4]) {
        self.ed.apply_coalesced(tr("Kırpma"), key_of(id, "canvas-crop"), |pr| {
            if let Some(c) = pr.sequence.clip_mut(id) {
                for (e, x) in c.crop.edges_mut().into_iter().zip(v) {
                    e.set(local, x.clamp(0.0, 0.98));
                }
            }
        });
    }

    /// Konum animasyonunun yolu ve keyframe noktaları; noktalar sürüklenebilir.
    fn draw_motion_path(&mut self, painter: &Painter, clip: &Clip, disp: Rect, fit: f32) {
        let project = &self.ed.project;
        let n = 64;
        let mut pts = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let t = clip.start + Time((clip.duration.0 as f64 * i as f64 / n as f64) as i64);
            if let Some(g) = geo(project, clip, t.min(clip.end() - Time(1))) {
                pts.push(to_screen(disp, fit, g.canvas(clip.transform.anchor * g.size)));
            }
        }
        let dash = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 220, 120, 170));
        for (i, w) in pts.windows(2).enumerate() {
            if i % 2 == 0 {
                painter.line_segment([w[0], w[1]], dash);
            }
        }
        self.path_keys.clear();
        self.path_handles.clear();
        if clip.transform.position_xy.is_some() {
            return;
        }
        for (ki, k) in clip.transform.position.keys.iter().enumerate() {
            let t = (clip.start + k.time).clamp_to(clip.start, clip.end() - Time(1));
            if let Some(g) = geo(project, clip, t) {
                let s = to_screen(disp, fit, g.canvas(clip.transform.anchor * g.size));
                // Uzamsal bezier tutamaçları (konum birimi ≈ tuval pikseli)
                if let Some(tn) = k.tangents {
                    let hs = Stroke::new(1.0, theme::accent());
                    for (out, (dx, dy)) in [(true, (tn[0], tn[1])), (false, (tn[2], tn[3]))] {
                        let h = s + vec2(dx, dy) * fit;
                        painter.line_segment([s, h], hs);
                        painter.circle(h, 3.5, Color32::WHITE, hs);
                        self.path_handles.push((ki, out, h));
                    }
                }
                painter.rect(
                    Rect::from_center_size(s, vec2(7.0, 7.0)),
                    1,
                    if k.tangents.is_some() { theme::accent() } else { theme::warning() },
                    Stroke::new(1.0, Color32::BLACK),
                    StrokeKind::Middle,
                );
                self.path_keys.push((ki, s, k.value));
            }
        }
    }

    /// Hareket yolundaki keyframe noktasından sürükleme başlatır (`true`: başlatıldı).
    pub(crate) fn try_start_path_drag(&mut self, origin: Pos2) -> bool {
        let Some(c) = self.ed.primary_clip().cloned() else { return false };
        if let Some((key, out, _)) =
            self.path_handles.iter().find(|(_, _, s)| s.distance(origin) < 6.0).copied()
        {
            let start =
                c.transform.position.keys.get(key).and_then(|k| k.tangents).unwrap_or([0.0; 4]);
            self.canvas_drag = Some(CanvasDrag {
                clip: c.id,
                kind: CanvasDragKind::PathTangent { key, out, start },
                origin,
            });
            self.canvas_drag_start = Some(c);
            return true;
        }
        if let Some((key, _, v)) = self.path_keys.iter().find(|(_, s, _)| s.distance(origin) < 7.0)
        {
            self.canvas_drag = Some(CanvasDrag {
                clip: c.id,
                kind: CanvasDragKind::PathKey { key: *key, start: *v },
                origin,
            });
            self.canvas_drag_start = Some(c);
            return true;
        }
        false
    }

    // -----------------------------------------------------------------------
    // Cetveller ve kılavuzlar
    // -----------------------------------------------------------------------

    /// Cetvelleri, kılavuzları çizer; cetvelden sürükleyerek kılavuz ekler, kılavuzları taşır,
    /// cetvele geri bırakılan kılavuzu siler.
    pub(crate) fn rulers_and_guides(&mut self, ui: &mut Ui, area: Rect, disp: Rect, fit: f32) {
        let painter = ui.painter_at(area);
        let canvas = self.ed.project.settings.size();
        if self.guides_visible {
            let gs = Stroke::new(1.0, theme::guide());
            for g in &self.ed.project.guides {
                if g.vertical {
                    painter.vline(disp.left() + g.pos * fit, area.y_range(), gs);
                } else {
                    painter.hline(area.x_range(), disp.top() + g.pos * fit, gs);
                }
            }
        }
        if !self.show_rulers {
            return;
        }
        let th = 16.0;
        let top = Rect::from_min_max(area.min, pos2(area.right(), area.top() + th));
        let left = Rect::from_min_max(
            pos2(area.left(), area.top() + th),
            pos2(area.left() + th, area.bottom()),
        );
        painter.rect_filled(top, 0, theme::bg_2());
        painter.rect_filled(left, 0, theme::bg_2());
        // Ölçeğe göre aralık: ekranda ~60 noktada bir etiket
        let step = [1.0f32, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0]
            .into_iter()
            .find(|s| s * fit >= 60.0)
            .unwrap_or(2000.0);
        let tick = Stroke::new(1.0, theme::text_dim());
        let font = FontId::monospace(9.0);
        let mut v = (((area.left() - disp.left()) / fit) / step).floor() * step;
        while disp.left() + v * fit <= area.right() {
            let x = disp.left() + v * fit;
            if x >= top.left() + th {
                painter.vline(x, top.bottom() - 6.0..=top.bottom(), tick);
                painter.text(
                    pos2(x + 2.0, top.top() + 1.0),
                    Align2::LEFT_TOP,
                    format!("{v:.0}"),
                    font.clone(),
                    theme::text_dim(),
                );
            }
            v += step;
        }
        let mut v = (((area.top() - disp.top()) / fit) / step).floor() * step;
        while disp.top() + v * fit <= area.bottom() {
            let y = disp.top() + v * fit;
            if y >= left.top() {
                painter.hline(left.right() - 6.0..=left.right(), y, tick);
                painter.text(
                    pos2(left.left() + 1.0, y + 1.0),
                    Align2::LEFT_TOP,
                    format!("{v:.0}"),
                    font.clone(),
                    theme::text_dim(),
                );
            }
            v += step;
        }
        let _ = canvas;
        if self.guides_locked {
            return;
        }
        // Cetvelden yeni kılavuz
        for (rect, vertical, name) in [(top, false, "ruler-top"), (left, true, "ruler-left")] {
            let r = ui.interact(rect, ui.scope_id().with(name), Sense::drag());
            if r.hovered() {
                ui.ctx().set_cursor_icon(if vertical {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::ResizeVertical
                });
            }
            if r.drag_started() {
                let p = r.interact_pointer_pos().unwrap_or(rect.center());
                let c = to_canvas(disp, fit, p);
                let pos = if vertical { c.x } else { c.y };
                self.ed.apply(tr("Kılavuz ekle"), |pr| {
                    pr.guides.push(Guide { vertical, pos });
                    Ok(())
                });
                self.guide_drag = Some(self.ed.project.guides.len() - 1);
            }
        }
    }

    /// İşaretçi bir kılavuz çizgisinin üzerinde mi (veya kılavuz sürükleniyor mu)?
    pub(crate) fn guide_hit(&self, area: Rect, disp: Rect, fit: f32, p: Option<Pos2>) -> bool {
        if !self.guides_visible || self.guides_locked {
            return false;
        }
        if self.guide_drag.is_some() {
            return true;
        }
        let Some(p) = p.filter(|p| area.contains(*p)) else { return false };
        self.ed.project.guides.iter().any(|g| {
            if g.vertical {
                (disp.left() + g.pos * fit - p.x).abs() < 4.0
            } else {
                (disp.top() + g.pos * fit - p.y).abs() < 4.0
            }
        })
    }

    /// Kılavuz çizgilerinin sürüklenmesi (tuval etkileşiminden önce çağrılır). `true`: işaretçi
    /// bir kılavuzun üzerinde veya kılavuz sürükleniyor.
    pub(crate) fn guide_interaction(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        disp: Rect,
        fit: f32,
    ) -> bool {
        if !self.guides_visible || self.guides_locked {
            self.guide_drag = None;
            return false;
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let down = ui.input(|i| i.pointer.primary_down());
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        if let (Some(i), Some(p)) = (self.guide_drag, pointer) {
            if down {
                let c = to_canvas(disp, fit, p);
                let key = 0x6775_6964_6500_0000 ^ i as u64;
                self.ed.apply_coalesced(tr("Kılavuz taşı"), key, |pr| {
                    if let Some(g) = pr.guides.get_mut(i) {
                        g.pos = if g.vertical { c.x } else { c.y };
                    }
                });
                let vertical = self.ed.project.guides.get(i).is_some_and(|g| g.vertical);
                ui.ctx().set_cursor_icon(if vertical {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::ResizeVertical
                });
                return true;
            }
            // Bırakıldı: cetvel üzerine bırakılan kılavuz silinir
            let th = 16.0;
            let in_ruler = self.show_rulers && (p.y < area.top() + th || p.x < area.left() + th);
            if in_ruler || !area.contains(p) {
                self.ed.apply(tr("Kılavuzu sil"), |pr| {
                    if i < pr.guides.len() {
                        pr.guides.remove(i);
                    }
                    Ok(())
                });
            }
            self.guide_drag = None;
            self.ed.history.seal();
            return true;
        }
        let Some(p) = pointer.filter(|p| area.contains(*p)) else { return false };
        let hit = self.ed.project.guides.iter().position(|g| {
            if g.vertical {
                (disp.left() + g.pos * fit - p.x).abs() < 4.0
            } else {
                (disp.top() + g.pos * fit - p.y).abs() < 4.0
            }
        });
        if let Some(i) = hit {
            let vertical = self.ed.project.guides[i].vertical;
            ui.ctx().set_cursor_icon(if vertical {
                CursorIcon::ResizeHorizontal
            } else {
                CursorIcon::ResizeVertical
            });
            if pressed {
                self.guide_drag = Some(i);
            }
            return true;
        }
        false
    }

    // -----------------------------------------------------------------------
    // Hizalama, itme
    // -----------------------------------------------------------------------

    /// Seçili klipleri hizalar (tek klip: tuvale; birden çok: seçimin sınırlarına) veya
    /// eşit aralıkla dağıtır (3+ klip).
    pub(crate) fn align_selection(&mut self, how: AlignHow) {
        let t = self.ed.playhead;
        let canvas = self.ed.project.settings.size();
        let items: Vec<(Clip, (GVec2, GVec2))> = self
            .ed
            .selection
            .iter()
            .filter_map(|id| self.ed.project.sequence.clip(*id))
            .filter(|c| c.contains(t))
            .filter_map(|c| geo(&self.ed.project, c, t).map(|g| (c.clone(), g.aabb())))
            .collect();
        if items.is_empty() {
            return;
        }
        let (blo, bhi) = if items.len() == 1 {
            (GVec2::ZERO, canvas)
        } else {
            items
                .iter()
                .fold((GVec2::splat(f32::MAX), GVec2::splat(f32::MIN)), |(lo, hi), (_, (a, b))| {
                    (lo.min(*a), hi.max(*b))
                })
        };
        let mut deltas: Vec<(ClipId, GVec2)> = Vec::new();
        match how {
            AlignHow::DistributeH | AlignHow::DistributeV => {
                if items.len() < 3 {
                    return;
                }
                let horizontal = how == AlignHow::DistributeH;
                let center = |a: &(GVec2, GVec2)| (a.0 + a.1) * 0.5;
                let mut sorted: Vec<&(Clip, (GVec2, GVec2))> = items.iter().collect();
                sorted.sort_by(|a, b| {
                    let (ca, cb) = (center(&a.1), center(&b.1));
                    let (x, y) = if horizontal { (ca.x, cb.x) } else { (ca.y, cb.y) };
                    x.total_cmp(&y)
                });
                let first = center(&sorted[0].1);
                let last = center(&sorted[sorted.len() - 1].1);
                let n = (sorted.len() - 1) as f32;
                for (i, (c, bb)) in sorted.iter().map(|x| (&x.0, &x.1)).enumerate() {
                    let target = first + (last - first) * (i as f32 / n);
                    let cur = center(bb);
                    let d = if horizontal {
                        GVec2::new(target.x - cur.x, 0.0)
                    } else {
                        GVec2::new(0.0, target.y - cur.y)
                    };
                    deltas.push((c.id, d));
                }
            }
            _ => {
                for (c, (lo, hi)) in &items {
                    let mid = (*lo + *hi) * 0.5;
                    let bmid = (blo + bhi) * 0.5;
                    let d = match how {
                        AlignHow::Left => GVec2::new(blo.x - lo.x, 0.0),
                        AlignHow::CenterH => GVec2::new(bmid.x - mid.x, 0.0),
                        AlignHow::Right => GVec2::new(bhi.x - hi.x, 0.0),
                        AlignHow::Top => GVec2::new(0.0, blo.y - lo.y),
                        AlignHow::CenterV => GVec2::new(0.0, bmid.y - mid.y),
                        _ => GVec2::new(0.0, bhi.y - hi.y),
                    };
                    deltas.push((c.id, d));
                }
            }
        }
        let moves: Vec<(ClipId, GVec2, Time)> = deltas
            .into_iter()
            .filter_map(|(id, d)| {
                let c = self.ed.project.sequence.clip(id)?;
                let local = (t - c.start).clamp_to(Time::ZERO, c.duration);
                let dp = to_position_space(&self.ed.project, c, t, d);
                Some((id, c.transform.pos(local) + dp, local))
            })
            .collect();
        self.ed.apply(tr("Hizala"), |pr| {
            for (id, np, local) in &moves {
                if let Some(c) = pr.sequence.clip_mut(*id) {
                    c.transform.set_pos(*local, *np);
                }
            }
            Ok(())
        });
    }

    /// Seçili görsel klipleri tuval pikseli cinsinden iter (ardışık basışlar tek geri alma).
    pub(crate) fn nudge_selection(&mut self, d: GVec2) {
        let t = self.ed.playhead;
        let moves: Vec<(ClipId, GVec2, Time)> = self
            .ed
            .selection
            .iter()
            .filter_map(|id| self.ed.project.sequence.clip(*id))
            .filter(|c| c.is_visual() && c.contains(t))
            .map(|c| {
                let local = (t - c.start).clamp_to(Time::ZERO, c.duration);
                let dp = to_position_space(&self.ed.project, c, t, d);
                (c.id, c.transform.pos(local) + dp, local)
            })
            .collect();
        if moves.is_empty() {
            return;
        }
        let key = key_of(moves[0].0, "nudge");
        self.ed.apply_coalesced(tr("İt"), key, |pr| {
            for (id, np, local) in &moves {
                if let Some(c) = pr.sequence.clip_mut(*id) {
                    c.transform.set_pos(*local, *np);
                }
            }
        });
    }

    /// Kırpma kipini aç / kapat (seçili görsel klip için).
    pub(crate) fn toggle_crop_mode(&mut self) {
        if let Some((id, orig)) = self.crop_mode.take() {
            let _ = (id, orig);
            self.ed.history.seal();
            return;
        }
        if let Some(c) = self.ed.primary_clip().filter(|c| c.is_visual()) {
            self.crop_mode = Some((c.id, c.crop.clone()));
        }
    }

    /// Kırpma kipinden çıkar ve kipe girmeden önceki kırpmaya döner.
    pub(crate) fn cancel_crop_mode(&mut self) {
        if let Some((id, orig)) = self.crop_mode.take() {
            self.ed.apply(tr("Kırpmayı geri al"), |pr| {
                if let Some(c) = pr.sequence.clip_mut(id) {
                    c.crop = orig.clone();
                }
                Ok(())
            });
        }
    }
}
