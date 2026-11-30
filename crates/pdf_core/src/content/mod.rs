//! İçerik akışı (content stream) çözümleme ve yorumlama katmanı.
//!
//! PDF sayfasının görünümünü üreten talimatlar bir **içerik akışı** içinde
//! ikili olarak saklanır. Bu modül akışı iki aşamada işler:
//!
//! 1. [`ContentStream`] — belirteçleri operatör/operand olarak ayrıştırır
//!    (ISO 32000-1 Bölüm 7 + Bölüm 8.9).
//! 2. [`ContentInterpreter`] — operatörleri cihaz bağımsız bir
//!    [`DisplayList`]'e çevirir.
//!
//! ```no_run
//! use pdf_core::content::{ContentInterpreter, Resources};
//!
//! # fn main() -> pdf_core::Result<()> {
//! let stream = b"0 0 100 100 re f";
//! let display = ContentInterpreter::new(Resources::default()).interpret(stream)?;
//! assert_eq!(display.len(), 1);
//! # Ok(())
//! # }
//! ```

pub mod color;
pub mod icc;
pub mod interpreter;
pub mod matrix;
pub mod optional;
pub mod path;
pub mod pattern;
pub mod resources;
pub mod state;
pub mod text;

use std::collections::BTreeMap;

pub use color::{Color, ColorSpace};
pub use interpreter::{ContentInterpreter, DisplayItem, DisplayList};
pub use matrix::Matrix;
pub use optional::{OcPolicy, OptionalContent};
pub use path::{Path, PathSegment};
pub use pattern::PatternResource;
pub use resources::Resources;
pub use state::{
    BlendMode, GraphicsState, GraphicsStateStack, LineCap, LineJoin, RenderingIntent, StrokeStyle,
    WindingRule,
};
pub use text::{FontProvider, NullFontProvider, TextChar, TextRenderingMode, TextRun, TextState};

use crate::error::{Error, Result};
use crate::lexer::{is_delimiter, is_whitespace, Token};
use crate::object::PdfObject;
use crate::parser::Parser;

/// Tek bir içerik akışı.
///
/// İçerik akışı, operatörlerle ve onların operandlarıyla gelen belirteçler
/// dizisidir. Bu tür sözdizimi nispeten basittir: operandlar her zaman
/// operatörden önce gelir.
pub struct ContentStream<'a> {
    parser: Parser<'a>,
}

impl<'a> ContentStream<'a> {
    /// `data` üzerinde içerik akışı oluşturur.
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            parser: Parser::new(data),
        }
    }

    /// Tüm operatörleri ve operandlarını sırayla üretir.
    pub fn operations(&mut self) -> Result<Vec<Operation>> {
        let mut operations = Vec::new();
        let mut operands = Vec::new();

        loop {
            match self.parser.lexer.peek_token()? {
                Token::Eof => break,
                Token::Keyword(ref keyword) if keyword == b"BI" => {
                    self.parser.lexer.read_token()?;
                    let (dict, data) = self.read_inline_image()?;
                    operations.push(Operation {
                        operator: "BI".to_string(),
                        operands: vec![PdfObject::Dictionary(dict)],
                    });
                    operations.push(Operation {
                        operator: "ID".to_string(),
                        operands: vec![PdfObject::String(data)],
                    });
                }
                Token::Keyword(_) => {
                    let token = self.parser.lexer.read_token()?;
                    if let Token::Keyword(keyword) = token {
                        let operator = String::from_utf8_lossy(&keyword).into_owned();
                        operations.push(Operation {
                            operator,
                            operands: std::mem::take(&mut operands),
                        });
                    }
                }
                _ => operands.push(self.parser.parse_object()?),
            }
        }

        Ok(operations)
    }

    /// `BI` ... `ID` ... `EI` arasındaki satır içi (inline) görüntüyü okur.
    ///
    /// Satır içi görüntünün gövdesi ikili veri olduğundan normal belirteç
    /// üretimi uygun değildir; `ID` anahtar kelimesinden sonra ham bayt
    /// dizisi taranır. Dönüş: (görüntü sözlüğü, ham piksel verisi).
    fn read_inline_image(&mut self) -> Result<(BTreeMap<String, PdfObject>, Vec<u8>)> {
        // Anahtar/değer çiftlerini `ID`'ye kadar tüket.
        let mut dict: BTreeMap<String, PdfObject> = BTreeMap::new();
        loop {
            match self.parser.lexer.peek_token()? {
                Token::Keyword(ref keyword) if keyword == b"ID" => {
                    self.parser.lexer.read_token()?;
                    break;
                }
                Token::Eof => return Err(Error::Eof),
                Token::Name(name) => {
                    self.parser.lexer.read_token()?;
                    let value = self.parser.parse_object()?;
                    dict.insert(name, value);
                }
                _ => {
                    self.parser.lexer.read_token()?;
                    self.parser.parse_object()?;
                }
            }
        }

        // `ID`'den sonraki tek boşluğu atla.
        if let Some(b) = self.parser.lexer.peek_byte() {
            if is_whitespace(b) {
                self.parser.lexer.pos += 1;
            }
        }

        // `EI` sonlandırıcısını ara.
        let data = self.parser.lexer.input();
        let start = self.parser.lexer.pos;
        let mut index = start;
        while index + 2 <= data.len() {
            if &data[index..index + 2] == b"EI" {
                let after = data.get(index + 2).copied();
                let terminated = after.is_none_or(|b| is_whitespace(b) || is_delimiter(b));
                if terminated {
                    // `EI`'den önceki ayraç boşluğu verinin parçası değildir.
                    let mut end = index;
                    while end > start && data[end - 1].is_ascii_whitespace() {
                        end -= 1;
                    }
                    let bytes = data[start..end].to_vec();
                    self.parser.lexer.pos = index + 2;
                    return Ok((dict, bytes));
                }
            }
            index += 1;
        }
        Err(Error::Eof)
    }
}

/// Tek bir içerik akışı operatörü ve operandları.
#[derive(Debug, Clone, PartialEq)]
pub struct Operation {
    /// Operatör adı (ör. `f`, `cm`, `Tj`).
    pub operator: String,

    /// Operatörden önceki operandlar.
    pub operands: Vec<PdfObject>,
}

impl Operation {
    /// `index` numaralı operandı sayısal değeriyle döndürür.
    pub fn number(&self, index: usize) -> Option<f64> {
        self.operands.get(index).and_then(PdfObject::as_real)
    }

    /// `index` numaralı operandı isim olarak döndürür.
    pub fn name(&self, index: usize) -> Option<&str> {
        self.operands.get(index).and_then(PdfObject::as_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ops(stream: &str) -> Vec<Operation> {
        let mut content = ContentStream::new(stream.as_bytes());
        content.operations().unwrap()
    }

    #[test]
    fn tokenizes_operands_and_operators() {
        let operations = ops("0 0 100 50 re f");
        assert_eq!(operations.len(), 2);
        assert_eq!(operations[0].operator, "re");
        assert_eq!(operations[0].operands.len(), 4);
        assert_eq!(operations[1].operator, "f");
        assert!(operations[1].operands.is_empty());
    }

    #[test]
    fn parses_array_operand() {
        let operations = ops("0 0 Td [(AB) -1000 (C)] TJ");
        assert_eq!(operations[1].operator, "TJ");
        assert_eq!(operations[1].operands.len(), 1);
        assert_eq!(operations[1].operands[0].as_array().unwrap().len(), 3);
    }

    #[test]
    fn parses_string_and_name_operands() {
        let operations = ops("/F1 12 Tf");
        assert_eq!(operations[0].name(0), Some("F1"));
        assert_eq!(operations[0].number(1), Some(12.0));
    }

    #[test]
    fn handles_inline_image_marker() {
        // Satır içi görüntü artık atılmaz: `BI` sözlüğü + `ID` ham verisi
        // olarak üretilir (ISO 32000-1 Bölüm 8.9.7).
        let stream = b"BI /W 2 /H 2 /CS /RGB /BPC 8 ID \x01\x02\x03\x04 EI";
        let mut content = ContentStream::new(stream);
        let operations = content.operations().unwrap();
        assert_eq!(operations.len(), 2);
        assert_eq!(operations[0].operator, "BI");
        assert_eq!(operations[1].operator, "ID");
        // Sözlük operandı korunur.
        let dict = operations[0].operands[0].as_dict().unwrap();
        assert_eq!(dict.get("W").and_then(PdfObject::as_int), Some(2));
        assert_eq!(dict.get("H").and_then(PdfObject::as_int), Some(2));
        // Ham piksel verisi korunur.
        assert_eq!(
            operations[1].operands[0],
            PdfObject::String(vec![1, 2, 3, 4])
        );
    }

    #[test]
    fn empty_stream_yields_no_operations() {
        assert!(ops("").is_empty());
        assert!(ops("   \n\t ").is_empty());
    }
}
