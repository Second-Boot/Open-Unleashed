#!/bin/sh
# Build <APP_ID>.app (Apple Silicon, or arm64+x86_64 with --universal) from the release binary
# (the name: packaging/brand.sh).
#
#   make_app.sh              the code only (the public build); the player's own game data stays external:
#                            game/ beside the .app, NFS5_GAME_PATH or the default location (docs/en/game-data.md)
#   make_app.sh --universal  also build x86_64 and ship one arm64+x86_64 (lipo) binary, so the app
#                            runs on Intel Macs too (needs `rustup target add x86_64-apple-darwin`);
#                            combines with --with-data in any order
#   make_app.sh --with-data  a self-contained <APP_ID>-WithData.app that also carries the data
#                            the port reads (GameData, FEData, fe.txt) in
#                            Contents/Resources/game (nfs5.exe is NOT bundled: nothing reads it). The assets are EA's: for your own machines only,
#                            never publish or share this bundle.
#
# The game data is taken from $NFS5_GAME_PATH or ~/Games/NFS-Porsche-Unleashed/game_info/data and
# only read (copied), never modified.
set -e
cd "$(dirname "$0")/.."
. packaging/brand.sh
WITH_DATA=0
UNIVERSAL=0
for a in "$@"; do
  case "$a" in
    --with-data) WITH_DATA=1 ;;
    --universal) UNIVERSAL=1 ;;
    *) echo "unknown option $a" >&2; exit 2 ;;
  esac
done
# PLATFORM GLUE: a Mac builds outside a container, so the compiler would embed this user's home in the binary (the
# paths of the dependencies' sources in ~/.cargo and of the standard library in ~/.rustup, in panic messages and debug
# info): map the home directory to a neutral prefix (the Linux / Windows builds run in containers: /usr/local/cargo)
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=$HOME=/build"
cargo build --release -p open-unleashed
if [ "$UNIVERSAL" = 1 ]; then
  # PLATFORM GLUE: Rust's x86_64-apple-darwin defaults to macOS 10.12, and for a target that old Apple's linker records the
  # Swift overlay the system frameworks pull in (libswiftCoreMedia) as `@rpath/...` with no LC_RPATH: dyld cannot find it and
  # the Intel half did not start (issue #3, 0.1.5). macOS 11.0 = the arm64 half's minimum (the bundle asks for 13.0 anyway);
  # the Swift libraries are then the system's and no load command names them. SDL's availability checks need clang's
  # runtime (`__isPlatformVersionAtLeast`), which rustc's `-nodefaultlibs` link leaves out: link it by path.
  RT="$(xcrun clang -print-resource-dir)/lib/darwin/libclang_rt.osx.a"
  MACOSX_DEPLOYMENT_TARGET=11.0 RUSTFLAGS="$RUSTFLAGS -C link-arg=$RT" \
    cargo build --release -p open-unleashed --target x86_64-apple-darwin
  if otool -L target/x86_64-apple-darwin/release/open-unleashed | grep -q '@rpath/'; then
    echo "x86_64 binary links an @rpath library (no LC_RPATH): would not start on Intel Macs" >&2
    exit 1
  fi
fi
if [ "$WITH_DATA" = 1 ]; then APP=target/$APP_ID-WithData.app; else APP=target/$APP_ID.app; fi
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
if [ "$UNIVERSAL" = 1 ]; then
  lipo -create target/release/open-unleashed target/x86_64-apple-darwin/release/open-unleashed \
    -output "$APP/Contents/MacOS/$APP_ID"
else
  cp target/release/open-unleashed "$APP/Contents/MacOS/$APP_ID"
fi
# the debug map (the linker's paths of the sources and objects, which --remap-path-prefix does not reach) out; the symbols stay
# for the backtraces in the log
strip -S "$APP/Contents/MacOS/$APP_ID"
no_home_inside "$APP/Contents/MacOS/$APP_ID" || exit 1
# the Finder / Dock icon (packaging/brand/render_icons.py)
cp packaging/brand/icon.icns "$APP/Contents/Resources/AppIcon.icns"
if [ "$WITH_DATA" = 1 ]; then
  SRC="${NFS5_GAME_PATH:-$HOME/Games/NFS-Porsche-Unleashed/game_info/data}"
  [ -d "$SRC/GameData" ] && [ -d "$SRC/FEData" ] || { echo "game data not found at $SRC (set NFS5_GAME_PATH)" >&2; exit 1; }
  DST="$APP/Contents/Resources/game"
  mkdir -p "$DST"
  cp -R "$SRC/GameData" "$SRC/FEData" "$DST/"
  # files the port has no reader for at all: SourceSafe markers, Excel sheets, C headers and three
  # formats no crate parses (.dtx, .eng, .pfn)
  find "$DST" -type f \( -iname 'vssver.scc' -o -iname '*.xls' -o -iname '*.h' -o -iname '*.dtx' -o -iname '*.eng' -o -iname '*.pfn' \) -delete
  [ -f "$SRC/fe.txt" ] && cp "$SRC/fe.txt" "$DST/"
  # the enhanced game's own front-end layouts (the "Улучшения" screen) —
  # read from <game root>/enhanced/layouts by nfs_game::enhanced::layouts_dir
  cp -R enhanced "$DST/"
  # ENHANCEMENT E41: the private build's HD texture pack (BC7 / KTX2, untracked), only when NFS_HD_PACK names its root
  if [ -n "${NFS_HD_PACK:-}" ]; then mkdir -p "$DST/hd_textures"; cp -R "$NFS_HD_PACK/x4" "$DST/hd_textures/"; fi
  sh "$(dirname "$0")/hd_pack_check.sh" "$DST"
  # no regs/*.reg: the port reads only "Language" from them, and a missing value is "English",
  # which is what this install's own reg.reg holds (GamePaths::language, 0x4B73F0)
  chmod -R u+w "$DST"
else
  # the public build: the enhanced game's own front-end layouts (the "Улучшения" screen) go in the bundle's
  # Resources/enhanced/layouts (nfs_game::enhanced::layouts_dir), E53's open font (new font and alignment) and its licence in
  # Resources/enhanced/fonts; never the HD texture pack (made from EA's textures)
  mkdir -p "$APP/Contents/Resources/enhanced"
  cp -R enhanced/layouts enhanced/fonts "$APP/Contents/Resources/enhanced/"
fi
# the version of the workspace (Cargo.toml [workspace.package])
VERSION=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>$APP_TITLE</string>
  <key>CFBundleDisplayName</key><string>$APP_TITLE</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>$APP_ID</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.racing-games</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSArchitecturePriority</key><array><string>arm64</string></array>
  <!-- Network play (PLATFORM GLUE, not in the original): from macOS 15 (and 14 for apps started from
       the Finder) any UDP to or from a local-network address - the game's broadcast that finds a
       host on the LAN (UDP 9442), the join and the race traffic - is held back until the user has
       allowed "Local Network" for the app; the text below is what the system shows in that prompt.
       Without this key the prompt has no purpose string and the permission ends up denied, which
       shows as sends failing with EHOSTUNREACH ("No route to host") and an empty games list.
       NSBonjourServices is NOT needed: it only lists Bonjour/mDNS service types an app browses, and
       this game does no service discovery, just plain UDP broadcast and unicast.
       (No multicast entitlement either: com.apple.developer.networking.multicast is for multicast
       groups, and the game broadcasts.) -->
  <key>NSLocalNetworkUsageDescription</key><string>$APP_TITLE looks for and joins network races on your local network (UDP port 9442).</string>
  <!-- The network voice chat (PLATFORM GLUE for the original's DirectSoundCapture, which needed no
       permission): in a network session the game opens the default input device. Without this key
       macOS ends the app the moment it touches the microphone; with it the user is asked once, and
       a refusal only leaves the voice chat without capture. -->
  <key>NSMicrophoneUsageDescription</key><string>$APP_TITLE sends your voice to the other players during network races, as the original game did.</string>
</dict></plist>
PLIST
# Seal the bundle with an ad-hoc signature (PLATFORM GLUE): Apple Silicon runs only signed code, and
# the Local Network permission and the firewall's "allow incoming connections" answer are remembered
# per signed app identity, so an unsealed bundle whose Info.plist changed asks again every build.
codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || echo "codesign failed - the app may not start on Apple Silicon" >&2
echo "built $APP"
file "$APP/Contents/MacOS/$APP_ID"
