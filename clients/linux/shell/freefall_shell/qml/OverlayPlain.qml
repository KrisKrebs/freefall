// What the brain draws, on X11: a window over the whole screen that the
// window manager leaves alone and that takes no input.
import QtQuick
import QtQuick.Window
import Freefall

Window {
    visible: false
    x: Screen.virtualX
    y: Screen.virtualY
    width: Screen.width
    height: Screen.height
    color: "transparent"
    flags: Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.WindowTransparentForInput | Qt.WindowDoesNotAcceptFocus | Qt.X11BypassWindowManagerHint | Qt.Tool
    title: "Freefall overlay"

    InkCanvas {
        objectName: "ink"
        anchors.fill: parent
    }
    Caption {}
}
