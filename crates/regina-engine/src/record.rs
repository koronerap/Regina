//! Ekran kaydı (Camtasia tarzı): ekran görüntüsü + mikrofon + sistem sesi + imleç verisi.
//!
//! - Görüntü: FFmpeg `gdigrab` aygıtı → H.264 (MP4)
//! - Ses: cpal giriş akışları → ayrı WAV dosyaları (sistem sesi WASAPI loopback ile)
//! - İmleç: 60 Hz örneklenen konum ve tıklamalar → JSON yan dosyası (imleç efektleri için)

#[cfg(windows)]
use crate::cursor::CursorSample;
use crate::cursor::CursorTrack;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use regina_core::Rational;
use regina_media::audio::WavStreamWriter;
use regina_media::encode::{EncodeSpeed, ExportSettings, Exporter, VideoCodec};
use regina_media::ffmpeg;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureRegion {
    /// Tüm sanal masaüstü (tüm monitörler).
    Desktop,
    /// Birincil monitör.
    Primary,
    /// Masaüstü koordinatlarında dikdörtgen.
    Rect { x: i32, y: i32, w: u32, h: u32 },
    /// Başlığıyla seçilen tek bir pencere.
    Window { title: String },
}

#[derive(Clone, Debug)]
pub struct RecordOptions {
    pub dir: PathBuf,
    pub name: String,
    pub region: CaptureRegion,
    pub fps: u32,
    pub draw_cursor: bool,
    pub mic: bool,
    pub system_audio: bool,
    pub cursor_data: bool,
    /// Ekranı kaydet (kapalıysa yalnızca kamera / ses).
    pub screen: bool,
    /// Web kamerası aygıtı ([`list_cameras`] adıyla); `None` = kamera yok.
    pub camera: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RecordingResult {
    /// Ekran kaydı (istenmişse).
    pub video: Option<PathBuf>,
    /// Web kamerası kaydı (istenmişse).
    pub camera: Option<PathBuf>,
    pub audio: Vec<PathBuf>,
    pub cursor: Option<PathBuf>,
    pub seconds: f64,
}

#[cfg(windows)]
mod win {
    /// HWND (işaretçi boyutunda tamsayı olarak).
    pub type Hwnd = isize;

    #[repr(C)]
    pub struct Point {
        pub x: i32,
        pub y: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct WinRect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn GetCursorPos(p: *mut Point) -> i32;
        pub fn GetAsyncKeyState(vk: i32) -> i16;
        pub fn GetSystemMetrics(i: i32) -> i32;
        pub fn EnumWindows(cb: extern "system" fn(Hwnd, isize) -> i32, lparam: isize) -> i32;
        pub fn IsWindowVisible(h: Hwnd) -> i32;
        pub fn IsIconic(h: Hwnd) -> i32;
        pub fn GetWindowTextLengthW(h: Hwnd) -> i32;
        pub fn GetWindowTextW(h: Hwnd, buf: *mut u16, max: i32) -> i32;
        pub fn GetWindowThreadProcessId(h: Hwnd, pid: *mut u32) -> u32;
        pub fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
        pub fn GetWindowRect(h: Hwnd, r: *mut WinRect) -> i32;
    }

    pub extern "system" fn collect_window(h: Hwnd, lparam: isize) -> i32 {
        // SAFETY: lparam, list_windows içindeki Vec'e işaret eder ve çağrı boyunca yaşar.
        let out = unsafe { &mut *(lparam as *mut Vec<String>) };
        unsafe {
            if IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, &mut pid);
            if pid == std::process::id() {
                return 1;
            }
            let len = GetWindowTextLengthW(h);
            if len <= 0 {
                return 1;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
            if n > 0 {
                let title = String::from_utf16_lossy(&buf[..n as usize]);
                if !title.trim().is_empty() && title != "Program Manager" {
                    out.push(title);
                }
            }
        }
        1
    }

    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

/// Kamera yakalama aygıtının FFmpeg adı.
fn camera_device() -> &'static str {
    if cfg!(windows) {
        "dshow"
    } else if cfg!(target_os = "macos") {
        "avfoundation"
    } else {
        "v4l2"
    }
}

/// Bağlı web kameraları (aygıt açılmadan listelenir).
pub fn list_cameras() -> Vec<String> {
    regina_media::init();
    ffmpeg::device::register_all();
    if cfg!(target_os = "linux") {
        let mut v: Vec<String> = std::fs::read_dir("/dev")
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path().display().to_string())
                    .filter(|p| p.starts_with("/dev/video"))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        return v;
    }
    if cfg!(target_os = "macos") {
        // avfoundation aygıt listesini API ile vermez; varsayılan kamera dizini
        return vec!["0".into()];
    }
    let Some(fmt) = ffmpeg::device::input::video().find(|f| f.name() == camera_device()) else {
        return Vec::new();
    };
    let ffmpeg::Format::Input(input_fmt) = &fmt else { return Vec::new() };
    let mut out = Vec::new();
    // SAFETY: biçim işaretçisi geçerli; liste FFmpeg tarafından ayrılır ve serbest bırakılır.
    unsafe {
        let mut list: *mut ffmpeg::ffi::AVDeviceInfoList = std::ptr::null_mut();
        let n = ffmpeg::ffi::avdevice_list_input_sources(
            input_fmt.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            &mut list,
        );
        if n > 0 && !list.is_null() {
            for i in 0..(*list).nb_devices as usize {
                let d = *(*list).devices.add(i);
                if d.is_null() {
                    continue;
                }
                let video = (0..(*d).nb_media_types as usize).any(|k| {
                    *(*d).media_types.add(k) == ffmpeg::ffi::AVMediaType::AVMEDIA_TYPE_VIDEO
                });
                let name_ptr = if (*d).device_description.is_null() {
                    (*d).device_name
                } else {
                    (*d).device_description
                };
                if video && !name_ptr.is_null() {
                    out.push(std::ffi::CStr::from_ptr(name_ptr).to_string_lossy().into_owned());
                }
            }
        }
        if !list.is_null() {
            ffmpeg::ffi::avdevice_free_list_devices(&mut list);
        }
    }
    out.dedup();
    out
}

/// Yakalama çözücüsünden kareleri H.264 dosyasına yazar (ekran ve kamera ortak döngüsü).
/// `size` verilmezse ilk karenin boyutu (çift sayıya yuvarlanmış) kullanılır.
pub fn capture_to_file(
    mut dec: regina_media::VideoDecoder,
    path: &Path,
    fps: u32,
    size: Option<(u32, u32)>,
    stop: &AtomicBool,
    frames: &AtomicU64,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<PathBuf, String> {
    let (w, h) = size.unwrap_or_else(|| {
        let (sw, sh) = dec.source_size();
        (sw.max(2) & !1, sh.max(2) & !1)
    });
    let tmp = path.with_extension("rec.mp4");
    let mut s = ExportSettings::new(&tmp, w, h, Rational::new(fps as i32, 1));
    s.video = Some(VideoCodec::H264);
    s.audio = None;
    s.crf = 18;
    s.speed = EncodeSpeed::Fast;
    s.keyframe_interval = Some(fps);
    let mut ex = match Exporter::new(s) {
        Ok(e) => e,
        Err(e) => {
            let _ = ready.send(Err(e.to_string()));
            return Err(e.to_string());
        }
    };
    let _ = ready.send(Ok(()));
    let mut buf: Vec<u8> = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        let f = match dec.next_frame() {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => {
                tracing::warn!("kare alınamadı: {e}");
                continue;
            }
        };
        let data = if f.width == w && f.height == h {
            &f.data
        } else {
            // Boyut farkı (ör. tek sayılı genişlik): kırp/doldur
            buf.clear();
            buf.resize((w * h * 4) as usize, 0);
            for row in 0..h.min(f.height) {
                let n = (w.min(f.width) * 4) as usize;
                let s0 = (row * f.width * 4) as usize;
                let d0 = (row * w * 4) as usize;
                buf[d0..d0 + n].copy_from_slice(&f.data[s0..s0 + n]);
            }
            &buf
        };
        ex.push_video(data).map_err(|e| e.to_string())?;
        frames.fetch_add(1, Ordering::Relaxed);
    }
    ex.finish().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(path.to_path_buf())
}

fn camera_thread(
    name: String,
    fps: u32,
    path: PathBuf,
    stop: Arc<AtomicBool>,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<PathBuf, String> {
    let fail = |e: String| -> Result<PathBuf, String> {
        let _ = ready.send(Err(e.clone()));
        Err(e)
    };
    ffmpeg::device::register_all();
    let dev = camera_device();
    let Some(fmt) = ffmpeg::device::input::video().find(|f| f.name() == dev) else {
        return fail(format!("{dev} kamera aygıtı bu FFmpeg derlemesinde yok"));
    };
    let input_name = match dev {
        "dshow" => format!("video={name}"),
        "avfoundation" => format!("{name}:none"),
        _ => name.clone(),
    };
    // Önce istenen kare hızıyla, olmazsa aygıt varsayılanıyla dene
    let mut attempts = vec![Some(fps), None];
    let ctx = loop {
        let Some(rate) = attempts.first().copied() else {
            return fail(format!("kamera açılamadı: {name}"));
        };
        attempts.remove(0);
        let mut dict = ffmpeg::Dictionary::new();
        if let Some(r) = rate {
            dict.set("framerate", &r.to_string());
        }
        if dev == "dshow" {
            dict.set("rtbufsize", "128M");
        }
        match ffmpeg::format::open_with(input_name.as_str(), &fmt, dict) {
            Ok(c) => break c,
            Err(e) => tracing::info!("kamera {input_name} ({rate:?} fps) açılamadı: {e}"),
        }
    };
    let input = match ctx {
        ffmpeg::format::context::Context::Input(i) => i,
        _ => return fail("beklenmeyen bağlam".into()),
    };
    let dec = match regina_media::VideoDecoder::from_input(input, Path::new(&input_name), None) {
        Ok(d) => d,
        Err(e) => return fail(e.to_string()),
    };
    let rate = dec.fps().nominal().clamp(1, 120) as u32;
    let frames = AtomicU64::new(0);
    capture_to_file(dec, &path, rate, None, &stop, &frames, &ready)
}

/// Kaydedilebilecek görünür pencerelerin başlıkları (Regina'nın kendi pencereleri hariç).
pub fn list_windows() -> Vec<String> {
    #[cfg(windows)]
    {
        let mut out: Vec<String> = Vec::new();
        unsafe {
            win::EnumWindows(win::collect_window, &mut out as *mut Vec<String> as isize);
        }
        out.sort_by_key(|t| t.to_lowercase());
        out.dedup();
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Başlığı verilen pencerenin masaüstü dikdörtgeni.
fn window_rect(title: &str) -> Option<(i32, i32, u32, u32)> {
    #[cfg(windows)]
    unsafe {
        let t = win::wide(title);
        let h = win::FindWindowW(std::ptr::null(), t.as_ptr());
        if h == 0 {
            return None;
        }
        let mut r = win::WinRect::default();
        if win::GetWindowRect(h, &mut r) == 0 {
            return None;
        }
        Some((r.left, r.top, (r.right - r.left).max(2) as u32, (r.bottom - r.top).max(2) as u32))
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        None
    }
}

/// Bölgenin masaüstü koordinatlarında (x, y, genişlik, yükseklik) karşılığı — çift boyutlu.
pub fn resolve_region(region: &CaptureRegion) -> (i32, i32, u32, u32) {
    let (x, y, w, h) = match region {
        CaptureRegion::Rect { x, y, w, h } => (*x, *y, *w, *h),
        CaptureRegion::Window { title } => window_rect(title).unwrap_or((0, 0, 2, 2)),
        #[cfg(windows)]
        CaptureRegion::Desktop => unsafe {
            (
                win::GetSystemMetrics(76),
                win::GetSystemMetrics(77),
                win::GetSystemMetrics(78) as u32,
                win::GetSystemMetrics(79) as u32,
            )
        },
        #[cfg(windows)]
        CaptureRegion::Primary => unsafe {
            (0, 0, win::GetSystemMetrics(0) as u32, win::GetSystemMetrics(1) as u32)
        },
        #[cfg(not(windows))]
        _ => (0, 0, 1920, 1080),
    };
    (x, y, w.max(2) & !1, h.max(2) & !1)
}

struct AudioCapture {
    _stream: cpal::Stream,
    writer: JoinHandle<Result<PathBuf, String>>,
}

pub struct Recorder {
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    video: Option<JoinHandle<Result<PathBuf, String>>>,
    camera: Option<JoinHandle<Result<PathBuf, String>>>,
    audio: Vec<AudioCapture>,
    cursor: Option<JoinHandle<CursorTrack>>,
    started: Instant,
    opts: RecordOptions,
    region: (i32, i32, u32, u32),
}

impl Recorder {
    pub fn start(opts: RecordOptions) -> Result<Recorder, String> {
        regina_media::init();
        std::fs::create_dir_all(&opts.dir).map_err(|e| e.to_string())?;
        if let CaptureRegion::Window { title } = &opts.region {
            if window_rect(title).is_none() {
                return Err(format!("pencere bulunamadı: {title}"));
            }
        }
        if !opts.screen && opts.camera.is_none() && !opts.mic && !opts.system_audio {
            return Err("kaydedilecek bir kaynak seçilmedi".into());
        }
        let region = resolve_region(&opts.region);
        let stop = Arc::new(AtomicBool::new(false));
        let frames = Arc::new(AtomicU64::new(0));
        let video_path = opts.dir.join(format!("{}.mp4", opts.name));

        // Görüntü iş parçacığı — aygıt bu iş parçacığında açılır, hata kanal üzerinden döner.
        let mut video = None;
        if opts.screen {
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
            let handle = {
                let stop = stop.clone();
                let frames = frames.clone();
                let opts2 = opts.clone();
                let path = video_path.clone();
                std::thread::Builder::new()
                    .name("regina-record-video".into())
                    .spawn(move || video_thread(opts2, region, path, stop, frames, ready_tx))
                    .map_err(|e| e.to_string())?
            };
            match ready_rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    let _ = handle.join();
                    return Err(e);
                }
                Err(_) => return Err("ekran yakalama başlatılamadı (zaman aşımı)".into()),
            }
            video = Some(handle);
        }
        // Web kamerası
        let mut camera = None;
        if let Some(name) = opts.camera.clone() {
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
            let path = opts.dir.join(format!("{}_kamera.mp4", opts.name));
            let stop2 = stop.clone();
            let fps = opts.fps;
            let handle = std::thread::Builder::new()
                .name("regina-record-camera".into())
                .spawn(move || camera_thread(name, fps, path, stop2, ready_tx))
                .map_err(|e| e.to_string())?;
            match ready_rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Ok(())) => camera = Some(handle),
                Ok(Err(e)) => {
                    let _ = handle.join();
                    if video.is_none() {
                        return Err(format!("kamera başlatılamadı: {e}"));
                    }
                    tracing::warn!("kamera kaydı başlatılamadı ({e}); yalnızca ekran kaydediliyor");
                }
                Err(_) => {
                    if video.is_none() {
                        stop.store(true, Ordering::SeqCst);
                        return Err("kamera başlatılamadı (zaman aşımı)".into());
                    }
                    // Geç açılırsa yine kaydedilir
                    tracing::warn!("kamera yavaş açılıyor; ekran kaydı sürüyor");
                    camera = Some(handle);
                }
            }
        }
        let started = Instant::now();

        let mut audio = Vec::new();
        let host = cpal::default_host();
        if opts.mic {
            match host.default_input_device() {
                Some(dev) => match start_audio(
                    dev,
                    false,
                    opts.dir.join(format!("{}_mikrofon.wav", opts.name)),
                    started,
                ) {
                    Ok(a) => audio.push(a),
                    Err(e) => tracing::warn!("mikrofon kaydı başlatılamadı: {e}"),
                },
                None => tracing::warn!("mikrofon bulunamadı"),
            }
        }
        if opts.system_audio {
            match host.default_output_device() {
                Some(dev) => match start_audio(
                    dev,
                    true,
                    opts.dir.join(format!("{}_sistem.wav", opts.name)),
                    started,
                ) {
                    Ok(a) => audio.push(a),
                    Err(e) => tracing::warn!("sistem sesi kaydı başlatılamadı: {e}"),
                },
                None => tracing::warn!("ses çıkış cihazı bulunamadı"),
            }
        }

        let cursor = if opts.cursor_data {
            let stop = stop.clone();
            Some(std::thread::spawn(move || cursor_thread(region, stop, started)))
        } else {
            None
        };
        let cursor = if opts.screen { cursor } else { None };
        tracing::info!(
            "kayıt başladı: ekran {:?}, kamera {:?}",
            opts.screen.then_some(region),
            opts.camera
        );
        Ok(Recorder { stop, frames, video, camera, audio, cursor, started, opts, region })
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    pub fn region(&self) -> (i32, i32, u32, u32) {
        self.region
    }

    /// Kaydı durdurur ve dosyaları sonlandırır.
    pub fn stop(mut self) -> Result<RecordingResult, String> {
        let seconds = self.started.elapsed().as_secs_f64();
        self.stop.store(true, Ordering::SeqCst);
        let video = match self.video.take() {
            Some(h) => Some(h.join().map_err(|_| "görüntü iş parçacığı çöktü")??),
            None => None,
        };
        let camera = match self.camera.take() {
            Some(h) => match h.join() {
                Ok(Ok(p)) => Some(p),
                Ok(Err(e)) => {
                    tracing::warn!("kamera kaydı yazılamadı: {e}");
                    None
                }
                Err(_) => None,
            },
            None => None,
        };
        let mut audio_paths = Vec::new();
        for a in self.audio.drain(..) {
            drop(a._stream);
            match a.writer.join() {
                Ok(Ok(p)) => audio_paths.push(p),
                Ok(Err(e)) => tracing::warn!("ses kaydı yazılamadı: {e}"),
                Err(_) => tracing::warn!("ses yazıcı çöktü"),
            }
        }
        let cursor = match (self.cursor.take(), &video) {
            (Some(h), Some(v)) => {
                let track = h.join().unwrap_or_default();
                let p = v.with_extension("cursor.json");
                track.save(&p).ok().map(|_| p)
            }
            _ => None,
        };
        let _ = &self.opts;
        Ok(RecordingResult { video, camera, audio: audio_paths, cursor, seconds })
    }
}

fn video_thread(
    opts: RecordOptions,
    (x, y, w, h): (i32, i32, u32, u32),
    path: PathBuf,
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<PathBuf, String> {
    let fail = |e: String| -> Result<PathBuf, String> {
        let _ = ready.send(Err(e.clone()));
        Err(e)
    };
    ffmpeg::device::register_all();
    // Platform yakalama aygıtı: Windows gdigrab, Linux x11grab, macOS avfoundation
    let device = if cfg!(windows) {
        "gdigrab"
    } else if cfg!(target_os = "macos") {
        "avfoundation"
    } else {
        "x11grab"
    };
    let Some(fmt) = ffmpeg::device::input::video().find(|f| f.name() == device) else {
        return fail(format!("{device} ekran yakalama aygıtı bu FFmpeg derlemesinde yok"));
    };
    let mut dict = ffmpeg::Dictionary::new();
    dict.set("framerate", &opts.fps.to_string());
    let input_name = match device {
        "gdigrab" => {
            dict.set("draw_mouse", if opts.draw_cursor { "1" } else { "0" });
            // Pencere kaydında gdigrab pencerenin tamamını alır; boyut ilk kareden belirlenir.
            match &opts.region {
                CaptureRegion::Window { title } => format!("title={title}"),
                _ => {
                    dict.set("offset_x", &x.to_string());
                    dict.set("offset_y", &y.to_string());
                    dict.set("video_size", &format!("{w}x{h}"));
                    "desktop".to_string()
                }
            }
        }
        "x11grab" => {
            dict.set("draw_mouse", if opts.draw_cursor { "1" } else { "0" });
            dict.set("video_size", &format!("{w}x{h}"));
            let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0.0".into());
            format!("{display}+{x},{y}")
        }
        _ => {
            // avfoundation: ana ekran (bölge kırpması dışa aktarmada yapılmaz; tam ekran kaydedilir)
            dict.set("capture_cursor", if opts.draw_cursor { "1" } else { "0" });
            dict.set("pixel_format", "uyvy422");
            "Capture screen 0:none".to_string()
        }
    };
    let ctx = match ffmpeg::format::open_with(input_name.as_str(), &fmt, dict) {
        Ok(c) => c,
        Err(e) => return fail(format!("ekran yakalama açılamadı: {e}")),
    };
    let input = match ctx {
        ffmpeg::format::context::Context::Input(i) => i,
        _ => return fail("beklenmeyen bağlam".into()),
    };
    let dec = match regina_media::VideoDecoder::from_input(input, Path::new(&input_name), None) {
        Ok(d) => d,
        Err(e) => return fail(e.to_string()),
    };
    let (w, h) = match &opts.region {
        CaptureRegion::Window { .. } => {
            let (sw, sh) = dec.source_size();
            (sw.max(2) & !1, sh.max(2) & !1)
        }
        _ => (w, h),
    };
    capture_to_file(dec, &path, opts.fps, Some((w, h)), &stop, &frames, &ready)
}

fn start_audio(
    device: cpal::Device,
    loopback: bool,
    path: PathBuf,
    started: Instant,
) -> Result<AudioCapture, String> {
    let supported =
        if loopback { device.default_output_config() } else { device.default_input_config() }
            .map_err(|e| e.to_string())?;
    let rate = supported.sample_rate();
    let channels = supported.channels();
    let format = supported.sample_format();
    let config = supported.config();
    let (tx, rx) = crossbeam_channel::unbounded::<Vec<f32>>();
    let err = |e: cpal::Error| tracing::warn!("ses kayıt akışı hatası: {e}");
    let stream = match format {
        cpal::SampleFormat::F32 => {
            let tx = tx.clone();
            device.build_input_stream::<f32, _, _>(
                config,
                move |d: &[f32], _| {
                    let _ = tx.send(d.to_vec());
                },
                err,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let tx = tx.clone();
            device.build_input_stream::<i16, _, _>(
                config,
                move |d: &[i16], _| {
                    let _ = tx.send(d.iter().map(|v| *v as f32 / 32768.0).collect());
                },
                err,
                None,
            )
        }
        cpal::SampleFormat::I32 => {
            let tx = tx.clone();
            device.build_input_stream::<i32, _, _>(
                config,
                move |d: &[i32], _| {
                    let _ = tx.send(d.iter().map(|v| *v as f32 / 2_147_483_648.0).collect());
                },
                err,
                None,
            )
        }
        other => return Err(format!("desteklenmeyen ses biçimi: {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    drop(tx);
    stream.play().map_err(|e| e.to_string())?;
    let writer = std::thread::spawn(move || -> Result<PathBuf, String> {
        let mut w = WavStreamWriter::create(&path, rate, channels).map_err(|e| e.to_string())?;
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(chunk) => w.write(&chunk).map_err(|e| e.to_string())?,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            }
            if loopback {
                // WASAPI loopback sessizlikte veri göndermez: boşluğu sessizlikle doldur.
                let expected = (started.elapsed().as_secs_f64() * rate as f64) as u64;
                let written = w.frames_written();
                let lag = expected.saturating_sub(written);
                if lag > (rate as u64 / 5) && rx.is_empty() {
                    let fill = (lag - rate as u64 / 20) as usize;
                    w.write(&vec![0.0; fill * channels as usize]).map_err(|e| e.to_string())?;
                }
            }
        }
        w.finish().map_err(|e| e.to_string())?;
        Ok(path)
    });
    Ok(AudioCapture { _stream: stream, writer })
}

// İmleç örnekleme şimdilik yalnız Windows'ta (GetCursorPos); diğer sistemlerde boş iz döner.
#[cfg_attr(not(windows), allow(unused_variables, unused_mut))]
fn cursor_thread(
    (ox, oy, w, h): (i32, i32, u32, u32),
    stop: Arc<AtomicBool>,
    started: Instant,
) -> CursorTrack {
    let mut track = CursorTrack { width: w, height: h, samples: Vec::new() };
    while !stop.load(Ordering::SeqCst) {
        #[cfg(windows)]
        unsafe {
            let mut p = win::Point { x: 0, y: 0 };
            if win::GetCursorPos(&mut p) != 0 {
                let down = (win::GetAsyncKeyState(0x01) as u16 & 0x8000) != 0;
                track.samples.push(CursorSample {
                    t: started.elapsed().as_secs_f64(),
                    x: (p.x - ox) as f32,
                    y: (p.y - oy) as f32,
                    down,
                });
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    track
}
