//! Enstrüman denetçisi ve desenler paneli (Faz 15).
//!
//! Enstrüman kanalının yerleşik synth / örnekleyici / davul makinesi ya da CLAP / VST3
//! enstrümanı: tür, ön ayar, parametreler (gruplu), örnek bölgeleri. Sürekli parametre
//! değişiklikleri tek geri alma adımında birleşir; tür, ön ayar ve örnekler komutla değişir.
//! MIDI klibi ve ses esnetme (warp) ayarları da buradadır.

use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::icons;
use crate::theme;
use crate::widgets;
use egui::{RichText, Ui};
use regina_seq::command::{PatternPatch, PluginRef, SeqCommand, ZoneArg};
use regina_seq::instruments::{self, DRUM_VOICES, ParamDef};
use regina_seq::midi::{self, PitchArg};
use regina_seq::model::InstrumentKind;
use regina_seq::{Clip, ClipId, Session, TrackId};

/// Denetçiden sonra yapılacak enstrüman işleri.
#[derive(Default)]
pub struct InstEdits {
    pub cmds: Vec<SeqCommand>,
    /// Sürekli parametre değişikliği: (kanal, anahtar, değer).
    pub live: Option<(TrackId, String, f32)>,
    /// Örnek bölgesini kaldır: (kanal, sıra).
    pub remove_zone: Option<(TrackId, usize)>,
    /// Düzenleyicide aç.
    pub open: Option<ClipId>,
    /// Eklentileri tara.
    pub scan: bool,
}

fn set_inst(track: &str) -> SeqCommand {
    SeqCommand::SetInstrument {
        track: track.to_string(),
        kind: None,
        preset: None,
        params: Default::default(),
        plugin: None,
        samples: Vec::new(),
        clear_samples: false,
    }
}

fn zone(path: &std::path::Path, key: Option<u8>, one_shot: bool) -> ZoneArg {
    ZoneArg {
        path: path.display().to_string(),
        key: key.map(PitchArg::Num),
        root: None,
        lo: None,
        hi: None,
        one_shot,
        looped: false,
        gain_db: 0.0,
    }
}

/// Ses dosyası seçimi (birden çok).
fn pick_samples(title: &str) -> Vec<std::path::PathBuf> {
    let mut dlg = crate::fsdialog::FileDialog::new().set_title(title);
    for (name, exts) in crate::wave_ws::open_filters() {
        dlg = dlg.add_filter(name, &exts);
    }
    dlg.pick_files().unwrap_or_default()
}

/// Bir parametrenin denetimi; değiştiyse yeni değer.
fn param_ui(ui: &mut Ui, d: &ParamDef, v: f32, salt: (TrackId, &'static str)) -> Option<f32> {
    let mut x = v;
    let mut out = None;
    widgets::row(ui, tr(d.label), |ui| {
        if !d.choices.is_empty() {
            let cur = d.choices.get(x.round().max(0.0) as usize).copied().unwrap_or("?");
            egui::ComboBox::from_id_salt(("inst-choice", salt.0, salt.1))
                .width(120.0)
                .selected_text(tr(cur))
                .show_ui(ui, |ui| {
                    for (i, c) in d.choices.iter().enumerate() {
                        if ui.selectable_label(x.round() as usize == i, tr(c)).clicked() {
                            out = Some(i as f32);
                        }
                    }
                });
        } else if d.stepped {
            let mut n = x.round() as i32;
            if ui
                .add(
                    egui::DragValue::new(&mut n).range(d.min as i32..=d.max as i32).suffix(
                        if d.unit.is_empty() { String::new() } else { format!(" {}", d.unit) },
                    ),
                )
                .changed()
            {
                out = Some(n as f32);
            }
        } else {
            let log = d.min > 0.0 && d.max / d.min >= 100.0;
            let r = ui.add(
                egui::Slider::new(&mut x, d.min..=d.max)
                    .logarithmic(log)
                    .suffix(if d.unit.is_empty() { String::new() } else { format!(" {}", d.unit) })
                    .max_decimals(if d.max - d.min > 50.0 { 0 } else { 2 }),
            );
            if r.changed() {
                out = Some(d.clamp(x));
            }
            if r.double_clicked() {
                out = Some(d.default);
            }
        }
    });
    out
}

impl ReginaApp {
    /// Enstrüman kanalının denetçi bölümü.
    pub(crate) fn instrument_section(
        &mut self,
        ui: &mut Ui,
        s: &Session,
        ti: usize,
        ed: &mut InstEdits,
    ) {
        let t = &s.tracks[ti];
        let Some(inst) = &t.instrument else { return };
        let id = t.id.to_string();
        let tid = t.id;
        let plugins: Option<Vec<regina_audio::clap::PluginInfo>> =
            self.daw.plugins.as_ref().map(|v| {
                v.iter().filter(|p| regina_seq::plugins::is_instrument(p)).cloned().collect()
            });
        widgets::section(ui, &format!("{} {}", icons::PIANO, tr("Enstrüman")), true, |ui| {
            // Tür
            widgets::row(ui, tr("Tür"), |ui| {
                egui::ComboBox::from_id_salt(("inst-kind", tid))
                    .width(150.0)
                    .selected_text(tr(inst.kind.label()))
                    .show_ui(ui, |ui| {
                        for k in
                            [InstrumentKind::Synth, InstrumentKind::Sampler, InstrumentKind::Drums]
                        {
                            if ui.selectable_label(inst.kind == k, tr(k.label())).clicked()
                                && k != inst.kind
                            {
                                let mut c = set_inst(&id);
                                if let SeqCommand::SetInstrument { kind, .. } = &mut c {
                                    *kind = Some(k.name().to_string());
                                }
                                ed.cmds.push(c);
                            }
                        }
                        ui.separator();
                        match &plugins {
                            None => {
                                if ui
                                    .button(format!(
                                        "{} {}",
                                        icons::PLUGIN,
                                        tr("Eklenti enstrümanlarını tara…")
                                    ))
                                    .clicked()
                                {
                                    ed.scan = true;
                                }
                            }
                            Some(list) if list.is_empty() => {
                                ui.label(
                                    RichText::new(tr("CLAP / VST3 enstrümanı bulunamadı"))
                                        .size(theme::SIZE_SMALL)
                                        .color(theme::text_faint()),
                                );
                            }
                            Some(list) => {
                                for p in list {
                                    let on = inst
                                        .plugin
                                        .as_ref()
                                        .is_some_and(|(path, pid)| *path == p.path && *pid == p.id);
                                    if ui
                                        .selectable_label(
                                            on,
                                            format!("{} {}", icons::PLUGIN, p.name),
                                        )
                                        .on_hover_text(p.path.display().to_string())
                                        .clicked()
                                    {
                                        let mut c = set_inst(&id);
                                        if let SeqCommand::SetInstrument { kind, plugin, .. } =
                                            &mut c
                                        {
                                            *kind = Some("plugin".into());
                                            *plugin = Some(PluginRef {
                                                path: p.path.display().to_string(),
                                                id: p.id.clone(),
                                            });
                                        }
                                        ed.cmds.push(c);
                                    }
                                }
                            }
                        }
                    });
            });
            if inst.kind == InstrumentKind::Plugin {
                if let Some((p, pid)) = &inst.plugin {
                    widgets::row(ui, tr("Eklenti"), |ui| {
                        ui.label(RichText::new(inst.title()).strong())
                            .on_hover_text(format!("{}\n{pid}", p.display()));
                    });
                }
                ui.label(
                    RichText::new(tr("Eklentinin kendi parametreleri otomasyon şeridinden ya da ajanla değiştirilebilir"))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_faint()),
                );
                return;
            }
            // Ön ayar
            let presets = instruments::presets(inst.kind);
            if !presets.is_empty() {
                widgets::row(ui, tr("Ön ayar"), |ui| {
                    let cur = if inst.preset.is_empty() {
                        tr("Özel").to_string()
                    } else {
                        tr_str(&inst.preset)
                    };
                    egui::ComboBox::from_id_salt(("inst-preset", tid))
                        .width(150.0)
                        .selected_text(cur)
                        .show_ui(ui, |ui| {
                            for (name, _) in presets {
                                if ui.selectable_label(inst.preset == *name, tr(name)).clicked() {
                                    let mut c = set_inst(&id);
                                    if let SeqCommand::SetInstrument { preset, .. } = &mut c {
                                        *preset = Some(name.to_string());
                                    }
                                    ed.cmds.push(c);
                                }
                            }
                        });
                });
            }
            // Parametreler (gruplu)
            let defs = instruments::param_defs(inst.kind);
            let mut groups: Vec<&'static str> = Vec::new();
            for d in defs {
                if !groups.contains(&d.group) {
                    groups.push(d.group);
                }
            }
            for (gi, g) in groups.iter().enumerate() {
                egui::CollapsingHeader::new(RichText::new(tr(g)).size(theme::SIZE_SMALL).strong())
                    .id_salt(("inst-group", tid, *g))
                    .default_open(gi < 2)
                    .show(ui, |ui| {
                        for d in defs.iter().filter(|d| d.group == *g) {
                            if let Some(v) = param_ui(ui, d, inst.param(d.key), (tid, d.key)) {
                                if d.stepped {
                                    let mut c = set_inst(&id);
                                    if let SeqCommand::SetInstrument { params, .. } = &mut c {
                                        params.insert(d.key.to_string(), v);
                                    }
                                    ed.cmds.push(c);
                                } else {
                                    ed.live = Some((tid, d.key.to_string(), v));
                                }
                            }
                        }
                    });
            }
            // Örnekler
            match inst.kind {
                InstrumentKind::Sampler => {
                    ui.add_space(theme::SPACE_2);
                    ui.label(
                        RichText::new(tr("Örnek bölgeleri"))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                    for (k, z) in inst.zones.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let range = if z.lo == z.hi {
                                midi::pitch_name(z.lo)
                            } else {
                                format!("{}–{}", midi::pitch_name(z.lo), midi::pitch_name(z.hi))
                            };
                            ui.label(
                                RichText::new(format!("{range}  ·  {}", z.name))
                                    .size(theme::SIZE_SMALL),
                            )
                            .on_hover_text(format!(
                                "{} {}",
                                tr("Kök nota:"),
                                midi::pitch_name(z.root)
                            ));
                            if widgets::icon_small(ui, icons::CLOSE, tr("Bölgeyi kaldır")).clicked()
                            {
                                ed.remove_zone = Some((tid, k));
                            }
                        });
                    }
                    if inst.zones.is_empty() {
                        ui.label(RichText::new(tr("Örnek yok: bir ses dosyası ekleyin (bütün klavyeye yayılır, kök C4)")).size(theme::SIZE_SMALL).color(theme::text_faint()));
                    }
                    if ui.button(format!("{} {}", icons::PLUS, tr("Örnek ekle…"))).on_hover_text(tr("Tek dosya: bütün klavye; birden çok dosya: C3'ten başlayarak birer tuş")).clicked() {
                        let files = pick_samples(tr("Örnek ekle"));
                        if !files.is_empty() {
                            let one = files.len() == 1;
                            let samples = files
                                .iter()
                                .enumerate()
                                .map(|(i, f)| if one { zone(f, None, false) } else { zone(f, Some((48 + i).min(127) as u8), true) })
                                .collect();
                            let mut c = set_inst(&id);
                            if let SeqCommand::SetInstrument { samples: sm, .. } = &mut c {
                                *sm = samples;
                            }
                            ed.cmds.push(c);
                        }
                    }
                }
                InstrumentKind::Drums => {
                    ui.add_space(theme::SPACE_2);
                    ui.label(
                        RichText::new(tr("Pedler (örnek atanmamış ped sentezlenir)"))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                    for (name, label, keys) in DRUM_VOICES {
                        let key = keys[0];
                        let z = inst.zones.iter().position(|z| z.lo <= key && z.hi >= key);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr(label)).size(theme::SIZE_SMALL));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if let Some(k) = z {
                                        if widgets::icon_small(
                                            ui,
                                            icons::CLOSE,
                                            tr("Örneği kaldır"),
                                        )
                                        .clicked()
                                        {
                                            ed.remove_zone = Some((tid, k));
                                        }
                                        ui.label(
                                            RichText::new(&inst.zones[k].name)
                                                .size(theme::SIZE_CAPTION)
                                                .color(theme::accent()),
                                        );
                                    } else if ui
                                        .small_button(tr("Örnek…"))
                                        .on_hover_text(format!(
                                            "{} ({name})",
                                            tr("Bu pede ses dosyası ata")
                                        ))
                                        .clicked()
                                    {
                                        if let Some(f) = pick_samples(tr("Örnek ekle")).first() {
                                            let mut c = set_inst(&id);
                                            if let SeqCommand::SetInstrument { samples, .. } =
                                                &mut c
                                            {
                                                *samples = vec![zone(f, Some(key), true)];
                                            }
                                            ed.cmds.push(c);
                                        }
                                    }
                                },
                            );
                        });
                    }
                }
                _ => {}
            }
        });
    }

    /// MIDI klibinin denetçi bölümü.
    pub(crate) fn midi_clip_section(
        &mut self,
        ui: &mut Ui,
        s: &Session,
        c: &Clip,
        ed: &mut InstEdits,
    ) {
        let Some(p) = c.pattern.and_then(|id| s.pattern(id)) else { return };
        let uses = s.pattern_uses(p.id);
        let clip = c.id.to_string();
        widgets::section(ui, &format!("{} {}", icons::PIANO, tr("MIDI klibi")), true, |ui| {
            let mut name = c.name.clone();
            widgets::row(ui, tr("Ad"), |ui| {
                if ui
                    .add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY))
                    .lost_focus()
                    && name != c.name
                {
                    ed.cmds.push(SeqCommand::SetClip {
                        clip: clip.clone(),
                        patch: regina_seq::command::ClipPatch {
                            name: Some(name.clone()),
                            ..Default::default()
                        },
                    });
                }
            });
            let (b0, b1) = s.clip_beats(c);
            ui.label(
                RichText::new(format!(
                    "{} {}  ·  {} {:.2} {}",
                    tr("Ölçü"),
                    super::arrange::bar_label(s, c.start),
                    tr("Uzunluk"),
                    b1 - b0,
                    tr("vuruş")
                ))
                .size(theme::SIZE_SMALL)
                .color(theme::text_dim()),
            );
            widgets::row(ui, tr("Desen"), |ui| {
                let mut pn = p.name.clone();
                if ui
                    .add(egui::TextEdit::singleline(&mut pn).desired_width(f32::INFINITY))
                    .lost_focus()
                    && pn != p.name
                    && !pn.trim().is_empty()
                {
                    ed.cmds.push(SeqCommand::SetPattern {
                        pattern: p.id.to_string(),
                        patch: PatternPatch {
                            name: Some(pn.trim().to_string()),
                            ..Default::default()
                        },
                    });
                }
            });
            widgets::row(ui, tr("Döngü"), |ui| {
                let key = egui::Id::unique("loop-beats").with(p.id);
                let mut v = ui.data(|d| d.get_temp::<f64>(key)).unwrap_or(p.length);
                let r = ui
                    .add(
                        widgets::dv(&mut v)
                            .range(0.25..=1024.0)
                            .speed(0.25)
                            .suffix(format!(" {}", tr("vuruş"))),
                    )
                    .on_hover_text(tr(
                        "Desen bu uzunlukta yinelenir; klip daha uzunsa döngüyle çalar",
                    ));
                if r.changed() {
                    ui.data_mut(|d| d.insert_temp(key, v));
                }
                if r.drag_stopped() || r.lost_focus() {
                    ui.data_mut(|d| d.remove::<f64>(key));
                    if (v - p.length).abs() > 1e-9 {
                        ed.cmds.push(SeqCommand::SetPattern {
                            pattern: p.id.to_string(),
                            patch: PatternPatch { length: Some(v), ..Default::default() },
                        });
                    }
                }
            });
            widgets::row(ui, tr("Notalar"), |ui| {
                ui.label(p.notes.len().to_string());
            });
            let mut muted = c.muted;
            widgets::row(ui, tr("Sustur"), |ui| {
                if ui.checkbox(&mut muted, "").changed() {
                    ed.cmds.push(SeqCommand::SetClip {
                        clip: clip.clone(),
                        patch: regina_seq::command::ClipPatch {
                            muted: Some(muted),
                            ..Default::default()
                        },
                    });
                }
            });
            if uses > 1 {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} {} ×{uses}", icons::LINKED, tr("Bağlı kopya")))
                            .size(theme::SIZE_SMALL)
                            .color(theme::accent()),
                    )
                    .on_hover_text(tr("Bu deseni çalan klipler birlikte değişir"));
                    if ui.small_button(tr("Ayır")).clicked() {
                        ed.cmds.push(SeqCommand::MakeUnique { clip: clip.clone() });
                    }
                });
            }
            if ui.button(format!("{} {}", icons::PIANO, tr("Notaları düzenle"))).clicked() {
                ed.open = Some(c.id);
            }
        });
    }

    /// Ses klibi: tempoya uydurma (warp) ve dilimleme.
    pub(crate) fn warp_rows(&mut self, ui: &mut Ui, c: &Clip, ed: &mut InstEdits) {
        let clip = c.id.to_string();
        widgets::row(ui, tr("Tempoya uydur"), |ui| {
            let mut on = c.warp.is_some();
            if ui
                .checkbox(&mut on, "")
                .on_hover_text(tr("Kaydın temposu algılanır; klip oturum temposunu ve tempo değişikliklerini izler"))
                .changed()
            {
                ed.cmds.push(SeqCommand::WarpClip { clip: clip.clone(), bpm: None, on });
            }
            if let Some(bpm) = c.warp {
                let key = egui::Id::unique("warp-bpm").with(c.id);
                let mut b = ui.data(|d| d.get_temp::<f64>(key)).unwrap_or(bpm);
                let r = ui
                    .add(
                        widgets::dv(&mut b)
                            .range(20.0..=400.0)
                            .speed(0.1)
                            .suffix(" BPM")
                            .max_decimals(2),
                    )
                    .on_hover_text(tr("Kaydın kendi temposu"));
                if r.changed() {
                    ui.data_mut(|d| d.insert_temp(key, b));
                }
                if r.drag_stopped() || r.lost_focus() {
                    ui.data_mut(|d| d.remove::<f64>(key));
                    if (b - bpm).abs() > 1e-6 {
                        ed.cmds.push(SeqCommand::WarpClip {
                            clip: clip.clone(),
                            bpm: Some(b),
                            on: true,
                        });
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.small_button(tr("Vuruşlardan dilimle")).clicked() {
                ed.cmds.push(SeqCommand::SliceClip { clip: clip.clone(), grid: None, sensitivity: None, to_sampler: false });
            }
            if ui
                .small_button(tr("Örnekleyiciye"))
                .on_hover_text(tr("Dilimleri yeni örnekleyici kanalına yerleştir ve sırayla çalan MIDI klibi ekle"))
                .clicked()
            {
                ed.cmds.push(SeqCommand::SliceClip { clip: clip.clone(), grid: None, sensitivity: None, to_sampler: true });
            }
        });
    }

    /// Denetçi enstrüman işlerini uygular.
    pub(crate) fn apply_inst_edits(&mut self, ed: InstEdits) {
        if ed.scan {
            let _ = self.daw_plugins();
        }
        if let Some((tid, key, v)) = ed.live
            && let Some(tab) = self.daw.tab_mut()
        {
            let h =
                key.bytes().fold(0x1b57_0000u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64));
            tab.edit("Enstrüman", h ^ tid.0.as_u64_pair().0, |s| {
                if let Some(i) = s.track_mut(tid).and_then(|t| t.instrument.as_mut()) {
                    i.params.insert(key.clone(), v);
                }
            });
        }
        if let Some((tid, k)) = ed.remove_zone
            && let Some(tab) = self.daw.tab_mut()
        {
            tab.edit_once("Enstrüman", |s| {
                if let Some(i) = s.track_mut(tid).and_then(|t| t.instrument.as_mut())
                    && k < i.zones.len()
                {
                    i.zones.remove(k);
                }
                s.prune_sources();
            });
        }
        for c in ed.cmds {
            let _ = self.daw_run(vec![c]);
        }
        if let Some(c) = ed.open {
            self.open_editor(c);
        }
    }

    /// Desenler paneli (deneysel, FL tarzı): desenleri listeler, seçili enstrüman kanalına
    /// bağlı kopya olarak yerleştirir.
    pub(crate) fn daw_patterns_window(&mut self, ctx: &egui::Context) {
        if !self.daw.show_patterns {
            return;
        }
        let Some(tab) = self.daw.tab() else { return };
        let s = &tab.session;
        let cursor = tab.cursor;
        let target = tab
            .sel_track
            .filter(|id| s.track(*id).is_some_and(|t| t.kind == regina_seq::TrackKind::Instrument));
        let rows: Vec<(regina_seq::PatternId, String, f64, usize, usize, Option<ClipId>, [u8; 3])> =
            s.patterns
                .iter()
                .map(|p| {
                    let first = s
                        .tracks
                        .iter()
                        .flat_map(|t| &t.clips)
                        .find(|c| c.pattern == Some(p.id))
                        .map(|c| c.id);
                    (
                        p.id,
                        p.name.clone(),
                        p.length,
                        p.notes.len(),
                        s.pattern_uses(p.id),
                        first,
                        p.color.unwrap_or([120, 120, 140]),
                    )
                })
                .collect();
        let mut open = true;
        let mut cmds: Vec<SeqCommand> = Vec::new();
        let mut edit: Option<ClipId> = None;
        egui::Window::new(format!("{} {}", icons::GRID_VIEW, tr("Desenler")))
            .id(egui::Id::unique("daw-patterns"))
            .open(&mut open)
            .default_width(300.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(tr("Deneysel: desenleri seçili enstrüman kanalına çalma başından bağlı kopya olarak yerleştirin"))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_faint()),
                );
                ui.separator();
                if rows.is_empty() {
                    ui.label(RichText::new(tr("Henüz desen yok")).color(theme::text_dim()));
                }
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (pid, name, len, notes, uses, first, col) in &rows {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 16.0), egui::Sense::hover());
                            ui.painter().rect_filled(r, 2.0, egui::Color32::from_rgb(col[0], col[1], col[2]));
                            ui.label(RichText::new(name).strong());
                            ui.label(
                                RichText::new(format!("{len:.0} {} · {notes} {} · ×{uses}", tr("vuruş"), tr("nota")))
                                    .size(theme::SIZE_SMALL)
                                    .color(theme::text_dim()),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if widgets::icon_small(ui, icons::DELETE, tr("Deseni ve çalan klipleri sil")).clicked() {
                                    cmds.push(SeqCommand::DeletePattern { pattern: pid.to_string() });
                                }
                                if let Some(c) = first
                                    && widgets::icon_small(ui, icons::PIANO, tr("Notaları düzenle")).clicked()
                                {
                                    edit = Some(*c);
                                }
                                let can = target.is_some();
                                if ui
                                    .add_enabled(can, egui::Button::new(format!("{} {}", icons::PLUS, tr("Yerleştir"))).small())
                                    .on_disabled_hover_text(tr("Önce bir enstrüman kanalı seçin"))
                                    .clicked()
                                    && let Some(t) = target
                                {
                                    cmds.push(SeqCommand::AddMidiClip {
                                        track: t.to_string(),
                                        at: regina_seq::command::Pos::Sample { sample: cursor },
                                        length: None,
                                        name: None,
                                        pattern: Some(pid.to_string()),
                                        loop_beats: None,
                                        notes: Vec::new(),
                                    });
                                }
                            });
                        });
                    }
                });
                ui.separator();
                if ui.button(format!("{} {}", icons::PLUS, tr("Yeni desen"))).clicked() {
                    edit = None;
                    cmds.clear();
                    self.daw.show_patterns = true;
                    // Çalma başında yeni MIDI klibi (yeni desen)
                    self.daw_add_midi_here();
                }
            });
        if !open {
            self.daw.show_patterns = false;
        }
        for c in cmds {
            let _ = self.daw_run(vec![c]);
        }
        if let Some(c) = edit {
            self.open_editor(c);
        }
    }
}
