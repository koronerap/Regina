//! CLAP eklenti barındırma (Windows).
//!
//! CLAP'in kararlı C ABI'si doğrudan tanımlanır; harici bağımlılık yoktur. Desteklenenler:
//! standart klasörlerde tarama, eklenti örneği oluşturma ve stereo ses işleme (varsayılan
//! parametrelerle). Eklenti arayüzü (GUI) ve parametre otomasyonu henüz yoktur.
//!
//! Not: CLAP, örnek oluşturma/etkinleştirmenin ana iş parçacığında yapılmasını önerir; burada
//! işleme iş parçacığında tembel olarak yapılır (çoğu eklenti bunu tolere eder).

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
unsafe extern "C" fn events_size(_: *const ClapInputEvents) -> u32 {
    0
}
unsafe extern "C" fn events_get(_: *const ClapInputEvents, _: u32) -> *const c_void {
    std::ptr::null()
}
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

// --- Dinamik kütüphane yükleme ---

#[cfg(windows)]
mod dl {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
    }

    pub struct Library(*mut c_void);

    // SAFETY: modül tanıtıcısı iş parçacıkları arasında taşınabilir.
    unsafe impl Send for Library {}

    impl Library {
        pub fn open(path: &Path) -> Option<Library> {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            // SAFETY: NUL sonlu geniş dize.
            let h = unsafe { LoadLibraryW(wide.as_ptr()) };
            if h.is_null() { None } else { Some(Library(h)) }
        }

        pub fn symbol(&self, name: &[u8]) -> *mut c_void {
            // SAFETY: geçerli modül ve NUL sonlu ad.
            unsafe { GetProcAddress(self.0, name.as_ptr()) }
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: tanıtıcı LoadLibraryW'den.
            unsafe { FreeLibrary(self.0) };
        }
    }
}

#[cfg(unix)]
mod dl {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::path::{Path, PathBuf};

    #[cfg_attr(target_os = "linux", link(name = "dl"))]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    const RTLD_NOW: c_int = 2;

    pub struct Library(*mut c_void);

    // SAFETY: dlopen tanıtıcısı iş parçacıkları arasında taşınabilir.
    unsafe impl Send for Library {}

    /// macOS'ta `.clap` bir pakettir: `Contents/MacOS/<ad>` ikilisi yüklenir.
    fn binary_path(path: &Path) -> PathBuf {
        if path.is_dir() {
            let macos = path.join("Contents").join("MacOS");
            if let Some(e) = std::fs::read_dir(&macos).ok().and_then(|mut r| r.find_map(|e| e.ok()))
            {
                return e.path();
            }
        }
        path.to_path_buf()
    }

    impl Library {
        pub fn open(path: &Path) -> Option<Library> {
            let p = CString::new(binary_path(path).to_string_lossy().as_bytes()).ok()?;
            // SAFETY: NUL sonlu yol.
            let h = unsafe { dlopen(p.as_ptr(), RTLD_NOW) };
            if h.is_null() { None } else { Some(Library(h)) }
        }

        pub fn symbol(&self, name: &[u8]) -> *mut c_void {
            // SAFETY: geçerli tanıtıcı ve NUL sonlu ad.
            unsafe { dlsym(self.0, name.as_ptr() as *const c_char) }
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: tanıtıcı dlopen'dan.
            unsafe { dlclose(self.0) };
        }
    }
}

#[cfg(not(any(windows, unix)))]
mod dl {
    use std::ffi::c_void;
    use std::path::Path;

    pub struct Library;

    impl Library {
        pub fn open(_path: &Path) -> Option<Library> {
            None
        }

        pub fn symbol(&self, _name: &[u8]) -> *mut c_void {
            std::ptr::null_mut()
        }
    }
}

/// Yüklü bir CLAP modülü (girişi başlatılmış).
struct Module {
    entry: *const ClapPluginEntry,
    factory: *const ClapPluginFactory,
    _lib: dl::Library,
}

// SAFETY: CLAP giriş/fabrika işaretçileri modül ömrü boyunca geçerlidir.
unsafe impl Send for Module {}

impl Module {
    fn load(path: &Path) -> Option<Module> {
        let lib = dl::Library::open(path)?;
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
            Some(Module { entry, factory, _lib: lib })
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

/// Etkin bir eklenti örneği.
struct Instance {
    plugin: *const ClapPlugin,
    _host: Box<ClapHost>,
    rate: u32,
    processing: bool,
    steady: i64,
}

// SAFETY: örnek yalnızca sahibi olan (işleme) iş parçacığından kullanılır.
unsafe impl Send for Instance {}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: eklenti init/activate edildi; sözleşmedeki sırayla kapatılır.
        unsafe {
            let p = &*self.plugin;
            if self.processing {
                if let Some(f) = p.stop_processing {
                    f(self.plugin);
                }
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

const MAX_FRAMES: u32 = 8192;

/// Eklenti işleyicisi: modülleri ve efekt başına örnekleri tutar.
#[derive(Default)]
pub struct ClapProcessor {
    modules: HashMap<PathBuf, Option<Module>>,
    instances: HashMap<EffectId, Option<Instance>>,
    scratch: [Vec<f32>; 2],
}

impl ClapProcessor {
    fn instance(&mut self, e: &AudioEffect, rate: u32) -> Option<&mut Instance> {
        if self.instances.get(&e.id).is_some_and(|i| i.as_ref().is_some_and(|i| i.rate != rate)) {
            self.instances.remove(&e.id);
        }
        if !self.instances.contains_key(&e.id) {
            let created = self.create(e, rate);
            if created.is_none() {
                tracing::warn!("CLAP eklentisi başlatılamadı: {:?}", e.plugin);
            }
            self.instances.insert(e.id, created);
        }
        self.instances.get_mut(&e.id).and_then(|i| i.as_mut())
    }

    fn create(&mut self, e: &AudioEffect, rate: u32) -> Option<Instance> {
        let (path, id) = e.plugin.as_ref()?;
        let module =
            self.modules.entry(path.clone()).or_insert_with(|| Module::load(path)).as_ref()?;
        let cid = CString::new(id.as_bytes()).ok()?;
        let host = make_host();
        // SAFETY: CLAP yaşam döngüsü: create → init → activate → start_processing.
        unsafe {
            let f = &*module.factory;
            let plugin = (f.create_plugin?)(module.factory, &*host, cid.as_ptr());
            if plugin.is_null() {
                return None;
            }
            let p = &*plugin;
            if !(p.init?)(plugin) {
                if let Some(d) = p.destroy {
                    d(plugin);
                }
                return None;
            }
            if !(p.activate?)(plugin, rate as f64, 1, MAX_FRAMES) {
                if let Some(d) = p.destroy {
                    d(plugin);
                }
                return None;
            }
            let processing = p.start_processing.is_some_and(|s| s(plugin));
            Some(Instance { plugin, _host: host, rate, processing, steady: 0 })
        }
    }
}

impl crate::dsp::PluginProcessor for ClapProcessor {
    fn process(&mut self, effect: &AudioEffect, buf: &mut [f32], rate: u32) {
        let frames = buf.len() / 2;
        if frames == 0 {
            return;
        }
        let mut scratch = std::mem::take(&mut self.scratch);
        let ok = {
            let Some(inst) = self.instance(effect, rate) else {
                self.scratch = scratch;
                return;
            };
            let mut ok = true;
            for start in (0..frames).step_by(MAX_FRAMES as usize) {
                let n = (frames - start).min(MAX_FRAMES as usize);
                for ch in 0..2 {
                    scratch[ch].clear();
                    scratch[ch].extend((0..n).map(|i| buf[(start + i) * 2 + ch]));
                }
                let mut in_ptrs = [scratch[0].as_mut_ptr(), scratch[1].as_mut_ptr()];
                let mut out_l = scratch[0].clone();
                let mut out_r = scratch[1].clone();
                let mut out_ptrs = [out_l.as_mut_ptr(), out_r.as_mut_ptr()];
                let input = ClapAudioBuffer {
                    data32: in_ptrs.as_mut_ptr(),
                    data64: std::ptr::null_mut(),
                    channel_count: 2,
                    latency: 0,
                    constant_mask: 0,
                };
                let mut output = ClapAudioBuffer {
                    data32: out_ptrs.as_mut_ptr(),
                    data64: std::ptr::null_mut(),
                    channel_count: 2,
                    latency: 0,
                    constant_mask: 0,
                };
                let in_ev = ClapInputEvents {
                    ctx: std::ptr::null_mut(),
                    size: Some(events_size),
                    get: Some(events_get),
                };
                let out_ev =
                    ClapOutputEvents { ctx: std::ptr::null_mut(), try_push: Some(events_push) };
                let proc_ = ClapProcess {
                    steady_time: inst.steady,
                    frames_count: n as u32,
                    transport: std::ptr::null(),
                    audio_inputs: &input,
                    audio_outputs: &mut output,
                    audio_inputs_count: 1,
                    audio_outputs_count: 1,
                    in_events: &in_ev,
                    out_events: &out_ev,
                };
                // SAFETY: tamponlar `n` kare uzunluğunda ve çağrı süresince yaşar.
                let status = unsafe {
                    match (*inst.plugin).process {
                        Some(f) => f(inst.plugin, &proc_),
                        None => CLAP_PROCESS_ERROR,
                    }
                };
                inst.steady += n as i64;
                if status == CLAP_PROCESS_ERROR {
                    ok = false;
                    break;
                }
                for i in 0..n {
                    let (l, r) = (out_l[i], out_r[i]);
                    if l.is_finite() && r.is_finite() {
                        buf[(start + i) * 2] = l;
                        buf[(start + i) * 2 + 1] = r;
                    }
                }
            }
            ok
        };
        if !ok {
            tracing::warn!("CLAP işleme hatası, eklenti atlanıyor: {:?}", effect.plugin);
            self.instances.insert(effect.id, None);
        }
        self.scratch = scratch;
    }

    fn reset(&mut self) {
        for inst in self.instances.values().flatten() {
            // SAFETY: etkin örnek.
            unsafe {
                if let Some(f) = (*inst.plugin).reset {
                    f(inst.plugin);
                }
            }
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
