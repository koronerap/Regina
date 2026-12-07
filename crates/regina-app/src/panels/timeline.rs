//! Zaman çizelgesi.

use super::key_lanes::{KeyEntry, LaneDrag};
use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons::{self, Custom, Icon};
use crate::theme;
use crate::widgets::{add_icon_button, icon_button, icon_toggle, to_color32};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use regina_core::edit::{self, Edge};
use regina_core::time::format_clock;
use regina_core::*;
use std::collections::HashMap;

const HEADER_W: f32 = 160.0;
const RULER_H: f32 = 26.0;
/// Alttaki genel bakış / kaydırma şeridi.
const OVERVIEW_H: f32 = 18.0;

/// Cetvel gösterim biçimi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RulerMode {
    #[default]
    Timecode,
    Frames,
    Seconds,
}
const VIDEO_H: f32 = 54.0;
const AUDIO_H: f32 = 44.0;
const GROUP_GAP: f32 = 6.0;
const EDGE_ZONE: f32 = 7.0;
const SNAP_PX: f32 = 9.0;

/// Kütüphaneden sürüklenen öğeler.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum DragPayload {
    Asset(AssetId),
    Text {
        name: String,
        data: TextData,
        anim: Option<AnimationKind>,
    },
    Transition(TransitionKind),
    Effect(EffectKind),
    Shape(ShapeKind),
    Color(Color),
    /// İç içe yerleştirilecek sekans.
    Sequence(SequenceId),
    /// Ayarlama katmanı.
    Adjustment,
    /// Kütüphanedeki alt klip.
    Subclip(SubclipId),
    /// Klibe bırakılan giriş animasyonu.
    Animation(AnimationKind),
    /// Klibe bırakılan döngü animasyonu.
    LoopAnim(LoopKind),
}

/// Zaman çizelgesi araçları.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Ripple,
    Roll,
    Slip,
    Slide,
    Rate,
    Razor,
}

impl Tool {
    pub const ALL: [Tool; 7] =
        [Tool::Select, Tool::Ripple, Tool::Roll, Tool::Slip, Tool::Slide, Tool::Rate, Tool::Razor];

    pub fn icon(self) -> Icon {
        match self {
            Tool::Select => icons::TOOL_SELECT.into(),
            Tool::Ripple => Custom::Ripple.into(),
            Tool::Roll => Custom::Roll.into(),
            Tool::Slip => Custom::Slip.into(),
            Tool::Slide => Custom::Slide.into(),
            Tool::Rate => Custom::RateStretch.into(),
            Tool::Razor => icons::TOOL_RAZOR.into(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::Select => "Seçim aracı",
            Tool::Ripple => "Dalgalı kırpma: kenarı kırpar, sonrakileri kaydırır",
            Tool::Roll => "Yuvarlama: iki klip arasındaki kesimi taşır",
            Tool::Slip => "Slip: klibin içeriğini kaydırır, yerini değiştirmez",
            Tool::Slide => "Slide: klibi komşularını kırparak taşır",
            Tool::Rate => "Hız germe: kenarı sürükleyerek hızı değiştirir",
            Tool::Razor => "Jilet: tıklanan yerden böler",
        }
    }

    pub fn cmd(self) -> crate::keymap::Cmd {
        use crate::keymap::Cmd;
        match self {
            Tool::Select => Cmd::ToolSelect,
            Tool::Ripple => Cmd::ToolRipple,
            Tool::Roll => Cmd::ToolRoll,
            Tool::Slip => Cmd::ToolSlip,
            Tool::Slide => Cmd::ToolSlide,
            Tool::Rate => Cmd::ToolRate,
            Tool::Razor => Cmd::ToolRazor,
        }
    }
}

#[derive(Clone)]
enum Drag {
    Playhead,
    Move {
        base: Project,
        ids: Vec<ClipId>,
        anchor: ClipId,
        kind: TrackKind,
        anchor_row: usize,
        start: Pos2,
        magnetic: bool,
    },
    Trim {
        base: Project,
        id: ClipId,
        edge: Edge,
        ripple: bool,
        /// `false`: yalnızca bu klip (Alt ile J / L kesim).
        linked: bool,
    },
    /// Lastik bant çizgisini dikey sürükleme; `seg` animasyonluysa etkilenen keyframe'ler.
    Band {
        base: Project,
        id: ClipId,
        start_y: f32,
        seg: Option<(usize, usize)>,
        geom: (f32, f32),
    },
    /// Lastik bant noktasını sürükleme (zaman + değer).
    BandKey {
        base: Project,
        id: ClipId,
        index: usize,
        geom: (f32, f32),
    },
    /// Giriş / çıkış animasyonu süresi.
    AnimLen {
        base: Project,
        id: ClipId,
        out: bool,
    },
    Fade {
        base: Project,
        id: ClipId,
        out: bool,
    },
    TransitionLen {
        base: Project,
        id: TransitionId,
        cut: Time,
    },
    Marquee {
        start: Pos2,
        additive: bool,
        base_sel: Vec<ClipId>,
    },
    Marker {
        base: Project,
        id: MarkerId,
    },
    Keyframe {
        base: Project,
        id: ClipId,
        from: Time,
    },
    Roll {
        base: Project,
        left: ClipId,
    },
    Rate {
        base: Project,
        id: ClipId,
        edge: Edge,
    },
    Slip {
        base: Project,
        id: ClipId,
        start: Pos2,
    },
    Slide {
        base: Project,
        id: ClipId,
        start: Pos2,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    None,
    Clip(ClipId),
    Edge(ClipId, Edge),
    Fade(ClipId, bool),
    Transition(TransitionId),
    TransitionEdge(TransitionId),
    Keyframe(ClipId, Time),
    /// Keyframe şeridi alanı.
    Lane,
    /// Lastik bant çizgisi (klip içi zaman).
    BandLine(ClipId, Time),
    /// Lastik bant noktası (keyframe indeksi).
    BandKey(ClipId, usize),
    /// Animasyon süre tutamacı (`true` = çıkış).
    AnimLen(ClipId, bool),
    Ruler,
    Empty(Option<usize>),
}

pub struct TimelineState {
    pub px_per_sec: f32,
    pub scroll_secs: f64,
    pub scroll_y: f32,
    pub follow: bool,
    drag: Option<Drag>,
    context: Option<(Hit, Time, Option<usize>)>,
    snap_line: Option<Time>,
    lanes_w: f32,
    pub request_fit: bool,
    pub(crate) last_lanes: Option<Rect>,
    /// Kullanıcının ayarladığı track yükseklikleri (oturum boyunca).
    pub(crate) heights: HashMap<TrackId, f32>,
    pub tool: Tool,
    pub ruler_mode: RulerMode,
    /// Sürükleme sırasında işaretçinin yanında gösterilen bilgi (fark, yeni süre).
    pub(crate) drag_info: Option<String>,
    /// Genel bakış şeridindeki sürükleme: (başlangıç işaretçi x, başlangıç kaydırma, kip).
    overview_drag: Option<(f32, f64, f32, u8)>,
    /// Seçili kliplerin keyframe şeritleri açık mı?
    pub key_lanes: bool,
    /// Lastik bant (ses seviyesi / opaklık çizgisi) düzenleme.
    pub rubber_band: bool,
    /// Şeritlerde seçili keyframe'ler.
    pub(crate) key_sel: Vec<KeyEntry>,
    /// Bu karedeki şerit etiketleri (track → özellikler).
    pub(crate) lane_labels: HashMap<TrackId, Vec<String>>,
    pub(crate) lane_drag: Option<LaneDrag>,
    /// Sekans içinde arama metni.
    pub search: String,
    pub(crate) search_focus: bool,
    /// Kırpma sırasında program monitöründe yan yana gösterilecek kareler (çıkan, giren).
    pub(crate) trim_preview: Option<(Time, Time)>,
    /// Dalga formu dikey yakınlaştırma (1 = normal).
    pub wave_zoom: f32,
    /// Logaritmik (dB) dalga formu.
    pub wave_log: bool,
}

impl Default for TimelineState {
    fn default() -> Self {
        TimelineState {
            px_per_sec: 60.0,
            scroll_secs: 0.0,
            scroll_y: 0.0,
            follow: true,
            drag: None,
            context: None,
            snap_line: None,
            lanes_w: 800.0,
            request_fit: true,
            last_lanes: None,
            heights: HashMap::new(),
            tool: Tool::Select,
            ruler_mode: RulerMode::Timecode,
            drag_info: None,
            overview_drag: None,
            key_lanes: false,
            rubber_band: false,
            key_sel: Vec::new(),
            lane_labels: HashMap::new(),
            lane_drag: None,
            search: String::new(),
            search_focus: false,
            trim_preview: None,
            wave_zoom: 1.0,
            wave_log: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Row {
    pub(crate) kind: TrackKind,
    pub(crate) index: usize,
    pub(crate) top: f32,
    pub(crate) height: f32,
    /// Satırın altındaki keyframe şeritleri alanı.
    pub(crate) extra: f32,
}

/// Track yüksekliği sınırları (kullanıcı başlığın alt kenarından sürükleyerek ayarlar).
const MIN_TRACK_H: f32 = 28.0;
const MAX_TRACK_H: f32 = 220.0;

#[cfg(test)]
pub(crate) fn rows(project: &Project, top: f32, heights: &HashMap<TrackId, f32>) -> Vec<Row> {
    rows_with(project, top, heights, &HashMap::new())
}

/// Satırlar; `extra`: track başına keyframe şeridi alanı.
pub(crate) fn rows_with(
    project: &Project,
    top: f32,
    heights: &HashMap<TrackId, f32>,
    extra: &HashMap<TrackId, f32>,
) -> Vec<Row> {
    let mut out = Vec::new();
    let mut y = top;
    let h = |t: &Track, default: f32| heights.get(&t.id).copied().unwrap_or(default);
    let ex = |t: &Track| extra.get(&t.id).copied().unwrap_or(0.0);
    for (i, t) in project.sequence.video_tracks.iter().enumerate().rev() {
        let height = h(t, VIDEO_H);
        let e = ex(t);
        out.push(Row { kind: TrackKind::Video, index: i, top: y, height, extra: e });
        y += height + e;
    }
    y += GROUP_GAP;
    for (i, t) in project.sequence.audio_tracks.iter().enumerate() {
        let height = h(t, AUDIO_H);
        let e = ex(t);
        out.push(Row { kind: TrackKind::Audio, index: i, top: y, height, extra: e });
        y += height + e;
    }
    out
}

/// Lastik bant: ses kliplerinde ses seviyesi (dB), görsel kliplerde opaklık.
const BAND_DB_MIN: f32 = -40.0;
const BAND_DB_MAX: f32 = 6.0;

fn band_anim(c: &Clip) -> &Animatable<f32> {
    if c.is_audio() { &c.volume_db } else { &c.opacity }
}

fn band_anim_mut(c: &mut Clip) -> &mut Animatable<f32> {
    if c.is_audio() { &mut c.volume_db } else { &mut c.opacity }
}

fn band_norm(audio: bool, v: f32) -> f32 {
    if audio {
        ((v - BAND_DB_MIN) / (BAND_DB_MAX - BAND_DB_MIN)).clamp(0.0, 1.0)
    } else {
        v.clamp(0.0, 1.0)
    }
}

fn band_denorm(audio: bool, n: f32) -> f32 {
    let n = n.clamp(0.0, 1.0);
    if audio { BAND_DB_MIN + n * (BAND_DB_MAX - BAND_DB_MIN) } else { n }
}

fn band_text(audio: bool, v: f32) -> String {
    if audio { format!("{v:+.1} dB") } else { format!("{} %{:.0}", tr("Opaklık"), v * 100.0) }
}

/// Klip gövdesi geometrisi (alt kenar, yükseklik) — çizim ve isabet testinde ortak.
fn band_geom(row: &Row) -> (f32, f32) {
    let bottom = row.top + row.height - 3.0;
    let top = row.top + 19.0;
    (bottom, (bottom - top).max(6.0))
}

fn band_y(geom: (f32, f32), n: f32) -> f32 {
    geom.0 - 2.0 - n * (geom.1 - 4.0)
}

/// Lastik bantta işaretçinin bulunduğu aralığın keyframe'leri.
fn band_segment(a: &Animatable<f32>, local: Time) -> Option<(usize, usize)> {
    let n = a.keys.len();
    if n == 0 {
        return None;
    }
    if local <= a.keys[0].time {
        return Some((0, 0));
    }
    if local >= a.keys[n - 1].time {
        return Some((n - 1, n - 1));
    }
    let i = a.keys.partition_point(|k| k.time <= local).saturating_sub(1);
    Some((i, (i + 1).min(n - 1)))
}

/// Track rengi seçenekleri (`None` = varsayılan).
fn track_palette() -> [Option<Color>; 7] {
    [
        None,
        Some(Color::rgb(0.85, 0.3, 0.3)),
        Some(Color::rgb(0.9, 0.6, 0.2)),
        Some(Color::rgb(0.85, 0.8, 0.25)),
        Some(Color::rgb(0.3, 0.7, 0.35)),
        Some(Color::rgb(0.3, 0.5, 0.85)),
        Some(Color::rgb(0.6, 0.4, 0.8)),
    ]
}

fn clip_color(project: &Project, c: &Clip) -> Color32 {
    if let Some(l) = c.label_color {
        return to_color32(l);
    }
    match &c.source {
        ClipSource::Media { stream: MediaStream::Audio, .. } => theme::clip_audio(),
        ClipSource::Media { asset, .. } => match project.asset(*asset).map(|a| a.kind) {
            Some(MediaKind::Image) => theme::clip_image(),
            _ => theme::clip_video(),
        },
        ClipSource::Text(_) => theme::clip_text(),
        ClipSource::Color(_) => theme::clip_color(),
        ClipSource::Shape(_) => theme::clip_shape(),
        ClipSource::Nested { stream: MediaStream::Audio, .. } => theme::clip_audio(),
        ClipSource::Nested { .. } => theme::clip_nested(),
        ClipSource::Adjustment => theme::clip_adjust(),
    }
}

/// Klibin `from` zamanındaki tüm keyframe'lerini `to` zamanına taşır.
pub fn move_clip_keys(c: &mut Clip, from: Time, to: Time, tol: Time) {
    fn mv<T: regina_core::anim::Lerp>(a: &mut Animatable<T>, from: Time, to: Time, tol: Time) {
        let mut changed = false;
        for k in &mut a.keys {
            if (k.time - from).abs() <= tol {
                k.time = to;
                changed = true;
            }
        }
        if changed {
            a.keys.sort_by_key(|k| k.time);
            a.keys.dedup_by_key(|k| k.time);
        }
    }
    mv(&mut c.transform.position, from, to, tol);
    mv(&mut c.transform.scale, from, to, tol);
    mv(&mut c.transform.rotation, from, to, tol);
    mv(&mut c.transform.skew, from, to, tol);
    if let Some(cp) = &mut c.transform.corner_pin {
        for a in &mut cp.corners {
            mv(a, from, to, tol);
        }
    }
    for a in c.crop.edges_mut() {
        mv(a, from, to, tol);
    }
    for m in &mut c.masks {
        mv(&mut m.center, from, to, tol);
        mv(&mut m.size, from, to, tol);
    }
    mv(&mut c.opacity, from, to, tol);
    mv(&mut c.volume_db, from, to, tol);
    if let Some(r) = &mut c.speed_ramp {
        mv(r, from, to, tol);
    }
    for e in &mut c.effects {
        for a in e.params.values_mut() {
            mv(a, from, to, tol);
        }
    }
}

/// Bir klibin tüm keyframe zamanları (klip içi).
pub fn keyframe_times(c: &Clip) -> Vec<Time> {
    let mut v: Vec<Time> = Vec::new();
    v.extend(c.transform.position.keys.iter().map(|k| k.time));
    v.extend(c.transform.scale.keys.iter().map(|k| k.time));
    v.extend(c.transform.rotation.keys.iter().map(|k| k.time));
    v.extend(c.transform.skew.keys.iter().map(|k| k.time));
    if let Some(cp) = &c.transform.corner_pin {
        for a in &cp.corners {
            v.extend(a.keys.iter().map(|k| k.time));
        }
    }
    for a in [&c.crop.left, &c.crop.right, &c.crop.top, &c.crop.bottom] {
        v.extend(a.keys.iter().map(|k| k.time));
    }
    for m in &c.masks {
        v.extend(m.center.keys.iter().map(|k| k.time));
        v.extend(m.size.keys.iter().map(|k| k.time));
    }
    v.extend(c.opacity.keys.iter().map(|k| k.time));
    v.extend(c.volume_db.keys.iter().map(|k| k.time));
    if let Some(r) = &c.speed_ramp {
        v.extend(r.keys.iter().map(|k| k.time));
    }
    for e in &c.effects {
        for a in e.params.values() {
            v.extend(a.keys.iter().map(|k| k.time));
        }
    }
    v.sort();
    v.dedup();
    v
}

impl ReginaApp {
    pub(crate) fn timeline_ui(&mut self, ui: &mut Ui) {
        self.timeline_toolbar(ui);
        ui.add_space(2.0);
        let avail = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(avail, Sense::hover());
        let full = resp.rect;
        let overview =
            Rect::from_min_max(pos2(full.left() + HEADER_W, full.bottom() - OVERVIEW_H), full.max);
        let full = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - OVERVIEW_H));
        let header = Rect::from_min_max(
            pos2(full.left(), full.top() + RULER_H),
            pos2(full.left() + HEADER_W, full.bottom()),
        );
        let ruler = Rect::from_min_max(
            pos2(full.left() + HEADER_W, full.top()),
            pos2(full.right(), full.top() + RULER_H),
        );
        let lanes =
            Rect::from_min_max(pos2(full.left() + HEADER_W, full.top() + RULER_H), full.max);
        self.tl.lanes_w = lanes.width();
        self.tl.last_lanes = Some(lanes);

        if self.tl.request_fit {
            self.tl.request_fit = false;
            self.zoom_to_fit();
        }

        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0, theme::bg_0());

        // Satırlar (seçili kliplerin keyframe şeritleri dahil)
        self.compute_key_lanes();
        let extra = self.lane_extra();
        let content_h = {
            let r = rows_with(&self.ed.project, 0.0, &self.tl.heights, &extra);
            r.last().map(|r| r.top + r.height + r.extra).unwrap_or(0.0) + 40.0
        };
        let max_scroll = (content_h - lanes.height()).max(0.0);
        self.tl.scroll_y = self.tl.scroll_y.clamp(0.0, max_scroll);
        let row_list =
            rows_with(&self.ed.project, lanes.top() - self.tl.scroll_y, &self.tl.heights, &extra);

        // Etkileşim alanları
        let lanes_resp =
            ui.interact(lanes, ui.scope_id().with("tl-lanes"), Sense::click_and_drag());
        let ruler_resp =
            ui.interact(ruler, ui.scope_id().with("tl-ruler"), Sense::click_and_drag());

        self.timeline_input_scroll(ui, &full, &lanes);
        self.timeline_interaction(ui, &lanes_resp, &ruler_resp, &lanes, &ruler, &row_list);

        // Çizim
        let lanes_painter = ui.painter_at(lanes);
        self.draw_lanes(ui, &lanes_painter, &lanes, &row_list);
        self.draw_ruler(&painter.with_clip_rect(ruler), &ruler);
        self.draw_render_bar(&painter.with_clip_rect(ruler), &ruler);
        self.draw_headers(ui, &header, &row_list);
        self.draw_key_lanes(ui, &lanes, &header, &row_list);
        // Oynatma kafası: üstte tutamaç, sürüklerken zaman kodu balonu
        let x = self.x_of(self.ed.playhead, &lanes);
        if x >= lanes.left() - 1.0 && x <= lanes.right() + 1.0 {
            let p = ui.painter_at(Rect::from_min_max(ruler.min, lanes.max));
            p.vline(x, ruler.top()..=lanes.bottom(), Stroke::new(1.5, theme::playhead()));
            let handle = Rect::from_center_size(pos2(x, ruler.top() + 7.0), vec2(12.0, 12.0));
            p.rect_filled(handle, 3, theme::playhead());
            let tri = vec![
                pos2(x - 6.0, handle.bottom() - 1.0),
                pos2(x + 6.0, handle.bottom() - 1.0),
                pos2(x, handle.bottom() + 6.0),
            ];
            p.add(Shape::convex_polygon(tri, theme::playhead(), Stroke::NONE));
            if matches!(self.tl.drag, Some(Drag::Playhead)) {
                let txt = self.format_ruler_time(self.ed.playhead);
                let g = p.layout_no_wrap(txt, FontId::monospace(12.0), Color32::WHITE);
                let r = Rect::from_min_size(
                    pos2(x + 9.0, ruler.top() + 1.0),
                    g.size() + vec2(10.0, 4.0),
                );
                p.rect_filled(r, 4, theme::playhead());
                p.galley(r.min + vec2(5.0, 2.0), g, Color32::WHITE);
            }
        }
        // Giriş / çıkış aralığı dışını hafifçe karart
        if self.ed.in_point.is_some() || self.ed.out_point.is_some() {
            let (a, b) = self.ed.range();
            let (xa, xb) = (self.x_of(a, &lanes), self.x_of(b, &lanes));
            let shade = Color32::from_black_alpha(if theme::palette().dark { 70 } else { 30 });
            let p = ui.painter_at(lanes);
            if xa > lanes.left() {
                p.rect_filled(Rect::from_min_max(lanes.min, pos2(xa, lanes.bottom())), 0, shade);
            }
            if xb < lanes.right() {
                p.rect_filled(Rect::from_min_max(pos2(xb, lanes.top()), lanes.max), 0, shade);
            }
        }
        // Sürükleme bilgisi balonu (taşıma farkı, kırpma)
        if let (Some(info), Some(ptr)) = (&self.tl.drag_info, ui.input(|i| i.pointer.hover_pos())) {
            let p = ui.painter_at(full);
            let g = p.layout_no_wrap(info.clone(), FontId::monospace(12.0), Color32::WHITE);
            let r = Rect::from_min_size(ptr + vec2(14.0, -26.0), g.size() + vec2(12.0, 6.0));
            p.rect_filled(r, 4, Color32::from_black_alpha(210));
            p.galley(r.min + vec2(6.0, 3.0), g, Color32::WHITE);
        }
        // Boş timeline: ilk adımı söyleyen boş durum
        if self.ed.project.sequence.all_clips().next().is_none() {
            let c = lanes.center();
            let p = ui.painter_at(lanes);
            p.text(
                c - vec2(0.0, 22.0),
                Align2::CENTER_CENTER,
                icons::TIMELINE,
                FontId::proportional(28.0),
                theme::text_faint(),
            );
            p.text(
                c + vec2(0.0, 6.0),
                Align2::CENTER_CENTER,
                tr("Medyayı buraya sürükleyin"),
                FontId::proportional(theme::SIZE_BODY),
                theme::text_dim(),
            );
            let br = Rect::from_center_size(c + vec2(0.0, 36.0), vec2(120.0, 24.0));
            if ui.put(br, egui::Button::new(tr("İçe aktar…"))).clicked() {
                self.import_dialog();
            }
        }
        self.overview_ui(ui, &overview, &lanes);
        if let Some(t) = self.tl.snap_line {
            let sx = self.x_of(t, &lanes);
            let p = ui.painter_at(lanes);
            p.vline(sx, lanes.top()..=lanes.bottom(), Stroke::new(1.0, theme::guide()));
            let label = self.snap_label(t);
            if !label.is_empty() {
                let g = p.layout_no_wrap(label, FontId::proportional(11.0), theme::bg_0());
                let r = Rect::from_min_size(
                    pos2(sx + 4.0, lanes.top() + 2.0),
                    g.size() + vec2(8.0, 4.0),
                );
                p.rect_filled(r, theme::RADIUS_XS, theme::guide());
                p.galley(r.min + vec2(4.0, 2.0), g, theme::bg_0());
            }
        }
        // Sol üst köşe: oynatma kafası (tıklayınca cetvel biçimi değişir)
        let corner = Rect::from_min_size(full.min, vec2(HEADER_W, RULER_H));
        painter.rect_filled(corner, 0, theme::bg_1());
        painter.text(
            corner.center(),
            Align2::CENTER_CENTER,
            self.format_ruler_time(self.ed.playhead),
            FontId::monospace(13.0),
            theme::text(),
        );
        let cr = ui
            .interact(corner, ui.scope_id().with("tl-corner"), Sense::click())
            .on_hover_text(tr("Gösterim: zaman kodu / kare / saniye (tıklayın)"));
        if cr.clicked() {
            self.tl.ruler_mode = match self.tl.ruler_mode {
                RulerMode::Timecode => RulerMode::Frames,
                RulerMode::Frames => RulerMode::Seconds,
                RulerMode::Seconds => RulerMode::Timecode,
            };
        }

        // Takip
        if self.tl.follow && self.playback.is_playing() {
            let px = self.x_of(self.ed.playhead, &lanes);
            if px > lanes.right() - 40.0 || px < lanes.left() {
                self.tl.scroll_secs = self.ed.playhead.as_seconds()
                    - (lanes.width() as f64 * 0.1) / self.tl.px_per_sec as f64;
            }
        }
        self.tl.scroll_secs = self.tl.scroll_secs.max(0.0);
    }

    /// Cetvel biçimine göre zaman metni.
    fn format_ruler_time(&self, t: Time) -> String {
        let fps = self.ed.fps();
        match self.tl.ruler_mode {
            RulerMode::Timecode => regina_core::time::format_timecode(t, fps),
            RulerMode::Frames => format!("{} {}", fps.time_to_frame(t), tr("kare")),
            RulerMode::Seconds => format!("{:.2} {}", t.as_seconds(), tr("sn")),
        }
    }

    /// Alttaki genel bakış şeridi: tüm sekansın küçük haritası, görünür pencere sürüklenerek
    /// kaydırılır, kenarlarından sürüklenerek yakınlaştırılır; tıklanan yere gider.
    fn overview_ui(&mut self, ui: &mut Ui, ov: &Rect, lanes: &Rect) {
        let painter = ui.painter_at(*ov);
        painter.rect_filled(*ov, 0, theme::bg_1());
        painter.hline(ov.x_range(), ov.top(), Stroke::new(1.0, theme::bg_3()));
        let pps = self.tl.px_per_sec as f64;
        let vis = lanes.width() as f64 / pps;
        let total =
            (self.ed.duration().as_seconds().max(self.tl.scroll_secs + vis) * 1.05).max(1.0);
        let scale = ov.width() as f64 / total;
        let x_at = |secs: f64| ov.left() + (secs * scale) as f32;
        let seq = &self.ed.project.sequence;
        let nv = seq.video_tracks.len().max(1) as f32;
        let na = seq.audio_tracks.len().max(1) as f32;
        let half = (ov.height() - 4.0) / 2.0;
        for (kind, tracks, n, y0) in [
            (TrackKind::Video, &seq.video_tracks, nv, ov.top() + 2.0),
            (TrackKind::Audio, &seq.audio_tracks, na, ov.top() + 2.0 + half),
        ] {
            let h = (half / n).max(1.0);
            for (i, tr) in tracks.iter().enumerate() {
                for c in &tr.clips {
                    let y = y0
                        + (n - 1.0 - i as f32).min(n - 1.0)
                            * h
                            * if kind == TrackKind::Video { 1.0 } else { 0.0 }
                        + if kind == TrackKind::Audio { i as f32 * h } else { 0.0 };
                    let r = Rect::from_min_max(
                        pos2(x_at(c.start.as_seconds()), y),
                        pos2(
                            x_at(c.end().as_seconds()).max(x_at(c.start.as_seconds()) + 1.0),
                            y + h - 0.5,
                        ),
                    );
                    painter.rect_filled(r, 0, clip_color(&self.ed.project, c).gamma_multiply(0.8));
                }
            }
        }
        let x0 = x_at(self.tl.scroll_secs);
        let x1 = x_at(self.tl.scroll_secs + vis).min(ov.right());
        let win =
            Rect::from_min_max(pos2(x0, ov.top() + 1.0), pos2(x1.max(x0 + 6.0), ov.bottom() - 1.0));
        let ov_hover = ui.rect_contains_pointer(*ov);
        painter.rect(
            win,
            3,
            if ov_hover { theme::bg_4() } else { theme::bg_3() }.gamma_multiply(0.75),
            Stroke::new(1.0, if ov_hover { theme::border_strong() } else { theme::border() }),
            StrokeKind::Inside,
        );
        painter.vline(
            x_at(self.ed.playhead.as_seconds()),
            ov.y_range(),
            Stroke::new(1.0, theme::playhead()),
        );
        let resp = ui.interact(*ov, ui.scope_id().with("tl-overview"), Sense::click_and_drag());
        let resp = resp.on_hover_text(tr(
            "Genel bakış: pencereyi sürükleyerek kaydırın, kenarlarından yakınlaştırın",
        ));
        if let Some(p) = resp.hover_pos() {
            if (p.x - win.left()).abs() < 6.0 || (p.x - win.right()).abs() < 6.0 {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            } else if win.contains(p) {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
        }
        if resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                let mode = if (p.x - win.left()).abs() < 6.0 {
                    1
                } else if (p.x - win.right()).abs() < 6.0 {
                    2
                } else {
                    if !win.contains(p) {
                        self.tl.scroll_secs =
                            ((p.x - ov.left()) as f64 / scale - vis * 0.5).max(0.0);
                    }
                    0
                };
                self.tl.overview_drag = Some((p.x, self.tl.scroll_secs, self.tl.px_per_sec, mode));
            }
        }
        if let (true, Some((sx, s0, pps0, mode)), Some(p)) =
            (resp.dragged(), self.tl.overview_drag, resp.interact_pointer_pos())
        {
            let dt = (p.x - sx) as f64 / scale;
            let vis0 = lanes.width() as f64 / pps0 as f64;
            match mode {
                0 => self.tl.scroll_secs = (s0 + dt).max(0.0),
                1 => {
                    let end = s0 + vis0;
                    let start = (s0 + dt).clamp(0.0, end - 0.1);
                    self.tl.scroll_secs = start;
                    self.tl.px_per_sec =
                        (lanes.width() as f64 / (end - start)).clamp(0.5, 2000.0) as f32;
                }
                _ => {
                    let dur = (vis0 + dt).max(0.1);
                    self.tl.px_per_sec = (lanes.width() as f64 / dur).clamp(0.5, 2000.0) as f32;
                }
            }
        }
        if resp.drag_stopped() {
            self.tl.overview_drag = None;
        }
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                if !win.contains(p) {
                    self.tl.scroll_secs = ((p.x - ov.left()) as f64 / scale - vis * 0.5).max(0.0);
                }
            }
        }
    }

    fn x_of(&self, t: Time, lanes: &Rect) -> f32 {
        lanes.left() + ((t.as_seconds() - self.tl.scroll_secs) * self.tl.px_per_sec as f64) as f32
    }

    fn t_of(&self, x: f32, lanes: &Rect) -> Time {
        Time::from_seconds(self.tl.scroll_secs + ((x - lanes.left()) / self.tl.px_per_sec) as f64)
    }

    pub(crate) fn zoom_to_fit(&mut self) {
        let dur = self.ed.duration().as_seconds().max(10.0);
        self.tl.px_per_sec = ((self.tl.lanes_w - 60.0).max(200.0) / dur as f32).clamp(0.5, 2000.0);
        self.tl.scroll_secs = 0.0;
    }

    fn zoom_by(&mut self, factor: f32, anchor_x: Option<f32>, lanes: &Rect) {
        let ax = anchor_x.unwrap_or(self.x_of(self.ed.playhead, lanes));
        let t_anchor = self.t_of(ax, lanes).as_seconds();
        self.tl.px_per_sec = (self.tl.px_per_sec * factor).clamp(0.5, 2000.0);
        self.tl.scroll_secs =
            (t_anchor - ((ax - lanes.left()) / self.tl.px_per_sec) as f64).max(0.0);
    }

    /// Timeline araç çubuğu (Ö9, Ö10): solda sekans sekmeleri, sonra öncelik sırasıyla
    /// gruplar. Düğme genişlikleri sabit olduğundan neyin sığacağı çizimden önce hesaplanır;
    /// sığmayan gruplar "…" menüsüne gider, arama simgeye dönüşür — hiçbir şey üst üste binmez.
    /// Geri al / yinele burada yok (Düzen menüsü ve kısayollar; K14).
    fn timeline_toolbar(&mut self, ui: &mut Ui) {
        let h = theme::metrics().toolbar_h;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), h),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_height(h);
                self.sequence_bar(ui);
                ui.separator();
                let sp = ui.spacing().item_spacing.x;
                let b = theme::metrics().tool_button + sp;
                let sep = 2.0 * sp + 1.0;
                let avail = ui.available_width();
                let w_tools = Tool::ALL.len() as f32 * b + sep;
                let w_edit = 4.0 * b + sep;
                let w_context = 3.0 * b;
                let w_view = 2.0 * b;
                let w_add = sep + 2.0 * (theme::metrics().tool_button + 8.0 + sp);
                let w_more = b;
                let w_fit = b;
                let w_zoom = 110.0 + sp + 16.0 + sp;
                let w_search_full = 150.0 + sp;
                let w_search_icon = b;
                let searching = !self.tl.search.trim().is_empty();
                let w_results = if searching { 130.0 } else { 0.0 };
                let w_io = if self.ed.in_point.is_some() || self.ed.out_point.is_some() {
                    150.0
                } else {
                    0.0
                };
                // Öncelik: araçlar, bağlam, sığdır (1) > düzenleme, arama, yakınlaştırma (2)
                // > görünüm, track ekle (3)
                let (mut edit, mut view, mut add, mut zoom, mut search_full, mut io) =
                    (true, true, true, true, true, true);
                let need = |edit: bool, view: bool, add: bool, zoom: bool, sf: bool, io: bool| {
                    let hidden = !edit || !view || !add;
                    w_tools
                        + w_context
                        + w_fit
                        + if edit { w_edit } else { 0.0 }
                        + if view { w_view } else { 0.0 }
                        + if add { w_add } else { 0.0 }
                        + if zoom { w_zoom } else { 0.0 }
                        + if sf { w_search_full + w_results } else { w_search_icon }
                        + if io { w_io } else { 0.0 }
                        + if hidden { w_more } else { 0.0 }
                        + 8.0
                };
                for step in 0..6 {
                    if need(edit, view, add, zoom, search_full, io) <= avail {
                        break;
                    }
                    match step {
                        0 => io = false,
                        1 => add = false,
                        2 => view = false,
                        3 => search_full = false,
                        4 => edit = false,
                        _ => zoom = false,
                    }
                }
                for tool in Tool::ALL {
                    let tip = self.tip(tr(tool.name()), tool.cmd());
                    if icon_toggle(ui, self.tl.tool == tool, tool.icon(), &tip).clicked() {
                        self.tl.tool = tool;
                    }
                }
                ui.separator();
                if edit {
                    if icon_button(ui, icons::SPLIT, &self.tip(tr("Böl"), crate::keymap::Cmd::Split))
                        .clicked()
                    {
                        self.split_at_playhead();
                    }
                    if icon_button(ui, icons::DELETE, &self.tip(tr("Sil"), crate::keymap::Cmd::Delete))
                        .clicked()
                    {
                        self.delete_selection(false);
                    }
                    if icon_button(ui, icons::RIPPLE_DELETE, tr("Boşluğu kapatarak sil")).clicked() {
                        self.delete_selection(true);
                    }
                    if icon_button(ui, icons::FREEZE, tr("Kare dondur")).clicked() {
                        self.freeze_frame();
                    }
                    ui.separator();
                }
                let snapping = self.prefs.snapping;
                if icon_toggle(
                    ui,
                    snapping,
                    icons::SNAP,
                    &self.tip(tr("Mıknatıs"), crate::keymap::Cmd::ToggleSnap),
                )
                .clicked()
                {
                    self.prefs.snapping = !snapping;
                }
                let magnetic = self.ed.project.sequence.magnetic_main_track;
                if icon_toggle(ui, magnetic, icons::MAGNETIC_TRACK, tr("Mıknatıslı ana track"))
                    .clicked()
                {
                    self.toggle_magnetic_track(magnetic);
                }
                if icon_button(
                    ui,
                    icons::MARKER,
                    &self.tip(tr("İşaretçi ekle"), crate::keymap::Cmd::AddMarker),
                )
                .clicked()
                {
                    self.add_marker();
                }
                if view {
                    if icon_toggle(
                        ui,
                        self.tl.key_lanes,
                        icons::KEYFRAME,
                        &self.tip(tr("Keyframe şeritleri"), crate::keymap::Cmd::ToggleKeyLanes),
                    )
                    .clicked()
                    {
                        self.tl.key_lanes = !self.tl.key_lanes;
                    }
                    if icon_toggle(
                        ui,
                        self.tl.rubber_band,
                        icons::RUBBER_BAND,
                        &self.tip(
                            tr("Lastik bant: çizgiyi sürükleyin, Ctrl+tık nokta ekler, Alt+tık siler"),
                            crate::keymap::Cmd::ToggleRubberBand,
                        ),
                    )
                    .clicked()
                    {
                        self.tl.rubber_band = !self.tl.rubber_band;
                    }
                }
                if add {
                    ui.separator();
                    if add_icon_button(ui, icons::VIDEO, tr("Video track'i ekle")).clicked() {
                        self.add_track_cmd(TrackKind::Video);
                    }
                    if add_icon_button(ui, icons::AUDIO, tr("Ses track'i ekle")).clicked() {
                        self.add_track_cmd(TrackKind::Audio);
                    }
                }
                if !edit || !view || !add {
                    let more = icon_button(ui, icons::MENU, tr("Diğer araçlar"));
                    egui::Popup::menu(&more).show(|ui| {
                        if !edit {
                            if ui.button(tr("Böl")).clicked() {
                                self.split_at_playhead();
                                ui.close();
                            }
                            if ui.button(tr("Sil")).clicked() {
                                self.delete_selection(false);
                                ui.close();
                            }
                            if ui.button(tr("Boşluğu kapatarak sil")).clicked() {
                                self.delete_selection(true);
                                ui.close();
                            }
                            if ui.button(tr("Kare dondur")).clicked() {
                                self.freeze_frame();
                                ui.close();
                            }
                            ui.separator();
                        }
                        if !view {
                            ui.checkbox(&mut self.tl.key_lanes, tr("Keyframe şeritleri"));
                            ui.checkbox(&mut self.tl.rubber_band, tr("Lastik bant"));
                            ui.separator();
                        }
                        if !add {
                            if ui.button(tr("Video track'i ekle")).clicked() {
                                self.add_track_cmd(TrackKind::Video);
                                ui.close();
                            }
                            if ui.button(tr("Ses track'i ekle")).clicked() {
                                self.add_track_cmd(TrackKind::Audio);
                                ui.close();
                            }
                        }
                    });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, icons::FIT_TIMELINE, tr("Tamamını sığdır")).clicked() {
                        self.zoom_to_fit();
                    }
                    if zoom {
                        let mut z = self.tl.px_per_sec.ln();
                        ui.spacing_mut().slider_width = 110.0;
                        if ui
                            .add(egui::Slider::new(&mut z, 0.5f32.ln()..=2000f32.ln()).show_value(false))
                            .on_hover_text(tr("Yakınlaştır"))
                            .changed()
                        {
                            let lanes = Rect::from_min_size(Pos2::ZERO, vec2(self.tl.lanes_w, 10.0));
                            let f = z.exp() / self.tl.px_per_sec;
                            self.zoom_by(f, None, &lanes);
                        }
                        ui.label(egui::RichText::new(icons::ZOOM).color(theme::text_dim()));
                    }
                    if search_full {
                        self.timeline_search(ui);
                    } else {
                        let on = !self.tl.search.trim().is_empty();
                        let r = icon_toggle(ui, on, icons::SEARCH, tr("Sekansta ara"));
                        egui::Popup::menu(&r)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| {
                                ui.horizontal(|ui| self.timeline_search(ui));
                            });
                    }
                    if io {
                        let r = self.ed.range();
                        ui.label(
                            egui::RichText::new(format!(
                                "I/O {} – {}",
                                format_clock(r.0),
                                format_clock(r.1)
                            ))
                            .color(theme::text_dim()),
                        );
                    }
                });
            },
        );
    }

    /// Sekansta ara: eşleşenler vurgulanır, diğerleri soluklaşır; Enter seçer.
    fn timeline_search(&mut self, ui: &mut Ui) {
        let te = ui
            .add(
                egui::TextEdit::singleline(&mut self.tl.search)
                    .hint_text(icons::label(icons::SEARCH, tr("Sekansta ara")))
                    .desired_width(150.0),
            )
            .accessible_name(tr("Sekansta ara"));
        if self.tl.search_focus {
            te.request_focus();
            self.tl.search_focus = false;
        }
        if !self.tl.search.trim().is_empty() {
            let found = edit::search_clips(&self.ed.project, &self.tl.search, |k| {
                tr(k.label()).to_string()
            });
            let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui
                .add_enabled(!found.is_empty(), egui::Button::new(tr("Seç")))
                .on_hover_text(tr("Eşleşen klipleri seç"))
                .clicked()
                || (enter && !found.is_empty())
            {
                self.ed.selection = found.clone();
            }
            ui.label(
                egui::RichText::new(crate::i18n::trf("{} eşleşme", &[&found.len()]))
                    .small()
                    .color(theme::text_dim()),
            );
        }
    }

    fn toggle_magnetic_track(&mut self, magnetic: bool) {
        self.ed.apply(tr("Mıknatıslı ana track"), |p| {
            p.sequence.magnetic_main_track = !magnetic;
            edit::normalize(p);
            Ok(())
        });
    }

    pub(crate) fn add_track_cmd(&mut self, kind: TrackKind) {
        let label = match kind {
            TrackKind::Video => tr("Video track'i ekle"),
            TrackKind::Audio => tr("Ses track'i ekle"),
        };
        self.ed.apply(label, |p| {
            edit::add_track(p, kind);
            Ok(())
        });
    }

    fn timeline_input_scroll(&mut self, ui: &mut Ui, full: &Rect, lanes: &Rect) {
        let hovered = ui.rect_contains_pointer(*full);
        if !hovered {
            return;
        }
        let (scroll, zoom, mods, hover) = ui
            .input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers, i.pointer.hover_pos()));
        if zoom != 1.0 {
            self.zoom_by(zoom, hover.map(|p| p.x), lanes);
        }
        if scroll == Vec2::ZERO {
            return;
        }
        if mods.command {
            let f = (scroll.y * 0.004).exp();
            self.zoom_by(f, hover.map(|p| p.x), lanes);
        } else if mods.alt {
            // Alt+tekerlek: işaretçinin altındaki track'in yüksekliği
            if let Some(p) = hover {
                let rs = rows_with(
                    &self.ed.project,
                    lanes.top() - self.tl.scroll_y,
                    &self.tl.heights,
                    &self.lane_extra(),
                );
                if let Some(r) = rs.iter().find(|r| p.y >= r.top && p.y < r.top + r.height) {
                    let id = self.ed.project.sequence.tracks_of(r.kind)[r.index].id;
                    let d = if scroll.y != 0.0 { scroll.y } else { scroll.x };
                    let h = (r.height + d * 0.25).clamp(MIN_TRACK_H, MAX_TRACK_H);
                    self.tl.heights.insert(id, h);
                }
            }
        } else if mods.shift || scroll.x.abs() > scroll.y.abs() {
            let d = if scroll.x != 0.0 { scroll.x } else { scroll.y };
            self.tl.scroll_secs = (self.tl.scroll_secs - (d / self.tl.px_per_sec) as f64).max(0.0);
        } else {
            self.tl.scroll_y -= scroll.y;
        }
    }

    fn hit_test(&self, pos: Pos2, lanes: &Rect, rows: &[Row]) -> Hit {
        if !lanes.contains(pos) {
            return Hit::None;
        }
        if self.lane_hit(pos, lanes, rows).is_some() {
            return Hit::Lane;
        }
        let seq = &self.ed.project.sequence;
        let Some((ri, row)) =
            rows.iter().enumerate().find(|(_, r)| pos.y >= r.top && pos.y < r.top + r.height)
        else {
            return Hit::Empty(None);
        };
        let track = &seq.tracks_of(row.kind)[row.index];
        let inner_top = row.top + 2.0;
        // Geçişler (önce, çünkü kesim noktasının üstündeler)
        for tr in &track.transitions {
            let Some(l) = track.clip(tr.left) else { continue };
            let (a, b) = tr.range(l.end());
            let x0 = self.x_of(a, lanes);
            let x1 = self.x_of(b, lanes);
            let r = Rect::from_min_max(
                pos2(x0, inner_top + 4.0),
                pos2(x1.max(x0 + 8.0), inner_top + 22.0),
            );
            if r.expand(2.0).contains(pos) {
                if (pos.x - x1).abs() < 5.0 || (pos.x - x0).abs() < 5.0 {
                    return Hit::TransitionEdge(tr.id);
                }
                return Hit::Transition(tr.id);
            }
        }
        for c in &track.clips {
            let x0 = self.x_of(c.start, lanes);
            let x1 = self.x_of(c.end(), lanes);
            if pos.x < x0 - 1.0 || pos.x > x1 + 1.0 {
                continue;
            }
            let w = x1 - x0;
            // Animasyon süre tutamaçları (seçili klip, gövdenin üstü)
            if self.ed.is_selected(c.id) && w > 24.0 && (pos.y - (row.top + 24.0)).abs() < 5.0 {
                if let Some(a) = c.anim_in {
                    if (pos.x - self.x_of(c.start + a.duration, lanes)).abs() < 6.0 {
                        return Hit::AnimLen(c.id, false);
                    }
                }
                if let Some(a) = c.anim_out {
                    if (pos.x - self.x_of(c.end() - a.duration, lanes)).abs() < 6.0 {
                        return Hit::AnimLen(c.id, true);
                    }
                }
            }
            // Lastik bant
            if self.tl.rubber_band && w > 12.0 && pos.y > row.top + 19.0 {
                let audio = c.is_audio();
                let a = band_anim(c);
                let geom = band_geom(row);
                for (i, k) in a.keys.iter().enumerate() {
                    let kx = self.x_of(c.start + k.time, lanes);
                    let ky = band_y(geom, band_norm(audio, k.value));
                    if (kx - pos.x).abs() < 5.0 && (ky - pos.y).abs() < 5.0 {
                        return Hit::BandKey(c.id, i);
                    }
                }
                let local = (self.t_of(pos.x, lanes) - c.start).clamp_to(Time::ZERO, c.duration);
                let y = band_y(geom, band_norm(audio, a.eval(local)));
                if (pos.y - y).abs() < 4.0 {
                    return Hit::BandLine(c.id, local);
                }
            }
            // Keyframe noktaları (seçili klibin alt kenarı)
            let ky = row.top + row.height - 8.0;
            if self.ed.is_selected(c.id) && (pos.y - ky).abs() < 7.0 {
                if let Some(k) = keyframe_times(c)
                    .into_iter()
                    .filter(|k| (self.x_of(c.start + *k, lanes) - pos.x).abs() < 6.0)
                    .min_by_key(|k| ((self.x_of(c.start + *k, lanes) - pos.x).abs() * 100.0) as i64)
                {
                    return Hit::Keyframe(c.id, k);
                }
            }
            // Solma tutamaçları (üst köşeler)
            if self.ed.is_selected(c.id) && pos.y < inner_top + 12.0 && w > 30.0 {
                let fi = self.x_of(c.start + c.fade_in, lanes);
                let fo = self.x_of(c.end() - c.fade_out, lanes);
                if (pos.x - fi).abs() < 6.0 {
                    return Hit::Fade(c.id, false);
                }
                if (pos.x - fo).abs() < 6.0 {
                    return Hit::Fade(c.id, true);
                }
            }
            if w > EDGE_ZONE * 2.5 {
                if pos.x - x0 < EDGE_ZONE {
                    return Hit::Edge(c.id, Edge::Start);
                }
                if x1 - pos.x < EDGE_ZONE {
                    return Hit::Edge(c.id, Edge::End);
                }
            }
            return Hit::Clip(c.id);
        }
        Hit::Empty(Some(ri))
    }

    /// Yapışılan noktanın adı (Ö35): oynatma kafası, giriş / çıkış, işaretçi, klip başı / sonu.
    fn snap_label(&self, t: Time) -> String {
        if t == self.ed.playhead {
            return tr("Oynatma kafası").to_string();
        }
        if Some(t) == self.ed.in_point {
            return tr("Giriş noktası").to_string();
        }
        if Some(t) == self.ed.out_point {
            return tr("Çıkış noktası").to_string();
        }
        if let Some(m) = self.ed.project.sequence.markers.iter().find(|m| m.time == t) {
            return if m.name.is_empty() {
                tr("İşaretçi").to_string()
            } else {
                format!("{}: {}", tr("İşaretçi"), m.name)
            };
        }
        let clips = self.ed.project.sequence.all_clips();
        for c in clips {
            if c.start == t {
                return tr("Klip başı").to_string();
            }
            if c.end() == t {
                return tr("Klip sonu").to_string();
            }
        }
        if t == Time::ZERO {
            return tr("Başlangıç").to_string();
        }
        String::new()
    }

    fn snap(
        &self,
        t: Time,
        exclude: &[ClipId],
        lanes: &Rect,
        base: &Project,
    ) -> (Time, Option<Time>) {
        if !self.prefs.snapping {
            return (t, None);
        }
        let mut pts = base.sequence.snap_points(exclude);
        pts.push(self.ed.playhead);
        if let Some(i) = self.ed.in_point {
            pts.push(i);
        }
        if let Some(o) = self.ed.out_point {
            pts.push(o);
        }
        let tol = Time::from_seconds((SNAP_PX / self.tl.px_per_sec) as f64);
        let best = pts.into_iter().filter(|p| (*p - t).abs() <= tol).min_by_key(|p| (*p - t).abs());
        let _ = lanes;
        match best {
            Some(p) => (p, Some(p)),
            None => (t, None),
        }
    }

    fn timeline_interaction(
        &mut self,
        ui: &mut Ui,
        lanes_resp: &egui::Response,
        ruler_resp: &egui::Response,
        lanes: &Rect,
        _ruler: &Rect,
        rows: &[Row],
    ) {
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let mods = ui.input(|i| i.modifiers);
        self.tl.snap_line = None;
        self.key_lanes_interaction(ui, lanes_resp, lanes, rows);

        // İmleç şekli
        if self.tl.drag.is_none() {
            if let Some(p) = lanes_resp.hover_pos() {
                let tool = self.tl.tool;
                match self.hit_test(p, lanes, rows) {
                    Hit::Clip(_) | Hit::Edge(..) if tool == Tool::Razor => {
                        ui.ctx().set_cursor_icon(CursorIcon::Crosshair)
                    }
                    Hit::Clip(_) if matches!(tool, Tool::Slip | Tool::Slide) => {
                        ui.ctx().set_cursor_icon(CursorIcon::ResizeColumn)
                    }
                    Hit::Edge(..) | Hit::TransitionEdge(_) => {
                        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                    }
                    Hit::Fade(..) | Hit::Keyframe(..) | Hit::AnimLen(..) => {
                        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal)
                    }
                    Hit::BandLine(..) => ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical),
                    Hit::BandKey(..) => ui.ctx().set_cursor_icon(CursorIcon::Move),
                    Hit::Clip(_) => ui.ctx().set_cursor_icon(CursorIcon::Grab),
                    _ => {}
                }
            }
        }

        // Cetvel: oynatma kafası
        if ruler_resp.drag_started() || ruler_resp.clicked() {
            // İşaretçi mi?
            let mut hit_marker = None;
            if let Some(p) = ruler_resp.interact_pointer_pos() {
                for m in &self.ed.project.sequence.markers {
                    if (self.x_of(m.time, lanes) - p.x).abs() < 6.0 {
                        hit_marker = Some(m.id);
                    }
                }
            }
            if let (Some(id), true) = (hit_marker, ruler_resp.drag_started()) {
                self.tl.drag = Some(Drag::Marker { base: self.ed.project.clone(), id });
            } else if ruler_resp.drag_started() {
                self.tl.drag = Some(Drag::Playhead);
            }
            if let Some(p) = ruler_resp.interact_pointer_pos() {
                if hit_marker.is_none() || ruler_resp.clicked() {
                    let t = self.t_of(p.x, lanes).max(Time::ZERO);
                    self.seek(self.ed.fps().snap_round(t), true);
                }
            }
        }
        if ruler_resp.secondary_clicked() {
            if let Some(p) = ruler_resp.interact_pointer_pos() {
                self.tl.context = Some((Hit::Ruler, self.t_of(p.x, lanes), None));
            }
        }

        // Kütüphaneden bırakma
        if let Some(payload) = lanes_resp.dnd_hover_payload::<DragPayload>() {
            if let Some(p) = lanes_resp.hover_pos() {
                self.draw_drop_hint(ui, &payload, p, lanes, rows);
            }
        }
        if let Some(payload) = lanes_resp.dnd_release_payload::<DragPayload>() {
            if let Some(p) = lanes_resp.hover_pos().or(pointer) {
                self.handle_drop(&payload, p, lanes, rows, mods.alt);
            }
        }

        // Sürükleme başlangıcı
        if lanes_resp.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
            let hit = self.hit_test(origin, lanes, rows);
            let base = self.ed.project.clone();
            let tool = self.tl.tool;
            let row_of = |id: ClipId| {
                base.sequence
                    .track_of_clip(id)
                    .and_then(|t| base.sequence.track_position(t.id))
                    .and_then(|(k, i)| rows.iter().find(|r| r.kind == k && r.index == i).copied())
            };
            self.tl.drag = match hit {
                Hit::Lane => None,
                _ if tool == Tool::Razor => None,
                Hit::BandLine(id, local) => {
                    let seg =
                        base.sequence.clip(id).and_then(|c| band_segment(band_anim(c), local));
                    let geom = row_of(id).map(|r| band_geom(&r)).unwrap_or((0.0, 40.0));
                    Some(Drag::Band { base, id, start_y: origin.y, seg, geom })
                }
                Hit::BandKey(id, index) => {
                    let geom = row_of(id).map(|r| band_geom(&r)).unwrap_or((0.0, 40.0));
                    Some(Drag::BandKey { base, id, index, geom })
                }
                Hit::AnimLen(id, out) => Some(Drag::AnimLen { base, id, out }),
                Hit::Edge(id, edge) if tool == Tool::Roll => {
                    // Kesimin solundaki klip
                    let left = match edge {
                        Edge::End => Some(id),
                        Edge::Start => base.sequence.track_of_clip(id).and_then(|t| {
                            let c = t.clip(id)?;
                            t.clips.iter().find(|x| x.end() == c.start).map(|x| x.id)
                        }),
                    };
                    match left {
                        Some(left) => Some(Drag::Roll { base, left }),
                        None => Some(Drag::Trim { base, id, edge, ripple: false, linked: true }),
                    }
                }
                Hit::Edge(id, edge) if tool == Tool::Rate => Some(Drag::Rate { base, id, edge }),
                Hit::Edge(id, edge) if tool == Tool::Ripple => {
                    Some(Drag::Trim { base, id, edge, ripple: true, linked: !mods.alt })
                }
                Hit::Clip(id) if tool == Tool::Slip => {
                    self.ed.select_only(id);
                    Some(Drag::Slip { base, id, start: origin })
                }
                Hit::Clip(id) if tool == Tool::Slide => {
                    self.ed.select_only(id);
                    Some(Drag::Slide { base, id, start: origin })
                }
                Hit::Edge(id, edge) => {
                    let main = base.sequence.video_tracks.first().map(|t| t.id);
                    let on_main = base.sequence.track_id_of_clip(id) == main;
                    // Ctrl: dalgalı kırpma; Alt: yalnızca bu klip (J / L kesim)
                    let ripple = mods.command || (base.sequence.magnetic_main_track && on_main);
                    Some(Drag::Trim { base, id, edge, ripple, linked: !mods.alt })
                }
                Hit::Fade(id, out) => Some(Drag::Fade { base, id, out }),
                Hit::Keyframe(id, from) => Some(Drag::Keyframe { base, id, from }),
                Hit::TransitionEdge(id) | Hit::Transition(id) => {
                    let cut = base
                        .sequence
                        .transition(id)
                        .and_then(|t| base.sequence.clip(t.left))
                        .map(|c| c.end())
                        .unwrap_or_default();
                    self.ed.selected_transition = Some(id);
                    Some(Drag::TransitionLen { base, id, cut })
                }
                Hit::Clip(id) => {
                    if !self.ed.is_selected(id) {
                        if mods.command || mods.shift {
                            self.ed.selection.push(id);
                        } else {
                            self.ed.select_only(id);
                        }
                    }
                    let (kind, idx) = base
                        .sequence
                        .track_of_clip(id)
                        .and_then(|t| base.sequence.track_position(t.id))
                        .unwrap_or((TrackKind::Video, 0));
                    let anchor_row =
                        rows.iter().position(|r| r.kind == kind && r.index == idx).unwrap_or(0);
                    let main = base.sequence.video_tracks.first().map(|t| t.id);
                    let magnetic = base.sequence.magnetic_main_track
                        && base.sequence.track_id_of_clip(id) == main;
                    let ids = self.ed.selection.clone();
                    Some(Drag::Move {
                        base,
                        ids,
                        anchor: id,
                        kind,
                        anchor_row,
                        start: origin,
                        magnetic,
                    })
                }
                Hit::Empty(_) => Some(Drag::Marquee {
                    start: origin,
                    additive: mods.command || mods.shift,
                    base_sel: self.ed.selection.clone(),
                }),
                _ => None,
            };
        }

        // Sürükleme
        let dragging = lanes_resp.dragged() || ruler_resp.dragged();
        if let (true, Some(p), Some(drag)) = (dragging, pointer, self.tl.drag.clone()) {
            match drag {
                Drag::Playhead => {
                    let t = self.t_of(p.x, lanes).max(Time::ZERO);
                    self.seek(self.ed.fps().snap_round(t), true);
                    self.autoscroll(p.x, lanes);
                }
                Drag::Marker { base, id } => {
                    let t = self.t_of(p.x, lanes).max(Time::ZERO);
                    let mut proj = base.clone();
                    if let Some(m) = proj.sequence.markers.iter_mut().find(|m| m.id == id) {
                        m.time = self.ed.fps().snap_round(t);
                    }
                    proj.sequence.markers.sort_by_key(|m| m.time);
                    self.ed.project = proj;
                    self.ed.touch();
                }
                Drag::Move { base, ids, anchor, kind, anchor_row, start, magnetic } => {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    let Some(ac) = base.sequence.clip(anchor) else { return };
                    let raw_delta =
                        Time::from_seconds(((p.x - start.x) / self.tl.px_per_sec) as f64);
                    let moving = base.sequence.expand_links(&ids);
                    // Kenarları yapıştır
                    let mut delta = raw_delta;
                    let (s1, l1) = self.snap(ac.start + raw_delta, &moving, lanes, &base);
                    let (s2, l2) = self.snap(ac.end() + raw_delta, &moving, lanes, &base);
                    if l1.is_some() {
                        delta = s1 - ac.start;
                        self.tl.snap_line = l1;
                    } else if l2.is_some() {
                        delta = s2 - ac.end();
                        self.tl.snap_line = l2;
                    }
                    // Track kaydırma
                    let under = rows.iter().position(|r| p.y >= r.top && p.y < r.top + r.height);
                    let mut shift = 0i32;
                    if let Some(u) = under {
                        let ru = rows[u];
                        let ra = rows[anchor_row];
                        if ru.kind == kind {
                            shift = ru.index as i32 - ra.index as i32;
                        }
                    }
                    let mut proj = base.clone();
                    if magnetic && shift == 0 && kind == TrackKind::Video {
                        let drop = ac.start + delta + ac.duration / 2;
                        let _ = edit::reorder_main_track(&mut proj, &ids, drop);
                    } else {
                        let _ = edit::move_clips(&mut proj, &ids, delta, Some((kind, shift)));
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                    self.autoscroll(p.x, lanes);
                    let sign = if delta.0 < 0 { "−" } else { "+" };
                    self.tl.drag_info = Some(format!(
                        "{sign}{}  →  {}",
                        regina_core::time::format_timecode(delta.abs(), self.ed.fps()),
                        regina_core::time::format_timecode(ac.start + delta, self.ed.fps())
                    ));
                }
                Drag::Trim { base, id, edge, ripple, linked } => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    let t = self.t_of(p.x, lanes);
                    let (t, line) = self.snap(t, &base.sequence.linked_clips(id), lanes, &base);
                    self.tl.snap_line = line;
                    let t = if line.is_some() { t } else { self.ed.fps().snap_round(t) };
                    let mut proj = base.clone();
                    let _ = edit::trim_clip_ex(&mut proj, id, edge, t, ripple, linked);
                    if let Some(c) = proj.sequence.clip(id) {
                        let fd = self.ed.frame_duration();
                        self.tl.trim_preview = Some(match edge {
                            Edge::End => ((c.end() - fd).max(Time::ZERO), c.end()),
                            Edge::Start => ((c.start - fd).max(Time::ZERO), c.start),
                        });
                    }
                    if let (Some(a), Some(b)) = (base.sequence.clip(id), proj.sequence.clip(id)) {
                        let d = b.duration - a.duration;
                        let sign = if d.0 < 0 { "−" } else { "+" };
                        self.tl.drag_info = Some(format!(
                            "{sign}{}  ·  {} {}",
                            regina_core::time::format_timecode(d.abs(), self.ed.fps()),
                            tr("süre"),
                            regina_core::time::format_timecode(b.duration, self.ed.fps())
                        ));
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                }
                Drag::Fade { base, id, out } => {
                    let t = self.t_of(p.x, lanes);
                    let mut proj = base.clone();
                    let linked = proj.sequence.linked_clips(id);
                    if let Some(c) = proj.sequence.clip(id).cloned() {
                        let len = if out { c.end() - t } else { t - c.start };
                        let len = len.clamp_to(Time::ZERO, c.duration / 2);
                        for lid in linked {
                            if let Some(cm) = proj.sequence.clip_mut(lid) {
                                if out {
                                    cm.fade_out = len;
                                } else {
                                    cm.fade_in = len;
                                }
                            }
                        }
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                }
                Drag::Keyframe { base, id, from } => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    let Some(c) = base.sequence.clip(id) else { return };
                    let t = self.ed.fps().snap_round(self.t_of(p.x, lanes));
                    let to = (t - c.start).clamp_to(Time::ZERO, c.duration);
                    let tol = self.ed.frame_duration() / 2;
                    let mut proj = base.clone();
                    if let Some(cm) = proj.sequence.clip_mut(id) {
                        move_clip_keys(cm, from, to, tol);
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                    self.seek(c.start + to, false);
                }
                Drag::Roll { base, left } => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    let t = self.t_of(p.x, lanes);
                    let (t, line) = self.snap(t, &base.sequence.linked_clips(left), lanes, &base);
                    self.tl.snap_line = line;
                    let t = if line.is_some() { t } else { self.ed.fps().snap_round(t) };
                    let mut proj = base.clone();
                    let _ = regina_core::pro::roll_edit(&mut proj, left, t);
                    if let Some(c) = proj.sequence.clip(left) {
                        let fd = self.ed.frame_duration();
                        self.tl.trim_preview = Some(((c.end() - fd).max(Time::ZERO), c.end()));
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                }
                Drag::Rate { base, id, edge } => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    let t = self.ed.fps().snap_round(self.t_of(p.x, lanes));
                    let mut proj = base.clone();
                    let _ = regina_core::pro::rate_stretch(&mut proj, id, edge, t);
                    self.ed.project = proj;
                    self.ed.touch();
                }
                Drag::Slip { base, id, start } => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeColumn);
                    let dt = Time::from_seconds(((p.x - start.x) / self.tl.px_per_sec) as f64);
                    let dt = self.ed.fps().snap_round(dt);
                    let mut proj = base.clone();
                    let _ = regina_core::pro::slip_clip(&mut proj, id, Time::ZERO - dt);
                    if let Some(c) = proj.sequence.clip(id) {
                        let fd = self.ed.frame_duration();
                        self.tl.trim_preview = Some((c.start, (c.end() - fd).max(c.start)));
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                    // Kaynak monitöründe yeni giriş karesini göster
                    if let Some(c) = self.ed.project.sequence.clip(id) {
                        if let Some(a) = c.asset() {
                            if self.source.asset == Some(a) {
                                self.source.playhead = c.source_in;
                            }
                        }
                    }
                }
                Drag::Slide { base, id, start } => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeColumn);
                    let dt = Time::from_seconds(((p.x - start.x) / self.tl.px_per_sec) as f64);
                    let dt = self.ed.fps().snap_round(dt);
                    let mut proj = base.clone();
                    let _ = regina_core::pro::slide_clip(&mut proj, id, dt);
                    if let Some(c) = proj.sequence.clip(id) {
                        let fd = self.ed.frame_duration();
                        self.tl.trim_preview = Some(((c.start - fd).max(Time::ZERO), c.end()));
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                }
                Drag::Band { base, id, start_y, seg, geom } => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                    let dn = -(p.y - start_y) / (geom.1 - 4.0).max(1.0);
                    let mut proj = base.clone();
                    let mut info = None;
                    if let Some(c) = proj.sequence.clip_mut(id) {
                        let audio = c.is_audio();
                        let a = band_anim_mut(c);
                        match seg {
                            None => {
                                a.value = band_denorm(audio, band_norm(audio, a.value) + dn);
                                info = Some(band_text(audio, a.value));
                            }
                            Some((i, j)) => {
                                let mut ks = vec![i];
                                if j != i {
                                    ks.push(j);
                                }
                                for k in ks {
                                    if let Some(kf) = a.keys.get_mut(k) {
                                        kf.value =
                                            band_denorm(audio, band_norm(audio, kf.value) + dn);
                                    }
                                }
                                info = a.keys.get(i).map(|k| band_text(audio, k.value));
                            }
                        }
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                    self.tl.drag_info = info;
                }
                Drag::BandKey { base, id, index, geom } => {
                    ui.ctx().set_cursor_icon(CursorIcon::Move);
                    let fd = self.ed.frame_duration();
                    let fps = self.ed.fps();
                    let tl_t = self.t_of(p.x, lanes);
                    let mut proj = base.clone();
                    let mut info = None;
                    if let Some(c) = proj.sequence.clip_mut(id) {
                        let audio = c.is_audio();
                        let (cs, dur) = (c.start, c.duration);
                        let a = band_anim_mut(c);
                        if index < a.keys.len() {
                            let lo =
                                if index > 0 { a.keys[index - 1].time + fd } else { Time::ZERO };
                            let hi = if index + 1 < a.keys.len() {
                                a.keys[index + 1].time - fd
                            } else {
                                dur
                            };
                            let t = fps.snap_round(tl_t - cs).clamp_to(lo, hi.max(lo));
                            let n = (geom.0 - 2.0 - p.y) / (geom.1 - 4.0).max(1.0);
                            a.keys[index].time = t;
                            a.keys[index].value = band_denorm(audio, n);
                            info = Some(band_text(audio, a.keys[index].value));
                        }
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                    self.tl.drag_info = info;
                }
                Drag::AnimLen { base, id, out } => {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    let fd = self.ed.frame_duration();
                    let t = self.ed.fps().snap_round(self.t_of(p.x, lanes));
                    let mut proj = base.clone();
                    let mut info = None;
                    if let Some(c) = proj.sequence.clip_mut(id) {
                        let d = if out { c.end() - t } else { t - c.start };
                        let d = d.clamp_to(fd, c.duration);
                        let slot = if out { &mut c.anim_out } else { &mut c.anim_in };
                        if let Some(a) = slot {
                            a.duration = d;
                        }
                        info = Some(format!(
                            "{} {}",
                            tr("Animasyon"),
                            regina_core::time::format_timecode(d, self.ed.fps())
                        ));
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                    self.tl.drag_info = info;
                }
                Drag::TransitionLen { base, id, cut } => {
                    let t = self.t_of(p.x, lanes);
                    let half = (t - cut).abs();
                    let mut proj = base.clone();
                    if let Some(tr) = proj.sequence.transition_mut(id) {
                        tr.duration = (half * 2).max(self.ed.frame_duration() * 2);
                    }
                    for track in proj.sequence.tracks_mut() {
                        edit::cleanup_transitions(track);
                    }
                    self.ed.project = proj;
                    self.ed.touch();
                }
                Drag::Marquee { start, additive, base_sel } => {
                    let r = Rect::from_two_pos(start, p);
                    let mut sel = if additive { base_sel.clone() } else { Vec::new() };
                    for row in rows {
                        let track = &self.ed.project.sequence.tracks_of(row.kind)[row.index];
                        if row.top > r.bottom() || row.top + row.height < r.top() {
                            continue;
                        }
                        for c in &track.clips {
                            let x0 = self.x_of(c.start, lanes);
                            let x1 = self.x_of(c.end(), lanes);
                            if x1 >= r.left() && x0 <= r.right() && !sel.contains(&c.id) {
                                sel.push(c.id);
                            }
                        }
                    }
                    self.ed.selection = sel;
                    ui.painter_at(*lanes).rect(
                        r,
                        2,
                        theme::accent().gamma_multiply(0.15),
                        Stroke::new(1.0, theme::accent()),
                        StrokeKind::Inside,
                    );
                }
            }
        }

        // Sürükleme sonu
        if (lanes_resp.drag_stopped() || ruler_resp.drag_stopped()) && self.tl.drag.is_some() {
            if let Some(drag) = self.tl.drag.take() {
                self.tl.drag_info = None;
                self.tl.trim_preview = None;
                match drag {
                    Drag::Move { base, .. } => self.ed.commit_from(&base, tr("Taşı")),
                    Drag::Trim { base, .. } => self.ed.commit_from(&base, tr("Kırp")),
                    Drag::Fade { base, .. } => self.ed.commit_from(&base, tr("Solma")),
                    Drag::Keyframe { base, .. } => self.ed.commit_from(&base, tr("Keyframe taşı")),
                    Drag::TransitionLen { base, .. } => {
                        self.ed.commit_from(&base, tr("Geçiş süresi"))
                    }
                    Drag::Marker { base, .. } => self.ed.commit_from(&base, tr("İşaretçiyi taşı")),
                    Drag::Roll { base, .. } => self.ed.commit_from(&base, tr("Yuvarlama")),
                    Drag::Rate { base, .. } => self.ed.commit_from(&base, tr("Hız germe")),
                    Drag::Slip { base, .. } => self.ed.commit_from(&base, tr("Slip")),
                    Drag::Slide { base, .. } => self.ed.commit_from(&base, tr("Slide")),
                    Drag::Band { base, .. } | Drag::BandKey { base, .. } => {
                        self.ed.commit_from(&base, tr("Lastik bant"))
                    }
                    Drag::AnimLen { base, .. } => {
                        self.ed.commit_from(&base, tr("Animasyon süresi"))
                    }
                    _ => {}
                }
            }
        }

        // Tıklama
        if lanes_resp.clicked() && self.tl.tool == Tool::Razor {
            if let Some(p) = lanes_resp.interact_pointer_pos() {
                if let Hit::Clip(id) | Hit::Edge(id, _) | Hit::Fade(id, _) =
                    self.hit_test(p, lanes, rows)
                {
                    let t = self.t_of(p.x, lanes);
                    let (t, line) = self.snap(t, &[], lanes, &self.ed.project.clone());
                    let t = if line.is_some() { t } else { self.ed.fps().snap_round(t) };
                    let ids = if mods.shift {
                        // Shift: tüm track'lerde böl
                        self.ed
                            .project
                            .sequence
                            .all_clips()
                            .filter(|c| c.contains(t))
                            .map(|c| c.id)
                            .collect()
                    } else {
                        vec![id]
                    };
                    self.ed.apply(tr("Böl"), |p| edit::split_at(p, &ids, t).map(|_| ()));
                }
            }
        } else if lanes_resp.clicked() {
            if let Some(p) = lanes_resp.interact_pointer_pos() {
                match self.hit_test(p, lanes, rows) {
                    Hit::Keyframe(id, t) => {
                        if let Some(c) = self.ed.project.sequence.clip(id) {
                            let at = c.start + t;
                            self.seek(at, false);
                        }
                    }
                    Hit::BandLine(id, local) if mods.command => {
                        // Ctrl+tık: lastik bantta nokta ekle
                        self.ed.apply(tr("Lastik bant noktası"), |p| {
                            let c = p.sequence.clip_mut(id).ok_or(edit::EditError::ClipNotFound)?;
                            let a = band_anim_mut(c);
                            let v = a.eval(local);
                            a.set_key(local, v);
                            Ok(())
                        });
                    }
                    Hit::BandKey(id, i) if mods.alt => {
                        // Alt+tık: noktayı sil
                        self.ed.apply(tr("Lastik bant noktası"), |p| {
                            let c = p.sequence.clip_mut(id).ok_or(edit::EditError::ClipNotFound)?;
                            band_anim_mut(c).remove_key(i);
                            Ok(())
                        });
                    }
                    Hit::Lane => {}
                    Hit::Clip(id)
                    | Hit::Edge(id, _)
                    | Hit::Fade(id, _)
                    | Hit::BandLine(id, _)
                    | Hit::BandKey(id, _)
                    | Hit::AnimLen(id, _) => {
                        if mods.command {
                            if let Some(i) = self.ed.selection.iter().position(|x| *x == id) {
                                self.ed.selection.remove(i);
                            } else {
                                self.ed.selection.push(id);
                            }
                        } else if mods.shift {
                            if !self.ed.is_selected(id) {
                                self.ed.selection.push(id);
                            }
                        } else {
                            self.ed.select_only(id);
                        }
                    }
                    Hit::Transition(id) | Hit::TransitionEdge(id) => {
                        self.ed.selection.clear();
                        self.ed.selected_transition = Some(id);
                    }
                    Hit::Empty(_) => {
                        self.ed.selection.clear();
                        self.ed.selected_transition = None;
                        let t = self.t_of(p.x, lanes).max(Time::ZERO);
                        self.seek(self.ed.fps().snap_round(t), true);
                    }
                    _ => {}
                }
            }
        }
        if lanes_resp.double_clicked() {
            if let Some(p) = lanes_resp.interact_pointer_pos() {
                if let Hit::Clip(id) = self.hit_test(p, lanes, rows) {
                    if self.ed.project.sequence.clip(id).is_some_and(|c| c.nested().is_some()) {
                        self.open_nested(id);
                    } else if let Some(c) = self.ed.project.sequence.clip(id) {
                        // Klibin başına git
                        let t = c.start;
                        self.seek(t, false);
                    }
                }
            }
        }
        if lanes_resp.secondary_clicked() {
            if let Some(p) = lanes_resp.interact_pointer_pos() {
                let hit = self.hit_test(p, lanes, rows);
                if let Hit::Clip(id)
                | Hit::Edge(id, _)
                | Hit::BandLine(id, _)
                | Hit::BandKey(id, _) = hit
                {
                    if !self.ed.is_selected(id) {
                        self.ed.select_only(id);
                    }
                }
                if let Hit::Transition(id) = hit {
                    self.ed.selected_transition = Some(id);
                }
                let row = rows.iter().position(|r| p.y >= r.top && p.y < r.top + r.height);
                self.tl.context = Some((hit, self.t_of(p.x, lanes), row));
            }
        }
        let ctx_target = self.tl.context;
        lanes_resp.context_menu(|ui| self.timeline_context_menu(ui, ctx_target, rows));
        ruler_resp.context_menu(|ui| self.timeline_context_menu(ui, ctx_target, rows));
    }

    fn autoscroll(&mut self, x: f32, lanes: &Rect) {
        let margin = 30.0;
        if x > lanes.right() - margin {
            self.tl.scroll_secs += (8.0 / self.tl.px_per_sec) as f64;
        } else if x < lanes.left() + margin && self.tl.scroll_secs > 0.0 {
            self.tl.scroll_secs =
                (self.tl.scroll_secs - (8.0 / self.tl.px_per_sec) as f64).max(0.0);
        }
    }

    fn timeline_context_menu(
        &mut self,
        ui: &mut Ui,
        target: Option<(Hit, Time, Option<usize>)>,
        rows: &[Row],
    ) {
        let Some((hit, t, row)) = target else {
            ui.close();
            return;
        };
        match hit {
            Hit::Lane => self.key_lane_menu(ui),
            Hit::Clip(_)
            | Hit::Edge(..)
            | Hit::Fade(..)
            | Hit::Keyframe(..)
            | Hit::BandLine(..)
            | Hit::BandKey(..)
            | Hit::AnimLen(..) => {
                use crate::keymap::Cmd;
                use crate::widgets::{MenuItem as Mi, submenu};
                let pc = self.ed.primary_clip().map(|c| (c.id, c.is_audio(), c.asset(), c.enabled));
                let Some((pid, audio, asset, enabled)) = pc else {
                    ui.close();
                    return;
                };
                let seq = &self.ed.project.sequence;
                let sel: Vec<&regina_core::Clip> =
                    self.ed.selection.iter().filter_map(|id| seq.clip(*id)).collect();
                let linked = sel.iter().any(|c| c.link.is_some());
                let grouped = sel.iter().any(|c| c.group.is_some());
                let many = sel.len() > 1;
                let texts = sel.iter().filter(|c| c.is_text()).count();
                let has_markers = seq.clip(pid).is_some_and(|c| !c.markers.is_empty());
                let km = self.keymap.clone();
                let key = |c: Cmd| km.hint(c);
                if Mi::new(tr("Böl")).icon(icons::SPLIT).shortcut(key(Cmd::Split)).show(ui) {
                    let ids = self.ed.selection.clone();
                    let at = self.ed.playhead;
                    self.ed.apply(tr("Böl"), |p| edit::split_at(p, &ids, at).map(|_| ()));
                }
                if Mi::new(tr("Kes")).shortcut(key(Cmd::Cut)).show(ui) {
                    self.cut();
                }
                if Mi::new(tr("Kopyala")).icon(icons::COPY).shortcut(key(Cmd::Copy)).show(ui) {
                    self.copy();
                }
                if Mi::new(tr("Çoğalt")).shortcut(key(Cmd::Duplicate)).show(ui) {
                    self.duplicate();
                }
                if Mi::new(tr("Özellikleri yapıştır…"))
                    .icon(icons::PASTE)
                    .shortcut(key(Cmd::PasteAttributes))
                    .enabled(!self.ed.clipboard.is_empty(), tr("Önce bir klibi kopyalayın"))
                    .tip(tr(
                        "Panodaki klibin efekt, dönüşüm ve ses ayarlarını seçili kliplere uygular",
                    ))
                    .show(ui)
                {
                    self.open_paste_attributes();
                }
                ui.separator();
                if Mi::new(tr("Hız…")).icon(icons::SPEED).show(ui) {
                    self.focus_inspector_search(tr("Hız"));
                }
                if Mi::new(tr("Kare dondur")).icon(icons::FREEZE).show(ui) {
                    self.freeze_frame();
                }
                if Mi::new(if enabled { tr("Devre dışı bırak") } else { tr("Etkinleştir") })
                    .show(ui)
                {
                    self.toggle_enabled_selection();
                }
                if audio && Mi::new(tr("Ses seviyesini normalleştir")).show(ui) {
                    self.normalize_selection();
                }
                ui.separator();
                if grouped {
                    if Mi::new(tr("Grubu çöz"))
                        .icon(icons::UNGROUP)
                        .shortcut(key(Cmd::UngroupClips))
                        .show(ui)
                    {
                        self.group_selection(false);
                    }
                } else if Mi::new(tr("Klipleri grupla"))
                    .icon(icons::GROUP)
                    .shortcut(key(Cmd::GroupClips))
                    .enabled(many, tr("En az iki klip seçin"))
                    .show(ui)
                {
                    self.group_selection(true);
                }
                if linked {
                    if Mi::new(tr("Ses ve görüntüyü ayır")).icon(icons::UNLINKED).show(ui) {
                        let ids = self.ed.selection.clone();
                        self.ed.apply(tr("Bağı kopar"), |p| edit::unlink(p, &ids));
                    }
                } else if many && Mi::new(tr("Bağla")).icon(icons::LINKED).show(ui) {
                    let ids = self.ed.selection.clone();
                    self.ed.apply(tr("Bağla"), |p| edit::link(p, &ids));
                }
                if Mi::new(tr("Klip işaretçisi ekle"))
                    .icon(icons::CLIP_MARKER)
                    .shortcut(key(Cmd::AddClipMarker))
                    .show(ui)
                {
                    let at = self.ed.fps().snap_round(t);
                    self.ed.apply(tr("Klip işaretçisi ekle"), |p| {
                        edit::add_clip_marker(p, pid, at, "").map(|_| ())
                    });
                }
                if has_markers && Mi::new(tr("Klip işaretçilerini temizle")).show(ui) {
                    self.ed.apply(tr("Klip işaretçilerini temizle"), |p| {
                        if let Some(c) = p.sequence.clip_mut(pid) {
                            c.markers.clear();
                        }
                        Ok(())
                    });
                }
                if let Some(aid) = asset {
                    if Mi::new(tr("Kaynağı değiştir"))
                        .icon(icons::REPLACE)
                        .shortcut(key(Cmd::ReplaceEdit))
                        .enabled(!self.lib.selected.is_empty(), tr("Kütüphanede bir medya seçin"))
                        .tip(tr("Kütüphanede seçili medyayı kullanır; medyayı Alt ile klibin üzerine de bırakabilirsiniz"))
                        .show(ui)
                    {
                        self.replace_edit(Some(pid), None);
                    }
                    if Mi::new(tr("Kütüphanede göster")).show(ui) {
                        self.reveal_in_library(aid);
                    }
                    let audio_file = self
                        .ed
                        .project
                        .asset(aid)
                        .is_some_and(|a| a.kind == MediaKind::Audio && !a.missing);
                    let editing = self.asset_editing(aid).is_some();
                    if audio_file
                        && Mi::new(if editing {
                            tr("Ses düzenleyicide göster")
                        } else {
                            tr("Seste düzenle")
                        })
                        .icon(icons::AUDIO)
                        .tip(tr("Ses düzenleyicide açar; kaydettiğinizde klip güncellenir"))
                        .show(ui)
                    {
                        self.edit_asset(aid);
                    }
                    let image_file = self
                        .ed
                        .project
                        .asset(aid)
                        .is_some_and(|a| a.kind == MediaKind::Image && !a.missing);
                    if image_file
                        && Mi::new(if editing {
                            tr("Görsel düzenleyicide göster")
                        } else {
                            tr("Görselde düzenle")
                        })
                        .icon(icons::IMAGE_DOC)
                        .tip(tr("Görsel düzenleyicide açar; kaydettiğinizde klip güncellenir"))
                        .show(ui)
                    {
                        self.edit_asset(aid);
                    }
                    if audio && Mi::new(tr("Ritimleri bul ve işaretle")).icon(icons::BEAT).show(ui)
                    {
                        self.detect_beats(pid);
                    }
                }
                if texts >= 1 {
                    ui.separator();
                    if self.ed.primary_clip().is_some_and(|c| c.is_text())
                        && Mi::new(tr("Altyazıyı böl (oynatma kafasında)")).show(ui)
                    {
                        self.split_caption(pid);
                    }
                    if texts >= 2 && Mi::new(tr("Altyazıları birleştir")).show(ui) {
                        self.merge_captions();
                    }
                }
                submenu(ui, "", tr("Renk etiketi"), |ui| {
                    let colors = [
                        ("—", None),
                        (icons::DOT, Some(Color::rgb(0.85, 0.3, 0.3))),
                        (icons::DOT, Some(Color::rgb(0.9, 0.6, 0.2))),
                        (icons::DOT, Some(Color::rgb(0.85, 0.8, 0.25))),
                        (icons::DOT, Some(Color::rgb(0.3, 0.7, 0.35))),
                        (icons::DOT, Some(Color::rgb(0.3, 0.5, 0.85))),
                        (icons::DOT, Some(Color::rgb(0.6, 0.4, 0.8))),
                    ];
                    ui.horizontal(|ui| {
                        for (txt, c) in colors {
                            let col = c.map(to_color32).unwrap_or(theme::text());
                            let mut rt = egui::RichText::new(txt).color(col);
                            if c.is_some() {
                                rt = rt.family(icons::fill_family());
                            }
                            if ui.button(rt).clicked() {
                                let ids = self.ed.selection.clone();
                                self.ed.apply(tr("Renk etiketi"), |p| {
                                    for id in &ids {
                                        if let Some(cl) = p.sequence.clip_mut(*id) {
                                            cl.label_color = c;
                                        }
                                    }
                                    Ok(())
                                });
                                ui.close();
                            }
                        }
                    });
                });
                ui.separator();
                if Mi::new(tr("Sil"))
                    .icon(icons::DELETE)
                    .shortcut(key(Cmd::Delete))
                    .danger()
                    .show(ui)
                {
                    self.delete_selection(false);
                }
                if Mi::new(tr("Boşluğu kapatarak sil"))
                    .icon(icons::RIPPLE_DELETE)
                    .shortcut(key(Cmd::RippleDelete))
                    .danger()
                    .show(ui)
                {
                    self.delete_selection(true);
                }
            }
            Hit::Transition(id) | Hit::TransitionEdge(id) => {
                if ui.button(tr("Geçişi sil")).clicked() {
                    self.ed.apply(tr("Geçişi sil"), |p| edit::remove_transition(p, id));
                    ui.close();
                }
            }
            Hit::Empty(_) | Hit::None => {
                if let Some(ri) = row {
                    let r = rows[ri];
                    let track_id = self.ed.project.sequence.tracks_of(r.kind)[r.index].id;
                    if ui.button(tr("Boşluğu kapat")).clicked() {
                        self.ed
                            .apply(tr("Boşluğu kapat"), |p| edit::close_gap_at(p, track_id, t));
                        ui.close();
                    }
                    if ui.button(tr("Tüm boşlukları kapat")).clicked() {
                        self.ed.apply(tr("Tüm boşlukları kapat"), |p| {
                            edit::close_all_gaps(p, track_id)
                        });
                        ui.close();
                    }
                }
                if !self.ed.clipboard.is_empty() && ui.button(tr("Yapıştır")).clicked() {
                    self.seek(t, false);
                    self.paste();
                    ui.close();
                }
                if ui.button(tr("İşaretçi ekle")).clicked() {
                    let at = self.ed.fps().snap_round(t);
                    self.ed.apply(tr("İşaretçi ekle"), |p| {
                        edit::add_marker(p, at, "");
                        Ok(())
                    });
                    ui.close();
                }
            }
            Hit::Ruler => {
                if ui
                    .add(
                        egui::Button::new(tr("Giriş noktası"))
                            .shortcut_text(self.keymap.hint(crate::keymap::Cmd::MarkIn)),
                    )
                    .clicked()
                {
                    self.ed.in_point = Some(self.ed.fps().snap_round(t));
                    ui.close();
                }
                if ui
                    .add(
                        egui::Button::new(tr("Çıkış noktası"))
                            .shortcut_text(self.keymap.hint(crate::keymap::Cmd::MarkOut)),
                    )
                    .clicked()
                {
                    self.ed.out_point = Some(self.ed.fps().snap_round(t));
                    ui.close();
                }
                if ui.button(tr("Giriş/çıkışı temizle")).clicked() {
                    self.ed.in_point = None;
                    self.ed.out_point = None;
                    ui.close();
                }
                if ui.button(tr("İşaretçi ekle")).clicked() {
                    let at = self.ed.fps().snap_round(t);
                    self.ed.apply(tr("İşaretçi ekle"), |p| {
                        edit::add_marker(p, at, "");
                        Ok(())
                    });
                    ui.close();
                }
                let near: Vec<MarkerId> = self
                    .ed
                    .project
                    .sequence
                    .markers
                    .iter()
                    .filter(|m| {
                        (m.time - t).abs() < Time::from_seconds((8.0 / self.tl.px_per_sec) as f64)
                    })
                    .map(|m| m.id)
                    .collect();
                if !near.is_empty() && ui.button(tr("İşaretçiyi sil")).clicked() {
                    self.ed.apply(tr("İşaretçiyi sil"), |p| {
                        for id in &near {
                            edit::remove_marker(p, *id);
                        }
                        Ok(())
                    });
                    ui.close();
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Bırakma
    // -----------------------------------------------------------------------

    fn drop_target(&self, pos: Pos2, lanes: &Rect, rows: &[Row]) -> (Time, Option<Row>) {
        let t = self.t_of(pos.x, lanes).max(Time::ZERO);
        let row = rows.iter().copied().find(|r| pos.y >= r.top && pos.y < r.top + r.height);
        (t, row)
    }

    fn draw_drop_hint(
        &self,
        ui: &Ui,
        payload: &DragPayload,
        pos: Pos2,
        lanes: &Rect,
        rows: &[Row],
    ) {
        let (t, row) = self.drop_target(pos, lanes, rows);
        let painter = ui.painter_at(*lanes);
        let x = self.x_of(t, lanes);
        let alt = ui.input(|i| i.modifiers.alt);
        let clip_under = match self.hit_test(pos, lanes, rows) {
            Hit::Clip(id) | Hit::Edge(id, _) => self.ed.project.sequence.clip(id),
            _ => None,
        };
        // Alt+bırakma (kaynağı değiştir) veya klibe animasyon: hedef klibi vurgula
        let replace = alt && matches!(payload, DragPayload::Asset(_));
        if let (true, Some(c)) = (
            replace || matches!(payload, DragPayload::Animation(_) | DragPayload::LoopAnim(_)),
            clip_under,
        ) {
            if let Some(r) = row {
                let rr = Rect::from_min_max(
                    pos2(self.x_of(c.start, lanes), r.top + 2.0),
                    pos2(self.x_of(c.end(), lanes), r.top + r.height - 2.0),
                );
                painter.rect_stroke(rr, 4, Stroke::new(2.5, theme::warning()), StrokeKind::Inside);
                if replace {
                    painter.text(
                        rr.center(),
                        Align2::CENTER_CENTER,
                        icons::label(icons::REPLACE, tr("Kaynağı değiştir")),
                        FontId::proportional(12.5),
                        Color32::WHITE,
                    );
                }
            }
            return;
        }
        match payload {
            DragPayload::Transition(_) => {
                if let Some(r) = row {
                    painter.rect_stroke(
                        Rect::from_min_size(
                            pos2(x - 20.0, r.top + 2.0),
                            vec2(40.0, r.height - 4.0),
                        ),
                        4,
                        Stroke::new(2.0, theme::warning()),
                        StrokeKind::Inside,
                    );
                }
            }
            DragPayload::Effect(_) | DragPayload::Animation(_) | DragPayload::LoopAnim(_) => {}
            _ => {
                let dur = match payload {
                    DragPayload::Asset(a) => {
                        self.ed.project.asset(*a).map(|a| a.default_clip_duration())
                    }
                    DragPayload::Subclip(s) => {
                        self.ed.project.subclips.iter().find(|x| x.id == *s).map(|x| x.duration())
                    }
                    _ => Some(Time::from_secs(5)),
                }
                .unwrap_or(Time::from_secs(5));
                let w = dur.as_seconds() as f32 * self.tl.px_per_sec;
                let (top, h) = row
                    .map(|r| (r.top + 2.0, r.height - 4.0))
                    .unwrap_or((lanes.top() + 2.0, VIDEO_H - 4.0));
                painter.rect(
                    Rect::from_min_size(pos2(x, top), vec2(w, h)),
                    4,
                    theme::accent().gamma_multiply(0.25),
                    Stroke::new(1.5, theme::accent()),
                    StrokeKind::Inside,
                );
            }
        }
    }

    fn handle_drop(
        &mut self,
        payload: &DragPayload,
        pos: Pos2,
        lanes: &Rect,
        rows: &[Row],
        alt: bool,
    ) {
        let (t, row) = self.drop_target(pos, lanes, rows);
        let t = self.ed.fps().snap_round(t);
        let clip_under = match self.hit_test(pos, lanes, rows) {
            Hit::Clip(id) | Hit::Edge(id, _) | Hit::BandLine(id, _) | Hit::BandKey(id, _) => {
                Some(id)
            }
            _ => None,
        };
        match payload {
            DragPayload::Asset(id) if alt && clip_under.is_some() => {
                // Alt+bırak: klibin kaynağını değiştir
                self.replace_edit(clip_under, Some(*id));
            }
            DragPayload::Subclip(sid) => {
                self.place_subclip(*sid, t, row.map(|r| (r.kind, r.index)));
            }
            DragPayload::Animation(_) | DragPayload::LoopAnim(_) if clip_under.is_none() => {
                self.toasts.warn(tr("Animasyonu bir klibin üzerine bırakın"));
            }
            DragPayload::Animation(kind) => {
                let (id, kind) = (clip_under.unwrap_or_default(), *kind);
                self.apply_clip_animation(&[id], Some(kind), None);
                self.ed.select_only(id);
            }
            DragPayload::LoopAnim(kind) => {
                let (id, kind) = (clip_under.unwrap_or_default(), *kind);
                self.apply_clip_animation(&[id], None, Some(kind));
                self.ed.select_only(id);
            }
            DragPayload::Asset(id)
                if clip_under.is_some_and(|c| {
                    self.ed.project.sequence.clip(c).is_some_and(|c| c.placeholder.is_some())
                }) =>
            {
                // Şablon yer tutucusu: dönüşüm, animasyon ve süre korunarak kaynak değişir
                let (clip, aid) = (clip_under.unwrap_or_default(), *id);
                self.ed.apply(tr("Medyayı yerleştir"), |p| {
                    edit::replace_source(p, clip, aid, None).map(|_| ())
                });
                self.ed.select_only(clip);
            }
            DragPayload::Asset(id) => {
                // Boş alana bırakılan medya yeni bir track'e gider (CapCut gibi).
                let target = row.map(|r| (r.kind, r.index)).or_else(|| {
                    let audio_only =
                        self.ed.project.asset(*id).is_some_and(|a| a.kind == MediaKind::Audio);
                    let seq = &self.ed.project.sequence;
                    Some(if audio_only {
                        (TrackKind::Audio, seq.audio_tracks.len())
                    } else {
                        (TrackKind::Video, seq.video_tracks.len())
                    })
                });
                self.place_asset(*id, t, target)
            }
            DragPayload::Text { name, data, anim } => {
                let mut c =
                    Clip::new(name.clone(), ClipSource::Text(data.clone()), t, Time::from_secs(5));
                if let Some(a) = anim {
                    c.anim_in = Some(ClipAnimation { kind: *a, duration: Time::from_millis(600) });
                    c.anim_out = Some(ClipAnimation {
                        kind: AnimationKind::Fade,
                        duration: Time::from_millis(400),
                    });
                }
                self.place_visual_clip(c, row);
            }
            DragPayload::Shape(kind) => {
                let c = Clip::new(
                    tr(kind.label()),
                    ClipSource::Shape(ShapeData::new(*kind)),
                    t,
                    Time::from_secs(5),
                );
                self.place_visual_clip(c, row);
            }
            DragPayload::Color(color) => {
                let c = Clip::new(tr("Renk"), ClipSource::Color(*color), t, Time::from_secs(5));
                self.place_visual_clip(c, row);
            }
            DragPayload::Adjustment => {
                let c = Clip::new(
                    tr("Ayarlama katmanı"),
                    ClipSource::Adjustment,
                    t,
                    Time::from_secs(5),
                );
                self.place_visual_clip(c, row);
            }
            DragPayload::Sequence(id) => {
                self.place_sequence_at(*id, t, row.map(|r| (r.kind, r.index)));
            }
            DragPayload::Transition(kind) => {
                let Some(r) = row else { return };
                let track = self.ed.project.sequence.tracks_of(r.kind)[r.index].id;
                let tol = Time::from_seconds((40.0 / self.tl.px_per_sec) as f64);
                let kind = *kind;
                let dur = Time::from_millis(800);
                if self
                    .ed
                    .apply(tr("Geçiş ekle"), |p| {
                        edit::add_transition_at_cut(p, track, t, tol, kind, dur).map(|_| ())
                    })
                    .is_none()
                {
                    self.toasts.warn(tr("Geçiş için iki klibin birleştiği bir noktaya bırakın"));
                }
            }
            DragPayload::Effect(kind) => {
                let hit = self.hit_test(pos, lanes, rows);
                if let Hit::Clip(id) | Hit::Edge(id, _) = hit {
                    let kind = *kind;
                    self.ed.apply(tr("Efekt ekle"), |p| {
                        let c = p.sequence.clip_mut(id).ok_or(edit::EditError::ClipNotFound)?;
                        if c.is_audio() {
                            return Err(edit::EditError::WrongTrackKind);
                        }
                        c.effects.push(Effect::new(kind));
                        Ok(())
                    });
                    self.ed.select_only(id);
                } else {
                    self.toasts.warn(tr("Efekti bir video klibinin üzerine bırakın"));
                }
            }
        }
    }

    /// Windows'tan bırakılan dosyalar için timeline hedefi (zaman, track).
    pub(crate) fn timeline_drop_target(
        &self,
        pos: Pos2,
    ) -> Option<(Time, Option<(TrackKind, usize)>)> {
        let lanes = self.tl.last_lanes?;
        if !lanes.contains(pos) {
            return None;
        }
        let rows = rows_with(
            &self.ed.project,
            lanes.top() - self.tl.scroll_y,
            &self.tl.heights,
            &self.lane_extra(),
        );
        let (t, row) = self.drop_target(pos, &lanes, &rows);
        Some((self.ed.fps().snap_round(t), row.map(|r| (r.kind, r.index))))
    }

    /// Görsel bir klibi (metin, şekil, renk) bırakılan video track'ine veya yeni bir üst track'e ekler.
    pub(crate) fn place_visual_clip(&mut self, clip: Clip, row: Option<Row>) {
        let target = match row {
            Some(r) if r.kind == TrackKind::Video => {
                Some(self.ed.project.sequence.video_tracks[r.index].id)
            }
            _ => None,
        };
        let name = clip.name.clone();
        let id = self.ed.apply(&format!("{} {}", tr("Ekle:"), name), |p| {
            let tid = match target {
                Some(t)
                    if p.sequence
                        .track(t)
                        .is_some_and(|tr| tr.is_free(clip.start, clip.end(), &[])) =>
                {
                    t
                }
                Some(t) if p.sequence.video_tracks.len() == 1 => {
                    let _ = t;
                    edit::add_track(p, TrackKind::Video)
                }
                Some(t) => t,
                None => {
                    // En üstteki boş video track'i veya yeni track
                    let free = p
                        .sequence
                        .video_tracks
                        .iter()
                        .skip(1)
                        .rev()
                        .find(|tr| tr.is_free(clip.start, clip.end(), &[]))
                        .map(|t| t.id);
                    match free {
                        Some(f) => f,
                        None => edit::add_track(p, TrackKind::Video),
                    }
                }
            };
            edit::insert_clip(p, tid, clip)
        });
        if let Some(id) = id {
            self.ed.select_only(id);
        }
    }

    // -----------------------------------------------------------------------
    // Çizim
    // -----------------------------------------------------------------------

    fn draw_ruler(&self, painter: &egui::Painter, ruler: &Rect) {
        painter.rect_filled(*ruler, 0, theme::bg_1());
        let pps = self.tl.px_per_sec as f64;
        let steps =
            [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0];
        let major = steps.iter().copied().find(|s| s * pps >= 90.0).unwrap_or(3600.0);
        let minor = major / 5.0;
        let start = (self.tl.scroll_secs / minor).floor() * minor;
        let end = self.tl.scroll_secs + ruler.width() as f64 / pps;
        // Giriş/çıkış aralığı
        if self.ed.in_point.is_some() || self.ed.out_point.is_some() {
            let (a, b) = self.ed.range();
            let x0 = self.x_of(a, ruler);
            let x1 = self.x_of(b, ruler);
            painter.rect_filled(
                Rect::from_min_max(pos2(x0, ruler.top()), pos2(x1, ruler.bottom())),
                0,
                theme::accent().gamma_multiply(0.18),
            );
        }
        let mut s = start;
        let fps = self.ed.fps();
        while s <= end {
            let x = ruler.left() + ((s - self.tl.scroll_secs) * pps) as f32;
            let is_major = ((s / major).round() * major - s).abs() < minor * 0.1;
            let h = if is_major { 10.0 } else { 5.0 };
            painter.vline(
                x,
                (ruler.bottom() - h)..=ruler.bottom(),
                Stroke::new(1.0, theme::text_dim()),
            );
            if is_major {
                let t = Time::from_seconds(s);
                let label = match self.tl.ruler_mode {
                    RulerMode::Frames => format!("{}", fps.time_to_frame(t)),
                    RulerMode::Seconds => format!("{:.1}", s),
                    RulerMode::Timecode if major < 1.0 => {
                        let f = fps.time_to_frame(t) % fps.nominal();
                        format!("{}:{:02}", format_clock(t), f)
                    }
                    RulerMode::Timecode => format_clock(t),
                };
                painter.text(
                    pos2(x + 3.0, ruler.top() + 3.0),
                    Align2::LEFT_TOP,
                    label,
                    FontId::proportional(11.0),
                    theme::text_dim(),
                );
            }
            s += minor;
        }
        // İşaretçiler: ad yalnız sağında yer varsa yazılır (Ö36); bir sonraki işaretçiye kadar
        // sığmıyorsa yalnız bayrak kalır, tam ad üzerine gelince ipucunda.
        let mut marks: Vec<(f32, &regina_core::Marker)> = self
            .ed
            .project
            .sequence
            .markers
            .iter()
            .map(|m| (self.x_of(m.time, ruler), m))
            .filter(|(x, _)| *x >= ruler.left() - 8.0 && *x <= ruler.right() + 8.0)
            .collect();
        marks.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (i, (x, m)) in marks.iter().enumerate() {
            let x = *x;
            let c = to_color32(m.color);
            // Bayrak: direk + üçgen bez
            painter.vline(x, (ruler.bottom() - 13.0)..=ruler.bottom(), Stroke::new(1.5, c));
            let pts = vec![
                pos2(x, ruler.bottom() - 13.0),
                pos2(x + 8.0, ruler.bottom() - 10.0),
                pos2(x, ruler.bottom() - 7.0),
            ];
            painter.add(Shape::convex_polygon(pts, c, Stroke::NONE));
            if !m.name.is_empty() {
                let limit = marks.get(i + 1).map(|n| n.0).unwrap_or(ruler.right()) - 8.0;
                let font = FontId::proportional(10.0);
                let g = painter.layout_no_wrap(m.name.clone(), font.clone(), c);
                let room = limit - (x + 10.0);
                let name = if g.size().x <= room {
                    Some(m.name.clone())
                } else if room > 24.0 {
                    // Kısalt: sığan kadar karakter + "…"
                    let mut s = String::new();
                    for ch in m.name.chars() {
                        let t = format!("{s}{ch}…");
                        if painter.layout_no_wrap(t, font.clone(), c).size().x > room {
                            break;
                        }
                        s.push(ch);
                    }
                    (!s.is_empty()).then(|| format!("{s}…"))
                } else {
                    None
                };
                if let Some(name) = name {
                    // Ad, zaman etiketlerinin üstünde okunur kalsın: arkasına cetvel zemini
                    let g = painter.layout_no_wrap(name, font, c);
                    let at = pos2(x + 10.0, ruler.top() + 2.0);
                    painter.rect_filled(
                        Rect::from_min_size(at - vec2(2.0, 0.0), g.size() + vec2(4.0, 0.0)),
                        0,
                        theme::bg_1(),
                    );
                    painter.galley(at, g, c);
                }
            }
        }
        painter.hline(
            ruler.left()..=ruler.right(),
            ruler.bottom(),
            Stroke::new(1.0, theme::bg_3()),
        );
    }

    fn draw_headers(&mut self, ui: &mut Ui, header: &Rect, rows: &[Row]) {
        let painter = ui.painter_at(*header);
        painter.rect_filled(*header, 0, theme::bg_1());
        let mut actions: Vec<(TrackId, &'static str)> = Vec::new();
        let mut track_colors: Vec<(TrackId, Option<Color>)> = Vec::new();
        let mut toggle_heights = false;
        for row in rows {
            let rect =
                Rect::from_min_size(pos2(header.left(), row.top), vec2(HEADER_W, row.height));
            if rect.bottom() < header.top() || rect.top() > header.bottom() {
                continue;
            }
            let track = &self.ed.project.sequence.tracks_of(row.kind)[row.index];
            painter.hline(
                header.left()..=header.right(),
                rect.bottom(),
                Stroke::new(1.0, theme::bg_0()),
            );
            // Alt kenardan sürükleyerek track yüksekliğini ayarla (çift tık: varsayılan)
            let grip = Rect::from_min_max(
                pos2(rect.left(), rect.bottom() - 3.0),
                pos2(rect.right(), rect.bottom() + 3.0),
            );
            let gr = ui.interact(
                grip,
                ui.scope_id().with(("track-resize", track.id)),
                Sense::click_and_drag(),
            );
            if gr.hovered() || gr.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            }
            if gr.dragged() {
                let entry = self.tl.heights.entry(track.id).or_insert(row.height);
                *entry = (*entry + gr.drag_delta().y).clamp(MIN_TRACK_H, MAX_TRACK_H);
            }
            if gr.double_clicked() {
                self.tl.heights.remove(&track.id);
            }
            // Sol kenarda tür (veya track) rengi şeridi
            let (sw, scol) = match track.color {
                Some(c) => (5.0, to_color32(c)),
                None if row.kind == TrackKind::Video => (3.0, theme::clip_video()),
                None => (3.0, theme::clip_audio()),
            };
            let strip = Rect::from_min_size(rect.min, vec2(sw, rect.height() - 1.0));
            painter.rect_filled(strip, 0, scol);
            // V1 / A1 rozeti: kaynak monitörü hedefi (tıklayınca hedef olur)
            let short = format!(
                "{}{}",
                if row.kind == TrackKind::Video { "V" } else { "A" },
                row.index + 1
            );
            let target = match row.kind {
                TrackKind::Video => self.source.use_video && self.source.target_v == row.index,
                TrackKind::Audio => self.source.use_audio && self.source.target_a == row.index,
            };
            let badge =
                Rect::from_min_size(pos2(rect.left() + 8.0, rect.top() + 6.0), vec2(28.0, 18.0));
            painter.rect(
                badge,
                4,
                if target { theme::accent_dim() } else { theme::bg_2() },
                Stroke::new(1.0, if target { theme::accent() } else { theme::bg_3() }),
                StrokeKind::Inside,
            );
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                &short,
                FontId::proportional(11.5),
                theme::text(),
            );
            let br = ui
                .interact(badge, ui.scope_id().with(("track-target", track.id)), Sense::click())
                .on_hover_text(tr("Kaynak monitörü hedef track'i (insert / overwrite)"));
            if br.clicked() {
                match row.kind {
                    TrackKind::Video => {
                        self.source.target_v = row.index;
                        self.source.use_video = true;
                    }
                    TrackKind::Audio => {
                        self.source.target_a = row.index;
                        self.source.use_audio = true;
                    }
                }
            }
            let narrow = row.height < 46.0;
            if !narrow && track.name != short {
                painter.with_clip_rect(rect).text(
                    pos2(badge.right() + 6.0, badge.center().y),
                    Align2::LEFT_CENTER,
                    &track.name,
                    FontId::proportional(12.5),
                    theme::text(),
                );
            }
            if row.kind == TrackKind::Video
                && row.index == 0
                && self.ed.project.sequence.magnetic_main_track
            {
                painter.text(
                    pos2(rect.right() - 8.0, rect.top() + 8.0),
                    Align2::RIGHT_TOP,
                    icons::MAGNETIC_TRACK,
                    FontId::proportional(12.0),
                    theme::accent(),
                );
            }
            // Dar track'lerde düğmeler rozetin yanında tek satırda
            let (btn_y, x0) = if narrow {
                (rect.center().y - 12.0, badge.right() + 4.0)
            } else {
                (rect.bottom() - 27.0, rect.left() + 8.0)
            };
            let mut x = x0;
            let tid = track.id;
            let mut btn = |ui: &mut Ui,
                           icon: Icon,
                           on: bool,
                           tip: &str,
                           action: &'static str,
                           x: &mut f32| {
                // 24×24 hayalet yuva (Ö25, Ö34); aralık 2 px — düğmeler birbirine binmez
                let r = Rect::from_min_size(pos2(*x, btn_y), vec2(24.0, 24.0));
                *x += 26.0;
                if !header.contains_rect(r) {
                    return;
                }
                let resp =
                    ui.interact(r, ui.scope_id().with(("track-btn", tid, action)), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, tip));
                let hovered = resp.hovered();
                let bg = if on {
                    Some(theme::warning_bg())
                } else if resp.is_pointer_button_down_on() {
                    Some(theme::bg_4())
                } else if hovered {
                    Some(theme::bg_3())
                } else {
                    None
                };
                if let Some(bg) = bg {
                    ui.painter().rect_filled(r, theme::RADIUS_S, bg);
                }
                let col = if on {
                    theme::warning()
                } else if hovered {
                    theme::text()
                } else {
                    theme::text_dim()
                };
                match icon {
                    Icon::Glyph(g) => {
                        let family =
                            if on { icons::fill_family() } else { egui::FontFamily::Proportional };
                        ui.painter().text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            g,
                            FontId::new(13.0, family),
                            col,
                        );
                    }
                    Icon::Custom(c) => {
                        let ir = Rect::from_center_size(r.center(), vec2(14.0, 14.0));
                        icons::paint_custom(ui.painter(), ir, c, col);
                    }
                }
                if resp.has_focus() {
                    crate::widgets::focus_ring(ui, r, theme::RADIUS_S);
                }
                if resp.on_hover_text(tip).clicked() {
                    actions.push((tid, action));
                }
            };
            let lock_icon = if track.locked { icons::LOCK } else { icons::UNLOCK };
            match row.kind {
                TrackKind::Video => {
                    let eye = if track.hidden { icons::HIDDEN } else { icons::VISIBLE };
                    btn(ui, eye.into(), track.hidden, tr("Gizle"), "hide", &mut x);
                    btn(
                        ui,
                        icons::phosphor::STAR.into(),
                        track.solo,
                        tr("Solo: yalnız bu video track'i görünür"),
                        "solo",
                        &mut x,
                    );
                    btn(ui, lock_icon.into(), track.locked, tr("Kilitle"), "lock", &mut x);
                    btn(
                        ui,
                        icons::LINK.into(),
                        track.sync_lock,
                        tr("Senkron kilidi: ripple düzenlemelerde bu track de kayar"),
                        "sync",
                        &mut x,
                    );
                }
                TrackKind::Audio => {
                    let spk = if track.muted { icons::MUTE } else { icons::SPEAKER };
                    btn(ui, spk.into(), track.muted, tr("Sessiz"), "mute", &mut x);
                    btn(ui, icons::SOLO.into(), track.solo, tr("Solo"), "solo", &mut x);
                    btn(ui, lock_icon.into(), track.locked, tr("Kilitle"), "lock", &mut x);
                    btn(
                        ui,
                        icons::LINK.into(),
                        track.sync_lock,
                        tr("Senkron kilidi: ripple düzenlemelerde bu track de kayar"),
                        "sync",
                        &mut x,
                    );
                }
            }
            let hr = ui.interact(
                Rect::from_min_max(
                    pos2(badge.right() + 2.0, rect.top()),
                    pos2(rect.right(), if narrow { rect.bottom() - 3.0 } else { btn_y - 2.0 }),
                ),
                ui.scope_id().with(("track-header", tid)),
                Sense::click(),
            );
            hr.context_menu(|ui| {
                use crate::widgets::{MenuItem as Mi, menu_group};
                // Başlık: track adı ve türü
                let kind = if row.kind == TrackKind::Video {
                    tr("Video track'i")
                } else {
                    tr("Ses track'i")
                };
                ui.horizontal(|ui| {
                    ui.add_space(ui.spacing().button_padding.x);
                    ui.label(egui::RichText::new(&track.name).family(theme::semibold()));
                    ui.label(
                        egui::RichText::new(kind).size(theme::SIZE_SMALL).color(theme::text_dim()),
                    );
                });
                ui.separator();
                if Mi::new(tr("Yeniden adlandır…")).show(ui) {
                    self.prompt = Some(crate::menus::TextPrompt::new(
                        crate::menus::PromptFor::RenameTrack(tid),
                        tr("Track'i yeniden adlandır"),
                        tr("Track adı"),
                        track.name.clone(),
                    ));
                }
                if Mi::new(tr("Tüm boşlukları kapat")).show(ui) {
                    actions.push((tid, "close_gaps"));
                }
                if Mi::new(tr("Yukarı taşı")).icon(icons::MOVE_UP).show(ui) {
                    actions.push((tid, "up"));
                }
                if Mi::new(tr("Aşağı taşı")).icon(icons::MOVE_DOWN).show(ui) {
                    actions.push((tid, "down"));
                }
                ui.separator();
                menu_group(ui, tr("Yükseklik"));
                let cur = self.tl.heights.get(&tid).copied();
                let mut pick = match cur {
                    Some(h) if h <= 30.0 => 0,
                    Some(h) if h >= 110.0 => 2,
                    Some(_) => 1,
                    None => 3,
                };
                ui.horizontal(|ui| {
                    ui.add_space(crate::widgets::menu_indent(ui));
                    let opts = [
                        (0, tr("Küçük")),
                        (1, tr("Orta")),
                        (2, tr("Büyük")),
                        (3, tr("Varsayılan")),
                    ];
                    if crate::widgets::segmented(ui, &mut pick, &opts) {
                        match pick {
                            0 => {
                                self.tl.heights.insert(tid, 30.0);
                            }
                            1 => {
                                self.tl.heights.insert(tid, 56.0);
                            }
                            2 => {
                                self.tl.heights.insert(tid, 110.0);
                            }
                            _ => {
                                self.tl.heights.remove(&tid);
                            }
                        }
                    }
                });
                if Mi::new(tr("Tüm track'leri daralt / genişlet"))
                    .icon(icons::COLLAPSE_TRACKS)
                    .shortcut(self.keymap.hint(crate::keymap::Cmd::ToggleTrackHeights))
                    .show(ui)
                {
                    toggle_heights = true;
                }
                if Mi::new(tr("Bütün yükseklikleri sıfırla")).show(ui) {
                    self.tl.heights.clear();
                }
                if row.kind == TrackKind::Audio {
                    ui.separator();
                    menu_group(ui, tr("Dalga formu"));
                    ui.horizontal(|ui| {
                        ui.add_space(crate::widgets::menu_indent(ui));
                        ui.label(tr("Yükseklik"));
                        ui.add(
                            egui::Slider::new(&mut self.tl.wave_zoom, 1.0..=8.0)
                                .logarithmic(true)
                                .suffix("×")
                                .max_decimals(1),
                        );
                    });
                    if Mi::new(tr("Logaritmik dalga formu (dB)")).checked(self.tl.wave_log).show(ui)
                    {
                        self.tl.wave_log = !self.tl.wave_log;
                    }
                }
                ui.separator();
                menu_group(ui, tr("Track rengi"));
                ui.horizontal(|ui| {
                    ui.add_space(crate::widgets::menu_indent(ui) - 2.0);
                    for c in track_palette() {
                        let selected = track.color == c;
                        let col = c.map(to_color32);
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::click());
                        let name = if c.is_some() { tr("Renk") } else { tr("Renk yok") };
                        resp.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::Button, true, selected, name)
                        });
                        let p = ui.painter();
                        match col {
                            Some(col) => {
                                p.circle_filled(rect.center(), 7.0, col);
                            }
                            None => {
                                p.circle_stroke(
                                    rect.center(),
                                    6.5,
                                    Stroke::new(1.0, theme::text_dim()),
                                );
                                p.line_segment(
                                    [
                                        rect.center() + egui::vec2(-4.5, 4.5),
                                        rect.center() + egui::vec2(4.5, -4.5),
                                    ],
                                    Stroke::new(1.0, theme::text_dim()),
                                );
                            }
                        }
                        if selected || resp.hovered() {
                            p.circle_stroke(
                                rect.center(),
                                9.5,
                                Stroke::new(
                                    1.5,
                                    if selected { theme::accent() } else { theme::border_strong() },
                                ),
                            );
                        }
                        if resp.clicked() {
                            track_colors.push((tid, c));
                            ui.close();
                        }
                    }
                });
                ui.add_space(theme::SPACE_2);
                ui.separator();
                if Mi::new(tr("Track'i sil")).icon(icons::DELETE).danger().show(ui) {
                    actions.push((tid, "delete"));
                }
            });
            if hr.double_clicked() {
                self.prompt = Some(crate::menus::TextPrompt::new(
                    crate::menus::PromptFor::RenameTrack(tid),
                    tr("Track'i yeniden adlandır"),
                    tr("Track adı"),
                    track.name.clone(),
                ));
            }
        }
        painter.vline(
            header.right(),
            header.top()..=header.bottom(),
            Stroke::new(1.0, theme::bg_3()),
        );
        if toggle_heights {
            self.toggle_track_heights();
        }
        for (tid, col) in track_colors {
            self.ed.apply(tr("Track rengi"), |p| {
                let t = p.sequence.track_mut(tid).ok_or(edit::EditError::TrackNotFound)?;
                t.color = col;
                Ok(())
            });
        }
        for (tid, action) in actions {
            let label = match action {
                "hide" => tr("Gizle"),
                "solo" => tr("Solo"),
                "lock" => tr("Kilitle"),
                "mute" => tr("Sessiz"),
                "sync" => tr("Senkron kilidi"),
                "delete" => tr("Track'i sil"),
                "close_gaps" => tr("Tüm boşlukları kapat"),
                _ => tr("Track'i taşı"),
            };
            self.ed.apply(label, |p| {
                match action {
                    "close_gaps" => return edit::close_all_gaps(p, tid),
                    "delete" => return edit::remove_track(p, tid),
                    "up" | "down" => {
                        let (kind, idx) =
                            p.sequence.track_position(tid).ok_or(edit::EditError::TrackNotFound)?;
                        // Video'da yukarı = indeks artar; seste yukarı = indeks azalır
                        let up = action == "up";
                        let new = match (kind, up) {
                            (TrackKind::Video, true) | (TrackKind::Audio, false) => idx + 1,
                            _ => idx.saturating_sub(1),
                        };
                        return edit::move_track(p, tid, new);
                    }
                    _ => {}
                }
                let t = p.sequence.track_mut(tid).ok_or(edit::EditError::TrackNotFound)?;
                match action {
                    "hide" => t.hidden = !t.hidden,
                    "solo" => t.solo = !t.solo,
                    "lock" => t.locked = !t.locked,
                    "mute" => t.muted = !t.muted,
                    "sync" => t.sync_lock = !t.sync_lock,
                    _ => {}
                }
                Ok(())
            });
        }
    }

    fn draw_lanes(&mut self, ui: &Ui, painter: &egui::Painter, lanes: &Rect, rows: &[Row]) {
        let ctx = ui.ctx().clone();
        for (i, row) in rows.iter().enumerate() {
            let r =
                Rect::from_min_size(pos2(lanes.left(), row.top), vec2(lanes.width(), row.height));
            if r.bottom() < lanes.top() || r.top() > lanes.bottom() {
                continue;
            }
            let track = &self.ed.project.sequence.tracks_of(row.kind)[row.index];
            let mut bg = if i % 2 == 0 {
                theme::bg_0()
            } else {
                theme::mix(theme::bg_0(), theme::bg_1(), 0.35)
            };
            if track.locked {
                bg = theme::mix(bg, theme::danger(), 0.07);
            }
            painter.rect_filled(r, 0, bg);
            if track.locked {
                let stroke = Stroke::new(1.0, theme::border());
                let clip = r.intersect(*lanes);
                let mut x = clip.left() - clip.height();
                while x < clip.right() {
                    painter.with_clip_rect(clip).line_segment(
                        [pos2(x, clip.bottom()), pos2(x + clip.height(), clip.top())],
                        stroke,
                    );
                    x += 12.0;
                }
            }
            painter.hline(
                lanes.left()..=lanes.right(),
                r.bottom(),
                Stroke::new(1.0, theme::bg_1()),
            );
        }
        // Proje sonu çizgisi
        let end_x = self.x_of(self.ed.duration(), lanes);
        painter.vline(end_x, lanes.top()..=lanes.bottom(), Stroke::new(1.0, theme::bg_3()));

        let visible_start = self.t_of(lanes.left(), lanes);
        let visible_end = self.t_of(lanes.right(), lanes);
        let project = self.ed.project.clone();
        let matches: Option<Vec<ClipId>> = (!self.tl.search.trim().is_empty())
            .then(|| edit::search_clips(&project, &self.tl.search, |k| tr(k.label()).to_string()));
        for row in rows {
            let r_top = row.top + 2.0;
            let r_h = row.height - 4.0;
            if row.top + row.height < lanes.top() || row.top > lanes.bottom() {
                continue;
            }
            let track = &project.sequence.tracks_of(row.kind)[row.index];
            let dim = (row.kind == TrackKind::Video
                && !project.sequence.video_track_visible(track))
                || (row.kind == TrackKind::Audio && !project.sequence.audio_track_audible(track));
            for c in
                track.clips_in(visible_start - Time::ONE_SECOND, visible_end + Time::ONE_SECOND)
            {
                let x0 = self.x_of(c.start, lanes);
                let x1 = self.x_of(c.end(), lanes);
                let rect = Rect::from_min_max(pos2(x0, r_top), pos2(x1.max(x0 + 2.0), r_top + r_h));
                let matched = matches.as_ref().map(|m| m.contains(&c.id));
                self.draw_clip(
                    &ctx,
                    painter,
                    &project,
                    c,
                    rect,
                    dim || track.locked || !c.enabled,
                    track.color,
                    matched,
                );
            }
            // Geçişler
            for tr in &track.transitions {
                let Some(l) = track.clip(tr.left) else { continue };
                let (a, b) = tr.range(l.end());
                let x0 = self.x_of(a, lanes);
                let x1 = self.x_of(b, lanes).max(x0 + 8.0);
                let rr = Rect::from_min_max(pos2(x0, r_top + 4.0), pos2(x1, r_top + 22.0));
                let sel = self.ed.selected_transition == Some(tr.id);
                painter.rect(
                    rr,
                    4,
                    Color32::from_rgba_unmultiplied(255, 255, 255, if sel { 90 } else { 55 }),
                    Stroke::new(
                        if sel { 2.0 } else { 1.0 },
                        if sel { theme::accent() } else { Color32::WHITE },
                    ),
                    StrokeKind::Inside,
                );
                painter.line_segment(
                    [rr.left_top(), rr.right_bottom()],
                    Stroke::new(1.0, Color32::from_white_alpha(120)),
                );
                painter.line_segment(
                    [rr.left_bottom(), rr.right_top()],
                    Stroke::new(1.0, Color32::from_white_alpha(120)),
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_clip(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        project: &Project,
        c: &Clip,
        rect: Rect,
        dim: bool,
        track_color: Option<Color>,
        matched: Option<bool>,
    ) {
        let base = match (c.label_color, track_color) {
            (None, Some(tc)) => to_color32(tc),
            _ => clip_color(project, c),
        };
        let fill = if dim || matched == Some(false) {
            base.gamma_multiply(if matched == Some(false) { 0.3 } else { 0.45 })
        } else {
            base.gamma_multiply(0.85)
        };
        let selected = self.ed.is_selected(c.id);
        let cr = CornerRadius::same(5);
        painter.rect_filled(rect, cr, fill);
        // Kayıp medya: kırmızı çapraz tarama
        if c.asset().and_then(|a| project.asset(a)).is_some_and(|a| a.missing) {
            let hatch = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
            let s = Stroke::new(2.0, theme::danger().gamma_multiply(0.55));
            let mut x = rect.left() - rect.height();
            while x < rect.right() {
                hatch
                    .line_segment([pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())], s);
                x += 10.0;
            }
        }
        let inner = rect.shrink(1.0);
        let body = Rect::from_min_max(pos2(inner.left(), inner.top() + 16.0), inner.max);
        let asset = c.asset().and_then(|a| project.asset(a));
        let missing = asset.is_some_and(|a| a.missing);

        // Film şeridi / görsel küçük resmi
        if self.prefs.show_filmstrips && c.is_visual() && body.height() > 10.0 {
            if let Some(a) = asset {
                if a.kind == MediaKind::Video {
                    if let (Some((tex, count)), Some(dur)) =
                        (self.textures.filmstrip(ctx, &self.store, a.id), a.duration)
                    {
                        let tile_w = body.height() * 16.0 / 9.0;
                        let clip_painter =
                            painter.with_clip_rect(body.intersect(painter.clip_rect()));
                        let mut x = body.left();
                        let start_x = painter.clip_rect().left() - tile_w;
                        if x < start_x {
                            x += ((start_x - x) / tile_w).floor() * tile_w;
                        }
                        while x < body.right() && x < painter.clip_rect().right() {
                            let t = c.start
                                + Time::from_seconds(
                                    ((x - rect.left()) / self.tl.px_per_sec) as f64,
                                );
                            let st = c.source_time_at(t.clamp_to(c.start, c.end() - Time(1)));
                            let idx = ((st.as_seconds() / dur.as_seconds().max(1e-3))
                                * count as f64)
                                .floor() as usize;
                            let idx = idx.min(count.saturating_sub(1));
                            let u0 = idx as f32 / count as f32;
                            let u1 = (idx + 1) as f32 / count as f32;
                            let r = Rect::from_min_size(
                                pos2(x, body.top()),
                                vec2(tile_w, body.height()),
                            );
                            clip_painter.image(
                                tex.id(),
                                r,
                                Rect::from_min_max(pos2(u0, 0.0), pos2(u1, 1.0)),
                                if dim { Color32::from_gray(110) } else { Color32::from_gray(225) },
                            );
                            x += tile_w;
                        }
                    }
                } else if a.kind == MediaKind::Image {
                    if let Some(tex) = self.textures.thumbnail(ctx, &self.store, a.id) {
                        let s = tex.size_vec2();
                        let w = body.height() * s.x / s.y.max(1.0);
                        let r =
                            Rect::from_min_size(body.min, vec2(w.min(body.width()), body.height()));
                        painter.with_clip_rect(body).image(
                            tex.id(),
                            r,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::from_gray(220),
                        );
                    }
                }
            }
        }

        // Dalga formu
        if self.prefs.show_waveforms && c.is_audio() {
            if let Some(a) = asset {
                if let Some(peaks) = self.store.peaks(a.id) {
                    let mid = body.center().y;
                    let half = body.height() * 0.48;
                    let vis = body.intersect(painter.clip_rect());
                    let gain =
                        regina_audio::db_to_gain(c.volume_db.value + c.normalize_gain_db).min(2.0);
                    let mut shapes = Vec::new();
                    let col =
                        Color32::from_rgba_unmultiplied(200, 255, 225, if dim { 70 } else { 170 });
                    let mut x = vis.left().floor();
                    while x < vis.right() {
                        let ta = c.start
                            + Time::from_seconds(((x - rect.left()) / self.tl.px_per_sec) as f64);
                        let tb = c.start
                            + Time::from_seconds(
                                ((x + 1.0 - rect.left()) / self.tl.px_per_sec) as f64,
                            );
                        let sa =
                            c.source_time_at(ta.clamp_to(c.start, c.end() - Time(1))).as_seconds();
                        let sb =
                            c.source_time_at(tb.clamp_to(c.start, c.end() - Time(1))).as_seconds();
                        let (lo_s, hi_s) = if sa <= sb { (sa, sb) } else { (sb, sa) };
                        let i0 = (lo_s * peaks.per_second as f64) as usize;
                        let i1 = ((hi_s * peaks.per_second as f64) as usize)
                            .max(i0 + 1)
                            .min(peaks.data.len());
                        if i0 < peaks.data.len() {
                            let mut lo = 0f32;
                            let mut hi = 0f32;
                            for p in &peaks.data[i0..i1] {
                                lo = lo.min(p[0]);
                                hi = hi.max(p[1]);
                            }
                            let f = c.fade_factor(ta.clamp_to(c.start, c.end() - Time(1))) * gain;
                            let (zoom, log) = (self.tl.wave_zoom, self.tl.wave_log);
                            let shape = |v: f32| -> f32 {
                                let a = if log {
                                    let db = 20.0 * v.abs().max(1e-6).log10();
                                    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
                                } else {
                                    v.abs()
                                };
                                (a * zoom).min(1.0).copysign(v)
                            };
                            let y0 = mid - shape(hi * f) * half;
                            let y1 = mid - shape(lo * f) * half;
                            shapes.push(Shape::line_segment(
                                [pos2(x + 0.5, y0), pos2(x + 0.5, y1.max(y0 + 1.0))],
                                Stroke::new(1.0, col),
                            ));
                        }
                        x += 1.0;
                    }
                    painter.extend(shapes);
                } else if self.store.is_pending(a.id, regina_engine::DerivedKind::Audio) {
                    let p =
                        self.store.progress(a.id, regina_engine::DerivedKind::Audio).unwrap_or(0.0);
                    painter.text(
                        body.center(),
                        Align2::CENTER_CENTER,
                        format!("{} %{:.0}", tr("Ses hazırlanıyor"), p * 100.0),
                        FontId::proportional(11.0),
                        theme::text_dim(),
                    );
                }
            }
        }

        // Metin / şekil önizlemesi
        match &c.source {
            ClipSource::Text(td) => {
                let txt = td.text.lines().next().unwrap_or("");
                painter.with_clip_rect(body.intersect(painter.clip_rect())).text(
                    pos2(body.left() + 6.0, body.center().y),
                    Align2::LEFT_CENTER,
                    txt,
                    FontId::proportional(13.0),
                    theme::readable_on(fill),
                );
            }
            ClipSource::Color(col) => {
                let r = Rect::from_min_size(
                    pos2(body.left() + 4.0, body.top() + 4.0),
                    vec2(18.0, (body.height() - 8.0).max(4.0)),
                );
                painter.rect_filled(r, 3, to_color32(*col));
            }
            _ => {}
        }

        // Başlık şeridi
        let title = Rect::from_min_max(inner.min, pos2(inner.right(), inner.top() + 16.0));
        painter.rect_filled(
            title,
            CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 },
            theme::clip_header_bg(fill),
        );
        let mut label = String::new();
        // Klip türü simgesi (renge ek olarak: renk körlüğü)
        label.push_str(match &c.source {
            ClipSource::Media { stream: MediaStream::Audio, .. } => icons::AUDIO,
            ClipSource::Media { asset, .. } => {
                if project.asset(*asset).is_some_and(|a| a.kind == MediaKind::Image) {
                    icons::IMAGE
                } else {
                    icons::VIDEO
                }
            }
            ClipSource::Text(_) => icons::TEXT,
            ClipSource::Color(_) => icons::SOLID_COLOR,
            ClipSource::Shape(_) => icons::SHAPE,
            ClipSource::Nested { .. } => icons::NESTED,
            ClipSource::Adjustment => icons::ADJUSTMENT,
        });
        label.push(' ');
        if missing {
            label.push_str(icons::WARNING);
            label.push(' ');
        }
        // Dinamik bağlantı: varlık görsel / ses düzenleyicide açık
        if c.asset().is_some_and(|a| self.asset_editing(a).is_some()) {
            label.push_str(icons::TOOL_PENCIL);
            label.push(' ');
        }
        if c.link.is_some() {
            label.push_str(icons::LINK);
            label.push(' ');
        }
        if c.group.is_some() {
            label.push_str(icons::GROUP);
            label.push(' ');
        }
        label.push_str(&c.name);
        if c.speed_ramp.is_some() {
            label.push_str("  ");
            label.push_str(icons::SPEED);
        } else if (c.speed - 1.0).abs() > 0.001 {
            if c.is_freeze() {
                label.push_str("  ");
                label.push_str(icons::FREEZE);
            } else {
                label.push_str(&format!("  {:.2}×", c.speed));
            }
        }
        if c.reverse {
            label.push_str("  ");
            label.push_str(icons::REVERSE);
        }
        if !c.effects.is_empty() {
            label.push_str("  ");
            label.push_str(icons::EFFECT);
        }
        if c.anim_loop.is_some() {
            label.push_str("  ");
            label.push_str(icons::LOOP);
        }
        painter.with_clip_rect(title.intersect(painter.clip_rect())).text(
            pos2(title.left() + 5.0, title.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(11.5),
            if missing { theme::danger() } else { theme::CLIP_HEADER_TEXT },
        );

        // Klip işaretçileri (kaynağa bağlı)
        for m in &c.markers {
            if let Some(t) = edit::clip_marker_time(c, m) {
                let x = rect.left() + (t - c.start).as_seconds() as f32 * self.tl.px_per_sec;
                let y = body.top();
                painter.add(Shape::convex_polygon(
                    vec![pos2(x - 4.0, y), pos2(x + 4.0, y), pos2(x, y + 7.0)],
                    to_color32(m.color),
                    Stroke::new(1.0, Color32::from_black_alpha(160)),
                ));
            }
        }
        // Bağlı klipte görüntü / ses kenarı farkı (J / L kesim): "+12 kare"
        if let Some(l) = c.link {
            if let Some(o) = project
                .sequence
                .all_clips()
                .find(|o| o.link == Some(l) && o.id != c.id && o.is_audio() != c.is_audio())
            {
                let fps = project.settings.fps;
                let ds = fps.time_to_frame(c.start) - fps.time_to_frame(o.start);
                let de = fps.time_to_frame(c.end()) - fps.time_to_frame(o.end());
                for (d, left) in [(ds, true), (de, false)] {
                    if d == 0 || rect.width() < 70.0 {
                        continue;
                    }
                    let g = painter.layout_no_wrap(
                        format!("{:+} {}", d, tr("kare")),
                        FontId::proportional(10.0),
                        Color32::WHITE,
                    );
                    let w = g.size().x + 6.0;
                    let pos = if left {
                        pos2(rect.left() + 3.0, body.top() + 2.0)
                    } else {
                        pos2(rect.right() - 3.0 - w, body.top() + 2.0)
                    };
                    let r = Rect::from_min_size(pos, vec2(w, g.size().y + 2.0));
                    painter.rect_filled(r, 3, theme::danger().gamma_multiply(0.85));
                    painter.galley(r.min + vec2(3.0, 1.0), g, Color32::WHITE);
                }
            }
        }
        // Giriş / çıkış animasyonu süre çubukları (seçiliyken tutamaçlı)
        let hy = rect.top() + 22.0;
        let pps = self.tl.px_per_sec;
        if let Some(a) = c.anim_in {
            let x = (rect.left() + a.duration.as_seconds() as f32 * pps).min(rect.right());
            painter.line_segment(
                [pos2(rect.left() + 2.0, hy), pos2(x, hy)],
                Stroke::new(if selected { 3.0 } else { 1.5 }, theme::accent().gamma_multiply(0.85)),
            );
            if selected {
                painter.circle(pos2(x, hy), 4.0, theme::accent(), Stroke::new(1.0, Color32::BLACK));
            }
        }
        if let Some(a) = c.anim_out {
            let x = (rect.right() - a.duration.as_seconds() as f32 * pps).max(rect.left());
            painter.line_segment(
                [pos2(x, hy), pos2(rect.right() - 2.0, hy)],
                Stroke::new(if selected { 3.0 } else { 1.5 }, theme::accent().gamma_multiply(0.85)),
            );
            if selected {
                painter.circle(pos2(x, hy), 4.0, theme::accent(), Stroke::new(1.0, Color32::BLACK));
            }
        }
        // Lastik bant: ses seviyesi / opaklık çizgisi
        if self.tl.rubber_band
            && body.height() > 8.0
            && (selected
                || band_anim(c).is_animated()
                || (band_anim(c).value - if c.is_audio() { 0.0 } else { 1.0 }).abs() > 1e-3)
        {
            let audio = c.is_audio();
            let a = band_anim(c);
            let geom = (body.bottom(), body.height());
            let vis = body.intersect(painter.clip_rect());
            let col = if audio { theme::warning() } else { Color32::WHITE };
            let mut pts = Vec::new();
            let mut x = vis.left();
            while x <= vis.right() {
                let t = c.start + Time::from_seconds(((x - rect.left()) / pps) as f64);
                let local = (t - c.start).clamp_to(Time::ZERO, c.duration);
                pts.push(pos2(x, band_y(geom, band_norm(audio, a.eval(local)))));
                x += 3.0;
            }
            if pts.len() > 1 {
                painter.add(Shape::line(pts, Stroke::new(1.5, col)));
            }
            for k in &a.keys {
                let x = rect.left() + k.time.as_seconds() as f32 * pps;
                if x >= vis.left() - 4.0 && x <= vis.right() + 4.0 {
                    painter.circle(
                        pos2(x, band_y(geom, band_norm(audio, k.value))),
                        3.5,
                        col,
                        Stroke::new(1.0, Color32::BLACK),
                    );
                }
            }
        }

        // Solma eğrileri
        let fade_col = Color32::from_black_alpha(110);
        if c.fade_in.is_positive() {
            let fx = rect.left() + c.fade_in.as_seconds() as f32 * self.tl.px_per_sec;
            painter.add(Shape::convex_polygon(
                vec![rect.left_top(), pos2(fx, rect.top()), rect.left_bottom()],
                fade_col,
                Stroke::NONE,
            ));
        }
        if c.fade_out.is_positive() {
            let fx = rect.right() - c.fade_out.as_seconds() as f32 * self.tl.px_per_sec;
            painter.add(Shape::convex_polygon(
                vec![pos2(fx, rect.top()), rect.right_top(), rect.right_bottom()],
                fade_col,
                Stroke::NONE,
            ));
        }
        if selected && rect.width() > 30.0 {
            let fi = rect.left() + c.fade_in.as_seconds() as f32 * self.tl.px_per_sec;
            let fo = rect.right() - c.fade_out.as_seconds() as f32 * self.tl.px_per_sec;
            painter.circle(
                pos2(fi.max(rect.left() + 4.0), rect.top() + 5.0),
                4.0,
                Color32::WHITE,
                Stroke::new(1.0, Color32::BLACK),
            );
            painter.circle(
                pos2(fo.min(rect.right() - 4.0), rect.top() + 5.0),
                4.0,
                Color32::WHITE,
                Stroke::new(1.0, Color32::BLACK),
            );
            // Keyframe noktaları
            for k in keyframe_times(c) {
                let x = rect.left() + k.as_seconds() as f32 * self.tl.px_per_sec;
                let y = rect.bottom() - 6.0;
                let pts =
                    vec![pos2(x, y - 4.0), pos2(x + 4.0, y), pos2(x, y + 4.0), pos2(x - 4.0, y)];
                painter.add(Shape::convex_polygon(
                    pts,
                    theme::warning(),
                    Stroke::new(1.0, Color32::BLACK),
                ));
            }
        }

        if selected {
            // Seçili: dışta vurgu, içte beyaz çizgi
            painter.rect_stroke(
                rect.expand(1.0),
                cr,
                Stroke::new(2.0, theme::accent()),
                StrokeKind::Outside,
            );
            painter.rect_stroke(rect, cr, Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
        } else {
            painter.rect_stroke(
                rect,
                cr,
                Stroke::new(1.0, Color32::from_black_alpha(120)),
                StrokeKind::Inside,
            );
        }
        if matched == Some(true) {
            painter.rect_stroke(
                rect.expand(2.0),
                cr,
                Stroke::new(2.0, theme::warning()),
                StrokeKind::Outside,
            );
        }
    }
}
