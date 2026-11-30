#![no_main]
use libfuzzer_sys::fuzz_target;
use pdf_core::parser::Parser;

fuzz_target!(|data: &[u8]| {
    let mut parser = Parser::new(data);
    let _ = parser.parse_object();
});
