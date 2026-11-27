//! Profesyonel kurgu işlemleri (Premiere tarzı): 3/4 nokta kurgu (ekle / üzerine yaz),
//! roll, slip, slide, hız germe ve senkron kilitli boşluk açma.

use crate::edit::{
    Edge, EditError, EditResult, MIN_CLIP_DURATION, clear_range, finish_track, normalize,
    shift_clip_keys, split_clip_value,
};
use crate::id::*;
use crate::model::*;
use crate::time::Time;
use std::collections::HashMap;

/// Kaynak aralığının timeline'a yerleştirilme biçimi.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PlaceMode {
    /// Hedef ve senkron kilitli track'lerde yer açarak ekle (ripple).
    Insert,
    /// Altındakini silerek üzerine yaz.
    Overwrite,
}

fn track_locked(project: &Project, id: TrackId) -> EditResult<bool> {
    Ok(project.sequence.track(id).ok_or(EditError::TrackNotFound)?.locked)
}

/// Klibin başından önce kaynakta kalan süre (timeline cinsinden). `None` = sınırsız.
pub fn head_room(project: &Project, c: &Clip) -> Option<Time> {
    if c.is_freeze() {
        return None;
    }
    let max = c.max_source_duration(project)?;
    let speed = c.speed_at(Time::ZERO).max(1e-6);
    let avail = if c.reverse { max - c.source_out() } else { c.source_in };
    Some(avail.max(Time::ZERO).mul_f64(1.0 / speed))
}

/// Klibin sonundan sonra kaynakta kalan süre (timeline cinsinden). `None` = sınırsız.
pub fn tail_room(project: &Project, c: &Clip) -> Option<Time> {
    if c.is_freeze() {
        return None;
    }
    let max = c.max_source_duration(project)?;
    let speed = c.speed_at(c.duration).max(1e-6);
    let avail = if c.reverse { c.source_in } else { max - c.source_out() };
    Some(avail.max(Time::ZERO).mul_f64(1.0 / speed))
}

/// Başı `amount` kadar geri uzatır (kaynak izin veriyorsa; denetim çağırana aittir).
pub(crate) fn extend_head(c: &mut Clip, amount: Time) {
    if !c.is_freeze() && !c.reverse {
        let sp = c.speed_at(Time::ZERO);
        c.source_in = (c.source_in - amount.mul_f64(sp)).max(Time::ZERO);
    }
    c.start -= amount;
    c.duration += amount;
    shift_clip_keys(c, amount);
}

/// Sonu `amount` kadar uzatır.
pub(crate) fn extend_tail(c: &mut Clip, amount: Time) {
    if !c.is_freeze() && c.reverse {
        let sp = c.speed_at(c.duration);
        c.source_in = (c.source_in - amount.mul_f64(sp)).max(Time::ZERO);
    }
    c.duration += amount;
}

/// Klibin başını `amount` kadar keser.
pub(crate) fn shorten_head(c: &mut Clip, amount: Time) {
    crate::edit::cut_head(c, amount);
}

/// Klibin sonunu `amount` kadar keser.
pub(crate) fn shorten_tail(c: &mut Clip, amount: Time) {
    crate::edit::cut_tail(c, amount);
}

/// Verilen track'lerde `at` noktasında `len` uzunluğunda boşluk açar: `at`'i kesen klipler
/// bölünür, sonraki klipler sağa kayar. Bölünen bağlı klipler yeni bir bağ grubunda kalır.
pub fn ripple_insert_space(project: &mut Project, at: Time, len: Time, tracks: &[TrackId]) {
    if !len.is_positive() {
        return;
    }
    let mut new_links: HashMap<LinkId, LinkId> = HashMap::new();
    for tid in tracks {
        let Some(tr) = project.sequence.track_mut(*tid) else { continue };
        if tr.locked {
            continue;
        }
        let mut extra = Vec::new();
        for c in &mut tr.clips {
            if c.start < at && c.end() > at {
                if let Some(mut right) = split_clip_value(c, at) {
                    right.link = c.link.map(|l| *new_links.entry(l).or_default());
                    extra.push(right);
                }
            }
        }
        tr.clips.extend(extra);
        for c in &mut tr.clips {
            if c.start >= at {
                c.start += len;
            }
        }
        finish_track(tr);
    }
}

/// Senkron kilitli (ve kilitsiz) tüm track'ler + verilen hedefler.
fn ripple_targets(project: &Project, targets: &[TrackId]) -> Vec<TrackId> {
    let mut out: Vec<TrackId> = targets.to_vec();
    for t in project.sequence.tracks() {
        if t.sync_lock && !t.locked && !out.contains(&t.id) {
            out.push(t.id);
        }
    }
    out
}

/// 3 / 4 nokta kurgu: varlığın `[source_in, source_out)` aralığını `at` noktasına yerleştirir.
/// `fit` verilirse (4 nokta) klip bu timeline süresine sığacak şekilde hızı ayarlanır.
pub fn place_range(
    project: &mut Project,
    asset_id: AssetId,
    source_in: Time,
    source_out: Time,
    video: Option<TrackId>,
    audio: Option<TrackId>,
    at: Time,
    fit: Option<Time>,
    mode: PlaceMode,
) -> EditResult<Vec<ClipId>> {
    let asset = project.asset(asset_id).ok_or(EditError::AssetNotFound)?.clone();
    let max = asset.duration;
    let source_in = source_in.max(Time::ZERO);
    let source_out = match max {
        Some(m) => source_out.min(m),
        None => source_out,
    };
    if source_out <= source_in + MIN_CLIP_DURATION / 2 {
        return Err(EditError::InvalidRange);
    }
    let src_dur = source_out - source_in;
    let (timeline_dur, speed) = match fit {
        Some(d) if d.is_positive() => (d, src_dur.as_seconds() / d.as_seconds()),
        _ => (src_dur, 1.0),
    };
    let is_image = asset.kind == MediaKind::Image;
    let link = LinkId::new();
    let mut clips: Vec<(TrackId, Clip)> = Vec::new();
    if let (true, Some(vt)) = (asset.has_video(), video) {
        if track_locked(project, vt)? {
            return Err(EditError::TrackLocked);
        }
        let mut c = Clip::new(
            asset.name.clone(),
            ClipSource::Media { asset: asset_id, stream: MediaStream::Video },
            at,
            timeline_dur,
        );
        if !is_image {
            c.source_in = source_in;
            c.speed = speed;
        }
        clips.push((vt, c));
    }
    if let (true, Some(at_id)) = (asset.has_audio(), audio) {
        if track_locked(project, at_id)? {
            return Err(EditError::TrackLocked);
        }
        let mut c = Clip::new(
            asset.name.clone(),
            ClipSource::Media { asset: asset_id, stream: MediaStream::Audio },
            at,
            timeline_dur,
        );
        c.source_in = source_in;
        c.speed = speed;
        clips.push((at_id, c));
    }
    if clips.is_empty() {
        return Err(EditError::Nothing);
    }
    if clips.len() > 1 {
        for (_, c) in &mut clips {
            c.link = Some(link);
        }
    }
    if mode == PlaceMode::Insert {
        let used: Vec<TrackId> = clips.iter().map(|(t, _)| *t).collect();
        let targets = ripple_targets(project, &used);
        ripple_insert_space(project, at, timeline_dur, &targets);
    }
    let mut ids = Vec::new();
    for (tid, clip) in clips {
        let tr = project.sequence.track_mut(tid).ok_or(EditError::TrackNotFound)?;
        ids.push(clip.id);
        clear_range(tr, clip.start, clip.end(), &[]);
        tr.clips.push(clip);
        finish_track(tr);
    }
    normalize(project);
    Ok(ids)
}

/// Bitişik iki klip arasındaki kesimi taşır (roll): soldaki uzar/kısalır, sağdaki tersini
/// yapar; toplam süre değişmez. Aynı kesimi paylaşan bağlı klip çiftleri de taşınır.
pub fn roll_edit(project: &mut Project, left: ClipId, new_cut: Time) -> EditResult {
    let l = project.sequence.clip(left).ok_or(EditError::ClipNotFound)?.clone();
    let cut = l.end();
    // Bu kesimi paylaşan tüm (sol, sağ) çiftleri: seçilen klip + bağlıları
    let mut pairs: Vec<(TrackId, ClipId, ClipId)> = Vec::new();
    for id in project.sequence.linked_clips(left) {
        let Some(tr) = project.sequence.track_of_clip(id) else { continue };
        let Some(c) = tr.clip(id) else { continue };
        if c.end() != cut {
            continue;
        }
        if let Some(r) = tr.clips.iter().find(|r| r.start == cut) {
            if tr.locked {
                return Err(EditError::TrackLocked);
            }
            pairs.push((tr.id, id, r.id));
        }
    }
    if pairs.is_empty() {
        return Err(EditError::NotAdjacent);
    }
    let mut lo = Time(i64::MIN);
    let mut hi = Time::MAX;
    for (_, lid, rid) in &pairs {
        let lc = project.sequence.clip(*lid).ok_or(EditError::ClipNotFound)?;
        let rc = project.sequence.clip(*rid).ok_or(EditError::ClipNotFound)?;
        lo = lo.max(lc.start + MIN_CLIP_DURATION);
        hi = hi.min(rc.end() - MIN_CLIP_DURATION);
        if let Some(room) = tail_room(project, lc) {
            hi = hi.min(cut + room);
        }
        if let Some(room) = head_room(project, rc) {
            lo = lo.max(cut - room);
        }
    }
    if lo > hi {
        return Err(EditError::InvalidRange);
    }
    let new_cut = new_cut.clamp_to(lo, hi);
    let delta = new_cut - cut;
    if delta.is_zero() {
        return Ok(());
    }
    for (tid, lid, rid) in pairs {
        let tr = project.sequence.track_mut(tid).ok_or(EditError::TrackNotFound)?;
        for c in &mut tr.clips {
            if c.id == lid {
                if delta.is_positive() {
                    extend_tail(c, delta);
                } else {
                    shorten_tail(c, -delta);
                }
            } else if c.id == rid {
                if delta.is_positive() {
                    shorten_head(c, delta);
                } else {
                    extend_head(c, -delta);
                }
            }
        }
        finish_track(tr);
    }
    normalize(project);
    Ok(())
}

/// Konumu ve süreyi koruyarak kaynakta kaydırır (slip). Bağlı klipler birlikte kayar.
pub fn slip_clip(project: &mut Project, id: ClipId, delta_source: Time) -> EditResult {
    let ids = project.sequence.linked_clips(id);
    // Ortak sınır
    let mut lo = Time(i64::MIN);
    let mut hi = Time::MAX;
    for cid in &ids {
        let c = project.sequence.clip(*cid).ok_or(EditError::ClipNotFound)?;
        if project.sequence.track_of_clip(*cid).is_some_and(|t| t.locked) {
            return Err(EditError::TrackLocked);
        }
        if c.asset().is_none() || c.is_freeze() {
            return Err(EditError::Nothing);
        }
        lo = lo.max(-c.source_in);
        if let Some(max) = c.max_source_duration(project) {
            hi = hi.min(max - c.source_out());
        }
    }
    let d = delta_source.clamp_to(lo, hi);
    if d.is_zero() {
        return Ok(());
    }
    for cid in ids {
        if let Some(c) = project.sequence.clip_mut(cid) {
            c.source_in += d;
        }
    }
    normalize(project);
    Ok(())
}

/// Klibi bitişik komşuları arasında kaydırır (slide): soldaki komşunun sonu ve sağdakinin
/// başı uyarlanır, toplam süre değişmez.
pub fn slide_clip(project: &mut Project, id: ClipId, delta: Time) -> EditResult {
    let ids = project.sequence.linked_clips(id);
    struct Plan {
        track: TrackId,
        clip: ClipId,
        prev: Option<ClipId>,
        next: Option<ClipId>,
    }
    let mut plans = Vec::new();
    let mut lo = Time(i64::MIN);
    let mut hi = Time::MAX;
    for cid in &ids {
        let tr = project.sequence.track_of_clip(*cid).ok_or(EditError::ClipNotFound)?;
        if tr.locked {
            return Err(EditError::TrackLocked);
        }
        let c = tr.clip(*cid).ok_or(EditError::ClipNotFound)?;
        let prev = tr.clips.iter().find(|p| p.end() == c.start);
        let next = tr.clips.iter().find(|n| n.start == c.end());
        // Sola kayma: önceki kısalır, sonraki baştan uzar
        match prev {
            Some(p) => lo = lo.max(-(p.duration - MIN_CLIP_DURATION)),
            None => {
                let gap_start = tr
                    .clips
                    .iter()
                    .filter(|o| o.end() <= c.start)
                    .map(|o| o.end())
                    .max()
                    .unwrap_or(Time::ZERO);
                lo = lo.max(gap_start - c.start);
            }
        }
        if let (Some(n), true) = (next, true) {
            if let Some(room) = head_room(project, n) {
                lo = lo.max(-room);
            }
            hi = hi.min(n.duration - MIN_CLIP_DURATION);
        } else {
            let gap_end = tr.clips.iter().filter(|o| o.start >= c.end()).map(|o| o.start).min();
            if let Some(g) = gap_end {
                hi = hi.min(g - c.end());
            }
        }
        if let Some(p) = prev {
            if let Some(room) = tail_room(project, p) {
                hi = hi.min(room);
            }
        }
        plans.push(Plan {
            track: tr.id,
            clip: *cid,
            prev: prev.map(|p| p.id),
            next: next.map(|n| n.id),
        });
    }
    if lo > hi {
        return Err(EditError::InvalidRange);
    }
    let d = delta.clamp_to(lo, hi);
    if d.is_zero() {
        return Ok(());
    }
    for p in plans {
        let tr = project.sequence.track_mut(p.track).ok_or(EditError::TrackNotFound)?;
        for c in &mut tr.clips {
            if c.id == p.clip {
                c.start += d;
            } else if Some(c.id) == p.prev {
                if d.is_positive() {
                    extend_tail(c, d);
                } else {
                    shorten_tail(c, -d);
                }
            } else if Some(c.id) == p.next {
                if d.is_positive() {
                    shorten_head(c, d);
                } else {
                    extend_head(c, -d);
                }
            }
        }
        finish_track(tr);
    }
    normalize(project);
    Ok(())
}

/// Kenarı sürükleyerek hızı değiştirir (rate stretch): kaynak aralığı sabit kalır.
pub fn rate_stretch(project: &mut Project, id: ClipId, edge: Edge, new_time: Time) -> EditResult {
    let ids = project.sequence.linked_clips(id);
    let c0 = project.sequence.clip(id).ok_or(EditError::ClipNotFound)?.clone();
    if c0.is_freeze() || c0.asset().is_none() {
        return Err(EditError::Nothing);
    }
    // Komşulara taşmadan izin verilen aralık (tüm bağlılar için ortak)
    let mut lo = Time(i64::MIN);
    let mut hi = Time::MAX;
    for cid in &ids {
        let tr = project.sequence.track_of_clip(*cid).ok_or(EditError::ClipNotFound)?;
        if tr.locked {
            return Err(EditError::TrackLocked);
        }
        let (prev, next) = tr.neighbors(*cid);
        let c = tr.clip(*cid).ok_or(EditError::ClipNotFound)?;
        let span = c.source_span();
        // Hız 0.05x–100x arası
        let min_d = span.mul_f64(1.0 / 100.0).max(MIN_CLIP_DURATION);
        let max_d = span.mul_f64(1.0 / 0.05);
        match edge {
            Edge::End => {
                lo = lo.max(c.start + min_d);
                hi = hi.min(c.start + max_d);
                if let Some(n) = next {
                    hi = hi.min(n.start);
                }
            }
            Edge::Start => {
                lo = lo.max(c.end() - max_d).max(Time::ZERO);
                hi = hi.min(c.end() - min_d);
                if let Some(p) = prev {
                    lo = lo.max(p.end());
                }
            }
        }
    }
    if lo > hi {
        return Err(EditError::InvalidRange);
    }
    let t = new_time.clamp_to(lo, hi);
    for cid in ids {
        if let Some(c) = project.sequence.clip_mut(cid) {
            let span = c.source_span();
            let (start, dur) = match edge {
                Edge::End => (c.start, t - c.start),
                Edge::Start => (t, c.end() - t),
            };
            if !dur.is_positive() {
                continue;
            }
            c.speed_ramp = None;
            c.speed = (span.as_seconds() / dur.as_seconds()).clamp(0.01, 100.0);
            c.start = start;
            c.duration = dur;
        }
    }
    normalize(project);
    Ok(())
}

/// Boşluğu kapatarak silmenin senkron kilitli track'lere yayılması: verilen aralık
/// diğer kilitli track'lerde boşsa o track'ler de kaydırılır (içerik asla silinmez).
pub(crate) fn ripple_sync_tracks(project: &mut Project, ranges: &[(Time, Time)], skip: &[TrackId]) {
    let mut ranges = ranges.to_vec();
    ranges.sort_by_key(|r| std::cmp::Reverse(r.0));
    ranges.dedup();
    for tr in project.sequence.tracks_mut() {
        if skip.contains(&tr.id) || tr.locked || !tr.sync_lock {
            continue;
        }
        for (start, dur) in &ranges {
            if tr.is_free(*start, *start + *dur, &[]) {
                for c in &mut tr.clips {
                    if c.start >= *start + *dur {
                        c.start -= *dur;
                    }
                }
            }
        }
        finish_track(tr);
    }
}

/// Bir klibin (ve bağlı kliplerinin) içindeki timeline aralıklarını keser ve boşlukları kapatır.
/// Sessizlik kesme gibi otomatik araçlar için. Aralıklar kesişmemeli; sıralı olmaları gerekmez.
pub fn cut_ranges(
    project: &mut Project,
    clip: ClipId,
    ranges: &[(Time, Time)],
) -> EditResult<usize> {
    let mut rs: Vec<(Time, Time)> = ranges.iter().copied().filter(|(a, b)| b > a).collect();
    // Sondan başa: önceki aralıkların konumu değişmesin
    rs.sort_by_key(|r| std::cmp::Reverse(r.0));
    let mut group = project.sequence.expand_links(&[clip]);
    if group.is_empty() {
        return Err(EditError::ClipNotFound);
    }
    let mut removed = 0;
    for (a, b) in rs {
        // Grubun bu aralıkla kesişen parçaları
        let inside = |p: &Project, g: &[ClipId]| -> Vec<ClipId> {
            g.iter()
                .copied()
                .filter(|id| p.sequence.clip(*id).is_some_and(|c| c.start < b && c.end() > a))
                .collect()
        };
        let hits = inside(project, &group);
        if hits.is_empty() {
            continue;
        }
        for t in [a, b] {
            let at_t: Vec<ClipId> = group
                .iter()
                .copied()
                .filter(|id| project.sequence.clip(*id).is_some_and(|c| c.start < t && c.end() > t))
                .collect();
            if at_t.is_empty() {
                continue;
            }
            if let Ok(created) = crate::edit::split_at(project, &at_t, t) {
                group.extend(created);
            }
        }
        let doomed: Vec<ClipId> = group
            .iter()
            .copied()
            .filter(|id| {
                project
                    .sequence
                    .clip(*id)
                    .is_some_and(|c| c.start >= a - Time(1) && c.end() <= b + Time(1))
            })
            .collect();
        if doomed.is_empty() {
            continue;
        }
        crate::edit::delete_clips(project, &doomed, true)?;
        group.retain(|id| !doomed.contains(id));
        removed += 1;
    }
    Ok(removed)
}
