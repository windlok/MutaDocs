//! PDF Stream Filter modülü (ISO 32000-1, Bölüm 7.4.2).
//!
//! PDF akışlarının sıkıştırma kodlarını çözer. Bu modül, `FlateDecode`,
//! `ASCIIHexDecode`, `ASCII85Decode`, `RunLengthDecode` gibi yaygın filtreleri
//! tam olarak destekler; `DCTDecode`, `JPXDecode`, `CCITTFaxDecode`,
//! `LZWDecode` ve `JBIG2Decode` filtrelerinin tamamı desteklenir.
//!
//! `JPXDecode` (JPEG 2000) çözümü C tabanlı OpenJPEG kütüphanesine dayanır ve
//! bu nedenle yalnızca native hedeflerde etkindir; wasm32 derlemesinde bu
//! filtre açık bir hata mesajıyla desteklenmez.
//!
//! `JBIG2Decode` çözümü saf Rust bir kod çözücü kullanır ve hem native hem de
//! wasm32 hedeflerinde çalışır. Paylaşılan global segmentler görüntü
//! sözlüğündeki `/JBIG2Globals` akışından alınır.

pub mod ccitt;
pub mod decode;

pub use decode::{DecodeParams, Filter};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_module_loads() {
        let f = Filter::FlateDecode;
        assert_eq!(f, Filter::FlateDecode);
    }
}
