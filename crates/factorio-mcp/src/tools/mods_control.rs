//! Mods (3 tools) + Game Control (5 tools) = 8 tools.

use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{
    FactorioService, ToolCategory, ToolOutput, ToolSpec, bool_or, f64_or, i64_or, obj_schema,
    str_opt,
};
use crate::error::{Error, Result};

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "list_mods",
            title: "Mods and interfaces",
            category: ToolCategory::Mods,
            description: "Active mods with versions, every remote interface with its function names (callable via call_remote_interface), optionally mod settings.",
            input_schema: obj_schema(
                json!({
                    "include_settings": { "type": "boolean", "default": false },
                    "mod": { "type": "string", "description": "only settings whose name contains this" },
                    "settings_limit": { "type": "integer", "default": 200 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"include_settings": false}"#,
        },
        ToolSpec {
            name: "call_remote_interface",
            title: "Call remote interface",
            category: ToolCategory::Mods,
            description: "Call a mod's remote interface function: remote.call(interface, function, ...). This is the official cross-mod API (e.g. helmod_interface.get_models).",
            input_schema: obj_schema(
                json!({
                    "interface": { "type": "string" },
                    "function": { "type": "string" },
                    "arguments": { "type": "array" }
                }),
                &["interface", "function"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"interface": "freeplay", "function": "get_ship_items", "arguments": []}"#,
        },
        ToolSpec {
            name: "read_mod_storage",
            title: "Read mod storage",
            category: ToolCategory::Mods,
            description: "Read any mod's persistent `storage` table (runs inside that mod's Lua state). Use keys_only first to explore big tables.",
            input_schema: obj_schema(
                json!({
                    "mod": { "type": "string", "description": "mod name, e.g. helmod, or 'level' for the scenario" },
                    "path": { "type": "array", "description": "keys to descend into storage" },
                    "depth": { "type": "integer", "default": 3 },
                    "keys_only": { "type": "boolean", "default": false },
                    "max_entries": { "type": "integer", "default": 200 }
                }),
                &["mod"],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"mod": "helmod", "keys_only": true}"#,
        },
        ToolSpec {
            name: "game_print",
            title: "Print to game chat",
            category: ToolCategory::Control,
            description: "Show a message in the in-game chat/console (e.g. to tell players what the assistant is doing).",
            input_schema: obj_schema(
                json!({
                    "message": { "type": "string" },
                    "player": { "description": "only show to this player (default: everyone)" },
                    "color": { "type": "object", "description": "{r, g, b} 0-1" }
                }),
                &["message"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"message": "Hello from Factorio MCP!"}"#,
        },
        ToolSpec {
            name: "research_queue",
            title: "Research queue",
            category: ToolCategory::Control,
            description: "Add a technology to the research queue, cancel the current research, or clear the queue (the current research is kept).",
            input_schema: obj_schema(
                json!({
                    "action": { "type": "string", "enum": ["add", "cancel_current", "clear_queue"] },
                    "technology": { "type": "string" },
                    "force": { "type": "string" }
                }),
                &["action"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"action": "add", "technology": "automation"}"#,
        },
        ToolSpec {
            name: "deconstruct_area",
            title: "Mark for deconstruction",
            category: ToolCategory::Control,
            description: "Order (or cancel) deconstruction of entities in an explicit area (or position+radius); construction robots do the work.",
            input_schema: obj_schema(
                json!({
                    "surface": { "description": "surface name or index" },
                    "position": { "type": "object" },
                    "radius": { "type": "number" },
                    "area": { "description": "explicit area" },
                    "force": { "type": "string" },
                    "name": { "description": "only these entity names" },
                    "type": { "description": "only these entity types (e.g. tree)" },
                    "cancel": { "type": "boolean", "default": false }
                }),
                &[],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"position": {"x": 0, "y": 0}, "radius": 8, "type": "tree"}"#,
        },
        ToolSpec {
            name: "upgrade_area",
            title: "Mark for upgrade",
            category: ToolCategory::Control,
            description: "Order (or cancel) upgrades of entities in an area; construction robots perform the upgrade.",
            input_schema: obj_schema(
                json!({
                    "surface": { "description": "surface name or index" },
                    "position": { "type": "object" },
                    "radius": { "type": "number" },
                    "area": { "description": "explicit area" },
                    "force": { "type": "string" },
                    "from_name": { "type": "string" },
                    "to_name": { "type": "string" },
                    "to_quality": { "type": "string" },
                    "cancel": { "type": "boolean", "default": false }
                }),
                &[],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"position": {"x": 0, "y": 0}, "radius": 16, "from_name": "transport-belt", "to_name": "fast-transport-belt"}"#,
        },
        ToolSpec {
            name: "take_screenshot",
            title: "Screenshot (rendering client only)",
            category: ToolCategory::Control,
            description: "Render a screenshot and return it as an image. Only works when the game is rendered by a Factorio client running on this machine (not a headless server).",
            input_schema: obj_schema(
                json!({
                    "player": { "description": "player name or index" },
                    "surface": { "description": "surface name or index" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "zoom": { "type": "number", "default": 0.5 },
                    "width": { "type": "integer", "default": 1280 },
                    "height": { "type": "integer", "default": 720 },
                    "show_entity_info": { "type": "boolean", "default": true },
                    "daytime": { "type": ["number", "null"], "default": 0.0 },
                    "wait_seconds": { "type": "number", "default": 10.0 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"zoom": 0.5, "width": 1280, "height": 720}"#,
        },
        ToolSpec {
            name: "map_tags",
            title: "Map chart tags",
            category: ToolCategory::Control,
            description: "List, add, or delete Factorio map chart tags/pins on a surface (great for naming factory zones, marking ore patches, or flagging bottlenecks). Only 'list' is allowed in read-only mode.",
            input_schema: obj_schema(
                json!({
                    "action": { "type": "string", "enum": ["list", "add", "delete"], "default": "list" },
                    "surface": { "description": "surface name or index" },
                    "force": { "type": "string" },
                    "x": { "type": "number", "description": "tag x coordinate (for add)" },
                    "y": { "type": "number", "description": "tag y coordinate (for add)" },
                    "text": { "type": "string", "description": "tag text (for add or delete by text)" },
                    "icon": { "type": "string", "description": "optional signal icon, e.g. 'iron-plate' or 'virtual:signal-A'" },
                    "tag_number": { "type": "integer", "description": "tag_number to delete" },
                    "query": { "type": "string", "description": "filter tag text substring (for list)" },
                    "limit": { "type": "integer", "default": 200 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"action": "list"}"#,
        },
    ]
}

pub async fn dispatch(
    svc: &FactorioService,
    name: &str,
    mut args: Map<String, Value>,
) -> Result<ToolOutput> {
    match name {
        "list_mods" => {
            args.entry("include_settings").or_insert_with(|| json!(false));
            args.entry("settings_limit").or_insert_with(|| json!(200));
            Ok(ToolOutput::Json(svc.snip("list_mods", args, None).await?))
        }
        "call_remote_interface" => {
            let n = args
                .get("arguments")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            args.insert("n".into(), json!(n));
            Ok(ToolOutput::Json(
                svc.snip("call_remote_interface", args, None).await?,
            ))
        }
        "read_mod_storage" => {
            let mod_name = str_opt(&args, "mod")
                .ok_or_else(|| Error::Tool("missing required argument 'mod'".into()))?
                .to_owned();
            args.remove("mod");
            args.entry("path").or_insert_with(|| json!([]));
            args.entry("depth").or_insert_with(|| json!(3));
            args.entry("keys_only").or_insert_with(|| json!(false));
            args.entry("max_entries").or_insert_with(|| json!(200));
            Ok(ToolOutput::Json(
                svc.snip("read_mod_storage", args, Some(&mod_name)).await?,
            ))
        }
        "game_print" => Ok(ToolOutput::Json(svc.snip("game_print", args, None).await?)),
        "research_queue" => Ok(ToolOutput::Json(
            svc.snip("research_queue", args, None).await?,
        )),
        "deconstruct_area" => {
            let has_area = args.get("area").is_some_and(|v| !v.is_null());
            let has_pos_rad = args.get("position").is_some_and(|v| !v.is_null())
                && args.get("radius").is_some_and(|v| !v.is_null());
            if !has_area && !has_pos_rad {
                return Err(Error::Tool(
                    "explicit area or position+radius is required for deconstruct_area".into(),
                ));
            }
            Ok(ToolOutput::Json(
                svc.snip("deconstruct_area", args, None).await?,
            ))
        }
        "upgrade_area" => {
            let has_area = args.get("area").is_some_and(|v| !v.is_null());
            let has_pos_rad = args.get("position").is_some_and(|v| !v.is_null())
                && args.get("radius").is_some_and(|v| !v.is_null());
            if !has_area && !has_pos_rad {
                return Err(Error::Tool(
                    "explicit area or position+radius is required for upgrade_area".into(),
                ));
            }
            let cancel = bool_or(&args, "cancel", false);
            let has_target = str_opt(&args, "to_name").is_some_and(|s| !s.is_empty())
                || str_opt(&args, "to_quality").is_some_and(|s| !s.is_empty());
            if !cancel && !has_target {
                return Err(Error::Tool(
                    "give to_name and/or to_quality (or cancel=true)".into(),
                ));
            }
            Ok(ToolOutput::Json(
                svc.snip("upgrade_area", args, None).await?,
            ))
        }
        "take_screenshot" => {
            let rel = format!("factorio-mcp/shot-{}.png", &Uuid::new_v4().simple().to_string()[..10]);
            let wait_secs = f64_or(&args, "wait_seconds", 10.0).max(0.5);
            let mut m = Map::new();
            for k in ["player", "surface", "x", "y"] {
                if let Some(v) = args.get(k).filter(|v| !v.is_null()) {
                    m.insert(k.into(), v.clone());
                }
            }
            m.insert("zoom".into(), json!(f64_or(&args, "zoom", 0.5)));
            m.insert("width".into(), json!(i64_or(&args, "width", 1280)));
            m.insert("height".into(), json!(i64_or(&args, "height", 720)));
            m.insert(
                "show_entity_info".into(),
                json!(bool_or(&args, "show_entity_info", true)),
            );
            if let Some(dt) = args.get("daytime") {
                if !dt.is_null() {
                    m.insert("daytime".into(), dt.clone());
                }
            } else {
                m.insert("daytime".into(), json!(0.0));
            }
            m.insert("path".into(), json!(rel));
            svc.snip("take_screenshot", m, None).await?;

            let target = svc.script_output.join(&rel);
            let deadline = Instant::now() + Duration::from_secs_f64(wait_secs);
            let mut last_size: Option<u64> = None;
            while Instant::now() < deadline {
                if let Ok(meta) = tokio::fs::metadata(&target).await {
                    let size = meta.len();
                    if size > 0 && last_size == Some(size) {
                        let data = tokio::fs::read(&target).await?;
                        let _ = tokio::fs::remove_file(&target).await;
                        return Ok(ToolOutput::PngImage(data));
                    }
                    last_size = Some(size);
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            Err(Error::Tool(format!(
                "screenshot did not appear at {} within {:.1}s. It only works when a Factorio client on this machine renders the game (not a headless server); set FACTORIO_SCRIPT_OUTPUT if the user-data folder is elsewhere.",
                target.display(),
                wait_secs
            )))
        }
        "map_tags" => {
            let action = str_opt(&args, "action").unwrap_or("list");
            if svc.read_only && action != "list" {
                return Err(Error::Tool(
                    "map_tags add/delete is disabled in read-only mode (only action='list' is allowed)".into(),
                ));
            }
            args.entry("action").or_insert_with(|| json!("list"));
            args.entry("limit").or_insert_with(|| json!(200));
            Ok(ToolOutput::Json(svc.snip("map_tags", args, None).await?))
        }
        _ => Err(Error::Tool(format!("unknown mod/control tool '{name}'"))),
    }
}
