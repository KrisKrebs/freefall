#!/bin/sh
# Freefall reads a browser page as text (the whole page, not one screen of it)
# from the accessibility bus. Chrome and its kin give their pages there only
# when they are started for it: ACCESSIBILITY_ENABLED=1 in the environment and
# --force-renderer-accessibility on the command line. Switching it on in a
# running browser does nothing, and the desktop's own accessibility switch is
# neither needed nor touched.
#
#   page-text-browser.sh install   your menu entries start the browser that way
#   page-text-browser.sh remove    take them out again
#   page-text-browser.sh status
#
# The entries are copies in ~/.local/share/applications (the system's files
# stay as they are). A browser that is already running has to be closed and
# started again. Accessibility costs the browser a little speed on big pages.
set -eu

dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mark="# freefall-page-text"
browsers="google-chrome chromium chromium-browser brave-browser microsoft-edge vivaldi-stable"

refresh() {
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$dir" >/dev/null 2>&1 || true
    for k in kbuildsycoca6 kbuildsycoca5; do
        command -v "$k" >/dev/null 2>&1 && "$k" >/dev/null 2>&1 || true
    done
}

case "${1:-status}" in
install)
    mkdir -p "$dir"
    found=0
    for id in $browsers; do
        for base in /usr/share/applications /usr/local/share/applications; do
            src="$base/$id.desktop"
            [ -f "$src" ] || continue
            dst="$dir/$id.desktop"
            if [ -e "$dst" ] && ! grep -q "^$mark" "$dst"; then
                echo "left alone (your own entry): $dst"
                continue 2
            fi
            {
                echo "$mark: a copy of $src that starts the browser with its pages readable"
                sed -E '/--force-renderer-accessibility/! s|^Exec=([^ ]+)(.*)$|Exec=env ACCESSIBILITY_ENABLED=1 \1 --force-renderer-accessibility\2|' "$src"
            } >"$dst.new"
            mv "$dst.new" "$dst"
            echo "written: $dst"
            found=1
            continue 2
        done
    done
    [ "$found" = 1 ] || { echo "no Chrome, Chromium, Brave, Edge or Vivaldi menu entry found"; exit 1; }
    refresh
    echo "Close the browser and start it again."
    ;;
remove)
    for id in $browsers; do
        dst="$dir/$id.desktop"
        if [ -f "$dst" ] && grep -q "^$mark" "$dst"; then
            rm -f "$dst"
            echo "removed: $dst"
        fi
    done
    refresh
    ;;
status)
    for id in $browsers; do
        dst="$dir/$id.desktop"
        [ -f "$dst" ] && grep -q "^$mark" "$dst" && echo "set up: $dst"
    done
    for pid in $(pgrep -u "$(id -u)" -x chrome 2>/dev/null || true); do
        args=$(tr '\0' ' ' <"/proc/$pid/cmdline" 2>/dev/null || true)
        case "$args" in *--type=*) continue ;; esac
        case "$args" in
        *--force-renderer-accessibility*) echo "running with readable pages: pid $pid" ;;
        *) echo "running without (close it and start it again): pid $pid" ;;
        esac
    done
    ;;
*)
    echo "usage: $0 install|remove|status"
    exit 2
    ;;
esac
