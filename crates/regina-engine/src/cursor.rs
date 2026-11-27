//! Ekran kaydı imleç verisi (kayıt sırasında yazılan JSON yan dosyası).

use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CursorSample {
    /// Kayıt başından saniye.
    pub t: f64,
    /// Kaydedilen görüntü pikseli cinsinden konum.
    pub x: f32,
    pub y: f32,
    /// Sol tuş basılı mı.
    pub down: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CursorTrack {
    pub width: u32,
    pub height: u32,
    pub samples: Vec<CursorSample>,
}

impl CursorTrack {
    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text)
    }

    /// `t` anındaki imleç konumu (enterpolasyonlu).
    pub fn position(&self, t: f64) -> Option<Vec2> {
        let s = &self.samples;
        if s.is_empty() {
            return None;
        }
        let i = s.partition_point(|x| x.t <= t);
        if i == 0 {
            return Some(Vec2::new(s[0].x, s[0].y));
        }
        if i >= s.len() {
            let l = s[s.len() - 1];
            return Some(Vec2::new(l.x, l.y));
        }
        let (a, b) = (s[i - 1], s[i]);
        let f = ((t - a.t) / (b.t - a.t).max(1e-6)).clamp(0.0, 1.0) as f32;
        Some(Vec2::new(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f))
    }

    /// `t`'den önceki `window` saniye içindeki tıklamalar: (tıklama zamanı, konum).
    pub fn recent_clicks(&self, t: f64, window: f64) -> Vec<(f64, Vec2)> {
        let mut out = Vec::new();
        let mut prev_down = false;
        for s in &self.samples {
            if s.t > t {
                break;
            }
            if s.down && !prev_down && s.t >= t - window {
                out.push((s.t, Vec2::new(s.x, s.y)));
            }
            prev_down = s.down;
        }
        out
    }
}
