//! Type 3 font desteği (ISO 32000-1, 9.6.5).
//!
//! Type 3 fontlarda glifler, font sözlüğündeki `/CharProcs` alt sözlüğünde
//! bulunan **içerik akışları** ile tanımlanır. Her glif, fontun kendi
//! kaynakları (`/Resources`) kullanılarak çizilir ve `/FontMatrix` dönüşümü
//! glif uzayından metin uzayına uygulanır.
//!
//! Genişlikler `/Widths` dizisinden alınır ve `/FontMatrix` ile ölçeklenir.

use std::collections::BTreeMap;

use crate::content::matrix::Matrix;
use crate::content::path::PathSegment;
use crate::content::resources::Resources;
use crate::object::PdfObject;

/// Type 3 font.
#[derive(Debug, Clone, Default)]
pub struct Type3Font {
    /// Glif uzayından metin uzayına dönüşüm (`/FontMatrix`).
    pub font_matrix: Matrix,

    /// Glif adı → glif içerik akışı (çözülmüş baytlar).
    pub char_procs: BTreeMap<String, Vec<u8>>,

    /// Karakter kodu → genişlik (glif uzayında, 1/1000 em).
    pub widths: BTreeMap<u32, f64>,

    /// Karakter kodu → glif adı (`/Encoding /Differences`).
    pub encoding: BTreeMap<u32, String>,

    /// Fontun kendi kaynakları (glif akışları için).
    pub resources: Resources,
}

impl Type3Font {
    /// Karakter kodunun genişliğini (metin uzayında) döndürür.
    pub fn char_width(&self, code: u32) -> Option<f64> {
        let width = self.widths.get(&code).copied()?;
        // Genişlik, glif uzayındadır; `/FontMatrix` ile metin uzayına ölçeklenir.
        let scaled = self.font_matrix.transform_vector(width / 1000.0, 0.0);
        Some(scaled.0 * 1000.0)
    }

    /// Karakterin glif konturunu (metin uzayında) döndürür.
    pub fn glyph_path(&self, code: u32) -> Option<Vec<Vec<PathSegment>>> {
        let name = self.encoding.get(&code)?;
        let content = self.char_procs.get(name)?;
        let display = self.render_glyph(content)?;
        Some(display)
    }

    /// Glif içeriğini yorumlar ve yollarını toplar.
    fn render_glyph(&self, content: &[u8]) -> Option<Vec<Vec<PathSegment>>> {
        use crate::content::interpreter::{ContentInterpreter, DisplayItem};

        let mut interpreter = ContentInterpreter::new(self.resources.clone());
        // Glifler `/FontMatrix` ile metin uzayına çizilir.
        interpreter = interpreter.with_ctm(self.font_matrix);
        let display = interpreter.interpret(content).ok()?;

        let mut contours: Vec<Vec<PathSegment>> = Vec::new();
        for item in &display.items {
            let path = match item {
                DisplayItem::FillPath { path, .. } => path,
                DisplayItem::StrokePath { path, .. } => path,
                _ => continue,
            };
            if !path.is_empty() {
                contours.push(path.segments().to_vec());
            }
        }
        if contours.is_empty() {
            None
        } else {
            Some(contours)
        }
    }

    /// Font sözlüğünden Type 3 bilgilerini okur.
    ///
    /// `char_procs` önceden çözülmüş glif akışlarıdır (belge düzeyinde
    /// çözülür), çünkü akışların çözülmesi belge erişimi gerektirir.
    pub fn from_dict(
        dict: &BTreeMap<String, PdfObject>,
        char_procs: BTreeMap<String, Vec<u8>>,
        resources: Resources,
    ) -> Self {
        let font_matrix = dict
            .get("FontMatrix")
            .and_then(PdfObject::as_array)
            .map(|items| {
                let mut values = [0.0f64; 6];
                for (index, slot) in values.iter_mut().enumerate() {
                    *slot = items.get(index).and_then(PdfObject::as_real).unwrap_or(0.0);
                }
                Matrix::new(
                    values[0], values[1], values[2], values[3], values[4], values[5],
                )
            })
            .unwrap_or(Matrix::new(0.001, 0.0, 0.0, 0.001, 0.0, 0.0));

        let first_char = dict
            .get("FirstChar")
            .and_then(PdfObject::as_int)
            .unwrap_or(0) as u32;
        let widths = dict
            .get("Widths")
            .and_then(PdfObject::as_array)
            .map(|items| {
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| (first_char + index as u32, item.as_real().unwrap_or(0.0)))
                    .collect::<BTreeMap<u32, f64>>()
            })
            .unwrap_or_default();

        let encoding = parse_encoding(dict.get("Encoding"));

        Self {
            font_matrix,
            char_procs,
            widths,
            encoding,
            resources,
        }
    }
}

/// `/Encoding` sözlüğünden karakter kodu → glif adı eşlemesini okur.
///
/// Yalnızca `/Differences` dizisi desteklenir; temel kodlama (StandardEncoding)
/// kullanılmadığında kod → glif adı eşleşmesi bulunamaz ve glif çizilmez.
fn parse_encoding(encoding: Option<&PdfObject>) -> BTreeMap<u32, String> {
    let mut out = BTreeMap::new();
    let Some(PdfObject::Dictionary(dict)) = encoding else {
        return out;
    };
    let Some(differences) = dict.get("Differences").and_then(PdfObject::as_array) else {
        return out;
    };
    let mut code: u32 = 0;
    for item in differences {
        match item {
            PdfObject::Integer(value) => code = (*value).max(0) as u32,
            PdfObject::Name(name) => {
                out.insert(code, name.clone());
                code += 1;
            }
            _ => {}
        }
    }
    out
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
    fn parses_font_matrix_and_widths() {
        let font = Type3Font::from_dict(
            &dict(&[
                (
                    "FontMatrix",
                    PdfObject::Array(vec![
                        PdfObject::Real(0.01),
                        PdfObject::Real(0.0),
                        PdfObject::Real(0.0),
                        PdfObject::Real(0.01),
                        PdfObject::Real(0.0),
                        PdfObject::Real(0.0),
                    ]),
                ),
                ("FirstChar", PdfObject::Integer(65)),
                (
                    "Widths",
                    PdfObject::Array(vec![PdfObject::Real(500.0), PdfObject::Real(600.0)]),
                ),
            ]),
            BTreeMap::new(),
            Resources::default(),
        );
        // Genişlik glif uzayında 500/1000 em; `/FontMatrix` 0.01 ölçekler.
        assert!((font.char_width(65).unwrap() - 5.0).abs() < 1e-6);
        assert!((font.char_width(66).unwrap() - 6.0).abs() < 1e-6);
        assert!(font.char_width(67).is_none());
    }

    #[test]
    fn parses_encoding_differences() {
        let font = Type3Font::from_dict(
            &dict(&[(
                "Encoding",
                PdfObject::Dictionary(dict(&[(
                    "Differences",
                    PdfObject::Array(vec![
                        PdfObject::Integer(65),
                        PdfObject::Name("square".into()),
                        PdfObject::Integer(66),
                        PdfObject::Name("triangle".into()),
                    ]),
                )])),
            )]),
            BTreeMap::new(),
            Resources::default(),
        );
        assert_eq!(font.encoding.get(&65).map(String::as_str), Some("square"));
        assert_eq!(font.encoding.get(&66).map(String::as_str), Some("triangle"));
    }

    /// Glif içeriği yorumlanıp kontur üretmeli.
    #[test]
    fn glyph_content_is_interpreted() {
        let mut procs = BTreeMap::new();
        procs.insert("square".to_string(), b"10 10 80 80 re f".to_vec());
        let font = Type3Font::from_dict(
            &dict(&[
                (
                    "FontMatrix",
                    PdfObject::Array(vec![
                        PdfObject::Real(0.01),
                        PdfObject::Real(0.0),
                        PdfObject::Real(0.0),
                        PdfObject::Real(0.01),
                        PdfObject::Real(0.0),
                        PdfObject::Real(0.0),
                    ]),
                ),
                (
                    "Encoding",
                    PdfObject::Dictionary(dict(&[(
                        "Differences",
                        PdfObject::Array(vec![
                            PdfObject::Integer(65),
                            PdfObject::Name("square".into()),
                        ]),
                    )])),
                ),
            ]),
            procs,
            Resources::default(),
        );
        let path = font.glyph_path(65).expect("glif yolu üretilmeli");
        assert_eq!(path.len(), 1);
        // `/FontMatrix` 0.01 ölçeklediği için 10x10 birim 0.1x0.1 olur.
        match path[0][0] {
            PathSegment::MoveTo { x, .. } => assert!((x - 0.1).abs() < 1e-9),
            other => panic!("MoveTo bekleniyordu: {other:?}"),
        }
    }
}
