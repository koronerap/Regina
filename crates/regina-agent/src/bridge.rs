//! Canlı köprü: açık Regina uygulaması 127.0.0.1 üzerinde rastgele bir bağlantı noktası açar
//! ve bağlantı noktasını + rastgele belirteci kullanıcı veri klasöründeki `bridge.json`
//! dosyasına yazar. MCP sunucusu (`regina-cli mcp`) bu dosyayı okuyup bağlanır; her istek
//! belirteci taşımalıdır. İletiler satır başına bir JSON nesnesidir.
//!
//! İstek: `{"token": "...", "tool": "timeline_list", "args": {...}}`
//! Yanıt: `{"output": ToolOutput}` ya da `{"error": "..."}`

use crate::tools::ToolOutput;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Uygulamanın kullanıcı onayı dahil bir isteği yanıtlaması için en uzun süre.
pub const REPLY_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Discovery {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub version: String,
}

pub fn discovery_path() -> PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Regina").join("bridge.json")
}

pub fn read_discovery() -> Option<Discovery> {
    let text = std::fs::read_to_string(discovery_path()).ok()?;
    serde_json::from_str(&text).ok()
}

/// Uygulamaya gelen bir araç isteği; `respond` ile yanıtlanmalıdır.
pub struct BridgeRequest {
    pub tool: String,
    pub args: Value,
    /// Bağlanan istemcinin adı (bilgi amaçlı).
    pub client: String,
    reply: Sender<ToolOutput>,
}

impl BridgeRequest {
    pub fn respond(self, out: ToolOutput) {
        let _ = self.reply.send(out);
    }

    /// Test ve yerel kullanım için yanıt kanalıyla birlikte istek oluşturur.
    pub fn new(tool: &str, args: Value) -> (Self, Receiver<ToolOutput>) {
        let (tx, rx) = channel();
        (BridgeRequest { tool: tool.into(), args, client: "yerel".into(), reply: tx }, rx)
    }
}

pub struct BridgeServer {
    pub port: u16,
    token: String,
    rx: Receiver<BridgeRequest>,
    stop: Arc<AtomicBool>,
    discovery: Option<PathBuf>,
}

fn constant_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl BridgeServer {
    /// Dinlemeye başlar. `wake`, yeni istek geldiğinde arayüzü uyandırır.
    /// `publish` ise keşif dosyası yazılır (testlerde kapalı).
    pub fn start(wake: Arc<dyn Fn() + Send + Sync>, publish: bool) -> std::io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = listener.local_addr()?.port();
        let token = uuid::Uuid::new_v4().simple().to_string();
        let (tx, rx) = channel::<BridgeRequest>();
        let tx = Arc::new(Mutex::new(tx));
        let stop = Arc::new(AtomicBool::new(false));
        {
            let token = token.clone();
            let stop = stop.clone();
            std::thread::Builder::new().name("regina-bridge".into()).spawn(move || {
                for conn in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = conn else { continue };
                    let token = token.clone();
                    let tx = tx.clone();
                    let wake = wake.clone();
                    let _ = std::thread::Builder::new()
                        .name("regina-bridge-conn".into())
                        .spawn(move || serve_conn(stream, &token, &tx, wake.as_ref()));
                }
            })?;
        }
        let discovery = if publish {
            let path = discovery_path();
            if let Some(d) = path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let info = Discovery {
                port,
                token: token.clone(),
                pid: std::process::id(),
                version: env!("CARGO_PKG_VERSION").into(),
            };
            std::fs::write(&path, serde_json::to_string_pretty(&info).unwrap_or_default())?;
            Some(path)
        } else {
            None
        };
        Ok(BridgeServer { port, token, rx, stop, discovery })
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// Bekleyen istekler.
    pub fn poll(&self) -> Vec<BridgeRequest> {
        self.rx.try_iter().collect()
    }
}

impl Drop for BridgeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Bekleyen `accept`'i uyandır
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)),
            Duration::from_millis(200),
        );
        if let Some(p) = &self.discovery {
            // Yalnızca bizim yazdığımız dosyayı sil (başka bir örnek üzerine yazmış olabilir)
            if read_discovery().is_some_and(|d| d.pid == std::process::id() && d.port == self.port)
            {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

fn serve_conn(
    stream: TcpStream,
    token: &str,
    tx: &Mutex<Sender<BridgeRequest>>,
    wake: &(dyn Fn() + Send + Sync),
) {
    let Ok(read_half) = stream.try_clone() else { return };
    let reader = BufReader::new(read_half);
    let mut writer = stream;
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Err(e) => json!({"error": format!("geçersiz ileti: {e}")}),
            Ok(msg) => {
                let ok =
                    msg.get("token").and_then(Value::as_str).is_some_and(|t| constant_eq(t, token));
                if !ok {
                    // Yanlış belirteç: bağlantıyı kapat
                    let _ = writeln!(writer, "{}", json!({"error": "yetkisiz"}));
                    return;
                }
                let tool = msg.get("tool").and_then(Value::as_str).unwrap_or("").to_string();
                let args = msg.get("args").cloned().unwrap_or(json!({}));
                let client = msg
                    .get("client")
                    .and_then(Value::as_str)
                    .unwrap_or("MCP istemcisi")
                    .to_string();
                let (rtx, rrx) = channel();
                let req = BridgeRequest { tool, args, client, reply: rtx };
                let sent = tx.lock().map(|t| t.send(req).is_ok()).unwrap_or(false);
                if !sent {
                    json!({"error": "uygulama kapanıyor"})
                } else {
                    wake();
                    match rrx.recv_timeout(REPLY_TIMEOUT) {
                        Ok(out) => json!({"output": out}),
                        Err(_) => {
                            json!({"error": "uygulama yanıt vermedi (onay bekleniyor olabilir)"})
                        }
                    }
                }
            }
        };
        if writeln!(writer, "{reply}").and_then(|_| writer.flush()).is_err() {
            break;
        }
    }
}

/// Köprü istemcisi (MCP sunucusu tarafı).
pub struct BridgeClient {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
    token: String,
    pub client_name: String,
}

impl BridgeClient {
    /// Keşif dosyasındaki uygulamaya bağlanır; uygulama açık değilse `None`.
    pub fn connect() -> Option<Self> {
        let d = read_discovery()?;
        Self::connect_to(d.port, &d.token)
    }

    pub fn connect_to(port: u16, token: &str) -> Option<Self> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let s = TcpStream::connect_timeout(&addr, Duration::from_millis(400)).ok()?;
        let _ = s.set_read_timeout(Some(REPLY_TIMEOUT + Duration::from_secs(5)));
        let reader = BufReader::new(s.try_clone().ok()?);
        Some(BridgeClient {
            writer: s,
            reader,
            token: token.into(),
            client_name: "MCP istemcisi".into(),
        })
    }

    pub fn call(&mut self, tool: &str, args: &Value) -> Result<ToolOutput, String> {
        let msg =
            json!({"token": self.token, "tool": tool, "args": args, "client": self.client_name});
        writeln!(self.writer, "{msg}").map_err(|e| e.to_string())?;
        self.writer.flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        let n = self.reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("bağlantı kapandı".into());
        }
        let v: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if let Some(e) = v.get("error").and_then(Value::as_str) {
            return Err(e.to_string());
        }
        serde_json::from_value(v.get("output").cloned().unwrap_or(Value::Null))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_roundtrip_and_auth() {
        let server = BridgeServer::start(Arc::new(|| {}), false).expect("dinle");
        let port = server.port;
        let token = server.token().to_string();
        let worker = std::thread::spawn(move || {
            let mut c = BridgeClient::connect_to(port, &token).expect("bağlan");
            c.call("regina_status", &json!({}))
        });
        // Uygulama döngüsü taklidi
        let mut answered = false;
        for _ in 0..200 {
            for req in server.poll() {
                assert_eq!(req.tool, "regina_status");
                req.respond(ToolOutput::text("canlı"));
                answered = true;
            }
            if answered {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let out = worker.join().expect("iş parçacığı").expect("yanıt");
        assert_eq!(out, ToolOutput::text("canlı"));

        let mut bad = BridgeClient::connect_to(port, "yanlış").expect("bağlan");
        assert_eq!(bad.call("regina_status", &json!({})), Err("yetkisiz".into()));
        assert!(server.poll().is_empty());
    }
}
