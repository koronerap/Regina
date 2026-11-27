//! Zaman temsili.
//!
//! Zaman çizelgesindeki tüm zamanlar tamsayı **tick** olarak tutulur; 1 saniye
//! [`TICKS_PER_SECOND`] tick'tir ("flick" tabanı). Bu taban 23.976, 24, 25, 29.97,
//! 30, 50, 59.94, 60, 120 FPS kare sürelerini ve 44.1 / 48 / 96 kHz ses örneklerini
//! tam olarak ifade eder; kayan noktalı birikimli hata oluşmaz.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

/// Bir saniyedeki tick sayısı (flick).
pub const TICKS_PER_SECOND: i64 = 705_600_000;

/// Tamsayı tick cinsinden zaman veya süre.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Time(pub i64);

impl Time {
    pub const ZERO: Time = Time(0);
    pub const MAX: Time = Time(i64::MAX / 4);
    pub const ONE_SECOND: Time = Time(TICKS_PER_SECOND);

    #[inline]
    pub const fn from_ticks(ticks: i64) -> Self {
        Time(ticks)
    }

    #[inline]
    pub const fn ticks(self) -> i64 {
        self.0
    }

    pub fn from_seconds(seconds: f64) -> Self {
        Time((seconds * TICKS_PER_SECOND as f64).round() as i64)
    }

    pub const fn from_secs(seconds: i64) -> Self {
        Time(seconds * TICKS_PER_SECOND)
    }

    pub const fn from_millis(ms: i64) -> Self {
        Time(ms * (TICKS_PER_SECOND / 1000))
    }

    pub fn as_seconds(self) -> f64 {
        self.0 as f64 / TICKS_PER_SECOND as f64
    }

    pub fn as_millis(self) -> i64 {
        self.0 / (TICKS_PER_SECOND / 1000)
    }

    /// `num/den` saniye.
    pub fn from_ratio(num: i64, den: i64) -> Self {
        debug_assert!(den != 0);
        Time(((num as i128 * TICKS_PER_SECOND as i128) / den as i128) as i64)
    }

    /// FFmpeg zaman tabanındaki (`tb_num/tb_den`) bir zaman damgasını dönüştürür.
    pub fn from_timebase(ts: i64, tb_num: i32, tb_den: i32) -> Self {
        if tb_den == 0 {
            return Time::ZERO;
        }
        let v = ts as i128 * tb_num as i128 * TICKS_PER_SECOND as i128 / tb_den as i128;
        Time(v as i64)
    }

    /// Bu zamanı FFmpeg zaman tabanına çevirir (aşağı yuvarlar).
    pub fn to_timebase(self, tb_num: i32, tb_den: i32) -> i64 {
        if tb_num == 0 {
            return 0;
        }
        let num = self.0 as i128 * tb_den as i128;
        let den = tb_num as i128 * TICKS_PER_SECOND as i128;
        num.div_euclid(den) as i64
    }

    /// Örnek (sample) indeksini zamana çevirir.
    pub fn from_samples(samples: i64, rate: u32) -> Self {
        Time::from_ratio(samples, rate as i64)
    }

    /// Bu zamana denk gelen örnek indeksi (aşağı yuvarlanmış).
    pub fn to_samples(self, rate: u32) -> i64 {
        ((self.0 as i128 * rate as i128).div_euclid(TICKS_PER_SECOND as i128)) as i64
    }

    pub fn mul_f64(self, f: f64) -> Time {
        Time((self.0 as f64 * f).round() as i64)
    }

    pub fn abs(self) -> Time {
        Time(self.0.abs())
    }

    pub fn clamp_to(self, lo: Time, hi: Time) -> Time {
        if hi < lo {
            return lo;
        }
        self.max(lo).min(hi)
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub fn is_positive(self) -> bool {
        self.0 > 0
    }

    pub fn is_negative(self) -> bool {
        self.0 < 0
    }
}

impl Add for Time {
    type Output = Time;
    #[inline]
    fn add(self, rhs: Time) -> Time {
        Time(self.0.saturating_add(rhs.0))
    }
}

impl Sub for Time {
    type Output = Time;
    #[inline]
    fn sub(self, rhs: Time) -> Time {
        Time(self.0.saturating_sub(rhs.0))
    }
}

impl AddAssign for Time {
    fn add_assign(&mut self, rhs: Time) {
        *self = *self + rhs;
    }
}

impl SubAssign for Time {
    fn sub_assign(&mut self, rhs: Time) {
        *self = *self - rhs;
    }
}

impl Neg for Time {
    type Output = Time;
    fn neg(self) -> Time {
        Time(-self.0)
    }
}

impl Mul<i64> for Time {
    type Output = Time;
    fn mul(self, rhs: i64) -> Time {
        Time(self.0.saturating_mul(rhs))
    }
}

impl Div<i64> for Time {
    type Output = Time;
    fn div(self, rhs: i64) -> Time {
        Time(self.0 / rhs)
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", format_clock(*self))
    }
}

/// Rasyonel sayı (kare hızı, zaman tabanı).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rational {
    pub num: i32,
    pub den: i32,
}

impl Default for Rational {
    fn default() -> Self {
        Rational::FPS_30
    }
}

impl Rational {
    pub const FPS_23_976: Rational = Rational::new(24000, 1001);
    pub const FPS_24: Rational = Rational::new(24, 1);
    pub const FPS_25: Rational = Rational::new(25, 1);
    pub const FPS_29_97: Rational = Rational::new(30000, 1001);
    pub const FPS_30: Rational = Rational::new(30, 1);
    pub const FPS_50: Rational = Rational::new(50, 1);
    pub const FPS_59_94: Rational = Rational::new(60000, 1001);
    pub const FPS_60: Rational = Rational::new(60, 1);

    /// Yaygın kare hızları (arayüz listeleri için).
    pub const COMMON_FPS: [Rational; 8] = [
        Rational::FPS_23_976,
        Rational::FPS_24,
        Rational::FPS_25,
        Rational::FPS_29_97,
        Rational::FPS_30,
        Rational::FPS_50,
        Rational::FPS_59_94,
        Rational::FPS_60,
    ];

    pub const fn new(num: i32, den: i32) -> Self {
        Rational { num, den }
    }

    pub fn as_f64(self) -> f64 {
        if self.den == 0 { 0.0 } else { self.num as f64 / self.den as f64 }
    }

    pub fn is_valid(self) -> bool {
        self.num > 0 && self.den > 0
    }

    /// FPS için tamsayı yaklaşık değer (zaman kodu için, ör. 29.97 → 30).
    pub fn nominal(self) -> i64 {
        self.as_f64().round().max(1.0) as i64
    }

    /// Bir karenin süresi.
    pub fn frame_duration(self) -> Time {
        self.frame_to_time(1)
    }

    /// Kare numarası → kare başlangıç zamanı.
    pub fn frame_to_time(self, frame: i64) -> Time {
        let v = frame as i128 * self.den as i128 * TICKS_PER_SECOND as i128 / self.num as i128;
        Time(v as i64)
    }

    /// Zaman → içinde bulunduğu karenin numarası (aşağı yuvarlar).
    ///
    /// Bir kare sınırına tam denk gelen zaman o kareye aittir.
    pub fn time_to_frame(self, t: Time) -> i64 {
        let num = t.0 as i128 * self.num as i128;
        let den = self.den as i128 * TICKS_PER_SECOND as i128;
        // frame_to_time aşağı yuvarladığı için, sınır değerlerinde +1 tick hata olabilir;
        // küçük bir düzeltme ile kare sınırlarını kararlı hale getir.
        let f = num.div_euclid(den) as i64;
        if self.frame_to_time(f + 1) <= t { f + 1 } else { f }
    }

    /// Zamanı içinde bulunduğu karenin başına hizalar.
    pub fn snap_floor(self, t: Time) -> Time {
        self.frame_to_time(self.time_to_frame(t))
    }

    /// Zamanı en yakın kare sınırına hizalar.
    pub fn snap_round(self, t: Time) -> Time {
        let f = self.time_to_frame(t);
        let a = self.frame_to_time(f);
        let b = self.frame_to_time(f + 1);
        if (t - a) <= (b - t) { a } else { b }
    }

    /// Okunabilir etiket: "29.97", "30", "23.976".
    pub fn label(self) -> String {
        if self.den == 1 {
            format!("{}", self.num)
        } else {
            let v = self.as_f64();
            let s = format!("{v:.3}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// `HH:MM:SS:FF` zaman kodu (drop-frame olmayan).
pub fn format_timecode(t: Time, fps: Rational) -> String {
    let negative = t.is_negative();
    let frames = fps.time_to_frame(t.abs());
    let nominal = fps.nominal();
    let ff = frames % nominal;
    let total_seconds = frames / nominal;
    let ss = total_seconds % 60;
    let mm = (total_seconds / 60) % 60;
    let hh = total_seconds / 3600;
    let sign = if negative { "-" } else { "" };
    format!("{sign}{hh:02}:{mm:02}:{ss:02}:{ff:02}")
}

/// `M:SS` veya `H:MM:SS` biçiminde kısa saat gösterimi.
pub fn format_clock(t: Time) -> String {
    let negative = t.is_negative();
    let total = t.abs().0 / TICKS_PER_SECOND;
    let s = total % 60;
    let m = (total / 60) % 60;
    let h = total / 3600;
    let sign = if negative { "-" } else { "" };
    if h > 0 { format!("{sign}{h}:{m:02}:{s:02}") } else { format!("{sign}{m}:{s:02}") }
}

/// `M:SS.mmm` biçiminde milisaniyeli gösterim.
pub fn format_precise(t: Time) -> String {
    let negative = t.is_negative();
    let ms_total = t.abs().as_millis();
    let ms = ms_total % 1000;
    let total = ms_total / 1000;
    let s = total % 60;
    let m = total / 60;
    let sign = if negative { "-" } else { "" };
    format!("{sign}{m}:{s:02}.{ms:03}")
}

/// Kullanıcının yazdığı zaman kodunu çözümler: "SS", "MM:SS", "HH:MM:SS", "HH:MM:SS:FF"
/// veya ondalıklı saniye ("12.5").
pub fn parse_timecode(text: &str, fps: Rational) -> Option<Time> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if !text.contains(':') {
        let secs: f64 = text.replace(',', ".").parse().ok()?;
        return Some(Time::from_seconds(secs));
    }
    let parts: Vec<&str> = text.split(':').collect();
    let nums: Option<Vec<f64>> = parts.iter().map(|p| p.replace(',', ".").parse().ok()).collect();
    let nums = nums?;
    let (h, m, s, f) = match nums.as_slice() {
        [m, s] => (0.0, *m, *s, 0.0),
        [h, m, s] => (*h, *m, *s, 0.0),
        [h, m, s, f] => (*h, *m, *s, *f),
        _ => return None,
    };
    let seconds = h * 3600.0 + m * 60.0 + s;
    Some(Time::from_seconds(seconds) + fps.frame_to_time(f as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_frame_rates_are_exact() {
        for fps in Rational::COMMON_FPS {
            let d = fps.frame_duration();
            // Bir saniyelik (nominal) kare sayısının toplamı tam olmalı.
            let n = fps.num as i64;
            let total = fps.frame_to_time(n);
            assert_eq!(total, Time(fps.den as i64 * TICKS_PER_SECOND), "{fps}");
            assert_eq!(d * n, total, "kare süresi tam değil: {fps}");
        }
    }

    #[test]
    fn audio_rates_are_exact() {
        for rate in [8000u32, 16000, 22050, 32000, 44100, 48000, 88200, 96000] {
            assert_eq!(TICKS_PER_SECOND % rate as i64, 0, "{rate} Hz tam değil");
            let t = Time::from_samples(rate as i64, rate);
            assert_eq!(t, Time::ONE_SECOND);
            assert_eq!(Time::ONE_SECOND.to_samples(rate), rate as i64);
        }
    }

    #[test]
    fn frame_roundtrip() {
        for fps in Rational::COMMON_FPS {
            for f in [0i64, 1, 2, 29, 30, 1000, 107_892, 1_000_000] {
                let t = fps.frame_to_time(f);
                assert_eq!(fps.time_to_frame(t), f, "{fps} kare {f}");
                // Kare içindeki herhangi bir an aynı kareye aittir.
                let mid = t + fps.frame_duration() / 2;
                assert_eq!(fps.time_to_frame(mid), f);
                let before_next = fps.frame_to_time(f + 1) - Time(1);
                assert_eq!(fps.time_to_frame(before_next), f);
            }
        }
    }

    #[test]
    fn timebase_conversion() {
        // 90 kHz MPEG-TS zaman tabanı
        let t = Time::from_timebase(90_000, 1, 90_000);
        assert_eq!(t, Time::ONE_SECOND);
        assert_eq!(Time::ONE_SECOND.to_timebase(1, 90_000), 90_000);
        // 1/30000 tabanında 29.97 fps kare süresi 1001
        let fd = Rational::FPS_29_97.frame_duration();
        assert_eq!(fd.to_timebase(1, 30_000), 1001);
        assert_eq!(Time::from_timebase(1001, 1, 30_000), fd);
    }

    #[test]
    fn timecode_formatting() {
        let fps = Rational::FPS_30;
        assert_eq!(format_timecode(Time::ZERO, fps), "00:00:00:00");
        assert_eq!(format_timecode(fps.frame_to_time(29), fps), "00:00:00:29");
        assert_eq!(format_timecode(fps.frame_to_time(30), fps), "00:00:01:00");
        assert_eq!(
            format_timecode(Time::from_secs(3723) + fps.frame_to_time(5), fps),
            "01:02:03:05"
        );
        assert_eq!(format_clock(Time::from_secs(75)), "1:15");
        assert_eq!(format_clock(Time::from_secs(3675)), "1:01:15");
        assert_eq!(format_precise(Time::from_millis(61_250)), "1:01.250");
    }

    #[test]
    fn timecode_parsing() {
        let fps = Rational::FPS_25;
        assert_eq!(parse_timecode("12.5", fps), Some(Time::from_millis(12_500)));
        assert_eq!(parse_timecode("1:30", fps), Some(Time::from_secs(90)));
        assert_eq!(parse_timecode("01:00:00", fps), Some(Time::from_secs(3600)));
        assert_eq!(
            parse_timecode("00:00:01:05", fps),
            Some(Time::ONE_SECOND + fps.frame_to_time(5))
        );
        assert_eq!(parse_timecode("abc", fps), None);
    }

    #[test]
    fn snapping() {
        let fps = Rational::FPS_30;
        let fd = fps.frame_duration();
        assert_eq!(fps.snap_floor(fd + fd / 2), fd);
        assert_eq!(fps.snap_round(fd + fd / 3), fd);
        assert_eq!(fps.snap_round(fd + fd * 2 / 3), fd * 2);
    }
}
