//! DAW iletişim kutuları: yeni oturum, ses cihazı, dışa aktarma (karışım / stem), insert ayarları,
//! kanal adı ve kapatma onayı. Dışa aktarma arka planda çalışır.

use super::plugin_factory;
use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use crate::theme;
use crate::widgets;
use egui::RichText;
use regina_core::{AudioEffectKind, EffectId};
use regina_seq::command::{InsertPatch, SeqCommand};
use regina_seq::device::DeviceConfig;
use regina_seq::{Session, TrackId};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Dışa aktarma aralığı.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportRange {
    Session,
    Selection,
    Loop,
}

/// Dışa aktarma biçimi (uzantı).
pub const EXPORT_FORMATS: [(&str, &str); 5] = [
    ("wav", "WAV 24 bit"),
    ("flac", "FLAC (kayıpsız)"),
    ("mp3", "MP3"),
    ("m4a", "AAC (.m4a)"),
    ("ogg", "Opus (.ogg)"),
];

pub enum DawDialog {
    NewSession {
        name: String,
        rate: u32,
        bpm: f64,
        num: u8,
        den: u8,
    },
    AudioSettings {
        cfg: DeviceConfig,
        hosts: Vec<String>,
        outputs: Vec<String>,
        inputs: Vec<String>,
        /// MIDI giriş cihazları
        midis: Vec<String>,
    },
    Export {
        stems: bool,
        range: ExportRange,
        ext: &'static str,
        tail: f64,
        bypass_master: bool,
    },
    ConfirmClose {
        index: usize,
        quit: bool,
    },
    /// `track` yoksa master.
    InsertEditor {
        track: Option<TrackId>,
        insert: EffectId,
    },
    RenameTrack {
        track: TrackId,
        name: String,
    },
}

impl DawDialog {
    pub fn new_session() -> Self {
        DawDialog::NewSession {
            name: tr("Adsız oturum").to_string(),
            rate: 48_000,
            bpm: 120.0,
            num: 4,
            den: 4,
        }
    }

    pub fn audio_settings(prefs: &crate::prefs::Prefs) -> Self {
        let cfg = prefs.daw_audio.clone();
        let (hosts, outputs, inputs, midis) = if cfg!(test) {
            (Vec::new(), Vec::new(), Vec::new(), Vec::new())
        } else {
            let h = cfg.host.as_deref();
            (
                regina_seq::device::hosts(),
                regina_seq::device::outputs(h),
                regina_seq::device::inputs(h),
                regina_seq::midi_io::inputs(),
            )
        };
        DawDialog::AudioSettings { cfg, hosts, outputs, inputs, midis }
    }
}

/// Süren dışa aktarma.
pub struct ExportJob {
    pub progress: Arc<AtomicU32>,
    pub cancel: Arc<AtomicBool>,
    pub rx: std::sync::mpsc::Receiver<Result<Vec<PathBuf>, String>>,
    pub label: String,
    /// Bitince karışım video projesine yerleştirilir / güncellenir.
    pub to_video: bool,
}

impl ExportJob {
    pub fn fraction(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }
}

/// Arka planda karışımı ya da stem'leri yazar.
pub fn start_export(
    s: Session,
    target: PathBuf,
    stems: bool,
    ext: &str,
    range: Option<(i64, i64)>,
    tail: i64,
    bypass_master: bool,
) -> ExportJob {
    let progress = Arc::new(AtomicU32::new(0f32.to_bits()));
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let (p2, c2) = (progress.clone(), cancel.clone());
    let ext = ext.to_string();
    let label = if stems {
        tr("Stem'ler dışa aktarılıyor").to_string()
    } else {
        tr("Karışım dışa aktarılıyor").to_string()
    };
    std::thread::spawn(move || {
        let cb = |f: f32| {
            p2.store(f.to_bits(), Ordering::Relaxed);
            !c2.load(Ordering::Relaxed)
        };
        let opts = regina_seq::render::RenderOpts {
            plugins: Some(plugin_factory()),
            only: None,
            bypass_master,
            tail,
            progress: Some(&cb),
        };
        let res = if stems {
            regina_seq::render::export_stems(&s, &target, &ext, range, None, &opts)
                .map(|r| r.unwrap_or_default())
        } else {
            regina_seq::render::export_mix(&s, &target, range, &opts)
                .map(|ok| if ok { vec![target.clone()] } else { Vec::new() })
        };
        let _ = tx.send(res);
    });
    ExportJob { progress, cancel, rx, label, to_video: false }
}

impl ReginaApp {
    pub(crate) fn daw_export_dialog(&mut self, stems: bool) {
        let has_sel = self.daw.tab().is_some_and(|t| t.time_sel.is_some());
        self.daw.dialog = Some(DawDialog::Export {
            stems,
            range: if has_sel { ExportRange::Selection } else { ExportRange::Session },
            ext: "wav",
            tail: 2.0,
            bypass_master: false,
        });
    }

    /// Karışımı videoya yerleştir: oturum arka planda WAV'a işlenir, bitince video projesine
    /// eklenir (ilk kez) ya da oradaki varlık güncellenir.
    pub(crate) fn daw_mix_to_video(&mut self) {
        if self.daw.export.is_some() {
            self.toasts.info(tr("Bir dışa aktarma zaten sürüyor"));
            return;
        }
        let Some(path) = self.daw_mix_path() else { return };
        if let Some(d) = path.parent()
            && let Err(e) = std::fs::create_dir_all(d)
        {
            self.toasts.error(format!("{}: {e}", tr("Dışa aktarılamadı")));
            return;
        }
        let Some(tab) = self.daw.tab() else { return };
        let s = tab.session.clone();
        let tail = s.samples(2.0);
        let mut job = start_export(s, path, false, "wav", None, tail, false);
        job.to_video = true;
        job.label = tr("Karışım videoya hazırlanıyor").to_string();
        self.daw.export = Some(job);
    }

    /// Dışa aktarma işini izler.
    pub(crate) fn poll_daw_export(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.daw.export else { return };
        let to_video = job.to_video;
        match job.rx.try_recv() {
            Ok(Ok(files)) => {
                self.daw.export = None;
                if to_video && files.len() == 1 {
                    self.place_mix_in_video(&files[0]);
                } else if files.is_empty() {
                    self.toasts.info(tr("Dışa aktarma iptal edildi"));
                } else if files.len() == 1 {
                    self.toasts.success(format!(
                        "{} {}",
                        tr("Dışa aktarıldı:"),
                        files[0].display()
                    ));
                } else {
                    self.toasts.success(format!("{} {}", files.len(), tr("stem dışa aktarıldı")));
                }
            }
            Ok(Err(e)) => {
                self.daw.export = None;
                self.toasts.error(format!("{}: {}", tr("Dışa aktarılamadı"), tr_str(&e)));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.daw.export = None;
                self.toasts.error(tr("Dışa aktarma beklenmedik biçimde durdu"));
            }
        }
    }

    pub(crate) fn daw_dialogs_ui(&mut self, ctx: &egui::Context) {
        // Dışa aktarma ilerlemesi
        if let Some(job) = &self.daw.export {
            let f = job.fraction();
            let label = job.label.clone();
            let mut cancel = false;
            egui::Modal::new(egui::Id::unique("daw-export-progress")).show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(RichText::new(label).size(theme::SIZE_HEADING).family(theme::semibold()));
                ui.add_space(theme::SPACE_4);
                ui.add(egui::ProgressBar::new(f).show_percentage());
                widgets::dialog_footer(ui, |ui| {
                    if ui.button(tr("İptal")).clicked() {
                        cancel = true;
                    }
                });
            });
            if cancel {
                job.cancel.store(true, Ordering::Relaxed);
            }
        }
        let Some(mut dlg) = self.daw.dialog.take() else { return };
        let mut result: Option<bool> = None;
        let mut confirm_choice: Option<u8> = None;
        let title = match &dlg {
            DawDialog::NewSession { .. } => tr("Yeni ses oturumu").to_string(),
            DawDialog::AudioSettings { .. } => tr("Ses cihazı").to_string(),
            DawDialog::Export { stems: false, .. } => tr("Karışımı dışa aktar").to_string(),
            DawDialog::Export { stems: true, .. } => tr("Stem'leri dışa aktar").to_string(),
            DawDialog::ConfirmClose { .. } => tr("Kaydedilmemiş değişiklikler var").to_string(),
            DawDialog::InsertEditor { .. } => tr("Efekt ayarları").to_string(),
            DawDialog::RenameTrack { .. } => tr("Kanalı yeniden adlandır").to_string(),
        };
        let close_name = match &dlg {
            DawDialog::ConfirmClose { index, .. } => {
                self.daw.tabs.get(*index).map(|t| t.title()).unwrap_or_default()
            }
            _ => String::new(),
        };
        let (has_sel, has_loop) = self
            .daw
            .tab()
            .map(|t| (t.time_sel.is_some(), t.session.loop_range.is_some()))
            .unwrap_or((false, false));
        // Insert penceresi için veriler
        let mut insert_cmds: Vec<SeqCommand> = Vec::new();
        let mut insert_live: Option<(Option<TrackId>, EffectId, String, f32)> = None;
        let insert_info = match &dlg {
            DawDialog::InsertEditor { track, insert } => self.daw_insert_info(*track, *insert),
            _ => None,
        };
        let modal = egui::Modal::new(egui::Id::unique("daw-dialog")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(&title).size(theme::SIZE_HEADING).family(theme::semibold()));
            ui.add_space(theme::SPACE_4);
            match &mut dlg {
                DawDialog::NewSession { name, rate, bpm, num, den } => {
                    widgets::row(ui, tr("Ad"), |ui| {
                        ui.add(egui::TextEdit::singleline(name).desired_width(220.0));
                    });
                    widgets::row(ui, tr("Örnekleme hızı"), |ui| {
                        egui::ComboBox::from_id_salt("daw-new-rate").selected_text(format!("{rate} Hz")).show_ui(ui, |ui| {
                            for r in [44_100u32, 48_000, 88_200, 96_000] {
                                ui.selectable_value(rate, r, format!("{r} Hz"));
                            }
                        });
                    });
                    widgets::row(ui, tr("Tempo"), |ui| {
                        ui.add(widgets::dv(bpm).range(10.0..=999.0).speed(0.2).suffix(" BPM"));
                    });
                    widgets::row(ui, tr("Ölçü"), |ui| {
                        ui.add(egui::DragValue::new(num).range(1..=32));
                        ui.label("/");
                        egui::ComboBox::from_id_salt("daw-new-den").width(50.0).selected_text(den.to_string()).show_ui(ui, |ui| {
                            for d in [2u8, 4, 8, 16] {
                                ui.selectable_value(den, d, d.to_string());
                            }
                        });
                    });
                    ui.label(
                        RichText::new(tr("Bir ses kanalıyla başlar. Ses dosyalarını kanallara sürükleyip bırakabilirsiniz."))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                }
                DawDialog::AudioSettings { cfg, hosts, outputs, inputs, midis } => {
                    let def = tr("Varsayılan").to_string();
                    let mut host_changed = false;
                    widgets::row(ui, tr("Sürücü"), |ui| {
                        egui::ComboBox::from_id_salt("daw-host").selected_text(cfg.host.clone().unwrap_or(def.clone())).show_ui(ui, |ui| {
                            host_changed |= ui.selectable_value(&mut cfg.host, None, &def).changed();
                            for h in hosts.iter() {
                                host_changed |= ui.selectable_value(&mut cfg.host, Some(h.clone()), h).changed();
                            }
                        });
                    });
                    if host_changed && !cfg!(test) {
                        *outputs = regina_seq::device::outputs(cfg.host.as_deref());
                        *inputs = regina_seq::device::inputs(cfg.host.as_deref());
                        cfg.output = None;
                        cfg.input = None;
                    }
                    widgets::row(ui, tr("Çıkış"), |ui| {
                        egui::ComboBox::from_id_salt("daw-out-dev").width(240.0).selected_text(cfg.output.clone().unwrap_or(def.clone())).show_ui(ui, |ui| {
                            ui.selectable_value(&mut cfg.output, None, &def);
                            for o in outputs.iter() {
                                ui.selectable_value(&mut cfg.output, Some(o.clone()), o);
                            }
                        });
                    });
                    widgets::row(ui, tr("Giriş"), |ui| {
                        ui.checkbox(&mut cfg.use_input, tr("Kayıt / izleme için aç"));
                    });
                    if cfg.use_input {
                        widgets::row(ui, tr("Giriş cihazı"), |ui| {
                            egui::ComboBox::from_id_salt("daw-in-dev").width(240.0).selected_text(cfg.input.clone().unwrap_or(def.clone())).show_ui(ui, |ui| {
                                ui.selectable_value(&mut cfg.input, None, &def);
                                for o in inputs.iter() {
                                    ui.selectable_value(&mut cfg.input, Some(o.clone()), o);
                                }
                            });
                        });
                    }
                    widgets::row(ui, tr("MIDI girişi"), |ui| {
                        let none = tr("Yok").to_string();
                        egui::ComboBox::from_id_salt("daw-midi-in")
                            .width(240.0)
                            .selected_text(cfg.midi_input.clone().unwrap_or(none.clone()))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut cfg.midi_input, None, &none);
                                for m in midis.iter() {
                                    ui.selectable_value(&mut cfg.midi_input, Some(m.clone()), m);
                                }
                            });
                        if widgets::icon_button(ui, crate::icons::REFRESH, tr("Cihazları yeniden tara"))
                            .clicked()
                            && !cfg!(test)
                        {
                            *midis = regina_seq::midi_io::inputs();
                        }
                    });
                    widgets::row(ui, tr("Tampon"), |ui| {
                        let cur = cfg.buffer.map(|b| format!("{b}")).unwrap_or(def.clone());
                        egui::ComboBox::from_id_salt("daw-buf").selected_text(cur).show_ui(ui, |ui| {
                            ui.selectable_value(&mut cfg.buffer, None, &def);
                            for b in [64u32, 128, 256, 512, 1024, 2048] {
                                ui.selectable_value(&mut cfg.buffer, Some(b), b.to_string());
                            }
                        });
                    });
                    ui.label(
                        RichText::new(tr("Küçük tampon gecikmeyi azaltır ama işlemciyi zorlar. Ses kesilirse tamponu büyütün."))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                    if let Some(a) = &self.daw.audio {
                        ui.label(
                            RichText::new(format!(
                                "{}: {} / {} · {} Hz · {} {}",
                                tr("Açık cihaz"),
                                a.device.host,
                                a.device.output,
                                a.device.rate,
                                tr("tampon"),
                                a.device.buffer.map(|b| b.to_string()).unwrap_or_else(|| tr("varsayılan").to_string())
                            ))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_faint()),
                        );
                    }
                }
                DawDialog::Export { stems, range, ext, tail, bypass_master } => {
                    widgets::row(ui, tr("Aralık"), |ui| {
                        ui.selectable_value(range, ExportRange::Session, tr("Bütün oturum"));
                        ui.add_enabled_ui(has_sel, |ui| ui.selectable_value(range, ExportRange::Selection, tr("Zaman seçimi")));
                        ui.add_enabled_ui(has_loop, |ui| ui.selectable_value(range, ExportRange::Loop, tr("Döngü")));
                    });
                    widgets::row(ui, tr("Biçim"), |ui| {
                        let cur = EXPORT_FORMATS.iter().find(|f| f.0 == *ext).map(|f| tr(f.1)).unwrap_or("WAV");
                        egui::ComboBox::from_id_salt("daw-exp-fmt").selected_text(cur).show_ui(ui, |ui| {
                            for (e, l) in EXPORT_FORMATS {
                                ui.selectable_value(ext, e, tr(l));
                            }
                        });
                    });
                    widgets::row(ui, tr("Kuyruk"), |ui| {
                        ui.add(widgets::dv(tail).range(0.0..=30.0).speed(0.1).suffix(" sn"))
                            .on_hover_text(tr("Sondan sonra yankı ve gecikme kuyruklarının sönmesi için eklenen süre"));
                    });
                    if *stems {
                        widgets::row(ui, tr("Master"), |ui| {
                            ui.checkbox(bypass_master, tr("Master efektlerini atla"));
                        });
                        ui.label(
                            RichText::new(tr("Her kanal (klasörler hariç) ayrı dosyaya yazılır; dosya adı oturum ve kanal adıdır."))
                                .size(theme::SIZE_SMALL)
                                .color(theme::text_dim()),
                        );
                    }
                }
                DawDialog::ConfirmClose { .. } => {
                    ui.label(
                        RichText::new(format!("{} \"{}\"", tr("Kaydetmezseniz son kayıttan sonraki değişiklikler kaybolur:"), close_name))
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
                DawDialog::RenameTrack { name, .. } => {
                    let r = ui
                        .add(egui::TextEdit::singleline(name).desired_width(300.0))
                        .accessible_name(tr("Kanal adı"));
                    r.request_focus();
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        result = Some(true);
                    }
                }
                DawDialog::InsertEditor { track, insert } => {
                    let Some(info) = &insert_info else {
                        ui.label(tr("Efekt bulunamadı"));
                        widgets::dialog_footer(ui, |ui| {
                            if ui.button(tr("Kapat")).clicked() {
                                result = Some(false);
                            }
                        });
                        return;
                    };
                    let tref = track.map(|t| t.to_string()).unwrap_or_else(|| "master".into());
                    let iref = insert.0.to_string();
                    ui.label(RichText::new(&info.name).strong());
                    let mut on = info.enabled;
                    if ui.checkbox(&mut on, tr("Etkin")).changed() {
                        insert_cmds.push(SeqCommand::SetInsert { track: tref.clone(), insert: iref.clone(), patch: InsertPatch { enabled: Some(on), ..Default::default() } });
                    }
                    ui.add_space(theme::SPACE_2);
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for (key, label, min, max, v) in &info.params {
                            let mut x = *v;
                            widgets::row(ui, label, |ui| {
                                if ui.add(egui::Slider::new(&mut x, *min..=*max)).changed() {
                                    insert_live = Some((*track, *insert, key.clone(), x));
                                }
                            });
                        }
                        if info.params.is_empty() {
                            ui.label(RichText::new(tr("Bu efektin ayarlanabilir parametresi yok")).color(theme::text_dim()));
                        }
                        if let Some(e) = &info.error {
                            ui.label(RichText::new(tr_str(e)).color(theme::warning()));
                        }
                    });
                    if info.sidechain_capable && track.is_some() {
                        widgets::row(ui, tr("Yan zincir"), |ui| {
                            let cur = info.sidechain.and_then(|id| info.tracks.iter().find(|t| t.0 == id)).map(|t| t.1.clone()).unwrap_or_else(|| tr("Yok").to_string());
                            egui::ComboBox::from_id_salt("daw-sc").selected_text(cur).show_ui(ui, |ui| {
                                if ui.selectable_label(info.sidechain.is_none(), tr("Yok")).clicked() {
                                    insert_cmds.push(SeqCommand::SetInsert { track: tref.clone(), insert: iref.clone(), patch: InsertPatch { sidechain: Some(String::new()), ..Default::default() } });
                                }
                                for (id, n) in &info.tracks {
                                    if Some(*id) == *track {
                                        continue;
                                    }
                                    if ui.selectable_label(info.sidechain == Some(*id), n).clicked() {
                                        insert_cmds.push(SeqCommand::SetInsert { track: tref.clone(), insert: iref.clone(), patch: InsertPatch { sidechain: Some(id.to_string()), ..Default::default() } });
                                    }
                                }
                            });
                        })
                    }
                    if info.latency > 0 {
                        ui.label(RichText::new(format!("{} {} {}", tr("Gecikme:"), info.latency, tr("örnek (telafi edilir)"))).size(theme::SIZE_SMALL).color(theme::text_faint()));
                    }
                    widgets::dialog_footer(ui, |ui| {
                        if widgets::primary_button(ui, tr("Kapat")).clicked() {
                            result = Some(false);
                        }
                    });
                    return;
                }
            }
            widgets::dialog_footer(ui, |ui| {
                let label = match &dlg {
                    DawDialog::NewSession { .. } => tr("Oluştur"),
                    DawDialog::Export { .. } => tr("Dışa aktar…"),
                    DawDialog::AudioSettings { .. } => tr("Uygula"),
                    _ => tr("Tamam"),
                };
                if widgets::primary_button(ui, label).clicked() {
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
        // Insert parametreleri
        for c in insert_cmds {
            let _ = self.daw_run(vec![c]);
        }
        if let Some((track, insert, key, v)) = insert_live
            && let Some(tab) = self.daw.tab_mut()
        {
            let k = 0x1e5e_0000 ^ insert.0.as_u64_pair().0;
            tab.edit("Efekt ayarı", k, |s| {
                let ch = match track {
                    Some(id) => match s.track_mut(id) {
                        Some(t) => &mut t.ch,
                        None => return,
                    },
                    None => &mut s.master,
                };
                if let Some(ins) = ch.inserts.iter_mut().find(|i| i.id() == insert) {
                    ins.effect.params.insert(key, v);
                }
            });
        }

        match dlg {
            DawDialog::ConfirmClose { index, quit } => match confirm_choice {
                Some(0) => {
                    self.activate_daw(Some(index));
                    if self.save_session(false) {
                        self.daw.close(index);
                        if quit {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
                Some(1) => {
                    self.daw.close(index);
                    if quit {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                Some(_) => {}
                None => self.daw.dialog = Some(DawDialog::ConfirmClose { index, quit }),
            },
            DawDialog::NewSession { name, rate, bpm, num, den } => match result {
                Some(true) => {
                    let n = if name.trim().is_empty() {
                        tr("Adsız oturum").to_string()
                    } else {
                        name.trim().to_string()
                    };
                    self.create_session(&n, rate, bpm, num, den);
                }
                Some(false) => {}
                None => self.daw.dialog = Some(DawDialog::NewSession { name, rate, bpm, num, den }),
            },
            DawDialog::AudioSettings { cfg, hosts, outputs, inputs, midis } => match result {
                Some(true) => {
                    let changed = cfg != self.prefs.daw_audio;
                    self.prefs.daw_audio = cfg;
                    if changed {
                        // Yeni ayarlarla bir sonraki çalmada açılır
                        self.daw_stop();
                        self.daw.audio = None;
                        // MIDI klavyesi hemen çalabilsin
                        if self.prefs.daw_audio.midi_input.is_some() {
                            self.daw_ensure_audio(false);
                        }
                    }
                }
                Some(false) => {}
                None => {
                    self.daw.dialog =
                        Some(DawDialog::AudioSettings { cfg, hosts, outputs, inputs, midis })
                }
            },
            DawDialog::Export { stems, range, ext, tail, bypass_master } => match result {
                Some(true) => self.daw_start_export(stems, range, ext, tail, bypass_master),
                Some(false) => {}
                None => {
                    self.daw.dialog =
                        Some(DawDialog::Export { stems, range, ext, tail, bypass_master })
                }
            },
            DawDialog::RenameTrack { track, name } => match result {
                Some(true) => {
                    if !name.trim().is_empty() {
                        self.daw_run1(SeqCommand::SetTrack {
                            track: track.to_string(),
                            patch: regina_seq::command::TrackPatch {
                                name: Some(name.trim().to_string()),
                                ..Default::default()
                            },
                        });
                    }
                }
                Some(false) => {}
                None => self.daw.dialog = Some(DawDialog::RenameTrack { track, name }),
            },
            DawDialog::InsertEditor { track, insert } => match result {
                Some(_) => {}
                None => self.daw.dialog = Some(DawDialog::InsertEditor { track, insert }),
            },
        }
    }

    fn daw_start_export(
        &mut self,
        stems: bool,
        range: ExportRange,
        ext: &'static str,
        tail: f64,
        bypass_master: bool,
    ) {
        if self.daw.export.is_some() {
            self.toasts.info(tr("Bir dışa aktarma zaten sürüyor"));
            return;
        }
        let Some(tab) = self.daw.tab() else { return };
        let s = tab.session.clone();
        let r = match range {
            ExportRange::Session => None,
            ExportRange::Selection => tab.time_sel,
            ExportRange::Loop => s.loop_range,
        };
        let base = regina_wave::file::safe_name(&s.name);
        let target = if stems {
            match crate::fsdialog::FileDialog::new().set_title(tr("Stem klasörü")).pick_folder() {
                Some(d) => d,
                None => return,
            }
        } else {
            let fmt = EXPORT_FORMATS.iter().find(|f| f.0 == ext).map(|f| tr(f.1)).unwrap_or("WAV");
            match crate::fsdialog::FileDialog::new()
                .set_title(tr("Karışımı dışa aktar"))
                .set_file_name(format!("{base}.{ext}"))
                .add_filter(fmt, &[ext])
                .save_file()
            {
                Some(p) => {
                    if p.extension().is_none() {
                        p.with_extension(ext)
                    } else {
                        p
                    }
                }
                None => return,
            }
        };
        let tail = s.samples(tail.max(0.0));
        self.daw.export = Some(start_export(s, target, stems, ext, r, tail, bypass_master));
    }

    /// Insert penceresi için efekt bilgisi.
    fn daw_insert_info(&mut self, track: Option<TrackId>, insert: EffectId) -> Option<InsertInfo> {
        let tab = self.daw.tab()?;
        let s = &tab.session;
        let ch = match track {
            Some(id) => &s.track(id)?.ch,
            None => &s.master,
        };
        let ins = ch.inserts.iter().find(|i| i.id() == insert)?.clone();
        let rate = s.sample_rate;
        let tracks: Vec<(TrackId, String)> =
            s.tracks.iter().map(|t| (t.id, t.name.clone())).collect();
        let mut info = InsertInfo {
            name: tr(ins.effect.kind.label()).to_string(),
            enabled: ins.effect.enabled,
            params: Vec::new(),
            sidechain: ins.sidechain,
            sidechain_capable: matches!(
                ins.effect.kind,
                AudioEffectKind::Compressor | AudioEffectKind::Gate | AudioEffectKind::Plugin
            ),
            tracks,
            latency: 0,
            error: None,
        };
        if ins.effect.kind == AudioEffectKind::Plugin {
            if let Some((p, id)) = &ins.effect.plugin {
                info.name = format!(
                    "{} ({})",
                    id,
                    p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()
                );
            }
            let desc = self
                .daw
                .plugin_params
                .entry(insert)
                .or_insert_with(|| {
                    if cfg!(test) {
                        Err("test".into())
                    } else {
                        regina_seq::plugins::describe(&ins.effect, rate)
                    }
                })
                .clone();
            match desc {
                Ok((params, defaults, latency)) => {
                    info.latency = latency;
                    for (k, p) in params.iter().enumerate() {
                        if p.hidden || p.readonly {
                            continue;
                        }
                        let key = p.key();
                        let v = ins
                            .effect
                            .params
                            .get(&key)
                            .copied()
                            .unwrap_or(defaults.get(k).copied().unwrap_or(p.default) as f32);
                        info.params.push((key, p.name.clone(), p.min as f32, p.max as f32, v));
                    }
                }
                Err(e) => info.error = Some(e),
            }
        } else {
            for p in ins.effect.kind.params() {
                let v = ins.effect.params.get(p.key).copied().unwrap_or(p.default);
                info.params.push((p.key.to_string(), tr(p.label).to_string(), p.min, p.max, v));
            }
        }
        Some(info)
    }
}

/// Insert penceresi verisi.
pub struct InsertInfo {
    pub name: String,
    pub enabled: bool,
    /// (anahtar, ad, en az, en çok, değer)
    pub params: Vec<(String, String, f32, f32, f32)>,
    pub sidechain: Option<TrackId>,
    pub sidechain_capable: bool,
    pub tracks: Vec<(TrackId, String)>,
    pub latency: u32,
    pub error: Option<String>,
}
