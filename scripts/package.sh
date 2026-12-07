#!/usr/bin/env bash
# Regina'nın taşınabilir Linux / macOS paketini (tar.gz) üretir.
# Önce: ./scripts/setup-dev.sh && source ~/.local/share/regina-dev/env.sh
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="regina-app"))')"
TARGET="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
NAME="Regina-$VERSION-$OS-$(uname -m)"
OUT="dist/$NAME"

if [ "${1:-}" != "--skip-build" ]; then
  echo "==> Release derlemesi"
  cargo build --release -p regina-app -p regina-cli
fi

rm -rf "$OUT" && mkdir -p "$OUT/lib"
cp "$TARGET/release/regina" "$OUT/regina-bin"
cp "$TARGET/release/regina-cli" "$OUT/regina-cli-bin"
cp -R integrations "$OUT/integrations"
cp README.md docs/kullanim.md "$OUT/" 2>/dev/null || true
mkdir -p "$OUT/licenses"
cp crates/regina-app/assets/fonts/*-LICENSE.txt crates/regina-app/assets/icons/LICENSE-PHOSPHOR.txt "$OUT/licenses/"
cp crates/regina-app/assets/regina.png "$OUT/regina.png"
if [ "$OS" = "linux" ]; then
  # Masaüstü girdisi: ~/.local/share/applications altına kopyalanabilir (Exec yolunu düzenleyin)
  cat > "$OUT/regina.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Regina
Comment=Video editor
Exec=regina %f
Icon=regina
Categories=AudioVideo;Video;AudioVideoEditing;
MimeType=application/x-regina;
Terminal=false
DESKTOP
fi
if [ "$OS" = "darwin" ] && command -v iconutil >/dev/null 2>&1 && command -v sips >/dev/null 2>&1; then
  ICONSET="$(mktemp -d)/regina.iconset"
  mkdir -p "$ICONSET"
  for s in 16 32 128 256 512; do
    sips -z $s $s crates/regina-app/assets/regina.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
    d=$((s * 2))
    if [ $d -le 512 ]; then
      sips -z $d $d crates/regina-app/assets/regina.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
    fi
  done
  iconutil -c icns "$ICONSET" -o "$OUT/regina.icns"
fi
if [ "$OS" = "linux" ] && [ -n "${FFMPEG_DIR:-}" ]; then
  cp -a "$FFMPEG_DIR"/lib/lib{avcodec,avformat,avutil,avdevice,avfilter,swscale,swresample}.so* "$OUT/lib/" 2>/dev/null || true
fi
cat > "$OUT/regina" <<'EOF'
#!/usr/bin/env bash
DIR="$(cd "$(dirname "$0")" && pwd)"
export LD_LIBRARY_PATH="$DIR/lib:${LD_LIBRARY_PATH:-}"
exec "$DIR/regina-bin" "$@"
EOF
cat > "$OUT/regina-cli" <<'EOF'
#!/usr/bin/env bash
DIR="$(cd "$(dirname "$0")" && pwd)"
export LD_LIBRARY_PATH="$DIR/lib:${LD_LIBRARY_PATH:-}"
exec "$DIR/regina-cli-bin" "$@"
EOF
chmod +x "$OUT/regina" "$OUT/regina-bin" "$OUT/regina-cli" "$OUT/regina-cli-bin"
tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
echo "==> Paket hazır: dist/$NAME.tar.gz"
