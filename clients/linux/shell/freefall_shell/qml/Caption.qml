// What Freefall says, as light text over the screen: it comes in, stays long
// enough to read and leaves. Nothing to close and nothing that piles up; the
// words stay in the bar's history for whoever opens it.
import QtQuick

Item {
    id: root
    readonly property string said: shell.caption
    property string shown: ""
    property string kind: ""
    property real lift: 0
    anchors.horizontalCenter: parent.horizontalCenter
    anchors.bottom: parent.bottom
    anchors.bottomMargin: shell.barHeight + 10 + lift
    width: Math.min(parent.width - 80, 980)
    height: label.implicitHeight + 18
    opacity: 0

    function follow() {
        if (said.length) {
            shown = said
            kind = shell.captionKind
            leave.stop()
            enter.restart()
        } else {
            enter.stop()
            leave.restart()
        }
    }
    onSaidChanged: follow()
    Component.onCompleted: if (said.length) follow()

    Rectangle {
        anchors.centerIn: label
        width: label.contentWidth + 32
        height: label.contentHeight + 16
        radius: 14
        color: "#4d101014"
    }
    Text {
        id: label
        anchors.centerIn: parent
        width: parent.width - 32
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        textFormat: root.kind === "answer" ? Text.MarkdownText : Text.PlainText
        text: root.shown
        color: root.kind === "error" ? "#ff8a80" : root.kind === "you" ? "#c4d7ff" : "white"
        font.pixelSize: root.kind === "you" ? 16 : 20
        font.weight: Font.Medium
        style: Text.Outline
        styleColor: "#a0000000"
    }
    ParallelAnimation {
        id: enter
        NumberAnimation { target: root; property: "opacity"; to: 1; duration: 220; easing.type: Easing.OutCubic }
        NumberAnimation { target: root; property: "lift"; from: -16; to: 0; duration: 340; easing.type: Easing.OutCubic }
    }
    ParallelAnimation {
        id: leave
        NumberAnimation { target: root; property: "opacity"; to: 0; duration: 480; easing.type: Easing.InCubic }
        NumberAnimation { target: root; property: "lift"; to: 20; duration: 480; easing.type: Easing.InCubic }
    }
}
