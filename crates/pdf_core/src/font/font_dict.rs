//! Font sözlüğü (`/Font`) ayrıştırma.
//!
//! ISO 32000-1 Bölüm 9.6'teki font sözlüğü, fontun türünü, temel adını,
//! kodlamasını, genişlik tablosunu ve yazı tipi tanımlayıcısını (/FontDescriptor)
//! içerir. Bu modül sözlüğü yapısal olarak çözümler; ikili font dosyası
//! (Type1/TrueType) ise `truetype.rs` ve `type1.rs` modüllerinde ele alınır.

use crate::error::{Error, Result};
use crate::font::cmap::CMap;
use crate::object::PdfObject;
use std::collections::BTreeMap;

/// PDF'de desteklenen font alt türleri.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum FontSubtype {
    #[default]
    Type1,
    TrueType,
    Type0,
    /// Type 3 font — glifleri içerik akışı olarak tanımlar.
    Type3,
    MMType1,
    CIDFontType0,
    CIDFontType2,
    Other(String),
}

impl FontSubtype {
    pub fn from_name(name: &str) -> Self {
        match name {
            "Type1" => FontSubtype::Type1,
            "TrueType" => FontSubtype::TrueType,
            "Type0" => FontSubtype::Type0,
            "Type3" => FontSubtype::Type3,
            "MMType1" => FontSubtype::MMType1,
            "CIDFontType0" => FontSubtype::CIDFontType0,
            "CIDFontType2" => FontSubtype::CIDFontType2,
            other => FontSubtype::Other(other.to_string()),
        }
    }
}

/// Kodlama türü.
#[derive(Debug, Clone, PartialEq)]
pub enum Encoding {
    BuiltIn(String),
    Custom(String),
    Dictionary(BTreeMap<String, PdfObject>),
}

/// Font tanıtıcısı (`/FontDescriptor`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FontDescriptor {
    pub font_name: Option<String>,
    pub flags: Option<u32>,
    pub font_bbox: Option<[f64; 4]>,
    pub italic_angle: Option<f64>,
    pub cap_height: Option<f64>,
    pub ascent: Option<f64>,
    pub descent: Option<f64>,
    pub leading: Option<f64>,
    pub x_height: Option<f64>,
    pub font_weight: Option<f64>,
    pub stemv: Option<f64>,
    pub stemh: Option<f64>,
    pub font_file: Option<PdfObject>,
    pub font_file2: Option<PdfObject>,
    pub font_file3: Option<PdfObject>,
}

/// Çözümlenmiş font sözlüğü.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FontDict {
    pub subtype: FontSubtype,
    pub base_font: Option<String>,
    pub encoding: Option<Encoding>,
    pub first_char: Option<u32>,
    pub last_char: Option<u32>,
    pub widths: Option<Vec<u32>>,
    pub font_descriptor: Option<FontDescriptor>,
    pub to_unicode: Option<CMap>,
    pub descendant_fonts: Vec<PdfObject>,
    pub cid_to_gid_map: Option<CIDToGIDMap>,
    pub w: Option<Vec<u32>>,
    pub width_spec: Option<PdfObject>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum CIDToGIDMap {
    #[default]
    Identity,
    Stream(PdfObject),
}

impl FontDict {
    /// Font sözlüğünü çözümler.
    pub fn parse(dict: &BTreeMap<String, PdfObject>) -> Result<Self> {
        let subtype = dict
            .get("Subtype")
            .and_then(|v| v.as_name())
            .map(FontSubtype::from_name)
            .unwrap_or(FontSubtype::Other("Unknown".into()));

        let base_font = dict
            .get("BaseFont")
            .and_then(|v| v.as_name())
            .map(|s| s.to_string());

        let encoding = dict.get("Encoding").map(|v| match v {
            PdfObject::Name(name) => Encoding::BuiltIn(name.to_string()),
            PdfObject::Dictionary(d) => Encoding::Dictionary(d.clone()),
            _ => Encoding::Custom("Unknown".into()),
        });

        let first_char = dict
            .get("FirstChar")
            .and_then(|v| v.as_int())
            .map(|v| v as u32);
        let last_char = dict
            .get("LastChar")
            .and_then(|v| v.as_int())
            .map(|v| v as u32);

        let widths = dict.get("Widths").and_then(parse_widths_array);

        let font_descriptor = dict
            .get("FontDescriptor")
            .and_then(|v| v.as_dict())
            .map(FontDescriptor::parse)
            .transpose()?;

        let to_unicode = match dict.get("ToUnicode") {
            Some(v) => parse_to_unicode(v)?,
            None => None,
        };

        let descendant_fonts = dict
            .get("DescendantFonts")
            .and_then(|v| v.as_array())
            .map(|arr| arr.to_vec())
            .unwrap_or_default();

        let cid_to_gid_map = dict
            .get("CIDToGIDMap")
            .map(parse_cid_to_gid_map)
            .transpose()?;

        let w = dict.get("W").and_then(parse_widths_array);
        let width_spec = dict.get("W").cloned();

        Ok(Self {
            subtype,
            base_font,
            encoding,
            first_char,
            last_char,
            widths,
            font_descriptor,
            to_unicode,
            descendant_fonts,
            cid_to_gid_map,
            w,
            width_spec,
        })
    }

    /// Belirli bir karakter kodu için genişlik döndürür (Types1/TrueType).
    pub fn width_for(&self, code: u32) -> Option<u32> {
        let widths = self.widths.as_ref()?;
        let first = self.first_char.unwrap_or(0);
        if code < first {
            return None;
        }
        let index = (code - first) as usize;
        widths.get(index).copied()
    }

    /// Font bir TrueType / Type0 composite font mu?
    pub fn is_composite(&self) -> bool {
        matches!(
            self.subtype,
            FontSubtype::Type0 | FontSubtype::CIDFontType0 | FontSubtype::CIDFontType2
        )
    }
}

impl FontDescriptor {
    fn parse(dict: &BTreeMap<String, PdfObject>) -> Result<Self> {
        Ok(Self {
            font_name: dict
                .get("FontName")
                .and_then(|v| v.as_name())
                .map(|s| s.to_string()),
            flags: dict.get("Flags").and_then(|v| v.as_int()).map(|v| v as u32),
            font_bbox: dict.get("FontBBox").and_then(parse_rect),
            italic_angle: dict.get("ItalicAngle").and_then(|v| v.as_real()),
            cap_height: dict.get("CapHeight").and_then(|v| v.as_real()),
            ascent: dict.get("Ascent").and_then(|v| v.as_real()),
            descent: dict.get("Descent").and_then(|v| v.as_real()),
            leading: dict.get("Leading").and_then(|v| v.as_real()),
            x_height: dict.get("XHeight").and_then(|v| v.as_real()),
            font_weight: dict.get("FontWeight").and_then(|v| v.as_real()),
            stemv: dict.get("StemV").and_then(|v| v.as_real()),
            stemh: dict.get("StemH").and_then(|v| v.as_real()),
            font_file: dict.get("FontFile").cloned(),
            font_file2: dict.get("FontFile2").cloned(),
            font_file3: dict.get("FontFile3").cloned(),
        })
    }
}

/// Dört sayıdan oluşan bir dikdörtgeni (`[x0 y0 x1 y1]`) ayrıştırır.
fn parse_rect(value: &PdfObject) -> Option<[f64; 4]> {
    let items = value.as_array()?;
    if items.len() != 4 {
        return None;
    }
    let mut rect = [0.0f64; 4];
    for (slot, item) in rect.iter_mut().zip(items.iter()) {
        *slot = item.as_real()?;
    }
    Some(rect)
}

/// Genişlik dizisini ayrıştırır (`[w1 w2 ...]`).
fn parse_widths_array(value: &PdfObject) -> Option<Vec<u32>> {
    let items = value.as_array()?;
    items.iter().map(|v| v.as_int().map(|i| i as u32)).collect()
}

/// `/ToUnicode` değerini bir CMAP olarak çözümler.
///
/// Standart biçim bir stream'dir; bazı üreticiler CMap metnini doğrudan bir
/// dize veya bir sözlüğün `/CMap`, `/Data`, `/Stream`, `/Contents` alanında
/// saklar. Tümü aynı şekilde ele alınır.
fn parse_to_unicode(value: &PdfObject) -> Result<Option<CMap>> {
    match value {
        PdfObject::Stream(stream) => cmap_from_bytes(&stream.data),
        PdfObject::String(bytes) => cmap_from_bytes(bytes),
        PdfObject::Dictionary(dict) => {
            for key in ["CMap", "Data", "Stream", "Contents"] {
                if let Some(bytes) = dict.get(key).and_then(cmap_payload) {
                    if let Some(cmap) = cmap_from_bytes(bytes)? {
                        return Ok(Some(cmap));
                    }
                }
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// Bir nesneden CMap baytlarını çıkarır.
fn cmap_payload(object: &PdfObject) -> Option<&[u8]> {
    match object {
        PdfObject::Stream(stream) => Some(&stream.data),
        PdfObject::String(bytes) => Some(bytes.as_slice()),
        PdfObject::Reference(_, _) => None,
        _ => None,
    }
}

fn cmap_from_bytes(bytes: &[u8]) -> Result<Option<CMap>> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| Error::InvalidXref("ToUnicode UTF-8 değil".into()))?;
    Ok(Some(CMap::parse(text.as_bytes())?))
}

/// `/CIDToGIDMap` değerini ayrıştırır.
fn parse_cid_to_gid_map(value: &PdfObject) -> Result<CIDToGIDMap> {
    match value {
        PdfObject::Name(name) if name == "Identity" => Ok(CIDToGIDMap::Identity),
        stream @ PdfObject::Stream(_) => Ok(CIDToGIDMap::Stream(stream.clone())),
        _ => Ok(CIDToGIDMap::Identity),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font_dict(entries: &[(&str, PdfObject)]) -> BTreeMap<String, PdfObject> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn parses_simple_type1_font() {
        let dict = font_dict(&[
            ("Type", PdfObject::Name("Font".into())),
            ("Subtype", PdfObject::Name("Type1".into())),
            ("BaseFont", PdfObject::Name("Helvetica".into())),
            ("FirstChar", PdfObject::Integer(32)),
            ("LastChar", PdfObject::Integer(33)),
            (
                "Widths",
                PdfObject::Array(vec![PdfObject::Integer(250), PdfObject::Integer(333)]),
            ),
        ]);
        let fd = FontDict::parse(&dict).unwrap();
        assert_eq!(fd.subtype, FontSubtype::Type1);
        assert_eq!(fd.base_font.as_deref(), Some("Helvetica"));
        assert_eq!(fd.first_char, Some(32));
        assert_eq!(fd.last_char, Some(33));
        assert_eq!(fd.widths, Some(vec![250, 333]));
        assert_eq!(fd.width_for(32), Some(250));
        assert_eq!(fd.width_for(33), Some(333));
        assert_eq!(fd.width_for(34), None);
    }

    #[test]
    fn parses_font_descriptor() {
        let dict = font_dict(&[
            ("Type", PdfObject::Name("FontDescriptor".into())),
            ("FontName", PdfObject::Name("Helvetica-Bold".into())),
            (
                "FontBBox",
                PdfObject::Array(vec![
                    PdfObject::Integer(0),
                    PdfObject::Integer(0),
                    PdfObject::Integer(1000),
                    PdfObject::Integer(1000),
                ]),
            ),
            ("CapHeight", PdfObject::Integer(700)),
        ]);
        let desc = FontDescriptor::parse(&dict).unwrap();
        assert_eq!(desc.font_name.as_deref(), Some("Helvetica-Bold"));
        assert_eq!(desc.font_bbox, Some([0.0, 0.0, 1000.0, 1000.0]));
        assert_eq!(desc.cap_height, Some(700.0));
    }

    #[test]
    fn parses_to_unicode_stream() {
        let dict = font_dict(&[
            ("Type", PdfObject::Name("Font".into())),
            ("Subtype", PdfObject::Name("TrueType".into())),
            (
                "ToUnicode",
                PdfObject::Stream(crate::object::PdfStream {
                    dict: BTreeMap::new(),
                    data: b"beginbfchar\n<0041> <0041>\nendbfchar\nendcmap\n".to_vec(),
                }),
            ),
        ]);
        let fd = FontDict::parse(&dict).unwrap();
        assert_eq!(fd.to_unicode.as_ref().unwrap().map(0x41), Some(0x41));
    }

    #[test]
    fn parses_to_unicode_dictionary_form() {
        let dict = font_dict(&[
            ("Type", PdfObject::Name("Font".into())),
            ("Subtype", PdfObject::Name("Type0".into())),
            (
                "ToUnicode",
                PdfObject::Dictionary(font_dict(&[(
                    "CMap",
                    PdfObject::String(b"beginbfchar\n<0041> <00E9>\nendbfchar\nendcmap\n".to_vec()),
                )])),
            ),
        ]);
        let fd = FontDict::parse(&dict).unwrap();
        assert_eq!(fd.to_unicode.as_ref().unwrap().map(0x41), Some(0x00E9));
    }

    #[test]
    fn parses_cid_to_gid_map_identity() {
        let dict = font_dict(&[("CIDToGIDMap", PdfObject::Name("Identity".into()))]);
        let fd = FontDict::parse(&dict).unwrap();
        assert_eq!(fd.cid_to_gid_map, Some(CIDToGIDMap::Identity));
    }
}
