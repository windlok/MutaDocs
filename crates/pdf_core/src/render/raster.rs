//! Yazılımsal (CPU) rasterizer: display list'i RGBA piksel tamponuna çizer.
//!
//! Bu modül, sunucu tarafında (headless) PDF sayfalarını doğrudan belleğe
//! çizmek için kullanılır; tarayıcı ortamındaki WebGL hedefine alternatiftir.
//! [`RenderTarget`] arayüzünü uygular ve [`RenderEngine`] ile doğrudan çalışır.
//!
//! Temel özellikler:
//!
//! - 4×4 örnekleme ile kenar yumuşatma (anti-aliasing)
//! - PDF'in 16 blend modu (ayrılabilir + ayrılmaz: Hue, Saturation, Color,
//!   Luminosity) — ISO 32000-1, Tablo 136
//! - Görüntü dokuları için afine eşleme (en yakın örneklemeli)
//! - PNG dışa aktarımı (zlib + CRC32 elle uygulanmıştır)

use crate::content::state::BlendMode;
use crate::error::{Error, Result};
use crate::render::geometry::{Color, Vertex};
use crate::render::target::RenderTarget;
use crate::render::transform::Mat4;

/// Örnekleme ızgarası (4×4 = alt piksel başına 16 örnek).
const SUBPIXEL: u32 = 8;
const SAMPLES: u32 = SUBPIXEL * SUBPIXEL;

/// Yazılımsal raster hedefi: RGBA8 piksel tamponu.
pub struct SoftwareRasterizer {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    blend_mode: BlendMode,
    draw_calls: usize,
    /// Geçerli dönüşüm matrisi (sayfa uzayı → cihaz piksel uzayı).
    transform: Mat4,
}

impl SoftwareRasterizer {
    /// Verilen boyutta boş (şeffaf) bir raster oluşturur.
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0u8; width.saturating_mul(height).saturating_mul(4)],
            blend_mode: BlendMode::Normal,
            draw_calls: 0,
            transform: crate::render::transform::IDENTITY,
        }
    }

    /// Raster genişliği.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Raster yüksekliği.
    pub fn height(&self) -> usize {
        self.height
    }

    /// RGBA8 piksel tamponu.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Piksel tamponunu sahiplenerek döndürür.
    pub fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    /// Rasteri PNG olarak kodlar.
    pub fn to_png(&self) -> Result<Vec<u8>> {
        write_png(self.width as u32, self.height as u32, &self.pixels)
    }

    /// Rasteri PNG dosyasına yazar.
    pub fn save_png<P: AsRef<std::path::Path>>(&self, path: P) -> Result<()> {
        std::fs::write(path, self.to_png()?)?;
        Ok(())
    }

    /// Pikseli karmalar (coverage = 0.0..1.0).
    fn blend_pixel(&mut self, x: usize, y: usize, src: [u8; 4], coverage: f32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let index = (y * self.width + x) * 4;
        let base = [
            f32::from(self.pixels[index]),
            f32::from(self.pixels[index + 1]),
            f32::from(self.pixels[index + 2]),
            f32::from(self.pixels[index + 3]),
        ];
        let src = [
            f32::from(src[0]),
            f32::from(src[1]),
            f32::from(src[2]),
            f32::from(src[3]) * coverage,
        ];
        let result = composite(base, src, self.blend_mode);
        for (offset, value) in result.iter().enumerate() {
            self.pixels[index + offset] = value.round().clamp(0.0, 255.0) as u8;
        }
    }

    /// Üçgeni 4×4 örnekleme ile rasterize eder.
    fn draw_triangle(&mut self, mut vertices: [Vertex; 3], alpha_scale: f32) {
        // Köşe dönüşümü (sayfa uzayı → cihaz piksel uzayı).
        for vertex in vertices.iter_mut() {
            let (x, y) =
                crate::render::transform::transform_point(&self.transform, vertex.x, vertex.y);
            vertex.x = x;
            vertex.y = y;
        }
        let [v0, v1, v2] = vertices;

        let to_i64 = |v: f32| -> i64 {
            if !v.is_finite() {
                return 0;
            }
            v.clamp(-2_147_483_648.0, 2_147_483_647.0) as i64
        };
        let min_x = to_i64(v0.x.min(v1.x).min(v2.x).floor()).saturating_sub(1);
        let max_x = to_i64(v0.x.max(v1.x).max(v2.x).ceil()).saturating_add(1);
        let min_y = to_i64(v0.y.min(v1.y).min(v2.y).floor()).saturating_sub(1);
        let max_y = to_i64(v0.y.max(v1.y).max(v2.y).ceil()).saturating_add(1);

        let area = (v1.x - v0.x) * (v2.y - v0.y) - (v2.x - v0.x) * (v1.y - v0.y);
        if area == 0.0 {
            return;
        }
        let inv_area = 1.0 / area;

        // Barycentrik ağırlıklar: `wa` v2'nin (v0–v1 kenarının karşısındaki),
        // `wb` v0'ın, `wc` v1'in ağırlığıdır.
        let weights = |px: f32, py: f32| -> (f32, f32, f32) {
            let wa = ((v1.x - v0.x) * (py - v0.y) - (v1.y - v0.y) * (px - v0.x)) * inv_area;
            let wb = ((v2.x - v1.x) * (py - v1.y) - (v2.y - v1.y) * (px - v1.x)) * inv_area;
            (wa, wb, 1.0 - wa - wb)
        };

        for y in min_y..=max_y {
            if y < 0 || y as usize >= self.height {
                continue;
            }
            for x in min_x..=max_x {
                if x < 0 || x as usize >= self.width {
                    continue;
                }
                let mut coverage = 0u32;
                for sy in 0..SUBPIXEL {
                    for sx in 0..SUBPIXEL {
                        let px = x as f32 + (sx as f32 + 0.5) / SUBPIXEL as f32;
                        let py = y as f32 + (sy as f32 + 0.5) / SUBPIXEL as f32;
                        let (wa, wb, wc) = weights(px, py);
                        if wa >= 0.0 && wb >= 0.0 && wc >= 0.0 {
                            coverage += 1;
                        }
                    }
                }
                if coverage == 0 {
                    continue;
                }
                // Köşe renkleri barycentrik katsayılarla ara değerlenir:
                // v0 → wb, v1 → wc, v2 → wa.
                let (wa, wb, wc) = weights(x as f32 + 0.5, y as f32 + 0.5);
                let r = (v0.r) * wb + (v1.r) * wc + (v2.r) * wa;
                let g = (v0.g) * wb + (v1.g) * wc + (v2.g) * wa;
                let b = (v0.b) * wb + (v1.b) * wc + (v2.b) * wa;
                let a = (v0.a) * wb + (v1.a) * wc + (v2.a) * wa;
                let coverage = coverage as f32 / SAMPLES as f32;
                self.blend_pixel(
                    x as usize,
                    y as usize,
                    [
                        (r * 255.0) as u8,
                        (g * 255.0) as u8,
                        (b * 255.0) as u8,
                        (a * 255.0) as u8,
                    ],
                    coverage * alpha_scale,
                );
            }
        }
    }

    /// Dokulu üçgeni (görüntü örnekleme) rasterize eder.
    fn draw_textured_triangle(
        &mut self,
        mut vertices: [(Vertex, (f32, f32)); 3],
        data: &[u8],
        tex_width: usize,
        tex_height: usize,
    ) {
        for (vertex, _) in vertices.iter_mut() {
            let (x, y) =
                crate::render::transform::transform_point(&self.transform, vertex.x, vertex.y);
            vertex.x = x;
            vertex.y = y;
        }
        let [(v0, uv0), (v1, uv1), (v2, uv2)] = vertices;

        let min_x = v0.x.min(v1.x).min(v2.x).floor() as i64 - 1;
        let max_x = v0.x.max(v1.x).max(v2.x).ceil() as i64 + 1;
        let min_y = v0.y.min(v1.y).min(v2.y).floor() as i64 - 1;
        let max_y = v0.y.max(v1.y).max(v2.y).ceil() as i64 + 1;

        let area = (v1.x - v0.x) * (v2.y - v0.y) - (v2.x - v0.x) * (v1.y - v0.y);
        if area == 0.0 {
            return;
        }
        let inv_area = 1.0 / area;

        for y in min_y..=max_y {
            if y < 0 || y as usize >= self.height {
                continue;
            }
            for x in min_x..=max_x {
                if x < 0 || x as usize >= self.width {
                    continue;
                }
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let wa = ((v1.x - v0.x) * (py - v0.y) - (v1.y - v0.y) * (px - v0.x)) * inv_area;
                let wb = ((v2.x - v1.x) * (py - v1.y) - (v2.y - v1.y) * (px - v1.x)) * inv_area;
                let wc = 1.0 - wa - wb;
                if wa < 0.0 || wb < 0.0 || wc < 0.0 {
                    continue;
                }
                // v0 → wb, v1 → wc, v2 → wa
                let u = uv0.0 * wb + uv1.0 * wc + uv2.0 * wa;
                let v = uv0.1 * wb + uv1.1 * wc + uv2.1 * wa;
                let tx = ((u * tex_width as f32).floor() as usize).min(tex_width.saturating_sub(1));
                let ty =
                    ((v * tex_height as f32).floor() as usize).min(tex_height.saturating_sub(1));
                let index = (ty * tex_width + tx) * 4;
                if index + 4 > data.len() {
                    continue;
                }
                self.blend_pixel(
                    x as usize,
                    y as usize,
                    [
                        data[index],
                        data[index + 1],
                        data[index + 2],
                        data[index + 3],
                    ],
                    1.0,
                );
            }
        }
    }
}

impl RenderTarget for SoftwareRasterizer {
    fn viewport(&mut self, width: f32, height: f32) {
        let width = width as usize;
        let height = height as usize;
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            self.pixels = vec![0u8; width.saturating_mul(height).saturating_mul(4)];
        }
    }

    fn clear(&mut self, color: Color) {
        let value = [
            ((color.r) * 255.0) as u8,
            ((color.g) * 255.0) as u8,
            ((color.b) * 255.0) as u8,
            ((color.a) * 255.0) as u8,
        ];
        for pixel in self.pixels.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&value);
        }
    }

    fn draw_triangles(&mut self, vertices: &[Vertex], color: Color, transform: &Mat4) {
        self.transform = *transform;
        if vertices.len() < 3 {
            return;
        }
        let alpha_scale = color.a;
        for triangle in vertices.as_chunks::<3>().0 {
            self.draw_triangle([triangle[0], triangle[1], triangle[2]], alpha_scale);
        }
        self.draw_calls += 1;
    }

    fn draw_image(&mut self, width: u32, height: u32, data: &[u8], transform: &Mat4) -> Result<()> {
        self.transform = *transform;
        let tex_width = width as usize;
        let tex_height = height as usize;
        if tex_width == 0 || tex_height == 0 || data.is_empty() {
            return Ok(());
        }
        // RGBA8 dokusu değilse RGBA'ya genişlet.
        let rgba: Vec<u8> = match data.len() {
            n if n == tex_width * tex_height * 4 => data.to_vec(),
            n if n == tex_width * tex_height * 3 => {
                let mut out = Vec::with_capacity(n / 3 * 4);
                for pixel in data.as_chunks::<3>().0 {
                    out.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
                }
                out
            }
            n if n == tex_width * tex_height => {
                let mut out = Vec::with_capacity(n * 4);
                for &g in data {
                    out.extend_from_slice(&[g, g, g, 255]);
                }
                out
            }
            _ => return Ok(()),
        };

        // PDF görüntüleri birim kareye (0..1) çizilir; piksel boyutları
        // yalnızca doku örnekleme için kullanılır. Piksel boyutları köşe
        // olarak kullanılırsa görüntü CTM ile ekran dışına taşar.
        let w = 1.0f32;
        let h = 1.0f32;
        let p = |x: f32, y: f32, u: f32, v: f32| {
            (
                Vertex {
                    x,
                    y,
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                (u, v),
            )
        };
        let a = p(0.0, 0.0, 0.0, 0.0);
        let b = p(w, 0.0, 1.0, 0.0);
        let c = p(w, h, 1.0, 1.0);
        let d = p(0.0, h, 0.0, 1.0);
        self.draw_textured_triangle([a, b, c], &rgba, tex_width, tex_height);
        self.draw_textured_triangle([a, c, d], &rgba, tex_width, tex_height);
        self.draw_calls += 1;
        Ok(())
    }

    fn set_blend_mode(&mut self, mode: BlendMode) {
        self.blend_mode = mode;
    }

    fn set_transform(&mut self, matrix: &Mat4) {
        self.transform = *matrix;
    }

    fn draw_call_count(&self) -> usize {
        self.draw_calls
    }
}

/// PDF kompozit formülü (ISO 32000-1, 11.3.5.3).
///
/// `base` ve `src` RGBA değerleri 0..255 aralığındadır; sonuç da öyle.
fn composite(base: [f32; 4], src: [f32; 4], mode: BlendMode) -> [f32; 4] {
    let alpha_s = src[3] / 255.0;
    let alpha_b = base[3] / 255.0;
    if alpha_s == 0.0 {
        return base;
    }
    if alpha_b == 0.0 {
        return src;
    }
    let cb = [base[0] / 255.0, base[1] / 255.0, base[2] / 255.0];
    let cs = [src[0] / 255.0, src[1] / 255.0, src[2] / 255.0];
    let blended = blend_function(cb, cs, mode);
    let mut cr = [0.0f32; 3];
    for index in 0..3 {
        cr[index] = (1.0 - alpha_s) * alpha_b * cb[index]
            + (1.0 - alpha_b) * alpha_s * cs[index]
            + alpha_b * alpha_s * blended[index];
    }
    let alpha_r = alpha_s + alpha_b * (1.0 - alpha_s);
    [cr[0] * 255.0, cr[1] * 255.0, cr[2] * 255.0, alpha_r * 255.0]
}

/// PDF blend fonksiyonları (ISO 32000-1, Tablo 136).
fn blend_function(cb: [f32; 3], cs: [f32; 3], mode: BlendMode) -> [f32; 3] {
    match mode {
        BlendMode::Normal => cs,
        BlendMode::Multiply => [cb[0] * cs[0], cb[1] * cs[1], cb[2] * cs[2]],
        BlendMode::Screen => [
            cb[0] + cs[0] - cb[0] * cs[0],
            cb[1] + cs[1] - cb[1] * cs[1],
            cb[2] + cs[2] - cb[2] * cs[2],
        ],
        BlendMode::Overlay => overlay(cb, cs),
        BlendMode::SoftLight => [
            soft_light(cb[0], cs[0]),
            soft_light(cb[1], cs[1]),
            soft_light(cb[2], cs[2]),
        ],
        BlendMode::HardLight => [
            hard_light(cb[0], cs[0]),
            hard_light(cb[1], cs[1]),
            hard_light(cb[2], cs[2]),
        ],
        BlendMode::ColorDodge => [
            color_dodge(cb[0], cs[0]),
            color_dodge(cb[1], cs[1]),
            color_dodge(cb[2], cs[2]),
        ],
        BlendMode::ColorBurn => [
            color_burn(cb[0], cs[0]),
            color_burn(cb[1], cs[1]),
            color_burn(cb[2], cs[2]),
        ],
        BlendMode::Darken => [cb[0].min(cs[0]), cb[1].min(cs[1]), cb[2].min(cs[2])],
        BlendMode::Lighten => [cb[0].max(cs[0]), cb[1].max(cs[1]), cb[2].max(cs[2])],
        BlendMode::Difference => [
            (cb[0] - cs[0]).abs(),
            (cb[1] - cs[1]).abs(),
            (cb[2] - cs[2]).abs(),
        ],
        BlendMode::Exclusion => [
            cb[0] + cs[0] - 2.0 * cb[0] * cs[0],
            cb[1] + cs[1] - 2.0 * cb[1] * cs[1],
            cb[2] + cs[2] - 2.0 * cb[2] * cs[2],
        ],
        // Ayrılmaz (non-separable) blend modları: ISO 32000-1, 11.3.5.4.
        BlendMode::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        BlendMode::Saturation => set_lum(set_sat(cb, sat(cs)), lum(cb)),
        BlendMode::Color => set_lum(cs, lum(cb)),
        BlendMode::Luminosity => set_lum(cb, lum(cs)),
    }
}

fn overlay(cb: [f32; 3], cs: [f32; 3]) -> [f32; 3] {
    let mut out = [0.0f32; 3];
    for index in 0..3 {
        out[index] = if cb[index] <= 0.5 {
            2.0 * cb[index] * cs[index]
        } else {
            1.0 - 2.0 * (1.0 - cb[index]) * (1.0 - cs[index])
        };
    }
    out
}

fn soft_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb - (1.0 - 2.0 * cs) * cb * (1.0 - cb)
    } else {
        let d = if cb <= 0.25 {
            ((16.0 * cb - 12.0) * cb + 4.0) * cb
        } else {
            cb.sqrt()
        };
        cb + (2.0 * cs - 1.0) * (d - cb)
    }
}

fn hard_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        2.0 * cs * cb
    } else {
        1.0 - 2.0 * (1.0 - cs) * (1.0 - cb)
    }
}

fn color_dodge(cb: f32, cs: f32) -> f32 {
    if cb == 0.0 {
        0.0
    } else if cs >= 1.0 {
        1.0
    } else {
        1.0 - (1.0 - cb).min(1.0 - cs) / cs.max(f32::EPSILON)
    }
}

fn color_burn(cb: f32, cs: f32) -> f32 {
    if cb >= 1.0 {
        1.0
    } else if cs == 0.0 {
        0.0
    } else {
        1.0 - (1.0 - cb).min(cs) / cs.max(f32::EPSILON)
    }
}

/// ISO 32000-1, 11.3.5.4: luminance hesabı.
fn lum(color: [f32; 3]) -> f32 {
    0.3 * color[0] + 0.59 * color[1] + 0.11 * color[2]
}

/// ISO 32000-1, 11.3.5.4: saturation hesabı.
fn sat(color: [f32; 3]) -> f32 {
    color[0].max(color[1]).max(color[2]) - color[0].min(color[1]).min(color[2])
}

/// ISO 32000-1, 11.3.5.4: SetLum.
fn set_lum(color: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(color);
    let mut out = [color[0] + d, color[1] + d, color[2] + d];
    clip_color(&mut out);
    out
}

/// ISO 32000-1, 11.3.5.4: SetSat.
fn set_sat(mut color: [f32; 3], s: f32) -> [f32; 3] {
    // Kanalları sırala (en küçük, orta, en büyük).
    let mut order = [0usize, 1, 2];
    if color[order[0]] > color[order[1]] {
        order.swap(0, 1);
    }
    if color[order[0]] > color[order[2]] {
        order.swap(0, 2);
    }
    if color[order[1]] > color[order[2]] {
        order.swap(1, 2);
    }
    let (min_index, mid_index, max_index) = (order[0], order[1], order[2]);
    if color[max_index] > color[min_index] {
        color[mid_index] =
            ((color[mid_index] - color[min_index]) * s) / (color[max_index] - color[min_index]);
        color[max_index] = s;
    } else {
        color[mid_index] = 0.0;
        color[max_index] = 0.0;
    }
    color[min_index] = 0.0;
    color
}

/// ISO 32000-1, 11.3.5.4: ClipColor.
fn clip_color(color: &mut [f32; 3]) {
    let l = lum(*color);
    let min = color[0].min(color[1]).min(color[2]);
    let max = color[0].max(color[1]).max(color[2]);
    if min < 0.0 {
        for value in color.iter_mut() {
            *value = l + (*value - l) * l / (l - min).max(f32::EPSILON);
        }
    }
    if max > 1.0 {
        let l = lum(*color);
        for value in color.iter_mut() {
            *value = l + (*value - l) * (1.0 - l) / (max - l).max(f32::EPSILON);
        }
    }
}

/// Minimal PNG yazıcısı (zlib + CRC32).
fn write_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    if rgba.len() != width as usize * height as usize * 4 {
        return Err(Error::Other("PNG: piksel tamponu boyutu uyusmuyor".into()));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    // IHDR
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // bit depth 8, RGBA, no interlace
    write_chunk(&mut out, b"IHDR", &ihdr)?;

    // IDAT: her satırın başına filtre baytı (0) eklenir.
    let mut raw = Vec::with_capacity(height as usize * (1 + width as usize * 4));
    for row in 0..height as usize {
        raw.push(0u8);
        let start = row * width as usize * 4;
        raw.extend_from_slice(&rgba[start..start + width as usize * 4]);
    }
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut encoder, &raw).map_err(|e| Error::Other(format!("PNG: {e}")))?;
    let compressed = encoder
        .finish()
        .map_err(|e| Error::Other(format!("PNG: {e}")))?;
    write_chunk(&mut out, b"IDAT", &compressed)?;

    // IEND
    write_chunk(&mut out, b"IEND", &[])?;
    Ok(out)
}

/// PNG parçası (chunk) yazar: uzunluk + tür + veri + CRC32.
fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) -> Result<()> {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = 0xFFFF_FFFFu32;
    crc = crc32_update(crc, kind);
    crc = crc32_update(crc, data);
    out.extend_from_slice(&(crc ^ 0xFFFF_FFFF).to_be_bytes());
    Ok(())
}

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> Mat4 {
        crate::render::transform::IDENTITY
    }

    fn vertex(x: f32, y: f32, r: f32, g: f32, b: f32, a: f32) -> Vertex {
        Vertex { x, y, r, g, b, a }
    }

    /// Dikdörtgeni iki üçgen olarak (6 köşe) döndürür.
    fn quad(x0: f32, y0: f32, x1: f32, y1: f32, color: [f32; 4]) -> Vec<Vertex> {
        let (r, g, b, a) = (color[0], color[1], color[2], color[3]);
        vec![
            vertex(x0, y0, r, g, b, a),
            vertex(x1, y0, r, g, b, a),
            vertex(x1, y1, r, g, b, a),
            vertex(x0, y0, r, g, b, a),
            vertex(x1, y1, r, g, b, a),
            vertex(x0, y1, r, g, b, a),
        ]
    }

    #[test]
    fn clear_fills_the_buffer() {
        let mut raster = SoftwareRasterizer::new(4, 4);
        raster.clear(Color::new(1.0, 0.0, 0.0, 1.0));
        let pixels = raster.pixels();
        assert_eq!(pixels[0], 255);
        assert_eq!(pixels[1], 0);
        assert_eq!(pixels[3], 255);
    }

    #[test]
    fn triangle_is_rasterized_with_color() {
        let mut raster = SoftwareRasterizer::new(32, 32);
        let triangle = vec![
            vertex(2.0, 2.0, 1.0, 0.0, 0.0, 1.0),
            vertex(30.0, 2.0, 1.0, 0.0, 0.0, 1.0),
            vertex(16.0, 30.0, 1.0, 0.0, 0.0, 1.0),
        ];
        raster.draw_triangles(&triangle, Color::new(1.0, 1.0, 1.0, 1.0), &identity());
        let index = (16 * 32 + 16) * 4;
        let pixels = raster.pixels();
        assert!(
            pixels[index] > 128,
            "kırmızı bileşen yok: {}",
            pixels[index]
        );
    }

    #[test]
    fn anti_aliasing_softens_edges() {
        let mut raster = SoftwareRasterizer::new(32, 32);
        // Kenar 16.5 pikselde: satır 16 kısmi dolu olmalı.
        let triangles = quad(0.0, 0.0, 32.0, 16.5, [0.0, 0.0, 0.0, 1.0]);
        raster.draw_triangles(&triangles, Color::new(1.0, 1.0, 1.0, 1.0), &identity());
        let index = (16 * 32 + 16) * 4;
        let pixels = raster.pixels();
        assert!(
            pixels[index + 3] > 0 && pixels[index + 3] < 255,
            "kısmi alfa yok: {}",
            pixels[index + 3]
        );
    }

    #[test]
    fn blend_modes_are_applied() {
        // Multiply: kırmızı üzerine yeşil → kanal çarpımı (siyah).
        let mut raster = SoftwareRasterizer::new(1, 1);
        raster.clear(Color::new(1.0, 0.0, 0.0, 1.0));
        raster.set_blend_mode(BlendMode::Multiply);
        let triangles = quad(0.0, 0.0, 1.0, 1.0, [0.0, 1.0, 0.0, 1.0]);
        raster.draw_triangles(&triangles, Color::new(1.0, 1.0, 1.0, 1.0), &identity());
        let pixels = raster.pixels();
        assert!(
            pixels[0] < 64,
            "multiply kırmızıyı soldurmalı: {}",
            pixels[0]
        );
    }

    #[test]
    fn non_separable_blend_modes_work() {
        // Luminosity: gri taban üzerine kırmızı → sonucun luminance'ı
        // kaynağın (kırmızı) luminance'ı olur (ISO 32000-1, Tablo 136).
        let mut raster = SoftwareRasterizer::new(1, 1);
        raster.clear(Color::new(0.5, 0.5, 0.5, 1.0));
        raster.set_blend_mode(BlendMode::Luminosity);
        let triangles = quad(0.0, 0.0, 1.0, 1.0, [1.0, 0.0, 0.0, 1.0]);
        raster.draw_triangles(&triangles, Color::new(1.0, 1.0, 1.0, 1.0), &identity());
        let pixels = raster.pixels();
        let l =
            0.3 * f32::from(pixels[0]) + 0.59 * f32::from(pixels[1]) + 0.11 * f32::from(pixels[2]);
        // Kırmızının luminance'ı ≈ 0.3 * 255 ≈ 76.5
        assert!((l - 76.5).abs() < 20.0, "kaynak luminance'ı korunmalı: {l}");
    }

    #[test]
    fn hue_blend_keeps_base_luminance() {
        let mut raster = SoftwareRasterizer::new(1, 1);
        raster.clear(Color::new(0.2, 0.6, 0.4, 1.0));
        raster.set_blend_mode(BlendMode::Hue);
        let triangles = quad(0.0, 0.0, 1.0, 1.0, [0.9, 0.1, 0.1, 1.0]);
        raster.draw_triangles(&triangles, Color::new(1.0, 1.0, 1.0, 1.0), &identity());
        let pixels = raster.pixels();
        let l =
            0.3 * f32::from(pixels[0]) + 0.59 * f32::from(pixels[1]) + 0.11 * f32::from(pixels[2]);
        let base_l = 0.3 * 0.2 + 0.59 * 0.6 + 0.11 * 0.4;
        assert!(
            (l - base_l * 255.0).abs() < 20.0,
            "hue taban luminance'ı korumalı: {l}"
        );
    }

    #[test]
    fn png_export_is_valid() {
        let mut raster = SoftwareRasterizer::new(2, 2);
        raster.clear(Color::new(1.0, 0.0, 0.0, 1.0));
        let png = raster.to_png().unwrap();
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert!(png.windows(4).any(|w| w == b"IHDR"));
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert!(png.windows(4).any(|w| w == b"IEND"));
    }

    #[test]
    fn draw_image_blends_texture() {
        let mut raster = SoftwareRasterizer::new(2, 2);
        // 2x2 doku: sol üst kırmızı, diğerleri farklı renkler.
        let data = vec![
            255u8, 0, 0, 255, 0, 255, 0, 255, //
            0, 0, 255, 255, 255, 255, 255, 255,
        ];
        // PDF görüntüleri birim kareye çizilir; 2x2 dokuyu 2x2 rastera
        // yaymak için 2x ölçek matrisi kullanılır.
        let scale: crate::render::transform::Mat4 = [
            2.0, 0.0, 0.0, 0.0, //
            0.0, 2.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0,
        ];
        raster.draw_image(2, 2, &data, &scale).unwrap();
        let pixels = raster.pixels();
        assert!(
            pixels[0] > 200 && pixels[1] < 64,
            "ilk piksel kırmızı olmalı"
        );
    }
}
