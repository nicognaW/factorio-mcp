//! Zero-Mod, Fair-Play AI Engineer Companion (`ai_spawn`, `ai_status`, `ai_walk_to`,
//! `ai_mine`, `ai_craft`, `ai_place`, `ai_transfer`).
//!
//! Spawns a real Factorio `character` entity in the same world as the human player so the
//! human can spectate freely while the AI Engineer physically walks (`walking_state`),
//! hand-mines (`mining_state`), hand-crafts (`begin_crafting`), places buildings from its
//! own real backpack (`build_distance`), and loads/unloads machines (`reach_distance`).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::tools::{FactorioService, ToolCategory, ToolOutput, ToolSpec, bool_or, f64_or, str_opt};

const MAX_BATCH_PLACE: usize = 64;

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "ai_spawn",
            title: "Spawn / manage AI Engineer character",
            category: ToolCategory::Agent,
            description: "Spawn (or inspect/dismiss) a real Factorio `character` entity acting as the AI Engineer \
                          in the same world as the human player (zero mods, player can purely spectate!). \
                          Fair-play item conservation: starts with an empty backpack by default; set \
                          `handover_from_player=true` or `handover_items={...}` to transfer real items from \
                          the human player's inventory into the AI Engineer's backpack (zero free items). \
                          Set `dismiss=true` to return all AI items to the player and despawn the character.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string", "default": "ai", "description": "Unique agent handle (default 'ai')." },
                    "name": { "type": "string", "default": "AI 工程师", "description": "Overhead nametag shown in-game." },
                    "surface": { "description": "Optional surface name (default: player's surface or nauvis)." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "color": { "type": "object", "description": "Optional suit RGBA color (default cyan)." },
                    "handover_from_player": { "type": "boolean", "default": false, "description": "Transfer ALL items from human player's backpack to AI Engineer (fair spectator start)." },
                    "handover_items": { "type": "object", "description": "Transfer specific items {item_name: count} from player to AI Engineer." },
                    "dismiss": { "type": "boolean", "default": false, "description": "Return AI backpack items to player and despawn the AI Engineer." }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"name": "AI 工程师", "handover_from_player": false}"#,
        },
        ToolSpec {
            name: "ai_status",
            title: "AI Engineer status & backpack",
            category: ToolCategory::Agent,
            description: "Read the AI Engineer's live position, health, walking/mining/crafting state, reach, and real backpack inventory.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "ai_walk_to",
            title: "Walk AI Engineer to coordinates",
            category: ToolCategory::Agent,
            description: "Physically walk the AI Engineer to (x, y) using Factorio's real `walking_state` physics \
                          (zero teleporting; respects walking speed, terrain, and collisions with automatic obstacle steering).",
            input_schema: json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "stop_distance": { "type": "number", "default": 1.5, "description": "Arrival threshold in tiles." },
                    "timeout_secs": { "type": "number", "default": 20.0, "description": "Max walk time in seconds (1..60)." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"x": 10, "y": 0, "stop_distance": 1.5}"#,
        },
        ToolSpec {
            name: "ai_mine",
            title: "AI Engineer hand-mine ore / tree / entity",
            category: ToolCategory::Agent,
            description: "Have the AI Engineer physically mine an ore tile, tree, rock, or own building into its backpack \
                          using real `mining_state` (real pickaxe animation & harvest time). If `auto_walk=true` (default), \
                          automatically walks into reach first.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "unit_number": { "type": "integer", "description": "Optional specific entity unit_number to mine/pick up." },
                    "name": { "type": "string", "description": "Optional preferred prototype name at (x, y)." },
                    "count": { "type": "integer", "default": 5, "description": "Target number of harvested items to collect (1..50)." },
                    "auto_walk": { "type": "boolean", "default": true, "description": "Walk into reach automatically if currently too far." },
                    "timeout_secs": { "type": "number", "default": 25.0 },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"x": 5, "y": 5, "count": 5, "auto_walk": true}"#,
        },
        ToolSpec {
            name: "ai_craft",
            title: "AI Engineer hand-craft recipe",
            category: ToolCategory::Agent,
            description: "Hand-craft items in the AI Engineer's real crafting queue using real ingredients from its backpack \
                          (unlocked recipes only). Set `wait=true` (default) to wait until crafting finishes.",
            input_schema: json!({
                "type": "object",
                "required": ["recipe"],
                "properties": {
                    "recipe": { "type": "string", "description": "Unlocked hand-craftable recipe name." },
                    "count": { "type": "integer", "default": 1, "description": "Number of crafts (1..100)." },
                    "wait": { "type": "boolean", "default": true, "description": "Wait for the crafting queue to complete (up to timeout_secs)." },
                    "timeout_secs": { "type": "number", "default": 25.0 },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"recipe": "iron-gear-wheel", "count": 2, "wait": true}"#,
        },
        ToolSpec {
            name: "ai_place",
            title: "AI Engineer place buildings from backpack",
            category: ToolCategory::Agent,
            description: "Place 1–64 buildings directly from the AI Engineer's real backpack within its real build_distance. \
                          If `auto_walk=true` (default), the AI Engineer physically walks into reach before placing far buildings. \
                          IMPORTANT — Inserter direction points toward the PICKUP side (opposite of item flow: pick West -> drop East = 'west'/12).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "entities": {
                        "type": "array",
                        "maxItems": 64,
                        "items": {
                            "type": "object",
                            "required": ["name", "x", "y"],
                            "properties": {
                                "name": { "type": "string" },
                                "x": { "type": "number" },
                                "y": { "type": "number" },
                                "direction": {},
                                "recipe": { "type": "string" },
                                "quality": { "type": "string" },
                                "bar": { "type": "integer" },
                                "filters": { "type": "array", "items": { "type": "string" } }
                            }
                        }
                    },
                    "name": { "type": "string", "description": "Single-entity shorthand." },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "direction": {},
                    "recipe": { "type": "string" },
                    "auto_walk": { "type": "boolean", "default": true },
                    "stop_on_error": { "type": "boolean", "default": false },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"entities": [{"name": "stone-furnace", "x": 4, "y": 0}], "auto_walk": true}"#,
        },
        ToolSpec {
            name: "ai_transfer",
            title: "AI Engineer load/unload entity items",
            category: ToolCategory::Agent,
            description: "Transfer real items between the AI Engineer's backpack and a friendly machine/furnace/chest \
                          (put coal/ore/ingredients in, or take plates/outputs out) within real reach_distance. \
                          Automatically walks into reach when `auto_walk=true` (default).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "unit_number": { "type": "integer", "description": "Target machine/chest unit_number." },
                    "x": { "type": "number", "description": "Or target entity world X coordinate." },
                    "y": { "type": "number", "description": "Or target entity world Y coordinate." },
                    "put": { "type": "object", "description": "Items to insert from AI backpack into entity, e.g. {\"coal\": 10, \"iron-ore\": 20}." },
                    "take": { "type": "object", "description": "Specific items to take from entity output/chest into AI backpack." },
                    "take_all": { "type": "boolean", "default": false, "description": "Take all output/chest items from entity." },
                    "auto_walk": { "type": "boolean", "default": true },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"unit_number": 100, "put": {"coal": 5}, "take_all": true}"#,
        },
        ToolSpec {
            name: "ai_research",
            title: "Start / queue fair-play tech research",
            category: ToolCategory::Agent,
            description: "Start, queue, or clear Factorio technology research (equivalent to pressing T -> Start Research). \
                          Strictly fair play: validates all prerequisite technologies are already researched; never unlocks \
                          tech or adds free progress (real labs and science packs still perform all research).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "technology": { "type": "string", "description": "Technology internal name (e.g. 'automation', 'logistics')." },
                    "op": { "type": "string", "enum": ["start", "queue", "clear"], "default": "start" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"technology": "automation", "op": "start"}"#,
        },
        ToolSpec {
            name: "ai_place_ghosts",
            title: "Place blueprint ghosts (zero instant build)",
            category: ToolCategory::Agent,
            description: "Stamp a blueprint as entity GHOSTS ONLY on a charted area (equivalent to pressing Ctrl+V). \
                          Strictly fair play: never spawns real entities or revives ghosts for free; construction robots \
                          (with real logistic storage) or the AI Engineer must build them with real items.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "blueprint_string": { "type": "string" },
                    "library_path": { "type": "string", "description": "Or path in local blueprint library." },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "direction": { "description": "Optional facing: 'north'/'east'/'south'/'west' or 0..15." },
                    "surface": { "description": "Optional surface name." }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"blueprint_string": "", "x": 10, "y": 10}"#,
        },
    ]
}

async fn walk_loop(
    svc: &FactorioService,
    agent_id: &str,
    tx: f64,
    ty: f64,
    stop_dist: f64,
    timeout_secs: f64,
) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_secs_f64(timeout_secs.clamp(1.0, 60.0));
    let steer_pattern: [i64; 7] = [0, 2, -2, 4, -4, 6, -6];
    let mut steer_idx: usize = 0;
    let mut steer_hold: usize = 0;
    let mut stuck_ticks: usize = 0;
    let mut prev_pos: Option<(f64, f64)> = None;
    let mut first = true;
    let mut last_res = json!({ "arrived": false });

    loop {
        let mut call_args = Map::new();
        call_args.insert("action".into(), json!("walk_step"));
        call_args.insert("agent_id".into(), json!(agent_id));
        call_args.insert("x".into(), json!(tx));
        call_args.insert("y".into(), json!(ty));
        call_args.insert("stop_distance".into(), json!(stop_dist));
        call_args.insert("steer_offset".into(), json!(steer_pattern[steer_idx]));
        if first {
            call_args.insert("show_marker".into(), json!(true));
            first = false;
        }
        let res = svc.snip("ai_agent", call_args, None).await?;
        let arrived = res.get("arrived").and_then(Value::as_bool).unwrap_or(false);
        last_res = res.clone();
        if arrived {
            return Ok(res);
        }

        if let (Some(px), Some(py)) = (
            res.pointer("/position/x").and_then(Value::as_f64),
            res.pointer("/position/y").and_then(Value::as_f64),
        ) {
            if let Some((ox, oy)) = prev_pos {
                let moved = ((px - ox).powi(2) + (py - oy).powi(2)).sqrt();
                if moved < 0.14 {
                    stuck_ticks += 1;
                    if stuck_ticks >= 2 {
                        steer_idx = (steer_idx + 1) % steer_pattern.len();
                        steer_hold = 3;
                        stuck_ticks = 0;
                    }
                } else {
                    stuck_ticks = 0;
                    if steer_hold > 0 {
                        steer_hold -= 1;
                        if steer_hold == 0 {
                            steer_idx = 0;
                        }
                    }
                }
            }
            prev_pos = Some((px, py));
        }

        if Instant::now() >= deadline {
            let mut stop_args = Map::new();
            stop_args.insert("action".into(), json!("walk_stop"));
            stop_args.insert("agent_id".into(), json!(agent_id));
            let _ = svc.snip("ai_agent", stop_args, None).await;
            if let Some(obj) = last_res.as_object_mut() {
                obj.insert("timed_out".into(), json!(true));
            }
            return Ok(last_res);
        }
        tokio::time::sleep(Duration::from_millis(160)).await;
    }
}

fn sum_inventory_counts(inv: &Value) -> i64 {
    inv.as_object()
        .map(|m| m.values().filter_map(Value::as_i64).sum())
        .unwrap_or(0)
}

pub async fn dispatch(
    svc: &FactorioService,
    name: &str,
    mut args: Map<String, Value>,
) -> Result<ToolOutput> {
    let agent_id = str_opt(&args, "agent_id").unwrap_or("ai").to_owned();
    let val = match name {
        "ai_spawn" => {
            let dismiss = bool_or(&args, "dismiss", false);
            args.insert(
                "action".into(),
                json!(if dismiss { "dismiss" } else { "spawn" }),
            );
            args.insert("agent_id".into(), json!(agent_id));
            svc.snip("ai_agent", args, None).await?
        }
        "ai_status" => {
            args.insert("action".into(), json!("status"));
            args.insert("agent_id".into(), json!(agent_id));
            svc.snip("ai_agent", args, None).await?
        }
        "ai_walk_to" => {
            let tx = args
                .get("x")
                .and_then(Value::as_f64)
                .ok_or_else(|| Error::Tool("ai_walk_to requires numeric x".into()))?;
            let ty = args
                .get("y")
                .and_then(Value::as_f64)
                .ok_or_else(|| Error::Tool("ai_walk_to requires numeric y".into()))?;
            let stop_dist = f64_or(&args, "stop_distance", 1.5).max(0.4);
            let timeout = f64_or(&args, "timeout_secs", 20.0);
            walk_loop(svc, &agent_id, tx, ty, stop_dist, timeout).await?
        }
        "ai_mine" => {
            let target_count = args
                .get("count")
                .and_then(Value::as_i64)
                .unwrap_or(5)
                .clamp(1, 50);
            let auto_walk = bool_or(&args, "auto_walk", true);
            let timeout = f64_or(&args, "timeout_secs", 25.0).clamp(2.0, 60.0);

            let mut start_args = args.clone();
            start_args.insert("action".into(), json!("mine_start"));
            start_args.insert("agent_id".into(), json!(agent_id.clone()));
            let mut start = svc.snip("ai_agent", start_args.clone(), None).await?;

            // If out of reach and auto_walk is enabled, physically walk into reach first!
            if start.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                if let (Some(tx), Some(ty)) = (
                    start.pointer("/target_position/x").and_then(Value::as_f64),
                    start.pointer("/target_position/y").and_then(Value::as_f64),
                ) {
                    let _ = walk_loop(svc, &agent_id, tx, ty, 3.0, timeout * 0.6).await?;
                    start = svc.snip("ai_agent", start_args, None).await?;
                }
            }
            if start.get("ok").and_then(Value::as_bool) != Some(true) {
                return Ok(ToolOutput::Json(start));
            }

            let target_name = start
                .get("target_name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let tx = start.pointer("/target_position/x").and_then(Value::as_f64);
            let ty = start.pointer("/target_position/y").and_then(Value::as_f64);
            let before_inv = start.get("inventory").cloned().unwrap_or(json!({}));
            let before_total = sum_inventory_counts(&before_inv);
            let deadline = Instant::now() + Duration::from_secs_f64(timeout);
            let mut last_inv = before_inv.clone();

            loop {
                tokio::time::sleep(Duration::from_millis(260)).await;
                let mut poll_args = Map::new();
                poll_args.insert("action".into(), json!("mine_poll"));
                poll_args.insert("agent_id".into(), json!(agent_id.clone()));
                if let Some(x) = tx {
                    poll_args.insert("x".into(), json!(x));
                }
                if let Some(y) = ty {
                    poll_args.insert("y".into(), json!(y));
                }
                if let Some(ref tn) = target_name {
                    poll_args.insert("target_name".into(), json!(tn));
                }
                let poll = svc.snip("ai_agent", poll_args, None).await?;
                last_inv = poll.get("inventory").cloned().unwrap_or(last_inv);
                let gained = sum_inventory_counts(&last_inv) - before_total;
                let still_mining = poll.get("mining").and_then(Value::as_bool).unwrap_or(false);
                if gained >= target_count || !still_mining || Instant::now() >= deadline {
                    break;
                }
            }

            let mut stop_args = Map::new();
            stop_args.insert("action".into(), json!("mine_stop"));
            stop_args.insert("agent_id".into(), json!(agent_id));
            let stopped = svc.snip("ai_agent", stop_args, None).await?;
            let final_inv = stopped.get("inventory").cloned().unwrap_or(last_inv);
            let mut delta: BTreeMap<String, i64> = BTreeMap::new();
            if let Some(fm) = final_inv.as_object() {
                let bm = before_inv.as_object();
                for (k, v) in fm {
                    let after = v.as_i64().unwrap_or(0);
                    let before = bm.and_then(|m| m.get(k)).and_then(Value::as_i64).unwrap_or(0);
                    if after > before {
                        delta.insert(k.clone(), after - before);
                    }
                }
            }
            json!({
                "ok": true,
                "target": target_name,
                "gained": delta,
                "total_gained": sum_inventory_counts(&final_inv) - before_total,
                "position": stopped.get("position"),
                "inventory": final_inv,
            })
        }
        "ai_craft" => {
            let wait = bool_or(&args, "wait", true);
            let timeout = f64_or(&args, "timeout_secs", 25.0).clamp(1.0, 60.0);
            args.insert("action".into(), json!("craft"));
            args.insert("agent_id".into(), json!(agent_id.clone()));
            let mut res = svc.snip("ai_agent", args, None).await?;
            if res.get("ok").and_then(Value::as_bool) == Some(true) && wait {
                let deadline = Instant::now() + Duration::from_secs_f64(timeout);
                loop {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let mut st_args = Map::new();
                    st_args.insert("action".into(), json!("status"));
                    st_args.insert("agent_id".into(), json!(agent_id.clone()));
                    let st = svc.snip("ai_agent", st_args, None).await?;
                    let qsz = st
                        .get("crafting_queue_size")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    if qsz == 0 || Instant::now() >= deadline {
                        if let Some(obj) = res.as_object_mut() {
                            obj.insert("completed".into(), json!(qsz == 0));
                            obj.insert("crafting_queue_size".into(), json!(qsz));
                            if let Some(inv) = st.get("inventory") {
                                obj.insert("inventory".into(), inv.clone());
                            }
                        }
                        break;
                    }
                }
            }
            res
        }
        "ai_place" => {
            let entities: Vec<Value> = if let Some(arr) = args.get("entities").and_then(Value::as_array) {
                if arr.is_empty() {
                    return Err(Error::Tool("entities array cannot be empty".into()));
                }
                if arr.len() > MAX_BATCH_PLACE {
                    return Err(Error::Tool(format!("maximum {MAX_BATCH_PLACE} entities per ai_place call")));
                }
                arr.clone()
            } else if args.get("name").is_some() && args.get("x").is_some() && args.get("y").is_some() {
                let mut single = Map::new();
                for k in ["name", "x", "y", "direction", "recipe", "quality", "bar", "filters"] {
                    if let Some(v) = args.get(k) {
                        single.insert(k.into(), v.clone());
                    }
                }
                vec![Value::Object(single)]
            } else {
                return Err(Error::Tool("provide `entities: [...]` or top-level `{name, x, y}`".into()));
            };

            let auto_walk = bool_or(&args, "auto_walk", true);
            let stop_on_error = bool_or(&args, "stop_on_error", false);
            let step_delay_ms = if svc.stream_pacing_ms == 0 {
                0
            } else {
                (svc.stream_pacing_ms / 3).clamp(120, 260)
            };

            let mut placed = Vec::new();
            let mut failed = Vec::new();
            let mut consumed: BTreeMap<String, u64> = BTreeMap::new();

            for (idx, ent) in entities.iter().enumerate() {
                let mut call_args = Map::new();
                call_args.insert("action".into(), json!("place"));
                call_args.insert("agent_id".into(), json!(agent_id.clone()));
                call_args.insert("entity".into(), ent.clone());
                let mut res = svc.snip("ai_agent", call_args.clone(), None).await?;

                if res.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                    if let (Some(tx), Some(ty)) = (
                        ent.get("x").and_then(Value::as_f64),
                        ent.get("y").and_then(Value::as_f64),
                    ) {
                        let _ = walk_loop(svc, &agent_id, tx, ty, 5.5, 18.0).await?;
                        res = svc.snip("ai_agent", call_args, None).await?;
                    }
                }

                if res.get("ok").and_then(Value::as_bool) == Some(true) {
                    if let Some(item) = res.pointer("/consumed/item").and_then(Value::as_str) {
                        let cnt = res.pointer("/consumed/count").and_then(Value::as_u64).unwrap_or(1);
                        *consumed.entry(item.to_owned()).or_insert(0) += cnt;
                    }
                    placed.push(res);
                    if step_delay_ms > 0 && idx + 1 < entities.len() {
                        tokio::time::sleep(Duration::from_millis(step_delay_ms)).await;
                    }
                } else {
                    if let Some(obj) = res.as_object_mut() {
                        obj.insert("index".into(), json!(idx));
                    }
                    failed.push(res);
                    if stop_on_error {
                        break;
                    }
                }
            }
            json!({
                "agent_id": agent_id,
                "requested": entities.len(),
                "placed_count": placed.len(),
                "failed_count": failed.len(),
                "consumed": consumed,
                "placed": placed,
                "failed": failed,
            })
        }
        "ai_transfer" => {
            let auto_walk = bool_or(&args, "auto_walk", true);
            args.insert("action".into(), json!("transfer"));
            args.insert("agent_id".into(), json!(agent_id.clone()));
            let mut res = svc.snip("ai_agent", args.clone(), None).await?;
            if res.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                if let (Some(tx), Some(ty)) = (
                    res.pointer("/target_position/x").and_then(Value::as_f64),
                    res.pointer("/target_position/y").and_then(Value::as_f64),
                ) {
                    let _ = walk_loop(svc, &agent_id, tx, ty, 3.5, 18.0).await?;
                    res = svc.snip("ai_agent", args, None).await?;
                }
            }
            res
        }
        "ai_research" => {
            args.insert("action".into(), json!("research"));
            args.entry("op").or_insert_with(|| json!("start"));
            svc.snip("ai_agent", args, None).await?
        }
        "ai_place_ghosts" => {
            let bp_str = svc.resolve_bp(
                str_opt(&args, "blueprint_string"),
                str_opt(&args, "library_path"),
            )?;
            args.remove("library_path");
            args.insert("action".into(), json!("place_ghosts"));
            args.insert("blueprint_string".into(), json!(bp_str));
            svc.snip("ai_agent", args, None).await?
        }
        _ => return Err(Error::Tool(format!("unknown agent tool '{name}'"))),
    };
    Ok(ToolOutput::Json(val))
}
