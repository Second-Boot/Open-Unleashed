# Game data

**English** | [Русский](../ru/game-data.md)

The engine contains no file of the original game. It reads the data of **your own copy** of Need for Speed: Porsche
Unleashed and never writes to it.

## What is needed

From the installed game — the folder that holds `nfs5.exe`:

| File / folder | Needed | What for |
|---|---|---|
| `GameData/` | yes | tracks, cars, physics, sounds |
| `FEData/` | yes | menus, fonts, texts, movies |
| `version.txt` | for network games | the game's version (`3.5`), which the network session announces and a host checks; without it the engine announces `0.0` and no other player can join |
| `fe.txt` | no | the original's settings file; without it the defaults are used |

## Where the engine looks

In this order; the first folder that contains both `GameData` and `FEData` is used:

1. the folder in the environment variable `NFS5_GAME_PATH`;
2. `game/` beside the executable (the release archives come with an empty one);
3. macOS: `game/` beside `OpenUnleashed.app`, then inside the app bundle (`Contents/Resources/game`);
4. `game/` in the [saves folder](install.md#saves-settings-and-the-log): the setup screen puts the data there on macOS, and
   elsewhere when the folder beside the executable cannot be written to;
5. `~/Games/NFS-Porsche-Unleashed/game_info/data`, then `~/Games/NFS-Porsche-Unleashed`.

If none of them has the data, the game opens its [setup screen](install.md#the-setup-screen), which installs it from a ZIP, an ISO image,
a folder or over the network. On Android and iPhone / iPad that is the way to install it: the data goes into the app's own storage.

A common mistake is one folder too many: `game/data/GameData` instead of `game/GameData`.
