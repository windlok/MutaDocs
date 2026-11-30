//! Dijital imza **oluşturma** (ISO 32000-1, Bölüm 12.8).
//!
//! [`crate::interaction::verify`] modülü imzaları doğrular; bu modül ters
//! yönde çalışır: imza alanı ve `/Sig` sözlüğü üretir, PDF'in `/ByteRange`
//! dışındaki baytlarının SHA-256 özetini CMS `SignedData` içine koyar ve
//! imzayı `/Contents` alanına yazar.
//!
//! Örnek:
//! ```no_run
//! use pdf_core::interaction::sign::{sign_document, SignatureOptions, SigningMaterial};
//! # fn make_key() -> rsa::pkcs1v15::SigningKey<sha2::Sha256> { unimplemented!() }
//! # fn make_cert() -> Vec<u8> { unimplemented!() }
//! let material = SigningMaterial::rsa(make_key(), make_cert());
//! let options = SignatureOptions::default();
//! let signed_pdf = sign_document(pdf_core::PdfDocumentBuilder::new(), &material, &options)?;
//! # Ok::<(), pdf_core::Error>(())
//! ```

use std::collections::BTreeMap;

use cms::builder::{SignedDataBuilder, SignerInfoBuilder};
use cms::cert::CertificateChoices;
use cms::content_info::ContentInfo;
use cms::signed_data::{EncapsulatedContentInfo, SignerIdentifier};
use const_oid::db::{rfc5911, rfc5912};
use der::{Decode, Encode};
use sha2::{Digest, Sha256};
use x509_cert::spki::AlgorithmIdentifierOwned;

use crate::error::{Error, Result};
use crate::object::PdfObject;
use crate::writer::PdfDocumentBuilder;

/// `/Contents` alanı için ayrılan bayt sayısı. CMS boyutu bu sınırı aşamaz.
pub const SIGNATURE_CAPACITY: usize = 8192;

/// RSA (PKCS#1 v1.5, SHA-256) imzalama anahtarı.
pub type RsaSigningKey = rsa::pkcs1v15::SigningKey<Sha256>;
/// ECDSA (P-256) imzalama anahtarı.
pub type EcdsaSigningKey = p256::ecdsa::SigningKey;

/// İmzalama için özel anahtar ve kendisiyle eşleşen sertifika (DER).
#[derive(Clone)]
pub enum SigningMaterial {
    Rsa {
        key: Box<RsaSigningKey>,
        certificate_der: Vec<u8>,
    },
    Ecdsa {
        key: EcdsaSigningKey,
        certificate_der: Vec<u8>,
    },
}

impl SigningMaterial {
    /// RSA anahtarı ve sertifikası oluşturur.
    pub fn rsa(key: RsaSigningKey, certificate_der: impl Into<Vec<u8>>) -> Self {
        Self::Rsa {
            key: Box::new(key),
            certificate_der: certificate_der.into(),
        }
    }

    /// ECDSA anahtarı ve sertifikası oluşturur.
    pub fn ecdsa(key: EcdsaSigningKey, certificate_der: impl Into<Vec<u8>>) -> Self {
        Self::Ecdsa {
            key,
            certificate_der: certificate_der.into(),
        }
    }
}

/// İmza alanı ve `/Sig` sözlüğü seçenekleri.
#[derive(Debug, Clone)]
pub struct SignatureOptions {
    pub page: u32,
    pub rect: [f64; 4],
    pub field_name: String,
    pub signer_name: Option<String>,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub contact: Option<String>,
    /// Eklenecek CRL (DER) listesi (LTV).
    pub crls: Vec<Vec<u8>>,
    /// Eklenecek OCSP yanıtı (DER) listesi (LTV).
    pub ocsp_responses: Vec<Vec<u8>>,
    /// RFC 3161 zaman damgası token'ı (DER), varsa.
    pub timestamp_token: Option<Vec<u8>>,
}

impl Default for SignatureOptions {
    fn default() -> Self {
        Self {
            page: 0,
            rect: [10.0, 10.0, 180.0, 60.0],
            field_name: "Signature1".into(),
            signer_name: None,
            reason: None,
            location: None,
            contact: None,
            crls: Vec::new(),
            ocsp_responses: Vec::new(),
            timestamp_token: None,
        }
    }
}

/// Belgeyi imzalar ve PDF baytlarını döndürür.
pub fn sign_document(
    mut builder: PdfDocumentBuilder,
    material: &SigningMaterial,
    options: &SignatureOptions,
) -> Result<Vec<u8>> {
    let placeholder = "0".repeat(SIGNATURE_CAPACITY);
    let mut sig = BTreeMap::from([
        ("Type".into(), PdfObject::Name("Sig".into())),
        ("Filter".into(), PdfObject::Name("Adobe.PPKLite".into())),
        (
            "SubFilter".into(),
            PdfObject::Name("adbe.pkcs7.detached".into()),
        ),
        (
            "Contents".into(),
            PdfObject::String(placeholder.as_bytes().to_vec()),
        ),
        (
            "ByteRange".into(),
            PdfObject::Array(vec![
                PdfObject::Integer(0),
                PdfObject::Integer(0),
                PdfObject::Integer(0),
                PdfObject::Integer(0),
            ]),
        ),
    ]);
    if let Some(name) = &options.signer_name {
        sig.insert("Name".into(), PdfObject::String(name.as_bytes().to_vec()));
    }
    if let Some(reason) = &options.reason {
        sig.insert(
            "Reason".into(),
            PdfObject::String(reason.as_bytes().to_vec()),
        );
    }
    if let Some(location) = &options.location {
        sig.insert(
            "Location".into(),
            PdfObject::String(location.as_bytes().to_vec()),
        );
    }
    if let Some(contact) = &options.contact {
        sig.insert(
            "ContactInfo".into(),
            PdfObject::String(contact.as_bytes().to_vec()),
        );
    }

    let signature_object = builder.add_object(PdfObject::Dictionary(sig))?;
    builder.add_signature_field(
        options.page,
        options.rect,
        &options.field_name,
        signature_object,
    )?;
    let mut bytes = builder.finish()?;

    // ByteRange yer tutucusunu sabit genişlikte sayılarla değiştirir; böylece
    // /Contents konumu kaymaz.
    let byte_range_pattern = b"/ByteRange [0 0 0 0]";
    let empty_ranges = format!("/ByteRange [{:010} {:010} {:010} {:010}]", 0, 0, 0, 0);
    let position = find_subslice(&bytes, byte_range_pattern)
        .ok_or_else(|| Error::Other("/ByteRange yer tutucusu bulunamadı".into()))?;
    bytes.splice(
        position..position + byte_range_pattern.len(),
        empty_ranges.bytes(),
    );

    // ByteRange genişlediği için xref ofsetlerini imza hesabından önce düzelt.
    let delta = (empty_ranges.len() - byte_range_pattern.len()) as i64;
    shift_xref_offsets(&mut bytes, position, delta)?;

    let content_pattern = format!("({placeholder})");
    let content_position = find_subslice(&bytes, content_pattern.as_bytes())
        .ok_or_else(|| Error::Other("/Contents yer tutucusu bulunamadı".into()))?;
    let contents_start = content_position + 1;
    let contents_end = contents_start + placeholder.len();

    let byte_range = format!(
        "/ByteRange [{:010} {:010} {:010} {:010}]",
        0,
        contents_start,
        contents_end,
        bytes.len() - contents_end
    );
    debug_assert_eq!(byte_range.len(), empty_ranges.len());
    let range_position = find_subslice(&bytes, empty_ranges.as_bytes())
        .ok_or_else(|| Error::Other("ByteRange değiştirilemedi".into()))?;
    bytes.splice(
        range_position..range_position + empty_ranges.len(),
        byte_range.bytes(),
    );

    let mut digest = Sha256::new();
    digest.update(&bytes[..contents_start]);
    digest.update(&bytes[contents_end..]);
    let digest = digest.finalize();
    let cms = build_cms(material, &digest, options)?;
    if cms.len() > SIGNATURE_CAPACITY {
        return Err(Error::Other(format!(
            "CMS imzası {} bayt, ayrılan alan {SIGNATURE_CAPACITY} bayt",
            cms.len()
        )));
    }

    // `/Contents` bir PDF dizesidir: CMS baytları ham olarak yazılır, yalnızca
    // parantez ve ters eğik çizgi kaçırılır; kalan alan sıfır baytıyla doldurulur.
    let mut contents = Vec::with_capacity(placeholder.len());
    for byte in &cms {
        match *byte {
            b'(' | b')' | b'\\' => {
                contents.push(b'\\');
                contents.push(*byte);
            }
            other => contents.push(other),
        }
    }
    if contents.len() > placeholder.len() {
        return Err(Error::Other(
            "kaçırılmış CMS imzası ayrılan alanı aşıyor".into(),
        ));
    }
    contents.resize(placeholder.len(), 0);
    let content_position = find_subslice(&bytes, content_pattern.as_bytes())
        .ok_or_else(|| Error::Other("/Contents yeniden bulunamadı".into()))?;
    bytes.splice(
        content_position + 1..content_position + 1 + placeholder.len(),
        contents,
    );

    Ok(bytes)
}

/// `position` konumundan sonraki nesnelerin xref ofsetlerini `delta` kadar kaydırır.
fn shift_xref_offsets(bytes: &mut [u8], position: usize, delta: i64) -> Result<()> {
    let xref_position = find_subslice(bytes, b"xref\n")
        .ok_or_else(|| Error::Other("xref tablosu bulunamadı".into()))?;
    let mut cursor = xref_position + 5;
    let header_end = bytes[cursor..]
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or_else(|| Error::Other("xref başlığı bozuk".into()))?
        + cursor;
    let header = std::str::from_utf8(&bytes[cursor..header_end])
        .map_err(|_| Error::Other("xref başlığı UTF-8 değil".into()))?;
    let count: usize = header
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| Error::Other("xref sayısı okunamadı".into()))?;
    cursor = header_end + 1;
    for index in 0..count {
        let line_end = bytes[cursor..]
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or_else(|| Error::Other("xref girdisi bozuk".into()))?
            + cursor;
        if index > 0 && line_end >= cursor + 10 {
            let offset: i64 = std::str::from_utf8(&bytes[cursor..cursor + 10])
                .ok()
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| Error::Other("xref ofseti okunamadı".into()))?;
            if offset as usize >= position {
                let shifted = offset + delta;
                if !(0..=9_999_999_999).contains(&shifted) {
                    return Err(Error::Other("xref ofseti taştı".into()));
                }
                bytes[cursor..cursor + 10].copy_from_slice(format!("{shifted:010}").as_bytes());
            }
        }
        cursor = line_end + 1;
    }

    let startxref = find_subslice(bytes, b"startxref\n")
        .ok_or_else(|| Error::Other("startxref bulunamadı".into()))?
        + 10;
    let line_end = bytes[startxref..]
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or_else(|| Error::Other("startxref değeri bozuk".into()))?
        + startxref;
    let old: i64 = std::str::from_utf8(&bytes[startxref..line_end])
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .ok_or_else(|| Error::Other("startxref okunamadı".into()))?;
    let width = line_end - startxref;
    let new = format!("{}", old + delta);
    if new.len() > width {
        return Err(Error::Other("startxref alanı yetersiz".into()));
    }
    let mut padded = new.into_bytes();
    padded.resize(width, b' ');
    bytes[startxref..line_end].copy_from_slice(&padded);
    Ok(())
}

/// CMS `SignedData` yapısını üretir (detached, harici özet).
fn build_cms(
    material: &SigningMaterial,
    digest: &[u8],
    options: &SignatureOptions,
) -> Result<Vec<u8>> {
    let content_info: ContentInfo = match material {
        SigningMaterial::Rsa {
            key,
            certificate_der,
        } => {
            let certificate = x509_cert::Certificate::from_der(certificate_der)
                .map_err(|e| Error::Other(format!("sertifika okunamadı: {e}")))?;
            let sid = IssuerAndSerialNumber::from_certificate(&certificate)?;
            let eci = EncapsulatedContentInfo {
                econtent_type: rfc5911::ID_DATA,
                econtent: None,
            };
            let algorithm = sha256_identifier();
            let mut signer = SignerInfoBuilder::new(
                key.as_ref(),
                SignerIdentifier::IssuerAndSerialNumber(sid),
                algorithm.clone(),
                &eci,
                Some(digest),
            )
            .map_err(|e| Error::Other(format!("CMS imzalayıcı: {e}")))?;
            if let Some(token) = &options.timestamp_token {
                let value = der::Decode::from_der(token)
                    .map_err(|e| Error::Other(format!("zaman damgası: {e}")))?;
                let attribute = x509_cert::attr::Attribute {
                    oid: const_oid::ObjectIdentifier::new("1.2.840.113549.1.9.16.2.14").unwrap(),
                    values: der::asn1::SetOfVec::try_from(vec![value])
                        .map_err(|e| Error::Other(format!("zaman damgası: {e}")))?,
                };
                signer
                    .add_unsigned_attribute(attribute)
                    .map_err(|e| Error::Other(format!("zaman damgası: {e}")))?;
            }
            let mut signed_data = SignedDataBuilder::new(&eci);
            signed_data
                .add_digest_algorithm(algorithm)
                .map_err(|e| Error::Other(format!("CMS özet algoritması: {e}")))?;
            signed_data
                .add_certificate(CertificateChoices::Certificate(certificate))
                .map_err(|e| Error::Other(format!("CMS sertifika: {e}")))?;
            for crl in &options.crls {
                let list = x509_cert::crl::CertificateList::from_der(crl)
                    .map_err(|e| Error::Other(format!("CRL: {e}")))?;
                signed_data
                    .add_crl(cms::revocation::RevocationInfoChoice::Crl(list))
                    .map_err(|e| Error::Other(format!("CRL: {e}")))?;
            }
            for ocsp in &options.ocsp_responses {
                let value =
                    der::Decode::from_der(ocsp).map_err(|e| Error::Other(format!("OCSP: {e}")))?;
                let format = cms::revocation::OtherRevocationInfoFormat {
                    other_format: AlgorithmIdentifierOwned {
                        oid: const_oid::ObjectIdentifier::new("1.3.6.1.5.5.7.48.1.1").unwrap(),
                        parameters: None,
                    },
                    other: value,
                };
                signed_data
                    .add_crl(cms::revocation::RevocationInfoChoice::Other(format))
                    .map_err(|e| Error::Other(format!("OCSP: {e}")))?;
            }
            signed_data
                .add_signer_info(signer)
                .map_err(|e| Error::Other(format!("CMS SignerInfo: {e}")))?;
            signed_data
                .build()
                .map_err(|e| Error::Other(format!("CMS SignedData: {e}")))?
        }
        SigningMaterial::Ecdsa {
            key,
            certificate_der,
        } => {
            let certificate = x509_cert::Certificate::from_der(certificate_der)
                .map_err(|e| Error::Other(format!("sertifika okunamadı: {e}")))?;
            let sid = IssuerAndSerialNumber::from_certificate(&certificate)?;
            let eci = EncapsulatedContentInfo {
                econtent_type: rfc5911::ID_DATA,
                econtent: None,
            };
            let algorithm = sha256_identifier();
            let signer = SignerInfoBuilder::new(
                key,
                SignerIdentifier::IssuerAndSerialNumber(sid),
                algorithm.clone(),
                &eci,
                Some(digest),
            )
            .map_err(|e| Error::Other(format!("CMS imzalayıcı: {e}")))?;
            let mut signed_data = SignedDataBuilder::new(&eci);
            signed_data
                .add_digest_algorithm(algorithm)
                .map_err(|e| Error::Other(format!("CMS özet algoritması: {e}")))?;
            signed_data
                .add_certificate(CertificateChoices::Certificate(certificate))
                .map_err(|e| Error::Other(format!("CMS sertifika: {e}")))?;
            signed_data
                .add_signer_info::<EcdsaSigningKey, p256::ecdsa::DerSignature>(signer)
                .map_err(|e| Error::Other(format!("CMS SignerInfo: {e}")))?;
            signed_data
                .build()
                .map_err(|e| Error::Other(format!("CMS SignedData: {e}")))?
        }
    };
    content_info
        .to_der()
        .map_err(|e| Error::Other(format!("CMS kodlanamadı: {e}")))
}

/// Sertifikadan CMS `IssuerAndSerialNumber` üretir.
trait IssuerAndSerialNumberExt {
    fn from_certificate(
        certificate: &x509_cert::Certificate,
    ) -> Result<cms::cert::IssuerAndSerialNumber>;
}

impl IssuerAndSerialNumberExt for cms::cert::IssuerAndSerialNumber {
    fn from_certificate(
        certificate: &x509_cert::Certificate,
    ) -> Result<cms::cert::IssuerAndSerialNumber> {
        Ok(cms::cert::IssuerAndSerialNumber {
            issuer: certificate.tbs_certificate.issuer.clone(),
            serial_number: certificate.tbs_certificate.serial_number.clone(),
        })
    }
}

// Kısa kullanım için yerel takma ad.
type IssuerAndSerialNumber = cms::cert::IssuerAndSerialNumber;

fn sha256_identifier() -> AlgorithmIdentifierOwned {
    AlgorithmIdentifierOwned {
        oid: rfc5912::ID_SHA_256,
        parameters: None,
    }
}

/// İmzalı bir PDF'deki imza değerini (signature value) çıkarır.
///
/// PAdES-T zaman damgası token'ı bu değer üzerinden alınmalıdır:
/// `openssl ts -query -data <signature_value.bin> -sha256 -cert -out request.tsq`
pub fn extract_signature_value(pdf_bytes: &[u8]) -> Result<Vec<u8>> {
    let mut document = crate::Document::load(pdf_bytes.to_vec())?;
    let fields = document.signature_fields()?;
    let (_, signature) = fields
        .into_iter()
        .find_map(|(number, sig)| sig.map(|sig| (number, sig)))
        .ok_or_else(|| Error::Other("imza alanı bulunamadı".into()))?;
    let mut contents = signature.contents.as_slice();
    while contents.last() == Some(&0) {
        contents = &contents[..contents.len() - 1];
    }
    let content_info = cms::content_info::ContentInfo::from_der(contents)
        .map_err(|e| Error::Other(format!("CMS ayrıştırılamadı: {e}")))?;
    let signed_data = content_info
        .content
        .decode_as::<cms::signed_data::SignedData>()
        .map_err(|e| Error::Other(format!("SignedData ayrıştırılamadı: {e}")))?;
    let signer = signed_data
        .signer_infos
        .0
        .iter()
        .next()
        .ok_or_else(|| Error::Other("SignerInfo yok".into()))?;
    Ok(signer.signature.as_bytes().to_vec())
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use x509_cert::builder::{Builder as _, CertificateBuilder, Profile};
    use x509_cert::name::Name;
    use x509_cert::serial_number::SerialNumber;
    use x509_cert::spki::SubjectPublicKeyInfoOwned;
    use x509_cert::time::Validity;

    fn rsa_material() -> SigningMaterial {
        use rsa::signature::Keypair as _;
        use std::str::FromStr;
        use std::time::Duration;

        let private_key = rsa::RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
        let key: RsaSigningKey = rsa::pkcs1v15::SigningKey::new(private_key);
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
        SigningMaterial::rsa(key, certificate.to_der().unwrap())
    }

    #[test]
    fn finds_subslice() {
        assert_eq!(find_subslice(b"abcabc", b"bc"), Some(1));
        assert_eq!(find_subslice(b"abc", b"xyz"), None);
        assert_eq!(find_subslice(b"abc", b""), None);
    }

    fn ecdsa_material() -> SigningMaterial {
        use std::str::FromStr;
        use std::time::Duration;

        let secret = p256::SecretKey::random(&mut rand::thread_rng());
        let key = EcdsaSigningKey::from(secret);
        let public_key = SubjectPublicKeyInfoOwned::from_key(*key.verifying_key()).unwrap();
        let subject = Name::from_str("CN=pdf_core ECDSA test").unwrap();
        let certificate = CertificateBuilder::new(
            Profile::Root,
            SerialNumber::from(2u32),
            Validity::from_now(Duration::from_secs(3600)).unwrap(),
            subject,
            public_key,
            &key,
        )
        .unwrap()
        .build::<p256::ecdsa::DerSignature>()
        .unwrap();
        SigningMaterial::ecdsa(key, certificate.to_der().unwrap())
    }

    #[test]
    fn creates_verifiable_ecdsa_signature() {
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page([0.0, 0.0, 200.0, 200.0], None, Some(b"q Q".to_vec()))
            .unwrap();
        let options = SignatureOptions {
            page,
            ..SignatureOptions::default()
        };
        let bytes = sign_document(builder, &ecdsa_material(), &options).unwrap();
        let mut document = crate::Document::load(bytes.clone()).unwrap();
        let fields = document.signature_fields().unwrap();
        let signature = fields[0].1.as_ref().unwrap();
        assert!(signature.verify(&bytes).unwrap().valid);
    }

    #[test]
    fn extracts_signature_value_from_signed_pdf() {
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page(
                [0.0, 0.0, 200.0, 200.0],
                None,
                Some(b"BT (Test) Tj ET".to_vec()),
            )
            .unwrap();
        let options = SignatureOptions {
            page,
            ..SignatureOptions::default()
        };
        let bytes = sign_document(builder, &rsa_material(), &options).unwrap();
        let value = extract_signature_value(&bytes).unwrap();
        assert!(!value.is_empty());
    }

    #[test]
    fn creates_verifiable_rsa_signature() {
        let mut builder = PdfDocumentBuilder::new();
        let page = builder
            .add_page(
                [0.0, 0.0, 200.0, 200.0],
                None,
                Some(b"BT (Merhaba) Tj ET".to_vec()),
            )
            .unwrap();
        let options = SignatureOptions {
            page,
            signer_name: Some("Test".into()),
            reason: Some("Onay".into()),
            ..SignatureOptions::default()
        };
        let bytes = sign_document(builder, &rsa_material(), &options).unwrap();

        let mut document = crate::Document::load(bytes.clone()).unwrap();
        let fields = document.signature_fields().unwrap();
        assert_eq!(fields.len(), 1);
        let signature = fields[0].1.as_ref().expect("imza sözlüğü yazılmalı");
        assert_eq!(signature.sub_filter.as_deref(), Some("adbe.pkcs7.detached"));
        assert!(signature.has_valid_byte_range());
        assert!(!signature.contents.is_empty());
        assert!(signature.verify(&bytes).unwrap().valid);
    }
}
