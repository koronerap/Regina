//! Boole işlemleri (birleştir, çıkar, kesiştir, dışla). `linesweeper` eğrileri korur; sonuç
//! iç içe konturlar (delikler dahil) olarak tek bir yol döner ve çift-tek kuralıyla doldurulur.

use kurbo::BezPath;
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoolOp {
    /// Birleştir.
    Union,
    /// İlk şekilden diğerlerini çıkar.
    Subtract,
    /// Kesişim.
    Intersect,
    /// Çakışan bölgeleri dışla.
    Exclude,
}

impl BoolOp {
    pub const ALL: [BoolOp; 4] =
        [BoolOp::Union, BoolOp::Subtract, BoolOp::Intersect, BoolOp::Exclude];

    pub fn label(self) -> &'static str {
        match self {
            BoolOp::Union => "Birleştir",
            BoolOp::Subtract => "Çıkar",
            BoolOp::Intersect => "Kesiştir",
            BoolOp::Exclude => "Dışla",
        }
    }
}

/// Açık alt yolları kapatır (boole işlemleri kapalı yol ister).
fn closed(p: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut open = false;
    for el in p.elements() {
        match el {
            kurbo::PathEl::MoveTo(_) => {
                if open {
                    out.close_path();
                }
                open = true;
            }
            kurbo::PathEl::ClosePath => open = false,
            _ => {}
        }
        out.push(*el);
    }
    if open {
        out.close_path();
    }
    out
}

fn binary(a: &BezPath, b: &BezPath, op: linesweeper::BinaryOp) -> Result<BezPath, String> {
    let c = linesweeper::binary_op(&closed(a), &closed(b), linesweeper::FillRule::NonZero, op)
        .map_err(|e| format!("boole işlemi başarısız: {e}"))?;
    let mut out = BezPath::new();
    for contour in c.contours() {
        out.extend(contour.path.iter());
    }
    Ok(out)
}

/// Yolları sırayla birleştirir (`paths[0]` ilk işlenen; çıkarmada taban şekil).
pub fn combine(paths: &[BezPath], op: BoolOp) -> Result<BezPath, String> {
    let Some(first) = paths.first() else {
        return Err("en az iki şekil gerekli".into());
    };
    if paths.len() < 2 {
        return Err("en az iki şekil gerekli".into());
    }
    match op {
        BoolOp::Union | BoolOp::Intersect | BoolOp::Exclude => {
            let lop = match op {
                BoolOp::Union => linesweeper::BinaryOp::Union,
                BoolOp::Intersect => linesweeper::BinaryOp::Intersection,
                _ => linesweeper::BinaryOp::Xor,
            };
            let mut acc = first.clone();
            for p in &paths[1..] {
                acc = binary(&acc, p, lop)?;
            }
            Ok(acc)
        }
        BoolOp::Subtract => {
            let mut rest = paths[1].clone();
            for p in &paths[2..] {
                rest = binary(&rest, p, linesweeper::BinaryOp::Union)?;
            }
            binary(first, &rest, linesweeper::BinaryOp::Difference)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::{Rect, Shape};

    fn rect(x: f64, y: f64, w: f64, h: f64) -> BezPath {
        Rect::new(x, y, x + w, y + h).to_path(0.1)
    }

    fn even_odd_area(p: &BezPath) -> f64 {
        // Konturlar iç içe: alanlar işaretsiz toplanıp deliklerde çıkarılmalı; basit kontrol için
        // ızgara örneklemesi.
        let bb = p.bounding_box();
        let n = 200;
        let mut inside = 0;
        for i in 0..n {
            for j in 0..n {
                let x = bb.x0 + (i as f64 + 0.5) / n as f64 * bb.width();
                let y = bb.y0 + (j as f64 + 0.5) / n as f64 * bb.height();
                if p.winding(kurbo::Point::new(x, y)) % 2 != 0 {
                    inside += 1;
                }
            }
        }
        inside as f64 / (n * n) as f64 * bb.area()
    }

    #[test]
    fn union_subtract_intersect_exclude_areas() {
        let a = rect(0.0, 0.0, 10.0, 10.0);
        let b = rect(5.0, 0.0, 10.0, 10.0);
        let u = combine(&[a.clone(), b.clone()], BoolOp::Union).expect("birleşim");
        assert!((even_odd_area(&u) - 150.0).abs() < 2.0, "{}", even_odd_area(&u));
        let s = combine(&[a.clone(), b.clone()], BoolOp::Subtract).expect("fark");
        assert!((even_odd_area(&s) - 50.0).abs() < 1.0);
        let i = combine(&[a.clone(), b.clone()], BoolOp::Intersect).expect("kesişim");
        assert!((even_odd_area(&i) - 50.0).abs() < 1.0);
        let x = combine(&[a, b], BoolOp::Exclude).expect("dışla");
        assert!((even_odd_area(&x) - 100.0).abs() < 2.0, "{}", even_odd_area(&x));
    }

    #[test]
    fn subtract_makes_a_hole() {
        let outer = rect(0.0, 0.0, 30.0, 30.0);
        let inner = rect(10.0, 10.0, 10.0, 10.0);
        let r = combine(&[outer, inner], BoolOp::Subtract).expect("fark");
        assert_eq!(r.winding(kurbo::Point::new(15.0, 15.0)) % 2, 0, "delik içi boş");
        assert_ne!(r.winding(kurbo::Point::new(5.0, 5.0)) % 2, 0);
        assert!(combine(&[rect(0.0, 0.0, 1.0, 1.0)], BoolOp::Union).is_err());
    }
}
