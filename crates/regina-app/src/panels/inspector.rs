//! Sağ panel: seçili öğenin özellikleri.

use crate::app::ReginaApp;
use crate::editor::key_of;
use crate::i18n::{tr, trf};
use crate::icons;
use crate::theme;
use crate::widgets::UiExt;
use crate::widgets::{color_edit, icon_small, keyframe_button, row, section, time_drag};
use egui::{RichText, Ui};
use regina_core::time::{format_precise, format_timecode};
use regina_core::*;
use std::ops::RangeInclusive;

enum Action {
    Align(super::canvas_tools::AlignHow),
    CropMode,
    Scenes,
    Silence,
    Reframe,
    Stabilize,
    Track(ClipId),
    ColorSpace(AssetId, Option<ColorSpace>),
    OpenNested,
    Angle(usize),
    Speed(f64),
    Ramp(Option<regina_core::edit::RampPreset>),
    Freeze,
    Normalize,
    NormalizeLufs(f32),
    CaptionStyleAll,
    TrackMask(usize),
    PlanarTrack(ClipId),
    Proxy,
}

pub(super) fn key_tol(fps: Rational) -> Time {
    fps.frame_duration() / 2
}

/// Animasyonlu sayı düzenleyici: keyframe düğmesi + sürüklenebilir değer.
#[allow(clippy::too_many_arguments)]
pub(super) fn anim_f32(
    ui: &mut Ui,
    label: &str,
    a: &mut Animatable<f32>,
    local: Time,
    tol: Time,
    range: RangeInclusive<f32>,
    speed: f32,
    suffix: &str,
    display_mul: f32,
    nav: &mut Option<Time>,
) {
    anim_f32_ex(ui, label, a, local, tol, range, speed, suffix, display_mul, nav, None);
}

/// `anim_f32` + sağ tık menüsünde "Varsayılana sıfırla" için varsayılan değer.
#[allow(clippy::too_many_arguments)]
pub(super) fn anim_f32_ex(
    ui: &mut Ui,
    label: &str,
    a: &mut Animatable<f32>,
    local: Time,
    tol: Time,
    range: RangeInclusive<f32>,
    speed: f32,
    suffix: &str,
    display_mul: f32,
    nav: &mut Option<Time>,
    default: Option<f32>,
) {
    row(ui, label, |ui| {
        let modified = default.is_some_and(|d| a.is_animated() || (a.value - d).abs() > 1e-6);
        if crate::widgets::modified_dot(ui, modified) {
            if let Some(d) = default {
                *a = Animatable::constant(d);
            }
        }
        let key = a.key_near(local, tol);
        let kb = keyframe_button(ui, a.is_animated(), key.is_some());
        if kb.clicked() {
            let alt = ui.input(|i| i.modifiers.alt);
            if alt || !a.is_animated() {
                a.toggle_animation(local);
            } else if let Some(i) = key {
                a.remove_key(i);
            } else {
                let v = a.eval(local);
                a.set_key(local, v);
            }
        }
        let mut v = a.eval(local) * display_mul;
        let lo = *range.start() * display_mul;
        let hi = *range.end() * display_mul;
        let r = ui
            .num(drag_num(ui, &mut v, speed as f64).range(lo..=hi).suffix(suffix).max_decimals(2));
        if r.changed() {
            a.set(local, v / display_mul);
        }
        value_menu_f32(&r, a, local, default);
        let (prev, next) = (a.prev_key_before(local), a.next_key_after(local));
        let animated = a.is_animated();
        key_menu(ui, animated, prev, next, nav, key.map(|i| &mut a.keys[i].interp), label);
    });
}

/// Sayı alanı: ifade yazılabilir (`1920/2`, `+10`, `*2`), Ctrl ile sürükleme 10 kat hızlı,
/// Shift ile hassas.
pub(crate) fn drag_num<'a, N: egui::emath::Numeric>(
    ui: &Ui,
    v: &'a mut N,
    speed: f64,
) -> egui::DragValue<'a> {
    let cur = v.to_f64();
    let fast = ui.input(|i| i.modifiers.command);
    egui::DragValue::new(v)
        .speed(if fast { speed * 10.0 } else { speed })
        .custom_parser(move |s| crate::expr::eval(s, cur))
}

fn value_clip_id() -> egui::Id {
    egui::Id::unique("regina-value-clipboard")
}

/// Değer alanının sağ tık menüsü: sıfırla, keyframe'leri sil, kopyala / yapıştır.
pub(super) fn value_menu_f32(
    r: &egui::Response,
    a: &mut Animatable<f32>,
    local: Time,
    default: Option<f32>,
) {
    r.context_menu(|ui| {
        if let Some(d) = default {
            if ui.button(tr("Varsayılana sıfırla")).clicked() {
                *a = Animatable::constant(d);
                ui.close();
            }
        }
        if a.is_animated() && ui.button(tr("Keyframe'leri sil")).clicked() {
            let v = a.eval(local);
            *a = Animatable::constant(v);
            ui.close();
        }
        if ui.button(tr("Değeri kopyala")).clicked() {
            let v = a.eval(local);
            ui.ctx().copy_text(format!("{v}"));
            ui.data_mut(|d| d.insert_temp(value_clip_id(), [v, f32::NAN]));
            ui.close();
        }
        let stored = ui.data(|d| d.get_temp::<[f32; 2]>(value_clip_id()));
        if let Some([v, _]) = stored {
            if ui.button(tr("Değeri yapıştır")).clicked() {
                a.set(local, v);
                ui.close();
            }
        }
    });
}

pub(super) fn value_menu_vec2(
    r: &egui::Response,
    a: &mut Animatable<Vec2>,
    local: Time,
    default: Option<Vec2>,
) {
    r.context_menu(|ui| {
        if let Some(d) = default {
            if ui.button(tr("Varsayılana sıfırla")).clicked() {
                *a = Animatable::constant(d);
                ui.close();
            }
        }
        if a.is_animated() && ui.button(tr("Keyframe'leri sil")).clicked() {
            let v = a.eval(local);
            *a = Animatable::constant(v);
            ui.close();
        }
        if ui.button(tr("Değeri kopyala")).clicked() {
            let v = a.eval(local);
            ui.ctx().copy_text(format!("{} {}", v.x, v.y));
            ui.data_mut(|d| d.insert_temp(value_clip_id(), [v.x, v.y]));
            ui.close();
        }
        let stored = ui.data(|d| d.get_temp::<[f32; 2]>(value_clip_id()));
        if let Some([x, y]) = stored {
            if ui.button(tr("Değeri yapıştır")).clicked() {
                let v = if y.is_nan() { Vec2::splat(x) } else { Vec2::new(x, y) };
                a.set(local, v);
                ui.close();
            }
        }
    });
}

/// Animasyonlu 2B değer (yüzde gösterimli kesirler için `mul` = 100).
#[allow(clippy::too_many_arguments)]
pub(super) fn anim_vec2(
    ui: &mut Ui,
    label: &str,
    a: &mut Animatable<Vec2>,
    local: Time,
    tol: Time,
    mul: f32,
    nav: &mut Option<Time>,
    id: &str,
) {
    row(ui, label, |ui| {
        let key = a.key_near(local, tol);
        if keyframe_button(ui, a.is_animated(), key.is_some()).clicked() {
            if ui.input(|i| i.modifiers.alt) || !a.is_animated() {
                a.toggle_animation(local);
            } else if let Some(i) = key {
                a.remove_key(i);
            } else {
                let v = a.eval(local);
                a.set_key(local, v);
            }
        }
        let mut v = a.eval(local) * mul;
        let rx = ui.num(drag_num(ui, &mut v.x, 0.5).prefix("X ").max_decimals(1));
        let ry = ui.num(drag_num(ui, &mut v.y, 0.5).prefix("Y ").max_decimals(1));
        if rx.changed() || ry.changed() {
            a.set(local, v / mul);
        }
        value_menu_vec2(&rx, a, local, None);
        value_menu_vec2(&ry, a, local, None);
        let (prev, next) = (a.prev_key_before(local), a.next_key_after(local));
        let animated = a.is_animated();
        key_menu(ui, animated, prev, next, nav, key.map(|i| &mut a.keys[i].interp), id);
    });
}

/// Kaynağın verilen karesini temiz plaka olarak önbelleğe PNG kaydeder.
fn capture_plate(a: &MediaAsset, st: Time, clip: ClipId) -> Result<std::path::PathBuf, String> {
    let mut dec = regina_media::VideoDecoder::open(&a.path, None).map_err(|e| e.to_string())?;
    let f = dec
        .frame_at(st)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| tr("Kare çözülemedi").to_string())?;
    let dir = regina_engine::store::default_cache_dir().join("plates");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{:016x}_{}.png", clip.as_u64(), st.0));
    regina_media::still::save_png(&path, &f).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Efekt parametresini (animasyona saygılı) yazar.
fn set_param(e: &mut Effect, key: &str, local: Time, v: f32) {
    let def = e.kind.params().iter().find(|p| p.key == key).map(|p| p.default).unwrap_or(0.0);
    e.params.entry(key.to_string()).or_insert_with(|| Animatable::constant(def)).set(local, v);
}

/// Lift / gamma / gain tekerlekleri.
pub(super) fn color_wheels_ui(ui: &mut Ui, e: &mut Effect, local: Time) {
    ui.horizontal(|ui| {
        for (name, pre) in [("Lift", "lift"), ("Gamma", "gamma"), ("Gain", "gain")] {
            let keys =
                [format!("{pre}_r"), format!("{pre}_g"), format!("{pre}_b"), format!("{pre}_y")];
            let raw =
                [e.param(&keys[0], local), e.param(&keys[1], local), e.param(&keys[2], local)];
            let mean = (raw[0] + raw[1] + raw[2]) / 3.0;
            let mut rgb = [raw[0] - mean, raw[1] - mean, raw[2] - mean];
            let mut y = e.param(&keys[3], local);
            if crate::color_widgets::color_wheel(ui, tr(name), &mut rgb, &mut y) {
                for (k, v) in keys.iter().take(3).zip(rgb.iter()) {
                    set_param(e, k, local, v + mean);
                }
                set_param(e, &keys[3], local, y);
            }
        }
    });
}

/// Ana + RGB eğrileri.
pub(super) fn curves_ui(ui: &mut Ui, e: &mut Effect, local: Time) {
    let prefixes = ["m", "r", "g", "b"];
    let mut curves = [[0f32; 5]; 4];
    for (k, pre) in prefixes.iter().enumerate() {
        for (i, v) in curves[k].iter_mut().enumerate() {
            *v = e.param(&format!("{pre}{i}"), local);
        }
    }
    let id = egui::Id::unique(("curve-channel", e.id.as_u64()));
    let mut channel = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0);
    if crate::color_widgets::curves_editor(ui, &mut channel, &mut curves) {
        for (k, pre) in prefixes.iter().enumerate() {
            for (i, v) in curves[k].iter().enumerate() {
                let key = format!("{pre}{i}");
                if (e.param(&key, local) - v).abs() > 1e-6 {
                    set_param(e, &key, local, *v);
                }
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id, channel));
}

pub(super) fn keyframe_nav(
    ui: &mut Ui,
    animated: bool,
    prev: Option<Time>,
    next: Option<Time>,
    nav: &mut Option<Time>,
) {
    if !animated {
        return;
    }
    if ui
        .add_enabled_ui(prev.is_some(), |ui| {
            icon_small(ui, icons::PREV_FRAME, tr("Önceki keyframe"))
        })
        .inner
        .clicked()
    {
        *nav = prev;
    }
    if ui
        .add_enabled_ui(next.is_some(), |ui| {
            icon_small(ui, icons::NEXT_FRAME, tr("Sonraki keyframe"))
        })
        .inner
        .clicked()
    {
        *nav = next;
    }
}

/// Keyframe menüsü (Ö8): önceki / sonraki keyframe ve eğri türü satıra eklenmez, tek bir küçük
/// düğmenin açılır menüsünde durur; satır hiçbir genişlikte taşmaz.
pub(super) fn key_menu(
    ui: &mut Ui,
    animated: bool,
    prev: Option<Time>,
    next: Option<Time>,
    nav: &mut Option<Time>,
    interp: Option<&mut Interp>,
    id: &str,
) {
    if !animated {
        return;
    }
    let r = icon_small(ui, icons::MENU, tr("Keyframe: önceki / sonraki, eğri"));
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(
        |ui| {
            ui.horizontal(|ui| {
                keyframe_nav(ui, true, prev, next, nav);
                ui.label(RichText::new(tr("Önceki / sonraki keyframe")).color(theme::text_dim()));
            });
            if let Some(i) = interp {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Eğri")).color(theme::text_dim()));
                    interp_combo(ui, i, id);
                });
            }
        },
    );
}

pub(super) fn interp_combo(ui: &mut Ui, interp: &mut Interp, id: &str) {
    egui::ComboBox::from_id_salt(("interp", id))
        .width(70.0)
        .selected_text(tr(interp.label()))
        .show_ui(ui, |ui| {
            for i in Interp::ALL {
                ui.selectable_value(interp, i, tr(i.label()));
            }
            if *interp != Interp::Hold {
                ui.separator();
                ui.label(RichText::new(tr("Eğriyi düzenle")).small().color(theme::text_dim()));
                crate::widgets::curve_editor(ui, interp);
            }
        });
}

impl ReginaApp {
    pub(crate) fn inspector_ui(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(tid) = self.ed.selected_transition {
                self.transition_inspector(ui, tid);
                return;
            }
            if self.ed.selection.is_empty() {
                self.project_inspector(ui);
                return;
            }
            self.clip_inspector(ui);
        });
    }

    fn transition_inspector(&mut self, ui: &mut Ui, id: TransitionId) {
        let Some(tr0) = self.ed.project.sequence.transition(id).cloned() else { return };
        let mut t = tr0.clone();
        ui.heading(tr("Geçiş"));
        ui.add_space(4.0);
        row(ui, tr("Tür"), |ui| {
            egui::ComboBox::from_id_salt("tr-kind").selected_text(tr(t.kind.label())).show_ui(
                ui,
                |ui| {
                    for k in TransitionKind::ALL {
                        ui.selectable_value(&mut t.kind, k, tr(k.label()));
                    }
                },
            );
        });
        row(ui, tr("Süre"), |ui| {
            time_drag(ui, &mut t.duration, 0.04, 10.0);
        });
        let audio = self
            .ed
            .project
            .sequence
            .tracks()
            .find(|tk| tk.transitions.iter().any(|x| x.id == id))
            .is_some_and(|tk| tk.kind == TrackKind::Audio);
        if audio {
            row(ui, tr("Ses eğrisi"), |ui| {
                egui::ComboBox::from_id_salt("tr-curve")
                    .selected_text(tr(t.audio_curve.label()))
                    .show_ui(ui, |ui| {
                        for k in CrossfadeCurve::ALL {
                            ui.selectable_value(&mut t.audio_curve, k, tr(k.label()));
                        }
                    });
            });
        }
        ui.add_space(8.0);
        if ui.button(icons::label(icons::DELETE, tr("Geçişi sil"))).clicked() {
            self.ed.apply(tr("Geçişi sil"), |p| regina_core::edit::remove_transition(p, id));
            return;
        }
        if t != tr0 {
            self.ed.apply_coalesced(tr("Geçiş"), id.as_u64(), |p| {
                if let Some(x) = p.sequence.transition_mut(id) {
                    *x = t;
                }
                for track in p.sequence.tracks_mut() {
                    regina_core::edit::cleanup_transitions(track);
                }
            });
        }
    }

    /// Şablon hızlı düzenleme paneli (Ö11): metinler, medya yer tutucuları ve tema rengi tek
    /// formda; değişiklikler timeline'daki kliplere uygulanır.
    fn template_panel(&mut self, ui: &mut Ui, info: &TemplateInfo) {
        use regina_core::TemplateFieldKind as K;
        let count = |k: K| info.fields.iter().filter(|f| f.kind == k).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new(icons::TEMPLATE).size(18.0).color(theme::accent()));
            ui.label(RichText::new(&info.name).size(theme::SIZE_HEADING).family(theme::semibold()));
        });
        ui.label(
            RichText::new(crate::i18n::trf(
                "{} metin · {} medya · {} renk",
                &[&count(K::Text), &count(K::Media), &count(K::Accent)],
            ))
            .size(theme::SIZE_SMALL)
            .color(theme::text_dim()),
        );
        ui.separator();
        // Metinler
        if count(K::Text) > 0 {
            ui.label(RichText::new(tr("Metinler")).family(theme::semibold()));
            for f in info.fields.iter().filter(|f| f.kind == K::Text) {
                let cur = f
                    .clips
                    .first()
                    .and_then(|id| self.ed.project.sequence.clip(*id))
                    .and_then(|c| match &c.source {
                        ClipSource::Text(td) => Some(td.text.clone()),
                        _ => None,
                    })
                    .unwrap_or_default();
                let mut v = cur.clone();
                row(ui, &f.label, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut v).desired_width(ui.available_width()));
                });
                if v != cur {
                    let ids = f.clips.clone();
                    let key = ids.first().map(|i| i.as_u64()).unwrap_or(0) ^ 0x5445_4d50;
                    self.ed.apply_coalesced(tr("Şablon metni"), key, |p| {
                        for id in &ids {
                            if let Some(c) = p.sequence.clip_mut(*id) {
                                if let ClipSource::Text(td) = &mut c.source {
                                    td.text = v.clone();
                                }
                            }
                        }
                    });
                }
            }
            ui.add_space(theme::SPACE_4);
        }
        // Medya
        if count(K::Media) > 0 {
            let empty = regina_core::edit::empty_placeholders(&self.ed.project);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Medya")).family(theme::semibold()));
                if !empty.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr("Tümünü doldur…")).clicked() {
                            if let Some(files) = crate::fsdialog::FileDialog::new().pick_files() {
                                self.fill_placeholders(empty.clone(), files);
                            }
                        }
                    });
                }
            });
            for f in info.fields.iter().filter(|f| f.kind == K::Media) {
                for id in &f.clips {
                    let Some(c) = self.ed.project.sequence.clip(*id).cloned() else { continue };
                    let pending = self.pending_fill.iter().any(|(cid, _)| cid == id);
                    let status = if pending {
                        tr("İçe aktarılıyor…").to_string()
                    } else if c.placeholder.is_some() {
                        tr("Boş").to_string()
                    } else {
                        c.name.clone()
                    };
                    ui.horizontal(|ui| {
                        let icon =
                            if c.placeholder.is_some() { icons::IMPORT } else { icons::VIDEO };
                        ui.label(RichText::new(icon).color(if c.placeholder.is_some() {
                            theme::text_faint()
                        } else {
                            theme::accent()
                        }));
                        if ui
                            .add(egui::Button::new(&f.label).frame(false))
                            .on_hover_text(tr("Timeline'da seç"))
                            .clicked()
                        {
                            self.ed.select_only(*id);
                        }
                        ui.label(
                            RichText::new(status).size(theme::SIZE_SMALL).color(theme::text_dim()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let label = if c.placeholder.is_some() {
                                tr("Medya seç…")
                            } else {
                                tr("Değiştir…")
                            };
                            if ui.button(label).clicked() {
                                if let Some(path) = crate::fsdialog::FileDialog::new().pick_file() {
                                    self.fill_placeholders(vec![*id], vec![path]);
                                }
                            }
                        });
                    });
                }
            }
            ui.add_space(theme::SPACE_4);
        }
        // Görünüm
        if count(K::Accent) > 0 {
            ui.label(RichText::new(tr("Görünüm")).family(theme::semibold()));
            for f in info.fields.iter().filter(|f| f.kind == K::Accent) {
                let Some(cur) = crate::templates::accent_of(&self.ed.project, &f.clips) else {
                    continue;
                };
                let mut v = cur;
                row(ui, &f.label, |ui| {
                    crate::widgets::color_edit(ui, &mut v);
                });
                if v != cur {
                    let ids = f.clips.clone();
                    let key = ids.first().map(|i| i.as_u64()).unwrap_or(0) ^ 0x4143_4345;
                    self.ed.apply_coalesced(tr("Tema rengi"), key, |p| {
                        crate::templates::apply_accent(p, &ids, v);
                    });
                }
            }
            ui.add_space(theme::SPACE_4);
        }
        ui.separator();
        ui.label(
            RichText::new(tr("Bir alanın adına tıklayınca timeline'da ilgili klip seçilir."))
                .size(theme::SIZE_SMALL)
                .color(theme::text_dim()),
        );
        if ui.button(tr("Tam düzenlemeye geç")).clicked() {
            self.template_panel_hidden = true;
        }
    }

    fn project_inspector(&mut self, ui: &mut Ui) {
        if let Some(info) = self.ed.project.template.clone() {
            if !self.template_panel_hidden {
                self.template_panel(ui, &info);
                return;
            }
        }
        let s = self.ed.project.settings.clone();
        ui.heading(tr("Proje"));
        ui.add_space(4.0);
        egui::Grid::new("project-info").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(RichText::new(tr("Ad")).color(theme::text_dim()));
            ui.label(&self.ed.project.name);
            ui.end_row();
            ui.label(RichText::new(tr("Çözünürlük")).color(theme::text_dim()));
            ui.label(format!("{} × {}", s.width, s.height));
            ui.end_row();
            ui.label(RichText::new(tr("Kare hızı")).color(theme::text_dim()));
            ui.label(format!("{} fps", s.fps));
            ui.end_row();
            ui.label(RichText::new(tr("Süre")).color(theme::text_dim()));
            ui.label(format_timecode(self.ed.duration(), s.fps));
            ui.end_row();
            ui.label(RichText::new(tr("Klip")).color(theme::text_dim()));
            ui.label(format!("{}", self.ed.project.sequence.all_clips().count()));
            ui.end_row();
        });
        ui.add_space(6.0);
        if ui.button(tr("Proje ayarları…")).clicked() {
            self.open_project_settings();
        }
        ui.add_space(theme::SPACE_5);
        // Track seviyeleri Ses mikseri panelinde (burada kopyası yok: dar panelde taşıyordu)
        if ui.button(icons::label(icons::MIXER, tr("Ses mikserini aç"))).clicked() {
            if let Some(d) = self.dock.as_mut() {
                crate::dock::focus_tab(d, crate::dock::Tab::Mixer);
            }
        }
        ui.add_space(theme::SPACE_5);
        for tip in [
            tr("Bir klip seçtiğinizde özellikleri burada görünür."),
            tr("Kütüphaneden medyayı timeline'a sürükleyin."),
            tr("Ctrl+Shift+P ile bütün komutlara ulaşın."),
        ] {
            ui.label(RichText::new(tip).size(theme::SIZE_SMALL).color(theme::text_dim()));
        }
    }

    fn clip_inspector(&mut self, ui: &mut Ui) {
        let id = self.ed.selection[0];
        let Some(orig) = self.ed.project.sequence.clip(id).cloned() else { return };
        let mut c = orig.clone();
        // Bölüm açık / kapalı durumları klip türüne göre hatırlanır
        crate::widgets::set_section_context(
            ui,
            match &c.source {
                ClipSource::Media { stream: MediaStream::Audio, .. } => 1,
                ClipSource::Media { .. } => 2,
                ClipSource::Text(_) => 3,
                ClipSource::Color(_) => 4,
                ClipSource::Shape(_) => 5,
                ClipSource::Nested { .. } => 6,
                ClipSource::Adjustment => 7,
            },
        );
        let kind_ctx = match &c.source {
            ClipSource::Media { stream: MediaStream::Audio, .. } => 1,
            ClipSource::Media { .. } => 2,
            ClipSource::Text(_) => 3,
            ClipSource::Color(_) => 4,
            ClipSource::Shape(_) => 5,
            ClipSource::Nested { .. } => 6,
            ClipSource::Adjustment => 7,
        };
        let fps = self.ed.fps();
        let tol = key_tol(fps);
        let local = (self.ed.playhead - c.start).clamp_to(Time::ZERO, c.duration);
        let mut actions: Vec<Action> = Vec::new();
        let mut nav: Option<Time> = None;
        let asset = c.asset().and_then(|a| self.ed.project.asset(a).cloned());

        if self.ed.selection.len() > 1 {
            egui::Frame::new().fill(theme::accent_dim()).corner_radius(4).inner_margin(6).show(
                ui,
                |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {} — {}",
                            self.ed.selection.len(),
                            tr("klip seçili"),
                            tr("burada değiştirdiğiniz ayar hepsine uygulanır")
                        ))
                        .small(),
                    );
                },
            );
        }
        // Başlık
        ui.horizontal(|ui| {
            let icon = match &c.source {
                ClipSource::Media { stream: MediaStream::Audio, .. } => icons::AUDIO,
                ClipSource::Media { .. } => icons::VIDEO,
                ClipSource::Text(_) => icons::TEXT,
                ClipSource::Color(_) => icons::SOLID_COLOR,
                ClipSource::Shape(_) => icons::SHAPE,
                ClipSource::Nested { stream: MediaStream::Audio, .. } => icons::NESTED_AUDIO,
                ClipSource::Nested { .. } => icons::NESTED,
                ClipSource::Adjustment => icons::ADJUSTMENT,
            };
            ui.label(RichText::new(icon).size(20.0).color(theme::accent()));
            ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(f32::INFINITY))
                .accessible_name(tr("Klip adı"));
        });
        egui::Grid::new("clip-info").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            ui.label(RichText::new(tr("Başlangıç")).color(theme::text_dim()));
            ui.label(format_timecode(c.start, fps));
            ui.end_row();
            ui.label(RichText::new(tr("Süre")).color(theme::text_dim()));
            ui.label(format_precise(c.duration));
            ui.end_row();
            if let Some(a) = &asset {
                ui.label(RichText::new(tr("Kaynak")).color(theme::text_dim()));
                ui.label(RichText::new(&a.name).small())
                    .on_hover_text(a.path.display().to_string());
                ui.end_row();
                ui.label(RichText::new(tr("Kaynak giriş")).color(theme::text_dim()));
                ui.label(format_precise(c.source_in));
                ui.end_row();
                if a.has_video() {
                    let l = ui.label(RichText::new(tr("Renk uzayı")).color(theme::text_dim()));
                    let cur = self.ed.project.meta(a.id).color_space;
                    let mut sel = cur;
                    egui::ComboBox::from_id_salt("asset-colorspace")
                        .selected_text(tr(cur.unwrap_or_default().label()))
                        .show_ui(ui, |ui| {
                            for cs in ColorSpace::ALL {
                                let v = if cs == ColorSpace::Rec709 { None } else { Some(cs) };
                                ui.selectable_value(&mut sel, v, tr(cs.label()));
                            }
                        })
                        .response
                        .labelled_by(l.id);
                    if sel != cur {
                        actions.push(Action::ColorSpace(a.id, sel));
                    }
                    ui.end_row();
                }
            }
        });
        if asset.as_ref().is_some_and(|a| a.missing) {
            ui.colored_label(theme::danger(), icons::label(icons::WARNING, tr("Kayıp medya")));
        }
        ui.separator();
        // Üst sekmeler (Ö32): bu klip türünde bölümü olan sekmeler; arama bütün sekmelerde arar
        let mut tabs = crate::widgets::seen_tabs(ui, kind_ctx);
        if tabs.is_empty() {
            tabs = crate::widgets::InspectorTab::ALL.to_vec();
        }
        if !tabs.contains(&self.insp_tab) {
            self.insp_tab = tabs[0];
        }
        let opts: Vec<(crate::widgets::InspectorTab, &str)> =
            tabs.iter().map(|t| (*t, t.label())).collect();
        crate::widgets::segmented(ui, &mut self.insp_tab, &opts);
        ui.add(
            egui::TextEdit::singleline(&mut self.insp_search)
                .hint_text(icons::label(icons::SEARCH, tr("Özellik ara")))
                .desired_width(ui.available_width()),
        )
        .accessible_name(tr("Özellik ara"));
        crate::widgets::set_section_filter(ui, self.insp_tab, &self.insp_search);
        let tools_tab = self.insp_tab == crate::widgets::InspectorTab::Tools
            || !self.insp_search.trim().is_empty();
        ui.add_space(theme::SPACE_2);

        // ---- İçeriğe özel bölümler ----
        match &mut c.source {
            ClipSource::Text(td) => {
                section(ui, tr("Metin"), true, |ui| self.text_section(ui, td));
                let on_caption_track = self
                    .ed
                    .project
                    .sequence
                    .track_of_clip(id)
                    .is_some_and(|t| t.name == crate::subtitles::SUBTITLE_TRACK);
                if on_caption_track
                    && ui
                        .button(tr("Bu stili tüm altyazılara uygula"))
                        .on_hover_text(tr("Yazı tipi, renk, kontur, arka plan ve konum tüm altyazılara kopyalanır"))
                        .clicked()
                {
                    actions.push(Action::CaptionStyleAll);
                }
            }
            ClipSource::Shape(sd) => {
                section(ui, tr("Şekil"), true, |ui| shape_section(ui, sd));
            }
            ClipSource::Color(col) => {
                section(ui, tr("Renk"), true, |ui| {
                    row(ui, tr("Renk"), |ui| {
                        color_edit(ui, col);
                    });
                });
            }
            ClipSource::Nested { sequence, angle, .. } => {
                let sid = *sequence;
                let inner = self
                    .ed
                    .project
                    .sequence_by_id(sid)
                    .map(|s| (s.name.clone(), s.video_tracks.len()));
                let title = if angle.is_some() { tr("Multicam") } else { tr("İç içe sekans") };
                section(ui, title, true, |ui| {
                    if let Some((name, n)) = &inner {
                        ui.label(RichText::new(icons::label(icons::SEQUENCE, name)).strong());
                        if let Some(cur) = *angle {
                            ui.label(
                                RichText::new(tr("Açı (oynatma kafasından itibaren keser · 1–9)"))
                                    .small()
                                    .color(theme::text_dim()),
                            );
                            ui.horizontal_wrapped(|ui| {
                                for i in 0..*n {
                                    if ui.selectable_label(cur == i, format!("{}", i + 1)).clicked()
                                    {
                                        actions.push(Action::Angle(i));
                                    }
                                }
                            });
                        }
                    } else {
                        ui.colored_label(theme::danger(), tr("Sekans bulunamadı"));
                    }
                    if ui.button(tr("Sekansı aç")).clicked() {
                        actions.push(Action::OpenNested);
                    }
                });
            }
            ClipSource::Adjustment => {
                ui.label(
                    RichText::new(tr(
                        "Ayarlama katmanı: efektler ve maskeler altındaki tüm görüntüye uygulanır",
                    ))
                    .small()
                    .color(theme::text_dim()),
                );
            }
            _ => {}
        }

        // ---- Görüntü ----
        if c.is_visual() {
            let mut tactions = Vec::new();
            let cropping = self.crop_mode.as_ref().is_some_and(|(cid, _)| *cid == c.id);
            super::transform_ui::transform_section(
                ui,
                &mut c,
                local,
                tol,
                &mut nav,
                &self.ed.project,
                self.ed.selection.len(),
                &mut tactions,
            );
            super::transform_ui::crop_section(
                ui,
                &mut c,
                local,
                tol,
                &mut nav,
                &self.ed.project,
                cropping,
                &mut tactions,
            );
            for ta in tactions {
                actions.push(match ta {
                    super::transform_ui::TransformAction::Align(h) => Action::Align(h),
                    super::transform_ui::TransformAction::CropMode => Action::CropMode,
                });
            }
            section(ui, tr("Görünüm"), true, |ui| {
                anim_f32(
                    ui,
                    tr("Opaklık"),
                    &mut c.opacity,
                    local,
                    tol,
                    0.0..=1.0,
                    0.5,
                    " %",
                    100.0,
                    &mut nav,
                );
                row(ui, tr("Karışım modu"), |ui| {
                    egui::ComboBox::from_id_salt("blend")
                        .selected_text(tr(c.blend.label()))
                        .show_ui(ui, |ui| {
                            for b in BlendMode::ALL {
                                ui.selectable_value(&mut c.blend, b, tr(b.label()));
                            }
                        });
                });
                row(ui, tr("Giriş solması"), |ui| {
                    time_drag(ui, &mut c.fade_in, 0.0, c.duration.as_seconds() / 2.0);
                });
                row(ui, tr("Çıkış solması"), |ui| {
                    time_drag(ui, &mut c.fade_out, 0.0, c.duration.as_seconds() / 2.0);
                });
            });
            style_section(ui, &mut c, local, tol, &mut nav, &self.ed.project);
            let animated = c.anim_in.is_some() || c.anim_out.is_some() || c.anim_loop.is_some();
            section(ui, tr("Animasyon"), animated, |ui| {
                anim_row(ui, tr("Giriş animasyonu"), &mut c.anim_in, "anim-in");
                anim_row(ui, tr("Çıkış animasyonu"), &mut c.anim_out, "anim-out");
                loop_row(ui, &mut c.anim_loop);
            });
        }

        // ---- Hız ----
        if matches!(c.source, ClipSource::Media { .. })
            && asset.as_ref().is_some_and(|a| a.kind != MediaKind::Image)
        {
            section(ui, tr("Hız"), false, |ui| {
                let mut sp = if c.is_freeze() { 1.0 } else { c.speed };
                row(ui, tr("Hız"), |ui| {
                    let r = ui.add(
                        egui::Slider::new(&mut sp, 0.1..=10.0)
                            .logarithmic(true)
                            .suffix("×")
                            .max_decimals(2),
                    );
                    if r.changed() {
                        actions.push(Action::Speed(sp));
                    }
                });
                ui.horizontal(|ui| {
                    for v in [0.25, 0.5, 1.0, 1.5, 2.0, 4.0] {
                        if ui.small_button(format!("{v}×")).clicked() {
                            actions.push(Action::Speed(v));
                        }
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new(tr("Hız rampası")).color(theme::text_dim()));
                ui.horizontal_wrapped(|ui| {
                    for p in regina_core::edit::RampPreset::ALL {
                        if ui.small_button(tr(p.label())).clicked() {
                            actions.push(Action::Ramp(Some(p)));
                        }
                    }
                    if c.speed_ramp.is_some() && ui.small_button(tr("Rampayı kaldır")).clicked() {
                        actions.push(Action::Ramp(None));
                    }
                });
                if let Some(r) = &mut c.speed_ramp {
                    anim_f32(
                        ui,
                        tr("Rampa hızı"),
                        r,
                        local,
                        tol,
                        0.05..=10.0,
                        0.01,
                        "×",
                        1.0,
                        &mut nav,
                    );
                }
                ui.checkbox(&mut c.reverse, tr("Ters oynat"));
                if c.is_audio() || c.link.is_some() {
                    ui.checkbox(&mut c.preserve_pitch, tr("Perdeyi koru"));
                }
                if c.is_visual()
                    && ui.button(icons::label(icons::FREEZE, tr("Kare dondur"))).clicked()
                {
                    actions.push(Action::Freeze);
                }
            });
        }

        // ---- Maskeler ----
        if c.is_visual() {
            let mut pen: Option<usize> = None;
            section(ui, tr("Maskeler"), !c.masks.is_empty(), |ui| {
                let mut remove = None;
                for (i, m) in c.masks.iter_mut().enumerate() {
                    ui.push_id(("mask", i), |ui| {
                        egui::Frame::new()
                            .fill(theme::bg_2())
                            .corner_radius(5)
                            .inner_margin(6)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_id_salt("mask-kind")
                                        .selected_text(tr(m.kind.label()))
                                        .width(100.0)
                                        .show_ui(ui, |ui| {
                                            for k in MaskKind::ALL {
                                                if ui
                                                    .selectable_label(m.kind == k, tr(k.label()))
                                                    .clicked()
                                                    && m.kind != k
                                                {
                                                    let keep = (
                                                        m.center.clone(),
                                                        m.size.clone(),
                                                        m.feather,
                                                        m.invert,
                                                    );
                                                    *m = Mask::new(k);
                                                    (m.center, m.size, m.feather, m.invert) = keep;
                                                }
                                            }
                                        })
                                        .response
                                        .accessible_name(tr("Maske türü"));
                                    ui.checkbox(&mut m.invert, tr("Ters çevir"));
                                    if icon_small(ui, icons::DELETE, tr("Maskeyi sil")).clicked() {
                                        remove = Some(i);
                                    }
                                });
                                anim_vec2(
                                    ui,
                                    tr("Merkez"),
                                    &mut m.center,
                                    local,
                                    tol,
                                    100.0,
                                    &mut nav,
                                    "mask-c",
                                );
                                anim_vec2(
                                    ui,
                                    tr("Boyut"),
                                    &mut m.size,
                                    local,
                                    tol,
                                    100.0,
                                    &mut nav,
                                    "mask-s",
                                );
                                row(ui, tr("Döndürme"), |ui| {
                                    ui.num(
                                        egui::DragValue::new(&mut m.rotation)
                                            .speed(0.5)
                                            .suffix("°")
                                            .max_decimals(1),
                                    );
                                });
                                row(ui, tr("Yumuşatma"), |ui| {
                                    ui.add(
                                        egui::Slider::new(&mut m.feather, 0.0..=300.0)
                                            .suffix(" px"),
                                    );
                                });
                                row(ui, tr("Opaklık"), |ui| {
                                    ui.add(egui::Slider::new(&mut m.opacity, 0.0..=1.0));
                                });
                                row(ui, tr("Genişlet / daralt"), |ui| {
                                    ui.add(
                                        egui::Slider::new(&mut m.expand, -200.0..=200.0)
                                            .suffix(" px"),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    if ui
                                        .button(icons::label(icons::PEN, tr("Kalem ile çiz")))
                                        .on_hover_text(tr("Önizlemede tıklayarak bezier maske çizin; sürükleme eğri tutamacı çeker, Esc bitirir"))
                                        .clicked()
                                    {
                                        m.kind = MaskKind::Bezier;
                                        m.points.clear();
                                        m.handles.clear();
                                        pen = Some(i);
                                    }
                                    if ui
                                        .button(icons::label(icons::TRACK, tr("Maskeyi takip et")))
                                        .on_hover_text(tr("Maskenin kapladığı bölge klibin kendi görüntüsünde izlenir; merkez keyframe'leri oluşturulur"))
                                        .clicked()
                                    {
                                        actions.push(Action::TrackMask(i));
                                    }
                                });
                                if m.kind == MaskKind::Bezier {
                                    ui.label(
                                        RichText::new(tr("Noktaları ve tutamaçları önizlemede sürükleyin (Alt: köşe)"))
                                            .small()
                                            .color(theme::text_dim()),
                                    );
                                }
                                if m.kind == MaskKind::Polygon {
                                    row(ui, tr("Noktalar"), |ui| {
                                        ui.label(format!("{}", m.points.len()));
                                        if ui
                                            .small_button("+")
                                            .on_hover_text(tr("Nokta ekle"))
                                            .clicked()
                                        {
                                            let n = m.points.len();
                                            let a = m.points[n - 1];
                                            let b = m.points[0];
                                            m.points.push((a + b) * 0.5 + Vec2::new(0.02, 0.02));
                                        }
                                        if m.points.len() > 3
                                            && icon_small(ui, icons::MINUS, tr("Son noktayı sil"))
                                                .clicked()
                                        {
                                            m.points.pop();
                                        }
                                    });
                                    ui.label(
                                        RichText::new(tr("Noktaları önizlemede sürükleyin"))
                                            .small()
                                            .color(theme::text_dim()),
                                    );
                                }
                            });
                    });
                    ui.add_space(3.0);
                }
                if let Some(i) = remove {
                    c.masks.remove(i);
                }
                ui.horizontal_wrapped(|ui| {
                    for k in MaskKind::ALL {
                        if ui.button(format!("+ {}", tr(k.label()))).clicked() {
                            c.masks.push(Mask::new(k));
                        }
                    }
                });
            });
            if let Some(i) = pen {
                self.pen_mask = Some((c.id, i));
            }
        }

        // ---- Görüntü sabitleme ----
        let video_media =
            asset.as_ref().is_some_and(|a| a.kind == MediaKind::Video) && c.is_visual();
        let job = self.analysis.as_ref().filter(|j| j.clip() == id);
        if video_media {
            section(ui, tr("Görüntü sabitleme"), c.stabilize.is_some(), |ui| {
                match job {
                    Some(j)
                        if matches!(j.kind, crate::analysis::AnalysisKind::Stabilize { .. }) =>
                    {
                        ui.add(egui::ProgressBar::new(j.progress.fraction()).show_percentage());
                        if ui.button(tr("İptal")).clicked() {
                            j.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    _ => {
                        let label = if c.stabilize.is_some() {
                            tr("Yeniden analiz et")
                        } else {
                            tr("Analiz et ve sabitle")
                        };
                        if ui
                            .add_enabled(self.analysis.is_none(), egui::Button::new(label))
                            .clicked()
                        {
                            actions.push(Action::Stabilize);
                        }
                    }
                }
                let mut remove = false;
                if let Some(s) = &mut c.stabilize {
                    ui.checkbox(&mut s.enabled, tr("Etkin"));
                    row(ui, tr("Yakınlaştır"), |ui| {
                        ui.add(egui::Slider::new(&mut s.zoom, 1.0..=1.5).max_decimals(2));
                    });
                    ui.label(
                        RichText::new(format!("{} {}", s.samples.len(), tr("kare analiz edildi")))
                            .small()
                            .color(theme::text_dim()),
                    );
                    remove = ui.button(tr("Sabitlemeyi kaldır")).clicked();
                }
                if remove {
                    c.stabilize = None;
                }
            });
        }

        // ---- Akıllı araçlar ----
        let media_clip = asset.is_some() && !c.reverse && c.speed_ramp.is_none();
        if media_clip {
            section(ui, tr("Akıllı araçlar"), false, |ui| {
                let busy = self.analysis.is_some();
                if let Some(j) = job.filter(|j| {
                    matches!(
                        j.kind,
                        crate::analysis::AnalysisKind::Scenes { .. }
                            | crate::analysis::AnalysisKind::Silence { .. }
                            | crate::analysis::AnalysisKind::Reframe { .. }
                    )
                }) {
                    ui.add(egui::ProgressBar::new(j.progress.fraction()).show_percentage());
                    if ui.button(tr("İptal")).clicked() {
                        j.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }
                if video_media {
                    row(ui, tr("Hassasiyet"), |ui| {
                        ui.add(egui::Slider::new(&mut self.smart_opts.sensitivity, 0.0..=1.0));
                    });
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr("Sahneleri algıla ve böl")))
                        .clicked()
                    {
                        actions.push(Action::Scenes);
                    }
                    let canvas = self.ed.project.settings.size();
                    let content_aspect = asset
                        .as_ref()
                        .and_then(|a| a.video.as_ref())
                        .map(|v| {
                            let (w, h) = v.display_size();
                            w as f32 / h.max(1) as f32
                        })
                        .unwrap_or(1.0);
                    if content_aspect > canvas.x / canvas.y + 0.05
                        && ui
                            .add_enabled(!busy, egui::Button::new(tr("Otomatik yeniden çerçevele")))
                            .on_hover_text(tr(
                                "Görüntüdeki ilgi merkezini izleyerek klibi dar tuvalde kaydırır",
                            ))
                            .clicked()
                    {
                        actions.push(Action::Reframe);
                    }
                }
                if asset.as_ref().is_some_and(|a| a.has_audio()) {
                    ui.separator();
                    row(ui, tr("Sessizlik eşiği"), |ui| {
                        ui.add(
                            egui::Slider::new(&mut self.smart_opts.silence_db, -70.0..=-15.0)
                                .suffix(" dB"),
                        );
                    });
                    row(ui, tr("En kısa sessizlik"), |ui| {
                        ui.add(
                            egui::Slider::new(&mut self.smart_opts.silence_min, 0.2..=3.0)
                                .suffix(" sn"),
                        );
                    });
                    if ui.add_enabled(!busy, egui::Button::new(tr("Sessizlikleri kes"))).clicked() {
                        actions.push(Action::Silence);
                    }
                }
            });
        }

        // ---- Hareket takibi ----
        if c.is_visual() {
            section(ui, tr("Hareket takibi"), false, |ui| {
                let targets =
                    crate::analysis::track_targets(&self.ed.project, id, self.ed.playhead);
                match job {
                    Some(j)
                        if matches!(
                            j.kind,
                            crate::analysis::AnalysisKind::Track { .. }
                                | crate::analysis::AnalysisKind::PlanarTrack { .. }
                                | crate::analysis::AnalysisKind::MaskTrack { .. }
                        ) =>
                    {
                        ui.add(egui::ProgressBar::new(j.progress.fraction()).show_percentage());
                        if ui.button(tr("İptal")).clicked() {
                            j.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    _ if targets.is_empty() => {
                        ui.label(
                            RichText::new(tr(
                                "Oynatma kafasında, bu klibin altında bir video klibi yok",
                            ))
                            .small()
                            .color(theme::text_dim()),
                        );
                    }
                    _ => {
                        ui.label(
                            RichText::new(tr("Bu klibin kapladığı bölge alttaki videoda izlenir; konum keyframe'leri oluşturulur"))
                                .small()
                                .color(theme::text_dim()),
                        );
                        let key = egui::Id::unique(("track-target", id.as_u64()));
                        let mut sel = ui
                            .data(|d| d.get_temp::<ClipId>(key))
                            .filter(|s| targets.iter().any(|(t, _)| t == s))
                            .unwrap_or(targets[0].0);
                        let name = targets
                            .iter()
                            .find(|(t, _)| *t == sel)
                            .map(|(_, n)| n.clone())
                            .unwrap_or_default();
                        egui::ComboBox::from_id_salt("track-target")
                            .selected_text(name)
                            .show_ui(ui, |ui| {
                                for (t, n) in &targets {
                                    ui.selectable_value(&mut sel, *t, n);
                                }
                            })
                            .response
                            .accessible_name(tr("İzlenecek video"));
                        ui.data_mut(|d| d.insert_temp(key, sel));
                        if ui
                            .add_enabled(
                                self.analysis.is_none(),
                                egui::Button::new(tr("Takip et (ileri)")),
                            )
                            .clicked()
                        {
                            actions.push(Action::Track(sel));
                        }
                        if ui
                            .add_enabled(
                                self.analysis.is_none(),
                                egui::Button::new(tr("Düzlemsel takip (4 köşe)")),
                            )
                            .on_hover_text(tr(
                                "Köşe sabitleme noktaları alttaki videoda izlenir; ekran, tabela gibi düz yüzeylere görüntü yerleştirmek için",
                            ))
                            .clicked()
                        {
                            actions.push(Action::PlanarTrack(sel));
                        }
                    }
                }
            });
        }

        // ---- Efektler ----
        if c.is_visual() {
            section(ui, tr("Efektler"), !c.effects.is_empty(), |ui| {
                let mut remove = None;
                let mut swap = None;
                let mut reorder: Option<(usize, usize)> = None;
                if !c.effects.is_empty() {
                    ui.checkbox(&mut c.effects_after_transform, tr("Dönüşümden sonra uygula"))
                        .on_hover_text(tr(
                            "Efektler konum, ölçek, döndürme ve kırpmadan sonra ekran uzayında uygulanır (ör. bulanıklık gölgeyi de etkiler)",
                        ));
                }
                ui.horizontal(|ui| {
                    if !c.effects.is_empty()
                        && ui
                            .small_button(icons::label(icons::COPY, tr("Efektleri kopyala")))
                            .clicked()
                    {
                        self.effect_clipboard = c.effects.clone();
                        self.toasts.info(trf("{} efekt kopyalandı", &[&c.effects.len()]));
                    }
                    if !self.effect_clipboard.is_empty()
                        && ui
                            .small_button(icons::label(icons::PASTE, tr("Efektleri yapıştır")))
                            .clicked()
                    {
                        for e in &self.effect_clipboard {
                            c.effects.push(Effect { id: EffectId::new(), ..e.clone() });
                        }
                    }
                });
                let n = c.effects.len();
                let plate_time =
                    c.source_time_at(self.ed.playhead.clamp_to(c.start, c.end() - Time(1)));
                let clip_id = c.id;
                for (i, e) in c.effects.iter_mut().enumerate() {
                    ui.push_id(e.id.as_u64(), |ui| {
                        let fold_id = egui::Id::unique(("fx-folded", e.id.as_u64()));
                        let mut folded = ui.data(|d| d.get_temp::<bool>(fold_id)).unwrap_or(false);
                        let fr = egui::Frame::new().fill(theme::bg_2()).corner_radius(5).inner_margin(6).show(
                            ui,
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.dnd_drag_source(egui::Id::unique(("fx-drag", e.id.as_u64())), i, |ui| {
                                        ui.label(RichText::new(icons::DRAG_HANDLE).color(theme::text_dim()))
                                            .on_hover_text(tr("Sürükleyerek sıralayın"));
                                    });
                                    let fold_icon = if folded { icons::NEXT_FRAME } else { icons::MOVE_DOWN };
                                    if icon_small(ui, fold_icon, tr("Daralt / genişlet")).clicked() {
                                        folded = !folded;
                                    }
                                    ui.checkbox(
                                        &mut e.enabled,
                                        RichText::new(match (&e.kind, &e.resource) {
                                            (EffectKind::Plugin, Some(p)) => self
                                                .effect_plugins
                                                .iter()
                                                .find(|x| &x.path == p)
                                                .map(|x| icons::label(icons::PLUGIN, &x.name))
                                                .unwrap_or_else(|| icons::label(icons::PLUGIN, &p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())),
                                            (k, _) => tr(k.label()).to_string(),
                                        })
                                        .strong(),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if icon_small(ui, icons::CLOSE, tr("Kaldır")).clicked() {
                                                remove = Some(i);
                                            }
                                            if i + 1 < n
                                                && icon_small(ui, icons::MOVE_DOWN, tr("Aşağı taşı"))
                                                    .clicked()
                                            {
                                                swap = Some((i, i + 1));
                                            }
                                            if i > 0
                                                && icon_small(ui, icons::MOVE_UP, tr("Yukarı taşı"))
                                                    .clicked()
                                            {
                                                swap = Some((i, i - 1));
                                            }
                                            if icon_small(ui, icons::RESET, tr("Sıfırla")).clicked() {
                                                e.reset();
                                            }
                                        },
                                    );
                                });
                                if folded {
                                    return;
                                }
                                if e.kind.needs_plate() {
                                    let name = e
                                        .resource
                                        .as_ref()
                                        .and_then(|p| p.file_name())
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_else(|| tr("Temiz plaka seçilmedi").to_string());
                                    ui.label(RichText::new(name).small());
                                    ui.horizontal(|ui| {
                                        let can = asset.as_ref().is_some_and(|a| a.kind == MediaKind::Video && !a.missing);
                                        if ui
                                            .add_enabled(can, egui::Button::new(tr("Bu kareyi temiz plaka yap")))
                                            .on_hover_text(tr("Öznenin olmadığı, yalnızca arka planın göründüğü bir karede kullanın"))
                                            .clicked()
                                        {
                                            if let Some(a) = &asset {
                                                match capture_plate(a, plate_time, clip_id) {
                                                    Ok(p) => e.resource = Some(p),
                                                    Err(err) => self.toasts.warn(err),
                                                }
                                            }
                                        }
                                        if ui.button(tr("Görsel seç…")).clicked() {
                                            if let Some(p) = crate::fsdialog::FileDialog::new().add_filter("PNG / JPEG", &["png", "jpg", "jpeg"]).pick_file() {
                                                e.resource = Some(p);
                                            }
                                        }
                                    });
                                }
                                if e.kind.needs_resource() {
                                    ui.horizontal(|ui| {
                                        let name = e
                                            .resource
                                            .as_ref()
                                            .and_then(|p| p.file_name())
                                            .map(|n| n.to_string_lossy().to_string())
                                            .unwrap_or_else(|| tr("Dosya seçilmedi").to_string());
                                        ui.label(RichText::new(name).small());
                                        if ui.button(tr("LUT seç…")).clicked() {
                                            if let Some(p) = crate::fsdialog::FileDialog::new()
                                                .add_filter("LUT", &["cube"])
                                                .pick_file()
                                            {
                                                e.resource = Some(p);
                                            }
                                        }
                                    });
                                }
                                let custom = matches!(e.kind, EffectKind::ColorWheels | EffectKind::Curves);
                                if e.kind == EffectKind::ColorWheels {
                                    color_wheels_ui(ui, e, local);
                                }
                                if e.kind == EffectKind::Curves {
                                    curves_ui(ui, e, local);
                                }
                                if e.kind == EffectKind::Plugin {
                                    let manifest = e
                                        .resource
                                        .as_ref()
                                        .and_then(|p| self.effect_plugins.iter().find(|x| &x.path == p))
                                        .cloned();
                                    match manifest {
                                        Some(m) => {
                                            for prm in &m.params {
                                                let a = e
                                                    .params
                                                    .entry(prm.key.clone())
                                                    .or_insert_with(|| Animatable::constant(prm.default));
                                                anim_f32(
                                                    ui,
                                                    &prm.label,
                                                    a,
                                                    local,
                                                    tol,
                                                    prm.min..=prm.max,
                                                    (prm.max - prm.min) / 200.0,
                                                    "",
                                                    1.0,
                                                    &mut nav,
                                                );
                                            }
                                        }
                                        None => {
                                            ui.colored_label(theme::warning(), tr("Eklenti bulunamadı veya hatalı"));
                                        }
                                    }
                                }
                                let mut sliders = |ui: &mut Ui| {
                                    for p in e.kind.params() {
                                        let a = e
                                            .params
                                            .entry(p.key.to_string())
                                            .or_insert_with(|| Animatable::constant(p.default));
                                        let sp = (p.max - p.min) / 200.0;
                                        anim_f32(
                                            ui,
                                            tr(p.label),
                                            a,
                                            local,
                                            tol,
                                            p.min..=p.max,
                                            sp,
                                            "",
                                            1.0,
                                            &mut nav,
                                        );
                                    }
                                };
                                if custom {
                                    egui::CollapsingHeader::new(tr("Sayısal değerler"))
                                        .default_open(false)
                                        .show(ui, |ui| sliders(ui));
                                } else {
                                    sliders(ui);
                                }
                                if e.kind == EffectKind::Duotone {
                                    for (label, pre) in [("Koyu ton", "dark"), ("Açık ton", "light")] {
                                        row(ui, tr(label), |ui| {
                                            let k = |c: &str| format!("{pre}_{c}");
                                            let mut col = Color::rgb(
                                                e.param(&k("r"), local),
                                                e.param(&k("g"), local),
                                                e.param(&k("b"), local),
                                            );
                                            if color_edit(ui, &mut col).changed() {
                                                for (c, v) in [("r", col.r), ("g", col.g), ("b", col.b)] {
                                                    e.params.insert(k(c), Animatable::constant(v));
                                                }
                                            }
                                        });
                                    }
                                }
                                if e.kind == EffectKind::ChromaKey {
                                    row(ui, tr("Anahtar renk"), |ui| {
                                        let mut col = Color::rgb(
                                            e.param("key_r", local),
                                            e.param("key_g", local),
                                            e.param("key_b", local),
                                        );
                                        if color_edit(ui, &mut col).changed() {
                                            e.params.insert(
                                                "key_r".into(),
                                                Animatable::constant(col.r),
                                            );
                                            e.params.insert(
                                                "key_g".into(),
                                                Animatable::constant(col.g),
                                            );
                                            e.params.insert(
                                                "key_b".into(),
                                                Animatable::constant(col.b),
                                            );
                                        }
                                    });
                                }
                            },
                        );
                        ui.data_mut(|d| d.insert_temp(fold_id, folded));
                        // Sürükle-bırak hedefi: üzerine bırakılan efekt buraya taşınır
                        if fr.response.dnd_hover_payload::<usize>().is_some() {
                            ui.painter().rect_stroke(
                                fr.response.rect,
                                5,
                                egui::Stroke::new(2.0, theme::accent()),
                                egui::StrokeKind::Outside,
                            );
                        }
                        if let Some(from) = fr.response.dnd_release_payload::<usize>() {
                            reorder = Some((*from, i));
                        }
                    });
                    ui.add_space(4.0);
                }
                if let Some(i) = remove {
                    c.effects.remove(i);
                }
                if let Some((a, b)) = swap {
                    c.effects.swap(a, b);
                }
                if let Some((from, to)) = reorder {
                    if from != to && from < c.effects.len() && to < c.effects.len() {
                        let e = c.effects.remove(from);
                        c.effects.insert(to, e);
                    }
                }
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("add-effect")
                        .selected_text(format!("+ {}", tr("Efekt ekle")))
                        .show_ui(ui, |ui| {
                            for k in EffectKind::ALL {
                                if ui.selectable_label(false, tr(k.label())).clicked() {
                                    c.effects.push(Effect::new(k));
                                }
                            }
                        })
                        .response
                        .accessible_name(tr("Efekt ekle"));
                    if !c.effects.is_empty()
                        && ui
                            .button(icons::label(icons::SAVE, tr("Ön ayar olarak kaydet")))
                            .on_hover_text(tr(
                                "Bu efekt yığınını adlandırıp Efektler sekmesine ekler",
                            ))
                            .clicked()
                    {
                        self.preset_prompt = Some((c.effects.clone(), String::new()));
                    }
                });
            });
        }

        // ---- İmleç efektleri ----
        if asset.as_ref().is_some_and(|a| a.cursor_track.is_some()) && c.is_visual() {
            section(ui, tr("İmleç efektleri"), true, |ui| {
                let mut on = c.cursor_fx.is_some();
                if ui.checkbox(&mut on, tr("Etkin")).changed() {
                    c.cursor_fx = if on { Some(CursorFx::default()) } else { None };
                }
                if let Some(fx) = &mut c.cursor_fx {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut fx.highlight, tr("Vurgu"));
                        color_edit(ui, &mut fx.highlight_color);
                    });
                    row(ui, tr("Yarıçap"), |ui| {
                        ui.add(egui::Slider::new(&mut fx.highlight_radius, 8.0..=120.0));
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut fx.click_rings, tr("Tıklama halkaları"));
                        color_edit(ui, &mut fx.ring_color);
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut fx.spotlight, tr("Spot ışığı"));
                        ui.add(egui::Slider::new(&mut fx.spotlight_dim, 0.0..=1.0));
                    });
                }
            });
        }

        // ---- Ses ----
        if c.is_audio() {
            section(ui, tr("Ses"), true, |ui| {
                anim_f32(
                    ui,
                    tr("Ses seviyesi"),
                    &mut c.volume_db,
                    local,
                    tol,
                    -60.0..=12.0,
                    0.2,
                    " dB",
                    1.0,
                    &mut nav,
                );
                ui.checkbox(&mut c.muted, tr("Sessiz"));
                row(ui, tr("Giriş solması"), |ui| {
                    time_drag(ui, &mut c.fade_in, 0.0, c.duration.as_seconds() / 2.0);
                });
                row(ui, tr("Çıkış solması"), |ui| {
                    time_drag(ui, &mut c.fade_out, 0.0, c.duration.as_seconds() / 2.0);
                });
                row(ui, tr("Normalleştirme"), |ui| {
                    ui.label(format!("{:+.1} dB", c.normalize_gain_db));
                    if ui.button(tr("Normalleştir")).clicked() {
                        actions.push(Action::Normalize);
                    }
                    if c.normalize_gain_db != 0.0
                        && icon_small(ui, icons::CLOSE, tr("Normalleştirmeyi kaldır")).clicked()
                    {
                        c.normalize_gain_db = 0.0;
                    }
                });
                row(ui, tr("Gürültü azaltma"), |ui| {
                    ui.add(egui::Slider::new(&mut c.denoise, 0.0..=1.0));
                });
                ui.checkbox(&mut c.duck_target, tr("Otomatik kısma hedefi (müzik)")).on_hover_text(
                    tr("Başka bir ses (konuşma) çalarken bu klibin sesi otomatik olarak kısılır"),
                );
                ui.separator();
                row(ui, tr("Klip kazancı"), |ui| {
                    ui.num(
                        egui::DragValue::new(&mut c.clip_gain_db)
                            .range(-48.0..=24.0)
                            .speed(0.1)
                            .suffix(" dB"),
                    )
                    .on_hover_text(tr("Seviye otomasyonundan bağımsız, ondan önce uygulanır"));
                    ui.menu_button(tr("Eşitle…"), |ui| {
                        ui.label(
                            RichText::new(tr("Klip sesini bu ses yüksekliğine normalleştir"))
                                .color(theme::text_dim()),
                        );
                        for target in [-14.0f32, -16.0, -23.0] {
                            if ui.button(format!("{target:.0} LUFS")).clicked() {
                                actions.push(Action::NormalizeLufs(target));
                                ui.close();
                            }
                        }
                    });
                });
                row(ui, tr("Pan"), |ui| {
                    ui.add(egui::Slider::new(&mut c.audio_pan, -1.0..=1.0).max_decimals(2));
                });
                row(ui, tr("Kanallar"), |ui| {
                    egui::ComboBox::from_id_salt("channel-map")
                        .selected_text(tr(c.channel_map.label()))
                        .show_ui(ui, |ui| {
                            for m in ChannelMap::ALL {
                                ui.selectable_value(&mut c.channel_map, m, tr(m.label()));
                            }
                        });
                    ui.checkbox(&mut c.invert_phase, tr("Fazı ters çevir"));
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Klip ses efektleri")).color(theme::text_dim()));
                    if ui
                        .small_button(tr("Konuşmayı iyileştir"))
                        .on_hover_text(tr(
                            "Uğultu giderme, spektral gürültü azaltma, EQ, kompresör, de-esser ve limitör zincirini ekler",
                        ))
                        .clicked()
                    {
                        c.audio_effects.extend(AudioEffectKind::voice_chain());
                    }
                });
                let plugins = self.mixer.plugins.clone();
                super::mixer::effects_ui(ui, &mut c.audio_effects, c.id.as_u64(), &plugins);
            });
        }

        crate::widgets::clear_section_filter(ui);
        // Medya araçları "Araçlar" sekmesinde (Ö33)
        if let Some(a) = &asset {
            if tools_tab && a.kind == MediaKind::Video && c.is_visual() {
                ui.add_space(6.0);
                let has_proxy = self.store.proxy(a.id).is_some();
                if !has_proxy && ui.button(tr("Proxy oluştur (hızlı düzenleme)")).clicked() {
                    actions.push(Action::Proxy);
                }
            }
        }

        // ---- Uygula ----
        if c != orig {
            let others: Vec<ClipId> = self.ed.selection.clone();
            self.ed.apply_coalesced(tr("Özellikleri düzenle"), key_of(id, "inspector"), |p| {
                if others.len() > 1 {
                    regina_core::edit::propagate_changes(p, &orig, &c, &others);
                }
                if let Some(cm) = p.sequence.clip_mut(id) {
                    *cm = c;
                }
                regina_core::edit::normalize(p);
            });
        }
        for a in actions {
            match a {
                Action::Scenes => self.start_scene_detect(id),
                Action::Silence => self.start_silence_cut(id),
                Action::Reframe => self.start_reframe(id),
                Action::Stabilize => self.start_stabilize(id),
                Action::Track(target) => self.start_track(id, target),
                Action::ColorSpace(aid, cs) => {
                    self.ed.apply(tr("Renk uzayı"), |p| {
                        let mut m = p.meta(aid);
                        m.color_space = cs;
                        p.set_meta(aid, m);
                        Ok(())
                    });
                }
                Action::OpenNested => self.open_nested(id),
                Action::Angle(i) => self.switch_angle_at_playhead(i),
                Action::Speed(v) => {
                    self.ed.apply_coalesced(tr("Hız"), key_of(id, "speed"), |p| {
                        let _ = regina_core::edit::set_clip_speed(p, id, v);
                    });
                }
                Action::Ramp(preset) => {
                    self.ed.apply(tr("Hız rampası"), |p| {
                        regina_core::edit::set_speed_ramp(p, id, preset)
                    });
                }
                Action::Freeze => self.freeze_frame(),
                Action::Align(h) => self.align_selection(h),
                Action::CropMode => self.toggle_crop_mode(),
                Action::Normalize => self.normalize_selection(),
                Action::NormalizeLufs(target) => self.normalize_clip_loudness(id, target),
                Action::CaptionStyleAll => self.apply_caption_style_to_all(id),
                Action::TrackMask(i) => self.start_mask_track(id, i),
                Action::PlanarTrack(target) => self.start_planar_track(id, target),
                Action::Proxy => {
                    if let Some(a) = &asset {
                        self.store.make_proxy(a);
                        self.toasts.info(tr("Proxy oluşturuluyor…"));
                    }
                }
            }
        }
        if let Some(t) = nav {
            if let Some(cl) = self.ed.project.sequence.clip(id) {
                let at = cl.start + t;
                self.seek(at, false);
            }
        }
    }

    fn text_section(&mut self, ui: &mut Ui, td: &mut TextData) {
        let resp = ui
            .add(
                egui::TextEdit::multiline(&mut td.text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            )
            .accessible_name(tr("Metin"));
        if self.focus_text_edit {
            resp.request_focus();
            self.focus_text_edit = false;
        }
        row(ui, tr("Yazı tipi"), |ui| {
            let families = self.font_families();
            egui::ComboBox::from_id_salt("font")
                .selected_text(&td.font_family)
                .height(320.0)
                .show_ui(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.font_filter)
                            .hint_text(icons::label(icons::SEARCH, tr("Ara"))),
                    )
                    .accessible_name(tr("Yazı tipi ara"));
                    let f = self.font_filter.to_lowercase();
                    for name in ["Sans", "Serif", "Mono"]
                        .iter()
                        .map(|s| s.to_string())
                        .chain(families.iter().cloned())
                    {
                        if !f.is_empty() && !name.to_lowercase().contains(&f) {
                            continue;
                        }
                        if ui.selectable_label(td.font_family == name, &name).clicked() {
                            td.font_family = name;
                        }
                    }
                });
        });
        row(ui, tr("Boyut"), |ui| {
            ui.num(
                egui::DragValue::new(&mut td.font_size).range(6.0..=600.0).speed(0.5).suffix(" px"),
            );
        });
        row(ui, tr("Renk"), |ui| {
            color_edit(ui, &mut td.color);
            ui.toggle_value(&mut td.bold, RichText::new(icons::BOLD).size(15.0))
                .on_hover_text(tr("Kalın"))
                .accessible_name(tr("Kalın"));
            ui.toggle_value(&mut td.italic, RichText::new(icons::ITALIC).size(15.0))
                .on_hover_text(tr("İtalik"))
                .accessible_name(tr("İtalik"));
        });
        row(ui, tr("Hizalama"), |ui| {
            for (a, icon, tip) in [
                (TextAlign::Left, icons::ALIGN_TEXT_LEFT, tr("Sola hizala")),
                (TextAlign::Center, icons::ALIGN_TEXT_CENTER, tr("Ortala")),
                (TextAlign::Right, icons::ALIGN_TEXT_RIGHT, tr("Sağa hizala")),
            ] {
                ui.selectable_value(&mut td.align, a, RichText::new(icon).size(15.0))
                    .on_hover_text(tip)
                    .accessible_name(tip);
            }
        });
        row(ui, tr("Satır aralığı"), |ui| {
            ui.num(egui::DragValue::new(&mut td.line_height).range(0.6..=3.0).speed(0.01));
        });
        row(ui, tr("Harf aralığı"), |ui| {
            ui.num(egui::DragValue::new(&mut td.letter_spacing).range(-20.0..=100.0).speed(0.2));
        });
        row(ui, tr("Kaydırma"), |ui| {
            let mut on = td.wrap_width.is_some();
            if ui.checkbox(&mut on, "").changed() {
                td.wrap_width = if on { Some(1200.0) } else { None };
            }
            if let Some(w) = &mut td.wrap_width {
                ui.num(egui::DragValue::new(w).range(50.0..=8000.0).suffix(" px"));
            }
        });
        // Kontur
        let mut has = td.outline.is_some();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut has, tr("Kontur")).changed() {
                td.outline =
                    if has { Some(TextOutline { color: Color::BLACK, width: 6.0 }) } else { None };
            }
            if let Some(o) = &mut td.outline {
                color_edit(ui, &mut o.color);
                ui.num(
                    egui::DragValue::new(&mut o.width).range(0.5..=60.0).speed(0.2).suffix(" px"),
                );
            }
        });
        let mut has = td.shadow.is_some();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut has, tr("Gölge")).changed() {
                td.shadow = if has {
                    Some(TextShadow {
                        color: Color::rgba(0.0, 0.0, 0.0, 0.6),
                        offset: Vec2::new(4.0, 4.0),
                        blur: 8.0,
                    })
                } else {
                    None
                };
            }
            if let Some(s) = &mut td.shadow {
                color_edit(ui, &mut s.color);
                ui.num(egui::DragValue::new(&mut s.offset.x).speed(0.2).prefix("X "));
                ui.num(egui::DragValue::new(&mut s.offset.y).speed(0.2).prefix("Y "));
            }
        });
        if let Some(s) = &mut td.shadow {
            row(ui, tr("Yumuşaklık"), |ui| {
                ui.num(egui::DragValue::new(&mut s.blur).range(0.0..=80.0).speed(0.2));
            });
        }
        let mut has = td.background.is_some();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut has, tr("Arka plan")).changed() {
                td.background = if has {
                    Some(TextBackground {
                        color: Color::rgba(0.0, 0.0, 0.0, 0.7),
                        padding: 18.0,
                        radius: 10.0,
                    })
                } else {
                    None
                };
            }
            if let Some(b) = &mut td.background {
                color_edit(ui, &mut b.color);
                ui.num(
                    egui::DragValue::new(&mut b.padding)
                        .range(0.0..=200.0)
                        .speed(0.3)
                        .prefix(format!("{} ", tr("İç boşluk"))),
                );
                ui.num(
                    egui::DragValue::new(&mut b.radius)
                        .range(0.0..=200.0)
                        .speed(0.3)
                        .prefix(format!("{} ", tr("Köşe"))),
                );
            }
        });
        text_extras(ui, td);
    }

    fn font_families(&mut self) -> Vec<String> {
        if self.fonts.is_none() {
            self.fonts = Some(regina_render::text::font_families());
        }
        self.fonts.clone().unwrap_or_default()
    }
}

fn anim_row(ui: &mut Ui, label: &str, anim: &mut Option<ClipAnimation>, id: &str) {
    row(ui, label, |ui| {
        let current = anim.map(|a| tr(a.kind.label())).unwrap_or(tr("Yok"));
        egui::ComboBox::from_id_salt(id).selected_text(current).width(110.0).show_ui(ui, |ui| {
            if ui.selectable_label(anim.is_none(), tr("Yok")).clicked() {
                *anim = None;
            }
            for k in AnimationKind::ALL {
                let sel = anim.is_some_and(|a| a.kind == k);
                if ui.selectable_label(sel, tr(k.label())).clicked() {
                    let d = anim.map(|a| a.duration).unwrap_or(Time::from_millis(600));
                    *anim = Some(ClipAnimation { kind: k, duration: d });
                }
            }
        });
        if let Some(a) = anim {
            time_drag(ui, &mut a.duration, 0.05, 10.0);
        }
    });
}

/// Metin: degrade, eğri, harf animasyonu, karaoke ve stil aralıkları.
fn text_extras(ui: &mut Ui, td: &mut TextData) {
    let mut has = td.gradient.is_some();
    ui.horizontal(|ui| {
        if ui.checkbox(&mut has, tr("Degrade dolgu")).changed() {
            td.gradient = has.then(TextGradient::default);
        }
        if let Some(g) = &mut td.gradient {
            color_edit(ui, &mut g.start);
            color_edit(ui, &mut g.end);
            ui.num(egui::DragValue::new(&mut g.angle).range(-360.0..=360.0).suffix("°"));
        }
    });
    row(ui, tr("Eğri (yay)"), |ui| {
        ui.add(egui::Slider::new(&mut td.arc, -300.0..=300.0).suffix("°").max_decimals(0))
            .on_hover_text(tr("Metni bir yay üzerine yerleştirir: artı yukarı kemer, eksi aşağı"));
    });
    row(ui, tr("Harf animasyonu"), |ui| {
        let cur = td.char_anim.map(|a| tr(a.kind.label())).unwrap_or(tr("Yok"));
        egui::ComboBox::from_id_salt("char-anim").selected_text(cur).width(110.0).show_ui(
            ui,
            |ui| {
                if ui.selectable_label(td.char_anim.is_none(), tr("Yok")).clicked() {
                    td.char_anim = None;
                }
                for k in CharAnimKind::ALL {
                    let sel = td.char_anim.is_some_and(|a| a.kind == k);
                    if ui.selectable_label(sel, tr(k.label())).clicked() {
                        let base = td.char_anim.unwrap_or_default();
                        td.char_anim = Some(CharAnimation { kind: k, ..base });
                    }
                }
            },
        );
    });
    if let Some(ca) = &mut td.char_anim {
        row(ui, tr("Birim"), |ui| {
            ui.selectable_value(&mut ca.unit, CharAnimUnit::Letter, tr("Harf harf"));
            ui.selectable_value(&mut ca.unit, CharAnimUnit::Word, tr("Kelime kelime"));
        });
        row(ui, tr("Gecikme / süre"), |ui| {
            ui.num(
                egui::DragValue::new(&mut ca.stagger).range(0.0..=2.0).speed(0.005).suffix(" sn"),
            );
            ui.num(
                egui::DragValue::new(&mut ca.duration).range(0.02..=5.0).speed(0.01).suffix(" sn"),
            );
        });
    }
    let mut kar = td.karaoke.is_some();
    ui.horizontal(|ui| {
        if ui
            .checkbox(&mut kar, tr("Karaoke vurgusu"))
            .on_hover_text(tr("Kelimeler klip boyunca sırayla vurgu rengine boyanır"))
            .changed()
        {
            td.karaoke = kar.then(|| Color::rgb(1.0, 0.85, 0.2));
        }
        if let Some(k) = &mut td.karaoke {
            color_edit(ui, k);
        }
    });
    // Stil aralıkları
    ui.label(RichText::new(tr("Stil aralıkları (karakter sırası)")).color(theme::text_dim()));
    let n = td.text.chars().count();
    let mut remove = None;
    for (i, sp) in td.spans.iter_mut().enumerate() {
        ui.push_id(("span", i), |ui| {
            ui.horizontal(|ui| {
                ui.num(egui::DragValue::new(&mut sp.start).range(0..=n));
                ui.label("–");
                ui.num(egui::DragValue::new(&mut sp.end).range(0..=n));
                let mut has_col = sp.color.is_some();
                if ui.checkbox(&mut has_col, "").on_hover_text(tr("Renk")).changed() {
                    sp.color = has_col.then(|| Color::rgb(1.0, 0.8, 0.2));
                }
                if let Some(c) = &mut sp.color {
                    color_edit(ui, c);
                }
                let mut b = sp.bold.unwrap_or(false);
                if ui.toggle_value(&mut b, RichText::new("B").strong()).changed() {
                    sp.bold = Some(b);
                }
                let mut it = sp.italic.unwrap_or(false);
                if ui.toggle_value(&mut it, RichText::new("I").italics()).changed() {
                    sp.italic = Some(it);
                }
                if icon_small(ui, icons::CLOSE, tr("Kaldır")).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        td.spans.remove(i);
    }
    if ui.small_button(format!("+ {}", tr("Stil aralığı (son kelime)"))).clicked() {
        let chars: Vec<char> = td.text.chars().collect();
        let end = chars.len();
        let mut start = end;
        while start > 0 && !chars[start - 1].is_whitespace() {
            start -= 1;
        }
        td.spans.push(TextSpan {
            start,
            end,
            color: Some(Color::rgb(1.0, 0.8, 0.2)),
            bold: None,
            italic: None,
        });
    }
}

fn loop_row(ui: &mut Ui, anim: &mut Option<LoopAnimation>) {
    row(ui, tr("Döngü animasyonu"), |ui| {
        let current = anim.map(|a| tr(a.kind.label())).unwrap_or(tr("Yok"));
        egui::ComboBox::from_id_salt("anim-loop").selected_text(current).width(110.0).show_ui(
            ui,
            |ui| {
                if ui.selectable_label(anim.is_none(), tr("Yok")).clicked() {
                    *anim = None;
                }
                for k in LoopKind::ALL {
                    let sel = anim.is_some_and(|a| a.kind == k);
                    if ui.selectable_label(sel, tr(k.label())).clicked() {
                        *anim = Some(
                            anim.map_or(LoopAnimation::new(k), |a| LoopAnimation { kind: k, ..a }),
                        );
                    }
                }
            },
        );
    });
    if let Some(a) = anim {
        row(ui, tr("Döngü süresi"), |ui| {
            time_drag(ui, &mut a.period, 0.05, 20.0);
        });
        row(ui, tr("Şiddet"), |ui| {
            ui.add(egui::Slider::new(&mut a.amount, 0.0..=2.0).max_decimals(2));
        });
    }
}

/// Gölge, dış ışıma ve arka plan dolgusu.
fn style_section(
    ui: &mut Ui,
    c: &mut Clip,
    local: Time,
    tol: Time,
    nav: &mut Option<Time>,
    project: &Project,
) {
    let open = c.shadow.is_some() || c.glow.is_some() || c.background.is_some();
    section(ui, tr("Stil"), open, |ui| {
        let mut has = c.shadow.is_some();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut has, icons::label(icons::SHADOW, tr("Gölge"))).changed() {
                c.shadow = has.then(DropShadow::default);
            }
            if let Some(s) = &mut c.shadow {
                color_edit(ui, &mut s.color);
            }
        });
        if let Some(s) = &mut c.shadow {
            anim_f32(
                ui,
                tr("Gölge opaklığı"),
                &mut s.opacity,
                local,
                tol,
                0.0..=1.0,
                0.5,
                " %",
                100.0,
                nav,
            );
            anim_f32(
                ui,
                tr("Gölge açısı"),
                &mut s.angle,
                local,
                tol,
                -360.0..=360.0,
                1.0,
                "°",
                1.0,
                nav,
            );
            anim_f32(
                ui,
                tr("Gölge uzaklığı"),
                &mut s.distance,
                local,
                tol,
                0.0..=500.0,
                0.5,
                " px",
                1.0,
                nav,
            );
            anim_f32(
                ui,
                tr("Gölge yumuşaklığı"),
                &mut s.softness,
                local,
                tol,
                0.0..=200.0,
                0.5,
                " px",
                1.0,
                nav,
            );
        }
        ui.separator();
        let mut has = c.glow.is_some();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut has, icons::label(icons::GLOW, tr("Dış ışıma"))).changed() {
                c.glow = has.then(Glow::default);
            }
            if let Some(g) = &mut c.glow {
                color_edit(ui, &mut g.color);
            }
        });
        if let Some(g) = &mut c.glow {
            anim_f32(
                ui,
                tr("Işıma yarıçapı"),
                &mut g.radius,
                local,
                tol,
                0.0..=200.0,
                0.5,
                " px",
                1.0,
                nav,
            );
            anim_f32(
                ui,
                tr("Işıma gücü"),
                &mut g.strength,
                local,
                tol,
                0.0..=2.0,
                0.5,
                " %",
                100.0,
                nav,
            );
        }
        ui.separator();
        row(ui, icons::label(icons::BACKGROUND, tr("Arka plan dolgusu")).as_str(), |ui| {
            let current = c.background.as_ref().map(|b| tr(b.label())).unwrap_or(tr("Yok"));
            egui::ComboBox::from_id_salt("bg-fill").selected_text(current).width(120.0).show_ui(
                ui,
                |ui| {
                    if ui.selectable_label(c.background.is_none(), tr("Yok")).clicked() {
                        c.background = None;
                    }
                    let is = |b: &Option<BackgroundFill>, k: u8| {
                        matches!(
                            (b, k),
                            (Some(BackgroundFill::Blur { .. }), 0)
                                | (Some(BackgroundFill::Color(_)), 1)
                                | (Some(BackgroundFill::Image(_)), 2)
                        )
                    };
                    if ui.selectable_label(is(&c.background, 0), tr("Bulanık kopya")).clicked() {
                        c.background = Some(BackgroundFill::blur());
                    }
                    if ui.selectable_label(is(&c.background, 1), tr("Düz renk")).clicked() {
                        c.background = Some(BackgroundFill::Color(Color::rgb(0.1, 0.1, 0.12)));
                    }
                    let first_image =
                        project.media.iter().find(|a| a.kind == MediaKind::Image).map(|a| a.id);
                    if let Some(img) = first_image {
                        if ui.selectable_label(is(&c.background, 2), tr("Görsel")).clicked() {
                            c.background = Some(BackgroundFill::Image(img));
                        }
                    }
                },
            );
        });
        match &mut c.background {
            Some(BackgroundFill::Blur { amount, dim }) => {
                row(ui, tr("Bulanıklık"), |ui| {
                    ui.add(egui::Slider::new(amount, 0.0..=1.0).max_decimals(2));
                });
                row(ui, tr("Karartma"), |ui| {
                    ui.add(egui::Slider::new(dim, 0.0..=1.0).max_decimals(2));
                });
            }
            Some(BackgroundFill::Color(col)) => {
                row(ui, tr("Renk"), |ui| {
                    color_edit(ui, col);
                });
            }
            Some(BackgroundFill::Image(id)) => {
                row(ui, tr("Görsel"), |ui| {
                    let name =
                        project.asset(*id).map(|a| a.name.clone()).unwrap_or_else(|| "?".into());
                    egui::ComboBox::from_id_salt("bg-image").selected_text(name).show_ui(
                        ui,
                        |ui| {
                            for a in project.media.iter().filter(|a| a.kind == MediaKind::Image) {
                                ui.selectable_value(id, a.id, &a.name);
                            }
                        },
                    );
                });
            }
            None => {}
        }
        if c.background.is_some() {
            ui.label(
                RichText::new(tr("Dolgu, klip tuvali doldurmadığında arkada görünür"))
                    .small()
                    .color(theme::text_dim()),
            );
        }
    });
}

fn shape_section(ui: &mut Ui, sd: &mut ShapeData) {
    row(ui, tr("Tür"), |ui| {
        egui::ComboBox::from_id_salt("shape-kind").selected_text(tr(sd.kind.label())).show_ui(
            ui,
            |ui| {
                for k in ShapeKind::ALL {
                    ui.selectable_value(&mut sd.kind, k, tr(k.label()));
                }
            },
        );
    });
    row(ui, tr("Boyut"), |ui| {
        ui.num(egui::DragValue::new(&mut sd.size.x).range(4.0..=8000.0).prefix("G ").suffix(" px"));
        if !matches!(sd.kind, ShapeKind::Arrow | ShapeKind::Line) {
            ui.num(
                egui::DragValue::new(&mut sd.size.y).range(4.0..=8000.0).prefix("Y ").suffix(" px"),
            );
        }
    });
    match sd.kind {
        ShapeKind::BlurRegion => {
            row(ui, tr("Bulanıklık"), |ui| {
                ui.add(egui::Slider::new(&mut sd.strength, 1.0..=64.0));
            });
            row(ui, tr("Köşe"), |ui| {
                ui.num(egui::DragValue::new(&mut sd.corner_radius).range(0.0..=500.0));
            });
        }
        ShapeKind::Spotlight => {
            row(ui, tr("Karartma"), |ui| {
                ui.add(egui::Slider::new(&mut sd.strength, 0.0..=1.0));
            });
            row(ui, tr("Köşe"), |ui| {
                ui.num(egui::DragValue::new(&mut sd.corner_radius).range(0.0..=500.0));
            });
        }
        _ => {
            if !matches!(sd.kind, ShapeKind::Arrow | ShapeKind::Line) {
                let mut has = sd.fill.is_some();
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut has, tr("Dolgu")).changed() {
                        sd.fill = if has { Some(Color::rgba(1.0, 1.0, 1.0, 0.9)) } else { None };
                    }
                    if let Some(f) = &mut sd.fill {
                        color_edit(ui, f);
                    }
                });
                row(ui, tr("Köşe"), |ui| {
                    ui.num(egui::DragValue::new(&mut sd.corner_radius).range(0.0..=500.0));
                });
            }
            let mut has = sd.stroke.is_some();
            ui.horizontal(|ui| {
                if ui.checkbox(&mut has, tr("Çizgi")).changed() {
                    sd.stroke = if has {
                        Some(TextOutline { color: Color::rgb(1.0, 0.25, 0.2), width: 8.0 })
                    } else {
                        None
                    };
                }
                if let Some(s) = &mut sd.stroke {
                    color_edit(ui, &mut s.color);
                    ui.num(egui::DragValue::new(&mut s.width).range(0.5..=100.0).suffix(" px"));
                }
            });
            if sd.kind == ShapeKind::Callout {
                ui.add(
                    egui::TextEdit::multiline(&mut sd.text)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                )
                .accessible_name(tr("Balon metni"));
                row(ui, tr("Metin rengi"), |ui| {
                    color_edit(ui, &mut sd.text_color);
                    ui.num(
                        egui::DragValue::new(&mut sd.font_size).range(8.0..=300.0).suffix(" px"),
                    );
                });
            }
        }
    }
}
