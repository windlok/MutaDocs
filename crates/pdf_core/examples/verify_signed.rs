use pdf_core::Document;

fn main() {
    let bytes =
        std::fs::read(r"C:\Users\tasta\AppData\Local\Temp\opencode\signed-ltv.pdf").unwrap();
    let mut document = Document::load(bytes.clone()).unwrap();
    let fields = document.signature_fields().unwrap();
    for (_, sig) in fields {
        if let Some(sig) = sig {
            let result = sig.verify(&bytes).unwrap();
            println!("valid={}", result.valid);
            println!("signer={:?}", result.signer);
            println!("signing_time={:?}", result.signing_time);
        }
    }
}
