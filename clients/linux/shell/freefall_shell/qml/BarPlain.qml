// The orb as an ordinary window that asks to stay on top (X11, and Wayland
// desktops without layer shell, where the compositor places it).
import QtQuick
import QtQuick.Window

Window {
    width: content.width
    height: content.height
    x: Screen.virtualX + (Screen.width - width) / 2
    y: Screen.virtualY + 28
    color: "transparent"
    flags: Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool
    title: "Freefall"

    BarContent {
        id: content
    }
}
