//! Önizleme kare sunucusu.
//!
//! Timeline'daki her etkin klip için ayrı bir "şerit" (lane) iş parçacığı bir
//! [`VideoDecoder`] tutar. Arayüz her karede istenen kaynak zamanını bildirir; şerit
//! oynatma sırasında önden çözer, scrub sırasında yalnızca son isteği çözer. Arayüz hiçbir
//! zaman çözmeyi beklemez: hazır en yakın kare gösterilir.

use parking_lot::{Condvar, Mutex, RwLock};
use regina_core::{AssetId, Time};
use regina_media::VideoDecoder;
use regina_media::VideoFrame;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Oynatma sırasında önden çözülecek kare sayısı.
const AHEAD: usize = 6;
/// Şeritte tutulacak en fazla kare.
const MAX_FRAMES: usize = 16;

#[derive(Clone, Copy, PartialEq)]
struct Request {
    t: Time,
    playing: bool,
    max: (u32, u32),
    seq: u64,
}

struct LaneShared {
    req: Mutex<Request>,
    cv: Condvar,
    frames: Mutex<VecDeque<Arc<VideoFrame>>>,
    stop: AtomicBool,
    failed: AtomicBool,
    last_access: Mutex<Instant>,
}

struct Lane {
    shared: Arc<LaneShared>,
    path: PathBuf,
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.cv.notify_all();
    }
}

fn covering(frames: &VecDeque<Arc<VideoFrame>>, t: Time) -> Option<Arc<VideoFrame>> {
    frames.iter().find(|f| f.pts <= t && t < f.end()).cloned()
}

fn nearest(frames: &VecDeque<Arc<VideoFrame>>, t: Time) -> Option<Arc<VideoFrame>> {
    frames.iter().min_by_key(|f| (f.pts - t).abs()).cloned()
}

fn lane_thread(path: PathBuf, shared: Arc<LaneShared>, repaint: Arc<dyn Fn() + Send + Sync>) {
    let init = *shared.req.lock();
    let mut dec = match VideoDecoder::open(&path, Some(init.max)) {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("decoder açılamadı {}: {e}", path.display());
            shared.failed.store(true, Ordering::SeqCst);
            repaint();
            return;
        }
    };
    let mut last_seq = u64::MAX;
    let mut last_pts: Option<Time> = None;
    let mut eof_at: Option<Time> = None;
    loop {
        let req = {
            let mut g = shared.req.lock();
            loop {
                if shared.stop.load(Ordering::SeqCst) {
                    return;
                }
                if g.seq != last_seq {
                    break;
                }
                if g.playing && eof_at.is_none() {
                    let fr = shared.frames.lock();
                    let ahead = fr.iter().filter(|f| f.end() > g.t).count();
                    if ahead < AHEAD {
                        break;
                    }
                }
                shared.cv.wait_for(&mut g, Duration::from_millis(40));
            }
            *g
        };
        let new_request = req.seq != last_seq;
        last_seq = req.seq;
        if dec.max_size() != Some(req.max) {
            dec.set_max_size(Some(req.max));
            shared.frames.lock().clear();
        }
        if new_request {
            // İstek EOF'un gerisine döndüyse yeniden çözmeye izin ver.
            if let Some(e) = eof_at {
                if req.t < e {
                    eof_at = None;
                }
            }
        }
        let target = {
            let fr = shared.frames.lock();
            match covering(&fr, req.t) {
                None => Some(req.t),
                Some(_) if req.playing => {
                    let last_end = fr
                        .iter()
                        .filter(|f| f.pts >= req.t || f.end() > req.t)
                        .map(|f| f.end())
                        .max();
                    match last_end {
                        Some(e) if eof_at.is_none() => Some(e),
                        _ => None,
                    }
                }
                Some(_) => None,
            }
        };
        let Some(target) = target else { continue };
        match dec.frame_at(target) {
            Ok(Some(f)) => {
                if last_pts == Some(f.pts) && target > f.pts {
                    // İlerleme yok: dosya sonu
                    eof_at = Some(target);
                }
                last_pts = Some(f.pts);
                let mut fr = shared.frames.lock();
                if !fr.iter().any(|x| x.pts == f.pts) {
                    let pos = fr.iter().position(|x| x.pts > f.pts).unwrap_or(fr.len());
                    fr.insert(pos, f);
                }
                // Eski kareleri at
                let keep_from = req.t - Time::from_millis(200);
                while fr.len() > 2 && fr.front().is_some_and(|x| x.end() < keep_from) {
                    fr.pop_front();
                }
                while fr.len() > MAX_FRAMES {
                    // İstek zamanından en uzak olanı at
                    let far = fr
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, x)| (x.pts - req.t).abs())
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    fr.remove(far);
                }
                drop(fr);
                repaint();
            }
            Ok(None) => {
                eof_at = Some(target);
            }
            Err(e) => {
                tracing::debug!("çözme hatası {}: {e}", path.display());
                eof_at = Some(target);
            }
        }
    }
}

pub struct FrameServer {
    lanes: Mutex<HashMap<u64, Lane>>,
    stills: RwLock<HashMap<(AssetId, (u32, u32)), Arc<VideoFrame>>>,
    stills_pending: Mutex<std::collections::HashSet<(AssetId, (u32, u32))>>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    seq: Mutex<u64>,
}

impl FrameServer {
    pub fn new(repaint: Arc<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(FrameServer {
            lanes: Mutex::default(),
            stills: RwLock::default(),
            stills_pending: Mutex::default(),
            repaint,
            seq: Mutex::new(0),
        })
    }

    /// `lane` şeridindeki `path` dosyasından `t` kaynak zamanının karesi (veya hazır olan en yakın kare).
    /// İkinci değer: kare tam olarak istenen zamana mı ait.
    pub fn frame(
        &self,
        lane: u64,
        path: &Path,
        t: Time,
        playing: bool,
        max: (u32, u32),
    ) -> (Option<Arc<VideoFrame>>, bool) {
        let shared = self.lane(lane, path, t, playing, max);
        if shared.failed.load(Ordering::SeqCst) {
            return (None, true);
        }
        let fr = shared.frames.lock();
        if let Some(f) = covering(&fr, t) {
            return (Some(f), true);
        }
        (nearest(&fr, t), false)
    }

    /// Şeridi açıp `t` için çözmeye başlar (sonucu beklemez).
    pub fn prefetch(&self, lane: u64, path: &Path, t: Time, max: (u32, u32)) {
        let _ = self.lane(lane, path, t, false, max);
    }

    fn lane(
        &self,
        lane: u64,
        path: &Path,
        t: Time,
        playing: bool,
        max: (u32, u32),
    ) -> Arc<LaneShared> {
        let mut lanes = self.lanes.lock();
        if lanes.get(&lane).is_some_and(|l| l.path != path) {
            lanes.remove(&lane);
        }
        let entry = lanes.entry(lane).or_insert_with(|| {
            let shared = Arc::new(LaneShared {
                req: Mutex::new(Request { t, playing, max, seq: 0 }),
                cv: Condvar::new(),
                frames: Mutex::new(VecDeque::new()),
                stop: AtomicBool::new(false),
                failed: AtomicBool::new(false),
                last_access: Mutex::new(Instant::now()),
            });
            let s2 = shared.clone();
            let p = path.to_path_buf();
            let repaint = self.repaint.clone();
            let _ = std::thread::Builder::new()
                .name("regina-decode".into())
                .spawn(move || lane_thread(p, s2, repaint));
            Lane { shared, path: path.to_path_buf() }
        });
        let shared = entry.shared.clone();
        drop(lanes);
        *shared.last_access.lock() = Instant::now();
        {
            let mut r = shared.req.lock();
            if r.t != t || r.playing != playing || r.max != max {
                let mut seq = self.seq.lock();
                *seq += 1;
                *r = Request { t, playing, max, seq: *seq };
                drop(r);
                shared.cv.notify_all();
            }
        }
        shared
    }

    /// Görsel dosyasını (arka planda) yükler; hazır değilse `None`.
    pub fn still(
        self: &Arc<Self>,
        asset: AssetId,
        path: &Path,
        max: (u32, u32),
    ) -> Option<Arc<VideoFrame>> {
        // Boyut kovaları: sık yeniden yüklemeyi önler
        let bucket = (max.0.next_power_of_two().min(8192), max.1.next_power_of_two().min(8192));
        let key = (asset, bucket);
        if let Some(f) = self.stills.read().get(&key) {
            return Some(f.clone());
        }
        // Daha küçük/büyük bir sürüm varsa onu geçici kullan
        let fallback =
            self.stills.read().iter().find(|((a, _), _)| *a == asset).map(|(_, f)| f.clone());
        if self.stills_pending.lock().insert(key) {
            let me = self.clone();
            let path = path.to_path_buf();
            std::thread::spawn(move || {
                match regina_media::still::load_image(&path, Some(bucket)) {
                    Ok(f) => {
                        me.stills.write().insert(key, Arc::new(f));
                    }
                    Err(e) => tracing::warn!("görsel yüklenemedi {}: {e}", path.display()),
                }
                me.stills_pending.lock().remove(&key);
                (me.repaint)();
            });
        }
        fallback
    }

    /// Uzun süredir kullanılmayan şeritleri kapatır.
    pub fn gc(&self, idle: Duration) {
        let mut lanes = self.lanes.lock();
        lanes.retain(|_, l| l.shared.last_access.lock().elapsed() < idle);
    }

    pub fn lane_count(&self) -> usize {
        self.lanes.lock().len()
    }

    /// Tüm şeritleri ve görselleri unutur (ör. proje değişince).
    pub fn clear(&self) {
        self.lanes.lock().clear();
        self.stills.write().clear();
    }
}
