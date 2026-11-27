#!/bin/bash
# Linux -> Windows 交叉编译用的链接器包装脚本
#
# 把 Win7 兼容层的目标文件放到链接命令行最前面，
# 让它定义的 __imp_XXX 符号（以及同名函数本体）优先于系统导入库被解析，
# 从而使 PE 导入表里不再出现 Win8+/Win10+ 才有的 API。
#
# 用法：在 .cargo/config.toml 里把 linker 指向本脚本。

set -e

HERE="$(cd "$(dirname "$0")" && pwd)"
SHIM="$HERE/target/win7_compat.o"
REAL_GCC="${IPSW_REAL_GCC:-x86_64-w64-mingw32-gcc}"

if [ -f "$SHIM" ]; then
    exec "$REAL_GCC" "$SHIM" -Wl,--allow-multiple-definition "$@"
else
    echo "警告：未找到 $SHIM，Win7 兼容层未启用" >&2
    exec "$REAL_GCC" "$@"
fi
