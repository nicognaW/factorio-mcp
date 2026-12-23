//! All 50 Factorio MCP tools, 3 prompts, and the live execution service.

pub mod blueprint;
pub mod build;
pub mod code_mode;
pub mod helmod;
pub mod map;
pub mod mods_control;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::broadcast;

use crate::config::AppConfig;
use crate::error::{Error, Result};
use crate::library::Library;
use crate::rcon::RconClient;
use crate::runtime::Factorio;
use crate::stream_feed::{self, StreamEvent};

pub const INSTRUCTIONS: &str = "\
Factorio MCP server (Zero-Cheat / Fair-Play edition).
Reads your explored (charted) live game (map, entities, resources, production,
power, research, trains, logistics, alerts, circuit signals, prototypes), works
with blueprints (decode/encode/create/transform offline, validate prototypes in
memory, compare BOM against logistic storage, capture explored map areas, read
the in-game blueprint library, manage a local file library) and plans production
lines in Helmod (plus read-only inspection of other mods).

Strict Zero-Cheat Rules:
- Fog-of-war is strictly enforced: unexplored chunks and out-of-vision mobile
  enemies are hidden; only your own force's data is accessible.
- No free items, no instant/remote world cheats, no item/cursor injection, and
  no arbitrary Factorio Lua execution.
- Hand-placing buildings via `place_from_inventory` is allowed ONLY using real
  items deducted from the player's actual inventory within real `build_distance`
  and unlocked recipes.
- Use `code_mode` to orchestrate multi-step scouting, math, planning, and
  `place_from_inventory` in a single sandboxed SDK script turn.
- Blueprints MUST still be output as exchange strings ('0...') via
  blueprint_create / blueprint_encode / blueprint_transform.

Conventions: positions are map tiles {x, y}; areas are
{left_top:{x,y}, right_bottom:{x,y}} or position+radius. Directions are
north/east/south/west (Factorio 2.x 16-way: N=0 E=4 S=8 W=12).
Start with factorio_status or factory_health_check. Prefer render_map for spatial questions.
";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCategory {
    Meta,
    Map,
    Build,
    Blueprint,
    Library,
    Mods,
    Control,
    Helmod,
}

impl ToolCategory {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Meta => "状态与诊断",
            Self::Map => "地图与数据",
            Self::Build => "建造与脚本",
            Self::Blueprint => "蓝图设计",
            Self::Library => "本地蓝图库",
            Self::Mods => "模组只读",
            Self::Control => "标注与截图",
            Self::Helmod => "Helmod 产线",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub category: ToolCategory,
    pub description: &'static str,
    pub input_schema: Value,
    pub write: bool,
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub example_args: &'static str,
}

#[derive(Debug, Clone)]
pub enum ToolOutput {
    Text(String),
    Json(Value),
    PngImage(Vec<u8>),
}

impl ToolOutput {
    pub fn to_pretty_string(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Json(v) => serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string()),
            Self::PngImage(bytes) => format!("[PNG image: {} bytes]", bytes.len()),
        }
    }

    pub fn to_mcp_content(&self) -> Vec<Value> {
        match self {
            Self::Text(s) => vec![json!({ "type": "text", "text": s })],
            Self::Json(v) => {
                let text = serde_json::to_string(v).unwrap_or_else(|_| v.to_string());
                vec![json!({ "type": "text", "text": text })]
            }
            Self::PngImage(bytes) => {
                use base64::Engine as _;
                let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                vec![json!({ "type": "image", "data": b64, "mimeType": "image/png" })]
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEvent {
    pub timestamp: String,
    pub source: String,
    pub tool: String,
    pub duration_ms: u64,
    pub ok: bool,
    pub summary: String,
}

pub struct FactorioService {
    pub host: String,
    pub port: u16,
    pub password: Option<String>,
    pub read_only: bool,
    pub stream_in_game_fx: bool,
    pub stream_pacing_ms: u64,
    pub script_output: PathBuf,
    pub rcon: Arc<RconClient>,
    pub game: Factorio,
    pub library: Library,
    pub events: broadcast::Sender<LogEvent>,
    pub stream_events: broadcast::Sender<StreamEvent>,
    specs: Vec<ToolSpec>,
}

impl FactorioService {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        password: Option<String>,
        read_only: bool,
        library_root: Option<PathBuf>,
        script_output: Option<PathBuf>,
        timeout_secs: f64,
    ) -> Self {
        let host = host.into();
        let pass_clean = password.filter(|p| !p.is_empty());
        let rcon = Arc::new(RconClient::new(
            host.clone(),
            port,
            pass_clean.clone().unwrap_or_default(),
            Duration::from_secs_f64(timeout_secs.max(1.0)),
        ));
        let game = Factorio::new(rcon.clone(), read_only);
        let library = Library::new(library_root);
        let script_output = script_output.unwrap_or_else(crate::config::default_script_output);
        let (events, _) = broadcast::channel(256);
        let (stream_events, _) = broadcast::channel(256);
        let mut specs = Vec::with_capacity(52);
        specs.extend(map::specs());
        specs.extend(build::specs());
        specs.extend(code_mode::specs());
        specs.extend(blueprint::specs());
        specs.extend(mods_control::specs());
        specs.extend(helmod::specs());
        Self {
            host,
            port,
            password: pass_clean,
            read_only,
            stream_in_game_fx: true,
            stream_pacing_ms: 0,
            script_output,
            rcon,
            game,
            library,
            events,
            stream_events,
            specs,
        }
    }

    pub fn with_stream_options(mut self, in_game_fx: bool, pacing_ms: u64) -> Self {
        self.stream_in_game_fx = in_game_fx;
        self.stream_pacing_ms = pacing_ms;
        self
    }

    pub fn clone_for_script(&self) -> Self {
        Self {
            host: self.host.clone(),
            port: self.port,
            password: self.password.clone(),
            read_only: self.read_only,
            stream_in_game_fx: self.stream_in_game_fx,
            stream_pacing_ms: self.stream_pacing_ms,
            script_output: self.script_output.clone(),
            rcon: self.rcon.clone(),
            game: self.game.clone(),
            library: Library::new(Some(self.library.root().to_path_buf())),
            events: self.events.clone(),
            stream_events: self.stream_events.clone(),
            specs: self.specs.clone(),
        }
    }

    pub fn from_config(cfg: &AppConfig) -> Self {
        let lib = if cfg.library_root.trim().is_empty() {
            None
        } else {
            Some(crate::library::expand_tilde(&cfg.library_root))
        };
        let so = if cfg.script_output.trim().is_empty() {
            None
        } else {
            Some(crate::library::expand_tilde(&cfg.script_output))
        };
        Self::new(
            cfg.rcon_host.clone(),
            cfg.rcon_port,
            if cfg.rcon_password.is_empty() {
                None
            } else {
                Some(cfg.rcon_password.clone())
            },
            cfg.read_only,
            lib,
            so,
            cfg.rcon_timeout_secs,
        )
        .with_stream_options(cfg.stream_in_game_fx, cfg.stream_pacing_ms)
    }

    pub fn subscribe_logs(&self) -> broadcast::Receiver<LogEvent> {
        self.events.subscribe()
    }

    pub fn emit_log(&self, source: &str, tool: &str, duration_ms: u64, ok: bool, summary: String) {
        let _ = self.events.send(LogEvent {
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            source: source.to_owned(),
            tool: tool.to_owned(),
            duration_ms,
            ok,
            summary,
        });
    }

    pub fn visible_tools(&self) -> Vec<&ToolSpec> {
        self.specs
            .iter()
            .filter(|s| !(s.write && self.read_only))
            .collect()
    }

    pub fn all_tools(&self) -> &[ToolSpec] {
        &self.specs
    }

    pub fn find_tool(&self, name: &str) -> Option<&ToolSpec> {
        self.specs.iter().find(|s| s.name == name)
    }

    pub fn need_game(&self) -> Result<&Factorio> {
        if self.password.is_none() {
            return Err(Error::Tool(
                "No RCON password configured. Set FACTORIO_RCON_PASSWORD (and FACTORIO_RCON_HOST/PORT) \
                 and start Factorio with --rcon-port/--rcon-password. Offline blueprint/library tools still work."
                    .into(),
            ));
        }
        Ok(&self.game)
    }

    pub async fn snip(&self, name: &str, args: Map<String, Value>, mod_name: Option<&str>) -> Result<Value> {
        let mut clean: Map<String, Value> = args
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .collect();
        // Always enforce fair-play fog-of-war and own-force boundaries inside Lua snippets.
        clean.insert("_fair_play".into(), json!(true));
        if self.stream_in_game_fx {
            clean.insert("_stream_fx".into(), json!(true));
        }
        self.need_game()?
            .snippet(name, Value::Object(clean), mod_name, None)
            .await
    }

    pub fn resolve_bp(
        &self,
        blueprint_string: Option<&str>,
        library_path: Option<&str>,
    ) -> Result<String> {
        if let Some(s) = blueprint_string.filter(|s| !s.trim().is_empty()) {
            return Ok(s.trim().to_owned());
        }
        if let Some(p) = library_path.filter(|s| !s.trim().is_empty()) {
            return self.library.get(p);
        }
        Err(Error::Tool("give blueprint_string or library_path".into()))
    }

    pub async fn query_sizes(&self, names: &[String]) -> Option<HashMap<String, (i32, i32)>> {
        if self.password.is_none() || names.is_empty() {
            return None;
        }
        let mut uniq: Vec<String> = names.iter().filter(|n| !n.is_empty()).cloned().collect();
        uniq.sort();
        uniq.dedup();
        if uniq.is_empty() {
            return None;
        }
        let res = self
            .game
            .snippet("entity_sizes", json!({ "names": uniq }), None, None)
            .await
            .ok()?;
        let obj = res.as_object()?;
        let mut map = HashMap::with_capacity(obj.len());
        for (k, v) in obj {
            if let Some(arr) = v.as_array()
                && arr.len() >= 2
                && let (Some(w), Some(h)) = (arr[0].as_i64(), arr[1].as_i64())
            {
                map.insert(k.clone(), (w as i32, h as i32));
            }
        }
        Some(map)
    }

    pub async fn call_tool(&self, source: &str, name: &str, args: Value) -> Result<ToolOutput> {
        let Some(spec) = self.find_tool(name) else {
            return Err(Error::Tool(format!("unknown tool '{name}'")));
        };
        if spec.write && self.read_only {
            return Err(Error::Tool(format!(
                "tool '{name}' is disabled in read-only mode"
            )));
        }
        let map = match args {
            Value::Object(m) => m,
            Value::Null => Map::new(),
            _ => return Err(Error::Tool("tool arguments must be a JSON object".into())),
        };
        let emit_feed = source != "gui-probe" && source != "cli";
        if emit_feed {
            let start_ev = stream_feed::build_start_event(source, name, &map);
            let _ = self.stream_events.send(start_ev.clone());
            stream_feed::append_event(&start_ev);
        }
        if self.stream_pacing_ms > 0 && emit_feed {
            tokio::time::sleep(Duration::from_millis(self.stream_pacing_ms)).await;
        }
        let t0 = Instant::now();
        let res = match spec.category {
            ToolCategory::Meta | ToolCategory::Map => map::dispatch(self, name, map.clone()).await,
            ToolCategory::Build => {
                if name == "code_mode" {
                    code_mode::dispatch(self, name, map.clone()).await
                } else {
                    build::dispatch(self, name, map.clone()).await
                }
            }
            ToolCategory::Blueprint | ToolCategory::Library => {
                blueprint::dispatch(self, name, map.clone()).await
            }
            ToolCategory::Mods | ToolCategory::Control => {
                mods_control::dispatch(self, name, map.clone()).await
            }
            ToolCategory::Helmod => helmod::dispatch(self, name, map.clone()).await,
        };
        let ms = t0.elapsed().as_millis() as u64;
        if emit_feed {
            let fin_ev = stream_feed::build_finish_event(source, name, &map, ms, &res);
            let _ = self.stream_events.send(fin_ev.clone());
            stream_feed::append_event(&fin_ev);
        }
        match &res {
            Ok(out) => {
                let preview: String = out
                    .to_pretty_string()
                    .replace('\n', " ")
                    .chars()
                    .take(120)
                    .collect();
                self.emit_log(source, name, ms, true, preview);
            }
            Err(e) => {
                self.emit_log(source, name, ms, false, e.to_string());
            }
        }
        res
    }

    pub async fn close(&self) {
        self.rcon.close().await;
    }

    pub fn prompts_list() -> Value {
        json!([
            {
                "name": "factory_overview",
                "title": "Factory overview",
                "description": "Survey the factory: status, production, power, research and bottlenecks.",
                "arguments": [
                    { "name": "surface", "description": "surface name (default nauvis)", "required": false }
                ]
            },
            {
                "name": "helmod_plan",
                "title": "Plan with Helmod",
                "description": "Plan a production line in Helmod and report machines, power and raw inputs.",
                "arguments": [
                    { "name": "product", "description": "target product name", "required": true },
                    { "name": "rate", "description": "target production rate (e.g. '60/min')", "required": true },
                    { "name": "inputs", "description": "comma-separated external inputs", "required": false }
                ]
            },
            {
                "name": "blueprint_design",
                "title": "Design and place a blueprint",
                "description": "Design a blueprint from a description, check it, and place it near a position.",
                "arguments": [
                    { "name": "description", "description": "what the blueprint should do", "required": true },
                    { "name": "near_x", "description": "target area x coordinate", "required": false },
                    { "name": "near_y", "description": "target area y coordinate", "required": false }
                ]
            }
        ])
    }

    pub fn get_prompt(name: &str, args: &Map<String, Value>) -> Result<Value> {
        let str_arg = |k: &str, default: &str| -> String {
            args.get(k)
                .and_then(|v| {
                    v.as_str()
                        .map(ToOwned::to_owned)
                        .or_else(|| Some(v.to_string()))
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| default.to_owned())
        };
        let (desc, text) = match name {
            "factory_overview" => {
                let surface = str_arg("surface", "nauvis");
                (
                    "Survey the factory: status, production, power, research and bottlenecks.",
                    format!(
                        "Give me an overview of my Factorio factory on surface '{surface}'. Use factorio_status, \
                         production_stats (one_hour window, sort by produced and by consumed), power_networks, research_status, \
                         logistic_networks and find_entities(type='assembling-machine'/'furnace'/'mining-drill', details=true) to find \
                         machines that are not 'working' (no ingredients, output full, no power...). Summarize the main production rates, \
                         power headroom, research progress and the top bottlenecks with concrete suggestions."
                    ),
                )
            }
            "helmod_plan" => {
                let product = str_arg("product", "automation-science-pack");
                let rate = str_arg("rate", "60/min");
                let inputs = str_arg("inputs", "iron-plate, copper-plate");
                (
                    "Plan a production line in Helmod and report machines, power and raw inputs.",
                    format!(
                        "Plan production of {product} at {rate} using Helmod. Steps: helmod_create_model with the recipe that makes \
                         {product} and the objective (choose the time unit that matches the rate), then helmod_build_chain with \
                         exclude=[{inputs}] so those stay external inputs, optionally helmod_configure_recipe(recipe_id='all', ...) \
                         for machine tiers/modules, then helmod_get_model. Report the machine counts per recipe (rounded up), total \
                         power, and the required input rates. The model will show up in the player's Helmod GUI."
                    ),
                )
            }
            "blueprint_design" => {
                let description = str_arg("description", "smelting array");
                let near_x = str_arg("near_x", "0");
                let near_y = str_arg("near_y", "0");
                (
                    "Design a blueprint from a description, check it, and output the exchange string for the player.",
                    format!(
                        "Design a Factorio blueprint: {description}. Look up exact prototype names with search_prototypes/recipe_info, \
                         lay it out with blueprint_create (position_mode='tile', directions north/east/south/west) and check the ASCII \
                         preview, validate it with validate_in_game=true, and check material stock with blueprint_bom_compare. \
                         Optionally inspect explored space near ({near_x}, {near_y}) with render_map. \
                         Output the full blueprint exchange string ('0...') clearly so the player can copy and paste it in-game themselves, \
                         and save it to the local library if it is reusable."
                    ),
                )
            }
            other => return Err(Error::Tool(format!("unknown prompt '{other}'"))),
        };
        Ok(json!({
            "description": desc,
            "messages": [{
                "role": "user",
                "content": { "type": "text", "text": text }
            }]
        }))
    }
}

pub(crate) fn obj_schema(props: Value, required: &[&str]) -> Value {
    let mut m = Map::new();
    m.insert("type".into(), json!("object"));
    m.insert("properties".into(), props);
    if !required.is_empty() {
        m.insert("required".into(), json!(required));
    }
    Value::Object(m)
}

pub(crate) fn str_opt<'a>(args: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    args.get(k).and_then(Value::as_str)
}

pub(crate) fn bool_or(args: &Map<String, Value>, k: &str, default: bool) -> bool {
    args.get(k).and_then(Value::as_bool).unwrap_or(default)
}

pub(crate) fn i64_or(args: &Map<String, Value>, k: &str, default: i64) -> i64 {
    args.get(k).and_then(Value::as_i64).unwrap_or(default)
}

pub(crate) fn f64_or(args: &Map<String, Value>, k: &str, default: f64) -> f64 {
    args.get(k).and_then(Value::as_f64).unwrap_or(default)
}
