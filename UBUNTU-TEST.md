# Ubuntu'da MutaDocs Test Rehberi

Bu rehber, projeyi Ubuntu makinesine taşıyıp test etmenizi sağlar.

## 1. Projeyi taşıma

Windows'ta proje klasörünü `target/` hariç zip'leyin:

```powershell
Compress-Archive -Path D:\projeler\MutaDocs\* -DestinationPath D:\projeler\MutaDocs-src.zip
```

Zip'i Ubuntu makinesine kopyalayın (USB, SCP, paylaşılan klasör) ve açın:

```sh
unzip MutaDocs-src.zip -d ~/MutaDocs
cd ~/MutaDocs
```

## 2. Kurulum ve test (tek komut)

```sh
chmod +x scripts/ubuntu_setup.sh
./scripts/ubuntu_setup.sh
```

Bu betik şunları yapar:
- Sistem paketlerini kurar (build-essential, X11/Wayland, GTK).
- Rust toolchain'i kurar (yoksa).
- wasm32 hedefini ekler.
- fmt, clippy, test, wasm, release build adımlarını sırayla çalıştırır.

## 3. Çalışma testi

```sh
./target/release/pdf_cli info out.pdf
./target/release/pdf_cli render out.pdf 0 /tmp/out.png
ls -la /tmp/out.png

# GUI (masaüstünde, X11/Wayland oturumu gerekir)
./target/release/pdf_gui
```

## 4. Linux paketi oluştur (isteğe bağlı)

```sh
chmod +x scripts/package_linux.sh
./scripts/package_linux.sh
# Çıktı: dist/MutaDocs-0.1.0-linux-x64.tar.gz
```

## 5. İsteğe bağlı: audit / lisans / fuzz

```sh
cargo install cargo-audit cargo-deny cargo-license
cargo audit
cargo deny check licenses

# Fuzz (nightly gerekir)
rustup install nightly
cargo install cargo-fuzz
cd fuzz
cargo +nightly fuzz run fuzz_document -- -max_total_time=60
```

## Notlar

- `pdf_gui` SSH üzerinden (headless) çalışmaz; fiziksel masaüstünde veya X11 forwarding ile test edin.
- `cargo audit` için internet gerekir.
- Hata alırsanız `error:` satırlarını paylaşın.
