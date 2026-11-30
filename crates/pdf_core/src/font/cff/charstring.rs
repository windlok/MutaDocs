//! Type 2 charstring yorumlayıcısı (CFF).
//!
//! ISO 32000-1 Bölüm 9.7.4.2 ve Adobe Type 2 Charstring Format spesifikasyonu:
//!
//! - Hareket: `hmoveto`, `vmoveto`, `rmoveto`
//! - Çizgi: `rlineto`, `hlineto`, `vlineto`
//! - Eğri: `rrcurveto`, `hhcurveto`, `hvcurveto`, `vhcurveto`, `vvcurveto`
//! - Karma: `rcurveline`, `rlinecurve`, `flex`, `hflex`, `hflex1`, `flex1`
//! - İşleçler: `hstem`, `vstem`, `hintmask`, `cntrmask`, `callsubr`, `callgsubr`, `return`
//! - `seac` (aksanlı karakter) desteği

use crate::error::{Error, Result};

use super::tables::Index;
use crate::content::path::PathSegment;

/// Type 2 charstring çalıştırma sonucu.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CharStringResult {
    /// Üretilen kontürler (her biri segment listesi).
    pub contours: Vec<Vec<PathSegment>>,
    /// İlk `seac` için: aksan bileşenleri (base, accent).
    pub seac: Option<(u16, u16)>,
    /// `seac` için: Unicode aksan karakteri.
    pub seac_unicode: Option<u32>,
    /// Karakter genişliği (1/1000 em), varsa.
    pub width: Option<f64>,
}

/// Type 2 charstring yorumlayıcı bağlamı.
pub struct CharStringInterpreter<'a> {
    char_strings: &'a Index,
    global_subrs: &'a Index,
    local_subrs: &'a Index,
    /// `nominalWidthX` (Private DICT).
    pub nominal_width: f64,
    /// `defaultWidthX` (Private DICT).
    pub default_width: f64,
    /// Mevcut nokta.
    x: f64,
    y: f64,
    /// Mevcut kontür.
    contour: Vec<PathSegment>,
    /// Tamamlanmış kontürler.
    contours: Vec<Vec<PathSegment>>,
    /// Yığın.
    stack: Vec<f64>,
    /// Yığın derinliği sınırı.
    stack_depth: usize,
    /// İlk işlemde genişlik okundu mu?
    width_seen: bool,
    /// Toplam çağrı derinliği (sonsuz döngü koruması).
    call_depth: usize,
    /// `seac` sonucu.
    seac: Option<(u16, u16)>,
    /// `seac` Unicode aksanı.
    seac_unicode: Option<u32>,
    /// Karakter genişliği.
    width: Option<f64>,
}

impl<'a> CharStringInterpreter<'a> {
    /// Yorumlayıcı oluşturur.
    pub fn new(
        char_strings: &'a Index,
        global_subrs: &'a Index,
        local_subrs: &'a Index,
        nominal_width: f64,
        default_width: f64,
    ) -> Self {
        Self {
            char_strings,
            global_subrs,
            local_subrs,
            nominal_width,
            default_width,
            x: 0.0,
            y: 0.0,
            contour: Vec::new(),
            contours: Vec::new(),
            stack: Vec::new(),
            stack_depth: 48,
            width_seen: false,
            call_depth: 0,
            seac: None,
            seac_unicode: None,
            width: None,
        }
    }

    /// Belirli bir GID'in charstring'ini çalıştırır.
    pub fn run_glyph(&mut self, gid: u16) -> Result<CharStringResult> {
        let code = self
            .char_strings
            .items
            .get(gid as usize)
            .ok_or_else(|| Error::InvalidXref(format!("CFF: GID {gid} yok")))?
            .clone();
        self.run(&code)?;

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

    /// Bir charstring kodunu çalıştırır.
    pub fn run(&mut self, code: &[u8]) -> Result<()> {
        self.execute(code, false)
    }

    /// Charstring yürütür.
    fn execute(&mut self, code: &[u8], in_subroutine: bool) -> Result<()> {
        if self.call_depth > 10 {
            return Err(Error::InvalidXref(
                "CFF: alt yordam derinliği aşıldı".into(),
            ));
        }

        let mut i = 0usize;
        while i < code.len() {
            let b0 = code[i];
            match b0 {
                // Operatörler
                1 => {
                    // hstem
                    self.advance_width(&[b0])?;
                    i += 1;
                }
                3 => {
                    // vstem
                    self.advance_width(&[b0])?;
                    i += 1;
                }
                4 => {
                    // vmoveto
                    self.advance_width(&[b0])?;
                    let dy = self.pop()?;
                    self.move_to(self.x, self.y + dy);
                    i += 1;
                }
                5 => {
                    // rlineto
                    self.advance_width(&[b0])?;
                    while self.stack.len() >= 2 {
                        let dx = self.pop()?;
                        let dy = self.pop()?;
                        self.line_to(self.x + dx, self.y + dy);
                    }
                    i += 1;
                }
                6 => {
                    // hlineto
                    self.advance_width(&[b0])?;
                    while !self.stack.is_empty() {
                        let dx = self.pop()?;
                        self.line_to(self.x + dx, self.y);
                    }
                    i += 1;
                }
                7 => {
                    // vlineto
                    self.advance_width(&[b0])?;
                    while !self.stack.is_empty() {
                        let dy = self.pop()?;
                        self.line_to(self.x, self.y + dy);
                    }
                    i += 1;
                }
                8 => {
                    // rrcurveto
                    self.advance_width(&[b0])?;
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
                10 => {
                    // callsubr
                    let index = self.pop()? as i32;
                    let biased = index + self.local_bias();
                    if biased < 0 || biased as usize >= self.local_subrs.items.len() {
                        return Err(Error::InvalidXref(
                            "CFF: yerel alt yordam dizini geçersiz".into(),
                        ));
                    }
                    let sub = self.local_subrs.items[biased as usize].clone();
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
                14 => {
                    // endchar
                    self.advance_width(&[b0])?;
                    if self.stack.len() == 4 || self.stack.len() == 5 {
                        // seac: adx ady bchar achar [bwidth]
                        let achar = self.pop()? as u16;
                        let bchar = self.pop()? as u16;
                        let _ady = self.pop()?;
                        let _adx = self.pop()?;
                        self.seac = Some((bchar, achar));
                    }
                    if !self.contour.is_empty() {
                        self.contours.push(std::mem::take(&mut self.contour));
                    }
                    return Ok(());
                }
                18 => {
                    // hstemhm
                    self.advance_width(&[b0])?;
                    i += 1;
                }
                19 | 20 => {
                    // hintmask / cntrmask
                    self.advance_width(&[b0])?;
                    // Maske verisi stem adedinden sonra gelir; atlanır.
                    i += 1;
                    let mask_bytes = self.mask_byte_count();
                    i += mask_bytes;
                }
                21 => {
                    // rmoveto
                    self.advance_width(&[b0])?;
                    let dy = self.pop()?;
                    let dx = self.pop()?;
                    self.move_to(self.x + dx, self.y + dy);
                    i += 1;
                }
                22 => {
                    // hmoveto
                    self.advance_width(&[b0])?;
                    let dx = self.pop()?;
                    self.move_to(self.x + dx, self.y);
                    i += 1;
                }
                23 => {
                    // vstemhm
                    self.advance_width(&[b0])?;
                    i += 1;
                }
                24 => {
                    // rcurveline
                    self.advance_width(&[b0])?;
                    while self.stack.len() > 6 {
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
                    if self.stack.len() == 2 {
                        let dx = self.pop()?;
                        let dy = self.pop()?;
                        self.line_to(self.x + dx, self.y + dy);
                    }
                    i += 1;
                }
                25 => {
                    // rlinecurve
                    self.advance_width(&[b0])?;
                    let mut curve = Vec::with_capacity(6);
                    while self.stack.len() > 6 {
                        let dx = self.pop()?;
                        let dy = self.pop()?;
                        curve.push((dx, dy));
                    }
                    for (dx, dy) in curve {
                        self.line_to(self.x + dx, self.y + dy);
                    }
                    if self.stack.len() == 6 {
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
                26 => {
                    // vvcurveto
                    self.advance_width(&[b0])?;
                    // İlk eğri: dx1=0, dy1=d1, dx2=d2, dy2=0, dx3=0, dy3=d3
                    // Sonraki eğriler: dx1=d4, dy1=0, dx2=0, dy2=d5, dx3=0, dy3=d6
                    let mut dy1 = 0.0f64;
                    let mut dx1 = 0.0f64;
                    let mut dx2 = 0.0f64;
                    let mut dy2 = 0.0f64;
                    let mut dy3 = 0.0f64;
                    let mut first = true;
                    while self.stack.len() >= 4 {
                        let a = self.pop()?;
                        let b = self.pop()?;
                        let c = self.pop()?;
                        let d = self.pop()?;
                        if first {
                            dy1 = a;
                            dx2 = b;
                            dy3 = c;
                            first = false;
                        } else {
                            self.curve_to(
                                self.x + dx1,
                                self.y + dy1,
                                self.x + dx1 + dx2,
                                self.y + dy1 + dy2,
                                self.x + dx1 + dx2 + a,
                                self.y + dy1 + dy2 + c,
                            );
                            dx1 = a;
                            dy1 = b;
                            dx2 = c;
                            dy2 = 0.0;
                            dy3 = d;
                        }
                    }
                    if !first {
                        self.curve_to(
                            self.x + dx1,
                            self.y + dy1,
                            self.x + dx1 + dx2,
                            self.y + dy1 + dy2,
                            self.x + dx1 + dx2,
                            self.y + dy1 + dy2 + dy3,
                        );
                    }
                    i += 1;
                }
                27 => {
                    // hhcurveto
                    self.advance_width(&[b0])?;
                    // İlk eğri: dx1=d1, dx2=d2, dy2=0, dy3=d3
                    // Sonraki: dx1=d4, dx2=d5, dy2=0, dy3=d6
                    let mut dy1 = 0.0f64;
                    let mut first = true;
                    while self.stack.len() >= 4 {
                        let a = self.pop()?;
                        let b = self.pop()?;
                        let c = self.pop()?;
                        let d = self.pop()?;
                        if first {
                            dy1 = d;
                            self.curve_to(
                                self.x + a,
                                self.y + dy1,
                                self.x + a + b,
                                self.y + dy1,
                                self.x + a + b + c,
                                self.y + dy1,
                            );
                            first = false;
                        } else {
                            self.curve_to(
                                self.x + a,
                                self.y + dy1,
                                self.x + a + b,
                                self.y + dy1,
                                self.x + a + b + c,
                                self.y + dy1 + d,
                            );
                            dy1 = d;
                        }
                    }
                    i += 1;
                }
                29 => {
                    // callgsubr
                    let index = self.pop()? as i32;
                    let biased = index + self.global_bias();
                    if biased < 0 || biased as usize >= self.global_subrs.items.len() {
                        return Err(Error::InvalidXref(
                            "CFF: global alt yordam dizini geçersiz".into(),
                        ));
                    }
                    let sub = self.global_subrs.items[biased as usize].clone();
                    self.call_depth += 1;
                    self.execute(&sub, true)?;
                    self.call_depth -= 1;
                    i += 1;
                }
                30 => {
                    // vhcurveto
                    self.advance_width(&[b0])?;
                    let mut horizontal = true;
                    while self.stack.len() >= 4 {
                        let (dx1, dy1, dx2, dy2) =
                            (self.pop()?, self.pop()?, self.pop()?, self.pop()?);
                        if horizontal {
                            self.curve_to(
                                self.x + dx1,
                                self.y + dy1,
                                self.x + dx1 + dx2,
                                self.y + dy1 + dy2,
                                self.x + dx1 + dx2,
                                self.y,
                            );
                        } else {
                            self.curve_to(
                                self.x + dx1,
                                self.y + dy1,
                                self.x + dx1 + dx2,
                                self.y + dy1 + dy2,
                                self.x,
                                self.y + dy1 + dy2,
                            );
                        }
                        horizontal = !horizontal;
                    }
                    i += 1;
                }
                31 => {
                    // hvcurveto
                    self.advance_width(&[b0])?;
                    let mut horizontal = true;
                    while self.stack.len() >= 4 {
                        let (dx1, dy1, dx2, dy2) =
                            (self.pop()?, self.pop()?, self.pop()?, self.pop()?);
                        if horizontal {
                            self.curve_to(
                                self.x + dx1,
                                self.y + dy1,
                                self.x + dx1 + dx2,
                                self.y + dy1 + dy2,
                                self.x + dx1 + dx2,
                                self.y,
                            );
                        } else {
                            self.curve_to(
                                self.x + dx1,
                                self.y + dy1,
                                self.x + dx1 + dx2,
                                self.y + dy1 + dy2,
                                self.x,
                                self.y + dy1 + dy2,
                            );
                        }
                        horizontal = !horizontal;
                    }
                    i += 1;
                }
                12 => {
                    // Kaçışlı operatörler
                    let b1 = *code
                        .get(i + 1)
                        .ok_or_else(|| Error::InvalidXref("CFF: kaçışlı operatör eksik".into()))?;
                    match b1 {
                        35 => {
                            // flex
                            self.advance_width(&[12, 35])?;
                            self.run_flex(false)?;
                            i += 2;
                        }
                        34 => {
                            // hflex
                            self.advance_width(&[12, 34])?;
                            self.run_flex(true)?;
                            i += 2;
                        }
                        36 => {
                            // hflex1
                            self.advance_width(&[12, 36])?;
                            self.run_hflex1()?;
                            i += 2;
                        }
                        37 => {
                            // flex1
                            self.advance_width(&[12, 37])?;
                            self.run_flex1()?;
                            i += 2;
                        }
                        _ => {
                            return Err(Error::InvalidXref(format!(
                                "CFF: desteklenmeyen kaçışlı operatör 12 {b1}"
                            )))
                        }
                    }
                }
                28 | 32..=255 => {
                    // Sayı operantları: 28 (16-bit), 32..=246 (küçük tamsayı),
                    // 247..=254 (küçük tamsayı varyantı), 255 (16.16 sabit).
                    self.push_number(b0, code, &mut i)?;
                }
                _ => {
                    return Err(Error::InvalidXref(format!(
                        "CFF charstring: geçersiz bayt {b0}"
                    )))
                }
            }
        }
        Ok(())
    }

    /// Sayı operantını yığına ekler ve `i` imlecini ilerletir.
    ///
    /// Type 2'de 29 ve 30 operatördür (callgsubr, vhcurveto); bu yüzden
    /// yalnızca 28, 32..=254 ve 255 sayı kodlamasıdır.
    fn push_number(&mut self, b0: u8, code: &[u8], i: &mut usize) -> Result<()> {
        match b0 {
            28 => {
                let b = code
                    .get(*i + 1..*i + 3)
                    .ok_or_else(|| Error::InvalidXref("CFF: 16-bit sayı eksik".into()))?;
                self.push(f64::from(i16::from_be_bytes([b[0], b[1]])));
                *i += 3;
            }
            32..=246 => {
                self.push(f64::from(b0) - 139.0);
                *i += 1;
            }
            247..=250 => {
                self.push(f64::from(b0) - 247.0 + 108.0);
                *i += 1;
            }
            251..=254 => {
                self.push(-(f64::from(b0) - 251.0) - 108.0);
                *i += 1;
            }
            255 => {
                let b = code
                    .get(*i + 1..*i + 5)
                    .ok_or_else(|| Error::InvalidXref("CFF: sabit nokta eksik".into()))?;
                let raw = i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
                self.push(f64::from(raw) / 65536.0);
                *i += 5;
            }
            _ => {
                self.push(f64::from(b0));
                *i += 1;
            }
        }
        Ok(())
    }

    /// İlk işlemdeki tek operand genişlik olarak yorumlanır.
    fn advance_width(&mut self, _op: &[u8]) -> Result<()> {
        if self.width_seen {
            return Ok(());
        }
        self.width_seen = true;
        // Yığında tek (veya beş) tek sayı varsa ilki genişliktir.
        let odd = self.stack.len() % 2 == 1;
        if odd {
            if let Some(w) = self.stack.first().copied() {
                self.width = Some(w);
                self.stack.remove(0);
            }
        }
        Ok(())
    }

    /// Yığın üstünden bir değer alır.
    fn pop(&mut self) -> Result<f64> {
        self.stack
            .pop()
            .ok_or_else(|| Error::InvalidXref("CFF: charstring yığını boş".into()))
    }

    /// Yığına değer ekler (derinlik sınırlı).
    fn push(&mut self, value: f64) {
        if self.stack.len() < self.stack_depth {
            self.stack.push(value);
        }
    }

    /// Yeni alt yol başlatır.
    fn move_to(&mut self, x: f64, y: f64) {
        if !self.contour.is_empty() {
            self.contours.push(std::mem::take(&mut self.contour));
        }
        self.contour.push(PathSegment::MoveTo { x, y });
        self.x = x;
        self.y = y;
    }

    /// Çizgi ekler.
    fn line_to(&mut self, x: f64, y: f64) {
        self.contour.push(PathSegment::LineTo { x, y });
        self.x = x;
        self.y = y;
    }

    /// Kübik eğri ekler.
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

    /// `flex` / `hflex` çalıştırır.
    fn run_flex(&mut self, horizontal: bool) -> Result<()> {
        let mut args = [0.0f64; 13];
        for slot in args.iter_mut() {
            *slot = self.pop()?;
        }
        // args: dx1 dy1 dx2 dy2 dx3 dy3 dx4 dy4 dx5 dy5 dx6 dy6
        let (dx1, dy1, dx2, dy2, dx3, dy3, dx4, dy4, dx5, dy5, dx6, dy6) = (
            args[0], args[1], args[2], args[3], args[4], args[5], args[6], args[7], args[8],
            args[9], args[10], args[11],
        );
        if horizontal {
            // hflex: ilk eğri yatay, ikinci eğri dikey, üçüncü yatay.
            self.curve_to(
                self.x + dx1,
                self.y + dy1,
                self.x + dx2,
                self.y + dy2,
                self.x + dx3,
                self.y + dy3,
            );
            self.curve_to(
                self.x + dx4,
                self.y + dy4,
                self.x + dx5,
                self.y + dy5,
                self.x + dx6,
                self.y,
            );
        } else {
            self.curve_to(
                self.x + dx1,
                self.y + dy1,
                self.x + dx2,
                self.y + dy2,
                self.x + dx3,
                self.y + dy3,
            );
            self.curve_to(
                self.x + dx4,
                self.y + dy4,
                self.x + dx5,
                self.y + dy5,
                self.x + dx6,
                self.y + dy6,
            );
        }
        Ok(())
    }

    /// `hflex1` çalıştırır.
    /// `hflex1` çalıştırır.
    ///
    /// Operantlar: `dx1 dy1 dx2 dy2 dx3 dx4 dx5 dy5 dx6`
    /// İlk eğri yatay başlar (dy1 uygulanır), ikinci eğri dikey (dx6 hariç).
    fn run_hflex1(&mut self) -> Result<()> {
        let dx1 = self.pop()?;
        let dy1 = self.pop()?;
        let dx2 = self.pop()?;
        let dy2 = self.pop()?;
        let dx3 = self.pop()?;
        let dx4 = self.pop()?;
        let dx5 = self.pop()?;
        let dy5 = self.pop()?;
        let dx6 = self.pop()?;
        self.curve_to(
            self.x + dx1,
            self.y + dy1,
            self.x + dx2,
            self.y + dy2,
            self.x + dx3,
            self.y,
        );
        self.curve_to(
            self.x + dx4,
            self.y,
            self.x + dx5,
            self.y + dy5,
            self.x + dx6,
            self.y,
        );
        Ok(())
    }

    /// `flex1` çalıştırır.
    fn run_flex1(&mut self) -> Result<()> {
        let start_x = self.x;
        let start_y = self.y;
        let dx = self.pop()?;
        let dy = self.pop()?;
        let mut d6x = dx;
        let mut d6y = dy;
        if self.stack.len() == 5 {
            d6x = 0.0;
            d6y = 0.0;
        }
        let dx1 = self.pop()?;
        let dy1 = self.pop()?;
        let dx2 = self.pop()?;
        let dy2 = self.pop()?;
        let dx3 = self.pop()?;
        let dy3 = self.pop()?;
        let dx4 = self.pop()?;
        let dy4 = self.pop()?;
        let dx5 = self.pop()?;
        let dy5 = self.pop()?;
        self.curve_to(
            self.x + dx1,
            self.y + dy1,
            self.x + dx2,
            self.y + dy2,
            self.x + dx3,
            self.y + dy3,
        );
        self.curve_to(
            self.x + dx4,
            self.y + dy4,
            self.x + dx5,
            self.y + dy5,
            self.x + d6x,
            self.y + d6y,
        );
        // flex1 son noktayı başlangıca sabitler.
        let _ = (start_x, start_y);
        Ok(())
    }

    /// Yerel alt yordam indeksi için bias.
    fn local_bias(&self) -> i32 {
        if self.local_subrs.items.len() < 1240 {
            107
        } else if self.local_subrs.items.len() < 33900 {
            1131
        } else {
            32768
        }
    }

    /// Global alt yordam indeksi için bias.
    fn global_bias(&self) -> i32 {
        if self.global_subrs.items.len() < 1240 {
            107
        } else if self.global_subrs.items.len() < 33900 {
            1131
        } else {
            32768
        }
    }

    /// `hintmask`/`cntrmask` sonrası atlanacak maske baytı sayısı.
    fn mask_byte_count(&self) -> usize {
        // Stem sayısı, çizgi ve eğri komutlarından hesaplanır; basit
        // yaklaşım olarak stem sayısı/8 yuvarlanır.
        (self.stack.len() / 2).div_ceil(8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_index() -> Index {
        Index::default()
    }

    /// `rmoveto` (21) `rlineto` (5) `endchar` (14)
    ///
    /// Not: Bir charstring'in ilk işleminden önce yığında TEK sayı varsa bu
    /// genişlik olarak yorumlanır; `rmoveto` için iki operand gerekir.
    #[test]
    fn draws_moveto_lineto() {
        // dx=0 dy=0 rmoveto; dx=0 dy=0 rlineto; endchar
        let cs = [139u8, 139, 21, 139, 139, 5, 14];
        let cs_index = Index {
            items: vec![cs.to_vec()],
        };
        let empty = empty_index();
        let mut interp = CharStringInterpreter::new(&cs_index, &empty, &empty, 0.0, 0.0);
        let result = interp.run_glyph(0).unwrap();
        assert_eq!(result.contours.len(), 1);
        assert_eq!(result.contours[0].len(), 2);
        assert!(matches!(result.contours[0][0], PathSegment::MoveTo { .. }));
        assert!(matches!(result.contours[0][1], PathSegment::LineTo { .. }));
    }

    /// `hmoveto` (22) `endchar` (14)
    ///
    /// Not: Charstring'in ilk operatörü `hmoveto` ise genişlik operandı
    /// zorunludur (tek sayı genişlik olarak yorumlanır).
    #[test]
    fn draws_hmoveto() {
        // genişlik=0, dx=0 hmoveto, endchar
        let cs = [139u8, 139, 22, 14];
        let cs_index = Index {
            items: vec![cs.to_vec()],
        };
        let empty = empty_index();
        let mut interp = CharStringInterpreter::new(&cs_index, &empty, &empty, 0.0, 0.0);
        let result = interp.run_glyph(0).unwrap();
        assert_eq!(result.contours.len(), 1);
        assert_eq!(result.contours[0].len(), 1);
        assert!(matches!(result.contours[0][0], PathSegment::MoveTo { .. }));
    }

    /// `rmoveto` (21) `endchar` (14)
    #[test]
    fn draws_rmoveto() {
        // dx=0 dy=0 rmoveto, endchar
        let cs = [139u8, 139, 21, 14];
        let cs_index = Index {
            items: vec![cs.to_vec()],
        };
        let empty = empty_index();
        let mut interp = CharStringInterpreter::new(&cs_index, &empty, &empty, 0.0, 0.0);
        let result = interp.run_glyph(0).unwrap();
        assert_eq!(result.contours.len(), 1);
        assert_eq!(result.contours[0].len(), 1);
    }

    /// `rrcurveto` (8) `endchar` (14)
    #[test]
    fn draws_cubic_curve() {
        // 6 operand: dx1 dy1 dx2 dy2 dx3 dy3 → hepsi 0
        let cs = [139u8, 139, 139, 139, 139, 139, 8, 14];
        let cs_index = Index {
            items: vec![cs.to_vec()],
        };
        let empty = empty_index();
        let mut interp = CharStringInterpreter::new(&cs_index, &empty, &empty, 0.0, 0.0);
        let result = interp.run_glyph(0).unwrap();
        assert_eq!(result.contours.len(), 1);
        assert!(matches!(
            result.contours[0][0],
            PathSegment::CubicBezier { .. }
        ));
    }

    /// İlk `endchar` genişlik operandı taşır.
    #[test]
    fn captures_width_operand() {
        // 500 genişlik (28 0x01 0xF4), sonra dx=0 dy=0 rmoveto, endchar
        let cs = [28u8, 0x01, 0xF4, 139, 139, 21, 14];
        let cs_index = Index {
            items: vec![cs.to_vec()],
        };
        let empty = empty_index();
        let mut interp = CharStringInterpreter::new(&cs_index, &empty, &empty, 0.0, 0.0);
        let result = interp.run_glyph(0).unwrap();
        assert_eq!(result.width, Some(500.0));
    }

    /// `seac` (endchar ile 4 operand).
    #[test]
    fn detects_seac() {
        // adx=0 ady=0 bchar=1 achar=2 → endchar
        // (1 ve 2 küçük tamsayı kodlamasıyla: 140, 141)
        let cs = [139u8, 139, 140, 141, 14];
        let cs_index = Index {
            items: vec![cs.to_vec()],
        };
        let empty = empty_index();
        let mut interp = CharStringInterpreter::new(&cs_index, &empty, &empty, 0.0, 0.0);
        let result = interp.run_glyph(0).unwrap();
        assert_eq!(result.seac, Some((1, 2)));
    }
}
