import QtQuick
import QtQuick.Layouts

// ISOLinear Starter Chip: Warp Core Harmonic Telemetry Monitor
// Pure declarative QtQuick panel hot-loaded into the Dynamic Canvas.
Rectangle {
    id: warpRoot
    implicitWidth: 680
    implicitHeight: 400
    color: "#080b12"
    radius: 12
    border.color: "#1c2a3a"
    border.width: 1

    property real pulsePhase: 0.0
    property color accent: "#00e5ff"
    property color amber: "#f5a623"
    property color textPrimary: "#e6edf3"
    property color textMuted: "#8b949e"

    NumberAnimation on pulsePhase {
        from: 0.0
        to: 1.0
        duration: 2400
        loops: Animation.Infinite
        running: true
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 20
        spacing: 16

        RowLayout {
            Layout.fillWidth: true
            Text {
                text: "WARP CORE SCHEMATIC // M/ARA-IV"
                color: warpRoot.accent
                font.family: "JetBrains Mono"
                font.pixelSize: 15
                font.bold: true
            }
            Item { Layout.fillWidth: true }
            Rectangle {
                width: 112
                height: 24
                radius: 12
                color: "#0e2b24"
                border.color: "#3fb950"
                Text {
                    anchors.centerIn: parent
                    text: "NOMINAL"
                    color: "#3fb950"
                    font.family: "JetBrains Mono"
                    font.pixelSize: 11
                    font.bold: true
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 24

            // Vertical Matter/Antimatter Intermix Chamber
            Rectangle {
                Layout.preferredWidth: 150
                Layout.fillHeight: true
                color: "#0d1320"
                radius: 10
                border.color: "#1c2a3a"

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 12
                    spacing: 8

                    Repeater {
                        model: 8
                        delegate: Rectangle {
                            required property int index
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            radius: 6
                            property real dist: Math.abs(((warpRoot.pulsePhase * 8.0) % 8.0) - index)
                            property real glow: Math.max(0.18, 1.0 - Math.min(dist, 8.0 - dist) * 0.35)
                            color: index === 3 || index === 4
                                ? Qt.rgba(0.96, 0.65, 0.14, glow)
                                : Qt.rgba(0.0, 0.90, 1.0, glow)
                            border.color: Qt.rgba(1, 1, 1, 0.15)
                        }
                    }
                }
            }

            // Telemetry Matrix
            GridLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                columns: 2
                columnSpacing: 14
                rowSpacing: 14

                Repeater {
                    model: [
                        { label: "DILITHIUM MATRIX", val: "99.4%", note: "Recrystallization active" },
                        { label: "INTERMIX RATIO", val: "1 : 1", note: "Matter / Antimatter locked" },
                        { label: "PLASMA CONDUITS", val: "4,280 K", note: "Thermal variance < 0.2%" },
                        { label: "CONTAINMENT FIELD", val: "99.98%", note: "Magnetic seals nominal" }
                    ]
                    delegate: Rectangle {
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        radius: 8
                        color: "#101726"
                        border.color: "#1e2c42"

                        ColumnLayout {
                            anchors.fill: parent
                            anchors.margins: 14
                            spacing: 6

                            Text {
                                text: modelData.label
                                color: warpRoot.textMuted
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                font.bold: true
                            }
                            Text {
                                text: modelData.val
                                color: warpRoot.textPrimary
                                font.family: "JetBrains Mono"
                                font.pixelSize: 22
                                font.bold: true
                            }
                            Item { Layout.fillHeight: true }
                            Text {
                                text: modelData.note
                                color: warpRoot.accent
                                font.family: "Inter"
                                font.pixelSize: 11
                            }
                        }
                    }
                }
            }
        }
    }
}
