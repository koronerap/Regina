//! Uygulama içi Asistan paneli (Faz 16).
//!
//! Kullanıcının kendi Anthropic API anahtarıyla Claude'a bağlanır. Her kullanıcı mesajı ayrı bir
//! iş parçacığında yürür ([`regina_agent::assistant::run_turn`]); modelin istediği araçlar ajan
//! köprüsünün kuyruğuna "Asistan" istemcisi olarak girer. Okuma araçları hemen çalışır,
//! düzenleme / dosya yazma / betik araçları onay ister (panelde satır içi kart). Araçların
//! döndürdüğü görüntüler modele gönderilmeden önce dökümde gösterilir.

use crate::app::ReginaApp;
use crate::i18n::{Language, tr, trf};
use crate::{icons, theme, widgets};
use egui::{RichText, Ui};
use regina_agent::assistant::{self, Config, Event};
use regina_agent::bridge::BridgeRequest;
use regina_agent::tools::ToolOutput;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

/// Asistanın köprüdeki istemci adı.
pub(crate) const CLIENT: &str = "Asistan";

/// Dökümdeki öğe.
pub(crate) enum Item {
    User(String),
    Assistant(String),
    Tool {
        id: String,
        name: String,
        args: String,
        /// (hata mı, özet)
        result: Option<(bool, String)>,
        images: Vec<egui::TextureHandle>,
    },
    Notice(String),
    Error(String),
}

enum WorkerMsg {
    Event(Event),
    Done { messages: Vec<Value>, groups: BTreeSet<String>, result: Result<(), String> },
}

pub(crate) struct Running {
    events: Receiver<WorkerMsg>,
    requests: Receiver<BridgeRequest>,
    cancel: Arc<AtomicBool>,
    thinking: bool,
}

#[derive(Default)]
pub(crate) struct AssistantState {
    pub open: bool,
    /// API biçimindeki konuşma.
    pub messages: Vec<Value>,
    pub items: Vec<Item>,
    pub input: String,
    pub running: Option<Running>,
    /// Yüklenmiş araç grupları (boşsa ilk mesajda çalışma alanına göre seçilir).
    pub groups: BTreeSet<String>,
    pub usage: (u64, u64),
    /// Ayarlar / boş durumdaki anahtar alanı.
    pub key_input: String,
    /// Bu oturumda sormadan izin verilen sınıflar.
    pub allowed: std::collections::HashSet<regina_agent::ToolClass>,
    /// Testlerde sahte API adresi.
    pub base_url: Option<String>,
    scroll_to_end: bool,
}

impl AssistantState {
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }
}

/// Etkin çalışma alanının araç grubu.
fn workspace_group(app: &ReginaApp) -> &'static str {
    if app.img.is_active() {
        "image"
    } else if app.wave.is_active() {
        "audio"
    } else if app.daw.is_active() {
        "music"
    } else {
        "video"
    }
}

fn decode_image(ctx: &egui::Context, b64: &str, n: usize) -> Option<egui::TextureHandle> {
    let bytes = regina_agent::b64::decode(b64)?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let ci = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(format!("assistant-img-{n}"), ci, egui::TextureOptions::LINEAR))
}

/// Araç girdisinin kısa gösterimi.
fn args_summary(v: &Value) -> String {
    let s = serde_json::to_string(v).unwrap_or_default();
    if s.chars().count() > 160 {
        format!("{}…", s.chars().take(160).collect::<String>())
    } else {
        s
    }
}

impl ReginaApp {
    pub(crate) fn toggle_assistant(&mut self) {
        self.assistant.open = !self.assistant.open;
    }

    fn assistant_config(&self) -> Option<Config> {
        let (key, _) = crate::secrets::api_key()?;
        let mut cfg = Config::new(key);
        cfg.model = self.prefs.assistant_model.clone();
        cfg.send_images = self.prefs.assistant_send_images;
        cfg.language = match crate::i18n::language() {
            Language::English => "English".into(),
            _ => "Turkish".into(),
        };
        if let Some(u) = &self.assistant.base_url {
            cfg.base_url = u.clone();
        }
        Some(cfg)
    }

    /// Kullanıcı mesajını gönderir ve turu başlatır.
    pub(crate) fn assistant_send(&mut self, ctx: &egui::Context, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() || self.assistant.is_running() {
            return;
        }
        let Some(cfg) = self.assistant_config() else {
            self.assistant.items.push(Item::Error(tr("Önce bir API anahtarı girin.").into()));
            return;
        };
        if self.assistant.groups.is_empty() {
            self.assistant.groups =
                ["core", workspace_group(self)].iter().map(|s| s.to_string()).collect();
        } else {
            // Kullanıcı başka bir düzenleyiciye geçtiyse onun araçları da gelsin
            self.assistant.groups.insert(workspace_group(self).to_string());
        }
        self.assistant.items.push(Item::User(text.clone()));
        self.assistant.messages.push(json!({"role": "user", "content": text}));
        self.assistant.scroll_to_end = true;

        let (ev_tx, ev_rx) = channel::<WorkerMsg>();
        let (req_tx, req_rx) = channel::<BridgeRequest>();
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let mut groups = self.assistant.groups.clone();
        let mut messages = self.assistant.messages.clone();
        let repaint = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        let spawned = std::thread::Builder::new().name("assistant".into()).spawn(move || {
            let ev = Mutex::new(ev_tx);
            let mut on_event = |e: Event| {
                if let Ok(tx) = ev.lock() {
                    let _ = tx.send(WorkerMsg::Event(e));
                }
                repaint();
            };
            let mut exec = |name: &str, args: &Value| -> ToolOutput {
                let (mut req, rx) = BridgeRequest::new(name, args.clone());
                req.client = CLIENT.into();
                if req_tx.send(req).is_err() {
                    return ToolOutput::error("Regina closed.");
                }
                repaint();
                rx.recv().unwrap_or_else(|_| ToolOutput::error("The request was dropped."))
            };
            let result = assistant::run_turn(
                &cfg,
                &mut groups,
                &mut messages,
                &mut exec,
                &c2,
                &mut on_event,
            );
            if c2.load(Ordering::Relaxed) {
                assistant::close_open_tool_calls(&mut messages, "Stopped by the user.");
            }
            if let Ok(tx) = ev.lock() {
                let _ = tx.send(WorkerMsg::Done { messages, groups, result });
            }
            repaint();
        });
        if spawned.is_err() {
            self.assistant.items.push(Item::Error(tr("Asistan başlatılamadı").into()));
            self.assistant.messages.pop();
            return;
        }
        self.assistant.running =
            Some(Running { events: ev_rx, requests: req_rx, cancel, thinking: true });
    }

    /// Turu durdurur: bekleyen araç istekleri reddedilir.
    pub(crate) fn assistant_stop(&mut self) {
        let Some(r) = &self.assistant.running else { return };
        r.cancel.store(true, Ordering::Relaxed);
        if self.agent.pending.as_ref().is_some_and(|p| p.client == CLIENT) {
            if let Some(p) = self.agent.pending.take() {
                p.respond(ToolOutput::error("Stopped by the user."));
            }
        }
        let (mine, rest): (Vec<_>, Vec<_>) =
            self.agent.queue.drain(..).partition(|r| r.client == CLIENT);
        self.agent.queue.extend(rest);
        for r in mine {
            r.respond(ToolOutput::error("Stopped by the user."));
        }
    }

    pub(crate) fn assistant_new_chat(&mut self) {
        if self.assistant.is_running() {
            return;
        }
        self.assistant.messages.clear();
        self.assistant.items.clear();
        self.assistant.groups.clear();
        self.assistant.usage = (0, 0);
    }

    /// Her kare: iş parçacığının olaylarını ve araç isteklerini alır.
    pub(crate) fn poll_assistant(&mut self, ctx: &egui::Context) {
        let Some(run) = self.assistant.running.as_mut() else { return };
        while let Ok(req) = run.requests.try_recv() {
            self.agent.queue.push_back(req);
        }
        let mut msgs = Vec::new();
        while let Ok(m) = run.events.try_recv() {
            msgs.push(m);
        }
        for m in msgs {
            match m {
                WorkerMsg::Event(e) => self.assistant_event(ctx, e),
                WorkerMsg::Done { messages, groups, result } => {
                    self.assistant.messages = messages;
                    self.assistant.groups = groups;
                    self.assistant.running = None;
                    if let Err(e) = result {
                        self.assistant.items.push(Item::Error(e));
                        // Yanıtsız kalan kullanıcı mesajı yeniden gönderilebilsin
                        if self.assistant.messages.last().is_some_and(|m| m["role"] == "user") {
                            self.assistant.messages.pop();
                        }
                    }
                    self.assistant.scroll_to_end = true;
                }
            }
        }
    }

    fn assistant_event(&mut self, ctx: &egui::Context, e: Event) {
        let st = &mut self.assistant;
        st.scroll_to_end = true;
        if let Some(r) = st.running.as_mut() {
            r.thinking = matches!(e, Event::Thinking | Event::Started);
        }
        match e {
            Event::Started | Event::Thinking => {}
            Event::Text(t) => match st.items.last_mut() {
                Some(Item::Assistant(s)) => s.push_str(&t),
                _ => st.items.push(Item::Assistant(t)),
            },
            Event::ToolUse { id, name, input } => {
                st.items.push(Item::Tool {
                    id,
                    name,
                    args: args_summary(&input),
                    result: None,
                    images: Vec::new(),
                });
            }
            Event::ToolResult { id, summary, is_error, images, .. } => {
                let base = st.items.len();
                if let Some(Item::Tool { result, images: tex, .. }) = st
                    .items
                    .iter_mut()
                    .rev()
                    .find(|i| matches!(i, Item::Tool { id: x, .. } if *x == id))
                {
                    *result = Some((is_error, summary));
                    for (k, b) in images.iter().enumerate() {
                        if let Some(t) = decode_image(ctx, b, base * 16 + k) {
                            tex.push(t);
                        }
                    }
                }
            }
            Event::Loaded(groups) => {
                let names: Vec<&str> = groups.iter().map(|g| group_label(g)).collect();
                st.items.push(Item::Notice(format!(
                    "{} {}",
                    tr("Araçlar yüklendi:"),
                    names.join(", ")
                )));
            }
            Event::Usage { input, output, .. } => {
                st.usage.0 += input;
                st.usage.1 += output;
            }
            Event::Stop(reason) => {
                let note = match reason.as_str() {
                    "max_tokens" => Some(tr("Yanıt uzunluk sınırında kesildi.")),
                    "refusal" => Some(tr("Model bu isteği yanıtlamadı.")),
                    "cancelled" => Some(tr("Durduruldu.")),
                    "max_steps" => {
                        Some(tr("Adım sınırına ulaşıldı; devam etmesini isteyebilirsiniz."))
                    }
                    _ => None,
                };
                if let Some(n) = note {
                    st.items.push(Item::Notice(n.into()));
                }
            }
        }
    }

    /// Sağ yan panel.
    pub(crate) fn assistant_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.label(RichText::new(icons::ASSISTANT).color(theme::accent()).size(16.0));
            ui.label(RichText::new(tr("Asistan")).family(theme::semibold()));
            let model = assistant::MODELS
                .iter()
                .find(|m| m.0 == self.prefs.assistant_model)
                .map(|m| m.1)
                .unwrap_or(self.prefs.assistant_model.as_str())
                .to_string();
            ui.label(RichText::new(model).size(theme::SIZE_SMALL).color(theme::text_faint()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::icon_button(ui, icons::CLOSE, tr("Asistanı kapat")).clicked() {
                    self.assistant.open = false;
                }
                let can_new = !self.assistant.is_running() && !self.assistant.items.is_empty();
                ui.add_enabled_ui(can_new, |ui| {
                    if widgets::icon_button(ui, icons::PLUS, tr("Yeni sohbet")).clicked() {
                        self.assistant_new_chat();
                    }
                });
            });
        });
        ui.separator();
        if crate::secrets::api_key().is_none() {
            self.assistant_key_ui(ui);
            return;
        }
        let input_h = 92.0;
        let avail = ui.available_height() - input_h;
        egui::ScrollArea::vertical()
            .id_salt("assistant-log")
            .max_height(avail.max(80.0))
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if self.assistant.items.is_empty() {
                    widgets::empty_state(
                        ui,
                        icons::ASSISTANT,
                        tr("Ne yapmak istersiniz?"),
                        tr("Asistan açık belgelere bakar ve onlarda değişiklik yapabilir. Düzenleme ve dosya yazma her seferinde onayınızı ister; her değişiklik geri alınabilir."),
                    );
                    for ex in [
                        tr("Bu videoya başlık ve geçişler ekle"),
                        tr("Bu kaydın sesini yayın için −14 LUFS'a getir"),
                        tr("90 BPM'lik bir beat ve akorlar yaz"),
                    ] {
                        if ui.add(egui::Button::new(RichText::new(ex).size(theme::SIZE_SMALL)).wrap()).clicked() {
                            self.assistant.input = ex.to_string();
                        }
                    }
                }
                self.assistant_items_ui(ui);
                if let Some(r) = &self.assistant.running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let t = if self.agent.pending.as_ref().is_some_and(|p| p.client == CLIENT) {
                            tr("Onayınız bekleniyor")
                        } else if r.thinking {
                            tr("Düşünüyor…")
                        } else {
                            tr("Çalışıyor…")
                        };
                        ui.label(RichText::new(t).size(theme::SIZE_SMALL).color(theme::text_dim()));
                    });
                }
                self.assistant_approval_ui(ui);
                if std::mem::take(&mut self.assistant.scroll_to_end) {
                    ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                }
            });
        ui.separator();
        self.assistant_input_ui(ui, &ctx);
    }

    fn assistant_items_ui(&mut self, ui: &mut Ui) {
        let send_images = self.prefs.assistant_send_images;
        for item in &self.assistant.items {
            match item {
                Item::User(t) => {
                    egui::Frame::new()
                        .fill(theme::bg_3())
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(egui::Label::new(t.as_str()).wrap().selectable(true));
                        });
                }
                Item::Assistant(t) => {
                    ui.add(egui::Label::new(t.as_str()).wrap().selectable(true));
                }
                Item::Tool { name, args, result, images, .. } => {
                    let (icon, col) = match result {
                        None => (icons::AGENT, theme::text_dim()),
                        Some((false, _)) => (icons::CHECK, theme::success()),
                        Some((true, _)) => (icons::X_CIRCLE, theme::danger()),
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon).color(col));
                        ui.label(
                            RichText::new(crate::agent::tool_title(name))
                                .size(theme::SIZE_SMALL)
                                .family(theme::semibold()),
                        )
                        .on_hover_text(args.as_str());
                    });
                    if let Some((_, s)) = result
                        && !s.is_empty()
                    {
                        ui.add(
                            egui::Label::new(
                                RichText::new(s.as_str())
                                    .size(theme::SIZE_SMALL)
                                    .color(theme::text_dim()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(s.as_str());
                    }
                    for t in images {
                        let w = ui.available_width().min(240.0);
                        let size = t.size_vec2();
                        let h = w * size.y / size.x.max(1.0);
                        let tip = if send_images {
                            tr("Bu görüntü modele gönderildi")
                        } else {
                            tr("Görüntü gönderme kapalı: model bu görüntüyü görmedi")
                        };
                        ui.add(egui::Image::new((t.id(), egui::vec2(w, h)))).on_hover_text(tip);
                    }
                }
                Item::Notice(t) => {
                    ui.label(
                        RichText::new(t.as_str())
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_faint()),
                    );
                }
                Item::Error(t) => {
                    ui.add(
                        egui::Label::new(
                            RichText::new(icons::label(icons::WARNING, t)).color(theme::danger()),
                        )
                        .wrap(),
                    );
                }
            }
            ui.add_space(theme::SPACE_2);
        }
    }

    /// Asistanın onay bekleyen isteği: panelde satır içi kart.
    fn assistant_approval_ui(&mut self, ui: &mut Ui) {
        let Some(req) = self.agent.pending.as_ref().filter(|p| p.client == CLIENT) else { return };
        let def = regina_agent::tools::find(&req.tool);
        let class = def.map(|d| tr(d.class.label())).unwrap_or("");
        let title = crate::agent::tool_title(&req.tool);
        let mut args = serde_json::to_string_pretty(&req.args).unwrap_or_default();
        if args.lines().count() > 14 {
            args = args.lines().take(14).collect::<Vec<_>>().join("\n") + "\n…";
        }
        let mut choice = None;
        egui::Frame::new()
            .fill(theme::bg_2())
            .stroke(egui::Stroke::new(1.0, theme::warning()))
            .corner_radius(6.0)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(icons::label(icons::WARNING, &trf("{} izin istiyor", &[&title])))
                        .family(theme::semibold()),
                );
                ui.label(RichText::new(class).size(theme::SIZE_SMALL).color(theme::text_dim()));
                egui::ScrollArea::vertical().id_salt("assistant-args").max_height(140.0).show(
                    ui,
                    |ui| {
                        ui.label(RichText::new(&args).monospace().size(theme::SIZE_SMALL));
                    },
                );
                ui.horizontal_wrapped(|ui| {
                    if widgets::primary_button(ui, tr("İzin ver")).clicked() {
                        choice = Some(crate::agent::Approval::Once);
                    }
                    if ui
                        .button(tr("Bu sohbette izin ver"))
                        .on_hover_text(tr("Bu türdeki istekler uygulama kapanana dek sorulmaz"))
                        .clicked()
                    {
                        choice = Some(crate::agent::Approval::Session);
                    }
                    if ui.button(tr("Reddet")).clicked() {
                        choice = Some(crate::agent::Approval::Deny);
                    }
                });
            });
        if let Some(c) = choice {
            self.resolve_agent_pending(c);
        }
    }

    fn assistant_input_ui(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let running = self.assistant.is_running();
        let resp = ui.add(
            egui::TextEdit::multiline(&mut self.assistant.input)
                .id(egui::Id::unique("assistant-input"))
                .hint_text(tr("Asistana yazın… (Enter gönderir, Shift+Enter yeni satır)"))
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)),
        );
        let enter =
            resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
        ui.horizontal(|ui| {
            let (u_in, u_out) = self.assistant.usage;
            if u_in + u_out > 0 {
                ui.label(
                    RichText::new(trf("{} girdi · {} çıktı belirteci", &[&u_in, &u_out]))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_faint()),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if running {
                    if ui.button(icons::label(icons::STOP, tr("Durdur"))).clicked() {
                        self.assistant_stop();
                    }
                } else {
                    let can = !self.assistant.input.trim().is_empty();
                    let send = ui
                        .add_enabled(
                            can,
                            egui::Button::new(icons::label(icons::SEND, tr("Gönder"))),
                        )
                        .clicked();
                    if (send || enter) && can {
                        let text = std::mem::take(&mut self.assistant.input);
                        self.assistant_send(ctx, text);
                    }
                }
            });
        });
    }

    /// Anahtar yokken: kısa açıklama ve anahtar alanı.
    /// Görünüm menülerindeki "Asistan" öğesi (dört düzenleyicide aynı).
    pub(crate) fn assistant_menu_item(&mut self, ui: &mut Ui) {
        let key = self.keymap.hint(crate::keymap::Cmd::Assistant);
        if crate::widgets::MenuItem::new(tr("Asistan"))
            .icon(icons::ASSISTANT)
            .shortcut(&key)
            .checked(self.assistant.open)
            .show(ui)
        {
            self.toggle_assistant();
        }
        ui.separator();
    }

    fn assistant_key_ui(&mut self, ui: &mut Ui) {
        widgets::empty_state(
            ui,
            icons::ASSISTANT,
            tr("Asistanı bağlayın"),
            tr(
                "Asistan, kendi Anthropic hesabınızla Claude'a bağlanır; anahtar Regina'yla gelmez. console.anthropic.com adresinden bir API anahtarı oluşturup buraya yapıştırın ya da ANTHROPIC_API_KEY ortam değişkenini ayarlayın. Anahtar bu bilgisayarda şifrelenerek saklanır.",
            ),
        );
        self.assistant_key_field(ui);
    }

    /// Anahtar alanı ve kaydet (panel ve ayarlar ortak).
    pub(crate) fn assistant_key_field(&mut self, ui: &mut Ui) {
        match crate::secrets::api_key() {
            Some((k, src)) => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icons::CHECK).color(theme::success()));
                    let from = match src {
                        crate::secrets::KeySource::Env => tr("ortam değişkeninden"),
                        crate::secrets::KeySource::Saved => tr("kayıtlı"),
                    };
                    ui.label(
                        RichText::new(format!("{} ({from})", crate::secrets::masked(&k)))
                            .size(theme::SIZE_SMALL),
                    );
                    if src == crate::secrets::KeySource::Saved
                        && ui.small_button(tr("Anahtarı sil")).clicked()
                    {
                        crate::secrets::clear_api_key();
                    }
                });
            }
            None => {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.assistant.key_input)
                            .password(true)
                            .hint_text("sk-ant-…")
                            .desired_width(220.0),
                    )
                    .on_hover_text(tr("Anthropic API anahtarı"));
                    let ok = self.assistant.key_input.trim().len() > 10;
                    if ui.add_enabled(ok, egui::Button::new(tr("Kaydet"))).clicked() {
                        match crate::secrets::save_api_key(self.assistant.key_input.trim()) {
                            Ok(()) => {
                                self.assistant.key_input.clear();
                                self.toasts.success(tr("API anahtarı kaydedildi"));
                            }
                            Err(e) => {
                                self.toasts.error(format!("{}: {e}", tr("Anahtar kaydedilemedi")))
                            }
                        }
                    }
                });
            }
        }
    }

    /// Durum çubuğunun sağındaki Asistan düğmesi (bütün çalışma alanlarında).
    pub(crate) fn assistant_status_button(&mut self, ui: &mut Ui) {
        let waiting = self.agent.pending.as_ref().is_some_and(|p| p.client == CLIENT);
        let col = if waiting {
            theme::warning()
        } else if self.assistant.open || self.assistant.is_running() {
            theme::accent()
        } else {
            theme::text_dim()
        };
        let key = self.keymap.hint(crate::keymap::Cmd::Assistant);
        let tip = if key.is_empty() {
            tr("Asistan").to_string()
        } else {
            format!("{} ({key})", tr("Asistan"))
        };
        if ui
            .link(RichText::new(icons::label(icons::ASSISTANT, tr("Asistan"))).small().color(col))
            .on_hover_text(tip)
            .clicked()
        {
            self.toggle_assistant();
        }
        ui.separator();
    }

    /// Ayarlar → Yapay zeka: Asistan bölümü.
    pub(crate) fn assistant_settings_ui(&mut self, ui: &mut Ui) {
        widgets::row(ui, tr("API anahtarı"), |ui| {
            ui.vertical(|ui| self.assistant_key_field(ui));
        });
        widgets::row(ui, tr("Model"), |ui| {
            let cur = assistant::MODELS
                .iter()
                .find(|m| m.0 == self.prefs.assistant_model)
                .map(|m| m.1.to_string())
                .unwrap_or_else(|| self.prefs.assistant_model.clone());
            egui::ComboBox::from_id_salt("assistant-model")
                .selected_text(cur)
                .width(200.0)
                .show_ui(ui, |ui| {
                    for (id, name) in assistant::MODELS {
                        if ui.selectable_label(self.prefs.assistant_model == *id, *name).clicked() {
                            self.prefs.assistant_model = id.to_string();
                            self.prefs.save();
                        }
                    }
                });
        });
        widgets::row(ui, tr("Görüntüler"), |ui| {
            if ui
                .checkbox(
                    &mut self.prefs.assistant_send_images,
                    tr("Araçların ürettiği görüntüleri modele gönder"),
                )
                .on_hover_text(tr(
                    "Kapalıyken kare, dalga formu ve karışım görüntüleri yalnız size gösterilir",
                ))
                .changed()
            {
                self.prefs.save();
            }
        });
    }
}

/// Araç grubunun görünen adı.
pub(crate) fn group_label(g: &str) -> &'static str {
    match g {
        "core" => tr("genel"),
        "video" => tr("video"),
        "image" => tr("görsel"),
        "audio" => tr("ses"),
        "music" => tr("müzik"),
        _ => "?",
    }
}
