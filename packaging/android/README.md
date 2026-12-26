# Android build

The port as an Android app: SDL3's own Android model (SDL's Java activity, `libSDL3.so`, the game's library), Vulkan through
wgpu, the touch screen as a pad in a race and as the mouse elsewhere. The APK carries **no game data**: on the first start the
setup screen (`crates/open-unleashed/src/setup/`) installs the player's own copy once into the app's storage — a ZIP / ISO / folder
picked with the system's picker, or a transfer over the network from a computer (`send_to_device` of the desktop archive) — and an update
of the APK keeps it. For development `push_data.sh` copies the data by adb instead. `build.sh --test-id` builds a separate package
(`com.fussraider.openunleashed.importtest`, own data and saves) beside the main one. The release APK holds arm64 and 32-bit ARM
(`--abi=arm64-v8a,armeabi-v7a`) and is signed with the project's release key (`NFS_ANDROID_KEYSTORE`, `build.sh`); it is not debuggable: `run.sh`, `bench.sh` and
`push_data.sh --internal` need a build with the debug key.

## Toolchain (once)

Android command-line tools under `/opt/homebrew/share/android-commandlinetools` (platform `android-34`, build-tools `34.0.0`,
NDK `27.2.12479018`), openjdk (`/opt/homebrew/opt/openjdk`), `adb`, `rustup target add aarch64-linux-android`, `cargo install cargo-ndk`,
CMake and Ninja (Homebrew; SDL's build).
The paths can be overridden with `ANDROID_HOME`, `ANDROID_NDK_HOME`, `JAVA_HOME`.

## Build, install, data

```sh
packaging/android/build.sh [--fast] [--install]   # build/android/OpenUnleashed.apk (--fast ~28 MB, thin LTO, quicker to build)
packaging/android/push_data.sh                     # once: ~520 MB of game data -> the phone (skips what is already there)
packaging/android/push_data.sh --check             # compare only
packaging/android/push_data.sh --hd                # also the HD pack (~1.2 GB; opt-in, see below)
```

* SDL's model (SDL's `docs/README-android.md`): the APK holds SDL's Java classes (compiled from the SDL source of the lock's `sdl3-src`,
  `SDL/android-project/.../org/libsdl/app`: SDL checks that its Java and C halves are one version), `libSDL3.so` and the game's
  `libopen_unleashed_android.so`. SDL's activity loads both and runs the game's `SDL_main` on its own thread.
* `libSDL3.so`: on Android `nfs-window` / `nfs-input` take `sdl3-sys` with `build-from-source` (shared) instead of the workspace's static
  build (SDL's `JNI_OnLoad`, which registers the activity's native methods, must be exported from a library of its own: a Rust cdylib
  exports only its Rust symbols). sdl3-sys builds it with CMake, the NDK's toolchain file and Ninja (`CMAKE_TOOLCHAIN_FILE_aarch64_linux_android`,
  `CMAKE_GENERATOR_aarch64_linux_android`, set by `build.sh`) and puts it in `target/aarch64-linux-android/release/`.
* The game's library is the crate root `crates/open-unleashed/src/main.rs` built as a cdylib: the example `open_unleashed_android`
  (feature `android`, `required-features`, so no desktop build ever compiles it; its path is the link `src/android_lib.rs`, one file in two
  targets being a warning of every cargo command). `src/android.rs` is the entry (`SDL_main`: folders, switches, log, then the game on a
  thread with a 64 MB stack); everything Android-only is `#[cfg(target_os = "android")]` / PLATFORM GLUE.
* `java/.../UnleashedActivity.java` (an `SDLActivity`): the intent's extras -> the environment, the library list. Everything else (the
  window, immersive full screen, the screen kept on, input, the lifecycle) is SDL's. `javac` (then `strip_method_params.py`: javac 21+ writes
  nameless `MethodParameters` entries for anonymous classes, which the d8 of build-tools 34 fails on) + `d8`, `aapt2 link`, `zipalign`,
  `apksigner` with `build/android/debug.keystore` (git-ignored; **keep it**: another key means uninstalling, which deletes the pushed data
  and the saves).
* wgpu-hal: the workspace's vendored copy (`third_party/wgpu-hal`, 30.0.2, its own changes Direct3D 12 only) gets `wgpu-hal-framebuffers.patch`
  (Vulkan framebuffers kept across command encoder resets) in a copy under `build/android/wgpu-hal-vendored` given
  through `--config patch.crates-io...` for this build only; desktop builds and `Cargo.lock` keep the vendored crate as it is
  (`--no-hal-patch` to compare; here it measured no difference: the frame is GPU-bound in the main pass, see below).

Package `com.fussraider.openunleashed`, label from `packaging/brand.sh`.

## Where things are on the phone

| What | Where |
|---|---|
| game data (`NFS5_GAME_PATH`) | `/sdcard/Android/data/com.fussraider.openunleashed/files/game` (GameData, FEData, `fe.txt`, `nfs5.ini`, `nfs5.exe` for the movie decoder's tables) |
| the port's `enhanced/` (`NFS5_REMASTER_DIR`) | in the APK's assets, unpacked into the internal files dir's `enhanced/` once per installed APK (`UnleashedActivity.unpackEnhanced`) |
| HD pack (`NFS_HD_TEX_DIR`) | `.../files/hd_textures` (a missing folder = no pack) |
| log | `.../files/open-unleashed.log` (+ `.prev.log`), logcat tag `OpenUnleashed` (`adb logcat -s OpenUnleashed OpenUnleashedJ SDL`) |
| switches | `.../files/openunleashed.env` (`KEY=value` lines), or the intent extras (they win; debug builds only) |
| stills, recordings | relative `--screenshot` / `--record` paths land in `.../files/`; photo mode in `.../files/photos` |
| saves | app-private: `/data/user/0/com.fussraider.openunleashed/files/.local/share/PorscheUnleashed` (`HOME` = the internal files dir); `adb shell run-as com.fussraider.openunleashed ls files/.local/share/PorscheUnleashed` |
| compiled pipelines | the game's shader cache (`nfs_renderer::shader_cache`, master's): `files/.local/share/PorscheUnleashed/shader-cache/vulkan/` in the app-private dir (the winit build's `files/pipeline_cache` is removed at start) |

**The pipeline cache matters:** the Adreno driver compiles the game's pipelines from SPIR-V in about two minutes of all eight cores
(a black screen at the first start); later starts load them from the cache and reach the race in ~5 s. A new APK whose shaders changed
compiles the changed ones again once. The cache is written when the pipeline builder runs out of sets, when the app goes to the
background and when the renderer closes.

## Scripted runs and measuring

```sh
packaging/android/run.sh [--enh SET] [--env "K=V .."] [--for SECS] [--skip-intro] [--sound] -- <the game's arguments>
packaging/android/bench.sh [--secs N] [--menu] phone all off     # one row per set: fps, frame ms (mean, p95), CPU ms, GPU ms
```

* `run.sh` stops the app, starts it with the arguments as the command line (`--es args`), `NFS_ENH` (`--es enh`) and more variables
  (`--es env "K=V K=V"`), muted unless `--sound`, waits for the end (or `--for` seconds), then fetches the log and any `.png` / `.csv` /
  `.rpl` the run wrote into `build/android/runs/<time>/`. By hand: `adb shell am start -n com.fussraider.openunleashed/.UnleashedActivity
  --es args 'alps 993 --opponents 3' --es enh off --es env 'NFS_MUTE=1'`.
* A windowed race that drives itself: `--env NFS_AUTOPILOT=1 -- alps 993 --follow --opponents 3` (what `bench.sh` runs). `--autotest`
  runs the race without frames (a recording, not a frame-time measurement); `--screenshot out.png` renders one still (1280 x 800).
* The `perf:` line (`NFS_PERF_LOG=<s>`, every 5 s by default in a debug build, `crates/open-unleashed/src/perf_log.rs`): `scene` (intro / menu /
  race), the surface size, fps, frame interval mean / p50 / p95 / max, the CPU time of the redraw (the present's wait included), and with
  `NFS_PERF_GPU=1` the GPU total of the timed passes (timestamp queries, no CPU wait). `NFS_GPU_PROFILE=1` logs the per-pass GPU breakdown
  every 120 frames (blocking: read the pass times, not the fps).
* Sets: `phone` = what a first start on the phone picks (no `NFS_ENH`: the light set, `Enhancements::lite`, + E3 render scale 50 %),
  `all` = the full desktop default set, `off` = the original's frame. `NFS_GPU_CLASS=strong` would give the full set as the phone's first
  choice. The choice made in the options panel is stored in the save and wins over the default afterwards.
* Other switches tried: `NFS_SHADER_CHECKS=0` (naga's bounds checks and loop counters off, `gfx::wgsl_module`): no gain here
  (140 vs 125 ms with `off`).

### Measured (2026-11-12, realme 8 Pro, 2290 x 1080, alps, car 993, 3 opponents, self-driving, 60 s, muted)

| set | race fps | race frame ms (p95) | race GPU ms | menu fps | menu frame ms (p95) | menu GPU ms |
|---|---|---|---|---|---|---|
| phone (light + 50 % scale) | 14.4 | 70.0 (92.5) | 63.7 | 25.5 | 39.3 (50.3) | 33.3 |
| all (desktop defaults) | 2.2 | 457 (498) | 433 | 3.5 | 286 (301) | 280 |
| off (the original) | 8.1 | 123.7 (130.2) | 123.5 | 16.5 | 60.8 (62.4) | 60.6 |

Other points: light set at 100 % ~190 ms GPU (5 fps); light + 50 % without MSAA: the same 67 ms (MSAA is free on this tiler);
`off` + 50 % scale 53 ms (18 fps). The frame is **GPU-bound**, and in the **main pass**: GPU profile of the phone set
(mean of 120 frames): main pass 52.0 ms, its mirror pass 7.0, env-cube faces 6.3 (x2), E16 probe 1.0, sprites 1.2, tone map 1.1,
eye adaptation 0.2 (total 68.7). With `off` at 100 %: main pass 128 ms of 136. The main pass scales with the pixel count and does not move with
the wgpu-hal framebuffer patch nor without naga's checks: the world's fragment shader (`shader.wgsl`, one uber-shader with every
enhancement's branches and loops, 24-tap shadow loops among them) is the suspect for the optimisation pass (register pressure / occupancy on
the Adreno: specialised pipelines, override constants).

## Android TV (a 32-bit system)

Measured 2026-12-18 on a Xiaomi TV box (MiTV-AFMU0: Android TV 14, 32-bit, Mali-G310, 1920 x 1080 at 60 Hz; alps, 993, 3 opponents,
self-driving, 60 s): the original's look 15.0 fps (frame 67 ms, GPU 66), with E3's 75 % 23.6 fps, with E3's 50 % 41.5 fps (24 ms);
the light set at 100 % 4 fps, then the Mali driver lost the device (the next start ran in safe mode). Hence LOW-END
(`app/fe_choices.rs` `low_end`): on Android with a weak GPU the race frame is half the display's height and a fresh profile's
Graphics tiers are lowered until the player picks.

Checked 2026-12-11 on a Xiaomi MiTV-MZTU0 (Android TV 14, MediaTek MT9676, 4 cores, Mali-G52, Vulkan 1.3, 1.8 GB RAM, 1920 x 1080
surface on a 4K panel). Its system is 32-bit only (`ro.product.cpu.abilist` = `armeabi-v7a,armeabi`), so the APK needs the 32-bit
libraries: `build.sh --abi=armeabi-v7a` (or `--abi=arm64-v8a,armeabi-v7a` for one APK for both); the manifest's leanback category and
banner put it on the TV's home screen. adb over the network: `ANDROID_SERIAL=<ip>:5555` for every script.

* **Data:** the app cannot read what adb writes into its external folder there (the files keep the shell's owner; adb's own push also
  fails to make folders, `secure_mkdirs`), so `push_data.sh --internal` streams the data as one tar through `run-as` into the app's
  internal `files/game`, which the game takes when the external folder has no `GameData` (`android.rs`).
* **Determinism:** `alps` / `coastal` / `monaco1 993 --autotest 8 --opponents 3 --record` byte-identical to `race_golden` on the TV.
* **Memory:** a race with 3 opponents, PSS 159 MB (RSS 232 MB), the TV ~400 MB available during it.
* **Pads:** the TV lists its remote, IR receiver and virtual remote / search devices as pads ahead of a real one (the race's bindings
  name a device by its place in the list): on Android a device with fewer than two axes and no hat goes behind the others
  (`nfs-input` `Devices::open`); an Xbox One S pad over Bluetooth then drives the race, the remote still moves through the menus. A
  pad's A / B / Start / View skips a start-up movie (D10). Played by hand 2026-12-11: race ~29 fps on average, worst 5 s 11.7.
* FSR 3.1 (`E7,E38=2,E37=4`) is unusable there: 0.7 fps (the passes cost over a second a frame); the full-LTO build is no faster
  than `--fast` (the dips at the same places are CPU-bound: the GPU's time drops there).
* **Frames** (alps, 3 opponents, self-driving, `--fast` build): the original's look at 100 % ~9 fps (frame ~110 ms); `E3=2` (75 %)
  ~14-17 fps; `E3=1` (50 %) ~25 fps, dips to 14-19.

## Input

SDL's, as on the desktops and the iPhone (`nfs-window`, `nfs-input`): the fingers are SDL's direct-touch finger events
(`WindowEvent::Touch`, no mouse made of them: `EventLoopOptions::own_touch`), fed to `app/touch.rs` (pad in a race, the finger as the
mouse elsewhere). The on-screen keyboard is SDL's text input, switched by the touch layer for a focused text box / dialog / replay name
(`Window::set_text_input`); what it types is SDL's text, its Return and Backspace keys (SDL's `SDLInputConnection` also makes up a key
press for every ASCII character it commits: those, on the virtual keyboard id 0, are dropped as on iOS). The system **back** (the key,
the edge gesture; `SDL_ANDROID_TRAP_BACK_BUTTON`, `enableOnBackInvokedCallback="false"`) is the Escape key: the front end's way back, a
dialog's cancel, the pause in a race. A pad is SDL's joystick / gamepad (SDL's `SDLControllerManager`), as on the desktop: the
bindings, the front end's pad keys (D10 / D54) with SDL's events, rumble through SDL (`VIBRATE`); a connected standard pad hides the
on-screen pad. Before 2026-11-29 the activity was a `NativeActivity` forwarding all of this over JNI (`android_pad`, `sdl_stub`): gone.

The lifecycle: SDL blocks the game's thread in its event pump while the activity is paused. The pause and the resume reach the game
from an event watch as SDL queues them (`nfs-window`), so `suspended` runs before the thread stops: the device sound is paused, the
pipeline cache written, and a race's pause pressed on the first frame back. The window's native surface goes with the pause: a frame
that finds it lost while SDL's window has no `ANativeWindow` waits for the resume, which makes a new surface of the new one
(`Renderer::recreate_surface`; configuring the old one again was a validation error that turned the enhancements off for the run).

Checked on the phone (2026-11-29, SDL build): the front end (taps, a player name typed and committed with the soft keyboard), back =
the pause in a race, home and back again in the front end and in a race (twice; the race pauses, no GPU error), sound on (the
device stream starts; the phone's media volume was 0), a scripted `alps 993 --autotest 8 --opponents 3 --record` byte-identical to
`race_golden/alps_1.csv`. Not checked: a real pad (none connected), rumble, the soft keyboard typed by hand (adb's key injection only).

## Adreno glue

* The front end's depth-masked draws (`fe_depth`: a list box's rows and its selection bar, `GREATEREQUAL` after a `LESSEQUAL`
  stencil) lost pieces on the Adreno 618 (the bar under its own text and in slivers, flickering): the driver's early depth test culled
  them. On Android the two sprite depth pipelines take `sprite.wgsl` `fs_alpha_test_depth`, which writes the same depth from the shader
  and so turns the early test off for those draws (2026-11-20). Desktop pipelines are unchanged.
* `--screenshot` renders a 1280 x 800 still while the front end is laid out for the window (2400 x 1080): pass
  `--env NFS_SHOT_SIZE=2400x1080` for a still that matches the screen.

## Known gaps

* Slow: see the table. The phone set was ~14 fps in a race; the optimisation pass is what this build is for. On the SDL build
  (2026-11-29, master's renderer of that day, 2400 x 1080, a start with no stored choice = master's original-look view, ENH-OPTIN):
  front end 45-49 fps, alps race with 3 opponents 26-28 fps (frame 36-39 ms), self-driving, muted.
* Start-up movies in a muted run wait for the sound and stay black (`--skip-intro` taps through them); with sound they play.
* A pad's rumble goes through SDL now (untested: no pad at hand); the phone's own vibrator is not used.
* The HD pack is BC7: the Adreno has no BC, so every texture would be decoded on the CPU at load (slow, memory hungry); `--hd` is opt-in and
  was not tried on the phone.
* The first start after an install that changed shaders shows black for ~2 min while the driver compiles (the pipeline cache then).
