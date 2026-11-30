# Third-Party Notices

Bu proje (`pdf_core`, `pdf_cli`, `pdf_gui`) aşağıdaki üçüncü taraf Rust
crate'lerine bağımlıdır. Listelenen tüm lisanslar ticari kullanıma
uygundur (izin verici / permissive). Tam ve makine tarafından üretilebilir
bağımlılık listesi `Cargo.lock` içinde sabitlenmiştir.

> **Not:** Aşağıdaki tablo doğrudan bağımlılıkları ve dikkat gerektiren
> geçişli bağımlılıkları listeler. Tam liste için:
> `cargo license --all-features --avoid-build-deps --avoid-dev-deps`
> (bkz. `deny.toml` izin listesi).

## Doğrudan bağımlılıklar

| Crate | Sürüm | Lisans | Kullanım |
|---|---|---|---|
| tintbox | 0.5 | MIT | ICC renk yönetimi (saf Rust CMM) |
| rayon | 1 | MIT OR Apache-2.0 | Paralel render (opsiyonel `parallel`) |
| flate2 | 1 | MIT OR Apache-2.0 | FlateDecode |
| miniz_oxide | 0.9 | MIT OR Zlib OR Apache-2.0 | Yedek deflate çözücü |
| jpeg-decoder | 0.3 | MIT OR Apache-2.0 | DCTDecode |
| pdfluent-jbig2 | 0.3 | Apache-2.0 OR MIT | JBIG2Decode |
| pdfluent-ccitt | 0.2 | Apache-2.0 OR MIT | CCITTFaxDecode |
| md-5 / sha1 / sha2 / sha3 | 0.10 | MIT OR Apache-2.0 | Kriptografik özet |
| aes / cbc / cipher | 0.8 / 0.1 / 0.4 | MIT OR Apache-2.0 | AES şifreleme (R5/R6) |
| cms | 0.2 | Apache-2.0 OR MIT | CMS/PKCS#7 imza |
| const-oid / der | 0.9 / 0.7 | Apache-2.0 OR MIT | ASN.1/DER |
| x509-cert / x509-parser | 0.2 / 0.16 | Apache-2.0 OR MIT | Sertifika ayrıştırma |
| rsa / p256 / ecdsa | 0.9 / 0.13 / 0.16 | MIT OR Apache-2.0 | İmza doğrulama |
| rand | 0.8 | MIT OR Apache-2.0 | Tuz/IV üretimi |
| jpeg2k (openjpeg-sys) | 0.10 | Apache-2.0 OR MIT (BSD-2-Clause) | Native JPXDecode |
| openjp2 / openjp2-ctypes | 0.7 | BSD-2-Clause | WASM JPXDecode (saf Rust) |
| moxcms / pxfm | 0.8 / 0.1 | Apache-2.0 OR BSD-3-Clause | Renk dönüşümü |
| eframe / egui | 0.31 | MIT OR Apache-2.0 | Masaüstü GUI |
| rfd | 0.15 | MIT | Dosya seçme diyaloğu |

## Dikkat gerektiren geçişli bağımlılıklar

| Crate | Lisans | Not |
|---|---|---|
| epaint_default_fonts | (Apache-2.0 OR MIT) AND OFL-1.1 AND Ubuntu-font-1.0 | egui gömülü yazı tipleri; lisans metinleri `docs/third-party/fonts/` altında dağıtılır |
| clipboard-win / error-code | BSL-1.0 | Boost Software License (izin verici) |
| libloading | ISC | Dinamik kütüphane yükleme |
| r-efi | Apache-2.0 OR LGPL-2.1-or-later OR MIT | Apache-2.0 seçeneği kullanılır |
| unicode-ident | (Apache-2.0 OR MIT) AND Unicode-3.0 | Unicode veri lisansı |
| zerocopy | Apache-2.0 OR BSD-2-Clause OR MIT | |
| subtle | BSD-3-Clause | Sabit zamanlı karşılaştırma |

## Gömülü yazı tipleri (egui varsayılan fontları)

`pdf_gui`, `epaint_default_fonts` aracılığıyla aşağıdaki yazı tiplerini
gömer:

- **Hack** — MIT / Bitstream Vera (bkz. `docs/third-party/fonts/Hack-Regular.txt`)
- **Ubuntu** — Ubuntu Font License 1.0 (bkz. `docs/third-party/fonts/Ubuntu-font-1.0.txt`)
- **Noto Emoji** — SIL Open Font License 1.1 (bkz. `docs/third-party/fonts/OFL-1.1.txt`)

Bu lisansların tam metinleri dağıtım paketine dahil edilmelidir.

## C bağımlılığı: OpenJPEG

Native (wasm dışı) hedefte `jpeg2k` → `openjpeg-sys` üzerinden **OpenJPEG**
C kütüphanesi statik olarak bağlanır. OpenJPEG BSD-2-Clause lisanslıdır:
<https://github.com/uclouvain/openjpeg/blob/master/LICENSE>

## Lisans uyumluluğu

- Proje lisansı: **MIT OR Apache-2.0** (`LICENSE-MIT`, `LICENSE-APACHE`).
- Tüm bağımlılıklar izin verici lisanslardadır; copyleft (GPL/AGPL) yoktur.
- `r-efi` çoklu lisanslıdır; Apache-2.0 seçeneği tercih edilir.
- Lisans denetimi: `cargo deny check licenses` (bkz. `deny.toml`).
