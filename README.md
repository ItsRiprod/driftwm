> **This is driftly**, a fork of driftwm with a whiteboard, frames and a ready desktop. Install, keys and everything driftly adds are in [driftly/README.md](driftly/README.md). The rest of this page is upstream driftwm's.

<h1 align="center"><img alt="driftwm" src="website/logo.svg" width="500"></h1>
<p align="center">A trackpad-first infinite canvas Wayland compositor.</p>
<p align="center">
    <a href="https://github.com/malbiruk/driftwm/blob/main/LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue"></a>
    <a href="https://github.com/malbiruk/driftwm/releases"><img alt="GitHub Release" src="https://img.shields.io/github/v/release/malbiruk/driftwm?logo=github"></a>
    <a href="https://repology.org/project/driftwm/versions"><img alt="Packaging status" src="https://img.shields.io/repology/repositories/driftwm"></a>
</p>
<p align="center"><sub>Primary repository: <a href="https://github.com/malbiruk/driftwm">GitHub</a> · Mirrors: <a href="https://radicle.network/nodes/oak.radicle.garden/rad%3Az3thbkTvNKX7KHVperByrPk3tcKBz">Radicle</a>, <a href="https://codeberg.org/malbiruk/driftwm">Codeberg</a></sub></p>

https://github.com/user-attachments/assets/6063bcb1-1ba6-4092-b2fd-bcb3f59ad9da

Traditional window managers fit windows to the screen. Stacking ones pile them on top of each other. Tiling ones squeeze them in and spread the rest over workspaces.

`driftwm` does neither: windows lie on an endless canvas, and the screen is a camera over it. Windows keep their own size and stay where you put them. When two come close, they snap together into a group that can be moved, resized and viewed as one.

It is built around trackpad gestures, but every gesture also has a mouse or keyboard version, and touchscreens have their own. So it works the same on a laptop and at a desk.

Built on [smithay](https://github.com/Smithay/smithay), inspired by
[vxwm](https://codeberg.org/wh1tepearl/vxwm), with implementation details from
[niri](https://github.com/niri-wm/niri) and
[cosmic-comp](https://github.com/pop-os/cosmic-comp).

> [!WARNING]
> This is experimental software, primarily built with AI.

## This fork

A personal fork of [driftwm](https://github.com/malbiruk/driftwm), kept current with its `main` (last merge: 22 commits past `v0.24.0`), on the branch `riprod`. It adds:

- **More zoom**: in to 100 times, and out to a tenth of the zoom that shows every window ([docs/canvas.md](docs/canvas.md#zoom)).
- **`focus_warps_pointer`**: the pointer follows keyboard focus ([docs/config.md](docs/config.md#focus_warps_pointer)).
- **`is_dialog`** on every window in the IPC state ([docs/ipc-protocol.md](docs/ipc-protocol.md#the-state)).
- **driftly**: a whiteboard on the canvas. Marks, arrows, notes and code blocks around real windows; frames that work as numbered workspaces and tile their windows; saved sessions. The compositor draws it and the `driftly` daemon owns it ([driftly/README.md](driftly/README.md)).
- **A Lua config**: `~/.config/driftly/driftly.lua`, read by the compositor and the `driftly` daemon, with hot reload. The fork reads no TOML config.

### Install the fork

On Arch Linux, one command installs everything, from packages to the login entry:

```bash
git clone https://github.com/ItsRiprod/driftwm.git ~/driftwm && ~/driftwm/driftly/dev/setup
```

Then log out and pick "driftly" at the login screen. The stock driftwm package is not needed.

To update later:

```bash
~/driftwm/driftly/dev/update
```

`driftly/dev/update` needs no `sudo` and is safe to run as often as you like; when nothing changed it installs nothing. In order, it:

1. pulls (`git pull --ff-only`) when the checkout has no uncommitted changes; otherwise, or when the branch follows no remote branch, it skips the pull and builds the checkout as it is, and a pull that fails is reported and the build goes on,
2. builds with `cargo build --release --locked` at low priority (`CARGO_BUILD_JOBS=8` in front limits it to 8 cores),
3. runs `driftly/dev/install`, which copies `driftwm`, `driftly`, the rofi scripts, `config.reference.toml` and `driftly/extras` (helper scripts, welcome notes, look configs) into `driftly/dist/<stamp>` and points `driftly/dist/current` at it, unless `dist/current` already holds exactly those files; it also installs `~/.config/xdg-desktop-portal/driftly-portals.conf` and `~/.config/systemd/user/driftly-shutdown.target`, and writes a starter `~/.config/driftly/driftly.lua` when there is none,
4. checks `driftly.lua` with `driftwm --check-config`,
5. says so when the running session is still on an older build. A new build takes effect at the next login.

`driftly/dev/setup` is for the first install, and for moving over from the old fork session. It only does what is missing, so running it again is safe, and it asks for `sudo` only to install packages and the login entry. In order, it:

1. installs the packages that are missing (`rustup` only when there is no `cargo`),

   ```
   base-devel git python seatd libinput libdisplay-info mesa libxkbcommon xdg-desktop-portal
   xdg-desktop-portal-wlr pipewire wireplumber libnotify rofi foot rustup
   ```

2. runs `driftly/dev/update`,
3. installs `/usr/share/wayland-sessions/driftly.desktop` when it is missing or out of date,
4. moves over from the old fork session: removes its old login entry, moves `~/.local/share/driftmark-native` to `~/.local/share/driftly`, deletes the old `driftmark/` build folder, and names old config files it no longer reads.

Everything else (notifications, the bar, the lock screen, screenshots, X11 apps) is optional and has an install button in the welcome notes ([driftly/README.md](driftly/README.md#starter-config-and-extras)). Lua is built in, so no `lua` package is needed.

Other distributions: install Rust 1.88 or newer, `python3` and the build dependencies under [Other distros](docs/install.md#other-distros), then run `cargo build --release` and `driftly/dev/install`, and install the login entry:

```bash
sed "s|@SESSION@|$PWD/driftly/dev/session|" driftly/dev/driftly.desktop | sudo install -Dm644 /dev/stdin /usr/share/wayland-sessions/driftly.desktop
```

### Configure the fork

Edit `~/.config/driftly/driftly.lua`, for example:

```lua
require("driftly.whiteboard")
require("driftly.frames")

dl.bind("SUPER + Return", dl.dsp.exec("ghostty"), { description = "Terminal" })
```

`driftly.whiteboard` adds the whiteboard keys (`mod+alt+space` for whiteboard mode) and starts the `driftly` daemon at login. `driftly.frames` adds the frame keys (`mod+1` to `9`, `mod+ctrl` for frames, `mod+ctrl+space` for the menu). The session puts `driftly/dist/current` first on `PATH`, so `driftly` and `driftwm msg` in bindings and scripts run the installed build.

Saving `driftly.lua`, or any file it loads, reloads the config. A mistake keeps the previous config and shows the error with its file and line in driftwm's error bar. At login a broken config does not stop the session: driftwm starts on its defaults and shows the error. The config API is in [driftly/README.md](driftly/README.md#configuration).

Coming from the old fork session or from stock driftwm, the stock package is no longer needed once you are in driftly; `sudo pacman -R driftwm` also removes its "driftwm" login entry.

The menu (`mod+ctrl+space` for frames, `mod+slash` for hotkeys in the starter config) is the rofi script `driftly/rofi/rofi-driftly`; `driftly/dev/install` puts it next to the binaries, on the session's `PATH`.

## Install

| Distro         | How                                                                                                    |
| -------------- | ------------------------------------------------------------------------------------------------------ |
| Arch Linux     | `yay -S driftwm`                                                                                       |
| NixOS          | `programs.driftwm.enable = true;` with the [module from the flake](docs/nixos.md)                        |
| Fedora         | `dnf install driftwm` from the [Terra repository](docs/install.md#fedora)                              |
| openSUSE       | `zypper install driftwm` from the [driftwm repository](docs/install.md#opensuse)                       |
| Ubuntu         | `apt install driftwm` from the [PPA](docs/install.md#ubuntu)                                           |
| Debian         | `apt install driftwm` from the [driftwm repository](docs/install.md#debian)                            |
| Other distros  | [build from source](docs/install.md#other-distros)                                                     |

driftwm also needs a terminal and a launcher, for example `foot` and `fuzzel`.
[Install](docs/install.md) has the commands for each distro and the other programs that
the default keys use.

## Quick start

Choose **driftwm** in the session menu of the login screen. Without a login screen, run
`driftwm-session` in a text console. To have a quick look first, run `driftwm` in a
terminal: it opens in a window, without the trackpad gestures.

`Mod` is the Super key, or `Alt` in that window.

| Action                                       | Trackpad                              | Mouse                       | Keyboard                 |
| -------------------------------------------- | ------------------------------------- | --------------------------- | ------------------------ |
| Open a terminal                              |                                       |                             | `Mod+Return`             |
| Open the launcher                            |                                       |                             | `Mod+D`                  |
| Move the view                                | swipe with 3 fingers                  | drag the empty canvas       | `Mod+Ctrl+Shift` + arrow |
| Zoom                                         | pinch with 3 fingers                  | wheel over the empty canvas | `Mod+-`, `Mod+=`         |
| Go to the next window                        | swipe with 4 fingers                  | `Mod+Ctrl` + drag           | `Mod` + arrow            |
| See all windows                              | pinch in with 4 fingers               |                             | `Mod+W`                  |
| Go home (the middle of the canvas), and back | pinch out with 4 fingers              |                             | `Mod+A`                  |
| Move a window                                | tap with 3 fingers, then swipe with 3 | `Alt` + drag                | `Mod+Shift` + arrow      |
| Maximize, restore                            |                                       | `Alt` + middle click        | `Mod+M`                  |
| Close a window                               |                                       |                             | `Mod+Q`                  |
| Quit driftwm                                 |                                       |                             | `Mod+Ctrl+Shift+Q`       |

[Getting started](docs/getting-started.md) goes through this step by step. It also covers the
keyboard layout and the screen scale.

## Features

- **[Groups](docs/snapping.md#using-a-group):** snapped windows can be moved, resized and maximized together.
- **[Navigation](docs/navigation.md):** jump to the next window, to a [bookmark](docs/bookmarks.md#bookmarks), or [home](docs/bookmarks.md#home).
- **[Edge panning](docs/navigation.md#edge-panning):** drag a window to the edge of the screen and the view moves along.
- **[Backgrounds](docs/background.md):** shaders, images and gigapixel maps that move with the canvas.
- **[Window rules](docs/window-rules.md):** place, size and style an app, pin it to the canvas or to the screen.
- **[Suspend and restore](docs/suspend.md):** close an app, keep its place, and start it there again, also after a restart.
- **[Several monitors](docs/several-monitors.md):** each one is its own camera on the same canvas.
- **[Bars and shells](docs/desktop.md):** panels, docks and complete shells that use layer-shell.
- **Compatibility:** X11 apps, screen sharing and screen lockers work.
- **[IPC](docs/ipc.md):** scripts can run any action, read and change windows and the view, follow changes, and take a screenshot of any part of the canvas.

## Documentation

Read it at [docs.driftwm.dev](https://docs.driftwm.dev/), or as Markdown files in [`docs/`](docs/).

A ready setup to start from, with a config, scripts and wallpapers, is in [`extras/`](extras/).

## Community

- [driftwm-desktop](https://github.com/C10udburst/driftwm-desktop): the files in `~/Desktop` as draggable icons on the canvas
- [Driftmap](https://github.com/rywby-dot/driftwm-minimap): an interactive minimap over the screen
- [driftwm-settings](https://github.com/wwmaxik/driftwm-settings): a graphical config editor
- [DriftGlide](https://github.com/wwmaxik/driftglide): a gesture bar, and Circle to Search with Gemini
- [driftwm-noctalia](https://github.com/youssefvdel/driftwm-noctalia): the Noctalia shell, adapted for driftwm
- [Just Enough Shell](https://github.com/ORFLEM/just_enough_shell): a small Quickshell desktop shell made for driftwm
- [mzb](https://github.com/MRAOFeb/menyazaebalibari): a side panel with a live minimap and keyboard navigation by direction or letter
- [Gallery](https://github.com/malbiruk/driftwm/discussions/143): shaders and setups from the community. Share yours

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

Open an issue before you start on anything bigger than a small change. Keep each pull request small and about one thing.

## Merch

To support the project, or if you just want the shirt:

<p align="left"><img src="assets/tshirt.webp" width="400"></p>

40 USD

Ships worldwide from Tbilisi.

Order via [Telegram](https://t.me/fiyefiyefiye), [Instagram](https://instagram.com/flwrs_in_ur_eyes), or email [2601074@gmail.com](mailto:2601074@gmail.com).

Revenue goes to me as driftwm's primary maintainer.

## License

GPL-3.0-or-later
