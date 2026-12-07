//! Uygulama durumu, ana yerleşim, menüler, kısayollar ve komutlar.

use crate::dialogs::{Dialogs, ExportDialog, ProjectSettingsDialog};
use crate::editor::Editor;
use crate::i18n::{tr, trf};
use crate::panels::library::LibraryState;
use crate::panels::preview::CanvasDrag;
use crate::panels::timeline::{DragPayload, TimelineState};
use crate::prefs::{Prefs, autosave_dir};
use crate::theme;
use crate::widgets::{TextureCache, Toasts};
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Key, KeyboardShortcut, Modifiers, Ui};
use regina_core::edit;
use regina_core::project_file;
use regina_core::*;
use regina_engine::cursor::CursorTrack;
use regina_engine::{ExportJob, FrameServer, MediaStore, Playback};
use regina_render::wgpu;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Kaydedilmemiş değişiklik onayından sonra yapılacak iş.
#[derive(Clone, Debug)]
pub enum PendingAction {
    New(ProjectSettings),
    Open(PathBuf),
    OpenDialog,
    Quit,
}

type ImportMsg = (u64, PathBuf, Result<regina_media::ProbeResult, String>);

pub struct ReginaApp {
    pub(crate) ed: Editor,
    pub(crate) prefs: Prefs,
    pub(crate) store: Arc<MediaStore>,
    pub(crate) frames: Arc<FrameServer>,
    pub(crate) playback: Playback,
    pub(crate) gpu: Option<(wgpu::Device, wgpu::Queue)>,
    /// GPU adı ve arka ucu (Hakkında, Sorun bildir).
    pub(crate) gpu_info: String,
    /// Bağlamsal ipuçları açık mı (testlerde kapalı; görsel temeller değişmesin).
    pub(crate) tips_enabled: bool,
    /// İpuçlarının son değerlendirildiği (proje kuşağı, çalışma alanı).
    pub(crate) tips_key: Option<(u64, u8)>,
    /// Son ipucunun gösterildiği an.
    pub(crate) tips_last: Option<std::time::Instant>,
    pub(crate) renderer: Option<regina_render::Renderer>,
    pub(crate) preview_tex: Option<(egui::TextureId, u64)>,
    pub(crate) preview_incomplete: bool,
    pub(crate) tl: TimelineState,
    pub(crate) lib: LibraryState,
    pub(crate) toasts: Toasts,
    pub(crate) textures: TextureCache,
    pub(crate) cursors: HashMap<AssetId, Option<Arc<CursorTrack>>>,
    pub(crate) show_grid: bool,
    pub(crate) perf_overlay: bool,
    pub(crate) canvas_drag: Option<CanvasDrag>,
    /// Tuval sürüklemesinin başındaki klip (göreli hesaplar için).
    pub(crate) canvas_drag_start: Option<Clip>,
    /// Kırpma kipi: klip ve kipe girmeden önceki kırpma (Esc ile geri dönmek için).
    pub(crate) crop_mode: Option<(ClipId, Crop)>,
    pub(crate) show_rulers: bool,
    pub(crate) guides_visible: bool,
    pub(crate) guides_locked: bool,
    pub(crate) guide_drag: Option<usize>,
    /// Önizlemede yapışma (kenarlar, merkezler, kılavuzlar).
    pub(crate) snap_preview: bool,
    /// İşaretçi program monitörünün üzerinde mi (ok tuşlarıyla itme için).
    pub(crate) preview_hovered: bool,
    /// Hareket yolundaki keyframe noktaları (indeks, ekran konumu, değer).
    pub(crate) path_keys: Vec<(usize, egui::Pos2, Vec2)>,
    /// Hareket yolundaki uzamsal bezier tutamaçları: (keyframe, çıkış mı, ekran konumu).
    pub(crate) path_handles: Vec<(usize, bool, egui::Pos2)>,
    /// Son çizilen tuval dikdörtgeni ve ölçeği (testler ve yardımcılar için).
    pub(crate) last_canvas: Option<(egui::Rect, f32)>,
    /// Komut paleti (Ctrl+Shift+P).
    pub(crate) palette: crate::palette::CommandPalette,
    /// Önizleme kare hızı ölçümü (durum çubuğu).
    pub(crate) preview_stats: crate::panels::status::PreviewStats,
    /// Son başarılı kaydetme anı.
    pub(crate) last_saved: Option<Instant>,
    /// Tema / yoğunluk / ölçek değişti: bir sonraki karede uygulanır.
    pub(crate) theme_dirty: bool,
    /// Son uygulanan sistem teması ("Sistemi izle" için).
    pub(crate) last_system_theme: Option<egui::Theme>,
    /// Büyütülmüş panel: önceki yerleşim (` tuşu ile geri döner).
    pub(crate) maximized: Option<egui_dock::DockState<crate::dock::Tab>>,
    /// İlk çalıştırma turunun adımı.
    pub(crate) tour_step: Option<usize>,
    pub(crate) pending_maximize: Option<crate::dock::Tab>,
    pub(crate) pending_reset_layout: bool,
    /// Panellerin son çizildiği dikdörtgenler (tur ve yardımcılar için).
    pub(crate) panel_rects: HashMap<crate::dock::Tab, egui::Rect>,
    pub(crate) about_logo: Option<egui::TextureHandle>,
    pub(crate) overlays: crate::panels::monitor::Overlays,
    pub(crate) compare: crate::panels::monitor::Compare,
    pub(crate) compare_split: f32,
    pub(crate) renderer_cmp: Option<regina_render::Renderer>,
    pub(crate) preview_tex_cmp: Option<(egui::TextureId, u64)>,
    /// Yazılabilir zaman kodu alanının metni (düzenlenirken).
    pub(crate) tc_edit: Option<String>,
    /// Kopyalanan efekt yığını (Özellikler → Efektler).
    pub(crate) effect_clipboard: Vec<Effect>,
    /// Arka planda süren proje paketleme işi.
    pub(crate) pack_job: Option<Receiver<crate::project_tools::PackResult>>,
    /// Sürüm geçmişi penceresi açık mı?
    pub(crate) show_history: bool,
    /// GPU uyarı bandı kapatıldı mı?
    pub(crate) gpu_banner_closed: bool,
    /// Başlangıç ekranının durumu.
    pub(crate) welcome: crate::welcome::WelcomeState,
    /// Özellikler panelinin etkin sekmesi ve özellik araması (Ö32).
    pub(crate) insp_tab: crate::widgets::InspectorTab,
    pub(crate) insp_search: String,
    /// İçe aktarılınca yer tutucuya yerleşecek dosyalar (klip, yol).
    pub(crate) pending_fill: Vec<(regina_core::ClipId, PathBuf)>,
    /// Şablon hızlı düzenleme paneli gizlendi mi ("Tam düzenlemeye geç")?
    pub(crate) template_panel_hidden: bool,

    /// Kalem aracı: (klip, maske indeksi) — önizlemede tıklamalar bezier nokta ekler.
    pub(crate) pen_mask: Option<(ClipId, usize)>,
    /// Önizlemede Alt basılı mı (tutamaç sürüklemede köşe kipi).
    pub(crate) alt_held: bool,
    /// Kopyalanan keyframe'ler (timeline şeritleri).
    pub(crate) key_clipboard: Option<regina_core::keys::KeyClipboard>,
    /// Son kopyalanan keyframe mi (yapıştır keyframe'leri yapıştırır)?
    pub(crate) clipboard_keys: bool,
    pub(crate) focus_text_edit: bool,
    pub(crate) meter: (f32, f32),
    /// Ses ölçeri tepe tutma (değer, zaman) ve kırpılma ışığı.
    pub(crate) meter_peak: [(f32, f64); 2],
    pub(crate) meter_clip: bool,
    pub(crate) loop_playback: bool,
    pub(crate) preview_fullscreen: bool,
    /// Ad isteme penceresi (track / sekans adı, yerleşimi farklı kaydet).
    pub(crate) prompt: Option<crate::menus::TextPrompt>,
    pub(crate) dialogs: Dialogs,
    pub(crate) export_job: Option<ExportJob>,
    pub(crate) last_export: Option<PathBuf>,
    /// Dışa aktarma arka plana alındı (ilerleme penceresi yerine İş merkezi).
    pub(crate) export_background: bool,
    pub(crate) cache_size: u64,
    pub(crate) fonts: Option<Vec<String>>,
    pub(crate) font_filter: String,
    pub(crate) preset_prompt: Option<(Vec<Effect>, String)>,
    pub(crate) preview_zoom: Option<f32>,
    pub(crate) preview_pan: egui::Vec2,
    pub(crate) record: crate::record::RecordState,
    pub(crate) dock: Option<egui_dock::DockState<crate::dock::Tab>>,
    pub(crate) source: crate::panels::source::SourceMonitor,
    pub(crate) marker_filter: String,
    pub(crate) keymap: crate::keymap::Keymap,
    pub(crate) seq_playheads: HashMap<SequenceId, Time>,
    pub(crate) pending_sequence_place: Option<SequenceId>,
    pub(crate) scopes: crate::panels::scopes::ScopesState,
    pub(crate) mixer: crate::panels::mixer::MixerState,
    pub(crate) analysis: Option<crate::analysis::AnalysisJob>,
    pub(crate) smart_opts: crate::analysis::SmartOpts,
    pub(crate) effect_plugins: Vec<regina_render::plugin::PluginEffect>,
    pub(crate) script: crate::script_ui::ScriptState,
    pub(crate) captions: crate::captions::CaptionJob,
    pub(crate) plugin_errors: Vec<(PathBuf, String)>,
    pub(crate) queue: crate::render_queue::RenderQueue,
    pub(crate) render_cache: Arc<regina_engine::render_cache::RenderCache>,
    pub(crate) cache: crate::panels::render_bar::CacheState,
    import_tx: Sender<ImportMsg>,
    import_rx: Receiver<ImportMsg>,
    import_batches: HashMap<u64, (Time, Option<(TrackKind, usize)>)>,
    next_batch: u64,
    pub(crate) pending_imports: usize,
    pub(crate) agent: crate::agent::AgentState,
    /// Uygulama içi Asistan (Faz 16).
    pub(crate) assistant: crate::assistant_ui::AssistantState,
    /// Belgeler arası dinamik bağlantı (dış değişiklik denetimi).
    pub(crate) links: crate::links::LinkState,
    /// Görsel düzenleyici: açık görsel belgeleri ve araç durumu (Faz 10).
    pub(crate) img: crate::image_ws::ImageWorkspace,
    pub(crate) wave: crate::wave_ws::WaveWorkspace,
    /// Çok kanallı ses oturumları (DAW, Faz 14).
    pub(crate) daw: crate::daw_ws::DawWorkspace,
    last_sent_generation: u64,
    last_autosave: Instant,
    last_autosave_generation: u64,
    allow_close: bool,
    last_title: String,
    last_gc: Instant,
}

impl ReginaApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let mut prefs = Prefs::load();
        if prefs.layout_rev < crate::prefs::LAYOUT_REV {
            // Önceki sürümlerin varsayılan yerleşiminde program monitörü çok dardı
            prefs.dock = None;
            prefs.saved_layouts.clear();
            prefs.layout_rev = crate::prefs::LAYOUT_REV;
        }
        crate::i18n::set_language(prefs.language);
        regina_media::video::set_hardware_decode(prefs.hardware_decode);
        // Ortak kitaplıktaki yazı tipleri sistemdekilere eklenir
        regina_render::text::add_font_dir(&crate::library::dir(crate::library::LibKind::Fonts));
        regina_render::text::warm_up();

        let ctx = cc.egui_ctx.clone();
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        // Varsayılan adlar arayüz dilinde
        let mut project = Project::new(tr("Adsız proje"), ProjectSettings::default());
        project.sequence.name = tr("Sekans 1").to_string();
        let store = MediaStore::new(
            regina_engine::store::default_cache_dir(),
            project.settings.sample_rate,
            repaint.clone(),
        );
        let frames = FrameServer::new(repaint);
        let ed = Editor::new(project, None);
        let audio_enabled = !cfg!(test) && std::env::var_os("REGINA_NO_AUDIO").is_none();
        let playback = Playback::new(Arc::new(ed.project.clone()), store.clone(), audio_enabled);
        let gpu = cc.wgpu_render_state.as_ref().map(|rs| (rs.device.clone(), rs.queue.clone()));
        let gpu_info = cc
            .wgpu_render_state
            .as_ref()
            .map(|rs| {
                let i = rs.adapter.get_info();
                format!("{} ({:?})", i.name, i.backend)
            })
            .unwrap_or_else(|| "—".to_string());
        let (import_tx, import_rx) = unbounded();
        let mut dialogs = Dialogs { start_screen: prefs.show_start_screen, ..Dialogs::default() };
        // Kaydedilmemiş bir projenin otomatik kaydı var mı?
        if let Some(p) = newest_autosave() {
            dialogs.recover = Some(p);
        }
        let mut app = ReginaApp {
            ed,
            prefs,
            store,
            frames,
            playback,
            gpu,
            gpu_info,
            tips_enabled: !cfg!(test),
            tips_key: None,
            tips_last: None,
            renderer: None,
            preview_tex: None,
            preview_incomplete: false,
            tl: TimelineState::default(),
            lib: LibraryState::default(),
            toasts: Toasts::default(),
            textures: TextureCache::default(),
            cursors: HashMap::new(),
            show_grid: false,
            perf_overlay: false,
            canvas_drag: None,
            canvas_drag_start: None,
            crop_mode: None,
            show_rulers: false,
            guides_visible: true,
            guides_locked: false,
            guide_drag: None,
            snap_preview: true,
            preview_hovered: false,
            path_keys: Vec::new(),
            path_handles: Vec::new(),
            last_canvas: None,
            palette: Default::default(),
            preview_stats: Default::default(),
            last_saved: None,
            theme_dirty: true,
            last_system_theme: None,
            maximized: None,
            tour_step: None,
            pending_maximize: None,
            pending_reset_layout: false,
            panel_rects: HashMap::new(),
            about_logo: None,
            overlays: Default::default(),
            compare: Default::default(),
            compare_split: 0.5,
            renderer_cmp: None,
            preview_tex_cmp: None,
            tc_edit: None,
            effect_clipboard: Vec::new(),
            key_clipboard: None,
            clipboard_keys: false,
            pack_job: None,
            show_history: false,
            gpu_banner_closed: false,
            welcome: Default::default(),
            insp_tab: Default::default(),
            insp_search: String::new(),
            pending_fill: Vec::new(),
            template_panel_hidden: false,

            pen_mask: None,
            alt_held: false,
            focus_text_edit: false,
            meter: (0.0, 0.0),
            meter_peak: [(0.0, 0.0); 2],
            meter_clip: false,
            loop_playback: false,
            preview_fullscreen: false,
            prompt: None,
            dialogs,
            export_job: None,
            export_background: false,
            last_export: None,
            cache_size: 0,
            fonts: None,
            font_filter: String::new(),
            preset_prompt: None,
            preview_zoom: None,
            preview_pan: egui::Vec2::ZERO,
            record: Default::default(),
            dock: None,
            source: Default::default(),
            marker_filter: String::new(),
            keymap: crate::keymap::Keymap::new(&std::collections::BTreeMap::new()),
            seq_playheads: HashMap::new(),
            pending_sequence_place: None,
            scopes: Default::default(),
            mixer: Default::default(),
            analysis: None,
            smart_opts: Default::default(),
            effect_plugins: Vec::new(),
            script: Default::default(),
            captions: Default::default(),
            plugin_errors: Vec::new(),
            queue: Default::default(),
            render_cache: regina_engine::render_cache::RenderCache::new(if cfg!(test) {
                std::env::temp_dir().join("regina-test-render-cache")
            } else {
                regina_engine::store::default_cache_dir().join("render")
            }),
            cache: Default::default(),
            import_tx,
            import_rx,
            import_batches: HashMap::new(),
            next_batch: 1,
            pending_imports: 0,
            agent: Default::default(),
            assistant: Default::default(),
            links: Default::default(),
            img: Default::default(),
            wave: Default::default(),
            daw: Default::default(),
            last_sent_generation: 0,
            last_autosave: Instant::now(),
            last_autosave_generation: 0,
            allow_close: false,
            last_title: String::new(),
            last_gc: Instant::now(),
        };
        app.keymap = crate::keymap::Keymap::new(&app.prefs.shortcuts);
        app.refresh_effect_plugins();
        app.dock = Some(
            app.prefs.dock.clone().unwrap_or_else(|| crate::dock::layout(app.prefs.workspace)),
        );
        // Komut satırından proje veya medya
        // Testlerde komut satırı test süzgecidir; dosya diye okunmaz
        let args: Vec<PathBuf> = if cfg!(test) {
            Vec::new()
        } else {
            std::env::args().skip(1).map(PathBuf::from).collect()
        };
        if let Some(p) =
            args.iter().find(|p| p.extension().is_some_and(|e| e == project_file::EXTENSION))
        {
            app.open_project(&p.clone());
            app.dialogs.start_screen = false;
        } else if !args.is_empty() {
            app.import_paths(args, None);
            app.dialogs.start_screen = false;
        }
        // Geliştirici kancaları (yalnızca debug derlemede): görsel testler için
        if cfg!(debug_assertions) {
            if let Some(t) =
                std::env::var("REGINA_DEBUG_SEEK").ok().and_then(|s| s.parse::<f64>().ok())
            {
                app.seek(Time::from_seconds(t), false);
            }
            if let Some(i) =
                std::env::var("REGINA_DEBUG_SELECT").ok().and_then(|s| s.parse::<usize>().ok())
            {
                let id = app.ed.project.sequence.all_clips().nth(i).map(|c| c.id);
                if let Some(id) = id {
                    app.ed.select_only(id);
                }
            }
            if let Ok(tab) = std::env::var("REGINA_DEBUG_TAB") {
                app.lib.tab = match tab.as_str() {
                    "text" => crate::panels::library::LibraryTab::Text,
                    "transitions" => crate::panels::library::LibraryTab::Transitions,
                    "effects" => crate::panels::library::LibraryTab::Effects,
                    "shapes" => crate::panels::library::LibraryTab::Shapes,
                    _ => app.lib.tab,
                };
            }
            if std::env::var("REGINA_DEBUG_PLAY").is_ok() {
                app.loop_playback = true;
                app.perf_overlay = true;
                app.toggle_play();
            }
        }
        app
    }

    // -----------------------------------------------------------------------
    // Oynatma
    // -----------------------------------------------------------------------

    pub(crate) fn seek(&mut self, t: Time, scrub: bool) {
        let t = t.max(Time::ZERO);
        self.ed.playhead = t;
        self.playback.seek(t);
        if scrub && self.prefs.scrub_audio && !self.playback.is_playing() {
            self.playback.scrub(t);
        }
    }

    pub(crate) fn toggle_play(&mut self) {
        self.preview_stats.reset();
        if !self.playback.is_playing() {
            // Ses düzenleyicisi / DAW çalıyorsa sustur (iki çıkış üst üste binmesin)
            self.wave.player.stop();
            self.daw_stop();
        }
        if self.playback.is_playing() {
            self.playback.pause();
            self.ed.playhead = self.ed.fps().snap_floor(self.playback.position());
        } else {
            let (a, b) = self.play_range();
            if self.ed.playhead >= b || self.ed.playhead < a && self.loop_playback {
                self.ed.playhead = a;
            }
            self.playback.set_project(self.ed.arc());
            self.playback.play(self.ed.playhead);
        }
    }

    /// JKL shuttle: aynı yöne her basışta hız ikiye katlanır (1, 2, 4, 8); ters tuş yönü çevirir.
    pub(crate) fn shuttle(&mut self, forward: bool) {
        let cur = if self.playback.is_playing() { self.playback.rate() } else { 0.0 };
        let next = if forward {
            if cur < 1.0 { 1.0 } else { (cur * 2.0).min(8.0) }
        } else if cur > -1.0 {
            -1.0
        } else {
            (cur * 2.0).max(-8.0)
        };
        if self.playback.is_playing() && (next - 1.0).abs() < 1e-6 && (cur - 1.0).abs() < 1e-6 {
            return;
        }
        self.playback.set_project(self.ed.arc());
        let at = self.playback.position();
        let at = if self.playback.is_playing() { at } else { self.ed.playhead };
        self.playback.play_at_rate(at, next);
    }

    fn play_range(&self) -> (Time, Time) {
        if self.loop_playback && (self.ed.in_point.is_some() || self.ed.out_point.is_some()) {
            self.ed.range()
        } else {
            (Time::ZERO, self.ed.duration())
        }
    }

    pub(crate) fn step_frames(&mut self, n: i64) {
        if self.playback.is_playing() {
            self.playback.pause();
        }
        let fps = self.ed.fps();
        let f = fps.time_to_frame(self.ed.playhead) + n;
        self.seek(fps.frame_to_time(f.max(0)), false);
    }

    fn step_edit_point(&mut self, forward: bool) {
        let mut pts = self.ed.project.sequence.snap_points(&[]);
        pts.push(self.ed.duration());
        let t = self.ed.playhead;
        let target = if forward {
            pts.into_iter().filter(|p| *p > t + Time(1)).min()
        } else {
            pts.into_iter().filter(|p| *p + Time(1) < t).max()
        };
        if let Some(p) = target {
            self.seek(p, false);
        }
    }

    fn update_playback(&mut self, ctx: &egui::Context) {
        if self.ed.generation() != self.last_sent_generation {
            self.last_sent_generation = self.ed.generation();
            self.playback.set_project(self.ed.arc());
        }
        if self.playback.is_playing() {
            let pos = self.playback.position();
            let (a, b) = self.play_range();
            if self.playback.rate() < 0.0 && pos <= a {
                self.playback.pause();
                self.ed.playhead = a;
                self.playback.seek(a);
            } else if pos >= b {
                if self.loop_playback && b > a {
                    self.playback.play(a);
                    self.ed.playhead = a;
                } else {
                    self.playback.pause();
                    self.ed.playhead = b;
                    self.playback.seek(b);
                }
            } else {
                self.ed.playhead = pos;
            }
            ctx.request_repaint();
        }
    }

    // -----------------------------------------------------------------------
    // Düzenleme komutları
    // -----------------------------------------------------------------------

    pub(crate) fn undo(&mut self) {
        match self.ed.undo() {
            Some(l) => self.toasts.info(format!("{}: {l}", tr("Geri alındı"))),
            None => self.toasts.info(tr("Geri alınacak bir şey yok")),
        }
    }

    pub(crate) fn redo(&mut self) {
        if let Some(l) = self.ed.redo() {
            self.toasts.info(format!("{}: {l}", tr("Yinelendi")));
        }
    }

    pub(crate) fn split_at_playhead(&mut self) {
        let t = self.ed.playhead;
        let ids: Vec<ClipId> = self
            .ed
            .selection
            .iter()
            .copied()
            .filter(|id| self.ed.project.sequence.clip(*id).is_some_and(|c| c.contains(t)))
            .collect();
        if self.ed.apply(tr("Böl"), |p| edit::split_at(p, &ids, t).map(|_| ())).is_none() {
            self.toasts.info(tr("Oynatma kafasında bölünecek klip yok"));
        }
    }

    pub(crate) fn delete_selection(&mut self, ripple: bool) {
        if let Some(t) = self.ed.selected_transition.take() {
            self.ed.apply(tr("Geçişi sil"), |p| edit::remove_transition(p, t));
            return;
        }
        let ids = self.ed.selection.clone();
        if ids.is_empty() {
            return;
        }
        let label = if ripple { tr("Boşluğu kapatarak sil") } else { tr("Sil") };
        self.ed.apply(label, |p| edit::delete_clips(p, &ids, ripple));
        self.ed.selection.clear();
        if self.ed.last_error.is_none() {
            self.toasts.with_action(
                crate::widgets::ToastKind::Info,
                trf("{} klip silindi", &[&ids.len()]),
                tr("Geri al"),
                crate::widgets::ToastAction::Undo,
            );
        }
    }

    pub(crate) fn freeze_frame(&mut self) {
        let t = self.ed.playhead;
        let id = self
            .ed
            .primary_clip()
            .filter(|c| c.is_visual() && c.contains(t))
            .map(|c| c.id)
            .or_else(|| {
                self.ed
                    .project
                    .sequence
                    .video_tracks
                    .iter()
                    .rev()
                    .find_map(|tr| tr.clip_at(t))
                    .filter(|c| c.is_visual())
                    .map(|c| c.id)
            });
        let Some(id) = id else {
            self.toasts.info(tr("Oynatma kafasında video klibi yok"));
            return;
        };
        if let Some(f) = self
            .ed
            .apply(tr("Kare dondur"), |p| edit::insert_freeze_frame(p, id, t, Time::from_secs(2)))
        {
            self.ed.select_only(f);
        }
    }

    pub(crate) fn add_marker(&mut self) {
        let t = self.ed.fps().snap_round(self.ed.playhead);
        self.ed.apply(tr("İşaretçi ekle"), |p| {
            edit::add_marker(p, t, "");
            Ok(())
        });
    }

    pub(crate) fn copy(&mut self) {
        if !self.ed.selection.is_empty() {
            self.ed.clipboard = edit::copy_clips(&self.ed.project, &self.ed.selection);
            self.toasts.info(trf("{} klip kopyalandı", &[&self.ed.clipboard.len()]));
        }
    }

    pub(crate) fn cut(&mut self) {
        if !self.ed.selection.is_empty() {
            self.ed.clipboard = edit::copy_clips(&self.ed.project, &self.ed.selection);
            self.delete_selection(false);
        }
    }

    pub(crate) fn paste(&mut self) {
        if self.ed.clipboard.is_empty() {
            return;
        }
        let items = self.ed.clipboard.clone();
        let at = self.ed.playhead;
        if let Some(ids) = self.ed.apply(tr("Yapıştır"), |p| edit::paste_clips(p, &items, at)) {
            self.ed.selection = ids;
        }
    }

    pub(crate) fn duplicate(&mut self) {
        let ids = self.ed.selection.clone();
        if let Some(new) = self.ed.apply(tr("Çoğalt"), |p| edit::duplicate_clips(p, &ids)) {
            self.ed.selection = new;
        }
    }

    pub(crate) fn select_all(&mut self) {
        self.ed.selection = self.ed.project.sequence.all_clips().map(|c| c.id).collect();
    }

    pub(crate) fn normalize_selection(&mut self) {
        let mut gains: Vec<(ClipId, f32)> = Vec::new();
        for id in self.ed.project.sequence.expand_links(&self.ed.selection) {
            let Some(c) = self.ed.project.sequence.clip(id) else { continue };
            if !c.is_audio() {
                continue;
            }
            let Some(pcm) = c.asset().and_then(|a| self.store.pcm(a)) else {
                self.toasts.warn(tr("Ses henüz hazır değil"));
                continue;
            };
            gains.push((
                id,
                regina_audio::mixer::normalization_gain_db(&pcm, c.source_in, c.source_span()),
            ));
        }
        if gains.is_empty() {
            return;
        }
        self.ed.apply(tr("Normalleştir"), |p| {
            for (id, g) in &gains {
                if let Some(c) = p.sequence.clip_mut(*id) {
                    c.normalize_gain_db = *g;
                }
            }
            Ok(())
        });
        self.toasts.success(trf("Ses normalleştirildi ({} dB)", &[&format!("{:+.1}", gains[0].1)]));
    }

    pub(crate) fn add_transition_near_playhead(&mut self, kind: TransitionKind) {
        let t = self.ed.playhead;
        let tracks: Vec<TrackId> =
            self.ed.project.sequence.video_tracks.iter().map(|t| t.id).collect();
        for tid in tracks {
            let ok = self
                .ed
                .apply(tr("Geçiş ekle"), |p| {
                    edit::add_transition_at_cut(
                        p,
                        tid,
                        t,
                        Time::from_secs(2),
                        kind,
                        Time::from_millis(800),
                    )
                    .map(|_| ())
                })
                .is_some();
            if ok {
                return;
            }
        }
        self.toasts.warn(tr("Oynatma kafasının yakınında iki klibin birleştiği bir nokta yok"));
    }

    pub(crate) fn add_effect_to_selection(&mut self, kind: EffectKind) {
        let ids: Vec<ClipId> = self
            .ed
            .selection
            .iter()
            .copied()
            .filter(|id| self.ed.project.sequence.clip(*id).is_some_and(|c| c.is_visual()))
            .collect();
        if ids.is_empty() {
            self.toasts.info(tr("Önce bir video klibi seçin"));
            return;
        }
        self.ed.apply(tr("Efekt ekle"), |p| {
            for id in &ids {
                if let Some(c) = p.sequence.clip_mut(*id) {
                    c.effects.push(Effect::new(kind));
                }
            }
            Ok(())
        });
    }

    /// Efekt eklentileri klasörü (`%APPDATA%\\Regina\\effects`).
    pub(crate) fn effect_plugin_dir() -> PathBuf {
        if cfg!(test) {
            std::env::temp_dir().join("regina-test-effects")
        } else {
            crate::prefs::config_dir().join("effects")
        }
    }

    /// Eklentileri yeniden tarar; klasör yoksa oluşturup örnek eklentiyi yazar.
    pub(crate) fn refresh_effect_plugins(&mut self) {
        let dir = Self::effect_plugin_dir();
        if !dir.exists() && std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(dir.join("renk_ayrismasi.wgsl"), regina_render::plugin::EXAMPLE);
        }
        let (ok, bad) = regina_render::plugin::scan(&dir);
        self.effect_plugins = ok;
        self.plugin_errors = bad;
    }

    /// Bir eklenti efektini seçili görüntü kliplerine ekler.
    pub(crate) fn add_plugin_to_selection(&mut self, idx: usize) {
        let Some(p) = self.effect_plugins.get(idx).cloned() else { return };
        let ids: Vec<ClipId> = self
            .ed
            .selection
            .iter()
            .copied()
            .filter(|id| self.ed.project.sequence.clip(*id).is_some_and(|c| c.is_visual()))
            .collect();
        if ids.is_empty() {
            self.toasts.info(tr("Önce bir video klibi seçin"));
            return;
        }
        self.ed.apply(tr("Efekt ekle"), |pr| {
            for id in &ids {
                if let Some(c) = pr.sequence.clip_mut(*id) {
                    let mut e = Effect::new(EffectKind::Plugin);
                    e.resource = Some(p.path.clone());
                    for prm in &p.params {
                        e.params.insert(prm.key.clone(), Animatable::constant(prm.default));
                    }
                    c.effects.push(e);
                }
            }
            Ok(())
        });
    }

    /// Kayıtlı efekt yığınını seçili görüntü kliplerine ekler.
    pub(crate) fn apply_effect_preset(&mut self, effects: &[Effect]) {
        let ids: Vec<ClipId> = self
            .ed
            .selection
            .iter()
            .copied()
            .filter(|id| self.ed.project.sequence.clip(*id).is_some_and(|c| c.is_visual()))
            .collect();
        if ids.is_empty() {
            self.toasts.info(tr("Önce bir video klibi seçin"));
            return;
        }
        self.ed.apply(tr("Efekt ön ayarı uygula"), |p| {
            for id in &ids {
                if let Some(c) = p.sequence.clip_mut(*id) {
                    for e in effects {
                        let mut e = e.clone();
                        e.id = EffectId::new();
                        c.effects.push(e);
                    }
                }
            }
            Ok(())
        });
    }

    pub(crate) fn drop_payload_at(&mut self, payload: &DragPayload, t: Time) {
        match payload {
            DragPayload::Asset(id) => self.place_asset(*id, t, None),
            DragPayload::Text { name, data, anim } => {
                let mut c =
                    Clip::new(name.clone(), ClipSource::Text(data.clone()), t, Time::from_secs(5));
                if let Some(a) = anim {
                    c.anim_in = Some(ClipAnimation { kind: *a, duration: Time::from_millis(600) });
                    c.anim_out = Some(ClipAnimation {
                        kind: AnimationKind::Fade,
                        duration: Time::from_millis(400),
                    });
                }
                self.place_visual_clip(c, None);
            }
            DragPayload::Shape(kind) => {
                let c = Clip::new(
                    tr(kind.label()),
                    ClipSource::Shape(ShapeData::new(*kind)),
                    t,
                    Time::from_secs(5),
                );
                self.place_visual_clip(c, None);
            }
            DragPayload::Color(color) => {
                let c = Clip::new(tr("Renk"), ClipSource::Color(*color), t, Time::from_secs(5));
                self.place_visual_clip(c, None);
            }
            DragPayload::Adjustment => {
                let c = Clip::new(
                    tr("Ayarlama katmanı"),
                    ClipSource::Adjustment,
                    t,
                    Time::from_secs(5),
                );
                self.place_visual_clip(c, None);
            }
            DragPayload::Sequence(id) => self.place_sequence_at(*id, t, None),
            DragPayload::Transition(k) => self.add_transition_near_playhead(*k),
            DragPayload::Effect(k) => self.add_effect_to_selection(*k),
            DragPayload::Subclip(id) => self.place_subclip(*id, t, None),
            DragPayload::Animation(k) => {
                let ids = self.ed.selection.clone();
                self.apply_clip_animation(&ids, Some(*k), None);
            }
            DragPayload::LoopAnim(k) => {
                let ids = self.ed.selection.clone();
                self.apply_clip_animation(&ids, None, Some(*k));
            }
        }
    }

    // -----------------------------------------------------------------------
    // Medya
    // -----------------------------------------------------------------------

    pub(crate) fn import_dialog(&mut self) {
        let mut all: Vec<&str> = Vec::new();
        all.extend_from_slice(regina_media::VIDEO_EXTENSIONS);
        all.extend_from_slice(regina_media::AUDIO_EXTENSIONS);
        all.extend_from_slice(regina_media::IMAGE_EXTENSIONS);
        let mut dlg = crate::fsdialog::FileDialog::new()
            .add_filter(tr("Medya dosyaları"), &all)
            .add_filter(tr("Video"), regina_media::VIDEO_EXTENSIONS)
            .add_filter(tr("Ses"), regina_media::AUDIO_EXTENSIONS)
            .add_filter(tr("Görsel"), regina_media::IMAGE_EXTENSIONS);
        if let Some(d) = &self.prefs.last_import_dir {
            dlg = dlg.set_directory(d);
        }
        if let Some(paths) = dlg.pick_files() {
            if let Some(d) = paths.first().and_then(|p| p.parent()) {
                self.prefs.last_import_dir = Some(d.to_path_buf());
            }
            self.import_paths(paths, None);
        }
    }

    /// Dosyaları arka planda inceleyip projeye ekler; `place` verilirse timeline'a da yerleştirir.
    pub(crate) fn import_paths(
        &mut self,
        paths: Vec<PathBuf>,
        place: Option<(Time, Option<(TrackKind, usize)>)>,
    ) {
        let mut files = Vec::new();
        for p in paths {
            if p.is_dir() {
                if let Ok(rd) = std::fs::read_dir(&p) {
                    let mut v: Vec<PathBuf> = rd
                        .filter_map(Result::ok)
                        .map(|e| e.path())
                        .filter(|p| p.is_file())
                        .collect();
                    v.sort();
                    files.extend(v);
                }
            } else if p.extension().is_some_and(|e| e == project_file::EXTENSION) {
                self.request(PendingAction::Open(p));
                return;
            } else {
                files.push(p);
            }
        }
        let supported = |p: &Path| {
            let e = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            regina_media::VIDEO_EXTENSIONS.contains(&e.as_str())
                || regina_media::AUDIO_EXTENSIONS.contains(&e.as_str())
                || regina_media::IMAGE_EXTENSIONS.contains(&e.as_str())
        };
        let files: Vec<PathBuf> = files.into_iter().filter(|p| supported(p)).collect();
        if files.is_empty() {
            self.toasts.warn(tr("Desteklenen medya dosyası bulunamadı"));
            return;
        }
        let batch = self.next_batch;
        self.next_batch += 1;
        if let Some(pl) = place {
            self.import_batches.insert(batch, pl);
        }
        self.pending_imports += files.len();
        // Sırayı korumak için tek iş parçacığında incele
        let tx = self.import_tx.clone();
        std::thread::spawn(move || {
            for p in files {
                let r = regina_media::probe(&p).map_err(|e| e.to_string());
                let _ = tx.send((batch, p, r));
            }
        });
    }

    fn poll_imports(&mut self) {
        while let Ok((batch, path, result)) = self.import_rx.try_recv() {
            self.pending_imports = self.pending_imports.saturating_sub(1);
            let info = match result {
                Ok(i) => i,
                Err(e) => {
                    self.toasts.error(format!(
                        "{}: {e}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    continue;
                }
            };
            let existing = self.ed.project.media.iter().find(|a| a.path == path).map(|a| a.id);
            let id = match existing {
                Some(id) => id,
                None => {
                    let color_space = info.color_space();
                    let asset = crate::links::asset_from_info(&path, &info);
                    let id = asset.id;
                    self.store.ensure(&asset);
                    self.ed.apply(tr("İçe aktar"), |p| {
                        p.media.push(asset);
                        // Renk etiketlerinden kaynak renk uzayı (HDR / geniş gamut)
                        if let Some(cs) = color_space {
                            let mut m = p.meta(id);
                            m.color_space = Some(cs);
                            p.set_meta(id, m);
                        }
                        Ok(())
                    });
                    id
                }
            };
            if let Some((t, row)) = self.import_batches.get(&batch).copied() {
                let end = self.place_asset_returning_end(id, t, row);
                self.import_batches.insert(batch, (end.unwrap_or(t), row));
            }
        }
        if self.pending_imports == 0 {
            self.import_batches.clear();
        }
    }

    pub(crate) fn place_asset(&mut self, id: AssetId, t: Time, row: Option<(TrackKind, usize)>) {
        let _ = self.place_asset_returning_end(id, t, row);
    }

    fn place_asset_returning_end(
        &mut self,
        id: AssetId,
        t: Time,
        row: Option<(TrackKind, usize)>,
    ) -> Option<Time> {
        let asset = self.ed.project.asset(id)?.clone();
        let dur = if asset.kind == MediaKind::Image {
            Time::from_seconds(self.prefs.default_image_secs as f64)
        } else {
            asset.default_clip_duration()
        };
        let seq = &self.ed.project.sequence;
        let magnetic = seq.magnetic_main_track;
        // Boş bir ses track'i bul; yoksa yeni track açılır (alttaki sesin üzerine yazılmaz).
        let free_audio = |from: usize| {
            seq.audio_tracks
                .iter()
                .skip(from)
                .find(|tr| !tr.locked && tr.is_free(t, t + dur, &[]))
                .map(|t| t.id)
        };
        // Track kimliği `None` ve "want" true ise yeni track açılır.
        let (vt, at, want_video, want_audio): (Option<TrackId>, Option<TrackId>, bool, bool) =
            match (asset.kind, row) {
                (MediaKind::Audio, Some((TrackKind::Audio, i))) => {
                    (None, seq.audio_tracks.get(i).map(|t| t.id), false, true)
                }
                (MediaKind::Audio, _) => {
                    let start_idx = if seq.audio_tracks.len() > 1 { 1 } else { 0 };
                    (None, free_audio(start_idx).or_else(|| free_audio(0)), false, true)
                }
                (_, Some((TrackKind::Video, i))) => {
                    (seq.video_tracks.get(i).map(|t| t.id), free_audio(0), true, asset.has_audio())
                }
                _ => {
                    (seq.video_tracks.first().map(|t| t.id), free_audio(0), true, asset.has_audio())
                }
            };
        let main = seq.video_tracks.first().map(|t| t.id);
        let insert_main = magnetic && vt.is_some() && vt == main;
        let image_secs = dur;
        let result = self.ed.apply(&format!("{} {}", tr("Ekle:"), asset.name), |p| {
            let vt = match (want_video, vt) {
                (true, None) => Some(edit::add_track(p, TrackKind::Video)),
                (_, v) => v,
            };
            let at = match (want_audio, at) {
                (true, None) => Some(edit::add_track(p, TrackKind::Audio)),
                (_, a) => a,
            };
            let start = if insert_main { p.sequence.video_tracks[0].end() } else { t };
            let ids = edit::add_media(p, id, vt, at, start)?;
            if asset.kind == MediaKind::Image {
                for cid in &ids {
                    if let Some(c) = p.sequence.clip_mut(*cid) {
                        c.duration = image_secs;
                    }
                }
                edit::normalize(p);
            }
            if insert_main {
                edit::reorder_main_track(p, &ids, t)?;
            }
            Ok(ids)
        });
        let ids = result?;
        self.ed.selection = ids.clone();
        ids.iter().filter_map(|id| self.ed.project.sequence.clip(*id)).map(|c| c.end()).max()
    }

    pub(crate) fn append_asset(&mut self, id: AssetId) {
        let end =
            self.ed.project.sequence.video_tracks.first().map(|t| t.end()).unwrap_or_default();
        let is_audio = self.ed.project.asset(id).is_some_and(|a| a.kind == MediaKind::Audio);
        let t = if is_audio {
            self.ed.project.sequence.audio_tracks.get(1).map(|t| t.end()).unwrap_or_default()
        } else {
            end
        };
        self.place_asset(id, t, None);
    }

    pub(crate) fn remove_asset(&mut self, id: AssetId) {
        let used = self.ed.project.asset_in_use(id);
        self.ed.apply(tr("Medyayı kaldır"), |p| {
            if used {
                let ids: Vec<ClipId> = p
                    .sequence
                    .all_clips()
                    .filter(|c| c.asset() == Some(id))
                    .map(|c| c.id)
                    .collect();
                edit::delete_clips(p, &ids, false)?;
            }
            p.media.retain(|a| a.id != id);
            Ok(())
        });
        self.textures.forget(id);
        // Geri alınabilir: onay penceresi yerine toast'ta "Geri al" (8.13)
        if self.ed.last_error.is_none() {
            let msg = if used {
                tr("Medya ve onu kullanan klipler kaldırıldı")
            } else {
                tr("Medya kaldırıldı")
            };
            self.toasts.with_action(
                crate::widgets::ToastKind::Info,
                msg,
                tr("Geri al"),
                crate::widgets::ToastAction::Undo,
            );
        }
    }

    pub(crate) fn relink_asset(&mut self, id: AssetId) {
        let Some(a) = self.ed.project.asset(id).cloned() else { return };
        let ext = a.path.extension().and_then(|e| e.to_str()).unwrap_or("*").to_string();
        if let Some(p) = crate::fsdialog::FileDialog::new()
            .set_title(format!("{}: {}", tr("Yeniden bağla…"), a.name))
            .add_filter(ext.clone(), &[ext.as_str()])
            .pick_file()
        {
            self.relink_to(id, p);
        }
    }

    fn relink_to(&mut self, id: AssetId, path: PathBuf) {
        self.ed.apply(tr("Yeniden bağla"), |p| {
            let a = p.asset_mut(id).ok_or(edit::EditError::AssetNotFound)?;
            a.path = path;
            a.missing = false;
            Ok(())
        });
        self.store.forget(id);
        self.textures.forget(id);
        self.frames.clear();
        if let Some(a) = self.ed.project.asset(id).cloned() {
            self.store.ensure(&a);
        }
    }

    pub(crate) fn search_missing_in(&mut self, dir: &Path) {
        let missing: Vec<(AssetId, String)> = self
            .ed
            .project
            .media
            .iter()
            .filter(|a| a.missing)
            .filter_map(|a| a.path.file_name().map(|n| (a.id, n.to_string_lossy().to_lowercase())))
            .collect();
        let mut found = 0;
        let mut stack = vec![dir.to_path_buf()];
        let mut visited = 0;
        while let Some(d) = stack.pop() {
            visited += 1;
            if visited > 5000 {
                break;
            }
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.filter_map(Result::ok) {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Some(n) = p.file_name().map(|n| n.to_string_lossy().to_lowercase()) {
                    if let Some((id, _)) = missing.iter().find(|(_, m)| *m == n) {
                        if self.ed.project.asset(*id).is_some_and(|a| a.missing) {
                            self.relink_to(*id, p.clone());
                            found += 1;
                        }
                    }
                }
            }
        }
        self.toasts.info(trf("{} dosya yeniden bağlandı", &[&found]));
    }

    fn handle_os_drops(&mut self, ctx: &egui::Context) {
        if self.dialogs.start_screen {
            return;
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        let pos = ctx.input(|i| i.pointer.hover_pos());
        if self.daw.is_active() && !self.img.is_active() && !self.wave.is_active() {
            self.daw_drop(dropped, pos);
            return;
        }
        let place = pos.and_then(|p| self.timeline_drop_target(p));
        self.import_paths(dropped, place);
    }

    // -----------------------------------------------------------------------
    // Proje dosyaları
    // -----------------------------------------------------------------------

    pub(crate) fn request(&mut self, action: PendingAction) {
        if self.ed.is_dirty() {
            self.dialogs.confirm = Some(action);
        } else {
            self.run_pending(action);
        }
    }

    pub(crate) fn run_pending(&mut self, action: PendingAction) {
        match action {
            PendingAction::New(s) => self.new_project(s),
            PendingAction::Open(p) => self.open_project(&p),
            PendingAction::OpenDialog => self.open_project_dialog(),
            PendingAction::Quit => {
                self.allow_close = true;
            }
        }
    }

    pub(crate) fn reset_session(&mut self, ed: Editor) {
        if self.playback.is_playing() {
            self.playback.pause();
        }
        self.remove_autosave();
        self.ed = ed;
        self.frames.clear();
        self.textures = TextureCache::default();
        self.cursors.clear();
        self.tl.request_fit = true;
        self.last_sent_generation = 0;
        self.last_autosave_generation = self.ed.generation();
        for a in self.ed.project.media.clone() {
            self.store.ensure(&a);
        }
        self.seek(Time::ZERO, false);
    }

    pub(crate) fn new_project(&mut self, settings: ProjectSettings) {
        let mut p = Project::new(tr("Adsız proje"), settings);
        p.sequence.name = tr("Sekans 1").to_string();
        self.reset_session(Editor::new(p, None));
    }

    pub(crate) fn open_project_dialog(&mut self) {
        if let Some(p) = crate::fsdialog::FileDialog::new()
            .add_filter("Regina", &[project_file::EXTENSION])
            .pick_file()
        {
            self.open_project(&p);
        }
    }

    pub(crate) fn open_project(&mut self, path: &Path) {
        match project_file::load(path) {
            Ok(p) => {
                let missing = p.media.iter().filter(|a| a.missing).count();
                self.reset_session(Editor::new(p, Some(path.to_path_buf())));
                self.prefs.add_recent(path);
                self.prefs.save();
                if missing > 0 {
                    self.dialogs.missing_media = true;
                }
                let auto = autosave_path_for(path);
                if is_newer(&auto, path) {
                    self.dialogs.recover = Some(auto);
                }
                self.toasts.info(format!("{}: {}", tr("Açıldı"), path.display()));
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Proje açılamadı"))),
        }
    }

    /// Projeyi kaydeder. Başarılıysa true.
    pub(crate) fn save_project(&mut self, save_as: bool) -> bool {
        let path = match (&self.ed.path, save_as) {
            (Some(p), false) => p.clone(),
            _ => {
                let name = format!("{}.{}", self.ed.project.name, project_file::EXTENSION);
                match crate::fsdialog::FileDialog::new()
                    .add_filter("Regina", &[project_file::EXTENSION])
                    .set_file_name(name)
                    .save_file()
                {
                    Some(mut p) => {
                        if p.extension().is_none_or(|e| e != project_file::EXTENSION) {
                            p.set_extension(project_file::EXTENSION);
                        }
                        p
                    }
                    None => return false,
                }
            }
        };
        match self.save_project_to(Some(path)) {
            Ok(_) => {
                self.toasts.success(tr("Kaydedildi"));
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Kaydedilemedi")));
                false
            }
        }
    }

    /// Projeyi diyalogsuz kaydeder: `path` verilmezse mevcut yola.
    pub(crate) fn save_project_to(&mut self, path: Option<PathBuf>) -> Result<PathBuf, String> {
        let renamed = path.is_some();
        let mut path = match path.or_else(|| self.ed.path.clone()) {
            Some(p) => p,
            None => return Err("kayıt yolu yok: path verin".into()),
        };
        if path.extension().is_none_or(|e| e != project_file::EXTENSION) {
            path.set_extension(project_file::EXTENSION);
        }
        if self.ed.path.is_none() || (renamed && self.ed.path.as_ref() != Some(&path)) {
            if let Some(stem) = path.file_stem() {
                self.ed.project.name = stem.to_string_lossy().to_string();
            }
        }
        project_file::save(&self.ed.project, &path).map_err(|e| e.to_string())?;
        self.remove_autosave();
        self.ed.path = Some(path.clone());
        self.ed.mark_saved();
        self.last_saved = Some(Instant::now());
        self.save_project_thumbnail(&path);
        self.snapshot_version();
        self.prefs.add_recent(&path);
        self.prefs.save();
        Ok(path)
    }

    fn autosave_target(&self) -> PathBuf {
        match &self.ed.path {
            Some(p) => autosave_path_for(p),
            None => autosave_dir()
                .join(format!("adsiz-{}.regina.autosave", self.ed.project.sequence.id.0.simple())),
        }
    }

    fn remove_autosave(&self) {
        let _ = std::fs::remove_file(self.autosave_target());
    }

    fn autosave_tick(&mut self) {
        let secs = self.prefs.autosave_secs;
        if secs == 0 || self.last_autosave.elapsed() < Duration::from_secs(secs as u64) {
            return;
        }
        self.last_autosave = Instant::now();
        if !self.ed.is_dirty() || self.last_autosave_generation == self.ed.generation() {
            return;
        }
        self.last_autosave_generation = self.ed.generation();
        let target = self.autosave_target();
        let history = self.history_dir();
        if let Ok(json) = project_file::to_json(&self.ed.project, self.ed.path.as_deref()) {
            std::thread::spawn(move || {
                if let Some(d) = target.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                if let Err(e) = std::fs::write(&target, &json) {
                    tracing::warn!("otomatik kayıt başarısız: {e}");
                }
                // Sürüm geçmişi: otomatik kayıtlar da zaman damgasıyla saklanır
                if let Err(e) = crate::project_tools::write_version(&history, &json) {
                    tracing::warn!("sürüm kaydedilemedi: {e}");
                }
            });
        }
    }

    pub(crate) fn recover_autosave(&mut self, path: &Path) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => {
                self.toasts.error(e.to_string());
                return;
            }
        };
        let original = original_of_autosave(path);
        match project_file::from_json(&text, original.as_deref()) {
            Ok(p) => {
                self.reset_session(Editor::new(Project::default(), original));
                let before = self.ed.project.clone();
                self.ed.project = p;
                self.ed.commit_from(&before, tr("Kurtarılan proje"));
                for a in self.ed.project.media.clone() {
                    self.store.ensure(&a);
                }
                self.dialogs.start_screen = false;
                self.toasts.success(tr("Proje kurtarıldı"));
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Kurtarılamadı"))),
        }
    }

    pub(crate) fn open_project_settings(&mut self) {
        self.dialogs.project_settings = Some(ProjectSettingsDialog {
            name: self.ed.project.name.clone(),
            settings: self.ed.project.settings.clone(),
            magnetic: self.ed.project.sequence.magnetic_main_track,
        });
    }

    #[cfg(test)]
    pub(crate) fn open_export_for_test(&mut self) {
        self.open_export();
    }

    pub(crate) fn open_export(&mut self) {
        if self.ed.duration().is_zero() {
            self.toasts.warn(tr("Dışa aktarılacak bir şey yok: zaman çizelgesi boş"));
            return;
        }
        self.dialogs.export = Some(ExportDialog::new(
            &self.ed.project,
            self.ed.path.as_deref(),
            self.prefs.last_export_dir.as_deref(),
            self.prefs.hardware_encode,
        ));
    }

    /// Dışa aktarma aralıkları: (başlangıç, bitiş, dosya yolu). İşaretçi bölümlerinde her
    /// bölüm `ad_01_işaretçi.mp4` gibi ayrı bir dosyadır.
    pub(crate) fn export_parts(
        &self,
        range: crate::dialogs::ExportRange,
        path: &std::path::Path,
    ) -> Vec<(Time, Time, std::path::PathBuf)> {
        use crate::dialogs::ExportRange;
        let end = self.ed.duration();
        match range {
            ExportRange::All => vec![(Time::ZERO, end, path.to_path_buf())],
            ExportRange::InOut => {
                let (a, b) = self.ed.range();
                vec![(a, b, path.to_path_buf())]
            }
            ExportRange::Selection => {
                let seq = &self.ed.project.sequence;
                let clips: Vec<&Clip> =
                    self.ed.selection.iter().filter_map(|id| seq.clip(*id)).collect();
                let a = clips.iter().map(|c| c.start).min().unwrap_or(Time::ZERO);
                let b = clips.iter().map(|c| c.end()).max().unwrap_or(end);
                vec![(a, b, path.to_path_buf())]
            }
            ExportRange::Markers => {
                let mut marks: Vec<&Marker> = self
                    .ed
                    .project
                    .sequence
                    .markers
                    .iter()
                    .filter(|m| m.time > Time::ZERO && m.time < end)
                    .collect();
                marks.sort_by_key(|m| m.time);
                let mut cuts: Vec<(Time, String)> = vec![(Time::ZERO, String::new())];
                cuts.extend(marks.iter().map(|m| (m.time, m.name.clone())));
                let stem =
                    path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let ext =
                    path.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                cuts.iter()
                    .enumerate()
                    .map(|(i, (a, name))| {
                        let b = cuts.get(i + 1).map(|c| c.0).unwrap_or(end);
                        let safe: String = name
                            .chars()
                            .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
                            .collect();
                        let file = if safe.trim_matches('_').is_empty() {
                            format!("{stem}_{:02}.{ext}", i + 1)
                        } else {
                            format!("{stem}_{:02}_{safe}.{ext}", i + 1)
                        };
                        (*a, b, dir.join(file))
                    })
                    .filter(|(a, b, _)| b > a)
                    .collect()
            }
        }
    }

    pub(crate) fn start_export_project(
        &mut self,
        project: Project,
        settings: regina_media::encode::ExportSettings,
        range: (Time, Time),
    ) {
        let Some((device, queue)) = self.gpu.clone() else {
            self.toasts.error(tr("GPU yok: dışa aktarılamıyor"));
            return;
        };
        if self.playback.is_playing() {
            self.playback.pause();
        }
        self.export_job = Some(regina_engine::start_export(
            project,
            settings,
            range,
            device,
            queue,
            self.store.clone(),
        ));
    }

    pub(crate) fn export_frame(&mut self) {
        let Some((device, queue)) = self.gpu.clone() else { return };
        let name = format!(
            "{}_{}.png",
            self.ed.project.name,
            self.ed.fps().time_to_frame(self.ed.playhead)
        );
        if let Some(p) = crate::fsdialog::FileDialog::new()
            .add_filter("PNG", &["png"])
            .set_file_name(name)
            .save_file()
        {
            match regina_engine::export::export_still(
                &self.ed.project,
                self.ed.playhead,
                &p,
                device,
                queue,
            ) {
                Ok(()) => {
                    self.toasts.success(format!("{}: {}", tr("Kare kaydedildi"), p.display()))
                }
                Err(e) => self.toasts.error(e),
            }
        }
    }

    // -----------------------------------------------------------------------
    // Kısayollar ve menüler
    // -----------------------------------------------------------------------

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let events: Vec<(Key, Modifiers)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        Some((*key, *modifiers))
                    }
                    _ => None,
                })
                .collect()
        });
        // Kısayol düzenleyicisi bir tuş bekliyor
        if let Some(cmd) = self.dialogs.capture {
            if let Some((key, mods)) = events.first().copied() {
                if key != Key::Escape {
                    let b = crate::keymap::Binding::from_input(key, mods);
                    match self.keymap.conflict(cmd, b) {
                        // Başka komutta: pencerede satır içi uyarı ve "Yine de ata"
                        Some(other) => self.dialogs.shortcut_conflict = Some((cmd, b, other)),
                        None => self.bind_key(cmd, b),
                    }
                }
                self.dialogs.capture = None;
                ctx.input_mut(|i| i.events.clear());
            }
            return;
        }
        // Asistan her çalışma alanında aynı kısayolla açılıp kapanır
        let mut events = events;
        if !self.dialogs.start_screen {
            let hit = events.iter().position(|&(key, mods)| {
                self.keymap.lookup(crate::keymap::Binding::from_input(key, mods))
                    == Some(crate::keymap::Cmd::Assistant)
            });
            if let Some(i) = hit {
                let (key, mods) = events.remove(i);
                ctx.input_mut(|inp| inp.consume_shortcut(&KeyboardShortcut::new(mods, key)));
                self.toggle_assistant();
            }
        }
        if self.img.is_active() && !self.dialogs.start_screen {
            self.image_shortcuts(ctx, &events);
            return;
        }
        if self.wave.is_active() && !self.dialogs.start_screen {
            self.wave_shortcuts(ctx, &events);
            return;
        }
        if self.daw.is_active() && !self.dialogs.start_screen {
            self.daw_shortcuts(ctx, &events);
            return;
        }
        self.img.space_pan = false;
        let text_focus = ctx.egui_wants_keyboard_input();
        for (key, mods) in events {
            if !text_focus && self.preview_hovered && !mods.command && !mods.alt {
                let step = if mods.shift { 10.0 } else { 1.0 };
                let d = match key {
                    Key::ArrowLeft => Some(Vec2::new(-step, 0.0)),
                    Key::ArrowRight => Some(Vec2::new(step, 0.0)),
                    Key::ArrowUp => Some(Vec2::new(0.0, -step)),
                    Key::ArrowDown => Some(Vec2::new(0.0, step)),
                    _ => None,
                };
                let visual = self.ed.primary_clip().is_some_and(|c| c.is_visual());
                if let (Some(d), true) = (d, visual) {
                    self.nudge_selection(d);
                    continue;
                }
            }
            let b = crate::keymap::Binding::from_input(key, mods);
            let Some(cmd) = self.keymap.lookup(b) else { continue };
            if text_focus && !cmd.global() {
                continue;
            }
            if b.ctrl {
                ctx.input_mut(|i| {
                    i.consume_shortcut(&KeyboardShortcut::new(mods, key));
                });
            }
            self.run_command(cmd);
        }
    }

    /// Bir kısayolu komuta ekler; aynı bağlamayı kullanan diğer komuttan kaldırır.
    pub(crate) fn bind_key(&mut self, cmd: crate::keymap::Cmd, b: crate::keymap::Binding) {
        use crate::keymap::set_bindings;
        if let Some(other) = self.keymap.conflict(cmd, b) {
            let rest: Vec<_> =
                self.keymap.bindings(other).into_iter().filter(|x| *x != b).collect();
            set_bindings(&mut self.prefs.shortcuts, other, rest);
            self.toasts.info(format!("{} → {}", b.format(), cmd.label()));
        }
        let mut list = self.keymap.bindings(cmd);
        if !list.contains(&b) {
            list.push(b);
        }
        set_bindings(&mut self.prefs.shortcuts, cmd, list);
        self.keymap = crate::keymap::Keymap::new(&self.prefs.shortcuts);
    }

    /// Bir komutu çalıştırır (kısayol, menü veya test).
    pub(crate) fn run_command(&mut self, cmd: crate::keymap::Cmd) {
        use crate::keymap::Cmd::*;
        use crate::panels::timeline::Tool;
        let src = self.source.hovered && self.source.asset.is_some();
        let fps = self.ed.fps();
        match cmd {
            PlayPause => {
                if src {
                    self.toggle_source_play()
                } else {
                    self.toggle_play()
                }
            }
            Split => self.split_at_playhead(),
            Delete => {
                if self.tl.key_sel.is_empty() {
                    self.delete_selection(false)
                } else {
                    self.delete_selected_keys()
                }
            }
            RippleDelete => self.delete_selection(true),
            Undo => self.undo(),
            Redo => self.redo(),
            Copy => {
                if self.tl.key_sel.is_empty() || !self.copy_keys() {
                    self.copy();
                    self.clipboard_keys = false;
                }
            }
            Cut => {
                self.cut();
                self.clipboard_keys = false;
            }
            Paste => {
                if !self.paste_keys() {
                    self.paste();
                }
            }
            Duplicate => self.duplicate(),
            SelectAll => self.select_all(),
            PrevFrame | NextFrame | PrevSecond | NextSecond => {
                let n = match cmd {
                    PrevFrame => -1,
                    NextFrame => 1,
                    PrevSecond => -fps.nominal(),
                    _ => fps.nominal(),
                };
                if src {
                    let f = fps.time_to_frame(self.source.playhead) + n;
                    self.source.playhead = fps.frame_to_time(f.max(0));
                    self.source.playing = false;
                } else {
                    self.step_frames(n)
                }
            }
            PrevEdit => self.step_edit_point(false),
            NextEdit => self.step_edit_point(true),
            GoStart => {
                if src {
                    self.source.playhead = Time::ZERO;
                } else {
                    self.seek(Time::ZERO, false)
                }
            }
            GoEnd => {
                let d = self.ed.duration();
                self.seek(d, false);
            }
            MarkIn => {
                if src {
                    self.source.in_point = Some(self.source.playhead);
                } else {
                    self.ed.in_point = Some(self.ed.playhead);
                }
            }
            MarkOut => {
                if src {
                    self.source.out_point = Some(self.source.playhead);
                } else {
                    self.ed.out_point = Some(self.ed.playhead);
                }
            }
            ClearInOut => {
                if src {
                    self.source.in_point = None;
                    self.source.out_point = None;
                } else {
                    self.ed.in_point = None;
                    self.ed.out_point = None;
                }
            }
            AddMarker => self.add_marker(),
            ToggleSnap => self.prefs.snapping = !self.prefs.snapping,
            ShuttleBack => self.shuttle(false),
            Stop => {
                if self.playback.is_playing() {
                    self.toggle_play();
                }
                self.source.playing = false;
            }
            ShuttleForward => self.shuttle(true),
            ZoomIn => self.tl.px_per_sec = (self.tl.px_per_sec * 1.4).min(2000.0),
            ZoomOut => self.tl.px_per_sec = (self.tl.px_per_sec / 1.4).max(0.5),
            New => self.request(PendingAction::New(self.ed.project.settings.clone())),
            Open => self.request(PendingAction::OpenDialog),
            Save => {
                self.save_project(false);
            }
            SaveAs => {
                self.save_project(true);
            }
            Import => self.import_dialog(),
            Export => self.open_export(),
            Fullscreen => self.preview_fullscreen = !self.preview_fullscreen,
            Deselect => {
                if self.pen_mask.is_some() {
                    self.pen_mask = None;
                } else if self.crop_mode.is_some() {
                    self.cancel_crop_mode();
                } else if self.preview_fullscreen {
                    self.preview_fullscreen = false;
                } else {
                    self.ed.selection.clear();
                    self.ed.selected_transition = None;
                }
            }
            ToolSelect => self.tl.tool = Tool::Select,
            ToolRipple => self.tl.tool = Tool::Ripple,
            ToolRoll => self.tl.tool = Tool::Roll,
            ToolSlip => self.tl.tool = Tool::Slip,
            ToolSlide => self.tl.tool = Tool::Slide,
            ToolRate => self.tl.tool = Tool::Rate,
            ToolRazor => self.tl.tool = Tool::Razor,
            Insert => self.source_edit(regina_core::pro::PlaceMode::Insert),
            Overwrite => self.source_edit(regina_core::pro::PlaceMode::Overwrite),
            MatchFrame => self.match_frame(),
            Nest => self.nest_selection(),
            RenderPreview => {
                if self.crop_mode.is_some() {
                    self.toggle_crop_mode();
                } else {
                    self.render_preview_range(false)
                }
            }
            CropTool => self.toggle_crop_mode(),
            ToggleRulers => self.show_rulers = !self.show_rulers,
            PasteAttributes => self.open_paste_attributes(),
            Angle(n) => self.switch_angle_at_playhead(n.saturating_sub(1) as usize),
            CommandPalette => self.palette.show(),
            Assistant => self.toggle_assistant(),
            UiZoomIn | UiZoomOut | UiZoomReset => {
                self.prefs.ui_scale = match cmd {
                    UiZoomIn => (self.prefs.ui_scale + 0.1).min(2.0),
                    UiZoomOut => (self.prefs.ui_scale - 0.1).max(0.8),
                    _ => 1.0,
                };
                self.theme_dirty = true;
                self.toasts.info(format!(
                    "{} %{:.0}",
                    tr("Arayüz ölçeği"),
                    self.prefs.ui_scale * 100.0
                ));
            }
            MaximizePanel => {
                let tab = self
                    .dock
                    .as_mut()
                    .and_then(|d| d.find_active_focused().map(|(_, t)| *t))
                    .unwrap_or(crate::dock::Tab::Program);
                self.toggle_maximize(tab);
            }
            Lift => self.lift_extract(false),
            Extract => self.lift_extract(true),
            ExtendEdit => self.extend_edit(),
            PasteInsert => self.paste_insert(),
            GroupClips => self.group_selection(true),
            UngroupClips => self.group_selection(false),
            AddClipMarker => self.add_clip_marker(),
            ReplaceEdit => self.replace_edit(None, None),
            CreateSubclip => self.create_subclip(),
            ToggleKeyLanes => self.tl.key_lanes = !self.tl.key_lanes,
            ToggleRubberBand => self.tl.rubber_band = !self.tl.rubber_band,
            ToggleTrackHeights => self.toggle_track_heights(),
            FindInSequence => {
                self.tl.search_focus = true;
                if let Some(d) = self.dock.as_mut() {
                    crate::dock::focus_tab(d, crate::dock::Tab::Timeline);
                }
            }
            ReverseKeys => self.reverse_selected_keys(),
            TargetVideo(n) => self.target_track(TrackKind::Video, n),
            TargetAudio(n) => self.target_track(TrackKind::Audio, n),
            FocusPanel(n) => {
                if let (Some(tab), Some(d)) =
                    (crate::dock::Tab::ALL.get(n.saturating_sub(1) as usize), self.dock.as_mut())
                {
                    crate::dock::focus_tab(d, *tab);
                }
            }
        }
    }

    fn poll_store_events(&mut self) {
        for ev in self.store.events() {
            if let regina_engine::StoreEvent::Failed(id, kind, e) = ev {
                let name = self.ed.project.asset(id).map(|a| a.name.clone()).unwrap_or_default();
                if kind != regina_engine::DerivedKind::Filmstrip {
                    self.toasts.warn(format!("{name}: {e}"));
                }
            }
        }
    }
}

impl eframe::App for ReginaApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Pencere küçültülmüşken de kaydı yönet
        self.record_poll(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        crate::widgets::clear_truncated(&ctx);
        self.resolve_pending_fill();
        self.contextual_tips();
        self.poll_imports();
        self.poll_analysis();
        self.poll_queue();
        self.poll_captions();
        self.poll_pack();
        self.poll_store_events();
        self.poll_assistant(&ctx);
        self.poll_links(&ctx);
        self.poll_agent(&ctx);
        self.record_poll(&ctx);
        self.update_playback(&ctx);
        self.handle_shortcuts(&ctx);
        self.handle_os_drops(&ctx);

        // Pencere başlığı
        let title = match (self.img.tab(), self.wave.tab(), self.daw.tab()) {
            (Some(t), _, _) if !self.dialogs.start_screen => format!("{} — Regina", t.title()),
            (None, Some(t), _) if !self.dialogs.start_screen => format!("{} — Regina", t.title()),
            (None, None, Some(t)) if !self.dialogs.start_screen => {
                format!("{} — Regina", t.title())
            }
            _ => self.ed.title(),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        // Kapatma isteği
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if let Some(i) = self.img.first_dirty() {
                // Önce kaydedilmemiş görseller; onaydan sonra kapatma yeniden istenir
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.img.active = Some(i);
                self.dialogs.start_screen = false;
                self.img.dialog = Some(crate::image_ws::dialogs::ImageDialog::ConfirmClose {
                    index: i,
                    quit: true,
                });
            } else if let Some(i) = self.wave.first_dirty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialogs.start_screen = false;
                self.activate_wave(Some(i));
                self.wave.dialog = Some(crate::wave_ws::dialogs::WaveDialog::ConfirmClose {
                    index: i,
                    quit: true,
                });
            } else if let Some(i) = self.daw.first_dirty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialogs.start_screen = false;
                self.activate_daw(Some(i));
                self.daw.dialog =
                    Some(crate::daw_ws::dialogs::DawDialog::ConfirmClose { index: i, quit: true });
            } else if self.ed.is_dirty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialogs.confirm = Some(PendingAction::Quit);
            } else {
                self.remove_autosave();
            }
        }
        if self.allow_close {
            self.remove_autosave();
            self.prefs.dock = self.dock.as_ref().map(crate::dock::sanitized);
            self.prefs.save();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        self.apply_theme_if_needed(&ctx);
        egui::Panel::top("menu")
            .exact_size(theme::metrics().toolbar_h)
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_1())
                    .inner_margin(egui::Margin::symmetric(6, 0))
                    .stroke(egui::Stroke::new(1.0, theme::border_subtle())),
            )
            .show(ui, |ui| {
                if self.img.is_active() && !self.dialogs.start_screen {
                    self.image_menu_bar(ui)
                } else if self.wave.is_active() && !self.dialogs.start_screen {
                    self.wave_menu_bar(ui)
                } else if self.daw.is_active() && !self.dialogs.start_screen {
                    self.daw_menu_bar(ui)
                } else {
                    self.menu_bar(ui)
                }
            });
        if !self.preview_fullscreen && !self.dialogs.start_screen {
            egui::Panel::bottom("status")
                .exact_size(theme::metrics().status_h)
                .frame(
                    egui::Frame::new()
                        .fill(theme::bg_1())
                        .inner_margin(egui::Margin::symmetric(8, 0))
                        .stroke(egui::Stroke::new(1.0, theme::bg_3())),
                )
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.assistant_status_button(ui);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            if self.img.is_active() {
                                self.image_status_ui(ui)
                            } else if self.wave.is_active() {
                                self.wave_status_ui(ui)
                            } else if self.daw.is_active() {
                                self.daw_status_ui(ui)
                            } else {
                                self.status_bar_ui(ui)
                            }
                        });
                    });
                });
            // Kalıcı durumlar toast yerine bantta (Ö4): hiçbir denetimi örtmez
            if self.gpu.is_none() && !self.gpu_banner_closed {
                egui::Panel::bottom("banner")
                    .frame(
                        egui::Frame::new()
                            .fill(theme::bg_1())
                            .inner_margin(egui::Margin::symmetric(8, 4)),
                    )
                    .show(ui, |ui| {
                        let msg =
                            tr("GPU (wgpu) başlatılamadı; önizleme ve dışa aktarma çalışmaz.");
                        if crate::widgets::banner(
                            ui,
                            crate::widgets::BannerKind::Error,
                            msg,
                            &[],
                            true,
                        ) == Some(usize::MAX)
                        {
                            self.gpu_banner_closed = true;
                        }
                    });
            }
        }
        if !self.dialogs.start_screen
            && !self.preview_fullscreen
            && (!self.img.tabs.is_empty()
                || !self.wave.tabs.is_empty()
                || !self.daw.tabs.is_empty())
        {
            // Belge sekmeleri: yalnız görsel / ses belgesi açıkken (video arayüzü değişmesin)
            egui::Panel::top("doc-tabs")
                .exact_size(theme::metrics().toolbar_h)
                .frame(
                    egui::Frame::new()
                        .fill(theme::bg_0())
                        .inner_margin(egui::Margin::symmetric(6, 0))
                        .stroke(egui::Stroke::new(1.0, theme::border_subtle())),
                )
                .show(ui, |ui| self.doc_tabs_ui(ui));
        }
        if self.assistant.open && !self.dialogs.start_screen && !self.preview_fullscreen {
            egui::Panel::right("assistant")
                .default_size(360.0)
                .size_range(280.0..=640.0)
                .resizable(true)
                .frame(egui::Frame::new().fill(theme::bg_1()).inner_margin(egui::Margin::same(8)))
                .show(ui, |ui| self.assistant_ui(ui));
        }
        if self.dialogs.start_screen {
            // Başlangıç ekranı tam pencere (Ö5): arkada editör görünmez
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::bg_1()))
                .show(ui, |ui| self.welcome_ui(ui));
        } else if self.preview_fullscreen {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::bg_0()))
                .show(ui, |ui| self.preview_ui(ui, frame));
        } else if self.img.is_active() {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::bg_0()))
                .show(ui, |ui| self.image_workspace_ui(ui));
        } else if self.wave.is_active() {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::bg_0()))
                .show(ui, |ui| self.wave_workspace_ui(ui));
        } else if self.daw.is_active() {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::bg_0()))
                .show(ui, |ui| self.daw_workspace_ui(ui));
        } else {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::bg_0()))
                .show(ui, |ui| self.dock_ui(ui, frame));
        }

        self.dialogs_ui(&ctx, frame);
        self.image_dialogs_ui(&ctx);
        self.image_batch_dialog_ui(&ctx);
        self.poll_image_batch();
        self.wave_dialogs_ui(&ctx);
        self.poll_wave_batch();
        self.daw_dialogs_ui(&ctx);
        self.daw_tick(&ctx);
        self.agent_prompt_ui(&ctx);
        self.command_palette_ui(&ctx);
        self.tour_ui(&ctx);
        if let Some(e) = self.ed.last_error.take() {
            self.toasts.warn(e);
        }
        self.toasts.show(&ctx);
        if let Some(a) = self.toasts.clicked.take() {
            match a {
                crate::widgets::ToastAction::Undo => self.undo(),
                crate::widgets::ToastAction::RevealLastExport => {
                    if let Some(p) = &self.last_export {
                        crate::panels::library::reveal(p);
                    }
                }
            }
        }
        self.autosave_tick();
        // Sürekli etkileşim bitince geri alma adımını kapat
        let busy = ctx.input(|i| i.pointer.any_down()) || ctx.egui_wants_keyboard_input();
        if !busy {
            self.ed.history.seal();
            for t in &mut self.img.tabs {
                t.history.seal();
            }
            for t in &mut self.wave.tabs {
                t.history.seal();
            }
            for t in &mut self.daw.tabs {
                t.history.seal();
            }
        }
        if self.last_gc.elapsed() > Duration::from_secs(5) {
            self.last_gc = Instant::now();
            self.frames.gc(Duration::from_secs(20));
        }
    }

    fn on_exit(&mut self) {
        self.prefs.dock = self.dock.as_ref().map(crate::dock::sanitized);
        self.prefs.save();
    }
}

fn autosave_path_for(project: &Path) -> PathBuf {
    let mut s = project.as_os_str().to_owned();
    s.push(".autosave");
    PathBuf::from(s)
}

fn original_of_autosave(path: &Path) -> Option<PathBuf> {
    let s = path.to_string_lossy();
    let base = s.strip_suffix(".autosave")?;
    let p = PathBuf::from(base);
    // Adsız projeler için özgün yol yok
    if p.parent().is_some_and(|d| d == autosave_dir()) { None } else { Some(p) }
}

fn is_newer(a: &Path, b: &Path) -> bool {
    match (
        std::fs::metadata(a).and_then(|m| m.modified()),
        std::fs::metadata(b).and_then(|m| m.modified()),
    ) {
        (Ok(x), Ok(y)) => x > y,
        _ => false,
    }
}

/// Adsız projelerin en yeni otomatik kaydı.
fn newest_autosave() -> Option<PathBuf> {
    std::fs::read_dir(autosave_dir())
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(".autosave"))
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}
