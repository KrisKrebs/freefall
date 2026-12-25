// The bar as an ordinary window that asks to stay on top (X11, and Wayland
// desktops without layer shell, where the compositor places it).
import QtQuick
import QtQuick.Window

Window {
    width: 780
    height: content.height
    x: Screen.virtualX + (Screen.width - width) / 2
    y: Screen.virtualY + Screen.height - height - 64
    color: "transparent"
    flags: Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.Tool
    title: "Freefall"

    BarContent {
        id: content
        width: parent.width
    }
}
