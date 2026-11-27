#!/bin/bash
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
SHIM="$HERE/target/win7_compat32.o"
REAL_GCC="${IPSW_REAL_GCC:-i686-w64-mingw32-gcc}"
{
  echo "==== CALL ===="
  echo "SHIM: $SHIM"
  echo "EXISTS: $([ -f "$SHIM" ] && echo yes || echo no)"
  echo "FIRST ARGS: $1 $2 $3"
} >> /tmp/w32f.log
if [ -f "$SHIM" ]; then
    exec "$REAL_GCC" "$SHIM" -Wl,--allow-multiple-definition "$@"
else
    exec "$REAL_GCC" "$@"
fi
