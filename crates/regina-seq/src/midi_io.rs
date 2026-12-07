//! MIDI aygıtları (midir): giriş listesi ve bağlantı.
//!
//! Gelen iletiler motorun canlı MIDI halkasına yazılır ([`crate::engine::EngineHandle::midi_tx`]);
//! ses iş parçacığı onları seçili ya da kayda hazır enstrüman kanalına iletir. Sistem (SysEx,
//! saat) iletileri yok sayılır.

use std::sync::{Arc, Mutex};

use crate::engine::RawMidi;

/// Bağlı MIDI girişleri (aygıt adları). Aygıt yoksa ya da MIDI alt sistemi açılamazsa boş.
pub fn inputs() -> Vec<String> {
    let Ok(m) = midir::MidiInput::new("Regina") else { return Vec::new() };
    m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect()
}

/// Açık MIDI girişi; bırakılınca bağlantı kapanır.
pub struct MidiInput {
    _conn: midir::MidiInputConnection<()>,
    pub name: String,
}

/// `name` adlı girişi açar; iletiler `tx`e yazılır.
pub fn open(name: &str, tx: Arc<Mutex<rtrb::Producer<RawMidi>>>) -> Result<MidiInput, String> {
    let mut m = midir::MidiInput::new("Regina").map_err(|e| e.to_string())?;
    m.ignore(midir::Ignore::All);
    let ports = m.ports();
    let port = ports
        .iter()
        .find(|p| m.port_name(p).is_ok_and(|n| n == name))
        .ok_or_else(|| format!("MIDI girişi bulunamadı: {name}"))?
        .clone();
    let conn = m
        .connect(
            &port,
            "regina-in",
            move |_stamp, msg, _| {
                let Some(&status) = msg.first() else { return };
                // Yalnız kanal iletileri
                if !(0x80..0xF0).contains(&status) {
                    return;
                }
                let b =
                    [status, msg.get(1).copied().unwrap_or(0), msg.get(2).copied().unwrap_or(0)];
                if let Ok(mut t) = tx.lock() {
                    let _ = t.push(b);
                }
            },
            (),
        )
        .map_err(|e| e.to_string())?;
    Ok(MidiInput { _conn: conn, name: name.to_string() })
}
