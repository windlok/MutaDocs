# QA ve Test Matrisi

Bu belge, `pdf_core` / `pdf_cli` / `pdf_gui` için test kapsamını ve kabul
kriterlerini tanımlar.

## Otomatik test katmanları

| Katman | Komut | Kapsam |
|---|---|---|
| Birim testleri | `cargo test -p pdf_core --lib` | Parser, filtre, font, render, yazıcı, şifreleme |
| Entegrasyon | `cargo test -p pdf_core --test integration` | Uçtan uca PDF okuma/yazma |
| Regresyon | `cargo test -p pdf_core --test regression` | Bilinen hata senaryoları |
| Doc-test | `cargo test --doc -p pdf_core` | Doküman örnekleri |
| Corpus (yükleme) | `PDF_CORPUS_DIR=... cargo test -p pdf_core --test corpus_harness corpus_loads_without_panic -- --ignored` | 2.600+ gerçek PDF |
| Corpus (render) | `... corpus_renders_all_pages -- --ignored` | Tüm sayfalar panik kontrolü |
| PSNR | `... corpus_compare_to_reference -- --ignored` | Referans renderer ile piksel karşılaştırması |
| Fuzz | `scripts/fuzz.ps1 -Target all -Seconds 60` | Lexer/parser/interpreter/document |

## Kabul kriterleri

- Tüm otomatik testler 0 failed.
- Corpus yükleme/render: 0 hata (bilinen mutool-render edilemeyen dosyalar hariç).
- PSNR: eşik üstü; `KNOWN_PSNR_DEVIATIONS` dışında sapma yok.
- Fuzz: crash/timeout/artifact yok.
- Clippy `-D warnings` hem native hem wasm hedefinde temiz.

## Manuel test matrisi

| Senaryo | Beklenen |
|---|---|
| Metin ağırlıklı PDF (10+ sayfa) | Sayfalar doğru sırada, metin okunur |
| Taranmış PDF (DCT/JPX görüntü) | Görüntü doğru renkte, bozulma yok |
| Şifreli PDF (R4/R6) | Doğru parola ile açılır, yanlış parola reddedilir |
| Form XObject / annotation | Görünüm akışları çizilir |
| Bozuk/kesik PDF | Panik yok; anlamlı hata mesajı |
| Çok büyük sayfa (A0) | Bellek sınırı içinde render; taşma yok |
| Aşırı MediaBox (`100000x100000`) | Piksel sınırına küçültülür; çökme yok |
| Unicode/CID font | Türkçe/UTF-8 metin doğru |
| WASM viewer | Tarayıcıda yükleme + render |

## Performans hedefleri (referans)

- 10 sayfalık metin PDF: ilk sayfa < 300 ms (release, tek çekirdek).
- 100 sayfa toplu render: paralel özellik ile doğrusal ölçeklenme.
- Bellek: sayfa başına < 200 MB (A4, 150 DPI).

## Hata kaydı

Bulunan hatalar öncelik etiketiyle (`P0`–`P3`) izlenir:

- **P0:** Veri kaybı/güvenlik açığı — sürüm engellenir.
- **P1:** Yaygın PDF'lerde yanlış render — sürüm engellenir.
- **P2:** Nadir edge case — bilinen sapma olarak dokümante edilir.
- **P3:** Kozmetik — sonraki sürüm.
