#!/bin/sh
# Build <APP_ID>.app for a real iPhone / iPad (arm64). By default with the game data inside, signed for the developer's own
# device and installed there: the assets are EA's, so such a bundle is for your own devices only, never publish or share it.
# The public build is `--ipa` (no data, unsigned).
#
#   build_ios.sh              build, bundle, sign (target/ios/<APP_ID>.app)
#   build_ios.sh --install    also install it on the connected device (NFS_IOS_DEVICE = its id, else the only one)
#   build_ios.sh --fast       thin LTO, for working on the port (the default is the release profile's fat LTO)
#   build_ios.sh --no-data    no game data in the bundle: the app starts on its first-start setup screen (the system's picker,
#                             or a receive over the network) and installs the data into its own container
#   build_ios.sh --ipa        the public build: no game data, not signed, packed as target/ios/<APP_ID>-ios.ipa; the player
#                             signs and installs it with their own Apple ID (AltStore, SideStore, Sideloadly). Needs no
#                             certificate or profile here
#   build_ios.sh --test-id    a separate app (bundle id <BUNDLE_ID>.importtest, title "<APP_TITLE> Test") beside the real one,
#                             whose data and saves stay untouched: for testing the setup screen
#
# Needs Xcode signed in to a developer account and xcodegen. The team comes from the "Apple Development" certificate in
# the keychain. The game data is taken from $NFS5_GAME_PATH or the default location (stage_data.sh) and only read;
# NFS_HD_PACK adds the HD texture pack as in the desktop builds.
set -e
cd "$(dirname "$0")/.."
. packaging/common.sh
INSTALL=0
DATA=1
IPA=0
for a in "$@"; do
  case "$a" in
    --install) INSTALL=1 ;;
    --fast) export CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 ;;
    --no-data) DATA=0 ;;
    --ipa) IPA=1; DATA=0 ;;
    --test-id) BUNDLE_ID="$BUNDLE_ID.importtest"; APP_TITLE="$APP_TITLE Test" ;;
    *) echo "unknown option $a" >&2; exit 2 ;;
  esac
done
OUT=target/ios
APP=$OUT/$APP_ID.app
mkdir -p "$OUT"

if [ "$IPA" = 0 ]; then
  TEAM=$(security find-certificate -c "Apple Development" -p | openssl x509 -noout -subject -nameopt multiline | sed -n 's/^ *organizationalUnitName *= *//p' | head -1)
  [ -n "$TEAM" ] || { echo "no Apple Development certificate in the keychain" >&2; exit 1; }
  IDENTITY=$(security find-identity -v -p codesigning | sed -n 's/.*"\(Apple Development[^"]*\)".*/\1/p' | head -1)

  # the profile: from the stub project, once
  PROFILE=$OUT/embedded.mobileprovision
  # (Xcode may answer with the team's wildcard profile: it fits any bundle id)
  profile_ok() { [ -f "$PROFILE" ] && security cms -D -i "$PROFILE" 2>/dev/null | grep -qF -e "<string>$TEAM.$BUNDLE_ID</string>" -e "<string>$TEAM.*</string>"; }
  if ! profile_ok; then
    STUB=$OUT/stub; rm -rf "$STUB"; mkdir -p "$STUB"; cp packaging/ios/project.yml packaging/ios/stub.swift "$STUB/"
    (cd "$STUB" && xcodegen generate -q)
    xcodebuild -quiet -project "$STUB/Stub.xcodeproj" -scheme Stub -configuration Debug -destination generic/platform=iOS \
      -derivedDataPath "$STUB/dd" -allowProvisioningUpdates -allowProvisioningDeviceRegistration \
      DEVELOPMENT_TEAM="$TEAM" NFS_BUNDLE_ID="$BUNDLE_ID" build
    cp "$(find "$STUB/dd" -name embedded.mobileprovision | head -1)" "$PROFILE"
    profile_ok || { echo "the stub's profile is not for $BUNDLE_ID" >&2; exit 1; }
  fi
fi

# PLATFORM GLUE as in make_app.sh: no home directory in the binary
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }--remap-path-prefix=$HOME=/build"
# clang's runtime for `@available`, which SDL's Objective-C uses (rustc's linker line does not bring it)
export RUSTFLAGS="$RUSTFLAGS -C link-arg=$(xcrun clang -print-runtime-dir)/libclang_rt.ios.a"
export IPHONEOS_DEPLOYMENT_TARGET=15.0
cargo build --locked --release -p open-unleashed --target aarch64-apple-ios

# the data once: stage_data.sh is slow and it does not change between builds
GAME=$OUT/game
if [ "$DATA" = 1 ]; then
  [ -d "$GAME/GameData" ] || sh packaging/stage_data.sh "$GAME"
  # the port's own layouts do change
  rm -rf "$GAME/enhanced"; cp -R enhanced "$GAME/"
fi

rm -rf "$APP"; mkdir -p "$APP"
# (UIKit's main is SDL's, with its UIScene lifecycle: iOS 27 traps at start for an app linked against its SDK without one)
cp target/aarch64-apple-ios/release/open-unleashed "$APP/$APP_ID"
# the debug map out, as in make_app.sh
strip -S "$APP/$APP_ID"
no_home_inside "$APP/$APP_ID" || exit 1
[ "$IPA" = 1 ] || cp "$PROFILE" "$APP/embedded.mobileprovision"
for n in 120 180; do sips -s format png -z $n $n packaging/brand/icon-ios-1024.png --out "$APP/AppIcon$n.png" >/dev/null; done
if [ "$DATA" = 1 ]; then
  # clones, not copies, on APFS: half a gigabyte per build otherwise
  cp -Rc "$GAME" "$APP/game"
else
  # no original data: only the port's own layouts, beside the executable (`enhanced_subdir`); the setup screen installs the
  # data into the container's Library/Application Support/PorscheUnleashed/game, which the game finds from then on
  stage_enhanced_layouts "$APP"
fi
stage_legal "$APP" aarch64-apple-ios
VERSION=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
# (a test build's 0.4.1-52 is 0.4.1.52 there: the property list takes numbers and dots only)
VERSION=$(printf '%s' "$VERSION" | tr - .)
cat > "$APP/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>$APP_TITLE</string>
  <key>CFBundleDisplayName</key><string>$APP_TITLE</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>$APP_ID</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleSupportedPlatforms</key><array><string>iPhoneOS</string></array>
  <key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key><dict>
    <key>CFBundleIconFiles</key><array><string>AppIcon120</string><string>AppIcon180</string></array></dict></dict>
  <key>DTPlatformName</key><string>iphoneos</string>
  <key>MinimumOSVersion</key><string>$IPHONEOS_DEPLOYMENT_TARGET</string>
  <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
  <key>UIRequiredDeviceCapabilities</key><array><string>arm64</string><string>metal</string></array>
  <!-- without a launch screen entry iOS runs the app letterboxed in an old phone's size -->
  <key>UILaunchScreen</key><dict/>
  <key>UIRequiresFullScreen</key><true/>
  <!-- a Bluetooth mouse is SDL's mouse, not a finger -->
  <key>UIApplicationSupportsIndirectInputEvents</key><true/>
  <!-- without it iOS holds the display link, and so the game's frames, at 60 Hz on a 120 Hz iPhone (iPads need no key) -->
  <key>CADisableMinimumFrameDurationOnPhone</key><true/>
  <key>UIStatusBarHidden</key><true/>
  <key>UISupportedInterfaceOrientations</key><array>
    <string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string></array>
  <key>UISupportedInterfaceOrientations~ipad</key><array>
    <string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string></array>
  <!-- the photo mode's stills are in the Files app; a game folder copied there can be picked on the setup screen -->
  <key>UIFileSharingEnabled</key><true/>
  <key>LSSupportsOpeningDocumentsInPlace</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>$APP_TITLE looks for and joins network races on your local network (UDP port 9442) and receives the game data from your computer over the network.</string>
  <!-- the first-start setup screen announces its receiver (setup/dnssd.rs) -->
  <key>NSBonjourServices</key><array><string>_openunleashed._tcp</string></array>
  <key>NSMicrophoneUsageDescription</key><string>$APP_TITLE sends your voice to the other players during network races, as the original game did.</string>
</dict></plist>
PLIST
plutil -lint -s "$APP/Info.plist"
if [ "$IPA" = 1 ]; then
  # Payload/<name>.app, zipped: the sideloading tools re-sign it with the player's Apple ID
  rm -rf "$OUT/ipa" "$OUT/$APP_ID-ios.ipa"; mkdir -p "$OUT/ipa/Payload"
  cp -R "$APP" "$OUT/ipa/Payload/"
  (cd "$OUT/ipa" && COPYFILE_DISABLE=1 zip -q -X -r -y "../$APP_ID-ios.ipa" Payload)
  rm -rf "$OUT/ipa"
  ls -l "$OUT/$APP_ID-ios.ipa"
  exit 0
fi
cat > "$OUT/entitlements.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>application-identifier</key><string>$TEAM.$BUNDLE_ID</string>
  <key>com.apple.developer.team-identifier</key><string>$TEAM</string>
  <key>get-task-allow</key><true/>
</dict></plist>
PLIST
codesign --force --sign "$IDENTITY" --entitlements "$OUT/entitlements.plist" --timestamp=none "$APP"
du -sh "$APP"
if [ "$INSTALL" = 1 ]; then
  xcrun devicectl device install app ${NFS_IOS_DEVICE:+--device "$NFS_IOS_DEVICE"} "$APP"
fi
