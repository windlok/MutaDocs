# Güvenlik Denetimi — 0.1.0

Tarih: 2026-11-28
Kapsam: `pdf_core`, `pdf_cli`, `pdf_gui`
Yöntem: statik kod incelemesi, bağımlılık/lisans taraması, panic yüzeyi
analizi, fuzz sonuçları ve bellek sınırı denetimi.

## 1. Özet

| Alan | Durum |
|---|---|
| `unsafe` kod | Yok — üç crate de `#![forbid(unsafe_code)]` |
| Girdi boyutu sınırı | Var (`MAX_PDF_SIZE` = 512 MiB) |
| Akış açma sınırı | Var (`MAX_DECODED_BYTES` = 512 MiB, Flate/LZW `take` ile) |
| Form XObject derinliği | Var (`MAX_FORM_DEPTH` = 32) |
| Sayfa ağacı derinliği | Var (`MAX_PAGE_TREE_DEPTH` = 64) |
| Görüntü piksel sınırı | Var (`MAX_DECODED_BYTES` ile piksel sayısı) |
| Render kare piksel sınırı | **Eklendi** (CLI + GUI, 40 MP / 16 384 px eksen) |
| Ağ erişimi (çekirdek) | Yok |
| Bilinen kritik/yüksek CVE | `cargo audit` sonucu aşağıda |

## 2. Bulgular ve düzeltmeler

### S-1 (Orta, düzeltildi) — GUI/CLI sınırsız dosya okuma
`std::fs::read` dosyayı sınır olmadan belleğe alıyordu; `Document::load`
sınırı ancak okuma sonrası uygulanıyordu. Büyük bir dosya OOM'a yol
açabilirdi.

**Düzeltme:** `open_path` (GUI) ve `read_pdf` (CLI) artık okuma öncesi
`fs::metadata().len()` ile `Document::MAX_PDF_SIZE` denetimi yapıyor.

### S-2 (Yüksek, düzeltildi) — Aşırı büyük sayfa render'ında bellek taşması
MediaBox'ı çok büyük (ör. `[0 0 100000 100000]`) veya yüksek zoom'lu bir
sayfa, piksel tamponu için petabayt mertebesinde ayırma denemesi yapabiliyordu.

**Düzeltme:** CLI `render_dimensions` ve GUI `render_page_png` piksel
boyutunu 40 MP ve eksen başına 16 384 px ile sınırlıyor; aşımda ölçek
orantılı küçültülüyor.

### S-3 (Orta, düzeltildi) — Tüm belgeyi tek sayfa için render etme
CLI ve GUI, tek sayfa göstermek için `render_all` ile belgenin **tüm**
sayfalarını yorumluyordu (DoS amplifikasyonu ve gereksiz CPU/bellek).

**Düzeltme:** `DocumentRenderer::interpret_page` eklendi; iki istemci de
yalnızca istenen sayfayı işliyor.

### S-4 (Düşük, düzeltildi) — PNG üretim hatasının yutulması
CLI `to_png().unwrap_or_default()` ile hata durumunda boş dosya yazıyordu.

**Düzeltme:** Hata artık raporlanıyor ve çıkış kodu 1 dönüyor.

### S-5 (Bilgi) — `expect`/`unreachable!` kullanımları
İncelenen tüm `unwrap`/`expect`/`unreachable!` noktaları ya test
kodunda ya da önceden doğrulanmış değişmezler üzerindedir:

- `writer.rs` `max().unwrap()` — öncesinde `objects.is_empty()` kontrolü var.
- `writer.rs` `next().unwrap()` — `len() == 1` koşuluyla korunuyor.
- `content/state.rs` `last().expect(...)` — `pop()` taban durumu asla çıkarmıyor.
- `filters/decode.rs` `unreachable!()` — `row_type > 4` önceden reddediliyor.
- `render/shading.rs` `unreachable!()` — `flag > 3` önceden reddediliyor.
- `interaction/sign.rs` OID `unwrap()` — sabit derleme zamanı literalleri.

7,1 milyon+ fuzz çalıştırmasında panic/crash gözlenmedi (bkz. Madde 3).

## 3. Bağımlılık ve lisans denetimi

- `cargo audit` sonucu: 2 zamanlama yan kanal açığı (`RUSTSEC-2023-0071` rsa,
  `RUSTSEC-2026-0387` crypto-bigint) tespit edildi ve kabul edilen risk
  olarak `audit.toml` içinde gerekçeli olarak yok sayıldı. Ayrıntılar
  Bölüm 5'te.
- 5 bakım-sona-ermiş (unmaintained) uyarısı: paste, ttf-parser, zbus_names,
  zvariant, zvariant_derive. Hiçbirinde düzeltilmiş sürüm yok; işlevsel etki
  sınırlı (GUI yazı tipi ayrıştırma ve D-Bus/clipboard yolu). İzleniyor.
- `cargo license` taraması: tüm bağımlılıklar izin verici lisanslarda
  (MIT / Apache-2.0 / BSD / ISC / Zlib / BSL-1.0 / OFL-1.1 / Ubuntu-font-1.0).
  Copyleft (GPL/AGPL) bağımlılık yok.
- `r-efi` çoklu lisanslı (`Apache-2.0 OR LGPL-2.1-or-later OR MIT`);
  Apache-2.0 seçeneği kullanılıyor.
- Gömülü yazı tipleri (egui): OFL-1.1 ve Ubuntu Font License metinleri
  `docs/third-party/fonts/` altında dağıtılıyor.

## 4. Kriptografi notları

- Şifreleme R2–R6 ve imza doğrulama RustCrypto primitifleriyle yapılıyor.
- Özel anahtarlar hiçbir zaman loglanmıyor; `SigningMaterial` yalnızca
  bellekte tutuluyor.
- LTV/OCSP/CRL ve zaman damgası verisi çağıran tarafından sağlanıyor;
  çekirdek crate ağ erişimi yapmıyor.
- Rastgelelik `rand`/`getrandom` üzerinden; wasm'de `getrandom/js`.

## 5. Kalan riskler (kabul edilen)

| Risk | Gerekçe |
|---|---|
| 512 MiB belge sınırı yüksek | Taranmış büyük PDF'ler için gerekli; bellek baskısı işletim sistemi tarafından yönetiliyor |
| Harici OpenJPEG (C) | Yalnızca native; BSD-2-Clause, olgun proje; wasm'de saf Rust |
| Bilinen 3 düşük PSNR sapması | Render doğruluğu, güvenlik değil; `KNOWN_PSNR_DEVIATIONS` ile izleniyor |
| `RUSTSEC-2023-0071` (rsa) + `RUSTSEC-2026-0387` (crypto-bigint) zamanlama yan kanalı | Yalnızca `sign_document` (RSA özel anahtarı) yolu etkilenir; doğrulama (açık anahtar) etkilenmez. İmzalama yalnızca güvenilir ortamda yapılmalı. Planlanan düzeltme: cms 0.3 kararlı + rsa 0.10 geçişi. `audit.toml` içinde gerekçeli olarak yok sayıldı |

## 6. Yeniden üretim

```sh
cargo audit
cargo deny check licenses
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

Fuzz: `scripts/fuzz.ps1 -Target all -Seconds 300`
