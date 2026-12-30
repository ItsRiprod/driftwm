# Monitors

driftly turns on every monitor it finds, at a size it guesses. When you have more than one, or a monitor has the wrong size, sharpness or position, tell it what you want.

This button lists your connected monitors as ready lines for your config:

```sh run > temp
driftly monitors
```

The lines describe your monitors as they are now, so pasting them changes nothing until you edit them. Copy them into `~/.config/driftly/driftly.lua`, at the end, and save. Each line is one monitor, for example:

```lua
dl.monitor({ output = "DP-1", mode = "preferred", position = "0x0", scale = 1.5 })
```

- `output` is the monitor's connector name, as the button printed it.
- `mode = "preferred"` is the resolution the monitor asks for. `"max"` uses its highest resolution and refresh rate, and `"2560x1440@144"` picks one.
- `position` is where its top-left corner sits, in pixels after `scale`, so monitors next to each other line up. A 1920 pixel wide monitor at scale 1 at `"0x0"` and the next at `"1920x0"` sit side by side; at scale 2 a 3840 pixel wide monitor is 1920 wide too.
- `scale` makes everything bigger on a sharp screen: 1.5 or 2 on a 4K monitor.

Saving applies it at once. A mistake shows a red bar with the line number.
