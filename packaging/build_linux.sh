#!/bin/sh
# Linux build in Docker -> target/dist/<APP_ID>-linux-<arch>-<version>[-with-data].tar.gz
#   packaging/build_linux.sh                 x86_64 (on an arm64 Mac under Docker's emulation)
#   packaging/build_linux.sh --arch=arm64    aarch64 (native on an arm64 Mac; Raspberry Pi 4/5, ARM laptops and boards)
# Contents: <APP_ID>, run.sh, <APP_ID>.png (icon), enhanced/layouts, enhanced/fonts, README.txt, LICENSE.txt, THIRD-PARTY-LICENSES.txt,
# game/ (empty: where the player's data goes; with --with-data the game data itself, see stage_data.sh: private use only).
# Cargo registry/target live in the docker volumes nfs5-cargo-reg / nfs5-linux-target (nfs5-linux-arm64-target for arm64; fast rebuilds).
# NFS5_LINUX_TARGET_VOL names another target volume: parallel checkouts sharing one volume (same /src path)
# can reuse each other's artifacts and fail to compile, so each gives its own.
# PACK_NATIVE=1 builds without the container (CI on a Linux runner).
set -e
cd "$(dirname "$0")/.."
. packaging/common.sh
parse_pack_args "$@"
ROOT=$(pwd)
# <version>: PACK_VERSION (a release sets it to the tag, e.g. v0.1.0), else the commit
COMMIT=${PACK_VERSION:-$(git rev-parse --short=8 HEAD)}
DIST=$ROOT/target/dist
STAGE=$DIST/stage-linux/$APP_ID
mkdir -p "$DIST"
if [ "$WITH_DATA" = 1 ]; then [ -d "$DIST/stage/game" ] || sh packaging/stage_data.sh "$DIST/stage/game"; fi
if [ "${PACK_NATIVE:-0}" = 1 ]; then
  [ "$(uname -m)" = "$LINUX_ARCH" ] || [ "$(uname -m)" = arm64 -a "$LINUX_ARCH" = aarch64 ] || { echo "PACK_NATIVE=1 builds for this machine ($(uname -m)), not --arch=$LINUX_ARCH" >&2; exit 2; }
  # PACK_NATIVE=1: build right here (a Linux CI runner that already has Rust and the -dev packages, see Dockerfile.linux)
  cargo build --release --locked -p open-unleashed
  cp "${CARGO_TARGET_DIR:-target}/release/open-unleashed" "$DIST/app-linux.bin" && strip "$DIST/app-linux.bin"
else
  if [ "$LINUX_ARCH" = aarch64 ]; then PLAT=linux/arm64 IMG=nfs5-build-linux-arm64 VOL=nfs5-linux-arm64-target
  else PLAT=linux/amd64 IMG=nfs5-build-linux VOL=nfs5-linux-target; fi
  docker build -q --platform $PLAT -t $IMG -f packaging/Dockerfile.linux packaging >/dev/null
  docker run --rm --platform $PLAT \
    -v "$ROOT":/src:ro -v nfs5-cargo-reg:/usr/local/cargo/registry -v "${NFS5_LINUX_TARGET_VOL:-$VOL}":/target \
    -v "$DIST":/out -e CARGO_TARGET_DIR=/target -w /src $IMG \
    sh -c 'cargo build --release --locked -p open-unleashed && cp /target/release/open-unleashed /out/app-linux.bin && strip /out/app-linux.bin'
fi
rm -rf "$DIST/stage-linux"
mkdir -p "$STAGE"
mv "$DIST/app-linux.bin" "$STAGE/$APP_ID"
chmod +x "$STAGE/$APP_ID"
if [ "$WITH_DATA" = 1 ]; then cp -R "$DIST/stage/game" "$STAGE/game"; else stage_game_dir "$STAGE/game"; stage_enhanced_layouts "$STAGE"; fi
sed "s/@APP@/$APP_ID/g" packaging/run.sh > "$STAGE/run.sh"
chmod +x "$STAGE/run.sh"
# the icon, for a launcher entry the player makes (packaging/brand/render_icons.py)
cp packaging/brand/icon-256.png "$STAGE/$APP_ID.png"
brand_readme packaging/README-linux.txt | sed "s/@ARCH@/$LINUX_ARCH/g" > "$STAGE/README.txt"
stage_export_textures "$STAGE" export_textures.sh
stage_send_to_device "$STAGE" send_to_device.sh
stage_legal "$STAGE" $LINUX_ARCH-unknown-linux-gnu
OUT=$DIST/$APP_ID-linux-$LINUX_ARCH-$COMMIT$SUFFIX.tar.gz
# bsdtar (macOS) would add AppleDouble / xattr entries without these flags; GNU tar (a Linux runner) has neither flag.
# Every entry is owned by root:0 either way, so a hand-made archive does not carry the builder's user and group names.
if tar --version 2>/dev/null | grep -q bsdtar; then
  TAR_FLAGS="--no-xattrs --no-mac-metadata --uid 0 --gid 0 --uname root --gname root"
else
  TAR_FLAGS="--owner=root:0 --group=root:0"
fi
COPYFILE_DISABLE=1 tar $TAR_FLAGS -C "$DIST/stage-linux" -czf "$OUT" "$APP_ID"
rm -rf "$DIST/stage-linux"
ls -lh "$OUT"
