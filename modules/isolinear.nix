{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.isolinear;
in
{
  imports = [
    ./sensor-array
    ./holodeck
  ];

  options.isolinear = {
    enable = lib.mkEnableOption "ISOLinear Agentic Operating System";

    user = {
      name = lib.mkOption {
        type = lib.types.str;
        default = "iso";
        description = "Primary operator username.";
      };
      description = lib.mkOption {
        type = lib.types.str;
        default = "ISOLinear Operator";
        description = "Operator account description.";
      };
    };

    storage = {
      targetDisk = lib.mkOption {
        type = lib.types.str;
        default = "/dev/nvme0n1";
        description = "Primary physical block device for Disko installation.";
      };
      luksMapperName = lib.mkOption {
        type = lib.types.str;
        default = "cryptroot";
        description = "Device mapper name for the unlocked LUKS2 volume.";
      };
      persistPath = lib.mkOption {
        type = lib.types.str;
        default = "/persist";
        description = "Mountpoint for durable state subvolume.";
      };
      retentionDays = lib.mkOption {
        type = lib.types.int;
        default = 14;
        description = "Days to retain archived pre-wipe root subvolumes for forensics.";
      };
    };

    services = {
      sensor-array = {
        enable = lib.mkEnableOption "ISOLinear Sensor Array MCP Telemetry Daemon";
        package = lib.mkOption {
          type = lib.types.package;
          default = pkgs.sensor-array or (pkgs.callPackage ../pkgs/sensor-array { });
          description = "The sensor-array package to run.";
        };
        socketPath = lib.mkOption {
          type = lib.types.str;
          default = "%t/sensor-array.sock";
          description = "Unix domain socket path for ambient MCP JSON-RPC.";
        };
        logLevel = lib.mkOption {
          type = lib.types.enum [
            "trace"
            "debug"
            "info"
            "warn"
            "error"
          ];
          default = "info";
          description = "Daemon tracing log verbosity.";
        };
      };

      agent-bridge = {
        enable = lib.mkEnableOption "ISOLinear Agent Bridge Orchestrator";
        package = lib.mkOption {
          type = lib.types.package;
          default = pkgs.agent-bridge or (pkgs.callPackage ../pkgs/agent-bridge { });
          description = "The agent-bridge package to run.";
        };
        llm = {
          provider = lib.mkOption {
            type = lib.types.nullOr (
              lib.types.enum [
                "ollama"
                "openai"
                "anthropic"
                "gemini"
              ]
            );
            default = null;
            description = "Explicit LLM backend provider (null auto-detects from endpoint/API keys).";
          };
          endpoint = lib.mkOption {
            type = lib.types.str;
            default = "http://127.0.0.1:11434";
            description = "Ollama, OpenAI-compatible, Anthropic, or Gemini API base URL.";
          };
          model = lib.mkOption {
            type = lib.types.str;
            default = "qwen2.5-coder:latest";
            description = "Default generative model for multi-turn planning.";
          };
          heuristicFallback = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = "Whether to fall back to deterministic heuristics on LLM offline.";
          };
        };
        speech = {
          enable = lib.mkEnableOption "Push-to-talk speech recognition";
          package = lib.mkOption {
            type = lib.types.package;
            default = pkgs.whisper-cpp;
            description = "The whisper-cpp package for speech-to-text transcription.";
          };
          modelPath = lib.mkOption {
            type = lib.types.nullOr lib.types.path;
            default = null;
            description = "Path to default GGML model weights for whisper-cli. Defaults to ggml-base.en.bin when speech is enabled.";
          };
          recordDurationSecs = lib.mkOption {
            type = lib.types.int;
            default = 15;
            description = "Push-to-talk recording duration limit in seconds (toggle SUPER+C to stop early).";
          };
          wakeWord = lib.mkOption {
            type = lib.types.str;
            default = "computer";
            description = "Default wake-word prefix used in hands-free VAD voice mode (`isolinear-agent voice --listen`).";
          };
          ttsEnable = lib.mkEnableOption "Offline Ship's Computer voice synthesis (TTS)";
          ttsBackend = lib.mkOption {
            type = lib.types.enum [
              "espeak-ng"
              "piper"
            ];
            default = "espeak-ng";
            description = "Offline TTS engine to install (`espeak-ng` is lightweight and default; `piper` enables ONNX neural voices).";
          };
          ttsPackage = lib.mkOption {
            type = lib.types.package;
            default =
              if cfg.services.agent-bridge.speech.ttsBackend == "piper" then
                pkgs.piper-tts
              else
                pkgs.espeak-ng;
            description = "The offline TTS package to install when `speech.ttsEnable` is true.";
          };
          ttsModelPath = lib.mkOption {
            type = lib.types.nullOr lib.types.path;
            default = null;
            description = "Optional path to a Piper `.onnx` neural voice model file.";
          };
          ttsAutoSpeak = lib.mkOption {
            type = lib.types.bool;
            default = false;
            description = "Whether spoken responses start enabled by default in the Ambient HUD.";
          };
        };
      };
    };

    programs = {
      holodeck = {
        enable = lib.mkEnableOption "ISOLinear Holodeck Execution Engine";
        package = lib.mkOption {
          type = lib.types.package;
          default = pkgs.holodeck or (pkgs.callPackage ../pkgs/holodeck { });
          description = "The holodeck package to install.";
        };
        profiles = lib.mkOption {
          type = lib.types.attrsOf (
            lib.types.submodule {
              options = {
                network = lib.mkOption {
                  type = lib.types.bool;
                  default = false;
                  description = "Enable outbound network connectivity.";
                };
                timeoutSecs = lib.mkOption {
                  type = lib.types.int;
                  default = 120;
                  description = "Maximum execution timeout in seconds.";
                };
                allowedDirectories = lib.mkOption {
                  type = lib.types.listOf lib.types.str;
                  default = [ ];
                  description = "Explicitly allowlisted workspace paths for this profile.";
                };
              };
            }
          );
          default = { };
          description = "Declarative Bubblewrap execution profiles written to /etc/holodeck/profiles.json.";
        };
      };
    };
  };

  config = lib.mkIf cfg.enable (
    let
      speechCfg = cfg.services.agent-bridge.speech;
      llmCfg = cfg.services.agent-bridge.llm;
      defaultModel = pkgs.fetchurl {
        name = "ggml-base.en.bin";
        url = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin";
        hash = "sha256-oDd5yG3zMjB19eeWyyzlAp8A7Ihp7uP9+4l6/jbG0AI=";
      };
      effectiveModel =
        if speechCfg.modelPath != null then
          speechCfg.modelPath
        else if speechCfg.enable then
          defaultModel
        else
          null;
    in
    {
      services.sensor-array = {
        enable = lib.mkDefault cfg.services.sensor-array.enable;
        package = lib.mkDefault cfg.services.sensor-array.package;
        socketPath = lib.mkDefault cfg.services.sensor-array.socketPath;
        logLevel = lib.mkDefault cfg.services.sensor-array.logLevel;
      };

      programs.holodeck = {
        enable = lib.mkDefault cfg.programs.holodeck.enable;
        package = lib.mkDefault cfg.programs.holodeck.package;
      };

      environment.etc."holodeck/profiles.json" = lib.mkIf (cfg.programs.holodeck.profiles != { }) {
        text = builtins.toJSON cfg.programs.holodeck.profiles;
        mode = "0644";
      };

      environment.sessionVariables = {
        ISOLINEAR_LLM_URL = llmCfg.endpoint;
        ISOLINEAR_LLM_MODEL = llmCfg.model;
        ISOLINEAR_HEURISTIC_FALLBACK = if llmCfg.heuristicFallback then "1" else "0";
        ISOLINEAR_VOICE_DURATION_SECS = toString speechCfg.recordDurationSecs;
        ISOLINEAR_WAKE_WORD = speechCfg.wakeWord;
        ISOLINEAR_TTS_AUTO_SPEAK = if speechCfg.ttsAutoSpeak then "1" else "0";
      }
      // lib.optionalAttrs (llmCfg.provider != null) {
        ISOLINEAR_LLM_PROVIDER = llmCfg.provider;
      }
      // lib.optionalAttrs (effectiveModel != null) {
        ISOLINEAR_WHISPER_MODEL = toString effectiveModel;
      }
      // lib.optionalAttrs (speechCfg.ttsModelPath != null) {
        ISOLINEAR_TTS_MODEL = toString speechCfg.ttsModelPath;
      };

      # Ship starter Isolinear Chips into /etc/isolinear/chips so every host
      # can discover and install them immediately via `isolinear-chip` or MCP.
      environment.etc."isolinear/chips".source = ../chips;

      environment.etc."isolinear/models/ggml-base.en.bin" = lib.mkIf (effectiveModel != null) {
        source = effectiveModel;
      };

      environment.systemPackages =
        [ pkgs.python3 ]
        ++ lib.optional cfg.programs.holodeck.enable cfg.programs.holodeck.package
        ++ lib.optional cfg.services.sensor-array.enable cfg.services.sensor-array.package
        ++ lib.optional cfg.services.agent-bridge.enable cfg.services.agent-bridge.package
        ++ lib.optional (cfg.services.agent-bridge.enable && speechCfg.enable) speechCfg.package
        ++ lib.optional (cfg.services.agent-bridge.enable && speechCfg.ttsEnable) speechCfg.ttsPackage;
    }
  );
}
