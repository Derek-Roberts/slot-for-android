#!/usr/bin/env bash
# Reproducible arm64 builds of the NES, SNES, Mega Drive, Master System,
# Game Gear, Neo Geo Pocket, WonderSwan, Lynx, Pokemon mini, PICO-8, Neo Geo,
# PC Engine and PlayStation (PCSX ReARMed) libretro cores,
# each from a pinned upstream commit with the core's own Android recipe
# (jni/Android.mk). No BIOS or ROMs. Usage: build-home-core-android.sh CORE
#   fceumm nestopia snes9x bsnes genesis_plus_gx picodrive gearsystem
#   mednafen_ngp race mednafen_wswan handy mednafen_lynx pokemini fake08
#   fbneo geolith mednafen_pce_fast mednafen_pce pcsx_rearmed
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NDK="${ANDROID_NDK_HOME:-${ANDROID_SDK_ROOT:?Set ANDROID_NDK_HOME or ANDROID_SDK_ROOT}/ndk/27.2.12479018}"
[ -x "$NDK/ndk-build" ] || { echo "Android NDK ndk-build not found in $NDK" >&2; exit 1; }
LLVM="$(echo "$NDK"/toolchains/llvm/prebuilt/*/bin)"
CORE="${1:?core name}"
SUBMODULES=0
# path=commit: a submodule held at a later upstream commit than the core
# records, for fixes the core has not picked up yet.
SUBMODULE_PINS=()
OWNER=libretro
LIBNAME=retro
# A command run in the jni folder after the patches, before ndk-build.
PREBUILD=""
EXTRA_CFLAGS=""
# name | upstream repository | pinned commit | jni folder | licence file
case "$CORE" in
  fceumm)          REPO=libretro-fceumm;  PIN=fb919fb6fa881aaa6279b765d480220579e5c606; JNI=jni;                         LICENCE=Copying ;;
  nestopia)        REPO=nestopia;         PIN=f1e02d12664834536edbf7352995a3d0cd1caef4; JNI=libretro/jni;                LICENCE=COPYING ;;
  snes9x)          REPO=snes9x;           PIN=204ea1c0b851f960cbf223075eb1c25641cb483c; JNI=libretro/jni;                LICENCE=LICENSE ;;
  # bsnes from its author's tree, as RetroArch builds it (save state format
  # 115.1; libretro's own copy stopped at 115, so neither read the other's).
  bsnes)           REPO=bsnes;            PIN=d217a2c6a465959876c142076a526dac3c9329f4; JNI=bsnes/target-libretro/jni;  LICENCE=LICENSE.txt; OWNER=bsnes-emu ;;
  genesis_plus_gx) REPO=Genesis-Plus-GX;  PIN=b9c2316441978d4015ba30e9a95d9b0e6f8ee981; JNI=libretro/jni;                LICENCE=LICENSE.txt ;;
  picodrive)       REPO=picodrive;        PIN=1890c2932234c9d30f4cd3851d02228baae8f09e; JNI=jni;                         LICENCE=COPYING; SUBMODULES=1 ;;
  # Gearsystem 3.9.26+ (2026-11-28), from its author's repository.
  gearsystem)      REPO=Gearsystem;       PIN=bcf7408f1b6872016d1492536ec9c9cab7ce7b10; JNI=platforms/libretro/jni;      LICENCE=LICENSE; OWNER=drhelius ;;
  # Beetle NeoPop (2026-06-14), RACE (2026-11-16), Beetle Cygne (2026-07-31).
  mednafen_ngp)    REPO=beetle-ngp-libretro;   PIN=a50d5ac288a81f2104ddf43195a4efdd15c72227; JNI=jni;          LICENCE=COPYING ;;
  race)            REPO=RACE;                  PIN=c660d9ab5aafb47aefff90182ca90d319ad9b077; JNI=jni;          LICENCE=license.txt ;;
  mednafen_wswan)  REPO=beetle-wswan-libretro; PIN=4b01295838ea89e3f1355bbe4cb5cf98aa6108cd; JNI=jni;          LICENCE=COPYING ;;
  # Handy (2026-04-20), Beetle Lynx (2026-04-20), PokeMini (2026-07-31).
  handy)           REPO=libretro-handy;        PIN=bc55d462f0b2d6b073ea93dc552ebd73cec60fd1; JNI=jni;          LICENCE=lynx/license.txt ;;
  mednafen_lynx)   REPO=beetle-lynx-libretro;  PIN=fcdefcfb3c11d6d2e71be076a5d3df2e88ab73ed; JNI=jni;          LICENCE=COPYING ;;
  pokemini)        REPO=PokeMini;              PIN=132111b76343559860532a1ccc094f93f1ed5650; JNI=jni;          LICENCE=LICENSE ;;
  # PICO-8: fake-08 lives outside the libretro organisation and its module is libfake08.so.
  # Its Lua, z8lua, at the head of fake-08's z8lua branch (one-line if,
  # sandbox and chr fixes; jtothebell/fake-08#282 makes the same update).
  fake08)          REPO=fake-08; OWNER=jtothebell; PIN=814991a2571ad3970e386cef48f3b148aa1c27b9; JNI=platform/libretro/jni; LICENCE=LICENSE.MD; SUBMODULES=1; LIBNAME=fake08
                   SUBMODULE_PINS=(libs/z8lua=3f345520341534219d3ba2bb40dd10b6c1f2db9b) ;;
  # Neo Geo (3.2): FinalBurn Neo's Neo Geo subset (2026-11-26), its driver
  # list made for the subset as `make SUBSET=neogeo REGEN_HEADERS=1` does;
  # Geolith (2026-11-25, BSD-3).
  fbneo)           REPO=FBNeo;                 PIN=85c89235d5358aa3282d78d837e7682f77dee82f; JNI=src/burner/libretro/jni; LICENCE=src/license.txt
                   PREBUILD='perl ../../../dep/scripts/gamelist.pl -o ../../../dep/generated/driverlist.h -l ../../../../gamelist.txt ../../../burn/drv/neogeo/d_neogeo.cpp' ;;
  # Geolith runs its CPUs in lockstep, ten times FinalBurn Neo's work: -O3
  # as its own Makefile builds it everywhere but Android (3.2.0).
  geolith)         REPO=geolith-libretro;      PIN=f91bfdee1e821c4078cea68187f72d7ee0f59d1b; JNI=libretro/jni; LICENCE=LICENSE
                   EXTRA_CFLAGS='-O3' ;;
  # PC Engine (3.2): Beetle PCE FAST (2026-11-20), Beetle PCE (2026-11-22).
  # Its jni build leaves out the Makefile's USE_CHEATS: without it the core
  # takes every cheat and applies none (3.2.2).
  mednafen_pce_fast) REPO=beetle-pce-fast-libretro; PIN=4cf066e22533186d0cfad85a0fec2aced93e4e29; JNI=jni; LICENCE=COPYING
                   EXTRA_CFLAGS='-DUSE_CHEATS' ;;
  mednafen_pce)    REPO=beetle-pce-libretro;   PIN=974fe085a9842be2069afc95beaf469a90e9ae44; JNI=jni;          LICENCE=COPYING ;;
  # PlayStation 1 alternate core: PCSX ReARMed (2026-12-14). jni/Android.mk
  # builds arm64-v8a with Ari64 dynarec, NEON software GPU, async CD/GPU/SPU,
  # CHD support, version script and 16 KiB page alignment; no submodules needed.
  pcsx_rearmed)    REPO=pcsx_rearmed;          PIN=e18c57469424764a191275868fa292da5899cb42; JNI=jni;          LICENCE=COPYING ;;
  *) echo "Unknown home console core: $CORE" >&2; exit 1 ;;
esac
OUT="$ROOT/.build/$CORE"
SRC="$OUT/source"
mkdir -p "$OUT"
if [ ! -d "$SRC/.git" ]; then
  git init -q "$SRC"
  git -C "$SRC" remote add origin "https://github.com/$OWNER/$REPO.git"
fi
# A cached tree from a core's former home follows it to the new one.
git -C "$SRC" remote set-url origin "https://github.com/$OWNER/$REPO.git"
# Start from clean trees: the last build's patches would block a checkout, and
# patches that touch the same file only apply in order, onto the one before
# (fake08's input and save state patches).
if git -C "$SRC" rev-parse -q --verify HEAD >/dev/null; then
  git -C "$SRC" checkout -q -- .
  git -C "$SRC" submodule foreach -q --recursive git checkout -q -- .
fi
if [ "$(git -C "$SRC" rev-parse HEAD 2>/dev/null || true)" != "$PIN" ]; then
  git -C "$SRC" fetch --depth=1 origin "$PIN"
  git -C "$SRC" checkout --detach -q FETCH_HEAD
fi
if [ "$SUBMODULES" = 1 ]; then
  git -C "$SRC" submodule update --init --depth=1 --recursive
fi
SUBMODULE_LIST=()
for pin in ${SUBMODULE_PINS[@]+"${SUBMODULE_PINS[@]}"}; do
  path="${pin%%=*}"; commit="${pin#*=}"
  if [ "$(git -C "$SRC/$path" rev-parse HEAD)" != "$commit" ]; then
    git -C "$SRC/$path" fetch --depth=1 origin "$commit"
    git -C "$SRC/$path" checkout --detach -q "$commit"
  fi
  SUBMODULE_LIST+=("\"$path@$commit\"")
done
# Patches for this core, applied strictly: never a half-patched source.
PATCHES=()
for patch_file in "$ROOT/cores/$CORE"/*.patch; do
  [ -e "$patch_file" ] || continue
  patch="$(basename "$patch_file")"
  if git -C "$SRC" apply --reverse --check "$patch_file" >/dev/null 2>&1; then
    echo "Already applied: $patch"
  elif git -C "$SRC" apply --check "$patch_file"; then
    git -C "$SRC" apply "$patch_file"
    echo "Applied: $patch"
  else
    echo "Patch mismatch (refusing to use unsafe $CORE source): $patch" >&2
    exit 1
  fi
  PATCHES+=("\"$patch\"")
done
if [ -n "$PREBUILD" ]; then
  (cd "$SRC/$JNI" && eval "$PREBUILD")
fi
# Only the KONKR ABI, static libc++, 16 KiB pages.
JOBS="$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)"
"$NDK/ndk-build" -C "$SRC/$JNI" -j"$JOBS" \
  APP_ABI=arm64-v8a APP_PLATFORM=android-31 APP_STL=c++_static \
  APP_SUPPORT_FLEXIBLE_PAGE_SIZES=true \
  NDK_PROJECT_PATH="$SRC/$JNI/.." \
  NDK_OUT="$OUT/obj" NDK_LIBS_OUT="$OUT/libs" \
  ${EXTRA_CFLAGS:+APP_CFLAGS="$EXTRA_CFLAGS"}
LIB="$OUT/libs/arm64-v8a/lib$LIBNAME.so"
[ -s "$LIB" ] || { echo "Missing $CORE libretro library" >&2; exit 1; }
SYMBOLS="$("$LLVM/llvm-nm" -D --defined-only "$LIB")"
for symbol in retro_run retro_serialize retro_unserialize retro_get_system_av_info; do
  grep -q " $symbol$" <<< "$SYMBOLS" || {
    echo "Missing libretro symbol in $CORE: $symbol" >&2
    exit 1
  }
done
if "$LLVM/llvm-readelf" -d "$LIB" | grep -F 'libc++_shared.so'; then
  echo "$CORE must link libc++ statically" >&2
  exit 1
fi
DEST="$ROOT/android/app/src/main/jniLibs/arm64-v8a"
mkdir -p "$DEST" "$ROOT/android/app/src/main/assets/licenses"
cp "$LIB" "$DEST/lib${CORE}_libretro.so"
cp "$SRC/$LICENCE" "$ROOT/android/app/src/main/assets/licenses/$CORE-$(basename "$LICENCE").txt"
PATCH_LIST="$(IFS=,; echo "${PATCHES[*]:-}")"
SUBMODULE_JSON=""
if [ "${#SUBMODULE_LIST[@]}" -gt 0 ]; then
  SUBMODULE_JSON=",\"submodules\":[$(IFS=,; echo "${SUBMODULE_LIST[*]}")]"
fi
cat > "$ROOT/android/app/src/main/assets/core-build-$CORE.json" <<JSON
{"core":"$CORE","revision":"$PIN","patches":[$PATCH_LIST]$SUBMODULE_JSON}
JSON
echo "$CORE arm64 core: $DEST/lib${CORE}_libretro.so"
