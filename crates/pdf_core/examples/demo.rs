//! Uçtan uca demo: sıfırdan inşa edilen PDF Engine & Viewer.
//!
//! Hiçbir harici PDF SDK'sı (PDFium, MuPDF, PDFTron vb.) kullanılmıyor.
//! Tüm boru hatı bu depodaki modüllerle çalışır:
//!
//!   binary parser → xref/trailer → katalog/sayfa → içerik akışı → display list
//!   → render engine → viewer → etkileşim (seçim / açıklama) → tile cache → WASM hazır arayüz
//!
//! Çalıştır:  cargo run --example demo --release

use pdf_core::content::state::WindingRule;
use pdf_core::content::{Color, DisplayItem, DisplayList, Path};
use pdf_core::document::Document;
use pdf_core::interaction::{hit_annotation, Rect};
use pdf_core::render::engine::RenderEngine;
use pdf_core::viewer::Viewer;

fn main() -> pdf_core::Result<()> {
    // ------------------------------------------------------------------
    // 1. Bellekte minimal bir PDF-1.4 belgesi üret (xref konumları doğru)
    // ------------------------------------------------------------------
    let pdf_bytes = build_minimal_pdf();

    // ------------------------------------------------------------------
    // 2. Belgeyi yükle (FAZ 1: ikili parser + xref)
    // ------------------------------------------------------------------
    let mut doc = Document::load(pdf_bytes.clone())?;
    let catalog = doc.catalog()?;
    println!("=== PDF Engine Demo ===");
    println!(
        "Catalog Type: {:?}",
        catalog.get("Type").and_then(|v| v.as_name())
    );

    // ------------------------------------------------------------------
    // 3. Sayfaları listele (FAZ 1: sayfa ağacı)
    // ------------------------------------------------------------------
    let pages = doc.pages()?;
    println!("Sayfa sayısı: {}", pages.len());
    for (i, page) in pages.iter().enumerate() {
        println!(
            "  Sayfa {}: obj {} gen {} MediaBox {:?}",
            i, page.object_number, page.generation, page.media_box
        );
    }

    // ------------------------------------------------------------------
    // 4. Görüntüleyiciye yükle (FAZ 6: Viewer)
    // ------------------------------------------------------------------
    let mut viewer = Viewer::new();
    viewer.load_pdf(pdf_bytes)?;
    println!("Viewer sayfa sayısı: {}", viewer.page_count());
    println!("Viewport: {:?}", viewer.viewport());
    println!("İlk zoom: {}", viewer.zoom());

    // ------------------------------------------------------------------
    // 5. Sayfa 0 için ek bir DisplayList hazırla ve render et (FAZ 2 & 4)
    //    load_pdf gerçek içerik akışını zaten yorumlamıştır; burada render
    //    hattını göstermek için örnek bir çizim listesi kullanıyoruz.
    // ------------------------------------------------------------------
    let mut path = Path::new();
    path.rect(50.0, 700.0, 200.0, 100.0); // sayfanın üst sol köşesine bir dikdörtgen

    let display = DisplayList {
        items: vec![
            DisplayItem::FillPath {
                path,
                color: Color::Rgb(0.2, 0.6, 1.0), // mavi
                winding: WindingRule::NonZero,
                alpha: 1.0,
                blend_mode: pdf_core::content::BlendMode::Normal,
            },
            DisplayItem::Text {
                run: pdf_core::content::text::TextRun {
                    font_name: "Helvetica".into(),
                    font_size: 14.0,
                    rendering_mode: pdf_core::content::text::TextRenderingMode::Fill,
                    chars: vec![
                        pdf_core::content::text::TextChar {
                            code: 0x41, // 'A'
                            x: 60.0,
                            y: 720.0,
                            advance: 7.0,
                            width: 500.0,
                            outline: None,
                            ..Default::default()
                        },
                        pdf_core::content::text::TextChar {
                            code: 0x42, // 'B'
                            x: 67.0,
                            y: 720.0,
                            advance: 7.0,
                            width: 500.0,
                            outline: None,
                            ..Default::default()
                        },
                    ],
                },
            },
        ],
        non_fatal_errors: Vec::new(),
    };

    viewer.set_page_display(0, display.clone());
    let rendered = viewer.render_page(0)?;
    println!(
        "Render edilen sayfa 0 DisplayList öğe sayısı: {}",
        rendered.len()
    );

    // RenderEngine ile direkt TestRenderTarget'a da çizdirebiliriz:
    let mut engine = RenderEngine::for_test();
    let page = doc.pages()?[0].clone();
    engine.render_page(&page, rendered, [800.0, 600.0])?;
    println!(
        "RenderEngine çizim çağrısı sayısı: {}",
        engine.draw_call_count()
    );

    // ------------------------------------------------------------------
    // 6. Etkileşim: metin seçimi (FAZ 5)
    // ------------------------------------------------------------------
    viewer.select_text_at(0, 63.0, 723.0)?; // 'A'nın üzeri
    viewer.extend_selection(0, 70.0, 723.0)?; // 'B'ye doğru genişlet
    let selected = viewer.finish_selection(0)?;
    println!("Seçili metin: '{}'", selected);
    assert_eq!(selected, "AB");

    // ------------------------------------------------------------------
    // 7. Etkileşim: açıklama ekle (FAZ 5)
    // ------------------------------------------------------------------
    viewer.add_annotation(
        0,
        Rect::new(50.0, 600.0, 250.0, 640.0),
        "Bu bir metin açıklamasıdır".into(),
    )?;
    println!(
        "Sayfa 0 açıklama sayısı: {}",
        viewer.page_annotations(0).len()
    );

    // ------------------------------------------------------------------
    // 8. Etkileşim: hit test (fare koordinatından annotation bulma)
    // ------------------------------------------------------------------
    let anns = viewer.page_annotations(0);
    if let Some(idx) = hit_annotation(anns, 100.0, 620.0) {
        println!(
            "Hit annotation indeksi: {} (tür: {:?})",
            idx, anns[idx].annotation_type
        );
    }

    // ------------------------------------------------------------------
    // 9. Zoom / Pan (FAZ 6)
    // ------------------------------------------------------------------
    viewer.set_zoom(1.5);
    viewer.pan_by(10.0, 20.0);
    println!("Son zoom: {}, pan: {:?}", viewer.zoom(), viewer.pan());

    // ------------------------------------------------------------------
    // 10. Tile cache istatistikleri (FAZ 6)
    // ------------------------------------------------------------------
    let (used, cap) = viewer.cache_stats();
    println!("Tile cache: {}/{}", used, cap);

    println!("\n=== Demo tamamlandı: her şey sıfırdan yazılan kodla çalıştı ===");
    Ok(())
}

/// Minimal PDF-1.4 belgesi (tek sayfa, boş içerik)
fn build_minimal_pdf() -> Vec<u8> {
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
        buf.extend_from_slice(format!("{:010} 00000 n \n", offset).as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{}\n%%EOF\n", xref_offset).as_bytes());

    buf
}
