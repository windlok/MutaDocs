//! PDF/A üretimi ve doğrulaması (ISO 19005-1/-2/-3).
//!
//! Bu modül `PdfDocumentBuilder` üzerinde PDF/A uyumlu belge **üretimi**
//! için gerekli katalog girdilerini (XMP kimliği, `/Lang`, `/OutputIntent`,
//! başlık) ayarlar ve üretilen belgeyi temel kurallara göre **doğrular**.
//!
//! Kapsam: PDF/A-1b, 2b ve 3b için gerekli katalog/metadata yapısı ve
//! yaygın yasaklı özellik denetimi. Yazı tipi gömme denetimi font katmanı
//! tarafından ayrıca yapılmalıdır.

use crate::document::Document;
use crate::error::Result;
use crate::object::PdfObject;
use crate::writer::PdfDocumentBuilder;

/// Desteklenen PDF/A sürümü.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfAVersion {
    /// PDF/A-1b.
    A1b,
    /// PDF/A-1a (erişilebilir).
    A1a,
    /// PDF/A-2b.
    A2b,
    /// PDF/A-2a (erişilebilir).
    A2a,
    /// PDF/A-3b.
    A3b,
    /// PDF/A-3a (erişilebilir).
    A3a,
}

impl PdfAVersion {
    /// XMP `pdfaid:part` değeri.
    pub fn part(self) -> u8 {
        match self {
            Self::A1b | Self::A1a => 1,
            Self::A2b | Self::A2a => 2,
            Self::A3b | Self::A3a => 3,
        }
    }

    /// XMP `pdfaid:conformance` değeri.
    pub fn conformance(self) -> &'static str {
        match self {
            Self::A1b | Self::A2b | Self::A3b => "B",
            Self::A1a | Self::A2a | Self::A3a => "A",
        }
    }

    pub fn is_accessible(self) -> bool {
        matches!(self, Self::A1a | Self::A2a | Self::A3a)
    }
}

/// PDF/A üretim seçenekleri.
#[derive(Debug, Clone)]
pub struct PdfAOptions {
    pub version: PdfAVersion,
    pub title: String,
    pub language: String,
    /// Gömülü ICC çıkış profili (`/DestOutputProfile`).
    pub output_profile: Vec<u8>,
    pub output_identifier: String,
}

impl Default for PdfAOptions {
    fn default() -> Self {
        Self {
            version: PdfAVersion::A2b,
            title: String::new(),
            language: "en".into(),
            output_profile: Vec::new(),
            output_identifier: "sRGB".into(),
        }
    }
}

/// PDF/A doğrulama sonucu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfAReport {
    /// XMP'den okunan `pdfaid:part` değeri.
    pub part: Option<u8>,
    /// XMP'den okunan conformance değeri (`A` veya `B`).
    pub conformance: Option<String>,
    /// Uyumluluğu bozan kurallar.
    pub violations: Vec<String>,
}

impl PdfAReport {
    /// Belge doğrulandı mı?
    pub fn is_compliant(&self) -> bool {
        self.violations.is_empty()
    }
}

/// Builder'ı PDF/A uyumlu hale getirir.
pub fn configure(builder: &mut PdfDocumentBuilder, options: &PdfAOptions) {
    builder.set_language(options.language.clone());
    if !options.title.is_empty() {
        builder.set_document_title(options.title.clone());
    }
    if !options.output_profile.is_empty() {
        builder.set_output_intent(
            options.output_profile.clone(),
            options.output_identifier.clone(),
        );
    }
    if options.version.is_accessible() {
        let _ = builder.enable_tagging();
    }
    builder
        .set_xmp_metadata(xmp_metadata(options))
        .unwrap_or_default();
}

/// XMP metadata paketini üretir.
fn xmp_metadata(options: &PdfAOptions) -> Vec<u8> {
    format!(
        "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
         <rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" pdfaid:part=\"{}\" pdfaid:conformance=\"{}\"/>\n\
         <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
         <dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title>\n\
         <dc:language><rdf:Bag><rdf:li>{}</rdf:li></rdf:Bag></dc:language>\n\
         </rdf:Description>\n\
         </rdf:RDF>\n\
         </x:xmpmeta>\n\
         <?xpacket end=\"w\"?>",
        options.version.part(),
        options.version.conformance(),
        xml_escape(&options.title),
        xml_escape(&options.language),
    )
    .into_bytes()
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Belgeyi PDF/A kurallarına göre doğrular.
pub fn validate(document: &mut Document) -> Result<PdfAReport> {
    let catalog = document.catalog()?;
    let mut violations = Vec::new();

    if document.trailer().contains_key("Encrypt") {
        violations.push("PDF/A belgeleri şifrelenemez".to_string());
    }
    if catalog
        .get("Lang")
        .and_then(PdfObject::as_string_bytes)
        .is_none_or(|bytes| bytes.is_empty())
    {
        violations.push("katalogda /Lang eksik".to_string());
    }

    let mut part = None;
    let mut conformance = None;
    let metadata = catalog
        .get("Metadata")
        .cloned()
        .and_then(|value| document.resolve(&value).ok())
        .and_then(|value| value.as_stream().cloned());
    match metadata {
        Some(stream) => {
            let xml = String::from_utf8_lossy(&stream.data);
            part =
                extract_attribute(&xml, "pdfaid:part").and_then(|value| value.parse::<u8>().ok());
            conformance = extract_attribute(&xml, "pdfaid:conformance");
            if part.is_none() {
                violations.push("XMP'de pdfaid:part eksik".to_string());
            }
            if conformance.is_none() {
                violations.push("XMP'de pdfaid:conformance eksik".to_string());
            }
        }
        None => violations.push("katalogda /Metadata (XMP) eksik".to_string()),
    }

    let has_output_intent = catalog
        .get("OutputIntent")
        .and_then(PdfObject::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.as_dict()
                    .and_then(|dict| dict.get("DestOutputProfile"))
                    .is_some()
            })
        });
    if !has_output_intent {
        violations.push("katalogda /OutputIntent eksik".to_string());
    }

    if let Some(names) = catalog.get("Names").and_then(PdfObject::as_dict) {
        for forbidden in ["JavaScript", "EmbeddedFiles"] {
            if names.contains_key(forbidden) {
                violations.push(format!("yasaklı girdi: /{forbidden}"));
            }
        }
    }

    // Erişilebilir sürümler yapı ağacı gerektirir.
    let accessible = part.map(|value| matches!(value, 1..=3)).unwrap_or(false)
        && conformance.as_deref() == Some("A");
    if accessible {
        if !catalog.contains_key("StructTreeRoot") {
            violations.push("PDF/A-a için /StructTreeRoot eksik".to_string());
        }
        if !catalog_info_marked(document) {
            violations.push("PDF/A-a için /MarkInfo /Marked true eksik".to_string());
        }
    }

    // Sayfa düzeyi denetimler.
    let pages = document.pages().unwrap_or_default();
    for page in &pages {
        let Some(resources) = page.resources.as_ref() else {
            continue;
        };
        let resources = resolve_resources(document, resources);
        // Font gömme ve uzay denetimi.
        if let Some(fonts) = resources.get("Font").and_then(PdfObject::as_dict) {
            for (name, object) in fonts {
                let Ok(font) = resolve_object(document, object) else {
                    continue;
                };
                let Some(dict) = font.as_dict() else {
                    continue;
                };
                let subtype = dict
                    .get("Subtype")
                    .and_then(PdfObject::as_name)
                    .unwrap_or("");
                let base_font = dict
                    .get("BaseFont")
                    .and_then(PdfObject::as_name)
                    .unwrap_or("");
                let embedded = dict.contains_key("FontFile")
                    || dict.contains_key("FontFile2")
                    || dict.contains_key("FontFile3");
                if !embedded && !is_standard_font(base_font) && !subtype.is_empty() {
                    violations.push(format!("gömülü font eksik: {name} ({base_font})"));
                }
            }
        }
        // Şeffaflık yasağı (PDF/A-1).
        if part == Some(1) {
            if let Some(states) = resources.get("ExtGState").and_then(PdfObject::as_dict) {
                for (name, object) in states {
                    let Ok(state) = resolve_object(document, object) else {
                        continue;
                    };
                    let Some(dict) = state.as_dict() else {
                        continue;
                    };
                    let ca = dict.get("ca").and_then(PdfObject::as_real).unwrap_or(1.0);
                    let big_ca = dict.get("CA").and_then(PdfObject::as_real).unwrap_or(1.0);
                    if ca < 1.0 || big_ca < 1.0 {
                        violations.push(format!("şeffaflık yasak (PDF/A-1): {name}"));
                    }
                    if let Some(mode) = dict.get("BM").and_then(PdfObject::as_name) {
                        if mode != "Normal" {
                            violations.push(format!("blend modu yasak (PDF/A-1): {name} /{mode}"));
                        }
                    }
                }
            }
        }
        // Renk uzayı kısıtları (PDF/A-1).
        if part == Some(1) {
            if let Some(spaces) = resources.get("ColorSpace").and_then(PdfObject::as_dict) {
                for (name, object) in spaces {
                    let Ok(space) = resolve_object(document, object) else {
                        continue;
                    };
                    let kind = match space {
                        PdfObject::Name(name) => name.clone(),
                        PdfObject::Array(items) => items
                            .first()
                            .and_then(PdfObject::as_name)
                            .unwrap_or("")
                            .to_string(),
                        _ => String::new(),
                    };
                    match kind.as_str() {
                        "Separation" | "DeviceN" | "Pattern" => {
                            violations.push(format!("desteklenmeyen renk uzayı (PDF/A-1): {name}"));
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    // Sayfa düzeyi ek denetimler.
    let pages = document.pages().unwrap_or_default();
    for page in &pages {
        let Some(resources) = page.resources.as_ref() else {
            continue;
        };
        let resources = resolve_resources(document, resources);

        if part == Some(1) {
            if let Some(xobjects) = resources.get("XObject").and_then(PdfObject::as_dict) {
                for (name, object) in xobjects {
                    let Ok(xobject) = resolve_object(document, object) else {
                        continue;
                    };
                    let Some(dict) = xobject.as_dict() else {
                        continue;
                    };
                    let filter = dict
                        .get("Filter")
                        .and_then(PdfObject::as_name)
                        .unwrap_or("");
                    if filter == "JPXDecode" {
                        violations.push(format!("JPEG2000 yasak (PDF/A-1): {name}"));
                    }
                    if dict.get("SMask").is_some() {
                        violations.push(format!("soft mask yasak (PDF/A-1): {name}"));
                    }
                    if dict
                        .get("Group")
                        .and_then(PdfObject::as_dict)
                        .and_then(|group| group.get("S"))
                        .and_then(PdfObject::as_name)
                        == Some("Transparency")
                    {
                        violations.push(format!("şeffaflık grubu yasak (PDF/A-1): {name}"));
                    }
                }
            }
        }
    }

    // XMP şema denetimi.
    if let Some(stream) = catalog
        .get("Metadata")
        .cloned()
        .and_then(|value| document.resolve(&value).ok())
        .and_then(|value| value.as_stream().cloned())
    {
        let xml = String::from_utf8_lossy(&stream.data);
        if !xml.contains("x:xmpmeta") || !xml.contains("rdf:RDF") {
            violations.push("XMP metadata şeması geçersiz".to_string());
        }
    }

    Ok(PdfAReport {
        part,
        conformance,
        violations,
    })
}

/// Katalogdaki `/MarkInfo /Marked` değerini okur.
fn catalog_info_marked(document: &mut Document) -> bool {
    document
        .catalog()
        .ok()
        .and_then(|catalog| {
            catalog
                .get("MarkInfo")
                .cloned()
                .and_then(|value| document.resolve(&value).ok())
        })
        .and_then(|value| value.as_dict().cloned())
        .and_then(|dict| dict.get("Marked").cloned())
        .and_then(|value| value.as_bool().or_else(|| value.as_int().map(|v| v != 0)))
        .unwrap_or(false)
}

fn resolve_object(document: &mut Document, object: &PdfObject) -> Result<PdfObject> {
    document.resolve(object)
}

fn resolve_resources(
    document: &mut Document,
    resources: &PdfObject,
) -> std::collections::BTreeMap<String, PdfObject> {
    let resolved = document.resolve(resources).ok();
    let mut merged = std::collections::BTreeMap::new();
    if let Some(dict) = resolved.as_ref().and_then(PdfObject::as_dict) {
        // merge_dict mantığının sade hâli: iç içe sözlükleri birleştirir.
        for key in ["Font", "ExtGState", "ColorSpace"] {
            if let Some(sub) = dict.get(key).and_then(PdfObject::as_dict) {
                let mut target = merged
                    .get(key)
                    .and_then(PdfObject::as_dict)
                    .cloned()
                    .unwrap_or_default();
                target.extend(sub.clone());
                merged.insert(key.to_string(), PdfObject::Dictionary(target));
            }
        }
    }
    merged
}

fn is_standard_font(name: &str) -> bool {
    matches!(
        name,
        "Times-Roman"
            | "Times-Bold"
            | "Times-Italic"
            | "Times-BoldItalic"
            | "Helvetica"
            | "Helvetica-Bold"
            | "Helvetica-Oblique"
            | "Helvetica-BoldOblique"
            | "Courier"
            | "Courier-Bold"
            | "Courier-Oblique"
            | "Courier-BoldOblique"
            | "Symbol"
            | "ZapfDingbats"
    )
}

/// XMP metninden basit bir XML özniteliği çıkarır.
fn extract_attribute(xml: &str, name: &str) -> Option<String> {
    let marker = format!("{name}=\"");
    let start = xml.find(&marker)? + marker.len();
    let rest = &xml[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn srgb_profile() -> Vec<u8> {
        tintbox::profile::serialize::save_to_mem(&tintbox::profile::virtuals::build_srgb_profile())
            .unwrap()
    }

    #[test]
    fn creates_and_validates_pdf_a2b() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page([0.0, 0.0, 200.0, 200.0], None, Some(b"q Q".to_vec()))
            .unwrap();
        let options = PdfAOptions {
            title: "Uyumlu belge".into(),
            language: "tr".into(),
            output_profile: srgb_profile(),
            ..PdfAOptions::default()
        };
        configure(&mut builder, &options);
        let bytes = builder.finish().unwrap();

        let mut document = Document::load(bytes).unwrap();
        let report = validate(&mut document).unwrap();
        assert!(report.is_compliant(), "{:?}", report.violations);
        assert_eq!(report.part, Some(2));
        assert_eq!(report.conformance.as_deref(), Some("B"));
    }

    #[test]
    fn plain_pdf_is_not_pdf_a() {
        let mut builder = PdfDocumentBuilder::new();
        builder
            .add_page([0.0, 0.0, 100.0, 100.0], None, None)
            .unwrap();
        let bytes = builder.finish().unwrap();
        let mut document = Document::load(bytes).unwrap();
        let report = validate(&mut document).unwrap();
        assert!(!report.is_compliant());
        assert!(report.violations.iter().any(|v| v.contains("/Lang")));
        assert!(report.violations.iter().any(|v| v.contains("XMP")));
    }

    #[test]
    fn extracts_xml_attribute() {
        assert_eq!(
            extract_attribute("x pdfaid:part=\"3\" y", "pdfaid:part").as_deref(),
            Some("3")
        );
        assert_eq!(extract_attribute("x", "pdfaid:part"), None);
    }
}
