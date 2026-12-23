//! Smart Intent Opener Executor (`agent-bridge::opener`, Phase 3).
//!
//! Resolves file MIME types via `isolinear_core::opener::resolve_open_plan`,
//! runs untrusted downloads inside an isolated Bubblewrap Holodeck container,
//! launches trusted files via native apps or binary-cached `nix run nixpkgs#<pkg>`,
//! and optionally stages a reversible declarative Nix promotion proposal.

use crate::error::{AgentError, Result};
use crate::proposal::{now_epoch_secs, PendingProposal, ProposalStore};
use isolinear_core::opener::{resolve_open_plan, OpenPlan};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Isolation policy applied by the Smart Intent Opener.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SandboxPolicy {
    /// Automatically isolate untrusted downloads (`~/Downloads`, `/tmp`), launch trusted files directly.
    #[default]
    Auto,
    /// Always run inside a Bubblewrap Holodeck container regardless of file location.
    ForceSandbox,
    /// Explicitly trust the file path and launch outside Holodeck.
    TrustDirect,
}

/// Execution options for `execute_intent_open`.
#[derive(Debug, Clone, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct OpenOptions {
    /// Raw file path or `file://` URI.
    pub target: String,
    /// Only compute and return the capability plan without executing anything.
    pub dry_run: bool,
    /// Isolation policy controlling whether Holodeck sandboxing is enforced.
    pub sandbox_policy: SandboxPolicy,
    /// Stage a reversible `PendingProposal` to permanently install the resolved Nix package.
    pub promote_permanent: bool,
    /// Render a live interactive Data Inspector QML panel on the Dynamic Canvas instead of spawning an external binary.
    pub render_canvas: bool,
    /// Pin the generated Data Inspector panel in the multi-panel dock (when `render_canvas` is true).
    pub pin_canvas: bool,
}

/// Structured result returned by `execute_intent_open`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenExecutionOutcome {
    /// Resolved capability and launch plan.
    pub plan: OpenPlan,
    /// Whether execution actually occurred (`false` when `dry_run` is true).
    pub executed: bool,
    /// Execution mode taken (`"dry_run"`, `"holodeck_sandbox"`, `"spawned_native"`, `"spawned_nix_run"`).
    pub execution_mode: String,
    /// Sandbox inspection preview output when run inside Holodeck.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox_preview: Option<String>,
    /// Staged permanent-promotion proposal ID, if `promote_permanent` was requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub promoted_proposal_id: Option<String>,
    /// Human-readable markdown summary for HUD/CLI output.
    pub markdown_summary: String,
}

/// Executes the Smart Intent Opener pipeline for a file path or `file://` URI.
#[allow(clippy::too_many_lines)]
pub async fn execute_intent_open(opts: &OpenOptions) -> Result<OpenExecutionOutcome> {
    let force_sandbox = matches!(opts.sandbox_policy, SandboxPolicy::ForceSandbox);
    let trust_override = matches!(opts.sandbox_policy, SandboxPolicy::TrustDirect);
    let plan = resolve_open_plan(&opts.target, force_sandbox, trust_override)
        .map_err(|e| AgentError::InvalidRequest(e.to_string()))?;

    let promoted_proposal_id = if opts.promote_permanent {
        let flake_target = std::env::var("ISOLINEAR_FLAKE_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Bare Metal (/etc/nixos)".to_string());
        let prop_id = format!("prop-promote-pkg-{}", plan.nixpkgs_package);
        let prop = PendingProposal {
            id: prop_id.clone(),
            category: "system_proposal".to_string(),
            title: format!(
                "Promote Capability: {} ({})",
                plan.nixpkgs_package, plan.file_type.mime_type
            ),
            summary: format!(
                "Add binary-cached Nix package `{}` permanently so `{}` files open natively without on-demand resolution.",
                plan.nixpkgs_package, plan.file_type.mime_type
            ),
            diff: plan.promotion_nix_snippet.clone(),
            status: "verified".to_string(),
            action: "apply_system_change".to_string(),
            action_label: format!("Install {} Permanently", plan.nixpkgs_package),
            target: flake_target,
            created_at: now_epoch_secs(),
        };
        let _ = ProposalStore::new().save(&prop);
        Some(prop_id)
    } else {
        None
    };

    if opts.dry_run {
        let markdown_summary =
            format_summary(&plan, "dry_run", None, promoted_proposal_id.as_deref());
        return Ok(OpenExecutionOutcome {
            plan,
            executed: false,
            execution_mode: "dry_run".to_string(),
            sandbox_preview: None,
            promoted_proposal_id,
            markdown_summary,
        });
    }

    if opts.render_canvas {
        let mcp = crate::mcp_client::McpClient::new();
        if mcp.is_available() {
            let canvas_out = mcp
                .call_tool(
                    "canvas_open_file",
                    serde_json::json!({
                        "path": plan.resolved_path,
                        "pin": opts.pin_canvas,
                    }),
                )
                .await;
            if let Ok(val) = canvas_out {
                let summary_str = val
                    .get("summary")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("Interactive Data Inspector panel materialized on Dynamic Canvas.");
                let preview = serde_json::to_string_pretty(&val).ok();
                let markdown_summary = format_summary(
                    &plan,
                    "dynamic_canvas",
                    Some(summary_str),
                    promoted_proposal_id.as_deref(),
                );
                return Ok(OpenExecutionOutcome {
                    plan,
                    executed: true,
                    execution_mode: "dynamic_canvas".to_string(),
                    sandbox_preview: preview,
                    promoted_proposal_id,
                    markdown_summary,
                });
            }
        }
        // Offline daemon fallback: return pure-Rust structured inspection preview cleanly
        let inspected = isolinear_core::opener::inspect_structured_file(&plan.resolved_path)
            .map_err(|e| AgentError::InvalidRequest(e.to_string()))?;
        let preview = serde_json::to_string_pretty(&inspected).ok();
        let summary_str = inspected
            .get("summary")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Structured file inspection complete (sensor-array daemon offline).");
        let markdown_summary = format_summary(
            &plan,
            "structured_inspect_offline",
            Some(summary_str),
            promoted_proposal_id.as_deref(),
        );
        return Ok(OpenExecutionOutcome {
            plan,
            executed: true,
            execution_mode: "structured_inspect_offline".to_string(),
            sandbox_preview: preview,
            promoted_proposal_id,
            markdown_summary,
        });
    }

    if plan.strategy.starts_with("holodeck_sandboxed") {
        let host_file = PathBuf::from(&plan.resolved_path);
        let safe_name = sanitize_sandbox_filename(&host_file);
        let sandbox_dest_str = format!("/workspace/{safe_name}");
        let sandbox_dest = PathBuf::from(&sandbox_dest_str);

        // In a live Wayland desktop session, launch installed GUI viewers inside an isolated
        // Wayland-forwarded Holodeck sandbox (zero network, zero credentials, read-only single file).
        if has_live_wayland_socket() && !plan.terminal_ui && plan.handler_installed {
            let gui_cfg = holodeck::SandboxConfig {
                workspace: None,
                worktree: None,
                network: false,
                allow_wayland: true,
                env: std::collections::HashMap::new(),
                ro_binds: vec![(host_file.clone(), sandbox_dest.clone())],
                rw_binds: Vec::new(),
                command: vec![plan.handler_binary.clone(), sandbox_dest_str],
                timeout_secs: 3600,
                limits: holodeck::ResourceLimits::default(),
            };
            if let Ok(pid) = holodeck::spawn_sandbox_detached(gui_cfg) {
                let note = format!(
                    "Opened `{safe_name}` via `{}` inside Wayland-isolated Holodeck (pid {pid}, offline, no host credentials).",
                    plan.handler_binary
                );
                notify_desktop_best_effort("ISOLinear Holodeck", &note);
                let markdown_summary = format_summary(
                    &plan,
                    "holodeck_wayland_gui",
                    Some(&note),
                    promoted_proposal_id.as_deref(),
                );
                return Ok(OpenExecutionOutcome {
                    plan,
                    executed: true,
                    execution_mode: "holodeck_wayland_gui".to_string(),
                    sandbox_preview: Some(note),
                    promoted_proposal_id,
                    markdown_summary,
                });
            }
        }

        let sandbox_cfg = holodeck::SandboxConfig {
            workspace: None,
            worktree: None,
            network: false,
            allow_wayland: false,
            env: std::collections::HashMap::new(),
            ro_binds: vec![(host_file, sandbox_dest)],
            rw_binds: Vec::new(),
            command: plan.sandbox_inspect_command.clone(),
            timeout_secs: 30,
            limits: holodeck::ResourceLimits {
                max_output_bytes: 65_536,
                max_memory_mb: Some(512),
                max_cpu_secs: Some(15),
                max_pids: Some(64),
            },
        };

        let out = holodeck::run_sandbox(sandbox_cfg).await.map_err(|e| {
            AgentError::InvalidRequest(format!("Holodeck sandbox preview failed: {e}"))
        })?;

        let preview = if out.stdout.trim().is_empty() {
            out.stderr.trim().to_string()
        } else {
            out.stdout.trim().to_string()
        };
        let preview_opt = if preview.is_empty() {
            None
        } else {
            Some(preview)
        };
        if has_live_wayland_socket() {
            let body = promoted_proposal_id.as_ref().map_or_else(
                || format!("Sandboxed preview ready for `{safe_name}` (use --trust to open directly)."),
                |pid| {
                    format!(
                        "Sandboxed preview ready for `{safe_name}`. Promotion `{pid}` staged — say \"Computer, engage\" to install `{}` permanently.",
                        plan.nixpkgs_package
                    )
                },
            );
            notify_desktop_best_effort("ISOLinear Intent Opener", &body);
        }
        let markdown_summary = format_summary(
            &plan,
            "holodeck_sandbox",
            preview_opt.as_deref(),
            promoted_proposal_id.as_deref(),
        );
        return Ok(OpenExecutionOutcome {
            plan,
            executed: true,
            execution_mode: "holodeck_sandbox".to_string(),
            sandbox_preview: preview_opt,
            promoted_proposal_id,
            markdown_summary,
        });
    }

    // Trusted native or on-demand `nix run` execution
    let (bin, args) = plan.launch_command.split_first().ok_or_else(|| {
        AgentError::InvalidRequest(
            "Resolved open plan contains an empty launch command".to_string(),
        )
    })?;

    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let _child = cmd.spawn().map_err(|e| {
        AgentError::InvalidRequest(format!("Failed to launch handler `{bin}`: {e}"))
    })?;

    let mode = if plan.handler_installed {
        "spawned_native"
    } else {
        "spawned_nix_run"
    };
    let markdown_summary = format_summary(&plan, mode, None, promoted_proposal_id.as_deref());

    Ok(OpenExecutionOutcome {
        plan,
        executed: true,
        execution_mode: mode.to_string(),
        sandbox_preview: None,
        promoted_proposal_id,
        markdown_summary,
    })
}

fn has_live_wayland_socket() -> bool {
    let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") else {
        return false;
    };
    let Ok(display) = std::env::var("WAYLAND_DISPLAY") else {
        return false;
    };
    let display = display.trim();
    if display.is_empty() || display.contains('/') || display.contains("..") {
        return false;
    }
    PathBuf::from(runtime_dir).join(display).exists()
}

fn notify_desktop_best_effort(summary: &str, body: &str) {
    let _ = std::process::Command::new("notify-send")
        .args(["-a", "ISOLinear", summary, body])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

fn sanitize_sandbox_filename(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("payload")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn format_summary(
    plan: &OpenPlan,
    mode: &str,
    preview: Option<&str>,
    promoted_id: Option<&str>,
) -> String {
    let mut lines = vec![
        format!("### Smart Intent Opener: `{}`", mode.to_uppercase()),
        String::new(),
        format!("* **File**: `{}`", plan.resolved_path),
        format!(
            "* **Detected Type**: `{}` (`{}` via `{}`)",
            plan.file_type.mime_type, plan.file_type.category, plan.file_type.detection_source
        ),
        format!(
            "* **Strategy**: `{}` (untrusted download: `{}`, handler `{}` installed: `{}`)",
            plan.strategy, plan.untrusted_download, plan.handler_binary, plan.handler_installed
        ),
        format!(
            "* **Nixpkgs Capability**: `nixpkgs#{}`",
            plan.nixpkgs_package
        ),
        format!("* **Launch Command**: `{}`", plan.launch_command.join(" ")),
    ];

    if let Some(p) = preview {
        lines.push(format!(
            "\n**Holodeck Isolated Preview**:\n```text\n{p}\n```"
        ));
    }
    if let Some(pid) = promoted_id {
        lines.push(format!(
            "\n* **Permanent Promotion Staged**: `{pid}` — say *\"Computer, engage\"* to install `{}` permanently.",
            plan.nixpkgs_package
        ));
    }

    lines.join("\n")
}
