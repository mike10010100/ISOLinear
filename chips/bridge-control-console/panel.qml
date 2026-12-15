import QtQuick
import QtQuick.Layouts

// ISOLinear Starter Chip: Barkley Bridge Control Console (v1.3.0)
// Interactive Dynamic QML Canvas panel bound to both live read-only telemetry
// (`liveTelemetry`) and the safe allowlisted OS-control bridge (`hmiBridge`).
Rectangle {
    id: bridgeConsole
    implicitWidth: 580
    implicitHeight: 390
    color: (liveTelemetry && liveTelemetry.themeBg) ? liveTelemetry.themeBg : "#080b12"
    radius: 10
    border.color: (liveTelemetry && liveTelemetry.themeBorder) ? liveTelemetry.themeBorder : "#1c2a3a"
    border.width: 1

    property var liveTelemetry: ({})
    property var hmiBridge: null
    property color accent: (liveTelemetry && liveTelemetry.themeAccent) ? liveTelemetry.themeAccent : "#00e5ff"
    property color surface: (liveTelemetry && liveTelemetry.themeSurface) ? liveTelemetry.themeSurface : "#12151f"
    property color textPrimary: (liveTelemetry && liveTelemetry.themeText) ? liveTelemetry.themeText : "#e6edf3"
    property color textMuted: (liveTelemetry && liveTelemetry.themeMuted) ? liveTelemetry.themeMuted : "#8b949e"

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 16
        spacing: 12

        RowLayout {
            Layout.fillWidth: true
            Text {
                text: "BARKLEY BRIDGE CONTROL CONSOLE // INTERACTIVE HMI"
                color: bridgeConsole.accent
                font.family: "JetBrains Mono"
                font.pixelSize: 12
                font.bold: true
                Layout.fillWidth: true
            }
            Rectangle {
                height: 22
                implicitWidth: bridgeStatusText.implicitWidth + 16
                radius: 11
                color: "#0e2b24"
                border.color: (bridgeConsole.hmiBridge && bridgeConsole.hmiBridge.lastError && bridgeConsole.hmiBridge.lastError.length > 0) ? "#ff7b72" : "#3fb950"
                Text {
                    id: bridgeStatusText
                    anchors.centerIn: parent
                    text: bridgeConsole.hmiBridge
                        ? (bridgeConsole.hmiBridge.busy ? "DISPATCHING" : bridgeConsole.hmiBridge.lastStatus)
                        : "STANDBY"
                    color: (bridgeConsole.hmiBridge && bridgeConsole.hmiBridge.lastError && bridgeConsole.hmiBridge.lastError.length > 0) ? "#ff7b72" : "#3fb950"
                    font.family: "JetBrains Mono"
                    font.pixelSize: 9
                    font.bold: true
                }
            }
        }

        // Audio Mixer
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 84
            radius: 8
            color: bridgeConsole.surface
            border.color: bridgeConsole.accent
            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 10
                spacing: 8
                RowLayout {
                    Layout.fillWidth: true
                    Text { text: "PIPEWIRE AUDIO MIXER"; color: bridgeConsole.textMuted; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; Layout.fillWidth: true }
                    Text {
                        text: (bridgeConsole.liveTelemetry && bridgeConsole.liveTelemetry.audioMuted)
                            ? "MUTED"
                            : (Math.round(((bridgeConsole.liveTelemetry && bridgeConsole.liveTelemetry.audioVol !== undefined) ? bridgeConsole.liveTelemetry.audioVol : 0.75) * 100) + "%")
                        color: (bridgeConsole.liveTelemetry && bridgeConsole.liveTelemetry.audioMuted) ? "#ff7b72" : bridgeConsole.accent
                        font.family: "JetBrains Mono"; font.pixelSize: 12; font.bold: true
                    }
                }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    Repeater {
                        model: [
                            { label: "25%", val: 0.25 },
                            { label: "50%", val: 0.50 },
                            { label: "75%", val: 0.75 },
                            { label: "100%", val: 1.00 }
                        ]
                        Rectangle {
                            Layout.fillWidth: true; height: 30; radius: 6
                            color: bvMouse.containsMouse ? bridgeConsole.accent : "#0a0d16"
                            border.color: bridgeConsole.accent
                            Text {
                                anchors.centerIn: parent; text: modelData.label
                                font.family: "JetBrains Mono"; font.pixelSize: 11; font.bold: true
                                color: bvMouse.containsMouse ? "#0a0b10" : bridgeConsole.textPrimary
                            }
                            MouseArea {
                                id: bvMouse; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                                onClicked: { if (bridgeConsole.hmiBridge) bridgeConsole.hmiBridge.setVolume(modelData.val); }
                            }
                        }
                    }
                    Rectangle {
                        Layout.preferredWidth: 72; height: 30; radius: 6
                        color: (bridgeConsole.liveTelemetry && bridgeConsole.liveTelemetry.audioMuted) ? "#3a1418" : "#0a0d16"
                        border.color: "#ff7b72"
                        Text {
                            anchors.centerIn: parent
                            text: (bridgeConsole.liveTelemetry && bridgeConsole.liveTelemetry.audioMuted) ? "UNMUTE" : "MUTE"
                            font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: "#ff7b72"
                        }
                        MouseArea {
                            anchors.fill: parent; cursorShape: Qt.PointingHandCursor
                            onClicked: { if (bridgeConsole.hmiBridge) bridgeConsole.hmiBridge.toggleMute(); }
                        }
                    }
                }
            }
        }

        // Theme Atmosphere Presets
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 80
            radius: 8
            color: bridgeConsole.surface
            border.color: "#222a3d"
            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 10
                spacing: 8
                Text { text: "LIVE SHIP ATMOSPHERE"; color: bridgeConsole.textMuted; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 8
                    Repeater {
                        model: [
                            { label: "CYAN", preset: "abyssal_cyan", swatch: "#00e5ff" },
                            { label: "AMBER", preset: "warp_amber", swatch: "#f5a623" },
                            { label: "VIOLET", preset: "nebula_violet", swatch: "#a371f7" },
                            { label: "EMERALD", preset: "emerald_matrix", swatch: "#3fb950" }
                        ]
                        Rectangle {
                            Layout.fillWidth: true; height: 30; radius: 6
                            color: btMouse.containsMouse ? modelData.swatch : "#0a0d16"
                            border.color: modelData.swatch; border.width: 1.5
                            Text {
                                anchors.centerIn: parent; text: modelData.label
                                font.family: "JetBrains Mono"; font.pixelSize: 11; font.bold: true
                                color: btMouse.containsMouse ? "#0a0b10" : modelData.swatch
                            }
                            MouseArea {
                                id: btMouse; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                                onClicked: { if (bridgeConsole.hmiBridge) bridgeConsole.hmiBridge.setTheme(modelData.preset); }
                            }
                        }
                    }
                }
            }
        }

        // Workspaces, Media & Quick Telemetry
        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 10

            Rectangle {
                Layout.fillWidth: true; Layout.fillHeight: true; radius: 8
                color: bridgeConsole.surface; border.color: "#222a3d"
                ColumnLayout {
                    anchors.fill: parent; anchors.margins: 10; spacing: 8
                    Text { text: "WORKSPACES"; color: bridgeConsole.textMuted; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true }
                    RowLayout {
                        Layout.fillWidth: true; spacing: 6
                        Repeater {
                            model: [1, 2, 3, 4]
                            Rectangle {
                                Layout.fillWidth: true; height: 30; radius: 6
                                property bool activeWs: (bridgeConsole.liveTelemetry && bridgeConsole.liveTelemetry.workspace === modelData)
                                color: activeWs ? bridgeConsole.accent : "#0a0d16"
                                border.color: bridgeConsole.accent
                                Text {
                                    anchors.centerIn: parent; text: "WS " + modelData
                                    font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true
                                    color: activeWs ? "#0a0b10" : bridgeConsole.textPrimary
                                }
                                MouseArea {
                                    anchors.fill: parent; cursorShape: Qt.PointingHandCursor
                                    onClicked: { if (bridgeConsole.hmiBridge) bridgeConsole.hmiBridge.switchWorkspace(modelData); }
                                }
                            }
                        }
                    }
                }
            }

            Rectangle {
                Layout.fillWidth: true; Layout.fillHeight: true; radius: 8
                color: bridgeConsole.surface; border.color: "#222a3d"
                ColumnLayout {
                    anchors.fill: parent; anchors.margins: 10; spacing: 8
                    Text { text: "MEDIA & LOCK"; color: bridgeConsole.textMuted; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true }
                    RowLayout {
                        Layout.fillWidth: true; spacing: 6
                        Repeater {
                            model: [
                                { label: "⏯", op: "media", arg: "play_pause" },
                                { label: "⏭", op: "media", arg: "next" },
                                { label: "LOCK", op: "lock", arg: "" }
                            ]
                            Rectangle {
                                Layout.fillWidth: true; height: 30; radius: 6
                                color: bmMouse.containsMouse ? bridgeConsole.accent : "#0a0d16"
                                border.color: modelData.op === "lock" ? "#f5a623" : bridgeConsole.accent
                                Text {
                                    anchors.centerIn: parent; text: modelData.label
                                    font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true
                                    color: bmMouse.containsMouse ? "#0a0b10" : (modelData.op === "lock" ? "#f5a623" : bridgeConsole.textPrimary)
                                }
                                MouseArea {
                                    id: bmMouse; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                                    onClicked: {
                                        if (!bridgeConsole.hmiBridge) return;
                                        if (modelData.op === "lock") {
                                            bridgeConsole.hmiBridge.lockScreen();
                                        } else {
                                            bridgeConsole.hmiBridge.media(modelData.arg);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
