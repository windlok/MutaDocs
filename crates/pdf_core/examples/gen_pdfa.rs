use pdf_core::pdfa::{self, PdfAOptions};
use pdf_core::writer::PdfDocumentBuilder;
use tintbox::profile::serialize::save_to_mem;
use tintbox::profile::virtuals::build_srgb_profile;

fn main() {
    let profile = save_to_mem(&build_srgb_profile()).unwrap();
    let mut builder = PdfDocumentBuilder::new();
    builder
        .add_page([0.0, 0.0, 200.0, 200.0], None, Some(b"q Q".to_vec()))
        .unwrap();
    let options = PdfAOptions {
        title: "Test".into(),
        language: "tr".into(),
        output_profile: profile,
        ..PdfAOptions::default()
    };
    pdfa::configure(&mut builder, &options);
    let bytes = builder.finish().unwrap();
    std::fs::write(
        r"C:\Users\tasta\AppData\Local\Temp\opencode\test-a2b.pdf",
        bytes,
    )
    .unwrap();
    println!("written");
}
