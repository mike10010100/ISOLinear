import QtQuick

// ISOLinear Starter Chip: Deep Space Orbital Chronometer Screensaver
// Pure declarative QtQuick fullscreen screensaver for Quickshell.
Rectangle {
    id: saverRoot
    anchors.fill: parent
    color: "#04060b"

    property real drift: 0.0
    property string clockText: Qt.formatTime(new Date(), "HH:mm:ss")
    property string dateText: Qt.formatDate(new Date(), "ddd MMM dd").toUpperCase()

    NumberAnimation on drift {
        from: 0.0
        to: 1.0
        duration: 28000
        loops: Animation.Infinite
        running: true
    }

    Timer {
        interval: 1000
        repeat: true
        running: true
        onTriggered: {
            saverRoot.clockText = Qt.formatTime(new Date(), "HH:mm:ss")
            saverRoot.dateText = Qt.formatDate(new Date(), "ddd MMM dd").toUpperCase()
        }
    }

    // Subtle drifting starfield
    Repeater {
        model: 54
        delegate: Rectangle {
            required property int index
            property real baseX: ((index * 73 + 19) % 100) / 100.0
            property real baseY: ((index * 41 + 11) % 100) / 100.0
            property real speed: 0.25 + (index % 4) * 0.25
            x: ((baseX + saverRoot.drift * speed) % 1.0) * saverRoot.width
            y: baseY * saverRoot.height
            width: (index % 3) + 1.5
            height: width
            radius: width / 2
            color: index % 7 === 0 ? "#00e5ff" : "#d8e6ff"
            opacity: 0.25 + (index % 5) * 0.14
        }
    }

    // Central orbital chronometer
    Item {
        width: 320
        height: 320
        anchors.centerIn: parent

        Rectangle {
            anchors.fill: parent
            radius: width / 2
            color: "transparent"
            border.color: "#123244"
            border.width: 2
        }

        Rectangle {
            width: 270
            height: 270
            anchors.centerIn: parent
            radius: width / 2
            color: "#080e18"
            opacity: 0.86
            border.color: "#00e5ff"
            border.width: 1
        }

        Column {
            anchors.centerIn: parent
            spacing: 8

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                text: saverRoot.clockText
                color: "#e6edf3"
                font.family: "JetBrains Mono"
                font.pixelSize: 42
                font.bold: true
            }

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                text: saverRoot.dateText
                color: "#00e5ff"
                font.family: "JetBrains Mono"
                font.pixelSize: 13
                font.letterSpacing: 3
            }

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                text: "ISOLINEAR // STANDBY"
                color: "#6e7f91"
                font.family: "JetBrains Mono"
                font.pixelSize: 10
                font.letterSpacing: 2
            }
        }
    }
}
