//! Type 0 / CID yazı tipi desteği.
//!
//! ISO 32000-1 Bölüm 9.7'de tanımlanan kompozit fontlar, birden fazla
//! CIDFont'u (`/DescendantFonts`) ve CID→glyph eşleme (`/CIDToGIDMap`)
//! içerir. Bu modül kompozit font sözlüğünü ve içindeki CIDFont
//! sözlüklerini (`/CIDSystemInfo`, `/W`, `/DW`, `/CIDToGIDMap`) ayrıştırır.

use crate::error::Result;
use crate::font::font_dict::CIDToGIDMap;
use crate::object::PdfObject;
use std::collections::BTreeMap;

/// Type 0 kompozit font.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Type0Font {
    /// Alt font (CIDFont) nesneleri (referanslar da dahil ham hâliyle).
    pub descendant_fonts: Vec<PdfObject>,

    /// Ayrıştırılmış CIDFont sözlükleri.
    pub descendants: Vec<DescendantFont>,

    /// CID → glyph eşlemesi.
    pub cid_to_gid_map: CIDToGIDMap,

    /// Genişlik tablosu (`/W`).
    pub w: Option<Vec<u32>>,

    /// İlk CID.
    pub first_char: Option<u32>,

    /// Son CID.
    pub last_char: Option<u32>,

    /// Standard CID width ranges from `/W`.
    pub width_ranges: Vec<WidthRange>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidthRange {
    pub start: u32,
    pub end: u32,
    pub widths: Vec<u32>,
}

/// CIDFont (descendant) sözlüğü.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DescendantFont {
    /// CIDFont alt türü (`CIDFontType0` veya `CIDFontType2`).
    pub subtype: String,
    pub base_font: Option<String>,
    pub cid_system_info: Option<CIDSystemInfo>,
    /// `/DW` — `/W` içinde yer almayan CID'lerin varsayılan genişliği.
    pub default_width: Option<u32>,
    pub width_ranges: Vec<WidthRange>,
    pub cid_to_gid_map: CIDToGIDMap,
}

impl DescendantFont {
    /// Bir CIDFont sözlüğünü ayrıştırır.
    pub fn parse(dict: &BTreeMap<String, PdfObject>) -> Result<Self> {
        let subtype = dict
            .get("Subtype")
            .and_then(PdfObject::as_name)
            .unwrap_or_default()
            .to_string();
        let base_font = dict
            .get("BaseFont")
            .and_then(PdfObject::as_name)
            .map(str::to_string);
        let cid_system_info = dict
            .get("CIDSystemInfo")
            .and_then(PdfObject::as_dict)
            .map(|info| CIDSystemInfo {
                registry: info
                    .get("Registry")
                    .and_then(PdfObject::as_string_bytes)
                    .and_then(|bytes| String::from_utf8(bytes.to_vec()).ok())
                    .unwrap_or_default(),
                ordering: info
                    .get("Ordering")
                    .and_then(PdfObject::as_string_bytes)
                    .and_then(|bytes| String::from_utf8(bytes.to_vec()).ok())
                    .unwrap_or_default(),
                supplement: info
                    .get("Supplement")
                    .and_then(PdfObject::as_int)
                    .unwrap_or(0),
            });
        let default_width = dict
            .get("DW")
            .and_then(PdfObject::as_int)
            .filter(|value| *value >= 0)
            .map(|value| value as u32);
        let width_ranges = dict
            .get("W")
            .map(parse_width_ranges)
            .transpose()?
            .unwrap_or_default();
        let cid_to_gid_map = dict
            .get("CIDToGIDMap")
            .map(|value| match value {
                PdfObject::Name(name) if name == "Identity" => CIDToGIDMap::Identity,
                stream @ PdfObject::Stream(_) => CIDToGIDMap::Stream(stream.clone()),
                _ => CIDToGIDMap::Identity,
            })
            .unwrap_or(CIDToGIDMap::Identity);
        Ok(Self {
            subtype,
            base_font,
            cid_system_info,
            default_width,
            width_ranges,
            cid_to_gid_map,
        })
    }

    /// CID için genişlik döndürür (`/W` aralığı veya `/DW`).
    pub fn width_for(&self, cid: u32) -> Option<u32> {
        width_in_ranges(&self.width_ranges, cid).or(self.default_width)
    }

    /// CID → glyph kimliği (`/CIDToGIDMap`).
    pub fn gid_for(&self, cid: u32) -> Option<u16> {
        match &self.cid_to_gid_map {
            CIDToGIDMap::Identity => u16::try_from(cid).ok(),
            CIDToGIDMap::Stream(stream) => {
                let data = match stream {
                    PdfObject::Stream(stream) => stream.data.as_slice(),
                    PdfObject::String(bytes) => bytes.as_slice(),
                    _ => return None,
                };
                let bytes = data.get(cid as usize * 2..cid as usize * 2 + 2)?;
                Some(u16::from_be_bytes([bytes[0], bytes[1]]))
            }
        }
    }
}

/// CID sistem bilgisi (`/CIDSystemInfo`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CIDSystemInfo {
    pub registry: String,
    pub ordering: String,
    pub supplement: i64,
}

impl Type0Font {
    /// Type 0 font sözlüğünü ayrıştırır.
    pub fn parse(dict: &BTreeMap<String, PdfObject>) -> Result<Self> {
        let descendant_fonts = dict
            .get("DescendantFonts")
            .and_then(|v| v.as_array())
            .map(|arr| arr.to_vec())
            .unwrap_or_default();
        let descendants = descendant_fonts
            .iter()
            .filter_map(|object| object.as_dict())
            .map(DescendantFont::parse)
            .collect::<Result<Vec<_>>>()?;

        let cid_to_gid_map = dict
            .get("CIDToGIDMap")
            .map(|v| match v {
                PdfObject::Name(name) if name == "Identity" => CIDToGIDMap::Identity,
                stream @ PdfObject::Stream(_) => CIDToGIDMap::Stream(stream.clone()),
                _ => CIDToGIDMap::Identity,
            })
            .unwrap_or(CIDToGIDMap::Identity);

        let width_ranges = dict
            .get("W")
            .map(parse_width_ranges)
            .transpose()?
            .unwrap_or_default();
        let w = dict.get("W").and_then(parse_widths_array);
        let first_char = dict
            .get("FirstChar")
            .and_then(|v| v.as_int())
            .map(|v| v as u32);
        let last_char = dict
            .get("LastChar")
            .and_then(|v| v.as_int())
            .map(|v| v as u32);

        Ok(Self {
            descendant_fonts,
            descendants,
            cid_to_gid_map,
            w,
            first_char,
            last_char,
            width_ranges,
        })
    }

    /// Belirli bir CID için genişlik döndürür.
    ///
    /// Önce CIDFont descendant'larının `/W` ve `/DW` değerlerine, ardından
    /// Type0 sözlüğündeki (bazı dosyalarda bulunan) `/W` dizisine bakılır.
    pub fn width_for(&self, cid: u32) -> Option<u32> {
        for descendant in &self.descendants {
            if let Some(width) = descendant.width_for(cid) {
                return Some(width);
            }
        }
        if let Some(width) = width_in_ranges(&self.width_ranges, cid) {
            return Some(width);
        }
        let widths = self.w.as_ref()?;
        let first = self.first_char.unwrap_or(0);
        if cid < first {
            return None;
        }
        widths.get((cid - first) as usize).copied()
    }

    /// CID için glyph kimliği döndürür (ilk eşleşen descendant).
    pub fn gid_for(&self, cid: u32) -> Option<u16> {
        self.descendants
            .iter()
            .find_map(|descendant| descendant.gid_for(cid))
    }

    /// Font bir kompozit font olduğu her zaman true döner.
    pub fn is_composite(&self) -> bool {
        true
    }
}

/// `/W` aralıklarında CID genişliği arar.
fn width_in_ranges(ranges: &[WidthRange], cid: u32) -> Option<u32> {
    for range in ranges {
        if cid >= range.start && cid <= range.end {
            let index = (cid - range.start) as usize;
            return if range.widths.len() == 1 {
                range.widths.first().copied()
            } else {
                range.widths.get(index).copied()
            };
        }
    }
    None
}

/// Genişlik dizisini ayrıştırır (`[w1 w2 ...]`).
fn parse_widths_array(value: &PdfObject) -> Option<Vec<u32>> {
    let items = value.as_array()?;
    items.iter().map(|v| v.as_int().map(|i| i as u32)).collect()
}

fn parse_width_ranges(value: &PdfObject) -> Result<Vec<WidthRange>> {
    let items = value
        .as_array()
        .ok_or_else(|| crate::error::Error::Other("CID /W dizi olmalı".into()))?;
    let mut ranges = Vec::new();
    let mut index = 0;
    while index < items.len() {
        let start = items[index]
            .as_int()
            .filter(|value| *value >= 0)
            .ok_or_else(|| crate::error::Error::Other("CID /W başlangıcı geçersiz".into()))?
            as u32;
        let next = items
            .get(index + 1)
            .ok_or_else(|| crate::error::Error::Other("CID /W eksik genişlik".into()))?;
        if let Some(end) = next.as_int().filter(|value| *value >= 0) {
            let end = end as u32;
            let width = items
                .get(index + 2)
                .and_then(|value| value.as_int())
                .filter(|value| *value >= 0)
                .ok_or_else(|| crate::error::Error::Other("CID /W genişliği geçersiz".into()))?
                as u32;
            if end < start {
                return Err(crate::error::Error::Other("CID /W aralığı ters".into()));
            }
            ranges.push(WidthRange {
                start,
                end,
                widths: vec![width],
            });
            index += 3;
        } else if let Some(widths) = next.as_array() {
            let widths = widths
                .iter()
                .map(|value| {
                    value
                        .as_int()
                        .filter(|number| *number >= 0)
                        .map(|number| number as u32)
                        .ok_or_else(|| {
                            crate::error::Error::Other("CID /W genişliği geçersiz".into())
                        })
                })
                .collect::<Result<Vec<_>>>()?;
            let end = start
                .checked_add(widths.len().saturating_sub(1) as u32)
                .ok_or_else(|| crate::error::Error::Other("CID /W aralığı taşması".into()))?;
            ranges.push(WidthRange { start, end, widths });
            index += 2;
        } else {
            return Err(crate::error::Error::Other("CID /W biçimi geçersiz".into()));
        }
    }
    Ok(ranges)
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
    fn parses_type0_font() {
        let dict = dict(&[
            ("Type", PdfObject::Name("Font".into())),
            ("Subtype", PdfObject::Name("Type0".into())),
            ("BaseFont", PdfObject::Name("Helvetica-Identity".into())),
            (
                "DescendantFonts",
                PdfObject::Array(vec![PdfObject::Dictionary(dict(&[
                    ("Type", PdfObject::Name("Font".into())),
                    ("Subtype", PdfObject::Name("CIDFontType0".into())),
                ]))]),
            ),
            ("CIDToGIDMap", PdfObject::Name("Identity".into())),
            (
                "W",
                PdfObject::Array(vec![
                    PdfObject::Integer(1),
                    PdfObject::Array(vec![PdfObject::Integer(500), PdfObject::Integer(600)]),
                ]),
            ),
        ]);
        let font = Type0Font::parse(&dict).unwrap();
        assert!(font.is_composite());
        assert_eq!(font.cid_to_gid_map, CIDToGIDMap::Identity);
        assert_eq!(font.descendant_fonts.len(), 1);
        assert_eq!(font.width_for(1), Some(500));
        assert_eq!(font.width_for(2), Some(600));
        assert_eq!(font.width_for(3), None);
    }

    #[test]
    fn parses_descendant_cid_font() {
        let descendant = dict(&[
            ("Type", PdfObject::Name("Font".into())),
            ("Subtype", PdfObject::Name("CIDFontType2".into())),
            ("BaseFont", PdfObject::Name("Arial".into())),
            ("DW", PdfObject::Integer(1000)),
            (
                "W",
                PdfObject::Array(vec![
                    PdfObject::Integer(5),
                    PdfObject::Integer(7),
                    PdfObject::Integer(600),
                ]),
            ),
            (
                "CIDSystemInfo",
                PdfObject::Dictionary(dict(&[
                    ("Registry", PdfObject::String(b"Adobe".to_vec())),
                    ("Ordering", PdfObject::String(b"Identity".to_vec())),
                    ("Supplement", PdfObject::Integer(0)),
                ])),
            ),
        ]);
        let font_dict = dict(&[
            ("Subtype", PdfObject::Name("Type0".into())),
            (
                "DescendantFonts",
                PdfObject::Array(vec![PdfObject::Dictionary(descendant)]),
            ),
        ]);
        let font = Type0Font::parse(&font_dict).unwrap();
        assert_eq!(font.descendants.len(), 1);
        let descendant = &font.descendants[0];
        assert_eq!(descendant.subtype, "CIDFontType2");
        assert_eq!(descendant.base_font.as_deref(), Some("Arial"));
        assert_eq!(
            descendant
                .cid_system_info
                .as_ref()
                .map(|info| info.ordering.as_str()),
            Some("Identity")
        );
        assert_eq!(font.width_for(5), Some(600));
        assert_eq!(font.width_for(7), Some(600));
        assert_eq!(font.width_for(9), Some(1000), "/DW varsayılan genişliği");
        assert_eq!(font.gid_for(3), Some(3), "Identity eşlemesi");
    }

    #[test]
    fn descendant_stream_cid_to_gid_map() {
        let stream = PdfObject::Stream(crate::object::PdfStream {
            dict: BTreeMap::new(),
            data: vec![0x00, 0x2a, 0x00, 0x2b],
        });
        let descendant = dict(&[
            ("Subtype", PdfObject::Name("CIDFontType2".into())),
            ("CIDToGIDMap", stream),
        ]);
        let font_dict = dict(&[(
            "DescendantFonts",
            PdfObject::Array(vec![PdfObject::Dictionary(descendant)]),
        )]);
        let font = Type0Font::parse(&font_dict).unwrap();
        assert_eq!(font.gid_for(0), Some(42));
        assert_eq!(font.gid_for(1), Some(43));
        assert_eq!(font.gid_for(2), None);
    }

    #[test]
    fn parses_constant_width_range() {
        let dict = dict(&[(
            "W",
            PdfObject::Array(vec![
                PdfObject::Integer(10),
                PdfObject::Integer(12),
                PdfObject::Integer(600),
            ]),
        )]);
        let font = Type0Font::parse(&dict).unwrap();
        assert_eq!(font.width_for(10), Some(600));
        assert_eq!(font.width_for(12), Some(600));
        assert_eq!(font.width_for(13), None);
    }
}
