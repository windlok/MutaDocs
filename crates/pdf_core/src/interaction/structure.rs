//! Etiketli PDF yapı ağacı (ISO 32000-1, 14.7).
//!
//! Etiketli (tagged) PDF'lerde belge, `/StructTreeRoot` altında bir ağaç
//! olarak tanımlanır. Ağacın her düğümü bir **yapı elemanıdır** (structure
//! element) ve bir `MCID` (marked content identifier) ile içerik akışındaki
//! işaretli içerik bölümlerine bağlanır.
//!
//! Bu modül:
//!
//! - Yapı ağacını dolaşır ve düğümleri düz bir listeye çevirir.
//! - `/RoleMap` ile standart dışı rollerin eşlenmesini uygular.
//! - Her düğüm için `MCID` listesini ve alt düğüm sayısını bildirir.
//!
//! Etiket **üretimi** `writer::PdfDocumentBuilder` içindedir
//! (`enable_tagging`, `add_structure_element`, `set_language`,
//! `set_document_title`); bu modül mevcut etiketlemeyi okur.

use std::collections::BTreeMap;

use crate::object::PdfObject;

/// Yapı ağacındaki bir düğüm.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StructureElement {
    /// Nesne numarası (0 ise doğrudan gömülü düğüm).
    pub object_number: u32,
    /// Yapı türü (`/S`), örn. `P`, `H1`, `Figure`.
    pub structure_type: Option<String>,
    /// `/RoleMap` sonrası normalize edilmiş rol.
    pub role: Option<String>,
    /// Başlık metni (`/T`).
    pub title: Option<String>,
    /// Alternatif metin (`/Alt`).
    pub alternative_text: Option<String>,
    /// Gerçek metin (`/ActualText`).
    pub actual_text: Option<String>,
    /// Genişletilmiş metin (`/E`).
    pub expanded_text: Option<String>,
    /// Bu düğüme bağlı işaretli içerik kimlikleri (`/MCID`).
    pub marked_content_ids: Vec<u32>,
    /// Alt düğüm sayısı.
    pub child_count: usize,
    /// Alt düğüm nesne numaraları.
    pub children: Vec<u32>,
}

/// Dolaşılmış yapı ağacı.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StructureTree {
    /// Kök düğüm nesne numarası.
    pub root: Option<u32>,
    /// Düğümler (dolaşım sırasıyla).
    pub elements: Vec<StructureElement>,
    /// `/ParentTree` mevcut mu?
    pub has_parent_tree: bool,
    /// `/MarkInfo /Marked` değeri.
    pub marked: bool,
}

impl StructureTree {
    /// Belge verisinden yapı ağacını okur.
    ///
    /// `resolve`, bir nesne referansını çözen geri çağırmadır; çözülemeyen
    /// referanslar atlanır.
    pub fn from_catalog(
        catalog: &BTreeMap<String, PdfObject>,
        resolve: &mut dyn FnMut(&PdfObject) -> Option<PdfObject>,
    ) -> StructureTree {
        let mut tree = StructureTree {
            marked: catalog
                .get("MarkInfo")
                .and_then(PdfObject::as_dict)
                .and_then(|info| info.get("Marked"))
                .and_then(PdfObject::as_bool)
                .unwrap_or(false),
            ..StructureTree::default()
        };

        // `/RoleMap`: standart dışı rollerin eşlenmesi.
        let mut role_map: BTreeMap<String, String> = BTreeMap::new();
        if let Some(map) = catalog.get("RoleMap").and_then(PdfObject::as_dict) {
            for (key, value) in map {
                if let Some(name) = value.as_name() {
                    role_map.insert(key.clone(), name.to_string());
                }
            }
        }

        let Some(root) = catalog.get("StructTreeRoot").cloned() else {
            return tree;
        };
        let root_number = match &root {
            PdfObject::Reference(number, _) => Some(*number),
            _ => None,
        };
        tree.root = root_number;

        // Ağacı genişlik öncelikli dolaş (kök, sonra çocuklar).
        let mut visited: std::collections::HashSet<u32> = std::collections::HashSet::new();
        let mut queue: std::collections::VecDeque<(u32, PdfObject)> =
            std::collections::VecDeque::new();
        let root_object = match &root {
            PdfObject::Reference(_, _) => resolve(&root).unwrap_or_else(|| root.clone()),
            other => other.clone(),
        };
        // `/ParentTree` dolaylı kök nesnesinin içinde olabilir; çözülmüş
        // sözlüğe bakılmalıdır.
        tree.has_parent_tree = root_object
            .as_dict()
            .map(|dict| dict.contains_key("ParentTree"))
            .unwrap_or(false);
        queue.push_back((root_number.unwrap_or(0), root_object));
        while let Some((number, object)) = queue.pop_front() {
            if number != 0 && !visited.insert(number) {
                // Döngüsel yapı.
                continue;
            }
            let Some(dict) = object.as_dict() else {
                continue;
            };
            let element = parse_element(number, dict, &role_map);
            let children = element.children.clone();
            tree.elements.push(element);
            for child in children {
                let resolved = resolve(&PdfObject::Reference(child, 0));
                if let Some(resolved) = resolved {
                    queue.push_back((child, resolved));
                }
            }
        }
        tree
    }

    /// Belirli bir `MCID` ile eşleşen yapı elemanını bulur.
    pub fn element_for_mcid(&self, mcid: u32) -> Option<&StructureElement> {
        self.elements
            .iter()
            .find(|element| element.marked_content_ids.contains(&mcid))
    }
}

/// Bir yapı elemanı sözlüğünü okur.
fn parse_element(
    object_number: u32,
    dict: &BTreeMap<String, PdfObject>,
    role_map: &BTreeMap<String, String>,
) -> StructureElement {
    let structure_type = dict.get("S").and_then(PdfObject::as_name).map(String::from);
    // `/RoleMap` ile standart dışı roller eşlenir.
    let role = structure_type
        .as_ref()
        .map(|name| role_map.get(name).cloned().unwrap_or_else(|| name.clone()));
    // `/K` tamsayı ise işaretli içerik kimliğidir (ISO 32000-1, 14.7.4.2);
    // bazı üreticiler `/MCID` anahtarını kullanır.
    let mut marked_content_ids = dict
        .get("MCID")
        .and_then(PdfObject::as_int)
        .or_else(|| dict.get("K").and_then(PdfObject::as_int))
        .map(|value| vec![value.max(0) as u32])
        .unwrap_or_default();
    let children = match dict.get("K") {
        Some(PdfObject::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                PdfObject::Reference(number, _) => Some(*number),
                // Satır içi `<</MCID n>>` işaretli içerik düğümleri.
                PdfObject::Dictionary(kid) => {
                    if let Some(mcid) = kid.get("MCID").and_then(PdfObject::as_int) {
                        marked_content_ids.push(mcid.max(0) as u32);
                    }
                    None
                }
                _ => None,
            })
            .collect(),
        Some(PdfObject::Reference(number, _)) => vec![*number],
        _ => Vec::new(),
    };
    StructureElement {
        object_number,
        structure_type,
        role,
        title: dict
            .get("T")
            .and_then(PdfObject::as_string_bytes)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned()),
        alternative_text: dict
            .get("Alt")
            .and_then(PdfObject::as_string_bytes)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned()),
        actual_text: dict
            .get("ActualText")
            .and_then(PdfObject::as_string_bytes)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned()),
        expanded_text: dict
            .get("E")
            .and_then(PdfObject::as_string_bytes)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned()),
        marked_content_ids,
        child_count: children.len(),
        children,
    }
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

    /// Yapı ağacı dolaşılmalı ve roller `/RoleMap` ile eşlenmelidir.
    #[test]
    fn structure_tree_is_walked() {
        let catalog = dict(&[
            ("StructTreeRoot", PdfObject::Reference(10, 0)),
            (
                "MarkInfo",
                PdfObject::Dictionary(dict(&[("Marked", PdfObject::Boolean(true))])),
            ),
            (
                "RoleMap",
                PdfObject::Dictionary(dict(&[("H1", PdfObject::Name("H1".into()))])),
            ),
        ]);

        // Kök: 10 -> çocuk 11 (P) -> çocuk 12 (Figure).
        let objects: BTreeMap<u32, PdfObject> = [
            (
                10,
                PdfObject::Dictionary(dict(&[
                    ("Type", PdfObject::Name("StructTreeRoot".into())),
                    ("K", PdfObject::Array(vec![PdfObject::Reference(11, 0)])),
                ])),
            ),
            (
                11,
                PdfObject::Dictionary(dict(&[
                    ("Type", PdfObject::Name("StructElem".into())),
                    ("S", PdfObject::Name("P".into())),
                    ("P", PdfObject::Reference(10, 0)),
                    ("K", PdfObject::Array(vec![PdfObject::Reference(12, 0)])),
                ])),
            ),
            (
                12,
                PdfObject::Dictionary(dict(&[
                    ("Type", PdfObject::Name("StructElem".into())),
                    ("S", PdfObject::Name("Figure".into())),
                    ("P", PdfObject::Reference(11, 0)),
                    ("MCID", PdfObject::Integer(3)),
                    ("Alt", PdfObject::String(b"Bir resim".to_vec())),
                ])),
            ),
        ]
        .into_iter()
        .collect();

        let mut resolve = |object: &PdfObject| match object {
            PdfObject::Reference(number, _) => objects.get(number).cloned(),
            other => Some(other.clone()),
        };
        let tree = StructureTree::from_catalog(&catalog, &mut resolve);

        assert!(tree.marked);
        assert_eq!(tree.root, Some(10));
        assert_eq!(tree.elements.len(), 3);
        // Kök en önce gelmeli.
        assert_eq!(tree.elements[0].object_number, 10);
        // MCID eşleşmesi.
        let figure = tree.element_for_mcid(3).expect("MCID 3 bulunmali");
        assert_eq!(figure.role.as_deref(), Some("Figure"));
        assert_eq!(figure.alternative_text.as_deref(), Some("Bir resim"));
    }

    /// Döngüsel yapı sonsuza kadar dolaşılmamalı.
    #[test]
    fn cyclic_structure_tree_terminates() {
        let catalog = dict(&[("StructTreeRoot", PdfObject::Reference(10, 0))]);
        let objects: BTreeMap<u32, PdfObject> = [
            (
                10,
                PdfObject::Dictionary(dict(&[(
                    "K",
                    PdfObject::Array(vec![PdfObject::Reference(11, 0)]),
                )])),
            ),
            (
                11,
                PdfObject::Dictionary(dict(&[(
                    "K",
                    PdfObject::Array(vec![PdfObject::Reference(10, 0)]),
                )])),
            ),
        ]
        .into_iter()
        .collect();

        let mut resolve = |object: &PdfObject| match object {
            PdfObject::Reference(number, _) => objects.get(number).cloned(),
            other => Some(other.clone()),
        };
        let tree = StructureTree::from_catalog(&catalog, &mut resolve);
        assert!(tree.elements.len() <= 4);
    }
}
