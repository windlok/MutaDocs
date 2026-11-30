# Sürüm Kontrol Listesi (Release Checklist)

Her sürüm öncesi aşağıdaki adımlar eksiksiz tamamlanmalıdır. Bir madde
uygulanamıyorsa gerekçesiyle birlikte "İstisna" olarak kaydedilir.

## 1. Kod kalitesi

- [ ] `cargo fmt --all -- --check` temiz.
- [ ] `cargo clippy --workspace --all-targets --all-features -- -D warnings` temiz.
- [ ] `cargo test --workspace --all-features` yeşil (0 failed).
- [ ] `cargo check -p pdf_core --target wasm32-unknown-unknown --features wasm` temiz.
- [ ] `cargo clippy -p pdf_core --target wasm32-unknown-unknown --features wasm -- -D warnings` temiz.
- [ ] `cargo build --workspace --release` başarılı.
- [ ] `cargo build -p pdf_core --target wasm32-unknown-unknown --features wasm --release` başarılı.

## 2. Güvenlik ve lisans

- [ ] `cargo audit` çalıştırıldı; kritik/yüksek açık yok veya gerekçeli istisna var.
- [ ] `cargo deny check licenses` (veya `cargo license`) temiz; copyleft yok.
- [ ] `THIRD-PARTY-NOTICES.md` güncel (yeni bağımlılıklar eklendi).
- [ ] `unsafe` blok taraması: `rg "unsafe" crates/` beklenen sonuç (yok).
- [ ] Gizli anahtar/token/sertifika repoda yok (`rg -i "BEGIN (RSA|EC|PRIVATE)"`).
- [ ] `docs/SECURITY-AUDIT.md` güncel; yeni bulgu/düzeltme işlendi.
- [ ] Bellek sınırları doğrulandı: `MAX_PDF_SIZE`, render piksel sınırı (40 MP),
      akış açma sınırı.

## 3. Corpus / render kalitesi

- [ ] `corpus_loads_without_panic` temiz (0 hata).
- [ ] `corpus_renders_all_pages` temiz (0 hata).
- [ ] `corpus_compare_to_reference` (PSNR) çalıştırıldı; yeni regresyon yok.
- [ ] Bilinen sapmalar (`KNOWN_PSNR_DEVIATIONS`) gözden geçirildi; artış/azalış yok.
- [ ] Fuzz hedefleri en az 60 sn çalıştırıldı; crash/artifact yok.

## 4. Paketleme

- [ ] `scripts/package_gui.ps1 -Version X.Y.Z` çalıştırıldı.
- [ ] `dist/win-x64/MutaDocs.exe` açılıyor; PDF açma/sayfa/zoom çalışıyor.
- [ ] `dist/MutaDocs-X.Y.Z-win-x64.zip` üretildi; README + lisans dosyaları içinde.
- [ ] Sürüm numarası `Cargo.toml` ve paket adıyla uyumlu.

## 5. Dokümantasyon

- [ ] `README.md` güncel (yeni özellik/komut).
- [ ] `CHANGELOG.md` sürüm girdisi eklendi.
- [ ] `docs/SECURITY.md`, `docs/VERSIONING.md` güncel.
- [ ] Yasal metinler (`docs/legal/`) güncel; şirket/iletişim bilgileri doğru.
- [ ] Lisans dosyaları (`LICENSE-MIT`, `LICENSE-APACHE`) mevcut.

## 6. Yayın

- [ ] Git etiketi `vX.Y.Z` oluşturuldu.
- [ ] Sürüm notları yayımlandı.
- [ ] Paket imzalandı (kod imzalama sertifikası varsa).
- [ ] Yayın sonrası smoke test (temiz makinede kurulum/açılış).
- [ ] Geri alma (rollback) planı hazır.

## İstisna kaydı

| Tarih | Madde | Gerekçe | Onaylayan |
|---|---|---|---|
| | | | |
