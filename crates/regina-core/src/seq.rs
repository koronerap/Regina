//! Sekans işlemleri: yeni sekans, iç içe sekans (nest), çoklu kamera (multicam), açı değiştirme.

use crate::edit::{EditError, EditResult, clear_range, finish_track, normalize, split_clip_value};
use crate::id::*;
use crate::model::*;
use crate::time::Time;
use std::collections::HashMap;

/// Boş bir sekans ekler (etkin olmayan listeye) ve kimliğini döndürür.
pub fn new_sequence(project: &mut Project, name: impl Into<String>) -> SequenceId {
    let mut s = Sequence::new_default();
    s.name = name.into();
    let id = s.id;
    project.sequences.push(s);
    id
}

/// Sekansı (etkin değilse) siler; kullanan iç içe klipler de kaldırılır.
pub fn delete_sequence(project: &mut Project, id: SequenceId) -> EditResult {
    if project.sequence.id == id {
        return Err(EditError::InvalidRange);
    }
    let before = project.sequences.len();
    project.sequences.retain(|s| s.id != id);
    if project.sequences.len() == before {
        return Err(EditError::Nothing);
    }
    let users: Vec<ClipId> = project
        .all_sequences()
        .flat_map(|s| s.all_clips())
        .filter(|c| c.nested() == Some(id))
        .map(|c| c.id)
        .collect();
    for seq in std::iter::once(&mut project.sequence).chain(project.sequences.iter_mut()) {
        for t in seq.tracks_mut() {
            t.clips.retain(|c| !users.contains(&c.id));
            finish_track(t);
        }
    }
    normalize(project);
    Ok(())
}

/// Sekansı yeni kimliklerle (sekans, track, klip, geçiş, bağ, grup, işaretçi) çoğaltır ve
/// kopyanın kimliğini döndürür. Kopya etkin olmayan listeye eklenir.
pub fn duplicate_sequence(
    project: &mut Project,
    id: SequenceId,
    name: impl Into<String>,
) -> EditResult<SequenceId> {
    let mut s = project.sequence_by_id(id).ok_or(EditError::Nothing)?.clone();
    s.id = SequenceId::new();
    s.name = name.into();
    let mut clips: HashMap<ClipId, ClipId> = HashMap::new();
    let mut links: HashMap<LinkId, LinkId> = HashMap::new();
    let mut groups: HashMap<GroupId, GroupId> = HashMap::new();
    for t in s.tracks_mut() {
        t.id = TrackId::new();
        for c in &mut t.clips {
            let n = ClipId::new();
            clips.insert(c.id, n);
            c.id = n;
            c.link = c.link.map(|l| *links.entry(l).or_default());
            c.group = c.group.map(|g| *groups.entry(g).or_default());
            for m in &mut c.markers {
                m.id = MarkerId::new();
            }
        }
    }
    for t in s.tracks_mut() {
        for tr in &mut t.transitions {
            tr.id = TransitionId::new();
            tr.left = clips.get(&tr.left).copied().unwrap_or(tr.left);
            tr.right = clips.get(&tr.right).copied().unwrap_or(tr.right);
        }
    }
    for m in &mut s.markers {
        m.id = MarkerId::new();
    }
    let new = s.id;
    project.sequences.push(s);
    Ok(new)
}

/// `inner` sekansı `outer`'ın içinde (doğrudan veya dolaylı) kullanılıyor mu?
pub fn contains_sequence(project: &Project, outer: SequenceId, inner: SequenceId) -> bool {
    fn walk(p: &Project, s: SequenceId, target: SequenceId, depth: u32) -> bool {
        if s == target {
            return true;
        }
        if depth > 16 {
            return true; // döngü koruması: şüpheli durumda "evet"
        }
        let Some(seq) = p.sequence_by_id(s) else { return false };
        seq.all_clips().filter_map(|c| c.nested()).any(|n| walk(p, n, target, depth + 1))
    }
    walk(project, outer, inner, 0)
}

/// Bir sekansı etkin sekansa iç içe klip olarak ekler (görüntü + ses, bağlı).
pub fn place_sequence(
    project: &mut Project,
    sequence: SequenceId,
    video: Option<TrackId>,
    audio: Option<TrackId>,
    at: Time,
) -> EditResult<Vec<ClipId>> {
    // Kendini veya kendisini içeren bir sekansı içeremez
    if contains_sequence(project, sequence, project.sequence.id) {
        return Err(EditError::InvalidRange);
    }
    let seq = project.sequence_by_id(sequence).ok_or(EditError::Nothing)?;
    let dur = seq.duration();
    if !dur.is_positive() {
        return Err(EditError::InvalidRange);
    }
    let name = seq.name.clone();
    let has_audio = seq.audio_tracks.iter().any(|t| !t.clips.is_empty());
    let link = LinkId::new();
    let mut out = Vec::new();
    for (tid, stream) in
        [(video, MediaStream::Video), (audio.filter(|_| has_audio), MediaStream::Audio)]
    {
        let Some(tid) = tid else { continue };
        let mut c =
            Clip::new(name.clone(), ClipSource::Nested { sequence, stream, angle: None }, at, dur);
        c.link = Some(link);
        let tr = project.sequence.track_mut(tid).ok_or(EditError::TrackNotFound)?;
        if tr.locked {
            return Err(EditError::TrackLocked);
        }
        out.push(c.id);
        clear_range(tr, c.start, c.end(), &[]);
        tr.clips.push(c);
        finish_track(tr);
    }
    if out.len() == 1 {
        if let Some(c) = project.sequence.clip_mut(out[0]) {
            c.link = None;
        }
    }
    if out.is_empty() {
        return Err(EditError::Nothing);
    }
    normalize(project);
    Ok(out)
}

/// Seçili klipleri yeni bir sekansa taşır ve yerlerine tek bir iç içe klip koyar.
pub fn nest_clips(
    project: &mut Project,
    ids: &[ClipId],
    name: impl Into<String>,
) -> EditResult<(SequenceId, Vec<ClipId>)> {
    let ids = project.sequence.expand_links(ids);
    if ids.is_empty() {
        return Err(EditError::Nothing);
    }
    let mut clips: Vec<(TrackKind, usize, Clip)> = Vec::new();
    for k in [TrackKind::Video, TrackKind::Audio] {
        for (i, t) in project.sequence.tracks_of(k).iter().enumerate() {
            for c in t.clips.iter().filter(|c| ids.contains(&c.id)) {
                clips.push((k, i, c.clone()));
            }
        }
    }
    if project.sequence.tracks().any(|t| t.locked && t.clips.iter().any(|c| ids.contains(&c.id))) {
        return Err(EditError::TrackLocked);
    }
    let start = clips.iter().map(|(_, _, c)| c.start).min().ok_or(EditError::Nothing)?;
    let end = clips.iter().map(|(_, _, c)| c.end()).max().ok_or(EditError::Nothing)?;
    let max_v = clips.iter().filter(|(k, _, _)| *k == TrackKind::Video).map(|(_, i, _)| *i).max();
    let max_a = clips.iter().filter(|(k, _, _)| *k == TrackKind::Audio).map(|(_, i, _)| *i).max();
    let mut seq = Sequence::new_default();
    seq.name = name.into();
    seq.video_tracks = (0..=max_v.unwrap_or(0))
        .map(|i| Track::new(TrackKind::Video, format!("V{}", i + 1)))
        .collect();
    seq.audio_tracks = (0..=max_a.unwrap_or(1).max(1))
        .map(|i| Track::new(TrackKind::Audio, format!("A{}", i + 1)))
        .collect();
    // Klipleri taşı (0'dan başlayacak şekilde)
    for (k, i, c) in &clips {
        let mut c = c.clone();
        c.start -= start;
        seq.tracks_of_mut(*k)[*i].clips.push(c);
    }
    // İki ucu da taşınan geçişler
    for (k, list) in [
        (TrackKind::Video, &project.sequence.video_tracks),
        (TrackKind::Audio, &project.sequence.audio_tracks),
    ] {
        for (i, t) in list.iter().enumerate() {
            for tr in &t.transitions {
                if ids.contains(&tr.left) && ids.contains(&tr.right) {
                    if let Some(dst) = seq.tracks_of_mut(k).get_mut(i) {
                        dst.transitions.push(tr.clone());
                    }
                }
            }
        }
    }
    for t in seq.tracks_mut() {
        finish_track(t);
    }
    let seq_id = seq.id;
    let lowest_v =
        clips.iter().filter(|(k, _, _)| *k == TrackKind::Video).map(|(_, i, _)| *i).min();
    let lowest_a =
        clips.iter().filter(|(k, _, _)| *k == TrackKind::Audio).map(|(_, i, _)| *i).min();
    // Ana sekanstan kaldır
    for t in project.sequence.tracks_mut() {
        t.clips.retain(|c| !ids.contains(&c.id));
        finish_track(t);
    }
    project.sequences.push(seq);
    let vt = lowest_v.and_then(|i| project.sequence.video_tracks.get(i)).map(|t| t.id);
    let at = lowest_a.and_then(|i| project.sequence.audio_tracks.get(i)).map(|t| t.id);
    let mut out = Vec::new();
    let link = LinkId::new();
    let dur = end - start;
    for (tid, stream) in [(vt, MediaStream::Video), (at, MediaStream::Audio)] {
        let Some(tid) = tid else { continue };
        let name = project.sequence_by_id(seq_id).map(|s| s.name.clone()).unwrap_or_default();
        let mut c = Clip::new(
            name,
            ClipSource::Nested { sequence: seq_id, stream, angle: None },
            start,
            dur,
        );
        c.link = Some(link);
        if let Some(tr) = project.sequence.track_mut(tid) {
            out.push(c.id);
            tr.clips.push(c);
            finish_track(tr);
        }
    }
    if out.len() == 1 {
        if let Some(c) = project.sequence.clip_mut(out[0]) {
            c.link = None;
        }
    }
    normalize(project);
    Ok((seq_id, out))
}

/// Çoklu kamera: her açı ayrı video track'inde, `offsets` ile senkronlanmış bir sekans
/// oluşturur ve etkin sekansa açı 0 seçili iç içe klip olarak ekler. Ses ilk açıdan alınır.
pub fn create_multicam(
    project: &mut Project,
    angles: &[(AssetId, Time)],
    name: impl Into<String>,
    video: TrackId,
    audio: Option<TrackId>,
    at: Time,
) -> EditResult<(SequenceId, Vec<ClipId>)> {
    if angles.len() < 2 {
        return Err(EditError::Nothing);
    }
    let min_off = angles.iter().map(|(_, o)| *o).min().unwrap_or(Time::ZERO);
    let mut seq = Sequence::new_default();
    seq.name = name.into();
    seq.video_tracks =
        (0..angles.len()).map(|i| Track::new(TrackKind::Video, format!("Açı {}", i + 1))).collect();
    for (i, (asset_id, off)) in angles.iter().enumerate() {
        let asset = project.asset(*asset_id).ok_or(EditError::AssetNotFound)?.clone();
        let start = *off - min_off;
        let dur = asset.default_clip_duration();
        if asset.has_video() {
            let c = Clip::new(
                asset.name.clone(),
                ClipSource::Media { asset: *asset_id, stream: MediaStream::Video },
                start,
                dur,
            );
            seq.video_tracks[i].clips.push(c);
        }
        if i == 0 && asset.has_audio() {
            let c = Clip::new(
                asset.name.clone(),
                ClipSource::Media { asset: *asset_id, stream: MediaStream::Audio },
                start,
                dur,
            );
            seq.audio_tracks[0].clips.push(c);
        }
    }
    let seq_id = seq.id;
    let dur = seq.duration();
    project.sequences.push(seq);
    let link = LinkId::new();
    let mut out = Vec::new();
    for (tid, stream, angle) in
        [(Some(video), MediaStream::Video, Some(0)), (audio, MediaStream::Audio, None)]
    {
        let Some(tid) = tid else { continue };
        let mut c =
            Clip::new("Multicam", ClipSource::Nested { sequence: seq_id, stream, angle }, at, dur);
        c.link = Some(link);
        let tr = project.sequence.track_mut(tid).ok_or(EditError::TrackNotFound)?;
        out.push(c.id);
        clear_range(tr, c.start, c.end(), &[]);
        tr.clips.push(c);
        finish_track(tr);
    }
    normalize(project);
    Ok((seq_id, out))
}

/// Multicam klibinde `t` anından itibaren açıyı değiştirir (klip yalnızca görüntüde bölünür).
pub fn switch_angle(
    project: &mut Project,
    id: ClipId,
    t: Time,
    angle: usize,
) -> EditResult<ClipId> {
    let tid = project.sequence.track_id_of_clip(id).ok_or(EditError::ClipNotFound)?;
    let clip = project.sequence.clip(id).ok_or(EditError::ClipNotFound)?.clone();
    let ClipSource::Nested { sequence, stream: MediaStream::Video, angle: Some(_) } = clip.source
    else {
        return Err(EditError::Nothing);
    };
    let n = project.sequence_by_id(sequence).map(|s| s.video_tracks.len()).unwrap_or(0);
    if angle >= n {
        return Err(EditError::InvalidRange);
    }
    let set = |c: &mut Clip| {
        if let ClipSource::Nested { angle: a, .. } = &mut c.source {
            *a = Some(angle);
        }
    };
    let tr = project.sequence.track_mut(tid).ok_or(EditError::TrackNotFound)?;
    if tr.locked {
        return Err(EditError::TrackLocked);
    }
    let idx = tr.clip_index(id).ok_or(EditError::ClipNotFound)?;
    // Başa çok yakınsa tüm klibin açısını değiştir
    if (t - clip.start).abs() < Time::from_millis(40) {
        set(&mut tr.clips[idx]);
        return Ok(id);
    }
    let Some(mut right) = split_clip_value(&mut tr.clips[idx], t) else {
        return Err(EditError::InvalidRange);
    };
    right.link = None;
    right.fade_in = Time::ZERO;
    set(&mut right);
    let rid = right.id;
    tr.clips.push(right);
    finish_track(tr);
    normalize(project);
    Ok(rid)
}

/// Ses dalga formlarından açılar arası zaman farkını bulur (çapraz korelasyon).
/// `envelopes`: her açı için sabit hızda örneklenmiş genlik zarfı (ör. 100 Hz). Dönüş: açı başına
/// saniye cinsinden kayma (ilk açıya göre).
pub fn sync_offsets(envelopes: &[Vec<f32>], rate: f64, max_shift_secs: f64) -> Vec<f64> {
    let Some(reference) = envelopes.first() else { return Vec::new() };
    let max_shift = (max_shift_secs * rate) as i64;
    let norm = |v: &[f32]| -> Vec<f32> {
        let mean = v.iter().sum::<f32>() / v.len().max(1) as f32;
        v.iter().map(|x| x - mean).collect()
    };
    let r = norm(reference);
    envelopes
        .iter()
        .enumerate()
        .map(|(i, e)| {
            if i == 0 {
                return 0.0;
            }
            let x = norm(e);
            let mut best = (f32::MIN, 0i64);
            for shift in -max_shift..=max_shift {
                let mut sum = 0.0f32;
                let mut n = 0usize;
                for (k, rv) in r.iter().enumerate() {
                    let j = k as i64 - shift;
                    if j >= 0 && (j as usize) < x.len() {
                        sum += rv * x[j as usize];
                        n += 1;
                    }
                }
                if n > 10 {
                    let score = sum / n as f32;
                    if score > best.0 {
                        best = (score, shift);
                    }
                }
            }
            best.1 as f64 / rate
        })
        .collect()
}

/// İç içe sekans isimleri için benzersiz ad üretir.
pub fn unique_sequence_name(project: &Project, base: &str) -> String {
    let names: HashMap<String, ()> =
        project.all_sequences().map(|s| (s.name.clone(), ())).collect();
    if !names.contains_key(base) {
        return base.to_string();
    }
    (2..)
        .map(|i| format!("{base} {i}"))
        .find(|n| !names.contains_key(n))
        .unwrap_or_else(|| base.to_string())
}
