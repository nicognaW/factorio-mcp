//! Persistent app configuration, Factorio `config.ini` RCON detection/editing,
//! and AI client config snippet generation (Claude Desktop, Cursor, Claude Code).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::{Error, Result};
use crate::library;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    pub rcon_host: String,
    pub rcon_port: u16,
    pub rcon_password: String,
    pub rcon_timeout_secs: f64,
    pub read_only: bool,
    /// Achievement-safe offline mode: guarantees 0 RCON connections and 0 /sc commands.
    pub offline: bool,
    /// Optional Factorio static `data/` directory for zero-RCON locale lookups.
    pub factorio_data_dir: String,
    pub library_root: String,
    pub script_output: String,
    pub http_host: String,
    pub http_port: u16,
    pub factorio_config_ini: String,
    pub onboarding_completed: bool,
    pub dark_mode: Option<bool>,
    /// Enable in-game pure-cosmetic LuaRendering scan boxes & highlights (zero-cheat).
    pub stream_in_game_fx: bool,
    /// Human-like visual pacing delay per AI step in milliseconds (0 = instant, 600 = stream smooth, 1200 = slow narration).
    pub stream_pacing_ms: u64,
    /// Optional local port for the built-in auto-reconnecting OBS Browser Source overlay (`127.0.0.1:<port>/obs`, `/obs/widget`).
    #[serde(default)]
    pub obs_port: Option<u16>,
    /// Hide high-frequency polling calls (`ai_status`, `find_entities`, `factorio_status`, ...) in the OBS overlay by default.
    #[serde(default = "default_true")]
    pub obs_filter_noise: bool,
    /// Optional persisted GUI start page ("onboarding"|"stream"|"config"|"debugger"|"blueprint"|"logs").
    #[serde(default)]
    pub start_page: Option<String>,
    /// Optional persisted GUI window position [x, y].
    #[serde(default)]
    pub window_pos: Option<[i32; 2]>,
    /// Optional persisted GUI window size [width, height].
    #[serde(default)]
    pub window_size: Option<[u32; 2]>,
}

fn default_true() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        let detected_ini = detect_factorio_config_ini()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self {
            rcon_host: std::env::var("FACTORIO_RCON_HOST").unwrap_or_else(|_| "127.0.0.1".into()),
            rcon_port: std::env::var("FACTORIO_RCON_PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(27015),
            rcon_password: std::env::var("FACTORIO_RCON_PASSWORD").unwrap_or_default(),
            rcon_timeout_secs: std::env::var("FACTORIO_RCON_TIMEOUT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(30.0),
            read_only: std::env::var("FACTORIO_MCP_READ_ONLY")
                .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
                .unwrap_or(false),
            offline: std::env::var("FACTORIO_MCP_OFFLINE")
                .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
                .unwrap_or(false),
            factorio_data_dir: crate::offline_data::detect_factorio_data_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            library_root: library::default_root().to_string_lossy().into_owned(),
            script_output: default_script_output().to_string_lossy().into_owned(),
            http_host: "127.0.0.1".into(),
            http_port: 8765,
            factorio_config_ini: detected_ini,
            onboarding_completed: false,
            dark_mode: None,
            stream_in_game_fx: std::env::var("FACTORIO_MCP_STREAM_FX")
                .map(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off"))
                .unwrap_or(true),
            stream_pacing_ms: std::env::var("FACTORIO_MCP_STREAM_PACING_MS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0),
            obs_port: std::env::var("FACTORIO_MCP_OBS_PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .filter(|&p| p > 0),
            obs_filter_noise: true,
            start_page: None,
            window_pos: None,
            window_size: None,
        }
    }
}

impl AppConfig {
    pub fn config_file_path() -> PathBuf {
        if let Some(proj) = directories::ProjectDirs::from("io", "factorio-mcp", "factorio-mcp") {
            return proj.config_dir().join("config.json");
        }
        directories::BaseDirs::new()
            .map(|d| d.home_dir().join(".factorio-mcp").join("config.json"))
            .unwrap_or_else(|| PathBuf::from("factorio-mcp-config.json"))
    }

    pub fn load() -> Self {
        let path = Self::config_file_path();
        if let Ok(text) = fs::read_to_string(&path)
            && let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&text)
        {
            if cfg.factorio_config_ini.is_empty()
                && let Some(p) = detect_factorio_config_ini()
            {
                cfg.factorio_config_ini = p.to_string_lossy().into_owned();
            }
            if cfg.library_root.is_empty() {
                cfg.library_root = library::default_root().to_string_lossy().into_owned();
            }
            if cfg.script_output.is_empty() {
                cfg.script_output = default_script_output().to_string_lossy().into_owned();
            }
            return cfg;
        }
        Self::default()
    }

    pub fn save(&self) -> Result<PathBuf> {
        let path = Self::config_file_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self)?;
        fs::write(&path, body)?;
        Ok(path)
    }

    /// Resolve sibling `factorio-mcp` CLI binary path (for AI client config exports).
    pub fn mcp_binary_path() -> String {
        let exe_name = if cfg!(windows) {
            "factorio-mcp.exe"
        } else {
            "factorio-mcp"
        };
        if let Ok(cur) = std::env::current_exe() {
            let sibling = cur.with_file_name(exe_name);
            if sibling.exists() {
                return sibling.to_string_lossy().into_owned();
            }
            if let Some(name) = cur.file_name().and_then(|n| n.to_str())
                && name.starts_with("factorio-mcp")
                && !name.contains("gui")
            {
                return cur.to_string_lossy().into_owned();
            }
            return sibling.to_string_lossy().into_owned();
        }
        exe_name.to_owned()
    }

    pub fn claude_desktop_json(&self) -> String {
        let bin = Self::mcp_binary_path();
        let mut env = serde_json::Map::new();
        env.insert("FACTORIO_RCON_HOST".into(), json!(self.rcon_host));
        env.insert("FACTORIO_RCON_PORT".into(), json!(self.rcon_port.to_string()));
        env.insert("FACTORIO_RCON_PASSWORD".into(), json!(self.rcon_password));
        if self.read_only {
            env.insert("FACTORIO_MCP_READ_ONLY".into(), json!("true"));
        }
        if !self.library_root.trim().is_empty() {
            env.insert("FACTORIO_MCP_LIBRARY".into(), json!(self.library_root));
        }
        let doc = json!({
            "mcpServers": {
                "factorio": {
                    "command": bin,
                    "args": [],
                    "env": env
                }
            }
        });
        serde_json::to_string_pretty(&doc).unwrap_or_default()
    }

    pub fn cursor_mcp_json(&self) -> String {
        // Cursor uses the same mcpServers schema in ~/.cursor/mcp.json
        self.claude_desktop_json()
    }

    pub fn claude_code_command(&self) -> String {
        let bin = Self::mcp_binary_path();
        let mut parts = vec![
            "claude mcp add factorio".to_owned(),
            format!("-e FACTORIO_RCON_HOST={}", self.rcon_host),
            format!("-e FACTORIO_RCON_PORT={}", self.rcon_port),
            format!("-e FACTORIO_RCON_PASSWORD={}", self.rcon_password),
        ];
        if self.read_only {
            parts.push("-e FACTORIO_MCP_READ_ONLY=true".into());
        }
        parts.push(format!("-- \"{bin}\""));
        parts.join(" ")
    }

    pub fn http_endpoint_url(&self) -> String {
        format!("http://{}:{}/mcp", self.http_host, self.http_port)
    }

    pub fn headless_server_command(&self) -> String {
        format!(
            "factorio --start-server save.zip --rcon-port {} --rcon-password \"{}\"",
            self.rcon_port,
            if self.rcon_password.is_empty() {
                "your-secret-password"
            } else {
                &self.rcon_password
            }
        )
    }
}

pub fn default_script_output() -> PathBuf {
    if let Ok(env) = std::env::var("FACTORIO_SCRIPT_OUTPUT")
        && !env.trim().is_empty()
    {
        return library::expand_tilde(&env);
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(d) = directories::BaseDirs::new() {
            return d
                .home_dir()
                .join("Library/Application Support/factorio/script-output");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("Factorio").join("script-output");
        }
    }
    directories::BaseDirs::new()
        .map(|d| d.home_dir().join(".factorio").join("script-output"))
        .unwrap_or_else(|| PathBuf::from("script-output"))
}

/// Auto-detect Factorio's user `config.ini` path for the current OS.
pub fn detect_factorio_config_ini() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(appdata).join("Factorio/config/config.ini"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(d) = directories::BaseDirs::new() {
            candidates.push(
                d.home_dir()
                    .join("Library/Application Support/factorio/config/config.ini"),
            );
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(d) = directories::BaseDirs::new() {
            candidates.push(d.home_dir().join(".factorio/config/config.ini"));
        }
    }
    for c in &candidates {
        if c.exists() {
            return Some(c.clone());
        }
    }
    candidates.into_iter().next()
}

#[derive(Debug, Clone, Default)]
pub struct FactorioIniStatus {
    pub path: PathBuf,
    pub exists: bool,
    pub socket: Option<String>,
    pub password: Option<String>,
    pub socket_commented: bool,
    pub password_commented: bool,
}

/// Inspect a Factorio `config.ini` for `local-rcon-socket` and `local-rcon-password` under `[other]`.
pub fn inspect_factorio_ini(path: &Path) -> FactorioIniStatus {
    let mut status = FactorioIniStatus {
        path: path.to_path_buf(),
        exists: path.exists(),
        ..Default::default()
    };
    let Ok(content) = fs::read_to_string(path) else {
        return status;
    };
    let mut in_other = false;
    for raw in content.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_other = line.eq_ignore_ascii_case("[other]");
            continue;
        }
        if !in_other {
            continue;
        }
        if let Some(rest) = line.strip_prefix("local-rcon-socket=") {
            status.socket = Some(rest.trim().to_owned());
            status.socket_commented = false;
        } else if line.starts_with("; local-rcon-socket=") || line.starts_with(";local-rcon-socket=") {
            if status.socket.is_none() {
                status.socket_commented = true;
            }
        } else if let Some(rest) = line.strip_prefix("local-rcon-password=") {
            status.password = Some(rest.trim().to_owned());
            status.password_commented = false;
        } else if line.starts_with("; local-rcon-password=") || line.starts_with(";local-rcon-password=") {
            if status.password.is_none() {
                status.password_commented = true;
            }
        }
    }
    status
}

/// Compute updated `config.ini` content with `local-rcon-socket` and `local-rcon-password`
/// set under `[other]`, preserving all comments and unrelated keys.
pub fn patch_factorio_ini_content(original: &str, socket: &str, password: &str) -> String {
    let newline = if original.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = if original.is_empty() {
        Vec::new()
    } else {
        original.lines().map(ToOwned::to_owned).collect()
    };

    let mut other_start: Option<usize> = None;
    let mut other_end: usize = lines.len();
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            if t.eq_ignore_ascii_case("[other]") {
                other_start = Some(idx);
            } else if other_start.is_some() {
                other_end = idx;
                break;
            }
        }
    }

    let sock_line = format!("local-rcon-socket={socket}");
    let pass_line = format!("local-rcon-password={password}");

    if let Some(start) = other_start {
        let mut replaced_sock = false;
        let mut replaced_pass = false;
        for line in &mut lines[start + 1..other_end] {
            let t = line.trim();
            let stripped = t.trim_start_matches(';').trim_start_matches('#').trim();
            if stripped.starts_with("local-rcon-socket=") {
                if !replaced_sock {
                    *line = sock_line.clone();
                    replaced_sock = true;
                }
            } else if stripped.starts_with("local-rcon-password=") {
                if !replaced_pass {
                    *line = pass_line.clone();
                    replaced_pass = true;
                }
            }
        }
        let mut insert_at = other_end;
        if !replaced_sock {
            lines.insert(insert_at, sock_line);
            insert_at += 1;
        }
        if !replaced_pass {
            lines.insert(insert_at, pass_line);
        }
    } else {
        if !lines.is_empty() && !lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push("[other]".into());
        lines.push(sock_line);
        lines.push(pass_line);
    }

    let mut out = lines.join(newline);
    out.push_str(newline);
    out
}

/// Safely write `local-rcon-socket` & `local-rcon-password` into Factorio's `config.ini`,
/// creating a `.bak` backup alongside it when the file already exists.
pub fn write_factorio_ini(path: &Path, host: &str, port: u16, password: &str) -> Result<Option<PathBuf>> {
    if password.trim().is_empty() {
        return Err(Error::Config(
            "RCON 密码不能为空（请先设置一个密码再写入 config.ini）".into(),
        ));
    }
    let socket = format!("{host}:{port}");
    let (original, backup) = if path.exists() {
        let content = fs::read_to_string(path)?;
        let bak = path.with_extension("ini.factorio-mcp.bak");
        fs::write(&bak, &content)?;
        (content, Some(bak))
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        (String::new(), None)
    };
    let updated = patch_factorio_ini_content(&original, &socket, password);
    fs::write(path, updated)?;
    Ok(backup)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiClientKind {
    ClaudeDesktop,
    Cursor,
}

impl AiClientKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::ClaudeDesktop => "Claude Desktop",
            Self::Cursor => "Cursor",
        }
    }

    pub fn config_path(self) -> Option<PathBuf> {
        match self {
            Self::ClaudeDesktop => {
                #[cfg(target_os = "windows")]
                {
                    if let Ok(appdata) = std::env::var("APPDATA") {
                        return Some(
                            PathBuf::from(appdata)
                                .join("Claude")
                                .join("claude_desktop_config.json"),
                        );
                    }
                }
                #[cfg(target_os = "macos")]
                {
                    if let Some(d) = directories::BaseDirs::new() {
                        return Some(
                            d.home_dir()
                                .join("Library/Application Support/Claude/claude_desktop_config.json"),
                        );
                    }
                }
                #[cfg(all(unix, not(target_os = "macos")))]
                {
                    if let Some(d) = directories::BaseDirs::new() {
                        return Some(
                            d.home_dir()
                                .join(".config/Claude/claude_desktop_config.json"),
                        );
                    }
                }
                None
            }
            Self::Cursor => directories::BaseDirs::new()
                .map(|d| d.home_dir().join(".cursor").join("mcp.json")),
        }
    }
}

/// Safely merge `mcpServers.factorio` into Claude Desktop's or Cursor's JSON config,
/// creating a `.factorio-mcp.bak` backup if the file already exists and preserving all
/// other configured MCP servers.
pub fn install_mcp_client_config(
    cfg: &AppConfig,
    client: AiClientKind,
    override_path: Option<&Path>,
) -> Result<(PathBuf, Option<PathBuf>)> {
    let path = match override_path {
        Some(p) => p.to_path_buf(),
        None => client
            .config_path()
            .ok_or_else(|| Error::Config(format!("cannot determine {} config path", client.display_name())))?,
    };

    let (mut root, backup) = if path.exists() {
        let raw = fs::read_to_string(&path)?;
        let bak = path.with_extension("json.factorio-mcp.bak");
        fs::write(&bak, &raw)?;
        let parsed: serde_json::Value = if raw.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&raw).map_err(|e| {
                Error::Config(format!(
                    "{} 配置文件 JSON 格式无效（已备份至 {}）：{e}",
                    path.display(),
                    bak.display()
                ))
            })?
        };
        (parsed, Some(bak))
    } else {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        (json!({}), None)
    };

    let Some(root_obj) = root.as_object_mut() else {
        return Err(Error::Config("existing client config root must be a JSON object".into()));
    };
    let servers = root_obj
        .entry("mcpServers")
        .or_insert_with(|| json!({}));
    if !servers.is_object() {
        *servers = json!({});
    }

    let bin = AppConfig::mcp_binary_path();
    let mut env = serde_json::Map::new();
    env.insert("FACTORIO_RCON_HOST".into(), json!(cfg.rcon_host));
    env.insert("FACTORIO_RCON_PORT".into(), json!(cfg.rcon_port.to_string()));
    env.insert("FACTORIO_RCON_PASSWORD".into(), json!(cfg.rcon_password));
    if cfg.read_only {
        env.insert("FACTORIO_MCP_READ_ONLY".into(), json!("true"));
    }
    if !cfg.library_root.trim().is_empty() {
        env.insert("FACTORIO_MCP_LIBRARY".into(), json!(cfg.library_root));
    }

    if let Some(servers_obj) = servers.as_object_mut() {
        servers_obj.insert(
            "factorio".into(),
            json!({
                "command": bin,
                "args": [],
                "env": env
            }),
        );
    }

    let out = serde_json::to_string_pretty(&root)?;
    fs::write(&path, format!("{out}\n"))?;
    Ok((path, backup))
}

/// Open a folder in the OS file manager (`explorer`, `open`, `xdg-open`).
pub fn open_folder_in_os(path: &Path) -> Result<()> {
    if !path.exists() {
        fs::create_dir_all(path)?;
    }
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(path);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(path);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path);
        c
    };
    cmd.spawn()?;
    Ok(())
}

/// Parse `host:port` string from Factorio's `local-rcon-socket`.
pub fn parse_socket_host_port(socket: &str) -> Option<(String, u16)> {
    let s = socket.trim();
    let (h, p) = s.rsplit_once(':')?;
    let port = p.trim().parse::<u16>().ok()?;
    let host = h.trim().trim_matches(['[', ']']);
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_owned(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_client_config_merges_without_clobbering() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("claude_desktop_config.json");
        fs::write(&target, r#"{"mcpServers":{"other":{"command":"foo"}}}"#).unwrap();
        let mut cfg = AppConfig::default();
        cfg.rcon_password = "pw".into();
        let (_, bak) = install_mcp_client_config(&cfg, AiClientKind::ClaudeDesktop, Some(&target)).unwrap();
        assert!(bak.is_some());
        let parsed: serde_json::Value = serde_json::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
        assert_eq!(parsed["mcpServers"]["other"]["command"], "foo");
        assert_eq!(parsed["mcpServers"]["factorio"]["env"]["FACTORIO_RCON_PASSWORD"], "pw");
    }

    #[test]
    fn patches_commented_config_ini() {
        let orig = "[path]\nread-data=__PATH__system-read-data__\n\n[other]\n; local-rcon-socket=\n; local-rcon-password=\nmax-threads=8\n\n[graphics]\nfullscreen=true\n";
        let patched = patch_factorio_ini_content(orig, "127.0.0.1:27015", "my-pass");
        assert!(patched.contains("\nlocal-rcon-socket=127.0.0.1:27015\n"));
        assert!(patched.contains("\nlocal-rcon-password=my-pass\n"));
        assert!(patched.contains("max-threads=8"));
        assert!(patched.contains("[graphics]\nfullscreen=true"));
    }

    #[test]
    fn appends_other_section_when_missing() {
        let orig = "[graphics]\nfullscreen=true\n";
        let patched = patch_factorio_ini_content(orig, "127.0.0.1:27015", "secret");
        assert!(patched.contains("[other]\nlocal-rcon-socket=127.0.0.1:27015\nlocal-rcon-password=secret\n"));
    }

    #[test]
    fn inspect_reads_active_values() {
        let dir = tempfile::tempdir().unwrap();
        let ini = dir.path().join("config.ini");
        write_factorio_ini(&ini, "127.0.0.1", 27115, "pass123").unwrap();
        let st = inspect_factorio_ini(&ini);
        assert!(st.exists);
        assert_eq!(st.socket.as_deref(), Some("127.0.0.1:27115"));
        assert_eq!(st.password.as_deref(), Some("pass123"));
    }
}
