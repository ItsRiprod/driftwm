# driftly: product spec

driftly puts notes, arrows, shapes and highlights around real application windows on the
driftwm infinite canvas, for recording coding tutorials. It is the native successor of the Python
driftmark: drawing and interaction inside a driftwm fork, everything else in a Rust daemon
(architecture option B, see `architecture.md`).

The Python version at `~/Documents/Claude/driftmark` is the behavioral reference. Where this
spec says "as today", read its README and tests. That folder may no longer exist.

## User

One presenter, keyboard first, recording at 1080p from a 3840x2160 monitor at output scale 1
(plus a 1920x1080 monitor). Every action is a key binding. The pointer only says where.

## Decision log

| Decision | Source |
|---|---|
| Architecture option B: Rust daemon plus an annotation layer inside a driftwm fork | user |
| Keep all three arrow routes: straight, elbow, curve | user |
| Remove the toolbar; the menu's Hotkeys tab (`mod+slash`) is the fallback for forgotten keys | user |
| Connectors default to the `below` layer | user |
| Whiteboard mode (`mod+alt+space`, `driftly mode toggle\|on\|off`): while it is on and no note is typed in and no menu is open, a key without Super never reaches the focused app; it runs its whiteboard command or is swallowed. Outside the mode no unmodified key acts on the selection | user |
| Remove reveal animations (they played on step changes, and steps are gone) | user |
| Arrows coming back when a window reopens is not required | user |
| The menu's Hotkeys tab (`mod+slash`) is the primary "I forgot the key" fallback | proposed, user agreed |
| Nine palette colors on number keys, hex accepted anywhere | proposed, user agreed |
| Cuts and trims listed under "Removed" | proposed, not objected to |
| The driftwm fork may stay a fork permanently | user |
| Remove badges (numbered marks; a frame's number badge is a different thing) | user |
| Notes default to the `below` layer | user |
| No input-method or compose-key text input in notes | user |
| Whiteboard actions are mode keys: the old `mod+alt` chord without `mod+alt` (`n` note, `b` box, `f` frame, `1` to `9` pen colors, `ctrl+1` to `4` widths, `space` actions, `?` the mode's keys, and so on), a built-in table that `whiteboard.keys` overrides key by key. Outside the mode only `mod+alt+space`, `mod+alt+n`, `mod+alt+shift+n` and `mod+alt+f` stay bound, and a note or frame made with them leaves you at the desktop, not in the mode. The color picker bind is personal and lives in the user's own config | user |
| Remove lesson steps (presenter mode) | user |
| Remove the spotlight | user |
| Select several in whiteboard mode: a plain left drag that starts on empty canvas is the marquee (shift adds), shift+click on an annotation adds or removes it; the old `mod+alt` drag and click are gone. A group is moved, not reshaped or scaled | user |
| Frames double as numbered desktops: a number 1 to 9 per frame, a jump moves only the focused monitor | user |
| Frame keys: `mod+1..9` go, `mod+shift+1..9` bring the window, `mod+ctrl+1..9` number the frame, `mod+ctrl+shift+1..9` number the view, `mod+ctrl+arrows` go to the neighboring frame, `mod+ctrl+shift+arrows` bring the window to the neighboring frame, `mod+shift+arrows` (driftwm's `move-to-snap`, unchanged bind) swap a tiled window with its neighbor inside a frame or, with none that way, slot it in on that side, driftwm's `fit-window-snapped` action (bound by the user), the client maximize request and a title-bar double-click fill the frame with a tiled window and again go back, `mod+ctrl+Tab` next and previous, `mod+ctrl+c` fit the frame, `mod+ctrl+t` tile, `mod+ctrl+z` / `mod+ctrl+shift+z` undo and redo the last tiling command, `mod+ctrl+s` save, `mod+ctrl+Return` launch the placeholders, `mod+ctrl+space` the menu; `mod+alt+arrows` are unbound (driftwm's `send-to-output` default stays off); `mod+0` stays zoom reset | user |
| The scratchpad is a titled frame on the key the Hyprland setup uses; there is no minimize. The test frame key is personal and lives in the user's own config, not in `driftly.frames` | user |
| Plain and sticky notes are always Markdown; there is no switch and no separate style | user |
| Markdown shows its source only on the line being typed, and is formatted everywhere else | user |
| Markdown formatting styles and hides the characters that are typed; checkboxes and bullets are drawn over their characters off the typed line, and a fenced block sits on a dark panel with its fence lines hidden | user |
| A fenced block in a plain or sticky note is the only code block; there is no code note and no language label, the coloring shows the language and the fence line shows it while typed | user |
| The code panel and its colors come from one named theme, `whiteboard.code_theme`, chosen from the bundled themes: syntect's seven and eleven TextMate themes with near-black to mid-dark panels, copied with their licenses (base16-ocean.dark by default); the panel color is not set on its own, so the colors always suit the panel | user |
| In a fenced block Enter keeps the line's indent and Enter on a line of only indent clears it; Tab indents to the next stop (the selected lines, if several), Shift+Tab takes one level back, Backspace in the indent steps back to the last stop; Enter at the end of an unclosed fence closes it | user |
| A click on a drawn checkbox toggles it without selecting the note; while typing it toggles in the text being typed | user |
| A `-` line under text is a list or rule being typed, never a heading | user |
| Enter continues a list or quote; on an empty item it moves the item out a level or ends the list; numbered items after it are renumbered; Shift+Enter adds a line inside the item; Tab and Shift+Tab nest and unnest items | user |
| `__text__` underlines, as in Discord, instead of the bold standard Markdown gives it; `**text**` is the only bold | user |
| Frames tile like Hyprland: a new window halves the focused one, a closed one gives its space back; more than half inside counts as inside | user |
| The pointer follows keyboard focus and a window the layout moves | user |
| Saved frames: a frame saved with its marks and windows, pasted anywhere with each window as a dormant placeholder that starts its app on Enter | user |
| Saved frames do not restore what an app had open, and use the app's own `.desktop` launch command | user |
| One menu with two tabs, Frames (`mod+ctrl+space`) and Hotkeys (`mod+slash`); Enter is its only key, with no hints and no other actions; boards are command-line only | user |
| One word for the concept: "frame" (numbered desktops) and "saved frame" (the copy in a file); `driftly frame` replaces `space` and `session`, and `driftly.frames` replaces `driftly.spaces` | user |
| A saved frame is named by its frame's title; saving replaces the saved frame of that title without asking, and an untitled frame is titled in place first | user |
| The Frames tab shows only number and title, and a saved frame whose title is on the board shows once, as that frame | user |
| The Hotkeys tab drops Ghostty, matches words literally, keeps the grouped order and collapses keys that differ by a digit 1 to 9 | user |
| A bound command that fails says why in the chip at the top of the screen (`--notify`), so no notification daemon is needed; a desktop notification is only the fallback when driftwm cannot show the chip | user |
| A bound program that is not installed says so in the chip ("rofi is not installed"), shown by the compositor itself, so it works without the daemon; the command still runs | user |
| The project is named driftly (it was driftmark native) | user |
| Frame tiling runs inside the compositor, on its open and close events; the daemon only names the frame and the window | user |
| One Lua config, `~/.config/driftly/driftly.lua`, for the compositor and the daemon, shaped after Hyprland's Lua config; no TOML at runtime | user |
| An actions menu for annotations: a right-click on an annotation (selecting it unless it is already selected) or `space` in whiteboard mode (beside the selection; with nothing selected, click one first) opens a compact panel of rows, each an existing driftly command that fits the selection with the mode key that runs it on the right, choices inline with the current one marked; pointer or arrows and Enter choose, Escape or a click outside closes; the CLI command is `driftly actions` | user |
| `set --style plain\|sticky` switches a note between plain text and a sticky card; `--width` skips notes, which draw no line | user |
| A note may have a wrap width, set by its right handle or `--wrap`: it is then exactly that wide and its long lines wrap at words; the rows after the first of a list item or quote hang under its text, and code wraps too, under its own indent; a hanging line's first row may break up to one indent early | user |
| A note may have a height cap, set by its bottom handle or `--max-height`: a taller note is cut there, typed into or not, fading at the top when there is more above and at the bottom when there is more below, and its bounds (hits, arrow ends, selection) are what is drawn; a cap larger than the text is kept; `auto` shows all of it up to 4000, then scrolls | user |
| A selected note shows right, bottom and corner handles; double-clicking a handle returns what it sets to auto, as `--wrap auto` and `--max-height auto` do | user |
| A plain or sticky note can be linked to an existing Markdown file (`note --file`, `link PATH`, or the actions menu's Link to file..., a desktop-portal file dialog); the board keeps a copy of the text so the note shows when the file cannot be reached; there is no new linked note and no converting a note into a file (a run block's `file:` output note is the one note that makes its file) | user |
| Linked files are not watched; a linked note is read at board load, saved-frame paste, a click or selection, before typing, from Reload and `driftly refresh`, and only when its time or size changed; all file work runs off the board thread | user |
| Last save wins: no conflict detection; typing, undo, redo and checkbox clicks write the file; notes linked to one file stay identical | user |
| A read that changes text is one undo step (one for several notes read together), an unchanged read records nothing; the reads at load and paste rewrite the history's copy instead of adding a step | user |
| A linked note holds up to 64 KiB of text (65536 characters); keystrokes stay fast because only the window of a capped note is drawn and only the changed lines and code blocks are styled again | user |
| A capped note scrolls while typed in, keeping the cursor two rows inside, with Page Up and Page Down; the wheel and trackpad scroll only the note being typed in, with the pointer over it and no modifier, and pan or zoom the canvas everywhere else; the scroll stays after typing ends, is not saved, and a note scrolled to its end stays there as its text grows | user |
| A missing or unreadable linked file keeps the note's text, dims the note and shows a red chip with the file's name; a linked note shows its chip only while selected; a vanished file is never recreated, the text stays unsaved | user |
| Emptying a linked note keeps the note and empties the file | user |
| Double-clicking a note and clicking a checkbox go through the daemon for every note | user |
| A linked note's menu adds Reload, Open file, Show in folder and Open terminal here (`whiteboard.terminal.cmd`, no default; hidden while unset) | user |
| `note --file` starts with `whiteboard.defaults.file_note_wrap` 560 and `file_note_max_height` 700 (about 30 lines at size m); 0 turns either off | user |
| Unlink keeps the note's text and stops syncing; the file is untouched (`driftly unlink`, the menu's Unlink file) | user |
| Leading YAML frontmatter is hidden and shown as source only while the cursor is in it; GFM callouts show their kind in color | user |
| A code block runs only when its fence opts in with `run` after the language (`LANG run [term] [confirm] [> TARGET \| >> TARGET]`); without it a code block is unchanged | user |
| A run block's button is ▶ while idle and ■ while running, and after a run it is tinted green for exit code 0 and red otherwise, until the next run (not saved); run results are never desktop notifications | user |
| `>` replaces and `>>` appends; the target is `temp`, a scratch note with no file tied to its block only in memory; `temp:NAME`, a scratch note with no file titled `# NAME`; `note:NAME`, a note with no file titled `# NAME`; `file:NAME`, a linked note backed by a Markdown file (a name or path, `~` expanded, a relative one starting in the source note's file folder, else `whiteboard.output_dir`, `.md` added when missing), titled with the file's stem and reused when a note is already linked to that file; or `path:PATH`, a file that gets the raw output and no note. A stopped run deletes its `temp` or `temp:NAME` note, never a `note:` one. `[[name]]` and the bare path are gone, with no alias, and any other word is a fence error | user |
| A NAME or PATH is one word or double-quoted (spaces allowed, no `"` inside, no escapes) | user |
| `temp:` and `note:` share one namespace per board: the target is the note with no file whose first line is exactly `# NAME` (trailing whitespace ignored, lowest id when several), so two blocks naming it share it and it is found again after a board switch or a daemon restart | user |
| A named target keeps `# NAME` as its first line, outside trimming: `>` replaces everything below it, `>>` trims the oldest entries below it, the cap counts it, and a target whose text lacks it gets it on top; an unnamed `temp` has no title | user |
| A note a run makes goes in a column right of the source note, its top level with the source's, moved below every shown annotation its reserved rect (the `note --file` wrap and cap, else the source's size) overlaps, except arrows and anything enclosing the source note; an earlier note that later grows into it is accepted | user |
| A note a run makes takes the source note's style, color and text size, its arrow the source's color; an existing target keeps its own look | user |
| Run output written into a note records no undo step; the note's history takes the final output once the run ends | user |
| Opening another board or stopping the daemon stops every run, and its output note's entry ends as stopped | user |
| `confirm` makes starting a block two clicks within 3 s, the first showing the button armed; the menu and `driftly run --yes` count as confirmed | user |
| `term` runs a block in a terminal and cannot have a target; `whiteboard.terminal` becomes `{ cmd = {...}, exec = {...} }`: `cmd` alone for Open terminal here, `cmd` plus `exec` to run a block; the old flat list is not read | user |
| `Return` in whiteboard mode (`driftly run`) runs the selected note's run block; while typing in a note `Ctrl+Return` runs the block the cursor is in, from the typed text, with typing going on (outside a run block it ends typing, as before); a button clicked while typing in its note runs that block as typed | user |
| Run buttons work while annotations are locked; only the buttons do | user |
| A linked note is read before it runs, and a read that changed it drops the click, as for a checkbox | user |
| `Escape` in whiteboard mode steps back one level: typing ends, else the armed tool or pick is cancelled, else the selection is cleared, else the mode ends; `mod+alt+space` ends the mode from any level and drops an armed tool | user |
| Whiteboard mode ends by itself when a new window opens | user |
| While whiteboard mode is on, the chip at the top of every screen stays up and reads the mode, the armed tool, the pen color and width, and `locked` / `hidden`; there is no marker for lock or hide outside the mode and no bar integration. The compositor ends the mode itself when the daemon goes away, and Escape always gets out without it | user |
| The frame key is one flow: a drag draws the frame, a click on a window frames that window (padded by `frame_padding`) and ends at once; that frame does not follow the window | user |
| An output note stays scrolled to its end while a run writes into it; reading back through it means typing into the note. Typing that changes nothing lets the output go on; a change keeps the typed text, and the run goes on without writing into that note | user |
| A run follows its block: editing the block's code keeps it running, adding or removing other blocks keeps it and its result on that block's button, and removing the block stops it | user |
| "The current frame" is the frame the view is in, else the nearest frame at least partly in view, else none; with none, `frame tile`, `frame go here` and `frame launch` do nothing and say "No frame in view" (`frame send` is exempt: it names its frame) | user |
| A refusal the compositor shows on screen (a chip at the top of the screen for about 2.5 s, no notification daemon) is not an error: the CLI prints `{"cancelled": true, "notice": ...}`, exits 0 and `--notify` sends nothing | user |
| Layout undo and redo (`driftly frame undo` / `redo`) live in the compositor, apart from board undo: 20 steps of `frame send`, `frame tile`, swaps, slot-ins, drops onto a tiled window and frame reshapes; a window moved or closed since is skipped; undoing `send --follow` also takes the view back; opening, closing, other hand moves and hand resizes are not steps; nothing survives a restart, and fit or fill state a tiling move cleared does not come back | user |
| `frame move` (the restack) and its `mod+alt+arrows` keys are removed | user |
| `move-to-snap` on a tiled window in a frame swaps it with the tiled neighbor on that side sharing the longest edge (one layout-undo step); with no neighbor it slots in on that side (below); when a minimum size does not fit the other's place nothing moves and a notice says so; never-tiled windows and windows outside a frame keep driftwm's move | user |
| Slot-in: with no neighbor on that side the window takes that whole side of the frame's tile area, full extent on the other axis, half of it with exactly one other tiled window in the frame and a third with more; the others squeeze into the rest keeping their arrangement (a window that had a cell in a tidy layout leaves a hole that reflows first, then the others map linearly into the rest, gap kept); others that overlap each other or stick out of the tile area are gridded into the rest as `frame tile` does; others already tidy in the rest stay, so a second press changes nothing; a loose window (overlapping others or dropped there) slots in the same way; alone in the frame nothing happens; a minimum size that does not fit refuses with a notice and moves nothing; a press that changes nothing is no undo step; one layout-undo step; the window's `partners` entries are dropped | user |
| A tiled window that leaves its frame by closing while fullscreen, by a keyboard move or by a drag leaves a hole that reflows like a close | user |
| The first window opened with the pointer in a frame holding no tiled window fills the frame's tile area, capped at the active monitor's size at zoom 1 and centered when capped | user |
| driftwm's fit actions, the client maximize request and a title-bar double-click on a tiled window in a frame fill the frame instead of the monitor: the window grows to the frame's tile area and is raised, neighbors, camera and zoom stay; the same action again restores its cell. Never-tiled windows and windows outside a frame keep driftwm's fit | user |
| The fill ends, restoring the cell, before any layout change in its frame (a tiled window opening or closing there, swap, send, grid, undo, redo) and at the end of a hand move of the filled window that moved it (dropped outside the frame: its cell reflows as a hole and it keeps its size); a hand resize ends it in place, as driftwm drops a fit when a resize starts | user |
| A filled window tells its client it is maximized, as driftwm's fit does, so the maximize button toggles; it is not a layout-undo step; one that closes leaves its cell as the hole; a session saved while it is filled saves its cell | user |
| Resizing a tiled window in a frame (border drag by mouse, touch or gesture, `grow-window` / `shrink-window`, `msg resize`) moves the shared edge: every tiled window along that edge, also those bordering it only partly and those lined up with them, shrinks or grows by the same amount on every pointer step; a corner moves both edges; it is not a layout-undo step | user |
| A neighbor's minimum (and maximum) size stops a shared edge, and the resized window never ends past it; the frame does not stop a shared edge; `msg resize` keeps the center where it can and gives the growth one side cannot take to the other | user |
| A neighbor is told a new size only when its size changes, through the same configure the resized window gets; inside a frame the border drag does not snap and driftwm's cluster resize leaves that frame's tiled windows alone | user |
| An edge of a tiled window with no tiled neighbor across it moves freely in every resize path (border drag, grow/shrink, `msg resize`), inward or past the frame; a hand resize of a filled window ends the fill in place and resizes it; a neighbor moves only the edges the resize moves | user |
| A fill counts only while its frame still exists with the same tile area and the window still sits on it; a deleted, moved or reshaped frame ends it where it is: the window keeps its size, the client is told it is no longer maximized, and a session save writes the real rect | user |
| Layout undo and redo drop a step that would put no window back and try the next older one, showing "Nothing to undo" / "Nothing to redo" when none does; a `partners` entry comes back only when the windows it names were put back (or were not moved by the step) | user |
| Starting a pick clears the notice, so it does not come back when the pick ends | user |
| Dropping a single window with the mouse while `auto_tile` is on over another tiled window in a frame gives it the half of that window on the side nearest the pointer (left, right, top or bottom); the target keeps the other half, the two become partners as in an opening split, the dropped window's old cell reflows as a hole, a fill in that frame ends first, and it is one layout-undo step that puts the dropped window back in its old cell. A minimum size that does not fit either half refuses with a notice before anything moves, and the drop stays a plain move. A cluster drag, a touch drag, a drop over no tiled window and auto tiling off keep the old behavior | user |
| Reshaping a frame (a corner drag's end, or a patch from the daemon that changes its size) maps its own tiled windows (not those of a smaller frame inside it), when they were a tidy layout (inside its tile area, no overlap), linearly from the old tile area to the new one, gap kept, as one layout-undo step; a minimum size that does not fit leaves them alone with a notice. A frame that only moves and a whole-board replace (`set`, which a board switch now sends) reshape nothing, so a frame on another board that shares an id never moves windows; a drag by the title tab or the border carries the windows inside without reshaping them (see the title-tab row) | user |
| The session script sets `PATH` itself (the build, the build's `extras/bin`, `~/.local/bin`, then what `/bin/sh -l` gives), so the login shell does not matter | user |
| Before starting, the session runs `driftwm --version` on `dist/current`; when it cannot start (a missing shared library), the newest older build that can is started instead and a one-line message goes to `$XDG_RUNTIME_DIR/driftly/session-message` for the compositor to show | user |
| A missing, dangling or non-executable `dist/current` takes the same fallback; with no build that starts the session stops with a message, never retrying | user |
| The session message shows for 12 seconds (`notice` takes an optional `seconds`, 1 to 60) and the daemon deletes the file once it is shown | user |
| The daemon places the welcome notes by itself only when no board and no welcome copies exist, so at most once per user; a welcome that cannot be placed is a warning and the daemon keeps running | user |
| `driftly-look waybar` keeps a plain `config` (which waybar reads before `config.jsonc`) under a dated name, so the shipped `config.jsonc` takes effect | user |
| `driftly doctor` counts any installed or running polkit agent, and reports the lock key as doing nothing (with its fix) only when a bind runs `loginctl lock-session` and hypridle, hyprlock or a hypridle config is missing | user |
| `dev/rollback` points `dist/current` at the newest older build that starts and prints both stamps | user |
| driftly ships its own copies of the capture, power and clipboard scripts (`driftly-capture`, `driftly-power`, `driftly-clipboard`) in `extras/bin`, installed with each build and on the session `PATH`; the user's own scripts stay theirs | user |
| Look configs (waybar, rofi, mako, and hypridle plus hyprlock, without which the lock key does nothing) ship in `extras/look` and are copied into place only by a welcome-note button, which keeps an existing file under a dated name first | user |
| The starter config binds the desktop keys of the user's own config (launcher, lock, clipboard, window switcher, power menu, bar, notifications, Wi-Fi, screenshots and recording), opens foot on `Super+Return`, and starts mako, a polkit agent, waybar, cliphist, hypridle and swayosd only when each is installed; no 1Password, file manager, Bluetooth or emoji keys | user |
| The starter config reads its background from `$XDG_CONFIG_HOME/driftly/wallpaper` (one line: a `.glsl` path is a shader, anything else a wallpaper image) when the file exists; no welcome button ever edits `driftly.lua` | user |
| Welcome notes for newcomers (start here, keys, packages, look, wallpaper, monitors, terminal) ship in `extras/welcome`, with run buttons; anything needing `sudo` is a `term confirm` block | user |
| Any change to a filled window's place or size other than the fill toggles (`msg move`, `msg resize`, driftwm's `fill-window`, keyboard steps, a resize) forgets its cell, so the next fill starts from where it is; a maximized state `msg move` leaves behind is cleared by the restore button, the next fill or the next layout change in that frame | user |
| Cancelling a tool or a pick (Escape, a right click, another tool key, the mode ending) is silent: the CLI prints `{"cancelled": true}`, exits 0 and `--notify` sends nothing | user |
| An arrow end dropped inside a frame's interior is a free canvas point; an end attaches to a frame only on its border or title tab. Arrows already attached stay attached | user |
| Color and width keys (and `driftly pen`) change only the pen while a tool is armed, only the selection when no tool is armed and something is selected (the pen stays), and the pen when neither; `0` (`pen --reset`) always resets the pen | user |
| In whiteboard mode a tool key keeps its tool armed until Escape, `s`, another tool key or the mode ends, and an item made while armed is not left selected; outside the mode a tool (and every chord) is one-shot and selects what it made | user |
| Double-clicking a note, title or label to type puts the cursor at the clicked character | user |
| While typing, Ctrl+Z and Ctrl+Shift+Z undo and redo the typed text (a run of typed word characters is one step), apart from board undo | user |
| Dragging a frame by its title tab carries the windows more than half inside it (by its outline) and the annotations inside it; Alt held at the press moves the frame alone. Tiled windows keep their layout and `partners`, a fill moves with its frame and stays; one board undo puts the frame and the windows back. A border drag now carries too (see the border row below) | user |
| A filled frame takes pointer presses only on its border and title tab; a press anywhere else in it goes to what is under it | user |
| A plain drag on a frame's border carries its contents exactly like a title-tab drag (an untitled frame too); `Alt` held at the press, on the tab or the border, moves the frame alone even when a window lies under the pointer, ahead of the app under the pointer; elsewhere `Alt`+drag belongs to that app, since the window buttons are on `Super+Alt`. Corner handles keep reshaping | user |
| Frames never follow windows: `mark frame --around` and the re-fit around moved windows are gone; `mod+alt+f` then a click on a window draws a plain frame around it. A board saved with a following frame loads it as a plain frame at its saved rect | user |
| The pointer shows what a press would do: a grab hand over a draggable annotation, a resize arrow over a handle, a text cursor over the text being typed in | user |
| `t` (and a double-click) on a selected box or ellipse types a label on it, shown in its middle, through the same path as frame titles and arrow labels; `driftly label` sets it | user |
| `Ctrl+C` / `Ctrl+V` in the mode copy the selection and paste it at the pointer (`driftly copy`, `driftly paste`): the paste keeps the group's layout centered on the pointer, joins arrows between pasted items as `dup` does, and an arrow end on something not copied becomes a free point where it was; over a window, notes and marks attach to it. The copy is kept by the daemon across board switches and leaves the system clipboard alone | user |
| `Ctrl+V` pastes the system clipboard's text as a new note at the pointer when that text arrived after the last annotation copy (whichever happened last wins; with no copy, the clipboard text); the compositor tells the daemon when the clipboard gets new text, and reads it itself | user |
| `/` in the mode opens the menu's Notes tab: the board's notes by first line; choosing one selects it and moves the view to it | user |
| When the session script left its fallback message, the daemon shows it in the chip at start | user |
| A key bound to `quit` (`Super+Ctrl+Shift+Q`) first shows "Press again to log out"; a second press within 3 s quits. It asks only while the driftly daemon is connected, so a plain driftwm, or a session whose daemon died, quits at once as upstream's docs promise. `driftwm msg action quit` (the power menu's log out, which confirms in rofi) is not asked | user |
| `driftly welcome` copies the shipped welcome notes into `$XDG_DATA_HOME/driftly/welcome/` (only those not there yet, so ticks stay) and places them as linked notes in a frame titled "Welcome" at home, leaving out notes already on the board and reusing that frame; the daemon does it by itself at its first start, when no board exists yet, so an existing user sees no change | user |
| `driftly doctor` lists what the desktop lacks with the exact fix for each (a pacman command, a welcome note to open, or logging in to the driftly session): bound programs missing from the live binds (and the programs the helper scripts call), the GTK and wlr portals, the polkit agent, a notification daemon, X11 support and a hypridle config. It needs no sudo, changes nothing and exits 1 when something is missing. It is a different command from the window-rule `doctor` that was removed | user |
| `driftly monitors` prints one `dl.monitor{...}` line per connected monitor with its current mode (`preferred` when it is the monitor's own choice), position and scale, so pasting the lines keeps the layout as it is | user |
| `driftly window size WxH\|720p\|1080p\|square\|vertical` gives the focused window that content size (the app's own surface, without the compositor's title bar and border, so a recording of it at zoom 1 is that many pixels), sets the focused output's zoom to 1 and centers the window, in one command. Presets: 720p 1280x720, 1080p 1920x1080, square 1080x1080, vertical 1080x1920. It goes through `msg resize`, so a tiled window's shared edges move as they do there; it is refused while the window is locked | user |
| `driftly window lock size\|ratio\|off` locks the focused window's size or aspect ratio until it closes (not saved); with no argument it prints the lock. A size lock refuses every compositor resize: border drag, grow and shrink, `msg resize`, fit, fill, `driftly window size` and the tiling paths; each refused attempt shows "Size locked" once in the chip. Moving is not resizing, so carry and send still move it | user |
| A ratio lock keeps the shape on border drags (upstream's `preserve_aspect_ratio` path), grow and shrink and `msg resize` (the other axis follows, centered); fit and fill are refused with "Ratio locked" | user |
| A locked window is not tiled, like a window placed by a rule: tiling skips it and it is no tiled neighbor's shared edge. Locking a tiled window takes it out of the layout and leaves it loose where it is, with no reflow; a filled one first goes back to its cell. Leaving fit or fill is not refused | user |
| Window size and lock have no keys: they are rows of the Hotkeys tab under Window, the lock rows showing the current lock | user |
| `driftly wallpaper PATH` writes the path to `$XDG_CONFIG_HOME/driftly/wallpaper` and reloads the config; without a path it opens the menu's Wallpaper tab: the shaders that come with driftly (upstream's still and moving ones, shipped in each build's `extras/wallpapers`) and "Choose a picture...", the portal file dialog | user |

## Features

### Annotation kinds

| Kind | Behavior |
|---|---|
| Note | Text, edited in place. Plain (text with a subtle per-line backing) or `--sticky` (opaque card, dark text, soft shadow). A plain or sticky note is Markdown: headings, bold (`**`), underline (`__`), italic, strikethrough, inline code, links and `[[wikilinks]]`, lists, task items (a checked one is struck through), quotes and fenced code are formatted, and their markers are hidden, except on the line the cursor is on while typing, which shows its source. A bullet is drawn as a dot and a task as a box (checked or not) in place of its `- [ ]`; numbers, `>` and `---` stay as typed, dimmed; a click on a box toggles it. Enter continues a list or quote, Shift+Enter adds a line inside a list item, Tab and Shift+Tab nest and unnest list items. A fenced block is a code block: monospace text on a dark rounded panel, colored for its language, its fence lines hidden off the typed line; inside it Enter keeps the indent, Tab and Shift+Tab indent and unindent, and Enter on an unclosed fence closes it. A fenced block whose fence says `run` is a run block: a ▶ button in its panel's corner runs its code in the background or in a terminal, optionally writing the output into a note or a file, and ■ stops it. Tables and images show as source; a click on a link to a Markdown file opens that file as a linked note beside it, and other links do nothing. Font sizes s, m, l, xl. As wide as its longest line unless given a wrap width (right handle or `--wrap`), at which it wraps, with list items, quotes and code hanging under their text; a height cap (bottom handle or `--max-height`, 4000 when auto) cuts a taller note with a fade at the edge that has more text, and the note scrolls: while typed in it follows the cursor, Page Up and Page Down move by its height, and the wheel or trackpad over it scrolls it; double-clicking a handle returns it to auto. Made over a window it attaches to that window. |
| Connector (arrow) | Ends anchor to a canvas point, a window, or another annotation, and follow them every frame. Routes straight, elbow, curve; each picks sides from the anchors' relative positions, and a below-layer connector takes a route that does not run under other windows (a straight one bends only when a window is in its way). Heads end or both. Dash solid or dashed. Optional label chip, placed on a visible segment, beside the line when too long. Not required to come back when its window reopens; it does anyway, because window ends use the same binding as attached marks. An end at a clear note attaches to its text extents. |
| Mark | One family replacing today's shapes and highlights: rectangle, ellipse, underline, freehand, frame, all made with `driftly mark KIND`. Optional fill. Frames carry a title tab; the frame key then a click on a window draws one around that window, which stays put when the window moves. A box or an ellipse can carry a label, a chip in its middle. |

Every annotation has a layer:

| Layer | Drawn | Default for |
|---|---|---|
| `below` | under all windows, with the canvas | notes, frames |
| `attached` | directly above the window it is attached to, covered by windows stacked above that window | marks started over a window |
| `above` | above all canvas windows, below pinned windows and bars | none by default; a key raises the selection |

Connectors default to `below`, which is why routing around windows stays.

Notes and marks can be attached to a window (move and resize with it) or free on the
canvas. Connectors follow their anchors. Today's separate `attach` feature becomes this layer
model.

### Colors and sizes

- Palette on `1` to `9` in whiteboard mode: white, yellow, orange, red, pink, purple, blue, teal, green. `0` resets
  the pen. Gray is the unkeyed frame default.
- Any color option accepts a palette name or `#rrggbb` / `#rrggbbaa`. The `whiteboard.palette`
  table in `driftly.lua` can rename, override or add palette entries.
- Role defaults: notes white, connectors blue, marks yellow, frames gray.
- Red and green differ for roughly 1 in 12 men: pair them with a label or a shape, never color alone.
- Widths s, m, l, xl on `ctrl+1` to `4` in whiteboard mode.
- The `driftly.whiteboard` module binds four keys on `mod+alt` (`space` the mode, `n` and `shift+n` notes, `f` a
  frame); every other whiteboard action is a mode key. driftwm's own `mod+alt` defaults are the four arrow keys (send
  the window to another output); `driftly.frames` unbinds them, so those keys do nothing.
- A global `scale` (`whiteboard.scale` in `driftly.lua` and `driftly scale VALUE`) multiplies every font, stroke and
  handle. A scale set with `driftly scale` is kept and wins over `whiteboard.scale`; switching boards does not
  store one. Recommended 1.5 on the 4K monitor.

### Creating

- `driftly note` creates a note at the pointer with keyboard focus, as today.
- Every interactive command uses a compositor pick session: the screen dims, the pointer becomes
  a crosshair, a hint says what to click next, the candidate under the pointer is outlined
  before it moves. Escape or right click cancels, silently. Works on any output, across outputs, at any zoom.
- Every command has a scriptable form with explicit coordinates and ids.
- The pen sets color, width and route for new annotations. A color or width key changes the pen while a tool
  is armed, else the selection when there is one (the pen stays), else the pen.
- In whiteboard mode a tool stays armed until Escape, `s`, another tool key or the mode ends; what it makes is not
  left selected. Outside the mode a tool is one-shot and selects what it made.

### Selecting and editing

- One selection of one or more annotations, independent of keyboard focus, owned by the daemon.
  Set by clicking, by `select ID...`, and on every create or duplicate (a duplicate selects the
  copies); cleared by `select none`, a plain click (no shift) on anything that is not an
  annotation, deleting it, locking, or selecting another. The click still reaches the window or
  canvas under it. Outside whiteboard mode, Escape is only taken while a pick is running or the
  actions menu is open.
- `mod+q` over an annotation deletes that annotation instead of closing the focused window, with
  the arrows attached to it, as one undo step. Away from annotations, or while they are locked
  or hidden, it closes the window as before.
- Several at once, in whiteboard mode: a plain drag that starts on empty canvas selects what lies
  fully inside the rectangle (shift adds to the selection), shift+click adds or removes one
  annotation. Windows are never selected. Dragging a member of the selection moves all of it as one undo step; a click on an
  annotation outside it selects just that one.
- One selected annotation shows its outline and reshape handles; several show one dashed outline
  around all of them and no handles. A group is moved, never reshaped or scaled.
- On a selection of several: `rm selected` deletes all of them and the arrows attached to any of
  them, `dup` copies all of them (an arrow between two copies joins the copies), `set` and the
  pen change every annotation an option fits and skip the rest (an option nothing fits is an
  error for `set`), `fit selected` fits all of them; `label` and `edit` refuse. Each is one undo
  step.
- The selection is changed only through whiteboard mode keys: color, width, head, route, dash,
  fill, layer, label, delete, and through the actions menu (a right-click on an annotation or
  `space` in the mode), whose rows run those same commands. Outside the mode no unmodified key
  acts on it, so a selected annotation never takes keys from the focused application; only while
  the actions menu is open do the arrows, Enter and Escape go to the menu.
- `set`, `label`, `dup`, `rm` (by ids, selection or click), `clear` (`shift+Delete` in the mode),
  `undo`, `redo` (a drag is one step, typing one step per stretch).
- Pointer: drag notes, reshape marks by their corners, size a note by its right, bottom and
  corner handles (a double-click on one returns it to auto), drag connector ends and drop them
  on a new anchor (inside a frame an end is a free point; it attaches to the frame only on its border
  or title tab), double-click a note, title or label to type into it at the clicked character.
  While typing, Ctrl+Z and Ctrl+Shift+Z undo and redo the typed text.
- The pointer shows a grab hand over what a press would drag, a resize arrow over a handle and a
  text cursor over the text being typed in.
- An untouched empty note is removed when it loses focus.
- A box or an ellipse takes a label: `t` or a double-click types it, shown as a chip in its middle.
- In whiteboard mode `Ctrl+C` copies the selection and `Ctrl+V` pastes it at the pointer, on any
  board, keeping its layout; when text was copied to the system clipboard after that, `Ctrl+V`
  makes a note with the text instead. `/` lists the board's notes by first line; choosing one
  selects it and moves the view there.

### Presenting

- Laser: a fading trail and glowing dot following the pointer, above everything.
- Lock (annotations ignore the pointer), hide (annotations not drawn), both per session.
- `fit board|selected|ID` moves the focused output's view to the annotations, a frame flush to
  its edges; nothing goes under the bars.

### Frames

A frame is a numbered desktop on the infinite canvas. Its number (1 to 9) shows on a small badge
at the frame's top right corner, apart from the title. Every frame counts for `next` and `prev`;
only numbered ones have number keys.

- At most one frame per number per board; giving a number to a frame takes it from the frame
  that had it. A copy of a numbered frame is unnumbered. Undo covers numbers. Old boards load
  unchanged.
- `frame number N` numbers the selected frame (or the id given), or with nothing selected the
  frame the view is in. `frame number N --view` saves the current view, position and zoom: a new
  frame "Frame N", or the frame still titled "Frame N" moved there, so a view page does not leave
  copies behind.
- `frame go N|TITLE` fits the focused monitor's view to the frame (zoom never above 1, nothing
  under the bars). Going again to the frame the view is showing returns to the view from before
  the jump. A number no frame has is an error that says how to make it.
- `frame go here|left|right|up|down`: the current frame (the frame the view is in, else the
  nearest frame at least partly in view), or the nearest frame in that direction from it. With no
  current frame `here` does nothing and the chip at the top of the screen says "No frame in view".
- `frame send N|TITLE|DIRECTION [--follow]` moves the focused window into the frame: half of the
  largest window there, or with none a free spot at its own size. A direction starts from the
  window's frame.
- Dragging a frame by its title tab or its border carries the windows more than half inside it
  and the annotations inside it; with Alt held at the press the frame moves alone, even over a
  window.
  Tiled windows keep their layout and a fill stays. One board undo (`z`) puts all of it back,
  except a window moved since, which stays. A filled frame takes presses only on its border and tab.
- `frame undo` and `frame redo` (`mod+ctrl+z`, `mod+ctrl+shift+z`) step back and forth through the
  last 20 changes `frame send`, `frame tile` and swaps made to where windows sit. A window moved or closed
  since is left alone; undoing a `send --follow` also returns the view. An empty stack says
  "Nothing to undo" or "Nothing to redo" on screen.
- Automatic tiling (`auto_tile`): a window opened while the pointer is over a window in a frame
  takes half of it, split across the longer side, and the view stays where it is; the first window
  opened in a frame holding no tiled window fills it, at most the monitor's size at zoom 1 and
  centered. When a window leaves a frame (closed, fullscreen or not, sent, moved by keyboard or
  dragged out), the windows that exactly border one of its sides grow into the hole, the one it
  was split from first. Dialogs, widgets, placeholders, pinned and fullscreen windows and windows
  whose rule sets a `position` are left alone.
- `move-to-snap` (`mod+shift+arrows`) on a tiled window in a frame swaps it with its neighbor on
  that side (the longest shared edge). Without one the window slots in on that side: it takes the
  whole side of the frame's inside (half with one other window, a third with more) and the others
  squeeze into the rest, keeping their arrangement, or are gridded there when they overlapped. Alone
  in the frame nothing happens; a minimum size that does not fit refuses with a notice.
- Dropping a window with the mouse over another tiled window in a frame (`auto_tile` on, one
  window, not a cluster) gives it the half of that window on the side nearest the pointer; its old
  cell reflows as a hole, and `frame undo` takes it back.
- Reshaping a frame whose windows are tidy maps them onto its new inside, as one undo step.
- Fill the frame: driftwm's `fit-window-snapped` action (the user binds it to `Super+F`), the
  client maximize request and a title-bar double-click on a tiled window in a frame grow it to the
  frame's inside and raise it, leaving its neighbors, the view and the zoom alone; again restores
  its cell. Any layout change in that frame ends the fill first, and so does moving it by hand; a
  hand resize ends it where it is. A session saved meanwhile keeps the window in its cell.
- Resizing a tiled window in a frame (border drag, `grow-window` / `shrink-window`,
  `msg resize`) moves the shared edge: the tiled windows along it shrink or grow with it, live,
  so there is never a gap or an overlap; a neighbor's minimum size stops it. An edge with no
  neighbor moves freely, inward or past the frame, and a filled window resized by hand ends its fill
  where it is.
- `frame next|prev`, `frame send next|prev --follow`: numbered frames 1 to 9 first, then the
  others top to bottom, left to right, from the current frame, or from the first or last one when
  no frame is in view.
- `frame tile [N|TITLE]` arranges the windows more than half inside the frame (the current one by
  default) in an even grid inside it, once; fullscreen, pinned and widget windows are left alone.
- `--create` makes a frame with that title, the size of the view at zoom 1, beside everything on
  the canvas. The scratchpad uses it.
- driftwm bookmark N exists only while a frame is number N and follows its center, so the bar's
  workspace list shows the numbered frames and nothing else, and `active_bookmark` follows
  frames. Activating a workspace from the bar fits the view to its frame. Frame keys work with the
  board hidden or locked.

### Saved frames

A saved frame is a copy of a frame in a file: the frame, the annotations that lie fully inside
it, and the windows whose center is inside it. Its title is its
name.

- `frame save` (`mod+ctrl+s`) saves the selected frame, or the frame the view is in (or an id),
  under its title and replaces a saved frame with that title. An untitled frame starts typing its
  title, and the save happens when the typing ends; an empty title fails with a notification.
  `frame rename` retitles a saved frame (the file and the title inside it), `frame forget` deletes
  one; `frame list` shows them after the frames on the board, leaving out a saved frame whose
  title is on the board.
- `frame paste TITLE` shows an outline of the frame under the pointer; a click places it,
  Enter places it at the pointer, Escape or a right click cancels. `--at X,Y` places it without
  the pointer. Each saved window comes back as a placeholder, driftwm's dormant stand-in, at its
  place and size; marks that were on a window are on its placeholder. A window whose app has no
  usable `.desktop` entry is skipped and named. The paste is one undo step; undo also closes the
  placeholders still dormant, redo brings them back. The pasted frame keeps the title, so saving it
  updates the same saved frame.
- Enter on a placeholder (or a click on its name) starts the app in it, and its marks stay on the
  app's window. `frame launch` (`mod+ctrl+Return`) starts every placeholder in the current frame.
- Arrows are saved when both ends belong to the saved frame; an end on something left out becomes
  a free point where it was.
- Not restored: an app's own state (terminal directory, browser tabs, open files).

### Menu and fallbacks for forgotten keys

The actions menu (`driftly actions`, a right-click on an annotation) is not this menu: it is drawn
by the compositor beside the selection and lists only the commands that fit it.

- `driftly menu [frames|hotkeys|mode|notes|wallpaper]` opens rofi on that tab, Frames (`mod+ctrl+space`) and Hotkeys
  (`mod+slash`) among them, and nothing else from the global rofi setup. It runs `rofi-driftly` (on `PATH`,
  else `~/.local/bin`) and hands it its own path in `DRIFTLY`, so the menu calls the binary the
  session installed. Enter is the only key; there is no hint line.
- Frames lists the frames on the open board (number and title), then the saved frames whose title
  is not on the board. Enter on a frame goes there (named `item:ID`, so untitled frames and
  repeated titles work); Enter on a saved frame pastes it (the click-to-place pick starts once rofi
  has closed).
- Hotkeys lists every binding (from `driftly binds` and driftwm's defaults in
  `config.reference.toml`) with its key and category, matched literally and kept in its grouped
  order; Enter runs it. Keys that differ only by a digit 1 to 9 are one row, which Enter does not
  run, and neither do mouse drags and the menu keys. The two arrow-head actions that have no key
  are rows of their own, and so are the window size presets and the window locks (category
  Window; the lock rows show the focused window's lock).
- Notes (`/` in whiteboard mode, `driftly menu notes`) lists the open board's notes by first line,
  a heading without its `#`; Enter selects the note and moves the view to it.
- An empty tab says what to do, and every tab says so when the daemon is not running.
- rofi starts script modes detached (their parent is the user's systemd), so the menu passes
  rofi's process id to its actions in `DRIFTLY_ROFI_PID`; each action waits for that process to
  end before it runs.
- Wallpaper (`driftly wallpaper`) lists "Choose a picture..." and the shipped shaders, still ones
  first; Enter sets it.
- Every bound driftly command carries `--notify`: a failure also shows in the chip at the top of
  the screen, or with `notify-send -a driftly` when driftwm cannot show it.

### Boards

As today: named boards, autosave, reopen the last one, corrupt files quarantined, `board save`
refuses to overwrite without `--force`, `list` and `status` as JSON. Saved frames are stored and
quarantined the same way, in their own folder.

### First login and the desktop around driftly

- `dev/setup` installs foot with the build packages. The starter config opens it on `Super+Return`
  and sets `whiteboard.terminal` to it, binds the desktop keys (rofi launcher, lock, clipboard,
  window switcher, power menu, bar, notifications, Wi-Fi, screenshots and recording, volume and
  brightness), and starts mako, hyprpolkitagent, waybar, cliphist, hypridle and swayosd when each
  is installed. Its background comes from `$XDG_CONFIG_HOME/driftly/wallpaper` when that file
  exists.
- `dev/session` reads the system profile with `/bin/sh -l`, sets `PATH` itself, and starts the
  newest older build when `dist/current` cannot run, leaving a one-line message in
  `$XDG_RUNTIME_DIR/driftly/session-message`. `dev/rollback` points `dist/current` at the newest
  older build that runs.
- Every build carries `extras/`: `driftly-capture`, `driftly-power`, `driftly-clipboard` and
  `driftly-look` on the session `PATH`, the welcome notes, and the look configs (waybar, rofi, mako,
  hypridle, hyprlock) that only a welcome button copies into `~/.config`, keeping an existing file
  under a dated name, and upstream's shaders in `extras/wallpapers`.
- The first daemon start with no board places the welcome notes in a "Welcome" frame at home;
  `driftly welcome` places them again without duplicates. The session script's fallback message
  shows in the chip for 12 seconds at start and is then deleted.
- Safety: a failing bound command and a bound program that is not installed say so in the chip;
  the quit key asks for a second press within 3 s.
- `driftly doctor` lists what is missing with its fix, `driftly monitors` prints ready
  `dl.monitor` lines, `driftly wallpaper [PATH]` sets the background.
- `driftly window size` gives the focused window an exact content size at zoom 1, centered, for
  recordings; `driftly window lock size|ratio|off` keeps its size or shape from every compositor
  resize until it closes, and takes it out of tiling.

## Removed

| Removed | Why |
|---|---|
| Ink inside notes | freehand marks cover it |
| Boards, tools, rename and delete in the menu | the menu is two tabs with Enter only; boards and saved-frame upkeep are command-line |
| `connect` shorthand | duplicates `arrow` |
| Snapping and guide lines | complexity for little gain |
| `front` / `back` | layers replace manual stacking |
| Style copy and paste | the pen covers it |
| PNG export | whole-screen capture (grim, OBS) includes annotations; single-window capture does not |
| Badges | not needed |
| Lesson steps: step numbers on objects, `step` commands, authoring mode, saved step views, `fit step` | not needed |
| Spotlight | not needed |
| Toolbar | the menu's Hotkeys tab covers forgotten keys |
| Reveal animations | they played on step changes; steps are removed |
| Dot dash; start and none heads | rarely needed |
| Gray on a number key | nine keyed colors plus hex |
| `rescue` | annotations can sit above windows; nothing gets lost underneath |
| `doctor` window-rule checks | no window rule needed; `status` reports whether the compositor supports annotations (today's `driftly doctor` checks the desktop setup, a different command) |
| Separate highlight overlay | marks with layer `above` replace it |
| `frame move` (restack a frame around the focused window) and `mod+alt+arrows` | the user's decision |

## Out of scope

- Watching linked files for changes, turning a note into a new file, opening links to anything
  but Markdown files (web pages, other files), and anything specific to Obsidian.

- Restoring what an app had open in a saved frame (terminal working directory, browser tabs, editor
  files) and per-app launch commands; a placeholder runs the app's `.desktop` `Exec=` line.

- Input-method composition (Chinese, Japanese, Korean) and compose-key or dead-key sequences
  for accented letters in notes. Plain typing on the US layout, including all symbols, works.

- For run blocks: desktop notifications of run results; automatic triggers (timers, frame or
  board events); buttons that run another note's code; buttons as links; tabs in the actions
  menu; output shown under the block itself; image buttons.
