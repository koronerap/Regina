//! Uygulama içi Asistan (Faz 16): Claude Messages API ile HTTP üzerinden konuşur.
//!
//! Rust için resmi Anthropic SDK'sı olmadığından istekler doğrudan HTTP ile gönderilir ve yanıt
//! akış (SSE) olarak okunur. Araç çağrıları çağıranın verdiği `exec` ile yürütülür: uygulamada
//! köprü kuyruğu ve onay akışı, testlerde başsız oturum. Konuşma, API biçimindeki mesaj listesidir
//! (`messages`); düşünme blokları imzalarıyla birlikte olduğu gibi geri gönderilir.
//!
//! Araçlar gruplar hâlinde yüklenir: başta çekirdek araçlar ve etkin çalışma alanının grubu
//! gönderilir, `regina_tools` ile model diğer grupları açar (istek kısa kalır).

use crate::tools::{self, Content, ToolOutput};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Varsayılan model.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Seçilebilir modeller (kimlik, görünen ad).
pub const MODELS: &[(&str, &str)] = &[
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
    ("claude-haiku-5-5", "Claude Haiku 5.5"),
];
pub const API_URL: &str = "https://api.anthropic.com";
pub const API_VERSION: &str = "2023-06-01";
/// Tek araç sonucundaki metin üst sınırı (karakter).
const MAX_TOOL_TEXT: usize = 60_000;
/// Bir kullanıcı mesajı için en çok istek (araç döngüsü sınırı).
const MAX_STEPS: usize = 40;

#[derive(Clone, Debug)]
pub struct Config {
    pub api_key: String,
    pub model: String,
    /// Testlerde yerel sahte sunucu.
    pub base_url: String,
    pub max_tokens: u32,
    /// Araçların döndürdüğü görüntüler modele gönderilsin mi.
    pub send_images: bool,
    /// Kullanıcı arayüzünün dili (yanıt dili için ipucu).
    pub language: String,
}

impl Config {
    pub fn new(api_key: impl Into<String>) -> Self {
        Config {
            api_key: api_key.into(),
            model: DEFAULT_MODEL.into(),
            base_url: API_URL.into(),
            max_tokens: 16_000,
            send_images: true,
            language: "Turkish".into(),
        }
    }
}

/// Akış sırasında arayüze giden olaylar.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Yeni bir model yanıtı başladı.
    Started,
    /// Yanıt metninin parçası.
    Text(String),
    /// Model düşünüyor (içerik gösterilmez).
    Thinking,
    /// Araç çağrısı yürütülmek üzere.
    ToolUse { id: String, name: String, input: Value },
    /// Araç sonucu (görüntüler base64 PNG / JPEG).
    ToolResult { id: String, name: String, summary: String, is_error: bool, images: Vec<String> },
    /// Yeni araç grupları yüklendi.
    Loaded(Vec<String>),
    /// Kullanım (istek başına).
    Usage { input: u64, output: u64, cache_read: u64 },
    /// Tur bitti; son durma nedeni.
    Stop(String),
}

/// Araç grupları: (ad, açıklama).
pub const GROUPS: &[(&str, &str)] = &[
    ("core", "Status of the app and open documents, tool search"),
    (
        "video",
        "Video projects: timeline, clips, media, effects, titles, render frames, export video",
    ),
    ("image", "Layered images and vector shapes: layers, selections, adjustments, filters, export"),
    (
        "audio",
        "Single audio files in the waveform editor: loudness, repair, effects, markers, export",
    ),
    ("music", "Multitrack music sessions (DAW): tracks, mixer, MIDI notes, instruments, export"),
];

/// Aracın grubu.
pub fn group_of(name: &str) -> &'static str {
    match name {
        "regina_status" | "regina_tools" => "core",
        n if n.starts_with("image_") => "image",
        n if n.starts_with("wave_") => "audio",
        n if n.starts_with("daw_") => "music",
        _ => "video",
    }
}

/// Etkin grupların araç tanımları (API biçimi). `stream` iken araç girdileri bekletmeden akar.
pub fn tool_defs(groups: &BTreeSet<String>, stream: bool) -> Vec<Value> {
    let mut out: Vec<Value> = tools::CATALOG
        .iter()
        .filter(|t| groups.contains(group_of(t.name)))
        .map(|t| {
            let mut v = json!({
                "name": t.name,
                "description": t.description,
                "input_schema": (t.schema)(),
            });
            if stream {
                v["eager_input_streaming"] = json!(true);
            }
            v
        })
        .collect();
    // Önbellek noktası: araç listesi ve sistem metni her istekte aynı kalır
    if let Some(last) = out.last_mut() {
        last["cache_control"] = json!({"type": "ephemeral"});
    }
    out
}

/// Sistem metni.
pub fn system_prompt(cfg: &Config, groups: &BTreeSet<String>) -> String {
    let all: Vec<String> = GROUPS
        .iter()
        .map(|(g, d)| {
            let mark = if groups.contains(*g) { "loaded" } else { "not loaded" };
            format!("- {g} ({mark}): {d}")
        })
        .collect();
    format!(
        "You are the assistant built into Regina, a native video, image, audio and music editor. \
         The user is looking at the app: your replies appear in its Assistant panel next to the \
         open documents, and your tools act on those documents live.\n\n\
         Work in small, checked steps: read the current state first, make one apply call per \
         logical change (each becomes one undo step the user can revert), then verify by \
         rendering or measuring. Edit and export tools may need the user's approval; if a call \
         is denied, do not retry it, ask what the user wants instead. Never save, export or \
         overwrite files unless the user asked for it. Do not invent file paths.\n\n\
         Reply in {lang} unless the user writes in another language. Keep replies short and \
         concrete; say what you changed.\n\n\
         Tool groups:\n{groups}\n\
         Call regina_tools with `load` to make another group's tools available (they appear \
         in your next step), or with `query` to search tool descriptions.\n\n{base}",
        lang = cfg.language,
        groups = all.join("\n"),
        base = crate::mcp::INSTRUCTIONS,
    )
}

/// `regina_tools` çağrısındaki `load` grupları.
pub fn requested_groups(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match &args["load"] {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => out.extend(a.iter().filter_map(|v| v.as_str().map(String::from))),
        _ => {}
    }
    out.retain(|g| GROUPS.iter().any(|(n, _)| n == g));
    out
}

/// Araç sonucunu `tool_result` içeriğine çevirir.
fn result_content(out: &ToolOutput, send_images: bool) -> Vec<Value> {
    let mut v = Vec::new();
    for c in &out.content {
        match c {
            Content::Text { text } => {
                let text = if text.len() > MAX_TOOL_TEXT {
                    let mut end = MAX_TOOL_TEXT;
                    while !text.is_char_boundary(end) {
                        end -= 1;
                    }
                    format!("{}\n… [truncated: {} more bytes]", &text[..end], text.len() - end)
                } else {
                    text.clone()
                };
                v.push(json!({"type": "text", "text": text}));
            }
            Content::Image { data, mime_type } => {
                if send_images {
                    v.push(json!({
                        "type": "image",
                        "source": {"type": "base64", "media_type": mime_type, "data": data},
                    }));
                } else {
                    v.push(json!({"type": "text", "text": "[image not sent: the user turned off sending images]"}));
                }
            }
        }
    }
    if v.is_empty() {
        v.push(json!({"type": "text", "text": "(no output)"}));
    }
    v
}

/// Son mesajın son bloğuna önbellek noktası koyar (önceki noktalar kaldırılır).
fn mark_cache(messages: &mut [Value]) {
    for m in messages.iter_mut() {
        if let Some(arr) = m["content"].as_array_mut() {
            for b in arr {
                if let Some(o) = b.as_object_mut() {
                    o.remove("cache_control");
                }
            }
        }
    }
    if let Some(last) = messages.last_mut()
        && let Some(arr) = last["content"].as_array_mut()
        && let Some(b) = arr.last_mut()
        && b.is_object()
    {
        b["cache_control"] = json!({"type": "ephemeral"});
    }
}

/// Bir istek: akış olarak okunan model yanıtı.
struct Reply {
    blocks: Vec<Value>,
    stop: String,
}

/// SSE akışını okur, blokları biriktirir.
fn read_stream(
    body: impl Read,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(Event),
) -> Result<Reply, String> {
    let reader = BufReader::new(body);
    let mut blocks: Vec<Value> = Vec::new();
    let mut partial: Vec<String> = Vec::new();
    let mut stop = String::new();
    let mut data = String::new();
    let mut usage = (0u64, 0u64, 0u64);
    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let line = line.map_err(|e| format!("akış okunamadı: {e}"))?;
        if let Some(d) = line.strip_prefix("data:") {
            data.push_str(d.trim_start());
            continue;
        }
        if !line.is_empty() || data.is_empty() {
            continue;
        }
        // Boş satır: olay tamam
        let ev: Value = serde_json::from_str(&data).map_err(|e| format!("bozuk olay: {e}"))?;
        data.clear();
        let idx = ev["index"].as_u64().unwrap_or(0) as usize;
        match ev["type"].as_str().unwrap_or("") {
            "message_start" => {
                let u = &ev["message"]["usage"];
                usage.0 = u["input_tokens"].as_u64().unwrap_or(0)
                    + u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                usage.2 = u["cache_read_input_tokens"].as_u64().unwrap_or(0);
            }
            "content_block_start" => {
                while blocks.len() <= idx {
                    blocks.push(Value::Null);
                    partial.push(String::new());
                }
                let b = ev["content_block"].clone();
                if b["type"] == "thinking" || b["type"] == "redacted_thinking" {
                    on_event(Event::Thinking);
                }
                blocks[idx] = b;
            }
            "content_block_delta" => {
                let Some(b) = blocks.get_mut(idx) else { continue };
                let d = &ev["delta"];
                match d["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        let t = d["text"].as_str().unwrap_or("");
                        let cur = b["text"].as_str().unwrap_or("").to_string() + t;
                        b["text"] = json!(cur);
                        on_event(Event::Text(t.to_string()));
                    }
                    "input_json_delta" => {
                        partial[idx].push_str(d["partial_json"].as_str().unwrap_or(""));
                    }
                    "thinking_delta" => {
                        let cur = b["thinking"].as_str().unwrap_or("").to_string()
                            + d["thinking"].as_str().unwrap_or("");
                        b["thinking"] = json!(cur);
                    }
                    "signature_delta" => {
                        let cur = b["signature"].as_str().unwrap_or("").to_string()
                            + d["signature"].as_str().unwrap_or("");
                        b["signature"] = json!(cur);
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                if let Some(b) = blocks.get_mut(idx)
                    && b["type"] == "tool_use"
                {
                    let raw = partial[idx].trim();
                    if raw.is_empty() {
                        if !b["input"].is_object() {
                            b["input"] = json!({});
                        }
                    } else {
                        match serde_json::from_str::<Value>(raw) {
                            Ok(v) => b["input"] = v,
                            // Bozuk girdi: modele hata olarak bildirilir
                            Err(_) => b["input"] = json!({"__invalid_json": raw}),
                        }
                    }
                }
            }
            "message_delta" => {
                if let Some(s) = ev["delta"]["stop_reason"].as_str() {
                    stop = s.to_string();
                }
                usage.1 = ev["usage"]["output_tokens"].as_u64().unwrap_or(usage.1);
            }
            "message_stop" => break,
            "error" => {
                let e = &ev["error"];
                return Err(format!(
                    "{}: {}",
                    e["type"].as_str().unwrap_or("error"),
                    e["message"].as_str().unwrap_or("")
                ));
            }
            _ => {}
        }
    }
    on_event(Event::Usage { input: usage.0, output: usage.1, cache_read: usage.2 });
    blocks.retain(|b| !b.is_null());
    Ok(Reply { blocks, stop })
}

/// Hata gövdesinden okunur ileti.
fn api_error(status: u16, body: &str) -> String {
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(String::from))
        .unwrap_or_else(|| body.chars().take(300).collect());
    match status {
        401 => format!("API anahtarı geçersiz (401): {msg}"),
        403 => format!("Bu işlem için izin yok (403): {msg}"),
        404 => format!("Model ya da adres bulunamadı (404): {msg}"),
        429 => format!("İstek sınırı aşıldı (429): {msg}"),
        529 => format!("Servis şu an yoğun (529): {msg}"),
        s => format!("HTTP {s}: {msg}"),
    }
}

/// Tek istek gönderir; geçici hatalarda (429, 5xx) birkaç kez yeniden dener.
fn post(
    cfg: &Config,
    body: &Value,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(Event),
) -> Result<Reply, String> {
    // rustls için ring şifreleme sağlayıcısı (süreçte bir kez)
    static PROVIDER: std::sync::Once = std::sync::Once::new();
    PROVIDER.call_once(|| {
        // ring: derleme için cmake / NASM gerekmez (aws-lc'nin aksine); kuantum sonrası
        // anahtar değişimi olmaması bu kullanım için sorun değil
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .build()
        .into();
    let url = format!("{}/v1/messages", cfg.base_url.trim_end_matches('/'));
    let payload = serde_json::to_vec(body).map_err(|e| e.to_string())?;
    let mut wait = 2u64;
    for attempt in 0..4 {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let resp = agent
            .post(&url)
            .header("x-api-key", &cfg.api_key)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json")
            .send(&payload[..])
            .map_err(|e| format!("bağlantı kurulamadı: {e}"))?;
        let status = resp.status().as_u16();
        if status == 200 {
            on_event(Event::Started);
            return read_stream(resp.into_body().into_reader(), cancel, on_event);
        }
        let text = resp.into_body().read_to_string().unwrap_or_default();
        let retry = matches!(status, 429 | 500 | 502 | 503 | 504 | 529);
        if !retry || attempt == 3 {
            return Err(api_error(status, &text));
        }
        for _ in 0..wait * 10 {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        wait *= 2;
    }
    Err("yanıt alınamadı".into())
}

/// Yanıt gelmemiş araç çağrılarına hata sonucu ekler (durdurma sonrası konuşma geçerli kalır).
pub fn close_open_tool_calls(messages: &mut Vec<Value>, why: &str) {
    let Some(last) = messages.last() else { return };
    if last["role"] != "assistant" {
        return;
    }
    let ids: Vec<String> = last["content"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|b| b["type"] == "tool_use")
                .filter_map(|b| b["id"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        return;
    }
    let results: Vec<Value> = ids
        .iter()
        .map(|id| json!({"type": "tool_result", "tool_use_id": id, "content": why, "is_error": true}))
        .collect();
    messages.push(json!({"role": "user", "content": results}));
}

/// Bir kullanıcı mesajının turu: model yanıtlar, araç isterse `exec` ile yürütülür, sonuç geri
/// gönderilir; model bitirene (ya da durdurulana) dek sürer. `messages` sona kullanıcı mesajı
/// eklenmiş olarak verilir; tur boyunca yanıtlar ve araç sonuçları eklenir.
pub fn run_turn(
    cfg: &Config,
    groups: &mut BTreeSet<String>,
    messages: &mut Vec<Value>,
    exec: &mut dyn FnMut(&str, &Value) -> ToolOutput,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), String> {
    for _ in 0..MAX_STEPS {
        mark_cache(messages);
        let body = json!({
            "model": cfg.model,
            "max_tokens": cfg.max_tokens,
            "stream": true,
            "thinking": {"type": "adaptive"},
            "system": [{"type": "text", "text": system_prompt(cfg, groups), "cache_control": {"type": "ephemeral"}}],
            "tools": tool_defs(groups, true),
            "messages": messages,
        });
        let reply = match post(cfg, &body, cancel, on_event) {
            Ok(r) => r,
            Err(e) if e == "cancelled" => {
                on_event(Event::Stop("cancelled".into()));
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let tool_calls: Vec<Value> =
            reply.blocks.iter().filter(|b| b["type"] == "tool_use").cloned().collect();
        let content = if reply.blocks.is_empty() {
            vec![json!({"type": "text", "text": "…"})]
        } else {
            reply.blocks
        };
        messages.push(json!({"role": "assistant", "content": content}));
        // Kesilmiş yanıtta yarım araç çağrısı çalıştırılmaz
        if reply.stop != "tool_use" || tool_calls.is_empty() {
            close_open_tool_calls(messages, "The response was cut off before this tool ran.");
            on_event(Event::Stop(reply.stop));
            return Ok(());
        }
        let mut results = Vec::new();
        for call in tool_calls {
            let id = call["id"].as_str().unwrap_or("").to_string();
            let name = call["name"].as_str().unwrap_or("").to_string();
            let input = call["input"].clone();
            if cancel.load(Ordering::Relaxed) {
                results.push(json!({"type": "tool_result", "tool_use_id": id, "content": "Stopped by the user.", "is_error": true}));
                continue;
            }
            on_event(Event::ToolUse { id: id.clone(), name: name.clone(), input: input.clone() });
            let out = if input.get("__invalid_json").is_some() {
                ToolOutput::error("INVALID_JSON: the tool input was not valid JSON; send it again.")
            } else if name == "regina_tools" {
                let load = requested_groups(&input);
                let fresh: Vec<String> =
                    load.into_iter().filter(|g| groups.insert(g.clone())).collect();
                if !fresh.is_empty() {
                    on_event(Event::Loaded(fresh));
                }
                exec(&name, &input)
            } else {
                exec(&name, &input)
            };
            let images: Vec<String> = out
                .content
                .iter()
                .filter_map(|c| match c {
                    Content::Image { data, .. } => Some(data.clone()),
                    _ => None,
                })
                .collect();
            on_event(Event::ToolResult {
                id: id.clone(),
                name,
                summary: out.summary(),
                is_error: out.is_error,
                images,
            });
            results.push(json!({
                "type": "tool_result",
                "tool_use_id": id,
                "content": result_content(&out, cfg.send_images),
                "is_error": out.is_error,
            }));
        }
        messages.push(json!({"role": "user", "content": results}));
        if cancel.load(Ordering::Relaxed) {
            on_event(Event::Stop("cancelled".into()));
            return Ok(());
        }
    }
    on_event(Event::Stop("max_steps".into()));
    Ok(())
}

/// Konuşmadaki ilk kullanıcı metninden kısa başlık.
pub fn title_of(messages: &[Value]) -> String {
    let first = messages
        .iter()
        .find(|m| m["role"] == "user" && m["content"].is_string())
        .and_then(|m| m["content"].as_str())
        .unwrap_or("");
    let t: String = first.chars().take(48).collect();
    if first.chars().count() > 48 { format!("{t}…") } else { t }
}

/// Testler için yerel sahte Messages API (uygulama testleri de kullanır).
#[doc(hidden)]
pub mod testkit {
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    pub fn sse(events: &[Value]) -> String {
        let mut s = String::new();
        for e in events {
            s.push_str(&format!("event: {}\ndata: {}\n\n", e["type"].as_str().unwrap_or(""), e));
        }
        s
    }

    /// Sırayla verilen yanıtları döndüren yerel sahte API; gelen istek gövdelerini saklar.
    pub fn mock_api(replies: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("port");
        let url = format!("http://{}", listener.local_addr().expect("adres"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        std::thread::spawn(move || {
            for (status, body) in replies {
                let Ok((mut sock, _)) = listener.accept() else { return };
                let mut reader = BufReader::new(sock.try_clone().expect("soket"));
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let l = line.trim_end();
                    if l.is_empty() {
                        break;
                    }
                    if let Some(v) = l.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut buf = vec![0u8; len];
                let _ = reader.read_exact(&mut buf);
                if let Ok(v) = serde_json::from_slice::<Value>(&buf) {
                    seen2.lock().expect("kilit").push(v);
                }
                let ctype = if status == 200 { "text/event-stream" } else { "application/json" };
                let _ = write!(
                    sock,
                    "HTTP/1.1 {status} X\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.flush();
            }
        });
        (url, seen)
    }

    pub fn tool_call_reply(id: &str, name: &str, input: &Value) -> String {
        let js = input.to_string();
        let (a, b) = js.split_at(js.len() / 2);
        sse(&[
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 10, "output_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "plan"}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "sig"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Bakıyorum."}}),
            json!({"type": "content_block_stop", "index": 1}),
            json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": a}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": b}}),
            json!({"type": "content_block_stop", "index": 2}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 20}}),
            json!({"type": "message_stop"}),
        ])
    }

    pub fn text_reply(text: &str) -> String {
        sse(&[
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 30, "cache_read_input_tokens": 25}}}),
            json!({"type": "ping"}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 5}}),
            json!({"type": "message_stop"}),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;
    use crate::headless::HeadlessSession;

    fn cfg(url: &str) -> Config {
        Config { base_url: url.into(), ..Config::new("test-key") }
    }

    #[test]
    fn tool_loop_runs_tools_and_keeps_thinking() {
        let (url, seen) = mock_api(vec![
            (200, tool_call_reply("toolu_1", "daw_new", &json!({"name": "Demo", "bpm": 90}))),
            (200, tool_call_reply("toolu_2", "regina_tools", &json!({"load": ["image"]}))),
            (200, text_reply("Oturum hazır.")),
        ]);
        let mut s = HeadlessSession::default();
        let mut groups: BTreeSet<String> =
            ["core", "music"].iter().map(|s| s.to_string()).collect();
        let mut messages = vec![json!({"role": "user", "content": "Yeni bir oturum aç"})];
        let mut events = Vec::new();
        let cancel = AtomicBool::new(false);
        run_turn(
            &cfg(&url),
            &mut groups,
            &mut messages,
            &mut |name, args| tools::call(&mut s, name, args).expect("araç"),
            &cancel,
            &mut |e| events.push(e),
        )
        .expect("tur");
        assert!(events.contains(&Event::Stop("end_turn".into())), "{events:?}");
        assert!(events.contains(&Event::Loaded(vec!["image".into()])));
        assert!(events.iter().any(|e| matches!(e, Event::Usage { cache_read: 25, .. })));
        // user, assistant(tool), user(result), assistant(tool), user(result), assistant(text)
        assert_eq!(messages.len(), 6, "{messages:#?}");
        let a = &messages[1]["content"];
        assert_eq!(a[0]["type"], "thinking");
        assert_eq!(a[0]["signature"], "sig");
        assert_eq!(a[2]["input"]["bpm"], 90);
        assert_eq!(messages[2]["content"][0]["tool_use_id"], "toolu_1");
        assert_eq!(messages[2]["content"][0]["is_error"], false);
        let list = tools::call(&mut s, "daw_list", &json!({})).expect("araç");
        let Content::Text { text } = &list.content[0] else { panic!("metin yok") };
        assert!(text.contains("Demo"), "araç başsız oturumda çalıştı: {text}");
        let reqs = seen.lock().expect("kilit");
        assert_eq!(reqs.len(), 3);
        assert_eq!(reqs[0]["model"], DEFAULT_MODEL);
        assert_eq!(reqs[0]["stream"], true);
        assert_eq!(reqs[0]["thinking"]["type"], "adaptive");
        let names = |r: &Value| -> Vec<String> {
            r["tools"]
                .as_array()
                .expect("araçlar")
                .iter()
                .map(|t| t["name"].as_str().unwrap_or("").to_string())
                .collect()
        };
        assert!(names(&reqs[0]).contains(&"daw_apply".to_string()));
        assert!(!names(&reqs[0]).iter().any(|n| n.starts_with("image_")));
        // regina_tools sonrası görsel araçları da gönderilir
        assert!(names(&reqs[2]).contains(&"image_apply".to_string()));
        assert_eq!(reqs[0]["tools"][0]["eager_input_streaming"], true);
        // Önbellek noktası yalnız son mesajda
        let last = reqs[1]["messages"].as_array().expect("mesajlar").last().cloned().expect("son");
        assert!(
            last["content"].as_array().expect("içerik").last().expect("b")["cache_control"]
                .is_object()
        );
        assert!(reqs[1]["messages"][1]["content"][2].get("cache_control").is_none());
    }

    #[test]
    fn api_errors_are_readable_and_cut_off_tools_do_not_run() {
        let (url, _) = mock_api(vec![(
            401,
            json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}).to_string(),
        )]);
        let mut groups: BTreeSet<String> = ["core"].iter().map(|s| s.to_string()).collect();
        let mut messages = vec![json!({"role": "user", "content": "Merhaba"})];
        let cancel = AtomicBool::new(false);
        let err = run_turn(
            &cfg(&url),
            &mut groups,
            &mut messages,
            &mut |_, _| ToolOutput::text("x"),
            &cancel,
            &mut |_| {},
        )
        .expect_err("401");
        assert!(err.contains("401") && err.contains("invalid x-api-key"), "{err}");

        // max_tokens ile kesilen yanıttaki araç çağrısı çalıştırılmaz, konuşma geçerli kalır
        let cut = tool_call_reply("toolu_9", "daw_new", &json!({}))
            .replace("\"stop_reason\":\"tool_use\"", "\"stop_reason\":\"max_tokens\"");
        let (url, _) = mock_api(vec![(200, cut)]);
        let mut ran = false;
        let mut events = Vec::new();
        run_turn(
            &cfg(&url),
            &mut groups,
            &mut messages,
            &mut |_, _| {
                ran = true;
                ToolOutput::text("x")
            },
            &cancel,
            &mut |e| events.push(e),
        )
        .expect("tur");
        assert!(!ran);
        assert!(events.contains(&Event::Stop("max_tokens".into())));
        let last = messages.last().expect("son");
        assert_eq!(last["role"], "user");
        assert_eq!(last["content"][0]["tool_use_id"], "toolu_9");
        assert_eq!(last["content"][0]["is_error"], true);
    }

    #[test]
    fn groups_cover_every_tool() {
        for t in tools::CATALOG {
            let g = group_of(t.name);
            assert!(GROUPS.iter().any(|(n, _)| *n == g), "{}", t.name);
        }
        let all: BTreeSet<String> = GROUPS.iter().map(|(n, _)| n.to_string()).collect();
        assert_eq!(tool_defs(&all, false).len(), tools::CATALOG.len());
        assert_eq!(requested_groups(&json!({"load": ["music", "nope"]})), vec!["music"]);
    }
}
