//! XRef çözümleme: PDF dosyasındaki nesne konumlarını haritalar.
//!
//! PDF 1.4 ve öncesinde xref, `xref ... trailer` kelime gruplarından oluşan
//! klasik bir tablo olarak saklanır. PDF 1.5 ile birlikte nesnelerin kendisini
//! içinde barındıran sıkıştırılmış bir stream olarak üretilen **xref stream**
//! biçimi eklendi.
//!
//! Bu modül her iki biçimi de okur, trailer'ı çeker ve `/Prev` zinciri boyunca
//! geriye doğru ilerleyerek artımsal güncellemeleri (incremental updates)
//! birleştirir.

use std::collections::{BTreeMap, HashSet};

use crate::error::{Error, Result};
use crate::filters::decode::{DecodeParams, Filter};
use crate::lexer::Token;
use crate::object::PdfObject;
use crate::parser::Parser;

/// Tek bir xref girişi. XRef tablosunda üç olası durum vardır:
/// boş (free) kayıt, doğrudan dosya konumu, veya sıkıştırılmış stream.
#[derive(Debug, Clone, PartialEq)]
pub enum XRefEntry {
    /// Serbest kayıt (`f`); nesne geçersizdir.
    Free,

    /// Ana dosyadaki doğrudan nesne. `offset` bayt cinsindendir.
    InFile {
        /// Nesnenin bulunduğu bayt konumu.
        offset: u64,
        /// Kaydın üretim (generation) numarası.
        gen: u16,
    },

    /// Sıkıştırılmış xref stream'i içinde bulunan nesne.
    Compressed {
        /// Nesneleri içeren stream'in kendisi (obj numarası).
        stream_obj: u32,
        /// Nesnenin o stream içindeki dizini.
        index: u32,
    },
}

/// Çözümlenmiş xref tablosu ve trailer bilgisi.
#[derive(Debug, Clone, Default)]
pub struct XRefTable {
    /// Nesne numarasından xref girişine harita.
    pub entries: BTreeMap<u32, XRefEntry>,

    /// Trailer sözlüğü (`Root`, `Size`, `Prev`, `Encrypt`, ...).
    pub trailer: BTreeMap<String, PdfObject>,
}

impl XRefTable {
    /// Boş bir xref tablosu oluşturur.
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            trailer: BTreeMap::new(),
        }
    }
}

/// `data` içindeki bir PDF dosyası için tam xref tablosunu üretir.
///
/// `startxref` değeri bulunur, o konumdan başlayarak `/Prev` zinciri takip
/// edilir ve tüm nesneler birleştirilir. Artımsal güncellemede yeni kayıtlar
/// eskiyi geçersiz kılar; bu yüzden zaten mevcut olan anahtarlar ezilmez.
pub fn parse_xref_chain(data: &[u8]) -> Result<XRefTable> {
    validate_pdf_structure(data)?;
    let start = find_startxref(data)?;
    let mut merged = XRefTable::new();
    let mut seen = HashSet::new();
    let mut current = Some(start);

    while let Some(offset) = current {
        if !seen.insert(offset) {
            return Err(Error::InvalidXref("xref /Prev döngüsü bulundu".into()));
        }
        let (table, prev) = parse_xref_at(data, offset)?;

        for (number, entry) in table.entries {
            merged.entries.entry(number).or_insert(entry);
        }
        if merged.trailer.is_empty() {
            merged.trailer = table.trailer;
        }
        current = prev;
    }

    if merged.entries.is_empty() {
        return Err(Error::InvalidXref("xref tablosu boş".into()));
    }
    Ok(merged)
}

/// Dosyanın sonundan geriye doğru tarayarak `startxref` değerini bulur.
fn find_startxref(data: &[u8]) -> Result<u64> {
    let needle = b"startxref";
    if data.len() < needle.len() {
        return Err(Error::InvalidXref("dosya çok kısa".into()));
    }
    let last = data.len() - needle.len();
    let mut i = last;
    loop {
        if &data[i..i + needle.len()] == needle {
            let mut parser = Parser::new(data);
            parser.lexer.pos = i + needle.len();
            if let Ok(Token::Integer(value)) = parser.lexer.read_token() {
                if value >= 0 {
                    return Ok(value as u64);
                }
            }
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    Err(Error::InvalidXref("startxref bulunamadı".into()))
}

/// `offset` konumundaki xref öbeğini (tablo veya stream) çözümler.
///
/// Dönüş değeri, tablo ve varsa `/Prev` konumunu içerir.
fn parse_xref_at(data: &[u8], offset: u64) -> Result<(XRefTable, Option<u64>)> {
    let offset = usize::try_from(offset)
        .map_err(|_| Error::InvalidXref("xref konumu adreslenemiyor".into()))?;
    if offset >= data.len() {
        return Err(Error::InvalidXref("xref konumu dosya dışında".into()));
    }
    let mut parser = Parser::new(data);
    parser.lexer.pos = offset;

    match parser.lexer.read_token()? {
        Token::Keyword(keyword) if keyword == b"xref" => {
            let table = parse_xref_table(&mut parser)?;
            let prev = trailer_prev(&table);
            Ok((table, prev))
        }
        Token::Integer(object_number) if (0..=u32::MAX as i64).contains(&object_number) => {
            let _object_number = object_number as u32;
            let _generation = match parser.lexer.read_token()? {
                Token::Integer(value) if (0..=u16::MAX as i64).contains(&value) => value as u16,
                _ => return Err(Error::InvalidXref("xref stream üretimi geçersiz".into())),
            };
            match parser.lexer.read_token()? {
                Token::Keyword(keyword) if keyword == b"obj" => {}
                _ => return Err(Error::InvalidXref("xref stream obj eksik".into())),
            }

            let object = parser.parse_object()?;
            let dict = object
                .as_dict()
                .ok_or_else(|| Error::InvalidXref("xref stream sözlüğü eksik".into()))?;

            let mark = parser.lexer.mark();
            match parser.lexer.read_token()? {
                Token::Keyword(keyword) if keyword == b"stream" => {
                    let raw_stream_data = read_stream_data(data, &mut parser, dict, None)?;
                    eprintln!(
                        "XREF read_stream_data len={} dict_length={:?}",
                        raw_stream_data.len(),
                        dict.get("Length")
                    );
                    match parser.lexer.read_token()? {
                        Token::Keyword(keyword) if keyword == b"endstream" => {}
                        _ => return Err(Error::InvalidXref("xref stream endstream eksik".into())),
                    }
                    match parser.lexer.read_token()? {
                        Token::Keyword(keyword) if keyword == b"endobj" => {}
                        _ => return Err(Error::InvalidXref("xref stream endobj eksik".into())),
                    }
                    let filters = match dict.get("Filter") {
                        Some(PdfObject::Name(name)) => vec![Filter::from_name(name)],
                        Some(PdfObject::Array(arr)) => arr
                            .iter()
                            .filter_map(|value| value.as_name().map(Filter::from_name))
                            .collect(),
                        _ => Vec::new(),
                    };
                    let stream_data = if filters.is_empty() {
                        raw_stream_data
                    } else {
                        let mut params =
                            crate::document::decode_params_for_filters(dict, filters.len());
                        // XRef stream satırları /W genişliklerinin toplamı kadar
                        // bayttır; /DecodeParms'taki Columns değeri hatalı olabilir.
                        let columns = dict
                            .get("W")
                            .and_then(PdfObject::as_array)
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(PdfObject::as_int)
                                    .map(|v| v as usize)
                                    .sum()
                            })
                            .unwrap_or(0) as u32;
                        for param in &mut params {
                            let param = param.get_or_insert_with(DecodeParams::default);
                            param.columns = columns;
                            param.colors = 1;
                            param.bits_per_component = 8;
                        }
                        Filter::decode_chain_with_params(&raw_stream_data, &filters, &params)?
                    };
                    let mut table = parse_xref_stream(dict.clone(), stream_data)?;
                    // XRef stream kendi sözlüğünü trailer olarak kullanır.
                    table.trailer = dict.clone();
                    let prev = trailer_prev(&table);
                    Ok((table, prev))
                }
                _ => {
                    parser.lexer.reset(mark);
                    Err(Error::InvalidXref("xref stream içeriği eksik".into()))
                }
            }
        }
        _ => Err(Error::InvalidXref("xref başlangıcı geçersiz".into())),
    }
}

/// Trailer sözlüğünden `/Prev` değerini (varsa) çıkarır.
fn trailer_prev(table: &XRefTable) -> Option<u64> {
    table
        .trailer
        .get("Prev")
        .and_then(|value| value.as_int())
        .and_then(|value| u64::try_from(value).ok())
}

/// Klasik `xref ... trailer` bloğunu okur.
fn parse_xref_table(parser: &mut Parser) -> Result<XRefTable> {
    let mut table = XRefTable::new();
    loop {
        match parser.lexer.peek_token()? {
            Token::Keyword(keyword) if keyword == b"trailer" => {
                parser.lexer.read_token()?;
                let trailer = parser.parse_object()?;
                if let Some(dict) = trailer.as_dict() {
                    table.trailer = dict.clone();
                }
                return Ok(table);
            }
            Token::Integer(_) => parse_xref_subsection(parser, &mut table)?,
            Token::Eof => return Err(Error::Eof),
            _ => {
                return Err(Error::InvalidXref(
                    "xref içinde beklenmeyen belirteç".into(),
                ))
            }
        }
    }
}

/// Tek bir xref alt bölümünü (`baslangic sayi` ve ardından kayıtlar) okur.
fn parse_xref_subsection(parser: &mut Parser, table: &mut XRefTable) -> Result<()> {
    let start = match parser.lexer.read_token()? {
        Token::Integer(value) if value >= 0 => value as u32,
        _ => return Err(Error::InvalidXref("alt bölüm başlangıcı geçersiz".into())),
    };
    let count = match parser.lexer.read_token()? {
        Token::Integer(value) if value >= 0 => value as usize,
        _ => return Err(Error::InvalidXref("alt bölüm sayısı geçersiz".into())),
    };

    for i in 0..count {
        let offset = match parser.lexer.read_token()? {
            Token::Integer(value) if value >= 0 => value as u64,
            _ => return Err(Error::InvalidXref("xref konumu geçersiz".into())),
        };
        let generation = match parser.lexer.read_token()? {
            Token::Integer(value) if (0..=u16::MAX as i64).contains(&value) => value as u16,
            _ => return Err(Error::InvalidXref("xref üretimi geçersiz".into())),
        };
        let kind = match parser.lexer.read_token()? {
            Token::Keyword(keyword) => keyword,
            _ => return Err(Error::InvalidXref("xref türü geçersiz".into())),
        };

        let entry = match kind.as_slice() {
            b"f" => XRefEntry::Free,
            b"n" => XRefEntry::InFile {
                offset,
                gen: generation,
            },
            _ => return Err(Error::InvalidXref("bilinmeyen xref türü".into())),
        };
        let number = start
            .checked_add(i as u32)
            .ok_or_else(|| Error::InvalidXref("xref nesne numarası taşması".into()))?;
        table.entries.insert(number, entry);
    }
    Ok(())
}

/// XRef stream ham verisini `/W` genişliklerine ve `/Index` çiftlerine göre çözer.
fn parse_xref_stream(dict: BTreeMap<String, PdfObject>, data: Vec<u8>) -> Result<XRefTable> {
    let widths: Vec<usize> = match dict.get("W") {
        Some(PdfObject::Array(items)) => items
            .iter()
            .map(|value| value.as_int().unwrap_or(0).max(0) as usize)
            .collect(),
        _ => return Err(Error::InvalidXref("xref stream /W eksik".into())),
    };
    if widths.is_empty() || widths.len() > 4 {
        return Err(Error::InvalidXref("xref stream /W geçersiz".into()));
    }

    let size =
        dict.get("Size")
            .and_then(|value| value.as_int())
            .filter(|value| *value >= 0)
            .ok_or_else(|| Error::InvalidXref("xref stream /Size geçersiz".into()))? as u32;
    let index: Vec<u32> = match dict.get("Index") {
        Some(PdfObject::Array(items)) => items
            .iter()
            .map(|value| {
                value
                    .as_int()
                    .filter(|number| *number >= 0)
                    .ok_or_else(|| Error::InvalidXref("xref stream /Index geçersiz".into()))
                    .map(|number| number as u32)
            })
            .collect::<Result<Vec<_>>>()?,
        _ => vec![0, size],
    };

    let mut table = XRefTable::new();
    table.trailer = dict;
    let mut pos = 0usize;

    for pair in index.chunks(2) {
        if pair.len() != 2 {
            return Err(Error::InvalidXref(
                "xref stream /Index eksik çift içeriyor".into(),
            ));
        }
        let start = pair[0];
        let count = pair[1];

        for i in 0..count {
            let mut fields = [0u64; 4];
            for (field, width) in fields.iter_mut().zip(widths.iter()) {
                if *width == 0 {
                    continue;
                }
                if pos + *width > data.len() {
                    return Err(Error::InvalidXref("xref stream verisi kırpılmış".into()));
                }
                let mut value = 0u64;
                for byte in &data[pos..pos + *width] {
                    value = (value << 8) | *byte as u64;
                }
                pos += *width;
                *field = value;
            }

            let entry_type = if widths[0] == 0 { 1 } else { fields[0] };
            let entry = match entry_type {
                0 => XRefEntry::Free,
                1 => XRefEntry::InFile {
                    offset: fields[1],
                    gen: u16::try_from(fields[2])
                        .map_err(|_| Error::InvalidXref("xref nesil numarası çok büyük".into()))?,
                },
                2 => XRefEntry::Compressed {
                    stream_obj: fields[1] as u32,
                    index: fields[2] as u32,
                },
                _ => return Err(Error::InvalidXref("xref stream türü geçersiz".into())),
            };
            let number = start
                .checked_add(i)
                .ok_or_else(|| Error::InvalidXref("xref stream nesne numarası taşması".into()))?;
            table.entries.insert(number, entry);
        }
    }
    Ok(table)
}

/// `stream` anahtar kelimesini takip eden ham içeriği okur.
///
/// `/Length` doğrudan bir tamsayıysa kullanılır; aksi hâlde (dolaylı referans
/// gibi) `endstream` imlecine kadar geriye doğru arama yapılır.
pub(crate) fn read_stream_data(
    data: &[u8],
    parser: &mut Parser,
    dict: &BTreeMap<String, PdfObject>,
    resolved_length: Option<usize>,
) -> Result<Vec<u8>> {
    // `stream` anahtar kelimesini hemen takip eden tek EOL'u atla.
    match parser.lexer.peek_byte() {
        Some(b'\r') => {
            parser.lexer.pos += 1;
            if parser.lexer.peek_byte() == Some(b'\n') {
                parser.lexer.pos += 1;
            }
        }
        Some(b'\n') => parser.lexer.pos += 1,
        _ => {}
    }

    let start = parser.lexer.pos;
    let length = match resolved_length {
        Some(length) => Some(length),
        None => match dict.get("Length") {
            Some(PdfObject::Integer(value)) if *value >= 0 => Some(*value as usize),
            _ => None,
        },
    };

    match length {
        Some(length) => {
            let end = start.saturating_add(length);
            if end > data.len() {
                return Err(Error::InvalidXref("stream uzunluğu dosya dışında".into()));
            }

            let out = data[start..end].to_vec();
            parser.lexer.pos = end;
            Ok(out)
        }
        None => {
            let mut i = start;
            while i + b"endstream".len() <= data.len() {
                if &data[i..i + b"endstream".len()] == b"endstream" {
                    let out = data[start..i].to_vec();
                    parser.lexer.pos = i;
                    return Ok(out);
                }
                i += 1;
            }
            Err(Error::Eof)
        }
    }
}

fn validate_pdf_structure(data: &[u8]) -> Result<()> {
    let header_end = data.len().min(1024);
    let has_header = data[..header_end].windows(8).any(|window| {
        window[..5] == *b"%PDF-"
            && window[5].is_ascii_digit()
            && window[6] == b'.'
            && window[7].is_ascii_digit()
    });
    if !has_header {
        return Err(Error::InvalidPdf("PDF-1.x başlığı bulunamadı".into()));
    }

    let eof_start = data.len().saturating_sub(1024);
    let eof = data[eof_start..]
        .windows(5)
        .rposition(|window| window == b"%%EOF")
        .map(|position| eof_start + position)
        .ok_or_else(|| Error::InvalidPdf("%%EOF sonlandırıcısı bulunamadı".into()))?;
    if data[eof + 5..]
        .iter()
        .any(|byte| !byte.is_ascii_whitespace())
    {
        return Err(Error::InvalidPdf(
            "%%EOF sonrasında geçersiz veri var".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_classic_xref_subsection() {
        let mut parser = Parser::new(b"0 2\n0000000000 65535 f \n0000000009 00000 n \n".as_slice());
        let mut table = XRefTable::new();
        parse_xref_subsection(&mut parser, &mut table).unwrap();
        assert_eq!(table.entries.get(&0), Some(&XRefEntry::Free));
        assert_eq!(
            table.entries.get(&1),
            Some(&XRefEntry::InFile { offset: 9, gen: 0 })
        );
    }

    #[test]
    fn parses_xref_stream() {
        let dict = BTreeMap::from([
            (
                "W".to_string(),
                PdfObject::Array(vec![
                    PdfObject::Integer(1),
                    PdfObject::Integer(2),
                    PdfObject::Integer(1),
                ]),
            ),
            ("Size".to_string(), PdfObject::Integer(2)),
            (
                "Index".to_string(),
                PdfObject::Array(vec![PdfObject::Integer(0), PdfObject::Integer(2)]),
            ),
        ]);
        // entry0: 0 0 0 (free); entry1: 1 0x0009 0 (in-file offset 9)
        let data = vec![0u8, 0, 0, 0u8, 1, 0, 9, 0];
        let table = parse_xref_stream(dict, data).unwrap();
        assert_eq!(table.entries.get(&0), Some(&XRefEntry::Free));
        assert_eq!(
            table.entries.get(&1),
            Some(&XRefEntry::InFile { offset: 9, gen: 0 })
        );
    }

    #[test]
    fn zero_type_width_defaults_to_in_file() {
        let dict = BTreeMap::from([
            (
                "W".to_string(),
                PdfObject::Array(vec![
                    PdfObject::Integer(0),
                    PdfObject::Integer(2),
                    PdfObject::Integer(1),
                ]),
            ),
            ("Size".to_string(), PdfObject::Integer(1)),
        ]);
        let table = parse_xref_stream(dict, vec![0, 9, 0]).unwrap();
        assert_eq!(
            table.entries.get(&0),
            Some(&XRefEntry::InFile { offset: 9, gen: 0 })
        );
    }
}
