//! Etkileşim ve açıklama (annotation) katmanı.
//!
//! Bu katman, kullanıcının belgeyle etkileşime girebilmesi için gereken
//! altyapıyı sağlar:
//!
//! - **Açıklamalar (Annotations):** Link, Text, Ink, FreeText (ISO 32000-1
//!   Bölüm 12.5)
//! - **Metin seçimi:** karakter aralığı tabanlı seçim ve kutular
//! - **Hit test:** sayfa koordinatından metin/annotation eşlemesi
//! - **İmza:** imza alanı ve CMS/PKCS#7 imza doğrulama
//! - **Yapı ağacı:** etiketli PDF okuma ve PDF/UA etiket üretimi desteği
//!
//! Bu katman `TextRun` ve `DisplayItem` verilerinin üzerine kurulu;
//! raster/vektör çıktı `RenderEngine` ile gerçekleştirilir.

pub mod annotation;
pub mod catalog;
pub mod hit_test;
pub mod selection;
pub mod sign;
pub mod signature;
pub mod structure;
pub mod verify;

pub use annotation::{
    Annotation, AnnotationId, AnnotationType, AppearanceStream, Destination, Rect,
};
pub use catalog::{CatalogInfo, FormField, NameTreeEntry, OutlineItem};
pub use hit_test::{hit_annotation, hit_text, selection_text};
pub use selection::{SelectionState, TextSelection};
pub use signature::{SignatureDictionary, SignatureField, SignatureStatus};
pub use structure::{StructureElement, StructureTree};
pub use verify::{
    verify_signature, SignatureVerification, SignatureVerificationError,
    SignatureVerificationResult,
};
