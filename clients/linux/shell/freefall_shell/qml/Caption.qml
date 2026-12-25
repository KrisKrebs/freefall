// What Freefall says, written onto the screen the way a pen would: a dot
// lands, writes the words into a small dark capsule, word by word, steps
// aside and rests; after the time it takes to read, all of it leaves. Nothing
// to close and nothing that piles up; the words stay in the bar's history.
import QtQuick

Item {
    id: root
    readonly property string said: shell.caption
    property string full: ""
    property string kind: ""
    property var words: []
    property int count: 0  // words written so far
    property bool writing: false
    property bool penDown: false
    readonly property bool own: kind === "you"  // the user's words: light capsule
    readonly property color paper: own ? "#f2ffffff" : "#f20b0b0d"
    readonly property color ink: kind === "error" ? "#ff9aa8" : own ? "#15171c" : "#ffffff"
    readonly property int padH: 14
    readonly property int padV: 8
    readonly property int dot: 11
    readonly property real maxText: Math.min(parent.width * 0.5, 620)

    // The left edge stays where the pen landed: the capsule grows to the right.
    // Where: next to the spot Freefall last worked on or pointed at (below
    // it, or above when there is no room), else at the top in the middle.
    readonly property real full_w: measure.contentWidth + 2 * padH + 12 + dot
    readonly property real full_h: measure.contentHeight + 2 * padV
    readonly property bool placed: shell.captionX >= 0 && shell.captionY >= 0
    x: Math.round(placed ? Math.max(16, Math.min(parent.width - full_w - 16, shell.captionX - 18)) : (parent.width - (measure.contentWidth + 2 * padH)) / 2)
    y: Math.round(!placed ? Math.max(72, parent.height * 0.2) : shell.captionY + 30 + full_h > parent.height - 16 ? Math.max(16, shell.captionY - 30 - full_h) : shell.captionY + 30)
    width: capsule.width + 12 + dot
    height: capsule.height
    opacity: 0
    scale: 1

    function follow() {
        if (said.length) {
            full = said
            kind = shell.captionKind
            words = said.split(/(?<=\s)/)  // each word keeps its space
            count = 0
            writing = true
            penDown = false
            leave.stop()
            root.scale = 1
            root.opacity = 1
            write.interval = Math.max(18, Math.min(55, 1500 / Math.max(1, words.length)))
            land.restart()
        } else {
            write.stop()
            land.stop()
            leave.restart()
        }
    }
    onSaidChanged: follow()
    Component.onCompleted: if (said.length) follow()

    // The pen lands first (a ring), then writes.
    SequentialAnimation {
        id: land
        NumberAnimation { target: pen; property: "scale"; from: 0.2; to: 1; duration: 160; easing.type: Easing.OutBack }
        PauseAnimation { duration: 90 }
        ScriptAction { script: { root.penDown = true; write.restart() } }
    }
    Timer {
        id: write
        repeat: true
        onTriggered: {
            root.count += 1
            if (root.count >= root.words.length) {
                stop()
                root.writing = false
            }
        }
    }
    ParallelAnimation {
        id: leave
        NumberAnimation { target: root; property: "opacity"; to: 0; duration: 380; easing.type: Easing.InCubic }
        NumberAnimation { target: root; property: "scale"; to: 0.96; duration: 380; easing.type: Easing.InCubic }
    }

    // The whole text, unseen: where the lines break and how wide it ends up.
    TextEdit {
        id: measure
        opacity: 0
        enabled: false
        readOnly: true
        width: root.maxText
        wrapMode: TextEdit.Wrap
        textFormat: TextEdit.PlainText
        text: root.full
        font: label.font
    }
    Rectangle {
        id: capsule
        visible: root.penDown
        width: Math.max(height, label.contentWidth + 2 * root.padH + (root.writing ? root.dot + 4 : 0))
        height: label.contentHeight + 2 * root.padV
        radius: Math.min(height / 2, 19)
        color: root.paper
        border.width: 1
        border.color: root.own ? "#22000000" : "#30ffffff"
        clip: true  // the words appear as the capsule reaches them
        Behavior on width { NumberAnimation { duration: 80; easing.type: Easing.OutCubic } }
        TextEdit {
            id: label
            enabled: false
            readOnly: true
            x: root.padH
            y: root.padV
            width: root.maxText
            wrapMode: TextEdit.Wrap
            textFormat: TextEdit.PlainText
            text: root.words.slice(0, root.count).join("")
            color: root.ink
            font.pixelSize: 16
            font.weight: Font.Medium
        }
    }
    // The pen: a ring where it lands, the bright point at the end of the
    // writing, and a dot beside the capsule once the words are down.
    Rectangle {
        id: pen
        readonly property rect end: label.positionToRectangle(label.length)
        readonly property real lineY: root.padV + end.y + end.height / 2
        width: root.dot
        height: root.dot
        radius: root.dot / 2
        x: !root.penDown ? 0 : root.writing ? capsule.width - root.dot - 5 : capsule.width + 10
        y: (root.penDown ? lineY : capsule.height / 2) - root.dot / 2
        color: root.penDown && root.writing ? root.ink : root.own ? "#ffffff" : "#0b0b0d"
        border.width: root.penDown && root.writing ? 0 : root.penDown ? 1.5 : 3
        border.color: !root.penDown ? (root.own ? "#ffffff" : "#0b0b0d") : root.own ? "#40000000" : "#99ffffff"
        Rectangle {  // the ring's bright middle, before it writes
            visible: !root.penDown
            anchors.centerIn: parent
            width: 5
            height: 5
            radius: 2.5
            color: "#ffffff"
        }
        Behavior on color { ColorAnimation { duration: 160 } }
    }
}
