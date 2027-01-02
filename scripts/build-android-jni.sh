#!/usr/bin/env bash
set -euo pipefail

# Build liblumina_ffi.so JNI libraries + generated Kotlin UniFFI bindings for Android & Android TV.
# Usage:
#   ./scripts/build-android-jni.sh                # Builds arm64-v8a + x86_64
#   ./scripts/build-android-jni.sh --arm64-only   # Builds arm64-v8a only

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

ARM64_ONLY=0
if [[ "${1:-}" == "--arm64-only" ]]; then
  ARM64_ONLY=1
fi

ANDROID_APP_DIR="$ROOT_DIR/clients/android/app"
JNI_LIBS_DIR="$ANDROID_APP_DIR/src/main/jniLibs"
KOTLIN_GEN_DIR="$ANDROID_APP_DIR/src/main/java"

mkdir -p "$JNI_LIBS_DIR" "$KOTLIN_GEN_DIR"

if [[ "$(uname -s)" == "Darwin" ]]; then
  HOST_LIB_EXT="dylib"
elif [[ "$(uname -s)" == "Linux" ]]; then
  HOST_LIB_EXT="so"
else
  HOST_LIB_EXT="dll"
fi

echo "==> [1/3] Building host lumina-ffi & generating Kotlin UniFFI bindings..."
cargo build -p lumina-ffi --release
if [[ "$HOST_LIB_EXT" == "dll" ]]; then
  HOST_LIB="$ROOT_DIR/target/release/lumina_ffi.dll"
else
  HOST_LIB="$ROOT_DIR/target/release/liblumina_ffi.$HOST_LIB_EXT"
fi

cargo run -p lumina-ffi --release --bin lumina-bindgen -- generate \
  --library "$HOST_LIB" \
  --language kotlin \
  --out-dir "$KOTLIN_GEN_DIR"

if [[ "$ARM64_ONLY" -eq 1 ]]; then
  RUST_TARGETS=("aarch64-linux-android")
  NDK_ABIS=("-t" "arm64-v8a")
else
  RUST_TARGETS=("aarch64-linux-android" "x86_64-linux-android")
  NDK_ABIS=("-t" "arm64-v8a" "-t" "x86_64")
fi

echo "==> [2/3] Installing Rust Android targets (${RUST_TARGETS[*]})..."
rustup target add "${RUST_TARGETS[@]}"

echo "==> [3/3] Cross-compiling liblumina_ffi.so via cargo-ndk (API 26+)..."
cargo ndk "${NDK_ABIS[@]}" --platform 26 -o "$JNI_LIBS_DIR" build -p lumina-ffi --release

echo "==> Successfully generated Android & Android TV native libraries:"
find "$JNI_LIBS_DIR" -name "liblumina_ffi.so" -exec ls -lh {} +
