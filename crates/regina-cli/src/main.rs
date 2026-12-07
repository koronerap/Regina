//! `regina-cli`: Regina'nın pencere açmayan komut satırı aracı.
//!
//! Örnekler:
//! ```text
//! regina-cli info proje.regina
//! regina-cli render proje.regina --time 3.5 --out kare.png
//! regina-cli export proje.regina --out video.mp4 --from 0 --to 10
//! regina-cli convert foto.jpg foto.webp
//! regina-cli image-apply foto.png komutlar.json --out foto.rimage
//! regina-cli image-batch fotolar/ eylemler.ractions --action "Web için" --out web/ --format jpg
//! regina-cli audio-info podcast.wav
//! regina-cli audio-apply podcast.wav temizlik.json --out podcast-temiz.mp3
//! regina-cli audio-batch kayitlar/ temizlik.json --out temiz/ --format flac
//! regina-cli session-apply sarki.raudio duzenleme.json --bpm 96
//! regina-cli session-render sarki.raudio --out sarki.wav --tail 2
//! regina-cli run proje.regina betik.rhai
//! regina-cli apply proje.regina komutlar.json --dry-run
//! regina-cli call timeline_list '{"track": "V1"}' --project proje.regina
//! regina-cli mcp
//! ```

use regina_agent::VideoSession;
use regina_agent::headless::HeadlessSession;
use regina_agent::mcp::{self, AutoBackend, Backend};
use regina_agent::tools::{self, Content, ToolOutput};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "Regina komut satırı

Kullanım: regina-cli <komut> [seçenekler]

Komutlar:
  info <proje>                      Proje özeti (JSON)
  timeline <proje> [--track V1]     Timeline listesi (JSON)
  render <proje> --time S --out K.png [--width N]
                                    Tek kare çiz
  export <proje> --out VIDEO [--from S] [--to S] [--width N] [--height N]
         [--codec h264|h265|vp9|av1|prores|gif] [--crf N] [--no-audio]
                                    Videoyu dışa aktar
  convert <girdi> <çıktı> [--quality N]
                                    Görsel biçimi dönüştür (rimage, ora, psd, svg okuma;
                                    png, jpg, webp, bmp, gif, tiff, svg, pdf)
  image-apply <görsel> <komutlar.json> [--out ÇIKTI] [--dry-run]
                                    JSON görsel komutlarını uygula ve kaydet
  image-batch <klasör|dosya...> <komutlar.json|eylemler.ractions> --out KLASÖR
              [--action AD] [--format F] [--quality N]
                                    Aynı görsel komutlarını ya da kayıtlı eylemi birçok
                                    dosyaya uygula (girdilerin üzerine yazılmaz)
  image-slices <görsel> --out KLASÖR
                                    Belgenin dilimlerini her ölçekte dışa aktar
  audio-info <ses>                  Ses özeti ve ölçüm: LUFS, gerçek tepe, kanallar (JSON)
  audio-apply <ses> <komutlar.json> [--out ÇIKTI] [--dry-run] [--format F] [--bitrate N]
                                    JSON ses komutlarını uygula ve kaydet (raudio, wav,
                                    flac, mp3, m4a, ogg)
  audio-batch <klasör|dosya...> <komutlar.json> --out KLASÖR [--format F]
                                    Aynı ses komutlarını birçok dosyaya uygula
  session-info <oturum.raudio>      Çok kanallı oturum özeti ve karışım ölçümü (JSON)
  session-apply <oturum.raudio> <komutlar.json> [--out OTURUM] [--dry-run]
                [--bpm N] [--rate HZ]
                                    JSON oturum komutlarını uygula ve kaydet; dosya yoksa
                                    yeni oturum açılır (tempo --bpm, hız --rate)
  session-render <oturum.raudio> (--out KARIŞIM | --stems KLASÖR) [--from S] [--to S]
                 [--tail S] [--format F] [--bypass-master]
                                    Karışımı ya da kanal başına stem'leri dışa aktar
                                    (wav, flac, mp3, m4a, ogg)
  run <proje> <betik.rhai> [--dry-run]
                                    Rhai betiği çalıştır (değişiklikler kaydedilir)
  apply <proje> <komutlar.json> [--dry-run]
                                    JSON düzenleme komutlarını uygula
  tools                             Ajan araçlarını listele (JSON)
  call <araç> [JSON] [--project P] [--live]
                                    Bir ajan aracını bir kez çağır
  mcp [--project P] [--headless] [--no-autosave]
                                    MCP sunucusu (stdio); açık uygulama varsa ona bağlanır

Genel: --help, --version
";

/// Komut dosyası: dizi ya da `{"commands": [...]}`.
fn read_commands(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
    Ok(if v.is_array() { v } else { v.get("commands").cloned().unwrap_or(v) })
}

struct Args {
    positional: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

/// Değer alan seçenekler.
const VALUED: [&str; 19] = [
    "--format",
    "--bpm",
    "--rate",
    "--tail",
    "--stems",
    "--bitrate",
    "--time",
    "--out",
    "--width",
    "--height",
    "--from",
    "--to",
    "--codec",
    "--crf",
    "--quality",
    "--project",
    "--track",
    "--max-width",
    "--action",
];

impl Args {
    fn parse(raw: Vec<String>) -> Result<Self, String> {
        let mut positional = Vec::new();
        let mut flags = Vec::new();
        let mut it = raw.into_iter();
        while let Some(a) = it.next() {
            if let Some((k, v)) = a.split_once('=').filter(|_| a.starts_with("--")) {
                flags.push((k.to_string(), Some(v.to_string())));
            } else if VALUED.contains(&a.as_str()) {
                let v = it.next().ok_or_else(|| format!("{a} bir değer ister"))?;
                flags.push((a, Some(v)));
            } else if a.starts_with("--") {
                flags.push((a, None));
            } else {
                positional.push(a);
            }
        }
        Ok(Args { positional, flags })
    }

    fn has(&self, k: &str) -> bool {
        self.flags.iter().any(|(f, _)| f == k)
    }

    fn get(&self, k: &str) -> Option<&str> {
        self.flags.iter().rev().find(|(f, _)| f == k).and_then(|(_, v)| v.as_deref())
    }

    fn num<T: std::str::FromStr>(&self, k: &str) -> Result<Option<T>, String> {
        self.get(k)
            .map(|v| {
                v.replace(',', ".").parse::<T>().map_err(|_| format!("{k}: geçersiz sayı '{v}'"))
            })
            .transpose()
    }

    fn pos(&self, i: usize, what: &str) -> Result<&str, String> {
        self.positional.get(i).map(String::as_str).ok_or_else(|| format!("{what} eksik (--help)"))
    }
}

fn print_output(out: &ToolOutput) {
    for c in &out.content {
        match c {
            Content::Text { text } => println!("{text}"),
            Content::Image { mime_type, data } => {
                println!("[{mime_type}, {} bayt base64]", data.len())
            }
        }
    }
}

fn call(sess: &mut HeadlessSession, tool: &str, args: Value) -> Result<ToolOutput, String> {
    let out = tools::call(sess, tool, &args).ok_or_else(|| format!("bilinmeyen araç: {tool}"))?;
    if out.is_error {
        return Err(out.summary());
    }
    Ok(out)
}

fn open(path: &str) -> Result<HeadlessSession, String> {
    let mut s = HeadlessSession::open_file(PathBuf::from(path))?;
    s.verbose = true;
    Ok(s)
}

fn run(raw: Vec<String>) -> Result<(), String> {
    let a = Args::parse(raw)?;
    let Some(cmd) = a.positional.first().cloned() else {
        if a.has("--version") {
            println!("regina-cli {}", env!("CARGO_PKG_VERSION"));
        } else {
            print!("{HELP}");
        }
        return Ok(());
    };
    if a.has("--help") || cmd == "help" {
        print!("{HELP}");
        return Ok(());
    }
    // Komutlardan sonraki konumlu argümanlar
    let p = |i: usize, what: &str| a.pos(i, what).map(str::to_string);
    match cmd.as_str() {
        "info" => {
            let mut s = open(&p(1, "proje")?)?;
            print_output(&call(&mut s, "project_info", json!({}))?);
        }
        "timeline" => {
            let mut s = open(&p(1, "proje")?)?;
            let mut args = json!({});
            if let Some(t) = a.get("--track") {
                args["track"] = json!(t);
            }
            print_output(&call(&mut s, "timeline_list", args)?);
        }
        "render" => {
            let mut s = open(&p(1, "proje")?)?;
            let out = a.get("--out").ok_or("--out gerekli")?;
            let t: f64 = a.num("--time")?.unwrap_or(0.0);
            let w = a.num::<u32>("--width")?.unwrap_or(s.project().settings.width);
            let png = s.render_frame(regina_core::Time::from_seconds(t.max(0.0)), w)?;
            std::fs::write(out, png).map_err(|e| format!("{out}: {e}"))?;
            println!("{out}");
        }
        "export" => {
            let mut s = open(&p(1, "proje")?)?;
            let out = a.get("--out").ok_or("--out gerekli")?;
            let mut args = json!({"path": out});
            for (flag, key) in [("--from", "from"), ("--to", "to")] {
                if let Some(v) = a.num::<f64>(flag)? {
                    args[key] = json!(v);
                }
            }
            for (flag, key) in [("--width", "width"), ("--height", "height"), ("--crf", "crf")] {
                if let Some(v) = a.num::<u32>(flag)? {
                    args[key] = json!(v);
                }
            }
            if let Some(c) = a.get("--codec") {
                args["codec"] = json!(c);
            }
            if a.has("--no-audio") {
                args["audio"] = json!(false);
            }
            print_output(&call(&mut s, "export_video", args)?);
        }
        "convert" => {
            let input = PathBuf::from(p(1, "girdi")?);
            let output = PathBuf::from(p(2, "çıktı")?);
            let q: u8 = a.num("--quality")?.unwrap_or(90);
            let doc = regina_image::file::open(&input)?;
            regina_image::file::save(&doc, &output, q)?;
            println!(
                "{} ({}×{}, {} katman)",
                output.display(),
                doc.width,
                doc.height,
                doc.layer_count()
            );
        }
        "image-apply" => {
            let input = PathBuf::from(p(1, "görsel")?);
            let path = p(2, "komut dosyası")?;
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            let v: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
            let commands = if v.is_array() { v } else { v.get("commands").cloned().unwrap_or(v) };
            let mut s = HeadlessSession::default();
            call(&mut s, "image_open", json!({"path": input}))?;
            let dry = a.has("--dry-run");
            print_output(&call(
                &mut s,
                "image_apply",
                json!({"commands": commands, "dry_run": dry}),
            )?);
            if !dry {
                let target = a.get("--out").map(PathBuf::from).unwrap_or(input);
                print_output(&call(&mut s, "image_save", json!({"path": target}))?);
            }
        }
        "image-batch" => {
            if a.positional.len() < 3 {
                return Err("kullanım: image-batch <klasör|dosya...> <komutlar.json|eylemler.ractions> --out KLASÖR".into());
            }
            let steps_path = a.positional[a.positional.len() - 1].clone();
            let files: Vec<&String> = a.positional[1..a.positional.len() - 1].iter().collect();
            let out = a.get("--out").ok_or("--out KLASÖR gerekli")?;
            let is_set = std::fs::read_to_string(&steps_path)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .is_some_and(|v| v.get("actions").is_some());
            let mut args = json!({"files": files, "out_dir": out});
            if is_set {
                args["actions"] = json!(steps_path);
            } else {
                args["commands"] = read_commands(&steps_path)?;
            }
            if let Some(n) = a.get("--action") {
                args["action"] = json!(n);
            }
            if let Some(f) = a.get("--format") {
                args["format"] = json!(f);
            }
            if let Some(q) = a.num::<u8>("--quality")? {
                args["quality"] = json!(q);
            }
            let mut s = HeadlessSession::default();
            print_output(&call(&mut s, "image_batch", args)?);
        }
        "image-slices" => {
            let input = PathBuf::from(p(1, "görsel")?);
            let dir = a.get("--out").ok_or("--out KLASÖR gerekli")?;
            let mut s = HeadlessSession::default();
            call(&mut s, "image_open", json!({"path": input}))?;
            print_output(&call(&mut s, "image_export_slices", json!({"dir": dir}))?);
        }
        "audio-info" => {
            let input = PathBuf::from(p(1, "ses")?);
            let mut s = HeadlessSession::default();
            let info = call(&mut s, "wave_open", json!({"path": input}))?;
            let analysis = call(&mut s, "wave_analyze", json!({}))?;
            let parse = |o: &ToolOutput| -> Value {
                o.content
                    .iter()
                    .find_map(|c| match c {
                        Content::Text { text } => serde_json::from_str(text).ok(),
                        _ => None,
                    })
                    .unwrap_or(Value::Null)
            };
            let v = json!({"info": parse(&info), "analysis": parse(&analysis)});
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        }
        "audio-apply" => {
            let input = PathBuf::from(p(1, "ses")?);
            let commands = read_commands(&p(2, "komut dosyası")?)?;
            let mut s = HeadlessSession::default();
            call(&mut s, "wave_open", json!({"path": input}))?;
            let dry = a.has("--dry-run");
            print_output(&call(
                &mut s,
                "wave_apply",
                json!({"commands": commands, "dry_run": dry}),
            )?);
            if !dry {
                let target = a.get("--out").map(PathBuf::from).unwrap_or(input);
                let mut args = json!({"path": target});
                if let Some(f) = a.get("--format") {
                    args["format"] = json!(f);
                }
                if let Some(b) = a.num::<u32>("--bitrate")? {
                    args["bitrate"] = json!(b);
                }
                print_output(&call(&mut s, "wave_save", args)?);
            }
        }
        "audio-batch" => {
            if a.positional.len() < 3 {
                return Err(
                    "kullanım: audio-batch <klasör|dosya...> <komutlar.json> --out KLASÖR".into()
                );
            }
            let cmd_path = a.positional[a.positional.len() - 1].clone();
            let mut files = Vec::new();
            for x in &a.positional[1..a.positional.len() - 1] {
                let pb = PathBuf::from(x);
                if pb.is_dir() {
                    let mut v: Vec<PathBuf> = std::fs::read_dir(&pb)
                        .map_err(|e| format!("{x}: {e}"))?
                        .filter_map(Result::ok)
                        .map(|e| e.path())
                        .filter(|p| {
                            p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                                regina_wave::file::OPEN_EXTENSIONS
                                    .contains(&e.to_ascii_lowercase().as_str())
                            })
                        })
                        .collect();
                    v.sort();
                    files.extend(v);
                } else {
                    files.push(pb);
                }
            }
            if files.is_empty() {
                return Err("işlenecek ses dosyası yok".into());
            }
            let out = a.get("--out").ok_or("--out KLASÖR gerekli")?;
            let commands = read_commands(&cmd_path)?;
            let mut args = json!({"files": files, "out_dir": out, "commands": commands});
            if let Some(f) = a.get("--format") {
                args["format"] = json!(f);
            }
            if let Some(b) = a.num::<u32>("--bitrate")? {
                args["bitrate"] = json!(b);
            }
            let mut s = HeadlessSession::default();
            print_output(&call(&mut s, "wave_batch", args)?);
        }
        "session-info" => {
            let input = PathBuf::from(p(1, "oturum")?);
            let mut s = HeadlessSession::default();
            let info = call(&mut s, "daw_open", json!({"path": input}))?;
            let parse = |o: &ToolOutput| -> Value {
                o.content
                    .iter()
                    .find_map(|c| match c {
                        Content::Text { text } => serde_json::from_str(text).ok(),
                        _ => None,
                    })
                    .unwrap_or(Value::Null)
            };
            let info = parse(&info);
            let analysis = if info["duration"].as_f64().is_some_and(|d| d > 0.0) {
                parse(&call(&mut s, "daw_analyze", json!({}))?)
            } else {
                Value::Null
            };
            let v = json!({"info": info, "analysis": analysis});
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        }
        "session-apply" => {
            let input = PathBuf::from(p(1, "oturum")?);
            let commands = read_commands(&p(2, "komut dosyası")?)?;
            let mut s = HeadlessSession::default();
            if input.exists() {
                call(&mut s, "daw_open", json!({"path": input}))?;
            } else {
                let name = input
                    .file_stem()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Oturum".into());
                let mut args = json!({"name": name, "tracks": 0});
                if let Some(b) = a.num::<f64>("--bpm")? {
                    args["bpm"] = json!(b);
                }
                if let Some(r) = a.num::<u32>("--rate")? {
                    args["sample_rate"] = json!(r);
                }
                call(&mut s, "daw_new", args)?;
            }
            let dry = a.has("--dry-run");
            print_output(&call(
                &mut s,
                "daw_apply",
                json!({"commands": commands, "dry_run": dry}),
            )?);
            if !dry {
                let target = a.get("--out").map(PathBuf::from).unwrap_or(input);
                print_output(&call(&mut s, "daw_save", json!({"path": target}))?);
            }
        }
        "session-render" => {
            let input = PathBuf::from(p(1, "oturum")?);
            let mut s = HeadlessSession::default();
            call(&mut s, "daw_open", json!({"path": input}))?;
            let mut args = match (a.get("--out"), a.get("--stems")) {
                (Some(o), None) => json!({"path": o}),
                (None, Some(d)) => {
                    let mut v = json!({"stems_dir": d});
                    if let Some(f) = a.get("--format") {
                        v["format"] = json!(f);
                    }
                    v
                }
                _ => return Err("--out KARIŞIM ya da --stems KLASÖR verin".into()),
            };
            if let Some(t) = a.num::<f64>("--from")? {
                args["start"] = json!(t);
            }
            if let Some(t) = a.num::<f64>("--to")? {
                args["end"] = json!(t);
            }
            if let Some(t) = a.num::<f64>("--tail")? {
                args["tail"] = json!(t);
            }
            if a.has("--bypass-master") {
                args["bypass_master"] = json!(true);
            }
            print_output(&call(&mut s, "daw_export", args)?);
        }
        "run" => {
            let mut s = open(&p(1, "proje")?)?;
            let path = p(2, "betik")?;
            let source = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            let out = call(
                &mut s,
                "script_run",
                json!({"source": source, "dry_run": a.has("--dry-run")}),
            )?;
            print_output(&out);
        }
        "apply" => {
            let mut s = open(&p(1, "proje")?)?;
            let path = p(2, "komut dosyası")?;
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            let v: Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
            let commands = if v.is_array() { v } else { v.get("commands").cloned().unwrap_or(v) };
            let out = call(
                &mut s,
                "video_apply",
                json!({"commands": commands, "dry_run": a.has("--dry-run")}),
            )?;
            print_output(&out);
        }
        "tools" => {
            let list: Vec<Value> = tools::catalog().iter().map(|t| t.to_mcp()).collect();
            println!("{}", serde_json::to_string_pretty(&list).unwrap_or_default());
        }
        "call" => {
            let tool = p(1, "araç adı")?;
            let args: Value = match a.positional.get(2) {
                Some(j) => serde_json::from_str(j).map_err(|e| format!("JSON: {e}"))?,
                None => json!({}),
            };
            let sess = match a.get("--project") {
                Some(pp) => open(pp)?,
                None => HeadlessSession::default(),
            };
            let mut backend = AutoBackend::new(sess, a.has("--live"));
            let out =
                backend.call(&tool, &args).ok_or_else(|| format!("bilinmeyen araç: {tool}"))?;
            print_output(&out);
            if out.is_error {
                return Err("araç hata döndürdü".into());
            }
        }
        "mcp" => {
            let mut sess = match a.get("--project") {
                Some(pp) => HeadlessSession::open_file(PathBuf::from(pp))?,
                None => HeadlessSession::default(),
            };
            sess.autosave = !a.has("--no-autosave");
            let mut backend = AutoBackend::new(sess, !a.has("--headless"));
            let stdin = std::io::stdin();
            mcp::serve(&mut backend, stdin.lock(), std::io::stdout().lock())
                .map_err(|e| e.to_string())?;
        }
        other => return Err(format!("bilinmeyen komut: {other} (--help)")),
    }
    Ok(())
}

fn main() -> ExitCode {
    // Günlükler stderr'e: stdout MCP protokolüne ve JSON çıktısına ait.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,wgpu_hal=error,wgpu_core=error,naga=error".into()),
        )
        .with_target(false)
        .init();
    regina_media::init();
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("hata: {e}");
            ExitCode::FAILURE
        }
    }
}
