//! İsteğe bağlı test kütüphanesi harness'i.
//!
//! `PDF_CORPUS_DIR` ortam değişkeni, PDF dosyalarının bulunduğu bir dizini
//! gösteriyorsa her dosya yüklenir, tüm sayfalar render edilir ve temel
//! ayrıştırma/etiket denetimleri çalıştırılır. Normal CI'da bu testler
//! atlanır (#[ignore]).
//!
//! İsteğe bağlı `PDF_CORPUS_REF_DIR` verilirse, her PDF için aynı göreli
//! yolda bulunan referans PNG ile render çıktısı piksel farkı (PSNR) ile
//! karşılaştırılır.

use pdf_core::render::engine::DocumentRenderer;
use pdf_core::render::engine::RenderEngine;
use pdf_core::render::raster::SoftwareRasterizer;
use pdf_core::Document;
use std::fs;
use std::path::{Path, PathBuf};

fn collect_pdfs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(collect_pdfs(&path));
            } else if path.extension().and_then(|e| e.to_str()) == Some("pdf") {
                out.push(path);
            }
        }
    }
    out
}

#[ignore]
#[test]
fn corpus_loads_without_panic() {
    let dir = match std::env::var("PDF_CORPUS_DIR") {
        Ok(value) => PathBuf::from(value),
        Err(_) => return,
    };
    if !dir.is_dir() {
        return;
    }
    let pdfs = collect_pdfs(&dir);
    assert!(
        !pdfs.is_empty(),
        "corpus dizininde PDF bulunamadı: {}",
        dir.display()
    );

    let mut failures = Vec::new();
    let mut total_pages = 0usize;
    let mut loaded = 0usize;
    for path in &pdfs {
        let data = match fs::read(path) {
            Ok(data) => data,
            Err(error) => {
                failures.push(format!("{}: okunamadı ({error})", path.display()));
                continue;
            }
        };
        let is_fail_case = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.contains("fail"))
            .unwrap_or(false);
        match Document::load(data) {
            Ok(mut document) => {
                loaded += 1;
                match document.pages() {
                    Ok(pages) => {
                        total_pages += pages.len();
                        let _ = document.catalog_info();
                        let _ = document.structure_tree();
                        let _ = document.language();
                    }
                    Err(error) => {
                        if !is_fail_case {
                            failures.push(format!("{}: sayfa ağacı ({error})", path.display()));
                        }
                    }
                }
            }
            Err(error) => {
                if !is_fail_case {
                    failures.push(format!("{}: {error}", path.display()));
                }
            }
        }
    }
    eprintln!(
        "Corpus: {} PDF, {} yüklendi, {} sayfa, {} hata",
        pdfs.len(),
        loaded,
        total_pages,
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "corpus hataları ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[ignore]
#[test]
fn corpus_renders_all_pages() {
    let dir = match std::env::var("PDF_CORPUS_DIR") {
        Ok(value) => PathBuf::from(value),
        Err(_) => return,
    };
    if !dir.is_dir() {
        return;
    }
    let pdfs = collect_pdfs(&dir);
    let mut failures = Vec::new();
    let mut rendered = 0usize;
    for path in &pdfs {
        let data = match fs::read(path) {
            Ok(data) => data,
            Err(_) => continue,
        };
        let mut document = match Document::load(data) {
            Ok(d) => d,
            Err(_) => continue,
        };
        let pages = match document.pages() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let mut renderer = DocumentRenderer::for_test();
        let displays = match renderer.render_all(&mut document, &pages, [800.0, 600.0]) {
            Ok(d) => d,
            Err(error) => {
                failures.push(format!("{}: render_all ({error})", path.display()));
                continue;
            }
        };
        for (i, page) in pages.iter().enumerate() {
            let w = (page.media_box[2] - page.media_box[0]).max(1.0) as usize;
            let h = (page.media_box[3] - page.media_box[1]).max(1.0) as usize;
            let raster = SoftwareRasterizer::new(w, h);
            let mut engine = RenderEngine::new(raster);
            if let Err(error) = engine.render_page(page, &displays[i], [w as f32, h as f32]) {
                failures.push(format!("{} sayfa {i}: {error}", path.display()));
            } else {
                rendered += 1;
            }
        }
    }
    eprintln!("Render edilen sayfa: {rendered}, hata: {}", failures.len());
    assert!(
        failures.is_empty(),
        "render hataları ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Bilinen render sapmaları: (dosya son eki, sayfa, min PSNR, neden).
/// Bunlar test FAIL etmez; raporda "known deviation" olarak sayılır.
const KNOWN_PSNR_DEVIATIONS: &[(&str, usize, f64, &str)] = &[
    (
        "TWG test suite A019-pdfa2-pass-b.pdf",
        0,
        0.0,
        "Spec-dışı aşırı CTM (-3.4e38); render güvenliği için CTM yok sayılır, mutool clamp eder",
    ),
    (
        "PDF_A-2b/6.2 Graphics/6.2.10 Transparency/veraPDF test suite 6-2-10-t06-fail-c.pdf",
        0,
        0.0,
        "Tiling pattern + ExtGState /BM Darken şeffaflık/karışım farkı",
    ),
    (
        "PDF_A-4/6.2 Graphics/6.2.9 Transparency/veraPDF test suite 6-2-9-t06-fail-c.pdf",
        0,
        0.0,
        "Tiling pattern + ExtGState /BM Darken şeffaflık/karışım farkı (PDF/A-4 varyantı)",
    ),
];

fn known_deviation(path: &std::path::Path, page: usize) -> Option<(f64, &'static str)> {
    let normalized = path.to_string_lossy().replace('\\', "/");
    KNOWN_PSNR_DEVIATIONS
        .iter()
        .find_map(|(suffix, p, min, reason)| {
            if *p == page && normalized.ends_with(suffix) {
                Some((*min, *reason))
            } else {
                None
            }
        })
}

fn decode_png_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let width = info.width;
    let height = info.height;
    let bytes = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            let (chunks, _) = bytes.as_chunks::<3>();
            for px in chunks {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            let (chunks, _) = bytes.as_chunks::<2>();
            for px in chunks {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => return None,
    };
    Some((width, height, rgba))
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mse: f64 = a
        .iter()
        .zip(b.iter())
        .map(|(&x, &y)| {
            let d = x as f64 - y as f64;
            d * d
        })
        .sum::<f64>()
        / a.len() as f64;
    if mse == 0.0 {
        return f64::INFINITY;
    }
    10.0 * ((255.0f64 * 255.0) / mse).log10()
}

#[ignore]
#[test]
fn corpus_compare_to_reference() {
    let dir = match std::env::var("PDF_CORPUS_DIR") {
        Ok(value) => PathBuf::from(value),
        Err(_) => return,
    };
    let ref_dir = match std::env::var("PDF_CORPUS_REF_DIR") {
        Ok(value) => PathBuf::from(value),
        Err(_) => return,
    };
    if !dir.is_dir() || !ref_dir.is_dir() {
        return;
    }
    let min_psnr: f64 = std::env::var("PDF_CORPUS_MIN_PSNR")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30.0);

    let pdfs = collect_pdfs(&dir);
    let mut failures = Vec::new();
    let mut known_deviations: Vec<String> = Vec::new();
    let mut compared = 0usize;
    let mut psnr_sum = 0.0f64;
    let mut psnr_count = 0usize;
    let mut skipped_no_ref = 0usize;
    let mut skipped_render = 0usize;
    let mut skipped_decode = 0usize;
    let mut skipped_load = 0usize;

    for path in &pdfs {
        let data = match fs::read(path) {
            Ok(data) => data,
            Err(_) => {
                skipped_load += 1;
                continue;
            }
        };
        let mut document = match Document::load(data) {
            Ok(d) => d,
            Err(_) => {
                skipped_load += 1;
                continue;
            }
        };
        let pages = match document.pages() {
            Ok(p) => p,
            Err(_) => {
                skipped_load += 1;
                continue;
            }
        };
        let mut renderer = DocumentRenderer::for_test();
        let displays = match renderer.render_all(&mut document, &pages, [800.0, 600.0]) {
            Ok(d) => d,
            Err(_) => {
                skipped_render += pages.len();
                continue;
            }
        };
        for (i, page) in pages.iter().enumerate() {
            let rel = path.strip_prefix(&dir).unwrap_or(path);
            let ref_path = ref_dir
                .join(rel)
                .with_extension("")
                .join(format!("page-{i}.png"));
            let ref_path = if ref_path.exists() {
                ref_path
            } else {
                // Alternatif: <rel>.pageN.png veya <rel>.png (tek sayfa)
                let alt = ref_dir.join(format!("{}.{i}.png", rel.display()));
                let single = ref_dir.join(rel).with_extension("png");
                if alt.exists() {
                    alt
                } else if i == 0 && single.exists() {
                    single
                } else {
                    skipped_no_ref += 1;
                    continue;
                }
            };

            let ref_png = match fs::read(&ref_path) {
                Ok(b) => b,
                Err(_) => {
                    skipped_no_ref += 1;
                    continue;
                }
            };
            let Some((rw, rh, ref_rgba)) = decode_png_rgba(&ref_png) else {
                skipped_decode += 1;
                continue;
            };

            let raster = SoftwareRasterizer::new(rw as usize, rh as usize);
            let mut engine = RenderEngine::new(raster);
            if engine
                .render_page(page, &displays[i], [rw as f32, rh as f32])
                .is_err()
            {
                skipped_render += 1;
                continue;
            }
            let our_png = match engine.target().to_png() {
                Ok(p) => p,
                Err(_) => {
                    skipped_render += 1;
                    continue;
                }
            };
            let Some((ow, oh, our_rgba)) = decode_png_rgba(&our_png) else {
                skipped_decode += 1;
                continue;
            };
            if ow != rw || oh != rh {
                failures.push(format!(
                    "{} sayfa {i}: boyut farklı (bizim={}x{}, referans={}x{})",
                    path.display(),
                    ow,
                    oh,
                    rw,
                    rh
                ));
                continue;
            }
            let score = psnr(&our_rgba, &ref_rgba);
            compared += 1;
            if score.is_finite() {
                psnr_sum += score;
                psnr_count += 1;
            }
            if score < min_psnr {
                if let Some((known_min, reason)) = known_deviation(path, i) {
                    if score >= known_min {
                        known_deviations.push(format!(
                            "{} sayfa {i}: PSNR {:.2} dB < {:.2} dB [KNOWN] {reason}",
                            path.display(),
                            score,
                            min_psnr
                        ));
                    } else {
                        failures.push(format!(
                            "{} sayfa {i}: PSNR {:.2} dB < bilinen min {:.2} dB ({reason})",
                            path.display(),
                            score,
                            known_min
                        ));
                    }
                } else {
                    failures.push(format!(
                        "{} sayfa {i}: PSNR {:.2} dB < {:.2} dB",
                        path.display(),
                        score,
                        min_psnr
                    ));
                }
            }
        }
    }
    eprintln!(
        "skip: load={}, render={}, no_ref={}, decode={}",
        skipped_load, skipped_render, skipped_no_ref, skipped_decode
    );
    let avg = if psnr_count > 0 {
        psnr_sum / psnr_count as f64
    } else {
        0.0
    };
    eprintln!(
        "Karşılaştırılan sayfa: {compared}, ortalama PSNR: {avg:.2} dB, eşik: {min_psnr:.2} dB, hata: {}, bilinen sapma: {}, skip: load={}, render={}, no_ref={}, decode={}",
        failures.len(),
        known_deviations.len(),
        skipped_load,
        skipped_render,
        skipped_no_ref,
        skipped_decode
    );
    for d in &known_deviations {
        eprintln!("KNOWN: {d}");
    }
    assert!(
        compared > 0,
        "Hiç sayfa karşılaştırılmadı; referans yollarını/PNG'leri kontrol et (skip: load={skipped_load}, render={skipped_render}, no_ref={skipped_no_ref}, decode={skipped_decode})"
    );
    assert!(
        skipped_decode == 0,
        "PNG decode hataları var: {skipped_decode} (render/encoder çıktısı bozuk olabilir)"
    );
    assert!(
        failures.is_empty(),
        "PSNR hataları ({}):\n{}{}",
        failures.len(),
        failures.join("\n"),
        if known_deviations.is_empty() {
            String::new()
        } else {
            format!(
                "\n\nBilinen sapmalar ({}):\n{}",
                known_deviations.len(),
                known_deviations.join("\n")
            )
        }
    );
}
