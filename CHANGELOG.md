# Changelog

Tüm önemli değişiklikler bu dosyada belgelenir.
Biçim: [Keep a Changelog](https://keepachangelog.com/tr/1.1.0/),
sürümleme: [SemVer](https://semver.org/lang/tr/).

## [Unreleased]

## [0.1.0] - 2026-11-28

### Added

- `pdf_gui`: egui/eframe tabanlı masaüstü görüntüleyici (aç, sayfa, zoom).
- `DocumentRenderer::interpret_page`: tek sayfa yorumlama (tüm belgeyi işlemeden).
- `scripts/package_gui.ps1`: Windows x64 portable paket + zip; lisans ve
  yazı tipi bildirimleri pakete dahil.
- Corpus/PSNR harness: `KNOWN_PSNR_DEVIATIONS` allowlist ve fail-fast.
- `scripts/gen_ref_mutool.ps1`: mutool referans PNG üretimi.
- Fuzz hedefi `fuzz_document`; `scripts/fuzz.ps1` düzeltmeleri.
- Yasal/QA belgeleri: EULA, SLA, gizlilik, güvenlik, sürüm politikası,
  test matrisi, release checklist, güvenlik denetimi raporu.
- `deny.toml`: lisans izin listesi ve bağımlılık politikası.
- CI: fmt/clippy/test, wasm, audit, license, fuzz smoke.

### Fixed

- `render/raster.rs`: üçgen bbox `f32 -> i64` taşması.
- `render/raster.rs`: PNG CRC32 hesabı (geçerli PNG çıktısı).
- `content/matrix.rs`: aşırı/NaN koordinatların güvenli sınırlanması.
- `content/state.rs`: aşırı CTM bileşenlerinin yok sayılması.
- GUI/CLI: okuma öncesi dosya boyutu denetimi (OOM koruması).
- GUI/CLI: render piksel boyutu sınırı (40 MP / 16 384 px eksen).
- CLI: PNG üretim hatasının sessizce yutulması giderildi.

### Security

- `cargo audit` ve lisans denetimi CI'a eklendi.
- `unsafe` kod taraması: üç crate de `#![forbid(unsafe_code)]`; `unsafe` blok yok.
- Ayrıntılı bulgular: `docs/SECURITY-AUDIT.md`.
