//! Ses görünümü: dalga formu, spektrogram, zaman cetveli, genel bakış şeridi ve fare etkileşimi.
//!
//! Dalga formu her karede görünür sütunlar için örnek parçalarının tepe özetlerinden
//! (`Samples::min_max`) çizilir; bir saatlik dosyada da yakınlaştırma akıcıdır. Spektrogram
//! arka planda hesaplanır, hazır olana dek eski görüntü yeni görünüme uydurularak gösterilir.

use super::{SpecSel, ViewMode, WaveTool};
use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::theme;
use crate::widgets::MenuItem as Mi;
use egui::{Color32, Rect, Sense, Ui, pos2, vec2};
use regina_wave::{MarkerId, WaveDoc};
use std::sync::mpsc;

pub const RULER_H: f32 = 22.0;
pub const OVERVIEW_H: f32 = 30.0;
/// En yakın görünüm: piksel başına 1/64 örnek.
pub const MIN_SPP: f64 = 1.0 / 64.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerEdge {
    Start,
    End,
}

/// Süren fare işlemi.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum WaveDrag {
    #[default]
    None,
    Select {
        anchor: usize,
    },
    Marker {
        id: MarkerId,
        edge: MarkerEdge,
        frame: usize,
    },
    Spectral {
        a: usize,
        hz: f32,
    },
    Overview,
}

#[derive(Clone, Debug, PartialEq)]
struct SpecKey {
    uid: u64,
    stamp: u64,
    a: usize,
    b: usize,
    cols: usize,
    rows: usize,
    floor: i32,
    log: bool,
    chans: Vec<usize>,
}

/// Spektrogram önbelleği (arka plan hesaplaması).
#[derive(Default)]
pub struct SpecCache {
    shown: Option<(SpecKey, egui::TextureHandle)>,
    job: Option<(SpecKey, mpsc::Receiver<Vec<u8>>)>,
}

impl SpecCache {
    fn compute(doc: &WaveDoc, k: &SpecKey) -> Vec<u8> {
        let s = regina_wave::spectrum::spectrogram(
            doc, &k.chans, k.a, k.b, k.cols, k.rows, 2048, k.log,
        );
        regina_wave::spectrum::spectrogram_rgba(&s, k.floor as f32)
    }

    /// Görünümün spektrogramını `rect`e çizer; gerekirse yeniden hesaplatır.
    fn paint(&mut self, ui: &Ui, rect: Rect, doc: &WaveDoc, key: SpecKey, view: &WaveView) {
        let ctx = ui.ctx().clone();
        if let Some((k, rx)) = &self.job {
            match rx.try_recv() {
                Ok(px) => {
                    let img = egui::ColorImage::from_rgba_unmultiplied([k.cols, k.rows], &px);
                    let tex =
                        ctx.load_texture("wave-spectrogram", img, egui::TextureOptions::LINEAR);
                    self.shown = Some((k.clone(), tex));
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                }
                Err(mpsc::TryRecvError::Disconnected) => self.job = None,
            }
        }
        let fresh = self.shown.as_ref().is_some_and(|(k, _)| *k == key);
        if !fresh && self.job.is_none() && key.b > key.a {
            if cfg!(test) {
                let px = Self::compute(doc, &key);
                let img = egui::ColorImage::from_rgba_unmultiplied([key.cols, key.rows], &px);
                let tex = ctx.load_texture("wave-spectrogram", img, egui::TextureOptions::LINEAR);
                self.shown = Some((key.clone(), tex));
            } else {
                let (tx, rx) = mpsc::channel();
                let d = doc.clone();
                let k = key.clone();
                std::thread::Builder::new()
                    .name("regina-wave-spec".into())
                    .spawn(move || {
                        let _ = tx.send(Self::compute(&d, &k));
                    })
                    .ok();
                self.job = Some((key.clone(), rx));
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::BLACK);
        if let Some((k, tex)) = &self.shown {
            if k.uid != key.uid {
                return;
            }
            let x0 = view.x_of(k.a as f64, rect.left());
            let x1 = view.x_of(k.b as f64, rect.left());
            let r = Rect::from_min_max(pos2(x0, rect.top()), pos2(x1.max(x0 + 1.0), rect.bottom()));
            p.image(
                tex.id(),
                r,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }
}

/// Sekmenin görünüm durumu.
pub struct WaveView {
    /// Görünen ilk kare (kesirli).
    pub start: f64,
    /// Piksel başına örnek; 0 = ilk çizimde sığdır.
    pub spp: f64,
    /// Dikey (genlik) büyütme.
    pub vzoom: f32,
    /// Son çizim genişliği (piksel).
    pub width: f32,
    pub spec: SpecCache,
    overview: Option<(u64, usize, Vec<(f32, f32)>)>,
    /// Son çizimde dalga / spektrum alanı (ekran).
    pub last_rect: Option<Rect>,
}

impl Default for WaveView {
    fn default() -> Self {
        WaveView {
            start: 0.0,
            spp: 0.0,
            vzoom: 1.0,
            width: 800.0,
            spec: Default::default(),
            overview: None,
            last_rect: None,
        }
    }
}

impl WaveView {
    fn max_spp(&self, frames: usize) -> f64 {
        (frames.max(1) as f64 / self.width.max(1.0) as f64).max(MIN_SPP * 4.0)
    }

    pub fn fit(&mut self, frames: usize) {
        self.spp = self.max_spp(frames);
        self.start = 0.0;
    }

    pub fn clamp(&mut self, frames: usize) {
        if self.spp <= 0.0 {
            self.fit(frames);
        }
        self.spp = self.spp.clamp(MIN_SPP, self.max_spp(frames));
        let vis = self.spp * self.width as f64;
        self.start = self.start.clamp(0.0, (frames as f64 - vis).max(0.0));
    }

    /// `x` (görünüm içi piksel) altındaki kare sabit kalacak biçimde yakınlaştırır.
    pub fn zoom_at(&mut self, factor: f64, x: f32, frames: usize) {
        let f = self.start + x as f64 * self.spp;
        self.spp = (self.spp / factor.max(1e-6)).clamp(MIN_SPP, self.max_spp(frames));
        self.start = f - x as f64 * self.spp;
        self.clamp(frames);
    }

    /// Aralığı görünüme sığdırır.
    pub fn zoom_to(&mut self, a: usize, b: usize, frames: usize) {
        let span = b.saturating_sub(a).max(1) as f64;
        self.spp = span / (self.width.max(1.0) as f64 * 0.96);
        self.start = a as f64 - span * 0.02;
        self.clamp(frames);
    }

    /// Görünen kare aralığı.
    pub fn visible(&self) -> (f64, f64) {
        (self.start, self.start + self.spp * self.width as f64)
    }

    pub fn x_of(&self, frame: f64, left: f32) -> f32 {
        left + ((frame - self.start) / self.spp.max(1e-9)) as f32
    }

    pub fn frame_at(&self, x: f32, left: f32, frames: usize) -> usize {
        (self.start + (x - left) as f64 * self.spp).round().clamp(0.0, frames as f64) as usize
    }

    /// Oynatma konumu görünümden çıkınca sayfa çevirir.
    pub fn follow(&mut self, frame: usize, frames: usize) {
        let (a, b) = self.visible();
        let f = frame as f64;
        if f < a || f > b {
            self.start = f - (b - a) * 0.05;
            self.clamp(frames);
        }
    }

    /// Genel bakış şeridi için bütün dosyanın tepe özeti (önbellekli).
    fn overview(&mut self, doc: &WaveDoc, stamp: u64, w: usize) -> &[(f32, f32)] {
        let stale = self.overview.as_ref().is_none_or(|(g, ow, _)| *g != stamp || *ow != w);
        if stale {
            let n = doc.frames();
            let mut v = Vec::with_capacity(w);
            for x in 0..w {
                let a = x * n / w.max(1);
                let b = ((x + 1) * n / w.max(1)).max(a + 1);
                let mut lo = 0.0f32;
                let mut hi = 0.0f32;
                for c in &doc.channels {
                    let (mn, mx) = c.min_max(a, b);
                    lo = lo.min(mn);
                    hi = hi.max(mx);
                }
                v.push((lo, hi));
            }
            self.overview = Some((stamp, w, v));
        }
        self.overview.as_ref().map(|(_, _, v)| v.as_slice()).unwrap_or(&[])
    }
}

/// Saniyeyi `s:dd.ddd` / `s:dd:dd.ddd` biçiminde yazar.
pub fn fmt_time(secs: f64, decimals: usize) -> String {
    let secs = secs.max(0.0);
    let h = (secs / 3600.0).floor() as u64;
    let m = ((secs % 3600.0) / 60.0).floor() as u64;
    let s = secs % 60.0;
    let w = if decimals > 0 { decimals + 3 } else { 2 };
    if h > 0 { format!("{h}:{m:02}:{s:0w$.decimals$}") } else { format!("{m}:{s:0w$.decimals$}") }
}

/// Cetvel adımı: en az `min_px` piksel aralıklı "güzel" bir saniye değeri.
fn ruler_step(px_per_sec: f64, min_px: f64) -> f64 {
    const STEPS: [f64; 22] = [
        0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0,
        30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0,
    ];
    STEPS.iter().copied().find(|s| s * px_per_sec >= min_px).unwrap_or(7200.0)
}

fn step_decimals(step: f64) -> usize {
    if step >= 1.0 {
        0
    } else if step >= 0.1 {
        1
    } else if step >= 0.01 {
        2
    } else {
        3
    }
}

/// Görünümden sonra yapılacak iş (sekme ödünç alınmışken uygulanamayanlar).
enum Act {
    Seek(usize),
    MoveMarker(MarkerId, usize, Option<usize>),
    Menu(MenuAct),
}

#[derive(Clone, Copy)]
enum MenuAct {
    Cut,
    Copy,
    Paste,
    Delete,
    Silence,
    Trim,
    Marker,
    Region,
    PlaySel,
    ZoomSel,
    SpecSuppress,
}

impl ReginaApp {
    /// Ses görünümü (merkez panel).
    pub(crate) fn wave_view_ui(&mut self, ui: &mut Ui) {
        let Some(ti) = self.wave.active else { return };
        let mode = self.wave.mode;
        let tool = self.wave.tool;
        let floor = self.wave.spec_floor;
        let log = self.wave.spec_log;
        let follow = self.wave.follow;
        let playing_uid = if self.wave.player.is_playing() { self.wave.player.tab } else { None };
        let play_pos = self.wave.player.position();
        let rec = self.wave.recorder.as_ref().map(|r| (r.tab, r.at, r.seconds()));
        let mut acts: Vec<Act> = Vec::new();

        let full = ui.available_rect_before_wrap();
        ui.allocate_rect(full, Sense::hover());
        let ruler = Rect::from_min_size(full.min, vec2(full.width(), RULER_H));
        let overview = Rect::from_min_max(pos2(full.left(), full.bottom() - OVERVIEW_H), full.max);
        let lanes = Rect::from_min_max(
            pos2(full.left(), ruler.bottom()),
            pos2(full.right(), overview.top() - 1.0),
        );

        let main_resp = ui.interact(
            lanes,
            egui::Id::unique("wave-view").with("wave-main"),
            Sense::click_and_drag(),
        );
        main_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr("Ses dalga formu"))
        });
        let ruler_resp = ui.interact(
            ruler,
            egui::Id::unique("wave-view").with("wave-ruler"),
            Sense::click_and_drag(),
        );
        ruler_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Slider, true, tr("Zaman cetveli"))
        });
        let ov_resp = ui.interact(
            overview,
            egui::Id::unique("wave-view").with("wave-overview"),
            Sense::click_and_drag(),
        );
        ov_resp
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, tr("Genel bakış")));

        let Some(tab) = self.wave.tabs.get_mut(ti) else { return };
        let uid = tab.uid;
        let n = tab.doc.frames();
        let rate = tab.doc.sample_rate as f64;
        tab.view.width = lanes.width().max(1.0);
        tab.view.last_rect = Some(lanes);
        tab.view.clamp(n);
        let left = lanes.left();

        // --- Tekerlek: yakınlaştır / kaydır / genlik ---
        if main_resp.hovered() || ruler_resp.hovered() {
            let (scroll, zoom, mods, hover) = ui.input(|i| {
                (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers, i.pointer.hover_pos())
            });
            let mx = hover.map(|p| p.x - left).unwrap_or(lanes.width() / 2.0);
            if (zoom - 1.0).abs() > 1e-4 {
                tab.view.zoom_at(zoom as f64, mx, n);
            } else if mods.alt && scroll.y != 0.0 {
                tab.view.vzoom = (tab.view.vzoom * (scroll.y * 0.004).exp()).clamp(1.0, 64.0);
            } else {
                if scroll.y != 0.0 {
                    tab.view.zoom_at((scroll.y as f64 * 0.004).exp(), mx, n);
                }
                if scroll.x != 0.0 {
                    tab.view.start -= scroll.x as f64 * tab.view.spp;
                    tab.view.clamp(n);
                }
            }
        }

        // --- Oynatmayı izle ---
        let playing_here = playing_uid == Some(uid);
        if playing_here {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
            if follow && tab.drag == WaveDrag::None {
                tab.view.follow(play_pos, n);
            }
        }

        // --- Alanlar ---
        let (wave_rect, spec_rect) = match mode {
            ViewMode::Waveform => (Some(lanes), None),
            ViewMode::Spectral => (None, Some(lanes)),
            ViewMode::Both => {
                let split = lanes.top() + lanes.height() * 0.55;
                (
                    Some(Rect::from_min_max(lanes.min, pos2(lanes.right(), split - 1.0))),
                    Some(Rect::from_min_max(pos2(lanes.left(), split), lanes.max)),
                )
            }
        };

        // --- Fare: ana alan ---
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let shift = ui.input(|i| i.modifiers.shift);
        let in_spec = |p: egui::Pos2| spec_rect.is_some_and(|r| r.contains(p));
        let hz_at = |y: f32, r: Rect, max_hz: f32| {
            regina_wave::spectrum::row_to_hz(1.0 - (y - r.top()) / r.height().max(1.0), max_hz, log)
        };
        let max_hz = (rate / 2.0) as f32;
        if main_resp.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(lanes.center());
            let f = tab.view.frame_at(origin.x, left, n);
            if tool == WaveTool::Spectral && in_spec(origin) {
                let r = spec_rect.unwrap_or(lanes);
                tab.drag = WaveDrag::Spectral { a: f, hz: hz_at(origin.y, r, max_hz) };
            } else {
                let anchor = match tab.sel {
                    Some((a, b)) if shift => {
                        if f.abs_diff(a) > f.abs_diff(b) {
                            a
                        } else {
                            b
                        }
                    }
                    _ => f,
                };
                tab.drag = WaveDrag::Select { anchor };
            }
        }
        if let Some(p) = pointer.filter(|_| main_resp.dragged()) {
            let f = tab.view.frame_at(p.x, left, n);
            match tab.drag.clone() {
                WaveDrag::Select { anchor } => {
                    let (a, b) = (anchor.min(f), anchor.max(f));
                    tab.sel = (b > a).then_some((a, b));
                    tab.cursor = a;
                    // Kenarda kendiliğinden kaydır
                    let edge = 24.0;
                    if p.x > lanes.right() - edge {
                        tab.view.start += tab.view.spp * 8.0;
                        tab.view.clamp(n);
                        ui.ctx().request_repaint();
                    } else if p.x < lanes.left() + edge {
                        tab.view.start -= tab.view.spp * 8.0;
                        tab.view.clamp(n);
                        ui.ctx().request_repaint();
                    }
                }
                WaveDrag::Spectral { a, hz } => {
                    let r = spec_rect.unwrap_or(lanes);
                    let h2 = hz_at(p.y.clamp(r.top(), r.bottom()), r, max_hz);
                    tab.spec_sel = Some(SpecSel {
                        a: a.min(f),
                        b: a.max(f).max(a.min(f) + 1),
                        lo_hz: hz.min(h2),
                        hi_hz: hz.max(h2),
                    });
                }
                _ => {}
            }
        }
        if main_resp.drag_stopped() {
            tab.drag = WaveDrag::None;
        }
        if main_resp.double_clicked() {
            if let Some(p) = pointer {
                let f = tab.view.frame_at(p.x, left, n);
                let region = tab
                    .doc
                    .markers
                    .iter()
                    .filter_map(|m| m.end.map(|e| (m.start as usize, e as usize)))
                    .find(|(a, b)| f >= *a && f < *b);
                tab.sel = Some(region.unwrap_or((0, n))).filter(|(a, b)| b > a);
            }
        } else if main_resp.clicked() {
            if let Some(p) = pointer {
                let f = tab.view.frame_at(p.x, left, n);
                if tool == WaveTool::Spectral && in_spec(p) {
                    tab.spec_sel = None;
                } else if shift {
                    let (a, b) = tab.sel.unwrap_or((tab.cursor, tab.cursor));
                    // Shift+tık: tıklanan yere en yakın kenarı taşı
                    let (a, b) = if f < a || (f <= b && f - a < b - f) { (f, b) } else { (a, f) };
                    tab.sel = (b > a).then_some((a, b));
                } else {
                    tab.cursor = f;
                    tab.sel = None;
                    if playing_here {
                        acts.push(Act::Seek(f));
                    }
                }
            }
        }

        // --- Fare: cetvel (işaretçi taşıma / imleç) ---
        let grab_px = 6.0;
        if ruler_resp.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(ruler.center());
            let mut best: Option<(f32, MarkerId, MarkerEdge, usize)> = None;
            for m in &tab.doc.markers {
                let mut edges = vec![(MarkerEdge::Start, m.start as usize)];
                if let Some(e) = m.end {
                    edges.push((MarkerEdge::End, e as usize));
                }
                for (edge, f) in edges {
                    let d = (tab.view.x_of(f as f64, left) - origin.x).abs();
                    if d <= grab_px && best.as_ref().is_none_or(|b| d < b.0) {
                        best = Some((d, m.id, edge, f));
                    }
                }
            }
            tab.drag = match best {
                Some((_, id, edge, frame)) => WaveDrag::Marker { id, edge, frame },
                None => WaveDrag::Select { anchor: tab.view.frame_at(origin.x, left, n) },
            };
        }
        if let Some(p) = pointer.filter(|_| ruler_resp.dragged()) {
            let f = tab.view.frame_at(p.x, left, n);
            match tab.drag.clone() {
                WaveDrag::Marker { id, edge, .. } => {
                    tab.drag = WaveDrag::Marker { id, edge, frame: f }
                }
                WaveDrag::Select { anchor } => {
                    let (a, b) = (anchor.min(f), anchor.max(f));
                    tab.sel = (b > a).then_some((a, b));
                    tab.cursor = a;
                }
                _ => {}
            }
        }
        if ruler_resp.drag_stopped() {
            if let WaveDrag::Marker { id, edge, frame } = tab.drag.clone() {
                if let Some(m) = tab.doc.marker(id) {
                    let (s, e) = (m.start as usize, m.end.map(|e| e as usize));
                    let (s2, e2) = match (edge, e) {
                        (MarkerEdge::Start, Some(e)) => (frame.min(e), Some(e.max(frame))),
                        (MarkerEdge::Start, None) => (frame, None),
                        (MarkerEdge::End, Some(_)) => (s.min(frame), Some(s.max(frame))),
                        (MarkerEdge::End, None) => (frame, None),
                    };
                    if (s2, e2) != (s, e) {
                        acts.push(Act::MoveMarker(id, s2, e2));
                    }
                }
            }
            tab.drag = WaveDrag::None;
        }
        if ruler_resp.clicked() {
            if let Some(p) = pointer {
                let f = tab.view.frame_at(p.x, left, n);
                tab.cursor = f;
                if playing_here {
                    acts.push(Act::Seek(f));
                }
            }
        }

        // --- Fare: genel bakış ---
        if let Some(p) = pointer.filter(|_| ov_resp.dragged() || ov_resp.clicked()) {
            let t = ((p.x - overview.left()) / overview.width().max(1.0)).clamp(0.0, 1.0) as f64;
            let (a, b) = tab.view.visible();
            tab.view.start = t * n as f64 - (b - a) / 2.0;
            tab.view.clamp(n);
            tab.drag = if ov_resp.dragged() { WaveDrag::Overview } else { WaveDrag::None };
        }
        if ov_resp.drag_stopped() {
            tab.drag = WaveDrag::None;
        }

        // ===================== Çizim =====================
        let painter = ui.painter_at(full);
        painter.rect_filled(lanes, 0.0, theme::bg_0());
        let (va, vb) = tab.view.visible();

        // Bölgeler (alt katman)
        for m in &tab.doc.markers {
            if let Some(e) = m.end {
                let x0 = tab.view.x_of(m.start as f64, left).max(lanes.left());
                let x1 = tab.view.x_of(e as f64, left).min(lanes.right());
                if x1 > x0 {
                    let r = Rect::from_min_max(pos2(x0, lanes.top()), pos2(x1, lanes.bottom()));
                    painter.rect_filled(r, 0.0, theme::warning().gamma_multiply(0.07));
                }
            }
        }

        // Dalga formu kulvarları
        if let Some(wr) = wave_rect {
            let chs = tab.doc.channel_count().max(1);
            let lane_h = wr.height() / chs as f32;
            let w = wr.width().floor().max(1.0) as usize;
            for c in 0..chs {
                let r = Rect::from_min_size(
                    pos2(wr.left(), wr.top() + c as f32 * lane_h),
                    vec2(wr.width(), lane_h - 1.0),
                );
                let on = tab.channel_on.get(c).copied().unwrap_or(true);
                let col = if on { theme::clip_audio() } else { theme::text_faint() };
                let mid = r.center().y;
                let half = r.height() * 0.48;
                let vz = tab.view.vzoom;
                painter.line_segment(
                    [pos2(r.left(), mid), pos2(r.right(), mid)],
                    (1.0, theme::border_subtle()),
                );
                for g in [0.5f32, -0.5] {
                    let y = mid - (g * vz).clamp(-1.0, 1.0) * half;
                    if (g * vz).abs() < 1.0 {
                        painter.line_segment(
                            [pos2(r.left(), y), pos2(r.right(), y)],
                            (1.0, theme::border_subtle().gamma_multiply(0.5)),
                        );
                    }
                }
                let Some(s) = tab.doc.channels.get(c) else { continue };
                let spp = tab.view.spp;
                if spp >= 1.0 {
                    let mut mesh = egui::Mesh::default();
                    for px in 0..w {
                        let f0 = tab.view.start + px as f64 * spp;
                        let a = f0.floor().max(0.0) as usize;
                        if a >= n {
                            break;
                        }
                        let b = ((f0 + spp).ceil() as usize).clamp(a + 1, n);
                        let (mn, mx) = s.min_max(a, b);
                        let clip = mx >= 0.999 || mn <= -0.999;
                        let y0 = mid - (mx * vz).clamp(-1.0, 1.0) * half;
                        let y1 = (mid - (mn * vz).clamp(-1.0, 1.0) * half).max(y0 + 1.0);
                        let x = r.left() + px as f32;
                        mesh.add_colored_rect(
                            Rect::from_min_max(pos2(x, y0), pos2(x + 1.0, y1)),
                            if clip && on { theme::danger() } else { col },
                        );
                    }
                    painter.add(mesh);
                } else {
                    // Örnek düzeyi: çizgi ve noktalar
                    let f0 = tab.view.start.floor().max(0.0) as usize;
                    let f1 = (vb.ceil() as usize + 1).min(n);
                    if f1 > f0 {
                        let data = s.read(f0, f1);
                        let pts: Vec<egui::Pos2> = data
                            .iter()
                            .enumerate()
                            .map(|(i, v)| {
                                pos2(
                                    tab.view.x_of((f0 + i) as f64, left),
                                    mid - (v * vz).clamp(-1.0, 1.0) * half,
                                )
                            })
                            .collect();
                        if spp < 0.12 {
                            for p in &pts {
                                painter.circle_filled(*p, 2.0, col);
                            }
                        }
                        painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, col)));
                    }
                }
                // Kanal adı (çok kanallıda tıklanınca düzenlemeye dahil / hariç)
                if chs > 1 {
                    let name = tab.doc.channel_name(c);
                    let label = format!(
                        "{} {}",
                        if on { crate::icons::CHECK } else { crate::icons::DOT },
                        crate::i18n::tr_str(&name)
                    );
                    let g = painter.layout_no_wrap(
                        label,
                        egui::FontId::proportional(theme::SIZE_SMALL),
                        if on { theme::text() } else { theme::text_dim() },
                    );
                    let lr = Rect::from_min_size(r.min + vec2(6.0, 4.0), g.size() + vec2(8.0, 4.0));
                    painter.rect_filled(lr, 3.0, theme::bg_2().gamma_multiply(0.85));
                    painter.galley(lr.min + vec2(4.0, 2.0), g, theme::text());
                    let resp = ui.interact(
                        lr,
                        egui::Id::unique("wave-view").with(("wave-ch", c)),
                        Sense::click(),
                    );
                    let tip = tr("Kanalı düzenlemeye dahil et / hariç tut");
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, name.clone())
                    });
                    if resp.on_hover_text(tip).clicked() {
                        if let Some(v) = tab.channel_on.get_mut(c) {
                            *v = !*v;
                        }
                        if tab.channel_on.iter().all(|v| !*v) {
                            tab.channel_on.iter_mut().for_each(|v| *v = true);
                        }
                    }
                }
            }
        }

        // Spektrogram
        if let Some(sr) = spec_rect {
            let a = va.max(0.0) as usize;
            let b = (vb.ceil() as usize).min(n);
            let chans: Vec<usize> = if tab.channel_on.iter().all(|c| *c) {
                Vec::new()
            } else {
                tab.channel_on.iter().enumerate().filter(|(_, o)| **o).map(|(i, _)| i).collect()
            };
            let key = SpecKey {
                uid,
                stamp: tab.stamp,
                a,
                b,
                cols: (sr.width() as usize).clamp(8, 1400),
                rows: (sr.height() as usize).clamp(8, 400),
                floor: floor as i32,
                log,
                chans,
            };
            let mut spec = std::mem::take(&mut tab.view.spec);
            spec.paint(ui, sr, &tab.doc, key, &tab.view);
            tab.view.spec = spec;
            // Frekans etiketleri
            for hz in [100.0f32, 1000.0, 5000.0, 10_000.0] {
                if hz >= max_hz {
                    continue;
                }
                let t = regina_wave::spectrum::hz_to_row(hz, max_hz, log);
                let y = sr.bottom() - t * sr.height();
                let label =
                    if hz >= 1000.0 { format!("{}k", hz / 1000.0) } else { format!("{hz}") };
                painter.text(
                    pos2(sr.right() - 4.0, y),
                    egui::Align2::RIGHT_CENTER,
                    label,
                    egui::FontId::proportional(theme::SIZE_CAPTION),
                    Color32::from_white_alpha(170),
                );
            }
            if let Some(ss) = tab.spec_sel {
                let x0 = tab.view.x_of(ss.a as f64, left);
                let x1 = tab.view.x_of(ss.b as f64, left);
                let y0 = sr.bottom()
                    - regina_wave::spectrum::hz_to_row(ss.hi_hz, max_hz, log) * sr.height();
                let y1 = sr.bottom()
                    - regina_wave::spectrum::hz_to_row(ss.lo_hz, max_hz, log) * sr.height();
                let r = Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
                painter.rect_filled(r, 0.0, Color32::from_white_alpha(28));
                painter.rect_stroke(r, 0.0, (1.5, Color32::WHITE), egui::StrokeKind::Inside);
            }
        }

        // Seçim
        if let Some((a, b)) = tab.sel {
            let x0 = tab.view.x_of(a as f64, left).max(lanes.left());
            let x1 = tab.view.x_of(b as f64, left).min(lanes.right());
            if x1 > x0 {
                let r = Rect::from_min_max(
                    pos2(x0, lanes.top()),
                    pos2(x1.max(x0 + 1.0), lanes.bottom()),
                );
                painter.rect_filled(r, 0.0, theme::accent().gamma_multiply(0.18));
                let rr = Rect::from_min_max(
                    pos2(x0, ruler.top()),
                    pos2(x1.max(x0 + 1.0), ruler.bottom()),
                );
                painter.rect_filled(rr, 0.0, theme::accent().gamma_multiply(0.35));
            }
        }

        // İşaretçiler
        let dragged_marker = match &tab.drag {
            WaveDrag::Marker { id, edge, frame } => Some((*id, *edge, *frame)),
            _ => None,
        };
        for (i, m) in tab.doc.markers.iter().enumerate() {
            let (mut s, mut e) = (m.start as usize, m.end.map(|e| e as usize));
            if let Some((_, edge, f)) = dragged_marker.filter(|d| d.0 == m.id) {
                match edge {
                    MarkerEdge::Start => s = f,
                    MarkerEdge::End => e = Some(f),
                }
            }
            let col = theme::warning();
            for f in std::iter::once(s).chain(e) {
                let x = tab.view.x_of(f as f64, left);
                if x >= lanes.left() - 1.0 && x <= lanes.right() + 1.0 {
                    painter.line_segment(
                        [pos2(x, ruler.top()), pos2(x, lanes.bottom())],
                        (1.0, col.gamma_multiply(0.8)),
                    );
                }
            }
            let x = tab.view.x_of(s as f64, left);
            if x >= lanes.left() - 200.0 && x <= lanes.right() {
                let name = if m.name.is_empty() { format!("{}", i + 1) } else { m.name.clone() };
                let g = painter.layout_no_wrap(
                    name,
                    egui::FontId::proportional(theme::SIZE_CAPTION),
                    Color32::BLACK,
                );
                let fr = Rect::from_min_size(pos2(x, ruler.top() + 2.0), g.size() + vec2(6.0, 2.0));
                painter.rect_filled(fr, 2.0, col);
                painter.galley(fr.min + vec2(3.0, 1.0), g, Color32::BLACK);
            }
        }

        // Cetvel
        painter.rect_filled(ruler, 0.0, theme::bg_1());
        painter.line_segment(
            [ruler.left_bottom(), ruler.right_bottom()],
            (1.0, theme::border_subtle()),
        );
        if rate > 0.0 && tab.view.spp > 0.0 {
            let px_per_sec = rate / tab.view.spp;
            let step = ruler_step(px_per_sec, 90.0);
            let dec = step_decimals(step);
            let t0 = (va / rate / step).floor() * step;
            let mut t = t0;
            let tend = vb / rate;
            let mut guard = 0;
            while t <= tend && guard < 400 {
                let x = tab.view.x_of(t * rate, left);
                painter.line_segment(
                    [pos2(x, ruler.bottom() - 7.0), pos2(x, ruler.bottom())],
                    (1.0, theme::text_dim()),
                );
                painter.text(
                    pos2(x + 3.0, ruler.top() + 3.0),
                    egui::Align2::LEFT_TOP,
                    fmt_time(t, dec),
                    egui::FontId::proportional(theme::SIZE_CAPTION),
                    theme::text_dim(),
                );
                for k in 1..5 {
                    let xs = tab.view.x_of((t + step * k as f64 / 5.0) * rate, left);
                    painter.line_segment(
                        [pos2(xs, ruler.bottom() - 3.0), pos2(xs, ruler.bottom())],
                        (1.0, theme::text_faint()),
                    );
                }
                t += step;
                guard += 1;
            }
        }
        // İşaretçi bayrakları cetvelin üstünde kalsın
        for m in &tab.doc.markers {
            let x = tab.view.x_of(m.start as f64, left);
            if x >= lanes.left() && x <= lanes.right() {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        pos2(x - 4.0, ruler.bottom() - 6.0),
                        pos2(x + 4.0, ruler.bottom() - 6.0),
                        pos2(x, ruler.bottom()),
                    ],
                    theme::warning(),
                    egui::Stroke::NONE,
                ));
            }
        }

        // İmleç ve oynatma çizgisi
        let cx = tab.view.x_of(tab.cursor as f64, left);
        if cx >= lanes.left() && cx <= lanes.right() {
            painter.line_segment(
                [pos2(cx, ruler.top()), pos2(cx, lanes.bottom())],
                (1.0, theme::text()),
            );
        }
        if playing_here {
            let px = tab.view.x_of(play_pos as f64, left);
            if px >= lanes.left() && px <= lanes.right() {
                painter.line_segment(
                    [pos2(px, ruler.top()), pos2(px, lanes.bottom())],
                    (2.0, theme::playhead()),
                );
            }
        }
        if let Some((rt, at, secs)) = rec {
            if rt == uid {
                let x0 = tab.view.x_of(at as f64, left);
                let x1 = tab.view.x_of(at as f64 + secs * rate, left);
                let r = Rect::from_min_max(
                    pos2(x0, lanes.top()),
                    pos2(x1.max(x0 + 2.0), lanes.bottom()),
                );
                painter.rect_filled(r, 0.0, theme::danger().gamma_multiply(0.25));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
            }
        }

        // Genel bakış
        painter.rect_filled(overview, 0.0, theme::bg_1());
        let ow = overview.width().max(1.0) as usize;
        let stamp = tab.stamp;
        let ov: Vec<(f32, f32)> = tab.view.overview(&tab.doc, stamp, ow).to_vec();
        let mid = overview.center().y;
        let half = overview.height() * 0.45;
        let mut mesh = egui::Mesh::default();
        for (x, (mn, mx)) in ov.iter().enumerate() {
            let x = overview.left() + x as f32;
            let y0 = mid - mx.clamp(-1.0, 1.0) * half;
            let y1 = (mid - mn.clamp(-1.0, 1.0) * half).max(y0 + 1.0);
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(x, y0), pos2(x + 1.0, y1)),
                theme::text_faint(),
            );
        }
        painter.add(mesh);
        if n > 0 {
            let ox = |f: f64| overview.left() + (f / n as f64) as f32 * overview.width();
            let r = Rect::from_min_max(
                pos2(ox(va), overview.top() + 1.0),
                pos2(ox(vb).max(ox(va) + 3.0), overview.bottom() - 1.0),
            );
            painter.rect_filled(r, 2.0, theme::accent().gamma_multiply(0.15));
            painter.rect_stroke(r, 2.0, (1.0, theme::accent()), egui::StrokeKind::Inside);
            if playing_here {
                let x = ox(play_pos as f64);
                painter.line_segment(
                    [pos2(x, overview.top()), pos2(x, overview.bottom())],
                    (1.0, theme::playhead()),
                );
            }
        }
        if n == 0 {
            painter.text(
                lanes.center(),
                egui::Align2::CENTER_CENTER,
                tr("Boş belge: kayıt yapın, dosya ekleyin ya da yapıştırın"),
                egui::FontId::proportional(theme::SIZE_BODY),
                theme::text_dim(),
            );
        }

        let has_sel = tab.sel.is_some();
        let has_spec = tab.spec_sel.is_some();
        let has_clip = self.wave.clipboard.is_some();

        // Bağlam menüsü
        let need_sel = tr("Önce bir aralık seçin");
        let items: [Option<(&str, &str, bool, &str, MenuAct)>; 15] = [
            Some((tr("Seçimi oynat"), "", has_sel, need_sel, MenuAct::PlaySel)),
            Some((tr("Seçime yakınlaştır"), "", has_sel, need_sel, MenuAct::ZoomSel)),
            None,
            Some((tr("Kes"), "Ctrl+X", has_sel, need_sel, MenuAct::Cut)),
            Some((tr("Kopyala"), "Ctrl+C", has_sel, need_sel, MenuAct::Copy)),
            Some((tr("Yapıştır"), "Ctrl+V", has_clip, tr("Pano boş"), MenuAct::Paste)),
            Some((tr("Sil"), "Del", has_sel, need_sel, MenuAct::Delete)),
            Some((tr("Sessizleştir"), "", has_sel, need_sel, MenuAct::Silence)),
            Some((tr("Seçime kırp"), "Ctrl+T", has_sel, need_sel, MenuAct::Trim)),
            None,
            Some((tr("İşaretçi ekle"), "M", true, "", MenuAct::Marker)),
            Some((tr("Seçimden bölge oluştur"), "Shift+M", has_sel, need_sel, MenuAct::Region)),
            None,
            Some((
                tr("Spektral seçimi bastır…"),
                "",
                has_spec,
                tr("Spektral araçla bir alan seçin"),
                MenuAct::SpecSuppress,
            )),
            None,
        ];
        main_resp.context_menu(|ui| {
            for it in &items {
                match it {
                    None => {
                        ui.separator();
                    }
                    Some((label, key, ok, why, a)) => {
                        if Mi::new(label).shortcut(*key).enabled(*ok, why).show(ui) {
                            acts.push(Act::Menu(*a));
                        }
                    }
                }
            }
        });

        for a in acts {
            match a {
                Act::Seek(f) => {
                    if let Some(t) = self.wave.tab_mut() {
                        t.cursor = f;
                        t.sel = None;
                    }
                    self.wave_play(false);
                }
                Act::MoveMarker(id, s, e) => {
                    let Some(t) = self.wave.tab() else { continue };
                    let (s, e) = (t.doc.secs(s), e.map(|e| t.doc.secs(e)));
                    self.wave_run1(regina_wave::command::WaveCommand::MoveMarker {
                        marker: id.0.to_string(),
                        start: s,
                        end: e,
                    });
                }
                Act::Menu(m) => match m {
                    MenuAct::Cut => self.wave_copy(true),
                    MenuAct::Copy => self.wave_copy(false),
                    MenuAct::Paste => self.wave_paste(),
                    MenuAct::Delete => self.wave_delete(),
                    MenuAct::Silence => self.wave_scoped("silence", serde_json::json!({})),
                    MenuAct::Trim => self.wave_trim(),
                    MenuAct::Marker => self.wave_add_marker(),
                    MenuAct::Region => self.wave_add_region(),
                    MenuAct::PlaySel => self.wave_play(false),
                    MenuAct::ZoomSel => self.wave_zoom_sel(),
                    MenuAct::SpecSuppress => {
                        self.wave_open_op(super::dialogs::OpKind::SpectralSuppress)
                    }
                },
            }
        }
    }
}
