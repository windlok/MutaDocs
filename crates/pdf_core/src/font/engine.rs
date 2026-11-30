//! Yazı tipi motoru.
//!
//! Bu modül, PDF belgelerindeki fontları birleştirip `FontProvider`
//! arayüzünü uygular. İçerik akışı yorumlayıcısı bu motor aracılığıyla
//! karakter genişliklerini ve glyph konturlarını talep eder.
//!
//! Tasarım: motor, ayrıştırılmış font verilerinin sahibidir; belge katmanı
//! font sözlüklerini ve akış akışlarını motor'a kaydeder. Böylece motorun
//! belgeyle ömür bağlanması gerekmez.

use crate::content::text::FontProvider;
use crate::error::{Error, Result};
use crate::font::cff::CffFont;
use crate::font::cmap::CMap;
use crate::font::font_dict::{FontDict, FontSubtype};
use crate::font::truetype::TrueTypeFont;
use crate::font::type0::Type0Font;
use crate::font::type1::Type1Font;
use crate::object::PdfObject;
use std::collections::BTreeMap;

/// Tek bir kaydedilmiş fontun derlenmiş hâli.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum FontData {
    Type1(Type1Font),
    TrueType(TrueTypeFont),
    /// CIDFontType2: kod doğrudan glyph kimliğidir (Identity-H).
    TrueTypeCid(TrueTypeFont),
    /// CFF / Type 2 charstring tabanlı font.
    Cff(CffFont),
    /// Type 3 font — glifler içerik akışı olarak tanımlanır.
    Type3(crate::font::type3::Type3Font),
    Type0(Type0Font),
    Dictionary(FontDict),
}

/// Yazı tipi motoru.
#[derive(Debug, Clone, Default)]
pub struct FontEngine {
    fonts: BTreeMap<String, FontData>,
    /// Font türünden bağımsız `ToUnicode` eşlemeleri (kod → Unicode).
    to_unicode: BTreeMap<String, CMap>,
}

impl FontEngine {
    /// Boş bir motor oluşturur.
    pub fn new() -> Self {
        Self::default()
    }

    /// ToUnicode eşlemesini kayıtlı bir font için ayarlar.
    pub fn set_to_unicode(&mut self, name: impl Into<String>, cmap: crate::font::CMap) {
        self.to_unicode.insert(name.into(), cmap);
    }

    /// Bir fontu kaynak adıyla kaydeder.
    pub fn register_font(&mut self, name: impl Into<String>, font: FontData) {
        self.fonts.insert(name.into(), font);
    }

    /// Font sözlüğünü kaydeder; `ToUnicode` eşlemesini de saklar.
    ///
    /// `FontData` türü ne olursa olsun (TrueType, Type0, Type3, …) unicode
    /// eşlemesi korunur; aksi hâlde yalnızca `Dictionary` fontlarda erişilebilirdi.
    pub fn register_font_from_dict(
        &mut self,
        name: impl Into<String>,
        dict: FontDict,
        program: Option<&[u8]>,
    ) -> Result<()> {
        let name = name.into();
        let to_unicode = dict.to_unicode.clone();
        let data = Self::build_font_data(dict.subtype.clone(), dict, program)?;
        if let Some(cmap) = to_unicode {
            self.to_unicode.insert(name.clone(), cmap);
        }
        self.register_font(name, data);
        Ok(())
    }

    /// Birden fazla fontu tek seferde kaydeder.
    pub fn register_fonts<I>(&mut self, fonts: I)
    where
        I: IntoIterator<Item = (String, FontData)>,
    {
        for (name, font) in fonts {
            self.register_font(name, font);
        }
    }

    /// Kaydedilmiş bir fonta erişim.
    pub fn font(&self, name: &str) -> Option<&FontData> {
        self.fonts.get(name)
    }

    /// Kayıtlı font sayısı.
    pub fn len(&self) -> usize {
        self.fonts.len()
    }

    /// Boş mu?
    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
    }

    /// Karakter kodunun 1/1000 em cinsinden genişliğini döndürür.
    pub fn char_width_1000(&self, font_name: &str, code: u32) -> Option<f64> {
        let font = self.fonts.get(font_name)?;
        match font {
            FontData::TrueTypeCid(font) => {
                let gid = u16::try_from(code).ok()?;
                font.advance_width(gid).map(|w| w as f64 * 1000.0 / font.units_per_em.max(1) as f64)
            }
            FontData::TrueType(ttf) => {
                let glyph = ttf.char_to_glyph(code)?;
                let advance = ttf.advance_width(glyph)?;
                let units = ttf.units_per_em.max(1) as f64;
                Some((advance as f64) * 1000.0 / units)
            }
            FontData::Dictionary(fd) => {
                let w = fd.width_for(code)?;
                Some(w as f64)
            }
            FontData::Type1(t1) => {
                // Önce PDF sözlüğündeki genişlikler, yoksa charstring'dan.
                t1.char_width(code)
                    .map(|w| w as f64)
                    .or_else(|| t1.glyph_outline(code).ok().and_then(|result| result.width))
            }
            FontData::Type0(t0) => t0.width_for(code).map(|w| w as f64),
            FontData::Type3(t3) => t3.char_width(code),
            FontData::Cff(cff) => {
                // CFF genişlikleri charstring'den ya da Private DICT'ten gelir.
                let gid = u16::try_from(code).ok()?;
                cff.glyph_outline(gid)
                    .ok()
                    .and_then(|result| result.width)
                    .or(Some(cff.default_width))
            }
        }
    }

    /// Karakter kodunu Unicode kod noktasına çevirir (ToUnicode CMAP üzerinden).
    pub fn char_to_unicode(&self, font_name: &str, code: u32) -> Option<u32> {
        if let Some(cmap) = self.to_unicode.get(font_name) {
            return cmap.map(code);
        }
        match self.fonts.get(font_name)? {
            FontData::Dictionary(fd) => fd.to_unicode.as_ref().and_then(|c| c.map(code)),
            _ => None,
        }
    }

    /// Karakter kodunun kullanıcı birimi cinsinden ilerlemesini döndürür.
    pub fn advance_width(&self, font_name: &str, code: u32, font_size: f64) -> Option<f64> {
        let width_1000 = self.char_width_1000(font_name, code)?;
        Some(width_1000 / 1000.0 * font_size)
    }

    /// Font sözlüğü ve (varsa) ham font programından bir FontData oluşturur.
    pub fn build_font_data(
        subtype: FontSubtype,
        dict: FontDict,
        program: Option<&[u8]>,
    ) -> Result<FontData> {
        match subtype {
            FontSubtype::TrueType => {
                let Some(program) = program else {
                    // Gömülü font programı yok (sistem fontuna bağımlı): sözlük
                    // fallback'i kullan; render en azından genişlik bilgisiyle
                    // çalışır ve panik üretmez.
                    return Ok(FontData::Dictionary(dict));
                };
                let ttf = TrueTypeFont::parse(program)?;
                Ok(FontData::TrueType(ttf))
            }
            FontSubtype::Type1 => {
                let program = program.unwrap_or(&[]);
                let mut t1 = Type1Font::parse(program)?;
                t1.first_char = dict.first_char.unwrap_or(0);
                t1.widths = dict
                    .widths
                    .unwrap_or_default()
                    .into_iter()
                    .map(|width| {
                        u16::try_from(width)
                            .map_err(|_| Error::Other("Type1 genişliği u16 sınırını aşıyor".into()))
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(FontData::Type1(t1))
            }
            FontSubtype::Type0 => Ok(FontData::Type0(Type0Font::parse(&dict_to_map(&dict))?)),
            FontSubtype::CIDFontType0 | FontSubtype::CIDFontType2 => {
                // CID fontlar: program varsa CFF/Type2 olarak ayrıştırılır.
                match program {
                    Some(program) => {
                        let cff = CffFont::parse(program)?;
                        Ok(FontData::Cff(cff))
                    }
                    None => Ok(FontData::Dictionary(dict)),
                }
            }
            _ => Ok(FontData::Dictionary(dict)),
        }
    }

    /// Font sözlüklerinden (ad → (sözlük, program)) bir motor kurar.
    pub fn from_font_dicts<I>(fonts: I) -> Result<Self>
    where
        I: IntoIterator<Item = (String, FontDict, Option<Vec<u8>>)>,
    {
        let mut engine = Self::new();
        for (name, dict, program) in fonts {
            engine.register_font_from_dict(name, dict, program.as_deref())?;
        }
        Ok(engine)
    }
}

impl FontProvider for FontEngine {
    /// `FontProvider`: karakter genişliğini 1/1000 em cinsinden döner.
    fn char_width(&self, font_name: &str, code: u32) -> Option<f64> {
        self.char_width_1000(font_name, code)
    }

    fn is_multibyte(&self, font_name: &str) -> bool {
        matches!(
            self.fonts.get(font_name),
            Some(FontData::Type0(_) | FontData::TrueTypeCid(_))
        )
    }

    fn glyph_path(
        &self,
        font_name: &str,
        code: u32,
    ) -> Option<Vec<Vec<crate::content::path::PathSegment>>> {
        match self.fonts.get(font_name)? {
            FontData::TrueType(font) => font.glyph_path(font.char_to_glyph(code)?),
            FontData::TrueTypeCid(font) => {
                // Önce ToUnicode → Unicode → font cmap yoluyla glyph bul.
                if let Some(unicode) = self.char_to_unicode(font_name, code) {
                    if let Some(path) = font.glyph_path(font.char_to_glyph(unicode)?) {
                        return Some(path);
                    }
                }
                let gid = u16::try_from(code).ok()?;
                font.glyph_path(gid)
            }
            FontData::Cff(font) => {
                // CFF'te GID, karakter kodunun charset karşılığıdır.
                let gid = u16::try_from(code).ok()?;
                let result = font.glyph_outline(gid).ok()?;
                if result.contours.is_empty() {
                    None
                } else {
                    Some(result.contours)
                }
            }
            FontData::Type1(font) => {
                // Type 1: charstring yorumlanır.
                let result = font.glyph_outline(code).ok()?;
                if result.contours.is_empty() {
                    None
                } else {
                    Some(result.contours)
                }
            }
            FontData::Type3(font) => {
                // Type 3: glif içerik akışı yorumlanır.
                font.glyph_path(code)
            }
            _ => None,
        }
    }
}

/// `FontDict`'yi `BTreeMap` olarak temsil etmek için geçici yardımcı.
fn dict_to_map(fd: &FontDict) -> BTreeMap<String, PdfObject> {
    let mut map = BTreeMap::new();
    if let Some(ref base) = fd.base_font {
        map.insert("BaseFont".into(), PdfObject::Name(base.clone()));
    }
    if let Some(ref widths) = fd.widths {
        map.insert(
            "Widths".into(),
            PdfObject::Array(
                widths
                    .iter()
                    .map(|w| PdfObject::Integer(*w as i64))
                    .collect(),
            ),
        );
    }
    if let Some(first) = fd.first_char {
        map.insert("FirstChar".into(), PdfObject::Integer(first as i64));
    }
    if let Some(last) = fd.last_char {
        map.insert("LastChar".into(), PdfObject::Integer(last as i64));
    }
    if let Some(width_spec) = &fd.width_spec {
        map.insert("W".into(), width_spec.clone());
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn true_type_width_conversion() {
        let ttf = TrueTypeFont {
            units_per_em: 1000,
            num_glyphs: 3,
            cmap: BTreeMap::from([(0x41, 1), (0x42, 2)]),
            advances: vec![0, 600, 700],
            ..Default::default()
        };
        let mut engine = FontEngine::new();
        engine.register_font("F1", FontData::TrueType(ttf));

        assert_eq!(engine.char_width_1000("F1", 0x41), Some(600.0));
        assert_eq!(engine.char_width_1000("F1", 0x42), Some(700.0));
        assert_eq!(engine.char_width_1000("F1", 0x43), None);
        assert_eq!(engine.advance_width("F1", 0x41, 10.0), Some(6.0));
    }

    #[test]
    fn dictionary_widths_pass_through() {
        let fd = FontDict {
            subtype: FontSubtype::Type1,
            base_font: Some("Helvetica".into()),
            widths: Some(vec![250, 333]),
            first_char: Some(32),
            ..Default::default()
        };
        let mut engine = FontEngine::new();
        engine.register_font("F1", FontData::Dictionary(fd));

        assert_eq!(engine.char_width_1000("F1", 32), Some(250.0));
        assert_eq!(engine.char_width_1000("F1", 33), Some(333.0));
    }

    #[test]
    fn to_unicode_mapping() {
        let mut cmap = crate::font::cmap::CMap::new();
        cmap.entries = vec![crate::font::cmap::CMapEntry::Char {
            code: 0x41,
            unicode: 0x00E1,
        }];
        let fd = FontDict {
            subtype: FontSubtype::TrueType,
            base_font: Some("F1".into()),
            to_unicode: Some(cmap),
            ..Default::default()
        };
        let mut engine = FontEngine::new();
        engine.register_font("F1", FontData::Dictionary(fd));

        assert_eq!(engine.char_to_unicode("F1", 0x41), Some(0x00E1));
        assert_eq!(engine.char_to_unicode("F1", 0x42), None);
    }

    #[test]
    fn to_unicode_survives_compiled_font_data() {
        let mut cmap = crate::font::cmap::CMap::new();
        cmap.entries = vec![crate::font::cmap::CMapEntry::Char {
            code: 0x41,
            unicode: 0x00E1,
        }];
        let fd = FontDict {
            subtype: FontSubtype::Type0,
            base_font: Some("F0".into()),
            to_unicode: Some(cmap),
            ..Default::default()
        };
        let mut engine = FontEngine::new();
        engine.register_font_from_dict("F0", fd, None).unwrap();
        assert!(matches!(engine.font("F0"), Some(FontData::Type0(_))));
        assert_eq!(engine.char_to_unicode("F0", 0x41), Some(0x00E1));
        assert_eq!(engine.char_to_unicode("F0", 0x42), None);
    }

    #[test]
    fn unknown_font_returns_none() {
        let engine = FontEngine::new();
        assert_eq!(engine.char_width_1000("Yok", 0x41), None);
    }
}
