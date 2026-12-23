//! Read-only Mod inspection + Read-only Map Tags + Screenshot tools (4 zero-cheat tools).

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
            description: "Active mods with versions, registered remote interfaces, and optionally startup/global mod settings (read-only).",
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
            name: "read_mod_storage",
            title: "Read mod storage",
            category: ToolCategory::Mods,
            description: "Read an installed mod's persistent `storage` table (e.g. 'helmod', 'factoryplanner'). Scenario internals ('level') are blocked in zero-cheat mode. Use keys_only first to explore big tables.",
            input_schema: obj_schema(
                json!({
                    "mod": { "type": "string", "description": "installed mod name, e.g. 'helmod'" },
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
            name: "map_tags",
            title: "Map chart tags (read-only)",
            category: ToolCategory::Control,
            description: "List Factorio map chart tags/pins on a surface so the AI can understand human-named factory zones. Strictly read-only in zero-cheat mode.",
            input_schema: obj_schema(
                json!({
                    "surface": { "description": "surface name or index" },
                    "query": { "type": "string", "description": "filter tag text substring" },
                    "limit": { "type": "integer", "default": 200 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "take_screenshot",
            title: "Screenshot (rendering client only)",
            category: ToolCategory::Control,
            description: "Render a screenshot of an explored (charted) area at actual in-game daytime and return it as an image. Only works when a Factorio client on this machine renders the game.",
            input_schema: obj_schema(
                json!({
                    "player": { "description": "player name or index" },
                    "surface": { "description": "surface name or index" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "description": "Optional alternative to top-level x/y." },
                    "zoom": { "type": "number", "default": 0.5 },
                    "width": { "type": "integer", "default": 1280 },
                    "height": { "type": "integer", "default": 720 },
                    "show_entity_info": { "type": "boolean", "default": true },
                    "wait_seconds": { "type": "number", "default": 10.0 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"zoom": 0.5, "width": 1280, "height": 720}"#,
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
        "read_mod_storage" => {
            let mod_name = str_opt(&args, "mod")
                .ok_or_else(|| Error::Tool("missing required argument 'mod'".into()))?
                .trim()
                .to_owned();
            if mod_name.is_empty() || mod_name.eq_ignore_ascii_case("level") {
                return Err(Error::Tool(
                    "reading scenario ('level') internals is disabled in zero-cheat mode; specify an installed mod name such as 'helmod'".into(),
                ));
            }
            args.remove("mod");
            args.entry("path").or_insert_with(|| json!([]));
            args.entry("depth").or_insert_with(|| json!(3));
            args.entry("keys_only").or_insert_with(|| json!(false));
            args.entry("max_entries").or_insert_with(|| json!(200));
            Ok(ToolOutput::Json(
                svc.snip("read_mod_storage", args, Some(&mod_name)).await?,
            ))
        }
        "map_tags" => {
            if let Some(action) = str_opt(&args, "action")
                && action != "list"
            {
                return Err(Error::Tool(
                    "map_tags only supports read-only action='list' in zero-cheat mode".into(),
                ));
            }
            args.insert("action".into(), json!("list"));
            args.entry("limit").or_insert_with(|| json!(200));
            Ok(ToolOutput::Json(svc.snip("map_tags", args, None).await?))
        }
        "take_screenshot" => {
            let rel = format!(
                "factorio-mcp/shot-{}.png",
                &Uuid::new_v4().simple().to_string()[..10]
            );
            let wait_secs = f64_or(&args, "wait_seconds", 10.0).max(0.5);
            let mut m = Map::new();
            for k in ["player", "surface", "x", "y", "position"] {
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
        _ => Err(Error::Tool(format!("unknown mod/control tool '{name}'"))),
    }
}
