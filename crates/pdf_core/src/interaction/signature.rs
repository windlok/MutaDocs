//! Dijital imza altyapısı (ISO 32000-1, Bölüm 12.8).
//!
//! Bu modül imza **alanının** (signature field) yapısını ve `/Sig`
//! sözlüğünün okunmasını sağlar. Kriptografik doğrulama (CMS/PKCS#7
//! doğrulama, sertifika zinciri, hash karşılaştırması) `verify` modülünde
//! yer alır; burada yalnızca doğrulama için gereken veriler çözümlenir.
//!
//! `/Sig` sözlüğü alanları (Bölüm 12.8.1):
//!
//! - `/Type /Sig` — imza sözlüğü tipi
//! - `/Filter` — imza alt filtresi (ör. `/Adobe.PPKLite`)
//! - `/SubFilter` — CMS tipi (ör. `/adbe.pkcs7.detached`)
//! - `/Contents` — imza baytları (hex dize)
//! - `/ByteRange` — imzalanan bayt aralıkları
//! - `/M` — imza tarihi
//! - `/Name` — imzalayanın adı
//! - `/Reason`, `/Location` — imza nedeni ve konumu
//! - `/ContactInfo` — iletişim bilgisi

use std::collections::BTreeMap;

use crate::interaction::annotation::AnnotationId;
use crate::interaction::annotation::Rect;
use crate::object::PdfObject;

/// İmza durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureStatus {
    /// Henüz imzalanmamış.
    Unsigned,
    /// İmzalanmış, doğrulama bekliyor.
    Pending,
    /// Geçerli imza.
    Valid,
    /// Geçersiz / bozuk imza.
    Invalid,
}

/// `/Sig` sözlüğünden çözümlenen imza bilgisi.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SignatureDictionary {
    /// İmza alt filtresi (`/Filter`).
    pub filter: Option<String>,
    /// CMS alt filtresi (`/SubFilter`).
    pub sub_filter: Option<String>,
    /// İmza baytları (`/Contents`).
    pub contents: Vec<u8>,
    /// İmzalanan bayt aralıkları (`/ByteRange`).
    pub byte_range: Vec<i64>,
    /// İmza tarihi (`/M`).
    pub signed_at: Option<String>,
    /// İmzalayan adı (`/Name`).
    pub signer: Option<String>,
    /// İmza nedeni (`/Reason`).
    pub reason: Option<String>,
    /// İmza konumu (`/Location`).
    pub location: Option<String>,
    /// İletişim bilgisi (`/ContactInfo`).
    pub contact_info: Option<String>,
}

impl SignatureDictionary {
    /// `/Sig` sözlüğünü çözer.
    pub fn from_dict(dict: &BTreeMap<String, PdfObject>) -> Self {
        let contents = dict
            .get("Contents")
            .and_then(|v| v.as_string_bytes())
            .map(|bytes| bytes.to_vec())
            .unwrap_or_default();

        let byte_range = dict
            .get("ByteRange")
            .and_then(PdfObject::as_array)
            .map(|items| items.iter().filter_map(PdfObject::as_int).collect())
            .unwrap_or_default();

        Self {
            filter: dict
                .get("Filter")
                .and_then(PdfObject::as_name)
                .map(String::from),
            sub_filter: dict
                .get("SubFilter")
                .and_then(PdfObject::as_name)
                .map(String::from),
            contents,
            byte_range,
            signed_at: dict.get("M").and_then(|v| match v {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                _ => None,
            }),
            signer: dict.get("Name").and_then(|v| match v {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                _ => None,
            }),
            reason: dict.get("Reason").and_then(|v| match v {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                _ => None,
            }),
            location: dict.get("Location").and_then(|v| match v {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                _ => None,
            }),
            contact_info: dict.get("ContactInfo").and_then(|v| match v {
                PdfObject::String(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                _ => None,
            }),
        }
    }

    /// İmza baytları boş mu (imzalanmamış)?
    pub fn is_empty(&self) -> bool {
        self.contents.is_empty()
    }

    /// ByteRange aralıkları geçerli mi?
    ///
    /// `/ByteRange` çiftler hâlinde `[başlangıç, uzunluk]` biçimindedir
    /// (ISO 32000-1 Bölüm 12.8.1); uzunluklar negatif olamaz ve
    /// başlangıçlar artan sırada olmalıdır.
    pub fn has_valid_byte_range(&self) -> bool {
        if self.byte_range.is_empty() {
            return false;
        }
        if !self.byte_range.len().is_multiple_of(2) {
            return false;
        }
        let mut previous_end = 0i64;
        for pair in self.byte_range.chunks(2) {
            let (start, length) = (pair[0], pair[1]);
            if start < 0 || length < 0 {
                return false;
            }
            let end = start + length;
            if end < previous_end {
                return false;
            }
            previous_end = end;
        }
        true
    }
}

/// İmza alanı.
#[derive(Debug, Clone, PartialEq)]
pub struct SignatureField {
    /// Alanın nesne kimliği.
    pub id: AnnotationId,
    /// Alanın ekran dikdörtgeni.
    pub rect: Rect,
    /// Doğrulama durumu.
    pub status: SignatureStatus,
    /// İmzalayanın adı.
    pub signer: Option<String>,
    /// İmza nedeni.
    pub reason: Option<String>,
    /// İmza konumu.
    pub location: Option<String>,
    /// İmza tarihi.
    pub sign_date: Option<String>,
    /// Alan belgenin tamamını kapsıyor mu (`/SigFlags` bit 2)?
    pub covers_whole_document: bool,
    /// Çözümlenmiş `/Sig` sözlüğü.
    pub signature: Option<SignatureDictionary>,
}

impl SignatureField {
    /// Yeni, imzalanmamış bir imza alanı oluşturur.
    pub fn new(id: AnnotationId, rect: Rect) -> Self {
        Self {
            id,
            rect,
            status: SignatureStatus::Unsigned,
            signer: None,
            reason: None,
            location: None,
            sign_date: None,
            covers_whole_document: false,
            signature: None,
        }
    }

    /// Alan imzalanmış mı?
    pub fn is_signed(&self) -> bool {
        matches!(
            self.status,
            SignatureStatus::Valid | SignatureStatus::Pending
        )
    }

    /// `/Sig` sözlüğünden alanı günceller.
    pub fn apply_signature(&mut self, dict: &BTreeMap<String, PdfObject>) {
        let signature = SignatureDictionary::from_dict(dict);
        self.status = if signature.is_empty() {
            SignatureStatus::Unsigned
        } else {
            SignatureStatus::Pending
        };
        self.signer = signature.signer.clone();
        self.reason = signature.reason.clone();
        self.location = signature.location.clone();
        self.sign_date = signature.signed_at.clone();
        self.signature = Some(signature);
    }
}

/// `/AcroForm` `/SigFlags` bitleri (Bölüm 12.7.3.2).
pub mod sig_flags {
    /// İmzada imza alanı bulunur.
    pub const SIGNATURES_EXIST: u32 = 1;
    /// İmza alanları belgenin tamamını kapsar.
    pub const ONLY_APPENDABLE: u32 = 2;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(entries: &[(&str, PdfObject)]) -> BTreeMap<String, PdfObject> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn signature_starts_unsigned() {
        let sig = SignatureField::new(
            AnnotationId { obj_num: 1, gen: 0 },
            Rect::new(0.0, 0.0, 100.0, 50.0),
        );
        assert!(!sig.is_signed());
        assert_eq!(sig.status, SignatureStatus::Unsigned);
    }

    #[test]
    fn parses_signature_dictionary() {
        let sig_dict = dict(&[
            ("Type", PdfObject::Name("Sig".into())),
            ("Filter", PdfObject::Name("Adobe.PPKLite".into())),
            ("SubFilter", PdfObject::Name("adbe.pkcs7.detached".into())),
            ("Contents", PdfObject::String(vec![0x30, 0x82, 0x01])),
            (
                "ByteRange",
                PdfObject::Array(vec![
                    PdfObject::Integer(0),
                    PdfObject::Integer(1000),
                    PdfObject::Integer(1500),
                    PdfObject::Integer(500),
                ]),
            ),
            ("Name", PdfObject::String(b"Alice".to_vec())),
            ("Reason", PdfObject::String(b"Onay".to_vec())),
        ]);
        let sig = SignatureDictionary::from_dict(&sig_dict);
        assert_eq!(sig.filter.as_deref(), Some("Adobe.PPKLite"));
        assert_eq!(sig.sub_filter.as_deref(), Some("adbe.pkcs7.detached"));
        assert_eq!(sig.contents, vec![0x30, 0x82, 0x01]);
        assert_eq!(sig.byte_range, vec![0, 1000, 1500, 500]);
        assert_eq!(sig.signer.as_deref(), Some("Alice"));
        assert!(sig.has_valid_byte_range());
        assert!(!sig.is_empty());
    }

    #[test]
    fn rejects_invalid_byte_range() {
        // Tek çift geçerli.
        let sig_dict = dict(&[(
            "ByteRange",
            PdfObject::Array(vec![PdfObject::Integer(0), PdfObject::Integer(10)]),
        )]);
        let sig = SignatureDictionary::from_dict(&sig_dict);
        assert!(sig.has_valid_byte_range());

        // Negatif uzunluk geçersiz.
        let bad = dict(&[(
            "ByteRange",
            PdfObject::Array(vec![PdfObject::Integer(100), PdfObject::Integer(-5)]),
        )]);
        let bad_sig = SignatureDictionary::from_dict(&bad);
        assert!(!bad_sig.has_valid_byte_range());

        // Tek sayı (çift olmayan) geçersiz.
        let odd = dict(&[("ByteRange", PdfObject::Array(vec![PdfObject::Integer(100)]))]);
        assert!(!SignatureDictionary::from_dict(&odd).has_valid_byte_range());
    }

    #[test]
    fn applies_signature_to_field() {
        let mut field = SignatureField::new(
            AnnotationId { obj_num: 5, gen: 0 },
            Rect::new(0.0, 0.0, 200.0, 40.0),
        );
        let sig_dict = dict(&[
            ("Contents", PdfObject::String(vec![1, 2, 3])),
            ("Name", PdfObject::String(b"Bob".to_vec())),
        ]);
        field.apply_signature(&sig_dict);
        assert_eq!(field.status, SignatureStatus::Pending);
        assert!(field.is_signed());
        assert_eq!(field.signer.as_deref(), Some("Bob"));
    }
}
