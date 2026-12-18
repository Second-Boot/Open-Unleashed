# Shared by build_macos.sh / build_windows.sh / build_linux.sh / build_ios.sh / android/build.sh (sourced from the repository root).
#   parse_pack_args "$@"   sets WITH_DATA (0 = the public build: code only; 1 = --with-data: the player's
#                          game data inside, for your own machines only) and SUFFIX for the archive name
#   stage_legal <dir> <target triple> [<unpacked DXC dir>]
#                          LICENSE, THIRD-PARTY-LICENSES.txt (with the DirectX Shader Compiler's licences when the
#                          Windows build ships it) and the README's disclaimer files
#   stage_game_dir <dir>   the public build's empty game/ with the instructions where the data goes
#   stage_enhanced_layouts <dir>
#                          the enhanced game's own front-end layouts beside the executable (<dir>/enhanced/layouts,
#                          nfs_game::enhanced::layouts_dir) and E53's open font (new font and alignment) with its licence
#                          (<dir>/enhanced/fonts, nfs_game::enhanced::enhanced_subdir); the HD texture pack is never part
#                          of a public build
. packaging/brand.sh
parse_pack_args() {
  WITH_DATA=0
  LINUX_ARCH=x86_64
  for a in "$@"; do
    case "$a" in
      --with-data) WITH_DATA=1 ;;
      --arch=x86_64|--arch=amd64) LINUX_ARCH=x86_64 ;;
      --arch=arm64|--arch=aarch64) LINUX_ARCH=aarch64 ;;
      *) echo "unknown option $a" >&2; exit 2 ;;
    esac
  done
  if [ "$WITH_DATA" = 1 ]; then
    SUFFIX=-with-data
    echo "NOTE: --with-data puts the original game's data (EA's) into the archive: for your own machines only, never publish it." >&2
  else
    SUFFIX=
  fi
}
stage_legal() {
  cp LICENSE "$1/LICENSE.txt"
  python3 packaging/third_party_licenses.py "$1/THIRD-PARTY-LICENSES.txt" --target "$2" ${3:+--dxc "$3"} >/dev/null
}
stage_game_dir() {
  mkdir -p "$1"
  brand_readme packaging/GAME-DATA.txt > "$1/PUT-GAME-DATA-HERE.txt"
}
# the double-click script of the game's --export-textures (the originals under their HD pack names, for a player's upscaler):
# stage_export_textures <stage dir> <export_textures.bat | export_textures.sh | export_textures.command>
stage_export_textures() {
  sed "s/@APP@/$APP_ID/g" "packaging/$2" > "$1/$2"
  chmod +x "$1/$2"
}
# the double-click script of the game's --send (the game data to a phone / TV / computer on the network, `transfer_cli.rs`):
# stage_send_to_device <stage dir> <send_to_device.bat | send_to_device.sh | send_to_device.command>
stage_send_to_device() {
  sed "s/@APP@/$APP_ID/g" "packaging/$2" > "$1/$2"
  chmod +x "$1/$2"
}
stage_enhanced_layouts() {
  mkdir -p "$1/enhanced"
  cp -R enhanced/layouts enhanced/fonts "$1/enhanced/"
}
