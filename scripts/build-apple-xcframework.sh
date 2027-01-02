#!/usr/bin/env bash
set -euo pipefail

# Build LuminaCoreFFI.xcframework + generated Swift UniFFI bindings for iOS, iPadOS & tvOS.
# Usage:
#   ./scripts/build-apple-xcframework.sh            # Full 4-slice XCFramework (device + simulator for iOS & tvOS)
#   ./scripts/build-apple-xcframework.sh --sim-only # Fast 2-slice Simulator XCFramework (aarch64-apple-ios-sim + aarch64-apple-tvos-sim)

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

SIM_ONLY=0
if [[ "${1:-}" == "--sim-only" ]]; then
  SIM_ONLY=1
fi

export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-17.0}"
export TVOS_DEPLOYMENT_TARGET="${TVOS_DEPLOYMENT_TARGET:-17.0}"

APPLE_DIR="$ROOT_DIR/clients/apple"
GEN_SWIFT_DIR="$APPLE_DIR/Sources/Generated"
FW_OUT_DIR="$APPLE_DIR/Frameworks"
XCFRAMEWORK_OUT="$FW_OUT_DIR/LuminaCoreFFI.xcframework"
BINDGEN_STAGE="$ROOT_DIR/target/uniffi-apple-stage"
HEADERS_STAGE="$BINDGEN_STAGE/headers"

rm -rf "$BINDGEN_STAGE" "$XCFRAMEWORK_OUT"
mkdir -p "$GEN_SWIFT_DIR" "$FW_OUT_DIR" "$HEADERS_STAGE"

echo "==> [1/4] Building host lumina-ffi dylib & running lumina-bindgen (Swift)..."
cargo build -p lumina-ffi --release
cargo run -p lumina-ffi --release --bin lumina-bindgen -- generate \
  --library "$ROOT_DIR/target/release/liblumina_ffi.dylib" \
  --language swift \
  --out-dir "$BINDGEN_STAGE"

cp -f "$BINDGEN_STAGE/lumina_ffi.swift" "$GEN_SWIFT_DIR/lumina_ffi.swift"
cp -f "$BINDGEN_STAGE/lumina_ffiFFI.h" "$HEADERS_STAGE/lumina_ffiFFI.h"
cp -f "$BINDGEN_STAGE/lumina_ffiFFI.modulemap" "$HEADERS_STAGE/module.modulemap"

if [[ "$SIM_ONLY" -eq 1 ]]; then
  TARGETS=(
    "aarch64-apple-ios-sim"
    "aarch64-apple-tvos-sim"
  )
else
  TARGETS=(
    "aarch64-apple-ios"
    "aarch64-apple-ios-sim"
    "aarch64-apple-tvos"
    "aarch64-apple-tvos-sim"
  )
fi

echo "==> [2/4] Ensuring Rust Apple targets are installed: ${TARGETS[*]}..."
rustup target add "${TARGETS[@]}"

echo "==> [3/4] Cross-compiling lumina-ffi static libraries..."
XCF_ARGS=()
for target in "${TARGETS[@]}"; do
  echo "    -> cargo build -p lumina-ffi --release --target $target"
  cargo build -p lumina-ffi --release --target "$target"
  XCF_ARGS+=("-library" "$ROOT_DIR/target/$target/release/liblumina_ffi.a" "-headers" "$HEADERS_STAGE")
done

echo "==> [4/4] Packaging $XCFRAMEWORK_OUT..."
xcodebuild -create-xcframework \
  "${XCF_ARGS[@]}" \
  -output "$XCFRAMEWORK_OUT"

echo "==> Successfully generated:"
echo "    Swift bindings : $GEN_SWIFT_DIR/lumina_ffi.swift"
echo "    XCFramework    : $XCFRAMEWORK_OUT"
