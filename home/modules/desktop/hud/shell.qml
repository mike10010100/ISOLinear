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
    property bool voiceReplyEnabled: false
    property bool voiceSpeaking: false
    property bool handsFreeListening: false
    property string pendingSpeechText: ""
    property string currentPrompt: ""
    property string agentState: "idle" // "idle" | "listening" | "thinking" | "executing" | "done" | "error"
    property string thoughtText: ""
    property string responseText: ""
    property var toolEvents: []
    property var actionCards: []
    property var conversationTurns: []
    property string pendingAction: ""
    property string pendingTarget: ""
    property int activeCardIndex: -1
    property string activeCardOp: ""
    property bool applyHadError: false

    // Live Neural Engine (LLM) onboarding & model-switcher state (v1.8.0)
    property bool llmOnline: false
    property bool llmCheckedOnce: false
    property string llmProvider: "ollama"
    property string llmEndpoint: "http://127.0.0.1:11434"
    property string llmModel: "qwen2.5-coder:latest"
    property bool llmApiKeyConfigured: false
    property bool llmDrawerOpen: false
    property bool llmProbing: false
    property var llmAvailableModels: []
    property string llmStatusMessage: ""
    property string llmDraftProvider: "ollama"
    property string llmDraftEndpoint: "http://127.0.0.1:11434"
    property string llmDraftModel: "qwen2.5-coder:latest"
    property string llmDraftApiKey: ""
    property bool llmDraftDirty: false

    // Live Community & Local Isolinear Chip Gallery State (v1.10.0)
    property bool chipDrawerOpen: false
    property bool chipGalleryLoading: false
    property bool chipActionBusy: false
    property string chipGalleryQuery: ""
    property string chipGalleryStatus: ""
    property var chipGalleryItems: []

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
    property real telCpuLoad: 0.0
    property real telMemUsedPct: 0.0
    property int telMemUsedMb: 0
    property int telMemTotalMb: 0
    property real telMaxTempC: -1.0
    property int telUptimeSecs: 0
    property string telAlertLevel: "nominal"
    property string telAlertSummary: ""
    property var telFailedUnits: []
    property int telActiveOrders: 0
    property int telTriggeredOrders: 0

    // Reactive live telemetry snapshot injected into loaded Dynamic QML Canvas panels & screensavers
    property var liveTelemetry: ({
        netState: "nominal",
        netIp: "127.0.0.1",
        netIface: "lo",
        battery: 100.0,
        acOnline: true,
        audioVol: 0.75,
        audioMuted: false,
        brightness: -1.0,
        btConnected: 0,
        workspace: 1,
        cpuLoad: 0.0,
        memUsedPct: 0.0,
        memUsedMb: 0,
        memTotalMb: 0,
        maxTempC: -1.0,
        uptimeSecs: 0,
        alertLevel: "nominal",
        alertSummary: "",
        failedUnits: [],
        activeOrders: 0,
        triggeredOrders: 0,
        clockTime: "",
        themeAccent: "#00e5ff",
        themeBg: "#0a0b10",
        themeSurface: "#12151f",
        themeText: "#e6edf3",
        themeMuted: "#8b949e"
    })

    function rebuildLiveTelemetry(): void {
        root.liveTelemetry = {
            netState: root.telNetState,
            netIp: root.telNetIp,
            netIface: root.telNetIface,
            battery: root.telBattery,
            acOnline: root.telAcOnline,
            audioVol: root.telAudioVol,
            audioMuted: root.telAudioMuted,
            brightness: root.telBrightness,
            btConnected: root.telBtConnected,
            workspace: root.telWorkspace,
            cpuLoad: root.telCpuLoad,
            memUsedPct: root.telMemUsedPct,
            memUsedMb: root.telMemUsedMb,
            memTotalMb: root.telMemTotalMb,
            maxTempC: root.telMaxTempC,
            uptimeSecs: root.telUptimeSecs,
            alertLevel: root.telAlertLevel,
            alertSummary: root.telAlertSummary,
            failedUnits: root.telFailedUnits,
            activeOrders: root.telActiveOrders,
            triggeredOrders: root.telTriggeredOrders,
            clockTime: root.clockTime,
            themeAccent: root.themeAccent.toString(),
            themeBg: root.themeBg.toString(),
            themeSurface: root.themeSurface.toString(),
            themeText: root.themeText.toString(),
            themeMuted: root.themeMuted.toString()
        };
        root.syncCanvasTelemetry();
    }

    function applyCanvasSlotProps(loaderObj: var, slotIdx: int): void {
        if (!loaderObj || !loaderObj.item) return;
        if ("liveTelemetry" in loaderObj.item) {
            loaderObj.item.liveTelemetry = root.liveTelemetry;
        }
        if ("hmiBridge" in loaderObj.item) {
            loaderObj.item.hmiBridge = hmiBridge;
        }
        if ("canvasData" in loaderObj.item) {
            var slots = root.canvasVisibleSlots || [];
            var slot = (slotIdx >= 0 && slotIdx < slots.length) ? slots[slotIdx] : null;
            loaderObj.item.canvasData = (slot && slot.data) ? slot.data : ({});
        }
    }

    function syncCanvasTelemetry(): void {
        root.applyCanvasSlotProps(canvasSlotLoader0, 0);
        root.applyCanvasSlotProps(canvasSlotLoader1, 1);
        root.applyCanvasSlotProps(canvasSlotLoader2, 2);
        if (screensaverLoader.item && ("liveTelemetry" in screensaverLoader.item)) {
            screensaverLoader.item.liveTelemetry = root.liveTelemetry;
        }
    }

    function rebuildVisibleCanvasSlots(): void {
        var slots = [];
        var seen = {};
        var dataMap = root.canvasPanelDataMap || ({});
        var pinned = root.canvasPinnedPanels || [];
        for (var i = 0; i < pinned.length && slots.length < 3; i++) {
            var p = pinned[i];
            if (!p || !p.id) continue;
            var pPath = p.live_qml_path || p.qml_path || "";
            if (pPath.length === 0) continue;
            seen[p.id] = true;
            slots.push({
                id: p.id,
                title: p.title || p.id,
                kind: p.kind || "panel",
                qmlUrl: "file://" + pPath,
                pinned: true,
                data: dataMap[p.id] || ({})
            });
        }
        if (root.canvasOpen && root.canvasQmlUrl.length > 0) {
            var actId = root.canvasActiveId || "_active";
            if (!seen[actId] && slots.length < 3) {
                slots.push({
                    id: actId,
                    title: root.canvasTitle || "DYNAMIC CANVAS",
                    kind: "panel",
                    qmlUrl: root.canvasQmlUrl,
                    pinned: root.canvasActivePinned,
                    data: (actId !== "_active" && dataMap[actId]) ? dataMap[actId] : (root.canvasActiveData || ({}))
                });
            }
        }
        root.canvasVisibleSlots = slots;
        root.syncCanvasTelemetry();
    }

    // --- Interactive "Barkley HMI" Canvas Action Bridge (v1.3.0) ------------
    QtObject {
        id: hmiBridge
        property bool busy: false
        property string lastAction: ""
        property string lastStatus: "READY"
        property string lastError: ""
        property string pendingTool: ""
        property string pendingArgs: "{}"
        property var queue: []

        function dispatchNext(): void {
            if (canvasActProc.running || queue.length === 0) {
                return;
            }
            var q = queue.slice();
            var next = q.shift();
            queue = q;
            pendingTool = next.tool;
            pendingArgs = JSON.stringify(next.args || {});
            lastAction = next.tool;
            lastStatus = "EXECUTING " + next.tool.toUpperCase();
            lastError = "";
            busy = true;
            canvasActProc.running = true;
        }

        function callTool(toolName: string, argsObj: var): void {
            if (!toolName || toolName.length === 0) return;
            var q = queue.slice();
            if (q.length >= 16) {
                q.shift();
            }
            q.push({ tool: toolName, args: argsObj || {} });
            queue = q;
            dispatchNext();
        }

        function setVolume(level: real): void {
            var clamped = Math.max(0.0, Math.min(1.5, Number(level)));
            callTool("audio_set_volume", { volume: clamped, mute: false });
        }

        function toggleMute(): void {
            callTool("audio_set_volume", { mute: !root.telAudioMuted });
        }

        function setBrightness(pct: real): void {
            var clamped = Math.max(1, Math.min(100, Math.round(Number(pct))));
            callTool("display_set_brightness", { percentage: clamped });
        }

        function media(action: string): void {
            callTool("media_control", { action: String(action) });
        }

        function setTheme(preset: string): void {
            callTool("theme_set", { preset: String(preset) });
        }

        function switchWorkspace(ws: int): void {
            var n = Math.max(1, Math.min(10, Math.round(Number(ws))));
            root.telWorkspace = n;
            callTool("hyprland_dispatch", { command: "workspace " + n });
        }

        function toggleBluetooth(powered: bool): void {
            callTool("bluetooth_control", { action: powered ? "power_on" : "power_off" });
        }

        function lockScreen(): void {
            callTool("system_session_control", { action: "lock" });
        }

        function notify(summary: string, body: string): void {
            callTool("notify_send", { summary: String(summary), body: String(body || "") });
        }

        function pinPanel(panelId: string, pinned: bool): void {
            if (!panelId || panelId.length === 0) return;
            callTool("canvas_pin", { id: String(panelId), pinned: Boolean(pinned) });
        }

        function focusPanel(panelId: string): void {
            if (!panelId || panelId.length === 0) return;
            callTool("canvas_focus", { id: String(panelId) });
        }
    }

    // Live Theme State (reloaded from ~/.config/isolinear/theme.json)
    property bool themeInitialized: false
    property string themeName: "abyssal_cyan"
    property color themeBg: "#0a0b10"
    property color themeBgDark: "#06070a"
    property color themeSurface: "#12151f"
    property color themeBorder: "#1c2132"
    property color themeAccent: "#00e5ff"
    property color themeAccentAlt: "#00b4d8"
    property color themePurple: "#a371f7"
    property color themeText: "#e6edf3"
    property color themeMuted: "#8b949e"
    property string themeWallpaperStyle: "grid"
    property string themeScreensaverStyle: "starfield"
    property int themeRevision: 1

    // Dynamic QML Canvas, Multi-Panel Pinned Dock & Live Screensaver State
    property bool canvasOpen: false
    property string canvasActiveId: ""
    property bool canvasActivePinned: false
    property string canvasTitle: ""
    property string canvasQmlUrl: ""
    property var canvasActiveData: ({})
    property var canvasPinnedPanels: []
    property var canvasAllPanels: []
    property var canvasPanelDataMap: ({})
    property var canvasVisibleSlots: []
    property string canvasLoadError: ""
    property bool screensaverOpen: false
    property string screensaverUrl: ""
    property int screensaverRev: 1
    // Live Click-Through On-Screen Visual Annotations (v1.2.0)
    property bool annotationsOpen: false
    property var annotationItems: []
    property string annotationSummary: ""

    // --- IPC Handler --------------------------------------------------------
    IpcHandler {
        target: "hud"

        function toggle(): void {
            root.hudOpen = !root.hudOpen;
            if (root.hudOpen) {
                telemetryProc.running = true;
                root.refreshLlmStatus();
            }
        }

        function show(): void {
            root.hudOpen = true;
            telemetryProc.running = true;
            root.refreshLlmStatus();
        }

        function openHud(): void {
            root.hudOpen = true;
            telemetryProc.running = true;
            root.refreshLlmStatus();
        }

        function hide(): void {
            root.hudOpen = false;
            root.llmDrawerOpen = false;
            root.chipDrawerOpen = false;
        }

        function toggleLlmDrawer(): void {
            root.hudOpen = true;
            root.chipDrawerOpen = false;
            root.llmDrawerOpen = !root.llmDrawerOpen;
            if (root.llmDrawerOpen) {
                root.syncLlmDraftFromActive();
                root.refreshLlmStatus();
            }
        }

        function toggleChipDrawer(): void {
            root.hudOpen = true;
            root.llmDrawerOpen = false;
            root.chipDrawerOpen = !root.chipDrawerOpen;
            if (root.chipDrawerOpen) {
                root.refreshChipGallery(false);
            }
        }

        function setListening(active: string): void {
            var isListening = (active === "true" || active === "1");
            root.voiceListening = isListening;
            if (isListening) {
                root.stopSpeech();
                root.hudOpen = true;
                root.agentState = "listening";
                telemetryProc.running = true;
            } else if (root.agentState === "listening") {
                root.agentState = "thinking";
            }
        }

        function setSpeaking(active: string): void {
            root.voiceSpeaking = (active === "true" || active === "1");
        }

        function setHandsFree(active: string): void {
            root.handsFreeListening = (active === "true" || active === "1");
        }

        function toggleVoiceReply(): void {
            root.voiceReplyEnabled = !root.voiceReplyEnabled;
            if (!root.voiceReplyEnabled) {
                root.stopSpeech();
            }
        }

        function submit(prompt: string): void {
            root.voiceListening = false;
            root.hudOpen = true;
            root.runPrompt(prompt);
        }

        function reloadCanvas(qmlPath: string, title: string, rev: string): void {
            root.canvasLoadError = "";
            root.canvasTitle = title && title.length > 0 ? title : "DYNAMIC CANVAS";
            // Reset source first and load clean `file://` URL (no `?v=` query string on file URLs)
            // so Qt6 QQmlTypeLoader cleanly instantiates the staged revision directory.
            root.canvasQmlUrl = "";
            root.canvasQmlUrl = "file://" + qmlPath;
            root.canvasOpen = true;
            root.rebuildVisibleCanvasSlots();
            themeProc.running = false;
            themeProc.running = true;
        }

        function reloadCanvasLayout(): void {
            root.canvasLoadError = "";
            themeProc.running = false;
            themeProc.running = true;
        }

        function dismissCanvas(): void {
            root.canvasOpen = false;
            root.canvasActiveId = "";
            root.canvasActivePinned = false;
            root.canvasQmlUrl = "";
            root.canvasActiveData = ({});
            root.canvasPinnedPanels = [];
            root.canvasVisibleSlots = [];
            root.canvasLoadError = "";
        }

        function reloadTheme(): void {
            root.screensaverRev = root.screensaverRev + 1;
            themeProc.running = false;
            themeProc.running = true;
        }

        function previewScreensaver(active: string): void {
            var on = (active === "true" || active === "1");
            if (on) {
                root.screensaverRev = root.screensaverRev + 1;
                root.screensaverOpen = true;
                themeProc.running = false;
                themeProc.running = true;
            } else {
                root.screensaverOpen = false;
            }
        }

        function reloadAnnotations(): void {
            annotationsProc.running = false;
            annotationsProc.running = true;
        }

        function clearAnnotations(): void {
            annotationExpiryTimer.stop();
            root.annotationItems = [];
            root.annotationSummary = "";
            root.annotationsOpen = false;
            if (typeof annotationCanvas !== "undefined") {
                annotationCanvas.requestPaint();
            }
        }

        function ping(): string {
            return "pong";
        }
    }

    // --- Live On-Screen Visual Annotations Loader (v1.2.0) ------------------
    Process {
        id: annotationsProc
        command: ["isolinear-agent", "annotations"]
        running: false

        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    var data = JSON.parse(this.text);
                    var items = data.annotations || [];
                    root.annotationItems = items;
                    root.annotationSummary = data.summary || "";
                    if (items.length > 0) {
                        root.annotationsOpen = true;
                        var ttlMs = Math.max(2, Math.min(120, data.ttl_secs || 15)) * 1000;
                        annotationExpiryTimer.interval = ttlMs;
                        annotationExpiryTimer.restart();
                        annotationCanvas.requestPaint();
                    } else {
                        annotationExpiryTimer.stop();
                        root.annotationsOpen = false;
                    }
                } catch (e) {
                    // Ignore transient annotation parse errors
                }
            }
        }
    }

    Timer {
        id: annotationExpiryTimer
        interval: 15000
        repeat: false
        onTriggered: {
            root.annotationItems = [];
            root.annotationSummary = "";
            root.annotationsOpen = false;
        }
    }

    // --- Live Theme & Canvas State Loader -----------------------------------
    Process {
        id: themeProc
        command: ["isolinear-agent", "theme"]
        running: true

        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    var payload = JSON.parse(this.text);
                    var t = payload.theme || payload;
                    if (t.name) root.themeName = t.name;
                    if (t.bg) root.themeBg = t.bg;
                    if (t.bg_dark) root.themeBgDark = t.bg_dark;
                    if (t.surface) root.themeSurface = t.surface;
                    if (t.border) root.themeBorder = t.border;
                    if (t.accent) root.themeAccent = t.accent;
                    if (t.accent_alt) root.themeAccentAlt = t.accent_alt;
                    if (t.purple) root.themePurple = t.purple;
                    if (t.text) root.themeText = t.text;
                    if (t.muted) root.themeMuted = t.muted;
                    if (t.wallpaper_style) root.themeWallpaperStyle = t.wallpaper_style;
                    if (t.screensaver_style) root.themeScreensaverStyle = t.screensaver_style;
                    if (t.revision !== undefined) root.themeRevision = t.revision;

                    if (payload.canvas) {
                        if (payload.canvas.screensaver_path) {
                            root.screensaverUrl = "file://" + payload.canvas.screensaver_path;
                        } else {
                            root.screensaverUrl = "";
                            root.screensaverOpen = false;
                        }
                        root.canvasAllPanels = payload.canvas.panels || [];
                        root.canvasPinnedPanels = payload.canvas.pinned_panels || [];
                        root.canvasPanelDataMap = payload.canvas.panel_data || ({});
                        if (payload.canvas.active_panel && (payload.canvas.active_panel.live_qml_path || payload.canvas.active_panel.qml_path)) {
                            var ap = payload.canvas.active_panel;
                            var apPath = ap.live_qml_path || ap.qml_path;
                            root.canvasActiveId = ap.id || "";
                            root.canvasActivePinned = Boolean(ap.pinned);
                            root.canvasTitle = ap.title || "DYNAMIC CANVAS";
                            root.canvasActiveData = root.canvasPanelDataMap[root.canvasActiveId] || ({});
                            root.canvasQmlUrl = "file://" + apPath;
                            root.canvasOpen = true;
                        } else {
                            root.canvasActiveId = "";
                            root.canvasActivePinned = false;
                            root.canvasActiveData = ({});
                            root.canvasOpen = false;
                            root.canvasQmlUrl = "";
                        }
                        root.rebuildVisibleCanvasSlots();
                    }
                    root.themeInitialized = true;
                    root.rebuildLiveTelemetry();
                    backdropCanvas.requestPaint();
                } catch (e) {
                    // Ignore transient theme parse error
                }
            }
        }
    }

    Process {
        id: canvasActProc
        command: ["isolinear-agent", "canvas-act", "--tool", hmiBridge.pendingTool, "--args", hmiBridge.pendingArgs]
        running: false

        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    var res = JSON.parse(this.text);
                    if (res && res.ok) {
                        hmiBridge.lastStatus = "OK // " + (res.tool || hmiBridge.pendingTool).toUpperCase();
                        hmiBridge.lastError = "";
                    } else if (res && res.error) {
                        hmiBridge.lastStatus = "BLOCKED";
                        hmiBridge.lastError = String(res.error);
                    }
                } catch (e) {
                    // Ignore non-JSON trailing output
                }
            }
        }

        onExited: (exitCode, exitStatus) => {
            if (exitCode !== 0 && hmiBridge.lastError.length === 0) {
                hmiBridge.lastStatus = "ERROR (" + exitCode + ")";
            }
            hmiBridge.busy = false;
            themeProc.running = false;
            themeProc.running = true;
            if (!telemetryProc.running) {
                telemetryProc.running = true;
            }
            if (hmiBridge.queue.length > 0) {
                hmiBridge.dispatchNext();
            }
        }
    }

    Process {
        id: canvasUndoProc
        command: ["isolinear-agent", "undo"]
        running: false
        onExited: {
            themeProc.running = false;
            themeProc.running = true;
            if (!telemetryProc.running) {
                telemetryProc.running = true;
            }
        }
    }

    Process {
        id: canvasDismissProc
        command: ["isolinear-agent", "canvas-dismiss"]
        running: false
    }

    Process {
        id: sessionClearProc
        command: ["isolinear-agent", "session", "--clear"]
        running: false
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
                    if (data.cpu_load_1m !== null && data.cpu_load_1m !== undefined) {
                        root.telCpuLoad = data.cpu_load_1m;
                    }
                    if (data.mem_used_percent !== null && data.mem_used_percent !== undefined) {
                        root.telMemUsedPct = data.mem_used_percent;
                    }
                    if (data.mem_used_mb !== null && data.mem_used_mb !== undefined) {
                        root.telMemUsedMb = data.mem_used_mb;
                    }
                    if (data.mem_total_mb !== null && data.mem_total_mb !== undefined) {
                        root.telMemTotalMb = data.mem_total_mb;
                    }
                    if (data.max_temp_c !== null && data.max_temp_c !== undefined) {
                        root.telMaxTempC = data.max_temp_c;
                    } else {
                        root.telMaxTempC = -1.0;
                    }
                    if (data.uptime_secs !== null && data.uptime_secs !== undefined) {
                        root.telUptimeSecs = data.uptime_secs;
                    }
                    if (data.alert_level) {
                        root.telAlertLevel = data.alert_level;
                    }
                    root.telAlertSummary = data.alert_summary || "";
                    root.telFailedUnits = data.failed_units || [];
                    root.telActiveOrders = (data.active_orders !== null && data.active_orders !== undefined) ? data.active_orders : 0;
                    root.telTriggeredOrders = (data.triggered_orders !== null && data.triggered_orders !== undefined) ? data.triggered_orders : 0;
                    root.rebuildLiveTelemetry();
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
        id: speakProc
        command: ["isolinear-agent", "speak", "--text", root.pendingSpeechText]
        running: false
        onExited: {
            root.voiceSpeaking = false;
        }
    }

    Process {
        id: speakStopProc
        command: ["isolinear-agent", "speak", "--stop"]
        running: false
    }

    Process {
        id: handsFreeProc
        command: ["isolinear-agent", "voice", "--listen"]
        running: false
        onExited: {
            root.handsFreeListening = false;
        }
    }

    function stopSpeech(): void {
        root.voiceSpeaking = false;
        if (speakProc.running) {
            speakProc.running = false;
        }
        speakStopProc.running = false;
        speakStopProc.running = true;
    }

    function speakLatestResponse(): void {
        if (!root.voiceReplyEnabled) return;
        var prose = root.responseText ? root.responseText.trim() : "";
        if (prose.length === 0) return;
        root.pendingSpeechText = prose;
        speakProc.running = false;
        speakProc.running = true;
    }

    function toggleHandsFreeMode(): void {
        if (root.handsFreeListening || handsFreeProc.running) {
            root.handsFreeListening = false;
            handsFreeProc.running = false;
            voiceStopProc.running = false;
            voiceStopProc.running = true;
        } else {
            root.handsFreeListening = true;
            handsFreeProc.running = true;
        }
    }

    function defaultEndpointForProvider(prov: string): string {
        if (prov === "openai") return "https://api.openai.com/v1";
        if (prov === "anthropic") return "https://api.anthropic.com";
        if (prov === "gemini") return "https://generativelanguage.googleapis.com";
        return "http://127.0.0.1:11434";
    }

    function defaultModelForProvider(prov: string): string {
        if (prov === "openai") return "gpt-4o-mini";
        if (prov === "anthropic") return "claude-sonnet-4-20250514";
        if (prov === "gemini") return "gemini-2.5-flash";
        return "qwen2.5-coder:latest";
    }

    function syncLlmDraftFromActive(): void {
        root.llmDraftProvider = root.llmProvider;
        root.llmDraftEndpoint = root.llmEndpoint;
        root.llmDraftModel = root.llmModel;
        root.llmDraftApiKey = "";
        root.llmDraftDirty = false;
    }

    function refreshLlmStatus(): void {
        if (!llmStatusProc.running) {
            llmStatusProc.running = true;
        }
    }

    function probeDraftLlmModels(): void {
        root.llmProbing = true;
        root.llmStatusMessage = "Probing " + root.llmDraftEndpoint + " ...";
        var cmd = [
            "isolinear-agent", "llm", "--models",
            "--provider", root.llmDraftProvider,
            "--endpoint", root.llmDraftEndpoint,
            "--json"
        ];
        if (root.llmDraftApiKey.trim().length > 0) {
            cmd.push("--api-key");
            cmd.push(root.llmDraftApiKey.trim());
        }
        llmProbeProc.command = cmd;
        llmProbeProc.running = false;
        llmProbeProc.running = true;
    }

    function saveDraftLlmConfig(): void {
        root.llmProbing = true;
        root.llmStatusMessage = "Saving & connecting...";
        var cmd = [
            "isolinear-agent", "llm",
            "--provider", root.llmDraftProvider,
            "--endpoint", root.llmDraftEndpoint,
            "--model", root.llmDraftModel,
            "--json"
        ];
        if (root.llmDraftApiKey.trim().length > 0) {
            cmd.push("--api-key");
            cmd.push(root.llmDraftApiKey.trim());
        }
        llmSaveProc.command = cmd;
        llmSaveProc.running = false;
        llmSaveProc.running = true;
    }

    Process {
        id: llmStatusProc
        command: ["isolinear-agent", "llm-status", "--json"]
        running: true

        stdout: SplitParser {
            onRead: message => {
                try {
                    var data = JSON.parse(message);
                    root.llmCheckedOnce = true;
                    root.llmOnline = !!data.online;
                    if (data.provider) root.llmProvider = data.provider;
                    if (data.endpoint) root.llmEndpoint = data.endpoint;
                    if (data.model) root.llmModel = data.model;
                    root.llmApiKeyConfigured = !!data.api_key_configured;
                    if (data.models && data.models.length > 0) {
                        root.llmAvailableModels = data.models;
                    }
                    if (!root.llmDraftDirty) {
                        root.syncLlmDraftFromActive();
                    }
                } catch (e) {
                    // Ignore transient parse error
                }
            }
        }
    }

    Process {
        id: llmProbeProc
        command: ["isolinear-agent", "llm", "--models", "--json"]
        running: false

        stdout: SplitParser {
            onRead: message => {
                try {
                    var data = JSON.parse(message);
                    root.llmProbing = false;
                    if (data.online) {
                        root.llmAvailableModels = data.models || [];
                        root.llmStatusMessage = "Found " + root.llmAvailableModels.length + " model(s) on " + (data.provider || root.llmDraftProvider);
                        if (root.llmAvailableModels.length > 0 && root.llmDraftModel.trim().length === 0) {
                            root.llmDraftModel = root.llmAvailableModels[0];
                        }
                    } else {
                        root.llmAvailableModels = [];
                        root.llmStatusMessage = "Probe failed: " + (data.error || "endpoint unreachable");
                    }
                } catch (e) {
                    root.llmProbing = false;
                }
            }
        }
        onExited: {
            root.llmProbing = false;
        }
    }

    Process {
        id: llmSaveProc
        command: ["isolinear-agent", "llm-status", "--json"]
        running: false

        stdout: SplitParser {
            onRead: message => {
                try {
                    var data = JSON.parse(message);
                    root.llmProbing = false;
                    root.llmCheckedOnce = true;
                    root.llmOnline = !!data.online;
                    if (data.provider) root.llmProvider = data.provider;
                    if (data.endpoint) root.llmEndpoint = data.endpoint;
                    if (data.model) root.llmModel = data.model;
                    root.llmApiKeyConfigured = !!data.api_key_configured;
                    if (data.models) root.llmAvailableModels = data.models;
                    root.llmDraftApiKey = "";
                    root.llmDraftDirty = false;
                    root.llmStatusMessage = root.llmOnline
                        ? ("Connected: " + root.llmProvider + " // " + root.llmModel)
                        : ("Saved (currently offline — check endpoint or key)");
                } catch (e) {
                    root.llmProbing = false;
                }
            }
        }
        onExited: {
            root.llmProbing = false;
        }
    }

    function refreshChipGallery(syncRemote: bool): void {
        root.chipGalleryLoading = true;
        root.chipGalleryStatus = syncRemote ? "Syncing community chips/index.json..." : "Scanning local & cached chips...";
        var cmd = ["isolinear-agent", "chips", "--json"];
        if (syncRemote) {
            cmd.push("--remote");
        }
        if (root.chipGalleryQuery && root.chipGalleryQuery.trim().length > 0) {
            cmd.push("--query");
            cmd.push(root.chipGalleryQuery.trim());
        }
        chipGalleryProc.command = cmd;
        chipGalleryProc.running = false;
        chipGalleryProc.running = true;
    }

    function runChipAction(actionFlag: string, targetValue: string, label: string): void {
        if (!targetValue || targetValue.length === 0 || root.chipActionBusy) return;
        root.chipActionBusy = true;
        root.chipGalleryStatus = label + " `" + targetValue + "`...";
        chipActionProc.command = ["isolinear-agent", "chips", actionFlag, targetValue, "--json"];
        chipActionProc.running = false;
        chipActionProc.running = true;
    }

    function chipKindColor(k: string): string {
        if (k === "mcp_tool") return "#3fb950";
        if (k === "qml_panel") return "#00e5ff";
        if (k === "screensaver") return "#a371f7";
        if (k === "theme") return "#f5a623";
        if (k === "adaptive_module") return "#ff7b72";
        return "#8b949e";
    }

    Process {
        id: chipGalleryProc
        command: ["isolinear-agent", "chips", "--json"]
        running: false

        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    var data = JSON.parse(this.text);
                    root.chipGalleryItems = data.gallery || [];
                    var count = root.chipGalleryItems.length;
                    if (data.remote_synced) {
                        root.chipGalleryStatus = "Synced " + count + " chip(s) from community gallery";
                    } else if (data.remote_error) {
                        root.chipGalleryStatus = count + " local/cached chip(s) (offline: " + data.remote_error + ")";
                    } else {
                        root.chipGalleryStatus = count + " Isolinear Chip(s) available";
                    }
                } catch (e) {
                    root.chipGalleryStatus = "Failed parsing chip gallery response";
                }
                root.chipGalleryLoading = false;
            }
        }
        onExited: {
            root.chipGalleryLoading = false;
        }
    }

    Process {
        id: chipActionProc
        command: ["isolinear-agent", "chips", "--json"]
        running: false

        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    var res = JSON.parse(this.text);
                    if (res && res.ok) {
                        root.chipGalleryStatus = "✓ " + String(res.action || "action").toUpperCase() + " succeeded: " + String(res.target || "");
                    } else if (res && res.result && res.result.reason) {
                        root.chipGalleryStatus = "⚠ " + String(res.result.reason);
                    } else {
                        root.chipGalleryStatus = "Action finished for " + String(res.target || "chip");
                    }
                } catch (e) {
                    root.chipGalleryStatus = "Chip action completed";
                }
            }
        }
        onExited: {
            root.chipActionBusy = false;
            root.refreshChipGallery(false);
            themeProc.running = false;
            themeProc.running = true;
        }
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
            themeProc.running = false;
            themeProc.running = true;
            if (exitCode === 0) {
                root.speakLatestResponse();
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
            themeProc.running = false;
            themeProc.running = true;
            if (exitCode === 0) {
                root.speakLatestResponse();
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

    function abortExecution(): void {
        root.stopSpeech();
        if (agentProc.running) {
            agentProc.running = false;
        }
        if (applyProc.running) {
            applyProc.running = false;
        }
        root.agentState = "idle";
        root.responseText += (root.responseText.length > 0 ? "\n\n" : "") + "_[Operation cancelled by operator]_";
    }

    function clearThread(): void {
        root.conversationTurns = [];
        root.currentPrompt = "";
        root.thoughtText = "";
        root.responseText = "";
        root.toolEvents = [];
        root.actionCards = [];
        root.agentState = "idle";
        sessionClearProc.running = false;
        sessionClearProc.running = true;
    }

    function runPrompt(p: string): void {
        var trimmed = p.trim();
        if (trimmed.length === 0) return;
        if (agentProc.running || applyProc.running) return;
        root.stopSpeech();

        // Archive previous turn into the scrollable multi-turn conversation thread
        if (root.currentPrompt.length > 0 && (root.responseText.length > 0 || root.toolEvents.length > 0)) {
            var history = root.conversationTurns.slice();
            history.push({
                prompt: root.currentPrompt,
                response: root.responseText,
                toolCount: root.toolEvents.length
            });
            if (history.length > 20) {
                history.shift();
            }
            root.conversationTurns = history;
        }

        root.currentPrompt = trimmed;
        inputField.text = "";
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
        color: root.themeBgDark
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.layer: WlrLayer.Background
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None

        // Dynamic GPU-accelerated Isolinear backdrop (grid | starfield | orbital | minimal)
        Canvas {
            id: backdropCanvas
            anchors.fill: parent

            Connections {
                target: root
                function onThemeRevisionChanged() { backdropCanvas.requestPaint(); }
                function onThemeWallpaperStyleChanged() { backdropCanvas.requestPaint(); }
                function onThemeAccentChanged() { backdropCanvas.requestPaint(); }
                function onThemeBgDarkChanged() { backdropCanvas.requestPaint(); }
            }

            onPaint: {
                var ctx = getContext("2d");
                ctx.reset();

                var style = root.themeWallpaperStyle || "grid";
                var accent = root.themeAccent.toString();
                var border = root.themeBorder.toString();

                // Radial ambient glow tinted by active theme accent
                var grad = ctx.createRadialGradient(
                    width * 0.5, height * 0.45, 40,
                    width * 0.5, height * 0.45, Math.max(width, height) * 0.65
                );
                ctx.save();
                ctx.globalAlpha = 0.08;
                grad.addColorStop(0, accent);
                grad.addColorStop(0.55, root.themeAccentAlt.toString());
                grad.addColorStop(1, "transparent");
                ctx.fillStyle = grad;
                ctx.fillRect(0, 0, width, height);
                ctx.restore();

                if (style === "starfield") {
                    for (var i = 0; i < 110; i++) {
                        var seed = (i + 1) * 2654435761;
                        var sx = ((seed % 1000) / 1000.0) * width;
                        var sy = (((seed >> 8) % 1000) / 1000.0) * height;
                        var r = (i % 9 === 0) ? 2.0 : 1.1;
                        ctx.fillStyle = (i % 7 === 0) ? accent : root.themeText.toString();
                        ctx.globalAlpha = 0.18 + ((i % 4) * 0.14);
                        ctx.beginPath();
                        ctx.arc(sx, sy, r, 0, Math.PI * 2);
                        ctx.fill();
                    }
                    ctx.globalAlpha = 1.0;
                } else if (style === "orbital") {
                    var cx = width * 0.5;
                    var cy = height * 0.48;
                    var baseR = Math.min(width, height) * 0.16;
                    ctx.strokeStyle = accent;
                    for (var ring = 1; ring <= 4; ring++) {
                        ctx.globalAlpha = 0.18 - (ring * 0.03);
                        ctx.lineWidth = ring === 2 ? 1.5 : 1.0;
                        ctx.beginPath();
                        ctx.arc(cx, cy, baseR * ring, 0, Math.PI * 2);
                        ctx.stroke();
                    }
                    ctx.globalAlpha = 0.1;
                    ctx.beginPath();
                    ctx.moveTo(0, cy);
                    ctx.lineTo(width, cy);
                    ctx.moveTo(cx, 0);
                    ctx.lineTo(cx, height);
                    ctx.stroke();
                    ctx.globalAlpha = 1.0;
                } else if (style === "minimal") {
                    ctx.strokeStyle = border;
                    ctx.globalAlpha = 0.35;
                    ctx.lineWidth = 1;
                    ctx.beginPath();
                    ctx.moveTo(width * 0.15, height * 0.5);
                    ctx.lineTo(width * 0.85, height * 0.5);
                    ctx.stroke();
                    ctx.globalAlpha = 1.0;
                } else {
                    // Default: Subtle 48px coordinate grid + major crosshairs
                    ctx.strokeStyle = border;
                    ctx.globalAlpha = 0.45;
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

                    ctx.strokeStyle = accent;
                    ctx.globalAlpha = 0.16;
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
                    ctx.globalAlpha = 1.0;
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
                    color: summonMouse.containsMouse ? root.themeSurface : root.themeBg
                    border.color: summonMouse.containsMouse ? root.themeAccent : root.themeBorder
                    border.width: 1

                    RowLayout {
                        id: summonRow
                        anchors.centerIn: parent
                        spacing: 8

                        Rectangle {
                            width: 7
                            height: 7
                            radius: 3.5
                            color: root.themeAccent
                        }

                        Text {
                            text: "OPEN AMBIENT HUD"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 11
                            font.bold: true
                            color: summonMouse.containsMouse ? root.themeAccent : root.themeText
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
            color: Qt.rgba(root.themeBg.r, root.themeBg.g, root.themeBg.b, 0.92)

            Rectangle {
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                anchors.right: parent.right
                height: 1
                color: root.themeBorder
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
                    color: root.hudOpen ? root.themeBorder : (hudTriggerMouse.containsMouse ? root.themeBorder : root.themeSurface)
                    border.color: root.hudOpen || hudTriggerMouse.containsMouse ? root.themeAccent : root.themeBorder
                    border.width: 1

                    RowLayout {
                        id: hudTriggerRow
                        anchors.centerIn: parent
                        spacing: 8

                        Rectangle {
                            width: 7
                            height: 7
                            radius: 3.5
                            color: root.agentState === "error" ? "#ff4b4b" : (root.agentState === "thinking" ? root.themePurple : root.themeAccent)
                        }

                        Text {
                            text: "ISOLINEAR // HUD"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 11
                            font.bold: true
                            color: root.themeAccent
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

                // Active Canvas Panel Toggle Pill
                Rectangle {
                    visible: root.canvasQmlUrl.length > 0
                    height: 24
                    implicitWidth: canvasPillText.implicitWidth + 18
                    Layout.preferredWidth: implicitWidth
                    radius: 5
                    color: root.canvasOpen ? root.themeBorder : root.themeSurface
                    border.color: root.canvasOpen ? root.themeAccent : root.themeBorder
                    border.width: 1

                    Text {
                        id: canvasPillText
                        anchors.centerIn: parent
                        text: root.canvasOpen ? "◈ CANVAS: ON" : "◈ CANVAS"
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        font.bold: true
                        color: root.canvasOpen ? root.themeAccent : root.themeMuted
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.canvasOpen = !root.canvasOpen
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
                            color: root.telWorkspace === modelData ? root.themeBorder : (wsMouse.containsMouse ? root.themeBorder : root.themeSurface)
                            border.color: root.telWorkspace === modelData ? root.themeAccent : root.themeBorder

                            Text {
                                anchors.centerIn: parent
                                text: modelData
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                font.bold: root.telWorkspace === modelData
                                color: root.telWorkspace === modelData ? root.themeAccent : root.themeMuted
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
                                : (root.voiceSpeaking
                                    ? "◉ COMPUTER // SPEAKING"
                                    : (root.handsFreeListening
                                        ? "🎙 VOICE // HANDS-FREE ACTIVE"
                                        : (root.agentState === "idle" ? "SENSOR ARRAY // NOMINAL" : ("AGENT // " + root.agentState.toUpperCase()))))
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            font.bold: root.telAlertLevel === "yellow" || root.voiceSpeaking || root.handsFreeListening
                            color: root.telAlertLevel === "yellow"
                                ? "#f5a623"
                                : (root.voiceSpeaking
                                    ? "#3fb950"
                                    : (root.handsFreeListening
                                        ? root.themePurple
                                        : (root.agentState === "error" ? "#ff4b4b" : (root.agentState === "thinking" ? "#a371f7" : "#8b949e"))))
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
                    visible: root.telActiveOrders > 0
                    height: 22
                    implicitWidth: topOrdersText.implicitWidth + 16
                    Layout.preferredWidth: implicitWidth
                    radius: 4
                    color: root.telTriggeredOrders > 0
                        ? (ordersPillMouse.containsMouse ? "#302310" : "#22180b")
                        : (ordersPillMouse.containsMouse ? "#162033" : "#12151f")
                    border.color: root.telTriggeredOrders > 0 ? "#f5a623" : "#1c2132"
                    Text {
                        id: topOrdersText
                        anchors.centerIn: parent
                        text: root.telTriggeredOrders > 0
                            ? ("◎ ORDERS: " + root.telActiveOrders + " (" + root.telTriggeredOrders + "!)")
                            : ("◎ ORDERS: " + root.telActiveOrders)
                        font.family: "JetBrains Mono"
                        font.pixelSize: 10
                        font.bold: root.telTriggeredOrders > 0
                        color: root.telTriggeredOrders > 0 ? "#f5a623" : "#00e5ff"
                    }
                    MouseArea {
                        id: ordersPillMouse
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            root.hudOpen = true;
                            root.runPrompt("List standing orders");
                        }
                    }
                }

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

    // --- Dynamic Multi-Panel Pinned QML Canvas Dock (v1.9.0) ----------------
    PanelWindow {
        id: dynamicCanvasWindow
        anchors {
            top: true
            right: true
        }
        margins {
            top: 48
            right: 16
        }
        property int visibleSlotCount: root.canvasVisibleSlots ? root.canvasVisibleSlots.length : 0
        implicitWidth: visibleSlotCount >= 2 ? 1060 : 580
        implicitHeight: visibleSlotCount >= 3 ? 650 : 460
        color: "transparent"
        visible: visibleSlotCount > 0
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.layer: WlrLayer.Top
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None

        Rectangle {
            anchors.fill: parent
            radius: 10
            color: Qt.rgba(root.themeBg.r, root.themeBg.g, root.themeBg.b, 0.95)
            border.color: root.themeAccent
            border.width: 1.5
            clip: true

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                // Dynamic Multi-Panel Dock Header + Tab Switcher
                Rectangle {
                    Layout.fillWidth: true
                    height: 38
                    color: root.themeSurface

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        anchors.rightMargin: 10
                        spacing: 6

                        Rectangle {
                            width: 7
                            height: 7
                            radius: 3.5
                            color: root.themeAccent
                        }

                        Text {
                            text: dynamicCanvasWindow.visibleSlotCount >= 2
                                ? ("MULTI-PANEL CANVAS (" + dynamicCanvasWindow.visibleSlotCount + ")")
                                : ("DYNAMIC CANVAS // " + root.canvasTitle.toUpperCase())
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            font.bold: true
                            color: root.themeAccent
                            elide: Text.ElideRight
                        }

                        // Clickable Panel Tabs (up to 4 recent panels)
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 4
                            visible: root.canvasAllPanels && root.canvasAllPanels.length > 1

                            Repeater {
                                model: (root.canvasAllPanels || []).slice(0, 4)
                                Rectangle {
                                    height: 22
                                    implicitWidth: Math.min(136, tabTxt.implicitWidth + 14)
                                    radius: 4
                                    property bool isAct: modelData.id === root.canvasActiveId
                                    property bool isPin: Boolean(modelData.pinned)
                                    color: isAct ? Qt.rgba(root.themeAccent.r, root.themeAccent.g, root.themeAccent.b, 0.22) : (tabMouse.containsMouse ? "#1b2234" : root.themeBg)
                                    border.color: isAct ? root.themeAccent : (isPin ? "#3fb950" : root.themeBorder)
                                    border.width: 1
                                    Text {
                                        id: tabTxt
                                        anchors.centerIn: parent
                                        width: parent.width - 10
                                        text: (isPin ? "📌 " : "") + String(modelData.title || modelData.id).toUpperCase()
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 8
                                        font.bold: isAct || isPin
                                        color: isAct ? root.themeAccent : root.themeText
                                        elide: Text.ElideRight
                                        horizontalAlignment: Text.AlignHCenter
                                    }
                                    MouseArea {
                                        id: tabMouse
                                        anchors.fill: parent
                                        hoverEnabled: true
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: hmiBridge.focusPanel(modelData.id)
                                    }
                                }
                            }

                            Item { Layout.fillWidth: true }
                        }

                        Item {
                            Layout.fillWidth: true
                            visible: !(root.canvasAllPanels && root.canvasAllPanels.length > 1)
                        }

                        // Active Panel Pin / Unpin Toggle
                        Rectangle {
                            visible: root.canvasActiveId.length > 0
                            height: 22
                            implicitWidth: canvasPinLabel.implicitWidth + 14
                            radius: 4
                            color: root.canvasActivePinned ? "#10281c" : (canvasPinMouse.containsMouse ? "#162436" : root.themeBg)
                            border.color: root.canvasActivePinned ? "#3fb950" : root.themeAccent

                            Text {
                                id: canvasPinLabel
                                anchors.centerIn: parent
                                text: root.canvasActivePinned ? "📌 PINNED" : "📌 PIN"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 9
                                font.bold: true
                                color: root.canvasActivePinned ? "#3fb950" : root.themeAccent
                            }

                            MouseArea {
                                id: canvasPinMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: hmiBridge.pinPanel(root.canvasActiveId, !root.canvasActivePinned)
                            }
                        }

                        Rectangle {
                            height: 22
                            implicitWidth: canvasUndoLabel.implicitWidth + 14
                            radius: 4
                            color: canvasUndoMouse.containsMouse ? "#3b2a10" : root.themeBg
                            border.color: "#f5a623"

                            Text {
                                id: canvasUndoLabel
                                anchors.centerIn: parent
                                text: "↺ UNDO"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 9
                                font.bold: true
                                color: "#f5a623"
                            }

                            MouseArea {
                                id: canvasUndoMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    canvasUndoProc.running = false;
                                    canvasUndoProc.running = true;
                                }
                            }
                        }

                        Rectangle {
                            width: 22
                            height: 22
                            radius: 4
                            color: canvasCloseMouse.containsMouse ? "#2a1215" : root.themeBorder

                            Text {
                                anchors.centerIn: parent
                                text: "✕"
                                font.pixelSize: 10
                                color: root.themeText
                            }

                            MouseArea {
                                id: canvasCloseMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    root.canvasOpen = false;
                                    root.canvasPinnedPanels = [];
                                    root.canvasVisibleSlots = [];
                                    canvasDismissProc.running = false;
                                    canvasDismissProc.running = true;
                                }
                            }
                        }
                    }
                }

                Rectangle {
                    Layout.fillWidth: true
                    height: 1
                    color: root.themeBorder
                }

                // Multi-Panel Viewport (1 single panel, 2 side-by-side, or 2 top + 1 bottom)
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    spacing: 0

                    // Primary Row: Slot 0 (+ Slot 1 side-by-side when >= 2 panels)
                    RowLayout {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        spacing: 0

                        // Slot 0
                        ColumnLayout {
                            id: canvasSlotCol0
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            spacing: 0
                            visible: dynamicCanvasWindow.visibleSlotCount >= 1
                            property var slotData: dynamicCanvasWindow.visibleSlotCount >= 1 ? root.canvasVisibleSlots[0] : null

                            Rectangle {
                                visible: dynamicCanvasWindow.visibleSlotCount >= 2
                                Layout.fillWidth: true
                                height: 24
                                color: "#0d111a"
                                RowLayout {
                                    anchors.fill: parent
                                    anchors.leftMargin: 10
                                    anchors.rightMargin: 8
                                    spacing: 6
                                    Text {
                                        text: (canvasSlotCol0.slotData && canvasSlotCol0.slotData.pinned ? "📌 " : "◈ ") + (canvasSlotCol0.slotData ? String(canvasSlotCol0.slotData.title).toUpperCase() : "")
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 9
                                        font.bold: true
                                        color: (canvasSlotCol0.slotData && canvasSlotCol0.slotData.pinned) ? "#3fb950" : root.themeAccent
                                        elide: Text.ElideRight
                                        Layout.fillWidth: true
                                    }
                                    Text {
                                        visible: Boolean(canvasSlotCol0.slotData && canvasSlotCol0.slotData.id && canvasSlotCol0.slotData.id !== "_active")
                                        text: (canvasSlotCol0.slotData && canvasSlotCol0.slotData.pinned) ? "UNPIN" : "PIN"
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 8
                                        font.bold: true
                                        color: root.themeMuted
                                        MouseArea {
                                            anchors.fill: parent
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: if (canvasSlotCol0.slotData) hmiBridge.pinPanel(canvasSlotCol0.slotData.id, !canvasSlotCol0.slotData.pinned)
                                        }
                                    }
                                }
                            }

                            Item {
                                Layout.fillWidth: true
                                Layout.fillHeight: true
                                clip: true

                                Loader {
                                    id: canvasSlotLoader0
                                    anchors.fill: parent
                                    source: (canvasSlotCol0.slotData && canvasSlotCol0.slotData.qmlUrl) ? canvasSlotCol0.slotData.qmlUrl : ""
                                    onStatusChanged: {
                                        if (status === Loader.Error) {
                                            root.canvasLoadError = "Failed to load dynamic QML component (" + source + ")";
                                        } else if (status === Loader.Ready) {
                                            root.canvasLoadError = "";
                                            root.applyCanvasSlotProps(canvasSlotLoader0, 0);
                                        }
                                    }
                                }

                                Text {
                                    visible: root.canvasLoadError.length > 0
                                    anchors.centerIn: parent
                                    width: parent.width - 32
                                    text: root.canvasLoadError
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 11
                                    color: "#ff4b4b"
                                    wrapMode: Text.Wrap
                                    horizontalAlignment: Text.AlignHCenter
                                }
                            }
                        }

                        // Vertical Split Divider between Slot 0 and Slot 1
                        Rectangle {
                            visible: dynamicCanvasWindow.visibleSlotCount >= 2
                            Layout.fillHeight: true
                            width: 1
                            color: root.themeAccent
                            opacity: 0.45
                        }

                        // Slot 1
                        ColumnLayout {
                            id: canvasSlotCol1
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            spacing: 0
                            visible: dynamicCanvasWindow.visibleSlotCount >= 2
                            property var slotData: dynamicCanvasWindow.visibleSlotCount >= 2 ? root.canvasVisibleSlots[1] : null

                            Rectangle {
                                Layout.fillWidth: true
                                height: 24
                                color: "#0d111a"
                                RowLayout {
                                    anchors.fill: parent
                                    anchors.leftMargin: 10
                                    anchors.rightMargin: 8
                                    spacing: 6
                                    Text {
                                        text: (canvasSlotCol1.slotData && canvasSlotCol1.slotData.pinned ? "📌 " : "◈ ") + (canvasSlotCol1.slotData ? String(canvasSlotCol1.slotData.title).toUpperCase() : "")
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 9
                                        font.bold: true
                                        color: (canvasSlotCol1.slotData && canvasSlotCol1.slotData.pinned) ? "#3fb950" : root.themeAccent
                                        elide: Text.ElideRight
                                        Layout.fillWidth: true
                                    }
                                    Text {
                                        visible: Boolean(canvasSlotCol1.slotData && canvasSlotCol1.slotData.id && canvasSlotCol1.slotData.id !== "_active")
                                        text: (canvasSlotCol1.slotData && canvasSlotCol1.slotData.pinned) ? "UNPIN" : "PIN"
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 8
                                        font.bold: true
                                        color: root.themeMuted
                                        MouseArea {
                                            anchors.fill: parent
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: if (canvasSlotCol1.slotData) hmiBridge.pinPanel(canvasSlotCol1.slotData.id, !canvasSlotCol1.slotData.pinned)
                                        }
                                    }
                                }
                            }

                            Item {
                                Layout.fillWidth: true
                                Layout.fillHeight: true
                                clip: true

                                Loader {
                                    id: canvasSlotLoader1
                                    anchors.fill: parent
                                    source: (canvasSlotCol1.slotData && canvasSlotCol1.slotData.qmlUrl) ? canvasSlotCol1.slotData.qmlUrl : ""
                                    onStatusChanged: {
                                        if (status === Loader.Ready) {
                                            root.applyCanvasSlotProps(canvasSlotLoader1, 1);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Horizontal Divider when 3rd panel is visible
                    Rectangle {
                        visible: dynamicCanvasWindow.visibleSlotCount >= 3
                        Layout.fillWidth: true
                        height: 1
                        color: root.themeAccent
                        opacity: 0.45
                    }

                    // Slot 2 (Bottom Wide Slot for 3rd simultaneous panel)
                    ColumnLayout {
                        id: canvasSlotCol2
                        Layout.fillWidth: true
                        Layout.preferredHeight: 240
                        spacing: 0
                        visible: dynamicCanvasWindow.visibleSlotCount >= 3
                        property var slotData: dynamicCanvasWindow.visibleSlotCount >= 3 ? root.canvasVisibleSlots[2] : null

                        Rectangle {
                            Layout.fillWidth: true
                            height: 24
                            color: "#0d111a"
                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 10
                                anchors.rightMargin: 8
                                spacing: 6
                                Text {
                                    text: (canvasSlotCol2.slotData && canvasSlotCol2.slotData.pinned ? "📌 " : "◈ ") + (canvasSlotCol2.slotData ? String(canvasSlotCol2.slotData.title).toUpperCase() : "")
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 9
                                    font.bold: true
                                    color: (canvasSlotCol2.slotData && canvasSlotCol2.slotData.pinned) ? "#3fb950" : root.themeAccent
                                    elide: Text.ElideRight
                                    Layout.fillWidth: true
                                }
                                Text {
                                    visible: Boolean(canvasSlotCol2.slotData && canvasSlotCol2.slotData.id && canvasSlotCol2.slotData.id !== "_active")
                                    text: (canvasSlotCol2.slotData && canvasSlotCol2.slotData.pinned) ? "UNPIN" : "PIN"
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 8
                                    font.bold: true
                                    color: root.themeMuted
                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: if (canvasSlotCol2.slotData) hmiBridge.pinPanel(canvasSlotCol2.slotData.id, !canvasSlotCol2.slotData.pinned)
                                    }
                                }
                            }
                        }

                        Item {
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            clip: true

                            Loader {
                                id: canvasSlotLoader2
                                anchors.fill: parent
                                source: (canvasSlotCol2.slotData && canvasSlotCol2.slotData.qmlUrl) ? canvasSlotCol2.slotData.qmlUrl : ""
                                onStatusChanged: {
                                    if (status === Loader.Ready) {
                                        root.applyCanvasSlotProps(canvasSlotLoader2, 2);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // --- Click-Through On-Screen Visual Annotation Overlay (v1.2.0) ---------
    PanelWindow {
        id: annotationWindow
        anchors {
            top: true
            bottom: true
            left: true
            right: true
        }
        color: "transparent"
        visible: root.annotationsOpen && root.annotationItems.length > 0
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        // Empty input mask ensures clicks pass directly through to underlying apps
        mask: Region {}

        Canvas {
            id: annotationCanvas
            anchors.fill: parent
            onPaint: {
                var ctx = getContext("2d");
                ctx.clearRect(0, 0, width, height);
                var items = root.annotationItems || [];
                for (var i = 0; i < items.length; i++) {
                    var a = items[i];
                    var col = a.color || root.themeAccent.toString();
                    if (a.kind === "spotlight") {
                        ctx.save();
                        ctx.fillStyle = "rgba(4, 6, 12, 0.52)";
                        ctx.fillRect(0, 0, width, height);
                        ctx.clearRect(a.x, a.y, a.width, a.height);
                        ctx.strokeStyle = col;
                        ctx.lineWidth = 3;
                        ctx.strokeRect(a.x, a.y, a.width, a.height);
                        ctx.restore();
                    } else if (a.kind === "arrow" && a.to_x !== undefined && a.to_y !== undefined) {
                        var sx = a.x;
                        var sy = a.y;
                        var tx = a.to_x;
                        var ty = a.to_y;
                        var angle = Math.atan2(ty - sy, tx - sx);
                        var headLen = 14;
                        ctx.save();
                        ctx.strokeStyle = col;
                        ctx.fillStyle = col;
                        ctx.lineWidth = 3;
                        ctx.beginPath();
                        ctx.moveTo(sx, sy);
                        ctx.lineTo(tx, ty);
                        ctx.stroke();
                        ctx.beginPath();
                        ctx.moveTo(tx, ty);
                        ctx.lineTo(tx - headLen * Math.cos(angle - Math.PI / 6), ty - headLen * Math.sin(angle - Math.PI / 6));
                        ctx.lineTo(tx - headLen * Math.cos(angle + Math.PI / 6), ty - headLen * Math.sin(angle + Math.PI / 6));
                        ctx.closePath();
                        ctx.fill();
                        ctx.restore();
                    }
                }
            }
        }

        Repeater {
            model: root.annotationItems

            Item {
                property var ann: modelData
                property color annColor: ann.color || root.themeAccent
                x: ann.x
                y: ann.y
                width: ann.kind === "arrow" ? 1 : (ann.width || 180)
                height: ann.kind === "arrow" ? 1 : (ann.height || 44)

                // Glowing LCARS bounding box for box / callout / spotlight
                Rectangle {
                    visible: ann.kind !== "arrow"
                    anchors.fill: parent
                    radius: 8
                    color: Qt.rgba(annColor.r, annColor.g, annColor.b, 0.14)
                    border.color: annColor
                    border.width: 2
                }

                // Floating high-contrast callout label pill
                Rectangle {
                    visible: (ann.label || "").length > 0
                    x: 0
                    y: ann.kind === "arrow" ? -14 : (ann.y > 42 ? -30 : height + 6)
                    height: 24
                    width: annLabelText.implicitWidth + 18
                    radius: 6
                    color: Qt.rgba(root.themeBgDark.r, root.themeBgDark.g, root.themeBgDark.b, 0.94)
                    border.color: annColor
                    border.width: 1

                    Text {
                        id: annLabelText
                        anchors.centerIn: parent
                        text: ann.label || ""
                        font.family: "JetBrains Mono"
                        font.pixelSize: 11
                        font.bold: true
                        color: annColor
                    }
                }
            }
        }

        // Bottom guidance banner
        Rectangle {
            visible: root.annotationSummary.length > 0
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 28
            height: 30
            width: annSummaryText.implicitWidth + 28
            radius: 15
            color: Qt.rgba(root.themeBgDark.r, root.themeBgDark.g, root.themeBgDark.b, 0.92)
            border.color: root.themeAccent
            border.width: 1

            Text {
                id: annSummaryText
                anchors.centerIn: parent
                text: "◈ " + root.annotationSummary
                font.family: "JetBrains Mono"
                font.pixelSize: 11
                color: root.themeText
            }
        }
    }

    // --- Live Screensaver Preview Overlay (Phase 2) -------------------------
    PanelWindow {
        id: screensaverWindow
        anchors {
            top: true
            bottom: true
            left: true
            right: true
        }
        color: root.themeBgDark
        visible: root.screensaverOpen
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: root.screensaverOpen ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
        onVisibleChanged: {
            if (visible) {
                screensaverFocusScope.forceActiveFocus();
                saverFocusTimer.restart();
            }
        }

        Timer {
            id: saverFocusTimer
            interval: 40
            repeat: false
            onTriggered: {
                if (root.screensaverOpen) {
                    screensaverFocusScope.forceActiveFocus();
                }
            }
        }

        FocusScope {
            id: screensaverFocusScope
            anchors.fill: parent
            focus: root.screensaverOpen
            Keys.onEscapePressed: root.screensaverOpen = false

            Loader {
                id: screensaverLoader
                anchors.fill: parent
                source: (root.screensaverOpen && root.screensaverUrl.length > 0)
                    ? root.screensaverUrl
                    : ""
                onStatusChanged: {
                    if (status === Loader.Ready) {
                        root.syncCanvasTelemetry();
                    }
                }
            }

            MouseArea {
                anchors.fill: parent
                onClicked: root.screensaverOpen = false
            }

            Rectangle {
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 28
                height: 28
                width: saverHintText.implicitWidth + 24
                radius: 14
                color: Qt.rgba(root.themeBg.r, root.themeBg.g, root.themeBg.b, 0.85)
                border.color: root.themeBorder

                Text {
                    id: saverHintText
                    anchors.centerIn: parent
                    text: "LIVE SCREENSAVER PREVIEW (" + root.themeScreensaverStyle.toUpperCase() + ") — CLICK OR PRESS ESC TO EXIT"
                    font.family: "JetBrains Mono"
                    font.pixelSize: 10
                    color: root.themeMuted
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
        onVisibleChanged: {
            if (visible) {
                inputField.forceActiveFocus();
                hudFocusTimer.restart();
            }
        }

        Timer {
            id: hudFocusTimer
            interval: 40
            repeat: false
            onTriggered: {
                if (root.hudOpen) {
                    inputField.forceActiveFocus();
                }
            }
        }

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
            width: Math.min(980, parent.width - 48)
            height: Math.min(660, parent.height - 48)
            anchors.centerIn: parent
            color: root.themeBg
            border.color: root.agentState === "error" ? "#ff4b4b" : (root.agentState === "thinking" ? root.themePurple : root.themeAccent)
            border.width: 2
            radius: 10
            clip: true
            Keys.onEscapePressed: {
                if (root.llmDrawerOpen) {
                    root.llmDrawerOpen = false;
                    return;
                }
                if (root.chipDrawerOpen) {
                    root.chipDrawerOpen = false;
                    return;
                }
                root.stopSpeech();
                root.hudOpen = false;
            }

            // Stop click propagation to backdrop and keep keyboard focus responsive
            MouseArea {
                anchors.fill: parent
                onClicked: (mouse) => {
                    mouse.accepted = true;
                    if (!root.llmDrawerOpen && !root.chipDrawerOpen) {
                        inputField.forceActiveFocus();
                    }
                }
            }

            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 16
                spacing: 12

                // --- 1. Header Bar ------------------------------------------
                RowLayout {
                    Layout.fillWidth: true
                    spacing: 7

                    // Sci-Fi Status Badge
                    Rectangle {
                        width: 8
                        height: 8
                        radius: 4
                        color: root.agentState === "error" ? "#ff4b4b" : (root.agentState === "thinking" ? root.themePurple : root.themeAccent)
                    }

                    Text {
                        text: "ISOLINEAR CORE"
                        font.family: "JetBrains Mono"
                        font.pixelSize: 12
                        font.bold: true
                        color: root.themeAccent
                        Layout.alignment: Qt.AlignVCenter
                    }

                    // Live Neural Engine Model / Setup Switcher Pill (v1.8.0)
                    Rectangle {
                        height: 22
                        implicitWidth: Math.min(240, llmPillRow.implicitWidth + 14)
                        Layout.preferredWidth: implicitWidth
                        radius: 4
                        color: root.llmDrawerOpen
                            ? "#1a2438"
                            : (root.llmOnline ? "#0f221b" : "#281912")
                        border.color: root.llmDrawerOpen
                            ? root.themeAccent
                            : (root.llmOnline ? "#2ea043" : "#f5a623")

                        RowLayout {
                            id: llmPillRow
                            anchors.centerIn: parent
                            spacing: 5

                            Rectangle {
                                width: 6
                                height: 6
                                radius: 3
                                color: root.llmOnline ? "#3fb950" : "#f5a623"
                            }

                            Text {
                                text: root.llmOnline
                                    ? (root.llmProvider + " // " + root.llmModel)
                                    : "SETUP LLM"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 9
                                font.bold: true
                                color: root.llmOnline ? "#3fb950" : "#f5a623"
                                elide: Text.ElideRight
                                Layout.maximumWidth: 210
                            }
                        }

                        MouseArea {
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                root.chipDrawerOpen = false;
                                root.llmDrawerOpen = !root.llmDrawerOpen;
                                if (root.llmDrawerOpen) {
                                    root.syncLlmDraftFromActive();
                                    root.refreshLlmStatus();
                                }
                            }
                        }
                    }

                    // Live Isolinear Chip Gallery Pill (v1.10.0)
                    Rectangle {
                        height: 22
                        implicitWidth: chipsPillLbl.implicitWidth + 14
                        Layout.preferredWidth: implicitWidth
                        radius: 4
                        color: root.chipDrawerOpen ? "#1a2438" : "#12151f"
                        border.color: root.chipDrawerOpen ? root.themeAccent : "#2a334a"

                        Text {
                            id: chipsPillLbl
                            anchors.centerIn: parent
                            text: "⬡ CHIPS"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 9
                            font.bold: true
                            color: root.chipDrawerOpen ? root.themeAccent : "#c9d1d9"
                        }

                        MouseArea {
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                root.llmDrawerOpen = false;
                                root.chipDrawerOpen = !root.chipDrawerOpen;
                                if (root.chipDrawerOpen) {
                                    root.refreshChipGallery(false);
                                }
                            }
                        }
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

                    // Spoken Voice Reply Toggle / Live Speaking Interrupt Pill (v1.4.0)
                    Rectangle {
                        height: 22
                        implicitWidth: voiceReplyText.implicitWidth + 14
                        Layout.preferredWidth: implicitWidth
                        radius: 4
                        color: root.voiceSpeaking
                            ? "#122a1b"
                            : (root.voiceReplyEnabled ? root.themeBorder : root.themeSurface)
                        border.color: root.voiceSpeaking
                            ? "#3fb950"
                            : (root.voiceReplyEnabled ? root.themeAccent : root.themeBorder)
                        Text {
                            id: voiceReplyText
                            anchors.centerIn: parent
                            text: root.voiceSpeaking
                                ? "■ SPEAKING"
                                : (root.voiceReplyEnabled ? "🔊 VOICE: ON" : "🔇 VOICE: OFF")
                            font.family: "JetBrains Mono"
                            font.pixelSize: 9
                            font.bold: true
                            color: root.voiceSpeaking
                                ? "#3fb950"
                                : (root.voiceReplyEnabled ? root.themeAccent : root.themeMuted)
                        }
                        MouseArea {
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                if (root.voiceSpeaking) {
                                    root.stopSpeech();
                                } else {
                                    root.voiceReplyEnabled = !root.voiceReplyEnabled;
                                }
                            }
                        }
                    }

                    // Hands-Free VAD Wake-Word Toggle Pill (v1.4.0)
                    Rectangle {
                        height: 22
                        implicitWidth: handsFreeText.implicitWidth + 14
                        Layout.preferredWidth: implicitWidth
                        radius: 4
                        color: root.handsFreeListening ? "#23193b" : root.themeSurface
                        border.color: root.handsFreeListening ? root.themePurple : root.themeBorder
                        Text {
                            id: handsFreeText
                            anchors.centerIn: parent
                            text: root.handsFreeListening ? "🎙 HANDS-FREE: ON" : "🎙 HANDS-FREE"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 9
                            font.bold: root.handsFreeListening
                            color: root.handsFreeListening ? root.themePurple : root.themeMuted
                        }
                        MouseArea {
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.toggleHandsFreeMode()
                        }
                    }

                    // Clear Thread Button
                    Rectangle {
                        visible: root.conversationTurns.length > 0 || root.currentPrompt.length > 0
                        height: 22
                        implicitWidth: clearThreadText.implicitWidth + 14
                        Layout.preferredWidth: implicitWidth
                        radius: 4
                        color: clearThreadMouse.containsMouse ? root.themeBorder : root.themeSurface
                        border.color: root.themeBorder
                        Text {
                            id: clearThreadText
                            anchors.centerIn: parent
                            text: "CLEAR"
                            font.family: "JetBrains Mono"
                            font.pixelSize: 9
                            font.bold: true
                            color: root.themeMuted
                        }
                        MouseArea {
                            id: clearThreadMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.clearThread()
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

                // --- 1b. Inline Neural Engine Model & Endpoint Switcher Drawer (v1.8.0) ---
                Rectangle {
                    visible: root.llmDrawerOpen
                    Layout.fillWidth: true
                    implicitHeight: llmDrawerCol.implicitHeight + 24
                    radius: 8
                    color: "#0e121c"
                    border.color: root.themeAccent
                    border.width: 1

                    ColumnLayout {
                        id: llmDrawerCol
                        anchors.fill: parent
                        anchors.margins: 12
                        spacing: 10

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8

                            Text {
                                text: "NEURAL ENGINE // LIVE PROVIDER & MODEL SWITCHER"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                font.bold: true
                                color: root.themeAccent
                            }

                            Item { Layout.fillWidth: true }

                            Text {
                                visible: root.llmStatusMessage.length > 0
                                text: root.llmStatusMessage
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                color: root.llmOnline ? "#3fb950" : "#f5a623"
                                elide: Text.ElideRight
                                Layout.maximumWidth: 380
                            }
                        }

                        // Provider Selector Pills
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            Text {
                                text: "PROVIDER:"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                color: "#8b949e"
                            }

                            Repeater {
                                model: ["ollama", "openai", "anthropic", "gemini"]
                                delegate: Rectangle {
                                    required property string modelData
                                    height: 24
                                    implicitWidth: provLbl.implicitWidth + 16
                                    radius: 4
                                    color: root.llmDraftProvider === modelData ? "#142736" : "#12151f"
                                    border.color: root.llmDraftProvider === modelData ? root.themeAccent : "#1c2132"
                                    Text {
                                        id: provLbl
                                        anchors.centerIn: parent
                                        text: modelData.toUpperCase()
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 10
                                        font.bold: root.llmDraftProvider === modelData
                                        color: root.llmDraftProvider === modelData ? root.themeAccent : "#8b949e"
                                    }
                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            root.llmDraftDirty = true;
                                            root.llmDraftProvider = modelData;
                                            root.llmDraftEndpoint = root.defaultEndpointForProvider(modelData);
                                            root.llmDraftModel = root.defaultModelForProvider(modelData);
                                            root.llmAvailableModels = [];
                                        }
                                    }
                                }
                            }

                            Item { Layout.fillWidth: true }

                            Rectangle {
                                height: 24
                                implicitWidth: probeBtnLbl.implicitWidth + 16
                                radius: 4
                                color: "#121a28"
                                border.color: "#00b4d8"
                                Text {
                                    id: probeBtnLbl
                                    anchors.centerIn: parent
                                    text: root.llmProbing ? "PROBING..." : "↻ PROBE MODELS"
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 10
                                    font.bold: true
                                    color: "#00e5ff"
                                }
                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    enabled: !root.llmProbing
                                    onClicked: root.probeDraftLlmModels()
                                }
                            }

                            Rectangle {
                                height: 24
                                implicitWidth: saveBtnLbl.implicitWidth + 16
                                radius: 4
                                color: "#122a1b"
                                border.color: "#3fb950"
                                Text {
                                    id: saveBtnLbl
                                    anchors.centerIn: parent
                                    text: "✓ SAVE & CONNECT"
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 10
                                    font.bold: true
                                    color: "#3fb950"
                                }
                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    enabled: !root.llmProbing
                                    onClicked: root.saveDraftLlmConfig()
                                }
                            }
                        }

                        // Endpoint + Model + Optional API Key Inputs
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8

                            TextField {
                                id: llmEndpointInput
                                Layout.fillWidth: true
                                Layout.preferredWidth: 280
                                text: root.llmDraftEndpoint
                                onTextEdited: { root.llmDraftDirty = true; root.llmDraftEndpoint = text; }
                                placeholderText: "http://127.0.0.1:11434"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 11
                                color: "#e6edf3"
                                placeholderTextColor: "#525c6b"
                                background: Rectangle {
                                    radius: 4
                                    color: "#080a10"
                                    border.color: llmEndpointInput.activeFocus ? root.themeAccent : "#1c2132"
                                }
                            }

                            TextField {
                                id: llmModelInput
                                Layout.fillWidth: true
                                Layout.preferredWidth: 220
                                text: root.llmDraftModel
                                onTextEdited: { root.llmDraftDirty = true; root.llmDraftModel = text; }
                                placeholderText: "gemma4:26b"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 11
                                color: "#e6edf3"
                                placeholderTextColor: "#525c6b"
                                background: Rectangle {
                                    radius: 4
                                    color: "#080a10"
                                    border.color: llmModelInput.activeFocus ? root.themeAccent : "#1c2132"
                                }
                            }

                            TextField {
                                id: llmKeyInput
                                visible: root.llmDraftProvider !== "ollama"
                                Layout.preferredWidth: 200
                                text: root.llmDraftApiKey
                                onTextEdited: { root.llmDraftDirty = true; root.llmDraftApiKey = text; }
                                echoMode: TextInput.Password
                                placeholderText: root.llmApiKeyConfigured ? "API key saved (leave blank to keep)" : "API Key (stored 0600)"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 11
                                color: "#e6edf3"
                                placeholderTextColor: "#525c6b"
                                background: Rectangle {
                                    radius: 4
                                    color: "#080a10"
                                    border.color: llmKeyInput.activeFocus ? root.themeAccent : "#1c2132"
                                }
                            }
                        }

                        // Discovered Live Model Chips (one-click select)
                        Flow {
                            visible: root.llmAvailableModels.length > 0
                            Layout.fillWidth: true
                            spacing: 6

                            Repeater {
                                model: root.llmAvailableModels.slice(0, 12)
                                delegate: Rectangle {
                                    required property string modelData
                                    height: 22
                                    implicitWidth: mChipTxt.implicitWidth + 14
                                    radius: 4
                                    color: root.llmDraftModel === modelData ? "#122a1b" : "#12151f"
                                    border.color: root.llmDraftModel === modelData ? "#3fb950" : "#1c2132"
                                    Text {
                                        id: mChipTxt
                                        anchors.centerIn: parent
                                        text: modelData
                                        font.family: "JetBrains Mono"
                                        font.pixelSize: 10
                                        color: root.llmDraftModel === modelData ? "#3fb950" : "#c9d1d9"
                                    }
                                    MouseArea {
                                        anchors.fill: parent
                                        cursorShape: Qt.PointingHandCursor
                                        onClicked: {
                                            root.llmDraftDirty = true;
                                            root.llmDraftModel = modelData;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // --- 1c. Inline Live Isolinear Chip Gallery Drawer (v1.10.0) ---
                Rectangle {
                    visible: root.chipDrawerOpen
                    Layout.fillWidth: true
                    Layout.preferredHeight: Math.min(340, chipGalleryCol.implicitHeight + 24)
                    radius: 8
                    color: "#0e121c"
                    border.color: root.themeAccent
                    border.width: 1
                    clip: true

                    ColumnLayout {
                        id: chipGalleryCol
                        anchors.fill: parent
                        anchors.margins: 12
                        spacing: 8

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8

                            Text {
                                text: "ISOLINEAR CHIPS // LIVE CAPABILITY GALLERY"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                font.bold: true
                                color: root.themeAccent
                            }

                            Item { Layout.fillWidth: true }

                            Text {
                                visible: root.chipGalleryStatus.length > 0
                                text: root.chipGalleryStatus
                                font.family: "JetBrains Mono"
                                font.pixelSize: 9
                                color: "#8b949e"
                                elide: Text.ElideRight
                                Layout.maximumWidth: 360
                            }
                        }

                        // Filter & Sync Controls Row
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6

                            TextField {
                                id: chipSearchInput
                                Layout.fillWidth: true
                                text: root.chipGalleryQuery
                                onTextEdited: root.chipGalleryQuery = text
                                onAccepted: root.refreshChipGallery(false)
                                placeholderText: "Filter chips (e.g. warp, disk, console, mcp_tool)..."
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                color: "#e6edf3"
                                placeholderTextColor: "#525c6b"
                                background: Rectangle {
                                    radius: 4
                                    color: "#080a10"
                                    border.color: chipSearchInput.activeFocus ? root.themeAccent : "#1c2132"
                                }
                            }

                            Rectangle {
                                height: 26
                                implicitWidth: chipRefreshLbl.implicitWidth + 14
                                radius: 4
                                color: "#121a28"
                                border.color: "#1c2132"
                                Text {
                                    id: chipRefreshLbl
                                    anchors.centerIn: parent
                                    text: root.chipGalleryLoading ? "..." : "↻ LOCAL"
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 9
                                    font.bold: true
                                    color: "#c9d1d9"
                                }
                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    enabled: !root.chipGalleryLoading
                                    onClicked: root.refreshChipGallery(false)
                                }
                            }

                            Rectangle {
                                height: 26
                                implicitWidth: chipSyncLbl.implicitWidth + 14
                                radius: 4
                                color: "#10242e"
                                border.color: root.themeAccent
                                Text {
                                    id: chipSyncLbl
                                    anchors.centerIn: parent
                                    text: "🌐 SYNC COMMUNITY"
                                    font.family: "JetBrains Mono"
                                    font.pixelSize: 9
                                    font.bold: true
                                    color: root.themeAccent
                                }
                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    enabled: !root.chipGalleryLoading
                                    onClicked: root.refreshChipGallery(true)
                                }
                            }
                        }

                        // Scrollable Gallery Cards
                        ListView {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 245
                            clip: true
                            spacing: 6
                            model: root.chipGalleryItems
                            delegate: Rectangle {
                                id: chipCard
                                required property var modelData
                                width: ListView.view.width
                                implicitHeight: chipCardRow.implicitHeight + 16
                                radius: 6
                                color: "#121726"
                                border.color: chipCard.modelData.installed ? "#234a34" : "#1f273c"

                                RowLayout {
                                    id: chipCardRow
                                    anchors.fill: parent
                                    anchors.margins: 8
                                    spacing: 10

                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 3

                                        RowLayout {
                                            Layout.fillWidth: true
                                            spacing: 6

                                            Text {
                                                text: String(chipCard.modelData.name || chipCard.modelData.id)
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 11
                                                font.bold: true
                                                color: "#e6edf3"
                                                elide: Text.ElideRight
                                            }

                                            Text {
                                                text: "v" + String(chipCard.modelData.version || "1.0.0")
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 9
                                                color: "#8b949e"
                                            }

                                            Rectangle {
                                                height: 16
                                                implicitWidth: kindTagTxt.implicitWidth + 10
                                                radius: 3
                                                color: "#0b0e17"
                                                border.color: root.chipKindColor(String(chipCard.modelData.kind || ""))
                                                Text {
                                                    id: kindTagTxt
                                                    anchors.centerIn: parent
                                                    text: String(chipCard.modelData.kind || "chip").toUpperCase()
                                                    font.family: "JetBrains Mono"
                                                    font.pixelSize: 8
                                                    font.bold: true
                                                    color: root.chipKindColor(String(chipCard.modelData.kind || ""))
                                                }
                                            }

                                            Rectangle {
                                                visible: Boolean(chipCard.modelData.installed)
                                                height: 16
                                                implicitWidth: instTagTxt.implicitWidth + 10
                                                radius: 3
                                                color: "#11291b"
                                                border.color: "#2ea043"
                                                Text {
                                                    id: instTagTxt
                                                    anchors.centerIn: parent
                                                    text: "INSTALLED"
                                                    font.family: "JetBrains Mono"
                                                    font.pixelSize: 8
                                                    font.bold: true
                                                    color: "#3fb950"
                                                }
                                            }

                                            Rectangle {
                                                visible: String(chipCard.modelData.kind || "") === "mcp_tool"
                                                height: 16
                                                implicitWidth: verTagTxt.implicitWidth + 10
                                                radius: 3
                                                color: chipCard.modelData.runtime_verified ? "#0e291d" : "#2b1d0c"
                                                border.color: chipCard.modelData.runtime_verified ? "#3fb950" : "#f5a623"
                                                Text {
                                                    id: verTagTxt
                                                    anchors.centerIn: parent
                                                    text: chipCard.modelData.runtime_verified ? "✓ VERIFIED" : "⚠ UNVERIFIED"
                                                    font.family: "JetBrains Mono"
                                                    font.pixelSize: 8
                                                    font.bold: true
                                                    color: chipCard.modelData.runtime_verified ? "#3fb950" : "#f5a623"
                                                }
                                            }

                                            Item { Layout.fillWidth: true }
                                        }

                                        Text {
                                            Layout.fillWidth: true
                                            text: String(chipCard.modelData.description || "")
                                            font.family: "Inter"
                                            font.pixelSize: 10
                                            color: "#9aa5b1"
                                            wrapMode: Text.WordWrap
                                            maximumLineCount: 2
                                            elide: Text.ElideRight
                                        }
                                    }

                                    // One-click Action Controls
                                    RowLayout {
                                        spacing: 5

                                        // Install or Activate button
                                        Rectangle {
                                            visible: !chipCard.modelData.installed
                                                || String(chipCard.modelData.kind || "") === "qml_panel"
                                                || String(chipCard.modelData.kind || "") === "screensaver"
                                                || String(chipCard.modelData.kind || "") === "theme"
                                            height: 24
                                            implicitWidth: instBtnTxt.implicitWidth + 14
                                            radius: 4
                                            color: chipCard.modelData.installed ? "#132436" : "#112a1c"
                                            border.color: chipCard.modelData.installed ? root.themeAccent : "#3fb950"
                                            Text {
                                                id: instBtnTxt
                                                anchors.centerIn: parent
                                                text: chipCard.modelData.installed ? "▶ ACTIVATE" : "↓ INSTALL"
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 9
                                                font.bold: true
                                                color: chipCard.modelData.installed ? root.themeAccent : "#3fb950"
                                            }
                                            MouseArea {
                                                anchors.fill: parent
                                                cursorShape: Qt.PointingHandCursor
                                                enabled: !root.chipActionBusy
                                                onClicked: root.runChipAction("--install", String(chipCard.modelData.source || chipCard.modelData.id), chipCard.modelData.installed ? "Activating" : "Installing")
                                            }
                                        }

                                        // Holodeck Verify button for installed mcp_tool chips
                                        Rectangle {
                                            visible: Boolean(chipCard.modelData.installed) && String(chipCard.modelData.kind || "") === "mcp_tool"
                                            height: 24
                                            implicitWidth: verBtnTxt.implicitWidth + 14
                                            radius: 4
                                            color: "#1b2814"
                                            border.color: "#3fb950"
                                            Text {
                                                id: verBtnTxt
                                                anchors.centerIn: parent
                                                text: chipCard.modelData.runtime_verified ? "↻ RE-VERIFY" : "✓ VERIFY"
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 9
                                                font.bold: true
                                                color: "#3fb950"
                                            }
                                            MouseArea {
                                                anchors.fill: parent
                                                cursorShape: Qt.PointingHandCursor
                                                enabled: !root.chipActionBusy
                                                onClicked: root.runChipAction("--verify", String(chipCard.modelData.id), "Verifying in Holodeck")
                                            }
                                        }

                                        // Remove button for installed chips
                                        Rectangle {
                                            visible: Boolean(chipCard.modelData.installed)
                                            height: 24
                                            implicitWidth: rmBtnTxt.implicitWidth + 12
                                            radius: 4
                                            color: "#2a1216"
                                            border.color: "#ff7b72"
                                            Text {
                                                id: rmBtnTxt
                                                anchors.centerIn: parent
                                                text: "✕"
                                                font.family: "JetBrains Mono"
                                                font.pixelSize: 9
                                                font.bold: true
                                                color: "#ff7b72"
                                            }
                                            MouseArea {
                                                anchors.fill: parent
                                                cursorShape: Qt.PointingHandCursor
                                                enabled: !root.chipActionBusy
                                                onClicked: root.runChipAction("--remove", String(chipCard.modelData.id), "Removing")
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // --- 1d. First-Boot Onboarding Banner when LLM Offline (v1.8.0) ---
                Rectangle {
                    visible: root.llmCheckedOnce && !root.llmOnline && !root.llmDrawerOpen && !root.chipDrawerOpen
                    Layout.fillWidth: true
                    implicitHeight: 40
                    radius: 6
                    color: "#22180b"
                    border.color: "#f5a623"

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        anchors.rightMargin: 10
                        spacing: 10

                        Text {
                            Layout.fillWidth: true
                            text: "⚠ NEURAL ENGINE OFFLINE (" + root.llmProvider + " @ " + root.llmEndpoint + ") — Connect Ollama, OpenAI, Anthropic, or Gemini for full autonomy."
                            font.family: "JetBrains Mono"
                            font.pixelSize: 10
                            color: "#f5a623"
                            elide: Text.ElideRight
                        }

                        Rectangle {
                            height: 24
                            implicitWidth: setupNowLbl.implicitWidth + 14
                            radius: 4
                            color: "#f5a623"
                            Text {
                                id: setupNowLbl
                                anchors.centerIn: parent
                                text: "CONNECT LLM"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                font.bold: true
                                color: "#0a0b10"
                            }
                            MouseArea {
                                anchors.fill: parent
                                cursorShape: Qt.PointingHandCursor
                                onClicked: {
                                    root.syncLlmDraftFromActive();
                                    root.llmDrawerOpen = true;
                                }
                            }
                        }
                    }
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
                            visible: root.currentPrompt.length === 0 && root.conversationTurns.length === 0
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
                                        "Pull up a live system schematic",
                                        "Change screensaver to orbital clock",
                                        "Switch to warm amber theme",
                                        "Turn down screen brightness",
                                        "Check system health & thermals",
                                        "Inspect Bluetooth devices",
                                        "Inspect network status & VPNs",
                                        "Scan Wi-Fi access points",
                                        "Show failed systemd units and logs",
                                        "Spin up a holodeck with python3 and jq",
                                        "Show Universal Memory audit timeline"
                                    ]

                                    Rectangle {
                                        height: 28
                                        width: chipText.implicitWidth + 20
                                        radius: 14
                                        color: chipMouse.containsMouse ? root.themeBorder : root.themeSurface
                                        border.color: chipMouse.containsMouse ? root.themeAccent : root.themeBorder

                                        Text {
                                            id: chipText
                                            anchors.centerIn: parent
                                            text: modelData
                                            font.family: "JetBrains Mono"
                                            font.pixelSize: 11
                                            color: chipMouse.containsMouse ? root.themeAccent : root.themeText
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

                        // Scrollable Prior Multi-Turn Conversation Thread (Phase 4)
                        Repeater {
                            model: root.conversationTurns

                            Rectangle {
                                Layout.fillWidth: true
                                implicitHeight: histTurnCol.implicitHeight + 16
                                radius: 6
                                color: Qt.rgba(root.themeSurface.r, root.themeSurface.g, root.themeSurface.b, 0.65)
                                border.color: root.themeBorder
                                border.width: 1

                                ColumnLayout {
                                    id: histTurnCol
                                    anchors.fill: parent
                                    anchors.margins: 8
                                    spacing: 6

                                    RowLayout {
                                        Layout.fillWidth: true
                                        spacing: 6
                                        Text {
                                            text: "❯ " + modelData.prompt
                                            font.family: "JetBrains Mono"
                                            font.pixelSize: 11
                                            font.bold: true
                                            color: root.themeAccent
                                            Layout.fillWidth: true
                                            wrapMode: Text.Wrap
                                        }
                                        Text {
                                            visible: modelData.toolCount > 0
                                            text: "[" + modelData.toolCount + " tool" + (modelData.toolCount === 1 ? "" : "s") + "]"
                                            font.family: "JetBrains Mono"
                                            font.pixelSize: 9
                                            color: root.themeMuted
                                        }
                                    }

                                    Text {
                                        visible: modelData.response && modelData.response.length > 0
                                        text: modelData.response
                                        textFormat: Text.MarkdownText
                                        font.family: "Inter"
                                        font.pixelSize: 11
                                        color: root.themeMuted
                                        Layout.fillWidth: true
                                        wrapMode: Text.Wrap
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
                    Layout.preferredHeight: 44
                    height: 44
                    radius: 8
                    color: root.themeSurface
                    border.color: inputField.activeFocus ? root.themeAccent : root.themeBorder
                    border.width: inputField.activeFocus ? 2 : 1

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.IBeamCursor
                        onClicked: inputField.forceActiveFocus()
                    }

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
                            color: root.themeAccent
                        }

                        TextInput {
                            id: inputField
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            verticalAlignment: TextInput.AlignVCenter
                            focus: true
                            selectByMouse: true
                            font.family: "JetBrains Mono"
                            font.pixelSize: 13
                            color: root.themeText
                            clip: true

                            Text {
                                text: "Ask Computer anything... (e.g. 'pull up a system schematic', 'change screensaver', 'undo that')"
                                font.family: "Inter"
                                font.pixelSize: 12
                                color: root.themeMuted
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
                                root.stopSpeech();
                                root.hudOpen = false;
                            }
                        }

                        // Live Cancel / Abort Button (visible while agent or proposal execution is running)
                        Rectangle {
                            visible: agentProc.running || applyProc.running
                            height: 28
                            implicitWidth: abortBtnText.implicitWidth + 18
                            Layout.preferredWidth: implicitWidth
                            radius: 6
                            color: abortMouse.containsMouse ? "#ff4b4b" : "#3a1418"
                            border.color: "#ff4b4b"
                            border.width: 1

                            Text {
                                id: abortBtnText
                                anchors.centerIn: parent
                                text: "■ ABORT"
                                font.family: "JetBrains Mono"
                                font.pixelSize: 10
                                font.bold: true
                                color: abortMouse.containsMouse ? "#0a0b10" : "#ff7b72"
                            }

                            MouseArea {
                                id: abortMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.abortExecution()
                            }
                        }

                        // Submit Button
                        Rectangle {
                            visible: !(agentProc.running || applyProc.running)
                            width: 32
                            height: 28
                            radius: 6
                            color: submitMouse.containsMouse ? root.themeAccent : root.themeBorder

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
