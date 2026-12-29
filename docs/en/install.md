# Installation and first start

**English** | [Русский](../ru/install.md)

## What you need

- Your own copy of **Need for Speed: Porsche Unleashed** (PC, 2000), installed or copied from the disc.
  The engine uses its data; nothing of the original game is included.
- One of:
  - **macOS** 13 or newer, Apple Silicon or Intel (one universal app);
  - **Windows** 10 or newer, 64-bit, a GPU driver with DirectX 12 or Vulkan;
  - **Linux** x86_64 or aarch64 (ARM) with glibc 2.36 or newer (Debian 12, Ubuntu 23.04 and later), a Vulkan driver (or, without
    one, OpenGL 3.3), X11 or Wayland;
  - **Android** 8 or newer with Vulkan: a phone, a tablet or a TV box (64-bit and 32-bit ARM, one APK);
  - **iPhone / iPad** with iOS 15 or newer (installed with your own Apple ID, see below).

## Steps

1. Download the archive for your system from the releases and unpack it.
2. Copy the folders **`GameData`** and **`FEData`** from the installed game (the folder that holds `nfs5.exe`) into
   the **`game`** folder of the unpacked archive. For network games also copy `version.txt` (the game's version,
   `3.5`: every player of a race must have the same). Optionally also copy `fe.txt`. Other places the engine looks: [game data](game-data.md).
3. Start the game:
   - **macOS:** `OpenUnleashed.app`. The app is not notarised: the first time, right-click it → **Open**, or run
     `xattr -dr com.apple.quarantine OpenUnleashed.app` in Terminal.
   - **Windows:** `OpenUnleashed.exe`.
   - **Linux:** `./run.sh` (or `./OpenUnleashed` from the archive's folder).

On Linux the runtime needs (Debian / Ubuntu package names) `libasound2` or `libasound2t64` (sound), `libudev1`
(gamepads), `libvulkan1` and a Vulkan driver (`mesa-vulkan-drivers` or your vendor's); without Vulkan the game
falls back to OpenGL 3.3 through EGL (`libegl1` and `libgl1-mesa-dri` or your vendor's driver).

### The setup screen

Instead of step 2 you can start the game with an empty `game` folder: when it finds no data it opens its **setup screen**. Choose a
ZIP, an ISO image or the game's folder (or drop one on the window), or receive the data from another computer
[over the network](#over-the-network). On Linux the file dialog comes from the desktop (xdg-desktop-portal, or zenity); without either,
drop the folder on the window. The data is copied into the folder the screen names: `game` beside the program on Windows and Linux, `game`
in the [saves folder](#saves-settings-and-the-log) on macOS.

## Phones, tablets and TV boxes

The data is the same `GameData` and `FEData` from your PC copy; the device installs it once into the app's own storage,
and an update of the app keeps it. On the first start the app shows its setup screen:

- **From a file on the device:** press «Choose file (ZIP or ISO)» or «Choose game folder» and pick a ZIP of the game folder, the game's
  ISO image or an unpacked game folder (copied there by cable, from a cloud drive, a USB stick...). TV boxes usually have no file
  picker: use the network.
- **[Over the network](#over-the-network)** from a computer.

The data takes about half a gigabyte.

### Over the network

1. On the computer, unpack the OpenUnleashed archive for its system (0.4.0 or newer) and put the game data into its `game` folder, as in
   the steps above.
2. On the device, press «Receive over the network». It shows a 4-digit code and its address.
3. On the computer, run `send_to_device` from the archive (`.command` on macOS, `.bat` on Windows, `.sh` on Linux), pick the device in
   the list and type the code.

Both have to be on the same network: Wi-Fi, a cable or a VPN all work. If the device is not in the list (usual over a VPN), type the address
it shows. An interrupted transfer continues where it stopped: send again. The receiver can also be another computer with the setup
screen open. The transfer uses TCP port 9460 on the receiving device.

### Android

1. Download `OpenUnleashed-android-*.apk` on the device (or copy it there) and open it. Android asks once to allow
   installing apps from that source (the browser or the file manager).
2. Start **OpenUnleashed** and install the data as above.

To update, open the new APK over the installed app: the data and the saves stay. Uninstalling the app deletes both.

On a weak GPU (most phones and TV boxes) the race is drawn at half the screen's height with lower graphics settings, so that it stays
playable. Options → graphics changes both: the «screen size» row and the detail rows.

**TV boxes:** the remote works the setup screen and the menus; to drive you need a gamepad (Bluetooth or USB).

### iPhone and iPad

The `.ipa` is not signed: Apple lets an app outside the App Store be installed only signed with the user's own Apple ID.
A free Apple ID works; such an install has to be refreshed every 7 days (the tools below do it), a paid developer account
lasts a year.

- **AltStore** ([altstore.io](https://altstore.io)): install AltServer on a Mac or a Windows PC, connect the iPhone by
  cable, choose «Install AltStore» in AltServer's menu and sign in with your Apple ID. On the iPhone: Settings → General →
  VPN & Device Management → trust your Apple ID; on iOS 16 and newer also turn on Settings → Privacy & Security →
  Developer Mode. Copy `OpenUnleashed-ios-*.ipa` to the iPhone (AirDrop, Files), open AltStore → My Apps → **+** and pick it.
- **Sideloadly** ([sideloadly.io](https://sideloadly.io)), on a Mac or a Windows PC: connect the iPhone, drop the `.ipa`
  on its window, type your Apple ID, Start; then trust it on the iPhone as above.

Then start **OpenUnleashed** and install the data as above (iOS asks once to allow the local network: allow it for the
network transfer and for network races).

To update, install the new `.ipa` the same way with the same Apple ID, without deleting the app: the data and the saves stay.

### Playing

The touch screen is a pad in a race and the mouse in the menus; a gamepad works too. The buttons are described in
[controls](controls.md#touch-screen). The graphics start as the original's; Options → graphics → enhancements turns the
[enhancements](enhanced.md) on, but most phones and TV boxes are too weak for them.

## Network games

Network races use **UDP port 9442**.

- **macOS** asks to allow **Local Network** on the first start — press Allow (later: System Settings → Privacy &
  Security → Local Network).
- **Windows** may show a firewall prompt — allow private networks for LAN / internet play.
- **Linux:** open UDP 9442 in your firewall if you host.

### Internet games

There is no public lobby server yet, so the **internet** button is hidden until an address is set (1 or 2 below).

**multiplayer → internet** (the sign-on screen) connects to an online lobby over the same UDP protocol: type an account and a
password, press **sign on**, choose a server, then create or join a game there. The lobby's address is set in this order:

1. the environment variable `NFS_LOBBY_ADDRESS=host[:port]`;
2. a line `address=host[:port]` in the text file `lobby.txt` in the saves folder (see below);
3. the address built into the game (the port defaults to 9442).

**register** opens the registration page in your browser. The server list shows only servers that answer a ping; on a system
that does not allow an unprivileged ping, every listed server shows the time of your own connection instead.

## Saves, settings and the log

| System | Folder |
|---|---|
| macOS | `~/Library/Application Support/PorscheUnleashed` |
| Windows | `%APPDATA%\PorscheUnleashed` |
| Linux | `$XDG_DATA_HOME/PorscheUnleashed`, else `~/.local/share/PorscheUnleashed` |
| Android | the app's private storage (saves); the log is in `Android/data/com.fussraider.openunleashed/files` |
| iPhone / iPad | the app's own storage; the log and the photo-mode stills are in the Files app: On My iPhone → OpenUnleashed → PorscheUnleashed |

Career saves are written as the original writes them (`SaveData/…sav`). `open-unleashed.log` in the same folder records
each start — attach it when you report a problem. `enhancements.json` there holds the choices of Options > graphics > enhancements (delete it to get the defaults back; in a safe-mode start those choices are ignored once). `NFS5_SAVE_DIR=<folder>` points the saves elsewhere.

## If something goes wrong

- **"original game data not found"** — the `game` folder does not hold `GameData` and `FEData`, or they are one level
  deeper. See [game data](game-data.md).
- **The game does not start / crashes at start-up** — look at `open-unleashed.log` (above) and report it with your system
  and GPU. A start that follows a crashed one runs once in a safe mode (a plain GPU device, on Windows Direct3D 12) and
  the log says so; if the next start is normal again, nothing is needed. On Windows an Intel integrated GPU uses
  Direct3D 12 by default, and the archive carries `dxcompiler.dll` and `dxil.dll` (the DirectX Shader Compiler) beside
  the exe; `WGPU_BACKEND=vulkan` (or `dx12` / `gl`) picks the graphics API by hand.
