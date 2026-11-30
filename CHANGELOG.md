# Changelog

- The compositor no longer crashes when the primary GPU's renderer is
  unavailable (e.g. after unplugging the primary GPU): dmabuf imports fail
  cleanly and `driftwm msg screenshot` returns an error instead of aborting.
- Screencopy and image-copy-capture to shm buffers now read pixels back on the
  GPU that owns the offscreen texture, fixing captures of secondary-GPU
  outputs.
- Blur is not yet implemented on outputs driven by a secondary GPU (#190):
  windows there render without blur instead of with a broken one.
