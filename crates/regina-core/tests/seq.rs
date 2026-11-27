//! Sekans işlemleri (seq.rs) testleri: iç içe sekans, multicam, açı değiştirme.

use regina_core::seq;
use regina_core::*;
use std::path::PathBuf;

fn asset(p: &mut Project, secs: i64) -> AssetId {
    let a = MediaAsset {
        id: AssetId::new(),
        name: "k.mp4".into(),
        path: PathBuf::from("k.mp4"),
        relative_path: None,
        kind: MediaKind::Video,
        duration: Some(Time::from_secs(secs)),
        video: Some(VideoInfo {
            width: 1280,
            height: 720,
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
    id
}

#[test]
fn nest_moves_clips_into_new_sequence() {
    let mut p = Project::default();
    let a = asset(&mut p, 10);
    let v1 = p.sequence.video_tracks[0].id;
    let a1 = p.sequence.audio_tracks[0].id;
    let first = edit::add_media(&mut p, a, Some(v1), Some(a1), Time::from_secs(2)).expect("1");
    let v2 = edit::add_track(&mut p, TrackKind::Video);
    let title = Clip::new(
        "Başlık",
        ClipSource::Text(TextData::default()),
        Time::from_secs(3),
        Time::from_secs(2),
    );
    let title_id = title.id;
    p.sequence.track_mut(v2).expect("v2").clips.push(title);
    edit::normalize(&mut p);

    let mut ids = first.clone();
    ids.push(title_id);
    let (sid, nested) = seq::nest_clips(&mut p, &ids, "İç").expect("nest");
    assert_eq!(nested.len(), 2, "görüntü + ses");
    let n = p.sequence.clip(nested[0]).expect("n");
    assert_eq!(n.start, Time::from_secs(2));
    assert_eq!(n.duration, Time::from_secs(10));
    assert_eq!(n.nested(), Some(sid));
    assert!(p.sequence.clip(title_id).is_none(), "başlık taşındı");
    let inner = p.sequence_by_id(sid).expect("sekans");
    assert_eq!(inner.video_tracks.len(), 2);
    assert_eq!(inner.video_tracks[1].clips[0].start, Time::from_secs(1), "göreli konum korunur");
    assert_eq!(inner.duration(), Time::from_secs(10));
    edit::validate(&p).expect("geçerli");

    // Kendini içeremez
    let main_id = p.sequence.id;
    assert!(seq::place_sequence(&mut p, main_id, Some(v1), None, Time::ZERO).is_err());
    // Etkin sekans değiştirilebilir ve geri dönülebilir
    let main = p.sequence.id;
    assert!(p.switch_sequence(sid));
    assert_eq!(p.sequence.id, sid);
    assert!(seq::contains_sequence(&p, main, sid));
    let inner_v1 = p.sequence.video_tracks[0].id;
    assert!(seq::place_sequence(&mut p, main, Some(inner_v1), None, Time::ZERO).is_err(), "döngü");
    assert!(p.switch_sequence(main));
}

#[test]
fn place_and_delete_sequence() {
    let mut p = Project::default();
    let a = asset(&mut p, 4);
    let name = seq::unique_sequence_name(&p, "Sekans 1");
    let sid = seq::new_sequence(&mut p, name);
    assert_eq!(p.sequence_by_id(sid).expect("s").name, "Sekans 1 2");
    // Boş sekans yerleştirilemez
    let v1 = p.sequence.video_tracks[0].id;
    assert!(seq::place_sequence(&mut p, sid, Some(v1), None, Time::ZERO).is_err());
    p.switch_sequence(sid);
    let sv1 = p.sequence.video_tracks[0].id;
    edit::add_media(&mut p, a, Some(sv1), None, Time::ZERO).expect("ekle");
    let main = p.sequences[0].id;
    p.switch_sequence(main);
    let ids =
        seq::place_sequence(&mut p, sid, Some(v1), None, Time::from_secs(1)).expect("yerleştir");
    assert_eq!(ids.len(), 1);
    assert_eq!(p.sequence.clip(ids[0]).expect("c").duration, Time::from_secs(4));
    assert!(p.asset_in_use(a), "iç sekanstaki kullanım sayılır");
    seq::delete_sequence(&mut p, sid).expect("sil");
    assert!(p.sequence.clip(ids[0]).is_none(), "kullanan klip de silinir");
    assert!(p.sequence_by_id(sid).is_none());
}

#[test]
fn multicam_and_angle_switching() {
    let mut p = Project::default();
    let a = asset(&mut p, 10);
    let b = asset(&mut p, 10);
    let v1 = p.sequence.video_tracks[0].id;
    let a1 = p.sequence.audio_tracks[0].id;
    let (sid, ids) = seq::create_multicam(
        &mut p,
        &[(a, Time::ZERO), (b, Time::from_secs(1))],
        "Çoklu",
        v1,
        Some(a1),
        Time::ZERO,
    )
    .expect("multicam");
    let mc = p.sequence_by_id(sid).expect("s");
    assert_eq!(mc.video_tracks.len(), 2);
    assert_eq!(mc.video_tracks[1].clips[0].start, Time::from_secs(1), "ofset uygulanır");
    assert_eq!(mc.duration(), Time::from_secs(11));
    let video = ids[0];
    let right = seq::switch_angle(&mut p, video, Time::from_secs(4), 1).expect("açı");
    let rc = p.sequence.clip(right).expect("sağ");
    assert!(matches!(rc.source, ClipSource::Nested { angle: Some(1), .. }));
    assert_eq!(rc.start, Time::from_secs(4));
    assert_eq!(rc.source_in, Time::from_secs(4));
    let lc = p.sequence.clip(video).expect("sol");
    assert!(matches!(lc.source, ClipSource::Nested { angle: Some(0), .. }));
    // Ses bölünmez
    assert_eq!(p.sequence.audio_tracks[0].clips.len(), 1);
    // Geçersiz açı
    assert!(seq::switch_angle(&mut p, video, Time::from_secs(1), 5).is_err());
    // Başta: tüm klibin açısı değişir
    let same = seq::switch_angle(&mut p, video, Time::ZERO, 1).expect("baş");
    assert_eq!(same, video);
    edit::validate(&p).expect("geçerli");
}

#[test]
fn sync_offsets_find_shift() {
    // 100 Hz zarf; ikinci açı 0.3 sn geç başlıyor
    let base: Vec<f32> =
        (0..1000).map(|i| ((i as f32 * 0.37).sin() * (i as f32 * 0.051).cos()).abs()).collect();
    let mut shifted = vec![0.0f32; 30];
    shifted.extend_from_slice(&base[..970]);
    let off = seq::sync_offsets(&[base, shifted], 100.0, 2.0);
    assert_eq!(off.len(), 2);
    assert!((off[1] + 0.3).abs() < 0.011, "{off:?}");
}

#[test]
fn nested_project_roundtrip() {
    let mut p = Project::default();
    let a = asset(&mut p, 5);
    let v1 = p.sequence.video_tracks[0].id;
    let ids = edit::add_media(&mut p, a, Some(v1), None, Time::ZERO).expect("e");
    let (sid, _) = seq::nest_clips(&mut p, &ids, "N").expect("n");
    if let Some(c) = p.sequence.video_tracks[0].clips.first_mut() {
        c.masks.push(Mask::new(MaskKind::Ellipse));
    }
    let json = project_file::to_json(&p, None).expect("json");
    let back = project_file::from_json(&json, None).expect("geri");
    assert_eq!(back.sequences.len(), 1);
    assert_eq!(back.sequences[0].id, sid);
    assert_eq!(back.sequence.video_tracks[0].clips[0].masks.len(), 1);
}

#[test]
fn duplicate_sequence_gets_fresh_ids() {
    let mut p = Project::default();
    let a = asset(&mut p, 5);
    let v1 = p.sequence.video_tracks[0].id;
    let a1 = p.sequence.audio_tracks[0].id;
    let c1 = edit::add_media(&mut p, a, Some(v1), Some(a1), Time::ZERO).expect("1");
    let c2 = edit::add_media(&mut p, a, Some(v1), Some(a1), Time::from_secs(5)).expect("2");
    edit::add_transition(&mut p, c1[0], c2[0], TransitionKind::Dissolve, Time::from_secs(1))
        .expect("geçiş");
    let src = p.sequence.id;
    let dup = seq::duplicate_sequence(&mut p, src, "Kopya").expect("çoğalt");
    let d = p.sequence_by_id(dup).expect("kopya");
    assert_eq!(d.name, "Kopya");
    let ids: Vec<ClipId> = d.all_clips().map(|c| c.id).collect();
    assert_eq!(ids.len(), 4, "iki görüntü + iki ses");
    assert!(c1.iter().chain(&c2).all(|id| !ids.contains(id)), "yeni klip kimlikleri");
    let tr = &d.video_tracks[0].transitions[0];
    assert!(ids.contains(&tr.left) && ids.contains(&tr.right), "geçiş yeni kliplere bağlı");
    assert_ne!(d.video_tracks[0].id, v1);
    // Bağlar kopyada kendi içinde korunur, özgün bağlarla karışmaz
    let orig_link = p.sequence.clip(c1[0]).and_then(|c| c.link);
    let dup_links: Vec<_> = d.all_clips().filter_map(|c| c.link).collect();
    assert_eq!(dup_links.len(), 4);
    assert!(!dup_links.contains(&orig_link.expect("bağ")));
}
