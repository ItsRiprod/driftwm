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
---@field adaptive_pan fun(arg: "focus"|"center"|string, ms: integer): driftly.Dispatcher focus: Mouse: a drag shorter than this time is `focus-nearest`, a longer one moves the view; center: Mouse: a drag shorter than this time is `center-nearest`, a longer one moves the view; focus: Gesture: a swipe shorter than this time is `focus-nearest`, a longer one moves the view; center: Gesture: a swipe shorter than this time is `center-nearest`, a longer one moves the view
---@field center_nearest fun(dir?: driftly.Direction|string): driftly.Dispatcher the same, and always move the view so that the window is at `focus_placement`; Mouse: the same, and always go to the window
---@field center_window fun(): driftly.Dispatcher go to the focused window, at 100% zoom. With none, to the one nearest to the middle of the screen
---@field close_window fun(): driftly.Dispatcher close the focused window
---@field cycle_windows fun(arg: "forward"|"backward"|string): driftly.Dispatcher forward: go through the windows, the last used first; backward: the other way
---@field exec fun(cmd: string|integer): driftly.Dispatcher start an app. The pointer shows that it loads, and fullscreen ends
---@field exec_cmd fun(cmd: string|integer): driftly.Dispatcher Same as exec
---@field exec_launcher fun(): driftly.Dispatcher open `$LAUNCHER`, or the first of fuzzel, wofi, rofi, bemenu-run, wmenu-run, tofi-drun and mew-run that is installed
---@field exec_terminal fun(): driftly.Dispatcher open `$TERMINAL`, or the first of foot, alacritty, ptyxis, kitty, wezterm, gnome-terminal and konsole that is installed
---@field fill_window fun(): driftly.Dispatcher grow the focused window into the free space around it, again to restore it
---@field focus_center fun(): driftly.Dispatcher focus the window under the pointer and go to it. A pinned window only takes the focus. With no window there it is `center-window`
---@field focus_nearest fun(dir?: driftly.Direction|string): driftly.Dispatcher focus the nearest window in that direction; Mouse: focus the nearest window. It goes the way the canvas would move: drag to the left, focus to the right
---@field go_to_bookmark fun(name: string|integer): driftly.Dispatcher go to a bookmark
---@field grow_window fun(dir: driftly.Direction|string): driftly.Dispatcher push that edge of the focused window out by `resize_step`
---@field home_toggle fun(): driftly.Dispatcher go home, and back
---@field maximize_window fun(): driftly.Dispatcher maximize the focused window, again to restore it
---@field maximize_window_snapped fun(): driftly.Dispatcher the same, and its cluster moves along
---@field move_snapped_windows fun(): driftly.Dispatcher Mouse: move the window and its cluster; Gesture: move the window and its cluster, with the same swipes
---@field move_to_bookmark fun(name: string|integer): driftly.Dispatcher move the focused window to a bookmark
---@field move_to_snap fun(dir: "up"|"down"|"left"|"right"|string): driftly.Dispatcher move the focused window to the next place where it snaps, or by `nudge_step` if there is none. Never onto another window
---@field move_window fun(): driftly.Dispatcher Mouse: move the window; Gesture: move the window, with a swipe, also one that begins with a tap or a hold
---@field nudge_window fun(dir: driftly.Direction|string): driftly.Dispatcher move the focused window by `nudge_step`
---@field pan_viewport fun(dir?: driftly.Direction|string): driftly.Dispatcher move the view by `pan_step`; Mouse: move the view, with a drag or by scrolling; Gesture: move the view, with a plain swipe
---@field quit fun(): driftly.Dispatcher quit driftwm
---@field reload_config fun(): driftly.Dispatcher read the config file again
---@field resize_to_snap fun(dir: "up"|"down"|"left"|"right"|"Left"|string): driftly.Dispatcher right and down grow the right and bottom edge to the next snap stop, never over a window. Left and up pull it back to the stop before, or by `resize_step` if there is none. Beside a longer window it also stops half a gap before the middle of that one, so two windows can share its length
---@field resize_window fun(): driftly.Dispatcher Mouse: resize the window; Gesture: resize the window, with the same swipes
---@field resize_window_snapped fun(): driftly.Dispatcher Mouse: resize the window, its cluster gives way; Gesture: resize the window, its cluster gives way, with the same swipes
---@field send_cursor_to_output fun(dir: driftly.Direction|string): driftly.Dispatcher move the pointer to the monitor in that direction
---@field send_to_output fun(dir: driftly.Direction|string): driftly.Dispatcher move the focused window into the view of the monitor in that direction
---@field set_bookmark fun(name: string|integer): driftly.Dispatcher save the middle of the view as a bookmark
---@field set_trackpad fun(arg: "on"|"off"|"toggle"|string): driftly.Dispatcher on|off|toggle: turn every trackpad on or off, until driftwm quits
---@field shrink_window fun(dir: driftly.Direction|string): driftly.Dispatcher pull that edge of the focused window in by `resize_step`
---@field spawn fun(cmd: string|integer): driftly.Dispatcher run a command that opens no window. Fullscreen stays
---@field spawn_locked fun(cmd: string|integer): driftly.Dispatcher like spawn, and as a key it also works while the screen is locked. Anyone at the keyboard can use it then, so keep it to commands such as volume. A window would open behind the lock
---@field suspend_window fun(): driftly.Dispatcher close it and leave a stand-in that starts the app again. The app needs a .desktop entry or a relaunch command. On a stand-in, remove the stand-in
---@field switch_layout fun(target: "next"|"prev"|"0"|string|integer): driftly.Dispatcher change the keyboard layout: next, prev, or its number, where 0 is the first. As a key or a tap it also works while the screen is locked
---@field toggle_cursor_pan fun(): driftly.Dispatcher turn the edge pan of the pointer on or off, see `[navigation.edge_pan]`
---@field toggle_decoration fun(mode: "server"|"minimal"|"none"|string): driftly.Dispatcher switch the focused window to server, minimal or none, the modes of the decoration rule. Again to go back to the mode it opened with. Windows in the mode client, and windows that are maximized, filled, fullscreen, pinned or widgets, stay as they are
---@field toggle_fullscreen fun(): driftly.Dispatcher fullscreen on or off
---@field toggle_pin_to_screen fun(): driftly.Dispatcher pin the focused window to the screen, so that it stays while the canvas moves, or unpin it
---@field zoom fun(): driftly.Dispatcher Mouse: zoom, by scrolling; Gesture: zoom, with a pinch
---@field zoom_in fun(): driftly.Dispatcher zoom in by one step
---@field zoom_out fun(): driftly.Dispatcher zoom out by one step
---@field zoom_reset fun(): driftly.Dispatcher zoom to 100%
---@field zoom_to_fit fun(): driftly.Dispatcher zoom out until every window is in view, and back
---@field zoom_to_fit_snapped fun(): driftly.Dispatcher show the cluster of the focused window, and back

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
---| '"swipe-up"'
---| '"swipe-down"'
---| '"swipe-left"'
---| '"swipe-right"'
---| '"doubletap-swipe"'
---| '"pinch"'
---| '"pinch-in"'
---| '"pinch-out"'
---| '"hold"'

---@alias driftly.TouchGestureType
---| '"swipe"'
---| '"swipe-up"'
---| '"swipe-down"'
---| '"swipe-left"'
---| '"swipe-right"'
---| '"pinch"'
---| '"pinch-in"'
---| '"pinch-out"'
---| '"tap"'
---| '"doubletap"'
---| '"doubletap-swipe"'
---| '"doubletap-hold-swipe"'
---| '"hold-swipe"'

---@alias driftly.Action "center-window"|"close-window"|"exec-launcher"|"exec-terminal"|"fill-window"|"focus-center"|"home-toggle"|"maximize-window"|"maximize-window-snapped"|"quit"|"reload-config"|"suspend-window"|"toggle-cursor-pan"|"toggle-fullscreen"|"toggle-pin-to-screen"|"zoom-in"|"zoom-out"|"zoom-reset"|"zoom-to-fit"|"zoom-to-fit-snapped"|string

---@class driftly.ConfigSession
---@field suspend_on_close? boolean Suspend a window when the app closes it, with the × in its title bar or from inside the app. The action `close-window`, `msg close` and the close button of a taskbar still close it. The window rule `suspend_on_close` sets this for one app. Default: false
---@field restore_windows? boolean|number|"relaunch" What happens at the next start with the windows that were open. They need a .desktop entry or a relaunch command. The window rule `restore_windows` sets this for one app. true — they come back as stand-ins, and each app starts on a click "relaunch" — they come back, and the apps start by themselves false — they don't come back Default: true
---@field restore_camera? boolean Bring back the view of each monitor, its position and zoom. Default: true
---@field restore_bookmarks? boolean Keep bookmarks that `set-bookmark` or `msg bookmark` changed. Default: true

---@class driftly.ConfigInputKeyboard
---@field repeat_rate? integer how often a held key repeats, per second Default: 25
---@field repeat_delay? integer how long to hold a key before it repeats, in ms Default: 200
---@field layout? string
---@field variant? string
---@field options? string
---@field model? string
---@field layout_independent? boolean bindings such as `mod+w` also work in a layout with other letters, such as Russian, if `layout` has a Latin one too Default: true
---@field num_lock? boolean Num Lock is on at the start Default: true
---@field caps_lock? boolean Caps Lock is on at the start Default: false
---@field remember_layout_per_window? boolean every window keeps the layout last used in it Default: false

---@class driftly.ConfigInputTrackpad
---@field tap_to_click? boolean a tap clicks: one finger left, two right, three middle Default: true
---@field natural_scroll? boolean the content follows the fingers Default: true
---@field tap_and_drag? boolean tap, touch again and move to drag Default: true
---@field accel_speed? number pointer speed, from -1.0 to 1.0 Default: 0.0
---@field accel_profile? "adaptive"|"flat" with "adaptive", a fast movement goes further than a slow one. With "flat", it doesn't Default: "adaptive"
---@field click_method? "none"|"clickfinger"|"button_areas"|string how a press picks its button. "clickfinger": one finger left, two right, three middle. "button_areas": by where on the trackpad the press is. "none": the trackpad's own default Default: "none"
---@field disable_while_typing? boolean ignore the trackpad while typing Default: true
---@field enable? boolean whether the trackpad is on. The action `set-trackpad` overrides this until a restart or a change here Default: true
---@field disable_on_external_mouse? boolean turn the trackpad off while a mouse is connected Default: false
---@field scroll_liftoff_damping? boolean stop a page or the canvas from flying on after a slow scroll, on trackpads that send a jump when the fingers are lifted Default: false

---@class driftly.ConfigInputMouse
---@field accel_speed? number pointer speed, from -1.0 to 1.0 Default: 0.0
---@field accel_profile? "flat"|"adaptive" with "adaptive", a fast movement goes further than a slow one. With "flat", it doesn't Default: "flat"
---@field natural_scroll? boolean scroll the other way Default: false
---@field left_handed? boolean swap the left and right buttons Default: false

---@class driftly.ConfigInputTouch
---@field enable? boolean whether the touchscreen is on Default: true
---@field map_to_output? "none"|string the monitor a touch goes to, by connector name. With "none", or if it isn't connected, driftwm picks one. An entry in `[[input.touch.devices]]` wins over this Default: "none"

---@class driftly.ConfigInputTablet
---@field map_to_output? "none"|string The monitor that drawing tablets go to, by connector name. With "none", or if it isn't connected, driftwm picks one: the monitor libinput names for the tablet, one of the same size, or the built-in screen. Default: "none"

---@class driftly.ConfigInput
---@field keyboard? driftly.ConfigInputKeyboard
---@field trackpad? driftly.ConfigInputTrackpad
---@field mouse? driftly.ConfigInputMouse
---@field touch? driftly.ConfigInputTouch The touchscreen itself. What its gestures do is in `[touch]`.
---@field tablet? driftly.ConfigInputTablet

---@class driftly.ConfigCursor
---@field theme? "none"|"Adwaita"|"default"|string pointer theme, e.g. "Adwaita". With "none", driftwm uses the theme named "default" and apps use `XCURSOR_THEME` Default: "none"
---@field size? integer pointer size, e.g. 32. With 0, driftwm uses 24 and apps use `XCURSOR_SIZE` Default: 0
---@field inactive_opacity? number the pointer also shows on other monitors that look at the same part of the canvas. How visible it is there, from 0.0 to 1.0. It is hidden there while a window is fullscreen Default: 0.5

---@class driftly.ConfigNavigationEdgePan
---@field zone? number how close to the edge it starts, in screen pixels Default: 100.0
---@field speed_min? number raises the speed inside the zone. 1 is 180 screen pixels per second. At the inner border of the zone the view still starts from 0 Default: 4.0
---@field speed_max? number speed at the edge, in the same unit Default: 10.0
---@field cursor_pan? boolean the pointer alone moves the view too Default: false
---@field cursor_zone? number the zone for the pointer alone, in screen pixels. Beside a panel all of it has the speed `speed_max` Default: 20.0
---@field latency_ms? integer wait this long at an edge that leads to another monitor, in ms. 0 doesn't wait Default: 120

---@class driftly.ConfigNavigation
---@field camera_speed? number how fast the view flies to its target, above 0 and up to 1, which jumps there at once Default: 0.3
---@field auto_navigate_on_close? boolean after a window closes, go to its parent window, or to the last used one of its cluster or one it overlapped, if that one is out of view. With `false`, only a window in view gets the focus Default: true
---@field auto_navigate_on_click? boolean a click on a window that is partly off the screen moves it just into view Default: false
---@field nudge_step? integer how far `nudge-window` moves a window, in screen pixels. Also for `move-to-snap` when there is no stop that way Default: 20
---@field resize_step? integer how far `grow-window` and `shrink-window` move an edge, in screen pixels. Also for `resize-to-snap` when it shrinks a window and there is no stop Default: 20
---@field pan_step? number how far `pan-viewport` moves the view, in screen pixels Default: 100.0
---@field trackpad_speed? number how fast a trackpad moves the view. 1.0 is the plain speed of the trackpad, 0 is off Default: 1.5
---@field mouse_speed? number how fast a mouse drag moves the view. With 1.0 the canvas stays under the pointer, 0 is off Default: 1.0
---@field touch_speed? number how fast a touchscreen moves the view. With 1.0 the canvas stays under the finger, 0 is off Default: 1.0
---@field drift? number how far the view goes on after a flick, up to 1. 0 is off Default: 0.5
---@field anchors? number[][] Points where `focus-nearest` and `center-nearest` also stop without a window, in canvas pixels with y up. `zoom-to-fit` shows them too, and a canvas with the size "windows" includes them. Default: []
---@field home? number[] Home, the point that `home-toggle` goes to, in canvas pixels with y up. A monitor without a saved view starts there, or at the nearest point on a canvas with a size. A home outside a fixed `[canvas] size` gives a warning. Default: [0, 0]
---@field bookmarks? table<string, number[]> Named points on the canvas, in canvas pixels with y up, for `go-to-bookmark`, `set-bookmark`, `move-to-bookmark` and `msg bookmark`. A table in the config replaces these four, and an empty one leaves none. A bookmark is a point, without a zoom.
---@field edge_pan? driftly.ConfigNavigationEdgePan The view moves when the pointer or a finger drags a window to the edge of the screen, and with `cursor_pan` when the pointer alone goes there. A window dragged into the zone does not snap while the view pans.

---@class driftly.ConfigCanvasOutline
---@field color? "#77767b"|string Default: "#77767b"
---@field thickness? integer in screen pixels at every zoom. 0 is no line Default: 1
---@field opacity? number from 0.0 to 1.0 Default: 1.0

---@class driftly.ConfigCanvas
---@field size? number|"infinite"|"windows"|integer[] "infinite" — no border [width, height] — canvas pixels, with (0, 0) in the middle. A window stays inside with its title bar and border when it is dragged, moved, resized, maximized or filled, sent to a bookmark or into the view of a monitor, or opens. The position in a window rule is used as it is, and an app can make its window reach over the border. A window that is outside isn't pulled in: it moves and grows inward, not farther out. One larger than the canvas keeps its top left corner inside "windows" — the box around all windows, without the widgets. Each window counts with `[snap] gap` around it, the points in `[navigation] anchors` count too, and so does home while there is no window. The box is never smaller than the screen of the largest monitor without its panels. It holds no window back, it grows with them. If it shrinks away from the view, the view flies back after the drag or pinch ends. A view that an action took outside stays there Default: "infinite"
---@field void? boolean everything outside the border is black. With `false`, the background goes on there Default: true
---@field outline? driftly.ConfigCanvasOutline The line around a canvas that has a size, just outside its border.

---@class driftly.ConfigZoom
---@field step? number zoom of one key press. 1.1 is 10% Default: 1.1
---@field fit_padding? number space that `zoom-to-fit` leaves around the windows, in screen pixels Default: 80.0
---@field reset_on_new_window? boolean a new window sets the zoom that shows it whole, 100% at most Default: false
---@field reset_on_activation? boolean a window that asks for the focus and isn't fully on the screen sets the zoom that shows it whole, 100% at most Default: true
---@field touch_speed? number how fast a pinch on the touchscreen zooms. With 1.0 the canvas stays under the fingers, 0 is off Default: 1.0
---@field trackpad_speed? number how fast a pinch on the trackpad zooms. 1.0 is the plain speed of the pinch, 0 is off Default: 1.0
---@field mouse_speed? number how fast the wheel zooms. 2.0 is twice as fast, 0 is off Default: 1.0
---@field interact_min? number below this zoom the mouse acts on a window as a whole. A left click goes to it, a left drag moves it, or resizes it at an edge, and a middle click closes it. 0 turns this off. With few windows and min = "fit", the view may never zoom out this far Default: 0.5
---@field max? number how far in, from 1 to 100. `driftly.lua` without this line gets 100. 1.0 is 100%, windows at their own size. Above that, zooming still stops at 100% on the way: one pinch, turn of the wheel or held key ends there, and the next one goes on Default: 1.0
---@field min? number|"fit" how far out the view zooms. "fit" stops at a tenth of the zoom that shows every window. A number is a fixed limit, up to 1: 0.25 is 25%. `zoom-to-fit` stops there too, so it may not show every window. 0 is the lowest there is, 0.1% Default: "fit"

---@class driftly.ConfigSnap
---@field enabled? boolean windows snap together while they are dragged or resized Default: true
---@field gap? number space between snapped windows, in canvas pixels. Windows with this space between them are a cluster. New windows, `fill-window` and a canvas with the size "windows" use it too Default: 12.0
---@field outer_gap? number space to the edge of the screen or to a panel, in canvas pixels, for `fill-window`, `focus_placement`, `focus-nearest` and `resize-to-snap`. `maximize-window` leaves none. An `[[outputs]]` entry can set another one for one monitor Default: 12.0
---@field distance? number how close an edge has to come to snap, in screen pixels Default: 24.0
---@field break_force? number how far to drag a snapped window until it comes loose, in screen pixels Default: 32.0
---@field corners? boolean parallel edges line up too, such as top and top Default: true
---@field centers? boolean the middles line up too Default: false

---@class driftly.ConfigOutputOutline
---@field color? "#77767b"|string Default: "#77767b"
---@field thickness? integer in pixels. 0 is no line Default: 1
---@field opacity? number from 0.0 to 1.0 Default: 1.0

---@class driftly.ConfigOutput
---@field outline? driftly.ConfigOutputOutline The outline on the canvas around what another monitor shows.

---@class driftly.ConfigBackground
---@field type? "default"|"shader"|"tile"|"wallpaper"|"none" "default" — the dot grid "shader" — a small program for the GPU draws it. It moves with the canvas "tile" — an image, repeated over the canvas "wallpaper" — an image that covers the screen and doesn't move "none" — nothing, so that a wallpaper program such as swaybg, swww or mpvpaper can draw it Default: "default"
---@field path? string
---@field texture? string
---@field mirror_tile? boolean With "tile", mirror every second image, so that an image that isn't made to repeat shows no seams. A tiled TIFF isn't mirrored. Default: false
---@field cache_shader? boolean Draw a shader that doesn't change once, and then only move the picture. That saves work for the GPU. It is right for a shader that moves exactly with the canvas. One that uses the time, the zoom, the speed of the view, the size of the canvas or an image, or that doesn't use the position of the view, is always drawn live. Default: false
---@field transparent_shader? boolean Use the transparency of a shader, so that a wallpaper program shows through. It turns `cache_shader` off. Default: false
---@field cache_budget_mb? integer Memory per monitor in MB, for `cache_shader` and for tiled TIFF images. Too little only makes the background blurry. Default: 128
---@field animate_fps? integer How many times per second an animated shader is drawn, up to 1000. 0 is every frame. A lower number saves work for the GPU. Default: 0

---@class driftly.ConfigDecorations
---@field bg_color? "#ffffff"|string background of driftwm's own title bar Default: "#ffffff"
---@field fg_color? "#333333"|string its title and its × Default: "#333333"
---@field corner_radius? integer how round the corners are, in pixels. They are square while the window covers the whole screen beside the panels Default: 10
---@field default_mode? "client"|"minimal"|"none"|"server" Who draws the title bar of a window without a rule: "client" — the app. One that asks driftwm for a title bar, such as Alacritty, gets driftwm's own "minimal" — nobody. driftwm draws the shadow, the round corners and the border "none" — nobody, and there is no shadow, corner or border either, also if a rule sets them "server", driftwm's own title bar, is for single windows, with a window rule. Many apps draw their own anyway, and the window would have two. A GTK app without a header bar hides its title bar with "minimal" and "none". It gets the mode when it starts, so a change counts for apps that start after it, and a window rule doesn't change it. Default: "client"
---@field border_width? integer width of the border, in pixels. 0 is no border, and the mode "none" has none either Default: 0
---@field border_color? "#333333"|string border of windows without the focus Default: "#333333"
---@field border_color_focused? "#333333"|string border of the focused window. A color of its own shows where the focus is Default: "#333333"
---@field opacity? number How opaque windows without the focus are, from 0.0 to 1.0. The window rule `opacity` and `driftwm msg opacity` win over it. Fullscreen windows and widgets stay opaque. With an animated background, every transparent window costs the GPU more. Default: 1.0
---@field opacity_focused? number the same for the focused window Default: 1.0
---@field blur? boolean Blur what is behind a transparent window, for all windows. The `blur` rule does it for one. Fullscreen windows and layer surfaces, such as panels, are left out. Default: false
---@field shadow? boolean windows have a shadow, except while one covers the whole screen beside the panels Default: true
---@field title_bar_height? integer height of driftwm's own title bar, in pixels Default: 25
---@field font? "Adwaita Sans"|string font of its title, any that is installed. The default is in the package adwaita-fonts Default: "Adwaita Sans"
---@field font_size? integer in points Default: 11
---@field font_weight? "medium"|"thin"|"extralight"|"light"|"regular"|"semibold"|"bold"|"extrabold"|"black" one of thin, extralight, light, regular, medium, semibold, bold, extrabold, black Default: "medium"
---@field title_align? "center"|"left" "center" or "left". A title that is too long always starts at the left Default: "center"

---@class driftly.ConfigEffects
---@field blur_radius? integer how many times the blur is applied. More is softer Default: 5
---@field blur_strength? number how far it spreads each time Default: 1.5
---@field animate_blur_fps? integer how many times per second the blur follows a background that moves by itself, such as an animated shader or a live wallpaper, up to 144. 0 doesn't follow it. A pan or a zoom always does Default: 20
---@field animation_speed? number how fast the animations of windows are, above 0 and up to 1, which is at once Default: 0.5
---@field animation_scale? number the size from which a window grows when it opens, and to which it shrinks when it closes. 1 only fades Default: 0.95

---@class driftly.ConfigBackend
---@field render_gpu? "auto"|"integrated"|"discrete"|"/dev/dri/card1"|string the graphics card that draws: "auto", "integrated", "discrete", or a path such as "/dev/dri/card1". "auto" is the first one with a monitor, starting with the card the computer starts on. If the choice isn't there, it is "auto" too, and the log says so Default: "auto"
---@field gpus? "all"|"render" which graphics cards have working monitors. "all": every one, so a monitor on the HDMI port of the other card works. "render": only the one that draws, and the others aren't used Default: "all"
---@field wait_for_frame_completion? boolean show a frame only when the GPU has finished it. Try it when the picture flickers or looks broken. Where the driver needs it, driftwm does it anyway Default: false
---@field disable_direct_scanout? boolean never hand the picture of a fullscreen app straight to the monitor. Try it when fullscreen apps flicker or driftwm crashes Default: false
---@field disable_hardware_cursor? boolean draw the pointer into the frame. Helps when the pointer stutters on NVIDIA Default: false
---@field max_capture_fps? integer frames per second for screen sharing and recording. 0 is no limit, and 30 or 60 save work during a game. Screenshots have no limit Default: 0

---@class driftly.ConfigBindings
---@field disable_defaults? ("keys"|"mouse"|"gestures"|"touch")[] Remove all default bindings of a kind: "keys", "mouse", "gestures" or "touch". Only the ones set in the config are left then. To remove a single one, set it to "none" in the table that has it: "none" in `[mouse.on-window]` doesn't remove a binding in `[mouse.anywhere]`. Default: []

---@class driftly.ConfigMouse
---@field resize_on_border? boolean Resize a window by its edge or corner. The place to grab reaches a bit past the edge. With `false`, it is gone, and a click there goes to what is drawn there. A border that driftwm draws belongs to its window either way. Default: true
---@field decoration_resize_snapped? boolean A drag of an edge moves the neighbors in the cluster along with it, as `resize-window-snapped` does. Bindings do what their own action says. Default: true
---@field decoration_fit_snapped? boolean
---@field decoration_maximize_snapped? boolean The maximize button, a double click on the title bar, a taskbar and the app itself move the cluster along, as `maximize-window-snapped` does. Bindings do what their own action says. `decoration_fit_snapped` is another name for it. Default: true

---@class driftly.ConfigGestures
---@field swipe_threshold? number how far the fingers go before a swipe in a direction counts, in pixels Default: 12.0
---@field pinch_in_threshold? number how close the fingers come before a pinch in counts. 0.85 is 85% of the distance at the start Default: 0.85
---@field pinch_out_threshold? number how far they spread before a pinch out counts. 1.15 is 115% Default: 1.15

---@class driftly.ConfigTouch
---@field swipe_threshold? number how far the fingers go before a swipe in a direction counts, in mm. 0 or less is the default Default: 15.0
---@field pinch_in_threshold? number how close the fingers come before a pinch in counts. 0.85 is 85% of the distance at the start Default: 0.85
---@field pinch_out_threshold? number how far they spread before a pinch out counts. 1.15 is 115% Default: 1.15
---@field tap_time? integer how long a tap may last, in ms Default: 250
---@field double_tap_time? integer how soon the second tap has to follow, in ms. A tap that runs `center-window`, as 3 fingers do by default, waits this long Default: 300
---@field hold_time? integer how long the fingers rest before a drag counts as hold and swipe, in ms Default: 350
---@field tap_travel? number how far a finger may slip during a tap, in mm Default: 2.0

---@class driftly.ConfigXwayland
---@field enabled? boolean X11 apps run through the program `xwayland-satellite`, which driftwm starts. Without it they don't run, and the log says so. Default: true
---@field path? "xwayland-satellite"|string the program, as a name on `$PATH` or a full path Default: "xwayland-satellite"

---@class driftly.Config
---@field whiteboard? driftly.Whiteboard The whiteboard's settings, applied on save
---@field mod_key? "super"|"alt"|"mod3" The key that "mod" stands for in bindings: "super", "alt" or "mod3" (which some key has to be in the keymap first). Without this line it is Super, or Alt when driftwm runs in a window on another desktop, because that desktop keeps most Super keys for itself. When it is Alt, a binding that names both "mod" and "alt" is skipped. Default: "super"
---@field focus_follows_mouse? boolean The window under the pointer takes the focus without a click, also when the view moves a window under a pointer at rest. An action that goes to a window keeps the focus there. The empty canvas doesn't take the focus away, but a click on it does. Default: false
---@field focus_warps_pointer? boolean The pointer follows keyboard focus: when focus moves to another window by keyboard, IPC, activation, a new window or a close, the pointer jumps to the middle of that window where it lands on the screen, onto its monitor if needed. Focus that the pointer set (hover, a click, touch, a mouse binding) never moves it, and neither does focus that lands during a drag. Default: false
---@field session? driftly.ConfigSession What comes back at the next start. Windows suspended by hand or by `suspend_on_close` always do. The session is saved in `~/.local/state/driftwm/session.json`.
---@field input? driftly.ConfigInput
---@field cursor? driftly.ConfigCursor
---@field navigation? driftly.ConfigNavigation
---@field canvas? driftly.ConfigCanvas With a size, the canvas has a border. Panning and zooming keep the middle of the view inside it. An action that goes somewhere, such as `go-to-bookmark`, `home-toggle`, `focus-nearest`, `zoom-to-fit` or `msg camera`, can land outside. From there the view moves back in freely, but not farther out.
---@field zoom? driftly.ConfigZoom
---@field snap? driftly.ConfigSnap
---@field output? driftly.ConfigOutput
---@field background? driftly.ConfigBackground
---@field decorations? driftly.ConfigDecorations
---@field effects? driftly.ConfigEffects
---@field backend? driftly.ConfigBackend With two graphics cards, one draws everything, and the monitors on the other card show a copy. Changes of these two count at the next start.
---@field bindings? driftly.ConfigBindings
---@field mouse? driftly.ConfigMouse
---@field gestures? driftly.ConfigGestures
---@field touch? driftly.ConfigTouch
---@field xwayland? driftly.ConfigXwayland
---@field window_placement? "auto"|"center"|"cursor" Where a new window opens if no window rule gives it a place: "auto" — beside the focused window, or beside the nearest one in view. If there is no room, or after a click on the empty canvas, the same as "center" "center" — at the place that `focus_placement` names. The view follows it "cursor" — at the pointer, inside the part of the screen without panels, moved to the nearest spot where it covers no other window (inside the whiteboard frame under the pointer when it fits there). The view stays Default: "auto"
---@field focus_placement? "center"|"top"|"bottom"|"left"|"right"|"top-left"|"top-right"|"bottom-left"|"bottom-right" Where on the screen the view puts a window that it goes to: "center", "top", "bottom", "left", "right", "top-left", "top-right", "bottom-left" or "bottom-right". Panels are left out of the screen here. At an edge the window keeps the distance `[snap] outer_gap`, and a window that is too wide or too tall is centered that way. `center-window`, `focus-center` and `center-nearest` always put the window there. The first two return a filled window to the view it was filled in. `Alt+Tab`, an app that asks for the focus, `msg focus` and the focus that moves on after a close do it only when the window isn't fully on the screen. So does `focus-nearest`, but for a window that belongs to the focused window's cluster, or overlaps it, the view moves just far enough to show it. An `[[outputs]]` entry can set another place for one monitor. Default: "center"

---@class driftly.WindowRule
---@field name? string A label for the rule
---@field match driftly.WindowMatch Every criterion given must match
---@field position? integer[] [x, y], the middle of the window in canvas pixels, with y up. For a window pinned to the screen, from the middle of the monitor
---@field size? integer[] [width, height] when it opens, with driftwm's title bar and border
---@field fullscreen? boolean `true` opens the window fullscreen
---@field focus_on_open? boolean `false` opens it without the focus, and the view stays. A dialog takes the focus only when its parent window has it (default: true)
---@field widget? boolean|"movable" a window below all others that `Alt+Tab` and the navigation leave out true — can't be moved or resized by hand. `driftwm msg move` still moves it "movable" — can be moved and resized, and snaps to other widgets false — an ordinary window, the default
---@field pinned_to_screen? boolean `true` pins the window to the screen. `toggle-pin-to-screen` unpins it
---@field suspend_on_close? boolean `suspend_on_close` of `[session]` for these windows
---@field restore_windows? boolean|"relaunch" `restore_windows` of `[session]` for these windows. Only `app_id` counts for the restore, because saved windows have no title true — they come back as stand-ins "relaunch" — they come back, and the apps start by themselves false — they are not saved
---@field preserve_aspect_ratio? boolean `true` keeps the proportions when it is resized by hand
---@field decoration? "client"|"server"|"minimal"|"none" who draws the title bar (default: `default_mode` of `[decorations]`) "client" — the app "server" — driftwm "minimal" — nobody. Shadow, corners and border stay "none" — nobody, and no shadow, corners or border, also if a rule sets them
---@field blur? boolean `true` blurs what is behind the window. It costs GPU time, less when zoomed out. `false` doesn't undo `blur` of `[decorations]`
---@field opacity? number from 0.0 to 1.0. It stays the same with and without the focus (default: `opacity` and `opacity_focused` of `[decorations]`)
---@field pass_keys? boolean|("mod+return"|"mod+f"|string)[] key bindings that go to the app instead of driftwm true — all of them ["mod+return", "mod+f"] — only these false — none, the default
---@field pass_mouse? boolean|("alt+left"|"alt+right"|string)[] mouse bindings that go to the app instead of driftwm true — all of them, over this window ["alt+left", "alt+right"] — only these false — none, the default
---@field border_width? integer in pixels. 0 is no border. Not with the decoration "none"
---@field border_color? string "#rrggbb" or "#rrggbbaa", without the focus
---@field border_color_focused? string "#rrggbb" or "#rrggbbaa", with the focus
---@field corner_radius? integer in pixels. Not with the decoration "none"
---@field shadow? boolean `true` or `false`. Not with the decoration "none"
---@field output? string monitor for fullscreen, and the first one it is pinned to, by connector name
---@field layer_order? integer order of layer surfaces on the same layer. A higher number is above. Windows ignore it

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
---@field scale? number size of everything on the monitor. 1.5 is 150% (default: from the size and resolution of the monitor)
---@field transform? "normal"|"90"|"180"|"270"|"flipped"|"flipped-90"|"flipped-180"|"flipped-270" rotate or mirror the picture: normal, 90, 180, 270, flipped, flipped-90, flipped-180 or flipped-270 (default: "normal")
---@field position? "auto"|string|integer[] "auto", from left to right, or [x, y], where the monitor is in the layout of all monitors. Always "auto" in the entry "*" (default: "auto")
---@field mode? "preferred"|"max"|"1920x1080"|"2560x1440@144"|string resolution and refresh rate (default: "preferred") "preferred" — what the monitor asks for. The safe choice "max" — the highest resolution, then the highest refresh rate "1920x1080" — a resolution that the monitor lists. driftwm starts with "preferred" if it isn't listed "2560x1440@144" — also one that the monitor doesn't list. Some monitors stay black with it
---@field hot_corners? driftly.MonitorHotCorners
---@field focus_placement? "center"|"top"|"bottom"|"left"|"right"|"top-left"|"top-right"|"bottom-left"|"bottom-right" `focus_placement` for this monitor
---@field outer_gap? number `outer_gap` of `[snap]` for this monitor
