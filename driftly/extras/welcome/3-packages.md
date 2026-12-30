# Packages

driftly starts with the bare minimum. Each group below is one click: the button opens a terminal, asks for your password, and installs it. Click once, then again within 3 seconds. Programs that start with the desktop start at your next login; the ones you open with a key work right away.

## Notifications

Pop-ups from apps (driftly's own messages show at the top of the screen without it). **Super + A** acts on the latest one, **Super + ,** clears them all.

```sh run term confirm
sudo pacman -S --needed mako
```

## Password prompts

The window that asks for your password when an app needs admin rights (installers, disk tools).

```sh run term confirm
sudo pacman -S --needed hyprpolkitagent
```

## Older X11 apps

Lets apps that were never made for Wayland (some games, older tools) open. Log out and back in afterwards.

```sh run term confirm
sudo pacman -S --needed xwayland-satellite
```

## File dialogs and dark mode

The Open and Save windows of many apps, and their light or dark look.

```sh run term confirm
sudo pacman -S --needed xdg-desktop-portal-gtk
```

## Keyring

Remembers passwords for apps such as browsers and mail, so they stop asking.

```sh run term confirm
sudo pacman -S --needed gnome-keyring
```

## Bar

The strip at the top: clock, volume, network, battery, open windows, the recording light. **Super + B** hides or shows it.

```sh run term confirm
sudo pacman -S --needed waybar jq pipewire-pulse ttf-hack noto-fonts
```

## Lock and idle

The lock screen (**Super + L**), and locking and sleeping after a while without input. Copy the lock look in [[4-look]] too, or the lock key does nothing.

```sh run term confirm
sudo pacman -S --needed hyprlock hypridle brightnessctl
```

## Screenshots and recording

**Print** grabs a region and opens it for drawing on, **Shift + Print** the focused window, **Ctrl + Print** the whole screen. **Super + Shift + R** records a region and **Super + Ctrl + R** the whole screen; the same key stops it. **Super + Shift + M** turns desktop sound in recordings on or off.

```sh run term confirm
sudo pacman -S --needed grim slurp satty wf-recorder wl-clipboard jq wayland-utils ffmpeg pipewire-pulse mpv xdg-utils
```

## Clipboard history

**Super + V** lists what you copied before, Enter copies it again.

```sh run term confirm
sudo pacman -S --needed cliphist wl-clipboard
```

## Brightness and media keys

The volume, brightness and play keys on your keyboard, with a small on-screen gauge.

```sh run term confirm
sudo pacman -S --needed brightnessctl playerctl swayosd
```

## Wi-Fi menu

**Super + Ctrl + W** lists Wi-Fi networks to join. The button also tells it to use the launcher's look.

```sh run term confirm
sudo pacman -S --needed networkmanager-dmenu
config=${XDG_CONFIG_HOME:-$HOME/.config}/networkmanager-dmenu/config.ini
if [ ! -e "$config" ]; then
    mkdir -p "${config%/*}"
    printf '[dmenu]\ndmenu_command = rofi -dmenu -i\n' >"$config"
fi
```

## Calculator

Type a sum in the launcher (**Super + Space**), then press **Ctrl + Tab** until it says Calc.

```sh run term confirm
sudo pacman -S --needed rofi-calc
```

## AUR helper

paru installs programs from the AUR, the community collection of packages that are not in Arch's own repositories. It comes from one of your repositories when one has it (CachyOS does), else it is built from the AUR.

```sh run term confirm
if pacman -Si paru >/dev/null 2>&1; then
    sudo pacman -S --needed paru
else
    sudo pacman -S --needed base-devel git
    dir=$(mktemp -d)
    git clone https://aur.archlinux.org/paru.git "$dir/paru"
    cd "$dir/paru" && makepkg -si
fi
```

When the buttons are done, check with the button in [[1-start-here]].
