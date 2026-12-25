// The bar as a layer-shell surface: above other windows, bottom centre of
// the screen, takes the keyboard only when clicked.
import QtQuick
import QtQuick.Window
import org.kde.layershell as LayerShell

Window {
    width: 780
    height: content.height
    color: "transparent"
    flags: Qt.FramelessWindowHint
    title: "Freefall"
    LayerShell.Window.scope: "freefall-bar"
    LayerShell.Window.layer: LayerShell.Window.LayerTop
    LayerShell.Window.anchors: LayerShell.Window.AnchorBottom
    LayerShell.Window.exclusionZone: 0
    LayerShell.Window.keyboardInteractivity: LayerShell.Window.KeyboardInteractivityOnDemand

    BarContent {
        id: content
        width: parent.width
    }
}
