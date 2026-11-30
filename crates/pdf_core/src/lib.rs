#![forbid(unsafe_code)]

//! # pdf_core
//!
//! Bağımsız, sıfırdan inşa edilen PDF motorunun çekirdek katmanı.
//!
//! Bu crate, herhangi bir harici PDF kütüphanesine (PDFium, MuPDF, PDFium
//! bindings, vb.) bağımlı değildir. ISO 32000-1 (PDF 1.7) standardında
//! tanımlanan dosya biçimini doğrudan ikili seviyede ayrıştırır.
//!
//! ## Modül haritası
//!
//! ```text
//! document / xref / parser / lexer / object   — PDF dosya ayrıştırma
//! filters                                     — stream filtreleri (Flate, DCT, JPX, JBIG2, …)
//! content                                     — içerik akışı → display list
//! font                                        — yazı tipi motoru (FontEngine)
//! render                                      — display list → RenderTarget (test / WebGL)
//! interaction                                 — annotation, seçim, imza modeli
//! viewer / wasm                               — birleşik görüntüleyici ve JS bağlayıcı
//! writer                                      — PDF üretimi ve artımsal güncelleme
//! pdfa                                        — PDF/A üretimi ve doğrulama
//! encrypt                                     — Standart güvenlik (RC4 / AES-128 / AES-256)
//! ```
//!
//! ## Desteklenen özellikler
//!
//! | Alan | Durum |
//! |------|-------|
//! | Dosya yapısı: xref tablosu, xref stream, object stream, artımsal güncelleme | ✅ |
//! | Şifreleme (okuma): R2–R6 (RC4, AES-128, AES-256) | ✅ |
//! | Şifreleme (yazma): R2–R6 | ✅ |
//! | Filtreler: Flate, LZW, ASCIIHex, ASCII85, RunLength, DCT, JPX, CCITT, JBIG2 | ✅ |
//! | CryptDecode (belge katmanında `/Encrypt` + `/CF` ile) | ✅ |
//! | Fontlar: Type 1, TrueType, Type 0/CID, CFF/Type 2, Type 3 | ✅ |
//! | İçerik: yol/dolgu/anahat, metin, görüntü, form XObject, satır içi görüntü, kırpma | ✅ |
//! | Renk uzayları: cihaz, ICCBased, Indexed, Separation, DeviceN (tint fonksiyonu) | ✅ |
//! | Kalibrasyon uzayları (CalGray/CalRGB/Lab) → CIE XYZ → sRGB | ✅ |
//! | Gölgeleme: tip 1/2/3, tip 4/5 (Gouraud), tip 6/7 (patch mesh) + fonksiyon 0/2/3/4 | ✅ |
//! | Desenler: döşeme (tiling) ve gölgeleme desenleri | ✅ |
//! | İsteğe bağlı içerik (OCG) görünürlüğü, OCMD üyelik kuralları | ✅ |
//! | Etiketli PDF: yapı ağacı okuma, `MCID` eşlemesi, `/RoleMap`, etiket üretimi | ✅ |
//! | PDF/UA (erişilebilirlik): yapı ağacı okuma + etiket/ParentTree üretimi | ✅ |
//! | Dijital imza: CMS/PKCS#7 doğrulama + RSA/ECDSA imza oluşturma | ✅ |
//! | PDF/A-1b/2b/3b üretimi ve temel uyum doğrulaması | ✅ |
//!
//! ## Başlangıç örneği
//!
//! ```no_run
//! use pdf_core::Document;
//!
//! # fn main() -> pdf_core::Result<()> {
//! let data = std::fs::read("kitap.pdf")?;
//! let mut doc = Document::load(data)?;
//! let catalog = doc.catalog()?;
//! println!("Catalog: {:?}", catalog.get("Type"));
//! # Ok(())
//! # }
//! ```

pub mod cache;
pub mod content;
pub mod document;
pub mod encrypt;
pub mod error;
pub mod filters;
pub mod font;
pub mod interaction;
pub mod lexer;
pub mod object;
pub mod parser;
pub mod pdfa;
pub mod render;
pub mod viewer;
#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
pub mod wasm;
pub mod writer;
pub mod xref;

pub use document::Document;
pub use error::{Error, Result};
pub use object::{PdfObject, PdfStream};
pub use writer::{PdfDocumentBuilder, PdfWriter};
pub use xref::{XRefEntry, XRefTable};
