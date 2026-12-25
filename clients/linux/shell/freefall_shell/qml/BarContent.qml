// Freefall on the screen: the orb at the top with a small pill under it that
// says what it is doing, and a stop button while there is something to stop.
// A click on the orb opens the panel to type, talk, switch the mode or read
// the history; a question (consent, a confirmation) opens it by itself. What
// Freefall says is written over the screen (Caption.qml).
import QtQuick
import QtQuick.Layouts

Item {
    id: root
    property bool open: false
    property bool gear: false  // the settings row: who pays, and what is left
    readonly property bool asking: shell.question.kind !== undefined
    readonly property bool busy: shell.active || shell.talking
    // While Freefall works with the real mouse, the history stays folded: the
    // panel would lie over the app it works in (over the canvas it draws on),
    // and it is in every screenshot the model plans from. It is back when the
    // task is done; a click on the orb opens it at any time.
    readonly property bool acting: shell.active && shell.mode === "drive"
    readonly property bool panelShown: open || asking || (shell.expanded && !acting)
    readonly property color accent: shell.talking ? "#ff453a" : shell.active ? "#30d158" : shell.connected ? "#4285ff" : "#98989d"
    width: panelShown ? 576 : Math.max(pill.width + 24, 96)
    height: (panelShown ? plate.y + plate.height : pill.y + pill.height) + 10
    onHeightChanged: shell.barResized(height)
    Component.onCompleted: shell.barResized(height)
    onAskingChanged: if (asking) open = false

    Orb {
        id: orb
        anchors.horizontalCenter: parent.horizontalCenter
        y: 4
        look: !shell.connected ? "off" : shell.talking ? "talking" : shell.active ? "working" : "idle"
        level: shell.level

        MouseArea {
            anchors.fill: parent
            anchors.margins: 12
            cursorShape: Qt.PointingHandCursor
            onClicked: {
                root.open = !root.panelShown
                if (!root.open && shell.expanded)
                    shell.toggle()
                if (root.open)
                    input.forceActiveFocus()
            }
        }
    }

    Rectangle {
        id: pill
        anchors.horizontalCenter: parent.horizontalCenter
        y: 70
        height: 24
        radius: 12
        width: row.implicitWidth + (stop.visible ? 14 : 22)
        color: "#ebe6eef6"
        border.width: 1
        border.color: "#22000000"

        Row {
            id: row
            x: 11
            height: parent.height
            spacing: 6

            Rectangle {  // Drive acts on the real pointer: say so at a glance
                visible: shell.mode === "drive"
                anchors.verticalCenter: parent.verticalCenter
                width: 6
                height: 6
                radius: 3
                color: "#ff9f0a"
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, 260)
                elide: Text.ElideRight
                color: "#1b2430"
                font.pixelSize: 12
                font.weight: Font.DemiBold
                text: shell.title.length && !shell.talking ? shell.title : shell.status
            }
            Text {  // what is left of the key's credit, or that the subscription pays
                visible: text.length > 0
                anchors.verticalCenter: parent.verticalCenter
                color: shell.source === "plan" ? "#5b6676" : "#2d6a3e"
                font.pixelSize: 11
                text: shell.creditLeft
            }
            Rectangle {
                id: stop
                visible: root.busy
                anchors.verticalCenter: parent.verticalCenter
                width: 16
                height: 16
                radius: 8
                color: stopArea.containsMouse ? "#c0392b" : "#0b0b0d"

                Rectangle {
                    anchors.centerIn: parent
                    width: 6
                    height: 6
                    radius: 1.5
                    color: "white"
                }
                MouseArea {
                    id: stopArea
                    anchors.fill: parent
                    anchors.margins: -4
                    hoverEnabled: true
                    onClicked: shell.stop()
                }
            }
        }
    }

    Rectangle {
        id: plate
        visible: root.panelShown
        x: 8
        y: pill.y + pill.height + 8
        width: root.width - 16
        height: column.implicitHeight + 20
        radius: 16
        color: "#f20b0b0d"
        border.color: "#30ffffff"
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
                visible: root.gear
                Layout.fillWidth: true
                spacing: 6

                Chip {
                    radius: 15
                    strong: shell.source === "credit"
                    tint: shell.source === "credit" ? "#cc30a14e" : "#2affffff"
                    text: shell.t("Anthropic key")
                    onClicked: shell.setSource("credit")
                }
                Chip {
                    radius: 15
                    strong: shell.source === "plan"
                    tint: shell.source === "plan" ? "#cc4285ff" : "#2affffff"
                    text: shell.t("ChatGPT plan")
                    onClicked: shell.setSource("plan")
                }
                Text {
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                    color: "#c8c8d0"
                    font.pixelSize: 12
                    text: shell.creditDetail
                }
                Rectangle {  // set the count to what the Console shows
                    visible: shell.creditDetail.length > 0
                    width: 74
                    height: 26
                    radius: 13
                    color: "#1affffff"
                    border.color: left.activeFocus ? root.accent : "#26ffffff"
                    border.width: 1

                    TextInput {
                        id: left
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 10
                        verticalAlignment: TextInput.AlignVCenter
                        clip: true
                        color: "white"
                        font.pixelSize: 12
                        onAccepted: {
                            shell.setCreditLeft(text)
                            text = ""
                            input.forceActiveFocus()
                        }
                    }
                    Text {
                        anchors.fill: left
                        verticalAlignment: Text.AlignVCenter
                        visible: left.text.length === 0
                        color: "#80ffffff"
                        font.pixelSize: 12
                        text: shell.t("left") + " $"
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Rectangle {
                    Layout.fillWidth: true
                    height: 32
                    radius: 16
                    color: "#1affffff"
                    border.color: input.activeFocus ? root.accent : "#26ffffff"
                    border.width: 1

                    TextInput {
                        id: input
                        anchors.fill: parent
                        anchors.leftMargin: 14
                        anchors.rightMargin: 14
                        verticalAlignment: TextInput.AlignVCenter
                        clip: true
                        color: "white"
                        selectionColor: "#4285ff"
                        font.pixelSize: 14
                        enabled: shell.connected
                        onAccepted: {
                            shell.submit(text)
                            text = ""
                            root.open = false
                        }
                        Keys.onEscapePressed: {
                            if (shell.active)
                                shell.stop()
                            else {
                                root.open = false
                                if (shell.expanded)
                                    shell.toggle()
                            }
                        }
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
                    implicitWidth: 44
                    radius: 15
                    text: "Mic"
                    strong: shell.talking
                    tint: shell.talking ? "#ccff453a" : "#2affffff"
                    onPressed: shell.talk(true)
                    onReleased: shell.talk(false)
                }
                Chip {
                    // Click: Guide (shows, never acts) <-> Drive (acts, asks first).
                    radius: 15
                    tint: shell.mode === "drive" ? "#ccff9f0a" : "#2affffff"
                    text: shell.modeLabel
                    onClicked: shell.switchMode()
                }
                Chip {
                    implicitWidth: 30
                    radius: 15
                    text: shell.expanded ? "^" : "v"
                    onClicked: shell.toggle()
                }
                Rectangle {  // the gear: the key or the subscription, and the credit
                    id: gearChip
                    implicitWidth: 30
                    implicitHeight: 30
                    radius: 15
                    color: root.gear ? "#664285ff" : gearArea.containsMouse ? "#40ffffff" : "#2affffff"

                    Canvas {
                        anchors.centerIn: parent
                        width: 18
                        height: 18
                        onPaint: {
                            var c = getContext("2d")
                            c.reset()
                            c.translate(9, 9)
                            c.fillStyle = "white"
                            for (var i = 0; i < 8; i++) {  // the teeth
                                c.save()
                                c.rotate(i * Math.PI / 4)
                                c.fillRect(-1.7, -8.2, 3.4, 3.4)
                                c.restore()
                            }
                            c.beginPath()
                            c.arc(0, 0, 5.8, 0, 2 * Math.PI)
                            c.fill()
                            c.globalCompositeOperation = "destination-out"
                            c.beginPath()
                            c.arc(0, 0, 2.5, 0, 2 * Math.PI)
                            c.fill()
                        }
                    }
                    MouseArea {
                        id: gearArea
                        anchors.fill: parent
                        hoverEnabled: true
                        onClicked: root.gear = !root.gear
                    }
                }
            }
        }
    }
}
