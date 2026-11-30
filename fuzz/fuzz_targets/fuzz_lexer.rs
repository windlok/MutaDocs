#![no_main]
use libfuzzer_sys::fuzz_target;
use pdf_core::lexer::Lexer;

fuzz_target!(|data: &[u8]| {
    let mut lexer = Lexer::new(data);
    while let Ok(token) = lexer.read_token() {
        if matches!(token, pdf_core::lexer::Token::Eof) {
            break;
        }
    }
});
