//! Vektör ve Dışa aktar persona'ları (Faz 12): şekil, kalem, kurşun kalem, düğüm ve şekil seçim
//! araçları, akıllı kılavuzlar ve yakalama, dilim aracı.
//!
//! Bütün düzenlemeler `ImageCommand::Vector` ya da dilim komutlarıdır: sürükleme sırasında komut
//! belgenin bir kopyasına uygulanıp `tab.preview` olarak gösterilir, bırakınca tek geçmiş adımı
//! olarak çalışır. Seçili şeklin çerçevesi, düğümleri ve kılavuzlar ekran çözünürlüğünde çizilir.

use super::canvas::Drag;
use super::{ImageTab, Tool, ToolOptions};
use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::icons;
use crate::theme;
use egui::{Color32, CursorIcon, Key, Modifiers, Pos2, Rect, Stroke, Ui, pos2, vec2};
use regina_image::command::{ImageCommand, SlicePatch, apply as apply_cmd};
use regina_image::vector::boolean::BoolOp;
use regina_image::vector::command::{Align, AlignTo, Arrange, Axis, VectorCommand};
use regina_image::vector::kurbo::{self, BezPath, PathEl, Point, Rect as KRect};
use regina_image::vector::{Geometry, Node, Shape, ShapeId, Subpath, geom};
use regina_image::{ImageDoc, LayerId, LayerKind, Rgba};

/// Çalışma alanı persona'sı (Affinity mantığı): araç kutusu ve paneller değişir, belge aynı.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum Persona {
    #[default]
    Pixel,
    Vector,
    Export,
}

impl Persona {
    pub const ALL: [Persona; 3] = [Persona::Pixel, Persona::Vector, Persona::Export];

    pub fn label(self) -> &'static str {
        match self {
            Persona::Pixel => tr("Piksel"),
            Persona::Vector => tr("Vektör"),
            Persona::Export => tr("Dışa aktar"),
        }
    }

    /// Persona'nın araç kutusu.
    pub fn tools(self) -> &'static [Tool] {
        match self {
            Persona::Pixel => &Tool::PIXEL,
            Persona::Vector => &Tool::VECTOR,
            Persona::Export => &Tool::EXPORT,
        }
    }
}

/// Şekil aracının çizdiği şekil.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum ShapeKind {
    #[default]
    Rect,
    Ellipse,
    Polygon,
    Star,
    Line,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 5] =
        [ShapeKind::Rect, ShapeKind::Ellipse, ShapeKind::Polygon, ShapeKind::Star, ShapeKind::Line];

    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Rect => tr("Dikdörtgen"),
            ShapeKind::Ellipse => tr("Elips"),
            ShapeKind::Polygon => tr("Çokgen"),
            ShapeKind::Star => tr("Yıldız"),
            ShapeKind::Line => tr("Çizgi"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            ShapeKind::Rect => icons::RECTANGLE,
            ShapeKind::Ellipse => icons::ELLIPSE,
            ShapeKind::Polygon => icons::POLYGON,
            ShapeKind::Star => icons::STAR,
            ShapeKind::Line => icons::LINE,
        }
    }
}

/// Seçim çerçevesinde sürüklenen şey.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Handle {
    Move,
    /// Tutamacın işaretleri: köşe (±1, ±1), kenar (±1, 0) / (0, ±1).
    Scale(i8, i8),
    Rotate,
}

/// Düğüm aracında sürüklenen parça.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NodePart {
    Anchor,
    In,
    Out,
}

/// Süren vektör sürüklemesi (`Drag::Vector`).
#[derive(Clone, Debug)]
pub enum VecDrag {
    Transform {
        layer: LayerId,
        shapes: Vec<ShapeId>,
        start: Point,
        bounds: KRect,
        handle: Handle,
        cmd: Option<VectorCommand>,
    },
    Marquee {
        start: Point,
        cur: Point,
        add: bool,
    },
    Create {
        start: Point,
        cur: Point,
    },
    Pencil {
        points: Vec<Point>,
    },
    Node {
        layer: LayerId,
        shape: ShapeId,
        sub: usize,
        node: usize,
        part: NodePart,
        start: Point,
        orig: Vec<Subpath>,
        cmd: Option<VectorCommand>,
    },
    /// Kalem: son düğümün tutamağı çekiliyor.
    PenHandle,
    Slice {
        start: Point,
        cur: Point,
        /// Taşınan dilim (sıra, özgün konum).
        moving: Option<(usize, (i32, i32))>,
    },
}

/// Kalemle çizilmekte olan yol.
#[derive(Clone, Debug, Default)]
pub struct PenPath {
    pub nodes: Vec<Node>,
}

/// Akıllı kılavuz: `vertical` ise x = `at` doğrusu, değilse y = `at`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Guide {
    pub vertical: bool,
    pub at: f64,
}

/// Tuval etkileşiminin bağlamı.
pub struct Cx {
    pub o: Pos2,
    pub zoom: f32,
    pub mods: Modifiers,
    pub opts: ToolOptions,
    pub tool: Tool,
}

impl Cx {
    fn doc_pt(&self, p: Pos2) -> Point {
        let d = (p - self.o) / self.zoom;
        Point::new(d.x as f64, d.y as f64)
    }

    fn scr(&self, p: Point) -> Pos2 {
        self.o + vec2(p.x as f32, p.y as f32) * self.zoom
    }

    fn scr_rect(&self, r: KRect) -> Rect {
        Rect::from_two_pos(self.scr(Point::new(r.x0, r.y0)), self.scr(Point::new(r.x1, r.y1)))
    }

    /// Ekran pikselinin belge karşılığı.
    fn px(&self, screen_px: f32) -> f64 {
        (screen_px / self.zoom) as f64
    }
}

/// Etkileşimin sonucu: çalıştırılacak komutlar ve istenen araç değişikliği.
#[derive(Default)]
pub struct VecOut {
    pub cmds: Vec<ImageCommand>,
    pub tool: Option<Tool>,
    pub warn: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Belge yardımcıları

/// Etkin katman vektörse kimliği.
pub fn active_vector(doc: &ImageDoc) -> Option<LayerId> {
    doc.active_layer().filter(|l| matches!(l.kind, LayerKind::Vector(_))).map(|l| l.id)
}

fn shapes_of(doc: &ImageDoc, layer: LayerId) -> &[Shape] {
    doc.layer(layer).and_then(|l| l.vector()).map(|v| v.shapes.as_slice()).unwrap_or(&[])
}

/// Seçili şekiller (etkin vektör katmanında var olanlar, katman sırasıyla).
pub fn selected_shapes<'a>(doc: &'a ImageDoc, sel: &[ShapeId]) -> Vec<&'a Shape> {
    let Some(l) = active_vector(doc) else { return Vec::new() };
    shapes_of(doc, l).iter().filter(|s| sel.contains(&s.id)).collect()
}

fn sel_bounds(doc: &ImageDoc, sel: &[ShapeId]) -> Option<KRect> {
    geom::union_bounds(selected_shapes(doc, sel))
}

fn ids(sel: &[ShapeId]) -> Vec<String> {
    sel.iter().map(|s| s.to_string()).collect()
}

/// Tuvaldeki şekil (üstten alta; gizli / kilitli katman ve şekiller atlanır).
fn hit_shape(doc: &ImageDoc, p: Point, tol: f64) -> Option<(LayerId, ShapeId)> {
    for (_, l) in doc.flat().iter().rev() {
        if !l.visible || l.locked {
            continue;
        }
        let LayerKind::Vector(v) = &l.kind else { continue };
        for s in v.shapes.iter().rev() {
            if !s.locked && s.hit(p, tol) {
                return Some((l.id, s.id));
            }
        }
    }
    None
}

/// Şeklin tuval koordinatlarında düğümlü yolu.
pub fn canvas_subpaths(s: &Shape) -> Vec<Subpath> {
    s.geometry.transformed(s.affine()).to_subpaths()
}

fn parse_shape_id(v: &serde_json::Value) -> Option<ShapeId> {
    serde_json::from_value(v.clone()).ok()
}

/// Seçimi geçerli tutar: etkin vektör katmanında olmayan şekiller düşer.
pub fn sanitize(tab: &mut ImageTab) {
    match active_vector(&tab.doc) {
        Some(l) => {
            let present: Vec<ShapeId> = shapes_of(&tab.doc, l).iter().map(|s| s.id).collect();
            tab.vsel.retain(|id| present.contains(id));
        }
        None => tab.vsel.clear(),
    }
    if tab.vsel.is_empty() {
        tab.vnode = None;
    }
    if tab.slice_sel.is_some_and(|i| i >= tab.doc.slices.len()) {
        tab.slice_sel = None;
    }
}

/// Komutu belgenin kopyasına uygulayıp önizleme yapar.
fn preview(tab: &mut ImageTab, layer: LayerId, cmd: &VectorCommand) {
    let mut d = tab.doc.clone();
    let c = ImageCommand::Vector { layer: Some(layer.to_string()), commands: vec![cmd.clone()] };
    if apply_cmd(&mut d, &c).is_ok() {
        tab.preview = Some(d);
        tab.touch();
    }
}

// ---------------------------------------------------------------------------------------------
// Yakalama ve akıllı kılavuzlar

struct Targets {
    xs: Vec<f64>,
    ys: Vec<f64>,
}

fn targets(doc: &ImageDoc, exclude: &[ShapeId]) -> Targets {
    let (w, h) = (doc.width as f64, doc.height as f64);
    let mut t = Targets { xs: vec![0.0, w / 2.0, w], ys: vec![0.0, h / 2.0, h] };
    for (_, l) in doc.flat() {
        if !l.visible {
            continue;
        }
        let LayerKind::Vector(v) = &l.kind else { continue };
        for s in v.shapes.iter().filter(|s| s.visible && !exclude.contains(&s.id)) {
            let b = s.bounds();
            t.xs.extend([b.x0, b.center().x, b.x1]);
            t.ys.extend([b.y0, b.center().y, b.y1]);
        }
        if t.xs.len() > 3000 {
            break;
        }
    }
    t
}

/// En yakın hedef: (kaydırma, hedef).
fn snap_axis(vals: &[f64], targets: &[f64], tol: f64) -> Option<(f64, f64)> {
    let mut best: Option<(f64, f64)> = None;
    for v in vals {
        for t in targets {
            let d = t - v;
            if d.abs() <= tol && best.is_none_or(|b| d.abs() < b.0.abs()) {
                best = Some((d, *t));
            }
        }
    }
    best
}

/// Kutuyu (taşıma) ya da noktayı (çizim, düğüm) yakalar; kılavuzları döndürür.
fn snap_box(t: &Targets, b: KRect, tol: f64) -> (f64, f64, Vec<Guide>) {
    let mut guides = Vec::new();
    let mut dx = 0.0;
    let mut dy = 0.0;
    if let Some((d, at)) = snap_axis(&[b.x0, b.center().x, b.x1], &t.xs, tol) {
        dx = d;
        guides.push(Guide { vertical: true, at });
    }
    if let Some((d, at)) = snap_axis(&[b.y0, b.center().y, b.y1], &t.ys, tol) {
        dy = d;
        guides.push(Guide { vertical: false, at });
    }
    (dx, dy, guides)
}

fn snap_point(tab: &mut ImageTab, cx: &Cx, p: Point, exclude: &[ShapeId]) -> Point {
    tab.vguides.clear();
    if !cx.opts.snap || cx.mods.command {
        return p;
    }
    let t = targets(&tab.doc, exclude);
    let (dx, dy, g) = snap_box(&t, KRect::from_points(p, p), cx.px(6.0));
    tab.vguides = g;
    Point::new(p.x + dx, p.y + dy)
}

fn snap45(start: Point, p: Point) -> Point {
    let d = p - start;
    let a = (d.y.atan2(d.x) / std::f64::consts::FRAC_PI_4).round() * std::f64::consts::FRAC_PI_4;
    let len = d.hypot();
    Point::new(start.x + a.cos() * len, start.y + a.sin() * len)
}

// ---------------------------------------------------------------------------------------------
// Şekil oluşturma

/// Araç seçeneklerinin dolgu / çizgisi. Açık yollar her zaman çizgiyle çizilir.
fn appearance(o: &ToolOptions, open: bool) -> (Option<Rgba>, Option<Rgba>) {
    let fill = (o.vfill_on && !open).then_some(o.vfill);
    let stroke = if o.vstroke_on || open || fill.is_none() { Some(o.vstroke) } else { None };
    (fill, stroke)
}

/// Şekil aracının geometrisi (Shift: kare / daire / 15°, Alt: merkezden).
fn shape_geometry(
    kind: ShapeKind,
    o: &ToolOptions,
    start: Point,
    cur: Point,
    m: Modifiers,
) -> Geometry {
    match kind {
        ShapeKind::Rect | ShapeKind::Ellipse => {
            let mut d = cur - start;
            if m.shift {
                let s = d.x.abs().max(d.y.abs());
                d = kurbo::Vec2::new(s * d.x.signum(), s * d.y.signum());
            }
            let r = if m.alt {
                KRect::from_points(start - d, start + d)
            } else {
                KRect::from_points(start, start + d)
            };
            if kind == ShapeKind::Rect {
                Geometry::Rect {
                    x: r.x0,
                    y: r.y0,
                    w: r.width(),
                    h: r.height(),
                    radius: (o.corner as f64).min(r.width().min(r.height()) / 2.0),
                }
            } else {
                let c = r.center();
                Geometry::Ellipse { cx: c.x, cy: c.y, rx: r.width() / 2.0, ry: r.height() / 2.0 }
            }
        }
        ShapeKind::Polygon | ShapeKind::Star => {
            let d = cur - start;
            let radius = d.hypot();
            let mut rot = d.y.atan2(d.x).to_degrees() + 90.0;
            if m.shift {
                rot = (rot / 15.0).round() * 15.0;
            }
            if kind == ShapeKind::Polygon {
                Geometry::Polygon {
                    cx: start.x,
                    cy: start.y,
                    radius,
                    sides: o.sides,
                    rotation: rot,
                }
            } else {
                Geometry::Star {
                    cx: start.x,
                    cy: start.y,
                    outer: radius,
                    inner: radius * o.star_ratio as f64,
                    points: o.star_points,
                    rotation: rot,
                }
            }
        }
        ShapeKind::Line => {
            let p = if m.shift { snap45(start, cur) } else { cur };
            Geometry::Line { x1: start.x, y1: start.y, x2: p.x, y2: p.y }
        }
    }
}

/// Şekli ekler (etkin vektör katmanına; yoksa yeni vektör katmanı) ve seçer.
fn create(tab: &mut ImageTab, o: &ToolOptions, geometry: Geometry, open: bool, out: &mut VecOut) {
    let (fill, stroke) = appearance(o, open);
    let cmd = VectorCommand::AddShape {
        geometry,
        name: None,
        fill,
        stroke,
        stroke_width: stroke.map(|_| o.vstroke_w as f64),
        fills: None,
        strokes: None,
        opacity: None,
        transform: None,
    };
    let layer = active_vector(&tab.doc).map(|l| l.to_string());
    match tab.run(vec![ImageCommand::Vector { layer, commands: vec![cmd] }]) {
        Ok(res) => {
            if let Some(id) = res.first().and_then(|v| parse_shape_id(&v["results"][0]["shape"])) {
                tab.vsel = vec![id];
                tab.vnode = None;
            }
        }
        Err(e) => out.warn = Some(e),
    }
}

/// Eğrilik kalemi: iç düğümlerin tutamaklarını Catmull-Rom ile hesaplar.
fn curvature_handles(nodes: &mut [Node], closed: bool) {
    let n = nodes.len();
    if n < 3 {
        return;
    }
    let pts: Vec<Point> = nodes.iter().map(|n| n.point()).collect();
    for i in 0..n {
        let (prev, next) = if closed {
            (pts[(i + n - 1) % n], pts[(i + 1) % n])
        } else if i == 0 || i == n - 1 {
            continue;
        } else {
            (pts[i - 1], pts[i + 1])
        };
        let t = (next - prev) / 6.0;
        let p = pts[i];
        nodes[i].h_in = Some([p.x - t.x, p.y - t.y]);
        nodes[i].h_out = Some([p.x + t.x, p.y + t.y]);
        nodes[i].smooth = true;
    }
}

/// Kalem yolunu bitirir: en az iki düğüm varsa şekil olur.
pub fn finish_pen(tab: &mut ImageTab, o: &ToolOptions, closed: bool, out: &mut VecOut) {
    let Some(mut pen) = tab.pen.take() else { return };
    tab.touch();
    if pen.nodes.len() < 2 {
        return;
    }
    if o.pen_curvature {
        curvature_handles(&mut pen.nodes, closed);
    }
    let geometry = Geometry::Path { subpaths: vec![Subpath { nodes: pen.nodes, closed }] };
    create(tab, o, geometry, !closed, out);
}

// ---------------------------------------------------------------------------------------------
// Tuval etkileşimi

const HANDLES: [(i8, i8); 8] =
    [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];

fn handle_pos(r: Rect, i: i8, j: i8) -> Pos2 {
    r.center() + vec2(i as f32 * r.width() / 2.0, j as f32 * r.height() / 2.0)
}

fn handle_at(cx: &Cx, b: KRect, sp: Pos2) -> Option<Handle> {
    let r = cx.scr_rect(b);
    for (i, j) in HANDLES {
        if (handle_pos(r, i, j) - sp).length() <= 6.0 {
            return Some(Handle::Scale(i, j));
        }
    }
    if r.expand(3.0).contains(sp) {
        return Some(Handle::Move);
    }
    for (i, j) in [(-1, -1), (1, -1), (1, 1), (-1, 1)] {
        if (handle_pos(r, i, j) - sp).length() <= 22.0 {
            return Some(Handle::Rotate);
        }
    }
    None
}

/// Düğüm aracında tutamakları görünen düğüm mü?
fn handles_shown(total: usize, sel: Option<(usize, usize)>, si: usize, ni: usize) -> bool {
    total <= 200 || sel == Some((si, ni))
}

fn hit_node(
    cx: &Cx,
    subs: &[Subpath],
    sp: Pos2,
    sel: Option<(usize, usize)>,
) -> Option<(usize, usize, NodePart)> {
    let total: usize = subs.iter().map(|s| s.nodes.len()).sum();
    let near = |p: [f64; 2], r: f32| (cx.scr(Point::new(p[0], p[1])) - sp).length() <= r;
    for (si, s) in subs.iter().enumerate() {
        for (ni, n) in s.nodes.iter().enumerate() {
            if !handles_shown(total, sel, si, ni) {
                continue;
            }
            if n.h_out.is_some_and(|h| near(h, 5.0)) {
                return Some((si, ni, NodePart::Out));
            }
            if n.h_in.is_some_and(|h| near(h, 5.0)) {
                return Some((si, ni, NodePart::In));
            }
        }
    }
    for (si, s) in subs.iter().enumerate() {
        for (ni, n) in s.nodes.iter().enumerate() {
            if near(n.p, 6.0) {
                return Some((si, ni, NodePart::Anchor));
            }
        }
    }
    None
}

fn hit_slice(doc: &ImageDoc, p: Point) -> Option<usize> {
    doc.slices.iter().rposition(|s| {
        let r = s.rect();
        p.x >= r.x as f64
            && p.y >= r.y as f64
            && p.x <= (r.x + r.w) as f64
            && p.y <= (r.y + r.h) as f64
    })
}

/// Seçili tek şekil (düğüm aracı).
fn node_target(tab: &ImageTab) -> Option<(LayerId, &Shape)> {
    let l = active_vector(&tab.doc)?;
    let id = *tab.vsel.first()?;
    shapes_of(&tab.doc, l).iter().find(|s| s.id == id).map(|s| (l, s))
}

/// Şekle tıklama: seçer, katmanını etkin yapar (Shift: seçime ekler / çıkarır).
fn select_hit(tab: &mut ImageTab, layer: LayerId, id: ShapeId, toggle: bool) {
    if tab.doc.active != Some(layer) {
        tab.doc.active = Some(layer);
        tab.vsel.clear();
        tab.vnode = None;
        tab.touch();
    }
    if toggle {
        if let Some(i) = tab.vsel.iter().position(|s| *s == id) {
            tab.vsel.remove(i);
        } else {
            tab.vsel.push(id);
        }
    } else if !tab.vsel.contains(&id) {
        tab.vsel = vec![id];
        tab.vnode = None;
    }
}

/// Vektör ve dilim araçlarının tuval girdisi.
pub fn interact(tab: &mut ImageTab, resp: &egui::Response, ui: &Ui, cx: &Cx) -> VecOut {
    let mut out = VecOut::default();
    sanitize(tab);
    if cx.tool != Tool::Pen && tab.pen.is_some() {
        finish_pen(tab, &cx.opts, false, &mut out);
    }
    if resp.drag_started() {
        let press = ui.input(|i| i.pointer.press_origin());
        if let Some(p) = press.or(resp.interact_pointer_pos()) {
            drag_start(tab, cx, p, &mut out);
        }
    }
    if resp.dragged() {
        if let Some(p) = resp.interact_pointer_pos() {
            drag_move(tab, cx, p);
        }
    }
    if resp.drag_stopped() {
        drag_end(tab, cx, &mut out);
    }
    if resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            click(tab, cx, p, &mut out);
        }
    }
    if resp.double_clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            double_click(tab, cx, p, &mut out);
        }
    }
    // İmleç
    if resp.hovered() && !matches!(tab.drag, Drag::Pan) {
        if let Some(hp) = resp.hover_pos() {
            let icon = cursor_for(tab, cx, hp);
            ui.ctx().set_cursor_icon(icon);
        }
    }
    out
}

fn cursor_for(tab: &ImageTab, cx: &Cx, hp: Pos2) -> CursorIcon {
    match cx.tool {
        Tool::VSelect => {
            let h = match &tab.drag {
                Drag::Vector(v) => match v.as_ref() {
                    VecDrag::Transform { handle, .. } => Some(*handle),
                    _ => None,
                },
                _ => sel_bounds(&tab.doc, &tab.vsel).and_then(|b| handle_at(cx, b, hp)),
            };
            match h {
                Some(Handle::Scale(i, j)) => match (i, j) {
                    (0, _) => CursorIcon::ResizeVertical,
                    (_, 0) => CursorIcon::ResizeHorizontal,
                    (a, b) if a == b => CursorIcon::ResizeNwSe,
                    _ => CursorIcon::ResizeNeSw,
                },
                Some(Handle::Rotate) => CursorIcon::Alias,
                Some(Handle::Move) => CursorIcon::Move,
                None => CursorIcon::Default,
            }
        }
        Tool::Node => CursorIcon::PointingHand,
        Tool::Slice => CursorIcon::Crosshair,
        _ => CursorIcon::Crosshair,
    }
}

fn drag_start(tab: &mut ImageTab, cx: &Cx, p: Pos2, out: &mut VecOut) {
    let dp = cx.doc_pt(p);
    let tol = cx.px(4.0);
    match cx.tool {
        Tool::VSelect => {
            if let (Some(l), Some(b)) = (active_vector(&tab.doc), sel_bounds(&tab.doc, &tab.vsel)) {
                if let Some(h) = handle_at(cx, b, p) {
                    let hit_other = h == Handle::Move
                        && hit_shape(&tab.doc, dp, tol)
                            .is_some_and(|(_, s)| !tab.vsel.contains(&s));
                    if !hit_other {
                        tab.drag = Drag::Vector(Box::new(VecDrag::Transform {
                            layer: l,
                            shapes: tab.vsel.clone(),
                            start: dp,
                            bounds: b,
                            handle: h,
                            cmd: None,
                        }));
                        return;
                    }
                }
            }
            match hit_shape(&tab.doc, dp, tol) {
                Some((l, s)) => {
                    select_hit(tab, l, s, cx.mods.shift && !tab.vsel.contains(&s));
                    if let Some(b) = sel_bounds(&tab.doc, &tab.vsel) {
                        tab.drag = Drag::Vector(Box::new(VecDrag::Transform {
                            layer: l,
                            shapes: tab.vsel.clone(),
                            start: dp,
                            bounds: b,
                            handle: Handle::Move,
                            cmd: None,
                        }));
                    }
                }
                None => {
                    tab.drag = Drag::Vector(Box::new(VecDrag::Marquee {
                        start: dp,
                        cur: dp,
                        add: cx.mods.shift,
                    }));
                }
            }
        }
        Tool::Node => {
            if let Some((l, s)) = node_target(tab) {
                let subs = canvas_subpaths(s);
                let sid = s.id;
                if let Some((si, ni, part)) = hit_node(cx, &subs, p, tab.vnode) {
                    tab.vnode = Some((si, ni));
                    tab.drag = Drag::Vector(Box::new(VecDrag::Node {
                        layer: l,
                        shape: sid,
                        sub: si,
                        node: ni,
                        part,
                        start: dp,
                        orig: subs,
                        cmd: None,
                    }));
                    return;
                }
            }
            // Başka bir şekle basıldı: seç ve bütün şekli taşı
            if let Some((l, s)) = hit_shape(&tab.doc, dp, tol) {
                select_hit(tab, l, s, false);
                tab.vsel = vec![s];
                tab.vnode = None;
                if let Some(b) = sel_bounds(&tab.doc, &tab.vsel) {
                    tab.drag = Drag::Vector(Box::new(VecDrag::Transform {
                        layer: l,
                        shapes: vec![s],
                        start: dp,
                        bounds: b,
                        handle: Handle::Move,
                        cmd: None,
                    }));
                }
            }
        }
        Tool::Shape => {
            let s = snap_point(tab, cx, dp, &[]);
            tab.drag = Drag::Vector(Box::new(VecDrag::Create { start: s, cur: s }));
        }
        Tool::Pencil => {
            tab.drag = Drag::Vector(Box::new(VecDrag::Pencil { points: vec![dp] }));
        }
        Tool::Pen => {
            if pen_press(tab, cx, dp, out) {
                tab.drag = Drag::Vector(Box::new(VecDrag::PenHandle));
            }
        }
        Tool::Slice => {
            let moving = hit_slice(&tab.doc, dp).map(|i| {
                tab.slice_sel = Some(i);
                (i, (tab.doc.slices[i].x, tab.doc.slices[i].y))
            });
            if moving.is_none() {
                tab.slice_sel = None;
            }
            let s = Point::new(dp.x.round(), dp.y.round());
            tab.drag = Drag::Vector(Box::new(VecDrag::Slice { start: s, cur: s, moving }));
        }
        _ => {}
    }
}

/// Kalemle basma: düğüm ekler ya da yolu kapatır / bitirir. Yeni düğüm eklendiyse `true`.
fn pen_press(tab: &mut ImageTab, cx: &Cx, dp: Point, out: &mut VecOut) -> bool {
    let close_tol = cx.px(8.0);
    let pen = tab.pen.get_or_insert_with(PenPath::default);
    if pen.nodes.len() >= 2 && pen.nodes[0].point().distance(dp) <= close_tol {
        finish_pen(tab, &cx.opts, true, out);
        return false;
    }
    if pen.nodes.last().is_some_and(|l| l.point().distance(dp) <= cx.px(3.0)) {
        finish_pen(tab, &cx.opts, false, out);
        return false;
    }
    let p = match pen.nodes.last() {
        Some(l) if cx.mods.shift => snap45(l.point(), dp),
        _ => dp,
    };
    pen.nodes.push(Node::corner(p.x, p.y));
    tab.touch();
    true
}

fn drag_move(tab: &mut ImageTab, cx: &Cx, p: Pos2) {
    let dp = cx.doc_pt(p);
    let mut drag = std::mem::take(&mut tab.drag);
    if let Drag::Vector(v) = &mut drag {
        match v.as_mut() {
            VecDrag::Transform { layer, shapes, start, bounds, handle, cmd } => {
                let c = transform_cmd(tab, cx, shapes, *start, *bounds, *handle, dp);
                preview(tab, *layer, &c);
                *cmd = Some(c);
            }
            VecDrag::Marquee { cur, .. } => *cur = dp,
            VecDrag::Create { start, cur } => {
                let s = *start;
                *cur = if cx.opts.shape == ShapeKind::Line && cx.mods.shift {
                    snap45(s, dp)
                } else {
                    snap_point(tab, cx, dp, &[])
                };
            }
            VecDrag::Pencil { points } => {
                if points.last().is_none_or(|l| l.distance(dp) >= cx.px(1.5)) {
                    points.push(dp);
                }
            }
            VecDrag::Node { layer, shape, sub, node, part, start, orig, cmd } => {
                let mut subs = orig.clone();
                let mut delta = dp - *start;
                if let Some(n) = subs.get(*sub).and_then(|s| s.nodes.get(*node)).copied() {
                    let base = match part {
                        NodePart::Anchor => n.p,
                        NodePart::In => n.h_in.unwrap_or(n.p),
                        NodePart::Out => n.h_out.unwrap_or(n.p),
                    };
                    let target = Point::new(base[0], base[1]) + delta;
                    let snapped = snap_point(tab, cx, target, &[*shape]);
                    delta += snapped - target;
                    let nn = &mut subs[*sub].nodes[*node];
                    match part {
                        NodePart::Anchor => geom::move_node(nn, delta),
                        NodePart::In | NodePart::Out => geom::move_handle(
                            nn,
                            *part == NodePart::Out,
                            Point::new(base[0], base[1]) + delta,
                            !cx.mods.alt,
                        ),
                    }
                    let c = VectorCommand::SetNodes { shape: shape.to_string(), subpaths: subs };
                    preview(tab, *layer, &c);
                    *cmd = Some(c);
                }
            }
            VecDrag::PenHandle => {
                if let Some(n) = tab.pen.as_mut().and_then(|p| p.nodes.last_mut()) {
                    let a = n.point();
                    if a.distance(dp) > cx.px(2.0) {
                        n.h_out = Some([dp.x, dp.y]);
                        if !cx.mods.alt {
                            n.h_in = Some([2.0 * a.x - dp.x, 2.0 * a.y - dp.y]);
                        }
                        n.smooth = !cx.mods.alt;
                    }
                }
            }
            VecDrag::Slice { cur, .. } => *cur = Point::new(dp.x.round(), dp.y.round()),
        }
    }
    tab.drag = drag;
}

/// Seçim çerçevesi sürüklemesinin komutu (yakalama ve kılavuzlarla).
fn transform_cmd(
    tab: &mut ImageTab,
    cx: &Cx,
    shapes: &[ShapeId],
    start: Point,
    b: KRect,
    handle: Handle,
    cur: Point,
) -> VectorCommand {
    tab.vguides.clear();
    let snap = cx.opts.snap && !cx.mods.command;
    let s = ids(shapes);
    match handle {
        Handle::Move => {
            let mut d = cur - start;
            if cx.mods.shift {
                if d.x.abs() > d.y.abs() {
                    d.y = 0.0;
                } else {
                    d.x = 0.0;
                }
            }
            if snap {
                let t = targets(&tab.doc, shapes);
                let (sx, sy, g) = snap_box(&t, b + d, cx.px(6.0));
                d.x += sx;
                d.y += sy;
                tab.vguides = g;
            }
            VectorCommand::TransformShapes {
                shapes: s,
                dx: d.x,
                dy: d.y,
                sx: 1.0,
                sy: 1.0,
                rotate: 0.0,
                origin: None,
            }
        }
        Handle::Scale(i, j) => {
            let c = b.center();
            let hx = if i > 0 { b.x1 } else { b.x0 };
            let hy = if j > 0 { b.y1 } else { b.y0 };
            let ax = if cx.mods.alt {
                c.x
            } else if i > 0 {
                b.x0
            } else {
                b.x1
            };
            let ay = if cx.mods.alt {
                c.y
            } else if j > 0 {
                b.y0
            } else {
                b.y1
            };
            let d = cur - start;
            let mut nhx = hx + d.x;
            let mut nhy = hy + d.y;
            if snap {
                let t = targets(&tab.doc, shapes);
                let tol = cx.px(6.0);
                if i != 0 {
                    if let Some((dd, at)) = snap_axis(&[nhx], &t.xs, tol) {
                        nhx += dd;
                        tab.vguides.push(Guide { vertical: true, at });
                    }
                }
                if j != 0 {
                    if let Some((dd, at)) = snap_axis(&[nhy], &t.ys, tol) {
                        nhy += dd;
                        tab.vguides.push(Guide { vertical: false, at });
                    }
                }
            }
            let ratio = |n: f64, h: f64, a: f64| {
                let den = h - a;
                if den.abs() < 1e-9 { 1.0 } else { (n - a) / den }
            };
            let mut sx = if i != 0 { ratio(nhx, hx, ax) } else { 1.0 };
            let mut sy = if j != 0 { ratio(nhy, hy, ay) } else { 1.0 };
            if cx.mods.shift && i != 0 && j != 0 {
                let m = sx.abs().max(sy.abs());
                sx = m * sx.signum();
                sy = m * sy.signum();
            }
            let fix =
                |v: f64| if v.abs() < 0.01 { 0.01 * if v < 0.0 { -1.0 } else { 1.0 } } else { v };
            VectorCommand::TransformShapes {
                shapes: s,
                dx: 0.0,
                dy: 0.0,
                sx: fix(sx),
                sy: fix(sy),
                rotate: 0.0,
                origin: Some([ax, ay]),
            }
        }
        Handle::Rotate => {
            let c = b.center();
            let a0 = (start.y - c.y).atan2(start.x - c.x);
            let a1 = (cur.y - c.y).atan2(cur.x - c.x);
            let mut deg = (a1 - a0).to_degrees();
            if cx.mods.shift {
                deg = (deg / 15.0).round() * 15.0;
            }
            VectorCommand::TransformShapes {
                shapes: s,
                dx: 0.0,
                dy: 0.0,
                sx: 1.0,
                sy: 1.0,
                rotate: deg,
                origin: Some([c.x, c.y]),
            }
        }
    }
}

fn drag_end(tab: &mut ImageTab, cx: &Cx, out: &mut VecOut) {
    let drag = std::mem::take(&mut tab.drag);
    let Drag::Vector(v) = drag else {
        tab.drag = drag;
        return;
    };
    tab.vguides.clear();
    match *v {
        VecDrag::Transform { layer, cmd, .. } | VecDrag::Node { layer, cmd, .. } => {
            tab.preview = None;
            tab.touch();
            if let Some(c) = cmd {
                out.cmds.push(ImageCommand::Vector {
                    layer: Some(layer.to_string()),
                    commands: vec![c],
                });
            }
        }
        VecDrag::Marquee { start, cur, add } => {
            let r = KRect::from_points(start, cur);
            if r.width() < cx.px(2.0) && r.height() < cx.px(2.0) {
                if !add {
                    tab.vsel.clear();
                }
                return;
            }
            let overlaps = |b: KRect| b.x0 <= r.x1 && b.x1 >= r.x0 && b.y0 <= r.y1 && b.y1 >= r.y0;
            let pick = |doc: &ImageDoc, l: LayerId| -> Vec<ShapeId> {
                shapes_of(doc, l)
                    .iter()
                    .filter(|s| s.visible && !s.locked && overlaps(s.bounds()))
                    .map(|s| s.id)
                    .collect()
            };
            let layer =
                active_vector(&tab.doc).filter(|l| !pick(&tab.doc, *l).is_empty()).or_else(|| {
                    tab.doc.flat().iter().rev().find_map(|(_, l)| {
                        (l.visible
                            && !l.locked
                            && matches!(l.kind, LayerKind::Vector(_))
                            && !pick(&tab.doc, l.id).is_empty())
                        .then_some(l.id)
                    })
                });
            let Some(l) = layer else {
                if !add {
                    tab.vsel.clear();
                }
                return;
            };
            let found = pick(&tab.doc, l);
            if tab.doc.active != Some(l) {
                tab.doc.active = Some(l);
                tab.vsel.clear();
            }
            if !add {
                tab.vsel.clear();
            }
            for id in found {
                if !tab.vsel.contains(&id) {
                    tab.vsel.push(id);
                }
            }
            tab.vnode = None;
        }
        VecDrag::Create { start, cur } => {
            if start.distance(cur) < cx.px(3.0) {
                return;
            }
            let g = shape_geometry(cx.opts.shape, &cx.opts, start, cur, cx.mods);
            let open = matches!(g, Geometry::Line { .. });
            create(tab, &cx.opts, g, open, out);
        }
        VecDrag::Pencil { points } => {
            if points.len() < 2 {
                return;
            }
            let closed = points.len() > 4
                && points[0].distance(*points.last().expect("az önce")) <= cx.px(10.0);
            let acc = (cx.opts.pencil_smooth as f64).max(0.1) / cx.zoom as f64;
            let sub = geom::fit_freehand(&points, acc, closed);
            if sub.nodes.len() < 2 {
                return;
            }
            create(tab, &cx.opts, Geometry::Path { subpaths: vec![sub] }, !closed, out);
        }
        VecDrag::PenHandle => {}
        VecDrag::Slice { start, cur, moving } => match moving {
            Some((i, (x, y))) => {
                let (dx, dy) = ((cur.x - start.x) as i32, (cur.y - start.y) as i32);
                if (dx, dy) != (0, 0) {
                    if let Some(s) = tab.doc.slices.get(i) {
                        out.cmds.push(ImageCommand::SetSlice {
                            slice: s.name.clone(),
                            patch: SlicePatch {
                                x: Some(x + dx),
                                y: Some(y + dy),
                                ..Default::default()
                            },
                        });
                    }
                }
            }
            None => {
                let r = KRect::from_points(start, cur);
                if r.width() >= 1.0 && r.height() >= 1.0 {
                    out.cmds.push(ImageCommand::AddSlice {
                        name: None,
                        x: r.x0 as i32,
                        y: r.y0 as i32,
                        w: r.width() as i32,
                        h: r.height() as i32,
                        layer: None,
                        scales: None,
                        format: None,
                    });
                    tab.slice_sel = Some(tab.doc.slices.len());
                }
            }
        },
    }
}

fn click(tab: &mut ImageTab, cx: &Cx, p: Pos2, out: &mut VecOut) {
    let dp = cx.doc_pt(p);
    let tol = cx.px(4.0);
    match cx.tool {
        Tool::VSelect => match hit_shape(&tab.doc, dp, tol) {
            Some((l, s)) => {
                if cx.mods.shift {
                    select_hit(tab, l, s, true);
                } else {
                    select_hit(tab, l, s, false);
                    tab.vsel = vec![s];
                }
            }
            None if !cx.mods.shift => {
                tab.vsel.clear();
                tab.vnode = None;
            }
            None => {}
        },
        Tool::Node => {
            if let Some((_, s)) = node_target(tab) {
                let subs = canvas_subpaths(s);
                if let Some((si, ni, _)) = hit_node(cx, &subs, p, tab.vnode) {
                    tab.vnode = Some((si, ni));
                    return;
                }
            }
            match hit_shape(&tab.doc, dp, tol) {
                Some((l, s)) => {
                    select_hit(tab, l, s, false);
                    tab.vsel = vec![s];
                    tab.vnode = None;
                }
                None => tab.vnode = None,
            }
        }
        Tool::Pen => {
            pen_press(tab, cx, dp, out);
        }
        Tool::Shape => {
            // Tıklama: 100 px'lik şekil, tıklanan nokta merkezde
            let o = &cx.opts;
            let half = 50.0;
            let g = match o.shape {
                ShapeKind::Line => {
                    Geometry::Line { x1: dp.x - half, y1: dp.y, x2: dp.x + half, y2: dp.y }
                }
                k => shape_geometry(
                    k,
                    o,
                    if matches!(k, ShapeKind::Polygon | ShapeKind::Star) {
                        dp
                    } else {
                        Point::new(dp.x - half, dp.y - half)
                    },
                    if matches!(k, ShapeKind::Polygon | ShapeKind::Star) {
                        Point::new(dp.x, dp.y - half)
                    } else {
                        Point::new(dp.x + half, dp.y + half)
                    },
                    Modifiers::NONE,
                ),
            };
            let open = matches!(g, Geometry::Line { .. });
            create(tab, &cx.opts, g, open, out);
        }
        Tool::Slice => tab.slice_sel = hit_slice(&tab.doc, dp),
        _ => {}
    }
}

fn double_click(tab: &mut ImageTab, cx: &Cx, p: Pos2, out: &mut VecOut) {
    let dp = cx.doc_pt(p);
    match cx.tool {
        Tool::VSelect => {
            if hit_shape(&tab.doc, dp, cx.px(4.0)).is_some() && tab.vsel.len() == 1 {
                out.tool = Some(Tool::Node);
            }
        }
        Tool::Node => {
            let Some((l, s)) = node_target(tab) else { return };
            let sid = s.id;
            let mut subs = canvas_subpaths(s);
            let changed = match hit_node(cx, &subs, p, tab.vnode) {
                Some((si, ni, NodePart::Anchor)) => {
                    geom::toggle_smooth(&mut subs[si], ni);
                    tab.vnode = Some((si, ni));
                    true
                }
                Some(_) => false,
                None => match geom::nearest_segment(&subs, dp) {
                    Some((si, seg, t, d)) if d <= cx.px(5.0) => {
                        match geom::insert_node(&mut subs[si], seg, t) {
                            Some(ni) => {
                                tab.vnode = Some((si, ni));
                                true
                            }
                            None => false,
                        }
                    }
                    _ => false,
                },
            };
            if changed {
                out.cmds.push(ImageCommand::Vector {
                    layer: Some(l.to_string()),
                    commands: vec![VectorCommand::SetNodes {
                        shape: sid.to_string(),
                        subpaths: subs,
                    }],
                });
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// Çizim

fn guide_color() -> Color32 {
    Color32::from_rgb(236, 64, 200)
}

/// Yolu ekran çoklu çizgilerine çevirir.
fn path_lines(path: &BezPath, cx: &Cx) -> Vec<Vec<Pos2>> {
    let mut out: Vec<Vec<Pos2>> = Vec::new();
    let mut cur: Vec<Pos2> = Vec::new();
    let tol = cx.px(0.3).max(1e-4);
    kurbo::flatten(path.iter(), tol, |el| match el {
        PathEl::MoveTo(p) => {
            if cur.len() > 1 {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
            cur.push(cx.scr(p));
        }
        PathEl::LineTo(p) => cur.push(cx.scr(p)),
        PathEl::ClosePath => {
            if let Some(f) = cur.first().copied() {
                cur.push(f);
            }
        }
        _ => {}
    });
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

fn draw_path(painter: &egui::Painter, path: &BezPath, cx: &Cx, stroke: Stroke) {
    for line in path_lines(path, cx) {
        painter.add(egui::Shape::line(line, stroke));
    }
}

fn draw_box(painter: &egui::Painter, r: Rect) {
    painter.rect_stroke(r, 0.0, Stroke::new(1.0, theme::accent()), egui::StrokeKind::Middle);
}

fn draw_handle(painter: &egui::Painter, p: Pos2, filled: bool) {
    let r = Rect::from_center_size(p, vec2(7.0, 7.0));
    painter.rect_filled(r, 1.0, if filled { theme::accent() } else { Color32::WHITE });
    painter.rect_stroke(r, 1.0, Stroke::new(1.0, theme::accent()), egui::StrokeKind::Middle);
}

/// Araç katmanı: seçim çerçevesi, düğümler, kalem önizlemesi, kılavuzlar, dilimler.
pub fn paint(
    tab: &ImageTab,
    painter: &egui::Painter,
    cx: &Cx,
    hover: Option<Pos2>,
    show_slices: bool,
) {
    let doc = tab.shown();
    let accent = theme::accent();
    let dragging = matches!(tab.drag, Drag::Vector(_));
    if show_slices {
        paint_slices(tab, painter, cx);
    }
    if !cx.tool.is_vector() {
        return;
    }
    // Üzerine gelinen şekil
    if !dragging {
        if let Some(hp) = hover {
            if let Some((l, id)) = hit_shape(doc, cx.doc_pt(hp), cx.px(4.0)) {
                if !(Some(l) == active_vector(doc) && tab.vsel.contains(&id)) {
                    if let Some(s) = shapes_of(doc, l).iter().find(|s| s.id == id) {
                        draw_path(
                            painter,
                            &s.path(),
                            cx,
                            Stroke::new(1.0, accent.gamma_multiply(0.7)),
                        );
                    }
                }
            }
        }
    }
    // Seçili şekiller
    let sel = selected_shapes(doc, &tab.vsel);
    for s in &sel {
        draw_path(painter, &s.path(), cx, Stroke::new(1.0, accent));
    }
    if cx.tool == Tool::VSelect {
        if let Some(b) = geom::union_bounds(sel.iter().copied()) {
            let r = cx.scr_rect(b);
            draw_box(painter, r);
            for (i, j) in HANDLES {
                draw_handle(painter, handle_pos(r, i, j), false);
            }
        }
    }
    if cx.tool == Tool::Node {
        if let Some(s) = sel.first() {
            let subs = canvas_subpaths(s);
            let total: usize = subs.iter().map(|s| s.nodes.len()).sum();
            for (si, sp) in subs.iter().enumerate() {
                for (ni, n) in sp.nodes.iter().enumerate() {
                    let a = cx.scr(n.point());
                    if handles_shown(total, tab.vnode, si, ni) {
                        for h in [n.h_in, n.h_out].into_iter().flatten() {
                            let hp = cx.scr(Point::new(h[0], h[1]));
                            painter.line_segment([a, hp], Stroke::new(1.0, accent));
                            painter.circle_filled(hp, 3.5, Color32::WHITE);
                            painter.circle_stroke(hp, 3.5, Stroke::new(1.0, accent));
                        }
                    }
                    draw_handle(painter, a, tab.vnode == Some((si, ni)));
                }
            }
        }
    }
    // Kalem
    if let Some(pen) = &tab.pen {
        let mut nodes = pen.nodes.clone();
        if cx.opts.pen_curvature {
            curvature_handles(&mut nodes, false);
        }
        if nodes.len() >= 2 {
            let path = geom::subpaths_to_path(&[Subpath { nodes: nodes.clone(), closed: false }]);
            draw_path(painter, &path, cx, Stroke::new(1.5, accent));
        }
        if let (Some(last), Some(hp), false) = (nodes.last(), hover, dragging) {
            let mut rubber = vec![*last, Node::corner(0.0, 0.0)];
            let p = cx.doc_pt(hp);
            rubber[1].p = [p.x, p.y];
            let path = geom::subpaths_to_path(&[Subpath { nodes: rubber, closed: false }]);
            draw_path(painter, &path, cx, Stroke::new(1.0, accent.gamma_multiply(0.6)));
        }
        for (i, n) in nodes.iter().enumerate() {
            let a = cx.scr(n.point());
            if let Some(h) = n.h_out.filter(|_| i + 1 == nodes.len() && !cx.opts.pen_curvature) {
                let hp = cx.scr(Point::new(h[0], h[1]));
                painter.line_segment([a, hp], Stroke::new(1.0, accent));
                painter.circle_filled(hp, 3.0, accent);
            }
            draw_handle(painter, a, i == 0);
        }
    }
    // Sürükleme katmanları
    if let Drag::Vector(v) = &tab.drag {
        match v.as_ref() {
            VecDrag::Marquee { start, cur, .. } => {
                let r = cx.scr_rect(KRect::from_points(*start, *cur));
                painter.rect_filled(r, 0.0, accent.gamma_multiply(0.12));
                draw_box(painter, r);
            }
            VecDrag::Create { start, cur } => {
                let g = shape_geometry(cx.opts.shape, &cx.opts, *start, *cur, cx.mods);
                let s = Shape::new("", g);
                draw_path(painter, &s.path(), cx, Stroke::new(1.5, accent));
            }
            VecDrag::Pencil { points } => {
                let pts: Vec<Pos2> = points.iter().map(|p| cx.scr(*p)).collect();
                painter.add(egui::Shape::line(pts, Stroke::new(1.5, accent)));
            }
            _ => {}
        }
    }
    // Akıllı kılavuzlar
    let full = cx.scr_rect(KRect::new(0.0, 0.0, doc.width as f64, doc.height as f64));
    for g in &tab.vguides {
        let s = Stroke::new(1.0, guide_color());
        if g.vertical {
            let x = cx.scr(Point::new(g.at, 0.0)).x;
            painter.line_segment([pos2(x, full.min.y - 2000.0), pos2(x, full.max.y + 2000.0)], s);
        } else {
            let y = cx.scr(Point::new(0.0, g.at)).y;
            painter.line_segment([pos2(full.min.x - 2000.0, y), pos2(full.max.x + 2000.0, y)], s);
        }
    }
}

fn paint_slices(tab: &ImageTab, painter: &egui::Painter, cx: &Cx) {
    let doc = tab.shown();
    let (moving, live) = match &tab.drag {
        Drag::Vector(v) => match v.as_ref() {
            VecDrag::Slice { start, cur, moving } => {
                (moving.map(|m| m.0), Some((*start, *cur, *moving)))
            }
            _ => (None, None),
        },
        _ => (None, None),
    };
    let col = Color32::from_rgb(255, 170, 0);
    for (i, s) in doc.slices.iter().enumerate() {
        if moving == Some(i) {
            continue;
        }
        let r =
            cx.scr_rect(KRect::new(s.x as f64, s.y as f64, (s.x + s.w) as f64, (s.y + s.h) as f64));
        let on = tab.slice_sel == Some(i);
        painter.rect_stroke(
            r,
            0.0,
            Stroke::new(if on { 2.0 } else { 1.0 }, col),
            egui::StrokeKind::Middle,
        );
        let scales: Vec<String> = s.scales.iter().map(|v| format!("{v}x")).collect();
        let label = format!("{}  {} · {}", s.name, scales.join(" "), s.format.to_uppercase());
        let font = egui::FontId::proportional(theme::SIZE_SMALL);
        let galley = painter.layout_no_wrap(label, font, Color32::BLACK);
        let bg = Rect::from_min_size(
            r.min - vec2(0.0, galley.size().y + 4.0),
            galley.size() + vec2(8.0, 4.0),
        );
        painter.rect_filled(bg, 2.0, col);
        painter.galley(bg.min + vec2(4.0, 2.0), galley, Color32::BLACK);
    }
    if let Some((start, cur, moving)) = live {
        let r = match moving.and_then(|(i, _)| doc.slices.get(i)) {
            Some(s) => {
                let (dx, dy) = ((cur.x - start.x).trunc(), (cur.y - start.y).trunc());
                KRect::new(
                    s.x as f64 + dx,
                    s.y as f64 + dy,
                    (s.x + s.w) as f64 + dx,
                    (s.y + s.h) as f64 + dy,
                )
            }
            None => KRect::from_points(start, cur),
        };
        let sr = cx.scr_rect(r);
        painter.rect_filled(sr, 0.0, col.gamma_multiply(0.15));
        painter.rect_stroke(sr, 0.0, Stroke::new(2.0, col), egui::StrokeKind::Middle);
    }
}

// ---------------------------------------------------------------------------------------------
// Uygulama düzeyi: menü, kısayollar, araç seçenekleri

impl ReginaApp {
    /// Etkin vektör katmanında vektör komutları; komut sonuçlarını döndürür.
    pub(crate) fn vector_run(
        &mut self,
        commands: Vec<VectorCommand>,
    ) -> Option<Vec<serde_json::Value>> {
        let tab = self.img.tab()?;
        let Some(l) = active_vector(&tab.doc) else {
            self.toasts.info(tr("Etkin katman vektör değil"));
            return None;
        };
        let res =
            self.image_run(vec![ImageCommand::Vector { layer: Some(l.to_string()), commands }])?;
        res.first().and_then(|v| v["results"].as_array().cloned())
    }

    /// Seçili şekillerin kimlikleri (boşsa bildirir).
    pub(crate) fn vector_selection(&mut self, min: usize) -> Option<Vec<String>> {
        let sel = self.img.tab().map(|t| ids(&t.vsel)).unwrap_or_default();
        if sel.len() < min.max(1) {
            self.toasts.info(if min > 1 {
                tr("En az iki şekil seçin")
            } else {
                tr("Önce şekil seçin")
            });
            return None;
        }
        Some(sel)
    }

    pub(crate) fn vector_boolean(&mut self, mode: BoolOp) {
        let Some(shapes) = self.vector_selection(2) else { return };
        let res = self.vector_run(vec![VectorCommand::Boolean { shapes, mode, name: None }]);
        // Sonuç en alttaki şeklin yerini alır: seçim sonuç olur
        let id = res.as_ref().and_then(|r| r.first()).and_then(|v| parse_shape_id(&v["shape"]));
        if let (Some(t), Some(id)) = (self.img.tab_mut(), id) {
            t.vsel = vec![id];
            t.vnode = None;
        }
    }

    pub(crate) fn vector_align(&mut self, align: Align) {
        let Some(shapes) = self.vector_selection(1) else { return };
        let to = if shapes.len() == 1 { AlignTo::Canvas } else { AlignTo::Selection };
        self.vector_run(vec![VectorCommand::Align { shapes, align, to }]);
    }

    pub(crate) fn vector_distribute(&mut self, axis: Axis) {
        let n = self.img.tab().map(|t| t.vsel.len()).unwrap_or(0);
        if n < 3 {
            self.toasts.info(tr("Dağıtmak için en az üç şekil seçin"));
            return;
        }
        let Some(shapes) = self.vector_selection(3) else { return };
        self.vector_run(vec![VectorCommand::Distribute { shapes, axis }]);
    }

    pub(crate) fn vector_arrange(&mut self, to: Arrange) {
        let Some(shapes) = self.vector_selection(1) else { return };
        // En üste / öne: üstteki şekil önce; en alta / geriye: alttaki önce (sıra korunur)
        let mut list = shapes;
        if matches!(to, Arrange::Back | Arrange::Forward) {
            list.reverse();
        }
        let cmds = list.into_iter().map(|shape| VectorCommand::Arrange { shape, to }).collect();
        self.vector_run(cmds);
    }

    pub(crate) fn vector_simple(&mut self, make: impl FnOnce(Vec<String>) -> VectorCommand) {
        let Some(shapes) = self.vector_selection(1) else { return };
        self.vector_run(vec![make(shapes)]);
    }

    /// Delete: seçili düğümü (düğüm aracı) ya da şekilleri siler.
    pub(crate) fn vector_delete(&mut self) -> bool {
        let tool = self.img.tool;
        let Some(tab) = self.img.tab_mut() else { return false };
        sanitize(tab);
        if tab.vsel.is_empty() {
            return false;
        }
        if tool == Tool::Node {
            if let (Some((si, ni)), Some((l, s))) = (tab.vnode, node_target(tab)) {
                let mut subs = canvas_subpaths(s);
                let sid = s.id;
                let ok = subs.get_mut(si).is_some_and(|sp| geom::delete_node(sp, ni));
                if ok {
                    tab.vnode = None;
                    self.image_run1(ImageCommand::Vector {
                        layer: Some(l.to_string()),
                        commands: vec![VectorCommand::SetNodes {
                            shape: sid.to_string(),
                            subpaths: subs,
                        }],
                    });
                    return true;
                }
            }
        }
        let shapes = ids(&tab.vsel);
        tab.vsel.clear();
        tab.vnode = None;
        self.vector_run(vec![VectorCommand::DeleteShapes { shapes }]);
        true
    }

    pub(crate) fn vector_duplicate(&mut self) {
        let Some(shapes) = self.vector_selection(1) else { return };
        let res =
            self.vector_run(vec![VectorCommand::DuplicateShapes { shapes, dx: 10.0, dy: 10.0 }]);
        // Kopyalar seçilir
        let new: Vec<ShapeId> = res
            .as_ref()
            .and_then(|r| r.first())
            .and_then(|v| v["shapes"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(parse_shape_id)
            .collect();
        if let Some(t) = self.img.tab_mut() {
            if !new.is_empty() {
                t.vsel = new;
                t.vnode = None;
            }
        }
    }

    pub(crate) fn vector_select_all(&mut self) -> bool {
        let Some(tab) = self.img.tab_mut() else { return false };
        let Some(l) = active_vector(&tab.doc) else { return false };
        tab.vsel = shapes_of(&tab.doc, l).iter().filter(|s| !s.locked).map(|s| s.id).collect();
        tab.vnode = None;
        true
    }

    pub(crate) fn vector_copy(&mut self, cut: bool) -> bool {
        let Some(tab) = self.img.tab() else { return false };
        let shapes: Vec<Shape> =
            selected_shapes(&tab.doc, &tab.vsel).into_iter().cloned().collect();
        if shapes.is_empty() {
            return false;
        }
        self.img.vclip = shapes;
        if cut {
            self.vector_delete();
        }
        true
    }

    pub(crate) fn vector_paste(&mut self) -> bool {
        if self.img.vclip.is_empty() {
            return false;
        }
        let cmds: Vec<VectorCommand> = self
            .img
            .vclip
            .iter()
            .map(|s| VectorCommand::AddShape {
                geometry: s.geometry.clone(),
                name: Some(s.name.clone()),
                fill: None,
                stroke: None,
                stroke_width: None,
                fills: Some(s.fills.clone()),
                strokes: Some(s.strokes.clone()),
                opacity: Some(s.opacity),
                transform: Some(s.transform),
            })
            .collect();
        let Some(tab) = self.img.tab_mut() else { return false };
        let layer = active_vector(&tab.doc).map(|l| l.to_string());
        match tab.run(vec![ImageCommand::Vector { layer, commands: cmds }]) {
            Ok(res) => {
                let new: Vec<ShapeId> = res
                    .first()
                    .and_then(|v| v["results"].as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|r| parse_shape_id(&r["shape"]))
                    .collect();
                tab.vsel = new;
                tab.vnode = None;
            }
            Err(e) => self.toasts.warn(tr_str(&e)),
        }
        true
    }

    fn vector_nudge(&mut self, dx: f64, dy: f64) -> bool {
        let Some(tab) = self.img.tab() else { return false };
        if tab.vsel.is_empty() {
            return false;
        }
        let shapes = ids(&tab.vsel);
        self.vector_run(vec![VectorCommand::TransformShapes {
            shapes,
            dx,
            dy,
            sx: 1.0,
            sy: 1.0,
            rotate: 0.0,
            origin: None,
        }]);
        true
    }

    /// Kalemi bitirir (Enter / Esc).
    pub(crate) fn vector_finish_pen(&mut self, closed: bool) -> bool {
        let opts = self.img.opts.clone();
        let Some(tab) = self.img.tab_mut() else { return false };
        if tab.pen.is_none() {
            return false;
        }
        let mut out = VecOut::default();
        finish_pen(tab, &opts, closed, &mut out);
        if let Some(w) = out.warn {
            self.toasts.warn(tr_str(&w));
        }
        true
    }

    /// Vektör persona'sının tuşları (Ctrl'siz). İşlenirse `true`.
    pub(crate) fn vector_plain_key(&mut self, key: Key, m: Modifiers) -> bool {
        let tool = self.img.tool;
        if !tool.is_vector() {
            return false;
        }
        match key {
            Key::Enter if tool == Tool::Pen => self.vector_finish_pen(false),
            Key::Escape => {
                if self.vector_finish_pen(false) {
                    return true;
                }
                let Some(t) = self.img.tab_mut() else { return false };
                if t.vnode.take().is_none() {
                    t.vsel.clear();
                }
                true
            }
            Key::Delete | Key::Backspace => self.vector_delete(),
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                let s = if m.shift { 10.0 } else { 1.0 };
                let (dx, dy) = match key {
                    Key::ArrowLeft => (-s, 0.0),
                    Key::ArrowRight => (s, 0.0),
                    Key::ArrowUp => (0.0, -s),
                    _ => (0.0, s),
                };
                self.vector_nudge(dx, dy)
            }
            _ => false,
        }
    }

    /// Vektör persona'sının Ctrl kısayolları. İşlenirse `true`.
    pub(crate) fn vector_ctrl_key(&mut self, key: Key, m: Modifiers) -> bool {
        if !self.img.tool.is_vector() {
            return false;
        }
        let has_sel = self.img.tab().is_some_and(|t| !t.vsel.is_empty());
        match key {
            Key::A => self.vector_select_all(),
            Key::C => self.vector_copy(false),
            Key::X => self.vector_copy(true),
            Key::V => self.vector_paste(),
            Key::J if has_sel => {
                self.vector_duplicate();
                true
            }
            Key::CloseBracket if has_sel => {
                self.vector_arrange(if m.shift { Arrange::Front } else { Arrange::Forward });
                true
            }
            Key::OpenBracket if has_sel => {
                self.vector_arrange(if m.shift { Arrange::Back } else { Arrange::Backward });
                true
            }
            _ => false,
        }
    }

    /// SVG dosyasını yeni vektör katmanı olarak içe aktarır.
    pub(crate) fn import_svg_dialog(&mut self) {
        let dlg = crate::fsdialog::FileDialog::new()
            .set_title(tr("SVG içe aktar"))
            .add_filter("SVG", &["svg", "svgz"]);
        if let Some(p) = dlg.pick_file() {
            self.img.persona = Persona::Vector;
            self.img.tool = Tool::VSelect;
            self.image_run1(ImageCommand::ImportSvg { path: p.display().to_string(), name: None });
        }
    }

    /// Dilimleri bir klasöre yazar.
    pub(crate) fn export_slices_dialog(&mut self) {
        let Some(tab) = self.img.tab() else { return };
        if tab.doc.slices.is_empty() {
            self.toasts.info(tr("Belgede dilim yok: Dilim aracıyla tuvalde sürükleyin"));
            return;
        }
        let Some(dir) =
            crate::fsdialog::FileDialog::new().set_title(tr("Dilimleri dışa aktar")).pick_folder()
        else {
            return;
        };
        match regina_image::file::export_slices(&tab.doc, &dir) {
            Ok(files) => {
                self.last_export = Some(dir);
                self.toasts.success(format!("{} {}", files.len(), tr("dosya dışa aktarıldı")));
            }
            Err(e) => self.toasts.error(format!("{}: {}", tr("Dışa aktarılamadı"), tr_str(&e))),
        }
    }

    /// Persona değiştirir: araç kutusu o persona'nın ilk aracına geçer.
    pub(crate) fn set_persona(&mut self, p: Persona) {
        if self.img.persona == p {
            return;
        }
        self.vector_finish_pen(false);
        self.img.persona = p;
        if !p.tools().contains(&self.img.tool) {
            self.img.tool = p.tools()[0];
        }
    }

    /// "Vektör" menüsü.
    pub(crate) fn image_vector_menu(&mut self, ui: &mut Ui) {
        use crate::widgets::{MenuItem as Mi, submenu};
        if Mi::new(tr("Yeni vektör katmanı")).icon(icons::VECTOR_LAYER).show(ui) {
            self.set_persona(Persona::Vector);
            self.image_run1(ImageCommand::AddVectorLayer { name: None });
        }
        if Mi::new(tr("SVG içe aktar…")).icon(icons::IMPORT).show(ui) {
            self.import_svg_dialog();
        }
        ui.separator();
        submenu(ui, icons::BOOL_UNION, tr("Boole işlemleri"), |ui| {
            for (op, icon) in [
                (BoolOp::Union, icons::BOOL_UNION),
                (BoolOp::Subtract, icons::BOOL_SUBTRACT),
                (BoolOp::Intersect, icons::BOOL_INTERSECT),
                (BoolOp::Exclude, icons::BOOL_EXCLUDE),
            ] {
                if Mi::new(tr(op.label())).icon(icon).show(ui) {
                    self.vector_boolean(op);
                }
            }
        });
        submenu(ui, icons::ALIGN_LEFT, tr("Hizala"), |ui| {
            for (a, icon) in align_icons() {
                if Mi::new(tr(a.label())).icon(icon).show(ui) {
                    self.vector_align(a);
                }
            }
            ui.separator();
            if Mi::new(tr("Yatayda dağıt")).icon(icons::DISTRIBUTE_H).show(ui) {
                self.vector_distribute(Axis::Horizontal);
            }
            if Mi::new(tr("Dikeyde dağıt")).icon(icons::DISTRIBUTE_V).show(ui) {
                self.vector_distribute(Axis::Vertical);
            }
        });
        submenu(ui, "", tr("Şekil sırası"), |ui| {
            for (label, to, key) in [
                (tr("En öne getir"), Arrange::Front, "Ctrl+Shift+]"),
                (tr("Öne getir"), Arrange::Forward, "Ctrl+]"),
                (tr("Geriye gönder"), Arrange::Backward, "Ctrl+["),
                (tr("En geriye gönder"), Arrange::Back, "Ctrl+Shift+["),
            ] {
                if Mi::new(label).shortcut(key).show(ui) {
                    self.vector_arrange(to);
                }
            }
        });
        ui.separator();
        if Mi::new(tr("Şekilleri çoğalt")).icon(icons::COPY).shortcut("Ctrl+J").show(ui) {
            self.vector_duplicate();
        }
        if Mi::new(tr("Yatay çevir")).icon(icons::FLIP_H).show(ui) {
            self.vector_simple(|shapes| VectorCommand::Flip { shapes, horizontal: true });
        }
        if Mi::new(tr("Dikey çevir")).icon(icons::FLIP_V).show(ui) {
            self.vector_simple(|shapes| VectorCommand::Flip { shapes, horizontal: false });
        }
        if Mi::new(tr("Yola dönüştür")).icon(icons::TOOL_NODE).show(ui) {
            self.vector_simple(|shapes| VectorCommand::ConvertToPath { shapes });
        }
        if Mi::new(tr("Çizgiyi dış hatta çevir")).show(ui) {
            self.vector_simple(|shapes| VectorCommand::OutlineStroke { shapes });
        }
        if Mi::new(tr("Şekilleri sil")).icon(icons::DELETE).shortcut("Delete").show(ui) {
            self.vector_delete();
        }
        ui.separator();
        if Mi::new(tr("Dilimleri dışa aktar…")).icon(icons::EXPORT).show(ui) {
            self.export_slices_dialog();
        }
    }

    /// Vektör / dilim araçlarının seçenek çubuğu.
    pub(crate) fn vector_options_ui(&mut self, ui: &mut Ui, tool: Tool) {
        use crate::widgets::{self, UiExt};
        use egui::RichText;
        let hint = |ui: &mut Ui, text: &'static str| {
            ui.label(RichText::new(tr(text)).color(theme::text_dim()));
        };
        match tool {
            Tool::VSelect => {
                let n = self.img.tab().map(|t| t.vsel.len()).unwrap_or(0);
                if n == 0 {
                    hint(ui, "Şekle tıklayın; Shift ekler, sürükleyerek çerçeveyle seçin");
                } else {
                    for (a, icon) in align_icons() {
                        if widgets::icon_small(ui, icon, tr(a.label())).clicked() {
                            self.vector_align(a);
                        }
                    }
                    if widgets::icon_small(ui, icons::DISTRIBUTE_H, tr("Yatayda dağıt")).clicked()
                    {
                        self.vector_distribute(Axis::Horizontal);
                    }
                    if widgets::icon_small(ui, icons::DISTRIBUTE_V, tr("Dikeyde dağıt")).clicked()
                    {
                        self.vector_distribute(Axis::Vertical);
                    }
                    ui.separator();
                    for (op, icon) in [
                        (BoolOp::Union, icons::BOOL_UNION),
                        (BoolOp::Subtract, icons::BOOL_SUBTRACT),
                        (BoolOp::Intersect, icons::BOOL_INTERSECT),
                        (BoolOp::Exclude, icons::BOOL_EXCLUDE),
                    ] {
                        if widgets::icon_small(ui, icon, tr(op.label())).clicked() {
                            self.vector_boolean(op);
                        }
                    }
                }
                ui.separator();
                snap_toggle(ui, &mut self.img.opts.snap);
            }
            Tool::Node => {
                hint(
                    ui,
                    "Düğümü / tutamağı sürükleyin (Alt: tutamakları ayır); çift tıklama: düğüm ekle, köşe / yumuşak geçişi; Delete: düğümü sil",
                );
                ui.separator();
                snap_toggle(ui, &mut self.img.opts.snap);
            }
            Tool::Shape | Tool::Pen | Tool::Pencil => {
                let o = &mut self.img.opts;
                if tool == Tool::Shape {
                    for k in ShapeKind::ALL {
                        if widgets::icon_toggle(ui, o.shape == k, k.icon(), k.label()).clicked() {
                            o.shape = k;
                        }
                    }
                    ui.separator();
                    match o.shape {
                        ShapeKind::Rect => {
                            let l = ui.label(tr("Köşe"));
                            ui.num(widgets::dv(&mut o.corner).range(0.0..=1000.0).suffix(" px"))
                                .labelled_by(l.id);
                        }
                        ShapeKind::Polygon => {
                            let l = ui.label(tr("Kenar"));
                            ui.num(widgets::dv(&mut o.sides).range(3..=64)).labelled_by(l.id);
                        }
                        ShapeKind::Star => {
                            let l = ui.label(tr("Köşe sayısı"));
                            ui.num(widgets::dv(&mut o.star_points).range(3..=64)).labelled_by(l.id);
                            let mut r = o.star_ratio * 100.0;
                            let l = ui.label(tr("İç yarıçap"));
                            if ui
                                .num(widgets::dv(&mut r).range(5.0..=95.0).suffix("%"))
                                .labelled_by(l.id)
                                .changed()
                            {
                                o.star_ratio = r / 100.0;
                            }
                        }
                        _ => {}
                    }
                    ui.separator();
                }
                if tool == Tool::Pencil {
                    let l = ui.label(tr("Yumuşatma"));
                    ui.num(widgets::dv(&mut o.pencil_smooth).range(0.2..=20.0).speed(0.1))
                        .labelled_by(l.id);
                    ui.separator();
                }
                if tool == Tool::Pen {
                    widgets::toggle(ui, &mut o.pen_curvature, tr("Eğrilik kalemi"));
                    ui.label(tr("Eğrilik"));
                    ui.separator();
                }
                widgets::toggle(ui, &mut o.vfill_on, tr("Dolgu"));
                super::panels::color_button(ui, &mut o.vfill, tr("Dolgu rengi"));
                ui.label(tr("Dolgu"));
                widgets::toggle(ui, &mut o.vstroke_on, tr("Çizgi"));
                super::panels::color_button(ui, &mut o.vstroke, tr("Çizgi rengi"));
                let l = ui.label(tr("Çizgi"));
                ui.num(widgets::dv(&mut o.vstroke_w).range(0.1..=500.0).suffix(" px").speed(0.2))
                    .labelled_by(l.id);
                ui.separator();
                snap_toggle(ui, &mut o.snap);
            }
            Tool::Slice => {
                hint(ui, "Sürükleyin: yeni dilim; dilimi sürükleyin: taşı");
                if ui.button(tr("Dilimleri dışa aktar…")).clicked() {
                    self.export_slices_dialog();
                }
            }
            _ => {}
        }
    }
}

fn snap_toggle(ui: &mut Ui, on: &mut bool) {
    if crate::widgets::icon_toggle(
        ui,
        *on,
        icons::MAGNET,
        tr("Yakalama ve akıllı kılavuzlar (Ctrl basılıyken kapalı)"),
    )
    .clicked()
    {
        *on = !*on;
    }
}

fn align_icons() -> [(Align, &'static str); 6] {
    [
        (Align::Left, icons::ALIGN_LEFT),
        (Align::Center, icons::ALIGN_CENTER_H),
        (Align::Right, icons::ALIGN_RIGHT),
        (Align::Top, icons::ALIGN_TOP),
        (Align::Middle, icons::ALIGN_CENTER_V),
        (Align::Bottom, icons::ALIGN_BOTTOM),
    ]
}
