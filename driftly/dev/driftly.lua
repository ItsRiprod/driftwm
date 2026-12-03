-- driftly config. driftly/dev/install wrote it because there was none; it is yours to change.
-- Saving reloads it. The full API is under "Configuration" in driftly/README.md.

require("driftly.whiteboard")
require("driftly.spaces")

local mainMod = "SUPER"

dl.bind(mainMod .. " + Space", dl.dsp.exec_launcher(), { description = "App launcher" })
dl.bind(mainMod .. " + slash", dl.dsp.spawn("pkill -x rofi || rofi -modi keys:rofi-keybinds -show keys"), { description = "Keybind cheatsheet" })

dl.on("driftly.start", function()
    -- dl.exec_cmd("waybar")
end)

-- dl.monitor({ output = "DP-1", mode = "max", position = "0x0" })
