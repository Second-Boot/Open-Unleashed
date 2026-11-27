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
| Camera | motion blur, depth of field in replays, lens dirt, camera shake, a steady chase camera on slopes |
| Textures | HD textures (see below) |
| Display | HDR output on HDR screens (macOS EDR); sharp menus: the menu letters drawn at the window's own pixels from the original fonts and the menu pictures enlarged with a sharper filter (the art itself stays the original 640x480 art) |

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
game looks for it at start-up. Without the pack the **enhanced textures** row is grey and cannot be changed; with it the row
turns the pack on and off.

## Requirements

The enhancements need a reasonably modern GPU with Metal (macOS), DirectX 12 or Vulkan. On integrated graphics start
with the **auto** button or the **light** preset. Everything off runs like the original version.
