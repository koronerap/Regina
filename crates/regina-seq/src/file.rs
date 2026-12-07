//! Oturum dosyası: `.raudio` paketi (K2), tür [`DocKind::Session`].
//!
//! `manifest.json` oturum modelini ve kaynak listesini taşır; her kaynağın her kanalı ayrı bir
//! blob'dur (f32 küçük sonlu, ham, sıkıştırmasız). Tek kanallı ses belgesiyle aynı uzantıyı
//! paylaşır; açarken [`regina_doc::package::peek_kind`] türü ayırır.

use regina_doc::DocKind;
use regina_doc::package::{PackageReader, PackageWriter};
use regina_wave::samples::Samples;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::model::{Session, Source, SourceId};

/// Oturum biçim sürümü (manifest içinde).
pub const SESSION_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct SourceEntry {
    id: SourceId,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    frames: u64,
    channels: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct SessionFile {
    version: u32,
    session: Session,
    sources: Vec<SourceEntry>,
}

fn to_bytes(s: &Samples) -> Vec<u8> {
    let v = s.to_vec();
    let mut b = Vec::with_capacity(v.len() * 4);
    for x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}

/// Oturumu kaydeder.
pub fn save(s: &Session, path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut w = PackageWriter::new();
    let sources = s
        .sources
        .0
        .values()
        .map(|src| SourceEntry {
            id: src.id,
            name: src.name.clone(),
            path: src.path.clone(),
            frames: src.frames().max(0) as u64,
            channels: src.channels.iter().map(|c| w.add_blob_stored(to_bytes(c))).collect(),
        })
        .collect();
    let file = SessionFile { version: SESSION_VERSION, session: s.clone(), sources };
    w.write(path, DocKind::Session, &file).map_err(|e| e.to_string())
}

/// Oturumu açar.
pub fn open(path: &Path) -> Result<Session, String> {
    let mut r = PackageReader::open(path).map_err(|e| e.to_string())?;
    let (kind, v): (DocKind, serde_json::Value) = r.document().map_err(|e| e.to_string())?;
    if kind != DocKind::Session {
        return Err(format!("bu bir ses oturumu değil ({kind:?})"));
    }
    let f: SessionFile = serde_json::from_value(v).map_err(|e| e.to_string())?;
    if f.version > SESSION_VERSION {
        return Err(format!("oturum sürümü {} bu Regina sürümünden yeni", f.version));
    }
    let mut s = f.session;
    for e in f.sources {
        if e.channels.is_empty() || e.channels.len() > regina_wave::MAX_CHANNELS {
            return Err(format!("kaynak '{}': kanal sayısı {}", e.name, e.channels.len()));
        }
        let mut chans = Vec::with_capacity(e.channels.len());
        for key in &e.channels {
            let b = r.blob(key).map_err(|e| e.to_string())?;
            let v: Vec<f32> =
                b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            if v.len() as u64 != e.frames {
                return Err(format!("kaynak '{}': kanal uzunlukları tutmuyor", e.name));
            }
            chans.push(Samples::from_vec(v));
        }
        let src = Source { id: e.id, name: e.name, path: e.path, channels: chans };
        s.sources.0.insert(src.id, Arc::new(src));
    }
    s.sample_rate = s.sample_rate.clamp(regina_wave::MIN_RATE, regina_wave::MAX_RATE);
    s.tempo.tidy();
    // Kayıp kaynaklı klipler atılır (bozuk paket)
    let known: std::collections::BTreeSet<SourceId> = s.sources.0.keys().copied().collect();
    for t in &mut s.tracks {
        t.clips.retain(|c| c.is_midi() || known.contains(&c.source));
        if let Some(i) = &mut t.instrument {
            i.zones.retain(|z| known.contains(&z.source));
        }
        if t.frozen.is_some_and(|f| !known.contains(&f.source)) {
            t.frozen = None;
        }
        t.sort_clips();
    }
    Ok(s)
}

/// Dosya bir oturum mu (`.raudio` ses belgesinden ayırmak için).
pub fn is_session(path: &Path) -> bool {
    regina_doc::package::peek_kind(path).is_ok_and(|k| k == DocKind::Session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{SeqCommand, apply_all};

    #[test]
    fn session_roundtrip_keeps_model_and_audio() {
        let dir = std::env::temp_dir().join(format!("regina-seq-{}", uuid::Uuid::new_v4()));
        let p = dir.join("oturum.raudio");
        let mut s = Session::new("Deneme", 44_100);
        let data: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let sid = s.sources.insert(Source::from_interleaved("ton", 2, &data));
        let cmds: Vec<SeqCommand> = serde_json::from_str(&format!(
            r#"[{{"op":"add_track","name":"A"}},
                {{"op":"add_clip","source":"{sid}","track":"A","at":0.5}},
                {{"op":"add_track","kind":"bus","name":"B"}},
                {{"op":"add_send","track":"A","target":"B"}},
                {{"op":"set_tempo","bpm":100,"num":3}},
                {{"op":"add_automation","track":"A","target":"pan","points":[[0,-1],[1,1]]}}]"#
        ))
        .expect("komutlar");
        apply_all(&mut s, &cmds).expect("uygula");
        save(&s, &p).expect("kaydet");
        assert!(is_session(&p));
        // Tek kanallı ses belgesi olarak açılmaz
        assert!(regina_wave::file::open(&p).is_err());
        let back = open(&p).expect("aç");
        assert_eq!(back, s);
        let src = back.sources.get(sid).expect("kaynak");
        assert_eq!(src.channels[1].to_vec(), s.sources.get(sid).expect("k").channels[1].to_vec());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
