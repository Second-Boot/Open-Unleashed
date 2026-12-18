#!/bin/sh
# PLATFORM GLUE: start the game on the phone with a command line, wait for it to end and fetch what it wrote
# (packaging/android/README.md, "Scripted runs").
#
#   packaging/android/run.sh [options] [--] <the game's arguments>
#     --enh SET      NFS_ENH (off = the original's frame, all = the full set, E1,E3 = chosen ones; default: the stored / phone set)
#     --env "K=V .." more variables (NFS_GPU_CLASS=strong, NFS_PERF_GPU=1, NFS_PERF_LOG=2, ...)
#     --sound        the device's sound (default: muted, NFS_MUTE=1)
#     --wait SECS    give up after SECS (default 600); the game ends by itself after --autotest / --screenshot
#     --for SECS     stop it after SECS (a windowed run that never ends by itself: the measurement below)
#     --skip-intro   tap the screen through the start-up movies (a muted run's movies wait for a sound that never plays); the
#                    --for time counts from the start
#     --out DIR      where the log and the run's files go (default: build/android/runs/<time>)
#   e.g.  run.sh --for 90 --env NFS_AUTOPILOT=1 -- alps 993 --follow --opponents 3    (a windowed race that drives itself, the
#                                                                         phone's set: the `perf:` lines are the measurement)
#         run.sh --for 90 --enh off --env NFS_AUTOPILOT=1 -- alps 993 --follow --opponents 3   (the original's frame)
#         run.sh --for 40                                                  (the front end as a start shows it)
#         run.sh -- alps 993 --autotest 60 --opponents 3 --record run.csv   (a scripted race: no frames, the recording fetched)
#         run.sh -- alps 993 --screenshot alps.png                            (a still, fetched to the out dir)
# NFS_ANDROID_PKG = another application id (the build.sh --test-id package: com.fussraider.openunleashed.importtest).
# Relative paths of --screenshot / --record land in the app's external files dir, which is fetched.
set -eu
cd "$(dirname "$0")/../.."
PKG=${NFS_ANDROID_PKG:-com.fussraider.openunleashed}
EXT=/sdcard/Android/data/$PKG/files
ENH=""
ENV=""
MUTE=1
WAIT=600
FOR=0
SKIP=0
OUT=""
while [ $# -gt 0 ]; do
  case "$1" in
    --enh) ENH="$2"; shift 2 ;;
    --env) ENV="$ENV $2"; shift 2 ;;
    --sound) MUTE=0; shift ;;
    --wait) WAIT="$2"; shift 2 ;;
    --for) WAIT="$2"; FOR=1; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    --skip-intro) SKIP=1; shift ;;
    --) shift; break ;;
    *) break ;;
  esac
done
ARGS="$*"
[ "$MUTE" = 1 ] && ENV="NFS_MUTE=1 $ENV"
OUT="${OUT:-build/android/runs/$(date +%Y%m%d-%H%M%S)}"
mkdir -p "$OUT"
adb shell am force-stop $PKG
adb shell "touch $EXT/.run_mark"
sleep 1
EXTRAS=""
[ -n "$ARGS" ] && EXTRAS="$EXTRAS --es args '$ARGS'"
[ -n "$ENH" ] && EXTRAS="$EXTRAS --es enh '$ENH'"
ENV=$(echo "$ENV" | sed 's/^ *//; s/ *$//')
[ -n "$ENV" ] && EXTRAS="$EXTRAS --es env '$ENV'"
echo "start: args=[$ARGS] enh=[${ENH:-default}] env=[$ENV]"
adb shell "am start -W -n $PKG/com.fussraider.openunleashed.UnleashedActivity $EXTRAS" >/dev/null
sleep 3
T=0
if [ "$SKIP" = 1 ]; then
  # a tap every 2 s until the log shows the front end (the movies need the window first; a tap skips one movie)
  for _ in $(seq 1 30); do
    adb shell cat "$EXT/open-unleashed.log" 2>/dev/null | grep -q 'perf: scene=menu' && break
    adb shell cat "$EXT/open-unleashed.log" 2>/dev/null | grep -q 'perf: scene=intro' && adb shell input tap 1200 540
    sleep 2; T=$((T + 2))
  done
fi
while adb shell pidof $PKG >/dev/null 2>&1; do
  if [ "$T" -ge "$WAIT" ]; then
    [ "$FOR" = 1 ] || echo "still running after ${WAIT}s: stopped"
    adb shell am force-stop $PKG; break
  fi
  sleep 5; T=$((T + 5))
done
adb pull "$EXT/open-unleashed.log" "$OUT/" >/dev/null
# what this run wrote beside the log (stills, recordings)
for f in $(adb shell "find $EXT -maxdepth 1 -type f -newer $EXT/.run_mark \\( -name '*.png' -o -name '*.csv' -o -name '*.rpl' \\)" | tr -d '\r'); do
  adb pull "$f" "$OUT/" >/dev/null && echo "fetched $(basename "$f")"
done
echo "log: $OUT/open-unleashed.log"
grep -E 'perf: scene|PANIC|FATAL|ERROR' "$OUT/open-unleashed.log" | sed 's/^[^ ]* *[A-Z]* [^ ]* //' || true
