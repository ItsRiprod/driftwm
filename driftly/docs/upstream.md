# Upstream proposal draft (not filed)

Draft of a driftwm issue proposing a compositor-drawn annotation layer. Review and file it
yourself; file the feed dedupe issue
(`~/Documents/Claude/driftmark/docs/upstream-driftwm-feed-dedupe.md`, in the old Python project,
which may no longer exist) first, since it stands alone.

---

**Title:** Proposal: compositor-drawn annotation layer (shapes, connectors, text) anchored to the canvas or windows

**Summary**

A small IPC-driven display list of vector annotations (rectangles, ellipses, lines, connectors,
text labels) that driftwm draws in the same frame as windows. Each item is anchored to a canvas
point or a window and sits below windows, directly above a specific window, or above all canvas
windows. The use case is presenting and teaching on the canvas: pointing at windows, connecting
them, and marking regions while recording.

**Why not external widget windows** (the approach suggested in #155)

I built the external version: a GTK daemon whose annotations are widget windows plus a
layer-shell overlay for marks above windows. It works, with limits that come from living outside
the compositor:

- Marks above windows must live on a screen-space overlay, re-projected from the state feed, so
  they trail the canvas by one to two frames while it pans (about 200 px at the peak of an
  animated camera jump).
- Connectors anchored to windows follow one frame late, because the client learns of a move
  only after the frame that shows it.
- Widgets are always below normal windows, so nothing canvas-space can sit above a window.
- Each annotation is its own client window with its own buffers, which adds up in GPU memory.
- Every window operation has to ignore annotation windows (the point made in #344).
- The subscription feed can drop the final state after motion (separate issue: <link>).

**Proposal**

- A lib module with the item model and IPC types, smithay-free and unit-tested.
- IPC: replace or patch the list, set lock and hide flags, and a separate subscription for
  interaction events so existing `Subscribe` clients are unaffected.
- Rendering: one bucket below widgets, one between closing and normal windows, and items attached
  to a window pushed with that window's elements.
- Input: items hit-test in `focus_cascade` like compositor chrome; drags are a pointer grab.
- Limits on counts, sizes and coordinates; bad input is refused, never a panic.
- No config needed; nothing changes for users who never send an annotation request.

It would land as several small PRs (model and IPC, rendering, anchors, input), each with
fixture and pixel tests. Happy to adjust the scope, for example starting with non-interactive
items only, if that fits driftwm better.
