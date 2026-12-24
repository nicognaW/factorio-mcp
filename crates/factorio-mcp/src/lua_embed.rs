//! Embedded Lua snippets with `--#include` resolution and comment stripping.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::error::{Error, Result};

fn raw_snippet(name: &str) -> Option<&'static str> {
    Some(match name {
        "_prelude" => include_str!("../../../lua/_prelude.lua"),
        "_bp_records" => include_str!("../../../lua/_bp_records.lua"),
        "_helmod" => include_str!("../../../lua/_helmod.lua"),
        "server_info" => include_str!("../../../lua/server_info.lua"),
        "surfaces" => include_str!("../../../lua/surfaces.lua"),
        "players" => include_str!("../../../lua/players.lua"),
        "find_entities" => include_str!("../../../lua/find_entities.lua"),
        "verify_entities" => include_str!("../../../lua/verify_entities.lua"),
        "entity_counts" => include_str!("../../../lua/entity_counts.lua"),
        "entity_detail" => include_str!("../../../lua/entity_detail.lua"),
        "resources" => include_str!("../../../lua/resources.lua"),
        "map_ascii" => include_str!("../../../lua/map_ascii.lua"),
        "production_stats" => include_str!("../../../lua/production_stats.lua"),
        "power" => include_str!("../../../lua/power.lua"),
        "research" => include_str!("../../../lua/research.lua"),
        "trains" => include_str!("../../../lua/trains.lua"),
        "logistics" => include_str!("../../../lua/logistics.lua"),
        "prototypes" => include_str!("../../../lua/prototypes.lua"),
        "recipe_info" => include_str!("../../../lua/recipe_info.lua"),
        "entity_sizes" => include_str!("../../../lua/entity_sizes.lua"),
        "bp_capture" => include_str!("../../../lua/bp_capture.lua"),
        "bp_inspect_ingame" => include_str!("../../../lua/bp_inspect_ingame.lua"),
        "bp_library_list" => include_str!("../../../lua/bp_library_list.lua"),
        "bp_library_export" => include_str!("../../../lua/bp_library_export.lua"),
        "bp_player" => include_str!("../../../lua/bp_player.lua"),
        "helmod_models" => include_str!("../../../lua/helmod_models.lua"),
        "helmod_model" => include_str!("../../../lua/helmod_model.lua"),
        "helmod_edit" => include_str!("../../../lua/helmod_edit.lua"),
        "list_mods" => include_str!("../../../lua/list_mods.lua"),
        "read_mod_storage" => include_str!("../../../lua/read_mod_storage.lua"),
        "take_screenshot" => include_str!("../../../lua/take_screenshot.lua"),
        "factory_health" => include_str!("../../../lua/factory_health.lua"),
        "factory_snapshot" => include_str!("../../../lua/factory_snapshot.lua"),
        "find_build_site" => include_str!("../../../lua/find_build_site.lua"),
        "craft_plan" => include_str!("../../../lua/craft_plan.lua"),
        "map_tags" => include_str!("../../../lua/map_tags.lua"),
        "alerts" => include_str!("../../../lua/alerts.lua"),
        "circuit_signals" => include_str!("../../../lua/circuit_signals.lua"),
        "place_from_inventory" => include_str!("../../../lua/place_from_inventory.lua"),
        "ai_agent" => include_str!("../../../lua/ai_agent.lua"),
        "ai_status" => include_str!("../../../lua/ai_status.lua"),
        "ai_personal_logistics" => include_str!("../../../lua/ai_personal_logistics.lua"),
        "ai_hud_ping" => include_str!("../../../lua/ai_hud_ping.lua"),
        "ai_robot_orders" => include_str!("../../../lua/ai_robot_orders.lua"),
        "ai_sweeps" => include_str!("../../../lua/ai_sweeps.lua"),
        "ai_combat" => include_str!("../../../lua/ai_combat.lua"),
        "plan_routes" => include_str!("../../../lua/plan_routes.lua"),
        "plan_outpost" => include_str!("../../../lua/plan_outpost.lua"),
        "diagnose_product" => include_str!("../../../lua/diagnose_product.lua"),
        "diagnose_stalled" => include_str!("../../../lua/diagnose_stalled.lua"),
        "audit_belts" => include_str!("../../../lua/audit_belts.lua"),
        "scan_belt_lines" => include_str!("../../../lua/scan_belt_lines.lua"),
        "audit_pipes" => include_str!("../../../lua/audit_pipes.lua"),
        "audit_pollution" => include_str!("../../../lua/audit_pollution.lua"),
        "inspect_rails" => include_str!("../../../lua/inspect_rails.lua"),
        "trace_item_flow" => include_str!("../../../lua/trace_item_flow.lua"),
        "obstacles" => include_str!("../../../lua/obstacles.lua"),
        "spatial_memo" => include_str!("../../../lua/spatial_memo.lua"),
        _ => return None,
    })
}

pub fn strip_lua(src: &str) -> String {
    let mut out = Vec::new();
    for line in src.lines() {
        let s = line.trim();
        if s.is_empty() || (s.starts_with("--") && !s.starts_with("--[[")) {
            continue;
        }
        out.push(s);
    }
    out.join("\n")
}

fn resolve(name: &str, depth: usize) -> Result<String> {
    if depth > 8 {
        return Err(Error::Factorio(format!(
            "circular Lua --#include while loading {name}"
        )));
    }
    let text = raw_snippet(name)
        .ok_or_else(|| Error::Factorio(format!("unknown embedded Lua snippet '{name}'")))?;
    let mut lines = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("--#include ") {
            let inc = rest.trim();
            lines.push(resolve(inc, depth + 1)?);
        } else {
            lines.push(line.to_owned());
        }
    }
    Ok(strip_lua(&lines.join("\n")))
}

/// Load a resolved, comment-stripped Lua snippet (cached for process lifetime).
pub fn load_snippet(name: &str) -> Result<&'static str> {
    static CACHE: OnceLock<std::sync::Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if let Some(&cached) = cache.lock().expect("snippet cache poisoned").get(name) {
        return Ok(cached);
    }
    let resolved = resolve(name, 0)?;
    let leaked: &'static str = Box::leak(resolved.into_boxed_str());
    cache
        .lock()
        .expect("snippet cache poisoned")
        .insert(name.to_owned(), leaked);
    Ok(leaked)
}

/// Deterministic 8-hex-char FNV-1a hash of a resolved snippet (for Factorio `storage.__fmcp` cache).
pub fn snippet_hash(name: &str) -> Result<&'static str> {
    static HASH_CACHE: OnceLock<std::sync::Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let cache = HASH_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if let Some(&cached) = cache.lock().expect("hash cache poisoned").get(name) {
        return Ok(cached);
    }
    let body = load_snippet(name)?;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in body.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let hex: &'static str = Box::leak(format!("{:08x}", (h ^ (h >> 32)) as u32).into_boxed_str());
    cache
        .lock()
        .expect("hash cache poisoned")
        .insert(name.to_owned(), hex);
    Ok(hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_snippets_resolve() {
        for name in [
            "_prelude",
            "_bp_records",
            "_helmod",
            "server_info",
            "surfaces",
            "players",
            "find_entities",
            "verify_entities",
            "entity_counts",
            "entity_detail",
            "resources",
            "map_ascii",
            "production_stats",
            "power",
            "research",
            "trains",
            "logistics",
            "prototypes",
            "recipe_info",
            "entity_sizes",
            "bp_capture",
            "bp_inspect_ingame",
            "bp_library_list",
            "bp_library_export",
            "bp_player",
            "helmod_models",
            "helmod_model",
            "helmod_edit",
            "list_mods",
            "read_mod_storage",
            "take_screenshot",
            "factory_health",
            "factory_snapshot",
            "find_build_site",
            "craft_plan",
            "map_tags",
            "alerts",
            "circuit_signals",
            "place_from_inventory",
            "ai_agent",
            "ai_status",
            "ai_hud_ping",
            "ai_robot_orders",
            "ai_sweeps",
            "ai_combat",
            "plan_routes",
            "plan_outpost",
            "diagnose_product",
            "diagnose_stalled",
            "audit_belts",
            "scan_belt_lines",
            "audit_pipes",
            "audit_pollution",
            "inspect_rails",
            "trace_item_flow",
            "obstacles",
            "spatial_memo",
        ] {
            let s = load_snippet(name).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!s.is_empty(), "{name} should not be empty");
            assert!(!s.contains("--#include"), "{name} had unresolved include");
        }
    }
}
