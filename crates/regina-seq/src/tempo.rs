//! Tempo ve ölçü haritası.
//!
//! Vuruş (beat) birimi dörtlük notadır. Her nokta kendi vuruşundan itibaren geçerli tempoyu ve
//! ölçü işaretini belirler (basamaklı tempo; rampa yok). Ölçü değişiklikleri ölçü başlarında
//! olmalıdır; değilse sonraki ölçü yeni işaretle başlar.

use serde::{Deserialize, Serialize};

/// Bir tempo / ölçü noktası.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoPoint {
    /// Dörtlük cinsinden konum (≥ 0).
    pub beat: f64,
    pub bpm: f64,
    /// Ölçü işareti: pay / payda (ör. 3 / 4, 6 / 8).
    #[serde(default = "four")]
    pub num: u8,
    #[serde(default = "four")]
    pub den: u8,
}

fn four() -> u8 {
    4
}

impl TempoPoint {
    /// Ölçü başına dörtlük sayısı.
    pub fn quarters_per_bar(&self) -> f64 {
        self.num.max(1) as f64 * 4.0 / self.den.max(1) as f64
    }
}

pub const MIN_BPM: f64 = 10.0;
pub const MAX_BPM: f64 = 999.0;

/// Tempo haritası (ilk nokta her zaman 0. vuruşta).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoMap {
    pub points: Vec<TempoPoint>,
}

impl Default for TempoMap {
    fn default() -> Self {
        TempoMap::new(120.0, 4, 4)
    }
}

/// Ölçü / vuruş gösterimi.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarBeat {
    /// 1'den başlar.
    pub bar: i64,
    /// Ölçü içindeki vuruş (paydanın birimiyle, 1'den başlar).
    pub beat: i64,
    /// Vuruş içindeki kesir (0..1).
    pub frac: f64,
    pub num: u8,
    pub den: u8,
}

impl BarBeat {
    /// "5.3.240" biçimi (tik: vuruşun 960'ta biri).
    pub fn label(&self) -> String {
        format!("{}.{}.{:03}", self.bar, self.beat, (self.frac * 960.0).floor() as i64)
    }
}

impl TempoMap {
    pub fn new(bpm: f64, num: u8, den: u8) -> Self {
        TempoMap {
            points: vec![TempoPoint { beat: 0.0, bpm: bpm.clamp(MIN_BPM, MAX_BPM), num, den }],
        }
    }

    /// Noktaları sıralar, geçersizleri düzeltir; ilk nokta 0. vuruşta olur.
    pub fn tidy(&mut self) {
        for p in &mut self.points {
            p.bpm = if p.bpm.is_finite() { p.bpm.clamp(MIN_BPM, MAX_BPM) } else { 120.0 };
            p.beat = if p.beat.is_finite() { p.beat.max(0.0) } else { 0.0 };
            p.num = p.num.clamp(1, 32);
            p.den = match p.den {
                1 | 2 | 4 | 8 | 16 | 32 => p.den,
                _ => 4,
            };
        }
        self.points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        self.points.dedup_by(|b, a| (a.beat - b.beat).abs() < 1e-9);
        if self.points.is_empty() {
            *self = TempoMap::default();
        }
        self.points[0].beat = 0.0;
    }

    /// `beat` konumunda geçerli nokta.
    pub fn at_beat(&self, beat: f64) -> &TempoPoint {
        let i = self.points.partition_point(|p| p.beat <= beat).saturating_sub(1);
        &self.points[i]
    }

    pub fn bpm_at_beat(&self, beat: f64) -> f64 {
        self.at_beat(beat).bpm
    }

    /// Vuruşun saniyesi.
    pub fn secs_at_beat(&self, beat: f64) -> f64 {
        let mut t = 0.0;
        for (i, p) in self.points.iter().enumerate() {
            let next = self.points.get(i + 1).map(|n| n.beat).unwrap_or(f64::INFINITY);
            if beat <= next || i + 1 == self.points.len() {
                return t + (beat - p.beat) * 60.0 / p.bpm;
            }
            t += (next - p.beat) * 60.0 / p.bpm;
        }
        beat * 0.5
    }

    /// Saniyenin vuruşu.
    pub fn beat_at_secs(&self, secs: f64) -> f64 {
        let mut t = 0.0;
        for (i, p) in self.points.iter().enumerate() {
            let next = self.points.get(i + 1).map(|n| n.beat);
            let seg = next.map(|n| (n - p.beat) * 60.0 / p.bpm);
            match seg {
                Some(d) if secs > t + d => t += d,
                _ => return p.beat + (secs - t) * p.bpm / 60.0,
            }
        }
        secs * 2.0
    }

    pub fn samples_at_beat(&self, beat: f64, rate: u32) -> i64 {
        (self.secs_at_beat(beat) * rate as f64).round() as i64
    }

    pub fn beat_at_samples(&self, pos: i64, rate: u32) -> f64 {
        self.beat_at_secs(pos as f64 / rate.max(1) as f64)
    }

    /// Ölçü başlarının vuruşları ve ölçü uzunluğu: (ölçü no (1'den), başlangıç vuruşu,
    /// ölçü uzunluğu (dörtlük)). `beat_end`e kadar.
    pub fn bars(&self, beat_end: f64) -> Vec<(i64, f64, f64)> {
        let mut out = Vec::new();
        let mut bar = 1i64;
        for (i, p) in self.points.iter().enumerate() {
            let q = p.quarters_per_bar();
            let next = self.points.get(i + 1).map(|n| n.beat).unwrap_or(f64::INFINITY);
            let mut b = p.beat;
            // Önceki işaret ölçüyü tamamlamadıysa bu nokta yeni ölçü başlatır
            while b < next - 1e-9 && b <= beat_end {
                out.push((bar, b, q));
                bar += 1;
                b += q;
                if out.len() > 100_000 {
                    return out;
                }
            }
        }
        out
    }

    /// Vuruş konumunun ölçü / vuruş gösterimi.
    pub fn bar_beat(&self, beat: f64) -> BarBeat {
        let beat = beat.max(0.0);
        let mut bar = 1i64;
        for (i, p) in self.points.iter().enumerate() {
            let q = p.quarters_per_bar();
            let next = self.points.get(i + 1).map(|n| n.beat).unwrap_or(f64::INFINITY);
            if beat < next || i + 1 == self.points.len() {
                let rel = beat - p.beat;
                let bars_in = (rel / q + 1e-9).floor();
                let within = (rel - bars_in * q).max(0.0);
                // Vuruş birimi paydanın notası
                let unit = 4.0 / p.den.max(1) as f64;
                let bt = within / unit;
                return BarBeat {
                    bar: bar + bars_in as i64,
                    beat: bt.floor() as i64 + 1,
                    frac: bt.fract(),
                    num: p.num,
                    den: p.den,
                };
            }
            let len = next - p.beat;
            bar += (len / q - 1e-9).ceil().max(0.0) as i64;
        }
        BarBeat { bar, beat: 1, frac: 0.0, num: 4, den: 4 }
    }

    /// 1'den başlayan (kesirli olabilir) ölçünün vuruşu.
    pub fn beat_at_bar(&self, bar: f64) -> f64 {
        let target = (bar - 1.0).max(0.0);
        let mut acc = 0.0;
        for (i, p) in self.points.iter().enumerate() {
            let q = p.quarters_per_bar();
            let next = self.points.get(i + 1).map(|n| n.beat);
            match next {
                Some(n) => {
                    let bars_here = ((n - p.beat) / q - 1e-9).ceil().max(0.0);
                    if target < acc + bars_here {
                        return p.beat + (target - acc) * q;
                    }
                    acc += bars_here;
                }
                None => return p.beat + (target - acc) * q,
            }
        }
        target * 4.0
    }

    /// Bir noktayı ekler ya da aynı vuruştakini değiştirir.
    pub fn set(&mut self, p: TempoPoint) {
        if let Some(e) = self.points.iter_mut().find(|e| (e.beat - p.beat).abs() < 1e-6) {
            *e = p;
        } else {
            self.points.push(p);
        }
        self.tidy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions_follow_tempo_changes() {
        let mut m = TempoMap::new(120.0, 4, 4);
        assert!((m.secs_at_beat(4.0) - 2.0).abs() < 1e-9);
        assert!((m.beat_at_secs(2.0) - 4.0).abs() < 1e-9);
        // 8. vuruştan sonra 60 BPM
        m.set(TempoPoint { beat: 8.0, bpm: 60.0, num: 4, den: 4 });
        assert!((m.secs_at_beat(8.0) - 4.0).abs() < 1e-9);
        assert!((m.secs_at_beat(10.0) - 6.0).abs() < 1e-9);
        assert!((m.beat_at_secs(6.0) - 10.0).abs() < 1e-9);
        assert_eq!(m.samples_at_beat(10.0, 48_000), 288_000);
        // Ölçüler: 4/4'te 3. ölçü 8. vuruşta
        let bb = m.bar_beat(9.5);
        assert_eq!((bb.bar, bb.beat), (3, 2));
        assert!((bb.frac - 0.5).abs() < 1e-9);
        assert!((m.beat_at_bar(3.0) - 8.0).abs() < 1e-9);
        assert_eq!(bb.label(), "3.2.480");
    }

    #[test]
    fn time_signature_changes_count_bars() {
        let mut m = TempoMap::new(120.0, 4, 4);
        // 2 ölçü 4/4, sonra 6/8 (ölçü = 3 dörtlük)
        m.set(TempoPoint { beat: 8.0, bpm: 120.0, num: 6, den: 8 });
        let bb = m.bar_beat(11.0);
        assert_eq!(bb.bar, 4);
        // 6/8'de vuruş birimi sekizlik: 11 - 8 - 3 = 0 → 1. vuruş
        assert_eq!(bb.beat, 1);
        let bb = m.bar_beat(12.5);
        assert_eq!((bb.bar, bb.beat), (4, 4));
        assert!((m.beat_at_bar(4.0) - 11.0).abs() < 1e-9);
        let bars = m.bars(14.0);
        assert_eq!(bars[2], (3, 8.0, 3.0));
        assert_eq!(bars[3].1, 11.0);
    }

    #[test]
    fn tidy_repairs_bad_input() {
        let mut m = TempoMap {
            points: vec![
                TempoPoint { beat: 4.0, bpm: 5000.0, num: 0, den: 3 },
                TempoPoint { beat: f64::NAN, bpm: 90.0, num: 3, den: 4 },
            ],
        };
        m.tidy();
        assert_eq!(m.points[0].beat, 0.0);
        assert_eq!(m.points[1].bpm, MAX_BPM);
        assert_eq!((m.points[1].num, m.points[1].den), (1, 4));
    }
}
