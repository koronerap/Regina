//! Geometri: şekillerden Bezier yol, sınırlar, isabet testi, düğüm düzenleme, serbest çizim
//! uydurma, çizgiyi dış hatta çevirme, ok başları.

use crate::{Arrow, Cap, Geometry, Join, Node, Shape, StrokeStyle, Subpath};
use kurbo::{
    Affine, BezPath, CubicBez, Line, ParamCurve, ParamCurveDeriv, ParamCurveNearest, PathEl,
    PathSeg, Point, Rect, Shape as _, Vec2,
};

/// Yol yaklaşık doğruluğu (piksel).
pub const TOLERANCE: f64 = 0.05;

/// Daireyi dört kübikle yaklaşık çizmek için tutamak oranı.
const KAPPA: f64 = 0.552_284_749_830_793_4;

fn pt(p: [f64; 2]) -> Point {
    Point::new(p[0], p[1])
}

fn arr(p: Point) -> [f64; 2] {
    [p.x, p.y]
}

/// Düzgün çokgen köşeleri.
pub fn polygon_points(cx: f64, cy: f64, r: f64, sides: u32, rotation: f64) -> Vec<Point> {
    let n = sides.clamp(3, 100);
    let rot = rotation.to_radians() - std::f64::consts::FRAC_PI_2;
    (0..n)
        .map(|i| {
            let a = rot + i as f64 / n as f64 * std::f64::consts::TAU;
            Point::new(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Yıldız köşeleri (dış, iç, dış, …).
pub fn star_points(
    cx: f64,
    cy: f64,
    outer: f64,
    inner: f64,
    points: u32,
    rotation: f64,
) -> Vec<Point> {
    let n = points.clamp(3, 100) * 2;
    let rot = rotation.to_radians() - std::f64::consts::FRAC_PI_2;
    (0..n)
        .map(|i| {
            let a = rot + i as f64 / n as f64 * std::f64::consts::TAU;
            let r = if i % 2 == 0 { outer } else { inner };
            Point::new(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

fn poly_subpath(points: &[Point], closed: bool) -> Subpath {
    Subpath { nodes: points.iter().map(|p| Node::corner(p.x, p.y)).collect(), closed }
}

impl Geometry {
    pub fn label(&self) -> &'static str {
        match self {
            Geometry::Rect { .. } => "Dikdörtgen",
            Geometry::Ellipse { .. } => "Elips",
            Geometry::Polygon { .. } => "Çokgen",
            Geometry::Star { .. } => "Yıldız",
            Geometry::Line { .. } => "Çizgi",
            Geometry::Path { .. } => "Yol",
        }
    }

    /// JSON tür adı (`rect`, `ellipse`, …; ajan özetleri için).
    pub fn label_en(&self) -> &'static str {
        match self {
            Geometry::Rect { .. } => "rect",
            Geometry::Ellipse { .. } => "ellipse",
            Geometry::Polygon { .. } => "polygon",
            Geometry::Star { .. } => "star",
            Geometry::Line { .. } => "line",
            Geometry::Path { .. } => "path",
        }
    }

    /// Düğümlü yol karşılığı ("Yola dönüştür" ve düğüm düzenleme için).
    pub fn to_subpaths(&self) -> Vec<Subpath> {
        match self {
            Geometry::Path { subpaths } => subpaths.clone(),
            Geometry::Rect { x, y, w, h, radius } => {
                let (x0, y0, x1, y1) = (x.min(x + w), y.min(y + h), x.max(x + w), y.max(y + h));
                let r = radius.max(0.0).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
                if r <= 0.0 {
                    return vec![poly_subpath(
                        &[
                            Point::new(x0, y0),
                            Point::new(x1, y0),
                            Point::new(x1, y1),
                            Point::new(x0, y1),
                        ],
                        true,
                    )];
                }
                let k = r * KAPPA;
                // Her köşe yayı iki düğüm: (giriş, çıkış) tutamaklarıyla.
                let n = |p: [f64; 2], h_in: Option<[f64; 2]>, h_out: Option<[f64; 2]>| Node {
                    p,
                    h_in,
                    h_out,
                    smooth: false,
                };
                vec![Subpath {
                    nodes: vec![
                        n([x0 + r, y0], Some([x0 + r - k, y0]), None),
                        n([x1 - r, y0], None, Some([x1 - r + k, y0])),
                        n([x1, y0 + r], Some([x1, y0 + r - k]), None),
                        n([x1, y1 - r], None, Some([x1, y1 - r + k])),
                        n([x1 - r, y1], Some([x1 - r + k, y1]), None),
                        n([x0 + r, y1], None, Some([x0 + r - k, y1])),
                        n([x0, y1 - r], Some([x0, y1 - r + k]), None),
                        n([x0, y0 + r], None, Some([x0, y0 + r - k])),
                    ],
                    closed: true,
                }]
            }
            Geometry::Ellipse { cx, cy, rx, ry } => {
                let (kx, ky) = (rx * KAPPA, ry * KAPPA);
                let n = |p: [f64; 2], h_in: [f64; 2], h_out: [f64; 2]| Node {
                    p,
                    h_in: Some(h_in),
                    h_out: Some(h_out),
                    smooth: true,
                };
                vec![Subpath {
                    nodes: vec![
                        n([*cx, cy - ry], [cx - kx, cy - ry], [cx + kx, cy - ry]),
                        n([cx + rx, *cy], [cx + rx, cy - ky], [cx + rx, cy + ky]),
                        n([*cx, cy + ry], [cx + kx, cy + ry], [cx - kx, cy + ry]),
                        n([cx - rx, *cy], [cx - rx, cy + ky], [cx - rx, cy - ky]),
                    ],
                    closed: true,
                }]
            }
            Geometry::Polygon { cx, cy, radius, sides, rotation } => {
                vec![poly_subpath(&polygon_points(*cx, *cy, *radius, *sides, *rotation), true)]
            }
            Geometry::Star { cx, cy, outer, inner, points, rotation } => {
                vec![poly_subpath(&star_points(*cx, *cy, *outer, *inner, *points, *rotation), true)]
            }
            Geometry::Line { x1, y1, x2, y2 } => {
                vec![poly_subpath(&[Point::new(*x1, *y1), Point::new(*x2, *y2)], false)]
            }
        }
    }

    /// Yerel koordinatlarda Bezier yol.
    pub fn to_path(&self) -> BezPath {
        match self {
            Geometry::Rect { x, y, w, h, radius } => {
                let r = Rect::new(*x, *y, x + w, y + h).abs();
                let rad = radius.max(0.0).min(r.width() / 2.0).min(r.height() / 2.0);
                if rad > 0.0 {
                    r.to_rounded_rect(rad).to_path(TOLERANCE)
                } else {
                    r.to_path(TOLERANCE)
                }
            }
            Geometry::Ellipse { cx, cy, rx, ry } => {
                kurbo::Ellipse::new((*cx, *cy), (rx.abs(), ry.abs()), 0.0).to_path(TOLERANCE)
            }
            Geometry::Path { subpaths } => subpaths_to_path(subpaths),
            other => subpaths_to_path(&other.to_subpaths()),
        }
    }

    /// Geometrinin kendisine (dönüşüm dışında) afin uygular; parametrik şekiller yalnız
    /// öteleme ve eksen hizalı ölçeklemeyi kendi parametrelerine taşır, gerisinde yola
    /// dönüşür.
    pub fn transformed(&self, a: Affine) -> Geometry {
        let c = a.as_coeffs();
        let axis_aligned = c[1].abs() < 1e-12 && c[2].abs() < 1e-12;
        match self {
            Geometry::Rect { x, y, w, h, radius } if axis_aligned => {
                let p0 = a * Point::new(*x, *y);
                let p1 = a * Point::new(x + w, y + h);
                let r = Rect::from_points(p0, p1);
                let s = (c[0].abs() * c[3].abs()).sqrt();
                Geometry::Rect { x: r.x0, y: r.y0, w: r.width(), h: r.height(), radius: radius * s }
            }
            Geometry::Ellipse { cx, cy, rx, ry } if axis_aligned => {
                let p = a * Point::new(*cx, *cy);
                Geometry::Ellipse { cx: p.x, cy: p.y, rx: rx * c[0].abs(), ry: ry * c[3].abs() }
            }
            Geometry::Line { x1, y1, x2, y2 } => {
                let p = a * Point::new(*x1, *y1);
                let q = a * Point::new(*x2, *y2);
                Geometry::Line { x1: p.x, y1: p.y, x2: q.x, y2: q.y }
            }
            Geometry::Polygon { cx, cy, radius, sides, rotation }
                if axis_aligned && (c[0] - c[3]).abs() < 1e-9 && c[0] > 0.0 =>
            {
                let p = a * Point::new(*cx, *cy);
                Geometry::Polygon {
                    cx: p.x,
                    cy: p.y,
                    radius: radius * c[0],
                    sides: *sides,
                    rotation: *rotation,
                }
            }
            Geometry::Star { cx, cy, outer, inner, points, rotation }
                if axis_aligned && (c[0] - c[3]).abs() < 1e-9 && c[0] > 0.0 =>
            {
                let p = a * Point::new(*cx, *cy);
                Geometry::Star {
                    cx: p.x,
                    cy: p.y,
                    outer: outer * c[0],
                    inner: inner * c[0],
                    points: *points,
                    rotation: *rotation,
                }
            }
            other => {
                let mut subs = other.to_subpaths();
                for s in &mut subs {
                    for n in &mut s.nodes {
                        n.p = arr(a * pt(n.p));
                        n.h_in = n.h_in.map(|h| arr(a * pt(h)));
                        n.h_out = n.h_out.map(|h| arr(a * pt(h)));
                    }
                }
                Geometry::Path { subpaths: subs }
            }
        }
    }
}

/// Düğümlü alt yollardan Bezier yol.
pub fn subpaths_to_path(subpaths: &[Subpath]) -> BezPath {
    let mut p = BezPath::new();
    for s in subpaths {
        let Some(first) = s.nodes.first() else { continue };
        p.move_to(first.point());
        let n = s.nodes.len();
        let segs = if s.closed { n } else { n.saturating_sub(1) };
        for i in 0..segs {
            let a = &s.nodes[i];
            let b = &s.nodes[(i + 1) % n];
            seg_to(&mut p, a, b);
        }
        if s.closed {
            p.close_path();
        }
    }
    p
}

fn seg_to(p: &mut BezPath, a: &Node, b: &Node) {
    if a.h_out.is_none() && b.h_in.is_none() {
        p.line_to(b.point());
    } else {
        let c1 = a.h_out.map(pt).unwrap_or(a.point());
        let c2 = b.h_in.map(pt).unwrap_or(b.point());
        p.curve_to(c1, c2, b.point());
    }
}

/// Bezier yoldan düğümlü alt yollar (kuadratikler kübiğe yükseltilir).
pub fn path_to_subpaths(path: &BezPath) -> Vec<Subpath> {
    let mut out: Vec<Subpath> = Vec::new();
    let mut cur: Option<Subpath> = None;
    let finish = |cur: &mut Option<Subpath>, out: &mut Vec<Subpath>| {
        if let Some(mut s) = cur.take() {
            // Kapalı yolda son düğüm ilkiyle çakışıyorsa birleştir.
            if s.closed && s.nodes.len() > 1 {
                let (f, l) = (s.nodes[0], s.nodes[s.nodes.len() - 1]);
                if f.point().distance(l.point()) < 1e-9 {
                    s.nodes[0].h_in = l.h_in;
                    s.nodes.pop();
                }
            }
            if !s.nodes.is_empty() {
                out.push(s);
            }
        }
    };
    let mut last = Point::ZERO;
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                finish(&mut cur, &mut out);
                cur = Some(Subpath { nodes: vec![Node::corner(p.x, p.y)], closed: false });
                last = p;
            }
            PathEl::LineTo(p) => {
                let s = cur.get_or_insert_with(|| Subpath {
                    nodes: vec![Node::corner(last.x, last.y)],
                    closed: false,
                });
                s.nodes.push(Node::corner(p.x, p.y));
                last = p;
            }
            PathEl::QuadTo(c, p) => {
                let c1 = last + (c - last) * (2.0 / 3.0);
                let c2 = p + (c - p) * (2.0 / 3.0);
                push_cubic(&mut cur, last, c1, c2, p);
                last = p;
            }
            PathEl::CurveTo(c1, c2, p) => {
                push_cubic(&mut cur, last, c1, c2, p);
                last = p;
            }
            PathEl::ClosePath => {
                if let Some(s) = cur.as_mut() {
                    s.closed = true;
                }
                finish(&mut cur, &mut out);
            }
        }
    }
    finish(&mut cur, &mut out);
    out
}

fn push_cubic(cur: &mut Option<Subpath>, last: Point, c1: Point, c2: Point, p: Point) {
    let s = cur.get_or_insert_with(|| Subpath {
        nodes: vec![Node::corner(last.x, last.y)],
        closed: false,
    });
    if let Some(prev) = s.nodes.last_mut() {
        prev.h_out = Some(arr(c1));
    }
    s.nodes.push(Node { p: arr(p), h_in: Some(arr(c2)), h_out: None, smooth: false });
}

/// Afin dönüşümün yaklaşık ölçeği (çizgi kalınlığı için).
pub fn affine_scale(a: Affine) -> f64 {
    a.determinant().abs().sqrt()
}

impl Shape {
    /// Geometrik sınırlar (tuval koordinatları, çizgi kalınlığı hariç).
    pub fn bounds(&self) -> Rect {
        self.path().bounding_box()
    }

    /// Görsel sınırlar: çizgi kalınlığı, gönye ve ok başları dahil (çizim alanı için).
    pub fn visual_bounds(&self) -> Rect {
        let mut r = self.bounds();
        let scale = affine_scale(self.affine());
        let mut pad: f64 = 0.0;
        for s in self.strokes.iter().filter(|s| s.enabled) {
            let mut w = s.width * scale / 2.0;
            if s.join == Join::Miter {
                w *= s.miter.max(1.0);
            }
            if s.cap == Cap::Square {
                w *= std::f64::consts::SQRT_2;
            }
            if s.start_arrow != Arrow::None || s.end_arrow != Arrow::None {
                w = w.max(s.width * scale * 3.0);
            }
            pad = pad.max(w);
        }
        r = r.inflate(pad + 1.0, pad + 1.0);
        r
    }

    /// Tuval noktası şeklin üstünde mi (`tol` piksel pay)?
    pub fn hit(&self, p: Point, tol: f64) -> bool {
        if !self.visible {
            return false;
        }
        let path = self.path();
        if !self.visual_bounds().inflate(tol, tol).contains(p) {
            return false;
        }
        if self.fills.iter().any(|f| f.enabled) {
            let w = path.winding(p);
            let even_odd = self.fills.iter().all(|f| f.rule == crate::FillRule::EvenOdd);
            if (even_odd && w % 2 != 0) || (!even_odd && w != 0) {
                return true;
            }
        }
        let half = self
            .strokes
            .iter()
            .filter(|s| s.enabled)
            .map(|s| s.width * affine_scale(self.affine()) / 2.0)
            .fold(0.0, f64::max);
        distance_to_path(&path, p) <= half + tol
    }
}

/// Noktanın yola en kısa uzaklığı.
pub fn distance_to_path(path: &BezPath, p: Point) -> f64 {
    path.segments().map(|s| s.nearest(p, 1e-3).distance_sq).fold(f64::INFINITY, f64::min).sqrt()
}

/// Yol üstünde en yakın nokta: (alt yol, segment, t, uzaklık).
pub fn nearest_segment(subpaths: &[Subpath], p: Point) -> Option<(usize, usize, f64, f64)> {
    let mut best: Option<(usize, usize, f64, f64)> = None;
    for (si, s) in subpaths.iter().enumerate() {
        let n = s.nodes.len();
        let segs = if s.closed { n } else { n.saturating_sub(1) };
        for i in 0..segs {
            let seg = segment(&s.nodes[i], &s.nodes[(i + 1) % n]);
            let near = seg.nearest(p, 1e-4);
            let d = near.distance_sq.sqrt();
            if best.is_none_or(|b| d < b.3) {
                best = Some((si, i, near.t, d));
            }
        }
    }
    best
}

fn segment(a: &Node, b: &Node) -> PathSeg {
    if a.h_out.is_none() && b.h_in.is_none() {
        PathSeg::Line(Line::new(a.point(), b.point()))
    } else {
        PathSeg::Cubic(CubicBez::new(
            a.point(),
            a.h_out.map(pt).unwrap_or(a.point()),
            b.h_in.map(pt).unwrap_or(b.point()),
            b.point(),
        ))
    }
}

/// `seg` segmentini `t` noktasında böler ve yeni düğüm ekler (de Casteljau; şekil değişmez).
/// Yeni düğümün indeksi döner.
pub fn insert_node(s: &mut Subpath, seg: usize, t: f64) -> Option<usize> {
    let n = s.nodes.len();
    if n < 2 || seg >= n || (!s.closed && seg + 1 >= n) {
        return None;
    }
    let j = (seg + 1) % n;
    let (a, b) = (s.nodes[seg], s.nodes[j]);
    let t = t.clamp(0.0, 1.0);
    match segment(&a, &b) {
        PathSeg::Line(l) => {
            let p = l.eval(t);
            s.nodes.insert(seg + 1, Node::corner(p.x, p.y));
        }
        PathSeg::Cubic(c) => {
            let (l, r) = c.subdivide_at(t);
            s.nodes[seg].h_out = Some(arr(l.p1));
            let mid =
                Node { p: arr(l.p3), h_in: Some(arr(l.p2)), h_out: Some(arr(r.p1)), smooth: true };
            let jj = if j == 0 { 0 } else { j };
            s.nodes[jj].h_in = Some(arr(r.p2));
            s.nodes.insert(seg + 1, mid);
        }
        PathSeg::Quad(_) => return None,
    }
    Some(seg + 1)
}

trait Subdivide {
    fn subdivide_at(&self, t: f64) -> (CubicBez, CubicBez);
}

impl Subdivide for CubicBez {
    fn subdivide_at(&self, t: f64) -> (CubicBez, CubicBez) {
        (self.subsegment(0.0..t), self.subsegment(t..1.0))
    }
}

/// Düğümü siler (alt yolda en az 2 düğüm kalır). Silinirse `true`.
pub fn delete_node(s: &mut Subpath, i: usize) -> bool {
    if i >= s.nodes.len() || s.nodes.len() <= 2 {
        return false;
    }
    s.nodes.remove(i);
    true
}

/// Düğümü düzgün / köşe arasında çevirir. Köşeden düzgüne geçişte tutamaklar komşu
/// düğümlere göre üretilir.
pub fn toggle_smooth(s: &mut Subpath, i: usize) {
    let n = s.nodes.len();
    if i >= n {
        return;
    }
    let node = s.nodes[i];
    if node.h_in.is_some() || node.h_out.is_some() {
        s.nodes[i].h_in = None;
        s.nodes[i].h_out = None;
        s.nodes[i].smooth = false;
        return;
    }
    let prev = if i > 0 {
        Some(s.nodes[i - 1].point())
    } else if s.closed {
        Some(s.nodes[n - 1].point())
    } else {
        None
    };
    let next = if i + 1 < n {
        Some(s.nodes[i + 1].point())
    } else if s.closed {
        Some(s.nodes[0].point())
    } else {
        None
    };
    let p = node.point();
    let dir = match (prev, next) {
        (Some(a), Some(b)) => (b - a).normalize(),
        (Some(a), None) => (p - a).normalize(),
        (None, Some(b)) => (b - p).normalize(),
        (None, None) => return,
    };
    let len_in = prev.map(|a| (p - a).hypot() / 3.0).unwrap_or(0.0);
    let len_out = next.map(|b| (b - p).hypot() / 3.0).unwrap_or(0.0);
    if prev.is_some() {
        s.nodes[i].h_in = Some(arr(p - dir * len_in));
    }
    if next.is_some() {
        s.nodes[i].h_out = Some(arr(p + dir * len_out));
    }
    s.nodes[i].smooth = true;
}

/// Düğüm tutamağını taşır; düzgün düğümde karşı tutamak hizalanır (uzunluğu korunur).
pub fn move_handle(node: &mut Node, out_handle: bool, to: Point, keep_smooth: bool) {
    let p = node.point();
    if out_handle {
        node.h_out = Some(arr(to));
        if keep_smooth && node.smooth {
            if let Some(h) = node.h_in {
                let len = (pt(h) - p).hypot();
                let d = (p - to).normalize();
                if d.is_finite() {
                    node.h_in = Some(arr(p + d * len));
                }
            }
        }
    } else {
        node.h_in = Some(arr(to));
        if keep_smooth && node.smooth {
            if let Some(h) = node.h_out {
                let len = (pt(h) - p).hypot();
                let d = (p - to).normalize();
                if d.is_finite() {
                    node.h_out = Some(arr(p + d * len));
                }
            }
        }
    }
}

/// Düğümü (tutamaklarıyla birlikte) taşır.
pub fn move_node(node: &mut Node, delta: Vec2) {
    node.p = arr(pt(node.p) + delta);
    node.h_in = node.h_in.map(|h| arr(pt(h) + delta));
    node.h_out = node.h_out.map(|h| arr(pt(h) + delta));
}

/// Serbest çizim noktalarını düzgün bir Bezier yola uydurur (`accuracy` piksel).
pub fn fit_freehand(points: &[Point], accuracy: f64, closed: bool) -> Subpath {
    if points.len() < 2 {
        return poly_subpath(points, false);
    }
    // Yakın noktaları ayıkla (en az 2 px aralık), hafifçe yumuşat.
    let mut pts: Vec<Point> = Vec::with_capacity(points.len());
    for &p in points {
        if pts.last().is_none_or(|l: &Point| l.distance(p) >= 2.0) {
            pts.push(p);
        }
    }
    if let (Some(&last), Some(&end)) = (pts.last(), points.last()) {
        if last.distance(end) > 1e-9 {
            pts.push(end);
        }
    }
    if pts.len() < 3 {
        return poly_subpath(&pts, closed);
    }
    let pts: Vec<Point> = (0..pts.len())
        .map(|i| {
            if i == 0 || i + 1 == pts.len() {
                pts[i]
            } else {
                Point::new(
                    (pts[i - 1].x + 2.0 * pts[i].x + pts[i + 1].x) / 4.0,
                    (pts[i - 1].y + 2.0 * pts[i].y + pts[i + 1].y) / 4.0,
                )
            }
        })
        .collect();
    // Catmull-Rom: G1 sürekli kübikler; sadeleştirici bunları az sayıda eğride birleştirir.
    let n = pts.len();
    let at = |i: isize| -> Point {
        if closed {
            pts[i.rem_euclid(n as isize) as usize]
        } else {
            pts[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let mut spline = BezPath::new();
    spline.move_to(pts[0]);
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs as isize {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        spline.curve_to(p1 + (p2 - p0) / 6.0, p2 - (p3 - p1) / 6.0, p2);
    }
    if closed {
        spline.close_path();
    }
    let simple = kurbo::simplify::simplify_bezpath(
        spline,
        accuracy.max(0.1),
        &kurbo::simplify::SimplifyOptions::default(),
    );
    let mut subs = path_to_subpaths(&simple);
    let mut s = subs.drain(..).next().unwrap_or_else(|| poly_subpath(&pts, closed));
    s.closed = closed;
    for n in &mut s.nodes {
        if n.h_in.is_some() && n.h_out.is_some() {
            n.smooth = true;
        }
    }
    s
}

pub fn kurbo_stroke(s: &StrokeStyle, scale: f64) -> kurbo::Stroke {
    let mut k = kurbo::Stroke::new(s.width * scale)
        .with_caps(match s.cap {
            Cap::Butt => kurbo::Cap::Butt,
            Cap::Round => kurbo::Cap::Round,
            Cap::Square => kurbo::Cap::Square,
        })
        .with_join(match s.join {
            Join::Miter => kurbo::Join::Miter,
            Join::Round => kurbo::Join::Round,
            Join::Bevel => kurbo::Join::Bevel,
        })
        .with_miter_limit(s.miter.max(1.0));
    let dash: Vec<f64> = s.dash.iter().map(|d| d.max(0.0) * scale).collect();
    if dash.iter().sum::<f64>() > 0.1 {
        k = k.with_dashes(s.dash_offset * scale, dash);
    }
    k
}

/// Çizginin dolgu olarak dış hattı (tuval koordinatları).
pub fn outline_stroke(shape: &Shape, stroke: &StrokeStyle) -> BezPath {
    let path = shape.path();
    let k = kurbo_stroke(stroke, affine_scale(shape.affine()));
    let mut out = kurbo::stroke(path.iter(), &k, &kurbo::StrokeOpts::default(), TOLERANCE);
    for a in arrow_paths(&path, stroke, affine_scale(shape.affine())) {
        out.extend(a.iter());
    }
    out
}

/// Açık alt yolların uçlarına ok başı dolguları.
pub fn arrow_paths(path: &BezPath, s: &StrokeStyle, scale: f64) -> Vec<BezPath> {
    let mut out = Vec::new();
    if s.start_arrow == Arrow::None && s.end_arrow == Arrow::None {
        return out;
    }
    let w = (s.width * scale).max(0.5);
    let emit = |first: Option<PathSeg>, last: Option<PathSeg>, out: &mut Vec<BezPath>| {
        if let Some(f) = first {
            if let Some(a) = arrow_at(s.start_arrow, f.eval(0.0), -tangent(&f, 0.0), w) {
                out.push(a);
            }
        }
        if let Some(l) = last {
            if let Some(a) = arrow_at(s.end_arrow, l.eval(1.0), tangent(&l, 1.0), w) {
                out.push(a);
            }
        }
    };
    let (mut first, mut last): (Option<PathSeg>, Option<PathSeg>) = (None, None);
    let (mut start, mut cur) = (Point::ZERO, Point::ZERO);
    for el in path.elements() {
        let seg = match *el {
            PathEl::MoveTo(p) => {
                emit(first.take(), last.take(), &mut out);
                start = p;
                cur = p;
                continue;
            }
            PathEl::LineTo(p) => PathSeg::Line(Line::new(cur, p)),
            PathEl::QuadTo(c, p) => PathSeg::Quad(kurbo::QuadBez::new(cur, c, p)),
            PathEl::CurveTo(c1, c2, p) => PathSeg::Cubic(CubicBez::new(cur, c1, c2, p)),
            PathEl::ClosePath => {
                // Kapalı alt yolda ok başı yok.
                first = None;
                last = None;
                cur = start;
                continue;
            }
        };
        cur = seg.eval(1.0);
        if first.is_none() {
            first = Some(seg);
        }
        last = Some(seg);
    }
    emit(first, last, &mut out);
    out
}

fn tangent(seg: &PathSeg, t: f64) -> Vec2 {
    let d = match seg {
        PathSeg::Line(l) => l.p1 - l.p0,
        PathSeg::Quad(q) => q.deriv().eval(t).to_vec2(),
        PathSeg::Cubic(c) => {
            let v = c.deriv().eval(t).to_vec2();
            if v.hypot() < 1e-9 {
                // Tutamak uç noktayla çakışıyor: kirişe bak.
                c.p3 - c.p0
            } else {
                v
            }
        }
    };
    let n = d.normalize();
    if n.is_finite() { n } else { Vec2::new(1.0, 0.0) }
}

/// `p` ucunda, `dir` (dışarı doğru) yönünde ok başı.
fn arrow_at(kind: Arrow, p: Point, dir: Vec2, w: f64) -> Option<BezPath> {
    let len = (w * 3.0).max(4.0);
    let half = (w * 1.6).max(3.0);
    let n = Vec2::new(-dir.y, dir.x);
    let mut b = BezPath::new();
    match kind {
        Arrow::None => return None,
        Arrow::Triangle => {
            let tip = p + dir * len * 0.35;
            let base = tip - dir * len;
            b.move_to(tip);
            b.line_to(base + n * half);
            b.line_to(base - n * half);
            b.close_path();
        }
        Arrow::Open => {
            let tip = p;
            let base = tip - dir * len;
            let mut l = BezPath::new();
            l.move_to(base + n * half);
            l.line_to(tip);
            l.line_to(base - n * half);
            let k =
                kurbo::Stroke::new(w).with_join(kurbo::Join::Miter).with_caps(kurbo::Cap::Round);
            return Some(kurbo::stroke(l.iter(), &k, &kurbo::StrokeOpts::default(), TOLERANCE));
        }
        Arrow::Circle => {
            return Some(kurbo::Circle::new(p, half * 0.9).to_path(TOLERANCE));
        }
        Arrow::Square => {
            let h = half * 0.85;
            let c = [p + (n + dir) * h, p + (n - dir) * h, p - (n + dir) * h, p - (n - dir) * h];
            b.move_to(c[0]);
            b.line_to(c[1]);
            b.line_to(c[2]);
            b.line_to(c[3]);
            b.close_path();
        }
        Arrow::Bar => {
            let t = w.max(1.0) / 2.0;
            let c = [
                p + n * half + dir * t,
                p - n * half + dir * t,
                p - n * half - dir * t,
                p + n * half - dir * t,
            ];
            b.move_to(c[0]);
            b.line_to(c[1]);
            b.line_to(c[2]);
            b.line_to(c[3]);
            b.close_path();
        }
    }
    Some(b)
}

/// Şekillerin birleşik sınırları.
pub fn union_bounds<'a>(shapes: impl IntoIterator<Item = &'a Shape>) -> Option<Rect> {
    shapes.into_iter().map(|s| s.bounds()).reduce(|a, b| a.union(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Geometry;

    #[test]
    fn primitives_convert_to_equivalent_paths() {
        for g in [
            Geometry::Rect { x: 10.0, y: 10.0, w: 40.0, h: 20.0, radius: 0.0 },
            Geometry::Rect { x: 10.0, y: 10.0, w: 40.0, h: 20.0, radius: 6.0 },
            Geometry::Ellipse { cx: 30.0, cy: 30.0, rx: 20.0, ry: 10.0 },
            Geometry::Star { cx: 0.0, cy: 0.0, outer: 10.0, inner: 4.0, points: 5, rotation: 0.0 },
        ] {
            let a = g.to_path().area().abs();
            let b = subpaths_to_path(&g.to_subpaths()).area().abs();
            assert!((a - b).abs() / a < 0.01, "{}: {a} ≠ {b}", g.label());
        }
    }

    #[test]
    fn path_roundtrip_through_nodes() {
        let g = Geometry::Ellipse { cx: 0.0, cy: 0.0, rx: 10.0, ry: 10.0 };
        let p = subpaths_to_path(&g.to_subpaths());
        let subs = path_to_subpaths(&p);
        assert_eq!(subs.len(), 1);
        assert!(subs[0].closed);
        assert_eq!(subs[0].nodes.len(), 4);
        let again = subpaths_to_path(&subs);
        assert!((again.area() - p.area()).abs() < 1e-6);
    }

    #[test]
    fn insert_node_keeps_shape_and_hit_test() {
        let g = Geometry::Ellipse { cx: 50.0, cy: 50.0, rx: 30.0, ry: 20.0 };
        let mut subs = g.to_subpaths();
        let before = subpaths_to_path(&subs).area();
        let i = insert_node(&mut subs[0], 1, 0.5).expect("eklenmeli");
        assert_eq!(subs[0].nodes.len(), 5);
        assert_eq!(i, 2);
        assert!((subpaths_to_path(&subs).area() - before).abs() < 1e-6);

        let s = Shape::new("e", g).with_fill([0, 0, 0, 255]);
        assert!(s.hit(Point::new(50.0, 50.0), 0.0));
        assert!(!s.hit(Point::new(85.0, 50.0), 1.0));
        let line = Shape::new("l", Geometry::Line { x1: 0.0, y1: 0.0, x2: 100.0, y2: 0.0 })
            .with_stroke([0, 0, 0, 255], 4.0);
        assert!(line.hit(Point::new(50.0, 1.5), 0.5));
        assert!(!line.hit(Point::new(50.0, 6.0), 0.5));
    }

    #[test]
    fn freehand_fit_reduces_points() {
        let pts: Vec<Point> = (0..200)
            .map(|i| {
                let a = i as f64 / 200.0 * std::f64::consts::PI;
                Point::new(100.0 * a.cos(), 100.0 * a.sin())
            })
            .collect();
        let s = fit_freehand(&pts, 0.5, false);
        assert!(s.nodes.len() < 12, "{}", s.nodes.len());
        let p = subpaths_to_path(std::slice::from_ref(&s));
        assert!(distance_to_path(&p, Point::new(0.0, 100.0)) < 1.5);
    }

    #[test]
    fn transformed_keeps_parametric_when_possible() {
        let r = Geometry::Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0, radius: 2.0 };
        let t = r.transformed(Affine::translate((5.0, 5.0)) * Affine::scale(2.0));
        assert_eq!(t, Geometry::Rect { x: 5.0, y: 5.0, w: 20.0, h: 20.0, radius: 4.0 });
        let rot = r.transformed(Affine::rotate(0.3));
        assert!(matches!(rot, Geometry::Path { .. }));
    }

    #[test]
    fn arrows_only_on_open_paths() {
        let mut s = StrokeStyle::solid([0, 0, 0, 255], 2.0);
        s.end_arrow = Arrow::Triangle;
        s.start_arrow = Arrow::Circle;
        let line = Geometry::Line { x1: 0.0, y1: 0.0, x2: 50.0, y2: 0.0 }.to_path();
        assert_eq!(arrow_paths(&line, &s, 1.0).len(), 2);
        let rect = Geometry::Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0, radius: 0.0 }.to_path();
        assert!(arrow_paths(&rect, &s, 1.0).is_empty());
    }
}
