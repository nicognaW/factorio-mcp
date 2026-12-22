//! Blueprint (12 tools) + Local Blueprint Library (4 tools) = 16 tools.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::{FactorioService, ToolCategory, ToolOutput, ToolSpec, bool_or, i64_or, obj_schema, str_opt};
use crate::blueprint as bp;
use crate::error::{Error, Result};

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "blueprint_decode",
            title: "Decode blueprint",
            category: ToolCategory::Blueprint,
            description: "Decode a blueprint / book / planner string offline: label, entity counts, size, approximate bill of materials, recipes, book tree, ASCII preview, optional full JSON.",
            input_schema: obj_schema(
                json!({
                    "blueprint_string": { "type": "string", "description": "blueprint exchange string (starts with 0)" },
                    "library_path": { "type": "string", "description": "or: path in the local library" },
                    "book_path": { "type": "array", "items": { "type": "integer" }, "description": "0-based JSON 'index' values to descend into a blueprint book" },
                    "include_json": { "type": "boolean", "default": false },
                    "ascii": { "type": "boolean", "default": true }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"blueprint_string": "0eNptkMFqwzAMhl+l6GwP4iSD+LpDH6KM4XRqK7CVYKvbSvC7T12htGQn4V/W9wktMMYzzplYwC9Aggn8Q2YghhGjZlsMefOGMWr2hbnQxOD7Vzd0w9C3nWvaxhlAFhLCAn633B6XDz6nETP4xgCHhMoKpWAaI/HRprA/EaN1ip2nosNX7gI/+v+lN3D5q9VAxj3N12HKE9ujbmO/T6irVbMyubvpEIpY4oJZtLFStE+KT1LJrdv9Q23vVMmByzxlsXobWWO7B2x9r/UXEGx1EQ==", "ascii": true}"#,
        },
        ToolSpec {
            name: "blueprint_encode",
            title: "Encode blueprint",
            category: ToolCategory::Blueprint,
            description: "Encode blueprint JSON (e.g. an edited blueprint_decode include_json result) into an importable exchange string.",
            input_schema: obj_schema(
                json!({
                    "blueprint_json": { "description": "blueprint JSON object or JSON string" }
                }),
                &["blueprint_json"],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"blueprint_json": {"blueprint": {"item": "blueprint", "version": 562949953421312, "entities": [{"entity_number": 1, "name": "transport-belt", "position": {"x": 0.5, "y": 0.5}}]}}}"#,
        },
        ToolSpec {
            name: "blueprint_create",
            title: "Create blueprint",
            category: ToolCategory::Blueprint,
            description: "Build a new blueprint from a compact entity list (offline; queries the game for modded entity sizes when connected). Checks overlaps, returns the exchange string, summary and ASCII preview.",
            input_schema: obj_schema(
                json!({
                    "entities": { "type": "array", "items": { "type": "object" }, "description": "[{name, x, y, direction?, recipe?, ...}]" },
                    "label": { "type": "string" },
                    "description": { "type": "string" },
                    "icons": { "type": "array", "items": { "type": "string" } },
                    "tiles": { "type": "array", "items": { "type": "object" } },
                    "wires": { "type": "array", "items": { "type": "array", "items": { "type": "integer" } } },
                    "position_mode": { "type": "string", "enum": ["tile", "center"], "default": "tile" },
                    "snap_to_grid": { "type": "array", "items": { "type": "integer" } },
                    "absolute_snapping": { "type": "boolean", "default": false },
                    "check_overlap": { "type": "boolean", "default": true },
                    "save_to_library": { "type": "string" },
                    "validate_in_game": { "type": "boolean", "default": false }
                }),
                &["entities"],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"label": "Iron Gear Cell", "entities": [{"name": "assembling-machine-2", "x": 0, "y": 0, "recipe": "iron-gear-wheel"}, {"name": "fast-inserter", "x": 3, "y": 1, "direction": "east"}, {"name": "transport-belt", "x": 4, "y": 1, "direction": "north"}]}"#,
        },
        ToolSpec {
            name: "blueprint_validate",
            title: "Validate blueprint in game",
            category: ToolCategory::Blueprint,
            description: "Import a blueprint into the running game (scratch inventory, nothing is placed) to check it against the loaded mods: unknown entities/tiles/recipes, import errors, real cost to build.",
            input_schema: obj_schema(
                json!({
                    "blueprint_string": { "type": "string" },
                    "library_path": { "type": "string" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"blueprint_string": ""}"#,
        },
        ToolSpec {
            name: "blueprint_transform",
            title: "Transform blueprint",
            category: ToolCategory::Blueprint,
            description: "Rotate / mirror a single blueprint offline (uses live entity sizes when connected) and return the new string with an ASCII preview.",
            input_schema: obj_schema(
                json!({
                    "blueprint_string": { "type": "string" },
                    "library_path": { "type": "string" },
                    "rotate": { "type": "integer", "default": 0, "description": "clockwise quarter turns (0-3)" },
                    "flip_x": { "type": "boolean", "default": false },
                    "flip_y": { "type": "boolean", "default": false }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"blueprint_string": "", "rotate": 1}"#,
        },
        ToolSpec {
            name: "blueprint_book_create",
            title: "Create blueprint book",
            category: ToolCategory::Blueprint,
            description: "Bundle several blueprints into a blueprint book string.",
            input_schema: obj_schema(
                json!({
                    "blueprint_strings": { "type": "array", "items": { "type": "string" }, "description": "blueprint strings (or local library paths prefixed with 'lib:')" },
                    "label": { "type": "string" },
                    "description": { "type": "string" }
                }),
                &["blueprint_strings"],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"label": "My Book", "blueprint_strings": []}"#,
        },
        ToolSpec {
            name: "blueprint_capture",
            title: "Capture blueprint from map",
            category: ToolCategory::Blueprint,
            description: "Create a blueprint string from the entities (and optionally tiles) in an area of the live map, like using the blueprint tool. Nothing in the game is changed.",
            input_schema: obj_schema(
                json!({
                    "surface": { "description": "surface name or index" },
                    "position": { "type": "object" },
                    "radius": { "type": "number" },
                    "area": { "description": "explicit area" },
                    "force": { "type": "string" },
                    "label": { "type": "string" },
                    "description": { "type": "string" },
                    "include_entities": { "type": "boolean", "default": true },
                    "include_tiles": { "type": "boolean", "default": false },
                    "include_trains": { "type": "boolean", "default": false },
                    "include_modules": { "type": "boolean", "default": true },
                    "include_fuel": { "type": "boolean", "default": true },
                    "include_station_names": { "type": "boolean", "default": true },
                    "snap_to_grid": { "type": "array", "items": { "type": "integer" } },
                    "absolute_snapping": { "type": "boolean", "default": false },
                    "save_to_library": { "type": "string" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"position": {"x": 0, "y": 0}, "radius": 16, "label": "Captured"}"#,
        },
        ToolSpec {
            name: "blueprint_build",
            title: "Build blueprint",
            category: ToolCategory::Blueprint,
            description: "Place a blueprint on the map as ghosts (construction robots build them), optionally instantly revived. Use render_map first to find free space.",
            input_schema: obj_schema(
                json!({
                    "x": { "type": "number", "description": "target position x (blueprint center)" },
                    "y": { "type": "number", "description": "target position y" },
                    "blueprint_string": { "type": "string" },
                    "library_path": { "type": "string" },
                    "game_library_path": { "type": "array", "items": { "type": "integer" } },
                    "shelf": { "type": "string", "enum": ["game", "player"], "default": "game" },
                    "player": { "description": "player name or index" },
                    "surface": { "description": "surface name or index" },
                    "force": { "type": "string" },
                    "direction": { "type": "string", "enum": ["north", "east", "south", "west"] },
                    "build_mode": { "type": "string", "enum": ["normal", "forced", "superforced"], "default": "forced" },
                    "book_index": { "type": "array", "items": { "type": "integer" } },
                    "skip_fog_of_war": { "type": "boolean", "default": false },
                    "revive": { "type": "boolean", "default": false },
                    "as_player": { "type": "boolean", "default": false }
                }),
                &["x", "y"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"x": 10, "y": 10, "blueprint_string": "", "build_mode": "forced"}"#,
        },
        ToolSpec {
            name: "game_blueprint_library",
            title: "In-game blueprint library",
            category: ToolCategory::Blueprint,
            description: "List the in-game blueprint library (records, books, labels, entity counts). Records are addressed by a 1-based path of indices.",
            input_schema: obj_schema(
                json!({
                    "shelf": { "type": "string", "enum": ["game", "player"], "default": "game" },
                    "player": { "description": "player name or index" },
                    "depth": { "type": "integer", "default": 3 },
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "default": 200 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"shelf": "game", "depth": 3}"#,
        },
        ToolSpec {
            name: "game_blueprint_export",
            title: "Export from in-game library",
            category: ToolCategory::Blueprint,
            description: "Export one record of the in-game blueprint library as an exchange string (plus summary).",
            input_schema: obj_schema(
                json!({
                    "path": { "type": "array", "items": { "type": "integer" }, "description": "1-based record path from game_blueprint_library" },
                    "shelf": { "type": "string", "enum": ["game", "player"], "default": "game" },
                    "player": { "description": "player name or index" },
                    "save_to_library": { "type": "string" }
                }),
                &["path"],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"path": [1], "shelf": "game"}"#,
        },
        ToolSpec {
            name: "player_blueprint",
            title: "Player's held blueprint",
            category: ToolCategory::Blueprint,
            description: "Export the blueprint/book/planner a player currently holds in the cursor (item or library record).",
            input_schema: obj_schema(
                json!({ "player": { "description": "player name or index" } }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "give_blueprint_to_player",
            title: "Give blueprint to player",
            category: ToolCategory::Blueprint,
            description: "Put a blueprint into a player's cursor (or inventory). The player can then place it or press 'Add to library'.",
            input_schema: obj_schema(
                json!({
                    "blueprint_string": { "type": "string" },
                    "library_path": { "type": "string" },
                    "player": { "description": "player name or index" },
                    "to_inventory": { "type": "boolean", "default": false }
                }),
                &[],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"blueprint_string": "", "to_inventory": false}"#,
        },
        ToolSpec {
            name: "library_list",
            title: "Local library: list",
            category: ToolCategory::Library,
            description: "List blueprints stored in the local file library (FACTORIO_MCP_LIBRARY, default ~/.factorio-mcp/blueprints).",
            input_schema: obj_schema(
                json!({
                    "query": { "type": "string" },
                    "folder": { "type": "string" },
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
            name: "library_get",
            title: "Local library: get",
            category: ToolCategory::Library,
            description: "Read a blueprint from the local library.",
            input_schema: obj_schema(
                json!({
                    "path": { "type": "string" },
                    "format": { "type": "string", "enum": ["string", "summary", "both"], "default": "both" }
                }),
                &["path"],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"path": "example"}"#,
        },
        ToolSpec {
            name: "library_save",
            title: "Local library: save",
            category: ToolCategory::Library,
            description: "Save a blueprint string into the local library (folders are created as needed).",
            input_schema: obj_schema(
                json!({
                    "path": { "type": "string" },
                    "blueprint_string": { "type": "string" },
                    "overwrite": { "type": "boolean", "default": false }
                }),
                &["path", "blueprint_string"],
            ),
            write: false,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"path": "demo/gear-cell", "blueprint_string": "", "overwrite": true}"#,
        },
        ToolSpec {
            name: "library_delete",
            title: "Local library: delete",
            category: ToolCategory::Library,
            description: "Delete a blueprint from the local library.",
            input_schema: obj_schema(json!({ "path": { "type": "string" } }), &["path"]),
            write: false,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"path": "demo/gear-cell"}"#,
        },
        ToolSpec {
            name: "blueprint_bom_compare",
            title: "Compare blueprint BOM with storage",
            category: ToolCategory::Blueprint,
            description: "Compute a blueprint's Bill of Materials and compare it against the live game's logistic networks on a surface to show exactly which items are available and which are missing.",
            input_schema: obj_schema(
                json!({
                    "blueprint_string": { "type": "string", "description": "blueprint exchange string" },
                    "library_path": { "type": "string", "description": "or: local library path" },
                    "surface": { "description": "surface name or index (default nauvis)" },
                    "force": { "type": "string", "description": "force name (default player)" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"blueprint_string": "0eNptkMFqwzAMhl+l6GwP4iSD+LpDH6KM4XRqK7CVYKvbSvC7T12htGQn4V/W9wktMMYzzplYwC9Aggn8Q2YghhGjZlsMefOGMWr2hbnQxOD7Vzd0w9C3nWvaxhlAFhLCAn633B6XDz6nETP4xgCHhMoKpWAaI/HRprA/EaN1ip2nosNX7gI/+v+lN3D5q9VAxj3N12HKE9ujbmO/T6irVbMyubvpEIpY4oJZtLFStE+KT1LJrdv9Q23vVMmByzxlsXobWWO7B2x9r/UXEGx1EQ=="}"#,
        },
    ]
}

async fn validate_in_game(svc: &FactorioService, s: &str, obj: &Value) -> Result<Value> {
    let mut ents = BTreeSet::new();
    let mut tiles = BTreeSet::new();
    let mut recipes = BTreeSet::new();
    for (_, child) in bp::iter_blueprints(obj, "") {
        if bp::kind_of(child).ok() == Some("blueprint")
            && let Some(body) = child.get("blueprint").and_then(Value::as_object)
        {
            if let Some(arr) = body.get("entities").and_then(Value::as_array) {
                for e in arr {
                    if let Some(n) = e.get("name").and_then(Value::as_str) {
                        ents.insert(n.to_owned());
                    }
                    if let Some(r) = e.get("recipe").and_then(Value::as_str) {
                        recipes.insert(r.to_owned());
                    }
                }
            }
            if let Some(arr) = body.get("tiles").and_then(Value::as_array) {
                for t in arr {
                    if let Some(n) = t.get("name").and_then(Value::as_str) {
                        tiles.insert(n.to_owned());
                    }
                }
            }
        }
    }
    let ents_v: Vec<String> = ents.into_iter().collect();
    let tiles_v: Vec<String> = tiles.into_iter().collect();
    let recipes_v: Vec<String> = recipes.into_iter().collect();
    svc.need_game()?
        .with_text_arg(s, None, |mut frag| async move {
            frag.insert("entity_names".into(), json!(ents_v));
            frag.insert("tile_names".into(), json!(tiles_v));
            frag.insert("recipe_names".into(), json!(recipes_v));
            svc.snip("bp_inspect_ingame", frag, None).await
        })
        .await
}

pub async fn dispatch(
    svc: &FactorioService,
    name: &str,
    mut args: Map<String, Value>,
) -> Result<ToolOutput> {
    let val = match name {
        "blueprint_decode" => {
            let s = svc.resolve_bp(str_opt(&args, "blueprint_string"), str_opt(&args, "library_path"))?;
            let mut obj = bp::decode(&s)?;
            let mut out = Map::new();
            if let Some(bp_path) = args.get("book_path").and_then(Value::as_array)
                && !bp_path.is_empty()
            {
                let indices: Vec<i64> = bp_path
                    .iter()
                    .map(|v| v.as_i64().ok_or_else(|| Error::Tool("book_path entries must be integers".into())))
                    .collect::<Result<_>>()?;
                obj = bp::get_book_child(&obj, &indices)?;
                out.insert("child_blueprint_string".into(), json!(bp::encode(&obj)?));
            }
            let sizes = if bp::kind_of(&obj)? == "blueprint" {
                let names: Vec<String> = obj
                    .get("blueprint")
                    .and_then(|b| b.get("entities"))
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|e| e.get("name").and_then(Value::as_str).map(ToOwned::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                svc.query_sizes(&names).await
            } else {
                None
            };
            out.insert("summary".into(), bp::summarize(&obj, 6, sizes.as_ref())?);
            if bool_or(&args, "ascii", true) && bp::kind_of(&obj)? == "blueprint" {
                out.insert("ascii".into(), json!(bp::ascii_preview(&obj, 120, sizes.as_ref())?));
            }
            if bool_or(&args, "include_json", false) {
                out.insert("json".into(), obj);
            }
            Value::Object(out)
        }
        "blueprint_encode" => {
            let raw = args
                .remove("blueprint_json")
                .ok_or_else(|| Error::Tool("missing required argument 'blueprint_json'".into()))?;
            let obj = match raw {
                Value::String(s) => serde_json::from_str::<Value>(&s)
                    .map_err(|e| Error::Blueprint(format!("invalid blueprint JSON: {e}")))?,
                other => other,
            };
            bp::kind_of(&obj)?;
            json!({
                "blueprint_string": bp::encode(&obj)?,
                "summary": bp::summarize(&obj, 6, None)?,
            })
        }
        "blueprint_create" => {
            let entities = args
                .get("entities")
                .and_then(Value::as_array)
                .ok_or_else(|| Error::Tool("missing required argument 'entities' (array)".into()))?
                .clone();
            let ent_names: Vec<String> = entities
                .iter()
                .filter_map(|e| e.get("name").and_then(Value::as_str).map(ToOwned::to_owned))
                .collect();
            let sizes = svc.query_sizes(&ent_names).await;
            let icons: Option<Vec<String>> = args.get("icons").and_then(Value::as_array).map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                    .collect()
            });
            let tiles: Option<Vec<Value>> = args.get("tiles").and_then(Value::as_array).cloned();
            let wires: Option<Vec<Value>> = args.get("wires").and_then(Value::as_array).cloned();
            let stg = args
                .get("snap_to_grid")
                .and_then(Value::as_array)
                .filter(|a| a.len() == 2)
                .and_then(|a| Some((a[0].as_i64()?, a[1].as_i64()?)));
            let pos_mode = str_opt(&args, "position_mode").unwrap_or("tile");
            let obj = bp::create_blueprint(
                &entities,
                bp::CreateBlueprintOpts {
                    label: str_opt(&args, "label"),
                    description: str_opt(&args, "description"),
                    icons: icons.as_deref(),
                    tiles: tiles.as_deref(),
                    wires: wires.as_deref(),
                    position_mode: pos_mode,
                    sizes: sizes.as_ref(),
                    version: bp::DEFAULT_VERSION,
                    snap_to_grid: stg,
                    absolute_snapping: bool_or(&args, "absolute_snapping", false),
                    check_overlap: bool_or(&args, "check_overlap", true),
                },
            )?;
            let s = bp::encode(&obj)?;
            let mut out = Map::new();
            out.insert("blueprint_string".into(), json!(s));
            out.insert("summary".into(), bp::summarize(&obj, 6, sizes.as_ref())?);
            out.insert("ascii".into(), json!(bp::ascii_preview(&obj, 120, sizes.as_ref())?));
            if let Some(path) = str_opt(&args, "save_to_library").filter(|p| !p.is_empty()) {
                out.insert("saved".into(), svc.library.save(path, &s, true)?.to_value());
            }
            if bool_or(&args, "validate_in_game", false) {
                out.insert("validation".into(), validate_in_game(svc, &s, &obj).await?);
            }
            Value::Object(out)
        }
        "blueprint_validate" => {
            let s = svc.resolve_bp(str_opt(&args, "blueprint_string"), str_opt(&args, "library_path"))?;
            let obj = bp::decode(&s)?;
            validate_in_game(svc, &s, &obj).await?
        }
        "blueprint_transform" => {
            let s = svc.resolve_bp(str_opt(&args, "blueprint_string"), str_opt(&args, "library_path"))?;
            let obj = bp::decode(&s)?;
            let names: Vec<String> = obj
                .get("blueprint")
                .and_then(|b| b.get("entities"))
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|e| e.get("name").and_then(Value::as_str).map(ToOwned::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let sizes = svc.query_sizes(&names).await;
            let out_obj = bp::transform(
                &obj,
                i64_or(&args, "rotate", 0) as i32,
                bool_or(&args, "flip_x", false),
                bool_or(&args, "flip_y", false),
                (0.0, 0.0),
                sizes.as_ref(),
            )?;
            json!({
                "blueprint_string": bp::encode(&out_obj)?,
                "ascii": bp::ascii_preview(&out_obj, 120, sizes.as_ref())?,
            })
        }
        "blueprint_book_create" => {
            let list = args
                .get("blueprint_strings")
                .and_then(Value::as_array)
                .ok_or_else(|| Error::Tool("missing required argument 'blueprint_strings'".into()))?;
            let mut objs = Vec::with_capacity(list.len());
            for item in list {
                let s = item
                    .as_str()
                    .ok_or_else(|| Error::Tool("blueprint_strings entries must be strings".into()))?;
                let raw = if let Some(lib_path) = s.strip_prefix("lib:") {
                    svc.library.get(lib_path)?
                } else {
                    s.to_owned()
                };
                objs.push(bp::decode(&raw)?);
            }
            let book = bp::create_book(
                &objs,
                str_opt(&args, "label"),
                str_opt(&args, "description"),
                bp::DEFAULT_VERSION,
            )?;
            json!({
                "blueprint_string": bp::encode(&book)?,
                "summary": bp::summarize(&book, 6, None)?,
            })
        }
        "blueprint_capture" => {
            let save_path = str_opt(&args, "save_to_library").map(ToOwned::to_owned);
            args.remove("save_to_library");
            if let Some(stg) = args
                .get("snap_to_grid")
                .and_then(Value::as_array)
                .filter(|a| a.len() == 2)
                .and_then(|a| Some(json!({ "x": a[0].as_i64()?, "y": a[1].as_i64()? })))
            {
                args.insert("snap_to_grid".into(), stg);
            }
            let mut res = svc.snip("bp_capture", args, None).await?;
            if let Some(obj) = res.as_object_mut()
                && let Some(bp_str) = obj
                    .get("blueprint_string")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            {
                if let Ok(decoded) = bp::decode(&bp_str) {
                    if let Ok(sum) = bp::summarize(&decoded, 6, None) {
                        obj.insert("summary".into(), sum);
                    }
                    if let Ok(asc) = bp::ascii_preview(&decoded, 120, None) {
                        obj.insert("ascii".into(), json!(asc));
                    }
                }
                if let Some(p) = save_path.filter(|s| !s.is_empty()) {
                    obj.insert("saved".into(), svc.library.save(&p, &bp_str, true)?.to_value());
                }
            }
            res
        }
        "blueprint_build" => {
            let x = args
                .get("x")
                .and_then(Value::as_f64)
                .ok_or_else(|| Error::Tool("missing required argument 'x'".into()))?;
            let y = args
                .get("y")
                .and_then(Value::as_f64)
                .ok_or_else(|| Error::Tool("missing required argument 'y'".into()))?;
            let mut lua_args = Map::new();
            lua_args.insert("position".into(), json!({ "x": x, "y": y }));
            for k in ["surface", "force", "direction", "book_index"] {
                if let Some(v) = args.get(k).filter(|v| !v.is_null()) {
                    lua_args.insert(k.into(), v.clone());
                }
            }
            lua_args.insert(
                "build_mode".into(),
                json!(str_opt(&args, "build_mode").unwrap_or("forced")),
            );
            lua_args.insert(
                "skip_fog_of_war".into(),
                json!(bool_or(&args, "skip_fog_of_war", false)),
            );
            lua_args.insert("revive".into(), json!(bool_or(&args, "revive", false)));
            if bool_or(&args, "as_player", false) {
                let by = args
                    .get("player")
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or(Value::Bool(true));
                lua_args.insert("by_player".into(), by);
            }
            if let Some(glp) = args.get("game_library_path").filter(|v| !v.is_null()) {
                lua_args.insert("path".into(), glp.clone());
                lua_args.insert(
                    "shelf".into(),
                    json!(str_opt(&args, "shelf").unwrap_or("game")),
                );
                if let Some(p) = args.get("player").filter(|v| !v.is_null()) {
                    lua_args.insert("player".into(), p.clone());
                }
                svc.snip("bp_build", lua_args, None).await?
            } else {
                let s = svc.resolve_bp(
                    str_opt(&args, "blueprint_string"),
                    str_opt(&args, "library_path"),
                )?;
                svc.need_game()?
                    .with_text_arg(&s, None, |frag| async move {
                        for (k, v) in frag {
                            lua_args.insert(k, v);
                        }
                        svc.snip("bp_build", lua_args, None).await
                    })
                    .await?
            }
        }
        "game_blueprint_library" => {
            args.entry("shelf").or_insert_with(|| json!("game"));
            args.entry("depth").or_insert_with(|| json!(3));
            args.entry("limit").or_insert_with(|| json!(200));
            svc.snip("bp_library_list", args, None).await?
        }
        "game_blueprint_export" => {
            let save_path = str_opt(&args, "save_to_library").map(ToOwned::to_owned);
            args.remove("save_to_library");
            args.entry("shelf").or_insert_with(|| json!("game"));
            let mut res = svc.snip("bp_library_export", args, None).await?;
            if let Some(obj) = res.as_object_mut()
                && let Some(bp_str) = obj
                    .get("blueprint_string")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            {
                if let Ok(decoded) = bp::decode(&bp_str)
                    && let Ok(sum) = bp::summarize(&decoded, 6, None)
                {
                    obj.insert("summary".into(), sum);
                }
                if let Some(p) = save_path.filter(|s| !s.is_empty()) {
                    obj.insert("saved".into(), svc.library.save(&p, &bp_str, true)?.to_value());
                }
            }
            res
        }
        "player_blueprint" => {
            let mut res = svc.snip("bp_player", args, None).await?;
            if let Some(obj) = res.as_object_mut()
                && let Some(bp_str) = obj.get("blueprint_string").and_then(Value::as_str)
                && let Ok(decoded) = bp::decode(bp_str)
                && let Ok(sum) = bp::summarize(&decoded, 6, None)
            {
                obj.insert("summary".into(), sum);
            }
            res
        }
        "give_blueprint_to_player" => {
            let s = svc.resolve_bp(str_opt(&args, "blueprint_string"), str_opt(&args, "library_path"))?;
            let player = args.remove("player");
            let to_inv = bool_or(&args, "to_inventory", false);
            svc.need_game()?
                .with_text_arg(&s, None, |mut frag| async move {
                    if let Some(p) = player.filter(|v| !v.is_null()) {
                        frag.insert("player".into(), p);
                    }
                    frag.insert("give".into(), json!(true));
                    frag.insert("to_inventory".into(), json!(to_inv));
                    svc.snip("bp_player", frag, None).await
                })
                .await?
        }
        "library_list" => {
            let limit = i64_or(&args, "limit", 200).max(1) as usize;
            let entries = svc
                .library
                .list(str_opt(&args, "query"), str_opt(&args, "folder"), limit)?;
            json!({
                "root": svc.library.root().to_string_lossy(),
                "entries": entries,
            })
        }
        "library_get" => {
            let path = str_opt(&args, "path")
                .ok_or_else(|| Error::Tool("missing required argument 'path'".into()))?;
            let fmt = str_opt(&args, "format").unwrap_or("both");
            let s = svc.library.get(path)?;
            let mut out = Map::new();
            out.insert("path".into(), json!(path));
            if fmt == "string" || fmt == "both" {
                out.insert("blueprint_string".into(), json!(s));
            }
            if fmt == "summary" || fmt == "both" {
                let decoded = bp::decode(&s)?;
                out.insert("summary".into(), bp::summarize(&decoded, 6, None)?);
            }
            Value::Object(out)
        }
        "library_save" => {
            let path = str_opt(&args, "path")
                .ok_or_else(|| Error::Tool("missing required argument 'path'".into()))?;
            let s = str_opt(&args, "blueprint_string")
                .ok_or_else(|| Error::Tool("missing required argument 'blueprint_string'".into()))?;
            let overwrite = bool_or(&args, "overwrite", false);
            svc.library.save(path, s, overwrite)?.to_value()
        }
        "library_delete" => {
            let path = str_opt(&args, "path")
                .ok_or_else(|| Error::Tool("missing required argument 'path'".into()))?;
            svc.library.delete(path)?;
            json!({ "deleted": path })
        }
        "blueprint_bom_compare" => {
            let s = svc.resolve_bp(str_opt(&args, "blueprint_string"), str_opt(&args, "library_path"))?;
            let obj = bp::decode(&s)?;
            let sum = bp::summarize(&obj, 6, None)?;
            let bom = sum
                .get("bill_of_materials_approx")
                .and_then(Value::as_object)
                .ok_or_else(|| {
                    Error::Tool("blueprint_bom_compare requires a single blueprint (not a book)".into())
                })?;

            let mut logi_args = Map::new();
            if let Some(surf) = args.get("surface").filter(|v| !v.is_null()) {
                logi_args.insert("surface".into(), surf.clone());
            }
            if let Some(force) = args.get("force").filter(|v| !v.is_null()) {
                logi_args.insert("force".into(), force.clone());
            }
            logi_args.insert("limit".into(), json!(500));
            logi_args.insert("network_limit".into(), json!(50));
            let logi = svc.snip("logistics", logi_args, None).await?;

            let mut stock: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
            let mut surfaces_seen: Vec<String> = Vec::new();
            if let Some(nets) = logi.get("networks").and_then(Value::as_array) {
                for net in nets {
                    if let Some(sn) = net.get("surface").and_then(Value::as_str)
                        && !surfaces_seen.iter().any(|x| x == sn)
                    {
                        surfaces_seen.push(sn.to_owned());
                    }
                    if let Some(items) = net.get("contents").and_then(Value::as_array) {
                        for it in items {
                            let Some(iname) = it.get("name").and_then(Value::as_str) else {
                                continue;
                            };
                            let count = it.get("count").and_then(Value::as_i64).unwrap_or(0);
                            let key = match it.get("quality").and_then(Value::as_str) {
                                Some(q) if !q.is_empty() && q != "normal" => format!("{iname}@{q}"),
                                _ => iname.to_owned(),
                            };
                            *stock.entry(key).or_insert(0) += count;
                        }
                    }
                }
            }
            let surf_label = str_opt(&args, "surface")
                .map(ToOwned::to_owned)
                .or_else(|| surfaces_seen.first().cloned())
                .unwrap_or_else(|| "all".into());

            let mut missing = Vec::new();
            let mut sufficient = Vec::new();
            for (item, req_v) in bom {
                let required = req_v.as_i64().unwrap_or(0);
                let available = *stock.get(item).unwrap_or(&0);
                if available < required {
                    missing.push(json!({
                        "item": item,
                        "required": required,
                        "available": available,
                        "shortage": required - available,
                    }));
                } else {
                    sufficient.push(json!({
                        "item": item,
                        "required": required,
                        "available": available,
                    }));
                }
            }
            missing.sort_by(|a, b| {
                b["shortage"]
                    .as_i64()
                    .unwrap_or(0)
                    .cmp(&a["shortage"].as_i64().unwrap_or(0))
            });
            json!({
                "label": sum.get("label"),
                "surface": surf_label,
                "logistic_networks_checked": logi.get("network_count").and_then(Value::as_i64).unwrap_or(0),
                "ready": missing.is_empty(),
                "missing_count": missing.len(),
                "missing": missing,
                "sufficient": sufficient,
            })
        }
        _ => return Err(Error::Tool(format!("unknown blueprint/library tool '{name}'"))),
    };
    Ok(ToolOutput::Json(val))
}
