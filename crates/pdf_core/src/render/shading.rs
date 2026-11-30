//! Gölgeleme (shading) üretimi (ISO 32000-1, 8.9.8 ve Tablo 129).
//!
//! Bu modül, `/Shading` sözlüğünden gradyan geometrisi üretir. Desteklenen
//! gölgeleme türleri:
//!
//! - **Tip 1** — fonksiyon tabanlı: birim kare (0..1) fonksiyonla boyanır.
//! - **Tip 2** — eksenel (axial): iki nokta arasında doğrusal gradyan.
//! - **Tip 3** — radyal: iki daire arasında radyal gradyan.
//!
//! `sh` operatörü gölgelemeyi **mevcut yolun** alanında boyar (Tip 1 dışında,
//! Tip 1 birim kareyi boyar). Bu modül, yolun üçgenlerine gölge parametresi
//! (`t`) başına renk hesaplayarak düz renkli üçgenleri gradyanlı üçgenlere
//! dönüştürür.
//!
//! Desteklenen fonksiyon türleri: `/FunctionType 0` (örneklenmiş), `2`
//! (üstel), `3` (stitching) ve `4` (PostScript hesaplayıcı).
//!
//! Mesh gölgelemeleri tip 4 (serbest form Gouraud), tip 5 (lattice Gouraud),
//! tip 6 (Coons patch) ve tip 7 (tensor-product patch) için uygulanmıştır.

use std::collections::BTreeMap;

use crate::content::color::ColorSpace;
use crate::content::matrix::Matrix;
use crate::content::path::PathSegment;
use crate::object::PdfObject;
use crate::render::geometry::{Color, Geometry, Vertex};

/// Gölgeleme sözlüğünden üçgen geometrisi üretir.
///
/// `path`, `sh` operatörü çağrıldığı andaki yolunun segmentleridir (Tip 2 ve
/// Tip 3 için boyama alanı). `ctm`, gölgelemenin dönüşüm matrisidir; gölgeleme
/// koordinatları da bu matrisle sayfa uzayına taşınır.
///
/// `space`, boyamada kullanılan renk uzayıdır (`sh` mevcut dolgu renk
/// uzayında boyar).
pub fn shading_geometry(
    dict: &BTreeMap<String, PdfObject>,
    path: &[PathSegment],
    ctm: &Matrix,
    space: &ColorSpace,
) -> Option<Geometry> {
    let shading_type = dict
        .get("ShadingType")
        .and_then(PdfObject::as_int)
        .unwrap_or(0);
    // Mesh gölgelemelerde renkler doğrudan veriden gelir; fonksiyon gerekmez.
    if shading_type == 4 {
        return free_form_gouraud_geometry(dict, path, ctm, space);
    }
    if shading_type == 5 {
        return mesh_gouraud_geometry(dict, path, ctm, space);
    }
    if shading_type == 6 {
        return coons_patch_geometry(dict, path, ctm, space);
    }
    if shading_type == 7 {
        return tensor_patch_geometry(dict, path, ctm, space);
    }
    let functions = parse_functions(dict.get("Function"), dict.get("Functions"))?;

    match shading_type {
        1 => function_based_geometry(&functions, dict, ctm, space),
        2 => {
            let coords = parse_coords(dict.get("Coords"), 4)?;
            let (x0, y0, x1, y1) = (coords[0], coords[1], coords[2], coords[3]);
            // Koordinatlar sayfa uzayına taşınır (yol da sayfa uzayındadır).
            let p0 = ctm.transform_point(x0, y0);
            let p1 = ctm.transform_point(x1, y1);
            let domain = parse_domain(dict.get("Domain"), 1);
            path_geometry(path, space, &functions, &domain, |point| {
                let dx = p1.0 - p0.0;
                let dy = p1.1 - p0.1;
                let length_squared = dx * dx + dy * dy;
                if length_squared < 1e-12 {
                    return None;
                }
                let t = ((point.0 - p0.0) * dx + (point.1 - p0.1) * dy) / length_squared;
                // Eksen dışındaki noktalar uç değerlere kırpılır.
                Some(t.clamp(0.0, 1.0))
            })
        }
        3 => {
            let coords = parse_coords(dict.get("Coords"), 6)?;
            let (x0, y0, r0, x1, y1, r1) = (
                coords[0], coords[1], coords[2], coords[3], coords[4], coords[5],
            );
            let c0 = ctm.transform_point(x0, y0);
            let c1 = ctm.transform_point(x1, y1);
            let domain = parse_domain(dict.get("Domain"), 1);
            // Boyama alanı iki dairenin birleşimidir; daireler çokgenle
            // yaklaşıklandırılır ve yol bu bölgeyle kesilir.
            let region = circle_polygon(c0, r0.max(r1).max(f64::EPSILON), 32);
            path_geometry_clipped(path, space, &functions, &domain, &region, |point| {
                radial_parameter(point, c0, r0, c1, r1)
            })
        }
        // Mesh tipleri (4–7) yukarıda fonksiyon gerektirmeden ele alındı.
        _ => None,
    }
}

/// Fonksiyon tabanlı gölgeleme: birim kare örneklenir.
fn function_based_geometry(
    functions: &[Function],
    dict: &BTreeMap<String, PdfObject>,
    ctm: &Matrix,
    space: &ColorSpace,
) -> Option<Geometry> {
    let domain = parse_domain(dict.get("Domain"), 2);
    // Birim karenin köşeleri ve merkezi: renk köşe başına hesaplanır.
    let samples = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let mut colors = [Color::black(); 4];
    for (index, (x, y)) in samples.iter().enumerate() {
        let mut output = vec![0.0; color_component_count(space)];
        if !apply_functions(functions, &[*x, *y], &mut output, &domain) {
            return None;
        }
        colors[index] = components_to_color(&output, space);
    }
    let points = [
        ctm.transform_point(0.0, 0.0),
        ctm.transform_point(1.0, 0.0),
        ctm.transform_point(1.0, 1.0),
        ctm.transform_point(0.0, 1.0),
    ];
    let mut vertices = Vec::new();
    push_quad(&mut vertices, points, colors);
    Some(Geometry::FillTriangles {
        vertices,
        color: Color::new(1.0, 1.0, 1.0, 1.0),
    })
}

/// Yolu üçgenlerine ayırır ve her köşeye gölge parametresine göre renk verir.
///
/// `parameter` bir nokta için `t` değerini döndürür; `None` dönerse o köşe
/// boyama alanı dışındadır ve üçgen atlanır.
fn path_geometry(
    path: &[PathSegment],
    space: &ColorSpace,
    functions: &[Function],
    domain: &[f64],
    parameter: impl Fn((f64, f64)) -> Option<f64>,
) -> Option<Geometry> {
    path_geometry_clipped(path, space, functions, domain, &[], parameter)
}

/// Yolu üçgenlerine ayırır, isteğe bağlı bir bölgeyle keser ve her köşeye
/// gölge parametresine göre renk verir.
fn path_geometry_clipped(
    path: &[PathSegment],
    space: &ColorSpace,
    functions: &[Function],
    domain: &[f64],
    region: &[Vertex],
    parameter: impl Fn((f64, f64)) -> Option<f64>,
) -> Option<Geometry> {
    if path.is_empty() {
        return None;
    }
    // Yol, üçgenlere ayrılır (delikler de hesaba katılır).
    let geometry = crate::render::geometry::fill_geometry_with_winding(
        path,
        Color::black(),
        crate::content::state::WindingRule::NonZero,
    );
    let Geometry::FillTriangles { vertices, .. } = geometry else {
        return None;
    };
    let component_count = color_component_count(space);
    let mut out = Vec::with_capacity(vertices.len());
    for triangle in vertices.as_chunks::<3>().0 {
        // Üçgen, boyama bölgesiyle kesilir (varsa).
        let polygon: Vec<Vertex> = if region.is_empty() {
            triangle.to_vec()
        } else {
            crate::render::geometry::clip_polygon_by_convex(triangle, region)
        };
        if polygon.len() < 3 {
            continue;
        }
        // Kesilmiş poligonun köşeleri için renkler hesaplanır.
        let mut colors = Vec::with_capacity(polygon.len());
        let mut usable = true;
        for vertex in &polygon {
            let point = (f64::from(vertex.x), f64::from(vertex.y));
            let Some(t) = parameter(point) else {
                usable = false;
                break;
            };
            let mut output = vec![0.0; component_count];
            if !apply_functions(functions, &[t], &mut output, domain) {
                usable = false;
                break;
            }
            colors.push(components_to_color(&output, space));
        }
        if !usable {
            continue;
        }
        // Poligonu yelpaz (fan) olarak üçgenlere ayır; köşe renkleri
        // gölge parametresinden hesaplanan değerlerdir.
        for index in 1..polygon.len().saturating_sub(1) {
            out.push(shaded_vertex(&polygon[0], &colors[0]));
            out.push(shaded_vertex(&polygon[index], &colors[index]));
            out.push(shaded_vertex(&polygon[index + 1], &colors[index + 1]));
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(Geometry::FillTriangles {
        vertices: out,
        color: Color::new(1.0, 1.0, 1.0, 1.0),
    })
}

/// Merkezi `center` olan, `radius` yarıçaplı daireyi çokgenle yaklaşıklar.
fn circle_polygon(center: (f64, f64), radius: f64, segments: usize) -> Vec<Vertex> {
    (0..segments)
        .map(|index| {
            let angle = 2.0 * std::f64::consts::PI * index as f64 / segments as f64;
            Vertex {
                x: (center.0 + radius * angle.cos()) as f32,
                y: (center.1 + radius * angle.sin()) as f32,
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            }
        })
        .collect()
}

/// Köşenin konumunu koruyup rengini değiştiren kopya.
fn shaded_vertex(vertex: &Vertex, color: &Color) -> Vertex {
    Vertex {
        x: vertex.x,
        y: vertex.y,
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
}

/// Renk uzayının bileşen sayısı.
fn color_component_count(space: &ColorSpace) -> usize {
    let count = space.components();
    if count == 0 {
        3
    } else {
        count
    }
}

/// Noktanın radyal gölgeleme parametresini (`t`) hesaplar.
///
/// `None`, nokta iki dairenin birleşiminin dışındaysa döner.
fn radial_parameter(
    point: (f64, f64),
    c0: (f64, f64),
    r0: f64,
    c1: (f64, f64),
    r1: f64,
) -> Option<f64> {
    let dx = c1.0 - c0.0;
    let dy = c1.1 - c0.1;
    let dr = r1 - r0;
    let a = dx * dx + dy * dy - dr * dr;
    let b = -2.0 * (dx * (point.0 - c0.0) + dy * (point.1 - c0.1) + dr * r0);
    let c = (point.0 - c0.0) * (point.0 - c0.0) + (point.1 - c0.1) * (point.1 - c0.1) - r0 * r0;
    if a.abs() < 1e-12 {
        // Eşdoğru daireler: doğrusal yaklaşım.
        if r0.abs() < 1e-12 {
            return None;
        }
        let distance = ((point.0 - c0.0).powi(2) + (point.1 - c0.1).powi(2)).sqrt();
        let t = distance / r0;
        return if t <= 1.0 { Some(t) } else { None };
    }
    let discriminant = b * b - 4.0 * a * c;
    if discriminant < 0.0 {
        return None;
    }
    let root = discriminant.sqrt();
    for t in [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)] {
        // Tolerans: geometri f32 hassasiyetinde üretildiği için sınırlar
        // bir pay esnetilir.
        if !(-1e-4..=1.0 + 1e-4).contains(&t) {
            continue;
        }
        let t = t.clamp(0.0, 1.0);
        let radius = r0 + dr * t;
        let center = (c0.0 + dx * t, c0.1 + dy * t);
        let distance = ((point.0 - center.0).powi(2) + (point.1 - center.1).powi(2)).sqrt();
        let tolerance = radius.abs().max(1.0) * 1e-4;
        if distance <= radius + tolerance {
            return Some(t);
        }
    }
    None
}

/// Dört köşeli hücreyi iki üçgen olarak ekler.
fn push_quad(vertices: &mut Vec<Vertex>, points: [(f64, f64); 4], colors: [Color; 4]) {
    let make = |index: usize| Vertex {
        x: points[index].0 as f32,
        y: points[index].1 as f32,
        r: colors[index].r,
        g: colors[index].g,
        b: colors[index].b,
        a: colors[index].a,
    };
    let v0 = make(0);
    let v1 = make(1);
    let v2 = make(2);
    let v3 = make(3);
    vertices.push(v0);
    vertices.push(v1);
    vertices.push(v2);
    vertices.push(v0);
    vertices.push(v2);
    vertices.push(v3);
}

/// Gölgeleme fonksiyonlarını ayrıştırır.
fn parse_functions(
    single: Option<&PdfObject>,
    multiple: Option<&PdfObject>,
) -> Option<Vec<Function>> {
    if let Some(object) = single {
        return parse_function(object).map(|f| vec![f]);
    }
    let items = multiple?.as_array()?;
    let mut out = Vec::new();
    for item in items {
        out.push(parse_function(item)?);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Tek bir fonksiyonu ayrıştırır.
fn parse_function(object: &PdfObject) -> Option<Function> {
    let dict = object.as_dict()?;
    let function_type = dict.get("FunctionType").and_then(PdfObject::as_int)?;
    match function_type {
        0 => {
            // Örneklenmiş fonksiyon.
            let domain = parse_domain(dict.get("Domain"), 1);
            let size = dict
                .get("Size")
                .and_then(PdfObject::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| item.as_int().unwrap_or(1).max(1) as usize)
                        .collect::<Vec<usize>>()
                })?;
            let bits = dict
                .get("BitsPerSample")
                .and_then(PdfObject::as_int)
                .unwrap_or(8) as u32;
            let encode = parse_pairs(dict.get("Encode"), size.len());
            let samples = dict
                .get("Range")
                .and_then(PdfObject::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| item.as_real().unwrap_or(0.0))
                        .collect::<Vec<f64>>()
                })
                .unwrap_or_default();
            Some(Function::Sampled {
                domain,
                size,
                bits,
                encode,
                samples,
            })
        }
        2 => {
            // Üstel enterpolasyon.
            let c0 = parse_numbers(dict.get("C0"));
            let c1 = parse_numbers(dict.get("C1"));
            let n = dict.get("N").and_then(PdfObject::as_real).unwrap_or(1.0);
            let domain = parse_domain(dict.get("Domain"), 1);
            Some(Function::Exponential { c0, c1, n, domain })
        }
        3 => {
            // Stitching fonksiyon.
            let domain = parse_domain(dict.get("Domain"), 1);
            let encode = parse_pairs(dict.get("Encode"), 1);
            let bounds = dict
                .get("Bounds")
                .and_then(PdfObject::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| item.as_real().unwrap_or(0.0))
                        .collect::<Vec<f64>>()
                })
                .unwrap_or_default();
            let mut functions = Vec::new();
            if let Some(items) = dict.get("Functions").and_then(PdfObject::as_array) {
                for item in items {
                    functions.push(parse_function(item)?);
                }
            }
            Some(Function::Stitching {
                functions,
                bounds,
                encode,
                domain,
            })
        }
        // PostScript hesaplayıcı fonksiyonu (4).
        4 => {
            // Program, girdileri yığına koyar; çıktılar yığının tepesinden
            // alınır. Girdi/çıktı sayıları `/Domain` ve `/Range` boyutlarından
            // gelir.
            let (calculator, range) = crate::render::postscript::calculator_from_dict(dict)?;
            let domain = parse_domain(dict.get("Domain"), 1);
            let input_count = domain.len() / 2;
            let output_count = range.len() / 2;
            if input_count == 0 || output_count == 0 {
                return None;
            }
            Some(Function::PostScript {
                program: dict
                    .get("PostScript")
                    .and_then(PdfObject::as_string_bytes)
                    .unwrap_or_default()
                    .to_vec(),
                domain,
                range,
                input_count,
                output_count,
                calculator: std::cell::RefCell::new(calculator),
            })
        }
        // Diğer fonksiyon türleri desteklenmiyor.
        _ => None,
    }
}

/// Lattice-form Gouraud üçgen ağı (ShadingType 5) geometrisini üretir.
///
/// Mesh verisi bit paketlenmiştir: her köşe için iki koordinat
/// (`/BitsPerCoordinate` bit) ve renk bileşenleri (`/BitsPerComponent` bit)
/// sırayla gelir. `/Decode` dizisi, ham bit değerlerini gerçek aralıklara
/// eşler.
fn mesh_gouraud_geometry(
    dict: &BTreeMap<String, PdfObject>,
    path: &[PathSegment],
    ctm: &Matrix,
    space: &ColorSpace,
) -> Option<Geometry> {
    let info = MeshInfo::from_dict(dict, color_component_count(space))?;
    let mut reader = BitReader::new(info.data);
    let mut vertices = Vec::with_capacity(info.vertex_count);
    for _ in 0..info.vertex_count {
        vertices.push(info.read_vertex(&mut reader, None)?);
    }
    let vertices_per_row = dict
        .get("VerticesPerRow")
        .and_then(PdfObject::as_int)
        .unwrap_or(0)
        .max(0) as usize;
    let triangles = if vertices_per_row >= 2 {
        lattice_triangles(&vertices, vertices_per_row)
    } else {
        // `/VerticesPerRow` zorunlu olmasına karşın bazı dosyalarda yok;
        // geri uyumluluk için ardışık üçlüleri üçgen kabul et.
        vertices
            .chunks(3)
            .filter(|chunk| chunk.len() == 3)
            .map(|chunk| [chunk[0].clone(), chunk[1].clone(), chunk[2].clone()])
            .collect::<Vec<_>>()
    };
    finish_mesh_geometry(&triangles, ctm, space, path)
}

/// Lattice mesh köşelerinden satır bazlı üçgenler üretir (ISO 32000-1, 8.9.8.4).
fn lattice_triangles(vertices: &[MeshVertex], vertices_per_row: usize) -> Vec<[MeshVertex; 3]> {
    let mut triangles = Vec::new();
    let mut row = 0usize;
    while (row + 2) * vertices_per_row <= vertices.len() {
        for column in 0..vertices_per_row - 1 {
            let a = &vertices[row * vertices_per_row + column];
            let b = &vertices[row * vertices_per_row + column + 1];
            let c = &vertices[(row + 1) * vertices_per_row + column];
            let d = &vertices[(row + 1) * vertices_per_row + column + 1];
            triangles.push([a.clone(), b.clone(), c.clone()]);
            triangles.push([b.clone(), c.clone(), d.clone()]);
        }
        row += 1;
    }
    triangles
}

/// Coons patch ağı (ShadingType 6) geometrisini üretir.
///
/// Her patch dört kübik Bézier eğrisiyle sınırlanır ve dört köşe rengi taşır.
/// Bayrak `0` yeni patch, `1`/`2`/`3` önceki patch'in ilgili kenarına bağlı
/// yeni patch demektir (ISO 32000-1, 8.9.8.5). Yüzey Coons blend ile
/// örneklenip üçgenlere ayrılır; renkler köşeler arasında bilineer
/// enterpolasyonla hesaplanır.
fn coons_patch_geometry(
    dict: &BTreeMap<String, PdfObject>,
    path: &[PathSegment],
    ctm: &Matrix,
    space: &ColorSpace,
) -> Option<Geometry> {
    let bits_per_flag = dict
        .get("BitsPerFlag")
        .and_then(PdfObject::as_int)
        .unwrap_or(8);
    if !matches!(bits_per_flag, 2 | 4 | 8) {
        return None;
    }
    let functions = parse_functions(dict.get("Function"), dict.get("Functions"));
    let domain = parse_domain(dict.get("Domain"), 1);
    let info = MeshInfo::from_dict(dict, color_component_count(space))?;
    let mut reader = BitReader::new(info.data);
    let mut patches = Vec::new();
    let mut previous: Option<CoonsPatch> = None;
    let min_patch_bits = bits_per_flag as usize
        + 8 * 2 * info.bits_per_coordinate
        + 2 * info.component_count * info.bits_per_component;
    while reader.remaining_bits() >= min_patch_bits && patches.len() < 10_000 {
        let flag = (reader.read(bits_per_flag as usize)? & 0x03) as u8;
        if flag > 3 || (previous.is_none() && flag != 0) {
            return None;
        }
        let mut points = [(0.0f64, 0.0f64); 12];
        if let Some(prev) = &previous {
            match flag {
                1 => {
                    points[..4].copy_from_slice(&prev.points[3..7]);
                }
                2 => {
                    points[..4].copy_from_slice(&prev.points[6..10]);
                }
                3 => {
                    points[..4].copy_from_slice(&[
                        prev.points[9],
                        prev.points[10],
                        prev.points[11],
                        prev.points[0],
                    ]);
                }
                _ => {}
            }
        }
        let first_point = if flag == 0 { 0 } else { 4 };
        for point in points.iter_mut().skip(first_point) {
            *point = info.read_xy(&mut reader)?;
        }
        let mut colors = [[0.0f64; 4]; 4];
        if flag != 0 {
            let prev = previous.as_ref()?;
            match flag {
                1 => {
                    colors[0] = prev.colors[1];
                    colors[1] = prev.colors[2];
                }
                2 => {
                    colors[0] = prev.colors[2];
                    colors[1] = prev.colors[3];
                }
                3 => {
                    colors[0] = prev.colors[3];
                    colors[1] = prev.colors[0];
                }
                _ => unreachable!(),
            }
        }
        let first_color = if flag == 0 { 0 } else { 2 };
        for color in colors.iter_mut().skip(first_color) {
            *color = info.read_corner_color(&mut reader, functions.as_deref(), &domain)?;
        }
        let patch = CoonsPatch { points, colors };
        previous = Some(patch.clone());
        patches.push(patch);
    }
    if patches.is_empty() {
        return None;
    }
    let mut triangles = Vec::new();
    for patch in &patches {
        coons_triangles(patch, &mut triangles);
    }
    finish_mesh_geometry(&triangles, ctm, space, path)
}

/// Coons patch: 12 kontrol noktası ve 4 köşe rengi.
#[derive(Clone)]
struct CoonsPatch {
    points: [(f64, f64); 12],
    colors: [[f64; 4]; 4],
}

/// Kübik Bézier eğrisi üzerinde bir nokta.
fn bezier_point(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64), t: f64) -> (f64, f64) {
    let mt = 1.0 - t;
    (
        mt * mt * mt * a.0 + 3.0 * mt * mt * t * b.0 + 3.0 * mt * t * t * c.0 + t * t * t * d.0,
        mt * mt * mt * a.1 + 3.0 * mt * mt * t * b.1 + 3.0 * mt * t * t * c.1 + t * t * t * d.1,
    )
}

/// Bir Coons patch'i örnekleyip üçgen şiridine çevirir.
fn coons_triangles(patch: &CoonsPatch, out: &mut Vec<[MeshVertex; 3]>) {
    const SUBDIV: usize = 8;
    let p = patch.points;
    // Köşeler: A = p1, B = p4, C = p7, D = p10.
    let a = p[0];
    let b = p[3];
    let c = p[6];
    let d = p[9];
    let sample = |u: f64, v: f64| {
        let bottom = bezier_point(p[0], p[1], p[2], p[3], u);
        let right = bezier_point(p[3], p[4], p[5], p[6], v);
        let top = bezier_point(p[9], p[8], p[7], p[6], u);
        let left = bezier_point(p[0], p[11], p[10], p[9], v);
        let bilinear = (
            (1.0 - u) * (1.0 - v) * a.0 + u * (1.0 - v) * b.0 + (1.0 - u) * v * d.0 + u * v * c.0,
            (1.0 - u) * (1.0 - v) * a.1 + u * (1.0 - v) * b.1 + (1.0 - u) * v * d.1 + u * v * c.1,
        );
        let x = (1.0 - v) * bottom.0 + v * top.0 + (1.0 - u) * left.0 + u * right.0 - bilinear.0;
        let y = (1.0 - v) * bottom.1 + v * top.1 + (1.0 - u) * left.1 + u * right.1 - bilinear.1;
        let mut color = [0.0f64; 4];
        for channel in 0..4 {
            color[channel] = (1.0 - u) * (1.0 - v) * patch.colors[0][channel]
                + u * (1.0 - v) * patch.colors[1][channel]
                + (1.0 - u) * v * patch.colors[3][channel]
                + u * v * patch.colors[2][channel];
        }
        MeshVertex {
            x,
            y,
            color,
            flag: 0,
        }
    };
    let stride = SUBDIV + 1;
    let mut grid = Vec::with_capacity(stride * stride);
    for j in 0..stride {
        for i in 0..stride {
            grid.push(sample(i as f64 / SUBDIV as f64, j as f64 / SUBDIV as f64));
        }
    }
    for j in 0..SUBDIV {
        for i in 0..SUBDIV {
            let i0 = j * stride + i;
            let i1 = i0 + 1;
            let i2 = i0 + stride + 1;
            let i3 = i0 + stride;
            out.push([grid[i0].clone(), grid[i1].clone(), grid[i2].clone()]);
            out.push([grid[i0].clone(), grid[i2].clone(), grid[i3].clone()]);
        }
    }
}

/// Tensor-product patch ağı (ShadingType 7) geometrisini üretir.
///
/// Tip 6'dan farkı, her patch'in 4 sınır eğrisi yerine 4×4 kontrol noktası
/// ızgarası (16 nokta) taşımasıdır. Yüzey iki eksende de kübik Bézier olarak
/// değerlendirilip üçgenlere ayrılır (ISO 32000-1, 8.9.8.6).
fn tensor_patch_geometry(
    dict: &BTreeMap<String, PdfObject>,
    path: &[PathSegment],
    ctm: &Matrix,
    space: &ColorSpace,
) -> Option<Geometry> {
    let bits_per_flag = dict
        .get("BitsPerFlag")
        .and_then(PdfObject::as_int)
        .unwrap_or(8);
    if !matches!(bits_per_flag, 2 | 4 | 8) {
        return None;
    }
    let functions = parse_functions(dict.get("Function"), dict.get("Functions"));
    let domain = parse_domain(dict.get("Domain"), 1);
    let info = MeshInfo::from_dict(dict, color_component_count(space))?;
    let mut reader = BitReader::new(info.data);
    let mut patches = Vec::new();
    let mut previous: Option<TensorPatch> = None;
    let min_patch_bits = bits_per_flag as usize
        + 12 * 2 * info.bits_per_coordinate
        + 2 * info.component_count * info.bits_per_component;
    while reader.remaining_bits() >= min_patch_bits && patches.len() < 10_000 {
        let flag = (reader.read(bits_per_flag as usize)? & 0x03) as u8;
        if flag > 3 || (previous.is_none() && flag != 0) {
            return None;
        }
        let mut points = [(0.0f64, 0.0f64); 16];
        if let Some(prev) = &previous {
            let implicit: [usize; 4] = match flag {
                1 => [9, 8, 7, 6],
                2 => [6, 5, 4, 3],
                3 => [3, 2, 1, 0],
                _ => unreachable!(),
            };
            for (slot, index) in points.iter_mut().zip(implicit) {
                *slot = prev.points[index];
            }
        }
        let first_point = if flag == 0 { 0 } else { 4 };
        for point in points.iter_mut().skip(first_point) {
            *point = info.read_xy(&mut reader)?;
        }
        let mut colors = [[0.0f64; 4]; 4];
        if let Some(prev) = &previous {
            let implicit: [usize; 2] = match flag {
                1 => [1, 2],
                2 => [2, 3],
                3 => [3, 0],
                _ => unreachable!(),
            };
            colors[0] = prev.colors[implicit[0]];
            colors[1] = prev.colors[implicit[1]];
        }
        let first_color = if flag == 0 { 0 } else { 2 };
        for color in colors.iter_mut().skip(first_color) {
            *color = info.read_corner_color(&mut reader, functions.as_deref(), &domain)?;
        }
        let patch = TensorPatch { points, colors };
        previous = Some(patch.clone());
        patches.push(patch);
    }
    if patches.is_empty() {
        return None;
    }
    let mut triangles = Vec::new();
    for patch in &patches {
        tensor_triangles(patch, &mut triangles);
    }
    finish_mesh_geometry(&triangles, ctm, space, path)
}

/// 4×4 kontrol noktası ızgarası ve dört köşe rengi.
#[derive(Clone)]
struct TensorPatch {
    /// Akış sırasındaki 16 kontrol noktası.
    points: [(f64, f64); 16],
    /// Köşe renkleri: sol-alt, sol-üst, sağ-üst, sağ-alt.
    colors: [[f64; 4]; 4],
}

/// Akış sırasındaki kontrol noktasının ızgaradaki (satır, sütun) yeri.
const TENSOR_GRID: [[usize; 4]; 4] = [[0, 11, 10, 9], [1, 12, 15, 8], [2, 13, 14, 7], [3, 4, 5, 6]];

/// Bernstein taban fonksiyonu.
fn bernstein(t: f64, index: usize) -> f64 {
    let mt = 1.0 - t;
    match index {
        0 => mt * mt * mt,
        1 => 3.0 * mt * mt * t,
        2 => 3.0 * mt * t * t,
        3 => t * t * t,
        _ => 0.0,
    }
}

/// Tensor-product yüzeyini örnekleyip üçgen şiridine çevirir.
fn tensor_triangles(patch: &TensorPatch, out: &mut Vec<[MeshVertex; 3]>) {
    const SUBDIV: usize = 8;
    let sample = |u: f64, v: f64| {
        let mut x = 0.0;
        let mut y = 0.0;
        for row in 0..4 {
            for column in 0..4 {
                let weight = bernstein(u, column) * bernstein(v, row);
                let point = patch.points[TENSOR_GRID[row][column]];
                x += weight * point.0;
                y += weight * point.1;
            }
        }
        let mut color = [0.0f64; 4];
        for channel in 0..4 {
            color[channel] = (1.0 - u) * (1.0 - v) * patch.colors[0][channel]
                + (1.0 - u) * v * patch.colors[1][channel]
                + u * v * patch.colors[2][channel]
                + u * (1.0 - v) * patch.colors[3][channel];
        }
        MeshVertex {
            x,
            y,
            color,
            flag: 0,
        }
    };
    let stride = SUBDIV + 1;
    let mut grid = Vec::with_capacity(stride * stride);
    for j in 0..stride {
        for i in 0..stride {
            grid.push(sample(i as f64 / SUBDIV as f64, j as f64 / SUBDIV as f64));
        }
    }
    for j in 0..SUBDIV {
        for i in 0..SUBDIV {
            let i0 = j * stride + i;
            let i1 = i0 + 1;
            let i2 = i0 + stride + 1;
            let i3 = i0 + stride;
            out.push([grid[i0].clone(), grid[i1].clone(), grid[i2].clone()]);
            out.push([grid[i0].clone(), grid[i2].clone(), grid[i3].clone()]);
        }
    }
}

/// Serbest form Gouraud üçgen ağı (ShadingType 4) geometrisini üretir.
///
/// Tip 5'ten farkı, her köşe kaydının **başında** `/BitsPerFlag` bitlik bir
/// kenar bayrağı gelmesidir: `0` yeni üçgen (sonraki iki köşenin bayrağı
/// yok sayılır), `1` önceki üçgenin BC kenarına, `2` AC kenarına yeni bir
/// köşe ekleyerek üçgen oluşturur (ISO 32000-1, 8.9.8.3).
fn free_form_gouraud_geometry(
    dict: &BTreeMap<String, PdfObject>,
    path: &[PathSegment],
    ctm: &Matrix,
    space: &ColorSpace,
) -> Option<Geometry> {
    let bits_per_flag = dict
        .get("BitsPerFlag")
        .and_then(PdfObject::as_int)
        .unwrap_or(8);
    if !matches!(bits_per_flag, 2 | 4 | 8) {
        return None;
    }
    let info = MeshInfo::from_dict(dict, color_component_count(space))?;
    let mut reader = BitReader::new(info.data);
    let mut vertices = Vec::with_capacity(info.vertex_count);
    for _ in 0..info.vertex_count {
        vertices.push(info.read_vertex(&mut reader, Some(bits_per_flag as usize))?);
    }

    let mut triangles = Vec::new();
    let mut previous: Option<[MeshVertex; 3]> = None;
    let mut index = 0usize;
    while index < vertices.len() {
        let triangle = match vertices[index].flag {
            0 => {
                if index + 2 >= vertices.len() {
                    return None;
                }
                let triangle = [
                    vertices[index].clone(),
                    vertices[index + 1].clone(),
                    vertices[index + 2].clone(),
                ];
                index += 3;
                triangle
            }
            1 | 2 => {
                let flag = vertices[index].flag;
                let [a, b, c] = previous.as_ref()?;
                let d = vertices[index].clone();
                index += 1;
                if flag == 1 {
                    // BC kenarı: (b, c, d)
                    [b.clone(), c.clone(), d]
                } else {
                    // AC kenarı: (a, c, d)
                    [a.clone(), c.clone(), d]
                }
            }
            _ => return None,
        };
        triangles.push(triangle.clone());
        previous = Some(triangle);
    }
    finish_mesh_geometry(&triangles, ctm, space, path)
}

/// Mesh üçgenlerini sayfa uzayına taşır, renklendirir ve boyama alanıyla keser.
fn finish_mesh_geometry(
    triangles: &[[MeshVertex; 3]],
    ctm: &Matrix,
    space: &ColorSpace,
    path: &[PathSegment],
) -> Option<Geometry> {
    let mut out = Vec::with_capacity(triangles.len() * 3);
    for triangle in triangles {
        for vertex in triangle {
            let point = ctm.transform_point(vertex.x, vertex.y);
            let rgba = components_to_color(&vertex.color, space);
            out.push(Vertex {
                x: point.0 as f32,
                y: point.1 as f32,
                r: rgba.r,
                g: rgba.g,
                b: rgba.b,
                a: rgba.a,
            });
        }
    }
    if out.is_empty() {
        return None;
    }

    let geometry = Geometry::FillTriangles {
        vertices: out,
        color: Color::new(1.0, 1.0, 1.0, 1.0),
    };
    let region = crate::render::geometry::fill_geometry_with_winding(
        path,
        Color::black(),
        crate::content::state::WindingRule::NonZero,
    );
    let region = crate::render::geometry::triangles_of(&region);
    if region.is_empty() {
        return Some(geometry);
    }
    let Geometry::FillTriangles { vertices, .. } = &geometry else {
        return None;
    };
    let clipped = crate::render::geometry::clip_triangles(vertices, &region);
    if clipped.is_empty() {
        return None;
    }
    Some(Geometry::FillTriangles {
        vertices: clipped,
        color: Color::new(1.0, 1.0, 1.0, 1.0),
    })
}

/// Bit paketlenmiş veri okuyan yardımcı.
struct BitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    /// Belirtilen sayıda bit okur (en anlamlı bit önce).
    /// Okunmamış bit sayısı.
    fn remaining_bits(&self) -> usize {
        self.data.len().saturating_mul(8).saturating_sub(self.bit)
    }

    fn read(&mut self, bits: usize) -> Option<u64> {
        let mut value = 0u64;
        for _ in 0..bits {
            let byte = *self.data.get(self.bit / 8)?;
            let bit = 7 - (self.bit % 8);
            value = (value << 1) | u64::from((byte >> bit) & 1);
            self.bit += 1;
        }
        Some(value)
    }

    /// Okunan bitleri `/Decode` aralığına eşler.
    fn read_decoded(&mut self, bits: usize, decode: &[f64], index: usize) -> Option<f64> {
        let raw = self.read(bits)?;
        let low = decode.get(index).copied().unwrap_or(0.0);
        let high = decode.get(index + 1).copied().unwrap_or(1.0);
        let max = ((1u64 << bits.min(63)) - 1) as f64;
        if max <= 0.0 {
            return Some(low);
        }
        Some(low + (raw as f64 / max) * (high - low))
    }
}

/// Bit paketlenmiş mesh köşesi.
#[derive(Clone)]
struct MeshVertex {
    x: f64,
    y: f64,
    color: [f64; 4],
    /// Tip 4 kenar bayrağı: 0 = yeni üçgen, 1 = BC kenarı, 2 = AC kenarı.
    flag: u8,
}

/// Tip 4 ve tip 5 mesh'leri için ortak çözümleme parametreleri.
struct MeshInfo<'a> {
    data: &'a [u8],
    bits_per_coordinate: usize,
    bits_per_component: usize,
    vertex_count: usize,
    component_count: usize,
    decode: Vec<f64>,
}

impl<'a> MeshInfo<'a> {
    fn from_dict(dict: &'a BTreeMap<String, PdfObject>, component_count: usize) -> Option<Self> {
        let bits_per_coordinate = dict
            .get("BitsPerCoordinate")
            .and_then(PdfObject::as_int)
            .unwrap_or(16)
            .clamp(1, 32) as usize;
        let bits_per_component = dict
            .get("BitsPerComponent")
            .and_then(PdfObject::as_int)
            .unwrap_or(8)
            .clamp(1, 32) as usize;
        let vertex_count = dict
            .get("VertexCount")
            .and_then(PdfObject::as_int)
            .unwrap_or(0)
            .max(0) as usize;
        if vertex_count < 3 {
            return None;
        }
        let data = dict.get("Data")?.as_string_bytes()?;

        // `/Decode` varsayılanı: koordinatlar [0 1], renkler [0 1].
        let mut decode = Vec::new();
        if let Some(items) = dict.get("Decode").and_then(PdfObject::as_array) {
            decode = items
                .iter()
                .map(|item| item.as_real().unwrap_or(0.0))
                .collect();
        }
        let default_decode = 4 + component_count * 2;
        if decode.len() < default_decode {
            decode = vec![0.0, 1.0, 0.0, 1.0];
            for _ in 0..component_count {
                decode.extend_from_slice(&[0.0, 1.0]);
            }
        }

        Some(Self {
            data,
            bits_per_coordinate,
            bits_per_component,
            vertex_count,
            component_count,
            decode,
        })
    }

    /// Bir köşeyi okur; `flag_bits` yalnızca tip 4'te kullanılır.
    /// Bayrak, koordinatlardan önce gelir; kayıt bayt sınırına hizalanır.
    fn read_vertex(
        &self,
        reader: &mut BitReader<'a>,
        flag_bits: Option<usize>,
    ) -> Option<MeshVertex> {
        let flag = match flag_bits {
            Some(bits) => (reader.read(bits)? & 0x03) as u8,
            None => 0,
        };
        let x = reader.read_decoded(self.bits_per_coordinate, &self.decode, 0)?;
        let y = reader.read_decoded(self.bits_per_coordinate, &self.decode, 2)?;
        let mut color = [0.0f64; 4];
        for (index, slot) in color.iter_mut().enumerate().take(self.component_count) {
            *slot = reader.read_decoded(self.bits_per_component, &self.decode, 4 + index * 2)?;
        }
        Some(MeshVertex { x, y, color, flag })
    }

    /// Bir kontrol noktası okur (x, y çifti).
    fn read_xy(&self, reader: &mut BitReader<'a>) -> Option<(f64, f64)> {
        let x = reader.read_decoded(self.bits_per_coordinate, &self.decode, 0)?;
        let y = reader.read_decoded(self.bits_per_coordinate, &self.decode, 2)?;
        Some((x, y))
    }

    /// Bir köşe rengi okur (fonksiyon varsa tek `t` değeri).
    fn read_corner_color(
        &self,
        reader: &mut BitReader<'a>,
        functions: Option<&[Function]>,
        domain: &[f64],
    ) -> Option<[f64; 4]> {
        let mut values = [0.0f64; 4];
        let count = if functions.is_some() {
            1
        } else {
            self.component_count
        };
        for (index, slot) in values.iter_mut().enumerate().take(count) {
            *slot = reader.read_decoded(self.bits_per_component, &self.decode, 4 + index * 2)?;
        }
        if let Some(functions) = functions {
            let mut output = vec![0.0; self.component_count];
            if apply_functions(functions, &values[..1], &mut output, domain) {
                values = [0.0; 4];
                values[..output.len().min(4)].copy_from_slice(&output[..output.len().min(4)]);
            } else {
                return None;
            }
        }
        Some(values)
    }
}

/// PDF fonksiyonu.
pub enum Function {
    /// Örneklenmiş fonksiyon.
    Sampled {
        domain: Vec<f64>,
        size: Vec<usize>,
        bits: u32,
        encode: Vec<f64>,
        samples: Vec<f64>,
    },
    /// Üstel enterpolasyon.
    Exponential {
        c0: Vec<f64>,
        c1: Vec<f64>,
        n: f64,
        domain: Vec<f64>,
    },
    /// Stitching fonksiyon.
    Stitching {
        functions: Vec<Function>,
        bounds: Vec<f64>,
        encode: Vec<f64>,
        domain: Vec<f64>,
    },
    /// PostScript hesaplayıcı fonksiyonu.
    PostScript {
        program: Vec<u8>,
        domain: Vec<f64>,
        range: Vec<f64>,
        input_count: usize,
        output_count: usize,
        /// Hesaplayıcının durumu (program çalıştırırken korunur).
        calculator: std::cell::RefCell<crate::render::postscript::Calculator>,
    },
}

impl Function {
    /// Fonksiyonu `input` ile değerlendirir; `output` sonuç vektörüne yazılır.
    ///
    /// Aralık dışı girdi veya desteklenmeyen bileşen sayısı durumunda `false`
    /// döner.
    fn apply(&self, input: &[f64], output: &mut [f64]) -> bool {
        match self {
            Function::Exponential { c0, c1, n, domain } => {
                if input.is_empty() || c0.len() != c1.len() {
                    return false;
                }
                let t = normalize(
                    input[0],
                    domain.first().copied().unwrap_or(0.0),
                    domain.get(1).copied().unwrap_or(1.0),
                );
                if !(0.0..=1.0).contains(&t) {
                    return false;
                }
                let value = t.powf(*n);
                for index in 0..c0.len().min(output.len()) {
                    output[index] = c0[index] + value * (c1[index] - c0[index]);
                }
                true
            }
            Function::Sampled {
                domain,
                size,
                bits,
                encode,
                samples,
            } => {
                if input.is_empty() || size.is_empty() {
                    return false;
                }
                let m = size[0];
                if m == 0 {
                    return false;
                }
                let low = domain.first().copied().unwrap_or(0.0);
                let high = domain.get(1).copied().unwrap_or(1.0);
                let e0 = encode.first().copied().unwrap_or(low);
                let e1 = encode.get(1).copied().unwrap_or(high);
                let t = normalize(input[0], low, high);
                if !(0.0..=1.0).contains(&t) {
                    return false;
                }
                let e = e0 + t * (e1 - e0);
                // En yakın örnekleme.
                let span = (e1 - e0).abs().max(1e-12);
                let sample = (((e - e0) / span) * (m - 1) as f64)
                    .round()
                    .clamp(0.0, (m - 1) as f64) as usize;
                let max_value = (1u64 << (*bits).min(32)) - 1;
                for (index, slot) in output.iter_mut().enumerate() {
                    let component = index * m + sample;
                    let raw = samples.get(component).copied().unwrap_or(0.0);
                    *slot = if max_value > 0 {
                        raw / max_value as f64
                    } else {
                        0.0
                    };
                }
                true
            }
            Function::PostScript {
                program,
                domain,
                range,
                input_count,
                output_count,
                calculator,
            } => {
                if input.len() < *input_count || output.len() < *output_count {
                    return false;
                }
                // Girdiler yığına konur, program çalıştırılır, çıktılar
                // yığının tepesinden alınır.
                let mut stack_input: Vec<f64> = Vec::with_capacity(*input_count);
                for (index, value) in input.iter().take(*input_count).enumerate() {
                    let low = domain.get(index * 2).copied().unwrap_or(0.0);
                    let high = domain.get(index * 2 + 1).copied().unwrap_or(1.0);
                    let value = *value;
                    if value < low || value > high {
                        return false;
                    }
                    stack_input.push(value);
                }
                let mut calculator = calculator.borrow_mut();
                let values = match calculator.run_with_inputs(program, &stack_input) {
                    Ok(values) => values,
                    Err(_) => return false,
                };
                if values.len() < *output_count {
                    return false;
                }
                // Son `output_count` değer sonuçtur.
                let start = values.len() - *output_count;
                for index in 0..*output_count {
                    let value = match &values[start + index] {
                        crate::render::postscript::Value::Number(value) => *value,
                        crate::render::postscript::Value::Boolean(value) => {
                            if *value {
                                1.0
                            } else {
                                0.0
                            }
                        }
                        _ => return false,
                    };
                    // Çıktı, `/Range` aralığına normalize edilir.
                    let low = range.get(index * 2).copied().unwrap_or(0.0);
                    let high = range.get(index * 2 + 1).copied().unwrap_or(1.0);
                    output[index] = low + value * (high - low);
                }
                true
            }
            Function::Stitching {
                functions,
                bounds,
                encode,
                domain,
            } => {
                if input.is_empty() || functions.is_empty() {
                    return false;
                }
                let low = domain.first().copied().unwrap_or(0.0);
                let high = domain.get(1).copied().unwrap_or(1.0);
                let e0 = encode.first().copied().unwrap_or(low);
                let e1 = encode.get(1).copied().unwrap_or(high);
                let t = normalize(input[0], low, high);
                if !(0.0..=1.0).contains(&t) {
                    return false;
                }
                let e = e0 + t * (e1 - e0);
                // Hangi alt fonksiyon?
                let mut index = 0usize;
                while index < bounds.len() && e >= bounds[index] {
                    index += 1;
                }
                if index >= functions.len() {
                    index = functions.len() - 1;
                }
                // Alt fonksiyonun kendi aralığı.
                let sub_low = if index == 0 { e0 } else { bounds[index - 1] };
                let sub_high = if index < bounds.len() {
                    bounds[index]
                } else {
                    e1
                };
                let sub_input = if (sub_high - sub_low).abs() < 1e-12 {
                    sub_low
                } else {
                    e0 + (e - sub_low) * (e1 - e0) / (e1 - e0)
                };
                functions[index].apply(&[sub_input], output)
            }
        }
    }
}

/// Bir sözlükteki `/Function` veya `/Functions` girdisini değerlendirir.
///
/// Renk uzaylarının tint fonksiyonları (`/Separation`, `/DeviceN`) tarafından
/// da kullanılır.
pub fn apply_function_dict(
    dict: &BTreeMap<String, PdfObject>,
    input: &[f64],
    output: &mut [f64],
) -> bool {
    let functions = match parse_functions(dict.get("Function"), dict.get("Functions")) {
        Some(functions) => functions,
        // Sözlük doğrudan bir fonksiyon sözlüğü olabilir (tint transform).
        None => match parse_function(&PdfObject::Dictionary(dict.clone())) {
            Some(function) => vec![function],
            None => return false,
        },
    };
    let domain = parse_domain(dict.get("Domain"), input.len());
    apply_functions(&functions, input, output, &domain)
}

/// Gölgeleme fonksiyonlarını sırayla uygular (tümü aynı girdiyi alır).
fn apply_functions(
    functions: &[Function],
    input: &[f64],
    output: &mut [f64],
    domain: &[f64],
) -> bool {
    if functions.is_empty() || output.is_empty() {
        return false;
    }
    for (index, function) in functions.iter().enumerate() {
        let mut value = vec![0.0; output.len()];
        let sub_input = if functions.len() == 1 {
            input.to_vec()
        } else {
            vec![domain.get(index * 2).copied().unwrap_or(0.0)]
        };
        if !function.apply(&sub_input, &mut value) {
            return false;
        }
        output.copy_from_slice(&value[..output.len()]);
    }
    true
}

/// `value` değerini `[low, high]` aralığına normalize eder.
fn normalize(value: f64, low: f64, high: f64) -> f64 {
    if (high - low).abs() < 1e-12 {
        0.0
    } else {
        (value - low) / (high - low)
    }
}

/// `/Domain` dizisini ayrıştırır.
fn parse_domain(object: Option<&PdfObject>, count: usize) -> Vec<f64> {
    let mut domain = match object.and_then(PdfObject::as_array) {
        Some(items) => items
            .iter()
            .map(|item| item.as_real().unwrap_or(0.0))
            .collect::<Vec<f64>>(),
        None => Vec::new(),
    };
    if domain.is_empty() {
        domain.push(0.0);
        domain.push(1.0);
    }
    if domain.len() < 2 {
        domain.push(1.0);
    }
    let _ = count;
    domain
}

/// `/Encode` dizisini ayrıştırır.
fn parse_pairs(object: Option<&PdfObject>, count: usize) -> Vec<f64> {
    let mut encode = match object.and_then(PdfObject::as_array) {
        Some(items) => items
            .iter()
            .map(|item| item.as_real().unwrap_or(0.0))
            .collect::<Vec<f64>>(),
        None => Vec::new(),
    };
    if encode.is_empty() {
        encode.push(0.0);
        encode.push(1.0);
    }
    if encode.len() < 2 {
        encode.push(1.0);
    }
    let _ = count;
    encode
}

/// Sayı dizisi okur.
fn parse_numbers(object: Option<&PdfObject>) -> Vec<f64> {
    object
        .and_then(PdfObject::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_real().unwrap_or(0.0))
                .collect::<Vec<f64>>()
        })
        .unwrap_or_default()
}

/// `/Coords` dizisini okur.
fn parse_coords(object: Option<&PdfObject>, count: usize) -> Option<Vec<f64>> {
    let coords = parse_numbers(object);
    if coords.len() < count {
        return None;
    }
    Some(coords)
}

/// Fonksiyon çıktıs bileşenlerini RGBA rengine çevirir.
fn components_to_color(components: &[f64], space: &ColorSpace) -> Color {
    let value = |index: usize| {
        components
            .get(index)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    };
    match space {
        ColorSpace::DeviceGray => {
            let g = value(0) as f32;
            Color::new(g, g, g, 1.0)
        }
        ColorSpace::DeviceCmyk => {
            let (c, m, y, k) = (value(0), value(1), value(2), value(3));
            Color::new(
                ((1.0 - c) * (1.0 - k)) as f32,
                ((1.0 - m) * (1.0 - k)) as f32,
                ((1.0 - y) * (1.0 - k)) as f32,
                1.0,
            )
        }
        space => {
            let converted = crate::content::color::Color::from_components(space, components)
                .unwrap_or(crate::content::color::Color::Gray(0.0));
            let [r, g, b] = converted.to_rgb();
            Color::new(r as f32, g as f32, b as f32, 1.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::PdfObject;

    fn dict(entries: &[(&str, PdfObject)]) -> BTreeMap<String, PdfObject> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    fn numbers(values: &[f64]) -> PdfObject {
        PdfObject::Array(values.iter().map(|v| PdfObject::Real(*v)).collect())
    }

    fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<PathSegment> {
        vec![
            PathSegment::MoveTo { x: x0, y: y0 },
            PathSegment::LineTo { x: x1, y: y0 },
            PathSegment::LineTo { x: x1, y: y1 },
            PathSegment::LineTo { x: x0, y: y1 },
            PathSegment::Close,
        ]
    }

    /// Eksenel gölgeleme (tip 2) iki renk arasında geçiş üretmeli.
    #[test]
    fn axial_shading_produces_gradient() {
        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(2)),
            ("ColorSpace", PdfObject::Name("DeviceRGB".into())),
            ("Coords", numbers(&[0.0, 0.0, 100.0, 0.0])),
            (
                "Function",
                PdfObject::Dictionary(dict(&[
                    ("FunctionType", PdfObject::Integer(2)),
                    ("C0", numbers(&[1.0, 0.0, 0.0])),
                    ("C1", numbers(&[0.0, 0.0, 1.0])),
                    ("N", PdfObject::Real(1.0)),
                ])),
            ),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(0.0, 0.0, 100.0, 50.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceRgb,
        )
        .expect("gölgeleme üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        assert!(!vertices.is_empty());
        // Sol kenar kırmızı, sağ kenarda mavi olmalı.
        let max_r = vertices.iter().map(|v| v.r).fold(0.0f32, |a, b| a.max(b));
        let max_b = vertices.iter().map(|v| v.b).fold(0.0f32, |a, b| a.max(b));
        assert!(max_r > 0.9, "kırmızı bileşen baskın olmalı");
        assert!(max_b > 0.9, "mavi bileşen baskın olmalı");
    }

    /// Fonksiyon tabanlı gölgeleme (tip 1) birim kareyi kaplamalı.
    #[test]
    fn function_based_shading_covers_unit_square() {
        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(1)),
            ("ColorSpace", PdfObject::Name("DeviceGray".into())),
            ("Domain", numbers(&[0.0, 1.0, 0.0, 1.0])),
            (
                "Function",
                PdfObject::Dictionary(dict(&[
                    ("FunctionType", PdfObject::Integer(2)),
                    ("C0", numbers(&[0.0])),
                    ("C1", numbers(&[1.0])),
                    ("N", PdfObject::Real(1.0)),
                ])),
            ),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(0.0, 0.0, 10.0, 10.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceGray,
        )
        .expect("gölgeleme üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        assert!(!vertices.is_empty());
        // Alt köşe koyu, üst köşe açık olmalı.
        let dark = vertices.iter().map(|v| v.r).fold(1.0f32, |a, b| a.min(b));
        let light = vertices.iter().map(|v| v.r).fold(0.0f32, |a, b| a.max(b));
        assert!(dark < 0.1, "en koyu köşe siyah olmalı, {dark}");
        assert!(light > 0.9, "en açık köşe beyaz olmalı, {light}");
    }

    /// Radyal gölgeleme (tip 3) daire alanını kaplamalı.
    #[test]
    fn radial_shading_produces_disc() {
        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(3)),
            ("ColorSpace", PdfObject::Name("DeviceRGB".into())),
            ("Coords", numbers(&[50.0, 50.0, 0.0, 50.0, 50.0, 40.0])),
            (
                "Function",
                PdfObject::Dictionary(dict(&[
                    ("FunctionType", PdfObject::Integer(2)),
                    ("C0", numbers(&[1.0, 1.0, 1.0])),
                    ("C1", numbers(&[1.0, 0.0, 0.0])),
                    ("N", PdfObject::Real(1.0)),
                ])),
            ),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(0.0, 0.0, 100.0, 100.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceRgb,
        )
        .expect("gölgeleme üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        assert!(!vertices.is_empty());
        // Daire merkezinde kırmızı, kenarda beyaz olmalı.
        let max_r = vertices.iter().map(|v| v.r).fold(0.0f32, |a, b| a.max(b));
        assert!(max_r > 0.9, "daire kenarı beyaz olmalı");
        // Daire dışındaki köşeler atlanmalı (dikdörtgenin köşeleri dışarıda).
        let min_x = vertices.iter().map(|v| v.x).fold(f32::MAX, |a, b| a.min(b));
        let max_x = vertices.iter().map(|v| v.x).fold(f32::MIN, |a, b| a.max(b));
        assert!(min_x > 5.0, "daire sol kenardan başlamalı, {min_x}");
        assert!(max_x < 95.0, "daire sağ kenarda bitmeli, {max_x}");
    }

    /// PostScript hesaplayıcı fonksiyonu (tip 4) gölgelemeyi üretmeli.
    #[test]
    fn postscript_function_produces_shading() {
        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(1)),
            ("ColorSpace", PdfObject::Name("DeviceGray".into())),
            ("Domain", numbers(&[0.0, 1.0, 0.0, 1.0])),
            (
                "Function",
                PdfObject::Dictionary(dict(&[
                    ("FunctionType", PdfObject::Integer(4)),
                    // İki girdili fonksiyon (x, y) — tip 1 gölgelemesi
                    // fonksiyona (x, y) koordinatlarını geçirir.
                    ("Domain", numbers(&[0.0, 1.0, 0.0, 1.0])),
                    ("Range", numbers(&[0.0, 1.0])),
                    ("PostScript", PdfObject::String(b"{ exch mul }".to_vec())),
                ])),
            ),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(0.0, 0.0, 10.0, 10.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceGray,
        )
        .expect("PostScript gölgelemesi üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        assert!(!vertices.is_empty());
        // Köşe değerleri: (0,0) -> 0, (1,1) -> 1.
        let mut min = 1.0f32;
        let mut max = 0.0f32;
        for vertex in &vertices {
            min = min.min(vertex.r);
            max = max.max(vertex.r);
        }
        assert!(min < 0.05, "en koyu değer sıfır olmalı: {min}");
        assert!(max > 0.95, "en açık değer bir olmalı: {max}");
    }

    /// Serbest form Gouraud üçgen ağı (tip 5) gölgeleme üretmeli.
    #[test]
    fn gouraud_mesh_produces_triangles() {
        // Üç köşe: (0,0) kırmızı, (100,0) yeşil, (0,100) mavi.
        // Her köşe: 2 koordinat (8 bit) + 3 renk bileşeni (8 bit) = 40 bit.
        let mut data: Vec<u8> = Vec::new();
        let push_vertex = |data: &mut Vec<u8>, x: u8, y: u8, r: u8, g: u8, b: u8| {
            let bits: Vec<bool> = (0..8)
                .map(|shift| (x >> (7 - shift)) & 1 == 1)
                .chain((0..8).map(|shift| (y >> (7 - shift)) & 1 == 1))
                .chain((0..8).map(|shift| (r >> (7 - shift)) & 1 == 1))
                .chain((0..8).map(|shift| (g >> (7 - shift)) & 1 == 1))
                .chain((0..8).map(|shift| (b >> (7 - shift)) & 1 == 1))
                .collect();
            for chunk in bits.chunks(8) {
                let mut byte = 0u8;
                for bit in chunk {
                    byte = (byte << 1) | u8::from(*bit);
                }
                data.push(byte);
            }
        };
        push_vertex(&mut data, 0, 0, 255, 0, 0);
        push_vertex(&mut data, 100, 0, 0, 255, 0);
        push_vertex(&mut data, 0, 100, 0, 0, 255);

        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(5)),
            ("ColorSpace", PdfObject::Name("DeviceRGB".into())),
            ("BitsPerCoordinate", PdfObject::Integer(8)),
            ("BitsPerComponent", PdfObject::Integer(8)),
            ("VertexCount", PdfObject::Integer(3)),
            ("Data", PdfObject::String(data)),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(0.0, 0.0, 100.0, 100.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceRgb,
        )
        .expect("mesh gölgelemesi üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        assert_eq!(vertices.len(), 3);
        // Köşe renkleri: kırmızı, yeşil, mavi.
        assert!(vertices[0].r > 0.9 && vertices[0].g < 0.1);
        assert!(vertices[1].g > 0.9 && vertices[1].r < 0.1);
        assert!(vertices[2].b > 0.9 && vertices[2].r < 0.1);
    }

    /// Tip 5 mesh köşesini bit akışına yazar (bayrak yok, 8 bit koordinat/renk).
    fn push_lattice_vertex(data: &mut Vec<u8>, x: u8, y: u8, color: [u8; 3]) {
        data.extend_from_slice(&[x, y, color[0], color[1], color[2]]);
    }

    /// Lattice mesh satırları ikişer üçgen üretmeli (VerticesPerRow).
    #[test]
    fn lattice_gouraud_uses_rows() {
        let mut data = Vec::new();
        // Birinci satır: kırmızı, yeşil, mavi. İkinci satır: sarı, camgöbeği, macenta.
        push_lattice_vertex(&mut data, 0, 0, [255, 0, 0]);
        push_lattice_vertex(&mut data, 50, 0, [0, 255, 0]);
        push_lattice_vertex(&mut data, 100, 0, [0, 0, 255]);
        push_lattice_vertex(&mut data, 0, 100, [255, 255, 0]);
        push_lattice_vertex(&mut data, 50, 100, [0, 255, 255]);
        push_lattice_vertex(&mut data, 100, 100, [255, 0, 255]);

        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(5)),
            ("ColorSpace", PdfObject::Name("DeviceRGB".into())),
            ("BitsPerCoordinate", PdfObject::Integer(8)),
            ("BitsPerComponent", PdfObject::Integer(8)),
            ("VerticesPerRow", PdfObject::Integer(3)),
            ("VertexCount", PdfObject::Integer(6)),
            (
                "Decode",
                numbers(&[0.0, 100.0, 0.0, 100.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]),
            ),
            ("Data", PdfObject::String(data)),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(-10.0, -10.0, 110.0, 110.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceRgb,
        )
        .expect("lattice mesh gölgelemesi üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        // 2 satır × (3 - 1) hücre × 2 üçgen = 4 üçgen; kırpma bölebilir.
        assert!(vertices.len() >= 12, "en az dört üçgen üretilmeli");
        let has_color = |r: f32, g: f32, b: f32| {
            vertices
                .iter()
                .any(|v| (v.r - r).abs() < 0.15 && (v.g - g).abs() < 0.15 && (v.b - b).abs() < 0.15)
        };
        assert!(has_color(1.0, 0.0, 0.0), "kırmızı köşe");
        assert!(has_color(0.0, 1.0, 0.0), "yeşil köşe");
        assert!(has_color(0.0, 0.0, 1.0), "mavi köşe");
        assert!(has_color(0.0, 1.0, 1.0), "camgöbeği köşe");
        assert!(has_color(1.0, 0.0, 1.0), "macenta köşe");
    }

    /// Tip 6 patch kaydını yazar (8 bit bayrak/koordinat/renk).
    fn push_coons_patch(
        data: &mut Vec<u8>,
        flag: u8,
        points: &[(u8, u8); 12],
        colors: &[[u8; 3]; 4],
    ) {
        data.push(flag);
        for (x, y) in points {
            data.extend_from_slice(&[*x, *y]);
        }
        for color in colors {
            data.extend_from_slice(color);
        }
    }

    /// Tip 7 patch kaydını yazar (8 bit bayrak/koordinat/renk).
    fn push_tensor_patch(
        data: &mut Vec<u8>,
        flag: u8,
        points: &[(u8, u8); 16],
        colors: &[[u8; 3]; 4],
    ) {
        data.push(flag);
        for (x, y) in points {
            data.extend_from_slice(&[*x, *y]);
        }
        for color in colors {
            data.extend_from_slice(color);
        }
    }

    /// Tensor-product patch gölgelemesi üçgen ve renk üretmeli.
    #[test]
    fn tensor_patch_produces_gradient() {
        // 4×4 ızgara, akış sırasına göre (bkz. TENSOR_GRID).
        let points = [
            (0, 0),
            (33, 0),
            (66, 0),
            (99, 0),
            (99, 33),
            (99, 66),
            (99, 99),
            (66, 99),
            (33, 99),
            (0, 99),
            (0, 66),
            (0, 33),
            (33, 33),
            (66, 33),
            (66, 66),
            (33, 66),
        ];
        let colors = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
        let mut data = Vec::new();
        push_tensor_patch(&mut data, 0, &points, &colors);

        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(7)),
            ("ColorSpace", PdfObject::Name("DeviceRGB".into())),
            ("BitsPerFlag", PdfObject::Integer(8)),
            ("BitsPerCoordinate", PdfObject::Integer(8)),
            ("BitsPerComponent", PdfObject::Integer(8)),
            ("VertexCount", PdfObject::Integer(16)),
            (
                "Decode",
                numbers(&[0.0, 100.0, 0.0, 100.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]),
            ),
            ("Data", PdfObject::String(data)),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(-10.0, -10.0, 110.0, 110.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceRgb,
        )
        .expect("tip 7 patch gölgelemesi üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        assert!(vertices.len() >= 384, "patch alt üçgenlere ayrılmalı");
        let has_color = |r: f32, g: f32, b: f32| {
            vertices
                .iter()
                .any(|v| (v.r - r).abs() < 0.15 && (v.g - g).abs() < 0.15 && (v.b - b).abs() < 0.15)
        };
        assert!(has_color(1.0, 0.0, 0.0), "kırmızı köşe");
        assert!(has_color(0.0, 1.0, 0.0), "yeşil köşe");
        assert!(has_color(0.0, 0.0, 1.0), "mavi köşe");
        assert!(has_color(1.0, 1.0, 0.0), "sarı köşe");
    }

    /// Coons patch gölgelemesi üçgen ve renk üretmeli.
    #[test]
    fn coons_patch_produces_gradient() {
        let points = [
            (0, 0),
            (33, 0),
            (66, 0),
            (100, 0),
            (100, 33),
            (100, 66),
            (100, 100),
            (66, 100),
            (33, 100),
            (0, 100),
            (0, 66),
            (0, 33),
        ];
        let colors = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
        let mut data = Vec::new();
        push_coons_patch(&mut data, 0, &points, &colors);

        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(6)),
            ("ColorSpace", PdfObject::Name("DeviceRGB".into())),
            ("BitsPerFlag", PdfObject::Integer(8)),
            ("BitsPerCoordinate", PdfObject::Integer(8)),
            ("BitsPerComponent", PdfObject::Integer(8)),
            ("VertexCount", PdfObject::Integer(12)),
            (
                "Decode",
                numbers(&[0.0, 100.0, 0.0, 100.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]),
            ),
            ("Data", PdfObject::String(data)),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(-10.0, -10.0, 110.0, 110.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceRgb,
        )
        .expect("Coons patch gölgelemesi üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        assert!(vertices.len() >= 384, "patch alt üçgenlere ayrılmalı");
        let has_color = |r: f32, g: f32, b: f32| {
            vertices
                .iter()
                .any(|v| (v.r - r).abs() < 0.15 && (v.g - g).abs() < 0.15 && (v.b - b).abs() < 0.15)
        };
        assert!(has_color(1.0, 0.0, 0.0), "kırmızı köşe");
        assert!(has_color(0.0, 1.0, 0.0), "yeşil köşe");
        assert!(has_color(0.0, 0.0, 1.0), "mavi köşe");
        assert!(has_color(1.0, 1.0, 0.0), "sarı köşe");
    }

    /// MSB-first bit akışı yazarı (PDF mesh/patch verileri bayt hizası tanımaz).
    #[derive(Default)]
    struct BitWriter {
        bytes: Vec<u8>,
        used: usize,
    }

    impl BitWriter {
        fn push(&mut self, value: u8, bits: usize) {
            for shift in (0..bits).rev() {
                if self.used == 0 {
                    self.bytes.push(0);
                }
                if (value >> shift) & 1 == 1 {
                    let last = self.bytes.len() - 1;
                    self.bytes[last] |= 1 << (7 - self.used);
                }
                self.used = (self.used + 1) % 8;
            }
        }
    }

    /// Tip 4 mesh köşesini bit akışına yazar (bayrak önce, 8 bit koordinat/renk).
    fn push_free_form_vertex(writer: &mut BitWriter, x: u8, y: u8, color: [u8; 3], flag: u8) {
        writer.push(flag, 2);
        for value in [x, y, color[0], color[1], color[2]] {
            writer.push(value, 8);
        }
    }

    /// Serbest form Gouraud ağı (tip 4) bağımsız üçgenleri üretmeli.
    #[test]
    fn free_form_gouraud_produces_triangles() {
        let mut writer = BitWriter::default();
        push_free_form_vertex(&mut writer, 0, 0, [255, 0, 0], 0);
        push_free_form_vertex(&mut writer, 100, 0, [0, 255, 0], 0);
        push_free_form_vertex(&mut writer, 0, 100, [0, 0, 255], 0);
        push_free_form_vertex(&mut writer, 100, 100, [255, 255, 0], 0);
        push_free_form_vertex(&mut writer, 200, 100, [0, 255, 255], 0);
        push_free_form_vertex(&mut writer, 100, 200, [255, 0, 255], 0);

        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(4)),
            ("ColorSpace", PdfObject::Name("DeviceRGB".into())),
            ("BitsPerCoordinate", PdfObject::Integer(8)),
            ("BitsPerComponent", PdfObject::Integer(8)),
            ("BitsPerFlag", PdfObject::Integer(2)),
            ("VertexCount", PdfObject::Integer(6)),
            (
                "Decode",
                numbers(&[0.0, 200.0, 0.0, 200.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]),
            ),
            ("Data", PdfObject::String(writer.bytes)),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(-10.0, -10.0, 210.0, 210.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceRgb,
        )
        .expect("tip 4 mesh gölgelemesi üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        // Kırpma üçgenleri bölebileceği için kesin köşe sayısı yerine renkleri kontrol et.
        assert!(vertices.len() >= 6, "en az iki üçgen üretilmeli");
        let has_color = |r: f32, g: f32, b: f32| {
            vertices
                .iter()
                .any(|v| (v.r - r).abs() < 0.15 && (v.g - g).abs() < 0.15 && (v.b - b).abs() < 0.15)
        };
        assert!(has_color(1.0, 0.0, 0.0), "kırmızı köşe");
        assert!(has_color(0.0, 1.0, 0.0), "yeşil köşe");
        assert!(has_color(0.0, 0.0, 1.0), "mavi köşe");
        assert!(has_color(1.0, 1.0, 0.0), "sarı köşe");
        assert!(has_color(0.0, 1.0, 1.0), "camgöbeği köşe");
        assert!(has_color(1.0, 0.0, 1.0), "macenta köşe");
    }

    /// Tip 4 kenar bayrakları BC/AC üçgenlerini üretmeli.
    #[test]
    fn free_form_gouraud_connects_edges() {
        let mut writer = BitWriter::default();
        // Temel üçgen: kırmızı, yeşil, mavi.
        push_free_form_vertex(&mut writer, 0, 0, [255, 0, 0], 0);
        push_free_form_vertex(&mut writer, 100, 0, [0, 255, 0], 0);
        push_free_form_vertex(&mut writer, 0, 100, [0, 0, 255], 0);
        // BC kenarı: (yeşil, mavi, sarı).
        push_free_form_vertex(&mut writer, 100, 100, [255, 255, 0], 1);
        // AC kenarı: (yeşil, sarı, macenta).
        push_free_form_vertex(&mut writer, 50, 150, [255, 0, 255], 2);

        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(4)),
            ("ColorSpace", PdfObject::Name("DeviceRGB".into())),
            ("BitsPerCoordinate", PdfObject::Integer(8)),
            ("BitsPerComponent", PdfObject::Integer(8)),
            ("BitsPerFlag", PdfObject::Integer(2)),
            ("VertexCount", PdfObject::Integer(5)),
            (
                "Decode",
                numbers(&[0.0, 100.0, 0.0, 150.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]),
            ),
            ("Data", PdfObject::String(writer.bytes)),
        ]);

        let geometry = shading_geometry(
            &shading,
            &rectangle(-10.0, -10.0, 110.0, 160.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceRgb,
        )
        .expect("tip 4 mesh gölgelemesi üretilmeli");
        let Geometry::FillTriangles { vertices, .. } = geometry else {
            panic!("dolgu geometrisi bekleniyordu");
        };
        assert!(vertices.len() >= 9, "en az üç üçgen üretilmeli");
        let has_color = |r: f32, g: f32, b: f32| {
            vertices
                .iter()
                .any(|v| (v.r - r).abs() < 0.15 && (v.g - g).abs() < 0.15 && (v.b - b).abs() < 0.15)
        };
        assert!(has_color(1.0, 0.0, 0.0), "kırmızı köşe");
        assert!(has_color(0.0, 1.0, 0.0), "yeşil köşe");
        assert!(has_color(0.0, 0.0, 1.0), "mavi köşe");
        assert!(has_color(1.0, 1.0, 0.0), "sarı köşe");
        assert!(has_color(1.0, 0.0, 1.0), "macenta köşe");
    }

    /// Desteklenmeyen gölgeleme türleri `None` döndürmeli.
    #[test]
    fn unsupported_shading_returns_none() {
        let shading = dict(&[
            ("ShadingType", PdfObject::Integer(7)),
            ("ColorSpace", PdfObject::Name("DeviceRGB".into())),
        ]);
        assert!(shading_geometry(
            &shading,
            &rectangle(0.0, 0.0, 10.0, 10.0),
            &Matrix::IDENTITY,
            &ColorSpace::DeviceRgb
        )
        .is_none());
    }
}
