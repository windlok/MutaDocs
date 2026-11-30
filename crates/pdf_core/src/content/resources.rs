//! Sayfa kaynak sözlüğü (`/Resources`) ayrıştırma.
//!
//! Sayfanın kullanabileceği fontlar, XObject'ler, renk uzayları, grafik
//! durumları ve desenler tek bir sözlükte toplanır. Bu modül sözlüğü
//! kolay erişilebilir alt haritalara ayırır ve kalıtım (inheritance) için
//! birleştirme (merge) imkânı sunar.

use std::collections::BTreeMap;

use crate::object::PdfObject;

/// Sayfa kaynak sözlüğünün ayrıştırılmış hâli.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Resources {
    /// `/Font` — kaynak adından font nesnesine.
    pub fonts: BTreeMap<String, PdfObject>,

    /// `/XObject` — kaynak adından XObject nesnesine.
    pub xobjects: BTreeMap<String, PdfObject>,

    /// `/ColorSpace` — kaynak adından renk uzayı nesnesine.
    pub color_spaces: BTreeMap<String, PdfObject>,

    /// `/ExtGState` — kaynak adından genişletilmiş grafik durumuna.
    pub graphics_states: BTreeMap<String, PdfObject>,

    /// `/Pattern` — kaynak adından desene (çözülmemiş ham nesne).
    ///
    /// Desenlerin çözülmesi belge düzeyinde yapılır (içerik akışı ve iç
    /// kaynaklar çözülmesi gerekir); sonuç `patterns` haritasına yazılır.
    pub raw_patterns: BTreeMap<String, PdfObject>,

    /// `/Pattern` — çözülmüş desenler (döşeme/gölgeleme).
    pub patterns: BTreeMap<String, crate::content::pattern::PatternResource>,

    /// `/Shading` — kaynak adından gölgelemeye.
    pub shadings: BTreeMap<String, PdfObject>,

    /// `/Properties` — MCP özelliklerine.
    pub properties: BTreeMap<String, PdfObject>,
}

impl Resources {
    /// Sözlükten kaynaklar oluşturur; `dict` `None` ise boş kaynaklar döner.
    pub fn from_dict(dict: Option<&BTreeMap<String, PdfObject>>) -> Self {
        let mut resources = Self::default();
        if let Some(dict) = dict {
            resources.merge_dict(dict);
        }
        resources
    }

    /// Verilen sözlüğün alt sözlüklerini mevcut kaynaklara ekler.
    pub fn merge_dict(&mut self, dict: &BTreeMap<String, PdfObject>) {
        self.merge_named(dict, "Font");
        self.merge_named(dict, "XObject");
        self.merge_named(dict, "ColorSpace");
        self.merge_named(dict, "ExtGState");
        self.merge_named(dict, "Pattern");
        self.merge_named(dict, "Shading");
        self.merge_named(dict, "Properties");
    }

    /// Kaynak sözlüğündeki dolaylı referansları çözer.
    ///
    /// PDF'te kaynaklar (`/Font`, `/XObject`, `/Shading` ...) çoğunlukla
    /// dolaylı nesnelere başvurur. Yorumlayıcı bu referansları doğrudan
    /// çözemediği için, belge düzeyinde bir kez çözülür.
    ///
    /// `/Properties` **çözülmez**: işaretli içerik özellik listeleri, görünür
    /// isteğe bağlı içerik gruplarıyla nesne numarası üzerinden eşleştirilir.
    ///
    /// `resolve` başarısız olursa ilgili kaynak atlanır (çizim devam eder).
    pub fn resolve_references(&mut self, resolve: &mut dyn FnMut(&PdfObject) -> Option<PdfObject>) {
        for map in [
            &mut self.fonts,
            &mut self.xobjects,
            &mut self.color_spaces,
            &mut self.graphics_states,
            &mut self.raw_patterns,
            &mut self.shadings,
        ] {
            for value in map.values_mut() {
                if matches!(value, PdfObject::Reference(_, _)) {
                    if let Some(resolved) = resolve(value) {
                        *value = resolved;
                    }
                }
            }
        }
    }

    fn merge_named(&mut self, dict: &BTreeMap<String, PdfObject>, key: &str) {
        let Some(named) = dict.get(key).and_then(|value| value.as_dict()) else {
            return;
        };
        let target = match key {
            "Font" => &mut self.fonts,
            "XObject" => &mut self.xobjects,
            "ColorSpace" => &mut self.color_spaces,
            "ExtGState" => &mut self.graphics_states,
            "Pattern" => &mut self.raw_patterns,
            "Shading" => &mut self.shadings,
            "Properties" => &mut self.properties,
            _ => return,
        };
        target.extend(named.clone());
    }

    /// Başka bir kaynak setini bu setin üzerine ekler; bu set önceliklidir.
    pub fn merge(&mut self, other: &Resources) {
        for (name, value) in &other.fonts {
            self.fonts
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        for (name, value) in &other.xobjects {
            self.xobjects
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        for (name, value) in &other.color_spaces {
            self.color_spaces
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        for (name, value) in &other.graphics_states {
            self.graphics_states
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        for (name, value) in &other.raw_patterns {
            self.raw_patterns
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        for (name, value) in &other.patterns {
            self.patterns
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        for (name, value) in &other.shadings {
            self.shadings
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
        for (name, value) in &other.properties {
            self.properties
                .entry(name.clone())
                .or_insert_with(|| value.clone());
        }
    }

    /// Adla font'a erişim.
    pub fn font(&self, name: &str) -> Option<&PdfObject> {
        self.fonts.get(name)
    }

    /// Adla XObject'e erişim.
    pub fn xobject(&self, name: &str) -> Option<&PdfObject> {
        self.xobjects.get(name)
    }

    /// Adla genişletilmiş grafik durumuna erişim.
    pub fn graphics_state(&self, name: &str) -> Option<&PdfObject> {
        self.graphics_states.get(name)
    }

    /// Adla renk uzayına erişim.
    pub fn color_space(&self, name: &str) -> Option<&PdfObject> {
        self.color_spaces.get(name)
    }

    /// Hiçbir kaynak içeriyor mu?
    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
            && self.xobjects.is_empty()
            && self.color_spaces.is_empty()
            && self.graphics_states.is_empty()
            && self.patterns.is_empty()
            && self.shadings.is_empty()
            && self.properties.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named_map(entries: &[(&str, &str)]) -> BTreeMap<String, PdfObject> {
        entries
            .iter()
            .map(|(name, type_name)| (name.to_string(), PdfObject::Name(type_name.to_string())))
            .collect()
    }

    #[test]
    fn parses_named_resource_dicts() {
        let dict = BTreeMap::from([
            (
                "Font".to_string(),
                PdfObject::Dictionary(named_map(&[("F1", "Type1"), ("F2", "TrueType")])),
            ),
            (
                "XObject".to_string(),
                PdfObject::Dictionary(named_map(&[("Im1", "XObject")])),
            ),
        ]);
        let resources = Resources::from_dict(Some(&dict));
        assert_eq!(resources.fonts.len(), 2);
        assert_eq!(
            resources.font("F1").and_then(|v| v.as_name()),
            Some("Type1")
        );
        assert_eq!(
            resources.xobject("Im1").and_then(|v| v.as_name()),
            Some("XObject")
        );
    }

    #[test]
    fn merge_prefers_existing_names() {
        let base = BTreeMap::from([(
            "Font".to_string(),
            PdfObject::Dictionary(named_map(&[("F1", "Type1")])),
        )]);
        let mut resources = Resources::from_dict(Some(&base));
        let extra = BTreeMap::from([(
            "Font".to_string(),
            PdfObject::Dictionary(named_map(&[("F1", "TrueType"), ("F2", "Type0")])),
        )]);
        let extra = Resources::from_dict(Some(&extra));
        resources.merge(&extra);
        assert_eq!(resources.fonts.len(), 2);
        assert_eq!(
            resources.font("F1").and_then(|v| v.as_name()),
            Some("Type1")
        );
        assert_eq!(
            resources.font("F2").and_then(|v| v.as_name()),
            Some("Type0")
        );
    }

    #[test]
    fn empty_resources_is_empty() {
        assert!(Resources::default().is_empty());
        assert!(Resources::from_dict(None).is_empty());
    }
}
