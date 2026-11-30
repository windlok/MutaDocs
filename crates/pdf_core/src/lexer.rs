//! PDF ikili biçimini belirteçlere (token) ayıran alt seviye tarayıcı.
//!
//! Çıktı bir çözümleyici değil, bir *ayrıştırıcı* üretir. Tüm belirteçlerin
//! (sayı, dize, isim, sözlük göstericileri, anahtar kelimeler) üretildiğini ve
//! PDF düzenleyicilerinin bu üretimi nasıl sürdürdüğünü tam olarak takip eder.
//!
//! Sözcüksel ayrım ISO 32000-1 Bölüm 7.2'de tanımlanır:
//! - **Boşluk**: `NUL HT LF FF CR SP`
//! - **Sınırlayıcı**: `( ) < > [ ] { } / %`
//! - **Normal**: yukarıdakilerin hiçbiri değil
//!
//! # Tasarım notu
//!
//! Ayraç bir `u8` dilimi üzerinde konum tabanlı çalışır. [`Lexer::mark`] ve
//! [`Lexer::reset`] ile konum kaydedip geri sarılabilir; bu, belirteç
//! önizleme (lookahead) ve referans eşleştirmesi (`12 0 R`) için gereklidir.

use crate::error::{Error, Result};

/// Tek bir PDF belirteci.
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    /// `123`, `-7`, `+42`.
    Integer(i64),

    /// `3.14`, `-.5`.
    Real(f64),

    /// `/Helvetica` girdisinde `Helvetica`.
    Name(String),

    /// `(cok satirli dize)` ifadesinden arındırılmış ham içerik.
    LiteralString(Vec<u8>),

    /// `<DEADBEEF>` ifadesinden arındırılmış ham içerik.
    HexString(Vec<u8>),

    /// `[`.
    ArrayStart,

    /// `]`.
    ArrayEnd,

    /// `<<`.
    DictStart,

    /// `>>`.
    DictEnd,

    /// Belirli bir anahtar kelime veya sözel veri (PDF'de `R`, `obj`, `endobj`,
    /// `null`, `true`, `false`, `stream`, `endstream`, `xref`, `trailer`, ...).
    Keyword(Vec<u8>),

    /// Girdi sonu.
    Eof,
}

/// PDF sözcüklerini üreten konum tabanlı tarayıcı.
pub struct Lexer<'a> {
    /// Dosyanın tam içeriği.
    input: &'a [u8],

    /// Geçerli bayt konumu.
    pub pos: usize,
}

impl<'a> Lexer<'a> {
    /// `input` üzerinde sıfır konumlu tarayıcı oluşturur.
    pub fn new(input: &'a [u8]) -> Self {
        Self { input, pos: 0 }
    }

    /// Geçerli konumu kaydeder.
    pub fn mark(&self) -> usize {
        self.pos
    }

    /// Konumu daha önce kaydedilen değere geri sarar.
    pub fn reset(&mut self, mark: usize) {
        self.pos = mark;
    }

    /// Geçerli baytı ilerletmeden görüntüler; girdi bittiğinde `None`.
    pub fn peek_byte(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    /// Girdi diliminin salt-okunur referansını döndürür.
    pub fn input(&self) -> &'a [u8] {
        self.input
    }

    /// `offset` kadar ilerideki baytı ilerletmeden görüntüler.
    fn peek_byte_at(&self, offset: usize) -> Option<u8> {
        self.input.get(self.pos + offset).copied()
    }

    /// Boşluk ve `%` ile başlayan satır sonuna kadar yorumların tümünü atlar.
    fn skip_whitespace_and_comments(&mut self) -> Result<()> {
        loop {
            match self.peek_byte() {
                Some(b) if is_whitespace(b) => self.pos += 1,
                Some(b'%') => {
                    self.pos += 1;
                    while let Some(b) = self.peek_byte() {
                        if b == b'\n' || b == b'\r' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    /// Boşluk ve yorumların ardından tek bir belirteç üretir.
    pub fn read_token(&mut self) -> Result<Token> {
        self.skip_whitespace_and_comments()?;
        let b = match self.peek_byte() {
            Some(b) => b,
            None => return Ok(Token::Eof),
        };

        match b {
            b'(' => {
                self.pos += 1;
                self.read_literal_string()
            }
            b'<' => {
                if self.peek_byte_at(1) == Some(b'<') {
                    self.pos += 2;
                    Ok(Token::DictStart)
                } else {
                    self.pos += 1;
                    self.read_hex_string()
                }
            }
            b'>' => {
                if self.peek_byte_at(1) == Some(b'>') {
                    self.pos += 2;
                    Ok(Token::DictEnd)
                } else {
                    Err(Error::UnexpectedByte(b'>'))
                }
            }
            b'[' => {
                self.pos += 1;
                Ok(Token::ArrayStart)
            }
            b']' => {
                self.pos += 1;
                Ok(Token::ArrayEnd)
            }
            b'/' => {
                self.pos += 1;
                self.read_name()
            }
            b')' | b'{' | b'}' => Err(Error::UnexpectedByte(b)),
            _ => self.read_regular_token(),
        }
    }

    /// Belirteç tüketmeden önizler. Konumu bozmadan tek belirteç lookahead sağlar.
    pub fn peek_token(&mut self) -> Result<Token> {
        let mark = self.mark();
        let token = self.read_token();
        self.reset(mark);
        token
    }

    /// `/` sonrası kalan ismi okur; `#HH` altılı kaçışları tek bayta indirger.
    fn read_name(&mut self) -> Result<Token> {
        let mut out = Vec::new();
        loop {
            match self.peek_byte() {
                Some(b'#') => {
                    let hi = self.peek_byte_at(1).and_then(hex_val);
                    let lo = self.peek_byte_at(2).and_then(hex_val);
                    match (hi, lo) {
                        (Some(hi), Some(lo)) => {
                            out.push(hi * 16 + lo);
                            self.pos += 3;
                        }
                        _ => {
                            out.push(b'#');
                            self.pos += 1;
                        }
                    }
                }
                Some(b) if is_regular(b) => {
                    out.push(b);
                    self.pos += 1;
                }
                _ => break,
            }
        }
        Ok(Token::Name(String::from_utf8_lossy(&out).into_owned()))
    }

    /// Normal karakterlerden oluşan belirteç bloğunu okur ve sayı/anahtar kelimesi
    /// ayrımına tabi tutar.
    fn read_regular_token(&mut self) -> Result<Token> {
        let start = self.pos;
        while let Some(b) = self.peek_byte() {
            if is_regular(b) {
                self.pos += 1;
            } else {
                break;
            }
        }
        let bytes = &self.input[start..self.pos];
        match parse_number(bytes) {
            Some(Number::Integer(i)) => Ok(Token::Integer(i)),
            Some(Number::Real(f)) => Ok(Token::Real(f)),
            None => Ok(Token::Keyword(bytes.to_vec())),
        }
    }

    /// `(` ... `)` arası gövdeli dizeyi okur; kaçış kurallarını uygular.
    fn read_literal_string(&mut self) -> Result<Token> {
        let mut out = Vec::new();
        let mut depth = 1usize;
        while let Some(b) = self.peek_byte() {
            self.pos += 1;
            match b {
                b'\\' => {
                    let escaped = self.peek_byte().ok_or(Error::UnterminatedString)?;
                    self.pos += 1;
                    match escaped {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'(' => out.push(b'('),
                        b')' => out.push(b')'),
                        b'\\' => out.push(b'\\'),
                        b'\r' => {
                            if self.peek_byte() == Some(b'\n') {
                                self.pos += 1;
                            }
                        }
                        b'\n' => {}
                        b'0'..=b'7' => {
                            let mut value = (escaped - b'0') as u32;
                            for _ in 0..2 {
                                if let Some(c) = self.peek_byte() {
                                    if (b'0'..=b'7').contains(&c) {
                                        value = value * 8 + (c - b'0') as u32;
                                        self.pos += 1;
                                    } else {
                                        break;
                                    }
                                }
                            }
                            out.push((value & 0xFF) as u8);
                        }
                        other => out.push(other),
                    }
                }
                b'(' => {
                    depth += 1;
                    out.push(b'(');
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push(b')');
                }
                other => out.push(other),
            }
        }
        if depth != 0 {
            return Err(Error::UnterminatedString);
        }
        Ok(Token::LiteralString(out))
    }

    /// `<` ... `>` arası onaltılık dizeyi okur. Boşluklar yoksayılır; tek sayıda
    /// onaltılık basamak ile bitmesi durumunda sondaki değer `0` ile doldurulur.
    fn read_hex_string(&mut self) -> Result<Token> {
        let mut nibbles = Vec::new();
        while let Some(b) = self.peek_byte() {
            if b == b'>' {
                self.pos += 1;
                break;
            }
            if let Some(v) = hex_val(b) {
                nibbles.push(v);
                self.pos += 1;
            } else if is_whitespace(b) {
                self.pos += 1;
            } else {
                return Err(Error::UnexpectedByte(b));
            }
        }
        if nibbles.len() % 2 == 1 {
            nibbles.push(0);
        }
        let bytes = nibbles.chunks(2).map(|c| c[0] * 16 + c[1]).collect();
        Ok(Token::HexString(bytes))
    }
}

/// Sayı belirteçlerini ayrıştırmak için dahili araç.
enum Number {
    Integer(i64),
    Real(f64),
}

/// `bytes`'ın PDF sayısı olup olmadığını belirler ve gerekirse dönüştürür.
///
/// Yalnızca ilk karakterin rakam, `+`, `-` veya `.` olması istenir; aksi hâlde
/// `true` gibi bir anahtar kelimesi sayı sanılırdı.
fn parse_number(bytes: &[u8]) -> Option<Number> {
    if bytes.is_empty() {
        return None;
    }
    let first = bytes[0];
    if !(first.is_ascii_digit() || first == b'+' || first == b'-' || first == b'.') {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    if text.contains('.') {
        text.parse::<f64>().ok().map(Number::Real)
    } else {
        text.parse::<i64>().ok().map(Number::Integer)
    }
}

/// PDF boşluk karakteri (7.2.2).
pub fn is_whitespace(b: u8) -> bool {
    matches!(b, 0x00 | 0x09 | 0x0A | 0x0C | 0x0D | 0x20)
}

/// PDF sınırlayıcı karakteri (7.2.2).
pub fn is_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// PDF normal karakteri: ne boşluk ne sınırlayıcı.
pub fn is_regular(b: u8) -> bool {
    !is_whitespace(b) && !is_delimiter(b)
}

/// Onaltılık basamağı bir nibble değerine çevirir.
pub fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(input: &str) -> Vec<Token> {
        let mut lexer = Lexer::new(input.as_bytes());
        let mut tokens = Vec::new();
        loop {
            let token = lexer.read_token().unwrap();
            if token == Token::Eof {
                break;
            }
            tokens.push(token);
        }
        tokens
    }

    #[test]
    fn reads_number_tokens() {
        assert_eq!(lex("123"), vec![Token::Integer(123)]);
        assert_eq!(lex("-7"), vec![Token::Integer(-7)]);
        assert_eq!(lex("+42"), vec![Token::Integer(42)]);
        assert_eq!(lex("3.1"), vec![Token::Real(3.1)]);
        assert_eq!(lex("-.5"), vec![Token::Real(-0.5)]);
    }

    #[test]
    fn reads_name_with_hex_escape() {
        assert_eq!(lex("/Helv#65tica"), vec![Token::Name("Helvetica".into())]);
    }

    #[test]
    fn reads_literal_string_with_escapes() {
        let mut lexer = Lexer::new(br"(a\n(b)c)".as_slice());
        assert_eq!(
            lexer.read_token().unwrap(),
            Token::LiteralString(b"a\n(b)c".to_vec())
        );
    }

    #[test]
    fn reads_hex_string_and_pads_odd_length() {
        let mut lexer = Lexer::new(b"<41 42 4>".as_slice());
        assert_eq!(
            lexer.read_token().unwrap(),
            Token::HexString(vec![0x41, 0x42, 0x40])
        );
    }

    #[test]
    fn reads_structural_tokens() {
        assert_eq!(
            lex("<< [ /Name (x) ] >>"),
            vec![
                Token::DictStart,
                Token::ArrayStart,
                Token::Name("Name".into()),
                Token::LiteralString(vec![b'x']),
                Token::ArrayEnd,
                Token::DictEnd,
            ]
        );
    }

    #[test]
    fn skips_comments() {
        let mut lexer = Lexer::new(b"42 % yorum satiri\r\n7".as_slice());
        assert_eq!(lexer.read_token().unwrap(), Token::Integer(42));
        assert_eq!(lexer.read_token().unwrap(), Token::Integer(7));
    }
}
