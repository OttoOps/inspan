use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use serde_json::{Value, json};

use inspan::agent_github;
use inspan::app::App;
use inspan::capabilities::Tagger;
use inspan::catalog::Catalog;
use inspan::clock::{Clock, SystemClock, iso, local_datetime, parse_ts};
use inspan::config::{self, Config, RemoteMode};
use inspan::config_edit::{self, Document, Draft, Edit};
use inspan::github_app::{self, GithubApp, Route};
use inspan::pairing;
use inspan::release::{self, Version};
use inspan::slots::{self, Caps, Enabled, Folders, Inputs, Resolved};
use inspan::store::Store;
use inspan::t3_http::HttpT3;
use inspan::tailscale::{self, ExposeOptions, TailscaleCli};
use inspan::usage::T3Usage;
use inspan::wf_slots::Reported;
use inspan::{
    agent_link, bench, connect, doctor, editor, field, migrate, platform, server, setup, skills, steps, upgrade,
    watcher,
};

#[derive(Parser)]
#[command(
    name = "inspan",
    version,
    about = "Code Mode MCP server for T3 Code: two tools, search and execute",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(clap::Args, Clone)]
struct StateArgs {
    #[arg(long, env = "INSPAN_STATE_DIR")]
    state_dir: Option<PathBuf>,
}

#[derive(clap::Args, Clone)]
struct PortArgs {
    #[arg(long, env = "INSPAN_PORT", default_value_t = upgrade::DEFAULT_PORT)]
    port: u16,
}

#[derive(Subcommand)]
enum ComponentWorker {
    Prepare {
        #[command(flatten)]
        state: StateArgs,
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        active: bool,
        #[arg(long)]
        previous: Option<String>,
        #[arg(long)]
        previous_hash: Option<String>,
    },
}

#[derive(Subcommand)]
enum Cmd {
    #[command(hide = true)]
    ComponentWorker {
        #[command(subcommand)]
        command: ComponentWorker,
    },
    #[cfg(all(unix, feature = "unridden"))]
    #[command(hide = true, alias = "unridden-worker")]
    SidepullWorker(inspan::unridden_prepared::Worker),
    /// Serve MCP over HTTP on 127.0.0.1, with the link watcher
    Serve {
        #[command(flatten)]
        port: PortArgs,
        #[command(flatten)]
        state: StateArgs,
        #[arg(long)]
        no_watcher: bool,
        /// Append logs to this file instead of stderr; past 10 MB it rolls to <file>.1 at start.
        /// On Windows it also lets go of a console that inspan alone holds, so a logon task runs
        /// without a window.
        #[arg(long, value_name = "FILE")]
        log_file: Option<PathBuf>,
    },
    /// Serve MCP over stdio (no watcher unless --watcher)
    Stdio {
        #[command(flatten)]
        state: StateArgs,
        #[arg(long)]
        watcher: bool,
    },
    /// Acquire a fresh T3 OAuth session now; prints only its expiry
    Auth {
        #[command(flatten)]
        state: StateArgs,
    },
    /// Show the running service's /healthz
    Status {
        #[command(flatten)]
        port: PortArgs,
    },
    /// Run a script through the running service's execute tool
    Exec {
        file: String,
        #[command(flatten)]
        port: PortArgs,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        timeout_ms: Option<u64>,
        #[arg(long, env = "T3CODE_THREAD_ID")]
        thread: Option<String>,
    },
    /// Run a query through the running service's search tool
    Search {
        file: String,
        #[command(flatten)]
        port: PortArgs,
    },
    /// Install the latest release in place and restart the service (systemd, launchd or Task Scheduler) on it
    #[command(visible_alias = "upgrade")]
    Update {
        /// Only report whether a newer release is out
        #[arg(long)]
        check: bool,
        /// Install this release instead of the latest (vX.Y.Z)
        #[arg(long = "version", value_name = "vX.Y.Z", conflicts_with = "check")]
        tag: Option<String>,
        /// Replace the binary but leave the running service alone
        #[arg(long)]
        no_restart: bool,
        /// Record the update's progress in the state directory for the board
        #[arg(long, hide = true, value_name = "ID", conflicts_with = "check")]
        progress: Option<String>,
        /// Fail rather than skip the provenance check when gh cannot run it
        #[arg(long, hide = true, requires = "progress")]
        strict_provenance: bool,
        /// The board's service has a GitHub token that this update did not get
        #[arg(long, hide = true, requires = "progress")]
        token_withheld: bool,
        #[command(flatten)]
        port: PortArgs,
        #[command(flatten)]
        state: StateArgs,
    },
    /// Print the Inspan workflow slots as the service resolves them for this shell's agent and repository
    Slots {
        /// The repository (default: the current directory's)
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        /// Overlay this work profile on the review, passes and models slots
        #[arg(long, value_name = "NAME")]
        profile: Option<String>,
        /// Changed repo-relative paths that pick a profile through the routes
        #[arg(long, value_name = "PATH,...", value_delimiter = ',')]
        files: Option<Vec<String>>,
        /// Resolve in this process without the service, and skip the model checks
        #[arg(long)]
        no_t3: bool,
        #[command(flatten)]
        port: PortArgs,
        #[arg(long, env = "T3CODE_THREAD_ID")]
        thread: Option<String>,
    },
    /// Check the Inspan workflow install: slots, skills, setup steps, inspan's config and the service; exits 1 on any problem
    Doctor {
        /// The repository (default: the current directory's)
        #[arg(long)]
        repo: Option<PathBuf>,
        #[arg(long)]
        json: bool,
        /// Check without the service: no model, T3 or service checks
        #[arg(long)]
        no_t3: bool,
        /// List every installed skill NAME matches, in search order; exits 1 when none does
        #[arg(long, value_name = "NAME")]
        resolve: Option<String>,
        /// Drop stuck or orphaned pending launches and release pool picks that launched nothing
        #[arg(long)]
        repair: bool,
        #[command(flatten)]
        port: PortArgs,
        #[command(flatten)]
        state: StateArgs,
        #[arg(long, env = "T3CODE_THREAD_ID")]
        thread: Option<String>,
    },
    /// Copy legacy config files to their inspan paths and move legacy board ticket keys into models.ticket
    Migrate {
        /// Also move this repository's .t3-workflow.json (default: the current directory's, when it is a repository)
        #[arg(long)]
        repo: Option<PathBuf>,
    },
    /// Print the generated TypeScript declarations for the catalog
    Types {
        #[arg(long)]
        from: Option<PathBuf>,
        #[command(flatten)]
        state: StateArgs,
    },
    /// Install, update or check the Inspan workflow skills this binary carries
    Skills {
        #[command(subcommand)]
        cmd: SkillsCmd,
    },
    /// Detect installed candidates, write slot settings, or install the filed-issue rule
    Setup {
        #[command(subcommand)]
        cmd: SetupCmd,
    },
    /// Read, change, edit or validate inspan's config file
    Config {
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    /// Expose the board remotely, pair browsers, and manage sessions
    Board {
        #[command(subcommand)]
        cmd: BoardCmd,
    },
    /// Sign in to an upstream MCP server that uses OAuth, or sign out of it
    Upstream {
        #[command(subcommand)]
        cmd: UpstreamCmd,
    },
    /// Mint GitHub App installation tokens for agents (githubApp in the config)
    GithubApp {
        #[command(subcommand)]
        cmd: GithubAppCmd,
    },
    #[command(hide = true)]
    Bench {
        #[arg(short, default_value_t = 1000)]
        n: usize,
        #[arg(long)]
        tools: Option<PathBuf>,
    },
    /// Bring the inspan MCP entries in Claude Code, Antigravity and Codex up to date, replacing the old t3cm ones
    #[command(hide = true)]
    McpUpdate,
    #[command(hide = true)]
    CodexMcpRemove,
    /// Register or remove inspan stdio in T3 Antigravity profiles' mcp_config.json
    #[command(hide = true)]
    AntigravityMcp {
        #[arg(long)]
        remove: bool,
        #[arg(long)]
        bin: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum UpstreamCmd {
    /// Sign in to an upstream with http.oauth in your browser; the running service keeps the sign-in
    Login {
        /// The upstream's name in the config
        name: String,
        /// Print the sign-in URL and leave opening it to you
        #[arg(long)]
        no_browser: bool,
        #[command(flatten)]
        port: PortArgs,
    },
    /// Delete one upstream's saved sign-in and disconnect it; other upstreams stay signed in
    Logout {
        /// The upstream's name in the config
        name: String,
        #[command(flatten)]
        port: PortArgs,
    },
}

#[derive(Subcommand)]
enum GithubAppCmd {
    /// Print an installation token for a repository owner, for GH_TOKEN
    #[command(group = clap::ArgGroup::new("target").required(true))]
    Token {
        /// The account that owns the repositories
        #[arg(long, group = "target")]
        owner: Option<String>,
        /// A repository as OWNER/NAME; its owner picks the installation
        #[arg(long, group = "target")]
        repo: Option<String>,
        /// Mint a token that can only read: contents, pull requests, issues, checks, statuses, actions and metadata
        #[arg(long)]
        read_only: bool,
        #[command(flatten)]
        state: StateArgs,
    },
    /// Answer git's credential helper protocol for github.com in agent sessions (get; store and erase are ignored)
    Credential {
        operation: String,
        #[command(flatten)]
        state: StateArgs,
    },
    /// Route agent sessions' gh and git through the App: link gh to inspan and add the git credential helper
    Setup {
        /// Undo the wiring: remove the gh link and the credential helper
        #[arg(long)]
        remove: bool,
        /// Do nothing, and succeed, when githubApp is not set
        #[arg(long)]
        if_configured: bool,
        #[arg(long, hide = true)]
        bin_dir: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum SkillsCmd {
    /// Write the skills to ~/.agents/skills, link them into Claude Code's and Antigravity's skills folders, record them in installed.json in the inspan config folder, and apply new setup steps
    Install {
        /// Replace skills another tool (npx skills, a copy) installed, and drop them from its lock file
        #[arg(long)]
        take_over: bool,
        /// Overwrite files edited since inspan installed them
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// Bring installed skills to this binary's release, keeping locally edited files, and apply new setup steps
    Update {
        /// Overwrite files edited since inspan installed them
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// Compare the installed skills and setup steps with this binary's release; exits 1 unless all are current
    Status {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SetupCmd {
    /// Print platform, current slots, installed candidates, T3 providers, rule, steps and inspan status as JSON
    Detect {
        /// The repository (default: the current directory's)
        #[arg(long)]
        repo: Option<PathBuf>,
        /// Skills listed in this session, comma or space separated
        #[arg(long)]
        skills: Option<String>,
        /// Output JSON (default)
        #[arg(long)]
        json: bool,
        /// Skip querying T3 capabilities through the running service
        #[arg(long)]
        no_t3: bool,
        #[arg(long, env = "INSPAN_PORT")]
        port: Option<String>,
        #[command(flatten)]
        state: StateArgs,
        #[arg(long, env = "T3CODE_THREAD_ID")]
        thread: Option<String>,
    },
    /// Merge slot settings from stdin into the user workflow.json and print the resulting slots
    Write {
        /// The repository (default: the current directory's)
        #[arg(long)]
        repo: Option<PathBuf>,
        /// Skills listed in this session, comma or space separated
        #[arg(long)]
        skills: Option<String>,
        /// Drop a slot (or models.ticket / models.worker) so its default applies
        #[arg(long, value_name = "SLOT[.ROLE]")]
        unset: Vec<String>,
        /// Start from an empty config instead of merging with the current file
        #[arg(long)]
        replace: bool,
        /// A slot the user was asked about, kept ones too, recorded as a done setup step
        #[arg(long, value_name = "SLOT[,SLOT]")]
        asked: Vec<String>,
        /// Write to the repository's .inspan.json instead of the user workflow.json
        #[arg(long)]
        repo_config: bool,
        /// Skip querying T3 capabilities through the running service
        #[arg(long)]
        no_t3: bool,
        #[arg(long, env = "INSPAN_PORT")]
        port: Option<String>,
        #[command(flatten)]
        state: StateArgs,
        #[arg(long, env = "T3CODE_THREAD_ID")]
        thread: Option<String>,
    },
    /// Install the always-loaded filed-issue rule for Claude Code and Codex
    Rule,
}

#[derive(clap::Args)]
struct CheckArgs {
    /// Skip checking pool members against T3 through the running service
    #[arg(long)]
    no_t3: bool,
    #[command(flatten)]
    port: PortArgs,
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Print the value in effect as JSON, defaults included; the whole config without PATH
    Get {
        /// Dotted path, such as board.pool or 'pools."gpt-6.1".members.0' (quote a name that holds a dot)
        path: Option<String>,
    },
    /// Change one key, write the file unless the result is invalid, and reload the running service
    Set {
        /// Dotted path, such as board.pool or 'pools."gpt-6.1".members.0' (quote a name that holds a dot)
        path: String,
        /// Parsed as JSON, or taken as a string when it is not JSON
        #[arg(allow_hyphen_values = true)]
        value: String,
        #[command(flatten)]
        check: CheckArgs,
    },
    /// Remove one key from the file, so its default applies, or one item from a list, and reload the service
    Unset {
        /// Dotted path, such as board.pool or deny.1
        path: String,
        #[command(flatten)]
        check: CheckArgs,
    },
    /// Open a copy of the file in $VISUAL or $EDITOR, keep it only when it is valid, and reload the service
    Edit {
        #[command(flatten)]
        check: CheckArgs,
    },
    /// Check the file as config load does, and its pools' members against T3; exits 1 when it is invalid
    Validate {
        #[command(flatten)]
        check: CheckArgs,
    },
}

#[derive(Subcommand)]
enum BoardCmd {
    /// Expose the board over HTTPS using Tailscale Serve and write board.remote config
    Expose {
        /// Expose via Tailscale Serve
        #[arg(long)]
        tailscale: bool,
        /// Tailscale Serve HTTPS port (default 47732 to avoid colliding with T3 Code on 443)
        #[arg(long, default_value_t = tailscale::DEFAULT_HTTPS_PORT)]
        https_port: u16,
        /// Allowed Tailscale login(s); repeatable (defaults to the host's own login)
        #[arg(long = "allow-user", value_name = "LOGIN")]
        allow_users: Vec<String>,
        /// Also require per-browser pairing cookies on top of Tailscale identity
        #[arg(long)]
        require_pairing: bool,
        /// Output JSON instead of text
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        port: PortArgs,
    },
    /// Stop exposing the board remotely (disables Tailscale Serve and sets board.remote to off)
    Unexpose {
        /// Tailscale Serve HTTPS port to turn off (defaults to the port in board.remote.origin or 47732)
        #[arg(long)]
        https_port: Option<u16>,
        /// Output JSON instead of text
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        port: PortArgs,
    },
    /// Mint a single-use 5-minute pairing URL and print a QR code for a remote browser
    Pair {
        /// Pair this browser for one-time decisions only. Run from your own terminal.
        #[arg(long)]
        approvals: bool,
        /// Use the local board even when a Tailscale board is configured
        #[arg(long, requires = "approvals")]
        local: bool,
        #[command(flatten)]
        port: PortArgs,
        /// Optional label for the paired browser (e.g. "Phone", "Laptop")
        #[arg(long)]
        label: Option<String>,
        /// Output JSON instead of text and QR code
        #[arg(long)]
        json: bool,
        /// Skip printing the terminal QR code
        #[arg(long)]
        no_qr: bool,
        #[command(flatten)]
        state: StateArgs,
    },
    /// List active remote board browser sessions
    Sessions {
        /// Output JSON instead of a table
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        state: StateArgs,
    },
    /// Revoke one remote board session by id, or all sessions with --all
    Revoke {
        /// Session id from `inspan board sessions` (e.g. s1)
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        id: Option<String>,
        /// Revoke every remote board session
        #[arg(long)]
        all: bool,
        /// Output JSON instead of text
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        state: StateArgs,
    },
}

fn fmt_session_ts(raw: &str) -> String {
    parse_ts(raw).map(local_datetime).unwrap_or_else(|| raw.to_string())
}

fn run_board(cmd: BoardCmd) -> Result<ExitCode> {
    let now = SystemClock.now();
    let now_iso = iso(now);
    match cmd {
        BoardCmd::Expose { tailscale: use_tailscale, https_port, allow_users, require_pairing, json, port } => {
            if !use_tailscale {
                bail!(
                    "pass `--tailscale` to expose the board over Tailscale Serve \
                     (for Caddy, nginx, or cloudflared, configure board.remote in {})",
                    config::default_path().display()
                );
            }
            let cfg_path = config::default_path();
            let ts = TailscaleCli::from_env();
            let report = tailscale::expose_tailscale(
                &ts,
                &cfg_path,
                &ExposeOptions { https_port, local_port: port.port, allow_users, require_pairing },
            )?;
            if json {
                let mut v = serde_json::to_value(&report)?;
                v["restartHint"] = json!(platform::SERVICE.restart);
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                println!("Board exposed via Tailscale Serve: {}/", report.origin);
                if report.allow_users.is_empty() {
                    if let Some(login) = &report.host_login {
                        println!("Allowed user: {login} (host Tailscale login)");
                    }
                } else {
                    println!("Allowed users: {}", report.allow_users.join(", "));
                }
                if report.require_pairing {
                    println!("Pairing required: yes (run `inspan board pair` to pair each browser)");
                }
                println!("Updated config: {}", report.config_path);
                println!("Restart the service to apply: {}", platform::SERVICE.restart);
            }
        }
        BoardCmd::Unexpose { https_port, json, port } => {
            let cfg_path = config::default_path();
            let ts = TailscaleCli::from_env();
            let report = tailscale::unexpose_board(&ts, &cfg_path, https_port, port.port)?;
            if json {
                let mut v = serde_json::to_value(&report)?;
                v["restartHint"] = json!(platform::SERVICE.restart);
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                if !report.disabled_tailscale_ports.is_empty() {
                    let ports: Vec<String> = report.disabled_tailscale_ports.iter().map(u16::to_string).collect();
                    println!("Disabled Tailscale Serve HTTPS port(s): {}", ports.join(", "));
                }
                if report.config_updated {
                    println!("Disabled board.remote in {}", report.config_path);
                    println!("Restart the service to apply: {}", platform::SERVICE.restart);
                } else if report.disabled_tailscale_ports.is_empty() {
                    println!("Remote board access is already off.");
                }
            }
        }
        BoardCmd::Pair { label, json, no_qr, approvals, local, port, state } => {
            if approvals && github_app::agent_session() {
                bail!("only the owner can pair an approval browser from their terminal");
            }
            let cfg_path = config::default_path();
            let cfg = Config::load(&cfg_path)?;
            let store = Store::open(&state_dir(&state))?;
            let minted = match cfg.board.active_remote_config() {
                Some((remote, origin)) if approvals && !local && remote.mode == RemoteMode::Tailscale => {
                    pairing::mint_approval_token(&store, &origin.canonical(), label.as_deref(), now)?
                }
                _ if approvals => {
                    let origin = format!("http://127.0.0.1:{}", port.port);
                    pairing::mint_approval_token(&store, &origin, label.as_deref(), now)?
                }
                Some((remote, origin)) if remote.pairing_enabled() => {
                    pairing::mint_pairing_token(&store, &origin, label.as_deref(), now)?
                }
                Some((remote, _)) if remote.mode == RemoteMode::Tailscale => {
                    bail!(
                        "board.remote.mode is \"tailscale\" with requirePairing disabled; \
                         Tailscale-User-Login authenticates browsers directly, or set \
                         board.remote.requirePairing to true in {} to also require browser pairing",
                        cfg_path.display()
                    );
                }
                _ => {
                    bail!(
                        "remote board access is disabled; configure board.remote with mode \"pairing\" \
                         (or \"tailscale\" with requirePairing: true) and an https:// origin in {}",
                        cfg_path.display()
                    );
                }
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&minted)?);
            } else {
                if approvals {
                    println!(
                        "Open this private link only on your own browser. It can approve one-time requests for 30 days."
                    );
                }
                if !no_qr {
                    println!("{}", pairing::render_qr(&minted.url)?);
                }
                println!("Pairing URL (single-use, expires {}):", fmt_session_ts(&minted.expires_at));
                println!("{}", minted.url);
                if let Some(l) = &minted.label {
                    println!("Label: {l}");
                }
            }
        }
        BoardCmd::Sessions { json, state } => {
            let store = Store::open(&state_dir(&state))?;
            let sessions = store.board_sessions_active(&now_iso)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&json!({"sessions": sessions}))?);
            } else if sessions.is_empty() {
                println!("No active remote board sessions.");
            } else {
                let rows: Vec<[String; 5]> = sessions
                    .iter()
                    .map(|s| {
                        [
                            s.id.clone(),
                            s.label.clone().unwrap_or_else(|| "-".into()),
                            fmt_session_ts(&s.created_at),
                            fmt_session_ts(&s.last_seen_at),
                            fmt_session_ts(&s.expires_at),
                        ]
                    })
                    .collect();
                let headers = ["ID", "LABEL", "CREATED", "LAST SEEN", "EXPIRES"];
                let mut widths = headers.map(str::len);
                for r in &rows {
                    for (w, cell) in widths.iter_mut().zip(r.iter()) {
                        *w = (*w).max(cell.chars().count());
                    }
                }
                let fmt_row = |cols: [&str; 5]| -> String {
                    cols.iter()
                        .zip(widths.iter())
                        .enumerate()
                        .map(|(i, (c, w))| if i + 1 == cols.len() { (*c).to_string() } else { format!("{c:<w$}") })
                        .collect::<Vec<_>>()
                        .join("  ")
                };
                println!("{}", fmt_row(headers));
                for r in &rows {
                    println!("{}", fmt_row([&r[0], &r[1], &r[2], &r[3], &r[4]]));
                }
            }
        }
        BoardCmd::Revoke { id, all, json, state } => {
            let store = Store::open(&state_dir(&state))?;
            if all {
                let n = store.board_session_revoke_all(&now_iso)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&json!({"revoked": n, "all": true}))?);
                } else if n == 0 {
                    println!("No active remote board sessions to revoke.");
                } else if n == 1 {
                    println!("Revoked 1 remote board session.");
                } else {
                    println!("Revoked {n} remote board sessions.");
                }
            } else if let Some(id) = id {
                let Some(seq) = pairing::parse_session_id(&id) else {
                    bail!("invalid session id {id:?}; run `inspan board sessions` to list active sessions");
                };
                if !store.board_session_revoke(seq, &now_iso)? {
                    bail!("no active remote board session {id:?}");
                }
                if json {
                    println!("{}", serde_json::to_string_pretty(&json!({"revoked": 1, "id": id}))?);
                } else {
                    println!("Revoked remote board session {id}.");
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

async fn upstream_request(port: u16, what: &str, name: &str) -> Result<reqwest::Response> {
    let answer = reqwest::Client::builder()
        .no_proxy()
        .build()?
        .post(format!("http://127.0.0.1:{port}/upstream/{what}"))
        .header(server::CLI_HEADER, "1")
        .json(&json!({"name": name}))
        .send()
        .await
        .with_context(|| not_serving(port))?;
    let status = answer.status();
    if status.is_success() {
        return Ok(answer);
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        bail!(
            "the service on 127.0.0.1:{port} is older than this inspan; restart it with `{}`",
            platform::SERVICE.restart
        );
    }
    let reply: Value = answer.json().await.unwrap_or_default();
    match reply["error"].as_str() {
        Some(why) => bail!("{why}"),
        None => bail!("unexpected answer from 127.0.0.1:{port}, HTTP {status}"),
    }
}

async fn run_upstream(cmd: UpstreamCmd) -> Result<ExitCode> {
    match cmd {
        UpstreamCmd::Login { name, no_browser, port } => {
            let mut answer = upstream_request(port.port, "login", &name).await?;
            let mut buffer: Vec<u8> = Vec::new();
            while let Some(chunk) = answer.chunk().await.context("the service closed the connection")? {
                buffer.extend_from_slice(&chunk);
                while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = buffer.drain(..=end).collect();
                    let event: Value = serde_json::from_slice(&line).context("unexpected answer from the service")?;
                    if event["event"] == "authorize" {
                        prompt_sign_in(&name, &event, no_browser)?;
                    } else if event["event"] == "result" {
                        return sign_in_result(&name, &event);
                    }
                }
            }
            bail!("the service ended the sign-in without a result; check `inspan status`");
        }
        UpstreamCmd::Logout { name, port } => {
            let reply: Value = upstream_request(port.port, "logout", &name).await?.json().await?;
            if reply["signedOut"] == true {
                println!("Signed out of {name}.");
            } else {
                println!("{name} was not signed in.");
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn prompt_sign_in(name: &str, event: &Value, no_browser: bool) -> Result<()> {
    let url =
        reqwest::Url::parse(event["url"].as_str().unwrap_or_default()).context("the service sent no sign-in URL")?;
    if !no_browser && inspan::desktop::open_in_browser(&url) {
        println!("Opening your browser to sign in to {name}. If it does not open, go to:");
    } else {
        println!("To sign in to {name}, open this URL in a browser on this machine:");
    }
    println!("\n{url}\n");
    let minutes = event["expiresInSeconds"].as_u64().unwrap_or_default() / 60;
    println!("Waiting up to {minutes} minutes. Press Ctrl-C to cancel.");
    Ok(())
}

fn sign_in_result(name: &str, event: &Value) -> Result<ExitCode> {
    let error = event["error"].as_str();
    if event["ok"] != true {
        bail!("not signed in to {name}: {}", error.unwrap_or("the service gave no reason"));
    }
    if let Some(why) = error {
        bail!("signed in to {name}, but it is not ready: {why}");
    }
    println!("Signed in to {name}: {} tools.", event["tools"]);
    Ok(ExitCode::SUCCESS)
}

fn run_skills(cmd: SkillsCmd) -> Result<ExitCode> {
    let paths = skills::Paths::from_env()?;
    let env = steps::Env::from_env()?;
    let bundle = skills::Bundle::embedded();
    let (opts, json) = match cmd {
        SkillsCmd::Status { json } => {
            let st = skills::status(&paths, &bundle)?;
            let setup = steps::check(&env, &bundle)?;
            let ok = inspan::drift::current(&st, &setup);
            let agents = agent_link::Agent::all(&env);
            let links: Vec<Vec<agent_link::Link>> = agents
                .iter()
                .map(|a| match st.installed {
                    Some(_) => agent_link::check(a, &paths.dir, &bundle.skills()),
                    None => Vec::new(),
                })
                .collect();
            if json {
                let mut v = serde_json::to_value(&st)?;
                v["current"] = Value::Bool(ok);
                v["steps"] = serde_json::to_value(&setup)?;
                for (a, l) in agents.iter().zip(&links) {
                    v[a.key] = serde_json::to_value(l)?;
                }
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                let notes: String = agents.iter().zip(&links).map(|(a, l)| agent_link::describe_check(a, l)).collect();
                print!("{}{}{notes}", skills::describe_status(&st), steps::describe_steps(&setup));
            }
            return Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE });
        }
        SkillsCmd::Install { take_over, force, json } => {
            (skills::Options { mode: skills::Mode::Install, force, take_over }, json)
        }
        SkillsCmd::Update { force, json } => {
            (skills::Options { mode: skills::Mode::Update, force, take_over: false }, json)
        }
    };
    let retiring_t3wf = paths.dir.join("t3-workflow").join("scripts").join("t3wf.py").exists();
    let open_links = if retiring_t3wf {
        steps::check_open_links(&env, &platform::state_dir())
    } else {
        steps::OpenLinksReport::default()
    };
    let report = skills::sync(&paths, &bundle, opts)?;
    let mut applied = steps::apply(&env, &bundle)?;
    applied.notes.extend(open_links.warnings.clone());
    if retiring_t3wf {
        let mut threads: Vec<String> = open_links.inspan_threads.clone();
        for t in &open_links.t3wf_threads {
            if !threads.contains(t) {
                threads.push(t.clone());
            }
        }
        if !threads.is_empty() {
            let t3_bin = inspan::t3_http::find_t3_binary();
            let (nudged, nudge_notes) = steps::nudge_threads(t3_bin.as_deref(), &threads);
            applied.nudged = nudged;
            applied.notes.extend(nudge_notes);
        }
    }
    let agents = agent_link::Agent::all(&env);
    let linked: Vec<agent_link::Linked> =
        agents.iter().map(|a| agent_link::link(a, &paths.dir, &bundle.skills())).collect();
    if json {
        let mut v = serde_json::to_value(&report)?;
        v["steps"] = serde_json::to_value(&applied)?;
        for (a, l) in agents.iter().zip(&linked) {
            v[a.key] = serde_json::to_value(l)?;
        }
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        let notes: String = agents.iter().zip(&linked).map(|(a, l)| agent_link::describe(a, l)).collect();
        print!("{}{}{notes}", skills::describe_report(&report), steps::describe_applied(&applied));
    }
    Ok(ExitCode::SUCCESS)
}

fn take_over_legacy_state() -> Result<Option<(PathBuf, PathBuf)>> {
    let (new, legacy) = (platform::new_state_dir(), platform::legacy_state_dir());
    let config = config::default_path();
    let referenced = std::fs::read_to_string(&config)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .map(|v| inspan::upstream::config::referenced_files(&v))
        .unwrap_or_default();
    let watched: Vec<PathBuf> = std::iter::once(config).chain(referenced).collect();
    if watched.iter().any(|p| platform::lies_in(p, &legacy)) {
        return Ok(None);
    }
    let found: Vec<&PathBuf> = watched.iter().filter(|p| p.exists()).collect();
    let moved = platform::take_over_state_dir(&new, &legacy)
        .with_context(|| format!("moving {} to {}", legacy.display(), new.display()))?;
    if let Some(lost) = found.into_iter().find(|p| moved && !p.exists()) {
        std::fs::rename(&new, &legacy).with_context(|| format!("moving {} back", new.display()))?;
        bail!("{} reaches into {}", lost.display(), legacy.display());
    }
    Ok(moved.then_some((legacy, new)))
}

fn state_dir(a: &StateArgs) -> PathBuf {
    a.state_dir.clone().unwrap_or_else(platform::state_dir)
}

fn init_logging(log_file: Option<&Path>) -> Result<()> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    let fmt = tracing_subscriber::fmt().with_env_filter(filter).with_target(false);
    match log_file {
        Some(path) => {
            fmt.with_writer(std::sync::Mutex::new(open_log(path)?)).with_ansi(false).init();
            LOGS_TO_FILE.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        None => fmt.with_writer(std::io::stderr).with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr())).init(),
    }
    Ok(())
}

const LOG_ROLL_BYTES: u64 = 10 << 20;

static LOGS_TO_FILE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn open_log(path: &Path) -> Result<std::fs::File> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > LOG_ROLL_BYTES) {
        let mut rolled = path.as_os_str().to_owned();
        rolled.push(".1");
        std::fs::rename(path, &rolled).with_context(|| format!("rolling {}", path.display()))?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

#[cfg(windows)]
fn release_own_console() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    let mut pids = [0u32; 2];
    if unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) } == 1 {
        unsafe { FreeConsole() };
    }
}

#[cfg(not(windows))]
fn release_own_console() {}

fn not_serving(port: u16) -> String {
    let svc = &platform::SERVICE;
    format!("is inspan serving on 127.0.0.1:{port}? Start it with `{}`; logs: {}", svc.start, svc.logs)
}

fn build(state: &StateArgs) -> Result<(Arc<App>, Arc<HttpT3>)> {
    let cfg_path = config::default_path();
    let cfg = Config::load(&cfg_path)?;
    let store = Arc::new(Store::open(&state_dir(state))?);
    let clock = Arc::new(SystemClock);
    let t3 = Arc::new(HttpT3::new(store.clone(), clock.clone()));
    let app = App::new(cfg, store, t3.clone(), clock);
    app.wf.set_config_path(cfg_path);
    Ok((app, t3))
}

async fn warm_up(app: Arc<App>) {
    let up = app.clone();
    tokio::spawn(async move {
        let listed = up.upstreams.tools().await;
        tracing::info!(upstreams = listed.len(), "upstream catalogs loaded");
    });
    connect::spawn(app, connect::Retry::default());
}

#[cfg(unix)]
async fn os_shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
    term.recv().await;
}

#[cfg(windows)]
async fn os_shutdown() {
    use tokio::signal::windows::{ctrl_break, ctrl_close, ctrl_shutdown};
    let mut brk = ctrl_break().expect("CTRL_BREAK handler");
    let mut close = ctrl_close().expect("CTRL_CLOSE handler");
    let mut shutdown = ctrl_shutdown().expect("CTRL_SHUTDOWN handler");
    tokio::select! {
        _ = brk.recv() => {},
        _ = close.recv() => {},
        _ = shutdown.recv() => {},
    }
}

fn update_check_allowed() -> bool {
    !release::check_disabled(Config::load(&config::default_path()).map(|c| c.update_check).unwrap_or(true))
}

async fn print_update_notice() {
    if !std::io::IsTerminal::is_terminal(&std::io::stderr()) || !update_check_allowed() {
        return;
    }
    let Ok(releases) = release::releases_url() else { return };
    let dir = std::env::var_os("INSPAN_STATE_DIR").filter(|d| !d.is_empty()).map(PathBuf::from);
    let dir = dir.unwrap_or_else(platform::state_dir);
    let check = release::known_latest(&dir, &releases, release::CLI_FRESH);
    let Ok(Some(latest)) = tokio::time::timeout(std::time::Duration::from_secs(3), check).await else { return };
    if let Some(n) = release::notice(&Version::current(), &latest, &releases) {
        eprintln!("\n{n}");
    }
}

async fn shutdown_signal() {
    let signal = tokio::select! {
        _ = tokio::signal::ctrl_c() => "interrupt",
        _ = os_shutdown() => "terminate",
    };
    tracing::info!(signal, "shutdown: signal received");
}

async fn run_config(cmd: ConfigCmd) -> Result<ExitCode> {
    let file = config::default_path();
    let reload_on = match cmd {
        ConfigCmd::Get { path } => {
            config_get(&file, path.as_deref())?;
            None
        }
        ConfigCmd::Set { path, value, check } => {
            let value = serde_json::from_str(&value).unwrap_or(Value::String(value));
            let edit = Edit::Set { path: field::parse(&path)?, value };
            config_change(&file, &format!("set {path}"), edit, &check).await?;
            Some(check.port.port)
        }
        ConfigCmd::Unset { path, check } => {
            let edit = Edit::Unset { path: field::parse(&path)? };
            config_change(&file, &format!("unset {path}"), edit, &check).await?;
            Some(check.port.port)
        }
        ConfigCmd::Edit { check } => config_editor(&file, &check).await?.then_some(check.port.port),
        ConfigCmd::Validate { check } => {
            config_validate(&file, &check).await?;
            None
        }
    };
    if let Some(port) = reload_on {
        config_reload(&file, port).await?;
    }
    Ok(ExitCode::SUCCESS)
}

fn config_get(file: &Path, path: Option<&str>) -> Result<()> {
    let cfg = Document::read(file)?.config().with_context(|| format!("config {}", file.display()))?;
    let all = config_edit::effective(&cfg);
    let shown = match path {
        None => all,
        Some(raw) => config_edit::lookup(&all, &field::parse(raw)?)
            .with_context(|| format!("{raw}: no such key in the config"))?,
    };
    println!("{shown:#}");
    Ok(())
}

async fn config_change(file: &Path, action: &str, edit: Edit, check: &CheckArgs) -> Result<()> {
    let doc = Document::read(file)?;
    let rejected = || format!("cannot {action}; {} is unchanged", file.display());
    let draft = doc.edit(&[edit]).with_context(rejected)?;
    check_pool_members(draft.config(), &draft.changed_pools(), check).await.with_context(rejected)?;
    config_save(file, draft)
}

fn config_save(file: &Path, draft: Draft<'_>) -> Result<()> {
    let changed = draft.is_changed();
    draft.save()?;
    if changed {
        println!("Updated config: {}", file.display());
    } else {
        println!("No change to {}", file.display());
    }
    Ok(())
}

const RELOAD_BUDGET: std::time::Duration = std::time::Duration::from_secs(15);

async fn config_reload(file: &Path, port: u16) -> Result<()> {
    let at = format!("127.0.0.1:{port}");
    let not_reloaded = |why: String| {
        eprintln!("warn: not reloaded ({why})");
        println!("Restart the service to apply: {}", platform::SERVICE.restart);
        Ok(())
    };
    let body = json!({"path": Document::location(file).to_string_lossy()});
    let client = reqwest::Client::builder().no_proxy().timeout(RELOAD_BUDGET).build()?;
    let answer = match client.post(format!("http://{at}/reload")).json(&body).send().await {
        Ok(answer) => answer,
        Err(e) if e.is_timeout() => return not_reloaded(format!("the service on {at} did not confirm in time")),
        Err(_) => return not_reloaded(format!("no inspan service answered on {at}; --port names another port")),
    };
    let status = answer.status().as_u16();
    let reply: Value = answer.json().await.unwrap_or_default();
    match status {
        200 if reply["restart"].is_array() => {
            println!("Reloaded the running service on {at}");
            let restart = strings(&reply["restart"]);
            if !restart.is_empty() {
                println!("These keys need a restart: {}", restart.join(", "));
                println!("Restart the service to apply: {}", platform::SERVICE.restart);
            }
            Ok(())
        }
        404 => not_reloaded(format!("the service on {at} has no reload, so it is older than this inspan")),
        409 if reply["configPath"].is_string() => {
            let theirs = reply["configPath"].as_str().unwrap_or_default();
            eprintln!("warn: not reloaded (the service on {at} reads {theirs}, not {})", file.display());
            Ok(())
        }
        422 if reply["error"].is_string() => bail!(
            "{} is saved, but the service on {at} kept the config it was running: {}",
            file.display(),
            reply["error"].as_str().unwrap_or_default()
        ),
        _ => not_reloaded(format!("unexpected answer from {at}, HTTP {status}")),
    }
}

async fn config_validate(file: &Path, check: &CheckArgs) -> Result<()> {
    let doc = Document::read(file)?;
    let invalid = || format!("config {}", file.display());
    let cfg = doc.config().with_context(invalid)?;
    let pools: Vec<&str> = cfg.pools.keys().map(String::as_str).collect();
    check_pool_members(&cfg, &pools, check).await.with_context(invalid)?;
    if doc.exists() {
        println!("{} is valid", file.display());
    } else {
        println!("No file at {}; the built-in defaults apply", file.display());
    }
    Ok(())
}

async fn check_pool_members(cfg: &Config, pools: &[&str], check: &CheckArgs) -> Result<()> {
    if pools.is_empty() {
        return Ok(());
    }
    let caps = if check.no_t3 {
        Err("skipped with --no-t3".to_string())
    } else {
        match tokio::time::timeout(config_edit::MEMBER_CHECK_BUDGET, service_caps(check.port.port, None)).await {
            Ok(Ok(caps)) if caps["providers"].is_array() => Ok(caps),
            Ok(Ok(_)) => Err("the service listed no providers".to_string()),
            Ok(Err(e)) => Err(format!("{e:#}")),
            Err(_) => Err("the service did not answer in time".to_string()),
        }
    };
    match caps {
        Ok(caps) => config_edit::check_members(cfg, pools, &caps)?,
        Err(why) => eprintln!("warn: pool members not checked against T3 ({why}); each pick checks them"),
    }
    Ok(())
}

async fn config_editor(file: &Path, check: &CheckArgs) -> Result<bool> {
    let command = editor::command()?;
    let doc = Document::read(file)?;
    let scratch = editor::scratch(file, doc.text())?;
    let result = edit_until_valid(file, &doc, &command, &scratch, check).await;
    let untouched = std::fs::read_to_string(&scratch).is_ok_and(|text| text == doc.text());
    if result.is_ok() || untouched {
        let _ = std::fs::remove_file(&scratch);
        return result;
    }
    result.with_context(|| format!("{} was not written; your edit is kept at {}", file.display(), scratch.display()))
}

async fn edit_until_valid(
    file: &Path,
    doc: &Document,
    command: &str,
    scratch: &Path,
    check: &CheckArgs,
) -> Result<bool> {
    loop {
        editor::open(command, scratch)?;
        let text = std::fs::read_to_string(scratch).with_context(|| format!("reading {}", scratch.display()))?;
        if text == doc.text() {
            println!("No change to {}", file.display());
            return Ok(false);
        }
        let checked = match doc.replace(text) {
            Ok(draft) => check_pool_members(draft.config(), &draft.changed_pools(), check).await.map(|()| draft),
            Err(e) => Err(e.into()),
        };
        match checked {
            Ok(draft) => return config_save(file, draft).map(|()| true),
            Err(e) if std::io::IsTerminal::is_terminal(&std::io::stdin()) => {
                eprint!("invalid config: {e:#}\nEdit again? [Y/n] ");
                let mut answer = String::new();
                if std::io::stdin().read_line(&mut answer)? == 0 || answer.trim().to_lowercase().starts_with('n') {
                    return Err(e);
                }
            }
            Err(e) => return Err(e),
        }
    }
}

fn read_source(file: &str) -> Result<String> {
    if file == "-" {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s)?;
        Ok(s)
    } else {
        std::fs::read_to_string(file).with_context(|| format!("reading {file}"))
    }
}

fn with_caller_headers(
    mut req: reqwest::RequestBuilder,
    thread: Option<&str>,
    include_reported: bool,
) -> Result<reqwest::RequestBuilder> {
    if let Some(t) = thread {
        req = req.header(server::THREAD_HEADER, t);
    }
    let own = std::env::var("T3CODE_THREAD_ID").ok().filter(|t| !t.is_empty());
    if include_reported && (thread.is_none() || thread == own.as_deref()) {
        for (name, value) in Reported::from_env().headers() {
            req = req.header(name, reqwest::header::HeaderValue::from_bytes(value.as_bytes())?);
        }
    }
    Ok(req)
}

async fn call_service(
    port: u16,
    tool: &str,
    args: Value,
    thread: Option<&str>,
    deadline: Option<std::time::Duration>,
) -> Result<(bool, String)> {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
    let mut req =
        reqwest::Client::builder().no_proxy().build()?.post(format!("http://127.0.0.1:{port}/mcp")).json(&body);
    if let Some(d) = deadline {
        req = req.timeout(d);
    }
    req = with_caller_headers(req, thread, tool == "execute")?;
    let v: Value = req.send().await.with_context(|| not_serving(port))?.json().await?;
    if let Some(e) = v.get("error") {
        bail!("{}", e["message"]);
    }
    let r = &v["result"];
    let text = r["content"][0]["text"].as_str().unwrap_or_default().to_string();
    Ok((r["isError"] == true, text))
}

#[derive(Debug)]
struct TruncatedReply(String);

impl std::fmt::Display for TruncatedReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the service cut its answer, so it is incomplete ({}); pass --no-t3 to resolve here in full", self.0)
    }
}

impl std::error::Error for TruncatedReply {}

async fn exec_value(port: u16, code: String, thread: Option<&str>) -> Result<Value> {
    let (is_error, text) = call_service(
        port,
        "execute",
        json!({"code": code, "timeout_ms": EXEC_BUDGET_MS}),
        thread,
        Some(std::time::Duration::from_millis(EXEC_BUDGET_MS + 10_000)),
    )
    .await?;
    if is_error {
        bail!("{text}");
    }
    let v: Value = serde_json::from_str(&text).with_context(|| format!("the service answered {text}"))?;
    if let Some(note) = v["truncated"].as_str() {
        return Err(anyhow::Error::new(TruncatedReply(note.to_string())));
    }
    let Some(result) = v.as_object().and_then(|o| o.get("result")) else {
        bail!("the service answered without a result: {text}");
    };
    Ok(result.clone())
}

async fn service_caps(port: u16, search: Option<&str>) -> Result<Value> {
    let mut url = reqwest::Url::parse(&format!("http://127.0.0.1:{port}/capabilities"))?;
    if let Some(s) = search {
        url.query_pairs_mut().append_pair("search", s);
    }
    let r = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_millis(EXEC_BUDGET_MS))
        .build()?
        .get(url)
        .send()
        .await
        .with_context(|| not_serving(port))?;
    let status = r.status();
    let v: Value = r.json().await.with_context(|| format!("the service answered {status} without JSON"))?;
    if !status.is_success() {
        bail!(
            "the service could not list capabilities ({status}): {}",
            v["error"].as_str().unwrap_or("no reason given")
        );
    }
    Ok(v)
}

#[derive(Default)]
struct ProfilePick {
    profile: Option<String>,
    files: Option<Vec<String>>,
}

async fn service_slots(port: u16, root: &Path, thread: Option<&str>, pick: &ProfilePick) -> Result<Value> {
    let mut input = json!({"repo": root.to_string_lossy()});
    if let Some(p) = &pick.profile {
        input["profile"] = json!(p);
    }
    if let Some(f) = &pick.files {
        input["files"] = json!(f);
    }
    let mut route_body = input.clone();
    route_body["timeout_ms"] = json!(EXEC_BUDGET_MS);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_millis(EXEC_BUDGET_MS + 10_000))
        .build()?;
    let req =
        with_caller_headers(client.post(format!("http://127.0.0.1:{port}/slots")), thread, true)?.json(&route_body);
    let r = req.send().await.with_context(|| not_serving(port))?;
    let status = r.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return service_slots_via_execute(port, &input, thread).await;
    }
    let body = r.text().await.with_context(|| format!("the service answered {status} without a readable body"))?;
    if !status.is_success() {
        if let Ok(v) = serde_json::from_str::<Value>(&body)
            && let Some(err) = v["error"].as_str()
        {
            bail!("{err}");
        }
        bail!("the service could not resolve slots ({status})");
    }
    let v: Value =
        serde_json::from_str(&body).with_context(|| format!("the service answered {status} without JSON"))?;
    if !v.is_object() {
        bail!("the inspan service on 127.0.0.1:{port} returned unexpected slots data: {v}");
    }
    Ok(v)
}

async fn service_slots_via_execute(port: u16, input: &Value, thread: Option<&str>) -> Result<Value> {
    let code =
        format!("async () => {{ const v = await wf.slots({input}); v.roles = (v.roles || []).length; return v; }}");
    let map_old = |e: anyhow::Error| {
        if e.is::<TruncatedReply>() {
            anyhow::anyhow!(
                "the inspan service on 127.0.0.1:{port} is older than this inspan and cut its slots answer; restart it on this binary, or pass --no-t3"
            )
        } else {
            let msg = format!("{e}");
            if msg.contains("not a function") && !msg.contains("wf.slots: ") {
                anyhow::anyhow!(
                    "the inspan service on 127.0.0.1:{port} is older than this inspan and has no wf.slots; restart it on this binary, or pass --no-t3"
                )
            } else {
                e
            }
        }
    };
    let mut v = exec_value(port, code, thread).await.map_err(&map_old)?;
    if !v.is_object() {
        bail!("the inspan service on 127.0.0.1:{port} returned unexpected slots data: {v}");
    }
    let total = v["roles"].as_u64().unwrap_or(0) as usize;
    let mut roles = Vec::with_capacity(total);
    while roles.len() < total {
        let code = format!(
            "async () => {{ {UTF8_LEN} const r = (await wf.slots({input})).roles || []; const out = []; let n = 0; \
             for (let i = {}; i < r.length; i++) {{ const s = utf8(JSON.stringify(r[i])); \
             if (out.length && n + s > {ROLE_PAGE_BYTES}) break; out.push(r[i]); n += s; }} return out; }}",
            roles.len()
        );
        let page = exec_value(port, code, thread).await.map_err(&map_old)?;
        let page = page.as_array().filter(|p| !p.is_empty()).cloned().ok_or_else(|| {
            anyhow::anyhow!("the inspan service on 127.0.0.1:{port} listed fewer roles than it counted")
        })?;
        roles.extend(page);
    }
    v["roles"] = Value::Array(roles);
    Ok(v)
}

const ROLE_PAGE_BYTES: usize = 16_000;

const UTF8_LEN: &str = "const utf8 = (s) => { let n = 0; for (const c of s) { const p = c.codePointAt(0); n += p < 0x80 ? 1 : p < 0x800 ? 2 : p < 0x10000 ? 3 : 4; } return n; };";

fn repo_root(repo: Option<&Path>) -> Result<PathBuf> {
    let start = match repo {
        Some(r) => r.to_path_buf(),
        None => std::env::current_dir()?,
    };
    Ok(slots::git_root(&start))
}

fn local_slots(folders: &Folders, root: &Path) -> Resolved {
    let enabled = Enabled::load(&folders.claude, root);
    let r = Resolved::build(&Inputs { folders, root, listed: &[], enabled: &enabled });
    if slots::in_skill_tool_harness() { r } else { r.without_skill_tool() }
}

fn local_view(r: &Resolved, caps: &Caps, pick: &ProfilePick) -> Result<Value> {
    let mut warnings = Vec::new();
    let active = slots::select_profile(r, pick.profile.as_deref(), None, pick.files.as_deref(), &mut warnings)
        .map_err(|e| anyhow::anyhow!(e))?;
    let tagger = config::Config::load(&config::default_path()).map(|c| Tagger::new(&c)).unwrap_or_default();
    let mut v = r.all_listing(caps, active.as_ref(), None, &tagger);
    slots::role_needs_local(&mut v, &tagger);
    v["problems"] = json!(r.problems());
    warnings.extend(r.role_warnings.iter().cloned());
    v["warnings"] = json!(warnings);
    Ok(v)
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

async fn run_slots(
    repo: Option<PathBuf>,
    json: bool,
    no_t3: bool,
    port: u16,
    thread: Option<String>,
    pick: ProfilePick,
) -> Result<ExitCode> {
    let root = repo_root(repo.as_deref())?;
    let (v, base) = if no_t3 {
        let r = local_slots(&Folders::from_env()?, &root);
        let v = local_view(&r, &Caps::Unchecked, &pick)?;
        let base = if v["profile"].is_object() {
            Some(local_view(&r, &Caps::Unchecked, &ProfilePick::default())?)
        } else {
            None
        };
        (v, base)
    } else {
        let v = service_slots(port, &root, thread.as_deref(), &pick).await?;
        let base = if v["profile"].is_object() && !json {
            Some(service_slots(port, &root, thread.as_deref(), &ProfilePick::default()).await?)
        } else {
            None
        };
        (v, base)
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(ExitCode::SUCCESS);
    }
    let mut lines: Vec<String> =
        strings(&v["problems"]).iter().map(|p| format!("config problem (ignored): {p}")).collect();
    match &base {
        Some(b) => {
            lines.extend(slots::report_lines(b));
            lines.extend(slots::profile_lines(&v));
        }
        None => lines.extend(slots::report_lines(&v)),
    }
    lines.extend(strings(&v["warnings"]).iter().map(|w| format!("warn: {w}")));
    println!("{}", lines.join("\n"));
    Ok(ExitCode::SUCCESS)
}

const EXEC_BUDGET_MS: u64 = 60_000;

async fn health(port: u16) -> Result<Value> {
    Ok(reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(10))
        .build()?
        .get(format!("http://127.0.0.1:{port}/healthz"))
        .send()
        .await
        .with_context(|| not_serving(port))?
        .json()
        .await?)
}

struct DoctorArgs {
    repo: Option<PathBuf>,
    json: bool,
    no_t3: bool,
    resolve: Option<String>,
    repair: bool,
    port: u16,
    state: StateArgs,
    thread: Option<String>,
}

async fn run_doctor(a: DoctorArgs) -> Result<ExitCode> {
    let folders = Folders::from_env()?;
    let root = repo_root(a.repo.as_deref())?;
    if let Some(name) = a.resolve {
        let enabled = Enabled::load(&folders.claude, &root);
        let resolver = slots::Resolver::new(&slots::search_roots(&folders, &root, &enabled), &[]);
        let cands = resolver.candidates(&name);
        let resolved = resolver.resolve(&name);
        if a.json {
            let list: Vec<Value> = cands.iter().map(slots::Skill::to_json).collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({"ref": name, "resolved": resolved, "candidates": list}))?
            );
        } else {
            println!("{}", doctor::resolve_lines(&name, &resolved, &cands).join("\n"));
        }
        return Ok(if resolved["status"] == "missing" { ExitCode::FAILURE } else { ExitCode::SUCCESS });
    }
    let mut f = doctor::Findings::default();
    let mut caps = None;
    let mut health_val = None;
    let eff = if a.no_t3 {
        local_view(&local_slots(&folders, &root), &Caps::Unchecked, &ProfilePick::default())?
    } else {
        match service_slots(a.port, &root, a.thread.as_deref(), &ProfilePick::default()).await {
            Ok(v) => {
                match health(a.port).await {
                    Ok(h) => {
                        f.extend(doctor::service(Some(&h), None));
                        health_val = Some(h);
                    }
                    Err(e) => f.extend(doctor::service(None, Some(&format!("{e:#}")))),
                }
                caps = service_caps(a.port, None).await.ok();
                v
            }
            Err(e) => {
                f.extend(doctor::service(None, Some(&format!("{e:#}"))));
                local_view(
                    &local_slots(&folders, &root),
                    &Caps::Failed("the inspan service is not reachable".into()),
                    &ProfilePick::default(),
                )?
            }
        }
    };
    let (problems, warnings) = slots::doctor_eff(strings(&eff["problems"]), &eff);
    f.problems.splice(0..0, problems);
    f.warnings.splice(0..0, warnings.into_iter().chain(strings(&eff["warnings"])));
    f.extend(doctor::roles(&eff));
    let (cfg, found) = doctor::inspan_config(&config::default_path());
    f.extend(found);
    if let Some(c) = caps.as_mut() {
        for model in doctor::models_named(&eff) {
            if slots::model_offers(c, &model, None).is_empty()
                && let Ok(extra) = service_caps(a.port, Some(&model)).await
            {
                slots::merge_caps(c, &extra);
            }
        }
    }
    f.extend(doctor::pools(&eff, cfg.as_ref()));
    f.extend(doctor::drivers(&eff, caps.as_ref(), cfg.as_ref()));
    f.extend(doctor::legacy_board(cfg.as_ref(), &folders.config));
    f.extend(migrate::doctor(&migrate::paths(&folders, Some(&root)).pairs));
    f.extend(doctor::remote_board(cfg.as_ref(), a.port, health_val.as_ref(), &TailscaleCli::from_env()));
    f.extend(doctor::jira_sites(cfg.as_ref(), health_val.as_ref()));
    let home = inspan::drift::Home::from_env()?;
    let bundle = skills::Bundle::embedded();
    f.extend(doctor::skills(&home, &bundle, health_val.as_ref().and_then(|h| h["version"].as_str())));
    f.extend(doctor::stale_copies(&home, &bundle, &folders.codex));
    f.extend(doctor::t3wf_leftovers(&folders));
    f.extend(doctor::legacy_tool_names(&doctor::harness_configs(&steps::Env::from_env()?, &root)));
    let store_dir = state_dir(&a.state);
    let store_file = store_dir.join("store.db");
    if store_file.exists() {
        match Store::open(&store_dir) {
            Ok(store) => {
                match store.instance_folders() {
                    Ok(records) => f.extend(doctor::instances(&records, &folders, &root, caps.as_ref())),
                    Err(e) => f.warnings.push(format!("instances: cannot read inspan's store ({e:#})")),
                }
                f.extend(doctor::pending(&store, &inspan::clock::SystemClock, a.repair));
            }
            Err(e) => f.warnings.push(format!("instances: cannot read inspan's store ({e:#})")),
        }
    } else {
        f.warnings.push(format!("instances: no inspan store at {} yet", store_file.display()));
    }
    if a.json {
        println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({"problems": f.problems, "warnings": f.warnings, "info": f.info, "settings": eff})
            )?
        );
    } else {
        println!("{}", doctor::lines(&eff, &f).join("\n"));
    }
    Ok(if f.problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn run_migrate(repo: Option<PathBuf>) -> Result<ExitCode> {
    let folders = Folders::from_env()?;
    let root = match repo {
        Some(r) => Some(slots::git_root(&r)),
        None => Some(repo_root(None)?).filter(|r| migrate::is_repo(r)),
    };
    let paths = migrate::paths(&folders, root.as_deref());
    let out = migrate::run(&paths);
    for line in &out.lines {
        println!("{line}");
    }
    if std::env::var_os("INSPAN_STATE_DIR").is_none_or(|v| v.is_empty())
        && let Some(note) = migrate::shared_state_note(
            &platform::config_dir(),
            &platform::new_state_dir(),
            &platform::legacy_state_dir(),
        )
    {
        println!("{note}");
    }
    if out.service_changed {
        println!("{}", migrate::restart_note(&paths.service));
    }
    Ok(if out.failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

async fn direct_caps(state: &StateArgs) -> Result<Value> {
    let store = Arc::new(Store::open(&state_dir(state))?);
    let clock = Arc::new(SystemClock);
    let kind = Config::load(&config::default_path()).map(|c| c.harness).unwrap_or_default();
    let harness = inspan::harness::build(kind, Arc::new(HttpT3::new(store, clock)));
    let caps = harness.capabilities(None).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(inspan::harness::to_json(&caps))
}

async fn run_setup(cmd: SetupCmd) -> Result<ExitCode> {
    let folders = Folders::from_env()?;
    let env = steps::Env::from_env()?;
    let bundle = skills::Bundle::embedded();
    match cmd {
        SetupCmd::Detect { repo, skills, json: _, no_t3, port, state, thread: _ } => {
            let root = repo_root(repo.as_deref())?;
            let listed = setup::parse_listed(skills.as_deref());
            let probe = setup::probe_inspan(&folders.home, port.as_deref()).await;
            let (caps, providers) = if no_t3 {
                (Caps::Unchecked, json!({"error": "T3 unreachable (skipped with --no-t3)"}))
            } else {
                let fetched = if let (Some(p), true) = (probe.port, probe.running) {
                    match service_caps(p, None).await {
                        Ok(c) => Ok(c),
                        Err(_) => direct_caps(&state).await,
                    }
                } else {
                    direct_caps(&state).await
                };
                match fetched {
                    Ok(c) => {
                        let prov = setup::format_providers(&c);
                        (Caps::Got(c), prov)
                    }
                    Err(e) => {
                        let msg = format!("T3 unreachable ({e:#})");
                        (Caps::Failed(msg.clone()), json!({"error": msg}))
                    }
                }
            };
            let out = setup::detect_json(&setup::DetectInputs {
                folders: &folders,
                env: &env,
                bundle: &bundle,
                root: &root,
                listed: &listed,
                caps: &caps,
                providers,
                inspan: probe.json,
            })?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        SetupCmd::Write { repo, skills, unset, replace, asked, repo_config, no_t3, port, state, thread: _ } => {
            let root = repo_root(repo.as_deref())?;
            let listed = setup::parse_listed(skills.as_deref());
            let mut stdin_buf = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut stdin_buf)?;
            let res = setup::write_config(
                &folders,
                &env,
                &bundle,
                &stdin_buf,
                &setup::WriteOpts { repo: root.clone(), listed: listed.clone(), unset, replace, asked, repo_config },
            )?;
            println!("wrote {}", res.path.display());
            for w in &res.warnings {
                println!("warn: {w}");
            }
            let caps = if no_t3 {
                Caps::Unchecked
            } else {
                let port_num = port
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::parse::<u16>)
                    .transpose()
                    .ok()
                    .flatten()
                    .unwrap_or(setup::DEFAULT_PORT);
                match service_caps(port_num, None).await {
                    Ok(c) => Caps::Got(c),
                    Err(_) => match direct_caps(&state).await {
                        Ok(c) => Caps::Got(c),
                        Err(_) => Caps::Unchecked,
                    },
                }
            };
            let enabled = Enabled::load(&folders.claude, &root);
            let resolved =
                Resolved::build(&Inputs { folders: &folders, root: &root, listed: &listed, enabled: &enabled });
            let eff = resolved.all(&caps);
            for p in resolved.problems() {
                println!("config problem (ignored): {p}");
            }
            for line in slots::report_lines(&eff) {
                println!("{line}");
            }
        }
        SetupCmd::Rule => {
            for line in setup::apply_rule(&env, &bundle)? {
                println!("{line}");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

async fn run(cli: Cli) -> Result<ExitCode> {
    match cli.cmd {
        #[cfg(all(unix, feature = "unridden"))]
        Cmd::SidepullWorker(worker) => {
            worker.serve().await?;
        }
        Cmd::ComponentWorker {
            command: ComponentWorker::Prepare { state, config, active, previous, previous_hash },
        } => {
            inspan::unridden::pair::prepare(&state_dir(&state), &config, active, previous, previous_hash).await?;
        }
        Cmd::Serve { port, state, no_watcher, log_file } => {
            let takeover = state.state_dir.is_none().then(take_over_legacy_state);
            init_logging(log_file.as_deref())?;
            match takeover {
                Some(Ok(Some((from, to)))) => {
                    tracing::info!(from = %from.display(), to = %to.display(), "moved the legacy state directory");
                }
                Some(Err(e)) => tracing::warn!("legacy state directory takeover: {e:#}"),
                _ => {}
            }
            let zone = inspan::clock::local_zone();
            tracing::info!(time_zone = zone.iana_name().unwrap_or("unnamed"), "showing local times");
            if log_file.is_some() {
                release_own_console();
            }
            let (app, _) = build(&state)?;
            app.wf.refresh_skills();
            app.wf.set_usage_source(Some(Arc::new(T3Usage::production())));
            let (listener, addr) =
                server::bind(port.port).await.with_context(|| format!("binding 127.0.0.1:{}", port.port))?;
            if let Some(manager) = app.wf.unridden()
                && let Err(error) = manager.resume_pair().await
            {
                manager.recover_pair().await?;
                return Err(error);
            }
            if let (Some(manager), Ok(exe)) = (app.wf.unridden(), std::env::current_exe()) {
                manager.catch_up(&exe);
            }
            tracing::info!(%addr, store = %app.store.path().display(), "inspan serving MCP at /mcp");
            tokio::spawn(warm_up(app.clone()));
            if port.port != 0 {
                app.wf.set_updater(
                    inspan::board_update::Updater::new(
                        state_dir(&state),
                        port.port,
                        std::env::current_exe()?,
                        Arc::new(inspan::board_update::Detached),
                    )
                    .also_lock(platform::state_dir()),
                );
            }
            release::watch::spawn(app.wf.clone(), state_dir(&state));
            if !no_watcher {
                watcher::spawn(app.clone());
            }
            server::run(app, listener, shutdown_signal(), server::Grace::default()).await?;
        }
        Cmd::Stdio { state, watcher: with_watcher } => {
            init_logging(None)?;
            let caller = inspan::mcp::caller_from_header(std::env::var("T3CODE_THREAD_ID").ok().as_deref());
            if caller.is_none() && std::env::var(inspan::codex_mcp::REQUIRE_THREAD).as_deref() == Ok("1") {
                server::stdio(None, None).await?;
                return Ok(ExitCode::SUCCESS);
            }
            let (app, _) = build(&state)?;
            app.wf.refresh_skills();
            app.wf.set_usage_source(Some(Arc::new(T3Usage::production())));
            tokio::spawn(warm_up(app.clone()));
            if with_watcher {
                watcher::spawn(app.clone());
            }
            server::stdio(Some(app.clone()), caller).await?;
            app.upstreams.shutdown().await;
        }
        Cmd::Auth { state } => {
            let (_, t3) = build(&state)?;
            let tok = t3.force_acquire().await?;
            let when = parse_ts(&tok.expires_at).map(local_datetime).unwrap_or(tok.expires_at);
            println!("T3 session acquired; expires {when}");
        }
        Cmd::Status { port } => {
            let v: Value = reqwest::Client::builder()
                .no_proxy()
                .build()?
                .get(format!("http://127.0.0.1:{}/healthz", port.port))
                .send()
                .await
                .with_context(|| not_serving(port.port))?
                .json()
                .await?;
            println!("{}", serde_json::to_string_pretty(&v)?);
        }
        Cmd::Exec { file, port, session, timeout_ms, thread } => {
            let mut args = json!({"code": read_source(&file)?});
            if let Some(s) = session {
                args["session"] = json!(s);
            }
            if let Some(t) = timeout_ms {
                args["timeout_ms"] = json!(t);
            }
            let (is_error, text) = call_service(port.port, "execute", args, thread.as_deref(), None).await?;
            println!("{text}");
            return Ok(if is_error { ExitCode::FAILURE } else { ExitCode::SUCCESS });
        }
        Cmd::Search { file, port } => {
            let (is_error, text) =
                call_service(port.port, "search", json!({"code": read_source(&file)?}), None, None).await?;
            println!("{text}");
            return Ok(if is_error { ExitCode::FAILURE } else { ExitCode::SUCCESS });
        }
        Cmd::Types { from, state } => {
            let tools: Vec<Value> = match from {
                Some(p) => serde_json::from_str(&std::fs::read_to_string(&p)?)?,
                None => {
                    let store = Store::open(&state_dir(&state))?;
                    let cached = store
                        .meta_get("t3_tools")?
                        .context("no cached T3 tool list; run `inspan serve` once or pass --from <tools.json>")?;
                    serde_json::from_str(&cached)?
                }
            };
            let mut cat = Catalog::build(&tools);
            cat.entries.push(inspan::catalog::typesafe_ask());
            let decls = cat.declarations();
            println!("{decls}");
            let raw = serde_json::to_string(&tools)?.len();
            eprintln!(
                "{} T3 tools + {} built-ins: {} chars of declarations (~{} tokens) vs {} chars of raw tool JSON (~{} tokens)",
                cat.t3_names.len(),
                cat.entries.len() - cat.t3_names.len(),
                decls.len(),
                decls.len() / 4,
                raw,
                raw / 4
            );
        }
        Cmd::Update { check, tag, no_restart, progress, strict_provenance, token_withheld, port, state } => {
            let state_dir = state_dir(&state);
            upgrade::run(upgrade::Opts {
                check,
                tag,
                port: port.port,
                restart: !no_restart,
                progress: progress.map(|id| inspan::board_update::Reporter::new(state_dir.clone(), id)),
                strict_provenance,
                token_withheld,
                state_dir,
            })
            .await?;
        }
        Cmd::Skills { cmd } => return run_skills(cmd),
        Cmd::Setup { cmd } => return run_setup(cmd).await,
        Cmd::Config { cmd } => return run_config(cmd).await,
        Cmd::Board { cmd } => return run_board(cmd),
        Cmd::Upstream { cmd } => return run_upstream(cmd).await,
        Cmd::GithubApp { cmd } => return run_github_app(cmd).await,
        Cmd::Slots { repo, json, profile, files, no_t3, port, thread } => {
            return run_slots(repo, json, no_t3, port.port, thread, ProfilePick { profile, files }).await;
        }
        Cmd::Doctor { repo, json, no_t3, resolve, repair, port, state, thread } => {
            return run_doctor(DoctorArgs { repo, json, no_t3, resolve, repair, port: port.port, state, thread }).await;
        }
        Cmd::Migrate { repo } => return run_migrate(repo),
        Cmd::Bench { n, tools } => bench::run(n, tools.as_deref()).await?,
        Cmd::CodexMcpRemove => {
            let env = steps::Env::from_env()?;
            inspan::codex_mcp::update(&inspan::codex_mcp::config_path(&env.codex), env.codex_bin(), true)?;
        }
        Cmd::McpUpdate => return run_mcp_update(),
        Cmd::AntigravityMcp { remove, bin } => return run_antigravity_mcp(remove, bin),
    }
    Ok(ExitCode::SUCCESS)
}

fn run_mcp_update() -> Result<ExitCode> {
    let env = steps::Env::from_env()?;
    let done = steps::update_entries(&env)?;
    for line in &done.lines {
        println!("{line}");
    }
    for w in &done.warnings {
        eprintln!("Warning: {w}");
    }
    Ok(ExitCode::SUCCESS)
}

fn run_antigravity_mcp(remove: bool, bin: Option<PathBuf>) -> Result<ExitCode> {
    let mut env = steps::Env::from_env()?;
    if let Some(b) = bin {
        env.bin = b;
    }
    let targets = steps::antigravity_targets(&env);
    if remove {
        let mut failed = false;
        let tools_prefix = format!("mcpServers.{}.tools", steps::MCP_NAME);
        for t in targets {
            match t.status {
                steps::AntigravityState::Current | steps::AntigravityState::Stale => {
                    match steps::remove_antigravity(&t.path) {
                        Ok(true) => println!("Removed {} for Antigravity from {}", steps::MCP_NAME, t.path.display()),
                        Ok(false) => {}
                        Err(e) => {
                            eprintln!(
                                "Warning: could not update Antigravity MCP config at {} ({e:#}); left as is.",
                                t.path.display()
                            );
                            failed = true;
                        }
                    }
                }
                steps::AntigravityState::Missing | steps::AntigravityState::Conflict => {}
                steps::AntigravityState::Problem => {
                    if t.problem.as_deref().is_some_and(|p| p.starts_with(&tools_prefix)) {
                        match steps::remove_antigravity(&t.path) {
                            Ok(true) => {
                                println!("Removed {} for Antigravity from {}", steps::MCP_NAME, t.path.display())
                            }
                            Ok(false) => {}
                            Err(e) => {
                                eprintln!(
                                    "Warning: could not update Antigravity MCP config at {} ({e:#}); left as is.",
                                    t.path.display()
                                );
                                failed = true;
                            }
                        }
                    } else {
                        let why = t.problem.as_deref().unwrap_or("invalid JSON");
                        eprintln!(
                            "Warning: could not update Antigravity MCP config at {} ({why}); left as is.",
                            t.path.display()
                        );
                    }
                }
            }
        }
        return Ok(if failed { ExitCode::from(2) } else { ExitCode::SUCCESS });
    }
    let mut wrote = false;
    for t in targets {
        match t.status {
            steps::AntigravityState::Missing | steps::AntigravityState::Stale => {
                match steps::write_antigravity(&t.path, &env.bin) {
                    Ok(true) => {
                        println!("Registered {} for Antigravity in {}", steps::MCP_NAME, t.path.display());
                        wrote = true;
                    }
                    Ok(false) => {}
                    Err(e) => eprintln!(
                        "Warning: could not update Antigravity MCP config at {} ({e:#}); left as is.",
                        t.path.display()
                    ),
                }
            }
            steps::AntigravityState::Conflict => {
                println!(
                    "Antigravity already has an incompatible MCP server named {} in {}; left as is.",
                    steps::MCP_NAME,
                    t.path.display()
                );
            }
            steps::AntigravityState::Problem => {
                let why = t.problem.as_deref().unwrap_or("invalid JSON");
                eprintln!(
                    "Warning: could not update Antigravity MCP config at {} ({why}); left as is.",
                    t.path.display()
                );
            }
            steps::AntigravityState::Current => {}
        }
    }
    if wrote {
        println!("Note: {}", steps::ANTIGRAVITY_CAVEAT);
    }
    Ok(ExitCode::SUCCESS)
}

fn github_app(state: &StateArgs) -> Result<Option<GithubApp>> {
    let path = config::default_path();
    let Some(app) = Config::load(&path)?.github_app else {
        return Ok(None);
    };
    Ok(Some(GithubApp::new(&app, GithubApp::cache_path(&state_dir(state)))?))
}

async fn credential_token(
    request: &github_app::CredentialRequest,
    state: &StateArgs,
) -> Result<github_app::InstallationToken, String> {
    let (owner, name) = match request.github_owner() {
        Some(owner) => (owner.to_string(), request.github_repo().map(str::to_string)),
        None if request.path.is_some() => return Err("git named no repository owner on github.com".into()),
        None => match agent_github::checkout_owner() {
            agent_github::Target::Repo { owner, name } => (owner, name),
            _ => return Err("git named no repository, and this checkout's remotes name no one github.com owner".into()),
        },
    };
    let names: Vec<&str> = name.as_deref().into_iter().collect();
    let config = Config::load(&config::default_path()).map_err(|e| format!("{e:#}"))?;
    if config.github_app.is_some() {
        agent_github::helper_chain_check()?;
    }
    let cache = GithubApp::cache_path(&state_dir(state));
    match github_app::route(config.github_app.as_ref(), cache, &owner, &names, jiff::Timestamp::now()).await {
        Route::App(token) if request.path.is_none() && !token.all_repos => Err(format!(
            "git named no repository, and the GitHub App's installation on {owner} covers selected repositories only; set credential.https://github.com.useHttpPath"
        )),
        Route::App(token) if name.is_none() && !token.all_repos => Err(format!(
            "git named no repository, and the GitHub App's installation on {owner} covers selected repositories only"
        )),
        Route::App(token) => Ok(token),
        Route::User(reason) | Route::Known(reason) => Err(reason),
    }
}

async fn run_github_app(cmd: GithubAppCmd) -> Result<ExitCode> {
    match cmd {
        GithubAppCmd::Token { owner, repo, read_only, state } => {
            let access = if read_only { github_app::Access::Read } else { github_app::Access::Full };
            let (owner, name) = match (owner, repo) {
                (Some(owner), _) => (owner, None),
                (None, Some(repo)) => match github_app::split_repo(&repo) {
                    Some((owner, name)) => (owner.to_string(), Some(name.to_string())),
                    None => bail!("--repo {repo:?} is not OWNER/NAME"),
                },
                (None, None) => bail!("name --owner or --repo"),
            };
            let Some(app) = github_app(&state)? else {
                bail!("githubApp is not set in {}; see the GitHub App guide", config::default_path().display());
            };
            let now = jiff::Timestamp::now();
            let Some(token) = app.token_with(&owner, now, access).await? else {
                bail!("the GitHub App has no installation on {owner}");
            };
            if let Some(name) = name.as_deref()
                && let Some(name) = app.unreachable(&token, &owner, &[name], true, now).await?
            {
                bail!("{}", github_app::unreachable_reason(&owner, &name));
            }
            if let Some(w) = &token.warning {
                eprintln!("warning: {w}");
            }
            println!("{}", token.token.expose());
            Ok(ExitCode::SUCCESS)
        }
        GithubAppCmd::Credential { operation, state } => {
            let mut input = Vec::new();
            let read = std::io::Read::read_to_end(&mut std::io::stdin(), &mut input);
            if operation != "get" || !github_app::agent_session() {
                return Ok(ExitCode::SUCCESS);
            }
            if let Some(note) = github_app::ignored_opt_out() {
                eprintln!("{note}");
            }
            let request = github_app::CredentialRequest::parse(&String::from_utf8_lossy(&input));
            let answer = match read {
                Err(e) => Err(format!("reading git's request: {e}")),
                Ok(_) if request.is_gist() => Err("the GitHub App cannot reach gists".into()),
                Ok(_) if !request.is_github() => return Ok(ExitCode::SUCCESS),
                Ok(_) if std::str::from_utf8(&input).is_err() => Err("git's request is not UTF-8".into()),
                Ok(_) => credential_token(&request, &state).await,
            };
            match answer {
                Ok(token) => {
                    if let Some(w) = &token.warning {
                        eprintln!("inspan github-app: warning: {}", github_app::redact(w));
                    }
                    print!("{}", github_app::credential_answer(&token));
                }
                Err(why) => {
                    let hint = if request.is_github() {
                        ". If a branch push needs permission the App lacks, ask the owner with wf.exception and kind githubPush."
                    } else {
                        ""
                    };
                    eprintln!(
                        "{}{hint}",
                        github_app::fallback_line(&why, "git stops here instead of using your own GitHub login")
                    );
                    print!("{}", github_app::CREDENTIAL_QUIT);
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        GithubAppCmd::Setup { remove, if_configured, bin_dir } => {
            let exe = std::env::current_exe().context("finding the inspan binary")?;
            let bin_dir = match bin_dir {
                Some(d) => d,
                None => exe.parent().map(Path::to_path_buf).context("finding the inspan binary's folder")?,
            };
            let said = if remove {
                let mut said = agent_github::unlink_gh(&bin_dir, &exe)?;
                said.extend(agent_github::unwire_git()?);
                if said.is_empty() {
                    said.push("Nothing to undo: agents' gh and git were not routed through the App".into());
                }
                said
            } else {
                if Config::load(&config::default_path())?.github_app.is_none() {
                    if if_configured {
                        return Ok(ExitCode::SUCCESS);
                    }
                    bail!("githubApp is not set in {}; see the GitHub App guide", config::default_path().display());
                }
                let mut said = agent_github::link_gh(&bin_dir, &exe)?;
                said.extend(agent_github::wire_git(&exe)?);
                said
            };
            for line in said {
                println!("{line}");
            }
            if !remove && let Some(warning) = agent_github::plaintext_token_warning() {
                eprintln!("{warning}");
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

const RUNTIME_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

fn finish_runtime(rt: tokio::runtime::Runtime, grace: std::time::Duration) {
    let started = std::time::Instant::now();
    rt.shutdown_timeout(grace);
    let took = started.elapsed();
    if took >= grace {
        let ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
        tracing::warn!(ms, "shutdown: the runtime stop reached its deadline; some tasks may still be running");
    }
}

fn main() -> ExitCode {
    platform::adopt_legacy_env();
    #[cfg(all(unix, feature = "unridden"))]
    if matches!(
        std::env::args_os().nth(1).as_deref().and_then(std::ffi::OsStr::to_str),
        Some("sidepull-worker" | "unridden-worker")
    ) {
        // SAFETY: before Tokio starts, this child is single-threaded. The template must use the board's system date.
        unsafe { std::env::remove_var("TZ") };
    }
    match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => {
            let code = rt.block_on(cli_main());
            finish_runtime(rt, RUNTIME_GRACE);
            tracing::info!("shutdown: done");
            code
        }
        Err(e) => {
            eprintln!("{}: cannot start the async runtime: {e}", platform::invoked_name());
            ExitCode::FAILURE
        }
    }
}

async fn cli_main() -> ExitCode {
    if agent_github::invoked_as_gh() {
        return agent_github::run_gh().await;
    }
    let name = platform::invoked_name();
    if name == platform::LEGACY_BIN {
        eprintln!("{}", platform::deprecation_notice());
    }
    let parsed = Cli::command().name(name).bin_name(name).try_get_matches().and_then(|m| Cli::from_arg_matches(&m));
    let cli = match parsed {
        Ok(cli) => cli,
        Err(e) => {
            use clap::error::ErrorKind;
            let shown = matches!(
                e.kind(),
                ErrorKind::DisplayHelp
                    | ErrorKind::DisplayVersion
                    | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
            );
            let _ = e.print();
            if shown {
                print_update_notice().await;
            }
            return ExitCode::from(u8::try_from(e.exit_code()).unwrap_or(2));
        }
    };
    match run(cli).await {
        Ok(code) => code,
        Err(e) => {
            if LOGS_TO_FILE.load(std::sync::atomic::Ordering::Relaxed) {
                tracing::error!("{name}: {e:#}");
            }
            eprintln!("{name}: {e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    #[cfg(all(unix, feature = "unridden"))]
    #[test]
    fn both_worker_spellings_start_the_same_server() {
        use clap::Parser;
        for name in ["sidepull-worker", "unridden-worker"] {
            let parsed = super::Cli::try_parse_from([
                "inspan",
                name,
                "--uds",
                "socket",
                "--manifest",
                "manifest",
                "--worker",
                "worker",
                "--model-path",
                "model",
                "--model-sha256",
                "digest",
                "--request-timeout",
                "30",
                "--startup-timeout",
                "600",
            ])
            .unwrap();
            assert!(matches!(parsed.cmd, super::Cmd::SidepullWorker(_)));
        }
    }

    #[test]
    fn finishing_the_runtime_does_not_wait_out_blocking_work() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let (started, running) = std::sync::mpsc::channel();
        rt.spawn_blocking(move || {
            started.send(()).unwrap();
            std::thread::sleep(Duration::from_secs(60));
        });
        running.recv().unwrap();
        let at = Instant::now();
        super::finish_runtime(rt, Duration::from_millis(200));
        assert!(at.elapsed() < Duration::from_secs(5), "took {:?}", at.elapsed());
    }
}
