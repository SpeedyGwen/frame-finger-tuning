#!/bin/sh
# Build the Linux x64 PC side (FrameFingerTuning GUI, FrameCurlAuto
# relay, driver_framecurl_link.so) from a headset ARM64 package.
# The headset side is unchanged and is already Linux: build it on a
# Steam Frame with scripts/build-headset.sh and pass the resulting
# FrameFingerTuning-ARM64.tar.gz as $1 (or set FRAME_BUNDLE).
#
# For a compile-only smoke test without a real headset package,
# FRAME_DUMMY_BUNDLE=1 generates a minimal gzip tarball (payload.json
# only). The launcher --check then verifies the dummy, not a real
# release -- never ship a dummy build.
set -eu
cd "$(dirname "$0")/.."

pkg=${1:-${FRAME_BUNDLE:-}}
if [ -z "$pkg" ] && [ -f ../FrameFingerTuning-ARM64.tar.gz ]; then
    pkg=../FrameFingerTuning-ARM64.tar.gz
fi
if [ -z "$pkg" ] && [ "$FRAME_DUMMY_BUNDLE" = 1 ]; then
    echo "WARNING: generating dummy bundle for compile smoke test only" >&2
    mkdir -p build/dummy
    printf '{"name":"frame-finger-tuning-dummy"}\n' > build/dummy/payload.json
    pkg=build/dummy-bundle.tar.gz
    tar -czf "$pkg" -C build/dummy payload.json
fi
[ -n "$pkg" ] && [ -f "$pkg" ] || {
    echo "Missing headset ARM64 package. Build it on a Steam Frame with:" >&2
    echo "  sh scripts/build-headset.sh" >&2
    echo "then pass the resulting FrameFingerTuning-ARM64.tar.gz." >&2
    exit 1
}
pkg=$(readlink -f "$pkg")
dist=$(pwd)/build/linux
target=$dist/target
mkdir -p "$dist"

export CARGO_TARGET_DIR="$target"
export FRAME_BUNDLE="$pkg"
export FRAME_SHA=$(sha256sum "$pkg" | cut -d' ' -f1)
export FRAME_PC_DRIVER="$dist/driver_framecurl_link.so"
export FRAME_AUTO="$target/release/FrameCurlAuto"
# The headset selects a release generation by the SHA-256 of the
# sorted ASCII payload manifest, exactly as build-windows.ps1 does.
payload=$(tar -xOf "$pkg" payload.json) || {
    echo "Headset package has no payload.json" >&2
    exit 1
}
export FRAME_RELEASE=$(printf '%s' "$payload" | sha256sum | cut -d' ' -f1)
printf 'Release generation: %s\n' "$FRAME_RELEASE"

rustc --edition 2021 --crate-type cdylib -C opt-level=2 -C panic=abort \
    -C strip=symbols src/curl/pc.rs -o "$FRAME_PC_DRIVER"
echo "Built $FRAME_PC_DRIVER"

cargo build --locked --release --bin FrameCurlAuto
cargo build --locked --release --bin FrameFingerTuning
cargo test --locked --release

rustc --edition 2021 --test src/curl/lib.rs -o "$dist/curl-tests"
"$dist/curl-tests"
rustc --edition 2021 --test src/curl/pc.rs -o "$dist/pc-driver-tests"
"$dist/pc-driver-tests"

launcher="$target/release/FrameFingerTuning"
check=$("$launcher" --check)
expected="$(stat -c %s "$pkg") bytes   SHA256 $FRAME_SHA"
[ "$check" = "$expected" ] || {
    echo "Embedded archive metadata mismatch: '$check' != '$expected'" >&2
    exit 1
}
echo "Verified $check"
echo "Built $launcher"
