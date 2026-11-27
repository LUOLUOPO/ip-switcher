#!/usr/bin/env bash
# 构建 Windows 版 IP 配置切换器（x64 + x86）
set -e

export PATH="/root/.cargo/bin:$PATH"
cd "$(dirname "$0")"

OUT="dist"
mkdir -p "$OUT"

build_target() {
    local triple="$1"
    local label="$2"
    echo ">>> 编译 $label ($triple)"
    cargo build --release --target "$triple"
    local src="target/$triple/release/IPSwitcher.exe"
    if [ -f "$src" ]; then
        cp "$src" "$OUT/IPSwitcher-$label.exe"
        ls -lh "$OUT/IPSwitcher-$label.exe"
    else
        echo "!!! 未生成 $src"
        return 1
    fi
}

build_target x86_64-pc-windows-gnu "x64"

if rustup target list --installed | grep -q i686-pc-windows-gnu; then
    build_target i686-pc-windows-gnu "x86"
else
    echo "(跳过 x86：未安装 i686-pc-windows-gnu 目标)"
fi

echo
echo "=== 构建完成 ==="
ls -lh "$OUT"
file "$OUT"/*.exe

echo
echo "=== Win7 兼容性自检 ==="
for f in "$OUT"/*.exe; do
    echo "--- $f ---"
    BAD=0
    for d in "api-ms-win-core-synch-l1-2-0" "bcryptprimitives" "combase" "api-ms-win-core-winrt-error"; do
        if objdump -p "$f" 2>/dev/null | grep -q "DLL Name: $d"; then
            echo "  ⚠ 仍依赖 $d"
            BAD=1
        fi
    done
    [ $BAD -eq 0 ] && echo "  ✓ 无 Win8+/Win10+ 专属依赖"
done
