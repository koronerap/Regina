//! CLAP eklenti barındırma (Windows).
//!
//! CLAP'in kararlı C ABI'si doğrudan tanımlanır; harici bağımlılık yoktur. Desteklenenler:
//! standart klasörlerde tarama, eklenti örneği ([`ClapInstance`]: ana iş parçacığında
//! oluşturma / etkinleştirme, ses iş parçacığında bellek ayırmadan işleme), mono / stereo
//! portlar, gecikme bildirimi (`clap.latency`, DAW gecikme telafisi) ve parametreler
//! (`clap.params`; efekt parametresi `p<kimlik>` → olay). Eklenti arayüzü (GUI) henüz yoktur.

use regina_core::{AudioEffect, EffectId};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};

/// Taranan bir eklenti.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginInfo {
    pub path: PathBuf,
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub features: Vec<String>,
}

// --- CLAP ABI (clap/version.h, entry.h, factory/plugin-factory.h, host.h, plugin.h, process.h) ---

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ClapVersion {
    pub major: u32,
    pub minor: u32,
    pub revision: u32,
}

const CLAP_VERSION: ClapVersion = ClapVersion { major: 1, minor: 2, revision: 0 };

#[repr(C)]
pub struct ClapPluginEntry {
    pub clap_version: ClapVersion,
    pub init: Option<unsafe extern "C" fn(*const c_char) -> bool>,
    pub deinit: Option<unsafe extern "C" fn()>,
    pub get_factory: Option<unsafe extern "C" fn(*const c_char) -> *const c_void>,
}

#[repr(C)]
pub struct ClapPluginDescriptor {
    pub clap_version: ClapVersion,
    pub id: *const c_char,
    pub name: *const c_char,
    pub vendor: *const c_char,
    pub url: *const c_char,
    pub manual_url: *const c_char,
    pub support_url: *const c_char,
    pub version: *const c_char,
    pub description: *const c_char,
    pub features: *const *const c_char,
}

#[repr(C)]
pub struct ClapPluginFactory {
    pub get_plugin_count: Option<unsafe extern "C" fn(*const ClapPluginFactory) -> u32>,
    pub get_plugin_descriptor:
        Option<unsafe extern "C" fn(*const ClapPluginFactory, u32) -> *const ClapPluginDescriptor>,
    pub create_plugin: Option<
        unsafe extern "C" fn(
            *const ClapPluginFactory,
            *const ClapHost,
            *const c_char,
        ) -> *const ClapPlugin,
    >,
}

#[repr(C)]
pub struct ClapHost {
    pub clap_version: ClapVersion,
    pub host_data: *mut c_void,
    pub name: *const c_char,
    pub vendor: *const c_char,
    pub url: *const c_char,
    pub version: *const c_char,
    pub get_extension:
        Option<unsafe extern "C" fn(*const ClapHost, *const c_char) -> *const c_void>,
    pub request_restart: Option<unsafe extern "C" fn(*const ClapHost)>,
    pub request_process: Option<unsafe extern "C" fn(*const ClapHost)>,
    pub request_callback: Option<unsafe extern "C" fn(*const ClapHost)>,
}

#[repr(C)]
pub struct ClapPlugin {
    pub desc: *const ClapPluginDescriptor,
    pub plugin_data: *mut c_void,
    pub init: Option<unsafe extern "C" fn(*const ClapPlugin) -> bool>,
    pub destroy: Option<unsafe extern "C" fn(*const ClapPlugin)>,
    pub activate: Option<unsafe extern "C" fn(*const ClapPlugin, f64, u32, u32) -> bool>,
    pub deactivate: Option<unsafe extern "C" fn(*const ClapPlugin)>,
    pub start_processing: Option<unsafe extern "C" fn(*const ClapPlugin) -> bool>,
    pub stop_processing: Option<unsafe extern "C" fn(*const ClapPlugin)>,
    pub reset: Option<unsafe extern "C" fn(*const ClapPlugin)>,
    pub process: Option<unsafe extern "C" fn(*const ClapPlugin, *const ClapProcess) -> i32>,
    pub get_extension:
        Option<unsafe extern "C" fn(*const ClapPlugin, *const c_char) -> *const c_void>,
    pub on_main_thread: Option<unsafe extern "C" fn(*const ClapPlugin)>,
}

#[repr(C)]
pub struct ClapAudioBuffer {
    pub data32: *mut *mut f32,
    pub data64: *mut *mut f64,
    pub channel_count: u32,
    pub latency: u32,
    pub constant_mask: u64,
}

#[repr(C)]
pub struct ClapInputEvents {
    pub ctx: *mut c_void,
    pub size: Option<unsafe extern "C" fn(*const ClapInputEvents) -> u32>,
    pub get: Option<unsafe extern "C" fn(*const ClapInputEvents, u32) -> *const c_void>,
}

#[repr(C)]
pub struct ClapOutputEvents {
    pub ctx: *mut c_void,
    pub try_push: Option<unsafe extern "C" fn(*const ClapOutputEvents, *const c_void) -> bool>,
}

#[repr(C)]
pub struct ClapProcess {
    pub steady_time: i64,
    pub frames_count: u32,
    pub transport: *const c_void,
    pub audio_inputs: *const ClapAudioBuffer,
    pub audio_outputs: *mut ClapAudioBuffer,
    pub audio_inputs_count: u32,
    pub audio_outputs_count: u32,
    pub in_events: *const ClapInputEvents,
    pub out_events: *const ClapOutputEvents,
}

const CLAP_PROCESS_ERROR: i32 = 0;

unsafe extern "C" fn host_get_extension(_: *const ClapHost, _: *const c_char) -> *const c_void {
    std::ptr::null()
}
unsafe extern "C" fn host_noop(_: *const ClapHost) {}
unsafe extern "C" fn events_push(_: *const ClapOutputEvents, _: *const c_void) -> bool {
    false
}

static HOST_NAME: &CStr = c"Regina";
static HOST_VENDOR: &CStr = c"Regina";
static HOST_URL: &CStr = c"https://github.com/";
static HOST_VERSION: &CStr = c"0.1.0";

fn make_host() -> Box<ClapHost> {
    Box::new(ClapHost {
        clap_version: CLAP_VERSION,
        host_data: std::ptr::null_mut(),
        name: HOST_NAME.as_ptr(),
        vendor: HOST_VENDOR.as_ptr(),
        url: HOST_URL.as_ptr(),
        version: HOST_VERSION.as_ptr(),
        get_extension: Some(host_get_extension),
        request_restart: Some(host_noop),
        request_process: Some(host_noop),
        request_callback: Some(host_noop),
    })
}

unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        // SAFETY: çağıran geçerli, NUL sonlu bir dize garanti eder (CLAP sözleşmesi).
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

/// Yüklü bir CLAP modülü (girişi başlatılmış).
struct Module {
    /// Süreç içi (test) modülde boş.
    entry: *const ClapPluginEntry,
    factory: *const ClapPluginFactory,
    _lib: Option<crate::dl::Library>,
}

// SAFETY: CLAP giriş/fabrika işaretçileri modül ömrü boyunca geçerlidir; fabrika iş
// parçacığı güvenlidir (CLAP belirtimi).
unsafe impl Send for Module {}
unsafe impl Sync for Module {}

impl Module {
    fn load(path: &Path) -> Option<Module> {
        let lib = crate::dl::Library::open(path)?;
        let entry = lib.symbol(b"clap_entry\0") as *const ClapPluginEntry;
        if entry.is_null() {
            return None;
        }
        let cpath = CString::new(path.to_string_lossy().as_bytes()).ok()?;
        // SAFETY: CLAP sözleşmesine göre `clap_entry` geçerli bir yapıdır.
        unsafe {
            let e = &*entry;
            if e.clap_version.major < 1 {
                return None;
            }
            if !(e.init?)(cpath.as_ptr()) {
                return None;
            }
            let fid = c"clap.plugin-factory";
            let factory = (e.get_factory?)(fid.as_ptr()) as *const ClapPluginFactory;
            if factory.is_null() {
                if let Some(d) = e.deinit {
                    d();
                }
                return None;
            }
            Some(Module { entry, factory, _lib: Some(lib) })
        }
    }

    fn descriptors(&self, path: &Path) -> Vec<PluginInfo> {
        let mut out = Vec::new();
        // SAFETY: fabrika işaretçisi geçerli.
        unsafe {
            let f = &*self.factory;
            let (Some(count), Some(get)) = (f.get_plugin_count, f.get_plugin_descriptor) else {
                return out;
            };
            for i in 0..count(self.factory) {
                let d = get(self.factory, i);
                if d.is_null() {
                    continue;
                }
                let d = &*d;
                let mut features = Vec::new();
                if !d.features.is_null() {
                    let mut p = d.features;
                    while !(*p).is_null() && features.len() < 32 {
                        features.push(cstr(*p));
                        p = p.add(1);
                    }
                }
                out.push(PluginInfo {
                    path: path.to_path_buf(),
                    id: cstr(d.id),
                    name: cstr(d.name),
                    vendor: cstr(d.vendor),
                    version: cstr(d.version),
                    features,
                });
            }
        }
        out
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        if self.entry.is_null() {
            return;
        }
        // SAFETY: giriş init edildi; deinit bir kez çağrılır.
        unsafe {
            if let Some(d) = (*self.entry).deinit {
                d();
            }
        }
    }
}

/// CLAP eklentilerinin standart arama klasörleri (CLAP belirtimine göre).
pub fn search_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(windows) {
        if let Some(p) = std::env::var_os("COMMONPROGRAMFILES") {
            v.push(PathBuf::from(p).join("CLAP"));
        }
        if let Some(p) = std::env::var_os("LOCALAPPDATA") {
            v.push(PathBuf::from(p).join("Programs").join("Common").join("CLAP"));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(h) = std::env::var_os("HOME") {
            v.push(PathBuf::from(h).join("Library/Audio/Plug-Ins/CLAP"));
        }
        v.push(PathBuf::from("/Library/Audio/Plug-Ins/CLAP"));
    } else {
        if let Some(h) = std::env::var_os("HOME") {
            v.push(PathBuf::from(h).join(".clap"));
        }
        v.push(PathBuf::from("/usr/lib/clap"));
    }
    if let Some(extra) = std::env::var_os("CLAP_PATH") {
        v.extend(std::env::split_paths(&extra));
    }
    v
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let is_clap = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("clap"));
        // macOS'ta .clap bir paket klasörüdür
        if is_clap && (p.is_file() || cfg!(target_os = "macos")) {
            out.push(p);
        } else if p.is_dir() && depth < 4 {
            collect_files(&p, out, depth + 1);
        }
    }
}

/// Verilen klasörlerdeki eklentileri tarar (her dosya yüklenip bilgileri okunur).
pub fn scan(dirs: &[PathBuf]) -> Vec<PluginInfo> {
    let mut files = Vec::new();
    for d in dirs {
        collect_files(d, &mut files, 0);
    }
    let mut out = Vec::new();
    for f in files {
        if let Some(m) = Module::load(&f) {
            out.extend(m.descriptors(&f));
        } else {
            tracing::warn!("CLAP yüklenemedi: {}", f.display());
        }
    }
    out
}

// --- Uzantılar (clap/ext/latency.h, params.h, audio-ports.h; events.h) ---

#[repr(C)]
struct ClapPluginLatency {
    get: Option<unsafe extern "C" fn(*const ClapPlugin) -> u32>,
}

/// `clap_param_info` (CLAP_NAME_SIZE 256, CLAP_PATH_SIZE 1024).
#[repr(C)]
pub struct ClapParamInfo {
    pub id: u32,
    pub flags: u32,
    pub cookie: *mut c_void,
    pub name: [c_char; 256],
    pub module: [c_char; 1024],
    pub min_value: f64,
    pub max_value: f64,
    pub default_value: f64,
}

#[repr(C)]
struct ClapPluginParams {
    count: Option<unsafe extern "C" fn(*const ClapPlugin) -> u32>,
    get_info: Option<unsafe extern "C" fn(*const ClapPlugin, u32, *mut ClapParamInfo) -> bool>,
    get_value: Option<unsafe extern "C" fn(*const ClapPlugin, u32, *mut f64) -> bool>,
    value_to_text:
        Option<unsafe extern "C" fn(*const ClapPlugin, u32, f64, *mut c_char, u32) -> bool>,
    text_to_value:
        Option<unsafe extern "C" fn(*const ClapPlugin, u32, *const c_char, *mut f64) -> bool>,
    flush: Option<
        unsafe extern "C" fn(*const ClapPlugin, *const ClapInputEvents, *const ClapOutputEvents),
    >,
}

#[repr(C)]
pub struct ClapAudioPortInfo {
    pub id: u32,
    pub name: [c_char; 256],
    pub flags: u32,
    pub channel_count: u32,
    pub port_type: *const c_char,
    pub in_place_pair: u32,
}

#[repr(C)]
struct ClapPluginAudioPorts {
    count: Option<unsafe extern "C" fn(*const ClapPlugin, bool) -> u32>,
    get: Option<unsafe extern "C" fn(*const ClapPlugin, u32, bool, *mut ClapAudioPortInfo) -> bool>,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ClapEventHeader {
    pub size: u32,
    pub time: u32,
    pub space_id: u16,
    pub type_: u16,
    pub flags: u32,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct ClapEventParamValue {
    pub header: ClapEventHeader,
    pub param_id: u32,
    pub cookie: *mut c_void,
    pub note_id: i32,
    pub port_index: i16,
    pub channel: i16,
    pub key: i16,
    pub value: f64,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct ClapEventNote {
    header: ClapEventHeader,
    note_id: i32,
    port_index: i16,
    channel: i16,
    key: i16,
    velocity: f64,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct ClapEventMidi {
    header: ClapEventHeader,
    port_index: u16,
    data: [u8; 3],
}

/// Olay listesindeki yuva: bütün olay türleri aynı boyutta tutulur.
#[repr(C)]
#[derive(Copy, Clone)]
union EvSlot {
    param: ClapEventParamValue,
    note: ClapEventNote,
    midi: ClapEventMidi,
}

impl EvSlot {
    fn header(&mut self) -> &mut ClapEventHeader {
        // SAFETY: her türün ilk alanı başlıktır (repr(C)).
        unsafe { &mut self.param.header }
    }
}

/// Enstrüman eklentisine giden olay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoteKind {
    On {
        key: u8,
        vel: u8,
    },
    Off {
        key: u8,
    },
    Cc {
        cc: u8,
        value: u8,
    },
    /// -1..1.
    Bend(f32),
    /// Bütün notalar susar.
    AllOff,
}

/// Blok içindeki zamanlı nota olayı.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteEvent {
    pub frame: u32,
    pub kind: NoteKind,
}

const CLAP_EVENT_NOTE_ON: u16 = 0;
const CLAP_EVENT_NOTE_OFF: u16 = 1;
const CLAP_EVENT_MIDI: u16 = 10;
const CLAP_EVENT_PARAM_VALUE: u16 = 5;
const CLAP_PARAM_IS_STEPPED: u32 = 1 << 0;
const CLAP_PARAM_IS_HIDDEN: u32 = 1 << 2;
const CLAP_PARAM_IS_READONLY: u32 = 1 << 3;
const CLAP_PARAM_IS_BYPASS: u32 = 1 << 4;

/// Giriş olay listesi bağlamı (işleme çağrısı süresince yaşar).
struct EventList {
    events: *const EvSlot,
    len: u32,
}

unsafe extern "C" fn list_size(l: *const ClapInputEvents) -> u32 {
    // SAFETY: `ctx` işleme çağrısı süresince geçerli bir `EventList`.
    unsafe { (*((*l).ctx as *const EventList)).len }
}

unsafe extern "C" fn list_get(l: *const ClapInputEvents, i: u32) -> *const c_void {
    // SAFETY: `ctx` geçerli; sınır denetlenir.
    unsafe {
        let el = &*((*l).ctx as *const EventList);
        if i < el.len { el.events.add(i as usize) as *const c_void } else { std::ptr::null() }
    }
}

/// Eklenti parametresi.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    /// Grup yolu ("Filtre/Zarf").
    pub module: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub stepped: bool,
    pub hidden: bool,
    pub readonly: bool,
    pub bypass: bool,
}

impl ParamInfo {
    /// `AudioEffect::params` içindeki anahtarı.
    pub fn key(&self) -> String {
        param_key(self.id)
    }
}

/// Eklenti parametresinin efekt parametre anahtarı.
pub fn param_key(id: u32) -> String {
    format!("p{id}")
}

static MODULES: std::sync::Mutex<Vec<(PathBuf, std::sync::Weak<Module>)>> =
    std::sync::Mutex::new(Vec::new());

/// Modülü yükler (aynı dosya için paylaşılır; son örnekle birlikte kapanır).
fn shared_module(path: &Path) -> Option<std::sync::Arc<Module>> {
    let mut list = MODULES.lock().ok()?;
    list.retain(|(_, w)| w.strong_count() > 0);
    if let Some(m) = list.iter().find(|(p, _)| p == path).and_then(|(_, w)| w.upgrade()) {
        return Some(m);
    }
    let m = std::sync::Arc::new(Module::load(path)?);
    list.push((path.to_path_buf(), std::sync::Arc::downgrade(&m)));
    Some(m)
}

/// Etkin bir eklenti örneği. Ana (arayüz) iş parçacığında oluşturulur ve etkinleştirilir;
/// [`ClapInstance::process`] ses iş parçacığında çalışır ve bellek ayırmaz.
pub struct ClapInstance {
    plugin: *const ClapPlugin,
    _host: Box<ClapHost>,
    _module: std::sync::Arc<Module>,
    pub rate: u32,
    max_frames: u32,
    processing: bool,
    steady: i64,
    latency: u32,
    in_ch: u32,
    out_ch: u32,
    bufs: [Vec<f32>; 4],
    params: Vec<ParamInfo>,
    keys: Vec<String>,
    /// Eklentiye son gönderilen değerler.
    sent: Vec<f64>,
    events: Vec<EvSlot>,
    failed: bool,
}

// SAFETY: örnek bir anda tek iş parçacığından kullanılır (oluşturma ana iş parçacığında, sonra
// ses iş parçacığına taşınır).
unsafe impl Send for ClapInstance {}

impl Drop for ClapInstance {
    fn drop(&mut self) {
        // SAFETY: eklenti init/activate edildi; sözleşmedeki sırayla kapatılır.
        unsafe {
            let p = &*self.plugin;
            if self.processing
                && let Some(f) = p.stop_processing
            {
                f(self.plugin);
            }
            if let Some(f) = p.deactivate {
                f(self.plugin);
            }
            if let Some(f) = p.destroy {
                f(self.plugin);
            }
        }
    }
}

/// Uzantı işaretçisi.
unsafe fn extension<T>(plugin: *const ClapPlugin, id: &CStr) -> Option<&'static T> {
    // SAFETY: çağıran geçerli bir eklenti verir; dönen yapı eklenti ömrü boyunca geçerlidir.
    unsafe {
        let f = (*plugin).get_extension?;
        let p = f(plugin, id.as_ptr()) as *const T;
        if p.is_null() { None } else { Some(&*p) }
    }
}

fn c_name(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

impl ClapInstance {
    /// Dosyadaki eklentiyi oluşturur, başlatır ve etkinleştirir (ana iş parçacığı).
    pub fn new(path: &Path, id: &str, rate: u32, max_frames: u32) -> Result<Self, String> {
        let module = shared_module(path)
            .ok_or_else(|| format!("CLAP modülü yüklenemedi: {}", path.display()))?;
        Self::with_module(module, id, rate, max_frames)
    }

    fn with_module(
        module: std::sync::Arc<Module>,
        id: &str,
        rate: u32,
        max_frames: u32,
    ) -> Result<Self, String> {
        let max_frames = max_frames.clamp(16, MAX_FRAMES);
        let cid = CString::new(id.as_bytes()).map_err(|e| e.to_string())?;
        let host = make_host();
        // SAFETY: CLAP yaşam döngüsü: create → init → activate (ana iş parçacığı).
        unsafe {
            let f = &*module.factory;
            let create = f.create_plugin.ok_or("fabrika create_plugin yok")?;
            let plugin = create(module.factory, &*host, cid.as_ptr());
            if plugin.is_null() {
                return Err(format!("eklenti bulunamadı: {id}"));
            }
            let p = &*plugin;
            let destroy = |plugin| {
                if let Some(d) = p.destroy {
                    d(plugin);
                }
            };
            if !p.init.is_some_and(|f| f(plugin)) {
                destroy(plugin);
                return Err("eklenti başlatılamadı (init)".into());
            }
            // Kanal düzeni (ana giriş / çıkış portu)
            let ports = extension::<ClapPluginAudioPorts>(plugin, c"clap.audio-ports");
            let port_ch = |input: bool| -> u32 {
                let Some(ap) = ports else { return 2 };
                let (Some(count), Some(get)) = (ap.count, ap.get) else { return 2 };
                if count(plugin, input) == 0 {
                    return 0;
                }
                let mut info: ClapAudioPortInfo = std::mem::zeroed();
                if get(plugin, 0, input, &mut info) { info.channel_count.min(2) } else { 2 }
            };
            let (in_ch, out_ch) = (port_ch(true), port_ch(false));
            if out_ch == 0 {
                destroy(plugin);
                return Err("eklentinin ses çıkışı yok".into());
            }
            // Parametreler
            let mut params = Vec::new();
            let mut sent = Vec::new();
            if let Some(pp) = extension::<ClapPluginParams>(plugin, c"clap.params")
                && let (Some(count), Some(get_info)) = (pp.count, pp.get_info)
            {
                for i in 0..count(plugin).min(4096) {
                    let mut info: ClapParamInfo = std::mem::zeroed();
                    if !get_info(plugin, i, &mut info) {
                        continue;
                    }
                    let mut v = info.default_value;
                    if let Some(gv) = pp.get_value {
                        let mut x = 0.0f64;
                        if gv(plugin, info.id, &mut x) {
                            v = x;
                        }
                    }
                    params.push(ParamInfo {
                        id: info.id,
                        name: c_name(&info.name),
                        module: c_name(&info.module),
                        min: info.min_value,
                        max: info.max_value,
                        default: info.default_value,
                        stepped: info.flags & CLAP_PARAM_IS_STEPPED != 0,
                        hidden: info.flags & CLAP_PARAM_IS_HIDDEN != 0,
                        readonly: info.flags & CLAP_PARAM_IS_READONLY != 0,
                        bypass: info.flags & CLAP_PARAM_IS_BYPASS != 0,
                    });
                    sent.push(v);
                }
            }
            if !p.activate.is_some_and(|f| f(plugin, rate as f64, 1, max_frames)) {
                destroy(plugin);
                return Err("eklenti etkinleştirilemedi (activate)".into());
            }
            let latency = extension::<ClapPluginLatency>(plugin, c"clap.latency")
                .and_then(|l| l.get)
                .map(|g| g(plugin))
                .unwrap_or(0)
                .min(rate * 10);
            let n = max_frames as usize;
            let keys = params.iter().map(|p| p.key()).collect();
            let events = Vec::with_capacity(params.len() + 1024);
            Ok(ClapInstance {
                plugin,
                _host: host,
                _module: module,
                rate,
                max_frames,
                processing: false,
                steady: 0,
                latency,
                in_ch,
                out_ch,
                bufs: [vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]],
                params,
                keys,
                sent,
                events,
                failed: false,
            })
        }
    }

    pub fn latency(&self) -> u32 {
        self.latency
    }

    pub fn params(&self) -> &[ParamInfo] {
        &self.params
    }

    /// Eklentinin şu anki parametre değerleri (son gönderilen ya da eklentinin bildirdiği).
    pub fn values(&self) -> &[f64] {
        &self.sent
    }

    /// İşleme hatasından sonra devre dışı.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Stereo iç içe `buf`ı yerinde işler (ses iş parçacığı; bellek ayırmaz). Efektin
    /// `p<kimlik>` parametreleri değiştiyse eklentiye olay olarak gönderilir.
    pub fn process(&mut self, effect: &AudioEffect, buf: &mut [f32]) {
        self.process_notes(effect, &[], buf);
    }

    /// [`ClapInstance::process`] ve enstrümanlar için nota olayları (kare sırasında).
    pub fn process_notes(&mut self, effect: &AudioEffect, notes: &[NoteEvent], buf: &mut [f32]) {
        if self.failed {
            return;
        }
        let frames = buf.len() / 2;
        if frames == 0 {
            return;
        }
        // SAFETY: etkin eklenti; ses iş parçacığı.
        unsafe {
            if !self.processing {
                self.processing = (*self.plugin).start_processing.is_none_or(|f| f(self.plugin));
            }
        }
        // Parametre değişiklikleri (yalnız ilk alt blokta)
        self.events.clear();
        for (k, key) in self.keys.iter().enumerate() {
            if let Some(v) = effect.params.get(key.as_str()) {
                let v = *v as f64;
                if (v - self.sent[k]).abs() > 1e-9 && self.events.len() < self.events.capacity() {
                    self.sent[k] = v;
                    self.events.push(EvSlot {
                        param: ClapEventParamValue {
                            header: ClapEventHeader {
                                size: std::mem::size_of::<ClapEventParamValue>() as u32,
                                time: 0,
                                space_id: 0,
                                type_: CLAP_EVENT_PARAM_VALUE,
                                flags: 0,
                            },
                            param_id: self.params[k].id,
                            cookie: std::ptr::null_mut(),
                            note_id: -1,
                            port_index: -1,
                            channel: -1,
                            key: -1,
                            value: v,
                        },
                    });
                }
            }
        }
        // Nota olayları (parametrelerden sonra; zamanları blok başına göre)
        let header = |type_: u16, size: usize, time: u32| ClapEventHeader {
            size: size as u32,
            time,
            space_id: 0,
            type_,
            flags: 0,
        };
        let note_size = std::mem::size_of::<ClapEventNote>();
        let midi_size = std::mem::size_of::<ClapEventMidi>();
        for e in notes {
            if self.events.len() + 2 > self.events.capacity() {
                break;
            }
            let t = e.frame.min(frames as u32 - 1);
            let note = |type_, key: u8, vel: f64| EvSlot {
                note: ClapEventNote {
                    header: header(type_, note_size, t),
                    note_id: -1,
                    port_index: 0,
                    channel: 0,
                    key: key as i16,
                    velocity: vel,
                },
            };
            let midi = |data: [u8; 3]| EvSlot {
                midi: ClapEventMidi {
                    header: header(CLAP_EVENT_MIDI, midi_size, t),
                    port_index: 0,
                    data,
                },
            };
            match e.kind {
                NoteKind::On { key, vel } => {
                    self.events.push(note(CLAP_EVENT_NOTE_ON, key, vel as f64 / 127.0))
                }
                NoteKind::Off { key } => self.events.push(note(CLAP_EVENT_NOTE_OFF, key, 0.0)),
                NoteKind::Cc { cc, value } => {
                    self.events.push(midi([0xB0, cc & 0x7F, value & 0x7F]))
                }
                NoteKind::Bend(b) => {
                    let v = ((b.clamp(-1.0, 1.0) * 8191.0) as i32 + 8192).clamp(0, 16383) as u16;
                    self.events.push(midi([0xE0, (v & 0x7F) as u8, (v >> 7) as u8]));
                }
                NoteKind::AllOff => {
                    self.events.push(midi([0xB0, 123, 0]));
                    self.events.push(midi([0xB0, 120, 0]));
                }
            }
        }
        let mut ev_lo = 0usize;
        let mut start = 0;
        while start < frames {
            let n = (frames - start).min(self.max_frames as usize);
            let [il, ir, ol, or] = &mut self.bufs;
            for i in 0..n {
                let (l, r) = (buf[(start + i) * 2], buf[(start + i) * 2 + 1]);
                if self.in_ch == 1 {
                    il[i] = (l + r) * 0.5;
                } else {
                    il[i] = l;
                    ir[i] = r;
                }
            }
            ol[..n].copy_from_slice(&il[..n]);
            or[..n].copy_from_slice(&ir[..n]);
            let mut in_ptrs = [il.as_mut_ptr(), ir.as_mut_ptr()];
            let mut out_ptrs = [ol.as_mut_ptr(), or.as_mut_ptr()];
            let input = ClapAudioBuffer {
                data32: in_ptrs.as_mut_ptr(),
                data64: std::ptr::null_mut(),
                channel_count: self.in_ch,
                latency: 0,
                constant_mask: 0,
            };
            let mut output = ClapAudioBuffer {
                data32: out_ptrs.as_mut_ptr(),
                data64: std::ptr::null_mut(),
                channel_count: self.out_ch,
                latency: 0,
                constant_mask: 0,
            };
            // Bu alt bloka düşen olaylar (zamanlar alt blok başına göre)
            let mut ev_hi = ev_lo;
            while ev_hi < self.events.len() {
                let h = self.events[ev_hi].header();
                if (h.time as usize) >= start + n {
                    break;
                }
                h.time -= start as u32;
                ev_hi += 1;
            }
            let list = EventList {
                // SAFETY: `ev_lo <= len`; dilim çağrı süresince yaşar.
                events: unsafe { self.events.as_ptr().add(ev_lo) },
                len: (ev_hi - ev_lo) as u32,
            };
            ev_lo = ev_hi;
            let in_ev = ClapInputEvents {
                ctx: &list as *const EventList as *mut c_void,
                size: Some(list_size),
                get: Some(list_get),
            };
            let out_ev =
                ClapOutputEvents { ctx: std::ptr::null_mut(), try_push: Some(events_push) };
            let proc_ = ClapProcess {
                steady_time: self.steady,
                frames_count: n as u32,
                transport: std::ptr::null(),
                audio_inputs: &input,
                audio_outputs: &mut output,
                audio_inputs_count: u32::from(self.in_ch > 0),
                audio_outputs_count: 1,
                in_events: &in_ev,
                out_events: &out_ev,
            };
            // SAFETY: tamponlar `n` kare uzunluğunda ve çağrı süresince yaşar.
            let status = unsafe {
                match (*self.plugin).process {
                    Some(f) => f(self.plugin, &proc_),
                    None => CLAP_PROCESS_ERROR,
                }
            };
            self.steady += n as i64;
            if status == CLAP_PROCESS_ERROR {
                self.failed = true;
                return;
            }
            let [_, _, ol, or] = &self.bufs;
            for i in 0..n {
                let l = ol[i];
                let r = if self.out_ch == 1 { l } else { or[i] };
                if l.is_finite() && r.is_finite() {
                    buf[(start + i) * 2] = l;
                    buf[(start + i) * 2 + 1] = r;
                }
            }
            start += n;
        }
    }

    pub fn reset(&mut self) {
        // SAFETY: etkin örnek (ses iş parçacığı).
        unsafe {
            if let Some(f) = (*self.plugin).reset {
                f(self.plugin);
            }
        }
    }
}

const MAX_FRAMES: u32 = 8192;

/// Eski arayüz: efekt başına örnekleri tembel oluşturan işleyici (video karıştırıcısı ve ses
/// düzenleyicisi; DAW motoru [`ClapInstance`]'ı doğrudan kullanır).
#[derive(Default)]
pub struct ClapProcessor {
    instances: HashMap<EffectId, Option<ClapInstance>>,
}

impl crate::dsp::PluginProcessor for ClapProcessor {
    fn process(&mut self, effect: &AudioEffect, buf: &mut [f32], rate: u32) {
        if buf.len() < 2 {
            return;
        }
        if self
            .instances
            .get(&effect.id)
            .is_some_and(|i| i.as_ref().is_some_and(|i| i.rate != rate))
        {
            self.instances.remove(&effect.id);
        }
        let inst = self.instances.entry(effect.id).or_insert_with(|| {
            let (path, id) = effect.plugin.as_ref()?;
            match ClapInstance::new(path, id, rate, MAX_FRAMES) {
                Ok(i) => Some(i),
                Err(e) => {
                    tracing::warn!("CLAP eklentisi başlatılamadı: {e}");
                    None
                }
            }
        });
        if let Some(i) = inst {
            i.process(effect, buf);
            if i.failed() {
                tracing::warn!("CLAP işleme hatası, eklenti atlanıyor: {:?}", effect.plugin);
                self.instances.insert(effect.id, None);
            }
        }
    }

    fn reset(&mut self) {
        for inst in self.instances.values_mut().flatten() {
            inst.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_layout_matches_clap_headers() {
        // 64-bit düzen: sürüm (12) + dolgu (4) + işaretçiler
        if std::mem::size_of::<usize>() == 8 {
            assert_eq!(std::mem::size_of::<ClapPluginDescriptor>(), 16 + 9 * 8);
            assert_eq!(std::mem::size_of::<ClapHost>(), 16 + 9 * 8);
            assert_eq!(std::mem::size_of::<ClapPlugin>(), 12 * 8);
            assert_eq!(std::mem::size_of::<ClapAudioBuffer>(), 32);
            assert_eq!(std::mem::size_of::<ClapProcess>(), 8 + 8 + 8 + 8 + 8 + 8 + 8 + 8);
        }
    }

    // --- Süreç içi sahte eklenti: kazanç parametresi (kimlik 7) ve 64 karelik gecikme ---

    const LAT: usize = 64;

    struct Mock {
        gain: f64,
        delay: Vec<[f32; 2]>,
        pos: usize,
        activated: bool,
    }

    unsafe fn mock(p: *const ClapPlugin) -> &'static mut Mock {
        unsafe { &mut *((*p).plugin_data as *mut Mock) }
    }

    unsafe extern "C" fn m_init(_: *const ClapPlugin) -> bool {
        true
    }
    unsafe extern "C" fn m_destroy(p: *const ClapPlugin) {
        unsafe {
            drop(Box::from_raw((*p).plugin_data as *mut Mock));
            drop(Box::from_raw(p as *mut ClapPlugin));
        }
    }
    unsafe extern "C" fn m_activate(p: *const ClapPlugin, _: f64, _: u32, max: u32) -> bool {
        unsafe { mock(p).activated = max >= 16 };
        true
    }
    unsafe extern "C" fn m_void(_: *const ClapPlugin) {}
    unsafe extern "C" fn m_start(_: *const ClapPlugin) -> bool {
        true
    }
    unsafe extern "C" fn m_process(p: *const ClapPlugin, pr: *const ClapProcess) -> i32 {
        unsafe {
            let m = mock(p);
            let pr = &*pr;
            let ev = &*pr.in_events;
            for i in 0..(ev.size.expect("size"))(ev) {
                let e = &*((ev.get.expect("get"))(ev, i) as *const ClapEventParamValue);
                if e.header.type_ == CLAP_EVENT_PARAM_VALUE && e.param_id == 7 {
                    m.gain = e.value;
                }
            }
            let inp = &*pr.audio_inputs;
            let out = &*pr.audio_outputs;
            for f in 0..pr.frames_count as usize {
                let x = [*(*inp.data32).add(f), *(*inp.data32.add(1)).add(f)];
                let y = m.delay[m.pos];
                m.delay[m.pos] = x;
                m.pos = (m.pos + 1) % LAT;
                *(*out.data32).add(f) = y[0] * m.gain as f32;
                *(*out.data32.add(1)).add(f) = y[1] * m.gain as f32;
            }
            1
        }
    }
    unsafe extern "C" fn m_lat(_: *const ClapPlugin) -> u32 {
        LAT as u32
    }
    unsafe extern "C" fn m_pcount(_: *const ClapPlugin) -> u32 {
        1
    }
    unsafe extern "C" fn m_pinfo(_: *const ClapPlugin, i: u32, info: *mut ClapParamInfo) -> bool {
        if i != 0 {
            return false;
        }
        unsafe {
            let info = &mut *info;
            info.id = 7;
            for (k, b) in b"Kazanc\0".iter().enumerate() {
                info.name[k] = *b as c_char;
            }
            info.min_value = 0.0;
            info.max_value = 2.0;
            info.default_value = 1.0;
        }
        true
    }
    unsafe extern "C" fn m_pvalue(p: *const ClapPlugin, id: u32, v: *mut f64) -> bool {
        unsafe {
            *v = mock(p).gain;
        }
        id == 7
    }
    static LATENCY_EXT: ClapPluginLatency = ClapPluginLatency { get: Some(m_lat) };
    static PARAMS_EXT: ClapPluginParams = ClapPluginParams {
        count: Some(m_pcount),
        get_info: Some(m_pinfo),
        get_value: Some(m_pvalue),
        value_to_text: None,
        text_to_value: None,
        flush: None,
    };
    unsafe extern "C" fn m_ext(_: *const ClapPlugin, id: *const c_char) -> *const c_void {
        let id = unsafe { CStr::from_ptr(id) };
        if id == c"clap.latency" {
            &LATENCY_EXT as *const _ as *const c_void
        } else if id == c"clap.params" {
            &PARAMS_EXT as *const _ as *const c_void
        } else {
            std::ptr::null()
        }
    }
    unsafe extern "C" fn f_create(
        _: *const ClapPluginFactory,
        _: *const ClapHost,
        id: *const c_char,
    ) -> *const ClapPlugin {
        if unsafe { CStr::from_ptr(id) } != c"test.gain" {
            return std::ptr::null();
        }
        let data = Box::into_raw(Box::new(Mock {
            gain: 1.0,
            delay: vec![[0.0; 2]; LAT],
            pos: 0,
            activated: false,
        }));
        Box::into_raw(Box::new(ClapPlugin {
            desc: std::ptr::null(),
            plugin_data: data as *mut c_void,
            init: Some(m_init),
            destroy: Some(m_destroy),
            activate: Some(m_activate),
            deactivate: Some(m_void),
            start_processing: Some(m_start),
            stop_processing: Some(m_void),
            reset: Some(m_void),
            process: Some(m_process),
            get_extension: Some(m_ext),
            on_main_thread: Some(m_void),
        }))
    }
    static FACTORY: ClapPluginFactory = ClapPluginFactory {
        get_plugin_count: None,
        get_plugin_descriptor: None,
        create_plugin: Some(f_create),
    };

    #[test]
    fn instance_reports_latency_params_and_sends_param_events() {
        let module =
            std::sync::Arc::new(Module { entry: std::ptr::null(), factory: &FACTORY, _lib: None });
        assert!(ClapInstance::with_module(module.clone(), "yok", 48_000, 256).is_err());
        let mut inst = ClapInstance::with_module(module, "test.gain", 48_000, 256).expect("örnek");
        assert_eq!(inst.latency(), LAT as u32);
        assert_eq!(inst.params().len(), 1);
        assert_eq!(inst.params()[0].name, "Kazanc");
        assert_eq!(inst.params()[0].key(), "p7");
        let mut e = AudioEffect::new(regina_core::AudioEffectKind::Plugin);
        e.params.insert("p7".into(), 0.5);
        // 1000 kare (alt bloklara bölünür): darbe 64 kare gecikir, yarıya iner
        let mut buf = vec![0.0f32; 2000];
        buf[0] = 1.0;
        buf[1] = -1.0;
        inst.process(&e, &mut buf);
        assert_eq!(buf[LAT * 2], 0.5);
        assert_eq!(buf[LAT * 2 + 1], -0.5);
        assert_eq!(buf.iter().filter(|v| **v != 0.0).count(), 2);
        assert_eq!(inst.values()[0], 0.5);
    }

    #[test]
    fn scanning_missing_dirs_is_empty_and_invalid_files_are_skipped() {
        let dir = std::env::temp_dir().join("regina-clap-test");
        let _ = std::fs::create_dir_all(&dir);
        // Geçersiz bir ".clap" dosyası yüklenemez ve atlanır
        std::fs::write(dir.join("bozuk.clap"), b"not a dll").expect("yaz");
        assert!(scan(&[dir.clone(), dir.join("yok")]).is_empty());
        // İşleyici, eklentisi olmayan efekti olduğu gibi bırakır
        let mut p = ClapProcessor::default();
        let mut e = AudioEffect::new(regina_core::AudioEffectKind::Plugin);
        e.plugin = Some((dir.join("bozuk.clap"), "x".into()));
        let mut buf = vec![0.25f32; 64];
        crate::dsp::PluginProcessor::process(&mut p, &e, &mut buf, 48_000);
        assert!(buf.iter().all(|v| *v == 0.25));
    }
}
