//! Fair-play building placement directly from the player's real inventory (`place_from_inventory`).
//!
//! Strictly fair play:
//! - Consumes real items from the player's actual inventory/cursor (`items_to_place_this`).
//! - Enforces real player reach (`player.build_distance`), fog-of-war, manual collision rules,
//!   and unlocked-recipe-only checks.
//! - Places batches one-by-one with optional human-like cadence so livestream viewers see
//!   each building visibly drop from the backpack into the world.

use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::tools::{FactorioService, ToolCategory, ToolOutput, ToolSpec};

const MAX_BATCH_ENTITIES: usize = 64;

pub fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "place_from_inventory",
        title: "Place buildings from player inventory (fair play)",
        category: ToolCategory::Build,
        description: "Place one or more buildings (up to 64) directly from the player's real inventory in a single call. \
                      Strictly fair play: checks and deducts real items from the player's inventory/cursor, enforces real \
                      player build_distance reach, charted chunks, manual collision rules, and unlocked recipes only. \
                      No free items, no teleporting. Check list_players first to see the player's position and inventory. \
                      Pass either `entities: [{name, x, y, direction?, recipe?, quality?, bar?, filters?}, ...]` \
                      or top-level `{name, x, y, ...}` for a single building. \
                      IMPORTANT — Inserter direction points toward the PICKUP side (opposite of drop/item flow): \
                      e.g. to pick from West and drop East, set direction='west' (12).",
        input_schema: json!({
            "type": "object",
            "properties": {
                "player": { "description": "Optional player name or index (default: first connected player)." },
                "entities": {
                    "type": "array",
                    "maxItems": 64,
                    "description": "Ordered list of buildings to take from inventory and place one by one.",
                    "items": {
                        "type": "object",
                        "required": ["name", "x", "y"],
                        "properties": {
                            "name": { "type": "string", "description": "Entity prototype name (e.g. 'assembling-machine-2', 'transport-belt', 'fast-inserter')." },
                            "x": { "type": "number", "description": "World X coordinate (must be within player.build_distance)." },
                            "y": { "type": "number", "description": "World Y coordinate (must be within player.build_distance)." },
                            "direction": { "description": "Optional facing: 'north'/'east'/'south'/'west' or 0..15." },
                            "type": { "type": "string", "enum": ["input", "output"], "description": "Optional underground-belt / loader flow type ('input' or 'output'). Inherited from same-tile blueprint ghost if omitted." },
                            "belt_to_ground_type": { "type": "string", "enum": ["input", "output"], "description": "Alias for `type`." },
                            "recipe": { "type": "string", "description": "Optional unlocked recipe name to set on the machine." },
                            "quality": { "type": "string", "description": "Optional Space Age quality name (default 'normal')." },
                            "bar": { "type": "integer", "description": "Optional chest inventory slot limit." },
                            "filters": { "type": "array", "items": { "type": "string" }, "description": "Optional inserter filter item names." }
                        }
                    }
                },
                "name": { "type": "string", "description": "Shorthand for placing a single entity when `entities` is omitted." },
                "x": { "type": "number" },
                "y": { "type": "number" },
                "direction": {},
                "type": { "type": "string", "enum": ["input", "output"] },
                "belt_to_ground_type": { "type": "string", "enum": ["input", "output"] },
                "recipe": { "type": "string" },
                "quality": { "type": "string" },
                "dry_run": { "type": "boolean", "description": "If true, validate inventory/reach/collisions without consuming or placing." },
                "stop_on_error": { "type": "boolean", "description": "If true, stop on the first failed placement (default false)." },
                "step_delay_ms": { "type": "integer", "description": "Optional visual delay in ms between buildings (0..1000)." }
            }
        }),
        write: true,
        read_only_hint: false,
        destructive_hint: false,
        example_args: r#"{"dry_run":true,"entities":[{"name":"transport-belt","x":2,"y":0,"direction":"east"}]}"#,
    }]
}

pub async fn dispatch(svc: &FactorioService, name: &str, args: Map<String, Value>) -> Result<ToolOutput> {
    if name != "place_from_inventory" {
        return Err(Error::Tool(format!("unknown build tool '{name}'")));
    }

    let entities: Vec<Value> = if let Some(arr) = args.get("entities").and_then(Value::as_array) {
        if arr.is_empty() {
            return Err(Error::Tool("entities array cannot be empty".into()));
        }
        if arr.len() > MAX_BATCH_ENTITIES {
            return Err(Error::Tool(format!(
                "too many entities ({}); maximum is {MAX_BATCH_ENTITIES} per call",
                arr.len()
            )));
        }
        arr.clone()
    } else if args.get("name").is_some() && args.get("x").is_some() && args.get("y").is_some() {
        let mut single = Map::new();
        for key in [
            "name",
            "x",
            "y",
            "direction",
            "type",
            "belt_to_ground_type",
            "underground_type",
            "loader_type",
            "recipe",
            "quality",
            "bar",
            "filters",
        ] {
            if let Some(v) = args.get(key) {
                single.insert(key.into(), v.clone());
            }
        }
        vec![Value::Object(single)]
    } else {
        return Err(Error::Tool(
            "provide either `entities: [{name, x, y, ...}]` or top-level `{name, x, y}`".into(),
        ));
    };

    let player = args.get("player").cloned();
    let dry_run = args.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
    let stop_on_error = args
        .get("stop_on_error")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let step_delay_ms = args
        .get("step_delay_ms")
        .and_then(Value::as_u64)
        .map(|v| v.min(1000))
        .unwrap_or_else(|| {
            if dry_run || svc.stream_pacing_ms == 0 {
                0
            } else {
                (svc.stream_pacing_ms / 3).clamp(120, 260)
            }
        });

    let mut placed = Vec::new();
    let mut failed = Vec::new();
    let mut consumed_totals: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();

    for (idx, ent) in entities.iter().enumerate() {
        let mut call_args = Map::new();
        if let Some(ref p) = player {
            call_args.insert("player".into(), p.clone());
        }
        call_args.insert("entity".into(), ent.clone());
        if dry_run {
            call_args.insert("dry_run".into(), json!(true));
        }

        let res = svc.snip("place_from_inventory", call_args, None).await?;
        if res.get("ok").and_then(Value::as_bool) == Some(true) {
            if let Some(item) = res.pointer("/consumed/item").and_then(Value::as_str) {
                let cnt = res
                    .pointer("/consumed/count")
                    .and_then(Value::as_u64)
                    .unwrap_or(1);
                *consumed_totals.entry(item.to_owned()).or_insert(0) += cnt;
            }
            placed.push(res);
            if step_delay_ms > 0 && idx + 1 < entities.len() {
                tokio::time::sleep(Duration::from_millis(step_delay_ms)).await;
            }
        } else {
            let mut fail_entry = res;
            if let Some(obj) = fail_entry.as_object_mut() {
                obj.insert("index".into(), json!(idx));
            }
            failed.push(fail_entry);
            if stop_on_error {
                break;
            }
        }
    }

    Ok(ToolOutput::Json(json!({
        "dry_run": dry_run,
        "requested": entities.len(),
        "placed_count": placed.len(),
        "failed_count": failed.len(),
        "consumed": consumed_totals,
        "placed": placed,
        "failed": failed,
    })))
}
