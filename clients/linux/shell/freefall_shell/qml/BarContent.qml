// The bar: one row to type, talk and stop, and an open question when there
// is one. What Freefall says appears over the screen (Caption.qml); the
// history, with every command, opens only on its button.
import QtQuick
import QtQuick.Layouts

Item {
    id: root
    height: plate.height + 16
    readonly property color accent: shell.talking ? "#ff453a" : shell.active ? "#30d158" : shell.connected ? "#4285ff" : "#98989d"
    readonly property bool asking: shell.question.kind !== undefined
    // The overlay puts what is said just above the bar, however tall it is.
    onHeightChanged: shell.barResized(height)
    Component.onCompleted: shell.barResized(height)

    Rectangle {
        id: plate
        x: 8
        y: 8
        width: root.width - 16
        height: column.implicitHeight + 20
        radius: 14
        color: "#f0161619"
        border.color: "#40ffffff"
        border.width: 1

        ColumnLayout {
            id: column
            x: 10
            y: 10
            width: plate.width - 20
            spacing: 8

            ListView {
                id: log
                visible: shell.expanded && count > 0
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(contentHeight, 320)
                clip: true
                spacing: 4
                model: shell.entries
                onCountChanged: positionViewAtEnd()
                delegate: Text {
                    required property var modelData
                    width: log.width
                    wrapMode: Text.Wrap
                    textFormat: modelData.kind === "answer" ? Text.MarkdownText : Text.PlainText
                    text: (modelData.kind === "you" ? "> " : "") + modelData.text
                    color: modelData.kind === "error" ? "#ff6961" : modelData.kind === "you" ? "#8ab4ff" : modelData.kind === "say" || modelData.kind === "answer" ? "white" : "#a0a0a8"
                    font.pixelSize: modelData.kind === "note" || modelData.kind === "cmd" ? 12 : 14
                    font.family: modelData.kind === "cmd" ? "monospace" : Qt.application.font.family
                }
            }

            Rectangle {
                visible: root.asking
                Layout.fillWidth: true
                Layout.preferredHeight: ask.implicitHeight + 20
                radius: 10
                color: "#33ffd60a"
                border.color: "#99ffd60a"
                border.width: 1

                RowLayout {
                    id: ask
                    x: 10
                    y: 10
                    width: parent.width - 20
                    spacing: 8

                    Text {
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        color: "white"
                        font.pixelSize: 13
                        text: root.asking ? shell.question.text : ""
                    }
                    Chip {
                        Layout.alignment: Qt.AlignBottom
                        strong: true
                        tint: "#cc30d158"
                        text: shell.t(root.asking && shell.question.kind === "consent" ? "Accept" : "Yes")
                        onClicked: shell.answer(true)
                    }
                    Chip {
                        Layout.alignment: Qt.AlignBottom
                        text: shell.t(root.asking && shell.question.kind === "consent" ? "Decline" : "No")
                        onClicked: shell.answer(false)
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Rectangle {
                    width: 10
                    height: 10
                    radius: 5
                    color: root.accent
                }
                Text {
                    Layout.preferredWidth: 96
                    elide: Text.ElideRight
                    color: "#d0d0d8"
                    font.pixelSize: 12
                    text: shell.status
                }
                Rectangle {
                    Layout.fillWidth: true
                    height: 30
                    radius: 8
                    color: "#1affffff"
                    border.color: input.activeFocus ? root.accent : "#26ffffff"
                    border.width: 1

                    TextInput {
                        id: input
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 10
                        verticalAlignment: TextInput.AlignVCenter
                        clip: true
                        color: "white"
                        selectionColor: "#4285ff"
                        font.pixelSize: 14
                        enabled: shell.connected
                        onAccepted: {
                            shell.submit(text)
                            text = ""
                        }
                        Keys.onEscapePressed: shell.active ? shell.stop() : shell.toggle()
                    }
                    Text {
                        anchors.fill: input
                        verticalAlignment: Text.AlignVCenter
                        visible: input.text.length === 0
                        color: "#80ffffff"
                        font.pixelSize: 14
                        elide: Text.ElideRight
                        text: shell.t("What should I do?") + (shell.talkKeys ? "   (" + shell.t("talk") + ": " + shell.talkKeys + ")" : "")
                    }
                }
                Chip {
                    id: mic
                    implicitWidth: 44
                    text: "Mic"
                    strong: shell.talking
                    tint: shell.talking ? "#ccff453a" : "#2affffff"
                    onPressed: shell.talk(true)
                    onReleased: shell.talk(false)

                    Rectangle {
                        anchors.left: parent.left
                        anchors.bottom: parent.bottom
                        anchors.margins: 3
                        height: 3
                        radius: 1.5
                        width: (parent.width - 6) * shell.level
                        color: "white"
                        visible: shell.talking
                    }
                }
                Chip {
                    // Click: Guide (shows, never acts) <-> Drive (acts, asks first).
                    tint: shell.mode === "drive" ? "#ccff9f0a" : "#2affffff"
                    text: shell.modeLabel
                    onClicked: shell.switchMode()
                }
                Chip {
                    visible: shell.active || shell.talking
                    strong: true
                    tint: "#ccff453a"
                    text: shell.t("Stop")
                    onClicked: shell.stop()
                }
                Chip {
                    implicitWidth: 30
                    text: shell.expanded ? "v" : "^"
                    onClicked: shell.toggle()
                }
            }
        }
    }
}
