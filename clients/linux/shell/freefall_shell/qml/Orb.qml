// The orb: Freefall's face on the screen, a soft blue blossom with a pointer
// in it. Bright while it listens, paler and turning while it works, grey
// while there is no brain; it swells with the voice while the user talks.
import QtQuick

Item {
    id: orb
    width: 84
    height: 84
    property string look: "idle"  // off, idle, working, talking
    property real level: 0  // microphone level, 0 to 1
    property real spin: 0  // radians
    property real breath: 0
    scale: 1 + 0.035 * breath + (look === "talking" ? 0.22 * level : 0)
    opacity: look === "off" ? 0.75 : 1
    Behavior on scale { NumberAnimation { duration: 90 } }
    onLookChanged: face.requestPaint()
    onSpinChanged: face.requestPaint()

    SequentialAnimation on breath {
        loops: Animation.Infinite
        NumberAnimation { from: 0; to: 1; duration: 1800; easing.type: Easing.InOutSine }
        NumberAnimation { from: 1; to: 0; duration: 1800; easing.type: Easing.InOutSine }
    }
    NumberAnimation on spin {
        running: orb.look === "working"
        loops: Animation.Infinite
        from: 0
        to: Math.PI / 3  // one petal further: the blossom looks the same again
        duration: 1400
    }

    Canvas {
        id: face
        anchors.fill: parent
        onPaint: {
            var c = getContext("2d")
            c.reset()
            c.scale(width / 64, height / 64)  // drawn on a 64 point square
            var cx = 32, cy = 32
            var tones = {
                "off": ["#e3e8ef", "#aebccd", "#8c9db3", "rgba(140,157,179,"],
                "idle": ["#d6fbff", "#31c6f4", "#1c86ea", "rgba(60,170,245,"],
                "talking": ["#e4fdff", "#27d0f7", "#1a7df0", "rgba(40,190,250,"],
                "working": ["#e6f3fb", "#8fc3ea", "#6d9ad6", "rgba(120,165,220,"]
            }[orb.look] || ["#d6fbff", "#31c6f4", "#1c86ea", "rgba(60,170,245,"]
            // The halo around it.
            var halo = c.createRadialGradient(cx, cy, 10, cx, cy, 32)
            halo.addColorStop(0, tones[3] + "0.50)")
            halo.addColorStop(1, tones[3] + "0)")
            c.fillStyle = halo
            c.fillRect(0, 0, 64, 64)
            // Six petals and the middle, one shape.
            c.beginPath()
            for (var i = 0; i < 6; i++) {
                var a = orb.spin + i * Math.PI / 3
                var px = cx + Math.cos(a) * 10.5, py = cy + Math.sin(a) * 10.5
                c.moveTo(px + 10.5, py)
                c.arc(px, py, 10.5, 0, 2 * Math.PI)
            }
            c.moveTo(cx + 14, cy)
            c.arc(cx, cy, 14, 0, 2 * Math.PI)
            var body = c.createRadialGradient(cx - 5, cy - 8, 2, cx, cy, 23)
            body.addColorStop(0, tones[0])
            body.addColorStop(0.55, tones[1])
            body.addColorStop(1, tones[2])
            c.fillStyle = body
            c.fill()
            // A soft light from the upper left, as on a drop of glass.
            var shine = c.createRadialGradient(cx - 7, cy - 10, 0, cx - 7, cy - 10, 13)
            shine.addColorStop(0, "rgba(255,255,255,0.55)")
            shine.addColorStop(1, "rgba(255,255,255,0)")
            c.fillStyle = shine
            c.fill()
            // The pointer, tip up and to the left.
            c.beginPath()
            c.moveTo(cx - 6.5, cy - 7)
            c.lineTo(cx + 7, cy - 1.5)
            c.lineTo(cx + 0.5, cy + 1.5)
            c.lineTo(cx - 2, cy + 7.5)
            c.closePath()
            c.lineJoin = "round"
            c.lineWidth = 3
            c.strokeStyle = "#17324d"
            c.fillStyle = "#17324d"
            c.stroke()
            c.fill()
        }
    }
}
