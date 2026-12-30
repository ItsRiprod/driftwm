# Start here

Welcome to driftly. Your desktop is one endless canvas: windows sit side by side on it, and you move the view around instead of switching between workspaces. Super is the key with the Windows logo.

Tick each box as you go. The ticks are saved.

- [ ] Open a terminal: press **Super + Return**. Close any window with **Super + Q**.
- [ ] Open apps: press **Super + Space**, type a name, press Enter.
- [ ] Learn the ten keys that matter: [[2-keys]]. **Super + /** lists every key, and Enter on a row runs it.
- [ ] Install the programs you want (notifications, the bar, screenshots, the lock screen): [[3-packages]].
- [ ] Make it look right (the bar, the launcher, notifications, the lock screen): [[4-look]].
- [ ] Pick a wallpaper: [[5-wallpaper]].
- [ ] Set up your monitors, if you have more than one or one looks wrong: [[6-monitors]].
- [ ] Make the terminal nicer (fish or zsh): [[7-terminal]].
- [ ] Know how to leave: **Super + Escape** opens the power menu (lock, suspend, log out, reboot, shut down). **Super + L** locks the screen. **Super + Ctrl + Shift + Q** pressed twice logs out.

The buttons: a code block with a ▶ in its corner runs when you click it. A block that needs your password opens a terminal for it, and asks for a second click within 3 seconds so it never runs by accident. A green button means it worked, red means it did not; the terminal shows why.

Check your setup at any time. This lists anything missing, with the fix for each:

```sh run > temp
driftly doctor
```

Your settings live in `~/.config/driftly/driftly.lua`. Saving it applies it at once, and a mistake shows a red bar with the line number instead of breaking anything. Nothing on these notes ever changes that file for you.

Click a link like [[2-keys]] to jump to that note. These notes are files in `~/.local/share/driftly/welcome/`; delete the frame when you no longer need it.
