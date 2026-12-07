//! Tuval üstü yardımcılar: cetveller, kılavuzlar (belgeyle kaydedilir), piksel ızgarası ve
//! kılavuzlara yaslama.
//!
//! Cetvelden sürüklemek kılavuz ekler; Taşı aracıyla kılavuz sürüklenir, cetvele ya da tuval
//! dışına bırakılan kılavuz silinir. Her değişiklik bir komuttur (geri alınır, ajan görür).

use super::Tool;
use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::theme;
use egui::{Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use regina_image::Guide;
use regina_image::command::ImageCommand;

/// Cetvel kalınlığı (nokta).
pub const RULER: f32 = 18.0;

/// Görünüm yardımcıları.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewOptions {
    pub rulers: bool,
    pub guides: bool,
    pub pixel_grid: bool,
    pub snap: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        ViewOptions { rulers: false, guides: true, pixel_grid: true, snap: true }
    }
}

/// Piksel ızgarasının görünmeye başladığı yakınlaştırma.
pub const GRID_ZOOM: f32 = 8.0;

fn guide_color() -> Color32 {
    Color32::from_rgb(0, 190, 230)
}

/// Yaslanan araçlarda belge noktasını kılavuzlara ve tuval kenarlarına (`w`, `h`) çeker
/// (`tol` belge pikseli).
pub fn snap_point(guides: &[Guide], w: f32, h: f32, p: (f32, f32), tol: f32) -> (f32, f32) {
    let (mut x, mut y) = p;
    let (mut bx, mut by) = (tol, tol);
    let xs = guides.iter().filter(|g| g.vertical).map(|g| g.pos).chain([0.0, w]);
    for gx in xs {
        let d = (p.0 - gx).abs();
        if d < bx {
            bx = d;
            x = gx;
        }
    }
    let ys = guides.iter().filter(|g| !g.vertical).map(|g| g.pos).chain([0.0, h]);
    for gy in ys {
        let d = (p.1 - gy).abs();
        if d < by {
            by = d;
            y = gy;
        }
    }
    (x, y)
}

/// Yaslamanın uygulandığı araçlar.
pub fn snaps(tool: Tool) -> bool {
    matches!(tool, Tool::Marquee | Tool::EllipseSelect | Tool::Crop | Tool::Gradient | Tool::Shape)
}

/// Cetvel aralığı: ekranda en az ~60 nokta.
fn ruler_step(zoom: f32) -> f32 {
    const STEPS: [f32; 14] = [
        1.0, 2.0, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0, 10000.0,
        25000.0,
    ];
    STEPS.into_iter().find(|s| s * zoom >= 60.0).unwrap_or(50000.0)
}

/// Sürüklenen kılavuz: (dikey, var olan kılavuzun sırası, konum).
type GuideDrag = (bool, Option<usize>, f32);

impl ReginaApp {
    /// Tuvalin üstüne ızgara, kılavuz ve cetvelleri çizer; kılavuz sürüklemesini yürütür.
    pub(crate) fn image_canvas_overlays(&mut self, ui: &mut Ui, rect: Rect) {
        let v = self.img.view_opts;
        let tool = self.img.tool;
        let Some(tab) = self.img.tab() else { return };
        let zoom = tab.zoom;
        let doc = tab.shown();
        let o = super::canvas::origin(rect, doc, zoom, tab.pan);
        let painter = ui.painter_at(rect);
        let (dw, dh) = (doc.width as f32, doc.height as f32);
        let img_rect = Rect::from_min_size(o, vec2(dw, dh) * zoom);

        // Piksel ızgarası
        if v.pixel_grid && zoom >= GRID_ZOOM {
            let vis = img_rect.intersect(rect);
            if vis.is_positive() {
                let c = Color32::from_rgba_unmultiplied(128, 128, 128, 70);
                let x0 = ((vis.min.x - o.x) / zoom).floor().max(0.0) as i32;
                let x1 = ((vis.max.x - o.x) / zoom).ceil().min(dw) as i32;
                let y0 = ((vis.min.y - o.y) / zoom).floor().max(0.0) as i32;
                let y1 = ((vis.max.y - o.y) / zoom).ceil().min(dh) as i32;
                for x in x0..=x1 {
                    let sx = o.x + x as f32 * zoom;
                    painter.line_segment(
                        [pos2(sx, vis.min.y), pos2(sx, vis.max.y)],
                        Stroke::new(1.0, c),
                    );
                }
                for y in y0..=y1 {
                    let sy = o.y + y as f32 * zoom;
                    painter.line_segment(
                        [pos2(vis.min.x, sy), pos2(vis.max.x, sy)],
                        Stroke::new(1.0, c),
                    );
                }
            }
        }

        // Kılavuzlar
        let guides: Vec<Guide> = if v.guides { doc.guides.clone() } else { Vec::new() };
        for g in &guides {
            let line = if g.vertical {
                let x = o.x + g.pos * zoom;
                [pos2(x, rect.min.y), pos2(x, rect.max.y)]
            } else {
                let y = o.y + g.pos * zoom;
                [pos2(rect.min.x, y), pos2(rect.max.x, y)]
            };
            painter.line_segment(line, Stroke::new(1.0, guide_color()));
        }

        let drag_id = egui::Id::unique("img-guide-drag");
        let mut drag: Option<GuideDrag> = ui.data(|d| d.get_temp(drag_id));
        let to_doc = |p: Pos2, vertical: bool| -> f32 {
            let d = if vertical { (p.x - o.x) / zoom } else { (p.y - o.y) / zoom };
            // Yakında yarım piksel, uzakta tam piksel
            if zoom >= 4.0 { (d * 2.0).round() / 2.0 } else { d.round() }
        };

        // Var olan kılavuzu Taşı aracıyla sürükle
        if v.guides && tool == Tool::Move && drag.is_none() {
            for (i, g) in guides.iter().enumerate() {
                let r = if g.vertical {
                    let x = o.x + g.pos * zoom;
                    Rect::from_min_max(pos2(x - 3.0, rect.min.y), pos2(x + 3.0, rect.max.y))
                } else {
                    let y = o.y + g.pos * zoom;
                    Rect::from_min_max(pos2(rect.min.x, y - 3.0), pos2(rect.max.x, y + 3.0))
                };
                let r = r.intersect(rect);
                if !r.is_positive() {
                    continue;
                }
                let resp = ui
                    .interact(r, drag_id.with(("g", i)), Sense::drag())
                    .on_hover_text(tr("Kılavuzu sürükleyin; cetvele bırakmak siler"));
                if resp.hovered() || resp.dragged() {
                    ui.ctx().set_cursor_icon(if g.vertical {
                        CursorIcon::ResizeHorizontal
                    } else {
                        CursorIcon::ResizeVertical
                    });
                }
                if resp.drag_started() {
                    drag = Some((g.vertical, Some(i), g.pos));
                }
            }
        }

        // Cetveller
        let top = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + RULER));
        let left = Rect::from_min_max(rect.min, pos2(rect.min.x + RULER, rect.max.y));
        if v.rulers {
            let bg = theme::bg_1();
            painter.rect_filled(top, 0.0, bg);
            painter.rect_filled(left, 0.0, bg);
            let tick = Stroke::new(1.0, theme::text_faint());
            let font = egui::FontId::proportional(9.0);
            let step = ruler_step(zoom);
            let minor = if step / 5.0 * zoom >= 6.0 { step / 5.0 } else { step / 2.0 };
            let is_major = |d: f32| ((d / step).round() * step - d).abs() < minor * 0.01;
            // Yatay cetvel
            let first = ((top.min.x + RULER - o.x) / zoom / minor).floor() * minor;
            let mut d = first;
            while o.x + d * zoom <= top.max.x {
                let x = o.x + d * zoom;
                if x >= top.min.x + RULER {
                    let major = is_major(d);
                    let h = if major { RULER } else { RULER * 0.35 };
                    painter.line_segment([pos2(x, top.max.y - h), pos2(x, top.max.y)], tick);
                    if major {
                        painter.text(
                            pos2(x + 2.0, top.min.y + 1.0),
                            egui::Align2::LEFT_TOP,
                            format!("{}", d as i64),
                            font.clone(),
                            theme::text_dim(),
                        );
                    }
                }
                d += minor;
            }
            // Dikey cetvel
            let first = ((left.min.y + RULER - o.y) / zoom / minor).floor() * minor;
            let mut d = first;
            while o.y + d * zoom <= left.max.y {
                let y = o.y + d * zoom;
                if y >= left.min.y + RULER {
                    let major = is_major(d);
                    let w = if major { RULER } else { RULER * 0.35 };
                    painter.line_segment([pos2(left.max.x - w, y), pos2(left.max.x, y)], tick);
                    if major {
                        // Dar cetvelde rakamlar alt alta
                        let s = format!("{}", d as i64);
                        for (k, ch) in s.chars().enumerate() {
                            painter.text(
                                pos2(left.min.x + 3.0, y + 2.0 + k as f32 * 9.0),
                                egui::Align2::LEFT_TOP,
                                ch,
                                font.clone(),
                                theme::text_dim(),
                            );
                        }
                    }
                }
                d += minor;
            }
            painter.line_segment(
                [pos2(top.min.x, top.max.y), pos2(top.max.x, top.max.y)],
                Stroke::new(1.0, theme::border()),
            );
            painter.line_segment(
                [pos2(left.max.x, left.min.y), pos2(left.max.x, left.max.y)],
                Stroke::new(1.0, theme::border()),
            );
            painter.rect_filled(
                Rect::from_min_size(rect.min, vec2(RULER, RULER)),
                0.0,
                theme::bg_1(),
            );
            // İmleç konumu
            if let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p)) {
                let c = Stroke::new(1.0, theme::accent());
                painter.line_segment([pos2(p.x, top.min.y), pos2(p.x, top.max.y)], c);
                painter.line_segment([pos2(left.min.x, p.y), pos2(left.max.x, p.y)], c);
            }
            // Cetvelden yeni kılavuz
            if drag.is_none() {
                let t = ui
                    .interact(top, drag_id.with("top"), Sense::drag())
                    .on_hover_text(tr("Yatay kılavuz için aşağı sürükleyin"));
                let l = ui
                    .interact(left, drag_id.with("left"), Sense::drag())
                    .on_hover_text(tr("Dikey kılavuz için sağa sürükleyin"));
                if t.drag_started() {
                    drag = Some((false, None, 0.0));
                } else if l.drag_started() {
                    drag = Some((true, None, 0.0));
                }
            }
        }

        // Sürükleme: önizleme çizgisi, bırakınca komut
        let mut cmd: Option<ImageCommand> = None;
        if let Some((vertical, index, pos)) = drag {
            let (p, down) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down()));
            let pos = p.map(|p| to_doc(p, vertical)).unwrap_or(pos);
            let s = Stroke::new(1.0, theme::accent());
            if vertical {
                let x = o.x + pos * zoom;
                painter.line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], s);
            } else {
                let y = o.y + pos * zoom;
                painter.line_segment([pos2(rect.min.x, y), pos2(rect.max.x, y)], s);
            }
            ui.ctx().set_cursor_icon(if vertical {
                CursorIcon::ResizeHorizontal
            } else {
                CursorIcon::ResizeVertical
            });
            if down {
                drag = Some((vertical, index, pos));
            } else {
                let out = p.is_none_or(|p| {
                    !rect.contains(p) || (v.rulers && (top.contains(p) || left.contains(p)))
                });
                cmd = match (index, out) {
                    (None, false) => Some(ImageCommand::AddGuide { vertical, pos }),
                    (Some(i), true) => Some(ImageCommand::DeleteGuide { index: i }),
                    (Some(i), false) => Some(ImageCommand::MoveGuide { index: i, pos }),
                    (None, true) => None,
                };
                drag = None;
            }
        }
        ui.data_mut(|d| match drag {
            Some(g) => {
                d.insert_temp(drag_id, g);
            }
            None => d.remove::<GuideDrag>(drag_id),
        });
        if let Some(c) = cmd {
            if !v.guides {
                self.img.view_opts.guides = true;
            }
            self.image_run1(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_and_ruler_steps() {
        let g = [Guide { vertical: true, pos: 40.0 }, Guide { vertical: false, pos: 30.5 }];
        assert_eq!(snap_point(&g, 100.0, 80.0, (42.0, 29.0), 3.0), (40.0, 30.5));
        assert_eq!(snap_point(&g, 100.0, 80.0, (98.5, 1.0), 3.0), (100.0, 0.0));
        assert_eq!(snap_point(&g, 100.0, 80.0, (60.0, 60.0), 3.0), (60.0, 60.0));
        assert_eq!(ruler_step(1.0), 100.0);
        assert_eq!(ruler_step(10.0), 10.0);
        assert_eq!(ruler_step(0.05), 2500.0);
    }
}
