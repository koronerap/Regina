//! Akıllı render uygunluk denetimi: proje yalnızca anahtar karelere hizalı kesimlerden
//! oluşuyorsa kaynak paketleri yeniden kodlamadan kopyalanabilir.

use regina_core::*;
use regina_media::encode::{AudioCodec, ExportColor, ExportSettings, VideoCodec};
use regina_media::remux::{CopySegment, keyframes};
use std::collections::HashMap;

fn codec_name(v: VideoCodec) -> Option<&'static str> {
    match v {
        VideoCodec::H264 => Some("h264"),
        VideoCodec::H265 => Some("hevc"),
        VideoCodec::Av1 => Some("av1"),
        _ => None,
    }
}

fn identity_visual(c: &Clip) -> Result<(), &'static str> {
    if (c.speed - 1.0).abs() > 1e-9 || c.reverse || c.speed_ramp.is_some() {
        return Err("hız değişikliği var");
    }
    if !c.effects.is_empty()
        || !c.masks.is_empty()
        || c.stabilize.is_some()
        || c.cursor_fx.is_some()
    {
        return Err("efekt, maske veya sabitleme var");
    }
    if c.anim_in.is_some()
        || c.anim_out.is_some()
        || c.fade_in.is_positive()
        || c.fade_out.is_positive()
    {
        return Err("animasyon veya solma var");
    }
    if c.transform != Transform::default()
        || c.opacity != Animatable::constant(1.0)
        || c.crop != Crop::default()
        || c.blend != BlendMode::Normal
    {
        return Err("dönüşüm, opaklık, kırpma veya karışım değiştirilmiş");
    }
    Ok(())
}

/// Uygunsa kopyalanacak parçaları ve sesin kopyalanıp kopyalanmayacağını döndürür;
/// değilse nedenini.
pub fn smart_render_plan(
    project: &Project,
    settings: &ExportSettings,
    (start, end): (Time, Time),
) -> Result<(Vec<CopySegment>, bool), String> {
    let vc = settings.video.ok_or("video yok")?;
    let want = codec_name(vc).ok_or("bu kodlayıcı için akıllı render yok")?;
    if settings.color != ExportColor::Sdr8 {
        return Err("renk biçimi değişiyor".into());
    }
    if settings.loudness_target.is_some() {
        return Err("ses yüksekliği normalleştirme açık".into());
    }
    let seq = &project.sequence;
    let tracks: Vec<&Track> = seq
        .video_tracks
        .iter()
        .filter(|t| seq.video_track_visible(t) && t.clips_in(start, end).next().is_some())
        .collect();
    let [track] = tracks.as_slice() else {
        return Err("birden fazla (veya hiç) video track'i kullanılıyor".into());
    };
    if !track.transitions.is_empty() {
        return Err("geçiş var".into());
    }
    let clips: Vec<&Clip> = track.clips_in(start, end).filter(|c| c.enabled).collect();
    let mut t = start;
    let mut segments = Vec::new();
    let mut params: Option<(String, u32, u32, Rational, String)> = None;
    let mut kf_cache: HashMap<AssetId, Vec<Time>> = HashMap::new();
    let frame = project.settings.fps.frame_duration();
    for c in &clips {
        if c.start > t + Time::from_millis(1) {
            return Err("zaman çizelgesinde boşluk var".into());
        }
        identity_visual(c).map_err(String::from)?;
        let ClipSource::Media { asset, stream: MediaStream::Video } = &c.source else {
            return Err("medya dışı klip (metin, renk, şekil...) var".into());
        };
        let a = project.asset(*asset).ok_or("varlık yok")?;
        let v = a.video.as_ref().ok_or("görüntüsüz varlık")?;
        if a.kind != MediaKind::Video || a.missing {
            return Err("video olmayan veya kayıp medya".into());
        }
        if project.meta(a.id).color_space.is_some_and(|cs| cs.needs_transform()) {
            return Err("renk uzayı dönüşümü gerekiyor".into());
        }
        if v.rotation != 0 {
            return Err("döndürmeli kaynak".into());
        }
        if (v.width, v.height) != (settings.width, settings.height)
            || (project.settings.width, project.settings.height)
                != (settings.width, settings.height)
        {
            return Err("çözünürlük değişiyor".into());
        }
        if v.fps != settings.fps {
            return Err("kare hızı değişiyor".into());
        }
        if v.codec != want {
            return Err(format!("kaynak kodlayıcı ({}) dışa aktarma ile aynı değil", v.codec));
        }
        let p = (v.codec.clone(), v.width, v.height, v.fps, v.pixel_format.clone());
        match &params {
            Some(q) if *q != p => return Err("kaynakların akış parametreleri farklı".into()),
            None => params = Some(p),
            _ => {}
        }
        // Klibin aralık içindeki kısmı
        let a0 = c.start.max(start);
        let b0 = c.end().min(end);
        let src_a = c.source_in + (a0 - c.start);
        let src_b = c.source_in + (b0 - c.start);
        let kfs = match kf_cache.get(&a.id) {
            Some(k) => k.clone(),
            None => {
                let k = keyframes(&a.path).map_err(|e| e.to_string())?;
                kf_cache.insert(a.id, k.clone());
                k
            }
        };
        let near = |x: Time| kfs.iter().any(|k| (*k - x).abs() <= frame / 2);
        if !near(src_a) {
            return Err(format!(
                "kesim anahtar kareye denk gelmiyor ({:.3} sn)",
                src_a.as_seconds()
            ));
        }
        let src_end = a.duration.unwrap_or(Time::MAX);
        if !near(src_b) && src_b + frame < src_end {
            return Err(format!(
                "kesim sonu anahtar kareye denk gelmiyor ({:.3} sn)",
                src_b.as_seconds()
            ));
        }
        segments.push(CopySegment { path: a.path.clone(), start: src_a, end: src_b });
        t = b0;
    }
    if segments.is_empty() || t + Time::from_millis(1) < end {
        return Err("aralığın sonu boş".into());
    }
    // Ses: yalnızca video kliplerine birebir bağlı, değiştirilmemiş ses
    let audio_tracks: Vec<&Track> =
        seq.audio_tracks.iter().filter(|t| t.clips_in(start, end).next().is_some()).collect();
    let copy_audio = match (settings.audio, audio_tracks.as_slice()) {
        (None, _) | (_, []) => false,
        (Some(ac), [at]) => {
            if !seq.buses.is_empty()
                || !seq.master.effects.is_empty()
                || seq.master.volume_db != 0.0
            {
                return Err("ses mikseri değiştirilmiş".into());
            }
            if !at.audio_effects.is_empty() || at.volume_db != 0.0 || at.pan != 0.0 || at.muted {
                return Err("ses track'i değiştirilmiş".into());
            }
            let ac_name = match ac {
                AudioCodec::Aac => "aac",
                _ => return Err("ses kodlayıcısı kopyalanamaz".into()),
            };
            let aclips: Vec<&Clip> = at.clips_in(start, end).collect();
            if aclips.len() != clips.len() {
                return Err("ses klipleri görüntüyle eşleşmiyor".into());
            }
            for (a, v) in aclips.iter().zip(clips.iter()) {
                let same = a.asset() == v.asset()
                    && a.start == v.start
                    && a.duration == v.duration
                    && a.source_in == v.source_in
                    && a.volume_db == Animatable::constant(0.0)
                    && !a.fade_in.is_positive()
                    && !a.fade_out.is_positive()
                    && a.normalize_gain_db == 0.0
                    && a.denoise == 0.0
                    && (a.speed - 1.0).abs() < 1e-9;
                if !same {
                    return Err("ses klipleri değiştirilmiş".into());
                }
                let codec = a
                    .asset()
                    .and_then(|id| project.asset(id))
                    .and_then(|x| x.audio.as_ref())
                    .map(|x| x.codec.clone());
                if codec.as_deref() != Some(ac_name) {
                    return Err("kaynak ses kodlayıcısı farklı".into());
                }
            }
            true
        }
        _ => return Err("birden fazla ses track'i".into()),
    };
    Ok((segments, copy_audio))
}
