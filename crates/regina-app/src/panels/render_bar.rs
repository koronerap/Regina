//! Önizleme render önbelleği: komutlar, oynatmada önbellekten gösterim ve cetvel üzerindeki
//! render çubuğu (yeşil = önbellekte, kırmızı = ağır, render önerilir).

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::theme;
use egui::{Color32, Rect, pos2};
use regina_core::*;
use regina_engine::render_cache::{CacheJob, frame_signature, is_heavy, start_cache_render};

#[derive(Default)]
pub struct CacheState {
    pub job: Option<CacheJob>,
    /// Gösterilen önbellek karesi (anahtar, doku).
    tex: Option<(u64, egui::TextureHandle)>,
    /// Çubuk önbelleği: (kimlik, [(x0, x1, durum)]).
    bar: Option<(u64, Vec<(f32, f32, u8)>)>,
}

impl ReginaApp {
    /// Giriş/çıkış aralığını (yoksa tümünü) önbelleğe render eder.
    pub(crate) fn render_preview_range(&mut self, all: bool) {
        if self.cache.job.as_ref().is_some_and(|j| !j.is_finished()) {
            return;
        }
        let Some((device, queue)) = self.gpu.clone() else {
            self.toasts.warn(tr("GPU yok: önizleme render edilemiyor"));
            return;
        };
        let range = if self.ed.in_point.is_some() || self.ed.out_point.is_some() {
            self.ed.range()
        } else {
            (Time::ZERO, self.ed.duration())
        };
        self.cache.job = Some(start_cache_render(
            self.ed.arc(),
            range,
            all,
            device,
            queue,
            self.render_cache.clone(),
        ));
        self.cache.bar = None;
    }

    pub(crate) fn clear_render_cache(&mut self) {
        self.render_cache.clear();
        self.cache.bar = None;
        self.cache.tex = None;
        self.toasts.info(tr("Önizleme önbelleği temizlendi"));
    }

    /// Oynatma sırasında karenin önbellekte olup olmadığına bakar; varsa dokusunu döndürür.
    pub(crate) fn cached_preview(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if !self.playback.is_playing() || self.render_cache.is_empty() {
            return None;
        }
        let key = frame_signature(&self.ed.project, self.ed.playhead);
        if let Some((k, t)) = &self.cache.tex {
            if *k == key {
                return Some(t.id());
            }
        }
        let f = self.render_cache.load(key)?;
        let img = egui::ColorImage::from_rgba_unmultiplied(
            [f.width as usize, f.height as usize],
            &f.data,
        );
        match &mut self.cache.tex {
            Some((k, t)) => {
                t.set(img, egui::TextureOptions::LINEAR);
                *k = key;
            }
            None => {
                let t = ctx.load_texture("regina-cache-frame", img, egui::TextureOptions::LINEAR);
                self.cache.tex = Some((key, t));
            }
        }
        self.cache.tex.as_ref().map(|(_, t)| t.id())
    }

    /// Cetvelin altına render durum çubuğunu çizer.
    pub(crate) fn draw_render_bar(&mut self, painter: &egui::Painter, ruler: &Rect) {
        if let Some(j) = &self.cache.job {
            if j.is_finished() {
                self.cache.job = None;
                self.cache.bar = None;
            } else {
                painter.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        let progress = self.cache.job.as_ref().map(|j| (j.progress() * 20.0) as u64).unwrap_or(0);
        let id = self.ed.generation()
            ^ (self.tl.scroll_secs.to_bits()).rotate_left(7)
            ^ (self.tl.px_per_sec.to_bits() as u64).rotate_left(29)
            ^ (self.render_cache.len() as u64).rotate_left(41)
            ^ (ruler.width().to_bits() as u64).rotate_left(53)
            ^ progress;
        if self.cache.bar.as_ref().is_none_or(|(k, _)| *k != id) {
            let mut segs: Vec<(f32, f32, u8)> = Vec::new();
            let dur = self.ed.duration();
            let step_px = 4.0f32;
            let mut x = ruler.left();
            while x < ruler.right() {
                let t = Time::from_seconds(
                    self.tl.scroll_secs + ((x - ruler.left()) / self.tl.px_per_sec) as f64,
                );
                if t >= dur {
                    break;
                }
                let st = if self.render_cache.contains(frame_signature(&self.ed.project, t)) {
                    2
                } else if is_heavy(&self.ed.project, t) {
                    1
                } else {
                    0
                };
                match segs.last_mut() {
                    Some(l) if l.2 == st && (l.1 - x).abs() < 0.5 => l.1 = x + step_px,
                    _ => segs.push((x, x + step_px, st)),
                }
                x += step_px;
            }
            self.cache.bar = Some((id, segs));
        }
        let y = ruler.bottom() - 3.0;
        if let Some((_, segs)) = &self.cache.bar {
            for (x0, x1, st) in segs {
                let col = match st {
                    2 => theme::success(),
                    1 => Color32::from_rgb(200, 70, 60),
                    _ => continue,
                };
                painter.rect_filled(
                    Rect::from_min_max(pos2(*x0, y), pos2(x1.min(ruler.right()), ruler.bottom())),
                    0,
                    col,
                );
            }
        }
    }
}
