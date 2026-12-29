# driftly: architecture and plan

Option B: a Rust daemon owns the board, and a layer inside a driftwm fork owns drawing,
interaction and where windows sit inside a frame. The fork may stay a fork permanently; its change stays small and
self-contained so each driftwm release rebases cheaply.

Facts about driftwm are tagged VERIFIED (read in source at tag `v0.21.0`, commit
`df3de27b26c7998e8a460cffd8a4925cbed3a322`, or seen live) or INFERRED. Re-check them when
rebasing. The hooks table below was last matched against upstream `3430c8eb`, 22 commits past
`v0.24.0`.

## Why the annotation layer goes inside driftwm

The Python version's limits all come from running outside the compositor (measured in
`~/Documents/Claude/driftmark/docs/driftwm-facts.md`; that folder may no longer exist):

- highlights live on a screen overlay and trail the canvas by 1 to 2 frames, about 200 px at
  the peak of a fast camera jump
- connectors follow a moved window one frame late
- driftwm's state feed can drop the final state after motion, so the daemon re-queries
- canvas annotations can only sit below windows
- each annotation is its own window with its own GPU buffers

Inside driftwm, annotations are resolved and drawn in the same frame as the windows they
reference, at any z position.

## Components

| Component | Language | Lives in | Owns |
|---|---|---|---|
| `driftly-core` | Rust | `driftly/crates/driftly-core` in this repo, no smithay | item model, IPC types, anchor resolution, connector routing, hit-testing, reveal timing, the tiling geometry (`tiling`), the Markdown parse, code block finding and run fences (`markdown`, `code`, `fence`); text measurement is passed in by the caller |
| `driftly-config` | Rust | `driftly/crates/driftly-config` in this repo, no smithay | evaluates `driftly.lua` (mlua, Lua 5.4 vendored), the `dl` API and the built-in `driftly.whiteboard` and `driftly.frames` modules |
| annotation glue (bin crate) | Rust | the compositor (`src/driftly/annotations`, `src/driftly/render.rs`, `src/driftly/shaders`) | render elements, text layout, input hit-testing and grabs, keyboard intercept for note editing, pick sessions, IPC dispatch, effects |
| tiling glue (bin crate) | Rust | the compositor (`src/driftly/tiling/`) | where windows sit inside a frame: the hole a closed one leaves, send, shove and grid (`mod.rs`); where a new window opens: the half of the window under the pointer, or the free spot nearest the pointer (`opening.rs`) |
| config glue (lib and bin crate) | Rust | the compositor (`src/driftly/config.rs`, driftwm's `watch_config`) | turns `driftly.lua` into driftwm's config, hot reload |
| `driftly` | Rust | `driftly/crates/driftly` in this repo | board, persistence, undo, selection, pen, whiteboard settings, run blocks, CLI |

Both the fork and the daemon depend on `driftly-core`, so they share one definition of the
protocol, and on `driftly-config`, so they read the same config file. VERIFIED: upstream driftwm
is a single package (`Cargo.toml` has no workspace), so importing its lib crate from the daemon
would compile smithay and the whole compositor dependency tree into every `driftly` command. The
fork adds the `driftly` crates as workspace members and two path dependencies instead.

The fork has its own config file, so it never shares one with stock driftwm. VERIFIED in the
fork's source: the compositor and the daemon both read `~/.config/driftly/driftly.lua` (or
`DRIFTLY_CONFIG`; the compositor's `--config` and `DRIFTWM_CONFIG` still apply to the
compositor). Nothing reads TOML at runtime.

- `driftly-config` runs the file with a prelude that defines the global `dl`. `dl.config` merges
  options into one table with driftwm's own names and nesting; `dl.bind`, `dl.gesture`,
  `dl.unbind`, `dl.on("driftly.start")`, `dl.env`, `dl.monitor` and `dl.window_rule` fill the
  `keybindings`, `mouse`, `gestures`, `touch`, `autostart`, `env`, `outputs` and `window_rules`
  parts, which `dl.config` refuses. Every option and binding remembers the file and line that set
  it, so errors name it. A key bound twice is an error naming both places; `dl.unbind` writes
  `none`, which also removes a driftwm default.
- `require` and `dofile` load files next to `driftly.lua`, and every file loaded is recorded.
- the compositor gets the table without `whiteboard` and deserializes it into driftwm's existing
  `ConfigFile` (`src/config/toml.rs`), so every driftwm option keeps its meaning and its
  `deny_unknown_fields` checks. Bindings are checked with driftwm's own parsers first
- the daemon reads only the `whiteboard` table, at startup and again on every `config_reloaded`
  event; annotation settings reach the compositor over IPC as before. A reload whose `whiteboard`
  table is wrong keeps the running settings and shows the error first in `status` warnings until a
  reload succeeds; a wrong table at startup runs on the built-in settings the same way
- driftwm's `watch_config` (`src/state/reload.rs`) watches the config with inotify; the fork has it
  watch every file the last load read (`config_files`) and reload when one changes. A reload that applies sends `config_reloaded` to the subscribed daemon, so the
  whiteboard follows the same save without a watcher of its own. A failed reload keeps the running config and shows the error in the error bar; a
  failed load at startup runs on driftwm's defaults and shows the error, so a bad file never stops
  the session
- `driftly binds` prints the bindings as JSON for the menu's Hotkeys tab

The compositor holds only a transient display list, sent whole by the daemon after every change,
hidden or not: hiding the board is a flag (`flags { hidden }`), so the frames stay known to the
tiling while nothing is drawn or clickable.
The daemon exits when driftwm closes the connection: the IPC socket belongs to one compositor
instance, and its exit ends the session the daemon was started in. On exit the daemon clears the
list, so nothing stale stays on screen.

A daemon crash leaves the compositor drawing the last list. A compositor crash ends the session,
which is why the fork's part stays small and refuses bad input instead of panicking.

## driftwm integration points

| Concern | Where | Finding |
|---|---|---|
| Crate split | `src/lib.rs`, `src/main.rs` | VERIFIED. Lib: `canvas`, `config`, `desktop_entry`, `layout`, `protocols`, `session`, `stage`, `text`, `window_ext`. Bin: `backend`, `decorations`, `grabs`, `handlers`, `input`, `ipc`, `render`, `state`. IPC types are in the bin, so annotation IPC types must go in a new lib module for the daemon to import them. |
| Draw order | `src/render/mod.rs` `compose_frame`, assembly near line 1847 | VERIFIED. Top first: cursor, Overlay layer, Top layer, pinned windows, closing windows, normal windows, canvas layers, widgets, Bottom layer, outlines, background, Background layer. `above` annotations become a bucket between closing and normal windows; `below` a bucket after `zoomed_widgets` and before `bottom_elements`. The blur pass locates groups by prefix offsets (line 1814): the `above` bucket must be added to `normal_prefix` the way `zoomed_closing` is; the `below` position shifts no offset. |
| Per-window stacking | `compose_frame` loop `for element in state.stage.windows().rev()` (line 859) pushes each window's elements into its bucket | VERIFIED. `attached` annotations can be pushed into the same bucket right before their window's elements, so windows stacked above cover them. The push must happen before the window records `elem_start = target.len()` (line 1250), which its blur request indexes by. Windows outside the viewport are culled in this loop, so anchors are resolved from the stage and `animated_visual` in a pass before it, not inside it. |
| Element types | `src/render/elements.rs` `render_elements!` | VERIFIED. Decorations are `MemoryRenderBuffer` elements (CPU-drawn pixels, uploaded). There are custom GLES pixel shaders for shadows, borders and corner clipping in `src/render/shaders.rs` and `shaders/*.glsl`. Either route is available for strokes. Shadows and borders are `PixelShaderElement`s pushed through the existing `Background` and `AnimatedChrome` variants and cached per key in `state.render`, so shader strokes need no new element variant. `border.glsl` is already a signed-distance rounded-rectangle stroke. |
| Text | `src/text.rs` | VERIFIED. cosmic-text 0.17 with a shared `FontSystem` and `SwashCache`, `measure`, `fit_text`, `rasterize_into`; fonts load off the render thread (`warm_fonts`, `fonts_ready`). |
| Text editing | cosmic-text `src/edit` | VERIFIED. `Editor` with `Action::{Motion, Insert, Enter, Backspace, Delete, Click, DoubleClick, TripleClick, Drag, Scroll, ...}`. No input-method composition. |
| Keyboard | `src/input/keyboard.rs` filter closure | VERIFIED. Every key passes through one `keyboard.input` filter that returns `FilterResult::Forward` or `Intercept`; bindings and the suspended-window Enter are intercepted there, with releases of intercepted presses suppressed. Note editing adds one more intercept branch after compositor bindings. |
| Pointer | `src/input/mod.rs` `focus_cascade`, `src/grabs/` | VERIFIED. Hit-testing walks the same z-order as drawing. Compositor chrome (title bars, resize borders) returns no client focus and is handled by grabs (`move_grab`, `resize_grab`, `pan_grab`, ...). Annotation handles follow that pattern with a new grab. |
| IPC | `src/ipc/protocol.rs` | VERIFIED. `Request` enum of JSON requests, `Response`, and `Event::State` as the only subscription event. Annotation interaction events need their own subscription so existing subscribers never meet an unknown event variant. |
| Capture | `src/render/capture.rs`, `src/backend/udev.rs` line 1649 | VERIFIED in source: both backends pass the element list `compose_frame` returned to `render_screencopy` and `render_capture_frames`, so whole-output capture (grim, wf-recorder, OBS screen capture) includes annotations. `render_toplevel_captures` draws a single window on its own, so single-window capture (`driftwm msg screenshot window`, an OBS window source) does not. S1 confirms the first live. |
| Tests | `dev/docs/testing.md` | VERIFIED. In-process fixture: a headless `DriftWm` with real wayland-client test clients and deterministic dispatch; pixel tests on Mesa GLES (`src/tests/render_pixels.rs`); proptests for config and the stage. |
| Rules | `dev/docs/caveats.md`, `AGENTS.md`, `CONTRIBUTING.md` | VERIFIED. Never block the event loop; client misbehavior must not crash the compositor; only state in `src/state/mod.rs`; CI runs fmt, clippy `--all-targets -D warnings`, and tests including ignored and soak; one concern per PR; open an issue before non-trivial changes. |
| Build | `Cargo.toml` | VERIFIED. Rust 1.88 or newer (this machine has 1.100), edition 2024; system libraries already installed. |
| Test stack reuse | `~/Documents/Claude/driftmark/dev/stack` | VERIFIED. Starts the first `driftwm` on `PATH`, so a fork binary is tested by putting its directory first on `PATH`. |

## Upstream position

- VERIFIED. In issue #155 (June 2026) the maintainer answered a request for canvas images by
  recommending an external transparent widget window, and `AGENTS.md` says launchers, lock
  screens and on-screen screenshots stay external programs.
- VERIFIED. Draft PR #344 (compositor-drawn image decals, about 2,300 lines over 33 files) is open.
  On 2026-11-23 a contributor asked why it should not stay an external window; the author replied
  that decals as windows complicate every window operation. The maintainer has not responded yet.

Decision: the fork may stay a fork permanently. Merging upstream is not a goal. The design still
keeps the diff small, because every driftwm release has to be rebased onto:

- fork changes live in a few new files plus small hook calls in `compose_frame`,
  `focus_cascade`, the keyboard filter, IPC dispatch and `DriftWm` state
- rebase onto each driftwm release with the fork's own CI (`dev/scripts/ci-local`)
- optional: file the standalone feed dedupe fix upstream (draft in
  `~/Documents/Claude/driftmark/docs/upstream-driftwm-feed-dedupe.md`), and the proposal in
  `upstream.md` if the maintainer's stance changes

## Protocol (as built)

Types live in `driftly_core::protocol`. A request travels as driftwm's `Request::Annotate(..)`
on the normal IPC socket and is answered with `Response::Annotations(..)`. Every request refuses
out-of-range input with a message and changes nothing.

| Request | Effect |
|---|---|
| `set { items }` | replace the whole list; caches of unchanged items are kept; answered with `revision { revision }` |
| `patch { base, put, remove, order }` | change the list held at revision `base` (`driftly_core::patch::Patch`): `put` adds or replaces items by id, `remove` drops ids, `order` is the full id order and is required when an id is new, left out the order stays; refused whole when `base` is not the current revision or any part does not fit; answered with `revision { revision }` |
| `select { ids }` | the selected items; one shows its outline and handles, several share one dashed outline and show no handles |
| `ui { scale, code_theme, runners }` | size of handles and the pick hint; the theme of fenced code blocks; the languages that have a runner (lowercase), which decide with a `#!` first line which run blocks get a button |
| `pick { pick: { token, mode, hint } }` | start a pick session; the result arrives as an event |
| `cancel_pick` | end the pick session |
| `edit { id }` | start typing into a note, a frame's title or an arrow's label; `null` ends it |
| `flags { locked, hidden }` | locked: items ignore the pointer, picks draw no dim and no hint, selection handles are not drawn; hidden: nothing is drawn or hit, `query` and the tiling still see every item |
| `tiling { auto, gap, padding }` | the tiling settings from the `whiteboard` table (each length 0 to 1000); sent once when the daemon starts |
| `send { window, frame }` | put the window into that frame (an item id): beside the largest tiling window there, else in a free spot; a window already more than half inside stays; answered with `placed { rect }` |
| `shove { window, direction }` | give the window that half of its frame (of the view when it is in none) and stack the other tiling windows in the rest; answered with `shoved { rect, others }` |
| `grid { frame }` | arrange the frame's tiling windows in an even grid, in reading order; answered with `gridded { windows, columns }` |
| `laser { on }` | the pointer dot and trail |
| `pointer` | where the pointer is on the canvas and the window under it |
| `query` | each item's canvas origin, resolved bounds and, for a connector, its two routed ends |
| `window { id }` | a window's app id, title, content rectangle and `csd` (client-decorated); a stand-in answers with its app id, an empty title, its `csd` origin and the content rectangle the launched window will have |
| `standin { app_id, rect, csd }` | a dormant stand-in (driftwm's suspended window) whose visual frame is `rect` (canvas, Y down, top-left corner); answered with `standin { id }`, its window id |
| `dismiss { ids }` | close those of the windows that are still stand-ins; answered with `dismissed { ids }`, the ones it closed; a live window is never closed |
| `menu { menu: { token, around, rows } }` | open the actions menu on the focused output beside `around` (canvas, Y down; a point is a rectangle of size 0); `null` closes it. A row is `action { id, label }` or `choices { label, choices: [{ id, label, swatch, current }] }`; the compositor draws them and reports the chosen `id`, it never learns what an entry does. Refused without a subscriber, while locked or hidden, on a fullscreen output, while the pointer is in another drag, and for 0 or more than 16 rows, 0 or more than 12 choices in a row, a label over 64 characters (empty only on a swatch) or an id used twice |
| `typing` | answered with `typing { typing }`: `null`, or `{ id, text, cursor }` for the note being typed in, with the text as typed and the cursor as a byte offset into it; a title or label being typed answers `null` |
| `view` | the focused output: name, logical `size`, `zoom`, `usable` (the output minus layer-shell exclusive zones, output-local px, what driftwm's own fit uses) and `area` (that rectangle on the canvas, Y down), at the view an animation in flight lands on |
| `subscribe` | turn the connection into the event stream |

An `Item` has an id, a layer (`below`, `{attached: WINDOW}`, `above`), a style (color, width, font
size) and a shape: `rect`, `ellipse`, `underline`, `freehand`, `frame` (title, optional `around`
window ids and padding, optional frame number `slot` 1 to 9, drawn as a badge), `connector` (two anchors, route, heads, dashed, label), `note` (top-left
corner, text, style `plain` or `sticky`, optional `wrap` width and `max_height` cap, both measured
from the top-left corner and absent when automatic, optional `file`, the absolute path of the
file it is linked to; a note written before
styles carries `sticky: true` and still loads). An item also carries `broken: true` while its
linked file cannot be read; it is never saved, the daemon sets it from what it knows at run time,
and the compositor dims the note and draws a red chip with the file's name for it. A note also
carries `runs`, a list of `{ block, state }` for its run blocks that have a state (`running`,
`armed`, `passed`, `failed`; `block` counts the note's run fences from 0), and `tail: true` while
a run writes into it, which keeps its view scrolled to the end unless it is being typed in. Both
are runtime only like `broken`, never saved and left out of the JSON when empty. An anchor is
`{point: [x, y]}`, `{window: ID}` or `{item: ID}`; a connector is below or above, never attached,
and cannot anchor to a connector. A below or above item is in canvas coordinates (Y down, as inside
driftwm); an attached one is relative to its window's content origin. The compositor resolves the
origin, and a frame's rectangle around windows, every frame.

Pick modes: `draw { tool, style, fill }` (drag out a mark, or draw a freehand stroke, with a live
preview), `connect { style, route, heads, dashed }` (drag, or click twice, from one end to the
other; the result is `connected { from, to }` with anchors), `target { items, windows }` (click one, the candidate is outlined), `windows`
(click to choose several, Enter finishes), `place { size }` (an outline of that size centered on
the pointer; a click or Enter answers `placed { at }`, the outline's top-left corner).

Events, each a line `{"Annotation": ...}`: `picked { token, picked }`, `pick_cancelled { token }`,
`clicked { id }` on a plain press on an item, `selected { ids, mode }` from the selection gestures
(a plain click off every annotation sends `replace` with no ids), `deleted { ids }` when
`close-window` runs with the pointer over an annotation,
`changed { changes: [{ id, shape }], revision }` at the end of a drag or reshape (one event for every item
the drag moved), `edited { id, text, revision }` when typing ends, `workspace { name }` when a bar
activates a workspace, `config_reloaded` when a changed `driftly.lua` has been applied,
`context { id, at }` on a plain right-click on an item (canvas point), `chosen { token, id }`
when an entry of the actions menu is chosen, `edit_wanted { id }` on a double-click on a note,
title or label (the compositor never starts typing itself; the daemon answers with `edit`),
`toggle_wanted { id, line, index }` on a click on a drawn checkbox outside typing (the daemon
toggles the text with `driftly_core::edit::toggle_task` and patches), `run_wanted { id, block }`
on a click on a run button, typing or not (the daemon starts the block, or stops it while it
runs), `link_wanted { id, line, index }` on the release of a plain click on a link to a
Markdown file outside typing (the daemon opens or finds the linked note).
The token lets the daemon ignore the cancellation of a pick it has already replaced.

The revision counts every change to the item list: each `set` and `patch`, and the two changes
the compositor makes itself, a dropped drag (`changed`) and committed text (`edited`), which carry
the revision they produced. The daemon keeps a copy of the list the compositor holds
(`driftly/crates/driftly/src/published.rs`): the first list goes as `set`, later ones as a
`patch` against that copy, and nothing is sent when nothing changed. driftwm drops a command line
longer than 1 MiB (`MAX_COMMAND_SIZE` in `src/ipc/mod.rs`, mirrored as `MAX_REQUEST` in
`driftly-core` protocol), so a list or patch whose encoded line would pass it goes in parts
instead: a `set` with the first items that fit, then `patch` puts of the rest, each carrying the
order of everything sent so far, so the last one carries the whole order. An event whose revision is
the copy's plus one is applied to the copy; one at or below it was already overwritten by a later
list and is ignored; any other gap, and any refused patch, makes the next list go as `set`.
`Published::publish_only` sends a `patch` that puts only the given items, those that differ from
the copy, for the daemon's run output: it needs a held copy, stays under `MAX_REQUEST` and keeps
the revision rules, and answers `false` when it cannot (no copy, too big, refused), so the caller
falls back to a whole `sync`.

Stand-ins (`src/driftly/annotations/standins.rs`, served from `ipc.rs`):

- `standin` resolves the identity from the app id through driftwm's desktop-entry cache, the
  way suspending does, and refuses an app with no launchable entry (none, or `Terminal=true`).
  It builds a `SessionEntry` with origin `Explicit`: `position` is the frame's center Y-up,
  `internal_to_rule` in `src/canvas.rs` (`(x + w / 2, -(y + h / 2))`, exact for integer
  rectangles, the inverse `rule_to_internal` is what `materialize_entry` applies), checks it with
  `valid_entry_geometry`, calls `materialize_entry`, arms the session-store write and redraws
- `annotation_window` accepts stand-ins and reports the footprint the launched window will
  take: an SSD-origin stand-in's body (its bar is the launched window's SSD bar), a CSD-origin
  one's body plus the bar above it (the client draws its own). Attached marks stay put across a
  launch because `Stage::replace` keeps the window id and the content origin
- marks attached to a stand-in are pushed before its chrome in `compose_frame`; pick candidates,
  arrow ends and arrow routing see stand-ins like windows

Tiling (`src/driftly/tiling/`, geometry in `driftly_core::tiling`):

- a window is in a frame when more than half of its visual frame is inside; of several frames the
  smallest wins. A window's rectangle is its position plus the size last asked of it
  (`requested_element_size`), so a second change made before the client repaints starts from the
  first one's result
- opening (`opening.rs`): at a window's first sized commit `tile_opening` runs right after its
  window rules are resolved. When the window under the pointer (`hovered`: the topmost canvas
  element at the cursor through `topmost_under` and `shows_at`, skipping the window being placed)
  tiles and is in a frame, that window is resized to one half and the new one is given the other
  as a window rule `size` and `position` laid over its own rule. driftwm's rule path does the
  rest: it configures the size, waits for the next commit and maps the window centered on the
  half, so the window is never drawn at another place or size. The half is kept in `opening`
  between the two commits. A tiled window is raised and focused without `navigate_to_window`, so
  camera and zoom stay. The focus at `new_toplevel` (`MapPending::anchor`) plays no part: it stays
  upstream's, for auto placement and the fullscreen tuck
- nothing is hovered while the session is locked, while `pointer_over` is not `Canvas` (a pinned
  window or a screen layer is under the pointer), or when the window under the pointer is under
  an interactive move or resize
- not tiled on opening: a dialog, a widget, a window adopted into a stand-in, a fullscreen, fit or
  pinned one, and a window whose rule sets `position`
- spot on opening: with `window_placement = "cursor"` a window that does not split goes through
  `opening_spot` from `canvas_spawn`'s cursor branch, so rule positions, parents and the
  fullscreen tuck keep their precedence. The area is the frame under the cursor, then the usable
  view (`tile_area`, the same frame-or-view area a shove uses); the obstacles are every placed
  window and reserved half (`tile_occupied`); `nearest_free` picks the free spot nearest the
  cursor without resizing, and when no area has one the window stays at the cursor
- closing: `tile_closing` in `toplevel_destroyed`, after the suspend conversion returned (a window
  that becomes a stand-in keeps its place) and before the window leaves the stage. The windows
  that border the closed one grow into it (`heirs`), the one it was split from first. A window
  that dies between its two opening commits gives its half back the same way. A fullscreen
  window's close moves nothing
- every placement is one `resize_element_to` (size clamped to the client's own limits, position
  written with it, animated by driftwm), followed by `pointer_follows` and the session-store
  write. A window under an interactive move or resize is left alone
- `partners` (which window was split from which) is the only layout state; there is no tree

Selection gestures, in `annotation_button` before the modifier check that hands other presses to
driftwm (exactly the configured `mod_key` plus alt, left button, board not locked and not empty):

- the press becomes an `ItemGrab` in marquee mode; while it drags past `DRAG_THRESHOLD` the
  compositor draws the rectangle
- released after a drag: `selected { ids, mode: replace }` (with shift `add`) listing the items
  whose `query` bounds lie fully inside the rectangle
- released without a drag over an item: `selected { ids: [id], mode: toggle }`; over open canvas
  nothing is sent
- a plain press on a member of a selection of several moves every selected item by the same
  canvas delta; the grab keeps the list of original shapes, and the compositor's own copies
  (`drag`) are what `local_shape` returns while it lasts, so attached arrows are routed against
  them every frame

The daemon owns the selection: it applies `mode` (replace, add, or toggle each id), keeps the
selection on a `clicked` whose id is already in it, and answers with `select { ids }`.

Ownership rules:

- a pick needs a subscriber and ends when the last subscriber disconnects, so a daemon crash
  cannot leave the screen dimmed
- while the pointer drags items the compositor draws its own copies; the daemon's copies are
  replaced by the `changed` event at the end of the drag, applied as one undo step

Text editing lives in the compositor (`src/driftly/annotations/editor.rs`, `editing.rs`):

- one cosmic-text `Editor` per note, and one per title or label once it has been typed into,
  rastered into a `MemoryRenderBuffer` at the decoration scale only when text, cursor, selection,
  wrap width, height cap, scroll offset or typing state change. A view lives as long as its item:
  typing starts and ends on the same view (`TextView::begin` puts the cursor at the end, or on the
  first row in the window when the end is scrolled out), and a new text from the daemon (a
  refresh, an undo, any patch) is applied to it by `TextView::retext`, which keeps the lines that
  the old and new text share at their start and end, with their shaping, and replaces only the
  lines between. A change of font size, scale, theme or grammar readiness builds a new view and
  carries the scroll over
- keys reach it through `annotation_key` in the keyboard filter; a key your driftwm config binds
  is left alone, modifier keys pass through, everything else is intercepted, so the focused
  application sees nothing and keyboard focus never moves
- key repeat is a calloop timer that re-applies the key while smithay still reports it pressed
- paste reads the selection through a pipe without blocking; copy and cut set a compositor-owned
  selection served by `SelectionHandler::send_selection`
- the item keeps its old text until typing ends, so the daemon and the compositor never disagree
  mid-edit; the daemon gets one `edited` event and records one undo step. A patch that changes
  the item being typed in changes only the item: `replace` keeps `editing` and the view, and
  `Texts::view` never rebuilds a view that is typed into, so the typed text wins when typing ends.
  That is why typing starts only from the daemon (`edit`), which reads a linked note first
- a note's raster is at most 8192 physical pixels high and wide (`MAX_RASTER` in `editor.rs`),
  typed into or not, so a long note never asks for a texture the GPU refuses; a note's window
  (below) is clamped to fit it
- code blocks are found once per text by `code::blocks` (`driftly-core`, `code.rs`): each block's
  fence lines, its info string, the byte range of every body line without its quote or list
  prefix, and its language (the info string's first word). Painting, the panel, code editing and
  `fence::run_blocks` all read this one list
- code is colored on every text change (not on cursor moves) by syntect, through a per-view
  `highlight::Cache` keyed by theme, language, readiness and the block's body lines: a text change
  colors again only the blocks whose lines changed (syntect's state runs through a whole block,
  so a block is the unit), and a block no longer in the text is dropped
  (`src/driftly/annotations/highlight.rs`, pure-Rust regex, bundled grammars and themes), each
  body line's colors set as cosmic-text attribute spans; the grammars load once on a worker thread
  at startup and code draws in the theme's foreground until they land, then the view rebuilds
  because readiness is part of its cache key. A theme is either one of syntect's (from its theme
  dump) or a `.tmTheme` under `src/driftly/annotations/themes/` (built in with `include_bytes!`,
  parsed with syntect's `plist-load`); each is parsed the first time it is drawn and kept, so the
  panel is in its theme from the first frame and unused themes cost nothing
- the theme is `CodeTheme` (`driftly-core` protocol), read from `whiteboard.code_theme` and sent in
  `ui`; `Texts` holds it and puts it in each view's cache key, so a new theme rebuilds every note
  that is not being typed in
- a plain or sticky note is Markdown (`src/driftly/annotations/markdown.rs`, over the parse in
  `driftly-core`'s `markdown`, which the daemon's run blocks share): pulldown-cmark
  parses the raw text on every change, each element paints its style over the bytes it covers,
  and what no text event covers is syntax. Strong emphasis written with underscores underlines
  instead of emboldening, told apart by the first byte of its range. The result is one list of styled byte ranges per line,
  set as cosmic-text attribute spans the way code colors are. Syntax is hidden by a span of font
  size 0 that keeps the body line height (a line takes its height from its spans), so the buffer
  always holds the source and cursor offsets never need mapping. The line the cursor is on is
  styled with its syntax shown instead, restyled when the cursor changes line; a view that is not
  typed into reveals nothing
- every parse goes through `markdown::parse` (`driftly-core`; styling, `code::blocks`, list
  editing), which skips a leading YAML frontmatter block. pulldown-cmark 0.13's
  `ENABLE_YAML_STYLE_METADATA_BLOCKS` is
  checked at any unindented block start, not only at the top, so it only probes a text that
  starts with `---`, and a block found at byte 0 is cut off before the real parse. Its lines are
  hidden and fold to a row of almost no height (`FOLDED_ROW`, a row of exactly 0 hangs
  cosmic-text's layout), and the whole block shows as faint source while the cursor is in it.
  `ENABLE_GFM` gives callout quotes their `BlockQuoteKind`: the tag line keeps the kind word bold
  in the kind's color, hides `[!` and `]` off the typed line, and the block's `>` prefixes take the
  same color
- never hidden: leading whitespace, list numbers, quote prefixes, rules, images, and a line that
  would otherwise show nothing, except a fence line
- a code block's fence lines are hidden off the typed line and their rows shrink to padding (a row
  takes the tallest line height among its spans, so the hidden span's line height sets it); a
  fence row that keeps a visible quote prefix keeps its full height. The raster draws one rounded
  panel in the theme's background behind each block, from its first row to its last, as wide as
  the note, in place of the per-line backing. A note holding a block grows its margin outward by
  the panel's inset and its frame moves out by the same amount, so the text does not move when a
  block appears
- drawn marks: off the typed line a bullet and a task's `[ ]` are tagged with cosmic-text's
  `Attrs::metadata` and drawn transparent, the box at half size in monospace so open and checked
  boxes take the same width; a task item's own bullet is hidden. `marks.rs` finds the tagged
  glyphs in the layout and draws a dot or a box over them after the text, anti-aliased by distance
  to the shape. The same glyph geometry is the click target, so what is drawn is what toggles
- a line of only `-` under text parses as a setext heading; it is painted as the text plus a list
  marker (one dash) or a rule (more) instead, since that is what is being typed
- list and code editing (`lists.rs`, `code.rs`) are pure text in, text and cursor out, built on
  the shared line and shift helpers in `rewrite.rs`. A key goes to the code rules when the cursor
  (or every selected line) is in one code block, else to the list rules. List editing: Enter,
  Shift+Enter, Tab and Shift+Tab on a note rebuild the buffer from the rewritten text and put the
  cursor and selection back. The outline comes from pulldown-cmark plus every line shaped like a
  list item that the parser folded into a paragraph (an empty item or a list not starting at 1
  cannot interrupt a paragraph, which is exactly what Tab on a fresh item produces). Renumbering
  touches only the lists on the edited lines
- a click on a drawn box outside typing sends `toggle_wanted` and the daemon changes the text, as
  one undo step; the press is swallowed so the client under it never sees the release
- links: `TextView::glyph_at` finds the source byte under a point (only drawn glyphs, so hidden
  syntax never hits) and `driftly_core::markdown::note_link` decides whether a link to a
  Markdown file covers it; the same function gives the daemon the target, so both halves agree.
  A plain press on such a link still emits `clicked` and starts the move grab; the grab's
  release without a drag emits `link_wanted`, and the press clears `last_click`, so neither a
  drag nor a double-click is lost to links. The daemon (`follow_link`, `session/links.rs`)
  resolves the target from the folder of the note's file (`runs::output_path`), selects and fits
  a note already linked to that path, else places a sticky note with `note_file` and
  `Placed::Link`, at the run-output spot (`column`) and joined by `join_output`, whose
  `history.forget` makes note and arrow one undo step
- run buttons (`marks::Button`): a panel carries `run`, its block's ordinal among the note's run
  fences, when the fence parses (`fence::spec`) and the block is runnable (`fence::runnable`:
  a `#!` first line, or a language in the `ui` runner list). The button is placed from the
  windowed `reach()` on every draw, pinned to the panel's visible top, and never cached; its
  state comes from `Item.runs`, which `raster()` takes as an argument and keeps in its cache key.
  `run_at` hit-tests the same layout as `task_at`. A plain left press (no modifier) on a button
  sends `run_wanted` and is swallowed: inside the note being typed in it is checked before the
  checkbox, outside typing before the `locked` return, so buttons work on a locked board.
  `Annotations::arrived` keeps the set of shown notes with a runnable block, so a press over a
  board without any skips the hit-test; a hidden board or one without a subscriber has no buttons
- a view knows its item's text by a stamp (hash) in `Texts`, taken on the first draw after
  `Annotations::arrived` drops it (`replace` and the commit of typed text call it), so draws never
  copy or hash the text; `arrived` also applies `Item.tail` (the view's `bottom` flag). Run output
  reaches the view through the normal item update and `retext`, never a rebuilt view
- colors come from the look at raster time (`Ground`), so a change of ink restyles without a new
  layout: dimmed tones are the ink at lower alpha; code keeps the theme's colors on either note
  because it always sits on the theme's background, and so does the cursor while it is in a block
- the view is drawn through a `cosmic_text::Renderer` (`Canvas`) instead of `Editor::draw`,
  because that drops a color's alpha: `Canvas` applies it and skips glyphs with none, which is
  what keeps hidden syntax from being rastered at size 0
- the `edited` event carries the raw text, so the compositor's copy and the daemon's agree without
  another round trip
- a note with a `wrap` width sets it as the buffer width, so cosmic-text wraps words
  (`WordOrGlyph`), and the note is exactly that wide. A wrapped list item, quote line or code row
  hangs its later rows under its text: `markdown::spans` gives each line a hang column (after the
  item marker, the quote prefix, or a code row's own indent), the view measures that column's x on
  the first row, and if the line wraps it lays that one line out again narrower by that much
  (`BufferLine::layout` takes its own width, and the buffer keeps a line's layout until the line or
  the buffer width changes). `Canvas` then moves every later row of the line right by the same
  amount as it draws glyphs, the cursor, selections and decorations, and a click is moved back
  before cosmic-text hit-tests it. Bullets and boxes sit on first rows, so their click targets need
  no shift. Known limit: the first row of a hanging line also wraps at the narrower width, so it can
  break up to one indent early. Up and Down move by glyph index in cosmic-text 0.19, not by x, so
  the shift does not change them
- a note shows a window of its text: `max_height`, or `MAX_NOTE` (4000) when it is auto, cuts the
  frame there, typed into or not. The window is cosmic-text's own: the buffer height is the
  window (`TextView::window_px`, constant for a fit and scale, since a height change lays out
  every line again) and the offset is `Buffer::set_scroll`, so `layout_runs` yields only the rows
  in the window and drawing, marks, code panels, `hit` and Page Up/Down all work in window
  coordinates; rows outside it are neither drawn nor clickable. `lay_out` shapes with
  `prune = false` (pruning drops the shaping of every line outside the window) and lays every
  line out itself, so the full height and width come from the cached layouts, not from
  `layout_runs`. It runs once per change (`laid`); the hang pass relays only the lines whose layout
  was dropped (an edit, new attributes, a changed hang column, a new buffer width) and reads the
  shift of the others from their cached first row. The raster is the window: the top fades when
  there is more above, the bottom when there is more below (one and a half rows, all four
  channels, the buffer is premultiplied). Query bounds, hits, arrow ends and the selection
  outline all come from that frame. The wrap width, the cap, the window, the offset and the
  typing state are part of the raster's cache key, and a change of wrap or cap only lays the view
  out again, without reshaping
- the scroll offset lives in the view, in canvas units, runtime only. Keys, edits and paste keep
  the cursor row two rows inside the window (`follow`); a click or drag scrolls only as far as the
  cursor row needs to be inside it, and a drag
  past the top or bottom edge scrolls one row per 16 ms tick on a calloop timer
  (`Editing::drag`) while the button is held. A text that shrinks clamps the offset; a view
  scrolled to its end (`bottom`) stays at the end when the text grows. Moving the cursor into or
  out of a block that reveals or folds (front matter, code fences, Markdown marks) changes the
  height of rows above the window, so `reveal` keeps one line still across it (`anchor`): the
  cursor line when it is in the window, else the first line in view
- the wheel and trackpad reach a note through `annotation_scroll`, called in `on_pointer_axis`
  after the context is resolved: it takes the scroll only while a note is typed in, the pointer
  is over it, no modifier is held, no pan began within the last 150 ms (`recent_pan`) and the text
  is taller than the window; a finger scroll moves it as far as it would pan the canvas, a wheel
  notch three rows. Everything else reaches the canvas bindings as before
- a selected note that is not being typed in has three handles from `edit::note_handles` on its
  drawn frame: right sets `wrap`, bottom sets `max_height`, the corner both (`edit::reshape`
  measures from the note's corner). A drag ends in one `changed` event, one undo step. A
  double-click on a handle commits `edit::auto` through the same path, which clears what that
  handle sets; double-clicking the text still starts typing because a handle press never counts
  as a text click

The actions menu (`src/driftly/annotations/menu.rs`):

- a right press with no ctrl, alt or logo on an item, while not typing, not locked and with a
  subscriber, sends `context` and is swallowed (the release is too); anywhere else it goes on to
  driftwm. The daemon selects the item unless it is already selected, then sends `menu`
- the layout is computed when the menu opens, in screen pixels: labels through `text::Labels`
  (kept per `(MENU_ID, n)`) at 14 px times `ui.scale`, so hit-testing needs no frame and the size
  never follows the zoom. The panel goes right of the anchor, else left, the bottom edges line up
  when it would run off, and it is clamped into the output's usable area
- it is drawn first in the `above` pass, only on the output it opened on, in output-local
  coordinates like the pick hint: the panel in the hint's color, the current choice on the
  accent, a ring around the current swatch, the hovered or keyboard entry lighter
- a `MenuGrab` holds the pointer: motion moves the cursor, a left press on an entry closes the
  menu and then sends `chosen` (so a pick the entry starts finds the pointer free), any press
  outside closes it and is consumed
- keys reach it through `annotation_key` the way typing does: bound keys and modifiers pass,
  arrows move, Enter chooses, Escape closes, the rest is swallowed
- it closes when a pick or typing starts, and after any request that changes the selection, locks
  or hides the board, or leaves it without a subscriber (`revalidate_annotation_menu` in `serve`)

The laser is a calloop timer at 60 Hz that samples the pointer only while it is on; it asks for a
frame when the pointer moved or the trail is still fading, so a resting laser costs no frames.

Limits: 4096 items, 8192 points per stroke, coordinates within plus or minus 1e7, widths 0.5 to
64, titles 256 characters, ids below `u64::MAX - 16`; a selection lists at most 4096 existing ids,
each once.

Routing (`driftly_core::route`) is pure and runs in the compositor every frame for all
connectors together:

- each end is a point or a rectangle (a window's frame, or a shape's bounds including its stroke)
- candidates in order: the direct line (straight route only), four elbows (HVH, HV, VH, VHV, the
  order depending on which direction dominates), then a five-segment detour above and below (or
  left and right of) each window the direct line crosses; the first candidate that crosses nothing
  wins, otherwise the fewest crossings and then the shortest
- a path may never cut through its own end rectangles; other windows count only for a below-layer
  connector
- ends that land on the same side of the same target are spread along it, ordered by where their
  other ends are, so they do not cross
- elbows get 10 px rounded corners; a curve is the same path with every corner rounded as far as
  its segments allow
- the label goes on the longest stretch whose middle no window covers, beside the line when a
  horizontal stretch is shorter than the label

Drawing notes from slice 2:

- a stroke piece subtracts the previous piece exactly:
  `(cover(min(d, d_prev)) - cover(d_prev)) / (1 - alpha * cover(d_prev))`. The division is what
  makes two anti-aliased pieces composite to the same pixel as one shape, for opaque and
  translucent strokes alike; without it thick curves show a seam at every joint.
- the outline of a rect, frame or ellipse is one element: the fill shader with `u_ring` set draws
  `abs(d) - width / 2` of the area's signed distance, instead of one stroke piece per side and
  corner step. `Outline::ring` names the area; the stroke pieces stay for open paths only.
- an item whose bounds miss the view is not drawn. The bounds grow by the largest chip (title,
  badge, label) the item last drew, recorded in `chip_reach`; an item with a caption that has
  not drawn yet is always drawn once so its chip size is known. Editing and selected items are
  never skipped.
- caches are keyed by integers: an output keeps an `OutputCache` of elements keyed by
  `(item, part, index)` and of the element count each item drew, outputs that are gone are
  dropped after each frame, and a chip's label is kept per owner `(item, part)` and redrawn only
  when its text, size, color or scale changes, so the number of captions on screen has no limit
- arrow routes are computed once per output and frame (`annotations::layers`), around obstacles
  gathered once, and shared by the below and above passes
- the daemon's undo steps hold `Arc<Object>`: a step shares every object that did not change
  with the step before it, so a long history of small edits on a big board stays small
- annotations take the pointer in a window's invisible resize border, where an arrow end attached
  to that window sits (`annotations::shows_at`)

### Hooks in driftwm

Small hook calls in upstream files; everything else is in new files under `src/driftly/`
(`activation.rs`, `annotations/`, `render.rs`, `tiling/`, three shaders in `shaders/`,
`config.rs`, `virtual_pointer.rs`, and `tests/activation.rs`,
`tests/annotations.rs`, `tests/tiling.rs`, `tests/focus_warp.rs`, `tests/stalled_client.rs` and
`tests/virtual_pointer.rs`).

| File | Hook |
|---|---|
| `Cargo.toml` | path dependencies on `driftly-core` and `driftly-config`; the `driftly` crates as workspace members; `pulldown-cmark` as a workspace dependency, shared with `driftly-core`; cosmic-text 0.19 instead of 0.17, for text decorations (drop this hook when upstream moves) |
| `Cargo.toml`, `src/state/init.rs` | `MAX_UNREAD_BYTES_PER_CLIENT` (1 MiB) replaces wayland-backend's 4 KiB cap on what waits for a client that has stopped reading; the setter needs `wayland-server`'s `libwayland_1_23` feature. At 4 KiB a 1000 Hz mouse over a window stalled for a third of a second disconnected it, which looked like Hytale crashing while it loaded (test in `tests/stalled_client.rs`) |
| `src/main.rs` | `mod driftly;` |
| `src/canvas.rs` | `ZOOM_OUT_BEYOND_FIT` 0.1 instead of 0.5 and `ZOOM_MAX_LIMIT` 100 instead of 8; `src/driftly/config.rs` fills in a missing `zoom.max` with that limit |
| `src/backend/udev.rs` | `is_intel_ccs` drops every Intel CCS modifier from scan-out, also those of Battlemage, which upstream's list lacks |
| `src/render/mod.rs` | `mod annotations;` with `#[path = "../driftly/render.rs"]` |
| `src/tests/mod.rs` | `mod activation;`, `mod annotations;`, `mod tiling;`, the focus warp, the virtual pointer, the stalled client and the `lua_types` generator tests, each with `#[path]` into `src/driftly/tests/` |
| `src/tests/client.rs` | binds `zwlr_virtual_pointer_manager_v1`; `create_virtual_pointer` |
| `src/state/init.rs` | `virtual_pointer::create_global`, the `zwlr_virtual_pointer_v1` global wayvnc needs for input |
| `src/input/motion.rs`, `src/input/mod.rs` | `on_pointer_motion_absolute` (`motion.rs`) maps a virtual pointer's motion through `virtual_pointer_target` (its own output, or the whole layout) instead of the active output; `native_screen_pos` split out of `event_screen_pos` (`mod.rs`) for it, since a virtual pointer sends the advertised transform's native orientation even where that transform is render-only |
| `src/config/mod.rs` | `mod driftly;` with `#[path = "../driftly/config.rs"]`; every load and reload goes through `driftly::load` |
| `src/config/toml.rs` | the default config path is `driftly.lua`, after `--config` and `DRIFTWM_CONFIG` |
| `src/state/reload.rs` | a reload goes through `Config::reload_from`, which keeps the running config when the file is missing or broken; `watch_config` watches every file in `config_files` (`WatchedFile`, `watch_loaded_files`), not the config alone |
| `src/state/mod.rs`, `src/state/init.rs` | the `annotations` and `tiling` fields; `session_env_for` names the desktop `driftly` |
| `src/state/map_pending.rs` | `tile_opening` in `place_if_pending` after the window rules are resolved; `tiled` joins the cases that raise and focus without `navigate_to_window`; in `canvas_spawn` the cursor branch's position goes through `opening_spot` |
| `src/handlers/xdg_shell.rs` | `tile_closing` in `toplevel_destroyed` |
| `src/ipc/protocol.rs` | `Request::Annotate`, `Response::Annotations` |
| `src/ipc/mod.rs` | route `Annotate` to `annotations::ipc::serve`; report a closed connection; `write_reply` and `write_line` made `pub(crate)` |
| `src/ipc/client.rs` | print the new response |
| `src/render/mod.rs` | compile shaders; push attached items before each window, and before each stand-in's chrome; the `above` and `below` buckets and the blur prefix |
| `src/input/pointer.rs` | `annotation_button` first in `on_pointer_button`; `annotation_scroll` in `on_pointer_axis` once `recent_pan` and the context are known |
| `src/input/keyboard.rs` | `annotation_key` in the key filter (Escape and Enter during a pick, every key while typing or while the actions menu is open) |
| `src/text.rs` | `with_text_engine`; the three buffer setters in `shape_line` without the font system argument, as cosmic-text 0.19 takes them |
| `src/handlers/mod.rs` | `send_selection` for text copied out of a note; a foreign-toplevel `activate` (rofi's window switcher, a taskbar) goes through `activate_window_on_active_output`, which reveals the window on the pointer's output unless it is pinned or fullscreen, where it stays output-local |
| `src/state/navigation.rs` | the body of `activate_window_output_local` split out as `activate_window_on(window, output)` |
| `src/state/session_store.rs` | `materialize_entry` and `valid_entry_geometry` made `pub(crate)` |
| `src/state/mod.rs` | `valid_entry_geometry` added to the existing `pub(crate) use session_store::{..}` |
| `src/tests/relaunch.rs` | `inject_cache`, `begin_window`, `finish_window`, `present_token` made `pub(super)` for the annotation tests |
| `src/protocols/ext_workspace.rs` | `refresh` returns before touching any client unless the bookmark set, the active bookmark, the live outputs or a wl_output binding changed (`output_bound`, called from `OutputHandler::output_bound` in `src/handlers/mod.rs`); it used to walk every wl_output binding of every bar on every render pass |
| `src/state/redraw.rs` | `mark_dirty_for_surface` marks nothing for a window, widget or layer while a lock frame is rendered |
| `src/render/lifecycle.rs` | `post_render` gives windows and canvas widgets the 1 Hz heartbeat instead of full-rate frame callbacks while a lock frame is rendered (tests in `src/tests/layer_frame_gating.rs`) |

## Daemon

- one thread owns the board and takes messages from a channel: commands from the control socket,
  events from driftwm, window lists from driftwm's state feed, and a 300 ms autosave tick; std
  Unix sockets, `serde_json`, `clap`, and `driftly-config` for the settings
- a command that needs the pointer starts a pick and its reply is held until the pick's event
  arrives; `frame save` of an untitled frame holds its reply the same way (`naming`) until the
  title edit it started ends with `edited`, then saves under the typed title or fails on an
  empty one
- marks attach by window id at run time and by app id and title in the saved board; when the
  window list changes the daemon rebinds, and an unbound mark is left out of the list it sends
- the actions menu is built in `session/actions.rs` from the selected objects: every row is a
  `Command` exactly as the CLI parses it, on `Target::Selected`. Which rows show uses
  `Setting::fits`, the same rule `set` uses for its skips and errors (and `Restyle` for what it
  changes), so the two never disagree. The daemon keeps the commands under the menu's token and
  runs the chosen one through `Session::command`, the control socket's own entry, with
  `Responder::Notify`, which turns a failure into a desktop notification since no client waits;
  a command that answers later (a pick, a title edit) keeps that responder the same way.
  `driftly actions` answers when the menu opens
- linked notes (`linked.rs` for the files, `session/links.rs` for the board):
  - no file is touched on the board thread. Each job runs on its own short thread
    (`linked::spawn`) and posts `Msg::Linked(path, outcome)` back; a path has at most one job
    in flight, so a hung network share parks only its own thread and its own notes
  - a check compares the file's modified time, size and inode with the stamp of the last read or
    write and reads only when one differs; a file that is not UTF-8, not a regular file or longer
    than `MAX_FILE_TEXT` (65536 characters) is broken and not read (`Fault::Unusable`; a file that
    is gone is `Fault::Missing`). A write runs the same checks on the file before replacing it,
    so a file that changed into one the daemon cannot hold is never overwritten. One trailing
    newline is taken off on reading and put back on writing
  - `Links` keeps per path the stamp, the text the file holds as far as the daemon knows, the
    fault and a queued write; a later write replaces a queued one (last save wins) and a read that
    lands while a write is queued is ignored. An unusable path takes no write and drops a queued
    one; a missing path keeps a queued write but sends none until the next read of the path
  - every daemon change of a linked note's text reaches the file through one place, the start of
    `sync`: a note whose text differs from the known text queues a write and its twins on the
    same path take the text. The note being typed in (`typing`, set whenever the daemon sends
    `edit`) is skipped until `edited`. The first sight of a path adopts the board's text, and a
    loaded or pasted note takes the known text, so a stale copy is never written. An unusable
    path is skipped, so a change that reaches its note (undo, redo) stays on the board until a
    read succeeds and replaces it as any read does
  - typing and box clicks on a linked note wait for its read, then are refused while the path is
    broken (`cannot edit: REASON`, `cannot tick a box: REASON`); a double-click or box click
    answers through `Responder::Notify`, so its refusal becomes a notification
  - `unlink` clears the note's `file` in one step without touching the file, and drops the
    path's `Links` entry (a queued write included) once no note uses the path; `Links::forget`
    keeps only an in-flight job's busy mark, so a path never has two jobs. Undo and redo go
    through `Session::restore`, which compares the boards: a path a note lost is released the
    same way, and a note that gained a path joins like a pasted one (`join_links` takes the known
    text or adopts the board's, then reads with `History::retext`), so a relinked copy is never
    written over the file
  - reads happen at board load and paste (`History::retext` rewrites the stale copy in recorded
    steps instead of adding a step), and on a click or new selection, before typing, on a
    checkbox click, from Reload and `driftly refresh` (a changed text is one step; a batch joins
    the step it started while `History::mark` has not moved). A command waits for its paths in a
    `Waiter` with a deadline (1 s before typing starts on the copy, 5 s for replies), checked on
    every pass of the loop
  - writes go through `board::write_atomically`, shared with the board store: a temp file in the
    target's folder, fsync (skipped while a run writes the file, see "Runs"), the old mode, rename over the symlink's target. A file that is gone is
    never created; the text stays queued, is kept in `state.json` as `unsaved`, and is written by
    the next read of that path. At exit the daemon ends typing, takes the last `edited`, and waits
    up to 3 s for writes in flight
  - Link to file... asks `org.freedesktop.portal.FileChooser.OpenFile` over zbus's blocking API on
    its own thread (subscribing to the `Response` signal on the predicted request path first) and
    keeps the command's responder until `Msg::Portal` answers; a cancel answers `cancelled`.
    Show in folder calls `org.freedesktop.FileManager1.ShowItems`, else `xdg-open` on the folder;
    opening runs on a thread that answers the responder, since a spawn in a hung folder blocks
- the forgotten-key fallback is the menu's Hotkeys tab (`driftly menu hotkeys`, a rofi script
  mode in `rofi-driftly` that reads `driftly binds` and `config.reference.toml`); the bindings of
  the built-in modules carry a description each, whose `Frame:`, `Whiteboard:` or `Recording:`
  prefix is the row's category
- rofi 2 starts script modes detached (their parent is the user's systemd, not rofi), so
  `rofi-driftly` exports its own pid as `DRIFTLY_ROFI_PID` before it execs rofi, and every action
  waits on that pid to end before running; walking the parent chain finds no rofi

### Runs

Run blocks split in two: `runs.rs` holds the processes and knows nothing of the board or the
compositor (unit-tested with real `sh` runs), `session/runs.rs` holds what the board sees. Fences
are parsed once, in `driftly_core::fence` (`spec` for an info string, `run_blocks` for a text,
`runnable` for the button rule), on top of `code::blocks`, so the daemon, the menu and the
compositor count blocks the same way.

- one entry: every start (button, `driftly run`, the key, the menu) ends in `start_block`. A click
  (`run_wanted`) and the CLI go through `run_block` (`session/links.rs`) first, which reads a
  linked note in a `Then::Run` waiter: a read that changed the note drops the start
  (`waiter.changed`, as `Then::Toggle` does) and a broken note is refused with `refuse()`. While
  typing, `driftly run` without an id and a `run_wanted` for the note being typed in both ask the
  compositor with `typing` (`typed`) and go through `start_typed`, which refuses a broken note and
  starts the block under the cursor, or block N, from the typed text, without a read. A
  `run_wanted` for a running block stops it
- `start_block` checks the fence, the runner and that the block is not running, then `confirm`:
  a first start without `--yes` only arms the block for 3 s (`Ledger::armed`). Then the working
  folder, the environment and the target (`fence::Target`): none writes to `/dev/null`, `path:`
  to the file, `temp` to a note it makes or reuses (`Ledger::temps`), `temp:NAME` and `note:NAME`
  to the note with no file whose first line is `# NAME` (`titled`, lowest id, never the source
  note) or a new one, `file:NAME` to a note already linked to the path or, through `note_file`
  with `Placed::Output`, a new one placed when its file has been read (`output_placed`). A
  `Page` carries what an output needs (file, title, write mode, cap, whether a stop deletes
  it) into `Output` and through `Launch`. The one `Request::Query` that gives the source note's
  bounds (`query`, `bounds_in`) also places a new output note (`column`): right of the source by
  `GAP`, top aligned, walked down below every shown item its reserved rect (`file_note_fit`, else
  the source's size) overlaps, skipping connectors and items that enclose the source.
  `output_note` copies the source's style, color and font; a new output note gets its arrow,
  in the source's color, from `arrow()`, then `History::forget` drops the arrow's step, so the
  note and the arrow undo together, and the selection is put back
- `Runs::begin` starts one worker thread per run (256 KiB stack). A plain run gets
  `Command::process_group(0)`, one `std::io::pipe()` whose writer is cloned for stdout and
  stderr, stdin from `/dev/null`, the environment and the working folder; a spawn that meets
  `ETXTBSY` (the script was just written while another fork held it) is retried. The worker
  reads the pipe and posts `Msg::Run(run, Update)`: `Started(pid)`, `Output(text)` at most every
  250 ms and only when it changed, `WriteFailed`, `Failed` and `Exited(status, text)`. For a note
  the worker cleans the bytes (`Tail`: ANSI escape sequences, `\r` keeps the text after it,
  other control bytes) and keeps only the end, trimmed a quarter at a time at a line end; a file
  target is written raw by the worker itself, and a failed write stops the run
- the script goes to `$XDG_RUNTIME_DIR/driftly/runs/PID-RUN` (folder 0700, file 0700) and is
  removed when the worker ends. A `#!` first line is run directly, otherwise the interpreter
  from `whiteboard.runners`, else the built-in table, gets the script's path as its last argument
- stop: the worker shares a `Group { pid, stopping, ended }` with `Runs`. `stop` sends SIGTERM
  to the whole process group (`kill(-pid)`) and sets a deadline 2 s out (`GRACE`); `stop_due`
  sends SIGKILL when it passes. A stop that comes before the pid is known is applied when the
  pid arrives. The kill deadlines and the 3 s arming join `Session::patience`, and `expire` runs
  `stop_due` and `disarm_due`
- terminal: the worker makes a FIFO (0600) next to the script, opens it for reading without
  blocking, and starts `terminal.cmd` (with `{dir}`), `terminal.exec`, then `sh -c WRAPPER` with
  the FIFO, the folder, `env` with the run's variables and the script's command. The wrapper turns
  on job control (`set -m`) so the script gets its own process group, writes `pid N` from inside
  that group, then `exit N` after it, and waits for Enter. The run is followed through the FIFO
  only, EOF being its end, never through the terminal's own process, because a terminal like
  Ghostty may hand the window to another instance and exit at once
- output into a note (`show_output`, `put_output`): `runs::entry` formats the entry (time, state,
  a `text` fence longer than any backtick run in the output) and `runs::written` puts it after or
  in place of the text the note held when the run started (nothing for a note the run made),
  dropping the oldest part outside any code block when it does not fit. A named target's
  `# NAME` line is kept above that (`runs::below` strips it, `runs::room` takes it off the cap
  for both the entry and the trim) and put on top of a text that lacks it. The text is set on the board without an undo step, then
  `reconcile_links(Some(ids))` writes only that note's file (and copies the text to its twins),
  and `publish_only(ids)` patches only those items. Paths that a running output writes to are
  `Ledger::quick`, and their writes skip fsync (`write_atomically(.., durable: false)` through
  `linked::Job::Write`); the last write, once the run has ended, is durable again
- the run's end (`end_run`, `settle_output`) records the result in `Ledger::last` (passed: exit
  code 0, not stopped, no error), writes the final entry and runs `History::retext` once on every
  recorded copy of the note whose text the run wrote or started from (`Output::seen`, hashes), so
  undo never brings back a mid-run or pre-run copy. A `temp` note whose run was stopped is
  deleted instead, with the normal `remove` (one step). A failed start ends the same way, with
  the reason as the output
- the note being typed in is not written: its text waits in `Ledger::waiting`. `edited` tells
  `typed_out` whether typing changed the note. Unchanged, the waiting text is applied; changed,
  `Ledger::forget_output` detaches every run writing there, as when the note goes away (the run
  goes on, its output mapping, waiting text and temp entry are dropped, `tail` clears), and the
  typed text stays
- blocks: each block that a run, an arming, a result or a temp note refers to is remembered in
  `Ledger::seen` (info string, body, run block count, text hash). While any is, `sync()` calls
  `follow_blocks`, which skips the note being typed in and notes whose text hash is unchanged.
  With the same run block count the ordinal stays and the info and body are refreshed, so editing
  a running block's code keeps it running; with another count the block is found again by an exact
  info and body match (the old ordinal first when several match), and `Ledger::remap` moves the
  run, its arming, result, temp note and `Item.runs` mark to the new ordinal. A block found
  nowhere, or a note that is gone, stops its run as an `orphan` (no result is recorded, its
  ordinal is free) and drops the rest
- `switch()` (a board switch) and `shutdown()` call `leave_runs` before the board is saved: each
  output note gets its final entry (the output so far) through `settle_output`,
  so a linked one writes its file through reconcile, then `Ledger::leave` marks every run gone and
  stopped and drops results, arming, temp notes, remembered blocks and waiting output, so nothing
  is written into the new board. `shutdown()` also sets `closing`, which refuses new runs;
  the exit `flush` keeps the loop going while runs are alive (`Session::running`) or files are
  being written, for up to 3 s, so the SIGKILL 2 s after the SIGTERM is sent and the final
  entries reach their files before the daemon exits
- `driftly runs` lists `Ledger` state; `driftly stop` picks runs by note or block. Block numbers
  are 0-based inside the daemon and on the wire, 1-based in the CLI and its replies

### Frames

The daemon owns which frames are numbered and where the view goes; the compositor owns where
windows sit inside a frame (see Tiling above), draws the badge and answers `view`.

- the number lives on the frame shape (`slot`, omitted when empty, so boards written before keep
  loading and saving byte for byte); `Board::number` and `Board::claim` keep one frame per number,
  `insert_copies` clears it, `checkpoint` snapshots cover it, and a `changed` event keeps the
  daemon's number whatever the compositor sends back
- a frame's rectangle comes from the board and driftwm's window list (a frame around windows from
  their visual frames, an attached one from `window`)
- `fit` and `frame go` share one path: `view`, then IPC `Zoom` (capped at 1, the reply is the
  zoom driftwm applied) and `Camera`, offset so the target sits in the middle of the usable area;
  `frame go` remembers per output the view it left and where it landed, so a second press while
  the view is still there goes back (driftwm's own go-back is cleared by an IPC zoom)
- `frame send`, `frame move` and `frame tile` resolve the frame and the focused window here and
  forward as `send`, `shove` and `grid`; the daemon places no window itself and keeps no layout
  state. It sends the `whiteboard` table's `auto_tile`, `space_gap` and `frame_padding` as
  `tiling` at startup and after each config reload, together with `ui`
- with `focus_warps_pointer` the compositor moves the pointer to the focused window after an IPC
  `Move` or `Resize` of it and after a tiling placement, so the pointer stays with a window the
  layout moves; a warp only leaves
  the pointer's output for focus the user asked for (a bound action, IPC `Focus`, a taskbar or
  switcher activation), never for a window that opened, closed or was moved
- bookmark mirror: after every board change and every window list, each numbered frame's center
  is sent as `Bookmark { name: "N", to }` when it moved by a pixel or more, and a number without
  a frame has its bookmark deleted; the daemon lists the bookmarks once at startup, so the ones
  the compositor seeded or restored for 1 to 9 go too
- an ext-workspace activation reaches the daemon as `workspace { name }` while it is subscribed
  (without a subscriber the compositor runs `go-to-bookmark`); a name that is a numbered frame is
  visited without the toggle, any other name is passed back as `go-to-bookmark NAME`
- `--create` puts a new frame, the usable view's size at zoom 1, 200 px right of everything
  (windows and unattached annotations), level with the current view

### Saved frames

A saved frame (`driftly frame save|paste|rename|forget`) is not driftwm's own session file.

- `frames/TITLE.json` beside `boards/` is a `Snapshot`, named by the frame's title (any 1 to 64
  characters without `/`, not starting with `.`): the board's fields (`version`,
  `next_id`, `objects`, the same `Object` type) plus `size` (the frame) and `windows` (`id` from
  1, `app_id`, `title`, `frame` the visual frame, `content` the content rectangle, `csd`), all
  relative to the frame's top-left corner, Y down. The frame is object 1 and ids run from 1.
  `Store` is generic over a `Document` (`Board`, `Snapshot`), so both are read, written, listed
  and moved aside when unreadable the same way
- the title is the identity: `frame save` overwrites the file of the frame's title, `frame
  rename` rewrites the title inside the file with the file name, and `frame list` leaves out a
  saved frame whose title is a frame on the board
- a `Binding` gains two fields, written only when set, so older boards load and save byte for
  byte: `saved`, the saved window a mark refers to (saved frame files only), and `at`, the bound
  window's frame center when it was last seen
- membership (`snapshot::capture`) works on a `Resolution`: the `query` bounds, origins and
  routed ends, the same whether the board is shown or hidden
- windows come from driftwm's `State` (which already leaves out fullscreen and pinned windows),
  without widgets and stand-ins, plus `window` for the content rectangle and `csd`
- paste: one `standin` request per saved window (a refused one is skipped and its marks go to the
  canvas), `snapshot::copies` translates and binds, `Board::insert_copies` gives fresh ids, joins
  arrows and clears the frame number, all in one `checkpoint`
- undo (`history.rs`): a step is the board snapshot plus the placeholders the step created. Undo
  sends `dismiss` with them and keeps for redo only those driftwm closed (still dormant); redo
  creates those again with `standin` and rewires their new ids in that step and in every later
  redo step
- rebind never takes a title from a stand-in (its title is empty). A binding whose window is gone
  takes an open window with its app id and title, else the stand-in of its app id nearest to
  `at`, ties to the lowest id, so the choice is deterministic
- `frame launch` sends driftwm's `Relaunch` for each stand-in whose center is in the frame
  `frame tile` would use

## Plan

### Phase 0: groundwork

1. Fork driftwm at the newest tagged release (`v0.21.0`, the version installed on this machine).
2. Build the fork and run it in the test stack through `PATH`.
3. Baseline: one run of driftwm's `test` stage. The soak stage is skipped; upstream CI already
   ran it on the tag, and it wants the machine to itself.

Builds run as `nice -n 19 cargo build -j 8`, a third of the cores, so the desktop stays usable.

### Phase 1: spikes (go or no-go before committing)

| Spike | Question | Pass |
|---|---|---|
| S1 | One rectangle anchored to a window, layer `attached`, driven over IPC | No lag in screenshots during window drags and camera pans; covered by a window stacked above; present in a screencast |
| S2 | Stroke rendering: CPU raster into `MemoryRenderBuffer` versus a GLES shader | Crisp at zoom 1 and 0.5 and at scale 1.5; frame time with 200 items; GPU memory versus the Python version, including a 4000 px diagonal connector |
| S3 | Note editing through a keyboard intercept with cosmic-text `Editor` | Typing, selection, clipboard paste, focus handback without camera moves |
| S4 | Draw-on reveal of an elbow connector | Smooth at 60 Hz, CPU back to zero after the animation |

Expectations and fallbacks:

- S2: a CPU buffer per item costs memory in proportion to the item's bounding box (the Python
  version's problem) and has to be redrawn per zoom. Expected outcome: shaders for strokes and
  shapes, CPU raster only for text. Fallback if a shader cannot express a kind (freehand):
  CPU raster clipped to the viewport.
- S3: if in-compositor editing fails on clipboard paste or focus handback, notes are still drawn
  by the compositor and their text is edited in a small client popup that sends the result over
  IPC.

### Spike results (2026-11-23)

All four passed. The spike code is kept for reference in `docs/spike/` (the patch to upstream
files plus the new files); the fork's working tree now holds the slice 1 implementation instead.
The note editor in `docs/spike/annotations/notes.rs` is the starting point for slice 3.
Measured in the test stack: nested winit backend, 1600x900, AMD iGPU.

| Spike | Result |
|---|---|
| S1 | Pass. A rectangle attached to a window kept the same pixel offset from it in every captured frame: mid camera animation, during a held pointer drag, and at zoom 0.5. A window stacked above covered it; an `above` item stayed on top; a `below` item was hidden under windows. Present in driftwm's own screencopy (grim inside the stack). |
| S2 | Pass, shader route. 200 arrows (934 elements) cost 0.50 ms to compose and 0.37 ms to submit per frame while panning at 59 fps, against 0.004 ms and 0.06 ms empty. A 5657 px diagonal is 34 elements and added no GPU memory (56.0 MiB before and after). Idle: zero damaged frames. Crisp at zoom 1, 0.73 and 0.5. The CPU route was not built: its cost is the bounding box times 4 bytes per item (64 MiB for a 4000 px diagonal), the Python version's problem. |
| S3 | Pass. Typing, shift-selection and replace, Enter, Backspace, Home and End, clipboard paste from a client, and Escape. The focused application received no key while a note was edited and received keys again after Escape; camera and zoom never changed. Typing 20 characters damaged 23 frames; an edited or shown note at rest damages none. A note attached to a window moves with it. |
| S4 | Pass. An elbow connector and a dashed line drew themselves on over 900 ms (57 damaged frames including the settle), then zero damaged frames. |

How each was built, for Phase 2:

- Strokes: one `PixelShaderElement` per straight piece with a capsule signed-distance shader.
  A piece whose bounding box would be large (a diagonal) is split so the smaller side of each
  piece's box is at most 128 px, which keeps fill cost proportional to length. Uniforms carry the
  arc length at the piece start, so dashes and the reveal front are continuous across pieces and
  corners. Coordinates are converted the way `border_uniforms_precise` does, from the element's
  rounded post-zoom rectangle, so pieces meet exactly at fractional zoom.
- Translucent strokes: each piece subtracts the previous piece's coverage so joints do not
  double-blend. At fractional zoom a faint mark remains at joints; computing the piece as
  `coverage(min(d, d_prev)) - coverage(d_prev)` removes it.
- Arrowheads in the spike are two short stroke pieces (an open chevron). A filled head needs a
  triangle shader.
- Reveal: `Annotations::finish_reveals` is called from `tick_window_animations_at`, the tick both
  backends share, and marks outputs dirty while a reveal runs.
- Notes: a cosmic-text `Editor` per note, drawn with `Editor::draw` into a `MemoryRenderBuffer`
  (premultiplied Abgr8888) only when text, cursor or selection change, pushed as the existing
  `Decoration` element. `driftwm::text` gained one public function, `with_text_engine`, exposing
  the shared `FontSystem` and `SwashCache`.
- Keyboard: one branch in the `keyboard.input` filter, after the compositor binding lookups, so
  bindings keep working while a note is edited. Keyboard focus is not changed; keys are
  intercepted and their releases suppressed through `suppressed_keys`.
- Paste: `request_data_device_client_selection` into a pipe, read without blocking by a calloop
  `Generic` source, capped at 1 MiB, tried for `text/plain;charset=utf-8`, `text/plain`,
  `UTF8_STRING`, `STRING`.
- The shader is compiled lazily from `compose_frame`, which avoids a hook in each backend.

Not covered by the spikes, to do in Phase 2:

- key repeat while editing a note (the compositor intercepts the key, so the client-side repeat
  does not apply; driftwm's `held_action` repeat is the mechanism to extend)
- copy and cut from a note (`set_data_device_selection` plus `SelectionHandler::send_selection`)
- pointer hit-testing, clicking into a note, grabs and pick sessions
- notes rastered at the output scale; the spike rasters at scale 1
- output scale 1.5 was not run directly (the nested output follows its host's scale); zoom 0.73
  and 0.5 exercise the same fractional scale path
- GPU time was not measured, only CPU time per frame; fill is small by construction
- `driftwm msg screenshot` (the canvas screenshot) builds its own element list at
  `src/render/mod.rs` line 316 and does not include annotations
- the frame counters added to `DebugCounters` and `src/backend/winit.rs` are test
  instrumentation for the nested backend only

Test stack notes:

- VERIFIED on stock driftwm too: in the nested backend every grim capture logs `BAD_SURFACE
  eglQuerySurface`, and a capture taken while frames are being presented logs `BAD_ALLOC` and
  `Submit error: ContextLost`. It recovers on the next frame. Not caused by the fork.
- A GTK text field with keyboard focus damages about 37 frames per second on its own (cursor
  blink fade), so idle measurements use an empty canvas.

### Phase 2: slices

Each slice goes end to end (core types, compositor drawing and input, daemon command,
persistence, undo) and is usable when it lands, so the protocol is exercised by its real
consumer from the first slice:

1. Marks: rectangle, ellipse, underline, frame, freehand; layers; pick sessions; selection, drag
   and reshape; boards, undo, pen, config and scale. Done 2026-11-23: 22 core, 8 daemon and 7
   in-compositor unit tests, 33 end-to-end tests. Owed to slice 3: typing a frame's title in place.
2. Connectors: anchors, the three routes, labels, heads, dash. Done 2026-11-23: 34 core, 8 daemon
   and 11 in-compositor unit tests, 45 end-to-end tests. Owed to slice 3: typing a label in place.
3. Notes: drawing, in-place editing, both styles; typing titles and labels in place. Done
   2026-11-23.
4. Presenting: laser, lock, hide, fit. Done 2026-11-23: 34 core, 8 daemon and 16 in-compositor
   unit tests, 58 end-to-end tests.

Compositor parts get in-process fixture tests and pixel tests; the daemon gets unit tests; the
Python repo's integration tests are ported per slice as black-box tests through
`QueryAnnotations`.

### Phase 3: switch over

Install the fork as a separate session entry (`driftly`) next to stock driftwm and Hyprland,
use it for real recordings, then retire the Python version.

## Risks

| Risk | Mitigation |
|---|---|
| The fork is permanent, so every driftwm release needs a rebase | narrow hook surface, rebase routine, stay on tagged releases |
| A compositor bug ends the whole session | validation and limits on every request, no `unwrap` in the module, proptests on IPC input, daily use in the separate `driftly` session before it replaces stock driftwm |
| Frequent driftwm releases (12 between July and late October 2026) conflict with the fork | rebase per release while the diff is small; stay on a tagged release, not `main` |
| Stroke rendering cost at high item counts | S2 decides the technique; cache per item and zoom bucket |
| No input-method composition in note editing | accepted; revisit if needed |
| cosmic-text 0.19 joins two decorated runs with equal decoration data across the plain glyphs between them (two links on a line shared one underline) | every decorated span carries its index in the unused overline color; remove when cosmic-text checks that the runs touch |
| Building and testing load the machine | builds at low priority on 8 cores; one full test run per milestone, failing modules rerun alone; no soak, load or mutation runs |
