//! Orta panel: önizleme, tuval tutamaçları ve oynatma kontrolleri.

use crate::app::ReginaApp;
use crate::editor::key_of;
use crate::i18n::tr;
use crate::prefs::PreviewQuality;
use crate::theme;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use regina_core::*;
use regina_engine::cursor::CursorTrack;
use regina_engine::eval::{self, EvalOptions, FrameProvider};
use regina_engine::{FrameServer, MediaStore};
use regina_media::VideoFrame;
use regina_render::{Affine2, Vec2 as GVec2};
use std::collections::HashMap;
use std::sync::Arc;

/// Önizleme kare sağlayıcısı: asenkron şeritler + medya deposu.
pub struct PreviewProvider<'a> {
    pub frames: &'a Arc<FrameServer>,
    pub store: &'a Arc<MediaStore>,
    pub use_proxy: bool,
    pub playing: bool,
    pub cursors: &'a mut HashMap<AssetId, Option<Arc<CursorTrack>>>,
    pub incomplete: bool,
}

impl FrameProvider for PreviewProvider<'_> {
    fn video(
        &mut self,
        lane: u64,
        asset: &MediaAsset,
        t: Time,
        max: (u32, u32),
    ) -> Option<Arc<VideoFrame>> {
        let path = if self.use_proxy {
            self.store.proxy(asset.id).unwrap_or_else(|| asset.path.clone())
        } else {
            asset.path.clone()
        };
        let (f, exact) = self.frames.frame(lane, &path, t, self.playing, max);
        if !exact {
            self.incomplete = true;
        }
        f
    }

    fn prefetch(&mut self, lane: u64, asset: &MediaAsset, t: Time, max: (u32, u32)) {
        let path = if self.use_proxy {
            self.store.proxy(asset.id).unwrap_or_else(|| asset.path.clone())
        } else {
            asset.path.clone()
        };
        self.frames.prefetch(lane, &path, t, max);
    }

    fn image(&mut self, asset: &MediaAsset, max: (u32, u32)) -> Option<Arc<VideoFrame>> {
        let f = self.frames.still(asset.id, &asset.path, max);
        if f.is_none() {
            self.incomplete = true;
        }
        f
    }

    fn cursor(&mut self, asset: &MediaAsset) -> Option<Arc<CursorTrack>> {
        self.cursors
            .entry(asset.id)
            .or_insert_with(|| {
                asset.cursor_track.as_ref().and_then(|p| CursorTrack::load(p)).map(Arc::new)
            })
            .clone()
    }
}

#[derive(Clone, Copy)]
pub enum CanvasDragKind {
    MaskCenter {
        mask: usize,
        start: GVec2,
    },
    MaskPoint {
        mask: usize,
        point: usize,
    },
    /// Bezier maske tutamacı (`out`: çıkış tutamacı). Alt basılıysa karşı tutamaç simetrik
    /// izlemez (köşe).
    MaskHandle {
        mask: usize,
        point: usize,
        out: bool,
    },
    Move {
        start_pos: GVec2,
    },
    /// Ölçek tutamacı: 0..3 köşe, 4..7 kenar ortası (üst, sağ, alt, sol).
    Scale {
        handle: u8,
    },
    Rotate {
        start_rot: f32,
        center: Pos2,
        start_angle: f32,
    },
    /// Bağlantı noktası (Alt+sürükle).
    Anchor,
    /// Köşe sabitleme noktası.
    Pin {
        corner: u8,
    },
    /// Kırpma kenarı / köşesi (kırpma kipinde veya Ctrl+kenar).
    CropEdge {
        handle: u8,
    },
    /// Kırpma penceresini kaydırma.
    CropPan,
    /// Hareket yolundaki bir konum keyframe'i.
    PathKey {
        key: usize,
        start: GVec2,
    },
    /// Hareket yolundaki uzamsal bezier tutamacı.
    PathTangent {
        key: usize,
        out: bool,
        start: [f32; 4],
    },
}

#[derive(Clone, Copy)]
pub struct CanvasDrag {
    pub clip: ClipId,
    pub kind: CanvasDragKind,
    pub origin: Pos2,
}

impl ReginaApp {
    /// Compositor'ı çalıştırır ve egui doku kimliğini döndürür.
    fn render_preview(
        &mut self,
        frame: &eframe::Frame,
        scale: f32,
        bypass: bool,
    ) -> Option<egui::TextureId> {
        let t = self.ed.playhead;
        self.render_preview_ex(frame, scale, bypass, bypass, t)
    }

    /// `cmp`: ikinci render hedefi (karşılaştırma / iki görüntülü kırpma), `strip`: efektsiz,
    /// `at`: render zamanı.
    fn render_preview_ex(
        &mut self,
        frame: &eframe::Frame,
        scale: f32,
        cmp: bool,
        strip: bool,
        at: Time,
    ) -> Option<egui::TextureId> {
        let bypass = cmp;
        let rs = frame.wgpu_render_state()?;
        let slot = if bypass { &mut self.renderer_cmp } else { &mut self.renderer };
        if slot.is_none() {
            *slot = Some(regina_render::Renderer::new(rs.device.clone(), rs.queue.clone()));
        }
        let playing = self.playback.is_playing();
        let desc = {
            let mut provider = PreviewProvider {
                frames: &self.frames,
                store: &self.store,
                use_proxy: self.prefs.use_proxies,
                playing,
                cursors: &mut self.cursors,
                incomplete: false,
            };
            let d = eval::build_frame(
                &self.ed.project,
                at,
                &EvalOptions {
                    scale,
                    playing,
                    motion_blur: self.prefs.preview_motion_blur && !playing,
                    placeholders: true,
                },
                &mut provider,
            );
            self.preview_incomplete = provider.incomplete;
            d
        };
        let mut desc = desc;
        if strip {
            eval::strip_effects(&mut desc.items);
        }
        let renderer = if bypass { self.renderer_cmp.as_mut()? } else { self.renderer.as_mut()? };
        renderer.render(&desc);
        let view = renderer.output_view()?.clone();
        let generation = renderer.output_generation();
        if !bypass {
            let frame_no = self.ed.fps().time_to_frame(self.ed.playhead);
            self.preview_stats.frame_shown(frame_no, playing);
        }
        let mut egui_renderer = rs.renderer.write();
        let tex_slot = if bypass { &mut self.preview_tex_cmp } else { &mut self.preview_tex };
        match *tex_slot {
            Some((id, g)) if g == generation => Some(id),
            Some((id, _)) => {
                egui_renderer.update_egui_texture_from_wgpu_texture(
                    &rs.device,
                    &view,
                    regina_render::wgpu::FilterMode::Linear,
                    id,
                );
                *tex_slot = Some((id, generation));
                Some(id)
            }
            None => {
                let id = egui_renderer.register_native_texture(
                    &rs.device,
                    &view,
                    regina_render::wgpu::FilterMode::Linear,
                );
                *tex_slot = Some((id, generation));
                Some(id)
            }
        }
    }

    pub(crate) fn preview_ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let avail = ui.available_rect_before_wrap();
        let controls_h = 40.0;
        let meter_w = 24.0;
        let area =
            Rect::from_min_max(avail.min, pos2(avail.max.x - meter_w, avail.max.y - controls_h))
                .shrink(8.0);
        let meter_rect = Rect::from_min_max(
            pos2(avail.max.x - meter_w + 2.0, area.top()),
            pos2(avail.max.x - 8.0, area.bottom()),
        );
        let s = &self.ed.project.settings;
        let (pw, ph) = (s.width as f32, s.height as f32);
        let ppp = ui.ctx().pixels_per_point();
        // Yakınlaştırma: None = sığdır; aksi halde 1 proje pikseli = zoom ekran pikseli
        let fit = match self.preview_zoom {
            Some(z) => (z / ppp).max(0.01),
            None => (area.width() / pw).min(area.height() / ph).max(0.01),
        };
        if self.preview_zoom.is_none() {
            self.preview_pan = egui::Vec2::ZERO;
        }
        let disp =
            Rect::from_center_size(area.center() + self.preview_pan, vec2(pw * fit, ph * fit));
        // Orta tuşla kaydırma
        let pan = ui.interact(area, ui.scope_id().with("preview-pan"), Sense::drag());
        if self.preview_zoom.is_some() && pan.dragged_by(egui::PointerButton::Middle) {
            self.preview_pan += pan.drag_delta();
        }

        // Çözünürlük: ekrandaki piksel sayısı kadar (gereğinden fazla render etme)
        let q = self.prefs.preview_quality;
        let mut scale = ((disp.width() * ppp) / pw).min(1.0) * q.factor();
        if q == PreviewQuality::Auto && self.playback.is_playing() && pw * ph > 2560.0 * 1440.0 {
            scale *= 0.5;
        }
        let scale = scale.clamp(0.05, 1.0);

        let painter = ui.painter_at(avail);
        painter.rect_filled(avail, 0, theme::bg_0());
        let two_up = self.tl.trim_preview;
        let cached = if self.compare == super::monitor::Compare::Off && two_up.is_none() {
            self.cached_preview(&ui.ctx().clone())
        } else {
            None
        };
        let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let Some((ta, tb)) = two_up {
            // İki görüntülü kırpma önizlemesi: çıkan ve giren kare yan yana
            let half = vec2(disp.width() * 0.5 - 4.0, disp.height() * 0.5 - 2.0);
            let left = Rect::from_center_size(
                pos2(disp.center().x - disp.width() * 0.25, disp.center().y),
                half,
            );
            let right = Rect::from_center_size(
                pos2(disp.center().x + disp.width() * 0.25, disp.center().y),
                half,
            );
            let a = self.render_preview_ex(frame, scale * 0.5, false, false, ta);
            let b = self.render_preview_ex(frame, scale * 0.5, true, false, tb);
            let fps = self.ed.fps();
            for (tex, r, t, label) in [(a, left, ta, tr("Çıkan")), (b, right, tb, tr("Giren"))] {
                painter.rect_filled(r, 0, Color32::BLACK);
                if let Some(tex) = tex {
                    painter.image(tex, r, full_uv, Color32::WHITE);
                }
                painter.rect_stroke(r, 0, Stroke::new(1.0, theme::accent()), StrokeKind::Outside);
                painter.text(
                    r.center_bottom() + vec2(0.0, 6.0),
                    Align2::CENTER_TOP,
                    format!("{label}  {}", regina_core::time::format_timecode(t, fps)),
                    FontId::monospace(12.0),
                    theme::text(),
                );
            }
            let diff = fps.time_to_frame(tb) - fps.time_to_frame(ta);
            painter.text(
                pos2(disp.center().x, left.bottom() + 26.0),
                Align2::CENTER_TOP,
                crate::i18n::trf("Fark: {} kare", &[&diff]),
                FontId::proportional(12.0),
                theme::text_dim(),
            );
            ui.ctx().request_repaint();
        }
        match self.compare {
            _ if two_up.is_some() => {}
            super::monitor::Compare::Off => {
                if let Some(tex) = cached.or_else(|| self.render_preview(frame, scale, false)) {
                    painter.image(tex, disp, full_uv, Color32::WHITE);
                }
            }
            super::monitor::Compare::Before => {
                if let Some(tex) = self.render_preview(frame, scale, true) {
                    painter.image(tex, disp, full_uv, Color32::WHITE);
                }
            }
            super::monitor::Compare::Split => {
                let k = self.compare_split;
                let after = self.render_preview(frame, scale, false);
                let before = self.render_preview(frame, scale, true);
                let split_x = disp.left() + disp.width() * k;
                if let Some(t) = before {
                    painter.image(
                        t,
                        Rect::from_min_max(disp.min, pos2(split_x, disp.bottom())),
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(k, 1.0)),
                        Color32::WHITE,
                    );
                }
                if let Some(t) = after {
                    painter.image(
                        t,
                        Rect::from_min_max(pos2(split_x, disp.top()), disp.max),
                        Rect::from_min_max(pos2(k, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
        }
        painter.rect_stroke(disp, 0, Stroke::new(1.0, theme::bg_3()), StrokeKind::Outside);
        if self.preview_incomplete {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
        }
        if self.ed.project.sequence.all_clips().next().is_none() {
            painter.text(
                disp.center(),
                Align2::CENTER_CENTER,
                tr("Medya içe aktarın ve zaman çizelgesine sürükleyin"),
                FontId::proportional(15.0),
                theme::text_dim(),
            );
        }
        self.preview_hovered = ui.rect_contains_pointer(area);
        self.last_canvas = Some((disp, fit));
        // İki görüntülü kırpma önizlemesinde tuval araçları gizlenir
        self.draw_placeholders(&painter, disp, fit);
        if two_up.is_none() {
            self.draw_overlays(&painter, disp);
            let guide_hover = self.guide_hit(area, disp, fit, ui.input(|i| i.pointer.hover_pos()));
            self.canvas_interaction(ui, disp, fit, guide_hover);
            self.guide_interaction(ui, area, disp, fit);
            self.rulers_and_guides(ui, area, disp, fit);
        }
        if self.compare == super::monitor::Compare::Split {
            self.compare_divider(ui, disp);
        }

        if self.perf_overlay {
            let st = self.renderer.as_ref().map(|r| r.stats()).unwrap_or_default();
            let txt = format!(
                "render {:.1} ms · {} geçiş · {} yükleme ({:.1} MB)\n{} decoder şeridi · önizleme {:.0}% · arka plan işi {}",
                st.cpu_ms,
                st.passes,
                st.uploads,
                st.upload_bytes as f64 / 1e6,
                self.frames.lane_count(),
                scale * 100.0,
                self.store.pending_jobs(),
            );
            painter.text(
                disp.left_top() + vec2(6.0, 6.0),
                Align2::LEFT_TOP,
                txt,
                FontId::monospace(11.0),
                theme::warning(),
            );
        }

        self.meter_strip(ui, meter_rect);
        // Kontroller
        let controls =
            Rect::from_min_max(pos2(avail.left(), avail.bottom() - controls_h), avail.max);
        let mut cui =
            ui.new_child(egui::UiBuilder::new().max_rect(controls.shrink2(vec2(8.0, 4.0))));
        self.transport_bar(&mut cui);
    }

    /// Oynatma kafasındaki boş şablon yer tutucuları: kesikli çerçeve ve "Medyayı buraya
    /// bırakın" etiketi (dışa aktarmada çizilmez).
    fn draw_placeholders(&self, painter: &egui::Painter, disp: Rect, fit: f32) {
        let t = self.ed.playhead;
        for c in self.ed.project.sequence.all_clips() {
            let Some(label) = &c.placeholder else { continue };
            if t < c.start || t >= c.end() {
                continue;
            }
            let Some(g) = super::canvas_tools::geo(&self.ed.project, c, t) else { continue };
            let pts: Vec<egui::Pos2> = (0..4)
                .map(|h| {
                    let p = g.canvas(g.handle(h, false));
                    egui::pos2(disp.left() + p.x * fit, disp.top() + p.y * fit)
                })
                .collect();
            let stroke = egui::Stroke::new(1.5, theme::accent());
            for i in 0..4 {
                let (a, b) = (pts[i], pts[(i + 1) % 4]);
                painter.extend(egui::Shape::dashed_line(&[a, b], stroke, 8.0, 5.0));
            }
            let center = egui::pos2(
                pts.iter().map(|p| p.x).sum::<f32>() / 4.0,
                pts.iter().map(|p| p.y).sum::<f32>() / 4.0,
            );
            painter.text(
                center - egui::vec2(0.0, 10.0),
                egui::Align2::CENTER_CENTER,
                crate::icons::IMPORT,
                egui::FontId::proportional(20.0),
                theme::accent(),
            );
            painter.text(
                center + egui::vec2(0.0, 12.0),
                egui::Align2::CENTER_CENTER,
                format!("{label} · {}", tr("Medyayı buraya bırakın")),
                egui::FontId::proportional(theme::SIZE_SMALL),
                theme::text(),
            );
        }
    }

    fn canvas_interaction(&mut self, ui: &mut Ui, disp: Rect, fit: f32, blocked: bool) {
        // Kılavuz çizgisinin üzerindeyken tuval sürükleme / tıklama başlatmaz (yalnızca çizer)
        let sense = if blocked { Sense::hover() } else { Sense::click_and_drag() };
        let resp = ui.interact(disp.expand(30.0), ui.scope_id().with("canvas"), sense);
        let painter = ui.painter_at(disp.expand(30.0));
        let pointer = ui.input(|i| i.pointer.interact_pos());

        // Maske çerçeveleri ve tutamaçları
        let masks = self.mask_overlays(disp, fit);
        let mstroke = Stroke::new(1.5, theme::warning());
        for mo in &masks {
            let n = mo.outline.len();
            for i in 0..n {
                painter.line_segment([mo.outline[i], mo.outline[(i + 1) % n]], mstroke);
            }
            painter.circle(mo.center, 5.0, Color32::from_black_alpha(120), mstroke);
            for (i, (hi, ho)) in mo.handles.iter().enumerate() {
                if let Some(a) = mo.points.get(i) {
                    let hs = Stroke::new(1.0, theme::warning().gamma_multiply(0.8));
                    painter.line_segment([*hi, *a], hs);
                    painter.line_segment([*a, *ho], hs);
                    painter.circle(*hi, 3.5, Color32::WHITE, hs);
                    painter.circle(*ho, 3.5, Color32::WHITE, hs);
                }
            }
            for p in &mo.points {
                painter.rect(
                    Rect::from_center_size(*p, vec2(8.0, 8.0)),
                    1,
                    theme::warning(),
                    Stroke::NONE,
                    StrokeKind::Inside,
                );
            }
        }
        self.alt_held = ui.input(|i| i.modifiers.alt);
        // Kalem aracı: tıklama nokta ekler, sürükleme eğri tutamacı çeker
        if let Some((pen_clip, pen_mask)) = self.pen_mask {
            if self.ed.primary_clip().is_none_or(|c| c.id != pen_clip) {
                self.pen_mask = None;
            } else {
                painter.text(
                    disp.center_top() + vec2(0.0, 8.0),
                    Align2::CENTER_TOP,
                    tr("Kalem: tıkla = nokta, sürükle = eğri, Esc = bitir"),
                    FontId::proportional(13.0),
                    theme::warning(),
                );
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                let start = if resp.drag_started() {
                    ui.input(|i| i.pointer.press_origin())
                } else if resp.clicked() {
                    resp.interact_pointer_pos()
                } else {
                    None
                };
                if let Some(origin) = start {
                    if let Some(np) =
                        self.screen_to_mask_point(pen_clip, pen_mask, origin, disp, fit)
                    {
                        let mut new_index = 0;
                        self.ed.apply(tr("Maske noktası"), |pr| {
                            if let Some(m) = pr
                                .sequence
                                .clip_mut(pen_clip)
                                .and_then(|c| c.masks.get_mut(pen_mask))
                            {
                                m.kind = MaskKind::Bezier;
                                m.handles.resize(m.points.len(), [GVec2::ZERO; 2]);
                                m.points.push(np);
                                m.handles.push([GVec2::ZERO; 2]);
                                new_index = m.points.len() - 1;
                            }
                            Ok(())
                        });
                        if resp.drag_started() {
                            self.canvas_drag = Some(CanvasDrag {
                                clip: pen_clip,
                                kind: CanvasDragKind::MaskHandle {
                                    mask: pen_mask,
                                    point: new_index,
                                    out: true,
                                },
                                origin,
                            });
                        }
                    }
                }
                if let (true, Some(drag), Some(p)) = (resp.dragged(), self.canvas_drag, pointer) {
                    if matches!(drag.kind, CanvasDragKind::MaskHandle { .. }) {
                        self.drag_mask(drag, p, disp, fit);
                    }
                }
                if resp.drag_stopped() {
                    self.canvas_drag = None;
                    self.ed.history.seal();
                }
                return;
            }
        }
        if resp.drag_started() {
            if let (Some(origin), Some(clip)) =
                (ui.input(|i| i.pointer.press_origin()), self.ed.primary_clip().cloned())
            {
                let local = (self.ed.playhead - clip.start).clamp_to(Time::ZERO, clip.duration);
                'masks: for mo in &masks {
                    for (pi, (hi, ho)) in mo.handles.iter().enumerate() {
                        for (pos, out) in [(*ho, true), (*hi, false)] {
                            if pos.distance(origin) < 6.0 {
                                self.canvas_drag = Some(CanvasDrag {
                                    clip: clip.id,
                                    kind: CanvasDragKind::MaskHandle {
                                        mask: mo.index,
                                        point: pi,
                                        out,
                                    },
                                    origin,
                                });
                                break 'masks;
                            }
                        }
                    }
                    if let Some(pi) = mo.points.iter().position(|p| p.distance(origin) < 8.0) {
                        self.canvas_drag = Some(CanvasDrag {
                            clip: clip.id,
                            kind: CanvasDragKind::MaskPoint { mask: mo.index, point: pi },
                            origin,
                        });
                        break;
                    }
                    if mo.center.distance(origin) < 9.0 {
                        let start = clip.masks[mo.index].center.eval(local);
                        self.canvas_drag = Some(CanvasDrag {
                            clip: clip.id,
                            kind: CanvasDragKind::MaskCenter { mask: mo.index, start },
                            origin,
                        });
                        break;
                    }
                }
            }
        }
        if let (true, Some(drag), Some(p)) = (resp.dragged(), self.canvas_drag, pointer) {
            if let CanvasDragKind::MaskCenter { .. }
            | CanvasDragKind::MaskPoint { .. }
            | CanvasDragKind::MaskHandle { .. } = drag.kind
            {
                self.drag_mask(drag, p, disp, fit);
                if resp.drag_stopped() {
                    self.canvas_drag = None;
                }
                return;
            }
        }
        if self.canvas_drag.is_some_and(|d| {
            matches!(
                d.kind,
                CanvasDragKind::MaskCenter { .. }
                    | CanvasDragKind::MaskPoint { .. }
                    | CanvasDragKind::MaskHandle { .. }
            )
        }) {
            if resp.drag_stopped() {
                self.canvas_drag = None;
                self.ed.history.seal();
            }
            return;
        }

        // Hareket yolundaki keyframe noktaları tutamaçlardan önce yakalanır
        if resp.drag_started() && self.canvas_drag.is_none() {
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                self.try_start_path_drag(origin);
            }
        }
        let over = self.transform_gizmo(ui, &resp, &painter, disp, fit);
        if resp.drag_stopped() {
            self.canvas_drag = None;
            self.canvas_drag_start = None;
            self.ed.history.seal();
        }
        // Alt+tık hareket yolu keyframe'inde: yumuşak eğri ↔ köşe
        if resp.clicked() && self.alt_held {
            if let Some(p) = resp.interact_pointer_pos() {
                if let Some(key) =
                    self.path_keys.iter().find(|(_, s, _)| s.distance(p) < 7.0).map(|k| k.0)
                {
                    self.toggle_path_smooth(key);
                    return;
                }
            }
        }
        if resp.clicked() && !over {
            // Tıklanan noktadaki en üst klibi seç
            if let Some(p) = resp.interact_pointer_pos() {
                let t = self.ed.playhead;
                let seq = &self.ed.project.sequence;
                let mut hit = None;
                for track in seq.video_tracks.iter().rev() {
                    if !seq.video_track_visible(track) {
                        continue;
                    }
                    if let Some(c) = track.clip_at(t) {
                        if let Some((m, size)) = eval::clip_bounds(&self.ed.project, c, t) {
                            if point_in_quad(p, &quad(m, size, disp, fit)) {
                                hit = Some(c.id);
                                break;
                            }
                        }
                    }
                }
                match hit {
                    Some(id) => self.ed.select_only(id),
                    None => self.ed.selection.clear(),
                }
            }
        }
        resp.context_menu(|ui| {
            let has_sel = self.ed.primary_clip().is_some_and(|c| c.is_visual());
            ui.add_enabled_ui(has_sel, |ui| {
                if ui
                    .add(
                        egui::Button::new(tr("Kırpma kipi"))
                            .shortcut_text(self.keymap.hint(crate::keymap::Cmd::CropTool)),
                    )
                    .clicked()
                {
                    self.toggle_crop_mode();
                    ui.close();
                }
                if ui.button(tr("Dönüşümü sıfırla")).clicked() {
                    let ids = self.ed.selection.clone();
                    self.ed.apply(tr("Dönüşümü sıfırla"), |p| {
                        for id in &ids {
                            if let Some(c) = p.sequence.clip_mut(*id) {
                                c.transform = regina_core::Transform::default();
                            }
                        }
                        Ok(())
                    });
                    ui.close();
                }
            });
            ui.separator();
            ui.menu_button(tr("Kaplamalar"), |ui| self.overlays_menu(ui));
            if ui.button(tr("Kare olarak kaydet…")).clicked() {
                self.export_frame();
                ui.close();
            }
            if ui.button(tr("Kareyi kütüphaneye ekle")).clicked() {
                self.capture_frame_to_library();
                ui.close();
            }
        });
        if resp.double_clicked() && self.crop_mode.is_some() {
            // Kırpma kipinden çift tıkla çık
            self.toggle_crop_mode();
        } else if resp.double_clicked() {
            let ph = self.ed.primary_clip().filter(|c| c.placeholder.is_some()).map(|c| c.id);
            if let Some(id) = ph {
                // Şablon yer tutucusu: dosya seçtir ve yerleştir
                if let Some(path) = crate::fsdialog::FileDialog::new().pick_file() {
                    self.fill_placeholders(vec![id], vec![path]);
                }
            } else if self.ed.primary_clip().is_some_and(|c| c.is_text()) {
                // Metin klibinde metin kutusuna odaklan
                self.focus_text_edit = true;
            }
        }
    }
}

/// Önizlemede çizilecek bir maske.
pub struct MaskOverlay {
    pub index: usize,
    pub outline: Vec<Pos2>,
    pub center: Pos2,
    pub points: Vec<Pos2>,
    /// Bezier tutamaçları (giriş, çıkış) ekran konumu.
    pub handles: Vec<(Pos2, Pos2)>,
}

/// Maske uzayından (içerik kesri) katman pikseline: döndürme merkez etrafında.
fn mask_px(m: &Mask, center: GVec2, size: GVec2, frac: GVec2, content: GVec2) -> GVec2 {
    let _ = (m, size);
    let c = center * content;
    let d = frac * content - c;
    let (s, co) = m.rotation.to_radians().sin_cos();
    c + GVec2::new(d.x * co - d.y * s, d.x * s + d.y * co)
}

/// Çokgen noktasının görüntülenen kesri.
fn poly_frac(p: GVec2, center: GVec2, size: GVec2) -> GVec2 {
    center + (p - GVec2::splat(0.5)) * (size / 0.6)
}

impl ReginaApp {
    fn mask_overlays(&self, disp: Rect, fit: f32) -> Vec<MaskOverlay> {
        let Some(c) = self.ed.primary_clip() else { return Vec::new() };
        if c.masks.is_empty() || self.ed.selection.len() != 1 {
            return Vec::new();
        }
        let t = self.ed.playhead;
        if !c.contains(t) {
            return Vec::new();
        }
        let Some((m, content)) = eval::clip_bounds(&self.ed.project, c, t) else {
            return Vec::new();
        };
        let local = (t - c.start).clamp_to(Time::ZERO, c.duration);
        let to_screen = |v: GVec2| {
            let p = m.transform_point2(v);
            pos2(disp.left() + p.x * fit, disp.top() + p.y * fit)
        };
        c.masks
            .iter()
            .enumerate()
            .map(|(index, mk)| {
                let center = mk.center.eval(local);
                let size = mk.size.eval(local);
                let half = size * 0.5;
                let frac_pts: Vec<GVec2> = match mk.kind {
                    MaskKind::Rectangle => vec![
                        center - half,
                        center + GVec2::new(half.x, -half.y),
                        center + half,
                        center + GVec2::new(-half.x, half.y),
                    ],
                    MaskKind::Ellipse => (0..48)
                        .map(|i| {
                            let a = i as f32 / 48.0 * std::f32::consts::TAU;
                            center + GVec2::new(a.cos() * half.x, a.sin() * half.y)
                        })
                        .collect(),
                    MaskKind::Polygon => {
                        mk.points.iter().map(|p| poly_frac(*p, center, size)).collect()
                    }
                    MaskKind::Bezier => {
                        // Her parça 16 örnekle düzleştirilir
                        let n = mk.points.len();
                        let mut v = Vec::new();
                        for i in 0..n {
                            let j = (i + 1) % n;
                            let a = mk.points[i];
                            let b = mk.points[j];
                            let p1 = a + mk.handles.get(i).map(|h| h[1]).unwrap_or_default();
                            let p2 = b + mk.handles.get(j).map(|h| h[0]).unwrap_or_default();
                            for s in 0..16 {
                                let t = s as f32 / 16.0;
                                let mt = 1.0 - t;
                                let q = a * (mt * mt * mt)
                                    + p1 * (3.0 * mt * mt * t)
                                    + p2 * (3.0 * mt * t * t)
                                    + b * (t * t * t);
                                v.push(poly_frac(q, center, size));
                            }
                        }
                        v
                    }
                };
                let outline: Vec<Pos2> = frac_pts
                    .iter()
                    .map(|f| to_screen(mask_px(mk, center, size, *f, content)))
                    .collect();
                let scr = |p: GVec2| {
                    to_screen(mask_px(mk, center, size, poly_frac(p, center, size), content))
                };
                let points = match mk.kind {
                    MaskKind::Polygon => outline.clone(),
                    MaskKind::Bezier => mk.points.iter().map(|p| scr(*p)).collect(),
                    _ => Vec::new(),
                };
                let handles = if mk.kind == MaskKind::Bezier {
                    mk.points
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let h = mk.handles.get(i).copied().unwrap_or_default();
                            (scr(*p + h[0]), scr(*p + h[1]))
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                MaskOverlay { index, outline, center: to_screen(center * content), points, handles }
            })
            .collect()
    }

    fn drag_mask(&mut self, drag: CanvasDrag, p: Pos2, disp: Rect, fit: f32) {
        let id = drag.clip;
        let Some(c) = self.ed.project.sequence.clip(id).cloned() else { return };
        let t = self.ed.playhead;
        let Some((m, content)) = eval::clip_bounds(&self.ed.project, &c, t) else { return };
        let inv = m.inverse();
        let to_frac = |s: Pos2| {
            let pp = GVec2::new((s.x - disp.left()) / fit, (s.y - disp.top()) / fit);
            inv.transform_point2(pp) / content.max(GVec2::ONE)
        };
        let local = (t - c.start).clamp_to(Time::ZERO, c.duration);
        match drag.kind {
            CanvasDragKind::MaskCenter { mask, start } => {
                let d = to_frac(p) - to_frac(drag.origin);
                self.ed.apply_coalesced(tr("Maske konumu"), key_of(id, "mask-center"), |pr| {
                    if let Some(m) = pr.sequence.clip_mut(id).and_then(|c| c.masks.get_mut(mask)) {
                        m.center.set(local, start + d);
                    }
                });
            }
            CanvasDragKind::MaskPoint { mask, point } => {
                let Some(mk) = c.masks.get(mask) else { return };
                let center = mk.center.eval(local);
                let size = mk.size.eval(local);
                // Döndürmeyi geri al (piksel uzayında)
                let px = to_frac(p) * content;
                let cpx = center * content;
                let (s, co) = (-mk.rotation.to_radians()).sin_cos();
                let d = px - cpx;
                let un = cpx + GVec2::new(d.x * co - d.y * s, d.x * s + d.y * co);
                let frac = un / content.max(GVec2::ONE);
                let np = (frac - center) / (size / 0.6).max(GVec2::splat(1e-4)) + GVec2::splat(0.5);
                self.ed.apply_coalesced(tr("Maske noktası"), key_of(id, "mask-point"), |pr| {
                    if let Some(m) = pr.sequence.clip_mut(id).and_then(|c| c.masks.get_mut(mask)) {
                        if let Some(pt) = m.points.get_mut(point) {
                            *pt = np;
                        }
                    }
                });
            }
            CanvasDragKind::MaskHandle { mask, point, out } => {
                let Some(np) = self.screen_to_mask_point(id, mask, p, disp, fit) else { return };
                let corner = self.alt_held;
                self.ed.apply_coalesced(tr("Maske tutamacı"), key_of(id, "mask-handle"), |pr| {
                    if let Some(m) = pr.sequence.clip_mut(id).and_then(|c| c.masks.get_mut(mask)) {
                        m.handles.resize(m.points.len(), [GVec2::ZERO; 2]);
                        if let (Some(a), Some(h)) =
                            (m.points.get(point).copied(), m.handles.get_mut(point))
                        {
                            let d = np - a;
                            let (me, other) = if out { (1, 0) } else { (0, 1) };
                            h[me] = d;
                            if !corner {
                                h[other] = -d;
                            }
                        }
                    }
                });
            }
            _ => {}
        }
    }

    /// Ekran noktasını maskenin nokta uzayına (0..1, döndürme ve merkez / boyut çözülmüş)
    /// çevirir.
    fn screen_to_mask_point(
        &self,
        id: ClipId,
        mask: usize,
        p: Pos2,
        disp: Rect,
        fit: f32,
    ) -> Option<GVec2> {
        let c = self.ed.project.sequence.clip(id)?;
        let t = self.ed.playhead;
        let (m, content) = eval::clip_bounds(&self.ed.project, c, t)?;
        let inv = m.inverse();
        let pp = GVec2::new((p.x - disp.left()) / fit, (p.y - disp.top()) / fit);
        let px = inv.transform_point2(pp);
        let local = (t - c.start).clamp_to(Time::ZERO, c.duration);
        let mk = c.masks.get(mask)?;
        let center = mk.center.eval(local);
        let size = mk.size.eval(local);
        let cpx = center * content;
        let (s, co) = (-mk.rotation.to_radians()).sin_cos();
        let d = px - cpx;
        let un = cpx + GVec2::new(d.x * co - d.y * s, d.x * s + d.y * co);
        let frac = un / content.max(GVec2::ONE);
        Some((frac - center) / (size / 0.6).max(GVec2::splat(1e-4)) + GVec2::splat(0.5))
    }
}

fn quad(m: Affine2, size: GVec2, disp: Rect, fit: f32) -> [Pos2; 4] {
    let to_screen = |v: GVec2| {
        let p = m.transform_point2(v);
        pos2(disp.left() + p.x * fit, disp.top() + p.y * fit)
    };
    [
        to_screen(GVec2::ZERO),
        to_screen(GVec2::new(size.x, 0.0)),
        to_screen(size),
        to_screen(GVec2::new(0.0, size.y)),
    ]
}

pub(crate) fn point_in_quad(p: Pos2, q: &[Pos2; 4]) -> bool {
    let mut sign = 0.0f32;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if cross.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}
