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

/// Returns a built-in live schematic / dashboard QML panel (`"system_schematic"` or `"network_schematic"`).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn render_schematic_qml(kind: &str, title: &str, accent: &str) -> String {
    let safe_title = title.replace('"', "'");
    match kind.trim().to_ascii_lowercase().as_str() {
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
