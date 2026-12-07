//! Canlı ajan köprüsü (Faz 9).
//!
//! MCP istemcileri (`regina-cli mcp`) yerel köprü üzerinden araç çağırır; çağrılar her karede
//! burada açık belgeye uygulanır. İzin kipi okumaya her zaman izin verir; düzenleme, dosya yazma
//! ve betik için kullanıcıya sorabilir. Ajanın her düzenlemesi geçmişte "Ajan: …" adıyla tek bir
//! geri alma adımıdır.

use crate::app::ReginaApp;
use crate::editor::Editor;
use crate::i18n::{tr, tr_str, trf};
use crate::{icons, theme};
use egui::{RichText, Ui};
use regina_agent::bridge::{BridgeRequest, BridgeServer};
use regina_agent::image_tools::history_labels;
use regina_agent::tools::{self, ToolClass, ToolOutput};
use regina_agent::{
    ImageInfo, ImageSession, SeqInfo, SeqSession, SeqView, VideoSession, WaveInfo, WaveSession,
};
use regina_core::{ClipId, MediaAsset, Project, Time};
use regina_engine::eval::SyncProvider;
use regina_engine::{EvalOptions, build_frame};
use regina_media::encode::ExportSettings;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Yapay zeka ajanlarının erişim düzeyi.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AgentAccess {
    /// Köprü kapalı.
    Off,
    /// Yalnızca okuma araçları.
    ReadOnly,
    /// Okuma serbest; düzenleme, dosya yazma ve betik için sor.
    #[default]
    Ask,
    /// Her şeye izin ver.
    Full,
}

impl AgentAccess {
    pub const ALL: [AgentAccess; 4] =
        [AgentAccess::Off, AgentAccess::ReadOnly, AgentAccess::Ask, AgentAccess::Full];

    pub fn label(self) -> &'static str {
        match self {
            AgentAccess::Off => tr("Kapalı"),
            AgentAccess::ReadOnly => tr("Salt okunur"),
            AgentAccess::Ask => tr("Düzenlemeden önce sor"),
            AgentAccess::Full => tr("Tam erişim"),
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            AgentAccess::Off => tr("Yapay zeka araçları açık projeye bağlanamaz."),
            AgentAccess::ReadOnly => {
                tr("Ajanlar projeyi okuyup kare görüntüsü alabilir; değişiklik yapamaz.")
            }
            AgentAccess::Ask => tr(
                "Okuma serbesttir. Düzenleme, dosya yazma ve betik çalıştırma için her seferinde onayınız istenir.",
            ),
            AgentAccess::Full => tr(
                "Ajanlar sormadan düzenleyebilir ve dosya yazabilir. Her düzenleme geri alınabilir.",
            ),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum EventStatus {
    Done,
    Failed,
    Denied,
}

pub(crate) struct AgentEvent {
    pub at: Instant,
    pub client: String,
    pub tool: String,
    pub class: ToolClass,
    pub status: EventStatus,
    pub summary: String,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Approval {
    Once,
    Session,
    Deny,
}

enum Decision {
    Allow,
    Ask,
    Deny(&'static str),
}

#[derive(Default)]
pub(crate) struct AgentState {
    pub server: Option<BridgeServer>,
    pub start_error: Option<String>,
    pub log: VecDeque<AgentEvent>,
    pub queue: VecDeque<BridgeRequest>,
    /// Onay bekleyen istek.
    pub pending: Option<BridgeRequest>,
    /// Bu oturumda sormadan izin verilen sınıflar.
    pub allowed: HashSet<ToolClass>,
    renderer: Option<regina_render::Renderer>,
    provider: SyncProvider,
    pub last_activity: Option<Instant>,
}

const LOG_MAX: usize = 200;

/// Çalışma zamanında üretilen geçmiş etiketleri ve izin sınıfları: hepsinin çevirisi olmalı.
#[cfg(test)]
pub(crate) const KNOWN_LABELS: [&str; 35] = [
    "Medya ekle",
    "Metin ekle",
    "Renk klibi ekle",
    "Böl",
    "Sil",
    "Taşı",
    "Kırp",
    "Hız",
    "Çoğalt",
    "Grupla",
    "Grubu çöz",
    "Bağla",
    "Bağlantıyı kaldır",
    "Geçiş ekle",
    "Geçişi kaldır",
    "Efekt ekle",
    "Efekti kaldır",
    "Efekt ayarı",
    "Klip özellikleri",
    "Track ekle",
    "Track sil",
    "Track özellikleri",
    "İşaretçi ekle",
    "İşaretçiyi kaldır",
    "Aralığı kaldır",
    "Aralığı çıkar",
    "Boşlukları kapat",
    "Proje ayarları",
    "Yeniden adlandır",
    "İçe aktar",
    "Betik",
    "Düzenleme",
    "Ajan",
    "Okuma",
    "Dosya yazma",
];

/// `regina-cli` yürütülebilir dosyası (uygulamanın yanında).
pub(crate) fn cli_path() -> PathBuf {
    let name = if cfg!(windows) { "regina-cli.exe" } else { "regina-cli" };
    std::env::current_exe().map(|p| p.with_file_name(name)).unwrap_or_else(|_| PathBuf::from(name))
}

/// Claude Code'a eklemek için komut.
pub(crate) fn claude_code_command() -> String {
    format!("claude mcp add regina -- \"{}\" mcp", cli_path().display())
}

/// Masaüstü MCP istemcileri için yapılandırma parçası.
pub(crate) fn mcp_config_json() -> String {
    let v = serde_json::json!({
        "mcpServers": {"regina": {"command": cli_path(), "args": ["mcp"]}}
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn ago(at: Instant) -> String {
    let s = at.elapsed().as_secs();
    if s < 5 {
        tr("şimdi").to_string()
    } else if s < 60 {
        trf("{} sn önce", &[&s])
    } else if s < 3600 {
        trf("{} dk önce", &[&(s / 60)])
    } else {
        trf("{} sa önce", &[&(s / 3600)])
    }
}

/// Araç adının arayüz karşılığı.
pub(crate) fn tool_title(name: &str) -> String {
    let t = match name {
        "regina_status" => tr("Durum"),
        "regina_tools" => tr("Araç ara"),
        "project_info" => tr("Proje bilgisi"),
        "timeline_list" => tr("Zaman çizelgesini oku"),
        "clip_get" => tr("Klip ayrıntısı"),
        "media_list" => tr("Medya listesi"),
        "video_catalog" => tr("Efekt kataloğu"),
        "history_list" => tr("Geçmiş"),
        "render_frame" => tr("Kare çiz"),
        "video_apply" => tr("Düzenleme uygula"),
        "media_import" => tr("Medya içe aktar"),
        "history_undo" => tr("Geri al"),
        "history_redo" => tr("Yinele"),
        "playhead_set" => tr("Oynatma kafasını taşı"),
        "selection_set" => tr("Klip seç"),
        "project_new" => tr("Yeni proje"),
        "project_open" => tr("Proje aç"),
        "project_save" => tr("Projeyi kaydet"),
        "export_frame" => tr("Kareyi dışa aktar"),
        "export_video" => tr("Videoyu dışa aktar"),
        "script_run" => tr("Betik çalıştır"),
        "image_list" => tr("Görsel listesi"),
        "image_info" => tr("Görsel bilgisi"),
        "image_render" => tr("Görseli çiz"),
        "image_apply" => tr("Görseli düzenle"),
        "image_new" => tr("Yeni görsel"),
        "image_open" => tr("Görsel aç"),
        "image_save" => tr("Görseli kaydet"),
        "image_export" => tr("Görseli dışa aktar"),
        "image_export_slices" => tr("Dilimleri dışa aktar"),
        "image_batch" => tr("Toplu görsel işlemi"),
        "image_undo" => tr("Görselde geri al"),
        "image_redo" => tr("Görselde yinele"),
        "image_close" => tr("Görseli kapat"),
        "wave_list" => tr("Ses listesi"),
        "wave_info" => tr("Ses bilgisi"),
        "wave_analyze" => tr("Sesi ölç"),
        "wave_waveform_image" => tr("Dalga formunu çiz"),
        "wave_spectrogram_image" => tr("Spektrogramı çiz"),
        "wave_apply" => tr("Sesi düzenle"),
        "wave_new" => tr("Yeni ses"),
        "wave_open" => tr("Ses aç"),
        "wave_save" => tr("Sesi kaydet"),
        "wave_export" => tr("Sesi dışa aktar"),
        "wave_export_regions" => tr("Bölgeleri dışa aktar"),
        "wave_batch" => tr("Toplu ses işlemi"),
        "wave_undo" => tr("Seste geri al"),
        "wave_redo" => tr("Seste yinele"),
        "wave_close" => tr("Sesi kapat"),
        "daw_list" => tr("Oturum listesi"),
        "daw_info" => tr("Oturum bilgisi"),
        "daw_track" => tr("Kanal ayrıntısı"),
        "daw_analyze" => tr("Karışımı ölç"),
        "daw_mix_image" => tr("Karışımı çiz"),
        "daw_apply" => tr("Oturumu düzenle"),
        "daw_new" => tr("Yeni oturum"),
        "daw_open" => tr("Oturum aç"),
        "daw_save" => tr("Oturumu kaydet"),
        "daw_export" => tr("Karışımı dışa aktar"),
        "daw_notes" => tr("Klip notaları"),
        "daw_music_reference" => tr("Müzik başvurusu"),
        "daw_export_midi" => tr("MIDI dışa aktar"),
        "daw_undo" => tr("Oturumda geri al"),
        "daw_redo" => tr("Oturumda yinele"),
        "daw_close" => tr("Oturumu kapat"),
        _ => return name.to_string(),
    };
    t.to_string()
}

impl ReginaApp {
    /// Her karede: köprüyü ayara göre açar/kapatır ve gelen istekleri işler.
    pub(crate) fn poll_agent(&mut self, ctx: &egui::Context) {
        let want = self.prefs.agent_access != AgentAccess::Off && !cfg!(test);
        if want && self.agent.server.is_none() && self.agent.start_error.is_none() {
            let c = ctx.clone();
            match BridgeServer::start(Arc::new(move || c.request_repaint()), true) {
                Ok(s) => {
                    tracing::info!("ajan köprüsü 127.0.0.1:{}", s.port);
                    self.agent.server = Some(s);
                }
                Err(e) => self.agent.start_error = Some(e.to_string()),
            }
        } else if !want && self.agent.server.is_some() {
            self.agent.server = None;
            // Uygulama içi Asistanın istekleri köprüye bağlı değildir
            let assistant = crate::assistant_ui::CLIENT;
            let mut waiting: Vec<BridgeRequest> = Vec::new();
            if self.agent.pending.as_ref().is_some_and(|p| p.client != assistant) {
                waiting.extend(self.agent.pending.take());
            }
            let (theirs, mine): (Vec<_>, Vec<_>) =
                self.agent.queue.drain(..).partition(|r| r.client != assistant);
            self.agent.queue.extend(mine);
            waiting.extend(theirs);
            for r in waiting {
                r.respond(ToolOutput::error("Regina'da ajan erişimi kapatıldı."));
            }
        }
        if let Some(s) = &self.agent.server {
            let reqs = s.poll();
            self.agent.queue.extend(reqs);
        }
        self.process_agent_queue();
    }

    fn agent_decision(&self, client: &str, class: ToolClass) -> Decision {
        // Uygulama içi Asistan: okuma serbest, gerisi onaylı (MCP erişim kipinden bağımsız)
        if client == crate::assistant_ui::CLIENT {
            return match class {
                ToolClass::Read => Decision::Allow,
                c if self.assistant.allowed.contains(&c) => Decision::Allow,
                _ => Decision::Ask,
            };
        }
        match (self.prefs.agent_access, class) {
            (AgentAccess::Off, _) => Decision::Deny("Regina'da ajan erişimi kapalı."),
            (_, ToolClass::Read) => Decision::Allow,
            (AgentAccess::ReadOnly, _) => Decision::Deny(
                "Regina'da ajan erişimi salt okunur; düzenleme izni yok. Kullanıcı bunu Ayarlar → \
                 Yapay zeka ajanları bölümünden değiştirebilir.",
            ),
            (AgentAccess::Ask, c) if self.agent.allowed.contains(&c) => Decision::Allow,
            (AgentAccess::Ask, _) => Decision::Ask,
            (AgentAccess::Full, _) => Decision::Allow,
        }
    }

    pub(crate) fn process_agent_queue(&mut self) {
        while self.agent.pending.is_none() {
            let Some(req) = self.agent.queue.pop_front() else { break };
            self.agent.last_activity = Some(Instant::now());
            let Some(def) = tools::find(&req.tool) else {
                let msg = format!("bilinmeyen araç: {}", req.tool);
                self.log_agent(&req, ToolClass::Read, EventStatus::Failed, msg.clone());
                req.respond(ToolOutput::error(msg));
                continue;
            };
            match self.agent_decision(&req.client, def.class) {
                Decision::Allow => self.run_agent_request(req),
                Decision::Deny(msg) => {
                    self.log_agent(&req, def.class, EventStatus::Denied, tr_str(msg));
                    req.respond(ToolOutput::error(msg));
                }
                Decision::Ask => self.agent.pending = Some(req),
            }
        }
    }

    pub(crate) fn run_agent_request(&mut self, req: BridgeRequest) {
        let class = tools::find(&req.tool).map(|d| d.class).unwrap_or(ToolClass::Read);
        let out = {
            let mut s = AppSession { app: self };
            tools::call(&mut s, &req.tool, &req.args)
        }
        .unwrap_or_else(|| ToolOutput::error(format!("bilinmeyen araç: {}", req.tool)));
        let status = if out.is_error { EventStatus::Failed } else { EventStatus::Done };
        self.log_agent(&req, class, status, out.summary());
        req.respond(out);
    }

    pub(crate) fn resolve_agent_pending(&mut self, choice: Approval) {
        let Some(req) = self.agent.pending.take() else { return };
        match choice {
            Approval::Once => self.run_agent_request(req),
            Approval::Session => {
                if let Some(d) = tools::find(&req.tool) {
                    if req.client == crate::assistant_ui::CLIENT {
                        self.assistant.allowed.insert(d.class);
                    } else {
                        self.agent.allowed.insert(d.class);
                    }
                }
                self.run_agent_request(req);
            }
            Approval::Deny => {
                let class = tools::find(&req.tool).map(|d| d.class).unwrap_or(ToolClass::Read);
                self.log_agent(&req, class, EventStatus::Denied, tr("Reddedildi").to_string());
                req.respond(ToolOutput::error("Kullanıcı bu işlemi reddetti."));
            }
        }
        self.process_agent_queue();
    }

    fn log_agent(
        &mut self,
        req: &BridgeRequest,
        class: ToolClass,
        status: EventStatus,
        summary: String,
    ) {
        self.agent.log.push_front(AgentEvent {
            at: Instant::now(),
            client: req.client.clone(),
            tool: req.tool.clone(),
            class,
            status,
            summary,
        });
        self.agent.log.truncate(LOG_MAX);
    }

    pub(crate) fn open_agent_panel(&mut self) {
        if let Some(d) = self.dock.as_mut() {
            crate::dock::focus_tab(d, crate::dock::Tab::Agent);
        }
    }

    /// Bağlantı durumu metni.
    pub(crate) fn agent_status_text(&self) -> String {
        if let Some(e) = &self.agent.start_error {
            return format!("{}: {e}", tr("Köprü açılamadı"));
        }
        match &self.agent.server {
            Some(s) => format!("{} · 127.0.0.1:{}", tr("Köprü açık"), s.port),
            None => tr("Ajan erişimi kapalı").to_string(),
        }
    }

    /// Erişim kipi seçici.
    pub(crate) fn agent_access_combo(&mut self, ui: &mut Ui) {
        let mut a = self.prefs.agent_access;
        egui::ComboBox::from_id_salt("agent-access").selected_text(a.label()).width(200.0).show_ui(
            ui,
            |ui| {
                for v in AgentAccess::ALL {
                    ui.selectable_value(&mut a, v, v.label()).on_hover_text(v.help());
                }
            },
        );
        if a != self.prefs.agent_access {
            self.prefs.agent_access = a;
            self.agent.allowed.clear();
            self.agent.start_error = None;
            self.prefs.save();
        }
    }

    /// İstemci bağlama yönergeleri (panel ve ayarlar ortak).
    pub(crate) fn agent_connect_ui(&mut self, ui: &mut Ui) {
        ui.add(
            egui::Label::new(
                RichText::new(tr(
                    "Claude Code ve diğer MCP istemcileri Regina'ya regina-cli üzerinden bağlanır. Uygulama açıksa ajan bu pencerede çalışır; kapalıysa proje dosyası üzerinde çalışır.",
                ))
                .size(theme::SIZE_SMALL)
                .color(theme::text_dim()),
            )
            .wrap(),
        );
        ui.add_space(theme::SPACE_2);
        let cmd = claude_code_command();
        ui.horizontal(|ui| {
            if ui
                .button(icons::label(icons::COPY, tr("Claude Code komutunu kopyala")))
                .on_hover_text(cmd.clone())
                .clicked()
            {
                ui.ctx().copy_text(cmd.clone());
                self.toasts.info(tr("Kopyalandı"));
            }
            if ui
                .button(icons::label(icons::COPY, tr("MCP yapılandırması")))
                .on_hover_text(tr("Claude Desktop ve benzeri istemciler için JSON yapılandırması"))
                .clicked()
            {
                ui.ctx().copy_text(mcp_config_json());
                self.toasts.info(tr("Kopyalandı"));
            }
        });
    }

    /// "Ajan etkinliği" paneli.
    pub(crate) fn agent_panel_ui(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let live = self.agent.server.is_some();
            ui.horizontal(|ui| {
                let (icon, col) = if live {
                    (icons::PLUGS_CONNECTED, theme::success())
                } else if self.agent.start_error.is_some() {
                    (icons::WARNING, theme::warning())
                } else {
                    (icons::PLUGS, theme::text_dim())
                };
                ui.label(RichText::new(icon).color(col));
                ui.label(RichText::new(self.agent_status_text()).size(theme::SIZE_SMALL));
            });
            ui.add_space(theme::SPACE_3);
            crate::widgets::row(ui, tr("Erişim"), |ui| self.agent_access_combo(ui));
            ui.add(
                egui::Label::new(
                    RichText::new(self.prefs.agent_access.help())
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_dim()),
                )
                .wrap(),
            );
            if !self.agent.allowed.is_empty() {
                ui.horizontal(|ui| {
                    let mut names: Vec<&str> = self.agent.allowed.iter().map(|c| tr(c.label())).collect();
                    names.sort();
                    ui.label(
                        RichText::new(format!("{}: {}", tr("Bu oturumda izinli"), names.join(", ")))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                    if ui.small_button(tr("Sıfırla")).clicked() {
                        self.agent.allowed.clear();
                    }
                });
            }
            if self.agent.pending.is_some() {
                ui.add_space(theme::SPACE_2);
                ui.label(
                    RichText::new(icons::label(icons::WARNING, tr("Bir ajan onayınızı bekliyor")))
                        .color(theme::warning()),
                );
            }
            ui.add_space(theme::SPACE_4);
            egui::CollapsingHeader::new(tr("Yapay zeka aracını bağla"))
                .id_salt("agent-connect")
                .default_open(self.agent.log.is_empty())
                .show(ui, |ui| self.agent_connect_ui(ui));
            ui.add_space(theme::SPACE_3);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Etkinlik")).family(theme::semibold()));
                if !self.agent.log.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(tr("Temizle")).clicked() {
                            self.agent.log.clear();
                        }
                    });
                }
            });
            ui.add_space(theme::SPACE_2);
            if self.agent.log.is_empty() {
                crate::widgets::empty_state(
                    ui,
                    icons::AGENT,
                    tr("Henüz ajan etkinliği yok"),
                    tr("Bağlanan yapay zeka araçlarının çağrıları burada görünür. Ajanın her düzenlemesi geri alınabilir."),
                );
                return;
            }
            for e in &self.agent.log {
                let (icon, col) = match e.status {
                    EventStatus::Done => (icons::CHECK, theme::success()),
                    EventStatus::Failed => (icons::X_CIRCLE, theme::danger()),
                    EventStatus::Denied => (icons::LOCK, theme::warning()),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon).color(col));
                    ui.label(RichText::new(tool_title(&e.tool)).family(theme::semibold()));
                    ui.label(
                        RichText::new(format!("{} · {}", e.client, ago(e.at)))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    );
                });
                if !e.summary.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&e.summary).size(theme::SIZE_SMALL).color(theme::text_dim()),
                        )
                        .truncate(),
                    )
                    .on_hover_text(format!("{} · {}", tr(e.class.label()), e.summary));
                }
                ui.add_space(theme::SPACE_1);
            }
        });
    }

    /// Onay isteği: panelin açık olup olmamasından bağımsız, sağ üstte kart.
    pub(crate) fn agent_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(req) = &self.agent.pending else { return };
        // Asistanın isteği açık panelde satır içi onaylanır
        if req.client == crate::assistant_ui::CLIENT && self.assistant.open {
            return;
        }
        let def = tools::find(&req.tool);
        let title = tool_title(&req.tool);
        let class = def.map(|d| tr(d.class.label())).unwrap_or("");
        let mut args = serde_json::to_string_pretty(&req.args).unwrap_or_default();
        if args.lines().count() > 12 {
            args = args.lines().take(12).collect::<Vec<_>>().join("\n") + "\n…";
        }
        let client = req.client.clone();
        let mut choice = None;
        egui::Area::new(egui::Id::unique("agent-approval"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, theme::metrics().toolbar_h + 8.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(theme::SPACE_5).show(ui, |ui| {
                    ui.set_max_width(360.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icons::AGENT).color(theme::accent()).size(18.0));
                        ui.label(
                            RichText::new(trf("{} izin istiyor", &[&client]))
                                .family(theme::semibold()),
                        );
                    });
                    ui.add_space(theme::SPACE_2);
                    ui.label(format!("{title} · {class}"));
                    ui.add_space(theme::SPACE_2);
                    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        ui.label(RichText::new(&args).monospace().size(theme::SIZE_SMALL));
                    });
                    ui.add_space(theme::SPACE_3);
                    ui.horizontal(|ui| {
                        if crate::widgets::primary_button(ui, tr("İzin ver")).clicked() {
                            choice = Some(Approval::Once);
                        }
                        if ui
                            .button(tr("Bu oturumda izin ver"))
                            .on_hover_text(tr("Bu türdeki istekler uygulama kapanana dek sorulmaz"))
                            .clicked()
                        {
                            choice = Some(Approval::Session);
                        }
                        if ui.button(tr("Reddet")).clicked() {
                            choice = Some(Approval::Deny);
                        }
                    });
                });
            });
        if let Some(c) = choice {
            self.resolve_agent_pending(c);
        }
    }
}

/// Açık uygulamadaki belge, araçlar için oturum olarak.
pub(crate) struct AppSession<'a> {
    pub app: &'a mut ReginaApp,
}

impl VideoSession for AppSession<'_> {
    fn mode(&self) -> &'static str {
        "live"
    }

    fn workspace(&self) -> &'static str {
        if self.app.img.is_active() {
            "image"
        } else if self.app.wave.is_active() {
            "audio"
        } else if self.app.daw.is_active() {
            "music"
        } else {
            "video"
        }
    }

    fn images(&mut self) -> Option<&mut dyn ImageSession> {
        Some(self)
    }

    fn waves(&mut self) -> Option<&mut dyn WaveSession> {
        Some(self)
    }

    fn sessions(&mut self) -> Option<&mut dyn SeqSession> {
        Some(self)
    }

    fn project(&self) -> &Project {
        &self.app.ed.project
    }

    fn revision(&self) -> u64 {
        self.app.ed.history.revision()
    }

    fn path(&self) -> Option<PathBuf> {
        self.app.ed.path.clone()
    }

    fn is_dirty(&self) -> bool {
        self.app.ed.is_dirty()
    }

    fn commit(&mut self, label: &str, project: Project) {
        let l = format!("{}: {}", tr("Ajan"), tr_str(label));
        self.app.ed.replace_project(&l, project);
    }

    fn undo(&mut self) -> Option<String> {
        self.app.ed.undo()
    }

    fn redo(&mut self) -> Option<String> {
        self.app.ed.redo()
    }

    fn undo_labels(&self) -> Vec<String> {
        self.app.ed.history.undo_labels().map(str::to_string).collect()
    }

    fn redo_label(&self) -> Option<String> {
        self.app.ed.history.redo_label().map(str::to_string)
    }

    fn playhead(&self) -> Time {
        self.app.ed.playhead
    }

    fn set_playhead(&mut self, t: Time) {
        self.app.seek(t, false);
    }

    fn selection(&self) -> Vec<ClipId> {
        self.app.ed.selection.clone()
    }

    fn set_selection(&mut self, ids: Vec<ClipId>) {
        self.app.ed.selection = ids;
        self.app.ed.selected_transition = None;
    }

    fn save(&mut self, path: Option<PathBuf>) -> Result<PathBuf, String> {
        self.app.save_project_to(path)
    }

    fn open(&mut self, path: PathBuf) -> Result<(), String> {
        if self.app.ed.is_dirty() {
            return Err(
                "açık projede kaydedilmemiş değişiklikler var; önce project_save çağırın ya da kullanıcıdan isteyin"
                    .into(),
            );
        }
        self.app.open_project(&path);
        if self.app.ed.path.as_deref() == Some(path.as_path()) {
            Ok(())
        } else {
            Err(format!("proje açılamadı: {}", path.display()))
        }
    }

    fn new_project(&mut self, project: Project) -> Result<(), String> {
        if self.app.ed.is_dirty() {
            return Err(
                "açık projede kaydedilmemiş değişiklikler var; önce project_save çağırın ya da kullanıcıdan isteyin"
                    .into(),
            );
        }
        self.app.reset_session(Editor::new(project, None));
        Ok(())
    }

    fn asset_added(&mut self, asset: &MediaAsset) {
        self.app.store.ensure(asset);
    }

    fn asset_changed(&mut self, asset: &MediaAsset) {
        self.app.refresh_linked_asset(asset.id);
        self.app.store.ensure(asset);
    }

    fn render_frame(&mut self, t: Time, max_width: u32) -> Result<Vec<u8>, String> {
        let app = &mut *self.app;
        let (dev, queue) = app.gpu.clone().ok_or("GPU yok")?;
        let scale = (max_width as f32 / app.ed.project.settings.width.max(1) as f32).min(1.0);
        let renderer =
            app.agent.renderer.get_or_insert_with(|| regina_render::Renderer::new(dev, queue));
        let desc = build_frame(
            &app.ed.project,
            t,
            &EvalOptions { scale, playing: false, motion_blur: true, placeholders: false },
            &mut app.agent.provider,
        );
        renderer.render(&desc);
        let rgba = renderer.read_output().ok_or("GPU çıktısı okunamadı")?;
        regina_agent::headless::encode_png(desc.width, desc.height, rgba)
    }

    fn export(&mut self, settings: ExportSettings, range: (Time, Time)) -> Result<String, String> {
        if self.app.export_job.is_some() {
            return Err("başka bir dışa aktarma sürüyor".into());
        }
        let path = settings.path.clone();
        let project = self.app.ed.project.clone();
        self.app.start_export_project(project, settings, range);
        if self.app.export_job.is_none() {
            return Err("dışa aktarma başlatılamadı (GPU yok)".into());
        }
        self.app.export_background = true;
        Ok(format!(
            "Dışa aktarma uygulamada arka planda başladı: {} (ilerleme İş merkezinde)",
            path.display()
        ))
    }
}

/// Açık görsel sekmeleri, görsel araçları için.
impl ImageSession for AppSession<'_> {
    fn list(&self) -> Vec<ImageInfo> {
        let ws = &self.app.img;
        ws.tabs
            .iter()
            .enumerate()
            .map(|(i, t)| ImageInfo {
                id: t.uid,
                name: t.doc.name.clone(),
                path: t.path.clone(),
                active: ws.active == Some(i),
                dirty: t.is_dirty(),
                revision: t.history.revision(),
            })
            .collect()
    }

    fn doc(&self, id: u64) -> Option<&regina_image::ImageDoc> {
        let ws = &self.app.img;
        ws.by_uid(id).map(|i| &ws.tabs[i].doc)
    }

    fn commit(&mut self, id: u64, label: &str, doc: regina_image::ImageDoc) {
        let l = format!("{}: {}", tr("Ajan"), tr_str(label));
        if let Some(i) = self.app.img.by_uid(id) {
            self.app.img.tabs[i].replace(&l, doc);
        }
    }

    fn undo(&mut self, id: u64) -> Option<String> {
        let i = self.app.img.by_uid(id)?;
        self.app.img.tabs[i].undo()
    }

    fn redo(&mut self, id: u64) -> Option<String> {
        let i = self.app.img.by_uid(id)?;
        self.app.img.tabs[i].redo()
    }

    fn history(&self, id: u64) -> (Vec<String>, Vec<String>) {
        let ws = &self.app.img;
        ws.by_uid(id).map(|i| history_labels(&ws.tabs[i].history)).unwrap_or_default()
    }

    fn create(&mut self, doc: regina_image::ImageDoc) -> u64 {
        self.app.dialogs.start_screen = false;
        let i = self.app.img.open_doc(doc, None);
        self.app.img.tabs[i].uid
    }

    fn open(&mut self, path: &Path) -> Result<u64, String> {
        if let Some(i) = self.app.img.find_path(path) {
            self.app.img.active = Some(i);
            return Ok(self.app.img.tabs[i].uid);
        }
        let doc = regina_image::file::open(path)?;
        let i = self.app.img.open_doc(doc, Some(path.to_path_buf()));
        self.app.dialogs.start_screen = false;
        self.app.prefs.add_recent_image(path);
        Ok(self.app.img.tabs[i].uid)
    }

    fn save(&mut self, id: u64, path: Option<PathBuf>) -> Result<PathBuf, String> {
        let quality = self.app.prefs.image_jpeg_quality;
        let i = self.app.img.by_uid(id).ok_or("görsel yok")?;
        let t = &mut self.app.img.tabs[i];
        let target = path
            .or_else(|| t.path.clone())
            .ok_or("kayıt yolu yok: path verin (.rimage katmanları korur)")?;
        if let Some(d) = target.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        regina_image::file::save(&t.doc, &target, quality)?;
        t.path = Some(target.clone());
        t.history.mark_saved();
        let linked = t.linked_asset;
        self.app.prefs.add_recent_image(&target);
        if let Some(a) = linked {
            self.app.refresh_linked_asset(a);
        }
        Ok(target)
    }

    fn close(&mut self, id: u64, _discard: bool) -> Result<(), String> {
        let i = self.app.img.by_uid(id).ok_or("görsel yok")?;
        // Kullanıcının kaydedilmemiş işi ajan tarafından atılmaz.
        if self.app.img.tabs[i].is_dirty() {
            return Err(
                "görselde kaydedilmemiş değişiklikler var; önce image_save çağırın ya da kullanıcıdan isteyin"
                    .into(),
            );
        }
        self.app.img.close(i);
        Ok(())
    }
}

/// Açık ses sekmeleri, ses araçları için.
impl WaveSession for AppSession<'_> {
    fn list(&self) -> Vec<WaveInfo> {
        let ws = &self.app.wave;
        ws.tabs
            .iter()
            .enumerate()
            .map(|(i, t)| WaveInfo {
                id: t.uid,
                name: t.doc.name.clone(),
                path: t.path.clone(),
                active: ws.active == Some(i),
                dirty: t.is_dirty(),
                revision: t.history.revision(),
            })
            .collect()
    }

    fn doc(&self, id: u64) -> Option<&regina_wave::WaveDoc> {
        let ws = &self.app.wave;
        ws.by_uid(id).map(|i| &ws.tabs[i].doc)
    }

    fn commit(&mut self, id: u64, label: &str, doc: regina_wave::WaveDoc) {
        let l = format!("{}: {}", tr("Ajan"), tr_str(label));
        if let Some(i) = self.app.wave.by_uid(id) {
            if self.app.wave.player.tab == Some(id) {
                self.app.wave.player.stop();
            }
            self.app.wave.tabs[i].replace(&l, doc);
        }
    }

    fn undo(&mut self, id: u64) -> Option<String> {
        let i = self.app.wave.by_uid(id)?;
        self.app.wave.tabs[i].undo()
    }

    fn redo(&mut self, id: u64) -> Option<String> {
        let i = self.app.wave.by_uid(id)?;
        self.app.wave.tabs[i].redo()
    }

    fn history(&self, id: u64) -> (Vec<String>, Vec<String>) {
        let ws = &self.app.wave;
        ws.by_uid(id)
            .map(|i| regina_agent::wave_tools::history_labels(&ws.tabs[i].history))
            .unwrap_or_default()
    }

    fn create(&mut self, doc: regina_wave::WaveDoc) -> u64 {
        self.app.dialogs.start_screen = false;
        let i = self.app.wave.open_doc(doc, None);
        self.app.activate_wave(Some(i));
        self.app.wave.tabs[i].uid
    }

    fn open(&mut self, path: &Path) -> Result<u64, String> {
        if let Some(i) = self.app.wave.find_path(path) {
            self.app.activate_wave(Some(i));
            return Ok(self.app.wave.tabs[i].uid);
        }
        let doc = regina_wave::file::open(path).map_err(|e| e.to_string())?;
        let i = self.app.wave.open_doc(doc, Some(path.to_path_buf()));
        self.app.activate_wave(Some(i));
        self.app.prefs.add_recent_audio(path);
        Ok(self.app.wave.tabs[i].uid)
    }

    fn save(
        &mut self,
        id: u64,
        path: Option<PathBuf>,
        opts: Option<regina_wave::file::SaveOptions>,
    ) -> Result<PathBuf, String> {
        let bitrate = self.app.prefs.audio_bitrate;
        let i = self.app.wave.by_uid(id).ok_or("ses belgesi yok")?;
        let t = &mut self.app.wave.tabs[i];
        let target = path
            .or_else(|| t.path.clone())
            .ok_or("kayıt yolu yok: path verin (.raudio işaretçileri ve rafı korur)")?;
        let opts = match opts {
            Some(o) => o,
            None => regina_wave::file::SaveOptions::for_path(&target)
                .map(|mut o| {
                    o.bitrate = bitrate;
                    o
                })
                .ok_or("bilinmeyen ses biçimi")?,
        };
        if let Some(d) = target.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        regina_wave::file::save(&t.doc, &target, opts).map_err(|e| e.to_string())?;
        // Yalnız belge biçimi (ya da kayıpsız tam kopya) sekmenin yolu olur
        let doc_like = opts.format == regina_wave::file::AudioFormat::Raudio
            || (!opts.format.lossy() && t.doc.markers.is_empty() && !t.doc.has_rack());
        if doc_like {
            t.path = Some(target.clone());
            t.history.mark_saved();
        }
        let linked = t.linked_asset;
        self.app.prefs.add_recent_audio(&target);
        if let Some(a) = linked {
            self.app.refresh_linked_audio(a, &target);
        }
        Ok(target)
    }

    fn close(&mut self, id: u64, _discard: bool) -> Result<(), String> {
        let i = self.app.wave.by_uid(id).ok_or("ses belgesi yok")?;
        // Kullanıcının kaydedilmemiş işi ajan tarafından atılmaz.
        if self.app.wave.tabs[i].is_dirty() {
            return Err(
                "seste kaydedilmemiş değişiklikler var; önce wave_save çağırın ya da kullanıcıdan isteyin"
                    .into(),
            );
        }
        self.app.wave.close(i);
        Ok(())
    }

    fn selection(&self, id: u64) -> Option<(f64, f64)> {
        let ws = &self.app.wave;
        ws.by_uid(id).and_then(|i| ws.tabs[i].sel_secs())
    }
}

/// Açık DAW oturumları, DAW araçları için.
impl SeqSession for AppSession<'_> {
    fn list(&self) -> Vec<SeqInfo> {
        let d = &self.app.daw;
        d.tabs
            .iter()
            .enumerate()
            .map(|(i, t)| SeqInfo {
                id: t.uid,
                name: t.session.name.clone(),
                path: t.path.clone(),
                active: d.active == Some(i),
                dirty: t.is_dirty(),
                revision: t.history.revision(),
            })
            .collect()
    }

    fn session(&self, id: u64) -> Option<&regina_seq::Session> {
        let d = &self.app.daw;
        d.by_uid(id).map(|i| &d.tabs[i].session)
    }

    fn commit(&mut self, id: u64, label: &str, s: regina_seq::Session) {
        let l = format!("{}: {}", tr("Ajan"), tr_str(label));
        if let Some(i) = self.app.daw.by_uid(id) {
            let t = &mut self.app.daw.tabs[i];
            let before = std::mem::replace(&mut t.session, s);
            t.history.record(before, &l);
            t.history.seal();
            t.touch();
        }
    }

    fn undo(&mut self, id: u64) -> Option<String> {
        let i = self.app.daw.by_uid(id)?;
        self.app.daw.tabs[i].undo()
    }

    fn redo(&mut self, id: u64) -> Option<String> {
        let i = self.app.daw.by_uid(id)?;
        self.app.daw.tabs[i].redo()
    }

    fn history(&self, id: u64) -> (Vec<String>, Vec<String>) {
        let d = &self.app.daw;
        d.by_uid(id)
            .map(|i| regina_agent::daw_tools::history_labels(&d.tabs[i].history))
            .unwrap_or_default()
    }

    fn create(&mut self, s: regina_seq::Session) -> u64 {
        self.app.dialogs.start_screen = false;
        let i = self.app.daw.open_session(s, None);
        self.app.activate_daw(Some(i));
        self.app.daw.tabs[i].uid
    }

    fn open(&mut self, path: &Path) -> Result<u64, String> {
        if let Some(i) = self.app.daw.find_path(path) {
            self.app.activate_daw(Some(i));
            return Ok(self.app.daw.tabs[i].uid);
        }
        let s = regina_seq::file::open(path)?;
        let i = self.app.daw.open_session(s, Some(path.to_path_buf()));
        self.app.activate_daw(Some(i));
        self.app.prefs.add_recent_audio(path);
        Ok(self.app.daw.tabs[i].uid)
    }

    fn save(&mut self, id: u64, path: Option<PathBuf>) -> Result<PathBuf, String> {
        let i = self.app.daw.by_uid(id).ok_or("oturum yok")?;
        let t = &mut self.app.daw.tabs[i];
        let target =
            path.or_else(|| t.path.clone()).ok_or("kayıt yolu yok: path verin (.raudio)")?;
        let target = regina_agent::daw_tools::session_path(target)?;
        regina_seq::file::save(&t.session, &target)?;
        t.path = Some(target.clone());
        t.history.mark_saved();
        self.app.prefs.add_recent_audio(&target);
        Ok(target)
    }

    fn close(&mut self, id: u64, _discard: bool) -> Result<(), String> {
        let i = self.app.daw.by_uid(id).ok_or("oturum yok")?;
        // Kullanıcının kaydedilmemiş işi ajan tarafından atılmaz.
        if self.app.daw.tabs[i].is_dirty() {
            return Err(
                "oturumda kaydedilmemiş değişiklikler var; önce daw_save çağırın ya da kullanıcıdan isteyin"
                    .into(),
            );
        }
        self.app.daw.close(i);
        Ok(())
    }

    fn view(&self, id: u64) -> Option<SeqView> {
        let d = &self.app.daw;
        let t = &d.tabs[d.by_uid(id)?];
        let s = &t.session;
        let engine = d.engine_for(id);
        let playing = engine.is_some_and(|a| a.handle.is_playing());
        let pos = match engine {
            Some(a) if playing => a.handle.position(),
            _ => t.cursor,
        };
        Some(SeqView {
            position: s.secs(pos),
            playing,
            recording: d.recording.as_ref().is_some_and(|r| r.tab == id),
            time_selection: t.time_sel.map(|(a, b)| (s.secs(a), s.secs(b))),
            clips: t.sel_clips.iter().map(|c| c.short()).collect(),
            track: t.sel_track.and_then(|id| s.track(id)).map(|t| t.name.clone()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_labels_have_english() {
        crate::i18n::set_language(crate::i18n::Language::English);
        for l in KNOWN_LABELS {
            assert_ne!(tr_str(l), l, "İngilizcesi eksik: {l}");
        }
        for t in tools::catalog() {
            assert_ne!(tool_title(t.name), t.name, "arayüz adı eksik: {}", t.name);
        }
        // Görsel düzenleyici: komut, karışım, degrade, ayar, filtre ve katman türü adları
        use regina_raster::adjust::Adjustment as A;
        use regina_raster::filter::Filter as F;
        let adjustments = [
            A::BrightnessContrast { brightness: 0.0, contrast: 0.0 },
            A::Levels { in_black: 0, in_white: 255, gamma: 1.0, out_black: 0, out_white: 255 },
            A::Curves { points: vec![] },
            A::HueSaturation { hue: 0.0, saturation: 0.0, lightness: 0.0 },
            A::ColorBalance { shadows: [0.0; 3], midtones: [0.0; 3], highlights: [0.0; 3] },
            A::Exposure { exposure: 0.0, offset: 0.0, gamma: 1.0 },
            A::Vibrance { vibrance: 0.0, saturation: 0.0 },
            A::BlackWhite,
            A::Invert,
            A::Posterize { levels: 4 },
            A::Threshold { level: 128 },
        ];
        let filters = [
            F::GaussianBlur { radius: 1.0 },
            F::UnsharpMask { amount: 1.0, radius: 1.0, threshold: 0 },
            F::AddNoise { amount: 0.1, monochrome: false, seed: 1 },
            F::Pixelate { cell: 4 },
        ];
        let kinds = [
            regina_image::LayerKind::Pixel(regina_image::Image::new(1, 1)),
            regina_image::LayerKind::Fill(regina_image::Fill::Solid { color: [0; 4] }),
            regina_image::LayerKind::Group(vec![]),
            regina_image::LayerKind::Vector(Box::default()),
            regina_image::LayerKind::Adjustment(A::Invert),
        ];
        let image_labels = regina_image::command::LABELS
            .iter()
            .copied()
            .chain(["Düzenle", "Metin"])
            .chain(regina_raster::BlendMode::ALL.iter().map(|b| b.label()))
            .chain(regina_raster::fill::GradientKind::ALL.iter().map(|g| g.label()))
            .chain(adjustments.iter().map(|a| a.label()))
            .chain(filters.iter().map(|f| f.label()))
            .chain(kinds.iter().map(|k| k.label()))
            .chain(regina_image::vector::command::LABELS.iter().copied())
            .chain(regina_image::vector::boolean::BoolOp::ALL.iter().map(|b| b.label()))
            .chain(regina_image::vector::command::Align::ALL.iter().map(|a| a.label()))
            .chain(["Dikdörtgen", "Elips", "Çokgen", "Yıldız", "Çizgi", "Yol"])
            .filter(|l| *l != "Normal");
        for l in image_labels {
            assert_ne!(tr_str(l), l, "İngilizcesi eksik: {l}");
        }
        // Ses düzenleyici: komut, eğri, biçim, kanal, parametre ve geçmiş adları
        let wave_labels = regina_wave::command::LABELS
            .iter()
            .copied()
            .chain(["Yapıştır", "Kayıt", "Podcast temizliği", "Sessizlikleri işaretle"])
            .chain(regina_wave::ops::Curve::ALL.iter().map(|c| c.label()))
            .chain(regina_wave::file::AudioFormat::ALL.iter().map(|f| f.label()))
            .chain(["Sol", "Sağ"])
            .chain(crate::wave_ws::dialogs::runtime_labels())
            .filter(|l| !["MP3", "Tempo", "AAC (.m4a)", "Opus (.ogg)"].contains(l));
        for l in wave_labels {
            assert_ne!(tr_str(l), l, "İngilizcesi eksik: {l}");
        }
        // DAW: komut, geçmiş, kanal türü, otomasyon kipi ve solma eğrisi adları
        use regina_seq::model::{AutoMode, FadeShape};
        let daw_labels = regina_seq::command::LABELS
            .iter()
            .copied()
            .chain(["Klibi kırp", "Solma", "Yapıştır", "Ses seviyesi", "Gönderim ayarı"])
            .chain(
                [
                    regina_seq::TrackKind::Audio,
                    regina_seq::TrackKind::Instrument,
                    regina_seq::TrackKind::Folder,
                ]
                .map(|k| k.label()),
            )
            .chain(AutoMode::ALL.map(|m| m.label()))
            .chain([FadeShape::Linear, FadeShape::EqualPower, FadeShape::Smooth].map(|f| f.label()))
            .chain(crate::daw_ws::dialogs::EXPORT_FORMATS.map(|f| f.1))
            .filter(|l| {
                !["Tempo", "Punch", "MP3", "AAC (.m4a)", "Opus (.ogg)", "Quantize", "CC"]
                    .contains(l)
            });
        for l in daw_labels {
            assert_ne!(tr_str(l), l, "İngilizcesi eksik: {l}");
        }
        crate::i18n::set_language(crate::i18n::Language::Turkish);
    }
}
