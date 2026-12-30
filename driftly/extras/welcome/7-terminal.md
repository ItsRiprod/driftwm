# Terminal

**Super + Return** opens foot, a fast and simple terminal. It starts the shell your account uses (bash, unless you changed it). Pick one of these to make it nicer: both add a clear prompt (starship) and `z`, which jumps to folders you used before by part of their name (`z down` goes to Downloads).

## fish

Friendly out of the box: suggestions as you type, colors, no setup. Adds two lines to `~/.config/fish/config.fish` when they are not there yet.

```sh run term confirm
sudo pacman -S --needed fish zoxide starship ttf-nerd-fonts-symbols
config=${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish
mkdir -p "${config%/*}"
for line in 'zoxide init fish | source' 'starship init fish | source'; do
    grep -qxF "$line" "$config" 2>/dev/null || echo "$line" >>"$config"
done
```

Make fish the shell your account uses (asks for your password; new terminals use it):

```sh run term confirm
chsh -s /usr/bin/fish
```

## zsh

The shell many guides assume, with suggestions and colors from Arch's own plugin packages. Writes `~/.zshrc` only when you have none.

```sh run term confirm
sudo pacman -S --needed zsh zsh-completions zsh-autosuggestions zsh-syntax-highlighting zoxide starship ttf-nerd-fonts-symbols
if [ -e ~/.zshrc ]; then
    echo "You already have a ~/.zshrc, so it was left as it is."
else
    cat >~/.zshrc <<'ZSHRC'
HISTFILE=~/.zsh_history
HISTSIZE=10000
SAVEHIST=10000
setopt share_history hist_ignore_dups
autoload -Uz compinit && compinit
source /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh
source /usr/share/zsh/plugins/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh
eval "$(zoxide init zsh)"
eval "$(starship init zsh)"
ZSHRC
    echo "Wrote ~/.zshrc."
fi
```

Make zsh the shell your account uses:

```sh run term confirm
chsh -s /usr/bin/zsh
```

Your shell does not change how driftly starts: the desktop finds its programs either way.
