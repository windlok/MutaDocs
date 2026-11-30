//! CFF (Compact Font Format) yazı tipi desteği.
//!
//! CFF, Type 1'in ikili biçimiyle Type 2 charstring'lerini birleştirir.
//! Modern PDF'lerin büyük kısmı CFF tabanlıdır (OpenType/CFF, CIDFontType0C).
//!
//! Yapı (ISO 32000-1 Bölüm 9.7.4.2):
//!
//! ```text
//! Header → Name INDEX → Top DICT INDEX → String INDEX
//!        → Global Subr INDEX → CharStrings INDEX → Private DICT → Local Subr INDEX
//!        → Charset → Encoding
//! ```

pub mod charstring;
pub mod tables;

use std::collections::BTreeMap;

use crate::error::{Error, Result};

pub use charstring::{CharStringInterpreter, CharStringResult};
pub use tables::{parse_dict, parse_index, Charset, Dict, Index};

/// CFF Top DICT operatörleri.
const OP_CHARSET: i32 = 15;
const OP_ENCODING: i32 = 16;
const OP_CHAR_STRINGS: i32 = 17;
const OP_PRIVATE: i32 = 18;

/// CFF Private DICT operatörleri.
const OP_SUBRS: i32 = 19;
const OP_DEFAULT_WIDTH_X: i32 = 20;
const OP_NOMINAL_WIDTH_X: i32 = 21;

/// Ayrıştırılmış CFF fontu.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CffFont {
    /// Font adı (Name INDEX).
    pub name: Option<String>,

    /// CharStrings INDEX.
    pub char_strings: Index,

    /// Global Subr INDEX.
    pub global_subrs: Index,

    /// Local Subr INDEX.
    pub local_subrs: Index,

    /// GID → Unicode eşlemesi.
    pub charset: Charset,

    /// `nominalWidthX`.
    pub nominal_width: f64,

    /// `defaultWidthX`.
    pub default_width: f64,

    /// Font matrisi (Private DICT `FontMatrix`).
    pub font_matrix: Option<[f64; 6]>,
}

impl CffFont {
    /// Ham CFF verisini ayrıştırır.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 4 {
            return Err(Error::InvalidXref("CFF: veri çok kısa".into()));
        }
        let hdr_size = data[2] as usize;
        if hdr_size < 4 || hdr_size > data.len() {
            return Err(Error::InvalidXref("CFF: geçersiz hdrSize".into()));
        }

        let mut pos = hdr_size;

        // Name INDEX
        let (name_index, next) = parse_index(data, pos)?;
        pos = next;

        // Top DICT INDEX
        let (top_dicts, next) = parse_index(data, pos)?;
        pos = next;

        // String INDEX
        let (strings, next) = parse_index(data, pos)?;
        pos = next;

        // Global Subr INDEX
        let (global_subrs, _) = parse_index(data, pos)?;

        let top_dict = top_dicts
            .items
            .first()
            .ok_or_else(|| Error::InvalidXref("CFF: Top DICT INDEX boş".into()))?;
        let top = parse_dict(top_dict)?;

        // CharStrings INDEX
        let char_strings_offset = top
            .first(OP_CHAR_STRINGS)
            .ok_or_else(|| Error::InvalidXref("CFF: CharStrings offset eksik".into()))?
            as usize;
        let (char_strings, _) = parse_index(data, char_strings_offset)?;

        // Private DICT
        let (private_offset, private_size) = match top.get(OP_PRIVATE) {
            Some(values) if values.len() >= 2 => (values[0], values[1]),
            _ => (0.0, 0.0),
        };

        let mut local_subrs = Index::default();
        let mut nominal_width = 0.0;
        let mut default_width = 0.0;
        let mut font_matrix = None;

        if private_offset > 0.0 && private_size > 0.0 {
            let start = private_offset as usize;
            let end = start + private_size as usize;
            if end <= data.len() {
                let private = parse_dict(&data[start..end])?;
                nominal_width = private.first(OP_NOMINAL_WIDTH_X).unwrap_or(0.0);
                default_width = private.first(OP_DEFAULT_WIDTH_X).unwrap_or(0.0);
                if let Some(subrs_offset) = private.first(OP_SUBRS) {
                    let (subrs, _) = parse_index(data, start + subrs_offset as usize)?;
                    local_subrs = subrs;
                }
                if let Some(matrix) = private.get(12) {
                    if matrix.len() == 6 {
                        font_matrix = Some([
                            matrix[0], matrix[1], matrix[2], matrix[3], matrix[4], matrix[5],
                        ]);
                    }
                }
            }
        }

        // Charset
        let n_glyphs = char_strings.items.len().max(1) as u16;
        let charset = match top.first(OP_CHARSET) {
            Some(offset) if offset > 0.0 => {
                parse_charset_safe(data, offset as usize, n_glyphs, &strings.items)?
            }
            _ => {
                // Varsayılan: ISOAdobe (0) — GID == SID.
                let sids: Vec<u16> = (0..n_glyphs).collect();
                Charset { sids }
            }
        };

        // Encoding (şu an yalnızca varlık kontrolü).
        if let Some(offset) = top.first(OP_ENCODING) {
            if offset > 0.0 && (offset as usize) < data.len() {
                // Encoding sözlüğü/kodlaması doğrudan kullanılmıyor; CIDFont
                // için CMap ayrıca ele alınır.
            }
        }

        Ok(Self {
            name: name_index
                .items
                .first()
                .and_then(|b| String::from_utf8(b.clone()).ok()),
            char_strings,
            global_subrs,
            local_subrs,
            charset,
            nominal_width,
            default_width,
            font_matrix,
        })
    }

    /// Toplam glyph sayısı.
    pub fn glyph_count(&self) -> usize {
        self.char_strings.items.len()
    }

    /// Belirli bir GID'in charstring'ini çalıştırır ve kontürleri döndürür.
    pub fn glyph_outline(&self, gid: u16) -> Result<CharStringResult> {
        let mut interp = CharStringInterpreter::new(
            &self.char_strings,
            &self.global_subrs,
            &self.local_subrs,
            self.nominal_width,
            self.default_width,
        );
        interp.run_glyph(gid)
    }

    /// GID'in Unicode kod noktası.
    pub fn unicode_for_gid(&self, gid: u16) -> Option<u32> {
        self.charset.unicode_for_gid(gid)
    }
}

/// Charset ayrıştırma hatalarını yumuşak şekilde ele alır.
fn parse_charset_safe(
    data: &[u8],
    offset: usize,
    n_glyphs: u16,
    strings: &[Vec<u8>],
) -> Result<Charset> {
    match tables::parse_charset(data, offset, n_glyphs, strings) {
        Ok(charset) => Ok(charset),
        Err(_) => {
            // Hatalı charset'te ISOAdobe varsayılanına düş.
            let sids: Vec<u16> = (0..n_glyphs).collect();
            Ok(Charset { sids })
        }
    }
}

/// CFF fontunu `FontFile3` (CIDFontType0C) veya OpenType/CFF olarak yükler.
pub fn parse_cff(data: &[u8]) -> Result<CffFont> {
    CffFont::parse(data)
}

/// CFF charstring kontürlerini PDF yol segmentlerine dönüştürür.
pub fn contours_to_path_segments(
    contours: &[Vec<crate::content::path::PathSegment>],
) -> Vec<Vec<crate::content::path::PathSegment>> {
    contours.to_vec()
}

/// Type 1 (CFF olmayan) fontların Private DICT'ten okunan genişlikleri.
pub fn widths_from_dict(dict: &BTreeMap<String, crate::object::PdfObject>) -> Vec<u16> {
    dict.get("Widths")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_int())
                .map(|v| v as u16)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal geçerli bir CFF verisi oluşturur.
    ///
    /// Yerleşim (CFF INDEX offset'leri 1 tabanlıdır):
    /// ```text
    /// [0..4]   Header: major=1, minor=0, hdrSize=4, offSize=1
    /// [4..9]   Name INDEX başlık: count=1, offSize=1, offsets=[1,8]
    /// [9..16]  "TestFnt"
    /// [16..21] Top DICT INDEX başlık: count=1, offSize=1, offsets=[1,3]
    /// [21..23] Top DICT: [166 (27+139 → CharStrings offset), 17]
    /// [23..25] String INDEX: count=0
    /// [25..27] Global Subr INDEX: count=0
    /// [27..32] CharStrings INDEX başlık: count=1, offSize=1, offsets=[1,5]
    /// [32..36] charstring: dx=0 dy=0 rmoveto, endchar
    /// ```
    fn build_cff() -> Vec<u8> {
        let mut data = Vec::new();
        // Header
        data.extend_from_slice(&[1, 0, 4, 1]);
        // Name INDEX
        data.extend_from_slice(&[0, 1, 1, 1, 8]);
        data.extend_from_slice(b"TestFnt");
        // Top DICT INDEX: dict = [166 (27+139), 17 (CharStrings)]
        data.extend_from_slice(&[0, 1, 1, 1, 3]);
        data.extend_from_slice(&[166, 17]);
        // String INDEX (boş)
        data.extend_from_slice(&[0, 0]);
        // Global Subr INDEX (boş)
        data.extend_from_slice(&[0, 0]);
        // CharStrings INDEX: charstring = dx=0 dy=0 rmoveto endchar
        data.extend_from_slice(&[0, 1, 1, 1, 5]);
        data.extend_from_slice(&[139, 139, 21, 14]);
        data
    }

    #[test]
    fn parses_minimal_cff() {
        let font = CffFont::parse(&build_cff()).unwrap();
        assert_eq!(font.name.as_deref(), Some("TestFnt"));
        assert_eq!(font.glyph_count(), 1);
    }

    #[test]
    fn runs_charstring_and_produces_contours() {
        let font = CffFont::parse(&build_cff()).unwrap();
        let result = font.glyph_outline(0).unwrap();
        assert_eq!(result.contours.len(), 1);
        assert!(!result.contours[0].is_empty());
    }

    #[test]
    fn rejects_truncated_data() {
        assert!(CffFont::parse(&[1, 0, 4]).is_err());
    }
}
