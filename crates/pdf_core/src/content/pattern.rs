//! Desen (pattern) kaynakları (ISO 32000-1, 8.7.4).
//!
//! PDF'te iki desen türü vardır:
//!
//! - **Döşeme deseni (Tiling pattern, `/PatternType 1`)** — kendi içerik
//!   akışı vardır; `/BBox`, `/XStep` ve `/YStep` ile tanımlanan hücre
//!   boyunca döşenir.
//! - **Gölgeleme deseni (Shading pattern, `/PatternType 2`)** — bir
//!   `/Shading` sözlüğüne başvurur; dolgu alanı gradyanla boyanır.
//!
//! Bu modül, belgeden çözülmüş bir desen kaynağını tanımlar.

use std::collections::BTreeMap;

use crate::content::matrix::Matrix;
use crate::content::resources::Resources;
use crate::object::PdfObject;

/// Belgeden çözülmüş desen kaynağı.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PatternResource {
    /// Desen türü: 1 = döşeme, 2 = gölgeleme.
    pub pattern_type: u32,

    /// Döşeme deseninin hücre sınırları (`/BBox`).
    pub bbox: [f64; 4],

    /// Döşeme adımı (`/XStep`, `/YStep`).
    pub x_step: f64,
    pub y_step: f64,

    /// Desen uzayından varsayılan kullanıcı uzayına dönüşüm (`/Matrix`).
    pub matrix: Matrix,

    /// Boyama türü (`/PaintType`): 1 = renkli, 2 = renksiz (gri tonlama).
    pub paint_type: u32,

    /// Döşeme deseninin içerik akışı (çözülmüş baytlar).
    pub content: Vec<u8>,

    /// Döşeme deseninin kendi kaynakları.
    pub resources: Resources,

    /// Gölgeleme deseninin gölgeleme sözlüğü.
    pub shading: Option<BTreeMap<String, PdfObject>>,
}

impl PatternResource {
    /// Döşeme deseni mi?
    pub fn is_tiling(&self) -> bool {
        self.pattern_type == 1
    }

    /// Gölgeleme deseni mi?
    pub fn is_shading(&self) -> bool {
        self.pattern_type == 2
    }
}
