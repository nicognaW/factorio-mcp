//! Meta & Map/Stats/Prototypes tools (16 tools).

use serde_json::{Map, Value, json};

use super::{FactorioService, ToolCategory, ToolOutput, ToolSpec, obj_schema, str_opt};
use crate::error::{Error, Result};

const PRECISION_ENUM: &[&str] = &[
    "five_seconds",
    "one_minute",
    "ten_minutes",
    "one_hour",
    "ten_hours",
    "fifty_hours",
    "two_hundred_fifty_hours",
    "one_thousand_hours",
];

fn surface_prop() -> Value {
    json!({ "description": "surface name, planet/platform name, or index (default: player's surface or nauvis)" })
}

fn force_prop() -> Value {
    json!({ "type": "string", "description": "force name (default: player's force / 'player')" })
}

fn player_prop() -> Value {
    json!({ "description": "player name or index (default: first connected player)" })
}

fn pos_prop() -> Value {
    json!({ "type": "object", "description": "center position {x, y} (default: player position or 0,0)" })
}

fn area_prop() -> Value {
    json!({ "description": "explicit area {left_top:{x,y}, right_bottom:{x,y}} or [[x1,y1],[x2,y2]]; overrides position/radius" })
}

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "factorio_status",
            title: "Game status",
            category: ToolCategory::Meta,
            description: "Game overview: version, tick/play time, active mods, players, surfaces, forces, current research, remote interfaces. Call this first.",
            input_schema: obj_schema(json!({}), &[]),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "run_lua",
            title: "Run Lua",
            category: ToolCategory::Meta,
            description: "Execute arbitrary Lua in the game (escape hatch for anything the other tools don't cover). The return value is converted to JSON. Runs as a /sc console command, deterministic for multiplayer; never assign globals.",
            input_schema: obj_schema(
                json!({
                    "code": { "type": "string", "description": "Lua function body. Use `return <table>` to send data back; `args` holds the args table; prelude helpers live in `MCP`." },
                    "mod": { "type": "string", "description": "run inside this mod's Lua state (e.g. 'helmod') to access its storage/functions; default is the scenario (level)" },
                    "args": { "type": "object", "description": "JSON args passed to the code as `args`" }
                }),
                &["code"],
            ),
            write: true,
            read_only_hint: false,
            destructive_hint: true,
            example_args: r#"{"code": "return { tick = game.tick, surface = game.surfaces[1].name }"}"#,
        },
        ToolSpec {
            name: "list_surfaces",
            title: "Surfaces",
            category: ToolCategory::Map,
            description: "List surfaces (planets, space platforms) with daytime, map size, seed, pollution, global electric network flag, and platform speed/weight.",
            input_schema: obj_schema(
                json!({
                    "count_chunks": { "type": "boolean", "default": false, "description": "also count generated/total chunks (slower)" },
                    "count_entities": { "type": "boolean", "default": false, "description": "also count the force's entities per surface" },
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"count_entities": true}"#,
        },
        ToolSpec {
            name: "list_players",
            title: "Players",
            category: ToolCategory::Map,
            description: "Players with connection state, position, surface, controller, selection, cursor/ghost and optionally inventory.",
            input_schema: obj_schema(
                json!({
                    "player": player_prop(),
                    "include_inventory": { "type": "boolean", "default": false, "description": "include main inventory contents" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"include_inventory": false}"#,
        },
        ToolSpec {
            name: "find_entities",
            title: "Find entities",
            category: ToolCategory::Map,
            description: "Search entities in an area (or the whole surface if no position/radius/area). Without name/type filters, trees, resources, ghosts and enemies are excluded.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "half size of the square area around position, in tiles" },
                    "area": area_prop(),
                    "name": { "description": "entity prototype name(s)" },
                    "type": { "description": "entity type(s), e.g. assembling-machine, inserter, resource" },
                    "force": force_prop(),
                    "limit": { "type": "integer", "default": 200, "description": "max entities returned" },
                    "details": { "type": "boolean", "default": false, "description": "add recipe/status/amount/health per entity" },
                    "include_enemies": { "type": "boolean", "default": false, "description": "include biters/spawners/worms when no name/type filter is set" },
                    "count_total": { "type": "boolean", "default": false, "description": "count full-surface total even when truncated (slower on huge maps)" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"position": {"x": 0, "y": 0}, "radius": 32, "limit": 50}"#,
        },
        ToolSpec {
            name: "count_entities",
            title: "Count entities",
            category: ToolCategory::Map,
            description: "Count a force's entities by name and by type in an area or on the whole surface (ghosts counted as 'ghost:<name>'). Instant O(1) when counting whole single-surface maps or surface='all'.",
            input_schema: obj_schema(
                json!({
                    "surface": { "description": "surface name/index, or 'all' for whole-force counts (instant O(1))" },
                    "position": pos_prop(),
                    "radius": { "type": "number" },
                    "area": area_prop(),
                    "type": { "description": "limit to entity type(s)" },
                    "name": { "description": "limit to prototype name(s)" },
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"surface": "nauvis"}"#,
        },
        ToolSpec {
            name: "inspect_entity",
            title: "Inspect entity",
            category: ToolCategory::Map,
            description: "Deep inspection of one entity: status, recipe & progress, inventories, fluids (with capacity/filter), energy, fuel, modules, beacons/effects, splitters, underground belts, circuit wires/signals, train info, inserter targets.",
            input_schema: obj_schema(
                json!({
                    "unit_number": { "type": "integer", "description": "entity unit_number (from find_entities)" },
                    "x": { "type": "number", "description": "entity x coordinate (pair with y)" },
                    "y": { "type": "number", "description": "entity y coordinate (pair with x)" },
                    "position": { "type": "object", "description": "alternative to x, y: {x, y}" },
                    "name": { "type": "string", "description": "prototype name to disambiguate at a position" },
                    "surface": surface_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"x": 0, "y": 0}"#,
        },
        ToolSpec {
            name: "find_resources",
            title: "Find resources",
            category: ToolCategory::Map,
            description: "Resource totals and connected ore patches (amount, tiles, center, bounding area) around a position.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "default": 64, "description": "search radius in tiles (keep <= ~300)" },
                    "area": area_prop(),
                    "name": { "type": "string", "description": "resource name, e.g. iron-ore, crude-oil" },
                    "limit": { "type": "integer", "default": 50, "description": "max patches returned" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"position": {"x": 0, "y": 0}, "radius": 96}"#,
        },
        ToolSpec {
            name: "render_map",
            title: "Render ASCII map",
            category: ToolCategory::Map,
            description: "Render an area as a character grid (one char per tile) with a legend: buildings as letters, belts/splitters/inserters as arrows, ores as lowercase, water '~', lava '!'. Best tool for spatial reasoning before building.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "default": 16, "description": "half size in tiles (area must be <= max_cells)" },
                    "area": area_prop(),
                    "trees": { "type": "boolean", "default": true, "description": "show trees/rocks/cliffs" },
                    "show_floor": { "type": "boolean", "default": false, "description": "mark concrete/stone path/platform floor tiles as '_'" },
                    "max_cells": { "type": "integer", "default": 10000, "description": "max tile count (width*height) to render" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"position": {"x": 0, "y": 0}, "radius": 16}"#,
        },
        ToolSpec {
            name: "production_stats",
            title: "Production statistics",
            category: ToolCategory::Map,
            description: "Quality-aware item and fluid production/consumption per minute (over the chosen window) and all-time totals for a force on a surface.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "precision": { "type": "string", "enum": PRECISION_ENUM, "default": "one_minute" },
                    "names": { "type": "array", "items": { "type": "string" }, "description": "only these items/fluids (supports 'name@quality')" },
                    "sort": { "type": "string", "enum": ["produced_per_min", "consumed_per_min", "produced_total", "consumed_total"], "default": "produced_per_min" },
                    "limit": { "type": "integer", "default": 40 },
                    "include_kills": { "type": "boolean", "default": false },
                    "include_pollution": { "type": "boolean", "default": false }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"precision": "one_minute", "limit": 20}"#,
        },
        ToolSpec {
            name: "power_networks",
            title: "Power networks",
            category: ToolCategory::Map,
            description: "Electric networks (including space platforms' global network): quality-aware average watts per entity, accumulator storage (joules), and real-time last-tick satisfaction.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "precision": { "type": "string", "enum": PRECISION_ENUM, "default": "one_minute" },
                    "limit": { "type": "integer", "default": 20 },
                    "entity_limit": { "type": "integer", "default": 50 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"precision": "one_minute"}"#,
        },
        ToolSpec {
            name: "research_status",
            title: "Research",
            category: ToolCategory::Map,
            description: "Current research, queue, progress, researchable technologies, or details for one technology.",
            input_schema: obj_schema(
                json!({
                    "force": force_prop(),
                    "technology": { "type": "string", "description": "give a technology name for its details (prereqs, cost, effects)" },
                    "list_researched": { "type": "boolean", "default": false },
                    "limit": { "type": "integer", "default": 100 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "trains",
            title: "Trains",
            category: ToolCategory::Map,
            description: "Train stops (name, position, trains count/limit) and trains (state, station, schedule, interrupts, cargo).",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "limit": { "type": "integer", "default": 100 },
                    "stops_limit": { "type": "integer", "default": 100 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "logistic_networks",
            title: "Logistic networks",
            category: ToolCategory::Map,
            description: "Logistic networks: robot counts, roboports and stored item contents.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "limit": { "type": "integer", "default": 50 },
                    "network_limit": { "type": "integer", "default": 25 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "search_prototypes",
            title: "Search prototypes",
            category: ToolCategory::Map,
            description: "Look up internal prototype names (works with any mod set). Use details=true for recipe ingredients/products, machine sizes, crafting speeds.",
            input_schema: obj_schema(
                json!({
                    "kind": {
                        "type": "string",
                        "enum": ["item", "fluid", "recipe", "entity", "technology", "tile", "quality", "space_location", "recipe_category", "module_category"],
                        "default": "item"
                    },
                    "query": { "type": "string", "description": "substring of the internal name" },
                    "type": { "type": "string", "description": "prototype type filter, e.g. assembling-machine" },
                    "details": { "type": "boolean", "default": false },
                    "force": force_prop(),
                    "limit": { "type": "integer", "default": 100 },
                    "hidden": { "type": "boolean", "default": false }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"kind": "recipe", "query": "circuit", "details": true, "limit": 10}"#,
        },
        ToolSpec {
            name: "recipe_info",
            title: "Recipe info",
            category: ToolCategory::Map,
            description: "Recipe details (ingredients, products, probabilities, catalyst/temperature, compatible machines, unlocking tech) and item usage (produced_by / used_by).",
            input_schema: obj_schema(
                json!({
                    "recipe": { "type": "string", "description": "recipe name: full details, machines that can craft it, unlocking technology" },
                    "item": { "type": "string", "description": "item/fluid name: which recipes produce / consume it" },
                    "force": force_prop(),
                    "limit": { "type": "integer", "default": 30 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"recipe": "electronic-circuit"}"#,
        },
        ToolSpec {
            name: "factory_health_check",
            title: "Factory health check",
            category: ToolCategory::Map,
            description: "One-shot factory diagnostic scan: finds stalled/idle machines grouped by reason (no_ingredients, output_full, no_power...), power brownouts, ghost/deconstruction/upgrade backlog, damaged buildings, and stalled trains.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "optional search radius (omit for whole surface)" },
                    "area": area_prop(),
                    "sample_limit": { "type": "integer", "default": 8, "description": "max sample entities per issue category" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"sample_limit": 8}"#,
        },
        ToolSpec {
            name: "alerts",
            title: "Active alerts",
            category: ToolCategory::Map,
            description: "Read active Factorio alerts (entities destroyed/damaged, turrets out of ammo, missing construction materials, train no path, custom speaker alerts).",
            input_schema: obj_schema(
                json!({
                    "player": player_prop(),
                    "limit": { "type": "integer", "default": 50 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "circuit_signals",
            title: "Circuit network signals",
            category: ToolCategory::Map,
            description: "Read live red & green circuit wire signals on a specific entity (by unit_number) or across all wired entities in an area (position+radius or area).",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "unit_number": { "type": "integer", "description": "specific entity unit_number" },
                    "position": pos_prop(),
                    "radius": { "type": "number", "default": 16 },
                    "area": area_prop(),
                    "name": { "type": "string", "description": "filter entity prototype name" },
                    "limit": { "type": "integer", "default": 40 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"position": {"x": 0, "y": 0}, "radius": 24}"#,
        },
    ]
}

pub async fn dispatch(
    svc: &FactorioService,
    name: &str,
    mut args: Map<String, Value>,
) -> Result<ToolOutput> {
    let val = match name {
        "factorio_status" => svc.snip("server_info", Map::new(), None).await?,
        "run_lua" => {
            let code = str_opt(&args, "code")
                .ok_or_else(|| Error::Tool("missing required argument 'code'".into()))?
                .to_owned();
            let mod_name = str_opt(&args, "mod").map(ToOwned::to_owned);
            let lua_args = args.remove("args").unwrap_or_else(|| json!({}));
            svc.need_game()?
                .run(&code, lua_args, mod_name.as_deref(), None)
                .await?
        }
        "list_surfaces" => svc.snip("surfaces", args, None).await?,
        "list_players" => {
            let mut m = Map::new();
            if let Some(p) = args.remove("player") {
                m.insert("player".into(), p);
            }
            if let Some(inv) = args.remove("include_inventory") {
                m.insert("inventory".into(), inv);
            }
            svc.snip("players", m, None).await?
        }
        "find_entities" => svc.snip("find_entities", args, None).await?,
        "count_entities" => svc.snip("entity_counts", args, None).await?,
        "inspect_entity" => {
            let has_un = args.get("unit_number").is_some_and(|v| !v.is_null());
            let mut pos = args.remove("position").filter(|v| !v.is_null());
            if pos.is_none()
                && let (Some(x), Some(y)) = (args.get("x").and_then(Value::as_f64), args.get("y").and_then(Value::as_f64))
            {
                pos = Some(json!({ "x": x, "y": y }));
            }
            if !has_un && pos.is_none() {
                return Err(Error::Tool(
                    "give unit_number or position (x and y)".into(),
                ));
            }
            if let Some(p) = pos {
                args.insert("position".into(), p);
            }
            args.remove("x");
            args.remove("y");
            svc.snip("entity_detail", args, None).await?
        }
        "find_resources" => {
            args.entry("radius").or_insert_with(|| json!(64));
            args.entry("limit").or_insert_with(|| json!(50));
            svc.snip("resources", args, None).await?
        }
        "render_map" => {
            args.entry("radius").or_insert_with(|| json!(16));
            args.entry("trees").or_insert_with(|| json!(true));
            args.entry("show_floor").or_insert_with(|| json!(false));
            args.entry("max_cells").or_insert_with(|| json!(10000));
            svc.snip("map_ascii", args, None).await?
        }
        "production_stats" => {
            args.entry("precision").or_insert_with(|| json!("one_minute"));
            args.entry("sort").or_insert_with(|| json!("produced_per_min"));
            args.entry("limit").or_insert_with(|| json!(40));
            svc.snip("production_stats", args, None).await?
        }
        "power_networks" => {
            args.entry("precision").or_insert_with(|| json!("one_minute"));
            args.entry("limit").or_insert_with(|| json!(20));
            args.entry("entity_limit").or_insert_with(|| json!(50));
            svc.snip("power", args, None).await?
        }
        "research_status" => {
            args.entry("limit").or_insert_with(|| json!(100));
            svc.snip("research", args, None).await?
        }
        "trains" => {
            args.entry("limit").or_insert_with(|| json!(100));
            args.entry("stops_limit").or_insert_with(|| json!(100));
            svc.snip("trains", args, None).await?
        }
        "logistic_networks" => {
            args.entry("limit").or_insert_with(|| json!(50));
            args.entry("network_limit").or_insert_with(|| json!(25));
            svc.snip("logistics", args, None).await?
        }
        "search_prototypes" => {
            args.entry("kind").or_insert_with(|| json!("item"));
            args.entry("limit").or_insert_with(|| json!(100));
            svc.snip("prototypes", args, None).await?
        }
        "recipe_info" => {
            let has_r = str_opt(&args, "recipe").is_some_and(|s| !s.is_empty());
            let has_i = str_opt(&args, "item").is_some_and(|s| !s.is_empty());
            if !has_r && !has_i {
                return Err(Error::Tool("give recipe and/or item".into()));
            }
            args.entry("limit").or_insert_with(|| json!(30));
            svc.snip("recipe_info", args, None).await?
        }
        "factory_health_check" => {
            args.entry("sample_limit").or_insert_with(|| json!(8));
            svc.snip("factory_health", args, None).await?
        }
        "alerts" => {
            args.entry("limit").or_insert_with(|| json!(50));
            svc.snip("alerts", args, None).await?
        }
        "circuit_signals" => {
            args.entry("limit").or_insert_with(|| json!(40));
            svc.snip("circuit_signals", args, None).await?
        }
        _ => return Err(Error::Tool(format!("unknown map tool '{name}'"))),
    };
    Ok(ToolOutput::Json(val))
}
