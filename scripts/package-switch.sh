#!/usr/bin/env bash
# 打包 Nintendo Switch (Ubuntu aarch64) 版本
#
# 用法：scripts/package-switch.sh [版本号]
# 产物：dist/juyan-ime-<版本>-aarch64-linux.tar.gz
#
# 前置（Debian/Ubuntu 主机）：
#   rustup target add aarch64-unknown-linux-gnu
#   sudo apt install gcc-aarch64-linux-gnu
#   # 交叉编译 winit 的 X11 依赖需要 arm64 的多架构库：
#   sudo dpkg --add-architecture arm64
#   sudo apt install libx11-xcb-dev:arm64 libxcb1-dev:arm64 libx11-dev:arm64
set -euo pipefail

VERSION="${1:-$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)}"
TARGET="aarch64-unknown-linux-gnu"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/dist/juyan-ime-${VERSION}-aarch64-linux"
TARBALL="$ROOT/dist/juyan-ime-${VERSION}-aarch64-linux.tar.gz"

cd "$ROOT"

export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_PATH="/usr/lib/aarch64-linux-gnu/pkgconfig:${PKG_CONFIG_PATH:-}"
export PKG_CONFIG_LIBDIR="/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig"

echo "==> 交叉编译 $TARGET"
cargo build --release --target "$TARGET"

echo "==> 组装 $OUT"
rm -rf "$OUT" "$TARBALL"
mkdir -p "$OUT"
cp "target/$TARGET/release/juyan-ime" "$OUT/" 2>/dev/null \
  || cp "${CARGO_TARGET_DIR:-target}/$TARGET/release/juyan-ime" "$OUT/"
cp dist/switch/config.toml dist/switch/run.sh dist/switch/99-juyan-ime.rules \
   dist/switch/juyan-ime.desktop dist/switch/README-SWITCH.md "$OUT/"
chmod +x "$OUT/run.sh" "$OUT/juyan-ime"

echo "==> 校验产物"
file "$OUT/juyan-ime"
aarch64-linux-gnu-objdump -p "$OUT/juyan-ime" 2>/dev/null \
  | grep -o 'GLIBC_[0-9.]*' | sort -u -V | tail -1 | sed 's/^/    需要 /'

echo "==> 打包 $TARBALL"
tar -czf "$TARBALL" -C "$ROOT/dist" "$(basename "$OUT")"
ls -lh "$TARBALL"
