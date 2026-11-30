//! ToUnicode CMAP (Karakter Eşleme Tablosu) ayrıştırma.
//!
//! PDF'te bir fontun karakter kodlarını Unicode kod noktalarına çeviren
//! `/ToUnicode` akışı CMAP biçiminde saklanır (Bölüm 9.10.2). Bu modül,
//! metin çıkarsaması (text extraction) ve yazı tipi genişlik eşleştirmesi
//! için gerekli olan `beginbfchar` / `beginbfrange` bloklarını çözümler.

use crate::error::{Error, Result};

/// Tek bir CMAP eşleme girişi.
#[derive(Debug, Clone, PartialEq)]
pub enum CMapEntry {
    /// Tek karakter kodu → tek Unicode noktası.
    Char { code: u32, unicode: u32 },

    /// Karakter aralığı → Unicode aralığı veya listedeki değerler.
    ///
    /// `unicode_start` bazıları (`<start> <end> <single>`) için, tek bir
    /// başlangıç Unicode değerini tutar; `unicode_list` ise her karaktere
    /// karşılık gelen listedeki değerleri (`<start> <end> [<...]>`).
    Range {
        start: u32,
        end: u32,
        unicode_start: Option<u32>,
        unicode_list: Option<Vec<u32>>,
    },
}

/// ToUnicode CMAP verisi.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CMap {
    pub entries: Vec<CMapEntry>,
}

impl CMap {
    /// Boş bir CMAP oluşturur.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ham CMAP baytlarını ayrıştırır.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let text =
            std::str::from_utf8(data).map_err(|_| Error::InvalidXref("CMAP UTF-8 değil".into()))?;
        let mut entries = Vec::new();
        let mut in_bfchar = false;
        let mut in_bfrange = false;

        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('%') {
                continue;
            }
            // Bloğa giriş/çıkış kelimeleri satırın herhangi bir yerinde
            // olabilir (ör. `2 beginbfchar`).
            let mut opened_block = false;
            for word in trimmed.split_whitespace() {
                match word {
                    "beginbfchar" => {
                        in_bfchar = true;
                        in_bfrange = false;
                        opened_block = true;
                    }
                    "endbfchar" => {
                        in_bfchar = false;
                        opened_block = true;
                    }
                    "beginbfrange" => {
                        in_bfrange = true;
                        in_bfchar = false;
                        opened_block = true;
                    }
                    "endbfrange" => {
                        in_bfrange = false;
                        opened_block = true;
                    }
                    "endcmap" => return Ok(Self { entries }),
                    _ => {}
                }
                if opened_block {
                    break;
                }
            }
            if opened_block {
                continue;
            }
            if in_bfchar {
                if let Ok(entry) = parse_bfchar_line(trimmed) {
                    entries.push(entry);
                }
            } else if in_bfrange {
                if let Ok(entry) = parse_bfrange_line(trimmed) {
                    entries.push(entry);
                }
            }
        }
        Ok(Self { entries })
    }

    /// Verilen karakter kodunu Unicode kod noktasına eşler; eşleme yoksa
    /// `None` döner (çağıran taraf kodunu olduğu gibi kullanabilir).
    pub fn map(&self, code: u32) -> Option<u32> {
        // Önce tek karakter girdilerine bak.
        for entry in &self.entries {
            match entry {
                CMapEntry::Char { code: c, unicode } if *c == code => return Some(*unicode),
                _ => {}
            }
        }
        // Sonra aralık girdilerine bak (sıralı arama).
        for entry in &self.entries {
            if let CMapEntry::Range {
                start,
                end,
                unicode_start,
                unicode_list,
            } = entry
            {
                if code >= *start && code <= *end {
                    let offset = code - start;
                    if let Some(base) = unicode_start {
                        return Some(base + offset);
                    }
                    if let Some(list) = unicode_list {
                        return list.get(offset as usize).copied();
                    }
                }
            }
        }
        None
    }

    /// Tüm giriş sayısı.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Boş mu?
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// `<HHHH> <UUUU>` şeklindeki tek karakter satırını ayrıştırır.
fn parse_bfchar_line(line: &str) -> Result<CMapEntry> {
    let mut parts = line.split_whitespace();
    let code = hex_u32(
        parts
            .next()
            .ok_or(Error::InvalidXref("CMAP karakter eksik".into()))?,
    )?;
    let unicode = hex_u32(
        parts
            .next()
            .ok_or(Error::InvalidXref("CMAP Unicode eksik".into()))?,
    )?;
    Ok(CMapEntry::Char { code, unicode })
}

/// `<start> <end> [<list>]` veya `<start> <end> <single>` satırını ayrıştırır.
fn parse_bfrange_line(line: &str) -> Result<CMapEntry> {
    let mut parts = line.split_whitespace();
    let start = hex_u32(
        parts
            .next()
            .ok_or(Error::InvalidXref("CMAP aralık başı eksik".into()))?,
    )?;
    let end = hex_u32(
        parts
            .next()
            .ok_or(Error::InvalidXref("CMAP aralık sonu eksik".into()))?,
    )?;
    let third = parts.next();

    if let Some(third) = third {
        if third.starts_with('[') && third.ends_with(']') {
            // Liste biçimi: [<u1><u2>...] veya [<u1> <u2> ...]
            let inner = &third[1..third.len() - 1];
            let inner = inner.replace('>', " ");
            let list: Vec<u32> = inner
                .split_whitespace()
                .map(|s| s.trim_start_matches('<'))
                .filter(|s| !s.is_empty())
                .filter_map(|s| u32::from_str_radix(s, 16).ok())
                .collect();
            if list.len() != (end - start + 1) as usize {
                return Err(Error::InvalidXref("CMAP liste uzunluğu eşleşmiyor".into()));
            }
            Ok(CMapEntry::Range {
                start,
                end,
                unicode_start: None,
                unicode_list: Some(list),
            })
        } else {
            // Tek başlangıç Unicode değeri.
            let unicode_start = hex_u32(third)?;
            Ok(CMapEntry::Range {
                start,
                end,
                unicode_start: Some(unicode_start),
                unicode_list: None,
            })
        }
    } else {
        Err(Error::InvalidXref("CMAP aralık değeri eksik".into()))
    }
}

/// `<HHHH>` biçimindeki onaltılık değeri u32 olarak döndürür.
fn hex_u32(text: &str) -> Result<u32> {
    let cleaned = text.trim_matches(|c: char| c == '<' || c == '>');
    u32::from_str_radix(cleaned, 16)
        .map_err(|_| Error::InvalidXref(format!("geçersiz onaltılık değer: {text}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_cmap(text: &str) -> CMap {
        CMap::parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn parses_bfchar_entries() {
        let cmap = parse_cmap(
            "beginbfchar\n\
             <0041> <0041>\n\
             <0042> <00DF>\n\
             endbfchar\nendcmap\n",
        );
        assert_eq!(cmap.map(0x41), Some(0x41));
        assert_eq!(cmap.map(0x42), Some(0xDF));
        assert_eq!(cmap.map(0x43), None);
    }

    #[test]
    fn parses_single_unicode_range() {
        let cmap = parse_cmap(
            "beginbfrange\n\
             <00C0> <00DF> <00C0>\n\
             endbfrange\nendcmap\n",
        );
        assert_eq!(cmap.map(0xC0), Some(0xC0));
        assert_eq!(cmap.map(0xC1), Some(0xC1));
        assert_eq!(cmap.map(0xDF), Some(0xDF));
        assert_eq!(cmap.map(0xE0), None);
    }

    #[test]
    fn parses_list_range() {
        let cmap = parse_cmap(
            "beginbfrange\n\
             <00E0> <00E2> [<00E0><00E1><00E2>]\n\
             endbfrange\nendcmap\n",
        );
        assert_eq!(cmap.map(0xE0), Some(0xE0));
        assert_eq!(cmap.map(0xE1), Some(0xE1));
        assert_eq!(cmap.map(0xE2), Some(0xE2));
        assert_eq!(cmap.map(0xE3), None);
    }

    #[test]
    fn char_takes_priority_over_range() {
        let cmap = parse_cmap(
            "beginbfchar\n<0041> <00FF>\nendbfchar\n\
             beginbfrange\n<0041> <00ZZ> <0041>\nendbfrange\nendcmap\n",
        );
        // '<00ZZ>' geçersiz onaltılık olduğundan aralık yok sayılır; tek giriş geçerli.
        assert_eq!(cmap.map(0x41), Some(0xFF));
    }

    #[test]
    fn ignores_comments_and_blank_lines() {
        let cmap = parse_cmap(
            "% yorum\n\
             \n\
             beginbfchar\n<0041> <0041>\nendbfchar\nendcmap\n",
        );
        assert_eq!(cmap.len(), 1);
    }

    #[test]
    fn empty_cmap_maps_nothing() {
        let cmap = parse_cmap("endcmap\n");
        assert!(cmap.is_empty());
        assert_eq!(cmap.map(0x41), None);
    }
}
