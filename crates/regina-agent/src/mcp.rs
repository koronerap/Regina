//! Model Context Protocol sunucusu: satır başına bir JSON-RPC 2.0 iletisi (stdio taşıması).
//!
//! Yalnızca araçlar sunulur (`tools/list`, `tools/call`). Günlükler stdout'a değil stderr'e
//! yazılmalıdır; stdout protokole aittir.

use crate::bridge::BridgeClient;
use crate::headless::HeadlessSession;
use crate::tools::{self, ToolOutput};
use serde_json::{Value, json};
use std::io::{BufRead, Write};

pub const LATEST_PROTOCOL: &str = "2025-06-18";
const SUPPORTED: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

pub const INSTRUCTIONS: &str = "Regina is a video, image and audio editor. These tools edit the \
user's video project, open images and open audio documents. Start with regina_status (live = the open app, the user watches your \
edits; headless = a project file). Read before you write: project_info, timeline_list, \
media_list. Make edits with video_apply: batch related commands into one call so they become a \
single undoable step, pass expected_revision from your last read, and use dry_run when unsure. \
Times are seconds. Check results visually with render_frame. Still images have their own tools: \
image_list, image_info, image_apply (layers, selections, painting, adjustments, filters; pixel \
coordinates, colors 0..255), image_render and image_save. Audio documents (waveform editor) \
use wave_list, wave_info, wave_analyze (LUFS, peaks, silences), wave_waveform_image, \
wave_spectrogram_image, wave_apply (cuts, fades, loudness, effects, repair, stretch, markers; \
times in seconds) and wave_save. Multitrack music sessions (DAW) use daw_list, daw_info, \
daw_track, daw_analyze, daw_mix_image, daw_apply (tracks, clips, mixer, effects, sends, tempo, \
automation; instruments, MIDI clips, notes and chords; positions in seconds or bars), daw_notes, \
daw_music_reference and daw_save / daw_export / daw_export_midi. To score a video, daw_export the \
mix to a WAV, media_import it and place it with video_apply; after changing the music, export to the \
same path and media_import it again to refresh the clip. regina_tools searches this catalog by \
keyword or group. Never export or overwrite files the user did not ask for.";

pub trait Backend {
    fn tools(&self) -> Vec<Value> {
        tools::catalog().iter().map(|t| t.to_mcp()).collect()
    }

    /// Bilinmeyen araç için `None`.
    fn call(&mut self, name: &str, args: &Value) -> Option<ToolOutput>;
}

/// Başsız oturum doğrudan arka uçtur.
impl Backend for HeadlessSession {
    fn call(&mut self, name: &str, args: &Value) -> Option<ToolOutput> {
        tools::call(self, name, args)
    }
}

/// Açık uygulama varsa ona, yoksa başsız oturuma yönlendirir.
pub struct AutoBackend {
    pub headless: HeadlessSession,
    /// `false`: her zaman başsız.
    pub use_live: bool,
    client: Option<BridgeClient>,
}

impl AutoBackend {
    pub fn new(headless: HeadlessSession, use_live: bool) -> Self {
        AutoBackend { headless, use_live, client: None }
    }
}

impl Backend for AutoBackend {
    fn call(&mut self, name: &str, args: &Value) -> Option<ToolOutput> {
        tools::find(name)?;
        if self.use_live {
            if self.client.is_none() {
                self.client = BridgeClient::connect();
            }
            if let Some(c) = &mut self.client {
                match c.call(name, args) {
                    Ok(out) => return Some(out),
                    Err(e) => {
                        self.client = None;
                        return Some(ToolOutput::error(format!(
                            "Regina uygulamasıyla bağlantı koptu ({e}). Uygulama kapandıysa sonraki \
                             çağrılar başsız kipte çalışır; regina_status ile denetleyin."
                        )));
                    }
                }
            }
        }
        tools::call(&mut self.headless, name, args)
    }
}

fn response(id: Value, result: Result<Value, (i64, String)>) -> Value {
    match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err((code, message)) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
    }
}

/// Tek bir iletiyi işler; yanıt gerekmiyorsa `None`.
pub fn handle(backend: &mut dyn Backend, msg: &Value) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str)?;
    let id = msg.get("id").cloned();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => {
            let req = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let v = if SUPPORTED.contains(&req) { req } else { LATEST_PROTOCOL };
            Ok(json!({
                "protocolVersion": v,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "regina", "title": "Regina", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": backend.tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            match backend.call(name, &args) {
                Some(out) => Ok(serde_json::to_value(out).unwrap_or(Value::Null)),
                None => Err((-32602, format!("Unknown tool: {name}"))),
            }
        }
        "resources/list" => Ok(json!({"resources": []})),
        "resources/templates/list" => Ok(json!({"resourceTemplates": []})),
        "prompts/list" => Ok(json!({"prompts": []})),
        m if m.starts_with("notifications/") => return None,
        _ => Err((-32601, format!("Method not found: {method}"))),
    };
    // Kimliksiz istek bildirimdir: yanıt verilmez.
    let id = id?;
    Some(response(id, result))
}

/// Girdi bitene kadar iletileri işler.
pub fn serve(
    backend: &mut dyn Backend,
    input: impl BufRead,
    mut output: impl Write,
) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let replies: Vec<Value> = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => batch.iter().filter_map(|m| handle(backend, m)).collect(),
            Ok(msg) => handle(backend, &msg).into_iter().collect(),
            Err(e) => vec![response(Value::Null, Err((-32700, format!("Parse error: {e}"))))],
        };
        for r in replies {
            writeln!(output, "{r}")?;
        }
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdio_session_roundtrip() {
        let input = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "regina_status", "arguments": {}}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "nope"}}),
            json!({"jsonrpc": "2.0", "id": 5, "method": "unknown/method"}),
        ]
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("\n")
            + "\nnot json\n";
        let mut s = HeadlessSession::default();
        let mut out = Vec::new();
        serve(&mut s, input.as_bytes(), &mut out).expect("serve");
        let lines: Vec<Value> = String::from_utf8(out)
            .expect("utf8")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        assert_eq!(lines.len(), 6, "bildirime yanıt yok");
        assert_eq!(lines[0]["result"]["protocolVersion"], "2025-06-18");
        assert!(lines[1]["result"]["tools"].as_array().is_some_and(|t| t.len() > 10));
        assert_eq!(lines[2]["result"]["isError"], false);
        let text = lines[2]["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(text.contains("headless"));
        assert_eq!(lines[3]["error"]["code"], -32602);
        assert_eq!(lines[4]["error"]["code"], -32601);
        assert_eq!(lines[5]["error"]["code"], -32700);
    }
}
