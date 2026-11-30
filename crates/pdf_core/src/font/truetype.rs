//! TrueType / OpenType (sfnt) yazı tipi ayrıştırma.
//!
//! ISO 32000-1 Bölüm 9.6.2'de tanımlanan TrueType font dosyalarını (sfnt
//! biçimi) okur. Karakter→glyph eşleme (`cmap`), genişlik tablosu (`hmtx`)
//! ve `glyf` konturları (basit ve bileşik glyph'ler) çözümlenir; konturlar
//! PDF yoluna çevrilerek metin render'ında kullanılır.

use crate::content::path::PathSegment;
use crate::error::{Error, Result};
use std::collections::BTreeMap;

/// Çözümlenmiş bir TrueType yazı tipi.
#[derive(Debug, Clone, Default)]
pub struct TrueTypeFont {
    /// Birimler başına em (genellikle 1000).
    pub units_per_em: u16,
    /// Glyf sayısı.
    pub num_glyphs: u16,
    /// Karakter kodundan glyph kimliğine eşleme.
    pub cmap: BTreeMap<u32, u16>,
    /// Glyph kimliğinden ilerleme genişliğine (font birimi) eşleme.
    pub advances: Vec<u16>,
    pub(crate) glyf_data: Vec<u8>,
    pub(crate) loca: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphPoint {
    pub x: f64,
    pub y: f64,
    pub on_curve: bool,
}

impl TrueTypeFont {
    /// Ham sfnt baytlarından bir TrueType fontu ayrıştırır.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 12 {
            return Err(Error::InvalidXref("TrueType dosya çok kısa".into()));
        }

        let num_tables = read_u16_at(data, 4)? as usize;
        let mut tables: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut pos = 12usize;
        for _ in 0..num_tables {
            if pos + 16 > data.len() {
                return Err(Error::InvalidXref("TrueType tablo dizini kırpılmış".into()));
            }
            let tag = std::str::from_utf8(&data[pos..pos + 4])
                .map_err(|_| Error::InvalidXref("Geçersiz TrueType tablo etiketi".into()))?
                .to_string();
            let _checksum = read_u32_at(data, pos + 4)?;
            let offset = read_u32_at(data, pos + 8)? as usize;
            let length = read_u32_at(data, pos + 12)? as usize;
            let end = offset
                .checked_add(length)
                .ok_or_else(|| Error::InvalidXref("TrueType tablo boyutu taşması".into()))?;
            if end > data.len() {
                return Err(Error::InvalidXref("TrueType tablosu dosya dışında".into()));
            }
            tables.insert(tag, (offset, length));
            pos += 16;
        }

        let get = |name: &str| -> Result<(usize, usize)> {
            tables
                .get(name)
                .copied()
                .ok_or_else(|| Error::InvalidXref(format!("TrueType '/{name}' tablosu eksik")))
        };

        // --- head ---
        let (head_off, head_len) = get("head")?;
        if head_len < 52 {
            return Err(Error::InvalidXref("TrueType head tablosu kısa".into()));
        }
        let units_per_em = read_u16_at(data, head_off + 18)?;
        let index_to_loc_format = read_u16_at(data, head_off + 50)?;

        // --- maxp ---
        let (maxp_off, maxp_len) = get("maxp")?;
        if maxp_len < 6 {
            return Err(Error::InvalidXref("TrueType maxp tablosu kısa".into()));
        }
        let num_glyphs = read_u16_at(data, maxp_off + 4)?;

        // --- hhea (numberOfHMetrics ve advanceWidthMax için) ---
        let (hhea_off, hhea_len) = get("hhea")?;
        if hhea_len < 36 {
            return Err(Error::InvalidXref("TrueType hhea tablosu kısa".into()));
        }
        let number_of_hmetrics = read_u16_at(data, hhea_off + 34)?;
        let advance_width_max = read_u16_at(data, hhea_off + 10)?;

        // --- cmap ---
        let (cmap_off, _) = get("cmap")?;
        let cmap = parse_cmap(data, cmap_off)?;

        // --- hmtx ---
        let (hmtx_off, _) = get("hmtx")?;
        let advances = parse_hmtx(
            data,
            hmtx_off,
            num_glyphs,
            number_of_hmetrics,
            advance_width_max,
        )?;
        let (glyf_data, loca) = match (tables.get("glyf"), tables.get("loca")) {
            (Some(&(glyf_offset, glyf_length)), Some(&(loca_offset, loca_length))) => (
                data[glyf_offset..glyf_offset + glyf_length].to_vec(),
                parse_loca(
                    data,
                    loca_offset,
                    loca_length,
                    num_glyphs,
                    index_to_loc_format,
                )?,
            ),
            _ => (Vec::new(), Vec::new()),
        };

        Ok(Self {
            units_per_em,
            num_glyphs,
            cmap,
            advances,
            glyf_data,
            loca,
        })
    }

    /// Karakter kodunu glyph kimliğine eşler.
    pub fn char_to_glyph(&self, code: u32) -> Option<u16> {
        self.cmap.get(&code).copied()
    }

    /// Glyph kimliğinin ilerleme genişliğini döndürür (font birimi).
    pub fn advance_width(&self, glyph_id: u16) -> Option<u16> {
        self.advances.get(glyph_id as usize).copied()
    }

    /// Karakter kodunun ilerleme genişliğini döndürür (font birimi).
    pub fn char_advance_width(&self, code: u32) -> Option<u16> {
        self.char_to_glyph(code).and_then(|g| self.advance_width(g))
    }

    pub fn glyph_outline(&self, glyph_id: u16) -> Option<Vec<Vec<GlyphPoint>>> {
        self.glyph_outline_with_stack(glyph_id, &mut Vec::new(), 0)
    }

    fn glyph_outline_with_stack(
        &self,
        glyph_id: u16,
        stack: &mut Vec<u16>,
        depth: usize,
    ) -> Option<Vec<Vec<GlyphPoint>>> {
        if depth >= 32 || stack.contains(&glyph_id) {
            return None;
        }
        stack.push(glyph_id);
        let index = glyph_id as usize;
        let start = *self.loca.get(index)? as usize;
        let end = *self.loca.get(index + 1)? as usize;
        if start == end {
            stack.pop();
            return Some(Vec::new());
        }
        let glyph = self.glyf_data.get(start..end)?;
        let contour_count = i16::from_be_bytes([*glyph.first()?, *glyph.get(1)?]);
        if contour_count < 0 {
            let contours = self.composite_outline(glyph, stack, depth)?;
            stack.pop();
            return Some(contours);
        }
        let contour_count = contour_count as usize;
        let endpoints = 10usize;
        let endpoint_bytes = contour_count.checked_mul(2)?;
        let instructions = endpoints.checked_add(endpoint_bytes)?;
        if glyph.len() < instructions.checked_add(2)? {
            stack.pop();
            return None;
        }
        let instruction_length =
            u16::from_be_bytes([glyph[instructions], glyph[instructions + 1]]) as usize;
        let flags_start = instructions
            .checked_add(2)?
            .checked_add(instruction_length)?;
        if flags_start > glyph.len() {
            stack.pop();
            return None;
        }
        let point_count = if contour_count == 0 {
            0
        } else {
            u16::from_be_bytes([
                glyph[endpoints + endpoint_bytes - 2],
                glyph[endpoints + endpoint_bytes - 1],
            ]) as usize
                + 1
        };
        let (flags, mut coordinate_offset) = parse_glyf_flags(glyph, flags_start, point_count)?;
        let mut points = Vec::with_capacity(point_count);
        let mut x = 0i16;
        for flag in flags.iter().copied() {
            x = x.checked_add(read_glyf_delta(glyph, &mut coordinate_offset, flag, true)?)?;
            points.push(GlyphPoint {
                x: x as f64,
                y: 0.0,
                on_curve: flag & 1 != 0,
            });
        }
        let mut y = 0i16;
        for (index, point) in points.iter_mut().enumerate() {
            y = y.checked_add(read_glyf_delta(
                glyph,
                &mut coordinate_offset,
                flags[index],
                false,
            )?)?;
            point.y = y as f64;
        }
        let mut result = Vec::with_capacity(contour_count);
        let mut start_point = 0;
        for contour in 0..contour_count {
            let end_point = u16::from_be_bytes([
                glyph[endpoints + contour * 2],
                glyph[endpoints + contour * 2 + 1],
            ]) as usize;
            if end_point < start_point || end_point >= points.len() {
                stack.pop();
                return None;
            }
            result.push(points[start_point..=end_point].to_vec());
            start_point = end_point + 1;
        }
        stack.pop();
        Some(result)
    }

    fn composite_outline(
        &self,
        glyph: &[u8],
        stack: &mut Vec<u16>,
        depth: usize,
    ) -> Option<Vec<Vec<GlyphPoint>>> {
        let mut offset = 10usize;
        let mut result = Vec::new();
        let mut flags;
        loop {
            flags = read_u16_at_opt(glyph, offset)?;
            let component = read_u16_at_opt(glyph, offset + 2)?;
            offset += 4;
            let (arg1, arg2) = if flags & 1 != 0 {
                let a = i16::from_be_bytes([*glyph.get(offset)?, *glyph.get(offset + 1)?]);
                let b = i16::from_be_bytes([*glyph.get(offset + 2)?, *glyph.get(offset + 3)?]);
                offset += 4;
                (a, b)
            } else {
                let a = *glyph.get(offset)? as i8 as i16;
                let b = *glyph.get(offset + 1)? as i8 as i16;
                offset += 2;
                (a, b)
            };
            if flags & 2 == 0 {
                return None;
            }
            let (a, b, c, d) = if flags & 8 != 0 {
                let scale = read_i16_at(glyph, offset)? as f64 / 16384.0;
                offset += 2;
                (scale, 0.0, 0.0, scale)
            } else if flags & 64 != 0 {
                let x = read_i16_at(glyph, offset)? as f64 / 16384.0;
                let y = read_i16_at(glyph, offset + 2)? as f64 / 16384.0;
                offset += 4;
                (x, 0.0, 0.0, y)
            } else if flags & 128 != 0 {
                let a = read_i16_at(glyph, offset)? as f64 / 16384.0;
                let b = read_i16_at(glyph, offset + 2)? as f64 / 16384.0;
                let c = read_i16_at(glyph, offset + 4)? as f64 / 16384.0;
                let d = read_i16_at(glyph, offset + 6)? as f64 / 16384.0;
                offset += 8;
                (a, b, c, d)
            } else {
                (1.0, 0.0, 0.0, 1.0)
            };
            let mut contours = self.glyph_outline_with_stack(component, stack, depth + 1)?;
            for contour in &mut contours {
                for point in contour {
                    let x = point.x;
                    let y = point.y;
                    point.x = a * x + b * y + f64::from(arg1);
                    point.y = c * x + d * y + f64::from(arg2);
                }
            }
            result.extend(contours);
            if flags & 32 == 0 {
                break;
            }
        }
        if flags & 256 != 0 {
            let instruction_length = read_u16_at_opt(glyph, offset)? as usize;
            offset = offset.checked_add(2)?.checked_add(instruction_length)?;
            if offset > glyph.len() {
                return None;
            }
        }
        Some(result)
    }

    /// Basit glyph konturlarını PDF path segmentlerine dönüştürür.
    pub fn glyph_path(&self, glyph_id: u16) -> Option<Vec<Vec<PathSegment>>> {
        let contours = self.glyph_outline(glyph_id)?;
        let scale = 1.0 / self.units_per_em.max(1) as f64;
        Some(
            contours
                .into_iter()
                .filter(|contour| !contour.is_empty())
                .map(|contour| {
                    let points: Vec<GlyphPoint> = contour
                        .into_iter()
                        .map(|point| GlyphPoint {
                            x: point.x * scale,
                            y: point.y * scale,
                            on_curve: point.on_curve,
                        })
                        .collect();
                    let start_index = points.iter().position(|point| point.on_curve).unwrap_or(0);
                    let mut ordered = Vec::with_capacity(points.len() + 1);
                    ordered.extend(
                        points[start_index..]
                            .iter()
                            .chain(points[..start_index].iter())
                            .copied(),
                    );
                    let start = if ordered[0].on_curve {
                        ordered[0]
                    } else {
                        let last = *ordered.last().unwrap_or(&ordered[0]);
                        GlyphPoint {
                            x: (ordered[0].x + last.x) / 2.0,
                            y: (ordered[0].y + last.y) / 2.0,
                            on_curve: true,
                        }
                    };
                    let mut segments = vec![PathSegment::MoveTo {
                        x: start.x,
                        y: start.y,
                    }];
                    let mut current = (start.x, start.y);
                    let mut pending_control: Option<(f64, f64)> = None;
                    for point in ordered.iter().skip(1).chain(std::iter::once(&ordered[0])) {
                        if point.on_curve {
                            if let Some(control) = pending_control.take() {
                                segments.push(PathSegment::QuadraticBezier {
                                    x1: control.0,
                                    y1: control.1,
                                    x2: point.x,
                                    y2: point.y,
                                });
                            } else if (current.0, current.1) != (point.x, point.y) {
                                segments.push(PathSegment::LineTo {
                                    x: point.x,
                                    y: point.y,
                                });
                            }
                            current = (point.x, point.y);
                        } else if let Some(control) = pending_control.replace((point.x, point.y)) {
                            let midpoint =
                                ((control.0 + point.x) / 2.0, (control.1 + point.y) / 2.0);
                            segments.push(PathSegment::QuadraticBezier {
                                x1: control.0,
                                y1: control.1,
                                x2: midpoint.0,
                                y2: midpoint.1,
                            });
                            current = midpoint;
                        }
                    }
                    if let Some(control) = pending_control {
                        segments.push(PathSegment::QuadraticBezier {
                            x1: control.0,
                            y1: control.1,
                            x2: start.x,
                            y2: start.y,
                        });
                    }
                    segments.push(PathSegment::Close);
                    segments
                })
                .collect(),
        )
    }
}

fn parse_loca(
    data: &[u8],
    offset: usize,
    length: usize,
    glyphs: u16,
    format: u16,
) -> Result<Vec<u32>> {
    let count = glyphs as usize + 1;
    let size = if format == 0 { 2 } else { 4 };
    if length < count * size {
        return Err(Error::InvalidXref("TrueType loca tablosu kısa".into()));
    }
    (0..count)
        .map(|index| {
            let position = offset + index * size;
            if format == 0 {
                Ok(read_u16_at(data, position)? as u32 * 2)
            } else {
                read_u32_at(data, position)
            }
        })
        .collect()
}

fn parse_glyf_flags(glyph: &[u8], mut offset: usize, count: usize) -> Option<(Vec<u8>, usize)> {
    let mut flags = Vec::with_capacity(count);
    while flags.len() < count {
        let flag = *glyph.get(offset)?;
        offset += 1;
        flags.push(flag);
        if flag & 8 != 0 {
            let repeats = *glyph.get(offset)? as usize;
            offset += 1;
            for _ in 0..repeats {
                flags.push(flag);
            }
        }
    }
    (flags.len() == count).then_some((flags, offset))
}

fn read_glyf_delta(glyph: &[u8], offset: &mut usize, flag: u8, x_axis: bool) -> Option<i16> {
    let short = if x_axis { flag & 2 != 0 } else { flag & 4 != 0 };
    let same = if x_axis {
        flag & 16 != 0
    } else {
        flag & 32 != 0
    };
    if short {
        let value = *glyph.get(*offset)? as i16;
        *offset += 1;
        Some(if same { value } else { -value })
    } else if same {
        Some(0)
    } else {
        let value = i16::from_be_bytes([*glyph.get(*offset)?, *glyph.get(*offset + 1)?]);
        *offset += 2;
        Some(value)
    }
}

fn read_i16_at(data: &[u8], offset: usize) -> Option<i16> {
    Some(i16::from_be_bytes([
        *data.get(offset)?,
        *data.get(offset + 1)?,
    ]))
}

fn read_u16_at_opt(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes([
        *data.get(offset)?,
        *data.get(offset + 1)?,
    ]))
}

/// `offset` konumundaki 2 baytlı büyük sonlu tamsayıyı okur.
fn read_u16_at(data: &[u8], offset: usize) -> Result<u16> {
    data.get(offset..offset + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
        .ok_or(Error::InvalidXref("TrueType u16 okuma hatası".into()))
}

/// `offset` konumundaki 4 baytlı büyük sonlu tamsayıyı okur.
fn read_u32_at(data: &[u8], offset: usize) -> Result<u32> {
    data.get(offset..offset + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or(Error::InvalidXref("TrueType u32 okuma hatası".into()))
}

/// `cmap` tablosunu ayrıştırır (format 4 ve format 12 alt tabloları).
fn parse_cmap(data: &[u8], offset: usize) -> Result<BTreeMap<u32, u16>> {
    let version = read_u16_at(data, offset)?;
    let _ = version;
    let num_subtables = read_u16_at(data, offset + 2)? as usize;
    let mut mapping = BTreeMap::new();

    for i in 0..num_subtables {
        let rec_off = offset + 4 + i * 8;
        let _platform = read_u16_at(data, rec_off)?;
        let _encoding = read_u16_at(data, rec_off + 2)?;
        let sub_off = offset + read_u32_at(data, rec_off + 4)? as usize;

        let format = read_u16_at(data, sub_off)?;
        match format {
            4 => {
                let seg_count_x2 = read_u16_at(data, sub_off + 6)? as usize;
                let seg_count = seg_count_x2 / 2;
                if seg_count == 0 {
                    continue;
                }
                let end_start = sub_off + 14;
                let reserved_pad = end_start + seg_count * 2;
                let start_start = reserved_pad + 2;
                let id_delta_start = start_start + seg_count * 2;
                let id_range_offset_start = id_delta_start + seg_count * 2;
                let _glyph_id_start = id_range_offset_start + seg_count * 2;

                let mut end_codes = Vec::with_capacity(seg_count);
                for i in 0..seg_count {
                    end_codes.push(read_u16_at(data, end_start + i * 2)?);
                }
                let mut start_codes = Vec::with_capacity(seg_count);
                for i in 0..seg_count {
                    start_codes.push(read_u16_at(data, start_start + i * 2)?);
                }
                let mut id_deltas = Vec::with_capacity(seg_count);
                for i in 0..seg_count {
                    id_deltas.push(read_u16_at(data, id_delta_start + i * 2)? as i16);
                }
                let mut id_range_offsets = Vec::with_capacity(seg_count);
                for i in 0..seg_count {
                    id_range_offsets.push(read_u16_at(data, id_range_offset_start + i * 2)?);
                }

                for seg in 0..seg_count {
                    let end_code = end_codes[seg] as u32;
                    let start_code = start_codes[seg] as u32;
                    let id_delta = id_deltas[seg];
                    let id_range_offset = id_range_offsets[seg];

                    for code in start_code..=end_code {
                        if id_range_offset == 0 {
                            let glyph = code.wrapping_add(id_delta as u32) & 0xFFFF;
                            mapping.insert(code, glyph as u16);
                        } else {
                            let glyph_index_offset = id_range_offset_start as i64
                                + seg as i64 * 2
                                + id_range_offset as i64
                                + (code - start_code) as i64 * 2;
                            let glyph_offset = glyph_index_offset as usize;
                            if glyph_offset + 2 <= data.len() {
                                let glyph = read_u16_at(data, glyph_offset)?;
                                if glyph != 0 {
                                    let glyph = glyph.wrapping_add(id_delta as u16);
                                    mapping.insert(code, glyph);
                                }
                            }
                        }
                    }
                }
            }
            12 => {
                let _reserved = read_u16_at(data, sub_off + 2)?;
                let _length = read_u32_at(data, sub_off + 4)?;
                let _language = read_u32_at(data, sub_off + 8)?;
                let n_groups = read_u32_at(data, sub_off + 12)? as usize;
                let mut group_off = sub_off + 16;
                for _ in 0..n_groups {
                    if group_off + 12 > data.len() {
                        break;
                    }
                    let start = read_u32_at(data, group_off)?;
                    let end = read_u32_at(data, group_off + 4)?;
                    let start_glyph = read_u32_at(data, group_off + 8)?;
                    if end < start {
                        return Err(Error::InvalidXref("TrueType cmap aralığı ters".into()));
                    }
                    for code in start..=end {
                        let glyph = start_glyph
                            .checked_add(code - start)
                            .ok_or_else(|| Error::InvalidXref("TrueType glyph taşması".into()))?;
                        if glyph <= u16::MAX as u32 {
                            mapping.insert(code, glyph as u16);
                        }
                    }
                    group_off += 12;
                }
            }
            _ => {}
        }
    }
    Ok(mapping)
}

/// `hmtx` tablosundan ilerleme genişliklerini ayrıştırır.
fn parse_hmtx(
    data: &[u8],
    offset: usize,
    num_glyphs: u16,
    number_of_hmetrics: u16,
    advance_width_max: u16,
) -> Result<Vec<u16>> {
    let mut advances = Vec::with_capacity(num_glyphs as usize);
    let metric_size = 4usize;
    let mut pos = offset;

    let metrics_count = number_of_hmetrics as usize;
    for i in 0..num_glyphs as usize {
        if i < metrics_count {
            if pos + metric_size > data.len() {
                return Err(Error::InvalidXref("hmtx kırpılmış".into()));
            }
            let advance = read_u16_at(data, pos)?;
            pos += metric_size;
            advances.push(advance);
        } else {
            advances.push(advance_width_max);
        }
    }
    Ok(advances)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_ttf() -> Vec<u8> {
        // Offset table
        let num_tables: u16 = 4;
        let mut buf = Vec::new();
        buf.extend_from_slice(&0x00010000u32.to_be_bytes()); // sfntVersion
        buf.extend_from_slice(&num_tables.to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes()); // searchRange
        buf.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
        buf.extend_from_slice(&0u16.to_be_bytes()); // rangeShift

        let _head: &[u8] = b"head";
        let _maxp: &[u8] = b"maxp";
        let _hhea: &[u8] = b"hhea";
        let _cmap: &[u8] = b"cmap";
        let _hmtx: &[u8] = b"hmtx";

        // Tablo dizini offsetleri (5 tablo)
        let header_size = 12;
        let dir_size = 5 * 16;
        let head_off = header_size + dir_size; // 92
        let maxp_off = head_off + 54; // 146
        let hhea_off = maxp_off + 32; // 178
        let cmap_off = hhea_off + 36; // 214
        let hmtx_off = cmap_off + 46; // 260

        // head (54 bytes minimal)
        let mut head_data = vec![0u8; 54];
        head_data[0..4].copy_from_slice(&0x00010000u32.to_be_bytes());
        head_data[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
        head_data[50..52].copy_from_slice(&0u16.to_be_bytes()); // indexToLocFormat

        // maxp (32 bytes)
        let mut maxp_data = vec![0u8; 32];
        maxp_data[0..4].copy_from_slice(&0x00005000u32.to_be_bytes()); // version
        maxp_data[4..6].copy_from_slice(&4u16.to_be_bytes()); // numGlyphs

        // hhea (36 bytes)
        let mut hhea_data = vec![0u8; 36];
        hhea_data[0..4].copy_from_slice(&0x00010000u32.to_be_bytes());
        hhea_data[34..36].copy_from_slice(&4u16.to_be_bytes()); // numberOfHMetrics
        hhea_data[10..12].copy_from_slice(&500u16.to_be_bytes()); // advanceWidthMax

        // cmap: format 4, segment [0x41..0x43] -> glyph 1..3 (idDelta = -64)
        let mut cmap_data = vec![0u8; 46];
        cmap_data[0..2].copy_from_slice(&0u16.to_be_bytes()); // version
        cmap_data[2..4].copy_from_slice(&1u16.to_be_bytes()); // numSubtables
        cmap_data[4..6].copy_from_slice(&3u16.to_be_bytes()); // platformID
        cmap_data[6..8].copy_from_slice(&1u16.to_be_bytes()); // encodingID
        cmap_data[8..12].copy_from_slice(&12u32.to_be_bytes()); // offset to subtable
                                                                // subtable at offset 12:
        cmap_data[12..14].copy_from_slice(&4u16.to_be_bytes()); // format
        cmap_data[14..16].copy_from_slice(&34u16.to_be_bytes()); // length
        cmap_data[16..18].copy_from_slice(&0u16.to_be_bytes()); // language
        cmap_data[18..20].copy_from_slice(&4u16.to_be_bytes()); // segCountX2 (2 segs)
        cmap_data[20..22].copy_from_slice(&4u16.to_be_bytes()); // searchRange
        cmap_data[22..24].copy_from_slice(&1u16.to_be_bytes()); // entrySelector
        cmap_data[24..26].copy_from_slice(&0u16.to_be_bytes()); // rangeShift
        cmap_data[26..28].copy_from_slice(&0x43u16.to_be_bytes()); // endCode[0]
        cmap_data[28..30].copy_from_slice(&0xFFFFu16.to_be_bytes()); // endCode[1]
        cmap_data[30..32].copy_from_slice(&0u16.to_be_bytes()); // reservedPad
        cmap_data[32..34].copy_from_slice(&2u16.to_be_bytes()); // segCount
        cmap_data[34..36].copy_from_slice(&0x41u16.to_be_bytes()); // startCode[0]
        cmap_data[36..38].copy_from_slice(&0xFFFFu16.to_be_bytes()); // startCode[1]
        cmap_data[38..40].copy_from_slice(&(-64i16).to_be_bytes()); // idDelta[0]
        cmap_data[40..42].copy_from_slice(&(-64i16).to_be_bytes()); // idDelta[1]
        cmap_data[42..44].copy_from_slice(&0u16.to_be_bytes()); // idRangeOffset[0]
        cmap_data[44..46].copy_from_slice(&0u16.to_be_bytes()); // idRangeOffset[1]

        // hmtx: 4 metrics [advance, lsb] = [600,50],[700,60],[800,70],[900,80]
        let mut hmtx_data = vec![0u8; 16];
        hmtx_data[0..2].copy_from_slice(&600u16.to_be_bytes());
        hmtx_data[2..4].copy_from_slice(&50i16.to_be_bytes());
        hmtx_data[4..6].copy_from_slice(&700u16.to_be_bytes());
        hmtx_data[6..8].copy_from_slice(&60i16.to_be_bytes());
        hmtx_data[8..10].copy_from_slice(&800u16.to_be_bytes());
        hmtx_data[10..12].copy_from_slice(&70i16.to_be_bytes());
        hmtx_data[12..14].copy_from_slice(&900u16.to_be_bytes());
        hmtx_data[14..16].copy_from_slice(&80i16.to_be_bytes());

        // Write table directory
        let tables = [
            ("head", head_off, head_data.len()),
            ("maxp", maxp_off, maxp_data.len()),
            ("hhea", hhea_off, hhea_data.len()),
            ("cmap", cmap_off, cmap_data.len()),
            ("hmtx", hmtx_off, hmtx_data.len()),
        ];
        // We said 4 tables but have 5; adjust num_tables
        // Rebuild with 5 tables
        let mut buf2 = Vec::new();
        buf2.extend_from_slice(&0x00010000u32.to_be_bytes());
        buf2.extend_from_slice(&5u16.to_be_bytes());
        buf2.extend_from_slice(&0u16.to_be_bytes());
        buf2.extend_from_slice(&0u16.to_be_bytes());
        buf2.extend_from_slice(&0u16.to_be_bytes());
        for (tag, off, len) in &tables {
            buf2.extend_from_slice(tag.as_bytes());
            buf2.extend_from_slice(&0u32.to_be_bytes());
            buf2.extend_from_slice(&(*off as u32).to_be_bytes());
            buf2.extend_from_slice(&(*len as u32).to_be_bytes());
        }
        buf2.extend_from_slice(&head_data);
        buf2.extend_from_slice(&maxp_data);
        buf2.extend_from_slice(&hhea_data);
        buf2.extend_from_slice(&cmap_data);
        buf2.extend_from_slice(&hmtx_data);
        buf2
    }

    #[test]
    fn parses_true_type_font() {
        let data = build_minimal_ttf();
        let font = TrueTypeFont::parse(&data).unwrap();
        assert_eq!(font.units_per_em, 1000);
        assert_eq!(font.num_glyphs, 4);
        assert_eq!(font.char_to_glyph(0x41), Some(1));
        assert_eq!(font.char_to_glyph(0x42), Some(2));
        assert_eq!(font.char_to_glyph(0x43), Some(3));
        assert_eq!(font.advance_width(1), Some(700));
        assert_eq!(font.advance_width(2), Some(800));
        assert_eq!(font.advance_width(3), Some(900));
        assert_eq!(font.char_advance_width(0x41), Some(700));
        assert_eq!(font.char_advance_width(0x42), Some(800));
        assert_eq!(font.char_advance_width(0x43), Some(900));
        assert_eq!(font.char_advance_width(0x44), None);
    }

    #[test]
    fn converts_simple_glyph_to_quadratic_path() {
        let mut glyph = vec![0u8; 10];
        glyph[0..2].copy_from_slice(&1i16.to_be_bytes());
        glyph.extend_from_slice(&3u16.to_be_bytes());
        glyph.extend_from_slice(&0u16.to_be_bytes());
        glyph.extend_from_slice(&[1, 1, 1, 1]);
        for delta in [0i16, 100, 0, -100, 0, 0, 100, 0] {
            glyph.extend_from_slice(&delta.to_be_bytes());
        }
        let font = TrueTypeFont {
            units_per_em: 1000,
            num_glyphs: 1,
            glyf_data: glyph.clone(),
            loca: vec![0, glyph.len() as u32],
            ..Default::default()
        };

        let contours = font.glyph_path(0).expect("glyph path should exist");
        assert_eq!(contours.len(), 1);
        assert_eq!(
            contours[0].first(),
            Some(&crate::content::path::PathSegment::MoveTo { x: 0.0, y: 0.0 }),
            "{:?}",
            contours[0]
        );
        assert!(matches!(
            contours[0].last(),
            Some(crate::content::path::PathSegment::Close)
        ));
    }

    #[test]
    fn rejects_composite_without_xy_translation_arguments() {
        let mut glyph = vec![0u8; 10];
        glyph[0..2].copy_from_slice(&(-1i16).to_be_bytes());
        glyph.extend_from_slice(&0x0000u16.to_be_bytes());
        glyph.extend_from_slice(&0u16.to_be_bytes());
        let font = TrueTypeFont {
            units_per_em: 1000,
            num_glyphs: 1,
            glyf_data: glyph.clone(),
            loca: vec![0, glyph.len() as u32],
            ..Default::default()
        };

        assert_eq!(font.glyph_outline(0), None);
    }
}
