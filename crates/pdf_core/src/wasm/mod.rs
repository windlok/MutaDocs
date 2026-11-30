//! WASM / Platform wrapper modülü.
//!
//! `cfg(all(target_arch = "wasm32", feature = "wasm"))` ile koşullu olarak
//! derlenir. JavaScript tarafına `PdfViewer` nesnesini açar:
//!
//! - `load_pdf(Uint8Array)` — PDF baytlarını yükler
//! - `page_count()` — sayfa sayısı
//! - `set_zoom(f64)` / `zoom_by(f64)` — zoom kontrolü
//! - `pan_by(f64, f64)` — kaydırma
//! - `render_page(u32)` — sayfayı render eder
//! - `select_text_at(u32, f64, f64)` / `extend_selection` / `finish_selection` — metin seçimi
//! - `get_selected_text()` — seçili metin
//! - `add_annotation(u32, f64, f64, f64, f64, String)` — açıklama ekleme

#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
pub mod viewer;

#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
pub use viewer::PdfViewer;
