//! Yol (path) yapıları.
//!
//! PDF yolları alt yollara (subpath) ayrılır. Her alt yol `m` ile başlar ve
//! `l`, `c`, `v`, `y` ile uzatılır; `h` mevcut alt yolu kapatır. `re` bir
//! dikdörtgeni (dört adet `m`+`l`) üretir.
//!
//! Bu modül yalnızca yol geometrisini saklar; çizim (stroke/fill) bilgisi
//! [`crate::content::state::GraphicsState`] ve [`crate::content::interpreter`]
//! tarafında tutulur.

use crate::content::matrix::Matrix;

/// Bir yolsegmenti.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathSegment {
    /// Alt yol başlangıcı (move-to).
    MoveTo { x: f64, y: f64 },

    /// Doğrusal parça (line-to).
    LineTo { x: f64, y: f64 },

    /// Üçüncü dereceden Bézier eğrisi (control1, control2, bitiş).
    CubicBezier {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        x3: f64,
        y3: f64,
    },

    /// İkinci dereceden Bézier eğrisi.
    QuadraticBezier { x1: f64, y1: f64, x2: f64, y2: f64 },

    /// Mevcut alt yolu kapatır; başlangıca doğru gizli doğrusal parça ekler.
    Close,
}

/// Tüm segmentler ve subpath sınırı bilgisini içeren birleşik yol.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Path {
    segments: Vec<PathSegment>,
    current: (f64, f64),
    start: (f64, f64),
    subpath_count: usize,
    is_closed: bool,
}

impl Path {
    /// Boş yol oluşturur.
    pub fn new() -> Self {
        Self::default()
    }

    /// Segment listesinin salt-okunur dilimini döndürür.
    pub fn segments(&self) -> &[PathSegment] {
        &self.segments
    }

    /// Alt yol sayısı.
    pub fn subpath_count(&self) -> usize {
        self.subpath_count
    }

    /// Mevcut nokta (son eklenen nokta).
    pub fn current_point(&self) -> (f64, f64) {
        self.current
    }

    /// Mevcut alt yolun başlangıç noktası.
    pub fn start_point(&self) -> (f64, f64) {
        self.start
    }

    /// Yol boş mu?
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Segment sayısı.
    pub fn len(&self) -> usize {
        self.segments.len()
    }

    /// `m`: alt yol başlatır.
    pub fn move_to(&mut self, x: f64, y: f64) {
        self.segments.push(PathSegment::MoveTo { x, y });
        self.current = (x, y);
        self.start = (x, y);
        self.subpath_count += 1;
        self.is_closed = false;
    }

    /// `l`: doğrusal parça ekler.
    pub fn line_to(&mut self, x: f64, y: f64) {
        self.segments.push(PathSegment::LineTo { x, y });
        self.current = (x, y);
        self.is_closed = false;
    }

    /// `c`: Bézier eğrisi ekler.
    pub fn cubic_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x3: f64, y3: f64) {
        self.segments.push(PathSegment::CubicBezier {
            x1,
            y1,
            x2,
            y2,
            x3,
            y3,
        });
        self.current = (x3, y3);
        self.is_closed = false;
    }

    /// `h`: mevcut alt yolu kapatır.
    pub fn close(&mut self) {
        if self.subpath_count > 0 && !self.is_closed {
            self.segments.push(PathSegment::Close);
            self.current = self.start;
            self.is_closed = true;
        }
    }

    /// `re`: dikdörtgen yol ekler (saat yönünde bir alt yol).
    pub fn rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        let x2 = x + width;
        let y2 = y + height;
        self.move_to(x, y);
        self.line_to(x2, y);
        self.line_to(x2, y2);
        self.line_to(x, y2);
        self.close();
    }

    /// Yolun sınırlayıcı kutusunu hesaplar; boşsa `None`.
    pub fn bounding_box(&self) -> Option<[f64; 4]> {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;

        for segment in &self.segments {
            let point = match segment {
                PathSegment::MoveTo { x, y } => Some((*x, *y)),
                PathSegment::LineTo { x, y } => Some((*x, *y)),
                PathSegment::CubicBezier { x3, y3, .. } => Some((*x3, *y3)),
                PathSegment::QuadraticBezier { x2, y2, .. } => Some((*x2, *y2)),
                PathSegment::Close => None,
            };
            if let Some((x, y)) = point {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }

        if min_x.is_infinite() {
            None
        } else {
            Some([min_x, min_y, max_x, max_y])
        }
    }

    /// Mevcut yolu sıfırlar.
    pub fn clear(&mut self) {
        self.segments.clear();
        self.current = (0.0, 0.0);
        self.start = (0.0, 0.0);
        self.subpath_count = 0;
        self.is_closed = false;
    }

    /// Yolu bir afin dönüşümle dönüştürür.
    pub fn transformed(&self, matrix: Matrix) -> Self {
        let mut transformed = Self::new();
        for segment in &self.segments {
            match *segment {
                PathSegment::MoveTo { x, y } => {
                    let (x, y) = matrix.transform_point(x, y);
                    transformed.move_to(x, y);
                }
                PathSegment::LineTo { x, y } => {
                    let (x, y) = matrix.transform_point(x, y);
                    transformed.line_to(x, y);
                }
                PathSegment::CubicBezier {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    let (x1, y1) = matrix.transform_point(x1, y1);
                    let (x2, y2) = matrix.transform_point(x2, y2);
                    let (x3, y3) = matrix.transform_point(x3, y3);
                    transformed.cubic_to(x1, y1, x2, y2, x3, y3);
                }
                PathSegment::QuadraticBezier { x1, y1, x2, y2 } => {
                    let (x1, y1) = matrix.transform_point(x1, y1);
                    let (x2, y2) = matrix.transform_point(x2, y2);
                    transformed
                        .segments
                        .push(PathSegment::QuadraticBezier { x1, y1, x2, y2 });
                    transformed.current = (x2, y2);
                    transformed.is_closed = false;
                }
                PathSegment::Close => transformed.close(),
            }
        }
        transformed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_path_is_empty() {
        let path = Path::new();
        assert!(path.is_empty());
        assert_eq!(path.len(), 0);
        assert_eq!(path.bounding_box(), None);
    }

    #[test]
    fn rect_builds_four_corners() {
        let mut path = Path::new();
        path.rect(0.0, 0.0, 100.0, 50.0);
        assert_eq!(path.subpath_count(), 1);
        assert_eq!(path.len(), 5);
        assert_eq!(path.bounding_box(), Some([0.0, 0.0, 100.0, 50.0]));
    }

    #[test]
    fn close_returns_to_start() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.line_to(10.0, 0.0);
        path.close();
        assert_eq!(path.current_point(), (0.0, 0.0));
    }

    #[test]
    fn multiple_subpaths_counted() {
        let mut path = Path::new();
        path.move_to(0.0, 0.0);
        path.line_to(1.0, 1.0);
        path.move_to(5.0, 5.0);
        path.line_to(6.0, 6.0);
        assert_eq!(path.subpath_count(), 2);
    }

    #[test]
    fn clear_resets_state() {
        let mut path = Path::new();
        path.rect(0.0, 0.0, 1.0, 1.0);
        path.clear();
        assert!(path.is_empty());
        assert_eq!(path.current_point(), (0.0, 0.0));
    }
}
