//! Diğer kurgu programlarıyla değişim: OpenTimelineIO (JSON), Final Cut Pro 7 XML ve CMX3600 EDL.
//!
//! İçe aktarmada medya bilgisi (süre, çözünürlük...) çekirdekte okunamaz; çağıran bir
//! [`MediaResolver`] verir (uygulamada FFmpeg probe). Çözülemeyen dosyalar kayıp olarak eklenir.

pub mod edl;
pub mod fcpxml;
pub mod otio;

use crate::id::*;
use crate::model::*;
use crate::time::{Rational, Time};
use std::path::{Path, PathBuf};

/// Değişim formatları.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Format {
    Otio,
    FcpXml,
    Edl,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Otio, Format::FcpXml, Format::Edl];

    pub fn label(self) -> &'static str {
        match self {
            Format::Otio => "OpenTimelineIO (.otio)",
            Format::FcpXml => "Final Cut Pro 7 XML (.xml)",
            Format::Edl => "CMX3600 EDL (.edl)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Otio => "otio",
            Format::FcpXml => "xml",
            Format::Edl => "edl",
        }
    }

    pub fn from_path(path: &Path) -> Option<Format> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "otio" => Some(Format::Otio),
            "xml" | "fcpxml" => Some(Format::FcpXml),
            "edl" => Some(Format::Edl),
            _ => None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum InterchangeError {
    #[error("ayrıştırma hatası: {0}")]
    Parse(String),
    #[error("desteklenmeyen içerik: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, InterchangeError>;

/// İçe aktarmada dosya yolu → medya varlığı (probe). EDL'de yalnızca ad bilinir; çözümleyici
/// adı bir klasörde arayabilir.
pub trait MediaResolver {
    fn resolve(&mut self, path: &Path) -> Option<MediaAsset>;
}

impl<F: FnMut(&Path) -> Option<MediaAsset>> MediaResolver for F {
    fn resolve(&mut self, path: &Path) -> Option<MediaAsset> {
        self(path)
    }
}

/// Dışa aktarma uyarıları (desteklenmeyen öğeler).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ExportNotes {
    pub skipped: Vec<String>,
}

/// İçe aktarmada medya havuzunu yolla tekilleştirir.
pub(crate) struct AssetPool<'a> {
    pub project: &'a mut Project,
    pub resolver: &'a mut dyn MediaResolver,
}

impl AssetPool<'_> {
    /// Yolu çözüp varlık kimliği döndürür; çözülemezse kayıp bir varlık ekler.
    pub fn get(
        &mut self,
        path: &Path,
        name: &str,
        duration: Option<Time>,
        has_video: bool,
        has_audio: bool,
    ) -> AssetId {
        if let Some(a) = self.project.media.iter().find(|a| a.path == path) {
            return a.id;
        }
        let asset = match self.resolver.resolve(path) {
            Some(mut a) => {
                a.path = path.to_path_buf();
                a
            }
            None => MediaAsset {
                id: AssetId::new(),
                name: if name.is_empty() {
                    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
                } else {
                    name.to_string()
                },
                path: path.to_path_buf(),
                relative_path: None,
                kind: if has_video { MediaKind::Video } else { MediaKind::Audio },
                duration,
                video: has_video.then(|| VideoInfo {
                    width: self.project.settings.width,
                    height: self.project.settings.height,
                    fps: self.project.settings.fps,
                    codec: "?".into(),
                    pixel_format: "?".into(),
                    rotation: 0,
                    has_alpha: false,
                    variable_fps: false,
                }),
                audio: has_audio.then(|| AudioInfo {
                    sample_rate: 48_000,
                    channels: 2,
                    codec: "?".into(),
                }),
                file_size: 0,
                proxy: None,
                cursor_track: None,
                missing: true,
            },
        };
        let id = asset.id;
        self.project.media.push(asset);
        id
    }
}

/// `file://` URL'sini yola çevirir (yüzde kodlamasını çözer).
pub fn url_to_path(url: &str) -> PathBuf {
    let s = url
        .strip_prefix("file://localhost/")
        .or_else(|| url.strip_prefix("file:///"))
        .or_else(|| url.strip_prefix("file://"))
        .unwrap_or(url);
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    let decoded = String::from_utf8_lossy(&out).to_string();
    // Windows sürücü harfi yoksa (Unix yolu) başa / koy
    if cfg!(windows) || decoded.get(1..2) == Some(":") {
        PathBuf::from(decoded)
    } else {
        PathBuf::from(format!("/{decoded}"))
    }
}

/// Yolu `file://` URL'sine çevirir.
pub fn path_to_url(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file:///");
    for ch in s.trim_start_matches('/').chars() {
        match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '/' | ':' | '-' | '_' | '.' | '~' => out.push(ch),
            c => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

/// Aynı kaynaktan, aynı zaman ve kaynak aralığındaki görüntü + ses kliplerini bağlar.
pub(crate) fn auto_link(project: &mut Project) {
    let videos: Vec<(ClipId, Option<AssetId>, Time, Time, Time)> = project
        .sequence
        .video_tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .map(|c| (c.id, c.asset(), c.start, c.duration, c.source_in))
        .collect();
    for (vid, asset, start, dur, sin) in videos {
        let Some(asset) = asset else { continue };
        let tol = Time::from_millis(2);
        let audio = project.sequence.audio_tracks.iter().flat_map(|t| t.clips.iter()).find(|c| {
            c.asset() == Some(asset)
                && c.link.is_none()
                && (c.start - start).abs() <= tol
                && (c.duration - dur).abs() <= tol
                && (c.source_in - sin).abs() <= tol
        });
        if let Some(aid) = audio.map(|c| c.id) {
            let link = LinkId::new();
            for id in [vid, aid] {
                if let Some(c) = project.sequence.clip_mut(id) {
                    c.link = Some(link);
                }
            }
        }
    }
}

/// Kare hızını yaklaşık oranlı sayıdan bulur.
pub(crate) fn fps_from_f64(rate: f64) -> Rational {
    for r in Rational::COMMON_FPS {
        if (r.as_f64() - rate).abs() < 0.01 {
            return r;
        }
    }
    Rational::new((rate * 1000.0).round() as i32, 1000)
}

/// Bir içe aktarmanın sonunda track sayısını en az 1 video + 1 ses olacak şekilde tamamlar.
pub(crate) fn finish_import(project: &mut Project) {
    if project.sequence.video_tracks.is_empty() {
        project.sequence.video_tracks.push(Track::new(TrackKind::Video, "V1"));
    }
    if project.sequence.audio_tracks.is_empty() {
        project.sequence.audio_tracks.push(Track::new(TrackKind::Audio, "A1"));
    }
    for t in project.sequence.tracks_mut() {
        t.sort();
    }
    auto_link(project);
    crate::edit::normalize(project);
}

/// İçe aktarılmış bir projeyi hedef projeye yeni sekans olarak ekler; medya yola göre birleşir.
pub fn merge_as_sequence(target: &mut Project, src: Project) -> SequenceId {
    let mut remap: std::collections::HashMap<AssetId, AssetId> = Default::default();
    for a in src.media {
        match target.media.iter().find(|x| x.path == a.path) {
            Some(x) => {
                remap.insert(a.id, x.id);
            }
            None => {
                remap.insert(a.id, a.id);
                target.media.push(a);
            }
        }
    }
    let mut seq = src.sequence;
    seq.id = SequenceId::new();
    for t in seq.tracks_mut() {
        for c in &mut t.clips {
            if let ClipSource::Media { asset, .. } = &mut c.source {
                if let Some(n) = remap.get(asset) {
                    *asset = *n;
                }
            }
        }
    }
    let names: Vec<String> = target.all_sequences().map(|s| s.name.clone()).collect();
    if names.contains(&seq.name) {
        let base = seq.name.clone();
        seq.name =
            (2..).map(|i| format!("{base} {i}")).find(|n| !names.contains(n)).unwrap_or(base);
    }
    let id = seq.id;
    target.sequences.push(seq);
    id
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Test projesi: iki dosyadan V1 + A1 klipleri, geçiş, işaretçi ve bir metin klibi.
    pub fn sample() -> Project {
        let mut p = Project::default();
        let mk = |name: &str, secs: i64| MediaAsset {
            id: AssetId::new(),
            name: name.into(),
            path: PathBuf::from(format!("C:/Medya/Çekim {name}")),
            relative_path: None,
            kind: MediaKind::Video,
            duration: Some(Time::from_secs(secs)),
            video: Some(VideoInfo {
                width: 1920,
                height: 1080,
                fps: Rational::FPS_30,
                codec: "h264".into(),
                pixel_format: "yuv420p".into(),
                rotation: 0,
                has_alpha: false,
                variable_fps: false,
            }),
            audio: Some(AudioInfo { sample_rate: 48_000, channels: 2, codec: "aac".into() }),
            file_size: 0,
            proxy: None,
            cursor_track: None,
            missing: false,
        };
        let a = mk("a.mp4", 20);
        let b = mk("b.mp4", 20);
        let (aid, bid) = (a.id, b.id);
        p.media.push(a);
        p.media.push(b);
        let v1 = p.sequence.video_tracks[0].id;
        let a1 = p.sequence.audio_tracks[0].id;
        crate::pro::place_range(
            &mut p,
            aid,
            Time::from_secs(1),
            Time::from_secs(5),
            Some(v1),
            Some(a1),
            Time::ZERO,
            None,
            crate::pro::PlaceMode::Overwrite,
        )
        .expect("a");
        crate::pro::place_range(
            &mut p,
            bid,
            Time::from_secs(2),
            Time::from_secs(6),
            Some(v1),
            Some(a1),
            Time::from_secs(4),
            None,
            crate::pro::PlaceMode::Overwrite,
        )
        .expect("b");
        let (l, r) =
            (p.sequence.video_tracks[0].clips[0].id, p.sequence.video_tracks[0].clips[1].id);
        crate::edit::add_transition(&mut p, l, r, TransitionKind::Dissolve, Time::from_secs(1))
            .expect("geçiş");
        crate::edit::add_marker(&mut p, Time::from_secs(3), "Vuruş");
        p
    }

    /// Çözümleyici: örnek projedeki varlıkları yola göre döndürür.
    pub fn resolver(src: &Project) -> impl FnMut(&Path) -> Option<MediaAsset> + '_ {
        move |path: &Path| {
            src.media
                .iter()
                .find(|a| a.path == path || a.path.file_name() == path.file_name())
                .cloned()
                .map(|mut a| {
                    a.id = AssetId::new();
                    a
                })
        }
    }

    /// İki projenin V1/A1 kliplerini (başlangıç, süre, kaynak giriş, dosya adı) karşılaştırır.
    pub fn same_cuts(a: &Project, b: &Project, kind: TrackKind) {
        let list = |p: &Project| -> Vec<(i64, i64, i64, String)> {
            p.sequence.tracks_of(kind)[0]
                .clips
                .iter()
                .map(|c| {
                    let name = c
                        .asset()
                        .and_then(|id| p.asset(id))
                        .and_then(|x| x.path.file_name().map(|n| n.to_string_lossy().to_string()))
                        .unwrap_or_default();
                    (
                        (c.start.as_seconds() * 30.0).round() as i64,
                        (c.duration.as_seconds() * 30.0).round() as i64,
                        (c.source_in.as_seconds() * 30.0).round() as i64,
                        name,
                    )
                })
                .collect()
        };
        assert_eq!(list(a), list(b), "{kind:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_reuses_media_by_path() {
        let src = test_support::sample();
        let mut target = Project::default();
        target.media.push(src.media[0].clone());
        let (json, _) = otio::export(&src);
        let mut res = test_support::resolver(&src);
        let imported = otio::import(&json, &mut res).expect("içe aktar");
        let sid = merge_as_sequence(&mut target, imported);
        assert_eq!(target.media.len(), 2, "aynı yol tekrar eklenmez");
        let seq = target.sequence_by_id(sid).expect("sekans");
        assert_eq!(seq.video_tracks[0].clips[0].asset(), Some(target.media[0].id));
        assert!(target.switch_sequence(sid));
        crate::edit::validate(&target).expect("geçerli");
    }

    #[test]
    fn url_roundtrip() {
        let p = PathBuf::from("C:/Medya/Çekim a.mp4");
        let u = path_to_url(&p);
        assert_eq!(u, "file:///C:/Medya/%C3%87ekim%20a.mp4");
        assert_eq!(url_to_path(&u), p);
        assert_eq!(url_to_path("file://localhost/C:/x%20y.mov"), PathBuf::from("C:/x y.mov"));
        assert_eq!(Format::from_path(Path::new("a.OTIO")), Some(Format::Otio));
    }
}
