// What the brain draws: a layer-shell surface over the whole screen that
// takes no input. Shown only while something is drawn or said.
import QtQuick
import QtQuick.Window
import Freefall
import org.kde.layershell as LayerShell

Window {
    visible: false
    color: "transparent"
    flags: Qt.FramelessWindowHint | Qt.WindowTransparentForInput | Qt.WindowDoesNotAcceptFocus
    title: "Freefall overlay"
    LayerShell.Window.scope: "freefall-overlay"
    LayerShell.Window.layer: LayerShell.Window.LayerOverlay
    LayerShell.Window.anchors: LayerShell.Window.AnchorTop | LayerShell.Window.AnchorBottom | LayerShell.Window.AnchorLeft | LayerShell.Window.AnchorRight
    LayerShell.Window.exclusionZone: -1
    LayerShell.Window.keyboardInteractivity: LayerShell.Window.KeyboardInteractivityNone

    InkCanvas {
        objectName: "ink"
        anchors.fill: parent
    }
    Caption {}
}
