local function driftly(command)
  return dl.dsp.spawn("driftly --notify " .. command)
end

dl.on("driftly.start", function()
  dl.exec_cmd("driftly daemon")
end)

dl.bind("MOD + ALT + space", driftly("mode toggle"), { description = "Whiteboard: whiteboard mode on or off (plain keys draw, ? lists them, Escape steps back)" })
dl.bind("MOD + ALT + n", driftly("note"), { description = "Whiteboard: note at the pointer, start typing" })
dl.bind("MOD + ALT + SHIFT + n", driftly("note --sticky"), { description = "Whiteboard: sticky note at the pointer" })
dl.bind("MOD + ALT + f", driftly("mark frame"), { description = "Whiteboard: frame (drag one out, or click a window)" })
