#!/usr/bin/env bash
# MutaDocs — Linux x64 paketleme (tar.gz)
# Kullanım (Ubuntu'da, release build sonrası):
#   chmod +x scripts/package_linux.sh
#   ./scripts/package_linux.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="${1:-0.1.0}"
OUT_DIR="$ROOT/dist/linux-x64"
ARCHIVE="$ROOT/dist/MutaDocs-${VERSION}-linux-x64.tar.gz"

echo "=== MutaDocs Linux Package ==="
echo "Sürüm: $VERSION"

# Release build (gerekirse)
if [ ! -f "$ROOT/target/release/pdf_cli" ] || [ ! -f "$ROOT/target/release/pdf_gui" ]; then
  echo ">>> Release build çalıştırılıyor..."
  cargo build --workspace --release
fi

rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"

cp "$ROOT/target/release/pdf_cli" "$OUT_DIR/MutaDocs-cli"
cp "$ROOT/target/release/pdf_gui" "$OUT_DIR/MutaDocs"
chmod +x "$OUT_DIR/MutaDocs-cli" "$OUT_DIR/MutaDocs"

cp "$ROOT/README.md" "$OUT_DIR/README.md"
cp "$ROOT/CHANGELOG.md" "$OUT_DIR/CHANGELOG.md"
cp "$ROOT/THIRD-PARTY-NOTICES.md" "$OUT_DIR/THIRD-PARTY-NOTICES.md"
cp "$ROOT/LICENSE-MIT" "$OUT_DIR/LICENSE-MIT"
cp "$ROOT/LICENSE-APACHE" "$OUT_DIR/LICENSE-APACHE"

mkdir -p "$OUT_DIR/docs/third-party/fonts"
cp "$ROOT/docs/third-party/fonts/"* "$OUT_DIR/docs/third-party/fonts/"

# tar.gz oluştur
mkdir -p "$ROOT/dist"
rm -f "$ARCHIVE"
tar -czf "$ARCHIVE" -C "$ROOT/dist" "linux-x64"

echo
echo "Paket: $OUT_DIR"
echo "Arşiv: $ARCHIVE"
ls -lh "$ARCHIVE"
