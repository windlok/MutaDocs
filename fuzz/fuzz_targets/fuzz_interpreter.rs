#![no_main]
use libfuzzer_sys::fuzz_target;
use pdf_core::content::ContentInterpreter;
use pdf_core::content::Resources;

fuzz_target!(|data: &[u8]| {
    let mut interpreter = ContentInterpreter::new(Resources::default());
    let _ = interpreter.interpret(data);
});
