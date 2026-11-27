//! Önizleme render önbelleği: ağır bölümlerin kareleri önceden birleştirilip diske (JPEG)
//! yazılır; oynatmada kompozisyon yerine önbellekten gösterilir.
//!
//! Her karenin anahtarı, o kareyi etkileyen her şeyin (klip durumu, iç zaman, iç içe
//! sekanslar, proje ayarları) özetidir; düzenleme o kareyi değiştirirse anahtar değişir.

use crate::eval::{EvalOptions, SyncProvider, build_frame};
use parking_lot::RwLock;
use regina_core::*;
use regina_media::VideoFrame;
use regina_render::{Renderer, hash_bytes, wgpu};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Önbellek kareleri bu ölçekte üretilir (proje çözünürlüğüne göre).
pub const CACHE_SCALE: f32 = 0.5;

/// Bir karenin önbellek anahtarı.
pub fn frame_signature(project: &Project, t: Time) -> u64 {
    let mut h: Vec<u8> = Vec::with_capacity(512);
    let s = &project.settings;
    h.extend_from_slice(
        format!("{}x{}|{:?}|{}|", s.width, s.height, s.background, s.linear_light).as_bytes(),
    );
    let fps = s.fps;
    let frame = fps.time_to_frame(t);
    h.extend_from_slice(&frame.to_le_bytes());
    let seq = &project.sequence;
    let mut nested = Vec::new();
    fn add(project: &Project, h: &mut Vec<u8>, nested: &mut Vec<SequenceId>, c: &Clip) {
        if let Ok(j) = serde_json::to_vec(c) {
            h.extend_from_slice(&j);
        }
        if let Some(a) = c.asset() {
            h.extend_from_slice(format!("{:?}", project.meta(a).color_space).as_bytes());
        }
        if let Some(n) = c.nested() {
            nested.push(n);
        }
    }
    for track in &seq.video_tracks {
        if !seq.video_track_visible(track) {
            continue;
        }
        for tr in &track.transitions {
            if let (Some(l), Some(r)) = (track.clip(tr.left), track.clip(tr.right)) {
                let (a, b) = tr.range(l.end());
                if t >= a && t < b {
                    if let Ok(j) = serde_json::to_vec(tr) {
                        h.extend_from_slice(&j);
                    }
                    add(project, &mut h, &mut nested, l);
                    add(project, &mut h, &mut nested, r);
                }
            }
        }
        if let Some(c) = track.clip_at(t) {
            add(project, &mut h, &mut nested, c);
            h.push(b'|');
        }
    }
    for n in nested {
        if let Some(sq) = project.sequence_by_id(n) {
            if let Ok(j) = serde_json::to_vec(sq) {
                h.extend_from_slice(&j);
            }
        }
    }
    hash_bytes(&h)
}

/// Bu karede kompozisyon ağır mı (efekt, geçiş, iç içe sekans, ayarlama katmanı, maske)?
pub fn is_heavy(project: &Project, t: Time) -> bool {
    let seq = &project.sequence;
    let mut layers = 0;
    for track in &seq.video_tracks {
        if !seq.video_track_visible(track) {
            continue;
        }
        if track.transitions.iter().any(|tr| {
            track.clip(tr.left).is_some_and(|l| {
                let (a, b) = tr.range(l.end());
                t >= a && t < b
            })
        }) {
            return true;
        }
        if let Some(c) = track.clip_at(t) {
            layers += 1;
            if !c.effects.is_empty()
                || !c.masks.is_empty()
                || c.nested().is_some()
                || matches!(c.source, ClipSource::Adjustment)
                || c.stabilize.is_some()
            {
                return true;
            }
        }
    }
    layers >= 3
}

/// Disk üzerinde JPEG kare önbelleği.
pub struct RenderCache {
    dir: PathBuf,
    index: RwLock<HashSet<u64>>,
}

impl RenderCache {
    pub fn new(dir: PathBuf) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&dir);
        let mut index = HashSet::new();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if let Some(hex) = name.strip_suffix(".jpg") {
                    if let Ok(k) = u64::from_str_radix(hex, 16) {
                        index.insert(k);
                    }
                }
            }
        }
        Arc::new(RenderCache { dir, index: RwLock::new(index) })
    }

    fn path(&self, key: u64) -> PathBuf {
        self.dir.join(format!("{key:016x}.jpg"))
    }

    pub fn contains(&self, key: u64) -> bool {
        self.index.read().contains(&key)
    }

    pub fn len(&self) -> usize {
        self.index.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Önbellekteki kareyi çözer.
    pub fn load(&self, key: u64) -> Option<VideoFrame> {
        if !self.contains(key) {
            return None;
        }
        let img = image::open(self.path(key)).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        Some(VideoFrame {
            width: w,
            height: h,
            pts: Time::ZERO,
            duration: Time::ZERO,
            data: img.into_raw(),
        })
    }

    pub fn store(&self, key: u64, w: u32, h: u32, rgba: &[u8]) -> bool {
        let Some(img) = image::RgbaImage::from_raw(w, h, rgba.to_vec()) else { return false };
        let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
        let Ok(file) = std::fs::File::create(self.path(key)) else { return false };
        let mut enc =
            image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 92);
        if enc.encode_image(&rgb).is_err() {
            return false;
        }
        self.index.write().insert(key);
        true
    }

    /// Tüm önbelleği siler.
    pub fn clear(&self) {
        let keys: Vec<u64> = self.index.write().drain().collect();
        for k in keys {
            let _ = std::fs::remove_file(self.path(k));
        }
    }

    pub fn size_bytes(&self) -> u64 {
        self.index
            .read()
            .iter()
            .filter_map(|k| std::fs::metadata(self.path(*k)).ok())
            .map(|m| m.len())
            .sum()
    }
}

/// Arka planda önbellek render işi.
pub struct CacheJob {
    pub done: Arc<AtomicU64>,
    pub total: u64,
    pub cancel: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl CacheJob {
    pub fn progress(&self) -> f32 {
        self.done.load(Ordering::Relaxed) as f32 / self.total.max(1) as f32
    }

    pub fn is_finished(&self) -> bool {
        self.handle.as_ref().is_none_or(|h| h.is_finished())
    }
}

/// `range` aralığındaki ağır (veya `all` ise tüm) kareleri önbelleğe render eder.
pub fn start_cache_render(
    project: Arc<Project>,
    range: (Time, Time),
    all: bool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    cache: Arc<RenderCache>,
) -> CacheJob {
    let fps = project.settings.fps;
    let n = fps.time_to_frame(range.1 - range.0).max(0) as u64;
    let done = Arc::new(AtomicU64::new(0));
    let cancel = Arc::new(AtomicBool::new(false));
    let handle = {
        let (done, cancel) = (done.clone(), cancel.clone());
        std::thread::Builder::new()
            .name("regina-render-cache".into())
            .spawn(move || {
                let mut renderer = Renderer::new(device, queue);
                let mut provider = SyncProvider::default();
                let opts = EvalOptions {
                    scale: CACHE_SCALE,
                    playing: false,
                    motion_blur: false,
                    placeholders: true,
                };
                for i in 0..n {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let t = range.0 + fps.frame_to_time(i as i64);
                    let key = frame_signature(&project, t);
                    if !cache.contains(key) && (all || is_heavy(&project, t)) {
                        let desc = build_frame(&project, t, &opts, &mut provider);
                        renderer.render(&desc);
                        if let Some(px) = renderer.read_output() {
                            cache.store(key, desc.width, desc.height, &px);
                        }
                    }
                    done.store(i + 1, Ordering::Relaxed);
                }
            })
            .ok()
    };
    CacheJob { done, total: n, cancel, handle }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let mut p = Project::default();
        let v1 = p.sequence.video_tracks[0].id;
        let c = Clip::new(
            "R",
            ClipSource::Color(Color::rgb(1.0, 0.0, 0.0)),
            Time::ZERO,
            Time::from_secs(4),
        );
        edit::insert_clip(&mut p, v1, c).expect("klip");
        p
    }

    #[test]
    fn signature_tracks_relevant_changes_only() {
        let mut p = project();
        let t = Time::from_secs(1);
        let a = frame_signature(&p, t);
        assert_eq!(a, frame_signature(&p, t), "kararlı");
        assert_ne!(a, frame_signature(&p, Time::from_secs(2)), "farklı kare");
        // Başka bir yerdeki değişiklik bu kareyi etkilemez
        let v2 = edit::add_track(&mut p, TrackKind::Video);
        let later = Clip::new(
            "T",
            ClipSource::Color(Color::WHITE),
            Time::from_secs(10),
            Time::from_secs(1),
        );
        edit::insert_clip(&mut p, v2, later).expect("klip");
        assert_eq!(a, frame_signature(&p, t));
        // Bu karedeki klibin değişmesi anahtarı değiştirir
        p.sequence.video_tracks[0].clips[0].opacity = Animatable::constant(0.5);
        assert_ne!(a, frame_signature(&p, t));
        assert!(!is_heavy(&p, t));
        p.sequence.video_tracks[0].clips[0].effects.push(Effect::new(EffectKind::Sepia));
        assert!(is_heavy(&p, t));
    }

    #[test]
    fn cache_roundtrip_and_background_render() {
        let dir = std::env::temp_dir().join(format!("regina-rc-{}", std::process::id()));
        let cache = RenderCache::new(dir.clone());
        cache.clear();
        let rgba: Vec<u8> = (0..16 * 8).flat_map(|_| [200u8, 40, 40, 255]).collect();
        assert!(cache.store(42, 16, 8, &rgba));
        let f = cache.load(42).expect("yükle");
        assert_eq!((f.width, f.height), (16, 8));
        assert!((f.data[0] as i32 - 200).abs() < 8);
        // Yeniden açınca dizin diskten okunur
        let again = RenderCache::new(dir.clone());
        assert!(again.contains(42));
        again.clear();
        assert!(again.is_empty());
        // Arka plan render (GPU varsa)
        let Some((device, queue)) = regina_render::headless_device() else { return };
        let mut p = project();
        p.settings.width = 64;
        p.settings.height = 32;
        p.sequence.video_tracks[0].clips[0].effects.push(Effect::new(EffectKind::Invert));
        let p = Arc::new(p);
        let job = start_cache_render(
            p.clone(),
            (Time::ZERO, Time::from_millis(500)),
            false,
            device,
            queue,
            again.clone(),
        );
        let t0 = std::time::Instant::now();
        while !job.is_finished() && t0.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(job.progress(), 1.0);
        let key = frame_signature(&p, Time::from_millis(100));
        let f = again.load(key).expect("önbellekte");
        assert_eq!((f.width, f.height), (32, 16));
        // Ters çevrilmiş kırmızı → camgöbeği
        assert!(f.data[0] < 40 && f.data[1] > 200, "{:?}", &f.data[..4]);
        again.clear();
        let _ = std::fs::remove_dir_all(dir);
    }
}
