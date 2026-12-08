---@meta

---@class driftly.dl
---@field dsp driftly.Dispatchers driftwm's actions for dl.bind and dl.gesture, named with dashes as underscores
dl = {}

---Sets options: driftwm's, as config.reference.toml documents them, and the whiteboard's. Calls merge.
---@param options driftly.Config
function dl.config(options) end

---Sets an environment variable for the session.
---@param name string
---@param value string
function dl.env(name, value) end

---Runs the handler when the event fires.
---@param event driftly.Event
---@param handler fun()
function dl.on(event, handler) end

---Starts a program at login; call it inside dl.on("driftly.start", function() ... end).
---@param command string
function dl.exec_cmd(command) end

---Binds a key or a mouse button: modifiers and a key joined by +, such as "SUPER + Q", or "ALT + mouse:left".
---@param keys string
---@param dispatcher driftly.Dispatcher
---@param opts? driftly.BindOptions
function dl.bind(keys, dispatcher, opts) end

---Removes a binding, also one of driftwm's defaults: keys as for dl.bind, or a gesture without its action.
---@param keys string|driftly.GestureTrigger
---@param opts? driftly.UnbindOptions
function dl.unbind(keys, opts) end

---Binds a trackpad gesture, or a touchscreen gesture with touch = true.
---@param spec driftly.Gesture
function dl.gesture(spec) end

---Configures an output.
---@param spec driftly.Monitor
function dl.monitor(spec) end

---Adds a window rule; every matching rule applies, later ones win.
---@param spec driftly.WindowRule
function dl.window_rule(spec) end

---@class driftly.BindOptions
---@field on? driftly.Context Where a mouse binding applies (default "anywhere"); keys take none
---@field description? string Shown in the cheatsheet
---@field desc? string Same as description

---@class driftly.UnbindOptions
---@field on? driftly.Context Where the mouse binding applied

---@class driftly.GestureTrigger
---@field fingers integer
---@field direction driftly.GestureType|driftly.TouchGestureType
---@field mods? string Modifiers joined by +, such as "SUPER"; touch gestures take none
---@field on? driftly.Context
---@field touch? boolean A touchscreen gesture instead of a trackpad one
---@field description? string Shown in the cheatsheet
---@field desc? string Same as description

---@class driftly.Gesture: driftly.GestureTrigger
---@field action driftly.Dispatcher

---@class driftly.WindowMatch
---@field class? string The app id: exact, a glob with *, or a /regex/
---@field title? string The window title: exact, a glob with *, or a /regex/

---@class driftly.Dispatcher

---@class driftly.Dispatchers
---@field center_nearest fun(dir?: driftly.Direction|string): driftly.Dispatcher park the nearest window that way at focus_placement; Mouse: park the nearest window in the drag's pan sense (drag right looks left)
---@field center_window fun(): driftly.Dispatcher park the focused window at focus_placement, zoomed to show it whole (a filled window returns to its fill view)
---@field close_window fun(): driftly.Dispatcher close the focused window
---@field cycle_windows fun(arg: "forward"|"backward"|string): driftly.Dispatcher forward: Alt-Tab style window cycling; backward: reverse cycle
---@field exec fun(cmd: string|integer): driftly.Dispatcher launch an app (loading cursor; exits fullscreen)
---@field exec_cmd fun(cmd: string|integer): driftly.Dispatcher Same as exec
---@field exec_launcher fun(): driftly.Dispatcher launch $LAUNCHER, else the first launcher found
---@field exec_terminal fun(): driftly.Dispatcher launch $TERMINAL, else the first terminal found
---@field fill_window fun(): driftly.Dispatcher grow the focused window into the free space around it; again to restore
---@field fit_window fun(): driftly.Dispatcher maximize the focused window edge to edge; again to restore
---@field fit_window_snapped fun(): driftly.Dispatcher fit-window, moving its snap cluster along
---@field focus_center fun(): driftly.Dispatcher focus the window under the pointer and park it; a pin is focused in place; with none there, center-window
---@field focus_nearest fun(dir?: driftly.Direction|string): driftly.Dispatcher focus the nearest window that way (see focus_placement); Mouse: focus-nearest in the drag's pan sense
---@field go_to_bookmark fun(name: string|integer): driftly.Dispatcher jump to a bookmark
---@field grow_window fun(dir: driftly.Direction|string): driftly.Dispatcher push the focused window's `<dir>` edge out by resize_step screen px
---@field home_toggle fun(): driftly.Dispatcher jump to the origin and back
---@field move_snapped_windows fun(): driftly.Dispatcher Mouse: drag the window and its snap cluster; Gesture: swipe or doubletap-swipe
---@field move_to_bookmark fun(name: string|integer): driftly.Dispatcher move the focused window to a bookmark
---@field move_to_snap fun(dir: "up"|"down"|"left"|"right"|string): driftly.Dispatcher move the focused window to the next snap stop that way, else by nudge_step screen px; never onto another window
---@field move_window fun(): driftly.Dispatcher Mouse: drag the window; Gesture: swipe or doubletap-swipe
---@field nudge_window fun(dir: driftly.Direction|string): driftly.Dispatcher move the focused window by nudge_step screen px
---@field pan_viewport fun(dir?: driftly.Direction|string): driftly.Dispatcher pan by pan_step screen px; Mouse: drag or scroll to pan the camera; Gesture: swipe
---@field quit fun(): driftly.Dispatcher exit the compositor
---@field reload_config fun(): driftly.Dispatcher hot-reload the config file
---@field resize_to_snap fun(dir: "up"|"down"|"left"|"right"|string): driftly.Dispatcher right/down grow the right/bottom edge to the next snap stop, never over a window; left/up pull it back to the previous stop, else by resize_step screen px
---@field resize_window fun(): driftly.Dispatcher Mouse: drag-resize the window; Gesture: swipe or doubletap-swipe
---@field resize_window_snapped fun(): driftly.Dispatcher Mouse: drag-resize, carrying the snap cluster; Gesture: swipe or doubletap-swipe
---@field send_cursor_to_output fun(dir: driftly.Direction|string): driftly.Dispatcher move the cursor to the adjacent output
---@field send_to_output fun(dir: driftly.Direction|string): driftly.Dispatcher move the focused window to the adjacent output
---@field set_bookmark fun(name: string|integer): driftly.Dispatcher save the view's center as a bookmark
---@field set_trackpad fun(arg: "on"|"off"|"toggle"|string): driftly.Dispatcher on|off|toggle: turn every trackpad on or off for this session
---@field shrink_window fun(dir: driftly.Direction|string): driftly.Dispatcher pull the focused window's `<dir>` edge in by resize_step screen px
---@field spawn fun(cmd: string|integer): driftly.Dispatcher run a command (no loading cursor; keeps fullscreen)
---@field suspend_window fun(): driftly.Dispatcher close the focused window, leaving a suspended stand-in (needs a .desktop entry or a relaunch command); on a stand-in, dismiss it
---@field switch_layout fun(target: "next"|"prev"|string|integer): driftly.Dispatcher keyboard layout: next, prev, or a 0-based index
---@field toggle_cursor_pan fun(): driftly.Dispatcher toggle bare-cursor edge-pan (see [navigation.edge_pan])
---@field toggle_decoration fun(mode: "server"|"minimal"|"none"|string): driftly.Dispatcher switch the focused window to server, minimal or none (the decoration rule's modes); again to return to the mode it opened with. Windows in client mode, and fit, fill, fullscreen, pinned or widget windows, are left alone
---@field toggle_fullscreen fun(): driftly.Dispatcher toggle the focused window fullscreen
---@field toggle_pin_to_screen fun(): driftly.Dispatcher pin the focused window to the screen, ignoring pan and zoom
---@field zoom fun(): driftly.Dispatcher Mouse: drag or scroll to zoom; Gesture: pinch
---@field zoom_in fun(): driftly.Dispatcher step zoom in
---@field zoom_out fun(): driftly.Dispatcher step zoom out
---@field zoom_reset fun(): driftly.Dispatcher zoom to 1.0
---@field zoom_to_fit fun(): driftly.Dispatcher zoom out to show every window
---@field zoom_to_fit_snapped fun(): driftly.Dispatcher zoom to the focused window's snap cluster

---@alias driftly.Context
---| '"window"'
---| '"canvas"'
---| '"anywhere"'

---@alias driftly.Event
---| '"driftly.start"'

---@alias driftly.Direction
---| '"up"'
---| '"down"'
---| '"left"'
---| '"right"'
---| '"up-left"'
---| '"up-right"'
---| '"down-left"'
---| '"down-right"'

---@alias driftly.GestureType
---| '"swipe"'
---| '"doubletap-swipe"'
---| '"pinch"'
---| '"pinch-in"'
---| '"pinch-out"'
---| '"hold"'

---@alias driftly.TouchGestureType
---| '"swipe"'
---| '"pinch"'
---| '"pinch-in"'
---| '"pinch-out"'
---| '"tap"'
---| '"doubletap"'
---| '"doubletap-swipe"'
---| '"doubletap-hold-swipe"'
---| '"hold-swipe"'

---@alias driftly.Action "center-window"|"close-window"|"exec-launcher"|"exec-terminal"|"fill-window"|"fit-window"|"fit-window-snapped"|"focus-center"|"home-toggle"|"quit"|"reload-config"|"suspend-window"|"toggle-cursor-pan"|"toggle-fullscreen"|"toggle-pin-to-screen"|"zoom-in"|"zoom-out"|"zoom-reset"|"zoom-to-fit"|"zoom-to-fit-snapped"|string

---@class driftly.ConfigSession
---@field suspend_on_close? boolean Suspend instead of close when the app closes a window (title bar ×, in-app quit). close-window, `msg close` and taskbar closes still close. Per window: the `suspend_on_close` rule. Default: false
---@field restore_windows? boolean|number|"relaunch" Bring windows still open at logout back on the next launch (they need a .desktop entry or a relaunch command). Per window: the `restore_windows` rule. true — as suspended windows you relaunch when you want them "relaunch" — as suspended windows that relaunch at session start false — not at all Default: true
---@field restore_camera? boolean Restore each output's camera and zoom on the next launch. Default: true
---@field restore_bookmarks? boolean Keep bookmarks changed at runtime (set-bookmark, `msg bookmark`) across restarts. Default: true

---@class driftly.ConfigInputKeyboard
---@field repeat_rate? integer keys/sec Default: 25
---@field repeat_delay? integer ms before repeat starts Default: 200
---@field layout? "us"|"us,ru"|string XKB layout (e.g., "us,ru" for multi-layout) Default: "us"
---@field variant? ""|"dvorak"|","|string XKB variant (e.g., "dvorak", or "," for two defaults) Default: ""
---@field options? ""|"grp:win_space_toggle"|string XKB options (e.g., "grp:win_space_toggle"); grp:alt_shift_toggle / grp:ctrl_shift_toggle break alt+shift / ctrl+shift bindings, so use a tap binding (see [keybindings]) instead Default: ""
---@field model? ""|"pc105"|string XKB model (e.g., "pc105") Default: ""
---@field layout_independent? boolean match bindings by physical key across layouts Default: true
---@field num_lock? boolean num lock state on startup Default: true
---@field caps_lock? boolean caps lock state on startup Default: false
---@field remember_layout_per_window? boolean for multi-layout setups Default: false

---@class driftly.ConfigInputTrackpad
---@field tap_to_click? boolean enable tap-to-click Default: true
---@field natural_scroll? boolean content follows the fingers Default: true
---@field tap_and_drag? boolean double-tap-hold to drag Default: true
---@field accel_speed? number pointer acceleration (-1.0 to 1.0) Default: 0.0
---@field accel_profile? "adaptive"|"flat" "flat" or "adaptive" Default: "adaptive"
---@field click_method? "none"|"clickfinger"|"button_areas"|string "none" (device default), "clickfinger" (finger count picks the button) or "button_areas" (where you press picks the button) Default: "none"
---@field disable_while_typing? boolean palm rejection Default: true
---@field enable? boolean false turns the trackpad off; set-trackpad overrides it until a restart or a config edit that changes it Default: true
---@field disable_on_external_mouse? boolean off while an external mouse is connected Default: false
---@field scroll_liftoff_damping? boolean damp the delta burst a trackpad emits as contact breaks. Lifting fingers shifts the contact centroid, and some pads report a run of accelerating deltas; a client reads those as a fast flick and keeps scrolling after the gesture ended, and the canvas flings the same way. Each finger delta is capped against the sliding average of the deltas before it, and the lift parts with a fraction of that average ahead of the stop. Wheels are never capped. Default: false

---@class driftly.ConfigInputMouse
---@field accel_speed? number pointer acceleration (-1.0 to 1.0) Default: 0.0
---@field accel_profile? "flat"|"adaptive" "flat" or "adaptive" Default: "flat"
---@field natural_scroll? boolean reverse scroll direction Default: false
---@field left_handed? boolean swap left/right buttons Default: false

---@class driftly.ConfigInputTouch
---@field enable? boolean Touchscreen hardware. Gesture thresholds and bindings live in [touch]. enable touchscreen support Default: true
---@field map_to_output? "none"|string connector name; "none" auto-detects. Applied to every touchscreen; [[input.touch.devices]] entries below override it per device. Default: "none"

---@class driftly.ConfigInputTablet
---@field map_to_output? "none"|string Output this tablet maps to; "none" auto-detects (libinput tags, physical size, else the internal panel). Default: "none"

---@class driftly.ConfigInput
---@field keyboard? driftly.ConfigInputKeyboard
---@field trackpad? driftly.ConfigInputTrackpad
---@field mouse? driftly.ConfigInputMouse
---@field touch? driftly.ConfigInputTouch
---@field tablet? driftly.ConfigInputTablet

---@class driftly.ConfigCursor
---@field theme? "none"|"Adwaita"|string XCURSOR_THEME; "none" = inherit from environment (e.g. "Adwaita") Default: "none"
---@field size? integer XCURSOR_SIZE; 0 = inherit from environment (e.g. 24) Default: 0
---@field inactive_opacity? number cursor opacity on non-active outputs (0.0–1.0) Default: 0.5

---@class driftly.ConfigNavigationEdgePan
---@field zone? number activation zone width (px from viewport edge) Default: 100.0
---@field speed_min? number 1 = 180 screen px/s: raises the speed inside the zone; the pan starts from 0 at its inner boundary Default: 4.0
---@field speed_max? number 1 = 180 screen px/s at the viewport edge (the usable area's edge, for the bare cursor) Default: 10.0
---@field cursor_pan? boolean also pan when the bare cursor touches an edge Default: false
---@field cursor_zone? number bare-cursor zone (px), with a window drag's ramp; beside a bar the whole zone pans at speed_max Default: 20.0
---@field latency_ms? integer delay before panning at an edge shared with another monitor (0 = none) Default: 120

---@class driftly.ConfigNavigation
---@field camera_speed? number camera lerp factor, 0-1 (1 = instant) Default: 0.3
---@field auto_navigate_on_close? boolean on close, pan to the newly focused window if it's off screen (false = focus only a visible one) Default: true
---@field auto_navigate_on_click? boolean a click on a partly off-screen window scrolls it just into view Default: false
---@field nudge_step? integer screen px per nudge-window step at any zoom (also move-to-snap's when there is no stop that way) Default: 20
---@field resize_step? integer screen px per grow-window / shrink-window step at any zoom (also resize-to-snap's shrink when no stop is inside) Default: 20
---@field pan_step? number screen px per pan-viewport step Default: 100.0
---@field trackpad_speed? number trackpad pan multiplier (1.0 = direct, 0 = off) Default: 1.5
---@field mouse_speed? number mouse drag pan multiplier (1.0 = direct, 0 = off) Default: 1.0
---@field touch_speed? number touchscreen pan multiplier (1.0 = direct, 0 = off) Default: 1.0
---@field drift? number momentum coast: 0 = off, 1 = floatiest Default: 0.5
---@field anchors? number[][] Canvas points (Y-up) focus-nearest and center-nearest can land on with no window there. Default: []
---@field bookmarks? table<string, number[]> Named canvas points (Y-up) for go-to-bookmark, set-bookmark, move-to-bookmark and `msg bookmark`. These seed the registry at startup; an empty table drops the default seeds. A bookmark stores a position, not a zoom.
---@field edge_pan? driftly.ConfigNavigationEdgePan

---@class driftly.ConfigZoom
---@field step? number multiplier per keypress (1.1 = 10% per press) Default: 1.1
---@field fit_padding? number screen px kept around zoom-to-fit Default: 80.0
---@field reset_on_new_window? boolean zoom to show a new window whole, never past 1.0, when it opens Default: false
---@field reset_on_activation? boolean zoom to show an off-screen window whole, never past 1.0, when it asks for focus Default: true
---@field touch_speed? number touchscreen zoom multiplier (1.0 = direct, 0 = off) Default: 1.0
---@field trackpad_speed? number trackpad pinch-zoom multiplier (1.0 = direct, 0 = off) Default: 1.0
---@field mouse_speed? number mouse-wheel zoom multiplier (1.0 = direct, 0 = off) Default: 1.0
---@field interact_min? number zoom below which canvas windows take no pointer input: a left click navigates to the window, a drag moves it. 0 disables. The zoom floor is a tenth of zoom-to-fit, so a low value may never be reached. Navigating to a window never lands below it. Default: 0.5

---@class driftly.ConfigSnap
---@field enabled? boolean snap windows together while dragging Default: true
---@field gap? number canvas px between windows: snapping, auto placement, fill-window, and which windows form a snap cluster Default: 12.0
---@field outer_gap? number canvas px from the usable area's edge, for fill-window, focus_placement, focus-nearest and resize-to-snap (fit-window is edge to edge). Overridable per monitor (see Outputs). Default: 12.0
---@field distance? number screen px from an edge where snapping starts Default: 24.0
---@field break_force? number screen px past a snap to break free Default: 32.0
---@field corners? boolean also line up parallel edges (e.g. top to top) Default: true
---@field centers? boolean also line up midpoints Default: false

---@class driftly.ConfigOutputOutline
---@field color? "#ffffff"|string outline color for other monitors' viewports Default: "#ffffff"
---@field thickness? integer pixels (0 to disable) Default: 1
---@field opacity? number 0.0–1.0 Default: 0.5

---@class driftly.ConfigOutput
---@field outline? driftly.ConfigOutputOutline

---@class driftly.ConfigBackground
---@field type? "default"|"shader"|"tile"|"wallpaper"|"none" "default" (the dot grid), "shader", "tile", "wallpaper" or "none". For shader, tile and wallpaper, `path` is the source. Default: "default"
---@field path? string
---@field texture? string
---@field mirror_tile? boolean Tile mode: mirror the image in a 2×2 reflected block, so an image that isn't seamless tiles without seams. Gigapixel TIFFs aren't mirrored. Default: false
---@field cache_shader? boolean Render a static shader once and pan the result. Animated (u_time), zoom-dependent (u_zoom) and motion-dependent (u_camera_velocity, u_zoom_velocity) shaders always render live. Default: false
---@field transparent_shader? boolean Honor a shader's alpha, so transparent pixels show a layer-shell wallpaper underneath. Turns cache_shader off. See docs/shaders.md. Default: false
---@field cache_budget_mb? integer Memory (MB) shared by cache_shader and gigapixel TIFF wallpapers. Lower it on a low-memory machine; too low only makes the background blurrier. Default: 128
---@field animate_fps? integer Frame-rate cap (0-1000) for animated (u_time) shaders; 0 = every frame. Lowering it cuts the background's GPU cost. Default: 0

---@class driftly.ConfigDecorations
---@field bg_color? "#ffffff"|string title bar background Default: "#ffffff"
---@field fg_color? "#333333"|string title text + close button × color Default: "#333333"
---@field corner_radius? integer rounded corners; off while the window covers the usable area Default: 10
---@field default_mode? "client"|"minimal"|"none"|"server" Decoration mode for windows without a rule: "client" — the app draws its own title bar (CSD) "minimal" — no title bar; driftwm's shadow, corners and border "none" — no chrome at all, per-window chrome rules included "server" (driftwm's title bar) is per window only, via [[window_rules]]: many toolkits draw their own anyway, which would double the title bar. GTK apps without a header bar hide their own title bar under "minimal" and "none". driftwm tells GTK the mode when the app starts, so a reload reaches only apps started after it; window rules can't change what GTK draws. Default: "client"
---@field border_width? integer Borders apply in every mode but "none". px; 0 = no border Default: 0
---@field border_color? "#333333"|string unfocused border Default: "#333333"
---@field border_color_focused? "#333333"|string focused border; set it apart from border_color for a focus indicator Default: "#333333"
---@field opacity? number Focus-dependent opacity for windows with no `opacity` rule or `msg opacity` of their own. Fullscreen windows and widgets stay opaque. Under an animated [background], each translucent window costs a full recomposite per frame. unfocused windows Default: 1.0
---@field opacity_focused? number focused windows Default: 1.0
---@field blur? boolean Frost the backdrop of every window, as the `blur` rule does for one. Fullscreen windows and layer surfaces are left alone. Default: false
---@field shadow? boolean drop shadow; off while the window covers the usable area Default: true
---@field title_bar_height? integer driftwm's own title bars (server decorations). The font comes from fontconfig; install `adwaita-fonts` for the default look. title bar height in px Default: 25
---@field font? "Adwaita Sans"|string title text font family Default: "Adwaita Sans"
---@field font_size? integer title text size in points Default: 11
---@field font_weight? "medium"|"thin"|"extralight"|"light"|"regular"|"semibold"|"bold"|"extrabold"|"black" thin/extralight/light/regular/medium/ semibold/bold/extrabold/black Default: "medium"
---@field title_align? "center"|"left" "left" or "center" (long titles left-align) Default: "center"

---@class driftly.ConfigEffects
---@field blur_radius? integer number of Kawase down+up passes Default: 5
---@field blur_strength? number per-pass texel spread Default: 1.5
---@field animate_blur_fps? integer cap (0-144) on re-sampling a background that moves on its own (u_time shaders, wallpaper daemons); 0 freezes it. Pans and zooms always refresh. Default: 20
---@field animation_speed? number window animation lerp factor (1 = instant) Default: 0.5
---@field animation_scale? number open/close grow/shrink amplitude (1 = fade only) Default: 0.95

---@class driftly.ConfigBackend
---@field render_gpu? "auto"|"integrated"|"discrete"|"/dev/dri/card1"|string Multi-GPU: every frame is composited on one GPU (render_gpu); a monitor wired to another GPU shows a copy of that frame. Restart required. "auto" (the boot GPU), "integrated", "discrete", or a node path like "/dev/dri/card1"; an unavailable choice falls back to auto Default: "auto"
---@field gpus? "all"|"render" "all" drives the monitors of every GPU; "render" drives only the render GPU's and never opens the others Default: "all"
---@field keep_secondary_gpu_awake? boolean keep a secondary GPU's renderer after its last monitor disconnects instead of letting the GPU power down Default: false
---@field wait_for_frame_completion? boolean Hardware workarounds, all off by default. Try them on flicker, crashes or rendering glitches, especially with NVIDIA's driver. NVIDIA users can also export these before starting driftwm: export SMITHAY_USE_LEGACY=1 # legacy DRM API instead of atomic modesetting export __GL_GSYNC_ALLOWED=0 export __GL_VRR_ALLOWED=0 export __GL_MaxFramesAllowed=1 export NVD_BACKEND=direct GPU fence wait before every page flip (already automatic where the driver needs it) Default: false
---@field disable_direct_scanout? boolean always composite with EGL Default: false
---@field disable_hardware_cursor? boolean draw the cursor into the frame (direct scan-out stays on); fixes a stuttering cursor on NVIDIA Default: false
---@field max_capture_fps? integer FPS cap for screen recording and casting (0 = none; 30 or 60 trims the cost while gaming and streaming); screenshots are never capped Default: 0

---@class driftly.ConfigBindings
---@field disable_defaults? ("keys"|"mouse"|"gestures"|"touch")[] Drop a whole category of built-in bindings ("keys", "mouse", "gestures", "touch") and keep only your own entries for it. To drop one binding, set it to "none" instead. Default: []

---@class driftly.ConfigMouse
---@field resize_on_border? boolean Drag a window's edge or corner to resize it. false leaves resizing to bindings; on-window bindings still apply over the border either way. Default: true
---@field decoration_resize_snapped? boolean A border drag carries the window's snap cluster along, as resize-window-snapped does. Bindings follow their own action (resize-window or resize-window-snapped). Default: true
---@field decoration_fit_snapped? boolean A maximize from the window (its maximize button or a title-bar double-click), the app or a taskbar carries the window's snap cluster along, as fit-window-snapped does. Bindings follow their own action (fit-window or fit-window-snapped). Default: true

---@class driftly.ConfigGestures
---@field swipe_threshold? number Trackpad gesture thresholds. [touch] has keys of the same names, but its swipe_threshold is in millimetres. px before a directional swipe fires Default: 12.0
---@field pinch_in_threshold? number scale below which pinch-in fires (1.0 = no pinch) Default: 0.85
---@field pinch_out_threshold? number scale above which pinch-out fires (1.0 = no pinch) Default: 1.15

---@class driftly.ConfigTouch
---@field swipe_threshold? number Touchscreen gesture thresholds; the hardware is set up under [input.touch]. swipe_threshold is in millimetres here (px under [gestures]); 0 or less falls back to the default. mm before a directional swipe fires Default: 15.0
---@field pinch_in_threshold? number scale below which pinch-in fires (1.0 = no pinch) Default: 0.85
---@field pinch_out_threshold? number scale above which pinch-out fires (1.0 = no pinch) Default: 1.15
---@field tap_time? integer Tap and hold timings: raise them for a deliberate touch, lower them for a snappier one. A tap bound to center-window (the default 3-finger tap) waits out double_tap_time before it fires. ms a tap may last Default: 250
---@field double_tap_time? integer ms for a second tap to make a double-tap Default: 300
---@field hold_time? integer ms of dwell before a drag becomes a hold gesture (hold-swipe, doubletap-hold-swipe) Default: 350
---@field tap_travel? number mm a tap may drift before it becomes a drag Default: 2.0

---@class driftly.ConfigXwayland
---@field enabled? boolean X11 apps run through xwayland-satellite, started at launch with DISPLAY exported. Without the binary, X11 support is off (with a warning). spawn xwayland-satellite at startup Default: true
---@field path? "xwayland-satellite"|string path to xwayland-satellite binary ($PATH lookup works) Default: "xwayland-satellite"

---@class driftly.Config
---@field whiteboard? driftly.Whiteboard The whiteboard's settings, applied on save
---@field mod_key? "super"|"alt"|"mod3" Window manager modifier: "super", "alt", or "mod3" (remap a key onto mod3 in your keymap first). Default: "super"
---@field focus_follows_mouse? boolean Keyboard focus follows the pointer onto windows, also when a pan or zoom slides a window under a resting cursor; navigation actions keep the focus they set. Empty canvas keeps focus; click it to unfocus. Default: false
---@field focus_warps_pointer? boolean The pointer follows keyboard focus: when focus moves to another window by keyboard, IPC, activation, a new window or a close, the cursor jumps to the center of that window where it lands on screen, onto its monitor if needed. Focus set by the pointer (hover, a click, touch, a mouse binding) never moves it, and neither does focus that lands while a drag or other pointer grab is active. Default: false
---@field session? driftly.ConfigSession Your canvas, saved to ~/.local/state/driftwm/session.json. Suspended windows are always saved; these flags cover the rest. See docs/session.md.
---@field input? driftly.ConfigInput
---@field cursor? driftly.ConfigCursor
---@field navigation? driftly.ConfigNavigation
---@field zoom? driftly.ConfigZoom
---@field snap? driftly.ConfigSnap
---@field output? driftly.ConfigOutput
---@field background? driftly.ConfigBackground
---@field decorations? driftly.ConfigDecorations
---@field effects? driftly.ConfigEffects
---@field backend? driftly.ConfigBackend
---@field bindings? driftly.ConfigBindings
---@field mouse? driftly.ConfigMouse
---@field gestures? driftly.ConfigGestures
---@field touch? driftly.ConfigTouch
---@field xwayland? driftly.ConfigXwayland
---@field window_placement? "auto"|"center"|"cursor" Where a new window opens when no window rule positions it: "auto" — docked beside the focused window, or the nearest one in view; falls back to "center" when nothing fits or after you clear focus by clicking empty canvas "center" — at the focus_placement point; the camera follows it "cursor" — centered on the cursor, kept inside the usable area and slid to the nearest spot where it covers no other window (inside the whiteboard frame under the cursor when it fits there); the camera stays put unless zoom.reset_on_new_window zooms it Default: "auto"
---@field focus_placement? "center"|"top"|"bottom"|"left"|"right"|"top-left"|"top-right"|"bottom-left"|"bottom-right" Where navigation parks a window within the usable area (the screen minus panels): "center", "top", "bottom", "left", "right", "top-left", "top-right", "bottom-left" or "bottom-right". An edge or corner keeps the window snap.outer_gap in from that edge; a window too big for an axis centers on that axis. center-window, focus-center and center-nearest always park the window here (a filled window returns to the view it was filled in instead). Alt-Tab, activation, `msg focus` and the focus that follows a close park it only when it isn't fully on screen. focus-nearest, for a window not fully on screen, scrolls just far enough to show it when it is in the focused window's snap cluster or overlaps it, and parks it otherwise; a click under auto_navigate_on_click only scrolls it into view. Overridable per monitor (see Outputs). Default: "center"

---@class driftly.WindowRule
---@field name? string A label for the rule
---@field match driftly.WindowMatch Every criterion given must match
---@field position? integer[] [x, y] of the visual frame's center, Y-up: canvas coords, or output-relative (origin at the output center) when pinned_to_screen.
---@field size? integer[] [width, height] of the visual frame (content plus driftwm's title bar and border) at open; you and the app can resize it later (widget = true blocks resizing by hand).
---@field fullscreen? boolean true: open the window fullscreen.
---@field focus_on_open? boolean false: map the window without focusing it or moving the camera to it (default: true).
---@field widget? boolean|"movable" a widget sits below normal windows, skipped by navigation and Alt-Tab: widget = true — can't be moved or resized by hand (`msg move` still works) widget = "movable" — drags, gestures, nudges and `msg resize` reach it too, and it snaps to other widgets widget = false / omit — a normal window (default)
---@field pinned_to_screen? boolean true: lock the window to the screen, ignoring pan and zoom; `position` becomes output-relative. Toggle with toggle-pin-to-screen (Mod+T). (default: false)
---@field suspend_on_close? boolean override [session].suspend_on_close for matched windows (default: inherit).
---@field restore_windows? boolean|"relaunch" override [session].restore_windows for matched windows (default: inherit). Match on app_id: a title-only rule governs saving only. restore_windows = true — back as suspended windows restore_windows = "relaunch" — back, and relaunched at session start restore_windows = false — left out of the save
---@field preserve_aspect_ratio? boolean true: keep the aspect ratio while resizing by hand (default: false).
---@field decoration? "client"|"server"|"minimal"|"none" overrides [decorations] default_mode (toggle-decoration switches a live window between server, minimal and none): "client" — the app's own title bar "server" — driftwm's title bar "minimal" — no title bar; shadow, corners and border apply "none" — no chrome, per-window chrome rules included
---@field blur? boolean true: frost the backdrop behind the window (default: false). Costs GPU time, less when zoomed out.
---@field opacity? number 0.0–1.0 (default: [decorations] opacity / opacity_focused). A translucent fullscreen window shows [background] behind it (not a wallpaper daemon) and costs that output direct scan-out, so leave games opaque.
---@field pass_keys? boolean|("mod+q"|"ctrl+q"|string)[] compositor keybindings to forward to the app: pass_keys = true — forward ALL keys (game-friendly) pass_keys = ["mod+q", "ctrl+q"] — forward ONLY these combos pass_keys = false / omit — compositor handles everything (default) VT switching (Ctrl+Alt+F1–F12) — always stays with the compositor
---@field pass_mouse? boolean|("alt+left"|"alt+right"|string)[] compositor mouse bindings ([mouse.*]) to forward to the app: pass_mouse = true — forward ALL mouse bindings over this window pass_mouse = ["alt+left", "alt+right"] — forward ONLY these combos pass_mouse = false / omit — compositor handles everything (default) SSD title bar, resize borders and close button — always stay with the compositor
---@field border_width? integer border width in px; 0 removes it. Ignored for decoration = "none".
---@field border_color? string unfocused border color, "#rrggbb" or "#rrggbbaa".
---@field border_color_focused? string focused border color, "#rrggbb" or "#rrggbbaa".
---@field corner_radius? integer corner radius in px. Ignored for decoration = "none".
---@field shadow? boolean shadow on or off. Ignored for decoration = "none".
---@field output? "DP-1"|string output name (e.g. "DP-1") for the window's fullscreen and its first screen pin; dragging or send-to-output moves it later. Names are under `outputs.*` in `driftwm msg state`. (default: unset)
---@field layer_order? integer stacking among layer surfaces on the same layer (higher on top; ties stack newest on top). Ignored for regular windows.

---@class driftly.MonitorHotCorners
---@field threshold? number
---@field top_left? driftly.Action
---@field top_right? driftly.Action
---@field bottom_left? driftly.Action
---@field bottom_right? driftly.Action
---@field disable_when_fullscreen? boolean
---@field disable_while_dragging? boolean

---@class driftly.Monitor
---@field output string The connector name, such as "DP-1", or "*" for every output without its own entry
---@field scale? number fractional scale factor (default: 1.0).
---@field transform? "normal"|"90"|"180"|"270"|"flipped"|"flipped-90"|"flipped-180"|"flipped-270" normal, 90, 180, 270, flipped, flipped-90, flipped-180, or flipped-270 (default: normal).
---@field position? "auto"|string|integer[] "auto" (left to right) or [x, y] in layout coords.
---@field mode? string see above (default: preferred).
---@field hot_corners? driftly.MonitorHotCorners
---@field focus_placement? "center"|"top"|"bottom"|"left"|"right"|"top-left"|"top-right"|"bottom-left"|"bottom-right" overrides the top-level focus_placement on this monitor.
---@field outer_gap? number overrides [snap] outer_gap on this monitor.
