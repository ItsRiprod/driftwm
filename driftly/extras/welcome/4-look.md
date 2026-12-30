# Look

These buttons give the bar, the launcher, notifications and the lock screen driftly's dark look: dark glass with a cyan edge. Each one copies the files into place in `~/.config`. A file you already have is kept, renamed with today's date and time (such as `config.jsonc.20260101-120000.bak`), so nothing is lost. Install the programs first in [[3-packages]].

## Bar (waybar)

```sh run > temp
driftly-look waybar
```

## Launcher and menus (rofi)

Also styles the power menu, the clipboard list and the Wi-Fi list.

```sh run > temp
driftly-look rofi
```

## Notifications (mako)

```sh run > temp
driftly-look mako
```

## Lock screen and idle (hyprlock, hypridle)

Locks after 5 minutes without input and sleeps after 30. Without this the lock key (**Super + L**) does nothing.

```sh run > temp
driftly-look lock
```

To go back to a file you had, delete the new one and remove the date from the old one's name.
