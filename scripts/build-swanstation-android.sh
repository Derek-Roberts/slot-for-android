#!/usr/bin/env bash
# Reproducible arm64 build of SwanStation's PlayStation 1 libretro core from a
# pinned upstream commit using CMake and Android NDK r27c (static libc++,
# 16 KiB flexible page sizes). No BIOS or ROMs.
# Usage: build-swanstation-android.sh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NDK="${ANDROID_NDK_HOME:-${ANDROID_SDK_ROOT:?Set ANDROID_NDK_HOME or ANDROID_SDK_ROOT}/ndk/27.2.12479018}"
[ -f "$NDK/build/cmake/android.toolchain.cmake" ] || {
  echo "Android NDK CMake toolchain not found in $NDK" >&2
  exit 1
}
case "$(uname -s)" in
  Darwin) NDK_HOST="darwin-x86_64" ;;
  Linux) NDK_HOST="linux-x86_64" ;;
  *) echo "Unsupported build host: $(uname -s)" >&2; exit 1 ;;
esac
LLVM="$NDK/toolchains/llvm/prebuilt/$NDK_HOST/bin"
[ -x "$LLVM/llvm-nm" ] && [ -x "$LLVM/llvm-readelf" ] || {
  echo "Android NDK LLVM tools not found in $LLVM" >&2
  exit 1
}
# Pinned upstream libretro/swanstation commit (2026-12-13).
PIN="c79458aa0b1ec2b19705e4d1f2a9971db9b2590e"
OUT="$ROOT/.build/swanstation"
SRC="$OUT/source"
BUILD="$OUT/android-arm64"
mkdir -p "$OUT"
if [ ! -d "$SRC/.git" ]; then
  git init -q "$SRC"
  git -C "$SRC" remote add origin https://github.com/libretro/swanstation.git
fi
git -C "$SRC" remote set-url origin https://github.com/libretro/swanstation.git
# Start from a clean tree so re-runs apply patches cleanly in order.
if git -C "$SRC" rev-parse -q --verify HEAD >/dev/null; then
  git -C "$SRC" checkout -q -- .
fi
if [ "$(git -C "$SRC" rev-parse HEAD 2>/dev/null || true)" != "$PIN" ]; then
  git -C "$SRC" fetch --depth=1 origin "$PIN"
  git -C "$SRC" checkout --detach -q FETCH_HEAD
fi
# Patches for SwanStation, applied strictly: never a half-patched source.
PATCHES=()
for patch_file in "$ROOT/cores/swanstation"/*.patch; do
  [ -e "$patch_file" ] || continue
  patch="$(basename "$patch_file")"
  if git -C "$SRC" apply --reverse --check "$patch_file" >/dev/null 2>&1; then
    echo "Already applied: $patch"
  elif git -C "$SRC" apply --check "$patch_file"; then
    git -C "$SRC" apply "$patch_file"
    echo "Applied: $patch"
  else
    echo "Patch mismatch (refusing to use unsafe swanstation source): $patch" >&2
    exit 1
  fi
  PATCHES+=("\"$patch\"")
done
CMAKE_GEN=()
if command -v ninja >/dev/null 2>&1; then
  CMAKE_GEN=(-G Ninja)
fi
# Only the KONKR ABI, static libc++, 16 KiB flexible page sizes.
cmake -S "$SRC" -B "$BUILD" ${CMAKE_GEN[@]+"${CMAKE_GEN[@]}"} \
  -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
  -DANDROID_ABI=arm64-v8a \
  -DANDROID_PLATFORM=android-31 \
  -DANDROID_STL=c++_static \
  -DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON \
  -DCMAKE_BUILD_TYPE=Release \
  -DBUILD_LIBRETRO_CORE=ON \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  -DCMAKE_C_FLAGS_RELEASE="-O3 -DNDEBUG -ffunction-sections -fdata-sections -fvisibility=hidden" \
  -DCMAKE_CXX_FLAGS_RELEASE="-O3 -DNDEBUG -ffunction-sections -fdata-sections -fvisibility=hidden -fvisibility-inlines-hidden" \
  -DCMAKE_SHARED_LINKER_FLAGS="-Wl,-z,max-page-size=16384 -Wl,--gc-sections -Wl,--exclude-libs,ALL"
JOBS="$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)"
cmake --build "$BUILD" --target swanstation_libretro -j "$JOBS"
# src/libretro/CMakeLists.txt sets PREFIX "" and OUTPUT_NAME "swanstation_libretro_android" on Android.
LIB="$BUILD/swanstation_libretro_android.so"
if [ ! -s "$LIB" ]; then
  LIB="$(find "$BUILD" -maxdepth 2 -type f -name '*swanstation_libretro*.so' -print -quit)"
fi
[ -n "$LIB" ] && [ -s "$LIB" ] || { echo "Missing swanstation libretro library" >&2; exit 1; }
SYMBOLS="$("$LLVM/llvm-nm" -D --defined-only "$LIB")"
for symbol in retro_run retro_serialize retro_unserialize retro_get_system_av_info; do
  grep -q " $symbol$" <<< "$SYMBOLS" || {
    echo "Missing libretro symbol in swanstation: $symbol" >&2
    exit 1
  }
done
if "$LLVM/llvm-readelf" -d "$LIB" | grep -F 'libc++_shared.so'; then
  echo "swanstation must link libc++ statically" >&2
  exit 1
fi
DEST="$ROOT/android/app/src/main/jniLibs/arm64-v8a"
mkdir -p "$DEST" "$ROOT/android/app/src/main/assets/licenses"
cp "$LIB" "$DEST/libswanstation_libretro.so"
cp "$SRC/LICENSE" "$ROOT/android/app/src/main/assets/licenses/swanstation-LICENSE.txt"
PATCH_LIST=""
if [ "${#PATCHES[@]}" -gt 0 ]; then
  PATCH_LIST="$(IFS=,; echo "${PATCHES[*]}")"
fi
cat > "$ROOT/android/app/src/main/assets/core-build-swanstation.json" <<JSON
{"core":"swanstation","revision":"$PIN","patches":[$PATCH_LIST]}
JSON
echo "swanstation arm64 core: $DEST/libswanstation_libretro.so"
