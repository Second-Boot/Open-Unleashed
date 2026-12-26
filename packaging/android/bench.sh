#!/bin/sh
# PLATFORM GLUE: frame times on the phone, for before / after comparisons (packaging/android/README.md, "Measuring").
# One self-driving windowed race per set (alps, car 993, 3 opponents, NFS_AUTOPILOT=1 --follow, muted), SECS seconds each; the
# first two `perf:` lines (the start, the first corners) are dropped and the rest summed up: one row per set.
#
#   packaging/android/bench.sh [--secs N] [--track T] [--env "K=V .."] [--menu] SET...
#     SET = an NFS_ENH value (off, all, lite, E1,E3=1, ...) or `phone` (no NFS_ENH: what a first start on the phone picks)
#     --menu   the front end instead of a race (the main menu as a start shows it)
#   e.g.  packaging/android/bench.sh phone all off
#
# Every run's log stays in build/android/runs/<time>/ (the full perf lines; NFS_PERF_GPU=1 adds the GPU ms of the timed passes).
set -eu
cd "$(dirname "$0")/../.."
SECS=60
TRACK=alps
ENV=""
MENU=0
while [ $# -gt 0 ]; do
  case "$1" in
    --secs) SECS="$2"; shift 2 ;;
    --track) TRACK="$2"; shift 2 ;;
    --env) ENV="$ENV $2"; shift 2 ;;
    --menu) MENU=1; shift ;;
    *) break ;;
  esac
done
[ $# -gt 0 ] || { echo "usage: bench.sh [--secs N] [--track T] [--env \"K=V\"] [--menu] SET..." >&2; exit 2; }
ROWS=""
for set in "$@"; do
  OUT="build/android/runs/$(date +%Y%m%d-%H%M%S)-$(echo "$set" | tr ',=' '_-' | cut -c1-40)"
  ENH_ARGS=""
  [ "$set" = phone ] || ENH_ARGS="--enh $set"
  if [ "$MENU" = 1 ]; then
    # shellcheck disable=SC2086
    packaging/android/run.sh --for "$SECS" --skip-intro --out "$OUT" $ENH_ARGS --env "NFS_PERF_GPU=1 $ENV" >/dev/null 2>&1 || true
  else
    # shellcheck disable=SC2086
    packaging/android/run.sh --for "$SECS" --out "$OUT" $ENH_ARGS --env "NFS_AUTOPILOT=1 NFS_PERF_GPU=1 $ENV" -- "$TRACK" 993 --follow --opponents 3 >/dev/null 2>&1 || true
  fi
  ROW=$(grep 'perf: scene=' "$OUT/open-unleashed.log" | grep -v 'scene=intro' | tail -n +3 | sed 's/.*perf: //' | awk -v set="$set" '
    { for (i = 1; i <= NF; i++) { split($i, kv, "="); v[kv[1]] = kv[2] }
      if ($0 ~ /frame_ms/) { n++; fps += v["fps"]; split($0, a, "frame_ms mean="); split(a[2], b, " "); fm += b[1];
        split($0, c, " p95="); split(c[2], d, " "); p95 += d[1]; split($0, e, "cpu_ms mean="); split(e[2], f, " "); cm += f[1];
        g = v["gpu_ms"]; if (g != "n/a") { gm += g; gn++ } scene = v["scene"]; size = v["size"] } }
    END { if (n == 0) { printf "%-28s no perf lines\n", set; exit }
      printf "%-28s %-5s %-9s fps %5.1f  frame %6.1f ms (p95 %6.1f)  cpu %6.1f ms  gpu %s  [%d lines]\n", set, scene, size, fps / n, fm / n, p95 / n, cm / n,
        (gn ? sprintf("%6.1f ms", gm / gn) : "n/a"), n }')
  echo "$ROW   ($OUT)"
  ROWS="$ROWS$ROW
"
done
echo
echo "summary ($([ "$MENU" = 1 ] && echo menu || echo "$TRACK race"), ${SECS}s each, $(adb shell getprop ro.product.model | tr -d '\r'))"
printf "%s" "$ROWS"
