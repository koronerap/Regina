//! Akıllı render: kaynak paketlerini yeniden kodlamadan yeni bir dosyaya kopyalar.
//!
//! Her parça bir kaynak dosyanın `[start, end)` aralığıdır. Video parçaları anahtar karede
//! başlamalıdır (bkz. [`keyframes`]); zaman damgaları ardışık olacak şekilde kaydırılır.

use crate::probe::best_video_stream;
use crate::{MediaError, Result, init};
use ffmpeg_next as ffmpeg;
use regina_core::Time;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Kopyalanacak bir kaynak aralığı.
#[derive(Clone, Debug, PartialEq)]
pub struct CopySegment {
    pub path: PathBuf,
    pub start: Time,
    pub end: Time,
}

/// Videonun anahtar kare zamanları (paket bayraklarından; çözme yok).
pub fn keyframes(path: &Path) -> Result<Vec<Time>> {
    init();
    let mut input = ffmpeg::format::input(path)?;
    let stream = best_video_stream(&input).ok_or(MediaError::NoStream)?;
    let index = stream.index();
    let tb = stream.time_base();
    let start = stream.start_time();
    let start = if start == ffmpeg::ffi::AV_NOPTS_VALUE { 0 } else { start };
    let mut out = Vec::new();
    for (s, p) in input.packets() {
        if s.index() != index || !p.is_key() {
            continue;
        }
        if let Some(pts) = p.pts().or(p.dts()) {
            out.push(Time::from_timebase(pts - start, tb.numerator(), tb.denominator()));
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Kopyalama özeti.
#[derive(Clone, Debug, Default)]
pub struct CopyReport {
    pub video_packets: u64,
    pub audio_packets: u64,
    pub duration: Time,
}

/// Parçaları sırayla kopyalar. Tüm parçalar aynı akış parametrelerine sahip olmalıdır.
pub fn smart_copy(
    segments: &[CopySegment],
    output: &Path,
    with_audio: bool,
    progress: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<CopyReport> {
    init();
    let first = segments.first().ok_or_else(|| MediaError::Unsupported("parça yok".into()))?;
    if let Some(dir) = output.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    let probe_in = ffmpeg::format::input(&first.path)?;
    let vstream = best_video_stream(&probe_in).ok_or(MediaError::NoStream)?;
    let astream = with_audio.then(|| probe_in.streams().best(ffmpeg::media::Type::Audio)).flatten();
    let mut octx = ffmpeg::format::output(output)?;
    let mut ov = octx.add_stream(ffmpeg::encoder::find(ffmpeg::codec::Id::None))?;
    ov.set_parameters(vstream.parameters());
    // SAFETY: codec_tag sıfırlanır ki kap kendi etiketini seçsin.
    unsafe {
        (*ov.parameters().as_mut_ptr()).codec_tag = 0;
    }
    ov.set_time_base(vstream.time_base());
    let ov_index = ov.index();
    let oa_index = match &astream {
        Some(a) => {
            let mut oa = octx.add_stream(ffmpeg::encoder::find(ffmpeg::codec::Id::None))?;
            oa.set_parameters(a.parameters());
            // SAFETY: yukarıdaki gibi.
            unsafe {
                (*oa.parameters().as_mut_ptr()).codec_tag = 0;
            }
            oa.set_time_base(a.time_base());
            Some(oa.index())
        }
        None => None,
    };
    drop(probe_in);
    let mut opts = ffmpeg::Dictionary::new();
    opts.set("movflags", "+faststart");
    octx.write_header_with(opts)?;

    let total: f64 = segments.iter().map(|s| (s.end - s.start).as_seconds()).sum::<f64>().max(1e-6);
    let mut done = 0.0f64;
    let mut offset = Time::ZERO;
    let mut report = CopyReport::default();
    // Çıktı akışı başına son DTS (çıktı zaman tabanı): parçalar arası tekdüzelik için
    let mut last_dts: [Option<i64>; 2] = [None, None];
    for seg in segments {
        let mut input = ffmpeg::format::input(&seg.path)?;
        let vs = best_video_stream(&input).ok_or(MediaError::NoStream)?;
        let v_index = vs.index();
        let v_tb = vs.time_base();
        let v_start = match vs.start_time() {
            ffmpeg::ffi::AV_NOPTS_VALUE => 0,
            s => s,
        };
        let a_info = oa_index.and_then(|_| {
            input.streams().best(ffmpeg::media::Type::Audio).map(|a| {
                let st = match a.start_time() {
                    ffmpeg::ffi::AV_NOPTS_VALUE => 0,
                    s => s,
                };
                (a.index(), a.time_base(), st)
            })
        });
        // Başlangıçtan önceki anahtar kareye git
        let ts = seg.start.to_timebase(1, ffmpeg::ffi::AV_TIME_BASE);
        input.seek(ts, ..ts)?;
        let seg_len = seg.end - seg.start;
        let mut video_started = false;
        // B kare gecikmesi yüzünden DTS geri giderse parçayı bir miktar ötele
        let mut bump: [Option<i64>; 2] = [None, None];
        for (s, mut pkt) in input.packets() {
            if cancel.load(Ordering::Relaxed) {
                return Err(MediaError::Unsupported("iptal edildi".into()));
            }
            let si = s.index();
            let (tb, st, out_index, is_video) = if si == v_index {
                (v_tb, v_start, ov_index, true)
            } else if let (Some((ai, atb, ast)), Some(oi)) = (a_info, oa_index) {
                if si != ai {
                    continue;
                }
                (atb, ast, oi, false)
            } else {
                continue;
            };
            let Some(pts) = pkt.pts() else { continue };
            let t = Time::from_timebase(pts - st, tb.numerator(), tb.denominator());
            if is_video {
                if !video_started {
                    // Kopya anahtar karede başlar
                    if !pkt.is_key() || t + Time::from_millis(1) < seg.start {
                        if t >= seg.end {
                            break;
                        }
                        continue;
                    }
                    video_started = true;
                }
                if t >= seg.end {
                    // Kod çözme sırasında sonraki paketler de bitişin ötesinde
                    if pkt.is_key() {
                        break;
                    }
                    continue;
                }
            } else if t < seg.start || t >= seg.end {
                if t >= seg.end + Time::from_secs(1) {
                    break;
                }
                continue;
            }
            // Zaman damgalarını çıktı zaman çizgisine taşı
            let shift = (offset - seg.start).to_timebase(tb.numerator(), tb.denominator());
            pkt.set_pts(Some(pts - st + shift));
            if let Some(dts) = pkt.dts() {
                pkt.set_dts(Some(dts - st + shift));
            }
            pkt.set_position(-1);
            pkt.set_stream(out_index);
            let otb = octx.stream(out_index).map(|s| s.time_base()).unwrap_or(tb);
            pkt.rescale_ts(tb, otb);
            let k = if is_video { 0 } else { 1 };
            if let Some(dts) = pkt.dts() {
                let b = *bump[k].get_or_insert_with(|| match last_dts[k] {
                    Some(last) if dts <= last => last + 1 - dts,
                    _ => 0,
                });
                if b > 0 {
                    pkt.set_dts(Some(dts + b));
                    pkt.set_pts(pkt.pts().map(|p| p + b));
                }
                last_dts[k] = pkt.dts();
            }
            pkt.write_interleaved(&mut octx)?;
            if is_video {
                report.video_packets += 1;
                progress(((done + (t - seg.start).as_seconds().max(0.0)) / total) as f32);
            } else {
                report.audio_packets += 1;
            }
        }
        offset += seg_len;
        done += seg_len.as_seconds();
    }
    octx.write_trailer()?;
    report.duration = offset;
    progress(1.0);
    Ok(report)
}
