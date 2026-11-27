//! Arka plan görüntü analizi işleri: görüntü sabitleme ve hareket takibi.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crossbeam_channel::Receiver;
use regina_core::*;
use regina_engine::eval::clip_bounds;
use regina_engine::motion::{self, Progress};

/// Akıllı araç seçenekleri.
#[derive(Clone, Copy, Debug)]
pub struct SmartOpts {
    pub sensitivity: f32,
    pub silence_db: f32,
    pub silence_min: f32,
}

impl Default for SmartOpts {
    fn default() -> Self {
        SmartOpts { sensitivity: 0.5, silence_db: -40.0, silence_min: 0.6 }
    }
}

pub enum AnalysisKind {
    Scenes {
        clip: ClipId,
    },
    Silence {
        clip: ClipId,
    },
    Reframe {
        clip: ClipId,
    },
    Stabilize {
        clip: ClipId,
    },
    Track {
        follower: ClipId,
        target: ClipId,
        t0: Time,
        initial_pos: Vec2,
        p0: Vec2,
    },
    /// Maskenin kendi klibinde takibi: `content` görüntü boyutu.
    MaskTrack {
        clip: ClipId,
        mask: usize,
        content: Vec2,
    },
    /// 4 köşe takibi → köşe sabitleme. `fm` / `fsize`: izleyen klibin katman → tuval eşlemesi,
    /// `tm`: hedefin içerik → tuval eşlemesi (t0 anında).
    PlanarTrack {
        follower: ClipId,
        target: ClipId,
        fm: regina_render::Affine2,
        fsize: Vec2,
        tm: regina_render::Affine2,
    },
}

pub enum AnalysisResult {
    Scenes(Vec<Time>),
    Silence(Vec<(Time, Time)>),
    Reframe(Vec<(Time, f32)>),
    Stabilize(Stabilization),
    Track(Vec<(Time, Vec2)>),
    Points(Vec<(Time, Vec<Vec2>)>),
}

pub struct AnalysisJob {
    pub kind: AnalysisKind,
    pub progress: Progress,
    rx: Receiver<Result<AnalysisResult, String>>,
}

impl AnalysisJob {
    pub fn clip(&self) -> ClipId {
        match self.kind {
            AnalysisKind::Scenes { clip }
            | AnalysisKind::Silence { clip }
            | AnalysisKind::Reframe { clip }
            | AnalysisKind::Stabilize { clip } => clip,
            AnalysisKind::Track { follower, .. } => follower,
            AnalysisKind::MaskTrack { clip, .. } => clip,
            AnalysisKind::PlanarTrack { follower, .. } => follower,
        }
    }
}

/// Takip için uygun hedef klipler: oynatma kafasında, takip eden klibin altındaki video klipleri.
pub fn track_targets(project: &Project, follower: ClipId, t: Time) -> Vec<(ClipId, String)> {
    let seq = &project.sequence;
    let Some((_, fi)) = seq.track_id_of_clip(follower).and_then(|tid| seq.track_position(tid))
    else {
        return Vec::new();
    };
    seq.video_tracks
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < fi)
        .filter_map(|(_, tr)| tr.clip_at(t))
        .filter(|c| c.id != follower)
        .filter(|c| {
            c.asset()
                .and_then(|a| project.asset(a))
                .is_some_and(|a| a.kind == MediaKind::Video && !a.missing)
        })
        .map(|c| (c.id, c.name.clone()))
        .collect()
}

/// Kaynak zamanı → timeline zamanı (sabit hızlı, ileri yönlü klip).
fn to_timeline(c: &Clip, ts: Time) -> Time {
    c.start + Time::from_seconds((ts - c.source_in).as_seconds() / c.speed.max(1e-6))
}

impl ReginaApp {
    fn media_of(&self, clip: ClipId) -> Option<(Clip, MediaAsset)> {
        let c = self.ed.project.sequence.clip(clip)?.clone();
        let a = c.asset().and_then(|a| self.ed.project.asset(a))?.clone();
        if c.reverse || c.speed_ramp.is_some() || c.is_freeze() {
            return None;
        }
        Some((c, a))
    }

    fn spawn_analysis(
        &mut self,
        kind: AnalysisKind,
        work: impl FnOnce(&Progress) -> Result<AnalysisResult, String> + Send + 'static,
    ) {
        let progress = Progress::default();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let p2 = progress.clone();
        std::thread::Builder::new()
            .name("regina-analysis".into())
            .spawn(move || {
                let _ = tx.send(work(&p2));
            })
            .ok();
        self.analysis = Some(AnalysisJob { kind, progress, rx });
    }

    /// Sahne değişimlerini bulup klibi böler.
    pub(crate) fn start_scene_detect(&mut self, clip: ClipId) {
        let Some((c, a)) = self.media_of(clip).filter(|(_, a)| a.kind == MediaKind::Video) else {
            self.toasts.warn(tr("Sahne algılama için ileri yönlü bir video klibi seçin"));
            return;
        };
        let (s0, s1, path, sens) =
            (c.source_in, c.source_out(), a.path.clone(), self.smart_opts.sensitivity);
        self.spawn_analysis(AnalysisKind::Scenes { clip }, move |p| {
            regina_engine::smart_tools::detect_scenes(&path, s0, s1, sens, p)
                .map(AnalysisResult::Scenes)
        });
    }

    /// Sessiz bölümleri bulup keser (bağlı görüntüyle birlikte, boşluk kapatılarak).
    pub(crate) fn start_silence_cut(&mut self, clip: ClipId) {
        let Some((c, a)) = self.media_of(clip).filter(|(_, a)| a.has_audio()) else {
            self.toasts.warn(tr("Sessizlik kesme için sesli bir klip seçin"));
            return;
        };
        let Some(pcm) = self.store.pcm(a.id) else {
            self.store.ensure(&a);
            self.toasts.info(tr("Ses hazırlanıyor; birazdan tekrar deneyin"));
            return;
        };
        let (s0, s1) = (c.source_in, c.source_out());
        let (db, min) =
            (self.smart_opts.silence_db, Time::from_seconds(self.smart_opts.silence_min as f64));
        self.spawn_analysis(AnalysisKind::Silence { clip }, move |p| {
            p.total.store(1, std::sync::atomic::Ordering::Relaxed);
            let r = regina_engine::smart_tools::detect_silence(
                &pcm,
                s0,
                s1,
                db,
                min,
                Time::from_millis(80),
            );
            p.done.store(1, std::sync::atomic::Ordering::Relaxed);
            Ok(AnalysisResult::Silence(r))
        });
    }

    /// Yatay ilgi merkezini izleyip klibi tuvale göre kaydırır (ör. 16:9 → 9:16).
    pub(crate) fn start_reframe(&mut self, clip: ClipId) {
        let Some((c, a)) = self.media_of(clip).filter(|(_, a)| a.kind == MediaKind::Video) else {
            self.toasts.warn(tr("Yeniden çerçeveleme için bir video klibi seçin"));
            return;
        };
        let (s0, s1, path) = (c.source_in, c.source_out(), a.path.clone());
        self.spawn_analysis(AnalysisKind::Reframe { clip }, move |p| {
            regina_engine::smart_tools::analyze_reframe(&path, s0, s1, p)
                .map(AnalysisResult::Reframe)
        });
    }

    /// Medya klibi için sabitleme analizini başlatır.
    pub(crate) fn start_stabilize(&mut self, clip: ClipId) {
        let Some(c) = self.ed.project.sequence.clip(clip).cloned() else { return };
        let Some(a) = c.asset().and_then(|a| self.ed.project.asset(a)).cloned() else { return };
        let Some(v) = a.video.clone() else { return };
        let (a0, b0) = (c.source_in, c.source_out());
        let display = v.display_size();
        let progress = Progress::default();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let p2 = progress.clone();
        let path = a.path.clone();
        std::thread::Builder::new()
            .name("regina-stabilize".into())
            .spawn(move || {
                let r = motion::analyze_stabilization(&path, a0, b0, display, &p2)
                    .map(AnalysisResult::Stabilize);
                let _ = tx.send(r);
            })
            .ok();
        self.analysis = Some(AnalysisJob { kind: AnalysisKind::Stabilize { clip }, progress, rx });
    }

    /// `follower` klibini `target` medya klibindeki bölgeyi izleyecek şekilde animasyonlar.
    pub(crate) fn start_track(&mut self, follower: ClipId, target: ClipId) {
        let p = &self.ed.project;
        let t0 = self.ed.playhead;
        let (Some(fc), Some(tc)) =
            (p.sequence.clip(follower).cloned(), p.sequence.clip(target).cloned())
        else {
            return;
        };
        let Some(a) = tc.asset().and_then(|a| p.asset(a)).cloned() else { return };
        let Some(v) = a.video.clone() else { return };
        let (Some((fm, fsize)), Some((tm, _))) = (clip_bounds(p, &fc, t0), clip_bounds(p, &tc, t0))
        else {
            self.toasts.warn(tr("Takip bölgesi belirlenemedi"));
            return;
        };
        // Takip edenin sınırları → hedefin içerik pikselleri
        let inv = tm.inverse();
        let corners = [Vec2::ZERO, Vec2::new(fsize.x, 0.0), fsize, Vec2::new(0.0, fsize.y)]
            .map(|c| inv.transform_point2(fm.transform_point2(c)));
        let min = corners.iter().fold(Vec2::splat(f32::MAX), |m, c| m.min(*c));
        let max = corners.iter().fold(Vec2::splat(f32::MIN), |m, c| m.max(*c));
        let size = (max - min).max(Vec2::splat(8.0));
        let region = (min.x, min.y, size.x, size.y);
        let local = (t0 - fc.start).clamp_to(Time::ZERO, fc.duration);
        let initial_pos = fc.transform.pos(local);
        let center_content = min + size * 0.5;
        let p0 = tm.transform_point2(center_content);
        let src_a = tc.source_time_at(t0.clamp_to(tc.start, tc.end() - Time(1)));
        let end_t = fc.end().min(tc.end());
        let src_b = tc.source_time_at((end_t - Time(1)).max(tc.start));
        if src_b <= src_a || tc.reverse || tc.speed_ramp.is_some() {
            self.toasts.warn(tr("Takip için ileri yönde, sabit hızlı bir klip gerekir"));
            return;
        }
        let display = v.display_size();
        let progress = Progress::default();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let p2 = progress.clone();
        let path = a.path.clone();
        std::thread::Builder::new()
            .name("regina-track".into())
            .spawn(move || {
                let r = motion::analyze_track(&path, src_a, src_b, region, display, &p2)
                    .map(AnalysisResult::Track);
                let _ = tx.send(r);
            })
            .ok();
        self.analysis = Some(AnalysisJob {
            kind: AnalysisKind::Track { follower, target, t0, initial_pos, p0 },
            progress,
            rx,
        });
    }

    /// Analiz sonucu geldiyse projeye uygular.
    pub(crate) fn poll_analysis(&mut self) {
        let Some(job) = &self.analysis else { return };
        let Ok(result) = job.rx.try_recv() else { return };
        let Some(job) = self.analysis.take() else { return };
        match (job.kind, result) {
            (_, Err(e)) => self.toasts.warn(format!("{}: {e}", tr("Analiz başarısız"))),
            (AnalysisKind::Scenes { clip }, Ok(AnalysisResult::Scenes(cuts))) => {
                let Some(c) = self.ed.project.sequence.clip(clip).cloned() else { return };
                let fps = self.ed.fps();
                let times: Vec<Time> = cuts
                    .iter()
                    .map(|t| fps.snap_round(to_timeline(&c, *t)))
                    .filter(|t| *t > c.start && *t < c.end())
                    .collect();
                if times.is_empty() {
                    self.toasts.info(tr("Sahne değişimi bulunamadı"));
                    return;
                }
                let n = times.len();
                self.ed.apply(tr("Sahneleri böl"), |p| {
                    let mut ids = vec![clip];
                    for t in &times {
                        let at: Vec<ClipId> = p
                            .sequence
                            .expand_links(&ids)
                            .into_iter()
                            .filter(|id| {
                                p.sequence.clip(*id).is_some_and(|x| x.contains(*t) && x.start < *t)
                            })
                            .collect();
                        if let Ok(created) = edit::split_at(p, &at, *t) {
                            ids.extend(created);
                        }
                    }
                    Ok(())
                });
                self.toasts.success(format!("{n} {}", tr("sahne kesimi yapıldı")));
            }
            (AnalysisKind::Silence { clip }, Ok(AnalysisResult::Silence(ranges))) => {
                let Some(c) = self.ed.project.sequence.clip(clip).cloned() else { return };
                let tl: Vec<(Time, Time)> = ranges
                    .iter()
                    .map(|(a, b)| (to_timeline(&c, *a), to_timeline(&c, *b)))
                    .collect();
                if tl.is_empty() {
                    self.toasts.info(tr("Sessiz bölüm bulunamadı"));
                    return;
                }
                let total: f64 = tl.iter().map(|(a, b)| (*b - *a).as_seconds()).sum();
                if let Some(n) =
                    self.ed.apply(tr("Sessizlikleri kes"), |p| pro::cut_ranges(p, clip, &tl))
                {
                    self.toasts
                        .success(format!("{n} {} ({total:.1} sn)", tr("sessiz bölüm kesildi")));
                }
            }
            (AnalysisKind::Reframe { clip }, Ok(AnalysisResult::Reframe(path))) => {
                let n = self.apply_reframe(clip, &path);
                self.toasts
                    .success(format!("{n} {}", tr("yeniden çerçeveleme keyframe'i oluşturuldu")));
            }
            (AnalysisKind::Stabilize { clip }, Ok(AnalysisResult::Stabilize(stab))) => {
                self.ed.apply(tr("Görüntü sabitleme"), |p| {
                    let c = p.sequence.clip_mut(clip).ok_or(edit::EditError::ClipNotFound)?;
                    c.stabilize = Some(stab);
                    Ok(())
                });
                self.toasts.success(tr("Görüntü sabitlendi"));
            }
            (
                AnalysisKind::Track { follower, target, t0, initial_pos, p0 },
                Ok(AnalysisResult::Track(samples)),
            ) => {
                let n = self.apply_track(follower, target, t0, initial_pos, p0, &samples);
                self.toasts.success(format!("{n} {}", tr("takip keyframe'i oluşturuldu")));
            }
            (
                AnalysisKind::MaskTrack { clip, mask, content },
                Ok(AnalysisResult::Track(samples)),
            ) => {
                let Some(c) = self.ed.project.sequence.clip(clip).cloned() else { return };
                let fps = self.ed.fps();
                let keys: Vec<(Time, Vec2)> = samples
                    .iter()
                    .map(|(ts, p)| {
                        (fps.snap_round(to_timeline(&c, *ts)), *p / content.max(Vec2::ONE))
                    })
                    .filter(|(t, _)| *t >= c.start && *t < c.end())
                    .map(|(t, f)| (t - c.start, f))
                    .collect();
                let n = keys.len();
                self.ed.apply(tr("Maske takibi"), |p| {
                    let m = p
                        .sequence
                        .clip_mut(clip)
                        .and_then(|c| c.masks.get_mut(mask))
                        .ok_or(edit::EditError::ClipNotFound)?;
                    for (lt, f) in &keys {
                        m.center.set_key(*lt, *f);
                    }
                    Ok(())
                });
                self.toasts.success(format!("{n} {}", tr("takip keyframe'i oluşturuldu")));
            }
            (
                AnalysisKind::PlanarTrack { follower, target, fm, fsize, tm },
                Ok(AnalysisResult::Points(samples)),
            ) => {
                let p = &self.ed.project;
                let (Some(fc), Some(tc)) =
                    (p.sequence.clip(follower).cloned(), p.sequence.clip(target).cloned())
                else {
                    return;
                };
                let fps = self.ed.fps();
                let finv = fm.inverse();
                let keys: Vec<(Time, [Vec2; 4])> = samples
                    .iter()
                    .filter(|(_, pts)| pts.len() == 4)
                    .map(|(ts, pts)| {
                        let t = fps.snap_round(to_timeline(&tc, *ts));
                        // Köşe sabitleme, köşelerin dikdörtgen köşelerine göre kaymasını tutar
                        let base = [
                            Vec2::new(0.0, 0.0),
                            Vec2::new(1.0, 0.0),
                            Vec2::new(1.0, 1.0),
                            Vec2::new(0.0, 1.0),
                        ];
                        let c = [0, 1, 2, 3].map(|i| {
                            finv.transform_point2(tm.transform_point2(pts[i]))
                                / fsize.max(Vec2::ONE)
                                - base[i]
                        });
                        (t, c)
                    })
                    .filter(|(t, _)| *t >= fc.start && *t < fc.end())
                    .map(|(t, c)| (t - fc.start, c))
                    .collect();
                let n = keys.len();
                self.ed.apply(tr("Düzlemsel takip"), |p| {
                    let c = p.sequence.clip_mut(follower).ok_or(edit::EditError::ClipNotFound)?;
                    let cp = c.transform.corner_pin.get_or_insert_with(CornerPin::default);
                    for (lt, pts) in &keys {
                        for (i, a) in cp.corners.iter_mut().enumerate() {
                            a.set_key(*lt, pts[i]);
                        }
                    }
                    Ok(())
                });
                self.toasts.success(format!("{n} {}", tr("takip keyframe'i oluşturuldu")));
            }
            _ => {}
        }
    }

    /// Maskenin kapladığı bölgeyi klibin kendi görüntüsünde izler (merkez keyframe'leri).
    pub(crate) fn start_mask_track(&mut self, clip: ClipId, mask: usize) {
        let Some((c, a)) = self.media_of(clip) else {
            self.toasts.warn(tr("Takip için ileri yönde, sabit hızlı bir video klibi gerekir"));
            return;
        };
        let Some(v) = a.video.clone() else { return };
        let Some(m) = c.masks.get(mask) else { return };
        let (dw, dh) = v.display_size();
        let content = Vec2::new(dw as f32, dh as f32);
        let t0 = self.ed.playhead.clamp_to(c.start, c.end() - Time(1));
        let local = t0 - c.start;
        let center = m.center.eval(local) * content;
        let size = (m.size.eval(local) * content).max(Vec2::splat(16.0));
        let region = (center.x - size.x * 0.5, center.y - size.y * 0.5, size.x, size.y);
        let src_a = c.source_time_at(t0);
        let src_b = c.source_time_at(c.end() - Time(1));
        if src_b <= src_a {
            return;
        }
        let progress = Progress::default();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let p2 = progress.clone();
        let path = a.path.clone();
        std::thread::Builder::new()
            .name("regina-mask-track".into())
            .spawn(move || {
                let r = motion::analyze_track(&path, src_a, src_b, region, (dw, dh), &p2)
                    .map(AnalysisResult::Track);
                let _ = tx.send(r);
            })
            .ok();
        self.analysis = Some(AnalysisJob {
            kind: AnalysisKind::MaskTrack { clip, mask, content },
            progress,
            rx,
        });
        self.toasts.info(tr("Maske takibi başladı"));
    }

    /// Düzlemsel (4 köşe) takip: izleyen klibin köşe sabitleme noktaları alttaki videoda izlenir.
    pub(crate) fn start_planar_track(&mut self, follower: ClipId, target: ClipId) {
        let p = &self.ed.project;
        let t0 = self.ed.playhead;
        let (Some(fc), Some(tc)) =
            (p.sequence.clip(follower).cloned(), p.sequence.clip(target).cloned())
        else {
            return;
        };
        let Some(cp) = fc.transform.corner_pin.clone() else {
            self.ed.apply(tr("Köşe sabitleme"), |p| {
                if let Some(c) = p.sequence.clip_mut(follower) {
                    c.transform.corner_pin = Some(CornerPin::default());
                }
                Ok(())
            });
            self.toasts.info(tr(
                "Köşe sabitleme açıldı: dört köşeyi izlenecek yüzeyin köşelerine yerleştirip tekrar deneyin",
            ));
            return;
        };
        let Some(a) = tc.asset().and_then(|a| p.asset(a)).cloned() else { return };
        let Some(v) = a.video.clone() else { return };
        let (Some((fm, fsize)), Some((tm, _))) = (clip_bounds(p, &fc, t0), clip_bounds(p, &tc, t0))
        else {
            return;
        };
        if tc.reverse || tc.speed_ramp.is_some() || tc.is_freeze() {
            self.toasts.warn(tr("Takip için ileri yönde, sabit hızlı bir klip gerekir"));
            return;
        }
        let local = (t0 - fc.start).clamp_to(Time::ZERO, fc.duration);
        let corners = cp.eval(local);
        let (dw, dh) = v.display_size();
        let side = (dw.min(dh) as f32 * 0.06).max(12.0);
        let tinv = tm.inverse();
        let regions: Vec<(f32, f32, f32, f32)> = corners
            .iter()
            .map(|c| {
                let canvas = fm.transform_point2(*c * fsize);
                let px = tinv.transform_point2(canvas);
                (px.x - side * 0.5, px.y - side * 0.5, side, side)
            })
            .collect();
        let src_a = tc.source_time_at(t0.clamp_to(tc.start, tc.end() - Time(1)));
        let end_t = fc.end().min(tc.end());
        let src_b = tc.source_time_at((end_t - Time(1)).max(tc.start));
        if src_b <= src_a {
            return;
        }
        let progress = Progress::default();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let p2 = progress.clone();
        let path = a.path.clone();
        std::thread::Builder::new()
            .name("regina-planar-track".into())
            .spawn(move || {
                let r = motion::analyze_track_points(&path, src_a, src_b, &regions, (dw, dh), &p2)
                    .map(AnalysisResult::Points);
                let _ = tx.send(r);
            })
            .ok();
        self.analysis = Some(AnalysisJob {
            kind: AnalysisKind::PlanarTrack { follower, target, fm, fsize, tm },
            progress,
            rx,
        });
    }

    fn apply_reframe(&mut self, clip: ClipId, path: &[(Time, f32)]) -> usize {
        let p = &self.ed.project;
        let Some(c) = p.sequence.clip(clip).cloned() else { return 0 };
        let Some(v) = c.asset().and_then(|a| p.asset(a)).and_then(|a| a.video.clone()) else {
            return 0;
        };
        let (cw, ch) = v.display_size();
        let canvas = p.settings.size();
        let scale = (canvas.x / cw as f32).max(canvas.y / ch as f32);
        let mut keys = Vec::new();
        for (i, (ts, x)) in path.iter().enumerate() {
            if i % 3 != 0 && i + 1 != path.len() {
                continue;
            }
            let t = to_timeline(&c, *ts);
            if t < c.start || t >= c.end() {
                continue;
            }
            let off = regina_engine::smart_tools::reframe_offset(*x, cw as f32, scale, canvas.x);
            keys.push((t - c.start, off));
        }
        let n = keys.len();
        if n == 0 {
            return 0;
        }
        self.ed.apply(tr("Otomatik yeniden çerçevele"), |p| {
            let c = p.sequence.clip_mut(clip).ok_or(edit::EditError::ClipNotFound)?;
            c.fit = FitMode::Fill;
            let a = &mut c.transform.position;
            a.keys.clear();
            for (lt, x) in &keys {
                a.set_key(*lt, Vec2::new(*x, 0.0));
            }
            for k in &mut a.keys {
                k.interp = Interp::Linear;
            }
            Ok(())
        });
        n
    }

    fn apply_track(
        &mut self,
        follower: ClipId,
        target: ClipId,
        t0: Time,
        initial_pos: Vec2,
        p0: Vec2,
        samples: &[(Time, Vec2)],
    ) -> usize {
        let p = self.ed.project.clone();
        let (Some(fc), Some(tc)) = (p.sequence.clip(follower), p.sequence.clip(target)) else {
            return 0;
        };
        let speed = tc.speed.max(1e-6);
        let mut keys = Vec::new();
        for (ts, center) in samples {
            let t = tc.start + Time::from_seconds((*ts - tc.source_in).as_seconds() / speed);
            if t < t0 || t < fc.start || t >= fc.end() {
                continue;
            }
            let Some((m, _)) = clip_bounds(&p, tc, t) else { continue };
            let pp = m.transform_point2(*center);
            keys.push((t - fc.start, initial_pos + (pp - p0)));
        }
        let n = keys.len();
        if n == 0 {
            return 0;
        }
        self.ed.apply(tr("Hareket takibi"), |p| {
            let c = p.sequence.clip_mut(follower).ok_or(edit::EditError::ClipNotFound)?;
            let a = &mut c.transform.position;
            if !a.is_animated() {
                a.keys.clear();
            }
            // Takip aralığındaki eski keyframe'leri değiştir
            let (lo, hi) = (keys[0].0, keys[n - 1].0);
            a.keys.retain(|k| k.time < lo || k.time > hi);
            for (lt, v) in &keys {
                a.set_key(*lt, *v);
            }
            for k in &mut a.keys {
                k.interp = Interp::Linear;
            }
            Ok(())
        });
        n
    }
}
