//! Video çözme: kare-doğru seek ve RGBA kare üretimi.

use crate::probe::{best_video_stream, stream_fps};
use crate::{MediaError, Result, init};
use ffmpeg::software::scaling;
use ffmpeg_next as ffmpeg;
use regina_core::{Rational, Time};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Çözülmüş, RGBA8 (ön-çarpılmamış, sıkı paketlenmiş) bir kare.
#[derive(Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    /// Kaynak dosyadaki zaman (dosya başı = 0).
    pub pts: Time,
    pub duration: Time,
    /// width * height * 4 bayt.
    pub data: Vec<u8>,
}

impl std::fmt::Debug for VideoFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoFrame")
            .field("size", &(self.width, self.height))
            .field("pts", &self.pts)
            .finish()
    }
}

impl VideoFrame {
    pub fn byte_size(&self) -> usize {
        self.data.len()
    }

    pub fn end(&self) -> Time {
        self.pts + self.duration
    }

    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let mut data = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..width * height {
            data.extend_from_slice(&rgba);
        }
        VideoFrame { width, height, pts: Time::ZERO, duration: Time::MAX, data }
    }
}

/// Bir video dosyasını sırayla veya rastgele erişimle çözer.
pub struct VideoDecoder {
    path: PathBuf,
    input: ffmpeg::format::context::Input,
    decoder: ffmpeg::decoder::Video,
    stream_index: usize,
    time_base: (i32, i32),
    /// Kap (container) başlangıç zamanı (stream zaman tabanında); kareler buna göre 0'lanır.
    start_offset: i64,
    fps: Rational,
    frame_duration: Time,
    max_size: Option<(u32, u32)>,
    scaler: Option<(ffmpeg::format::Pixel, u32, u32, u32, u32, scaling::Context)>,
    /// Son döndürülen kare.
    current: Option<Arc<VideoFrame>>,
    /// Hedefin ötesinde çözülmüş, henüz döndürülmemiş ham kare.
    lookahead: Option<(ffmpeg::frame::Video, Time)>,
    eof: bool,
    /// Decoder'a EOF gönderildi mi (sondaki kareleri boşaltmak için).
    flushed: bool,
    width: u32,
    height: u32,
    /// Donanım çözme (D3D11VA) etkin mi.
    hardware: bool,
}

/// Varsayılan donanım çözme tercihi (uygulama ayarı).
static HW_DEFAULT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Yeni açılan decoder'lar için donanım çözmeyi açar/kapatır.
pub fn set_hardware_decode(on: bool) {
    HW_DEFAULT.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn hardware_decode_default() -> bool {
    HW_DEFAULT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Platformun donanım çözme türü ve yüzey biçimi.
fn hw_kind() -> Option<(ffmpeg::ffi::AVHWDeviceType, ffmpeg::ffi::AVPixelFormat)> {
    use ffmpeg::ffi::{AVHWDeviceType as T, AVPixelFormat as P};
    if cfg!(windows) {
        Some((T::AV_HWDEVICE_TYPE_D3D11VA, P::AV_PIX_FMT_D3D11))
    } else if cfg!(target_os = "macos") {
        Some((T::AV_HWDEVICE_TYPE_VIDEOTOOLBOX, P::AV_PIX_FMT_VIDEOTOOLBOX))
    } else if cfg!(target_os = "linux") {
        Some((T::AV_HWDEVICE_TYPE_VAAPI, P::AV_PIX_FMT_VAAPI))
    } else {
        None
    }
}

/// Paylaşılan donanım aygıt bağlamı (Windows D3D11VA, macOS VideoToolbox, Linux VAAPI).
struct HwDevice(*mut ffmpeg::ffi::AVBufferRef);
// SAFETY: AVBufferRef referans sayımlıdır ve iş parçacıkları arasında paylaşılabilir.
unsafe impl Send for HwDevice {}
unsafe impl Sync for HwDevice {}

/// Linux: FFmpeg derlemesi VA-API kütüphanelerini gecikmeli yükler ve bulamazsa süreci durdurur
/// (implib-gen); aygıt açılmadan önce kütüphanelerin yüklenebildiği denetlenir.
#[cfg(target_os = "linux")]
fn vaapi_libraries_present() -> bool {
    use std::ffi::{c_char, c_int, c_void};
    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    const RTLD_LAZY: c_int = 1;
    [c"libva.so.2", c"libva-drm.so.2", c"libva-x11.so.2"].iter().all(|name| {
        // SAFETY: NUL sonlu sabit ad; başarılı tanıtıcı hemen kapatılır.
        let h = unsafe { dlopen(name.as_ptr(), RTLD_LAZY) };
        if h.is_null() {
            return false;
        }
        unsafe { dlclose(h) };
        true
    })
}

fn hw_device() -> Option<*mut ffmpeg::ffi::AVBufferRef> {
    static DEV: std::sync::OnceLock<Option<HwDevice>> = std::sync::OnceLock::new();
    DEV.get_or_init(|| {
        let (kind, _) = hw_kind()?;
        #[cfg(target_os = "linux")]
        if !vaapi_libraries_present() {
            tracing::info!("donanım çözme kullanılamıyor: libva bulunamadı");
            return None;
        }
        let mut dev: *mut ffmpeg::ffi::AVBufferRef = std::ptr::null_mut();
        // SAFETY: çıkış işaretçisi geçerli; başarısızlıkta null kalır.
        let r = unsafe {
            ffmpeg::ffi::av_hwdevice_ctx_create(
                &mut dev,
                kind,
                std::ptr::null(),
                std::ptr::null_mut(),
                0,
            )
        };
        if r < 0 || dev.is_null() {
            tracing::info!("donanım çözme kullanılamıyor ({kind:?}, {r})");
            None
        } else {
            Some(HwDevice(dev))
        }
    })
    .as_ref()
    .map(|d| d.0)
}

/// Donanım yüzeyi biçimini seçer; desteklenmiyorsa yazılım biçimine düşer.
unsafe extern "C" fn pick_hw_format(
    _ctx: *mut ffmpeg::ffi::AVCodecContext,
    fmts: *const ffmpeg::ffi::AVPixelFormat,
) -> ffmpeg::ffi::AVPixelFormat {
    use ffmpeg::ffi::AVPixelFormat;
    let want = hw_kind().map(|k| k.1);
    // SAFETY: FFmpeg, AV_PIX_FMT_NONE ile biten geçerli bir dizi verir.
    unsafe {
        let mut p = fmts;
        while *p != AVPixelFormat::AV_PIX_FMT_NONE {
            if Some(*p) == want {
                return *p;
            }
            p = p.add(1);
        }
        *fmts
    }
}

/// Bu kadar ileriye kadar seek yerine sırayla çözülür.
const FORWARD_DECODE_LIMIT: Time = Time::from_millis(2000);

impl VideoDecoder {
    /// Dosyayı açar. `max_size` verilirse kareler en-boy oranı korunarak bu kutuya sığdırılır.
    pub fn open(path: &Path, max_size: Option<(u32, u32)>) -> Result<Self> {
        Self::open_with(path, max_size, hardware_decode_default())
    }

    /// Donanım çözme tercihiyle açar (başarısız olursa yazılıma düşer).
    pub fn open_with(path: &Path, max_size: Option<(u32, u32)>, hardware: bool) -> Result<Self> {
        init();
        let input = ffmpeg::format::input(path)?;
        Self::from_input_hw(input, path, max_size, hardware)
    }

    /// Önceden açılmış bir giriş bağlamından (ör. ekran yakalama aygıtı) decoder oluşturur.
    pub fn from_input(
        input: ffmpeg::format::context::Input,
        path: &Path,
        max_size: Option<(u32, u32)>,
    ) -> Result<Self> {
        Self::from_input_hw(input, path, max_size, false)
    }

    fn from_input_hw(
        input: ffmpeg::format::context::Input,
        path: &Path,
        max_size: Option<(u32, u32)>,
        hardware: bool,
    ) -> Result<Self> {
        let stream = best_video_stream(&input).ok_or(MediaError::NoStream)?;
        let stream_index = stream.index();
        let tb = stream.time_base();
        let fps = stream_fps(&stream);
        let mut ctx = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(16);
        let hw_dev = if hardware { hw_device() } else { None };
        if let Some(dev) = hw_dev {
            // SAFETY: bağlam henüz açılmadı; aygıt başvurusu kopyalanır.
            unsafe {
                let raw = ctx.as_mut_ptr();
                (*raw).hw_device_ctx = ffmpeg::ffi::av_buffer_ref(dev);
                (*raw).get_format = Some(pick_hw_format);
            }
        } else {
            ctx.set_threading(ffmpeg::codec::threading::Config {
                kind: ffmpeg::codec::threading::Type::Frame,
                count: threads,
            });
        }
        let decoder = ctx.decoder().video()?;
        let container_start = unsafe { (*input.as_ptr()).start_time };
        let start_offset = if container_start == ffmpeg::ffi::AV_NOPTS_VALUE {
            0
        } else {
            // AV_TIME_BASE → stream tabanı
            Time::from_timebase(container_start, 1, ffmpeg::ffi::AV_TIME_BASE)
                .to_timebase(tb.numerator(), tb.denominator())
        };
        let (width, height) = (decoder.width(), decoder.height());
        Ok(VideoDecoder {
            path: path.to_path_buf(),
            input,
            decoder,
            stream_index,
            time_base: (tb.numerator(), tb.denominator()),
            start_offset,
            fps,
            frame_duration: fps.frame_duration(),
            max_size,
            scaler: None,
            current: None,
            lookahead: None,
            eof: false,
            flushed: false,
            width,
            height,
            hardware: hw_dev.is_some(),
        })
    }

    /// Donanım çözme kullanılıyor mu.
    pub fn is_hardware(&self) -> bool {
        self.hardware
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn fps(&self) -> Rational {
        self.fps
    }

    pub fn source_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn max_size(&self) -> Option<(u32, u32)> {
        self.max_size
    }

    /// Çıktı boyutu sınırını değiştirir (önbellek geçersiz olur).
    pub fn set_max_size(&mut self, max_size: Option<(u32, u32)>) {
        if self.max_size != max_size {
            self.max_size = max_size;
            self.scaler = None;
            self.current = None;
        }
    }

    /// `t` anında görünen kare. Dosya sonundan sonrası için son kare döner.
    pub fn frame_at(&mut self, t: Time) -> Result<Option<Arc<VideoFrame>>> {
        let t = t.max(Time::ZERO);
        if let Some(cur) = &self.current {
            let end = self.lookahead.as_ref().map(|(_, p)| *p).unwrap_or(cur.pts + cur.duration);
            if cur.pts <= t && t < end {
                return Ok(Some(cur.clone()));
            }
            if self.eof && self.lookahead.is_none() && t >= cur.pts {
                return Ok(Some(cur.clone()));
            }
        }
        let need_seek = match (&self.current, &self.lookahead) {
            (_, Some((_, la))) if *la <= t && t < *la + FORWARD_DECODE_LIMIT => false,
            (Some(cur), _) => t < cur.pts || t > cur.pts + FORWARD_DECODE_LIMIT,
            (None, None) => t > FORWARD_DECODE_LIMIT || self.eof,
            (None, Some((_, la))) => t < *la || t > *la + FORWARD_DECODE_LIMIT,
        };
        if need_seek {
            self.seek(t)?;
        }

        let mut candidate: Option<(ffmpeg::frame::Video, Time)> = None;
        loop {
            let next = match self.lookahead.take() {
                Some(x) => Some(x),
                None => self.decode_raw()?,
            };
            let Some((raw, pts)) = next else { break };
            if pts > t {
                self.lookahead = Some((raw, pts));
                break;
            }
            candidate = Some((raw, pts));
        }

        let next_pts = self.lookahead.as_ref().map(|(_, p)| *p);
        match candidate {
            Some((raw, pts)) => {
                let dur = next_pts
                    .map(|n| n - pts)
                    .filter(|d| d.is_positive())
                    .unwrap_or(self.frame_duration);
                let frame = self.convert(&raw, pts, dur)?;
                let arc = Arc::new(frame);
                self.current = Some(arc.clone());
                Ok(Some(arc))
            }
            None => {
                if let Some((raw, pts)) = self.lookahead.take() {
                    // Hedef ilk kareden önce: ilk kareyi göster.
                    let frame = self.convert(&raw, pts, self.frame_duration)?;
                    let arc = Arc::new(frame);
                    self.current = Some(arc.clone());
                    // Bu kare hâlâ "sonraki" olarak kalsın diye geri koy
                    self.lookahead = Some((raw, pts));
                    Ok(Some(arc))
                } else {
                    Ok(self.current.clone())
                }
            }
        }
    }

    /// Sıradaki kareyi döndürür (dışa aktarma / küçük resim için sıralı okuma).
    pub fn next_frame(&mut self) -> Result<Option<VideoFrame>> {
        let next = match self.lookahead.take() {
            Some(x) => Some(x),
            None => self.decode_raw()?,
        };
        let Some((raw, pts)) = next else { return Ok(None) };
        let frame = self.convert(&raw, pts, self.frame_duration)?;
        Ok(Some(frame))
    }

    /// Hedef zamandan önceki en yakın anahtar kareye gider.
    pub fn seek(&mut self, t: Time) -> Result<()> {
        let (num, den) = self.time_base;
        let target_ts = t.to_timebase(num, den) + self.start_offset;
        // Dosya zaman tabanından AV_TIME_BASE'e (µs)
        let us = Time::from_timebase(target_ts, num, den).to_timebase(1, ffmpeg::ffi::AV_TIME_BASE);
        // Biraz geriden ara: bazı dosyalarda anahtar kare tam hedefte değil.
        let seek_us = us.saturating_sub(0);
        match self.input.seek(seek_us, ..seek_us) {
            Ok(()) => {}
            Err(e) => {
                tracing::debug!("seek başarısız ({e}), baştan açılıyor: {}", self.path.display());
                let fresh = VideoDecoder::open(&self.path, self.max_size)?;
                *self = fresh;
                return Ok(());
            }
        }
        self.decoder.flush();
        self.lookahead = None;
        self.current = None;
        self.eof = false;
        self.flushed = false;
        Ok(())
    }

    /// Bir sonraki ham kareyi çözer.
    fn decode_raw(&mut self) -> Result<Option<(ffmpeg::frame::Video, Time)>> {
        let mut frame = ffmpeg::frame::Video::empty();
        loop {
            match self.decoder.receive_frame(&mut frame) {
                Ok(()) => {
                    let ts = frame.timestamp().or(frame.pts()).unwrap_or(0);
                    let (num, den) = self.time_base;
                    let pts = Time::from_timebase(ts - self.start_offset, num, den);
                    if matches!(
                        frame.format(),
                        ffmpeg::format::Pixel::D3D11
                            | ffmpeg::format::Pixel::VIDEOTOOLBOX
                            | ffmpeg::format::Pixel::VAAPI
                    ) {
                        // GPU yüzeyinden sistem belleğine kopyala (NV12 / P010)
                        let mut sw = ffmpeg::frame::Video::empty();
                        // SAFETY: iki kare de geçerli; aktarım yeni arabellek ayırır.
                        let r = unsafe {
                            let r = ffmpeg::ffi::av_hwframe_transfer_data(
                                sw.as_mut_ptr(),
                                frame.as_ptr(),
                                0,
                            );
                            if r >= 0 {
                                ffmpeg::ffi::av_frame_copy_props(sw.as_mut_ptr(), frame.as_ptr());
                            }
                            r
                        };
                        if r < 0 {
                            return Err(MediaError::Unsupported(format!(
                                "donanım karesi aktarılamadı ({r})"
                            )));
                        }
                        return Ok(Some((sw, pts)));
                    }
                    return Ok(Some((frame, pts)));
                }
                Err(ffmpeg::Error::Eof) => {
                    self.eof = true;
                    return Ok(None);
                }
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {}
                Err(e) => return Err(e.into()),
            }
            if self.flushed {
                self.eof = true;
                return Ok(None);
            }
            // Daha fazla paket gerekiyor
            let mut packet = ffmpeg::Packet::empty();
            match packet.read(&mut self.input) {
                Ok(()) => {
                    if packet.stream() != self.stream_index {
                        continue;
                    }
                    if let Err(e) = self.decoder.send_packet(&packet) {
                        // Bozuk paketleri atla
                        tracing::trace!("paket atlandı: {e}");
                    }
                }
                Err(ffmpeg::Error::Eof) => {
                    let _ = self.decoder.send_eof();
                    self.flushed = true;
                }
                Err(e) => {
                    tracing::debug!("okuma hatası: {e}");
                    let _ = self.decoder.send_eof();
                    self.flushed = true;
                }
            }
        }
    }

    fn output_size(&self, w: u32, h: u32) -> (u32, u32) {
        match self.max_size {
            Some((mw, mh)) if w > mw || h > mh => {
                let s = (mw as f64 / w as f64).min(mh as f64 / h as f64);
                let ow = ((w as f64 * s).round() as u32).max(2);
                let oh = ((h as f64 * s).round() as u32).max(2);
                (ow, oh)
            }
            _ => (w, h),
        }
    }

    fn convert(
        &mut self,
        raw: &ffmpeg::frame::Video,
        pts: Time,
        duration: Time,
    ) -> Result<VideoFrame> {
        let (w, h, fmt) = (raw.width(), raw.height(), raw.format());
        let (ow, oh) = self.output_size(w, h);
        let rebuild = match &self.scaler {
            Some((f, sw, sh, dw, dh, _)) => {
                *f != fmt || *sw != w || *sh != h || *dw != ow || *dh != oh
            }
            None => true,
        };
        if rebuild {
            let ctx = scaling::Context::get(
                fmt,
                w,
                h,
                ffmpeg::format::Pixel::RGBA,
                ow,
                oh,
                scaling::Flags::BILINEAR
                    | scaling::Flags::ACCURATE_RND
                    | scaling::Flags::FULL_CHR_H_INT,
            )?;
            self.scaler = Some((fmt, w, h, ow, oh, ctx));
        }
        let Some((_, _, _, _, _, scaler)) = self.scaler.as_mut() else {
            return Err(MediaError::Unsupported("scaler".into()));
        };
        let mut rgba = ffmpeg::frame::Video::empty();
        scaler.run(raw, &mut rgba)?;
        Ok(VideoFrame { width: ow, height: oh, pts, duration, data: pack_rgba(&rgba, ow, oh) })
    }
}

/// Satır hizalamalı (stride) RGBA verisini sıkı paketlenmiş vektöre kopyalar.
fn pack_rgba(frame: &ffmpeg::frame::Video, w: u32, h: u32) -> Vec<u8> {
    let stride = frame.stride(0);
    let src = frame.data(0);
    let row = (w * 4) as usize;
    if stride == row {
        return src[..row * h as usize].to_vec();
    }
    let mut out = Vec::with_capacity(row * h as usize);
    for y in 0..h as usize {
        out.extend_from_slice(&src[y * stride..y * stride + row]);
    }
    out
}

/// RGBA kareyi saat yönünde 90/180/270 derece döndürür.
pub fn rotate_frame(frame: &VideoFrame, degrees: i32) -> VideoFrame {
    let deg = degrees.rem_euclid(360);
    if deg == 0 {
        return frame.clone();
    }
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (nw, nh) = if deg == 180 { (w, h) } else { (h, w) };
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match deg {
                90 => (h - 1 - y, x),
                180 => (w - 1 - x, h - 1 - y),
                _ => (y, w - 1 - x),
            };
            let s = (y * w + x) * 4;
            let d = (ny * nw + nx) * 4;
            out[d..d + 4].copy_from_slice(&frame.data[s..s + 4]);
        }
    }
    VideoFrame {
        width: nw as u32,
        height: nh as u32,
        pts: frame.pts,
        duration: frame.duration,
        data: out,
    }
}
