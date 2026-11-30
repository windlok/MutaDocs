//! PDF Stream Filter modülü (ISO 32000-1, Bölüm 7.4.2).
//!
//! PDF akışlarının sıkıştırma kodlarını çözer.
//!
//! | Filtre | Durum |
//! |--------|-------|
//! | `FlateDecode` | ✅ tam |
//! | `LZWDecode` | ✅ tam (`/EarlyChange` destekli) |
//! | `ASCIIHexDecode` | ✅ tam |
//! | `ASCII85Decode` | ✅ tam |
//! | `RunLengthDecode` | ✅ tam |
//! | `DCTDecode` (JPEG) | ✅ tam (`jpeg-decoder`) |
//! | `CCITTFaxDecode` | ✅ G3 1D / G3 2D / G4 |
//! | `JPXDecode` (JPEG 2000) | ✅ tam (OpenJPEG; native hedefler) |
//! | `JBIG2Decode` | ✅ tam (1 bpc; `/JBIG2Globals` destekli) |
//! | `CryptDecode` | ⚠️ doğrudan filtre olarak desteklenmez; `Document` katmanında `/Encrypt` + `/CF` ile çözülür |
//!
//! PNG ve TIFF tahmin (predictor) algoritmaları `/DecodeParms` üzerinden
//! uygulanır.
//!
//! Kullanım:
//! ```rust,ignore
//! use pdf_core::filters::Filter;
//! let data: &[u8] = b"some compressed data";
//! let decoded = Filter::FlateDecode.decode(data).unwrap();
//! ```

use crate::error::{Error, Result};
use crate::object::PdfObject;
use std::collections::BTreeMap;

/// PDF `/DecodeParms` parametreleri.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeParams {
    pub predictor: u32,
    pub colors: u32,
    pub bits_per_component: u32,
    pub columns: u32,
    pub early_change: u32,
    /// CCITTFaxDecode `/K` (0 = G3 1D, >0 = G3 2D, <0 = G4).
    pub k: i32,
    /// CCITTFaxDecode satır sayısı (`0` = akış sonuna kadar).
    pub rows: u32,
    pub black_is_1: bool,
    pub end_of_line: bool,
    pub encoded_byte_align: bool,
    pub end_of_block: bool,
    /// CryptDecode için crypt filter adı (`/DecodeParms /Name`).
    pub name: Option<String>,
    /// JBIG2Decode için global segment verisi (`/JBIG2Globals` akışı).
    pub jbig2_globals: Option<Vec<u8>>,
}

impl Default for DecodeParams {
    fn default() -> Self {
        Self {
            predictor: 1,
            colors: 1,
            bits_per_component: 8,
            columns: 0,
            early_change: 1,
            k: 0,
            rows: 0,
            black_is_1: false,
            end_of_line: false,
            encoded_byte_align: false,
            end_of_block: true,
            name: None,
            jbig2_globals: None,
        }
    }
}

impl DecodeParams {
    /// PDF `/DecodeParms` sözlüğünden parametre üretir.
    pub fn from_dict(dict: &BTreeMap<String, PdfObject>) -> Self {
        let mut params = Self::default();
        if let Some(value) = dict.get("Predictor").and_then(PdfObject::as_int) {
            params.predictor = value as u32;
        }
        if let Some(value) = dict.get("Colors").and_then(PdfObject::as_int) {
            params.colors = value as u32;
        }
        if let Some(value) = dict.get("BitsPerComponent").and_then(PdfObject::as_int) {
            params.bits_per_component = value as u32;
        }
        if let Some(value) = dict.get("Columns").and_then(PdfObject::as_int) {
            params.columns = value as u32;
        }
        if let Some(value) = dict.get("EarlyChange").and_then(PdfObject::as_int) {
            params.early_change = value as u32;
        }
        if let Some(value) = dict.get("K").and_then(PdfObject::as_int) {
            params.k = value as i32;
        }
        if let Some(value) = dict.get("Rows").and_then(PdfObject::as_int) {
            params.rows = value as u32;
        }
        if let Some(value) = dict.get("BlackIs1").and_then(PdfObject::as_bool) {
            params.black_is_1 = value;
        }
        if let Some(value) = dict.get("EndOfLine").and_then(PdfObject::as_bool) {
            params.end_of_line = value;
        }
        if let Some(value) = dict.get("EncodedByteAlign").and_then(PdfObject::as_bool) {
            params.encoded_byte_align = value;
        }
        if let Some(value) = dict.get("EndOfBlock").and_then(PdfObject::as_bool) {
            params.end_of_block = value;
        }
        if let Some(value) = dict.get("Name").and_then(PdfObject::as_name) {
            params.name = Some(value.to_string());
        }
        params
    }
}

/// PDF stream filter türleri (7.4.2 Tablosu).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    /// Zlib sıkıştırması (en yaygın).
    FlateDecode,
    /// ASCIIHexDecode — hex metni ikili veriye çevirir.
    ASCIIHexDecode,
    /// ASCII85Decode — base85 metni ikili veriye çevirir.
    ASCII85Decode,
    /// RunLengthDecode — basit run-length sıkıştırması.
    RunLengthDecode,
    /// LZWDecode — Lempel-Ziv-Welch.
    LZWDecode,
    /// DCTDecode — JPEG.
    DCTDecode,
    /// JPXDecode — JPEG 2000.
    JPXDecode,
    /// CCITTFaxDecode — CCITT Group 3/4.
    CCITTFaxDecode,
    /// JBIG2Decode — JBIG2 (ikili görüntü).
    JBIG2Decode,
    /// CryptDecode — akış içi şifre çözme belge katmanında yapılır.
    CryptDecode,
    /// Diğer / bilinmeyen filtre.
    Other(String),
}

impl Filter {
    /// Anahtar adından `Filter` türü üretir.
    pub fn from_name(name: &str) -> Self {
        match name {
            "FlateDecode" => Filter::FlateDecode,
            "ASCIIHexDecode" => Filter::ASCIIHexDecode,
            "ASCII85Decode" => Filter::ASCII85Decode,
            "RunLengthDecode" => Filter::RunLengthDecode,
            "LZWDecode" => Filter::LZWDecode,
            "DCTDecode" => Filter::DCTDecode,
            "JPXDecode" => Filter::JPXDecode,
            "CCITTFaxDecode" => Filter::CCITTFaxDecode,
            "JBIG2Decode" => Filter::JBIG2Decode,
            "CryptDecode" => Filter::CryptDecode,
            other => Filter::Other(other.to_string()),
        }
    }

    /// Ham baytları çözer. Çoklu filtreler sırayla uygulanır (`/Filter [FlateDecode ASCIIHexDecode]`).
    pub fn decode(&self, data: &[u8]) -> Result<Vec<u8>> {
        self.decode_with_params(data, None)
    }

    /// Ham baytları filtre ve isteğe bağlı `/DecodeParms` ile çözer.
    pub fn decode_with_params(
        &self,
        data: &[u8],
        params: Option<&DecodeParams>,
    ) -> Result<Vec<u8>> {
        let decoded = match self {
            Filter::FlateDecode => flate_decode(data),
            Filter::ASCIIHexDecode => ascii_hex_decode(data),
            Filter::ASCII85Decode => ascii_85_decode(data),
            Filter::RunLengthDecode => run_length_decode(data),
            Filter::LZWDecode => lzw_decode(data, params),
            Filter::DCTDecode => dct_decode(data),
            Filter::JPXDecode => jpx_decode(data),
            Filter::CCITTFaxDecode => {
                let params = params.cloned().unwrap_or_default();
                crate::filters::ccitt::ccitt_fax_decode(data, &params)
            }
            Filter::JBIG2Decode => {
                let params = params.cloned().unwrap_or_default();
                jbig2_decode(data, params.jbig2_globals.as_deref())
            }
            Filter::CryptDecode => Err(Error::UnsupportedFilter(
                "CryptDecode: doğrudan decode için decode_crypt kullanın".into(),
            )),
            Filter::Other(name) => Err(Error::UnsupportedFilter(format!(
                "desteklenmeyen filtre: {name}"
            ))),
        }?;
        apply_predictor(decoded, params)
    }

    /// Tek bir filtreyi çözer; `CryptDecode` için `decrypt` geri çağrısını kullanır.
    pub fn decode_crypt(
        &self,
        data: &[u8],
        params: Option<&DecodeParams>,
        decrypt: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        if matches!(self, Filter::CryptDecode) {
            let decoded = decrypt(data)?;
            return apply_predictor(decoded, params);
        }
        self.decode_with_params(data, params)
    }

    /// Birden fazla filtreyi ters sırayla ve parametreleriyle uygular.
    pub fn decode_chain_with_params(
        data: &[u8],
        filters: &[Filter],
        params: &[Option<DecodeParams>],
    ) -> Result<Vec<u8>> {
        if params.len() != filters.len() {
            return Err(Error::Other(
                "DecodeParms ve Filter uzunlukları uyuşmuyor".into(),
            ));
        }
        let mut out = data.to_vec();
        for (index, filter) in filters.iter().enumerate().rev() {
            out = filter.decode_with_params(&out, params[index].as_ref())?;
        }
        Ok(out)
    }

    /// Birden fazla filtreyi ters sırayla uygular.
    pub fn decode_chain(data: &[u8], filters: &[Filter]) -> Result<Vec<u8>> {
        Self::decode_chain_with_params(data, filters, &vec![None; filters.len()])
    }

    /// `CryptDecode` içeren bir filtre zincirini çözer.
    ///
    /// Şifre çözme anahtarı filtre katmanında bulunmadığından `decrypt`
    /// geri çağrısı belge/şifreleme katmanı tarafından sağlanır. Diğer
    /// filtreler normal şekilde uygulanır.
    pub fn decode_chain_with_crypt(
        data: &[u8],
        filters: &[Filter],
        params: &[Option<DecodeParams>],
        decrypt: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        if params.len() != filters.len() {
            return Err(Error::Other(
                "DecodeParms ve Filter uzunlukları uyuşmuyor".into(),
            ));
        }
        let mut out = data.to_vec();
        for (index, filter) in filters.iter().enumerate().rev() {
            out = if matches!(filter, Filter::CryptDecode) {
                decrypt(&out)?
            } else {
                filter.decode_with_params(&out, params[index].as_ref())?
            };
        }
        Ok(out)
    }
}

/// JPEG (DCTDecode) akışını ham piksel baytlarına çözer.
fn dct_decode(data: &[u8]) -> Result<Vec<u8>> {
    let mut decoder = jpeg_decoder::Decoder::new(data);
    // Çözülmüş tampon boyutu sınırlanır: küçük bir JPEG, dev bir tampon
    // talep edebilir (bellek tükenmesi koruması).
    decoder.set_max_decoding_buffer_size(MAX_DECODED_BYTES);
    let pixels = decoder
        .decode()
        .map_err(|e| Error::FilterDecode(format!("JPEG decode: {e}")))?;
    let info = decoder
        .info()
        .ok_or_else(|| Error::FilterDecode("JPEG başlığı okunamadı".into()))?;
    let expected = (info.width as usize)
        .checked_mul(info.height as usize)
        .and_then(|count| count.checked_mul(info.pixel_format.pixel_bytes()))
        .ok_or_else(|| Error::FilterDecode("JPEG boyut taşması".into()))?;
    if pixels.len() != expected {
        return Err(Error::FilterDecode(format!(
            "JPEG piksel boyutu uyuşmuyor: beklenen {expected}, alınan {}",
            pixels.len()
        )));
    }
    Ok(pixels)
}

/// JPEG 2000 (JPXDecode) akışını ham piksel baytlarına çözer.
///
/// ISO 32000-1, 7.4.6: çözülen veri, görüntü sözlüğündeki `/ColorSpace`,
/// `/BitsPerComponent`, `/Width` ve `/Height` ile tanımlanan ham bileşen
/// verisidir. Bu nedenle bileşenler sırayla (interleaved) ve 8 bit
/// çözünürlükte üretilir.
///
/// Alfaya kanal varsa atlanır: PDF'te saydamlık `/SMask` ile ayrı bir görüntü
/// olarak taşınır, ana görüntünün renk bileşenleri kullanılır.
///
/// wasm32 hedefinde C tabanlı OpenJPEG bağımlılığı derlenemediği için bu
/// filtre çözülemez ve hata döndürür.
#[cfg(not(target_arch = "wasm32"))]
fn jpx_decode(data: &[u8]) -> Result<Vec<u8>> {
    // Çözücü görüntüyü çözülmeden önce boyut kontrolü: OpenJPEG bileşen
    // tamponlarını `width * height * components` boyutunda ayırır.
    if let Some((width, height)) = jpx_dimensions(data) {
        let pixels = (width as u64).saturating_mul(height as u64);
        if pixels > MAX_DECODED_BYTES as u64 {
            return Err(Error::FilterDecode(format!(
                "JPEG 2000: görüntü boyutu sınırı aşıldı ({width}x{height})"
            )));
        }
    }

    let image = jpeg2k::Image::from_bytes(data)
        .map_err(|e| Error::FilterDecode(format!("JPEG 2000 decode: {e}")))?;

    let components = image.components();
    if components.is_empty() {
        return Err(Error::FilterDecode(
            "JPEG 2000 görüntüsünde bileşen yok".into(),
        ));
    }

    // Alfa kanalı varsa renk bileşenlerinden çıkarılır.
    let has_alpha = components.last().map(|c| c.is_alpha()).unwrap_or(false);
    let color_components = if has_alpha {
        &components[..components.len() - 1]
    } else {
        components
    };
    if color_components.is_empty() {
        return Err(Error::FilterDecode(
            "JPEG 2000 görüntüsünde renk bileşeni yok".into(),
        ));
    }

    let width = image.width() as usize;
    let height = image.height() as usize;
    let pixel_count = width
        .checked_mul(height)
        .ok_or_else(|| Error::FilterDecode("JPEG 2000 görüntü boyutu taşması".into()))?;

    // Her bileşen 8 bit çözünürlüğe ölçeklenir.
    let planes: Vec<Vec<u8>> = color_components
        .iter()
        .map(|component| component.data_u8().collect())
        .collect();

    for (index, plane) in planes.iter().enumerate() {
        if plane.len() < pixel_count {
            return Err(Error::FilterDecode(format!(
                "JPEG 2000 bileşen {index} veri boyutu yetersiz: beklenen {pixel_count}, alınan {}",
                plane.len()
            )));
        }
    }

    // Bileşenler piksel piksel interleaved edilir.
    let mut out = Vec::with_capacity(pixel_count * color_components.len());
    for pixel in 0..pixel_count {
        for plane in &planes {
            out.push(plane[pixel]);
        }
    }
    Ok(out)
}

/// wasm32 hedefinde saf Rust `openjp2` ile JPEG 2000 çözümü.
#[cfg(target_arch = "wasm32")]
fn jpx_decode(data: &[u8]) -> Result<Vec<u8>> {
    use openjp2::{Image, ImagePixelData};

    let image = Image::from_bytes(data)
        .map_err(|error| Error::FilterDecode(format!("JPX decode: {error}")))?;
    let pixels = image
        .get_pixels(None)
        .map_err(|error| Error::FilterDecode(format!("JPX piksel dönüşümü: {error}")))?;
    let scale16 = |value: u16| (value >> 8) as u8;
    let expanded = match pixels.data {
        ImagePixelData::L8(bytes) => bytes,
        ImagePixelData::L16(words) => words.into_iter().map(scale16).collect(),
        ImagePixelData::La8(bytes) => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pixel| pixel[0])
            .collect(),
        ImagePixelData::La16(words) => words
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pixel| scale16(pixel[0]))
            .collect(),
        ImagePixelData::Rgb8(bytes) => bytes,
        ImagePixelData::Rgb16(words) => words.into_iter().map(scale16).collect(),
        ImagePixelData::Rgba8(bytes) => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect(),
        ImagePixelData::Rgba16(words) => words
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [scale16(pixel[0]), scale16(pixel[1]), scale16(pixel[2])])
            .collect(),
    };
    Ok(expanded)
}

/// JBIG2 (JBIG2Decode) akışını 1 bitlik paketlenmiş piksel verisine çözer.
///
/// ISO 32000-1, 7.4.6: çözülen veri, satır başına 8 piksel gruplanmış ve
/// satır sonunda bayta tamamlanmış 1 bpc görüntü verisidir. `0` siyah, `1`
/// beyaz anlamına gelir (görüntü sözlüğündeki `/Decode` dizisi bu varsayılanı
/// değiştirebilir).
///
/// `globals`, görüntü sözlüğündeki `/JBIG2Globals` akışının çözülmüş içeriğidir;
/// paylaşılan sembol sözlüğü içeren akışlarda gereklidir.
fn jbig2_decode(data: &[u8], globals: Option<&[u8]>) -> Result<Vec<u8>> {
    // PDF'teki JBIG2 akışları "embedded" düzende (Ek D.3) saklanır; bazı
    // üreticiler tam dosya düzenini (Ek D.1/D.2) kullanır, bu yüzden önce
    // embedded denenir.
    let image = match pdfluent_jbig2::decode_embedded(data, globals) {
        Ok(image) => image,
        Err(embedded_error) => pdfluent_jbig2::decode(data)
            .map_err(|_| Error::FilterDecode(format!("JBIG2 decode: {embedded_error}")))?,
    };

    let width = image.width() as usize;
    let height = image.height() as usize;

    // Rasterizasyon öncesi boyut kontrolü: çözücü sayfa bitmapini
    // `width * height` bayt olarak ayırır (bellek tükenmesi koruması).
    let pixels = (width as u64).saturating_mul(height as u64);
    if pixels > MAX_DECODED_BYTES as u64 {
        return Err(Error::FilterDecode(format!(
            "JBIG2: görüntü boyutu sınırı aşıldı ({width}x{height})"
        )));
    }

    let row_bytes = width.div_ceil(8);

    let mut sink = BilevelSink::new(row_bytes, height);
    image
        .decode(&mut sink)
        .map_err(|e| Error::FilterDecode(format!("JBIG2 decode: {e}")))?;
    Ok(sink.finish())
}

/// JBIG2 çözücüsünden gelen pikselleri 1 bpc paketlenmiş satırlara yazar.
struct BilevelSink {
    row_bytes: usize,
    total_rows: usize,
    data: Vec<u8>,
    /// Tamamlanan satır sayısı.
    row: usize,
    /// Satırdaki sonraki pikselin bit konumu.
    bit: usize,
    /// Geçerli satırın bayt tamponu.
    current: Vec<u8>,
}

impl BilevelSink {
    fn new(row_bytes: usize, total_rows: usize) -> Self {
        Self {
            row_bytes,
            total_rows,
            data: Vec::with_capacity(row_bytes * total_rows),
            row: 0,
            bit: 0,
            current: vec![0u8; row_bytes],
        }
    }

    /// Pikselleri yazar ve sonuç verisini döndürür.
    fn finish(mut self) -> Vec<u8> {
        // Son satır tamamlanmadıysa yazılır.
        if self.bit > 0 && self.row < self.total_rows {
            self.data.extend_from_slice(&self.current);
        }
        self.data
    }
}

impl pdfluent_jbig2::Decoder for BilevelSink {
    fn push_pixel(&mut self, black: bool) {
        if self.row >= self.total_rows || self.bit >= self.row_bytes * 8 {
            return;
        }
        // PDF'te 0 = siyah, 1 = beyaz.
        if !black {
            let index = self.bit / 8;
            let mask = 0x80u8 >> (self.bit % 8);
            self.current[index] |= mask;
        }
        self.bit += 1;
    }

    fn push_pixel_chunk(&mut self, black: bool, chunk_count: u32) {
        for _ in 0..chunk_count {
            for _ in 0..8 {
                self.push_pixel(black);
            }
        }
    }

    fn next_line(&mut self) {
        if self.row >= self.total_rows {
            return;
        }
        self.data.extend_from_slice(&self.current);
        self.current.iter_mut().for_each(|byte| *byte = 0);
        self.row += 1;
        self.bit = 0;
    }
}

/// Çözülmüş akış verisi için üst sınır (bayt).
///
/// Sıkıştırılmış bir akışın çözülmüş boyutu girdi boyutundan çok daha büyük
/// olabilir ("sıkıştırma bombası"). Sınırsız bir çözme, küçük bir dosyayla
/// belleğin tükenmesine (OOM) yol açar. Bu sabit tek bir akışın çözülmüş
/// boyutunu sınırlar; taşma durumunda `Error::FilterDecode` döner.
///
/// Değer bilinçli olarak yüksek seçilmiştir: 300 dpi tarama sayfaları ve
/// büyük JPEG 2000 görüntüleri bu sınırın altında kalır.
pub const MAX_DECODED_BYTES: usize = 512 * 1024 * 1024;

/// JPEG 2000 görüntüsünün piksel boyutlarını çözmeye çalışır.
///
/// İki biçim desteklenir:
/// - **JP2 kapsayıcısı** (ISO 15444-1): `ihdr` kutusundaki yükseklik/genişlik.
/// - **Ham kod akışı** (ISO 15444-1, Annex A): `SIZ` işaretçisindeki
///   `Xsiz`/`Ysiz` değerleri (görüntü kısmı `Xsiz - XOsiz` boyutundadır).
///
/// Boyutlar bulunamazsa `None` döner; bu durumda kontrol yapılamaz.
#[cfg(not(target_arch = "wasm32"))]
fn jpx_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    // JP2 imza kutusu: 00 00 00 0C 6A 50 20 20 0D 0A 87 0A
    const JP2_SIGNATURE: [u8; 12] = [
        0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
    ];
    if data.len() >= 12 && data[..12] == JP2_SIGNATURE {
        return jpx_dimensions_from_boxes(data);
    }
    jpx_dimensions_from_siz(data)
}

/// JP2 kapsayıcısındaki `ihdr` kutusundan boyutları okur.
#[cfg(not(target_arch = "wasm32"))]
fn jpx_dimensions_from_boxes(data: &[u8]) -> Option<(u32, u32)> {
    // Kutu yapısı: 4 bayt uzunluk, 4 bayt tür, veri.
    let mut pos = 12usize;
    while pos + 8 <= data.len() {
        let length = u32::from_be_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
        let kind = &data[pos + 4..pos + 8];
        if kind == b"ihdr" {
            // ihdr: yükseklik (4), genişlik (4), bileşen sayısı (2), ...
            if length < 14 || pos + 8 + 14 > data.len() {
                return None;
            }
            let height = u32::from_be_bytes(data[pos + 8..pos + 12].try_into().ok()?);
            let width = u32::from_be_bytes(data[pos + 12..pos + 16].try_into().ok()?);
            return Some((width, height));
        }
        // Uzunluk 0 = kutu dosyanın sonuna kadar uzanır; 1 = genişletilmiş.
        let advance = match length {
            0 => return None,
            1 => {
                if pos + 16 > data.len() {
                    return None;
                }
                u64::from_be_bytes(data[pos + 8..pos + 16].try_into().ok()?) as usize
            }
            value => value,
        };
        if advance < 8 {
            return None;
        }
        pos = pos.checked_add(advance)?;
    }
    None
}

/// Ham kod akışındaki `SIZ` işaretçisinden boyutları okur.
#[cfg(not(target_arch = "wasm32"))]
fn jpx_dimensions_from_siz(data: &[u8]) -> Option<(u32, u32)> {
    // Kod akışı işaretçileri 0xFF ile başlar; SIZ = 0xFF51.
    let mut pos = 0usize;
    while pos + 12 <= data.len() {
        if data[pos] != 0xFF {
            pos += 1;
            continue;
        }
        let marker = data[pos + 1];
        if marker == 0x51 {
            // SIZ: Lsiz (2), Rsiz (2), Xsiz (4), Ysiz (4), XOsiz (4), YOsiz (4)
            if pos + 22 > data.len() {
                return None;
            }
            let read = |offset: usize| -> Option<u32> {
                Some(u32::from_be_bytes(
                    data[pos + 6 + offset..pos + 6 + offset + 4]
                        .try_into()
                        .ok()?,
                ))
            };
            let xsiz = read(0)?;
            let ysiz = read(4)?;
            let xosiz = read(8)?;
            let yosiz = read(12)?;
            let width = xsiz.saturating_sub(xosiz);
            let height = ysiz.saturating_sub(yosiz);
            return Some((width, height));
        }
        // Diğer işaretçiler: 0xFF ile birlikte 2 bayt atılır.
        pos += 2;
    }
    None
}

/// Zlib / gzip sıkıştırmasını çözer.
fn flate_decode(data: &[u8]) -> Result<Vec<u8>> {
    flate_decode_with_limit(data, MAX_DECODED_BYTES)
}

/// Sınırlı Zlib / gzip çözümü.
///
/// Sınır aşılırsa hata döner; bu, sıkıştırma bombasına karşı korumadır.
fn flate_decode_with_limit(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    // Zlib başlığı (2 bayt) varsa atla; flate2 README okur, ancak PDF'de genellikle
    // doğrudan zlib akışı gelir. `flate2::read::ZlibDecoder` zlib başlığını bekler.
    // Eğer raw deflate ise `DeflateDecoder` kullanılır. PDF çoğunlukla zlib kullanır.
    //
    // Sınır: `take` ile en fazla `limit + 1` bayt okunur; sınır aşıldığa hata
    // döner.
    // Zlib başlığı (0x78 xx) varsa ZlibDecoder, aksi hâlde raw deflate dener.
    // Bazı üreticiler zlib başlığı olmadan raw deflate yazar.
    let mut out = Vec::new();
    let result = (|| -> Result<()> {
        let mut decoder =
            std::io::Read::take(flate2::read::ZlibDecoder::new(data), limit as u64 + 1);
        std::io::Read::read_to_end(&mut decoder, &mut out)
            .map_err(|e| Error::Other(format!("flate decode hatası: {e}")))?;
        Ok(())
    })();
    if result.is_err() || out.is_empty() {
        let first_err = result.err();
        out.clear();
        let mut decoder =
            std::io::Read::take(flate2::read::DeflateDecoder::new(data), limit as u64 + 1);
        let deflate_result = std::io::Read::read_to_end(&mut decoder, &mut out);
        if deflate_result.is_err() || out.is_empty() {
            out.clear();
            // Son çare: miniz_oxide (farklı bir inflate implementasyonu).
            match miniz_oxide::inflate::decompress_to_vec_zlib(data) {
                Ok(decoded) if decoded.len() <= limit => out = decoded,
                _ => {
                    if let Ok(decoded) = miniz_oxide::inflate::decompress_to_vec(data) {
                        if decoded.len() <= limit {
                            out = decoded;
                        }
                    }
                }
            }
            if out.is_empty() {
                eprintln!(
                    "FLATE FAIL: len={} first_err={:?} deflate={:?} miniz tried",
                    data.len(),
                    first_err,
                    deflate_result.err()
                );
                return Err(Error::FilterDecode("flate: çözülemedi".to_string()));
            }
        }
    }
    if out.len() > limit {
        return Err(Error::FilterDecode(format!(
            "flate: çözülmüş veri sınırı aşıldı ({limit} bayt)"
        )));
    }
    Ok(out)
}

/// ASCIIHexDecode: `<414243>` -> `ABC`. Boşluklar ve `<` `>` ayraçları yoksayılır.
fn ascii_hex_decode(data: &[u8]) -> Result<Vec<u8>> {
    let mut nibbles = Vec::new();
    for &b in data {
        match b {
            b'<' | b'>' => continue,
            b'0'..=b'9' => nibbles.push(b - b'0'),
            b'a'..=b'f' => nibbles.push(b - b'a' + 10),
            b'A'..=b'F' => nibbles.push(b - b'A' + 10),
            b if b.is_ascii_whitespace() => {}
            _ => return Err(Error::Other(format!("geçersiz ASCIIHex baytı: {}", b))),
        }
    }
    if nibbles.len() % 2 == 1 {
        nibbles.push(0);
    }
    let bytes = nibbles.chunks(2).map(|c| c[0] * 16 + c[1]).collect();
    Ok(bytes)
}

/// ASCII85Decode: `<~...~>` -> ikili veri. `z` = sıfır blocku, `~>` sonlandırıcı.
fn ascii_85_decode(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut group = Vec::with_capacity(5);
    let mut i = 0;

    // <~ ve ~> ayraçlarını atla
    let data = if data.len() >= 2 && data[0] == b'<' && data[1] == b'~' {
        &data[2..]
    } else {
        data
    };
    let len = data.len();
    let data = if len >= 2 && data[len - 2] == b'~' && data[len - 1] == b'>' {
        &data[..len - 2]
    } else {
        data
    };

    let len = data.len();
    while i < len {
        let b = data[i];
        if b == b'z' {
            if !group.is_empty() {
                return Err(Error::Other("ASCII85: 'z' grup içinde olamaz".into()));
            }
            out.extend_from_slice(&[0, 0, 0, 0]);
            i += 1;
            continue;
        }
        if (b'!'..=b'u').contains(&b) {
            group.push(b);
            if group.len() == 5 {
                let value: u32 = group
                    .iter()
                    .fold(0u32, |acc, &c| acc * 85 + (c - b'!') as u32);
                out.push(((value >> 24) & 0xFF) as u8);
                out.push(((value >> 16) & 0xFF) as u8);
                out.push(((value >> 8) & 0xFF) as u8);
                out.push((value & 0xFF) as u8);
                group.clear();
            }
        } else if b.is_ascii_whitespace() {
            // yoksay
        } else {
            return Err(Error::Other(format!("geçersiz ASCII85 karakteri: {}", b)));
        }
        i += 1;
    }

    if !group.is_empty() {
        let value: u32 = group
            .iter()
            .fold(0u32, |acc, &c| acc * 85 + (c - b'!') as u32);
        let count = group.len() - 1;
        for j in 0..count {
            out.push(((value >> (8 * (count - 1 - j))) & 0xFF) as u8);
        }
    }

    Ok(out)
}

/// RunLengthDecode: tekrar bloklarını açar.
fn run_length_decode(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    let len = data.len();

    while i < len {
        let header = data[i];
        i += 1;
        if header == 128 {
            break; // EOD
        } else if header < 128 {
            // header + 1 kopyalama sayısı
            let count = header as usize + 1;
            if i + count > len {
                return Err(Error::Other("RunLengthDecode: veri kırpılmış".into()));
            }
            out.extend_from_slice(&data[i..i + count]);
            i += count;
        } else {
            // 257 - header tekrar sayısı, sonraki baytı tekrarla
            let count = 257 - header as usize;
            if i >= len {
                return Err(Error::Other("RunLengthDecode: tekrar baytı eksik".into()));
            }
            let byte = data[i];
            i += 1;
            for _ in 0..count {
                out.push(byte);
            }
        }
    }
    Ok(out)
}

fn lzw_decode(data: &[u8], params: Option<&DecodeParams>) -> Result<Vec<u8>> {
    lzw_decode_with_limit(data, params, MAX_DECODED_BYTES)
}

/// Sınırlı LZW çözümü; çıktı sınırı aşılırsa hata döner.
fn lzw_decode_with_limit(
    data: &[u8],
    params: Option<&DecodeParams>,
    limit: usize,
) -> Result<Vec<u8>> {
    let early_change = params.map_or(1, |p| p.early_change);
    if early_change > 1 {
        return Err(Error::Other("LZW EarlyChange 0 veya 1 olmalı".into()));
    }
    let mut reader = BitReader::new(data);
    let mut dictionary: Vec<Vec<u8>> = (0..=255).map(|value| vec![value as u8]).collect();
    dictionary.push(Vec::new());
    dictionary.push(Vec::new());
    let mut code_width = 9usize;
    let mut next_code = 258usize;
    let mut previous: Option<Vec<u8>> = None;
    let mut output = Vec::new();

    while let Some(code) = reader.read(code_width) {
        if code == 256 {
            dictionary.truncate(258);
            code_width = 9;
            next_code = 258;
            previous = None;
            continue;
        }
        if code == 257 {
            break;
        }

        let entry = if code < dictionary.len() && !dictionary[code].is_empty() {
            dictionary[code].clone()
        } else if code == next_code {
            let previous = previous
                .as_ref()
                .ok_or_else(|| Error::Other("LZW stream başlangıcı geçersiz".into()))?;
            let mut entry = previous.clone();
            entry.push(previous[0]);
            entry
        } else {
            return Err(Error::Other("LZW stream sözlük kodu geçersiz".into()));
        };

        output.extend_from_slice(&entry);
        if output.len() > limit {
            return Err(Error::FilterDecode(format!(
                "LZW: çözülmüş veri sınırı aşıldı ({limit} bayt)"
            )));
        }
        if let Some(previous) = previous {
            if next_code < 4096 {
                let mut new_entry = previous;
                new_entry.push(entry[0]);
                if dictionary.len() <= next_code {
                    dictionary.push(new_entry);
                } else {
                    dictionary[next_code] = new_entry;
                }
                next_code += 1;
                if next_code + early_change as usize == (1usize << code_width) && code_width < 12 {
                    code_width += 1;
                }
            }
        }
        previous = Some(entry);
    }
    Ok(output)
}

struct BitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    fn read(&mut self, width: usize) -> Option<usize> {
        if self.bit.checked_add(width)? > self.data.len().checked_mul(8)? {
            return None;
        }
        let mut value = 0usize;
        for _ in 0..width {
            let byte = self.data[self.bit / 8];
            value = (value << 1) | usize::from((byte >> (7 - self.bit % 8)) & 1);
            self.bit += 1;
        }
        Some(value)
    }
}

fn apply_predictor(data: Vec<u8>, params: Option<&DecodeParams>) -> Result<Vec<u8>> {
    let Some(params) = params else {
        return Ok(data);
    };
    let predictor = params.predictor;
    if predictor <= 1 {
        return Ok(data);
    }
    if params.colors == 0 || params.bits_per_component == 0 || params.columns == 0 {
        return Err(Error::Other("Predictor parametreleri geçersiz".into()));
    }
    let row_bits = u64::from(params.colors)
        .checked_mul(u64::from(params.bits_per_component))
        .and_then(|value| value.checked_mul(u64::from(params.columns)))
        .ok_or_else(|| Error::Other("Predictor satır boyutu taşması".into()))?;
    let row_bytes = usize::try_from(row_bits.div_ceil(8))
        .map_err(|_| Error::Other("Predictor satır boyutu adreslenemiyor".into()))?;
    let bytes_per_pixel = usize::try_from(
        (u64::from(params.colors) * u64::from(params.bits_per_component)).div_ceil(8),
    )
    .map_err(|_| Error::Other("Predictor pixel boyutu adreslenemiyor".into()))?;

    match predictor {
        2 => apply_tiff_predictor(data, row_bytes, bytes_per_pixel),
        10..=15 => apply_png_predictor(data, row_bytes, bytes_per_pixel, predictor),
        _ => Err(Error::Other(format!(
            "desteklenmeyen Predictor: {predictor}"
        ))),
    }
}

fn apply_tiff_predictor(
    mut data: Vec<u8>,
    row_bytes: usize,
    bytes_per_pixel: usize,
) -> Result<Vec<u8>> {
    if bytes_per_pixel == 0 || !data.len().is_multiple_of(row_bytes) {
        return Err(Error::Other("TIFF Predictor satırları eksik".into()));
    }
    for row in data.chunks_mut(row_bytes) {
        for index in bytes_per_pixel..row.len() {
            row[index] = row[index].wrapping_add(row[index - bytes_per_pixel]);
        }
    }
    Ok(data)
}

fn apply_png_predictor(
    data: Vec<u8>,
    row_bytes: usize,
    bytes_per_pixel: usize,
    predictor: u32,
) -> Result<Vec<u8>> {
    let encoded_row = row_bytes
        .checked_add(1)
        .ok_or_else(|| Error::Other("PNG Predictor satır boyutu taşması".into()))?;
    if bytes_per_pixel == 0 || !data.len().is_multiple_of(encoded_row) {
        return Err(Error::Other("PNG Predictor satırları eksik".into()));
    }
    let mut output = Vec::with_capacity(data.len() - data.len() / encoded_row);
    let mut previous = vec![0u8; row_bytes];
    for encoded in data.chunks_exact(encoded_row) {
        let row_type = if predictor == 15 {
            encoded[0]
        } else {
            (predictor - 10) as u8
        };
        if row_type > 4 {
            return Err(Error::Other("PNG Predictor türü geçersiz".into()));
        }
        let mut row = encoded[1..].to_vec();
        for index in 0..row_bytes {
            let left = if index >= bytes_per_pixel {
                row[index - bytes_per_pixel]
            } else {
                0
            };
            let up = previous[index];
            let up_left = if index >= bytes_per_pixel {
                previous[index - bytes_per_pixel]
            } else {
                0
            };
            row[index] = match row_type {
                0 => row[index],
                1 => row[index].wrapping_add(left),
                2 => row[index].wrapping_add(up),
                3 => row[index].wrapping_add(((u16::from(left) + u16::from(up)) / 2) as u8),
                4 => row[index].wrapping_add(paeth(left, up, up_left)),
                _ => unreachable!(),
            };
        }
        output.extend_from_slice(&row);
        previous = row;
    }
    Ok(output)
}

fn paeth(left: u8, up: u8, up_left: u8) -> u8 {
    let predictor = i32::from(left) + i32::from(up) - i32::from(up_left);
    let left_distance = (predictor - i32::from(left)).abs();
    let up_distance = (predictor - i32::from(up)).abs();
    let up_left_distance = (predictor - i32::from(up_left)).abs();
    if left_distance <= up_distance && left_distance <= up_left_distance {
        left
    } else if up_distance <= up_left_distance {
        up
    } else {
        up_left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_codes(codes: &[usize], width: usize) -> Vec<u8> {
        let mut output = Vec::new();
        let mut current = 0u8;
        let mut used = 0usize;
        for &code in codes {
            for bit in (0..width).rev() {
                current = (current << 1) | ((code >> bit) & 1) as u8;
                used += 1;
                if used == 8 {
                    output.push(current);
                    current = 0;
                    used = 0;
                }
            }
        }
        if used != 0 {
            output.push(current << (8 - used));
        }
        output
    }

    #[test]
    fn flate_decode_roundtrip() {
        let original = b"Merhaba, bu bir test metnidir. Merhaba, bu bir test metnidir.";
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut encoder, original).unwrap();
        let compressed = encoder.finish().unwrap();
        let decoded = flate_decode(&compressed).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn ascii_hex_decode_roundtrip() {
        let data = b"<41424344>";
        let decoded = ascii_hex_decode(data).unwrap();
        assert_eq!(decoded, b"ABCD");
    }

    #[test]
    fn ascii_hex_decode_odd_padding() {
        let data = b"<414243>";
        let decoded = ascii_hex_decode(data).unwrap();
        assert_eq!(decoded, b"ABC");
    }

    #[test]
    fn ascii_85_decode_z_group() {
        let data = b"<~z~>";
        let decoded = ascii_85_decode(data).unwrap();
        assert_eq!(decoded, &[0, 0, 0, 0]);
    }

    #[test]
    fn ascii_85_decode_roundtrip() {
        let original = b"Hello";
        let encoded = ascii_85_encode(original);
        let decoded = ascii_85_decode(&encoded).unwrap();
        assert_eq!(decoded, original);
    }

    #[test]
    fn run_length_decode_eod() {
        let data = b"\x03AAAA\x80";
        let decoded = run_length_decode(data).unwrap();
        assert_eq!(decoded, b"AAAA");
    }

    #[test]
    fn crypt_decode_chain_uses_supplied_decryptor() {
        let encrypted = vec![0xAAu8, 0xBB, 0xCC];
        let filters = [Filter::CryptDecode];
        let decoded = Filter::decode_chain_with_crypt(&encrypted, &filters, &[None], &|bytes| {
            Ok(bytes.iter().map(|byte| byte ^ 0xFF).collect())
        })
        .unwrap();
        assert_eq!(decoded, vec![0x55, 0x44, 0x33]);
    }

    #[test]
    fn filter_from_name() {
        assert_eq!(Filter::from_name("FlateDecode"), Filter::FlateDecode);
        assert_eq!(Filter::from_name("ASCIIHexDecode"), Filter::ASCIIHexDecode);
        assert_eq!(
            Filter::from_name("Bilinmeyen"),
            Filter::Other("Bilinmeyen".into())
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn jpx_decodes_jpeg2000_image() {
        // 16x8 RGB gradyan (tests/data/gradient.jp2).
        let data = include_bytes!("../../tests/data/gradient.jp2");
        let decoded = Filter::JPXDecode.decode(data).unwrap();
        assert_eq!(decoded.len(), 16 * 8 * 3);

        // İlk piksel: R = 0, G = 40, B = 80 (üretici gradyanı).
        assert_eq!(&decoded[0..3], &[0, 40, 80]);
        // İkinci piksel: X = 1 -> R = 16.
        assert_eq!(&decoded[3..6], &[16, 56, 96]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn jpx_rejects_invalid_data() {
        let error = Filter::JPXDecode
            .decode(b"not a jpeg 2000 file")
            .unwrap_err();
        assert!(
            matches!(error, Error::FilterDecode(_)),
            "beklenmeyen hata: {error}"
        );
    }

    #[test]
    fn flate_limit_blocks_decompression_bomb() {
        // Sıkıştırılmış veri çok küçük, çözülmüş veri çok büyük: sınır
        // aşılmalı ve hata dönmeli.
        let bomb = vec![b'A'; 2 * 1024 * 1024];
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        std::io::Write::write_all(&mut encoder, &bomb).unwrap();
        let compressed = encoder.finish().unwrap();
        // Sıkıştırılmış veri küçük olmalı (bomba etkisi).
        assert!(compressed.len() < 64 * 1024);

        // Gerçek çözüm yolu küçük bir sınırla çağrılır: sınır aşımı hata
        // vermeli.
        let error = flate_decode_with_limit(&compressed, 1024).unwrap_err();
        assert!(
            matches!(error, Error::FilterDecode(_)),
            "beklenmeyen hata: {error}"
        );

        // Sınırın altında kalan çözme başarılı olmalı.
        let decoded = flate_decode_with_limit(&compressed, bomb.len() + 16).unwrap();
        assert_eq!(decoded.len(), bomb.len());
    }

    #[test]
    fn lzw_limit_blocks_expansion() {
        // Geçerli bir LZW akışı: "AAA..." dizisi 256 (clear) + 65 (A) kodları.
        // Çıkış, sınırdan büyükse hata dönmeli.
        let mut bits: Vec<u8> = Vec::new();
        let mut current: u32 = 0;
        let mut count: u32 = 0;
        let push =
            |code: u32, width: u32, bits: &mut Vec<u8>, current: &mut u32, count: &mut u32| {
                *current = (*current << width) | code;
                *count += width;
                while *count >= 8 {
                    *count -= 8;
                    bits.push(((*current >> *count) & 0xFF) as u8);
                }
            };
        push(256, 9, &mut bits, &mut current, &mut count);
        for _ in 0..64 {
            push(65, 9, &mut bits, &mut current, &mut count);
        }
        push(257, 9, &mut bits, &mut current, &mut count);
        if count > 0 {
            bits.push((current << (8 - count)) as u8);
        }

        // Sınır: 10 bayt; çözüm 64 bayt üretmeli → hata.
        let error = lzw_decode_with_limit(&bits, None, 10).unwrap_err();
        assert!(
            matches!(error, Error::FilterDecode(_)),
            "beklenmeyen hata: {error}"
        );

        // Yeterli sınırla çözme başarılı.
        let decoded = lzw_decode_with_limit(&bits, None, 4096).unwrap();
        assert_eq!(decoded.len(), 64);
        assert!(decoded.iter().all(|byte| *byte == b'A'));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn jpx_dimension_check_rejects_oversized_image() {
        // JP2 kapsayıcısı: imza + ihdr kutusu (dev boyutlar).
        let mut data = Vec::new();
        data.extend_from_slice(&[
            0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
        ]);
        data.extend_from_slice(&[0x00, 0x00, 0x00, 0x16]); // kutu uzunluğu
        data.extend_from_slice(b"ihdr");
        data.extend_from_slice(&0xFFFF_FFFEu32.to_be_bytes()); // yükseklik
        data.extend_from_slice(&0xFFFF_FFFEu32.to_be_bytes()); // genişlik
        data.extend_from_slice(&[0u8; 6]);

        let dimensions = jpx_dimensions(&data);
        assert_eq!(dimensions, Some((0xFFFF_FFFE, 0xFFFF_FFFE)));

        let error = jpx_decode(&data).unwrap_err();
        assert!(
            matches!(error, Error::FilterDecode(_)),
            "beklenmeyen hata: {error}"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn jpx_dimensions_reads_ihdr_box() {
        let mut data = Vec::new();
        data.extend_from_slice(&[
            0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
        ]);
        data.extend_from_slice(&[0x00, 0x00, 0x00, 0x16]);
        data.extend_from_slice(b"ihdr");
        data.extend_from_slice(&8u32.to_be_bytes()); // yükseklik
        data.extend_from_slice(&16u32.to_be_bytes()); // genişlik
        data.extend_from_slice(&[3u8, 7, 0, 0, 0, 0]);
        assert_eq!(jpx_dimensions(&data), Some((16, 8)));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn jpx_dimensions_reads_siz_marker() {
        // Ham kod akışı: SOC (FF4F) + SIZ (FF51) + Lsiz/Rsiz + Xsiz/Ysiz/XOsiz/YOsiz
        let mut data = vec![0xFF, 0x4F];
        data.extend_from_slice(&[0xFF, 0x51]);
        data.extend_from_slice(&38u16.to_be_bytes()); // Lsiz
        data.extend_from_slice(&0u16.to_be_bytes()); // Rsiz
        data.extend_from_slice(&64u32.to_be_bytes()); // Xsiz
        data.extend_from_slice(&32u32.to_be_bytes()); // Ysiz
        data.extend_from_slice(&0u32.to_be_bytes()); // XOsiz
        data.extend_from_slice(&0u32.to_be_bytes()); // YOsiz
        assert_eq!(jpx_dimensions(&data), Some((64, 32)));
    }

    #[test]
    fn jbig2_decodes_generic_region() {
        // 16x8 üçgen dalga deseni (tests/data/pattern.jb2).
        let data = include_bytes!("../../tests/data/pattern.jb2");
        let decoded = Filter::JBIG2Decode.decode(data).unwrap();
        // 16 piksel = 2 bayt/satır, 8 satır.
        assert_eq!(decoded.len(), 2 * 8);

        // Desen: (x + y) % 6 < 3 ise siyah (0), değilse beyaz (1).
        for y in 0..8usize {
            for x in 0..16usize {
                let black = (x + y) % 6 < 3;
                let byte = decoded[y * 2 + x / 8];
                let bit = (byte >> (7 - (x % 8))) & 1;
                assert_eq!(bit == 0, black, "piksel ({x}, {y}) beklenenden farklı");
            }
        }
    }

    #[test]
    fn jbig2_decodes_with_globals() {
        let data = include_bytes!("../../tests/data/pattern-symbols.jb2");
        let globals = include_bytes!("../../tests/data/pattern-globals.jb2");
        let params = DecodeParams {
            jbig2_globals: Some(globals.to_vec()),
            ..DecodeParams::default()
        };
        let decoded = Filter::JBIG2Decode
            .decode_with_params(data, Some(&params))
            .unwrap();
        assert_eq!(decoded.len(), 2 * 8);
        let generic = Filter::JBIG2Decode
            .decode(include_bytes!("../../tests/data/pattern.jb2"))
            .unwrap();
        assert_eq!(decoded, generic, "sembol ve generic sürüm aynı olmalı");
    }

    #[test]
    fn jbig2_rejects_invalid_data() {
        let error = Filter::JBIG2Decode.decode(b"not a jbig2 file").unwrap_err();
        assert!(
            matches!(error, Error::FilterDecode(_)),
            "beklenmeyen hata: {error}"
        );
    }

    #[test]
    fn filter_chain() {
        let original = b"TestDataTestData";
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut encoder, original).unwrap();
        let compressed = encoder.finish().unwrap();
        let hex = ascii_85_encode(&compressed);
        // Original → FlateEncode → ASCII85Encode → hex
        // Decode: ASCII85Decode(hex) → FlateDecode → original
        // decode_chain applies filters in reverse order, so pass [FlateDecode, ASCII85Decode]
        let decoded =
            Filter::decode_chain(&hex, &[Filter::FlateDecode, Filter::ASCII85Decode]).unwrap();
        assert_eq!(decoded, original);
    }

    // ---- yardımcı encode fonksiyonları (sadece test için) ----
    fn ascii_85_encode(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::from(b"<~");
        let mut i = 0;
        while i < data.len() {
            let mut value: u32 = 0;
            let mut count = 0;
            let mut group = [0u8; 4];
            while i < data.len() && count < 4 {
                group[count] = data[i];
                value = value * 256 + data[i] as u32;
                count += 1;
                i += 1;
            }
            if count == 4 {
                if value == 0 {
                    out.push(b'z');
                } else {
                    let mut chars = [0u8; 5];
                    let mut j = 5;
                    let mut v = value;
                    while j > 0 {
                        j -= 1;
                        let digit = v % 85;
                        chars[j] = b'!' + digit as u8;
                        v /= 85;
                    }
                    out.extend_from_slice(&chars);
                }
            } else if count > 0 {
                let mut chars = [0u8; 5];
                let mut j = count + 1;
                let mut v = value;
                while j > 0 {
                    j -= 1;
                    chars[j] = b'!' + (v % 85) as u8;
                    v /= 85;
                }
                out.extend_from_slice(&chars[..=count]);
            }
        }
        out.extend_from_slice(b"~>");
        out
    }

    #[test]
    fn lzw_decodes_literal_codes() {
        let encoded = pack_codes(&[256, 65, 66, 257], 9);
        assert_eq!(Filter::LZWDecode.decode(&encoded).unwrap(), b"AB");
    }

    #[test]
    fn png_predictor_sub() {
        let params = DecodeParams {
            predictor: 11,
            colors: 1,
            bits_per_component: 8,
            columns: 3,
            early_change: 1,
            ..Default::default()
        };
        let encoded = vec![1, 10, 10, 10];
        assert_eq!(
            apply_predictor(encoded, Some(&params)).unwrap(),
            vec![10, 20, 30]
        );
    }

    #[test]
    fn predictor_rejects_incomplete_rows() {
        let params = DecodeParams {
            predictor: 12,
            colors: 1,
            bits_per_component: 8,
            columns: 2,
            early_change: 1,
            ..Default::default()
        };
        assert!(apply_predictor(vec![0, 1], Some(&params)).is_err());
    }

    #[allow(dead_code)]
    fn run_length_encode(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < data.len() {
            let mut run = 1;
            while i + run < data.len() && data[i + run] == data[i] && run < 128 {
                run += 1;
            }
            if run >= 2 {
                out.push((run - 1) as u8);
                out.push(data[i]);
            } else {
                // tekil blok: 128'ye kadar tekil baytı topla
                let lit_start = i;
                i += 1;
                while i < data.len() {
                    if i + 1 < data.len() && data[i] == data[i + 1] {
                        break;
                    }
                    i += 1;
                }
                let lit_len = i - lit_start;
                out.push((lit_len - 1) as u8);
                out.extend_from_slice(&data[lit_start..i]);
            }
        }
        out.push(128); // EOD
        out
    }
}
