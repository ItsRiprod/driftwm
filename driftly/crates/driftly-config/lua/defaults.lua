local function moved(keys, action, description)
  dl.unbind("ALT + " .. keys, { on = "window" })
  dl.bind("SUPER + ALT + " .. keys, action, { on = "window", description = description })
end

moved("mouse:left", dl.dsp.move_window(), "Move the window")
moved("SHIFT + mouse:left", dl.dsp.move_snapped_windows(), "Move the window and its cluster")
moved("mouse:right", dl.dsp.resize_window_snapped(), "Resize the window, its cluster gives way")
moved("SHIFT + mouse:right", dl.dsp.resize_window(), "Resize the window alone")
moved("mouse:middle", dl.dsp.maximize_window_snapped(), "Maximize or restore, its cluster moves along")
moved("SHIFT + mouse:middle", dl.dsp.maximize_window(), "Maximize or restore the window alone")
