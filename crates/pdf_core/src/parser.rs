//! Belirteç akışını PDF nesne ağacına dönüştüren yüksek seviye ayrıştırıcı.
//!
//! Bu modül [`Lexer`] üretimini alır ve ISO 32000-1 Bölüm 7.3'teki nesneleri
//! üretir. Dolaylı referanslar (`12 0 R`) ile diziler ve sözlükler arasındaki
//! lookahead burada çözülür.
//!
//! Stream içeriği burada *okunmaz*; stream verisi bir dizi üyesi olarak
//! işlendiği için [`crate::document`] katmanına bırakılmıştır.

use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::lexer::{Lexer, Token};
use crate::object::PdfObject;

/// Belirteç akışını `PdfObject` ağacına dönüştüren ayrıştırıcı.
pub struct Parser<'a> {
    /// Altta yatan belirteç üreticisi.
    pub lexer: Lexer<'a>,
}

impl<'a> Parser<'a> {
    /// `input` üzerinde konum sıfırlı ayrıştırıcı oluşturur.
    pub fn new(input: &'a [u8]) -> Self {
        Self {
            lexer: Lexer::new(input),
        }
    }

    /// Tek bir PDF nesnesi üretir.
    ///
    /// Referans algılaması üç belirteçlik bir lookahead gerektirir: bir tamsayı
    /// okunduktan sonra konum kaydedilir; bir tamsayı ve `R` gelmezse konum
    /// geri sarılır ve değer tamsayı olarak döner.
    pub fn parse_object(&mut self) -> Result<PdfObject> {
        let mark = self.lexer.mark();
        let token = self.lexer.read_token()?;

        match token {
            Token::Integer(value) => {
                if value >= 0 {
                    let after_number = self.lexer.mark();
                    if let Ok(Token::Integer(gen)) = self.lexer.read_token() {
                        if gen >= 0 {
                            if let Ok(Token::Keyword(keyword)) = self.lexer.read_token() {
                                if keyword == b"R" {
                                    return Ok(PdfObject::Reference(value as u32, gen as u16));
                                }
                            }
                        }
                    }
                    self.lexer.reset(after_number);
                }
                Ok(PdfObject::Integer(value))
            }
            Token::Real(value) => Ok(PdfObject::Real(value)),
            Token::Name(name) => Ok(PdfObject::Name(name)),
            Token::LiteralString(bytes) => Ok(PdfObject::String(bytes)),
            Token::HexString(bytes) => Ok(PdfObject::String(bytes)),
            Token::ArrayStart => {
                let mut items = Vec::new();
                loop {
                    match self.lexer.peek_token()? {
                        Token::ArrayEnd => {
                            self.lexer.read_token()?;
                            break;
                        }
                        Token::Eof => return Err(Error::Eof),
                        _ => items.push(self.parse_object()?),
                    }
                }
                Ok(PdfObject::Array(items))
            }
            Token::DictStart => {
                let mut map = BTreeMap::new();
                loop {
                    match self.lexer.peek_token()? {
                        Token::DictEnd => {
                            self.lexer.read_token()?;
                            break;
                        }
                        Token::Eof => return Err(Error::Eof),
                        Token::Name(key) => {
                            self.lexer.read_token()?;
                            let value = self.parse_object()?;
                            map.insert(key, value);
                        }
                        _ => return Err(Error::ExpectedName),
                    }
                }
                Ok(PdfObject::Dictionary(map))
            }
            Token::Keyword(keyword) => match keyword.as_slice() {
                b"null" => Ok(PdfObject::Null),
                b"true" => Ok(PdfObject::Boolean(true)),
                b"false" => Ok(PdfObject::Boolean(false)),
                _ => {
                    self.lexer.reset(mark);
                    Err(Error::UnexpectedToken)
                }
            },
            Token::Eof => Err(Error::Eof),
            _ => Err(Error::UnexpectedToken),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> PdfObject {
        let mut parser = Parser::new(input.as_bytes());
        parser.parse_object().unwrap()
    }

    #[test]
    fn parses_null_and_booleans() {
        assert_eq!(parse("null"), PdfObject::Null);
        assert_eq!(parse("true"), PdfObject::Boolean(true));
        assert_eq!(parse("false"), PdfObject::Boolean(false));
    }

    #[test]
    fn parses_numbers() {
        assert_eq!(parse("42"), PdfObject::Integer(42));
        assert_eq!(parse("-7"), PdfObject::Integer(-7));
        assert_eq!(parse("3.1"), PdfObject::Real(3.1));
    }

    #[test]
    fn parses_indirect_reference() {
        assert_eq!(parse("12 0 R"), PdfObject::Reference(12, 0));
        assert_eq!(parse("5 3 R"), PdfObject::Reference(5, 3));
    }

    #[test]
    fn parses_array_with_mixed_values() {
        assert_eq!(
            parse("[1 2.5 (x) /Name true null]"),
            PdfObject::Array(vec![
                PdfObject::Integer(1),
                PdfObject::Real(2.5),
                PdfObject::String(vec![b'x']),
                PdfObject::Name("Name".into()),
                PdfObject::Boolean(true),
                PdfObject::Null,
            ])
        );
    }

    #[test]
    fn parses_dictionary() {
        assert_eq!(
            parse("<< /Type /Catalog /Pages 2 0 R /Count 3 >>"),
            PdfObject::Dictionary(BTreeMap::from([
                ("Type".to_string(), PdfObject::Name("Catalog".into())),
                ("Pages".to_string(), PdfObject::Reference(2, 0)),
                ("Count".to_string(), PdfObject::Integer(3)),
            ]))
        );
    }

    #[test]
    fn parses_nested_dictionary() {
        assert_eq!(
            parse("<< /Outer << /Inner 1 >> >>"),
            PdfObject::Dictionary(BTreeMap::from([(
                "Outer".to_string(),
                PdfObject::Dictionary(BTreeMap::from([(
                    "Inner".to_string(),
                    PdfObject::Integer(1)
                )]))
            )]))
        );
    }

    #[test]
    fn errors_on_bare_keyword() {
        let mut parser = Parser::new(b"endobj".as_slice());
        assert!(parser.parse_object().is_err());
    }
}
