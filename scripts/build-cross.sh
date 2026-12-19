#!/usr/bin/env bash
set -euo pipefail

# 墨连 (MoLian) Linux 多架构静态交叉编译脚本 (含路由器 ARM/ARM64/MIPS/MIPSEL)
# 前置依赖: rustup, cross (cargo install cross), 可选 upx

TARGETS=(
  "x86_64-unknown-linux-musl"
  "aarch64-unknown-linux-musl"
  "armv7-unknown-linux-musleabihf"
  "arm-unknown-linux-musleabi"
  "mips-unknown-linux-musl"
  "mipsel-unknown-linux-musl"
)

mkdir -p dist/bin

for target in "${TARGETS[@]}"; do
  echo "==> Building molian-client for $target"
  cross build --release --target "$target" -p molian-client
  src="target/$target/release/molian-client"
  dst="dist/bin/molian-client-$target"
  cp "$src" "$dst"
  if command -v upx >/dev/null 2>&1; then
    upx --best --lzma "$dst" || true
  fi
done

echo "==> Done. Artifacts in dist/bin/"
