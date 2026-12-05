//! Geometri üretimi: PDF yollarını ve metinleri WebGL vertex arabelleğine çevirir.
//!
//! Her çizim işlemi (dolgu, anahat, metin) `Vertex` dizisi olarak ifade edilir.
//! Bu diziler ardından `RenderTarget` tarafından WebGL arabelleğine yüklenip
//! çizilir.

use crate::content::path::PathSegment;
use crate::content::text::TextRun;

/// Tek bir kenarlı üçgen şiridi başı.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// Renk bileşenleri (render katmanına özel).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn black() -> Self {
        Self::new(0.0, 0.0, 0.0, 1.0)
    }
}

/// Çizim komutu kümesi.
#[derive(Debug, Clone)]
pub enum Geometry {
    /// Üçgen şiridi (fill).
    FillTriangles { vertices: Vec<Vertex>, color: Color },

    /// Üçgen şiridi (stroke).
    StrokeTriangles { vertices: Vec<Vertex>, color: Color },

    /// Metin kareleri (glyph konturu bulunamadığında kullanılan geri dönüş).
    TextQuads { vertices: Vec<Vertex>, color: Color },
}

/// Nokta çifti (f64).
type Pt = (f64, f64);

/// Vektör yardımcı fonksiyonları.
fn pt_sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}
fn pt_len(a: Pt) -> f64 {
    (a.0 * a.0 + a.1 * a.1).sqrt()
}
fn pt_unit(a: Pt) -> Pt {
    let l = pt_len(a);
    if l < 1e-12 {
        (0.0, 0.0)
    } else {
        (a.0 / l, a.1 / l)
    }
}
fn pt_normal(a: Pt) -> Pt {
    let u = pt_unit(a);
    (-u.1, u.0)
}

fn flatten_curve(from: Pt, x1: f64, y1: f64, x2: f64, y2: f64, to: Pt) -> Vec<Pt> {
    (1..=12)
        .map(|step| {
            let t = step as f64 / 12.0;
            let mt = 1.0 - t;
            (
                mt.powi(3) * from.0
                    + 3.0 * mt.powi(2) * t * x1
                    + 3.0 * mt * t.powi(2) * x2
                    + t.powi(3) * to.0,
                mt.powi(3) * from.1
                    + 3.0 * mt.powi(2) * t * y1
                    + 3.0 * mt * t.powi(2) * y2
                    + t.powi(3) * to.1,
            )
        })
        .collect()
}

fn flatten_quadratic(from: Pt, control: Pt, to: Pt) -> Vec<Pt> {
    (1..=8)
        .map(|step| {
            let t = step as f64 / 8.0;
            let mt = 1.0 - t;
            (
                mt * mt * from.0 + 2.0 * mt * t * control.0 + t * t * to.0,
                mt * mt * from.1 + 2.0 * mt * t * control.1 + t * t * to.1,
            )
        })
        .collect()
}

fn contours(segments: &[PathSegment]) -> Vec<Vec<Pt>> {
    let mut result = Vec::new();
    let mut contour = Vec::new();
    let mut current: Option<Pt> = None;
    let mut start: Option<Pt> = None;

    for seg in segments {
        match seg {
            PathSegment::MoveTo { x, y } => {
                if contour.len() >= 3 {
                    result.push(std::mem::take(&mut contour));
                } else {
                    contour.clear();
                }
                current = Some((*x, *y));
                start = Some((*x, *y));
                contour.push((*x, *y));
            }
            PathSegment::LineTo { x, y } => {
                if current.is_some() {
                    contour.push((*x, *y));
                }
                current = Some((*x, *y));
            }
            PathSegment::CubicBezier {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                if let Some(from) = current {
                    let points = flatten_curve(from, *x1, *y1, *x2, *y2, (*x3, *y3));
                    contour.extend(points);
                }
                current = Some((*x3, *y3));
            }
            PathSegment::QuadraticBezier { x1, y1, x2, y2 } => {
                if let Some(from) = current {
                    contour.extend(flatten_quadratic(from, (*x1, *y1), (*x2, *y2)));
                }
                current = Some((*x2, *y2));
            }
            PathSegment::Close => {
                if let (Some(c), Some(s)) = (current, start) {
                    if c != s {
                        contour.push(s);
                    }
                }
                current = start;
            }
        }
    }
    if contour.len() >= 3 {
        if contour.first() == contour.last() {
            contour.pop();
        }
        result.push(contour);
    }
    result
}

fn cross(a: Pt, b: Pt, c: Pt) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn point_in_triangle(point: Pt, a: Pt, b: Pt, c: Pt) -> bool {
    let ab = cross(a, b, point);
    let bc = cross(b, c, point);
    let ca = cross(c, a, point);
    (ab >= 0.0 && bc >= 0.0 && ca >= 0.0) || (ab <= 0.0 && bc <= 0.0 && ca <= 0.0)
}

fn signed_area(points: &[Pt]) -> f64 {
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .take(points.len())
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum::<f64>()
        / 2.0
}

fn point_in_polygon(point: Pt, polygon: &[Pt]) -> bool {
    let mut inside = false;
    for (a, b) in polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .take(polygon.len())
    {
        if (a.1 > point.1) != (b.1 > point.1)
            && point.0 < (b.0 - a.0) * (point.1 - a.1) / (b.1 - a.1) + a.0
        {
            inside = !inside;
        }
    }
    inside
}

fn bridge_hole(mut outer: Vec<Pt>, hole: &[Pt]) -> Vec<Pt> {
    let hole_index = hole
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then_with(|| b.1.total_cmp(&a.1)))
        .map(|(index, _)| index)
        .unwrap_or(0);
    let hole_point = hole[hole_index];
    let outer_index = outer
        .iter()
        .enumerate()
        .filter(|(_, point)| point.0 >= hole_point.0)
        .min_by(|(_, a), (_, b)| {
            let da = (a.0 - hole_point.0).hypot(a.1 - hole_point.1);
            let db = (b.0 - hole_point.0).hypot(b.1 - hole_point.1);
            da.total_cmp(&db)
        })
        .map(|(index, _)| index)
        .or_else(|| {
            outer
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
                .map(|(index, _)| index)
        })
        .unwrap_or(0);

    let mut merged = Vec::with_capacity(outer.len() + hole.len() + 2);
    merged.extend_from_slice(&outer[..=outer_index]);
    let reverse = signed_area(&outer).signum() == signed_area(hole).signum();
    merged.push(hole_point);
    for offset in 1..hole.len() {
        let index = if reverse {
            (hole_index + hole.len() - offset) % hole.len()
        } else {
            (hole_index + offset) % hole.len()
        };
        merged.push(hole[index]);
    }
    merged.push(hole_point);
    merged.push(outer[outer_index]);
    merged.extend_from_slice(&outer[outer_index + 1..]);
    outer = merged;
    outer
}

fn triangulate_contour(points: &[Pt]) -> Vec<[Pt; 3]> {
    if points.len() < 3 {
        return Vec::new();
    }
    let mut indices: Vec<usize> = (0..points.len()).collect();
    let area = signed_area(points);
    if area < 0.0 {
        indices.reverse();
    }
    let mut triangles = Vec::new();
    while indices.len() > 3 {
        let mut clipped = false;
        for index in 0..indices.len() {
            let prev = indices[(index + indices.len() - 1) % indices.len()];
            let current = indices[index];
            let next = indices[(index + 1) % indices.len()];
            if cross(points[prev], points[current], points[next]) <= 1e-12 {
                continue;
            }
            if indices.iter().any(|candidate| {
                *candidate != prev
                    && *candidate != current
                    && *candidate != next
                    && points[*candidate] != points[prev]
                    && points[*candidate] != points[current]
                    && points[*candidate] != points[next]
                    && point_in_triangle(
                        points[*candidate],
                        points[prev],
                        points[current],
                        points[next],
                    )
            }) {
                continue;
            }
            triangles.push([points[prev], points[current], points[next]]);
            indices.remove(index);
            clipped = true;
            break;
        }
        if !clipped {
            return Vec::new();
        }
    }
    if indices.len() == 3 {
        triangles.push([points[indices[0]], points[indices[1]], points[indices[2]]]);
    }
    triangles
}

/// Anahat yolu için çizgi segmentlerini bir araya getirir.
/// Glif konturlarını alan büyüklüğüne göre doldurur: en büyük kontur dış
/// sınır, küçükler iç boşluk (delik) olarak işlenir. Yazı tiplerinde kontur
/// yönelişleri tutarlı olmadığından genel winding kuralı yerine bu yöntem
/// kullanılır.
fn fill_glyph_contours(segments: &[PathSegment], color: Color) -> Geometry {
    // Her konturu ayrı üçgenleştir, sonra üçgen merkezini tüm konturlara
    // göre even-odd testine tabi tut. Böylece delikler doğru çıkar, bağımsız
    // konturlar (i noktası vb.) kaybolmaz.
    let contours = contours(segments);
    let mut vertices = Vec::new();
    for contour in &contours {
        for triangle in triangulate_contour(contour) {
            let center = (
                (triangle[0].0 + triangle[1].0 + triangle[2].0) / 3.0,
                (triangle[0].1 + triangle[1].1 + triangle[2].1) / 3.0,
            );
            let crossings = contours
                .iter()
                .filter(|other| point_in_polygon(center, other))
                .count();
            if crossings % 2 == 1 {
                for point in triangle {
                    vertices.push(vertex(point.0, point.1, &color));
                }
            }
        }
    }
    Geometry::FillTriangles { vertices, color }
}

fn stroke_segments(segments: &[PathSegment]) -> Vec<(Pt, Pt)> {
    let mut out: Vec<(Pt, Pt)> = Vec::new();
    let mut current: Option<Pt> = None;
    let mut sub_start: Option<Pt> = None;

    for seg in segments {
        match seg {
            PathSegment::MoveTo { x, y } => {
                current = Some((*x, *y));
                sub_start = Some((*x, *y));
            }
            PathSegment::LineTo { x, y } => {
                if let Some(c) = current {
                    out.push((c, (*x, *y)));
                }
                current = Some((*x, *y));
            }
            PathSegment::CubicBezier {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => {
                if let Some(c) = current {
                    let points = flatten_curve(c, *x1, *y1, *x2, *y2, (*x3, *y3));
                    let mut previous = c;
                    for point in points {
                        out.push((previous, point));
                        previous = point;
                    }
                }
                current = Some((*x3, *y3));
            }
            PathSegment::QuadraticBezier { x1, y1, x2, y2 } => {
                if let Some(c) = current {
                    let points = flatten_quadratic(c, (*x1, *y1), (*x2, *y2));
                    let mut previous = c;
                    for point in points {
                        out.push((previous, point));
                        previous = point;
                    }
                }
                current = Some((*x2, *y2));
            }
            PathSegment::Close => {
                if let (Some(c), Some(s)) = (current, sub_start) {
                    if c != s {
                        out.push((c, s));
                    }
                }
                current = sub_start;
            }
        }
    }
    out
}

/// Dikdörtgen çizgi segmentini kenar vektörüyle quad'a dönüştürür.
fn line_quad(p0: Pt, p1: Pt, width: f64) -> Vec<Pt> {
    let dir = pt_sub(p1, p0);
    let n = pt_normal(dir);
    let hw = width / 2.0;

    vec![
        (p0.0 - n.0 * hw, p0.1 - n.1 * hw),
        (p0.0 + n.0 * hw, p0.1 + n.1 * hw),
        (p1.0 + n.0 * hw, p1.1 + n.1 * hw),
        (p1.0 - n.0 * hw, p1.1 - n.1 * hw),
    ]
}

/// Path'i dolgu geometrisine çevirir.
pub fn fill_geometry(path_segments: &[PathSegment], color: Color) -> Geometry {
    fill_geometry_with_winding(
        path_segments,
        color,
        crate::content::state::WindingRule::NonZero,
    )
}

pub fn fill_geometry_with_winding(
    path_segments: &[PathSegment],
    color: Color,
    winding: crate::content::state::WindingRule,
) -> Geometry {
    let mut vertices = Vec::new();
    let all_contours = contours(path_segments);
    let mut depth = vec![0usize; all_contours.len()];
    for (index, contour) in all_contours.iter().enumerate() {
        if contour.is_empty() {
            continue;
        }
        // En sağdaki nokta dış konturun kenarında, iç konturun (deliğin)
        // ise dış konturun içinde kalır; ilk noktadan daha güvenilir.
        let point = *contour
            .iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or(&contour[0]);
        depth[index] = all_contours
            .iter()
            .enumerate()
            .filter(|(other, candidate)| {
                *other != index && candidate.len() >= 3 && point_in_polygon(point, candidate)
            })
            .count();
    }
    for (index, contour) in all_contours.iter().enumerate() {
        let is_hole = match winding {
            crate::content::state::WindingRule::EvenOdd => depth[index] % 2 == 1,
            crate::content::state::WindingRule::NonZero => {
                let area = signed_area(contour);
                all_contours.iter().enumerate().any(|(other, candidate)| {
                    other != index
                        && depth[other] + 1 == depth[index]
                        && point_in_polygon(contour[0], candidate)
                        && signed_area(candidate).signum() != area.signum()
                })
            }
        };
        if is_hole {
            continue;
        }        let mut merged = contour.clone();
        for (hole_index, hole) in all_contours.iter().enumerate() {
            if depth[hole_index] == depth[index] + 1
                && point_in_polygon(hole[0], contour)
                && match winding {
                    crate::content::state::WindingRule::EvenOdd => true,
                    crate::content::state::WindingRule::NonZero => {
                        signed_area(hole).signum() != signed_area(contour).signum()
                    }
                }
            {
                merged = bridge_hole(merged, hole);
            }
        }
        for triangle in triangulate_contour(&merged) {
            for point in triangle {
                vertices.push(vertex(point.0, point.1, &color));
            }
        }
    }
    Geometry::FillTriangles { vertices, color }
}

/// Üçgen şiridini üçgenlere ayırır (kırpma için).
///
/// Geometri üçgen şiridiyse doğrudan üçgenler döner; diğer geometriler
/// için boş sonuç üretilir.
pub fn triangles_of(geometry: &Geometry) -> Vec<[Vertex; 3]> {
    let Geometry::FillTriangles { vertices, .. } = geometry else {
        return Vec::new();
    };
    vertices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|chunk| [chunk[0], chunk[1], chunk[2]])
        .collect()
}

/// Bir üçgeni konveks bir üçgen ile keser (Sutherland–Hodgman).
///
/// `clip` üçgeni saat yönünün tersine yönlendirilmiş olmalıdır (üçgenin içi
/// kenarların sol tarafındadır). Kesişim noktalarının renkleri, kesilen kenar
/// üzerinde doğrusal olarak ara değerlenir.
///
/// Dönen değer, kesilmiş üçgen parçalarıdır; kesişim yoksa boş vektördür.
pub fn clip_triangle(subject: &[Vertex; 3], clip: &[Vertex; 3]) -> Vec<[Vertex; 3]> {
    let mut polygon: Vec<Vertex> = subject.to_vec();
    for edge in 0..3 {
        if polygon.is_empty() {
            return Vec::new();
        }
        let a = clip[edge];
        let b = clip[(edge + 1) % 3];
        let mut output: Vec<Vertex> = Vec::with_capacity(polygon.len() + 1);
        for index in 0..polygon.len() {
            let current = polygon[index];
            let next = polygon[(index + 1) % polygon.len()];
            let current_inside = is_left_of(&a, &b, &current);
            let next_inside = is_left_of(&a, &b, &next);
            if current_inside {
                output.push(current);
            }
            if current_inside != next_inside {
                if let Some(point) = segment_intersection(&a, &b, &current, &next) {
                    output.push(point);
                }
            }
        }
        polygon = output;
    }

    // Üçgenler hâlinde yelpaz (fan) olarak dağıt.
    let mut triangles = Vec::new();
    for index in 1..polygon.len().saturating_sub(1) {
        triangles.push([polygon[0], polygon[index], polygon[index + 1]]);
    }
    triangles
}

/// Üçgen şiridini, verilen üçgenler kümesiyle keser.
///
/// Sonuç, özne üçgenlerin kırpma bölgesiyle kesişimidir (birleşim).
pub fn clip_triangles(subject: &[Vertex], clip: &[[Vertex; 3]]) -> Vec<Vertex> {
    let mut out = Vec::new();
    if clip.is_empty() {
        out.extend_from_slice(subject);
        return out;
    }
    for triangle in subject.as_chunks::<3>().0 {
        let subject_triangle = [triangle[0], triangle[1], triangle[2]];
        for clip_tri in clip {
            for piece in clip_triangle(&subject_triangle, clip_tri) {
                out.extend_from_slice(&piece);
            }
        }
    }
    out
}

/// Nokta, `a`→`b` yönlü kenarın sol tarafında mı?
fn is_left_of(a: &Vertex, b: &Vertex, point: &Vertex) -> bool {
    let cross = (b.x - a.x) * (point.y - a.y) - (b.y - a.y) * (point.x - a.x);
    cross >= 0.0
}

/// `a`→`b` çizgisi ile `c`→`d` doğru parçasının kesişim noktası.
///
/// Renk, `c`→`d` kenarı üzerindeki konuma göre ara değerlenir.
fn segment_intersection(a: &Vertex, b: &Vertex, c: &Vertex, d: &Vertex) -> Option<Vertex> {
    let rx = b.x - a.x;
    let ry = b.y - a.y;
    let sx = d.x - c.x;
    let sy = d.y - c.y;
    let denominator = rx * sy - ry * sx;
    if denominator.abs() < 1e-12 {
        return None;
    }
    let t = ((c.x - a.x) * sy - (c.y - a.y) * sx) / denominator;
    let px = a.x + t * rx;
    let py = a.y + t * ry;
    // Kesişim noktasının `c`→`d` üzerindeki konumu (renk ara değerlemesi için).
    let u = if sx.abs() >= sy.abs() {
        if sx.abs() < 1e-12 {
            0.0
        } else {
            (px - c.x) / sx
        }
    } else if sy.abs() < 1e-12 {
        0.0
    } else {
        (py - c.y) / sy
    };
    let u = u.clamp(0.0, 1.0);
    Some(Vertex {
        x: px,
        y: py,
        r: c.r + (d.r - c.r) * u,
        g: c.g + (d.g - c.g) * u,
        b: c.b + (d.b - c.b) * u,
        a: c.a + (d.a - c.a) * u,
    })
}

/// Konveks bir poligonla (ör. çokgenle yaklaşıklandırılmış daire) bir
/// poligonu keser (Sutherland–Hodgman).
///
/// Kesilen poligonun köşeleri döndürülür; kesişim noktalarının renkleri,
/// kesilen kenar üzerinde doğrusal olarak ara değerlenir.
pub fn clip_polygon_by_convex(subject: &[Vertex], clip: &[Vertex]) -> Vec<Vertex> {
    if clip.len() < 3 {
        return subject.to_vec();
    }
    let mut polygon: Vec<Vertex> = subject.to_vec();
    for edge in 0..clip.len() {
        if polygon.is_empty() {
            return Vec::new();
        }
        let a = clip[edge];
        let b = clip[(edge + 1) % clip.len()];
        let mut output: Vec<Vertex> = Vec::with_capacity(polygon.len() + 1);
        for index in 0..polygon.len() {
            let current = polygon[index];
            let next = polygon[(index + 1) % polygon.len()];
            let current_inside = is_left_of(&a, &b, &current);
            let next_inside = is_left_of(&a, &b, &next);
            if current_inside {
                output.push(current);
            }
            if current_inside != next_inside {
                if let Some(point) = segment_intersection(&a, &b, &current, &next) {
                    output.push(point);
                }
            }
        }
        polygon = output;
    }
    polygon
}

/// Geometrinin alfa değerlerini çarpanla ölçekler.
///
/// Non-stroking alpha constant (`ca`) uygulanırken kullanılır.
pub fn scale_alpha(geometry: &Geometry, factor: f64) -> Geometry {
    let factor = factor.clamp(0.0, 1.0) as f32;
    match geometry {
        Geometry::FillTriangles { vertices, color } => Geometry::FillTriangles {
            vertices: vertices
                .iter()
                .map(|vertex| Vertex {
                    a: vertex.a * factor,
                    ..*vertex
                })
                .collect(),
            color: Color::new(color.r, color.g, color.b, color.a * factor),
        },
        Geometry::StrokeTriangles { vertices, color } => Geometry::StrokeTriangles {
            vertices: vertices
                .iter()
                .map(|vertex| Vertex {
                    a: vertex.a * factor,
                    ..*vertex
                })
                .collect(),
            color: Color::new(color.r, color.g, color.b, color.a * factor),
        },
        Geometry::TextQuads { vertices, color } => Geometry::TextQuads {
            vertices: vertices
                .iter()
                .map(|vertex| Vertex {
                    a: vertex.a * factor,
                    ..*vertex
                })
                .collect(),
            color: Color::new(color.r, color.g, color.b, color.a * factor),
        },
    }
}

/// Path'i anahat geometrisine çevirir.
pub fn stroke_geometry(path_segments: &[PathSegment], line_width: f64, color: Color) -> Geometry {
    let segs = stroke_segments(path_segments);
    let mut vertices = Vec::new();
    for (p0, p1) in &segs {
        let quad = line_quad(*p0, *p1, line_width);
        let v0 = vertex(quad[0].0, quad[0].1, &color);
        let v1 = vertex(quad[1].0, quad[1].1, &color);
        let v2 = vertex(quad[2].0, quad[2].1, &color);
        let v3 = vertex(quad[3].0, quad[3].1, &color);
        // İki üçgen: (v0,v1,v2) ve (v0,v2,v3)
        vertices.push(v0);
        vertices.push(v1);
        vertices.push(v2);
        vertices.push(v0);
        vertices.push(v2);
        vertices.push(v3);
    }
    Geometry::StrokeTriangles { vertices, color }
}

/// Metin rununu üçgenlere çevirir (glyph konturu varsa onu kullanır).
///
/// Her karakter kendi rengiyle (`ch.color`) çizilir; PDF'de `rg`/`g`/`k`
/// operatörleri metin bloğunun ortasında renk değiştirebilir.
pub fn text_geometry(run: &TextRun, fallback_color: Color) -> Geometry {
    let mut vertices = Vec::new();
    let mut has_outline = false;
    for ch in &run.chars {
        let color = content_color(ch.color.clone(), fallback_color);
        if let Some(outlines) = &ch.outline {
            has_outline = true;
            // Tüm konturları TEK geometride birleştir; ayrı ayrı doldurulursa
            // iç boşluklar (o/a/e delikleri) kapanır.
            let mut all_segments = Vec::new();
            for outline in outlines {
                all_segments.extend(
                    outline
                        .iter()
                        .map(|segment| scale_text_segment(segment, ch.x, ch.y, run.font_size)),
                );
            }
            if let Geometry::FillTriangles {
                vertices: outline_vertices,
                ..
            } = fill_glyph_contours(&all_segments, color) {
                vertices.extend(outline_vertices);
            }
            continue;
        }
        // Konturu olmayan karakterlerde (gömülü programı olmayan fontlar)
        // quad çizimi "nokta" çöpü üretir; geçerli genişlik yoksa atla.
        let has_width = ch.width > 0.0 || ch.advance.abs() > 0.0;
        if !has_width {
            continue;
        }
        let cx = ch.x;
        let cy = ch.y;
        let width = if ch.width > 0.0 {
            ch.width / 1000.0 * run.font_size
        } else {
            ch.advance.abs()
        };
        let width = width.max(run.font_size * 0.05);
        let height = run.font_size;
        let quad = [
            vertex(cx, cy, &color),
            vertex(cx + width, cy, &color),
            vertex(cx + width, cy + height, &color),
            vertex(cx, cy, &color),
            vertex(cx + width, cy + height, &color),
            vertex(cx, cy + height, &color),
        ];
        vertices.extend_from_slice(&quad);
    }

    if !has_outline {
        // Gömülü programı olmayan (sistem) fontlar için kontur yoktur;
        // quad fallback'i "nokta/blok" çöpü üretir, bu yüzden hiç çizme.
        return Geometry::FillTriangles {
            vertices: Vec::new(),
            color: fallback_color,
        };
    }
    Geometry::FillTriangles {
        vertices,
        color: fallback_color,
    }
}

/// Metin anahat geometrisi; her karakter kendi anahat rengini kullanır.
pub fn text_stroke_geometry(run: &TextRun, fallback_color: Color, line_width: f64) -> Geometry {
    let mut vertices = Vec::new();
    for ch in &run.chars {
        let color = content_color(ch.stroke_color.clone(), fallback_color);
        let outlines = ch.outline.clone().unwrap_or_else(|| {
            let width = if ch.width > 0.0 {
                ch.width / 1000.0
            } else {
                (ch.advance.abs() / run.font_size).max(0.05)
            };
            vec![vec![
                PathSegment::MoveTo { x: 0.0, y: 0.0 },
                PathSegment::LineTo { x: width, y: 0.0 },
                PathSegment::LineTo { x: width, y: 1.0 },
                PathSegment::LineTo { x: 0.0, y: 1.0 },
                PathSegment::Close,
            ]]
        });
        for outline in outlines {
            let segments = outline
                .iter()
                .map(|segment| scale_text_segment(segment, ch.x, ch.y, run.font_size))
                .collect::<Vec<_>>();
            if let Geometry::StrokeTriangles {
                vertices: outline_vertices,
                ..
            } = stroke_geometry(&segments, line_width, color)
            {
                vertices.extend(outline_vertices);
            }
        }
    }
    Geometry::StrokeTriangles {
        vertices,
        color: fallback_color,
    }
}

/// Metin kırpma geometrisi (glyph konturlarından).
pub fn text_clip_geometry(run: &TextRun) -> Geometry {
    let mut vertices = Vec::new();
    for ch in &run.chars {
        if let Some(outlines) = &ch.outline {
            for outline in outlines {
                let segments = outline
                    .iter()
                    .map(|segment| scale_text_segment(segment, ch.x, ch.y, run.font_size))
                    .collect::<Vec<_>>();
                if let Geometry::FillTriangles {
                    vertices: outline_vertices,
                    ..
                } = fill_geometry(&segments, Color::black())
                {
                    vertices.extend(outline_vertices);
                }
            }
        }
    }
    Geometry::FillTriangles {
        vertices,
        color: Color::black(),
    }
}

/// `content::color::Color` değerini render katmanı rengine çevirir.
fn content_color(color: crate::content::color::Color, _fallback: Color) -> Color {
    match color {
        crate::content::color::Color::Gray(g) => Color::new(g as f32, g as f32, g as f32, 1.0),
        crate::content::color::Color::Rgb(r, g, b) => Color::new(r as f32, g as f32, b as f32, 1.0),
        crate::content::color::Color::Cmyk(c, m, y, k) => {
            let r = (1.0 - c) * (1.0 - k);
            let g = (1.0 - m) * (1.0 - k);
            let b = (1.0 - y) * (1.0 - k);
            Color::new(r as f32, g as f32, b as f32, 1.0)
        }
        // Desen (pattern) renkleri doğrudan RGBA'ya çevrilemez; render
        // katmanında desen ayrı uygulanır.
        crate::content::color::Color::Pattern(_) => Color::new(0.5, 0.5, 0.5, 1.0),
    }
}

fn scale_text_segment(segment: &PathSegment, x: f64, y: f64, scale: f64) -> PathSegment {
    // TrueType glifleri yukarı yönlü Y eksenindedir; raster aşağı yönlü
    // olduğundan Y'yi çeviriyoruz.
    let point = |px: f64, py: f64| (x + px * scale, y - py * scale);
    match *segment {
        PathSegment::MoveTo { x: px, y: py } => {
            let (x, y) = point(px, py);
            PathSegment::MoveTo { x, y }
        }
        PathSegment::LineTo { x: px, y: py } => {
            let (x, y) = point(px, py);
            PathSegment::LineTo { x, y }
        }
        PathSegment::QuadraticBezier { x1, y1, x2, y2 } => {
            let (x1, y1) = point(x1, y1);
            let (x2, y2) = point(x2, y2);
            PathSegment::QuadraticBezier { x1, y1, x2, y2 }
        }
        PathSegment::CubicBezier {
            x1,
            y1,
            x2,
            y2,
            x3,
            y3,
        } => {
            let (x1, y1) = point(x1, y1);
            let (x2, y2) = point(x2, y2);
            let (x3, y3) = point(x3, y3);
            PathSegment::CubicBezier {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            }
        }
        PathSegment::Close => PathSegment::Close,
    }
}

fn vertex(x: f64, y: f64, color: &Color) -> Vertex {
    Vertex {
        x: x as f32,
        y: y as f32,
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::path::Path;
    use crate::content::text::{TextChar, TextRenderingMode, TextRun};

    #[test]
    fn rect_fill_produces_triangles() {
        let mut path = Path::new();
        path.rect(0.0, 0.0, 100.0, 50.0);
        let segments: Vec<PathSegment> = path.segments().to_vec();
        let geo = fill_geometry(&segments, Color::black());
        match &geo {
            Geometry::FillTriangles { vertices, .. } => {
                assert!(!vertices.is_empty());
                assert!(vertices.len() % 3 == 0);
            }
            _ => panic!("FillTriangles bekleniyordu"),
        }
    }

    #[test]
    fn line_stroke_produces_quads() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.line_to(100.0, 0.0);
        let segments: Vec<PathSegment> = path.segments().to_vec();
        let geo = stroke_geometry(&segments, 2.0, Color::black());
        match &geo {
            Geometry::StrokeTriangles { vertices, .. } => {
                assert!(!vertices.is_empty());
                assert!(vertices.len() % 3 == 0);
            }
            _ => panic!("StrokeTriangles bekleniyordu"),
        }
    }

    #[test]
    fn empty_path_yields_empty_geometry() {
        let geo = fill_geometry(&[], Color::black());
        match &geo {
            Geometry::FillTriangles { vertices, .. } => assert!(vertices.is_empty()),
            _ => panic!("boş fill bekleniyordu"),
        }
    }

    #[test]
    fn text_run_produces_quads() {
        let run = TextRun {
            font_name: "F1".into(),
            font_size: 12.0,
            rendering_mode: TextRenderingMode::Fill,
            chars: vec![
                TextChar {
                    code: 0x41,
                    x: 0.0,
                    y: 0.0,
                    advance: 6.0,
                    width: 500.0,
                    outline: None,
                    ..Default::default()
                },
                TextChar {
                    code: 0x42,
                    x: 6.0,
                    y: 0.0,
                    advance: 6.0,
                    width: 500.0,
                    outline: None,
                    ..Default::default()
                },
            ],
        };
        let geo = text_geometry(&run, Color::black());
        match &geo {
            Geometry::FillTriangles { vertices, .. } => {
                assert!(vertices.is_empty()); // kontursuz metin çizilmez
            }
            _ => panic!("FillTriangles (boş) bekleniyordu"),
        }
    }

    #[test]
    fn glyph_outline_produces_fill_and_stroke_triangles() {
        let run = TextRun {
            font_name: "F1".into(),
            font_size: 10.0,
            rendering_mode: TextRenderingMode::FillStroke,
            chars: vec![TextChar {
                code: 0x41,
                x: 0.0,
                y: 0.0,
                advance: 5.0,
                width: 500.0,
                outline: Some(vec![vec![
                    PathSegment::MoveTo { x: 0.0, y: 0.0 },
                    PathSegment::LineTo { x: 1.0, y: 0.0 },
                    PathSegment::LineTo { x: 1.0, y: 1.0 },
                    PathSegment::LineTo { x: 0.0, y: 1.0 },
                    PathSegment::Close,
                ]]),
                ..Default::default()
            }],
        };
        assert!(matches!(
            text_geometry(&run, Color::black()),
            Geometry::FillTriangles { vertices, .. } if !vertices.is_empty()
        ));
        assert!(matches!(
            text_stroke_geometry(&run, Color::black(), 1.0),
            Geometry::StrokeTriangles { vertices, .. } if !vertices.is_empty()
        ));
    }

    #[test]
    fn even_odd_fill_leaves_a_hole_between_contours() {
        let mut path = Path::new();
        path.rect(0.0, 0.0, 100.0, 100.0);
        path.rect(25.0, 25.0, 50.0, 50.0);
        let geometry = fill_geometry_with_winding(
            path.segments(),
            Color::black(),
            crate::content::state::WindingRule::EvenOdd,
        );
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("FillTriangles bekleniyordu");
        };
        assert!(!vertices.is_empty());
        let (triangles, _) = vertices.as_chunks::<3>();
        assert!(!triangles.iter().any(|triangle| {
            let x = (triangle[0].x + triangle[1].x + triangle[2].x) / 3.0;
            let y = (triangle[0].y + triangle[1].y + triangle[2].y) / 3.0;
            (25.0..75.0).contains(&x) && (25.0..75.0).contains(&y)
        }));
    }

    #[test]
    fn concave_fill_is_triangulated_without_fan_overlap() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.line_to(100.0, 0.0);
        path.line_to(100.0, 40.0);
        path.line_to(40.0, 40.0);
        path.line_to(40.0, 100.0);
        path.line_to(0.0, 100.0);
        path.close();
        let geometry = fill_geometry(path.segments(), Color::black());
        match geometry {
            Geometry::FillTriangles { vertices, .. } => assert_eq!(vertices.len(), 12),
            _ => panic!("FillTriangles bekleniyordu"),
        }
    }

    #[test]
    fn cubic_stroke_is_flattened_into_multiple_segments() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.cubic_to(20.0, 80.0, 80.0, -80.0, 100.0, 0.0);
        let geometry = stroke_geometry(path.segments(), 2.0, Color::black());
        match geometry {
            Geometry::StrokeTriangles { vertices, .. } => assert!(vertices.len() > 6),
            _ => panic!("StrokeTriangles bekleniyordu"),
        }
    }
}
