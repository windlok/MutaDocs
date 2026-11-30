//! pdf_core için uçtan uca testler.
//!
//! Testler, disk üzerinde hazır bir PDF dosyasına değil; çalışma zamanında
//! bayt düzeyinde doğru xref konumlarıyla üretilen minimal PDF belgelerine
//! dayanır. Böylece testler, `cargo test`'in her ortamda çalışabileceği
//! şekilde kendi kendine yeterlidir.

use pdf_core::render::engine::DocumentRenderer;
use pdf_core::{Document, PdfObject, XRefEntry};

/// Klasik xref tablosu kullanan minimal bir PDF üretir.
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
    buf.extend_from_slice(format!("{}\n%%EOF\n", xref_offset).as_bytes());
    buf
}

fn content_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 5];
    buf.extend_from_slice(b"%PDF-1.4\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    let content = b"0 0 m 100 0 l 100 100 l h f\n";
    buf.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes());
    buf.extend_from_slice(content);
    buf.extend_from_slice(b"endstream\nendobj\n");

    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }

    buf.extend_from_slice(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

fn form_xobject_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 6];
    buf.extend_from_slice(b"%PDF-1.4\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /XObject << /Fm1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    let page_content = b"/Fm1 Do\n";
    buf.extend_from_slice(
        format!("4 0 obj\n<< /Length {} >>\nstream\n", page_content.len()).as_bytes(),
    );
    buf.extend_from_slice(page_content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    offsets[5] = buf.len();
    let form_content = b"0 0 m 100 0 l 100 100 l h f\n";
    buf.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Matrix [1 0 0 1 10 20] /Length {} >>\nstream\n",
            form_content.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(form_content);
    buf.extend_from_slice(b"endstream\nendobj\n");

    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }

    buf.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

fn image_xobject_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 6];
    buf.extend_from_slice(b"%PDF-1.4\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 1] /Resources << /XObject << /Im1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    let page_content = b"/Im1 Do\n";
    buf.extend_from_slice(
        format!("4 0 obj\n<< /Length {} >>\nstream\n", page_content.len()).as_bytes(),
    );
    buf.extend_from_slice(page_content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    offsets[5] = buf.len();
    let pixels = [255u8, 0, 0, 0, 255, 0];
    buf.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length {} >>\nstream\n",
            pixels.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(&pixels);
    buf.extend_from_slice(b"\nendstream\nendobj\n");
    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

/// JBIG2Decode filtreli bir görüntü içeren belge üretir.
///
/// Görüntü sözlüğünde `/JBIG2Globals` ile paylaşılan global segment akışı
/// da referanslanır (ISO 32000-1, 7.4.6).
fn jbig2_image_xobject_pdf() -> Vec<u8> {
    let page = include_bytes!("data/pattern-symbols.jb2");
    let globals = include_bytes!("data/pattern-globals.jb2");
    let mut buf = Vec::new();
    let mut offsets = [0usize; 7];
    buf.extend_from_slice(b"%PDF-1.5\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 16 8] /Resources << /XObject << /Im1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    let page_content = b"q 16 0 0 8 0 0 cm /Im1 Do Q\n";
    buf.extend_from_slice(
        format!("4 0 obj\n<< /Length {} >>\nstream\n", page_content.len()).as_bytes(),
    );
    buf.extend_from_slice(page_content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    offsets[5] = buf.len();
    buf.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /JBIG2Decode /JBIG2Globals 6 0 R /Length {} >>\nstream\n",
            page.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(page);
    buf.extend_from_slice(b"\nendstream\nendobj\n");
    offsets[6] = buf.len();
    buf.extend_from_slice(
        format!(
            "6 0 obj\n<< /Type /Stream /Length {} >>\nstream\n",
            globals.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(globals);
    buf.extend_from_slice(b"\nendstream\nendobj\n");
    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

/// JPEG 2000 (JPXDecode) filtreli bir görüntü içeren belge üretir.
#[cfg(not(target_arch = "wasm32"))]
fn jpx_image_xobject_pdf() -> Vec<u8> {
    let jpx = include_bytes!("data/gradient.jp2");
    let mut buf = Vec::new();
    let mut offsets = [0usize; 6];
    buf.extend_from_slice(b"%PDF-1.5\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 16 8] /Resources << /XObject << /Im1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    let page_content = b"q 16 0 0 8 0 0 cm /Im1 Do Q\n";
    buf.extend_from_slice(
        format!("4 0 obj\n<< /Length {} >>\nstream\n", page_content.len()).as_bytes(),
    );
    buf.extend_from_slice(page_content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    offsets[5] = buf.len();
    buf.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /JPXDecode /Length {} >>\nstream\n",
            jpx.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(jpx);
    buf.extend_from_slice(b"\nendstream\nendobj\n");
    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

/// PDF 1.5 object stream + xref stream kullanan bir belge üretir.
fn object_stream_pdf() -> Vec<u8> {
    let obj1 = b"<< /Type /Catalog /Pages 2 0 R >>";
    let obj2 = b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>";
    let obj3 = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>";

    let off1 = 0usize;
    let off2 = obj1.len();
    let off3 = off2 + obj2.len();
    let header = format!("1 {} 2 {} 3 {} ", off1, off2, off3).into_bytes();
    let first = header.len();

    let mut objstm_data = header;
    objstm_data.extend_from_slice(obj1);
    objstm_data.extend_from_slice(obj2);
    objstm_data.extend_from_slice(obj3);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"%PDF-1.5\n");

    let offset4 = buf.len();
    buf.extend_from_slice(
        format!(
            "4 0 obj\n<< /Type /ObjStm /N 3 /First {} /Length {} >>\nstream\n",
            first,
            objstm_data.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(&objstm_data);
    buf.extend_from_slice(b"\nendstream\nendobj\n");

    let offset5 = buf.len();

    let mut xref_data = Vec::new();
    xref_data.extend_from_slice(&[0u8, 0, 0, 0]);
    for index in 0..3u32 {
        xref_data.push(2u8);
        xref_data.extend_from_slice(&4u16.to_be_bytes());
        xref_data.push(index as u8);
    }
    for offset in [offset4 as u64, offset5 as u64] {
        xref_data.push(1u8);
        xref_data.extend_from_slice(&(offset as u16).to_be_bytes());
        xref_data.push(0u8);
    }

    buf.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /XRef /Size 6 /Root 1 0 R /W [1 2 1] /Index [0 6] /Length {} >>\nstream\n",
            xref_data.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(&xref_data);
    buf.extend_from_slice(b"\nendstream\nendobj\n");

    let xref_offset = offset5;
    buf.extend_from_slice(format!("startxref\n{}\n%%EOF\n", xref_offset).as_bytes());
    buf
}

#[test]
fn loads_classic_pdf_and_resolves_pages() {
    let mut doc = Document::load(minimal_pdf()).expect("PDF yüklenmeli");

    let catalog = doc.catalog().expect("katalog çözümlenmeli");
    assert_eq!(
        catalog.get("Type").and_then(|v| v.as_name()),
        Some("Catalog")
    );

    let pages = doc.pages().expect("sayfalar alınmalı");
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].object_number, 3);
    assert_eq!(pages[0].generation, 0);
    assert_eq!(pages[0].media_box, [0.0, 0.0, 612.0, 792.0]);
    assert!(pages[0].resources.is_none());
}

#[test]
fn resolves_indirect_references_on_demand() {
    let mut doc = Document::load(minimal_pdf()).unwrap();
    let catalog = doc.catalog().unwrap();
    let pages_ref = catalog.get("Pages").cloned().unwrap();

    let pages_node = doc.resolve(&pages_ref).unwrap();
    assert!(pages_node.is_type("Pages"));

    let kids = pages_node.get("Kids").cloned().unwrap();
    let kids = doc.resolve(&kids).unwrap();
    let first_page = kids.as_array().unwrap()[0].clone();
    let page = doc.resolve(&first_page).unwrap();
    assert!(page.is_type("Page"));
}

#[test]
fn reads_xref_stream_and_object_stream() {
    let data = object_stream_pdf();
    let mut doc = Document::load(data).expect("object stream PDF yüklenmeli");

    assert_eq!(
        doc.xref().entries.get(&0),
        Some(&XRefEntry::Free),
        "0 numaralı nesne serbest olmalı"
    );
    assert_eq!(
        doc.xref().entries.get(&1),
        Some(&XRefEntry::Compressed {
            stream_obj: 4,
            index: 0
        })
    );

    let catalog = doc.catalog().unwrap();
    assert!(catalog.get("Type").and_then(|v| v.as_name()) == Some("Catalog"));

    let pages = doc.pages().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].media_box, [0.0, 0.0, 612.0, 792.0]);
}

#[test]
fn caches_resolved_objects() {
    let mut doc = Document::load(minimal_pdf()).unwrap();
    let a = doc.get_object(3, 0).unwrap();
    let b = doc.get_object(3, 0).unwrap();
    assert_eq!(a, b);
}

#[test]
fn reports_missing_object() {
    let mut doc = Document::load(minimal_pdf()).unwrap();
    let result = doc.get_object(42, 0);
    assert!(result.is_err());
}

#[test]
fn rejects_wrong_generation_number() {
    let mut doc = Document::load(minimal_pdf()).unwrap();
    let result = doc.get_object(3, 1);
    assert!(matches!(result, Err(pdf_core::Error::ObjectNotFound(3, 1))));
}

#[test]
fn rejects_missing_pdf_header() {
    let mut data = minimal_pdf();
    data[0..8].copy_from_slice(b"%NOTPDF!");
    assert!(matches!(
        Document::load(data),
        Err(pdf_core::Error::InvalidPdf(_))
    ));
}

#[test]
fn rejects_missing_eof_marker() {
    let mut data = minimal_pdf();
    let eof = data
        .windows(5)
        .rposition(|window| window == b"%%EOF")
        .unwrap();
    data.truncate(eof);
    assert!(matches!(
        Document::load(data),
        Err(pdf_core::Error::InvalidPdf(_))
    ));
}

#[test]
fn parses_content_stream_operators() {
    // İçerik akışı belirteçleri; content stream yorumlayıcısı (Faz 2) için
    // sözcüksel altyapının hazır olduğunu doğrular.
    let input = b"q\n1 0 0 RG\nBT\n/F1 12 Tf\n(Hello, PDF!) Tj\nET\nQ\n";
    let mut parser = pdf_core::parser::Parser::new(input);
    let mut operands: Vec<PdfObject> = Vec::new();
    loop {
        let token = parser.lexer.peek_token().unwrap();
        if token == pdf_core::lexer::Token::Eof {
            break;
        }

        if matches!(
            token,
            pdf_core::lexer::Token::Name(_)
                | pdf_core::lexer::Token::LiteralString(_)
                | pdf_core::lexer::Token::Integer(_)
        ) {
            operands.push(parser.parse_object().unwrap());
        } else {
            parser.lexer.read_token().unwrap();
        }
    }
    assert!(operands.iter().any(|o| o.as_name() == Some("F1")));
    assert!(operands
        .iter()
        .any(|o| matches!(o, PdfObject::String(bytes) if bytes == b"Hello, PDF!")));
}

#[test]
fn document_renderer_interprets_page_contents() {
    let mut document = Document::load(content_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    let displays = renderer
        .render_all(&mut document, &pages, [100.0, 100.0])
        .expect("page contents should render");

    assert_eq!(displays.len(), 1);
    assert_eq!(displays[0].items.len(), 1);
    assert_eq!(renderer.engine().draw_call_count(), 1);
}

#[test]
fn document_renderer_expands_form_xobject() {
    let mut document = Document::load(form_xobject_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    let displays = renderer
        .render_all(&mut document, &pages, [100.0, 100.0])
        .expect("Form XObject should render");

    assert_eq!(displays.len(), 1);
    assert!(matches!(
        displays[0].items.as_slice(),
        [pdf_core::content::DisplayItem::FillPath { .. }]
    ));
    if let pdf_core::content::DisplayItem::FillPath { path, .. } = &displays[0].items[0] {
        assert_eq!(
            path.segments()[0],
            pdf_core::content::path::PathSegment::MoveTo { x: 10.0, y: 20.0 }
        );
    }

    assert_eq!(renderer.engine().draw_call_count(), 1);
}

#[test]
fn document_renderer_decodes_image_xobject() {
    let mut document = Document::load(image_xobject_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    let displays = renderer
        .render_all(&mut document, &pages, [2.0, 1.0])
        .expect("Image XObject should render");

    assert!(matches!(
        displays[0].items.as_slice(),
        [pdf_core::content::DisplayItem::Image { width: 2, height: 1, data, .. }]
            if data == &vec![255, 0, 0, 255, 0, 255, 0, 255]
    ));
    assert_eq!(renderer.engine().target().image_calls.len(), 1);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn document_renderer_decodes_jpx_image_xobject() {
    let mut document = Document::load(jpx_image_xobject_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    let displays = renderer
        .render_all(&mut document, &pages, [16.0, 8.0])
        .expect("JPX Image XObject should render");

    let data = match displays[0].items.as_slice() {
        [pdf_core::content::DisplayItem::Image {
            width: 16,
            height: 8,
            data,
            ..
        }] => data,
        other => panic!("beklenmeyen görüntü öğesi: {other:?}"),
    };
    // İlk piksel gradyanın (0, 40, 80) değerine karşılık gelir.
    assert_eq!(&data[0..4], &[0, 40, 80, 255]);
    // İkinci piksel (16, 56, 96).
    assert_eq!(&data[4..8], &[16, 56, 96, 255]);
}

#[test]
fn document_renderer_decodes_jbig2_image_xobject() {
    let mut document = Document::load(jbig2_image_xobject_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    let displays = renderer
        .render_all(&mut document, &pages, [16.0, 8.0])
        .expect("JBIG2 Image XObject should render");

    let data = match displays[0].items.as_slice() {
        [pdf_core::content::DisplayItem::Image {
            width: 16,
            height: 8,
            data,
            ..
        }] => data,
        other => panic!("beklenmeyen görüntü öğesi: {other:?}"),
    };
    // 1 bpc gri görüntü: siyah pikseller 0, beyaz pikseller 255.
    // Desen: (x + y) % 6 < 3 ise siyah.
    // RGBA düzeni: [gri, gri, gri, alfa] — her piksel 4 bayt.
    let is_black = |x: usize, y: usize| (x + y) % 6 < 3;
    assert_eq!(data[0], if is_black(0, 0) { 0 } else { 255 });
    assert_eq!(data[4], if is_black(1, 0) { 0 } else { 255 });
    // Dördüncü piksel (x = 3): (3 + 0) % 6 = 3 -> beyaz.
    assert_eq!(data[12], 255);
}

/// Shading (`sh` operatörü) kullanan bir belge üretir.
fn shading_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 6];
    buf.extend_from_slice(b"%PDF-1.5\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /Shading << /Sh1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    let content = b"0 0 100 100 re /Sh1 sh\n";
    buf.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes());
    buf.extend_from_slice(content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    // Shading sözlüğü: eksenel gölgeleme (tip 2), kırmızıdan maviye.
    offsets[5] = buf.len();
    let shading = b"5 0 obj\n<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 50 100 50] /Function << /FunctionType 2 /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >>\nendobj\n";
    buf.extend_from_slice(shading);

    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

#[test]
fn document_renderer_draws_shading() {
    let mut document = Document::load(shading_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    renderer
        .render_all(&mut document, &pages, [100.0, 100.0])
        .expect("shading should render");

    // Gölgeleme üçgenleri çizilmiş olmalı.
    let target = renderer.engine().target();
    assert!(!target.draw_calls.is_empty(), "gölgeleme cizilmeli");
    // Renkler kırmızı ve mavi arasında geçiş yapmalı.
    let mut max_red = 0.0f32;
    let mut max_blue = 0.0f32;
    for call in &target.draw_calls {
        let vertices = match &call.geometry {
            pdf_core::render::geometry::Geometry::FillTriangles { vertices, .. } => vertices,
            pdf_core::render::geometry::Geometry::StrokeTriangles { vertices, .. } => vertices,
            pdf_core::render::geometry::Geometry::TextQuads { vertices, .. } => vertices,
        };
        for vertex in vertices {
            max_red = max_red.max(vertex.r);
            max_blue = max_blue.max(vertex.b);
        }
    }
    assert!(max_red > 0.5, "kirmizi bilesen bulunmali: {max_red}");
    assert!(max_blue > 0.5, "mavi bilesen bulunmali: {max_blue}");
}

/// Döşeme deseni (tiling pattern) kullanan bir belge üretir.
fn tiling_pattern_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 6];
    buf.extend_from_slice(b"%PDF-1.5\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /Pattern << /P1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    let content = b"/Pattern cs /P1 scn 0 0 100 100 re f\n";
    buf.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes());
    buf.extend_from_slice(content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    // Döşeme deseni: 20x20 hücre, hücre içinde mavi kare.
    offsets[5] = buf.len();
    let pattern_content = b"0 0 20 20 re 0 0 1 rg f\n";
    buf.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /Pattern /PatternType 1 /PaintType 1 /BBox [0 0 20 20] /XStep 20 /YStep 20 /Resources << >> /Length {} >>\nstream\n",
            pattern_content.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(pattern_content);
    buf.extend_from_slice(b"endstream\nendobj\n");

    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

#[test]
fn document_renderer_draws_tiling_pattern() {
    let mut document = Document::load(tiling_pattern_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    renderer
        .render_all(&mut document, &pages, [100.0, 100.0])
        .expect("tiling pattern should render");

    // 100x100 alan 20x20 hücrelerle döşenmeli: 25 hücre (her biri 2 üçgen).
    let target = renderer.engine().target();
    let triangles: usize = target
        .draw_calls
        .iter()
        .map(|call| match &call.geometry {
            pdf_core::render::geometry::Geometry::FillTriangles { vertices, .. } => {
                vertices.len() / 3
            }
            pdf_core::render::geometry::Geometry::StrokeTriangles { vertices, .. } => {
                vertices.len() / 3
            }
            pdf_core::render::geometry::Geometry::TextQuads { vertices, .. } => vertices.len() / 3,
        })
        .sum();
    assert!(triangles >= 25, "döşeme üçgenleri eksik: {triangles}");

    // Hücre rengi mavi olmalı.
    let mut max_blue = 0.0f32;
    for call in &target.draw_calls {
        let vertices = match &call.geometry {
            pdf_core::render::geometry::Geometry::FillTriangles { vertices, .. } => vertices,
            pdf_core::render::geometry::Geometry::StrokeTriangles { vertices, .. } => vertices,
            pdf_core::render::geometry::Geometry::TextQuads { vertices, .. } => vertices,
        };
        for vertex in vertices {
            max_blue = max_blue.max(vertex.b);
        }
    }
    assert!(max_blue > 0.5, "mavi bilesen bulunmali: {max_blue}");
}

/// Döşeme desenine `/ca` ile yarı saydamlık uygulayan belge.
fn tiling_pattern_alpha_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 7];
    buf.extend_from_slice(b"%PDF-1.5\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /Pattern << /P1 5 0 R >> /ExtGState << /GS0 6 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    let content = b"/GS0 gs /Pattern cs /P1 scn 0 0 100 100 re f\n";
    buf.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes());
    buf.extend_from_slice(content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    offsets[5] = buf.len();
    let pattern_content = b"0 0 20 20 re 0 0 1 rg f\n";
    buf.extend_from_slice(
        format!(
            "5 0 obj\n<< /Type /Pattern /PatternType 1 /PaintType 1 /BBox [0 0 20 20] /XStep 20 /YStep 20 /Resources << >> /Length {} >>\nstream\n",
            pattern_content.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(pattern_content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    offsets[6] = buf.len();
    buf.extend_from_slice(b"6 0 obj\n<< /Type /ExtGState /ca 0.5 >>\nendobj\n");

    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

#[test]
fn tiling_pattern_respects_fill_alpha() {
    let mut document = Document::load(tiling_pattern_alpha_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();
    renderer
        .render_all(&mut document, &pages, [100.0, 100.0])
        .expect("tiling pattern should render");
    let target = renderer.engine().target();
    assert!(!target.draw_calls.is_empty());
    for call in &target.draw_calls {
        let color = match &call.geometry {
            pdf_core::render::geometry::Geometry::FillTriangles { color, .. }
            | pdf_core::render::geometry::Geometry::StrokeTriangles { color, .. }
            | pdf_core::render::geometry::Geometry::TextQuads { color, .. } => *color,
        };
        assert!(
            (color.a - 0.5).abs() < 0.01,
            "döşeme alpha değeri 0.5 olmalı: {}",
            color.a
        );
    }
}

/// İsteğe bağlı içerik katmanı (OCG) kullanan bir belge üretir.
///
/// İki katman tanımlanır: `Layer1` görünür, `Layer2` gizli (`/OFF` listesinde).
fn optional_content_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 7];
    buf.extend_from_slice(b"%PDF-1.5\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R 6 0 R] /D << /Order [5 0 R 6 0 R] /OFF [6 0 R] /BaseState /ON >> >> >>\nendobj\n",
    );
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /Properties << /MC1 5 0 R /MC2 6 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    // İlk bölüm görünür katmana, ikinci gizli katmana bağlı.
    let content = b"/OC /MC1 BDC 0 0 10 10 re f EMC\n/OC /MC2 BDC 20 20 10 10 re f EMC\n";
    buf.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes());
    buf.extend_from_slice(content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    offsets[5] = buf.len();
    buf.extend_from_slice(b"5 0 obj\n<< /Type /OCG /Name (Layer1) /OC << /OC /MC1 >> >>\nendobj\n");
    offsets[6] = buf.len();
    buf.extend_from_slice(b"6 0 obj\n<< /Type /OCG /Name (Layer2) /OC << /OC /MC2 >> >>\nendobj\n");

    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

#[test]
fn document_renderer_hides_invisible_ocg_layer() {
    let mut document = Document::load(optional_content_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    renderer
        .render_all(&mut document, &pages, [100.0, 100.0])
        .expect("optional content should render");

    // Yalnızca görünür katman çizilmeli (tek kare).
    let target = renderer.engine().target();
    let fills = target.draw_calls.len();
    assert_eq!(fills, 1, "yalnızca görünür katman çizilmeliydi");
}

/// Type 3 font kullanan bir belge üretir.
///
/// Font, `square` adlı bir glifi içerik akışı olarak tanımlar; glif
/// kare şeklindedir.
fn type3_font_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 6];
    buf.extend_from_slice(b"%PDF-1.5\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F3 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    let content = b"BT /F3 100 Tf 10 100 Td (A) Tj ET\n";
    buf.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes());
    buf.extend_from_slice(content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    offsets[5] = buf.len();
    // Type 3 font sözlüğü: 0.01 ölçekli FontMatrix, 500 genişlik, kare glif.
    let glyph = b"0 0 500 500 re f";
    buf.extend_from_slice(
        b"5 0 obj\n<< /Type /Font /Subtype /Type3 /FontBBox [0 0 500 500] /FontMatrix [0.01 0 0 0.01 0 0] /CharProcs << /square 6 0 R >> /Encoding << /Differences [65 /square] >> /FirstChar 65 /LastChar 65 /Widths [500] /Resources << >> >>\nendobj\n",
    );
    // Glif akışı (6. nesne) — xref'te 7. girdi olarak yer alır.
    let glyph_offset = buf.len();
    buf.extend_from_slice(format!("6 0 obj\n<< /Length {} >>\nstream\n", glyph.len()).as_bytes());
    buf.extend_from_slice(glyph);
    buf.extend_from_slice(b"\nendstream\nendobj\n");

    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(format!("{glyph_offset:010} 00000 n \n").as_bytes());
    buf.extend_from_slice(b"trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

#[test]
fn document_renderer_draws_type3_font_glyph() {
    let mut document = Document::load(type3_font_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    renderer
        .render_all(&mut document, &pages, [200.0, 200.0])
        .expect("Type 3 font should render");

    // Glif karesi çizilmiş olmalı (dörtgen).
    let target = renderer.engine().target();
    let triangles: usize = target
        .draw_calls
        .iter()
        .map(|call| match &call.geometry {
            pdf_core::render::geometry::Geometry::FillTriangles { vertices, .. } => {
                vertices.len() / 3
            }
            pdf_core::render::geometry::Geometry::StrokeTriangles { vertices, .. } => {
                vertices.len() / 3
            }
            pdf_core::render::geometry::Geometry::TextQuads { vertices, .. } => vertices.len() / 3,
        })
        .sum();
    assert!(triangles >= 2, "Type 3 glif cizilmeliydi: {triangles}");
}

/// OCMD (optional content membership dictionary) kullanan bir belge üretir.
///
/// `Layer1` görünür, `Layer2` gizli. `AnyOn` politikalı OCMD, üyelerinden
/// herhangi biri görünürse içeriği görünür sayar.
fn ocmd_pdf() -> Vec<u8> {
    let mut buf = Vec::new();
    let mut offsets = [0usize; 8];
    buf.extend_from_slice(b"%PDF-1.5\n");
    offsets[1] = buf.len();
    buf.extend_from_slice(
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R 6 0 R 7 0 R] /D << /Order [5 0 R 6 0 R 7 0 R] /OFF [6 0 R] /BaseState /ON >> >> >>\nendobj\n",
    );
    offsets[2] = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets[3] = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /Properties << /MC1 5 0 R /MC2 6 0 R /MCD 7 0 R >> >> /Contents 4 0 R >>\nendobj\n",
    );
    offsets[4] = buf.len();
    // Üç bölüm: görünür OCG, gizli OCG ve OCMD (AnyOn: 5 görünür → görünür).
    let content = b"/OC /MC1 BDC 0 0 10 10 re f EMC\n/OC /MC2 BDC 20 20 10 10 re f EMC\n/OC /MCD BDC 40 40 10 10 re f EMC\n";
    buf.extend_from_slice(format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes());
    buf.extend_from_slice(content);
    buf.extend_from_slice(b"endstream\nendobj\n");
    offsets[5] = buf.len();
    buf.extend_from_slice(b"5 0 obj\n<< /Type /OCG /Name (Layer1) >>\nendobj\n");
    offsets[6] = buf.len();
    buf.extend_from_slice(b"6 0 obj\n<< /Type /OCG /Name (Layer2) >>\nendobj\n");
    offsets[7] = buf.len();
    buf.extend_from_slice(b"7 0 obj\n<< /Type /OCMD /OCGs [5 0 R 6 0 R] /P /AnyOn >>\nendobj\n");

    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 8\n0000000000 65535 f \n");
    for offset in &offsets[1..] {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
    buf
}

#[test]
fn document_renderer_applies_ocmd_policy() {
    let mut document = Document::load(ocmd_pdf()).expect("PDF should load");
    let pages = document.pages().expect("page tree should load");
    let mut renderer = DocumentRenderer::for_test();

    renderer
        .render_all(&mut document, &pages, [100.0, 100.0])
        .expect("optional content should render");

    // Yalnızca görünür OCG ve OCMD (AnyOn → Layer1 görünür) bölümleri
    // çizilmeli: iki dolgu.
    let target = renderer.engine().target();
    assert_eq!(
        target.draw_calls.len(),
        2,
        "gizli katman çizilmemeliydi: {:?}",
        target.draw_calls.len()
    );
}
