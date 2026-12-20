#!/bin/sh
# PLATFORM GLUE: the private Android APK (packaging/android/README.md). SDL's model: SDL's Java activity (its classes compiled from the
# SDL source sdl3-sys builds), libSDL3.so (built shared by sdl3-sys for this target) and the game's libopen_unleashed_android.so,
# whose SDL_main SDL runs. No game data and no HD pack inside: push_data.sh puts them on the phone once. Signed with a debug keystore kept in build/android/ (git-ignored; keep it: another key means
# uninstalling, which deletes the pushed data and the saves).
#
#   packaging/android/build.sh             release native library (the release profile's fat LTO), build/android/<APP_ID>.apk
#   packaging/android/build.sh --fast      thin LTO, 16 codegen units (quicker to build, a little slower to run)
#   packaging/android/build.sh --install   also `adb install -r` it on the connected phone
#   packaging/android/build.sh --no-hal-patch   wgpu-hal as released (default: wgpu-hal-framebuffers.patch, below)
#   packaging/android/build.sh --test-id   a separate test package (applicationId com.fussraider.openunleashed.importtest, own data
#                                          and saves, "OpenUnleashed import test"): never replaces the main app; output <APP_ID>-importtest.apk
#   packaging/android/build.sh --abi=arm64-v8a,armeabi-v7a   the native libraries' ABIs (default arm64-v8a; armeabi-v7a for a
#                                          device whose system is 32-bit only, e.g. a TV: ro.product.cpu.abilist without arm64-v8a)
# Signing: the release key when NFS_ANDROID_KEYSTORE names a keystore (PKCS12, alias $NFS_ANDROID_KEY_ALIAS, default
# openunleashed; its password in $NFS_ANDROID_KEYSTORE_PASS or the file $NFS_ANDROID_KEYSTORE_PASS_FILE): the published APKs,
# which update one another only while that key stays the same. Otherwise the debug keystore below (local builds).
# Only a build with the debug key is debuggable and takes run.sh's switches (run-as, the intent extras).
# adb talks to $ANDROID_SERIAL when it is set (a TV over the network: ANDROID_SERIAL=<ip>:5555).
#
# Needs the Android SDK (cmdline-tools, platform android-34, build-tools 34.0.0, NDK 27), a JDK, cargo-ndk, the rustup target
# aarch64-linux-android (armv7-linux-androideabi for armeabi-v7a), CMake and Ninja (SDL's build). ANDROID_HOME / ANDROID_NDK_HOME / JAVA_HOME override the paths below.
set -eu
cd "$(dirname "$0")/../.."
ROOT=$(pwd)
. packaging/common.sh
INSTALL=0
HAL_PATCH=1
TEST_ID=0
ABIS=arm64-v8a
for a in "$@"; do
  case "$a" in
    --install) INSTALL=1 ;;
    --test-id) TEST_ID=1 ;;
    --no-hal-patch) HAL_PATCH=0 ;;
    --abi=*) ABIS=$(echo "${a#--abi=}" | tr ',' ' ') ;;
    --fast) export CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 ;;
    *) echo "unknown option $a" >&2; exit 2 ;;
  esac
done
export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/27.2.12479018}"
export JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk/libexec/openjdk.jdk/Contents/Home}"
BT="$ANDROID_HOME/build-tools/34.0.0"
JAR="$ANDROID_HOME/platforms/android-34/android.jar"
OUT="$ROOT/build/android"
PKG=com.fussraider.openunleashed
APK_NAME=$APP_ID
TITLE_OUT=$APP_TITLE
if [ "$TEST_ID" = 1 ]; then
  # a package id of its own: the activity's class names stay (`android:name` is the full class), only the application id and the label differ
  PKG=com.fussraider.openunleashed.importtest
  APK_NAME=$APP_ID-importtest
  TITLE_OUT="$APP_TITLE import test"
fi
LIB=open_unleashed_android
for f in "$BT/aapt2" "$BT/zipalign" "$BT/apksigner" "$BT/d8" "$JAR" "$ANDROID_NDK_HOME/source.properties" "$JAVA_HOME/bin/javac"; do
  [ -e "$f" ] || { echo "missing: $f (packaging/android/README.md, toolchain)" >&2; exit 1; }
done
command -v cargo-ndk >/dev/null || { echo "missing: cargo-ndk (cargo install cargo-ndk)" >&2; exit 1; }
for t in cmake ninja; do command -v $t >/dev/null || { echo "missing: $t (SDL's build)" >&2; exit 1; }; done
# SDL's Java classes from the SDL source of the lock's sdl3-src (SDLActivity checks that its Java and C halves are one version)
SDL_SRC_VER=$(awk '/^name = "sdl3-src"$/ {getline; gsub(/"/, "", $3); print $3; exit}' Cargo.lock)
SDL_SRC=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/sdl3-src-$SDL_SRC_VER 2>/dev/null | head -1)
[ -n "$SDL_SRC" ] || { cargo fetch -q; SDL_SRC=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/sdl3-src-$SDL_SRC_VER | head -1); }
SDL_JAVA="$SDL_SRC/SDL/android-project/app/src/main/java"
[ -f "$SDL_JAVA/org/libsdl/app/SDLActivity.java" ] || { echo "no SDL Java glue in $SDL_SRC" >&2; exit 1; }
FREE_GB=$(df -g "$ROOT" | awk 'NR==2 {print $4}')
[ "$FREE_GB" -ge 6 ] || { echo "only ${FREE_GB} GB free, the build wants 6" >&2; exit 1; }

rm -rf "$OUT/apk" "$OUT/classes" "$OUT/dex" "$OUT/res" "$OUT/res.zip" "$OUT/assets"
mkdir -p "$OUT/classes" "$OUT/dex"

# the workspace's vendored wgpu-hal (third_party/wgpu-hal, 30.0.2; its changes are Direct3D 12 only) with its Vulkan framebuffers
# kept across command encoder resets (`wgpu-hal-framebuffers.patch`; README.md): a patched copy under build/android, given to this
# build alone through `--config` (a config's patch wins over the manifest's; the desktop builds keep the vendored crate as it is,
# and Cargo.lock is put back after the build). The copy is made again when the vendored crate changes.
PATCH_ARGS=""
if [ "$HAL_PATCH" = 1 ]; then
  HAL="$OUT/wgpu-hal-vendored"
  STAMP=$( (cd third_party/wgpu-hal && find . -type f -print0 | sort -z | xargs -0 shasum) | cat - packaging/android/wgpu-hal-framebuffers.patch | shasum | cut -c1-16)
  if [ "$(cat "$HAL/.patched" 2>/dev/null)" != "$STAMP" ]; then
    rm -rf "$HAL"; cp -R third_party/wgpu-hal "$HAL"; chmod -R u+w "$HAL"
    patch -s -p1 -d "$HAL" < packaging/android/wgpu-hal-framebuffers.patch
    echo "$STAMP" > "$HAL/.patched"
  fi
  PATCH_ARGS="--config 'patch.crates-io.wgpu-hal.path=\"$HAL\"'"
  cp Cargo.lock "$OUT/Cargo.lock.keep"
fi
# SDL (sdl3-sys, built from source, shared on Android: crates/nfs-window/Cargo.toml) with the NDK's own CMake toolchain and Ninja
triple() { case "$1" in arm64-v8a) echo aarch64-linux-android ;; armeabi-v7a) echo armv7-linux-androideabi ;; *) echo "unknown ABI $1" >&2; exit 2 ;; esac; }
NDK_T=""
for abi in $ABIS; do
  t=$(triple "$abi"); v=$(echo "$t" | tr '-' '_')
  export "CMAKE_TOOLCHAIN_FILE_$v=$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake" "CMAKE_GENERATOR_$v=Ninja"
  NDK_T="$NDK_T -t $abi"
done

echo "== native library"
# PLATFORM GLUE as in make_app.sh: no home directory in the library
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=$HOME=/build"
# (cargo-ndk passes the NDK's linker; the example is the crate root as a cdylib, `crates/open-unleashed/Cargo.toml`; sdl3-sys puts
# the libSDL3.so it built beside it)
set +e
eval cargo ndk $NDK_T -P 26 build --release -p open-unleashed --example "$LIB" --features android $PATCH_ARGS
RC=$?
set -e
[ "$HAL_PATCH" = 1 ] && mv "$OUT/Cargo.lock.keep" Cargo.lock
[ "$RC" = 0 ] || exit "$RC"
for abi in $ABIS; do
  REL="${CARGO_TARGET_DIR:-$ROOT/target}/$(triple "$abi")/release"
  SO="$REL/examples/lib$LIB.so"
  [ -f "$SO" ] || { echo "no $SO" >&2; exit 1; }
  [ -f "$REL/libSDL3.so" ] || { echo "no $REL/libSDL3.so (sdl3-sys's shared build)" >&2; exit 1; }
  mkdir -p "$OUT/apk/lib/$abi"
  # debug info out; the symbol table stays for the backtraces in the log
  "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/darwin-x86_64/bin/llvm-strip" --strip-debug -o "$OUT/apk/lib/$abi/lib$LIB.so" "$SO"
  "$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/darwin-x86_64/bin/llvm-strip" --strip-debug -o "$OUT/apk/lib/$abi/libSDL3.so" "$REL/libSDL3.so"
  no_home_inside "$OUT/apk/lib/$abi/lib$LIB.so" "$OUT/apk/lib/$abi/libSDL3.so" || exit 1
done

echo "== activity (javac + d8: SDL's classes and ours)"
"$JAVA_HOME/bin/javac" --release 8 -nowarn -Xlint:none -classpath "$JAR" -d "$OUT/classes" $(find "$SDL_JAVA/org/libsdl/app" -name '*.java') packaging/android/java/com/fussraider/openunleashed/UnleashedActivity.java
# (javac 21+ writes nameless MethodParameters entries for anonymous classes, which this d8 fails on: strip_method_params.py)
(cd "$OUT/classes" && find . -name '*.class' -print0 | xargs -0 python3 "$ROOT/packaging/android/strip_method_params.py" \
  && find . -name '*.class' | sed 's|^\./||' | xargs "$BT/d8" --lib "$JAR" --min-api 26 --output "$OUT/dex")
cp "$OUT/dex/classes.dex" "$OUT/apk/classes.dex"

echo "== package"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
DEBUGGABLE=true; [ -z "${NFS_ANDROID_KEYSTORE:-}" ] || DEBUGGABLE=false
# the version code grows with every build (an install over an older one is always allowed)
VERSION_CODE=$(( $(date +%s) / 60 - 29000000 ))
sed "s/@TITLE@/$TITLE_OUT/g; s/@VERSION@/$VERSION/g; s/@VERSION_CODE@/$VERSION_CODE/g; s/@DEBUGGABLE@/$DEBUGGABLE/g; s/package=\"com.fussraider.openunleashed\"/package=\"$PKG\"/" packaging/android/AndroidManifest.xml > "$OUT/AndroidManifest.xml"
# the Android TV launcher's banner (320x180, the leanback category in the manifest): the brand icon on black
# the committed resources (packaging/android/res: the adaptive launcher icon) beside the generated banner
mkdir -p "$OUT/res/drawable"
cp -R packaging/android/res/. "$OUT/res/"
sips -z 160 160 packaging/brand/icon-256.png --out "$OUT/res/icon160.png" >/dev/null
sips -p 180 320 --padColor 000000 "$OUT/res/icon160.png" --out "$OUT/res/drawable/banner.png" >/dev/null 2>&1
rm -f "$OUT/res/icon160.png"
"$BT/aapt2" compile --dir "$OUT/res" -o "$OUT/res.zip"
# the port's own enhanced/ (layouts, the open font) as assets: unpacked at start (UnleashedActivity.unpackEnhanced), so a copy of the
# data installed by the setup screen has them too
rm -rf "$OUT/assets"; mkdir -p "$OUT/assets/licenses"
stage_enhanced_layouts "$OUT/assets"
stage_legal "$OUT/assets/licenses" aarch64-linux-android
"$BT/aapt2" link -o "$OUT/unsigned.apk" -I "$JAR" --manifest "$OUT/AndroidManifest.xml" --min-sdk-version 26 --target-sdk-version 34 -A "$OUT/assets" "$OUT/res.zip"
(cd "$OUT/apk" && zip -q -X "$OUT/unsigned.apk" classes.dex && zip -q -X -0 -r "$OUT/unsigned.apk" lib)
rm -f "$OUT/aligned.apk" "$OUT/$APK_NAME.apk"
"$BT/zipalign" -p -f 4 "$OUT/unsigned.apk" "$OUT/aligned.apk"
if [ -n "${NFS_ANDROID_KEYSTORE:-}" ]; then
  [ -f "$NFS_ANDROID_KEYSTORE" ] || { echo "no keystore $NFS_ANDROID_KEYSTORE" >&2; exit 1; }
  if [ -n "${NFS_ANDROID_KEYSTORE_PASS_FILE:-}" ]; then PASS_ARG="file:$NFS_ANDROID_KEYSTORE_PASS_FILE"
  elif [ -n "${NFS_ANDROID_KEYSTORE_PASS:-}" ]; then PASS_ARG="env:NFS_ANDROID_KEYSTORE_PASS"
  else echo "the release keystore needs NFS_ANDROID_KEYSTORE_PASS or NFS_ANDROID_KEYSTORE_PASS_FILE" >&2; exit 1; fi
  "$BT/apksigner" sign --ks "$NFS_ANDROID_KEYSTORE" --ks-pass "$PASS_ARG" --ks-key-alias "${NFS_ANDROID_KEY_ALIAS:-openunleashed}" \
    --out "$OUT/$APK_NAME.apk" "$OUT/aligned.apk"
  echo "signed with the release key"
else
  KS="$OUT/debug.keystore"
  if [ ! -f "$KS" ]; then
    "$JAVA_HOME/bin/keytool" -genkeypair -keystore "$KS" -storepass android -keypass android -alias androiddebugkey -keyalg RSA -keysize 2048 \
      -validity 10000 -dname "CN=Android Debug,O=Android,C=US" >/dev/null 2>&1
  fi
  "$BT/apksigner" sign --ks "$KS" --ks-pass pass:android --key-pass pass:android --ks-key-alias androiddebugkey --out "$OUT/$APK_NAME.apk" "$OUT/aligned.apk"
fi
rm -rf "$OUT/unsigned.apk" "$OUT/aligned.apk" "$OUT/classes" "$OUT/dex" "$OUT/apk" "$OUT/res" "$OUT/res.zip"
ls -l "$OUT/$APK_NAME.apk"
if [ "$INSTALL" = 1 ]; then
  adb install -r "$OUT/$APK_NAME.apk"
  echo "installed $PKG (game data once: packaging/android/push_data.sh)"
else
  echo "install: adb install -r $OUT/$APK_NAME.apk   (then packaging/android/push_data.sh once)"
fi
