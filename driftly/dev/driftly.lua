-- driftly config. driftly/dev/install wrote it because there was none; it is yours to change.
-- Saving reloads it. The full API is under "Configuration" in driftly/README.md.

require("driftly.whiteboard")
require("driftly.frames")

local mainMod = "SUPER"
local terminal = "foot"
local launcher = "pkill -x rofi || rofi -show drun -modi drun,run,window$(test -e /usr/lib/rofi/libcalc.so && echo ,calc)"
local capture = "driftly-capture "

dl.config({
    whiteboard = {
        terminal = { cmd = { terminal, "--working-directory={dir}" } },
    },
})

-- `driftly wallpaper` writes the picture or shader to use into this file.
local config_home = os.getenv("XDG_CONFIG_HOME") or (os.getenv("HOME") .. "/.config")
local wallpaper = io.open(config_home .. "/driftly/wallpaper")
if wallpaper then
    local path = (wallpaper:read("l") or ""):match("^%s*(.-)%s*$")
    wallpaper:close()
    if path ~= "" then
        dl.config({ background = { type = path:match("%.glsl$") and "shader" or "wallpaper", path = path } })
    end
end
-- The five background types, for when you set one by hand instead:
-- dl.config({ background = { type = "default" } })                                  -- the dot grid
-- dl.config({ background = { type = "shader", path = "~/wallpapers/clouds.glsl" } }) -- a GPU program that moves with the canvas
-- dl.config({ background = { type = "tile", path = "~/wallpapers/pattern.png" } })   -- an image repeated over the canvas
-- dl.config({ background = { type = "wallpaper", path = "~/wallpapers/photo.jpg" } }) -- an image that covers the screen and stays still
-- dl.config({ background = { type = "none" } })                                     -- nothing, for swaybg, swww or mpvpaper

dl.bind(mainMod .. " + Return", dl.dsp.exec(terminal), { description = "Terminal" })
dl.bind(mainMod .. " + Space", dl.dsp.spawn(launcher), { description = "App launcher" })
dl.bind(mainMod .. " + slash", dl.dsp.spawn("driftly --notify menu hotkeys"), { description = "Hotkeys menu" })
dl.bind(mainMod .. " + Tab", dl.dsp.spawn("pkill -x rofi || rofi -show window"), { description = "Window switcher" })
dl.bind(mainMod .. " + V", dl.dsp.spawn("pkill -x rofi || driftly-clipboard"), { description = "Clipboard history" })
dl.bind(mainMod .. " + Escape", dl.dsp.spawn("pkill -x rofi || driftly-power"), { description = "Power menu" })
dl.bind(mainMod .. " + L", dl.dsp.spawn("loginctl lock-session"), { description = "Lock screen" })
dl.bind(mainMod .. " + B", dl.dsp.spawn("pkill -SIGUSR1 waybar"), { description = "Show or hide the bar" })
dl.bind(mainMod .. " + A", dl.dsp.spawn("pkill -x rofi || makoctl menu -- rofi -dmenu -i -p Action"), { description = "Act on the latest notification" })
dl.bind(mainMod .. " + comma", dl.dsp.spawn("makoctl dismiss --all"), { description = "Clear notifications" })
dl.bind(mainMod .. " + CTRL + W", dl.dsp.spawn("pkill -x rofi || networkmanager_dmenu"), { description = "Wi-Fi picker" })

dl.bind("Print", dl.dsp.spawn(capture .. "edit region"), { description = "Screenshot a region and edit it" })
dl.bind(mainMod .. " + Print", dl.dsp.spawn(capture .. "edit region"), { description = "Screenshot a region and edit it" })
dl.bind("SHIFT + Print", dl.dsp.spawn(capture .. "edit window:active"), { description = "Screenshot the focused window and edit it" })
dl.bind("CTRL + Print", dl.dsp.spawn(capture .. "shot monitor:active"), { description = "Screenshot the whole screen" })
dl.bind(mainMod .. " + X", dl.dsp.spawn(capture .. "edit region"), { description = "Screenshot a region and edit it" })
dl.bind(mainMod .. " + SHIFT + X", dl.dsp.spawn(capture .. "edit window:active"), { description = "Screenshot the focused window and edit it" })
dl.bind(mainMod .. " + CTRL + X", dl.dsp.spawn(capture .. "shot monitor:active"), { description = "Screenshot the whole screen" })
dl.bind(mainMod .. " + SHIFT + R", dl.dsp.spawn(capture .. "rec region"), { description = "Record a region, again to stop" })
dl.bind(mainMod .. " + CTRL + R", dl.dsp.spawn(capture .. "rec monitor:active"), { description = "Record the whole screen, again to stop" })
dl.bind(mainMod .. " + SHIFT + M", dl.dsp.spawn(capture .. "audio"), { description = "Desktop audio in recordings on or off" })

local function osd(args, fallback)
    return dl.dsp.spawn_locked("if command -v swayosd-client >/dev/null; then swayosd-client " .. args .. "; else " .. fallback .. "; fi")
end
dl.bind("XF86AudioRaiseVolume", osd("--output-volume +5 --max-volume 100", "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 5%+"), { description = "Volume up" })
dl.bind("XF86AudioLowerVolume", osd("--output-volume -5", "wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-"), { description = "Volume down" })
dl.bind("XF86AudioMute", osd("--output-volume mute-toggle", "wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle"), { description = "Mute" })
dl.bind("XF86AudioMicMute", osd("--input-volume mute-toggle", "wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle"), { description = "Mute the microphone" })
dl.bind("XF86MonBrightnessUp", osd("--brightness +5", "brightnessctl -e4 -n2 set 5%+"), { description = "Brightness up" })
dl.bind("XF86MonBrightnessDown", osd("--brightness -5", "brightnessctl -e4 -n2 set 5%-"), { description = "Brightness down" })

-- Each program starts only when it is installed; the Packages welcome note installs them.
local function start(program, command)
    dl.exec_cmd("command -v " .. program .. " >/dev/null && exec " .. (command or program))
end
dl.on("driftly.start", function()
    start("mako")
    dl.exec_cmd("systemctl --user cat hyprpolkitagent.service >/dev/null 2>&1 && systemctl --user start hyprpolkitagent")
    start("waybar")
    start("cliphist", "wl-paste --type text --watch cliphist store")
    start("cliphist", "wl-paste --type image --watch cliphist store")
    start("hypridle")
    start("swayosd-server")
end)

-- `driftly monitors` prints ready lines for your monitors, like this one:
-- dl.monitor({ output = "DP-1", mode = "max", position = "0x0" })
