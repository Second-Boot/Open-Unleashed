# Building from source

**English** | [Русский](../ru/building.md)

## Requirements

- Rust 1.95 or newer (`rustup`);
- CMake 3.16 or newer and a C compiler (Xcode command line tools, Visual Studio build tools or `build-essential`): the
  library SDL3 (zlib licence) — the window, keyboard, mouse and controllers — is built from the source the `sdl3-src`
  crate ships (through `sdl3-sys`) and linked statically, so nothing has to be installed system-wide;
- the game data as described in [game data](game-data.md);
- Linux: the development packages `libasound2-dev libudev-dev libx11-dev libxkbcommon-dev libwayland-dev
  libxcursor-dev libxrandr-dev libxi-dev libxinerama-dev libvulkan-dev libxext-dev libxfixes-dev libxrender-dev
  libxss-dev libxtst-dev libegl-dev wayland-protocols pkg-config` (SDL's X11 and Wayland back ends; the libraries
  themselves are loaded at run time).

## Run

```sh
cargo run --release -p open-unleashed                 # as the original: intro movies, then the front end
cargo run --release -p open-unleashed -- alps 993     # straight into a race (track, car)
cargo run --release -p open-unleashed -- --debug-menu # the developer text menu: quick race, career, missions…
```

## Tests

```sh
cargo test --workspace
```

Tests that read the original data skip themselves when the game is not found. Tests that check values read from the
data know three copies of it: the retail English release (USA 2000, the reference), the German European 3.0 disc
(the retail data with German speech, chapter-movie sound, its own 17 pt font, loading-screen and race-button art) and one
modded repack. On any other copy (another language or version, modded files) they fail with an `UNKNOWN GAME DATA SET` message listing the files
that differ: that is not a fault of the port — report it with the message, and the copy is added as a known one.

## Release archives

```sh
packaging/build_macos.sh      # universal macOS app (arm64 + x86_64)
packaging/build_windows.sh    # Windows x64, cross-built in Docker (+ the official DirectX Shader Compiler: dxcompiler.dll, dxil.dll beside the exe)
packaging/build_linux.sh      # Linux x86_64, built in Docker
packaging/build_linux.sh --arch=arm64   # Linux aarch64 (ARM boards, laptops), built in Docker
```

The archives go to `target/dist/`. They contain the engine, an empty `game/` folder with instructions, `LICENSE.txt`
and `THIRD-PARTY-LICENSES.txt` — never any file of the original game.

## Command-line options

| Option | Effect |
|---|---|
| `<track> <car>` | start straight into a race, e.g. `alps 993` |
| `--opponents <n>`, `--laps <n>`, `--backwards`, `--quick-knockout` | quick-race opponents, laps, direction, lap knockout |
| `--career <tournament id>` | the next event of that Evolution tournament from the saved career |
| `--mission` | the current Factory Driver mission (`NFS_MISSION=<idx>` picks one) |
| `--replay <file>` | play back a saved replay |
| `--fe=<screen>` | open the front end on a given screen (`garage`, `carcompare`, …) |
| `--debug-menu` | the developer text menu |
| `--export-textures <dir>` | write every texture under its HD pack name as a PNG into `<dir>` and quit, no window (`enhanced.md`, HD textures) |
| `--send` | an interactive console flow that sends your game data to a device on the same network (it shows a one-time code); the release archives start it with `send_to_device.{sh,command,bat}`; no window |
| `--send-to <host[:port]> --code <nnnn>` | the same without questions: send to that address with the code the device shows (scripts, tests); default port 9460/TCP |
| `--receive <dir>` | a desktop receiver: prints its name, one-time code and address, announces itself on the network (mDNS `_openunleashed._tcp`), installs what a sender sends into `<dir>` |
| `--import <folder\|zip\|iso> <dest>` | extract the game data of a folder, a ZIP or an ISO disc image into `<dest>` (validated, staged next to `<dest>` and renamed into place) and quit, no window |
| `--setup` | show the first-start setup screen (it appears by itself when no game data is found and the run is not scripted): choose a ZIP / ISO / folder (a system picker on Android, drag and drop on a desktop) or receive the data over the network; the game then starts on what was installed. `NFS_LANG=ru` picks the language, the folder is `NFS5_GAME_PATH` or `game/` beside the executable |
| `--setup-shot <state> --screenshot <png>` | draw one state of that screen off screen (`home`, `home-picker`, `error`, `receive`, `receive-starting`, `receiving`, `receive-error`, `import`, `import-starting`, `done`; `NFS_SHOT_SIZE=WxH`; `NFS_SETUP_T=<seconds>` since the screen began, default 1.2) and quit; `flow-receive` / `flow-import` with `--screenshot <folder>` write the numbered frames of a scripted run (`NFS_SETUP_FPS`, default 30). `NFS_SETUP_ANIM=0` turns the screen's motion off (the Android build sets it when the system's animations are off) |
| `--autotest <s> [--follow]` | drive for `s` seconds without a window, then exit (testing) |
| `--screenshot <png>` | render one frame to a file |
| `--perf-bench <frames>` | with `--screenshot` (a race or a `--fe=<screen>` still): before the still, draw the frozen frame again (warm-up, then `<frames>` measured) and log a `PERF` line (median / p95 GPU and CPU ms) and a `PERFSTAGE` line (GPU ms per stage); `scripts/perf_bench.sh` runs the fixed scenes |
| `--record <csv>` | per-tick controls / car state (testing) |
| `--layout <screen>` | draw a front-end screen and walk its buttons (testing) |

## Environment variables

| Variable | Effect |
|---|---|
| `NFS5_GAME_PATH=<folder>` | the game data folder |
| `NFS5_SAVE_DIR=<folder>` | the saves folder |
| `NFS_TRAFFIC=0..3`, `NFS_TRAFFIC_SEED=<n>` | traffic density (none / light / medium / heavy), repeatable spawns |
| `NFS_NO_CARCOL=1` | no car-to-car collisions |
| `NFS_ALL_CARS=1` | test glue: every car of the catalogue in the single-player car lists (quick race, the knockouts), as the original's all-cars cheat gives them; the career's lists are unchanged. A car whose model file (`GameData/CarModel/<model>.crp`) is missing is never listed (the retail disc's four bonus cars) |
| `NFS_ALL_TRACKS=1` | test glue: every track is open in the single-player track lists (quick race and the rest), as the network game lists them, whatever the career year |
| `NFS_DEMO=1` | frame rate, GPU, graphics API and system in the window title; the window stays on top (for recordings); a scripted run's window (`NFS_NO_FOCUS`), otherwise hidden, is shown, still without taking the focus |
| `NFS_AUTOPILOT=1` with `--follow` | a windowed race drives itself (for recordings); `NFS_AUTOPILOT=ai` — the opponents' AI drives the player's car |
| `NFS_AI_TRACE=<idx>` | a quarter-second trace of one AI car in the log |
| `NFS_PHOTO_DIR=<folder>` | where photo mode saves its pictures (default `Pictures/PorscheUnleashed`) |
| `NFS_FPS_CAP=<n>` | at most `n` frames a second (frame pacing only); wins over the frame rate limit row of the enhancements tab (Options > graphics) |
| `NFS_LOBBY_ADDRESS=host[:port]` | the internet lobby's address (overrides `lobby.txt` `address=` in the saves folder and the built-in default; see [install](install.md)) |
| `NFS_PAD_KIND=xbox`/`ps`/`nintendo` | test glue: shows the pad button icons (bottom bar, pause menu, result pages, replay-save dialog) as if a pad of that kind were connected, so stills need no hardware |
| `NFS_MIC=1` | voice chat from the microphone: in a network session the game sends your voice from the default input device to the other players, as the original did. Off by default (you still hear the others) |
| `WGPU_BACKEND=vulkan`/`gl`/`dx12`/`metal` | the graphics API (by default Vulkan / Metal / Direct3D 12, OpenGL only without them) |
| `NFS_GPU_PROFILE=1` | a per-pass GPU timing in the log, every 120 frames (diagnostics; slows the frame down). `NFS_GPU_PROFILE=minimal` asks for a plain GPU device with no optional features |
| `NFS_TEST_PI5_LIMITS=1` | test glue: the GPU device is asked with a Raspberry Pi 5's limits (15 inter-stage shader variables, textures up to 7680), so that anything above them fails validation on any machine; the requested limits are logged |
| `NFS_ENH_AUTO=0` / `1` | the first run's enhancement set (no `enhancements.json`, no `NFS_ENH`) is chosen from this machine's frame times, measured while the first race loads (the loading screen says so): the original's frame, the full defaults, then the steps of the light preset and beyond, kept while the frame stays under the time of min(display refresh, 60) fps less 20 %. The set is what the `0` key turns on; the first run still shows the original's look. `0` never measures (the set of the GPU class stays), `1` measures in a scripted run too (test glue; scripted runs skip it otherwise). One `enhancement set chosen` line in the log gives the times, the budget and the choice |
| `NFS_ENH_AUTO_BUDGET=<ms>` | test glue: the measurement's budget in ms a frame instead of the display's (a weak machine simulated on a strong one) |
| `NFS_ENH_AUTO_PROBE=<words>` | test glue: how the measurement times a candidate, comma-separated: `log` one log line per candidate (its frames' times, its pipeline builds), `ref` each candidate also timed as `--perf-bench` times a set (logged only), `warm=<ms>` / `timed=<ms>` the least warm-up / timed time |
| `NFS_ENH_AUTO_SHOT=<path>` | test glue: the loading screen with the measurement's caption written as a still (with `NFS_ENH_AUTO=1` in a scripted run) |
| `NFS_RACE_PANEL=<tick>:<action>[,...]` | test glue for the race panel: its actions at game ticks, e.g. `0:open,128:E1:+1,256:close`. Actions: `open`, `close`, `row+`, `row-`, `lvl+`, `lvl-`, `enh` (the enhancements key `0`), or `<row token>:<delta>` (a row's token is its key in `enhancements.json`). With `NFS_RACE_KEYS` the tokens `bq`, `lb`, `rb`, `comma`, `period`, `0` press the panel's keys in a `--screenshot` race |
| `NFS_HUD_DRAG=<tick>:<x1>,<y1>><x2>,<y2>` | test glue: a left-button drag of the race HUD in a scripted race — the button goes down at `(x1, y1)` (window pixels) on that game tick, the pointer moves to `(x2, y2)` over twelve frames and the button comes up there (with `NFS_SHOT_WINDOW=1`, so the HUD is drawn), e.g. `NFS_HUD_DRAG=475:440,45>300,200` |
| `NFS_FULLSCREEN_TEST=<tok>[,...]` | test glue for full screen: `start` creates a scripted window (`NFS_NO_FOCUS`, never full screen otherwise) full screen, a number flips full screen that many seconds after the first frame (Alt+Enter's own path), `WxH` is the race's mode as if picked in Options → Graphics (a command-line race takes it at the first frame), `stored` reads the race mode kept in `display.json` as a played start does; nothing is stored. With `NFS_DEMO=1` to see the window, e.g. `NFS_FULLSCREEN_TEST=2,6,1024x768` |
| `NFS_RACE_KEYS=<token>[;...]` | test glue: key presses in a `--screenshot` race, in the window's order (the race panel, photo mode, the pause menu, then the race's keys), each logged with the state after it. Keys: `esc`, `p`, `k`, `enter`, `up`, `down`, `tab`, `f11`, `f12`, `kp-`, `kp+`, `0`, `altp` (Alt+P), `bq`, `lb`, `rb`, `comma`, `period`; and `pause` (the pause menu up), `lights`, `replaysave`, `replayover`, `results`; `ptr<x>/<y>` moves the pointer to that point of the 640 × 480 HUD |
| `NFS_OFFSCREEN_FRAMES=1` | test glue: the windowed frame loop draws each frame into an image of the window's size instead of the window (a window nothing shows gives no drawable, and the loop then draws nothing), for timing real frames in a scripted run; the read-back adds to the frame time |
| `NFS_RES_PROBE=1` / `NFS_RES_CHECK=1` | test glue: `NFS_RES_PROBE=1` logs one `RESPROBE` line (target `res_probe`) with what the GPU side holds (textures, meshes, materials: all and live, their bytes, the mesh arena) and the process's resident memory at each race start, each race let go and each change of the front end's 3-D cars, to see that nothing grows from race to race. `NFS_RES_CHECK=1` never hands a released texture, mesh or material slot out again and warns (target `res_check`, once per slot) when a frame still draws one. With the probe on, the race start's line also carries the load's `load_ms`, and each change of the front end's cars logs a `FECARCACHE` line (the change's `ms`, the cached cars and their MiB, hits / uploads) |
| `NFS_FE_CAR_CACHE=<cars>[,<MiB>]` | how many of the front end's car previews let go stay uploaded, so scrolling back to a car shown a moment ago shows it at once (least recently shown out first; nothing drawn changes). Default `6,256`: at most 6 cars and 256 MiB of their video memory; `0` = off. A race start gives them all back |
| `NFS_TEST_MESH_OOM=<n>[+]` | test glue: the `n`-th mesh buffer pair the renderer makes (a mesh arena chunk or a dynamic mesh, counted from 1) is refused by the device, as when video memory runs out: on its first try only (the second try after waiting for the device succeeds), or with `+` every pair from the `n`-th on (those meshes are not drawn; the first failure is logged once with the sizes, the game goes on) |
| `NFS_RACE_REUSE=0` / `NFS_SHOT_REPLAY=1` | test glue: the automatic replay and a restart take back the track's and the sky's uploads of the race's pass before whenever their inputs are the same; `NFS_RACE_REUSE=0` uploads them afresh. `NFS_SHOT_REPLAY=1` takes the `NFS_SHOT_TICKS` stills in the replay pass instead (`<prefix>.replay.t<tick>.png`), to compare the two |
| `NFS_FE_ANIM_LOG=<dir>[:<ms>[:<every ms>]]` | test glue: a windowed front-end run writes every frame's animation clocks against the wall clock (`<dir>/phases.csv`: the screen's 128 Hz ticks, the movies' frames, the turntable, the cursor, the transitions) and, with `NFS_OFFSCREEN_FRAMES=1`, the first frame after each `<every>` ms (default 250) as `<dir>/w<ms>.png`; the program ends after `<ms>` (default 10000). With `NFS_FPS_CAP` it compares the front end at two frame rates |
| `NFS_FE_EXIT_SHOTS=<dir>` | test glue: when the front end is left (a race launch, the quit) the frame on show at that moment (`x000_0000.png`) and every frame of its closing animation (`x<frame>_<ms>.png`) are written to `<dir>` |
| `NFS_WINDOW_SHOT=<prefix>@<t1>,<t2>,…` | test glue: a windowed race that drives itself (`--follow` without `--autotest`) writes the frame the window loop draws at the first frame of each listed game tick as `<prefix>.w<tick>.png` and ends after the last; with `NFS_OFFSCREEN_FRAMES=1` it is the frame's own image. The reference a scripted still of the same tick is compared with |
| `NFS_SHOT_WINDOW=0` / `1` | test glue: a scripted still (`--screenshot`, `NFS_SHOT_TICKS`, photo-mode stills) of a run with an enhancement on is taken as the window shows that tick: the cars' animations are stepped every tick and the last 3 s before the still are drawn as window frames (the HUD's trays slid in, the wing up, motion blur and the renderer's eased state as in a window). `0` turns this off, `1` turns it on with `NFS_ENH=off` too |
| `NFS_SHOT_EYE=<x,y,z>:<x,y,z>` | test glue: the main view's eye and target put at these world points (drawing only), e.g. for `NFS_SHOT_TICKS` stills of one place of the track |
| `NFS_ORBIT_STICK=<x>,<y>[,<tick>]` | test glue: the right stick held at `x`, `y` (-1..1, y down positive) for the enhancement «turn the camera with the right stick» (E55), let go at the tick given; read by that camera turn only |
| `NFS_GUARD=0`/`1` | the start-up crash guard (see [install](install.md)): on by default in a normal release run, `0` turns it off, `1` forces it |
| `NFS_SHADER_CACHE=0` | no shader cache. By default the game keeps the pipelines it built (Vulkan: a pipeline cache, `vulkan/`) and the compiled shaders (Direct3D 12: the DXC output, `dx12/`, at most 256 MB) in `shader-cache` in its data folder (inside `NFS5_SAVE_DIR` when that is set), so a later start does not compile them again; a damaged or outdated file is ignored and rebuilt. Metal and OpenGL keep nothing (Metal has its own cache) |
| `NFS_SHADER_CACHE_DIR=<folder>` | the shader cache in this folder instead |

## `nfs5.ini`

The port reads the `nfs5.ini` of the Verok patch, from the game data folder (beside `nfs5.exe`), with the same keys, defaults and effects as the patched original; without the file the defaults apply. Section `[NFS5]`:

| Key (default) | Effect |
|---|---|
| `Language=English` | `English`, `French`, `German`, `Italian`, `Spanish`, `Swedish`, `PortBrzl` (any case); anything else is English |
| `NoMovies=0` | 1 skips the start-up movies |
| `Fog=1` | 0 turns the weather fog off |
| `Filtering=1` | 0 samples textures with nearest-neighbour instead of bilinear filtering |
| `CarControl=0` | 1 keeps the steering, throttle and brake live after a human car has finished the race |

`ThrashDriver`, `WindowedMode`, `SingleProcAffinity`, `CpuLimit` and `NoErrorReporting` belong to the original's Windows / Direct3D start-up and are ignored.

## Code layout

| Crate | Role |
|---|---|
| `nfs-formats` | the original's file formats |
| `nfs-assets` | game-data location, tracks, cars, textures |
| `nfs-physics` | vehicle model, collisions |
| `nfs-game` | race logic, AI, traffic, police, career, front-end runtime |
| `nfs-renderer` | wgpu renderer reproducing the original's look |
| `nfs-audio`, `nfs-input`, `nfs-net` | sound, controls and force feedback, the network protocol |
| `open-unleashed` | the game application |
| `tools/` | asset viewers and extractors |

The private build with `--with-data` takes the HD pack from the folder `NFS_HD_PACK` names (`<root>/x4`); a public build never has one.

## iPhone

`packaging/build_ios.sh [--fast] [--install]` builds `target/ios/OpenUnleashed.app` for a real device (arm64) with the game data inside and signs it with the "Apple Development" certificate in the keychain; `--install` puts it on the connected device. Needs Xcode signed in to a developer account, `xcodegen` and `rustup target add aarch64-apple-ios`. Such a bundle holds the original's assets: for your own device only, never share it. `--no-data` leaves the data out (the app starts on its setup screen); `--ipa` is the public build: no data, not signed, packed as `target/ios/OpenUnleashed-ios.ipa` for the player's own signing tool (it needs no certificate).

On the phone the touch screen is a pad in a race and a mouse elsewhere; a Bluetooth pad works beside it. `NFS_TOUCH_PAD=1` shows the pad on a desktop; with it `NFS_TOUCH_STEER=<0..3>` picks the steering (floating stick, fixed stick, buttons, tilt), `NFS_TOUCH_HUD=<0..1>` the places of the gauges (raised, as in the original) and `NFS_TOUCH_INSETS=<left>,<right>` stands for a camera cut-out in pixels, `NFS_TOUCH_DUO=1` for an iPhone Duo (its layout of the buttons; the screen is `NFS_SHOT_SIZE`, 2853x2007 or 2034x1398).

## Android

`packaging/android/build.sh [--fast] [--install] [--abi=arm64-v8a,armeabi-v7a]` builds `build/android/OpenUnleashed.apk` (arm64 by default; `armeabi-v7a` adds 32-bit ARM, which many TV boxes run; Vulkan) **without** the game data. It is signed with the keystore `NFS_ANDROID_KEYSTORE` names (PKCS12, alias `NFS_ANDROID_KEY_ALIAS`, default `openunleashed`; password in `NFS_ANDROID_KEYSTORE_PASS` or the file `NFS_ANDROID_KEYSTORE_PASS_FILE`), else with a debug key kept in `build/android/` — an APK updates an installed one only when both have the same key. A start without data shows the setup screen; for development, `packaging/android/push_data.sh` copies your game data to the phone once (`Android/data/<package>/files/game`), so an update does not send it again. Needs the Android SDK (platform 34, build-tools 34, NDK 27), a JDK, `cargo-ndk`, `rustup target add aarch64-linux-android` (and `armv7-linux-androideabi` for 32-bit), CMake and Ninja (SDL is built from source there as `libSDL3.so`, and the APK carries SDL's own Java activity). `packaging/android/run.sh` starts the game on the phone with a command line and fetches its log and files; `packaging/android/bench.sh` measures frame times (`packaging/android/README.md`).

The touch screen works as on the iPhone; a Bluetooth or USB pad works beside it. The back gesture is ESC in the menus and the pause in a race.
