# Güvenlik Politikası

Bu belge, MutaDocs / `pdf_core` PDF motorunun güvenlik açığı bildirim
sürecini, desteklenen sürümleri ve güvenlik tasarım ilkelerini tanımlar.

## Desteklenen sürümler

| Sürüm | Güvenlik desteği |
|---|---|
| `0.1.x` (mevcut) | Aktif — düzeltmeler yayımlanır |
| `0.0.x` | Desteklenmez |

Sürüm numaralandırma politikası için `docs/VERSIONING.md` dosyasına bakın.

## Açık bildirimi

Güvenlik açığını **herkese açık issue olarak açmayın**. Bunun yerine:

- E-posta: `tastay2@gmail.com` *(yayın öncesi gerçek adresle değiştirin)*
- Konu satırı: `[SECURITY] <kısa başlık>`
- İçerik: etkilenen sürüm, yeniden üretim adımları, etki değerlendirmesi,
  varsa PoC dosyası (mümkünse şifreli ek).

**Yanıt süresi hedefi:** 3 iş günü içinde ilk yanıt, 30 gün içinde düzeltme
veya azaltma planı. Koordineli açıklama (disclosure) için düzeltme
yayımından sonra 90 günlük pencere uygulanır.

## Güvenlik tasarım ilkeleri

- **Bellek güvenliği:** Motor `#![forbid(unsafe_code)]` yaklaşımıyla saf Rust
  olarak yazılmıştır; `unsafe` blok yoktur. Harici C bağımlılığı yalnızca
  native JPEG 2000 (`openjpeg-sys`) tarafındadır; wasm hedefinde saf Rust
  `openjp2` kullanılır.
- **Girdi sınırları:** Belge boyutu (`MAX_PDF_SIZE`), akış açma boyutu, form
  XObject iç içe geçme derinliği (`MAX_FORM_DEPTH`), sayfa ağacı derinliği ve
  görüntü çözünürlüğü sınırlandırılır. Aşırı/NaN koordinatlar render
  güvenliği için sınırlanır.
- **Kriptografi:** Şifreleme (R2–R6) ve imza doğrulama RustCrypto
  primitifleriyle yapılır. Özel anahtar hiçbir zaman loglanmaz.
- **Ağ erişimi:** Çekirdek crate ağ erişimi yapmaz. LTV/OCSP/CRL ve zaman
  damgası özellikleri çağıran uygulama tarafından beslenir.
- **WASM:** Tarayıcı hedefinde dosya sistemi/ağ erişimi yoktur; yalnızca
  verilen baytlar işlenir.

## Bağımlılık güvenliği

- `cargo audit` her sürüm öncesi ve CI'da çalıştırılır.
- `cargo deny` (veya `cargo license`) ile lisans uyumluluğu denetlenir.
- Bilinen açıklar `docs/RELEASE-CHECKLIST.md` içinde kayıt altına alınır;
  kabul edilen riskler gerekçesiyle belgelenir.

## Kapsam dışı

- Üçüncü taraf PDF dosyalarının içeriğinden doğan telif/veri sorumluluğu.
- İşletim sistemi, GPU sürücüsü veya tarayıcı kaynaklı açıklar.
- Kullanıcı tarafından sağlanan özel anahtarların saklanması.

## Teşekkür

Sorumlu açıklama yapan araştırmacılar, izin verildiği ölçüde sürüm
notlarında anılır.
