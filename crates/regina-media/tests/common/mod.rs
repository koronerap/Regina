//! Test medyası: FFmpeg CLI ile (FFMPEG_DIR/bin/ffmpeg.exe) gerektiğinde üretilir.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// Alt süreçleri konsol penceresi açmadan çalıştırır.
fn quiet(exe: &Path) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    c
}

static LOCK: Mutex<()> = Mutex::new(());

pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn ffmpeg_exe() -> Option<PathBuf> {
    let dir = option_env!("FFMPEG_DIR")?;
    let exe = Path::new(dir).join("bin").join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
    exe.exists().then_some(exe)
}

/// Fixture dosyasını döndürür; yoksa üretir. FFmpeg CLI yoksa `None`.
pub fn fixture(name: &str) -> Option<PathBuf> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = fixtures_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(name);
    if path.exists() {
        return Some(path);
    }
    let exe = ffmpeg_exe()?;
    let out = path.to_string_lossy().to_string();
    let args: Vec<&str> = match name {
        // Her karenin gri tonu = kare numarası × 4 (kayıpsız) — seek doğruluğu testi için.
        "gray_index_30fps.mp4" => vec![
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=320x240:r=30:d=2,format=gray,geq=lum='N*4'",
            "-c:v",
            "libx264",
            "-qp",
            "0",
            "-pix_fmt",
            "yuv444p",
            "-g",
            "12",
            "-bf",
            "2",
            &out,
        ],
        "av_1080p30.mp4" => vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1920x1080:rate=30:duration=3",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3:sample_rate=48000",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "30",
            "-c:a",
            "aac",
            "-shortest",
            &out,
        ],
        "av_720p2997.mp4" => vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=30000/1001:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=880:duration=2:sample_rate=44100",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            &out,
        ],
        "rotated_base.mp4" => vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=30:duration=1",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            &out,
        ],
        "rotated_portrait.mp4" => {
            drop(_g);
            let base = fixture("rotated_base.mp4")?;
            let _g2 = LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let status = quiet(&exe)
                .args(["-y", "-hide_banner", "-loglevel", "error", "-display_rotation", "90", "-i"])
                .arg(&base)
                .args(["-c", "copy", &out])
                .status()
                .ok()?;
            return status.success().then_some(path);
        }
        "tone_44k.wav" => vec![
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=1000:duration=2:sample_rate=44100",
            "-ac",
            "1",
            &out,
        ],
        "image.png" => vec!["-f", "lavfi", "-i", "testsrc2=size=640x480", "-frames:v", "1", &out],
        // Üç çekim: kırmızı → mavi → yeşil test deseni (1'er sn) — sahne algılama testi
        "scenes.mp4" => vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x120:rate=30:duration=1[a];color=c=navy:s=160x120:r=30:d=1,format=yuv420p[b];smptebars=size=160x120:rate=30:duration=1[c];[a][b][c]concat=n=3:v=1:a=0[out0]",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            &out,
        ],
        // 0.5 sn'de bir anahtar kare (akıllı render testi)
        "gop15.mp4" => vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=30:duration=4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=4:sample_rate=48000",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-x264-params",
            "keyint=15:min-keyint=15:scenecut=0",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            &out,
        ],
        // Gri zeminde (60, 20) px/sn hareket eden beyaz kare — takip testi
        "moving_box.mp4" => vec![
            "-f",
            "lavfi",
            "-i",
            "color=c=gray:s=320x240:r=30:d=2[bg];color=c=white:s=40x40:r=30:d=2[box];[bg][box]overlay=x='20+t*60':y='40+t*20'[out0]",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-qp",
            "0",
            "-pix_fmt",
            "yuv420p",
            &out,
        ],
        // Titreyen kamera: test deseninden kayan kırpma — sabitleme testi
        "shaky.mp4" => vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=400x300:rate=30:duration=0.04,loop=loop=59:size=1:start=0,setpts=N/30/TB,crop=320:240:'40+6*sin(n*0.9)':'30+5*cos(n*0.7)'",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-qp",
            "0",
            "-pix_fmt",
            "yuv420p",
            &out,
        ],
        _ => return None,
    };
    let status =
        quiet(&exe).args(["-y", "-hide_banner", "-loglevel", "error"]).args(&args).status().ok()?;
    status.success().then_some(path)
}

/// Fixture yoksa testi atla.
#[macro_export]
macro_rules! require_fixture {
    ($name:expr) => {
        match common::fixture($name) {
            Some(p) => p,
            None => {
                eprintln!("fixture üretilemedi, test atlanıyor: {}", $name);
                return;
            }
        }
    };
}
