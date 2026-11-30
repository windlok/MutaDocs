//! Grafik durumu ve durum yığını.
//!
//! PDF içerik akışı bir **grafik durumu** üzerinde çalışır. `q` mevcut durumu
//! yığına iter, `Q` geri alır. `cm` dönüşüm matrisini (CTM) çarpar; `w`, `J`,
//! `j`, `M`, `d`, `ri`, `i` çizim parametrelerini ayarlar.
//!
//! Bu modül ayrıca `gs` genişletilmiş grafik durumundan kaynaklanan ek
//! parametreleri (şeffaflık, çizgi stili, vb.) de içerir.

use crate::content::color::{Color, ColorSpace};
use crate::content::matrix::Matrix;
use crate::content::text::TextState;

/// Anahat uç (line cap) stili (`J`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineCap {
    /// Düz (`0`)
    #[default]
    Butt,

    /// Yuvarlak (`1`)
    Round,

    /// Kare (`2`)
    ProjectingSquare,
}

impl LineCap {
    /// `J` değerini üretir.
    pub fn from_int(value: i64) -> Self {
        match value {
            0 => LineCap::Butt,
            1 => LineCap::Round,
            2 => LineCap::ProjectingSquare,
            _ => LineCap::Butt,
        }
    }
}

/// Anahat birleşim (line join) stili (`j`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineJoin {
    /// Mikrop (`0`)
    #[default]
    Miter,

    /// Yuvarlak (`1`)
    Round,

    /// Küçük (`2`)
    Bevel,
}

impl LineJoin {
    /// `j` değerini üretir.
    pub fn from_int(value: i64) -> Self {
        match value {
            0 => LineJoin::Miter,
            1 => LineJoin::Round,
            2 => LineJoin::Bevel,
            _ => LineJoin::Miter,
        }
    }
}

/// Renk işleme niyeti (`ri`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderingIntent {
    /// `/RelativeColorimetric` (varsayılan)
    #[default]
    RelativeColorimetric,

    /// `/AbsoluteColorimetric`
    AbsoluteColorimetric,

    /// `/Saturation`
    Saturation,

    /// `/Perceptual`
    Perceptual,
}

/// PDF compositing blend mode (`/BM`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    /// Ayrılmaz blend modları (ISO 32000-1, Tablo 136): renk kanalları
    /// birbirinden bağımsız işlenemez; HSL uzayında çalışırlar.
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    pub fn from_name(name: &str) -> Self {
        match name {
            "Multiply" => Self::Multiply,
            "Screen" => Self::Screen,
            "Overlay" => Self::Overlay,
            "Darken" => Self::Darken,
            "Lighten" => Self::Lighten,
            "ColorDodge" => Self::ColorDodge,
            "ColorBurn" => Self::ColorBurn,
            "HardLight" => Self::HardLight,
            "SoftLight" => Self::SoftLight,
            "Difference" => Self::Difference,
            "Exclusion" => Self::Exclusion,
            "Hue" => Self::Hue,
            "Saturation" => Self::Saturation,
            "Color" => Self::Color,
            "Luminosity" => Self::Luminosity,
            _ => Self::Normal,
        }
    }
}

impl RenderingIntent {
    /// İsimden niyet üretir.
    pub fn from_name(name: &str) -> Self {
        match name {
            "AbsoluteColorimetric" => RenderingIntent::AbsoluteColorimetric,
            "Saturation" => RenderingIntent::Saturation,
            "Perceptual" => RenderingIntent::Perceptual,
            _ => RenderingIntent::RelativeColorimetric,
        }
    }
}

/// Dolgu alanı kuralı (`f` ve `f*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindingRule {
    /// Sıfır-olmayan sarım sayısı (varsayılan)
    #[default]
    NonZero,

    /// Tek/çift (even-odd)
    EvenOdd,
}

/// Anahat çizim parametreleri.
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeStyle {
    /// Çizgi kalınlığı (`w`), kullanıcı birimi cinsinden.
    pub line_width: f64,

    /// Uç stili (`J`).
    pub line_cap: LineCap,

    /// Birleşim stili (`j`).
    pub line_join: LineJoin,

    /// Mikrop sınırı (`M`).
    pub miter_limit: f64,

    /// Kesikli çizgi deseni (`d`): dizi ve faz.
    pub dash_pattern: Vec<f64>,
    pub dash_phase: f64,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self {
            line_width: 1.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: 10.0,
            dash_pattern: Vec::new(),
            dash_phase: 0.0,
        }
    }
}

impl StrokeStyle {
    /// Boş (kesiksiz) desen.
    pub fn solid() -> Self {
        Self::default()
    }
}

/// Tek bir grafik durumu.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphicsState {
    /// Dönüşüm matrisi (CTM).
    pub ctm: Matrix,

    /// Anahat çizim parametreleri.
    pub stroke_style: StrokeStyle,

    /// Anahat rengi.
    pub stroke_color: Color,

    /// Dolgu rengi.
    pub fill_color: Color,

    /// Anahat renk uzayı.
    pub stroke_color_space: ColorSpace,

    /// Dolgu renk uzayı.
    pub fill_color_space: ColorSpace,

    /// Metin durumu.
    pub text_state: TextState,

    /// Renk işleme niyeti.
    pub rendering_intent: RenderingIntent,

    /// Düzlük toleransı (`i`).
    pub flatness: f64,

    /// Yumuşaklık toleransı.
    pub smoothness: f64,

    /// Karakter-karakter yazı tipi ölçeği (CMS).
    pub char_spacing_scale: f64,

    /// Non-stroking and stroking alpha constants (`ca` and `CA`).
    pub fill_alpha: f64,
    pub stroke_alpha: f64,

    /// Current blend mode.
    pub blend_mode: BlendMode,

    /// Aktif kırpma yolu (grafik durumunun parçası).
    ///
    /// ISO 32000-1, 8.5.3: kırpma yolu `q` ile kaydedilir ve `Q` ile geri
    /// yüklenir. `W`/`W*` operatörleri yeni kırpma yolunu *kesişim* olarak
    /// belirler.
    pub clip: Option<ClipPath>,
}

/// Kırpma yolu ve alan kuralı.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipPath {
    /// Kırpma yolu (CTM uygulanmış hâlde).
    pub path: crate::content::path::Path,
    /// Alan kuralı (sıfır-olmayan veya tek/çift).
    pub winding: WindingRule,
}

impl Default for GraphicsState {
    fn default() -> Self {
        Self {
            ctm: Matrix::IDENTITY,
            stroke_style: StrokeStyle::default(),
            stroke_color: Color::Gray(0.0),
            fill_color: Color::Gray(0.0),
            stroke_color_space: ColorSpace::DeviceGray,
            fill_color_space: ColorSpace::DeviceGray,
            text_state: TextState::new(),
            rendering_intent: RenderingIntent::RelativeColorimetric,
            flatness: 1.0,
            smoothness: 0.01,
            char_spacing_scale: 1.0,
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            blend_mode: BlendMode::Normal,
            clip: None,
        }
    }
}

impl GraphicsState {
    /// Standart bir durum oluşturur.
    pub fn new() -> Self {
        Self::default()
    }

    /// CTM'yi `cm` parametresiyle günceller: `CTM = cm × CTM`.
    ///
    /// Aşırı büyük/NaN bileşenli matrisler render güvenliği için yok sayılır
    /// (PDF uygulama sınırı taşmaları; A019 gibi edge case'ler).
    pub fn concat_ctm(&mut self, matrix: Matrix) {
        let next = matrix.multiply(self.ctm);
        let ok = [next.a, next.b, next.c, next.d, next.e, next.f]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1.0e15);
        if ok {
            self.ctm = next;
        }
    }

    /// Renk uzayını ve onun varsayılan rengini ayarlar.
    pub fn set_color_space(&mut self, stroke: bool, space: ColorSpace) {
        let color = space.default_color();
        if stroke {
            self.stroke_color_space = space;
            self.stroke_color = color;
        } else {
            self.fill_color_space = space;
            self.fill_color = color;
        }
    }
}

/// `q`/`Q` ile yönetilen grafik durumu yığını.
#[derive(Debug, Clone, Default)]
pub struct GraphicsStateStack {
    states: Vec<GraphicsState>,
}

impl GraphicsStateStack {
    /// Tek bir başlangıç durumu ile yığın oluşturur.
    pub fn new() -> Self {
        Self {
            states: vec![GraphicsState::new()],
        }
    }

    /// Aktif durumu döndürür.
    pub fn current(&self) -> &GraphicsState {
        self.states.last().expect("grafik durumu yığını boş olamaz")
    }

    /// Aktif durumu değiştirilebilir olarak döndürür.
    pub fn current_mut(&mut self) -> &mut GraphicsState {
        self.states
            .last_mut()
            .expect("grafik durumu yığını boş olamaz")
    }

    /// Mevcut durumu kopyalayıp yığına iter (`q`).
    pub fn push(&mut self) {
        let state = self.current().clone();
        self.states.push(state);
    }

    /// Yığının en üst durumunu çıkarır (`Q`).
    ///
    /// Çıkarılan durum döndürülür: çağıran taraf, kırpma yolu gibi durumun
    /// parçası olan öğeleri geri yükleyebilir.
    pub fn pop(&mut self) -> Option<GraphicsState> {
        if self.states.len() > 1 {
            self.states.pop()
        } else {
            None
        }
    }

    /// Yığındaki durum sayısı.
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Boş mu?
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// Yığını başlangıç durumuna sıfırlar.
    pub fn clear(&mut self) {
        self.states.clear();
        self.states.push(GraphicsState::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_starts_with_one_state() {
        let stack = GraphicsStateStack::new();
        assert_eq!(stack.len(), 1);
        assert_eq!(stack.current().ctm, Matrix::IDENTITY);
    }

    #[test]
    fn push_and_pop_roundtrip() {
        let mut stack = GraphicsStateStack::new();
        stack.current_mut().ctm = Matrix::scale(2.0, 2.0);
        stack.push();
        stack.current_mut().ctm = Matrix::translate(5.0, 5.0);
        assert!(stack.pop().is_some());
        assert_eq!(stack.current().ctm, Matrix::scale(2.0, 2.0));
        assert!(stack.pop().is_none(), "son durum çıkarılamaz");
        assert_eq!(stack.current().ctm, Matrix::scale(2.0, 2.0));
    }

    #[test]
    fn concat_multiplies_ctm() {
        let mut state = GraphicsState::new();
        state.concat_ctm(Matrix::translate(10.0, 0.0));
        assert_eq!(state.ctm.transform_point(1.0, 1.0), (11.0, 1.0));
    }

    #[test]
    fn set_color_space_updates_default_color() {
        let mut state = GraphicsState::new();
        state.set_color_space(false, ColorSpace::DeviceCmyk);
        assert_eq!(state.fill_color, Color::Cmyk(0.0, 0.0, 0.0, 1.0));
        assert_eq!(state.fill_color_space, ColorSpace::DeviceCmyk);
    }

    #[test]
    fn line_cap_and_join_from_int() {
        assert_eq!(LineCap::from_int(1), LineCap::Round);
        assert_eq!(LineJoin::from_int(2), LineJoin::Bevel);
    }
}
