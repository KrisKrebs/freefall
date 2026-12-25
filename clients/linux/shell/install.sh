#!/bin/sh
# Put the bar in the user's menu: a launcher in ~/.local/bin and a desktop
# entry. Nothing is started at login.
set -eu
here=$(dirname "$(readlink -f "$0")")
bin=${XDG_BIN_HOME:-$HOME/.local/bin}
apps=${XDG_DATA_HOME:-$HOME/.local/share}/applications
mkdir -p "$bin" "$apps"
printf '#!/bin/sh\nexec %s/freefall-shell "$@"\n' "$here" > "$bin/freefall-bar"
chmod +x "$bin/freefall-bar"
cat > "$apps/site.freefall.Freefall.desktop" <<D
[Desktop Entry]
Type=Application
Name=Freefall
Comment=Talk to your computer: it explains, draws and acts
Exec=$bin/freefall-bar
Icon=input-mouse
Categories=Utility;
StartupNotify=false
D
echo "installed: $bin/freefall-bar and $apps/site.freefall.Freefall.desktop"
