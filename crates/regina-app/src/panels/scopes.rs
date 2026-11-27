//! Video skopları paneli (waveform, RGB parade, vektörskop, histogram).

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::theme;
use egui::{Align2, Color32, FontId, Rect, Stroke, Ui, pos2, vec2};
use regina_engine::scopes::{self, ScopeKind};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct ScopesState {
    pub kind: ScopeKind,
    last: Option<Instant>,
    tex: Option<egui::TextureHandle>,
    hist: Option<Box<[[u32; 256]; 4]>>,
    /// Son çıktının kimliği: (oynatma kafası, proje nesli).
    key: (i64, u64),
}

impl ReginaApp {
    pub(crate) fn scopes_ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        // Skop türü bitişik grupla (dar panelde açılır menüye döner)
        let opts: Vec<(ScopeKind, &str)> =
            ScopeKind::ALL.iter().map(|k| (*k, tr(k.label()))).collect();
        if crate::widgets::segmented(ui, &mut self.scopes.kind, &opts) {
            self.scopes.key = (-1, 0);
        }
        let avail = ui.available_rect_before_wrap();
        let painter = ui.painter_at(avail);
        painter.rect_filled(avail, 0, Color32::from_gray(14));
        // Önizleme çıktısından (en fazla 10 Hz) yenile
        let key = (self.ed.playhead.0, self.ed.generation());
        let due = self.scopes.last.is_none_or(|t| t.elapsed() > Duration::from_millis(100));
        if due && (key != self.scopes.key || self.playback.is_playing()) {
            if let Some(r) = self.renderer.as_mut() {
                if let (Some((w, h)), Some(px)) = (r.output_size(), r.read_output()) {
                    let (w, h) = (w as usize, h as usize);
                    match self.scopes.kind {
                        ScopeKind::Histogram => {
                            self.scopes.hist = Some(Box::new(scopes::histogram(&px, w, h)));
                        }
                        kind => {
                            let img = match kind {
                                ScopeKind::Waveform => scopes::waveform(&px, w, h, 384, 256),
                                ScopeKind::Parade => scopes::parade(&px, w, h, 384, 256),
                                _ => scopes::vectorscope(&px, w, h, 256),
                            };
                            let ci = egui::ColorImage::from_rgba_unmultiplied(
                                [img.width, img.height],
                                &img.rgba,
                            );
                            match &mut self.scopes.tex {
                                Some(t) => t.set(ci, egui::TextureOptions::LINEAR),
                                None => {
                                    self.scopes.tex = Some(ui.ctx().load_texture(
                                        "regina-scope",
                                        ci,
                                        egui::TextureOptions::LINEAR,
                                    ))
                                }
                            }
                        }
                    }
                    self.scopes.key = key;
                    self.scopes.last = Some(Instant::now());
                }
            }
        }
        if self.playback.is_playing() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let area = avail.shrink2(vec2(10.0, 16.0));
        let grat = Stroke::new(1.0, Color32::from_gray(55));
        let label = |p: egui::Pos2, t: &str, a: Align2| {
            painter.text(p, a, t, FontId::monospace(10.0), Color32::from_gray(120));
        };
        match self.scopes.kind {
            ScopeKind::Waveform | ScopeKind::Parade => {
                let r = area;
                for (i, l) in ["100", "75", "50", "25", "0"].iter().enumerate() {
                    let y = r.top() + r.height() * i as f32 / 4.0;
                    painter.hline(r.x_range(), y, grat);
                    let (at, align) = if i == 0 {
                        (pos2(r.left() + 2.0, y + 1.0), Align2::LEFT_TOP)
                    } else {
                        (pos2(r.left() + 2.0, y - 1.0), Align2::LEFT_BOTTOM)
                    };
                    label(at, l, align);
                }
                if let Some(t) = &self.scopes.tex {
                    painter.image(
                        t.id(),
                        r,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
            ScopeKind::Vectorscope => {
                let side = area.width().min(area.height());
                let r = Rect::from_center_size(area.center(), vec2(side, side));
                let c = r.center();
                painter.circle_stroke(c, side * 0.5, grat);
                painter.circle_stroke(c, side * 0.25, grat);
                painter.line_segment([pos2(r.left(), c.y), pos2(r.right(), c.y)], grat);
                painter.line_segment([pos2(c.x, r.top()), pos2(c.x, r.bottom())], grat);
                // Ten tonu çizgisi (~123°)
                let a = 123f32.to_radians();
                painter.line_segment(
                    [c, c + vec2(a.cos(), -a.sin()) * side * 0.5],
                    Stroke::new(1.0, Color32::from_rgb(120, 90, 60)),
                );
                if let Some(t) = &self.scopes.tex {
                    painter.image(
                        t.id(),
                        r,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                for (name, cb, cr) in scopes::vectorscope_targets() {
                    let p = c + vec2(cb * 2.0, -cr * 2.0) * side * 0.5;
                    painter.rect_stroke(
                        Rect::from_center_size(p, vec2(9.0, 9.0)),
                        0,
                        Stroke::new(1.0, Color32::from_gray(150)),
                        egui::StrokeKind::Inside,
                    );
                    label(p + vec2(7.0, -7.0), name, Align2::LEFT_BOTTOM);
                }
            }
            ScopeKind::Histogram => {
                let r = area;
                painter.hline(r.x_range(), r.bottom(), grat);
                if let Some(h) = &self.scopes.hist {
                    let colors = [
                        Color32::from_rgba_unmultiplied(255, 80, 80, 160),
                        Color32::from_rgba_unmultiplied(80, 255, 110, 160),
                        Color32::from_rgba_unmultiplied(90, 140, 255, 160),
                        Color32::from_rgba_unmultiplied(230, 230, 230, 200),
                    ];
                    let max =
                        h.iter().flat_map(|c| c.iter()).copied().max().unwrap_or(1).max(1) as f32;
                    for (ch, bins) in h.iter().enumerate() {
                        let pts: Vec<egui::Pos2> = bins
                            .iter()
                            .enumerate()
                            .map(|(i, v)| {
                                pos2(
                                    r.left() + r.width() * i as f32 / 255.0,
                                    r.bottom() - r.height() * (*v as f32 / max).sqrt(),
                                )
                            })
                            .collect();
                        painter.add(egui::Shape::line(pts, Stroke::new(1.2, colors[ch])));
                    }
                }
            }
        }
        if self.renderer.is_none() {
            let g = painter.layout_no_wrap(
                tr("Önizleme yok").to_string(),
                FontId::proportional(13.0),
                theme::text_dim(),
            );
            let r = Rect::from_center_size(area.center(), g.size() + vec2(20.0, 12.0));
            painter.rect_filled(r, theme::RADIUS_M, theme::bg_1());
            painter.galley(r.center() - g.size() / 2.0, g, theme::text_dim());
        }
        ui.allocate_rect(avail, egui::Sense::hover());
    }
}
