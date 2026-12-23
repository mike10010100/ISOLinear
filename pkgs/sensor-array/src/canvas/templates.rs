//! Curated GPU-accelerated Qt6/QML templates for the Dynamic Canvas,
//! live schematics, dashboards, and hot-reloadable screensavers.
//!
//! All templates are pure declarative QML bound to the read-only telemetry
//! properties exposed by the Quickshell host (`root`), requiring zero
//! subprocess execution inside QML.

/// Returns a built-in animated QML screensaver for the requested style
/// (`"starfield"`, `"orbital_clock"`, `"telemetry_matrix"`, or `"minimal"`).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn render_screensaver_qml(style: &str, accent: &str, bg: &str) -> String {
    match style.trim().to_ascii_lowercase().as_str() {
        "orbital_clock" | "orbital" | "clock" => format!(
            r##"import QtQuick

Item {{
    id: saverRoot
    anchors.fill: parent
    property real angle: 0

    Timer {{
        interval: 33
        running: true
        repeat: true
        onTriggered: saverRoot.angle = (saverRoot.angle + 0.4) % 360
    }}

    Rectangle {{
        anchors.fill: parent
        color: "{bg}"
    }}

    Canvas {{
        id: orbitCanvas
        anchors.fill: parent
        onPaint: {{
            var ctx = getContext("2d");
            ctx.reset();
            var cx = width / 2;
            var cy = height / 2;
            var r1 = Math.min(width, height) * 0.24;
            var r2 = r1 * 1.32;

            ctx.strokeStyle = "{accent}";
            ctx.globalAlpha = 0.22;
            ctx.lineWidth = 1.5;
            ctx.beginPath();
            ctx.arc(cx, cy, r1, 0, Math.PI * 2);
            ctx.stroke();

            ctx.globalAlpha = 0.12;
            ctx.beginPath();
            ctx.arc(cx, cy, r2, 0, Math.PI * 2);
            ctx.stroke();

            var rad = saverRoot.angle * Math.PI / 180.0;
            ctx.globalAlpha = 0.9;
            ctx.fillStyle = "{accent}";
            ctx.beginPath();
            ctx.arc(cx + Math.cos(rad) * r1, cy + Math.sin(rad) * r1, 5, 0, Math.PI * 2);
            ctx.fill();

            ctx.beginPath();
            ctx.arc(cx + Math.cos(-rad * 0.6) * r2, cy + Math.sin(-rad * 0.6) * r2, 3.5, 0, Math.PI * 2);
            ctx.fill();
        }}
        Connections {{
            target: saverRoot
            function onAngleChanged() {{ orbitCanvas.requestPaint(); }}
        }}
    }}

    Column {{
        anchors.centerIn: parent
        spacing: 8
        Text {{
            anchors.horizontalCenter: parent.horizontalCenter
            text: Qt.formatDateTime(new Date(), "HH:mm:ss")
            font.family: "JetBrains Mono"
            font.pixelSize: 56
            font.bold: true
            color: "{accent}"
        }}
        Text {{
            anchors.horizontalCenter: parent.horizontalCenter
            text: "ISOLINEAR // STANDBY ORBIT"
            font.family: "JetBrains Mono"
            font.pixelSize: 12
            color: "#8b949e"
        }}
    }}
}}
"##
        ),
        "telemetry_matrix" | "matrix" | "telemetry" => format!(
            r##"import QtQuick
import QtQuick.Layouts

Item {{
    anchors.fill: parent

    Rectangle {{
        anchors.fill: parent
        color: "{bg}"
    }}

    ColumnLayout {{
        anchors.centerIn: parent
        spacing: 18

        Text {{
            Layout.alignment: Qt.AlignHCenter
            text: "ISOLINEAR // SHIP TELEMETRY STANDBY"
            font.family: "JetBrains Mono"
            font.pixelSize: 14
            font.bold: true
            color: "{accent}"
        }}

        GridLayout {{
            columns: 2
            columnSpacing: 32
            rowSpacing: 12

            Text {{ text: "NETWORK"; font.family: "JetBrains Mono"; font.pixelSize: 12; color: "#8b949e" }}
            Text {{ text: typeof root !== "undefined" ? (root.telNetIface + " " + root.telNetIp) : "NOMINAL"; font.family: "JetBrains Mono"; font.pixelSize: 12; color: "#e6edf3" }}

            Text {{ text: "POWER"; font.family: "JetBrains Mono"; font.pixelSize: 12; color: "#8b949e" }}
            Text {{ text: typeof root !== "undefined" ? (root.telAcOnline ? "AC ONLINE" : (Math.round(root.telBattery) + "%")) : "ONLINE"; font.family: "JetBrains Mono"; font.pixelSize: 12; color: "#2ea043" }}

            Text {{ text: "POSTURE"; font.family: "JetBrains Mono"; font.pixelSize: 12; color: "#8b949e" }}
            Text {{ text: typeof root !== "undefined" ? root.telAlertLevel.toUpperCase() : "NOMINAL"; font.family: "JetBrains Mono"; font.pixelSize: 12; color: "{accent}" }}

            Text {{ text: "CHRONOMETER"; font.family: "JetBrains Mono"; font.pixelSize: 12; color: "#8b949e" }}
            Text {{ text: typeof root !== "undefined" ? root.clockTime : Qt.formatDateTime(new Date(), "HH:mm:ss UTC"); font.family: "JetBrains Mono"; font.pixelSize: 12; color: "#e6edf3" }}
        }}
    }}
}}
"##
        ),
        "minimal" | "void" => format!(
            r##"import QtQuick

Item {{
    anchors.fill: parent

    Rectangle {{
        anchors.fill: parent
        color: "{bg}"
    }}

    Column {{
        anchors.centerIn: parent
        spacing: 10
        Text {{
            anchors.horizontalCenter: parent.horizontalCenter
            text: Qt.formatDateTime(new Date(), "HH:mm")
            font.family: "JetBrains Mono"
            font.pixelSize: 64
            color: "{accent}"
        }}
        Text {{
            anchors.horizontalCenter: parent.horizontalCenter
            text: Qt.formatDateTime(new Date(), "dddd, MMM dd")
            font.family: "Inter"
            font.pixelSize: 14
            color: "#8b949e"
        }}
    }}
}}
"##
        ),
        // Default: animated deep-space starfield
        _ => format!(
            r##"import QtQuick

Item {{
    id: starRoot
    anchors.fill: parent
    property real drift: 0

    Timer {{
        interval: 40
        running: true
        repeat: true
        onTriggered: starRoot.drift = (starRoot.drift + 0.35) % 1000
    }}

    Rectangle {{
        anchors.fill: parent
        color: "{bg}"
    }}

    Canvas {{
        id: starCanvas
        anchors.fill: parent
        onPaint: {{
            var ctx = getContext("2d");
            ctx.reset();
            var count = 90;
            for (var i = 0; i < count; i++) {{
                var seed = (i + 1) * 2654435761;
                var sx = ((seed % 1000) / 1000.0) * width;
                var speed = 0.25 + ((i % 5) * 0.18);
                var sy = (((((seed >> 8) % 1000) / 1000.0) * height) + (starRoot.drift * speed)) % height;
                var radius = (i % 7 === 0) ? 2.1 : 1.1;
                ctx.fillStyle = (i % 9 === 0) ? "{accent}" : "#e6edf3";
                ctx.globalAlpha = 0.25 + ((i % 4) * 0.18);
                ctx.beginPath();
                ctx.arc(sx, sy, radius, 0, Math.PI * 2);
                ctx.fill();
            }}
        }}
        Connections {{
            target: starRoot
            function onDriftChanged() {{ starCanvas.requestPaint(); }}
        }}
    }}

    Column {{
        anchors.centerIn: parent
        spacing: 8
        Text {{
            anchors.horizontalCenter: parent.horizontalCenter
            text: Qt.formatDateTime(new Date(), "HH:mm:ss")
            font.family: "JetBrains Mono"
            font.pixelSize: 54
            font.bold: true
            color: "{accent}"
        }}
        Text {{
            anchors.horizontalCenter: parent.horizontalCenter
            text: "ISOLINEAR // DEEP SPACE STARFIELD"
            font.family: "JetBrains Mono"
            font.pixelSize: 11
            color: "#8b949e"
        }}
    }}
}}
"##
        ),
    }
}

/// Returns a built-in live schematic, dashboard, data inspector, or Barkley HMI QML panel.
///
/// Supported kinds: `"system_schematic"`, `"network_schematic"`, `"control_console"`,
/// `"streaming_console"`, and `"data_inspector"`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn render_schematic_qml(kind: &str, title: &str, accent: &str) -> String {
    let safe_title = title.replace('"', "'");
    match kind.trim().to_ascii_lowercase().as_str() {
        "data_inspector" | "file_inspector" | "csv_viewer" | "json_viewer" | "magic_open" => {
            render_data_inspector_qml(&safe_title, accent)
        }
        "control_console" | "barkley_console" | "audio_mixer" | "control_panel" => format!(
            r##"import QtQuick
import QtQuick.Layouts

Item {{
    id: consoleRoot
    anchors.fill: parent
    property var liveTelemetry: ({{}})
    property var hmiBridge: null
    property color accent: (liveTelemetry && liveTelemetry.themeAccent) ? liveTelemetry.themeAccent : "{accent}"
    property color surface: (liveTelemetry && liveTelemetry.themeSurface) ? liveTelemetry.themeSurface : "#12151f"
    property color textPrimary: (liveTelemetry && liveTelemetry.themeText) ? liveTelemetry.themeText : "#e6edf3"
    property color textMuted: (liveTelemetry && liveTelemetry.themeMuted) ? liveTelemetry.themeMuted : "#8b949e"

    ColumnLayout {{
        anchors.fill: parent
        anchors.margins: 16
        spacing: 12

        RowLayout {{
            Layout.fillWidth: true
            Text {{
                text: "{safe_title}"
                font.family: "JetBrains Mono"
                font.pixelSize: 13
                font.bold: true
                color: consoleRoot.accent
                Layout.fillWidth: true
            }}
            Text {{
                text: consoleRoot.hmiBridge ? (consoleRoot.hmiBridge.busy ? "DISPATCHING..." : consoleRoot.hmiBridge.lastStatus) : "BRIDGE STANDBY"
                font.family: "JetBrains Mono"
                font.pixelSize: 10
                font.bold: true
                color: (consoleRoot.hmiBridge && consoleRoot.hmiBridge.lastError && consoleRoot.hmiBridge.lastError.length > 0) ? "#ff7b72" : "#3fb950"
            }}
        }}

        // Audio Mixer & Mute Control Row
        Rectangle {{
            Layout.fillWidth: true
            Layout.preferredHeight: 88
            radius: 8
            color: consoleRoot.surface
            border.color: consoleRoot.accent
            border.width: 1

            ColumnLayout {{
                anchors.fill: parent
                anchors.margins: 10
                spacing: 8

                RowLayout {{
                    Layout.fillWidth: true
                    Text {{
                        text: "AUDIO CONDUIT // PIPEWIRE"
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        font.bold: true
                        color: consoleRoot.textMuted
                        Layout.fillWidth: true
                    }}
                    Text {{
                        text: (consoleRoot.liveTelemetry && consoleRoot.liveTelemetry.audioMuted)
                            ? "MUTED"
                            : (Math.round(((consoleRoot.liveTelemetry && consoleRoot.liveTelemetry.audioVol !== undefined) ? consoleRoot.liveTelemetry.audioVol : 0.75) * 100) + "%")
                        font.family: "JetBrains Mono"
                        font.pixelSize: 12
                        font.bold: true
                        color: (consoleRoot.liveTelemetry && consoleRoot.liveTelemetry.audioMuted) ? "#ff7b72" : consoleRoot.accent
                    }}
                }}

                RowLayout {{
                    Layout.fillWidth: true
                    spacing: 8
                    Repeater {{
                        model: [
                            {{ label: "25%", val: 0.25 }},
                            {{ label: "50%", val: 0.50 }},
                            {{ label: "75%", val: 0.75 }},
                            {{ label: "100%", val: 1.00 }}
                        ]
                        Rectangle {{
                            Layout.fillWidth: true
                            height: 32
                            radius: 6
                            color: volBtnMouse.containsMouse ? consoleRoot.accent : "#0a0d16"
                            border.color: consoleRoot.accent
                            border.width: 1
                            Text {{
                                anchors.centerIn: parent
                                text: modelData.label
                                font.family: "JetBrains Mono"
                                font.pixelSize: 11
                                font.bold: true
                                color: volBtnMouse.containsMouse ? "#0a0b10" : consoleRoot.textPrimary
                            }}
                            MouseArea {{
                                id: volBtnMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {{
                                    if (consoleRoot.hmiBridge) {{
                                        consoleRoot.hmiBridge.setVolume(modelData.val);
                                    }}
                                }}
                            }}
                        }}
                    }}
                    Rectangle {{
                        Layout.preferredWidth: 74
                        height: 32
                        radius: 6
                        color: (consoleRoot.liveTelemetry && consoleRoot.liveTelemetry.audioMuted) ? "#3a1418" : (muteMouse.containsMouse ? "#2c181c" : "#0a0d16")
                        border.color: "#ff7b72"
                        border.width: 1
                        Text {{
                            anchors.centerIn: parent
                            text: (consoleRoot.liveTelemetry && consoleRoot.liveTelemetry.audioMuted) ? "UNMUTE" : "MUTE"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            font.bold: true
                            color: "#ff7b72"
                        }}
                        MouseArea {{
                            id: muteMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {{
                                if (consoleRoot.hmiBridge) {{
                                    consoleRoot.hmiBridge.toggleMute();
                                }}
                            }}
                        }}
                    }}
                }}
            }}
        }}

        // Live LCARS Theme Switcher Row
        Rectangle {{
            Layout.fillWidth: true
            Layout.preferredHeight: 82
            radius: 8
            color: consoleRoot.surface
            border.color: "#222a3d"
            border.width: 1

            ColumnLayout {{
                anchors.fill: parent
                anchors.margins: 10
                spacing: 8

                Text {{
                    text: "ATMOSPHERE // LIVE VISUAL THEME"
                    font.family: "JetBrains Mono"
                    font.pixelSize: 10
                    font.bold: true
                    color: consoleRoot.textMuted
                }}

                RowLayout {{
                    Layout.fillWidth: true
                    spacing: 8
                    Repeater {{
                        model: [
                            {{ label: "CYAN", preset: "abyssal_cyan", swatch: "#00e5ff" }},
                            {{ label: "AMBER", preset: "warp_amber", swatch: "#f5a623" }},
                            {{ label: "VIOLET", preset: "nebula_violet", swatch: "#a371f7" }},
                            {{ label: "EMERALD", preset: "emerald_matrix", swatch: "#3fb950" }}
                        ]
                        Rectangle {{
                            Layout.fillWidth: true
                            height: 32
                            radius: 6
                            color: themeBtnMouse.containsMouse ? modelData.swatch : "#0a0d16"
                            border.color: modelData.swatch
                            border.width: 1.5
                            Text {{
                                anchors.centerIn: parent
                                text: modelData.label
                                font.family: "JetBrains Mono"
                                font.pixelSize: 11
                                font.bold: true
                                color: themeBtnMouse.containsMouse ? "#0a0b10" : modelData.swatch
                            }}
                            MouseArea {{
                                id: themeBtnMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {{
                                    if (consoleRoot.hmiBridge) {{
                                        consoleRoot.hmiBridge.setTheme(modelData.preset);
                                    }}
                                }}
                            }}
                        }}
                    }}
                }}
            }}
        }}

        // Media Transport & Workspace Routing Row
        RowLayout {{
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 10

            Rectangle {{
                Layout.fillWidth: true
                Layout.fillHeight: true
                radius: 8
                color: consoleRoot.surface
                border.color: "#222a3d"
                ColumnLayout {{
                    anchors.fill: parent
                    anchors.margins: 10
                    spacing: 8
                    Text {{ text: "MEDIA TRANSPORT"; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: consoleRoot.textMuted }}
                    RowLayout {{
                        Layout.fillWidth: true
                        spacing: 6
                        Repeater {{
                            model: [
                                {{ label: "⏮", action: "previous" }},
                                {{ label: "⏯ PLAY", action: "play_pause" }},
                                {{ label: "⏭", action: "next" }}
                            ]
                            Rectangle {{
                                Layout.fillWidth: true
                                height: 32
                                radius: 6
                                color: mediaBtnMouse.containsMouse ? consoleRoot.accent : "#0a0d16"
                                border.color: consoleRoot.accent
                                Text {{
                                    anchors.centerIn: parent
                                    text: modelData.label
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 11
                                    font.bold: true
                                    color: mediaBtnMouse.containsMouse ? "#0a0b10" : consoleRoot.textPrimary
                                }}
                                MouseArea {{
                                    id: mediaBtnMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: {{
                                        if (consoleRoot.hmiBridge) {{
                                            consoleRoot.hmiBridge.media(modelData.action);
                                        }}
                                    }}
                                }}
                            }}
                        }}
                    }}
                }}
            }}

            Rectangle {{
                Layout.fillWidth: true
                Layout.fillHeight: true
                radius: 8
                color: consoleRoot.surface
                border.color: "#222a3d"
                ColumnLayout {{
                    anchors.fill: parent
                    anchors.margins: 10
                    spacing: 8
                    Text {{
                        text: "WORKSPACES (ACTIVE: " + ((consoleRoot.liveTelemetry && consoleRoot.liveTelemetry.workspace) ? consoleRoot.liveTelemetry.workspace : 1) + ")"
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        font.bold: true
                        color: consoleRoot.textMuted
                    }}
                    RowLayout {{
                        Layout.fillWidth: true
                        spacing: 6
                        Repeater {{
                            model: [1, 2, 3, 4]
                            Rectangle {{
                                Layout.fillWidth: true
                                height: 32
                                radius: 6
                                property bool activeWs: (consoleRoot.liveTelemetry && consoleRoot.liveTelemetry.workspace === modelData)
                                color: activeWs ? consoleRoot.accent : (wsBtnMouse.containsMouse ? "#1b2436" : "#0a0d16")
                                border.color: consoleRoot.accent
                                Text {{
                                    anchors.centerIn: parent
                                    text: "WS " + modelData
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 10
                                    font.bold: true
                                    color: activeWs ? "#0a0b10" : consoleRoot.textPrimary
                                }}
                                MouseArea {{
                                    id: wsBtnMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: {{
                                        if (consoleRoot.hmiBridge) {{
                                            consoleRoot.hmiBridge.switchWorkspace(modelData);
                                        }}
                                    }}
                                }}
                            }}
                        }}
                    }}
                }}
            }}
        }}
    }}
}}
"##
        ),
        "streaming_console" | "broadcast_console" | "media_console" => format!(
            r##"import QtQuick
import QtQuick.Layouts

Item {{
    id: streamRoot
    anchors.fill: parent
    property var liveTelemetry: ({{}})
    property var hmiBridge: null
    property color accent: (liveTelemetry && liveTelemetry.themeAccent) ? liveTelemetry.themeAccent : "{accent}"
    property color surface: (liveTelemetry && liveTelemetry.themeSurface) ? liveTelemetry.themeSurface : "#12151f"
    property color textPrimary: (liveTelemetry && liveTelemetry.themeText) ? liveTelemetry.themeText : "#e6edf3"
    property color textMuted: (liveTelemetry && liveTelemetry.themeMuted) ? liveTelemetry.themeMuted : "#8b949e"

    ColumnLayout {{
        anchors.fill: parent
        anchors.margins: 16
        spacing: 12

        RowLayout {{
            Layout.fillWidth: true
            Text {{
                text: "{safe_title}"
                font.family: "JetBrains Mono"
                font.pixelSize: 13
                font.bold: true
                color: streamRoot.accent
                Layout.fillWidth: true
            }}
            Rectangle {{
                width: 96
                height: 22
                radius: 11
                color: "#2c1418"
                border.color: "#ff7b72"
                Text {{
                    anchors.centerIn: parent
                    text: "● STUDIO HMI"
                    font.family: "JetBrains Mono"
                    font.pixelSize: 9
                    font.bold: true
                    color: "#ff7b72"
                }}
            }}
        }}

        // Studio Audio & Display Brightness Controls
        RowLayout {{
            Layout.fillWidth: true
            spacing: 10

            Rectangle {{
                Layout.fillWidth: true
                Layout.preferredHeight: 96
                radius: 8
                color: streamRoot.surface
                border.color: streamRoot.accent
                ColumnLayout {{
                    anchors.fill: parent
                    anchors.margins: 10
                    spacing: 8
                    RowLayout {{
                        Layout.fillWidth: true
                        Text {{ text: "MASTER AUDIO"; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: streamRoot.textMuted; Layout.fillWidth: true }}
                        Text {{
                            text: (streamRoot.liveTelemetry && streamRoot.liveTelemetry.audioMuted) ? "MUTED" : (Math.round(((streamRoot.liveTelemetry && streamRoot.liveTelemetry.audioVol !== undefined) ? streamRoot.liveTelemetry.audioVol : 0.75) * 100) + "%")
                            font.family: "JetBrains Mono"; font.pixelSize: 11; font.bold: true; color: streamRoot.accent
                        }}
                    }}
                    RowLayout {{
                        Layout.fillWidth: true
                        spacing: 6
                        Repeater {{
                            model: [
                                {{ label: "35%", val: 0.35 }},
                                {{ label: "65%", val: 0.65 }},
                                {{ label: "90%", val: 0.90 }}
                            ]
                            Rectangle {{
                                Layout.fillWidth: true; height: 32; radius: 6
                                color: sVolMouse.containsMouse ? streamRoot.accent : "#0a0d16"
                                border.color: streamRoot.accent
                                Text {{ anchors.centerIn: parent; text: modelData.label; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: sVolMouse.containsMouse ? "#0a0b10" : streamRoot.textPrimary }}
                                MouseArea {{
                                    id: sVolMouse; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                                    onClicked: {{ if (streamRoot.hmiBridge) streamRoot.hmiBridge.setVolume(modelData.val); }}
                                }}
                            }}
                        }}
                        Rectangle {{
                            Layout.preferredWidth: 58; height: 32; radius: 6
                            color: "#2c1418"; border.color: "#ff7b72"
                            Text {{ anchors.centerIn: parent; text: "MUTE"; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: "#ff7b72" }}
                            MouseArea {{
                                anchors.fill: parent; cursorShape: Qt.PointingHandCursor
                                onClicked: {{ if (streamRoot.hmiBridge) streamRoot.hmiBridge.toggleMute(); }}
                            }}
                        }}
                    }}
                }}
            }}

            Rectangle {{
                Layout.fillWidth: true
                Layout.preferredHeight: 96
                radius: 8
                color: streamRoot.surface
                border.color: "#222a3d"
                ColumnLayout {{
                    anchors.fill: parent
                    anchors.margins: 10
                    spacing: 8
                    RowLayout {{
                        Layout.fillWidth: true
                        Text {{ text: "KEY LIGHT / DISPLAY"; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: streamRoot.textMuted; Layout.fillWidth: true }}
                        Text {{
                            text: (streamRoot.liveTelemetry && streamRoot.liveTelemetry.brightness >= 0) ? (Math.round(streamRoot.liveTelemetry.brightness) + "%") : "AUTO"
                            font.family: "JetBrains Mono"; font.pixelSize: 11; font.bold: true; color: "#f5a623"
                        }}
                    }}
                    RowLayout {{
                        Layout.fillWidth: true
                        spacing: 6
                        Repeater {{
                            model: [30, 60, 100]
                            Rectangle {{
                                Layout.fillWidth: true; height: 32; radius: 6
                                color: sBriMouse.containsMouse ? "#f5a623" : "#0a0d16"
                                border.color: "#f5a623"
                                Text {{ anchors.centerIn: parent; text: modelData + "%"; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: sBriMouse.containsMouse ? "#0a0b10" : "#f5a623" }}
                                MouseArea {{
                                    id: sBriMouse; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                                    onClicked: {{ if (streamRoot.hmiBridge) streamRoot.hmiBridge.setBrightness(modelData); }}
                                }}
                            }}
                        }}
                    }}
                }}
            }}
        }}

        // Studio Scene Themes
        Rectangle {{
            Layout.fillWidth: true
            Layout.preferredHeight: 82
            radius: 8
            color: streamRoot.surface
            border.color: "#222a3d"
            ColumnLayout {{
                anchors.fill: parent
                anchors.margins: 10
                spacing: 8
                Text {{ text: "SCENE LIGHTING PRESETS"; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: streamRoot.textMuted }}
                RowLayout {{
                    Layout.fillWidth: true
                    spacing: 8
                    Repeater {{
                        model: [
                            {{ label: "STUDIO CYAN", preset: "abyssal_cyan", swatch: "#00e5ff" }},
                            {{ label: "ON-AIR AMBER", preset: "warp_amber", swatch: "#f5a623" }},
                            {{ label: "NEBULA", preset: "nebula_violet", swatch: "#a371f7" }},
                            {{ label: "STEALTH", preset: "minimal_mono", swatch: "#e6edf3" }}
                        ]
                        Rectangle {{
                            Layout.fillWidth: true; height: 32; radius: 6
                            color: sceneMouse.containsMouse ? modelData.swatch : "#0a0d16"
                            border.color: modelData.swatch
                            Text {{ anchors.centerIn: parent; text: modelData.label; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: sceneMouse.containsMouse ? "#0a0b10" : modelData.swatch }}
                            MouseArea {{
                                id: sceneMouse; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                                onClicked: {{ if (streamRoot.hmiBridge) streamRoot.hmiBridge.setTheme(modelData.preset); }}
                            }}
                        }}
                    }}
                }}
            }}
        }}

        // Live Telemetry & Media Transport Strip
        Rectangle {{
            Layout.fillWidth: true
            Layout.fillHeight: true
            radius: 8
            color: streamRoot.surface
            border.color: "#222a3d"
            RowLayout {{
                anchors.fill: parent
                anchors.margins: 10
                spacing: 12
                ColumnLayout {{
                    Layout.fillWidth: true
                    spacing: 4
                    Text {{ text: "SYSTEM TELEMETRY"; font.family: "JetBrains Mono"; font.pixelSize: 10; font.bold: true; color: streamRoot.textMuted }}
                    Text {{
                        text: "CPU " + ((streamRoot.liveTelemetry && streamRoot.liveTelemetry.cpuLoad !== undefined) ? Number(streamRoot.liveTelemetry.cpuLoad).toFixed(2) : "0.00")
                            + " · RAM " + ((streamRoot.liveTelemetry && streamRoot.liveTelemetry.memTotalMb > 0) ? (Math.round(streamRoot.liveTelemetry.memUsedPct) + "%") : "--")
                            + " · " + (streamRoot.hmiBridge ? streamRoot.hmiBridge.lastStatus : "READY")
                        font.family: "JetBrains Mono"; font.pixelSize: 11; color: streamRoot.textPrimary
                    }}
                }}
                Repeater {{
                    model: [
                        {{ label: "⏯", action: "play_pause" }},
                        {{ label: "⏭", action: "next" }},
                        {{ label: "⏹", action: "stop" }}
                    ]
                    Rectangle {{
                        width: 40; height: 32; radius: 6
                        color: smMouse.containsMouse ? streamRoot.accent : "#0a0d16"
                        border.color: streamRoot.accent
                        Text {{ anchors.centerIn: parent; text: modelData.label; font.family: "JetBrains Mono"; font.pixelSize: 12; color: smMouse.containsMouse ? "#0a0b10" : streamRoot.textPrimary }}
                        MouseArea {{
                            id: smMouse; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                            onClicked: {{ if (streamRoot.hmiBridge) streamRoot.hmiBridge.media(modelData.action); }}
                        }}
                    }}
                }}
            }}
        }}
    }}
}}
"##
        ),
        "network_schematic" | "network" => format!(
            r##"import QtQuick
import QtQuick.Layouts

Item {{
    anchors.fill: parent

    ColumnLayout {{
        anchors.fill: parent
        anchors.margins: 16
        spacing: 12

        Text {{
            text: "{safe_title}"
            font.family: "JetBrains Mono"
            font.pixelSize: 14
            font.bold: true
            color: "{accent}"
        }}

        Rectangle {{
            Layout.fillWidth: true
            Layout.fillHeight: true
            radius: 8
            color: "#06070a"
            border.color: "#1c2132"

            RowLayout {{
                anchors.centerIn: parent
                spacing: 28

                Rectangle {{
                    width: 170; height: 96; radius: 8
                    color: "#12151f"; border.color: "{accent}"; border.width: 1.5
                    Column {{
                        anchors.centerIn: parent; spacing: 4
                        Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: "HOST NODE"; font.family: "JetBrains Mono"; font.pixelSize: 10; color: "#8b949e" }}
                        Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: typeof root !== "undefined" ? root.telNetIface : "lo"; font.family: "JetBrains Mono"; font.pixelSize: 15; font.bold: true; color: "#e6edf3" }}
                        Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: typeof root !== "undefined" ? root.telNetIp : "127.0.0.1"; font.family: "JetBrains Mono"; font.pixelSize: 11; color: "{accent}" }}
                    }}
                }}

                Rectangle {{ width: 56; height: 2; color: "{accent}" }}

                Rectangle {{
                    width: 170; height: 96; radius: 8
                    color: "#12151f"; border.color: "#2ea043"; border.width: 1.5
                    Column {{
                        anchors.centerIn: parent; spacing: 4
                        Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: "LINK STATE"; font.family: "JetBrains Mono"; font.pixelSize: 10; color: "#8b949e" }}
                        Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: typeof root !== "undefined" ? root.telNetState.toUpperCase() : "NOMINAL"; font.family: "JetBrains Mono"; font.pixelSize: 13; font.bold: true; color: "#2ea043" }}
                        Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: "BT LINKS: " + (typeof root !== "undefined" ? root.telBtConnected : 0); font.family: "JetBrains Mono"; font.pixelSize: 10; color: "#8b949e" }}
                    }}
                }}
            }}
        }}
    }}
}}
"##
        ),
        _ => format!(
            r##"import QtQuick
import QtQuick.Layouts

Item {{
    id: sysPanel
    anchors.fill: parent
    property var liveTelemetry: ({{}})

    ColumnLayout {{
        anchors.fill: parent
        anchors.margins: 16
        spacing: 12

        Text {{
            text: "{safe_title}"
            font.family: "JetBrains Mono"
            font.pixelSize: 14
            font.bold: true
            color: "{accent}"
        }}

        GridLayout {{
            Layout.fillWidth: true
            Layout.fillHeight: true
            columns: 2
            columnSpacing: 12
            rowSpacing: 12

            Rectangle {{
                Layout.fillWidth: true; Layout.fillHeight: true; radius: 8
                color: "#12151f"; border.color: "{accent}"; border.width: 1
                Column {{
                    anchors.centerIn: parent; spacing: 4
                    Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: "CPU & THERMALS"; font.family: "JetBrains Mono"; font.pixelSize: 10; color: "#8b949e" }}
                    Text {{
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: (sysPanel.liveTelemetry.cpuLoad !== undefined ? ("LOAD " + Number(sysPanel.liveTelemetry.cpuLoad).toFixed(2)) : "LOAD --")
                            + (sysPanel.liveTelemetry.maxTempC > 0 ? (" · " + Math.round(sysPanel.liveTelemetry.maxTempC) + "°C") : "")
                        font.family: "JetBrains Mono"; font.pixelSize: 12; font.bold: true; color: "#e6edf3"
                    }}
                }}
            }}

            Rectangle {{
                Layout.fillWidth: true; Layout.fillHeight: true; radius: 8
                color: "#12151f"; border.color: "#2ea043"; border.width: 1
                Column {{
                    anchors.centerIn: parent; spacing: 4
                    Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: "MEMORY & POWER"; font.family: "JetBrains Mono"; font.pixelSize: 10; color: "#8b949e" }}
                    Text {{
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: (sysPanel.liveTelemetry.memTotalMb > 0 ? (Math.round(sysPanel.liveTelemetry.memUsedPct) + "% RAM") : "RAM --")
                            + " · "
                            + (sysPanel.liveTelemetry.acOnline !== false ? "AC ONLINE" : (Math.round(sysPanel.liveTelemetry.battery || 0) + "% BAT"))
                        font.family: "JetBrains Mono"; font.pixelSize: 12; font.bold: true; color: "#2ea043"
                    }}
                }}
            }}

            Rectangle {{
                Layout.fillWidth: true; Layout.fillHeight: true; radius: 8
                color: "#12151f"; border.color: "#a371f7"; border.width: 1
                Column {{
                    anchors.centerIn: parent; spacing: 4
                    Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: "NETWORK CONDUIT"; font.family: "JetBrains Mono"; font.pixelSize: 10; color: "#8b949e" }}
                    Text {{
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: (sysPanel.liveTelemetry.netIface || "lo") + " · " + (sysPanel.liveTelemetry.netIp || "127.0.0.1")
                        font.family: "JetBrains Mono"; font.pixelSize: 12; font.bold: true; color: "#e6edf3"
                    }}
                }}
            }}

            Rectangle {{
                Layout.fillWidth: true; Layout.fillHeight: true; radius: 8
                color: "#12151f"; border.color: (sysPanel.liveTelemetry.alertLevel === "yellow") ? "#f5a623" : "{accent}"; border.width: 1
                Column {{
                    anchors.centerIn: parent; spacing: 4
                    Text {{ anchors.horizontalCenter: parent.horizontalCenter; text: "SHIP POSTURE"; font.family: "JetBrains Mono"; font.pixelSize: 10; color: "#8b949e" }}
                    Text {{
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: "WS " + (sysPanel.liveTelemetry.workspace || 1) + " · " + String(sysPanel.liveTelemetry.alertLevel || "nominal").toUpperCase()
                        font.family: "JetBrains Mono"; font.pixelSize: 12; font.bold: true; color: "{accent}"
                    }}
                }}
            }}
        }}
    }}
}}
"##
        ),
    }
}

#[allow(clippy::too_many_lines)]
fn render_data_inspector_qml(safe_title: &str, accent: &str) -> String {
    format!(
        r##"import QtQuick
import QtQuick.Layouts

Item {{
    id: inspectorRoot
    anchors.fill: parent
    property var liveTelemetry: ({{}})
    property var hmiBridge: null
    property var canvasData: ({{}})
    property string viewMode: ((canvasData && canvasData.columns && canvasData.columns.length > 0 && canvasData.rows && canvasData.rows.length > 0) ? "table" : "raw")
    property color accent: (liveTelemetry && liveTelemetry.themeAccent) ? liveTelemetry.themeAccent : "{accent}"
    property color bgDark: (liveTelemetry && liveTelemetry.themeBg) ? liveTelemetry.themeBg : "#0a0b10"
    property color surface: (liveTelemetry && liveTelemetry.themeSurface) ? liveTelemetry.themeSurface : "#12151f"
    property color borderCol: "#1f273a"
    property color textPrimary: (liveTelemetry && liveTelemetry.themeText) ? liveTelemetry.themeText : "#e6edf3"
    property color textMuted: (liveTelemetry && liveTelemetry.themeMuted) ? liveTelemetry.themeMuted : "#8b949e"

    ColumnLayout {{
        anchors.fill: parent
        anchors.margins: 12
        spacing: 8

        // File Identity Header Row
        RowLayout {{
            Layout.fillWidth: true
            spacing: 8

            ColumnLayout {{
                Layout.fillWidth: true
                spacing: 2
                Text {{
                    text: (inspectorRoot.canvasData && inspectorRoot.canvasData.file_name)
                        ? String(inspectorRoot.canvasData.file_name)
                        : "{safe_title}"
                    font.family: "JetBrains Mono"
                    font.pixelSize: 13
                    font.bold: true
                    color: inspectorRoot.accent
                    elide: Text.ElideRight
                    Layout.fillWidth: true
                }}
                Text {{
                    text: (inspectorRoot.canvasData && inspectorRoot.canvasData.summary)
                        ? String(inspectorRoot.canvasData.summary)
                        : ((inspectorRoot.canvasData && inspectorRoot.canvasData.resolved_path) ? String(inspectorRoot.canvasData.resolved_path) : "Structured data canvas ready")
                    font.family: "JetBrains Mono"
                    font.pixelSize: 10
                    color: inspectorRoot.textMuted
                    elide: Text.ElideRight
                    Layout.fillWidth: true
                }}
            }}

            Rectangle {{
                visible: Boolean(inspectorRoot.canvasData && inspectorRoot.canvasData.untrusted_download)
                height: 20
                implicitWidth: shieldTxt.implicitWidth + 12
                radius: 4
                color: "#112a1c"
                border.color: "#3fb950"
                Text {{
                    id: shieldTxt
                    anchors.centerIn: parent
                    text: "◈ SAFE PARSE"
                    font.family: "JetBrains Mono"
                    font.pixelSize: 9
                    font.bold: true
                    color: "#3fb950"
                }}
            }}

            Rectangle {{
                height: 20
                implicitWidth: fmtTxt.implicitWidth + 12
                radius: 4
                color: "#161d2f"
                border.color: inspectorRoot.accent
                Text {{
                    id: fmtTxt
                    anchors.centerIn: parent
                    text: String((inspectorRoot.canvasData && inspectorRoot.canvasData.format) || "DATA").toUpperCase()
                    font.family: "JetBrains Mono"
                    font.pixelSize: 9
                    font.bold: true
                    color: inspectorRoot.accent
                }}
            }}
        }}

        // Summary Metric Cards Strip
        Flow {{
            Layout.fillWidth: true
            spacing: 6
            visible: Boolean(inspectorRoot.canvasData && inspectorRoot.canvasData.stats && inspectorRoot.canvasData.stats.length > 0)

            Repeater {{
                model: (inspectorRoot.canvasData && inspectorRoot.canvasData.stats) ? inspectorRoot.canvasData.stats : []
                Rectangle {{
                    height: 36
                    width: Math.max(92, statCol.implicitWidth + 18)
                    radius: 6
                    color: inspectorRoot.surface
                    border.color: inspectorRoot.borderCol
                    Column {{
                        id: statCol
                        anchors.centerIn: parent
                        spacing: 1
                        Text {{
                            text: String(modelData.label || "METRIC")
                            font.family: "JetBrains Mono"
                            font.pixelSize: 8
                            font.bold: true
                            color: inspectorRoot.textMuted
                        }}
                        Text {{
                            text: String(modelData.value || "--")
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            font.bold: true
                            color: inspectorRoot.textPrimary
                        }}
                    }}
                }}
            }}
        }}

        // View Mode Switcher Bar
        RowLayout {{
            Layout.fillWidth: true
            spacing: 6

            Repeater {{
                model: [
                    {{ id: "table", label: "TABLE VIEW" }},
                    {{ id: "raw", label: "RAW PREVIEW" }}
                ]
                Rectangle {{
                    height: 24
                    implicitWidth: modeTxt.implicitWidth + 16
                    radius: 5
                    property bool activeMode: inspectorRoot.viewMode === modelData.id
                    color: activeMode ? inspectorRoot.accent : "#0d111c"
                    border.color: activeMode ? inspectorRoot.accent : inspectorRoot.borderCol
                    Text {{
                        id: modeTxt
                        anchors.centerIn: parent
                        text: modelData.label
                        font.family: "JetBrains Mono"
                        font.pixelSize: 9
                        font.bold: true
                        color: activeMode ? "#0a0b10" : inspectorRoot.textMuted
                    }}
                    MouseArea {{
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: inspectorRoot.viewMode = modelData.id
                    }}
                }}
            }}

            Item {{ Layout.fillWidth: true }}

            Text {{
                text: (inspectorRoot.canvasData && inspectorRoot.canvasData.mime_type) ? String(inspectorRoot.canvasData.mime_type) : ""
                font.family: "JetBrains Mono"
                font.pixelSize: 9
                color: inspectorRoot.textMuted
            }}
        }}

        // Data Table / Raw Preview Viewport
        Rectangle {{
            Layout.fillWidth: true
            Layout.fillHeight: true
            radius: 7
            color: "#070910"
            border.color: inspectorRoot.borderCol
            clip: true

            // Tabular Inspector View
            ColumnLayout {{
                anchors.fill: parent
                spacing: 0
                visible: inspectorRoot.viewMode === "table" && Boolean(inspectorRoot.canvasData && inspectorRoot.canvasData.columns && inspectorRoot.canvasData.columns.length > 0)

                Rectangle {{
                    Layout.fillWidth: true
                    height: 26
                    color: inspectorRoot.surface
                    RowLayout {{
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        spacing: 6
                        Repeater {{
                            model: (inspectorRoot.canvasData && inspectorRoot.canvasData.columns) ? inspectorRoot.canvasData.columns : []
                            Text {{
                                Layout.fillWidth: true
                                Layout.preferredWidth: 1
                                text: String(modelData).toUpperCase()
                                font.family: "JetBrains Mono"
                                font.pixelSize: 9
                                font.bold: true
                                color: inspectorRoot.accent
                                elide: Text.ElideRight
                            }}
                        }}
                    }}
                }}

                Rectangle {{ Layout.fillWidth: true; height: 1; color: inspectorRoot.borderCol }}

                ListView {{
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: (inspectorRoot.canvasData && inspectorRoot.canvasData.rows) ? inspectorRoot.canvasData.rows : []
                    delegate: Rectangle {{
                        width: ListView.view.width
                        height: 24
                        color: (index % 2 === 0) ? "transparent" : "#0e1320"
                        RowLayout {{
                            anchors.fill: parent
                            anchors.leftMargin: 8
                            anchors.rightMargin: 8
                            spacing: 6
                            Repeater {{
                                model: modelData
                                Text {{
                                    Layout.fillWidth: true
                                    Layout.preferredWidth: 1
                                    text: String(modelData)
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 10
                                    color: inspectorRoot.textPrimary
                                    elide: Text.ElideRight
                                }}
                            }}
                        }}
                    }}
                }}
            }}

            // Raw / Source Preview View
            ListView {{
                anchors.fill: parent
                anchors.margins: 8
                clip: true
                spacing: 2
                visible: inspectorRoot.viewMode === "raw" || !(inspectorRoot.canvasData && inspectorRoot.canvasData.columns && inspectorRoot.canvasData.columns.length > 0)
                model: (inspectorRoot.canvasData && inspectorRoot.canvasData.preview_lines) ? inspectorRoot.canvasData.preview_lines : ["No preview content available."]
                delegate: Text {{
                    width: ListView.view.width
                    text: String(modelData)
                    font.family: "JetBrains Mono"
                    font.pixelSize: 10
                    color: inspectorRoot.textPrimary
                    wrapMode: Text.WrapAnywhere
                }}
            }}
        }}

        // Interactive Action Footer
        RowLayout {{
            Layout.fillWidth: true
            spacing: 8

            Text {{
                Layout.fillWidth: true
                text: (inspectorRoot.canvasData && inspectorRoot.canvasData.resolved_path)
                    ? String(inspectorRoot.canvasData.resolved_path)
                    : ""
                font.family: "JetBrains Mono"
                font.pixelSize: 9
                color: inspectorRoot.textMuted
                elide: Text.ElideMiddle
            }}

            Rectangle {{
                height: 24
                implicitWidth: pinActionTxt.implicitWidth + 14
                radius: 5
                visible: Boolean(inspectorRoot.canvasData && inspectorRoot.canvasData.panel_id)
                color: pinBtnMouse.containsMouse ? inspectorRoot.accent : "#0d1322"
                border.color: inspectorRoot.accent
                Text {{
                    id: pinActionTxt
                    anchors.centerIn: parent
                    text: "📌 PIN"
                    font.family: "JetBrains Mono"
                    font.pixelSize: 9
                    font.bold: true
                    color: pinBtnMouse.containsMouse ? "#0a0b10" : inspectorRoot.accent
                }}
                MouseArea {{
                    id: pinBtnMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {{
                        if (inspectorRoot.hmiBridge && inspectorRoot.canvasData && inspectorRoot.canvasData.panel_id) {{
                            inspectorRoot.hmiBridge.callTool("canvas_pin", {{ id: String(inspectorRoot.canvasData.panel_id), pinned: true }});
                        }}
                    }}
                }}
            }}

            Rectangle {{
                height: 24
                implicitWidth: notifyTxt.implicitWidth + 14
                radius: 5
                color: notifyBtnMouse.containsMouse ? "#3fb950" : "#0e1d15"
                border.color: "#3fb950"
                Text {{
                    id: notifyTxt
                    anchors.centerIn: parent
                    text: "◈ REPORT"
                    font.family: "JetBrains Mono"
                    font.pixelSize: 9
                    font.bold: true
                    color: notifyBtnMouse.containsMouse ? "#0a0b10" : "#3fb950"
                }}
                MouseArea {{
                    id: notifyBtnMouse
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {{
                        if (inspectorRoot.hmiBridge) {{
                            var fname = (inspectorRoot.canvasData && inspectorRoot.canvasData.file_name) ? String(inspectorRoot.canvasData.file_name) : "{safe_title}";
                            var sum = (inspectorRoot.canvasData && inspectorRoot.canvasData.summary) ? String(inspectorRoot.canvasData.summary) : "Data panel active";
                            inspectorRoot.hmiBridge.notify("ISOLinear Data Inspector: " + fname, sum);
                        }}
                    }}
                }}
            }}
        }}
    }}
}}
"##
    )
}
