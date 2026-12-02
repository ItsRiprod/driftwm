# driftmark native

Marks around real application windows on the driftwm infinite canvas, for recording coding
tutorials. A Rust daemon owns the board; an annotation layer inside this driftwm fork draws it in
the same frame as the windows and handles the pointer.

Status: all four slices (marks, arrows, notes, recording tools) work end to end in the test
stack. The native version needs the fork as the compositor; see "The fork session". The stock
driftwm session still uses the Python version at `~/Documents/Claude/driftmark`.

## Layout

This folder lives inside the driftwm fork and is part of its cargo workspace. Paths in this file
are relative to this folder.

| Path | What |
|---|---|
| `crates/driftmark-core` | shapes, outlines, hit-testing, reshaping and the protocol; no compositor dependencies |
| `crates/driftmark` | the daemon and the `driftmark` command |
| `../src/annotations`, `../src/render/annotations.rs` | the annotation layer inside the compositor |
| `dev/` | the fork session, the installer, the scene tool and the suggested key bindings |
| `tests/integration` | end-to-end tests in the hidden test compositor |
| `docs/` | spec, architecture, spike notes |

## Build and test

```sh
nice -n 19 cargo build --release -j 8   # the compositor, the daemon and the command
tests/run                               # builds them, unit tests, end-to-end tests
dev/install                             # make the tested build the one the session uses
tests/run test_pointer                  # one end-to-end file
cargo test --bin driftwm annotations -- --include-ignored  # the compositor's in-process annotation tests
```

Cargo commands work from any folder of the repository. `dev/target-dir` prints the folder cargo
builds into; the tools read the binaries from its `release` folder.

The end-to-end tests use the test stack from the Python project, which is not in this repository.
They look for it in `driftmark/dev` three folders above this one; set `DRIFTMARK_STACK_HOME` to
that `dev` folder when it is somewhere else. The stack is a
headless nested compositor that never touches the live session. Its instances are named
`native-it` and `native-stock`; set `DRIFTMARK_IT_INSTANCE=NAME` to use `NAME-it` and
`NAME-stock` instead, so two runs at the same time do not stop each other's stack. The nested
driftwm runs with `mod_key = "alt"`, so there `mod+alt` is plain `alt`.

## Checking a change in a scene (agents: read this first)

`dev/scene` stages windows, marks and the camera in a nested stack (the same `Stack` and `Daemon`
the end-to-end tests use), runs steps against it and prints the result as text. Name your scene
with `DRIFTMARK_SCENE=NAME` or `--name NAME` so parallel callers do not collide; `up` refuses a
name that is taken. Run `dev/scene do --help` for every step.

1. Stage: `dev/scene up spec.toml` starts the stack, the daemon and the spec's windows, then
   prints the state.
2. Act: `dev/scene do 'place Editor -100 150' 'driftmark mark ellipse' 'drag 1100 600 1300 700'`.
   Each step waits for what it implies (the pointer, the window, the camera, the command), so
   never add a sleep; `wait TEXT` waits until TEXT shows up in the state. `{Title}` becomes that
   window's id. A pick runs on while later steps give it input. `--state` prints the state after.
3. Check: `dev/scene state` (`--json` for scripts). Positions, attachment, selection, mode and
   camera are all here; a screenshot is not needed for them.
4. Shoot only for pixels: `dev/scene shot after --compare before` prints the changed regions,
   `--crop X,Y,W,H --scale 3` cuts a detail to read instead of the full frame, and `dev/scene
   sheet` tiles every shot into one image. Shots go to `$TMPDIR/driftmark-scene-NAME`.
5. `dev/scene down` stops everything the scene started, also after a crash.

```toml
camera = [0, 0]
zoom = 1.0
config = """
[defaults]
auto_tile = false
"""
steps = [
  "driftmark mark rect --from 100,60 --to 300,0 --window {Editor}",
  "driftmark note --at -600,300 --text 'remember this'",
]

[[window]]
title = "Editor"
size = [520, 360]
color = "#1e2233"
at = [300, 0]
```

`config` is the daemon's config file, `steps` are `do` steps, and a window's `at` is its center.
After `dev/scene do 'place Editor -100 150'`, `state` prints:

```
camera 0,0 zoom 1, view -800,450 1600x900 on the canvas
board default, selection [2], mode idle, undo 2 redo 0
windows (id, title, center as place takes it, canvas rect, screen rect):
  w0 "Editor" center -100,150 canvas -360,330 520x360 screen 440,120 520x360 focused
items (id, kind, layer, color, canvas rect, screen rect):
  #1 rect on w0 #ffd60a canvas -302,212 204x64 screen 498,238 204x64
  #2 note below #ffffff canvas -600,300 137x33 screen 200,150 137x33 text "remember this" selected
```

A canvas rectangle is a top-left corner (Y up) plus size, as in `driftmark list`, and covers what
is drawn, stroke included. A screen rectangle is in output pixels (Y down), what `click`, `drag`
and `--crop` take.

## Commands

Coordinates are driftwm canvas coordinates: X grows to the right, Y grows upward. A rectangle in
`list` is its top-left corner plus width and height. An attached mark is listed relative to its
window's top-left corner, Y downward.

| Command | Does |
|---|---|
| `driftmark daemon` | run the daemon (one per display) |
| `driftmark menu` | the whiteboard menu in rofi (see "Menu") |
| `driftmark --notify COMMAND` | any command; a failure is also shown as a desktop notification (every key binding passes it) |
| `driftmark status` / `list` | state and the board as JSON |
| `driftmark mark rect\|ellipse\|underline\|freehand\|frame` | drag out a mark; with `--from X,Y --to X,Y` (or `--points "X,Y X,Y"` for freehand) no pointer is needed |
| `... --fill --color C --width W --title T` | fill, a palette name or `#rrggbb[aa]`, `s m l xl` or a number, a frame's title |
| `... --window ID` or `--layer below\|attached\|above` | where it sits; a mark dragged out over a window attaches to it |
| `driftmark mark frame --around [ID,ID]` | a frame that fits around windows and follows them; without ids click each window, then Enter |
| `driftmark note [--sticky]` | a note at the pointer, ready to type; Escape (or a click elsewhere) finishes, and a note left empty disappears |
| `driftmark note --at X,Y --text T [--size s\|m\|l\|xl] [--window ID]` | a note without the pointer |
| `driftmark code [--lang L]` | a code block at the pointer, ready to type: monospace text on a dark panel, colored for its language, with the language on a label above its right edge; takes the same `--at`, `--text`, `--size`, `--window`, `--color` (the label) and `--layer` as `note` |
| `driftmark edit [ID]` | type into a note, a frame's title or an arrow's label; double-clicking one does the same; refuses a selection of several |
| `driftmark arrow` | drag from the start to the end, or click the start and then the end; an end over a window or a shape attaches to it |
| `driftmark arrow --from END --to END` | an end is `X,Y`, `window:ID` or `item:ID` |
| `... --route straight\|elbow\|curve --heads end\|both --dashed --label T --layer below\|above` | a straight arrow bends around a window that is in its way; an arrow above the windows never does |
| `driftmark select [ID...\|none]` | select one or several; without an argument click an annotation |
| `driftmark rm [ID...\|selected]` | delete one or several, and the arrows attached to any of them, in one undo step; without an argument click an annotation |
| `driftmark set [ID] --color --width --fill --no-fill --layer` | change the selection or the named annotation; each option changes every selected annotation it fits and skips the rest, the reply says how many changed, and an option nothing fits is an error; `--layer attached` takes `--window ID` or a click on the window |
| `driftmark set [ID] --route --heads --dashed --solid` | an arrow's route, heads and line |
| `driftmark set [ID] --size S` | a note's text size |
| `driftmark set [ID] --lang [L]` | a code block's language; without a name rofi asks for it |
| `driftmark label TEXT [--id ID]` | a frame's title or an arrow's label, without typing in place; refuses a selection of several |
| `driftmark laser [on\|off]` | a red dot with a fading trail under the pointer |
| `driftmark lock` / `unlock` / `toggle lock` | annotations ignore the pointer; drawing commands still work and no longer dim the screen |
| `driftmark hide` / `show` / `toggle hide` | stop and resume drawing every annotation |
| `driftmark fit [board\|selected\|ID]` | move the focused output's view to show the board, the whole selection or one annotation (a frame flush to its edges), never under the bars; `whole` is false when driftwm cannot zoom out far enough |
| `driftmark space assign N [ID] [--view]` | make a frame space N (1 to 9): the id, or the selected frame, or with nothing selected the frame the view is in. `--view` numbers the current view instead (position and zoom): a new frame "Space N" around it, or the existing "Space N" frame moved to it. The frame that had N loses it; one undo step |
| `driftmark space unassign N` | take number N off its frame |
| `driftmark space go N\|NAME\|item:ID\|here\|next\|prev\|left\|right\|up\|down [--create]` | fit the focused output's view to the space. `item:ID` is the frame with that id; `here` is the frame the view is in, else the nearest; `left`, `right`, `up` and `down` are the nearest frame in that direction. Going again to a number or a title on screen returns to the view before; a number no frame has is an error |
| `driftmark space next` / `prev` | the next or previous space: numbers 1 to 9, then the other frames top to bottom, left to right |
| `driftmark space send N\|NAME\|next\|prev\|left\|right\|up\|down [--follow] [--create]` | move the focused window into the space: it takes half of the largest window there, or with none a free spot at its own size, and the windows it leaves grow into its place; `--follow` then goes there |
| `driftmark space move left\|right\|up\|down` | give the focused window the half of its frame on that side and stack the frame's other windows in the rest; again on the same side flips the rest between rows and columns. Outside any frame the screen is the frame |
| `driftmark space tile [N\|NAME]` | arrange the windows in the space (the current one by default) in an even grid inside the frame, once |
| `driftmark space list` | the spaces as JSON: `slot`, `id`, `title`, `rect`, the `windows` inside |
| `driftmark dup [ID]` | copy the selection (or the named annotation) offset down and right, in one undo step; an arrow between two copied annotations joins their copies; the copies become the selection |
| `driftmark undo`, `redo`, `clear` | `clear` deletes everything on the board in one undo step |
| `driftmark pen [--color C] [--width W] [--route R] [--reset]` | what new marks and arrows look like; also restyles every selected annotation the option fits (the route only arrows), and `restyled` says how many |
| `driftmark scale [VALUE]` | multiplier for strokes and titles (the board itself is stored unscaled) |
| `driftmark board list\|switch NAME\|new NAME\|save NAME [--force]\|delete NAME` | saved boards |
| `driftmark session save [ID] [--name NAME] [--force]` | save a frame as a session (the id, or the selected frame), named after its title unless `--name` is given; refuses to overwrite without `--force` |
| `driftmark session list` | the sessions as JSON: `name`, `size` (the frame), `marks`, `apps` (the saved windows' app ids) |
| `driftmark session paste NAME [--at X,Y]` | put a session on the canvas: an outline of its frame follows the pointer, a click puts it there and Enter puts it at the pointer; `--at` is the frame's top-left corner; one undo step; the pasted frame becomes the selection |
| `driftmark session launch [N\|NAME]` | start every placeholder in the space (the current one, as `space tile` finds it, by default) |
| `driftmark session rename OLD NEW` / `session delete NAME` | rename or delete a saved session |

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

In a code block Tab indents by four spaces (the selected lines, if any) and Shift+Tab takes one
level back; Enter keeps the indent of the line above. Its language is, in order: a first line like
` ```rust ` (taken off the text when typing ends), else a shebang such as `#!/usr/bin/env python3`
(kept), else what `--lang` or `set --lang` gave it, else the language last chosen with `--lang`,
`set --lang` or a fence (the pen keeps it; `pen --reset` forgets it). A name is any of the 75 or so
syntaxes bundled with syntect, by name or file extension (`rust`, `rs`, `python`, `py`, `java`,
`sh`); a name it does not know shows on the label and the code stays uncolored.

Arrows follow whatever their ends are attached to. Ends that share a side of a window or shape
are spread along it. Deleting a shape also deletes the arrows attached to it (one undo step
brings them all back). An arrow whose window is closed is hidden until a window with the same
app id and title is open again, the same as attached marks.
While a command waits for a click or drag the screen dims and a hint says what to do; Escape or a
right click cancels.

## Key bindings

`dev/bindings.toml` holds the suggested set for the `[keybindings]` table of the driftwm config,
all on `mod+alt`. Each line ends in a comment, which is what the `mod+slash` cheatsheet shows.
`dev/session-config` merges them into a copy of your own config for the fork session.

| Keys | Does |
|---|---|
| `mod+alt+space` | the whiteboard menu: tools, boards, spaces, sessions |
| `mod+alt+n` / `shift+n` | note / sticky note at the pointer |
| `mod+alt+t` | type into the selected note, title or label |
| `mod+alt+grave` / `shift+grave` | code block at the pointer / language of the selected code block (asked in rofi); grave is the backtick key, left of 1 |
| `mod+alt+b` / `o` / `u` / `m` / `f` | box / ellipse / underline / highlighter pen / frame |
| `mod+alt+shift+f` | frame around clicked windows |
| `mod+alt+a` / `e` / `r` | arrow: straight / right-angle / curved |
| whiteboard menu, Tools tab | heads on both ends / one end of the selected arrow (no key) |
| `mod+alt+minus` / `shift+minus` | dashed / solid line for the selected arrow |
| `mod+alt+s` / `mod+alt+Escape` | select by clicking / clear the selection |
| `mod+alt+c` | color picker (copies the hex color) |
| `mod+alt+d` | duplicate the selection |
| `mod+alt+Delete` / `BackSpace` | delete the selection / delete by clicking |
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

A bound command that fails says why in a desktop notification: `dev/session-config` adds
`--notify` to every `spawn driftmark` line.

## Menu

`mod+alt+space` (`driftmark menu`) opens a rofi window with four tabs; `ctrl+Tab` or a click on a
tab switches. It runs `rofi-driftmark` (from `PATH`, else `~/.local/bin`), which calls the same
`driftmark` binary the key ran. Each tab's top line shows its keys.

| Tab | Lists | Enter | Other keys |
|---|---|---|---|
| Tools | every `Whiteboard:`, `Recording:` and `Session:` binding of the config the session uses (`$DRIFTWM_CONFIG`), with its key | run it | |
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

Frames tile on their own (`auto_tile`, on by default). A window that opens while the focused
window is in a frame takes half of that window's space, split across its longer side, and the view
goes back to where it was. When a window in a frame closes or is sent away, the windows that
exactly border one of its sides grow into the hole; the window it was split from is preferred.
Dialogs (a window with a parent, or of a fixed size), widgets, placeholders, pinned and fullscreen
windows are never tiled.

Numbered frames are the bar's workspaces. The daemon owns driftwm bookmarks 1 to 9: bookmark N
exists while a frame is space N and sits at its center, so a bar's ext-workspace list (waybar's
`ext/workspaces`) shows one number per numbered frame and nothing else. Clicking a number in the
bar fits the view to that frame, as `space go N` does without the toggle. `dev/session-config`
drops bookmarks 1 to 9 from your config for the fork session.

`--create` makes a missing named space: a frame the size of the view at zoom 1, beside everything
on the canvas. The scratchpad is such a space; `go` toggles, which is what a Hyprland special
workspace does.

`dev/spaces.toml` holds the space keys. In the fork session they replace your config's bindings
for the same keys (your bookmark keys stay for stock driftwm):

| Keys | Does | Replaces in your config |
|---|---|---|
| `mod+1` ... `9` | go to frame N, again to go back | `go-to-bookmark N` |
| `mod+shift+1` ... `9` | bring the window to frame N | `move-to-bookmark N` |
| `mod+ctrl+1` ... `9` | make the selected frame, or the one in view, page N | nothing |
| `mod+ctrl+shift+1` ... `9` | make the current view page N | `set-bookmark N` |
| `mod+alt+arrows` | go to the frame in that direction | `none` |
| `mod+ctrl+arrows` | give the window that half of its frame and stack the rest | driftwm's pan |
| `mod+ctrl+shift+arrows` | bring the window to the frame in that direction | nothing |
| `mod+ctrl+Tab` / `mod+ctrl+shift+Tab` | next / previous frame in number order | nothing |
| `mod+ctrl+c` | fit the view to the current frame | the color picker, which the fork session has on `mod+alt+c` |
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
click its name, to start the app in it; `driftmark session launch` (`mod+alt+Return`) starts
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

Sessions are JSON files in `$XDG_DATA_HOME/driftmark-native/sessions`, handled like boards: a
file this version cannot read is moved aside.

## The fork session

The fork runs as its own login session next to stock driftwm, Hyprland and Plasma. Development
builds go to cargo's target folder; `dev/install` copies a tested pair of binaries to
`dist/TIMESTAMP` and points `dist/current` at it, which the session reads at login. A running
session keeps the binaries it started with.

```sh
dev/install     # after tests/run passes; takes effect at the next login
```

Install the session entry once, from this folder, and again whenever the repository moves (the
entry holds the full path of `dev/session`):

```sh
sed "s|@SESSION@|$PWD/dev/session|" dev/driftwm-fork.desktop | sudo install -Dm644 /dev/stdin /usr/share/wayland-sessions/driftwm-fork.desktop
```

The session needs a stock driftwm install as well: it uses that package's
`driftwm-shutdown.target` and reads `~/.config/driftwm/config.toml`, which must have a
`[keybindings]` table and an `autostart` list written over several lines, starting with the line
`autostart = [`.

Log out and pick "driftwm (driftmark fork)" at the login screen. `dev/session` then:

- writes a copy of `~/.config/driftwm/config.toml` to `$XDG_RUNTIME_DIR/driftwm-fork-config.toml`
  with the Python tool's lines removed and `dev/bindings.toml`, `dev/spaces.toml` and the native
  daemon added (`dev/session-config` does this; your own config file is not changed). A key in
  `dev/spaces.toml` replaces your binding for it; any other key bound twice, in any order of
  modifiers, stops the session from starting
- starts the fork with that config

Remove it with `sudo rm /usr/share/wayland-sessions/driftwm-fork.desktop`. The session exports
`DRIFTWM_CONFIG` pointing at that copy, so the `mod+slash` cheatsheet and the menu's Tools tab
list the keys the session really has.

## Configuration

`$XDG_CONFIG_HOME/driftmark-native/config.toml`. Every key is optional; a mistake is reported in
`status` under `warnings` and the built-in values are used.

```toml
scale = 1.5

[palette]
teal = "#40c8e0"

[widths]
xl = 12

[sizes]
xl = 40

[defaults]
mark = "yellow"
frame = "gray"
arrow = "blue"
note = "white"
sticky = "yellow"
code = "gray"
note_size = "m"
route = "straight"
width = "m"
highlighter_width = 18
highlighter_opacity = 0.45
title_size = 16
frame_padding = 32
space_gap = 12
auto_tile = true
```

Boards are JSON files in `$XDG_DATA_HOME/driftmark-native/boards`. A file this version cannot read is
renamed to `NAME.json.unreadable-TIMESTAMP`, never overwritten.

## Limits

- Needs the driftwm fork; on stock driftwm the daemon exits and says so.
- A single-window capture (`driftwm msg screenshot window`, an OBS window source) does not include
  marks; whole-screen capture does.
- Nothing is drawn on an output showing a fullscreen window, or for a mark attached to a pinned
  window.
- Typing covers what the US layout produces; there is no compose key or input method.
- A note is as wide as its longest line; there is no wrapping and no manual resize.
- Code is colored with syntect's bundled syntaxes and one dark theme (base16-ocean.dark); TypeScript,
  TOML, Kotlin and Swift are not among them.
- Only tested on one output at scale 1.
