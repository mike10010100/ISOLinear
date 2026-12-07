#![deny(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    missing_docs,
    rust_2018_idioms
)]
#![forbid(unsafe_code)]
#![allow(clippy::missing_errors_doc)]

//! Entry point for the `holodeck` command-line utility.

use clap::{Args, Parser, Subcommand};
use holodeck::error::Result;
use holodeck::sandbox::{run_sandbox, ResourceLimits, SandboxConfig, DEFAULT_MAX_OUTPUT_BYTES};
use holodeck::simulation::{simulate_vm, VmTestConfig};
use holodeck::synth::{run_synthesized_sandbox, SynthConfig};
use std::collections::HashMap;
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;

/// Command line arguments for `holodeck`.
#[derive(Parser, Debug)]
#[command(
    name = "holodeck",
    about = "Agent Execution Engine & MicroVM Simulation Harness for ISOLinear",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Execute an ephemeral, sandboxed command via Bubblewrap.
    Run(RunArgs),

    /// Synthesize an ephemeral Nix environment (`shell.nix`) and execute inside a Bubblewrap sandbox.
    Synthesize(SynthesizeArgs),

    /// Simulate and validate a NixOS system configuration inside a headless `MicroVM`.
    TestVm(TestVmArgs),
}

/// Arguments for `holodeck run`.
#[derive(Args, Debug)]
pub struct RunArgs {
    /// Declarative profile name defined in /etc/holodeck/profiles.json.
    #[arg(long, value_name = "NAME")]
    pub profile: Option<String>,

    /// Host directory mounted read-write as `/workspace`. If omitted, an ephemeral
    /// directory is allocated on tmpfs and deleted on exit.
    #[arg(short, long, value_name = "DIR", conflicts_with = "worktree")]
    pub workspace: Option<PathBuf>,

    /// Host Git repository from which to allocate a throwaway, isolated Git worktree
    /// as the `/workspace`. Automatically cleaned up upon exit.
    #[arg(long, value_name = "REPO_DIR", conflicts_with = "workspace")]
    pub worktree: Option<PathBuf>,

    /// Git commit, branch, or tag to checkout for the ephemeral worktree (default: "HEAD").
    #[arg(long, value_name = "REF", requires = "worktree")]
    pub worktree_ref: Option<String>,

    /// Capture and emit git diff of changes made inside the ephemeral worktree.
    #[arg(long, requires = "worktree")]
    pub worktree_diff: bool,

    /// Grant outbound network connectivity (disabled by default for zero data exfiltration).
    #[arg(short, long)]
    pub network: bool,

    /// Environment variables to forward into the sandbox in KEY=VALUE format.
    #[arg(short, long, value_name = "KEY=VALUE")]
    pub env: Vec<String>,

    /// Emit structured JSON output containing exit code, stdout, stderr, and duration.
    #[arg(long)]
    pub json: bool,

    /// Maximum seconds to wait before terminating the sandbox execution (default: 120).
    #[arg(short, long, default_value_t = 120, value_name = "SECS")]
    pub timeout: u64,

    /// Optional virtual memory limit in MiB enforced inside the sandbox (`ulimit -v`).
    #[arg(long, value_name = "MB")]
    pub max_memory_mb: Option<u64>,

    /// Optional CPU time limit in seconds enforced inside the sandbox (`ulimit -t`).
    #[arg(long, value_name = "SECS")]
    pub max_cpu_secs: Option<u64>,

    /// Optional max process/thread limit enforced inside the sandbox (`ulimit -u`).
    #[arg(long, value_name = "COUNT")]
    pub max_pids: Option<u64>,

    /// Maximum captured bytes per stdout/stderr stream (default: 1048576).
    #[arg(long, default_value_t = DEFAULT_MAX_OUTPUT_BYTES, value_name = "BYTES")]
    pub max_output_bytes: usize,

    /// Command and arguments to execute inside the sandbox.
    #[arg(trailing_var_arg = true, value_name = "COMMAND")]
    pub command: Vec<String>,
}

/// Arguments for `holodeck synthesize`.
#[derive(Args, Debug)]
pub struct SynthesizeArgs {
    /// Nixpkgs package attribute names to provision (comma-separated or repeated `--packages`).
    #[arg(
        short,
        long,
        value_delimiter = ',',
        required = true,
        value_name = "PKG"
    )]
    pub packages: Vec<String>,

    /// Optional host workspace directory mounted at `/workspace`.
    #[arg(short, long, value_name = "DIR")]
    pub workspace: Option<PathBuf>,

    /// Persist the synthesized `shell.nix` into `--workspace` on the host.
    #[arg(long, requires = "workspace")]
    pub save: bool,

    /// Grant outbound network connectivity (disabled by default).
    #[arg(short, long)]
    pub network: bool,

    /// Maximum seconds to wait before terminating the sandbox execution (default: 120).
    #[arg(short, long, default_value_t = 120, value_name = "SECS")]
    pub timeout: u64,

    /// Optional nixpkgs flake reference for flake-pinned `nix print-dev-env` synthesis.
    #[arg(long, value_name = "FLAKE_REF")]
    pub flake_ref: Option<String>,

    /// Emit structured JSON output containing synthesized `shell.nix`, resolved paths, and sandbox output.
    #[arg(long)]
    pub json: bool,

    /// Command and arguments to execute inside the synthesized environment.
    #[arg(trailing_var_arg = true, value_name = "COMMAND")]
    pub command: Vec<String>,
}

/// Arguments for `holodeck test-vm`.
#[derive(Args, Debug)]
pub struct TestVmArgs {
    /// Nix Flake attribute reference to test (default: `.#vm`).
    #[arg(short, long, default_value = ".#vm", value_name = "FLAKE_REF")]
    pub flake: String,

    /// Maximum seconds to wait for systemd boot completion.
    #[arg(short, long, default_value_t = 60, value_name = "SECS")]
    pub timeout: u64,

    /// Emit structured JSON test summary.
    #[arg(long)]
    pub json: bool,
}

use std::io::Write;

fn safe_print(s: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(s.as_bytes());
    let _ = stdout.flush();
}

fn safe_println(s: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{s}");
    let _ = stdout.flush();
}

fn safe_eprint(s: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_all(s.as_bytes());
    let _ = stderr.flush();
}

fn safe_eprintln(s: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{s}");
    let _ = stderr.flush();
}

#[tokio::main]
#[allow(clippy::too_many_lines)]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();

    match cli.command {
        Commands::Run(args) => {
            let (profile_network, profile_timeout, profile_rw_binds) =
                if let Some(ref profile_name) = args.profile {
                    let prof = holodeck::sandbox::load_profile(profile_name)?;
                    let binds: Vec<(PathBuf, PathBuf)> = prof
                        .allowed_directories
                        .iter()
                        .map(|d| (PathBuf::from(d), PathBuf::from(d)))
                        .collect();
                    (prof.network, prof.timeout_secs, binds)
                } else {
                    (false, 120, Vec::new())
                };

            let mut env_map = HashMap::new();
            for item in args.env {
                if let Some((k, v)) = item.split_once('=') {
                    holodeck::sandbox::validate_env_key(k)?;
                    env_map.insert(k.to_string(), v.to_string());
                } else {
                    return Err(holodeck::error::HolodeckError::InvalidConfig(format!(
                        "Malformed --env argument '{item}': expected KEY=VALUE"
                    )));
                }
            }

            let network = args.network || profile_network;
            let timeout_secs = if args.timeout == 120 {
                profile_timeout
            } else {
                args.timeout
            };

            let worktree_cfg = if let Some(repo_path) = args.worktree {
                Some(holodeck::worktree::GitWorktreeConfig {
                    repo_path,
                    commit_ish: args.worktree_ref,
                    capture_diff: args.worktree_diff || args.json,
                })
            } else {
                None
            };

            let config = SandboxConfig {
                workspace: args.workspace,
                worktree: worktree_cfg,
                network,
                allow_wayland: false,
                env: env_map,
                ro_binds: Vec::new(),
                rw_binds: profile_rw_binds,
                command: args.command,
                timeout_secs,
                limits: ResourceLimits {
                    max_output_bytes: args.max_output_bytes,
                    max_memory_mb: args.max_memory_mb,
                    max_cpu_secs: args.max_cpu_secs,
                    max_pids: args.max_pids,
                },
            };

            let output = run_sandbox(config).await?;

            if args.json {
                safe_println(&serde_json::to_string_pretty(&output)?);
            } else {
                safe_print(&output.stdout);
                safe_eprint(&output.stderr);
                if let Some(ref diff) = output.worktree_diff {
                    safe_println("\n--- Ephemeral Worktree Diff ---");
                    safe_println(diff);
                }
            }

            std::process::exit(output.exit_code);
        }
        Commands::Synthesize(args) => {
            let config = SynthConfig {
                packages: args.packages,
                command: args.command,
                workspace: args.workspace,
                persist_shell_nix: args.save,
                network: args.network,
                timeout_secs: args.timeout,
                flake_ref: args.flake_ref,
                limits: ResourceLimits::default(),
            };

            let result = run_synthesized_sandbox(config).await?;

            if args.json {
                safe_println(&serde_json::to_string_pretty(&result)?);
            } else {
                safe_print(&result.sandbox_output.stdout);
                safe_eprint(&result.sandbox_output.stderr);
                safe_println("\n--- Synthesized shell.nix ---");
                safe_print(&result.shell_nix);
                if let Some(ref saved) = result.persisted_path {
                    safe_println(&format!("\nSaved shell.nix to: {saved}"));
                }
            }

            std::process::exit(result.sandbox_output.exit_code);
        }
        Commands::TestVm(args) => {
            let config = VmTestConfig {
                flake_ref: args.flake,
                timeout_secs: args.timeout,
            };

            let result = simulate_vm(config).await?;

            if args.json {
                safe_println(&serde_json::to_string_pretty(&result)?);
            } else {
                safe_println(&result.summary);
                if !result.passed {
                    safe_eprintln(&format!(
                        "\n--- Console Log Excerpt ---\n{}",
                        result.log_excerpt
                    ));
                }
            }

            if !result.passed {
                std::process::exit(1);
            }
        }
    }

    Ok(())
}
