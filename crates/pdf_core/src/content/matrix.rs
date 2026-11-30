//! İki boyutlu afin dönüşümler (PDF grafik durumundaki CTM).
//!
//! PDF, 3×3 afin matrisleri altı parametreyle temsil eder:
//!
//! ```text
//! | a b 0 |
//! | c d 0 |
//! | e f 1 |
//! ```
//!
//! Bu modül aynı altı parametreyi [`Matrix`] üzerinde modeller. Nokta
//! dönüşümü `x' = a·x + c·y + e`, `y' = b·x + d·y + f` olarak yapılır.
//!
//! Dönüşüm sırası önemlidir: `m1.multiply(m2)`, önce `m2` sonra `m1`
//! uygular. PDF `cm` operatörü bu sırayla CTM'yi günceller:
//! `CTM_yeni = M_cm × CTM_eski`.

/// PDF'nin `[a b c d e f]` gösterimine karşılık gelen afin matris.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Matrix {
    /// Ölçek/kaydırma bileşeni.
    pub a: f64,
    /// Eğim bileşeni.
    pub b: f64,
    /// Eğim bileşeni.
    pub c: f64,
    /// Ölçek/kaydırma bileşeni.
    pub d: f64,
    /// Yatay çeviri.
    pub e: f64,
    /// Dikey çeviri.
    pub f: f64,
}

impl Matrix {
    /// Birim (özdeş) matris.
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// Altı parametreyle doğrudan matris oluşturur.
    pub const fn new(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> Self {
        Self { a, b, c, d, e, f }
    }

    /// Öteleme matrisi.
    pub const fn translate(tx: f64, ty: f64) -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, tx, ty)
    }

    /// Ölçekleme matrisi.
    pub const fn scale(sx: f64, sy: f64) -> Self {
        Self::new(sx, 0.0, 0.0, sy, 0.0, 0.0)
    }

    /// Saat yönünün tersine `angle` radyan döndürme matrisi.
    pub fn rotate(angle: f64) -> Self {
        let (sine, cosine) = angle.sin_cos();
        Self::new(cosine, sine, -sine, cosine, 0.0, 0.0)
    }

    /// Eğim (shear) matrisi.
    pub fn skew(alpha: f64, beta: f64) -> Self {
        Self::new(1.0, alpha.tan(), beta.tan(), 1.0, 0.0, 0.0)
    }

    /// `self × other` döndürür; uygulama sırası önce `other`, sonra `self`'tir.
    pub fn multiply(self, other: Self) -> Self {
        Self::new(
            self.a * other.a + self.c * other.b,
            self.b * other.a + self.d * other.b,
            self.a * other.c + self.c * other.d,
            self.b * other.c + self.d * other.d,
            self.a * other.e + self.c * other.f + self.e,
            self.b * other.e + self.d * other.f + self.f,
        )
    }

    /// Noktayı dönüştürür (çeviri dahil).
    /// Aşırı büyük/NaN sonuçlar render güvenliği için sınırlanır (PDF
    /// gerçek sayı uygulama sınırları ve rasterizer taşmasını önler).
    pub fn transform_point(self, x: f64, y: f64) -> (f64, f64) {
        let clamp = |v: f64| {
            if v.is_finite() {
                v.clamp(-1.0e9, 1.0e9)
            } else if v.is_sign_positive() {
                1.0e9
            } else {
                -1.0e9
            }
        };
        (
            clamp(self.a * x + self.c * y + self.e),
            clamp(self.b * x + self.d * y + self.f),
        )
    }

    /// Vektörü dönüştürür (çeviri hariç); çizgi uzunlukları için uygundur.
    pub fn transform_vector(self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.c * y, self.b * x + self.d * y)
    }

    /// Determinant.
    pub fn determinant(self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// Ters matrisi döndürür; singülerse `None`.
    pub fn invert(self) -> Option<Self> {
        let det = self.determinant();
        if det.abs() < f64::EPSILON {
            return None;
        }
        let inv = 1.0 / det;
        Some(Self::new(
            self.d * inv,
            -self.b * inv,
            -self.c * inv,
            self.a * inv,
            (self.c * self.f - self.d * self.e) * inv,
            (self.b * self.e - self.a * self.f) * inv,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_leaves_points_unchanged() {
        assert_eq!(Matrix::IDENTITY.transform_point(3.0, 4.0), (3.0, 4.0));
    }

    #[test]
    fn translates_points() {
        assert_eq!(
            Matrix::translate(10.0, 20.0).transform_point(1.0, 2.0),
            (11.0, 22.0)
        );
    }

    #[test]
    fn scales_points() {
        assert_eq!(
            Matrix::scale(2.0, 3.0).transform_point(1.0, 1.0),
            (2.0, 3.0)
        );
    }

    #[test]
    fn rotates_ninety_degrees() {
        let rotated = Matrix::rotate(std::f64::consts::FRAC_PI_2);
        let (x, y) = rotated.transform_point(1.0, 0.0);
        assert!((x - 0.0).abs() < 1e-9);
        assert!((y - 1.0).abs() < 1e-9);
    }

    #[test]
    fn multiply_applies_right_then_left() {
        let scale = Matrix::scale(2.0, 2.0);
        let translate = Matrix::translate(10.0, 0.0);
        let combined = translate.multiply(scale);
        assert_eq!(combined.transform_point(1.0, 1.0), (12.0, 2.0));
    }

    #[test]
    fn invert_undoes_transformation() {
        let m = Matrix::new(2.0, 0.0, 0.0, 3.0, 0.0, 0.0);
        let inv = m.invert().unwrap();
        let (x, y) = inv.transform_point(4.0, 9.0);
        assert!((x - 2.0).abs() < 1e-9);
        assert!((y - 3.0).abs() < 1e-9);
    }

    #[test]
    fn singular_matrix_has_no_inverse() {
        assert!(Matrix::scale(0.0, 1.0).invert().is_none());
    }
}
