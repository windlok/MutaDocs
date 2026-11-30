//! Açıklama (annotation) modeli.
//!
//! ISO 32000-1 Bölüm 12.5'te tanımlanan annotation tiplerini modeller.
//! Her annotation bir sayfa koordinatında dikdörtgen (rect) ve türüne
//! bağlı ek veriler içerir.

/// Sayfa koordinatlarında eksen-parallel dikdörtgen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn new(x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// Nokta içeriğinde mi?
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }

    pub fn width(&self) -> f64 {
        (self.x1 - self.x0).abs()
    }

    pub fn height(&self) -> f64 {
        (self.y1 - self.y0).abs()
    }

    pub fn center(&self) -> (f64, f64) {
        ((self.x0 + self.x1) / 2.0, (self.y0 + self.y1) / 2.0)
    }

    /// Kare cinsinden alan.
    pub fn area(&self) -> f64 {
        self.width() * self.height()
    }
}

/// Hedef sayfa gösterimi (Link annotation).
#[derive(Debug, Clone, PartialEq)]
pub enum Destination {
    /// Belirli bir sayfaya doğrudan git.
    Page { page_number: u32 },
    /// X/Y konumu ve zoom ile git.
    XYZ {
        page: u32,
        left: f64,
        top: f64,
        zoom: Option<f64>,
    },
    /// Sayfayı pencereye sığdır.
    Fit,
    /// Yükseklik sabit, genişlik sığdır.
    FitH { top: f64 },
    /// Genişlik sabit, yükseklik sığdır.
    FitV { left: f64 },
    /// Belirtilen dikdörtgen sığdır.
    FitR { rect: Rect },
    /// Sayfa başlangıcı sığdır.
    FitB,
    /// Sayfa başlangıcı, yükseklik sabit.
    FitBH { top: f64 },
    /// Sayfa başlangıcı, genişlik sabit.
    FitBV { left: f64 },
}

/// Kenar çizgi stili.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderStyle {
    #[default]
    Solid,
    Dashed,
    Beveled,
    Inset,
    Underline,
}

/// Annotation bayrakları (Bölüm 12.5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AnnotationFlags {
    pub invisible: bool,
    pub hidden: bool,
    pub print: bool,
    pub no_zoom: bool,
    pub no_rotate: bool,
    pub no_view: bool,
    pub readonly: bool,
    pub locked: bool,
    pub toggle_no_view: bool,
    pub locked_contents: bool,
}

/// Annotation kimliği (dolaylı nesne numarası).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AnnotationId {
    pub obj_num: u32,
    pub gen: u16,
}

/// Normal appearance stream attached to an annotation.
#[derive(Debug, Clone, PartialEq)]
pub struct AppearanceStream {
    pub data: Vec<u8>,
    pub bbox: Option<[f64; 4]>,
    pub matrix: [f64; 6],
    pub resources: Option<std::collections::BTreeMap<String, crate::object::PdfObject>>,
}

/// Annotation türleri.
#[derive(Debug, Clone, PartialEq)]
pub enum AnnotationType {
    /// Bağlantı (Link): bir hedef sayfaya işaret eder.
    Link {
        rect: Rect,
        dest: Destination,
        border_width: f64,
        border_style: BorderStyle,
    },
    /// Metin açıklaması (Text): fareyle üzerine gelindiğinde görünen not.
    Text {
        rect: Rect,
        contents: String,
        author: Option<String>,
        open: bool,
    },
    /// Kalem izi (Ink): el yazısı çizgileri.
    Ink {
        rect: Rect,
        ink_list: Vec<Vec<[f64; 2]>>,
    },
    /// Serbest metin (FreeText): sayfada doğrudan görünen metin.
    FreeText {
        rect: Rect,
        contents: String,
        font_size: f64,
    },
    /// Açılır pencere (Popup): başka bir annotation'ın açılış penceresi.
    Popup { rect: Rect, parent: AnnotationId },
    /// Form alanı widget'ı (`/Widget`): adı ve alan türüyle birlikte.
    Widget {
        rect: Rect,
        field_name: Option<String>,
        field_type: Option<String>,
    },
}

impl AnnotationType {
    /// Annotation'un sınırlayıcı kutusunu döndürür.
    pub fn rect(&self) -> Rect {
        match self {
            AnnotationType::Link { rect, .. } => *rect,
            AnnotationType::Text { rect, .. } => *rect,
            AnnotationType::Ink { rect, .. } => *rect,
            AnnotationType::FreeText { rect, .. } => *rect,
            AnnotationType::Popup { rect, .. } => *rect,
            AnnotationType::Widget { rect, .. } => *rect,
        }
    }
}

/// Tek bir annotation.
#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub id: AnnotationId,
    pub annotation_type: AnnotationType,
    pub flags: AnnotationFlags,
    pub contents: Option<String>,
    pub creation_date: Option<String>,
    pub modified_date: Option<String>,
    pub border_width: f64,
    pub border_style: BorderStyle,
    pub appearance: Option<AppearanceStream>,
}

impl Annotation {
    pub fn new(id: AnnotationId, annotation_type: AnnotationType) -> Self {
        Self {
            id,
            annotation_type,
            flags: AnnotationFlags::default(),
            contents: None,
            creation_date: None,
            modified_date: None,
            border_width: 1.0,
            border_style: BorderStyle::default(),
            appearance: None,
        }
    }

    /// Annotation'ın sınırlayıcı kutusu.
    pub fn rect(&self) -> Rect {
        self.annotation_type.rect()
    }

    /// Annotation tıklanabilir mi? (Link gibi)
    pub fn is_clickable(&self) -> bool {
        matches!(self.annotation_type, AnnotationType::Link { .. })
    }

    /// Annotation metin içeriği içeriyor mu?
    pub fn has_text(&self) -> bool {
        matches!(
            self.annotation_type,
            AnnotationType::Text { .. } | AnnotationType::FreeText { .. }
        )
    }
}

/// TextRun üzerinden annotation oluşturma yardımcıları (Faz 2 entegrasyonu).
impl Annotation {
    /// Belirli bir metin aralığından Link oluşturur.
    pub fn link_from_text_range(id: AnnotationId, rect: Rect, dest: Destination) -> Self {
        Self::new(
            id,
            AnnotationType::Link {
                rect,
                dest,
                border_width: 0.0,
                border_style: BorderStyle::Underline,
            },
        )
    }

    /// Belirli bir konumdan Text annotation oluşturur.
    pub fn text_at(id: AnnotationId, rect: Rect, contents: String, author: Option<String>) -> Self {
        Self::new(
            id,
            AnnotationType::Text {
                rect,
                contents,
                author,
                open: false,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_contains_and_dimensions() {
        let rect = Rect::new(10.0, 20.0, 110.0, 120.0);
        assert!(rect.contains(50.0, 70.0));
        assert!(!rect.contains(200.0, 70.0));
        assert_eq!(rect.width(), 100.0);
        assert_eq!(rect.height(), 100.0);
        assert_eq!(rect.center(), (60.0, 70.0));
    }

    #[test]
    fn link_annotation_is_clickable() {
        let ann = Annotation::link_from_text_range(
            AnnotationId {
                obj_num: 10,
                gen: 0,
            },
            Rect::new(0.0, 0.0, 100.0, 20.0),
            Destination::Page { page_number: 2 },
        );
        assert!(ann.is_clickable());
        assert_eq!(ann.rect().x0, 0.0);
    }

    #[test]
    fn text_annotation_has_text() {
        let ann = Annotation::text_at(
            AnnotationId {
                obj_num: 11,
                gen: 0,
            },
            Rect::new(0.0, 0.0, 50.0, 50.0),
            "not".into(),
            None,
        );
        assert!(ann.has_text());
        assert!(!ann.is_clickable());
    }

    #[test]
    fn destination_page() {
        let dest = Destination::Page { page_number: 5 };
        match dest {
            Destination::Page { page_number } => assert_eq!(page_number, 5),
            _ => panic!("Page destination expected"),
        }
    }
}
