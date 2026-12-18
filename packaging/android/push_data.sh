#!/bin/sh
# PLATFORM GLUE: copy the game data to the phone, once (packaging/android/README.md). The APK has none: the app reads
# <external files>/game = /sdcard/Android/data/com.fussraider.openunleashed/files/game. Install the APK first (the folder
# belongs to the package; adb may write there, a file manager may not on Android 11+).
#
#   packaging/android/push_data.sh           push what is missing or differs (per folder by total size, then adb push --sync)
#   packaging/android/push_data.sh --check   only compare the phone with the computer
#   packaging/android/push_data.sh --hd      also the HD texture pack (~1.2 GB; BC7, which the phone's GPU cannot take as it is:
#                                             decoded on the CPU, slow and memory hungry; opt in)
#   packaging/android/push_data.sh --internal  the data into the app's internal files folder instead, streamed as one tar through
#                                             `run-as` (the build is debuggable), so the files belong to the app: for a device whose
#                                             app cannot read what adb writes into its external folder (an Android TV 14); the game
#                                             takes the internal copy when the external one has no GameData (android.rs). Replaces
#                                             the whole internal copy every time; no --check / --hd there.
#
# The source is only read: $NFS5_GAME_PATH, else ~/Games/NFS-Porsche-Unleashed/game_info/data; the HD pack is
# $NFS_HD_PACK. Nothing goes into the repository.
set -eu
cd "$(dirname "$0")/../.."
PKG=com.fussraider.openunleashed
SRC="${NFS5_GAME_PATH:-$HOME/Games/NFS-Porsche-Unleashed/game_info/data}"
HD="${NFS_HD_PACK:-}"
DEST=/sdcard/Android/data/$PKG/files
CHECK=0
WANT_HD=0
INTERNAL=0
for a in "$@"; do
  case "$a" in
    --check) CHECK=1 ;;
    --hd) WANT_HD=1 ;;
    --internal) INTERNAL=1 ;;
    *) echo "unknown option $a" >&2; exit 2 ;;
  esac
done
[ -d "$SRC/GameData" ] && [ -d "$SRC/FEData" ] || { echo "no game data at $SRC (GameData, FEData; set NFS5_GAME_PATH)" >&2; exit 1; }
adb get-state >/dev/null 2>&1 || { echo "no phone: connect it with USB debugging on (adb devices)" >&2; exit 1; }
adb shell pm path $PKG >/dev/null 2>&1 || { echo "$PKG is not installed: packaging/android/build.sh --install first" >&2; exit 1; }

if [ "$INTERNAL" = 1 ]; then
  SIZE_KB=$(du -sk "$SRC/GameData" "$SRC/FEData" | awk '{s += $1} END {print s}')
  FREE_KB=$(adb shell df -k /data | awk 'NR==2 {print $4}' | tr -d '\r')
  echo "data: $((SIZE_KB / 1024)) MB, free on the device: $((FREE_KB / 1024)) MB (an older internal copy is replaced)"
  echo "game data -> the app's internal files/game (run-as)"
  adb shell "run-as $PKG sh -c 'rm -rf files/game && mkdir -p files/game'"
  ROOTF=$(cd "$SRC" && ls *.txt *.ini *.xml nfs5.exe 2>/dev/null | tr '\n' ' ')
  # one tar: the two data folders, the root's files, the repository's enhanced/ (macOS tar: no AppleDouble files)
  (COPYFILE_DISABLE=1 tar --no-mac-metadata -cf - -C "$SRC" GameData FEData $ROOTF -C "$(pwd)" enhanced) \
    | adb exec-in "run-as $PKG sh -c 'tar -xf - -C files/game'"
  adb shell "run-as $PKG sh -c 'du -sh files/game; ls files/game'"
  exit 0
fi

# bytes of every file under a folder of the computer / of the phone
host_bytes() { find "$1" -type f -print0 2>/dev/null | xargs -0 stat -f %z 2>/dev/null | awk '{s += $1} END {print s + 0}'; }
phone_bytes() { adb shell "find '$1' -type f -exec stat -c %s {} + 2>/dev/null" | tr -d '\r' | awk '{s += $1} END {print s + 0}'; }

# push one folder (or file) to <dest dir>/<its name> when the totals differ
sync_item() {
  src="$1"; dest_dir="$2"; name=$(basename "$src")
  h=$(host_bytes "$src"); p=$(phone_bytes "$dest_dir/$name")
  if [ "$h" = "$p" ]; then
    echo "  $name: on the phone ($((h / 1048576)) MB)"
  elif [ "$CHECK" = 1 ]; then
    echo "  $name: DIFFERS (computer $((h / 1048576)) MB, phone $((p / 1048576)) MB)"
  else
    echo "  $name: pushing ($((h / 1048576)) MB, phone has $((p / 1048576)) MB)"
    adb shell mkdir -p "$dest_dir"
    adb push --sync "$src" "$dest_dir/" | tail -1
  fi
}

SIZE_KB=$(du -sk "$SRC/GameData" "$SRC/FEData" | awk '{s += $1} END {print s}')
[ "$WANT_HD" = 0 ] || [ -d "$HD" ] || { echo "no HD pack at '$HD' (set NFS_HD_PACK)" >&2; exit 1; }
[ "$WANT_HD" = 1 ] && SIZE_KB=$((SIZE_KB + $(du -sk "$HD" | awk '{print $1}')))
FREE_KB=$(adb shell df -k /sdcard | awk 'NR==2 {print $4}' | tr -d '\r')
echo "data: $((SIZE_KB / 1024)) MB, free on the phone: $((FREE_KB / 1024)) MB"
if [ "$CHECK" = 0 ] && [ "$FREE_KB" -lt $((SIZE_KB + 1048576)) ]; then echo "not enough space on the phone (the data + 1 GB)" >&2; exit 1; fi

echo "game data -> $DEST/game"
sync_item "$SRC/GameData" "$DEST/game"
sync_item "$SRC/FEData" "$DEST/game"
# the root's files the port reads (fe.txt, install.txt, nfs5.ini, version.txt, ...; nfs5.exe for the movie decoder's tables,
# `MadTables::from_exe`): small, synced every time
if [ "$CHECK" = 0 ]; then
  for f in "$SRC"/*.txt "$SRC"/*.ini "$SRC"/*.xml "$SRC"/nfs5.exe; do
    [ -f "$f" ] && adb push --sync "$f" "$DEST/game/" >/dev/null 2>&1
  done
  # the enhanced game's own front-end layouts (the repository's, not original data), as stage_data.sh puts them in a package
  adb push --sync enhanced "$DEST/game/" >/dev/null 2>&1
  echo "  root files and enhanced/: synced"
fi
if [ "$WANT_HD" = 1 ]; then
  echo "HD pack -> $DEST/hd_textures"
  for d in "$HD"/*; do sync_item "$d" "$DEST/hd_textures"; done
fi
adb shell "du -sh $DEST/game $DEST/hd_textures 2>/dev/null"
