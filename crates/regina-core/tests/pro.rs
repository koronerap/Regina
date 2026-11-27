//! Profesyonel kurgu işlemleri (pro.rs) testleri.

use regina_core::pro::{self, PlaceMode};
use regina_core::*;
use std::path::PathBuf;

fn project_with_asset(secs: i64) -> (Project, AssetId) {
    let mut p = Project::default();
    let a = MediaAsset {
        id: AssetId::new(),
        name: "test.mp4".into(),
        path: PathBuf::from("test.mp4"),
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
    let id = a.id;
    p.media.push(a);
    (p, id)
}

fn v1(p: &Project) -> TrackId {
    p.sequence.video_tracks[0].id
}

fn a1(p: &Project) -> TrackId {
    p.sequence.audio_tracks[0].id
}

fn a2(p: &Project) -> TrackId {
    p.sequence.audio_tracks[1].id
}

fn place(
    p: &mut Project,
    a: AssetId,
    src: (i64, i64),
    v: bool,
    au: bool,
    at: i64,
    mode: PlaceMode,
) -> Vec<ClipId> {
    let vt = v.then(|| v1(p));
    let at_id = au.then(|| a1(p));
    pro::place_range(
        p,
        a,
        Time::from_secs(src.0),
        Time::from_secs(src.1),
        vt,
        at_id,
        Time::from_secs(at),
        None,
        mode,
    )
    .expect("yerleştir")
}

#[test]
fn insert_ripples_targets_and_sync_locked_tracks() {
    let (mut p, a) = project_with_asset(10);
    let base = place(&mut p, a, (0, 10), true, true, 0, PlaceMode::Overwrite);
    let a2 = a2(&p);
    let music = edit::add_media(&mut p, a, None, Some(a2), Time::from_secs(6)).expect("müzik")[0];
    let ids = place(&mut p, a, (1, 3), true, true, 3, PlaceMode::Insert);
    assert_eq!(ids.len(), 2);
    let v = &p.sequence.video_tracks[0].clips;
    assert_eq!(v.len(), 3, "kesilen klip bölünmeli");
    assert_eq!(v[1].start, Time::from_secs(3));
    assert_eq!(v[1].source_in, Time::from_secs(1));
    assert_eq!(v[2].start, Time::from_secs(5));
    assert_eq!(v[2].source_in, Time::from_secs(3));
    // Senkron kilitli A2 de 2 sn kaydı
    assert_eq!(p.sequence.clip(music).expect("m").start, Time::from_secs(8));
    assert!(p.sequence.clip(base[0]).expect("sol").link.is_some());
    edit::validate(&p).expect("geçerli");
}

#[test]
fn sync_lock_off_keeps_track_in_place() {
    let (mut p, a) = project_with_asset(10);
    place(&mut p, a, (0, 10), true, false, 0, PlaceMode::Overwrite);
    let a2 = a2(&p);
    let music = edit::add_media(&mut p, a, None, Some(a2), Time::from_secs(6)).expect("m")[0];
    p.sequence.track_mut(a2).expect("a2").sync_lock = false;
    place(&mut p, a, (0, 2), true, false, 3, PlaceMode::Insert);
    assert_eq!(p.sequence.clip(music).expect("m").start, Time::from_secs(6));
}

#[test]
fn overwrite_and_four_point_fit() {
    let (mut p, a) = project_with_asset(10);
    place(&mut p, a, (0, 10), true, false, 0, PlaceMode::Overwrite);
    let vt = v1(&p);
    let ids = pro::place_range(
        &mut p,
        a,
        Time::from_secs(2),
        Time::from_secs(6),
        Some(vt),
        None,
        Time::from_secs(4),
        Some(Time::from_secs(2)),
        PlaceMode::Overwrite,
    )
    .expect("üzerine yaz");
    let c = p.sequence.clip(ids[0]).expect("c");
    assert_eq!(c.duration, Time::from_secs(2));
    assert!((c.speed - 2.0).abs() < 1e-9);
    assert_eq!(c.source_out(), Time::from_secs(6));
    assert_eq!(p.sequence.duration(), Time::from_secs(10), "üzerine yazma süreyi değiştirmez");
    edit::validate(&p).expect("geçerli");
}

#[test]
fn roll_moves_cut_within_source_limits() {
    let (mut p, a) = project_with_asset(10);
    let l = place(&mut p, a, (0, 4), true, false, 0, PlaceMode::Overwrite)[0];
    let r = place(&mut p, a, (5, 8), true, false, 4, PlaceMode::Overwrite)[0];
    pro::roll_edit(&mut p, l, Time::from_secs(5)).expect("roll");
    let lc = p.sequence.clip(l).expect("l");
    let rc = p.sequence.clip(r).expect("r");
    assert_eq!(lc.end(), Time::from_secs(5));
    assert_eq!(rc.start, Time::from_secs(5));
    assert_eq!(rc.source_in, Time::from_secs(6));
    assert_eq!(p.sequence.duration(), Time::from_secs(7), "toplam süre değişmez");
    pro::roll_edit(&mut p, l, Time::ZERO).expect("roll geri");
    assert!(p.sequence.clip(l).expect("l").duration >= edit::MIN_CLIP_DURATION);
    edit::validate(&p).expect("geçerli");
}

#[test]
fn slip_changes_only_source() {
    let (mut p, a) = project_with_asset(10);
    let ids = place(&mut p, a, (2, 5), true, true, 1, PlaceMode::Overwrite);
    pro::slip_clip(&mut p, ids[0], Time::from_secs(3)).expect("slip");
    let c = p.sequence.clip(ids[0]).expect("c");
    assert_eq!(
        (c.start, c.duration, c.source_in),
        (Time::from_secs(1), Time::from_secs(3), Time::from_secs(5))
    );
    assert_eq!(p.sequence.clip(ids[1]).expect("ses").source_in, Time::from_secs(5));
    pro::slip_clip(&mut p, ids[0], Time::from_secs(100)).expect("slip");
    assert_eq!(p.sequence.clip(ids[0]).expect("c").source_out(), Time::from_secs(10));
    edit::validate(&p).expect("geçerli");
}

#[test]
fn slide_adjusts_neighbors() {
    let (mut p, a) = project_with_asset(10);
    let l = place(&mut p, a, (0, 3), true, false, 0, PlaceMode::Overwrite)[0];
    let m = place(&mut p, a, (3, 5), true, false, 3, PlaceMode::Overwrite)[0];
    let r = place(&mut p, a, (5, 8), true, false, 5, PlaceMode::Overwrite)[0];
    pro::slide_clip(&mut p, m, Time::from_secs(1)).expect("slide");
    assert_eq!(p.sequence.clip(l).expect("l").end(), Time::from_secs(4));
    assert_eq!(p.sequence.clip(m).expect("m").start, Time::from_secs(4));
    let rc = p.sequence.clip(r).expect("r");
    assert_eq!((rc.start, rc.source_in), (Time::from_secs(6), Time::from_secs(6)));
    assert_eq!(p.sequence.duration(), Time::from_secs(8));
    edit::validate(&p).expect("geçerli");
}

#[test]
fn rate_stretch_keeps_source_range() {
    let (mut p, a) = project_with_asset(10);
    let ids = place(&mut p, a, (0, 10), true, true, 0, PlaceMode::Overwrite);
    pro::rate_stretch(&mut p, ids[0], edit::Edge::End, Time::from_secs(5)).expect("ger");
    let c = p.sequence.clip(ids[0]).expect("c");
    assert_eq!(c.duration, Time::from_secs(5));
    assert!((c.speed - 2.0).abs() < 1e-6);
    assert_eq!(c.source_out(), Time::from_secs(10));
    assert_eq!(p.sequence.clip(ids[1]).expect("ses").duration, Time::from_secs(5));
    edit::validate(&p).expect("geçerli");
}

#[test]
fn ripple_delete_shifts_sync_locked_only_when_free() {
    let (mut p, a) = project_with_asset(4);
    let vt = v1(&p);
    let first = edit::add_media(&mut p, a, Some(vt), None, Time::ZERO).expect("1");
    edit::add_media(&mut p, a, Some(vt), None, Time::from_secs(4)).expect("2");
    let a2 = a2(&p);
    let m = edit::add_media(&mut p, a, None, Some(a2), Time::from_secs(8)).expect("m")[0];
    edit::delete_clips(&mut p, &first, true).expect("sil");
    assert_eq!(p.sequence.clip(m).expect("m").start, Time::from_secs(4));

    // Silinen aralığı başka bir track'te içerik dolduruyorsa o track'e dokunulmaz
    let (mut p, a) = project_with_asset(4);
    let vt = v1(&p);
    let at = a1(&p);
    let only_video = edit::add_media(&mut p, a, Some(vt), None, Time::ZERO).expect("v");
    let blocker = edit::add_media(&mut p, a, None, Some(at), Time::from_secs(1)).expect("b")[0];
    edit::delete_clips(&mut p, &only_video, true).expect("sil");
    assert_eq!(p.sequence.clip(blocker).expect("b").start, Time::from_secs(1));
}

#[test]
fn cut_ranges_removes_silences_from_linked_clips() {
    let (mut p, a) = project_with_asset(10);
    let ids = place(&mut p, a, (0, 10), true, true, 0, PlaceMode::Overwrite);
    let n = pro::cut_ranges(
        &mut p,
        ids[1],
        &[(Time::from_secs(2), Time::from_secs(3)), (Time::from_secs(6), Time::from_secs(8))],
    )
    .expect("kes");
    assert_eq!(n, 2);
    let v = &p.sequence.video_tracks[0].clips;
    let au = &p.sequence.audio_tracks[0].clips;
    assert_eq!(v.len(), 3);
    assert_eq!(au.len(), 3);
    assert_eq!(p.sequence.duration(), Time::from_secs(7), "3 sn kesildi");
    // Parçalar: kaynak 0-2, 3-6, 8-10
    let src: Vec<(i64, i64)> = v
        .iter()
        .map(|c| (c.source_in.as_seconds() as i64, c.source_out().as_seconds() as i64))
        .collect();
    assert_eq!(src, vec![(0, 2), (3, 6), (8, 10)]);
    assert!(
        v.iter()
            .zip(au.iter())
            .all(|(x, y)| x.start == y.start && x.link.is_some() && x.link == y.link)
    );
    edit::validate(&p).expect("geçerli");
}
