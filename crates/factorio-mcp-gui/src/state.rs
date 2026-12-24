//! Application state and async Tokio background worker bridge for the Rune GUI.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use factorio_mcp::blueprint as bp;
use factorio_mcp::config::{
    AiClientKind, AppConfig, FactorioIniStatus, inspect_factorio_ini, install_mcp_client_config,
    open_folder_in_os, parse_socket_host_port, write_factorio_ini,
};
use factorio_mcp::library::{Entry as LibraryEntry, Library};
use factorio_mcp::mcp::{HttpServerHandle, spawn_http_server};
use factorio_mcp::stream_feed::{
    self, BlueprintVisual, BomItemRow, BomVisual, StreamEvent, StreamPhase, VisualPayload,
    blueprint_visual_from_obj,
};
use factorio_mcp::tools::{FactorioService, LogEvent, ToolCategory, ToolSpec};
use rune::{AppHandle, TextEdit};
use rune_kit::PaneState;
use serde_json::{Value, json};
use tokio::sync::mpsc;

pub fn sample_blueprint_string() -> String {
    static SAMPLE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SAMPLE
        .get_or_init(|| {
            let ents = vec![
                json!({"name": "assembling-machine-2", "x": 1, "y": 1, "recipe": "iron-gear-wheel"}),
                json!({"name": "fast-inserter", "x": 0, "y": 2, "direction": "west"}),
                json!({"name": "fast-inserter", "x": 4, "y": 2, "direction": "west"}),
                json!({"name": "transport-belt", "x": 0, "y": 0, "direction": "south"}),
                json!({"name": "transport-belt", "x": 0, "y": 1, "direction": "south"}),
                json!({"name": "transport-belt", "x": 4, "y": 3, "direction": "north"}),
                json!({"name": "transport-belt", "x": 4, "y": 4, "direction": "north"}),
                json!({"name": "medium-electric-pole", "x": 2, "y": 0}),
            ];
            let obj = bp::create_blueprint(
                &ents,
                bp::CreateBlueprintOpts {
                    label: Some("齿轮示范单元 (Iron Gear Cell)"),
                    description: Some("Factorio MCP 示例蓝图"),
                    position_mode: "tile",
                    ..Default::default()
                },
            )
            .expect("valid sample blueprint");
            bp::encode(&obj).expect("encode sample blueprint")
        })
        .clone()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavPage {
    Onboarding,
    Stream,
    Config,
    Debugger,
    Blueprint,
    Logs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ThemePref {
    Auto,
    Dark,
    Light,
}

#[derive(Debug, Clone, Default)]
pub struct ConnectionSnapshot {
    pub connected: bool,
    pub testing: bool,
    pub latency_ms: Option<u64>,
    pub game_version: Option<String>,
    pub play_time: Option<String>,
    pub surfaces: Vec<String>,
    pub players: Vec<String>,
    pub active_mods: Vec<(String, String)>,
    pub helmod_version: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ToastMsg {
    pub id: u64,
    pub title: String,
    pub detail: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone)]
pub enum WorkerCmd {
    ProbeConnection(AppConfig),
    RunTool {
        cfg: AppConfig,
        tool: String,
        args_json: String,
        for_onboarding: bool,
    },
    StartHttpServer(AppConfig),
    StopHttpServer,
    CompareBlueprintBom {
        cfg: AppConfig,
        bp_string: String,
    },
    CaptureBlueprintAroundSpawn {
        cfg: AppConfig,
    },
    RunStreamDemo(AppConfig),
}

pub struct AppState {
    pub page: NavPage,
    pub sidebar: PaneState,
    pub theme: ThemePref,
    pub config: AppConfig,

    // Onboarding wizard (0..5)
    pub onboarding_step: usize,
    pub onboarding_client_tab: usize,
    pub onboarding_try_busy: bool,
    pub onboarding_try_title: String,
    pub onboarding_try_output: String,
    pub onboarding_try_error: Option<String>,

    // Config form text fields
    pub edit_host: TextEdit,
    pub edit_port: TextEdit,
    pub edit_password: TextEdit,
    pub show_password: bool,
    pub edit_timeout: TextEdit,
    pub edit_library: TextEdit,
    pub edit_script_output: TextEdit,
    pub edit_http_host: TextEdit,
    pub edit_http_port: TextEdit,
    pub edit_config_ini: TextEdit,
    pub ini_status: FactorioIniStatus,
    pub config_client_tab: usize,

    // Connection status
    pub conn: ConnectionSnapshot,

    // Tool debugger
    pub tool_specs: Vec<ToolSpec>,
    pub tool_filter_cat: Option<ToolCategory>,
    pub tool_search: TextEdit,
    pub selected_tool: String,
    pub tool_args_edit: TextEdit,
    pub tool_busy: bool,
    pub tool_latency_ms: Option<u64>,
    pub tool_output: String,
    pub tool_error: Option<String>,

    // Blueprint offline debugger + library browser
    pub bp_input_edit: TextEdit,
    pub bp_summary: String,
    pub bp_visual: Option<BlueprintVisual>,
    pub bp_error: Option<String>,
    pub bp_bom_busy: bool,
    pub bp_bom_visual: Option<BomVisual>,
    pub bp_bom_error: Option<String>,
    pub bp_capture_busy: bool,
    pub bp_library_entries: Vec<LibraryEntry>,

    // Embedded HTTP MCP server + live logs
    pub http_running: bool,
    pub http_busy: bool,
    pub http_addr: Option<String>,
    pub http_error: Option<String>,
    pub logs: VecDeque<LogEvent>,

    // Livestream Stage (live process telemetry + OBS mode)
    pub obs_compact_mode: bool,
    pub stream_demo_busy: bool,
    pub stream_current: Option<StreamEvent>,
    pub stream_visual_kind: Option<String>,
    pub stream_visual: Option<VisualPayload>,
    pub stream_visual_text: String,
    pub stream_latest_blueprint: Option<String>,
    pub stream_history: VecDeque<StreamEvent>,

    // Toast notification
    pub toast: Option<ToastMsg>,
    toast_seq: u64,

    // Worker sender (None in headless scene tests)
    pub worker: Option<mpsc::UnboundedSender<WorkerCmd>>,
}

impl AppState {
    pub fn new(config: AppConfig, worker: Option<mpsc::UnboundedSender<WorkerCmd>>) -> Self {
        let svc_tmp = FactorioService::from_config(&config);
        let tool_specs = svc_tmp.all_tools().to_vec();
        let default_tool = tool_specs
            .first()
            .map(|t| t.name.to_owned())
            .unwrap_or_else(|| "factorio_status".into());
        let default_args = tool_specs
            .first()
            .map(|t| t.example_args.to_owned())
            .unwrap_or_else(|| "{}".into());

        let ini_path = PathBuf::from(&config.factorio_config_ini);
        let ini_status = if config.factorio_config_ini.is_empty() {
            FactorioIniStatus::default()
        } else {
            inspect_factorio_ini(&ini_path)
        };

        let start_page = if config.onboarding_completed {
            NavPage::Debugger
        } else {
            NavPage::Onboarding
        };
        let theme = match config.dark_mode {
            Some(true) => ThemePref::Dark,
            Some(false) => ThemePref::Light,
            None => ThemePref::Dark,
        };

        let mut st = Self {
            page: start_page,
            sidebar: PaneState::new(224.0).range(192.0, 290.0),
            theme,
            edit_host: TextEdit::new(config.rcon_host.clone()),
            edit_port: TextEdit::new(config.rcon_port.to_string()),
            edit_password: TextEdit::new(config.rcon_password.clone()).secure(),
            show_password: false,
            edit_timeout: TextEdit::new(format!("{:.0}", config.rcon_timeout_secs)),
            edit_library: TextEdit::new(config.library_root.clone()),
            edit_script_output: TextEdit::new(config.script_output.clone()),
            edit_http_host: TextEdit::new(config.http_host.clone()),
            edit_http_port: TextEdit::new(config.http_port.to_string()),
            edit_config_ini: TextEdit::new(config.factorio_config_ini.clone()),
            ini_status,
            config_client_tab: 0,
            onboarding_step: 0,
            onboarding_client_tab: 0,
            onboarding_try_busy: false,
            onboarding_try_title: String::new(),
            onboarding_try_output: String::new(),
            onboarding_try_error: None,
            conn: ConnectionSnapshot::default(),
            tool_specs,
            tool_filter_cat: None,
            tool_search: TextEdit::new(""),
            selected_tool: default_tool,
            tool_args_edit: TextEdit::new(default_args),
            tool_busy: false,
            tool_latency_ms: None,
            tool_output: String::new(),
            tool_error: None,
            bp_input_edit: TextEdit::new(sample_blueprint_string()),
            bp_summary: String::new(),
            bp_visual: None,
            bp_error: None,
            bp_bom_busy: false,
            bp_bom_visual: None,
            bp_bom_error: None,
            bp_capture_busy: false,
            bp_library_entries: Vec::new(),
            http_running: false,
            http_busy: false,
            http_addr: None,
            http_error: None,
            logs: VecDeque::with_capacity(200),
            obs_compact_mode: false,
            stream_demo_busy: false,
            stream_current: None,
            stream_visual_kind: None,
            stream_visual: None,
            stream_visual_text: String::new(),
            stream_latest_blueprint: None,
            stream_history: VecDeque::with_capacity(120),
            toast: None,
            toast_seq: 0,
            config,
            worker,
        };
        st.decode_current_blueprint();
        st.refresh_library();
        st
    }

    pub fn is_dark(&self, system_dark: bool) -> bool {
        match self.theme {
            ThemePref::Auto => system_dark,
            ThemePref::Dark => true,
            ThemePref::Light => false,
        }
    }

    pub fn notify(&mut self, title: impl Into<String>, detail: Option<String>, is_error: bool) {
        self.toast_seq += 1;
        self.toast = Some(ToastMsg {
            id: self.toast_seq,
            title: title.into(),
            detail,
            is_error,
        });
    }

    pub fn copy_to_clipboard(&mut self, text: &str, label: &str) {
        match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text.to_owned())) {
            Ok(()) => self.notify(format!("已复制：{label}"), None, false),
            Err(e) => self.notify("复制失败", Some(e.to_string()), true),
        }
    }

    pub fn sync_config_from_edits(&mut self) {
        let host = self.edit_host.text.trim();
        if !host.is_empty() {
            self.config.rcon_host = host.to_owned();
        }
        if let Ok(p) = self.edit_port.text.trim().parse::<u16>()
            && p > 0
        {
            self.config.rcon_port = p;
        }
        self.config.rcon_password = self.edit_password.text.clone();
        if let Ok(t) = self.edit_timeout.text.trim().parse::<f64>()
            && t >= 1.0
        {
            self.config.rcon_timeout_secs = t;
        }
        self.config.library_root = self.edit_library.text.trim().to_owned();
        self.config.script_output = self.edit_script_output.text.trim().to_owned();
        let hh = self.edit_http_host.text.trim();
        if !hh.is_empty() {
            self.config.http_host = hh.to_owned();
        }
        if let Ok(hp) = self.edit_http_port.text.trim().parse::<u16>()
            && hp > 0
        {
            self.config.http_port = hp;
        }
        self.config.factorio_config_ini = self.edit_config_ini.text.trim().to_owned();
        self.config.dark_mode = match self.theme {
            ThemePref::Auto => None,
            ThemePref::Dark => Some(true),
            ThemePref::Light => Some(false),
        };
    }

    pub fn save_config(&mut self) {
        self.sync_config_from_edits();
        self.refresh_ini_status();
        self.refresh_library();
        match self.config.save() {
            Ok(p) => self.notify("配置已保存", Some(p.to_string_lossy().into_owned()), false),
            Err(e) => self.notify("保存配置失败", Some(e.to_string()), true),
        }
    }

    pub fn refresh_ini_status(&mut self) {
        self.sync_config_from_edits();
        let p = self.config.factorio_config_ini.trim();
        if p.is_empty() {
            self.ini_status = FactorioIniStatus::default();
        } else {
            self.ini_status = inspect_factorio_ini(&PathBuf::from(p));
        }
    }

    pub fn generate_random_password(&mut self) {
        let raw = uuid_short_password();
        self.edit_password.replace_text(&raw);
        self.config.rcon_password = raw;
        self.show_password = true;
        self.edit_password.set_revealed(true);
        self.notify("已生成随机 RCON 密码", Some("记得同步写入 Factorio config.ini 并重启游戏".into()), false);
    }

    pub fn apply_rcon_to_factorio_ini(&mut self) {
        self.sync_config_from_edits();
        let p = self.config.factorio_config_ini.trim().to_owned();
        if p.is_empty() {
            self.notify("未指定 config.ini 路径", Some("请先填写或探测 Factorio config.ini 路径".into()), true);
            return;
        }
        match write_factorio_ini(
            &PathBuf::from(&p),
            &self.config.rcon_host,
            self.config.rcon_port,
            &self.config.rcon_password,
        ) {
            Ok(backup) => {
                let _ = self.config.save();
                self.refresh_ini_status();
                let detail = match backup {
                    Some(b) => format!("已更新 config.ini（备份：{}），重启 Factorio 后生效", b.display()),
                    None => "已创建并写入 config.ini，重启 Factorio 后生效".into(),
                };
                self.notify("RCON 配置已写入 Factorio", Some(detail), false);
            }
            Err(e) => self.notify("写入 config.ini 失败", Some(e.to_string()), true),
        }
    }

    pub fn import_rcon_from_ini(&mut self) {
        self.refresh_ini_status();
        if !self.ini_status.exists {
            self.notify("未找到 config.ini", Some("请确认路径后再导入".into()), true);
            return;
        }
        let mut imported = false;
        if let Some(sock) = &self.ini_status.socket
            && let Some((host, port)) = parse_socket_host_port(sock)
        {
            self.edit_host.replace_text(&host);
            self.edit_port.replace_text(port.to_string());
            self.config.rcon_host = host;
            self.config.rcon_port = port;
            imported = true;
        }
        if let Some(pw) = &self.ini_status.password
            && !pw.is_empty()
        {
            self.edit_password.replace_text(pw);
            self.config.rcon_password = pw.clone();
            imported = true;
        }
        if imported {
            let _ = self.config.save();
            self.notify("已从 config.ini 导入 RCON 配置", Some("可直接点击测试连接".into()), false);
        } else {
            self.notify("config.ini 中未启用 RCON", Some("请设置密码后点击一键写入".into()), true);
        }
    }

    pub fn install_ai_client(&mut self, client: AiClientKind) {
        self.sync_config_from_edits();
        let _ = self.config.save();
        match install_mcp_client_config(&self.config, client, None) {
            Ok((path, bak)) => {
                let detail = match bak {
                    Some(b) => format!(
                        "已安全合并写入 {}（原文件备份至 {}），重启 {} 即可生效",
                        path.display(),
                        b.display(),
                        client.display_name()
                    ),
                    None => format!(
                        "已写入 {}，重启 {} 即可生效",
                        path.display(),
                        client.display_name()
                    ),
                };
                self.notify(format!("已自动配置 {}", client.display_name()), Some(detail), false);
            }
            Err(e) => self.notify(
                format!("自动写入 {} 配置失败", client.display_name()),
                Some(e.to_string()),
                true,
            ),
        }
    }

    pub fn open_library_folder(&mut self) {
        self.sync_config_from_edits();
        let path = if self.config.library_root.trim().is_empty() {
            factorio_mcp::library::default_root()
        } else {
            factorio_mcp::library::expand_tilde(&self.config.library_root)
        };
        if let Err(e) = open_folder_in_os(&path) {
            self.notify("打开目录失败", Some(e.to_string()), true);
        }
    }

    pub fn open_factorio_config_folder(&mut self) {
        self.sync_config_from_edits();
        let p = PathBuf::from(self.config.factorio_config_ini.trim());
        let dir = p.parent().map(PathBuf::from).unwrap_or(p);
        if dir.as_os_str().is_empty() {
            self.notify("未配置 config.ini 路径", None, true);
            return;
        }
        if let Err(e) = open_folder_in_os(&dir) {
            self.notify("打开目录失败", Some(e.to_string()), true);
        }
    }

    pub fn run_quick_tool(&mut self, tool_name: &str, args_json: &str) {
        self.select_tool(tool_name);
        self.tool_args_edit.replace_text(args_json);
        self.run_selected_tool();
    }

    pub fn compare_current_blueprint_bom(&mut self) {
        self.sync_config_from_edits();
        let s = self.bp_input_edit.text.trim().to_owned();
        if s.is_empty() {
            self.notify("请先粘贴或载入蓝图字符串", None, true);
            return;
        }
        self.bp_bom_busy = true;
        self.bp_bom_visual = None;
        self.bp_bom_error = None;
        if let Some(tx) = &self.worker {
            let _ = tx.send(WorkerCmd::CompareBlueprintBom {
                cfg: self.config.clone(),
                bp_string: s,
            });
        }
    }

    pub fn capture_blueprint_from_game(&mut self) {
        self.sync_config_from_edits();
        self.bp_capture_busy = true;
        if let Some(tx) = &self.worker {
            let _ = tx.send(WorkerCmd::CaptureBlueprintAroundSpawn {
                cfg: self.config.clone(),
            });
        }
    }

    pub fn trigger_probe(&mut self) {
        self.sync_config_from_edits();
        self.conn.testing = true;
        self.conn.error = None;
        if let Some(tx) = &self.worker {
            let _ = tx.send(WorkerCmd::ProbeConnection(self.config.clone()));
        }
    }

    pub fn select_tool(&mut self, name: &str) {
        if let Some(spec) = self.tool_specs.iter().find(|t| t.name == name) {
            self.selected_tool = spec.name.to_owned();
            self.tool_args_edit.replace_text(spec.example_args);
            self.tool_error = None;
        }
    }

    pub fn run_selected_tool(&mut self) {
        self.sync_config_from_edits();
        self.tool_busy = true;
        self.tool_error = None;
        if let Some(tx) = &self.worker {
            let _ = tx.send(WorkerCmd::RunTool {
                cfg: self.config.clone(),
                tool: self.selected_tool.clone(),
                args_json: self.tool_args_edit.text.clone(),
                for_onboarding: false,
            });
        }
    }

    pub fn run_onboarding_try(&mut self, title: &str, tool: &str, args_json: &str) {
        self.sync_config_from_edits();
        self.onboarding_try_title = title.to_owned();
        self.onboarding_try_busy = true;
        self.onboarding_try_error = None;
        if let Some(tx) = &self.worker {
            let _ = tx.send(WorkerCmd::RunTool {
                cfg: self.config.clone(),
                tool: tool.to_owned(),
                args_json: args_json.to_owned(),
                for_onboarding: true,
            });
        }
    }

    pub fn decode_current_blueprint(&mut self) {
        let input = self.bp_input_edit.text.trim();
        if input.is_empty() {
            self.bp_summary.clear();
            self.bp_visual = None;
            self.bp_error = None;
            return;
        }
        match bp::decode(input) {
            Ok(obj) => {
                self.bp_error = None;
                self.bp_summary = bp::summarize(&obj, 6, None)
                    .map(|v| serde_json::to_string_pretty(&v).unwrap_or_default())
                    .unwrap_or_default();
                self.bp_visual = blueprint_visual_from_obj(&obj);
            }
            Err(e) => {
                self.bp_error = Some(e.to_string());
                self.bp_summary.clear();
                self.bp_visual = None;
            }
        }
    }

    pub fn transform_current_blueprint(&mut self, rotate: i32, flip_x: bool) {
        let input = self.bp_input_edit.text.trim().to_owned();
        match bp::decode(&input)
            .and_then(|obj| bp::transform(&obj, rotate, flip_x, false, (0.0, 0.0), None))
            .and_then(|out| bp::encode(&out))
        {
            Ok(encoded) => {
                self.bp_input_edit.replace_text(encoded);
                self.decode_current_blueprint();
                self.notify("蓝图已变换", None, false);
            }
            Err(e) => self.notify("蓝图变换失败", Some(e.to_string()), true),
        }
    }

    pub fn refresh_library(&mut self) {
        let root = if self.config.library_root.trim().is_empty() {
            None
        } else {
            Some(factorio_mcp::library::expand_tilde(&self.config.library_root))
        };
        let lib = Library::new(root);
        self.bp_library_entries = lib.list(None, None, 100).unwrap_or_default();
    }

    pub fn load_library_blueprint(&mut self, path: &str) {
        let root = if self.config.library_root.trim().is_empty() {
            None
        } else {
            Some(factorio_mcp::library::expand_tilde(&self.config.library_root))
        };
        let lib = Library::new(root);
        match lib.get(path) {
            Ok(s) => {
                self.bp_input_edit.replace_text(s);
                self.decode_current_blueprint();
                self.notify(format!("已载入本地蓝图：{path}"), None, false);
            }
            Err(e) => self.notify("读取本地蓝图失败", Some(e.to_string()), true),
        }
    }

    pub fn toggle_http_server(&mut self) {
        self.sync_config_from_edits();
        self.http_busy = true;
        self.http_error = None;
        if let Some(tx) = &self.worker {
            if self.http_running {
                let _ = tx.send(WorkerCmd::StopHttpServer);
            } else {
                let _ = tx.send(WorkerCmd::StartHttpServer(self.config.clone()));
            }
        }
    }

    pub fn push_log(&mut self, ev: LogEvent) {
        if self.logs.len() >= 200 {
            self.logs.pop_back();
        }
        self.logs.push_front(ev);
    }

    pub fn ingest_stream_event(&mut self, ev: StreamEvent) {
        if let Some(ref vis) = ev.visual {
            self.stream_visual = Some(vis.clone());
            self.stream_visual_kind = ev.visual_kind.clone();
            self.stream_visual_text.clear();
        } else if let Some(ref vt) = ev.visual_text
            && !vt.is_empty()
        {
            self.stream_visual = None;
            self.stream_visual_text = vt.clone();
            self.stream_visual_kind = ev.visual_kind.clone();
        }
        if let Some(ref bp_str) = ev.blueprint_string {
            self.stream_latest_blueprint = Some(bp_str.clone());
        }
        if ev.phase != StreamPhase::Started {
            if self.stream_history.len() >= 120 {
                self.stream_history.pop_back();
            }
            self.stream_history.push_front(ev.clone());
        }
        self.stream_current = Some(ev);
    }

    pub fn run_stream_demo(&mut self) {
        self.sync_config_from_edits();
        self.stream_demo_busy = true;
        if let Some(tx) = &self.worker {
            let _ = tx.send(WorkerCmd::RunStreamDemo(self.config.clone()));
        }
    }

    pub fn onboarding_checks_count(&self) -> usize {
        let mut n = 0;
        if !self.config.rcon_password.trim().is_empty() {
            n += 1;
        }
        if self.ini_status.socket.is_some() && self.ini_status.password.is_some() {
            n += 1;
        }
        if self.conn.connected {
            n += 1;
        }
        if !self.onboarding_try_output.is_empty() {
            n += 1;
        }
        if self.config.onboarding_completed {
            n = 5;
        }
        n
    }
}

fn uuid_short_password() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(42, |d| d.as_nanos());
    format!("fac-{:x}", (nanos ^ 0x5A3C_9F17_u128) & 0xFFFF_FFFF_FFFF)
}

/// Spawn the background Tokio runtime that executes RCON probes, MCP tool calls, Lua REPL,
/// and the optional Streamable HTTP server without ever blocking Rune's render thread.
pub fn spawn_worker(handle: AppHandle<AppState>) -> mpsc::UnboundedSender<WorkerCmd> {
    let (tx, mut rx) = mpsc::unbounded_channel::<WorkerCmd>();
    std::thread::Builder::new()
        .name("factorio-mcp-worker".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio worker runtime");

            rt.block_on(async move {
                let mut http_handle: Option<HttpServerHandle> = None;

                // Watch live-events.jsonl safely across truncations/rotations so external stdio clients
                // (Claude Desktop / Cursor / Claude Code) drive the Rune GUI Stream Stage without ever freezing!
                let h_feed = handle.clone();
                tokio::spawn(async move {
                    let mut tailer = stream_feed::StreamFeedTailer::from_live_path(true);
                    let mut tick = tokio::time::interval(std::time::Duration::from_millis(180));
                    loop {
                        tick.tick().await;
                        let new_events = tailer.poll();
                        if !new_events.is_empty() {
                            h_feed.update(move |s, _| {
                                for ev in new_events {
                                    s.ingest_stream_event(ev);
                                }
                            });
                        }
                    }
                });

                // Optional auto-reconnecting OBS Browser Source HTTP/SSE endpoint (`--obs-port` or config.obs_port)
                let _obs_handle = {
                    let mut cfg = AppConfig::load();
                    let mut args = std::env::args().skip(1);
                    while let Some(a) = args.next() {
                        if a == "--obs-port" {
                            if let Some(p) = args.next().and_then(|s| s.parse::<u16>().ok()) {
                                cfg.obs_port = (p > 0).then_some(p);
                            }
                        } else if let Some(rest) = a.strip_prefix("--obs-port=")
                            && let Ok(p) = rest.parse::<u16>()
                        {
                            cfg.obs_port = (p > 0).then_some(p);
                        }
                    }
                    if let Some(port) = cfg.obs_port.filter(|&p| p > 0) {
                        factorio_mcp::obs_overlay::spawn_obs_server(
                            "127.0.0.1",
                            port,
                            None,
                            cfg.obs_filter_noise,
                        )
                        .await
                        .ok()
                    } else {
                        None
                    }
                };

                while let Some(cmd) = rx.recv().await {
                    match cmd {
                        WorkerCmd::ProbeConnection(cfg) => {
                            let h = handle.clone();
                            tokio::spawn(async move {
                                let svc = FactorioService::from_config(&cfg);
                                let t0 = Instant::now();
                                let res = svc.call_tool("gui-probe", "factorio_status", json!({})).await;
                                let ms = t0.elapsed().as_millis() as u64;
                                svc.close().await;
                                h.update(move |s, _| {
                                    s.conn.testing = false;
                                    match res {
                                        Ok(out) => {
                                            let val: Value = match out {
                                                factorio_mcp::ToolOutput::Json(v) => v,
                                                other => serde_json::from_str(&other.to_pretty_string())
                                                    .unwrap_or(Value::Null),
                                            };
                                            s.conn.connected = true;
                                            s.conn.latency_ms = Some(ms);
                                            s.conn.error = None;
                                            s.conn.game_version = val
                                                .get("game_version")
                                                .and_then(Value::as_str)
                                                .map(ToOwned::to_owned);
                                            s.conn.play_time = val
                                                .get("play_time")
                                                .and_then(Value::as_str)
                                                .map(ToOwned::to_owned);
                                            s.conn.surfaces = val
                                                .get("surfaces")
                                                .and_then(Value::as_array)
                                                .map(|arr| {
                                                    arr.iter()
                                                        .filter_map(|x| x.get("name").and_then(Value::as_str).map(ToOwned::to_owned))
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            s.conn.players = val
                                                .get("players")
                                                .and_then(Value::as_array)
                                                .map(|arr| {
                                                    arr.iter()
                                                        .filter_map(|x| x.get("name").and_then(Value::as_str).map(ToOwned::to_owned))
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            let mut mods: Vec<(String, String)> = val
                                                .get("mods")
                                                .and_then(Value::as_object)
                                                .map(|m| {
                                                    m.iter()
                                                        .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_owned()))
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            mods.sort_by(|a, b| a.0.cmp(&b.0));
                                            s.conn.helmod_version = mods
                                                .iter()
                                                .find(|(k, _)| k == "helmod")
                                                .map(|(_, v)| v.clone());
                                            s.conn.active_mods = mods;
                                            s.push_log(LogEvent {
                                                timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
                                                source: "gui-probe".into(),
                                                tool: "factorio_status".into(),
                                                duration_ms: ms,
                                                ok: true,
                                                summary: format!(
                                                    "Factorio {} ({} mods)",
                                                    s.conn.game_version.as_deref().unwrap_or("?"),
                                                    s.conn.active_mods.len()
                                                ),
                                            });
                                        }
                                        Err(e) => {
                                            s.conn.connected = false;
                                            s.conn.latency_ms = Some(ms);
                                            s.conn.error = Some(e.to_string());
                                            s.push_log(LogEvent {
                                                timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
                                                source: "gui-probe".into(),
                                                tool: "factorio_status".into(),
                                                duration_ms: ms,
                                                ok: false,
                                                summary: e.to_string(),
                                            });
                                        }
                                    }
                                });
                            });
                        }
                        WorkerCmd::RunTool {
                            cfg,
                            tool,
                            args_json,
                            for_onboarding,
                        } => {
                            let h = handle.clone();
                            tokio::spawn(async move {
                                let t0 = Instant::now();
                                let parsed: std::result::Result<Value, String> =
                                    if args_json.trim().is_empty() {
                                        Ok(json!({}))
                                    } else {
                                        serde_json::from_str(&args_json)
                                            .map_err(|e| format!("参数 JSON 解析错误：{e}"))
                                    };
                                let res = match parsed {
                                    Ok(v) => {
                                        let svc = FactorioService::from_config(&cfg);
                                        let r = svc
                                            .call_tool("gui-debugger", &tool, v)
                                            .await
                                            .map(|o| o.to_pretty_string())
                                            .map_err(|e| e.to_string());
                                        svc.close().await;
                                        r
                                    }
                                    Err(e) => Err(e),
                                };
                                let ms = t0.elapsed().as_millis() as u64;
                                h.update(move |s, _| {
                                    let (ok, summary) = match &res {
                                        Ok(txt) => (
                                            true,
                                            txt.replace('\n', " ").chars().take(110).collect(),
                                        ),
                                        Err(e) => (false, e.clone()),
                                    };
                                    s.push_log(LogEvent {
                                        timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
                                        source: if for_onboarding { "onboarding" } else { "debugger" }.into(),
                                        tool: tool.clone(),
                                        duration_ms: ms,
                                        ok,
                                        summary,
                                    });
                                    if for_onboarding {
                                        s.onboarding_try_busy = false;
                                        match res {
                                            Ok(txt) => {
                                                s.onboarding_try_output = txt;
                                                s.onboarding_try_error = None;
                                            }
                                            Err(e) => {
                                                s.onboarding_try_error = Some(e);
                                            }
                                        }
                                    } else {
                                        s.tool_busy = false;
                                        s.tool_latency_ms = Some(ms);
                                        match res {
                                            Ok(txt) => {
                                                s.tool_output = txt;
                                                s.tool_error = None;
                                            }
                                            Err(e) => {
                                                s.tool_error = Some(e);
                                            }
                                        }
                                    }
                                });
                            });
                        }
                        WorkerCmd::StartHttpServer(cfg) => {
                            if let Some(old) = http_handle.take() {
                                old.stop();
                            }
                            let svc = Arc::new(FactorioService::from_config(&cfg));
                            let mut log_rx = svc.subscribe_logs();
                            let h_log = handle.clone();
                            tokio::spawn(async move {
                                while let Ok(ev) = log_rx.recv().await {
                                    h_log.update(move |s, _| s.push_log(ev));
                                }
                            });
                            match spawn_http_server(svc, &cfg.http_host, cfg.http_port).await {
                                Ok(srv) => {
                                    let addr = srv.addr.clone();
                                    http_handle = Some(srv);
                                    handle.update(move |s, _| {
                                        s.http_busy = false;
                                        s.http_running = true;
                                        s.http_addr = Some(format!("http://{addr}/mcp"));
                                        s.http_error = None;
                                        s.notify(
                                            "Streamable HTTP 服务已启动",
                                            Some(format!("http://{addr}/mcp")),
                                            false,
                                        );
                                    });
                                }
                                Err(e) => {
                                    let msg = e.to_string();
                                    handle.update(move |s, _| {
                                        s.http_busy = false;
                                        s.http_running = false;
                                        s.http_error = Some(msg.clone());
                                        s.notify("启动 HTTP 服务失败", Some(msg), true);
                                    });
                                }
                            }
                        }
                        WorkerCmd::StopHttpServer => {
                            if let Some(old) = http_handle.take() {
                                old.stop();
                            }
                            handle.update(|s, _| {
                                s.http_busy = false;
                                s.http_running = false;
                                s.http_addr = None;
                                s.notify("HTTP MCP 服务已停止", None, false);
                            });
                        }
                        WorkerCmd::CompareBlueprintBom { cfg, bp_string } => {
                            let h = handle.clone();
                            tokio::spawn(async move {
                                let svc = FactorioService::from_config(&cfg);
                                let t0 = Instant::now();
                                let res = svc
                                    .call_tool(
                                        "gui-bp",
                                        "blueprint_bom_compare",
                                        json!({ "blueprint_string": bp_string }),
                                    )
                                    .await;
                                let ms = t0.elapsed().as_millis() as u64;
                                svc.close().await;
                                h.update(move |s, _| {
                                    s.bp_bom_busy = false;
                                    match res {
                                        Ok(factorio_mcp::ToolOutput::Json(v)) => {
                                            let parse_rows = |key: &str| -> Vec<BomItemRow> {
                                                v.get(key)
                                                    .and_then(Value::as_array)
                                                    .map(|arr| {
                                                        arr.iter()
                                                            .take(16)
                                                            .map(|m| BomItemRow {
                                                                item: m["item"].as_str().unwrap_or("?").to_owned(),
                                                                required: m["required"].as_i64().unwrap_or(0),
                                                                available: m["available"].as_i64().unwrap_or(0),
                                                                shortage: m["shortage"].as_i64().unwrap_or(0),
                                                            })
                                                            .collect()
                                                    })
                                                    .unwrap_or_default()
                                            };
                                            s.bp_bom_visual = Some(BomVisual {
                                                ready: v["ready"].as_bool().unwrap_or(false),
                                                missing: parse_rows("missing"),
                                                sufficient: parse_rows("sufficient"),
                                            });
                                            s.bp_bom_error = None;
                                            s.push_log(LogEvent {
                                                timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
                                                source: "gui-bp".into(),
                                                tool: "blueprint_bom_compare".into(),
                                                duration_ms: ms,
                                                ok: true,
                                                summary: "BOM 物流缺料对比完成".into(),
                                            });
                                        }
                                        Ok(_) => {}
                                        Err(e) => {
                                            let msg = e.to_string();
                                            s.bp_bom_error = Some(msg.clone());
                                            s.notify("物流库存对比失败", Some(msg), true);
                                        }
                                    }
                                });
                            });
                        }
                        WorkerCmd::CaptureBlueprintAroundSpawn { cfg } => {
                            let h = handle.clone();
                            tokio::spawn(async move {
                                let svc = FactorioService::from_config(&cfg);
                                let t0 = Instant::now();
                                let res = svc
                                    .call_tool(
                                        "gui-bp",
                                        "blueprint_capture",
                                        json!({ "radius": 16, "label": "Captured from GUI" }),
                                    )
                                    .await;
                                let ms = t0.elapsed().as_millis() as u64;
                                svc.close().await;
                                h.update(move |s, _| {
                                    s.bp_capture_busy = false;
                                    match res {
                                        Ok(factorio_mcp::ToolOutput::Json(v)) => {
                                            if let Some(bp_str) = v.get("blueprint_string").and_then(Value::as_str) {
                                                s.bp_input_edit.replace_text(bp_str);
                                                s.decode_current_blueprint();
                                                s.notify("已从游戏捕获蓝图并解析", None, false);
                                            }
                                            s.push_log(LogEvent {
                                                timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
                                                source: "gui-bp".into(),
                                                tool: "blueprint_capture".into(),
                                                duration_ms: ms,
                                                ok: true,
                                                summary: "捕获地图蓝图成功".into(),
                                            });
                                        }
                                        Ok(_) => {}
                                        Err(e) => {
                                            s.notify("从游戏捕获蓝图失败", Some(e.to_string()), true);
                                        }
                                    }
                                });
                            });
                        }
                        WorkerCmd::RunStreamDemo(mut cfg) => {
                            let h = handle.clone();
                            tokio::spawn(async move {
                                if cfg.stream_pacing_ms < 500 {
                                    cfg.stream_pacing_ms = 650;
                                }
                                let svc = FactorioService::from_config(&cfg);
                                let has_rcon = !cfg.rcon_password.trim().is_empty();
                                let steps: Vec<(&str, Value)> = if has_rcon {
                                    vec![
                                        ("factorio_status", json!({})),
                                        ("factory_health_check", json!({ "sample_limit": 8 })),
                                        ("render_map", json!({ "position": { "x": 0, "y": 0 }, "radius": 10 })),
                                        (
                                            "blueprint_create",
                                            json!({
                                                "label": "直播演练 · 齿轮单元",
                                                "entities": [
                                                    {"name": "assembling-machine-2", "x": 1, "y": 1, "recipe": "iron-gear-wheel"},
                                                    {"name": "fast-inserter", "x": 0, "y": 2, "direction": "west"},
                                                    {"name": "fast-inserter", "x": 4, "y": 2, "direction": "west"},
                                                    {"name": "transport-belt", "x": 0, "y": 0, "direction": "south"},
                                                    {"name": "transport-belt", "x": 0, "y": 1, "direction": "south"},
                                                    {"name": "transport-belt", "x": 4, "y": 3, "direction": "north"},
                                                    {"name": "transport-belt", "x": 4, "y": 4, "direction": "north"},
                                                    {"name": "medium-electric-pole", "x": 2, "y": 0}
                                                ]
                                            }),
                                        ),
                                    ]
                                } else {
                                    vec![
                                        (
                                            "blueprint_create",
                                            json!({
                                                "label": "离线演练 · 齿轮单元",
                                                "entities": [
                                                    {"name": "assembling-machine-2", "x": 1, "y": 1, "recipe": "iron-gear-wheel"},
                                                    {"name": "fast-inserter", "x": 0, "y": 2, "direction": "west"},
                                                    {"name": "fast-inserter", "x": 4, "y": 2, "direction": "west"},
                                                    {"name": "transport-belt", "x": 0, "y": 0, "direction": "south"},
                                                    {"name": "transport-belt", "x": 0, "y": 1, "direction": "south"},
                                                    {"name": "transport-belt", "x": 4, "y": 3, "direction": "north"},
                                                    {"name": "transport-belt", "x": 4, "y": 4, "direction": "north"},
                                                    {"name": "medium-electric-pole", "x": 2, "y": 0}
                                                ]
                                            }),
                                        ),
                                        (
                                            "blueprint_decode",
                                            json!({ "blueprint_string": sample_blueprint_string(), "ascii": true }),
                                        ),
                                    ]
                                };
                                for (tool, args) in steps {
                                    let _ = svc.call_tool("stream-demo", tool, args).await;
                                    tokio::time::sleep(std::time::Duration::from_millis(450)).await;
                                }
                                svc.close().await;
                                h.update(|s, _| {
                                    s.stream_demo_busy = false;
                                    s.notify("直播演练流程完成", None, false);
                                });
                            });
                        }
                    }
                }
            });
        })
        .expect("spawn worker thread");
    tx
}
