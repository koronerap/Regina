//! Serileştirilebilir düzenleme komutları (K12).
//!
//! Betikler, makrolar ve yapay zeka ajanları timeline'ı bu komutlarla değiştirir. Komutlar
//! JSON'dan okunur (`{"op": "split", "at": 4.5}`), zamanlar saniye cinsindendir. Bir komut
//! listesi [`apply_all`] ile uygulanır; çağıran taraf listenin tamamını tek bir geri alma
//! adımı olarak kaydeder. Bir komut başarısız olursa proje değiştirilmeden kalır.

use crate::anim::Animatable;
use crate::edit::{self, Edge, EditError};
use crate::id::*;
use crate::model::*;
use crate::time::Time;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Kırpılacak kenar.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrimEdge {
    Start,
    End,
}

/// Tek bir düzenleme. Track'ler kimlikle ya da "V1", "A2" gibi adla verilebilir.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    /// Medyayı ana video track'inin sonuna ekler (görüntü ve ses bağlı klipler olarak).
    AppendMedia {
        asset: AssetId,
    },
    /// Medyayı `at` saniyesine yerleştirir; altında kalanın üzerine yazar.
    PlaceMedia {
        asset: AssetId,
        at: f64,
        #[serde(default)]
        video_track: Option<String>,
        #[serde(default)]
        audio_track: Option<String>,
    },
    /// Metin klibi ekler. Track verilmezse ana track'in üstünde boş bir video track'i seçilir.
    AddText {
        text: String,
        at: f64,
        duration: f64,
        #[serde(default)]
        track: Option<String>,
        #[serde(default)]
        font_size: Option<f32>,
        /// sRGB 0..1 RGBA
        #[serde(default)]
        color: Option<[f32; 4]>,
    },
    /// Düz renk klibi ekler.
    AddColor {
        color: [f32; 4],
        at: f64,
        duration: f64,
        #[serde(default)]
        track: Option<String>,
    },
    /// Klipleri `at` anında böler; `clips` boşsa o andaki tüm klipler.
    Split {
        #[serde(default)]
        clips: Vec<ClipId>,
        at: f64,
    },
    Delete {
        clips: Vec<ClipId>,
        /// Boşluğu kapat (sonraki klipleri sola kaydır).
        #[serde(default)]
        ripple: bool,
    },
    /// Klibi (ve bağlı klipleri) yeni başlangıca taşır.
    Move {
        clip: ClipId,
        start: f64,
    },
    /// Klibin bir kenarını `to` saniyesine kırpar ya da uzatır.
    Trim {
        clip: ClipId,
        edge: TrimEdge,
        to: f64,
        #[serde(default)]
        ripple: bool,
    },
    SetSpeed {
        clip: ClipId,
        speed: f64,
    },
    Duplicate {
        clips: Vec<ClipId>,
    },
    Group {
        clips: Vec<ClipId>,
    },
    Ungroup {
        clips: Vec<ClipId>,
    },
    Link {
        clips: Vec<ClipId>,
    },
    Unlink {
        clips: Vec<ClipId>,
    },
    /// İki bitişik klip arasına geçiş.
    AddTransition {
        left: ClipId,
        right: ClipId,
        kind: TransitionKind,
        #[serde(default = "default_transition_secs")]
        duration: f64,
    },
    RemoveTransition {
        id: TransitionId,
    },
    AddEffect {
        clip: ClipId,
        kind: EffectKind,
        #[serde(default)]
        params: BTreeMap<String, f32>,
    },
    RemoveEffect {
        clip: ClipId,
        effect: EffectId,
    },
    SetEffectParam {
        clip: ClipId,
        effect: EffectId,
        param: String,
        value: f32,
    },
    /// Klibin JSON gösterimine birleştirme yaması (RFC 7396) uygular.
    SetClip {
        clip: ClipId,
        patch: Value,
    },
    AddTrack {
        kind: TrackKind,
    },
    RemoveTrack {
        track: String,
    },
    SetTrack {
        track: String,
        patch: Value,
    },
    AddMarker {
        at: f64,
        #[serde(default)]
        name: String,
        #[serde(default)]
        note: String,
    },
    RemoveMarker {
        id: MarkerId,
    },
    /// `[from, to)` aralığını kaldırır, boşluk kalır.
    LiftRange {
        from: f64,
        to: f64,
    },
    /// `[from, to)` aralığını kaldırır ve boşluğu kapatır.
    ExtractRange {
        from: f64,
        to: f64,
    },
    CloseGaps {
        track: String,
    },
    /// Proje ayarlarına birleştirme yaması (çözünürlük, kare hızı, arka plan...).
    SetSettings {
        patch: Value,
    },
    Rename {
        name: String,
    },
}

fn default_transition_secs() -> f64 {
    0.5
}

/// Komut hatası: hangi komutta, neden.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandError {
    pub index: usize,
    pub message: String,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "komut {}: {}", self.index + 1, self.message)
    }
}

impl std::error::Error for CommandError {}

fn secs(s: f64) -> Result<Time, String> {
    if !s.is_finite() || s < 0.0 {
        return Err(format!("geçersiz zaman: {s}"));
    }
    Ok(Time::from_seconds(s))
}

fn err(e: EditError) -> String {
    e.to_string()
}

/// "V1", "a2" ya da track kimliği.
pub fn resolve_track(project: &Project, name: &str) -> Result<TrackId, String> {
    let n = name.trim();
    if let Ok(u) = uuid::Uuid::parse_str(n) {
        let id = TrackId(u);
        return project
            .sequence
            .track(id)
            .map(|t| t.id)
            .ok_or_else(|| err(EditError::TrackNotFound));
    }
    let lower = n.to_ascii_lowercase();
    let (kind, rest) = if let Some(r) = lower.strip_prefix('v') {
        (TrackKind::Video, r)
    } else if let Some(r) = lower.strip_prefix('a') {
        (TrackKind::Audio, r)
    } else {
        return Err(format!("track bulunamadı: {name}"));
    };
    let idx: usize = rest.parse().map_err(|_| format!("track bulunamadı: {name}"))?;
    project
        .sequence
        .tracks_of(kind)
        .get(idx.wrapping_sub(1))
        .map(|t| t.id)
        .ok_or_else(|| format!("track bulunamadı: {name}"))
}

/// `[a, b)` aralığı boş olan bir üst video track'i; yoksa yenisi eklenir.
fn free_overlay_track(project: &mut Project, a: Time, b: Time) -> TrackId {
    let free = project
        .sequence
        .video_tracks
        .iter()
        .skip(1)
        .find(|t| !t.locked && t.clips.iter().all(|c| c.end() <= a || c.start >= b))
        .map(|t| t.id);
    free.unwrap_or_else(|| edit::add_track(project, TrackKind::Video))
}

fn rgba(c: [f32; 4]) -> Color {
    Color { r: c[0], g: c[1], b: c[2], a: c[3] }
}

/// RFC 7396 JSON birleştirme yaması.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    if let Value::Object(p) = patch {
        if !target.is_object() {
            *target = Value::Object(Default::default());
        }
        if let Value::Object(t) = target {
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else {
                    merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        }
    } else {
        *target = patch.clone();
    }
}

fn patched<T: Serialize + for<'de> Deserialize<'de>>(
    value: &T,
    patch: &Value,
) -> Result<T, String> {
    let mut v = serde_json::to_value(value).map_err(|e| e.to_string())?;
    merge_patch(&mut v, patch);
    serde_json::from_value(v).map_err(|e| format!("yama uygulanamadı: {e}"))
}

fn ids_json<T: Serialize>(ids: &[T]) -> Value {
    json!(ids)
}

impl Command {
    /// Geçmişte görünen kısa ad.
    pub fn label(&self) -> &'static str {
        match self {
            Command::AppendMedia { .. } | Command::PlaceMedia { .. } => "Medya ekle",
            Command::AddText { .. } => "Metin ekle",
            Command::AddColor { .. } => "Renk klibi ekle",
            Command::Split { .. } => "Böl",
            Command::Delete { .. } => "Sil",
            Command::Move { .. } => "Taşı",
            Command::Trim { .. } => "Kırp",
            Command::SetSpeed { .. } => "Hız",
            Command::Duplicate { .. } => "Çoğalt",
            Command::Group { .. } => "Grupla",
            Command::Ungroup { .. } => "Grubu çöz",
            Command::Link { .. } => "Bağla",
            Command::Unlink { .. } => "Bağlantıyı kaldır",
            Command::AddTransition { .. } => "Geçiş ekle",
            Command::RemoveTransition { .. } => "Geçişi kaldır",
            Command::AddEffect { .. } => "Efekt ekle",
            Command::RemoveEffect { .. } => "Efekti kaldır",
            Command::SetEffectParam { .. } => "Efekt ayarı",
            Command::SetClip { .. } => "Klip özellikleri",
            Command::AddTrack { .. } => "Track ekle",
            Command::RemoveTrack { .. } => "Track sil",
            Command::SetTrack { .. } => "Track özellikleri",
            Command::AddMarker { .. } => "İşaretçi ekle",
            Command::RemoveMarker { .. } => "İşaretçiyi kaldır",
            Command::LiftRange { .. } => "Aralığı kaldır",
            Command::ExtractRange { .. } => "Aralığı çıkar",
            Command::CloseGaps { .. } => "Boşlukları kapat",
            Command::SetSettings { .. } => "Proje ayarları",
            Command::Rename { .. } => "Yeniden adlandır",
        }
    }

    /// Komutu uygular; sonuç olarak oluşturulan kimlikleri vb. döndürür.
    pub fn apply(&self, p: &mut Project) -> Result<Value, String> {
        Ok(match self {
            Command::AppendMedia { asset } => {
                ids_json(&edit::append_media(p, *asset).map_err(err)?)
            }
            Command::PlaceMedia { asset, at, video_track, audio_track } => {
                let vt = match video_track {
                    Some(n) => Some(resolve_track(p, n)?),
                    None => p.sequence.video_tracks.first().map(|t| t.id),
                };
                let at_ = match audio_track {
                    Some(n) => Some(resolve_track(p, n)?),
                    None => p.sequence.audio_tracks.first().map(|t| t.id),
                };
                ids_json(&edit::add_media(p, *asset, vt, at_, secs(*at)?).map_err(err)?)
            }
            Command::AddText { text, at, duration, track, font_size, color } => {
                let (a, d) = (secs(*at)?, secs(*duration)?);
                let tid = match track {
                    Some(n) => resolve_track(p, n)?,
                    None => free_overlay_track(p, a, a + d),
                };
                let mut data = TextData { text: text.clone(), ..Default::default() };
                if let Some(s) = font_size {
                    data.font_size = *s;
                }
                if let Some(c) = color {
                    data.color = rgba(*c);
                }
                let name: String = text.chars().take(32).collect();
                let clip = Clip::new(name, ClipSource::Text(data), a, d);
                json!(edit::insert_clip(p, tid, clip).map_err(err)?)
            }
            Command::AddColor { color, at, duration, track } => {
                let (a, d) = (secs(*at)?, secs(*duration)?);
                let tid = match track {
                    Some(n) => resolve_track(p, n)?,
                    None => free_overlay_track(p, a, a + d),
                };
                let clip = Clip::new("Renk", ClipSource::Color(rgba(*color)), a, d);
                json!(edit::insert_clip(p, tid, clip).map_err(err)?)
            }
            Command::Split { clips, at } => {
                ids_json(&edit::split_at(p, clips, secs(*at)?).map_err(err)?)
            }
            Command::Delete { clips, ripple } => {
                edit::delete_clips(p, clips, *ripple).map_err(err)?;
                Value::Null
            }
            Command::Move { clip, start } => {
                edit::move_clip_to(p, *clip, secs(*start)?).map_err(err)?;
                Value::Null
            }
            Command::Trim { clip, edge, to, ripple } => {
                let e = match edge {
                    TrimEdge::Start => Edge::Start,
                    TrimEdge::End => Edge::End,
                };
                edit::trim_clip(p, *clip, e, secs(*to)?, *ripple).map_err(err)?;
                Value::Null
            }
            Command::SetSpeed { clip, speed } => {
                edit::set_clip_speed(p, *clip, *speed).map_err(err)?;
                Value::Null
            }
            Command::Duplicate { clips } => {
                ids_json(&edit::duplicate_clips(p, clips).map_err(err)?)
            }
            Command::Group { clips } => json!(edit::group_clips(p, clips).map_err(err)?),
            Command::Ungroup { clips } => {
                edit::ungroup_clips(p, clips).map_err(err)?;
                Value::Null
            }
            Command::Link { clips } => {
                edit::link(p, clips).map_err(err)?;
                Value::Null
            }
            Command::Unlink { clips } => {
                edit::unlink(p, clips).map_err(err)?;
                Value::Null
            }
            Command::AddTransition { left, right, kind, duration } => {
                json!(edit::add_transition(p, *left, *right, *kind, secs(*duration)?).map_err(err)?)
            }
            Command::RemoveTransition { id } => {
                edit::remove_transition(p, *id).map_err(err)?;
                Value::Null
            }
            Command::AddEffect { clip, kind, params } => {
                let c = p.sequence.clip_mut(*clip).ok_or_else(|| err(EditError::ClipNotFound))?;
                let mut fx = Effect::new(*kind);
                for (k, v) in params {
                    if !kind.params().iter().any(|d| d.key == k) {
                        return Err(format!("{kind:?} efektinde '{k}' ayarı yok"));
                    }
                    fx.params.insert(k.clone(), Animatable::constant(*v));
                }
                let id = fx.id;
                c.effects.push(fx);
                json!(id)
            }
            Command::RemoveEffect { clip, effect } => {
                let c = p.sequence.clip_mut(*clip).ok_or_else(|| err(EditError::ClipNotFound))?;
                let n = c.effects.len();
                c.effects.retain(|e| e.id != *effect);
                if c.effects.len() == n {
                    return Err("efekt bulunamadı".into());
                }
                Value::Null
            }
            Command::SetEffectParam { clip, effect, param, value } => {
                let c = p.sequence.clip_mut(*clip).ok_or_else(|| err(EditError::ClipNotFound))?;
                let fx =
                    c.effects.iter_mut().find(|e| e.id == *effect).ok_or("efekt bulunamadı")?;
                if !fx.kind.params().iter().any(|d| d.key == param) {
                    return Err(format!("{:?} efektinde '{param}' ayarı yok", fx.kind));
                }
                fx.params.insert(param.clone(), Animatable::constant(*value));
                Value::Null
            }
            Command::SetClip { clip, patch } => {
                let c = p.sequence.clip(*clip).ok_or_else(|| err(EditError::ClipNotFound))?;
                let mut new: Clip = patched(c, patch)?;
                new.id = *clip;
                if new.duration <= Time::ZERO {
                    return Err(err(EditError::InvalidRange));
                }
                *p.sequence.clip_mut(*clip).ok_or_else(|| err(EditError::ClipNotFound))? = new;
                edit::normalize(p);
                Value::Null
            }
            Command::AddTrack { kind } => json!(edit::add_track(p, *kind)),
            Command::RemoveTrack { track } => {
                let id = resolve_track(p, track)?;
                edit::remove_track(p, id).map_err(err)?;
                Value::Null
            }
            Command::SetTrack { track, patch } => {
                let id = resolve_track(p, track)?;
                let t = p.sequence.track(id).ok_or_else(|| err(EditError::TrackNotFound))?;
                let mut new: Track = patched(t, patch)?;
                if new.id != id || new.kind != t.kind {
                    return Err("track kimliği ve türü değiştirilemez".into());
                }
                new.id = id;
                *p.sequence.track_mut(id).ok_or_else(|| err(EditError::TrackNotFound))? = new;
                edit::normalize(p);
                Value::Null
            }
            Command::AddMarker { at, name, note } => {
                let id = edit::add_marker(p, secs(*at)?, name.clone());
                if !note.is_empty() {
                    if let Some(m) = p.sequence.markers.iter_mut().find(|m| m.id == id) {
                        m.note = note.clone();
                    }
                }
                json!(id)
            }
            Command::RemoveMarker { id } => {
                if !p.sequence.markers.iter().any(|m| m.id == *id) {
                    return Err("işaretçi bulunamadı".into());
                }
                edit::remove_marker(p, *id);
                Value::Null
            }
            Command::LiftRange { from, to } => {
                edit::lift_range(p, secs(*from)?, secs(*to)?).map_err(err)?;
                Value::Null
            }
            Command::ExtractRange { from, to } => {
                edit::extract_range(p, secs(*from)?, secs(*to)?).map_err(err)?;
                Value::Null
            }
            Command::CloseGaps { track } => {
                let id = resolve_track(p, track)?;
                edit::close_all_gaps(p, id).map_err(err)?;
                Value::Null
            }
            Command::SetSettings { patch } => {
                let s: ProjectSettings = patched(&p.settings, patch)?;
                if s.width == 0 || s.height == 0 || s.width > 16384 || s.height > 16384 {
                    return Err("geçersiz çözünürlük".into());
                }
                p.settings = s;
                Value::Null
            }
            Command::Rename { name } => {
                p.name = name.clone();
                Value::Null
            }
        })
    }
}

/// Komut listesini sırayla uygular. Hata olursa proje eski hâline döner.
pub fn apply_all(project: &mut Project, commands: &[Command]) -> Result<Vec<Value>, CommandError> {
    let before = project.clone();
    let mut out = Vec::with_capacity(commands.len());
    for (index, c) in commands.iter().enumerate() {
        match c.apply(project) {
            Ok(v) => out.push(v),
            Err(message) => {
                *project = before;
                return Err(CommandError { index, message });
            }
        }
    }
    if let Err(message) = edit::validate(project) {
        *project = before;
        return Err(CommandError { index: commands.len().saturating_sub(1), message });
    }
    Ok(out)
}

/// Komut listesinin geçmiş etiketi.
pub fn label_for(commands: &[Command]) -> String {
    match commands {
        [] => "Düzenleme".into(),
        [c] => c.label().into(),
        [c, ..] => format!("{} (+{})", c.label(), commands.len() - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_with_color() -> (Project, ClipId) {
        let mut p = Project::new("t", ProjectSettings::default());
        let v1 = p.sequence.video_tracks[0].id;
        let c = Clip::new("c", ClipSource::Color(Color::BLACK), Time::ZERO, Time::from_secs(10));
        let id = edit::insert_clip(&mut p, v1, c).expect("ekle");
        (p, id)
    }

    #[test]
    fn json_commands_split_move_and_patch() {
        let (mut p, id) = project_with_color();
        let cmds: Vec<Command> = serde_json::from_value(json!([
            {"op": "split", "clips": [id], "at": 4.0},
            {"op": "add_marker", "at": 2.0, "name": "giriş"},
            {"op": "add_text", "text": "Merhaba", "at": 1.0, "duration": 3.0},
            {"op": "set_clip", "clip": id, "patch": {"name": "ilk"}},
        ]))
        .expect("json");
        let out = apply_all(&mut p, &cmds).expect("uygula");
        assert_eq!(p.sequence.video_tracks[0].clips.len(), 2);
        assert_eq!(p.sequence.clip(id).map(|c| c.name.as_str()), Some("ilk"));
        assert_eq!(p.sequence.markers.len(), 1);
        assert_eq!(p.sequence.video_tracks.len(), 2, "metin için üst track kullanıldı");
        assert!(out[0].as_array().is_some_and(|a| a.len() == 1));
        assert_eq!(label_for(&cmds), "Böl (+3)");
    }

    #[test]
    fn failing_command_rolls_back_everything() {
        let (mut p, id) = project_with_color();
        let before = p.clone();
        let cmds = vec![
            Command::Split { clips: vec![id], at: 4.0 },
            Command::Move { clip: ClipId::new(), start: 1.0 },
        ];
        let e = apply_all(&mut p, &cmds).expect_err("hata");
        assert_eq!(e.index, 1);
        assert_eq!(p, before);
    }

    #[test]
    fn track_names_resolve() {
        let (p, _) = project_with_color();
        assert_eq!(resolve_track(&p, "V1").ok(), Some(p.sequence.video_tracks[0].id));
        assert_eq!(resolve_track(&p, "a2").ok(), Some(p.sequence.audio_tracks[1].id));
        assert!(resolve_track(&p, "V9").is_err());
    }

    #[test]
    fn merge_patch_rfc7396() {
        let mut v = json!({"a": 1, "b": {"c": 2, "d": 3}});
        merge_patch(&mut v, &json!({"a": null, "b": {"c": 5}, "e": [1]}));
        assert_eq!(v, json!({"b": {"c": 5, "d": 3}, "e": [1]}));
    }
}
