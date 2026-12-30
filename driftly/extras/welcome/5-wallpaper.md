# Wallpaper

The background moves with the canvas, so it can be a picture or a shader: a small program that draws a moving or patterned background.

This button opens a menu of the shaders that come with driftly, plus "Choose a picture..." for an image of your own:

```sh run
driftly wallpaper
```

## The manual way

`driftly wallpaper` writes one line, the path of the picture or shader, to `~/.config/driftly/wallpaper`, and your `driftly.lua` reads it. A path ending in `.glsl` is a shader; anything else (PNG or JPG) is a picture that covers the screen. You can write that file yourself:

```sh
echo ~/Pictures/beach.jpg > ~/.config/driftly/wallpaper
```

Then save `driftly.lua` (or run `driftly wallpaper` with the path: `driftly wallpaper ~/Pictures/beach.jpg`) to apply it. Delete the file to go back to the dot grid.

For the other background types (a picture repeated like tiles, or none so another wallpaper program can draw), see the `background` examples near the top of `~/.config/driftly/driftly.lua`.
