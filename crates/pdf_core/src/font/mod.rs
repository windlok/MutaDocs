//! Yazı tipi motoru modülü.
//!
//! PDF'de kullanılan fontları ayrıştırır, genişlik ve Unicode eşlemelerini
//! çıkarır ve içerik akışı yorumlayıcısına `FontProvider` üzerinden sunar.
//!
//! ```text
//! font::engine    FontEngine (FontProvider uygulaması)
//! font::font_dict Font sözlüğü ayrıştırma
//! font::truetype  TrueType (sfnt) ayrıştırma
//! font::type1     Type 1 font programı
//! font::type3     Type 3 font (glifler içerik akışı olarak)
//! font::type0     Type 0 / CID kompozit font
//! font::cmap      ToUnicode CMAP
//! font::cff       CFF / Type 2 charstring motoru
//! ```

pub mod cff;
pub mod cmap;
pub mod engine;
pub mod font_dict;
pub mod truetype;
pub mod type0;
pub mod type1;
pub mod type3;

pub use cff::CffFont;
pub use cmap::{CMap, CMapEntry};
pub use engine::{FontData, FontEngine};
pub use font_dict::{CIDToGIDMap, Encoding, FontDescriptor, FontDict, FontSubtype};
pub use truetype::TrueTypeFont;
pub use type0::Type0Font;
pub use type1::Type1Font;
pub use type3::Type3Font;
