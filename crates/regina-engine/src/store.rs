//! Medya deposu: varlıklardan türetilen veriler (uyumlanmış ses, küçük resim, film şeridi,
//! dalga formu, proxy) ve bunları üreten arka plan işleri.

use crate::jobs::JobPool;
use crossbeam_channel::{Receiver, Sender, unbounded};
use parking_lot::{Mutex, RwLock};
use regina_core::{AssetId, MediaAsset, MediaKind, Time};
use regina_media::VideoFrame;
use regina_media::audio::PcmFile;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Film şeridi karo boyutu.
pub const STRIP_TILE: (u32, u32) = (96, 54);
/// Dalga formunda saniyedeki tepe sayısı.
pub const PEAKS_PER_SECOND: u32 = 200;

/// Yatay karo atlası: `count` adet `STRIP_TILE` boyutlu küçük resim.
pub struct Filmstrip {
    pub image: VideoFrame,
    pub count: usize,
    pub duration: Time,
}

pub struct Peaks {
    pub per_second: u32,
    pub data: Vec<[f32; 2]>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DerivedKind {
    Audio,
    Thumbnail,
    Filmstrip,
    Peaks,
    Proxy,
}

#[derive(Clone, Debug)]
pub enum StoreEvent {
    Ready(AssetId, DerivedKind),
    Progress(AssetId, DerivedKind, f32),
    Failed(AssetId, DerivedKind, String),
}

pub struct MediaStore {
    cache_dir: PathBuf,
    pcm: RwLock<HashMap<AssetId, Arc<PcmFile>>>,
    thumbs: RwLock<HashMap<AssetId, Arc<VideoFrame>>>,
    strips: RwLock<HashMap<AssetId, Arc<Filmstrip>>>,
    peaks: RwLock<HashMap<AssetId, Arc<Peaks>>>,
    proxies: RwLock<HashMap<AssetId, PathBuf>>,
    progress: RwLock<HashMap<(AssetId, DerivedKind), f32>>,
    pending: Mutex<HashSet<(AssetId, DerivedKind)>>,
    failed: Mutex<HashSet<(AssetId, DerivedKind)>>,
    pool: JobPool,
    tx: Sender<StoreEvent>,
    rx: Receiver<StoreEvent>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    sample_rate: u32,
}

/// Dosyayı tanımlayan önbellek anahtarı: yol + boyut + değişiklik zamanı.
pub fn file_key(path: &Path) -> String {
    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let h = regina_render::hash_bytes(format!("{}|{size}|{mtime}", path.display()).as_bytes());
    format!("{h:016x}")
}

pub fn default_cache_dir() -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("Regina")
}

impl MediaStore {
    pub fn new(
        cache_dir: PathBuf,
        sample_rate: u32,
        repaint: Arc<dyn Fn() + Send + Sync>,
    ) -> Arc<Self> {
        let _ = std::fs::create_dir_all(cache_dir.join("audio"));
        let _ = std::fs::create_dir_all(cache_dir.join("proxy"));
        let threads =
            std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 6);
        let (tx, rx) = unbounded();
        Arc::new(MediaStore {
            cache_dir,
            pcm: RwLock::default(),
            thumbs: RwLock::default(),
            strips: RwLock::default(),
            peaks: RwLock::default(),
            proxies: RwLock::default(),
            progress: RwLock::default(),
            pending: Mutex::default(),
            failed: Mutex::default(),
            pool: JobPool::new("regina-media", threads),
            tx,
            rx,
            repaint,
            sample_rate,
        })
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Kullanıcı arayüzü için olaylar.
    pub fn events(&self) -> Vec<StoreEvent> {
        self.rx.try_iter().collect()
    }

    pub fn pending_jobs(&self) -> usize {
        self.pool.pending()
    }

    pub fn pcm(&self, id: AssetId) -> Option<Arc<PcmFile>> {
        self.pcm.read().get(&id).cloned()
    }

    pub fn thumbnail(&self, id: AssetId) -> Option<Arc<VideoFrame>> {
        self.thumbs.read().get(&id).cloned()
    }

    pub fn filmstrip(&self, id: AssetId) -> Option<Arc<Filmstrip>> {
        self.strips.read().get(&id).cloned()
    }

    pub fn peaks(&self, id: AssetId) -> Option<Arc<Peaks>> {
        self.peaks.read().get(&id).cloned()
    }

    pub fn proxy(&self, id: AssetId) -> Option<PathBuf> {
        self.proxies.read().get(&id).cloned()
    }

    pub fn progress(&self, id: AssetId, kind: DerivedKind) -> Option<f32> {
        self.progress.read().get(&(id, kind)).copied()
    }

    pub fn is_pending(&self, id: AssetId, kind: DerivedKind) -> bool {
        self.pending.lock().contains(&(id, kind))
    }

    /// Süren işler ve ilerlemeleri (iş merkezi için).
    pub fn pending_list(&self) -> Vec<(AssetId, DerivedKind, f32)> {
        let prog = self.progress.read();
        let mut v: Vec<(AssetId, DerivedKind, f32)> = self
            .pending
            .lock()
            .iter()
            .map(|k| (k.0, k.1, prog.get(k).copied().unwrap_or(0.0)))
            .collect();
        v.sort_by_key(|(a, k, _)| (a.as_u64(), *k as u8));
        v
    }

    /// Başarısız işler.
    pub fn failed_list(&self) -> Vec<(AssetId, DerivedKind)> {
        let mut v: Vec<(AssetId, DerivedKind)> = self.failed.lock().iter().copied().collect();
        v.sort_by_key(|(a, k)| (a.as_u64(), *k as u8));
        v
    }

    /// Başarısız bir işi yeniden dener.
    pub fn retry(self: &Arc<Self>, asset: &MediaAsset, kind: DerivedKind) {
        self.failed.lock().remove(&(asset.id, kind));
        if kind == DerivedKind::Proxy {
            self.make_proxy(asset);
        } else {
            self.ensure_kind(asset, kind);
        }
    }

    /// Bir varlık için gereken tüm türetilmiş verileri (yoksa) üretmeye başlar.
    pub fn ensure(self: &Arc<Self>, asset: &MediaAsset) {
        if asset.missing {
            return;
        }
        if asset.has_audio() {
            self.ensure_kind(asset, DerivedKind::Audio);
        }
        if asset.has_video() {
            self.ensure_kind(asset, DerivedKind::Thumbnail);
            if asset.kind == MediaKind::Video {
                self.ensure_kind(asset, DerivedKind::Filmstrip);
            }
        }
        if let Some(p) = &asset.proxy {
            if p.exists() {
                self.proxies.write().insert(asset.id, p.clone());
            }
        }
    }

    /// Varlığa ait önbellekleri unutur (yeniden bağlama sonrası).
    pub fn forget(&self, id: AssetId) {
        self.pcm.write().remove(&id);
        self.thumbs.write().remove(&id);
        self.strips.write().remove(&id);
        self.peaks.write().remove(&id);
        self.proxies.write().remove(&id);
        self.failed.lock().retain(|(a, _)| *a != id);
    }

    fn ensure_kind(self: &Arc<Self>, asset: &MediaAsset, kind: DerivedKind) {
        let id = asset.id;
        let present = match kind {
            DerivedKind::Audio => self.pcm.read().contains_key(&id),
            DerivedKind::Thumbnail => self.thumbs.read().contains_key(&id),
            DerivedKind::Filmstrip => self.strips.read().contains_key(&id),
            DerivedKind::Peaks => self.peaks.read().contains_key(&id),
            DerivedKind::Proxy => self.proxies.read().contains_key(&id),
        };
        if present || self.failed.lock().contains(&(id, kind)) {
            return;
        }
        if !self.pending.lock().insert((id, kind)) {
            return;
        }
        let me = self.clone();
        let asset = asset.clone();
        self.pool.spawn(move || {
            let result = me.produce(&asset, kind);
            me.pending.lock().remove(&(id, kind));
            me.progress.write().remove(&(id, kind));
            match result {
                Ok(()) => {
                    let _ = me.tx.send(StoreEvent::Ready(id, kind));
                    if kind == DerivedKind::Audio {
                        // Dalga formu ses hazır olunca hesaplanır.
                        me.ensure_kind(&asset, DerivedKind::Peaks);
                    }
                }
                Err(e) => {
                    tracing::warn!("{} için {:?} üretilemedi: {e}", asset.name, kind);
                    me.failed.lock().insert((id, kind));
                    let _ = me.tx.send(StoreEvent::Failed(id, kind, e));
                }
            }
            (me.repaint)();
        });
    }

    fn set_progress(&self, id: AssetId, kind: DerivedKind, p: f32) {
        self.progress.write().insert((id, kind), p);
        let _ = self.tx.send(StoreEvent::Progress(id, kind, p));
        (self.repaint)();
    }

    fn produce(&self, asset: &MediaAsset, kind: DerivedKind) -> Result<(), String> {
        match kind {
            DerivedKind::Audio => {
                let key = file_key(&asset.path);
                let out =
                    self.cache_dir.join("audio").join(format!("{key}_{}.pcm", self.sample_rate));
                if !out.exists() {
                    regina_media::audio::conform_audio(&asset.path, &out, self.sample_rate, |p| {
                        self.set_progress(asset.id, kind, p);
                        true
                    })
                    .map_err(|e| e.to_string())?;
                }
                let pcm = PcmFile::open(&out).map_err(|e| e.to_string())?;
                self.pcm.write().insert(asset.id, Arc::new(pcm));
                Ok(())
            }
            DerivedKind::Thumbnail => {
                let rotation = asset.video.as_ref().map(|v| v.rotation).unwrap_or(0);
                let f = regina_media::thumbs::thumbnail(
                    &asset.path,
                    None,
                    asset.duration,
                    rotation,
                    (320, 180),
                )
                .map_err(|e| e.to_string())?;
                self.thumbs.write().insert(asset.id, Arc::new(f));
                Ok(())
            }
            DerivedKind::Filmstrip => {
                let duration = asset.duration.unwrap_or(Time::from_secs(1));
                let count = ((duration.as_seconds() / 1.5).ceil() as usize).clamp(4, 80);
                let rotation = asset.video.as_ref().map(|v| v.rotation).unwrap_or(0);
                let frames = regina_media::thumbs::filmstrip(
                    &asset.path,
                    duration,
                    count,
                    rotation,
                    STRIP_TILE,
                    || false,
                )
                .map_err(|e| e.to_string())?;
                let (tw, th) = STRIP_TILE;
                let mut atlas = VideoFrame {
                    width: tw * count as u32,
                    height: th,
                    pts: Time::ZERO,
                    duration,
                    data: vec![0; (tw * count as u32 * th * 4) as usize],
                };
                for (i, (_, f)) in frames.iter().enumerate().take(count) {
                    // Karoya ortalayarak kopyala (en-boy korunur)
                    let ox = i as u32 * tw + (tw.saturating_sub(f.width)) / 2;
                    let oy = (th.saturating_sub(f.height)) / 2;
                    for y in 0..f.height.min(th) {
                        let src = (y * f.width * 4) as usize;
                        let dst = (((oy + y) * atlas.width + ox) * 4) as usize;
                        let n = (f.width.min(tw) * 4) as usize;
                        atlas.data[dst..dst + n].copy_from_slice(&f.data[src..src + n]);
                    }
                }
                self.strips
                    .write()
                    .insert(asset.id, Arc::new(Filmstrip { image: atlas, count, duration }));
                Ok(())
            }
            DerivedKind::Peaks => {
                let pcm = self.pcm(asset.id).ok_or("ses hazır değil")?;
                let per = (pcm.sample_rate() / PEAKS_PER_SECOND).max(1) as usize;
                let data = pcm.peaks(per);
                self.peaks
                    .write()
                    .insert(asset.id, Arc::new(Peaks { per_second: PEAKS_PER_SECOND, data }));
                Ok(())
            }
            DerivedKind::Proxy => {
                let key = file_key(&asset.path);
                let out = self.cache_dir.join("proxy").join(format!("{key}_540p.mp4"));
                if !out.exists() {
                    crate::proxy::make_proxy(&asset.path, &out, asset, |p| {
                        self.set_progress(asset.id, kind, p);
                        true
                    })?;
                }
                self.proxies.write().insert(asset.id, out);
                Ok(())
            }
        }
    }

    /// Proxy üretimini başlatır.
    pub fn make_proxy(self: &Arc<Self>, asset: &MediaAsset) {
        self.failed.lock().remove(&(asset.id, DerivedKind::Proxy));
        self.ensure_kind(asset, DerivedKind::Proxy);
    }

    /// Önbellek klasörünün boyutu (bayt).
    pub fn cache_size(&self) -> u64 {
        fn dir_size(p: &Path) -> u64 {
            std::fs::read_dir(p)
                .map(|rd| {
                    rd.filter_map(Result::ok)
                        .map(|e| {
                            let path = e.path();
                            if path.is_dir() {
                                dir_size(&path)
                            } else {
                                e.metadata().map(|m| m.len()).unwrap_or(0)
                            }
                        })
                        .sum()
                })
                .unwrap_or(0)
        }
        dir_size(&self.cache_dir)
    }

    /// Disk önbelleğini temizler (kullanımdaki dosyalar hariç).
    pub fn clear_disk_cache(&self) {
        let in_use: HashSet<PathBuf> = self.proxies.read().values().cloned().collect();
        for sub in ["proxy"] {
            if let Ok(rd) = std::fs::read_dir(self.cache_dir.join(sub)) {
                for e in rd.filter_map(Result::ok) {
                    if !in_use.contains(&e.path()) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
        // Ses önbelleği mmap ile açık olabilir; açık olmayanları sil.
        if let Ok(rd) = std::fs::read_dir(self.cache_dir.join("audio")) {
            for e in rd.filter_map(Result::ok) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

impl regina_audio::PcmSource for MediaStore {
    fn pcm(&self, asset: AssetId) -> Option<Arc<PcmFile>> {
        MediaStore::pcm(self, asset)
    }
}
