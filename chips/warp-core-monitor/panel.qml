import QtQuick
import QtQuick.Layouts

// ISOLinear Starter Chip: Warp Core Live Harmonic Telemetry Monitor
// Pure declarative QtQuick panel hot-loaded into the Dynamic Canvas and bound
// reactively to `liveTelemetry` injected by the ISOLinear Quickshell host.
Rectangle {
    id: warpRoot
    implicitWidth: 680
    implicitHeight: 400
    color: "#080b12"
    radius: 12
    border.color: "#1c2a3a"
    border.width: 1

    property var liveTelemetry: ({})
    property real pulsePhase: 0.0
    property color accent: (liveTelemetry && liveTelemetry.themeAccent) ? liveTelemetry.themeAccent : "#00e5ff"
    property color amber: "#f5a623"
    property color textPrimary: "#e6edf3"
    property color textMuted: "#8b949e"

    property string statusLabel: (liveTelemetry && liveTelemetry.alertLevel === "yellow") ? "YELLOW ALERT" : "NOMINAL"
    property color statusColor: (liveTelemetry && liveTelemetry.alertLevel === "yellow") ? "#f5a623" : "#3fb950"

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
                text: "WARP CORE SCHEMATIC // LIVE SHIP TELEMETRY"
                color: warpRoot.accent
                font.family: "JetBrains Mono"
                font.pixelSize: 15
                font.bold: true
            }
            Item { Layout.fillWidth: true }
            Rectangle {
                width: 124
                height: 24
                radius: 12
                color: (warpRoot.statusLabel === "NOMINAL") ? "#0e2b24" : "#36250b"
                border.color: warpRoot.statusColor
                Text {
                    anchors.centerIn: parent
                    text: warpRoot.statusLabel
                    color: warpRoot.statusColor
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

            // Live Reactive Telemetry Matrix
            GridLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                columns: 2
                columnSpacing: 14
                rowSpacing: 14

                Rectangle {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    radius: 8
                    color: "#101726"
                    border.color: "#1e2c42"
                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 6
                        Text { text: "CORE LOAD (1M)"; color: warpRoot.textMuted; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true }
                        Text {
                            text: (warpRoot.liveTelemetry && warpRoot.liveTelemetry.cpuLoad !== undefined)
                                ? Number(warpRoot.liveTelemetry.cpuLoad).toFixed(2)
                                : "0.00"
                            color: warpRoot.textPrimary
                            font.family: "JetBrains Mono"
                            font.pixelSize: 22
                            font.bold: true
                        }
                        Item { Layout.fillHeight: true }
                        Text {
                            text: (warpRoot.liveTelemetry && warpRoot.liveTelemetry.uptimeSecs > 0)
                                ? ("Uptime: " + Math.floor(warpRoot.liveTelemetry.uptimeSecs / 60) + " min")
                                : "Harmonic chamber active"
                            color: warpRoot.accent
                            font.family: "Inter"
                            font.pixelSize: 11
                        }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    radius: 8
                    color: "#101726"
                    border.color: "#1e2c42"
                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 6
                        Text { text: "MEMORY MATRIX"; color: warpRoot.textMuted; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true }
                        Text {
                            text: (warpRoot.liveTelemetry && warpRoot.liveTelemetry.memTotalMb > 0)
                                ? (Math.round(warpRoot.liveTelemetry.memUsedPct) + "%")
                                : "NOMINAL"
                            color: warpRoot.textPrimary
                            font.family: "JetBrains Mono"
                            font.pixelSize: 22
                            font.bold: true
                        }
                        Item { Layout.fillHeight: true }
                        Text {
                            text: (warpRoot.liveTelemetry && warpRoot.liveTelemetry.memTotalMb > 0)
                                ? (warpRoot.liveTelemetry.memUsedMb + " / " + warpRoot.liveTelemetry.memTotalMb + " MiB")
                                : "Buffer allocation nominal"
                            color: warpRoot.accent
                            font.family: "Inter"
                            font.pixelSize: 11
                        }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    radius: 8
                    color: "#101726"
                    border.color: "#1e2c42"
                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 6
                        Text { text: "THERMAL CONDUITS"; color: warpRoot.textMuted; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true }
                        Text {
                            text: (warpRoot.liveTelemetry && warpRoot.liveTelemetry.maxTempC > 0)
                                ? (Number(warpRoot.liveTelemetry.maxTempC).toFixed(1) + " °C")
                                : "COOL"
                            color: warpRoot.textPrimary
                            font.family: "JetBrains Mono"
                            font.pixelSize: 22
                            font.bold: true
                        }
                        Item { Layout.fillHeight: true }
                        Text {
                            text: (warpRoot.liveTelemetry && warpRoot.liveTelemetry.acOnline !== false)
                                ? "Power: AC Line Online"
                                : ("Battery: " + Math.round(warpRoot.liveTelemetry.battery || 0) + "%")
                            color: warpRoot.accent
                            font.family: "Inter"
                            font.pixelSize: 11
                        }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    radius: 8
                    color: "#101726"
                    border.color: "#1e2c42"
                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 14
                        spacing: 6
                        Text { text: "SUBSPACE LINK"; color: warpRoot.textMuted; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true }
                        Text {
                            text: (warpRoot.liveTelemetry && warpRoot.liveTelemetry.netIface)
                                ? warpRoot.liveTelemetry.netIface
                                : "ONLINE"
                            color: warpRoot.textPrimary
                            font.family: "JetBrains Mono"
                            font.pixelSize: 20
                            font.bold: true
                        }
                        Item { Layout.fillHeight: true }
                        Text {
                            text: (warpRoot.liveTelemetry && warpRoot.liveTelemetry.netIp)
                                ? warpRoot.liveTelemetry.netIp
                                : "Conduit synchronized"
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
