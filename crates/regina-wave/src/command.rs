//! Serileşebilir ses düzenleme komutları (K12). Arayüz, ajan araçları (`wave_apply`) ve komut
//! satırı aynı komutları kullanır. Zamanlar saniyedir; `start` / `end` verilmezse bütün belge,
//! `channels` verilmezse bütün kanallar (0 = sol / mono).

use crate::ops::{self, Curve};
use crate::{Marker, MarkerId, WaveDoc, measure, spectrum};
use regina_audio::dsp::PluginProcessor;
use regina_core::{AudioEffect, AudioEffectKind};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Geçiş yönü.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeDir {
    In,
    Out,
}

/// Zincirdeki bir efekt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectSpec {
    pub kind: AudioEffectKind,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// CLAP eklentisi: (dosya yolu, eklenti kimliği).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<(std::path::PathBuf, String)>,
}

impl EffectSpec {
    pub fn to_effect(&self) -> AudioEffect {
        let mut e = AudioEffect::new(self.kind);
        for (k, v) in &self.params {
            e.params.insert(k.clone(), *v);
        }
        e.enabled = self.enabled;
        e.plugin = self.plugin.clone();
        e
    }

    pub fn from_effect(e: &AudioEffect) -> Self {
        EffectSpec {
            kind: e.kind,
            params: e.params.clone(),
            enabled: e.enabled,
            plugin: e.plugin.clone(),
        }
    }
}

fn yes() -> bool {
    true
}
fn peak_default() -> f32 {
    -1.0
}
fn lufs_default() -> f64 {
    -16.0
}
fn half() -> f32 {
    0.5
}
fn one() -> f64 {
    1.0
}
fn denoise_default() -> f32 {
    14.0
}
fn hum_default() -> f32 {
    50.0
}
fn harmonics_default() -> u32 {
    6
}
fn declip_default() -> f32 {
    0.99
}
fn quiet_th() -> f32 {
    -45.0
}
fn quiet_red() -> f32 {
    12.0
}
fn spectral_db() -> f32 {
    -30.0
}
fn silence_th() -> f32 {
    -50.0
}
fn silence_min() -> f64 {
    0.8
}
fn silence_keep() -> f64 {
    0.25
}

/// Ses komutları.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WaveCommand {
    // --- Düzenleme ---
    /// Aralığı siler (sonrası sola kayar).
    Delete {
        start: f64,
        end: f64,
    },
    /// Yalnız aralık kalır.
    Trim {
        start: f64,
        end: f64,
    },
    /// Aralığı sessizleştirir (uzunluk aynı).
    Silence {
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    InsertSilence {
        at: f64,
        duration: f64,
    },
    /// Ses dosyasını `at` konumuna ekler (`at` yoksa sona).
    InsertFile {
        path: String,
        #[serde(default)]
        at: Option<f64>,
    },
    /// Sessiz bölgeleri `keep` saniyeye kısaltır (konuşma / podcast).
    StripSilence {
        #[serde(default = "silence_th")]
        threshold_db: f32,
        #[serde(default = "silence_min")]
        min_duration: f64,
        #[serde(default = "silence_keep")]
        keep: f64,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
    },
    // --- Düzey ve biçim ---
    Gain {
        db: f32,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    /// Giriş / çıkış geçişi: aralık verilirse aralık boyunca, yoksa baştan / sondan `duration`.
    Fade {
        direction: FadeDir,
        #[serde(default)]
        duration: Option<f64>,
        #[serde(default)]
        curve: Curve,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    /// Tepeyi `peak_db`ye getirir.
    Normalize {
        #[serde(default = "peak_default")]
        peak_db: f32,
        /// Her kanal ayrı ayrı.
        #[serde(default)]
        independent: bool,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    /// Ses yüksekliği normalleştirme (LUFS), gerçek tepe tavanıyla.
    Loudness {
        #[serde(default = "lufs_default")]
        target_lufs: f64,
        #[serde(default = "peak_ceiling_default")]
        peak_ceiling: f64,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
    },
    Reverse {
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    Invert {
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    RemoveDc {
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    // --- Efekt ve onarım ---
    /// Efekt zincirini yıkıcı olarak uygular (mikserdeki efektlerle aynı).
    Effect {
        chain: Vec<EffectSpec>,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    /// Yıkıcı olmayan efekt rafını ayarlar: oynatmada duyulur, dışa aktarmada işlenir.
    SetRack {
        chain: Vec<EffectSpec>,
    },
    /// Rafı örneklere yazar (aralık verilmezse bütün belge) ve rafı boşaltır.
    ApplyRack {
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
    },
    Denoise {
        #[serde(default = "denoise_default")]
        reduction_db: f32,
        #[serde(default = "half")]
        sensitivity: f32,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    Dehum {
        #[serde(default = "hum_default")]
        freq: f32,
        #[serde(default = "harmonics_default")]
        harmonics: u32,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    Declick {
        #[serde(default = "half")]
        sensitivity: f32,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    Declip {
        #[serde(default = "declip_default")]
        threshold: f32,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    /// Eşiğin altındaki bölümleri (nefes, oda gürültüsü) kısar.
    ReduceQuiet {
        #[serde(default = "quiet_th")]
        threshold_db: f32,
        #[serde(default = "quiet_red")]
        reduction_db: f32,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    /// Spektral düzenleme: zaman-frekans dikdörtgenini `db` kadar değiştirir.
    SpectralAttenuate {
        start: f64,
        end: f64,
        low_hz: f32,
        high_hz: f32,
        #[serde(default = "spectral_db")]
        db: f32,
        #[serde(default)]
        channels: Option<Vec<usize>>,
    },
    // --- Zaman ve perde ---
    /// Zaman esnetme / perde kaydırma (Signalsmith Stretch). `tempo` 2 = iki kat hızlı.
    Stretch {
        #[serde(default = "one")]
        tempo: f64,
        #[serde(default)]
        semitones: f32,
        /// Uzunluğa sığdır: aralığın yeni süresi (saniye); verilirse `tempo` yok sayılır.
        #[serde(default)]
        duration: Option<f64>,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
    },
    Resample {
        rate: u32,
    },
    // --- Kanallar ---
    MixToMono,
    MonoToStereo,
    SwapChannels,
    RemoveChannel {
        channel: usize,
    },
    // --- İşaretçiler ---
    AddMarker {
        at: f64,
        #[serde(default)]
        name: Option<String>,
    },
    AddRegion {
        start: f64,
        end: f64,
        #[serde(default)]
        name: Option<String>,
    },
    RemoveMarker {
        marker: String,
    },
    RenameMarker {
        marker: String,
        name: String,
    },
    MoveMarker {
        marker: String,
        start: f64,
        #[serde(default)]
        end: Option<f64>,
    },
    Rename {
        name: String,
    },
}

fn peak_ceiling_default() -> f64 {
    -1.0
}

impl WaveCommand {
    /// Geçmiş etiketi (Türkçe; arayüz `tr_str` ile çevirir).
    pub fn label(&self) -> &'static str {
        use WaveCommand as C;
        match self {
            C::Delete { .. } => "Sil",
            C::Trim { .. } => "Kırp",
            C::Silence { .. } => "Sessizleştir",
            C::InsertSilence { .. } => "Sessizlik ekle",
            C::InsertFile { .. } => "Dosya ekle",
            C::StripSilence { .. } => "Sessizlikleri kısalt",
            C::Gain { .. } => "Kazanç",
            C::Fade { direction: FadeDir::In, .. } => "Giriş geçişi",
            C::Fade { direction: FadeDir::Out, .. } => "Çıkış geçişi",
            C::Normalize { .. } => "Normalleştir",
            C::Loudness { .. } => "Ses yüksekliği eşitle",
            C::Reverse { .. } => "Ters çevir",
            C::Invert { .. } => "Fazı ters çevir",
            C::RemoveDc { .. } => "DC kaymasını kaldır",
            C::Effect { .. } => "Efekt uygula",
            C::SetRack { .. } => "Efekt rafı",
            C::ApplyRack { .. } => "Rafı uygula",
            C::Denoise { .. } => "Gürültü azalt",
            C::Dehum { .. } => "Uğultu gider",
            C::Declick { .. } => "Tık gider",
            C::Declip { .. } => "Kırpılma onar",
            C::ReduceQuiet { .. } => "Sessiz bölümleri kıs",
            C::SpectralAttenuate { .. } => "Spektral düzenleme",
            C::Stretch { tempo, duration: None, .. } if (*tempo - 1.0).abs() < 1e-9 => {
                "Perde kaydır"
            }
            C::Stretch { .. } => "Zaman esnet",
            C::Resample { .. } => "Örnekleme hızı",
            C::MixToMono => "Monoya indir",
            C::MonoToStereo => "Stereoya çevir",
            C::SwapChannels => "Kanalları değiştir",
            C::RemoveChannel { .. } => "Kanalı kaldır",
            C::AddMarker { .. } => "İşaretçi ekle",
            C::AddRegion { .. } => "Bölge ekle",
            C::RemoveMarker { .. } => "İşaretçiyi sil",
            C::RenameMarker { .. } => "İşaretçiyi adlandır",
            C::MoveMarker { .. } => "İşaretçiyi taşı",
            C::Rename { .. } => "Yeniden adlandır",
        }
    }
}

/// Bütün komut etiketleri (çeviri testi için).
pub const LABELS: &[&str] = &[
    "Sil",
    "Kırp",
    "Sessizleştir",
    "Sessizlik ekle",
    "Dosya ekle",
    "Sessizlikleri kısalt",
    "Kazanç",
    "Giriş geçişi",
    "Çıkış geçişi",
    "Normalleştir",
    "Ses yüksekliği eşitle",
    "Ters çevir",
    "Fazı ters çevir",
    "DC kaymasını kaldır",
    "Efekt uygula",
    "Efekt rafı",
    "Rafı uygula",
    "Gürültü azalt",
    "Uğultu gider",
    "Tık gider",
    "Kırpılma onar",
    "Sessiz bölümleri kıs",
    "Spektral düzenleme",
    "Perde kaydır",
    "Zaman esnet",
    "Örnekleme hızı",
    "Monoya indir",
    "Stereoya çevir",
    "Kanalları değiştir",
    "Kanalı kaldır",
    "İşaretçi ekle",
    "Bölge ekle",
    "İşaretçiyi sil",
    "İşaretçiyi adlandır",
    "İşaretçiyi taşı",
    "Yeniden adlandır",
    "Düzenle",
];

/// Toplu komutların geçmiş etiketi.
pub fn label_for(cmds: &[WaveCommand]) -> String {
    match cmds {
        [] => "Düzenle".into(),
        [one] => one.label().into(),
        [first, ..] => {
            if cmds.iter().all(|c| c.label() == first.label()) {
                first.label().into()
            } else {
                "Düzenle".into()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommandError {
    pub index: usize,
    pub message: String,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "komut {}: {}", self.index + 1, self.message)
    }
}

impl std::error::Error for CommandError {}

/// Uygulama bağlamı: CLAP eklentileri için işleyici üretici (yoksa eklentiler atlanır).
#[derive(Default)]
pub struct Ctx<'a> {
    pub plugins: Option<&'a dyn Fn() -> Box<dyn PluginProcessor>>,
}

/// Komutları sırayla uygular; biri başarısız olursa belge değişmez.
pub fn apply_all(doc: &mut WaveDoc, cmds: &[WaveCommand]) -> Result<Vec<Value>, CommandError> {
    apply_all_with(doc, cmds, &Ctx::default())
}

pub fn apply_all_with(
    doc: &mut WaveDoc,
    cmds: &[WaveCommand],
    ctx: &Ctx,
) -> Result<Vec<Value>, CommandError> {
    let mut work = doc.clone();
    let mut out = Vec::with_capacity(cmds.len());
    for (index, c) in cmds.iter().enumerate() {
        match apply(&mut work, c, ctx) {
            Ok(v) => out.push(v),
            Err(message) => return Err(CommandError { index, message }),
        }
    }
    *doc = work;
    Ok(out)
}

fn check_time(v: f64, what: &str) -> Result<(), String> {
    if !v.is_finite() || v < 0.0 {
        return Err(format!("{what} geçersiz: {v}"));
    }
    Ok(())
}

/// Saniye aralığını kare aralığına çevirir (yoksa bütün belge).
fn range(doc: &WaveDoc, start: Option<f64>, end: Option<f64>) -> Result<(usize, usize), String> {
    if let Some(s) = start {
        check_time(s, "start")?;
    }
    if let Some(e) = end {
        check_time(e, "end")?;
    }
    let a = start.map(|s| doc.frame_at(s)).unwrap_or(0);
    let b = end.map(|e| doc.frame_at(e)).unwrap_or(doc.frames());
    if b <= a {
        return Err(format!(
            "boş aralık ({:.3} – {:.3} sn; belge {:.3} sn)",
            doc.secs(a),
            doc.secs(b),
            doc.duration_secs()
        ));
    }
    Ok((a, b))
}

fn channels(doc: &WaveDoc, ch: &Option<Vec<usize>>) -> Result<Vec<usize>, String> {
    if let Some(v) = ch {
        if let Some(bad) = v.iter().find(|c| **c >= doc.channel_count()) {
            return Err(format!("kanal {bad} yok (belgede {} kanal var)", doc.channel_count()));
        }
    }
    Ok(ops::chans(doc, ch.as_deref()))
}

/// İşaretçiyi kimlik, ad ya da sıra numarasıyla (1'den) bulur.
pub fn resolve_marker(doc: &WaveDoc, spec: &str) -> Result<MarkerId, String> {
    let s = spec.trim();
    if let Ok(u) = uuid::Uuid::parse_str(s) {
        if doc.marker(MarkerId(u)).is_some() {
            return Ok(MarkerId(u));
        }
    }
    let lower = s.to_lowercase();
    if let Some(m) = doc
        .markers
        .iter()
        .find(|m| m.name == s)
        .or_else(|| doc.markers.iter().find(|m| m.name.to_lowercase() == lower))
    {
        return Ok(m.id);
    }
    if let Ok(i) = s.parse::<usize>() {
        if i >= 1 && i <= doc.markers.len() {
            return Ok(doc.markers[i - 1].id);
        }
    }
    Err(format!("işaretçi bulunamadı: {s}"))
}

fn next_marker_name(doc: &WaveDoc, region: bool) -> String {
    let base = if region { "Bölge" } else { "İşaretçi" };
    let n = doc.markers.iter().filter(|m| m.is_region() == region).count() + 1;
    format!("{base} {n}")
}

/// Tek komutu uygular; sonuç (JSON) döner.
pub fn apply(doc: &mut WaveDoc, cmd: &WaveCommand, ctx: &Ctx) -> Result<Value, String> {
    use WaveCommand as C;
    let rate = doc.sample_rate as f64;
    match cmd {
        C::Delete { start, end } => {
            let (a, b) = range(doc, Some(*start), Some(*end))?;
            ops::delete(doc, a, b);
            Ok(json!({"deleted": (b - a) as f64 / rate, "duration": doc.duration_secs()}))
        }
        C::Trim { start, end } => {
            let (a, b) = range(doc, Some(*start), Some(*end))?;
            ops::trim(doc, a, b);
            Ok(json!({"duration": doc.duration_secs()}))
        }
        C::Silence { start, end, channels: ch } => {
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            ops::silence(doc, a, b, &ch);
            Ok(Value::Null)
        }
        C::InsertSilence { at, duration } => {
            check_time(*at, "at")?;
            if !(duration.is_finite() && *duration > 0.0 && *duration <= 3600.0) {
                return Err("duration 0 ile 3600 sn arasında olmalı".into());
            }
            let at = doc.frame_at(*at);
            ops::insert_silence(doc, at, (duration * rate).round() as usize);
            Ok(json!({"duration": doc.duration_secs()}))
        }
        C::InsertFile { path, at } => {
            let at = match at {
                Some(t) => {
                    check_time(*t, "at")?;
                    doc.frame_at(*t)
                }
                None => doc.frames(),
            };
            let mut other =
                crate::file::open(std::path::Path::new(path)).map_err(|e| e.to_string())?;
            if other.sample_rate != doc.sample_rate {
                ops::resample(&mut other, doc.sample_rate);
            }
            let n = other.channel_count();
            let data = other.interleaved(0, other.frames());
            ops::insert_interleaved(doc, at, &data, n);
            Ok(json!({"inserted": other.duration_secs(), "duration": doc.duration_secs()}))
        }
        C::StripSilence { threshold_db, min_duration, keep, start, end } => {
            let (a, b) = range(doc, *start, *end)?;
            if !(min_duration.is_finite() && *min_duration > 0.0)
                || !(keep.is_finite() && *keep >= 0.0)
            {
                return Err("min_duration > 0 ve keep ≥ 0 olmalı".into());
            }
            let keep = ((keep * rate) as usize).min((min_duration * rate) as usize);
            let regions = measure::find_silence(doc, a, b, *threshold_db, *min_duration);
            let mut removed = 0usize;
            // Sondan başa sil: önceki konumlar kaymaz
            for (s, e) in regions.iter().rev() {
                let half = keep / 2;
                let (ds, de) = (s + half, e.saturating_sub(keep - half));
                if de > ds {
                    ops::delete(doc, ds, de);
                    removed += de - ds;
                }
            }
            Ok(
                json!({"regions": regions.len(), "removed": removed as f64 / rate, "duration": doc.duration_secs()}),
            )
        }
        C::Gain { db, start, end, channels: ch } => {
            if !db.is_finite() || db.abs() > 96.0 {
                return Err("db -96..96 olmalı".into());
            }
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            ops::gain(doc, a, b, &ch, *db);
            Ok(Value::Null)
        }
        C::Fade { direction, duration, curve, start, end, channels: ch } => {
            let (a, b) = match (start, end, duration) {
                (None, None, Some(d)) => {
                    check_time(*d, "duration")?;
                    let n = ((d * rate) as usize).min(doc.frames());
                    match direction {
                        FadeDir::In => (0, n),
                        FadeDir::Out => (doc.frames() - n, doc.frames()),
                    }
                }
                _ => range(doc, *start, *end)?,
            };
            if b <= a {
                return Err("boş aralık".into());
            }
            let ch = channels(doc, ch)?;
            ops::fade(doc, a, b, &ch, *direction == FadeDir::In, *curve);
            Ok(json!({"start": doc.secs(a), "end": doc.secs(b)}))
        }
        C::Normalize { peak_db, independent, start, end, channels: ch } => {
            if !peak_db.is_finite() || *peak_db > 0.0 || *peak_db < -60.0 {
                return Err("peak_db -60..0 olmalı".into());
            }
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            let g = ops::normalize(doc, a, b, &ch, *peak_db, *independent);
            Ok(json!({"gain_db": g}))
        }
        C::Loudness { target_lufs, peak_ceiling, start, end } => {
            if !(-70.0..=0.0).contains(target_lufs) || !(-20.0..=0.0).contains(peak_ceiling) {
                return Err("target_lufs -70..0, peak_ceiling -20..0 olmalı".into());
            }
            let (a, b) = range(doc, *start, *end)?;
            let before = measure::loudness(doc, a, b);
            if !before.integrated.is_finite() {
                return Err("ses yüksekliği ölçülemedi (aralık çok kısa ya da sessiz)".into());
            }
            let g =
                regina_audio::loudness::normalization_gain(&before, *target_lufs, *peak_ceiling);
            let all = ops::chans(doc, None);
            ops::gain(doc, a, b, &all, g as f32);
            Ok(json!({
                "before_lufs": before.integrated,
                "gain_db": g,
                "after_lufs": before.integrated + g,
                "true_peak_db": before.true_peak + g,
                "limited_by_peak": g < target_lufs - before.integrated - 0.01,
            }))
        }
        C::Reverse { start, end, channels: ch } => {
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            ops::reverse(doc, a, b, &ch);
            Ok(Value::Null)
        }
        C::Invert { start, end, channels: ch } => {
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            ops::invert(doc, a, b, &ch);
            Ok(Value::Null)
        }
        C::RemoveDc { start, end, channels: ch } => {
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            ops::remove_dc(doc, a, b, &ch);
            Ok(Value::Null)
        }
        C::Effect { chain, start, end, channels: ch } => {
            if chain.is_empty() {
                return Err("chain boş".into());
            }
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            let effects: Vec<AudioEffect> = chain.iter().map(EffectSpec::to_effect).collect();
            let needs_plugin =
                effects.iter().any(|e| e.enabled && e.kind == AudioEffectKind::Plugin);
            if needs_plugin && ctx.plugins.is_none() {
                return Err("CLAP eklentileri bu kipte kullanılamıyor".into());
            }
            ops::apply_chain(doc, a, b, &ch, &effects, ctx.plugins.map(|f| f()));
            Ok(Value::Null)
        }
        C::SetRack { chain } => {
            if chain.iter().any(|e| e.kind == AudioEffectKind::Plugin) && ctx.plugins.is_none() {
                return Err("CLAP eklentileri bu kipte kullanılamıyor".into());
            }
            doc.rack = chain.iter().map(EffectSpec::to_effect).collect();
            Ok(json!({"effects": doc.rack.len()}))
        }
        C::ApplyRack { start, end } => {
            if !doc.has_rack() {
                return Err("efekt rafı boş".into());
            }
            let (a, b) = range(doc, *start, *end)?;
            let all = ops::chans(doc, None);
            let rack = std::mem::take(&mut doc.rack);
            ops::apply_chain(doc, a, b, &all, &rack, ctx.plugins.map(|f| f()));
            Ok(Value::Null)
        }
        C::Denoise { reduction_db, sensitivity, start, end, channels: ch } => {
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            let mut e = AudioEffect::new(AudioEffectKind::SpectralDenoise);
            e.params.insert("reduction".into(), reduction_db.clamp(0.0, 40.0));
            e.params.insert("sensitivity".into(), sensitivity.clamp(0.0, 1.0));
            ops::apply_chain(doc, a, b, &ch, &[e], None);
            Ok(Value::Null)
        }
        C::Dehum { freq, harmonics, start, end, channels: ch } => {
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            let mut e = AudioEffect::new(AudioEffectKind::HumRemoval);
            e.params.insert("freq".into(), if *freq >= 55.0 { 60.0 } else { 50.0 });
            e.params.insert("harmonics".into(), (*harmonics).clamp(1, 12) as f32);
            ops::apply_chain(doc, a, b, &ch, &[e], None);
            Ok(Value::Null)
        }
        C::Declick { sensitivity, start, end, channels: ch } => {
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            let n = ops::declick(doc, a, b, &ch, *sensitivity);
            Ok(json!({"fixed": n}))
        }
        C::Declip { threshold, start, end, channels: ch } => {
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            let n = ops::declip(doc, a, b, &ch, *threshold);
            Ok(json!({"fixed": n}))
        }
        C::ReduceQuiet { threshold_db, reduction_db, start, end, channels: ch } => {
            let (a, b) = range(doc, *start, *end)?;
            let ch = channels(doc, ch)?;
            let n = ops::reduce_quiet(doc, a, b, &ch, *threshold_db, *reduction_db);
            Ok(json!({"regions": n}))
        }
        C::SpectralAttenuate { start, end, low_hz, high_hz, db, channels: ch } => {
            let (a, b) = range(doc, Some(*start), Some(*end))?;
            let ch = channels(doc, ch)?;
            if !(low_hz.is_finite() && high_hz.is_finite() && low_hz < high_hz && *low_hz >= 0.0) {
                return Err("0 ≤ low_hz < high_hz olmalı".into());
            }
            if !db.is_finite() || db.abs() > 96.0 {
                return Err("db -96..96 olmalı".into());
            }
            spectrum::attenuate(doc, a, b, &ch, *low_hz, *high_hz, *db);
            Ok(Value::Null)
        }
        C::Stretch { tempo, semitones, duration, start, end } => {
            let (a, b) = range(doc, *start, *end)?;
            let tempo = match duration {
                Some(d) if d.is_finite() && *d > 0.0 => (b - a) as f64 / rate / d,
                Some(d) => return Err(format!("duration geçersiz: {d}")),
                None => *tempo,
            };
            if !(0.1..=10.0).contains(&tempo) || !(-24.0..=24.0).contains(semitones) {
                return Err("tempo 0.1..10 (süre oranı), semitones -24..24 olmalı".into());
            }
            let n = ops::stretch(doc, a, b, tempo, *semitones);
            Ok(json!({"new_length": n as f64 / rate, "duration": doc.duration_secs()}))
        }
        C::Resample { rate: r } => {
            if !(crate::MIN_RATE..=crate::MAX_RATE).contains(r) {
                return Err(format!("rate {}..{} olmalı", crate::MIN_RATE, crate::MAX_RATE));
            }
            ops::resample(doc, *r);
            Ok(json!({"frames": doc.frames()}))
        }
        C::MixToMono => {
            ops::mix_to_mono(doc);
            Ok(Value::Null)
        }
        C::MonoToStereo => {
            if doc.channel_count() != 1 {
                return Err("belge mono değil".into());
            }
            ops::mono_to_stereo(doc);
            Ok(Value::Null)
        }
        C::SwapChannels => {
            if doc.channel_count() < 2 {
                return Err("en az iki kanal gerekir".into());
            }
            ops::swap_channels(doc);
            Ok(Value::Null)
        }
        C::RemoveChannel { channel } => {
            if doc.channel_count() < 2 {
                return Err("son kanal kaldırılamaz".into());
            }
            if *channel >= doc.channel_count() {
                return Err(format!("kanal {channel} yok"));
            }
            doc.channels.remove(*channel);
            Ok(Value::Null)
        }
        C::AddMarker { at, name } => {
            check_time(*at, "at")?;
            let m = Marker {
                id: MarkerId::new(),
                name: name.clone().unwrap_or_else(|| next_marker_name(doc, false)),
                start: doc.frame_at(*at) as u64,
                end: None,
            };
            let id = m.id;
            doc.markers.push(m);
            doc.tidy_markers();
            Ok(json!({"marker": id.to_string()}))
        }
        C::AddRegion { start, end, name } => {
            let (a, b) = range(doc, Some(*start), Some(*end))?;
            let m = Marker {
                id: MarkerId::new(),
                name: name.clone().unwrap_or_else(|| next_marker_name(doc, true)),
                start: a as u64,
                end: Some(b as u64),
            };
            let id = m.id;
            doc.markers.push(m);
            doc.tidy_markers();
            Ok(json!({"marker": id.to_string()}))
        }
        C::RemoveMarker { marker } => {
            let id = resolve_marker(doc, marker)?;
            doc.markers.retain(|m| m.id != id);
            Ok(Value::Null)
        }
        C::RenameMarker { marker, name } => {
            let id = resolve_marker(doc, marker)?;
            if let Some(m) = doc.markers.iter_mut().find(|m| m.id == id) {
                m.name = name.trim().to_string();
            }
            Ok(Value::Null)
        }
        C::MoveMarker { marker, start, end } => {
            let id = resolve_marker(doc, marker)?;
            check_time(*start, "start")?;
            let s = doc.frame_at(*start) as u64;
            let e = match end {
                Some(e) => {
                    check_time(*e, "end")?;
                    Some(doc.frame_at(*e) as u64)
                }
                None => None,
            };
            if let Some(m) = doc.markers.iter_mut().find(|m| m.id == id) {
                if m.is_region() && e.is_none() {
                    let len = m.end.unwrap_or(m.start) - m.start;
                    m.start = s;
                    m.end = Some(s + len);
                } else {
                    m.start = s;
                    m.end = e.filter(|_| m.is_region()).map(|e| e.max(s));
                }
            }
            doc.tidy_markers();
            Ok(Value::Null)
        }
        C::Rename { name } => {
            let n = name.trim();
            if n.is_empty() {
                return Err("ad boş olamaz".into());
            }
            doc.name = n.to_string();
            Ok(Value::Null)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> WaveDoc {
        let v: Vec<f32> = (0..48_000 * 4).map(|i| ((i as f32) * 0.05).sin() * 0.25).collect();
        WaveDoc::from_interleaved("t", 48_000, 1, &v)
    }

    #[test]
    fn json_roundtrip_and_labels() {
        let cmds: Vec<WaveCommand> = serde_json::from_value(json!([
            {"op": "gain", "db": -3.0, "start": 1.0, "end": 2.0},
            {"op": "fade", "direction": "in", "duration": 0.5, "curve": "s_curve"},
            {"op": "effect", "chain": [{"kind": "Compressor", "params": {"threshold": -20.0}}]},
            {"op": "add_region", "start": 0.5, "end": 1.5, "name": "Giriş"},
            {"op": "mix_to_mono"}
        ]))
        .expect("komutlar");
        assert_eq!(cmds.len(), 5);
        assert_eq!(cmds[0].label(), "Kazanç");
        let back = serde_json::to_value(&cmds).expect("json");
        assert_eq!(serde_json::from_value::<Vec<WaveCommand>>(back).expect("geri"), cmds);
        for c in &cmds {
            assert!(LABELS.contains(&c.label()), "{}", c.label());
        }
    }

    #[test]
    fn batch_is_all_or_nothing() {
        let mut d = doc();
        let before = d.clone();
        let err = apply_all(
            &mut d,
            &[
                WaveCommand::Gain { db: -6.0, start: None, end: None, channels: None },
                WaveCommand::Delete { start: 3.0, end: 2.0 },
            ],
        )
        .expect_err("ikinci komut geçersiz");
        assert_eq!(err.index, 1);
        assert_eq!(d, before);
    }

    #[test]
    fn strip_silence_shortens_pauses() {
        let mut v = vec![0.3f32; 48_000 * 3];
        v[48_000..96_000].fill(0.0); // 1 sn sessizlik
        let mut d = WaveDoc::from_interleaved("t", 48_000, 1, &v);
        let r = apply(
            &mut d,
            &WaveCommand::StripSilence {
                threshold_db: -50.0,
                min_duration: 0.5,
                keep: 0.2,
                start: None,
                end: None,
            },
            &Ctx::default(),
        )
        .expect("uygulanmalı");
        assert_eq!(r["regions"], 1);
        assert!((d.duration_secs() - 2.2).abs() < 0.02, "{}", d.duration_secs());
    }

    #[test]
    fn markers_by_name_and_index() {
        let mut d = doc();
        apply_all(
            &mut d,
            &[
                WaveCommand::AddMarker { at: 2.0, name: Some("Vurgu".into()) },
                WaveCommand::AddRegion { start: 0.5, end: 1.0, name: None },
            ],
        )
        .expect("eklenmeli");
        assert_eq!(d.markers.len(), 2);
        assert_eq!(d.markers[0].name, "Bölge 1");
        let id = resolve_marker(&d, "vurgu").expect("adla");
        assert_eq!(resolve_marker(&d, "2").expect("sırayla"), id);
        apply_all(&mut d, &[WaveCommand::MoveMarker { marker: "1".into(), start: 3.0, end: None }])
            .expect("taşı");
        let r = d.markers.iter().find(|m| m.is_region()).expect("bölge");
        assert_eq!((r.start, r.end), (144_000, Some(168_000)));
    }

    #[test]
    fn loudness_command_reaches_target() {
        let mut d = doc();
        let r = apply(
            &mut d,
            &WaveCommand::Loudness {
                target_lufs: -23.0,
                peak_ceiling: -1.0,
                start: None,
                end: None,
            },
            &Ctx::default(),
        )
        .expect("uygulanmalı");
        let after = measure::loudness(&d, 0, d.frames()).integrated;
        assert!((after + 23.0).abs() < 0.3, "{after} {r}");
    }

    /// Goertzel: `hz` frekansının genliği (normalleştirilmiş).
    fn tone_level(v: &[f32], rate: f32, hz: f32) -> f32 {
        let w = 2.0 * std::f32::consts::PI * hz / rate;
        let k = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for &x in v {
            let s0 = x + k * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - k * s1 * s2).max(0.0).sqrt() / v.len() as f32
    }

    /// Kabul ölçütü (Faz 11): uğultulu, gürültülü, tıklı ve uzun duraklı bir "konuşma"
    /// kaydı, ajan tarifindeki podcast temizliğiyle tek seferde yayına hazır hale gelir.
    #[test]
    fn podcast_cleanup_end_to_end() {
        let rate = 48_000usize;
        let mut seed = 0x2545_f491_u32;
        let mut noise = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32) * 2.0 - 1.0
        };
        let n = rate * 6;
        let mut v = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / rate as f32;
            // 0–2 sn ve 3.5–6 sn "konuşma" (220 / 440 Hz, hece zarfı), arada 1.5 sn durak.
            let speaking = !(2.0..3.5).contains(&t);
            let env = if speaking {
                0.5 + 0.5 * (t * 2.0 * std::f32::consts::PI * 4.0).sin()
            } else {
                0.0
            };
            let voice = env
                * (0.12 * (t * 2.0 * std::f32::consts::PI * 220.0).sin()
                    + 0.05 * (t * 2.0 * std::f32::consts::PI * 440.0).sin());
            let hum = 0.02 * (t * 2.0 * std::f32::consts::PI * 50.0).sin();
            v.push(voice + hum + 0.002 * noise());
        }
        for c in [rate / 2, rate + 1234, rate * 4 + 77] {
            v[c] = 0.9; // tıklar
        }
        let mut d = WaveDoc::from_interleaved("podcast", rate as u32, 1, &v);
        let hum_before = tone_level(&v[..rate * 2], rate as f32, 50.0)
            / tone_level(&v[..rate * 2], rate as f32, 220.0);

        let cmds: Vec<WaveCommand> = serde_json::from_value(json!([
            {"op": "dehum", "freq": 50},
            {"op": "denoise", "reduction_db": 12},
            {"op": "declick"},
            {"op": "strip_silence", "threshold_db": -50, "min_duration": 0.8, "keep": 0.3},
            {"op": "effect", "chain": [
                {"kind": "Eq", "params": {"hpf": 80, "mid_freq": 3500, "mid_gain": 2.5}},
                {"kind": "Compressor", "params": {"threshold": -22, "ratio": 3, "makeup": 4}},
                {"kind": "DeEsser"}
            ]},
            {"op": "loudness", "target_lufs": -16, "peak_ceiling": -1}
        ]))
        .expect("tarif komutları");
        let results = apply_all(&mut d, &cmds).expect("temizlik uygulanmalı");

        // Durak kısaldı (1.5 sn → 0.3 sn civarı).
        assert!(d.duration_secs() < 5.2 && d.duration_secs() > 4.0, "{}", d.duration_secs());
        // Hedef ses yüksekliği ve gerçek tepe tavanı.
        let lr = measure::loudness(&d, 0, d.frames());
        assert!((lr.integrated + 16.0).abs() < 0.5, "{} {}", lr.integrated, results[5]);
        assert!(lr.true_peak <= -0.8, "{}", lr.true_peak);
        // Uğultu konuşmaya göre en az 20 dB azaldı.
        let out = d.interleaved(0, rate * 2);
        let hum_after = tone_level(&out, rate as f32, 50.0) / tone_level(&out, rate as f32, 220.0);
        let drop_db = 20.0 * (hum_before / hum_after.max(1e-9)).log10();
        assert!(drop_db > 20.0, "uğultu yalnız {drop_db:.1} dB azaldı");
        // Tıklar gitti: hiçbir örnek konuşma zarfının çok üstünde değil.
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let rms = (out.iter().map(|x| x * x).sum::<f32>() / out.len() as f32).sqrt();
        assert!(peak / rms < 6.0, "tepe / RMS {}", peak / rms);
    }
}
