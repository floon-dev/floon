#!/bin/bash
# The staged home of a set: its shell, its terminal's look and fonts, and
# floon's settings. What is there stays, so it can run again and again.
#   SET=logbook ./make-home.sh
source "$(dirname "$0")/env.sh"
H="$STAGE/home"
mkdir -p "$H/.config/floon" "$H/.config/glib-2.0/settings" "$H/.local/share/fonts" "$H/.local/share/org.gnome.Ptyxis/palettes" \
  "$STAGE"/{bin,rt,run,raw}
chmod 700 "$STAGE/rt" "$STAGE/run"
echo '[ -f ~/.bashrc ] && . ~/.bashrc' > "$H/.bash_profile"
cat > "$H/.bashrc" <<'RC'
# The shell of the staged home: a short prompt with the folder; floon
# shows the branch itself.
PS1='\[\e[34m\]\w\[\e[0m\] \$ '
HISTFILE=
alias ls='ls --color=auto'
alias ll='ls -l --color=auto'
RC
cat > "$H/.gitconfig" <<'RC'
[user]
	name = Robin Meyer
	email = robin@example.com
[init]
	defaultBranch = main
[core]
	hooksPath = /dev/null
[commit]
	gpgsign = false
RC
printf 'loglevel=error\nupdate-notifier=false\n' > "$H/.npmrc"
[ -f "$H/.config/floon/config.toml" ] || printf '[updates]\ncheck = true\nauto_install = false\n' > "$H/.config/floon/config.toml"
cp "$SHOTS/terminal/keyfile" "$H/.config/glib-2.0/settings/keyfile"
cp "$SHOTS"/terminal/*.palette "$H/.local/share/org.gnome.Ptyxis/palettes/"
# JetBrains Mono, fetched once for all sets.
FONT="$SHOTS/stage/dl/jbm.zip"
if [ ! -f "$FONT" ]; then
  mkdir -p "$(dirname "$FONT")"
  curl -fsSL -o "$FONT" https://github.com/JetBrains/JetBrainsMono/releases/download/v2.304/JetBrainsMono-2.304.zip
fi
[ -f "$H/.local/share/fonts/JetBrainsMono-Regular.ttf" ] || unzip -qjo "$FONT" 'fonts/ttf/JetBrainsMono-*.ttf' -d "$H/.local/share/fonts"
# Claude Code: the real one, but it talks to stand-in.py instead of the API,
# and knows nothing of yours. Its folders are the staged home's.
if command -v claude >/dev/null; then
  rm -f "$STAGE/bin/claude"
  cat > "$STAGE/bin/claude" <<RC
#!/bin/bash
export DISABLE_AUTOUPDATER=1 CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1
export ANTHROPIC_BASE_URL=http://127.0.0.1:$STAND_IN ANTHROPIC_API_KEY=staged-key-for-pictures-only
id=(--session-id "\$(cat /proc/sys/kernel/random/uuid)")
for word in "\$@"; do
  case "\$word" in --resume|-r|--continue|-c|--session-id|-p|--print) id=() ;; esac
done
exec -a claude $(command -v claude) --settings $STAGE/claude-settings.json --model claude-opus-5-6 "\${id[@]}" "\$@"
RC
  chmod +x "$STAGE/bin/claude"
  cp "$SHOTS/terminal/claude-settings.json" "$STAGE/claude-settings.json"
  python3 "$SHOTS/terminal/claude-home.py" "$H"
fi
# The other agents are only offered in the list of a new tab: floon looks
# whether they are there.
for agent in codex agy opencode; do printf '#!/bin/sh\nexit 1\n' > "$STAGE/bin/$agent"; chmod +x "$STAGE/bin/$agent"; done
# floon's own icons, those of the version that is shown.
rm -f "$STAGE/bin/floon"; cp "$FLOON" "$STAGE/bin/floon"
"$SHOTS/cli.sh" font install >/dev/null
staged fc-cache -f "$H/.local/share/fonts"
# What plugins run on, as floon fetched it for yours: not fetched again.
if [ -d "$HOME/.local/share/floon/plugins/tools" ]; then
  mkdir -p "$H/.local/share/floon/plugins"
  cp -r "$HOME/.local/share/floon/plugins/tools" "$H/.local/share/floon/plugins/"
fi
"$SHOTS/cli.sh" --version
