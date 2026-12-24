//! Read-only Mod inspection + Read-only Map Tags + Screenshot + MP Rejoin helper (5 zero-cheat tools).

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
            description: "Render a screenshot of an explored (charted) area at actual in-game daytime and return both structured JSON metadata (including written file path) and the PNG image when script-output is accessible. In headless-server + separate rendering-client MP setups where script-output is on the client, returns an explicit structured status with the relative path instead of an empty string.",
            input_schema: obj_schema(
                json!({
                    "player": { "description": "player name or index" },
                    "by_player": { "description": "alias for player (Factorio game.take_screenshot parameter name)" },
                    "surface": { "description": "surface name or index" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "description": "Optional alternative to top-level x/y." },
                    "zoom": { "type": "number", "default": 0.5 },
                    "width": { "type": "integer", "default": 1280 },
                    "height": { "type": "integer", "default": 720 },
                    "resolution": { "description": "Optional [width, height] array or {x, y} / {width, height} object overriding width/height." },
                    "show_gui": { "type": "boolean", "default": false, "description": "Whether to render the Factorio HUD/GUI overlay (default false for clean factory views)." },
                    "show_entity_info": { "type": "boolean", "default": true },
                    "path": { "type": "string", "description": "Optional relative PNG path under Factorio's script-output/ (e.g. 'factorio-mcp/base.png')." },
                    "keep_file": { "type": "boolean", "default": true, "description": "Keep the rendered PNG on disk so `path` can be read by external tools (auto-prunes old auto-named shots beyond 50)." },
                    "return_image": { "type": "boolean", "default": true, "description": "Include MCP base64 image block alongside JSON metadata when the file is readable (default true)." },
                    "wait_seconds": { "type": "number", "default": 10.0 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"zoom": 0.5, "resolution": [1280, 720], "show_gui": false}"#,
        },
        ToolSpec {
            name: "prepare_mp_rejoin",
            title: "Prepare headless MP server for client rejoin",
            category: ToolCategory::Control,
            description: "Cleanly stop active tick-driven AI jobs and temporarily detach dynamic `/sc` event hooks (`on_tick` and `on_script_path_request_finished`) on a headless multiplayer server so a rendering/spectator client can reconnect without triggering `multiplayer.script-event-mismatch`. Strictly zero-cheat; runtime hooks automatically re-register in lockstep across all connected peers on the next AI action.",
            input_schema: obj_schema(
                json!({
                    "cancel_crafting": { "type": "boolean", "default": false, "description": "Also cancel active AI hand-crafting queues (default false; native crafting continues safely without on_tick)." },
                    "force_clear_handlers": { "type": "boolean", "default": false, "description": "Force both event handlers to nil instead of restoring any pre-MCP scenario handler (default false)." }
                }),
                &[],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "memo_write",
            title: "Write persistent spatial engineering memo",
            category: ToolCategory::Control,
            description: "Store a persistent spatial note in Factorio save `storage` (zero-cheat pure metadata; survives context compactions). Automatically attaches `spatial_memos` whenever `ai_place` or `ai_rotate` touches the zone. Tag `intentional_sushi` (or `sushi`/`allow_mixed`) to mark deliberate sushi-belt zones.",
            input_schema: obj_schema(
                json!({
                    "id": { "type": "string", "description": "Optional stable memo ID to create/update (auto-generated if omitted)." },
                    "surface": { "description": "surface name or index" },
                    "area": { "description": "Bounding box `{left_top:{x,y}, right_bottom:{x,y}}` or `[[x1,y1],[x2,y2]]`." },
                    "x": { "type": "number", "description": "Center X when `area` is omitted." },
                    "y": { "type": "number", "description": "Center Y when `area` is omitted." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "radius": { "type": "number", "default": 4, "description": "Half-width in tiles when using x/y or position." },
                    "tag": { "type": "string", "default": "note", "description": "Category tag, e.g. 'intentional_sushi', 'do_not_merge', 'reserved_bus', 'mall'." },
                    "note": { "type": "string", "description": "Concise engineering intent note (<= 400 chars)." },
                    "warn_on_touch": { "type": "boolean", "default": true, "description": "Auto-attach this memo when ai_place/ai_rotate touches its area." }
                }),
                &["note"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"id": "mall_sushi", "x": 10, "y": -20, "radius": 8, "tag": "intentional_sushi", "note": "Circuit-controlled sushi mall loop; do not flush or reroute."}"#,
        },
        ToolSpec {
            name: "memo_query",
            title: "Query spatial engineering memos",
            category: ToolCategory::Control,
            description: "List persistent spatial memos stored in the save, optionally filtered by area, position+radius, tag, or substring query (read-only).",
            input_schema: obj_schema(
                json!({
                    "surface": { "description": "surface name or index" },
                    "area": { "description": "Optional bounding box filter." },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "radius": { "type": "number", "default": 16 },
                    "tag": { "type": "string" },
                    "query": { "type": "string", "description": "Case-insensitive substring match against id/tag/note." },
                    "limit": { "type": "integer", "default": 64 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "memo_delete",
            title: "Delete spatial engineering memo",
            category: ToolCategory::Control,
            description: "Remove a persistent spatial memo by `id` from save storage.",
            input_schema: obj_schema(
                json!({
                    "surface": { "description": "surface name or index" },
                    "id": { "type": "string", "description": "Memo ID to remove." }
                }),
                &["id"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"id": "mall_sushi"}"#,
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
            let custom_rel = str_opt(&args, "path").map(str::trim).filter(|s| !s.is_empty());
            let rel = if let Some(p) = custom_rel {
                let p = p.replace('\\', "/");
                if p.starts_with('/') || p.contains("..") || p.contains(':') {
                    return Err(Error::Tool(
                        "take_screenshot 'path' must be a safe relative path inside script-output/ (no leading '/', ':', or '..')".into(),
                    ));
                }
                if p.ends_with(".png") || p.ends_with(".jpg") || p.ends_with(".jpeg") {
                    p
                } else {
                    format!("{p}.png")
                }
            } else {
                format!(
                    "factorio-mcp/shot-{}.png",
                    &Uuid::new_v4().simple().to_string()[..10]
                )
            };
            let wait_secs = f64_or(&args, "wait_seconds", 10.0).clamp(0.5, 30.0);
            let keep_file = bool_or(&args, "keep_file", true);
            let return_image = bool_or(&args, "return_image", true);
            let mut width = i64_or(&args, "width", 1280);
            let mut height = i64_or(&args, "height", 720);
            if let Some(res) = args.get("resolution") {
                if let Some(arr) = res.as_array()
                    && arr.len() >= 2
                {
                    if let Some(w) = arr[0].as_i64().or_else(|| arr[0].as_f64().map(|v| v as i64)) {
                        width = w;
                    }
                    if let Some(h) = arr[1].as_i64().or_else(|| arr[1].as_f64().map(|v| v as i64)) {
                        height = h;
                    }
                } else if let Some(obj) = res.as_object() {
                    if let Some(w) = obj
                        .get("width")
                        .or_else(|| obj.get("x"))
                        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                    {
                        width = w;
                    }
                    if let Some(h) = obj
                        .get("height")
                        .or_else(|| obj.get("y"))
                        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                    {
                        height = h;
                    }
                }
            }
            width = width.clamp(64, 4096);
            height = height.clamp(64, 4096);
            let zoom = f64_or(&args, "zoom", 0.5).clamp(0.1, 4.0);
            let show_gui = bool_or(&args, "show_gui", false);
            let show_entity_info = bool_or(&args, "show_entity_info", true);

            let mut m = Map::new();
            for k in ["player", "by_player", "surface", "x", "y", "position"] {
                if let Some(v) = args.get(k).filter(|v| !v.is_null()) {
                    m.insert(k.into(), v.clone());
                }
            }
            m.insert("zoom".into(), json!(zoom));
            m.insert("width".into(), json!(width));
            m.insert("height".into(), json!(height));
            m.insert("show_gui".into(), json!(show_gui));
            m.insert("show_entity_info".into(), json!(show_entity_info));
            m.insert("path".into(), json!(rel));
            let lua_res = svc.snip("take_screenshot", m, None).await?;

            let target = svc.script_output.join(&rel);
            let deadline = Instant::now() + Duration::from_secs_f64(wait_secs);
            let mut last_size: Option<u64> = None;
            while Instant::now() < deadline {
                if let Ok(meta) = tokio::fs::metadata(&target).await {
                    let size = meta.len();
                    if size > 0 && last_size == Some(size) {
                        let data = tokio::fs::read(&target).await?;
                        let kept_path = if keep_file {
                            // Prune older auto-named shots beyond 50 so disk usage stays bounded.
                            if custom_rel.is_none()
                                && let Some(parent) = target.parent()
                                && let Ok(mut rd) = tokio::fs::read_dir(parent).await
                            {
                                let mut shots = Vec::new();
                                while let Ok(Some(ent)) = rd.next_entry().await {
                                    let p = ent.path();
                                    if p.file_name()
                                        .and_then(|n| n.to_str())
                                        .is_some_and(|n| n.starts_with("shot-") && n.ends_with(".png"))
                                        && let Ok(md) = ent.metadata().await
                                        && let Ok(mt) = md.modified()
                                    {
                                        shots.push((mt, p));
                                    }
                                }
                                if shots.len() > 50 {
                                    shots.sort_by_key(|(mt, _)| *mt);
                                    for (_, old) in shots.into_iter().take(10) {
                                        let _ = tokio::fs::remove_file(old).await;
                                    }
                                }
                            }
                            Some(target.display().to_string())
                        } else {
                            let _ = tokio::fs::remove_file(&target).await;
                            None
                        };
                        let meta_json = json!({
                            "ok": true,
                            "status": "captured",
                            "file_accessible": true,
                            "path": kept_path,
                            "relative_path": rel,
                            "bytes": data.len(),
                            "player": lua_res.get("player"),
                            "surface": lua_res.get("surface"),
                            "position": lua_res.get("position"),
                            "resolution": [width, height],
                            "zoom": zoom,
                            "show_gui": show_gui,
                            "show_entity_info": show_entity_info
                        });
                        if return_image {
                            return Ok(ToolOutput::PngImage(data, Some(meta_json)));
                        }
                        return Ok(ToolOutput::Json(meta_json));
                    }
                    last_size = Some(size);
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            // Lua succeeded (a connected rendering player exists and game.take_screenshot ran),
            // but the PNG was not seen under svc.script_output (e.g. headless server + separate rendering client).
            Ok(ToolOutput::Json(json!({
                "ok": true,
                "status": "dispatched_to_client",
                "file_accessible": false,
                "relative_path": rel,
                "checked_path": target.display().to_string(),
                "player": lua_res.get("player"),
                "surface": lua_res.get("surface"),
                "position": lua_res.get("position"),
                "resolution": [width, height],
                "zoom": zoom,
                "show_gui": show_gui,
                "show_entity_info": show_entity_info,
                "hint": format!(
                    "game.take_screenshot was dispatched to connected player {}, but no PNG appeared at {} within {:.1}s. In headless-server + separate rendering-client MP setups, the client writes to its own <write-data>/script-output/{}; set FACTORIO_SCRIPT_OUTPUT to the rendering client's script-output folder to return the file path and image directly.",
                    lua_res.get("player").and_then(Value::as_str).unwrap_or("?"),
                    target.display(),
                    wait_secs,
                    rel
                )
            })))
        }
        "prepare_mp_rejoin" => {
            args.insert("action".into(), json!("prepare_mp_rejoin"));
            Ok(ToolOutput::Json(svc.snip("ai_agent", args, None).await?))
        }
        "memo_write" => {
            args.insert("action".into(), json!("write"));
            Ok(ToolOutput::Json(svc.snip("spatial_memo", args, None).await?))
        }
        "memo_query" => {
            args.insert("action".into(), json!("query"));
            Ok(ToolOutput::Json(svc.snip("spatial_memo", args, None).await?))
        }
        "memo_delete" => {
            args.insert("action".into(), json!("delete"));
            Ok(ToolOutput::Json(svc.snip("spatial_memo", args, None).await?))
        }
        _ => Err(Error::Tool(format!("unknown mod/control tool '{name}'"))),
    }
}
