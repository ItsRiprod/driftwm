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
| No unmodified keys act on the selection; every action is a `mod+alt` binding | user |
| Remove reveal animations (they played on step changes, and steps are gone) | user |
| Arrows coming back when a window reopens is not required | user |
| The menu's Hotkeys tab (`mod+slash`) is the primary "I forgot the key" fallback | proposed, user agreed |
| Six palette colors on number keys, hex accepted anywhere | proposed, user agreed |
| Cuts and trims listed under "Removed" | proposed, not objected to |
| The driftwm fork may stay a fork permanently | user |
| Remove badges (numbered marks; a frame's number badge is a different thing) | user |
| Notes default to the `below` layer | user |
| No input-method or compose-key text input in notes | user |
| Bindings on `mod+alt` (easier to press than `mod+ctrl`) | user |
| Remove lesson steps (presenter mode) | user |
| Remove the spotlight | user |
| Select several by `mod+alt` marquee and click; a group is moved, not reshaped or scaled | user |
| Frames double as numbered desktops: a number 1 to 9 per frame, a jump moves only the focused monitor | user |
| Frame keys: `mod+1..9` go, `mod+shift+1..9` bring the window, `mod+ctrl+1..9` number the frame, `mod+ctrl+shift+1..9` number the view, `mod+alt+arrows` go to the neighboring frame, `mod+ctrl+arrows` move the window within its frame, `mod+ctrl+shift+arrows` bring it to the neighboring frame, `mod+ctrl+Tab` next and previous, `mod+ctrl+c` fit the frame, `mod+ctrl+t` tile, `mod+ctrl+s` save, `mod+ctrl+Return` launch the placeholders, `mod+ctrl+space` the menu; `mod+0` stays zoom reset | user |
| The scratchpad and the test frame are titled frames on the keys the Hyprland setup uses; there is no minimize | user |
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
| A bound command that fails says why in a desktop notification (`--notify`) | user |
| The project is named driftly (it was driftmark native) | user |
| Frame tiling runs inside the compositor, on its open and close events; the daemon only names the frame and the window | user |
| One Lua config, `~/.config/driftly/driftly.lua`, for the compositor and the daemon, shaped after Hyprland's Lua config; no TOML at runtime | user |
| An actions menu for annotations: a right-click on an annotation (selecting it unless it is already selected) or `mod+alt+space` (beside the selection; with nothing selected, click one first) opens a compact panel of rows, each an existing driftly command that fits the selection, choices inline with the current one marked; pointer or arrows and Enter choose, Escape or a click outside closes; the CLI command is `driftly actions` | user |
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
| `Super+Alt+Return` (`driftly run`) runs the selected note's run block, and while typing the block the cursor is in, from the typed text, with typing going on; a button clicked while typing in its note runs that block as typed | user |
| Run buttons work while annotations are locked; only the buttons do | user |
| A linked note is read before it runs, and a read that changed it drops the click, as for a checkbox | user |
| An output note stays scrolled to its end while a run writes into it; reading back through it means typing into the note. Typing that changes nothing lets the output go on; a change keeps the typed text, and the run goes on without writing into that note | user |
| A run follows its block: editing the block's code keeps it running, adding or removing other blocks keeps it and its result on that block's button, and removing the block stops it | user |

## Features

### Annotation kinds

| Kind | Behavior |
|---|---|
| Note | Text, edited in place. Plain (text with a subtle per-line backing) or `--sticky` (opaque card, dark text, soft shadow). A plain or sticky note is Markdown: headings, bold (`**`), underline (`__`), italic, strikethrough, inline code, links and `[[wikilinks]]`, lists, task items (a checked one is struck through), quotes and fenced code are formatted, and their markers are hidden, except on the line the cursor is on while typing, which shows its source. A bullet is drawn as a dot and a task as a box (checked or not) in place of its `- [ ]`; numbers, `>` and `---` stay as typed, dimmed; a click on a box toggles it. Enter continues a list or quote, Shift+Enter adds a line inside a list item, Tab and Shift+Tab nest and unnest list items. A fenced block is a code block: monospace text on a dark rounded panel, colored for its language, its fence lines hidden off the typed line; inside it Enter keeps the indent, Tab and Shift+Tab indent and unindent, and Enter on an unclosed fence closes it. A fenced block whose fence says `run` is a run block: a ▶ button in its panel's corner runs its code in the background or in a terminal, optionally writing the output into a note or a file, and ■ stops it. Tables and images show as source; links are not clickable. Font sizes s, m, l, xl. As wide as its longest line unless given a wrap width (right handle or `--wrap`), at which it wraps, with list items, quotes and code hanging under their text; a height cap (bottom handle or `--max-height`, 4000 when auto) cuts a taller note with a fade at the edge that has more text, and the note scrolls: while typed in it follows the cursor, Page Up and Page Down move by its height, and the wheel or trackpad over it scrolls it; double-clicking a handle returns it to auto. Made over a window it attaches to that window. |
| Connector (arrow) | Ends anchor to a canvas point, a window, or another annotation, and follow them every frame. Routes straight, elbow, curve; each picks sides from the anchors' relative positions, and a below-layer connector takes a route that does not run under other windows (a straight one bends only when a window is in its way). Heads end or both. Dash solid or dashed. Optional label chip, placed on a visible segment, beside the line when too long. Not required to come back when its window reopens; it does anyway, because window ends use the same binding as attached marks. An end at a clear note attaches to its text extents. |
| Mark | One family replacing today's shapes and highlights: rectangle, ellipse, underline, freehand, frame, all made with `driftly mark KIND`. Optional fill. Frames carry a title tab and can be fitted around windows (`--around`), following them. |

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

- Palette on `mod+alt+1` to `9`: white, yellow, orange, red, pink, purple, blue, teal, green. `mod+alt+0` resets
  the pen. Gray is the unkeyed frame default.
- Any color option accepts a palette name or `#rrggbb` / `#rrggbbaa`. The `whiteboard.palette`
  table in `driftly.lua` can rename, override or add palette entries.
- Role defaults: notes white, connectors blue, marks yellow, frames gray.
- Red and green differ for roughly 1 in 12 men: pair them with a label or a shape, never color alone.
- Widths s, m, l, xl on `mod+ctrl+alt+1` to `4`.
- Every binding of the `driftly.whiteboard` module is on `mod+alt`. driftwm's own `mod+alt` defaults are the four arrow
  keys (send the window to another output); the set avoids them.
- A global `scale` (`whiteboard.scale` in `driftly.lua` and `driftly scale VALUE`) multiplies every font, stroke and
  handle. A scale set with `driftly scale` is kept and wins over `whiteboard.scale`; switching boards does not
  store one. Recommended 1.5 on the 4K monitor.

### Creating

- `driftly note` creates a note at the pointer with keyboard focus, as today.
- Every interactive command uses a compositor pick session: the screen dims, the pointer becomes
  a crosshair, a hint says what to click next, the candidate under the pointer is outlined
  before it moves. Escape or right click cancels. Works on any output, across outputs, at any zoom.
- Every command has a scriptable form with explicit coordinates and ids.
- The pen sets color, width and route for new annotations and restyles the selection.

### Selecting and editing

- One selection of one or more annotations, independent of keyboard focus, owned by the daemon.
  Set by clicking, by `select ID...`, and on every create or duplicate (a duplicate selects the
  copies); cleared by `select none`, a plain click (no shift) on anything that is not an
  annotation, deleting it, locking, or selecting another. The click still reaches the window or
  canvas under it. Escape is only taken while a pick is running or the actions menu is open.
- `mod+q` over an annotation deletes that annotation instead of closing the focused window, with
  the arrows attached to it, as one undo step. Away from annotations, or while they are locked
  or hidden, it closes the window as before.
- Several at once: `mod+alt`+drag selects what lies fully inside the rectangle (`mod+alt+shift`
  adds to the selection), `mod+alt`+click adds or removes one annotation. Windows are never
  selected. Dragging a member of the selection moves all of it as one undo step; a click on an
  annotation outside it selects just that one.
- One selected annotation shows its outline and reshape handles; several show one dashed outline
  around all of them and no handles. A group is moved, never reshaped or scaled.
- On a selection of several: `rm selected` deletes all of them and the arrows attached to any of
  them, `dup` copies all of them (an arrow between two copies joins the copies), `set` and the
  pen change every annotation an option fits and skip the rest (an option nothing fits is an
  error for `set`), `fit selected` fits all of them; `label` and `edit` refuse. Each is one undo
  step.
- The selection is changed only through commands bound on `mod+alt`: color, width, head, route,
  dash, fill, layer, label, delete, and through the actions menu (a right-click on an annotation
  or `mod+alt+space`), whose rows run those same commands. No unmodified key acts on it, so a
  selected annotation never takes keys from the focused application; only while the actions menu
  is open do the arrows, Enter and Escape go to the menu.
- `set`, `label`, `dup`, `rm` (by ids, selection or click), `clear` (`mod+alt+shift+Delete`),
  `undo`, `redo` (a drag is one step, typing one step per stretch).
- Pointer: drag notes, reshape marks by their corners, size a note by its right, bottom and
  corner handles (a double-click on one returns it to auto), drag connector ends and drop them
  on a new anchor, double-click a note, title or label to type into it.
- An untouched empty note is removed when it loses focus.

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
- `frame go here|left|right|up|down`: the frame the view is in (else the nearest), or the nearest
  frame in that direction from it.
- `frame send N|TITLE|DIRECTION [--follow]` moves the focused window into the frame: half of the
  largest window there, or with none a free spot at its own size. A direction starts from the
  window's frame.
- `frame move DIRECTION` gives the focused window that half of its frame (the screen outside any
  frame) and stacks the frame's other windows in the rest; a window already there flips the rest
  between rows and columns.
- Automatic tiling (`auto_tile`): a window opened while the focused window is in a frame takes
  half of it, split across the longer side, and the view returns to where it was; when a window
  leaves a frame, the windows that exactly border one of its sides grow into the hole, the one
  it was split from first. Dialogs, widgets, placeholders, pinned and fullscreen windows are
  left alone.
- `frame next|prev`, `frame send next|prev --follow`: numbered frames 1 to 9 first, then the
  others top to bottom, left to right, from the frame last gone to (while the view is in it), or
  the frame around the view, or the nearest one.
- `frame tile [N|TITLE]` arranges the windows more than half inside the frame in an even grid
  inside it, once; fullscreen, pinned and widget windows are left alone.
- `--create` makes a frame with that title, the size of the view at zoom 1, beside everything on
  the canvas. The scratchpad and the test frame use it.
- driftwm bookmark N exists only while a frame is number N and follows its center, so the bar's
  workspace list shows the numbered frames and nothing else, and `active_bookmark` follows
  frames. Activating a workspace from the bar fits the view to its frame. Frame keys work with the
  board hidden or locked.

### Saved frames

A saved frame is a copy of a frame in a file: the frame, the annotations that lie fully inside
it, and the windows whose center is inside it (or that the frame fits around). Its title is its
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

- `driftly menu [frames|hotkeys]` opens rofi with two tabs, Frames (`mod+ctrl+space`) and Hotkeys
  (`mod+slash`), and nothing else from the global rofi setup. It runs `rofi-driftly` (on `PATH`,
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
  are rows of their own.
- An empty tab says what to do, and every tab says so when the daemon is not running.
- rofi starts script modes detached (their parent is the user's systemd), so the menu passes
  rofi's process id to its actions in `DRIFTLY_ROFI_PID`; each action waits for that process to
  end before it runs.
- Every bound driftly command carries `--notify`: a failure is also sent with
  `notify-send -a driftly`, without waiting for it.

### Boards

As today: named boards, autosave, reopen the last one, corrupt files quarantined, `board save`
refuses to overwrite without `--force`, `list` and `status` as JSON. Saved frames are stored and
quarantined the same way, in their own folder.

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
| `doctor` window-rule checks | no window rule needed; `status` reports whether the compositor supports annotations |
| Separate highlight overlay | marks with layer `above` replace it |

## Out of scope

- Watching linked files for changes, turning a note into a new file, clicking links in a note,
  and anything specific to Obsidian.

- Restoring what an app had open in a saved frame (terminal working directory, browser tabs, editor
  files) and per-app launch commands; a placeholder runs the app's `.desktop` `Exec=` line.

- Input-method composition (Chinese, Japanese, Korean) and compose-key or dead-key sequences
  for accented letters in notes. Plain typing on the US layout, including all symbols, works.

- For run blocks: desktop notifications of run results; automatic triggers (timers, frame or
  board events); buttons that run another note's code; buttons as links; tabs in the actions
  menu; output shown under the block itself; image buttons.
