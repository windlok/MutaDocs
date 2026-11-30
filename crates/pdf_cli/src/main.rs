#![forbid(unsafe_code)]

use pdf_core::render::engine::DocumentRenderer;
use pdf_core::render::raster::SoftwareRasterizer;
use pdf_core::{Document, PdfDocumentBuilder};
use std::env;
use std::fs;
use std::process::ExitCode;

/// Tek karede çizilecek azami piksel sayısı (RGBA ~160 MB üst sınır).
const MAX_RENDER_PIXELS: u64 = 40_000_000;
/// Tek eksende azami piksel boyutu.
const MAX_RENDER_DIM: u64 = 16_384;

/// PDF dosyasını boyut sınırı denetimiyle okur.
fn read_pdf(path: &str) -> Result<Vec<u8>, String> {
    let metadata =
        fs::metadata(path).map_err(|error| format!("Dosya bilgisi okunamadı: {error}"))?;
    if metadata.len() > Document::MAX_PDF_SIZE as u64 {
        return Err(format!(
            "Dosya çok büyük ({} bayt, sınır {} bayt)",
            metadata.len(),
            Document::MAX_PDF_SIZE
        ));
    }
    fs::read(path).map_err(|error| format!("Dosya okunamadı: {error}"))
}

/// Sayfa kutusundan güvenli (sınırlı) piksel boyutu hesaplar.
fn render_dimensions(media_box: [f64; 4]) -> (u64, u64) {
    let base_w = (media_box[2] - media_box[0]).abs().max(1.0);
    let base_h = (media_box[3] - media_box[1]).abs().max(1.0);
    let mut width = (base_w.round() as u64).clamp(1, MAX_RENDER_DIM);
    let mut height = (base_h.round() as u64).clamp(1, MAX_RENDER_DIM);
    let pixels = width.saturating_mul(height);
    if pixels > MAX_RENDER_PIXELS {
        let factor = (MAX_RENDER_PIXELS as f64 / pixels as f64).sqrt();
        width = ((width as f64 * factor).round() as u64).max(1);
        height = ((height as f64 * factor).round() as u64).max(1);
    }
    (width, height)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        return ExitCode::from(2);
    }
    match args[1].as_str() {
        "info" => cmd_info(&args),
        "render" => cmd_render(&args),
        "validate-pdfa" => cmd_validate_pdfa(&args),
        "extract-signature" => cmd_extract_signature(&args),
        _ => {
            print_usage();
            ExitCode::from(2)
        }
    }
}

fn print_usage() {
    eprintln!("Kullanım:");
    eprintln!("  pdf_cli info <dosya.pdf>");
    eprintln!("  pdf_cli render <dosya.pdf> <sayfa> <cikti.png>");
    eprintln!("  pdf_cli validate-pdfa <dosya.pdf>");
    eprintln!("  pdf_cli extract-signature <dosya.pdf> <cikti.bin>");
}

fn cmd_info(args: &[String]) -> ExitCode {
    if args.len() != 3 {
        print_usage();
        return ExitCode::from(2);
    }
    let data = match read_pdf(&args[2]) {
        Ok(data) => data,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let mut document = match Document::load(data) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("PDF yüklenemedi: {error}");
            return ExitCode::from(1);
        }
    };
    let pages = match document.pages() {
        Ok(pages) => pages,
        Err(error) => {
            eprintln!("Sayfa ağacı okunamadı: {error}");
            return ExitCode::from(1);
        }
    };
    println!("Sayfa sayısı: {}", pages.len());
    println!("Dil: {:?}", document.language().unwrap_or(None));
    println!(
        "Etiketli: {}",
        document.catalog_info().unwrap_or_default().is_marked
    );
    println!(
        "İmza alanları: {}",
        document
            .signature_fields()
            .map(|fields| fields.len())
            .unwrap_or(0)
    );
    if let Ok(info) = document.catalog_info() {
        println!("Metadata: {}", info.metadata.is_some());
    }
    ExitCode::SUCCESS
}

fn cmd_render(args: &[String]) -> ExitCode {
    if args.len() != 5 {
        print_usage();
        return ExitCode::from(2);
    }
    let data = match read_pdf(&args[2]) {
        Ok(data) => data,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let page_index: usize = match args[3].parse() {
        Ok(value) => value,
        Err(_) => {
            eprintln!("Sayfa numarası geçersiz: {}", args[3]);
            return ExitCode::from(2);
        }
    };
    let mut document = match Document::load(data) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("PDF yüklenemedi: {error}");
            return ExitCode::from(1);
        }
    };
    let pages = match document.pages() {
        Ok(pages) => pages,
        Err(error) => {
            eprintln!("Sayfa ağacı okunamadı: {error}");
            return ExitCode::from(1);
        }
    };
    if page_index >= pages.len() {
        eprintln!("Sayfa bulunamadı: {page_index}");
        return ExitCode::from(2);
    }
    let page = &pages[page_index];
    let (width, height) = render_dimensions(page.media_box);
    let viewport = [width as f32, height as f32];
    let mut renderer = DocumentRenderer::for_test();
    let display = match renderer.interpret_page(&mut document, page, viewport) {
        Ok(display) => display,
        Err(error) => {
            eprintln!("Render hatası: {error}");
            return ExitCode::from(1);
        }
    };
    let raster = SoftwareRasterizer::new(width as usize, height as usize);
    let mut engine = pdf_core::render::engine::RenderEngine::new(raster);
    if let Err(error) = engine.render_page(page, &display, viewport) {
        eprintln!("Sayfa çizilemedi: {error}");
        return ExitCode::from(1);
    }
    let png = match engine.target().to_png() {
        Ok(png) => png,
        Err(error) => {
            eprintln!("PNG üretilemedi: {error}");
            return ExitCode::from(1);
        }
    };
    if let Err(error) = fs::write(&args[4], png) {
        eprintln!("Çıktı yazılamadı: {error}");
        return ExitCode::from(1);
    }
    println!("{} yazıldı ({width}x{height})", args[4]);
    ExitCode::SUCCESS
}

fn cmd_validate_pdfa(args: &[String]) -> ExitCode {
    if args.len() != 3 {
        print_usage();
        return ExitCode::from(2);
    }
    let data = match read_pdf(&args[2]) {
        Ok(data) => data,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let mut document = match Document::load(data) {
        Ok(document) => document,
        Err(error) => {
            eprintln!("PDF yüklenemedi: {error}");
            return ExitCode::from(1);
        }
    };
    let report = match pdf_core::pdfa::validate(&mut document) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("Doğrulama hatası: {error}");
            return ExitCode::from(1);
        }
    };
    println!("Uyumlu: {}", report.is_compliant());
    for violation in &report.violations {
        println!("- {violation}");
    }
    if report.is_compliant() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn cmd_extract_signature(args: &[String]) -> ExitCode {
    if args.len() != 4 {
        print_usage();
        return ExitCode::from(2);
    }
    let data = match read_pdf(&args[2]) {
        Ok(data) => data,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let value = match pdf_core::interaction::sign::extract_signature_value(&data) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("İmza değeri çıkarılamadı: {error}");
            return ExitCode::from(1);
        }
    };
    if let Err(error) = fs::write(&args[3], value) {
        eprintln!("Çıktı yazılamadı: {error}");
        return ExitCode::from(1);
    }
    println!("{} yazıldı", args[3]);
    ExitCode::SUCCESS
}

#[allow(dead_code)]
fn _use_builder() {
    let _ = PdfDocumentBuilder::new();
}
