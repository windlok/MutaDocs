//! CFF (Compact Font Format) temel tabloları.
//!
//! ISO 32000-1 Bölüm 9.7.4.2 (CIDFontType0C) ve OpenType/CFF referansı:
//!
//! - **INDEX** (Bölüm 9.7.2): dizi-tipi veri tablosu.
//! - **DICT** (Bölüm 9.7.2): operatör/operand sözlüğü.
//! - **Charset** (Bölüm 9.7.4.2): GID → Unicode eşleme.

use crate::error::{Error, Result};

/// CFF INDEX tablosu.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Index {
    /// Elemanlar (her biri ham bayt dizisi).
    pub items: Vec<Vec<u8>>,
}

/// CFF INDEX ayrıştırır; `offset` konumundan okur ve bitiş konumunu döndürür.
pub fn parse_index(data: &[u8], offset: usize) -> Result<(Index, usize)> {
    let read_u16 = |pos: usize| -> Result<u16> {
        data.get(pos..pos + 2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .ok_or_else(|| Error::InvalidXref("CFF INDEX: veri kırpılmış".into()))
    };

    let count = read_u16(offset)? as usize;
    if count == 0 {
        return Ok((Index::default(), offset + 2));
    }
    let off_size = *data
        .get(offset + 2)
        .ok_or_else(|| Error::InvalidXref("CFF INDEX: offSize eksik".into()))?
        as usize;
    if !(1..=4).contains(&off_size) {
        return Err(Error::InvalidXref(format!(
            "CFF INDEX: geçersiz offSize {off_size}"
        )));
    }

    // Offset dizisi: (count + 1) adet offSize baytı.
    let offsets_start = offset + 3;
    let offsets_end = offsets_start + (count + 1) * off_size;
    if offsets_end > data.len() {
        return Err(Error::InvalidXref(
            "CFF INDEX: offset dizisi kırpılmış".into(),
        ));
    }

    // CFF'de offset değerleri, offset dizisinin bittiği konumun BİR BAYT
    // ÖNCESİNDEKİ konuma göre 1 tabanlıdır.
    let base = offsets_end - 1;

    let read_offset = |index: usize| -> Result<usize> {
        let start = offsets_start + index * off_size;
        let mut value = 0usize;
        for i in 0..off_size {
            value = (value << 8) | usize::from(data[start + i]);
        }
        Ok(value)
    };

    let mut items = Vec::with_capacity(count);
    for i in 0..count {
        let start = base + read_offset(i)?;
        let end = base + read_offset(i + 1)?;
        if start > end || end > data.len() {
            return Err(Error::InvalidXref(
                "CFF INDEX: eleman sınırları geçersiz".into(),
            ));
        }
        items.push(data[start..end].to_vec());
    }
    // Sonraki tablo, INDEX verisinin BİTİĞİ konumdan başlar.
    let data_len = read_offset(count)?.saturating_sub(read_offset(0)?);
    Ok((Index { items }, offsets_end + data_len))
}

/// CFF DICT: operatör → operand listesi.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dict {
    /// (operatör kodu, operandlar) çiftleri, sıra korunur.
    pub entries: Vec<(i32, Vec<f64>)>,
}

impl Dict {
    /// Verilen operatörün operandlarını döndürür.
    pub fn get(&self, operator: i32) -> Option<&[f64]> {
        self.entries
            .iter()
            .rev()
            .find(|(op, _)| *op == operator)
            .map(|(_, operands)| operands.as_slice())
    }

    /// Verilen operatörün ilk operandı.
    pub fn first(&self, operator: i32) -> Option<f64> {
        self.get(operator).and_then(|o| o.first().copied())
    }
}

/// CFF DICT ayrıştırır.
pub fn parse_dict(data: &[u8]) -> Result<Dict> {
    let mut operands: Vec<f64> = Vec::new();
    let mut entries: Vec<(i32, Vec<f64>)> = Vec::new();
    let mut i = 0usize;

    while i < data.len() {
        let b0 = data[i];
        match b0 {
            0..=21 => {
                // Operatör (0 = çift bayt kaçışı dahil değil, 12 = kaçış).
                let operator = if b0 == 12 {
                    i += 1;
                    let b1 = *data.get(i).ok_or_else(|| {
                        Error::InvalidXref("CFF DICT: kaçış operatörü eksik".into())
                    })?;
                    0x0c00 | i32::from(b1)
                } else {
                    i32::from(b0)
                };
                entries.push((operator, std::mem::take(&mut operands)));
                i += 1;
            }
            28 => {
                // 16-bit tamsayı
                let b = data
                    .get(i + 1..i + 3)
                    .ok_or_else(|| Error::InvalidXref("CFF DICT: 16-bit sayı eksik".into()))?;
                operands.push(f64::from(i16::from_be_bytes([b[0], b[1]])));
                i += 3;
            }
            29 => {
                // 32-bit tamsayı
                let b = data
                    .get(i + 1..i + 5)
                    .ok_or_else(|| Error::InvalidXref("CFF DICT: 32-bit sayı eksik".into()))?;
                operands.push(f64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])));
                i += 5;
            }
            30 => {
                // Gerçek sayı: nibble kodlu, sonlandırıcı 0xf
                let mut value = 0.0f64;
                let mut done = false;
                i += 1;
                while !done {
                    let byte = *data
                        .get(i)
                        .ok_or_else(|| Error::InvalidXref("CFF DICT: gerçek sayı eksik".into()))?;
                    i += 1;
                    for nibble in [byte >> 4, byte & 0x0f] {
                        match nibble {
                            0..=9 => value = value * 10.0 + f64::from(nibble),
                            0xa => value = value * 10.0 + 0.5,
                            0xb => value = value * 10.0 + 0.25,
                            0xc => value = value * 10.0 + 0.125,
                            0xd => value = value * 10.0 + 0.0625,
                            0xe => value *= 10.0,
                            0xf => {
                                done = true;
                                break;
                            }
                            _ => {}
                        }
                    }
                }
                operands.push(value);
            }
            32..=246 => {
                operands.push(f64::from(b0) - 139.0);
                i += 1;
            }
            247..=250 => {
                operands.push(f64::from(b0) - 247.0 + 108.0);
                i += 1;
            }
            251..=254 => {
                operands.push(-(f64::from(b0) - 251.0) - 108.0);
                i += 1;
            }
            22..=27 | 31..=254 => {
                // 255 = sabit, 28/29/30 yukarıda ele alındı; 22-27, 31-254
                // geçersiz operatör aralığıdır.
                return Err(Error::InvalidXref(format!("CFF DICT: geçersiz bayt {b0}")));
            }
            255 => {
                // 16.16 sabit nokta
                let b = data
                    .get(i + 1..i + 5)
                    .ok_or_else(|| Error::InvalidXref("CFF DICT: sabit nokta eksik".into()))?;
                let raw = i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                operands.push(f64::from(raw) / 65536.0);
                i += 5;
            }
        }
    }

    Ok(Dict { entries })
}

/// CFF Charset: GID → Unicode kod noktası.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Charset {
    /// GID → Unicode (SID) eşlemesi; 0 = .notdef.
    pub sids: Vec<u16>,
}

impl Charset {
    /// Belirli bir GID'in Unicode değerini döndürür.
    pub fn unicode_for_gid(&self, gid: u16) -> Option<u32> {
        self.sids
            .get(gid as usize)
            .copied()
            .filter(|sid| *sid != 0)
            .map(|sid| sid as u32)
    }
}

/// CFF Charset ayrıştırır (format 0, 1 ve 2).
pub fn parse_charset(
    data: &[u8],
    offset: usize,
    n_glyphs: u16,
    strings: &[Vec<u8>],
) -> Result<Charset> {
    let format = *data
        .get(offset)
        .ok_or_else(|| Error::InvalidXref("CFF charset: format eksik".into()))?;

    let mut sids: Vec<u16> = vec![0]; // .notdef
    let mut pos = offset + 1;

    match format {
        0 => {
            for _ in 1..n_glyphs {
                let b = data
                    .get(pos..pos + 2)
                    .ok_or_else(|| Error::InvalidXref("CFF charset: SID eksik".into()))?;
                sids.push(u16::from_be_bytes([b[0], b[1]]));
                pos += 2;
            }
        }
        1 | 2 => {
            let mut gid = 1u16;
            while gid < n_glyphs {
                let first = u16::from_be_bytes([
                    *data
                        .get(pos)
                        .ok_or_else(|| Error::InvalidXref("CFF charset: veri kırpılmış".into()))?,
                    *data
                        .get(pos + 1)
                        .ok_or_else(|| Error::InvalidXref("CFF charset: veri kırpılmış".into()))?,
                ]);
                if format == 1 {
                    let n_left =
                        u16::from(*data.get(pos + 2).ok_or_else(|| {
                            Error::InvalidXref("CFF charset: veri kırpılmış".into())
                        })?);
                    for k in 0..=n_left {
                        if gid >= n_glyphs {
                            break;
                        }
                        sids.push(first + k);
                        gid += 1;
                    }
                    pos += 3;
                } else {
                    let b = data
                        .get(pos..pos + 3)
                        .ok_or_else(|| Error::InvalidXref("CFF charset: veri kırpılmış".into()))?;
                    let n_left = u16::from_be_bytes([b[0], b[1]]);
                    sids.push(first);
                    gid += 1;
                    for k in 0..n_left {
                        if gid >= n_glyphs {
                            break;
                        }
                        let b = data
                            .get(pos + 3 + (k as usize) * 2..pos + 5 + (k as usize) * 2)
                            .ok_or_else(|| {
                                Error::InvalidXref("CFF charset: veri kırpılmış".into())
                            })?;
                        sids.push(u16::from_be_bytes([b[0], b[1]]));
                        gid += 1;
                    }
                    pos += 3 + (n_left as usize) * 2;
                }
            }
        }
        other => {
            return Err(Error::InvalidXref(format!(
                "CFF charset: desteklenmeyen format {other}"
            )))
        }
    }

    // SIDs 391 ve üzeri Unicode String alanıdır; ham SID olarak saklanır ve
    // çağıran taraf yorumlar.
    let _ = strings;
    Ok(Charset { sids })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_index_with_two_items() {
        // count=2, offSize=1, offsets=[1,3,6]
        // CFF'de offset'ler offset dizisinin bittiği konumun bir bayt öncesine
        // göre 1 tabanlıdır: base = offsets_end - 1 = 5
        // → item0 = data[6..8] ("ab"), item1 = data[8..11] ("cde")
        let data = [0u8, 2, 1, 1, 3, 6, b'a', b'b', b'c', b'd', b'e', b'f'];
        let (index, end) = parse_index(&data, 0).unwrap();
        assert_eq!(index.items.len(), 2);
        assert_eq!(index.items[0], b"ab".to_vec());
        assert_eq!(index.items[1], b"cde".to_vec());
        // Dönüş konumu, INDEX verisinin bitiğidir (veri 6..11).
        assert_eq!(end, 11);
    }

    #[test]
    fn parses_empty_index() {
        let data = [0u8, 0];
        let (index, end) = parse_index(&data, 0).unwrap();
        assert!(index.items.is_empty());
        assert_eq!(end, 2);
    }

    #[test]
    fn parses_dict_operators_and_operands() {
        // 28 0x01 0x87 → 391 (16-bit); 17 → CharStrings
        // 141 → 2 (küçük tamsayı); 12 6 → CharstringType
        let data = [28u8, 0x01, 0x87, 17, 141, 12, 6];
        let dict = parse_dict(&data).unwrap();
        assert_eq!(dict.get(17), Some(&[391.0][..]));
        assert_eq!(dict.get(0x0c06), Some(&[2.0][..]));
    }

    #[test]
    fn parses_dict_small_integer_operands() {
        // 247 → 108; 251 → -108
        let data = [247u8, 251, 17];
        let dict = parse_dict(&data).unwrap();
        assert_eq!(dict.get(17), Some(&[108.0, -108.0][..]));
    }

    #[test]
    fn parses_dict_real_number() {
        // 30 0xAF → 0.5; 17 → CharStrings
        let data = [30u8, 0xAF, 17];
        let dict = parse_dict(&data).unwrap();
        assert_eq!(dict.get(17), Some(&[0.5][..]));
    }

    #[test]
    fn parses_charset_format_zero() {
        // format 0, 2 SID: 0x0001, 0x0041
        let data = [0u8, 0x00, 0x01, 0x00, 0x41];
        let charset = parse_charset(&data, 0, 3, &[]).unwrap();
        assert_eq!(charset.sids, vec![0, 1, 65]);
        assert_eq!(charset.unicode_for_gid(1), Some(1));
        assert_eq!(charset.unicode_for_gid(0), None);
    }
}
