//! PDF nesne modeli.
//!
//! ISO 32000-1, Bölüm 7.3'te tanımlanan sekiz temel nesne tipini ve belirteci
//! (reference) temsil eden dokuzuncu tipi modeller.

use std::collections::BTreeMap;

/// Tek bir PDF nesnesi.
///
/// Varyantlar standardın 7.3.1 (null), 7.3.2 (boolean), 7.3.3 (sayı),
/// 7.3.4 (dize), 7.3.5 (isim), 7.3.6 (dizi), 7.3.7 (sözlük), 7.3.8 (stream)
/// ve 7.3.9 (referans) maddelerine karşılık gelir.
#[derive(Debug, Clone, PartialEq)]
pub enum PdfObject {
    /// `null` anahtar kelimesi.
    Null,

    /// `true` / `false`.
    Boolean(bool),

    /// Tamsayı değişme (PDF gerçek sayılar da temsil edebilir).
    Integer(i64),

    /// Gerçek (kayan nokta) sayı.
    Real(f64),

    /// Dize. Belirteç dizisini olduğu gibi saklar; UTF-16 ve UTF-8 ayrımı
    /// üst katmanlarda yapılır. Literal dize ve onaltılık dize ayrımı yoktur,
    /// ikisi de çıktı baytları olarak saklanır.
    String(Vec<u8>),

    /// `/Name` gösterimi; eğik çizgi öneki dahil değildir.
    Name(String),

    /// Sıralı dizi (array).
    Array(Vec<PdfObject>),

    /// Sözlük (dictionary). Anahtarlar nihai sürümde sırasız olduğundan
    /// `BTreeMap` ile saklar; sıralı numaralama daha kararlı.
    Dictionary(BTreeMap<String, PdfObject>),

    /// Stream: önce sözlüğü, sonra ham bayt içeriği gelir.
    Stream(PdfStream),

    /// Dolaylı nesneye referans: `<obj_num> <gen_num> R`.
    Reference(u32, u16),
}

/// Stream nesnesi: `dict` anahtar/çağrı tablosu, `data` ise birleşik içerik.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfStream {
    /// Stream kelimesinden önceki sözlük.
    pub dict: BTreeMap<String, PdfObject>,

    /// Stream kelimesinden sonraki ham bayt verisi.
    pub data: Vec<u8>,
}

impl PdfObject {
    /// Gönderilen nesne bir sözlükse referansı döndürür.
    pub fn as_dict(&self) -> Option<&BTreeMap<String, PdfObject>> {
        match self {
            PdfObject::Dictionary(map) => Some(map),
            PdfObject::Stream(stream) => Some(&stream.dict),
            _ => None,
        }
    }

    /// Gönderilen nesne bir tamsayıysa `Some(i64)` döner.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            PdfObject::Integer(i) => Some(*i),
            _ => None,
        }
    }

    /// Gönderilen nesne gerçek sayıysa `Some(f64)` döner.
    pub fn as_real(&self) -> Option<f64> {
        match self {
            PdfObject::Real(f) => Some(*f),
            PdfObject::Integer(i) => Some(*i as f64),
            _ => None,
        }
    }

    /// Gönderilen nesne dizeyse bayt içeriğini döner.
    pub fn as_string_bytes(&self) -> Option<&[u8]> {
        match self {
            PdfObject::String(bytes) => Some(bytes.as_slice()),
            _ => None,
        }
    }

    /// Gönderilen nesne boolean ise değeri döner.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            PdfObject::Boolean(value) => Some(*value),
            _ => None,
        }
    }

    /// Gönderilen nesne isimse `Some(&str)` döner.
    pub fn as_name(&self) -> Option<&str> {
        match self {
            PdfObject::Name(name) => Some(name.as_str()),
            _ => None,
        }
    }

    /// Gönderilen nesne dizi ise dilimi döner.
    pub fn as_array(&self) -> Option<&[PdfObject]> {
        match self {
            PdfObject::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    /// Gönderilen nesne stream ise `Some(&PdfStream)` döner.
    pub fn as_stream(&self) -> Option<&PdfStream> {
        match self {
            PdfObject::Stream(stream) => Some(stream),
            _ => None,
        }
    }

    /// Gönderilen nesne dolaylı referans ise `(obj_num, gen)` çiftini döner.
    pub fn as_reference(&self) -> Option<(u32, u16)> {
        match self {
            PdfObject::Reference(obj_num, gen) => Some((*obj_num, *gen)),
            _ => None,
        }
    }

    /// Sözlük içinde verilen anahtarı ara ve referansıyla birlikte döndürür.
    pub fn get(&self, key: &str) -> Option<&PdfObject> {
        self.as_dict().and_then(|dict| dict.get(key))
    }

    /// Nesne bir sözlük ise ve `Type` alanı belirtilen isimse `true` döner.
    pub fn is_type(&self, type_name: &str) -> bool {
        self.get("Type")
            .and_then(|t| t.as_name())
            .is_some_and(|t| t == type_name)
    }
}
