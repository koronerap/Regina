//! Keyframe animasyonu.
//!
//! Her animasyonlu özellik bir [`Animatable<T>`] değeridir: keyframe yoksa sabit `value`
//! kullanılır; varsa klip içi (klip başlangıcına göreli) zamana göre enterpolasyon yapılır.

use crate::time::Time;
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Enterpolasyon yapılabilen değerler.
pub trait Lerp: Copy {
    fn lerp(a: Self, b: Self, t: f32) -> Self;
    /// İki değer arasındaki uzaklık (gezici keyframe'lerin eşit hızlı yerleşimi için).
    fn distance(a: Self, b: Self) -> f32;
}

impl Lerp for f32 {
    fn lerp(a: Self, b: Self, t: f32) -> Self {
        a + (b - a) * t
    }
    fn distance(a: Self, b: Self) -> f32 {
        (b - a).abs()
    }
}

impl Lerp for Vec2 {
    fn lerp(a: Self, b: Self, t: f32) -> Self {
        a + (b - a) * t
    }
    fn distance(a: Self, b: Self) -> f32 {
        a.distance(b)
    }
}

impl Lerp for crate::model::Color {
    fn lerp(a: Self, b: Self, t: f32) -> Self {
        crate::model::Color {
            r: f32::lerp(a.r, b.r, t),
            g: f32::lerp(a.g, b.g, t),
            b: f32::lerp(a.b, b.b, t),
            a: f32::lerp(a.a, b.a, t),
        }
    }
    fn distance(a: Self, b: Self) -> f32 {
        ((a.r - b.r).powi(2) + (a.g - b.g).powi(2) + (a.b - b.b).powi(2) + (a.a - b.a).powi(2))
            .sqrt()
    }
}

/// Bir keyframe'den sonrakine geçiş eğrisi.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Interp {
    /// Sonraki keyframe'e kadar sabit kal.
    Hold,
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    /// CSS tarzı kübik bezier: (x1, y1, x2, y2).
    Bezier([f32; 4]),
    /// Hedefi aşıp yaylanarak oturan (ease-out elastic).
    Elastic,
    /// Hedefe sekerek oturan (ease-out bounce).
    Bounce,
}

impl Interp {
    pub const ALL: [Interp; 7] = [
        Interp::Linear,
        Interp::EaseIn,
        Interp::EaseOut,
        Interp::EaseInOut,
        Interp::Hold,
        Interp::Elastic,
        Interp::Bounce,
    ];

    /// Eğri düzenleyicideki hazır yumuşatmalar (ad, eğri).
    pub const PRESETS: [(&'static str, Interp); 12] = [
        ("Quad giriş", Interp::Bezier([0.11, 0.0, 0.5, 0.0])),
        ("Quad çıkış", Interp::Bezier([0.5, 1.0, 0.89, 1.0])),
        ("Quad giriş-çıkış", Interp::Bezier([0.45, 0.0, 0.55, 1.0])),
        ("Cubic giriş", Interp::Bezier([0.32, 0.0, 0.67, 0.0])),
        ("Cubic çıkış", Interp::Bezier([0.33, 1.0, 0.68, 1.0])),
        ("Cubic giriş-çıkış", Interp::Bezier([0.65, 0.0, 0.35, 1.0])),
        ("Back giriş", Interp::Bezier([0.36, 0.0, 0.66, -0.56])),
        ("Back çıkış", Interp::Bezier([0.34, 1.56, 0.64, 1.0])),
        ("Back giriş-çıkış", Interp::Bezier([0.68, -0.6, 0.32, 1.6])),
        ("Esnek", Interp::Elastic),
        ("Sekme", Interp::Bounce),
        ("Doğrusal", Interp::Linear),
    ];

    /// 0..1 aralığındaki ilerlemeyi eğriye göre dönüştürür.
    pub fn apply(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Interp::Hold => 0.0,
            Interp::Linear => x,
            Interp::EaseIn => cubic_bezier(0.42, 0.0, 1.0, 1.0, x),
            Interp::EaseOut => cubic_bezier(0.0, 0.0, 0.58, 1.0, x),
            Interp::EaseInOut => cubic_bezier(0.42, 0.0, 0.58, 1.0, x),
            Interp::Bezier([x1, y1, x2, y2]) => cubic_bezier(x1, y1, x2, y2, x),
            Interp::Elastic => ease_out_elastic(x),
            Interp::Bounce => ease_out_bounce(x),
        }
    }

    /// Zamanda ters çevrilmiş eğri (keyframe'ler ters sıralandığında).
    pub fn reversed(self) -> Interp {
        match self {
            Interp::EaseIn => Interp::EaseOut,
            Interp::EaseOut => Interp::EaseIn,
            Interp::Bezier([x1, y1, x2, y2]) => {
                Interp::Bezier([1.0 - x2, 1.0 - y2, 1.0 - x1, 1.0 - y1])
            }
            other => other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Interp::Hold => "Sabit",
            Interp::Linear => "Doğrusal",
            Interp::EaseIn => "Yavaş başla",
            Interp::EaseOut => "Yavaş bitir",
            Interp::EaseInOut => "Yumuşak",
            Interp::Bezier(_) => "Bezier",
            Interp::Elastic => "Esnek",
            Interp::Bounce => "Sekme",
        }
    }
}

fn ease_out_elastic(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let c4 = std::f32::consts::TAU / 3.0;
    2f32.powf(-10.0 * x) * ((x * 10.0 - 0.75) * c4).sin() + 1.0
}

fn ease_out_bounce(x: f32) -> f32 {
    let n1 = 7.5625;
    let d1 = 2.75;
    if x < 1.0 / d1 {
        n1 * x * x
    } else if x < 2.0 / d1 {
        let x = x - 1.5 / d1;
        n1 * x * x + 0.75
    } else if x < 2.5 / d1 {
        let x = x - 2.25 / d1;
        n1 * x * x + 0.9375
    } else {
        let x = x - 2.625 / d1;
        n1 * x * x + 0.984375
    }
}

/// Kübik bezier eğrisinde x için y değerini bulur (Newton + ikiye bölme).
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let bez = |a: f32, b: f32, t: f32| {
        let mt = 1.0 - t;
        3.0 * mt * mt * t * a + 3.0 * mt * t * t * b + t * t * t
    };
    let dbez = |a: f32, b: f32, t: f32| {
        let mt = 1.0 - t;
        3.0 * mt * mt * a + 6.0 * mt * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    let mut t = x;
    for _ in 0..8 {
        let err = bez(x1, x2, t) - x;
        if err.abs() < 1e-5 {
            return bez(y1, y2, t);
        }
        let d = dbez(x1, x2, t);
        if d.abs() < 1e-6 {
            break;
        }
        t = (t - err / d).clamp(0.0, 1.0);
    }
    // Yakınsamazsa ikiye bölme
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..30 {
        t = (lo + hi) * 0.5;
        if bez(x1, x2, t) < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    bez(y1, y2, t)
}

/// Tek bir keyframe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe<T> {
    /// Klip başlangıcına göreli zaman.
    pub time: Time,
    pub value: T,
    /// Bu keyframe'den sonrakine giderken kullanılan eğri.
    #[serde(default)]
    pub interp: Interp,
    /// Gezici keyframe: zamanı, komşu sabit keyframe'ler arasında hız eşit olacak şekilde
    /// otomatik hesaplanır.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub roving: bool,
    /// Uzamsal bezier teğetleri (yalnızca konum): (çıkış x, çıkış y, giriş x, giriş y), keyframe
    /// değerine göreli. `None` = düz çizgi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tangents: Option<[f32; 4]>,
}

/// Animasyonlu bir özellik.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Animatable<T> {
    pub value: T,
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<Keyframe<T>>,
}

impl<T: Default> Default for Animatable<T> {
    fn default() -> Self {
        Animatable { value: T::default(), keys: Vec::new() }
    }
}

impl<T: Lerp> Animatable<T> {
    pub fn constant(value: T) -> Self {
        Animatable { value, keys: Vec::new() }
    }

    pub fn is_animated(&self) -> bool {
        !self.keys.is_empty()
    }

    /// Klip içi zamandaki değer.
    pub fn eval(&self, local: Time) -> T {
        let keys = &self.keys;
        match keys.len() {
            0 => self.value,
            1 => keys[0].value,
            _ => {
                if local <= keys[0].time {
                    return keys[0].value;
                }
                let last = &keys[keys.len() - 1];
                if local >= last.time {
                    return last.value;
                }
                // İkili arama ile aralığı bul
                let idx = keys.partition_point(|k| k.time <= local);
                let a = &keys[idx - 1];
                let b = &keys[idx];
                let span = (b.time - a.time).0;
                if span <= 0 {
                    return b.value;
                }
                let x = (local - a.time).0 as f64 / span as f64;
                let t = a.interp.apply(x as f32);
                T::lerp(a.value, b.value, t)
            }
        }
    }

    /// Belirtilen zamana yakın (tolerans içinde) keyframe indeksi.
    pub fn key_near(&self, local: Time, tolerance: Time) -> Option<usize> {
        self.keys
            .iter()
            .enumerate()
            .filter(|(_, k)| (k.time - local).abs() <= tolerance)
            .min_by_key(|(_, k)| (k.time - local).abs())
            .map(|(i, _)| i)
    }

    /// Bir keyframe ekler veya aynı zamandakini günceller.
    pub fn set_key(&mut self, local: Time, value: T) {
        let interp = self.keys.last().map(|k| k.interp).unwrap_or_default();
        match self.keys.binary_search_by_key(&local, |k| k.time) {
            Ok(i) => self.keys[i].value = value,
            Err(i) => self
                .keys
                .insert(i, Keyframe { time: local, value, interp, roving: false, tangents: None }),
        }
    }

    /// Değeri ayarlar: animasyonluysa o zamanda keyframe oluşturur/günceller,
    /// değilse sabit değeri değiştirir.
    pub fn set(&mut self, local: Time, value: T) {
        if self.is_animated() {
            self.set_key(local, value);
        } else {
            self.value = value;
        }
    }

    pub fn remove_key(&mut self, index: usize) {
        if index < self.keys.len() {
            let k = self.keys.remove(index);
            if self.keys.is_empty() {
                self.value = k.value;
            }
        }
    }

    /// Animasyonu açar (mevcut değerle bir keyframe oluşturur) veya kapatır.
    pub fn toggle_animation(&mut self, local: Time) {
        if self.is_animated() {
            self.value = self.eval(local);
            self.keys.clear();
        } else {
            let v = self.value;
            self.set_key(local, v);
        }
    }

    /// Tüm keyframe'leri kaydırır (klibin başı kırpıldığında içerikle hizalı kalsınlar diye).
    pub fn shift(&mut self, delta: Time) {
        for k in &mut self.keys {
            k.time += delta;
        }
    }

    /// Belirtilen klip içi aralığın dışında kalan keyframe'leri sınırlara sıkıştırmadan
    /// korur; yalnızca bölme sonrası ikinci parça için kaydırma yapar.
    pub fn split_at(&self, local: Time) -> (Animatable<T>, Animatable<T>) {
        let left = self.clone();
        let mut right = self.clone();
        right.shift(-local);
        (left, right)
    }

    /// Gezici keyframe'lerin zamanlarını yeniden hesaplar: iki sabit keyframe arasındaki
    /// gezici keyframe'ler, değer yolu boyunca eşit hızla ilerlenecek şekilde yerleşir.
    pub fn apply_roving(&mut self) {
        let n = self.keys.len();
        if n < 3 {
            return;
        }
        let mut i = 0;
        while i < n - 1 {
            // i: sabit; sonraki sabiti bul
            let mut j = i + 1;
            while j < n - 1 && self.keys[j].roving {
                j += 1;
            }
            if j > i + 1 {
                let mut cum = vec![0.0f32];
                for k in i..j {
                    let d = T::distance(self.keys[k].value, self.keys[k + 1].value);
                    cum.push(cum.last().copied().unwrap_or(0.0) + d);
                }
                let total = cum.last().copied().unwrap_or(0.0);
                let (t0, t1) = (self.keys[i].time, self.keys[j].time);
                let span = (t1 - t0).0 as f64;
                for (step, k) in (i + 1..j).enumerate() {
                    let f = if total > 1e-6 {
                        cum[step + 1] / total
                    } else {
                        (step + 1) as f32 / (j - i) as f32
                    };
                    self.keys[k].time = t0 + Time((span * f as f64).round() as i64);
                }
            }
            i = j;
        }
    }

    /// `[a, b]` aralığındaki keyframe'leri zamanda ters çevirir (değerler tersten oynar).
    pub fn reverse_keys(&mut self, a: Time, b: Time) {
        let idx: Vec<usize> = (0..self.keys.len())
            .filter(|i| self.keys[*i].time >= a && self.keys[*i].time <= b)
            .collect();
        if idx.len() < 2 {
            return;
        }
        let (lo, hi) = (self.keys[idx[0]].time, self.keys[*idx.last().unwrap_or(&0)].time);
        // Eğriler: k → k+1 arasındaki eğri, ters sırada (k+1 → k) ters çevrilmiş olarak kullanılır
        let interps: Vec<Interp> = idx.iter().map(|i| self.keys[*i].interp).collect();
        let m = idx.len();
        for (pos, i) in idx.iter().enumerate() {
            let k = &mut self.keys[*i];
            k.time = lo + (hi - k.time);
            // Yeni sırada bu keyframe'den sonraki aralık, eskiden (pos-1 → pos) aralığıydı
            k.interp = if pos >= 1 { interps[pos - 1].reversed() } else { interps[m - 1] };
        }
        self.keys.sort_by_key(|k| k.time);
    }

    /// Bir sonraki / önceki keyframe zamanı.
    pub fn next_key_after(&self, local: Time) -> Option<Time> {
        self.keys.iter().map(|k| k.time).find(|t| *t > local)
    }

    pub fn prev_key_before(&self, local: Time) -> Option<Time> {
        self.keys.iter().rev().map(|k| k.time).find(|t| *t < local)
    }
}

impl Animatable<Vec2> {
    /// Uzamsal bezier yolunu izleyen değerlendirme (konum). Teğeti olmayan aralıklar
    /// doğrusal kalır; zaman eğrisi (`interp`) yol üzerindeki ilerlemeyi belirler.
    pub fn eval_path(&self, local: Time) -> Vec2 {
        let keys = &self.keys;
        if keys.len() < 2 || keys.iter().all(|k| k.tangents.is_none()) {
            return self.eval(local);
        }
        if local <= keys[0].time {
            return keys[0].value;
        }
        let last = &keys[keys.len() - 1];
        if local >= last.time {
            return last.value;
        }
        let idx = keys.partition_point(|k| k.time <= local);
        let a = &keys[idx - 1];
        let b = &keys[idx];
        let span = (b.time - a.time).0;
        if span <= 0 {
            return b.value;
        }
        let x = (local - a.time).0 as f64 / span as f64;
        let t = a.interp.apply(x as f32);
        let out = a.tangents.map(|t| Vec2::new(t[0], t[1])).unwrap_or(Vec2::ZERO);
        let inn = b.tangents.map(|t| Vec2::new(t[2], t[3])).unwrap_or(Vec2::ZERO);
        let (p0, p1, p2, p3) = (a.value, a.value + out, b.value + inn, b.value);
        let mt = 1.0 - t;
        p0 * (mt * mt * mt) + p1 * (3.0 * mt * mt * t) + p2 * (3.0 * mt * t * t) + p3 * (t * t * t)
    }

    /// `i`. keyframe için komşulara göre yumuşak (Catmull-Rom) teğetler.
    pub fn smooth_tangents(&self, i: usize) -> [f32; 4] {
        let n = self.keys.len();
        if n < 2 || i >= n {
            return [0.0; 4];
        }
        let prev = self.keys[i.saturating_sub(1)].value;
        let next = self.keys[(i + 1).min(n - 1)].value;
        let d = (next - prev) / 6.0;
        [d.x, d.y, -d.x, -d.y]
    }
}

impl Animatable<f32> {
    /// `∫₀ᵗ değer dτ` (değer × saniye). Hız eğrisinden kaynak süresini hesaplamak için.
    ///
    /// Keyframe aralıkları ayrı ayrı Simpson yöntemiyle toplanır; "sabit" eğrideki sıçramalar
    /// aralık sınırına denk geldiği için doğru işlenir. Negatif `t` için başlangıç değeri
    /// sabit kabul edilir.
    pub fn integral(&self, t: Time) -> f64 {
        let ts = t.as_seconds();
        if self.keys.is_empty() {
            return self.value as f64 * ts;
        }
        if ts <= 0.0 {
            return self.eval(Time::ZERO) as f64 * ts;
        }
        let mut pts: Vec<f64> = vec![0.0];
        for k in &self.keys {
            let x = k.time.as_seconds();
            if x > 0.0 && x < ts {
                pts.push(x);
            }
        }
        pts.push(ts);
        let mut acc = 0.0;
        for w in pts.windows(2) {
            acc += simpson(|x| self.eval(Time::from_seconds(x)) as f64, w[0], w[1]);
        }
        acc
    }
}

/// [a, b] aralığında Simpson integrali; uç noktada bir sonraki aralığın değeri
/// okunmasın diye `b` çok az içeriden örneklenir.
fn simpson(f: impl Fn(f64) -> f64, a: f64, b: f64) -> f64 {
    const N: usize = 8;
    if b <= a {
        return 0.0;
    }
    let h = (b - a) / N as f64;
    let end = b - 1e-9_f64.min(h * 1e-3);
    let mut sum = f(a) + f(end);
    for i in 1..N {
        let x = a + h * i as f64;
        sum += if i % 2 == 1 { 4.0 } else { 2.0 } * f(x);
    }
    sum * h / 3.0
}

impl<T: Lerp> From<T> for Animatable<T> {
    fn from(v: T) -> Self {
        Animatable::constant(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_value() {
        let a = Animatable::constant(3.0f32);
        assert_eq!(a.eval(Time::from_secs(10)), 3.0);
    }

    #[test]
    fn linear_interpolation() {
        let mut a = Animatable::constant(0.0f32);
        a.set_key(Time::ZERO, 0.0);
        a.set_key(Time::from_secs(2), 10.0);
        assert_eq!(a.eval(Time::from_secs(1)), 5.0);
        assert_eq!(a.eval(Time::from_secs(-1)), 0.0);
        assert_eq!(a.eval(Time::from_secs(5)), 10.0);
    }

    #[test]
    fn hold_interpolation() {
        let mut a = Animatable::constant(0.0f32);
        a.set_key(Time::ZERO, 1.0);
        a.keys[0].interp = Interp::Hold;
        a.set_key(Time::from_secs(2), 9.0);
        assert_eq!(a.eval(Time::from_secs(1)), 1.0);
        assert_eq!(a.eval(Time::from_secs(2)), 9.0);
    }

    #[test]
    fn easing_curves_are_monotonic_and_bounded() {
        for interp in [Interp::EaseIn, Interp::EaseOut, Interp::EaseInOut] {
            let mut prev = -1.0;
            for i in 0..=100 {
                let y = interp.apply(i as f32 / 100.0);
                assert!((0.0..=1.0001).contains(&y));
                assert!(y >= prev - 1e-4, "{interp:?} monoton değil");
                prev = y;
            }
            assert!(interp.apply(0.0).abs() < 1e-3);
            assert!((interp.apply(1.0) - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn set_key_replaces_same_time() {
        let mut a = Animatable::constant(0.0f32);
        a.set_key(Time::from_secs(1), 1.0);
        a.set_key(Time::from_secs(1), 2.0);
        assert_eq!(a.keys.len(), 1);
        assert_eq!(a.keys[0].value, 2.0);
    }

    #[test]
    fn integral_of_linear_ramp() {
        let mut a = Animatable::constant(1.0f32);
        a.set_key(Time::ZERO, 1.0);
        a.set_key(Time::from_secs(2), 3.0);
        // 0..2 sn: ortalama 2 → 4; 2..3 sn: sabit 3 → 3
        assert!((a.integral(Time::from_secs(2)) - 4.0).abs() < 1e-3);
        assert!((a.integral(Time::from_secs(3)) - 7.0).abs() < 1e-3);
        assert!((Animatable::constant(2.0f32).integral(Time::from_secs(3)) - 6.0).abs() < 1e-9);
    }

    #[test]
    fn spatial_bezier_bends_the_path() {
        let mut a = Animatable::constant(Vec2::ZERO);
        a.set_key(Time::ZERO, Vec2::ZERO);
        a.set_key(Time::from_secs(2), Vec2::new(100.0, 0.0));
        // Düz yol: ortada y = 0
        assert_eq!(a.eval_path(Time::from_secs(1)), Vec2::new(50.0, 0.0));
        // Her iki uçta yukarı teğet: yol kavis yapar
        a.keys[0].tangents = Some([0.0, -60.0, 0.0, 0.0]);
        a.keys[1].tangents = Some([0.0, 0.0, 0.0, -60.0]);
        let mid = a.eval_path(Time::from_secs(1));
        assert!((mid.x - 50.0).abs() < 1e-3 && mid.y < -40.0, "{mid:?}");
        // Uçlar değişmez
        assert_eq!(a.eval_path(Time::ZERO), Vec2::ZERO);
        assert_eq!(a.eval_path(Time::from_secs(2)), Vec2::new(100.0, 0.0));
    }

    #[test]
    fn toggle_animation_keeps_value() {
        let mut a = Animatable::constant(4.0f32);
        a.toggle_animation(Time::from_secs(1));
        assert!(a.is_animated());
        assert_eq!(a.eval(Time::ZERO), 4.0);
        a.toggle_animation(Time::ZERO);
        assert!(!a.is_animated());
        assert_eq!(a.value, 4.0);
    }
}
