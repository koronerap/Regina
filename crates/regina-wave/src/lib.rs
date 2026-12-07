//! # regina-wave
//!
//! Ses düzenleyicisinin belge modeli (Faz 11): çok kanallı, örnek hassasiyetinde dalga formu
//! belgesi. Arayüzden bağımsızdır; uygulama, komut satırı ve ajanlar aynı modeli kullanır.
//!
//! - Örnekler kanal başına [`samples::Samples`] içinde, değişmez parçalar halinde (`Arc`):
//!   belge kopyası ucuzdur, geri alma geçmişi anlık görüntülerle çalışır.
//! - Bütün düzenlemeler serileşebilir [`command::WaveCommand`] komutlarıdır (K12).
//! - Zamanlar komutlarda saniye, modelde kare (örnek çifti değil, kanal başına örnek) olarak
//!   tutulur.

pub mod command;
pub mod file;
pub mod measure;
pub mod ops;
pub mod render;
pub mod samples;
pub mod spectrum;

use samples::Samples;
use serde::{Deserialize, Serialize};

/// En çok kanal sayısı.
pub const MAX_CHANNELS: usize = 8;
/// Desteklenen örnekleme hızları aralığı.
pub const MIN_RATE: u32 = 8_000;
pub const MAX_RATE: u32 = 384_000;

/// İşaretçi / bölge kimliği.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MarkerId(pub uuid::Uuid);

impl MarkerId {
    pub fn new() -> Self {
        MarkerId(uuid::Uuid::new_v4())
    }
}

impl Default for MarkerId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for MarkerId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// İşaretçi (`end` yoksa) ya da bölge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: MarkerId,
    pub name: String,
    /// Kare.
    pub start: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
}

impl Marker {
    pub fn is_region(&self) -> bool {
        self.end.is_some()
    }
}

/// Dalga formu belgesi.
#[derive(Clone, Debug, PartialEq)]
pub struct WaveDoc {
    pub name: String,
    pub sample_rate: u32,
    /// Kanal başına örnekler; hepsi aynı uzunlukta.
    pub channels: Vec<Samples>,
    /// Başlangıca göre sıralı.
    pub markers: Vec<Marker>,
    /// Yıkıcı olmayan efekt rafı: oynatmada canlı duyulur, dışa aktarmada işlenir,
    /// "Rafı uygula" ile örneklere yazılır.
    pub rack: Vec<regina_core::AudioEffect>,
}

impl WaveDoc {
    /// `frames` uzunluğunda sessiz belge.
    pub fn new(name: impl Into<String>, sample_rate: u32, channels: usize, frames: usize) -> Self {
        let n = channels.clamp(1, MAX_CHANNELS);
        WaveDoc {
            name: name.into(),
            sample_rate: sample_rate.clamp(MIN_RATE, MAX_RATE),
            channels: (0..n).map(|_| Samples::silence(frames)).collect(),
            markers: Vec::new(),
            rack: Vec::new(),
        }
    }

    /// İç içe (interleaved) örneklerden belge.
    pub fn from_interleaved(
        name: impl Into<String>,
        sample_rate: u32,
        channels: usize,
        data: &[f32],
    ) -> Self {
        let n = channels.clamp(1, MAX_CHANNELS);
        let frames = data.len() / n;
        let chans = (0..n)
            .map(|c| Samples::from_vec((0..frames).map(|f| data[f * n + c]).collect()))
            .collect();
        WaveDoc {
            name: name.into(),
            sample_rate: sample_rate.clamp(MIN_RATE, MAX_RATE),
            channels: chans,
            markers: Vec::new(),
            rack: Vec::new(),
        }
    }

    /// Kanal başına örnek sayısı.
    pub fn frames(&self) -> usize {
        self.channels.first().map(|c| c.len()).unwrap_or(0)
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }

    pub fn duration_secs(&self) -> f64 {
        self.frames() as f64 / self.sample_rate as f64
    }

    /// Saniyeyi kareye çevirir (belgenin içine sıkıştırılır).
    pub fn frame_at(&self, secs: f64) -> usize {
        let f = (secs.max(0.0) * self.sample_rate as f64).round();
        (f as usize).min(self.frames())
    }

    pub fn secs(&self, frame: usize) -> f64 {
        frame as f64 / self.sample_rate as f64
    }

    /// `[start, end)` aralığı iç içe.
    pub fn interleaved(&self, start: usize, end: usize) -> Vec<f32> {
        let n = self.channels.len();
        let parts: Vec<Vec<f32>> = self.channels.iter().map(|c| c.read(start, end)).collect();
        let frames = parts.first().map(|p| p.len()).unwrap_or(0);
        let mut out = vec![0.0; frames * n];
        for (c, p) in parts.iter().enumerate() {
            for (f, v) in p.iter().enumerate() {
                out[f * n + c] = *v;
            }
        }
        out
    }

    /// İşaretçileri sıralar ve belgenin dışına taşanları kırpar.
    pub fn tidy_markers(&mut self) {
        let len = self.frames() as u64;
        for m in &mut self.markers {
            m.start = m.start.min(len);
            if let Some(e) = &mut m.end {
                *e = (*e).clamp(m.start, len);
            }
        }
        self.markers.sort_by_key(|m| (m.start, m.end));
    }

    pub fn marker(&self, id: MarkerId) -> Option<&Marker> {
        self.markers.iter().find(|m| m.id == id)
    }

    pub fn memory_bytes(&self) -> usize {
        self.channels.iter().map(|c| c.memory_bytes()).sum()
    }

    /// Rafta etkin efekt var mı.
    pub fn has_rack(&self) -> bool {
        self.rack.iter().any(|e| e.enabled)
    }

    /// Raf işlenmiş kopya (dışa aktarma); raf boşsa kopya değişmez. Eklentiler atlanır.
    pub fn rendered(&self) -> WaveDoc {
        let mut d = self.clone();
        if self.has_rack() {
            let all = ops::chans(&d, None);
            let rack = std::mem::take(&mut d.rack);
            let n = d.frames();
            ops::apply_chain(&mut d, 0, n, &all, &rack, None);
        }
        d.rack.clear();
        d
    }

    /// Bölümü yeni belge olarak kopyalar (pano, bölge dışa aktarma).
    pub fn slice(&self, start: usize, end: usize) -> WaveDoc {
        let end = end.min(self.frames());
        let start = start.min(end);
        let mut d = WaveDoc {
            name: self.name.clone(),
            sample_rate: self.sample_rate,
            channels: self.channels.iter().map(|c| Samples::from_vec(c.read(start, end))).collect(),
            markers: Vec::new(),
            rack: self.rack.clone(),
        };
        for m in &self.markers {
            let s = m.start as usize;
            if s >= start && s < end {
                let mut m = m.clone();
                m.start -= start as u64;
                m.end = m.end.map(|e| (e.min(end as u64)) - start as u64);
                d.markers.push(m);
            }
        }
        d
    }

    /// Kanal adı ("Sol", "Sağ", "Kanal 3"…).
    pub fn channel_name(&self, i: usize) -> String {
        match (self.channels.len(), i) {
            (1, _) => "Mono".into(),
            (2, 0) => "Sol".into(),
            (2, 1) => "Sağ".into(),
            (_, i) => format!("Kanal {}", i + 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleave_roundtrip() {
        let data: Vec<f32> = (0..20).map(|i| i as f32).collect();
        let d = WaveDoc::from_interleaved("t", 48_000, 2, &data);
        assert_eq!(d.frames(), 10);
        assert_eq!(d.channels[1].get(3), 7.0);
        assert_eq!(d.interleaved(0, 10), data);
        assert_eq!(d.frame_at(1.0), 10);
        assert_eq!(d.frame_at(0.0001), 5);
    }
}
