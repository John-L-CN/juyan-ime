#!/usr/bin/env bash
# 巨眼输入法 · Switch(Ubuntu) 启动脚本
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "$DIR/juyan-ime" --config "$DIR/config.toml" --width 1280 --height 720 "$@"
