//! Dışa aktarma işi: arka plan iş parçacığında kare kare render → kodlama.

use crate::eval::{EvalOptions, SyncProvider, build_frame};
use crate::store::MediaStore;
use regina_audio::Mixer;
use regina_core::{Project, Time};
use regina_media::encode::{ExportSettings, Exporter};
use regina_render::{Renderer, wgpu};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct ExportReport {
    pub path: std::path::PathBuf,
    pub frames: u64,
    pub seconds: f64,
    pub video_encoder: Option<String>,
    pub audio_encoder: Option<String>,
    /// Bilgi notu (ör. akıllı render neden kullanılamadı).
    pub note: Option<String>,
}

pub struct ExportJob {
    /// İşlenen kare sayısı.
    pub done: Arc<AtomicU64>,
    pub total: u64,
    cancel: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<Result<ExportReport, String>>>,
    pub started: Instant,
    pub path: std::path::PathBuf,
}

impl ExportJob {
    pub fn progress(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.done.load(Ordering::Relaxed) as f32 / self.total as f32
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn is_finished(&self) -> bool {
        self.handle.as_ref().is_none_or(|h| h.is_finished())
    }

    /// Bitti ise sonucu alır.
    pub fn take_result(&mut self) -> Option<Result<ExportReport, String>> {
        if !self.is_finished() {
            return None;
        }
        let h = self.handle.take()?;
        Some(h.join().unwrap_or_else(|_| Err("dışa aktarma iş parçacığı çöktü".into())))
    }

    /// Kalan süre tahmini (sn).
    pub fn eta_secs(&self) -> Option<f64> {
        let p = self.progress() as f64;
        if p < 0.02 {
            return None;
        }
        let el = self.started.elapsed().as_secs_f64();
        Some(el / p - el)
    }
}

/// Dışa aktarmayı başlatır. `range`: timeline aralığı.
pub fn start_export(
    project: Project,
    settings: ExportSettings,
    range: (Time, Time),
    device: wgpu::Device,
    queue: wgpu::Queue,
    store: Arc<MediaStore>,
) -> ExportJob {
    let fps = settings.fps;
    let (start, end) = range;
    let total = if settings.video.is_some() {
        fps.time_to_frame(end - start).max(1) as u64
    } else {
        ((end - start).as_seconds() * 10.0).ceil().max(1.0) as u64
    };
    let done = Arc::new(AtomicU64::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let path = settings.path.clone();
    let handle = {
        let done = done.clone();
        let cancel = cancel.clone();
        std::thread::Builder::new()
            .name("regina-export".into())
            .spawn(move || run(project, settings, range, device, queue, store, done, cancel, total))
            .ok()
    };
    ExportJob { done, total, cancel, handle, started: Instant::now(), path }
}

fn run(
    project: Project,
    settings: ExportSettings,
    (start, end): (Time, Time),
    device: wgpu::Device,
    queue: wgpu::Queue,
    store: Arc<MediaStore>,
    done: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    total: u64,
) -> Result<ExportReport, String> {
    let t0 = Instant::now();
    // Akıllı render: uygunsa paket kopyala
    let mut note = None;
    if settings.smart {
        match crate::smart::smart_render_plan(&project, &settings, (start, end)) {
            Ok((segments, audio)) => {
                let progress =
                    |p: f32| done.store((p as f64 * total as f64) as u64, Ordering::Relaxed);
                let r = regina_media::remux::smart_copy(
                    &segments,
                    &settings.path,
                    audio,
                    &progress,
                    &cancel,
                )
                .map_err(|e| e.to_string())?;
                done.store(total, Ordering::Relaxed);
                return Ok(ExportReport {
                    path: settings.path,
                    frames: r.video_packets,
                    seconds: t0.elapsed().as_secs_f64(),
                    video_encoder: Some("akıllı kopya".into()),
                    audio_encoder: audio.then(|| "kopya".into()),
                    note: None,
                });
            }
            Err(reason) => {
                tracing::info!("akıllı render kullanılamadı: {reason}");
                note = Some(format!("Akıllı render kullanılamadı ({reason}); yeniden kodlandı"));
            }
        }
    }
    // Ses önbelleklerinin hazır olmasını bekle
    if settings.audio.is_some() {
        for a in project.media.iter().filter(|a| a.has_audio() && !a.missing) {
            if !project.sequence.all_clips().any(|c| c.asset() == Some(a.id) && c.is_audio()) {
                continue;
            }
            store.ensure(a);
            let wait = Instant::now();
            while store.pcm(a.id).is_none()
                && store.is_pending(a.id, crate::store::DerivedKind::Audio)
            {
                if cancel.load(Ordering::SeqCst) {
                    return Err("iptal edildi".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                if wait.elapsed().as_secs() > 600 {
                    break;
                }
            }
        }
    }

    // Ses yüksekliği normalleştirme: önce aralığın tamamını ölç
    let mut audio_gain = 1.0f32;
    if let (Some(target), true) = (settings.loudness_target, settings.audio.is_some()) {
        let rate = settings.sample_rate;
        let mut meter = regina_audio::loudness::LoudnessMeter::new(rate);
        let mut mixer = Mixer::new();
        let block = (rate / 10) as usize;
        let mut buf = vec![0f32; block * 2];
        let mut t = start;
        while t < end {
            if cancel.load(Ordering::SeqCst) {
                return Err("iptal edildi".into());
            }
            mixer.mix(&project, store.as_ref(), t, &mut buf, rate);
            meter.push(&buf);
            t += Time::from_samples(block as i64, rate);
        }
        let report = meter.report();
        let g = regina_audio::loudness::normalization_gain(&report, target as f64, -1.0);
        audio_gain = 10f32.powf(g as f32 / 20.0);
        tracing::info!(
            "ses yüksekliği {:.1} LUFS, gerçek tepe {:.1} dBTP → {:+.1} dB",
            report.integrated,
            report.true_peak,
            g
        );
    }
    let mut exporter = Exporter::new(settings.clone()).map_err(|e| e.to_string())?;
    let names = exporter.encoder_names();
    let mut renderer = Renderer::new(device, queue);
    let mut provider = SyncProvider::default();
    let mut mixer = Mixer::new();
    let rate = settings.sample_rate;
    let fps = settings.fps;
    let scale = settings.width as f32 / project.settings.width.max(1) as f32;
    let opts = EvalOptions { scale, playing: false, motion_blur: true, placeholders: false };
    let mut written_samples: i64 = 0;
    let mut audio_buf: Vec<f32> = Vec::new();
    let has_video = exporter.has_video();
    let has_audio = exporter.has_audio();
    let wants16 = exporter.wants_16bit();
    let output = match settings.color {
        regina_media::encode::ExportColor::HdrPq => regina_core::OutputTransform::Pq,
        regina_media::encode::ExportColor::HdrHlg => regina_core::OutputTransform::Hlg,
        _ => regina_core::OutputTransform::Sdr,
    };

    let mut frames = 0u64;
    if has_video {
        let n = fps.time_to_frame(end - start).max(1);
        for i in 0..n {
            if cancel.load(Ordering::SeqCst) {
                return Err("iptal edildi".into());
            }
            let t = start + fps.frame_to_time(i);
            let mut desc = build_frame(&project, t, &opts, &mut provider);
            desc.width = settings.width;
            desc.height = settings.height;
            desc.color.output = output;
            renderer.render(&desc);
            if wants16 {
                let rgba = renderer.read_output_rgba16().ok_or("GPU çıktısı okunamadı")?;
                exporter.push_video16(&rgba).map_err(|e| e.to_string())?;
            } else {
                let rgba = renderer.read_output().ok_or("GPU çıktısı okunamadı")?;
                exporter.push_video(&rgba).map_err(|e| e.to_string())?;
            }
            if has_audio {
                let target = (fps.frame_to_time(i + 1)).to_samples(rate);
                let need = (target - written_samples).max(0) as usize;
                audio_buf.resize(need * 2, 0.0);
                mixer.mix(
                    &project,
                    store.as_ref(),
                    start + Time::from_samples(written_samples, rate),
                    &mut audio_buf,
                    rate,
                );
                if audio_gain != 1.0 {
                    for v in audio_buf.iter_mut() {
                        *v *= audio_gain;
                    }
                }
                exporter.push_audio(&audio_buf).map_err(|e| e.to_string())?;
                written_samples += need as i64;
            }
            frames += 1;
            done.store(frames, Ordering::Relaxed);
        }
    } else if has_audio {
        let total_samples = (end - start).to_samples(rate);
        let step = (total_samples / total as i64).max(1024);
        while written_samples < total_samples {
            if cancel.load(Ordering::SeqCst) {
                return Err("iptal edildi".into());
            }
            let need = step.min(total_samples - written_samples) as usize;
            audio_buf.resize(need * 2, 0.0);
            mixer.mix(
                &project,
                store.as_ref(),
                start + Time::from_samples(written_samples, rate),
                &mut audio_buf,
                rate,
            );
            if audio_gain != 1.0 {
                for v in audio_buf.iter_mut() {
                    *v *= audio_gain;
                }
            }
            exporter.push_audio(&audio_buf).map_err(|e| e.to_string())?;
            written_samples += need as i64;
            frames += 1;
            done.store(frames.min(total), Ordering::Relaxed);
        }
    }
    exporter.finish().map_err(|e| e.to_string())?;
    done.store(total, Ordering::Relaxed);
    Ok(ExportReport {
        path: settings.path,
        frames,
        seconds: t0.elapsed().as_secs_f64(),
        video_encoder: names.0,
        audio_encoder: names.1,
        note,
    })
}

/// Tek kareyi PNG olarak kaydeder.
pub fn export_still(
    project: &Project,
    t: Time,
    path: &std::path::Path,
    device: wgpu::Device,
    queue: wgpu::Queue,
) -> Result<(), String> {
    let mut renderer = Renderer::new(device, queue);
    let mut provider = SyncProvider::default();
    let desc = build_frame(
        project,
        t,
        &EvalOptions { scale: 1.0, playing: false, motion_blur: true, placeholders: false },
        &mut provider,
    );
    renderer.render(&desc);
    let rgba = renderer.read_output().ok_or("GPU çıktısı okunamadı")?;
    let frame = regina_media::VideoFrame {
        width: desc.width,
        height: desc.height,
        pts: t,
        duration: Time::ZERO,
        data: rgba,
    };
    regina_media::still::save_png(path, &frame).map_err(|e| e.to_string())
}
