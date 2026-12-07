//! Dosyalar: `.raudio` paketi (K2), yerel WAV okuma / yazma (8/16/24/32 bit tamsayı, 32/64 bit
//! kayan nokta) ve FFmpeg ile diğer biçimler (MP3, AAC/M4A, FLAC, Ogg/Opus, video dosyalarının
//! ses akışı).

use crate::samples::Samples;
use crate::{Marker, WaveDoc};
use regina_doc::DocKind;
use regina_doc::package::{PackageReader, PackageWriter};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Açılabilen uzantılar (dosya iletişimi süzgeci).
pub const OPEN_EXTENSIONS: &[&str] = &[
    "raudio", "wav", "wave", "mp3", "m4a", "aac", "flac", "ogg", "opus", "aif", "aiff", "wma",
    "mp4", "mov", "mkv", "webm",
];

/// Kaydetme / dışa aktarma biçimi.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioFormat {
    Raudio,
    Wav16,
    Wav24,
    WavFloat,
    Flac,
    Mp3,
    Aac,
    Opus,
}

impl AudioFormat {
    pub const ALL: [AudioFormat; 8] = [
        AudioFormat::Raudio,
        AudioFormat::Wav16,
        AudioFormat::Wav24,
        AudioFormat::WavFloat,
        AudioFormat::Flac,
        AudioFormat::Mp3,
        AudioFormat::Aac,
        AudioFormat::Opus,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AudioFormat::Raudio => "Regina ses belgesi (.raudio)",
            AudioFormat::Wav16 => "WAV 16 bit",
            AudioFormat::Wav24 => "WAV 24 bit",
            AudioFormat::WavFloat => "WAV 32 bit kayan nokta",
            AudioFormat::Flac => "FLAC (kayıpsız)",
            AudioFormat::Mp3 => "MP3",
            AudioFormat::Aac => "AAC (.m4a)",
            AudioFormat::Opus => "Opus (.ogg)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            AudioFormat::Raudio => "raudio",
            AudioFormat::Wav16 | AudioFormat::Wav24 | AudioFormat::WavFloat => "wav",
            AudioFormat::Flac => "flac",
            AudioFormat::Mp3 => "mp3",
            AudioFormat::Aac => "m4a",
            AudioFormat::Opus => "ogg",
        }
    }

    /// Kayıplı mı (bit hızı ayarı anlamlı).
    pub fn lossy(self) -> bool {
        matches!(self, AudioFormat::Mp3 | AudioFormat::Aac | AudioFormat::Opus)
    }

    /// Katmanlı / tam doğruluklu belge mi (kaydetme sonrası "kaydedildi" sayılır).
    pub fn is_document(self) -> bool {
        matches!(self, AudioFormat::Raudio)
    }

    /// Uzantıdan biçim (`.wav` → 24 bit).
    pub fn from_path(path: &Path) -> Option<AudioFormat> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "raudio" => AudioFormat::Raudio,
            "wav" | "wave" => AudioFormat::Wav24,
            "flac" => AudioFormat::Flac,
            "mp3" => AudioFormat::Mp3,
            "m4a" | "aac" | "mp4" => AudioFormat::Aac,
            "ogg" | "opus" => AudioFormat::Opus,
            _ => return None,
        })
    }
}

/// Kaydetme seçenekleri.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SaveOptions {
    pub format: AudioFormat,
    /// Kayıplı biçimler için bit hızı (bps).
    pub bitrate: u32,
}

impl SaveOptions {
    pub fn for_path(path: &Path) -> Option<SaveOptions> {
        Some(SaveOptions { format: AudioFormat::from_path(path)?, bitrate: 192_000 })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("G/Ç hatası: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Doc(#[from] regina_doc::DocError),
    #[error("ses çözülemedi: {0}")]
    Media(String),
    #[error("desteklenmeyen biçim: {0}")]
    Unsupported(String),
    #[error("geçersiz dosya: {0}")]
    Invalid(String),
}

// ---------------------------------------------------------------------------
// .raudio
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct RaudioDoc {
    name: String,
    sample_rate: u32,
    frames: u64,
    /// Kanal başına blob anahtarı (f32 küçük sonlu, ham).
    channels: Vec<String>,
    #[serde(default)]
    markers: Vec<Marker>,
    #[serde(default)]
    rack: Vec<regina_core::AudioEffect>,
}

fn save_raudio(doc: &WaveDoc, path: &Path) -> Result<(), FileError> {
    let mut w = PackageWriter::new();
    let channels = doc
        .channels
        .iter()
        .map(|c| {
            let v = c.to_vec();
            let mut bytes = Vec::with_capacity(v.len() * 4);
            for s in v {
                bytes.extend_from_slice(&s.to_le_bytes());
            }
            w.add_blob_stored(bytes)
        })
        .collect();
    if let Some(png) = thumbnail_png(doc, 256, 64) {
        w.set_thumbnail_png(png);
    }
    let meta = RaudioDoc {
        name: doc.name.clone(),
        sample_rate: doc.sample_rate,
        frames: doc.frames() as u64,
        channels,
        markers: doc.markers.clone(),
        rack: doc.rack.clone(),
    };
    w.write(path, DocKind::Audio, &meta)?;
    Ok(())
}

fn open_raudio(path: &Path) -> Result<WaveDoc, FileError> {
    let mut r = PackageReader::open(path)?;
    let (kind, meta): (DocKind, serde_json::Value) = r.document()?;
    if kind == DocKind::Session {
        return Err(FileError::Invalid("bu bir çok kanallı ses oturumu (DAW'da açılır)".into()));
    }
    if kind != DocKind::Audio {
        return Err(FileError::Invalid(format!("bu bir ses belgesi değil ({kind:?})")));
    }
    let meta: RaudioDoc =
        serde_json::from_value(meta).map_err(|e| FileError::Invalid(e.to_string()))?;
    if meta.channels.is_empty() || meta.channels.len() > crate::MAX_CHANNELS {
        return Err(FileError::Invalid(format!("kanal sayısı {}", meta.channels.len())));
    }
    let mut chans = Vec::new();
    for key in &meta.channels {
        let b = r.blob(key)?;
        let v: Vec<f32> =
            b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        if v.len() as u64 != meta.frames {
            return Err(FileError::Invalid("kanal uzunlukları tutmuyor".into()));
        }
        chans.push(Samples::from_vec(v));
    }
    let mut doc = WaveDoc {
        name: meta.name,
        sample_rate: meta.sample_rate.clamp(crate::MIN_RATE, crate::MAX_RATE),
        channels: chans,
        markers: meta.markers,
        rack: meta.rack,
    };
    doc.tidy_markers();
    Ok(doc)
}

/// Dalga formu küçük resmi (PNG).
pub fn thumbnail_png(doc: &WaveDoc, w: u32, h: u32) -> Option<Vec<u8>> {
    let px = crate::render::waveform_rgba(doc, 0, doc.frames(), w, h);
    crate::render::png(w, h, px).ok()
}

// ---------------------------------------------------------------------------
// WAV
// ---------------------------------------------------------------------------

/// WAV baytlarını çözer: (örnekleme hızı, kanal sayısı, iç içe örnekler).
pub fn decode_wav(bytes: &[u8]) -> Result<(u32, usize, Vec<f32>), FileError> {
    let bad = |m: &str| FileError::Invalid(format!("WAV: {m}"));
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad("RIFF/WAVE başlığı yok"));
    }
    let u16_at = |o: usize| u16::from_le_bytes([bytes[o], bytes[o + 1]]);
    let u32_at =
        |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
    let mut pos = 12;
    let mut fmt: Option<(u16, usize, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32_at(pos + 4) as usize;
        let body_start = pos + 8;
        let body_end = (body_start + len).min(bytes.len());
        match id {
            b"fmt " if len >= 16 => {
                let mut tag = u16_at(body_start);
                let ch = u16_at(body_start + 2) as usize;
                let rate = u32_at(body_start + 4);
                let bits = u16_at(body_start + 14);
                if tag == 0xFFFE && len >= 26 {
                    tag = u16_at(body_start + 24); // WAVE_FORMAT_EXTENSIBLE alt biçimi
                }
                fmt = Some((tag, ch, rate, bits));
            }
            b"data" => data = Some(&bytes[body_start..body_end]),
            _ => {}
        }
        pos = body_start + len + (len & 1);
    }
    let (tag, ch, rate, bits) = fmt.ok_or_else(|| bad("fmt bölümü yok"))?;
    let data = data.ok_or_else(|| bad("data bölümü yok"))?;
    if ch == 0 || ch > crate::MAX_CHANNELS {
        return Err(bad(&format!("{ch} kanal desteklenmiyor")));
    }
    if !(crate::MIN_RATE..=crate::MAX_RATE).contains(&rate) {
        return Err(bad(&format!("örnekleme hızı {rate}")));
    }
    let samples: Vec<f32> = match (tag, bits) {
        (1, 8) => data.iter().map(|b| (*b as f32 - 128.0) / 128.0).collect(),
        (1, 16) => data
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
            .collect(),
        (1, 24) => data
            .chunks_exact(3)
            .map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0)
            .collect(),
        (1, 32) => data
            .chunks_exact(4)
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2_147_483_648.0)
            .collect(),
        (3, 32) => {
            data.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
        }
        (3, 64) => data
            .chunks_exact(8)
            .map(|c| f64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]) as f32)
            .collect(),
        _ => return Err(FileError::Unsupported(format!("WAV biçim {tag}, {bits} bit"))),
    };
    let frames = samples.len() / ch;
    let mut samples = samples;
    samples.truncate(frames * ch);
    Ok((rate, ch, samples))
}

/// WAV kodlar (16 / 24 bit tamsayı ya da 32 bit kayan nokta). 16 bitte TPDF titreşim (dither).
pub fn encode_wav(doc: &WaveDoc, format: AudioFormat) -> Vec<u8> {
    let ch = doc.channel_count() as u16;
    let (tag, bits): (u16, u16) = match format {
        AudioFormat::Wav16 => (1, 16),
        AudioFormat::WavFloat => (3, 32),
        _ => (1, 24),
    };
    let bps = bits as usize / 8;
    let frames = doc.frames();
    let data_len = frames * ch as usize * bps;
    let mut out = Vec::with_capacity(44 + data_len);
    let fmt_len: u32 = if tag == 3 { 18 } else { 16 };
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(
        &((4 + 8 + fmt_len + 8 + data_len as u32) + if tag == 3 { 12 } else { 0 }).to_le_bytes(),
    );
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&fmt_len.to_le_bytes());
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&ch.to_le_bytes());
    out.extend_from_slice(&doc.sample_rate.to_le_bytes());
    out.extend_from_slice(&(doc.sample_rate * ch as u32 * bps as u32).to_le_bytes());
    out.extend_from_slice(&(ch * bps as u16).to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    if tag == 3 {
        out.extend_from_slice(&0u16.to_le_bytes());
        // Kayan noktalı WAV'da fact bölümü
        out.extend_from_slice(b"fact");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&(frames as u32).to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    let mut rng = 0x9E37_79B9u32;
    let mut rand = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng as f32 / u32::MAX as f32
    };
    let step = 1 << 16;
    let mut f = 0;
    while f < frames {
        let e = (f + step).min(frames);
        let block = doc.interleaved(f, e);
        for s in block {
            match bits {
                16 => {
                    let d = (rand() - rand()) / 32768.0;
                    let v = ((s + d).clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    out.extend_from_slice(&v.to_le_bytes());
                }
                24 => {
                    let v = (s.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                    out.extend_from_slice(&v.to_le_bytes()[..3]);
                }
                _ => out.extend_from_slice(&s.to_le_bytes()),
            }
        }
        f = e;
    }
    out
}

// ---------------------------------------------------------------------------
// Açma / kaydetme
// ---------------------------------------------------------------------------

fn stem(path: &Path) -> String {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("Ses").to_string()
}

/// Ses dosyasını açar.
pub fn open(path: &Path) -> Result<WaveDoc, FileError> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "raudio" {
        return open_raudio(path);
    }
    if ext == "wav" || ext == "wave" {
        let bytes = std::fs::read(path)?;
        match decode_wav(&bytes) {
            Ok((rate, ch, data)) => {
                return Ok(WaveDoc::from_interleaved(stem(path), rate, ch, &data));
            }
            Err(FileError::Unsupported(_)) => {} // FFmpeg dener (ADPCM, µ-law…)
            Err(e) => return Err(e),
        }
    }
    let dec = regina_media::audio::decode_audio(path, crate::MAX_CHANNELS, |_| true)
        .map_err(|e| FileError::Media(e.to_string()))?;
    let rate = dec.sample_rate.clamp(crate::MIN_RATE, crate::MAX_RATE);
    let mut doc =
        WaveDoc::from_interleaved(stem(path), dec.sample_rate, dec.channels, &dec.samples);
    if rate != dec.sample_rate {
        doc.sample_rate = dec.sample_rate;
        crate::ops::resample(&mut doc, rate);
    }
    Ok(doc)
}

/// Belgeyi kaydeder / dışa aktarır.
pub fn save(doc: &WaveDoc, path: &Path, opts: SaveOptions) -> Result<(), FileError> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    if opts.format != AudioFormat::Raudio && doc.has_rack() {
        // Dışa aktarılan dosyaya efekt rafı işlenir
        return save(&doc.rendered(), path, opts);
    }
    match opts.format {
        AudioFormat::Raudio => save_raudio(doc, path),
        AudioFormat::Wav16 | AudioFormat::Wav24 | AudioFormat::WavFloat => {
            let bytes = encode_wav(doc, opts.format);
            let tmp = path.with_extension("tmp-regina");
            std::fs::write(&tmp, bytes)?;
            std::fs::rename(&tmp, path)?;
            Ok(())
        }
        f => encode_ffmpeg(doc, path, f, opts.bitrate),
    }
}

fn encode_ffmpeg(
    doc: &WaveDoc,
    path: &Path,
    format: AudioFormat,
    bitrate: u32,
) -> Result<(), FileError> {
    use regina_media::encode::{AudioCodec, ExportSettings, Exporter};
    let codec = match format {
        AudioFormat::Flac => AudioCodec::Flac,
        AudioFormat::Mp3 => AudioCodec::Mp3,
        AudioFormat::Aac => AudioCodec::Aac,
        AudioFormat::Opus => AudioCodec::Opus,
        f => return Err(FileError::Unsupported(format!("{f:?}"))),
    };
    // Kayıplı kodlayıcıların desteklediği hızlar
    let rate =
        match format {
            AudioFormat::Opus => 48_000,
            AudioFormat::Mp3 | AudioFormat::Aac
                if ![32_000, 44_100, 48_000].contains(&doc.sample_rate) =>
            {
                if doc.sample_rate < 44_100 { 44_100 } else { 48_000 }
            }
            _ => doc.sample_rate,
        };
    let mut work;
    let src = if rate != doc.sample_rate {
        work = doc.clone();
        crate::ops::resample(&mut work, rate);
        &work
    } else {
        doc
    };
    let mut s = ExportSettings::new(path, 0, 0, regina_core::Rational::new(30, 1));
    s.video = None;
    s.audio = Some(codec);
    s.audio_bitrate = bitrate.clamp(32_000, 512_000) as u64;
    s.sample_rate = rate;
    // Mono mono kalır (ses yüksekliği değişmesin); çok kanallı ilk iki kanala indirilir
    let mono = src.channel_count() == 1;
    s.audio_channels = if mono { 1 } else { 2 };
    let mut ex = Exporter::new(s).map_err(|e| FileError::Media(e.to_string()))?;
    let frames = src.frames();
    let step = 1 << 15;
    let mut f = 0;
    while f < frames {
        let e = (f + step).min(frames);
        let l = src.channels[0].read(f, e);
        let buf: Vec<f32> = if mono {
            l
        } else {
            let r = src.channels[1].read(f, e);
            l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]).collect()
        };
        ex.push_audio(&buf).map_err(|e| FileError::Media(e.to_string()))?;
        f = e;
    }
    ex.finish().map_err(|e| FileError::Media(e.to_string()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Bölgeler ve toplu işlem
// ---------------------------------------------------------------------------

/// Dosya adında kullanılamayan karakterleri değiştirir.
pub fn safe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() { "ses".into() } else { s }
}

fn unique(
    dir: &Path,
    stem: &str,
    ext: &str,
    used: &mut Vec<std::path::PathBuf>,
) -> std::path::PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut i = 2;
    while used.contains(&p) {
        p = dir.join(format!("{stem} ({i}).{ext}"));
        i += 1;
    }
    used.push(p.clone());
    p
}

/// Her bölgeyi ayrı dosyaya aktarır (`dir/<bölge adı>.<uzantı>`). Bölge yoksa hata.
pub fn export_regions(
    doc: &WaveDoc,
    dir: &Path,
    opts: SaveOptions,
) -> Result<Vec<std::path::PathBuf>, FileError> {
    let regions: Vec<&Marker> = doc.markers.iter().filter(|m| m.is_region()).collect();
    if regions.is_empty() {
        return Err(FileError::Invalid("belgede bölge yok".into()));
    }
    std::fs::create_dir_all(dir)?;
    let mut used = Vec::new();
    let mut out = Vec::new();
    for m in regions {
        let part = doc.slice(m.start as usize, m.end.unwrap_or(m.start) as usize);
        let path = unique(dir, &safe_name(&m.name), opts.format.extension(), &mut used);
        save(&part, &path, opts)?;
        out.push(path);
    }
    Ok(out)
}

/// Toplu işlem: her dosyayı açar, komutları uygular ve `out_dir`e (aynı adla, seçilen biçimde)
/// kaydeder. `progress(i, yol)` false dönerse durur. Dosya başına sonuç döner.
pub fn batch(
    files: &[std::path::PathBuf],
    out_dir: &Path,
    cmds: &[crate::command::WaveCommand],
    opts: SaveOptions,
    mut progress: impl FnMut(usize, &Path) -> bool,
) -> Vec<(std::path::PathBuf, Result<std::path::PathBuf, String>)> {
    let mut used = Vec::new();
    let mut out = Vec::new();
    for (i, f) in files.iter().enumerate() {
        if !progress(i, f) {
            break;
        }
        let r = (|| {
            let mut d = open(f).map_err(|e| e.to_string())?;
            crate::command::apply_all(&mut d, cmds).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
            let path = unique(out_dir, &safe_name(&stem(f)), opts.format.extension(), &mut used);
            if path == *f {
                return Err("çıktı girdinin üzerine yazardı".to_string());
            }
            save(&d, &path, opts).map_err(|e| e.to_string())?;
            Ok(path)
        })();
        out.push((f.clone(), r));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_export_and_batch() {
        let dir = tmp("regions");
        let _ = std::fs::remove_dir_all(&dir);
        let mut d = doc();
        d.markers.push(Marker {
            id: Default::default(),
            name: "Giriş/1".into(),
            start: 1000,
            end: Some(2000),
        });
        let files =
            export_regions(&d, &dir, SaveOptions { format: AudioFormat::WavFloat, bitrate: 0 })
                .expect("aktar");
        assert_eq!(files.len(), 2);
        assert!(
            files[1].file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("Giriş_1"))
        );
        let part = open(&files[1]).expect("aç");
        assert_eq!(part.frames(), 1000);
        let out = dir.join("out");
        let cmds = vec![crate::command::WaveCommand::Gain {
            db: -6.0,
            start: None,
            end: None,
            channels: None,
        }];
        let res = batch(
            &files,
            &out,
            &cmds,
            SaveOptions { format: AudioFormat::WavFloat, bitrate: 0 },
            |_, _| true,
        );
        assert_eq!(res.len(), 2);
        let p = res[1].1.as_ref().expect("işlendi");
        let b = open(p).expect("aç");
        assert!((b.channels[0].get(10) - part.channels[0].get(10) * 0.501).abs() < 1e-3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("regina-wave-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d.join(name)
    }

    fn doc() -> WaveDoc {
        let v: Vec<f32> = (0..9600).map(|i| ((i as f32) * 0.03).sin() * 0.5).collect();
        let mut d = WaveDoc::from_interleaved("deneme", 48_000, 2, &v);
        d.markers.push(Marker {
            id: Default::default(),
            name: "m".into(),
            start: 100,
            end: Some(200),
        });
        d
    }

    #[test]
    fn raudio_roundtrip_is_exact() {
        let d = doc();
        let p = tmp("a.raudio");
        save(&d, &p, SaveOptions { format: AudioFormat::Raudio, bitrate: 0 }).expect("kaydet");
        let back = open(&p).expect("aç");
        assert_eq!(back, d);
        assert!(
            regina_doc::package::PackageReader::open(&p).expect("paket").thumbnail_png().is_some()
        );
    }

    #[test]
    fn wav_roundtrips() {
        let d = doc();
        for (f, tol) in
            [(AudioFormat::WavFloat, 0.0), (AudioFormat::Wav24, 2e-7), (AudioFormat::Wav16, 1e-4)]
        {
            let p = tmp(&format!("b-{f:?}.wav"));
            save(&d, &p, SaveOptions { format: f, bitrate: 0 }).expect("kaydet");
            let back = open(&p).expect("aç");
            assert_eq!((back.sample_rate, back.channel_count(), back.frames()), (48_000, 2, 4800));
            let a = d.channels[1].to_vec();
            let b = back.channels[1].to_vec();
            let err = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
            assert!(err <= tol, "{f:?}: {err}");
        }
    }

    #[test]
    fn flac_via_ffmpeg_is_lossless_enough() {
        let d = doc();
        let p = tmp("c.flac");
        save(&d, &p, SaveOptions { format: AudioFormat::Flac, bitrate: 0 }).expect("kaydet");
        let back = open(&p).expect("aç");
        assert_eq!(back.channel_count(), 2);
        assert_eq!(back.sample_rate, 48_000);
        assert!((back.frames() as i64 - 4800).abs() < 10, "{}", back.frames());
        let err = (0..4000)
            .map(|i| (back.channels[0].get(i) - d.channels[0].get(i)).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 1e-3, "{err}");
    }
}
