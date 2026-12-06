# driftly

Marks around real application windows on the driftwm infinite canvas, for recording coding
tutorials. A Rust daemon owns the board; an annotation layer inside this driftwm fork draws it in
the same frame as the windows and handles the pointer.

Status: all four slices (marks, arrows, notes, recording tools) work end to end. driftly needs the fork as the compositor; see "The fork session". It replaces an older
Python version at `~/Documents/Claude/driftmark`, which ran on stock driftwm (that folder may no
longer exist).

## Layout

This folder lives inside the driftwm fork and is part of its cargo workspace. Paths in this file
are relative to this folder.

| Path | What |
|---|---|
| `crates/driftly-core` | shapes, outlines, hit-testing, reshaping and the protocol; no compositor dependencies |
| `crates/driftly` | the daemon and the `driftly` command |
| `crates/driftly-config` | evaluates `driftly.lua` for the compositor and the daemon; holds the built-in `driftly.whiteboard` and `driftly.spaces` modules |
| `../src/driftly/` | the fork's code inside the compositor: the annotation layer (`annotations/`, `render.rs`, `shaders/`), the Lua config glue (`config.rs`), hot reload (`config_watch.rs`) and their in-process tests (`tests/`) |
| `dev/` | `setup` (the first install), `update` (pull, build and install; run it as often as you like), the fork session, the installer, the session entry and the starter config |
| `types/` | `dl.lua`, Lua language server type definitions for `driftly.lua`; a test keeps it in step with the whiteboard options |
| `rofi/` | `rofi-driftly` (the whiteboard menu) and `rofi-keybinds` (the key cheatsheet, a rofi script mode) |
| `docs/` | spec, architecture, spike notes |

## Build and test

```sh
nice -n 19 cargo build --release -j 8                       # the compositor, the daemon and the command
cargo test -p driftly-core -p driftly-config -p driftly     # the daemon, its core and the config
cargo test --bin driftwm annotations -- --include-ignored   # the compositor's in-process annotation tests
cargo test --bin driftwm tests::tiling                      # the compositor's in-process tiling tests
dev/install                                                 # make the tested build the one the session uses
```

Cargo commands work from any folder of the repository. `dev/target-dir` prints the folder cargo
builds into; `dev/install` reads the binaries from its `release` folder.

## Commands

Coordinates are driftwm canvas coordinates: X grows to the right, Y grows upward. A rectangle in
`list` is its top-left corner plus width and height. An attached mark is listed relative to its
window's top-left corner, Y downward.

| Command | Does |
|---|---|
| `driftly daemon` | run the daemon (one per display) |
| `driftly menu` | the whiteboard menu in rofi (see "Menu") |
| `driftly --notify COMMAND` | any command; a failure is also shown as a desktop notification (every key binding passes it) |
| `driftly status` / `list` | state and the board as JSON |
| `driftly mark rect\|ellipse\|underline\|freehand\|frame` | drag out a mark; with `--from X,Y --to X,Y` (or `--points "X,Y X,Y"` for freehand) no pointer is needed |
| `... --fill --color C --width W --title T` | fill, a palette name or `#rrggbb[aa]`, `s m l xl` or a number, a frame's title |
| `... --window ID` or `--layer below\|attached\|above` | where it sits; a mark dragged out over a window attaches to it |
| `driftly mark frame --around [ID,ID]` | a frame that fits around windows and follows them; without ids click each window, then Enter |
| `driftly note [--sticky]` | a note at the pointer, ready to type; Escape (or a click elsewhere) finishes, and a note left empty disappears |
| `driftly note --at X,Y --text T [--size s\|m\|l\|xl] [--window ID]` | a note without the pointer |
| `driftly edit [ID]` | type into a note, a frame's title or an arrow's label; double-clicking one does the same; refuses a selection of several |
| `driftly arrow` | drag from the start to the end, or click the start and then the end; an end over a window or a shape attaches to it |
| `driftly arrow --from END --to END` | an end is `X,Y`, `window:ID` or `item:ID` |
| `... --route straight\|elbow\|curve --heads end\|both --dashed --label T --layer below\|above` | a straight arrow bends around a window that is in its way; an arrow above the windows never does |
| `driftly select [ID...\|none]` | select one or several; without an argument click an annotation |
| `driftly rm [ID...\|selected]` | delete one or several, and the arrows attached to any of them, in one undo step; without an argument click an annotation |
| `driftly set [ID] --color --width --fill --no-fill --layer` | change the selection or the named annotation; each option changes every selected annotation it fits and skips the rest, the reply says how many changed, and an option nothing fits is an error; `--layer attached` takes `--window ID` or a click on the window |
| `driftly set [ID] --route --heads --dashed --solid` | an arrow's route, heads and line |
| `driftly set [ID] --size S` | a note's text size |
| `driftly label TEXT [--id ID]` | a frame's title or an arrow's label, without typing in place; refuses a selection of several |
| `driftly laser [on\|off]` | a red dot with a fading trail under the pointer |
| `driftly lock` / `unlock` / `toggle lock` | annotations ignore the pointer; drawing commands still work and no longer dim the screen |
| `driftly hide` / `show` / `toggle hide` | stop and resume drawing every annotation |
| `driftly fit [board\|selected\|ID]` | move the focused output's view to show the board, the whole selection or one annotation (a frame flush to its edges), never under the bars; `whole` is false when driftwm cannot zoom out far enough |
| `driftly space assign N [ID] [--view]` | make a frame space N (1 to 9): the id, or the selected frame, or with nothing selected the frame the view is in. `--view` numbers the current view instead (position and zoom): a new frame "Space N" around it, or the existing "Space N" frame moved to it. The frame that had N loses it; one undo step |
| `driftly space unassign N` | take number N off its frame |
| `driftly space go N\|NAME\|item:ID\|here\|next\|prev\|left\|right\|up\|down [--create]` | fit the focused output's view to the space. `item:ID` is the frame with that id; `here` is the frame the view is in, else the nearest; `left`, `right`, `up` and `down` are the nearest frame in that direction. Going again to a number or a title on screen returns to the view before; a number no frame has is an error |
| `driftly space next` / `prev` | the next or previous space: numbers 1 to 9, then the other frames top to bottom, left to right |
| `driftly space send N\|NAME\|next\|prev\|left\|right\|up\|down [--follow] [--create]` | move the focused window into the space: it takes half of the largest window there, or with none a free spot at its own size, and the windows it leaves grow into its place; `--follow` then goes there |
| `driftly space move left\|right\|up\|down` | give the focused window the half of its frame on that side and stack the frame's other windows in the rest; again on the same side flips the rest between rows and columns. Outside any frame the screen is the frame |
| `driftly space tile [N\|NAME]` | arrange the windows in the space (the current one by default) in an even grid inside the frame, once |
| `driftly space list` | the spaces as JSON: `slot`, `id`, `title`, `rect`, the `windows` inside |
| `driftly dup [ID]` | copy the selection (or the named annotation) offset down and right, in one undo step; an arrow between two copied annotations joins their copies; the copies become the selection |
| `driftly undo`, `redo`, `clear` | `clear` deletes everything on the board in one undo step |
| `driftly pen [--color C] [--width W] [--route R] [--reset]` | what new marks and arrows look like; also restyles every selected annotation the option fits (the route only arrows), and `restyled` says how many |
| `driftly scale [VALUE]` | multiplier for strokes and titles (the board itself is stored unscaled) |
| `driftly board list\|switch NAME\|new NAME\|save NAME [--force]\|delete NAME` | saved boards |
| `driftly session save [ID] [--name NAME] [--force]` | save a frame as a session (the id, or the selected frame), named after its title unless `--name` is given; refuses to overwrite without `--force` |
| `driftly session list` | the sessions as JSON: `name`, `size` (the frame), `marks`, `apps` (the saved windows' app ids) |
| `driftly session paste NAME [--at X,Y]` | put a session on the canvas: an outline of its frame follows the pointer, a click puts it there and Enter puts it at the pointer; `--at` is the frame's top-left corner; one undo step; the pasted frame becomes the selection |
| `driftly session launch [N\|NAME]` | start every placeholder in the space (the current one, as `space tile` finds it, by default) |
| `driftly session rename OLD NEW` / `session delete NAME` | rename or delete a saved session |

With the pointer: click a mark's ink to select it, drag to move it, drag a corner handle of the
selection to reshape it. Drag an end of the selected arrow onto a window, a shape or open canvas
to re-attach it. A click that misses every mark goes to the window under it as usual.

Several at once:

- `mod+alt`+drag draws a rectangle and selects every annotation that lies fully inside it,
  replacing the selection; `mod+alt+shift`+drag adds them to it. The drag may start on an
  annotation. Windows are never selected.
- `mod+alt`+click on an annotation adds it to the selection or takes it out; on open canvas it
  does nothing.
- Dragging any selected annotation moves all of them by the same amount, as one undo step.
  Arrows attached to them follow; a selected arrow's free ends move along, its ends on windows
  or on unselected annotations stay put. A click on an annotation outside the selection selects
  just that one.
- One selected annotation shows its outline and handles; several show one dashed outline around
  all of them and no handles (a group moves, it is not reshaped or scaled).
- While annotations are locked these gestures go to driftwm as usual.

While typing: Enter starts a new line in a note and finishes a title or label (Ctrl+Enter
finishes a note); arrows, Home and End move, with Ctrl by word and with Shift selecting; Ctrl+A
selects all; Ctrl+C, Ctrl+X and Ctrl+V use the clipboard; a click in the text places the cursor
and a drag selects. Your driftwm key bindings keep working. The focused application gets no keys
until typing ends. A note made over a window attaches to it.

A note and a sticky note are Markdown. Headings (`#` to `######`), `**bold**`, `*italic*`,
`__underline__`, `~~struck~~`, `` `code` ``, `[links](url)` and `[[wikilinks]]`, lists, task items
(`- [x]` strikes its text), `>` quotes and fenced code blocks are formatted and their markers
hidden. A fenced code block sits on a rounded panel, in monospace, colored for the language
named after its opening fence; the panel and the colors come from `whiteboard.code_theme`. A bullet is drawn as a dot and a task item as a checkbox; click a checkbox to tick or
untick it, whether or not you are typing in the note. While you type, the line the cursor is on
shows its source; every other line stays formatted. Doubled underscores underline as they do in
Discord, where standard Markdown makes them bold; `_one_` is still italic.

Lists continue as you type. Enter on a list item starts the next one (`- `, `2.`, or an unticked
`- [ ] `) and carries the text after the cursor onto it; Enter on an empty item moves it out one
level, or ends the list when it is already at the top. Numbered items after it are renumbered.
Shift+Enter adds a line inside the item, lined up under its text. Tab nests the item (and the
selected items) under the one before, Shift+Tab moves it back out. Enter on a `>` line continues
the quote, and on an empty one ends it.

Type ` ```rust ` and Enter to start a code block: the closing fence is added below the cursor.
Inside a block Enter keeps the indent of the line, and Enter on a line holding only indent clears
it. Tab indents to the next stop (four spaces, or the step the block already uses, or a tab if the
block indents with tabs), or indents every selected line; Shift+Tab takes one level back, and
Backspace in the indent steps back to the last stop. The language is the name after the opening
fence, else a shebang such as `#!/usr/bin/env python3` on the first line. A name is any of the 75
or so syntaxes bundled with syntect, by name or file extension (`rust`, `rs`, `python`, `py`,
`java`, `sh`); a name it does not know leaves the code uncolored.

Arrows follow whatever their ends are attached to. Ends that share a side of a window or shape
are spread along it. Deleting a shape also deletes the arrows attached to it (one undo step
brings them all back). An arrow whose window is closed is hidden until a window with the same
app id and title is open again, the same as attached marks.
While a command waits for a click or drag the screen dims and a hint says what to do; Escape or a
right click cancels.

## Key bindings

`require("driftly.whiteboard")` in `driftly.lua` binds this set, all on `mod+alt`, and starts the
daemon at login. Each binding has a `description`, which is what the `mod+slash` cheatsheet shows.
To move one key, `dl.unbind` it after the `require` and bind your own.

| Keys | Does |
|---|---|
| `mod+alt+space` | the whiteboard menu: tools, boards, spaces, sessions |
| `mod+alt+n` / `shift+n` | note / sticky note at the pointer |
| `mod+alt+t` | type into the selected note, title or label |
| `mod+alt+b` / `o` / `u` / `m` / `f` | box / ellipse / underline / highlighter pen / frame |
| `mod+alt+shift+f` | frame around clicked windows |
| `mod+alt+a` / `e` / `r` | arrow: straight / right-angle / curved |
| whiteboard menu, Tools tab | heads on both ends / one end of the selected arrow (no key) |
| `mod+alt+minus` / `shift+minus` | dashed / solid line for the selected arrow |
| `mod+alt+s` / `mod+alt+Escape` | select by clicking / clear the selection |
| `mod+alt+c` | color picker (copies the hex color) |
| `mod+alt+d` | duplicate the selection |
| `mod+alt+Delete` / `BackSpace` | delete the selection / delete by clicking |
| `mod+q` over an annotation | delete that annotation instead of closing the window |
| click anything but an annotation | clear the selection (pointer gesture) |
| `mod+alt+shift+Delete` | delete everything on the board |
| `mod+alt`+drag / `mod+alt+shift`+drag | select what the rectangle encloses / add it to the selection (pointer gesture) |
| `mod+alt`+click | add an annotation to the selection or take it out (pointer gesture) |
| `mod+alt+z` / `shift+z` | undo / redo |
| `mod+alt+Page_Up` / `Page_Down` / `k` | selection above all windows / below windows / attached to a clicked window |
| `mod+alt+g` / `shift+g` | fill / unfill the selection |
| `mod+alt+1` ... `9`, `0` | pen color white, yellow, orange, red, pink, purple, blue, teal, green; `0` resets the pen |
| `mod+ctrl+alt+1` ... `4` | pen width s, m, l, xl |
| `mod+alt+p` | laser pointer |
| `mod+alt+l` / `h` | lock / hide, each press flips it |
| `mod+alt+Home` / `shift+Home` | fit the view to the board / the selection |
| `mod+alt+shift+s` | save the selected frame as a session |
| `mod+alt+Return` | start every placeholder in the current space |

A bound command that fails says why in a desktop notification: every binding in the module runs
`driftly --notify ...`.

## Menu

`mod+alt+space` (`driftly menu`) opens a rofi window with four tabs; `ctrl+Tab` or a click on a
tab switches. It runs `rofi-driftly` (from `PATH`, where `dev/install` puts it, else `~/.local/bin`) with the path of the
`driftly` binary the key ran in `DRIFTLY`, so the menu calls that same binary. Each tab's top line
shows its keys.

| Tab | Lists | Enter | Other keys |
|---|---|---|---|
| Tools | every binding of `driftly.lua` whose description starts with `Whiteboard:`, `Recording:` or `Session:`, as `driftly binds` lists them, with its key | run it | |
| Boards | the saved boards, the open one marked | open it | `alt+n` new board, `alt+s` save a copy of the open board as, `alt+d` delete |
| Spaces | the frames on the open board: number, title, how many windows | go there | `alt+m` move the focused window there, `alt+t` tile it, `alt+s` save it as a session |
| Sessions | the saved sessions: marks and apps | paste: the outline follows the pointer, a click places it, Escape cancels | `alt+r` rename, `alt+d` delete |

A name is asked for in a small second rofi (the session name starts as the frame's title), and a
delete or an overwrite asks to confirm. The menu runs every action after rofi has closed, so the
focus and the pointer are back first. The `mod+slash` cheatsheet shows one "Whiteboard menu" row
instead of the whiteboard keys; the `Space:` keys stay there.

## Spaces

A frame is also a space, a numbered desktop on the canvas: its title is the space's name and its
number shows on a blue badge at its top right corner. A space is named by its number or its title
(any case; a title that is a number 1 to 9 means that number). Spaces work with the board hidden
or locked, and only move the focused monitor. A window is in a frame when more than half of it is
inside.

Frames tile on their own (`auto_tile`, on by default), and the compositor does it, so a window
never shows anywhere but in its place. A window that opens while the focused window is in a frame
takes half of that window's space, split across its longer side: it is told that size before it is
first shown, and the view stays where it is. A window that keeps its own size sits in the middle of
its half. When a window in a frame closes or is sent away, the windows that exactly border one of
its sides grow into the hole; the window it was split from is preferred. Dialogs (a window with a
parent, or of a fixed size), widgets, placeholders, pinned and fullscreen windows are never tiled,
and neither is a window whose window rule sets its `position`.

Numbered frames are the bar's workspaces. The daemon owns driftwm bookmarks 1 to 9: bookmark N
exists while a frame is space N and sits at its center, so a bar's ext-workspace list (waybar's
`ext/workspaces`) shows one number per numbered frame and nothing else. Clicking a number in the
bar fits the view to that frame, as `space go N` does without the toggle. At startup the daemon
deletes the bookmarks 1 to 9 that driftwm seeded or restored.

`--create` makes a missing named space: a frame the size of the view at zoom 1, beside everything
on the canvas. The scratchpad is such a space; `go` toggles, which is what a Hyprland special
workspace does.

`require("driftly.spaces")` in `driftly.lua` binds the space keys. They replace driftwm's default
bindings for the same keys; binding one of them again in your own `driftly.lua` is an error until
you `dl.unbind` it:

| Keys | Does | Replaces of driftwm's defaults |
|---|---|---|
| `mod+1` ... `9` | go to frame N, again to go back | `go-to-bookmark` 1 to 4 |
| `mod+shift+1` ... `9` | bring the window to frame N | `set-bookmark` 1 to 4 |
| `mod+ctrl+1` ... `9` | make the selected frame, or the one in view, page N | nothing |
| `mod+ctrl+shift+1` ... `9` | make the current view page N | nothing |
| `mod+alt+arrows` | go to the frame in that direction | `send-to-output` |
| `mod+ctrl+arrows` | give the window that half of its frame and stack the rest | `pan-viewport` |
| `mod+ctrl+shift+arrows` | bring the window to the frame in that direction | nothing |
| `mod+ctrl+Tab` / `mod+ctrl+shift+Tab` | next / previous frame in number order | nothing |
| `mod+ctrl+c` | fit the view to the current frame | nothing (the color picker is on `mod+alt+c`) |
| `mod+ctrl+t` | tile the windows in the current frame | nothing |
| `mod+s` / `mod+shift+s` | show or hide the scratchpad / move the window there | nothing |
| `mod+shift+F12` | show or hide the test space | nothing |

The keymap follows these rules: `mod` goes somewhere, adding `shift` takes the focused window
along, `mod+ctrl` manages frames and `mod+alt` is the whiteboard.

`mod+0` stays driftwm's zoom reset.

## Sessions

A session is a saved frame: the frame, the annotations inside it and the windows inside it. It
is not driftwm's own session file. Pasting it puts the frame and its annotations anywhere on the
canvas and brings each window back as a placeholder: driftwm's dormant title bar for a suspended
window, at the window's size and place in the frame. Press Enter on a focused placeholder, or
click its name, to start the app in it; `driftly session launch` (`mod+alt+Return`) starts
every placeholder in the current space. Paste a session from the Sessions tab of the menu
(`mod+alt+space`).

What is saved:

- the frame itself, as a plain frame (a space number is not saved)
- every annotation that lies fully inside the frame, the rule the `mod+alt` marquee uses
- an arrow when both of its ends belong to the session: an end on a saved annotation or window
  stays joined, a free end must be inside the frame, and an end on something left out becomes a
  free point where it is now, if that point is inside the frame
- the windows whose center is inside the frame and the windows the frame is fitted around, but
  not fullscreen, pinned or widget windows and not placeholders

A mark attached to a saved window stays attached to its placeholder and to the app once it
starts, since the app takes over the placeholder's window id. A mark attached to a window that is
not saved is saved on the canvas where it is.

- An app needs a `.desktop` entry that is not `Terminal=true`. A window whose app has none is
  left out of the paste and named under `skipped`; its marks stay on the canvas.
- An app that is already open elsewhere still gets a placeholder; a single-instance app is moved
  into it when you start it.
- Undo of a paste removes the pasted annotations and closes the placeholders that are still
  dormant; apps already started stay open. Redo brings both back, with new placeholders.
- After driftwm restarts (a logout) placeholders have new ids. A mark finds its window again by
  app id and title, and a placeholder, which has no title, by app id: the one nearest to where the
  mark's window was last seen.
- What an app had open (a terminal's directory, browser tabs, editor files) is not restored.

Sessions are JSON files in `$XDG_DATA_HOME/driftly/sessions`, handled like boards: a
file this version cannot read is moved aside.

## The fork session

The fork runs as its own login session, "driftly", next to Hyprland, Plasma or anything else.
It does not need the stock driftwm package.
Development builds go to cargo's target folder; `dev/install` copies a tested pair of binaries
(`driftwm` and `driftly`) to `dist/TIMESTAMP` and points `dist/current` at it, which the session
reads at login. A running session keeps the binaries it started with.

```sh
dev/install          # after the tests pass; takes effect at the next login
dev/update           # pull (when nothing is uncommitted), build and install; see the top-level README
```

`dev/install` also copies `../config.reference.toml` next to the binaries (the keybind
cheatsheet reads driftwm's default bindings from it) and installs two files that stock driftwm
would otherwise provide: `~/.config/xdg-desktop-portal/driftly-portals.conf`, a copy of
`../resources/driftwm-portals.conf` under the name the portal looks for in a session that reports
itself as `driftly`, and `~/.config/systemd/user/driftly-shutdown.target`, which the session starts
at logout to stop everything bound to `graphical-session.target`. When there is no
`~/.config/driftly/driftly.lua`, it writes the starter config from `dev/driftly.lua`, and when
there is no `~/.config/driftly/.luarc.json`, one that points a Lua language server at the installed
`dl.lua` (see "Configuration").

Install the session entry once, from this folder, and again whenever the repository moves (the
entry holds the full path of `dev/session`):

```sh
sed "s|@SESSION@|$PWD/dev/session|" dev/driftly.desktop | sudo install -Dm644 /dev/stdin /usr/share/wayland-sessions/driftly.desktop
```

Log out and pick "driftly" at the login screen, then make `~/.config/driftly/driftly.lua` yours
(see "Configuration"). `dev/session` then starts `dist/current/driftwm` under the systemd user unit
`driftly`, with `dist/current` first on `PATH`, so `driftly` and `driftwm msg` in bindings and
scripts run the installed build. The daemon is started by `require("driftly.whiteboard")`.

Remove it with `sudo rm /usr/share/wayland-sessions/driftly.desktop`. The entry of the old fork
session was `/usr/share/wayland-sessions/driftwm-fork.desktop`; remove that one when moving over.

## Configuration

The compositor and the daemon both read `$XDG_CONFIG_HOME/driftly/driftly.lua`; set
`DRIFTLY_CONFIG` to read another file. The compositor's `--config` flag and `DRIFTWM_CONFIG` still
work for the compositor. Lua 5.4 is built in, so no `lua` package is needed. The API is one global,
`dl`, shaped after Hyprland's Lua config:

```lua
require("driftly.whiteboard")
require("driftly.spaces")

local host = io.open("/etc/hostname"):read("l")
require("hosts." .. host)

dl.config({
  input = { keyboard = { repeat_rate = 25 } },
  background = { type = "shader", path = "~/.config/driftly/wallpapers/grid.glsl" },
})

dl.bind("SUPER + SHIFT + Q", dl.dsp.close_window(), { description = "Close the window" })
dl.bind("ALT + mouse:left", dl.dsp.move_window(), { on = "window" })
dl.unbind("SUPER + D")
dl.bind("SUPER + D", dl.dsp.exec("rofi -show drun"), { description = "Launcher" })
dl.gesture({ fingers = 3, direction = "swipe", mods = "ALT", on = "canvas", action = dl.dsp.pan_viewport() })

dl.on("driftly.start", function()
  dl.exec_cmd("waybar")
end)

dl.env("QT_QPA_PLATFORM", "wayland")
dl.monitor({ output = "DP-1", mode = "max", position = "0x1080", scale = 1.5 })
dl.window_rule({ name = "terminals", match = { class = "com.mitchellh.ghostty" }, blur = true })
```

| Function | Does |
|---|---|
| `dl.config({ ... })` | deep-merges any driftwm option, with the same names and nesting as the sections of driftwm's `config.reference.toml`. It refuses `autostart`, `env`, `outputs`, `window_rules`, `keybindings` and the binding tables of `mouse`, `gestures` and `touch`, which have their own functions |
| `dl.bind(KEYS, ACTION, { description, on })` | a key or mouse binding. Modifiers are `SUPER`, `ALT`, `CTRL`, `SHIFT` and `MOD` (driftwm's `mod_key`). A mouse button is `"ALT + mouse:left"` with `on = "window"`, `"canvas"` or `"anywhere"`. Binding a key that `driftly.lua` already binds is an error naming both places |
| `dl.unbind(KEYS)` | removes a binding, also one of driftwm's defaults, so the key can be bound again |
| `dl.dsp.ACTION(ARGS...)` | a driftwm action, by its name with dashes as underscores: `dl.dsp.exec("ghostty")`, `dl.dsp.spawn("cmd")`, `dl.dsp.focus_nearest("left")`, `dl.dsp.go_to_bookmark(1)`, `dl.dsp.reload_config()`. `dl.dsp.exec_cmd` is the same as `exec` |
| `dl.gesture({ fingers, direction, mods, on, action })` | a trackpad gesture; `touch = true` makes it a touchscreen gesture, which takes no `mods`. `dl.unbind({ fingers = ..., direction = ... })` removes one |
| `dl.on("driftly.start", function() ... end)` | the programs to start at login, each with `dl.exec_cmd(COMMAND)` |
| `dl.env(NAME, VALUE)` | an environment variable for the session |
| `dl.monitor({ output, mode, position, scale, ... })` | an output; `position` is `"auto"`, `"XxY"` or `{ x, y }` |
| `dl.window_rule({ name, match = { class, title }, ... })` | a window rule; `class` matches driftwm's app id with driftwm's own matching (exact, glob or `/regex/`) |

`require` and `dofile` load files next to `driftly.lua`. Saving `driftly.lua` or any file it
loaded reloads the compositor's config. A mistake keeps the previous config and shows the error,
with its file and line, in driftwm's error bar. A broken config at login does not stop the
session: driftwm starts on its defaults and shows the error.

`types/dl.lua` describes `dl.config`'s `whiteboard` table for a Lua language server (LuaLS, which
the VS Code "Lua" extension bundles): it completes option names and the choices of `code_theme`
and `route`, and underlines a choice that does not exist. `dev/install` copies it to
`dist/current/dl.lua` and writes this `~/.config/driftly/.luarc.json` when there is none:

```json
{
  "workspace.library": ["/path/to/driftwm/driftly/dist/current/dl.lua"]
}
```

The rest of `dl` and driftwm's own options are not described yet.

`driftly binds` prints every binding of `driftly.lua` as JSON: `mod_key`, `disable_defaults` and
`binds`, each with `section`, `context`, `trigger`, `action`, `description` and `site` (file and
line). The `mod+slash` cheatsheet and the menu's Tools tab read it.

The whiteboard's own settings go in a `whiteboard` table. They apply when `driftly.lua` is saved,
like the rest of the file: the code block colors, the tiling settings and the scale change at
once, and new marks take the new defaults. Every key is optional. A mistake is reported in
`status` under `warnings`; on a save the previous settings stay, and at startup the built-in
values are used. `whiteboard.scale` applies until `driftly scale VALUE` sets one, which is kept
across restarts.

```lua
dl.config({
  whiteboard = {
    scale = 1.5,
    code_theme = "ocean_dark",
    palette = { teal = "#40c8e0" },
    widths = { xl = 12 },
    sizes = { xl = 40 },
    defaults = {
      mark = "yellow",
      frame = "gray",
      arrow = "blue",
      note = "white",
      sticky = "yellow",
      note_size = "m",
      route = "straight",
      width = "m",
      highlighter_width = 18,
      highlighter_opacity = 0.45,
      title_size = 16,
      frame_padding = 32,
      space_gap = 12,
      auto_tile = true,
    },
  },
})
```

`code_theme` colors fenced code blocks, panel included. Darkest panel first:

| Dark | Panel | | Dark | Panel | | Light | Panel |
|---|---|---|---|---|---|---|---|
| `coldark_dark` | `#111b27` | | `dracula` | `#282a36` | | `solarized_light` | `#fdf6e3` |
| `carbonfox` | `#161616` | | `one_half_dark` | `#282c34` | | `ocean_light` | `#eff1f5` |
| `rose_pine` | `#191724` | | `ocean_dark` (default) | `#2b303b` | | `inspired_github` | `#ffffff` |
| `tokyo_night` | `#1a1b26` | | `eighties_dark` | `#2d2d2d` | | | |
| `gruvbox_dark_hard` | `#1d2021` | | `nord` | `#2e3440` | | | |
| `catppuccin_mocha` | `#1e1e2e` | | `mocha_dark` | `#3b3228` | | | |
| `kanagawa` | `#1f1f28` | | `solarized_dark` | `#002b36` | | | |
| `monokai` | `#222222` | | | | | | |

The seven base16, InspiredGitHub and Solarized themes come with syntect; the others are TextMate
themes copied unchanged from their projects, listed with their licenses in
`../src/driftly/annotations/themes/LICENSES.md`.

Boards are JSON files in `$XDG_DATA_HOME/driftly/boards`. A file this version cannot read is
renamed to `NAME.json.unreadable-TIMESTAMP`, never overwritten.

## Limits

- Needs the driftwm fork; on stock driftwm the daemon exits and says so.
- A single-window capture (`driftwm msg screenshot window`, an OBS window source) does not include
  marks; whole-screen capture does.
- Nothing is drawn on an output showing a fullscreen window, or for a mark attached to a pinned
  window.
- Typing covers what the US layout produces; there is no compose key or input method.
- A note is as wide as its longest line; there is no wrapping and no manual resize.
- A note's Markdown shows tables and images as source, and links do not react to clicks.
- Code is colored with syntect's bundled syntaxes; TypeScript, TOML, Kotlin and Swift are not among
  them. The eighteen bundled themes are the only choices; there is no theme file of your own.
- Only tested on one output at scale 1.
