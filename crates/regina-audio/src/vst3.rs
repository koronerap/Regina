//! VST3 eklenti barındırma.
//!
//! VST3'ün COM benzeri ikili arayüzü (Steinberg `pluginterfaces`) doğrudan tanımlanır; SDK
//! bağımlılığı yoktur. Desteklenenler: standart klasörlerde tarama (`Audio Module Class`),
//! bileşen + denetleyici (tek nesne ya da ayrı, bağlantı noktaları ve durum aktarımıyla),
//! mono / stereo ana portlar, yan zincir (ilk yardımcı giriş), gecikme (`getLatencySamples`) ve
//! parametreler (normalize değer; efekt parametresi `p<kimlik>` → `IParameterChanges`).
//! Örnek ana iş parçacığında oluşturulur ve etkinleştirilir; [`Vst3Instance::process`] ses iş
//! parçacığında bellek ayırmaz. Eklenti arayüzü (GUI) henüz yoktur. macOS'ta paket girişi
//! (`bundleEntry`) gerektiğinden VST3 şimdilik Windows ve Linux'ta açılır.

#![allow(clippy::missing_safety_doc)]

use regina_core::AudioEffect;
use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::clap::{NoteEvent, NoteKind, ParamInfo, PluginInfo};

type Tuid = [u8; 16];

const RESULT_OK: i32 = 0;
#[cfg(windows)]
const NO_INTERFACE: i32 = 0x8000_4002_u32 as i32;
#[cfg(not(windows))]
const NO_INTERFACE: i32 = -1;
#[cfg(windows)]
const NOT_IMPLEMENTED: i32 = 0x8000_4001_u32 as i32;
#[cfg(not(windows))]
const NOT_IMPLEMENTED: i32 = 3;
const INVALID_ARGUMENT: i32 = if cfg!(windows) { 0x8007_0057_u32 as i32 } else { 2 };

const AUDIO: i32 = 0;
const EVENT: i32 = 1;
const INPUT: i32 = 0;
const OUTPUT: i32 = 1;
const REALTIME: i32 = 0;
const SAMPLE32: i32 = 0;
const SPEAKER_STEREO: u64 = 0x3;
const SPEAKER_MONO: u64 = 1 << 19;
const PARAM_IS_READONLY: i32 = 1 << 1;
const PARAM_IS_HIDDEN: i32 = 1 << 4;
const PARAM_IS_BYPASS: i32 = 1 << 16;
const AUDIO_EFFECT_CLASS: &[u8] = b"Audio Module Class";
/// Bus başına en çok kanal ve en çok bus (taşma koruması).
const MAX_CH: usize = 32;
const MAX_BUSES: usize = 8;

/// `INLINE_UID`: Windows'ta COM GUID düzeni, diğerlerinde büyük sonlu.
const fn uid(l1: u32, l2: u32, l3: u32, l4: u32) -> Tuid {
    let a = l1.to_be_bytes();
    let b = l2.to_be_bytes();
    let c = l3.to_be_bytes();
    let d = l4.to_be_bytes();
    if cfg!(windows) {
        [
            a[3], a[2], a[1], a[0], b[1], b[0], b[3], b[2], c[0], c[1], c[2], c[3], d[0], d[1],
            d[2], d[3],
        ]
    } else {
        [
            a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2], c[3], d[0], d[1],
            d[2], d[3],
        ]
    }
}

const IID_FUNKNOWN: Tuid = uid(0x0000_0000, 0x0000_0000, 0xC000_0000, 0x0000_0046);
const IID_PLUGIN_FACTORY2: Tuid = uid(0x0007_B650, 0xF24B_4C0B, 0xA464_EDB9, 0xF00B_2ABB);
const IID_PLUGIN_FACTORY3: Tuid = uid(0x4555_A2AB, 0xC123_4E57, 0x9B12_2910, 0x3687_8931);
const IID_COMPONENT: Tuid = uid(0xE831_FF31, 0xF2D5_4301, 0x928E_BBEE, 0x2569_7802);
const IID_AUDIO_PROCESSOR: Tuid = uid(0x4204_3F99, 0xB7DA_453C, 0xA569_E79D, 0x9AAE_C33D);
const IID_EDIT_CONTROLLER: Tuid = uid(0xDCD7_BBE3, 0x7742_448D, 0xA874_AACC, 0x979C_759E);
const IID_COMPONENT_HANDLER: Tuid = uid(0x93A0_BEA3, 0x0BD0_45DB, 0x8E89_0B0C, 0xC1E4_6AC6);
const IID_PARAMETER_CHANGES: Tuid = uid(0xA477_9663, 0x0BB6_4A56, 0xB443_84A8, 0x466F_EB9D);
const IID_PARAM_VALUE_QUEUE: Tuid = uid(0x0126_3A18, 0xED07_4F6F, 0x98C9_D356, 0x4686_F9BA);
const IID_HOST_APPLICATION: Tuid = uid(0x58E5_95CC, 0xDB2D_4969, 0x8B6A_AF8C, 0x36A6_64E5);
const IID_CONNECTION_POINT: Tuid = uid(0x70A4_156F, 0x6E6E_4026, 0x9891_48BF, 0xAA60_D8D1);
const IID_EVENT_LIST: Tuid = uid(0x3A2C_4214, 0x3463_49FE, 0xB2C4_F397, 0xB969_5A44);
const IID_BSTREAM: Tuid = uid(0xC3BF_6EA2, 0x3099_4752, 0x9B6B_F990, 0x1EE3_3E9B);

// --- Arayüz tabloları (vtable) ---

type This = *mut c_void;

#[repr(C)]
struct UnknownVtbl {
    query_interface: unsafe extern "system" fn(This, *const Tuid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(This) -> u32,
    release: unsafe extern "system" fn(This) -> u32,
}

#[repr(C)]
struct PFactoryInfo {
    vendor: [u8; 64],
    url: [u8; 256],
    email: [u8; 128],
    flags: i32,
}

#[repr(C)]
struct PClassInfo {
    cid: Tuid,
    cardinality: i32,
    category: [u8; 32],
    name: [u8; 64],
}

#[repr(C)]
struct PClassInfo2 {
    cid: Tuid,
    cardinality: i32,
    category: [u8; 32],
    name: [u8; 64],
    class_flags: u32,
    sub_categories: [u8; 128],
    vendor: [u8; 64],
    version: [u8; 64],
    sdk_version: [u8; 64],
}

#[repr(C)]
struct FactoryVtbl {
    unk: UnknownVtbl,
    get_factory_info: unsafe extern "system" fn(This, *mut PFactoryInfo) -> i32,
    count_classes: unsafe extern "system" fn(This) -> i32,
    get_class_info: unsafe extern "system" fn(This, i32, *mut PClassInfo) -> i32,
    create_instance:
        unsafe extern "system" fn(This, *const c_char, *const c_char, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct Factory2Vtbl {
    f: FactoryVtbl,
    get_class_info2: unsafe extern "system" fn(This, i32, *mut PClassInfo2) -> i32,
}

#[repr(C)]
struct Factory3Vtbl {
    f2: Factory2Vtbl,
    get_class_info_unicode: unsafe extern "system" fn(This, i32, *mut c_void) -> i32,
    set_host_context: unsafe extern "system" fn(This, This) -> i32,
}

#[repr(C)]
struct PluginBaseVtbl {
    unk: UnknownVtbl,
    initialize: unsafe extern "system" fn(This, This) -> i32,
    terminate: unsafe extern "system" fn(This) -> i32,
}

#[repr(C)]
struct BusInfo {
    media_type: i32,
    direction: i32,
    channel_count: i32,
    name: [u16; 128],
    bus_type: i32,
    flags: u32,
}

#[repr(C)]
struct RoutingInfo {
    media_type: i32,
    bus_index: i32,
    channel: i32,
}

#[repr(C)]
struct ComponentVtbl {
    base: PluginBaseVtbl,
    get_controller_class_id: unsafe extern "system" fn(This, *mut Tuid) -> i32,
    set_io_mode: unsafe extern "system" fn(This, i32) -> i32,
    get_bus_count: unsafe extern "system" fn(This, i32, i32) -> i32,
    get_bus_info: unsafe extern "system" fn(This, i32, i32, i32, *mut BusInfo) -> i32,
    get_routing_info: unsafe extern "system" fn(This, *mut RoutingInfo, *mut RoutingInfo) -> i32,
    activate_bus: unsafe extern "system" fn(This, i32, i32, i32, u8) -> i32,
    set_active: unsafe extern "system" fn(This, u8) -> i32,
    set_state: unsafe extern "system" fn(This, This) -> i32,
    get_state: unsafe extern "system" fn(This, This) -> i32,
}

#[repr(C)]
struct ProcessSetup {
    process_mode: i32,
    symbolic_sample_size: i32,
    max_samples_per_block: i32,
    sample_rate: f64,
}

#[repr(C)]
struct AudioBusBuffers {
    num_channels: i32,
    silence_flags: u64,
    buffers: *mut *mut f32,
}

#[repr(C)]
struct ProcessData {
    process_mode: i32,
    symbolic_sample_size: i32,
    num_samples: i32,
    num_inputs: i32,
    num_outputs: i32,
    inputs: *mut AudioBusBuffers,
    outputs: *mut AudioBusBuffers,
    input_param_changes: This,
    output_param_changes: This,
    input_events: This,
    output_events: This,
    process_context: This,
}

#[repr(C)]
struct AudioProcessorVtbl {
    unk: UnknownVtbl,
    set_bus_arrangements: unsafe extern "system" fn(This, *mut u64, i32, *mut u64, i32) -> i32,
    get_bus_arrangement: unsafe extern "system" fn(This, i32, i32, *mut u64) -> i32,
    can_process_sample_size: unsafe extern "system" fn(This, i32) -> i32,
    get_latency_samples: unsafe extern "system" fn(This) -> u32,
    setup_processing: unsafe extern "system" fn(This, *mut ProcessSetup) -> i32,
    set_processing: unsafe extern "system" fn(This, u8) -> i32,
    process: unsafe extern "system" fn(This, *mut ProcessData) -> i32,
    get_tail_samples: unsafe extern "system" fn(This) -> u32,
}

#[repr(C)]
struct ParameterInfo {
    id: u32,
    title: [u16; 128],
    short_title: [u16; 128],
    units: [u16; 128],
    step_count: i32,
    default_normalized_value: f64,
    unit_id: i32,
    flags: i32,
}

#[repr(C)]
struct EditControllerVtbl {
    base: PluginBaseVtbl,
    set_component_state: unsafe extern "system" fn(This, This) -> i32,
    set_state: unsafe extern "system" fn(This, This) -> i32,
    get_state: unsafe extern "system" fn(This, This) -> i32,
    get_parameter_count: unsafe extern "system" fn(This) -> i32,
    get_parameter_info: unsafe extern "system" fn(This, i32, *mut ParameterInfo) -> i32,
    get_param_string_by_value: unsafe extern "system" fn(This, u32, f64, *mut u16) -> i32,
    get_param_value_by_string: unsafe extern "system" fn(This, u32, *mut u16, *mut f64) -> i32,
    normalized_param_to_plain: unsafe extern "system" fn(This, u32, f64) -> f64,
    plain_param_to_normalized: unsafe extern "system" fn(This, u32, f64) -> f64,
    get_param_normalized: unsafe extern "system" fn(This, u32) -> f64,
    set_param_normalized: unsafe extern "system" fn(This, u32, f64) -> i32,
    set_component_handler: unsafe extern "system" fn(This, This) -> i32,
    create_view: unsafe extern "system" fn(This, *const c_char) -> This,
}

#[repr(C)]
struct ConnectionPointVtbl {
    unk: UnknownVtbl,
    connect: unsafe extern "system" fn(This, This) -> i32,
    disconnect: unsafe extern "system" fn(This, This) -> i32,
    notify: unsafe extern "system" fn(This, This) -> i32,
}

#[repr(C)]
struct HostApplicationVtbl {
    unk: UnknownVtbl,
    get_name: unsafe extern "system" fn(This, *mut u16) -> i32,
    create_instance: unsafe extern "system" fn(This, *mut Tuid, *mut Tuid, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct ComponentHandlerVtbl {
    unk: UnknownVtbl,
    begin_edit: unsafe extern "system" fn(This, u32) -> i32,
    perform_edit: unsafe extern "system" fn(This, u32, f64) -> i32,
    end_edit: unsafe extern "system" fn(This, u32) -> i32,
    restart_component: unsafe extern "system" fn(This, i32) -> i32,
}

#[repr(C)]
struct EventListVtbl {
    unk: UnknownVtbl,
    get_event_count: unsafe extern "system" fn(This) -> i32,
    get_event: unsafe extern "system" fn(This, i32, *mut VstEvent) -> i32,
    add_event: unsafe extern "system" fn(This, *mut VstEvent) -> i32,
}

/// `Steinberg::Vst::NoteOnEvent`.
#[repr(C)]
#[derive(Clone, Copy)]
struct NoteOnEv {
    channel: i16,
    pitch: i16,
    tuning: f32,
    velocity: f32,
    length: i32,
    note_id: i32,
}

/// `Steinberg::Vst::NoteOffEvent`.
#[repr(C)]
#[derive(Clone, Copy)]
struct NoteOffEv {
    channel: i16,
    pitch: i16,
    velocity: f32,
    note_id: i32,
    tuning: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
union EvBody {
    note_on: NoteOnEv,
    note_off: NoteOffEv,
    raw: [u64; 3],
}

/// `Steinberg::Vst::Event` (48 bayt).
#[repr(C)]
#[derive(Clone, Copy)]
struct VstEvent {
    bus_index: i32,
    sample_offset: i32,
    ppq_position: f64,
    flags: u16,
    type_: u16,
    body: EvBody,
}

const NOTE_ON_EVENT: u16 = 0;
const NOTE_OFF_EVENT: u16 = 1;
/// `kIsLive`.
const EVENT_LIVE: u16 = 1;

#[repr(C)]
struct ParameterChangesVtbl {
    unk: UnknownVtbl,
    get_parameter_count: unsafe extern "system" fn(This) -> i32,
    get_parameter_data: unsafe extern "system" fn(This, i32) -> This,
    add_parameter_data: unsafe extern "system" fn(This, *const u32, *mut i32) -> This,
}

#[repr(C)]
struct ParamValueQueueVtbl {
    unk: UnknownVtbl,
    get_parameter_id: unsafe extern "system" fn(This) -> u32,
    get_point_count: unsafe extern "system" fn(This) -> i32,
    get_point: unsafe extern "system" fn(This, i32, *mut i32, *mut f64) -> i32,
    add_point: unsafe extern "system" fn(This, i32, f64, *mut i32) -> i32,
}

#[repr(C)]
struct BStreamVtbl {
    unk: UnknownVtbl,
    read: unsafe extern "system" fn(This, *mut c_void, i32, *mut i32) -> i32,
    write: unsafe extern "system" fn(This, *mut c_void, i32, *mut i32) -> i32,
    seek: unsafe extern "system" fn(This, i64, i32, *mut i64) -> i32,
    tell: unsafe extern "system" fn(This, *mut i64) -> i32,
}

/// Nesnenin arayüz tablosu.
unsafe fn vt<'a, T>(obj: This) -> &'a T {
    // SAFETY: COM nesnesinin ilk alanı tablo işaretçisidir (çağıran geçerli nesne verir).
    unsafe { &**(obj as *const *const T) }
}

unsafe fn query(obj: This, iid: &Tuid) -> Option<This> {
    let mut out = std::ptr::null_mut();
    // SAFETY: geçerli nesne.
    let r = unsafe { (vt::<UnknownVtbl>(obj).query_interface)(obj, iid, &mut out) };
    (r == RESULT_OK && !out.is_null()).then_some(out)
}

unsafe fn release(obj: This) {
    if !obj.is_null() {
        // SAFETY: geçerli nesne; sahip olunan başvuru bırakılır.
        unsafe { (vt::<UnknownVtbl>(obj).release)(obj) };
    }
}

fn iid_eq(a: *const Tuid, b: &Tuid) -> bool {
    // SAFETY: arayüz kimliği 16 baytlık bir dizidir (VST3 sözleşmesi).
    !a.is_null() && unsafe { &*a } == b
}

fn c_str(b: &[u8]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn utf16(b: &[u16]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(&b[..end])
}

/// Sınıf kimliği metni (32 onaltılık hane).
pub fn tuid_hex(t: &Tuid) -> String {
    t.iter().map(|b| format!("{b:02X}")).collect()
}

fn parse_tuid(s: &str) -> Option<Tuid> {
    let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if s.len() != 32 {
        return None;
    }
    let mut t = [0u8; 16];
    for (i, b) in t.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(t)
}

// --- Sunucu (host) nesneleri ---

#[repr(C)]
struct HostApp {
    vtbl: &'static HostApplicationVtbl,
}

unsafe extern "system" fn host_qi(this: This, iid: *const Tuid, obj: *mut *mut c_void) -> i32 {
    // SAFETY: `obj` geçerli bir çıktı işaretçisi (VST3 sözleşmesi).
    unsafe {
        if iid_eq(iid, &IID_FUNKNOWN) || iid_eq(iid, &IID_HOST_APPLICATION) {
            *obj = this;
            return RESULT_OK;
        }
        *obj = std::ptr::null_mut();
    }
    NO_INTERFACE
}

unsafe extern "system" fn static_ref(_: This) -> u32 {
    1
}

unsafe extern "system" fn host_name(_: This, name: *mut u16) -> i32 {
    for (i, c) in "Regina".encode_utf16().chain(std::iter::once(0)).enumerate() {
        // SAFETY: `name` en az 128 öğelik bir String128'dir.
        unsafe { *name.add(i) = c };
    }
    RESULT_OK
}

unsafe extern "system" fn host_create(
    _: This,
    _: *mut Tuid,
    _: *mut Tuid,
    obj: *mut *mut c_void,
) -> i32 {
    if !obj.is_null() {
        // SAFETY: geçerli çıktı işaretçisi.
        unsafe { *obj = std::ptr::null_mut() };
    }
    NOT_IMPLEMENTED
}

static HOST_APP_VTBL: HostApplicationVtbl = HostApplicationVtbl {
    unk: UnknownVtbl { query_interface: host_qi, add_ref: static_ref, release: static_ref },
    get_name: host_name,
    create_instance: host_create,
};

/// Bileşen işleyicisi: GUI olmadığından düzenlemeler yok sayılır; yeniden başlatma bayrakları
/// (gecikme değişti vb.) saklanır.
#[repr(C)]
struct Handler {
    vtbl: &'static ComponentHandlerVtbl,
    restart: AtomicI32,
}

unsafe extern "system" fn handler_qi(this: This, iid: *const Tuid, obj: *mut *mut c_void) -> i32 {
    // SAFETY: geçerli çıktı işaretçisi.
    unsafe {
        if iid_eq(iid, &IID_FUNKNOWN) || iid_eq(iid, &IID_COMPONENT_HANDLER) {
            *obj = this;
            return RESULT_OK;
        }
        *obj = std::ptr::null_mut();
    }
    NO_INTERFACE
}

unsafe extern "system" fn handler_edit(_: This, _: u32) -> i32 {
    RESULT_OK
}

unsafe extern "system" fn handler_perform(_: This, _: u32, _: f64) -> i32 {
    RESULT_OK
}

unsafe extern "system" fn handler_restart(this: This, flags: i32) -> i32 {
    // SAFETY: `this` bir `Handler`.
    unsafe { (*(this as *const Handler)).restart.fetch_or(flags, Ordering::Relaxed) };
    RESULT_OK
}

static HANDLER_VTBL: ComponentHandlerVtbl = ComponentHandlerVtbl {
    unk: UnknownVtbl { query_interface: handler_qi, add_ref: static_ref, release: static_ref },
    begin_edit: handler_edit,
    perform_edit: handler_perform,
    end_edit: handler_edit,
    restart_component: handler_restart,
};

/// Tek noktalı parametre kuyruğu.
#[repr(C)]
struct Queue {
    vtbl: &'static ParamValueQueueVtbl,
    id: u32,
    offset: i32,
    value: f64,
    points: i32,
}

/// Parametre değişiklikleri (önceden ayrılmış kuyruklar).
#[repr(C)]
struct Changes {
    vtbl: &'static ParameterChangesVtbl,
    queues: *mut Queue,
    cap: i32,
    count: i32,
}

unsafe extern "system" fn changes_qi(this: This, iid: *const Tuid, obj: *mut *mut c_void) -> i32 {
    // SAFETY: geçerli çıktı işaretçisi.
    unsafe {
        if iid_eq(iid, &IID_FUNKNOWN) || iid_eq(iid, &IID_PARAMETER_CHANGES) {
            *obj = this;
            return RESULT_OK;
        }
        *obj = std::ptr::null_mut();
    }
    NO_INTERFACE
}

unsafe extern "system" fn changes_count(this: This) -> i32 {
    // SAFETY: `this` bir `Changes`.
    unsafe { (*(this as *const Changes)).count }
}

unsafe extern "system" fn changes_get(this: This, i: i32) -> This {
    // SAFETY: `this` bir `Changes`; sınır denetlenir.
    unsafe {
        let c = &*(this as *const Changes);
        if i < 0 || i >= c.count {
            return std::ptr::null_mut();
        }
        c.queues.add(i as usize) as This
    }
}

unsafe extern "system" fn changes_add(this: This, id: *const u32, index: *mut i32) -> This {
    // SAFETY: `this` bir `Changes`; işaretçiler geçerli; sınır denetlenir.
    unsafe {
        let c = &mut *(this as *mut Changes);
        let id = *id;
        for i in 0..c.count {
            let q = &mut *c.queues.add(i as usize);
            if q.id == id {
                if !index.is_null() {
                    *index = i;
                }
                return q as *mut Queue as This;
            }
        }
        if c.count >= c.cap {
            return std::ptr::null_mut();
        }
        let i = c.count;
        c.count += 1;
        let q = &mut *c.queues.add(i as usize);
        q.id = id;
        q.points = 0;
        if !index.is_null() {
            *index = i;
        }
        q as *mut Queue as This
    }
}

/// Giriş olay listesi (önceden ayrılmış).
#[repr(C)]
struct Events {
    vtbl: &'static EventListVtbl,
    events: *mut VstEvent,
    cap: i32,
    count: i32,
}

unsafe extern "system" fn events_qi(this: This, iid: *const Tuid, obj: *mut *mut c_void) -> i32 {
    // SAFETY: geçerli çıktı işaretçisi.
    unsafe {
        if iid_eq(iid, &IID_FUNKNOWN) || iid_eq(iid, &IID_EVENT_LIST) {
            *obj = this;
            return RESULT_OK;
        }
        *obj = std::ptr::null_mut();
    }
    NO_INTERFACE
}

unsafe extern "system" fn events_count(this: This) -> i32 {
    // SAFETY: `this` bir `Events`.
    unsafe { (*(this as *const Events)).count }
}

unsafe extern "system" fn events_get(this: This, i: i32, e: *mut VstEvent) -> i32 {
    // SAFETY: `this` bir `Events`; sınır denetlenir.
    unsafe {
        let l = &*(this as *const Events);
        if i < 0 || i >= l.count || e.is_null() {
            return INVALID_ARGUMENT;
        }
        *e = *l.events.add(i as usize);
    }
    RESULT_OK
}

unsafe extern "system" fn events_add(this: This, e: *mut VstEvent) -> i32 {
    // SAFETY: `this` bir `Events`; sınır denetlenir.
    unsafe {
        let l = &mut *(this as *mut Events);
        if l.count >= l.cap || e.is_null() {
            return INVALID_ARGUMENT;
        }
        *l.events.add(l.count as usize) = *e;
        l.count += 1;
    }
    RESULT_OK
}

static EVENTS_VTBL: EventListVtbl = EventListVtbl {
    unk: UnknownVtbl { query_interface: events_qi, add_ref: static_ref, release: static_ref },
    get_event_count: events_count,
    get_event: events_get,
    add_event: events_add,
};

static CHANGES_VTBL: ParameterChangesVtbl = ParameterChangesVtbl {
    unk: UnknownVtbl { query_interface: changes_qi, add_ref: static_ref, release: static_ref },
    get_parameter_count: changes_count,
    get_parameter_data: changes_get,
    add_parameter_data: changes_add,
};

unsafe extern "system" fn queue_qi(this: This, iid: *const Tuid, obj: *mut *mut c_void) -> i32 {
    // SAFETY: geçerli çıktı işaretçisi.
    unsafe {
        if iid_eq(iid, &IID_FUNKNOWN) || iid_eq(iid, &IID_PARAM_VALUE_QUEUE) {
            *obj = this;
            return RESULT_OK;
        }
        *obj = std::ptr::null_mut();
    }
    NO_INTERFACE
}

unsafe extern "system" fn queue_id(this: This) -> u32 {
    // SAFETY: `this` bir `Queue`.
    unsafe { (*(this as *const Queue)).id }
}

unsafe extern "system" fn queue_count(this: This) -> i32 {
    // SAFETY: `this` bir `Queue`.
    unsafe { (*(this as *const Queue)).points }
}

unsafe extern "system" fn queue_get(this: This, i: i32, off: *mut i32, v: *mut f64) -> i32 {
    // SAFETY: `this` bir `Queue`; çıktı işaretçileri geçerli.
    unsafe {
        let q = &*(this as *const Queue);
        if i != 0 || q.points == 0 {
            return INVALID_ARGUMENT;
        }
        *off = q.offset;
        *v = q.value;
    }
    RESULT_OK
}

unsafe extern "system" fn queue_add(this: This, off: i32, v: f64, index: *mut i32) -> i32 {
    // SAFETY: `this` bir `Queue`. Yalnız son nokta tutulur (çıkış değişiklikleri okunmaz).
    unsafe {
        let q = &mut *(this as *mut Queue);
        q.offset = off;
        q.value = v;
        q.points = 1;
        if !index.is_null() {
            *index = 0;
        }
    }
    RESULT_OK
}

static QUEUE_VTBL: ParamValueQueueVtbl = ParamValueQueueVtbl {
    unk: UnknownVtbl { query_interface: queue_qi, add_ref: static_ref, release: static_ref },
    get_parameter_id: queue_id,
    get_point_count: queue_count,
    get_point: queue_get,
    add_point: queue_add,
};

/// Bellek akışı (durum aktarımı / kaydı).
#[repr(C)]
struct MemStream {
    vtbl: &'static BStreamVtbl,
    data: Vec<u8>,
    pos: usize,
}

unsafe extern "system" fn stream_qi(this: This, iid: *const Tuid, obj: *mut *mut c_void) -> i32 {
    // SAFETY: geçerli çıktı işaretçisi.
    unsafe {
        if iid_eq(iid, &IID_FUNKNOWN) || iid_eq(iid, &IID_BSTREAM) {
            *obj = this;
            return RESULT_OK;
        }
        *obj = std::ptr::null_mut();
    }
    NO_INTERFACE
}

unsafe extern "system" fn stream_read(this: This, buf: *mut c_void, n: i32, read: *mut i32) -> i32 {
    // SAFETY: `this` bir `MemStream`; `buf` en az `n` bayt.
    unsafe {
        let s = &mut *(this as *mut MemStream);
        let n = (n.max(0) as usize).min(s.data.len().saturating_sub(s.pos));
        std::ptr::copy_nonoverlapping(s.data.as_ptr().add(s.pos), buf as *mut u8, n);
        s.pos += n;
        if !read.is_null() {
            *read = n as i32;
        }
    }
    RESULT_OK
}

unsafe extern "system" fn stream_write(
    this: This,
    buf: *mut c_void,
    n: i32,
    written: *mut i32,
) -> i32 {
    // SAFETY: `this` bir `MemStream`; `buf` en az `n` bayt.
    unsafe {
        let s = &mut *(this as *mut MemStream);
        let n = n.max(0) as usize;
        let src = std::slice::from_raw_parts(buf as *const u8, n);
        let end = s.pos + n;
        if s.data.len() < end {
            s.data.resize(end, 0);
        }
        s.data[s.pos..end].copy_from_slice(src);
        s.pos = end;
        if !written.is_null() {
            *written = n as i32;
        }
    }
    RESULT_OK
}

unsafe extern "system" fn stream_seek(this: This, pos: i64, mode: i32, result: *mut i64) -> i32 {
    // SAFETY: `this` bir `MemStream`.
    unsafe {
        let s = &mut *(this as *mut MemStream);
        let base = match mode {
            0 => 0,
            1 => s.pos as i64,
            2 => s.data.len() as i64,
            _ => return INVALID_ARGUMENT,
        };
        let p = (base + pos).max(0) as usize;
        s.pos = p.min(s.data.len());
        if !result.is_null() {
            *result = s.pos as i64;
        }
    }
    RESULT_OK
}

unsafe extern "system" fn stream_tell(this: This, pos: *mut i64) -> i32 {
    // SAFETY: `this` bir `MemStream`.
    unsafe {
        if !pos.is_null() {
            *pos = (*(this as *const MemStream)).pos as i64;
        }
    }
    RESULT_OK
}

static STREAM_VTBL: BStreamVtbl = BStreamVtbl {
    unk: UnknownVtbl { query_interface: stream_qi, add_ref: static_ref, release: static_ref },
    read: stream_read,
    write: stream_write,
    seek: stream_seek,
    tell: stream_tell,
};

impl MemStream {
    fn new(data: Vec<u8>) -> Box<MemStream> {
        Box::new(MemStream { vtbl: &STREAM_VTBL, data, pos: 0 })
    }

    fn ptr(&mut self) -> This {
        self as *mut MemStream as This
    }
}

// --- Modül ---

struct Module {
    factory: This,
    lib: Option<crate::dl::Library>,
}

// SAFETY: fabrika işaretçisi modül ömrü boyunca geçerli; VST3 fabrikası iş parçacığı güvenlidir.
unsafe impl Send for Module {}
unsafe impl Sync for Module {}

/// Paket klasöründeki ikili (`X.vst3/Contents/<mimari>/X.vst3|.so`) ya da dosyanın kendisi.
fn binary_path(path: &Path) -> PathBuf {
    if !path.is_dir() {
        return path.to_path_buf();
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let (arch, ext) = if cfg!(windows) {
        (if cfg!(target_arch = "aarch64") { "arm64-win" } else { "x86_64-win" }, "vst3")
    } else {
        (if cfg!(target_arch = "aarch64") { "aarch64-linux" } else { "x86_64-linux" }, "so")
    };
    path.join("Contents").join(arch).join(format!("{stem}.{ext}"))
}

impl Module {
    fn load(path: &Path) -> Option<Module> {
        if cfg!(target_os = "macos") {
            return None;
        }
        let lib = crate::dl::Library::open(&binary_path(path))?;
        // SAFETY: VST3 modül giriş noktaları (InitDll / ModuleEntry, GetPluginFactory).
        unsafe {
            if cfg!(windows) {
                let init = lib.symbol(b"InitDll\0");
                if !init.is_null() {
                    let f: extern "system" fn() -> bool = std::mem::transmute(init);
                    if !f() {
                        return None;
                    }
                }
            } else {
                let init = lib.symbol(b"ModuleEntry\0");
                if !init.is_null() {
                    let f: extern "C" fn(*mut c_void) -> bool = std::mem::transmute(init);
                    if !f(lib.raw()) {
                        return None;
                    }
                }
            }
            let gf = lib.symbol(b"GetPluginFactory\0");
            if gf.is_null() {
                return None;
            }
            let gf: extern "system" fn() -> This = std::mem::transmute(gf);
            let factory = gf();
            if factory.is_null() {
                return None;
            }
            // Bazı eklentiler sunucu bağlamını fabrika düzeyinde ister
            if let Some(f3) = query(factory, &IID_PLUGIN_FACTORY3) {
                let host = &HOST_APP_STATIC as *const HostApp as This;
                (vt::<Factory3Vtbl>(f3).set_host_context)(f3, host);
                release(f3);
            }
            Some(Module { factory, lib: Some(lib) })
        }
    }

    fn classes(&self, path: &Path) -> Vec<PluginInfo> {
        let mut out = Vec::new();
        // SAFETY: geçerli fabrika.
        unsafe {
            let f = vt::<FactoryVtbl>(self.factory);
            let mut finfo: PFactoryInfo = std::mem::zeroed();
            let fvendor = if (f.get_factory_info)(self.factory, &mut finfo) == RESULT_OK {
                c_str(&finfo.vendor)
            } else {
                String::new()
            };
            let f2 = query(self.factory, &IID_PLUGIN_FACTORY2);
            for i in 0..(f.count_classes)(self.factory).clamp(0, 1024) {
                let mut ci: PClassInfo = std::mem::zeroed();
                if (f.get_class_info)(self.factory, i, &mut ci) != RESULT_OK {
                    continue;
                }
                if c_str(&ci.category).as_bytes() != AUDIO_EFFECT_CLASS {
                    continue;
                }
                let mut info = PluginInfo {
                    path: path.to_path_buf(),
                    id: tuid_hex(&ci.cid),
                    name: c_str(&ci.name),
                    vendor: fvendor.clone(),
                    version: String::new(),
                    features: Vec::new(),
                };
                if let Some(f2) = f2 {
                    let mut c2: PClassInfo2 = std::mem::zeroed();
                    if (vt::<Factory2Vtbl>(f2).get_class_info2)(f2, i, &mut c2) == RESULT_OK {
                        let v = c_str(&c2.vendor);
                        if !v.is_empty() {
                            info.vendor = v;
                        }
                        info.version = c_str(&c2.version);
                        info.features = c_str(&c2.sub_categories)
                            .split('|')
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string())
                            .collect();
                    }
                }
                out.push(info);
            }
            if let Some(f2) = f2 {
                release(f2);
            }
        }
        out
    }
}

static HOST_APP_STATIC: HostApp = HostApp { vtbl: &HOST_APP_VTBL };

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: fabrika başvurusu bırakılır, sonra modül çıkışı çağrılır.
        unsafe {
            release(self.factory);
            if let Some(lib) = &self.lib {
                let exit = lib.symbol(if cfg!(windows) { b"ExitDll\0" } else { b"ModuleExit\0" });
                if !exit.is_null() {
                    let f: extern "system" fn() -> bool = std::mem::transmute(exit);
                    f();
                }
            }
        }
    }
}

static MODULES: Mutex<Vec<(PathBuf, Weak<Module>)>> = Mutex::new(Vec::new());

fn shared_module(path: &Path) -> Option<Arc<Module>> {
    let mut list = MODULES.lock().ok()?;
    list.retain(|(_, w)| w.strong_count() > 0);
    if let Some(m) = list.iter().find(|(p, _)| p == path).and_then(|(_, w)| w.upgrade()) {
        return Some(m);
    }
    let m = Arc::new(Module::load(path)?);
    list.push((path.to_path_buf(), Arc::downgrade(&m)));
    Some(m)
}

/// VST3 standart arama klasörleri (+ `VST3_PATH`).
pub fn search_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(windows) {
        if let Some(p) = std::env::var_os("COMMONPROGRAMFILES") {
            v.push(PathBuf::from(p).join("VST3"));
        }
        if let Some(p) = std::env::var_os("LOCALAPPDATA") {
            v.push(PathBuf::from(p).join("Programs").join("Common").join("VST3"));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(h) = std::env::var_os("HOME") {
            v.push(PathBuf::from(h).join("Library/Audio/Plug-Ins/VST3"));
        }
        v.push(PathBuf::from("/Library/Audio/Plug-Ins/VST3"));
    } else {
        if let Some(h) = std::env::var_os("HOME") {
            v.push(PathBuf::from(h).join(".vst3"));
        }
        v.push(PathBuf::from("/usr/lib/vst3"));
        v.push(PathBuf::from("/usr/local/lib/vst3"));
    }
    if let Some(extra) = std::env::var_os("VST3_PATH") {
        v.extend(std::env::split_paths(&extra));
    }
    v
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vst3")) {
            // Paket klasörü ya da tek dosya; paketin içine inilmez
            out.push(p);
        } else if p.is_dir() && depth < 4 {
            collect(&p, out, depth + 1);
        }
    }
}

/// Klasörlerdeki VST3 efektlerini tarar.
pub fn scan(dirs: &[PathBuf]) -> Vec<PluginInfo> {
    let mut files = Vec::new();
    for d in dirs {
        collect(d, &mut files, 0);
    }
    let mut out = Vec::new();
    for f in files {
        match shared_module(&f) {
            Some(m) => out.extend(m.classes(&f)),
            None => tracing::warn!("VST3 yüklenemedi: {}", f.display()),
        }
    }
    out
}

// --- Örnek ---

/// Etkin bir VST3 efekt örneği.
pub struct Vst3Instance {
    component: This,
    processor: This,
    controller: This,
    /// Denetleyici ayrı nesne mi (bağlantı noktaları bağlandı).
    separate: Option<(This, This)>,
    _host: Box<HostApp>,
    handler: Box<Handler>,
    _module: Arc<Module>,
    pub rate: u32,
    max_frames: usize,
    processing: bool,
    latency: u32,
    in_ch: usize,
    out_ch: usize,
    /// Yan zincir girişi (ilk yardımcı bus) kanal sayısı.
    side_ch: usize,
    in_buses: usize,
    out_buses: usize,
    /// Ana giriş (2), ana çıkış (2), yan zincir (2), sessiz ve çöp tamponlar.
    bufs: Vec<Vec<f32>>,
    in_ptrs: Vec<*mut f32>,
    out_ptrs: Vec<*mut f32>,
    in_bus: Vec<AudioBusBuffers>,
    out_bus: Vec<AudioBusBuffers>,
    queues: Box<[Queue]>,
    changes: Box<Changes>,
    out_queues: Box<[Queue]>,
    out_changes: Box<Changes>,
    params: Vec<ParamInfo>,
    keys: Vec<String>,
    sent: Vec<f64>,
    failed: bool,
    /// Nota girişi (olay bus'ı olan enstrümanlarda).
    ev_buf: Box<[VstEvent]>,
    events: Box<Events>,
    has_events: bool,
    /// Basılı notalar (tümünü sustururken kapatma gönderilir).
    held: [bool; 128],
}

// SAFETY: örnek bir anda tek iş parçacığından kullanılır (oluşturma ana iş parçacığında, sonra
// ses iş parçacığına taşınır; ses iş parçacığından dönen grafikle birlikte atılır).
unsafe impl Send for Vst3Instance {}

impl Drop for Vst3Instance {
    fn drop(&mut self) {
        // SAFETY: yaşam döngüsünün tersi: işlemeyi durdur, devre dışı bırak, bağlantıları kes,
        // sonlandır, bırak.
        unsafe {
            let p = vt::<AudioProcessorVtbl>(self.processor);
            if self.processing {
                (p.set_processing)(self.processor, 0);
            }
            (vt::<ComponentVtbl>(self.component).set_active)(self.component, 0);
            let c = vt::<EditControllerVtbl>(self.controller);
            (c.set_component_handler)(self.controller, std::ptr::null_mut());
            if let Some((a, b)) = self.separate {
                if !a.is_null() && !b.is_null() {
                    (vt::<ConnectionPointVtbl>(a).disconnect)(a, b);
                    (vt::<ConnectionPointVtbl>(b).disconnect)(b, a);
                }
                release(a);
                release(b);
                (c.base.terminate)(self.controller);
            }
            release(self.controller);
            (vt::<ComponentVtbl>(self.component).base.terminate)(self.component);
            release(self.processor);
            release(self.component);
        }
    }
}

impl Vst3Instance {
    /// Dosyadaki sınıfı (32 haneli kimlik) oluşturur ve etkinleştirir (ana iş parçacığı).
    pub fn new(path: &Path, class_id: &str, rate: u32, max_frames: u32) -> Result<Self, String> {
        let module = shared_module(path)
            .ok_or_else(|| format!("VST3 modülü yüklenemedi: {}", path.display()))?;
        Self::with_module(module, class_id, rate, max_frames)
    }

    fn with_module(
        module: Arc<Module>,
        class_id: &str,
        rate: u32,
        max_frames: u32,
    ) -> Result<Self, String> {
        let cid =
            parse_tuid(class_id).ok_or_else(|| format!("geçersiz VST3 kimliği: {class_id}"))?;
        let max_frames = max_frames.clamp(16, 8192) as usize;
        let host = Box::new(HostApp { vtbl: &HOST_APP_VTBL });
        let host_ptr = &*host as *const HostApp as This;
        let handler = Box::new(Handler { vtbl: &HANDLER_VTBL, restart: AtomicI32::new(0) });
        // SAFETY: VST3 yaşam döngüsü (ana iş parçacığı): oluştur → initialize → denetleyici →
        // bus düzeni → setupProcessing → setActive.
        unsafe {
            let f = vt::<FactoryVtbl>(module.factory);
            let mut comp = std::ptr::null_mut();
            let r = (f.create_instance)(
                module.factory,
                cid.as_ptr() as *const c_char,
                IID_COMPONENT.as_ptr() as *const c_char,
                &mut comp,
            );
            if r != RESULT_OK || comp.is_null() {
                return Err(format!("VST3 sınıfı oluşturulamadı: {class_id}"));
            }
            let cv = vt::<ComponentVtbl>(comp);
            if (cv.base.initialize)(comp, host_ptr) != RESULT_OK {
                release(comp);
                return Err("VST3 bileşeni başlatılamadı".into());
            }
            let fail = |msg: &str, comp: This, proc_: This| -> Result<Self, String> {
                release(proc_);
                (cv.base.terminate)(comp);
                release(comp);
                Err(msg.to_string())
            };
            let Some(proc_) = query(comp, &IID_AUDIO_PROCESSOR) else {
                return fail("VST3 ses işleyicisi yok", comp, std::ptr::null_mut());
            };
            let pv = vt::<AudioProcessorVtbl>(proc_);
            if (pv.can_process_sample_size)(proc_, SAMPLE32) != RESULT_OK {
                return fail("VST3 eklentisi 32 bit işlemiyor", comp, proc_);
            }
            // Denetleyici: aynı nesne ya da ayrı sınıf
            let mut separate = None;
            let ctrl = match query(comp, &IID_EDIT_CONTROLLER) {
                Some(c) => c,
                None => {
                    let mut ccid: Tuid = [0; 16];
                    let mut c = std::ptr::null_mut();
                    if (cv.get_controller_class_id)(comp, &mut ccid) == RESULT_OK
                        && ccid != [0; 16]
                        && (f.create_instance)(
                            module.factory,
                            ccid.as_ptr() as *const c_char,
                            IID_EDIT_CONTROLLER.as_ptr() as *const c_char,
                            &mut c,
                        ) == RESULT_OK
                        && !c.is_null()
                    {
                        if (vt::<EditControllerVtbl>(c).base.initialize)(c, host_ptr) != RESULT_OK {
                            release(c);
                            return fail("VST3 denetleyicisi başlatılamadı", comp, proc_);
                        }
                        let a = query(comp, &IID_CONNECTION_POINT).unwrap_or(std::ptr::null_mut());
                        let b = query(c, &IID_CONNECTION_POINT).unwrap_or(std::ptr::null_mut());
                        if !a.is_null() && !b.is_null() {
                            (vt::<ConnectionPointVtbl>(a).connect)(a, b);
                            (vt::<ConnectionPointVtbl>(b).connect)(b, a);
                        }
                        separate = Some((a, b));
                        // Bileşen durumunu denetleyiciye aktar
                        let mut st = MemStream::new(Vec::new());
                        if (cv.get_state)(comp, st.ptr()) == RESULT_OK {
                            st.pos = 0;
                            (vt::<EditControllerVtbl>(c).set_component_state)(c, st.ptr());
                        }
                        c
                    } else {
                        return fail("VST3 denetleyicisi yok", comp, proc_);
                    }
                }
            };
            let ev = vt::<EditControllerVtbl>(ctrl);
            (ev.set_component_handler)(ctrl, &*handler as *const Handler as This);
            // Bus'lar: ana giriş / çıkış ve ilk yardımcı giriş (yan zincir)
            let n_in = (cv.get_bus_count)(comp, AUDIO, INPUT).clamp(0, MAX_BUSES as i32) as usize;
            let n_out = (cv.get_bus_count)(comp, AUDIO, OUTPUT).clamp(0, MAX_BUSES as i32) as usize;
            let bus_ch = |dir: i32, i: usize| -> usize {
                let mut b: BusInfo = std::mem::zeroed();
                if (cv.get_bus_info)(comp, AUDIO, dir, i as i32, &mut b) == RESULT_OK {
                    b.channel_count.clamp(0, MAX_CH as i32) as usize
                } else {
                    0
                }
            };
            if n_out == 0 || bus_ch(OUTPUT, 0) == 0 {
                let r = fail("VST3 eklentisinin ses çıkışı yok", comp, proc_);
                drop_controller(ctrl, separate);
                return r;
            }
            let arr = |ch: usize| if ch == 1 { SPEAKER_MONO } else { SPEAKER_STEREO };
            let mut ins: Vec<u64> = (0..n_in).map(|i| arr(bus_ch(INPUT, i))).collect();
            let mut outs: Vec<u64> = (0..n_out).map(|i| arr(bus_ch(OUTPUT, i))).collect();
            if let Some(a) = ins.first_mut() {
                *a = SPEAKER_STEREO;
            }
            outs[0] = SPEAKER_STEREO;
            if (pv.set_bus_arrangements)(
                proc_,
                ins.as_mut_ptr(),
                n_in as i32,
                outs.as_mut_ptr(),
                n_out as i32,
            ) != RESULT_OK
            {
                tracing::debug!("VST3 stereo düzeni reddetti; eklentinin düzeni kullanılıyor");
            }
            for i in 0..n_in {
                (cv.activate_bus)(comp, AUDIO, INPUT, i as i32, u8::from(i <= 1));
            }
            for i in 0..n_out {
                (cv.activate_bus)(comp, AUDIO, OUTPUT, i as i32, u8::from(i == 0));
            }
            // Enstrüman: ilk olay girişi
            let has_events = (cv.get_bus_count)(comp, EVENT, INPUT) > 0;
            if has_events {
                (cv.activate_bus)(comp, EVENT, INPUT, 0, 1);
            }
            let in_ch = if n_in > 0 { bus_ch(INPUT, 0).min(2) } else { 0 };
            let out_ch = bus_ch(OUTPUT, 0).min(2);
            let side_ch = if n_in > 1 { bus_ch(INPUT, 1).min(2) } else { 0 };
            let mut setup = ProcessSetup {
                process_mode: REALTIME,
                symbolic_sample_size: SAMPLE32,
                max_samples_per_block: max_frames as i32,
                sample_rate: rate as f64,
            };
            if (pv.setup_processing)(proc_, &mut setup) != RESULT_OK {
                let r = fail("VST3 işleme ayarı reddedildi", comp, proc_);
                drop_controller(ctrl, separate);
                return r;
            }
            if (cv.set_active)(comp, 1) != RESULT_OK {
                let r = fail("VST3 eklentisi etkinleştirilemedi", comp, proc_);
                drop_controller(ctrl, separate);
                return r;
            }
            let latency = (pv.get_latency_samples)(proc_).min(rate * 10);
            // Parametreler
            let mut params = Vec::new();
            let mut sent = Vec::new();
            for i in 0..(ev.get_parameter_count)(ctrl).clamp(0, 8192) {
                let mut pi: ParameterInfo = std::mem::zeroed();
                if (ev.get_parameter_info)(ctrl, i, &mut pi) != RESULT_OK {
                    continue;
                }
                let title = utf16(&pi.title);
                params.push(ParamInfo {
                    id: pi.id,
                    name: if title.is_empty() { utf16(&pi.short_title) } else { title },
                    module: utf16(&pi.units),
                    min: 0.0,
                    max: 1.0,
                    default: pi.default_normalized_value,
                    stepped: pi.step_count > 0,
                    hidden: pi.flags & PARAM_IS_HIDDEN != 0,
                    readonly: pi.flags & PARAM_IS_READONLY != 0,
                    bypass: pi.flags & PARAM_IS_BYPASS != 0,
                });
                sent.push((ev.get_param_normalized)(ctrl, pi.id));
            }
            // Tamponlar: 0-1 giriş, 2-3 çıkış, 4-5 yan zincir, 6 sessiz, 7 çöp
            let mut bufs: Vec<Vec<f32>> = (0..8).map(|_| vec![0.0f32; max_frames]).collect();
            let mut in_ptrs = Vec::with_capacity(n_in * MAX_CH);
            let mut in_bus = Vec::with_capacity(n_in);
            for i in 0..n_in {
                let ch = if i == 0 { in_ch.max(1) } else { bus_ch(INPUT, i).max(1) };
                let start = in_ptrs.len();
                for c in 0..ch {
                    let b = match (i, c) {
                        (0, c) if c < 2 => c,
                        (1, c) if c < 2 && side_ch > 0 => 4 + c,
                        _ => 6,
                    };
                    in_ptrs.push(bufs[b].as_mut_ptr());
                }
                in_bus.push((start, ch));
            }
            let mut out_ptrs = Vec::with_capacity(n_out * MAX_CH);
            let mut out_bus = Vec::with_capacity(n_out);
            for i in 0..n_out {
                let ch = if i == 0 { out_ch.max(1) } else { bus_ch(OUTPUT, i).max(1) };
                let start = out_ptrs.len();
                for c in 0..ch {
                    let b = if i == 0 && c < 2 { 2 + c } else { 7 };
                    out_ptrs.push(bufs[b].as_mut_ptr());
                }
                out_bus.push((start, ch));
            }
            let in_bus = in_bus
                .into_iter()
                .map(|(s, ch)| AudioBusBuffers {
                    num_channels: ch as i32,
                    silence_flags: 0,
                    buffers: in_ptrs.as_mut_ptr().add(s),
                })
                .collect();
            let out_bus = out_bus
                .into_iter()
                .map(|(s, ch)| AudioBusBuffers {
                    num_channels: ch as i32,
                    silence_flags: 0,
                    buffers: out_ptrs.as_mut_ptr().add(s),
                })
                .collect();
            let mk_queues = |n: usize| -> Box<[Queue]> {
                (0..n.max(1))
                    .map(|_| Queue { vtbl: &QUEUE_VTBL, id: 0, offset: 0, value: 0.0, points: 0 })
                    .collect()
            };
            let mut queues = mk_queues(params.len());
            let changes = Box::new(Changes {
                vtbl: &CHANGES_VTBL,
                queues: queues.as_mut_ptr(),
                cap: params.len() as i32,
                count: 0,
            });
            let mut out_queues = mk_queues(64);
            let out_changes = Box::new(Changes {
                vtbl: &CHANGES_VTBL,
                queues: out_queues.as_mut_ptr(),
                cap: 64,
                count: 0,
            });
            let keys = params.iter().map(|p| p.key()).collect();
            let blank = VstEvent {
                bus_index: 0,
                sample_offset: 0,
                ppq_position: 0.0,
                flags: 0,
                type_: 0,
                body: EvBody { raw: [0; 3] },
            };
            let mut ev_buf: Box<[VstEvent]> = vec![blank; 512].into_boxed_slice();
            let events = Box::new(Events {
                vtbl: &EVENTS_VTBL,
                events: ev_buf.as_mut_ptr(),
                cap: 512,
                count: 0,
            });
            // `bufs`, `in_ptrs`, `out_ptrs` yapıya taşınsa da yığın tamponları yerinde kalır
            // (işaretçiler geçerli)
            Ok(Vst3Instance {
                component: comp,
                processor: proc_,
                controller: ctrl,
                separate,
                _host: host,
                handler,
                _module: module,
                rate,
                max_frames,
                processing: false,
                latency,
                in_ch,
                out_ch,
                side_ch,
                in_buses: n_in,
                out_buses: n_out,
                bufs,
                in_ptrs,
                out_ptrs,
                in_bus,
                out_bus,
                queues,
                changes,
                out_queues,
                out_changes,
                params,
                keys,
                sent,
                failed: false,
                ev_buf,
                events,
                has_events,
                held: [false; 128],
            })
        }
    }

    pub fn latency(&self) -> u32 {
        self.latency
    }

    pub fn params(&self) -> &[ParamInfo] {
        &self.params
    }

    /// Eklentinin normalize parametre değerleri (son gönderilen ya da başlangıçtaki).
    pub fn values(&self) -> &[f64] {
        &self.sent
    }

    /// Yan zincir girişi var mı.
    pub fn has_sidechain(&self) -> bool {
        self.side_ch > 0
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Eklentinin istediği yeniden başlatma bayrakları (gecikme değişti vb.); okununca sıfırlanır.
    pub fn take_restart_flags(&self) -> i32 {
        self.handler.restart.swap(0, Ordering::Relaxed)
    }

    /// Normalize değeri eklentinin metnine çevirir (ana iş parçacığı).
    pub fn value_text(&self, id: u32, value: f64) -> Option<String> {
        let mut buf = [0u16; 128];
        // SAFETY: geçerli denetleyici; String128 tamponu.
        let r = unsafe {
            (vt::<EditControllerVtbl>(self.controller).get_param_string_by_value)(
                self.controller,
                id,
                value,
                buf.as_mut_ptr(),
            )
        };
        (r == RESULT_OK).then(|| utf16(&buf))
    }

    /// Bileşen durumu (kaydetmek için; ana iş parçacığı).
    pub fn state(&self) -> Option<Vec<u8>> {
        let mut st = MemStream::new(Vec::new());
        // SAFETY: geçerli bileşen ve akış.
        let r =
            unsafe { (vt::<ComponentVtbl>(self.component).get_state)(self.component, st.ptr()) };
        (r == RESULT_OK).then(|| std::mem::take(&mut st.data))
    }

    /// Kaydedilmiş bileşen durumunu yükler (ana iş parçacığı).
    pub fn set_state(&mut self, data: &[u8]) -> bool {
        let mut st = MemStream::new(data.to_vec());
        // SAFETY: geçerli bileşen / denetleyici ve akış.
        unsafe {
            let ok = (vt::<ComponentVtbl>(self.component).set_state)(self.component, st.ptr())
                == RESULT_OK;
            if ok && self.separate.is_some() {
                st.pos = 0;
                (vt::<EditControllerVtbl>(self.controller).set_component_state)(
                    self.controller,
                    st.ptr(),
                );
            }
            ok
        }
    }

    /// Stereo iç içe `buf`ı yerinde işler (ses iş parçacığı; bellek ayırmaz). `key` yan zincir
    /// girişine verilir.
    pub fn process(&mut self, effect: &AudioEffect, buf: &mut [f32], key: Option<&[f32]>) {
        self.process_notes(effect, &[], buf, key);
    }

    /// Olay girişi var mı (enstrüman).
    pub fn has_note_input(&self) -> bool {
        self.has_events
    }

    /// [`Vst3Instance::process`] ve enstrümanlar için nota olayları (kare sırasında). VST3'te
    /// CC ve perde bükme parametre eşlemesi gerektirdiğinden yok sayılır.
    pub fn process_notes(
        &mut self,
        effect: &AudioEffect,
        notes: &[NoteEvent],
        buf: &mut [f32],
        key: Option<&[f32]>,
    ) {
        if self.failed {
            return;
        }
        let frames = buf.len() / 2;
        if frames == 0 {
            return;
        }
        // SAFETY: etkin eklenti (ses iş parçacığı).
        unsafe {
            if !self.processing {
                (vt::<AudioProcessorVtbl>(self.processor).set_processing)(self.processor, 1);
                self.processing = true;
            }
        }
        // Parametre değişiklikleri (ilk alt blokta)
        let mut count = 0usize;
        for (k, key_name) in self.keys.iter().enumerate() {
            if let Some(v) = effect.params.get(key_name.as_str()) {
                let v = (*v as f64).clamp(0.0, 1.0);
                if (v - self.sent[k]).abs() > 1e-9 && count < self.queues.len() {
                    self.sent[k] = v;
                    let q = &mut self.queues[count];
                    q.id = self.params[k].id;
                    q.offset = 0;
                    q.value = v;
                    q.points = 1;
                    count += 1;
                }
            }
        }
        let mut first = true;
        let mut start = 0;
        while start < frames {
            let n = (frames - start).min(self.max_frames);
            for i in 0..n {
                let (l, r) = (buf[(start + i) * 2], buf[(start + i) * 2 + 1]);
                if self.in_ch == 1 {
                    self.bufs[0][i] = (l + r) * 0.5;
                } else {
                    self.bufs[0][i] = l;
                    self.bufs[1][i] = r;
                }
                self.bufs[2][i] = self.bufs[0][i];
                self.bufs[3][i] = self.bufs[1][i];
                if self.side_ch > 0 {
                    let (kl, kr) = key
                        .and_then(|k| k.get((start + i) * 2..(start + i) * 2 + 2))
                        .map(|k| (k[0], k[1]))
                        .unwrap_or((0.0, 0.0));
                    self.bufs[4][i] = if self.side_ch == 1 { (kl + kr) * 0.5 } else { kl };
                    self.bufs[5][i] = kr;
                }
            }
            self.changes.count = if first { count as i32 } else { 0 };
            self.out_changes.count = 0;
            // Bu alt bloka düşen nota olayları
            self.events.count = 0;
            let mut ev_ptr: This = std::ptr::null_mut();
            if self.has_events {
                for e in notes.iter().filter(|e| {
                    (e.frame as usize) >= start && (e.frame as usize) < start + n
                        || (start == 0 && e.frame as usize >= frames)
                }) {
                    let off = (e.frame as usize).saturating_sub(start).min(n - 1) as i32;
                    let mut put = |type_: u16, body: EvBody| {
                        let c = self.events.count as usize;
                        if c < self.ev_buf.len() {
                            self.ev_buf[c] = VstEvent {
                                bus_index: 0,
                                sample_offset: off,
                                ppq_position: 0.0,
                                flags: EVENT_LIVE,
                                type_,
                                body,
                            };
                            self.events.count += 1;
                        }
                    };
                    let on = |pitch: u8, vel: f32| EvBody {
                        note_on: NoteOnEv {
                            channel: 0,
                            pitch: pitch as i16,
                            tuning: 0.0,
                            velocity: vel,
                            length: 0,
                            note_id: -1,
                        },
                    };
                    let off_ev = |pitch: u8| EvBody {
                        note_off: NoteOffEv {
                            channel: 0,
                            pitch: pitch as i16,
                            velocity: 0.0,
                            note_id: -1,
                            tuning: 0.0,
                        },
                    };
                    match e.kind {
                        NoteKind::On { key, vel } => {
                            self.held[key as usize & 127] = true;
                            put(NOTE_ON_EVENT, on(key, vel as f32 / 127.0));
                        }
                        NoteKind::Off { key } => {
                            self.held[key as usize & 127] = false;
                            put(NOTE_OFF_EVENT, off_ev(key));
                        }
                        NoteKind::AllOff => {
                            for k in 0..128u8 {
                                if std::mem::take(&mut self.held[k as usize]) {
                                    put(NOTE_OFF_EVENT, off_ev(k));
                                }
                            }
                        }
                        NoteKind::Cc { .. } | NoteKind::Bend(_) => {}
                    }
                }
                ev_ptr = &mut *self.events as *mut Events as This;
            }
            let mut data = ProcessData {
                process_mode: REALTIME,
                symbolic_sample_size: SAMPLE32,
                num_samples: n as i32,
                num_inputs: self.in_buses as i32,
                num_outputs: self.out_buses as i32,
                inputs: if self.in_buses > 0 {
                    self.in_bus.as_mut_ptr()
                } else {
                    std::ptr::null_mut()
                },
                outputs: self.out_bus.as_mut_ptr(),
                input_param_changes: &mut *self.changes as *mut Changes as This,
                output_param_changes: &mut *self.out_changes as *mut Changes as This,
                input_events: ev_ptr,
                output_events: std::ptr::null_mut(),
                process_context: std::ptr::null_mut(),
            };
            // SAFETY: bütün tamponlar en az `n` kare; nesneler çağrı süresince yaşar.
            let r = unsafe {
                (vt::<AudioProcessorVtbl>(self.processor).process)(self.processor, &mut data)
            };
            if r != RESULT_OK {
                self.failed = true;
                return;
            }
            for i in 0..n {
                let l = self.bufs[2][i];
                let r = if self.out_ch == 1 { l } else { self.bufs[3][i] };
                if l.is_finite() && r.is_finite() {
                    buf[(start + i) * 2] = l;
                    buf[(start + i) * 2 + 1] = r;
                }
            }
            first = false;
            start += n;
        }
        // Gönderilmemiş işaretçiler kullanılmadı uyarısı olmasın
        let _ = (&self.in_ptrs, &self.out_ptrs, &self.out_queues);
    }
}

/// Başlatma yarıda kalırsa denetleyiciyi bırakır.
unsafe fn drop_controller(ctrl: This, separate: Option<(This, This)>) {
    // SAFETY: geçerli denetleyici.
    unsafe {
        (vt::<EditControllerVtbl>(ctrl).set_component_handler)(ctrl, std::ptr::null_mut());
        if let Some((a, b)) = separate {
            if !a.is_null() && !b.is_null() {
                (vt::<ConnectionPointVtbl>(a).disconnect)(a, b);
                (vt::<ConnectionPointVtbl>(b).disconnect)(b, a);
            }
            release(a);
            release(b);
            (vt::<EditControllerVtbl>(ctrl).base.terminate)(ctrl);
        }
        release(ctrl);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_layout_matches_vst3_headers() {
        if std::mem::size_of::<usize>() == 8 {
            assert_eq!(std::mem::size_of::<ProcessSetup>(), 24);
            assert_eq!(std::mem::size_of::<AudioBusBuffers>(), 24);
            assert_eq!(std::mem::size_of::<ProcessData>(), 24 + 7 * 8);
            assert_eq!(std::mem::size_of::<ParameterInfo>(), 792);
            assert_eq!(std::mem::size_of::<PClassInfo>(), 16 + 4 + 32 + 64);
            assert_eq!(std::mem::size_of::<BusInfo>(), 12 + 256 + 8);
        }
        // FUnknown kimliği her iki düzende de aynı bayt dizisidir (GUID ...C000-000000000046)
        assert_eq!(&IID_FUNKNOWN[8..], &[0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        let t = uid(0x0102_0304, 0x0506_0708, 0x090A_0B0C, 0x0D0E_0F10);
        assert_eq!(parse_tuid(&tuid_hex(&t)), Some(t));
    }

    // --- Süreç içi sahte eklenti: tek nesne (bileşen + işleyici + denetleyici), kazanç
    // parametresi (kimlik 3, normalize 0..1 → 0..2 kat), 32 kare gecikme ve yan zincir girişi
    // (yan zincir sinyali çıkışa eklenir). ---

    const LAT: usize = 32;

    #[repr(C)]
    struct Mock {
        comp: &'static ComponentVtbl,
        proc_: &'static AudioProcessorVtbl,
        ctrl: &'static EditControllerVtbl,
        refs: u32,
        gain: f64,
        delay: Vec<[f32; 2]>,
        pos: usize,
        active: bool,
        processing: bool,
        side_active: bool,
    }

    const OFF_PROC: usize = std::mem::size_of::<usize>();
    const OFF_CTRL: usize = 2 * std::mem::size_of::<usize>();

    unsafe fn base(this: This, off: usize) -> &'static mut Mock {
        unsafe { &mut *((this as *mut u8).sub(off) as *mut Mock) }
    }

    unsafe fn qi_any(m: &mut Mock, iid: *const Tuid, obj: *mut *mut c_void) -> i32 {
        let b = m as *mut Mock as *mut u8;
        let p = if iid_eq(iid, &IID_FUNKNOWN) || iid_eq(iid, &IID_COMPONENT) {
            b
        } else if iid_eq(iid, &IID_AUDIO_PROCESSOR) {
            unsafe { b.add(OFF_PROC) }
        } else if iid_eq(iid, &IID_EDIT_CONTROLLER) {
            unsafe { b.add(OFF_CTRL) }
        } else {
            unsafe { *obj = std::ptr::null_mut() };
            return NO_INTERFACE;
        };
        m.refs += 1;
        unsafe { *obj = p as This };
        RESULT_OK
    }

    unsafe fn rel(m: &mut Mock) -> u32 {
        m.refs -= 1;
        let r = m.refs;
        if r == 0 {
            unsafe { drop(Box::from_raw(m as *mut Mock)) };
        }
        r
    }

    macro_rules! unk {
        ($off:expr, $qi:ident, $ar:ident, $rl:ident) => {
            unsafe extern "system" fn $qi(t: This, i: *const Tuid, o: *mut *mut c_void) -> i32 {
                unsafe { qi_any(base(t, $off), i, o) }
            }
            unsafe extern "system" fn $ar(t: This) -> u32 {
                let m = unsafe { base(t, $off) };
                m.refs += 1;
                m.refs
            }
            unsafe extern "system" fn $rl(t: This) -> u32 {
                unsafe { rel(base(t, $off)) }
            }
        };
    }
    unk!(0, c_qi, c_ar, c_rl);
    unk!(OFF_PROC, p_qi, p_ar, p_rl);
    unk!(OFF_CTRL, e_qi, e_ar, e_rl);

    unsafe extern "system" fn ok1(_: This) -> i32 {
        RESULT_OK
    }
    unsafe extern "system" fn ok_ptr(_: This, _: This) -> i32 {
        RESULT_OK
    }
    unsafe extern "system" fn c_ctrl_id(_: This, _: *mut Tuid) -> i32 {
        NOT_IMPLEMENTED
    }
    unsafe extern "system" fn c_io(_: This, _: i32) -> i32 {
        RESULT_OK
    }
    unsafe extern "system" fn c_bus_count(_: This, t: i32, d: i32) -> i32 {
        if t != AUDIO {
            0
        } else if d == INPUT {
            2
        } else {
            1
        }
    }
    unsafe extern "system" fn c_bus_info(_: This, _: i32, _: i32, _: i32, b: *mut BusInfo) -> i32 {
        unsafe { (*b).channel_count = 2 };
        RESULT_OK
    }
    unsafe extern "system" fn c_routing(_: This, _: *mut RoutingInfo, _: *mut RoutingInfo) -> i32 {
        NOT_IMPLEMENTED
    }
    unsafe extern "system" fn c_activate_bus(t: This, _: i32, d: i32, i: i32, s: u8) -> i32 {
        if d == INPUT && i == 1 {
            unsafe { base(t, 0).side_active = s != 0 };
        }
        RESULT_OK
    }
    unsafe extern "system" fn c_set_active(t: This, s: u8) -> i32 {
        unsafe { base(t, 0).active = s != 0 };
        RESULT_OK
    }
    unsafe extern "system" fn c_get_state(t: This, st: This) -> i32 {
        let g = unsafe { base(t, 0).gain }.to_le_bytes();
        let mut w = 0;
        unsafe {
            (vt::<BStreamVtbl>(st).write)(st, g.as_ptr() as *mut c_void, 8, &mut w);
        }
        RESULT_OK
    }
    unsafe extern "system" fn c_set_state(t: This, st: This) -> i32 {
        let mut g = [0u8; 8];
        let mut r = 0;
        unsafe {
            (vt::<BStreamVtbl>(st).read)(st, g.as_mut_ptr() as *mut c_void, 8, &mut r);
            base(t, 0).gain = f64::from_le_bytes(g);
        }
        if r == 8 { RESULT_OK } else { INVALID_ARGUMENT }
    }
    static COMP_VTBL: ComponentVtbl = ComponentVtbl {
        base: PluginBaseVtbl {
            unk: UnknownVtbl { query_interface: c_qi, add_ref: c_ar, release: c_rl },
            initialize: ok_ptr,
            terminate: ok1,
        },
        get_controller_class_id: c_ctrl_id,
        set_io_mode: c_io,
        get_bus_count: c_bus_count,
        get_bus_info: c_bus_info,
        get_routing_info: c_routing,
        activate_bus: c_activate_bus,
        set_active: c_set_active,
        set_state: c_set_state,
        get_state: c_get_state,
    };

    unsafe extern "system" fn p_arr(_: This, _: *mut u64, _: i32, _: *mut u64, _: i32) -> i32 {
        RESULT_OK
    }
    unsafe extern "system" fn p_get_arr(_: This, _: i32, _: i32, a: *mut u64) -> i32 {
        unsafe { *a = SPEAKER_STEREO };
        RESULT_OK
    }
    unsafe extern "system" fn p_size(_: This, s: i32) -> i32 {
        if s == SAMPLE32 { RESULT_OK } else { NOT_IMPLEMENTED }
    }
    unsafe extern "system" fn p_lat(_: This) -> u32 {
        LAT as u32
    }
    unsafe extern "system" fn p_setup(_: This, s: *mut ProcessSetup) -> i32 {
        let s = unsafe { &*s };
        if s.sample_rate > 0.0 && s.max_samples_per_block >= 16 {
            RESULT_OK
        } else {
            INVALID_ARGUMENT
        }
    }
    unsafe extern "system" fn p_set_proc(t: This, s: u8) -> i32 {
        unsafe { base(t, OFF_PROC).processing = s != 0 };
        RESULT_OK
    }
    unsafe extern "system" fn p_process(t: This, d: *mut ProcessData) -> i32 {
        unsafe {
            let m = base(t, OFF_PROC);
            if !m.active || !m.processing {
                return INVALID_ARGUMENT;
            }
            let d = &mut *d;
            let ch = d.input_param_changes;
            let cv = vt::<ParameterChangesVtbl>(ch);
            for i in 0..(cv.get_parameter_count)(ch) {
                let q = (cv.get_parameter_data)(ch, i);
                let qv = vt::<ParamValueQueueVtbl>(q);
                let (mut off, mut v) = (0, 0.0);
                if (qv.get_parameter_id)(q) == 3
                    && (qv.get_point)(q, (qv.get_point_count)(q) - 1, &mut off, &mut v) == RESULT_OK
                {
                    m.gain = v;
                }
            }
            let inp = &*d.inputs;
            let side = &*d.inputs.add(1);
            let out = &*d.outputs;
            for f in 0..d.num_samples as usize {
                let x = [*(*inp.buffers).add(f), *(*inp.buffers.add(1)).add(f)];
                let y = m.delay[m.pos];
                m.delay[m.pos] = x;
                m.pos = (m.pos + 1) % LAT;
                let k = [*(*side.buffers).add(f), *(*side.buffers.add(1)).add(f)];
                *(*out.buffers).add(f) = y[0] * (m.gain * 2.0) as f32 + k[0];
                *(*out.buffers.add(1)).add(f) = y[1] * (m.gain * 2.0) as f32 + k[1];
            }
        }
        RESULT_OK
    }
    unsafe extern "system" fn p_tail(_: This) -> u32 {
        0
    }
    static PROC_VTBL: AudioProcessorVtbl = AudioProcessorVtbl {
        unk: UnknownVtbl { query_interface: p_qi, add_ref: p_ar, release: p_rl },
        set_bus_arrangements: p_arr,
        get_bus_arrangement: p_get_arr,
        can_process_sample_size: p_size,
        get_latency_samples: p_lat,
        setup_processing: p_setup,
        set_processing: p_set_proc,
        process: p_process,
        get_tail_samples: p_tail,
    };

    unsafe extern "system" fn e_count(_: This) -> i32 {
        1
    }
    unsafe extern "system" fn e_info(_: This, i: i32, p: *mut ParameterInfo) -> i32 {
        if i != 0 {
            return INVALID_ARGUMENT;
        }
        unsafe {
            let p = &mut *p;
            p.id = 3;
            for (k, c) in "Kazanç".encode_utf16().enumerate() {
                p.title[k] = c;
            }
            p.default_normalized_value = 0.5;
            p.flags = 1;
        }
        RESULT_OK
    }
    unsafe extern "system" fn e_str(_: This, _: u32, v: f64, s: *mut u16) -> i32 {
        for (k, c) in
            format!("{:.1} dB", 20.0 * (v * 2.0).max(1e-6).log10()).encode_utf16().enumerate()
        {
            unsafe { *s.add(k) = c };
        }
        RESULT_OK
    }
    unsafe extern "system" fn e_val(_: This, _: u32, _: *mut u16, _: *mut f64) -> i32 {
        NOT_IMPLEMENTED
    }
    unsafe extern "system" fn e_conv(_: This, _: u32, v: f64) -> f64 {
        v
    }
    unsafe extern "system" fn e_get(t: This, _: u32) -> f64 {
        unsafe { base(t, OFF_CTRL).gain }
    }
    unsafe extern "system" fn e_set(_: This, _: u32, _: f64) -> i32 {
        RESULT_OK
    }
    unsafe extern "system" fn e_view(_: This, _: *const c_char) -> This {
        std::ptr::null_mut()
    }
    static CTRL_VTBL: EditControllerVtbl = EditControllerVtbl {
        base: PluginBaseVtbl {
            unk: UnknownVtbl { query_interface: e_qi, add_ref: e_ar, release: e_rl },
            initialize: ok_ptr,
            terminate: ok1,
        },
        set_component_state: ok_ptr,
        set_state: ok_ptr,
        get_state: ok_ptr,
        get_parameter_count: e_count,
        get_parameter_info: e_info,
        get_param_string_by_value: e_str,
        get_param_value_by_string: e_val,
        normalized_param_to_plain: e_conv,
        plain_param_to_normalized: e_conv,
        get_param_normalized: e_get,
        set_param_normalized: e_set,
        set_component_handler: ok_ptr,
        create_view: e_view,
    };

    const MOCK_CID: Tuid = uid(0x1111_2222, 0x3333_4444, 0x5555_6666, 0x7777_8888);

    #[repr(C)]
    struct MockFactory {
        vtbl: &'static Factory2Vtbl,
    }
    unsafe extern "system" fn f_qi(t: This, i: *const Tuid, o: *mut *mut c_void) -> i32 {
        unsafe {
            if iid_eq(i, &IID_PLUGIN_FACTORY2) || iid_eq(i, &IID_FUNKNOWN) {
                *o = t;
                return RESULT_OK;
            }
            *o = std::ptr::null_mut();
        }
        NO_INTERFACE
    }
    unsafe extern "system" fn f_info(_: This, i: *mut PFactoryInfo) -> i32 {
        unsafe { (&mut (*i).vendor)[..5].copy_from_slice(b"Sahte") };
        RESULT_OK
    }
    unsafe extern "system" fn f_count(_: This) -> i32 {
        2
    }
    unsafe extern "system" fn f_class(_: This, i: i32, c: *mut PClassInfo) -> i32 {
        unsafe {
            let c = &mut *c;
            if i == 0 {
                c.cid = MOCK_CID;
                c.category[..AUDIO_EFFECT_CLASS.len()].copy_from_slice(AUDIO_EFFECT_CLASS);
                c.name[..5].copy_from_slice(b"Gecik");
            } else {
                c.category[..10].copy_from_slice(b"Component ");
            }
        }
        RESULT_OK
    }
    unsafe extern "system" fn f_class2(_: This, i: i32, c: *mut PClassInfo2) -> i32 {
        if i != 0 {
            return INVALID_ARGUMENT;
        }
        unsafe {
            let c = &mut *c;
            c.sub_categories[..9].copy_from_slice(b"Fx|Delay\0");
            c.version[..5].copy_from_slice(b"1.2.3");
        }
        RESULT_OK
    }
    unsafe extern "system" fn f_create(
        _: This,
        cid: *const c_char,
        iid: *const c_char,
        o: *mut *mut c_void,
    ) -> i32 {
        unsafe {
            if *(cid as *const Tuid) != MOCK_CID {
                *o = std::ptr::null_mut();
                return INVALID_ARGUMENT;
            }
            let m = Box::into_raw(Box::new(Mock {
                comp: &COMP_VTBL,
                proc_: &PROC_VTBL,
                ctrl: &CTRL_VTBL,
                refs: 0,
                gain: 0.5,
                delay: vec![[0.0; 2]; LAT],
                pos: 0,
                active: false,
                processing: false,
                side_active: false,
            }));
            qi_any(&mut *m, iid as *const Tuid, o)
        }
    }
    static FACTORY_VTBL: Factory2Vtbl = Factory2Vtbl {
        f: FactoryVtbl {
            unk: UnknownVtbl { query_interface: f_qi, add_ref: static_ref, release: static_ref },
            get_factory_info: f_info,
            count_classes: f_count,
            get_class_info: f_class,
            create_instance: f_create,
        },
        get_class_info2: f_class2,
    };
    static FACTORY: MockFactory = MockFactory { vtbl: &FACTORY_VTBL };

    #[test]
    fn mock_plugin_lists_creates_and_processes() {
        let module =
            Arc::new(Module { factory: &FACTORY as *const MockFactory as This, lib: None });
        let classes = module.classes(Path::new("sahte.vst3"));
        assert_eq!(classes.len(), 1);
        assert_eq!(classes[0].name, "Gecik");
        assert_eq!(classes[0].vendor, "Sahte");
        assert_eq!(classes[0].features, vec!["Fx", "Delay"]);
        let id = classes[0].id.clone();
        assert!(Vst3Instance::with_module(module.clone(), "00", 48_000, 256).is_err());
        let mut inst = Vst3Instance::with_module(module, &id, 48_000, 256).expect("örnek");
        assert_eq!(inst.latency(), LAT as u32);
        assert!(inst.has_sidechain());
        assert_eq!(inst.params().len(), 1);
        assert_eq!(inst.params()[0].name, "Kazanç");
        assert_eq!(inst.values(), &[0.5]);
        assert_eq!(inst.value_text(3, 0.5).as_deref(), Some("0.0 dB"));
        // Kazanç 0.25 (×0.5), darbe 32 kare gecikir; yan zincir doğrudan eklenir
        let mut e = AudioEffect::new(regina_core::AudioEffectKind::Plugin);
        e.params.insert("p3".into(), 0.25);
        let mut buf = vec![0.0f32; 1200];
        buf[0] = 1.0;
        buf[1] = 1.0;
        let mut key = vec![0.0f32; 1200];
        key[700] = 0.125;
        inst.process(&e, &mut buf, Some(&key));
        assert!(!inst.failed());
        assert_eq!(buf[LAT * 2], 0.5);
        assert_eq!(buf[700], 0.125);
        assert_eq!(buf.iter().filter(|v| **v != 0.0).count(), 3);
        // Durum: kaydet → değiştir → geri yükle
        let st = inst.state().expect("durum");
        assert_eq!(f64::from_le_bytes(st[..8].try_into().expect("8 bayt")), 0.25);
        assert!(inst.set_state(&0.75f64.to_le_bytes()));
        assert_eq!(inst.state().map(|s| s.len()), Some(8));
        drop(inst);
    }
}
