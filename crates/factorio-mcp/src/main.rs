//! `factorio-mcp` headless CLI / MCP server entrypoint.

use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, ValueEnum};
use factorio_mcp::config::AppConfig;
use factorio_mcp::mcp;
use factorio_mcp::tools::FactorioService;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Transport {
    Stdio,
    StreamableHttp,
}

#[derive(Debug, Parser)]
#[command(
    name = "factorio-mcp",
    version,
    about = "Factorio 2.x MCP server (RCON + Lua, map data, blueprints, Helmod & mods)"
)]
struct Cli {
    /// Factorio RCON host
    #[arg(long, env = "FACTORIO_RCON_HOST")]
    host: Option<String>,

    /// Factorio RCON port
    #[arg(long, env = "FACTORIO_RCON_PORT")]
    port: Option<u16>,

    /// Factorio RCON password (prefer FACTORIO_RCON_PASSWORD env var)
    #[arg(long, env = "FACTORIO_RCON_PASSWORD")]
    password: Option<String>,

    /// Read-only mode: do not register write tools (still uses /sc for live reads)
    #[arg(long)]
    read_only: bool,

    /// Achievement-safe offline mode: guarantees 0 RCON connections and 0 /sc commands
    #[arg(long)]
    offline: bool,

    /// Optional Factorio static `data/` folder for zero-RCON locale (.cfg) lookups
    #[arg(long, env = "FACTORIO_DATA_DIR")]
    factorio_data: Option<PathBuf>,

    /// Local blueprint library folder
    #[arg(long, env = "FACTORIO_MCP_LIBRARY")]
    library: Option<PathBuf>,

    /// Factorio script-output folder (used by take_screenshot)
    #[arg(long, env = "FACTORIO_SCRIPT_OUTPUT")]
    script_output: Option<PathBuf>,

    /// RCON command timeout in seconds
    #[arg(long, env = "FACTORIO_RCON_TIMEOUT")]
    timeout: Option<f64>,

    /// Default AI Engineer agent_id for multi-agent co-op isolation (default: 'ai')
    #[arg(long, default_value = "ai", env = "FACTORIO_MCP_AGENT_ID")]
    agent_id: String,

    /// Enforce code_mode for physical actions: hides single-step ai_walk_to/ai_mine/ai_craft/ai_place/ai_transfer/ai_pickup from top-level tools/list so agents MUST batch workflows in Rhai scripts
    #[arg(long)]
    strict_code_mode: bool,

    /// MCP transport
    #[arg(long, value_enum, default_value = "stdio", env = "FACTORIO_MCP_TRANSPORT")]
    transport: Transport,

    /// Streamable HTTP bind host
    #[arg(long, default_value = "127.0.0.1")]
    http_host: String,

    /// Streamable HTTP bind port
    #[arg(long, default_value_t = 8765)]
    http_port: u16,

    /// Optional local port for the built-in auto-reconnecting OBS Browser Source overlay (127.0.0.1:<port>/obs & /obs/widget; 0 disables)
    #[arg(long, env = "FACTORIO_MCP_OBS_PORT")]
    obs_port: Option<u16>,

    /// Run ONLY the standalone OBS Browser Source overlay server (tails live-events.jsonl with zero RCON load)
    #[arg(long)]
    obs_only: bool,

    /// Test RCON connection and print server status JSON, then exit
    #[arg(long)]
    test_rcon: bool,
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let saved = AppConfig::load();

    let host = cli.host.unwrap_or(saved.rcon_host);
    let port = cli.port.unwrap_or(saved.rcon_port);
    let password = cli.password.or_else(|| {
        if saved.rcon_password.is_empty() {
            None
        } else {
            Some(saved.rcon_password)
        }
    });
    let env_ro = std::env::var("FACTORIO_MCP_READ_ONLY")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false);
    let read_only = cli.read_only || env_ro || saved.read_only;
    let env_off = std::env::var("FACTORIO_MCP_OFFLINE")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false);
    let offline = cli.offline || env_off || saved.offline;
    let factorio_data = cli.factorio_data.or_else(|| {
        if saved.factorio_data_dir.trim().is_empty() {
            factorio_mcp::offline_data::detect_factorio_data_dir()
        } else {
            Some(factorio_mcp::library::expand_tilde(&saved.factorio_data_dir))
        }
    });
    let library = cli.library.or_else(|| {
        if saved.library_root.trim().is_empty() {
            None
        } else {
            Some(factorio_mcp::library::expand_tilde(&saved.library_root))
        }
    });
    let script_output = cli.script_output.or_else(|| {
        if saved.script_output.trim().is_empty() {
            None
        } else {
            Some(factorio_mcp::library::expand_tilde(&saved.script_output))
        }
    });
    let env_strict = std::env::var("FACTORIO_MCP_STRICT_CODE_MODE")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false);
    let strict_code_mode = cli.strict_code_mode || env_strict;
    let timeout = cli.timeout.unwrap_or(saved.rcon_timeout_secs);

    let svc = Arc::new(
        FactorioService::new(
            host,
            port,
            password,
            read_only,
            library,
            script_output,
            timeout,
        )
        .with_offline_options(offline, factorio_data)
        .with_stream_options(saved.stream_in_game_fx, saved.stream_pacing_ms)
        .with_default_agent_id(cli.agent_id)
        .with_strict_code_mode(strict_code_mode),
    );

    if cli.test_rcon {
        match svc.call_tool("cli", "factorio_status", serde_json::json!({})).await {
            Ok(out) => {
                println!("{}", out.to_pretty_string());
                svc.close().await;
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("RCON check failed: {e}");
                svc.close().await;
                std::process::exit(1);
            }
        }
    }

    let obs_port = cli.obs_port.or(saved.obs_port).filter(|&p| p > 0);
    let _obs_guard = if let Some(op) = obs_port {
        match factorio_mcp::obs_overlay::spawn_obs_server(
            "127.0.0.1",
            op,
            None,
            saved.obs_filter_noise,
        )
        .await
        {
            Ok(h) => {
                eprintln!(
                    "OBS Browser Source (Rune WebGPU/WebGL2) listening at {} [recommended for livestream / play-while-watching: transparent overlay mode; full stage: {}?bg=solid&layout=stage; compact widget: {}]",
                    h.stage_url(),
                    h.stage_url(),
                    h.widget_url()
                );
                Some(h)
            }
            Err(e) => {
                eprintln!("warning: failed to start OBS overlay on port {op}: {e}");
                None
            }
        }
    } else {
        None
    };

    if cli.obs_only {
        if _obs_guard.is_none() {
            eprintln!("--obs-only requires --obs-port <PORT> (or FACTORIO_MCP_OBS_PORT)");
            std::process::exit(1);
        }
        let _ = tokio::signal::ctrl_c().await;
        return;
    }

    let res = match cli.transport {
        Transport::Stdio => mcp::serve_stdio(svc).await,
        Transport::StreamableHttp => {
            mcp::serve_http_until_ctrl_c(svc, &cli.http_host, cli.http_port).await
        }
    };

    if let Err(e) = res {
        eprintln!("factorio-mcp error: {e}");
        std::process::exit(1);
    }
}
