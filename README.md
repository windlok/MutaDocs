# MutaDocs / pdf_core

Sıfırdan yazılmış, harici PDF SDK'sına bağımlı olmayan bir PDF motoru
çekirdeği (Rust). ISO 32000-1 odaklıdır ve native ile `wasm32` hedeflerinde
çalışır.

## Hızlı başlangıç

```sh
cargo build --workspace --release
cargo test --workspace --all-features
cargo run -p pdf_cli -- info belge.pdf
cargo run -p pdf_cli -- render belge.pdf 0 sayfa.png
cargo run -p pdf_cli -- validate-pdfa belge.pdf
```

GUI (egui/eframe, native Windows):

```sh
cargo run -p pdf_gui
# release + paket:
powershell -ExecutionPolicy Bypass -File .\scripts\package_gui.ps1 -Version 0.1.0
```

Çıktı: `dist/win-x64/MutaDocs.exe` ve `dist/MutaDocs-<ver>-win-x64.zip`.

WASM viewer için:

```sh
cargo build -p pdf_core --target wasm32-unknown-unknown --features wasm --release
```

## Özellikler

- PDF 1.7 okuma/yazma, şifreleme R2–R6, artımsal güncelleme
- Filtreler: Flate, LZW, ASCIIHex/85, RunLength, DCT, JPX (native + wasm), CCITT, JBIG2, CryptDecode
- Fontlar: Type1, TrueType, Type0/CID, CFF/Type2, Type3; ToUnicode
- Render: vektör geometri + yazılım rasterizer (PNG), WebGL2 hedefi
- Gölgeleme 1–7, desenler, OCG/OCMD
- Renk uzayları: cihaz, ICCBased (gerçek CMM), Indexed, Separation/DeviceN, CalGray/CalRGB/Lab
- Etkileşim: annotation, metin seçimi, hit-test, imza doğrulama + RSA/ECDSA imza oluşturma
- PDF/UA etiket üretimi, PDF/A-1b/2b/3b üretimi ve temel doğrulama
- Tile önbelleği, WASM viewer API, CLI kabuğu

## Kalite / Doğrulama

### Birim ve entegrasyon testleri

```sh
cargo test --workspace --all-features
```

### Corpus harness (isteğe bağlı, normal CI'da `#[ignore]`)

```powershell
# Yalnızca yükle/sayfa/render panik kontrolü
$env:PDF_CORPUS_DIR='D:\corpora\verapdf'
cargo test -p pdf_core --test corpus_harness corpus_loads_without_panic -- --ignored --nocapture
cargo test -p pdf_core --test corpus_harness corpus_renders_all_pages -- --ignored --nocapture
```

### PSNR karşılaştırması (referans renderer çıktısına karşı)

Referans PNG'ler üret (örnek: MuPDF `mutool`). `scripts/gen_ref_mutool.ps1` bunu yapar:

```powershell
.\scripts\gen_ref_mutool.ps1 -Corpus 'D:\corpora\verapdf' -RefDir 'D:\corpora\verapdf-ref' `
  -Mutool 'C:\...\mutool.exe' -Dpi 96
```

Beklenen yol: `$REF/<corpus-göreli-yol>/page-0.png, page-1.png, ...`  
Alternatifler: `<rel>.<i>.png` veya tek sayfa için `<rel>.png`.

Karşılaştırma:

```powershell
$env:PDF_CORPUS_DIR='D:\corpora\verapdf'
$env:PDF_CORPUS_REF_DIR='D:\corpora\verapdf-ref'
$env:PDF_CORPUS_MIN_PSNR='10'   # varsayılan 30; corpus regresyonu için 10 önerilir
cargo test -p pdf_core --test corpus_harness corpus_compare_to_reference -- --ignored --nocapture
```

Test, karşılaştırılan sayfa sayısını, ortalama PSNR'ı ve skip nedenlerini raporlar. `compared == 0` veya PNG decode hatası varsa test fail eder (sessiz geçiş yok).

### Fuzzing (cargo-fuzz / libFuzzer)

Windows'ta `cargo-fuzz` nightly toolchain ister. Hazır script:

```powershell
.\scripts\fuzz.ps1 -Target all -Seconds 60
# veya tek hedef:
.\scripts\fuzz.ps1 -Target document -Seconds 300
```

Hedefler: `fuzz_lexer`, `fuzz_parser`, `fuzz_interpreter`, `fuzz_document`.

## İndirme

Hazır paketler [GitHub Releases](https://github.com/windlok/MutaDocs/releases) sayfasından
indirilebilir:

- **Windows (x64)**: `MutaDocs-0.1.0-win-x64.zip` (portable) — çıkartıp `MutaDocs.exe` çalıştırın.
- **Linux (x64)**: `MutaDocs-0.1.0-linux-x64.tar.gz` — çıkartıp `./MutaDocs` çalıştırın.

Kaynak koddan derlemek için `UBUNTU-TEST.md` ve `scripts/ubuntu_setup.sh` dosyalarına bakın.

## Yasal ve QA

| Belge | İçerik |
|---|---|
| `LICENSE-MIT`, `LICENSE-APACHE` | Çift lisans metinleri |
| `THIRD-PARTY-NOTICES.md` | Üçüncü taraf bileşen lisansları |
| `docs/SECURITY.md` | Açık bildirimi ve güvenlik politikası |
| `docs/VERSIONING.md` | SemVer ve destek penceresi |
| `docs/QA.md` | Test matrisi ve kabul kriterleri |
| `docs/RELEASE-CHECKLIST.md` | Sürüm öncesi kontrol listesi |
| `docs/SECURITY-AUDIT.md` | Güvenlik denetimi bulguları ve düzeltmeler |
| `docs/legal/EULA.md` | Son kullanıcı lisans sözleşmesi (taslak) |
| `docs/legal/SLA.md` | Destek hizmet düzeyi (taslak) |
| `docs/legal/PRIVACY.md` | Gizlilik/veri işleme (taslak) |

Güvenlik ve lisans denetimi:

```sh
cargo audit
cargo deny check licenses
```

## Lisans

MIT OR Apache-2.0. Üçüncü parti bağımlılık lisansları için
`THIRD-PARTY-NOTICES.md` dosyasına bakın.
