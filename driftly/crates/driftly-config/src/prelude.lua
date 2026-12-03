local site, state = ...

local dl = {}
_G.dl = dl

local function fail(message)
  error(site() .. ": " .. message, 0)
end

local function is_array(value)
  if type(value) ~= "table" then return false end
  local count = 0
  for _ in pairs(value) do count = count + 1 end
  return count > 0 and count == #value
end

local function check_value(value, path)
  local kind = type(value)
  if kind == "table" then
    local array = is_array(value)
    for key, item in pairs(value) do
      if not array and type(key) ~= "string" then fail(path .. " mixes list items with named options") end
      check_value(item, path .. "." .. tostring(key))
    end
  elseif kind ~= "string" and kind ~= "number" and kind ~= "boolean" then
    fail(path .. " is a " .. kind .. "; options take strings, numbers, booleans and tables")
  end
end

local function expect(value, kind, what)
  if type(value) ~= kind then fail(what .. " must be a " .. kind) end
end

local reserved = {
  autostart = 'dl.on("driftly.start", function() dl.exec_cmd("...") end)',
  env = "dl.env(name, value)",
  outputs = "dl.monitor({ output = ..., ... })",
  window_rules = "dl.window_rule({ match = { ... }, ... })",
  keybindings = "dl.bind(keys, dispatcher)",
}
local binding_sections = {
  mouse = 'dl.bind("MOD + mouse:left", dispatcher, { on = ... })',
  gestures = "dl.gesture({ fingers = ..., direction = ..., action = ... })",
  touch = "dl.gesture({ touch = true, fingers = ..., direction = ..., action = ... })",
}
local binding_contexts = { ["on-window"] = true, ["on-canvas"] = true, anywhere = true }

local function merge(into, from, path)
  for key, value in pairs(from) do
    if type(key) ~= "string" then fail((path == "" and "dl.config" or path) .. " takes named options") end
    local here = path == "" and key or path .. "." .. key
    if path == "" and reserved[key] then fail(key .. " is set with " .. reserved[key]) end
    if binding_sections[path] and binding_contexts[key] then fail(here .. " is set with " .. binding_sections[path]) end
    if type(value) == "table" and not is_array(value) then
      if type(into[key]) ~= "table" or is_array(into[key]) then into[key] = {} end
      state.sites[here] = site()
      merge(into[key], value, here)
    else
      check_value(value, here)
      into[key] = value
      state.sites[here] = site()
    end
  end
end

function dl.config(options)
  expect(options, "table", "dl.config's argument")
  merge(state.settings, options, "")
end

function dl.env(name, value)
  expect(name, "string", "the variable name")
  expect(value, "string", "the value of " .. name)
  state.env[name] = value
end

local starting = 0

function dl.on(event, handler)
  if event ~= "driftly.start" then fail('dl.on knows one event, "driftly.start"') end
  expect(handler, "function", "the handler")
  starting = starting + 1
  handler()
  starting = starting - 1
end

function dl.exec_cmd(command)
  expect(command, "string", "the command")
  if starting == 0 then fail('dl.exec_cmd runs programs at startup: call it inside dl.on("driftly.start", function() ... end)') end
  state.autostart[#state.autostart + 1] = command
end

local dispatchers = setmetatable({}, { __mode = "k" })

dl.dsp = setmetatable({}, {
  __index = function(_, name)
    if type(name) ~= "string" then return nil end
    local action = name == "exec_cmd" and "exec" or (name:gsub("_", "-"))
    return function(...)
      local words = { action }
      for i = 1, select("#", ...) do
        local arg = select(i, ...)
        if type(arg) ~= "string" and type(arg) ~= "number" then
          fail("dl.dsp." .. name .. " takes strings and numbers")
        end
        words[#words + 1] = tostring(arg)
      end
      local dispatcher = setmetatable({}, { __tostring = function() return table.concat(words, " ") end })
      dispatchers[dispatcher] = table.concat(words, " ")
      return dispatcher
    end
  end,
  __newindex = function() fail("dl.dsp is read-only") end,
})

local function action_of(value, what)
  local action = dispatchers[value]
  if not action then fail(what .. ' must be a dispatcher such as dl.dsp.exec("ghostty")') end
  return action
end

local contexts = { window = "on-window", canvas = "on-canvas", anywhere = "anywhere" }

local function context_of(on)
  if on == nil then return "anywhere" end
  local context = contexts[on]
  if not context then fail('on must be "window", "canvas" or "anywhere"') end
  return context
end

local function options(opts, allowed)
  if opts == nil then return {} end
  expect(opts, "table", "the options")
  for key in pairs(opts) do
    if not allowed[key] then fail("unknown option " .. tostring(key)) end
  end
  return opts
end

local function description_of(opts)
  local description = opts.description or opts.desc
  if description ~= nil then expect(description, "string", "description") end
  return description
end

local function split_keys(keys, what)
  if type(keys) ~= "string" or not keys:find("%S") then fail(what .. ' must be a string such as "SUPER + Q"') end
  local parts = {}
  for part in keys:gmatch("[^+]+") do parts[#parts + 1] = part:match("^%s*(.-)%s*$") end
  return parts
end

local function key_trigger(keys)
  local parts = split_keys(keys, "keys")
  local key = table.remove(parts)
  for i, part in ipairs(parts) do parts[i] = part:lower() end
  local button = key:match("^[Mm][Oo][Uu][Ss][Ee]:(.+)$")
  if button then
    key = button:lower()
  elseif #key == 1 then
    key = key:lower()
  end
  parts[#parts + 1] = key
  return table.concat(parts, "+"), button ~= nil
end

local function record(kind, section, context, trigger, action, description)
  state.ops[#state.ops + 1] = {
    kind = kind,
    section = section,
    context = context,
    trigger = trigger,
    action = action,
    description = description,
    site = site(),
  }
end

local bind_options = { description = true, desc = true, on = true }

function dl.bind(keys, dispatcher, opts)
  opts = options(opts, bind_options)
  local trigger, mouse = key_trigger(keys)
  local action = action_of(dispatcher, "the action for " .. tostring(keys))
  if mouse then
    record("bind", "mouse", context_of(opts.on), trigger, action, description_of(opts))
  else
    if opts.on ~= nil then fail("on only applies to mouse bindings") end
    record("bind", "keybindings", nil, trigger, action, description_of(opts))
  end
end

local gesture_fields = {
  fingers = true, direction = true, action = true, mods = true, on = true, touch = true,
  description = true, desc = true,
}

local function gesture_trigger(spec)
  expect(spec, "table", "the gesture")
  for key in pairs(spec) do
    if not gesture_fields[key] then fail("dl.gesture has no field " .. tostring(key)) end
  end
  if math.type(spec.fingers) ~= "integer" then fail("fingers must be a whole number") end
  expect(spec.direction, "string", 'direction (such as "swipe" or "pinch-in")')
  local trigger = spec.fingers .. "-finger-" .. spec.direction:lower()
  if spec.mods ~= nil then
    if spec.touch then fail("touch gestures take no mods") end
    local mods = split_keys(spec.mods, "mods")
    for i, mod in ipairs(mods) do mods[i] = mod:lower() end
    trigger = table.concat(mods, "+") .. "+" .. trigger
  end
  return spec.touch and "touch" or "gestures", context_of(spec.on), trigger
end

function dl.gesture(spec)
  local section, context, trigger = gesture_trigger(spec)
  record("bind", section, context, trigger, action_of(spec.action, "the gesture's action"), description_of(spec))
end

function dl.unbind(keys, opts)
  if type(keys) == "table" then
    if keys.action ~= nil then fail("dl.unbind takes the gesture without an action") end
    local section, context, trigger = gesture_trigger(keys)
    record("unbind", section, context, trigger)
    return
  end
  opts = options(opts, { on = true })
  local trigger, mouse = key_trigger(keys)
  if mouse then
    record("unbind", "mouse", context_of(opts.on), trigger)
  else
    if opts.on ~= nil then fail("on only applies to mouse bindings") end
    record("unbind", "keybindings", nil, trigger)
  end
end

function dl.monitor(spec)
  expect(spec, "table", "dl.monitor's argument")
  expect(spec.output, "string", 'output (the connector name such as "DP-1", or "*")')
  local rule = { name = spec.output }
  for key, value in pairs(spec) do
    if key == "name" then fail("dl.monitor names the connector with output") end
    if key ~= "output" then
      check_value(value, "dl.monitor." .. tostring(key))
      rule[key] = value
    end
  end
  if type(spec.position) == "string" and spec.position ~= "auto" then
    local x, y = spec.position:match("^%s*(%-?%d+)%s*x%s*(%-?%d+)%s*$")
    if not x then fail('position must be "auto", "XxY" such as "0x1080", or { x, y }') end
    rule.position = { math.tointeger(tonumber(x)), math.tointeger(tonumber(y)) }
  end
  state.sites["outputs[" .. #state.outputs .. "]"] = site()
  state.outputs[#state.outputs + 1] = rule
end

local match_fields = { class = "app_id", app_id = "app_id", title = "title" }

function dl.window_rule(spec)
  expect(spec, "table", "dl.window_rule's argument")
  local rule = {}
  for key, value in pairs(spec) do
    if key == "name" then
      expect(value, "string", "name")
    elseif key == "match" then
      expect(value, "table", "match")
      for field, pattern in pairs(value) do
        local target = match_fields[field]
        if not target then fail("match takes class and title") end
        expect(pattern, "string", "match." .. field)
        rule[target] = pattern
      end
    else
      check_value(value, "dl.window_rule." .. tostring(key))
      rule[key] = value
    end
  end
  if rule.app_id == nil and rule.title == nil then fail("dl.window_rule needs match = { class = ..., title = ... }") end
  state.sites["window_rules[" .. #state.rules .. "]"] = site()
  state.rules[#state.rules + 1] = rule
end

local raw_loadfile, searchpath, preload_searcher = loadfile, package.searchpath, package.searchers[1]

loadfile = function(path, ...)
  if type(path) == "string" then
    local file = io.open(path)
    if file then
      file:close()
      state.files[#state.files + 1] = path
    end
  end
  return raw_loadfile(path, ...)
end

dofile = function(path)
  expect(path, "string", "dofile's path")
  local chunk, err = loadfile(path)
  if not chunk then error(err, 0) end
  return chunk()
end

package.searchers = {
  preload_searcher,
  function(name)
    local path, err = searchpath(name, package.path)
    if not path then return err end
    local chunk, load_err = loadfile(path)
    if not chunk then error(load_err, 0) end
    return chunk, path
  end,
}
