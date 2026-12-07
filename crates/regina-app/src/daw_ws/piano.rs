//! Piyano rulosu ve adım sıralayıcı (Faz 15): MIDI klibinin desenini düzenler.
//!
//! Düzenleyici alttaki panelde açılır. Nota konumları klibin başından vuruş (çeyrek nota)
//! cinsindendir; desen klipte döngüyle yineleniyorsa her yineleme aynı notadır, birini
//! düzenlemek hepsini değiştirir. Sürüklemeler tek geri alma adımında birleşir; birleştirme,
//! akor yürüyüşü gibi işler komutla (ajanla aynı yol) yapılır. Davul kanallarında adım
//! sıralayıcı görünümü vardır.

use super::DawTab;
use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::icons;
use crate::theme;
use crate::widgets;
use egui::{Color32, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use regina_seq::command::{NotePatch, SeqCommand};
use regina_seq::instruments::{DRUM_VOICES, drum_voice};
use regina_seq::midi;
use regina_seq::model::{CcPoint, InstrumentKind, Note, PatternId};
use regina_seq::{ClipId, Session, TrackId};

/// Klavye sütunu.
pub(crate) const KEYS_W: f32 = 64.0;
/// Hız / CC şeridi.
const LANE_H: f32 = 72.0;
/// Üstteki ölçü cetveli.
pub(crate) const RULER_H: f32 = 18.0;
/// Nota kenarını yakalama payı (piksel).
const EDGE: f32 = 6.0;
/// Adım sıralayıcı satırı.
pub(crate) const STEP_H: f32 = 22.0;
/// Adım uzunluğu (on altılık).
const STEP: f64 = 0.25;
/// Adım sıralayıcıda ses adları sütunu.
pub(crate) const STEP_LABEL_W: f32 = 120.0;

/// Izgara seçenekleri (vuruş, ad).
pub const GRIDS: &[(f64, &str)] = &[
    (4.0, "1/1"),
    (2.0, "1/2"),
    (1.0, "1/4"),
    (0.5, "1/8"),
    (1.0 / 3.0, "1/8T"),
    (0.25, "1/16"),
    (1.0 / 6.0, "1/16T"),
    (0.125, "1/32"),
];

/// Akor yardımcısı (boş = tek nota).
pub const CHORD_TYPES: &[&str] =
    &["", "maj", "m", "7", "maj7", "m7", "dim", "aug", "sus2", "sus4", "6", "m6", "9", "add9", "5"];

/// Gamın görünen adı.
pub fn scale_label(key: &str) -> &'static str {
    tr(match key {
        "major" => "Majör",
        "minor" => "Minör",
        "harmonic_minor" => "Armonik minör",
        "melodic_minor" => "Melodik minör",
        "dorian" => "Dor",
        "phrygian" => "Frig",
        "lydian" => "Lidya",
        "mixolydian" => "Miksolidya",
        "locrian" => "Lokriya",
        "major_pentatonic" => "Majör pentatonik",
        "minor_pentatonic" => "Minör pentatonik",
        "blues" => "Blues",
        "chromatic" => "Kromatik",
        _ => "?",
    })
}

/// CC şeridi seçenekleri.
const CCS: &[(u8, &str)] =
    &[(1, "Modülasyon"), (7, "Ses"), (11, "İfade"), (64, "Sürdürme pedalı"), (74, "Parlaklık")];

/// Düzenleme aracı.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Draw,
    Select,
    Erase,
    Split,
}

/// Alt şerit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Velocity,
    Cc(u8),
}

/// Sürükleme durumu.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PDrag {
    #[default]
    None,
    /// Notaları taşı: (desen sıraları, ilk değerler, basılan vuruş ve perde).
    Move { idx: Vec<usize>, orig: Vec<Note>, beat: f64, key: i32 },
    /// Nota sonlarını uzat / kısalt.
    Resize { idx: Vec<usize>, orig: Vec<Note>, beat: f64 },
    /// Dikdörtgen seçim (basılan nokta).
    Box { from: Pos2 },
    /// Silgi.
    Erase,
    /// Hız şeridi.
    Vel { idx: Vec<usize> },
    /// CC şeridi.
    Cc,
    /// Adım hücreleri: açılan ya da kapanan.
    Steps { on: bool },
}

/// Açık düzenleyici.
pub struct Editor {
    pub clip: ClipId,
    pub tool: Tool,
    /// Adım sıralayıcı görünümü (davul kanalları).
    pub steps: bool,
    /// Vuruş başına piksel.
    pub ppb: f32,
    /// Görünen ilk vuruş (klip başından).
    pub x0: f64,
    /// Perde satırı yüksekliği.
    pub key_h: f32,
    /// Üst kenardaki perde.
    pub top: f32,
    /// Izgara (vuruş).
    pub grid: f64,
    /// Yeni nota uzunluğu (vuruş).
    pub len: f64,
    pub vel: u8,
    /// Seçili notalar (desendeki sıra).
    pub sel: Vec<usize>,
    pub drag: PDrag,
    pub lane: Lane,
    /// Akor yardımcısı türü (boş = kapalı).
    pub chord: &'static str,
    /// Diğer kliplerin notaları soluk gösterilir.
    pub ghosts: bool,
    /// Önizlemede çalan nota.
    pub preview: Option<u8>,
    /// Akor yürüyüşü metni.
    pub progression: String,
    pub fit: bool,
    /// Kısayollar düzenleyiciye gider (son tıklama burada).
    pub focus: bool,
    pub rect: Option<Rect>,
}

impl Editor {
    pub fn new(clip: ClipId, drums: bool) -> Self {
        Editor {
            clip,
            tool: Tool::Draw,
            steps: drums,
            ppb: 60.0,
            x0: 0.0,
            key_h: 14.0,
            top: 84.0,
            grid: 0.25,
            len: 0.25,
            vel: 100,
            sel: Vec::new(),
            drag: PDrag::None,
            lane: Lane::Velocity,
            chord: "",
            ghosts: true,
            preview: None,
            progression: String::new(),
            fit: true,
            focus: true,
            rect: None,
        }
    }

    /// Komutlar için seçim (1'den başlayan sıralar; boşsa bütün notalar).
    fn select_arg(&self) -> Option<Vec<usize>> {
        (!self.sel.is_empty()).then(|| self.sel.iter().map(|i| i + 1).collect())
    }
}

/// Düzenlenen klibin bağlamı.
#[derive(Clone, Copy, Debug)]
struct Cx {
    pid: PatternId,
    track: TrackId,
    ti: usize,
    /// Klibin desendeki başlangıcı (vuruş).
    off: f64,
    /// Klibin uzunluğu (vuruş).
    span: f64,
    /// Desen döngüsü (vuruş).
    len: f64,
    /// Klibin zaman çizelgesindeki başlangıcı (vuruş).
    b0: f64,
    drums: bool,
}

fn context(s: &Session, clip: ClipId) -> Option<Cx> {
    let (ti, ci) = s.find_clip(clip)?;
    let t = &s.tracks[ti];
    let c = &t.clips[ci];
    let p = s.pattern(c.pattern?)?;
    let (b0, b1) = s.clip_beats(c);
    Some(Cx {
        pid: p.id,
        track: t.id,
        ti,
        off: c.beat_offset.max(0.0),
        span: (b1 - b0).max(1e-6),
        len: p.length,
        b0,
        drums: t.instrument.as_ref().is_some_and(|i| i.kind == InstrumentKind::Drums),
    })
}

impl Cx {
    fn looping(&self) -> bool {
        self.len > 0.0 && self.span > self.len + 1e-9
    }

    /// Klip vuruşu → desen vuruşu (döngüde ilk yinelemeye katlanır).
    fn in_pattern(&self, b: f64) -> f64 {
        let pb = b + self.off;
        if self.looping() { pb.rem_euclid(self.len) } else { pb.max(0.0) }
    }

    /// Notanın görünür kopyaları (klip başından vuruş).
    fn instances(&self, n: &Note) -> Vec<f64> {
        let first = n.beat - self.off;
        if self.len <= 0.0 || n.beat >= self.len {
            return vec![first];
        }
        let mut v = Vec::new();
        let k0 = ((self.off - n.beat - n.len) / self.len).floor() as i64;
        let k1 = ((self.span + self.off - n.beat) / self.len).ceil() as i64;
        for k in k0..=k1.min(k0 + 512) {
            let x = first + k as f64 * self.len;
            if x + n.len > 0.0 && x < self.span {
                v.push(x);
            }
        }
        // Klibin sonundan taşan ilk kopya da görünür (çalınmaz)
        if !v.iter().any(|x| (x - first).abs() < 1e-9) && first + n.len > 0.0 {
            v.push(first);
        }
        v
    }
}

/// Değişiklikten sonra: notaları sıralar, seçimi yeni sıralara taşır; döngüsüz klipte desen
/// ve klip notaları kapsayacak kadar (ölçü katı) uzar.
fn finish(s: &mut Session, clip: ClipId, sel: &mut Vec<usize>) {
    let Some((ti, ci)) = s.find_clip(clip) else { return };
    let c = &s.tracks[ti].clips[ci];
    let Some(pid) = c.pattern else { return };
    let (b0, b1) = s.clip_beats(c);
    let off = c.beat_offset.max(0.0);
    let start = c.start;
    let bar = s.tempo.at_beat(b0).quarters_per_bar();
    let rate = s.sample_rate;
    let Some(p) = s.pattern_mut(pid) else { return };
    let picked: Vec<Note> = sel.iter().filter_map(|i| p.notes.get(*i).copied()).collect();
    p.tidy();
    *sel = picked.iter().filter_map(|n| p.notes.iter().position(|m| m == n)).collect();
    sel.sort_unstable();
    sel.dedup();
    let span = b1 - b0;
    if p.length > 0.0 && span > p.length + 1e-9 {
        return;
    }
    let need = p.content_end();
    if need > p.length + 1e-9 {
        p.length = (need / bar).ceil().max(1.0) * bar;
    }
    let need_span = need - off;
    if need_span > span + 1e-9 {
        let beats = (need_span / bar).ceil() * bar;
        let end = s.tempo.samples_at_beat(b0 + beats, rate);
        let c = &mut s.tracks[ti].clips[ci];
        c.length = c.length.max(end - start);
    }
}

/// Perde adı (davul kanalında ses adı).
fn key_label(p: u8, drums: bool) -> String {
    if drums
        && let Some(v) = drum_voice(p)
        && DRUM_VOICES[v].2.first() == Some(&p)
    {
        return tr_str(DRUM_VOICES[v].1);
    }
    midi::pitch_name(p)
}

fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

/// Akor yardımcısıyla çizilecek perdeler.
fn chord_pitches(root: u8, chord: &str) -> Vec<u8> {
    if chord.is_empty() {
        return vec![root];
    }
    let sym = format!("{}{}", regina_seq::music::key_name(root % 12), chord);
    midi::chord_notes(&sym, root as i32 / 12 - 1, 0).unwrap_or_else(|_| vec![root])
}

/// Görünümden sonra yapılacak işler.
enum EAct {
    Cmds(&'static str, Vec<SeqCommand>),
    Locate(i64),
    Preview(Option<(u8, u8)>),
    Close,
}

impl ReginaApp {
    /// MIDI klibini düzenleyicide açar.
    pub(crate) fn open_editor(&mut self, clip: ClipId) {
        let Some(tab) = self.daw.tab() else { return };
        let Some(cx) = context(&tab.session, clip) else { return };
        self.daw.editor = Some(Editor::new(clip, cx.drums));
        if let Some(t) = self.daw.tab_mut() {
            t.sel_track = Some(cx.track);
            t.sel_clips = vec![clip];
        }
    }

    /// Önizleme notası (motor açıksa; canlı MIDI düzenlenen kanala gider).
    fn editor_preview(&mut self, note: Option<(u8, u8)>) {
        let Some(ed) = self.daw.editor.as_mut() else { return };
        let old = ed.preview.take();
        let uid = self.daw.tab().map(|t| t.uid);
        let Some(a) = self.daw.audio.as_ref().filter(|a| Some(a.tab) == uid) else { return };
        if let Some(k) = old {
            a.handle.send_midi([0x80, k, 0]);
        }
        if let Some((k, v)) = note {
            a.handle.send_midi([0x90, k, v.max(1)]);
            if let Some(ed) = self.daw.editor.as_mut() {
                ed.preview = Some(k);
            }
        }
    }

    /// Alttaki düzenleyici paneli.
    pub(crate) fn daw_editor_ui(&mut self, ui: &mut Ui) {
        let Some(mut ed) = self.daw.editor.take() else { return };
        let Some(tab) = self.daw.tab() else { return };
        let Some(cx) = context(&tab.session, ed.clip) else {
            // Klip silindi
            return;
        };
        if !cx.drums {
            ed.steps = false;
        }
        let mut acts: Vec<EAct> = Vec::new();
        self.editor_toolbar(ui, &mut ed, &cx, &mut acts);
        ui.add_space(2.0);
        let rect = ui.available_rect_before_wrap();
        ed.rect = Some(rect);
        // Kısayolların hedefi: son basış nerede olduysa
        if let Some(p) = ui.input(|i| i.pointer.press_origin().filter(|_| i.pointer.any_pressed()))
        {
            ed.focus = rect.expand(40.0).contains(p);
        }
        if ed.steps {
            self.step_view(ui, &mut ed, &cx, rect, &mut acts);
        } else {
            self.piano_view(ui, &mut ed, &cx, rect, &mut acts);
        }
        // Bırakınca önizleme susar
        if ed.preview.is_some() && !ui.input(|i| i.pointer.any_down()) {
            acts.push(EAct::Preview(None));
        }
        let mut close = false;
        self.daw.editor = Some(ed);
        for a in acts {
            match a {
                EAct::Cmds(label, cmds) => {
                    if let Some(tab) = self.daw.tab_mut() {
                        if let Err(e) = tab.run_labeled(label, cmds) {
                            self.toasts.warn(tr_str(&e));
                        }
                    }
                    if let Some(ed) = self.daw.editor.as_mut() {
                        ed.sel.clear();
                    }
                }
                EAct::Locate(p) => self.daw_locate(p),
                EAct::Preview(n) => self.editor_preview(n),
                EAct::Close => close = true,
            }
        }
        if close {
            self.editor_preview(None);
            self.daw.editor = None;
        }
    }

    fn editor_toolbar(&mut self, ui: &mut Ui, ed: &mut Editor, cx: &Cx, acts: &mut Vec<EAct>) {
        let Some(tab) = self.daw.tab() else { return };
        let s = &tab.session;
        let clip_name = s
            .find_clip(ed.clip)
            .map(|(t, i)| s.tracks[t].clips[i].name.clone())
            .unwrap_or_default();
        let p = s.pattern(cx.pid);
        let uses = s.pattern_uses(cx.pid);
        let clip = ed.clip.to_string();
        let key = s.key.clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(
                RichText::new(format!("{} {}", icons::PIANO, clip_name))
                    .strong()
                    .size(theme::SIZE_BODY),
            )
            .on_hover_text(format!(
                "{}: {}  ·  {} {:.2}",
                tr("Desen"),
                p.map(|p| p.name.as_str()).unwrap_or(""),
                tr("Döngü (vuruş)"),
                cx.len
            ));
            if uses > 1 {
                ui.label(
                    RichText::new(format!("{} ×{uses}", icons::LINKED))
                        .size(theme::SIZE_SMALL)
                        .color(theme::accent()),
                )
                .on_hover_text(tr("Bağlı kopyalar: bu deseni çalan klipler birlikte değişir"));
                if ui
                    .small_button(tr("Ayır"))
                    .on_hover_text(tr("Bu klibe desenin kendi kopyasını ver"))
                    .clicked()
                {
                    acts.push(EAct::Cmds(
                        "Deseni ayır",
                        vec![SeqCommand::MakeUnique { clip: clip.clone() }],
                    ));
                }
            }
            ui.separator();
            if cx.drums {
                widgets::segmented(
                    ui,
                    &mut ed.steps,
                    &[(false, tr("Piyano rulosu")), (true, tr("Adımlar"))],
                );
                ui.separator();
            }
            if !ed.steps {
                for (t, icon, tip) in [
                    (
                        Tool::Draw,
                        icons::TOOL_PENCIL,
                        tr("Çiz (B): boş yere tıkla nota ekle, sürükle uzunluk"),
                    ),
                    (
                        Tool::Select,
                        icons::TOOL_SELECT,
                        tr("Seç (V): tıkla / çerçeve çiz, sürükle taşı"),
                    ),
                    (
                        Tool::Erase,
                        icons::TOOL_ERASER,
                        tr("Sil (E): üzerinden geçtiğin notalar silinir"),
                    ),
                    (Tool::Split, icons::SPLIT, tr("Böl (C): notayı tıklanan yerden ikiye ayır")),
                ] {
                    if widgets::icon_toggle(ui, ed.tool == t, icon, tip).clicked() {
                        ed.tool = t;
                    }
                }
                ui.separator();
            }
            let grid_name =
                GRIDS.iter().find(|g| (g.0 - ed.grid).abs() < 1e-9).map(|g| g.1).unwrap_or("?");
            egui::ComboBox::from_id_salt("piano-grid")
                .width(58.0)
                .selected_text(grid_name)
                .show_ui(ui, |ui| {
                    for (g, n) in GRIDS {
                        if ui.selectable_label((ed.grid - g).abs() < 1e-9, *n).clicked() {
                            ed.grid = *g;
                            ed.len = *g;
                        }
                    }
                })
                .response
                .on_hover_text(tr("Izgara (Shift ile geçici kapalı)"));
            if !ed.steps {
                let len_name = GRIDS
                    .iter()
                    .find(|g| (g.0 - ed.len).abs() < 1e-9)
                    .map(|g| g.1.to_string())
                    .unwrap_or_else(|| format!("{:.2}", ed.len));
                egui::ComboBox::from_id_salt("piano-len")
                    .width(58.0)
                    .selected_text(format!("{} {len_name}", icons::MUSIC))
                    .show_ui(ui, |ui| {
                        for (g, n) in GRIDS {
                            if ui.selectable_label((ed.len - g).abs() < 1e-9, *n).clicked() {
                                ed.len = *g;
                            }
                        }
                    })
                    .response
                    .on_hover_text(tr("Yeni notanın uzunluğu"));
                let chord_name = if ed.chord.is_empty() {
                    tr("Tek nota").to_string()
                } else {
                    ed.chord.to_string()
                };
                egui::ComboBox::from_id_salt("piano-chord")
                    .width(76.0)
                    .selected_text(chord_name)
                    .show_ui(ui, |ui| {
                        for c in CHORD_TYPES {
                            let n = if c.is_empty() { tr("Tek nota") } else { c };
                            if ui.selectable_label(ed.chord == *c, n).clicked() {
                                ed.chord = c;
                            }
                        }
                    })
                    .response
                    .on_hover_text(tr(
                        "Akor yardımcısı: tıklanan nota kök olur, akorun tamamı eklenir",
                    ));
                ui.add(widgets::dv(&mut ed.vel).range(1..=127).prefix(tr("Hız ")))
                    .on_hover_text(tr("Yeni notaların hızı (velocity)"));
                ui.separator();
                if ui
                    .button(tr("Quantize"))
                    .on_hover_text(tr("Seçili notaları (seçim yoksa hepsini) ızgaraya çek (Q)"))
                    .clicked()
                {
                    acts.push(EAct::Cmds(
                        "Quantize",
                        vec![SeqCommand::Quantize {
                            clip: clip.clone(),
                            grid: ed.grid,
                            strength: 1.0,
                            swing: 0.0,
                            ends: false,
                            select: ed.select_arg(),
                            from: None,
                            to: None,
                            pitches: None,
                        }],
                    ));
                }
            } else if let Some(p) = p {
                let steps = (p.length / STEP).round() as usize;
                egui::ComboBox::from_id_salt("steps-count")
                    .width(64.0)
                    .selected_text(format!("{steps} {}", tr("adım")))
                    .show_ui(ui, |ui| {
                        for n in [8usize, 16, 32, 48, 64] {
                            if ui
                                .selectable_label(steps == n, format!("{n} {}", tr("adım")))
                                .clicked()
                            {
                                acts.push(EAct::Cmds(
                                    "Desen ayarı",
                                    vec![SeqCommand::SetPattern {
                                        pattern: cx.pid.to_string(),
                                        patch: regina_seq::command::PatternPatch {
                                            length: Some(n as f64 * STEP),
                                            ..Default::default()
                                        },
                                    }],
                                ));
                            }
                        }
                    })
                    .response
                    .on_hover_text(tr("Desen uzunluğu (on altılık adım)"));
            }
            ui.menu_button(icons::MENU, |ui| {
                let sel = ed.select_arg();
                let patch = |p: NotePatch| SeqCommand::SetNotes {
                    clip: clip.clone(),
                    select: sel.clone(),
                    from: None,
                    to: None,
                    pitches: None,
                    patch: p,
                };
                if ui.button(tr("Tümünü seç (Ctrl+A)")).clicked() {
                    if let Some(p) = p {
                        ed.sel = (0..p.notes.len()).collect();
                    }
                    ui.close();
                }
                if ui
                    .button(tr("Birleştir"))
                    .on_hover_text(tr("Art arda aynı perdedeki notaları tek nota yap"))
                    .clicked()
                {
                    acts.push(EAct::Cmds(
                        "Notaları birleştir",
                        vec![SeqCommand::MergeNotes {
                            clip: clip.clone(),
                            select: sel.clone(),
                            from: None,
                            to: None,
                            pitches: None,
                        }],
                    ));
                    ui.close();
                }
                if ui
                    .button(tr("Legato"))
                    .on_hover_text(tr("Her nota bir sonrakine dek uzar"))
                    .clicked()
                {
                    acts.push(EAct::Cmds(
                        "Notaları düzenle",
                        vec![patch(NotePatch { legato: true, ..Default::default() })],
                    ));
                    ui.close();
                }
                if ui
                    .button(tr("İnsanileştir"))
                    .on_hover_text(tr("Zamanlamaya ve hıza küçük rastgele sapma"))
                    .clicked()
                {
                    acts.push(EAct::Cmds(
                        "Notaları düzenle",
                        vec![patch(NotePatch { humanize: Some(0.02), ..Default::default() })],
                    ));
                    ui.close();
                }
                if ui
                    .add_enabled(key.is_some(), egui::Button::new(tr("Tona yasla")))
                    .on_disabled_hover_text(tr("Önce şarkının tonunu seçin"))
                    .clicked()
                {
                    acts.push(EAct::Cmds(
                        "Notaları düzenle",
                        vec![patch(NotePatch { snap_to_key: true, ..Default::default() })],
                    ));
                    ui.close();
                }
                if ui.button(tr("Oktav yukarı")).clicked() {
                    acts.push(EAct::Cmds(
                        "Notaları düzenle",
                        vec![patch(NotePatch { transpose: Some(12), ..Default::default() })],
                    ));
                    ui.close();
                }
                if ui.button(tr("Oktav aşağı")).clicked() {
                    acts.push(EAct::Cmds(
                        "Notaları düzenle",
                        vec![patch(NotePatch { transpose: Some(-12), ..Default::default() })],
                    ));
                    ui.close();
                }
                ui.separator();
                ui.label(
                    RichText::new(tr("Akor yürüyüşü"))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_dim()),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut ed.progression)
                            .hint_text("Am F C G")
                            .desired_width(140.0),
                    );
                    if ui
                        .button(tr("Yaz"))
                        .on_hover_text(tr("Her ölçüye bir akor, en az hareketle"))
                        .clicked()
                        && !ed.progression.trim().is_empty()
                    {
                        acts.push(EAct::Cmds(
                            "Akor ekle",
                            vec![SeqCommand::AddChords {
                                clip: clip.clone(),
                                chords: Vec::new(),
                                progression: Some(ed.progression.trim().to_string()),
                                at: 0.0,
                                every: None,
                                octave: 4,
                                vel: Some(ed.vel),
                                arp: None,
                                bass: false,
                                voice_lead: true,
                            }],
                        ));
                        ui.close();
                    }
                });
                ui.separator();
                ui.label(RichText::new(tr("Ton")).size(theme::SIZE_SMALL).color(theme::text_dim()));
                ui.horizontal(|ui| {
                    let (cur_pc, cur_scale) =
                        key.clone().map(|(k, s)| (Some(k), s)).unwrap_or((None, "major".into()));
                    egui::ComboBox::from_id_salt("piano-key")
                        .width(56.0)
                        .selected_text(cur_pc.map(regina_seq::music::key_name).unwrap_or("—"))
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(cur_pc.is_none(), "—").clicked() {
                                acts.push(EAct::Cmds(
                                    "Ton",
                                    vec![SeqCommand::SetKey { key: None, scale: None }],
                                ));
                            }
                            for pc in 0..12u8 {
                                let n = regina_seq::music::key_name(pc);
                                if ui.selectable_label(cur_pc == Some(pc), n).clicked() {
                                    acts.push(EAct::Cmds(
                                        "Ton",
                                        vec![SeqCommand::SetKey {
                                            key: Some(n.into()),
                                            scale: Some(cur_scale.clone()),
                                        }],
                                    ));
                                }
                            }
                        });
                    egui::ComboBox::from_id_salt("piano-scale")
                        .width(120.0)
                        .selected_text(scale_label(&cur_scale))
                        .show_ui(ui, |ui| {
                            for (sc, _) in midi::SCALES {
                                if ui.selectable_label(cur_scale == *sc, scale_label(sc)).clicked()
                                {
                                    let k = cur_pc.unwrap_or(0);
                                    acts.push(EAct::Cmds(
                                        "Ton",
                                        vec![SeqCommand::SetKey {
                                            key: Some(regina_seq::music::key_name(k).into()),
                                            scale: Some(sc.to_string()),
                                        }],
                                    ));
                                }
                            }
                        });
                });
                ui.separator();
                ui.checkbox(&mut ed.ghosts, tr("Diğer kliplerin notalarını göster"));
            })
            .response
            .accessible_name(tr("Diğer nota işlemleri"))
            .on_hover_text(tr("Diğer nota işlemleri"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::icon_button(ui, icons::CLOSE, tr("Düzenleyiciyi kapat")).clicked() {
                    acts.push(EAct::Close);
                }
                if !ed.steps {
                    let name = match ed.lane {
                        Lane::Velocity => tr("Hız").to_string(),
                        Lane::Cc(n) => format!("CC {n}"),
                    };
                    egui::ComboBox::from_id_salt("piano-lane")
                        .width(84.0)
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            if ui.selectable_label(ed.lane == Lane::Velocity, tr("Hız")).clicked()
                            {
                                ed.lane = Lane::Velocity;
                            }
                            for (n, label) in CCS {
                                if ui
                                    .selectable_label(
                                        ed.lane == Lane::Cc(*n),
                                        format!("CC {n} · {}", tr(label)),
                                    )
                                    .clicked()
                                {
                                    ed.lane = Lane::Cc(*n);
                                }
                            }
                        })
                        .response
                        .on_hover_text(tr("Alt şerit: nota hızı ya da MIDI CC"));
                    if widgets::icon_button(ui, icons::FIT, tr("Klibi sığdır")).clicked() {
                        ed.fit = true;
                    }
                }
            });
        });
    }

    /// Piyano rulosu: klavye, nota ızgarası, hız / CC şeridi.
    fn piano_view(
        &mut self,
        ui: &mut Ui,
        ed: &mut Editor,
        cx: &Cx,
        full: Rect,
        acts: &mut Vec<EAct>,
    ) {
        let play_pos = self.daw.playhead();
        let playing = self.daw.is_playing();
        let snap_on = self.prefs.daw_snap;
        let Some(tab) = self.daw.tab_mut() else { return };
        let uid = tab.uid;
        ui.allocate_rect(full, Sense::hover());
        let body = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - LANE_H));
        let ruler = Rect::from_min_max(
            pos2(body.left() + KEYS_W, body.top()),
            pos2(body.right(), body.top() + RULER_H),
        );
        let keys = Rect::from_min_max(
            pos2(body.left(), ruler.bottom()),
            pos2(ruler.left(), body.bottom()),
        );
        let grid = Rect::from_min_max(pos2(keys.right(), ruler.bottom()), body.max);
        let lane = Rect::from_min_max(pos2(grid.left(), body.bottom()), full.max);
        let lane_label =
            Rect::from_min_max(pos2(full.left(), body.bottom()), pos2(grid.left(), full.bottom()));
        if grid.width() < 20.0 || grid.height() < 20.0 {
            return;
        }
        let rows = grid.height() / ed.key_h;
        if ed.fit {
            ed.fit = false;
            let total = cx.span.max(cx.len).max(1.0);
            ed.ppb = (grid.width() / (total as f32 * 1.02)).clamp(4.0, 600.0);
            ed.x0 = 0.0;
            let p = tab.session.pattern(cx.pid);
            let center = match p.filter(|p| !p.notes.is_empty()) {
                Some(p) => {
                    let lo = p.notes.iter().map(|n| n.pitch).min().unwrap_or(60) as f32;
                    let hi = p.notes.iter().map(|n| n.pitch).max().unwrap_or(60) as f32;
                    (lo + hi) / 2.0
                }
                None if cx.drums => 44.0,
                None => 62.0,
            };
            ed.top = (center + rows / 2.0).clamp(rows, 128.0);
        }
        ed.top = ed.top.clamp(rows.min(128.0), 128.0);

        let id = egui::Id::unique("piano").with(uid);
        let g = ui.interact(grid, id.with("grid"), Sense::click_and_drag());
        g.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr("Piyano rulosu")));
        let kr = ui.interact(keys, id.with("keys"), Sense::click_and_drag());
        let rr = ui.interact(ruler, id.with("ruler"), Sense::click_and_drag());
        let lr = ui.interact(lane, id.with("lane"), Sense::click_and_drag());

        // --- Tekerlek ---
        let hover = ui.input(|i| i.pointer.hover_pos());
        if hover.is_some_and(|p| full.contains(p)) {
            let (scroll, zoom, mods) =
                ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers));
            let mx = hover.map(|p| p.x - grid.left()).unwrap_or(0.0);
            let zoom_x = |ed: &mut Editor, f: f32| {
                let b = ed.x0 + (mx / ed.ppb) as f64;
                ed.ppb = (ed.ppb * f).clamp(4.0, 600.0);
                ed.x0 = b - (mx / ed.ppb) as f64;
            };
            if (zoom - 1.0).abs() > 1e-4 {
                zoom_x(ed, zoom);
            } else if (mods.ctrl || mods.command) && mods.shift {
                ed.key_h = (ed.key_h * (scroll.y * 0.004).exp()).clamp(6.0, 36.0);
            } else if mods.ctrl || mods.command {
                if scroll.y != 0.0 {
                    zoom_x(ed, (scroll.y * 0.004).exp());
                }
            } else if mods.shift {
                ed.x0 -= ((scroll.y + scroll.x) / ed.ppb) as f64;
            } else {
                ed.top += scroll.y / ed.key_h;
                if scroll.x != 0.0 {
                    ed.x0 -= (scroll.x / ed.ppb) as f64;
                }
            }
            ed.x0 = ed.x0.max(-1.0);
            ed.top = ed.top.clamp(rows.min(128.0), 128.0);
        }

        let (ppb, x0, top, key_h) = (ed.ppb, ed.x0, ed.top, ed.key_h);
        let bx = |b: f64| grid.left() + ((b - x0) as f32) * ppb;
        let b_at = |x: f32| x0 + ((x - grid.left()) / ppb) as f64;
        let row_top = |p: u8| grid.top() + (top - p as f32 - 1.0) * key_h;
        let pitch_at = |y: f32| (top - (y - grid.top()) / key_h).floor().clamp(0.0, 127.0) as i32;
        let mods = ui.input(|i| i.modifiers);
        let snapping = snap_on && !mods.shift;
        let grid_b = ed.grid;
        let snap_floor = |b: f64| if snapping { (b / grid_b).floor() * grid_b } else { b };
        let snap_round = |b: f64| if snapping { (b / grid_b).round() * grid_b } else { b };
        let tol = (EDGE / ppb) as f64;
        let pointer = ui.input(|i| i.pointer.interact_pos());

        // Notayı bul: (desen sırası, sona yakın mı)
        let note_at = |tab: &DawTab, b: f64, pitch: i32| -> Option<(usize, bool)> {
            let p = tab.session.pattern(cx.pid)?;
            for (i, n) in p.notes.iter().enumerate().rev() {
                if n.pitch as i32 != pitch {
                    continue;
                }
                for x in cx.instances(n) {
                    if b >= x - 1e-9 && b <= x + n.len {
                        let near_end = x + n.len - b <= tol && n.len > tol * 1.5;
                        return Some((i, near_end));
                    }
                }
            }
            None
        };
        // İmleç
        if let Some(h) = hover.filter(|p| grid.contains(*p))
            && matches!(ed.drag, PDrag::None)
        {
            let icon = match (ed.tool, note_at(tab, b_at(h.x), pitch_at(h.y))) {
                (Tool::Erase, _) => egui::CursorIcon::NotAllowed,
                (Tool::Split, Some(_)) => egui::CursorIcon::Text,
                (_, Some((_, true))) => egui::CursorIcon::ResizeHorizontal,
                (Tool::Draw | Tool::Select, Some(_)) => egui::CursorIcon::Grab,
                (Tool::Draw, None) => egui::CursorIcon::Crosshair,
                _ => egui::CursorIcon::Default,
            };
            ui.ctx().set_cursor_icon(icon);
        }

        // --- Izgara etkileşimi ---
        if g.drag_started() {
            let o = ui.input(|i| i.pointer.press_origin()).unwrap_or(grid.center());
            let (b, pitch) = (b_at(o.x), pitch_at(o.y));
            let hit = note_at(tab, b, pitch);
            ed.drag = match (ed.tool, hit) {
                (Tool::Erase, _) => PDrag::Erase,
                (Tool::Split, _) => PDrag::None,
                (_, Some((i, near_end))) => {
                    if !ed.sel.contains(&i) {
                        if !mods.shift && !mods.ctrl {
                            ed.sel.clear();
                        }
                        ed.sel.push(i);
                    }
                    let mut idx = ed.sel.clone();
                    let (orig, first): (Vec<Note>, Option<Note>) = {
                        let p = tab.session.pattern(cx.pid);
                        (
                            idx.iter()
                                .filter_map(|k| p.and_then(|p| p.notes.get(*k)).copied())
                                .collect(),
                            p.and_then(|p| p.notes.get(i)).copied(),
                        )
                    };
                    if mods.alt && !near_end {
                        // Alt+sürükle: kopyaları taşı
                        let copies = orig.clone();
                        let mut n0 = 0;
                        tab.edit("Notaları çoğalt", 0x9a0c, |s| {
                            if let Some(p) = s.pattern_mut(cx.pid) {
                                n0 = p.notes.len();
                                p.notes.extend(copies);
                            }
                        });
                        idx = (n0..n0 + orig.len()).collect();
                        ed.sel = idx.clone();
                    }
                    if let Some(n) = first {
                        acts.push(EAct::Preview(Some((n.pitch, n.vel))));
                    }
                    if near_end {
                        PDrag::Resize { idx, orig, beat: b }
                    } else {
                        PDrag::Move { idx, orig, beat: b, key: pitch }
                    }
                }
                (Tool::Draw, None) => {
                    let at = snap_floor(b).max(0.0);
                    let pitches = chord_pitches(pitch as u8, ed.chord);
                    let pb = cx.in_pattern(at);
                    let (len, vel) = (ed.len, ed.vel);
                    let mut n0 = 0;
                    tab.edit("Nota ekle", 0x9a0a, |s| {
                        if let Some(p) = s.pattern_mut(cx.pid) {
                            n0 = p.notes.len();
                            for k in &pitches {
                                p.notes.push(Note { pitch: *k, vel, beat: pb, len });
                            }
                        }
                    });
                    let idx: Vec<usize> = (n0..n0 + pitches.len()).collect();
                    let orig =
                        pitches.iter().map(|k| Note { pitch: *k, vel, beat: pb, len }).collect();
                    ed.sel = idx.clone();
                    acts.push(EAct::Preview(Some((pitch as u8, vel))));
                    PDrag::Resize { idx, orig, beat: at + len }
                }
                (Tool::Select, None) => {
                    if !mods.shift && !mods.ctrl {
                        ed.sel.clear();
                    }
                    PDrag::Box { from: o }
                }
            };
        }
        if let Some(p) = pointer.filter(|_| g.dragged()) {
            let (b, pitch) = (b_at(p.x), pitch_at(p.y));
            match ed.drag.clone() {
                PDrag::Move { idx, orig, beat, key } => {
                    let lead = orig.iter().map(|n| n.beat).fold(f64::INFINITY, f64::min);
                    let lead = if lead.is_finite() { lead } else { 0.0 };
                    let db = (snap_round(lead + b - beat) - lead).max(-lead);
                    let lo = orig.iter().map(|n| n.pitch as i32).min().unwrap_or(0);
                    let hi = orig.iter().map(|n| n.pitch as i32).max().unwrap_or(0);
                    let dk = (pitch - key).clamp(-lo, 127 - hi);
                    tab.edit("Notaları taşı", 0x9a10, |s| {
                        if let Some(pt) = s.pattern_mut(cx.pid) {
                            for (k, i) in idx.iter().enumerate() {
                                if let (Some(n), Some(o)) = (pt.notes.get_mut(*i), orig.get(k)) {
                                    n.beat = o.beat + db;
                                    n.pitch = (o.pitch as i32 + dk) as u8;
                                }
                            }
                        }
                    });
                    if let Some(first) = orig.first() {
                        let now = (first.pitch as i32 + dk) as u8;
                        if ed.preview != Some(now) {
                            acts.push(EAct::Preview(Some((now, first.vel))));
                        }
                    }
                }
                PDrag::Resize { idx, orig, beat } => {
                    let min = if snapping { grid_b } else { 1.0 / 64.0 };
                    tab.edit("Nota uzunluğu", 0x9a11, |s| {
                        if let Some(pt) = s.pattern_mut(cx.pid) {
                            for (k, i) in idx.iter().enumerate() {
                                if let (Some(n), Some(o)) = (pt.notes.get_mut(*i), orig.get(k)) {
                                    let end = o.beat + o.len + (b - beat);
                                    let end = snap_round(end - cx.off) + cx.off;
                                    n.len = (end - o.beat).max(min);
                                }
                            }
                        }
                    });
                    if let Some(n) = orig.first() {
                        let l = tab
                            .session
                            .pattern(cx.pid)
                            .and_then(|p| idx.first().and_then(|i| p.notes.get(*i)))
                            .map(|x| x.len)
                            .unwrap_or(n.len);
                        ed.len = l;
                    }
                }
                PDrag::Erase => {
                    if let Some((i, _)) = note_at(tab, b, pitch) {
                        tab.edit("Notaları sil", 0x9a12, |s| {
                            if let Some(pt) = s.pattern_mut(cx.pid)
                                && i < pt.notes.len()
                            {
                                pt.notes.remove(i);
                            }
                        });
                        ed.sel.clear();
                    }
                }
                PDrag::Box { .. } => {}
                _ => {}
            }
            // Kenarda kendiliğinden kaydır
            if p.x > grid.right() - 16.0 {
                ed.x0 += (8.0 / ppb) as f64;
                ui.ctx().request_repaint();
            } else if p.x < grid.left() + 16.0 && ed.x0 > 0.0 {
                ed.x0 = (ed.x0 - (8.0 / ppb) as f64).max(0.0);
                ui.ctx().request_repaint();
            }
        }
        if g.drag_stopped() {
            if let PDrag::Box { from } = ed.drag
                && let Some(p) = pointer
            {
                let r = Rect::from_two_pos(from, p);
                if let Some(pt) = tab.session.pattern(cx.pid) {
                    for (i, n) in pt.notes.iter().enumerate() {
                        let y = row_top(n.pitch);
                        let hit = cx.instances(n).iter().any(|x| {
                            Rect::from_min_max(pos2(bx(*x), y), pos2(bx(x + n.len), y + key_h))
                                .intersects(r)
                        });
                        if hit && !ed.sel.contains(&i) {
                            ed.sel.push(i);
                        }
                    }
                }
            }
            if !matches!(ed.drag, PDrag::Box { .. } | PDrag::None) {
                let clip = ed.clip;
                let mut sel = std::mem::take(&mut ed.sel);
                tab.edit("Notaları taşı", 0x9a10, |s| finish(s, clip, &mut sel));
                ed.sel = sel;
                tab.history.seal();
            }
            ed.drag = PDrag::None;
            acts.push(EAct::Preview(None));
        }
        if g.clicked()
            && let Some(p) = pointer
        {
            let (b, pitch) = (b_at(p.x), pitch_at(p.y));
            match (ed.tool, note_at(tab, b, pitch)) {
                (Tool::Erase, Some((i, _))) => {
                    tab.edit_once("Notaları sil", |s| {
                        if let Some(pt) = s.pattern_mut(cx.pid)
                            && i < pt.notes.len()
                        {
                            pt.notes.remove(i);
                        }
                    });
                    ed.sel.clear();
                }
                (Tool::Split, Some((i, _))) => {
                    let at = snap_round(b);
                    let pb = cx.in_pattern(at);
                    let clip = ed.clip;
                    let mut sel = Vec::new();
                    tab.edit_once("Notaları böl", |s| {
                        if let Some(pt) = s.pattern_mut(cx.pid)
                            && let Some(n) = pt.notes.get(i).copied()
                            && pb > n.beat + 1e-6
                            && pb < n.end() - 1e-6
                        {
                            pt.notes[i].len = pb - n.beat;
                            pt.notes.push(Note { beat: pb, len: n.end() - pb, ..n });
                        }
                        finish(s, clip, &mut sel);
                    });
                    ed.sel.clear();
                }
                (Tool::Draw | Tool::Select, Some((i, _))) => {
                    if mods.shift || mods.ctrl {
                        if let Some(k) = ed.sel.iter().position(|x| *x == i) {
                            ed.sel.remove(k);
                        } else {
                            ed.sel.push(i);
                        }
                    } else {
                        ed.sel = vec![i];
                    }
                    if let Some(n) = tab.session.pattern(cx.pid).and_then(|p| p.notes.get(i)) {
                        acts.push(EAct::Preview(Some((n.pitch, n.vel))));
                        ed.len = n.len;
                        ed.vel = n.vel;
                    }
                }
                (Tool::Draw, None) => {
                    let at = snap_floor(b).max(0.0);
                    let pitches = chord_pitches(pitch as u8, ed.chord);
                    let pb = cx.in_pattern(at);
                    let (len, vel, clip) = (ed.len, ed.vel, ed.clip);
                    let mut sel = Vec::new();
                    tab.edit_once("Nota ekle", |s| {
                        if let Some(p) = s.pattern_mut(cx.pid) {
                            let n0 = p.notes.len();
                            for k in &pitches {
                                p.notes.push(Note { pitch: *k, vel, beat: pb, len });
                            }
                            sel = (n0..p.notes.len()).collect();
                        }
                        finish(s, clip, &mut sel);
                    });
                    ed.sel = sel;
                    acts.push(EAct::Preview(Some((pitch as u8, vel))));
                }
                _ => ed.sel.clear(),
            }
        }
        if g.secondary_clicked()
            && let Some(p) = pointer
            && let Some((i, _)) = note_at(tab, b_at(p.x), pitch_at(p.y))
        {
            // Sağ tık: notayı sil
            tab.edit_once("Notaları sil", |s| {
                if let Some(pt) = s.pattern_mut(cx.pid)
                    && i < pt.notes.len()
                {
                    pt.notes.remove(i);
                }
            });
            ed.sel.clear();
        }
        // Klavye: basılı tuş çalar
        if (kr.is_pointer_button_down_on() || kr.drag_started())
            && let Some(p) = pointer
        {
            let k = pitch_at(p.y) as u8;
            if ed.preview != Some(k) {
                acts.push(EAct::Preview(Some((k, ed.vel))));
            }
        }
        // Cetvel: çalma başı
        if (rr.clicked() || rr.dragged())
            && let Some(p) = pointer
        {
            let b = cx.b0 + snap_floor(b_at(p.x)).max(0.0);
            let s = &tab.session;
            acts.push(EAct::Locate(s.tempo.samples_at_beat(b, s.sample_rate)));
        }

        // --- Hız / CC şeridi ---
        let lane_value =
            |y: f32| ((lane.bottom() - 4.0 - y) / (lane.height() - 8.0)).clamp(0.0, 1.0);
        if lr.drag_started() || lr.clicked() {
            let o = ui
                .input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()))
                .unwrap_or(lane.center());
            match ed.lane {
                Lane::Velocity => {
                    // En yakın nota başı
                    let b = b_at(o.x);
                    let mut best: Option<(usize, f64)> = None;
                    if let Some(pt) = tab.session.pattern(cx.pid) {
                        for (i, n) in pt.notes.iter().enumerate() {
                            for x in cx.instances(n) {
                                let d = (x - b).abs();
                                let pref = if ed.sel.contains(&i) { 0.0 } else { 1e-6 };
                                if d <= tol * 1.5 && best.is_none_or(|bb| d + pref < bb.1) {
                                    best = Some((i, d + pref));
                                }
                            }
                        }
                    }
                    if let Some((i, _)) = best {
                        let idx = if ed.sel.contains(&i) { ed.sel.clone() } else { vec![i] };
                        ed.drag = PDrag::Vel { idx };
                    }
                }
                Lane::Cc(_) => ed.drag = PDrag::Cc,
            }
        }
        if let Some(p) = pointer.filter(|_| lr.dragged() || lr.clicked()) {
            let v = lane_value(p.y);
            match (ed.drag.clone(), ed.lane) {
                (PDrag::Vel { idx }, _) => {
                    let vel = (1.0 + v * 126.0).round() as u8;
                    tab.edit("Notaları düzenle", 0x9a20, |s| {
                        if let Some(pt) = s.pattern_mut(cx.pid) {
                            for i in &idx {
                                if let Some(n) = pt.notes.get_mut(*i) {
                                    n.vel = vel;
                                }
                            }
                        }
                    });
                    ed.vel = vel;
                }
                (PDrag::Cc, Lane::Cc(cc)) => {
                    let b = snap_floor(b_at(p.x)).max(0.0);
                    let pb = cx.in_pattern(b);
                    let value = (v * 127.0).round() as u8;
                    let half = (grid_b / 2.0).max(1e-3);
                    tab.edit("CC", 0x9a21, |s| {
                        if let Some(pt) = s.pattern_mut(cx.pid) {
                            pt.cc.retain(|x| x.cc != cc || (x.beat - pb).abs() >= half);
                            pt.cc.push(CcPoint { cc, beat: pb, value });
                            pt.cc.sort_by(|a, b| a.beat.total_cmp(&b.beat));
                        }
                    });
                }
                _ => {}
            }
        }
        if lr.drag_stopped() || lr.clicked() {
            ed.drag = PDrag::None;
            tab.history.seal();
        }
        if lr.secondary_clicked()
            && let Lane::Cc(cc) = ed.lane
            && let Some(p) = pointer
        {
            let b = b_at(p.x);
            tab.edit_once("CC", |s| {
                if let Some(pt) = s.pattern_mut(cx.pid)
                    && let Some(k) = pt
                        .cc
                        .iter()
                        .position(|x| x.cc == cc && ((x.beat - cx.off) - b).abs() <= tol * 1.5)
                {
                    pt.cc.remove(k);
                }
            });
        }

        // ===================== Çizim =====================
        let s = &tab.session;
        let Some(pt) = s.pattern(cx.pid) else { return };
        let painter = ui.painter_at(full);
        let gp = painter.with_clip_rect(grid);
        painter.rect_filled(full, 0.0, theme::bg_0());
        // Satırlar: siyah tuşlar ve ton dışı perdeler koyu
        let scale = s.key.as_ref().and_then(|(k, sc)| midi::scale(sc).map(|st| (*k, st)));
        let p_hi = top.ceil().min(128.0) as i32;
        let p_lo = (top - rows).floor().max(0.0) as i32;
        for pi in p_lo..p_hi {
            let p = pi as u8;
            let y = row_top(p);
            let r = Rect::from_min_max(pos2(grid.left(), y), pos2(grid.right(), y + key_h));
            let dark = match scale {
                Some((k, st)) => !midi::in_scale(p, k, st),
                None => is_black(p),
            };
            let fill = if dark { theme::bg_0() } else { theme::bg_1() };
            gp.rect_filled(r, 0.0, fill);
            if scale.is_some_and(|(k, _)| p % 12 == k) {
                gp.rect_filled(r, 0.0, theme::accent().gamma_multiply(0.06));
            }
            if p % 12 == 0 {
                gp.line_segment(
                    [pos2(grid.left(), y + key_h), pos2(grid.right(), y + key_h)],
                    Stroke::new(1.0, theme::border()),
                );
            }
        }
        // Dikey çizgiler: ölçü, vuruş, ızgara
        let vis_end = b_at(grid.right());
        if grid_b as f32 * ppb >= 5.0 {
            let mut b = (x0 / grid_b).floor() * grid_b;
            while b <= vis_end {
                let x = bx(b);
                gp.line_segment(
                    [pos2(x, grid.top()), pos2(x, grid.bottom())],
                    Stroke::new(1.0, theme::border_subtle().gamma_multiply(0.4)),
                );
                b += grid_b;
            }
        }
        let mut b = x0.floor();
        while b <= vis_end {
            let x = bx(b);
            gp.line_segment(
                [pos2(x, grid.top()), pos2(x, grid.bottom())],
                Stroke::new(1.0, theme::border_subtle()),
            );
            b += 1.0;
        }
        let rp = painter.with_clip_rect(ruler);
        rp.rect_filled(ruler, 0.0, theme::bg_1());
        for (bar, beat, _) in s.tempo.bars(cx.b0 + vis_end + 1.0) {
            let rel = beat - cx.b0;
            if rel < x0 - 8.0 {
                continue;
            }
            let x = bx(rel);
            gp.line_segment(
                [pos2(x, grid.top()), pos2(x, grid.bottom())],
                Stroke::new(1.0, theme::border()),
            );
            rp.text(
                pos2(x + 3.0, ruler.center().y),
                egui::Align2::LEFT_CENTER,
                bar.to_string(),
                egui::FontId::proportional(theme::SIZE_CAPTION),
                theme::text_dim(),
            );
        }
        // Klip dışı alan ve döngü sınırları
        let x_end = bx(cx.span);
        if x_end < grid.right() {
            gp.rect_filled(
                Rect::from_min_max(pos2(x_end, grid.top()), grid.max),
                0.0,
                Color32::from_black_alpha(90),
            );
        }
        let x_start = bx(0.0);
        if x_start > grid.left() {
            gp.rect_filled(
                Rect::from_min_max(grid.min, pos2(x_start, grid.bottom())),
                0.0,
                Color32::from_black_alpha(90),
            );
        }
        if cx.looping() {
            let mut k = 1.0;
            while k * cx.len - cx.off < cx.span {
                let x = bx(k * cx.len - cx.off);
                gp.line_segment(
                    [pos2(x, grid.top()), pos2(x, grid.bottom())],
                    Stroke::new(1.5, theme::accent().gamma_multiply(0.5)),
                );
                rp.text(
                    pos2(x - 2.0, ruler.center().y),
                    egui::Align2::RIGHT_CENTER,
                    icons::LOOP,
                    egui::FontId::proportional(theme::SIZE_CAPTION),
                    theme::accent(),
                );
                k += 1.0;
            }
        }
        // Hayalet notalar
        if ed.ghosts {
            for t in &s.tracks {
                for c in &t.clips {
                    if c.id == ed.clip || !c.plays() {
                        continue;
                    }
                    let Some(gp2) = c.pattern.and_then(|id| s.pattern(id)) else { continue };
                    let (c0, c1) = s.clip_beats(c);
                    if c1 < cx.b0 + x0 || c0 > cx.b0 + vis_end {
                        continue;
                    }
                    regina_seq::graph::clip_notes(
                        s,
                        c,
                        gp2,
                        &mut |a, b, pitch, _| {
                            let y = row_top(pitch);
                            let r = Rect::from_min_max(
                                pos2(bx(a - cx.b0), y + 2.0),
                                pos2(bx(b - cx.b0), y + key_h - 2.0),
                            );
                            gp.rect_stroke(
                                r,
                                2.0,
                                Stroke::new(1.0, theme::text_faint().gamma_multiply(0.7)),
                                egui::StrokeKind::Inside,
                            );
                        },
                        &mut |_, _, _| {},
                    );
                }
            }
        }
        // Notalar
        let col = super::arrange::track_color(&s.tracks[cx.ti]);
        for (i, n) in pt.notes.iter().enumerate() {
            let y = row_top(n.pitch);
            if y > grid.bottom() || y + key_h < grid.top() {
                continue;
            }
            let selected = ed.sel.contains(&i);
            let a = 0.45 + 0.55 * n.vel as f32 / 127.0;
            for x in cx.instances(n) {
                let x0p = bx(x);
                let x1p = bx(x + n.len).max(x0p + 3.0);
                if x1p < grid.left() || x0p > grid.right() {
                    continue;
                }
                let plays = x >= -1e-9 && x < cx.span && (cx.len <= 0.0 || n.beat < cx.len);
                let r = Rect::from_min_max(pos2(x0p, y + 1.0), pos2(x1p, y + key_h - 1.0));
                let fill = if plays { col.gamma_multiply(a) } else { col.gamma_multiply(a * 0.35) };
                gp.rect_filled(r, 2.0, fill);
                let stroke = if selected {
                    Stroke::new(1.5, theme::accent())
                } else {
                    Stroke::new(1.0, Color32::from_black_alpha(120))
                };
                gp.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Inside);
                if r.width() > 28.0 && key_h >= 12.0 {
                    gp.with_clip_rect(r.intersect(grid)).text(
                        r.left_center() + vec2(3.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        midi::pitch_name(n.pitch),
                        egui::FontId::proportional((key_h - 4.0).min(theme::SIZE_CAPTION)),
                        theme::CLIP_HEADER_TEXT,
                    );
                }
            }
        }
        // Çerçeve seçimi
        if let PDrag::Box { from } = ed.drag
            && let Some(p) = pointer
        {
            let r = Rect::from_two_pos(from, p);
            gp.rect_filled(r, 0.0, theme::accent().gamma_multiply(0.12));
            gp.rect_stroke(r, 0.0, Stroke::new(1.0, theme::accent()), egui::StrokeKind::Inside);
        }
        // Çalma başı
        let ph = s.tempo.beat_at_samples(play_pos, s.sample_rate) - cx.b0;
        let xph = bx(ph);
        if (playing || ph >= 0.0) && xph >= grid.left() && xph <= grid.right() {
            painter.line_segment(
                [pos2(xph, ruler.top()), pos2(xph, grid.bottom())],
                Stroke::new(1.5, theme::playhead()),
            );
        }
        // Klavye
        let kp = painter.with_clip_rect(keys);
        for pi in p_lo..p_hi {
            let p = pi as u8;
            let y = row_top(p);
            let r = Rect::from_min_max(pos2(keys.left(), y), pos2(keys.right(), y + key_h));
            let black = is_black(p);
            let on = ed.preview == Some(p);
            let fill = if on {
                theme::accent()
            } else if black {
                Color32::from_gray(38)
            } else {
                Color32::from_gray(222)
            };
            let w = if black && !cx.drums { r.width() * 0.62 } else { r.width() };
            kp.rect_filled(Rect::from_min_size(r.min, vec2(w, r.height())), 0.0, fill);
            kp.line_segment(
                [r.left_bottom(), r.right_bottom()],
                Stroke::new(1.0, Color32::from_gray(150)),
            );
            let label = if cx.drums {
                drum_voice(p).map(|_| key_label(p, true))
            } else {
                (p % 12 == 0).then(|| midi::pitch_name(p))
            };
            if let Some(l) = label.filter(|_| key_h >= 9.0) {
                kp.text(
                    pos2(r.right() - 3.0, r.center().y),
                    egui::Align2::RIGHT_CENTER,
                    l,
                    egui::FontId::proportional((key_h - 3.0).min(theme::SIZE_CAPTION)),
                    if black && !cx.drums {
                        Color32::from_gray(200)
                    } else {
                        Color32::from_gray(60)
                    },
                );
            }
        }
        painter.rect_filled(
            Rect::from_min_max(pos2(full.left(), full.top()), pos2(keys.right(), ruler.bottom())),
            0.0,
            theme::bg_1(),
        );
        painter.line_segment(
            [keys.right_top(), keys.right_bottom()],
            Stroke::new(1.0, theme::border()),
        );

        // Şerit
        painter.rect_filled(lane, 0.0, theme::bg_1());
        painter.rect_filled(lane_label, 0.0, theme::bg_1());
        painter.line_segment(
            [lane_label.left_top(), lane.right_top()],
            Stroke::new(1.0, theme::border()),
        );
        let lp = painter.with_clip_rect(lane);
        let vy = |v: f32| lane.bottom() - 4.0 - v * (lane.height() - 8.0);
        match ed.lane {
            Lane::Velocity => {
                painter.text(
                    lane_label.center(),
                    egui::Align2::CENTER_CENTER,
                    tr("Hız"),
                    egui::FontId::proportional(theme::SIZE_SMALL),
                    theme::text_dim(),
                );
                for (i, n) in pt.notes.iter().enumerate() {
                    let c = if ed.sel.contains(&i) { theme::accent() } else { col };
                    for x in cx.instances(n) {
                        let xp = bx(x);
                        if xp < lane.left() - 4.0 || xp > lane.right() + 4.0 {
                            continue;
                        }
                        let y = vy(n.vel as f32 / 127.0);
                        lp.line_segment(
                            [pos2(xp, lane.bottom()), pos2(xp, y)],
                            Stroke::new(2.0, c),
                        );
                        lp.circle_filled(pos2(xp, y), 3.0, c);
                    }
                }
            }
            Lane::Cc(cc) => {
                let name = CCS.iter().find(|x| x.0 == cc).map(|x| tr(x.1)).unwrap_or("CC");
                painter.text(
                    lane_label.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("CC {cc}\n{name}"),
                    egui::FontId::proportional(theme::SIZE_CAPTION),
                    theme::text_dim(),
                );
                let pts: Vec<&CcPoint> = pt.cc.iter().filter(|x| x.cc == cc).collect();
                let reps = if cx.looping() { (cx.span / cx.len).ceil() as i64 + 1 } else { 1 };
                for k in 0..reps {
                    let base = k as f64 * cx.len - cx.off;
                    let mut prev: Option<Pos2> = None;
                    for x in &pts {
                        let p = pos2(bx(base + x.beat), vy(x.value as f32 / 127.0));
                        if let Some(q) = prev {
                            lp.line_segment([q, pos2(p.x, q.y)], Stroke::new(1.5, col));
                            lp.line_segment([pos2(p.x, q.y), p], Stroke::new(1.5, col));
                        }
                        lp.circle_filled(p, 3.0, if k == 0 { theme::accent() } else { col });
                        prev = Some(p);
                    }
                }
                if pts.is_empty() {
                    lp.text(
                        lane.center(),
                        egui::Align2::CENTER_CENTER,
                        tr("Tıklayarak ya da sürükleyerek CC noktası çizin; sağ tık siler"),
                        egui::FontId::proportional(theme::SIZE_SMALL),
                        theme::text_faint(),
                    );
                }
            }
        }
        if pt.notes.is_empty() && !matches!(ed.drag, PDrag::Box { .. }) {
            gp.text(
                grid.center(),
                egui::Align2::CENTER_CENTER,
                tr("Kalem aracıyla tıklayarak nota çizin · sağ tık siler · Alt+sürükle çoğaltır"),
                egui::FontId::proportional(theme::SIZE_BODY),
                theme::text_faint(),
            );
        }
    }

    /// Adım sıralayıcı (davul kanalları): satır başına bir davul sesi, sütun başına on altılık.
    fn step_view(
        &mut self,
        ui: &mut Ui,
        ed: &mut Editor,
        cx: &Cx,
        full: Rect,
        acts: &mut Vec<EAct>,
    ) {
        let play_pos = self.daw.playhead();
        let playing = self.daw.is_playing();
        let Some(tab) = self.daw.tab_mut() else { return };
        let uid = tab.uid;
        ui.allocate_rect(full, Sense::hover());
        let Some(pt) = tab.session.pattern(cx.pid) else { return };
        let len = if pt.length > 0.0 { pt.length } else { cx.span };
        let n_steps = ((len / STEP).round() as usize).clamp(1, 256);
        let rows = DRUM_VOICES.len();
        let cells = Rect::from_min_max(
            pos2(full.left() + STEP_LABEL_W, full.top()),
            pos2(full.right(), (full.top() + rows as f32 * STEP_H).min(full.bottom())),
        );
        let labels = Rect::from_min_max(full.min, pos2(cells.left(), cells.bottom()));
        let cw = ((cells.width() / n_steps as f32).floor()).clamp(12.0, 44.0);
        let id = egui::Id::unique("steps").with(uid);
        let resp = ui.interact(cells, id.with("cells"), Sense::click_and_drag());
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr("Adım sıralayıcı"))
        });
        let lr = ui.interact(labels, id.with("labels"), Sense::click());
        // Yatay kaydırma
        let total_w = cw * n_steps as f32;
        if ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| full.contains(p)) {
            let d = ui.input(|i| {
                i.smooth_scroll_delta.x
                    + if i.modifiers.shift { i.smooth_scroll_delta.y } else { 0.0 }
            });
            ed.x0 -= (d / cw) as f64;
        }
        let max_x0 = ((total_w - cells.width()) / cw).max(0.0) as f64;
        ed.x0 = ed.x0.clamp(0.0, max_x0);
        let sx = ed.x0 as f32 * cw;
        let cell_at = |p: Pos2| -> Option<(usize, usize)> {
            let r = ((p.y - cells.top()) / STEP_H).floor();
            let k = ((p.x - cells.left() + sx) / cw).floor();
            (r >= 0.0 && k >= 0.0 && (r as usize) < rows && (k as usize) < n_steps)
                .then_some((r as usize, k as usize))
        };
        let on_at = |pt: &regina_seq::model::Pattern, r: usize, k: usize| -> Option<usize> {
            let keys = DRUM_VOICES[r].2;
            let (a, b) = (k as f64 * STEP - 1e-6, (k + 1) as f64 * STEP - 1e-6);
            pt.notes.iter().position(|n| keys.contains(&n.pitch) && n.beat >= a && n.beat < b)
        };
        let mods = ui.input(|i| i.modifiers);
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let set_cell = |tab: &mut DawTab, r: usize, k: usize, on: bool, vel: u8| {
            tab.edit("Adım", 0x57e9, |s| {
                let Some(p) = s.pattern_mut(cx.pid) else { return };
                let keys = DRUM_VOICES[r].2;
                let (a, b) = (k as f64 * STEP - 1e-6, (k + 1) as f64 * STEP - 1e-6);
                let has =
                    p.notes.iter().any(|n| keys.contains(&n.pitch) && n.beat >= a && n.beat < b);
                if on && !has {
                    p.notes.push(Note { pitch: keys[0], vel, beat: k as f64 * STEP, len: STEP });
                } else if !on && has {
                    p.notes.retain(|n| !(keys.contains(&n.pitch) && n.beat >= a && n.beat < b));
                }
            });
        };
        let vel = if mods.shift { 127 } else { ed.vel.min(110) };
        // Bırakma karesinde basış konumu silinmiş olur: tıklamada imleç konumu kullanılır
        if (resp.drag_started() || resp.clicked())
            && let Some(o) = ui.input(|i| i.pointer.press_origin().or(i.pointer.interact_pos()))
            && let Some((r, k)) = cell_at(o)
        {
            let on = on_at(pt, r, k).is_none();
            ed.drag = PDrag::Steps { on };
            set_cell(tab, r, k, on, vel);
            if on {
                acts.push(EAct::Preview(Some((DRUM_VOICES[r].2[0], vel))));
            }
        }
        if let (PDrag::Steps { on }, Some(p)) =
            (ed.drag.clone(), pointer.filter(|_| resp.dragged()))
            && let Some((r, k)) = cell_at(p)
        {
            set_cell(tab, r, k, on, vel);
        }
        if resp.drag_stopped() || resp.clicked() {
            if matches!(ed.drag, PDrag::Steps { .. }) {
                let clip = ed.clip;
                let mut sel = Vec::new();
                tab.edit("Adım", 0x57e9, |s| finish(s, clip, &mut sel));
                tab.history.seal();
            }
            ed.drag = PDrag::None;
            ed.sel.clear();
        }
        if resp.secondary_clicked()
            && let Some(p) = pointer
            && let Some((r, k)) = cell_at(p)
        {
            set_cell(tab, r, k, false, vel);
            tab.history.seal();
        }
        if lr.is_pointer_button_down_on()
            && let Some(p) = pointer
        {
            let r = ((p.y - labels.top()) / STEP_H).floor();
            if r >= 0.0 && (r as usize) < rows {
                let k = DRUM_VOICES[r as usize].2[0];
                if ed.preview != Some(k) {
                    acts.push(EAct::Preview(Some((k, 100))));
                }
            }
        }

        // ===================== Çizim =====================
        let s = &tab.session;
        let Some(pt) = s.pattern(cx.pid) else { return };
        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0.0, theme::bg_0());
        let cp = painter.with_clip_rect(cells);
        let col = super::arrange::track_color(&s.tracks[cx.ti]);
        let ph = s.tempo.beat_at_samples(play_pos, s.sample_rate) - cx.b0;
        let ph_step = (playing && ph >= 0.0 && ph < cx.span)
            .then(|| ((cx.in_pattern(ph)) / STEP).floor() as usize);
        for (r, &(name, label, voice_keys)) in DRUM_VOICES.iter().enumerate() {
            let y = cells.top() + r as f32 * STEP_H;
            let lr_rect =
                Rect::from_min_max(pos2(labels.left(), y), pos2(labels.right(), y + STEP_H));
            painter.rect_filled(
                lr_rect.shrink(1.0),
                2.0,
                if ed.preview == Some(voice_keys[0]) { theme::accent_bg() } else { theme::bg_1() },
            );
            painter.text(
                lr_rect.left_center() + vec2(8.0, 0.0),
                egui::Align2::LEFT_CENTER,
                tr(label),
                egui::FontId::proportional(theme::SIZE_SMALL),
                theme::text(),
            );
            let _ = name;
            for k in 0..n_steps {
                let x = cells.left() + k as f32 * cw - sx;
                if x + cw < cells.left() || x > cells.right() {
                    continue;
                }
                let cell = Rect::from_min_size(pos2(x, y), vec2(cw, STEP_H)).shrink(2.0);
                let beat_group = (k / 4) % 2 == 0;
                let bg = if beat_group { theme::bg_2() } else { theme::bg_1() };
                cp.rect_filled(cell, 3.0, bg);
                if let Some(i) = on_at(pt, r, k) {
                    let v = pt.notes[i].vel as f32 / 127.0;
                    cp.rect_filled(cell, 3.0, col.gamma_multiply(0.35 + 0.65 * v));
                }
                if ph_step == Some(k) {
                    cp.rect_stroke(
                        cell,
                        3.0,
                        Stroke::new(1.5, theme::playhead()),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
        if cells.bottom() + 20.0 < full.bottom() {
            painter.text(
                pos2(cells.left(), cells.bottom() + 8.0),
                egui::Align2::LEFT_TOP,
                tr("Tıkla: aç / kapat · sürükle: boya · Shift: vurgulu (127) · sağ tık: sil · adı tıkla: dinle"),
                egui::FontId::proportional(theme::SIZE_SMALL),
                theme::text_faint(),
            );
        }
    }

    /// Düzenleyici kısayolları (odak düzenleyicideyken). İşlendiyse `true`.
    pub(crate) fn editor_key(&mut self, key: Key, m: Modifiers) -> bool {
        let Some(ed) = self.daw.editor.as_ref().filter(|e| e.focus) else { return false };
        let clipboard = self.daw.note_clip.clone();
        let play = self.daw.playhead();
        let clip = ed.clip;
        let steps = ed.steps;
        let grid = ed.grid;
        let sel = ed.sel.clone();
        let Some(tab) = self.daw.tab_mut() else { return false };
        let Some(cx) = context(&tab.session, clip) else { return false };
        let cmd = m.command || m.ctrl;
        // Seçili notalara işlem (seçim yoksa hepsine)
        let modify =
            |tab: &mut DawTab, label: &str, key: u64, f: &dyn Fn(&mut Note)| -> Vec<usize> {
                let mut sel = sel.clone();
                tab.edit(label, key, |s| {
                    if let Some(p) = s.pattern_mut(cx.pid) {
                        let all = sel.is_empty();
                        for (i, n) in p.notes.iter_mut().enumerate() {
                            if all || sel.contains(&i) {
                                f(n);
                            }
                        }
                        if all {
                            sel = (0..p.notes.len()).collect();
                        }
                    }
                    finish(s, clip, &mut sel);
                });
                sel
            };
        let new_sel: Option<Vec<usize>> = match key {
            Key::A if cmd => {
                let n = tab.session.pattern(cx.pid).map(|p| p.notes.len()).unwrap_or(0);
                Some((0..n).collect())
            }
            Key::C if cmd => {
                let notes: Vec<Note> = tab
                    .session
                    .pattern(cx.pid)
                    .map(|p| sel.iter().filter_map(|i| p.notes.get(*i).copied()).collect())
                    .unwrap_or_default();
                if notes.is_empty() {
                    return true;
                }
                self.daw.note_clip = notes;
                return true;
            }
            Key::V if cmd => {
                let notes = clipboard;
                if notes.is_empty() {
                    return true;
                }
                let s = &tab.session;
                let ph = s.tempo.beat_at_samples(play, s.sample_rate) - cx.b0;
                let ph = if ph >= 0.0 && ph < cx.span { (ph / grid).round() * grid } else { 0.0 };
                let lead = notes.iter().map(|n| n.beat).fold(f64::INFINITY, f64::min);
                let pb = cx.in_pattern(ph);
                let mut sel = Vec::new();
                tab.edit_once("Nota ekle", |s| {
                    if let Some(p) = s.pattern_mut(cx.pid) {
                        let n0 = p.notes.len();
                        for n in &notes {
                            p.notes.push(Note { beat: pb + n.beat - lead, ..*n });
                        }
                        sel = (n0..p.notes.len()).collect();
                    }
                    finish(s, clip, &mut sel);
                });
                Some(sel)
            }
            Key::D if cmd => {
                if sel.is_empty() {
                    return true;
                }
                let p = tab.session.pattern(cx.pid);
                let notes: Vec<Note> = p
                    .map(|p| sel.iter().filter_map(|i| p.notes.get(*i).copied()).collect())
                    .unwrap_or_default();
                let a = notes.iter().map(|n| n.beat).fold(f64::INFINITY, f64::min);
                let b = notes.iter().map(|n| n.end()).fold(f64::NEG_INFINITY, f64::max);
                let by = ((b - a) / grid).ceil().max(1.0) * grid;
                let mut sel2 = Vec::new();
                tab.edit_once("Notaları çoğalt", |s| {
                    if let Some(p) = s.pattern_mut(cx.pid) {
                        let n0 = p.notes.len();
                        for n in &notes {
                            p.notes.push(Note { beat: n.beat + by, ..*n });
                        }
                        sel2 = (n0..p.notes.len()).collect();
                    }
                    finish(s, clip, &mut sel2);
                });
                Some(sel2)
            }
            _ if cmd => return false,
            Key::Delete | Key::Backspace if !steps => {
                if sel.is_empty() {
                    return false;
                }
                let mut none = Vec::new();
                tab.edit_once("Notaları sil", |s| {
                    if let Some(p) = s.pattern_mut(cx.pid) {
                        let mut k = 0;
                        p.notes.retain(|_| {
                            let keep = !sel.contains(&k);
                            k += 1;
                            keep
                        });
                    }
                    finish(s, clip, &mut none);
                });
                Some(Vec::new())
            }
            Key::ArrowUp | Key::ArrowDown if !steps => {
                let d: i32 =
                    if key == Key::ArrowUp { 1 } else { -1 } * if m.shift { 12 } else { 1 };
                let s = modify(tab, "Notaları düzenle", 0x9a30, &|n| {
                    n.pitch = (n.pitch as i32 + d).clamp(0, 127) as u8
                });
                Some(s)
            }
            Key::ArrowLeft | Key::ArrowRight if !steps => {
                let d = if key == Key::ArrowRight { grid } else { -grid };
                let s =
                    modify(tab, "Notaları taşı", 0x9a31, &|n| n.beat = (n.beat + d).max(0.0));
                Some(s)
            }
            Key::Q if !steps => {
                let mut sel2 = sel.clone();
                tab.edit_once("Quantize", |s| {
                    if let Some(p) = s.pattern_mut(cx.pid) {
                        let all = sel2.is_empty();
                        let mut picked: Vec<Note> = p
                            .notes
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| all || sel2.contains(i))
                            .map(|(_, n)| *n)
                            .collect();
                        midi::quantize(&mut picked, grid, 1.0, 0.0, false);
                        let mut j = 0;
                        for (i, n) in p.notes.iter_mut().enumerate() {
                            if all || sel2.contains(&i) {
                                *n = picked[j];
                                j += 1;
                            }
                        }
                        if all {
                            sel2.clear();
                        }
                    }
                    finish(s, clip, &mut sel2);
                });
                Some(sel2)
            }
            Key::B if !steps => {
                if let Some(e) = self.daw.editor.as_mut() {
                    e.tool = Tool::Draw;
                }
                return true;
            }
            Key::V if !steps => {
                if let Some(e) = self.daw.editor.as_mut() {
                    e.tool = Tool::Select;
                }
                return true;
            }
            Key::E if !steps => {
                if let Some(e) = self.daw.editor.as_mut() {
                    e.tool = Tool::Erase;
                }
                return true;
            }
            Key::C if !steps => {
                if let Some(e) = self.daw.editor.as_mut() {
                    e.tool = Tool::Split;
                }
                return true;
            }
            Key::Escape if !sel.is_empty() => Some(Vec::new()),
            _ => return false,
        };
        if let (Some(e), Some(sel)) = (self.daw.editor.as_mut(), new_sel) {
            e.sel = sel;
        }
        true
    }
}

/// Düzenleyicide açık klibin kanalı (canlı MIDI hedefi için).
pub fn editor_track(s: &Session, ed: &Editor) -> Option<TrackId> {
    context(s, ed.clip).map(|c| c.track)
}

/// Klibin mini nota görünümü (düzenleme görünümünde).
pub fn draw_clip_notes(
    p: &egui::Painter,
    s: &Session,
    c: &regina_seq::Clip,
    r: Rect,
    x_of: &dyn Fn(i64) -> f32,
    col: Color32,
) {
    let Some(pt) = c.pattern.and_then(|id| s.pattern(id)) else { return };
    if pt.notes.is_empty() || r.height() < 6.0 {
        return;
    }
    let lo = pt.notes.iter().map(|n| n.pitch).min().unwrap_or(60) as f32;
    let hi = pt.notes.iter().map(|n| n.pitch).max().unwrap_or(60) as f32;
    let range = (hi - lo + 1.0).max(8.0);
    let mid = (hi + lo) / 2.0;
    let h = (r.height() / range).clamp(1.5, 6.0);
    let rate = s.sample_rate;
    let mut n = 0;
    regina_seq::graph::clip_notes(
        s,
        c,
        pt,
        &mut |a, b, pitch, _| {
            n += 1;
            if n > 4000 {
                return;
            }
            let x0 = x_of(s.tempo.samples_at_beat(a, rate));
            let x1 = x_of(s.tempo.samples_at_beat(b, rate)).max(x0 + 1.5);
            if x1 < r.left() || x0 > r.right() {
                return;
            }
            let y = r.center().y - (pitch as f32 - mid) / range * (r.height() - h);
            p.rect_filled(
                Rect::from_min_max(pos2(x0, y - h / 2.0), pos2(x1, y + h / 2.0)),
                1.0,
                col,
            );
        },
        &mut |_, _, _| {},
    );
}
