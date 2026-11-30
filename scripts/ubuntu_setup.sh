#!/usr/bin/env bash
# MutaDocs — Ubuntu kurulum ve doğrulama betiği
# Kullanım:
#   chmod +x scripts/ubuntu_setup.sh
#   ./scripts/ubuntu_setup.sh
#
# Gereksinimler: internet bağlantısı, sudo yetkisi.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

echo "=== MutaDocs Ubuntu Setup ==="
echo "Proje kökü: $ROOT"

# ---------- 1. Sistem paketleri ----------
echo ">>> Sistem paketleri kuruluyor..."
sudo apt update
sudo apt install -y \
  build-essential pkg-config curl git \
  libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
  libgl1-mesa-dev libxcb-render0-dev libxcb-shape0-dev \
  libxcb-xfixes0-dev libxkbcommon-dev \
  libwayland-dev libxkbcommon-x11-dev \
  libgtk-3-dev libssl-dev

# ---------- 2. Rust toolchain ----------
if ! command -v cargo >/dev/null 2>&1; then
  echo ">>> Rust kuruluyor..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  source "$HOME/.cargo/env"
else
  echo ">>> Rust zaten kurulu: $(rustc --version)"
fi
source "$HOME/.cargo/env" 2>/dev/null || true

rustup default stable
rustup target add wasm32-unknown-unknown

# ---------- 3. Doğrulama ----------
export RUSTFLAGS="-D warnings"

step() { echo; echo "========== $1 =========="; }

step "fmt"
cargo fmt --all -- --check

step "clippy (native)"
cargo clippy --workspace --all-targets --all-features -- -D warnings

step "test"
cargo test --workspace --all-features

step "wasm check"
cargo check -p pdf_core --target wasm32-unknown-unknown --features wasm

step "wasm clippy"
cargo clippy -p pdf_core --target wasm32-unknown-unknown --features wasm -- -D warnings

step "release build (native)"
cargo build --workspace --release

step "release build (wasm)"
cargo build -p pdf_core --target wasm32-unknown-unknown --features wasm --release

echo
echo "=== TÜM DOĞRULAMALAR BAŞARILI ==="
echo "CLI:   ./target/release/pdf_cli"
echo "GUI:   ./target/release/pdf_gui  (X11/Wayland oturumu gerekir)"
echo
echo "Çalışma testi:"
echo "  ./target/release/pdf_cli info out.pdf"
echo "  ./target/release/pdf_cli render out.pdf 0 /tmp/out.png"
