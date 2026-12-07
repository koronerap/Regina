//! Sol panel: medya kütüphanesi ve hazır öğeler.

use crate::app::ReginaApp;
use crate::i18n::tr;
use crate::icons;
use crate::panels::timeline::DragPayload;
use crate::theme;
use crate::widgets::icon_button;
use egui::{Align2, Color32, FontId, RichText, Sense, Ui, pos2, vec2};
use regina_core::time::format_clock;
use regina_core::*;

#[derive(Copy, Clone, PartialEq, Eq, Default)]
pub enum LibraryTab {
    #[default]
    Media,
    Audio,
    Text,
    Transitions,
    Effects,
    Shapes,
}

pub struct LibraryState {
    pub tab: LibraryTab,
    pub search: String,
    /// Liste (meta veri sütunlu) görünümü.
    pub list_view: bool,
    /// Geçerli klasör yolu ("" = kök).
    pub bin: String,
    /// Seçili varlıklar (multicam, toplu taşıma).
    pub selected: Vec<AssetId>,
    pub sort: SortColumn,
    pub sort_desc: bool,
    pub new_bin: Option<String>,
    /// Izgara küçük resim genişliği (px).
    pub tile_w: f32,
    /// Yalnızca kullanılmayan medyayı göster.
    pub unused_only: bool,
    /// Efekt / geçiş sekmelerinde arama.
    pub fx_search: String,
}

impl Default for LibraryState {
    fn default() -> Self {
        LibraryState {
            tab: LibraryTab::default(),
            search: String::new(),
            list_view: false,
            bin: String::new(),
            selected: Vec::new(),
            sort: SortColumn::default(),
            sort_desc: false,
            new_bin: None,
            tile_w: 128.0,
            unused_only: false,
            fx_search: String::new(),
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Default, Debug)]
pub enum SortColumn {
    #[default]
    Name,
    Kind,
    Duration,
    Resolution,
    Rating,
}

/// `parent` klasörünün doğrudan alt klasörleri.
pub fn child_bins(bins: &[String], parent: &str) -> Vec<String> {
    let mut out: Vec<String> = bins
        .iter()
        .filter(|b| match parent {
            "" => !b.contains('/'),
            p => b
                .strip_prefix(p)
                .and_then(|r| r.strip_prefix('/'))
                .is_some_and(|r| !r.is_empty() && !r.contains('/')),
        })
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Arama sorgusu: `#etiket` belirteçleri etiket eşleşmesi ister, diğerleri ad/not/etikette aranır.
pub fn matches_query(name: &str, meta: &AssetMeta, query: &str) -> bool {
    query.split_whitespace().all(|tok| {
        let tok = tok.to_lowercase();
        if let Some(tag) = tok.strip_prefix('#') {
            meta.tags.iter().any(|t| t.to_lowercase() == tag)
        } else {
            name.to_lowercase().contains(&tok)
                || meta.notes.to_lowercase().contains(&tok)
                || meta.tags.iter().any(|t| t.to_lowercase().contains(&tok))
        }
    })
}

fn last_segment(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Hazır metin stilleri.
pub fn text_presets() -> Vec<(&'static str, TextData, Option<AnimationKind>)> {
    let base = TextData::default();
    vec![
        ("Başlık", TextData { font_size: 110.0, ..base.clone() }, Some(AnimationKind::Pop)),
        (
            "Alt başlık",
            TextData { text: "Alt başlık".into(), font_size: 64.0, bold: false, ..base.clone() },
            Some(AnimationKind::Fade),
        ),
        (
            "Kutulu",
            TextData {
                text: "Kutulu metin".into(),
                font_size: 72.0,
                color: Color::BLACK,
                shadow: None,
                background: Some(TextBackground {
                    color: Color::rgb(1.0, 0.85, 0.2),
                    padding: 24.0,
                    radius: 14.0,
                }),
                ..base.clone()
            },
            Some(AnimationKind::SlideUp),
        ),
        (
            "Konturlu",
            TextData {
                text: "KONTURLU".into(),
                font_size: 120.0,
                outline: Some(TextOutline { color: Color::BLACK, width: 8.0 }),
                shadow: None,
                ..base.clone()
            },
            Some(AnimationKind::Zoom),
        ),
        (
            "Neon",
            TextData {
                text: "Neon".into(),
                font_size: 130.0,
                color: Color::rgb(0.4, 1.0, 0.95),
                shadow: Some(TextShadow {
                    color: Color::rgba(0.1, 0.9, 1.0, 0.9),
                    offset: Vec2::ZERO,
                    blur: 18.0,
                }),
                ..base.clone()
            },
            Some(AnimationKind::Fade),
        ),
        (
            "Alt bant",
            TextData {
                text: "Ad Soyad\nUnvan".into(),
                font_size: 54.0,
                align: TextAlign::Left,
                shadow: None,
                background: Some(TextBackground {
                    color: Color::rgba(0.05, 0.1, 0.2, 0.85),
                    padding: 22.0,
                    radius: 6.0,
                }),
                ..base.clone()
            },
            Some(AnimationKind::SlideRight),
        ),
        (
            "Altyazı",
            TextData {
                text: "Altyazı metni".into(),
                font_size: 52.0,
                bold: false,
                shadow: None,
                background: Some(TextBackground {
                    color: Color::rgba(0.0, 0.0, 0.0, 0.6),
                    padding: 12.0,
                    radius: 6.0,
                }),
                wrap_width: Some(1500.0),
                ..base.clone()
            },
            None,
        ),
        (
            "Daktilo",
            TextData {
                text: "Daktilo efekti…".into(),
                font_size: 72.0,
                bold: false,
                font_family: "Mono".into(),
                ..base.clone()
            },
            Some(AnimationKind::Typewriter),
        ),
        // Faz 7E: harf animasyonu, degrade, çoklu stil, eğri ve karaoke kullanan şablonlar
        (
            "Harf harf başlık",
            TextData {
                text: "Harf harf".into(),
                font_size: 120.0,
                char_anim: Some(CharAnimation::default()),
                ..base.clone()
            },
            None,
        ),
        (
            "Degrade başlık",
            TextData {
                text: "DEGRADE".into(),
                font_size: 140.0,
                gradient: Some(TextGradient::default()),
                shadow: Some(TextShadow {
                    color: Color::rgba(0.0, 0.0, 0.0, 0.5),
                    offset: Vec2::new(0.0, 6.0),
                    blur: 12.0,
                }),
                ..base.clone()
            },
            Some(AnimationKind::Zoom),
        ),
        (
            "Kemer başlık",
            TextData {
                text: "KEMER BAŞLIK".into(),
                font_size: 96.0,
                arc: 70.0,
                outline: Some(TextOutline { color: Color::BLACK, width: 5.0 }),
                shadow: None,
                ..base.clone()
            },
            Some(AnimationKind::Pop),
        ),
        (
            "Alt bant: iki renk",
            TextData {
                text: "Ad SOYAD\nUnvan · Kurum".into(),
                font_size: 56.0,
                align: TextAlign::Left,
                shadow: None,
                spans: vec![TextSpan {
                    start: 3,
                    end: 8,
                    color: Some(Color::rgb(1.0, 0.78, 0.2)),
                    bold: Some(true),
                    italic: None,
                }],
                background: Some(TextBackground {
                    color: Color::rgba(0.04, 0.06, 0.12, 0.88),
                    padding: 22.0,
                    radius: 4.0,
                }),
                char_anim: Some(CharAnimation {
                    unit: CharAnimUnit::Word,
                    kind: CharAnimKind::Rise,
                    stagger: 0.12,
                    duration: 0.45,
                }),
                ..base.clone()
            },
            Some(AnimationKind::SlideRight),
        ),
        (
            "Alt bant: vurgu çizgisi",
            TextData {
                text: "KONU BAŞLIĞI".into(),
                font_size: 60.0,
                align: TextAlign::Left,
                color: Color::BLACK,
                shadow: None,
                background: Some(TextBackground {
                    color: Color::rgb(1.0, 1.0, 1.0),
                    padding: 18.0,
                    radius: 0.0,
                }),
                ..base.clone()
            },
            Some(AnimationKind::Wipe),
        ),
        (
            "Karaoke altyazı",
            TextData {
                text: "Kelimeler sırayla vurgulanır".into(),
                font_size: 58.0,
                karaoke: Some(Color::rgb(1.0, 0.82, 0.2)),
                outline: Some(TextOutline { color: Color::BLACK, width: 4.0 }),
                shadow: None,
                wrap_width: Some(1500.0),
                ..base
            },
            None,
        ),
    ]
}

impl ReginaApp {
    pub(crate) fn library_ui(&mut self, ui: &mut Ui) {
        // Solda 40 px dikey simge rayı (Ö6): kategoriler hiç alt satıra kırılmaz
        let tabs = [
            (LibraryTab::Media, icons::VIDEO, tr("Medya")),
            (LibraryTab::Audio, icons::MUSIC, tr("Ses")),
            (LibraryTab::Text, icons::TEXT, tr("Metin")),
            (LibraryTab::Shapes, icons::SHAPE, tr("Şekiller")),
            (LibraryTab::Transitions, icons::TRANSITION, tr("Geçişler")),
            (LibraryTab::Effects, icons::EFFECT, tr("Efektler")),
        ];
        let full = ui.available_rect_before_wrap();
        let rail = egui::Rect::from_min_size(full.min, vec2(40.0, full.height()));
        ui.painter().rect_filled(rail, 0, theme::bg_0());
        ui.scope_builder(egui::UiBuilder::new().max_rect(rail.shrink2(vec2(4.0, 4.0))), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (tab, icon, label) in tabs {
                if rail_button(ui, self.lib.tab == tab, icon, label).clicked() {
                    self.lib.tab = tab;
                }
            }
        });
        let content = egui::Rect::from_min_max(pos2(rail.right() + 8.0, full.top()), full.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| match self.lib.tab {
            LibraryTab::Media | LibraryTab::Audio => self.media_tab(ui),
            LibraryTab::Text => self.text_tab(ui),
            LibraryTab::Transitions => self.transitions_tab(ui),
            LibraryTab::Effects => self.effects_tab(ui),
            LibraryTab::Shapes => self.shapes_tab(ui),
        });
        ui.allocate_rect(full, Sense::hover());
    }

    fn media_tab(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if icon_button(
                ui,
                icons::IMPORT,
                &self.tip(tr("İçe aktar"), crate::keymap::Cmd::Import),
            )
            .clicked()
            {
                self.import_dialog();
            }
            if icon_button(ui, icons::RECORD, tr("Ekran kaydı…")).clicked() {
                self.open_record_dialog();
            }
            if icon_button(ui, icons::NEW_FOLDER, tr("Yeni klasör")).clicked() {
                self.lib.new_bin = Some(String::new());
            }
            let icon = if self.lib.list_view { icons::GRID_VIEW } else { icons::LIST_VIEW };
            if icon_button(ui, icon, tr("Liste / ızgara görünümü")).clicked() {
                self.lib.list_view = !self.lib.list_view;
            }
            ui.separator();
            let menu = icon_button(ui, icons::FUNNEL, tr("Sıralama, filtre ve görünüm"));
            egui::Popup::menu(&menu).show(|ui| {
                ui.label(RichText::new(tr("Sırala")).color(theme::text_dim()));
                for (col, name) in [
                    (SortColumn::Name, "Ad"),
                    (SortColumn::Kind, "Tür"),
                    (SortColumn::Duration, "Süre"),
                    (SortColumn::Resolution, "Çözünürlük"),
                    (SortColumn::Rating, "Puan"),
                ] {
                    if ui.radio(self.lib.sort == col, tr(name)).clicked() {
                        self.lib.sort = col;
                    }
                }
                ui.checkbox(&mut self.lib.sort_desc, tr("Azalan"));
                ui.separator();
                ui.checkbox(&mut self.lib.unused_only, tr("Yalnızca kullanılmayan medya"));
                if !self.lib.list_view {
                    ui.separator();
                    ui.label(RichText::new(tr("Küçük resim boyutu")).color(theme::text_dim()));
                    ui.add(egui::Slider::new(&mut self.lib.tile_w, 96.0..=240.0).show_value(false))
                        .accessible_name(tr("Küçük resim boyutu"));
                }
            });
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.lib.search)
                .hint_text(icons::label(icons::SEARCH, tr("Ara… (#etiket)")))
                .desired_width(ui.available_width()),
        )
        .accessible_name(tr("Kütüphanede ara"));
        if let Some(mut name) = self.lib.new_bin.take() {
            let mut keep = true;
            ui.horizontal(|ui| {
                let r = ui
                    .add(
                        egui::TextEdit::singleline(&mut name)
                            .hint_text(tr("Klasör adı"))
                            .desired_width(160.0),
                    )
                    .accessible_name(tr("Klasör adı"));
                r.request_focus();
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button(tr("Oluştur")).clicked() || enter) && !name.trim().is_empty() {
                    let clean = name.trim().replace('/', "-");
                    let path = if self.lib.bin.is_empty() {
                        clean
                    } else {
                        format!("{}/{clean}", self.lib.bin)
                    };
                    self.ed.apply(tr("Klasör oluştur"), |p| {
                        if !p.bins.contains(&path) {
                            p.bins.push(path.clone());
                        }
                        Ok(())
                    });
                    keep = false;
                }
                if ui.button(tr("İptal")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    keep = false;
                }
            });
            if keep {
                self.lib.new_bin = Some(name);
            }
        }
        // Konum
        if !self.lib.bin.is_empty() {
            ui.horizontal(|ui| {
                if icon_button(ui, icons::FOLDER_UP, tr("Üst klasör")).clicked() {
                    self.lib.bin = match self.lib.bin.rfind('/') {
                        Some(i) => self.lib.bin[..i].to_string(),
                        None => String::new(),
                    };
                }
                ui.label(
                    RichText::new(icons::label(icons::FOLDER, &self.lib.bin))
                        .color(theme::text_dim()),
                );
            });
        }
        ui.add_space(4.0);
        let audio_only = self.lib.tab == LibraryTab::Audio;
        let search = self.lib.search.trim().to_string();
        let bin = self.lib.bin.clone();
        let mut assets: Vec<MediaAsset> = self
            .ed
            .project
            .media
            .iter()
            .filter(|a| !audio_only || a.kind == MediaKind::Audio)
            .filter(|a| !self.lib.unused_only || !self.ed.project.asset_in_use(a.id))
            .filter(|a| {
                let meta = self.ed.project.meta(a.id);
                if search.is_empty() {
                    meta.bin == bin
                } else {
                    matches_query(&a.name, &meta, &search)
                }
            })
            .cloned()
            .collect();
        self.sort_assets(&mut assets);
        let folders =
            if search.is_empty() { child_bins(&self.ed.project.bins, &bin) } else { Vec::new() };
        let sequences: Vec<(SequenceId, String, Time)> = if search.is_empty()
            && bin.is_empty()
            && !audio_only
        {
            self.ed.project.all_sequences().map(|s| (s.id, s.name.clone(), s.duration())).collect()
        } else {
            Vec::new()
        };
        if assets.is_empty() && folders.is_empty() && self.ed.project.media.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(icons::PROJECT).size(40.0).color(theme::text_dim()));
                ui.label(RichText::new(tr("Kütüphane boş")).color(theme::text_dim()));
                ui.label(
                    RichText::new(tr("Medya eklemek için dosyaları buraya sürükleyin"))
                        .small()
                        .color(theme::text_dim()),
                );
                ui.add_space(8.0);
                if ui.button(tr("İçe aktar…")).clicked() {
                    self.import_dialog();
                }
            });
            return;
        }
        // Birden çok medya seçiliyse altta eylem çubuğu
        if self.lib.selected.len() > 1 {
            let n = self.lib.selected.len();
            egui::Frame::new()
                .fill(theme::accent_bg())
                .corner_radius(theme::RADIUS_M)
                .inner_margin(egui::Margin::symmetric(theme::SPACE_4 as i8, theme::SPACE_2 as i8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(crate::i18n::trf("{} öğe seçili", &[&n]));
                        if ui.button(tr("Timeline'a ekle")).clicked() {
                            let ids = self.lib.selected.clone();
                            for id in ids {
                                self.append_asset(id);
                            }
                        }
                        if crate::widgets::icon_small(ui, icons::CLOSE, tr("Seçimi temizle"))
                            .clicked()
                        {
                            self.lib.selected.clear();
                        }
                    });
                });
            ui.add_space(theme::SPACE_2);
        }
        // Tek medya seçiliyse altta ayrıntı alanı (Ö31)
        let details: Option<MediaAsset> = match self.lib.selected.as_slice() {
            [id] => self.ed.project.asset(*id).cloned(),
            _ => None,
        };
        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if details.is_some() {
            area = area.max_height((ui.available_height() - 170.0).max(80.0));
        }
        area.show(ui, |ui| {
            // Klasörler
            if !folders.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for f in &folders {
                        self.folder_chip(ui, f);
                    }
                });
                ui.add_space(4.0);
            }
            // Sekanslar
            if !self.ed.project.sequences.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for (id, name, dur) in &sequences {
                        self.sequence_chip(ui, *id, name, *dur);
                    }
                });
                ui.add_space(4.0);
            }
            if self.lib.list_view {
                self.asset_list(ui, &assets);
            } else {
                tile_grid(ui, assets.len(), self.lib.tile_w, |ui, i, w| {
                    self.asset_tile(ui, &assets[i], vec2(w, (w * 9.0 / 16.0).round()))
                });
            }
            // Alt klipler (kaynağın I / O aralıkları)
            let subs: Vec<Subclip> = self
                .ed
                .project
                .subclips
                .iter()
                .filter(|s| {
                    assets.iter().any(|a| a.id == s.asset)
                        || (!search.is_empty()
                            && matches_query(&s.name, &AssetMeta::default(), &search))
                })
                .cloned()
                .collect();
            if !subs.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(icons::label(icons::SUBCLIP, tr("Alt klipler"))).strong());
                let mut remove = None;
                ui.horizontal_wrapped(|ui| {
                    for s in &subs {
                        let id = egui::Id::unique(("subclip", s.id));
                        let resp = ui
                            .dnd_drag_source(id, DragPayload::Subclip(s.id), |ui| {
                                let txt = format!(
                                    "{}  {}",
                                    s.name,
                                    regina_core::time::format_clock(s.duration())
                                );
                                ui.add(
                                    egui::Button::new(icons::label(icons::SUBCLIP, &txt))
                                        .fill(theme::bg_2()),
                                );
                            })
                            .response;
                        resp.context_menu(|ui| {
                            if ui.button(tr("Kaynak monitöründe aç")).clicked() {
                                self.open_in_source(s.asset);
                                self.source.in_point = Some(s.source_in);
                                self.source.out_point = Some(s.source_out);
                                self.source.playhead = s.source_in;
                                ui.close();
                            }
                            if ui.button(tr("Alt klibi sil")).clicked() {
                                remove = Some(s.id);
                                ui.close();
                            }
                        });
                        if ui.interact(resp.rect, id.with("c"), Sense::click()).double_clicked() {
                            let t = self.ed.playhead;
                            self.place_subclip(s.id, t, None);
                        }
                    }
                });
                if let Some(id) = remove {
                    self.ed.apply(tr("Alt klibi sil"), |p| {
                        p.subclips.retain(|s| s.id != id);
                        Ok(())
                    });
                }
            }
        });
        if let Some(a) = details {
            ui.add_space(theme::SPACE_3);
            self.asset_details(ui, &a);
        }
    }

    fn sort_assets(&self, assets: &mut [MediaAsset]) {
        let p = &self.ed.project;
        match self.lib.sort {
            SortColumn::Name => assets.sort_by_key(|a| a.name.to_lowercase()),
            SortColumn::Kind => assets.sort_by_key(|a| a.kind as u8),
            SortColumn::Duration => assets.sort_by_key(|a| a.duration.unwrap_or(Time::ZERO)),
            SortColumn::Resolution => assets.sort_by_key(|a| {
                a.video.as_ref().map(|v| v.width as u64 * v.height as u64).unwrap_or(0)
            }),
            SortColumn::Rating => assets.sort_by_key(|a| p.meta(a.id).rating),
        }
        if self.lib.sort_desc {
            assets.reverse();
        }
    }

    fn folder_chip(&mut self, ui: &mut Ui, path: &str) {
        let resp = ui.add(
            egui::Button::new(icons::label(icons::FOLDER, last_segment(path)))
                .min_size(vec2(90.0, 26.0)),
        );
        if resp.double_clicked() || resp.clicked() {
            self.lib.bin = path.to_string();
        }
        // Varlık sürükleyip bırakarak klasöre taşı
        if let Some(payload) = resp.dnd_release_payload::<DragPayload>() {
            if let DragPayload::Asset(id) = payload.as_ref() {
                let mut ids = self.lib.selected.clone();
                if !ids.contains(id) {
                    ids = vec![*id];
                }
                self.move_assets_to_bin(&ids, path);
            }
        }
        let path = path.to_string();
        resp.context_menu(|ui| {
            if ui.button(tr("Klasörü sil")).clicked() {
                self.delete_bin(&path);
                ui.close();
            }
        });
    }

    fn sequence_chip(&mut self, ui: &mut Ui, id: SequenceId, name: &str, dur: Time) {
        let active = self.ed.project.sequence.id == id;
        let label = format!("{}  {name}  {}", icons::SEQUENCE, format_clock(dur));
        let eid = egui::Id::unique(("seq-chip", id));
        let resp = if active {
            ui.add(egui::Button::new(RichText::new(label).color(theme::accent())).selected(true))
        } else {
            ui.dnd_drag_source(eid, DragPayload::Sequence(id), |ui| {
                ui.add(egui::Button::new(label.clone()));
            })
            .response
        };
        let resp = ui.interact(resp.rect, eid.with("click"), Sense::click());
        if resp.double_clicked() {
            self.switch_to_sequence(id);
        }
        resp.on_hover_text(tr("Çift tıklayın: aç · Sürükleyin: iç içe ekle"));
    }

    pub(crate) fn move_assets_to_bin(&mut self, ids: &[AssetId], bin: &str) {
        let bin = bin.to_string();
        self.ed.apply(tr("Klasöre taşı"), |p| {
            for id in ids {
                let mut m = p.meta(*id);
                m.bin = bin.clone();
                p.set_meta(*id, m);
            }
            Ok(())
        });
    }

    fn delete_bin(&mut self, path: &str) {
        let parent = match path.rfind('/') {
            Some(i) => path[..i].to_string(),
            None => String::new(),
        };
        let path = path.to_string();
        self.ed.apply(tr("Klasörü sil"), |p| {
            let prefix = format!("{path}/");
            p.bins.retain(|b| *b != path && !b.starts_with(&prefix));
            let ids: Vec<AssetId> = p.asset_meta.keys().copied().collect();
            for id in ids {
                let mut m = p.meta(id);
                if m.bin == path || m.bin.starts_with(&prefix) {
                    m.bin = parent.clone();
                    p.set_meta(id, m);
                }
            }
            Ok(())
        });
    }

    /// Liste görünümü: sütunlar panel genişliğine göre eklenir (dar panelde yalnız ad, tür ve
    /// süre); hiçbir sütun panel kenarında kesilmez.
    fn asset_list(&mut self, ui: &mut Ui, assets: &[MediaAsset]) {
        let w = ui.available_width();
        let show = |min: f32| w >= min;
        let cols = [
            (SortColumn::Name, tr("Ad"), 0.0),
            (SortColumn::Kind, tr("Tür"), 250.0),
            (SortColumn::Duration, tr("Süre"), 300.0),
            (SortColumn::Resolution, tr("Çözünürlük"), 400.0),
            (SortColumn::Rating, tr("Puan"), 480.0),
        ];
        let (codec_min, tags_min) = (600.0, 700.0);
        let name_chars = if w < 300.0 { 18 } else { 28 };
        egui::Grid::new("asset-list").striped(true).spacing([12.0, 4.0]).show(ui, |ui| {
            for (col, label, min) in cols {
                if !show(min) {
                    continue;
                }
                let arrow = if self.lib.sort == col {
                    if self.lib.sort_desc { icons::SORT_DESC } else { icons::SORT_ASC }
                } else {
                    ""
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(format!("{label} {arrow}")).strong())
                            .frame(false),
                    )
                    .clicked()
                {
                    if self.lib.sort == col {
                        self.lib.sort_desc = !self.lib.sort_desc;
                    } else {
                        self.lib.sort = col;
                        self.lib.sort_desc = false;
                    }
                }
            }
            if show(codec_min) {
                ui.label(RichText::new(tr("Codec / FPS")).strong());
            }
            if show(tags_min) {
                ui.label(RichText::new(tr("Etiketler")).strong());
            }
            ui.end_row();
            for a in assets {
                let meta = self.ed.project.meta(a.id);
                let sel = self.lib.selected.contains(&a.id);
                let eid = egui::Id::unique(("asset-row", a.id));
                let resp = ui
                    .dnd_drag_source(eid, DragPayload::Asset(a.id), |ui| {
                        let icon = match a.kind {
                            MediaKind::Audio => icons::AUDIO,
                            MediaKind::Image => icons::IMAGE,
                            MediaKind::Video => icons::VIDEO,
                        };
                        let color = if a.missing {
                            theme::danger()
                        } else if sel {
                            theme::accent()
                        } else {
                            theme::text()
                        };
                        let editing = if self.asset_editing(a.id).is_some() {
                            format!(" {}", icons::TOOL_PENCIL)
                        } else {
                            String::new()
                        };
                        ui.label(
                            RichText::new(format!(
                                "{icon} {}{editing}",
                                truncate(&a.name, name_chars)
                            ))
                            .color(color),
                        );
                    })
                    .response;
                let resp = ui.interact(resp.rect, eid.with("click"), Sense::click());
                let resp = resp.on_hover_text(&a.name);
                self.asset_click(ui, &resp, a);
                if show(cols[1].2) {
                    ui.label(match a.kind {
                        MediaKind::Audio => tr("Ses"),
                        MediaKind::Image => tr("Görsel"),
                        MediaKind::Video => tr("Video"),
                    });
                }
                if show(cols[2].2) {
                    ui.label(a.duration.map(format_clock).unwrap_or_default());
                }
                if show(cols[3].2) {
                    ui.label(
                        a.video
                            .as_ref()
                            .map(|v| format!("{}×{}", v.width, v.height))
                            .unwrap_or_default(),
                    );
                }
                if show(cols[4].2) {
                    ui.label(
                        RichText::new(icons::STAR.repeat(meta.rating as usize))
                            .family(icons::fill_family())
                            .color(theme::warning()),
                    );
                }
                if show(codec_min) {
                    let codec = match (&a.video, &a.audio) {
                        (Some(v), _) => format!("{} · {:.2}", v.codec, v.fps.as_f64()),
                        (None, Some(au)) => format!("{} · {} kHz", au.codec, au.sample_rate / 1000),
                        _ => String::new(),
                    };
                    ui.label(RichText::new(codec).color(theme::text_dim()));
                }
                if show(tags_min) {
                    ui.label(
                        RichText::new(
                            meta.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "),
                        )
                        .color(theme::accent()),
                    );
                }
                ui.end_row();
            }
        });
    }

    /// Tıklama/çift tıklama/bağlam menüsü (ızgara ve liste ortak).
    fn asset_click(&mut self, ui: &Ui, resp: &egui::Response, a: &MediaAsset) {
        let mods = ui.input(|i| i.modifiers);
        if resp.clicked() {
            if mods.command || mods.ctrl {
                if let Some(i) = self.lib.selected.iter().position(|x| *x == a.id) {
                    self.lib.selected.remove(i);
                } else {
                    self.lib.selected.push(a.id);
                }
            } else {
                self.lib.selected = vec![a.id];
            }
        }
        if resp.double_clicked() {
            self.open_in_source(a.id);
        }
        let aid = a.id;
        let asset = a.clone();
        resp.context_menu(|ui| self.asset_context_menu(ui, aid, &asset));
    }

    /// Medyayı kütüphanede seçer ve kütüphaneyi öne getirir (klip bağlam menüsü).
    pub(crate) fn reveal_in_library(&mut self, aid: AssetId) {
        self.lib.tab = LibraryTab::Media;
        self.lib.selected = vec![aid];
        if let Some(d) = self.dock.as_mut() {
            crate::dock::focus_tab(d, crate::dock::Tab::Library);
        }
    }

    fn asset_context_menu(&mut self, ui: &mut Ui, aid: AssetId, asset: &MediaAsset) {
        if ui.button(tr("Kaynak monitöründe aç")).clicked() {
            self.open_in_source(aid);
            ui.close();
        }
        if ui.button(tr("Oynatma kafasına ekle")).clicked() {
            self.place_asset(aid, self.ed.playhead, None);
            ui.close();
        }
        if ui.button(tr("Sekansın sonuna ekle")).clicked() {
            self.append_asset(aid);
            ui.close();
        }
        // Dinamik bağlantı: düzenleyicide aç (zaten açıksa sekmesine geç); kaydedince klip yenilenir
        let editing = self.asset_editing(aid).is_some();
        if asset.kind == MediaKind::Audio && !asset.missing {
            let l = if editing { tr("Ses düzenleyicide göster") } else { tr("Seste düzenle") };
            if ui.button(icons::label(icons::AUDIO, l)).clicked() {
                self.edit_asset(aid);
                ui.close();
            }
        }
        if asset.kind == MediaKind::Image && !asset.missing {
            let l = if editing {
                tr("Görsel düzenleyicide göster")
            } else {
                tr("Görselde düzenle")
            };
            if ui.button(icons::label(icons::IMAGE_DOC, l)).clicked() {
                self.edit_asset(aid);
                ui.close();
            }
        }
        let multi: Vec<AssetId> =
            if self.lib.selected.contains(&aid) { self.lib.selected.clone() } else { vec![aid] };
        if multi.len() >= 2 {
            ui.separator();
            if ui
                .button(format!("{} ({})", tr("Multicam oluştur: sesle senkronla"), multi.len()))
                .clicked()
            {
                self.create_multicam(&multi, true);
                ui.close();
            }
            if ui.button(tr("Multicam oluştur: başlangıçtan hizala")).clicked() {
                self.create_multicam(&multi, false);
                ui.close();
            }
        }
        ui.separator();
        // Meta veri (puan / etiket / not ayrıntı alanında; burada yalnız klasör)
        let mut meta = self.ed.project.meta(aid);
        let before = meta.clone();
        let bins = self.ed.project.bins.clone();
        ui.menu_button(tr("Klasöre taşı"), |ui| {
            if ui.button(tr("(Kök)")).clicked() {
                meta.bin = String::new();
                ui.close();
            }
            for b in &bins {
                if ui.button(icons::label(icons::FOLDER, b)).clicked() {
                    meta.bin = b.clone();
                    ui.close();
                }
            }
        });
        if meta != before {
            if meta.bin != before.bin && multi.len() > 1 {
                self.move_assets_to_bin(&multi, &meta.bin);
            } else {
                let key = aid.as_u64() ^ 0x4d45_5441;
                self.ed.apply_coalesced(tr("Meta veri"), key, |p| p.set_meta(aid, meta.clone()));
            }
        }
        ui.separator();
        if ui.button(tr("Klasörde göster")).clicked() {
            reveal(&asset.path);
            ui.close();
        }
        if asset.kind == MediaKind::Video && ui.button(tr("Proxy oluştur")).clicked() {
            self.store.make_proxy(asset);
            self.toasts.info(tr("Proxy oluşturuluyor…"));
            ui.close();
        }
        if asset.missing && ui.button(tr("Yeniden bağla…")).clicked() {
            self.relink_asset(aid);
            ui.close();
        }
        ui.separator();
        if ui.button(RichText::new(tr("Kaldır")).color(theme::danger())).clicked() {
            self.remove_asset(aid);
            ui.close();
        }
    }

    /// Ayrıntı alanı (Ö31): seçili medyanın bilgisi, puanı, etiketleri ve notları.
    fn asset_details(&mut self, ui: &mut Ui, a: &MediaAsset) {
        let aid = a.id;
        let mut meta = self.ed.project.meta(aid);
        let before = meta.clone();
        egui::Frame::new()
            .fill(theme::bg_2())
            .corner_radius(theme::RADIUS_M)
            .inner_margin(egui::Margin::same(theme::SPACE_4 as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(&a.name).family(theme::semibold()));
                let mut info: Vec<String> = Vec::new();
                if let Some(v) = &a.video {
                    info.push(format!(
                        "{} · {}×{} · {:.2} fps",
                        v.codec,
                        v.width,
                        v.height,
                        v.fps.as_f64()
                    ));
                }
                if let Some(au) = &a.audio {
                    info.push(format!(
                        "{} · {} kHz · {} ch",
                        au.codec,
                        au.sample_rate / 1000,
                        au.channels
                    ));
                }
                if let Some(d) = a.duration {
                    info.push(format_clock(d));
                }
                if a.file_size > 0 {
                    info.push(crate::widgets::human_bytes(a.file_size));
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(info.join("  ·  "))
                            .size(theme::SIZE_SMALL)
                            .color(theme::text_dim()),
                    )
                    .wrap(),
                );
                ui.add_space(theme::SPACE_2);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for i in 1..=5u8 {
                        let on = meta.rating >= i;
                        let star = if on {
                            RichText::new(icons::STAR)
                                .family(icons::fill_family())
                                .color(theme::warning())
                        } else {
                            RichText::new(icons::STAR).color(theme::text_faint())
                        };
                        let tip = format!("{i} / 5");
                        if ui
                            .add(egui::Button::new(star).frame(false).min_size(vec2(24.0, 24.0)))
                            .on_hover_text(&tip)
                            .accessible_name(&tip)
                            .clicked()
                        {
                            meta.rating = if meta.rating == i { 0 } else { i };
                        }
                    }
                });
                let mut tags = meta.tags.join(", ");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut tags)
                            .hint_text(tr("Etiketler (virgülle ayırın)"))
                            .desired_width(ui.available_width()),
                    )
                    .accessible_name(tr("Etiketler"))
                    .changed()
                {
                    meta.tags = tags
                        .split(',')
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect();
                }
                ui.add(
                    egui::TextEdit::multiline(&mut meta.notes)
                        .hint_text(tr("Notlar"))
                        .desired_rows(2)
                        .desired_width(ui.available_width()),
                )
                .accessible_name(tr("Notlar"));
            });
        if meta != before {
            let key = aid.as_u64() ^ 0x4d45_5441;
            self.ed.apply_coalesced(tr("Meta veri"), key, |p| p.set_meta(aid, meta.clone()));
        }
    }

    fn asset_tile(&mut self, ui: &mut Ui, a: &MediaAsset, tile: egui::Vec2) {
        let id = egui::Id::unique(("asset", a.id));
        let in_use = self.ed.project.asset_in_use(a.id);
        let resp = ui
            .dnd_drag_source(id, DragPayload::Asset(a.id), |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(tile.x, tile.y + 30.0), Sense::hover());
                let img_rect = egui::Rect::from_min_size(rect.min, tile);
                let painter = ui.painter_at(rect);
                painter.rect_filled(img_rect, 6, theme::bg_2());
                if self.lib.selected.contains(&a.id) {
                    painter.rect_stroke(
                        img_rect,
                        6,
                        egui::Stroke::new(2.0, theme::accent()),
                        egui::StrokeKind::Inside,
                    );
                }
                let ctx = ui.ctx().clone();
                // Üzerinde gezinme: film şeridinden işaretçinin konumuna denk gelen kare
                let hover_frac = ui
                    .input(|i| i.pointer.hover_pos())
                    .filter(|p| img_rect.contains(*p))
                    .map(|p| ((p.x - img_rect.left()) / img_rect.width()).clamp(0.0, 0.999));
                let strip = if a.kind == MediaKind::Video && hover_frac.is_some() {
                    self.textures.filmstrip(&ctx, &self.store, a.id)
                } else {
                    None
                };
                if let (Some((tex, count)), Some(f)) = (strip, hover_frac) {
                    let n = count.max(1) as f32;
                    let k = (f * n).floor();
                    let s = tex.size_vec2();
                    let frame = vec2(s.x / n, s.y);
                    let scale = (tile.x / frame.x).min(tile.y / frame.y);
                    let r = egui::Rect::from_center_size(img_rect.center(), frame * scale);
                    painter.image(
                        tex.id(),
                        r,
                        egui::Rect::from_min_max(pos2(k / n, 0.0), pos2((k + 1.0) / n, 1.0)),
                        Color32::WHITE,
                    );
                    painter.vline(
                        img_rect.left() + f * img_rect.width(),
                        img_rect.y_range(),
                        egui::Stroke::new(1.0, theme::playhead()),
                    );
                    ui.ctx().request_repaint();
                } else if let Some(tex) = self.textures.thumbnail(&ctx, &self.store, a.id) {
                    let s = tex.size_vec2();
                    let scale = (tile.x / s.x).min(tile.y / s.y);
                    let r = egui::Rect::from_center_size(img_rect.center(), s * scale);
                    painter.image(
                        tex.id(),
                        r,
                        egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    let icon = match a.kind {
                        MediaKind::Audio => icons::AUDIO,
                        MediaKind::Image => icons::IMAGE,
                        MediaKind::Video => icons::VIDEO,
                    };
                    painter.text(
                        img_rect.center(),
                        Align2::CENTER_CENTER,
                        icon,
                        FontId::proportional(28.0),
                        theme::text_dim(),
                    );
                }
                if self.asset_editing(a.id).is_some() {
                    // Dinamik bağlantı: düzenleyicide açık
                    let r =
                        egui::Rect::from_min_size(img_rect.min + vec2(4.0, 4.0), vec2(20.0, 17.0));
                    painter.rect_filled(r, 3, theme::accent());
                    painter.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        icons::TOOL_PENCIL,
                        FontId::proportional(12.0),
                        Color32::WHITE,
                    );
                }
                if a.missing {
                    // Çizgili desen (renge bağımlı olmayan işaret) + uyarı simgesi
                    let stripe = egui::Stroke::new(2.0, theme::danger().gamma_multiply(0.35));
                    let mut x = img_rect.left() - img_rect.height();
                    while x < img_rect.right() {
                        let a0 = pos2(x, img_rect.bottom());
                        let a1 = pos2(x + img_rect.height(), img_rect.top());
                        painter.with_clip_rect(img_rect).line_segment([a0, a1], stripe);
                        x += 10.0;
                    }
                    painter.text(
                        img_rect.center(),
                        Align2::CENTER_CENTER,
                        icons::WARNING,
                        FontId::proportional(24.0),
                        theme::danger(),
                    );
                }
                if let Some(d) = a.duration {
                    let txt = format_clock(d);
                    let r = egui::Rect::from_min_size(
                        pos2(img_rect.right() - 46.0, img_rect.bottom() - 18.0),
                        vec2(42.0, 15.0),
                    );
                    painter.rect_filled(r, 3, Color32::from_black_alpha(170));
                    painter.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        txt,
                        FontId::proportional(10.5),
                        Color32::WHITE,
                    );
                }
                {
                    // Sol üstte tür simgesi; timeline'da kullanılıyorsa yanında onay işareti
                    let kind_icon = match a.kind {
                        MediaKind::Audio => icons::AUDIO,
                        MediaKind::Image => icons::IMAGE,
                        MediaKind::Video => icons::VIDEO,
                    };
                    let badge = egui::Rect::from_min_size(
                        img_rect.min + vec2(4.0, 4.0),
                        vec2(if in_use { 34.0 } else { 18.0 }, 18.0),
                    );
                    painter.rect_filled(badge, theme::RADIUS_XS, Color32::from_black_alpha(150));
                    painter.text(
                        pos2(badge.left() + 9.0, badge.center().y),
                        Align2::CENTER_CENTER,
                        kind_icon,
                        FontId::proportional(11.0),
                        Color32::WHITE,
                    );
                    if in_use {
                        painter.text(
                            pos2(badge.left() + 25.0, badge.center().y),
                            Align2::CENTER_CENTER,
                            icons::DONE,
                            FontId::proportional(11.0),
                            theme::success(),
                        );
                    }
                }
                if let Some(p) = self.store.progress(a.id, regina_engine::DerivedKind::Audio) {
                    let r = egui::Rect::from_min_size(
                        pos2(img_rect.left(), img_rect.bottom() - 3.0),
                        vec2(tile.x * p, 3.0),
                    );
                    painter.rect_filled(r, 0, theme::accent());
                }
                if self.store.proxy(a.id).is_some() {
                    painter.text(
                        pos2(img_rect.right() - 4.0, img_rect.top() + 3.0),
                        Align2::RIGHT_TOP,
                        "P",
                        FontId::proportional(10.0),
                        theme::accent(),
                    );
                }
                let (name, nf) = fit_label(&painter, &a.name, 11.5, rect.width() - 4.0);
                painter.text(
                    pos2(rect.left() + 2.0, img_rect.bottom() + 4.0),
                    Align2::LEFT_TOP,
                    name,
                    nf,
                    theme::text(),
                );
                let info = match (&a.video, &a.audio) {
                    (Some(v), au) if a.kind == MediaKind::Video => format!(
                        "{}×{} · {:.0} fps{}",
                        v.width,
                        v.height,
                        v.fps.as_f64(),
                        if au.is_some() {
                            format!(" · {}", icons::SPEAKER)
                        } else {
                            String::new()
                        }
                    ),
                    (Some(v), _) if a.kind == MediaKind::Image => {
                        format!("{}×{}", v.width, v.height)
                    }
                    (_, Some(au)) => format!("{} kHz · {} ch", au.sample_rate / 1000, au.channels),
                    _ => String::new(),
                };
                painter.text(
                    pos2(rect.left() + 2.0, img_rect.bottom() + 18.0),
                    Align2::LEFT_TOP,
                    info,
                    FontId::proportional(10.0),
                    theme::text_dim(),
                );
            })
            .response;
        let used = if in_use {
            tr("Timeline'da kullanılıyor")
        } else {
            tr("Timeline'da kullanılmıyor")
        };
        let resp = resp.on_hover_text(format!("{}\n{}\n{used}", a.name, a.path.display()));
        let resp = ui.interact(resp.rect, id.with("click"), Sense::click());
        self.asset_click(ui, &resp, a);
    }

    fn text_tab(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new(tr("Sürükleyin veya tıklayarak oynatma kafasına ekleyin"))
                .small()
                .color(theme::text_dim()),
        );
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let presets = text_presets();
            tile_grid(ui, presets.len(), 128.0, |ui, i, w| {
                let (name, data, anim) = presets[i].clone();
                {
                    let payload =
                        DragPayload::Text { name: tr(name).to_string(), data: data.clone(), anim };
                    let id = egui::Id::unique(("text-preset", name));
                    let resp = ui
                        .dnd_drag_source(id, payload.clone(), |ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
                            let p = ui.painter_at(rect);
                            p.rect_filled(rect, 6, theme::bg_2());
                            let col = crate::widgets::to_color32(data.color);
                            if let Some(bg) = &data.background {
                                let r = rect.shrink2(vec2(18.0, 18.0));
                                p.rect_filled(r, 4, crate::widgets::to_color32(bg.color));
                            }
                            let size = if data.bold { 17.0 } else { 15.0 };
                            let (txt, font) = fit_label(&p, tr(name), size, rect.width() - 14.0);
                            p.text(rect.center(), Align2::CENTER_CENTER, txt, font, col);
                        })
                        .response;
                    if ui.interact(resp.rect, id.with("c"), Sense::click()).clicked() {
                        let t = self.ed.playhead;
                        self.drop_payload_at(&payload, t);
                    }
                }
            });
        });
    }

    fn transitions_tab(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new(tr("İki klibin birleştiği noktaya sürükleyin"))
                .small()
                .color(theme::text_dim()),
        );
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.lib.fx_search)
                .hint_text(icons::label(icons::SEARCH, tr("Ara")))
                .desired_width(ui.available_width()),
        )
        .accessible_name(tr("Geçişlerde ara"));
        let q = self.lib.fx_search.clone();
        let kinds: Vec<TransitionKind> = TransitionKind::ALL
            .into_iter()
            .filter(|k| crate::palette::fuzzy_score(&q, tr(k.label())).is_some())
            .collect();
        let anim_t = ui.input(|i| i.time) as f32;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            tile_grid(ui, kinds.len(), 128.0, |ui, i, w| {
                let kind = kinds[i];
                {
                    let id = egui::Id::unique(("transition", kind.index()));
                    let resp = ui
                        .dnd_drag_source(id, DragPayload::Transition(kind), |ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(w, 54.0), Sense::hover());
                            let p = ui.painter_at(rect);
                            p.rect_filled(rect, 6, theme::bg_2());
                            let l = egui::Rect::from_min_size(
                                rect.min + vec2(10.0, 10.0),
                                vec2(40.0, 22.0),
                            );
                            let r = egui::Rect::from_min_size(
                                pos2(rect.right() - 50.0, rect.top() + 10.0),
                                vec2(40.0, 22.0),
                            );
                            // Her geçişin kendi durağan piktogramı (geçişin ortası); üzerine
                            // gelince A → B geçişi canlanır
                            let _ = (l, r);
                            let stage = egui::Rect::from_center_size(
                                pos2(rect.center().x, rect.top() + 21.0),
                                vec2(80.0, 30.0),
                            );
                            let hovered = ui.rect_contains_pointer(rect);
                            let k = if hovered {
                                ui.ctx().request_repaint();
                                ((anim_t * 0.8).fract() * 1.4 - 0.2).clamp(0.0, 1.0)
                            } else {
                                0.45
                            };
                            transition_pictogram(&p, stage, kind, k);
                            p.text(
                                rect.center_bottom() - vec2(0.0, 10.0),
                                Align2::CENTER_CENTER,
                                tr(kind.label()),
                                FontId::proportional(11.0),
                                theme::text(),
                            );
                        })
                        .response;
                    if ui.interact(resp.rect, id.with("c"), Sense::click()).clicked() {
                        self.add_transition_near_playhead(kind);
                    }
                }
            });
        });
    }

    fn effects_tab(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new(tr("Bir klibe sürükleyin veya seçili klibe eklemek için tıklayın"))
                .small()
                .color(theme::text_dim()),
        );
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            {
                let id = egui::Id::unique("adjustment-layer");
                let resp = ui
                    .dnd_drag_source(id, DragPayload::Adjustment, |ui| {
                        let (rect, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
                        let p = ui.painter_at(rect);
                        p.rect_filled(rect, 6, theme::bg_2());
                        p.text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            icons::label(icons::ADJUSTMENT, tr("Ayarlama katmanı")),
                            FontId::proportional(12.5),
                            theme::text(),
                        );
                    })
                    .response
                    .on_hover_text(tr("Efektleri altındaki tüm track'lere uygular"));
                if ui.interact(resp.rect, id.with("c"), Sense::click()).clicked() {
                    let t = self.ed.playhead;
                    self.drop_payload_at(&DragPayload::Adjustment, t);
                }
                ui.add_space(6.0);
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.lib.fx_search)
                    .hint_text(icons::label(icons::SEARCH, tr("Ara")))
                    .desired_width(ui.available_width()),
            )
            .accessible_name(tr("Efektlerde ara"));
            let q = self.lib.fx_search.clone();
            let kinds: Vec<EffectKind> = EffectKind::ALL
                .into_iter()
                .filter(|k| crate::palette::fuzzy_score(&q, tr(k.label())).is_some())
                .collect();
            let favs: Vec<EffectKind> = kinds
                .iter()
                .copied()
                .filter(|k| self.prefs.fav_effects.contains(&format!("{k:?}")))
                .collect();
            let mut groups: Vec<(&'static str, &'static str, Vec<EffectKind>)> = Vec::new();
            if !favs.is_empty() {
                groups.push((tr("Sık kullanılanlar"), icons::phosphor::STAR, favs));
            }
            for (name, icon) in EFFECT_CATEGORIES {
                let list: Vec<EffectKind> =
                    kinds.iter().copied().filter(|k| effect_category(*k) == name).collect();
                if !list.is_empty() {
                    groups.push((tr(name), icon, list));
                }
            }
            for (name, icon, list) in groups {
                ui.add_space(theme::SPACE_3);
                ui.label(
                    RichText::new(format!("{icon}  {name}"))
                        .size(theme::SIZE_SMALL)
                        .color(theme::text_dim()),
                );
                ui.add_space(theme::SPACE_1);
                tile_grid(ui, list.len(), 128.0, |ui, i, w| {
                    let kind = list[i];
                    let fav = self.prefs.fav_effects.contains(&format!("{kind:?}"));
                    let id = egui::Id::unique(("effect", kind.label(), name));
                    let resp = ui
                        .dnd_drag_source(id, DragPayload::Effect(kind), |ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                            let p = ui.painter_at(rect);
                            p.rect_filled(rect, 6, theme::bg_2());
                            let cat_icon = EFFECT_CATEGORIES
                                .iter()
                                .find(|(n, _)| *n == effect_category(kind))
                                .map(|(_, i)| *i)
                                .unwrap_or(icons::EFFECT);
                            p.text(
                                egui::pos2(rect.left() + 12.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                cat_icon,
                                FontId::proportional(15.0),
                                theme::accent(),
                            );
                            let (txt, font) =
                                fit_label(&p, tr(kind.label()), 12.0, rect.width() - 46.0);
                            p.text(
                                egui::pos2(rect.left() + 32.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                txt,
                                font,
                                theme::text(),
                            );
                            if fav {
                                p.text(
                                    egui::pos2(rect.right() - 6.0, rect.top() + 5.0),
                                    Align2::RIGHT_TOP,
                                    icons::phosphor::STAR,
                                    FontId::new(10.0, icons::fill_family()),
                                    theme::warning(),
                                );
                            }
                        })
                        .response
                        .on_hover_text(tr(kind.label()));
                    let click = ui.interact(resp.rect, id.with("c"), Sense::click());
                    if click.clicked() {
                        self.add_effect_to_selection(kind);
                    }
                    click.context_menu(|ui| {
                        let key = format!("{kind:?}");
                        let label = if fav {
                            tr("Sık kullanılanlardan çıkar")
                        } else {
                            tr("Sık kullanılanlara ekle")
                        };
                        if ui.button(label).clicked() {
                            if fav {
                                self.prefs.fav_effects.retain(|k| *k != key);
                            } else {
                                self.prefs.fav_effects.push(key);
                            }
                            ui.close();
                        }
                        if ui.button(tr("Seçili kliplere ekle")).clicked() {
                            self.add_effect_to_selection(kind);
                            ui.close();
                        }
                    });
                });
            }
            // Klip animasyonları: üzerine gelince canlı önizleme; klibe sürükleyin veya tıklayıp
            // seçili kliplere uygulayın
            ui.add_space(10.0);
            ui.label(
                RichText::new(icons::label(icons::ANIMATION, tr("Giriş animasyonları"))).strong(),
            );
            let anim_t = ui.input(|i| i.time) as f32;
            let kinds: Vec<AnimationKind> = AnimationKind::ALL
                .into_iter()
                .filter(|k| crate::palette::fuzzy_score(&q, tr(k.label())).is_some())
                .collect();
            tile_grid(ui, kinds.len(), 96.0, |ui, i, w| {
                let kind = kinds[i];
                let id = egui::Id::unique(("anim", kind.label()));
                let resp = ui
                    .dnd_drag_source(id, DragPayload::Animation(kind), |ui| {
                        anim_tile(ui, w, tr(kind.label()), anim_t, |p, canvas| {
                            regina_engine::eval::anim_preview(kind, p, canvas)
                        });
                    })
                    .response
                    .on_hover_text(tr(
                        "Klibe sürükleyin veya seçili kliplere uygulamak için tıklayın",
                    ));
                if ui.interact(resp.rect, id.with("c"), Sense::click()).clicked() {
                    let ids = self.ed.selection.clone();
                    self.apply_clip_animation(&ids, Some(kind), None);
                }
            });
            ui.add_space(6.0);
            ui.label(RichText::new(icons::label(icons::LOOP, tr("Döngü animasyonları"))).strong());
            let loops: Vec<LoopKind> = LoopKind::ALL
                .into_iter()
                .filter(|k| crate::palette::fuzzy_score(&q, tr(k.label())).is_some())
                .collect();
            tile_grid(ui, loops.len(), 96.0, |ui, i, w| {
                let kind = loops[i];
                let id = egui::Id::unique(("loop", kind.label()));
                let resp = ui
                    .dnd_drag_source(id, DragPayload::LoopAnim(kind), |ui| {
                        anim_tile(ui, w, tr(kind.label()), anim_t, |p, canvas| {
                            regina_engine::eval::loop_preview(
                                kind,
                                Time::from_seconds(p as f64 * 1.2),
                                canvas,
                            )
                        });
                    })
                    .response
                    .on_hover_text(tr(
                        "Klibe sürükleyin veya seçili kliplere uygulamak için tıklayın",
                    ));
                if ui.interact(resp.rect, id.with("c"), Sense::click()).clicked() {
                    let ids = self.ed.selection.clone();
                    self.apply_clip_animation(&ids, None, Some(kind));
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Eklentiler (WGSL)")).strong());
                if crate::widgets::icon_small(ui, icons::REFRESH, tr("Yeniden tara")).clicked() {
                    self.refresh_effect_plugins();
                }
                if crate::widgets::icon_small(ui, icons::FOLDER_OPEN, tr("Eklenti klasörünü aç"))
                    .clicked()
                {
                    let dir = ReginaApp::effect_plugin_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    reveal(&dir.join("."));
                }
            });
            let mut add = None;
            for (i, p) in self.effect_plugins.iter().enumerate() {
                let resp = ui
                    .add(
                        egui::Button::new(icons::label(icons::PLUGIN, &p.name))
                            .min_size(vec2(ui.available_width(), 26.0)),
                    )
                    .on_hover_text(if p.description.is_empty() {
                        p.path.display().to_string()
                    } else {
                        p.description.clone()
                    });
                if resp.clicked() {
                    add = Some(i);
                }
            }
            if let Some(i) = add {
                self.add_plugin_to_selection(i);
            }
            for (path, err) in &self.plugin_errors {
                ui.label(
                    RichText::new(format!(
                        "{} {}: {err}",
                        icons::WARNING,
                        path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
                    ))
                    .small()
                    .color(theme::warning()),
                );
            }
            if !self.prefs.effect_presets.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new(tr("Ön ayarlarım")).strong());
                let mut apply = None;
                let mut remove = None;
                for (i, p) in self.prefs.effect_presets.iter().enumerate() {
                    let resp = ui
                        .add(
                            egui::Button::new(format!(
                                "{}  {}  ({})",
                                icons::EFFECT,
                                p.name,
                                p.effects.len()
                            ))
                            .min_size(vec2(ui.available_width(), 28.0)),
                        )
                        .on_hover_text(
                            p.effects
                                .iter()
                                .map(|e| tr(e.kind.label()))
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                    if resp.clicked() {
                        apply = Some(i);
                    }
                    resp.context_menu(|ui| {
                        if ui.button(tr("Sil")).clicked() {
                            remove = Some(i);
                            ui.close();
                        }
                    });
                }
                if let Some(i) = apply {
                    let effects = self.prefs.effect_presets[i].effects.clone();
                    self.apply_effect_preset(&effects);
                }
                if let Some(i) = remove {
                    self.prefs.effect_presets.remove(i);
                    self.prefs.save();
                }
            }
            ui.add_space(10.0);
            ui.label(RichText::new(tr("Düz renk")).strong());
            ui.horizontal_wrapped(|ui| {
                for c in [
                    Color::BLACK,
                    Color::WHITE,
                    Color::rgb(0.1, 0.4, 0.9),
                    Color::rgb(0.9, 0.2, 0.3),
                    Color::rgb(0.1, 0.75, 0.4),
                    Color::rgb(1.0, 0.8, 0.1),
                ] {
                    let id = egui::Id::unique(("color", c.to_rgba8()));
                    let resp = ui
                        .dnd_drag_source(id, DragPayload::Color(c), |ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                            ui.painter().rect(
                                rect,
                                6,
                                crate::widgets::to_color32(c),
                                egui::Stroke::new(1.0, theme::bg_3()),
                                egui::StrokeKind::Inside,
                            );
                        })
                        .response;
                    if ui.interact(resp.rect, id.with("c"), Sense::click()).clicked() {
                        let t = self.ed.playhead;
                        self.drop_payload_at(&DragPayload::Color(c), t);
                    }
                }
            });
        });
    }

    fn shapes_tab(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new(tr("Açıklamalar: ok, kutu, balon, bulanıklaştırma, spot ışığı"))
                .small()
                .color(theme::text_dim()),
        );
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            tile_grid(ui, ShapeKind::ALL.len(), 128.0, |ui, i, w| {
                let kind = ShapeKind::ALL[i];
                {
                    let id = egui::Id::unique(("shape", kind.label()));
                    let icon = match kind {
                        ShapeKind::Rectangle => icons::RECTANGLE,
                        ShapeKind::Ellipse => icons::ELLIPSE,
                        ShapeKind::Arrow => icons::ARROW,
                        ShapeKind::Line => icons::LINE,
                        ShapeKind::Callout => icons::CALLOUT,
                        ShapeKind::BlurRegion => icons::BLUR_REGION,
                        ShapeKind::Spotlight => icons::SPOTLIGHT,
                    };
                    let resp = ui
                        .dnd_drag_source(id, DragPayload::Shape(kind), |ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(w, 56.0), Sense::hover());
                            let p = ui.painter_at(rect);
                            p.rect_filled(rect, 6, theme::bg_2());
                            p.text(
                                rect.center() - vec2(0.0, 8.0),
                                Align2::CENTER_CENTER,
                                icon,
                                FontId::proportional(20.0),
                                theme::clip_shape(),
                            );
                            p.text(
                                rect.center_bottom() - vec2(0.0, 10.0),
                                Align2::CENTER_CENTER,
                                tr(kind.label()),
                                FontId::proportional(11.0),
                                theme::text(),
                            );
                        })
                        .response;
                    if ui.interact(resp.rect, id.with("c"), Sense::click()).clicked() {
                        let t = self.ed.playhead;
                        self.drop_payload_at(&DragPayload::Shape(kind), t);
                    }
                }
            });
        });
    }
}

/// Sabit genişlikli karolar için ızgara: sütun sayısı panel genişliğine göre hesaplanır.
/// Geçişin `k` (0..1) anındaki görünümünü iki renkli dikdörtgenle canlandırır.
fn transition_pictogram(p: &egui::Painter, stage: egui::Rect, kind: TransitionKind, k: f32) {
    let a = theme::clip_video();
    let b = theme::clip_image();
    let w = stage.width();
    let h = stage.height();
    use TransitionKind::*;
    match kind {
        WipeLeft | WipeRight | WipeUp | WipeDown => {
            p.rect_filled(stage, 3, a);
            let r = match kind {
                WipeLeft => {
                    egui::Rect::from_min_max(pos2(stage.right() - w * k, stage.top()), stage.max)
                }
                WipeRight => {
                    egui::Rect::from_min_max(stage.min, pos2(stage.left() + w * k, stage.bottom()))
                }
                WipeUp => {
                    egui::Rect::from_min_max(pos2(stage.left(), stage.bottom() - h * k), stage.max)
                }
                _ => egui::Rect::from_min_max(stage.min, pos2(stage.right(), stage.top() + h * k)),
            };
            p.rect_filled(r, 3, b);
        }
        SlideLeft | SlideRight | PushLeft | PushRight => {
            let dir = if matches!(kind, SlideLeft | PushLeft) { -1.0 } else { 1.0 };
            let pa = stage.translate(vec2(dir * w * k, 0.0));
            let pb = stage.translate(vec2(-dir * w * (1.0 - k), 0.0));
            let clip = p.with_clip_rect(stage);
            if matches!(kind, PushLeft | PushRight) {
                clip.rect_filled(pa, 3, a);
            } else {
                clip.rect_filled(stage, 3, a);
            }
            clip.rect_filled(pb, 3, b);
        }
        CircleOpen => {
            p.rect_filled(stage, 3, a);
            let r = (w * w + h * h).sqrt() * 0.5 * k;
            p.with_clip_rect(stage).circle_filled(stage.center(), r, b);
        }
        ZoomIn => {
            p.rect_filled(stage, 3, a);
            p.rect_filled(egui::Rect::from_center_size(stage.center(), stage.size() * k), 3, b);
        }
        DipToBlack | DipToWhite => {
            let mid = if kind == DipToBlack { Color32::BLACK } else { Color32::WHITE };
            let c = if k < 0.5 {
                theme::mix(a, mid, k * 2.0)
            } else {
                theme::mix(mid, b, (k - 0.5) * 2.0)
            };
            p.rect_filled(stage, 3, c);
        }
        Swirl | Spin => {
            p.rect_filled(stage, 3, if k < 0.5 { a } else { b });
            let ang = k * std::f32::consts::TAU;
            let s = (1.0 - (k - 0.5).abs() * 2.0) * h * 0.45 + 4.0;
            let c = stage.center();
            let pts: Vec<egui::Pos2> = (0..4)
                .map(|i| {
                    let t = ang + i as f32 * std::f32::consts::FRAC_PI_2;
                    c + vec2(t.cos(), t.sin()) * s
                })
                .collect();
            p.add(egui::Shape::convex_polygon(pts, theme::mix(a, b, k), egui::Stroke::NONE));
        }
        PageSlide => {
            p.rect_filled(stage, 3, b);
            let x = stage.left() + w * (1.0 - k);
            let pa = egui::Rect::from_min_max(stage.min, egui::pos2(x, stage.bottom()));
            p.rect_filled(pa, 3, a);
            p.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(x, stage.top()),
                    egui::pos2(x + 4.0, stage.bottom()),
                )
                .intersect(stage),
                0,
                Color32::from_black_alpha(90),
            );
        }
        LightBurst => {
            let base = if k < 0.5 { a } else { b };
            let flash = (k * std::f32::consts::PI).sin().powi(2);
            p.rect_filled(stage, 3, theme::mix(base, Color32::WHITE, flash));
        }
        Glitch => {
            let base = if k < 0.5 { a } else { b };
            p.rect_filled(stage, 3, base);
            let jit = (k * std::f32::consts::PI).sin();
            for i in 0..4 {
                let y = stage.top() + h * (0.15 + 0.22 * i as f32);
                let dx = ((i as f32 * 1.7 + k * 9.0).sin()) * 10.0 * jit;
                p.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(stage.left() + dx, y), vec2(w, 3.0))
                        .intersect(stage),
                    0,
                    theme::mix(a, b, 1.0 - k),
                );
            }
        }
        SlideBlur => {
            p.rect_filled(stage, 3, theme::mix(a, b, k));
            let x = stage.left() + w * (1.0 - k);
            p.rect_filled(
                egui::Rect::from_min_max(egui::pos2(x, stage.top()), stage.max),
                3,
                b.gamma_multiply(0.8),
            );
        }
        _ => {
            // Çapraz geçiş, bulanık vb.: renk karışımı
            p.rect_filled(stage, 3, theme::mix(a, b, k));
        }
    }
}

/// Animasyon karosu: üzerine gelince küçük bir kare animasyonu oynatır.
fn anim_tile(
    ui: &mut Ui,
    w: f32,
    label: &str,
    time: f32,
    state: impl Fn(f32, regina_core::Vec2) -> regina_engine::eval::AnimState,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, 62.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 6, theme::bg_2());
    let stage =
        egui::Rect::from_center_size(pos2(rect.center().x, rect.top() + 24.0), vec2(80.0, 36.0));
    let hovered = ui.rect_contains_pointer(rect);
    let k = if hovered { ((time / 1.2).fract() * 1.3).min(1.0) } else { 1.0 };
    let st = state(k, regina_core::Vec2::new(stage.width(), stage.height()));
    let size = vec2(26.0, 18.0) * st.scale;
    let c = stage.center() + vec2(st.offset.x, st.offset.y);
    let a = st.rotation.to_radians();
    let (s, co) = a.sin_cos();
    let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y)| {
        let v = vec2(x * size.x, y * size.y);
        c + vec2(v.x * co - v.y * s, v.x * s + v.y * co)
    });
    let alpha = st.opacity.clamp(0.0, 1.0);
    let col = theme::accent().gamma_multiply(alpha);
    // Bulanıklık: genişleyen soluk katmanlar
    if st.blur > 0.5 {
        let b = (st.blur / 6.0).min(8.0);
        p.rect_filled(
            egui::Rect::from_center_size(c, size + vec2(b, b) * 2.0),
            6,
            col.gamma_multiply(0.25),
        );
    }
    let wipe = st.wipe.unwrap_or(1.0);
    if wipe < 1.0 {
        let r = egui::Rect::from_center_size(c, size);
        let r =
            egui::Rect::from_min_max(r.min, egui::pos2(r.left() + r.width() * wipe, r.bottom()));
        p.rect_filled(r, 2, col);
    } else {
        p.add(egui::Shape::convex_polygon(corners.to_vec(), col, egui::Stroke::NONE));
    }
    p.text(
        rect.center_bottom() - vec2(0.0, 9.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(10.5),
        theme::text(),
    );
    if hovered {
        ui.ctx().request_repaint();
    }
}

/// Esnek kart ızgarası (Ö29): sütun sayısı = ⌊(genişlik + 8) / (en küçük kart + 8)⌋; kartlar
/// kalan genişliği eşit paylaşır. `add(ui, sıra, kart genişliği)`.
fn tile_grid(ui: &mut Ui, count: usize, min_w: f32, mut add: impl FnMut(&mut Ui, usize, f32)) {
    let gap = 8.0;
    let avail = ui.available_width().max(min_w);
    let cols = (((avail + gap) / (min_w + gap)).floor() as usize).max(1);
    let w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).floor();
    let mut i = 0;
    while i < count {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for j in i..(i + cols).min(count) {
                add(ui, j, w);
            }
        });
        ui.add_space(gap - ui.spacing().item_spacing.y);
        i += cols;
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}

/// Dosyayı Windows Gezgini'nde gösterir.
/// Dosyayı varsayılan uygulamayla açar (konsol penceresi açmadan).
pub fn open_with_default(path: &std::path::Path) {
    // Testlerde dış program (Gezgin, tarayıcı) açılmaz
    if cfg!(test) {
        let _ = path;
        return;
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

pub fn reveal(path: &std::path::Path) {
    // Testlerde dış program (Gezgin, tarayıcı) açılmaz
    if cfg!(test) {
        let _ = path;
        return;
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg("/select,").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        if let Some(dir) = path.parent() {
            let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
        }
    }
}

/// Kütüphane rayı düğmesi: 32×32, 18 px simge; seçiliyken `accent_bg` zemin, dolu simge ve
/// solda 2 px vurgu çubuğu. Ad ipucunda.
fn rail_button(ui: &mut Ui, on: bool, icon: &str, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, label));
    let hovered = resp.hovered();
    let bg = if on {
        Some(theme::accent_bg())
    } else if hovered {
        Some(theme::bg_3())
    } else {
        None
    };
    if let Some(bg) = bg {
        ui.painter().rect_filled(rect, theme::RADIUS_S, bg);
    }
    if on {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(pos2(rect.left() - 4.0, rect.top() + 6.0), vec2(2.0, 20.0)),
            1,
            theme::accent(),
        );
    }
    let family = if on { icons::fill_family() } else { egui::FontFamily::Proportional };
    let color = if on {
        theme::accent()
    } else if hovered {
        theme::text()
    } else {
        theme::text_dim()
    };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, FontId::new(18.0, family), color);
    if resp.has_focus() {
        crate::widgets::focus_ring(ui, rect, theme::RADIUS_S);
    }
    resp.on_hover_text(label)
}

/// `text`'i `max_w` genişliğe sığdırır: önce yazı boyutu en çok %25 küçülür, yine sığmazsa
/// sondan kısaltılıp "…" eklenir.
fn fit_label(p: &egui::Painter, text: &str, size: f32, max_w: f32) -> (String, FontId) {
    let measure = |t: &str, s: f32| {
        p.layout_no_wrap(t.to_owned(), FontId::proportional(s), theme::text()).size().x
    };
    let w = measure(text, size);
    if w <= max_w {
        return (text.to_owned(), FontId::proportional(size));
    }
    let s = (size * max_w / w).max(size * 0.75);
    if measure(text, s) <= max_w {
        return (text.to_owned(), FontId::proportional(s));
    }
    let mut out = String::new();
    for ch in text.chars() {
        let t = format!("{out}{ch}…");
        if measure(&t, s) > max_w {
            break;
        }
        out.push(ch);
    }
    (format!("{out}…"), FontId::proportional(s))
}

/// Efekt kategorileri (ad, simge), kütüphanedeki sırayla.
const EFFECT_CATEGORIES: [(&str, &str); 6] = [
    ("Renk", icons::phosphor::PALETTE),
    ("Bulanıklık ve netlik", icons::phosphor::DROP_HALF),
    ("Stilize", icons::phosphor::MAGIC_WAND),
    ("Işık", icons::phosphor::SUN),
    ("Anahtarlama", icons::phosphor::KEY),
    ("Dönüşüm", icons::phosphor::ARROWS_OUT_CARDINAL),
];

/// Efektin kategorisi (`EFFECT_CATEGORIES` adlarından biri).
fn effect_category(k: EffectKind) -> &'static str {
    use EffectKind::*;
    match k {
        ColorAdjust | Lut | BlackWhite | Sepia | Invert | ColorWheels | Curves | HslSecondary
        | Duotone | ColorIsolate | Posterize => "Renk",
        GaussianBlur | Sharpen | DirectionalBlur | RadialBlur | ZoomBlur => "Bulanıklık ve netlik",
        Vignette | Grain | Pixelate | Glitch | Vhs | ChromaticAberration | EdgeDetect | Plugin => {
            "Stilize"
        }
        LightLeak => "Işık",
        ChromaKey | DifferenceKey => "Anahtarlama",
        CameraShake | Mirror | Tile => "Dönüşüm",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bins_and_queries() {
        let bins = vec!["A".to_string(), "A/B".into(), "A/B/C".into(), "D".into()];
        assert_eq!(child_bins(&bins, ""), vec!["A".to_string(), "D".into()]);
        assert_eq!(child_bins(&bins, "A"), vec!["A/B".to_string()]);
        assert_eq!(child_bins(&bins, "A/B"), vec!["A/B/C".to_string()]);
        let meta = AssetMeta {
            tags: vec!["Röportaj".into(), "dış".into()],
            notes: "iyi çekim".into(),
            ..AssetMeta::default()
        };
        assert!(matches_query("kamera1.mp4", &meta, "#röportaj"));
        assert!(matches_query("kamera1.mp4", &meta, "kamera #dış"));
        assert!(!matches_query("kamera1.mp4", &meta, "#iç"));
        assert!(matches_query("kamera1.mp4", &meta, "çekim"));
    }
}
