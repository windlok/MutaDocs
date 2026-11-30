//! Katalog seviyesi belge özellikleri (ISO 32000-1, Bölüm 7.7.2).
//!
//! PDF kataloğu, belge düzeyi yapıyı tanımlar:
//!
//! - `/Outlines` — kitap işaretleri (Bölüm 12.3.3)
//! - `/Names` — ad ağaçları: dest destinations, JavaScript, embedded files (Bölüm 7.9.6)
//! - `/AcroForm` — etkileşimli form alanları (Bölüm 12.7.3.2)
//! - `/Metadata` — XMP metadata akışı (Bölüm 14.3)
//! - `/MarkInfo`, `/StructTreeRoot` — etiketlenmiş PDF (Bölüm 14.7–14.9)
//! - `/OCProperties` — isteğe bağlı içerik katmanları (Bölüm 8.11)
//! - `/PageMode`, `/PageLayout`, `/ViewerPreferences` — görüntüleyici tercihleri (Bölüm 12.3.2, 12.7.3.3)

use std::collections::BTreeMap;

use crate::error::Result;
use crate::object::PdfObject;

/// Kitap işareti (outline) düğümü.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    /// Başlık metni (`/Title`).
    pub title: String,
    /// Alt öğeler (ağaç yapısı).
    pub children: Vec<OutlineItem>,
    /// Hedef sayfa numarası (varsa).
    pub target_page: Option<u32>,
}

/// Etkileşimli form alanı (AcroForm field).
#[derive(Debug, Clone, PartialEq)]
pub struct FormField {
    /// Alanın nesne numarası.
    pub object_number: u32,
    /// Alan türü (`/FT`): Tx, Btn, Ch, Sig.
    pub field_type: String,
    /// Alan adı (`/T`).
    pub name: Option<String>,
    /// Değer (`/V`).
    pub value: Option<String>,
    /// Alternatif değer (`/DV`).
    pub default_value: Option<String>,
    /// Bayraklar (`/Ff`).
    pub flags: u32,
    /// İmza alanı mı (`/FT /Sig`)?
    pub is_signature: bool,
    /// Widget'ın ekran dikdörtgeni (`/Rect`), biliniyorsa.
    pub rect: Option<[f64; 4]>,
}

/// Katalog seviyesi belge özelliklerinin toplamı.
#[derive(Debug, Clone, Default)]
pub struct CatalogInfo {
    /// Kitap işaretleri.
    pub outlines: Vec<OutlineItem>,
    /// Form alanları.
    pub form_fields: Vec<FormField>,
    /// AcroForm `/SigFlags` (imza alanı içerir mi?).
    pub acroform_sig_flags: u32,
    /// XMP metadata ham baytları.
    pub metadata: Option<Vec<u8>>,
    /// `/MarkInfo /Marked` (etiketlenmiş PDF mi?).
    pub is_marked: bool,
    /// Belge dili (`/Lang`).
    pub language: Option<String>,
    /// `/StructTreeRoot` mevcut mu?
    pub has_struct_tree_root: bool,
    /// `/OCProperties` mevcut mu?
    pub has_optional_content: bool,
    /// `/OpenAction` mevcut mu?
    pub has_open_action: bool,
    /// `/PageMode`.
    pub page_mode: Option<String>,
    /// `/PageLayout`.
    pub page_layout: Option<String>,
    /// `/Names` ağacı mevcut mu?
    pub has_names: bool,
    /// `/Outlines` mevcut mu?
    pub has_outlines: bool,
    /// Etiketli PDF mi (`/MarkInfo /Marked`)?
    pub is_marked_pdf: bool,
}

impl CatalogInfo {
    /// Katalog sözlüğünden belge özelliklerini çıkarır.
    pub fn from_catalog(catalog: &BTreeMap<String, PdfObject>) -> Self {
        Self {
            outlines: Vec::new(),
            form_fields: Vec::new(),
            acroform_sig_flags: 0,
            metadata: None,
            is_marked: false,
            has_struct_tree_root: catalog.contains_key("StructTreeRoot"),
            has_optional_content: catalog.contains_key("OCProperties"),
            has_open_action: catalog.contains_key("OpenAction"),
            page_mode: catalog
                .get("PageMode")
                .and_then(PdfObject::as_name)
                .map(String::from),
            page_layout: catalog
                .get("PageLayout")
                .and_then(PdfObject::as_name)
                .map(String::from),
            has_names: catalog.contains_key("Names"),
            has_outlines: catalog.contains_key("Outlines"),
            is_marked_pdf: catalog
                .get("MarkInfo")
                .and_then(PdfObject::as_dict)
                .and_then(|info| info.get("Marked"))
                .and_then(PdfObject::as_bool)
                .unwrap_or(false),
            language: catalog.get("Lang").and_then(|v| match v {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                PdfObject::Name(name) => Some(name.clone()),
                _ => None,
            }),
        }
    }
}

/// Ad ağacı (name tree) düğümü.
#[derive(Debug, Clone, PartialEq)]
pub struct NameTreeEntry {
    /// Ad.
    pub name: String,
    /// Değer nesnesi.
    pub value: PdfObject,
}

/// Name tree dizisini düz listeye çevirir.
///
/// Name tree ya bir dizi (`/Names [key value ...]`) ya da iç içe `/Kids`
/// düğümlerinden oluşur. Her iki biçim de desteklenir.
pub fn flatten_name_tree(node: &BTreeMap<String, PdfObject>, depth: usize) -> Vec<NameTreeEntry> {
    const MAX_DEPTH: usize = 32;
    if depth > MAX_DEPTH {
        return Vec::new();
    }
    let mut out = Vec::new();

    if let Some(PdfObject::Array(items)) = node.get("Names") {
        let mut i = 0;
        while i + 1 < items.len() {
            // Name tree anahtarları dizedir (ör. `(a)`).
            let name = match &items[i] {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                PdfObject::Name(name) => Some(name.to_string()),
                _ => None,
            };
            if let (Some(name), Some(value)) = (name, items.get(i + 1)) {
                out.push(NameTreeEntry {
                    name,
                    value: value.clone(),
                });
            }
            i += 2;
        }
    }

    if let Some(PdfObject::Array(kids)) = node.get("Kids") {
        for kid in kids {
            if let Some(kid_dict) = kid.as_dict() {
                out.extend(flatten_name_tree(kid_dict, depth + 1));
            }
        }
    }

    out
}

/// Bir nesne referansını çözümleyen geri çağırma imzası.
pub type Resolver<'a> = dyn FnMut(&PdfObject) -> Result<Option<BTreeMap<String, PdfObject>>> + 'a;

/// Outline ağacını düz listeden oluşturur (`/First` ve `/Next` ile gezilerek).
pub fn flatten_outlines(
    first: &PdfObject,
    resolve: &mut Resolver<'_>,
    depth: usize,
) -> Result<Vec<OutlineItem>> {
    const MAX_DEPTH: usize = 32;
    if depth > MAX_DEPTH {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut current = first.clone();
    let mut guard = 0usize;

    loop {
        guard += 1;
        if guard > 10_000 {
            break;
        }
        let Some(dict) = resolve(&current)? else {
            break;
        };

        let title = dict
            .get("Title")
            .and_then(|v| match v {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                _ => None,
            })
            .unwrap_or_default();

        let mut children = Vec::new();
        if let Some(first_child) = dict.get("First") {
            children = flatten_outlines(first_child, resolve, depth + 1)?;
        }

        out.push(OutlineItem {
            title,
            children,
            target_page: None,
        });

        match dict.get("Next") {
            Some(next) => current = next.clone(),
            None => break,
        }
    }

    Ok(out)
}

/// Form alanı tipini `/FT` değerinden okur.
pub fn field_type_of(dict: &BTreeMap<String, PdfObject>) -> String {
    dict.get("FT")
        .and_then(PdfObject::as_name)
        .unwrap_or("Tx")
        .to_string()
}

/// Alan adını (`/T`) okur; üst alanlardan birleştirilmiş olabilir.
pub fn field_name_of(dict: &BTreeMap<String, PdfObject>) -> Option<String> {
    dict.get("T").and_then(|v| match v {
        PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    })
}

/// Alan değerini (`/V`) metne çevirir.
pub fn field_value_of(dict: &BTreeMap<String, PdfObject>) -> Option<String> {
    dict.get("V").and_then(|v| match v {
        PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        PdfObject::Name(name) => Some(name.to_string()),
        PdfObject::Boolean(b) => Some(b.to_string()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(entries: &[(&str, PdfObject)]) -> BTreeMap<String, PdfObject> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn flattens_flat_name_tree() {
        let node = dict(&[(
            "Names",
            PdfObject::Array(vec![
                PdfObject::String(b"a".to_vec()),
                PdfObject::Integer(1),
                PdfObject::String(b"b".to_vec()),
                PdfObject::Integer(2),
            ]),
        )]);
        let entries = flatten_name_tree(&node, 0);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "a");
        assert_eq!(entries[1].name, "b");
    }

    #[test]
    fn flattens_nested_name_tree() {
        let kid = dict(&[(
            "Names",
            PdfObject::Array(vec![
                PdfObject::String(b"x".to_vec()),
                PdfObject::Integer(9),
            ]),
        )]);
        let node = dict(&[("Kids", PdfObject::Array(vec![PdfObject::Dictionary(kid)]))]);
        let entries = flatten_name_tree(&node, 0);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "x");
    }

    #[test]
    fn reads_field_properties() {
        let field = dict(&[
            ("FT", PdfObject::Name("Tx".into())),
            ("T", PdfObject::String(b"name".to_vec())),
            ("V", PdfObject::String("değer".as_bytes().to_vec())),
            ("Ff", PdfObject::Integer(2)),
        ]);
        assert_eq!(field_type_of(&field), "Tx");
        assert_eq!(field_name_of(&field).as_deref(), Some("name"));
        assert_eq!(field_value_of(&field).as_deref(), Some("değer"));
    }

    #[test]
    fn catalog_info_detects_features() {
        let catalog = dict(&[
            ("StructTreeRoot", PdfObject::Integer(1)),
            ("OCProperties", PdfObject::Integer(2)),
            ("PageMode", PdfObject::Name("UseOutlines".into())),
        ]);
        let info = CatalogInfo::from_catalog(&catalog);
        assert!(info.has_struct_tree_root);
        assert!(info.has_optional_content);
        assert_eq!(info.page_mode.as_deref(), Some("UseOutlines"));
        assert!(!info.has_names);
    }
}
