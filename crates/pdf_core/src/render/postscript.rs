//! PostScript hesaplayıcı fonksiyonları (PDF `/FunctionType 4`).
//!
//! PDF fonksiyon tipi 4, küçük bir PostScript yığın dilini tanımlar:
//! fonksiyon gövdesi `/PostScript` anahtarındaki bir programdır ve girdiler
//! yığına konur, program çalıştırılır ve sonuçlar yığından alınır.
//!
//! Bu uygulama, PDF belgelerinde fiilen kullanılan operatör kümesini
//! destekler:
//!
//! - Aritmetik: `add`, `sub`, `mul`, `div`, `idiv`, `mod`, `neg`, `abs`,
//!   `sqrt`, `sin`, `cos`, `atan`, `exp`, `ln`, `log`, `round`, `truncate`,
//!   `floor`, `ceiling`
//! - Yığın: `exch`, `pop`, `dup`, `copy`, `index`, `roll`
//! - Karşılaştırma: `eq`, `ne`, `gt`, `ge`, `lt`, `le`
//! - Mantık: `and`, `or`, `not`, `xor`
//! - Denetim akışı: `if`, `ifelse`
//! - Değişkenler: `load` (`/name`), `store` (`/name value`)
//! - Değerler: sayılar, dizeler (`(text)`), boole değerler
//!
//! Desteklenmeyen bir operatör çalıştırma sırasında hata üretir ve fonksiyon
//! "başarısız" olarak işaretlenir.

use std::collections::BTreeMap;

use crate::object::PdfObject;

/// Yığın üzerindeki değer.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Sayı.
    Number(f64),
    /// Boole değer (`true`/`false`).
    Boolean(bool),
    /// Dize.
    Str(Vec<u8>),
    /// İsim (`/foo`).
    Name(String),
    /// Operatör (`add`).
    Operator(String),
}

impl Value {
    /// Sayısal değere dönüştürür.
    fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(value) => Some(*value),
            Value::Boolean(value) => Some(if *value { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    /// Boole değere dönüştürür.
    fn as_boolean(&self) -> Option<bool> {
        match self {
            Value::Boolean(value) => Some(*value),
            Value::Number(value) => Some(*value != 0.0),
            _ => None,
        }
    }
}

/// PostScript hesaplayıcı hatası.
#[derive(Debug, Clone, PartialEq)]
pub enum CalculatorError {
    /// Bilinmeyen operatör.
    UnknownOperator(String),
    /// Yığın yetersiz.
    StackUnderflow,
    /// Yığın taşması.
    StackOverflow,
    /// Geçersiz işlenen.
    TypeMismatch,
    /// Tanımsız değişken.
    UndefinedVariable(String),
    /// Program sözdizimi hatası.
    Syntax(String),
}

/// PostScript hesaplayıcı.
pub struct Calculator {
    stack: Vec<Value>,
    variables: BTreeMap<String, Value>,
    /// Çalıştırma adımı sınırı (sonsuz döngü koruması).
    max_steps: usize,
}

impl Default for Calculator {
    fn default() -> Self {
        Self::new()
    }
}

impl Calculator {
    /// Yeni hesaplayıcı oluşturur.
    pub fn new() -> Self {
        Self {
            stack: Vec::new(),
            variables: BTreeMap::new(),
            max_steps: 10_000,
        }
    }

    /// Programı çalıştırır ve yığını döndürür.
    pub fn run(&mut self, program: &[u8]) -> Result<Vec<Value>, CalculatorError> {
        self.run_with_inputs(program, &[])
    }

    /// Girdileri yığının altına koyup programı çalıştırır.
    ///
    /// PDF fonksiyon tipi 4 için: girdiler yığına konur, program çalışır ve
    /// sonuçlar yığının tepesinden alınır.
    pub fn run_with_inputs(
        &mut self,
        program: &[u8],
        inputs: &[f64],
    ) -> Result<Vec<Value>, CalculatorError> {
        for value in inputs {
            self.push(Value::Number(*value));
        }
        let tokens = tokenize(program)?;
        self.exec_tokens(tokens)
    }

    /// Belirteç listesini çalıştırır.
    ///
    /// Program tek bir prosedürden (`{ ... }`) oluşuyorsa gövdesi doğrudan
    /// çalıştırılır — PDF'te PostScript fonksiyon programı bu biçimdedir.
    fn exec_tokens(&mut self, tokens: Vec<Token>) -> Result<Vec<Value>, CalculatorError> {
        if tokens.len() == 1 {
            if let Token::String(body) = &tokens[0] {
                let inner = tokenize(body)?;
                return self.exec_tokens(inner);
            }
        }
        let mut steps = 0usize;
        for token in tokens {
            steps += 1;
            if steps > self.max_steps {
                return Err(CalculatorError::StackOverflow);
            }
            self.execute(token)?;
        }
        Ok(std::mem::take(&mut self.stack))
    }

    /// Tek bir belirteci çalıştırır.
    fn execute(&mut self, token: Token) -> Result<(), CalculatorError> {
        match token {
            Token::Number(value) => self.push(Value::Number(value)),
            Token::NameLiteral(name) => {
                // `/foo` — sabit isim (tanım veya yükleme).
                self.push(Value::Name(name));
            }
            Token::Name(name) => {
                // `foo` — değişken ya da operatör.
                if let Some(value) = self.variables.get(&name) {
                    let value = value.clone();
                    self.push(value);
                } else {
                    self.operator(&name)?;
                }
            }
            Token::String(bytes) => self.push(Value::Str(bytes)),
        }
        Ok(())
    }

    /// Yığına değer ekler.
    fn push(&mut self, value: Value) {
        if self.stack.len() >= 256 {
            return;
        }
        self.stack.push(value);
    }

    /// Yığının tepesinden değer alır.
    fn pop(&mut self) -> Result<Value, CalculatorError> {
        self.stack.pop().ok_or(CalculatorError::StackUnderflow)
    }

    /// İki değer alır (yığın sırası: önce üstteki).
    fn pop2(&mut self) -> Result<(Value, Value), CalculatorError> {
        let first = self.pop()?;
        let second = self.pop()?;
        Ok((first, second))
    }

    /// Operatörü çalıştırır.
    fn operator(&mut self, name: &str) -> Result<(), CalculatorError> {
        match name {
            // --- Aritmetik ---
            "add" => {
                let (a, b) = self.pop2()?;
                let (a, b) = (a.as_number(), b.as_number());
                let (a, b) = (
                    a.ok_or(CalculatorError::TypeMismatch)?,
                    b.ok_or(CalculatorError::TypeMismatch)?,
                );
                self.push(Value::Number(a + b));
            }
            "sub" => {
                let (a, b) = self.pop2()?;
                let a = a.as_number().ok_or(CalculatorError::TypeMismatch)?;
                let b = b.as_number().ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(b - a));
            }
            "mul" => {
                let (a, b) = self.pop2()?;
                let a = a.as_number().ok_or(CalculatorError::TypeMismatch)?;
                let b = b.as_number().ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a * b));
            }
            "div" => {
                let (a, b) = self.pop2()?;
                let a = a.as_number().ok_or(CalculatorError::TypeMismatch)?;
                let b = b.as_number().ok_or(CalculatorError::TypeMismatch)?;
                if a == 0.0 {
                    return Err(CalculatorError::TypeMismatch);
                }
                // `num1 num2 div` -> num1 / num2 (yığında num2 üstte).
                self.push(Value::Number(b / a));
            }
            "idiv" => {
                let (a, b) = self.pop2()?;
                let a = a.as_number().ok_or(CalculatorError::TypeMismatch)?;
                let b = b.as_number().ok_or(CalculatorError::TypeMismatch)?;
                if a == 0.0 {
                    return Err(CalculatorError::TypeMismatch);
                }
                self.push(Value::Number((b / a).trunc()));
            }
            "mod" => {
                let (a, b) = self.pop2()?;
                let a = a.as_number().ok_or(CalculatorError::TypeMismatch)?;
                let b = b.as_number().ok_or(CalculatorError::TypeMismatch)?;
                if a == 0.0 {
                    return Err(CalculatorError::TypeMismatch);
                }
                self.push(Value::Number(b - a * (b / a).trunc()));
            }
            "neg" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(-a));
            }
            "abs" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.abs()));
            }
            "sqrt" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.sqrt()));
            }
            "sin" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.to_radians().sin()));
            }
            "cos" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.to_radians().cos()));
            }
            "atan" => {
                let (a, b) = self.pop2()?;
                let a = a.as_number().ok_or(CalculatorError::TypeMismatch)?;
                let b = b.as_number().ok_or(CalculatorError::TypeMismatch)?;
                // PostScript: `num den atan` -> atan(num/den) derece cinsinden
                // (yığında `den` üstte).
                self.push(Value::Number((b / a).atan().to_degrees()));
            }
            "exp" => {
                let (a, b) = self.pop2()?;
                let a = a.as_number().ok_or(CalculatorError::TypeMismatch)?;
                let b = b.as_number().ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(b.powf(a)));
            }
            "ln" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.ln()));
            }
            "log" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.log10()));
            }
            "round" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.round()));
            }
            "truncate" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.trunc()));
            }
            "floor" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.floor()));
            }
            "ceiling" => {
                let a = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Number(a.ceil()));
            }

            // --- Yığın ---
            "exch" => {
                let (a, b) = self.pop2()?;
                self.push(a);
                self.push(b);
            }
            "pop" => {
                self.pop()?;
            }
            "dup" => {
                let a = self.pop()?;
                self.push(a.clone());
                self.push(a);
            }
            "copy" => {
                let count = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)? as usize;
                if count > self.stack.len() {
                    return Err(CalculatorError::StackUnderflow);
                }
                let start = self.stack.len() - count;
                let items: Vec<Value> = self.stack[start..].to_vec();
                for item in items {
                    self.push(item);
                }
            }
            "index" => {
                let index = self
                    .pop()?
                    .as_number()
                    .ok_or(CalculatorError::TypeMismatch)? as usize;
                if index >= self.stack.len() {
                    return Err(CalculatorError::StackUnderflow);
                }
                let value = self.stack[self.stack.len() - 1 - index].clone();
                self.push(value);
            }
            "roll" => {
                let (count, shift) = self.pop2()?;
                let count = count.as_number().ok_or(CalculatorError::TypeMismatch)? as usize;
                let shift = shift.as_number().ok_or(CalculatorError::TypeMismatch)? as i64;
                if count > self.stack.len() {
                    return Err(CalculatorError::StackUnderflow);
                }
                let start = self.stack.len() - count;
                let mut items: Vec<Value> = self.stack.drain(start..).collect();
                if !items.is_empty() {
                    let len = items.len() as i64;
                    let shift = shift.rem_euclid(len) as usize;
                    items.rotate_right(shift);
                }
                self.stack.extend(items);
            }

            // --- Karşılaştırma ---
            "eq" | "ne" | "gt" | "ge" | "lt" | "le" => {
                // `num1 num2 op` — yığında `num2` üsttedir.
                let (a, b) = self.pop2()?;
                let result = match name {
                    "eq" => a == b,
                    "ne" => a != b,
                    _ => {
                        let a = a.as_number().ok_or(CalculatorError::TypeMismatch)?;
                        let b = b.as_number().ok_or(CalculatorError::TypeMismatch)?;
                        match name {
                            "gt" => b > a,
                            "ge" => b >= a,
                            "lt" => b < a,
                            _ => b <= a,
                        }
                    }
                };
                self.push(Value::Boolean(result));
            }

            // --- Mantık ---
            "and" | "or" | "xor" => {
                let (a, b) = self.pop2()?;
                let a = a.as_boolean().ok_or(CalculatorError::TypeMismatch)?;
                let b = b.as_boolean().ok_or(CalculatorError::TypeMismatch)?;
                let result = match name {
                    "and" => a && b,
                    "or" => a || b,
                    _ => a != b,
                };
                self.push(Value::Boolean(result));
            }
            "not" => {
                let a = self
                    .pop()?
                    .as_boolean()
                    .ok_or(CalculatorError::TypeMismatch)?;
                self.push(Value::Boolean(!a));
            }

            // --- Denetim akışı ---
            "if" => {
                // `bool proc if` — yığında `proc` üsttedir.
                let (procedure, condition) = self.pop2()?;
                let condition = condition
                    .as_boolean()
                    .ok_or(CalculatorError::TypeMismatch)?;
                if condition {
                    self.run_procedure(&procedure)?;
                }
            }
            "ifelse" => {
                // `bool proc1 proc2 ifelse` — yığında `proc2` üsttedir.
                let (false_proc, true_proc, condition) = self.pop3()?;
                let condition = condition
                    .as_boolean()
                    .ok_or(CalculatorError::TypeMismatch)?;
                let procedure = if condition { true_proc } else { false_proc };
                self.run_procedure(&procedure)?;
            }

            // --- Değişkenler ---
            "store" | "def" => {
                // `/name value store` — yığında `value` üsttedir.
                let (value, name) = self.pop2()?;
                let Value::Name(name) = name else {
                    return Err(CalculatorError::TypeMismatch);
                };
                self.variables.insert(name, value);
            }
            "load" => {
                let name = self.pop()?;
                let Value::Name(name) = name else {
                    return Err(CalculatorError::TypeMismatch);
                };
                let value = self
                    .variables
                    .get(&name)
                    .cloned()
                    .ok_or(CalculatorError::UndefinedVariable(name))?;
                self.push(value);
            }

            other => return Err(CalculatorError::UnknownOperator(other.to_string())),
        }
        Ok(())
    }

    /// Üç değer alır.
    fn pop3(&mut self) -> Result<(Value, Value, Value), CalculatorError> {
        let first = self.pop()?;
        let second = self.pop()?;
        let third = self.pop()?;
        Ok((first, second, third))
    }

    /// Yığındaki bir prosedürü çalıştırır.
    fn run_procedure(&mut self, procedure: &Value) -> Result<(), CalculatorError> {
        let Value::Str(bytes) = procedure else {
            return Err(CalculatorError::TypeMismatch);
        };
        let tokens = tokenize(bytes)?;
        for token in tokens {
            self.execute(token)?;
        }
        Ok(())
    }
}

/// Hesaplayıcı belirteci.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    /// Değişken/operatör adı (`foo`).
    Name(String),
    /// Sabit isim (`/foo`).
    NameLiteral(String),
    String(Vec<u8>),
}

/// PostScript programını belirteçlere ayırır.
fn tokenize(program: &[u8]) -> Result<Vec<Token>, CalculatorError> {
    let mut tokens = Vec::new();
    let mut index = 0usize;
    while index < program.len() {
        let byte = program[index];
        match byte {
            b' ' | b'\t' | b'\r' | b'\n' | b'\x00' | b'\x0c' => index += 1,
            b'%' => {
                // Yorum satırı.
                while index < program.len() && program[index] != b'\n' {
                    index += 1;
                }
            }
            b'(' => {
                // Dize: parantez içinde, kaçışlar desteklenir.
                index += 1;
                let mut depth = 1usize;
                let mut bytes = Vec::new();
                while index < program.len() {
                    let current = program[index];
                    index += 1;
                    match current {
                        b'\\' => {
                            let Some(escaped) = program.get(index).copied() else {
                                break;
                            };
                            index += 1;
                            match escaped {
                                b'n' => bytes.push(b'\n'),
                                b'r' => bytes.push(b'\r'),
                                b't' => bytes.push(b'\t'),
                                b'b' => bytes.push(0x08),
                                b'f' => bytes.push(0x0C),
                                b'(' => bytes.push(b'('),
                                b')' => bytes.push(b')'),
                                b'\\' => bytes.push(b'\\'),
                                b'\n' => {}
                                b'\r' => {
                                    if program.get(index) == Some(&b'\n') {
                                        index += 1;
                                    }
                                }
                                b'0'..=b'7' => {
                                    let mut value = (escaped - b'0') as u32;
                                    for _ in 0..2 {
                                        match program.get(index) {
                                            Some(digit @ b'0'..=b'7') => {
                                                value = value * 8 + (digit - b'0') as u32;
                                                index += 1;
                                            }
                                            _ => break,
                                        }
                                    }
                                    bytes.push((value & 0xFF) as u8);
                                }
                                other => bytes.push(other),
                            }
                        }
                        b'(' => {
                            depth += 1;
                            bytes.push(current);
                        }
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                            bytes.push(current);
                        }
                        other => bytes.push(other),
                    }
                }
                tokens.push(Token::String(bytes));
            }
            b'{' => {
                // Prosedür gövdesi: eşleşen `}` kadar okunur.
                index += 1;
                let start = index;
                let mut depth = 1usize;
                while index < program.len() {
                    match program[index] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    index += 1;
                }
                tokens.push(Token::String(program[start..index].to_vec()));
                index += 1;
            }
            b'/' => {
                index += 1;
                let start = index;
                while index < program.len() && !is_delimiter(program[index]) {
                    index += 1;
                }
                tokens.push(Token::NameLiteral(
                    String::from_utf8_lossy(&program[start..index]).into_owned(),
                ));
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => {
                let start = index;
                index += 1;
                while index < program.len() && !is_delimiter(program[index]) {
                    index += 1;
                }
                let text = String::from_utf8_lossy(&program[start..index]).into_owned();
                let value = text
                    .parse::<f64>()
                    .map_err(|_| CalculatorError::Syntax(text.clone()))?;
                tokens.push(Token::Number(value));
            }
            _ => {
                let start = index;
                while index < program.len() && !is_delimiter(program[index]) {
                    index += 1;
                }
                if index == start {
                    index += 1;
                    continue;
                }
                // Çıplak isim: değişken ya da operatör.
                tokens.push(Token::Name(
                    String::from_utf8_lossy(&program[start..index]).into_owned(),
                ));
            }
        }
    }
    Ok(tokens)
}

/// PostScript ayırıcı karakteri mi?
fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b' ' | b'\t'
            | b'\r'
            | b'\n'
            | b'\x00'
            | b'\x0c'
            | b'('
            | b')'
            | b'<'
            | b'>'
            | b'['
            | b']'
            | b'{'
            | b'}'
            | b'/'
            | b'%'
    )
}

/// PDF fonksiyon sözlüğünden PostScript hesaplayıcıyı kurar.
///
/// Sözlük `PostScript` ve `Range` anahtarlarını içermelidir.
pub fn calculator_from_dict(dict: &BTreeMap<String, PdfObject>) -> Option<(Calculator, Vec<f64>)> {
    let _program = dict.get("PostScript")?.as_string_bytes()?.to_vec();
    let range = dict
        .get("Range")
        .and_then(PdfObject::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_real().unwrap_or(0.0))
                .collect::<Vec<f64>>()
        })
        .unwrap_or_default();
    Some((Calculator::new(), range))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(program: &str) -> Vec<Value> {
        let mut calculator = Calculator::new();
        calculator
            .run(program.as_bytes())
            .expect("program çalışmalı")
    }

    fn number(program: &str) -> f64 {
        match eval(program).first() {
            Some(Value::Number(value)) => *value,
            other => panic!("sayı bekleniyordu: {other:?}"),
        }
    }

    #[test]
    fn arithmetic_operators_work() {
        assert!((number("3 4 add") - 7.0).abs() < 1e-9);
        assert!((number("3 4 sub") + 1.0).abs() < 1e-9);
        assert!((number("3 4 mul") - 12.0).abs() < 1e-9);
        assert!((number("3 4 div") - 0.75).abs() < 1e-9);
        assert!((number("7 3 idiv") - 2.0).abs() < 1e-9);
        assert!((number("7 3 mod") - 1.0).abs() < 1e-9);
        assert!((number("3 neg") + 3.0).abs() < 1e-9);
        assert!((number("3 abs") - 3.0).abs() < 1e-9);
    }

    #[test]
    fn stack_operators_work() {
        assert!((number("3 4 exch sub") - 1.0).abs() < 1e-9);
        assert!((number("3 dup add") - 6.0).abs() < 1e-9);
        // `n index`: yığının tepesinden n. eleman.
        assert_eq!(
            eval("3 4 5 1 index"),
            vec![
                Value::Number(3.0),
                Value::Number(4.0),
                Value::Number(5.0),
                Value::Number(4.0)
            ]
        );
        // `j n roll`: yığının tepesindeki n elemanı j kadar döndürür.
        assert_eq!(
            eval("1 2 3 1 3 roll"),
            vec![Value::Number(3.0), Value::Number(1.0), Value::Number(2.0)]
        );
    }

    #[test]
    fn comparison_operators_work() {
        assert_eq!(eval("1 1 eq"), vec![Value::Boolean(true)]);
        assert_eq!(eval("1 2 lt"), vec![Value::Boolean(true)]);
        assert_eq!(eval("1 2 gt"), vec![Value::Boolean(false)]);
    }

    #[test]
    fn control_flow_works() {
        // `if`: koşul doğruysa prosedür çalıştırılır.
        assert!((number("1 {2} if") - 2.0).abs() < 1e-9);
        assert_eq!(eval("0 {2} if").len(), 0);
        // `ifelse`: koşula göre prosedür seçilir.
        assert!((number("1 {2} {3} ifelse") - 2.0).abs() < 1e-9);
        assert!((number("0 {2} {3} ifelse") - 3.0).abs() < 1e-9);
    }

    #[test]
    fn variables_can_be_stored_and_loaded() {
        let mut calculator = Calculator::new();
        calculator.run(b"/val 42 store").unwrap();
        let result = calculator.run(b"/val load").unwrap();
        assert_eq!(result, vec![Value::Number(42.0)]);
    }

    #[test]
    fn def_operator_defines_variables() {
        let mut calculator = Calculator::new();
        calculator.run(b"/val 42 def").unwrap();
        let result = calculator.run(b"/val load").unwrap();
        assert_eq!(result, vec![Value::Number(42.0)]);
    }

    #[test]
    fn unknown_operator_is_reported() {
        let mut calculator = Calculator::new();
        let error = calculator.run(b"1 2 frobnicate").unwrap_err();
        assert_eq!(error, CalculatorError::UnknownOperator("frobnicate".into()));
    }

    #[test]
    fn stack_underflow_is_reported() {
        let mut calculator = Calculator::new();
        let error = calculator.run(b"add").unwrap_err();
        assert_eq!(error, CalculatorError::StackUnderflow);
    }

    #[test]
    fn comments_are_ignored() {
        assert!((number("% yorum\n42") - 42.0).abs() < 1e-9);
    }

    #[test]
    fn strings_are_tokenized() {
        let result = eval("(hello) dup");
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], Value::Str(b"hello".to_vec()));
    }
}
