// The orb as a layer-shell surface: above other windows, top centre of the
// screen, only as large as what it shows, takes the keyboard only when clicked.
import QtQuick
import QtQuick.Window
import org.kde.layershell as LayerShell

Window {
    width: content.width
    height: content.height
    color: "transparent"
    flags: Qt.FramelessWindowHint
    title: "Freefall"
    LayerShell.Window.scope: "freefall-bar"
    LayerShell.Window.layer: LayerShell.Window.LayerTop
    LayerShell.Window.anchors: LayerShell.Window.AnchorTop
    LayerShell.Window.exclusionZone: 0
    LayerShell.Window.keyboardInteractivity: LayerShell.Window.KeyboardInteractivityOnDemand


    BarContent {
        id: content
    }
}
