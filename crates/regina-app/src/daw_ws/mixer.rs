//! DAW mikseri (alt panel) ve denetçi (sağ panel).

use super::arrange::track_color;
use super::dialogs::DawDialog;
use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::icons;
use crate::theme;
use crate::widgets;
use egui::{Color32, RichText, Ui, vec2};
use regina_core::{AudioEffectKind, EffectId};
use regina_seq::command::{InsertPatch, PluginRef, SendPatch, SeqCommand, TrackPatch};
use regina_seq::model::{AutoMode, AutoPoint, AutoTarget, Channel, FadeShape, Monitor, Output};
use regina_seq::{Session, TrackId, TrackKind};

/// Şerit genişliği.
const STRIP_W: f32 = 104.0;

/// Mikserden sonra uygulanacak işler.
enum MAct {
    Cmd(SeqCommand),
    /// Sürekli denetim (fader / pan / gönderim): birleştirilen düzenleme.
    Live {
        track: Option<TrackId>,
        what: Live,
        value: f32,
    },
    OpenInsert(Option<TrackId>, EffectId),
    Select(TrackId),
}

#[derive(Clone, Copy, PartialEq)]
enum Live {
    Volume,
    Pan,
    Send(usize),
}

/// Kanal ölçeri (yavaş düşen tepe).
fn decay(
    meters: &mut std::collections::HashMap<Option<TrackId>, [f32; 2]>,
    id: Option<TrackId>,
    now: [f32; 2],
) -> (f32, f32) {
    let e = meters.entry(id).or_insert([0.0; 2]);
    for k in 0..2 {
        e[k] = now[k].max(e[k] * 0.86);
    }
    (e[0], e[1])
}

impl ReginaApp {
    pub(crate) fn daw_mixer_ui(&mut self, ui: &mut Ui) {
        let plugins = self.daw_plugins().to_vec();
        let Some(tab) = self.daw.tab() else { return };
        let s = tab.session.clone();
        let sel_track = tab.sel_track;
        let playing = self.daw.is_playing();
        // Ölçümler
        let mut levels = std::collections::HashMap::new();
        if let Some(a) = self.daw.audio.as_ref().filter(|a| a.tab == tab.uid) {
            for t in &s.tracks {
                levels.insert(Some(t.id), a.handle.meter(Some(t.id)));
            }
            levels.insert(None, a.handle.meter(None));
        }
        let mut shown = std::collections::HashMap::new();
        for (k, v) in levels {
            shown.insert(k, decay(&mut self.daw.meters, k, v));
        }
        if playing {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        }
        let mut acts: Vec<MAct> = Vec::new();
        let strip_h = ui.available_height();
        egui::ScrollArea::horizontal()
            .id_salt("daw-mixer-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (i, t) in s.tracks.iter().enumerate() {
                        let level = shown.get(&Some(t.id)).copied().unwrap_or((0.0, 0.0));
                        let sel = sel_track == Some(t.id);
                        egui::Frame::new()
                            .fill(if sel { theme::bg_3() } else { theme::bg_2() })
                            .stroke(egui::Stroke::new(
                                1.0,
                                if sel { theme::accent() } else { theme::border_subtle() },
                            ))
                            .corner_radius(4)
                            .inner_margin(4)
                            .show(ui, |ui| {
                                ui.set_width(STRIP_W);
                                ui.set_min_height(strip_h - 12.0);
                                ui.vertical(|ui| {
                                    strip_ui(
                                        ui,
                                        &s,
                                        Some(i),
                                        &t.ch,
                                        level,
                                        &plugins,
                                        strip_h,
                                        &mut acts,
                                    );
                                });
                            });
                    }
                    let level = shown.get(&None).copied().unwrap_or((0.0, 0.0));
                    egui::Frame::new().fill(theme::bg_3()).corner_radius(4).inner_margin(4).show(
                        ui,
                        |ui| {
                            ui.set_width(STRIP_W);
                            ui.set_min_height(strip_h - 12.0);
                            ui.vertical(|ui| {
                                strip_ui(
                                    ui, &s, None, &s.master, level, &plugins, strip_h, &mut acts,
                                );
                            });
                        },
                    );
                });
            });
        self.daw_apply_mixer(acts);
    }

    fn daw_apply_mixer(&mut self, acts: Vec<MAct>) {
        let playing = self.daw.is_playing();
        let pos = self.daw.playhead();
        for a in acts {
            match a {
                MAct::Cmd(c) => {
                    let _ = self.daw_run(vec![c]);
                }
                MAct::Select(id) => {
                    if let Some(t) = self.daw.tab_mut() {
                        t.sel_track = Some(id);
                    }
                }
                MAct::OpenInsert(track, id) => {
                    self.daw.dialog = Some(DawDialog::InsertEditor { track, insert: id });
                }
                MAct::Live { track, what, value } => {
                    let Some(tab) = self.daw.tab_mut() else { continue };
                    let key = 0x3000_0000
                        ^ track.map(|t| t.0.as_u64_pair().0).unwrap_or(7)
                        ^ match what {
                            Live::Volume => 1,
                            Live::Pan => 2,
                            Live::Send(i) => 16 + i as u64,
                        };
                    let label = match what {
                        Live::Volume => "Ses seviyesi",
                        Live::Pan => "Pan",
                        Live::Send(_) => "Gönderim ayarı",
                    };
                    tab.edit(label, key, |s| {
                        let win = (s.sample_rate as i64) / 20;
                        let (ch, lanes) = match track {
                            Some(id) => match s.track_mut(id) {
                                Some(t) => (&mut t.ch, &mut t.automation),
                                None => return,
                            },
                            None => (&mut s.master, &mut s.master_automation),
                        };
                        let target = match what {
                            Live::Volume => {
                                ch.volume_db = value
                                    .clamp(regina_seq::model::MIN_DB, regina_seq::model::MAX_DB);
                                AutoTarget::Volume
                            }
                            Live::Pan => {
                                ch.pan = value.clamp(-1.0, 1.0);
                                AutoTarget::Pan
                            }
                            Live::Send(i) => {
                                let Some(sd) = ch.sends.get_mut(i) else { return };
                                sd.level_db = value
                                    .clamp(regina_seq::model::MIN_DB, regina_seq::model::MAX_DB);
                                AutoTarget::Send { send: sd.id }
                            }
                        };
                        // Otomasyon yazma (Dokunma / Mandal / Yaz kipinde, çalarken)
                        if playing
                            && let Some(lane) = lanes.iter_mut().find(|l| l.target == target)
                            && matches!(
                                lane.mode,
                                AutoMode::Touch | AutoMode::Latch | AutoMode::Write
                            )
                        {
                            let v = match what {
                                Live::Pan => value.clamp(-1.0, 1.0),
                                _ => value.clamp(-60.0, regina_seq::model::MAX_DB),
                            };
                            // Son 50 ms içindeki noktalar yeni değerle değişir
                            lane.points.retain(|p| p.pos < pos - win || p.pos > pos);
                            lane.points.push(AutoPoint { pos, value: v, step: false });
                            lane.tidy();
                        }
                    });
                }
            }
        }
    }

    /// Denetçi: seçili klip, kanal ve oturum.
    pub(crate) fn daw_inspector_ui(&mut self, ui: &mut Ui) {
        let Some(tab) = self.daw.tab() else { return };
        let s = tab.session.clone();
        let clip = tab
            .sel_clips
            .first()
            .and_then(|id| s.find_clip(*id))
            .map(|(t, i)| (t, s.tracks[t].clips[i].clone()));
        let n_sel = tab.sel_clips.len();
        let track = tab.sel_track.and_then(|id| s.track_index(id));
        let mut cmds: Vec<SeqCommand> = Vec::new();
        let mut live_clip: Option<regina_seq::Clip> = None;
        let mut iedits = super::instrument::InstEdits::default();
        egui::ScrollArea::vertical().id_salt("daw-inspector").auto_shrink([false, false]).show(ui, |ui| {
            if let Some((_, c)) = clip.as_ref().filter(|(_, c)| c.is_midi()) {
                self.midi_clip_section(ui, &s, c, &mut iedits);
            } else if let Some((_, c)) = &clip {
                widgets::section(ui, &format!("{} {}", tr("Klip"), if n_sel > 1 { format!("(+{})", n_sel - 1) } else { String::new() }), true, |ui| {
                    let mut c2 = c.clone();
                    let rate = s.sample_rate as f64;
                    widgets::row(ui, tr("Ad"), |ui| {
                        ui.add(egui::TextEdit::singleline(&mut c2.name).desired_width(f32::INFINITY));
                    });
                    let mut start = c2.start as f64 / rate;
                    widgets::row(ui, tr("Başlangıç"), |ui| {
                        ui.add(widgets::dv(&mut start).range(0.0..=36_000.0).speed(0.01).suffix(" sn").max_decimals(3));
                    });
                    c2.start = (start * rate).round() as i64;
                    ui.label(
                        RichText::new(format!("{} {}  ·  {} {}", tr("Ölçü"), super::arrange::bar_label(&s, c2.start), tr("Uzunluk"), crate::wave_ws::view::fmt_time(c2.length as f64 / rate, 3)))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                    widgets::row(ui, tr("Kazanç"), |ui| {
                        ui.add(widgets::dv(&mut c2.gain_db).range(-48.0..=24.0).speed(0.1).suffix(" dB"));
                    });
                    widgets::row(ui, tr("Sustur"), |ui| {
                        ui.checkbox(&mut c2.muted, "");
                    });
                    let mut fi = c2.fade_in as f64 * 1000.0 / rate;
                    let mut fo = c2.fade_out as f64 * 1000.0 / rate;
                    widgets::row(ui, tr("Giriş solması"), |ui| {
                        ui.add(widgets::dv(&mut fi).range(0.0..=600_000.0).speed(5.0).suffix(" ms"));
                        shape_combo(ui, ("fi", c2.id), &mut c2.fade_in_shape);
                    });
                    widgets::row(ui, tr("Çıkış solması"), |ui| {
                        ui.add(widgets::dv(&mut fo).range(0.0..=600_000.0).speed(5.0).suffix(" ms"));
                        shape_combo(ui, ("fo", c2.id), &mut c2.fade_out_shape);
                    });
                    c2.fade_in = ((fi / 1000.0 * rate).round() as i64).clamp(0, c2.length);
                    c2.fade_out = ((fo / 1000.0 * rate).round() as i64).clamp(0, c2.length - c2.fade_in);
                    let mut stretch = c2.stretch;
                    widgets::row(ui, tr("Zaman esnetme"), |ui| {
                        ui.add(widgets::dv(&mut stretch).range(0.25..=4.0).speed(0.005).prefix("×").max_decimals(3))
                            .on_hover_text(tr("Perde korunarak uzatır (>1) ya da kısaltır (<1)"));
                    });
                    if (stretch - c2.stretch).abs() > 1e-9 {
                        // Uzunluk oranla değişir
                        let src = s.sources.get(c2.source).map(|x| x.frames()).unwrap_or(0);
                        let ratio = stretch / c2.stretch;
                        c2.length = ((c2.length as f64 * ratio).round() as i64).max(1);
                        c2.stretch = stretch;
                        c2.length = c2.length.min(c2.max_length(src).max(1));
                        c2.fade_in = c2.fade_in.min(c2.length);
                        c2.fade_out = c2.fade_out.min(c2.length - c2.fade_in);
                    }
                    self.warp_rows(ui, c, &mut iedits);
                    if &c2 != c {
                        live_clip = Some(c2);
                    }
                    if let Some(tk) = c.take {
                        ui.add_space(theme::SPACE_2);
                        ui.label(RichText::new(tr("Take'ler")).size(theme::SIZE_SMALL).color(theme::text_dim()));
                        ui.horizontal_wrapped(|ui| {
                            for t2 in &s.tracks {
                                for c3 in &t2.clips {
                                    if let Some(k) = c3.take.filter(|k| k.group == tk.group)
                                        && ui.add(egui::Button::selectable(k.active, format!("{}", k.index))).on_hover_text(tr("Bu take'i çal")).clicked()
                                    {
                                        cmds.push(SeqCommand::SelectTake { clip: c3.id.to_string() });
                                    }
                                }
                            }
                        });
                    }
                    if ui.small_button(tr("Seçimi böl (S)")).clicked() {
                        cmds.push(SeqCommand::SplitClips {
                            at: regina_seq::command::Pos::Sample { sample: self.daw.playhead() },
                            clips: Some(vec![c.id.to_string()]),
                            track: None,
                        });
                    }
                });
            }
            if let Some(ti) = track {
                let t = &s.tracks[ti];
                let id = t.id.to_string();
                widgets::section(ui, tr("Kanal"), true, |ui| {
                    let mut name = t.name.clone();
                    widgets::row(ui, tr("Ad"), |ui| {
                        if ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY)).lost_focus() && name != t.name {
                            cmds.push(SeqCommand::SetTrack { track: id.clone(), patch: TrackPatch { name: Some(name.clone()), ..Default::default() } });
                        }
                    });
                    widgets::row(ui, tr("Tür"), |ui| {
                        ui.label(tr_str(t.kind.label()));
                    });
                    widgets::row(ui, tr("Renk"), |ui| {
                        for c in regina_seq::model::COLORS {
                            let (r, resp) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::click());
                            ui.painter().rect_filled(r, 3.0, Color32::from_rgb(c[0], c[1], c[2]));
                            if t.color == c {
                                ui.painter().rect_stroke(r, 3.0, egui::Stroke::new(2.0, theme::text()), egui::StrokeKind::Outside);
                            }
                            if resp.clicked() {
                                cmds.push(SeqCommand::SetTrack { track: id.clone(), patch: TrackPatch { color: Some(c), ..Default::default() } });
                            }
                        }
                    });
                    if t.kind.has_clips() {
                        let mut inp = t.input;
                        widgets::row(ui, tr("Giriş"), |ui| {
                            let mut ch = inp.channel as u32 + 1;
                            ui.add(egui::DragValue::new(&mut ch).range(1..=64).prefix(tr("Kanal ")));
                            ui.checkbox(&mut inp.stereo, tr("Stereo"));
                            inp.channel = (ch.max(1) - 1) as u16;
                        });
                        if inp != t.input {
                            cmds.push(SeqCommand::SetTrack { track: id.clone(), patch: TrackPatch { input: Some(inp), ..Default::default() } });
                        }
                        let mut mon = t.monitor;
                        widgets::row(ui, tr("İzleme"), |ui| {
                            widgets::segmented(ui, &mut mon, &[(Monitor::Auto, tr("Otomatik")), (Monitor::On, tr("Açık")), (Monitor::Off, tr("Kapalı"))]);
                        });
                        if mon != t.monitor {
                            cmds.push(SeqCommand::SetTrack { track: id.clone(), patch: TrackPatch { monitor: Some(mon), ..Default::default() } });
                        }
                    }
                    // Üst klasör
                    let folders: Vec<(TrackId, String)> = s.tracks.iter().filter(|x| x.kind == TrackKind::Folder && x.id != t.id).map(|x| (x.id, x.name.clone())).collect();
                    if !folders.is_empty() {
                        widgets::row(ui, tr("Klasör"), |ui| {
                            let cur = t.parent.and_then(|p| folders.iter().find(|f| f.0 == p)).map(|f| f.1.clone()).unwrap_or_else(|| tr("Yok").to_string());
                            egui::ComboBox::from_id_salt(("daw-parent", t.id)).selected_text(cur).show_ui(ui, |ui| {
                                if ui.selectable_label(t.parent.is_none(), tr("Yok")).clicked() {
                                    cmds.push(SeqCommand::SetTrack { track: id.clone(), patch: TrackPatch { parent: Some(String::new()), ..Default::default() } });
                                }
                                for (fid, fname) in &folders {
                                    if ui.selectable_label(t.parent == Some(*fid), fname).clicked() {
                                        cmds.push(SeqCommand::SetTrack { track: id.clone(), patch: TrackPatch { parent: Some(fid.to_string()), ..Default::default() } });
                                    }
                                }
                            });
                        });
                    }
                    let mut ph = t.ch.phase;
                    widgets::row(ui, tr("Faz ters"), |ui| {
                        if ui.checkbox(&mut ph, "").changed() {
                            cmds.push(SeqCommand::SetTrack { track: id.clone(), patch: TrackPatch { phase: Some(ph), ..Default::default() } });
                        }
                    });
                    let mut h = t.height;
                    widgets::row(ui, tr("Yükseklik"), |ui| {
                        if ui.add(egui::Slider::new(&mut h, 40.0..=240.0).show_value(false)).changed() {
                            live_height(&mut cmds, &id, h);
                        }
                    });
                    if t.kind.has_clips() {
                        ui.horizontal(|ui| {
                            if t.frozen.is_some() {
                                if ui.button(format!("{} {}", icons::FREEZE, tr("Dondurmayı çöz"))).clicked() {
                                    cmds.push(SeqCommand::UnfreezeTrack { track: id.clone() });
                                }
                            } else if ui
                                .button(format!("{} {}", icons::FREEZE, tr("Dondur")))
                                .on_hover_text(tr("Kanalın klipleri ve insert efektleri sese işlenir; işlemci yükü düşer"))
                                .clicked()
                            {
                                cmds.push(SeqCommand::FreezeTrack { track: id.clone() });
                            }
                        });
                    }
                });
            }
            if let Some(ti) = track
                && s.tracks[ti].instrument.is_some()
            {
                self.instrument_section(ui, &s, ti, &mut iedits);
            }
            widgets::section(ui, tr("Oturum"), clip.is_none() && track.is_none(), |ui| {
                widgets::row(ui, tr("Ad"), |ui| {
                    let mut n = s.name.clone();
                    if ui.add(egui::TextEdit::singleline(&mut n).desired_width(f32::INFINITY)).lost_focus() && n != s.name && !n.trim().is_empty() {
                        cmds.push(SeqCommand::Rename { name: n.trim().to_string() });
                    }
                });
                widgets::row(ui, tr("Örnekleme"), |ui| {
                    ui.label(format!("{} Hz", s.sample_rate));
                });
                widgets::row(ui, tr("Uzunluk"), |ui| {
                    ui.label(crate::wave_ws::view::fmt_time(s.secs(s.end()), 2));
                });
                widgets::row(ui, tr("Bellek"), |ui| {
                    ui.label(widgets::human_bytes(s.memory_bytes() as u64));
                });
                widgets::row(ui, tr("Kanallar"), |ui| {
                    ui.label(s.tracks.len().to_string());
                });
                ui.add_space(theme::SPACE_2);
                ui.label(RichText::new(tr("Tempo noktaları")).size(theme::SIZE_SMALL).color(theme::text_dim()));
                for (k, p) in s.tempo.points.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let at = s.tempo.samples_at_beat(p.beat, s.sample_rate);
                        ui.label(RichText::new(format!("{}  {:.1} BPM  {}/{}", super::arrange::bar_label(&s, at), p.bpm, p.num, p.den)).monospace().size(theme::SIZE_SMALL));
                        if k > 0 && widgets::icon_small(ui, icons::CLOSE, tr("Tempo noktasını sil")).clicked() {
                            cmds.push(SeqCommand::RemoveTempo { index: k + 1 });
                        }
                    });
                }
                if ui.small_button(tr("Çalma başına tempo noktası ekle")).clicked() {
                    let pos = self.daw.playhead();
                    let bpm = s.tempo.bpm_at_beat(s.tempo.beat_at_samples(pos, s.sample_rate));
                    cmds.push(SeqCommand::SetTempo { bpm: Some(bpm), at: Some(regina_seq::command::Pos::Sample { sample: pos }), num: None, den: None });
                }
                ui.add_space(theme::SPACE_2);
                ui.label(RichText::new(tr("Bağlı video")).size(theme::SIZE_SMALL).color(theme::text_dim()));
                match &s.video {
                    Some(v) => {
                        ui.label(RichText::new(v.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()).size(theme::SIZE_SMALL));
                        let mut off = s.secs(v.offset);
                        widgets::row(ui, tr("Başlangıç"), |ui| {
                            if ui.add(widgets::dv(&mut off).range(0.0..=36_000.0).speed(0.01).suffix(" sn")).changed() {
                                cmds.push(SeqCommand::SetVideo { path: None, offset: Some(regina_seq::command::Pos::Secs(off)) });
                            }
                        });
                        if ui.small_button(tr("Bağlantıyı kaldır")).clicked() {
                            cmds.push(SeqCommand::SetVideo { path: Some(String::new()), offset: None });
                        }
                    }
                    None => {
                        ui.label(RichText::new(tr("Görüntüye müzik için Ekle → Video bağla")).size(theme::SIZE_SMALL).color(theme::text_faint()));
                    }
                }
                ui.add_space(theme::SPACE_2);
                ui.label(RichText::new(tr("İşaretçiler")).size(theme::SIZE_SMALL).color(theme::text_dim()));
                let mut go = None;
                for m in &s.markers {
                    ui.horizontal(|ui| {
                        let label = if m.name.is_empty() { super::arrange::bar_label(&s, m.pos) } else { m.name.clone() };
                        if ui.link(label).clicked() {
                            go = Some(m.pos);
                        }
                        if widgets::icon_small(ui, icons::CLOSE, tr("İşaretçiyi sil")).clicked() {
                            cmds.push(SeqCommand::DeleteMarker { marker: m.id.to_string() });
                        }
                    });
                }
                if let Some(p) = go {
                    self.daw_locate(p);
                }
            });
            if self.daw.tab().is_some() {
                widgets::section(ui, tr("Geçmiş"), false, |ui| {
                    if let Some(t) = self.daw.tab() {
                        for l in t.history.labels().collect::<Vec<_>>().iter().rev().take(30) {
                            ui.label(RichText::new(tr_str(l)).size(theme::SIZE_SMALL));
                        }
                    }
                });
            }
        });
        if let Some(c2) = live_clip
            && let Some(tab) = self.daw.tab_mut()
        {
            let key = 0x5100_0000 ^ c2.id.0.as_u64_pair().0;
            tab.edit("Klip ayarı", key, |s| {
                if let Some((t, i)) = s.find_clip(c2.id) {
                    s.tracks[t].clips[i] = c2.clone();
                    s.tracks[t].sort_clips();
                }
            });
        }
        if !cmds.is_empty() {
            for c in cmds {
                let _ = self.daw_run(vec![c]);
            }
        }
        self.apply_inst_edits(iedits);
    }
}

fn live_height(cmds: &mut Vec<SeqCommand>, id: &str, h: f32) {
    cmds.push(SeqCommand::SetTrack {
        track: id.to_string(),
        patch: TrackPatch { height: Some(h), ..Default::default() },
    });
}

fn shape_combo(ui: &mut Ui, id: (&'static str, regina_seq::ClipId), shape: &mut FadeShape) {
    egui::ComboBox::from_id_salt(id).width(90.0).selected_text(tr(shape.label())).show_ui(
        ui,
        |ui| {
            for s in [FadeShape::Linear, FadeShape::EqualPower, FadeShape::Smooth] {
                ui.selectable_value(shape, s, tr(s.label()));
            }
        },
    );
}

/// Bir mikser şeridi (`index` yoksa master).
#[allow(clippy::too_many_arguments)]
fn strip_ui(
    ui: &mut Ui,
    s: &Session,
    index: Option<usize>,
    ch: &Channel,
    level: (f32, f32),
    plugins: &[regina_audio::clap::PluginInfo],
    strip_h: f32,
    acts: &mut Vec<MAct>,
) {
    let t = index.map(|i| &s.tracks[i]);
    let tid = t.map(|t| t.id);
    let tref = t.map(|t| t.id.to_string()).unwrap_or_else(|| "master".into());
    // Ad
    ui.horizontal(|ui| {
        let col = t.map(track_color).unwrap_or(theme::accent());
        let (r, _) = ui.allocate_exact_size(vec2(4.0, 16.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 1.0, col);
        let name = t.map(|t| t.name.clone()).unwrap_or_else(|| tr("Ana çıkış").to_string());
        let resp = ui.add(
            egui::Label::new(RichText::new(&name).strong().size(theme::SIZE_SMALL))
                .truncate()
                .sense(egui::Sense::click()),
        );
        if let Some(id) = tid
            && resp.clicked()
        {
            acts.push(MAct::Select(id));
        }
    });
    // Insert'ler
    ui.label(RichText::new(tr("Efektler")).size(theme::SIZE_CAPTION).color(theme::text_faint()));
    for (k, ins) in ch.inserts.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let mut on = ins.effect.enabled;
            if ui.checkbox(&mut on, "").on_hover_text(tr("Etkin")).changed() {
                acts.push(MAct::Cmd(SeqCommand::SetInsert {
                    track: tref.clone(),
                    insert: ins.id().0.to_string(),
                    patch: InsertPatch { enabled: Some(on), ..Default::default() },
                }));
            }
            let name = match (&ins.effect.kind, &ins.effect.plugin) {
                (AudioEffectKind::Plugin, Some((p, pid))) => plugins
                    .iter()
                    .find(|x| &x.path == p && &x.id == pid)
                    .map(|x| x.name.clone())
                    .unwrap_or_else(|| {
                        p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                    }),
                (k, _) => tr(k.label()).to_string(),
            };
            let sc = if ins.sidechain.is_some() { " (SC)" } else { "" };
            let b =
                egui::Button::new(RichText::new(format!("{name}{sc}")).size(theme::SIZE_CAPTION))
                    .truncate();
            if ui.add_sized(vec2(STRIP_W - 44.0, 18.0), b).on_hover_text(tr("Ayarlar")).clicked() {
                acts.push(MAct::OpenInsert(tid, ins.id()));
            }
            let menu = ui.menu_button(RichText::new(icons::MENU).size(theme::SIZE_CAPTION), |ui| {
                if k > 0 && ui.button(tr("Yukarı taşı")).clicked() {
                    acts.push(MAct::Cmd(SeqCommand::MoveInsert {
                        track: tref.clone(),
                        insert: ins.id().0.to_string(),
                        index: k - 1,
                    }));
                    ui.close();
                }
                if k + 1 < ch.inserts.len() && ui.button(tr("Aşağı taşı")).clicked() {
                    acts.push(MAct::Cmd(SeqCommand::MoveInsert {
                        track: tref.clone(),
                        insert: ins.id().0.to_string(),
                        index: k + 1,
                    }));
                    ui.close();
                }
                if ui.button(RichText::new(tr("Kaldır")).color(theme::danger())).clicked() {
                    acts.push(MAct::Cmd(SeqCommand::RemoveInsert {
                        track: tref.clone(),
                        insert: ins.id().0.to_string(),
                    }));
                    ui.close();
                }
            });
            menu.response.accessible_name(format!("{name} {}", tr("Seçenekler")));
        });
    }
    ui.menu_button(RichText::new(format!("+ {}", tr("Efekt"))).size(theme::SIZE_CAPTION), |ui| {
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for k in AudioEffectKind::BUILTIN {
                if ui.button(tr(k.label())).clicked() {
                    acts.push(MAct::Cmd(SeqCommand::AddInsert {
                        track: tref.clone(),
                        effect: regina_seq::command::kind_name(k).to_string(),
                        plugin: None,
                        index: None,
                        params: Default::default(),
                        sidechain: None,
                    }));
                    ui.close();
                }
            }
            if !plugins.is_empty() {
                ui.separator();
                ui.label(
                    RichText::new(tr("Eklentiler (CLAP / VST3)")).small().color(theme::text_dim()),
                );
                for p in plugins {
                    if ui
                        .button(&p.name)
                        .on_hover_text(format!("{}\n{}", p.vendor, p.path.display()))
                        .clicked()
                    {
                        acts.push(MAct::Cmd(SeqCommand::AddInsert {
                            track: tref.clone(),
                            effect: "plugin".into(),
                            plugin: Some(PluginRef {
                                path: p.path.display().to_string(),
                                id: p.id.clone(),
                            }),
                            index: None,
                            params: Default::default(),
                            sidechain: None,
                        }));
                        ui.close();
                    }
                }
            }
        });
    });
    // Gönderimler
    if let Some(tt) = t {
        ui.label(
            RichText::new(tr("Gönderimler")).size(theme::SIZE_CAPTION).color(theme::text_faint()),
        );
        for (k, sd) in ch.sends.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let name = s.track(sd.target).map(|x| x.name.clone()).unwrap_or_default();
                ui.add_sized(
                    vec2(40.0, 16.0),
                    egui::Label::new(RichText::new(name).size(theme::SIZE_CAPTION)).truncate(),
                );
                let mut lv = sd.level_db;
                if ui
                    .add(
                        egui::DragValue::new(&mut lv)
                            .range(-96.0..=12.0)
                            .speed(0.2)
                            .suffix(" dB")
                            .max_decimals(1),
                    )
                    .on_hover_text(tr("Gönderim seviyesi"))
                    .changed()
                {
                    acts.push(MAct::Live { track: Some(tt.id), what: Live::Send(k), value: lv });
                }
                let menu =
                    ui.menu_button(RichText::new(icons::MENU).size(theme::SIZE_CAPTION), |ui| {
                        let mut pre = sd.pre_fader;
                        if ui.checkbox(&mut pre, tr("Fader öncesi")).changed() {
                            acts.push(MAct::Cmd(SeqCommand::SetSend {
                                track: tref.clone(),
                                send: (k + 1).to_string(),
                                patch: SendPatch { pre_fader: Some(pre), ..Default::default() },
                            }));
                        }
                        let mut m = sd.mute;
                        if ui.checkbox(&mut m, tr("Sustur")).changed() {
                            acts.push(MAct::Cmd(SeqCommand::SetSend {
                                track: tref.clone(),
                                send: (k + 1).to_string(),
                                patch: SendPatch { mute: Some(m), ..Default::default() },
                            }));
                        }
                        if ui.button(RichText::new(tr("Kaldır")).color(theme::danger())).clicked()
                        {
                            acts.push(MAct::Cmd(SeqCommand::RemoveSend {
                                track: tref.clone(),
                                send: (k + 1).to_string(),
                            }));
                            ui.close();
                        }
                    });
                menu.response.accessible_name(format!("{} {}", tr("Gönderim"), tr("Seçenekler")));
            });
        }
        let buses: Vec<(TrackId, String)> = s
            .tracks
            .iter()
            .filter(|x| x.kind.is_bus() && x.id != tt.id)
            .map(|x| (x.id, x.name.clone()))
            .collect();
        if !buses.is_empty() {
            ui.menu_button(
                RichText::new(format!("+ {}", tr("Gönderim"))).size(theme::SIZE_CAPTION),
                |ui| {
                    for (bid, bname) in &buses {
                        if ui.button(bname).clicked() {
                            acts.push(MAct::Cmd(SeqCommand::AddSend {
                                track: tref.clone(),
                                target: bid.to_string(),
                                level_db: Some(-6.0),
                                pre_fader: false,
                            }));
                            ui.close();
                        }
                    }
                },
            );
        }
        // Çıkış
        let cur = match ch.output {
            Output::Master => tr("Ana çıkış").to_string(),
            Output::None => tr("Yok").to_string(),
            Output::Track(id) => s.track(id).map(|x| x.name.clone()).unwrap_or_default(),
        };
        egui::ComboBox::from_id_salt(("daw-out", tt.id))
            .width(STRIP_W - 8.0)
            .selected_text(RichText::new(cur).size(theme::SIZE_CAPTION))
            .show_ui(ui, |ui| {
                let mut pick = |v: String| {
                    acts.push(MAct::Cmd(SeqCommand::SetTrack {
                        track: tref.clone(),
                        patch: TrackPatch { output: Some(v), ..Default::default() },
                    }))
                };
                if ui.selectable_label(ch.output == Output::Master, tr("Ana çıkış")).clicked() {
                    pick("master".into());
                }
                for (bid, bname) in &buses {
                    if ui.selectable_label(ch.output == Output::Track(*bid), bname).clicked() {
                        pick(bid.to_string());
                    }
                }
                if ui.selectable_label(ch.output == Output::None, tr("Yok")).clicked() {
                    pick("none".into());
                }
            })
            .response
            .accessible_name(format!("{} {}", tt.name, tr("Çıkış")));
    }
    ui.add_space(2.0);
    // Pan
    let mut pan = ch.pan;
    ui.horizontal(|ui| {
        if widgets::pan_knob(ui, &mut pan).on_hover_text(tr("Pan")).changed() {
            acts.push(MAct::Live { track: tid, what: Live::Pan, value: pan });
        }
        ui.label(
            RichText::new(widgets::pan_label(pan))
                .size(theme::SIZE_CAPTION)
                .color(theme::text_dim()),
        );
    });
    // M / S / R
    if let Some(tt) = t {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let b = |ui: &mut Ui, on: bool, txt: &str, col: Color32, tip: &str| {
                ui.add(
                    egui::Button::new(RichText::new(txt).size(theme::SIZE_SMALL).color(if on {
                        theme::on_accent()
                    } else {
                        theme::text_dim()
                    }))
                    .fill(if on { col } else { theme::bg_1() })
                    .min_size(vec2(22.0, 18.0)),
                )
                .on_hover_text(tip)
            };
            if b(ui, ch.mute, "M", theme::warning(), tr("Sustur")).clicked() {
                acts.push(MAct::Cmd(SeqCommand::SetTrack {
                    track: tref.clone(),
                    patch: TrackPatch { mute: Some(!ch.mute), ..Default::default() },
                }));
            }
            if b(ui, ch.solo, "S", theme::success(), tr("Solo")).clicked() {
                acts.push(MAct::Cmd(SeqCommand::SetTrack {
                    track: tref.clone(),
                    patch: TrackPatch { solo: Some(!ch.solo), ..Default::default() },
                }));
            }
            if tt.kind.has_clips()
                && b(ui, tt.arm, "R", theme::danger(), tr("Kayda hazırla")).clicked()
            {
                acts.push(MAct::Cmd(SeqCommand::SetTrack {
                    track: tref.clone(),
                    patch: TrackPatch { arm: Some(!tt.arm), ..Default::default() },
                }));
            }
        });
    }
    // Fader + ölçer
    let fh =
        (strip_h - 150.0 - (ch.inserts.len() + ch.sends.len()) as f32 * 20.0).clamp(60.0, 220.0);
    let mut db = ch.volume_db;
    ui.horizontal(|ui| {
        let r = widgets::fader(ui, &mut db, fh).on_hover_text(format!("{:+.1} dB", ch.volume_db));
        if r.changed() {
            acts.push(MAct::Live { track: tid, what: Live::Volume, value: db });
        }
        crate::panels::mixer::meter(ui, level, fh);
    });
    let peak = regina_audio::gain_to_db(level.0.max(level.1));
    ui.label(
        RichText::new(format!(
            "{:+.1} dB  {}",
            ch.volume_db,
            if peak > -90.0 { format!("{peak:.0}") } else { "−∞".into() }
        ))
        .size(theme::SIZE_CAPTION)
        .monospace()
        .color(if peak > -0.5 { theme::danger() } else { theme::text_dim() }),
    );
}
