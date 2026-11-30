//! Dijital imza doğrulama (ISO 32000-1, Bölüm 12.8).
//!
//! Bu modül, `/Sig` sözlüğündeki CMS/PKCS#7 imzasının kriptografik
//! doğrulamasını yapar:
//!
//! 1. `/ByteRange` ile belirtilen aralıklar belgenin imzalanmış kısımlarını
//!    oluşturur (imza baytlarının kendisi aralığa dahil değildir).
//! 2. CMS `SignedData` yapısı ayrıştırılır; imzalayanın özeti, imza
//!    algoritması ve sertifikası bulunur.
//! 3. İmzalanan özniteliklerdeki `messageDigest` değeri, belgenin özetiyle
//!    karşılaştırılır.
//! 4. İmza, sertifikadaki genel anahtarla doğrulanır (RSA PKCS#1 v1.5 veya
//!    ECDSA).
//!
//! Desteklenen özet algoritmaları: SHA-1, SHA-224, SHA-256, SHA-384, SHA-512.
//! Desteklenen imza algoritmaları: `rsaEncryption` ile PKCS#1 v1.5 imzaları
//! ve `ecdsa-with-SHA*` imzaları.
//!
//! Sertifika **zinciri** doğrulaması (güven kökü, geçerlilik süresi, iptal
//! listeleri) bu modülün kapsamı dışındadır; doğrulanan şey yalnızca
//! belgenin bütünlüğü ve imzanın içerikle tutarlılığıdır.
//!
//! Kullanım:
//! ```rust,ignore
//! let document = pdf_core::Document::load(bytes)?;
//! for (field, result) in document.verify_signatures()? {
//!     println!("alan {field}: {}", if result.is_valid() { "geçerli" } else { "geçersiz" });
//! }
//! ```

use crate::interaction::signature::SignatureDictionary;
use cms::content_info::ContentInfo;
use cms::signed_data::SignerIdentifier;
use der::{Decode, Encode};
use sha1::Sha1;
use sha2::{Digest, Sha224, Sha256, Sha384, Sha512};

/// CMS öznitelik OID'leri.
const OID_MESSAGE_DIGEST: &str = "1.2.840.113549.1.9.4";
const OID_SIGNING_TIME: &str = "1.2.840.113549.1.9.5";

/// Özet algoritmaları.
const OID_SHA1: &str = "1.3.14.3.2.26";
const OID_SHA224: &str = "2.16.840.1.101.3.4.2.4";
const OID_SHA256: &str = "2.16.840.1.101.3.4.2.1";
const OID_SHA384: &str = "2.16.840.1.101.3.4.2.2";
const OID_SHA512: &str = "2.16.840.1.101.3.4.2.3";

/// RSA imza algoritmaları.
const OID_RSA_ENC: &str = "1.2.840.113549.1.1.1";
const OID_RSA_SHA1: &str = "1.2.840.113549.1.1.5";
const OID_RSA_SHA224: &str = "1.2.840.113549.1.1.14";
const OID_RSA_SHA256: &str = "1.2.840.113549.1.1.11";
const OID_RSA_SHA384: &str = "1.2.840.113549.1.1.12";
const OID_RSA_SHA512: &str = "1.2.840.113549.1.1.13";

/// ECDSA imza algoritmaları.
const OID_ECDSA_SHA1: &str = "1.2.840.10045.4.1";
const OID_ECDSA_SHA224: &str = "1.2.840.10045.4.3.1";
const OID_ECDSA_SHA256: &str = "1.2.840.10045.4.3.2";
const OID_ECDSA_SHA384: &str = "1.2.840.10045.4.3.3";
const OID_ECDSA_SHA512: &str = "1.2.840.10045.4.3.4";

/// İmza doğrulama hataları.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SignatureVerificationError {
    /// `/ByteRange` eksik veya geçersiz.
    #[error("ByteRange geçersiz")]
    InvalidByteRange,
    /// `/Contents` boş.
    #[error("imza baytları boş")]
    MissingContents,
    /// CMS yapısı ayrıştırılamadı.
    #[error("CMS ayrıştırılamadı: {0}")]
    CmsParse(String),
    /// CMS içinde `SignedData` yok.
    #[error("CMS SignedData içermiyor")]
    NotSignedData,
    /// `SignerInfo` bulunamadı.
    #[error("CMS içinde SignerInfo yok")]
    NoSignerInfo,
    /// `messageDigest` özniteliği yok.
    #[error("imzalanan özniteliklerde messageDigest yok")]
    MissingMessageDigest,
    /// Belge özeti imzayla uyuşmuyor.
    #[error("belge özeti imzayla uyuşmuyor")]
    DigestMismatch,
    /// İmzalayan sertifikaya ulaşılamadı.
    #[error("imzalayan sertifika bulunamadı")]
    CertificateNotFound,
    /// Desteklenmeyen özet algoritması.
    #[error("desteklenmeyen özet algoritması: {0}")]
    UnsupportedDigest(String),
    /// Desteklenmeyen imza algoritması.
    #[error("desteklenmeyen imza algoritması: {0}")]
    UnsupportedSignatureAlgorithm(String),
    /// İmza matematiksel olarak doğrulanamadı.
    #[error("imza doğrulaması başarısız")]
    SignatureInvalid,
    /// Sertifika çözümlenemedi.
    #[error("sertifika çözümlenemedi: {0}")]
    CertificateParse(String),
    /// Belge baytları `/ByteRange` ile tutarsız.
    #[error("belge baytları ByteRange ile tutarsız")]
    RangeOutOfBounds,
}

/// Başarılı bir doğrulamanın ayrıntıları.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignatureVerification {
    /// İmza geçerli mi?
    pub valid: bool,
    /// İmzalayanın adı (sertifika öznesinden).
    pub signer: Option<String>,
    /// İmza tarihi (`signingTime` özniteliğinden).
    pub signing_time: Option<String>,
    /// Kullanılan özet algoritması.
    pub digest_algorithm: Option<String>,
    /// Kullanılan imza algoritması.
    pub signature_algorithm: Option<String>,
    /// Sertifikanın öznesi.
    pub certificate_subject: Option<String>,
    /// Sertifikanın vereni.
    pub certificate_issuer: Option<String>,
}

/// Bir imza alanının doğrulama sonucu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureVerificationResult {
    /// İmza doğrulandı.
    Valid(SignatureVerification),
    /// Doğrulama sırasında hata oluştu.
    Error(SignatureVerificationError),
}

impl SignatureVerificationResult {
    /// İmza geçerli mi?
    pub fn is_valid(&self) -> bool {
        matches!(self, SignatureVerificationResult::Valid(result) if result.valid)
    }

    /// Doğrulama hatası (varsa).
    pub fn error(&self) -> Option<&SignatureVerificationError> {
        match self {
            SignatureVerificationResult::Error(error) => Some(error),
            SignatureVerificationResult::Valid(_) => None,
        }
    }
}

impl SignatureDictionary {
    /// Belgenin bütünlüğünü ve imzanın tutarlılığını doğrular.
    ///
    /// `document`, imzalanan PDF dosyasının **ham** baytlarıdır.
    pub fn verify(
        &self,
        document: &[u8],
    ) -> Result<SignatureVerification, SignatureVerificationError> {
        verify_signature(self, document)
    }
}

/// `/Sig` sözlüğündeki imzayı doğrular.
pub fn verify_signature(
    signature: &SignatureDictionary,
    document: &[u8],
) -> Result<SignatureVerification, SignatureVerificationError> {
    if signature.contents.is_empty() {
        return Err(SignatureVerificationError::MissingContents);
    }
    if !signature.has_valid_byte_range() {
        return Err(SignatureVerificationError::InvalidByteRange);
    }

    let signed_bytes = collect_signed_bytes(signature, document)?;

    // CMS ayrıştırma.
    // Not: `/Contents` dizesi PDF'te sabit uzunlukta olmak için sıfırlarla
    // doldurulur; bu nedenle DER çözümünden önce sondaki dolgu baytları
    // temizlenir.
    let content_info = parse_content_info(&signature.contents)
        .map_err(|e| SignatureVerificationError::CmsParse(e.to_string()))?;
    let signed_data = content_info
        .content
        .decode_as::<cms::signed_data::SignedData>()
        .map_err(|e| SignatureVerificationError::CmsParse(e.to_string()))?;

    let signer = signed_data
        .signer_infos
        .0
        .iter()
        .next()
        .ok_or(SignatureVerificationError::NoSignerInfo)?;

    let digest_oid = signer.digest_alg.oid.to_string();
    let digest = digest_bytes(&digest_oid, &signed_bytes)?;

    // İmzalanan öznitelikler.
    let Some(attributes) = &signer.signed_attrs else {
        return Err(SignatureVerificationError::MissingMessageDigest);
    };

    let mut message_digest: Option<Vec<u8>> = None;
    let mut signing_time: Option<String> = None;
    for attribute in attributes.iter() {
        let oid = attribute.oid.to_string();
        for value in attribute.values.iter() {
            if oid == OID_MESSAGE_DIGEST {
                if let Ok(octets) = value.decode_as::<der::asn1::OctetString>() {
                    message_digest = Some(octets.as_bytes().to_vec());
                }
            } else if oid == OID_SIGNING_TIME {
                if let Ok(time) = value.decode_as::<der::asn1::UtcTime>() {
                    signing_time = Some(format!("{:?}", time));
                } else if let Ok(time) = value.decode_as::<der::asn1::GeneralizedTime>() {
                    signing_time = Some(format!("{:?}", time));
                }
            }
        }
    }

    let Some(message_digest) = message_digest else {
        return Err(SignatureVerificationError::MissingMessageDigest);
    };
    if message_digest != digest {
        return Err(SignatureVerificationError::DigestMismatch);
    }

    // İmza, imzalanan özniteliklerin DER kodlaması üzerinden doğrulanır.
    // Not: `SignerInfo` içinde öznitelikler `[0] IMPLICIT` etiketiyle saklanır;
    // imza ise `SET OF` (0x31) kodlaması üzerinden hesaplanır.
    let attributes_der = attributes.to_der().map_err(|e| {
        SignatureVerificationError::CmsParse(format!("öznitelikler kodlanamadı: {e}"))
    })?;

    let signature_bytes = signer.signature.as_bytes();
    let signature_algorithm = signer.signature_algorithm.oid.to_string();

    // İmzalayan sertifikayı bul.
    let certificate_der = find_certificate(&signed_data, &signer.sid)?;
    let (signer_name, subject, issuer, public_key_der) = {
        let (_, certificate) = x509_parser::parse_x509_certificate(&certificate_der)
            .map_err(|e| SignatureVerificationError::CertificateParse(e.to_string()))?;
        let signer_name = certificate
            .subject()
            .iter_common_name()
            .next()
            .and_then(|cn| cn.as_str().ok())
            .map(String::from);
        let subject = certificate.subject().to_string();
        let issuer = certificate.issuer().to_string();
        let public_key_der = certificate.public_key().raw.to_vec();
        (signer_name, subject, issuer, public_key_der)
    };

    let valid = verify_signature_value(
        &signature_algorithm,
        &digest_oid,
        &public_key_der,
        &attributes_der,
        signature_bytes,
    )?;

    Ok(SignatureVerification {
        valid,
        signer: signer_name,
        signing_time,
        digest_algorithm: Some(digest_oid.clone()),
        signature_algorithm: Some(signature_algorithm),
        certificate_subject: Some(subject),
        certificate_issuer: Some(issuer),
    })
}

/// CMS `ContentInfo` yapısını ayrıştırır.
///
/// `/Contents` dizesi PDF'te genellikle sabit uzunlukta olmak için sıfır
/// baytlarla doldurulur. DER çözümleyici sondaki fazlalık baytları kabul
/// etmediğinden, önce dolgulu hâli, gerekirse dolgu temizlenmiş hâli
/// denenir.
fn parse_content_info(contents: &[u8]) -> der::Result<ContentInfo> {
    match ContentInfo::from_der(contents) {
        Ok(info) => Ok(info),
        Err(first) => {
            let mut trimmed = contents;
            while trimmed.last() == Some(&0) {
                trimmed = &trimmed[..trimmed.len() - 1];
            }
            if trimmed.len() == contents.len() {
                return Err(first);
            }
            ContentInfo::from_der(trimmed)
        }
    }
}

/// `/ByteRange` aralıklarından imzalanan baytları toplar.
fn collect_signed_bytes(
    signature: &SignatureDictionary,
    document: &[u8],
) -> Result<Vec<u8>, SignatureVerificationError> {
    let mut out = Vec::with_capacity(document.len());
    for pair in signature.byte_range.chunks(2) {
        let start = pair[0] as usize;
        let length = pair[1] as usize;
        let end = start
            .checked_add(length)
            .ok_or(SignatureVerificationError::RangeOutOfBounds)?;
        if end > document.len() {
            return Err(SignatureVerificationError::RangeOutOfBounds);
        }
        out.extend_from_slice(&document[start..end]);
    }
    Ok(out)
}

/// Belirtilen özet algoritmasıyla özet hesaplar.
fn digest_bytes(oid: &str, data: &[u8]) -> Result<Vec<u8>, SignatureVerificationError> {
    Ok(match oid {
        OID_SHA1 => Sha1::digest(data).to_vec(),
        OID_SHA224 => Sha224::digest(data).to_vec(),
        OID_SHA256 => Sha256::digest(data).to_vec(),
        OID_SHA384 => Sha384::digest(data).to_vec(),
        OID_SHA512 => Sha512::digest(data).to_vec(),
        other => {
            return Err(SignatureVerificationError::UnsupportedDigest(
                other.to_string(),
            ))
        }
    })
}

/// İmza algoritmasına göre imzayı doğrular.
///
/// İmza, imzalanan özniteliklerin DER kodlaması üzerinden hesaplanır; bu
/// kodlama algoritmaya göre özetlenir ve özet doğrudan doğrulanır.
///
/// `digest_oid`, `SignerInfo` içindeki özet algoritmasıdır; `rsaEncryption`
/// (1.2.840.113549.1.1.1) imzalarında özet bu değerden alınır.
fn verify_signature_value(
    algorithm: &str,
    digest_oid: &str,
    public_key_der: &[u8],
    message: &[u8],
    signature: &[u8],
) -> Result<bool, SignatureVerificationError> {
    use rsa::pkcs1v15::{Signature as RsaSignature, VerifyingKey as RsaVerifyingKey};
    use rsa::pkcs8::DecodePublicKey as _;
    use rsa::signature::hazmat::PrehashVerifier as _;
    use rsa::RsaPublicKey;

    match algorithm {
        OID_RSA_ENC | OID_RSA_SHA1 | OID_RSA_SHA224 | OID_RSA_SHA256 | OID_RSA_SHA384
        | OID_RSA_SHA512 => {
            let key = RsaPublicKey::from_public_key_der(public_key_der)
                .map_err(|e| SignatureVerificationError::CertificateParse(e.to_string()))?;
            // `rsaEncryption` imzalarında özet algoritması SignerInfo'dan gelir.
            let digest_oid = match algorithm {
                OID_RSA_SHA1 => OID_SHA1,
                OID_RSA_SHA224 => OID_SHA224,
                OID_RSA_SHA384 => OID_SHA384,
                OID_RSA_SHA512 => OID_SHA512,
                OID_RSA_SHA256 => OID_SHA256,
                _ => digest_oid,
            };
            let digest = digest_bytes(digest_oid, message)?;
            let key = RsaVerifyingKey::<Sha256>::new(key);
            let signature = RsaSignature::try_from(signature)
                .map_err(|_| SignatureVerificationError::SignatureInvalid)?;
            Ok(key.verify_prehash(&digest, &signature).is_ok())
        }
        OID_ECDSA_SHA1 | OID_ECDSA_SHA224 | OID_ECDSA_SHA256 | OID_ECDSA_SHA384
        | OID_ECDSA_SHA512 => {
            use p256::ecdsa::signature::hazmat::PrehashVerifier as _;
            use p256::pkcs8::DecodePublicKey as _;
            let key = p256::ecdsa::VerifyingKey::from_public_key_der(public_key_der)
                .map_err(|e| SignatureVerificationError::CertificateParse(e.to_string()))?;
            let digest_oid = match algorithm {
                OID_ECDSA_SHA1 => OID_SHA1,
                OID_ECDSA_SHA224 => OID_SHA224,
                OID_ECDSA_SHA384 => OID_SHA384,
                OID_ECDSA_SHA512 => OID_SHA512,
                _ => OID_SHA256,
            };
            let digest = digest_bytes(digest_oid, message)?;
            let signature = p256::ecdsa::Signature::from_der(signature)
                .map_err(|_| SignatureVerificationError::SignatureInvalid)?;
            Ok(key.verify_prehash(&digest, &signature).is_ok())
        }
        other => Err(SignatureVerificationError::UnsupportedSignatureAlgorithm(
            other.to_string(),
        )),
    }
}

/// İmzalayanın sertifikasını CMS içinden bulur.
fn find_certificate(
    signed_data: &cms::signed_data::SignedData,
    sid: &SignerIdentifier,
) -> Result<Vec<u8>, SignatureVerificationError> {
    let Some(certificates) = &signed_data.certificates else {
        return Err(SignatureVerificationError::CertificateNotFound);
    };
    for choice in certificates.0.iter() {
        let cms::cert::CertificateChoices::Certificate(certificate) = choice else {
            continue;
        };
        if let SignerIdentifier::IssuerAndSerialNumber(issuer_and_serial) = sid {
            if certificate.tbs_certificate.issuer == issuer_and_serial.issuer
                && certificate.tbs_certificate.serial_number == issuer_and_serial.serial_number
            {
                return certificate
                    .to_der()
                    .map_err(|e| SignatureVerificationError::CertificateParse(e.to_string()));
            }
        }
    }
    Err(SignatureVerificationError::CertificateNotFound)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::PdfObject;
    use std::collections::BTreeMap;

    fn signature_dict(contents: Vec<u8>, byte_range: Vec<i64>) -> SignatureDictionary {
        let mut dict = BTreeMap::new();
        dict.insert("Contents".to_string(), PdfObject::String(contents));
        dict.insert(
            "ByteRange".to_string(),
            PdfObject::Array(byte_range.into_iter().map(PdfObject::Integer).collect()),
        );
        SignatureDictionary::from_dict(&dict)
    }

    #[test]
    fn empty_contents_is_rejected() {
        let signature = signature_dict(Vec::new(), vec![0, 10]);
        let error = signature.verify(b"belge").unwrap_err();
        assert_eq!(error, SignatureVerificationError::MissingContents);
    }

    #[test]
    fn invalid_byte_range_is_rejected() {
        // Tek sayıda eleman: çiftler hâlinde gruplanamaz.
        let signature = signature_dict(vec![1, 2, 3], vec![0, 10, 5]);
        let error = signature.verify(b"belge").unwrap_err();
        assert_eq!(error, SignatureVerificationError::InvalidByteRange);
    }

    #[test]
    fn out_of_bounds_range_is_rejected() {
        let signature = signature_dict(vec![1, 2, 3], vec![0, 100]);
        let error = signature.verify(b"belge").unwrap_err();
        assert_eq!(error, SignatureVerificationError::RangeOutOfBounds);
    }

    #[test]
    fn broken_cms_is_rejected() {
        let signature = signature_dict(vec![0x30, 0x03, 0x02, 0x01, 0x00], vec![0, 5]);
        let error = signature.verify(b"belge").unwrap_err();
        assert!(matches!(error, SignatureVerificationError::CmsParse(_)));
    }

    /// İmzalı PDF'in `/Sig` sözlüğünü çözümler.
    fn signature_from_pdf(bytes: &[u8]) -> SignatureDictionary {
        let mut document = crate::Document::load(bytes.to_vec()).expect("PDF yüklenmeli");
        let catalog = document.catalog().expect("katalog çözümlenmeli");
        let acro_form = catalog
            .get("AcroForm")
            .and_then(PdfObject::as_dict)
            .expect("AcroForm olmalı");
        let fields = acro_form
            .get("Fields")
            .and_then(PdfObject::as_array)
            .expect("Fields olmalı");
        let field = document
            .resolve(&fields[0])
            .expect("alan çözümlenmeli")
            .as_dict()
            .expect("alan sözlüğü olmalı")
            .clone();
        let value = field.get("V").expect("/V olmalı");
        let sig = document
            .resolve(value)
            .expect("imza çözümlenmeli")
            .as_dict()
            .expect("imza sözlüğü olmalı")
            .clone();
        SignatureDictionary::from_dict(&sig)
    }

    #[test]
    fn verifies_ecdsa_signed_pdf() {
        let bytes = include_bytes!("../../tests/data/signed-ecdsa.pdf");
        let signature = signature_from_pdf(bytes);
        assert_eq!(signature.sub_filter.as_deref(), Some("adbe.pkcs7.detached"));
        assert!(signature.has_valid_byte_range());

        let result = signature.verify(bytes).expect("dogrulama calismali");
        assert!(result.valid, "imza gecerli olmali: {result:?}");
        assert_eq!(
            result.digest_algorithm.as_deref(),
            Some("2.16.840.1.101.3.4.2.1")
        );
        assert_eq!(
            result.signature_algorithm.as_deref(),
            Some("1.2.840.10045.4.3.2")
        );
        assert!(result.certificate_subject.is_some());
    }

    #[test]
    fn verifies_rsa_signed_pdf() {
        let bytes = include_bytes!("../../tests/data/signed-rsa.pdf");
        let signature = signature_from_pdf(bytes);
        let result = signature.verify(bytes).expect("dogrulama calismali");
        assert!(result.valid, "imza gecerli olmali: {result:?}");
        assert_eq!(
            result.signature_algorithm.as_deref(),
            Some("1.2.840.113549.1.1.1")
        );
    }

    #[test]
    fn detects_tampered_document() {
        let bytes = include_bytes!("../../tests/data/signed-ecdsa.pdf");
        let signature = signature_from_pdf(bytes);

        // Belgenin bir baytını değiştir: özet artık uyuşmaz.
        let mut tampered = bytes.to_vec();
        let index = tampered
            .windows(6)
            .position(|window| window == b"Imzali")
            .expect("metin bulunmali");
        tampered[index] = b'X';

        let error = signature.verify(&tampered).unwrap_err();
        assert_eq!(error, SignatureVerificationError::DigestMismatch);
    }

    #[test]
    fn document_lists_and_verifies_signature_fields() {
        let bytes = include_bytes!("../../tests/data/signed-rsa.pdf");
        let mut document = crate::Document::load(bytes.to_vec()).expect("PDF yüklenmeli");

        let fields = document.signature_fields().expect("imza alanlari okunmali");
        assert_eq!(fields.len(), 1);
        assert!(fields[0].1.is_some(), "/Sig sozlugu cozumlenmeli");

        let results = document.verify_signatures().expect("imzalar dogrulanmali");
        assert_eq!(results.len(), 1);
        assert!(
            results[0].1.is_valid(),
            "imza gecerli olmali: {:?}",
            results[0].1
        );
    }
}
