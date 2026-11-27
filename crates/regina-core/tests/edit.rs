use proptest::prelude::*;
use regina_core::edit::{self, Edge};
use regina_core::history::History;
use regina_core::*;
use std::path::PathBuf;

fn asset(secs: i64, kind: MediaKind) -> MediaAsset {
    MediaAsset {
        id: AssetId::new(),
        name: "test.mp4".into(),
        path: PathBuf::from("test.mp4"),
        relative_path: None,
        kind,
        duration: if kind == MediaKind::Image { None } else { Some(Time::from_secs(secs)) },
        video: (kind != MediaKind::Audio).then(|| VideoInfo {
            width: 1920,
            height: 1080,
            fps: Rational::FPS_30,
            codec: "h264".into(),
            pixel_format: "yuv420p".into(),
            rotation: 0,
            has_alpha: false,
            variable_fps: false,
        }),
        audio: (kind != MediaKind::Image).then(|| AudioInfo {
            sample_rate: 48_000,
            channels: 2,
            codec: "aac".into(),
        }),
        file_size: 0,
        proxy: None,
        cursor_track: None,
        missing: false,
    }
}

fn project_with_asset(secs: i64) -> (Project, AssetId) {
    let mut p = Project::default();
    let a = asset(secs, MediaKind::Video);
    let id = a.id;
    p.media.push(a);
    (p, id)
}

fn add(
    p: &mut Project,
    a: AssetId,
    video: bool,
    audio: bool,
    at: Time,
) -> edit::EditResult<Vec<ClipId>> {
    let vt = video.then(|| v1(p));
    let at_ = audio.then(|| a1(p));
    edit::add_media(p, a, vt, at_, at)
}

fn v1(p: &Project) -> TrackId {
    p.sequence.video_tracks[0].id
}
fn a1(p: &Project) -> TrackId {
    p.sequence.audio_tracks[0].id
}

#[test]
fn add_media_creates_linked_pair() {
    let (mut p, a) = project_with_asset(10);
    let ids = add(&mut p, a, true, true, Time::ZERO).expect("ekle");
    assert_eq!(ids.len(), 2);
    let c0 = p.sequence.clip(ids[0]).expect("video");
    let c1 = p.sequence.clip(ids[1]).expect("ses");
    assert!(c0.link.is_some());
    assert_eq!(c0.link, c1.link);
    assert_eq!(c0.duration, Time::from_secs(10));
    edit::validate(&p).expect("geçerli");
}

#[test]
fn split_keeps_source_continuity() {
    let (mut p, a) = project_with_asset(10);
    let ids = add(&mut p, a, true, true, Time::ZERO).expect("ekle");
    let right = edit::split_at(&mut p, &[ids[0]], Time::from_secs(4)).expect("böl");
    assert_eq!(right.len(), 2, "bağlı ses de bölünmeli");
    let r = p.sequence.clip(right[0]).expect("sağ");
    assert_eq!(r.start, Time::from_secs(4));
    assert_eq!(r.source_in, Time::from_secs(4));
    assert_eq!(r.duration, Time::from_secs(6));
    let l = p.sequence.clip(ids[0]).expect("sol");
    assert_eq!(l.duration, Time::from_secs(4));
    // Sağ parçalar birbirine bağlı, sol parçalardan ayrı grup
    let r2 = p.sequence.clip(right[1]).expect("sağ ses");
    assert_eq!(r.link, r2.link);
    assert_ne!(r.link, l.link);
    edit::validate(&p).expect("geçerli");
}

#[test]
fn overwrite_trims_underlying_clip() {
    let (mut p, a) = project_with_asset(10);
    let vt = v1(&p);
    edit::add_media(&mut p, a, Some(vt), None, Time::ZERO).expect("ekle");
    edit::add_media(&mut p, a, Some(vt), None, Time::from_secs(3)).expect("ekle 2");
    let clips = &p.sequence.video_tracks[0].clips;
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0].duration, Time::from_secs(3));
    assert_eq!(clips[1].start, Time::from_secs(3));
    edit::validate(&p).expect("geçerli");
}

#[test]
fn overwrite_in_middle_splits() {
    let (mut p, a) = project_with_asset(10);
    let vt = v1(&p);
    edit::add_media(&mut p, a, Some(vt), None, Time::ZERO).expect("ekle");
    let mut small =
        Clip::new("renk", ClipSource::Color(Color::WHITE), Time::from_secs(2), Time::from_secs(2));
    small.id = ClipId::new();
    edit::insert_clip(&mut p, vt, small).expect("renk ekle");
    let clips = &p.sequence.video_tracks[0].clips;
    assert_eq!(clips.len(), 3);
    assert_eq!(clips[2].start, Time::from_secs(4));
    assert_eq!(clips[2].source_in, Time::from_secs(4));
    edit::validate(&p).expect("geçerli");
}

#[test]
fn trim_respects_source_bounds() {
    let (mut p, a) = project_with_asset(10);
    let ids = add(&mut p, a, true, true, Time::from_secs(5)).expect("ekle");
    // Sonu uzatmaya çalış: kaynak 10 sn, uzatılamaz
    edit::trim_clip(&mut p, ids[0], Edge::End, Time::from_secs(30), false).expect("kırp");
    assert_eq!(p.sequence.clip(ids[0]).expect("c").duration, Time::from_secs(10));
    // Başı ileri al
    edit::trim_clip(&mut p, ids[0], Edge::Start, Time::from_secs(7), false).expect("kırp");
    let c = p.sequence.clip(ids[0]).expect("c");
    assert_eq!(c.start, Time::from_secs(7));
    assert_eq!(c.source_in, Time::from_secs(2));
    // Bağlı ses de kırpılmış olmalı
    let s = p.sequence.clip(ids[1]).expect("s");
    assert_eq!(s.start, Time::from_secs(7));
    // Başı geri uzat: en fazla kaynak başına kadar
    edit::trim_clip(&mut p, ids[0], Edge::Start, Time::ZERO, false).expect("kırp");
    let c = p.sequence.clip(ids[0]).expect("c");
    assert_eq!(c.start, Time::from_secs(5));
    assert_eq!(c.source_in, Time::ZERO);
    edit::validate(&p).expect("geçerli");
}

#[test]
fn ripple_delete_closes_gap() {
    let (mut p, a) = project_with_asset(5);
    let vt = v1(&p);
    let first = edit::add_media(&mut p, a, Some(vt), None, Time::ZERO).expect("1");
    edit::add_media(&mut p, a, Some(vt), None, Time::from_secs(5)).expect("2");
    edit::delete_clips(&mut p, &first, true).expect("sil");
    let clips = &p.sequence.video_tracks[0].clips;
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].start, Time::ZERO);
}

#[test]
fn move_between_tracks() {
    let (mut p, a) = project_with_asset(5);
    edit::add_track(&mut p, TrackKind::Video);
    let ids = add(&mut p, a, true, true, Time::ZERO).expect("ekle");
    edit::move_clips(&mut p, &[ids[0]], Time::from_secs(2), Some((TrackKind::Video, 1)))
        .expect("taşı");
    assert!(p.sequence.video_tracks[0].clips.is_empty());
    assert_eq!(p.sequence.video_tracks[1].clips[0].start, Time::from_secs(2));
    // Bağlı ses zamanda taşındı ama track değiştirmedi
    assert_eq!(p.sequence.audio_tracks[0].clips[0].start, Time::from_secs(2));
}

#[test]
fn transitions_follow_split_and_are_cleaned() {
    let (mut p, a) = project_with_asset(5);
    let vt = v1(&p);
    let c1 = edit::add_media(&mut p, a, Some(vt), None, Time::ZERO).expect("1")[0];
    let c2 = edit::add_media(&mut p, a, Some(vt), None, Time::from_secs(5)).expect("2")[0];
    edit::add_transition(&mut p, c1, c2, TransitionKind::Dissolve, Time::from_secs(1))
        .expect("geçiş");
    // Soldaki klibi ortadan böl: geçiş sağ parçaya geçmeli
    let right = edit::split_at(&mut p, &[c1], Time::from_secs(2)).expect("böl")[0];
    let tr = &p.sequence.video_tracks[0].transitions;
    assert_eq!(tr.len(), 1);
    assert_eq!(tr[0].left, right);
    // Sağ klibi taşı: geçiş silinmeli
    edit::move_clips(&mut p, &[c2], Time::from_secs(3), None).expect("taşı");
    assert!(p.sequence.video_tracks[0].transitions.is_empty());
    edit::validate(&p).expect("geçerli");
}

#[test]
fn magnetic_main_track_compacts() {
    let (mut p, a) = project_with_asset(5);
    p.sequence.magnetic_main_track = true;
    let vt = v1(&p);
    let first = add(&mut p, a, true, true, Time::ZERO).expect("1");
    edit::add_media(&mut p, a, Some(vt), None, Time::from_secs(10)).expect("2");
    // Boşluk kapanmış olmalı
    assert_eq!(p.sequence.video_tracks[0].clips[1].start, Time::from_secs(5));
    edit::delete_clips(&mut p, &first, false).expect("sil");
    assert_eq!(p.sequence.video_tracks[0].clips[0].start, Time::ZERO);
}

#[test]
fn reorder_main_track_inserts_between() {
    let (mut p, a) = project_with_asset(2);
    p.sequence.magnetic_main_track = true;
    let c1 = add(&mut p, a, true, true, Time::ZERO).expect("1");
    let c2 = add(&mut p, a, true, true, Time::from_secs(2)).expect("2");
    let c3 = add(&mut p, a, true, true, Time::from_secs(4)).expect("3");
    // Üçüncüyü başa taşı
    edit::reorder_main_track(&mut p, &[c3[0]], Time::from_millis(100)).expect("sırala");
    let v: Vec<ClipId> = p.sequence.video_tracks[0].clips.iter().map(|c| c.id).collect();
    assert_eq!(v, vec![c3[0], c1[0], c2[0]]);
    // Bağlı ses de birlikte taşındı
    assert_eq!(p.sequence.clip(c3[1]).expect("ses").start, Time::ZERO);
    edit::validate(&p).expect("geçerli");
}

#[test]
fn speed_change_scales_duration() {
    let (mut p, a) = project_with_asset(10);
    let ids = add(&mut p, a, true, false, Time::ZERO).expect("ekle");
    edit::set_clip_speed(&mut p, ids[0], 2.0).expect("hız");
    let c = p.sequence.clip(ids[0]).expect("c");
    assert_eq!(c.duration, Time::from_secs(5));
    assert_eq!(c.source_out(), Time::from_secs(10));
    assert_eq!(c.source_time_at(Time::from_secs(1)), Time::from_secs(2));
    edit::validate(&p).expect("geçerli");
}

#[test]
fn speed_ramp_keeps_source_range_and_continuity() {
    let (mut p, a) = project_with_asset(10);
    let ids = add(&mut p, a, true, true, Time::ZERO).expect("ekle");
    edit::set_speed_ramp(&mut p, ids[0], Some(edit::RampPreset::Montage)).expect("rampa");
    let c = p.sequence.clip(ids[0]).expect("c").clone();
    assert!(c.speed_ramp.is_some());
    // Kaynak aralığı korunur (10 sn), süre ortalama hıza göre uzar
    assert!((c.source_span().as_seconds() - 10.0).abs() < 0.02, "{:?}", c.source_span());
    assert!(c.duration > Time::from_secs(10));
    // Bağlı ses de aynı rampayı alır
    let s = p.sequence.clip(ids[1]).expect("ses");
    assert_eq!(s.duration, c.duration);
    // Kaynak zamanı tekdüze artar
    let mut prev = Time(-1);
    for i in 0..=50 {
        let t = Time(c.duration.0 / 50 * i);
        let st = c.source_time_at(t);
        assert!(st >= prev);
        prev = st;
    }
    // Bölünce iki parça kaynakta kesintisiz devam eder
    let mid = c.start + c.duration / 2;
    let src_mid = c.source_time_at(mid);
    let right = edit::split_at(&mut p, &[ids[0]], mid).expect("böl");
    let r = p.sequence.clip(right[0]).expect("sağ");
    assert!((r.source_in - src_mid).abs() < Time::from_millis(2));
    edit::validate(&p).expect("geçerli");
    // Rampayı kaldır: sabit hıza döner
    edit::set_speed_ramp(&mut p, ids[0], None).expect("kaldır");
    assert!(p.sequence.clip(ids[0]).expect("c").speed_ramp.is_none());
    edit::validate(&p).expect("geçerli");
}

#[test]
fn freeze_frame_inserts_still() {
    let (mut p, a) = project_with_asset(10);
    let ids = add(&mut p, a, true, false, Time::ZERO).expect("ekle");
    let f = edit::insert_freeze_frame(&mut p, ids[0], Time::from_secs(4), Time::from_secs(2))
        .expect("dondur");
    let fc = p.sequence.clip(f).expect("f");
    assert!(fc.is_freeze());
    assert_eq!(fc.source_time_at(Time::from_secs(5)), Time::from_secs(4));
    let clips = &p.sequence.video_tracks[0].clips;
    assert_eq!(clips.len(), 3);
    assert_eq!(clips[2].start, Time::from_secs(6));
    assert_eq!(clips[2].source_in, Time::from_secs(4));
    edit::validate(&p).expect("geçerli");
}

#[test]
fn reverse_clip_maps_backwards() {
    let (mut p, a) = project_with_asset(10);
    let ids = add(&mut p, a, true, false, Time::ZERO).expect("ekle");
    p.sequence.clip_mut(ids[0]).expect("c").reverse = true;
    let c = p.sequence.clip(ids[0]).expect("c");
    assert!(c.source_time_at(Time::ZERO) > Time::from_millis(9_999));
    assert!(c.source_time_at(Time::from_secs(9)) < Time::from_millis(1_001));
}

#[test]
fn paste_creates_new_ids() {
    let (mut p, a) = project_with_asset(3);
    let ids = add(&mut p, a, true, true, Time::ZERO).expect("ekle");
    let items = edit::copy_clips(&p, &ids[..1]);
    assert_eq!(items.len(), 2, "bağlı ses de kopyalanmalı");
    let new_ids = edit::paste_clips(&mut p, &items, Time::from_secs(10)).expect("yapıştır");
    assert_eq!(new_ids.len(), 2);
    assert!(!new_ids.contains(&ids[0]));
    let c = p.sequence.clip(new_ids[0]).expect("c");
    assert_eq!(c.start, Time::from_secs(10));
    edit::validate(&p).expect("geçerli");
}

// ---------------------------------------------------------------------------
// Özellik tabanlı testler: rastgele komut dizileri
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Op {
    Add { secs: i64, track: usize },
    Split { secs: i64 },
    Move { clip: usize, delta_ms: i64, shift: i32 },
    Trim { clip: usize, start: bool, secs: i64 },
    Delete { clip: usize, ripple: bool },
    Speed { clip: usize, speed: f64 },
    Transition { track: usize },
    Ramp { clip: usize, preset: usize },
    Tool { clip: usize, ms: i64, tool: usize },
    Place { at: i64, len: i64, insert: bool },
    Undo,
    Redo,
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0i64..30, 0usize..3).prop_map(|(secs, track)| Op::Add { secs, track }),
        (0i64..40).prop_map(|secs| Op::Split { secs }),
        (0usize..20, -10_000i64..10_000, -1i32..2).prop_map(|(clip, delta_ms, shift)| Op::Move {
            clip,
            delta_ms,
            shift
        }),
        (0usize..20, any::<bool>(), 0i64..40).prop_map(|(clip, start, secs)| Op::Trim {
            clip,
            start,
            secs
        }),
        (0usize..20, any::<bool>()).prop_map(|(clip, ripple)| Op::Delete { clip, ripple }),
        (0usize..20, prop_oneof![Just(0.0), 0.25f64..4.0])
            .prop_map(|(clip, speed)| Op::Speed { clip, speed }),
        (0usize..2).prop_map(|track| Op::Transition { track }),
        (0usize..20, 0usize..5).prop_map(|(clip, preset)| Op::Ramp { clip, preset }),
        (0usize..20, -3000i64..3000, 0usize..4).prop_map(|(clip, ms, tool)| Op::Tool {
            clip,
            ms,
            tool
        }),
        (0i64..20, 0i64..6, any::<bool>()).prop_map(|(at, len, insert)| Op::Place {
            at,
            len,
            insert
        }),
        Just(Op::Undo),
        Just(Op::Redo),
    ]
}

fn nth_clip(p: &Project, n: usize) -> Option<ClipId> {
    let all: Vec<ClipId> = p.sequence.all_clips().map(|c| c.id).collect();
    if all.is_empty() { None } else { Some(all[n % all.len()]) }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn random_edits_keep_invariants(ops in prop::collection::vec(op_strategy(), 1..40), magnetic in any::<bool>()) {
        let (mut p, a) = project_with_asset(8);
        p.sequence.magnetic_main_track = magnetic;
        edit::add_track(&mut p, TrackKind::Video);
        let mut h = History::default();
        for op in ops {
            let before = p.clone();
            let changed = match op {
                Op::Add { secs, track } => {
                    let vt = p.sequence.video_tracks[track % 2].id;
                    let at = p.sequence.audio_tracks[track % 2].id;
                    edit::add_media(&mut p, a, Some(vt), Some(at), Time::from_secs(secs)).is_ok()
                }
                Op::Split { secs } => edit::split_at(&mut p, &[], Time::from_secs(secs)).is_ok(),
                Op::Move { clip, delta_ms, shift } => match nth_clip(&p, clip) {
                    Some(id) => edit::move_clips(&mut p, &[id], Time::from_millis(delta_ms), Some((TrackKind::Video, shift))).is_ok(),
                    None => false,
                },
                Op::Trim { clip, start, secs } => match nth_clip(&p, clip) {
                    Some(id) => edit::trim_clip(&mut p, id, if start { Edge::Start } else { Edge::End }, Time::from_secs(secs), false).is_ok(),
                    None => false,
                },
                Op::Delete { clip, ripple } => match nth_clip(&p, clip) {
                    Some(id) => edit::delete_clips(&mut p, &[id], ripple).is_ok(),
                    None => false,
                },
                Op::Speed { clip, speed } => match nth_clip(&p, clip) {
                    Some(id) => edit::set_clip_speed(&mut p, id, speed).is_ok(),
                    None => false,
                },
                Op::Transition { track } => {
                    let tr = &p.sequence.video_tracks[track % 2];
                    let pair = tr.clips.windows(2).find(|w| w[0].end() == w[1].start).map(|w| (w[0].id, w[1].id));
                    match pair {
                        Some((l, r)) => edit::add_transition(&mut p, l, r, TransitionKind::Dissolve, Time::from_secs(1)).is_ok(),
                        None => false,
                    }
                }
                Op::Ramp { clip, preset } => match nth_clip(&p, clip) {
                    Some(id) => edit::set_speed_ramp(&mut p, id, edit::RampPreset::ALL.get(preset).copied()).is_ok(),
                    None => false,
                },
                Op::Tool { clip, ms, tool } => match nth_clip(&p, clip) {
                    Some(id) => {
                        let d = Time::from_millis(ms);
                        let c = p.sequence.clip(id).cloned();
                        match (tool, c) {
                            (0, Some(c)) => regina_core::pro::roll_edit(&mut p, id, c.end() + d).is_ok(),
                            (1, _) => regina_core::pro::slip_clip(&mut p, id, d).is_ok(),
                            (2, _) => regina_core::pro::slide_clip(&mut p, id, d).is_ok(),
                            (_, Some(c)) => regina_core::pro::rate_stretch(&mut p, id, edit::Edge::End, c.end() + d).is_ok(),
                            _ => false,
                        }
                    }
                    None => false,
                },
                Op::Place { at, len, insert } => {
                    let vt = p.sequence.video_tracks[0].id;
                    let at_id = p.sequence.audio_tracks[0].id;
                    let mode = if insert { regina_core::pro::PlaceMode::Insert } else { regina_core::pro::PlaceMode::Overwrite };
                    regina_core::pro::place_range(&mut p, a, Time::from_secs(len), Time::from_secs(len + 2), Some(vt), Some(at_id), Time::from_secs(at), None, mode).is_ok()
                }
                Op::Undo => { h.undo(&mut p); false }
                Op::Redo => { h.redo(&mut p); false }
            };
            if changed {
                h.record(&before, "işlem");
            }
            prop_assert!(edit::validate(&p).is_ok(), "{:?}", edit::validate(&p));
        }
        // Tümünü geri al → başlangıç durumu
        while h.undo(&mut p).is_some() {}
        prop_assert!(p.sequence.all_clips().next().is_none());
    }
}
