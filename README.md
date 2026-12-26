<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="packaging/brand/mark-dark.svg">
    <img src="packaging/brand/mark-light.svg" alt="OpenUnleashed" width="180">
  </picture>
</p>

<h1 align="center">OpenUnleashed</h1>

<p align="center"><b>English</b> | <a href="README.ru.md">Русский</a></p>

An unofficial, open-source reimplementation of the engine of **Need for Speed: Porsche Unleashed** (PC, 2000).
It runs natively on macOS (Apple Silicon and Intel), Windows, Linux, Android and iPhone / iPad — no Wine, no emulation, no original
executable — and plays like the original: physics, opponents and traffic, the Evolution career, Factory Driver,
the original menus, and network races, including races against the original game.

An independent implementation written from scratch in Rust (SDL3 + wgpu) that reproduces the original's behaviour.

> **You need your own copy of the game.** No file of the original game is in this repository or in its releases.
> The project is not affiliated with Electronic Arts, Eden Games or Porsche AG; "Need for Speed" and "Porsche" are
> trademarks of their owners and are named here only to say which game this engine runs.

## Documentation

| | English | Русский |
|---|---|---|
| Installation and first start | [docs/en/install.md](docs/en/install.md) | [docs/ru/install.md](docs/ru/install.md) |
| Where the game data goes | [docs/en/game-data.md](docs/en/game-data.md) | [docs/ru/game-data.md](docs/ru/game-data.md) |
| Controls | [docs/en/controls.md](docs/en/controls.md) | [docs/ru/controls.md](docs/ru/controls.md) |
| Building from source, options | [docs/en/building.md](docs/en/building.md) | [docs/ru/building.md](docs/ru/building.md) |
| Enhancements | [docs/en/enhanced.md](docs/en/enhanced.md) | [docs/ru/enhanced.md](docs/ru/enhanced.md) |

## Enhancements

On top of the faithful engine the game has render enhancements (off on the first start; the **0** key turns them on): better lighting, shadows, reflections,
anti-aliasing, upscaling (AMD FidelityFX FSR 3), HD textures made from your own copy and more. Each has its own switch in
the in-game enhancements screen, and the **0** key shows the original's graphics at once. Gameplay, physics and the network
protocol are unchanged. Details: [docs/en/enhanced.md](docs/en/enhanced.md).

## Quick start

1. Download the archive for your system from the releases.
2. Copy the `GameData` and `FEData` folders of your installed game into the `game` folder of the archive.
3. Start `OpenUnleashed` (on macOS, `OpenUnleashed.app`).

**Phone, tablet or TV box:** install the `.apk` (Android) or the `.ipa` (iPhone / iPad, with your own Apple ID), start the app and
install the data of your copy on its setup screen: from a ZIP, an ISO image or a folder on the device, or over the network from a
computer. Step by step: [phones, tablets and TV boxes](docs/en/install.md#phones-tablets-and-tv-boxes); the on-screen buttons:
[touch screen](docs/en/controls.md#touch-screen).

Details and troubleshooting: [installation](docs/en/install.md).

## Licence

GNU General Public License v3.0 or later ([LICENSE](LICENSE)). Third-party components keep their own licences;
the release archives list them in `THIRD-PARTY-LICENSES.txt`.

## Contributing

Bug reports and pull requests: [CONTRIBUTING.md](CONTRIBUTING.md).

## Acknowledgements

The community patch 1.0.6 by Verok, whose run-time fixes to the original executable this engine reproduces where
they change the game's behaviour.

Enhancements: AMD FidelityFX Super Resolution 3 through [wgpu-ffx](https://github.com/cwfitzgerald/wgpu-ffx)
(MIT, vendored in `third_party/`); the DirectX Shader Compiler (Windows builds, its licences in `licenses/dxc`);
the [Roboto](https://github.com/googlefonts/roboto-classic) font of the «new font and alignment» enhancement (SIL OFL 1.1, in `enhanced/fonts`);
[Archivo](https://github.com/Omnibus-Type/Archivo), [Montserrat](https://github.com/JulietaUla/Montserrat) and [IBM Plex Mono](https://github.com/IBM/plex) (SIL OFL 1.1; Latin + Cyrillic subsets are embedded for the first-start setup screen);
upscaling models used by `tools/hd-textures`: 4x-PBRify (CC0) and 4xTextures_GTAV_rgt-s by **Philip Hofmann** (CC-BY-4.0).

*OpenUnleashed is a working name.*
