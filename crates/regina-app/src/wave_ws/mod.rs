//! Ses (dalga formu) düzenleyici çalışma alanı (Faz 11).
//!
//! Video projesinin ve görsellerin yanında ses belgeleri sekme olarak açılır. Her belge kendi
//! geçmişini (`regina_doc::History<WaveDoc>`) taşır; örnek parçaları paylaşıldığı için geri alma
//! anlık görüntüleri yalnız değişen parçaları kopyalar. Bütün düzenlemeler
//! `regina_wave::command::WaveCommand` ile yapılır.

pub mod dialogs;
pub mod menus;
pub mod panels;
pub mod player;
pub mod view;

use crate::app::ReginaApp;
use crate::i18n::{tr, tr_str};
use regina_audio::input::{AudioInput, InputShared};
use regina_doc::History;
use regina_wave::WaveDoc;
use regina_wave::command::{WaveCommand, apply_all_with, label_for};
use regina_wave::file::{AudioFormat, SaveOptions};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Görünüm kipi.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Waveform,
    Spectral,
    Both,
}

/// Fare aracı.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WaveTool {
    /// Zaman seçimi.
    Time,
    /// Spektrumda zaman × frekans dikdörtgeni.
    Spectral,
}

/// Spektral seçim (kare ve Hz).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SpecSel {
    pub a: usize,
    pub b: usize,
    pub lo_hz: f32,
    pub hi_hz: f32,
}

/// Açık ses belgesi.
pub struct WaveTab {
    pub uid: u64,
    pub doc: WaveDoc,
    pub history: History<WaveDoc>,
    pub path: Option<PathBuf>,
    pub view: view::WaveView,
    /// Zaman seçimi `[a, b)` (kare).
    pub sel: Option<(usize, usize)>,
    pub spec_sel: Option<SpecSel>,
    /// Düzenleme imleci (oynatma buradan başlar).
    pub cursor: usize,
    /// Düzenlenecek kanallar (`false` olanlar komutlardan hariç).
    pub channel_on: Vec<bool>,
    pub drag: view::WaveDrag,
    /// Değişiklik sayacı (önbellekler).
    pub stamp: u64,
    /// Ölçüm paneli sonucu (stamp ile).
    pub stats: Option<(u64, Option<(usize, usize)>, regina_wave::measure::Stats)>,
    pub spectrum: Option<(u64, Option<(usize, usize)>, Vec<f32>)>,
    /// Video projesindeki ses klibi ("Seste düzenle").
    pub linked_asset: Option<regina_core::AssetId>,
    /// Dosyanın son bilinen değiştirilme zamanı (dış değişiklik denetimi).
    pub disk_stamp: Option<std::time::SystemTime>,
    /// Dosya başka bir uygulamada değişti, sekmede kaydedilmemiş değişiklik var.
    pub conflict: bool,
}

impl WaveTab {
    pub fn new(uid: u64, doc: WaveDoc, path: Option<PathBuf>) -> Self {
        let n = doc.channel_count();
        let disk_stamp = path.as_deref().and_then(crate::links::file_stamp);
        WaveTab {
            uid,
            doc,
            history: History::with_limit(50),
            path,
            view: Default::default(),
            sel: None,
            spec_sel: None,
            cursor: 0,
            channel_on: vec![true; n],
            drag: view::WaveDrag::None,
            stamp: 1,
            stats: None,
            spectrum: None,
            linked_asset: None,
            disk_stamp,
            conflict: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    pub fn title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.doc.name.clone());
        if self.is_dirty() { format!("{name} •") } else { name }
    }

    pub fn touch(&mut self) {
        self.stamp += 1;
        let n = self.doc.frames();
        self.cursor = self.cursor.min(n);
        self.sel = self.sel.map(|(a, b)| (a.min(n), b.min(n))).filter(|(a, b)| b > a);
        if self.channel_on.len() != self.doc.channel_count() {
            self.channel_on = vec![true; self.doc.channel_count()];
        }
    }

    /// Seçili aralık (saniye); seçim yoksa `None`.
    pub fn sel_secs(&self) -> Option<(f64, f64)> {
        self.sel.map(|(a, b)| (self.doc.secs(a), self.doc.secs(b)))
    }

    /// Komutlardaki kanal listesi: hepsi açıksa `None`.
    pub fn channels_arg(&self) -> Option<Vec<usize>> {
        if self.channel_on.iter().all(|c| *c) {
            None
        } else {
            Some(
                self.channel_on.iter().enumerate().filter(|(_, on)| **on).map(|(i, _)| i).collect(),
            )
        }
    }

    pub fn run(&mut self, cmds: Vec<WaveCommand>) -> Result<Vec<Value>, String> {
        let label = label_for(&cmds);
        self.run_labeled(&label, cmds)
    }

    pub fn run_labeled(
        &mut self,
        label: &str,
        cmds: Vec<WaveCommand>,
    ) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        let plugins = || -> Box<dyn regina_audio::dsp::PluginProcessor> {
            Box::new(regina_audio::clap::ClapProcessor::default())
        };
        let ctx = regina_wave::command::Ctx { plugins: Some(&plugins) };
        let res = self.history.apply(&mut self.doc, label, |d| {
            out = apply_all_with(d, &cmds, &ctx)?;
            Ok::<(), regina_wave::command::CommandError>(())
        });
        self.history.seal();
        self.touch();
        res.map(|_| out).map_err(|e| e.message)
    }

    /// Belgeyi dışarıda hazırlanmış bir sürümle değiştirir (ajan, kayıt, yapıştır).
    pub fn replace(&mut self, label: &str, doc: WaveDoc) {
        let before = std::mem::replace(&mut self.doc, doc);
        self.history.record(before, label);
        self.history.seal();
        self.touch();
    }

    pub fn undo(&mut self) -> Option<String> {
        let l = self.history.undo(&mut self.doc);
        self.touch();
        l
    }

    pub fn redo(&mut self) -> Option<String> {
        let l = self.history.redo(&mut self.doc);
        self.touch();
        l
    }

    pub fn jump(&mut self, undo_steps: usize, redo_steps: usize) {
        for _ in 0..undo_steps {
            self.history.undo(&mut self.doc);
        }
        for _ in 0..redo_steps {
            self.history.redo(&mut self.doc);
        }
        self.touch();
    }
}

/// Süren kayıt.
pub struct WaveRecorder {
    _input: AudioInput,
    pub shared: Arc<InputShared>,
    buf: Arc<Mutex<Vec<f32>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub tab: u64,
    /// Ekleme konumu ve (punch-in) değiştirilecek aralığın sonu.
    pub at: usize,
    pub replace_end: Option<usize>,
    pub rate: u32,
    pub channels: usize,
    pub device: String,
}

impl WaveRecorder {
    fn start(
        device: Option<&str>,
        tab: u64,
        at: usize,
        replace_end: Option<usize>,
    ) -> Result<Self, String> {
        let (input, mut consumer) = AudioInput::open(device, 4.0)?;
        let buf = Arc::new(Mutex::new(Vec::<f32>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (b2, s2) = (buf.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("regina-wave-rec".into())
            .spawn(move || {
                loop {
                    let done = s2.load(Ordering::Relaxed);
                    let n = consumer.slots();
                    if n > 0 {
                        if let Ok(chunk) = consumer.read_chunk(n) {
                            let (a, b) = chunk.as_slices();
                            if let Ok(mut g) = b2.lock() {
                                g.extend_from_slice(a);
                                g.extend_from_slice(b);
                            }
                            chunk.commit_all();
                        }
                    }
                    if done {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(WaveRecorder {
            shared: input.shared(),
            rate: input.sample_rate(),
            channels: input.channels() as usize,
            device: input.device_name().to_string(),
            _input: input,
            buf,
            stop,
            thread: Some(thread),
            tab,
            at,
            replace_end,
        })
    }

    /// Kaydedilen süre (saniye).
    pub fn seconds(&self) -> f64 {
        let n = self.buf.lock().map(|g| g.len()).unwrap_or(0);
        n as f64 / (self.rate as f64 * self.channels.max(1) as f64)
    }

    pub fn peaks(&self) -> [f32; 2] {
        [
            f32::from_bits(self.shared.peak[0].load(Ordering::Relaxed)),
            f32::from_bits(self.shared.peak[1].load(Ordering::Relaxed)),
        ]
    }

    /// Durdurur; iç içe örnekleri döner.
    fn finish(mut self) -> Vec<f32> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.buf.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default()
    }
}

/// Kaydı belgenin hızına ve kanallarına uyarlar.
pub fn conform_recording(data: &[f32], rate: u32, channels: usize, doc: &WaveDoc) -> Vec<Vec<f32>> {
    let n = channels.max(1);
    let frames = data.len() / n;
    let cols: Vec<Vec<f32>> =
        (0..n).map(|c| (0..frames).map(|f| data[f * n + c]).collect()).collect();
    let dst = doc.channel_count().max(1);
    let mapped: Vec<Vec<f32>> = (0..dst)
        .map(|c| {
            if n == 1 {
                cols[0].clone()
            } else if dst == 1 {
                (0..frames).map(|f| cols.iter().map(|col| col[f]).sum::<f32>() / n as f32).collect()
            } else {
                cols[c.min(n - 1)].clone()
            }
        })
        .collect();
    if rate == doc.sample_rate {
        mapped
    } else {
        let ratio = doc.sample_rate as f64 / rate as f64;
        mapped.iter().map(|v| regina_wave::ops::resample_vec(v, ratio)).collect()
    }
}

/// Ses düzenleyicinin uygulama durumu.
pub struct WaveWorkspace {
    pub tabs: Vec<WaveTab>,
    /// Etkin ses sekmesi; `None` = başka belge.
    pub active: Option<usize>,
    pub tool: WaveTool,
    pub mode: ViewMode,
    pub dialog: Option<dialogs::WaveDialog>,
    pub clipboard: Option<WaveDoc>,
    pub player: player::WavePlayer,
    pub recorder: Option<WaveRecorder>,
    pub input_device: Option<String>,
    pub looped: bool,
    pub follow: bool,
    /// Spektrogram dB tabanı.
    pub spec_floor: f32,
    pub spec_log: bool,
    /// Süren toplu işlem.
    pub batch: Option<dialogs::BatchJob>,
    next_uid: u64,
}

impl Default for WaveWorkspace {
    fn default() -> Self {
        WaveWorkspace {
            tabs: Vec::new(),
            active: None,
            tool: WaveTool::Time,
            mode: ViewMode::Waveform,
            dialog: None,
            clipboard: None,
            player: Default::default(),
            recorder: None,
            input_device: None,
            looped: false,
            follow: true,
            spec_floor: -100.0,
            spec_log: true,
            batch: None,
            next_uid: 1,
        }
    }
}

impl WaveWorkspace {
    pub fn tab(&self) -> Option<&WaveTab> {
        self.active.and_then(|i| self.tabs.get(i))
    }

    pub fn tab_mut(&mut self) -> Option<&mut WaveTab> {
        self.active.and_then(|i| self.tabs.get_mut(i))
    }

    pub fn is_active(&self) -> bool {
        self.tab().is_some()
    }

    pub fn open_doc(&mut self, doc: WaveDoc, path: Option<PathBuf>) -> usize {
        let uid = self.next_uid;
        self.next_uid += 1;
        let mut tab = WaveTab::new(uid, doc, path);
        tab.history.mark_saved();
        self.tabs.push(tab);
        let i = self.tabs.len() - 1;
        self.active = Some(i);
        i
    }

    pub fn close(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        if self.player.tab == Some(self.tabs[i].uid) {
            self.player.stop();
        }
        self.tabs.remove(i);
        self.active = match self.active {
            Some(a) if a == i => {
                if self.tabs.is_empty() {
                    None
                } else {
                    Some(i.min(self.tabs.len() - 1))
                }
            }
            Some(a) if a > i => Some(a - 1),
            other => other,
        };
    }

    pub fn find_path(&self, path: &Path) -> Option<usize> {
        self.tabs.iter().position(|t| t.path.as_deref() == Some(path))
    }

    pub fn by_uid(&self, uid: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.uid == uid)
    }

    pub fn first_dirty(&self) -> Option<usize> {
        self.tabs.iter().position(|t| t.is_dirty())
    }

    /// Etkin belgenin oynatılıyor olması.
    pub fn playing_here(&self) -> bool {
        self.player.is_playing() && self.tab().is_some_and(|t| self.player.tab == Some(t.uid))
    }
}

/// Ses dosyası filtreleri (aç).
pub fn open_filters() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (tr("Bütün ses dosyaları"), regina_wave::file::OPEN_EXTENSIONS.to_vec()),
        (tr("Regina ses belgesi"), vec!["raudio"]),
        ("WAV", vec!["wav", "wave"]),
        ("MP3", vec!["mp3"]),
        ("FLAC", vec!["flac"]),
        ("AAC / M4A", vec!["m4a", "aac"]),
        ("Ogg / Opus", vec!["ogg", "opus"]),
    ]
}

impl ReginaApp {
    /// Ses sekmesini etkin yapar (görsel sekmesi kapanmaz, yalnız arkaya geçer).
    pub(crate) fn activate_wave(&mut self, i: Option<usize>) {
        self.wave.active = i;
        if i.is_some() {
            self.img.active = None;
            self.daw.active = None;
            self.dialogs.start_screen = false;
        }
    }

    /// Etkin ses sekmesinde komut çalıştırır; hatayı bildirir.
    pub(crate) fn wave_run(&mut self, cmds: Vec<WaveCommand>) -> Option<Vec<Value>> {
        let tab = self.wave.tab_mut()?;
        match tab.run(cmds) {
            Ok(v) => Some(v),
            Err(e) => {
                self.toasts.warn(tr_str(&e));
                None
            }
        }
    }

    pub(crate) fn wave_run1(&mut self, cmd: WaveCommand) {
        let _ = self.wave_run(vec![cmd]);
    }

    pub(crate) fn new_wave_dialog(&mut self) {
        self.dialogs.start_screen = false;
        self.wave.dialog = Some(dialogs::WaveDialog::new_audio());
    }

    pub(crate) fn create_wave(&mut self, name: &str, rate: u32, channels: usize, secs: f64) {
        let doc = WaveDoc::new(name, rate, channels, (secs * rate as f64).round() as usize);
        let i = self.wave.open_doc(doc, None);
        self.activate_wave(Some(i));
    }

    pub(crate) fn open_wave_dialog(&mut self) {
        let mut dlg = crate::fsdialog::FileDialog::new().set_title(tr("Ses aç"));
        for (name, exts) in open_filters() {
            dlg = dlg.add_filter(name, &exts);
        }
        if let Some(d) = &self.prefs.last_import_dir {
            dlg = dlg.set_directory(d);
        }
        if let Some(paths) = dlg.pick_files() {
            for p in paths {
                self.open_wave(&p);
            }
        }
    }

    /// Ses dosyasını açar (zaten açıksa o sekmeye geçer).
    pub(crate) fn open_wave(&mut self, path: &Path) -> bool {
        // Çok kanallı oturum DAW'da açılır
        if regina_seq::file::is_session(path) {
            return self.open_session_path(path);
        }
        if let Some(i) = self.wave.find_path(path) {
            self.activate_wave(Some(i));
            return true;
        }
        match regina_wave::file::open(path) {
            Ok(doc) => {
                let i = self.wave.open_doc(doc, Some(path.to_path_buf()));
                self.activate_wave(Some(i));
                if let Some(d) = path.parent() {
                    self.prefs.last_import_dir = Some(d.to_path_buf());
                }
                self.prefs.add_recent_audio(path);
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Ses açılamadı")));
                false
            }
        }
    }

    /// Etkin sesi kaydeder. `.raudio` dışındaki biçimlerde işaretçiler kaybolur, raf işlenir.
    pub(crate) fn save_wave(&mut self, save_as: bool) -> bool {
        let Some(tab) = self.wave.tab() else { return false };
        let target = if save_as || tab.path.is_none() {
            let stem = tab
                .path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| tab.doc.name.clone());
            let dlg = crate::fsdialog::FileDialog::new()
                .set_title(tr("Sesi kaydet"))
                .set_file_name(format!("{stem}.raudio"))
                .add_filter(tr("Regina ses belgesi"), &["raudio"])
                .add_filter("WAV", &["wav"])
                .add_filter("FLAC", &["flac"])
                .add_filter("MP3", &["mp3"])
                .add_filter("AAC / M4A", &["m4a"])
                .add_filter("Ogg / Opus", &["ogg"]);
            match dlg.save_file() {
                Some(p) => p,
                None => return false,
            }
        } else {
            tab.path.clone().unwrap_or_default()
        };
        self.save_wave_to(&target)
    }

    pub(crate) fn save_wave_to(&mut self, path: &Path) -> bool {
        let bitrate = self.prefs.audio_bitrate;
        let Some(tab) = self.wave.tab_mut() else { return false };
        let Some(format) = AudioFormat::from_path(path) else {
            self.toasts.error(tr("Bilinmeyen ses biçimi"));
            return false;
        };
        let lost_markers = format != AudioFormat::Raudio && !tab.doc.markers.is_empty();
        let rack = format != AudioFormat::Raudio && tab.doc.has_rack();
        match regina_wave::file::save(&tab.doc, path, SaveOptions { format, bitrate }) {
            Ok(()) => {
                tab.path = Some(path.to_path_buf());
                tab.history.mark_saved();
                tab.disk_stamp = crate::links::file_stamp(path);
                tab.conflict = false;
                let linked = tab.linked_asset;
                self.prefs.add_recent_audio(path);
                if lost_markers {
                    self.toasts
                        .info(tr("İşaretçiler ve bölgeler yalnız .raudio belgesinde saklanır"));
                } else if rack {
                    self.toasts.info(tr("Efekt rafı dosyaya işlendi"));
                } else {
                    self.toasts.success(tr("Ses kaydedildi"));
                }
                if let Some(id) = linked {
                    self.refresh_linked_audio(id, path);
                }
                true
            }
            Err(e) => {
                self.toasts.error(format!("{}: {e}", tr("Kaydedilemedi")));
                false
            }
        }
    }

    pub(crate) fn close_wave(&mut self, i: usize) {
        if self.wave.tabs.get(i).is_some_and(|t| t.is_dirty()) {
            self.activate_wave(Some(i));
            self.wave.dialog = Some(dialogs::WaveDialog::ConfirmClose { index: i, quit: false });
        } else {
            self.wave.close(i);
        }
    }

    // --- Pano ---

    /// Kopyala / kes: seçimi panoya alır (seçim yoksa bütün belge).
    pub(crate) fn wave_copy(&mut self, cut: bool) {
        let Some(tab) = self.wave.tab() else { return };
        let (a, b) = tab.sel.unwrap_or((0, tab.doc.frames()));
        if b <= a {
            return;
        }
        let mut part = tab.doc.slice(a, b);
        part.rack.clear();
        let (s, e) = (tab.doc.secs(a), tab.doc.secs(b));
        self.wave.clipboard = Some(part);
        if cut {
            self.wave_run1(WaveCommand::Delete { start: s, end: e });
            if let Some(t) = self.wave.tab_mut() {
                t.cursor = a;
                t.sel = None;
            }
        }
    }

    /// Yapıştır: seçimin yerine (yoksa imlece) ekler.
    pub(crate) fn wave_paste(&mut self) {
        let Some(clip) = self.wave.clipboard.clone() else {
            self.toasts.info(tr("Pano boş"));
            return;
        };
        let Some(tab) = self.wave.tab_mut() else { return };
        let mut doc = tab.doc.clone();
        let (at, end) = tab.sel.unwrap_or((tab.cursor, tab.cursor));
        let mut src = clip;
        if src.sample_rate != doc.sample_rate {
            regina_wave::ops::resample(&mut src, doc.sample_rate);
        }
        if end > at {
            regina_wave::ops::delete(&mut doc, at, end);
        }
        let n = src.channel_count();
        let data = src.interleaved(0, src.frames());
        regina_wave::ops::insert_interleaved(&mut doc, at, &data, n);
        let len = src.frames();
        tab.replace("Yapıştır", doc);
        tab.sel = Some((at, at + len));
        tab.cursor = at + len;
    }

    // --- Oynatma ---

    pub(crate) fn wave_toggle_play(&mut self) {
        if self.wave.player.is_playing() {
            self.wave_stop();
        } else {
            self.wave_play(false);
        }
    }

    /// Oynatır: seçim varsa seçimi (döngü açıksa döngüyle), yoksa imleçten sona.
    pub(crate) fn wave_play(&mut self, from_start: bool) {
        let looped = self.wave.looped;
        let Some(tab) = self.wave.tab() else { return };
        let n = tab.doc.frames();
        if n == 0 {
            return;
        }
        let (from, to) = match tab.sel {
            Some((a, b)) if !from_start => (a, b),
            _ => {
                let c = if from_start || tab.cursor >= n { 0 } else { tab.cursor };
                (c, n)
            }
        };
        let req = player::PlayRequest {
            doc: tab.doc.clone(),
            from,
            to,
            looped: looped && tab.sel.is_some(),
            rack: tab.doc.rack.iter().filter(|e| e.enabled).cloned().collect(),
        };
        let uid = tab.uid;
        self.ed_pause_for_wave();
        self.wave.player.play(uid, req);
    }

    /// Ön dinleme: işlenmiş bir kopyayı oynatır (iletişim kutusundaki "Önizle").
    pub(crate) fn wave_preview(&mut self, doc: WaveDoc) {
        let Some(tab) = self.wave.tab() else { return };
        let uid = tab.uid;
        let n = doc.frames();
        if n == 0 {
            return;
        }
        let rack = doc.rack.iter().filter(|e| e.enabled).cloned().collect();
        self.ed_pause_for_wave();
        self.wave
            .player
            .play(uid, player::PlayRequest { doc, from: 0, to: n, looped: false, rack });
    }

    pub(crate) fn wave_stop(&mut self) {
        self.wave.player.stop();
    }

    /// Video oynatması sürüyorsa durdurur (iki çıkış aynı anda çalmasın).
    fn ed_pause_for_wave(&mut self) {
        self.daw_stop();
        if self.playback.is_playing() {
            self.toggle_play();
        }
    }

    // --- Kayıt ---

    pub(crate) fn wave_toggle_record(&mut self) {
        if self.wave.recorder.is_some() {
            self.wave_stop_record();
            return;
        }
        if self.wave.tab().is_none() {
            // Kayıt için boş belge
            self.create_wave(tr("Kayıt"), 48_000, 1, 0.0);
        }
        let Some(tab) = self.wave.tab() else { return };
        // Punch-in: seçim varsa yerine kaydedilir, yoksa imlece eklenir
        let (at, end) = match tab.sel {
            Some((a, b)) => (a, Some(b)),
            None => (tab.cursor, None),
        };
        let uid = tab.uid;
        self.wave_stop();
        match WaveRecorder::start(self.wave.input_device.as_deref(), uid, at, end) {
            Ok(r) => {
                self.toasts.info(format!("{} {}", tr("Kayıt:"), r.device));
                self.wave.recorder = Some(r);
            }
            Err(e) => self.toasts.error(format!("{}: {e}", tr("Kayıt başlatılamadı"))),
        }
    }

    pub(crate) fn wave_stop_record(&mut self) {
        let Some(r) = self.wave.recorder.take() else { return };
        let (uid, at, end, rate, channels) = (r.tab, r.at, r.replace_end, r.rate, r.channels);
        let data = r.finish();
        let Some(i) = self.wave.by_uid(uid) else { return };
        let tab = &mut self.wave.tabs[i];
        let mut doc = tab.doc.clone();
        if doc.frames() == 0 {
            // Boş belge cihaz hızını alır
            doc.sample_rate = rate.clamp(regina_wave::MIN_RATE, regina_wave::MAX_RATE);
            if channels >= 2 && doc.channel_count() == 1 {
                doc.channels.push(Default::default());
            }
        }
        let cols = conform_recording(&data, rate, channels, &doc);
        let len = cols.first().map(|c| c.len()).unwrap_or(0);
        if len == 0 {
            return;
        }
        let at = at.min(doc.frames());
        if let Some(e) = end {
            let e = e.min(doc.frames());
            regina_wave::ops::delete(&mut doc, at, e);
        }
        // Önce sessizlik ekle (işaretçiler kayar), sonra üzerine yaz
        regina_wave::ops::insert_silence(&mut doc, at, len);
        for (c, col) in cols.iter().enumerate() {
            doc.channels[c].write(at, col);
        }
        tab.replace("Kayıt", doc);
        tab.sel = Some((at, at + len));
        tab.cursor = at + len;
        self.toasts.success(format!(
            "{} {:.1} {}",
            tr("Kaydedildi:"),
            len as f64 / tab.doc.sample_rate as f64,
            tr("sn")
        ));
    }

    // --- Dinamik bağlantı ---

    /// "Seste düzenle": video projesindeki ses varlığını düzenleyicide açar.
    pub(crate) fn edit_asset_in_audio_editor(&mut self, id: regina_core::AssetId) {
        let Some(path) = self.ed.project.asset(id).map(|a| a.path.clone()) else { return };
        if self.open_wave(&path) {
            if let Some(t) = self.wave.tab_mut() {
                t.linked_asset = Some(id);
            }
            self.toasts.info(tr("Kaydettiğinizde video projesindeki klip güncellenir"));
        }
    }

    /// Bağlı ses kaydedildi: varlık yeni dosyayı gösterir ve ses önbellekleri yenilenir.
    pub(crate) fn refresh_linked_audio(&mut self, id: regina_core::AssetId, path: &Path) {
        if self.ed.project.asset(id).is_none() {
            return;
        }
        // Video .raudio okuyamaz: bağlantı korunur, kullanıcı uyarılır
        if AudioFormat::from_path(path) == Some(AudioFormat::Raudio) {
            self.toasts.info(tr("Video klibi güncellemek için sesi WAV / FLAC olarak da kaydedin"));
            return;
        }
        // Süre değişmiş olabilir: dosyayı yeniden incele
        let info = regina_media::probe(path).ok();
        let new_path = path.to_path_buf();
        self.ed.apply(tr("Sesi güncelle"), |p| {
            let a = p.asset_mut(id).ok_or(regina_core::edit::EditError::AssetNotFound)?;
            a.path = new_path;
            a.missing = false;
            if let Some(i) = info {
                a.duration = i.duration;
                a.audio = i.audio;
                a.file_size = i.file_size;
            }
            Ok(())
        });
        self.store.forget(id);
        if let Some(a) = self.ed.project.asset(id).cloned() {
            self.store.ensure(&a);
        }
        self.refresh_linked_asset(id);
    }
}
