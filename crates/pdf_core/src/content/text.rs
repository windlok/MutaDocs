//! Metin durumu, metin nesnesi ve harf konumları.
//!
//! PDF'de metin, `BT` ile başlayıp `ET` ile biten **metin nesnesi** içinde
//! üretilir. Konum, `Td`/`TD`/`Tm`/`T*` ile güncellenen bir metin matrisi
//! üzerinden belirlenir. Bu modül metin durumunu, üretilen harfleri ve
//! bunların kullanıcı uzayında konumlarını modeller.
//!
//! Glyph genişlikleri bir [`FontProvider`] üzerinden temin edilir; gerçek font
//! ölçümü bu arayüzün uygulamaları (ör. `font::FontEngine`) tarafından sağlanır.
//! Sağlayıcı verilmediğinde makul bir varsayılan (0.5 em) kullanılır.

use crate::content::path::PathSegment;

/// Metin işleme (rendering) modu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextRenderingMode {
    /// Dolgu (varsayılan).
    #[default]
    Fill,

    /// Anahat (stroke).
    Stroke,

    /// Dolgu + anahat.
    FillStroke,

    /// Görünmez (yalnızca kırpma).
    Invisible,

    /// Dolgu + kırpma yolu.
    FillClip,

    /// Anahat + kırpma yolu.
    StrokeClip,

    /// Dolgu + anahat + kırpma.
    FillStrokeClip,

    /// Yalnızca kırpma.
    Clip,
}

impl TextRenderingMode {
    /// `Tr` operatörünün tam sayı değerinden modu üretir.
    pub fn from_int(value: i64) -> Self {
        match value {
            0 => TextRenderingMode::Fill,
            1 => TextRenderingMode::Stroke,
            2 => TextRenderingMode::FillStroke,
            3 => TextRenderingMode::Invisible,
            4 => TextRenderingMode::FillClip,
            5 => TextRenderingMode::StrokeClip,
            6 => TextRenderingMode::FillStrokeClip,
            7 => TextRenderingMode::Clip,
            _ => TextRenderingMode::Fill,
        }
    }

    /// Modu tam sayı değerine çevirir.
    pub fn as_int(&self) -> i64 {
        match self {
            TextRenderingMode::Fill => 0,
            TextRenderingMode::Stroke => 1,
            TextRenderingMode::FillStroke => 2,
            TextRenderingMode::Invisible => 3,
            TextRenderingMode::FillClip => 4,
            TextRenderingMode::StrokeClip => 5,
            TextRenderingMode::FillStrokeClip => 6,
            TextRenderingMode::Clip => 7,
        }
    }

    /// Dolgu uygulansın mı?
    pub fn fills(&self) -> bool {
        matches!(
            self,
            TextRenderingMode::Fill
                | TextRenderingMode::FillStroke
                | TextRenderingMode::FillClip
                | TextRenderingMode::FillStrokeClip
        )
    }

    /// Anahat uygulansın mı?
    pub fn strokes(&self) -> bool {
        matches!(
            self,
            TextRenderingMode::Stroke
                | TextRenderingMode::FillStroke
                | TextRenderingMode::StrokeClip
                | TextRenderingMode::FillStrokeClip
        )
    }

    /// Kırpma uygulanır mı?
    pub fn clips(&self) -> bool {
        matches!(
            self,
            TextRenderingMode::Invisible
                | TextRenderingMode::FillClip
                | TextRenderingMode::StrokeClip
                | TextRenderingMode::FillStrokeClip
                | TextRenderingMode::Clip
        )
    }
}

/// Metin durumu (`Tc Tw Tz TL Tf Tr Ts` operatörleri).
#[derive(Debug, Clone, PartialEq)]
pub struct TextState {
    /// Harf boşluğu (`Tc`), yatay birim cinsinden.
    pub char_spacing: f64,

    /// Kelime boşluğu (`Tw`), yatay birim cinsinden.
    pub word_spacing: f64,

    /// Yatay ölçek (`Tz`), yüzde cinsinden; 100 = %100.
    pub horizontal_scale: f64,

    /// Satır aralığı (`TL`), kullanıcı birimi cinsinden.
    pub leading: f64,

    /// Aktif font adı (`Tf` ile `/F1` gibi kaynak adı).
    pub font_name: Option<String>,

    /// Aktif font boyutu (`Tf`).
    pub font_size: f64,

    /// İşleme modu (`Tr`).
    pub rendering_mode: TextRenderingMode,

    /// Metin dikey kayması (`Ts`).
    pub rise: f64,
}

impl Default for TextState {
    fn default() -> Self {
        Self {
            // PDF 32000-1: yatay ölçek varsayılanı %100'tür (Tz).
            horizontal_scale: 100.0,
            ..Self::empty()
        }
    }
}

impl TextState {
    fn empty() -> Self {
        Self {
            char_spacing: 0.0,
            word_spacing: 0.0,
            horizontal_scale: 100.0,
            leading: 0.0,
            font_name: None,
            font_size: 0.0,
            rendering_mode: TextRenderingMode::Fill,
            rise: 0.0,
        }
    }
}

impl TextState {
    /// Varsayılan metin durumu.
    pub fn new() -> Self {
        Self::default()
    }

    /// Harf kodu için yatay ilerlemeyi hesaplar.
    ///
    /// `width_1000`, 1/1000 em cinsinden glyph genişliğidir. Boşluk karakteri
    /// için kelime boşluğu da eklenir.
    pub fn advance_width(&self, _code: u32, width_1000: f64, is_space: bool) -> f64 {
        let glyph = width_1000 / 1000.0 * self.font_size;
        let extra = self.char_spacing + if is_space { self.word_spacing } else { 0.0 };
        (glyph + extra) * (self.horizontal_scale / 100.0)
    }
}

/// Tek bir karakter ve konum bilgisi.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextChar {
    /// Karakter kodu (font'un kod haritasına göre).
    pub code: u32,

    /// Kullanıcı uzayındaki görünüm konumu (alt sol, metin tabanı).
    pub x: f64,
    pub y: f64,

    /// Bu harfin yatay ilerlemesi.
    pub advance: f64,

    /// Harf boşluğu uygulanmadan önceki ham genişlik (1/1000 em).
    pub width: f64,

    /// TrueType glyph konturlarının normalize edilmiş yolu.
    pub outline: Option<Vec<Vec<PathSegment>>>,

    /// Bu harfin dolgu (fill) rengi — glyph çizilirken geçerli olan grafik
    /// durumu rengi (ISO 32000-1 Bölüm 9.4).
    pub color: crate::content::color::Color,

    /// Bu harfin anahat (stroke) rengi.
    pub stroke_color: crate::content::color::Color,
}

/// Metin nesnesinden üretilen bir metin bloğu.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    /// Kullanılan font kaynak adı.
    pub font_name: String,

    /// Font boyutu.
    pub font_size: f64,

    /// İşleme modu.
    pub rendering_mode: TextRenderingMode,

    /// Bloktaki harfler.
    pub chars: Vec<TextChar>,
}

impl TextRun {
    /// Harf sayısı.
    pub fn len(&self) -> usize {
        self.chars.len()
    }

    /// Boş mu?
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// Harflerin sınırlayıcı kutusunu döndürür; yoksa `None`.
    pub fn bounding_box(&self) -> Option<[f64; 4]> {
        if self.chars.is_empty() {
            return None;
        }
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for ch in &self.chars {
            let right = ch.x + ch.advance;
            let top = ch.y + self.font_size;
            min_x = min_x.min(ch.x);
            min_y = min_y.min(ch.y);
            max_x = max_x.max(right);
            max_y = max_y.max(top);
        }
        Some([min_x, min_y, max_x, max_y])
    }

    /// Metnin düz dizisini döndürür (UTF-8'e çevrilmeden).
    pub fn codes(&self) -> Vec<u32> {
        self.chars.iter().map(|ch| ch.code).collect()
    }
}

/// Font ölçüm sağlayıcısı.
///
/// Gerçek uygulamada `/Font` sözlüğündeki font nesnesinden glyph genişlikleri
/// (ve daha sonra outline yolları) üretilecektir. Bu arayüz, metin yorumlayıcının
/// font uygulamasından bağımsız çalışmasını sağlar.
pub trait FontProvider {
    /// Belirtilen karakter kodunun genişliğini 1/1000 em cinsinden döndürür.
    ///
    /// `None` ise çağıran taraf varsayılan genişliği kullanır.
    fn char_width(&self, font_name: &str, code: u32) -> Option<f64>;

    /// Font çok baytlı kodlama (örn. Type0/Identity-H) kullanıyor mu?
    fn is_multibyte(&self, _font_name: &str) -> bool {
        false
    }

    /// Karakter glyph'inin normalize edilmiş path konturlarını döndürür.
    fn glyph_path(
        &self,
        _font_name: &str,
        _code: u32,
    ) -> Option<Vec<Vec<crate::content::path::PathSegment>>> {
        None
    }
}

/// Hiç ölçüm sağlamayan, varsayılan genişliğe düşen font sağlayıcı.
#[derive(Debug, Default)]
pub struct NullFontProvider;

impl FontProvider for NullFontProvider {
    fn char_width(&self, _font_name: &str, _code: u32) -> Option<f64> {
        None
    }
}

/// Karakter kodunun boşluk olup olmadığını belirler.
pub fn is_space_code(code: u32) -> bool {
    matches!(code, 0x20 | 0x09 | 0x0A | 0x0D)
}

/// Font boyutundan ve genişlikten gelen makul bir ilerleme hesaplar.
pub const DEFAULT_WIDTH_1000: f64 = 500.0;

/// Glyph için varsayılan genişliği verir.
pub fn default_width_1000() -> f64 {
    DEFAULT_WIDTH_1000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendering_mode_roundtrips() {
        for mode in [
            TextRenderingMode::Fill,
            TextRenderingMode::Stroke,
            TextRenderingMode::FillStroke,
            TextRenderingMode::Invisible,
            TextRenderingMode::FillClip,
            TextRenderingMode::StrokeClip,
            TextRenderingMode::FillStrokeClip,
            TextRenderingMode::Clip,
        ] {
            assert_eq!(TextRenderingMode::from_int(mode.as_int()), mode);
        }
    }

    #[test]
    fn advance_accounts_for_spacing_and_scale() {
        let state = TextState {
            char_spacing: 1.0,
            word_spacing: 2.0,
            horizontal_scale: 200.0,
            font_size: 10.0,
            ..Default::default()
        };
        assert_eq!(state.advance_width(0x41, 500.0, false), 12.0);
        assert_eq!(state.advance_width(0x20, 500.0, true), 16.0);
    }

    #[test]
    fn space_codes_detected() {
        assert!(is_space_code(0x20));
        assert!(is_space_code(0x09));
        assert!(!is_space_code(0x41));
    }

    #[test]
    fn text_run_bounding_box() {
        let run = TextRun {
            font_name: "F1".into(),
            font_size: 10.0,
            rendering_mode: TextRenderingMode::Fill,
            chars: vec![
                TextChar {
                    code: 0x41,
                    x: 0.0,
                    y: 0.0,
                    advance: 5.0,
                    width: 500.0,
                    outline: None,
                    ..Default::default()
                },
                TextChar {
                    code: 0x42,
                    x: 5.0,
                    y: 0.0,
                    advance: 5.0,
                    width: 500.0,
                    outline: None,
                    ..Default::default()
                },
            ],
        };
        assert_eq!(run.bounding_box(), Some([0.0, 0.0, 10.0, 10.0]));
        assert_eq!(run.len(), 2);
    }

    #[test]
    fn empty_text_run_has_no_box() {
        let run = TextRun {
            font_name: "F1".into(),
            font_size: 12.0,
            rendering_mode: TextRenderingMode::Fill,
            chars: Vec::new(),
        };
        assert_eq!(run.bounding_box(), None);
        assert!(run.is_empty());
    }
}
