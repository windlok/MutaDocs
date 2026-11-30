use der::Encode as _;
use pdf_core::interaction::sign::{sign_document, SignatureOptions, SigningMaterial};
use pdf_core::writer::PdfDocumentBuilder;
use rsa::pkcs1v15::SigningKey;
use rsa::signature::Keypair as _;
use rsa::RsaPrivateKey;
use sha2::Sha256;
use std::str::FromStr;
use std::time::Duration;
use x509_cert::builder::{Builder as _, CertificateBuilder, Profile};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::SubjectPublicKeyInfoOwned;
use x509_cert::time::Validity;

fn main() {
    let private_key = RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
    let key: SigningKey<Sha256> = SigningKey::new(private_key);
    let public_key = SubjectPublicKeyInfoOwned::from_key(key.verifying_key()).unwrap();
    let subject = Name::from_str("CN=pdf_core test").unwrap();
    let certificate = CertificateBuilder::new(
        Profile::Root,
        SerialNumber::from(1u32),
        Validity::from_now(Duration::from_secs(3600)).unwrap(),
        subject,
        public_key,
        &key,
    )
    .unwrap()
    .build::<rsa::pkcs1v15::Signature>()
    .unwrap();
    let material = SigningMaterial::rsa(key, certificate.to_der().unwrap());

    let mut builder = PdfDocumentBuilder::new();
    let page = builder
        .add_page(
            [0.0, 0.0, 200.0, 200.0],
            None,
            Some(b"BT (Test) Tj ET".to_vec()),
        )
        .unwrap();
    let token = std::fs::read(r"C:\Users\tasta\AppData\Local\Temp\opencode\response.tsr").unwrap();
    let options = SignatureOptions {
        page,
        signer_name: Some("Test".into()),
        timestamp_token: Some(token),
        ..SignatureOptions::default()
    };
    let bytes = sign_document(builder, &material, &options).unwrap();
    std::fs::write(
        r"C:\Users\tasta\AppData\Local\Temp\opencode\signed-ltv.pdf",
        bytes,
    )
    .unwrap();
    println!("signed-ltv.pdf yazildi");
}
