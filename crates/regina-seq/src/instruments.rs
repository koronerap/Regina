//! Yerleşik enstrümanlar (Faz 15).
//!
//! - [`Synth`]: çıkarımlı synth. İki osilatör (testere / kare / üçgen / sinüs, PolyBLEP), alt
//!   osilatör, gürültü, durum değişkenli filtre (alçak / yüksek / bant geçiren), ses ve filtre
//!   zarfları, LFO, kayma (glide); çok sesli ya da tek sesli (legato).
//! - [`Sampler`]: bölgelere (zone) yerleşmiş örnekler; perde izleme, ADSR, filtre, tek vuruş ya da
//!   döngü.
//! - [`DrumMachine`]: sentezlenmiş davul seti (GM davul notaları). Bir pada örnek bölgesi
//!   bağlanırsa o çalar.
//!
//! Hepsi ses iş parçacığında bellek ayırmadan çalışır. Parametreler her blokta enstrümanın
//! `params` haritasından okunur; otomasyon ve canlı düzenleme kesintisizdir.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use regina_core::AudioEffect;

use crate::model::{Instrument, InstrumentKind, Source, Sources, Zone, db_gain};

/// Nota numarasının frekansı (A4 = 69 = 440 Hz; kesirli perde olabilir).
pub fn key_freq(key: f32) -> f32 {
    440.0 * 2f32.powf((key - 69.0) / 12.0)
}

// ---------------------------------------------------------------------------------------------
// Olaylar

/// Enstrümana giden olay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteEv {
    On {
        key: u8,
        vel: u8,
    },
    Off {
        key: u8,
    },
    Cc {
        cc: u8,
        value: u8,
    },
    /// Perde bükme, -1..1 (±2 yarım ses).
    Bend(f32),
    /// Bütün notalar hızla susar (konum atlaması, durdurma).
    AllOff,
}

/// Blok içindeki zamanlı olay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedEv {
    pub frame: u32,
    pub ev: NoteEv,
}

impl TimedEv {
    fn order(&self) -> (u32, u8) {
        let k = match self.ev {
            NoteEv::AllOff => 0,
            NoteEv::Off { .. } => 1,
            NoteEv::Cc { .. } | NoteEv::Bend(_) => 2,
            NoteEv::On { .. } => 3,
        };
        (self.frame, k)
    }
}

/// Olayları kare sırasına dizer (aynı karede önce susturma, sonra nota); bellek ayırmaz.
pub fn sort_events(ev: &mut [TimedEv]) {
    ev.sort_unstable_by_key(|e| e.order());
}

/// Ham MIDI baytlarından olay (kanal yok sayılır).
pub fn parse_midi(b: [u8; 3]) -> Option<NoteEv> {
    match b[0] & 0xF0 {
        0x90 if b[2] > 0 => Some(NoteEv::On { key: b[1] & 0x7F, vel: b[2] & 0x7F }),
        0x80 | 0x90 => Some(NoteEv::Off { key: b[1] & 0x7F }),
        0xB0 => Some(NoteEv::Cc { cc: b[1] & 0x7F, value: b[2] & 0x7F }),
        0xE0 => {
            let v = ((b[2] as i32 & 0x7F) << 7) | (b[1] as i32 & 0x7F);
            Some(NoteEv::Bend(((v - 8192) as f32 / 8192.0).clamp(-1.0, 1.0)))
        }
        _ => None,
    }
}

/// Enstrüman işleyicisi (ses iş parçacığı; bellek ayırmaz).
pub trait InstrumentProc: Send {
    /// `events` kare sırasında; `out` stereo iç içe, üzerine eklenir. `fx` eklenti
    /// enstrümanının efekt tanımıdır (yerleşiklerde `None`).
    fn process(
        &mut self,
        inst: &Instrument,
        fx: Option<&AudioEffect>,
        events: &[TimedEv],
        out: &mut [f32],
    );
    /// Gecikme (kare).
    fn latency(&self) -> u32 {
        0
    }
    /// Çalan ses sayısı (tanı ve test).
    fn active_voices(&self) -> usize {
        0
    }
}

// ---------------------------------------------------------------------------------------------
// Parametre tanımları

/// Enstrüman parametresi.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamDef {
    pub key: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    /// Tamsayı ya da seçim.
    pub stepped: bool,
    /// Seçim adları (0, 1, 2…).
    pub choices: &'static [&'static str],
}

impl ParamDef {
    /// Değeri aralığa sıkıştırır (seçimlerde yuvarlar).
    pub fn clamp(&self, v: f32) -> f32 {
        let v = if v.is_finite() { v.clamp(self.min, self.max) } else { self.default };
        if self.stepped { v.round() } else { v }
    }
}

const fn p(
    key: &'static str,
    label: &'static str,
    group: &'static str,
    min: f32,
    max: f32,
    default: f32,
    unit: &'static str,
) -> ParamDef {
    ParamDef { key, label, group, min, max, default, unit, stepped: false, choices: &[] }
}

const fn n(
    key: &'static str,
    label: &'static str,
    group: &'static str,
    min: f32,
    max: f32,
    default: f32,
    unit: &'static str,
) -> ParamDef {
    ParamDef { key, label, group, min, max, default, unit, stepped: true, choices: &[] }
}

const fn c(
    key: &'static str,
    label: &'static str,
    group: &'static str,
    choices: &'static [&'static str],
    default: f32,
) -> ParamDef {
    ParamDef {
        key,
        label,
        group,
        min: 0.0,
        max: (choices.len() - 1) as f32,
        default,
        unit: "",
        stepped: true,
        choices,
    }
}

pub const WAVES: &[&str] = &["Testere", "Kare", "Üçgen", "Sinüs"];
pub const FILTERS: &[&str] = &["Alçak geçiren", "Yüksek geçiren", "Bant geçiren"];

const G_OSC: &str = "Osilatörler";
const G_FILTER: &str = "Filtre";
const G_AMP: &str = "Ses zarfı";
const G_FENV: &str = "Filtre zarfı";
const G_LFO: &str = "LFO";
const G_MAIN: &str = "Genel";

/// Synth parametreleri (sıra [`sp`] sabitleriyle aynı).
pub const SYNTH: &[ParamDef] = &[
    c("osc1", "Osilatör 1", G_OSC, WAVES, 0.0),
    c("osc2", "Osilatör 2", G_OSC, WAVES, 1.0),
    n("osc2_semi", "Osilatör 2 perdesi", G_OSC, -24.0, 24.0, 0.0, "st"),
    p("osc2_fine", "Osilatör 2 ince ayar", G_OSC, -100.0, 100.0, 7.0, "cent"),
    p("mix", "Osilatör 2 karışımı", G_OSC, 0.0, 1.0, 0.5, ""),
    p("pw", "Darbe genişliği", G_OSC, 0.05, 0.95, 0.5, ""),
    p("sub", "Alt osilatör", G_OSC, 0.0, 1.0, 0.0, ""),
    p("noise", "Gürültü", G_OSC, 0.0, 1.0, 0.0, ""),
    p("cutoff", "Kesim frekansı", G_FILTER, 20.0, 20000.0, 6000.0, "Hz"),
    p("reso", "Rezonans", G_FILTER, 0.0, 1.0, 0.2, ""),
    c("ftype", "Filtre türü", G_FILTER, FILTERS, 0.0),
    p("env_amt", "Zarf miktarı", G_FILTER, -1.0, 1.0, 0.3, ""),
    p("key_track", "Tuş izleme", G_FILTER, 0.0, 1.0, 0.5, ""),
    p("attack", "Atak", G_AMP, 0.0, 5000.0, 5.0, "ms"),
    p("decay", "Azalma", G_AMP, 1.0, 5000.0, 300.0, "ms"),
    p("sustain", "Sürme", G_AMP, 0.0, 1.0, 0.7, ""),
    p("release", "Bırakma", G_AMP, 1.0, 10000.0, 250.0, "ms"),
    p("f_attack", "Filtre atağı", G_FENV, 0.0, 5000.0, 2.0, "ms"),
    p("f_decay", "Filtre azalması", G_FENV, 1.0, 5000.0, 400.0, "ms"),
    p("f_sustain", "Filtre sürmesi", G_FENV, 0.0, 1.0, 0.3, ""),
    p("f_release", "Filtre bırakması", G_FENV, 1.0, 10000.0, 300.0, "ms"),
    p("lfo_rate", "LFO hızı", G_LFO, 0.05, 20.0, 5.0, "Hz"),
    p("lfo_pitch", "LFO → perde", G_LFO, 0.0, 100.0, 0.0, "cent"),
    p("lfo_cutoff", "LFO → kesim", G_LFO, 0.0, 1.0, 0.0, ""),
    p("glide", "Kayma", G_MAIN, 0.0, 2000.0, 0.0, "ms"),
    n("voices", "Ses sayısı", G_MAIN, 1.0, 32.0, 16.0, ""),
    p("vel_sens", "Vuruş duyarlılığı", G_MAIN, 0.0, 1.0, 0.6, ""),
    p("gain", "Kazanç", G_MAIN, -48.0, 12.0, -6.0, "dB"),
];

/// [`SYNTH`] sıraları.
mod sp {
    pub const OSC1: usize = 0;
    pub const OSC2: usize = 1;
    pub const SEMI: usize = 2;
    pub const FINE: usize = 3;
    pub const MIX: usize = 4;
    pub const PW: usize = 5;
    pub const SUB: usize = 6;
    pub const NOISE: usize = 7;
    pub const CUTOFF: usize = 8;
    pub const RESO: usize = 9;
    pub const FTYPE: usize = 10;
    pub const ENV_AMT: usize = 11;
    pub const KEY_TRACK: usize = 12;
    pub const A: usize = 13;
    pub const D: usize = 14;
    pub const S: usize = 15;
    pub const R: usize = 16;
    pub const FA: usize = 17;
    pub const FD: usize = 18;
    pub const FS: usize = 19;
    pub const FR: usize = 20;
    pub const LFO_RATE: usize = 21;
    pub const LFO_PITCH: usize = 22;
    pub const LFO_CUTOFF: usize = 23;
    pub const GLIDE: usize = 24;
    pub const VOICES: usize = 25;
    pub const VEL: usize = 26;
    pub const GAIN: usize = 27;
    pub const COUNT: usize = 28;
}

/// Örnekleyici parametreleri (sıra [`smp`] sabitleriyle aynı).
pub const SAMPLER: &[ParamDef] = &[
    n("tune", "Perde", G_MAIN, -24.0, 24.0, 0.0, "st"),
    p("fine", "İnce ayar", G_MAIN, -100.0, 100.0, 0.0, "cent"),
    p("attack", "Atak", G_AMP, 0.0, 5000.0, 1.0, "ms"),
    p("decay", "Azalma", G_AMP, 1.0, 10000.0, 1000.0, "ms"),
    p("sustain", "Sürme", G_AMP, 0.0, 1.0, 1.0, ""),
    p("release", "Bırakma", G_AMP, 1.0, 10000.0, 150.0, "ms"),
    p("cutoff", "Kesim frekansı", G_FILTER, 20.0, 20000.0, 20000.0, "Hz"),
    p("reso", "Rezonans", G_FILTER, 0.0, 1.0, 0.0, ""),
    p("vel_sens", "Vuruş duyarlılığı", G_MAIN, 0.0, 1.0, 0.6, ""),
    n("voices", "Ses sayısı", G_MAIN, 1.0, 64.0, 32.0, ""),
    p("gain", "Kazanç", G_MAIN, -48.0, 12.0, 0.0, "dB"),
];

mod smp {
    pub const TUNE: usize = 0;
    pub const FINE: usize = 1;
    pub const A: usize = 2;
    pub const D: usize = 3;
    pub const S: usize = 4;
    pub const R: usize = 5;
    pub const CUTOFF: usize = 6;
    pub const RESO: usize = 7;
    pub const VEL: usize = 8;
    pub const VOICES: usize = 9;
    pub const GAIN: usize = 10;
    pub const COUNT: usize = 11;
}

/// Davul makinesinin sesleri: (anahtar, ad, GM notaları).
pub const DRUM_VOICES: &[(&str, &str, &[u8])] = &[
    ("kick", "Kick", &[35, 36]),
    ("rim", "Rim", &[37]),
    ("snare", "Trampet", &[38, 40]),
    ("clap", "El çırpma", &[39]),
    ("hat_closed", "Kapalı hi-hat", &[42, 44]),
    ("hat_open", "Açık hi-hat", &[46]),
    ("tom_low", "Alçak tom", &[41, 43]),
    ("tom_mid", "Orta tom", &[45, 47]),
    ("tom_high", "Yüksek tom", &[48, 50]),
    ("crash", "Crash zili", &[49, 52, 55, 57]),
    ("ride", "Ride zili", &[51, 53, 59]),
    ("cowbell", "Cowbell", &[56]),
];

const KICK: usize = 0;
const RIM: usize = 1;
const SNARE: usize = 2;
const CLAP: usize = 3;
const HAT_C: usize = 4;
const HAT_O: usize = 5;
const TOM_L: usize = 6;
const TOM_M: usize = 7;
const TOM_H: usize = 8;
const CRASH: usize = 9;
const RIDE: usize = 10;
const COWBELL: usize = 11;

macro_rules! drum_params {
    ($($v:literal, $label:literal);* $(;)?) => {
        &[
            $(
                p(concat!($v, "_level"), concat!($label, " seviyesi"), $label, -48.0, 12.0, 0.0, "dB"),
                n(concat!($v, "_tune"), concat!($label, " perdesi"), $label, -12.0, 12.0, 0.0, "st"),
                p(concat!($v, "_decay"), concat!($label, " uzunluğu"), $label, 0.25, 4.0, 1.0, "×"),
            )*
            p("gain", "Kazanç", G_MAIN, -48.0, 12.0, -3.0, "dB"),
        ]
    };
}

/// Davul makinesi parametreleri: her ses için seviye, perde, uzunluk; sonda genel kazanç.
pub const DRUMS: &[ParamDef] = drum_params!(
    "kick", "Kick";
    "rim", "Rim";
    "snare", "Trampet";
    "clap", "El çırpma";
    "hat_closed", "Kapalı hi-hat";
    "hat_open", "Açık hi-hat";
    "tom_low", "Alçak tom";
    "tom_mid", "Orta tom";
    "tom_high", "Yüksek tom";
    "crash", "Crash zili";
    "ride", "Ride zili";
    "cowbell", "Cowbell";
);

/// Türün parametre tanımları (eklentide boş: parametreler eklentinin kendisinden gelir).
pub fn param_defs(kind: InstrumentKind) -> &'static [ParamDef] {
    match kind {
        InstrumentKind::Synth => SYNTH,
        InstrumentKind::Sampler => SAMPLER,
        InstrumentKind::Drums => DRUMS,
        InstrumentKind::Plugin => &[],
    }
}

pub fn param_def(kind: InstrumentKind, key: &str) -> Option<&'static ParamDef> {
    param_defs(kind).iter().find(|d| d.key == key)
}

type Preset = (&'static str, &'static [(&'static str, f32)]);

/// Synth ön ayarları (belirtilmeyen parametreler varsayılana döner).
pub const SYNTH_PRESETS: &[Preset] = &[
    ("Varsayılan", &[]),
    (
        "Lead",
        &[
            ("osc1", 0.0),
            ("osc2", 1.0),
            ("osc2_fine", 9.0),
            ("cutoff", 3200.0),
            ("reso", 0.3),
            ("env_amt", 0.35),
            ("attack", 3.0),
            ("decay", 500.0),
            ("sustain", 0.8),
            ("release", 180.0),
            ("glide", 45.0),
            ("voices", 1.0),
            ("lfo_rate", 5.5),
            ("lfo_pitch", 8.0),
        ],
    ),
    (
        "Bas",
        &[
            ("osc1", 0.0),
            ("osc2", 1.0),
            ("osc2_semi", -12.0),
            ("osc2_fine", 0.0),
            ("sub", 0.6),
            ("cutoff", 520.0),
            ("reso", 0.35),
            ("env_amt", 0.5),
            ("f_decay", 240.0),
            ("f_sustain", 0.1),
            ("attack", 1.0),
            ("decay", 300.0),
            ("sustain", 0.9),
            ("release", 70.0),
            ("voices", 1.0),
            ("key_track", 0.3),
        ],
    ),
    (
        "Alt bas",
        &[
            ("osc1", 3.0),
            ("osc2", 2.0),
            ("osc2_fine", 0.0),
            ("mix", 0.25),
            ("sub", 0.5),
            ("cutoff", 380.0),
            ("reso", 0.0),
            ("env_amt", 0.0),
            ("attack", 2.0),
            ("sustain", 1.0),
            ("release", 90.0),
            ("voices", 1.0),
            ("gain", -3.0),
        ],
    ),
    (
        "Pad",
        &[
            ("osc1", 0.0),
            ("osc2", 0.0),
            ("osc2_fine", 12.0),
            ("cutoff", 1700.0),
            ("reso", 0.15),
            ("env_amt", 0.15),
            ("f_attack", 1200.0),
            ("f_decay", 1500.0),
            ("f_sustain", 0.6),
            ("attack", 900.0),
            ("decay", 800.0),
            ("sustain", 0.85),
            ("release", 1800.0),
            ("lfo_rate", 0.4),
            ("lfo_cutoff", 0.15),
            ("gain", -9.0),
        ],
    ),
    (
        "Pluck",
        &[
            ("osc1", 0.0),
            ("osc2", 1.0),
            ("cutoff", 900.0),
            ("reso", 0.25),
            ("env_amt", 0.7),
            ("f_decay", 180.0),
            ("f_sustain", 0.0),
            ("attack", 1.0),
            ("decay", 450.0),
            ("sustain", 0.0),
            ("release", 300.0),
        ],
    ),
    (
        "Elektrik piyano",
        &[
            ("osc1", 2.0),
            ("osc2", 3.0),
            ("osc2_semi", 12.0),
            ("osc2_fine", 0.0),
            ("mix", 0.35),
            ("cutoff", 5000.0),
            ("env_amt", 0.2),
            ("attack", 2.0),
            ("decay", 1300.0),
            ("sustain", 0.25),
            ("release", 400.0),
            ("vel_sens", 0.8),
        ],
    ),
    (
        "Brass",
        &[
            ("osc1", 0.0),
            ("osc2", 0.0),
            ("osc2_fine", 6.0),
            ("cutoff", 1100.0),
            ("reso", 0.1),
            ("env_amt", 0.5),
            ("f_attack", 70.0),
            ("f_decay", 500.0),
            ("f_sustain", 0.4),
            ("attack", 40.0),
            ("decay", 400.0),
            ("sustain", 0.8),
            ("release", 220.0),
        ],
    ),
    (
        "Çan",
        &[
            ("osc1", 3.0),
            ("osc2", 3.0),
            ("osc2_semi", 19.0),
            ("osc2_fine", 0.0),
            ("mix", 0.4),
            ("cutoff", 12000.0),
            ("env_amt", 0.0),
            ("attack", 1.0),
            ("decay", 2200.0),
            ("sustain", 0.0),
            ("release", 1800.0),
        ],
    ),
];

/// Davul seti ön ayarları.
pub const DRUM_PRESETS: &[Preset] = &[
    ("Varsayılan", &[]),
    (
        "Sıkı",
        &[
            ("kick_decay", 0.6),
            ("snare_decay", 0.6),
            ("hat_open_decay", 0.5),
            ("clap_decay", 0.6),
            ("crash_decay", 0.6),
        ],
    ),
    (
        "Derin",
        &[
            ("kick_tune", -3.0),
            ("kick_decay", 1.8),
            ("snare_tune", -2.0),
            ("snare_decay", 1.3),
            ("tom_low_tune", -2.0),
            ("tom_mid_tune", -2.0),
            ("tom_high_tune", -2.0),
        ],
    ),
    (
        "Parlak",
        &[
            ("kick_tune", 2.0),
            ("snare_tune", 3.0),
            ("hat_closed_tune", 4.0),
            ("hat_open_tune", 4.0),
        ],
    ),
];

pub const SAMPLER_PRESETS: &[Preset] = &[
    ("Varsayılan", &[]),
    ("Tek vuruş", &[("attack", 0.0), ("decay", 10000.0), ("sustain", 1.0), ("release", 40.0)]),
    ("Yumuşak", &[("attack", 300.0), ("release", 900.0)]),
];

pub fn presets(kind: InstrumentKind) -> &'static [Preset] {
    match kind {
        InstrumentKind::Synth => SYNTH_PRESETS,
        InstrumentKind::Drums => DRUM_PRESETS,
        InstrumentKind::Sampler => SAMPLER_PRESETS,
        InstrumentKind::Plugin => &[],
    }
}

/// Ön ayarın parametreleri (büyük / küçük harf duyarsız ad).
pub fn preset(kind: InstrumentKind, name: &str) -> Option<&'static Preset> {
    presets(kind).iter().find(|(n, _)| n.eq_ignore_ascii_case(name.trim()))
}

/// Parametreleri tanım sırasıyla okur (ses iş parçacığı; bellek ayırmaz).
fn read_params(params: &BTreeMap<String, f32>, defs: &[ParamDef], out: &mut [f32]) {
    for (d, o) in defs.iter().zip(out.iter_mut()) {
        *o = d.clamp(params.get(d.key).copied().unwrap_or(d.default));
    }
}

// ---------------------------------------------------------------------------------------------
// Yapı taşları

/// ADSR zarfı. Atak doğrusal, azalma ve bırakma üsteldir.
#[derive(Clone, Copy, Default)]
struct Env {
    /// 0 boşta, 1 atak, 2 azalma / sürme, 3 bırakma.
    stage: u8,
    value: f32,
}

#[derive(Clone, Copy)]
struct EnvRates {
    att: f32,
    dec: f32,
    sus: f32,
    rel: f32,
}

/// Üstel adımın katsayısı (`ms` içinde ~%1'e iner).
fn coef(ms: f32, rate: f32) -> f32 {
    (-4.6 / (ms.max(0.1) * 0.001 * rate)).exp()
}

fn env_rates(a: f32, d: f32, s: f32, r: f32, rate: f32) -> EnvRates {
    EnvRates {
        att: if a <= 0.05 { 1.0 } else { 1000.0 / (a * rate) },
        dec: coef(d, rate),
        sus: s.clamp(0.0, 1.0),
        rel: coef(r, rate),
    }
}

impl Env {
    fn gate_on(&mut self) {
        self.stage = 1;
    }

    fn gate_off(&mut self) {
        if self.stage != 0 {
            self.stage = 3;
        }
    }

    fn next(&mut self, r: &EnvRates) -> f32 {
        match self.stage {
            1 => {
                self.value += r.att;
                if self.value >= 1.0 {
                    self.value = 1.0;
                    self.stage = 2;
                }
            }
            2 => {
                self.value = r.sus + (self.value - r.sus) * r.dec;
                if r.sus <= 0.0 && self.value < 1e-4 {
                    self.value = 0.0;
                    self.stage = 0;
                }
            }
            3 => {
                self.value *= r.rel;
                if self.value < 1e-4 {
                    self.value = 0.0;
                    self.stage = 0;
                }
            }
            _ => {}
        }
        self.value
    }
}

/// Durum değişkenli filtre (TPT / Simper).
#[derive(Clone, Copy, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

impl Svf {
    fn set(&mut self, fc: f32, reso: f32, rate: f32) {
        let fc = fc.clamp(16.0, rate * 0.45);
        let g = (PI * fc / rate).tan();
        let k = 2.0 - 1.96 * reso.clamp(0.0, 1.0);
        self.k = k;
        self.a1 = 1.0 / (1.0 + g * (g + k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// `mode`: 0 alçak, 1 yüksek, 2 bant geçiren.
    fn run(&mut self, x: f32, mode: u8) -> f32 {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        match mode {
            1 => x - self.k * v1 - v2,
            2 => v1,
            _ => v2,
        }
    }

    fn clear(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

fn rng_next(s: &mut u32) -> f32 {
    let mut x = *s;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *s = x;
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}

fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

/// Bant sınırlı osilatör örneği (`t` 0..1 evre, `dt` evre adımı).
fn osc(wave: u8, t: f32, dt: f32, pw: f32) -> f32 {
    match wave {
        0 => 2.0 * t - 1.0 - poly_blep(t, dt),
        1 => {
            let mut v = if t < pw { 1.0 } else { -1.0 };
            v += poly_blep(t, dt);
            v -= poly_blep((t - pw + 1.0).fract(), dt);
            v
        }
        2 => 1.0 - 4.0 * (t - 0.5).abs(),
        _ => (t * TAU).sin(),
    }
}

fn vel_gain(vel: u8, sens: f32) -> f32 {
    let v = vel as f32 / 127.0;
    1.0 - sens + sens * v * v.sqrt()
}

/// Yumuşatılmış kanal denetimleri (CC).
#[derive(Clone, Copy)]
struct Controls {
    volume: f32,
    expr: f32,
    modw: f32,
    bright: f32,
    bend: f32,
    sustain: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Controls { volume: 1.0, expr: 1.0, modw: 0.0, bright: 0.5, bend: 0.0, sustain: false }
    }
}

impl Controls {
    /// CC'yi uygular; sürme pedalı bırakıldıysa `true`.
    fn cc(&mut self, cc: u8, v: u8) -> bool {
        let x = v as f32 / 127.0;
        match cc {
            1 => self.modw = x,
            7 => self.volume = x,
            11 => self.expr = x,
            74 => self.bright = x,
            64 => {
                let was = self.sustain;
                self.sustain = v >= 64;
                return was && !self.sustain;
            }
            121 => *self = Controls::default(),
            _ => {}
        }
        false
    }
}

// ---------------------------------------------------------------------------------------------
// Synth

const MAX_VOICES: usize = 32;
/// Hızlı susturma (AllOff, ses çalma) süresi.
const FAST_MS: f32 = 4.0;

#[derive(Clone, Copy, Default)]
struct SynthVoice {
    active: bool,
    key: u8,
    vel: f32,
    age: u64,
    released: bool,
    /// Sürme pedalı nedeniyle tutuluyor.
    held: bool,
    fast: bool,
    freq: f32,
    target: f32,
    ph: [f32; 3],
    amp: Env,
    fenv: Env,
    svf: Svf,
    rng: u32,
}

/// Çıkarımlı synth.
pub struct Synth {
    rate: f32,
    voices: [SynthVoice; MAX_VOICES],
    lfo: f32,
    ctl: Controls,
    last_freq: f32,
    counter: u64,
    /// Tek ses kipinde basılı notalar (son basılan en üstte).
    stack: [u8; 16],
    stack_len: usize,
    v: [f32; sp::COUNT],
}

impl Synth {
    pub fn new(rate: u32) -> Self {
        let mut voices = [SynthVoice::default(); MAX_VOICES];
        for (i, v) in voices.iter_mut().enumerate() {
            v.rng = 0x9E37_79B9 ^ (i as u32 + 1).wrapping_mul(0x85EB_CA6B);
        }
        Synth {
            rate: rate as f32,
            voices,
            lfo: 0.0,
            ctl: Controls::default(),
            last_freq: 0.0,
            counter: 0,
            stack: [0; 16],
            stack_len: 0,
            v: [0.0; sp::COUNT],
        }
    }

    fn release(v: &mut SynthVoice) {
        v.released = true;
        v.held = false;
        v.amp.gate_off();
        v.fenv.gate_off();
    }

    fn start_voice(&mut self, i: usize, key: u8, vel: u8) {
        let glide = self.v[sp::GLIDE] > 0.0;
        let target = key_freq(key as f32);
        let sens = self.v[sp::VEL];
        self.counter += 1;
        let from = if glide && self.last_freq > 0.0 { self.last_freq } else { target };
        let v = &mut self.voices[i];
        if !v.active {
            v.amp = Env::default();
            v.fenv = Env::default();
            v.svf.clear();
            v.ph = [0.0, (v.rng >> 8) as f32 / 16_777_216.0, 0.0];
        }
        v.active = true;
        v.key = key;
        v.vel = vel_gain(vel, sens);
        v.age = self.counter;
        v.released = false;
        v.held = false;
        v.fast = false;
        v.freq = from;
        v.target = target;
        v.amp.gate_on();
        v.fenv.gate_on();
        self.last_freq = target;
    }

    fn note_on(&mut self, key: u8, vel: u8) {
        let poly = (self.v[sp::VOICES] as usize).clamp(1, MAX_VOICES);
        if poly == 1 {
            // Tek ses: legato
            if let Some(i) = self.stack[..self.stack_len].iter().position(|k| *k == key) {
                self.stack.copy_within(i + 1..self.stack_len, i);
                self.stack_len -= 1;
            }
            if self.stack_len == self.stack.len() {
                self.stack.copy_within(1.., 0);
                self.stack_len -= 1;
            }
            self.stack[self.stack_len] = key;
            self.stack_len += 1;
            let v0 = &mut self.voices[0];
            if v0.active && !v0.released && !v0.fast {
                v0.key = key;
                v0.target = key_freq(key as f32);
                if self.v[sp::GLIDE] <= 0.0 {
                    v0.freq = v0.target;
                }
                self.last_freq = v0.target;
            } else {
                self.start_voice(0, key, vel);
            }
            return;
        }
        let pool = &self.voices[..poly];
        let i = pool
            .iter()
            .position(|v| v.active && v.key == key && !v.released)
            .or_else(|| pool.iter().position(|v| !v.active))
            .or_else(|| {
                pool.iter()
                    .enumerate()
                    .filter(|(_, v)| v.released)
                    .min_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
            })
            .or_else(|| pool.iter().enumerate().min_by_key(|(_, v)| v.age).map(|(i, _)| i))
            .unwrap_or(0);
        self.start_voice(i, key, vel);
    }

    fn note_off(&mut self, key: u8) {
        let poly = (self.v[sp::VOICES] as usize).clamp(1, MAX_VOICES);
        if poly == 1 {
            if let Some(i) = self.stack[..self.stack_len].iter().position(|k| *k == key) {
                self.stack.copy_within(i + 1..self.stack_len, i);
                self.stack_len -= 1;
            }
            let v0 = &mut self.voices[0];
            if v0.active && !v0.released && v0.key == key {
                if self.stack_len > 0 {
                    let k = self.stack[self.stack_len - 1];
                    v0.key = k;
                    v0.target = key_freq(k as f32);
                    if self.v[sp::GLIDE] <= 0.0 {
                        v0.freq = v0.target;
                    }
                    self.last_freq = v0.target;
                } else if self.ctl.sustain {
                    v0.held = true;
                } else {
                    Self::release(v0);
                }
            }
            return;
        }
        let sustain = self.ctl.sustain;
        for v in self.voices.iter_mut().filter(|v| v.active && v.key == key && !v.released) {
            if sustain {
                v.held = true;
            } else {
                Self::release(v);
            }
        }
    }

    fn event(&mut self, ev: NoteEv) {
        match ev {
            NoteEv::On { key, vel } if vel > 0 => self.note_on(key, vel),
            NoteEv::On { key, .. } | NoteEv::Off { key } => self.note_off(key),
            NoteEv::Cc { cc, value } => {
                if cc == 120 || cc == 123 {
                    self.event(NoteEv::AllOff);
                } else if self.ctl.cc(cc, value) {
                    for v in self.voices.iter_mut().filter(|v| v.held) {
                        Self::release(v);
                    }
                }
            }
            NoteEv::Bend(b) => self.ctl.bend = b * 2.0,
            NoteEv::AllOff => {
                for v in self.voices.iter_mut().filter(|v| v.active) {
                    Self::release(v);
                    v.fast = true;
                }
                self.stack_len = 0;
                self.ctl.sustain = false;
            }
        }
    }

    fn render(&mut self, out: &mut [f32], at: usize, n: usize) {
        let rate = self.rate;
        let v = &self.v;
        let amp_r = env_rates(v[sp::A], v[sp::D], v[sp::S], v[sp::R], rate);
        let fast_r = env_rates(0.0, 1.0, 0.0, FAST_MS, rate);
        let fenv_r = env_rates(v[sp::FA], v[sp::FD], v[sp::FS], v[sp::FR], rate);
        let glide = if v[sp::GLIDE] > 0.0 { 1.0 - coef(v[sp::GLIDE], rate) } else { 1.0 };
        // LFO (parça başında)
        let lfo = (self.lfo * TAU).sin();
        self.lfo = (self.lfo + v[sp::LFO_RATE] * n as f32 / rate).fract();
        let vib = v[sp::LFO_PITCH] / 100.0 + self.ctl.modw * 0.5;
        let pitch_mul = 2f32.powf((self.ctl.bend + lfo * vib) / 12.0);
        let osc2_mul = 2f32.powf((v[sp::SEMI] + v[sp::FINE] / 100.0) / 12.0);
        let (w1, w2) = (v[sp::OSC1] as u8, v[sp::OSC2] as u8);
        let (mix, pw, sub, noise) = (v[sp::MIX], v[sp::PW], v[sp::SUB], v[sp::NOISE]);
        let mode = v[sp::FTYPE] as u8;
        let gain = db_gain(v[sp::GAIN]) * self.ctl.volume * self.ctl.expr;
        let bright = (self.ctl.bright - 0.5) * 4.0;
        for vo in self.voices.iter_mut().filter(|x| x.active) {
            // Filtre kesimi parça başında
            let oct = v[sp::ENV_AMT] * 6.0 * vo.fenv.value
                + lfo * v[sp::LFO_CUTOFF] * 2.0
                + v[sp::KEY_TRACK] * (vo.key as f32 - 60.0) / 12.0
                + bright;
            vo.svf.set(v[sp::CUTOFF] * 2f32.powf(oct), v[sp::RESO], rate);
            for i in 0..n {
                vo.freq += (vo.target - vo.freq) * glide;
                let f = vo.freq * pitch_mul;
                let dt1 = (f / rate).min(0.5);
                let dt2 = (f * osc2_mul / rate).min(0.5);
                let dts = dt1 * 0.5;
                let mut x = osc(w1, vo.ph[0], dt1, pw) * (1.0 - mix);
                x += osc(w2, vo.ph[1], dt2, pw) * mix;
                if sub > 0.0 {
                    x += osc(1, vo.ph[2], dts, 0.5) * sub;
                }
                if noise > 0.0 {
                    x += rng_next(&mut vo.rng) * noise;
                }
                vo.ph[0] = (vo.ph[0] + dt1).fract();
                vo.ph[1] = (vo.ph[1] + dt2).fract();
                vo.ph[2] = (vo.ph[2] + dts).fract();
                let y = vo.svf.run(x, mode);
                let e = vo.amp.next(if vo.fast { &fast_r } else { &amp_r });
                vo.fenv.next(&fenv_r);
                let s = y * e * vo.vel * gain * 0.5;
                out[(at + i) * 2] += s;
                out[(at + i) * 2 + 1] += s;
                if vo.amp.stage == 0 {
                    vo.active = false;
                    break;
                }
            }
        }
    }
}

impl InstrumentProc for Synth {
    fn process(
        &mut self,
        inst: &Instrument,
        _fx: Option<&AudioEffect>,
        events: &[TimedEv],
        out: &mut [f32],
    ) {
        read_params(&inst.params, SYNTH, &mut self.v);
        let frames = out.len() / 2;
        // İki kapanış aynı anda `self`i ödünç alamaz: olaylar ve işleme sırayla
        let mut ei = 0;
        let mut f = 0;
        while f < frames {
            while ei < events.len() && events[ei].frame as usize <= f {
                self.event(events[ei].ev);
                ei += 1;
            }
            let mut end = (f + 16).min(frames);
            if let Some(e) = events.get(ei) {
                end = end.min((e.frame as usize).max(f + 1));
            }
            self.render(out, f, end - f);
            f = end;
        }
        for e in &events[ei..] {
            self.event(e.ev);
        }
    }

    fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }
}

// ---------------------------------------------------------------------------------------------
// Örnekleyici

/// Ses iş parçacığına giden bölge: tanımı ve verisi.
struct ZoneData {
    zone: Zone,
    src: Arc<Source>,
    start: f64,
    end: f64,
    gain: f32,
}

#[derive(Clone, Copy, Default)]
struct SampleVoice {
    active: bool,
    key: u8,
    zone: usize,
    pos: f64,
    /// Perde oranı (bükme ve ince ayar hariç).
    ratio: f64,
    vel: f32,
    age: u64,
    released: bool,
    held: bool,
    fast: bool,
    one_shot: bool,
    amp: Env,
    svf: [Svf; 2],
}

/// Bir okumada en çok adım (dört oktav yukarı).
const MAX_STEP: f64 = 16.0;
const SCRATCH: usize = 64 * MAX_STEP as usize + 8;

/// Örnekleyici (aynı zamanda davul makinesinin örnek padleri).
pub struct Sampler {
    rate: f32,
    zones: Vec<ZoneData>,
    voices: Vec<SampleVoice>,
    ctl: Controls,
    counter: u64,
    scratch: [Vec<f32>; 2],
    v: [f32; smp::COUNT],
    /// Davul padi: notalar hep tek vuruş, ADSR yok.
    pads: bool,
}

fn zone_data(zones: &[Zone], sources: &Sources) -> Vec<ZoneData> {
    zones
        .iter()
        .filter_map(|z| {
            let src = sources.get(z.source)?.clone();
            let frames = src.frames() as f64;
            let start = (z.start.max(0) as f64).min(frames);
            let end = if z.end > z.start { (z.end as f64).min(frames) } else { frames };
            (end > start).then(|| ZoneData {
                zone: z.clone(),
                src,
                start,
                end,
                gain: db_gain(z.gain_db),
            })
        })
        .collect()
}

impl Sampler {
    pub fn new(rate: u32, zones: &[Zone], sources: &Sources) -> Self {
        Sampler::with_zones(rate, zone_data(zones, sources), false)
    }

    fn with_zones(rate: u32, zones: Vec<ZoneData>, pads: bool) -> Self {
        Sampler {
            rate: rate as f32,
            zones,
            voices: vec![SampleVoice::default(); 64],
            ctl: Controls::default(),
            counter: 0,
            scratch: [vec![0.0; SCRATCH], vec![0.0; SCRATCH]],
            v: [0.0; smp::COUNT],
            pads,
        }
    }

    fn zone_for(&self, key: u8) -> Option<usize> {
        self.zones.iter().position(|z| z.zone.lo <= key && key <= z.zone.hi)
    }

    fn note_on(&mut self, key: u8, vel: u8) -> bool {
        let Some(zi) = self.zone_for(key) else { return false };
        let poly = (self.v[smp::VOICES] as usize).clamp(1, self.voices.len());
        let pool = &self.voices[..poly];
        let i = pool
            .iter()
            .position(|v| !v.active)
            .or_else(|| {
                pool.iter()
                    .enumerate()
                    .filter(|(_, v)| v.released)
                    .min_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
            })
            .or_else(|| pool.iter().enumerate().min_by_key(|(_, v)| v.age).map(|(i, _)| i))
            .unwrap_or(0);
        let z = &self.zones[zi];
        self.counter += 1;
        let sens = if self.pads { 0.8 } else { self.v[smp::VEL] };
        let semis = key as f64 - z.zone.root as f64;
        let vo = &mut self.voices[i];
        *vo = SampleVoice {
            active: true,
            key,
            zone: zi,
            pos: z.start,
            ratio: 2f64.powf(semis / 12.0),
            vel: vel_gain(vel, sens) * z.gain,
            age: self.counter,
            released: false,
            held: false,
            fast: false,
            one_shot: self.pads || z.zone.one_shot,
            amp: Env::default(),
            svf: [Svf::default(); 2],
        };
        vo.amp.gate_on();
        true
    }

    fn release(v: &mut SampleVoice) {
        v.released = true;
        v.held = false;
        v.amp.gate_off();
    }

    fn note_off(&mut self, key: u8) {
        let sustain = self.ctl.sustain;
        for v in self.voices.iter_mut().filter(|v| v.active && v.key == key && !v.released) {
            if v.one_shot {
                continue;
            }
            if sustain {
                v.held = true;
            } else {
                Self::release(v);
            }
        }
    }

    fn event(&mut self, ev: NoteEv) {
        match ev {
            NoteEv::On { key, vel } if vel > 0 => {
                self.note_on(key, vel);
            }
            NoteEv::On { key, .. } | NoteEv::Off { key } => self.note_off(key),
            NoteEv::Cc { cc, value } => {
                if cc == 120 || cc == 123 {
                    self.event(NoteEv::AllOff);
                } else if self.ctl.cc(cc, value) {
                    for v in self.voices.iter_mut().filter(|v| v.held) {
                        Self::release(v);
                    }
                }
            }
            NoteEv::Bend(b) => self.ctl.bend = b * 2.0,
            NoteEv::AllOff => {
                for v in self.voices.iter_mut().filter(|v| v.active) {
                    Self::release(v);
                    v.fast = true;
                }
                self.ctl.sustain = false;
            }
        }
    }

    /// `n` kareyi `out[at..]`a ekler.
    fn render(&mut self, out: &mut [f32], at: usize, n: usize) {
        let rate = self.rate;
        let v = self.v;
        let amp_r = if self.pads {
            env_rates(0.0, 100_000.0, 1.0, 30.0, rate)
        } else {
            env_rates(v[smp::A], v[smp::D], v[smp::S], v[smp::R], rate)
        };
        let fast_r = env_rates(0.0, 1.0, 0.0, FAST_MS, rate);
        let tune = 2f64.powf((v[smp::TUNE] + v[smp::FINE] / 100.0 + self.ctl.bend) as f64 / 12.0);
        let gain = db_gain(v[smp::GAIN]) * self.ctl.volume * self.ctl.expr;
        let filter = !self.pads && v[smp::CUTOFF] < 19_900.0;
        let [sl, sr] = &mut self.scratch;
        for vo in self.voices.iter_mut().filter(|x| x.active) {
            let Some(z) = self.zones.get(vo.zone) else {
                vo.active = false;
                continue;
            };
            let step = (vo.ratio * tune).clamp(1.0 / MAX_STEP, MAX_STEP);
            if filter {
                for f in &mut vo.svf {
                    f.set(v[smp::CUTOFF], v[smp::RESO], rate);
                }
            }
            let chans = &z.src.channels;
            let stereo = chans.len() > 1;
            let mut done = 0;
            while done < n && vo.active {
                // Bu okumada bölge sonuna dek en çok kaç kare
                let left = ((z.end - vo.pos) / step).ceil().max(1.0) as usize;
                let k = (n - done).min(left).min(64);
                let base = vo.pos.floor();
                let need = ((k as f64 * step).ceil() as usize + 2).min(SCRATCH);
                if let Some(c0) = chans.first() {
                    c0.read_into(base as usize, &mut sl[..need]);
                }
                if stereo {
                    chans[1].read_into(base as usize, &mut sr[..need]);
                }
                for i in 0..k {
                    let idx = vo.pos - base;
                    let i0 = (idx as usize).min(need - 2);
                    let fr = (idx - i0 as f64) as f32;
                    let mut l = sl[i0] + (sl[i0 + 1] - sl[i0]) * fr;
                    let mut r = if stereo { sr[i0] + (sr[i0 + 1] - sr[i0]) * fr } else { l };
                    if filter {
                        l = vo.svf[0].run(l, 0);
                        r = vo.svf[1].run(r, 0);
                    }
                    let e = vo.amp.next(if vo.fast { &fast_r } else { &amp_r });
                    let g = e * vo.vel * gain;
                    let o = (at + done + i) * 2;
                    out[o] += l * g;
                    out[o + 1] += r * g;
                    vo.pos += step;
                    if vo.amp.stage == 0 {
                        vo.active = false;
                        break;
                    }
                }
                done += k;
                if vo.pos >= z.end {
                    if z.zone.looped && !vo.released {
                        let len = z.end - z.start;
                        vo.pos = z.start + (vo.pos - z.end) % len;
                    } else {
                        vo.active = false;
                    }
                }
            }
        }
    }

    fn run(&mut self, params: &BTreeMap<String, f32>, events: &[TimedEv], out: &mut [f32]) {
        read_params(params, SAMPLER, &mut self.v);
        let frames = out.len() / 2;
        let mut ei = 0;
        let mut f = 0;
        while f < frames {
            while ei < events.len() && events[ei].frame as usize <= f {
                self.event(events[ei].ev);
                ei += 1;
            }
            let mut end = (f + 64).min(frames);
            if let Some(e) = events.get(ei) {
                end = end.min((e.frame as usize).max(f + 1));
            }
            self.render(out, f, end - f);
            f = end;
        }
        for e in &events[ei..] {
            self.event(e.ev);
        }
    }
}

impl InstrumentProc for Sampler {
    fn process(
        &mut self,
        inst: &Instrument,
        _fx: Option<&AudioEffect>,
        events: &[TimedEv],
        out: &mut [f32],
    ) {
        self.run(&inst.params, events, out);
    }

    fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }
}

// ---------------------------------------------------------------------------------------------
// Davul makinesi

/// GM davul notasının davul makinesi sesi.
pub fn drum_voice(key: u8) -> Option<usize> {
    DRUM_VOICES.iter().position(|(_, _, notes)| notes.contains(&key))
}

/// Sesin ilk (temel) notası.
pub fn drum_note(voice: &str) -> Option<u8> {
    DRUM_VOICES
        .iter()
        .find(|(k, l, _)| k.eq_ignore_ascii_case(voice) || l.eq_ignore_ascii_case(voice))
        .map(|(_, _, n)| n[0])
}

#[derive(Clone, Copy, Default)]
struct Hit {
    active: bool,
    voice: usize,
    t: u32,
    len: u32,
    gain: f32,
    tune: f32,
    decay: f32,
    ph: [f32; 6],
    f1: Svf,
    f2: Svf,
    rng: u32,
    choke: bool,
    fade: f32,
    age: u64,
}

const METAL: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

/// Davul makinesi: sentezlenmiş sesler + örnek padleri.
pub struct DrumMachine {
    rate: f32,
    hits: [Hit; 32],
    pads: Sampler,
    counter: u64,
    rng: u32,
    ctl: Controls,
    v: Vec<f32>,
}

impl DrumMachine {
    pub fn new(rate: u32, zones: &[Zone], sources: &Sources) -> Self {
        DrumMachine {
            rate: rate as f32,
            hits: [Hit::default(); 32],
            pads: Sampler::with_zones(rate, zone_data(zones, sources), true),
            counter: 0,
            rng: 0x1234_5678,
            ctl: Controls::default(),
            v: vec![0.0; DRUMS.len()],
        }
    }

    fn param(&self, voice: usize, which: usize) -> f32 {
        self.v[voice * 3 + which]
    }

    fn trigger(&mut self, key: u8, vel: u8) {
        if self.pads.note_on(key, vel) {
            return;
        }
        let Some(voice) = drum_voice(key) else { return };
        if voice == HAT_C {
            for h in self.hits.iter_mut().filter(|h| h.active && h.voice == HAT_O) {
                h.choke = true;
            }
        }
        let i = self
            .hits
            .iter()
            .position(|h| !h.active)
            .or_else(|| self.hits.iter().enumerate().min_by_key(|(_, h)| h.age).map(|(i, _)| i))
            .unwrap_or(0);
        let rate = self.rate;
        let level = self.param(voice, 0);
        let tune = 2f32.powf(self.param(voice, 1) / 12.0);
        let decay = self.param(voice, 2);
        let v = vel as f32 / 127.0;
        self.counter += 1;
        let tau = match voice {
            KICK => 0.3,
            RIM => 0.03,
            SNARE => 0.18,
            CLAP => 0.14,
            HAT_C => 0.05,
            HAT_O => 0.4,
            TOM_L | TOM_M | TOM_H => 0.32,
            CRASH => 1.4,
            RIDE => 1.2,
            _ => 0.15,
        } * decay;
        let mut h = Hit {
            active: true,
            voice,
            t: 0,
            len: (tau * 7.0 * rate) as u32 + 64,
            gain: db_gain(level) * v * v.sqrt(),
            tune,
            decay,
            ph: [0.0; 6],
            f1: Svf::default(),
            f2: Svf::default(),
            rng: self.rng ^ (self.counter as u32).wrapping_mul(0x2545_F491),
            choke: false,
            fade: 1.0,
            age: self.counter,
        };
        rng_next(&mut self.rng);
        match voice {
            SNARE => h.f1.set(1800.0 * tune, 0.1, rate),
            RIM => h.f1.set(2600.0 * tune, 0.6, rate),
            CLAP => h.f1.set(1150.0 * tune, 0.5, rate),
            HAT_C | HAT_O => {
                h.f1.set(7500.0 * tune, 0.2, rate);
                h.f2.set(9000.0, 0.1, rate);
            }
            CRASH => h.f1.set(4800.0 * tune, 0.1, rate),
            RIDE => h.f1.set(6200.0 * tune, 0.3, rate),
            COWBELL => h.f1.set(850.0 * tune, 0.7, rate),
            _ => {}
        }
        self.hits[i] = h;
    }

    fn event(&mut self, ev: NoteEv) {
        match ev {
            NoteEv::On { key, vel } if vel > 0 => self.trigger(key, vel),
            NoteEv::AllOff => {
                for h in self.hits.iter_mut().filter(|h| h.active) {
                    h.choke = true;
                }
                self.pads.event(NoteEv::AllOff);
            }
            NoteEv::Cc { cc, value } => {
                self.ctl.cc(cc, value);
            }
            _ => {}
        }
    }

    fn render(&mut self, out: &mut [f32], at: usize, n: usize) {
        let rate = self.rate;
        let gain = db_gain(*self.v.last().unwrap_or(&0.0)) * self.ctl.volume * self.ctl.expr;
        let choke = coef(FAST_MS * 2.0, rate);
        for h in self.hits.iter_mut().filter(|h| h.active) {
            for i in 0..n {
                let x = hit_sample(h, rate);
                if h.choke {
                    h.fade *= choke;
                }
                let s = x * h.gain * h.fade * gain;
                out[(at + i) * 2] += s;
                out[(at + i) * 2 + 1] += s;
                h.t += 1;
                if h.t >= h.len || h.fade < 1e-4 {
                    h.active = false;
                    break;
                }
            }
        }
    }
}

/// Bir davul vuruşunun sıradaki örneği.
fn hit_sample(h: &mut Hit, rate: f32) -> f32 {
    let t = h.t as f32 / rate;
    let d = h.decay;
    let sine = |ph: &mut f32, f: f32| {
        *ph = (*ph + f / rate).fract();
        (*ph * TAU).sin()
    };
    let metal = |ph: &mut [f32; 6], mul: f32| {
        let mut s = 0.0;
        for (p, f) in ph.iter_mut().zip(METAL) {
            *p = (*p + f * mul / rate).fract();
            s += if *p < 0.5 { 1.0 } else { -1.0 };
        }
        s / 6.0
    };
    match h.voice {
        KICK => {
            let f = (46.0 + 115.0 * (-t / 0.032).exp()) * h.tune;
            let body = sine(&mut h.ph[0], f) * (-t / (0.3 * d)).exp();
            let click =
                if t < 0.004 { rng_next(&mut h.rng) * (1.0 - t / 0.004) * 0.35 } else { 0.0 };
            (body * 1.5 + click).tanh()
        }
        SNARE => {
            let env_t = (-t / (0.07 * d)).exp();
            let tone = (sine(&mut h.ph[0], 185.0 * h.tune) + sine(&mut h.ph[1], 330.0 * h.tune))
                * 0.5
                * env_t;
            let nz = h.f1.run(rng_next(&mut h.rng), 1) * (-t / (0.16 * d)).exp();
            tone * 0.55 + nz * 0.75
        }
        RIM => {
            let e = (-t / (0.012 * d)).exp();
            (sine(&mut h.ph[0], 1700.0 * h.tune) * 0.5 + h.f1.run(rng_next(&mut h.rng), 2)) * e
        }
        CLAP => {
            let e = if t < 0.03 {
                (-(t % 0.01) / 0.003).exp()
            } else {
                (-(t - 0.03) / (0.12 * d)).exp() * 0.8
            };
            h.f1.run(rng_next(&mut h.rng), 2) * e * 1.6
        }
        HAT_C | HAT_O => {
            let tau = if h.voice == HAT_C { 0.045 } else { 0.4 };
            let m = metal(&mut h.ph, h.tune) * 0.7 + rng_next(&mut h.rng) * 0.3;
            let y = h.f2.run(h.f1.run(m, 1), 1);
            y * (-t / (tau * d)).exp() * 0.8
        }
        TOM_L | TOM_M | TOM_H => {
            let base = match h.voice {
                TOM_L => 85.0,
                TOM_M => 120.0,
                _ => 165.0,
            } * h.tune;
            let f = base * (1.0 + 0.6 * (-t / 0.04).exp());
            let click =
                if t < 0.003 { rng_next(&mut h.rng) * (1.0 - t / 0.003) * 0.2 } else { 0.0 };
            sine(&mut h.ph[0], f) * (-t / (0.32 * d)).exp() + click
        }
        CRASH => {
            let m = metal(&mut h.ph, h.tune * 1.3) * 0.5 + rng_next(&mut h.rng) * 0.5;
            h.f1.run(m, 1) * (-t / (1.4 * d)).exp() * 0.55
        }
        RIDE => {
            let m = metal(&mut h.ph, h.tune * 1.9) * 0.7 + rng_next(&mut h.rng) * 0.2;
            let bell = (h.ph[0] * 13.0 * TAU).sin() * (-t / 0.6).exp() * 0.15;
            h.f1.run(m, 1) * (-t / (1.2 * d)).exp() * 0.4 + bell
        }
        _ => {
            // Cowbell
            let mut s = 0.0;
            for (p, f) in h.ph[..2].iter_mut().zip([540.0, 800.0]) {
                *p = (*p + f * h.tune / rate).fract();
                s += if *p < 0.5 { 0.5 } else { -0.5 };
            }
            let e = (-t / 0.02).exp() * 0.4 + (-t / (0.13 * d)).exp() * 0.6;
            h.f1.run(s, 2) * e * 1.4
        }
    }
}

impl InstrumentProc for DrumMachine {
    fn process(
        &mut self,
        inst: &Instrument,
        _fx: Option<&AudioEffect>,
        events: &[TimedEv],
        out: &mut [f32],
    ) {
        read_params(&inst.params, DRUMS, &mut self.v);
        let frames = out.len() / 2;
        let mut ei = 0;
        let mut f = 0;
        while f < frames {
            while ei < events.len() && events[ei].frame as usize <= f {
                self.event(events[ei].ev);
                ei += 1;
            }
            let mut end = (f + 64).min(frames);
            if let Some(e) = events.get(ei) {
                end = end.min((e.frame as usize).max(f + 1));
            }
            self.render(out, f, end - f);
            // Örnek padleri (olaylar yukarıda iletildi)
            self.pads.v[smp::VOICES] = 64.0;
            self.pads.v[smp::GAIN] = 0.0;
            self.pads.v[smp::TUNE] = 0.0;
            self.pads.v[smp::FINE] = 0.0;
            self.pads.v[smp::CUTOFF] = 20_000.0;
            self.pads.v[smp::VEL] = 0.8;
            let g = db_gain(*self.v.last().unwrap_or(&0.0));
            if self.pads.voices.iter().any(|v| v.active) {
                // Padleri ayrı tampona değil doğrudan çıkışa; kazanç örnekleyici parametresiyle
                self.pads.v[smp::GAIN] = 20.0 * g.max(1e-6).log10();
                self.pads.render(out, f, end - f);
            }
            f = end;
        }
        for e in &events[ei..] {
            self.event(e.ev);
        }
    }

    fn active_voices(&self) -> usize {
        self.hits.iter().filter(|h| h.active).count()
            + self.pads.voices.iter().filter(|v| v.active).count()
    }
}

// ---------------------------------------------------------------------------------------------
// Oluşturma

/// Yerleşik enstrümanın işleyicisi (eklenti türünde `None`: grafik eklenti fabrikasını kullanır).
pub fn create_builtin(
    inst: &Instrument,
    sources: &Sources,
    rate: u32,
) -> Option<Box<dyn InstrumentProc>> {
    match inst.kind {
        InstrumentKind::Synth => Some(Box::new(Synth::new(rate))),
        InstrumentKind::Sampler => Some(Box::new(Sampler::new(rate, &inst.zones, sources))),
        InstrumentKind::Drums => Some(Box::new(DrumMachine::new(rate, &inst.zones, sources))),
        InstrumentKind::Plugin => None,
    }
}

/// Çevrimdışı tek nota (önizleme ve test): `secs` saniye basılı, sonra `tail` saniye kuyruk.
pub fn render_note(
    inst: &Instrument,
    sources: &Sources,
    rate: u32,
    key: u8,
    vel: u8,
    secs: f32,
    tail: f32,
) -> Vec<f32> {
    let Some(mut p) = create_builtin(inst, sources, rate) else { return Vec::new() };
    let on = (secs * rate as f32) as usize;
    let total = on + (tail * rate as f32) as usize;
    let mut out = vec![0.0f32; total * 2];
    let mut f = 0;
    let block = 256;
    while f < total {
        let n = block.min(total - f);
        let mut ev = [TimedEv { frame: 0, ev: NoteEv::AllOff }; 2];
        let mut k = 0;
        if f == 0 {
            ev[k] = TimedEv { frame: 0, ev: NoteEv::On { key, vel } };
            k += 1;
        }
        if on >= f && on < f + n {
            ev[k] = TimedEv { frame: (on - f) as u32, ev: NoteEv::Off { key } };
            k += 1;
        }
        p.process(inst, None, &ev[..k], &mut out[f * 2..(f + n) * 2]);
        f += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Source;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }

    #[test]
    fn param_tables_are_consistent() {
        assert_eq!(SYNTH.len(), sp::COUNT);
        assert_eq!(SAMPLER.len(), smp::COUNT);
        assert_eq!(DRUMS.len(), DRUM_VOICES.len() * 3 + 1);
        assert_eq!(SYNTH[sp::GAIN].key, "gain");
        assert_eq!(SYNTH[sp::VOICES].key, "voices");
        assert_eq!(SAMPLER[smp::GAIN].key, "gain");
        assert_eq!(DRUMS[KICK * 3].key, "kick_level");
        assert_eq!(DRUMS[COWBELL * 3 + 2].key, "cowbell_decay");
        for kind in [InstrumentKind::Synth, InstrumentKind::Sampler, InstrumentKind::Drums] {
            for (name, vals) in presets(kind) {
                for (k, _) in *vals {
                    assert!(param_def(kind, k).is_some(), "{name}: {k}");
                }
            }
        }
        assert_eq!(drum_note("snare"), Some(38));
        assert_eq!(drum_voice(42), Some(HAT_C));
        assert_eq!(parse_midi([0x90, 60, 100]), Some(NoteEv::On { key: 60, vel: 100 }));
        assert_eq!(parse_midi([0x90, 60, 0]), Some(NoteEv::Off { key: 60 }));
    }

    #[test]
    fn synth_plays_and_releases() {
        let inst = Instrument::new(InstrumentKind::Synth);
        let out = render_note(&inst, &Sources::default(), 48_000, 57, 100, 0.3, 0.6);
        let held = &out[..48_000 * 2 * 3 / 10];
        assert!(rms(held) > 0.01, "nota duyulmalı: {}", rms(held));
        let end = &out[out.len() - 4800..];
        assert!(rms(end) < 1e-3, "bırakmadan sonra susmalı: {}", rms(end));
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 4.0));
        // Bütün ön ayarlar sonlu ses üretir
        for (name, vals) in SYNTH_PRESETS {
            let mut i = Instrument::new(InstrumentKind::Synth);
            for (k, v) in *vals {
                i.params.insert((*k).to_string(), *v);
            }
            let o = render_note(&i, &Sources::default(), 48_000, 48, 110, 0.2, 0.1);
            assert!(o.iter().all(|x| x.is_finite()), "{name}");
            assert!(rms(&o) > 1e-3, "{name} sessiz");
        }
    }

    #[test]
    fn drum_kit_voices_sound_and_decay() {
        let inst = Instrument::new(InstrumentKind::Drums);
        for (key, _, notes) in DRUM_VOICES {
            let out = render_note(&inst, &Sources::default(), 48_000, notes[0], 120, 0.05, 2.0);
            let r = rms(&out[..9600]);
            assert!(r > 0.005, "{key} duyulmalı: {r}");
            assert!(out.iter().all(|x| x.is_finite()), "{key}");
        }
        // Kick 2 sn içinde söner
        let out = render_note(&inst, &Sources::default(), 48_000, 36, 120, 0.05, 2.5);
        assert!(rms(&out[out.len() - 2000..]) < 1e-3);
    }

    #[test]
    fn sampler_follows_pitch() {
        let rate = 48_000u32;
        // 1 sn 480 Hz sinüs
        let data: Vec<f32> =
            (0..rate as usize).map(|i| (i as f32 * 480.0 * TAU / rate as f32).sin()).collect();
        let mut sources = Sources::default();
        let src = Source::from_interleaved("ton", 1, &data);
        let id = sources.insert(src);
        let mut inst = Instrument::new(InstrumentKind::Sampler);
        inst.zones.push(Zone {
            source: id,
            name: "ton".into(),
            root: 60,
            lo: 0,
            hi: 127,
            start: 0,
            end: 0,
            gain_db: 0.0,
            one_shot: false,
            looped: false,
        });
        let crossings = |v: &[f32]| {
            v.chunks_exact(2)
                .collect::<Vec<_>>()
                .windows(2)
                .filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0)
                .count()
        };
        let base = render_note(&inst, &sources, rate, 60, 127, 0.25, 0.0);
        let up = render_note(&inst, &sources, rate, 72, 127, 0.25, 0.0);
        let (a, b) = (crossings(&base), crossings(&up));
        assert!((a as i64 - 120).abs() <= 2, "kök perde: {a}");
        assert!((b as i64 - 240).abs() <= 3, "oktav yukarı: {b}");
        // Davul padı örneği: bölge kick notasını alır
        let mut kit = Instrument::new(InstrumentKind::Drums);
        kit.zones.push(Zone { lo: 36, hi: 36, root: 36, ..inst.zones[0].clone() });
        let o = render_note(&kit, &sources, rate, 36, 127, 0.1, 0.1);
        assert!(crossings(&o) >= 90);
    }
}
