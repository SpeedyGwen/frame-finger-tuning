#!/bin/sh
# Run on a Steam Frame ARM64 development system. Does not register a driver.
set -eu
cd "$(dirname "$0")/.."
[ "$(uname -s):$(uname -m)" = Linux:aarch64 ] || { echo 'Linux ARM64 required.' >&2; exit 1; }
out=build/community-arm64
mkdir -p "$out"
stage=$(mktemp -d "$out/run.XXXXXXXX")
for check in finger-smoothing-test frame-steady-zero-test frame-finger-bank-test frame-learn-result-test test-separation frame-settings-profile-test frame-settings-compat-test finger-deadzone-test; do
  g++ -std=c++17 -Wall -Wextra -Werror -O2 "src/correction/$check.cpp" -o "$stage/$check"
  "$stage/$check"
done
g++ -std=c++17 -Wall -Wextra -Werror -O2 src/diagnostics/panel-lifecycle-test.cpp -o "$stage/panel-test"
"$stage/panel-test"
FRAME_CURL=1 CURL_CROSS=0 FRAME_FINGER_RELEASE=1 FRAME_COMPAT_STRUCTURAL_AUDIT=1 FRAME_COMPAT_OBSERVATION_UI=1 sh scripts/build-frame-finger.sh "$stage/release"
strip --strip-unneeded "$stage/release/driver_frame_finger_standalone.so" "$stage/release/frame-finger-settings-beta" "$stage/release/frame-release-dashboard"
python3 scripts/package-frame-runtime-candidate.py "$stage/release" "$stage/base.tar.gz"
python3 scripts/package-curl.py "$stage/base.tar.gz" "$stage/FrameFingerTuning-ARM64.tar.gz"
python3 -B scripts/test-manage-head.py "$stage/FrameFingerTuning-ARM64.tar.gz"
sha256sum "$stage/FrameFingerTuning-ARM64.tar.gz"
