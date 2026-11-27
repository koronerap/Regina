use regina_audio::Mixer;
use regina_core::*;
use regina_media::audio::{PcmFile, write_pcm_file};
use std::collections::HashMap;
use std::sync::Arc;

fn setup(seconds: u32, value: f32) -> (Project, AssetId, HashMap<AssetId, Arc<PcmFile>>) {
    let dir = std::env::temp_dir().join("regina-mixer-test");
    std::fs::create_dir_all(&dir).expect("klasör");
    let path = dir.join(format!("dc_{seconds}_{value}.pcm"));
    let samples = vec![value; (48_000 * seconds * 2) as usize];
    write_pcm_file(&path, 48_000, &samples).expect("yaz");
    let pcm = Arc::new(PcmFile::open(&path).expect("aç"));
    let mut p = Project::default();
    let id = AssetId::new();
    p.media.push(MediaAsset {
        id,
        name: "a".into(),
        path: path.clone(),
        relative_path: None,
        kind: MediaKind::Audio,
        duration: Some(Time::from_secs(seconds as i64)),
        video: None,
        audio: Some(AudioInfo { sample_rate: 48_000, channels: 2, codec: "pcm".into() }),
        file_size: 0,
        proxy: None,
        cursor_track: None,
        missing: false,
    });
    let mut map = HashMap::new();
    map.insert(id, pcm);
    (p, id, map)
}

#[test]
fn mixes_clip_with_volume() {
    let (mut p, a, src) = setup(2, 0.25);
    let at = p.sequence.audio_tracks[0].id;
    let ids = edit::add_media(&mut p, a, None, Some(at), Time::ZERO).expect("ekle");
    let mut m = Mixer::new();
    let mut buf = vec![0f32; 480 * 2];
    m.mix(&p, &src, Time::from_millis(500), &mut buf, 48_000);
    assert!((buf[100] - 0.25).abs() < 1e-3, "{}", buf[100]);
    // -6 dB
    p.sequence.clip_mut(ids[0]).expect("c").volume_db = Animatable::constant(-6.0206);
    m.mix(&p, &src, Time::from_millis(500), &mut buf, 48_000);
    assert!((buf[100] - 0.125).abs() < 1e-3, "{}", buf[100]);
    // Sessiz track
    p.sequence.audio_tracks[0].muted = true;
    m.mix(&p, &src, Time::from_millis(500), &mut buf, 48_000);
    assert_eq!(buf[100], 0.0);
}

#[test]
fn outside_clip_is_silent_and_fades_apply() {
    let (mut p, a, src) = setup(2, 0.5);
    let at = p.sequence.audio_tracks[0].id;
    let ids = edit::add_media(&mut p, a, None, Some(at), Time::from_secs(1)).expect("ekle");
    p.sequence.clip_mut(ids[0]).expect("c").fade_in = Time::from_secs(1);
    let mut m = Mixer::new();
    let mut buf = vec![0f32; 64 * 2];
    m.mix(&p, &src, Time::from_millis(500), &mut buf, 48_000);
    assert!(buf.iter().all(|v| *v == 0.0));
    m.mix(&p, &src, Time::from_millis(1500), &mut buf, 48_000);
    assert!((buf[0] - 0.25).abs() < 0.01, "{}", buf[0]);
}

#[test]
fn stretched_audio_keeps_level() {
    let (mut p, a, src) = setup(4, 0.3);
    let at = p.sequence.audio_tracks[0].id;
    let ids = edit::add_media(&mut p, a, None, Some(at), Time::ZERO).expect("ekle");
    edit::set_clip_speed(&mut p, ids[0], 2.0).expect("hız");
    let mut m = Mixer::new();
    let mut buf = vec![0f32; 4800 * 2];
    m.mix(&p, &src, Time::from_millis(500), &mut buf, 48_000);
    // Hann pencereleri %50 örtüşmede toplamı 1 verir
    let avg: f32 = buf.iter().step_by(2).sum::<f32>() / 4800.0;
    assert!((avg - 0.3).abs() < 0.02, "{avg}");
}

#[test]
fn resamples_to_output_rate() {
    let (mut p, a, src) = setup(1, 0.2);
    let at = p.sequence.audio_tracks[0].id;
    edit::add_media(&mut p, a, None, Some(at), Time::ZERO).expect("ekle");
    let mut m = Mixer::new();
    let mut buf = vec![0f32; 441 * 2];
    m.mix(&p, &src, Time::from_millis(100), &mut buf, 44_100);
    assert!((buf[200] - 0.2).abs() < 1e-3);
}

#[test]
fn speed_ramp_plays_audio_across_clip() {
    let (mut p, a, src) = setup(4, 0.4);
    let at = p.sequence.audio_tracks[0].id;
    let ids = edit::add_media(&mut p, a, None, Some(at), Time::ZERO).expect("ekle");
    edit::set_speed_ramp(&mut p, ids[0], Some(edit::RampPreset::Montage)).expect("rampa");
    let c = p.sequence.clip(ids[0]).expect("c").clone();
    let mut m = Mixer::new();
    let mut buf = vec![0f32; 480 * 2];
    for i in 1..10 {
        let t = Time(c.duration.0 / 10 * i);
        m.mix(&p, &src, t, &mut buf, 48_000);
        assert!((buf[200] - 0.4).abs() < 1e-3, "t={t:?} örnek {}", buf[200]);
    }
}

#[test]
fn nested_sequence_audio_is_mixed() {
    let (mut p, a, src) = setup(4, 0.2);
    let sid = seq::new_sequence(&mut p, "İç");
    p.switch_sequence(sid);
    let at = p.sequence.audio_tracks[0].id;
    edit::add_media(&mut p, a, None, Some(at), Time::from_secs(1)).expect("iç ekle");
    let main = p.sequences[0].id;
    p.switch_sequence(main);
    let a1 = p.sequence.audio_tracks[0].id;
    let ids =
        seq::place_sequence(&mut p, sid, None, Some(a1), Time::from_secs(2)).expect("yerleştir");
    assert_eq!(ids.len(), 1);
    let mut m = Mixer::new();
    let mut buf = vec![0f32; 480 * 2];
    // Dış 2.5 sn → iç 0.5 sn: sessiz
    m.mix(&p, &src, Time::from_millis(2500), &mut buf, 48_000);
    assert!(buf.iter().all(|v| v.abs() < 1e-4), "{}", buf[100]);
    // Dış 3.5 sn → iç 1.5 sn: ses
    m.mix(&p, &src, Time::from_millis(3500), &mut buf, 48_000);
    assert!((buf[100] - 0.2).abs() < 2e-3, "{}", buf[100]);
    // İç içe klibin ses seviyesi uygulanır
    p.sequence.clip_mut(ids[0]).expect("c").volume_db = Animatable::constant(-6.0206);
    m.mix(&p, &src, Time::from_millis(3500), &mut buf, 48_000);
    assert!((buf[100] - 0.1).abs() < 2e-3, "{}", buf[100]);
}

#[test]
fn buses_master_and_track_effects() {
    let (mut p, a, src) = setup(2, 0.2);
    let at = p.sequence.audio_tracks[0].id;
    edit::add_media(&mut p, a, None, Some(at), Time::ZERO).expect("ekle");
    // Track → bus (−6 dB) → ana çıkış (−6 dB)
    let mut bus = Bus::new("Diyalog");
    bus.volume_db = -6.0206;
    let bid = bus.id;
    p.sequence.buses.push(bus);
    p.sequence.track_mut(at).expect("t").bus = Some(bid);
    p.sequence.master.volume_db = -6.0206;
    let mut m = Mixer::new();
    let mut buf = vec![0f32; 480 * 2];
    m.mix(&p, &src, Time::from_millis(500), &mut buf, 48_000);
    assert!((buf[100] - 0.05).abs() < 1e-3, "{}", buf[100]);
    let lv = m.levels.get(&at.as_u64()).copied().expect("track seviyesi");
    assert!((lv.0 - 0.2).abs() < 1e-3, "{lv:?}");
    let bl = m.levels.get(&bid.as_u64()).copied().expect("bus seviyesi");
    assert!((bl.0 - 0.1).abs() < 1e-3, "{bl:?}");
    let ml = m.levels.get(&regina_audio::mixer::MASTER_LEVEL_KEY).copied().expect("ana");
    assert!((ml.0 - 0.05).abs() < 1e-3);
    // Sessiz bus hiçbir şey geçirmez
    p.sequence.buses[0].muted = true;
    m.mix(&p, &src, Time::from_millis(500), &mut buf, 48_000);
    assert!(buf.iter().all(|v| v.abs() < 1e-6));
    // Track limitörü: −20 dBFS tavan
    p.sequence.buses.clear();
    p.sequence.master.volume_db = 0.0;
    let t = p.sequence.track_mut(at).expect("t");
    t.bus = None;
    let mut lim = AudioEffect::new(AudioEffectKind::Limiter);
    lim.params.insert("ceiling".into(), -20.0);
    t.audio_effects.push(lim);
    m.reset();
    m.mix(&p, &src, Time::from_millis(500), &mut buf, 48_000);
    assert!(buf.iter().all(|v| v.abs() <= 0.1001), "{}", buf[100]);
}

#[test]
fn sequence_loudness_measurement() {
    use regina_audio::loudness::LoudnessMeter;
    let (mut p, a, src) = setup(4, 0.1);
    let at = p.sequence.audio_tracks[0].id;
    edit::add_media(&mut p, a, None, Some(at), Time::ZERO).expect("ekle");
    let mut m = Mixer::new();
    let mut meter = LoudnessMeter::new(48_000);
    let mut buf = vec![0f32; 4800 * 2];
    for i in 0..40 {
        m.mix(&p, &src, Time::from_millis(i * 100), &mut buf, 48_000);
        meter.push(&buf);
    }
    // DC 0.1: K ağırlıklandırma doğru akımı bastırır → çok düşük ses yüksekliği
    assert!(
        meter.integrated() < -40.0 || !meter.integrated().is_finite(),
        "{}",
        meter.integrated()
    );
    // Sessizlikten DC'ye ani geçiş, aşırı örneklemede Gibbs taşması üretir (gerçek tepe ≥ örnek tepe)
    let tp = meter.true_peak_db();
    assert!((-20.05..-18.0).contains(&tp), "{tp}");
}

/// Faz 7E: sol / sağ kanalları farklı sabit değerli kaynak.
fn setup_lr(l: f32, r: f32) -> (Project, AssetId, HashMap<AssetId, Arc<PcmFile>>) {
    let dir = std::env::temp_dir().join("regina-mixer-test");
    std::fs::create_dir_all(&dir).expect("klasör");
    let path = dir.join(format!("lr_{l}_{r}.pcm"));
    let mut samples = Vec::with_capacity(48_000 * 2 * 2);
    for _ in 0..48_000 * 2 {
        samples.push(l);
        samples.push(r);
    }
    write_pcm_file(&path, 48_000, &samples).expect("yaz");
    let pcm = Arc::new(PcmFile::open(&path).expect("aç"));
    let (mut p, _, _) = setup(1, 0.0);
    p.media.clear();
    let id = AssetId::new();
    p.media.push(MediaAsset {
        id,
        name: "lr".into(),
        path: path.clone(),
        relative_path: None,
        kind: MediaKind::Audio,
        duration: Some(Time::from_secs(2)),
        video: None,
        audio: Some(AudioInfo { sample_rate: 48_000, channels: 2, codec: "pcm".into() }),
        file_size: 0,
        proxy: None,
        cursor_track: None,
        missing: false,
    });
    let mut map = HashMap::new();
    map.insert(id, pcm);
    (p, id, map)
}

#[test]
fn clip_gain_channel_map_phase_and_pan() {
    let (mut p, a, src) = setup_lr(0.2, 0.6);
    let at = p.sequence.audio_tracks[0].id;
    let ids = edit::add_media(&mut p, a, None, Some(at), Time::ZERO).expect("ekle");
    let mut m = Mixer::new();
    let mut buf = vec![0f32; 480 * 2];
    let mix = |m: &mut Mixer, p: &Project, buf: &mut Vec<f32>| {
        m.mix(p, &src, Time::from_millis(500), buf, 48_000);
        (buf[200], buf[201])
    };
    let (l, r) = mix(&mut m, &p, &mut buf);
    assert!((l - 0.2).abs() < 1e-4 && (r - 0.6).abs() < 1e-4, "stereo: {l} {r}");
    {
        let c = p.sequence.clip_mut(ids[0]).expect("c");
        c.channel_map = ChannelMap::Swap;
    }
    let (l, r) = mix(&mut m, &p, &mut buf);
    assert!((l - 0.6).abs() < 1e-4 && (r - 0.2).abs() < 1e-4, "değiştir: {l} {r}");
    {
        let c = p.sequence.clip_mut(ids[0]).expect("c");
        c.channel_map = ChannelMap::Mono;
        c.invert_phase = true;
        c.clip_gain_db = -6.0206;
    }
    let (l, r) = mix(&mut m, &p, &mut buf);
    assert!((l + 0.2).abs() < 1e-3 && (r + 0.2).abs() < 1e-3, "mono, faz, -6 dB: {l} {r}");
    {
        let c = p.sequence.clip_mut(ids[0]).expect("c");
        c.invert_phase = false;
        c.clip_gain_db = 0.0;
        c.audio_pan = -1.0;
    }
    let (l, r) = mix(&mut m, &p, &mut buf);
    assert!(r.abs() < 1e-4 && l > 0.5, "tam sola pan: {l} {r}");
}

#[test]
fn clip_effects_and_gate_apply_per_clip() {
    let (mut p, a, src) = setup(2, 0.01);
    let at = p.sequence.audio_tracks[0].id;
    let ids = edit::add_media(&mut p, a, None, Some(at), Time::ZERO).expect("ekle");
    // -40 dBFS sabit sinyal, kapı eşiği -30 dB: kısılır
    let mut gate = AudioEffect::new(AudioEffectKind::Gate);
    gate.params.insert("threshold".into(), -30.0);
    gate.params.insert("range".into(), -60.0);
    gate.params.insert("release".into(), 10.0);
    p.sequence.clip_mut(ids[0]).expect("c").audio_effects.push(gate);
    let mut m = Mixer::new();
    let mut buf = vec![0f32; 4800 * 2];
    let mut t = Time::ZERO;
    for _ in 0..5 {
        m.mix(&p, &src, t, &mut buf, 48_000);
        t += Time::from_millis(100);
    }
    let last = buf[buf.len() - 2].abs();
    assert!(last < 0.001, "kapı kısmalı: {last}");
    // Kapı kapatılınca sinyal geri gelir
    p.sequence.clip_mut(ids[0]).expect("c").audio_effects[0].enabled = false;
    m.mix(&p, &src, t, &mut buf, 48_000);
    assert!((buf[100] - 0.01).abs() < 1e-4);
}

#[test]
fn crossfade_curves_shape_gain() {
    assert!(
        (CrossfadeCurve::EqualPower.gain(0.5, true) - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3
    );
    assert!((CrossfadeCurve::ConstantGain.gain(0.5, false) - 0.5).abs() < 1e-6);
    let e = CrossfadeCurve::Exponential;
    assert!(e.gain(0.5, true) < 0.05, "üstel girişte yavaş başlar");
    assert_eq!(e.gain(0.0, true), 0.0);
    assert!((e.gain(1.0, true) - 1.0).abs() < 1e-6);
    for c in CrossfadeCurve::ALL {
        assert!((c.gain(0.0, false) - 1.0).abs() < 1e-6);
    }
}
