#!/bin/sh
# Compiles the Win32 shim with MinGW and runs its test under Wine, for work on Linux. Needs mingw-w64; wine and a
# display are optional. The files go to blood/target/.
set -eu
cd "$(dirname "$0")/../blood"
mkdir -p target
x86_64-w64-mingw32-gcc -std=gnu2x -O2 -Wall -Wextra -Werror platform/win/idi_test.c -o target/idi_test.exe \
    -lhid -lcfgmgr32 -lole32 -luuid -lshell32 -luser32 -ladvapi32
echo "The shim compiles."
wine=$(command -v wine64 || ls /usr/lib/wine/wine64 2>/dev/null || command -v wine || true)
if [ -z "$wine" ] || [ -z "${DISPLAY:-}" ]; then
    echo "Not run: that needs wine and a display."
    exit 0
fi
# Ubuntu's wine crashes at start when TMPDIR is set.
env -u TMPDIR WINEPREFIX="${WINEPREFIX:-$PWD/target/wine}" WINEDEBUG=-all timeout 60 "$wine" target/idi_test.exe
