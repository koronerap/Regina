#!/usr/bin/env bash
# Regina geliştirme ortamı (Linux / macOS).
#
# Linux: FFmpeg 9.0 paylaşımlı derlemesini (BtbN / FFmpeg-Builds) ~/.local/share/regina-dev/ffmpeg
#        altına indirir; sistem bağımlılıklarını (clang, ALSA, GTK, X11/Wayland) apt ile kurar.
# macOS: Homebrew ile ffmpeg, pkg-config ve llvm kurar.
#
# Kullanım: ./scripts/setup-dev.sh   (ardından: source ~/.local/share/regina-dev/env.sh)
set -euo pipefail

FFMPEG_VERSION="${FFMPEG_VERSION:-9.0}"
DEV_DIR="${REGINA_DEV_DIR:-$HOME/.local/share/regina-dev}"
mkdir -p "$DEV_DIR"
ENV_FILE="$DEV_DIR/env.sh"

case "$(uname -s)" in
  Linux)
    if command -v apt-get >/dev/null; then
      sudo apt-get update
      sudo apt-get install -y --no-install-recommends \
        clang libclang-dev pkg-config curl xz-utils \
        libasound2-dev libgtk-3-dev libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
        libvulkan1 mesa-vulkan-drivers
    fi
    FF_DIR="$DEV_DIR/ffmpeg"
    if [ ! -d "$FF_DIR/include" ]; then
      NAME="ffmpeg-n${FFMPEG_VERSION}-latest-linux64-gpl-shared-${FFMPEG_VERSION}"
      URL="https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/${NAME}.tar.xz"
      echo "==> FFmpeg indiriliyor: $URL"
      curl -fsSL "$URL" -o "$DEV_DIR/ffmpeg.tar.xz"
      rm -rf "$FF_DIR" && mkdir -p "$FF_DIR"
      tar -xJf "$DEV_DIR/ffmpeg.tar.xz" -C "$FF_DIR" --strip-components=1
      rm "$DEV_DIR/ffmpeg.tar.xz"
    fi
    cat > "$ENV_FILE" <<EOF
export FFMPEG_DIR="$FF_DIR"
export PKG_CONFIG_PATH="$FF_DIR/lib/pkgconfig:\${PKG_CONFIG_PATH:-}"
export LD_LIBRARY_PATH="$FF_DIR/lib:\${LD_LIBRARY_PATH:-}"
EOF
    ;;
  Darwin)
    brew install ffmpeg pkg-config llvm
    PREFIX="$(brew --prefix ffmpeg)"
    cat > "$ENV_FILE" <<EOF
export FFMPEG_DIR="$PREFIX"
export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig:\${PKG_CONFIG_PATH:-}"
export LIBCLANG_PATH="$(brew --prefix llvm)/lib"
EOF
    ;;
  *)
    echo "Desteklenmeyen sistem: $(uname -s)" >&2
    exit 1
    ;;
esac

echo "==> Ortam dosyası: $ENV_FILE"
echo "    source $ENV_FILE && cargo build --release -p regina-app"
