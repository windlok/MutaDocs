use criterion::{black_box, criterion_group, criterion_main, Criterion};
use pdf_core::content::color::{Color, ColorSpace};
use pdf_core::render::engine::DocumentRenderer;
use pdf_core::render::shading::shading_geometry;
use pdf_core::Document;
use std::collections::BTreeMap;

fn minimal_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 4];
    buf.extend_from_slice(b"%PDF-1.4\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
    );
    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
    for offset in &offsets[1..4] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

fn multi_page_pdf(pages: usize) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = vec![0usize; pages + 2];
    buf.extend_from_slice(b"%PDF-1.4\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    let kids = (0..pages)
        .map(|index| format!("{} 0 R", 3 + index))
        .collect::<Vec<_>>()
        .join(" ");
    buf.extend_from_slice(
        format!(
            "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
            kids, pages
        )
        .as_bytes(),
    );
    for index in 0..pages {
        offsets[3 + index] = buf.len();
        buf.extend_from_slice(
            format!(
                "{} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
                3 + index
            )
            .as_bytes(),
        );
    }
    let xref_offset = buf.len();
    buf.extend_from_slice(format!("xref\n0 {}\n", pages + 3).as_bytes());
    buf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            pages + 3,
            xref_offset
        )
        .as_bytes(),
    );
    buf
}

fn bench_parse_reader(c: &mut Criterion) {
    let data = minimal_pdf();
    c.bench_function("document_from_reader", |b| {
        b.iter(|| {
            let mut document = Document::from_reader(black_box(data.as_slice()), "").unwrap();
            let _ = document.pages().unwrap();
        })
    });
}

fn bench_multi_page_render(c: &mut Criterion) {
    let data = multi_page_pdf(3);
    c.bench_function("render_3_pages", |b| {
        b.iter(|| {
            let mut document = Document::load(data.clone()).unwrap();
            let pages = document.pages().unwrap();
            let mut renderer = DocumentRenderer::for_test();
            let _ = renderer.render_all(&mut document, &pages, [612.0, 792.0]);
        })
    });
}

#[cfg(feature = "parallel")]
fn bench_parallel_render(c: &mut Criterion) {
    let data = multi_page_pdf(8);
    c.bench_function("render_8_pages_parallel", |b| {
        b.iter(|| {
            let mut document = Document::load(data.clone()).unwrap();
            let pages = document.pages().unwrap();
            let mut renderer = DocumentRenderer::for_test();
            let _ = renderer.render_all_parallel(&mut document, &pages, [612.0, 792.0]);
        })
    });
}

fn bench_parse(c: &mut Criterion) {
    let data = minimal_pdf();
    c.bench_function("document_load", |b| {
        b.iter(|| {
            let mut document = Document::load(black_box(data.clone())).unwrap();
            let _ = document.pages().unwrap();
        })
    });
}

fn bench_render(c: &mut Criterion) {
    let data = minimal_pdf();
    c.bench_function("render_empty_page", |b| {
        b.iter(|| {
            let mut document = Document::load(data.clone()).unwrap();
            let pages = document.pages().unwrap();
            let mut renderer = DocumentRenderer::for_test();
            let _ = renderer.render_all(&mut document, &pages, [612.0, 792.0]);
        })
    });
}

fn bench_color_conversion(c: &mut Criterion) {
    let space = ColorSpace::ICCBased {
        components: 3,
        profile: Vec::new(),
    };
    c.bench_function("color_from_components", |b| {
        b.iter(|| {
            let color = Color::from_components(&space, &[0.25, 0.5, 0.75]);
            black_box(color)
        })
    });
}

fn bench_shading(c: &mut Criterion) {
    let dict = BTreeMap::new();
    let path = Vec::new();
    c.bench_function("shading_geometry_type1", |b| {
        b.iter(|| {
            let _ = shading_geometry(
                &dict,
                &path,
                &pdf_core::content::matrix::Matrix::IDENTITY,
                &ColorSpace::DeviceRgb,
            );
        })
    });
}

#[cfg(feature = "parallel")]
criterion_group!(
    benches,
    bench_parse,
    bench_parse_reader,
    bench_render,
    bench_multi_page_render,
    bench_parallel_render,
    bench_color_conversion,
    bench_shading
);

#[cfg(not(feature = "parallel"))]
criterion_group!(
    benches,
    bench_parse,
    bench_parse_reader,
    bench_render,
    bench_multi_page_render,
    bench_color_conversion,
    bench_shading
);
criterion_main!(benches);
