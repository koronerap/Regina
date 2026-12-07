//! Ses mikseri paneli: track şeritleri, bus'lar, ana çıkış, efekt zincirleri ve
//! ses yüksekliği (LUFS) ölçümü / normalleştirme.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use crossbeam_channel::Receiver;
use egui::{Color32, Rect, RichText, Sense, Ui, pos2, vec2};
use regina_audio::loudness::{LoudnessMeter, LoudnessReport, TARGETS, normalization_gain};
use regina_audio::{Mixer, gain_to_db};
use regina_core::*;
use std::collections::HashMap;
use std::sync::Arc;

/// Mikser paneli durumu.
pub struct MixerState {
    pub target: f32,
    pub report: Option<LoudnessReport>,
    job: Option<Receiver<LoudnessReport>>,
    /// Görsel tepe tutma (azalan).
    hold: HashMap<u64, (f32, f32)>,
    /// Taranmış CLAP eklentileri.
    pub plugins: Vec<regina_audio::clap::PluginInfo>,
    pub scanned: bool,
}

impl Default for MixerState {
    fn default() -> Self {
        MixerState {
            target: -14.0,
            report: None,
            job: None,
            hold: HashMap::new(),
            plugins: Vec::new(),
            scanned: false,
        }
    }
}

/// Sekansın tamamını çevrimdışı miksleyip ses yüksekliğini ölçer.
pub fn measure_loudness(
    project: &Project,
    sources: &dyn regina_audio::PcmSource,
    rate: u32,
) -> LoudnessReport {
    let mut mixer = Mixer::new();
    let mut meter = LoudnessMeter::new(rate);
    let end = project.sequence.duration();
    let block = (rate / 10) as usize;
    let mut buf = vec![0f32; block * 2];
    let mut t = Time::ZERO;
    while t < end {
        mixer.mix(project, sources, t, &mut buf, rate);
        meter.push(&buf);
        t += Time::from_samples(block as i64, rate);
    }
    meter.report()
}

/// Ses efekti zinciri düzenleyicisi. Değişirse true.
pub(crate) fn effects_ui(
    ui: &mut Ui,
    chain: &mut Vec<AudioEffect>,
    id: u64,
    plugins: &[regina_audio::clap::PluginInfo],
) -> bool {
    let mut changed = false;
    let mut remove = None;
    for (i, e) in chain.iter_mut().enumerate() {
        ui.push_id(("afx", id, i), |ui| {
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut e.enabled, "").on_hover_text(tr("Etkin")).changed();
                let name = match (&e.kind, &e.plugin) {
                    (AudioEffectKind::Plugin, Some((_, pid))) => pid.clone(),
                    (k, _) => tr(k.label()).to_string(),
                };
                ui.menu_button(RichText::new(name).small(), |ui| {
                    for p in e.kind.params() {
                        let v = e.params.entry(p.key.to_string()).or_insert(p.default);
                        let r = ui.add(egui::Slider::new(v, p.min..=p.max).text(tr(p.label)));
                        changed |= r.changed();
                    }
                });
                if crate::widgets::icon_small(ui, icons::CLOSE, tr("Kaldır")).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        chain.remove(i);
        changed = true;
    }
    ui.menu_button(RichText::new(format!("+ {}", tr("Efekt"))).small(), |ui| {
        for k in AudioEffectKind::BUILTIN {
            if ui.button(tr(k.label())).clicked() {
                chain.push(AudioEffect::new(k));
                changed = true;
                ui.close();
            }
        }
        if !plugins.is_empty() {
            ui.separator();
            ui.label(RichText::new(tr("CLAP eklentileri")).small().color(theme::text_dim()));
            for p in plugins {
                if ui
                    .button(&p.name)
                    .on_hover_text(format!("{}\n{}", p.vendor, p.path.display()))
                    .clicked()
                {
                    let mut e = AudioEffect::new(AudioEffectKind::Plugin);
                    e.plugin = Some((p.path.clone(), p.id.clone()));
                    chain.push(e);
                    changed = true;
                    ui.close();
                }
            }
        }
    });
    changed
}

/// Dikey seviye göstergesi.
pub(crate) fn meter(ui: &mut Ui, level: (f32, f32), height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, height), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2, theme::bg_0());
    for (i, v) in [level.0, level.1].iter().enumerate() {
        let db = gain_to_db(*v).max(-60.0);
        let f = (db + 60.0) / 66.0;
        let x0 = rect.left() + 1.0 + i as f32 * 6.5;
        let bar = Rect::from_min_max(
            pos2(x0, rect.bottom() - rect.height() * f),
            pos2(x0 + 5.5, rect.bottom()),
        );
        let col = if db > -1.0 {
            theme::danger()
        } else if db > -9.0 {
            theme::warning()
        } else {
            theme::success()
        };
        p.rect_filled(bar, 1, col);
    }
    // 0 dB çizgisi
    let y0 = rect.bottom() - rect.height() * (60.0 / 66.0);
    p.hline(rect.x_range(), y0, egui::Stroke::new(1.0, Color32::from_gray(140)));
}

enum StripTarget {
    Track(TrackId),
    Bus(BusId),
    Master,
}

impl ReginaApp {
    pub(crate) fn mixer_ui(&mut self, ui: &mut Ui) {
        // Ölçüm işi
        if let Some(rx) = &self.mixer.job {
            if let Ok(r) = rx.try_recv() {
                self.mixer.report = Some(r);
                self.mixer.job = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        let live = self.playback.track_levels();
        // Tepe tutma: yavaş düşüş
        for (k, v) in self.mixer.hold.iter_mut() {
            let n = live.get(k).copied().unwrap_or((0.0, 0.0));
            *v = (n.0.max(v.0 * 0.9), n.1.max(v.1 * 0.9));
        }
        for (k, v) in &live {
            self.mixer.hold.entry(*k).or_insert(*v);
        }
        if self.playback.is_playing() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        }
        if !self.mixer.scanned {
            let r = ui
                .add(
                    egui::Button::new(
                        RichText::new(tr("CLAP eklentileri: Ayarlar → Performans'ta tarayın"))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    )
                    .frame(false),
                )
                .on_hover_text(tr("Standart CLAP klasörlerindeki eklentileri yükleyip listeler"));
            if r.clicked() {
                self.dialogs.preferences = true;
                self.dialogs.settings_cat = crate::settings_ui::SettingsCat::Performance;
            }
        }
        let plugins = self.mixer.plugins.clone();
        let mut project_changed: Option<Sequence> = None;
        let mut seq = self.ed.project.sequence.clone();
        if crate::widgets::add_icon_button(ui, icons::MIXER, tr("Alt miks (bus) ekle")).clicked() {
            let n = seq.buses.len() + 1;
            seq.buses.push(Bus::new(format!("Bus {n}")));
            project_changed = Some(seq.clone());
        }
        let buses: Vec<(BusId, String)> =
            seq.buses.iter().map(|b| (b.id, b.name.clone())).collect();
        let strip_h = (ui.available_height() - 140.0).clamp(90.0, 260.0);
        egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let mut targets: Vec<StripTarget> =
                    seq.audio_tracks.iter().map(|t| StripTarget::Track(t.id)).collect();
                targets.extend(seq.buses.iter().map(|b| StripTarget::Bus(b.id)));
                targets.push(StripTarget::Master);
                for target in targets {
                    let key = match &target {
                        StripTarget::Track(id) => id.as_u64(),
                        StripTarget::Bus(id) => id.as_u64(),
                        StripTarget::Master => regina_audio::mixer::MASTER_LEVEL_KEY,
                    };
                    let level = self.mixer.hold.get(&key).copied().unwrap_or((0.0, 0.0));
                    egui::Frame::new()
                        .fill(match target {
                            StripTarget::Master => theme::bg_3(),
                            StripTarget::Bus(_) => Color32::from_rgb(0x2a, 0x2e, 0x3a),
                            _ => theme::bg_2(),
                        })
                        .corner_radius(4)
                        .inner_margin(6)
                        .show(ui, |ui| {
                            ui.set_width(112.0);
                            ui.vertical(|ui| {
                                let changed = match &target {
                                    StripTarget::Track(id) => {
                                        let Some(t) = seq.track_mut(*id) else { return };
                                        let mut c = false;
                                        c |= ui
                                            .add(
                                                egui::TextEdit::singleline(&mut t.name)
                                                    .font(egui::FontId::new(
                                                        theme::SIZE_BODY,
                                                        theme::semibold(),
                                                    ))
                                                    .frame(egui::Frame::NONE)
                                                    .desired_width(f32::INFINITY),
                                            )
                                            .on_hover_text(tr(
                                                "Kanal adını değiştirmek için tıklayın",
                                            ))
                                            .changed();
                                        ui.horizontal(|ui| {
                                            c |= ui
                                                .toggle_value(
                                                    &mut t.muted,
                                                    RichText::new(icons::MUTE),
                                                )
                                                .on_hover_text(tr("Sessiz"))
                                                .accessible_name(tr("Sessiz"))
                                                .changed();
                                            c |= ui
                                                .toggle_value(
                                                    &mut t.solo,
                                                    RichText::new(icons::SOLO),
                                                )
                                                .on_hover_text(tr("Solo"))
                                                .accessible_name(tr("Solo"))
                                                .changed();
                                        });
                                        ui.horizontal(|ui| {
                                            c |= crate::widgets::fader(
                                                ui,
                                                &mut t.volume_db,
                                                strip_h.min(140.0),
                                            )
                                            .on_hover_text(format!("{:+.1} dB", t.volume_db))
                                            .accessible_name(format!(
                                                "{} {}",
                                                t.name,
                                                tr("Ses seviyesi")
                                            ))
                                            .changed();
                                            meter(ui, level, strip_h.min(120.0));
                                        });
                                        ui.label(
                                            RichText::new(format!("{:+.1} dB", t.volume_db))
                                                .small()
                                                .monospace(),
                                        );
                                        c |= crate::widgets::pan_knob(ui, &mut t.pan)
                                            .on_hover_text(tr("Pan"))
                                            .accessible_name(format!("{} Pan", t.name))
                                            .changed();
                                        let cur = t
                                            .bus
                                            .and_then(|b| buses.iter().find(|x| x.0 == b))
                                            .map(|x| x.1.clone());
                                        egui::ComboBox::from_id_salt(("bus-route", key))
                                            .width(96.0)
                                            .selected_text(
                                                cur.unwrap_or_else(|| tr("Ana çıkış").to_string()),
                                            )
                                            .show_ui(ui, |ui| {
                                                c |= ui
                                                    .selectable_value(
                                                        &mut t.bus,
                                                        None,
                                                        tr("Ana çıkış"),
                                                    )
                                                    .changed();
                                                for (bid, name) in &buses {
                                                    c |= ui
                                                        .selectable_value(
                                                            &mut t.bus,
                                                            Some(*bid),
                                                            name,
                                                        )
                                                        .changed();
                                                }
                                            })
                                            .response
                                            .accessible_name(format!("{} {}", t.name, tr("Çıkış")));
                                        c |= effects_ui(ui, &mut t.audio_effects, key, &plugins);
                                        c
                                    }
                                    StripTarget::Bus(id) => {
                                        let Some(b) = seq.buses.iter_mut().find(|b| b.id == *id)
                                        else {
                                            return;
                                        };
                                        let mut c = false;
                                        c |= ui
                                            .add(
                                                egui::TextEdit::singleline(&mut b.name)
                                                    .desired_width(100.0),
                                            )
                                            .accessible_name(tr("Bus adı"))
                                            .changed();
                                        c |= ui
                                            .toggle_value(&mut b.muted, RichText::new(icons::MUTE))
                                            .on_hover_text(tr("Sessiz"))
                                            .accessible_name(tr("Sessiz"))
                                            .changed();
                                        ui.horizontal(|ui| {
                                            c |= crate::widgets::fader(
                                                ui,
                                                &mut b.volume_db,
                                                strip_h.min(140.0),
                                            )
                                            .accessible_name(format!(
                                                "{} {}",
                                                b.name,
                                                tr("Ses seviyesi")
                                            ))
                                            .changed();
                                            meter(ui, level, strip_h.min(120.0));
                                        });
                                        ui.label(
                                            RichText::new(format!("{:+.1} dB", b.volume_db))
                                                .small()
                                                .monospace(),
                                        );
                                        c |= crate::widgets::pan_knob(ui, &mut b.pan)
                                            .accessible_name(format!("{} Pan", b.name))
                                            .changed();
                                        c |= effects_ui(ui, &mut b.effects, key, &plugins);
                                        if ui.small_button(tr("Bus'ı sil")).clicked() {
                                            let bid = b.id;
                                            seq.buses.retain(|x| x.id != bid);
                                            for t in &mut seq.audio_tracks {
                                                if t.bus == Some(bid) {
                                                    t.bus = None;
                                                }
                                            }
                                            c = true;
                                        }
                                        c
                                    }
                                    StripTarget::Master => {
                                        let mut c = false;
                                        ui.label(RichText::new(tr("Ana çıkış")).strong());
                                        ui.horizontal(|ui| {
                                            c |= crate::widgets::fader(
                                                ui,
                                                &mut seq.master.volume_db,
                                                strip_h.min(140.0),
                                            )
                                            .accessible_name(tr("Ana çıkış seviyesi"))
                                            .changed();
                                            meter(ui, level, strip_h.min(120.0));
                                        });
                                        ui.label(
                                            RichText::new(format!(
                                                "{:+.1} dB",
                                                seq.master.volume_db
                                            ))
                                            .small()
                                            .monospace(),
                                        );
                                        c |= effects_ui(ui, &mut seq.master.effects, key, &plugins);
                                        c
                                    }
                                };
                                if changed {
                                    project_changed = Some(seq.clone());
                                }
                            });
                        });
                }
            });
        });
        if let Some(s) = project_changed {
            self.ed.apply_coalesced(tr("Mikser"), 0x4d49_5845, move |p| {
                p.sequence.buses = s.buses;
                p.sequence.master = s.master;
                for t in &mut p.sequence.audio_tracks {
                    if let Some(n) = s.audio_tracks.iter().find(|x| x.id == t.id) {
                        t.volume_db = n.volume_db;
                        t.pan = n.pan;
                        t.muted = n.muted;
                        t.solo = n.solo;
                        t.bus = n.bus;
                        t.audio_effects = n.audio_effects.clone();
                    }
                }
            });
        }
        ui.separator();
        self.loudness_ui(ui);
    }

    fn loudness_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("Ses yüksekliği")).strong());
            let busy = self.mixer.job.is_some();
            if ui.add_enabled(!busy, egui::Button::new(tr("Ölç"))).clicked() {
                self.start_loudness_measure();
            }
            if busy {
                ui.spinner();
            }
            if let Some(r) = self.mixer.report {
                let fmt = |v: f64| if v.is_finite() { format!("{v:.1}") } else { "−∞".into() };
                ui.label(
                    RichText::new(format!(
                        "{} LUFS · LRA {} LU · {} dBTP",
                        fmt(r.integrated),
                        fmt(r.range),
                        fmt(r.true_peak)
                    ))
                    .monospace(),
                );
            }
            ui.separator();
            let label = TARGETS
                .iter()
                .find(|(_, v)| (*v - self.mixer.target).abs() < 0.01)
                .map(|(n, v)| format!("{} ({v} LUFS)", tr(n)))
                .unwrap_or_else(|| format!("{} LUFS", self.mixer.target));
            egui::ComboBox::from_id_salt("loudness-target")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (n, v) in TARGETS {
                        ui.selectable_value(
                            &mut self.mixer.target,
                            v,
                            format!("{} ({v} LUFS)", tr(n)),
                        );
                    }
                })
                .response
                .accessible_name(tr("Hedef ses yüksekliği"));
            let can = self.mixer.report.is_some_and(|r| r.integrated.is_finite());
            if ui
                .add_enabled(can, egui::Button::new(tr("Hedefe normalleştir")))
                .on_hover_text(tr(
                    "Ana çıkış kazancını hedefe ayarlar (gerçek tepe −1 dBTP'yi aşmaz)",
                ))
                .clicked()
            {
                if let Some(r) = self.mixer.report {
                    let g = normalization_gain(&r, self.mixer.target as f64, -1.0) as f32;
                    self.ed.apply(tr("Ses yüksekliğini normalleştir"), |p| {
                        p.sequence.master.volume_db =
                            (p.sequence.master.volume_db + g).clamp(-60.0, 24.0);
                        Ok(())
                    });
                    self.mixer.report = Some(LoudnessReport {
                        integrated: r.integrated + g as f64,
                        range: r.range,
                        true_peak: r.true_peak + g as f64,
                    });
                }
            }
        });
    }

    /// Arka planda ölçümü başlatır.
    pub(crate) fn start_loudness_measure(&mut self) {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let project = self.ed.arc();
        let store: Arc<regina_engine::MediaStore> = self.store.clone();
        let rate = project.settings.sample_rate;
        for a in project.media.iter().filter(|a| a.has_audio() && !a.missing) {
            store.ensure(a);
        }
        std::thread::Builder::new()
            .name("regina-loudness".into())
            .spawn(move || {
                let r = measure_loudness(&project, store.as_ref(), rate);
                let _ = tx.send(r);
            })
            .ok();
        self.mixer.job = Some(rx);
    }
}
