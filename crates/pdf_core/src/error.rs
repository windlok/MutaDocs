//! PDF işleme sırasında karşılaşılan hatalar için merkezi tip.
//!
//! Tüm crate modülleri [`Error`] üzerinden hata üretir; bu sayede çağıran
//! taraf tek bir tip üzerinden `match` edebilir ve `?` operatörünü rahatça
//! kullanabilir.

use thiserror::Error;

/// PDF çekirdeğinin standart hata tipi.
#[derive(Debug, Error)]
pub enum Error {
    /// Giriş verisi beklenen belirtece ulaşmadan bitti.
    #[error("beklenmeyen giriş sonu")]
    Eof,

    /// PDF sözdiziminde geçersiz bir bayt bulundu.
    #[error("beklenmeyen bayt: {0:#04x}")]
    UnexpectedByte(u8),

    /// Bağlama uygun olmayan belirteç (ör. açık `<<` dizisinde isim dışı anahtar).
    #[error("beklenmeyen belirteç")]
    UnexpectedToken,

    /// Sözlük gövdesinde isim (anahtar) bekleniyordu.
    #[error("sözlükte isim bekleniyordu")]
    ExpectedName,

    /// Gövdeli dize (literal string) kapatılmadan sona erdi.
    #[error("kapatılmamış dize")]
    UnterminatedString,

    /// Onaltılık dize (hex string) kapatılmadan sona erdi.
    #[error("kapatılmamış onaltılık dize")]
    UnterminatedHexString,

    /// Sayısal olmayan bir belirteç sayı olarak ayrıştırılmaya çalışıldı.
    #[error("geçersiz sayı")]
    InvalidNumber,

    /// XRef tablosu/stream geçersiz biçimde.
    #[error("geçersiz xref: {0}")]
    InvalidXref(String),

    /// PDF dosya başlığı veya sonlandırıcısı geçersiz.
    #[error("geçersiz PDF: {0}")]
    InvalidPdf(String),

    /// XRef içinde gösterilen dolaylı nesne dosyada bulunamadı.
    #[error("nesne bulunamadı: {0} {1} R")]
    ObjectNotFound(u32, u16),

    /// Şifreli belge desteklenmiyor veya parola yanlış.
    #[error("şifreli PDF: {0}")]
    Encryption(String),

    /// Stream filtresi çözülemedi.
    #[error("filtre hatası: {0}")]
    FilterDecode(String),

    /// Desteklenmeyen stream filtresi.
    #[error("desteklenmeyen filtre: {0}")]
    UnsupportedFilter(String),

    /// Belge düzeyinde planlanmamış sorun.
    #[error("{0}")]
    Other(String),

    /// Düz G/Ç hatası (dosya okuma vb.).
    #[error("g/ç hatası: {0}")]
    Io(#[from] std::io::Error),
}

/// Crate içi kısayol sonuç tipi.
pub type Result<T> = std::result::Result<T, Error>;
