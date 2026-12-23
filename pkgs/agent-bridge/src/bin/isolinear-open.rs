//! `isolinear-open`: XDG MIME Smart Intent Opener binary (Phase 3).
//!
//! Invoked by desktop file associations (`isolinear-open.desktop`) or directly
//! from the terminal to classify files, isolate untrusted downloads inside the
//! Holodeck Bubblewrap workbench, launch native or on-demand `nix run` handlers,
//! and optionally stage permanent declarative capability promotions.

#![forbid(unsafe_code)]
#![deny(clippy::all)]
#![deny(clippy::pedantic)]
#![deny(clippy::nursery)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::expect_used)]
#![deny(clippy::panic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::missing_errors_doc)]

use agent_bridge::opener::{execute_intent_open, OpenOptions, SandboxPolicy};
use clap::Parser;
use std::io::Write;

#[derive(Parser, Debug)]
#[allow(clippy::struct_excessive_bools)]
#[command(name = "isolinear-open", author, version)]
#[command(about = "ISOLinear Smart Intent Opener & On-Demand Capability Engine")]
struct Cli {
    /// Target file path or `file://` URI to inspect or open.
    target: String,

    /// Resolve and display the opening plan without executing any handler or sandbox.
    #[arg(long)]
    dry_run: bool,

    /// Force Holodeck Bubblewrap isolation even for trusted directories.
    #[arg(long)]
    sandbox: bool,

    /// Explicitly trust an untrusted download path and launch directly outside the sandbox.
    #[arg(long, conflicts_with = "sandbox")]
    trust: bool,

    /// Stage a reversible NixOS promotion proposal to install the resolved package permanently.
    #[arg(long)]
    promote: bool,

    /// Materialize a live interactive Data Inspector QML panel on the Wayland Dynamic Canvas.
    #[arg(long)]
    canvas: bool,

    /// Pin the generated Data Inspector panel alongside existing pinned panels (used with `--canvas`).
    #[arg(long)]
    pin: bool,

    /// Output structured JSON instead of formatted markdown.
    #[arg(long)]
    json: bool,
}

fn safe_println(s: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{s}");
    let _ = stdout.flush();
}

fn safe_eprintln(s: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{s}");
    let _ = stderr.flush();
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let sandbox_policy = if cli.sandbox {
        SandboxPolicy::ForceSandbox
    } else if cli.trust {
        SandboxPolicy::TrustDirect
    } else {
        SandboxPolicy::Auto
    };
    let opts = OpenOptions {
        target: cli.target,
        dry_run: cli.dry_run,
        sandbox_policy,
        promote_permanent: cli.promote,
        render_canvas: cli.canvas,
        pin_canvas: cli.pin,
    };

    match execute_intent_open(&opts).await {
        Ok(outcome) => {
            if cli.json {
                match serde_json::to_string_pretty(&outcome) {
                    Ok(s) => safe_println(&s),
                    Err(e) => {
                        safe_eprintln(&format!("Serialization error: {e}"));
                        std::process::exit(1);
                    }
                }
            } else {
                safe_println(&outcome.markdown_summary);
            }
        }
        Err(e) => {
            safe_eprintln(&format!("isolinear-open error: {e}"));
            std::process::exit(1);
        }
    }
}
