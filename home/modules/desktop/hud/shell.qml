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
    property string currentPrompt: ""
    property string agentState: "idle" // "idle" | "thinking" | "executing" | "done" | "error"
    property string thoughtText: ""
    property string responseText: ""
    property var toolEvents: []

    // Telemetry state
    property string telNetState: "nominal"
    property string telNetIp: "127.0.0.1"
    property string telNetIface: "lo"
    property real telBattery: 100.0
    property bool telAcOnline: true
    property real telAudioVol: 0.75
    property bool telAudioMuted: false
    property int telWorkspace: 1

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

        function submit(prompt: string): void {
            root.hudOpen = true;
            root.runPrompt(prompt);
        }

        function ping(): string {
            return "pong";
        }
    }

    // --- Periodic Telemetry Poller ------------------------------------------
    Process {
        id: telemetryProc
        command: ["isolinear-agent", "telemetry"]
        running: false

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
                    if (data.active_workspace !== null && data.active_workspace !== undefined) {
                        root.telWorkspace = data.active_workspace;
                    }
                } catch (e) {
                    // Ignore transient parse error
                }
            }
        }
    }

    Timer {
        interval: 5000
        running: root.hudOpen
        repeat: true
        onTriggered: telemetryProc.running = true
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

    function runPrompt(p: string): void {
        var trimmed = p.trim();
        if (trimmed.length === 0) return;
        if (agentProc.running) return;

        root.currentPrompt = trimmed;
        root.agentState = "thinking";
        root.thoughtText = "";
        root.responseText = "";
        root.toolEvents = [];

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

            case "token":
                root.responseText += evt.content;
                break;

            case "done":
                root.agentState = "done";
                break;

            case "error":
                root.agentState = "error";
                root.responseText += "\n[BREACH ERROR]: " + evt.message;
                break;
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
                        width: wsText.width + 16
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
                        width: ipText.width + 16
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
                        width: pwrText.width + 16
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
                        width: volText.width + 16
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

                        // Welcome & Suggestion Chips when Idle
                        ColumnLayout {
                            visible: root.currentPrompt.length === 0
                            Layout.fillWidth: true
                            spacing: 16

                            Text {
                                text: "Awaiting instruction. Query telemetry or invoke isolated simulation:"
                                font.family: "Inter"
                                font.pixelSize: 13
                                color: "#8b949e"
                            }

                            Flow {
                                Layout.fillWidth: true
                                spacing: 8

                                Repeater {
                                    model: [
                                        "Inspect network status & VPNs",
                                        "Scan Wi-Fi access points",
                                        "Check battery discharge and power",
                                        "Show failed systemd units and logs",
                                        "Query Hyprland windows & workspaces",
                                        "Simulate system update in MicroVM",
                                        "Why did my build fail?",
                                        "Show Universal Memory audit timeline",
                                        "Mute audio output sink"
                                    ]

                                    Rectangle {
                                        height: 28
                                        width: chipText.width + 20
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
                                if (inputField.text.trim().length > 0) {
                                    root.runPrompt(inputField.text);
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
