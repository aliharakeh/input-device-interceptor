#!/bin/sh
# Builds the Blood version of the app for Linux into blood/target/linux/: the program and libwgpu_native.so, which
# must stay beside each other. Copy that folder to install it.
#
# Needs Blood 0.0.25, Clang 19 or newer, wgpu-native v29, and the development packages for Wayland, XCB, xkbcommon,
# FreeType, HarfBuzz and Fontconfig (see README.md).
#
#   CC             Clang to use (default: the newest clang-NN, or clang)
#   WGPU_NATIVE    the unpacked wgpu-native release, with include/ and lib/ (default: /usr/local)
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/blood/target/linux"
wgpu=${WGPU_NATIVE:-/usr/local}
cc=${CC:-}
if [ -z "$cc" ]; then
    for n in 22 21 20 19; do
        if command -v "clang-$n" >/dev/null; then cc="clang-$n"; break; fi
    done
fi
cc=$(command -v "${cc:-clang}") || { echo "Clang 19 or newer is needed." >&2; exit 1; }
[ -f "$wgpu/lib/libwgpu_native.so" ] || { echo "No wgpu-native in $wgpu; set WGPU_NATIVE." >&2; exit 1; }

mkdir -p "$out"
# Blood clears the include variables, so the compiler gets the paths this way. $ORIGIN makes the program find its
# library in its own folder.
wrapper="$root/blood/target/cc"
cat > "$wrapper" <<EOF
#!/bin/sh
exec "$cc" -DUI_LINUX_HAS_WGPU=1 "-I$wgpu/include" "-L$wgpu/lib" '-Wl,-rpath,\$ORIGIN' "\$@"
EOF
chmod +x "$wrapper"

cd "$root/blood"
blood pkg fetch
if [ "${1:-}" != "--no-checks" ]; then
    blood check
    blood test
fi
BLOOD_CC="$wrapper" blood build idi.app.main -o target/linux/input-device-interceptor
cp -L "$wgpu/lib/libwgpu_native.so" "$out/"
echo "Built blood/target/linux/input-device-interceptor"
