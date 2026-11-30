//! Koşut dönüşümü: PDF cihaz uzayından WebGL clip uzayına.
//!
//! PDF cihaz uzayı (MediaBox) orijini sol-altta, Y yukarı doğru, birim PDF
//! puanı (1/72 inç) vardır. WebGL clip uzayı ise [-1, 1] × [-1, 1] karesidir
//! ve de Y yukarı doğru ilerler. Bu modül, sayfayı viewport'a sığdıran ve
//! zoom uygulayan ortografik matris üretir.

/// 4x4 sütun-bazlı matris (16 f32).
pub type Mat4 = [f32; 16];

/// Birim (kimlik) matris.
pub const IDENTITY: Mat4 = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// Orthografik projektion matrisi: [left, right] × [bottom, top] → clip.
pub fn ortho(left: f32, right: f32, bottom: f32, top: f32) -> Mat4 {
    let rl = right - left;
    let tb = top - bottom;
    [
        2.0 / rl,
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 / tb,
        0.0,
        0.0,
        0.0,
        0.0,
        -1.0,
        0.0,
        -(right + left) / rl,
        -(top + bottom) / tb,
        0.0,
        1.0,
    ]
}

/// Sayfa MediaBox'ını viewport'a eşleyen clip matrisi.
///
/// - `page_rect`: [x0, y0, x1, y1] PDF puan cinsinden (MediaBox).
/// - `viewport`: [genişlik, yükseklik] piksel cinsinden.
/// - `zoom`: zoom oranı (1.0 = %100).
///
/// Sayfa, en boy oranı korunarak viewport'ın içinde merkezi konumlandırılır.
pub fn page_to_clip(page_rect: [f64; 4], viewport: [f32; 2], zoom: f64) -> Mat4 {
    let [x0, y0, x1, y1] = page_rect;
    let page_w = (x1 - x0) as f32;
    let page_h = (y1 - y0) as f32;
    let vw = viewport[0].max(1.0);
    let vh = viewport[1].max(1.0);

    let scale = (vw / page_w).min(vh / page_h) * zoom as f32;
    let scaled_w = page_w * scale;
    let scaled_h = page_h * scale;
    let offset_x = (vw - scaled_w) / 2.0;
    let offset_y = (vh - scaled_h) / 2.0;

    // clip_x = 2 * (offset_x + (pdf_x - x0) * scale) / vw - 1
    // clip_y = 2 * (offset_y + (pdf_y - y0) * scale) / vh - 1
    let sx = 2.0 * scale / vw;
    let sy = 2.0 * scale / vh;
    let tx = 2.0 * (offset_x - x0 as f32 * scale) / vw - 1.0;
    let ty = 2.0 * (offset_y - y0 as f32 * scale) / vh - 1.0;

    [
        sx, 0.0, 0.0, 0.0, 0.0, sy, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, tx, ty, 0.0, 1.0,
    ]
}

/// Bir matrisi vektöre uygular: [x, y, 0, 1] → [x', y', 0, 1].
pub fn transform_point(m: &Mat4, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[4] * y + m[12], m[1] * x + m[5] * y + m[13])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ortho_maps_corners() {
        let m = ortho(0.0, 100.0, 0.0, 100.0);
        // Sol-alt köşe → (-1, -1)
        let (x, y) = transform_point(&m, 0.0, 0.0);
        assert!((x + 1.0).abs() < 1e-6);
        assert!((y + 1.0).abs() < 1e-6);
        // Sağ-üst köşe → (1, 1)
        let (x, y) = transform_point(&m, 100.0, 100.0);
        assert!((x - 1.0).abs() < 1e-6);
        assert!((y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn page_to_clip_fits_viewport() {
        let page = [0.0, 0.0, 612.0, 792.0]; // US Letter
        let viewport = [800.0, 600.0];
        let m = page_to_clip(page, viewport, 1.0);
        // Tüm sayfa köşeleri clip içinde olmalı.
        for &(x, y) in &[(0.0, 0.0), (612.0, 0.0), (0.0, 792.0), (612.0, 792.0)] {
            let (cx, cy) = transform_point(&m, x as f32, y as f32);
            assert!((-1.001..=1.001).contains(&cx), "x={} out of clip", cx);
            assert!((-1.001..=1.001).contains(&cy), "y={} out of clip", cy);
        }
    }

    #[test]
    fn zoom_scales_content() {
        let page = [0.0, 0.0, 100.0, 100.0];
        let viewport = [400.0, 400.0];
        let m1 = page_to_clip(page, viewport, 1.0);
        let m2 = page_to_clip(page, viewport, 2.0);
        let (_, cy1) = transform_point(&m1, 100.0, 100.0);
        let (_, cy2) = transform_point(&m2, 100.0, 100.0);
        // 2x zoom daha büyük değer üretmeli.
        assert!(cy2 > cy1);
    }
}
