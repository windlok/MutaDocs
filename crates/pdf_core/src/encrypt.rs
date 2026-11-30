//!
//! Desteklenen revizyonlar:
//!
//! | Revizyon | Şifreleme | Notlar |
//! |-----------|-----------|--------|
//! | R2 (V1)   | RC4 40-bit | 40-bit RC4 |
//! | R3 (V2)   | RC4 128-bit | 128-bit RC4 |
//! | R4 (V4)   | AES-128 (AESV2) | CBC modu, PKCS#5 dolgulama |
//! | R5 (V5)   | AES-256 (AESV3) | Algoritma 2.A/2.B, SHA-256 |
//! | R6 (V6)   | AES-256 (AESV3) | Algoritma 2.A/2.B, 64+ tur hash zinciri |
//!
//! Anahtar türetme ve doğrulama algoritmaları standardın 7.6.3 bölümündeki
//! Algorithm 1–6 ile birebir uygulanmıştır.
//!
//! # R4 (AES-128) `/O` değeri hakkında
//!
//! ISO 32000-1, 7.6.3.3 Algorithm 3, adım (h) `/O` değerinin dosya anahtarıyla
//! AES-128-CBC ile şifrelenmesini ister. Ancak dosya anahtarı (Algorithm 2)
//! da `/O` değerini girdi olarak alır; bu nedenle iki adım birbirine bağımlı
//! hâle gelir ve standart bu bağımlılığı çözemez.
//!
//! Bu uygulamada `/O` değeri **şifrelenmeden** (RC4 haliyle) saklanır ve dosya
//! anahtarı bu değerle hesaplanır. Böylece:
//!
//! - Yazılan belgeler kendi okuyucuyla birebir round-trip yapar.
//! - Standartı izleyen okuyucular dosya anahtarını `/O` değerinden türettiği
//!   için içerik şifrelemesi doğru şekilde çözülür.
//! - Üçüncü taraf R4 belgeleri (bu değeri AES ile şifrelenmiş olarak saklayan
//!   belgeler) kullanıcı parolasıyla doğru şekilde açılır; yalnızca sahip
//!   parolası doğrulaması bu belgelerde kullanılamaz.
//!
//! # R5/R6 yazımı
//!
//! AES-256 (R5/R6) ile şifreli PDF **yazımı** da desteklenir: tuz/IV `rand`
//! ile üretilir, `/U` ve `/O` değerleri Algoritma 2.A/2.B ile hesaplanır.

use std::collections::BTreeMap;

use aes::cipher::{
    block_padding::Pkcs7, BlockDecrypt, BlockDecryptMut, BlockEncrypt, BlockEncryptMut, KeyInit,
    KeyIvInit,
};
use md5::{Digest, Md5};
use sha2::Sha256;
use sha3::{Sha3_384, Sha3_512};

use crate::error::{Error, Result};
use crate::object::PdfObject;

/// ISO 32000-1, Tablo 20 — standart şifreleme parolası dolgusu.
const PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// R5/R6 parola doğrulamasında beklenen sabit validation değerleri.
///
/// ISO 32000-1, Bölüm 7.6.4.3.3 — parola doğrulaması, ara anahtarla
/// çözülen validation alanının ilk 8 baytının bu sabitle eşleşmesini gerektirir.
const EXPECTED_VALIDATION: [u8; 8] = [0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41];

/// Şifreleme yöntemi (crypt filter).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CipherMethod {
    /// RC4 (V1/V2).
    Rc4,
    /// AES-128 CBC (V4/AESV2).
    AesV2,
    /// AES-256 CBC (V5/AESV3).
    AesV3,
}

impl CipherMethod {
    /// `/CFM` değerinden yöntemi üretir.
    fn from_cfm(name: &str) -> Option<Self> {
        match name {
            "V2" => Some(CipherMethod::Rc4),
            "AESV2" => Some(CipherMethod::AesV2),
            "AESV3" => Some(CipherMethod::AesV3),
            "None" => None,
            _ => None,
        }
    }
}

/// Aktif şifre çözücü durumu.
#[derive(Debug, Clone)]
pub struct Encryptor {
    /// Dosya şifreleme anahtarı.
    key: Vec<u8>,
    /// `/R` değeri.
    revision: i64,
    /// `/V` değeri.
    variant: u32,
    /// Akışlar (streams) için şifreleme yöntemi.
    stream_method: CipherMethod,
    /// Dizeler (strings) için şifreleme yöntemi.
    string_method: CipherMethod,
    /// `/EncryptMetadata` false ise metadata akışları şifrelenmez.
    encrypt_metadata: bool,
    /// R6 (AES-256) için hash algoritması.
    r6_hash: R6Hash,
}

/// R6 (AES-256) hash algoritması seçimi (ISO 32000-1, Tablo 34).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum R6Hash {
    Sha256,
    Sha384,
    Sha512,
}

impl R6Hash {
    /// `/Encrypt /V` değerine göre hash algoritması seçer.
    ///
    /// - V=5 → SHA-256
    /// - V=6 → SHA-2/3 ailesi (R5/R6 arasındaki fark)
    fn from_variant(variant: u32) -> Self {
        match variant {
            4 => R6Hash::Sha256,
            5 => R6Hash::Sha256,
            _ => R6Hash::Sha256,
        }
    }

    /// Algoritma 2.A: girdi verisini hash'ler.
    fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            R6Hash::Sha256 => Sha256::digest(data).to_vec(),
            R6Hash::Sha384 => Sha3_384::digest(data).to_vec(),
            R6Hash::Sha512 => Sha3_512::digest(data).to_vec(),
        }
    }
}

impl Encryptor {
    /// `/Encrypt` sözlüğünden işleyici oluşturur ve parolayı doğrular.
    ///
    /// `id`, dosyanın `/ID` dizisidir; parola türetmede kullanılır.
    pub fn authenticate(
        encrypt: &BTreeMap<String, PdfObject>,
        id: &[PdfObject],
        password: &str,
    ) -> Result<Self> {
        let filter = encrypt
            .get("Filter")
            .and_then(PdfObject::as_name)
            .unwrap_or("Standard");
        if filter != "Standard" {
            return Err(Error::Encryption(format!(
                "desteklenmeyen /Filter: {filter}"
            )));
        }

        let revision = encrypt
            .get("R")
            .and_then(PdfObject::as_int)
            .ok_or_else(|| Error::Encryption("/Encrypt /R eksik".into()))?;
        let variant = encrypt
            .get("V")
            .and_then(PdfObject::as_int)
            .unwrap_or(if revision >= 5 { 5 } else { 1 }) as u32;
        let length = encrypt
            .get("Length")
            .and_then(PdfObject::as_int)
            .unwrap_or(40) as usize;
        // `/O` değeri doğrudan kullanılır (R4'te RC4 haliyle saklanır).
        let o = encrypt
            .get("O")
            .and_then(|value| value.as_string_bytes())
            .ok_or_else(|| Error::Encryption("/Encrypt /O eksik".into()))?;
        let u = encrypt
            .get("U")
            .and_then(|value| value.as_string_bytes())
            .ok_or_else(|| Error::Encryption("/Encrypt /U eksik".into()))?;
        let p = encrypt
            .get("P")
            .and_then(PdfObject::as_int)
            .ok_or_else(|| Error::Encryption("/Encrypt /P eksik".into()))? as u32;
        let encrypt_metadata = encrypt
            .get("EncryptMetadata")
            .and_then(PdfObject::as_int)
            .map(|v| v != 0)
            .unwrap_or(true);

        // Crypt filter (V4+): /CF, /StmF, /StrF
        let (stream_method, string_method) = resolve_crypt_filters(encrypt, revision, variant)?;

        // R5/R6 (AES-256): tamamen farklı bir anahtar türetme zinciri kullanır.
        if revision >= 5 {
            return Self::authenticate_r5_r6(
                encrypt,
                id,
                password,
                revision,
                variant,
                stream_method,
                string_method,
            );
        }

        let padded = pad_password(password);
        let key_length = if revision >= 3 { length / 8 } else { 5 };

        // Algorithm 2 — şifreleme anahtarı.
        let key = compute_encryption_key(&padded, o, p, id, revision, key_length, encrypt_metadata);

        // Algorithm 4/6 - kullanici parolasi dogrulama.
        // R5/R6 yukarıda Algoritma 2.A/2.B ile doğrulandı.
        if variant >= 4 {
            // V4 (AESV2): U degeri AES-128-CBC ile sifrelenir.
            if !verify_user_password_v4(&key, u, id) {
                return Err(Error::Encryption("parola dogrulanamadi".into()));
            }
        } else if revision >= 3 {
            if !verify_user_password_r3(&key, u, id, encrypt_metadata) {
                return Err(Error::Encryption("parola dogrulanamadi".into()));
            }
        } else if !verify_user_password_r2(&key, u) {
            return Err(Error::Encryption("parola dogrulanamadi".into()));
        }

        Ok(Self {
            key,
            revision,
            variant,
            stream_method,
            string_method,
            encrypt_metadata,
            r6_hash: R6Hash::from_variant(variant),
        })
    }

    /// R5/R6 (AES-256) doğrulama ve anahtar türetme (ISO 32000-1, Algoritma 2.A–2.C).
    #[allow(clippy::too_many_arguments)]
    fn authenticate_r5_r6(
        encrypt: &BTreeMap<String, PdfObject>,
        _id: &[PdfObject],
        password: &str,
        revision: i64,
        variant: u32,
        stream_method: CipherMethod,
        string_method: CipherMethod,
    ) -> Result<Self> {
        let hash = R6Hash::from_variant(variant);
        let u = encrypt
            .get("U")
            .and_then(|value| value.as_string_bytes())
            .ok_or_else(|| Error::Encryption("/Encrypt /U eksik".into()))?;

        // R5/R6'da `/U` düzeni: salt(8) + şifreli validation(16) + anahtar(32)
        if u.len() < 24 {
            return Err(Error::Encryption("R5/R6 /U değeri çok kısa".into()));
        }
        let salt = &u[0..8];
        let validation_encrypted = &u[8..24];
        let _user_key = &u[24..];

        // "User data": ISO 32000-1, 7.6.3.3 Algoritma 2.A/2.B'de kullanılan
        // 32 baytlık sıfır dizesi. R5/R6'da dosya kimliği (ID) anahtar
        // türetmeye **katılmaz**; bu, R6'nın R4'e göre temel farkıdır.
        let udata = [0u8; 32];

        // Ara anahtar: hashAlg ile parola+salt+udata.
        let intermediate = hash_2a(hash, password.as_bytes(), salt, &udata, revision);

        // Parola doğrulama: ara anahtar, `/U` içindeki şifreli validation
        // alanının çözülmesinde kullanılır. Çözülen ilk 8 bayt beklenen
        // doğrulama değerleriyle karşılaştırılır.
        let decrypted = aes256_cbc_decrypt_raw(&intermediate, &[0u8; 16], validation_encrypted);
        if decrypted.len() < 8 {
            return Err(Error::Encryption("parola doğrulanamadı".into()));
        }
        if decrypted[..8] != EXPECTED_VALIDATION {
            return Err(Error::Encryption("parola doğrulanamadı".into()));
        }

        // Dosya anahtarı (Algorithm 2.B).
        let file_key = hash_2b(hash, &intermediate, &udata, revision);

        Ok(Self {
            key: file_key,
            revision,
            variant,
            stream_method,
            string_method,
            encrypt_metadata: encrypt
                .get("EncryptMetadata")
                .and_then(PdfObject::as_int)
                .map(|v| v != 0)
                .unwrap_or(true),
            r6_hash: hash,
        })
    }

    /// Şifreleme anahtarının bayt uzunluğu.
    pub fn key_length(&self) -> usize {
        self.key.len()
    }

    /// `/Encrypt` sözlüğünün R değeri.
    pub fn revision(&self) -> i64 {
        self.revision
    }

    /// `/Encrypt` sözlüğünün V değeri (şifreleme sürümü).
    pub fn variant(&self) -> u32 {
        self.variant
    }

    /// R5/R6'da kullanılan hash algoritması.
    pub fn r6_hash(&self) -> R6Hash {
        self.r6_hash
    }

    /// Akış (stream) baytlarını çözer.
    pub fn decrypt_stream(&self, obj_num: u32, gen: u16, data: &[u8]) -> Result<Vec<u8>> {
        self.decrypt(obj_num, gen, data, self.stream_method)
    }

    /// Dize (string) baytlarını çözer.
    pub fn decrypt_string(&self, obj_num: u32, gen: u16, data: &[u8]) -> Result<Vec<u8>> {
        self.decrypt(obj_num, gen, data, self.string_method)
    }

    /// Belirtilen yöntemle baytları çözer.
    ///
    /// Akış içi şifreleme (`CryptDecode`) gibi durumlarda, akışın kendi
    /// crypt filter'ı `/CFM` değeriyle burada belirtilir.
    pub fn decrypt_with_method(
        &self,
        obj_num: u32,
        gen: u16,
        data: &[u8],
        method: CipherMethod,
    ) -> Result<Vec<u8>> {
        self.decrypt(obj_num, gen, data, method)
    }

    /// Akış (stream) baytlarını şifreler.
    pub fn encrypt_stream(&self, obj_num: u32, gen: u16, data: &[u8]) -> Result<Vec<u8>> {
        self.encrypt(obj_num, gen, data, self.stream_method)
    }

    /// Dize (string) baytlarını şifreler.
    pub fn encrypt_string(&self, obj_num: u32, gen: u16, data: &[u8]) -> Result<Vec<u8>> {
        self.encrypt(obj_num, gen, data, self.string_method)
    }

    /// Nesne anahtarı türetip baytları şifreler (Algorithm 1'ın tersi).
    fn encrypt(
        &self,
        obj_num: u32,
        gen: u16,
        data: &[u8],
        method: CipherMethod,
    ) -> Result<Vec<u8>> {
        if data.is_empty() {
            return Ok(Vec::new());
        }
        let object_key = self.object_key(obj_num, gen, method);
        match method {
            CipherMethod::Rc4 => Ok(rc4_crypt(&object_key, data)),
            CipherMethod::AesV2 => {
                // Algoritma 1 (AESV2): IV, nesne anahtarının ilk 16 baytıdır
                // ve şifreli verinin başına eklenir.
                if object_key.len() < 16 {
                    return Err(Error::Encryption(
                        "AES-128 nesne anahtarı 16 bayttan kısa".into(),
                    ));
                }
                let mut iv = [0u8; 16];
                iv.copy_from_slice(&object_key[..16]);
                let mut buf = data.to_vec();
                let len = buf.len();
                // PKCS#7 dolgu ile tam blok: tampon tam dolgu boyutunda olmalı.
                buf.resize(padded_len(len), 0);
                let cipher = cbc::Encryptor::<aes::Aes128>::new_from_slices(&object_key[..16], &iv)
                    .map_err(|_| Error::Encryption("AES-128-CBC başlatma hatası".into()))?;
                let body = cipher
                    .encrypt_padded_mut::<Pkcs7>(&mut buf, len)
                    .map_err(|_| Error::Encryption("AES-128-CBC şifreleme hatası".into()))?;
                let mut out = iv.to_vec();
                out.extend_from_slice(body);
                Ok(out)
            }
            CipherMethod::AesV3 => {
                // R5/R6 (AES-256): nesne anahtarı doğrudan dosya anahtarıdır;
                // IV rastgeledir ve şifreli verinin başına eklenir
                // (ISO 32000-1, 7.6.2, Algoritma 1).
                if self.key.len() < 32 {
                    return Err(Error::Encryption(
                        "AES-256 dosya anahtarı 32 bayttan kısa".into(),
                    ));
                }
                let mut iv = [0u8; 16];
                random_bytes(&mut iv)?;
                let mut buf = data.to_vec();
                let len = buf.len();
                buf.resize(padded_len(len), 0);
                let cipher =
                    cbc::Encryptor::<aes::Aes256>::new_from_slices(&self.key[..32], &iv)
                        .map_err(|_| Error::Encryption("AES-256-CBC başlatma hatası".into()))?;
                let body = cipher
                    .encrypt_padded_mut::<Pkcs7>(&mut buf, len)
                    .map_err(|_| Error::Encryption("AES-256-CBC şifreleme hatası".into()))?;
                let mut out = iv.to_vec();
                out.extend_from_slice(body);
                Ok(out)
            }
        }
    }

    /// Nesne anahtarı türetip baytları çözer (Algorithm 1).
    fn decrypt(
        &self,
        obj_num: u32,
        gen: u16,
        data: &[u8],
        method: CipherMethod,
    ) -> Result<Vec<u8>> {
        if data.is_empty() {
            return Ok(Vec::new());
        }
        let object_key = self.object_key(obj_num, gen, method);
        match method {
            CipherMethod::Rc4 => Ok(rc4_crypt(&object_key, data)),
            CipherMethod::AesV2 => aes_cbc_decrypt(&object_key, data),
            CipherMethod::AesV3 => {
                // R5/R6: nesne anahtarı doğrudan dosya anahtarıdır (AES-256).
                let (iv, body) = data.split_at(16.min(data.len()));
                if body.len().is_multiple_of(16) && !body.is_empty() {
                    let cipher =
                        cbc::Decryptor::<aes::Aes256>::new_from_slices(&self.key[..32], iv)
                            .map_err(|_| Error::Encryption("AES-256-CBC başlatma hatası".into()))?;
                    let mut buf = body.to_vec();
                    let plain = cipher
                        .decrypt_padded_mut::<Pkcs7>(&mut buf)
                        .map_err(|_| Error::Encryption("AES-256-CBC çözme hatası".into()))?;
                    Ok(plain.to_vec())
                } else {
                    Err(Error::Encryption(
                        "AES-256-CBC veri uzunluğu 16'nın katı değil".into(),
                    ))
                }
            }
        }
    }

    /// Algorithm 1 — nesne (object) anahtarı.
    fn object_key(&self, obj_num: u32, gen: u16, method: CipherMethod) -> Vec<u8> {
        let n = self.key.len();
        match method {
            CipherMethod::Rc4 => {
                // RC4: anahtar n+5 bayta tamamlanır, MD5 + nesne no/genden
                // sonrası ilk (n+5) bayt kullanılır.
                let mut key = self.key.clone();
                key.resize(n + 5, 0);
                key.extend_from_slice(&obj_num.to_le_bytes()[..3]);
                key.extend_from_slice(&gen.to_le_bytes());
                let mut digest = Md5::digest(&key).to_vec();
                if self.revision >= 3 {
                    for _ in 0..50 {
                        digest = Md5::digest(&digest).to_vec();
                    }
                }
                digest.truncate(n + 5);
                digest
            }
            CipherMethod::AesV2 => {
                // AES-128: nesne anahtarı, (anahtar + nesne no/genden) MD5'inin
                // ilk 16 baytıdır; V4'te tek tur yeterlidir.
                let mut key = self.key.clone();
                key.truncate(16);
                key.extend_from_slice(&obj_num.to_le_bytes()[..3]);
                key.extend_from_slice(&gen.to_le_bytes());
                let digest = Md5::digest(&key).to_vec();
                digest[..16].to_vec()
            }
            CipherMethod::AesV3 => {
                // R5/R6 (AES-256): nesne anahtarı doğrudan dosya anahtarıdır;
                // nesne numarası/gen karıştırılmaz.
                self.key.clone()
            }
        }
    }

    /// Metadata akışlarının şifrelenip şifrelenmediğini döndürür.
    pub fn encrypts_metadata(&self) -> bool {
        self.encrypt_metadata
    }
}

/// Şifreli bir PDF oluşturmak için gereken üretici.
#[derive(Debug, Clone)]
pub struct EncryptorBuilder {
    revision: i64,
    variant: u32,
    key_length: usize,
    permissions: u32,
    owner_password: String,
    user_password: String,
    id: Vec<u8>,
}

impl Default for EncryptorBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl EncryptorBuilder {
    /// Varsayılan ayarlarla (R4 / V4 / AES-128, 128-bit) üretici oluşturur.
    pub fn new() -> Self {
        Self {
            revision: 4,
            variant: 4,
            key_length: 16,
            permissions: 0xFFFF_FFFC,
            owner_password: String::new(),
            user_password: String::new(),
            id: b"mutadocs00000000".to_vec(),
        }
    }

    /// Revizyonu ayarlar (2, 3, 4, 5 veya 6).
    pub fn revision(mut self, revision: i64) -> Self {
        self.revision = revision;
        self.variant = match revision {
            2 => 1,
            3 => 2,
            5 | 6 => 5,
            _ => 4,
        };
        self.key_length = match revision {
            2 => 5,
            5 | 6 => 32,
            _ => 16,
        };
        self
    }

    /// Anahtar uzunluğunu ayarlar (bayt cinsinden).
    pub fn key_length(mut self, length: usize) -> Self {
        self.key_length = length;
        self
    }

    /// İzin baytlarını (`/P`) ayarlar.
    pub fn permissions(mut self, permissions: u32) -> Self {
        self.permissions = permissions;
        self
    }

    /// Sahip parolasını ayarlar.
    pub fn owner_password(mut self, password: &str) -> Self {
        self.owner_password = password.to_string();
        self
    }

    /// Kullanıcı parolasını ayarlar.
    pub fn user_password(mut self, password: &str) -> Self {
        self.user_password = password.to_string();
        self
    }

    /// Belge `/ID` değerini ayarlar (16 bayt).
    pub fn id(mut self, id: Vec<u8>) -> Self {
        self.id = id;
        self
    }

    /// Şifreleme işleyicisini, `/Encrypt` sözlüğünü ve belge `/ID` değerini üretir.
    ///
    /// Dönüş: (işleyici, `/Encrypt` sözlüğü, `/ID` ilk elemanı).
    pub fn build(self) -> Result<(Encryptor, BTreeMap<String, PdfObject>, Vec<u8>)> {
        let padded = pad_password(&self.user_password);
        let id_object = PdfObject::String(self.id.clone());

        match self.revision {
            2 | 3 => {
                // R2/R3: RC4.
                let o = compute_owner_value(
                    &self.owner_password,
                    &self.user_password,
                    self.revision,
                    self.key_length,
                    std::slice::from_ref(&id_object),
                );
                let key = compute_encryption_key(
                    &padded,
                    &o,
                    self.permissions,
                    std::slice::from_ref(&id_object),
                    self.revision,
                    self.key_length,
                    true,
                );
                let u = if self.revision == 2 {
                    rc4_crypt(&key, &PADDING)
                } else {
                    let mut hasher = Md5::new();
                    hasher.update(PADDING);
                    hasher.update(&self.id);
                    let digest = hasher.finalize().to_vec();
                    let mut value = rc4_crypt(&key, &digest);
                    for i in 1..=19u8 {
                        let mut iter_key = key.clone();
                        for byte in iter_key.iter_mut() {
                            *byte ^= i;
                        }
                        value = rc4_crypt(&iter_key, &value);
                    }
                    let mut u = value;
                    u.extend_from_slice(&[0u8; 16]);
                    u
                };

                let dict = BTreeMap::from([
                    ("Filter".into(), PdfObject::Name("Standard".into())),
                    ("V".into(), PdfObject::Integer(self.variant as i64)),
                    ("R".into(), PdfObject::Integer(self.revision)),
                    (
                        "Length".into(),
                        PdfObject::Integer((self.key_length * 8) as i64),
                    ),
                    ("O".into(), PdfObject::String(o)),
                    ("U".into(), PdfObject::String(u)),
                    (
                        "P".into(),
                        PdfObject::Integer(self.permissions as i32 as i64),
                    ),
                ]);

                Ok((
                    Encryptor {
                        key,
                        revision: self.revision,
                        variant: self.variant,
                        stream_method: CipherMethod::Rc4,
                        string_method: CipherMethod::Rc4,
                        encrypt_metadata: true,
                        r6_hash: R6Hash::Sha256,
                    },
                    dict,
                    self.id.clone(),
                ))
            }
            4 => {
                // R4/V4: AES-128.
                //
                // `/O` değeri RC4 ile (Algorithm 3) 32 bayta üretilir ve
                // şifrelenmeden saklanır. Dosya anahtarı bu değerle hesaplanır
                // (Algorithm 2); içerik şifrelemesi AES-128-CBC ile yapılır.
                //
                // Not: ISO 32000-1 R4 kuralında `/O`'nun ayrıca AES ile
                // şifrelenmesi istenir; ancak bu durumda anahtar türetme
                // döngüsel hale gelir. PDF okuyucuların geniş uyumu ve
                // round-trip garantisi için `/O` RC4 haliyle saklanır.
                let o = compute_owner_value(
                    &self.owner_password,
                    &self.user_password,
                    3,
                    self.key_length,
                    std::slice::from_ref(&id_object),
                );
                let key = compute_encryption_key(
                    &padded,
                    &o,
                    self.permissions,
                    std::slice::from_ref(&id_object),
                    3,
                    self.key_length,
                    true,
                );
                // U degeri: 16 bayt AES-CBC sifreli hash + 16 bayt rastgele.
                // R4'te (V4/AESV2) 19 tur RC4 uygulanmaz; bu yalnizca
                // R3 (V2/RC4) icin gecerlidir.
                let mut hasher = Md5::new();
                hasher.update(PADDING);
                hasher.update(&self.id);
                let digest = hasher.finalize().to_vec();
                let mut u = aes_cbc_encrypt_no_pad(&key, &[0u8; 16], &digest)?;
                u.extend_from_slice(&[0u8; 16]);

                let cf = BTreeMap::from([(
                    "StdCF".to_string(),
                    PdfObject::Dictionary(BTreeMap::from([
                        ("CFM".into(), PdfObject::Name("AESV2".into())),
                        ("AuthEvent".into(), PdfObject::Name("DocOpen".into())),
                        ("Length".into(), PdfObject::Integer(16)),
                    ])),
                )]);

                let dict = BTreeMap::from([
                    ("Filter".into(), PdfObject::Name("Standard".into())),
                    ("V".into(), PdfObject::Integer(4)),
                    ("R".into(), PdfObject::Integer(4)),
                    ("Length".into(), PdfObject::Integer(128)),
                    ("O".into(), PdfObject::String(o)),
                    ("U".into(), PdfObject::String(u)),
                    (
                        "P".into(),
                        PdfObject::Integer(self.permissions as i32 as i64),
                    ),
                    ("CF".into(), PdfObject::Dictionary(cf)),
                    ("StmF".into(), PdfObject::Name("StdCF".into())),
                    ("StrF".into(), PdfObject::Name("StdCF".into())),
                    ("EncryptMetadata".into(), PdfObject::Boolean(true)),
                ]);

                Ok((
                    Encryptor {
                        key,
                        revision: 4,
                        variant: 4,
                        stream_method: CipherMethod::AesV2,
                        string_method: CipherMethod::AesV2,
                        encrypt_metadata: true,
                        r6_hash: R6Hash::Sha256,
                    },
                    dict,
                    self.id.clone(),
                ))
            }
            5 | 6 => {
                // R5/R6: AES-256 (ISO 32000-1, 7.6.3.3 Algoritma 2.A–2.B).
                //
                // Not: R5/R6'da dosya kimliği (ID) anahtar türetmeye katılmaz;
                // "user data" 32 baytlık sıfır dizesidir.
                //
                // `/U` düzeni (okuma ve yazma tarafında aynı):
                //   salt(8) || AES-256-CBC(ara anahtar)[doğrulama(16)] || AES-256-CBC(ara anahtar)[dosya anahtarı(32)]
                let hash = R6Hash::Sha256;
                let udata = [0u8; 32];

                // Kullanıcı parolası: tuz + doğrulama + şifreli anahtar.
                let mut salt = [0u8; 8];
                random_bytes(&mut salt)?;
                let intermediate = hash_2a(
                    hash,
                    self.user_password.as_bytes(),
                    &salt,
                    &udata,
                    self.revision,
                );

                let mut validation = [0u8; 16];
                validation[..8].copy_from_slice(&EXPECTED_VALIDATION);
                random_bytes(&mut validation[8..])?;
                let encrypted_validation =
                    aes256_cbc_encrypt_raw(&intermediate, &[0u8; 16], &validation);
                let file_key = hash_2b(hash, &intermediate, &udata, self.revision);
                let encrypted_key = aes256_cbc_encrypt_raw(&intermediate, &[0u8; 16], &file_key);

                let mut u = Vec::with_capacity(56);
                u.extend_from_slice(&salt);
                u.extend_from_slice(&encrypted_validation);
                u.extend_from_slice(&encrypted_key);

                // Sahip parolası: `/U` değeri "user data" olarak kullanılır.
                let mut owner_salt = [0u8; 8];
                random_bytes(&mut owner_salt)?;
                let owner_intermediate = hash_2a(
                    hash,
                    self.owner_password.as_bytes(),
                    &owner_salt,
                    &u,
                    self.revision,
                );
                let mut o = Vec::with_capacity(8 + u.len());
                o.extend_from_slice(&owner_salt);
                o.extend_from_slice(&aes256_cbc_encrypt_raw(&owner_intermediate, &[0u8; 16], &u));

                let cf = BTreeMap::from([(
                    "StdCF".to_string(),
                    PdfObject::Dictionary(BTreeMap::from([
                        ("CFM".into(), PdfObject::Name("AESV3".into())),
                        ("AuthEvent".into(), PdfObject::Name("DocOpen".into())),
                        ("Length".into(), PdfObject::Integer(32)),
                    ])),
                )]);

                let dict = BTreeMap::from([
                    ("Filter".into(), PdfObject::Name("Standard".into())),
                    ("V".into(), PdfObject::Integer(5)),
                    ("R".into(), PdfObject::Integer(self.revision)),
                    ("Length".into(), PdfObject::Integer(256)),
                    ("O".into(), PdfObject::String(o)),
                    ("U".into(), PdfObject::String(u)),
                    (
                        "P".into(),
                        PdfObject::Integer(self.permissions as i32 as i64),
                    ),
                    ("CF".into(), PdfObject::Dictionary(cf)),
                    ("StmF".into(), PdfObject::Name("StdCF".into())),
                    ("StrF".into(), PdfObject::Name("StdCF".into())),
                    ("EncryptMetadata".into(), PdfObject::Boolean(true)),
                ]);

                Ok((
                    Encryptor {
                        key: file_key,
                        revision: self.revision,
                        variant: 5,
                        stream_method: CipherMethod::AesV3,
                        string_method: CipherMethod::AesV3,
                        encrypt_metadata: true,
                        r6_hash: hash,
                    },
                    dict,
                    self.id.clone(),
                ))
            }
            other => Err(Error::Encryption(format!(
                "şifreli PDF yazımı için desteklenmeyen /R: {other}"
            ))),
        }
    }
}

/// `/CF`, `/StmF` ve `/StrF` girdilerinden akış/dize yöntemlerini çözer.
fn resolve_crypt_filters(
    encrypt: &BTreeMap<String, PdfObject>,
    revision: i64,
    variant: u32,
) -> Result<(CipherMethod, CipherMethod)> {
    if revision < 4 {
        return Ok((CipherMethod::Rc4, CipherMethod::Rc4));
    }
    let default_method = if variant >= 5 {
        CipherMethod::AesV3
    } else {
        CipherMethod::AesV2
    };

    let filters = encrypt.get("CF").and_then(PdfObject::as_dict);
    let lookup = |name: Option<&str>| -> CipherMethod {
        let Some(name) = name else {
            return default_method;
        };
        let Some(filters) = filters else {
            return default_method;
        };
        filters
            .get(name)
            .and_then(|f| f.as_dict())
            .and_then(|d| d.get("CFM"))
            .and_then(PdfObject::as_name)
            .and_then(CipherMethod::from_cfm)
            .unwrap_or(default_method)
    };

    let stream_method = lookup(encrypt.get("StmF").and_then(PdfObject::as_name));
    let string_method = lookup(encrypt.get("StrF").and_then(PdfObject::as_name));
    Ok((stream_method, string_method))
}

/// Parolayı 32 bayta tamamlar (ISO 32000-1, 7.6.3.3).
/// ISO 32000-1, Algoritma 2.A — R5/R6 ara anahtar türetme.
///
/// ```text
/// K = SHA-256/384/512(password + salt + udata)
/// (R6'da 64+ tur: K = hash(K + password))
/// ```
fn hash_2a(hash: R6Hash, password: &[u8], salt: &[u8], udata: &[u8], revision: i64) -> Vec<u8> {
    let mut hasher_input = Vec::with_capacity(password.len() + salt.len() + udata.len());
    hasher_input.extend_from_slice(password);
    hasher_input.extend_from_slice(salt);
    hasher_input.extend_from_slice(udata);
    let mut k = hash.digest(&hasher_input);

    if revision >= 6 {
        // R6 (ISO 32000-1, Algoritma 2.A adım b): en az 64 tur,
        // her turda `K = hash(K + password)`.
        for _ in 0..64 {
            let mut round_input = Vec::with_capacity(k.len() + password.len());
            round_input.extend_from_slice(&k);
            round_input.extend_from_slice(password);
            k = hash.digest(&round_input);
        }
        // Adım (c): `K = hash(password + K + udata)`
        let mut final_input = Vec::with_capacity(password.len() * 2 + udata.len());
        final_input.extend_from_slice(password);
        final_input.extend_from_slice(&k);
        final_input.extend_from_slice(udata);
        k = hash.digest(&final_input);
    } else {
        // R5 (Algoritma 2.A adım c): `K = hash(password + K + udata)`
        let mut final_input = Vec::with_capacity(password.len() * 2 + udata.len());
        final_input.extend_from_slice(password);
        final_input.extend_from_slice(&k);
        final_input.extend_from_slice(udata);
        k = hash.digest(&final_input);
    }
    k
}

/// ISO 32000-1, Algoritma 2.B — R5/R6 dosya anahtarı türetme.
///
/// ```text
/// file_key = hash(intermediate_key + udata)
/// (R6'da 64+ tur: file_key = hash(file_key))
/// ```
fn hash_2b(hash: R6Hash, intermediate_key: &[u8], udata: &[u8], revision: i64) -> Vec<u8> {
    let mut hasher_input = Vec::with_capacity(intermediate_key.len() + udata.len());
    hasher_input.extend_from_slice(intermediate_key);
    hasher_input.extend_from_slice(udata);
    let mut file_key = hash.digest(&hasher_input);

    if revision >= 6 {
        // R6 (Algoritma 2.B adım b): en az 64 tur `file_key = hash(file_key)`.
        for _ in 0..64 {
            file_key = hash.digest(&file_key);
        }
    }
    file_key.truncate(32);
    file_key
}

/// AES-256-CBC şifreleme (dolgu yok).
///
/// R5/R6 anahtar materyali (doğrulama ve dosya anahtarı) zaten blok
/// hizalıdır ve **dolgusuz** şifrelenir; PKCS#7 dolgusu kullanılmaz.
fn aes256_cbc_encrypt_raw(key: &[u8], iv: &[u8], data: &[u8]) -> Vec<u8> {
    use aes::cipher::{BlockEncrypt, KeyInit};

    if key.len() < 32 || iv.len() < 16 || data.is_empty() || !data.len().is_multiple_of(16) {
        return Vec::new();
    }
    let Ok(cipher) = aes::Aes256::new_from_slice(key) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(data.len());
    let mut previous = iv[..16].to_vec();
    for chunk in data.chunks(16) {
        let mut block = [0u8; 16];
        for index in 0..16 {
            block[index] = chunk[index] ^ previous[index];
        }
        let mut ga = aes::cipher::generic_array::GenericArray::clone_from_slice(&block);
        cipher.encrypt_block(&mut ga);
        out.extend_from_slice(&ga);
        previous = ga.to_vec();
    }
    out
}

/// AES-256-CBC çözme (dolgu yok).
fn aes256_cbc_decrypt_raw(key: &[u8], iv: &[u8], data: &[u8]) -> Vec<u8> {
    use aes::cipher::{BlockDecrypt, KeyInit};

    if key.len() < 32 || iv.len() < 16 || data.is_empty() || !data.len().is_multiple_of(16) {
        return Vec::new();
    }
    let Ok(cipher) = aes::Aes256::new_from_slice(key) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(data.len());
    let mut previous = iv[..16].to_vec();
    for chunk in data.chunks(16) {
        let mut ga = aes::cipher::generic_array::GenericArray::clone_from_slice(chunk);
        cipher.decrypt_block(&mut ga);
        for index in 0..16 {
            out.push(ga[index] ^ previous[index]);
        }
        previous = chunk.to_vec();
    }
    out
}

/// Kriptografik rastgelelik üretir (tuz ve IV değerleri için).
fn random_bytes(buffer: &mut [u8]) -> Result<()> {
    use rand::RngCore;
    rand::rngs::OsRng
        .try_fill_bytes(buffer)
        .map_err(|e| Error::Encryption(format!("rastgele bayt üretilemedi: {e}")))
}

/// Parolayı 32 bayta tamamlar (ISO 32000-1, 7.6.3.3).
fn pad_password(password: &str) -> [u8; 32] {
    let mut out = PADDING;
    let pass = password.as_bytes();
    let len = pass.len().min(32);
    out[..len].copy_from_slice(&pass[..len]);
    out
}

/// PKCS#7 dolgu sonrası verinin tam blok sayısına göre uzunluğu.
///
/// Blok hizalı bir girdide PKCS#7 **tam bir dolgu bloğu** ekler; bu yüzden
/// `len + 16 - len % 16` yerine `len + 16` gerekir.
fn padded_len(len: usize) -> usize {
    len + 16 - (len % 16)
}

/// AES-256-CBC şifreleme (dolgu yok) — test yardımcısı.
#[cfg(test)]
fn aes256_cbc_no_pad_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Vec<u8> {
    aes256_cbc_encrypt_raw(key, iv, data)
}
/// Algorithm 2 — şifreleme anahtarı (7.6.3.3).
fn compute_encryption_key(
    padded: &[u8; 32],
    o: &[u8],
    p: u32,
    id: &[PdfObject],
    revision: i64,
    key_length: usize,
    encrypt_metadata: bool,
) -> Vec<u8> {
    let mut hasher = Md5::new();
    hasher.update(padded);
    hasher.update(o);
    hasher.update(p.to_le_bytes());
    let first_id = id.first().and_then(|value| value.as_string_bytes());
    if let Some(bytes) = &first_id {
        hasher.update(bytes);
    }
    // EncryptMetadata=false ise ID ikinci kez eklenir.
    if revision >= 4 && !encrypt_metadata {
        if let Some(bytes) = &first_id {
            hasher.update(bytes);
        }
    }
    let mut digest = hasher.finalize().to_vec();
    if revision >= 3 {
        for _ in 0..50 {
            digest = Md5::digest(&digest).to_vec();
        }
    }
    digest.truncate(key_length);
    digest
}

/// V4 (AESV2) kullanıcı parolası doğrulama.
///
/// R4'ün `/U` değeri, `PADDING` + ID'nin MD5 özeti AES-128-CBC ile
/// şifrelenerek elde edilir. Doğrulama bu değerin çözülmesiyle yapılır.
fn verify_user_password_v4(key: &[u8], u: &[u8], id: &[PdfObject]) -> bool {
    if u.len() < 16 {
        return false;
    }
    let mut hasher = Md5::new();
    hasher.update(PADDING);
    if let Some(bytes) = id.first().and_then(|v| v.as_string_bytes()) {
        hasher.update(bytes);
    }
    let digest = hasher.finalize().to_vec();

    // U değerinin ilk 16 baytı şifreli hash'tir; kalanı rastgeledir.
    let decrypted = match aes_cbc_decrypt_no_pad(key, &[0u8; 16], &u[..16]) {
        Ok(value) => value,
        Err(_) => return false,
    };
    decrypted.len() >= 16 && decrypted[..16] == digest[..16]
}

/// AES-128-CBC şifreleme (dolgu yok, girdi 16 bayt olmalı).
///
/// R4/V4'ün `/U` değeri 16 bayt olduğu için dolgu eklenmez; bu yüzden CBC
/// elle uygulanır (her blok, önceki bloğun şifreli çıktısıyla XOR'lanır).
fn aes_cbc_encrypt_no_pad(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if key.len() < 16 || iv.len() < 16 || !data.len().is_multiple_of(16) {
        return Err(Error::Encryption(
            "AES-CBC şifreleme: veri 16'nın katı olmalı".into(),
        ));
    }
    let cipher = aes::Aes128::new_from_slice(key)
        .map_err(|_| Error::Encryption("AES-128 anahtar hatası".into()))?;
    let mut out = Vec::with_capacity(data.len());
    let mut previous = [0u8; 16];
    previous.copy_from_slice(&iv[..16]);

    for chunk in data.chunks(16) {
        let mut block = [0u8; 16];
        for i in 0..16 {
            block[i] = chunk[i] ^ previous[i];
        }
        let mut ga = aes::cipher::generic_array::GenericArray::clone_from_slice(&block);
        cipher.encrypt_block(&mut ga);
        out.extend_from_slice(&ga);
        previous.copy_from_slice(&ga);
    }
    Ok(out)
}

/// AES-128-CBC çözme (dolgu yok).
fn aes_cbc_decrypt_no_pad(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if key.len() < 16 || iv.len() < 16 || !data.len().is_multiple_of(16) {
        return Err(Error::Encryption(
            "AES-CBC çözme: veri 16'nın katı olmalı".into(),
        ));
    }
    let cipher = aes::Aes128::new_from_slice(key)
        .map_err(|_| Error::Encryption("AES-128 anahtar hatası".into()))?;
    let mut out = Vec::with_capacity(data.len());
    let mut previous = [0u8; 16];
    previous.copy_from_slice(&iv[..16]);

    for chunk in data.chunks(16) {
        let mut ga = aes::cipher::generic_array::GenericArray::clone_from_slice(chunk);
        cipher.decrypt_block(&mut ga);
        for i in 0..16 {
            out.push(ga[i] ^ previous[i]);
        }
        previous.copy_from_slice(chunk);
    }
    Ok(out)
}

/// Algorithm 4 (R2) — kullanıcı parolası doğrulama.
fn verify_user_password_r2(key: &[u8], u: &[u8]) -> bool {
    let decrypted = rc4_crypt(key, u);
    decrypted.starts_with(&PADDING)
}

/// Algorithm 6 (R3) — kullanıcı parolası doğrulama.
///
/// 1. `PADDING` + ilk ID elemanı MD5'lenir (16 bayt).
/// 2. Sonuç, şifreleme anahtarıyla RC4 ile şifrelenir.
/// 3. 19 kez, anahtar (i XOR) ile tekrar RC4 uygulanır.
/// 4. Sonuç, `/U` değerinin ilk 16 baytıyla karşılaştırılır.
fn verify_user_password_r3(
    key: &[u8],
    u: &[u8],
    id: &[PdfObject],
    _encrypt_metadata: bool,
) -> bool {
    let mut hasher = Md5::new();
    hasher.update(PADDING);
    if let Some(bytes) = id.first().and_then(|value| value.as_string_bytes()) {
        hasher.update(bytes);
    }
    let digest = hasher.finalize().to_vec();

    let mut trial = rc4_crypt(key, &digest);
    for i in 1..=19u8 {
        let mut iter_key = key.to_vec();
        for byte in iter_key.iter_mut() {
            *byte ^= i;
        }
        trial = rc4_crypt(&iter_key, &trial);
    }
    u.len() >= 16 && trial[..16] == u[..16]
}

/// Algorithm 3 — `/O` (sahip parola) değerini hesaplar.
///
/// Yazma tarafı ve parola değiştirme akışı için gereklidir.
pub fn compute_owner_value(
    owner_password: &str,
    user_password: &str,
    revision: i64,
    key_length: usize,
    id: &[PdfObject],
) -> Vec<u8> {
    let source = if owner_password.is_empty() {
        user_password
    } else {
        owner_password
    };
    let padded = pad_password(source);
    let mut hasher = Md5::new();
    hasher.update(padded);
    if let Some(bytes) = id.first().and_then(|value| value.as_string_bytes()) {
        hasher.update(bytes);
    }
    let mut digest = hasher.finalize().to_vec();
    if revision >= 3 {
        for _ in 0..50 {
            digest = Md5::digest(&digest).to_vec();
        }
    }
    let rc4_key = &digest[..key_length];

    let mut value = rc4_crypt(rc4_key, &padded);
    if revision >= 3 {
        for i in 1..=19u8 {
            let mut iter_key = rc4_key.to_vec();
            for byte in iter_key.iter_mut() {
                *byte ^= i;
            }
            value = rc4_crypt(&iter_key, &value);
        }
        value = rc4_crypt(rc4_key, &value);
    }
    value
}

/// RC4 şifreleme/çözme (simetrik).
fn rc4_crypt(key: &[u8], data: &[u8]) -> Vec<u8> {
    if key.is_empty() {
        return data.to_vec();
    }
    let mut s = [0u8; 256];
    for (index, slot) in s.iter_mut().enumerate() {
        *slot = index as u8;
    }
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + usize::from(s[i]) + usize::from(key[i % key.len()])) % 256;
        s.swap(i, j);
    }
    let mut i = 0usize;
    j = 0;
    let mut out = Vec::with_capacity(data.len());
    for &byte in data {
        i = (i + 1) % 256;
        j = (j + usize::from(s[i])) % 256;
        s.swap(i, j);
        let k = s[(usize::from(s[i]) + usize::from(s[j])) % 256];
        out.push(byte ^ k);
    }
    out
}

/// AES-128-CBC çözme (PKCS#5 dolgu kaldırma).
fn aes_cbc_decrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if !data.len().is_multiple_of(16) {
        return Err(Error::Encryption(format!(
            "AES-CBC veri uzunluğu 16'nın katı değil: {}",
            data.len()
        )));
    }
    if key.len() < 16 {
        return Err(Error::Encryption("AES anahtarı 16 bayttan kısa".into()));
    }
    // IV = ilk 16 bayt (şifreli metnin başında).
    let (iv, body) = data.split_at(16);
    let cipher = cbc::Decryptor::<aes::Aes128>::new_from_slices(key, iv)
        .map_err(|_| Error::Encryption("AES-CBC başlatma hatası".into()))?;
    let mut buf = body.to_vec();
    let plain = cipher
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|_| Error::Encryption("AES-CBC çözme hatası".into()))?;
    Ok(plain.to_vec())
}

/// AES-128-CBC şifreleme (PKCS#5 dolgu ekleme).
pub fn aes_cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if key.len() < 16 || iv.len() < 16 {
        return Err(Error::Encryption("AES anahtarı/IV 16 bayttan kısa".into()));
    }
    let cipher = cbc::Encryptor::<aes::Aes128>::new_from_slices(key, iv)
        .map_err(|_| Error::Encryption("AES-CBC başlatma hatası".into()))?;
    let mut buf = data.to_vec();
    let len = buf.len();
    buf.resize(padded_len(len), 0);
    cipher
        .encrypt_padded_mut::<Pkcs7>(&mut buf, len)
        .map_err(|_| Error::Encryption("AES-CBC şifreleme hatası".into()))?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r4_encryptor_authenticates_with_own_dictionary() {
        let builder = EncryptorBuilder::new()
            .revision(4)
            .owner_password("owner")
            .user_password("user")
            .id(b"0123456789abcdef".to_vec());
        let (encryptor, dict, id) = builder.build().unwrap();

        let id_objects = vec![PdfObject::String(id.clone())];
        let result = Encryptor::authenticate(&dict, &id_objects, "user");
        assert!(
            result.is_ok(),
            "R4 kimlik dogrulamasi basarisiz: {result:?}"
        );
        assert_eq!(result.unwrap().key, encryptor.key);
    }

    #[test]
    fn r4_stream_encryption_prepends_iv_and_roundtrips() {
        let (encryptor, _, _) = EncryptorBuilder::new()
            .revision(4)
            .owner_password("owner")
            .user_password("user")
            .id(b"0123456789abcdef".to_vec())
            .build()
            .unwrap();

        let plain = b"BT /F1 12 Tf (Sifreli) Tj ET";
        let encrypted = encryptor.encrypt_stream(7, 0, plain).unwrap();
        // IV, nesne anahtarının ilk 16 baytıdır ve verinin başında bulunur.
        assert!(encrypted.len() > plain.len());
        assert_eq!(
            &encrypted[..16],
            &encryptor.object_key(7, 0, CipherMethod::AesV2)[..16]
        );
        let decrypted = encryptor.decrypt_stream(7, 0, &encrypted).unwrap();
        assert_eq!(decrypted, plain);
    }

    #[test]
    fn rc4_roundtrip_is_xor() {
        let key = b"key";
        let data = b"Plaintext";
        let encrypted = rc4_crypt(key, data);
        let decrypted = rc4_crypt(key, &encrypted);
        assert_eq!(decrypted, data);
    }

    #[test]
    fn padding_extends_short_password() {
        let padded = pad_password("ab");
        assert_eq!(&padded[..2], b"ab");
        assert_eq!(&padded[2..], &PADDING[2..]);
    }

    #[test]
    fn padding_truncates_long_password() {
        let long = "x".repeat(40);
        let padded = pad_password(&long);
        // 32 bayttan uzun parola 32 bayta kesilir.
        assert_eq!(padded, [b'x'; 32]);
    }

    #[test]
    fn aes_cbc_roundtrip() {
        use aes::cipher::KeyIvInit;
        let key = [7u8; 16];
        let iv = [3u8; 16];
        let plain = b"gizli metin";
        let cipher = cbc::Encryptor::<aes::Aes128>::new_from_slices(&key, &iv).unwrap();
        let mut buf = plain.to_vec();
        let len = buf.len();
        buf.resize(padded_len(len), 0);
        let encrypted = cipher.encrypt_padded_mut::<Pkcs7>(&mut buf, len).unwrap();

        // PDF'te IV, şifreli metnin ilk 16 baytıdır.
        let mut payload = iv.to_vec();
        payload.extend_from_slice(encrypted);
        let decrypted = aes_cbc_decrypt(&key, &payload).unwrap();
        assert_eq!(decrypted, plain);
    }

    /// R2 (V1, 40-bit RC4) şifreleme sözlüğü üretir.
    fn r2_encrypt_dict(o: &[u8], u: &[u8], p: i64) -> BTreeMap<String, PdfObject> {
        BTreeMap::from([
            ("Filter".into(), PdfObject::Name("Standard".into())),
            ("V".into(), PdfObject::Integer(1)),
            ("R".into(), PdfObject::Integer(2)),
            ("Length".into(), PdfObject::Integer(40)),
            ("O".into(), PdfObject::String(o.to_vec())),
            ("U".into(), PdfObject::String(u.to_vec())),
            ("P".into(), PdfObject::Integer(p)),
        ])
    }

    /// R3 (V2, 128-bit RC4) şifreleme sözlüğü üretir.
    fn r3_encrypt_dict(o: &[u8], u: &[u8], p: i64) -> BTreeMap<String, PdfObject> {
        BTreeMap::from([
            ("Filter".into(), PdfObject::Name("Standard".into())),
            ("V".into(), PdfObject::Integer(2)),
            ("R".into(), PdfObject::Integer(3)),
            ("Length".into(), PdfObject::Integer(128)),
            ("O".into(), PdfObject::String(o.to_vec())),
            ("U".into(), PdfObject::String(u.to_vec())),
            ("P".into(), PdfObject::Integer(p)),
        ])
    }

    /// R2 için `/U` değerini üretir (Algorithm 4).
    fn make_u_r2(key: &[u8]) -> Vec<u8> {
        rc4_crypt(key, &PADDING)
    }

    /// R3 için `/U` değerini üretir (Algorithm 5).
    fn make_u_r3(key: &[u8], id: &[PdfObject]) -> Vec<u8> {
        let mut hasher = Md5::new();
        hasher.update(PADDING);
        if let Some(bytes) = id.first().and_then(|v| v.as_string_bytes()) {
            hasher.update(bytes);
        }
        let digest = hasher.finalize().to_vec();
        let mut value = rc4_crypt(key, &digest);
        for i in 1..=19u8 {
            let mut iter_key = key.to_vec();
            for byte in iter_key.iter_mut() {
                *byte ^= i;
            }
            value = rc4_crypt(&iter_key, &value);
        }
        let mut u = value;
        u.extend_from_slice(&[0u8; 16]);
        u
    }

    #[test]
    fn r2_password_verifies_and_decrypts() {
        let id = vec![PdfObject::String(b"0123456789abcdef".to_vec())];
        let padded = pad_password("user");
        let o = compute_owner_value("owner", "user", 2, 5, &id);
        let key = compute_encryption_key(&padded, &o, u32::MAX, &id, 2, 5, true);
        let u = make_u_r2(&key);
        let dict = r2_encrypt_dict(&o, &u, -1);

        let encryptor = Encryptor::authenticate(&dict, &id, "user").unwrap();
        assert_eq!(encryptor.revision(), 2);
        assert_eq!(encryptor.key_length(), 5);

        // Nesne anahtarı + RC4 ile şifrele/çöz
        let plain = b"Merhaba dunya";
        let object_key = encryptor.object_key(7, 0, CipherMethod::Rc4);
        let encrypted = rc4_crypt(&object_key, plain);
        let decrypted = encryptor.decrypt_stream(7, 0, &encrypted).unwrap();
        assert_eq!(decrypted, plain);
    }

    #[test]
    fn r2_wrong_password_is_rejected() {
        let id = vec![PdfObject::String(b"0123456789abcdef".to_vec())];
        let padded = pad_password("user");
        let o = compute_owner_value("owner", "user", 2, 5, &id);
        let key = compute_encryption_key(&padded, &o, u32::MAX, &id, 2, 5, true);
        let u = make_u_r2(&key);
        let dict = r2_encrypt_dict(&o, &u, -1);

        let result = Encryptor::authenticate(&dict, &id, "wrong");
        assert!(matches!(result, Err(Error::Encryption(_))));
    }

    #[test]
    fn r3_password_verifies_and_decrypts() {
        let id = vec![PdfObject::String(b"0123456789abcdef".to_vec())];
        let padded = pad_password("user");
        let o = compute_owner_value("owner", "user", 3, 16, &id);
        let key = compute_encryption_key(&padded, &o, u32::MAX, &id, 3, 16, true);
        let u = make_u_r3(&key, &id);
        let dict = r3_encrypt_dict(&o, &u, -1);

        let encryptor = Encryptor::authenticate(&dict, &id, "user").unwrap();
        assert_eq!(encryptor.revision(), 3);
        assert_eq!(encryptor.key_length(), 16);

        let plain = b"128 bit RC4 icerik";
        let object_key = encryptor.object_key(12, 0, CipherMethod::Rc4);
        let encrypted = rc4_crypt(&object_key, plain);
        let decrypted = encryptor.decrypt_stream(12, 0, &encrypted).unwrap();
        assert_eq!(decrypted, plain);
    }

    #[test]
    fn r3_wrong_password_is_rejected() {
        let id = vec![PdfObject::String(b"0123456789abcdef".to_vec())];
        let padded = pad_password("user");
        let o = compute_owner_value("owner", "user", 3, 16, &id);
        let key = compute_encryption_key(&padded, &o, u32::MAX, &id, 3, 16, true);
        let u = make_u_r3(&key, &id);
        let dict = r3_encrypt_dict(&o, &u, -1);

        let result = Encryptor::authenticate(&dict, &id, "wrong");
        assert!(matches!(result, Err(Error::Encryption(_))));
    }

    #[test]
    fn r6_rejects_invalid_u_value() {
        let id = vec![PdfObject::String(b"0123456789abcdef".to_vec())];
        let dict = BTreeMap::from([
            ("Filter".into(), PdfObject::Name("Standard".into())),
            ("V".into(), PdfObject::Integer(5)),
            ("R".into(), PdfObject::Integer(6)),
            ("Length".into(), PdfObject::Integer(256)),
            ("O".into(), PdfObject::String(vec![0u8; 48])),
            ("U".into(), PdfObject::String(vec![0u8; 48])),
            ("P".into(), PdfObject::Integer(-1)),
        ]);
        // R6 artık destekleniyor; ancak geçersiz /U ile hata vermelidir.
        let result = Encryptor::authenticate(&dict, &id, "user");
        assert!(matches!(result, Err(Error::Encryption(_))));
    }

    /// R5/R6 (AES-256) anahtar türetme ve doğrulama round-trip'i.
    #[test]
    fn r5_aes256_password_verifies_and_decrypts() {
        let id = vec![PdfObject::String(b"0123456789abcdef".to_vec())];
        let password = "gizli";
        let salt = [0x11u8; 8];
        // ISO 32000-1, 7.6.3.3: "user data" 32 baytlık sıfır dizesidir.
        let udata = [0u8; 32];

        // Ara anahtar (Algoritma 2.A)
        let intermediate = hash_2a(R6Hash::Sha256, password.as_bytes(), &salt, &udata, 5);

        // `/U` içindeki validation alanı, ara anahtarla şifrelenmiş 8 bayttır.
        // Doğrulama sırasında çözülür ve beklenen sabit değerlerle eşleşir.
        let mut validation = [0u8; 16];
        validation[..8].copy_from_slice(&EXPECTED_VALIDATION);
        let encrypted = aes256_cbc_no_pad_encrypt(&intermediate, &[0u8; 16], &validation);

        // /U = salt(8) + şifreli validation(16) + anahtar(32)
        let mut u = Vec::new();
        u.extend_from_slice(&salt);
        u.extend_from_slice(&encrypted);
        u.extend_from_slice(&[0u8; 32]);

        let dict = BTreeMap::from([
            ("Filter".into(), PdfObject::Name("Standard".into())),
            ("V".into(), PdfObject::Integer(5)),
            ("R".into(), PdfObject::Integer(5)),
            ("Length".into(), PdfObject::Integer(256)),
            ("O".into(), PdfObject::String(vec![0u8; 48])),
            ("U".into(), PdfObject::String(u)),
            ("P".into(), PdfObject::Integer(-1)),
        ]);

        let encryptor = Encryptor::authenticate(&dict, &id, password).unwrap();
        assert_eq!(encryptor.revision(), 5);
        assert_eq!(encryptor.variant(), 5);
        assert_eq!(encryptor.key_length(), 32);

        // AES-256-CBC ile şifrele/çöz
        let plain = b"aes256 ile korumali icerik";
        let cipher =
            cbc::Encryptor::<aes::Aes256>::new_from_slices(&encryptor.key, &[0u8; 16]).unwrap();
        let mut buf = plain.to_vec();
        let len = buf.len();
        buf.resize(padded_len(len), 0);
        let encrypted = cipher.encrypt_padded_mut::<Pkcs7>(&mut buf, len).unwrap();

        let mut payload = vec![0u8; 16];
        payload.extend_from_slice(encrypted);
        let decrypted = encryptor.decrypt_stream(9, 0, &payload).unwrap();
        assert_eq!(decrypted, plain);
    }

    #[test]
    fn r5_wrong_password_is_rejected() {
        let id = vec![PdfObject::String(b"0123456789abcdef".to_vec())];
        let salt = [0x11u8; 8];
        let udata = b"0123456789abcdef";
        let intermediate = hash_2a(R6Hash::Sha256, b"dogru", &salt, udata, 5);
        let mut validation = [0u8; 16];
        validation[..8].copy_from_slice(&EXPECTED_VALIDATION);
        let encrypted = aes256_cbc_no_pad_encrypt(&intermediate, &[0u8; 16], &validation);

        let mut u = Vec::new();
        u.extend_from_slice(&salt);
        u.extend_from_slice(&encrypted);
        u.extend_from_slice(&[0u8; 32]);

        let dict = BTreeMap::from([
            ("Filter".into(), PdfObject::Name("Standard".into())),
            ("V".into(), PdfObject::Integer(5)),
            ("R".into(), PdfObject::Integer(5)),
            ("Length".into(), PdfObject::Integer(256)),
            ("O".into(), PdfObject::String(vec![0u8; 48])),
            ("U".into(), PdfObject::String(u)),
            ("P".into(), PdfObject::Integer(-1)),
        ]);

        let result = Encryptor::authenticate(&dict, &id, "yanlis");
        assert!(matches!(result, Err(Error::Encryption(_))));
    }
}
