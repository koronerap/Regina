//! Ses düzenleyicinin iletişim kutuları: işlem parametreleri (önizlemeli), yeni belge, kapatma
//! onayı, bölgeleri dışa aktarma ve toplu işlem.
//!
//! İşlem kutuları komutu JSON olarak kurar (`{"op": …}`); böylece arayüz, ajan araçları ve CLI
//! aynı `WaveCommand` biçimini paylaşır.

use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::theme;
use crate::widgets::{self, UiExt};
use egui::RichText;
use regina_core::AudioEffectKind;
use regina_wave::command::WaveCommand;
use regina_wave::file::{AudioFormat, SaveOptions};
use regina_wave::ops::Curve;
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Parametreli işlemler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OpKind {
    Gain,
    FadeIn,
    FadeOut,
    Normalize,
    Loudness,
    Stretch,
    Resample,
    InsertSilence,
    StripSilence,
    Denoise,
    Dehum,
    Declick,
    Declip,
    ReduceQuiet,
    SpectralSuppress,
    Effect(AudioEffectKind),
}

impl OpKind {
    pub fn label(self) -> &'static str {
        match self {
            OpKind::Gain => tr("Kazanç"),
            OpKind::FadeIn => tr("Giriş geçişi"),
            OpKind::FadeOut => tr("Çıkış geçişi"),
            OpKind::Normalize => tr("Normalleştir"),
            OpKind::Loudness => tr("Ses yüksekliği eşitle"),
            OpKind::Stretch => tr("Zaman esnet / perde"),
            OpKind::Resample => tr("Örnekleme hızı"),
            OpKind::InsertSilence => tr("Sessizlik ekle"),
            OpKind::StripSilence => tr("Sessizlikleri kısalt"),
            OpKind::Denoise => tr("Gürültü azalt"),
            OpKind::Dehum => tr("Uğultu gider"),
            OpKind::Declick => tr("Tık gider"),
            OpKind::Declip => tr("Kırpılma onar"),
            OpKind::ReduceQuiet => tr("Sessiz bölümleri kıs"),
            OpKind::SpectralSuppress => tr("Spektral seçimi bastır"),
            OpKind::Effect(k) => tr(k.label()),
        }
    }

    /// Komut adı (`op`).
    fn op(self) -> &'static str {
        match self {
            OpKind::Gain => "gain",
            OpKind::FadeIn | OpKind::FadeOut => "fade",
            OpKind::Normalize => "normalize",
            OpKind::Loudness => "loudness",
            OpKind::Stretch => "stretch",
            OpKind::Resample => "resample",
            OpKind::InsertSilence => "insert_silence",
            OpKind::StripSilence => "strip_silence",
            OpKind::Denoise => "denoise",
            OpKind::Dehum => "dehum",
            OpKind::Declick => "declick",
            OpKind::Declip => "declip",
            OpKind::ReduceQuiet => "reduce_quiet",
            OpKind::SpectralSuppress => "spectral_attenuate",
            OpKind::Effect(_) => "effect",
        }
    }

    /// Seçim aralığıyla sınırlanır mı.
    fn scoped(self) -> bool {
        !matches!(self, OpKind::Resample | OpKind::InsertSilence | OpKind::SpectralSuppress)
    }

    /// Kanal seçimini kabul eder mi.
    pub fn takes_channels(op: &str) -> bool {
        matches!(
            op,
            "silence"
                | "gain"
                | "fade"
                | "normalize"
                | "reverse"
                | "invert"
                | "remove_dc"
                | "effect"
                | "denoise"
                | "dehum"
                | "declick"
                | "declip"
                | "reduce_quiet"
                | "spectral_attenuate"
        )
    }

    /// Önizlenebilir mi.
    fn previewable(self) -> bool {
        !matches!(self, OpKind::Resample | OpKind::InsertSilence)
    }
}

#[derive(Clone, Debug)]
pub enum PVal {
    Num { v: f64, min: f64, max: f64, step: f64, suffix: &'static str },
    Bool(bool),
    Choice { i: usize, options: Vec<(&'static str, Value)> },
}

#[derive(Clone, Debug)]
pub struct Param {
    pub key: &'static str,
    pub label: &'static str,
    pub val: PVal,
}

fn num(
    key: &'static str,
    label: &'static str,
    v: f64,
    min: f64,
    max: f64,
    step: f64,
    suffix: &'static str,
) -> Param {
    Param { key, label, val: PVal::Num { v, min, max, step, suffix } }
}

fn curve_choice() -> Param {
    Param {
        key: "curve",
        label: "Eğri",
        val: PVal::Choice {
            i: 0,
            options: Curve::ALL
                .iter()
                .map(|c| (c.label(), serde_json::to_value(c).unwrap_or(Value::Null)))
                .collect(),
        },
    }
}

/// İşlemin varsayılan parametreleri.
pub fn params_for(kind: OpKind) -> Vec<Param> {
    match kind {
        OpKind::Gain => vec![num("db", "Kazanç", 3.0, -48.0, 24.0, 0.1, " dB")],
        OpKind::FadeIn | OpKind::FadeOut => {
            vec![
                curve_choice(),
                num("duration", "Süre (seçim yoksa)", 1.0, 0.01, 600.0, 0.05, " sn"),
            ]
        }
        OpKind::Normalize => vec![
            num("peak_db", "Tepe", -1.0, -40.0, 0.0, 0.1, " dBFS"),
            Param {
                key: "independent",
                label: "Kanalları ayrı normalleştir",
                val: PVal::Bool(false),
            },
        ],
        OpKind::Loudness => vec![
            num("target_lufs", "Hedef", -16.0, -40.0, -5.0, 0.5, " LUFS"),
            num("peak_ceiling", "Tepe sınırı", -1.0, -12.0, 0.0, 0.1, " dBTP"),
        ],
        OpKind::Stretch => vec![
            num("tempo", "Tempo", 100.0, 25.0, 400.0, 1.0, " %"),
            num("semitones", "Perde", 0.0, -24.0, 24.0, 0.1, " yarım ton"),
            num("duration", "Hedef süre (0: kullanma)", 0.0, 0.0, 36_000.0, 0.1, " sn"),
        ],
        OpKind::Resample => vec![Param {
            key: "rate",
            label: "Hız",
            val: PVal::Choice {
                i: 3,
                options: [8000u32, 16_000, 22_050, 44_100, 48_000, 88_200, 96_000, 192_000]
                    .iter()
                    .map(|r| (rate_label(*r), json!(r)))
                    .collect(),
            },
        }],
        OpKind::InsertSilence => vec![num("duration", "Süre", 1.0, 0.001, 3600.0, 0.1, " sn")],
        OpKind::StripSilence => vec![
            num("threshold_db", "Eşik", -50.0, -90.0, -10.0, 1.0, " dB"),
            num("min_duration", "En kısa sessizlik", 0.8, 0.05, 30.0, 0.05, " sn"),
            num("keep", "Bırakılan", 0.25, 0.0, 5.0, 0.05, " sn"),
        ],
        OpKind::Denoise => vec![
            num("reduction_db", "Azaltma", 14.0, 0.0, 40.0, 0.5, " dB"),
            num("sensitivity", "Hassasiyet", 0.5, 0.0, 1.0, 0.01, ""),
        ],
        OpKind::Dehum => vec![
            Param {
                key: "freq",
                label: "Şebeke frekansı",
                val: PVal::Choice {
                    i: 0,
                    options: vec![("50 Hz", json!(50.0)), ("60 Hz", json!(60.0))],
                },
            },
            num("harmonics", "Harmonik", 6.0, 1.0, 16.0, 1.0, ""),
        ],
        OpKind::Declick => vec![num("sensitivity", "Hassasiyet", 0.5, 0.0, 1.0, 0.01, "")],
        OpKind::Declip => vec![num("threshold", "Kırpılma eşiği", 0.99, 0.5, 1.0, 0.001, "")],
        OpKind::ReduceQuiet => vec![
            num("threshold_db", "Eşik", -45.0, -90.0, -10.0, 1.0, " dB"),
            num("reduction_db", "Azaltma", 12.0, 0.0, 60.0, 0.5, " dB"),
        ],
        OpKind::SpectralSuppress => vec![num("db", "Bastırma", -30.0, -96.0, 12.0, 0.5, " dB")],
        OpKind::Effect(k) => k
            .params()
            .iter()
            .map(|p| {
                let step = ((p.max - p.min) / 200.0).max(0.001) as f64;
                num(p.key, p.label, p.default as f64, p.min as f64, p.max as f64, step, "")
            })
            .collect(),
    }
}

/// Çalışma anında `tr` ile çevrilen parametre adları ve birimleri (çeviri testi için).
#[cfg(test)]
pub fn runtime_labels() -> Vec<&'static str> {
    let mut v = Vec::new();
    for k in [
        OpKind::Gain,
        OpKind::FadeIn,
        OpKind::Normalize,
        OpKind::Loudness,
        OpKind::Stretch,
        OpKind::Resample,
        OpKind::InsertSilence,
        OpKind::StripSilence,
        OpKind::Denoise,
        OpKind::Dehum,
        OpKind::Declick,
        OpKind::Declip,
        OpKind::ReduceQuiet,
        OpKind::SpectralSuppress,
    ] {
        for p in params_for(k) {
            v.push(p.label);
            if let PVal::Num { suffix, .. } = p.val {
                if suffix.chars().any(|c| c.is_alphabetic())
                    && !["dB", "LUFS", "dBTP", "dBFS"].contains(&suffix.trim())
                {
                    v.push(suffix);
                }
            }
        }
    }
    v
}

fn rate_label(r: u32) -> &'static str {
    match r {
        8000 => "8 kHz",
        16_000 => "16 kHz",
        22_050 => "22,05 kHz",
        44_100 => "44,1 kHz",
        48_000 => "48 kHz",
        88_200 => "88,2 kHz",
        96_000 => "96 kHz",
        _ => "192 kHz",
    }
}

/// İşlem iletişim kutusu.
pub struct OpDialog {
    pub kind: OpKind,
    pub params: Vec<Param>,
    pub error: Option<String>,
}

impl OpDialog {
    pub fn new(kind: OpKind) -> Self {
        OpDialog { kind, params: params_for(kind), error: None }
    }

    /// Parametre nesnesi (`op` ile; kapsam eklenmemiş).
    pub fn body(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("op".into(), json!(self.kind.op()));
        let mut fx = Map::new();
        for p in &self.params {
            let v = match &p.val {
                PVal::Num { v, .. } => json!(v),
                PVal::Bool(b) => json!(b),
                PVal::Choice { i, options } => {
                    options.get(*i).map(|o| o.1.clone()).unwrap_or(Value::Null)
                }
            };
            match self.kind {
                OpKind::Effect(_) => {
                    fx.insert(p.key.into(), v);
                }
                OpKind::Stretch if p.key == "tempo" => {
                    m.insert("tempo".into(), json!(v.as_f64().unwrap_or(100.0) / 100.0));
                }
                OpKind::Stretch if p.key == "duration" => {
                    if v.as_f64().unwrap_or(0.0) > 0.0 {
                        m.insert("duration".into(), v);
                    }
                }
                OpKind::Dehum if p.key == "harmonics" => {
                    m.insert("harmonics".into(), json!(v.as_f64().unwrap_or(6.0).round() as u32));
                }
                _ => {
                    m.insert(p.key.into(), v);
                }
            }
        }
        match self.kind {
            OpKind::FadeIn => {
                m.insert("direction".into(), json!("in"));
            }
            OpKind::FadeOut => {
                m.insert("direction".into(), json!("out"));
            }
            OpKind::Effect(k) => {
                m.insert("chain".into(), json!([{"kind": k, "params": fx}]));
            }
            _ => {}
        }
        m
    }
}

/// Toplu işlem ayarları.
pub struct BatchDialog {
    pub files: Vec<PathBuf>,
    pub out: Option<PathBuf>,
    pub format: AudioFormat,
    pub rack: bool,
    pub denoise: bool,
    pub strip: bool,
    pub loudness: bool,
    pub target: f64,
    /// İsteğe bağlı JSON komut dosyası (seçilirse yukarıdakilerin yerine).
    pub script: Option<PathBuf>,
}

/// Süren toplu işlem.
pub struct BatchJob {
    pub total: usize,
    pub done: Arc<AtomicUsize>,
    pub cancel: Arc<AtomicBool>,
    pub rx: std::sync::mpsc::Receiver<Vec<(PathBuf, Result<PathBuf, String>)>>,
}

pub enum WaveDialog {
    New { name: String, rate: u32, channels: usize, secs: f64 },
    ConfirmClose { index: usize, quit: bool },
    Op(OpDialog),
    ExportRegions { format: AudioFormat },
    Batch(BatchDialog),
}

impl WaveDialog {
    pub fn new_audio() -> Self {
        WaveDialog::New { name: tr("Adsız ses").to_string(), rate: 48_000, channels: 2, secs: 0.0 }
    }
}

const FORMATS: [AudioFormat; 8] = AudioFormat::ALL;

fn format_combo(ui: &mut egui::Ui, id: &str, f: &mut AudioFormat, documents: bool) {
    egui::ComboBox::from_id_salt(id).selected_text(tr(f.label())).show_ui(ui, |ui| {
        for x in FORMATS {
            if x.is_document() && !documents {
                continue;
            }
            ui.selectable_value(f, x, tr(x.label()));
        }
    });
}

impl ReginaApp {
    /// Parametreli işlem kutusunu açar.
    pub(crate) fn wave_open_op(&mut self, kind: OpKind) {
        if kind == OpKind::SpectralSuppress && self.wave.tab().is_none_or(|t| t.spec_sel.is_none())
        {
            self.toasts.info(tr("Önce spektral araçla bir alan seçin"));
            return;
        }
        self.wave.dialog = Some(WaveDialog::Op(OpDialog::new(kind)));
    }

    /// İşlem komutunu kapsamıyla (seçim, kanallar, imleç) kurar.
    fn wave_build(&self, dlg: &OpDialog) -> Result<WaveCommand, String> {
        let tab = self.wave.tab().ok_or_else(|| tr("Açık ses yok").to_string())?;
        let mut m = dlg.body();
        if dlg.kind.scoped() {
            if let Some((a, b)) = tab.sel_secs() {
                m.insert("start".into(), json!(a));
                m.insert("end".into(), json!(b));
                if matches!(dlg.kind, OpKind::FadeIn | OpKind::FadeOut) {
                    m.remove("duration");
                }
            }
        }
        match dlg.kind {
            OpKind::InsertSilence => {
                m.insert("at".into(), json!(tab.doc.secs(tab.cursor)));
            }
            OpKind::SpectralSuppress => {
                let s = tab.spec_sel.ok_or_else(|| tr("Spektral seçim yok").to_string())?;
                m.insert("start".into(), json!(tab.doc.secs(s.a)));
                m.insert("end".into(), json!(tab.doc.secs(s.b)));
                m.insert("low_hz".into(), json!(s.lo_hz));
                m.insert("high_hz".into(), json!(s.hi_hz));
            }
            _ => {}
        }
        if OpKind::takes_channels(dlg.kind.op()) {
            if let Some(ch) = tab.channels_arg() {
                m.insert("channels".into(), json!(ch));
            }
        }
        serde_json::from_value(Value::Object(m)).map_err(|e| e.to_string())
    }

    /// Önizleme: işlemi seçimin (yoksa imleçten sonraki) en çok 15 saniyelik kopyasına uygular
    /// ve çalar.
    fn wave_preview_op(&mut self, dlg: &OpDialog) -> Result<(), String> {
        let tab = self.wave.tab().ok_or_else(|| tr("Açık ses yok").to_string())?;
        let doc = &tab.doc;
        let rate = doc.sample_rate as usize;
        let (a, b) = match (dlg.kind, tab.sel, tab.spec_sel) {
            (OpKind::SpectralSuppress, _, Some(s)) => {
                (s.a.saturating_sub(rate / 2), (s.b + rate / 2).min(doc.frames()))
            }
            (_, Some((a, b)), _) => (a, b.min(a + rate * 15)),
            _ => (tab.cursor.min(doc.frames()), (tab.cursor + rate * 10).min(doc.frames())),
        };
        if b <= a {
            return Err(tr("Önizlenecek ses yok").to_string());
        }
        let mut part = doc.slice(a, b);
        let mut m = dlg.body();
        if dlg.kind == OpKind::SpectralSuppress {
            let s = tab.spec_sel.ok_or_else(|| tr("Spektral seçim yok").to_string())?;
            m.insert("start".into(), json!(doc.secs(s.a.saturating_sub(a))));
            m.insert("end".into(), json!(doc.secs(s.b - a)));
            m.insert("low_hz".into(), json!(s.lo_hz));
            m.insert("high_hz".into(), json!(s.hi_hz));
        }
        if matches!(dlg.kind, OpKind::FadeIn | OpKind::FadeOut) && tab.sel.is_some() {
            m.remove("duration");
        }
        if OpKind::takes_channels(dlg.kind.op()) {
            if let Some(ch) = tab.channels_arg() {
                m.insert("channels".into(), json!(ch));
            }
        }
        let cmd: WaveCommand =
            serde_json::from_value(Value::Object(m)).map_err(|e| e.to_string())?;
        let plugins = || -> Box<dyn regina_audio::dsp::PluginProcessor> {
            Box::new(regina_audio::clap::ClapProcessor::default())
        };
        let ctx = regina_wave::command::Ctx { plugins: Some(&plugins) };
        regina_wave::command::apply(&mut part, &cmd, &ctx)?;
        self.wave_preview(part);
        Ok(())
    }

    pub(crate) fn wave_dialogs_ui(&mut self, ctx: &egui::Context) {
        let Some(mut dlg) = self.wave.dialog.take() else { return };
        let mut result: Option<bool> = None;
        let mut preview = false;
        let mut confirm_choice: Option<u8> = None;
        let mut batch_pick: u8 = 0;
        let title = match &dlg {
            WaveDialog::New { .. } => tr("Yeni ses").to_string(),
            WaveDialog::ConfirmClose { .. } => tr("Kaydedilmemiş değişiklikler var").to_string(),
            WaveDialog::Op(o) => o.kind.label().to_string(),
            WaveDialog::ExportRegions { .. } => tr("Bölgeleri dışa aktar").to_string(),
            WaveDialog::Batch(_) => tr("Toplu işlem").to_string(),
        };
        let close_name = match &dlg {
            WaveDialog::ConfirmClose { index, .. } => {
                self.wave.tabs.get(*index).map(|t| t.title()).unwrap_or_default()
            }
            _ => String::new(),
        };
        let scope_note = self.wave.tab().map(|t| match t.sel {
            Some((a, b)) => format!(
                "{} {} – {}",
                tr("Kapsam: seçim"),
                super::view::fmt_time(t.doc.secs(a), 3),
                super::view::fmt_time(t.doc.secs(b), 3)
            ),
            None => tr("Kapsam: bütün belge").to_string(),
        });
        let regions = self
            .wave
            .tab()
            .map(|t| t.doc.markers.iter().filter(|m| m.is_region()).count())
            .unwrap_or(0);
        let playing = self.wave.player.is_playing();
        let modal = egui::Modal::new(egui::Id::unique("wave-dialog")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(&title).size(theme::SIZE_HEADING).family(theme::semibold()));
            ui.add_space(theme::SPACE_4);
            match &mut dlg {
                WaveDialog::New { name, rate, channels, secs } => {
                    widgets::row(ui, tr("Ad"), |ui| {
                        ui.add(egui::TextEdit::singleline(name).desired_width(200.0));
                    });
                    widgets::row(ui, tr("Örnekleme hızı"), |ui| {
                        egui::ComboBox::from_id_salt("wave-new-rate")
                            .selected_text(format!("{rate} Hz"))
                            .show_ui(ui, |ui| {
                                for r in [22_050u32, 32_000, 44_100, 48_000, 96_000] {
                                    ui.selectable_value(rate, r, format!("{r} Hz"));
                                }
                            });
                    });
                    widgets::row(ui, tr("Kanallar"), |ui| {
                        ui.selectable_value(channels, 1, tr("Mono"));
                        ui.selectable_value(channels, 2, tr("Stereo"));
                    });
                    widgets::row(ui, tr("Süre"), |ui| {
                        ui.num(widgets::dv(secs).range(0.0..=36_000.0).speed(0.1).suffix(" sn"));
                    });
                    ui.label(
                        RichText::new(tr("Süre 0 ise boş belge açılır; kayıt yapabilir ya da yapıştırabilirsiniz."))
                            .color(theme::text_dim()),
                    );
                }
                WaveDialog::ConfirmClose { .. } => {
                    ui.label(
                        RichText::new(format!(
                            "{} \"{}\"",
                            tr("Kaydetmezseniz son kayıttan sonraki değişiklikler kaybolur:"),
                            close_name
                        ))
                        .color(theme::text_dim()),
                    );
                    widgets::dialog_footer(ui, |ui| {
                        if widgets::primary_button(ui, tr("Kaydet")).clicked() {
                            confirm_choice = Some(0);
                        }
                        if ui.button(RichText::new(tr("Değişiklikleri at")).color(theme::danger())).clicked() {
                            confirm_choice = Some(1);
                        }
                        if ui.button(tr("İptal")).clicked() {
                            confirm_choice = Some(2);
                        }
                    });
                    return;
                }
                WaveDialog::Op(o) => {
                    for p in o.params.iter_mut() {
                        let label = tr(p.label);
                        widgets::row(ui, label, |ui| match &mut p.val {
                            PVal::Num { v, min, max, step, suffix } => {
                                let dec = if *step >= 1.0 { 0 } else if *step >= 0.1 { 1 } else if *step >= 0.01 { 2 } else { 3 };
                                ui.add(
                                    egui::Slider::new(v, *min..=*max)
                                        .step_by(*step)
                                        .fixed_decimals(dec)
                                        .suffix(tr_str(suffix)),
                                );
                            }
                            PVal::Bool(b) => {
                                widgets::toggle(ui, b, label);
                            }
                            PVal::Choice { i, options } => {
                                let cur = options.get(*i).map(|o| tr(o.0)).unwrap_or("");
                                egui::ComboBox::from_id_salt(("wave-op", p.key)).selected_text(cur).show_ui(ui, |ui| {
                                    for (k, (l, _)) in options.iter().enumerate() {
                                        ui.selectable_value(i, k, tr(l));
                                    }
                                });
                            }
                        });
                    }
                    if o.kind == OpKind::Loudness {
                        ui.horizontal(|ui| {
                            for (label, v) in [("Podcast −16", -16.0), ("Yayın −14", -14.0), ("EBU R128 −23", -23.0), ("−19", -19.0)] {
                                if ui.small_button(tr(label)).clicked() {
                                    if let Some(PVal::Num { v: x, .. }) = o.params.first_mut().map(|p| &mut p.val) {
                                        *x = v;
                                    }
                                }
                            }
                        });
                    }
                    if o.kind.scoped() {
                        if let Some(n) = &scope_note {
                            ui.label(RichText::new(n).size(theme::SIZE_SMALL).color(theme::text_dim()));
                        }
                    }
                    if let Some(e) = &o.error {
                        ui.label(RichText::new(tr_str(e)).color(theme::warning()));
                    }
                    let can_preview = o.kind.previewable();
                    widgets::dialog_footer(ui, |ui| {
                        if widgets::primary_button(ui, tr("Uygula")).clicked() {
                            result = Some(true);
                        }
                        if ui.button(tr("İptal")).clicked() {
                            result = Some(false);
                        }
                        if can_preview {
                            let label = if playing { tr("Durdur") } else { tr("Önizle") };
                            if ui.button(label).on_hover_text(tr("Değişikliği belgeye uygulamadan dinleyin")).clicked() {
                                preview = true;
                            }
                        }
                    });
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        result = Some(true);
                    }
                    return;
                }
                WaveDialog::ExportRegions { format } => {
                    ui.label(
                        RichText::new(format!("{} {regions}", tr("Bölge sayısı:"))).color(theme::text_dim()),
                    );
                    widgets::row(ui, tr("Biçim"), |ui| format_combo(ui, "wave-reg-fmt", format, false));
                    ui.label(
                        RichText::new(tr("Her bölge, bölge adıyla ayrı bir dosyaya yazılır; efekt rafı işlenir."))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                }
                WaveDialog::Batch(b) => {
                    ui.horizontal(|ui| {
                        if ui.button(tr("Dosya ekle…")).clicked() {
                            batch_pick = 1;
                        }
                        if ui.button(tr("Klasör ekle…")).clicked() {
                            batch_pick = 2;
                        }
                        if !b.files.is_empty() && ui.button(tr("Temizle")).clicked() {
                            b.files.clear();
                        }
                    });
                    ui.label(RichText::new(format!("{} {}", b.files.len(), tr("dosya"))).color(theme::text_dim()));
                    egui::ScrollArea::vertical().max_height(90.0).show(ui, |ui| {
                        for f in &b.files {
                            ui.label(
                                RichText::new(f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())
                                    .size(theme::SIZE_SMALL),
                            );
                        }
                    });
                    ui.separator();
                    match &b.script {
                        Some(p) => {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} {}", tr("Komut dosyası:"), p.display()));
                                if widgets::icon_small(ui, crate::icons::CLOSE, tr("Komut dosyasını kaldır")).clicked() {
                                    batch_pick = 4;
                                }
                            });
                        }
                        None => {
                            ui.checkbox(&mut b.rack, tr("Etkin belgenin efekt rafını uygula"));
                            ui.checkbox(&mut b.denoise, tr("Gürültü azalt"));
                            ui.checkbox(&mut b.strip, tr("Uzun sessizlikleri kısalt"));
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut b.loudness, tr("Ses yüksekliği eşitle"));
                                ui.add_enabled(
                                    b.loudness,
                                    egui::DragValue::new(&mut b.target).range(-40.0..=-5.0).speed(0.5).suffix(" LUFS"),
                                );
                            });
                            if ui.small_button(tr("JSON komut dosyası seç…")).clicked() {
                                batch_pick = 3;
                            }
                        }
                    }
                    ui.separator();
                    widgets::row(ui, tr("Biçim"), |ui| format_combo(ui, "wave-batch-fmt", &mut b.format, false));
                    widgets::row(ui, tr("Çıktı klasörü"), |ui| {
                        let label = b.out.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| tr("Seçilmedi").to_string());
                        if ui.button(label).clicked() {
                            batch_pick = 5;
                        }
                    });
                    ui.label(
                        RichText::new(tr("Girdi dosyalarının üzerine asla yazılmaz."))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                }
            }
            let ok_enabled = match &dlg {
                WaveDialog::Batch(b) => !b.files.is_empty() && b.out.is_some(),
                WaveDialog::ExportRegions { .. } => regions > 0,
                _ => true,
            };
            widgets::dialog_footer(ui, |ui| {
                let label = match &dlg {
                    WaveDialog::Batch(_) => tr("Başlat"),
                    WaveDialog::ExportRegions { .. } => tr("Klasör seç ve aktar…"),
                    _ => tr("Tamam"),
                };
                if ui.add_enabled(ok_enabled, egui::Button::new(label)).clicked() {
                    result = Some(true);
                }
                if ui.button(tr("İptal")).clicked() {
                    result = Some(false);
                }
            });
        });
        if modal.should_close() && result.is_none() && confirm_choice.is_none() {
            result = Some(false);
            confirm_choice = Some(2);
        }

        match dlg {
            WaveDialog::ConfirmClose { index, quit } => match confirm_choice {
                Some(0) => {
                    self.activate_wave(Some(index));
                    if self.save_wave(false) {
                        self.wave.close(index);
                        if quit {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
                Some(1) => {
                    self.wave.close(index);
                    if quit {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                Some(_) => {}
                None => self.wave.dialog = Some(WaveDialog::ConfirmClose { index, quit }),
            },
            WaveDialog::New { name, rate, channels, secs } => match result {
                Some(true) => self.create_wave(&name, rate, channels, secs),
                Some(false) => {}
                None => self.wave.dialog = Some(WaveDialog::New { name, rate, channels, secs }),
            },
            WaveDialog::Op(mut o) => {
                if preview {
                    if playing {
                        self.wave_stop();
                    } else if let Err(e) = self.wave_preview_op(&o) {
                        o.error = Some(e);
                    }
                }
                match result {
                    Some(true) => match self.wave_build(&o) {
                        Ok(cmd) => {
                            self.wave_stop();
                            let label = o.kind.label().to_string();
                            let r = self.wave.tab_mut().map(|t| t.run_labeled(&label, vec![cmd]));
                            match r {
                                Some(Ok(_)) => {}
                                Some(Err(e)) => {
                                    o.error = Some(e);
                                    self.wave.dialog = Some(WaveDialog::Op(o));
                                }
                                None => {}
                            }
                        }
                        Err(e) => {
                            o.error = Some(e);
                            self.wave.dialog = Some(WaveDialog::Op(o));
                        }
                    },
                    Some(false) => {
                        if self.wave.player.is_playing() {
                            self.wave_stop();
                        }
                    }
                    None => self.wave.dialog = Some(WaveDialog::Op(o)),
                }
            }
            WaveDialog::ExportRegions { format } => match result {
                Some(true) => self.wave_export_regions(format),
                Some(false) => {}
                None => self.wave.dialog = Some(WaveDialog::ExportRegions { format }),
            },
            WaveDialog::Batch(mut b) => {
                match batch_pick {
                    1 => {
                        let mut d =
                            crate::fsdialog::FileDialog::new().set_title(tr("Ses dosyaları"));
                        for (name, exts) in super::open_filters() {
                            d = d.add_filter(name, &exts);
                        }
                        if let Some(p) = d.pick_files() {
                            for f in p {
                                if !b.files.contains(&f) {
                                    b.files.push(f);
                                }
                            }
                        }
                    }
                    2 => {
                        if let Some(dir) =
                            crate::fsdialog::FileDialog::new().set_title(tr("Klasör")).pick_folder()
                        {
                            let mut list: Vec<PathBuf> = std::fs::read_dir(&dir)
                                .map(|rd| {
                                    rd.filter_map(|e| e.ok().map(|e| e.path()))
                                        .filter(|p| {
                                            p.extension().and_then(|e| e.to_str()).is_some_and(
                                                |e| {
                                                    regina_wave::file::OPEN_EXTENSIONS
                                                        .contains(&e.to_lowercase().as_str())
                                                },
                                            )
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            list.sort();
                            for f in list {
                                if !b.files.contains(&f) {
                                    b.files.push(f);
                                }
                            }
                        }
                    }
                    3 => {
                        b.script = crate::fsdialog::FileDialog::new()
                            .set_title(tr("Komut dosyası"))
                            .add_filter("JSON", &["json"])
                            .pick_file();
                    }
                    4 => b.script = None,
                    5 => {
                        if let Some(d) = crate::fsdialog::FileDialog::new()
                            .set_title(tr("Çıktı klasörü"))
                            .pick_folder()
                        {
                            b.out = Some(d);
                        }
                    }
                    _ => {}
                }
                match result {
                    Some(true) => {
                        if let Err(e) = self.wave_start_batch(&b) {
                            self.toasts.error(e);
                            self.wave.dialog = Some(WaveDialog::Batch(b));
                        }
                    }
                    Some(false) => {}
                    None => self.wave.dialog = Some(WaveDialog::Batch(b)),
                }
            }
        }
    }

    pub(crate) fn wave_batch_dialog(&mut self) {
        let files: Vec<PathBuf> = Vec::new();
        self.wave.dialog = Some(WaveDialog::Batch(BatchDialog {
            files,
            out: None,
            format: AudioFormat::Wav24,
            rack: self.wave.tab().is_some_and(|t| t.doc.has_rack()),
            denoise: false,
            strip: false,
            loudness: true,
            target: -16.0,
            script: None,
        }));
    }

    /// Toplu işlem komutları.
    fn batch_commands(&self, b: &BatchDialog) -> Result<Vec<WaveCommand>, String> {
        if let Some(p) = &b.script {
            let text = std::fs::read_to_string(p).map_err(|e| e.to_string())?;
            let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let list = match v {
                Value::Array(a) => a,
                Value::Object(mut o) => match o.remove("commands") {
                    Some(Value::Array(a)) => a,
                    _ => vec![Value::Object(o)],
                },
                _ => return Err(tr("Komut dosyası bir dizi olmalı").to_string()),
            };
            return list
                .into_iter()
                .map(|c| serde_json::from_value::<WaveCommand>(c).map_err(|e| e.to_string()))
                .collect();
        }
        let mut cmds = Vec::new();
        if b.denoise {
            cmds.push(serde_json::from_value(json!({"op": "denoise"})).map_err(|e| e.to_string())?);
        }
        if b.rack {
            if let Some(t) = self.wave.tab() {
                let chain: Vec<_> =
                    t.doc.rack.iter().map(regina_wave::command::EffectSpec::from_effect).collect();
                if !chain.is_empty() {
                    cmds.push(WaveCommand::Effect {
                        chain,
                        start: None,
                        end: None,
                        channels: None,
                    });
                }
            }
        }
        if b.strip {
            cmds.push(
                serde_json::from_value(json!({"op": "strip_silence"}))
                    .map_err(|e| e.to_string())?,
            );
        }
        if b.loudness {
            cmds.push(WaveCommand::Loudness {
                target_lufs: b.target,
                peak_ceiling: -1.0,
                start: None,
                end: None,
            });
        }
        if cmds.is_empty() {
            return Err(tr("En az bir işlem seçin").to_string());
        }
        Ok(cmds)
    }

    fn wave_start_batch(&mut self, b: &BatchDialog) -> Result<(), String> {
        let cmds = self.batch_commands(b)?;
        let out = b.out.clone().ok_or_else(|| tr("Çıktı klasörü seçin").to_string())?;
        let files = b.files.clone();
        let opts = SaveOptions { format: b.format, bitrate: self.prefs.audio_bitrate };
        let done = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let (d2, c2) = (done.clone(), cancel.clone());
        let total = files.len();
        std::thread::Builder::new()
            .name("regina-wave-batch".into())
            .spawn(move || {
                let r = regina_wave::file::batch(&files, &out, &cmds, opts, |i, _| {
                    d2.store(i, Ordering::Relaxed);
                    !c2.load(Ordering::Relaxed)
                });
                let _ = tx.send(r);
            })
            .map_err(|e| e.to_string())?;
        self.wave.batch = Some(BatchJob { total, done, cancel, rx });
        self.toasts.info(format!("{} {total} {}", tr("Toplu işlem başladı:"), tr("dosya")));
        Ok(())
    }

    /// Toplu işlemin bitişini denetler.
    pub(crate) fn poll_wave_batch(&mut self) {
        let Some(job) = &self.wave.batch else { return };
        match job.rx.try_recv() {
            Ok(results) => {
                let ok = results.iter().filter(|r| r.1.is_ok()).count();
                let failed: Vec<String> = results
                    .iter()
                    .filter_map(|(p, r)| {
                        r.as_ref().err().map(|e| {
                            format!(
                                "{}: {e}",
                                p.file_name()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_default()
                            )
                        })
                    })
                    .collect();
                if failed.is_empty() {
                    self.toasts.success(format!(
                        "{} {ok} {}",
                        tr("Toplu işlem bitti:"),
                        tr("dosya")
                    ));
                } else {
                    self.toasts.warn(format!(
                        "{} {ok}/{} — {}",
                        tr("Toplu işlem bitti:"),
                        results.len(),
                        failed.join("; ")
                    ));
                }
                self.wave.batch = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.wave.batch = None,
        }
    }

    fn wave_export_regions(&mut self, format: AudioFormat) {
        let Some(dir) =
            crate::fsdialog::FileDialog::new().set_title(tr("Bölgeleri dışa aktar")).pick_folder()
        else {
            return;
        };
        let bitrate = self.prefs.audio_bitrate;
        let Some(tab) = self.wave.tab() else { return };
        match regina_wave::file::export_regions(&tab.doc, &dir, SaveOptions { format, bitrate }) {
            Ok(files) => {
                self.toasts.success(format!("{} {}", files.len(), tr("bölge dışa aktarıldı")))
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Dışa aktarılamadı"))),
        }
    }
}
