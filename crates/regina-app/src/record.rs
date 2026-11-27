//! Ekran kaydı arayüzü: ayarlar, geri sayım, her zaman üstte "Durdur" penceresi ve
//! kayıt bitince dosyaların projeye eklenmesi.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::theme;
use crate::widgets::UiExt;
use crate::widgets::row;
use egui::RichText;
use regina_core::edit;
use regina_core::*;
use regina_engine::record::{CaptureRegion, RecordOptions, Recorder, RecordingResult};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum RegionKind {
    Primary,
    Desktop,
    Custom,
    Window,
}

/// Kayıt penceresiyle paylaşılan durum.
#[derive(Default)]
pub struct RecShared {
    pub stop: AtomicBool,
    /// 0 = geri sayım yok; aksi halde kalan saniye.
    pub countdown: AtomicU64,
    pub elapsed_ms: AtomicU64,
    pub recording: AtomicBool,
}

pub struct RecordState {
    pub open: bool,
    pub region: RegionKind,
    pub custom: (i32, i32, u32, u32),
    pub window_title: String,
    pub windows: Vec<String>,
    pub fps: u32,
    pub draw_cursor: bool,
    pub mic: bool,
    pub system_audio: bool,
    pub cursor_data: bool,
    pub countdown: bool,
    pub minimize: bool,
    pub folder: Option<PathBuf>,
    /// Ekranı kaydet.
    pub screen: bool,
    /// Seçili web kamerası ve bilinen kameralar.
    pub camera: Option<String>,
    pub cameras: Vec<String>,
    cameras_listed: bool,
    recorder: Option<Recorder>,
    countdown_until: Option<Instant>,
    shared: Arc<RecShared>,
}

impl Default for RecordState {
    fn default() -> Self {
        RecordState {
            open: false,
            region: RegionKind::Primary,
            custom: (0, 0, 1280, 720),
            window_title: String::new(),
            windows: Vec::new(),
            fps: 30,
            draw_cursor: true,
            mic: true,
            system_audio: true,
            cursor_data: true,
            countdown: true,
            minimize: true,
            folder: None,
            screen: true,
            camera: None,
            cameras: Vec::new(),
            cameras_listed: false,
            recorder: None,
            countdown_until: None,
            shared: Arc::new(RecShared::default()),
        }
    }
}

impl RecordState {
    pub fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }

    pub fn is_active(&self) -> bool {
        self.recorder.is_some() || self.countdown_until.is_some()
    }

    pub fn elapsed_label(&self) -> String {
        match &self.recorder {
            Some(r) => {
                regina_core::time::format_clock(Time::from_seconds(r.elapsed().as_secs_f64()))
            }
            None => String::new(),
        }
    }

    fn output_dir(&self, project_path: Option<&std::path::Path>) -> PathBuf {
        if let Some(f) = &self.folder {
            return f.clone();
        }
        if let Some(dir) = project_path.and_then(|p| p.parent()) {
            return dir.join("Kayıtlar");
        }
        dirs::video_dir().unwrap_or_else(std::env::temp_dir).join("Regina")
    }
}

impl ReginaApp {
    pub(crate) fn open_record_dialog(&mut self) {
        if !self.record.is_active() {
            self.record.open = true;
            // Kameralar yalnızca listelenir (aygıt açılmaz); testlerde atlanır
            if !self.record.cameras_listed && !cfg!(test) {
                self.record.cameras = regina_engine::record::list_cameras();
                self.record.cameras_listed = true;
            }
        }
    }

    pub(crate) fn record_dialog_ui(&mut self, ctx: &egui::Context) {
        if self.record.is_active() {
            self.record_control_viewport(ctx);
        }
        if !self.record.open {
            return;
        }
        let mut open = true;
        let mut start = false;
        let out_dir = self.record.output_dir(self.ed.path.as_deref());
        crate::widgets::dialog_window(icons::label(icons::RECORD, tr("Ekran kaydı")), ctx)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                let r = &mut self.record;
                // Gruplar: Kaynak, Ses, Seçenekler (8.13)
                let head = |ui: &mut egui::Ui, t: &str| {
                    ui.add_space(theme::SPACE_3);
                    ui.label(RichText::new(t).size(theme::SIZE_HEADING).family(theme::semibold()));
                    ui.add_space(theme::SPACE_1);
                };
                head(ui, tr("Kaynak"));
                ui.checkbox(&mut r.screen, tr("Ekranı kaydet"));
                row(ui, tr("Web kamerası"), |ui| {
                    let label = r.camera.clone().unwrap_or_else(|| tr("Yok").to_string());
                    egui::ComboBox::from_id_salt("record-camera")
                        .width(220.0)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut r.camera, None, tr("Yok"));
                            for c in &r.cameras {
                                ui.selectable_value(&mut r.camera, Some(c.clone()), c);
                            }
                        });
                    if crate::widgets::icon_button(
                        ui,
                        icons::REFRESH,
                        tr("Kamera listesini yenile"),
                    )
                    .clicked()
                    {
                        r.cameras = regina_engine::record::list_cameras();
                        r.cameras_listed = true;
                    }
                });
                if r.camera.is_some() && r.screen {
                    ui.label(
                        RichText::new(tr(
                            "Kamera, ekran kaydının üstüne köşe görüntüsü olarak eklenir",
                        ))
                        .small()
                        .color(theme::text_dim()),
                    );
                }
                row(ui, tr("Alan"), |ui| {
                    let changed = crate::widgets::segmented(
                        ui,
                        &mut r.region,
                        &[
                            (RegionKind::Primary, tr("Birincil ekran")),
                            (RegionKind::Desktop, tr("Tüm ekranlar")),
                            (RegionKind::Custom, tr("Bölge")),
                            (RegionKind::Window, tr("Pencere")),
                        ],
                    );
                    if changed && r.region == RegionKind::Window && r.windows.is_empty() {
                        r.windows = regina_engine::record::list_windows();
                    }
                });
                if r.region == RegionKind::Window {
                    row(ui, "", |ui| {
                        let label = if r.window_title.is_empty() {
                            tr("Pencere seçin").to_string()
                        } else {
                            r.window_title.chars().take(40).collect()
                        };
                        egui::ComboBox::from_id_salt("record-window")
                            .width(260.0)
                            .selected_text(label)
                            .show_ui(ui, |ui| {
                                for t in &r.windows {
                                    let short: String = t.chars().take(60).collect();
                                    ui.selectable_value(&mut r.window_title, t.clone(), short);
                                }
                            });
                        if crate::widgets::icon_button(
                            ui,
                            icons::REFRESH,
                            tr("Pencere listesini yenile"),
                        )
                        .clicked()
                        {
                            r.windows = regina_engine::record::list_windows();
                        }
                    });
                }
                if r.region == RegionKind::Custom {
                    row(ui, "", |ui| {
                        ui.num(egui::DragValue::new(&mut r.custom.0).prefix("x "));
                        ui.num(egui::DragValue::new(&mut r.custom.1).prefix("y "));
                        ui.num(egui::DragValue::new(&mut r.custom.2).range(16..=8192).prefix("G "));
                        ui.num(egui::DragValue::new(&mut r.custom.3).range(16..=8192).prefix("Y "));
                    });
                }
                row(ui, tr("Kare hızı"), |ui| {
                    crate::widgets::segmented(
                        ui,
                        &mut r.fps,
                        &[(15u32, "15 fps"), (30, "30 fps"), (60, "60 fps")],
                    );
                });
                head(ui, tr("Ses"));
                ui.checkbox(&mut r.mic, icons::label(icons::MIC, tr("Mikrofon")));
                ui.checkbox(
                    &mut r.system_audio,
                    icons::label(icons::SYSTEM_AUDIO, tr("Sistem sesi")),
                );
                head(ui, tr("Seçenekler"));
                ui.checkbox(&mut r.draw_cursor, tr("İmleci görüntüye çiz"));
                ui.checkbox(
                    &mut r.cursor_data,
                    tr("İmleç verisini kaydet (vurgu ve tıklama efektleri için)"),
                );
                ui.checkbox(&mut r.countdown, tr("3 saniyelik geri sayım"));
                ui.checkbox(&mut r.minimize, tr("Kayıt sırasında Regina'yı küçült"));
                row(ui, tr("Klasör"), |ui| {
                    ui.label(RichText::new(out_dir.display().to_string()).small());
                    if ui.button(tr("Değiştir…")).clicked() {
                        if let Some(d) = crate::fsdialog::FileDialog::new().pick_folder() {
                            r.folder = Some(d);
                        }
                    }
                });
                crate::widgets::dialog_footer(ui, |ui| {
                    let b = egui::Button::new(
                        RichText::new(icons::label(icons::RECORD, tr("Kaydı başlat")))
                            .family(theme::semibold())
                            .color(egui::Color32::WHITE),
                    )
                    .fill(theme::danger())
                    .min_size(egui::vec2(140.0, theme::metrics().control_h + 4.0));
                    if ui.add(b).clicked() {
                        start = true;
                    }
                    if !r.screen && r.camera.is_none() {
                        ui.label(
                            RichText::new(tr("Ekran ya da kamera seçin")).color(theme::warning()),
                        );
                    }
                });
            });
        if start {
            self.record.open = false;
            self.record.shared = Arc::new(RecShared::default());
            if self.record.countdown {
                self.record.countdown_until = Some(Instant::now() + Duration::from_secs(3));
            } else {
                self.record.countdown_until = Some(Instant::now());
            }
            ctx.request_repaint();
        } else if !open {
            self.record.open = false;
        }
    }

    /// Kayıt sırasında her zaman üstte duran küçük kontrol penceresi.
    fn record_control_viewport(&mut self, ctx: &egui::Context) {
        let shared = self.record.shared.clone();
        if let Some(r) = &self.record.recorder {
            shared.elapsed_ms.store(r.elapsed().as_millis() as u64, Ordering::Relaxed);
        }
        let root = ctx.clone();
        ctx.show_viewport_deferred(
            egui::ViewportId::from_hash_of("regina-record-control"),
            egui::ViewportBuilder::default()
                .with_title("Regina — kayıt")
                .with_inner_size([240.0, 72.0])
                .with_resizable(false)
                .with_always_on_top(),
            move |ui, _class| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        let cd = shared.countdown.load(Ordering::Relaxed);
                        if cd > 0 {
                            ui.label(
                                RichText::new(format!("{cd}…"))
                                    .size(26.0)
                                    .strong()
                                    .color(theme::warning()),
                            );
                        } else {
                            let ms = shared.elapsed_ms.load(Ordering::Relaxed);
                            ui.label(
                                RichText::new(icons::RECORD)
                                    .size(20.0)
                                    .family(icons::fill_family())
                                    .color(theme::danger()),
                            );
                            ui.label(
                                RichText::new(regina_core::time::format_clock(Time::from_millis(
                                    ms as i64,
                                )))
                                .size(20.0)
                                .monospace(),
                            );
                        }
                        if ui
                            .button(
                                RichText::new(icons::label(icons::STOP, tr("Durdur"))).size(16.0),
                            )
                            .clicked()
                        {
                            shared.stop.store(true, Ordering::SeqCst);
                            root.request_repaint();
                        }
                    });
                });
                if ui.ctx().input(|i| i.viewport().close_requested()) {
                    shared.stop.store(true, Ordering::SeqCst);
                    root.request_repaint();
                }
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            },
        );
    }

    /// Her karede (pencere gizliyken de) çağrılır: geri sayım, başlatma, durdurma.
    pub(crate) fn record_poll(&mut self, ctx: &egui::Context) {
        if let Some(until) = self.record.countdown_until {
            let now = Instant::now();
            if now < until {
                let left = (until - now).as_secs_f32().ceil() as u64;
                self.record.shared.countdown.store(left.max(1), Ordering::Relaxed);
                if self.record.shared.stop.swap(false, Ordering::SeqCst) {
                    self.record.countdown_until = None;
                    self.record.shared.countdown.store(0, Ordering::Relaxed);
                }
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            self.record.countdown_until = None;
            self.record.shared.countdown.store(0, Ordering::Relaxed);
            self.start_recording(ctx);
            return;
        }
        if self.record.recorder.is_some() {
            if self.record.shared.stop.swap(false, Ordering::SeqCst) {
                self.stop_recording(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
    }

    fn start_recording(&mut self, ctx: &egui::Context) {
        let r = &self.record;
        let region = match r.region {
            RegionKind::Primary => CaptureRegion::Primary,
            RegionKind::Desktop => CaptureRegion::Desktop,
            RegionKind::Window => CaptureRegion::Window { title: r.window_title.clone() },
            RegionKind::Custom => {
                CaptureRegion::Rect { x: r.custom.0, y: r.custom.1, w: r.custom.2, h: r.custom.3 }
            }
        };
        let stamp = chrono_like_stamp();
        let opts = RecordOptions {
            dir: r.output_dir(self.ed.path.as_deref()),
            name: format!("Kayit_{stamp}"),
            region,
            fps: r.fps,
            draw_cursor: r.draw_cursor,
            mic: r.mic,
            system_audio: r.system_audio,
            cursor_data: r.cursor_data && r.screen,
            screen: r.screen,
            camera: r.camera.clone(),
        };
        if self.playback.is_playing() {
            self.playback.pause();
        }
        match Recorder::start(opts) {
            Ok(rec) => {
                self.record.recorder = Some(rec);
                self.record.shared.recording.store(true, Ordering::Relaxed);
                if self.record.minimize {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Kayıt başlatılamadı"))),
        }
    }

    fn stop_recording(&mut self, ctx: &egui::Context) {
        let Some(rec) = self.record.recorder.take() else { return };
        self.record.shared.recording.store(false, Ordering::Relaxed);
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        match rec.stop() {
            Ok(res) => self.import_recording(res),
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Kayıt tamamlanamadı"))),
        }
    }

    fn import_recording(&mut self, res: RecordingResult) {
        let probe_asset = |p: &PathBuf, cursor: Option<PathBuf>| -> Result<MediaAsset, String> {
            let info = regina_media::probe(p).map_err(|e| format!("{}: {e}", p.display()))?;
            Ok(MediaAsset {
                id: AssetId::new(),
                name: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                path: p.clone(),
                relative_path: None,
                kind: info.kind,
                duration: info.duration,
                video: info.video,
                audio: info.audio,
                file_size: info.file_size,
                proxy: None,
                cursor_track: cursor,
                missing: false,
            })
        };
        let mut screen = None;
        let mut camera = None;
        let mut audio = Vec::new();
        if let Some(p) = &res.video {
            match probe_asset(p, res.cursor.clone()) {
                Ok(a) => screen = Some(a),
                Err(e) => self.toasts.error(e),
            }
        }
        if let Some(p) = &res.camera {
            match probe_asset(p, None) {
                Ok(a) => camera = Some(a),
                Err(e) => self.toasts.error(e),
            }
        }
        for p in &res.audio {
            match probe_asset(p, None) {
                Ok(a) => audio.push(a),
                Err(e) => self.toasts.error(e),
            }
        }
        if screen.is_none() && camera.is_none() && audio.is_empty() {
            return;
        }
        for a in screen.iter().chain(camera.iter()).chain(audio.iter()) {
            self.store.ensure(a);
        }
        let has_cursor = res.cursor.is_some();
        let canvas = self.ed.project.settings.size();
        let new_ids = self.ed.apply(tr("Kayıt ekle"), |p| {
            let start = p.sequence.video_tracks[0].end();
            let mut ids = Vec::new();
            let mut base_track = 0usize;
            if let Some(a) = &screen {
                p.media.push(a.clone());
                let vt = p.sequence.video_tracks[0].id;
                let mut v = edit::add_media(p, a.id, Some(vt), None, start)?;
                if has_cursor {
                    if let Some(c) = v.first().and_then(|cid| p.sequence.clip_mut(*cid)) {
                        c.cursor_fx = Some(CursorFx::default());
                    }
                }
                ids.append(&mut v);
                base_track = 1;
            }
            if let Some(a) = &camera {
                p.media.push(a.clone());
                while p.sequence.video_tracks.len() <= base_track {
                    edit::add_track(p, TrackKind::Video);
                }
                let vt = p.sequence.video_tracks[base_track].id;
                let v = edit::add_media(p, a.id, Some(vt), None, start)?;
                // Ekran da kaydedildiyse sağ alt köşe görüntüsü (PiP)
                if screen.is_some() {
                    if let (Some(c), Some(info)) =
                        (v.first().and_then(|cid| p.sequence.clip_mut(*cid)), a.video.as_ref())
                    {
                        let (cw, ch) = info.display_size();
                        let fs = (canvas.x / cw.max(1) as f32).min(canvas.y / ch.max(1) as f32);
                        let k = 0.28;
                        let shown = Vec2::new(cw as f32 * fs * k, ch as f32 * fs * k);
                        let margin = canvas.y * 0.04;
                        c.transform.scale = Animatable::constant(Vec2::splat(k));
                        c.transform.position = Animatable::constant(Vec2::new(
                            canvas.x / 2.0 - shown.x / 2.0 - margin,
                            canvas.y / 2.0 - shown.y / 2.0 - margin,
                        ));
                        c.name = tr("Web kamerası").to_string();
                    }
                }
                ids.extend(v);
            }
            for (i, a) in audio.iter().enumerate() {
                p.media.push(a.clone());
                while p.sequence.audio_tracks.len() <= i {
                    edit::add_track(p, TrackKind::Audio);
                }
                let at = p.sequence.audio_tracks[i].id;
                ids.extend(edit::add_media(p, a.id, None, Some(at), start)?);
            }
            if ids.len() > 1 {
                edit::link(p, &ids)?;
            }
            Ok(ids)
        });
        if let Some(ids) = new_ids {
            self.ed.selection = ids;
            self.tl.request_fit = true;
            self.toasts.success(format!("{} ({:.1} sn)", tr("Kayıt eklendi"), res.seconds));
        }
    }
}

/// Dosya adı için zaman damgası (yerel saat bilgisi olmadan, UNIX saniyesi tabanlı).
fn chrono_like_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}
