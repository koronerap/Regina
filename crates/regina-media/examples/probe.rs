//! Bir medya dosyasının bilgilerini yazdırır.
//!
//! ```text
//! cargo run -p regina-media --example probe -- video.mp4
//! ```

use regina_core::time::format_precise;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("kullanım: probe <dosya> [dosya...]");
        std::process::exit(2);
    }
    println!("{}", regina_media::ffmpeg_version());
    let mut failed = false;
    for arg in args {
        let path = std::path::Path::new(&arg);
        match regina_media::probe(path) {
            Ok(info) => {
                println!("\n{}", path.display());
                println!("  tür      : {:?} ({})", info.kind, info.container);
                println!(
                    "  süre     : {}",
                    info.duration.map(format_precise).unwrap_or_else(|| "sınırsız".into())
                );
                println!("  boyut    : {:.1} MB", info.file_size as f64 / 1_048_576.0);
                if let Some(v) = &info.video {
                    println!(
                        "  video    : {}x{} @ {} fps, {} ({}){}{}",
                        v.width,
                        v.height,
                        v.fps,
                        v.codec,
                        v.pixel_format,
                        if v.rotation != 0 {
                            format!(", döndürme {}°", v.rotation)
                        } else {
                            String::new()
                        },
                        if v.variable_fps { ", değişken kare hızı" } else { "" }
                    );
                }
                if let Some(a) = &info.audio {
                    println!(
                        "  ses      : {} Hz, {} kanal, {}",
                        a.sample_rate, a.channels, a.codec
                    );
                }
            }
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                failed = true;
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}
