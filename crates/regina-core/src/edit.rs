//! Düzenleme işlemleri.
//!
//! Tüm işlemler [`Project`] üzerinde çalışır ve işlem sonunda modelin değişmezlerini
//! (sıralı, çakışmasız klipler; geçerli geçişler) korur. Çakışmalarda varsayılan davranış
//! **üzerine yazma**dır: yeni yerleştirilen klip, altında kalan klipleri kırpar/böler.

use crate::anim::Animatable;
use crate::id::*;
use crate::model::*;
use crate::time::Time;
use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EditError {
    #[error("klip bulunamadı")]
    ClipNotFound,
    #[error("track bulunamadı")]
    TrackNotFound,
    #[error("track kilitli")]
    TrackLocked,
    #[error("medya bulunamadı")]
    AssetNotFound,
    #[error("geçersiz aralık")]
    InvalidRange,
    #[error("klipler bitişik değil")]
    NotAdjacent,
    #[error("klip bu track türüne uygun değil")]
    WrongTrackKind,
    #[error("son track silinemez")]
    LastTrack,
    #[error("işlem uygulanacak bir şey yok")]
    Nothing,
}

pub type EditResult<T = ()> = Result<T, EditError>;

/// Kırpma kenarı.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

/// En kısa klip süresi.
pub const MIN_CLIP_DURATION: Time = Time(crate::time::TICKS_PER_SECOND / 100);

// ---------------------------------------------------------------------------
// Klip içi yardımcılar
// ---------------------------------------------------------------------------

/// Klibin tüm keyframe'lerini kaydırır.
pub fn shift_clip_keys(clip: &mut Clip, delta: Time) {
    for (_, a) in crate::keys::anims_mut(clip) {
        match a {
            crate::keys::AnimMut::F(a) => a.shift(delta),
            crate::keys::AnimMut::V2(a) => a.shift(delta),
        }
    }
}

/// Klibin timeline başından `amount` kadar keser (başlangıç ileri gider).
pub(crate) fn cut_head(clip: &mut Clip, amount: Time) {
    let amount = amount.clamp_to(Time::ZERO, clip.duration);
    if !clip.is_freeze() && !clip.reverse {
        clip.source_in += clip.source_offset(amount);
    }
    clip.start += amount;
    clip.duration -= amount;
    shift_clip_keys(clip, -amount);
}

/// Klibin timeline sonundan `amount` kadar keser.
pub(crate) fn cut_tail(clip: &mut Clip, amount: Time) {
    let amount = amount.clamp_to(Time::ZERO, clip.duration);
    if !clip.is_freeze() && clip.reverse {
        let removed =
            clip.source_offset(clip.duration) - clip.source_offset(clip.duration - amount);
        clip.source_in += removed;
    }
    clip.duration -= amount;
}

/// Klibi timeline zamanı `t`'de böler. Sol parça yerinde kalır; sağ parça döndürülür.
pub(crate) fn split_clip_value(clip: &mut Clip, t: Time) -> Option<Clip> {
    if t <= clip.start || t >= clip.end() {
        return None;
    }
    let mut right = clip.clone();
    right.id = ClipId::new();
    let left_len = t - clip.start;
    cut_head(&mut right, left_len);
    cut_tail(clip, clip.end() - t);
    // Solmalar parçalara bölünür.
    right.fade_in = Time::ZERO;
    clip.fade_out = Time::ZERO;
    // Animasyonlar: giriş solda, çıkış sağda kalır.
    right.anim_in = None;
    clip.anim_out = None;
    Some(right)
}

/// Track'te `[start, end)` aralığını boşaltır; kısmen çakışan klipleri kırpar veya böler.
pub fn clear_range(track: &mut Track, start: Time, end: Time, keep: &[ClipId]) {
    if end <= start {
        return;
    }
    let mut extra: Vec<Clip> = Vec::new();
    track.clips.retain_mut(|c| {
        if keep.contains(&c.id) || c.end() <= start || c.start >= end {
            return true;
        }
        if c.start >= start && c.end() <= end {
            return false; // tamamen kapsanıyor
        }
        if c.start < start && c.end() > end {
            // ortadan delinecek: böl
            if let Some(mut right) = split_clip_value(c, start) {
                let cut = end - right.start;
                cut_head(&mut right, cut);
                if right.duration > Time::ZERO {
                    extra.push(right);
                }
            }
            return true;
        }
        if c.start < start {
            let amount = c.end() - start;
            cut_tail(c, amount);
        } else {
            let amount = end - c.start;
            cut_head(c, amount);
        }
        c.duration > Time::ZERO
    });
    track.clips.extend(extra);
    track.sort();
}

/// Geçersiz geçişleri temizler, süreleri sınırlar.
pub fn cleanup_transitions(track: &mut Track) {
    let clips: HashMap<ClipId, (Time, Time)> =
        track.clips.iter().map(|c| (c.id, (c.start, c.duration))).collect();
    track.transitions.retain_mut(|tr| {
        let (Some(l), Some(r)) = (clips.get(&tr.left), clips.get(&tr.right)) else {
            return false;
        };
        let left_end = l.0 + l.1;
        if left_end != r.0 {
            return false;
        }
        let max = l.1.min(r.1);
        if tr.duration > max {
            tr.duration = max;
        }
        tr.duration > Time::ZERO
    });
}

pub(crate) fn finish_track(track: &mut Track) {
    track.clips.retain(|c| c.duration > Time::ZERO);
    track.sort();
    cleanup_transitions(track);
}

/// Tüm track'leri temizler ve (açıksa) mıknatıslı ana track'i sıkıştırır.
pub fn normalize(project: &mut Project) {
    fit_ramps_to_source(project);
    for t in project.sequence.tracks_mut() {
        finish_track(t);
    }
    if project.sequence.magnetic_main_track {
        compact_main_track(project);
    }
    // Hiç klibi kalmayan bağlantıları temizle
    let mut counts: HashMap<LinkId, usize> = HashMap::new();
    for c in project.sequence.all_clips() {
        if let Some(l) = c.link {
            *counts.entry(l).or_default() += 1;
        }
    }
    for t in project.sequence.tracks_mut() {
        for c in &mut t.clips {
            if let Some(l) = c.link {
                if counts.get(&l).copied().unwrap_or(0) < 2 {
                    c.link = None;
                }
            }
        }
    }
}

/// Hız rampası kaynağın dışına taşarsa klibi kaynağın sonuna sığacak şekilde kısaltır.
fn fit_ramps_to_source(project: &mut Project) {
    let limits: Vec<(ClipId, Time)> = project
        .sequence
        .all_clips()
        .filter(|c| c.speed_ramp.is_some())
        .filter_map(|c| c.max_source_duration(project).map(|m| (c.id, m)))
        .collect();
    for (id, max) in limits {
        let Some(c) = project.sequence.clip_mut(id) else { continue };
        if c.source_out() <= max {
            continue;
        }
        let avail = max - c.source_in;
        if !avail.is_positive() {
            c.duration = MIN_CLIP_DURATION;
            continue;
        }
        // En uzun süreyi ikiye bölme ile bul: source_offset(d) <= avail
        let (mut lo, mut hi) = (Time(1), c.duration);
        for _ in 0..48 {
            let mid = Time((lo.0 + hi.0) / 2);
            if c.source_offset(mid) <= avail {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        c.duration = lo;
    }
}

/// CapCut tarzı: V1'deki klipleri boşluksuz olarak 0'dan başlayacak şekilde dizer.
/// Bağlı klipler (ör. ses) aynı miktarda kaydırılır.
pub fn compact_main_track(project: &mut Project) {
    let seq = &mut project.sequence;
    let Some(main) = seq.video_tracks.first_mut() else { return };
    let mut cursor = Time::ZERO;
    let mut shifts: HashMap<LinkId, Time> = HashMap::new();
    for c in &mut main.clips {
        let delta = cursor - c.start;
        if !delta.is_zero() {
            c.start = cursor;
            if let Some(l) = c.link {
                shifts.insert(l, delta);
            }
        }
        cursor = c.end();
    }
    if shifts.is_empty() {
        return;
    }
    let main_id = main.id;
    for t in seq.tracks_mut() {
        if t.id == main_id {
            continue;
        }
        let mut moved = false;
        for c in &mut t.clips {
            if let Some(d) = c.link.and_then(|l| shifts.get(&l)) {
                c.start = (c.start + *d).max(Time::ZERO);
                moved = true;
            }
        }
        if moved {
            t.sort();
            // Kaydırma sonrası çakışma oluştuysa sonradan gelenleri it.
            resolve_overlaps_by_pushing(t);
            cleanup_transitions(t);
        }
    }
}

/// Çakışan klipleri sağa iterek çözer (yalnızca otomatik düzenlemeler için).
fn resolve_overlaps_by_pushing(track: &mut Track) {
    let mut cursor = Time(i64::MIN);
    for c in &mut track.clips {
        if c.start < cursor {
            c.start = cursor;
        }
        cursor = c.end();
    }
}

fn check_track_unlocked(project: &Project, track: TrackId) -> EditResult {
    let t = project.sequence.track(track).ok_or(EditError::TrackNotFound)?;
    if t.locked { Err(EditError::TrackLocked) } else { Ok(()) }
}

fn clip_fits_track(clip: &Clip, kind: TrackKind) -> bool {
    match kind {
        TrackKind::Audio => clip.is_audio(),
        TrackKind::Video => clip.is_visual(),
    }
}

// ---------------------------------------------------------------------------
// Ekleme
// ---------------------------------------------------------------------------

/// Bir klibi track'e ekler (üzerine yazma).
pub fn insert_clip(project: &mut Project, track: TrackId, clip: Clip) -> EditResult<ClipId> {
    check_track_unlocked(project, track)?;
    if clip.duration <= Time::ZERO {
        return Err(EditError::InvalidRange);
    }
    let t = project.sequence.track_mut(track).ok_or(EditError::TrackNotFound)?;
    if !clip_fits_track(&clip, t.kind) {
        return Err(EditError::WrongTrackKind);
    }
    let id = clip.id;
    clear_range(t, clip.start, clip.end(), &[]);
    t.clips.push(clip);
    finish_track(t);
    normalize(project);
    Ok(id)
}

/// Medya varlığını timeline'a ekler: video ve ses akışları bağlı iki klip olarak.
pub fn add_media(
    project: &mut Project,
    asset_id: AssetId,
    video_track: Option<TrackId>,
    audio_track: Option<TrackId>,
    start: Time,
) -> EditResult<Vec<ClipId>> {
    let asset = project.asset(asset_id).ok_or(EditError::AssetNotFound)?.clone();
    let duration = asset.default_clip_duration();
    let link = LinkId::new();
    let mut clips: Vec<(TrackId, Clip)> = Vec::new();

    let want_video = matches!(asset.kind, MediaKind::Video | MediaKind::Image) && asset.has_video();
    if let (true, Some(vt)) = (want_video, video_track) {
        check_track_unlocked(project, vt)?;
        let mut c = Clip::new(
            asset.name.clone(),
            ClipSource::Media { asset: asset_id, stream: MediaStream::Video },
            start,
            duration,
        );
        // Çözünürlüğü projeden farklı dikey videolar gibi durumlar için varsayılan: sığdır
        c.fit = FitMode::Fit;
        clips.push((vt, c));
    }
    if let (true, Some(at)) = (asset.has_audio(), audio_track) {
        check_track_unlocked(project, at)?;
        let c = Clip::new(
            asset.name.clone(),
            ClipSource::Media { asset: asset_id, stream: MediaStream::Audio },
            start,
            duration,
        );
        clips.push((at, c));
    }
    if clips.is_empty() {
        return Err(EditError::Nothing);
    }
    if clips.len() > 1 {
        for (_, c) in &mut clips {
            c.link = Some(link);
        }
    }
    let mut ids = Vec::new();
    for (track, clip) in clips {
        let t = project.sequence.track_mut(track).ok_or(EditError::TrackNotFound)?;
        if !clip_fits_track(&clip, t.kind) {
            return Err(EditError::WrongTrackKind);
        }
        ids.push(clip.id);
        clear_range(t, clip.start, clip.end(), &[]);
        t.clips.push(clip);
        finish_track(t);
    }
    normalize(project);
    Ok(ids)
}

/// Medyayı track'in sonuna ekler (CapCut'taki "+" düğmesi gibi).
pub fn append_media(project: &mut Project, asset_id: AssetId) -> EditResult<Vec<ClipId>> {
    let asset = project.asset(asset_id).ok_or(EditError::AssetNotFound)?;
    let is_audio_only = asset.kind == MediaKind::Audio;
    let vt = project.sequence.video_tracks.first().map(|t| t.id);
    let at_index = if is_audio_only { 1.min(project.sequence.audio_tracks.len() - 1) } else { 0 };
    let at = project.sequence.audio_tracks.get(at_index).map(|t| t.id);
    let start = if is_audio_only {
        at.and_then(|id| project.sequence.track(id)).map(|t| t.end()).unwrap_or(Time::ZERO)
    } else {
        vt.and_then(|id| project.sequence.track(id)).map(|t| t.end()).unwrap_or(Time::ZERO)
    };
    add_media(project, asset_id, vt, at, start)
}

// ---------------------------------------------------------------------------
// Taşıma
// ---------------------------------------------------------------------------

/// Klipleri (bağlılarıyla birlikte) zamanda ve track'ler arasında taşır.
///
/// `track_shift`: belirtilen türdeki kliplerin kaç track yukarı/aşağı (indeks olarak)
/// taşınacağı. Video için +1 = bir üst track, ses için +1 = bir alt track.
pub fn move_clips(
    project: &mut Project,
    ids: &[ClipId],
    delta: Time,
    track_shift: Option<(TrackKind, i32)>,
) -> EditResult {
    let ids = project.sequence.expand_links(ids);
    if ids.is_empty() {
        return Err(EditError::Nothing);
    }
    // En erken klibin 0'ın altına düşmemesi için delta'yı sınırla.
    let min_start = ids
        .iter()
        .filter_map(|id| project.sequence.clip(*id))
        .map(|c| c.start)
        .min()
        .ok_or(EditError::ClipNotFound)?;
    let delta = delta.max(-min_start);

    // Kaynak track'ler kilitli olmamalı.
    for id in &ids {
        let tid = project.sequence.track_id_of_clip(*id).ok_or(EditError::ClipNotFound)?;
        check_track_unlocked(project, tid)?;
    }

    // Klipleri çıkar, hedeflerini hesapla.
    let mut moving: Vec<(TrackKind, usize, Clip)> = Vec::new();
    for kind in [TrackKind::Video, TrackKind::Audio] {
        let n = project.sequence.tracks_of(kind).len();
        for ti in 0..n {
            let track = &mut project.sequence.tracks_of_mut(kind)[ti];
            let mut i = 0;
            while i < track.clips.len() {
                if ids.contains(&track.clips[i].id) {
                    let mut c = track.clips.remove(i);
                    c.start += delta;
                    let shift = match track_shift {
                        Some((k, s)) if k == kind => s,
                        _ => 0,
                    };
                    let target = (ti as i32 + shift).clamp(0, n as i32 - 1) as usize;
                    moving.push((kind, target, c));
                } else {
                    i += 1;
                }
            }
        }
    }
    // Hedef track kilitliyse kaynakta bırak (taşımayı iptal etmek yerine).
    for (kind, target, clip) in moving {
        let track = &mut project.sequence.tracks_of_mut(kind)[target];
        if track.locked {
            // Kilitli hedef: klibi geri koyamıyoruz çünkü kaynak bilgisi kayboldu;
            // bu durumda en yakın kilitsiz track'i ara.
            let kind_tracks = project.sequence.tracks_of_mut(kind);
            if let Some(t) = kind_tracks.iter_mut().find(|t| !t.locked) {
                clear_range(t, clip.start, clip.end(), &[]);
                t.clips.push(clip);
                t.sort();
            }
            continue;
        }
        clear_range(track, clip.start, clip.end(), &[]);
        track.clips.push(clip);
        track.sort();
    }
    normalize(project);
    Ok(())
}

/// CapCut tarzı mıknatıslı ana track'te klipleri yeniden sıralar: taşınan klipler
/// `drop_time`'a en yakın sıraya yerleşir, track boşluksuz kalır, bağlı klipler de kayar.
pub fn reorder_main_track(project: &mut Project, ids: &[ClipId], drop_time: Time) -> EditResult {
    let seq = &mut project.sequence;
    let Some(main) = seq.video_tracks.first_mut() else { return Err(EditError::TrackNotFound) };
    if main.locked {
        return Err(EditError::TrackLocked);
    }
    let old_starts: HashMap<ClipId, Time> = main.clips.iter().map(|c| (c.id, c.start)).collect();
    let (moving, rest): (Vec<Clip>, Vec<Clip>) =
        main.clips.drain(..).partition(|c| ids.contains(&c.id));
    if moving.is_empty() {
        main.clips = rest;
        return Err(EditError::Nothing);
    }
    let idx = rest.iter().filter(|c| c.start + c.duration / 2 < drop_time).count();
    let mut order: Vec<Clip> = Vec::with_capacity(rest.len() + moving.len());
    let mut rest_iter = rest.into_iter();
    order.extend(rest_iter.by_ref().take(idx));
    order.extend(moving);
    order.extend(rest_iter);
    let mut cursor = Time::ZERO;
    let mut shifts: HashMap<LinkId, Time> = HashMap::new();
    for c in &mut order {
        let old = old_starts.get(&c.id).copied().unwrap_or(c.start);
        c.start = cursor;
        if let Some(l) = c.link {
            shifts.insert(l, cursor - old);
        }
        cursor = c.end();
    }
    main.clips = order;
    let main_id = main.id;
    for t in seq.tracks_mut() {
        if t.id == main_id {
            continue;
        }
        let mut moved = false;
        for c in &mut t.clips {
            if let Some(d) = c.link.and_then(|l| shifts.get(&l)) {
                c.start = (c.start + *d).max(Time::ZERO);
                moved = true;
            }
        }
        if moved {
            t.sort();
            resolve_overlaps_by_pushing(t);
        }
    }
    normalize(project);
    Ok(())
}

/// Klibi belirli bir başlangıç zamanına taşır (bağlılar aynı miktarda kayar).
pub fn move_clip_to(project: &mut Project, id: ClipId, new_start: Time) -> EditResult {
    let clip = project.sequence.clip(id).ok_or(EditError::ClipNotFound)?;
    let delta = new_start - clip.start;
    move_clips(project, &[id], delta, None)
}

// ---------------------------------------------------------------------------
// Kırpma
// ---------------------------------------------------------------------------

/// Bir kenarın gidebileceği sınırlar (min, max) — komşular ve kaynak süresi dikkate alınır.
pub fn trim_limits(project: &Project, id: ClipId, edge: Edge) -> EditResult<(Time, Time)> {
    let seq = &project.sequence;
    let track = seq.track_of_clip(id).ok_or(EditError::ClipNotFound)?;
    let clip = track.clip(id).ok_or(EditError::ClipNotFound)?;
    let (prev, next) = track.neighbors(id);
    let source_max = clip.max_source_duration(project);
    let speed = match edge {
        Edge::Start => clip.speed_at(Time::ZERO),
        Edge::End => clip.speed_at(clip.duration),
    }
    .max(1e-6);
    match edge {
        Edge::Start => {
            let mut lo = prev.map(|p| p.end()).unwrap_or(Time::ZERO);
            if let (false, Some(max)) = (clip.is_freeze(), source_max) {
                // Başı geri çekerken kullanılabilir kaynak
                let avail = if clip.reverse { max - clip.source_out() } else { clip.source_in };
                let avail_timeline = avail.mul_f64(1.0 / speed);
                lo = lo.max(clip.start - avail_timeline);
            }
            let hi = clip.end() - MIN_CLIP_DURATION;
            Ok((lo.min(clip.start), hi.max(clip.start.min(hi))))
        }
        Edge::End => {
            let lo = clip.start + MIN_CLIP_DURATION;
            let mut hi = next.map(|n| n.start).unwrap_or(Time::MAX);
            if let (false, Some(max)) = (clip.is_freeze(), source_max) {
                let avail = if clip.reverse { clip.source_in } else { max - clip.source_out() };
                let avail_timeline = avail.mul_f64(1.0 / speed);
                hi = hi.min(clip.end() + avail_timeline);
            }
            Ok((lo.min(clip.end()), hi.max(clip.end())))
        }
    }
}

/// Klibin bir kenarını kırpar/uzatır. Aynı kenarı paylaşan bağlı klipler de kırpılır.
/// `ripple` açıksa track'teki sonraki klipler süre farkı kadar kaydırılır.
pub fn trim_clip(
    project: &mut Project,
    id: ClipId,
    edge: Edge,
    new_time: Time,
    ripple: bool,
) -> EditResult {
    trim_clip_ex(project, id, edge, new_time, ripple, true)
}

/// [`trim_clip`]; `linked = false` ise yalnızca bu klip kırpılır (J / L kesim: bağlı sesin
/// veya görüntünün kenarı yerinde kalır).
pub fn trim_clip_ex(
    project: &mut Project,
    id: ClipId,
    edge: Edge,
    new_time: Time,
    ripple: bool,
    linked: bool,
) -> EditResult {
    let tid = project.sequence.track_id_of_clip(id).ok_or(EditError::ClipNotFound)?;
    check_track_unlocked(project, tid)?;
    let clip = project.sequence.clip(id).ok_or(EditError::ClipNotFound)?.clone();
    let edge_time = match edge {
        Edge::Start => clip.start,
        Edge::End => clip.end(),
    };
    // Bağlı klipler: aynı kenarı paylaşanlar birlikte kırpılır.
    let mut targets = vec![id];
    let partners = if linked { project.sequence.linked_clips(id) } else { Vec::new() };
    for other in partners {
        if other == id {
            continue;
        }
        if let Some(o) = project.sequence.clip(other) {
            let oe = match edge {
                Edge::Start => o.start,
                Edge::End => o.end(),
            };
            if oe == edge_time {
                targets.push(other);
            }
        }
    }
    // Ortak sınırları hesapla.
    let mut lo = Time(i64::MIN);
    let mut hi = Time::MAX;
    for t in &targets {
        let (l, h) = if ripple && edge == Edge::End {
            // Ripple'da sağ komşu engel değildir.
            let (l, _) = trim_limits(project, *t, edge)?;
            let c = project.sequence.clip(*t).ok_or(EditError::ClipNotFound)?;
            let h = match (c.is_freeze(), c.max_source_duration(project)) {
                (false, Some(max)) => {
                    let avail = if c.reverse { c.source_in } else { max - c.source_out() };
                    c.end() + avail.mul_f64(1.0 / c.speed_at(c.duration).max(1e-6))
                }
                _ => Time::MAX,
            };
            (l, h)
        } else {
            trim_limits(project, *t, edge)?
        };
        lo = lo.max(l);
        hi = hi.min(h);
    }
    let new_time = new_time.clamp_to(lo, hi);
    let delta = new_time - edge_time;
    if delta.is_zero() {
        return Ok(());
    }
    for t in &targets {
        let track_id = project.sequence.track_id_of_clip(*t).ok_or(EditError::ClipNotFound)?;
        let track = project.sequence.track_mut(track_id).ok_or(EditError::TrackNotFound)?;
        let old_end = track.clip(*t).map(|c| c.end()).unwrap_or_default();
        let Some(c) = track.clips.iter_mut().find(|c| c.id == *t) else { continue };
        match edge {
            Edge::Start => {
                if delta.is_positive() {
                    cut_head(c, delta);
                } else {
                    // Başı geri uzat
                    let amount = -delta;
                    if !c.is_freeze() && !c.reverse {
                        let sp = c.speed_at(Time::ZERO);
                        c.source_in = (c.source_in - amount.mul_f64(sp)).max(Time::ZERO);
                    }
                    c.start -= amount;
                    c.duration += amount;
                    shift_clip_keys(c, amount);
                }
            }
            Edge::End => {
                if delta.is_negative() {
                    cut_tail(c, -delta);
                } else {
                    if !c.is_freeze() && c.reverse {
                        let sp = c.speed_at(c.duration);
                        c.source_in = (c.source_in - delta.mul_f64(sp)).max(Time::ZERO);
                    }
                    c.duration += delta;
                }
            }
        }
        if ripple && edge == Edge::End {
            for other in &mut track.clips {
                if other.id != *t && other.start >= old_end {
                    other.start += delta;
                }
            }
        }
        finish_track(track);
    }
    normalize(project);
    Ok(())
}

// ---------------------------------------------------------------------------
// Bölme
// ---------------------------------------------------------------------------

/// Klipleri `t` anında böler. `ids` boşsa `t`'deki tüm (kilitsiz) klipler bölünür.
/// Sağ parçaların kimliklerini döndürür.
pub fn split_at(project: &mut Project, ids: &[ClipId], t: Time) -> EditResult<Vec<ClipId>> {
    let targets: Vec<ClipId> = if ids.is_empty() {
        project
            .sequence
            .tracks()
            .filter(|tr| !tr.locked)
            .filter_map(|tr| tr.clip_at(t))
            .filter(|c| c.start < t)
            .map(|c| c.id)
            .collect()
    } else {
        project
            .sequence
            .expand_links(ids)
            .into_iter()
            .filter(|id| project.sequence.clip(*id).is_some_and(|c| c.start < t && c.end() > t))
            .collect()
    };
    if targets.is_empty() {
        return Err(EditError::Nothing);
    }
    let mut new_links: HashMap<LinkId, LinkId> = HashMap::new();
    let mut created = Vec::new();
    for tr in project.sequence.tracks_mut() {
        if tr.locked {
            continue;
        }
        let mut extra = Vec::new();
        for c in &mut tr.clips {
            if !targets.contains(&c.id) {
                continue;
            }
            if let Some(mut right) = split_clip_value(c, t) {
                if let Some(l) = c.link {
                    right.link = Some(*new_links.entry(l).or_default());
                }
                created.push(right.id);
                extra.push(right);
            }
        }
        if !extra.is_empty() {
            // Bölünen klibin sağındaki geçiş artık sağ parçaya ait.
            for right in &extra {
                let left_id = tr
                    .clips
                    .iter()
                    .find(|c| c.end() == right.start && targets.contains(&c.id))
                    .map(|c| c.id);
                if let Some(left_id) = left_id {
                    for trn in &mut tr.transitions {
                        if trn.left == left_id {
                            trn.left = right.id;
                        }
                    }
                }
            }
            tr.clips.extend(extra);
            finish_track(tr);
        }
    }
    normalize(project);
    Ok(created)
}

// ---------------------------------------------------------------------------
// Silme
// ---------------------------------------------------------------------------

/// Klipleri siler. `ripple` açıksa silinen her klibin bıraktığı boşluk kapatılır.
pub fn delete_clips(project: &mut Project, ids: &[ClipId], ripple: bool) -> EditResult {
    let ids = project.sequence.expand_links(ids);
    if ids.is_empty() {
        return Err(EditError::Nothing);
    }
    let mut all_removed: Vec<(Time, Time)> = Vec::new();
    let mut touched: Vec<TrackId> = Vec::new();
    for tr in project.sequence.tracks_mut() {
        if tr.locked {
            continue;
        }
        let mut removed: Vec<(Time, Time)> = tr
            .clips
            .iter()
            .filter(|c| ids.contains(&c.id))
            .map(|c| (c.start, c.duration))
            .collect();
        if removed.is_empty() {
            continue;
        }
        tr.clips.retain(|c| !ids.contains(&c.id));
        touched.push(tr.id);
        all_removed.extend(removed.iter().copied());
        if ripple {
            removed.sort_by_key(|r| std::cmp::Reverse(r.0));
            for (start, dur) in removed {
                for c in &mut tr.clips {
                    if c.start >= start {
                        c.start -= dur;
                    }
                }
            }
        }
        finish_track(tr);
    }
    if ripple {
        crate::pro::ripple_sync_tracks(project, &all_removed, &touched);
    }
    normalize(project);
    Ok(())
}

/// `t` anındaki boşluğu kapatır (track'teki sonraki klipleri sola kaydırır).
pub fn close_gap_at(project: &mut Project, track: TrackId, t: Time) -> EditResult {
    check_track_unlocked(project, track)?;
    let tr = project.sequence.track_mut(track).ok_or(EditError::TrackNotFound)?;
    if tr.clip_at(t).is_some() {
        return Err(EditError::Nothing);
    }
    let gap_start =
        tr.clips.iter().filter(|c| c.end() <= t).map(|c| c.end()).max().unwrap_or(Time::ZERO);
    let Some(gap_end) = tr.clips.iter().filter(|c| c.start > t).map(|c| c.start).min() else {
        return Err(EditError::Nothing);
    };
    let len = gap_end - gap_start;
    for c in &mut tr.clips {
        if c.start >= gap_end {
            c.start -= len;
        }
    }
    finish_track(tr);
    normalize(project);
    Ok(())
}

/// Track'teki tüm boşlukları kapatır.
pub fn close_all_gaps(project: &mut Project, track: TrackId) -> EditResult {
    check_track_unlocked(project, track)?;
    let tr = project.sequence.track_mut(track).ok_or(EditError::TrackNotFound)?;
    let mut cursor = Time::ZERO;
    for c in &mut tr.clips {
        c.start = cursor;
        cursor = c.end();
    }
    finish_track(tr);
    normalize(project);
    Ok(())
}

// ---------------------------------------------------------------------------
// Bağlantılar, çoğaltma, yapıştırma
// ---------------------------------------------------------------------------

pub fn unlink(project: &mut Project, ids: &[ClipId]) -> EditResult {
    let ids = project.sequence.expand_links(ids);
    for id in ids {
        if let Some(c) = project.sequence.clip_mut(id) {
            c.link = None;
        }
    }
    Ok(())
}

pub fn link(project: &mut Project, ids: &[ClipId]) -> EditResult {
    if ids.len() < 2 {
        return Err(EditError::Nothing);
    }
    let l = LinkId::new();
    for id in ids {
        if let Some(c) = project.sequence.clip_mut(*id) {
            c.link = Some(l);
        }
    }
    Ok(())
}

/// Panoya kopyalanan klip: track türü ve indeksiyle birlikte.
#[derive(Clone, Debug)]
pub struct ClipboardItem {
    pub kind: TrackKind,
    pub track_index: usize,
    pub clip: Clip,
}

/// Seçili klipleri panoya kopyalanacak biçime çevirir.
pub fn copy_clips(project: &Project, ids: &[ClipId]) -> Vec<ClipboardItem> {
    let ids = project.sequence.expand_links(ids);
    let mut out = Vec::new();
    for kind in [TrackKind::Video, TrackKind::Audio] {
        for (i, tr) in project.sequence.tracks_of(kind).iter().enumerate() {
            for c in tr.clips.iter().filter(|c| ids.contains(&c.id)) {
                out.push(ClipboardItem { kind, track_index: i, clip: c.clone() });
            }
        }
    }
    out
}

/// Pano içeriğini `at` zamanına yapıştırır (en erken klip `at`'e gelir).
pub fn paste_clips(
    project: &mut Project,
    items: &[ClipboardItem],
    at: Time,
) -> EditResult<Vec<ClipId>> {
    let Some(earliest) = items.iter().map(|i| i.clip.start).min() else {
        return Err(EditError::Nothing);
    };
    let mut links: HashMap<LinkId, LinkId> = HashMap::new();
    let mut groups: HashMap<GroupId, GroupId> = HashMap::new();
    let mut ids = Vec::new();
    for item in items {
        let mut c = item.clip.clone();
        c.id = ClipId::new();
        c.start = at + (c.start - earliest);
        c.link = c.link.map(|l| *links.entry(l).or_default());
        c.group = c.group.map(|g| *groups.entry(g).or_default());
        let tracks = project.sequence.tracks_of_mut(item.kind);
        let idx = item.track_index.min(tracks.len().saturating_sub(1));
        let Some(tr) = tracks.get_mut(idx) else { continue };
        if tr.locked {
            continue;
        }
        ids.push(c.id);
        clear_range(tr, c.start, c.end(), &[]);
        tr.clips.push(c);
        finish_track(tr);
    }
    normalize(project);
    Ok(ids)
}

/// Seçili klipleri, seçimin hemen arkasına çoğaltır.
pub fn duplicate_clips(project: &mut Project, ids: &[ClipId]) -> EditResult<Vec<ClipId>> {
    let items = copy_clips(project, ids);
    let end = items.iter().map(|i| i.clip.end()).max().ok_or(EditError::Nothing)?;
    paste_clips(project, &items, end)
}

// ---------------------------------------------------------------------------
// Geçişler
// ---------------------------------------------------------------------------

/// İki bitişik klip arasına geçiş ekler (varsa değiştirir).
pub fn add_transition(
    project: &mut Project,
    left: ClipId,
    right: ClipId,
    kind: TransitionKind,
    duration: Time,
) -> EditResult<TransitionId> {
    let tid = project.sequence.track_id_of_clip(left).ok_or(EditError::ClipNotFound)?;
    check_track_unlocked(project, tid)?;
    let tr = project.sequence.track_mut(tid).ok_or(EditError::TrackNotFound)?;
    let l = tr.clip(left).ok_or(EditError::ClipNotFound)?;
    let r = tr.clip(right).ok_or(EditError::ClipNotFound)?;
    if l.end() != r.start {
        return Err(EditError::NotAdjacent);
    }
    let max = l.duration.min(r.duration);
    let duration = duration.min(max);
    if duration <= Time::ZERO {
        return Err(EditError::InvalidRange);
    }
    tr.transitions.retain(|t| !(t.left == left && t.right == right));
    let t = Transition::new(kind, duration, left, right);
    let id = t.id;
    tr.transitions.push(t);
    Ok(id)
}

/// Kesim noktası `cut`'a en yakın iki bitişik klip arasına geçiş ekler.
pub fn add_transition_at_cut(
    project: &mut Project,
    track: TrackId,
    cut: Time,
    tolerance: Time,
    kind: TransitionKind,
    duration: Time,
) -> EditResult<TransitionId> {
    let tr = project.sequence.track(track).ok_or(EditError::TrackNotFound)?;
    let pair = tr
        .clips
        .windows(2)
        .filter(|w| w[0].end() == w[1].start)
        .min_by_key(|w| (w[0].end() - cut).abs())
        .filter(|w| (w[0].end() - cut).abs() <= tolerance)
        .map(|w| (w[0].id, w[1].id));
    let (l, r) = pair.ok_or(EditError::NotAdjacent)?;
    add_transition(project, l, r, kind, duration)
}

pub fn remove_transition(project: &mut Project, id: TransitionId) -> EditResult {
    for tr in project.sequence.tracks_mut() {
        let before = tr.transitions.len();
        tr.transitions.retain(|t| t.id != id);
        if tr.transitions.len() != before {
            return Ok(());
        }
    }
    Err(EditError::Nothing)
}

// ---------------------------------------------------------------------------
// Track'ler ve işaretçiler
// ---------------------------------------------------------------------------

/// Yeni track ekler: video için en üste, ses için en alta.
pub fn add_track(project: &mut Project, kind: TrackKind) -> TrackId {
    let tracks = project.sequence.tracks_of_mut(kind);
    let prefix = match kind {
        TrackKind::Video => "V",
        TrackKind::Audio => "A",
    };
    let t = Track::new(kind, format!("{prefix}{}", tracks.len() + 1));
    let id = t.id;
    tracks.push(t);
    id
}

pub fn remove_track(project: &mut Project, id: TrackId) -> EditResult {
    let (kind, idx) = project.sequence.track_position(id).ok_or(EditError::TrackNotFound)?;
    let tracks = project.sequence.tracks_of_mut(kind);
    if tracks.len() <= 1 {
        return Err(EditError::LastTrack);
    }
    tracks.remove(idx);
    normalize(project);
    Ok(())
}

/// Track'i aynı türdeki başka bir konuma taşır.
pub fn move_track(project: &mut Project, id: TrackId, new_index: usize) -> EditResult {
    let (kind, idx) = project.sequence.track_position(id).ok_or(EditError::TrackNotFound)?;
    let tracks = project.sequence.tracks_of_mut(kind);
    let t = tracks.remove(idx);
    let ni = new_index.min(tracks.len());
    tracks.insert(ni, t);
    Ok(())
}

pub fn add_marker(project: &mut Project, time: Time, name: impl Into<String>) -> MarkerId {
    let m = Marker {
        id: MarkerId::new(),
        time,
        name: name.into(),
        color: Color::rgb(0.95, 0.75, 0.2),
        note: String::new(),
    };
    let id = m.id;
    project.sequence.markers.push(m);
    project.sequence.markers.sort_by_key(|m| m.time);
    id
}

pub fn remove_marker(project: &mut Project, id: MarkerId) {
    project.sequence.markers.retain(|m| m.id != id);
}

// ---------------------------------------------------------------------------
// Hız
// ---------------------------------------------------------------------------

/// Klip hızını değiştirir; kaynak aralığı korunur, timeline süresi değişir.
/// Arkadaki klipler çakışırsa üzerine yazılmaz, track'te sağa itilir.
pub fn set_clip_speed(project: &mut Project, id: ClipId, speed: f64) -> EditResult {
    let speed = if speed <= 0.0 { 0.0 } else { speed.clamp(0.05, 100.0) };
    let ids = project.sequence.linked_clips(id);
    for cid in ids {
        let max_src = project
            .sequence
            .clip(cid)
            .and_then(|c| c.max_source_duration(project).map(|m| m - c.source_in));
        let tid = project.sequence.track_id_of_clip(cid).ok_or(EditError::ClipNotFound)?;
        let tr = project.sequence.track_mut(tid).ok_or(EditError::TrackNotFound)?;
        let Some(idx) = tr.clip_index(cid) else { continue };
        let c = &mut tr.clips[idx];
        let old_end = c.end();
        if c.speed_ramp.is_some() && speed != 0.0 {
            // Sabit hıza dönüş: rampanın tükettiği kaynak aralığı korunur.
            let span = c.source_span();
            c.speed_ramp = None;
            c.speed = span.as_seconds() / c.duration.as_seconds().max(1e-9);
        }
        c.speed_ramp = None;
        if speed == 0.0 {
            c.speed = 0.0;
        } else {
            let mut span = if c.is_freeze() { c.duration } else { c.source_span() };
            if let Some(max) = max_src {
                span = span.min(max).max(Time(1));
            }
            c.speed = speed;
            c.duration = span.mul_f64(1.0 / speed).max(Time(1));
        }
        let new_end = c.end();
        let delta = new_end - old_end;
        if delta.is_positive() {
            // Sonraki klipleri it.
            for other in tr.clips.iter_mut().skip(idx + 1) {
                if other.start < new_end || other.start >= old_end {
                    other.start += delta;
                }
            }
        }
        finish_track(tr);
    }
    normalize(project);
    Ok(())
}

/// Oynatma kafasında kare dondurma: klibi böler ve araya `duration` uzunluğunda
/// donmuş bir kare ekler. Sonraki klipler kaydırılır.
pub fn insert_freeze_frame(
    project: &mut Project,
    id: ClipId,
    t: Time,
    duration: Time,
) -> EditResult<ClipId> {
    let tid = project.sequence.track_id_of_clip(id).ok_or(EditError::ClipNotFound)?;
    check_track_unlocked(project, tid)?;
    let clip = project.sequence.clip(id).ok_or(EditError::ClipNotFound)?.clone();
    if !clip.contains(t) || !clip.is_visual() {
        return Err(EditError::InvalidRange);
    }
    let source_t = clip.source_time_at(t);
    let tr = project.sequence.track_mut(tid).ok_or(EditError::TrackNotFound)?;
    // Sonrasını kaydır
    for c in &mut tr.clips {
        if c.start > t {
            c.start += duration;
        }
    }
    let idx = tr.clip_index(id).ok_or(EditError::ClipNotFound)?;
    let mut right = split_clip_value(&mut tr.clips[idx], t);
    let mut freeze = clip.clone();
    freeze.id = ClipId::new();
    freeze.link = None;
    freeze.start = t;
    freeze.duration = duration;
    freeze.speed = 0.0;
    freeze.reverse = false;
    freeze.speed_ramp = None;
    freeze.source_in = source_t;
    freeze.fade_in = Time::ZERO;
    freeze.fade_out = Time::ZERO;
    freeze.anim_in = None;
    freeze.anim_out = None;
    shift_clip_keys(&mut freeze, -(t - clip.start));
    let fid = freeze.id;
    if let Some(r) = right.as_mut() {
        r.start += duration;
        r.link = None;
    }
    tr.clips.push(freeze);
    if let Some(r) = right {
        tr.clips.push(r);
    }
    finish_track(tr);
    normalize(project);
    Ok(fid)
}

/// Hız rampası ön ayarları.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RampPreset {
    /// Normal hızdan yavaş çekime.
    SlowDown,
    /// Yavaş çekimden normal hıza.
    SpeedUp,
    /// Normal → yavaş → normal (montaj).
    Montage,
    /// Hızlı → yavaş → hızlı (vurgu).
    Bullet,
}

impl RampPreset {
    pub const ALL: [RampPreset; 4] =
        [RampPreset::SlowDown, RampPreset::SpeedUp, RampPreset::Montage, RampPreset::Bullet];

    pub fn label(self) -> &'static str {
        match self {
            RampPreset::SlowDown => "Yavaşla",
            RampPreset::SpeedUp => "Hızlan",
            RampPreset::Montage => "Montaj",
            RampPreset::Bullet => "Vurgu",
        }
    }
}

/// Klibe hız rampası uygular (`None`: rampayı kaldırır, sabit hıza döner).
/// Klip süresi, rampa kaynakta aynı aralığı tüketecek şekilde yeniden hesaplanır.
pub fn set_speed_ramp(project: &mut Project, id: ClipId, preset: Option<RampPreset>) -> EditResult {
    let tid = project.sequence.track_id_of_clip(id).ok_or(EditError::ClipNotFound)?;
    check_track_unlocked(project, tid)?;
    let clip = project.sequence.clip(id).ok_or(EditError::ClipNotFound)?.clone();
    if clip.is_freeze() {
        return Err(EditError::InvalidRange);
    }
    let Some(preset) = preset else {
        return set_clip_speed(project, id, clip.speed_at(Time::ZERO).max(0.05));
    };
    let span = clip.source_span();
    let base = clip.speed.clamp(0.05, 10.0) as f32;
    let pts: &[(f32, f32)] = match preset {
        RampPreset::SlowDown => &[(0.0, 1.0), (0.4, 1.0), (1.0, 0.3)],
        RampPreset::SpeedUp => &[(0.0, 0.3), (0.6, 1.0), (1.0, 1.0)],
        RampPreset::Montage => &[(0.0, 1.0), (0.35, 0.3), (0.65, 0.3), (1.0, 1.0)],
        RampPreset::Bullet => &[(0.0, 2.0), (0.4, 0.2), (0.6, 0.2), (1.0, 2.0)],
    };
    // Kaynak aralığını koruyacak klip süresi: span / ortalama hız
    let mut ramp = Animatable::constant(base);
    let make = |dur: Time, ramp: &mut Animatable<f32>| {
        ramp.keys.clear();
        for (x, v) in pts {
            ramp.set_key(Time::from_seconds(dur.as_seconds() * *x as f64), base * v);
        }
        for k in &mut ramp.keys {
            k.interp = crate::anim::Interp::EaseInOut;
        }
    };
    // Ortalama hız eğrinin şekline bağlı; birim süreyle hesaplayıp ölçekle.
    make(Time::ONE_SECOND, &mut ramp);
    let avg = ramp.integral(Time::ONE_SECOND).max(1e-6);
    let duration = span.mul_f64(1.0 / avg).max(MIN_CLIP_DURATION);
    make(duration, &mut ramp);
    for cid in project.sequence.linked_clips(id) {
        if let Some(c) = project.sequence.clip_mut(cid) {
            c.speed = 1.0;
            c.speed_ramp = Some(ramp.clone());
            c.duration = duration;
        }
    }
    // Arkadaki klipler çakışırsa sağa it
    for track in project.sequence.tracks_mut() {
        track.sort();
        let mut cursor = Time(i64::MIN);
        let mut push = Time::ZERO;
        for c in &mut track.clips {
            c.start += push;
            if c.start < cursor {
                push += cursor - c.start;
                c.start = cursor;
            }
            cursor = c.end();
        }
    }
    normalize(project);
    Ok(())
}

// ---------------------------------------------------------------------------
// Doğrulama
// ---------------------------------------------------------------------------

/// Model değişmezlerini denetler. Hata varsa açıklamasını döndürür.
pub fn validate(project: &Project) -> Result<(), String> {
    for tr in project.sequence.tracks() {
        let mut prev_end = Time(i64::MIN);
        for (i, c) in tr.clips.iter().enumerate() {
            if c.duration <= Time::ZERO {
                return Err(format!("{}: klip {i} süresi pozitif değil", tr.name));
            }
            if c.start < Time::ZERO {
                return Err(format!("{}: klip {i} negatif başlangıç", tr.name));
            }
            if c.start < prev_end {
                return Err(format!("{}: klip {i} öncekiyle çakışıyor", tr.name));
            }
            if !clip_fits_track(c, tr.kind) {
                return Err(format!("{}: klip {i} yanlış track türünde", tr.name));
            }
            if c.speed < 0.0 {
                return Err(format!("{}: klip {i} negatif hız", tr.name));
            }
            if c.source_in < Time::ZERO {
                return Err(format!("{}: klip {i} negatif kaynak başlangıcı", tr.name));
            }
            if let Some(max) = c.max_source_duration(project) {
                // Yuvarlama payı: 1 ms
                if c.source_out() > max + Time::from_millis(1) {
                    return Err(format!(
                        "{}: klip {i} kaynağı aşıyor ({:?} > {:?})",
                        tr.name,
                        c.source_out(),
                        max
                    ));
                }
            }
            prev_end = c.end();
        }
        for t in &tr.transitions {
            let (Some(l), Some(r)) = (tr.clip(t.left), tr.clip(t.right)) else {
                return Err(format!("{}: geçiş olmayan klibe bağlı", tr.name));
            };
            if l.end() != r.start {
                return Err(format!("{}: geçiş bitişik olmayan kliplerde", tr.name));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Özellik yapıştırma
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Kurgu araçları (Faz 7)
// ---------------------------------------------------------------------------

/// Kaldırma / çıkarmada etkilenecek track'ler: kilitsiz tüm track'ler.
fn unlocked_tracks(project: &Project) -> Vec<TrackId> {
    project.sequence.tracks().filter(|t| !t.locked).map(|t| t.id).collect()
}

/// Lift: `[a, b)` aralığını kilitsiz tüm track'lerden kaldırır; boşluk kalır.
pub fn lift_range(project: &mut Project, a: Time, b: Time) -> EditResult {
    if b <= a {
        return Err(EditError::InvalidRange);
    }
    let tracks = unlocked_tracks(project);
    let mut any = false;
    for tid in tracks {
        let Some(tr) = project.sequence.track_mut(tid) else { continue };
        if tr.clips.iter().any(|c| c.start < b && c.end() > a) {
            any = true;
        }
        clear_range(tr, a, b, &[]);
        finish_track(tr);
    }
    if !any {
        return Err(EditError::Nothing);
    }
    normalize(project);
    Ok(())
}

/// Extract: `[a, b)` aralığını kaldırır ve sonraki klipleri aralık kadar sola kaydırır.
pub fn extract_range(project: &mut Project, a: Time, b: Time) -> EditResult {
    lift_range(project, a, b)?;
    let len = b - a;
    for tid in unlocked_tracks(project) {
        let Some(tr) = project.sequence.track_mut(tid) else { continue };
        for c in &mut tr.clips {
            if c.start >= b {
                c.start -= len;
            }
        }
        finish_track(tr);
    }
    for m in &mut project.sequence.markers {
        if m.time >= b {
            m.time -= len;
        } else if m.time > a {
            m.time = a;
        }
    }
    normalize(project);
    Ok(())
}

/// Düzenleme noktasını genişlet: klibin oynatma kafasına yakın kenarını `t`'ye taşır
/// (kafa klibin solundaysa baş, sağındaysa son; içindeyse yakın kenar).
pub fn extend_edit(project: &mut Project, id: ClipId, t: Time) -> EditResult {
    let c = project.sequence.clip(id).ok_or(EditError::ClipNotFound)?;
    let edge = if t <= c.start {
        Edge::Start
    } else if t >= c.end() {
        Edge::End
    } else if t - c.start < c.end() - t {
        Edge::Start
    } else {
        Edge::End
    };
    trim_clip(project, id, edge, t, false)
}

/// Klibin kaynağını başka bir varlıkla değiştirir; dönüşüm, efektler, süre ve keyframe'ler
/// korunur. Bağlı ses / görüntü klibi de yeni varlığın uygun akışına geçer. `source_in`
/// verilmezse yeni kaynağın başı kullanılır; süre yeni kaynağa sığmıyorsa kısaltılır.
/// Henüz doldurulmamış şablon yer tutucuları (sekanstaki sırayla).
pub fn empty_placeholders(project: &Project) -> Vec<ClipId> {
    let mut v: Vec<&Clip> =
        project.sequence.all_clips().filter(|c| c.placeholder.is_some()).collect();
    v.sort_by_key(|c| c.start);
    v.into_iter().map(|c| c.id).collect()
}

pub fn replace_source(
    project: &mut Project,
    id: ClipId,
    asset: AssetId,
    source_in: Option<Time>,
) -> EditResult {
    let a = project.asset(asset).ok_or(EditError::AssetNotFound)?.clone();
    let targets = project.sequence.linked_clips(id);
    let mut done = false;
    for cid in targets {
        let tid = project.sequence.track_id_of_clip(cid).ok_or(EditError::ClipNotFound)?;
        check_track_unlocked(project, tid)?;
        let Some(c) = project.sequence.clip_mut(cid) else { continue };
        let stream = match &c.source {
            ClipSource::Media { stream, .. } => *stream,
            _ if cid == id => {
                if a.has_video() {
                    MediaStream::Video
                } else {
                    MediaStream::Audio
                }
            }
            _ => continue,
        };
        let ok = match stream {
            MediaStream::Video => a.has_video(),
            MediaStream::Audio => a.has_audio(),
        };
        if !ok {
            continue;
        }
        // Görsel klip track türüne uymalı
        if (stream == MediaStream::Audio) != c.is_audio() && cid == id {
            return Err(EditError::WrongTrackKind);
        }
        c.source = ClipSource::Media { asset, stream };
        c.source_in = source_in.unwrap_or(Time::ZERO);
        if let Some(max) = a.duration {
            c.source_in = c.source_in.min((max - Time(1)).max(Time::ZERO));
            let avail = (max - c.source_in).mul_f64(1.0 / c.speed.max(1e-6));
            if !c.is_freeze() && c.duration > avail && avail.is_positive() {
                c.duration = avail;
            }
        }
        c.name = a.name.clone();
        c.placeholder = None;
        done = true;
    }
    if !done {
        return Err(EditError::WrongTrackKind);
    }
    for tr in project.sequence.tracks_mut() {
        finish_track(tr);
    }
    normalize(project);
    Ok(())
}

/// Seçili klipleri bir grupta toplar (bağlı klipler de gruba girer).
pub fn group_clips(project: &mut Project, ids: &[ClipId]) -> EditResult<GroupId> {
    let all = project.sequence.expand_links(ids);
    if all.len() < 2 {
        return Err(EditError::Nothing);
    }
    let g = GroupId::new();
    for id in all {
        if let Some(c) = project.sequence.clip_mut(id) {
            c.group = Some(g);
        }
    }
    Ok(g)
}

/// Seçili kliplerin gruplarını çözer.
pub fn ungroup_clips(project: &mut Project, ids: &[ClipId]) -> EditResult {
    let groups: Vec<GroupId> =
        ids.iter().filter_map(|id| project.sequence.clip(*id)?.group).collect();
    if groups.is_empty() {
        return Err(EditError::Nothing);
    }
    for tr in project.sequence.tracks_mut() {
        for c in &mut tr.clips {
            if c.group.is_some_and(|g| groups.contains(&g)) {
                c.group = None;
            }
        }
    }
    Ok(())
}

/// Klibe, timeline zamanı `t`'ye denk gelen kaynak zamanında bir işaretçi ekler.
pub fn add_clip_marker(
    project: &mut Project,
    id: ClipId,
    t: Time,
    name: impl Into<String>,
) -> EditResult<MarkerId> {
    let c = project.sequence.clip_mut(id).ok_or(EditError::ClipNotFound)?;
    if !c.contains(t) {
        return Err(EditError::InvalidRange);
    }
    let st = if matches!(c.source, ClipSource::Media { .. }) {
        c.source_time_at(t)
    } else {
        c.source_in + (t - c.start)
    };
    let m = ClipMarker {
        id: MarkerId::new(),
        time: st,
        name: name.into(),
        color: Color::rgb(0.35, 0.8, 0.95),
    };
    let mid = m.id;
    c.markers.push(m);
    c.markers.sort_by_key(|m| m.time);
    Ok(mid)
}

/// Klip işaretçisinin timeline zamanı (klip aralığı dışındaysa `None`).
pub fn clip_marker_time(c: &Clip, m: &ClipMarker) -> Option<Time> {
    if matches!(c.source, ClipSource::Media { .. }) {
        c.timeline_time_of_source(m.time)
    } else {
        let t = c.start + (m.time - c.source_in);
        c.contains(t).then_some(t)
    }
}

/// Klip adı / efekt adı / işaretçi notu eşleşen klipler (büyük-küçük harf duyarsız).
pub fn search_clips(
    project: &Project,
    query: &str,
    effect_label: impl Fn(EffectKind) -> String,
) -> Vec<ClipId> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let hit = |s: &str| s.to_lowercase().contains(&q);
    project
        .sequence
        .all_clips()
        .filter(|c| {
            hit(&c.name)
                || c.effects.iter().any(|e| hit(&effect_label(e.kind)))
                || c.markers.iter().any(|m| hit(&m.name))
                || matches!(&c.source, ClipSource::Text(td) if hit(&td.text))
                || project
                    .sequence
                    .markers
                    .iter()
                    .any(|m| c.contains(m.time) && (hit(&m.name) || hit(&m.note)))
        })
        .map(|c| c.id)
        .collect()
}

/// Ritim noktalarına (vuruş zamanları, timeline) sekans işaretçisi ekler; mevcut işaretçilere
/// yarım kare yakın olanlar atlanır. Eklenen sayı.
pub fn add_beat_markers(project: &mut Project, beats: &[Time], tol: Time) -> usize {
    let mut n = 0;
    for &b in beats {
        if project.sequence.markers.iter().any(|m| (m.time - b).abs() <= tol) {
            continue;
        }
        let id = add_marker(project, b, "");
        if let Some(m) = project.sequence.markers.iter_mut().find(|m| m.id == id) {
            m.color = Color::rgb(0.95, 0.35, 0.55);
            m.note = "beat".into();
        }
        n += 1;
    }
    n
}

#[cfg(test)]
mod faz7_edit_tests {
    use super::*;

    fn project_with_two() -> (Project, ClipId, ClipId) {
        let mut p = Project::default();
        let v1 = p.sequence.video_tracks[0].id;
        let a = Clip::new("A", ClipSource::Color(Color::WHITE), Time::ZERO, Time::from_secs(4));
        let b =
            Clip::new("B", ClipSource::Color(Color::BLACK), Time::from_secs(4), Time::from_secs(4));
        let a = insert_clip(&mut p, v1, a).expect("a");
        let b = insert_clip(&mut p, v1, b).expect("b");
        (p, a, b)
    }

    #[test]
    fn lift_leaves_gap_extract_closes_it() {
        let (mut p, _a, b) = project_with_two();
        let mut q = p.clone();
        lift_range(&mut p, Time::from_secs(2), Time::from_secs(6)).expect("lift");
        assert_eq!(p.sequence.clip(b).expect("b").start, Time::from_secs(6));
        assert_eq!(p.sequence.video_tracks[0].clips[0].duration, Time::from_secs(2));
        extract_range(&mut q, Time::from_secs(2), Time::from_secs(6)).expect("extract");
        let clips = &q.sequence.video_tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[1].start, Time::from_secs(2));
        assert_eq!(clips[1].duration, Time::from_secs(2));
        assert_eq!(q.sequence.duration(), Time::from_secs(4));
    }

    #[test]
    fn extend_edit_moves_nearest_edge() {
        let (mut p, a, b) = project_with_two();
        // Önce A'yı kısalt, sonra sonunu oynatma kafasına uzat
        trim_clip(&mut p, a, Edge::End, Time::from_secs(2), false).expect("kırp");
        extend_edit(&mut p, a, Time::from_secs(3)).expect("genişlet");
        assert_eq!(p.sequence.clip(a).expect("a").end(), Time::from_secs(3));
        // B'nin içinde, başa yakın: baş ileri gider
        extend_edit(&mut p, b, Time::from_secs(5)).expect("genişlet");
        assert_eq!(p.sequence.clip(b).expect("b").start, Time::from_secs(5));
    }

    #[test]
    fn groups_move_together_and_ungroup() {
        let (mut p, a, b) = project_with_two();
        let g = group_clips(&mut p, &[a, b]).expect("grup");
        assert_eq!(p.sequence.clip(a).expect("a").group, Some(g));
        let exp = p.sequence.expand_links(&[a]);
        assert!(exp.contains(&b), "grup üyesi seçimle genişlemeli");
        // Kopyalanan grup yeni bir grup kimliği alır
        let items = copy_clips(&p, &[a]);
        let new = paste_clips(&mut p, &items, Time::from_secs(20)).expect("yapıştır");
        let ng = p.sequence.clip(new[0]).expect("yeni").group;
        assert!(ng.is_some() && ng != Some(g));
        ungroup_clips(&mut p, &[a]).expect("çöz");
        assert!(p.sequence.clip(b).expect("b").group.is_none());
    }

    #[test]
    fn unlinked_trim_keeps_partner_edge() {
        let mut p = Project::default();
        let v1 = p.sequence.video_tracks[0].id;
        let a1 = p.sequence.audio_tracks[0].id;
        let mut v = Clip::new("V", ClipSource::Color(Color::WHITE), Time::ZERO, Time::from_secs(4));
        let mut s = Clip::new("S", ClipSource::Color(Color::WHITE), Time::ZERO, Time::from_secs(4));
        let l = LinkId::new();
        v.link = Some(l);
        s.link = Some(l);
        s.source = ClipSource::Color(Color::BLACK);
        let vid = insert_clip(&mut p, v1, v).expect("v");
        let sid = {
            let tr = p.sequence.track_mut(a1).expect("a1");
            let id = s.id;
            tr.clips.push(s);
            id
        };
        trim_clip_ex(&mut p, vid, Edge::End, Time::from_secs(3), false, false).expect("kırp");
        assert_eq!(p.sequence.clip(vid).expect("v").end(), Time::from_secs(3));
        assert_eq!(p.sequence.clip(sid).expect("s").end(), Time::from_secs(4), "bağlı ses yerinde");
    }

    #[test]
    fn clip_markers_follow_clip() {
        let (mut p, a, _) = project_with_two();
        add_clip_marker(&mut p, a, Time::from_secs(1), "x").expect("işaretçi");
        move_clips(&mut p, &[a], Time::from_secs(10), None).expect("taşı");
        let c = p.sequence.clip(a).expect("a");
        assert_eq!(clip_marker_time(c, &c.markers[0]), Some(c.start + Time::from_secs(1)));
    }

    #[test]
    fn search_finds_by_name_and_marker() {
        let (mut p, a, b) = project_with_two();
        add_clip_marker(&mut p, b, Time::from_secs(5), "Röportaj").expect("işaretçi");
        assert_eq!(search_clips(&p, "b", |_| String::new()), vec![b]);
        let _ = a;
        assert_eq!(search_clips(&p, "röportaj", |_| String::new()), vec![b]);
    }

    #[test]
    fn beat_markers_skip_existing() {
        let (mut p, _, _) = project_with_two();
        add_marker(&mut p, Time::from_secs(1), "");
        let n = add_beat_markers(
            &mut p,
            &[Time::from_secs(1), Time::from_secs(2)],
            Time::from_millis(20),
        );
        assert_eq!(n, 1);
        assert_eq!(p.sequence.markers.len(), 2);
    }
}

/// "Özellikleri yapıştır" seçimleri.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AttrMask {
    pub transform: bool,
    pub crop: bool,
    pub opacity: bool,
    pub effects: bool,
    pub masks: bool,
    pub style: bool,
    pub speed: bool,
    pub audio: bool,
}

impl Default for AttrMask {
    fn default() -> Self {
        AttrMask {
            transform: true,
            crop: true,
            opacity: true,
            effects: true,
            masks: false,
            style: true,
            speed: false,
            audio: false,
        }
    }
}

/// Kaynak klibin seçilen özelliklerini hedef kliplere kopyalar. Keyframe zamanları klip
/// başına göreli olduğu için aynen taşınır. Görüntü özellikleri yalnızca görsel kliplere,
/// ses özellikleri yalnızca ses içeren kliplere uygulanır.
pub fn paste_attributes(
    project: &mut Project,
    src: &Clip,
    targets: &[ClipId],
    m: AttrMask,
) -> EditResult {
    let mut speed_targets = Vec::new();
    for &id in targets {
        if id == src.id {
            continue;
        }
        let tid = project.sequence.track_id_of_clip(id).ok_or(EditError::ClipNotFound)?;
        check_track_unlocked(project, tid)?;
        let Some(c) = project.sequence.clip_mut(id) else { continue };
        let visual = c.is_visual() && src.is_visual();
        if visual && m.transform {
            c.transform = src.transform.clone();
            if c.transform.parent == Some(c.id) {
                c.transform.parent = None;
            }
            c.fit = src.fit;
        }
        if visual && m.crop {
            c.crop = src.crop.clone();
        }
        if visual && m.opacity {
            c.opacity = src.opacity.clone();
            c.blend = src.blend;
        }
        if visual && m.effects {
            c.effects =
                src.effects.iter().map(|e| Effect { id: EffectId::new(), ..e.clone() }).collect();
        }
        if visual && m.masks {
            c.masks = src.masks.clone();
        }
        if visual && m.style {
            c.border = src.border.clone();
            c.shadow = src.shadow.clone();
            c.glow = src.glow.clone();
            c.background = src.background.clone();
        }
        if m.audio && c.is_audio() && src.is_audio() {
            c.volume_db = src.volume_db.clone();
            c.normalize_gain_db = src.normalize_gain_db;
            c.denoise = src.denoise;
            c.muted = src.muted;
            c.clip_gain_db = src.clip_gain_db;
            c.audio_pan = src.audio_pan;
            c.channel_map = src.channel_map;
            c.invert_phase = src.invert_phase;
            c.audio_effects = src
                .audio_effects
                .iter()
                .map(|e| AudioEffect { id: EffectId::new(), ..e.clone() })
                .collect();
        }
        if m.speed && matches!(c.source, ClipSource::Media { .. }) {
            speed_targets.push(id);
        }
    }
    for id in speed_targets {
        set_clip_speed(project, id, src.speed)?;
        if let Some(c) = project.sequence.clip_mut(id) {
            c.reverse = src.reverse;
            c.preserve_pitch = src.preserve_pitch;
        }
    }
    Ok(())
}

#[cfg(test)]
mod paste_attr_tests {
    use super::*;

    #[test]
    fn paste_attributes_copies_selected_groups_only() {
        let mut p = Project::default();
        let v1 = p.sequence.video_tracks[0].id;
        let mut a = Clip::new("A", ClipSource::Color(Color::WHITE), Time::ZERO, Time::from_secs(2));
        a.transform.scale = Animatable::constant(crate::Vec2::new(0.5, 2.0));
        a.transform.rotation = Animatable::constant(30.0);
        a.crop = Crop::edges(0.1, 0.2, 0.0, 0.0);
        a.opacity = Animatable::constant(0.4);
        let b =
            Clip::new("B", ClipSource::Color(Color::BLACK), Time::from_secs(3), Time::from_secs(2));
        let a_id = insert_clip(&mut p, v1, a).expect("a");
        let b_id = insert_clip(&mut p, v1, b).expect("b");
        let src = p.sequence.clip(a_id).cloned().expect("kaynak");
        let mask = AttrMask { opacity: false, ..AttrMask::default() };
        paste_attributes(&mut p, &src, &[b_id], mask).expect("yapıştır");
        let b = p.sequence.clip(b_id).expect("b");
        assert_eq!(b.transform.scale.value, crate::Vec2::new(0.5, 2.0));
        assert_eq!(b.transform.rotation.value, 30.0);
        assert_eq!(b.crop.eval(Time::ZERO).right, 0.2);
        assert_eq!(b.opacity.value, 1.0, "opaklık seçilmedi, değişmemeli");
    }
}

/// Çoklu seçimde Özellikler panelinden yapılan değişikliği diğer kliplere yayar: `before` →
/// `after` arasında değişen alan grupları (konum, ölçek, döndürme, opaklık, kırpma, ses
/// seviyesi…) hedef kliplere aynen kopyalanır; değişmeyen alanlar hedeflerde olduğu gibi kalır.
pub fn propagate_changes(project: &mut Project, before: &Clip, after: &Clip, targets: &[ClipId]) {
    for &id in targets {
        if id == after.id {
            continue;
        }
        let Some(c) = project.sequence.clip_mut(id) else { continue };
        let visual = c.is_visual() && after.is_visual();
        if visual {
            let (b, a) = (&before.transform, &after.transform);
            if b.position != a.position {
                c.transform.position = a.position.clone();
            }
            if b.scale != a.scale {
                c.transform.scale = a.scale.clone();
            }
            if b.scale_linked != a.scale_linked {
                c.transform.scale_linked = a.scale_linked;
            }
            if b.rotation != a.rotation {
                c.transform.rotation = a.rotation.clone();
            }
            if b.skew != a.skew {
                c.transform.skew = a.skew.clone();
            }
            if b.anchor != a.anchor {
                c.transform.anchor = a.anchor;
            }
            if b.flip_h != a.flip_h {
                c.transform.flip_h = a.flip_h;
            }
            if b.flip_v != a.flip_v {
                c.transform.flip_v = a.flip_v;
            }
            if before.opacity != after.opacity {
                c.opacity = after.opacity.clone();
            }
            if before.blend != after.blend {
                c.blend = after.blend;
            }
            if before.crop != after.crop {
                c.crop = after.crop.clone();
            }
            if before.border != after.border {
                c.border = after.border.clone();
            }
            if before.shadow != after.shadow {
                c.shadow = after.shadow.clone();
            }
            if before.glow != after.glow {
                c.glow = after.glow.clone();
            }
            if before.background != after.background {
                c.background = after.background.clone();
            }
            if before.anim_in != after.anim_in {
                c.anim_in = after.anim_in;
            }
            if before.anim_out != after.anim_out {
                c.anim_out = after.anim_out;
            }
            if before.anim_loop != after.anim_loop {
                c.anim_loop = after.anim_loop;
            }
            if before.fit != after.fit {
                c.fit = after.fit;
            }
            if before.fade_in != after.fade_in {
                c.fade_in = after.fade_in.min(c.duration / 2);
            }
            if before.fade_out != after.fade_out {
                c.fade_out = after.fade_out.min(c.duration / 2);
            }
        }
        if c.is_audio() == after.is_audio() || !visual {
            if before.volume_db != after.volume_db {
                c.volume_db = after.volume_db.clone();
            }
            if before.muted != after.muted {
                c.muted = after.muted;
            }
        }
    }
}

#[cfg(test)]
mod propagate_tests {
    use super::*;

    #[test]
    fn only_changed_groups_are_propagated() {
        let mut p = Project::default();
        let v1 = p.sequence.video_tracks[0].id;
        let mut a = Clip::new("A", ClipSource::Color(Color::WHITE), Time::ZERO, Time::from_secs(2));
        a.transform.position = Animatable::constant(crate::Vec2::new(10.0, 0.0));
        let mut b =
            Clip::new("B", ClipSource::Color(Color::BLACK), Time::from_secs(3), Time::from_secs(2));
        b.transform.position = Animatable::constant(crate::Vec2::new(-50.0, 20.0));
        let a_id = insert_clip(&mut p, v1, a).expect("a");
        let b_id = insert_clip(&mut p, v1, b).expect("b");
        let before = p.sequence.clip(a_id).cloned().expect("a");
        let mut after = before.clone();
        after.opacity = Animatable::constant(0.3);
        propagate_changes(&mut p, &before, &after, &[a_id, b_id]);
        let b = p.sequence.clip(b_id).expect("b");
        assert_eq!(b.opacity.value, 0.3, "değişen opaklık yayılmalı");
        assert_eq!(b.transform.position.value, crate::Vec2::new(-50.0, 20.0), "konum korunmalı");
    }

    #[test]
    fn replacing_placeholder_clears_flag_and_keeps_transform() {
        let mut p = Project::default();
        let v1 = p.sequence.video_tracks[0].id;
        let mut c = Clip::new(
            "Yer tutucu",
            ClipSource::Color(Color::rgba(0.2, 0.2, 0.2, 0.5)),
            Time::ZERO,
            Time::from_secs(3),
        );
        c.placeholder = Some("Logo".into());
        c.transform.rotation = crate::anim::Animatable::constant(12.0);
        let id = insert_clip(&mut p, v1, c).expect("klip");
        assert_eq!(empty_placeholders(&p), vec![id]);
        let a = MediaAsset {
            id: AssetId::new(),
            name: "logo.png".into(),
            path: std::path::PathBuf::from("Z:/yok/logo.png"),
            relative_path: None,
            kind: MediaKind::Image,
            duration: None,
            video: Some(VideoInfo {
                width: 400,
                height: 400,
                fps: crate::time::Rational::FPS_30,
                codec: "png".into(),
                pixel_format: "rgba".into(),
                rotation: 0,
                has_alpha: true,
                variable_fps: false,
            }),
            audio: None,
            file_size: 0,
            proxy: None,
            cursor_track: None,
            missing: false,
        };
        let aid = a.id;
        p.media.push(a);
        replace_source(&mut p, id, aid, None).expect("değiştir");
        let c = p.sequence.clip(id).expect("klip");
        assert!(c.placeholder.is_none());
        assert_eq!(c.transform.rotation.value, 12.0);
        assert!(empty_placeholders(&p).is_empty());
    }
}
