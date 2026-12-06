---@meta

---@class driftly.dl
---@field [string] any
dl = {}

---@param options driftly.Config
function dl.config(options) end

---@class driftly.Config
---@field whiteboard? driftly.Whiteboard The whiteboard's settings, read once when the daemon starts
---@field [string] any

---@alias driftly.Color string A palette name or "#rrggbb" / "#rrggbbaa"

---@alias driftly.CodeTheme
---| '"ocean_dark"' # base16 Ocean, dark (the default)
---| '"eighties_dark"' # base16 Eighties, dark
---| '"mocha_dark"' # base16 Mocha, dark
---| '"ocean_light"' # base16 Ocean, light
---| '"inspired_github"' # InspiredGitHub, light
---| '"solarized_dark"' # Solarized, dark
---| '"solarized_light"' # Solarized, light

---@alias driftly.Route
---| '"straight"' # A straight line (the default)
---| '"elbow"' # Right-angled segments
---| '"curve"' # A smooth curve

---@class driftly.Whiteboard
---@field scale? number Multiplies every font, stroke and handle: 0.25 to 8 (default 1)
---@field code_theme? driftly.CodeTheme Colors fenced code blocks, panel included
---@field palette? table<string, string> Color names to "#rrggbb" / "#rrggbbaa"; renames, overrides or adds entries
---@field widths? table<string, number> Stroke width names to 0.5 to 64; built in: s, m, l, xl
---@field sizes? table<string, number> Text size names to 6 to 100; built in: s, m, l, xl
---@field defaults? driftly.WhiteboardDefaults

---@class driftly.WhiteboardDefaults
---@field mark? driftly.Color Default "yellow"
---@field frame? driftly.Color Default "gray"
---@field arrow? driftly.Color Default "blue"
---@field note? driftly.Color Default "white"
---@field sticky? driftly.Color Default "yellow"
---@field note_size? string A size name or a number from 6 to 100, as text (default "m")
---@field route? driftly.Route
---@field width? string A width name or a number from 0.5 to 64, as text (default "m")
---@field highlighter_width? number 0.5 to 64 (default 18)
---@field highlighter_opacity? number 0.05 to 1 (default 0.45)
---@field title_size? number A frame title's text size: 6 to 100 (default 16)
---@field frame_padding? number Space inside a frame when tiling: 0 to 1000 (default 32)
---@field space_gap? number Gap between tiled windows: 0 to 1000 (default 12)
---@field auto_tile? boolean Tile windows into a frame they are sent to (default true)
