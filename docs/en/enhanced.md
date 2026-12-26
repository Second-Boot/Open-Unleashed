# Enhancements

**English** | [Русский](../ru/enhanced.md)

The game is the faithful engine with improvements to the picture. They are off on the first start (the original's graphics): the **0** key or the panel's **graphics** row turns them on, and the choice is remembered. Each improvement has its own switch;
The **0** key shows the original's graphics at once, and with all of them off the game is the original, frame for frame.
Gameplay, physics, the AI and the network protocol are never changed, so the switches do not stop anyone racing each
other.

## Turning things on and off

- **In the game:** Options → Graphics → **Enhancements** — one row per improvement, with a short explanation, and three
  presets: **default**, **light** (for weaker GPUs) and **like the original**. The **auto** button picks a set for this
  computer right away: the game loads a reference scene (Schwarzwald, a 911 GT2 on the grid) behind a loading screen that
  says "Choosing graphics settings...", measures what it can draw there at the display's rate (60 fps at most), turns that
  set on, saves it and comes back to the menu, in a few seconds. Not available in a network game. On the very first run
  the same measurement happens by itself while the first race loads, and the set waits for the **0** key.
- The **0** key switches everything between your settings and the original, live — handy for comparing. The panel's
  first row, **graphics** (enhanced / as in the original), shows which one is on and switches it too. The choice is
  remembered for the next start, and your settings are kept for the way back.
- On a phone or a tablet there is no **0** key: use the panel's **graphics** row.
- From the command line: `NFS_ENH=off` starts as the original, `NFS_ENH=all` with everything on.

The settings are kept in `enhancements.json` in the saves folder.

## What is there

| Group | Improvements |
|---|---|
| Image quality | MSAA and SMAA anti-aliasing, anisotropic filtering, render scale, upscaling (AMD FSR 3.1, MetalFX on macOS), field of view, draw distance, frame output and frame-rate limit |
| Light | HDR and tone mapping, glow, a bright sun, eye adaptation, global illumination, corner shading (AO), light from the surroundings on the cars |
| Shadows | sun shadows (also the cars' own on dimly lit roads; they fade in snowfall and rain), moonlight on the Monaco night tracks, contact shadows under the cars, headlights and street lamps that light the road, the cars' shadows from the street and tunnel lamps, headlights in tunnels |
| Atmosphere | fog and sky, haze and headlight beams, light shafts, the lighthouse beam, water, wet road and rain, raindrops on the windscreen |
| Cars | clear coat on the body with reflections of the nearby surroundings, lamps and cars, rounded wheels and details, the track-selection picture wall without seams between its strips |
| Camera | motion blur in three styles, listed from the lightest on the frame: radial (the picture smeared toward the direction of travel), by mask (the scenery streaked by the camera's movement, your car cut out) and per-pixel motion (every pixel streaked by its own movement, so your car and the cars driving alongside stay sharp); both streak styles have one strength (the former «medium»), depth of field in replays, lens dirt, camera shake, a steady chase camera on slopes, turning the camera round the car with the gamepad's right stick in the views behind the car (off until switched on; it glides back behind the car when the stick is let go) |
| Textures | HD textures (see below) |
| Gamepad | road rumble in the triggers of an Xbox One / Series pad (off until switched on; a rumble output only) |
| Display | HDR output on HDR screens (macOS EDR); race display size: the gauges, map, mirror, messages and pause menu enlarged from 100 % to 300 % in steps of 25 % for 1440p and 4K screens, whatever the render resolution (100 % until changed; on a small window the size stops where the display would no longer fit); new font and alignment: all the text of the menus, the garage and the race display drawn with the open font Roboto at the window's own pixels, in the original's places and sizes, each label sitting evenly in its box; at «+ sharp pictures» the menu pictures are also enlarged with a sharper filter (the art itself stays the original 640x480 art) |

## Photo mode extras

Photo mode itself is part of the game (see [Controls](controls.md#photo-mode)). With **HDR and tone mapping** on, the
game adds a depth of field to it, and its pictures go through the same post effects as the screen (glow,
tone mapping and the rest), rendered at the picture's own size.

| Keyboard | Pad | Action |
|---|---|---|
| F | X | depth of field on / off |
| `1` / `2` | d-pad left / right | focus distance |
| `3` / `4` | | aperture |
| `5` | | focus on the car |

## HD textures

The HD texture pack is made from the original game's textures, so it is **not distributed**. You can build it from your
own copy with the pipeline in `tools/hd-textures` (see its README; it runs on your machine with freely licensed upscaling
models) and put the result beside the game as `hd_textures/x4/`: next to the executable or the `.app`, or in `game/`. The
game looks for it at start-up. Without the pack, or with a folder none of whose files is named by a texture of the game,
the **enhanced textures** row is grey and cannot be changed (its hint says which of the two); with it the row turns the
pack on and off.

The game finds each texture by a fixed file name, so images upscaled from textures extracted some other way are only used
when they follow it:

* one file per texture, `.ktx2` (BC7, what `hd-pack bc7` writes) or `.png`, at `hd_textures/x4/<class>/<scope>/<entry>`
  (letter case does not matter: `Track/Alps/AL01.PNG` is found as well):
  * `track/<track>/<entry>`: a texture of `GameData/Track/<track>.fsh` by its entry name, e.g. `track/alps/al01.png`;
  * `sky/<track>/<entry>`: the horizon and cloud layers of `GameData/Track/Sky/<track>.fsh`;
  * `car/<model>/f<N>/<entry>`, `car/<model>/damage_<d|l>/<NNN>_<entry>`, `carglobal/<file>/<entry>`: the cars;
* each image exactly **4 times** the original's width and height; any other size is skipped and the original used.

The simplest way to get the names right is to let the game write the originals under them:

1. double-click `export_textures.bat` (Windows), `export_textures.command` (macOS; right-click -> Open the first time) or run
   `./export_textures.sh` (Linux) beside the game, or start the game with `--export-textures <dir>` yourself. It opens no window: it
   writes every texture of your copy as a PNG (alpha included) into `exported_textures/track`, `sky`, `car` and `carglobal` beside
   the game (or `<dir>`), with a `manifest.tsv`, and says how many when it is done;
2. upscale them x4 with any tool, keeping the folders, the file names and the alpha channel. In chaiNNer: Load Images on
   `<dir>` with Recursive, its Subdirectory Path connected to Save Image's Subdirectory Path, Separate Alpha ticked in
   Upscale Image, PNG output;
3. put the result in `hd_textures/x4/` beside the game. Folders you do not want (all the cars, say) can be left out.

Or the repository's own chain, which also picks the model per texture and packs the result:

1. `asset-extractor hd-export <dir> --all` writes every texture as a PNG under its name, with a `manifest.tsv`;
2. `tools/hd-textures/upscale.py <dir> <x4 dir> --manifest <dir>/manifest.tsv` upscales them x4 and keeps the names;
3. `hd-pack bc7 <x4 dir> hd_textures/x4 --manifest <dir>/manifest.tsv` packs them into KTX2 (smaller and faster to load;
   the PNGs work too).

`open-unleashed.log` tells what was found: at start-up `HD texture pack ... images=<n> keyed=<k>` (a warning names a file
that is outside these folders), and at each track `HD textures uploaded ... twins=<n> total=<m> unmatched=<u>`: `twins` is the
number of textures the pack replaced, `unmatched` the files in the track's folder that no texture of it is named by.

## Requirements

The enhancements need a reasonably modern GPU with Metal (macOS), DirectX 12 or Vulkan. On integrated graphics start
with the **auto** button or the **light** preset. Everything off runs like the original version.
