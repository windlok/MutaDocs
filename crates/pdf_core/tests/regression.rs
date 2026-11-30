//! Regresyon test corpus'u.
//!
//! Gerçek dünya PDF özelliklerini taklit eden belgeler üretir ve bunların
//! doğru ayrıştırıldığını, render edildiğini ve doğru çözümlendiğini doğrular.
//!
//! Kapsanan senaryolar:
//!
//! | # | Senaryo | PDF özelliği |
//! |---|---------|--------------|
//! | 1 | Katmanlı sayfa ağacı | `/Pages` → `/Kids` → `/Page` hiyerarşisi |
//! | 2 | Artımsal güncelleme | `/Prev` xref zinciri |
//! | 3 | XRef stream + object stream | PDF 1.5 tam kombinasyonu |
//! | 4 | Sıkıştırılmış içerik | `FlateDecode` içerik akışı |
//! | 5 | Sayfa inheritance | Parent'tan `/MediaBox`, `/Resources` |
//! | 6 | Form alanları | `/AcroForm`, widget annotation'lar |
//! | 7 | Bağlantı açıklamaları | `/Link` + `/Dest` |
//! | 8 | ToUnicode CMAP | Metin çıkarsama |
//! | 9 | Inline image | `BI`/`ID`/`EI` satır içi görüntü |
//! | 10 | Çok sayfalı belge | 3 sayfa, farklı içerikler |

use std::collections::BTreeMap;

use pdf_core::content::interpreter::ContentInterpreter;
use pdf_core::content::resources::Resources;
use pdf_core::content::DisplayItem;
use pdf_core::document::Document;
use pdf_core::font::cmap::CMap;
use pdf_core::object::PdfObject;
use pdf_core::viewer::Viewer;

// ---------------------------------------------------------------------
// Yardımcılar
// ---------------------------------------------------------------------

/// PDF nesnesini metne çevirir.
fn render_object(object: &PdfObject) -> String {
    match object {
        PdfObject::Null => "null".into(),
        PdfObject::Boolean(value) => value.to_string(),
        PdfObject::Integer(value) => value.to_string(),
        PdfObject::Real(value) => {
            if value.fract() == 0.0 {
                format!("{value:.1}")
            } else {
                format!("{value}")
            }
        }
        PdfObject::String(bytes) => format!("({})", String::from_utf8_lossy(bytes)),
        PdfObject::Name(name) => format!("/{name}"),
        PdfObject::Array(items) => {
            let rendered: Vec<String> = items.iter().map(render_object).collect();
            format!("[{}]", rendered.join(" "))
        }
        PdfObject::Dictionary(dict) => {
            let entries: Vec<(&str, PdfObject)> =
                dict.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
            let parts: Vec<String> = entries
                .iter()
                .map(|(key, value)| format!("/{key} {}", render_object(value)))
                .collect();
            format!("<< {} >>", parts.join(" "))
        }
        PdfObject::Stream(stream) => {
            format!("<< /Length {} >>\nstream\n", stream.data.len())
        }
        PdfObject::Reference(number, generation) => format!("{number} {generation} R"),
    }
}

/// Sözlükten nesne gövdesi üretir.
fn dict(pairs: &[(&str, PdfObject)]) -> String {
    let parts: Vec<String> = pairs
        .iter()
        .map(|(key, value)| format!("/{key} {}", render_object(value)))
        .collect();
    format!("<< {} >>", parts.join(" "))
}

/// Sayı dizisi yardımcısı.
fn nums(values: &[i64]) -> PdfObject {
    PdfObject::Array(values.iter().map(|v| PdfObject::Integer(*v)).collect())
}

/// Klasik xref tablosu + trailer ile PDF üretir.
fn build_classic_pdf(objects: &[(u32, String)], root: u32) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"%PDF-1.7\n");
    let mut offsets: BTreeMap<u32, usize> = BTreeMap::new();

    for (number, body) in objects {
        offsets.insert(*number, buf.len());
        buf.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
    }

    let xref_offset = buf.len();
    let max = objects.iter().map(|(n, _)| *n).max().unwrap_or(0);
    buf.extend_from_slice(format!("xref\n0 {}\n", max + 1).as_bytes());
    buf.extend_from_slice(b"0000000000 65535 f \n");
    for number in 1..=max {
        let offset = offsets.get(&number).copied().unwrap_or(0);
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root {root} 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            max + 1
        )
        .as_bytes(),
    );
    buf
}

// ---------------------------------------------------------------------
// 1. Katmanlı sayfa ağacı
// ---------------------------------------------------------------------

#[test]
fn parses_nested_page_tree() {
    let pdf = build_classic_pdf(
        &[
            (
                1,
                dict(&[
                    ("Type", PdfObject::Name("Catalog".into())),
                    ("Pages", PdfObject::Reference(2, 0)),
                ]),
            ),
            (
                2,
                dict(&[
                    ("Type", PdfObject::Name("Pages".into())),
                    ("Kids", PdfObject::Array(vec![PdfObject::Reference(3, 0)])),
                    ("Count", PdfObject::Integer(1)),
                ]),
            ),
            (
                3,
                dict(&[
                    ("Type", PdfObject::Name("Page".into())),
                    ("Parent", PdfObject::Reference(2, 0)),
                    ("MediaBox", nums(&[0, 0, 595, 842])),
                ]),
            ),
        ],
        1,
    );

    let mut doc = Document::load(pdf).unwrap();
    let pages = doc.pages().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].media_box, [0.0, 0.0, 595.0, 842.0]);
}

// ---------------------------------------------------------------------
// 2. Artımsal güncelleme (/Prev)
// ---------------------------------------------------------------------

#[test]
fn parses_incremental_update() {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"%PDF-1.7\n");

    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let first_xref = buf.len();
    buf.extend_from_slice(b"xref\n0 2\n0000000000 65535 f \n0000000009 00000 n \n");
    buf.extend_from_slice(b"trailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{first_xref}\n%%EOF\n").as_bytes());

    // Artımsal güncelleme: 2 ve 3. nesneler eklenir
    let obj2_offset = buf.len();
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    let obj3_offset = buf.len();
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>\nendobj\n",
    );
    let second_xref = buf.len();
    buf.extend_from_slice(b"xref\n0 1\n0000000000 65535 f \n2 2\n");
    buf.extend_from_slice(format!("{obj2_offset:010} 00000 n \n").as_bytes());
    buf.extend_from_slice(format!("{obj3_offset:010} 00000 n \n").as_bytes());
    buf.extend_from_slice(b"trailer\n<< /Size 4 /Root 1 0 R /Prev ");
    buf.extend_from_slice(format!("{first_xref} >>\nstartxref\n").as_bytes());
    buf.extend_from_slice(format!("{second_xref}\n%%EOF\n").as_bytes());

    let mut doc = Document::load(buf).unwrap();
    let pages = doc.pages().unwrap();
    assert_eq!(pages.len(), 1, "artımsal güncellemedeki sayfa okunmalı");
    assert_eq!(pages[0].media_box, [0.0, 0.0, 612.0, 792.0]);
}

// ---------------------------------------------------------------------
// 3. XRef stream + object stream (PDF 1.5)
// ---------------------------------------------------------------------

#[test]
fn parses_xref_stream_document() {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"%PDF-1.5\n");

    // Object stream içeriği: 3 nesne (GID 3 = Catalog, GID 4 = Pages, GID 5 = Page)
    let objs: [&[u8]; 3] = [
        b"<< /Type /Catalog /Pages 4 0 R >>",
        b"<< /Type /Pages /Kids [5 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 4 0 R /MediaBox [0 0 612 792] >>",
    ];
    // Header: "3 <off3> 4 <off4> 5 <off5>" — offset'ler /First'ten itibaren.
    let mut header = String::new();
    let mut body = Vec::new();
    for (i, obj) in objs.iter().enumerate() {
        header.push_str(&format!("{} {} ", i + 3, body.len()));
        body.extend_from_slice(obj);
        body.push(b' ');
    }
    let first = header.len();
    let mut objstm_data = header.into_bytes();
    objstm_data.extend_from_slice(&body);

    let objstm_offset = buf.len();
    buf.extend_from_slice(
        format!(
            "2 0 obj\n<< /Type /ObjStm /N 3 /First {first} /Length {} >>\nstream\n",
            objstm_data.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(&objstm_data);
    buf.extend_from_slice(b"\nendstream\nendobj\n");

    let xref_stream_offset = buf.len();
    let xref_offset = buf.len();
    // W = [1, 4, 1] → tür(1) + ofset(4) + indeks(1)
    let mut xref_data: Vec<u8> = Vec::new();
    let mut push_entry = |kind: u8, offset: u32, index: u8| {
        xref_data.push(kind);
        xref_data.extend_from_slice(&offset.to_be_bytes());
        xref_data.push(index);
    };
    push_entry(0, 0, 0); // 0: serbest
    push_entry(1, xref_offset as u32, 0); // 1: xref stream
    push_entry(1, objstm_offset as u32, 0); // 2: object stream
    push_entry(2, 2, 0); // 3: object stream içinde (index 0 = Catalog)
    push_entry(2, 2, 1); // 4: object stream içinde (index 1 = Pages)
    push_entry(2, 2, 2); // 5: object stream içinde (index 2 = Page)
    push_entry(1, xref_stream_offset as u32, 0); // 6: xref stream

    buf.extend_from_slice(
        format!(
            "6 0 obj\n<< /Type /XRef /Size 7 /Root 3 0 R /W [1 4 1] /Index [0 7] /Length {} >>\nstream\n",
            xref_data.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(&xref_data);
    buf.extend_from_slice(b"\nendstream\nendobj\n");
    buf.extend_from_slice(format!("startxref\n{xref_offset}\n%%EOF\n").as_bytes());

    let mut doc = Document::load(buf).unwrap();
    let pages = doc.pages().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].media_box, [0.0, 0.0, 612.0, 792.0]);
}

// ---------------------------------------------------------------------
// 4. Sıkıştırılmış içerik akışı
// ---------------------------------------------------------------------

#[test]
fn parses_flate_compressed_content() {
    use flate2::write::ZlibEncoder;
    use std::io::Write;

    let content = b"BT /F1 12 Tf 72 720 Td (Merhaba) Tj ET";
    let mut encoder = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(content).unwrap();
    let compressed = encoder.finish().unwrap();

    let mut buf = Vec::new();
    buf.extend_from_slice(b"%PDF-1.7\n");
    let mut offsets = Vec::new();

    offsets.push(buf.len());
    buf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    offsets.push(buf.len());
    buf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
    offsets.push(buf.len());
    buf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>\nendobj\n",
    );
    offsets.push(buf.len());
    buf.extend_from_slice(
        format!(
            "4 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream\n",
            compressed.len()
        )
        .as_bytes(),
    );
    buf.extend_from_slice(&compressed);
    buf.extend_from_slice(b"\nendstream\nendobj\n");

    let xref_offset = buf.len();
    buf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in &offsets {
        buf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    buf.extend_from_slice(b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n");
    buf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());

    let mut doc = Document::load(buf).unwrap();
    let pages = doc.pages().unwrap();
    let contents = pages[0].contents.clone().unwrap();
    let stream = doc.resolve(&contents).unwrap();
    let stream = stream.as_stream().unwrap();
    assert_eq!(stream.data, content, "FlateDecode çözülmeli");
}

// ---------------------------------------------------------------------
// 5. Sayfa inheritance
// ---------------------------------------------------------------------

#[test]
fn inherits_page_attributes_from_parent() {
    let pdf = build_classic_pdf(
        &[
            (
                1,
                dict(&[
                    ("Type", PdfObject::Name("Catalog".into())),
                    ("Pages", PdfObject::Reference(2, 0)),
                ]),
            ),
            (
                2,
                dict(&[
                    ("Type", PdfObject::Name("Pages".into())),
                    ("Kids", PdfObject::Array(vec![PdfObject::Reference(3, 0)])),
                    ("Count", PdfObject::Integer(1)),
                    ("MediaBox", nums(&[0, 0, 300, 400])),
                    ("Resources", PdfObject::Dictionary(BTreeMap::new())),
                ]),
            ),
            (
                3,
                dict(&[
                    ("Type", PdfObject::Name("Page".into())),
                    ("Parent", PdfObject::Reference(2, 0)),
                ]),
            ),
        ],
        1,
    );

    let mut doc = Document::load(pdf).unwrap();
    let pages = doc.pages().unwrap();
    assert_eq!(pages[0].media_box, [0.0, 0.0, 300.0, 400.0]);
    assert!(pages[0].resources.is_some());
}

// ---------------------------------------------------------------------
// 6. Form alanları
// ---------------------------------------------------------------------

#[test]
fn reads_acroform_fields() {
    let pdf = build_classic_pdf(
        &[
            (
                1,
                dict(&[
                    ("Type", PdfObject::Name("Catalog".into())),
                    ("Pages", PdfObject::Reference(2, 0)),
                    ("AcroForm", PdfObject::Reference(4, 0)),
                ]),
            ),
            (
                2,
                dict(&[
                    ("Type", PdfObject::Name("Pages".into())),
                    ("Kids", PdfObject::Array(vec![PdfObject::Reference(3, 0)])),
                    ("Count", PdfObject::Integer(1)),
                ]),
            ),
            (
                3,
                dict(&[
                    ("Type", PdfObject::Name("Page".into())),
                    ("Parent", PdfObject::Reference(2, 0)),
                    ("MediaBox", nums(&[0, 0, 612, 792])),
                    (
                        "Annots",
                        PdfObject::Array(vec![
                            PdfObject::Reference(5, 0),
                            PdfObject::Reference(6, 0),
                        ]),
                    ),
                ]),
            ),
            (
                4,
                dict(&[(
                    "Fields",
                    PdfObject::Array(vec![PdfObject::Reference(5, 0), PdfObject::Reference(6, 0)]),
                )]),
            ),
            (
                5,
                dict(&[
                    ("Type", PdfObject::Name("Annot".into())),
                    ("Subtype", PdfObject::Name("Widget".into())),
                    ("FT", PdfObject::Name("Tx".into())),
                    ("T", PdfObject::String(b"ad".to_vec())),
                    ("V", PdfObject::String(b"Ali".to_vec())),
                    ("Rect", nums(&[20, 700, 200, 730])),
                ]),
            ),
            (
                6,
                dict(&[
                    ("Type", PdfObject::Name("Annot".into())),
                    ("Subtype", PdfObject::Name("Widget".into())),
                    ("FT", PdfObject::Name("Btn".into())),
                    ("T", PdfObject::String(b"onay".to_vec())),
                    ("V", PdfObject::Name("Off".into())),
                    ("Rect", nums(&[20, 650, 40, 670])),
                ]),
            ),
        ],
        1,
    );

    let mut doc = Document::load(pdf).unwrap();
    let info = doc.catalog_info().unwrap();
    assert_eq!(info.form_fields.len(), 2);
    assert_eq!(info.form_fields[0].field_type, "Tx");
    assert_eq!(info.form_fields[0].name.as_deref(), Some("ad"));
    assert_eq!(info.form_fields[0].value.as_deref(), Some("Ali"));
    assert_eq!(info.form_fields[1].field_type, "Btn");
}

// ---------------------------------------------------------------------
// 7. Bağlantı açıklamaları
// ---------------------------------------------------------------------

#[test]
fn reads_link_annotations_with_destination() {
    let pdf = build_classic_pdf(
        &[
            (
                1,
                dict(&[
                    ("Type", PdfObject::Name("Catalog".into())),
                    ("Pages", PdfObject::Reference(2, 0)),
                ]),
            ),
            (
                2,
                dict(&[
                    ("Type", PdfObject::Name("Pages".into())),
                    ("Kids", PdfObject::Array(vec![PdfObject::Reference(3, 0)])),
                    ("Count", PdfObject::Integer(1)),
                ]),
            ),
            (
                3,
                dict(&[
                    ("Type", PdfObject::Name("Page".into())),
                    ("Parent", PdfObject::Reference(2, 0)),
                    ("MediaBox", nums(&[0, 0, 612, 792])),
                    ("Annots", PdfObject::Array(vec![PdfObject::Reference(4, 0)])),
                ]),
            ),
            (
                4,
                dict(&[
                    ("Type", PdfObject::Name("Annot".into())),
                    ("Subtype", PdfObject::Name("Link".into())),
                    ("Rect", nums(&[10, 10, 110, 30])),
                    (
                        "Dest",
                        PdfObject::Array(vec![
                            PdfObject::Integer(0),
                            PdfObject::Name("XYZ".into()),
                            PdfObject::Integer(0),
                            PdfObject::Integer(792),
                            PdfObject::Null,
                        ]),
                    ),
                ]),
            ),
        ],
        1,
    );

    let mut doc = Document::load(pdf).unwrap();
    let pages = doc.pages().unwrap();
    let annotations = doc.annotations_for_page(&pages[0]).unwrap();
    assert_eq!(annotations.len(), 1);
    assert!(annotations[0].is_clickable());
    assert_eq!(annotations[0].rect().x1, 110.0);
}

// ---------------------------------------------------------------------
// 8. ToUnicode CMAP
// ---------------------------------------------------------------------

#[test]
fn extracts_text_via_to_unicode_cmap() {
    let cmap = "begincmap\n2 beginbfchar\n<0041> <00C7>\n<0042> <00FC>\nendbfchar\nendcmap";
    let parsed = CMap::parse(cmap.as_bytes()).unwrap();
    assert_eq!(parsed.map(0x41), Some(0x00C7));
    assert_eq!(parsed.map(0x42), Some(0x00FC));
    assert_eq!(parsed.map(0x43), None);
}

// ---------------------------------------------------------------------
// 9. Inline image
// ---------------------------------------------------------------------

#[test]
fn interprets_inline_image_operator() {
    let content = b"q 100 0 0 100 10 10 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x01\x02\x03\x04 EI Q";
    let mut interpreter = ContentInterpreter::new(Resources::default());
    let display = interpreter.interpret(content).unwrap();

    let image = display
        .items
        .iter()
        .find(|item| matches!(item, DisplayItem::Image { .. }))
        .expect("inline image üretilmeli");

    match image {
        DisplayItem::Image {
            width,
            height,
            data,
            ..
        } => {
            assert_eq!(*width, 2);
            assert_eq!(*height, 2);
            assert_eq!(data, &vec![1u8, 2, 3, 4]);
        }
        _ => unreachable!(),
    }
}

// ---------------------------------------------------------------------
// 10. Viewer uçtan uca
// ---------------------------------------------------------------------

#[test]
fn viewer_loads_and_zooms_document() {
    let pdf = build_classic_pdf(
        &[
            (
                1,
                dict(&[
                    ("Type", PdfObject::Name("Catalog".into())),
                    ("Pages", PdfObject::Reference(2, 0)),
                ]),
            ),
            (
                2,
                dict(&[
                    ("Type", PdfObject::Name("Pages".into())),
                    ("Kids", PdfObject::Array(vec![PdfObject::Reference(3, 0)])),
                    ("Count", PdfObject::Integer(1)),
                ]),
            ),
            (
                3,
                dict(&[
                    ("Type", PdfObject::Name("Page".into())),
                    ("Parent", PdfObject::Reference(2, 0)),
                    ("MediaBox", nums(&[0, 0, 612, 792])),
                ]),
            ),
        ],
        1,
    );

    let mut viewer = Viewer::new();
    viewer.load_pdf(pdf).unwrap();
    assert_eq!(viewer.page_count(), 1);

    viewer.set_zoom(2.0);
    assert!((viewer.zoom() - 2.0).abs() < 1e-9);
    viewer.pan_by(5.0, -5.0);
    assert_eq!(viewer.pan(), (5.0, -5.0));
}

// ---------------------------------------------------------------------
// 11. Çok sayfalı belge
// ---------------------------------------------------------------------

#[test]
fn parses_multi_page_document() {
    let page_body = |number: u32| {
        (
            number,
            dict(&[
                ("Type", PdfObject::Name("Page".into())),
                ("Parent", PdfObject::Reference(2, 0)),
                ("MediaBox", nums(&[0, 0, 612, 792])),
            ]),
        )
    };
    let pdf = build_classic_pdf(
        &[
            (
                1,
                dict(&[
                    ("Type", PdfObject::Name("Catalog".into())),
                    ("Pages", PdfObject::Reference(2, 0)),
                ]),
            ),
            (
                2,
                dict(&[
                    ("Type", PdfObject::Name("Pages".into())),
                    (
                        "Kids",
                        PdfObject::Array(vec![
                            PdfObject::Reference(3, 0),
                            PdfObject::Reference(4, 0),
                            PdfObject::Reference(5, 0),
                        ]),
                    ),
                    ("Count", PdfObject::Integer(3)),
                ]),
            ),
            page_body(3),
            page_body(4),
            page_body(5),
        ],
        1,
    );

    let mut doc = Document::load(pdf).unwrap();
    let pages = doc.pages().unwrap();
    assert_eq!(pages.len(), 3);
    for page in &pages {
        assert_eq!(page.media_box, [0.0, 0.0, 612.0, 792.0]);
    }
}
