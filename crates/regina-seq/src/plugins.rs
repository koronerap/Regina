//! Eklenti işleyicileri: CLAP ve VST3 örneklerini grafiğe bağlar.
//!
//! [`host_factory`] uygulamanın ve komut satırının kullandığı [`PluginFactory`]'dir: efektin
//! eklenti dosyasının uzantısına göre (`.clap` / `.vst3`) örneği ana iş parçacığında oluşturur.
//! Açılamayan eklenti atlanır (sinyal olduğu gibi geçer) ve uyarı günlüğe yazılır.

use regina_audio::clap::{ClapInstance, NoteEvent, NoteKind};
use regina_audio::vst3::Vst3Instance;
use regina_core::AudioEffect;

use crate::graph::{InsertProc, MAX_BLOCK};
use crate::instruments::{NoteEv, TimedEv};

/// Nota olaylarını eklenti olaylarına çevirir (önceden ayrılmış tampona).
fn convert(events: &[TimedEv], out: &mut Vec<NoteEvent>) {
    out.clear();
    for e in events.iter().take(out.capacity()) {
        let kind = match e.ev {
            NoteEv::On { key, vel } => NoteKind::On { key, vel },
            NoteEv::Off { key } => NoteKind::Off { key },
            NoteEv::Cc { cc, value } => NoteKind::Cc { cc, value },
            NoteEv::Bend(b) => NoteKind::Bend(b),
            NoteEv::AllOff => NoteKind::AllOff,
        };
        out.push(NoteEvent { frame: e.frame, kind });
    }
}

/// Eklenti biçimi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Clap,
    Vst3,
}

/// Dosya uzantısından biçim.
pub fn format_of(path: &std::path::Path) -> Option<Format> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "clap" => Some(Format::Clap),
        "vst3" => Some(Format::Vst3),
        _ => None,
    }
}

struct ClapProc(ClapInstance, Vec<NoteEvent>);

impl InsertProc for ClapProc {
    fn process(&mut self, effect: &AudioEffect, buf: &mut [f32], _key: Option<&[f32]>, _r: u32) {
        self.0.process(effect, buf);
    }

    fn process_notes(&mut self, fx: &AudioEffect, ev: &[TimedEv], buf: &mut [f32], _r: u32) {
        convert(ev, &mut self.1);
        self.0.process_notes(fx, &self.1, buf);
    }

    fn latency(&self) -> u32 {
        self.0.latency()
    }

    fn reset(&mut self) {
        self.0.reset();
    }
}

struct Vst3Proc(Vst3Instance, Vec<NoteEvent>);

impl InsertProc for Vst3Proc {
    fn process(&mut self, effect: &AudioEffect, buf: &mut [f32], key: Option<&[f32]>, _r: u32) {
        self.0.process(effect, buf, key);
    }

    fn process_notes(&mut self, fx: &AudioEffect, ev: &[TimedEv], buf: &mut [f32], _r: u32) {
        convert(ev, &mut self.1);
        self.0.process_notes(fx, &self.1, buf, None);
    }

    fn latency(&self) -> u32 {
        self.0.latency()
    }
}

/// Eklenti örneği oluşturur (ana iş parçacığı).
pub fn create(effect: &AudioEffect, rate: u32) -> Result<Box<dyn InsertProc>, String> {
    let (path, id) = effect.plugin.as_ref().ok_or("eklenti dosyası yok")?;
    match format_of(path) {
        Some(Format::Clap) => {
            let i = ClapInstance::new(path, id, rate, MAX_BLOCK as u32)?;
            Ok(Box::new(ClapProc(i, Vec::with_capacity(1024))))
        }
        Some(Format::Vst3) => {
            let i = Vst3Instance::new(path, id, rate, MAX_BLOCK as u32)?;
            Ok(Box::new(Vst3Proc(i, Vec::with_capacity(1024))))
        }
        None => Err(format!("bilinmeyen eklenti biçimi: {}", path.display())),
    }
}

/// Uygulamanın eklenti fabrikası.
pub fn host_factory(effect: &AudioEffect, rate: u32) -> Option<Box<dyn InsertProc>> {
    match create(effect, rate) {
        Ok(p) => Some(p),
        Err(e) => {
            tracing::warn!("eklenti açılamadı: {e}");
            None
        }
    }
}

/// Eklentinin parametreleri (arayüzde genel denetimler için; örnek geçici olarak açılır).
pub fn describe(
    effect: &AudioEffect,
    rate: u32,
) -> Result<(Vec<regina_audio::clap::ParamInfo>, Vec<f64>, u32), String> {
    let (path, id) = effect.plugin.as_ref().ok_or("eklenti dosyası yok")?;
    match format_of(path) {
        Some(Format::Clap) => {
            let i = ClapInstance::new(path, id, rate, MAX_BLOCK as u32)?;
            Ok((i.params().to_vec(), i.values().to_vec(), i.latency()))
        }
        Some(Format::Vst3) => {
            let i = Vst3Instance::new(path, id, rate, MAX_BLOCK as u32)?;
            Ok((i.params().to_vec(), i.values().to_vec(), i.latency()))
        }
        None => Err(format!("bilinmeyen eklenti biçimi: {}", path.display())),
    }
}

/// Eklenti bir enstrüman mı (CLAP "instrument", VST3 "Instrument" özelliği).
pub fn is_instrument(p: &regina_audio::clap::PluginInfo) -> bool {
    p.features
        .iter()
        .any(|f| f.eq_ignore_ascii_case("instrument") || f.eq_ignore_ascii_case("synth"))
}

/// Bütün standart klasörlerde CLAP ve VST3 efektleri.
pub fn scan_all() -> Vec<regina_audio::clap::PluginInfo> {
    let mut v = regina_audio::clap::scan(&regina_audio::clap::search_dirs());
    v.extend(regina_audio::vst3::scan(&regina_audio::vst3::search_dirs()));
    v
}
