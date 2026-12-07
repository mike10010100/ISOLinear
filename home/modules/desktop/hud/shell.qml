import QtQuick
import QtQuick.Layouts
import QtQuick.Controls
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

ShellRoot {
    id: root

    // --- State Properties ---------------------------------------------------
    property bool hudOpen: false
    property bool voiceListening: false
    property string currentPrompt: ""
    property string agentState: "idle" // "idle" | "listening" | "thinking" | "executing" | "done" | "error"
    property string thoughtText: ""
    property string responseText: ""
    property var toolEvents: []
    property var actionCards: []
    property string pendingAction: ""
    property string pendingTarget: ""
    property int activeCardIndex: -1
    property string activeCardOp: ""
    property bool applyHadError: false

    // Telemetry state
    property string telNetState: "nominal"
    property string telNetIp: "127.0.0.1"
    property string telNetIface: "lo"
    property real telBattery: 100.0
    property bool telAcOnline: true
    property real telAudioVol: 0.75
    property bool telAudioMuted: false
    property real telBrightness: -1.0
    property int telBtConnected: 0
    property int telWorkspace: 1
    property string telAlertLevel: "nominal"
    property string telAlertSummary: ""
    property var telFailedUnits: []

    // --- IPC Handler --------------------------------------------------------
    IpcHandler {
        target: "hud"

        function toggle(): void {
            root.hudOpen = !root.hudOpen;
            if (root.hudOpen) {
                telemetryProc.running = true;
            }
        }

        function show(): void {
            root.hudOpen = true;
            telemetryProc.running = true;
        }

        function hide(): void {
            root.hudOpen = false;
        }

        function setListening(active: string): void {
            var isListening = (active === "true" || active === "1");
            root.voiceListening = isListening;
            if (isListening) {
                root.hudOpen = true;
                root.agentState = "listening";
                telemetryProc.running = true;
            } else if (root.agentState === "listening") {
                root.agentState = "thinking";
            }
        }

        function submit(prompt: string): void {
            root.voiceListening = false;
            root.hudOpen = true;
            root.runPrompt(prompt);
        }

        function ping(): string {
            return "pong";
        }
    }

    // --- Periodic Telemetry Poller ------------------------------------------
    property string clockTime: Qt.formatDateTime(new Date(), "HH:mm:ss UTC")

    Process {
        id: telemetryProc
        command: ["isolinear-agent", "telemetry"]
        running: true

        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    var data = JSON.parse(this.text);
                    if (data.ip_address) root.telNetIp = data.ip_address;
                    if (data.interface) root.telNetIface = data.interface;
                    if (data.network_state) root.telNetState = data.network_state;
                    if (data.battery_percentage !== null && data.battery_percentage !== undefined) {
                        root.telBattery = data.battery_percentage;
                    }
                    if (data.ac_online !== null && data.ac_online !== undefined) {
                        root.telAcOnline = data.ac_online;
                    }
                    if (data.audio_volume !== null && data.audio_volume !== undefined) {
                        root.telAudioVol = data.audio_volume;
                    }
                    if (data.audio_muted !== null && data.audio_muted !== undefined) {
                        root.telAudioMuted = data.audio_muted;
                    }
                    if (data.brightness_percentage !== null && data.brightness_percentage !== undefined) {
                        root.telBrightness = data.brightness_percentage;
                    } else {
                        root.telBrightness = -1.0;
                    }
                    if (data.bluetooth_connected !== null && data.bluetooth_connected !== undefined) {
                        root.telBtConnected = data.bluetooth_connected;
                    }
                    if (data.active_workspace !== null && data.active_workspace !== undefined) {
                        root.telWorkspace = data.active_workspace;
                    }
                    if (data.alert_level) {
                        root.telAlertLevel = data.alert_level;
                    }
                    root.telAlertSummary = data.alert_summary || "";
                    root.telFailedUnits = data.failed_units || [];
                } catch (e) {
                    // Ignore transient parse error
                }
            }
        }
    }

    Process {
        id: termProc
        command: ["kitty"]
        running: false
    }

    Process {
        id: voiceStopProc
        command: ["isolinear-agent", "voice", "--stop"]
        running: false
    }

    Process {
        id: wsProc
        property int targetWs: 1
        command: ["isolinear-agent", "dispatch", "--command", "workspace " + targetWs]
        running: false
    }

    Timer {
        interval: 5000
        running: true
        repeat: true
        onTriggered: {
            if (!telemetryProc.running) {
                telemetryProc.running = true;
            }
        }
    }

    Timer {
        interval: 1000
        running: true
        repeat: true
        onTriggered: {
            root.clockTime = Qt.formatDateTime(new Date(), "HH:mm:ss UTC");
        }
    }

    // --- Agent Execution Process --------------------------------------------
    Process {
        id: agentProc
        command: ["isolinear-agent", "run", "--prompt", root.currentPrompt]
        running: false

        stdout: SplitParser {
            onRead: message => {
                try {
                    var evt = JSON.parse(message);
                    root.handleAgentEvent(evt);
                } catch (e) {
                    // Non-JSON stdout chunk
                }
            }
        }

        onExited: (exitCode, exitStatus) => {
            if (root.agentState === "executing" || root.agentState === "thinking") {
                root.agentState = "done";
            }
            var list = root.toolEvents.slice();
            var modified = false;
            for (var i = 0; i < list.length; i++) {
                if (list[i].status === "running") {
                    list[i].status = "error";
                    list[i].result = exitCode !== 0 ? ("Process terminated unexpectedly (exit code " + exitCode + ")") : "Interrupted";
                    modified = true;
                }
            }
            if (modified) {
                root.toolEvents = list;
            }
        }
    }

    // --- Action Card Execution Process --------------------------------------
    Process {
        id: applyProc
        command: ["isolinear-agent", "apply", "--action", root.pendingAction, "--target", root.pendingTarget]
        running: false

        stdout: SplitParser {
            onRead: message => {
                try {
                    var evt = JSON.parse(message);
                    root.handleAgentEvent(evt);
                } catch (e) {
                    // Non-JSON chunk
                }
            }
        }

        onExited: (exitCode, exitStatus) => {
            var succeeded = (exitCode === 0 && !root.applyHadError);
            if (root.activeCardIndex >= 0 && root.activeCardIndex < root.actionCards.length) {
                var list = root.actionCards.slice();
                list[root.activeCardIndex].pending = false;
                if (succeeded) {
                    if (root.activeCardOp === "undo") {
                        list[root.activeCardIndex].reverted = true;
                        list[root.activeCardIndex].apply_failed = false;
                    } else if (root.activeCardOp === "apply") {
                        list[root.activeCardIndex].applied = true;
                        list[root.activeCardIndex].reverted = false;
                        list[root.activeCardIndex].apply_failed = false;
                    }
                } else {
                    list[root.activeCardIndex].apply_failed = true;
                }
                root.actionCards = list;
            }
            root.activeCardIndex = -1;
            root.activeCardOp = "";
            root.applyHadError = false;
            if (root.agentState === "executing" || root.agentState === "thinking") {
                root.agentState = succeeded ? "done" : "error";
            }
            if (!telemetryProc.running) {
                telemetryProc.running = true;
            }
        }
    }

    function executeCardAction(card: var): void {
        if (!card || !card.action || applyProc.running) return;
        var idx = -1;
        var list = root.actionCards.slice();
        for (var i = 0; i < list.length; i++) {
            if ((card.proposal_id && list[i].proposal_id === card.proposal_id) || list[i].title === card.title) {
                list[i].pending = true;
                list[i].apply_failed = false;
                idx = i;
                break;
            }
        }
        root.actionCards = list;
        root.activeCardIndex = idx;
        root.activeCardOp = "apply";
        root.applyHadError = false;
        root.pendingAction = card.action;
        root.pendingTarget = card.target || "";
        root.agentState = "executing";
        applyProc.running = true;
    }

    function undoCardAction(card: var): void {
        if (!card || applyProc.running) return;
        var idx = -1;
        var list = root.actionCards.slice();
        for (var i = 0; i < list.length; i++) {
            if ((card.proposal_id && list[i].proposal_id === card.proposal_id) || list[i].title === card.title) {
                list[i].pending = true;
                list[i].apply_failed = false;
                idx = i;
                break;
            }
        }
        root.actionCards = list;
        root.activeCardIndex = idx;
        root.activeCardOp = "undo";
        root.applyHadError = false;
        root.pendingAction = "undo";
        root.pendingTarget = card.proposal_id || "";
        root.agentState = "executing";
        applyProc.running = true;
    }

    function discardCard(card: var): void {
        if (!card) return;
        var list = root.actionCards.slice();
        for (var i = 0; i < list.length; i++) {
            if (list[i].title === card.title) {
                list[i].discarded = true;
            }
        }
        root.actionCards = list;
    }

    function runPrompt(p: string): void {
        var trimmed = p.trim();
        if (trimmed.length === 0) return;
        if (agentProc.running || applyProc.running) return;

        root.currentPrompt = trimmed;
        root.agentState = "thinking";
        root.thoughtText = "";
        root.responseText = "";
        root.toolEvents = [];
        root.actionCards = [];
        root.pendingAction = "";
        root.pendingTarget = "";

        agentProc.running = true;
    }

    function handleAgentEvent(evt: var): void {
        if (!evt || !evt.type) return;

        switch (evt.type) {
            case "thought":
                root.agentState = "thinking";
                root.thoughtText += (root.thoughtText.length > 0 ? "\n" : "") + evt.content;
                break;

            case "tool_call":
                root.agentState = "executing";
                var updated = root.toolEvents.slice();
                updated.push({
                    name: evt.name,
                    args: JSON.stringify(evt.arguments || {}),
                    status: "running",
                    result: ""
                });
                root.toolEvents = updated;
                break;

            case "tool_result":
                var list = root.toolEvents.slice();
                for (var i = list.length - 1; i >= 0; i--) {
                    if (list[i].name === evt.name && list[i].status === "running") {
                        list[i].status = evt.is_error ? "error" : "success";
                        list[i].result = typeof evt.output === "string" ? evt.output : JSON.stringify(evt.output, null, 2);
                        break;
                    }
                }
                root.toolEvents = list;
                break;

            case "card":
                var cards = root.actionCards.slice();
                cards.push({
                    proposal_id: evt.proposal_id || "",
                    category: evt.category || "system_proposal",
                    title: evt.title || "Action Proposal",
                    summary: evt.summary || "",
                    diff: evt.diff || "",
                    status: evt.status || "unverified",
                    action: evt.action || "",
                    action_label: evt.action_label || "Apply",
                    target: evt.target || "",
                    pending: false,
                    applied: false,
                    reverted: false,
                    apply_failed: false,
                    discarded: false
                });
                root.actionCards = cards;
                break;

            case "token":
                root.responseText += evt.content;
                break;

            case "done":
                root.agentState = "done";
                break;

            case "error":
                if (applyProc.running) {
                    root.applyHadError = true;
                }
                root.agentState = "error";
                root.responseText += "\n[BREACH ERROR]: " + evt.message;
                break;
        }
    }

    // --- Diegetic Desktop Backdrop Layer ------------------------------------
    PanelWindow {
        id: backdropWindow
        anchors {
            top: true
            bottom: true
            left: true
            right: true
        }
        color: "#06070a"
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.layer: WlrLayer.Background
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None

        // Subtle Isolinear architectural grid & telemetry watermark
        Canvas {
            anchors.fill: parent
            onPaint: {
                var ctx = getContext("2d");
                ctx.reset();

                // Radial ambient glow
                var grad = ctx.createRadialGradient(
                    width * 0.5, height * 0.45, 40,
                    width * 0.5, height * 0.45, Math.max(width, height) * 0.65
                );
                grad.addColorStop(0, "rgba(0, 229, 255, 0.055)");
                grad.addColorStop(0.45, "rgba(0, 180, 216, 0.02)");
                grad.addColorStop(1, "rgba(6, 7, 10, 0.0)");
                ctx.fillStyle = grad;
                ctx.fillRect(0, 0, width, height);

                // Subtle 48px coordinate grid
                ctx.strokeStyle = "rgba(28, 33, 50, 0.45)";
                ctx.lineWidth = 1;
                var step = 48;
                for (var x = step; x < width; x += step) {
                    ctx.beginPath();
                    ctx.moveTo(x, 0);
                    ctx.lineTo(x, height);
                    ctx.stroke();
                }
                for (var y = step; y < height; y += step) {
                    ctx.beginPath();
                    ctx.moveTo(0, y);
                    ctx.lineTo(width, y);
                    ctx.stroke();
                }

                // Accent crosshairs at major intersections
                ctx.strokeStyle = "rgba(0, 229, 255, 0.14)";
                var major = step * 4;
                for (var mx = major; mx < width; mx += major) {
                    for (var my = major; my < height; my += major) {
                        ctx.beginPath();
                        ctx.moveTo(mx - 5, my);
                        ctx.lineTo(mx + 5, my);
                        ctx.moveTo(mx, my - 5);
                        ctx.lineTo(mx, my + 5);
                        ctx.stroke();
                    }
                }
            }
        }

        // Center-bottom subtle interactive quick-action dock on empty desktop
        ColumnLayout {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 36
            spacing: 10

            RowLayout {
                Layout.alignment: Qt.AlignHCenter
                spacing: 12

                Rectangle {
                    height: 36
                    implicitWidth: summonRow.implicitWidth + 28
                    Layout.preferredWidth: implicitWidth
                    radius: 8
                    color: summonMouse.containsMouse ? "#162030" : "#0d111a"
                    border.color: summonMouse.containsMouse ? "#00e5ff" : "#1c2132"
                    border.width: 1

                    RowLayout {
                        id: summonRow
                        anchors.centerIn: parent
                        spacing: 8

                        Rectangle {
                            width: 7
                            height: 7
                            radius: 3.5
                            color: "#00e5ff"
                        }

                        Text {
                            text: "OPEN AMBIENT HUD"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 11
                            font.bold: true
                            color: summonMouse.containsMouse ? "#00e5ff" : "#e6edf3"
                        }

                        Text {
                            text: "[SUPER + SPACE]"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            color: "#484f58"
                        }
                    }

                    MouseArea {
                        id: summonMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            root.hudOpen = true;
                            telemetryProc.running = true;
                        }
                    }
                }

                Rectangle {
                    height: 36
                    implicitWidth: termDockRow.implicitWidth + 28
                    Layout.preferredWidth: implicitWidth
                    radius: 8
                    color: termDockMouse.containsMouse ? "#162030" : "#0d111a"
                    border.color: termDockMouse.containsMouse ? "#00b4d8" : "#1c2132"
                    border.width: 1

                    RowLayout {
                        id: termDockRow
                        anchors.centerIn: parent
                        spacing: 8

                        Text {
                            text: ">_ LAUNCH TERMINAL"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 11
                            font.bold: true
                            color: termDockMouse.containsMouse ? "#00e5ff" : "#e6edf3"
                        }

                        Text {
                            text: "[SUPER + ENTER]"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            color: "#484f58"
                        }
                    }

                    MouseArea {
                        id: termDockMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            termProc.running = false;
                            termProc.running = true;
                        }
                    }
                }
            }
        }
    }

    // --- Persistent Top Status Bar ------------------------------------------
    PanelWindow {
        id: topBarWindow
        anchors {
            top: true
            left: true
            right: true
        }
        implicitHeight: 36
        exclusiveZone: 36
        color: "transparent"

        WlrLayershell.layer: WlrLayer.Top
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None

        Rectangle {
            anchors.fill: parent
            color: "#e60a0b10"

            Rectangle {
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                anchors.right: parent.right
                height: 1
                color: "#1c2132"
            }

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 14
                anchors.rightMargin: 14
                spacing: 10

                // Left: Brand & Clickable HUD Toggle Pill
                Rectangle {
                    height: 24
                    implicitWidth: hudTriggerRow.implicitWidth + 20
                    Layout.preferredWidth: implicitWidth
                    radius: 5
                    color: root.hudOpen ? "#0e2b33" : (hudTriggerMouse.containsMouse ? "#1e2438" : "#12151f")
                    border.color: root.hudOpen || hudTriggerMouse.containsMouse ? "#00e5ff" : "#1c2132"
                    border.width: 1

                    RowLayout {
                        id: hudTriggerRow
                        anchors.centerIn: parent
                        spacing: 8

                        Rectangle {
                            width: 7
                            height: 7
                            radius: 3.5
                            color: root.agentState === "error" ? "#ff4b4b" : (root.agentState === "thinking" ? "#a371f7" : "#00e5ff")
                        }

                        Text {
                            text: "ISOLINEAR // HUD"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 11
                            font.bold: true
                            color: "#00e5ff"
                        }
                    }

                    MouseArea {
                        id: hudTriggerMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            root.hudOpen = !root.hudOpen;
                            if (root.hudOpen) {
                                telemetryProc.running = true;
                            }
                        }
                    }
                }

                // Quick Terminal Button
                Rectangle {
                    height: 24
                    implicitWidth: termBtnRow.implicitWidth + 18
                    Layout.preferredWidth: implicitWidth
                    radius: 5
                    color: termBtnMouse.containsMouse ? "#1e2438" : "#12151f"
                    border.color: termBtnMouse.containsMouse ? "#00b4d8" : "#1c2132"
                    border.width: 1

                    RowLayout {
                        id: termBtnRow
                        anchors.centerIn: parent
                        spacing: 6

                        Text {
                            text: ">_ Terminal"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            font.bold: true
                            color: termBtnMouse.containsMouse ? "#00e5ff" : "#e6edf3"
                        }
                    }

                    MouseArea {
                        id: termBtnMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            termProc.running = false;
                            termProc.running = true;
                        }
                    }
                }

                // Workspaces 1..5 Switcher
                RowLayout {
                    spacing: 4
                    Repeater {
                        model: [1, 2, 3, 4, 5]
                        Rectangle {
                            height: 22
                            width: 24
                            radius: 4
                            color: root.telWorkspace === modelData ? "#0e2b33" : (wsMouse.containsMouse ? "#1e2438" : "#12151f")
                            border.color: root.telWorkspace === modelData ? "#00e5ff" : "#1c2132"

                            Text {
                                anchors.centerIn: parent
                                text: modelData
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                font.bold: root.telWorkspace === modelData
                                color: root.telWorkspace === modelData ? "#00e5ff" : "#8b949e"
                            }

                            MouseArea {
                                id: wsMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    root.telWorkspace = modelData;
                                    wsProc.targetWs = modelData;
                                    wsProc.running = false;
                                    wsProc.running = true;
                                }
                            }
                        }
                    }
                }

                Item { Layout.fillWidth: true }

                // Center: Agent & Yellow Alert Status Pill
                Rectangle {
                    height: 24
                    implicitWidth: alertPillRow.implicitWidth + 20
                    Layout.preferredWidth: implicitWidth
                    radius: 5
                    color: root.telAlertLevel === "yellow"
                        ? (alertPillMouse.containsMouse ? "#3b280c" : "#2a1d0a")
                        : (alertPillMouse.containsMouse ? "#161b29" : "transparent")
                    border.color: root.telAlertLevel === "yellow" ? "#f5a623" : "transparent"
                    border.width: root.telAlertLevel === "yellow" ? 1 : 0

                    RowLayout {
                        id: alertPillRow
                        anchors.centerIn: parent
                        spacing: 8

                        Rectangle {
                            visible: root.telAlertLevel === "yellow"
                            width: 8
                            height: 8
                            radius: 4
                            color: "#f5a623"

                            SequentialAnimation on opacity {
                                running: root.telAlertLevel === "yellow"
                                loops: Animation.Infinite
                                NumberAnimation { from: 1.0; to: 0.25; duration: 550 }
                                NumberAnimation { from: 0.25; to: 1.0; duration: 550 }
                            }
                        }

                        Text {
                            text: root.telAlertLevel === "yellow"
                                ? ("⚠ " + (root.telAlertSummary.length > 0 ? root.telAlertSummary : "YELLOW ALERT // SERVICE ANOMALY"))
                                : (root.agentState === "idle" ? "SENSOR ARRAY // NOMINAL" : ("AGENT // " + root.agentState.toUpperCase()))
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            font.bold: root.telAlertLevel === "yellow"
                            color: root.telAlertLevel === "yellow"
                                ? "#f5a623"
                                : (root.agentState === "error" ? "#ff4b4b" : (root.agentState === "thinking" ? "#a371f7" : "#8b949e"))
                        }
                    }

                    MouseArea {
                        id: alertPillMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            root.hudOpen = true;
                            root.runPrompt("Computer, status report");
                        }
                    }
                }

                Item { Layout.fillWidth: true }

                // Right: Live Telemetry Pills
                Rectangle {
                    height: 22
                    implicitWidth: topIpText.implicitWidth + 16
                    Layout.preferredWidth: implicitWidth
                    radius: 4
                    color: "#12151f"
                    border.color: "#1c2132"
                    Text {
                        id: topIpText
                        anchors.centerIn: parent
                        text: root.telNetIface + ": " + root.telNetIp
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        color: "#00b4d8"
                    }
                }

                Rectangle {
                    height: 22
                    implicitWidth: topPwrText.implicitWidth + 16
                    Layout.preferredWidth: implicitWidth
                    radius: 4
                    color: "#12151f"
                    border.color: "#1c2132"
                    Text {
                        id: topPwrText
                        anchors.centerIn: parent
                        text: root.telAcOnline ? "AC Line" : (Math.round(root.telBattery) + "%")
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        color: root.telAcOnline ? "#2ea043" : "#f5a623"
                    }
                }

                Rectangle {
                    visible: root.telBrightness >= 0
                    height: 22
                    implicitWidth: topBriText.implicitWidth + 16
                    Layout.preferredWidth: implicitWidth
                    radius: 4
                    color: "#12151f"
                    border.color: "#1c2132"
                    Text {
                        id: topBriText
                        anchors.centerIn: parent
                        text: "Bri: " + Math.round(root.telBrightness) + "%"
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        color: "#8b949e"
                    }
                }

                Rectangle {
                    visible: root.telBtConnected > 0
                    height: 22
                    implicitWidth: topBtText.implicitWidth + 16
                    Layout.preferredWidth: implicitWidth
                    radius: 4
                    color: "#12151f"
                    border.color: "#1c2132"
                    Text {
                        id: topBtText
                        anchors.centerIn: parent
                        text: "BT: " + root.telBtConnected
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        color: "#00e5ff"
                    }
                }

                Rectangle {
                    height: 22
                    implicitWidth: topVolText.implicitWidth + 16
                    Layout.preferredWidth: implicitWidth
                    radius: 4
                    color: "#12151f"
                    border.color: "#1c2132"
                    Text {
                        id: topVolText
                        anchors.centerIn: parent
                        text: root.telAudioMuted ? "MUTED" : ("Vol: " + Math.round(root.telAudioVol * 100) + "%")
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        color: root.telAudioMuted ? "#ff4b4b" : "#8b949e"
                    }
                }

                Rectangle {
                    height: 22
                    implicitWidth: clockText.implicitWidth + 16
                    Layout.preferredWidth: implicitWidth
                    radius: 4
                    color: "#12151f"
                    border.color: "#1c2132"
                    Text {
                        id: clockText
                        anchors.centerIn: parent
                        text: root.clockTime
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        color: "#e6edf3"
                    }
                }
            }
        }
    }

    // --- Overlay Layer Window -----------------------------------------------
    PanelWindow {
        id: overlayWindow
        anchors {
            top: true
            bottom: true
            left: true
            right: true
        }
        color: "transparent"
        visible: root.hudOpen

        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: root.hudOpen ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

        // Background Dimmer
        Rectangle {
            anchors.fill: parent
            color: "#cc06070a"

            MouseArea {
                anchors.fill: parent
                onClicked: root.hudOpen = false
            }
        }

        // --- Main Modal Card ------------------------------------------------
        Rectangle {
            id: modalCard
            width: Math.min(880, parent.width - 48)
            height: Math.min(640, parent.height - 48)
            anchors.centerIn: parent
            color: "#0a0b10"
            border.color: root.agentState === "error" ? "#ff4b4b" : (root.agentState === "thinking" ? "#a371f7" : "#00e5ff")
            border.width: 2
            radius: 10
            clip: true

            // Stop click propagation to backdrop
            MouseArea {
                anchors.fill: parent
                onClicked: (mouse) => mouse.accepted = true
            }

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 16
                spacing: 12

                // --- 1. Header Bar ------------------------------------------
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 12

                    // Sci-Fi Status Badge
                    Rectangle {
                        width: 8
                        height: 8
                        radius: 4
                        color: root.agentState === "error" ? "#ff4b4b" : (root.agentState === "thinking" ? "#a371f7" : "#00e5ff")
                    }

                    Text {
                        text: "ISOLINEAR CORE // AMBIENT HUD"
                        font.family: "JetBrains Mono"
                        font.pixelSize: 12
                        font.bold: true
                        color: "#00e5ff"
                        Layout.alignment: Qt.AlignVCenter
                    }

                    Item { Layout.fillWidth: true }

                    // Telemetry Pill: Workspace
                    Rectangle {
                        height: 22
                        implicitWidth: wsText.implicitWidth + 16
                        Layout.preferredWidth: implicitWidth
                        radius: 4
                        color: "#12151f"
                        border.color: "#1c2132"
                        Text {
                            id: wsText
                            anchors.centerIn: parent
                            text: "WS " + root.telWorkspace
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            color: "#8b949e"
                        }
                    }

                    // Telemetry Pill: Network IP
                    Rectangle {
                        height: 22
                        implicitWidth: ipText.implicitWidth + 16
                        Layout.preferredWidth: implicitWidth
                        radius: 4
                        color: "#12151f"
                        border.color: "#1c2132"
                        Text {
                            id: ipText
                            anchors.centerIn: parent
                            text: root.telNetIface + ": " + root.telNetIp
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            color: "#00b4d8"
                        }
                    }

                    // Telemetry Pill: Power
                    Rectangle {
                        height: 22
                        implicitWidth: pwrText.implicitWidth + 16
                        Layout.preferredWidth: implicitWidth
                        radius: 4
                        color: "#12151f"
                        border.color: "#1c2132"
                        Text {
                            id: pwrText
                            anchors.centerIn: parent
                            text: root.telAcOnline ? "AC Line" : (Math.round(root.telBattery) + "%")
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            color: root.telAcOnline ? "#2ea043" : "#f5a623"
                        }
                    }

                    // Telemetry Pill: Audio
                    Rectangle {
                        height: 22
                        implicitWidth: volText.implicitWidth + 16
                        Layout.preferredWidth: implicitWidth
                        radius: 4
                        color: "#12151f"
                        border.color: "#1c2132"
                        Text {
                            id: volText
                            anchors.centerIn: parent
                            text: root.telAudioMuted ? "MUTED" : ("Vol: " + Math.round(root.telAudioVol * 100) + "%")
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            color: root.telAudioMuted ? "#ff4b4b" : "#8b949e"
                        }
                    }

                    // Close Button
                    Rectangle {
                        width: 24
                        height: 22
                        radius: 4
                        color: "#1c2132"
                        Text {
                            anchors.centerIn: parent
                            text: "✕"
                            font.pixelSize: 11
                            color: "#e6edf3"
                        }
                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.hudOpen = false
                        }
                    }
                }

                // Separator
                Rectangle {
                    Layout.fillWidth: true
                    height: 1
                    color: "#1c2132"
                }

                // --- 2. Body Viewport ---------------------------------------
                ScrollView {
                    id: bodyScroll
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true

                    ColumnLayout {
                        width: bodyScroll.width - 12
                        spacing: 12

                        // Live Toggle Push-to-Talk Voice Listening Banner
                        Rectangle {
                            visible: root.voiceListening
                            Layout.fillWidth: true
                            implicitHeight: 54
                            radius: 6
                            color: "#0d1f2d"
                            border.color: "#00e5ff"
                            border.width: 2

                            RowLayout {
                                anchors.fill: parent
                                anchors.margins: 12
                                spacing: 12

                                Rectangle {
                                    width: 10
                                    height: 10
                                    radius: 5
                                    color: "#00e5ff"
                                }

                                Text {
                                    Layout.fillWidth: true
                                    text: "COMPUTER LISTENING — SPEAK INSTRUCTION (PRESS SUPER+C OR ENTER TO TRANSMIT)"
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 11
                                    font.bold: true
                                    color: "#00e5ff"
                                    elide: Text.ElideRight
                                }

                                Rectangle {
                                    height: 28
                                    implicitWidth: transmitLabel.implicitWidth + 20
                                    radius: 4
                                    color: "#00e5ff"

                                    Text {
                                        id: transmitLabel
                                        anchors.centerIn: parent
                                        text: "Transmit Now"
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 11
                                        font.bold: true
                                        color: "#0a0b10"
                                    }

                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            voiceStopProc.running = true;
                                            root.voiceListening = false;
                                        }
                                    }
                                }
                            }
                        }

                        // Welcome & Suggestion Chips when Idle
                        ColumnLayout {
                            visible: root.currentPrompt.length === 0
                            Layout.fillWidth: true
                            spacing: 16

                            Text {
                                text: "Awaiting instruction. Control OS dials, inspect telemetry, or synthesize environments:"
                                font.family: "Inter"
                                font.pixelSize: 13
                                color: "#8b949e"
                            }

                            Flow {
                                Layout.fillWidth: true
                                spacing: 8

                                Repeater {
                                    model: [
                                        "Computer, status report",
                                        "Turn down screen brightness",
                                        "Check system health & thermals",
                                        "Inspect Bluetooth devices",
                                        "Inspect network status & VPNs",
                                        "Scan Wi-Fi access points",
                                        "Check battery discharge and power",
                                        "Show failed systemd units and logs",
                                        "Query Hyprland windows & workspaces",
                                        "Spin up a holodeck with python3 and jq",
                                        "Show Universal Memory audit timeline",
                                        "Mute audio output sink"
                                    ]

                                    Rectangle {
                                        height: 28
                                        width: chipText.implicitWidth + 20
                                        radius: 14
                                        color: chipMouse.containsMouse ? "#1e2438" : "#12151f"
                                        border.color: chipMouse.containsMouse ? "#00e5ff" : "#1c2132"

                                        Text {
                                            id: chipText
                                            anchors.centerIn: parent
                                            text: modelData
                                            font.family: "JetBrains Mono"
                                            font.pixelSize: 11
                                            color: chipMouse.containsMouse ? "#00e5ff" : "#e6edf3"
                                        }

                                        MouseArea {
                                            id: chipMouse
                                            anchors.fill: parent
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: {
                                                inputField.text = modelData;
                                                root.runPrompt(modelData);
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // Display Current Prompt (if set)
                        RowLayout {
                            visible: root.currentPrompt.length > 0
                            Layout.fillWidth: true
                            spacing: 8

                            Text {
                                text: "PROMPT:"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 11
                                font.bold: true
                                color: "#00e5ff"
                            }
                            Text {
                                text: root.currentPrompt
                                font.family: "JetBrains Mono"
                                font.pixelSize: 12
                                color: "#e6edf3"
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                            }
                        }

                        // Subspace Violet Thought Box
                        Rectangle {
                            visible: root.thoughtText.length > 0
                            Layout.fillWidth: true
                            implicitHeight: thoughtCol.implicitHeight + 16
                            radius: 6
                            color: "#161324"
                            border.color: "#a371f7"
                            border.width: 1

                            ColumnLayout {
                                id: thoughtCol
                                anchors.fill: parent
                                anchors.margins: 8
                                spacing: 4

                                RowLayout {
                                    spacing: 6
                                    Text {
                                        text: "◈ SUBSPACE THOUGHT ENGINE"
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 10
                                        font.bold: true
                                        color: "#a371f7"
                                    }
                                }

                                Text {
                                    text: root.thoughtText
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 11
                                    color: "#d4bbfc"
                                    Layout.fillWidth: true
                                    wrapMode: Text.Wrap
                                }
                            }
                        }

                        // Tool Invocations
                        Repeater {
                            model: root.toolEvents

                            Rectangle {
                                Layout.fillWidth: true
                                implicitHeight: toolCol.implicitHeight + 16
                                radius: 6
                                color: "#12151f"
                                border.color: modelData.status === "running" ? "#00e5ff" : (modelData.status === "error" ? "#ff4b4b" : "#2ea043")
                                border.width: 1

                                ColumnLayout {
                                    id: toolCol
                                    anchors.fill: parent
                                    anchors.margins: 8
                                    spacing: 4

                                    RowLayout {
                                        spacing: 8
                                        Rectangle {
                                            width: 6; height: 6; radius: 3
                                            color: modelData.status === "running" ? "#00e5ff" : (modelData.status === "error" ? "#ff4b4b" : "#2ea043")
                                        }
                                        Text {
                                            text: "TOOL: " + modelData.name
                                            font.family: "JetBrains Mono"
                                            font.pixelSize: 11
                                            font.bold: true
                                            color: "#e6edf3"
                                        }
                                        Item { Layout.fillWidth: true }
                                        Text {
                                            text: modelData.status.toUpperCase()
                                            font.family: "JetBrains Mono"
                                            font.pixelSize: 10
                                            color: modelData.status === "running" ? "#00e5ff" : (modelData.status === "error" ? "#ff4b4b" : "#2ea043")
                                        }
                                    }

                                    Text {
                                        visible: modelData.args && modelData.args !== "{}"
                                        text: "Args: " + modelData.args
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 10
                                        color: "#8b949e"
                                        Layout.fillWidth: true
                                        wrapMode: Text.Wrap
                                    }
                                }
                            }
                        }

                        // Interactive Action & Diff Cards
                        Repeater {
                            model: root.actionCards

                            Rectangle {
                                id: cardItem
                                visible: !modelData.discarded
                                Layout.fillWidth: true
                                implicitHeight: cardCol.implicitHeight + 20
                                radius: 8
                                color: "#0d0f18"
                                border.color: modelData.applied
                                    ? "#2ea043"
                                    : (modelData.category === "yellow_alert"
                                        ? "#f5a623"
                                        : (modelData.status === "passed" || modelData.status === "verified" ? "#00e5ff" : "#ff4b4b"))
                                border.width: 1.5

                                ColumnLayout {
                                    id: cardCol
                                    anchors.fill: parent
                                    anchors.margins: 12
                                    spacing: 8

                                    // Card Header
                                    RowLayout {
                                        Layout.fillWidth: true
                                        spacing: 8

                                        Rectangle {
                                            width: 8
                                            height: 8
                                            radius: 4
                                            color: modelData.applied
                                                ? "#2ea043"
                                                : (modelData.category === "yellow_alert"
                                                    ? "#f5a623"
                                                    : (modelData.status === "passed" || modelData.status === "verified" ? "#00e5ff" : "#ff4b4b"))
                                        }

                                        Text {
                                            text: modelData.category === "yellow_alert"
                                                ? "⚠ YELLOW ALERT // AUTONOMOUS DIAGNOSTIC"
                                                : (modelData.category === "diff_inspector" ? "◆ EPHEMERAL WORKTREE // PATCH DIFF" : "◆ PROPOSED SYSTEM MODIFICATION")
                                            font.family: "JetBrains Mono"
                                            font.pixelSize: 10
                                            font.bold: true
                                            color: modelData.category === "yellow_alert"
                                                ? "#f5a623"
                                                : (modelData.category === "diff_inspector" ? "#a371f7" : "#00e5ff")
                                        }

                                        Item { Layout.fillWidth: true }

                                        // Target Pill
                                        Rectangle {
                                            visible: modelData.target && modelData.target.length > 0
                                            height: 20
                                            width: targetText.implicitWidth + 12
                                            radius: 4
                                            color: "#161924"
                                            border.color: "#1f2434"

                                            Text {
                                                id: targetText
                                                anchors.centerIn: parent
                                                text: modelData.target
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 9
                                                color: "#8b949e"
                                            }
                                        }

                                        // Status Pill
                                        Rectangle {
                                            height: 20
                                            width: statusText.implicitWidth + 12
                                            radius: 4
                                            color: modelData.apply_failed ? "#2a1215" : (modelData.pending ? "#1d1a2e" : (modelData.reverted || modelData.status === "offline_draft" ? "#2b200e" : (modelData.applied ? "#122a1b" : (modelData.status === "passed" || modelData.status === "verified" ? "#0e2b33" : "#2a1215"))))
                                            border.color: modelData.apply_failed ? "#ff4b4b" : (modelData.pending ? "#a371f7" : (modelData.reverted || modelData.status === "offline_draft" ? "#f5a623" : (modelData.applied ? "#2ea043" : (modelData.status === "passed" || modelData.status === "verified" ? "#00e5ff" : "#ff4b4b"))))

                                            Text {
                                                id: statusText
                                                anchors.centerIn: parent
                                                text: modelData.apply_failed ? "✗ FAILED" : (modelData.pending ? "… EXECUTING" : (modelData.reverted ? "↺ REVERTED" : (modelData.applied ? "✓ APPLIED" : modelData.status.toUpperCase())))
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 9
                                                font.bold: true
                                                color: modelData.apply_failed ? "#ff4b4b" : (modelData.pending ? "#a371f7" : (modelData.reverted || modelData.status === "offline_draft" ? "#f5a623" : (modelData.applied ? "#2ea043" : (modelData.status === "passed" || modelData.status === "verified" ? "#00e5ff" : "#ff4b4b"))))
                                            }
                                        }
                                    }

                                    // Title
                                    Text {
                                        text: modelData.title
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 13
                                        font.bold: true
                                        color: "#e6edf3"
                                    }

                                    // Summary
                                    Text {
                                        text: modelData.summary
                                        font.family: "Inter"
                                        font.pixelSize: 12
                                        color: "#8b949e"
                                        Layout.fillWidth: true
                                        wrapMode: Text.Wrap
                                    }

                                    // Diff / Code Inspector Viewport
                                    Rectangle {
                                        visible: modelData.diff && modelData.diff.length > 0
                                        Layout.fillWidth: true
                                        implicitHeight: diffBoxCol.implicitHeight + 16
                                        radius: 6
                                        color: "#06070a"
                                        border.color: "#1c2132"
                                        clip: true

                                        ColumnLayout {
                                            id: diffBoxCol
                                            anchors.fill: parent
                                            anchors.margins: 8
                                            spacing: 2

                                            Text {
                                                text: "DIFF VIEWPORT // UNIFIED"
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 9
                                                font.bold: true
                                                color: "#484f58"
                                            }

                                            Repeater {
                                                model: modelData.diff ? modelData.diff.split("\n") : []

                                                Rectangle {
                                                    Layout.fillWidth: true
                                                    implicitHeight: diffLine.implicitHeight + 2
                                                    color: modelData.indexOf("+") === 0 && modelData.indexOf("+++") !== 0 ? "#0d2616" :
                                                           (modelData.indexOf("-") === 0 && modelData.indexOf("---") !== 0 ? "#281014" : "transparent")

                                                    Text {
                                                        id: diffLine
                                                        anchors.left: parent.left
                                                        anchors.right: parent.right
                                                        anchors.leftMargin: 4
                                                        text: modelData
                                                        font.family: "JetBrains Mono"
                                                        font.pixelSize: 11
                                                        color: modelData.indexOf("+") === 0 && modelData.indexOf("+++") !== 0 ? "#3fb950" :
                                                               (modelData.indexOf("-") === 0 && modelData.indexOf("---") !== 0 ? "#ff7b72" :
                                                               (modelData.indexOf("@@") === 0 ? "#a371f7" :
                                                               (modelData.indexOf("---") === 0 || modelData.indexOf("+++") === 0 ? "#79c0ff" : "#8b949e")))
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    // Action Buttons Row (Interactive Confirmation)
                                    RowLayout {
                                        visible: !modelData.applied && modelData.action && modelData.action.length > 0
                                        Layout.fillWidth: true
                                        spacing: 10

                                        Rectangle {
                                            height: 32
                                            width: applyBtnText.implicitWidth + 24
                                            radius: 6
                                            color: applyBtnMouse.containsMouse ? "#38efff" : "#00e5ff"

                                            Text {
                                                id: applyBtnText
                                                anchors.centerIn: parent
                                                text: modelData.action_label || "Apply"
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 11
                                                font.bold: true
                                                color: "#0a0b10"
                                            }

                                            MouseArea {
                                                id: applyBtnMouse
                                                anchors.fill: parent
                                                hoverEnabled: true
                                                cursorShape: Qt.PointingHandCursor
                                                onClicked: {
                                                    root.executeCardAction(modelData);
                                                }
                                            }
                                        }

                                        Rectangle {
                                            height: 32
                                            width: discardBtnText.implicitWidth + 24
                                            radius: 6
                                            color: discardBtnMouse.containsMouse ? "#26151a" : "#161922"
                                            border.color: discardBtnMouse.containsMouse ? "#ff4b4b" : "#1c2132"

                                            Text {
                                                id: discardBtnText
                                                anchors.centerIn: parent
                                                text: "Discard"
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 11
                                                color: discardBtnMouse.containsMouse ? "#ff7b72" : "#8b949e"
                                            }

                                            MouseArea {
                                                id: discardBtnMouse
                                                anchors.fill: parent
                                                hoverEnabled: true
                                                cursorShape: Qt.PointingHandCursor
                                                onClicked: {
                                                    root.discardCard(modelData);
                                                }
                                            }
                                        }
                                    }

                                    // Applied / Reverted Confirmation Banner + Time-Travel Undo Button
                                    Rectangle {
                                        visible: modelData.applied
                                        Layout.fillWidth: true
                                        height: 34
                                        radius: 4
                                        color: modelData.reverted ? "#2b200e" : "#122a1b"
                                        border.color: modelData.reverted ? "#f5a623" : "#2ea043"

                                        RowLayout {
                                            anchors.fill: parent
                                            anchors.leftMargin: 12
                                            anchors.rightMargin: 8
                                            spacing: 8

                                            Text {
                                                text: modelData.reverted
                                                    ? "↺ Time-Travel Rollback executed: modification reverted cleanly."
                                                    : "✓ Action executed: modification applied live with host inviolability intact."
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 11
                                                color: modelData.reverted ? "#f5a623" : "#3fb950"
                                                Layout.fillWidth: true
                                                elide: Text.ElideRight
                                            }

                                            Rectangle {
                                                visible: !modelData.reverted
                                                height: 22
                                                width: undoBtnText.implicitWidth + 16
                                                radius: 4
                                                color: undoBtnMouse.containsMouse ? "#3b2a10" : "#1f180b"
                                                border.color: "#f5a623"

                                                Text {
                                                    id: undoBtnText
                                                    anchors.centerIn: parent
                                                    text: "↺ UNDO"
                                                    font.family: "JetBrains Mono"
                                                    font.pixelSize: 9
                                                    font.bold: true
                                                    color: "#f5a623"
                                                }

                                                MouseArea {
                                                    id: undoBtnMouse
                                                    anchors.fill: parent
                                                    hoverEnabled: true
                                                    cursorShape: Qt.PointingHandCursor
                                                    onClicked: {
                                                        root.undoCardAction(modelData);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        // Agent Response Output
                        Rectangle {
                            visible: root.responseText.length > 0
                            Layout.fillWidth: true
                            implicitHeight: respText.implicitHeight + 16
                            radius: 6
                            color: "#12151f"
                            border.color: "#1c2132"

                            Text {
                                id: respText
                                anchors.fill: parent
                                anchors.margins: 8
                                text: root.responseText
                                textFormat: Text.MarkdownText
                                font.family: "Inter"
                                font.pixelSize: 12
                                color: "#e6edf3"
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }

                // Separator
                Rectangle {
                    Layout.fillWidth: true
                    height: 1
                    color: "#1c2132"
                }

                // --- 3. Prompt Input Bar ------------------------------------
                Rectangle {
                    Layout.fillWidth: true
                    height: 44
                    radius: 8
                    color: "#12151f"
                    border.color: inputField.activeFocus ? "#00e5ff" : "#1c2132"
                    border.width: inputField.activeFocus ? 2 : 1

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        anchors.rightMargin: 8
                        spacing: 8

                        Text {
                            text: "❯"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 14
                            font.bold: true
                            color: "#00e5ff"
                        }

                        TextInput {
                            id: inputField
                            Layout.fillWidth: true
                            font.family: "JetBrains Mono"
                            font.pixelSize: 13
                            color: "#e6edf3"
                            clip: true

                            Text {
                                text: "Ask Computer or enter an instruction... (e.g. 'network status', 'simulate vm')"
                                font.family: "Inter"
                                font.pixelSize: 12
                                color: "#484f58"
                                visible: !inputField.text && !inputField.activeFocus
                                anchors.verticalCenter: parent.verticalCenter
                            }

                            Keys.onReturnPressed: {
                                if (root.voiceListening && inputField.text.trim().length === 0) {
                                    voiceStopProc.running = true;
                                    root.voiceListening = false;
                                } else if (inputField.text.trim().length > 0) {
                                    root.runPrompt(inputField.text);
                                } else {
                                    for (var i = 0; i < root.actionCards.length; i++) {
                                        if (!root.actionCards[i].applied && !root.actionCards[i].discarded && root.actionCards[i].action) {
                                            root.executeCardAction(root.actionCards[i]);
                                            break;
                                        }
                                    }
                                }
                            }

                            Keys.onEscapePressed: {
                                root.hudOpen = false;
                            }
                        }

                        // Submit Button
                        Rectangle {
                            width: 32
                            height: 28
                            radius: 6
                            color: submitMouse.containsMouse ? "#00e5ff" : "#1c2132"

                            Text {
                                anchors.centerIn: parent
                                text: "↵"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 14
                                color: submitMouse.containsMouse ? "#0a0b10" : "#e6edf3"
                            }

                            MouseArea {
                                id: submitMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    if (inputField.text.trim().length > 0) {
                                        root.runPrompt(inputField.text);
                                    } else {
                                        for (var i = 0; i < root.actionCards.length; i++) {
                                            if (!root.actionCards[i].applied && !root.actionCards[i].discarded && root.actionCards[i].action) {
                                                root.executeCardAction(root.actionCards[i]);
                                                break;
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
}
