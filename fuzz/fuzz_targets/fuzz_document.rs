#![no_main]
use libfuzzer_sys::fuzz_target;
use pdf_core::Document;

fuzz_target!(|data: &[u8]| {
    // Sınırı aşan girdiler Document::load içinde reddedilir; yine de
    // panik/UB olmamalı.
    if let Ok(mut doc) = Document::load(data.to_vec()) {
        let _ = doc.pages();
        let _ = doc.catalog_info();
        let _ = doc.structure_tree();
    }
});
