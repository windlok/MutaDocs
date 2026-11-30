//! Renk uzayları ve renk değerleri.
//!
//! PDF içerik akışı `CS`/`cs` ile renk uzaysını, `SC`/`SCN`/`sc`/`scn` ile
//! renk değerini ayarlar. Cihaz uzaylarının yanı sıra `/ICCBased`,
//! `/Indexed`, `/Separation` ve `/DeviceN` uzayları da parametreleriyle
//! birlikte modellenir; renk bileşenleri cihaz RGB/CMYK uzayına çevrilir.
//! `/Pattern` referansları `Color::Pattern` ile temsil edilir.

use std::collections::BTreeMap;

use crate::object::PdfObject;

/// D65 beyaz noktası (CIE XYZ).
const DEFAULT_WHITE: [f64; 3] = [0.95047, 1.0, 1.08883];
/// Özdeş ABC → XYZ matrisi.
const IDENTITY_MATRIX: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
/// Varsayılan Lab a*/b* aralığı.
const DEFAULT_LAB_RANGE: [f64; 4] = [-100.0, 100.0, -100.0, 100.0];

/// Tek bir renk değeri.
#[derive(Debug, Clone, PartialEq)]
pub enum Color {
    /// Gri: `0.0` (siyah) ile `1.0` (beyaz) arası.
    Gray(f64),

    /// Kırmızı, yeşil, mavi bileşenleri; her biri `0.0`–`1.0`.
    Rgb(f64, f64, f64),

    /// Camgöbeği, macenta, sarı, siyah bileşenleri; her biri `0.0`–`1.0`.
    Cmyk(f64, f64, f64, f64),

    /// Desen (pattern) referansı — `scn`/`SCN` operatöründe desen adıyla
    /// birlikte kullanılır (ISO 32000-1 Bölüm 8.7.4.1).
    Pattern(String),
}

impl Default for Color {
    fn default() -> Self {
        Color::Gray(0.0)
    }
}

impl Color {
    /// Renk uzayına bağlı bileşen sayısı.
    pub fn components(&self) -> usize {
        match self {
            Color::Gray(_) => 1,
            Color::Rgb(..) => 3,
            Color::Cmyk(..) => 4,
            Color::Pattern(_) => 0,
        }
    }

    /// Bileşenleri sırayla döndürür.
    pub fn as_components(&self) -> Vec<f64> {
        match *self {
            Color::Gray(g) => vec![g],
            Color::Rgb(r, g, b) => vec![r, g, b],
            Color::Cmyk(c, m, y, k) => vec![c, m, y, k],
            Color::Pattern(_) => Vec::new(),
        }
    }

    /// Bileşenlerden belirtilen uzay için renk üretir; yetersiz bileşende `None`.
    pub fn from_components(space: &ColorSpace, values: &[f64]) -> Option<Color> {
        match space {
            ColorSpace::DeviceGray => values.first().map(|&g| Color::Gray(g)),
            ColorSpace::CalGray {
                white_point,
                black_point,
                gamma,
            } => {
                let value = (*values.first()?).max(0.0);
                let normalized = ((value - black_point[1])
                    / (white_point[1] - black_point[1]).abs().max(1e-9))
                .max(0.0)
                .powf(*gamma);
                let [r, g, b] = xyz_to_rgb(
                    white_point[0] * normalized,
                    white_point[1] * normalized,
                    white_point[2] * normalized,
                );
                Some(Color::Rgb(r, g, b))
            }
            ColorSpace::DeviceRgb => {
                if values.len() >= 3 {
                    Some(Color::Rgb(values[0], values[1], values[2]))
                } else {
                    None
                }
            }
            ColorSpace::CalRgb {
                white_point,
                black_point: _,
                gamma,
                matrix,
            } => {
                if values.len() < 3 {
                    return None;
                }
                let a = values[0].max(0.0).powf(gamma[0]);
                let b = values[1].max(0.0).powf(gamma[1]);
                let c = values[2].max(0.0).powf(gamma[2]);
                let x = matrix[0] * a + matrix[1] * b + matrix[2] * c;
                let y = matrix[3] * a + matrix[4] * b + matrix[5] * c;
                let z = matrix[6] * a + matrix[7] * b + matrix[8] * c;
                // Beyaz noktayı D65'e ölçekle (basit chromatic adaptation).
                let scale = |index: usize, value: f64| {
                    let source = white_point[index].max(1e-9);
                    let target = DEFAULT_WHITE[index];
                    value * (target / source)
                };
                let [r, g, b] = xyz_to_rgb(scale(0, x), scale(1, y), scale(2, z));
                Some(Color::Rgb(r, g, b))
            }
            ColorSpace::Lab {
                white_point,
                black_point: _,
                range,
            } => {
                if values.len() < 3 {
                    return None;
                }
                let l = values[0].clamp(0.0, 100.0);
                let a = values[1].clamp(range[0], range[1]);
                let b = values[2].clamp(range[2], range[3]);
                let fy = (l + 16.0) / 116.0;
                let fx = fy + a / 500.0;
                let fz = fy - b / 200.0;
                let invert = |t: f64| {
                    let cube = t * t * t;
                    if cube > 0.008856 {
                        cube
                    } else {
                        (t - 16.0 / 116.0) / 7.787
                    }
                };
                let [r, g, b] = xyz_to_rgb(
                    white_point[0] * invert(fx),
                    white_point[1] * invert(fy),
                    white_point[2] * invert(fz),
                );
                Some(Color::Rgb(r, g, b))
            }
            ColorSpace::ICCBased {
                components,
                profile,
            } => {
                if values.len() < *components {
                    return None;
                }
                if !profile.is_empty() {
                    if let Some(rgb) =
                        crate::content::icc::transform_to_srgb(profile, &values[..*components])
                    {
                        return Some(Color::Rgb(rgb[0], rgb[1], rgb[2]));
                    }
                }
                // Profil yoksa/çözümlenemediyse bileşenleri cihaz uzayı say.
                match components {
                    1 => values.first().map(|&g| Color::Gray(g)),
                    3 => Some(Color::Rgb(values[0], values[1], values[2])),
                    4 => Some(Color::Cmyk(values[0], values[1], values[2], values[3])),
                    _ => None,
                }
            }
            ColorSpace::DeviceCmyk => {
                if values.len() >= 4 {
                    Some(Color::Cmyk(values[0], values[1], values[2], values[3]))
                } else {
                    None
                }
            }
            ColorSpace::Indexed {
                base,
                hival,
                lookup,
            } => {
                let index = (values.first()?.round().max(0.0) as usize).min(*hival);
                let components = base.components();
                if components == 0 {
                    return None;
                }
                let stride = lookup.len() / hival.saturating_add(1).max(1);
                let mut decoded = Vec::with_capacity(components);
                for channel in 0..components {
                    let byte = lookup
                        .get(index.saturating_mul(stride).saturating_add(channel))
                        .copied()
                        .unwrap_or(0);
                    decoded.push(f64::from(byte) / 255.0);
                }
                Color::from_components(base, &decoded)
            }
            ColorSpace::Separation {
                alternate, tint, ..
            } => {
                let amount = *values.first()?;
                let mut components = vec![amount; alternate.components()];
                if let Some(dict) = tint {
                    if crate::render::shading::apply_function_dict(dict, &[amount], &mut components)
                    {
                        // tint fonksiyonu bileşenleri üretti.
                    }
                }
                Color::from_components(alternate, &components)
            }
            ColorSpace::DeviceN {
                names,
                alternate,
                tint,
            } => {
                if values.len() < names.len() {
                    return None;
                }
                let count = alternate.components();
                let mut components = vec![0.0; count];
                if let Some(dict) = tint {
                    if !crate::render::shading::apply_function_dict(
                        dict,
                        &values[..names.len()],
                        &mut components,
                    ) {
                        return None;
                    }
                } else if names.len() == count {
                    components.copy_from_slice(&values[..count]);
                } else {
                    let maximum = values[..names.len()].iter().copied().fold(0.0f64, f64::max);
                    components.fill(maximum);
                }
                Color::from_components(alternate, &components)
            }
            ColorSpace::Pattern | ColorSpace::Unknown(_) => None,
        }
    }

    /// Verilen uzay için varsayılan (başlangıç) rengi döndürür.
    pub fn default_for(space: &ColorSpace) -> Color {
        match space {
            ColorSpace::DeviceGray => Color::Gray(0.0),
            ColorSpace::CalGray { .. } => Color::from_components(space, &[0.0]).unwrap_or_default(),
            ColorSpace::DeviceRgb => Color::Rgb(0.0, 0.0, 0.0),
            ColorSpace::CalRgb { .. } | ColorSpace::Lab { .. } => {
                Color::from_components(space, &[0.0, 0.0, 0.0]).unwrap_or_default()
            }
            ColorSpace::ICCBased { components, .. } => match components {
                4 => Color::Cmyk(0.0, 0.0, 0.0, 1.0),
                3 => Color::Rgb(0.0, 0.0, 0.0),
                _ => Color::Gray(0.0),
            },
            ColorSpace::DeviceCmyk => Color::Cmyk(0.0, 0.0, 0.0, 1.0),
            ColorSpace::Indexed { .. } => Color::from_components(space, &[0.0]).unwrap_or_default(),
            ColorSpace::Separation { alternate, .. } | ColorSpace::DeviceN { alternate, .. } => {
                Color::default_for(alternate)
            }
            ColorSpace::Pattern | ColorSpace::Unknown(_) => Color::Gray(0.0),
        }
    }

    /// Renği kayan nokta RGB bileşenlerine çevirir (0.0–1.0).
    pub fn to_rgb(&self) -> [f64; 3] {
        match *self {
            Color::Gray(g) => [clamp01(g); 3],
            Color::Rgb(r, g, b) => [clamp01(r), clamp01(g), clamp01(b)],
            Color::Cmyk(c, m, y, k) => [
                clamp01((1.0 - c) * (1.0 - k)),
                clamp01((1.0 - m) * (1.0 - k)),
                clamp01((1.0 - y) * (1.0 - k)),
            ],
            Color::Pattern(_) => [0.5, 0.5, 0.5],
        }
    }

    /// 8 bit kanal varsayımıyla RGBA'ya çevirir; sonraki çıktı katmanı için.
    ///
    /// Desen (pattern) renkleri doğrudan RGBA'ya çevrilemez; render
    /// katmanında desen ayrı uygulanır, burada nötr gri döner.
    pub fn to_rgba(&self) -> [u8; 4] {
        let [r, g, b] = self.to_rgb();
        [to8(r), to8(g), to8(b), 255]
    }
}

/// Renk uzayı kimliği.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum ColorSpace {
    /// `/DeviceGray`
    #[default]
    DeviceGray,

    /// `/DeviceRGB`
    DeviceRgb,

    /// `/DeviceCMYK`
    DeviceCmyk,

    /// `/CalGray` — beyaz nokta, siyah nokta ve gamma ile gri uzay.
    CalGray {
        white_point: [f64; 3],
        black_point: [f64; 3],
        gamma: f64,
    },
    /// `/CalRGB` — beyaz/siyah nokta, gamma vektörü ve XYZ matrisi.
    CalRgb {
        white_point: [f64; 3],
        black_point: [f64; 3],
        gamma: [f64; 3],
        matrix: [f64; 9],
    },
    /// `/Lab` — CIE L*a*b* uzayı.
    Lab {
        white_point: [f64; 3],
        black_point: [f64; 3],
        range: [f64; 4],
    },

    /// `/ICCBased` — bileşen sayısı `/N` ve gömülü ICC profili.
    ICCBased { components: usize, profile: Vec<u8> },

    /// `/Indexed` — taban uzay, üst sınır ve bayt tablosu.
    Indexed {
        base: Box<ColorSpace>,
        hival: usize,
        lookup: Vec<u8>,
    },

    /// `/Separation` — renk adı, alternatif uzay ve isteğe bağlı tint fonksiyonu.
    Separation {
        name: String,
        alternate: Box<ColorSpace>,
        tint: Option<BTreeMap<String, PdfObject>>,
    },

    /// `/DeviceN` — bileşen adları, alternatif uzay ve tint fonksiyonu.
    DeviceN {
        names: Vec<String>,
        alternate: Box<ColorSpace>,
        tint: Option<BTreeMap<String, PdfObject>>,
    },

    /// `/Pattern`
    Pattern,

    /// Henüz modellenmemiş veya özel uzay.
    Unknown(String),
}

impl ColorSpace {
    /// Standart bir cihaz uzayını isimle oluşturur.
    pub fn from_name(name: &str) -> Self {
        match name {
            "DeviceGray" | "G" => ColorSpace::DeviceGray,
            "DeviceRGB" | "RGB" => ColorSpace::DeviceRgb,
            "DeviceCMYK" | "CMYK" => ColorSpace::DeviceCmyk,
            "CalGray" => ColorSpace::CalGray {
                white_point: DEFAULT_WHITE,
                black_point: [0.0; 3],
                gamma: 1.0,
            },
            "CalRGB" => ColorSpace::CalRgb {
                white_point: DEFAULT_WHITE,
                black_point: [0.0; 3],
                gamma: [1.0; 3],
                matrix: IDENTITY_MATRIX,
            },
            "Lab" => ColorSpace::Lab {
                white_point: DEFAULT_WHITE,
                black_point: [0.0; 3],
                range: DEFAULT_LAB_RANGE,
            },
            "ICCBased" => ColorSpace::ICCBased {
                components: 3,
                profile: Vec::new(),
            },
            "Indexed" | "I" => ColorSpace::Indexed {
                base: Box::new(ColorSpace::DeviceRgb),
                hival: 255,
                lookup: Vec::new(),
            },
            "Separation" => ColorSpace::Separation {
                name: String::new(),
                alternate: Box::new(ColorSpace::DeviceGray),
                tint: None,
            },
            "DeviceN" => ColorSpace::DeviceN {
                names: Vec::new(),
                alternate: Box::new(ColorSpace::DeviceGray),
                tint: None,
            },
            "Pattern" => ColorSpace::Pattern,
            other => ColorSpace::Unknown(other.to_string()),
        }
    }

    /// PDF nesnesinden (isim veya parametreli dizi) renk uzayı oluşturur.
    pub fn from_object(object: &PdfObject) -> Option<Self> {
        match object {
            PdfObject::Name(name) => Some(Self::from_name(name)),
            PdfObject::Array(items) => {
                let kind = items.first()?.as_name()?;
                match kind {
                    "ICCBased" => {
                        let stream = items.get(1)?.as_stream()?;
                        let components = stream
                            .dict
                            .get("N")
                            .and_then(PdfObject::as_int)
                            .unwrap_or(3)
                            .clamp(1, 4) as usize;
                        Some(Self::ICCBased {
                            components,
                            profile: stream.data.clone(),
                        })
                    }
                    "Indexed" | "I" => {
                        let base = Self::from_object(items.get(1)?)?;
                        let hival = items
                            .get(2)
                            .and_then(PdfObject::as_int)
                            .unwrap_or(255)
                            .max(0) as usize;
                        let lookup = match items.get(3) {
                            Some(PdfObject::String(bytes)) => bytes.clone(),
                            Some(PdfObject::Stream(stream)) => stream.data.clone(),
                            _ => Vec::new(),
                        };
                        Some(Self::Indexed {
                            base: Box::new(base),
                            hival,
                            lookup,
                        })
                    }
                    "Separation" => {
                        let name = match items.get(1) {
                            Some(PdfObject::Name(name)) => name.clone(),
                            Some(PdfObject::String(bytes)) => {
                                String::from_utf8_lossy(bytes).into_owned()
                            }
                            _ => String::new(),
                        };
                        let alternate = Self::from_object(items.get(2)?)?;
                        let tint = items.get(3).and_then(PdfObject::as_dict).cloned();
                        Some(Self::Separation {
                            name,
                            alternate: Box::new(alternate),
                            tint,
                        })
                    }
                    "DeviceN" => {
                        let names = items
                            .get(1)
                            .and_then(PdfObject::as_array)
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|value| value.as_name().map(str::to_string))
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        let alternate = Self::from_object(items.get(2)?)?;
                        let tint = items.get(3).and_then(PdfObject::as_dict).cloned();
                        Some(Self::DeviceN {
                            names,
                            alternate: Box::new(alternate),
                            tint,
                        })
                    }
                    "CalGray" | "CalRGB" | "Lab" => {
                        let dict = items.get(1)?.as_dict()?;
                        let white = numbers(dict, "WhitePoint");
                        let black = numbers(dict, "BlackPoint");
                        let white_point = [
                            white.first().copied().unwrap_or(DEFAULT_WHITE[0]),
                            white.get(1).copied().unwrap_or(DEFAULT_WHITE[1]),
                            white.get(2).copied().unwrap_or(DEFAULT_WHITE[2]),
                        ];
                        let black_point = [
                            black.first().copied().unwrap_or(0.0),
                            black.get(1).copied().unwrap_or(0.0),
                            black.get(2).copied().unwrap_or(0.0),
                        ];
                        Some(match kind {
                            "CalGray" => Self::CalGray {
                                white_point,
                                black_point,
                                gamma: dict
                                    .get("Gamma")
                                    .and_then(PdfObject::as_real)
                                    .unwrap_or(1.0),
                            },
                            "CalRGB" => {
                                let gamma_values = numbers(dict, "Gamma");
                                let matrix_values = numbers(dict, "Matrix");
                                let mut gamma = [1.0; 3];
                                let mut matrix = IDENTITY_MATRIX;
                                for (slot, value) in gamma.iter_mut().zip(gamma_values) {
                                    *slot = value;
                                }
                                for (slot, value) in matrix.iter_mut().zip(matrix_values) {
                                    *slot = value;
                                }
                                Self::CalRgb {
                                    white_point,
                                    black_point,
                                    gamma,
                                    matrix,
                                }
                            }
                            _ => {
                                let range = numbers(dict, "Range");
                                Self::Lab {
                                    white_point,
                                    black_point,
                                    range: [
                                        range.first().copied().unwrap_or(DEFAULT_LAB_RANGE[0]),
                                        range.get(1).copied().unwrap_or(DEFAULT_LAB_RANGE[1]),
                                        range.get(2).copied().unwrap_or(DEFAULT_LAB_RANGE[2]),
                                        range.get(3).copied().unwrap_or(DEFAULT_LAB_RANGE[3]),
                                    ],
                                }
                            }
                        })
                    }
                    other => Some(Self::from_name(other)),
                }
            }
            _ => None,
        }
    }

    /// Varsayılan (başlangıç) rengi döndürür.
    pub fn default_color(&self) -> Color {
        Color::default_for(self)
    }

    /// Uzayın bileşen sayısı (modellenmemiş uzaylar için `0`).
    pub fn components(&self) -> usize {
        match self {
            ColorSpace::DeviceGray
            | ColorSpace::CalGray { .. }
            | ColorSpace::Separation { .. }
            | ColorSpace::Indexed { .. } => 1,
            ColorSpace::DeviceRgb | ColorSpace::CalRgb { .. } | ColorSpace::Lab { .. } => 3,
            ColorSpace::ICCBased { components, .. } => *components,
            ColorSpace::DeviceCmyk => 4,
            ColorSpace::DeviceN { names, .. } => names.len(),
            ColorSpace::Pattern | ColorSpace::Unknown(_) => 0,
        }
    }
}

/// Sözlükteki sayı dizisini okur.
fn numbers(dict: &BTreeMap<String, PdfObject>, key: &str) -> Vec<f64> {
    dict.get(key)
        .and_then(PdfObject::as_array)
        .map(|items| {
            items
                .iter()
                .map(|value| value.as_real().unwrap_or(0.0))
                .collect()
        })
        .unwrap_or_default()
}

/// CIE XYZ → sRGB (D65) dönüşümü.
fn xyz_to_rgb(x: f64, y: f64, z: f64) -> [f64; 3] {
    let linear = [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ];
    let encode = |value: f64| {
        let value = clamp01(value);
        if value <= 0.0031308 {
            12.92 * value
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        }
    };
    [encode(linear[0]), encode(linear[1]), encode(linear[2])]
}

/// `0.0`–`1.0` aralığına kırpar.
fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

/// Kanalı 8 bit tam sayıya çevirir.
fn to8(value: f64) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gray_has_one_component() {
        assert_eq!(Color::Gray(0.5).components(), 1);
        assert_eq!(Color::Gray(0.5).as_components(), vec![0.5]);
    }

    #[test]
    fn rgb_has_three_components() {
        assert_eq!(Color::Rgb(1.0, 0.0, 0.5).components(), 3);
        assert_eq!(
            Color::Rgb(1.0, 0.0, 0.5).as_components(),
            vec![1.0, 0.0, 0.5]
        );
    }

    #[test]
    fn cmyk_has_four_components() {
        assert_eq!(Color::Cmyk(0.0, 0.0, 0.0, 1.0).components(), 4);
    }

    #[test]
    fn resolves_color_space_names() {
        assert_eq!(ColorSpace::from_name("DeviceGray"), ColorSpace::DeviceGray);
        assert_eq!(ColorSpace::from_name("RGB"), ColorSpace::DeviceRgb);
        assert_eq!(ColorSpace::from_name("DeviceCMYK"), ColorSpace::DeviceCmyk);
        assert_eq!(
            ColorSpace::from_name("Yüzde"),
            ColorSpace::Unknown("Yüzde".into())
        );
    }

    #[test]
    fn cmyk_black_maps_to_rgb_black() {
        assert_eq!(Color::Cmyk(0.0, 0.0, 0.0, 1.0).to_rgba(), [0, 0, 0, 255]);
    }

    #[test]
    fn cmyk_white_maps_to_rgb_white() {
        assert_eq!(
            Color::Cmyk(0.0, 0.0, 0.0, 0.0).to_rgba(),
            [255, 255, 255, 255]
        );
    }

    #[test]
    fn indexed_color_space_looks_up_base_color() {
        let space = ColorSpace::Indexed {
            base: Box::new(ColorSpace::DeviceRgb),
            hival: 1,
            lookup: vec![255, 0, 0, 0, 255, 0],
        };
        assert_eq!(space.components(), 1);
        assert_eq!(
            Color::from_components(&space, &[1.0]),
            Some(Color::Rgb(0.0, 1.0, 0.0))
        );
        assert_eq!(
            Color::from_components(&space, &[0.0]),
            Some(Color::Rgb(1.0, 0.0, 0.0))
        );
    }

    #[test]
    fn icc_based_uses_embedded_profile() {
        let profile = tintbox::profile::serialize::save_to_mem(
            &tintbox::profile::virtuals::build_srgb_profile(),
        )
        .unwrap();
        let object = PdfObject::Array(vec![
            PdfObject::Name("ICCBased".into()),
            PdfObject::Stream(crate::object::PdfStream {
                dict: BTreeMap::from([("N".into(), PdfObject::Integer(3))]),
                data: profile,
            }),
        ]);
        let space = ColorSpace::from_object(&object).unwrap();
        let color = Color::from_components(&space, &[0.25, 0.5, 0.75]).unwrap();
        assert!(matches!(color, Color::Rgb(..)));
        let [r, g, b] = color.to_rgb();
        assert!((r - 0.25).abs() < 0.05, "r={r}");
        assert!((g - 0.5).abs() < 0.05, "g={g}");
        assert!((b - 0.75).abs() < 0.05, "b={b}");
    }

    #[test]
    fn icc_based_respects_component_count() {
        let stream = PdfObject::Stream(crate::object::PdfStream {
            dict: BTreeMap::from([("N".into(), PdfObject::Integer(4))]),
            data: Vec::new(),
        });
        let object = PdfObject::Array(vec![PdfObject::Name("ICCBased".into()), stream]);
        let space = ColorSpace::from_object(&object).unwrap();
        assert_eq!(
            space,
            ColorSpace::ICCBased {
                components: 4,
                profile: Vec::new()
            }
        );
        assert_eq!(
            Color::from_components(&space, &[0.0, 0.0, 0.0, 1.0]),
            Some(Color::Cmyk(0.0, 0.0, 0.0, 1.0))
        );
    }

    #[test]
    fn separation_applies_tint_function() {
        let tint = BTreeMap::from([
            ("FunctionType".into(), PdfObject::Integer(2)),
            (
                "Domain".into(),
                PdfObject::Array(vec![PdfObject::Real(0.0), PdfObject::Real(1.0)]),
            ),
            (
                "Range".into(),
                PdfObject::Array(vec![
                    PdfObject::Real(0.0),
                    PdfObject::Real(1.0),
                    PdfObject::Real(0.0),
                    PdfObject::Real(1.0),
                    PdfObject::Real(0.0),
                    PdfObject::Real(1.0),
                ]),
            ),
            (
                "C0".into(),
                PdfObject::Array(vec![
                    PdfObject::Real(0.0),
                    PdfObject::Real(0.0),
                    PdfObject::Real(0.0),
                ]),
            ),
            (
                "C1".into(),
                PdfObject::Array(vec![
                    PdfObject::Real(1.0),
                    PdfObject::Real(0.0),
                    PdfObject::Real(0.0),
                ]),
            ),
            ("N".into(), PdfObject::Real(1.0)),
        ]);
        let space = ColorSpace::Separation {
            name: "Spot".into(),
            alternate: Box::new(ColorSpace::DeviceRgb),
            tint: Some(tint),
        };
        assert_eq!(space.components(), 1);
        assert_eq!(
            Color::from_components(&space, &[0.5]),
            Some(Color::Rgb(0.5, 0.0, 0.0))
        );
    }

    #[test]
    fn device_n_without_tint_passes_components() {
        let space = ColorSpace::DeviceN {
            names: vec!["A".into(), "B".into(), "C".into(), "D".into()],
            alternate: Box::new(ColorSpace::DeviceCmyk),
            tint: None,
        };
        assert_eq!(space.components(), 4);
        assert_eq!(
            Color::from_components(&space, &[0.1, 0.2, 0.3, 0.4]),
            Some(Color::Cmyk(0.1, 0.2, 0.3, 0.4))
        );
    }

    #[test]
    fn calibration_spaces_convert_to_rgb() {
        let gray = ColorSpace::from_name("CalGray");
        let black = Color::from_components(&gray, &[0.0]).unwrap();
        let white = Color::from_components(&gray, &[1.0]).unwrap();
        assert!(black.to_rgb().iter().all(|channel| *channel < 0.01));
        assert!(white.to_rgb().iter().all(|channel| *channel > 0.9));

        let lab = ColorSpace::from_name("Lab");
        assert_eq!(lab.components(), 3);
        let white_lab = Color::from_components(&lab, &[100.0, 0.0, 0.0]).unwrap();
        assert!(white_lab.to_rgb().iter().all(|channel| *channel > 0.9));
        let black_lab = Color::from_components(&lab, &[0.0, 0.0, 0.0]).unwrap();
        assert!(black_lab.to_rgb().iter().all(|channel| *channel < 0.01));

        let cal_rgb = ColorSpace::from_name("CalRGB");
        let white_rgb = Color::from_components(&cal_rgb, &[1.0, 1.0, 1.0]).unwrap();
        assert!(white_rgb.to_rgb().iter().all(|channel| *channel > 0.9));
    }

    #[test]
    fn parses_indexed_resource_array() {
        let object = PdfObject::Array(vec![
            PdfObject::Name("Indexed".into()),
            PdfObject::Name("DeviceRGB".into()),
            PdfObject::Integer(1),
            PdfObject::String(vec![255, 0, 0, 0, 0, 255]),
        ]);
        let space = ColorSpace::from_object(&object).unwrap();
        assert_eq!(
            Color::from_components(&space, &[1.0]),
            Some(Color::Rgb(0.0, 0.0, 1.0))
        );
    }
}
