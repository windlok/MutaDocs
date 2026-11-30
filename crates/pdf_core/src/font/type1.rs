//! Type 1 yazı tipi ayrıştırma ve charstring yorumlayıcısı.
//!
//! ISO 32000-1 Bölüm 9.6.1'de tanımlanan Type 1 fontları, ASCII veya PFB
//! (ikili) biçimindeki bir font programı ile gelir. Font programının iki
//! bölümü vardır:
//!
//! 1. **Net (şifresiz) bölüm** — `/FontMatrix`, `/Encoding` gibi tanımlar.
//! 2. **Şifreli bölüm** — `eexec` ile başlar, `eexec` anahtarıyla RC4 ile
//!    şifrelenir ve `dup 101 /Private ... /CharStrings` gibi ikili tanımlar
//!    içerir. Bu bölümdeki `/lenIV` (varsayılan 4) kadar bayt atılır, sonra
//!    R (256) kez RC4 uygulanır.
//!
//! Bu modül:
//!
//! - `eexec` bölümünü çözer (`decrypt_eexec`)
//! - `/CharStrings` sözlüğünü ve `/Subrs` alt yordamlarını bulur
//! - Type 1 charstring'lerini yorumlayıp kontur üretir
//!
//! Type 1 charstring operatörleri (Adobe Type 1 Font Format, Bölüm 7):
//!
//! | Kod | Operatör | Anlam |
//! |-----|----------|--------|
//! | 13 | `hstem` | yatay stem (genişlik + kontur) |
//! | 9 | `closepath` | alt yolu kapat |
//! | 1 | `hlineto` | yatay çizgi |
//! | 3 | `vlineto` | dikey çizgi |
//! | 5 | `rrlineto` | göreli çizgiler |
//! | 8 | `rrcurveto` | göreli kübik eğriler |
//! | 10 | `callsubr` | yerel alt yordam çağrısı |
//! | 11 | `return` | alt yordamdan dön |
//! | 14 | `endchar` | karakteri bitir |
//! | 12 0 | `dotsection` | nokta bölümü |
//! | 12 1 | `vstem3` | dikey stem |
//! | 12 2 | `hstem3` | yatay stem |
//! | 12 6 | `seac` | aksanlı karakter |
//! | 12 7 | `sbw` | yatay stem + genişlik |
//! | 12 12 | `div` | bölme |
//! | 12 16 | `callothersubr` | diğer alt yordam |
//! | 12 17 | `pop` | yığından at |
//! | 12 33 | `setcurrentpoint` | mevcut noktayı ayarla |

use std::collections::BTreeMap;

use crate::content::path::PathSegment;
use crate::error::{Error, Result};

/// Type 1 charstring yorumlayıcısının ürettiği sonuç.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CharStringResult {
    /// Üretilen kontürler (her biri segment listesi).
    pub contours: Vec<Vec<PathSegment>>,
    /// `seac` için: (base, accent) karakter kodları.
    pub seac: Option<(i32, i32)>,
    /// `seac` için: Unicode aksan karakteri.
    pub seac_unicode: Option<u32>,
    /// Karakter genişliği (1/1000 em).
    pub width: Option<f64>,
}

/// Type 1 font programı ve temel özellikleri.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Type1Font {
    /// Ham font programı baytları (ASCII veya PFB).
    pub raw: Vec<u8>,

    /// Font adı (`/FontName`).
    pub font_name: Option<String>,

    /// Font matrisi (`[a b c d e f]`).
    pub font_matrix: Option<[f64; 6]>,

    /// Font sınırlayıcı kutusu.
    pub font_bbox: Option<[f64; 4]>,

    /// PDF font sözlüğünden gelen genişlikler.
    pub widths: Vec<u16>,
    /// PDF font sözlüğünden gelen `FirstChar`.
    pub first_char: u32,

    /// `/CharStrings` sözlüğü: isim → charstring baytları.
    pub char_strings: BTreeMap<String, Vec<u8>>,

    /// `/Subrs` alt yordamları: indeks → charstring baytları.
    pub subrs: BTreeMap<i32, Vec<u8>>,

    /// `eexec` bölümünden çözülen özel prosedürler (`/OtherSubrs` dahil).
    pub other_subrs: BTreeMap<i32, Vec<u8>>,

    /// `/Encoding` sözlüğü: isim → karakter kodu.
    pub encoding: BTreeMap<String, i32>,
}

impl Type1Font {
    /// Type 1 font programını ayrıştırır.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut font = Self {
            raw: data.to_vec(),
            ..Default::default()
        };

        // PFB ise başlık baytlarını atlayıp ASCII bölümüne geç.
        let (ascii_start, binary_start) = if data.len() >= 2 && data[0] == 0x80 && data[1] == 0x01 {
            (
                find_ascii_after_pfb_header(data)?,
                find_pfb_binary_start(data)?,
            )
        } else {
            (0, 0)
        };

        let text = std::str::from_utf8(&data[ascii_start..])
            .map_err(|_| Error::InvalidXref("Type 1 program UTF-8 değil".into()))?;

        font.font_name = extract_font_name(text);
        font.font_matrix = extract_font_matrix(text);
        font.font_bbox = extract_font_bbox(text);
        font.encoding = extract_encoding(text);

        // Şifreli bölüm: `eexec` anahtar kelimesinden sonrası.
        if let Some(eexec_pos) = find_token(text, "eexec") {
            let encrypted = &data[ascii_start + eexec_pos + "eexec".len()..];
            // ASCII bölümde `eexec` sonrası genellikle 4 boşluk + newline gelir.
            let skip = encrypted
                .iter()
                .position(|b| !b.is_ascii_whitespace())
                .unwrap_or(encrypted.len());
            let encrypted = &encrypted[skip..];
            if let Some(decrypted) = decrypt_eexec(encrypted) {
                font.parse_encrypted_section(&decrypted);
            }
        } else if binary_start > 0 {
            // PFB: şifreli bölüm doğrudan binary segment'te olabilir.
            if let Some(decrypted) = decrypt_eexec(&data[binary_start..]) {
                font.parse_encrypted_section(&decrypted);
            }
        }

        Ok(font)
    }

    /// Çözülmüş şifreli bölümden `/CharStrings`, `/Subrs` ve `/OtherSubrs` okur.
    fn parse_encrypted_section(&mut self, data: &[u8]) {
        // Şifreli bölüm PostScript benzeri ikili tanımlar içerir.
        // `/CharStrings` sözlüğünü bulmak için `dup`/`begin` kalıpları taranır.
        if let Some(section) = find_plain_subdict(data, "CharStrings") {
            self.char_strings = parse_charstrings_dict(section);
        }
        if let Some(section) = find_plain_subdict(data, "Subrs") {
            self.subrs = parse_subrs_dict(section);
        }
        if let Some(section) = find_plain_subdict(data, "OtherSubrs") {
            self.other_subrs = parse_subrs_dict(section);
        }
    }

    /// Karakter genişliğini döndürür.
    pub fn char_width(&self, code: u32) -> Option<u16> {
        code.checked_sub(self.first_char)
            .and_then(|index| self.widths.get(index as usize).copied())
    }

    /// Karakter kodunu glyph adına eşler (`/Encoding` ve standart adlar).
    pub fn glyph_name(&self, code: u32) -> Option<String> {
        self.encoding
            .iter()
            .find(|(_, value)| **value == code as i32)
            .map(|(name, _)| name.clone())
    }

    /// Bir karakterin kontürünü üretir.
    ///
    /// `code` karakter kodu; `/Encoding` ile glyph adına eşlenir, ardından
    /// ilgili charstring çalıştırılır.
    pub fn glyph_outline(&self, code: u32) -> Result<CharStringResult> {
        let name = self
            .glyph_name(code)
            .or_else(|| standard_glyph_name(code))
            .ok_or_else(|| Error::Other(format!("Type 1: glyph bulunamadı ({code})")))?;
        let char_string = self
            .char_strings
            .get(&name)
            .ok_or_else(|| Error::Other(format!("Type 1: charstring yok ({name})")))?;
        let mut interpreter = Type1Interpreter::new(&self.subrs, &self.other_subrs);
        interpreter.run(char_string)
    }
}

/// `eexec` şifreli bölümünü çözer.
///
/// Anahtar: `eexec` ASCII kodunun (0x65) ilk 5 kez RC4 ile karıştırılmasıyla
/// elde edilir. Şifreli veri R (256) kez RC4 ile çözülür.
pub fn decrypt_eexec(data: &[u8]) -> Option<Vec<u8>> {
    const R: u8 = 4;
    let key: u8 = 0x65u8.wrapping_mul(2).wrapping_add(R).wrapping_mul(3);
    let key = [key];
    let decrypted = rc4_crypt(&key, data);
    if decrypted.is_empty() {
        None
    } else {
        Some(decrypted)
    }
}

/// RC4 şifreleme/çözme.
fn rc4_crypt(key: &[u8], data: &[u8]) -> Vec<u8> {
    if key.is_empty() {
        return data.to_vec();
    }
    let mut s = [0u8; 256];
    for (index, slot) in s.iter_mut().enumerate() {
        *slot = index as u8;
    }
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + usize::from(s[i]) + usize::from(key[i % key.len()])) % 256;
        s.swap(i, j);
    }
    let mut i = 0usize;
    j = 0;
    let mut out = Vec::with_capacity(data.len());
    for &byte in data {
        i = (i + 1) % 256;
        j = (j + usize::from(s[i])) % 256;
        s.swap(i, j);
        let k = s[(usize::from(s[i]) + usize::from(s[j])) % 256];
        out.push(byte ^ k);
    }
    out
}

/// Type 1 charstring yorumlayıcısı.
pub struct Type1Interpreter<'a> {
    subrs: &'a BTreeMap<i32, Vec<u8>>,
    other_subrs: &'a BTreeMap<i32, Vec<u8>>,
    stack: Vec<f64>,
    x: f64,
    y: f64,
    contour: Vec<PathSegment>,
    contours: Vec<Vec<PathSegment>>,
    width: Option<f64>,
    seac: Option<(i32, i32)>,
    seac_unicode: Option<u32>,
    call_depth: usize,
    flex_points: Vec<f64>,
    in_flex: bool,
    /// `callothersubr` sonrası `pop` ile alınan değerler.
    othersubr_stack: Vec<f64>,
}

impl<'a> Type1Interpreter<'a> {
    pub fn new(subrs: &'a BTreeMap<i32, Vec<u8>>, other_subrs: &'a BTreeMap<i32, Vec<u8>>) -> Self {
        Self {
            subrs,
            other_subrs,
            stack: Vec::new(),
            x: 0.0,
            y: 0.0,
            contour: Vec::new(),
            contours: Vec::new(),
            width: None,
            seac: None,
            seac_unicode: None,
            call_depth: 0,
            flex_points: Vec::new(),
            in_flex: false,
            othersubr_stack: Vec::new(),
        }
    }

    /// Bir charstring'i çalıştırır.
    pub fn run(&mut self, code: &[u8]) -> Result<CharStringResult> {
        self.execute(code, false)?;
        if !self.contour.is_empty() {
            self.contours.push(std::mem::take(&mut self.contour));
        }
        Ok(CharStringResult {
            contours: self.contours.clone(),
            seac: self.seac,
            seac_unicode: self.seac_unicode,
            width: self.width,
        })
    }

    /// Charstring'i yürütür.
    fn execute(&mut self, code: &[u8], in_subroutine: bool) -> Result<()> {
        if self.call_depth > 32 {
            return Err(Error::Other("Type 1: alt yordam derinliği aşıldı".into()));
        }

        let mut i = 0usize;
        while i < code.len() {
            let b0 = code[i];
            match b0 {
                // Sayılar: 32..=246 → v-139; 247..=250 → +(v-247)+108;
                // 251..=254 → -(v-251)-108
                32..=246 => {
                    self.stack.push(f64::from(b0) - 139.0);
                    i += 1;
                }
                247..=250 => {
                    self.stack.push(f64::from(b0) - 247.0 + 108.0);
                    i += 1;
                }
                251..=254 => {
                    self.stack.push(-(f64::from(b0) - 251.0) - 108.0);
                    i += 1;
                }
                255 => {
                    // 16.16 sabit nokta
                    if i + 4 < code.len() {
                        let raw = i32::from_be_bytes([
                            code[i + 1],
                            code[i + 2],
                            code[i + 3],
                            code[i + 4],
                        ]);
                        self.stack.push(f64::from(raw) / 65536.0);
                    }
                    i += 5;
                }

                // Operatörler
                1 => {
                    // hstem: yatay stem + genişlik
                    self.maybe_width(2);
                    i += 1;
                }
                13 => {
                    // hsbw: yatay stem + genişlik
                    self.maybe_width(2);
                    i += 1;
                }
                3 => {
                    // vstem
                    self.maybe_width(2);
                    i += 1;
                }
                4 => {
                    // vmoveto
                    self.maybe_width(1);
                    let dy = self.pop()?;
                    self.move_to(self.x, self.y + dy);
                    i += 1;
                }
                5 => {
                    // rrlineto
                    self.maybe_width(2);
                    while self.stack.len() >= 2 {
                        let dx = self.pop()?;
                        let dy = self.pop()?;
                        self.line_to(self.x + dx, self.y + dy);
                    }
                    i += 1;
                }
                6 => {
                    // hlineto
                    self.maybe_width(1);
                    while !self.stack.is_empty() {
                        let dx = self.pop()?;
                        self.line_to(self.x + dx, self.y);
                    }
                    i += 1;
                }
                7 => {
                    // vlineto
                    self.maybe_width(1);
                    while !self.stack.is_empty() {
                        let dy = self.pop()?;
                        self.line_to(self.x, self.y + dy);
                    }
                    i += 1;
                }
                8 => {
                    // rrcurveto
                    self.maybe_width(6);
                    while self.stack.len() >= 6 {
                        let dx1 = self.pop()?;
                        let dy1 = self.pop()?;
                        let dx2 = self.pop()?;
                        let dy2 = self.pop()?;
                        let dx3 = self.pop()?;
                        let dy3 = self.pop()?;
                        self.curve_to(
                            self.x + dx1,
                            self.y + dy1,
                            self.x + dx1 + dx2,
                            self.y + dy1 + dy2,
                            self.x + dx1 + dx2 + dx3,
                            self.y + dy1 + dy2 + dy3,
                        );
                    }
                    i += 1;
                }
                9 => {
                    // closepath
                    if !self.contour.is_empty() {
                        self.contour.push(PathSegment::Close);
                        self.contours.push(std::mem::take(&mut self.contour));
                    }
                    i += 1;
                }
                10 => {
                    // callsubr
                    let index = self.pop()? as i32;
                    let Some(sub) = self.subrs.get(&index) else {
                        return Err(Error::Other(format!("Type 1: alt yordam yok ({index})")));
                    };
                    let sub = sub.clone();
                    self.call_depth += 1;
                    self.execute(&sub, true)?;
                    self.call_depth -= 1;
                    i += 1;
                }
                11 => {
                    // return
                    if in_subroutine {
                        return Ok(());
                    }
                    i += 1;
                }
                12 => {
                    // Kaçışlı operatörler
                    let b1 = *code
                        .get(i + 1)
                        .ok_or_else(|| Error::Other("Type 1: kaçışlı operatör eksik".into()))?;
                    match b1 {
                        0 => {
                            // dotsection
                            i += 2;
                        }
                        1 => {
                            // vstem3
                            self.maybe_width(6);
                            i += 2;
                        }
                        2 => {
                            // hstem3
                            self.maybe_width(6);
                            i += 2;
                        }
                        3 => {
                            // seac
                            let achar = self.pop()? as i32;
                            let bchar = self.pop()? as i32;
                            let ady = self.pop()?;
                            let adx = self.pop()?;
                            let _ = (adx, ady);
                            self.seac = Some((bchar, achar));
                            i += 2;
                        }
                        7 => {
                            // sbw: yatay stem + genişlik
                            self.maybe_width(4);
                            i += 2;
                        }
                        12 => {
                            // div
                            let b = self.pop()?;
                            let a = self.pop()?;
                            if b != 0.0 {
                                self.stack.push(a / b);
                            }
                            i += 2;
                        }
                        16 => {
                            // callothersubr
                            let othersubr = self.pop()? as i32;
                            let count = self.pop()? as usize;
                            for _ in 0..count {
                                if let Some(value) = self.stack.pop() {
                                    self.othersubr_stack.push(value);
                                }
                            }
                            self.call_othersubr(othersubr);
                            i += 2;
                        }
                        17 => {
                            // pop
                            self.stack.pop();
                            i += 2;
                        }
                        33 => {
                            // setcurrentpoint
                            let y = self.pop()?;
                            let x = self.pop()?;
                            self.x = x;
                            self.y = y;
                            i += 2;
                        }
                        _ => {
                            return Err(Error::Other(format!(
                                "Type 1: desteklenmeyen kaçışlı operatör 12 {b1}"
                            )))
                        }
                    }
                }
                14 => {
                    // endchar
                    self.maybe_width(0);
                    // seac: `adx ady bchar achar [bwidth]` biçiminde 4 veya 5
                    // operand taşır.
                    if self.stack.len() == 5 || self.stack.len() == 4 {
                        let achar = self.pop()? as i32;
                        let bchar = self.pop()? as i32;
                        self.seac = Some((bchar, achar));
                    }
                    if !self.contour.is_empty() {
                        self.contour.push(PathSegment::Close);
                        self.contours.push(std::mem::take(&mut self.contour));
                    }
                    return Ok(());
                }
                _ => {
                    return Err(Error::Other(format!(
                        "Type 1 charstring: geçersiz bayt {b0}"
                    )))
                }
            }
        }
        Ok(())
    }

    /// `callothersubr` çağrısını işler.
    ///
    /// Type 1'de `othersubr` 1, 3 veya 0 ise flex, hintmask veya nokta
    /// ayarlama yapar.
    fn call_othersubr(&mut self, othersubr: i32) {
        match othersubr {
            1 => {
                // Flex: 7 nokta (14 sayı) biriktirilir, `pop` ile alınır.
                self.in_flex = true;
                self.flex_points.clear();
            }
            3 => {
                // Hintmask: 3 pop sonrası 5. değer maske uzunluğudur.
                self.othersubr_stack.clear();
            }
            0 => {
                // Nokta ayarlama: 2 pop sonrası x, y alınır.
                self.othersubr_stack.clear();
            }
            _ => {
                // Diğer özel prosedürler: `OtherSubrs` sözlüğündeki karşılığı
                // çalıştırılır (Type 1 `callothersubr` sözleşmesi).
                if let Some(code) = self.other_subrs.get(&othersubr) {
                    let code = code.clone();
                    self.call_depth += 1;
                    let _ = self.execute(&code, true);
                    self.call_depth -= 1;
                }
            }
        }
    }

    /// Yığın boşsa genişlik alınmış olabilir: ilk operand genişliktir.
    fn maybe_width(&mut self, expected: usize) {
        if self.width.is_none() && !self.stack.is_empty() && self.stack.len() % 2 == 1 {
            self.width = self.stack.first().copied();
            self.stack.remove(0);
        }
        let _ = expected;
    }

    fn pop(&mut self) -> Result<f64> {
        self.stack
            .pop()
            .ok_or_else(|| Error::Other("Type 1: charstring yığını boş".into()))
    }

    fn move_to(&mut self, x: f64, y: f64) {
        if !self.contour.is_empty() {
            self.contours.push(std::mem::take(&mut self.contour));
        }
        self.contour.push(PathSegment::MoveTo { x, y });
        self.x = x;
        self.y = y;
    }

    fn line_to(&mut self, x: f64, y: f64) {
        self.contour.push(PathSegment::LineTo { x, y });
        self.x = x;
        self.y = y;
    }

    fn curve_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x3: f64, y3: f64) {
        self.contour.push(PathSegment::CubicBezier {
            x1,
            y1,
            x2,
            y2,
            x3,
            y3,
        });
        self.x = x3;
        self.y = y3;
    }
}

// ---------------------------------------------------------------------
// Şifreli bölüm ayrıştırma yardımcıları
// ---------------------------------------------------------------------

/// PFB başlığından sonraki ASCII bölümüne geçiş konumunu bulur.
fn find_ascii_after_pfb_header(data: &[u8]) -> Result<usize> {
    let mut pos = 0;
    while pos + 6 <= data.len() {
        let flag = data[pos];
        let size = u32::from_le_bytes([data[pos + 2], data[pos + 3], data[pos + 4], data[pos + 5]]);
        if flag == 0x80 && data[pos + 1] == 0x02 {
            // EOF işareti
            break;
        }
        if flag == 0x80 && data[pos + 1] == 0x01 {
            // ASCII segmenti ikili segmentten sonra gelir
            pos += 6 + size as usize;
            continue;
        }
        break;
    }
    if pos + 6 > data.len() {
        return Err(Error::InvalidXref("PFB yapısı geçersiz".into()));
    }
    Ok(pos + 6)
}

/// `/FontName /Adı def` kalıbından font adını çıkarır.
fn extract_font_name(text: &str) -> Option<String> {
    let needle = "/FontName";
    let mut pos = 0;
    while let Some(found) = text[pos..].find(needle) {
        let start = pos + found + needle.len();
        let rest = &text[start..];
        // Boşlukları atla, ardından '/' ile başlayan ismi oku.
        let rest = rest.trim_start();
        if let Some(slash_pos) = rest.find('/') {
            let name_start = slash_pos + 1;
            let name_end = rest[name_start..]
                .find(|c: char| c.is_whitespace() || c == ';' || c == '[' || c == ']')
                .unwrap_or(rest[name_start..].len());
            let name = &rest[name_start..name_start + name_end];
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
        pos = start;
    }
    None
}

/// `/FontMatrix [a b c d e f] def` kalıbından matrisi çıkarır.
fn extract_font_matrix(text: &str) -> Option<[f64; 6]> {
    let needle = "/FontMatrix";
    let mut pos = 0;
    while let Some(found) = text[pos..].find(needle) {
        let rest = &text[pos + found + needle.len()..];
        let bracket = rest.find('[')?;
        let inner = &rest[bracket + 1..];
        let end = inner.find(']')?;
        let nums: Vec<f64> = inner[..end]
            .split_whitespace()
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        if nums.len() == 6 {
            return Some([nums[0], nums[1], nums[2], nums[3], nums[4], nums[5]]);
        }
        pos = pos + found + needle.len();
    }
    None
}

/// `/FontBBox [x0 y0 x1 y1] def` kalıbından sınırlayıcı kutuyu çıkarır.
fn extract_font_bbox(text: &str) -> Option<[f64; 4]> {
    let needle = "/FontBBox";
    let mut pos = 0;
    while let Some(found) = text[pos..].find(needle) {
        let rest = &text[pos + found + needle.len()..];
        let bracket = rest.find('[')?;
        let inner = &rest[bracket + 1..];
        let end = inner.find(']')?;
        let nums: Vec<f64> = inner[..end]
            .split_whitespace()
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        if nums.len() == 4 {
            return Some([nums[0], nums[1], nums[2], nums[3]]);
        }
        pos = pos + found + needle.len();
    }
    None
}

/// Sifreli bolumde bir `dup <n> <name> <n> dict dup begin` alt sozlugunu bulur.
///
/// Type 1 sifreli bolumunde kalip soyledir:
/// ```text
/// dup 106 /CharStrings 30 dict dup begin
/// /space 9 RD ...
/// end
/// ```
/// Arama, adi bulur ve ardindan `dict dup begin` kalibini atlayarak sozluk
/// govdesinin baslangicini dondurur.
fn find_plain_subdict<'a>(data: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let needle = name.as_bytes();
    let mut index = 0usize;
    while index + needle.len() <= data.len() {
        if &data[index..index + needle.len()] == needle {
            let before_ok =
                index == 0 || data[index - 1] == b'/' || data[index - 1].is_ascii_whitespace();
            if before_ok {
                let after = index + needle.len();
                let window_end = after + 32.min(data.len().saturating_sub(after));
                if let Some(pos) = find_subsequence(&data[after..window_end], b"dict dup begin") {
                    let start = after + pos + b"dict dup begin".len();
                    return Some(&data[start..]);
                }
                let mut start = after;
                while start < data.len() && data[start].is_ascii_whitespace() {
                    start += 1;
                }
                return Some(&data[start..]);
            }
        }
        index += 1;
    }
    None
}

/// Bayt dizisinde alt dizi arar.
fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// `/CharStrings` sözlüğünü ayrıştırır.
///
/// Biçim: `/name N RD <gönderi kod> ND` (gönderi, Type 1'de 0-255 arası
/// bir bayt olmalıdır).
fn parse_charstrings_dict(data: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut result = BTreeMap::new();
    let mut i = 0usize;
    while i < data.len() {
        if data[i] != b'/' {
            i += 1;
            continue;
        }
        let name_start = i + 1;
        let mut name_end = name_start;
        while name_end < data.len() && !is_type1_delimiter(data[name_end]) {
            name_end += 1;
        }
        let name = String::from_utf8_lossy(&data[name_start..name_end]).into_owned();
        if name.is_empty() {
            i = name_end + 1;
            continue;
        }

        // `/isim <length> RD <veri> ND` kalıbı: uzunluk `RD` anahtar
        // kelimesinden hemen önceki sayıda bulunur.
        let mut j = name_end;
        let mut rd = None;
        while j + 1 < data.len() {
            if data[j] == b'R' && data[j + 1] == b'D' {
                rd = Some(j + 2);
                break;
            }
            // Başka bir `/isim` başladıysa bu giriş geçersizdir.
            if data[j] == b'/' {
                break;
            }
            j += 1;
        }
        let Some(rd) = rd else {
            i = name_end + 1;
            continue;
        };

        // Uzunluk: `RD` öncesindeki sayı.
        let mut k = name_end;
        while k < rd
            && (data[k] == b' ' || data[k] == b'\t' || data[k] == b'\n' || data[k] == b'\r')
        {
            k += 1;
        }
        let mut length = 0usize;
        let mut digits = 0usize;
        while k < rd && data[k].is_ascii_digit() {
            length = length * 10 + usize::from(data[k] - b'0');
            k += 1;
            digits += 1;
        }
        if digits == 0 {
            i = name_end + 1;
            continue;
        }

        let mut body_start = rd;
        while body_start < data.len() && data[body_start].is_ascii_whitespace() {
            body_start += 1;
        }
        if body_start + length > data.len() {
            break;
        }
        result.insert(name, data[body_start..body_start + length].to_vec());
        i = body_start + length;
    }
    result
}

/// `/Subrs` sözlüğünü ayrıştırır: `dup <n> <n> RD <veri> ND`.
/// `/Subrs` sozlugunu ayristirir: `dup <index> <count> RD <veri> ND`.
///
/// Her giris `dup <index> <count> RD <veri> ND` seklindedir; veri `RD`
/// anahtar kelimesinden sonra ve uzunlugu `RD` oncesindeki sayidadir.
fn parse_subrs_dict(data: &[u8]) -> BTreeMap<i32, Vec<u8>> {
    let mut result = BTreeMap::new();
    let mut i = 0usize;
    while i < data.len() {
        if data[i] != b'd' || !data[i..].starts_with(b"dup") {
            i += 1;
            continue;
        }
        // `dup <index> <count> RD <veri> ND`
        let mut j = i + 3;
        let mut numbers: Vec<usize> = Vec::new();
        while j < data.len() && numbers.len() < 2 {
            while j < data.len() && data[j].is_ascii_whitespace() {
                j += 1;
            }
            let start = j;
            while j < data.len() && data[j].is_ascii_digit() {
                j += 1;
            }
            if j == start {
                break;
            }
            let value = std::str::from_utf8(&data[start..j])
                .ok()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            numbers.push(value);
        }
        if numbers.len() < 2 {
            i += 3;
            continue;
        }
        // `RD` anahtar kelimesini ara.
        while j + 1 < data.len() {
            if data[j] == b'R' && data[j + 1] == b'D' {
                break;
            }
            j += 1;
        }
        if j + 1 >= data.len() {
            break;
        }
        let mut body_start = j + 2;
        while body_start < data.len() && data[body_start].is_ascii_whitespace() {
            body_start += 1;
        }
        let length = numbers[1];
        if body_start + length > data.len() {
            break;
        }
        result.insert(
            numbers[0] as i32,
            data[body_start..body_start + length].to_vec(),
        );
        i = body_start + length;
    }
    result
}

/// Type 1 PostScript ayraç karakterleri.
fn is_type1_delimiter(b: u8) -> bool {
    matches!(
        b,
        b' ' | b'\t'
            | b'\n'
            | b'\r'
            | b'/'
            | b'('
            | b')'
            | b'<'
            | b'>'
            | b'['
            | b']'
            | b'{'
            | b'}'
            | b'%'
    )
}

// ---------------------------------------------------------------------
// Net bölüm ayrıştırma
// ---------------------------------------------------------------------

/// Metin içinde bir anahtar kelimenin konumunu bulur.
fn find_token(text: &str, token: &str) -> Option<usize> {
    let mut index = 0usize;
    while let Some(found) = text[index..].find(token) {
        let position = index + found;
        // Kelimenin tam sınırda olduğunu doğrula.
        let before_ok = position == 0
            || text[..position]
                .chars()
                .last()
                .is_none_or(|c| c.is_whitespace() || c == '/');
        if before_ok {
            return Some(position);
        }
        index = position + 1;
    }
    None
}

/// `/Encoding` sözlüğünden isim → kod eşlemesini çıkarır.
///
/// Type 1 programlarında encoding iki biçimde yazılır:
/// - `/Encoding 256 array ... dup 65 /A put ... def` (dizi kurulumu)
fn extract_encoding(text: &str) -> BTreeMap<String, i32> {
    let mut result = BTreeMap::new();
    let Some(position) = find_token(text, "Encoding") else {
        return result;
    };
    let rest = &text[position + "Encoding".len()..];

    // Bicim 1: dogrudan `[ /A /B ... ]` dizisi
    if let Some(bracket) = rest.find('[') {
        let inner = &rest[bracket + 1..];
        if let Some(end) = inner.find(']') {
            for (code, token) in inner[..end].split_whitespace().enumerate() {
                if let Some(name) = token.strip_prefix('/') {
                    result.insert(name.to_string(), code as i32);
                }
            }
            if !result.is_empty() {
                return result;
            }
        }
    }

    // Bicim 2: `dup <kod> /<isim> put` kaliplari.
    let bytes = rest.as_bytes();
    let mut i = 0usize;
    while i + 4 <= bytes.len() {
        if &bytes[i..i + 3] == b"dup" && bytes[i + 3].is_ascii_whitespace() {
            let mut j = i + 3;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let number_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j == number_start {
                i += 3;
                continue;
            }
            let code: i32 = rest[number_start..j].parse().unwrap_or(-1);
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'/' {
                let name_start = j + 1;
                let mut name_end = name_start;
                while name_end < bytes.len() && !bytes[name_end].is_ascii_whitespace() {
                    name_end += 1;
                }
                if name_end > name_start && code >= 0 {
                    result.insert(rest[name_start..name_end].to_string(), code);
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }
    result
}

/// Standart Latin-1 glyph adlarını döndürür.
fn standard_glyph_name(code: u32) -> Option<String> {
    STANDARD_NAMES
        .get(code as usize)
        .map(|name| (*name).to_string())
}

/// Adobe StandardEncoding glyph adlari (0-255).
///
/// Standart kodlar: 0 = .notdef, 32-126 = ASCII, 127-159 = Latin-1,
/// 160-255 = Adobe ekleri. StandartEncoding'de 39 `quoteright`,
/// 96 `quoteleft`, 164 `exclamdown`, 166 `florin`, 169 `guilsinglleft`,
/// 170 `guilsinglright` olarak farklilik gosterir.
const STANDARD_NAMES: [&str; 256] = build_standard_names();

const fn build_standard_names() -> [&'static str; 256] {
    // 32..=126 arasindaki ASCII adlari.
    // 32..=126 arasindaki ASCII adlari.
    const ASCII: [&str; 95] = [
        "space",
        "exclam",
        "quotedbl",
        "numbersign",
        "dollar",
        "percent",
        "ampersand",
        "quoteright",
        "parenleft",
        "parenright",
        "asterisk",
        "plus",
        "comma",
        "hyphen",
        "period",
        "slash",
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "colon",
        "semicolon",
        "less",
        "equal",
        "greater",
        "question",
        "at",
        "A",
        "B",
        "C",
        "D",
        "E",
        "F",
        "G",
        "H",
        "I",
        "J",
        "K",
        "L",
        "M",
        "N",
        "O",
        "P",
        "Q",
        "R",
        "S",
        "T",
        "U",
        "V",
        "W",
        "X",
        "Y",
        "Z",
        "bracketleft",
        "backslash",
        "bracketright",
        "asciicircum",
        "underscore",
        "quoteleft",
        "a",
        "b",
        "c",
        "d",
        "e",
        "f",
        "g",
        "h",
        "i",
        "j",
        "k",
        "l",
        "m",
        "n",
        "o",
        "p",
        "q",
        "r",
        "s",
        "t",
        "u",
        "v",
        "w",
        "x",
        "y",
        "z",
        "braceleft",
        "bar",
        "braceright",
        "asciitilde",
    ];
    // 128..=160 arasi Latin-1 adlari.
    const LATIN1: [&str; 33] = [
        "exclamdown",
        "cent",
        "sterling",
        "fraction",
        "yen",
        "florin",
        "section",
        "currency",
        "quotesingle",
        "quotedblleft",
        "guillemotleft",
        "guilsinglleft",
        "guilsinglright",
        "fi",
        "fl",
        "endash",
        "dagger",
        "daggerdbl",
        "periodcentered",
        "paragraph",
        "bullet",
        "quotesinglbase",
        "quotedblbase",
        "quotedblright",
        "guillemotright",
        "ellipsis",
        "perthousand",
        "questiondown",
        "grave",
        "acute",
        "circumflex",
        "tilde",
        "macron",
    ];
    // 161..=255 arasi Adobe ekleri (buyuk/kucuk harf aksanlari dahil).
    const ADOBE: [&str; 95] = [
        "breve",
        "dotaccent",
        "dieresis",
        "ring",
        "cedilla",
        "hungarumlaut",
        "ogonek",
        "caron",
        "emdash",
        "AE",
        "ordfeminine",
        "Lslash",
        "Oslash",
        "OE",
        "ordmasculine",
        "ae",
        "dotlessi",
        "lslash",
        "oslash",
        "oe",
        "germandbls",
        "onesuperior",
        "logicalnot",
        "mu",
        "trademark",
        "Eth",
        "onehalf",
        "plusminus",
        "Thorn",
        "onequarter",
        "divide",
        "brokenbar",
        "degree",
        "thorn",
        "threequarters",
        "twosuperior",
        "registered",
        "minus",
        "eth",
        "multiply",
        "threesuperior",
        "copyright",
        "Aacute",
        "Acircumflex",
        "Adieresis",
        "Agrave",
        "Aring",
        "Atilde",
        "Ccedilla",
        "Eacute",
        "Ecircumflex",
        "Edieresis",
        "Egrave",
        "Iacute",
        "Icircumflex",
        "Idieresis",
        "Igrave",
        "Ntilde",
        "Oacute",
        "Ocircumflex",
        "Odieresis",
        "Ograve",
        "Otilde",
        "Scaron",
        "Uacute",
        "Ucircumflex",
        "Udieresis",
        "Ugrave",
        "Yacute",
        "Ydieresis",
        "Zcaron",
        "aacute",
        "acircumflex",
        "adieresis",
        "agrave",
        "aring",
        "atilde",
        "ccedilla",
        "eacute",
        "ecircumflex",
        "edieresis",
        "egrave",
        "iacute",
        "icircumflex",
        "idieresis",
        "igrave",
        "ntilde",
        "oacute",
        "ocircumflex",
        "odieresis",
        "ograve",
        "otilde",
        "scaron",
        "uacute",
        "ucircumflex",
    ];

    let mut out: [&'static str; 256] = [""; 256];
    out[0] = ".notdef";
    // 1..=31 kontrol karakterleri: isimsiz.
    let mut index = 1usize;
    while index < 32 {
        out[index] = "";
        index += 1;
    }
    // 32..=126 ASCII
    let mut i = 0usize;
    while i < ASCII.len() {
        out[32 + i] = ASCII[i];
        i += 1;
    }
    // 127: tanimsiz
    out[127] = "";
    // 128..=160 Latin-1
    let mut i = 0usize;
    while i < LATIN1.len() {
        out[128 + i] = LATIN1[i];
        i += 1;
    }
    // 161..=255 Adobe
    let mut i = 0usize;
    while i < ADOBE.len() {
        out[161 + i] = ADOBE[i];
        i += 1;
    }
    out
}

/// PFB'de ASCII bölümünün başladığı konum.
fn find_pfb_binary_start(data: &[u8]) -> Result<usize> {
    let mut pos = 0;
    while pos + 6 <= data.len() {
        let flag = data[pos];
        let size = u32::from_le_bytes([data[pos + 2], data[pos + 3], data[pos + 4], data[pos + 5]]);
        if flag == 0x80 && data[pos + 1] == 0x02 {
            break;
        }
        pos += 6 + size as usize;
    }
    if pos + 6 > data.len() {
        return Err(Error::InvalidXref("PFB yapısı geçersiz".into()));
    }
    Ok(pos + 6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decrypts_eexec_section() {
        // "eexec" sonrası RC4 ile şifrelenmiş basit bir bölüm.
        let key: u8 = 0x65u8.wrapping_mul(2).wrapping_add(4).wrapping_mul(3);
        let plain = b"dup 101 /Private 8 dict dup begin";
        let encrypted = rc4_crypt(&[key], plain);
        let decrypted = decrypt_eexec(&encrypted).unwrap();
        assert_eq!(decrypted, plain.to_vec());
    }

    #[test]
    fn extracts_font_name_and_matrix() {
        let program = "%!PS-AdobeFont-1.0: Helvetica\n/FontName /Helvetica def\n/FontMatrix [0.001 0 0 0.001 0 0] def\n";
        let font = Type1Font::parse(program.as_bytes()).unwrap();
        assert_eq!(font.font_name.as_deref(), Some("Helvetica"));
        assert_eq!(font.font_matrix, Some([0.001, 0.0, 0.0, 0.001, 0.0, 0.0]));
    }

    #[test]
    fn extracts_encoding_table() {
        let program =
            "/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\n/dup 65 /A put\n";
        let font = Type1Font::parse(program.as_bytes()).unwrap();
        assert_eq!(font.encoding.get("A"), Some(&65));
    }

    #[test]
    fn runs_moveto_lineto_charstring() {
        // Type 1 charstring:
        //   sbx=0 wx=0 hsbw(13); dx=100 dy=0 rlineto(5); endchar(14)
        // Sayı kodlaması: 139 -> 0, 239 -> 100
        let mut font = Type1Font::default();
        font.char_strings
            .insert("A".into(), vec![139, 139, 13, 239, 139, 5, 14]);
        let result = font.glyph_outline(65).unwrap();
        assert_eq!(result.contours.len(), 1);
        assert!(!result.contours[0].is_empty());
    }

    #[test]
    fn standard_glyph_names_are_available() {
        assert_eq!(standard_glyph_name(65).as_deref(), Some("A"));
        assert_eq!(standard_glyph_name(0).as_deref(), Some(".notdef"));
    }

    #[test]
    fn parses_charstrings_dictionary() {
        // "/A 2 RD \x01\x02 ND"
        let data = b"/A 2 RD \x01\x02 ND";
        let parsed = parse_charstrings_dict(data);
        assert_eq!(parsed.get("A").map(|v| v.as_slice()), Some(&[1u8, 2][..]));
    }
}
