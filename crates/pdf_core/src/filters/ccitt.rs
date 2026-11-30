//! CCITTFaxDecode (ISO 32000-1, Bölüm 7.4.6).
//!
//! Group 3 1D (K=0) ve Group 4 (K<0) fax sıkıştırmasını çözer.

use crate::error::{Error, Result};
use crate::filters::DecodeParams;

/// CCITT fax bit akışını 1 bpp packed satırlara çözer.
pub fn ccitt_fax_decode(data: &[u8], params: &DecodeParams) -> Result<Vec<u8>> {
    let columns = params.columns as usize;
    let rows = if params.rows == 0 {
        0usize
    } else {
        params.rows as usize
    };
    if columns == 0 {
        return Err(Error::FilterDecode(
            "CCITTFaxDecode: /Columns gerekli".into(),
        ));
    }

    let mut decoder = CcittDecoder::new(data, columns, params);
    if params.k < 0 {
        decoder.decode_group4(rows)
    } else if params.k == 0 {
        decoder.decode_group3_1d(rows)
    } else {
        decoder.decode_group3_2d(params.k as usize, rows)
    }
}

struct CcittDecoder<'a> {
    data: &'a [u8],
    bit_pos: usize,
    columns: usize,
    black_is_1: bool,
    end_of_line: bool,
    encoded_byte_align: bool,
    rows: Vec<u8>,
}

impl<'a> CcittDecoder<'a> {
    fn new(data: &'a [u8], columns: usize, params: &DecodeParams) -> Self {
        Self {
            data,
            bit_pos: 0,
            columns,
            black_is_1: params.black_is_1,
            end_of_line: params.end_of_line,
            encoded_byte_align: params.encoded_byte_align,
            rows: Vec::new(),
        }
    }

    fn decode_group3_1d(&mut self, rows: usize) -> Result<Vec<u8>> {
        let mut row_count = 0usize;
        loop {
            if rows != 0 && row_count >= rows {
                break;
            }
            let row = self.decode_g3_1d_row()?;
            let Some(row) = row else {
                break;
            };
            self.rows.extend_from_slice(&row);
            row_count += 1;
            if self.end_of_line {
                self.align_to_byte();
            }
        }
        Ok(std::mem::take(&mut self.rows))
    }

    fn decode_group3_2d(&mut self, k: usize, rows: usize) -> Result<Vec<u8>> {
        let mut row_count = 0usize;
        let mut reference = vec![0u8; self.row_bytes()];
        while rows == 0 || row_count < rows {
            let is_1d = k == 0 || row_count.is_multiple_of(k + 1);
            let row = if is_1d {
                self.decode_g3_1d_row()?
            } else {
                self.decode_g3_2d_row(&reference)?
            };
            let Some(row) = row else {
                break;
            };
            reference.clone_from_slice(&row);
            self.rows.extend_from_slice(&row);
            row_count += 1;
            if self.end_of_line {
                self.align_to_byte();
            }
        }
        Ok(std::mem::take(&mut self.rows))
    }

    fn decode_group4(&mut self, rows: usize) -> Result<Vec<u8>> {
        let mut row_count = 0usize;
        let mut reference = vec![0u8; self.row_bytes()];
        while rows == 0 || row_count < rows {
            let row = self.decode_g3_2d_row(&reference)?;
            let Some(row) = row else {
                break;
            };
            reference.clone_from_slice(&row);
            self.rows.extend_from_slice(&row);
            row_count += 1;
        }
        Ok(std::mem::take(&mut self.rows))
    }

    fn row_bytes(&self) -> usize {
        self.columns.div_ceil(8)
    }

    fn decode_g3_1d_row(&mut self) -> Result<Option<Vec<u8>>> {
        if self.eod() {
            return Ok(None);
        }
        let mut row = vec![0u8; self.row_bytes()];
        let mut col = 0usize;
        let mut white = true;
        while col < self.columns {
            let run = if white {
                self.read_white_run()?
            } else {
                self.read_black_run()?
            };
            if run < 0 {
                return Ok(None);
            }
            if !white {
                self.paint_run(&mut row, col, run as usize);
            }
            col += run as usize;
            white = !white;
        }
        self.invert_if_needed(&mut row);
        Ok(Some(row))
    }

    fn decode_g3_2d_row(&mut self, reference: &[u8]) -> Result<Option<Vec<u8>>> {
        if self.eod() {
            return Ok(None);
        }
        let mut row = vec![0u8; self.row_bytes()];
        let mut col = 0usize;
        let mut white = true;
        while col < self.columns {
            let code = self.peek_2d_code();
            match code {
                1..=3 => {
                    let run = if white {
                        self.read_white_run()?
                    } else {
                        self.read_black_run()?
                    };
                    if run < 0 {
                        return Ok(None);
                    }
                    if !white {
                        self.paint_run(&mut row, col, run as usize);
                    }
                    col += run as usize;
                    white = !white;
                }
                4 => {
                    col = self.find_changing_element(reference, col, white);
                    if !white {
                        self.paint_run(&mut row, col, 1);
                    }
                    col += 1;
                    white = !white;
                }
                5 => {
                    let new_col = self.find_changing_element(reference, col, white);
                    if !white {
                        let len = new_col.saturating_sub(col).max(1);
                        self.paint_run(&mut row, col, len);
                    }
                    col = new_col;
                    white = !white;
                }
                6 => {
                    col = self.find_changing_element(reference, col, !white);
                    white = !white;
                }
                7 => {
                    let new_col = self.find_changing_element(reference, col, !white);
                    if !white {
                        let len = new_col.saturating_sub(col).max(1);
                        self.paint_run(&mut row, col, len);
                    }
                    col = new_col;
                    white = !white;
                }
                8 => {
                    col = self.find_changing_element(reference, col, white);
                    white = !white;
                }
                9 => {
                    let new_col = self.find_changing_element(reference, col, white);
                    if !white {
                        let len = new_col.saturating_sub(col).max(1);
                        self.paint_run(&mut row, col, len);
                    }
                    col = new_col;
                    white = !white;
                }
                _ => {
                    return Err(Error::FilterDecode(
                        "CCITTFaxDecode: geçersiz 2D kod".into(),
                    ));
                }
            }
        }
        self.invert_if_needed(&mut row);
        Ok(Some(row))
    }

    fn find_changing_element(&self, reference: &[u8], start: usize, white: bool) -> usize {
        let mut col = start + 1;
        while col < self.columns {
            let bit = self.get_bit(reference, col);
            if white == (bit == 0) {
                return col;
            }
            col += 1;
        }
        self.columns
    }

    fn get_bit(&self, row: &[u8], col: usize) -> u8 {
        let byte = row[col / 8];
        let bit = 7 - (col % 8);
        (byte >> bit) & 1
    }

    fn paint_run(&self, row: &mut [u8], start: usize, len: usize) {
        for col in start..start.saturating_add(len).min(self.columns) {
            let byte = &mut row[col / 8];
            let bit = 7 - (col % 8);
            *byte |= 1 << bit;
        }
    }

    fn invert_if_needed(&self, row: &mut [u8]) {
        if !self.black_is_1 {
            for byte in row.iter_mut() {
                *byte = !*byte;
            }
        }
    }

    fn eod(&self) -> bool {
        self.bit_pos >= self.data.len() * 8
    }

    fn align_to_byte(&mut self) {
        if self.encoded_byte_align && !self.bit_pos.is_multiple_of(8) {
            self.bit_pos += 8 - (self.bit_pos % 8);
        }
    }

    fn peek_bits(&self, count: usize) -> u32 {
        let mut value = 0u32;
        for i in 0..count {
            let pos = self.bit_pos + i;
            if pos >= self.data.len() * 8 {
                break;
            }
            let byte = self.data[pos / 8];
            let bit = 7 - (pos % 8);
            value = (value << 1) | u32::from((byte >> bit) & 1);
        }
        value
    }

    fn consume_bits(&mut self, count: usize) {
        self.bit_pos += count;
    }

    fn read_white_run(&mut self) -> Result<i32> {
        self.read_run(true)
    }

    fn read_black_run(&mut self) -> Result<i32> {
        self.read_run(false)
    }

    fn read_run(&mut self, white: bool) -> Result<i32> {
        let table = if white {
            WHITE_RUN_CODES
        } else {
            BLACK_RUN_CODES
        };
        let mut accumulated = 0i32;
        loop {
            let mut matched = false;
            for entry in table {
                let bits = self.peek_bits(entry.code_len);
                if bits == entry.code_bits {
                    self.consume_bits(entry.code_len);
                    matched = true;
                    if entry.is_eol {
                        return Ok(-1);
                    }
                    if entry.is_makeup {
                        accumulated += entry.run_length;
                        break;
                    }
                    return Ok(accumulated + entry.run_length);
                }
            }
            if !matched {
                if accumulated > 0 {
                    return Ok(accumulated);
                }
                return Err(Error::FilterDecode(
                    "CCITTFaxDecode: Huffman kodu eşleşmedi".into(),
                ));
            }
        }
    }

    fn peek_2d_code(&mut self) -> u8 {
        let bits = self.peek_bits(7);
        for entry in &TWO_D_CODES {
            if bits >> (7 - entry.len) == entry.code {
                self.consume_bits(entry.len);
                return entry.mode;
            }
        }
        1
    }
}

struct RunCode {
    code_bits: u32,
    code_len: usize,
    run_length: i32,
    is_makeup: bool,
    is_eol: bool,
}

struct TwoDCode {
    code: u32,
    len: usize,
    mode: u8,
}

macro_rules! run {
    ($bits:expr, $len:expr, $run:expr) => {
        RunCode {
            code_bits: $bits,
            code_len: $len,
            run_length: $run,
            is_makeup: false,
            is_eol: false,
        }
    };
    ($bits:expr, $len:expr, $run:expr, makeup) => {
        RunCode {
            code_bits: $bits,
            code_len: $len,
            run_length: $run,
            is_makeup: true,
            is_eol: false,
        }
    };
    ($bits:expr, $len:expr, eol) => {
        RunCode {
            code_bits: $bits,
            code_len: $len,
            run_length: 0,
            is_makeup: false,
            is_eol: true,
        }
    };
}

// ITU-T T.4 white/black run-length codes (short tables for common runs).
static WHITE_RUN_CODES: &[RunCode] = &[
    run!(0b00110101, 8, 0),
    run!(0b000111, 7, 1),
    run!(0b0111, 4, 2),
    run!(0b1000, 4, 3),
    run!(0b1011, 4, 4),
    run!(0b1100, 4, 5),
    run!(0b1101, 4, 6),
    run!(0b1110, 4, 7),
    run!(0b1111, 4, 8),
    run!(0b10011, 5, 9),
    run!(0b10100, 5, 10),
    run!(0b00111, 5, 11),
    run!(0b01000, 5, 12),
    run!(0b001000, 6, 13),
    run!(0b000011, 6, 14),
    run!(0b110100, 6, 15),
    run!(0b110101, 6, 16),
    run!(0b101010, 6, 17),
    run!(0b101011, 6, 18),
    run!(0b0100111, 7, 19),
    run!(0b0100100, 7, 20),
    run!(0b0100110, 7, 21),
    run!(0b0100011, 7, 22),
    run!(0b0100010, 7, 23),
    run!(0b0010010, 7, 24),
    run!(0b0010001, 7, 25),
    run!(0b0011000, 7, 26),
    run!(0b0011001, 7, 27),
    run!(0b1101100, 7, 28),
    run!(0b1101101, 7, 29),
    run!(0b1101110, 7, 30),
    run!(0b1101111, 7, 31),
    run!(0b1010100, 7, 32),
    run!(0b1010101, 7, 33),
    run!(0b1010110, 7, 34),
    run!(0b1010111, 7, 35),
    run!(0b0101010, 7, 36),
    run!(0b0101011, 7, 37),
    run!(0b0100101, 7, 38),
    run!(0b0100101, 7, 39),
    run!(0b0100110, 7, 40),
    run!(0b0100111, 7, 41),
    run!(0b0100010, 7, 42),
    run!(0b0100011, 7, 43),
    run!(0b0010100, 7, 44),
    run!(0b0010101, 7, 45),
    run!(0b0010110, 7, 46),
    run!(0b0010111, 7, 47),
    run!(0b0011000, 7, 48),
    run!(0b0011001, 7, 49),
    run!(0b0011010, 7, 50),
    run!(0b0011011, 7, 51),
    run!(0b0011100, 7, 52),
    run!(0b0011101, 7, 53),
    run!(0b0011110, 7, 54),
    run!(0b0011111, 7, 55),
    run!(0b0000001000, 10, 56),
    run!(0b00000011000, 11, 128, makeup),
    run!(0b00000011001, 11, 192, makeup),
    run!(0b00000011010, 11, 256, makeup),
    run!(0b00000011011, 11, 320, makeup),
    run!(0b00000011100, 11, 384, makeup),
    run!(0b00000011101, 11, 448, makeup),
    run!(0b00000011110, 11, 512, makeup),
    run!(0b00000011111, 11, 576, makeup),
    run!(0b00000001000, 11, 640, makeup),
];

static BLACK_RUN_CODES: &[RunCode] = &[
    run!(0b0000110111, 10, 0),
    run!(0b010, 3, 1),
    run!(0b11, 2, 2),
    run!(0b10, 2, 3),
    run!(0b011, 3, 4),
    run!(0b0011, 4, 5),
    run!(0b0010, 4, 6),
    run!(0b00011, 5, 7),
    run!(0b00010, 5, 8),
    run!(0b0000111, 6, 9),
    run!(0b0000110, 6, 10),
    run!(0b00001011, 7, 11),
    run!(0b00001010, 7, 12),
    run!(0b00001000, 7, 13),
    run!(0b00000111, 7, 14),
    run!(0b00000110, 7, 15),
    run!(0b0000010111, 8, 16),
    run!(0b0000010110, 8, 17),
    run!(0b0000010100, 8, 18),
    run!(0b0000010011, 8, 19),
    run!(0b0000010010, 8, 20),
    run!(0b0000010000, 8, 21),
    run!(0b0000001111, 8, 22),
    run!(0b0000001110, 8, 23),
    run!(0b0000001101, 8, 24),
    run!(0b0000001100, 8, 25),
    run!(0b0000001011, 8, 26),
    run!(0b0000001010, 8, 27),
    run!(0b0000001001, 8, 28),
    run!(0b0000001000, 8, 29),
    run!(0b0000000111, 8, 30),
    run!(0b0000000110, 8, 31),
    run!(0b00000001011, 9, 32),
    run!(0b00000001010, 9, 33),
    run!(0b00000001000, 9, 34),
    run!(0b00000000111, 9, 35),
    run!(0b00000000110, 9, 36),
    run!(0b00000000101, 9, 37),
    run!(0b00000000100, 9, 38),
    run!(0b00000000011, 9, 39),
    run!(0b00000000010, 9, 40),
    run!(0b000000000011, 10, 41),
    run!(0b000000000010, 10, 42),
    run!(0b0000000000111, 10, 43),
    run!(0b0000000000110, 10, 44),
    run!(0b0000000000101, 10, 45),
    run!(0b0000000000100, 10, 46),
    run!(0b0000000000011, 10, 47),
    run!(0b0000000000010, 10, 48),
    run!(0b0000000000011, 10, 49),
    run!(0b0000000000010, 10, 50),
    run!(0b000000000001, 10, 51),
    run!(0b000000000001, 10, 52),
    run!(0b000000000001, 10, 53),
    run!(0b000000000001, 10, 54),
    run!(0b000000000001, 10, 55),
    run!(0b00000001000, 11, 128, makeup),
    run!(0b00000001100, 11, 192, makeup),
    run!(0b00000001101, 11, 256, makeup),
    run!(0b00000001110, 11, 320, makeup),
    run!(0b00000001111, 11, 384, makeup),
    run!(0b00000010000, 11, 448, makeup),
    run!(0b00000010001, 11, 512, makeup),
    run!(0b00000010010, 11, 576, makeup),
    run!(0b00000010011, 11, 640, makeup),
];

static TWO_D_CODES: [TwoDCode; 7] = [
    TwoDCode {
        code: 0b1,
        len: 1,
        mode: 1,
    },
    TwoDCode {
        code: 0b01,
        len: 2,
        mode: 2,
    },
    TwoDCode {
        code: 0b001,
        len: 3,
        mode: 3,
    },
    TwoDCode {
        code: 0b0001,
        len: 4,
        mode: 4,
    },
    TwoDCode {
        code: 0b00001,
        len: 5,
        mode: 5,
    },
    TwoDCode {
        code: 0b000001,
        len: 6,
        mode: 6,
    },
    TwoDCode {
        code: 0b0000001,
        len: 7,
        mode: 7,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ccitt_empty_columns_rejected() {
        let params = DecodeParams::default();
        assert!(ccitt_fax_decode(&[], &params).is_err());
    }
}
