//! Klip keyframe'lerine genel erişim: timeline keyframe şeritleri, kopyala / yapıştır,
//! zamanda taşıma / ölçekleme ve ters çevirme bu modül üzerinden yapılır.

use crate::anim::{Animatable, Keyframe};
use crate::id::EffectId;
use crate::model::Clip;
use crate::time::Time;
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Animasyonlu bir klip özelliğinin adresi.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyProp {
    Position,
    PositionX,
    PositionY,
    Scale,
    Rotation,
    Skew,
    Opacity,
    Volume,
    /// 0 sol, 1 sağ, 2 üst, 3 alt
    Crop(u8),
    CornerPin(u8),
    MaskCenter(usize),
    MaskSize(usize),
    Speed,
    ShadowOpacity,
    ShadowAngle,
    ShadowDistance,
    ShadowSoftness,
    GlowRadius,
    GlowStrength,
    Effect(EffectId, String),
}

impl KeyProp {
    /// Şerit başlığı (Türkçe; arayüz `tr()` ile çevirir). Efekt parametrelerinde efektin ve
    /// parametrenin kendi etiketleri kullanılmalı.
    pub fn label(&self) -> &'static str {
        match self {
            KeyProp::Position => "Konum",
            KeyProp::PositionX => "Konum X",
            KeyProp::PositionY => "Konum Y",
            KeyProp::Scale => "Ölçek",
            KeyProp::Rotation => "Döndürme",
            KeyProp::Skew => "Eğme",
            KeyProp::Opacity => "Opaklık",
            KeyProp::Volume => "Ses seviyesi",
            KeyProp::Crop(i) => ["Kırp: sol", "Kırp: sağ", "Kırp: üst", "Kırp: alt"]
                .get(*i as usize)
                .copied()
                .unwrap_or("Kırp"),
            KeyProp::CornerPin(_) => "Köşe sabitleme",
            KeyProp::MaskCenter(_) => "Maske merkezi",
            KeyProp::MaskSize(_) => "Maske boyutu",
            KeyProp::Speed => "Hız",
            KeyProp::ShadowOpacity => "Gölge opaklığı",
            KeyProp::ShadowAngle => "Gölge açısı",
            KeyProp::ShadowDistance => "Gölge uzaklığı",
            KeyProp::ShadowSoftness => "Gölge yumuşaklığı",
            KeyProp::GlowRadius => "Işıma yarıçapı",
            KeyProp::GlowStrength => "Işıma gücü",
            KeyProp::Effect(..) => "Efekt",
        }
    }
}

/// Bir özelliğe değiştirilebilir başvuru.
pub enum AnimMut<'a> {
    F(&'a mut Animatable<f32>),
    V2(&'a mut Animatable<Vec2>),
}

/// Bir özelliğe salt okunur başvuru.
#[derive(Clone, Copy)]
pub enum AnimRef<'a> {
    F(&'a Animatable<f32>),
    V2(&'a Animatable<Vec2>),
}

impl AnimRef<'_> {
    pub fn times(&self) -> Vec<Time> {
        match self {
            AnimRef::F(a) => a.keys.iter().map(|k| k.time).collect(),
            AnimRef::V2(a) => a.keys.iter().map(|k| k.time).collect(),
        }
    }

    pub fn is_animated(&self) -> bool {
        match self {
            AnimRef::F(a) => a.is_animated(),
            AnimRef::V2(a) => a.is_animated(),
        }
    }

    /// Keyframe'lerin (zaman, eğri, gezici) bilgisi.
    pub fn key_infos(&self) -> Vec<(Time, crate::anim::Interp, bool)> {
        match self {
            AnimRef::F(a) => a.keys.iter().map(|k| (k.time, k.interp, k.roving)).collect(),
            AnimRef::V2(a) => a.keys.iter().map(|k| (k.time, k.interp, k.roving)).collect(),
        }
    }
}

/// Klibin tüm animasyonlu özellikleri (değiştirilebilir).
pub fn anims_mut(c: &mut Clip) -> Vec<(KeyProp, AnimMut<'_>)> {
    let mut v: Vec<(KeyProp, AnimMut<'_>)> = Vec::new();
    let Clip {
        transform, opacity, volume_db, crop, masks, speed_ramp, shadow, glow, effects, ..
    } = c;
    match &mut transform.position_xy {
        Some([x, y]) => {
            v.push((KeyProp::PositionX, AnimMut::F(x)));
            v.push((KeyProp::PositionY, AnimMut::F(y)));
        }
        None => v.push((KeyProp::Position, AnimMut::V2(&mut transform.position))),
    }
    v.push((KeyProp::Scale, AnimMut::V2(&mut transform.scale)));
    v.push((KeyProp::Rotation, AnimMut::F(&mut transform.rotation)));
    v.push((KeyProp::Skew, AnimMut::V2(&mut transform.skew)));
    if let Some(cp) = &mut transform.corner_pin {
        for (i, a) in cp.corners.iter_mut().enumerate() {
            v.push((KeyProp::CornerPin(i as u8), AnimMut::V2(a)));
        }
    }
    v.push((KeyProp::Opacity, AnimMut::F(opacity)));
    v.push((KeyProp::Volume, AnimMut::F(volume_db)));
    for (i, e) in crop.edges_mut().into_iter().enumerate() {
        v.push((KeyProp::Crop(i as u8), AnimMut::F(e)));
    }
    for (i, m) in masks.iter_mut().enumerate() {
        v.push((KeyProp::MaskCenter(i), AnimMut::V2(&mut m.center)));
        v.push((KeyProp::MaskSize(i), AnimMut::V2(&mut m.size)));
    }
    if let Some(r) = speed_ramp {
        v.push((KeyProp::Speed, AnimMut::F(r)));
    }
    if let Some(s) = shadow {
        v.push((KeyProp::ShadowOpacity, AnimMut::F(&mut s.opacity)));
        v.push((KeyProp::ShadowAngle, AnimMut::F(&mut s.angle)));
        v.push((KeyProp::ShadowDistance, AnimMut::F(&mut s.distance)));
        v.push((KeyProp::ShadowSoftness, AnimMut::F(&mut s.softness)));
    }
    if let Some(g) = glow {
        v.push((KeyProp::GlowRadius, AnimMut::F(&mut g.radius)));
        v.push((KeyProp::GlowStrength, AnimMut::F(&mut g.strength)));
    }
    for e in effects.iter_mut() {
        let id = e.id;
        for (k, a) in e.params.iter_mut() {
            v.push((KeyProp::Effect(id, k.clone()), AnimMut::F(a)));
        }
    }
    v
}

/// Klibin tüm animasyonlu özellikleri (salt okunur).
pub fn anims(c: &Clip) -> Vec<(KeyProp, AnimRef<'_>)> {
    let mut v: Vec<(KeyProp, AnimRef<'_>)> = Vec::new();
    let t = &c.transform;
    match &t.position_xy {
        Some([x, y]) => {
            v.push((KeyProp::PositionX, AnimRef::F(x)));
            v.push((KeyProp::PositionY, AnimRef::F(y)));
        }
        None => v.push((KeyProp::Position, AnimRef::V2(&t.position))),
    }
    v.push((KeyProp::Scale, AnimRef::V2(&t.scale)));
    v.push((KeyProp::Rotation, AnimRef::F(&t.rotation)));
    v.push((KeyProp::Skew, AnimRef::V2(&t.skew)));
    if let Some(cp) = &t.corner_pin {
        for (i, a) in cp.corners.iter().enumerate() {
            v.push((KeyProp::CornerPin(i as u8), AnimRef::V2(a)));
        }
    }
    v.push((KeyProp::Opacity, AnimRef::F(&c.opacity)));
    v.push((KeyProp::Volume, AnimRef::F(&c.volume_db)));
    for (i, e) in [&c.crop.left, &c.crop.right, &c.crop.top, &c.crop.bottom].into_iter().enumerate()
    {
        v.push((KeyProp::Crop(i as u8), AnimRef::F(e)));
    }
    for (i, m) in c.masks.iter().enumerate() {
        v.push((KeyProp::MaskCenter(i), AnimRef::V2(&m.center)));
        v.push((KeyProp::MaskSize(i), AnimRef::V2(&m.size)));
    }
    if let Some(r) = &c.speed_ramp {
        v.push((KeyProp::Speed, AnimRef::F(r)));
    }
    if let Some(s) = &c.shadow {
        v.push((KeyProp::ShadowOpacity, AnimRef::F(&s.opacity)));
        v.push((KeyProp::ShadowAngle, AnimRef::F(&s.angle)));
        v.push((KeyProp::ShadowDistance, AnimRef::F(&s.distance)));
        v.push((KeyProp::ShadowSoftness, AnimRef::F(&s.softness)));
    }
    if let Some(g) = &c.glow {
        v.push((KeyProp::GlowRadius, AnimRef::F(&g.radius)));
        v.push((KeyProp::GlowStrength, AnimRef::F(&g.strength)));
    }
    for e in &c.effects {
        for (k, a) in &e.params {
            v.push((KeyProp::Effect(e.id, k.clone()), AnimRef::F(a)));
        }
    }
    v
}

/// Yalnızca keyframe'i olan özellikler.
pub fn animated_props(c: &Clip) -> Vec<KeyProp> {
    anims(c).into_iter().filter(|(_, a)| a.is_animated()).map(|(p, _)| p).collect()
}

/// Bir özelliğin keyframe zamanları.
pub fn prop_times(c: &Clip, prop: &KeyProp) -> Vec<Time> {
    anims(c).into_iter().find(|(p, _)| p == prop).map(|(_, a)| a.times()).unwrap_or_default()
}

/// Tüm keyframe zamanları (sıralı, tekrarsız).
pub fn all_times(c: &Clip) -> Vec<Time> {
    let mut v: Vec<Time> = anims(c).into_iter().flat_map(|(_, a)| a.times()).collect();
    v.sort();
    v.dedup();
    v
}

/// Seçili bir keyframe: (özellik, klip içi zaman).
pub type KeySel = (KeyProp, Time);

fn retime<T: crate::anim::Lerp>(
    a: &mut Animatable<T>,
    pick: impl Fn(Time) -> bool,
    map: impl Fn(Time) -> Time,
) -> bool {
    let mut changed = false;
    for k in &mut a.keys {
        if pick(k.time) {
            k.time = map(k.time);
            changed = true;
        }
    }
    if changed {
        a.keys.sort_by_key(|k| k.time);
        // Aynı zamana düşenlerden sonuncusu kalır
        let mut out: Vec<Keyframe<T>> = Vec::with_capacity(a.keys.len());
        for k in a.keys.drain(..) {
            if out.last().is_some_and(|l| l.time == k.time) {
                out.pop();
            }
            out.push(k);
        }
        a.keys = out;
    }
    changed
}

/// Seçili keyframe'leri `map` ile yeniden zamanlar (tolerans içinde eşleşenler).
/// `props` boşsa tüm özelliklerdeki `times` zamanları etkilenir.
pub fn retime_keys(c: &mut Clip, sel: &[KeySel], tol: Time, map: impl Fn(Time) -> Time + Copy) {
    for (prop, a) in anims_mut(c) {
        let mine: Vec<Time> = sel.iter().filter(|(p, _)| *p == prop).map(|(_, t)| *t).collect();
        if mine.is_empty() {
            continue;
        }
        let pick = |t: Time| mine.iter().any(|m| (*m - t).abs() <= tol);
        match a {
            AnimMut::F(a) => {
                retime(a, pick, map);
            }
            AnimMut::V2(a) => {
                retime(a, pick, map);
            }
        }
    }
}

/// Seçili keyframe'leri siler.
pub fn delete_keys(c: &mut Clip, sel: &[KeySel], tol: Time) {
    for (prop, a) in anims_mut(c) {
        let mine: Vec<Time> = sel.iter().filter(|(p, _)| *p == prop).map(|(_, t)| *t).collect();
        if mine.is_empty() {
            continue;
        }
        let keep = |t: Time| !mine.iter().any(|m| (*m - t).abs() <= tol);
        match a {
            AnimMut::F(a) => {
                let last = a.keys.last().map(|k| k.value);
                a.keys.retain(|k| keep(k.time));
                if a.keys.is_empty() {
                    if let Some(v) = last {
                        a.value = v;
                    }
                }
            }
            AnimMut::V2(a) => {
                let last = a.keys.last().map(|k| k.value);
                a.keys.retain(|k| keep(k.time));
                if a.keys.is_empty() {
                    if let Some(v) = last {
                        a.value = v;
                    }
                }
            }
        }
    }
}

/// Seçili keyframe'leri kendi aralıklarında zamanda ters çevirir.
pub fn reverse_selected(c: &mut Clip, sel: &[KeySel]) {
    let Some(lo) = sel.iter().map(|(_, t)| *t).min() else { return };
    let Some(hi) = sel.iter().map(|(_, t)| *t).max() else { return };
    for (prop, a) in anims_mut(c) {
        if !sel.iter().any(|(p, _)| *p == prop) {
            continue;
        }
        // Tüm seçimin aralığına göre ayna (özellikler birbirine göre hizalı kalsın)
        match a {
            AnimMut::F(a) => reverse_in(a, lo, hi),
            AnimMut::V2(a) => reverse_in(a, lo, hi),
        }
    }
}

fn reverse_in<T: crate::anim::Lerp>(a: &mut Animatable<T>, lo: Time, hi: Time) {
    let inside: Vec<usize> =
        (0..a.keys.len()).filter(|i| a.keys[*i].time >= lo && a.keys[*i].time <= hi).collect();
    if inside.len() < 2 {
        if let Some(i) = inside.first() {
            a.keys[*i].time = lo + (hi - a.keys[*i].time);
            a.keys.sort_by_key(|k| k.time);
        }
        return;
    }
    let first = a.keys[inside[0]].time;
    let last = a.keys[*inside.last().unwrap_or(&0)].time;
    a.reverse_keys(first, last);
    // Ortak aralığa göre hizala
    let shift = (lo + (hi - last)) - first;
    for i in inside {
        a.keys[i].time += shift;
    }
    a.keys.sort_by_key(|k| k.time);
}

/// Panoya kopyalanmış keyframe'ler (zamanlar ilk keyframe'e göreli).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyClipboard {
    pub f: Vec<(KeyProp, Vec<Keyframe<f32>>)>,
    pub v2: Vec<(KeyProp, Vec<Keyframe<Vec2>>)>,
}

impl KeyClipboard {
    pub fn is_empty(&self) -> bool {
        self.f.is_empty() && self.v2.is_empty()
    }

    pub fn count(&self) -> usize {
        self.f.iter().map(|(_, k)| k.len()).sum::<usize>()
            + self.v2.iter().map(|(_, k)| k.len()).sum::<usize>()
    }
}

/// Keyframe'leri kopyalar. `sel` boşsa klibin tüm keyframe'leri.
pub fn copy_keys(c: &Clip, sel: &[KeySel], tol: Time) -> KeyClipboard {
    let picked = |prop: &KeyProp, t: Time| {
        sel.is_empty() || sel.iter().any(|(p, s)| p == prop && (*s - t).abs() <= tol)
    };
    let mut cb = KeyClipboard::default();
    let mut origin: Option<Time> = None;
    for (prop, a) in anims(c) {
        match a {
            AnimRef::F(a) => {
                let ks: Vec<Keyframe<f32>> =
                    a.keys.iter().filter(|k| picked(&prop, k.time)).cloned().collect();
                if !ks.is_empty() {
                    origin = Some(origin.map_or(ks[0].time, |o| o.min(ks[0].time)));
                    cb.f.push((prop, ks));
                }
            }
            AnimRef::V2(a) => {
                let ks: Vec<Keyframe<Vec2>> =
                    a.keys.iter().filter(|k| picked(&prop, k.time)).cloned().collect();
                if !ks.is_empty() {
                    origin = Some(origin.map_or(ks[0].time, |o| o.min(ks[0].time)));
                    cb.v2.push((prop, ks));
                }
            }
        }
    }
    let o = origin.unwrap_or(Time::ZERO);
    for (_, ks) in &mut cb.f {
        for k in ks {
            k.time -= o;
        }
    }
    for (_, ks) in &mut cb.v2 {
        for k in ks {
            k.time -= o;
        }
    }
    cb
}

/// Keyframe'leri klip içi `at` zamanından başlayarak yapıştırır. Hedefte olmayan özellikler
/// (ör. başka klibin efekti) atlanır; efekt parametreleri efekt türü ve anahtarıyla eşleşir.
/// Yapıştırılan keyframe sayısını döndürür.
pub fn paste_keys(c: &mut Clip, cb: &KeyClipboard, at: Time) -> usize {
    // Kaynak klipteki efekt kimlikleri hedefte yoksa aynı anahtarlı ilk efekte eşle
    let effect_ids: Vec<(EffectId, Vec<String>)> =
        c.effects.iter().map(|e| (e.id, e.params.keys().cloned().collect())).collect();
    let resolve = |p: &KeyProp| -> KeyProp {
        if let KeyProp::Effect(id, k) = p {
            if !effect_ids.iter().any(|(e, _)| e == id) {
                if let Some((e, _)) = effect_ids.iter().find(|(_, ks)| ks.contains(k)) {
                    return KeyProp::Effect(*e, k.clone());
                }
            }
        }
        p.clone()
    };
    let dur = c.duration;
    let mut n = 0;
    for (prop, a) in anims_mut(c) {
        match a {
            AnimMut::F(a) => {
                for (src, ks) in &cb.f {
                    if resolve(src) != prop {
                        continue;
                    }
                    for k in ks {
                        let t = (at + k.time).clamp_to(Time::ZERO, dur);
                        a.set_key(t, k.value);
                        if let Ok(i) = a.keys.binary_search_by_key(&t, |x| x.time) {
                            a.keys[i].interp = k.interp;
                            a.keys[i].roving = k.roving;
                        }
                        n += 1;
                    }
                }
            }
            AnimMut::V2(a) => {
                for (src, ks) in &cb.v2 {
                    if resolve(src) != prop {
                        continue;
                    }
                    for k in ks {
                        let t = (at + k.time).clamp_to(Time::ZERO, dur);
                        a.set_key(t, k.value);
                        if let Ok(i) = a.keys.binary_search_by_key(&t, |x| x.time) {
                            a.keys[i].interp = k.interp;
                            a.keys[i].roving = k.roving;
                        }
                        n += 1;
                    }
                }
            }
        }
    }
    n
}

/// Tüm özelliklerde gezici keyframe zamanlarını yeniler.
pub fn apply_roving(c: &mut Clip) {
    for (_, a) in anims_mut(c) {
        match a {
            AnimMut::F(a) => a.apply_roving(),
            AnimMut::V2(a) => a.apply_roving(),
        }
    }
}

/// Bir keyframe'in eğrisini / gezici bayrağını değiştirir.
pub fn set_key_flags(
    c: &mut Clip,
    sel: &[KeySel],
    tol: Time,
    interp: Option<crate::anim::Interp>,
    roving: Option<bool>,
) {
    for (prop, a) in anims_mut(c) {
        let mine: Vec<Time> = sel.iter().filter(|(p, _)| *p == prop).map(|(_, t)| *t).collect();
        if mine.is_empty() {
            continue;
        }
        let hit = |t: Time| mine.iter().any(|m| (*m - t).abs() <= tol);
        macro_rules! apply {
            ($a:expr) => {
                for k in &mut $a.keys {
                    if hit(k.time) {
                        if let Some(i) = interp {
                            k.interp = i;
                        }
                        if let Some(r) = roving {
                            k.roving = r;
                        }
                    }
                }
            };
        }
        match a {
            AnimMut::F(a) => apply!(a),
            AnimMut::V2(a) => apply!(a),
        }
    }
    apply_roving(c);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipSource, Color, DropShadow};

    fn clip() -> Clip {
        let mut c =
            Clip::new("c", ClipSource::Color(Color::BLACK), Time::ZERO, Time::from_secs(10));
        c.opacity.set_key(Time::from_secs(1), 0.0);
        c.opacity.set_key(Time::from_secs(3), 1.0);
        c.transform.position.set_key(Time::from_secs(2), Vec2::ZERO);
        c.transform.position.set_key(Time::from_secs(4), Vec2::new(100.0, 0.0));
        c
    }

    #[test]
    fn lists_animated_props_and_times() {
        let mut c = clip();
        c.shadow = Some(DropShadow::default());
        let props = animated_props(&c);
        assert_eq!(props, vec![KeyProp::Position, KeyProp::Opacity]);
        assert_eq!(all_times(&c).len(), 4);
        assert_eq!(prop_times(&c, &KeyProp::Opacity), vec![Time::from_secs(1), Time::from_secs(3)]);
    }

    #[test]
    fn retime_moves_selected_keys_only() {
        let mut c = clip();
        let sel = vec![(KeyProp::Opacity, Time::from_secs(3))];
        retime_keys(&mut c, &sel, Time(1), |t| t + Time::from_secs(2));
        assert_eq!(prop_times(&c, &KeyProp::Opacity), vec![Time::from_secs(1), Time::from_secs(5)]);
        assert_eq!(prop_times(&c, &KeyProp::Position)[1], Time::from_secs(4));
    }

    #[test]
    fn copy_paste_between_clips_keeps_relative_timing() {
        let a = clip();
        let cb = copy_keys(&a, &[], Time(1));
        assert_eq!(cb.count(), 4);
        let mut b =
            Clip::new("b", ClipSource::Color(Color::WHITE), Time::ZERO, Time::from_secs(10));
        let n = paste_keys(&mut b, &cb, Time::from_secs(5));
        assert_eq!(n, 4);
        // İlk keyframe (1 sn) 5 sn'ye; diğerleri göreli
        assert_eq!(prop_times(&b, &KeyProp::Opacity), vec![Time::from_secs(5), Time::from_secs(7)]);
        assert_eq!(
            prop_times(&b, &KeyProp::Position),
            vec![Time::from_secs(6), Time::from_secs(8)]
        );
    }

    #[test]
    fn reverse_selected_mirrors_values() {
        let mut c = clip();
        let sel =
            vec![(KeyProp::Opacity, Time::from_secs(1)), (KeyProp::Opacity, Time::from_secs(3))];
        reverse_selected(&mut c, &sel);
        assert_eq!(c.opacity.eval(Time::from_secs(1)), 1.0);
        assert_eq!(c.opacity.eval(Time::from_secs(3)), 0.0);
    }

    #[test]
    fn roving_keys_get_even_speed() {
        let mut a = Animatable::constant(0.0f32);
        a.set_key(Time::ZERO, 0.0);
        a.set_key(Time::from_secs(1), 10.0);
        a.set_key(Time::from_secs(4), 40.0);
        a.keys[1].roving = true;
        a.apply_roving();
        // 0 → 10 → 40: 10/40 = 0.25 → 1 sn
        assert_eq!(a.keys[1].time, Time::from_secs(1));
        a.keys[1].value = 20.0;
        a.apply_roving();
        assert_eq!(a.keys[1].time, Time::from_secs(2));
    }

    #[test]
    fn delete_keys_restores_constant() {
        let mut c = clip();
        let sel =
            vec![(KeyProp::Opacity, Time::from_secs(1)), (KeyProp::Opacity, Time::from_secs(3))];
        delete_keys(&mut c, &sel, Time(1));
        assert!(!c.opacity.is_animated());
        assert_eq!(c.opacity.value, 1.0);
    }
}
