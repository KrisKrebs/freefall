// A small button of the bar.
import QtQuick

Rectangle {
    id: chip
    property alias text: label.text
    property color tint: "#2affffff"
    property bool strong: false
    signal clicked()
    signal pressed()
    signal released()
    implicitWidth: label.implicitWidth + 20
    implicitHeight: 30
    radius: 8
    color: area.pressed ? Qt.lighter(tint, 1.5) : area.containsMouse ? Qt.lighter(tint, 1.25) : tint

    Text {
        id: label
        anchors.centerIn: parent
        color: "white"
        font.pixelSize: 13
        font.bold: chip.strong
    }
    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        onClicked: chip.clicked()
        onPressed: chip.pressed()
        onReleased: chip.released()
        onCanceled: chip.released()
    }
}
