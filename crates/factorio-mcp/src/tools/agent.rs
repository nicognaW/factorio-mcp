//! Zero-Mod, Fair-Play AI Engineer Companion (`ai_spawn`, `ai_status`, `ai_walk_to`,
//! `ai_mine`, `ai_craft`, `ai_place`, `ai_transfer`).
//!
//! Spawns a real Factorio `character` entity in the same world as the human player so the
//! human can spectate freely while the AI Engineer physically walks (`walking_state`),
//! hand-mines (`mining_state`), hand-crafts (`begin_crafting`), places buildings from its
//! own real backpack (`build_distance`), and loads/unloads machines (`reach_distance`).

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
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
                    "allow_unsafe": { "type": "boolean", "default": false, "description": "Allow spawning within 24 tiles of charted enemies (default false; omits unsafe Remote View camera positions automatically)." },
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
            name: "ai_hud",
            title: "Update AI Engineer HUD & Mission Board",
            category: ToolCategory::Agent,
            description: "Update the compact overhead HUD badge shown above the AI Engineer character in-game \
                          AND optionally publish the controller's high-level abstract mission / task checklist \
                          to the livestream Command Deck Mission Board (`mission`/`objective`, `mission_status`, \
                          `progress`, `detail`, `tasks`). 100% cosmetic livestream telemetry; zero gameplay side effects.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "Short overhead caption (e.g. '扩建铜板熔炼线', '规划红瓶产线')." },
                    "state": { "type": "string", "enum": ["thinking", "script", "working", "idle"], "default": "thinking", "description": "Status icon mode." },
                    "icon": { "type": "string", "description": "Optional Factorio sprite path (e.g. 'item/lab', 'item/stone-furnace', 'item/coal')." },
                    "ttl_secs": { "type": "number", "default": 90.0, "description": "How long the custom caption stays visible before clearing (5..300s)." },
                    "clear": { "type": "boolean", "default": false, "description": "Clear the custom caption." },
                    "mission": { "type": "string", "description": "Optional high-level controller objective shown on the livestream Mission Board (defaults to `text` when set)." },
                    "objective": { "type": "string", "description": "Alias for `mission`." },
                    "category": { "type": "string", "description": "Optional high-level mission category badge (e.g. '产线扩建', '电力扩容', '科技冲刺', '防线巡检')." },
                    "mission_status": { "type": "string", "enum": ["in_progress", "done", "blocked", "pending"], "description": "Status for the current high-level mission." },
                    "progress": { "type": "number", "description": "Optional mission progress percentage (0..100)." },
                    "detail": { "type": "string", "description": "Optional high-level phase summary shown under the active mission." },
                    "tasks": {
                        "type": "array",
                        "description": "Optional structured high-level task list for the livestream Mission Board.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": { "type": "string" },
                                "status": { "type": "string", "enum": ["in_progress", "done", "pending", "blocked"] },
                                "category": { "type": "string" },
                                "detail": { "type": "string" },
                                "progress": { "type": "number" }
                            },
                            "required": ["title"]
                        }
                    },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"state": "thinking", "text": "规划初始烧铁产线"}"#,
        },
        ToolSpec {
            name: "ai_camera",
            title: "Spectator camera follow AI Engineer",
            category: ToolCategory::Agent,
            description: "Toggle smooth overnight-livestream camera tracking of the AI Engineer for connected spectating players \
                          using Factorio's native Remote View (`player.centered_on = character`, pure camera — never moves the human player!). \
                          Viewers/streamers can also toggle directly in Factorio chat with `/follow-ai` or `/follow-ai off`.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "follow": { "type": "boolean", "default": true, "description": "true to lock Remote View camera onto AI Engineer, false to release." },
                    "zoom": { "type": "number", "description": "Optional camera zoom level (0.2..4.0)." },
                    "player": { "description": "Optional player name/index (defaults to all connected players)." },
                    "agent_id": { "type": "string" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"follow": true}"#,
        },
        ToolSpec {
            name: "ai_walk_to",
            title: "Walk AI Engineer to coordinates",
            category: ToolCategory::Agent,
            description: "[Prefer `code_mode` when chaining 2+ steps!] Physically walk the AI Engineer to (x, y) — or smoothly chain a multi-leg route via `waypoints: [{x, y}, ...]` with ZERO stop-and-go pauses — using Factorio's native C++ pathfinder (`surface.request_path`) \
                          plus real `walking_state` physics (zero teleporting; routes smoothly around lakes, cliffs, forests & buildings; auto-sizes timeout for long walks when `timeout_secs` is omitted). \
                          IMPORTANT: NEVER split long walks into repeated ~25-tile `ai_walk_to` calls (that causes visible stop-and-go pauses!) — pass the final `(x, y)` or all corridor `waypoints: [{x, y}, ...]` in ONE call. \
                          Displays the planned route continuously until arrival.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number", "description": "Target X coordinate (optional when `waypoints` is provided)." },
                    "y": { "type": "number", "description": "Target Y coordinate (optional when `waypoints` is provided)." },
                    "waypoints": {
                        "type": "array",
                        "maxItems": 16,
                        "description": "Optional ordered list of `{x, y}` or `[x, y]` corridor checkpoints (1..16) stitched via native C++ pathfinding into ONE continuous smooth walk with zero stop-and-go pauses. If x/y are also provided, they become the final destination.",
                        "items": {
                            "oneOf": [
                                {
                                    "type": "object",
                                    "required": ["x", "y"],
                                    "properties": {
                                        "x": { "type": "number" },
                                        "y": { "type": "number" }
                                    }
                                },
                                {
                                    "type": "array",
                                    "minItems": 2,
                                    "maxItems": 2,
                                    "items": { "type": "number" }
                                }
                            ]
                        }
                    },
                    "stop_distance": { "type": "number", "default": 1.5, "description": "Arrival threshold in tiles." },
                    "timeout_secs": { "type": "number", "description": "Max walk time in seconds (1..120; auto-sized from path length when omitted, min 20s)." },
                    "max_detour_ratio": { "type": "number", "default": 4.0, "description": "Safety cap rejecting runaway pathfinder detours exceeding max(120, straight_dist * ratio + 60) tiles and enabling off-course brake (0 disables)." },
                    "avoid_enemy_detour": { "type": "boolean", "default": true, "description": "Reject detours that route within 45 tiles of charted enemy spawners/worms when neither start nor goal is near them." },
                    "avoid_belts": { "type": "boolean", "default": false, "description": "Opt-in: try a belt-free native C++ path around transport belts, accepting it ONLY when the detour is small (<= +25% and <= +8 tiles vs direct path). Default false crosses belts directly like a real player while still counter-steering drift and stepping off belts on stop." },
                    "step_off_belt": { "type": "boolean", "default": true, "description": "Counter-steer belt drift at 60Hz while crossing belts and automatically step off belts onto solid ground when arriving or standing idle." },
                    "abort_on_damage": { "type": "boolean", "default": true, "description": "Immediately abort walking and clear path FX if the AI Engineer takes combat damage mid-walk." },
                    "wait": { "type": "boolean", "default": true, "description": "Wait for arrival (true) or return immediately while walking in the background at 60Hz (false) for multitasking." },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption describing next step." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"x": 10, "y": 0, "stop_distance": 1.5, "hud": "前往铁矿区"}"#,
        },
        ToolSpec {
            name: "ai_mine",
            title: "AI Engineer hand-mine ore / tree / entity",
            category: ToolCategory::Agent,
            description: "[Prefer `code_mode` when chaining mine->craft->place!] Have the AI Engineer physically mine an ore tile, tree, rock, or own building into its backpack \
                          using real `mining_state` (real pickaxe animation & harvest time). Selects the exact/closest target at (x, y) and automatically stops after mining a single own-force building \
                          (or any `unit_number` / `exact=true` call) so neighboring belts or machines are NEVER accidentally mined! \
                          For tearing down a belt/inserter column or multiple own buildings in ONE call (instead of 50+ sequential single-tile calls), pass `targets: [{x, y, name?, unit_number?}, ...]` \
                          or `area` + `names`/`types` (up to 40 own-force entities; orders by nearest-neighbor TSP, walks into reach, and mines each physically into backpack, stopping cleanly if backpack fills). \
                          If `auto_walk=true` (default), automatically walks into reach first.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "unit_number": { "type": "integer", "description": "Optional specific entity unit_number to mine/pick up (strict single-entity mode, full-surface lookup)." },
                    "name": { "type": "string", "description": "Optional prototype name filter at (x, y)." },
                    "targets": {
                        "type": "array",
                        "description": "Optional batch list of up to 40 own-force entities/obstacles `{x, y, name?, unit_number?}` to walk to and mine in nearest-neighbor TSP order in ONE call.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "x": { "type": "number" },
                                "y": { "type": "number" },
                                "name": { "type": "string" },
                                "unit_number": { "type": "integer" }
                            }
                        }
                    },
                    "area": {
                        "type": "object",
                        "description": "Optional bounding box `{left_top: {x, y}, right_bottom: {x, y}}` for fair-play batch dismantling of own-force entities (requires `names` or `types` filter to prevent accidental mass demolition).",
                        "properties": {
                            "left_top": { "type": "object" },
                            "right_bottom": { "type": "object" }
                        }
                    },
                    "names": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Prototype names to match in batch `area` mode (e.g. `['transport-belt', 'inserter']`)."
                    },
                    "types": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Entity types to match in batch `area` mode (e.g. `['transport-belt', 'underground-belt', 'inserter']`)."
                    },
                    "max_targets": { "type": "integer", "default": 40, "description": "Max entities to mine in one batch call (1..40)." },
                    "exact": { "type": "boolean", "default": false, "description": "Strict single-tile/single-entity mode (tight 0.65-tile radius, never mines neighboring entities)." },
                    "radius": { "type": "number", "description": "Optional target search radius in tiles (0.1..4.0; default 1.5, or 0.65 when exact=true)." },
                    "count": { "type": "integer", "default": 5, "description": "Target number of harvested items to collect (1..50; ignored for single own-force building unless explicitly set)." },
                    "auto_walk": { "type": "boolean", "default": true, "description": "Walk into reach automatically if currently too far." },
                    "wait": { "type": "boolean", "default": true, "description": "Wait until harvested (true) or run walk+mine in the background at 60Hz (false) for multitasking." },
                    "timeout_secs": { "type": "number", "default": 25.0 },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." },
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
            description: "[Prefer `code_mode` with `ai_craft_async` + `ai_walk_async` for multi-step routines!] Hand-craft items in the AI Engineer's real crafting queue using real ingredients from its backpack \
                          (unlocked recipes only). Set `wait=true` (default) to wait until crafting finishes.",
            input_schema: json!({
                "type": "object",
                "required": ["recipe"],
                "properties": {
                    "recipe": { "type": "string", "description": "Unlocked hand-craftable recipe name." },
                    "count": { "type": "integer", "default": 1, "description": "Number of crafts (1..100)." },
                    "wait": { "type": "boolean", "default": true, "description": "Wait for the crafting queue to complete (up to timeout_secs)." },
                    "timeout_secs": { "type": "number", "default": 25.0 },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." },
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
            description: "[Prefer `code_mode` (`ai_place_batch` + `ai_sweep`) for multi-step build routines!] Place 1–64 buildings directly from the AI Engineer's real backpack within its real build_distance. \
                          If `auto_walk=true` (default), the AI Engineer physically walks into reach (and sidesteps if standing on the target tile) before placing. \
                          Supports `type: \"input\" | \"output\"` for underground belts & loaders, and automatically inherits `direction` / `type` / unlocked `recipe` from a same-tile blueprint ghost when omitted. \
                          IMPORTANT — Inserter direction points toward the PICKUP side (pick West -> drop East = 'west'/12). \
                          `pipe-to-ground` direction is the ABOVE-GROUND stub (underground tunnel goes OPPOSITE; max center-to-center = 10 tiles / 9 gap tiles; returns live `pipe_to_ground` pairing verification).",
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
                                "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                                "direction": {},
                                "type": { "type": "string", "enum": ["input", "output"], "description": "Underground belt / loader flow type ('input' or 'output'). Inherited from same-tile blueprint ghost if omitted." },
                                "belt_to_ground_type": { "type": "string", "enum": ["input", "output"], "description": "Alias for `type` on underground-belt." },
                                "recipe": { "type": "string" },
                                "quality": { "type": "string" },
                                "bar": { "type": "integer" },
                                "filters": { "type": "array", "description": "Optional inserter item filters: item name strings or Factorio 2.1 quality-aware objects {name, quality?, comparator?}." },
                                "filter_mode": { "type": "string", "enum": ["whitelist", "blacklist"], "description": "Optional inserter filter mode." },
                                "override_stack_size": { "type": "integer", "minimum": 0, "description": "Optional inserter stack size override." },
                                "input_priority": { "type": "string", "enum": ["left", "right", "none"], "description": "Optional splitter input priority." },
                                "output_priority": { "type": "string", "enum": ["left", "right", "none"], "description": "Optional splitter output priority." },
                                "splitter_filter": { "description": "Optional splitter output filter: item name string or {name, quality?, comparator?}." },
                                "filter": { "description": "Alias for `splitter_filter` on splitters (string or {name, quality?, comparator?})." },
                                "default_quality": { "type": "string", "description": "Optional default quality applied to plain-string filters on this entity (e.g. 'normal')." },
                                "default_comparator": { "type": "string", "description": "Optional default quality comparator when default_quality is set (default '='; supports '=', '!=', '>', '<', '>=', '<=')." },
                                "replace_existing": { "type": "boolean", "default": false, "description": "Fair-play own-force replacement: pick up blocking own-force minable entity (e.g. belt -> splitter/underground-belt) into backpack before placing." },
                                "clear_span": { "type": "boolean", "default": true, "description": "When placing a paired `pipe-to-ground` or `underground-belt`, automatically clear redundant straight interior surface `pipe`/`transport-belt` tiles strictly between the two hoods (skipping any perpendicular branch/inserter; mines fairly into backpack or marks robot deconstruction if out of reach)." },
                                "clear_obstacles": { "type": "boolean", "default": false, "description": "Fair-play auto-clear: if placement is blocked ONLY by minable natural obstacles (trees/rocks), physically hand-mine them via real ai_mine before retrying placement." },
                                "auto_load_ammo": { "description": "For ammo-turrets (e.g. gun-turret): automatically load up to N magazines from AI backpack on placement (default 10; pass false or 0 to skip)." },
                                "ammo_item": { "type": "string", "description": "Optional preferred magazine item name when auto-loading ammo-turrets." }
                            }
                        }
                    },
                    "name": { "type": "string", "description": "Single-entity shorthand." },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "description": "Optional alternative to top-level x/y." },
                    "direction": {},
                    "type": { "type": "string", "enum": ["input", "output"], "description": "Underground belt / loader flow type ('input' or 'output')." },
                    "belt_to_ground_type": { "type": "string", "enum": ["input", "output"], "description": "Alias for `type`." },
                    "recipe": { "type": "string" },
                    "quality": { "type": "string" },
                    "bar": { "type": "integer", "description": "Optional chest/container inventory slot limit (number of unlocked slots)." },
                    "filters": { "type": "array", "description": "Optional inserter item filters: item name strings or Factorio 2.1 quality-aware objects {name, quality?, comparator?}." },
                    "filter_mode": { "type": "string", "enum": ["whitelist", "blacklist"], "description": "Optional inserter filter mode." },
                    "override_stack_size": { "type": "integer", "minimum": 0, "description": "Optional inserter stack size override." },
                    "input_priority": { "type": "string", "enum": ["left", "right", "none"], "description": "Optional splitter input priority." },
                    "output_priority": { "type": "string", "enum": ["left", "right", "none"], "description": "Optional splitter output priority." },
                    "splitter_filter": { "description": "Optional splitter output filter: item name string or {name, quality?, comparator?}." },
                    "filter": { "description": "Alias for `splitter_filter` on splitters (string or {name, quality?, comparator?})." },
                    "default_quality": { "type": "string", "description": "Optional default quality applied to plain-string filters across all placed entities (e.g. 'normal' to prevent quality-module jams)." },
                    "default_comparator": { "type": "string", "description": "Optional default quality comparator when default_quality is set (default '='; supports '=', '!=', '>', '<', '>=', '<=')." },
                    "replace_existing": { "type": "boolean", "default": false, "description": "Fair-play own-force replacement into backpack before placing. For in-place chest bar, recipe, filter, or splitter edits without mining, use `ai_configure`." },
                    "replace_belt": { "type": "boolean", "description": "Fair-play belt-only replacement: picks up ONLY own-force plain `transport-belt` tiles under the footprint into the AI backpack before placing (auto-enabled by default for `splitter` with atomic rollback if placement fails; pass `true` for `underground-belt` or `false` to opt out)." },
                    "clear_span": { "type": "boolean", "default": true, "description": "When placing a paired `pipe-to-ground` or `underground-belt`, automatically clear redundant straight interior surface `pipe`/`transport-belt` tiles strictly between the two hoods (skipping any perpendicular branch/inserter)." },
                    "rotate_in_place": { "type": "boolean", "default": false, "description": "When placing the exact same `transport-belt` prototype onto an existing own-force tile with a different `direction`, rotate it in-place for 0 belt items consumed and 0 spilled items." },
                    "clear_obstacles": { "type": "boolean", "default": false, "description": "Fair-play auto-clear: if placement is blocked ONLY by minable natural obstacles (trees/rocks), physically hand-mine them via real ai_mine before retrying placement (real mining time & resource yield)." },
                    "auto_load_ammo": { "description": "For ammo-turrets: automatically load up to N real magazines from AI backpack on placement (default 10; pass false or 0 to skip)." },
                    "ammo_item": { "type": "string", "description": "Optional preferred magazine item name when auto-loading ammo-turrets." },
                    "auto_walk": { "type": "boolean", "default": true },
                    "stop_on_error": { "type": "boolean", "default": false },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"entities": [{"name": "underground-belt", "x": 4, "y": 0, "direction": "east", "type": "output"}], "auto_walk": true}"#,
        },
        ToolSpec {
            name: "ai_rotate",
            title: "Rotate / flip own building in reach (R key)",
            category: ToolCategory::Agent,
            description: "Fair-play equivalent of pressing `R` or `Shift+R` on an own-force building within the AI Engineer's real `reach_distance` \
                          (zero cheats: uses native `entity.rotate`, respects fluid anti-mixing and rotatable flags, auto-walks into reach when `auto_walk=true`). \
                          Supports clockwise (`reverse=false`) / counter-clockwise (`reverse=true`), target `direction` ('north'/'east'/'south'/'west'), \
                          flipping underground-belt/loader `input <-> output` (`type`), or batch `targets: [...]` (up to 32).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "unit_number": { "type": "integer", "description": "Target own-force entity unit_number." },
                    "x": { "type": "number", "description": "Target X coordinate." },
                    "y": { "type": "number", "description": "Target Y coordinate." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "name": { "type": "string", "description": "Optional prototype name filter when locating by (x, y)." },
                    "reverse": { "type": "boolean", "default": false, "description": "false = clockwise (R), true = counter-clockwise (Shift+R)." },
                    "times": { "type": "integer", "default": 1, "description": "Number of 90-degree rotations (1..3) when `direction` is omitted." },
                    "direction": { "description": "Optional target facing: 'north'/'east'/'south'/'west' or 0..15." },
                    "type": { "type": "string", "enum": ["input", "output"], "description": "Optional target underground-belt/loader flow type ('input' or 'output')." },
                    "guard_loaded_lanes": { "type": "boolean", "default": false, "description": "When true, refuses to rotate a loaded dual-lane belt carrying 2+ distinct item types unless `force=true` (prevents accidentally severing another product's lane!). Even when false, always returns `carried_by_lane` & `warning` on dual-lane belts." },
                    "force": { "type": "boolean", "default": false, "description": "Override `guard_loaded_lanes` when intentionally rotating a dual-lane belt." },
                    "targets": {
                        "type": "array",
                        "maxItems": 32,
                        "description": "Optional batch list of {unit_number?, x?, y?, position?, name?, reverse?, times?, direction?, type?}.",
                        "items": { "type": "object" }
                    },
                    "auto_walk": { "type": "boolean", "default": true },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"x": 10, "y": 4, "direction": "east"}"#,
        },
        ToolSpec {
            name: "ai_configure",
            title: "Configure own building/combinator/train in-place (bar/recipe/filters/logistic/circuit/combinator/train)",
            category: ToolCategory::Agent,
            description: "Fair-play in-place GUI configuration of an own-force building, combinator, or rolling stock within the AI Engineer's real `reach_distance` \
                          (zero cheats, NO mining/re-placing needed, auto-walks into reach when `auto_walk=true`). \
                          Supports: (1) container/chest/wagon inventory slot limit (`bar`: unlocked slot count, or `clear_bar: true` / `bar: -1` to uncap — never dumps chest contents!), \
                          (2) crafting machine `recipe` (strictly unlocked force recipes; returns structured `recipe_ingredients` & live `missing_ingredients`; refunded items return to AI backpack or spill at feet with 100% conservation) or `clear_recipe: true`, \
                          (3) inserter `filters` / `clear_filters` / `filter_mode` ('whitelist'|'blacklist') / `override_stack_size` (auto-transfers any mismatched `held_stack` into backpack unless `clear_mismatched_held_stack=false`), \
                          (4) splitter `input_priority` / `output_priority` ('left'|'right'|'none') / `splitter_filter` (or `filter`), \
                          (5) circuit & logistic network control (`circuit_enable_disable`, `circuit_condition`, `connect_to_logistic_network`, `logistic_condition`, `read_contents`, `read_hand_contents`, `read_mode`), \
                          Factorio 2.0/2.1 `assembling-machine` circuit modes (`circuit_set_recipe`/`set_recipe`, `circuit_read_contents`, `include_in_crafting`, `circuit_read_ingredients`, `circuit_read_recipe_finished`, `circuit_recipe_finished_signal`, `circuit_read_working`, `circuit_working_signal`), \
                          `constant-combinator` (`combinator_enabled`, `constant_signals`/`signals` as array or `{item: count}` map, `clear_signals`, `section_index`, `section_group`), \
                          `arithmetic-combinator` / `decider-combinator` / `selector-combinator` (`combinator_parameters`/`parameters` or top-level `operation`/`conditions`/`outputs`), \
                          & `roboport` circuit behavior (`read_robot_stats`, `read_logistics`, `read_items_mode`, `available_logistic_output_signal`, `total_logistic_output_signal`, `available_construction_output_signal`, `total_construction_output_signal`, `roboport_count_output_signal`), \
                          (6) Factorio 2.0/2.1 `train-stop` (`station_name`/`backer_name`, `trains_limit`/`clear_trains_limit`, `priority` 0..255, `color`, and circuit toggles `send_to_train`/`read_from_train`/`read_stopped_train`/`set_trains_limit`/`read_trains_count`/`set_priority`), \
                          (7) Factorio 2.0/2.1 train/locomotive (`manual_mode`, `train_group`, `schedule`, `interrupts`/`clear_interrupts`, `couple`/`uncouple`) and `cargo-wagon` `slot_filters`/`wagon_filters`/`clear_slot_filters`, \
                          (8) Factorio 2.0/2.1 `rocket-silo` (`send_to_orbit_automatically`, `use_transitional_requests`, `launch_rocket: true` once 100% parts ready, and Space Age `create_space_platform: {name, planet?}` consuming a real `space-platform-starter-pack` from silo cargo or AI backpack within reach). \
                          Supports single target or batch `targets: [...]` (up to 32).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "unit_number": { "type": "integer", "description": "Target own-force entity unit_number." },
                    "x": { "type": "number", "description": "Target X coordinate." },
                    "y": { "type": "number", "description": "Target Y coordinate." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "name": { "type": "string", "description": "Optional prototype name filter when locating by (x, y)." },
                    "bar": { "description": "Container unlocked slot limit (integer >= 0, or -1 / 'none' to clear limit)." },
                    "clear_bar": { "type": "boolean", "default": false, "description": "Remove chest/container bar limit." },
                    "recipe": { "type": "string", "description": "Unlocked force recipe name (or '' to clear)." },
                    "clear_recipe": { "type": "boolean", "default": false, "description": "Clear crafting machine recipe (refunds inputs to AI backpack)." },
                    "quality": { "type": "string", "description": "Optional recipe quality." },
                    "filters": { "type": "array", "description": "Inserter item filters: item name strings or Factorio 2.1 quality-aware objects {name, quality?, comparator?} ([] disables filters)." },
                    "clear_filters": { "type": "boolean", "default": false, "description": "Disable & clear inserter filters." },
                    "filter_mode": { "type": "string", "enum": ["whitelist", "blacklist"], "description": "Inserter filter mode." },
                    "clear_mismatched_held_stack": { "type": "boolean", "default": true, "description": "When setting inserter filters/filter_mode, automatically transfer any held_stack item violating the new filter (including quality mismatch) into the AI Engineer's backpack (100% fair-play conservation) to prevent hand deadlocks." },
                    "override_stack_size": { "type": "integer", "minimum": 0, "description": "Inserter stack size override (0 = default)." },
                    "input_priority": { "type": "string", "enum": ["left", "right", "none"], "description": "Splitter input priority." },
                    "output_priority": { "type": "string", "enum": ["left", "right", "none"], "description": "Splitter output priority." },
                    "splitter_filter": { "description": "Splitter output filter: item name string, {name, quality?, comparator?}, or ''/'none'/false to clear." },
                    "filter": { "description": "Alias for `splitter_filter` on splitters (string or {name, quality?, comparator?})." },
                    "default_quality": { "type": "string", "description": "Optional default quality applied to plain-string inserter/splitter/wagon filters (e.g. 'normal')." },
                    "default_comparator": { "type": "string", "description": "Optional default quality comparator when default_quality is set (default '='; supports '=', '!=', '>', '<', '>=', '<=')." },
                    "circuit_enable_disable": { "type": "boolean", "description": "Enable/disable circuit network condition on pumps, inserters, belts, lamps, train-stops, etc." },
                    "circuit_condition": {
                        "type": "object",
                        "description": "Circuit condition, e.g. {\"first_signal\": {\"type\": \"fluid\", \"name\": \"heavy-oil\"}, \"comparator\": \">\", \"constant\": 15000} (first_signal may also be a plain item/fluid string).",
                        "properties": {
                            "first_signal": {},
                            "signal": {},
                            "comparator": { "type": "string", "enum": ["<", ">", "=", "==", "≥", ">=", "≤", "<=", "≠", "!="] },
                            "constant": { "type": "integer" },
                            "second_signal": {}
                        }
                    },
                    "connect_to_logistic_network": { "type": "boolean", "description": "Connect inserter/machine/pump/belt/lamp to the local logistic network condition (auto-enabled when `logistic_condition` is supplied)." },
                    "logistic_condition": {
                        "type": "object",
                        "description": "Logistic network condition for mall stock throttling, e.g. {\"first_signal\": \"iron-gear-wheel\", \"comparator\": \"<\", \"constant\": 200}.",
                        "properties": {
                            "first_signal": {},
                            "signal": {},
                            "comparator": { "type": "string", "enum": ["<", ">", "=", "==", "≥", ">=", "≤", "<=", "≠", "!="] },
                            "constant": { "type": "integer" },
                            "second_signal": {}
                        }
                    },
                    "read_contents": { "type": "boolean", "description": "Toggle reading chest/belt/inserter/assembler contents to circuit network." },
                    "read_hand_contents": { "type": "boolean", "description": "Toggle reading inserter hand contents to circuit network." },
                    "read_mode": { "type": "string", "enum": ["pulse", "hold", "entire_belt_hold"], "description": "Optional circuit content read mode." },
                    "circuit_set_recipe": { "type": "boolean", "description": "Factorio 2.0 assembling-machine: dynamically set recipe from circuit network signals." },
                    "set_recipe": { "type": "boolean", "description": "Alias for `circuit_set_recipe` on assembling-machine." },
                    "circuit_read_contents": { "type": "boolean", "description": "Factorio 2.0 assembling-machine: output machine inventory contents to circuit network." },
                    "include_in_crafting": { "type": "boolean", "description": "Factorio 2.0 assembling-machine: include items currently being crafted when reading contents." },
                    "circuit_read_ingredients": { "type": "boolean", "description": "Factorio 2.0 assembling-machine: output current recipe ingredients to circuit network." },
                    "read_ingredients": { "type": "boolean", "description": "Alias for `circuit_read_ingredients`." },
                    "circuit_read_recipe_finished": { "type": "boolean", "description": "Factorio 2.0 assembling-machine: pulse a signal whenever a craft finishes." },
                    "circuit_recipe_finished_signal": { "description": "Signal pulsed on recipe finished (e.g. 'signal-F' or false to clear)." },
                    "circuit_read_working": { "type": "boolean", "description": "Factorio 2.0 assembling-machine: output a signal while actively crafting." },
                    "circuit_working_signal": { "description": "Signal emitted while working (e.g. 'signal-W' or false to clear)." },
                    "combinator_enabled": { "type": "boolean", "description": "Constant-combinator on/off toggle (alias: `enabled`)." },
                    "constant_signals": { "description": "Constant-combinator signals for section `section_index` (default 1): array [{signal, count, slot?}] or map {\"iron-plate\": 50, \"signal-A\": 1}." },
                    "signals": { "description": "Alias for `constant_signals` on constant-combinator." },
                    "clear_signals": { "type": "boolean", "default": false, "description": "Clear all signals in the target constant-combinator section." },
                    "append_signals": { "type": "boolean", "default": false, "description": "Append to existing constant-combinator signals instead of replacing section slots." },
                    "section_index": { "type": "integer", "minimum": 1, "default": 1, "description": "1-based logistic section index on constant-combinator." },
                    "section_group": { "type": "string", "description": "Optional Factorio 2.0 logistic group name for the constant-combinator section." },
                    "combinator_parameters": { "type": "object", "description": "Parameters for arithmetic-combinator ({first_signal|first_constant, operation, second_signal|second_constant, output_signal}), decider-combinator ({conditions:[...], outputs:[...]} or flat {first_signal, comparator, constant, output_signal, copy_count_from_input}), or selector-combinator ({operation, select_max, index_constant, index_signal, count_signal, random_update_interval, ...}). Alias: `parameters`." },
                    "parameters": { "type": "object", "description": "Alias for `combinator_parameters`." },
                    "read_robot_stats": { "type": "boolean", "description": "Roboport circuit: output logistic/construction robot counts on configured virtual signals." },
                    "read_logistics": { "type": "boolean", "description": "Roboport circuit: output logistic network item contents." },
                    "read_items_mode": { "description": "Factorio 2.0/2.1 roboport read_items_mode ('none'|'logistics'|'missing_requests' or enum integer)." },
                    "available_logistic_output_signal": { "description": "Roboport circuit signal for available logistic robots (e.g. {type:'virtual', name:'signal-X'}, 'signal-X', or false/'' to clear)." },
                    "total_logistic_output_signal": { "description": "Roboport circuit signal for total logistic robots (e.g. 'signal-Y' or false/'' to clear)." },
                    "available_construction_output_signal": { "description": "Roboport circuit signal for available construction robots (e.g. {type:'virtual', name:'signal-Z'} or 'signal-Z')." },
                    "total_construction_output_signal": { "description": "Roboport circuit signal for total construction robots (e.g. 'signal-T' or false/'' to clear)." },
                    "roboport_count_output_signal": { "description": "Roboport circuit signal for roboport count (e.g. 'signal-R' or false/'' to clear)." },
                    "station_name": { "type": "string", "description": "Train-stop station name (`backer_name`)." },
                    "backer_name": { "type": "string", "description": "Alias for `station_name` on train-stop." },
                    "trains_limit": { "description": "Train-stop trains limit (integer >= 0, or -1 / 'none' to uncap)." },
                    "clear_trains_limit": { "type": "boolean", "default": false, "description": "Remove train-stop trains_limit cap." },
                    "priority": { "type": "integer", "minimum": 0, "maximum": 255, "description": "Factorio 2.0 train-stop priority (0..255, default 50)." },
                    "color": { "type": "object", "description": "RGBA color {r, g, b, a?} (0..1 or 0..255) for train-stop or locomotive." },
                    "send_to_train": { "type": "boolean", "description": "Train-stop circuit: send signals to stopped train." },
                    "read_from_train": { "type": "boolean", "description": "Train-stop circuit: read stopped train contents." },
                    "read_stopped_train": { "type": "boolean", "description": "Train-stop circuit: output stopped train ID." },
                    "set_trains_limit": { "type": "boolean", "description": "Train-stop circuit: set trains limit from signal." },
                    "read_trains_count": { "type": "boolean", "description": "Train-stop circuit: output trains heading to/at stop." },
                    "set_priority": { "type": "boolean", "description": "Train-stop circuit: set priority from signal." },
                    "trains_limit_signal": { "description": "Optional circuit signal for `set_trains_limit`." },
                    "trains_count_signal": { "description": "Optional circuit signal for `read_trains_count`." },
                    "stopped_train_signal": { "description": "Optional circuit signal for `read_stopped_train`." },
                    "priority_signal": { "description": "Optional circuit signal for `set_priority`." },
                    "manual_mode": { "type": "boolean", "description": "Train mode: false = Automatic, true = Manual." },
                    "train_group": { "type": "string", "description": "Factorio 2.0 train schedule group name ('' to leave group)." },
                    "schedule": {
                        "type": "array",
                        "description": "Replace train schedule records: [{station, wait_conditions: [{type: 'full'|'empty'|'inactivity'|'time'|'item_count'|'fluid_count'|'circuit'|'fuel_item_count_all', compare_type?: 'and'|'or', ticks?, seconds?, condition?}]}].",
                        "items": {}
                    },
                    "clear_schedule": { "type": "boolean", "default": false, "description": "Clear all train schedule records." },
                    "interrupts": {
                        "type": "array",
                        "description": "Factorio 2.0 train interrupts: [{name, conditions: [...], targets: [{station, wait_conditions: [...]}], inside_interrupt?: false}].",
                        "items": { "type": "object" }
                    },
                    "clear_interrupts": { "type": "boolean", "default": false, "description": "Clear all Factorio 2.0 train interrupts." },
                    "slot_filters": { "description": "Cargo-wagon inventory slot filters: array [{slot, item, quality?}] or map {item_name: slot_count}." },
                    "wagon_filters": { "description": "Alias for `slot_filters` on cargo-wagon." },
                    "clear_slot_filters": { "type": "boolean", "default": false, "description": "Clear all cargo-wagon slot filters." },
                    "couple": { "type": "string", "enum": ["front", "back"], "description": "Connect rolling stock at front or back." },
                    "uncouple": { "type": "string", "enum": ["front", "back"], "description": "Disconnect rolling stock at front or back." },
                    "send_to_orbit_automatically": { "type": "boolean", "description": "Rocket-silo: automatically launch as soon as rocket is ready and cargo is loaded (or Space Age logistic request fulfilled)." },
                    "use_transitional_requests": { "type": "boolean", "description": "Space Age rocket-silo: fulfill orbital platform requests via logistic network." },
                    "launch_rocket": { "type": "boolean", "description": "Rocket-silo: trigger fair-play rocket launch once rocket_parts == parts_required (returns structured rocket_not_ready_to_launch if still building)." },
                    "create_space_platform": { "description": "Space Age rocket-silo: launch a real `space-platform-starter-pack` (from silo cargo or AI backpack within reach) to create a new space platform. Pass true, platform name string, or `{name, planet?}`." },
                    "targets": {
                        "type": "array",
                        "maxItems": 32,
                        "description": "Optional batch list of target configuration objects (up to 32).",
                        "items": { "type": "object" }
                    },
                    "auto_walk": { "type": "boolean", "default": true },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"x": 10, "y": 4, "bar": 4}"#,
        },
        ToolSpec {
            name: "ai_repair",
            title: "Repair damaged own buildings with repair-pack",
            category: ToolCategory::Agent,
            description: "Fair-play repair of damaged own-force entities within the AI Engineer's real `reach_distance` \
                          consuming real `repair-pack` (repair-tool) durability from the AI Engineer's backpack \
                          (zero free healing, zero teleporting — physically walks into reach when `auto_walk=true`). \
                          Supports 3 modes:\n\
                          1. Single target (`unit_number` or `x, y` / `position`, optional `name`).\n\
                          2. Area repair (`radius`: 1..64, default `reach_distance` when no target is provided): repairs damaged own buildings along a nearest-neighbor route.\n\
                          3. Batch repair (`targets: [...]`, up to 32).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "unit_number": { "type": "integer", "description": "Single damaged own-force entity unit_number." },
                    "x": { "type": "number", "description": "Target X coordinate or area repair center X." },
                    "y": { "type": "number", "description": "Target Y coordinate or area repair center Y." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "name": { "type": "string", "description": "Optional entity prototype name filter." },
                    "radius": { "type": "number", "description": "Area repair radius (1..64 tiles); if no target is given, defaults to 10 tiles around AI Engineer." },
                    "targets": {
                        "type": "array",
                        "maxItems": 32,
                        "description": "Optional batch list of {unit_number?, x?, y?, name?} (up to 32).",
                        "items": { "type": "object" }
                    },
                    "limit": { "type": "integer", "default": 24, "description": "Max entities in area repair mode (1..32)." },
                    "auto_walk": { "type": "boolean", "default": true },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"radius": 24, "auto_walk": true}"#,
        },
        ToolSpec {
            name: "ai_transfer",
            title: "AI Engineer load/unload/sweep entity items",
            category: ToolCategory::Agent,
            description: "Transfer real items between the AI Engineer's backpack and friendly machines/furnaces/chests/inserters/belts \
                          within real reach_distance (strictly uses `get_output_inventory()`, NEVER steals fuel from furnaces! Also supports clearing a jammed inserter's `held_stack` and fair-play selective belt cleanup on `transport-belt`/`underground-belt`/`splitter` via `take_all=true`, `items=[...]`, or `take={...}`, optionally restricted to `lane: 1|2`). \
                          Supports 3 fair-play modes:\n\
                          1. Single target (`unit_number` or `x, y`): put fuel/ingredients and/or take outputs/belt items.\n\
                          2. Batch sweep (`targets: [...]`, up to 64): sweep multiple machines or polluted belt tiles with minimal walking (covers all targets within 10-tile reach per stop!).\n\
                          3. Area harvest, belt flush & auto-refuel (`radius`: 4..128 + `take_all`/`items` and/or `refuel: {item, min_fuel, put_each}`): collects finished plates, tops up hungry burners, or selectively cleans unwanted items off belts when belt types are passed in `types` (e.g. `types: [\"transport-belt\", \"underground-belt\", \"splitter\"]`, `items: [\"iron-plate\"]`) along a nearest-neighbor route in ONE call!",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "unit_number": { "type": "integer", "description": "Single target machine/chest/belt unit_number (full-surface lookup)." },
                    "x": { "type": "number", "description": "Single target X or area sweep center X." },
                    "y": { "type": "number", "description": "Single target Y or area sweep center Y." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "description": "Optional area sweep center." },
                    "radius": { "type": "number", "description": "Area sweep radius (4..128) to auto-harvest outputs, flush polluted belts (pass belt types in `types`), and/or refuel hungry burners along a nearest-neighbor route." },
                    "types": { "type": "array", "items": { "type": "string" }, "description": "Optional entity type filter for area sweep (e.g. ['furnace', 'container'] or ['transport-belt', 'underground-belt', 'splitter'] to sweep unwanted items off belts without dismantling)." },
                    "items": { "type": "array", "items": { "type": "string" }, "description": "Optional item whitelist to collect in area/single mode (e.g. ['iron-plate', 'copper-plate'])." },
                    "lane": { "type": "integer", "enum": [1, 2], "description": "Optional belt lane filter when picking up from transport belts (1 = left lane, 2 = right lane; omit for both lanes)." },
                    "targets": { "type": "array", "maxItems": 64, "items": { "type": "object" }, "description": "Batch list of {unit_number?, x?, y?, put?, take?, take_all?, items?, lane?, refuel?}." },
                    "put": { "type": "object", "description": "Items to insert from AI backpack into entity, e.g. {\"coal\": 10, \"iron-ore\": 20}." },
                    "take": { "type": "object", "description": "Specific items to take from entity output/chest/belt into AI backpack." },
                    "take_all": { "type": "boolean", "default": false, "description": "Take all output/chest/belt items (never steals fuel or modules!)." },
                    "refuel": {
                        "type": "object",
                        "description": "Optional auto-refuel config for burners: {\"item\": \"coal\", \"min_fuel\": 5, \"put_each\": 10}.",
                        "properties": {
                            "item": { "type": "string", "default": "coal" },
                            "min_fuel": { "type": "integer", "default": 5 },
                            "put_each": { "type": "integer", "default": 10 }
                        }
                    },
                    "restock": {
                        "type": "object",
                        "description": "Optional auto-restock config keyed by entity name or type, e.g. {\"lab\": {\"automation-science-pack\": 10}, \"stone-furnace\": {\"iron-ore\": 20}}."
                    },
                    "limit": { "type": "integer", "default": 24, "description": "Max entities in area sweep (1..64)." },
                    "auto_walk": { "type": "boolean", "default": true },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"radius": 24, "take_all": true, "refuel": {"item": "coal", "min_fuel": 5, "put_each": 10}}"#,
        },
        ToolSpec {
            name: "ai_pickup",
            title: "AI Engineer pick up items from belts / ground (F key)",
            category: ToolCategory::Agent,
            description: "Fair-play equivalent of holding the F key: physically walks to (x, y) if provided and holds \
                          `character.picking_state = true` for `duration_secs` (0.2..4.0s) to scoop items off nearby \
                          transport belts or ground into the AI Engineer's real backpack.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number", "description": "Optional belt/ground target X." },
                    "y": { "type": "number", "description": "Optional belt/ground target Y." },
                    "duration_secs": { "type": "number", "default": 0.8, "description": "How long to hold F (0.2..4.0s)." },
                    "auto_walk": { "type": "boolean", "default": true },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." },
                    "agent_id": { "type": "string" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"x": 10, "y": 4, "duration_secs": 0.8}"#,
        },
        ToolSpec {
            name: "ai_research",
            title: "Start / queue / insert fair-play tech research",
            category: ToolCategory::Agent,
            description: "Start, queue, insert right after active research (`op='insert_next'`), or clear Factorio technology research \
                          (equivalent to pressing T -> Start/Queue Research). Supports `auto_prereqs=true` to automatically resolve \
                          and enqueue transitive unresearched prerequisites in topological order (up to Factorio's 7-slot native queue) \
                          and batch `technologies=[...]` in one call. Strictly fair play: never unlocks tech or adds free progress \
                          (real labs and science packs still perform all research).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "technology": { "type": "string", "description": "Technology internal name (e.g. 'automation', 'construction-robotics')." },
                    "technologies": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional list of technologies to enqueue in order in one call."
                    },
                    "op": {
                        "type": "string",
                        "enum": ["start", "queue", "insert_next", "clear"],
                        "default": "start",
                        "description": "'start' replaces queue; 'queue' appends; 'insert_next' inserts immediately after active slot 1 preserving current research progress; 'clear' empties queue."
                    },
                    "auto_prereqs": {
                        "type": "boolean",
                        "default": false,
                        "description": "When true, automatically resolves and enqueues all transitive unresearched prerequisites ahead of the target technology (up to 7 slots)."
                    },
                    "require_available_packs": {
                        "type": "boolean",
                        "default": false,
                        "description": "When true, skips technologies requiring science packs with 0 in labs and 0/min production (reports them in `skipped_missing_packs` along with `researchable_alternatives`)."
                    },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"technology": "automation", "op": "start"}"#,
        },
        ToolSpec {
            name: "ai_wait",
            title: "Wait for AI jobs or fail-fast verify production",
            category: ToolCategory::Agent,
            description: "Wait for non-blocking AI Engineer background jobs (`walk`, `mine`, `craft`) OR perform fast fail-fast \
                          production/machine verification (`watch_items` / `watch_entities`) — NEVER use long bash `sleep 60..300` to check if a line is producing! \
                          When `watch_items` or `watch_entities` is provided: wakes up IMMEDIATELY as soon as any watched item produces +1 or any watched machine advances `crafting_progress`/`products_finished`, \
                          and FAILS FAST after `fail_fast_secs` (default 3s) with full stall diagnosis if all watched machines are stalled (starved, no_power, jammed, or stacked).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "until": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["walk", "mine", "craft"] },
                        "description": "Which background jobs to wait on (defaults to all currently active jobs when watch_* is omitted)."
                    },
                    "watch_items": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Item/fluid names to verify production delta on (wakes immediately on +1 produced; replaces long bash sleep!)."
                    },
                    "watch_entities": {
                        "type": "array",
                        "items": { "type": "integer" },
                        "description": "Own-force machine unit_numbers to verify crafting progress/output on (fails fast after fail_fast_secs with diagnosis if all are stalled)."
                    },
                    "until_events": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Event-driven early wakeup triggers replacing blind bash sleep: any of ['any_p0', 'turret_empty', 'entity_damaged', 'power_brownout', 'boiler_no_fuel', 'no_power', 'research_done']."
                    },
                    "fail_fast_secs": { "type": "number", "default": 3.0, "description": "Early-exit stall check delay in seconds when using watch_entities (1..15s)." },
                    "mode": { "type": "string", "enum": ["all", "any"], "default": "all" },
                    "timeout_secs": { "type": "number", "default": 25.0 },
                    "agent_id": { "type": "string" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"watch_items": ["chemical-science-pack", "engine-unit"], "timeout_secs": 15}"#,
        },
        ToolSpec {
            name: "ai_cancel",
            title: "Cancel AI Engineer background jobs",
            category: ToolCategory::Agent,
            description: "Cleanly cancel active background `walk`, `mine`, `craft`, and/or `shoot` jobs (clearing path visuals and fairly refunding unused crafting ingredients to the AI Engineer's backpack).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "jobs": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["walk", "mine", "craft", "shoot"] },
                        "description": "Job types to cancel (omit to cancel all active background jobs)."
                    },
                    "agent_id": { "type": "string" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"jobs": ["walk"]}"#,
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
                    "clear_span": { "type": "boolean", "default": true, "description": "When blueprint ghosts form a paired `pipe-to-ground` or `underground-belt`, automatically issue fair-play robot `order_deconstruction` on redundant straight interior surface `pipe`/`transport-belt` tiles (skipping perpendicular branches)." },
                    "surface": { "description": "Optional surface name." },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"blueprint_string": "", "x": 10, "y": 10}"#,
        },
        ToolSpec {
            name: "ai_order_deconstruct",
            title: "Mark area/entities for robot deconstruction (Alt+D)",
            category: ToolCategory::Agent,
            description: "Strictly fair-play deconstruction planner (equivalent to Alt+D in Factorio): marks own-force buildings \
                          or charted trees/rocks/cliffs with `order_deconstruction` (or cancels with `cancel=true`). \
                          ZERO instant removal — real construction robots (with storage chests) or `ai_mine` must physically remove them. \
                          Supports convenience filters `only_depleted_drills=true` (optionally with `include_dead_tails=true` to also \
                          mark strictly dead ore-only tail belts downstream), `only_redundant_interior=true` (straight interior pipes \
                          between paired `pipe-to-ground` and straight interior belts between paired `underground-belt`, skipping branches/junctions), \
                          `only_dangling_inserters=true`, and `trees_and_rocks_only=true`.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "area": { "description": "{left_top:{x,y}, right_bottom:{x,y}} (max 128x128)." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "radius": { "type": "number", "default": 24 },
                    "unit_numbers": { "type": "array", "items": { "type": "integer" } },
                    "names": { "type": "array", "items": { "type": "string" } },
                    "types": { "type": "array", "items": { "type": "string" } },
                    "exclude_names": { "type": "array", "items": { "type": "string" } },
                    "only_depleted_drills": { "type": "boolean", "default": false },
                    "include_dead_tails": { "type": "boolean", "default": false, "description": "When paired with `only_depleted_drills=true`, also walk downstream from each depleted drill's drop tile and mark strictly dead ore-only tail belts (stopping at any live drill, unmarked upstream belt, live inserter, splitter, or non-ore item)." },
                    "only_redundant_interior": { "type": "boolean", "default": false, "description": "Across `area` (up to 128x128), mark strictly redundant straight interior `pipe` tiles between paired `pipe-to-ground` and straight interior `transport-belt` tiles between paired `underground-belt` (skipping perpendicular junctions, machine ports, side-loads, and inserter tiles)." },
                    "only_dangling_inserters": { "type": "boolean", "default": false },
                    "trees_and_rocks_only": { "type": "boolean", "default": false },
                    "include_trees_and_rocks": { "type": "boolean", "default": false },
                    "confirm_all": { "type": "boolean", "default": false, "description": "Explicitly confirm unfiltered area deconstruction when no names/types/convenience filter is passed." },
                    "cancel": { "type": "boolean", "default": false },
                    "limit": { "type": "integer", "default": 200 },
                    "surface": { "description": "Optional surface name." }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"only_depleted_drills": true, "radius": 64}"#,
        },
        ToolSpec {
            name: "ai_order_upgrade",
            title: "Mark area/entities for robot upgrade (Alt+U)",
            category: ToolCategory::Agent,
            description: "Strictly fair-play upgrade planner (equivalent to Alt+U in Factorio): marks own-force buildings \
                          with `order_upgrade` (or cancels with `cancel=true`) using `from`/`to` or a multi-rule `mapping` \
                          (e.g. `{\"assembling-machine-1\": \"assembling-machine-2\", \"stone-furnace\": \"steel-furnace\"}`). \
                          ZERO free upgrades — real construction robots + real replacement items in logistic storage perform the swap.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "from": { "type": "string", "description": "Source entity prototype name." },
                    "to": { "type": "string", "description": "Target fast-replaceable entity prototype name." },
                    "mapping": { "type": "object", "description": "Multi-rule upgrade map {source_name: target_name}." },
                    "upgrade_map": { "type": "object", "description": "Alias for `mapping`: {source_name: target_name}." },
                    "area": { "description": "{left_top:{x,y}, right_bottom:{x,y}} (max 128x128)." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "radius": { "type": "number", "default": 32 },
                    "unit_numbers": { "type": "array", "items": { "type": "integer" } },
                    "cancel": { "type": "boolean", "default": false },
                    "limit": { "type": "integer", "default": 200 },
                    "surface": { "description": "Optional surface name." }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"from": "assembling-machine-1", "to": "assembling-machine-2", "radius": 48}"#,
        },
        ToolSpec {
            name: "ai_build_blueprint",
            title: "Build whole blueprint / entity layout (hybrid bot + TSP hand)",
            category: ToolCategory::Agent,
            description: "High-level fair-play blueprint/layout builder! Accepts `blueprint_string`, `library_path`, OR raw `entities` \
                          (e.g. directly from `plan_belt_route` / `plan_pipe_route` / `plan_pole_route` / `plan_mining_outpost`), \
                          plus optional global `upgrade_map` (e.g. `{\"assembling-machine-1\": \"assembling-machine-2\"}`). \
                          In `mode='auto'` (default), stamps ghosts automatically when covered by active construction robots; \
                          otherwise skips already-built entities (idempotent resume), orders remaining builds by nearest-neighbor TSP, \
                          optionally mines blocking trees/rocks, and builds from the AI Engineer's real backpack via `ai_place`.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "blueprint_string": { "type": "string" },
                    "library_path": { "type": "string" },
                    "entities": { "type": "array", "items": { "type": "object" }, "description": "Or raw world-space entity list [{name, x, y, direction?, type?, recipe?}]." },
                    "x": { "type": "number", "description": "Anchor X when placing a blueprint_string / library_path." },
                    "y": { "type": "number", "description": "Anchor Y when placing a blueprint_string / library_path." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "direction": { "description": "Optional blueprint rotation: north/east/south/west or 0/4/8/12." },
                    "upgrade_map": { "type": "object", "description": "Optional global prototype upgrade map, e.g. {\"assembling-machine-1\": \"assembling-machine-2\"}." },
                    "mode": { "type": "string", "enum": ["auto", "hand", "ghosts"], "default": "auto" },
                    "fire_and_forget": { "type": "boolean", "default": false, "description": "In ghost mode, stamp ghosts and immediately return an `order_id` + `area` for decoupled verification via `get_ghost_progress(order_id)`." },
                    "clear_obstacles": { "type": "boolean", "default": true, "description": "Automatically hand-mine blocking trees/rocks in hand mode." },
                    "replace_existing": { "type": "boolean", "default": false },
                    "max_entities": { "type": "integer", "default": 64 },
                    "hud": { "type": "string" },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"entities": [{"name": "transport-belt", "x": 4.5, "y": 2.5, "direction": "east"}], "mode": "auto"}"#,
        },
        ToolSpec {
            name: "ai_wire",
            title: "Connect / disconnect circuit & copper wires (Alt+R / Alt+G)",
            category: ToolCategory::Agent,
            description: "Fair-play equivalent of Factorio's free Alt+R (red), Alt+G (green), or Alt+C (copper) wire tool within \
                          real `reach_distance` (auto-walks into reach when `auto_walk=true`, respects native max wire span). \
                          Essential for advanced oil cracking pump control and mall chest caps! Supports single wire or batch `connections` (up to 32).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "wire": { "type": "string", "enum": ["red", "green", "copper"], "default": "red" },
                    "op": { "type": "string", "enum": ["connect", "disconnect"], "default": "connect" },
                    "from_unit": { "type": "integer" },
                    "to_unit": { "type": "integer" },
                    "from": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "to": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "from_connector": { "type": "string", "enum": ["input", "output"], "description": "Combinator side (default 'input')." },
                    "to_connector": { "type": "string", "enum": ["input", "output"] },
                    "connections": { "type": "array", "maxItems": 32, "items": { "type": "object" }, "description": "Batch list of wire connection objects." },
                    "auto_walk": { "type": "boolean", "default": true },
                    "hud": { "type": "string" },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"wire": "red", "from_unit": 100, "to_unit": 101}"#,
        },
        ToolSpec {
            name: "ai_fetch_items",
            title: "Auto-procure items / blueprint BOM from mall chests",
            category: ToolCategory::Agent,
            description: "Fair-play mall & storage auto-procurement: given `items` as EITHER `{name: count}` OR a count-free array \
                          `[\"transport-belt\", \"gun-turret\"]` (defaults to 1 full native `stack_size` per item, or `min_stacks` + `extra_stacks`), \
                          OR a `blueprint_string`/`library_path` (with optional `upgrade_map`), subtracts what's already in the AI Engineer's backpack, \
                          scans charted own-force chests within `radius` (automatically skipping dedicated production/defense feeder chests \
                          whose outgoing inserters feed machines, boilers, turrets, labs, or belts unless `skip_feeder_chests=false`), \
                          walks a shortest nearest-neighbor TSP route, and transfers real items into the AI Engineer's backpack. \
                          Returns `fetched`, `already_had`, `still_missing`, `rounded_up`, and any `skipped_feeder_chests` / `skipped_unsafe_chests`.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "items": {
                        "oneOf": [
                            { "type": "object", "description": "Map of desired total items in backpack, e.g. {\"assembling-machine-2\": 6, \"fast-inserter\": 12} (use null value for 1 full native stack)." },
                            { "type": "array", "items": { "type": "string" }, "description": "Count-free list of item names to restock to full native stack(s) (`min_stacks` + `extra_stacks`, default 1 full stack each), e.g. [\"transport-belt\", \"gun-turret\"]." }
                        ],
                        "description": "Desired items as `{name: count}` map OR count-free `[\"item-a\", \"item-b\"]` whole-stack list."
                    },
                    "blueprint_string": { "type": "string", "description": "Optional blueprint whose BOM should be fetched." },
                    "library_path": { "type": "string" },
                    "upgrade_map": { "type": "object", "description": "Optional entity upgrade map applied to blueprint BOM." },
                    "radius": { "type": "number", "default": 256 },
                    "skip_feeder_chests": { "type": "boolean", "default": true, "description": "Protect dedicated production/turret/boiler/belt feeder chests (with outgoing inserters into consumers) from being drained (default true)." },
                    "allow_assembler_output_fallback": { "type": "boolean", "default": false, "description": "When mall chests cannot satisfy the full request, optionally fall back to charted own-force assembling-machine/furnace output inventories (strictly output slots only, preferring backed-up full_output machines first; default false)." },
                    "exclude_unit_numbers": { "type": "array", "items": { "type": "integer" }, "description": "Optional chest unit_numbers to never pull from." },
                    "exclude_positions": { "type": "array", "items": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" }, "radius": { "type": "number", "default": 1.5 } } }, "description": "Optional protected chest coordinates {x, y, radius?} to never pull from." },
                    "round_to_stacks": { "type": "boolean", "default": false, "description": "Round requested item counts UP to full native stack multiples (at least `min_stacks` stacks, bounded by free backpack slots) so ONE mall trip bulk-restocks staples instead of frequent tiny trips. Automatically enabled when `items` is an array or `extra_stacks > 0`." },
                    "min_stacks": { "type": "integer", "default": 1, "description": "Minimum full stacks per item when `round_to_stacks=true` or count-free array `items` is used (1..6, default 1)." },
                    "extra_stacks": { "type": "integer", "default": 0, "description": "Extra full native stacks to add on top of stack-aligned demand (0..4, default 0; bounded by chest stock & free backpack slots). Setting `extra_stacks > 0` implicitly enables `round_to_stacks=true`." },
                    "hud": { "type": "string" },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"items": {"transport-belt": 50, "small-electric-pole": 10}}"#,
        },
        ToolSpec {
            name: "ai_maintenance_sweep",
            title: "One-call P0/P1 factory first-aid patrol",
            category: ToolCategory::Agent,
            description: "Fair-play single-call factory maintenance sweep: scans charted own-force P0/P1 emergencies within `radius` \
                          and physically walks a priority TSP route to (1) refuel starving boilers, (2) restock empty or low-ammo turrets (< `min_turret_ammo`), \
                          (3) repair damaged (< `repair_health_ratio` HP, default 99%) buildings with real repair-packs, (4) clear jammed inserter hands, and \
                          (5) selectively flush contaminated belt items without dismantling belts — 100% real walking & item conservation.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "radius": { "type": "number", "default": 160 },
                    "max_actions": { "type": "integer", "default": 24 },
                    "refuel_boilers": { "type": "boolean", "default": true },
                    "restock_turrets": { "type": "boolean", "default": true },
                    "min_turret_ammo": { "type": "integer", "default": 10, "description": "Restock ammo turrets holding fewer than this many magazines (default 10, aligned with factory_health_check low_ammo_turrets)." },
                    "repair_damaged": { "type": "boolean", "default": true },
                    "repair_health_ratio": { "type": "number", "default": 0.99, "description": "Repair buildings whose health/max_health is below this threshold (0.1..0.9999, default 0.99)." },
                    "skip_bot_covered_repairs": { "type": "boolean", "default": true, "description": "Skip walking to non-critical (>=25% HP) damaged buildings already covered by a roboport network with construction bots and repair-packs (default true). Also reports roboport networks missing bots/repair-packs." },
                    "skip_isolated_minor_far_repairs": { "type": "boolean", "default": true, "description": "Defer walking >far_repair_distance tiles solely for a single isolated lightly-damaged (>=65% HP) building with no other maintenance tasks nearby (default true; pass false to force repairing everything)." },
                    "far_repair_distance": { "type": "number", "default": 45, "description": "Distance threshold in tiles for deferring isolated minor repairs (default 45)." },
                    "clear_jammed_inserters": { "type": "boolean", "default": true },
                    "flush_contaminated_belts": { "type": "boolean", "default": true },
                    "fuel_item": { "type": "string", "default": "coal" },
                    "ammo_item": { "type": "string" },
                    "hud": { "type": "string" },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"radius": 160, "max_actions": 20}"#,
        },
        ToolSpec {
            name: "ai_flush_belt",
            title: "Selectively flush wrong items along a belt segment in-place",
            category: ToolCategory::Agent,
            description: "Fair-play connected belt-segment cleaner: starting from a belt `(x, y)` or `unit_number`, traverses the connected \
                          belt/underground/splitter segment (up to `max_belts`), walks a shortest TSP route, and picks up ONLY unwanted items \
                          (`remove_items` OR everything not in `keep_items`, on `lane='left'|'right'|'both'`) directly into the AI Engineer's \
                          real backpack — WITHOUT dismantling a single belt!",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "unit_number": { "type": "integer", "description": "Starting belt entity unit_number." },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "remove_items": { "type": "array", "items": { "type": "string" }, "description": "Item names to pick off the belt segment." },
                    "keep_items": { "type": "array", "items": { "type": "string" }, "description": "Alternative allow-list: remove every item NOT in this list." },
                    "lane": { "type": "string", "enum": ["both", "left", "right"], "default": "both" },
                    "max_belts": { "type": "integer", "default": 64, "description": "Max connected belt tiles to traverse (1..200)." },
                    "hud": { "type": "string" },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"x": 10.5, "y": 3.5, "remove_items": ["coal"], "max_belts": 64}"#,
        },
        ToolSpec {
            name: "ai_equip",
            title: "Equip armor, weapons, ammo, and armor grid modules",
            category: ToolCategory::Agent,
            description: "Strictly fair-play character equipment manager: moves ONLY real items already in the AI Engineer's \
                          backpack into `character_armor`, `character_guns`, `character_ammo`, selects `selected_gun_index`, \
                          and inserts/removes armor equipment-grid modules (`personal-roboport-equipment`, `battery-equipment`, \
                          `solar-panel-equipment`, `exoskeleton-equipment`, `energy-shield-equipment`, `personal-laser-defense-equipment`). \
                          Set `auto_equip=true` to equip the best armor, weapon, and compatible ammo currently in the backpack in one call. \
                          Pass `false` or `\"\"` to unequip back to backpack with 100% item conservation.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "auto_equip": { "type": "boolean", "default": false, "description": "Automatically equip best armor, best weapon with available ammo, and load matching ammo from backpack." },
                    "armor": { "description": "Armor item name from backpack (e.g. 'heavy-armor', 'modular-armor', 'power-armor'), or false/'' to unequip." },
                    "weapon": { "description": "Weapon item name from backpack (e.g. 'submachine-gun', 'combat-shotgun', 'rocket-launcher', 'flamethrower'), or false/'' to unequip." },
                    "gun": { "description": "Alias for `weapon`." },
                    "weapon_slot": { "type": "integer", "minimum": 1, "maximum": 3, "description": "Gun slot index (1..3, default selected or first empty slot)." },
                    "select_weapon_slot": { "type": "integer", "minimum": 1, "maximum": 3, "description": "Switch active `selected_gun_index` (1..3)." },
                    "ammo": { "description": "Ammo item name from backpack (e.g. 'piercing-rounds-magazine', 'firearm-magazine'), or false/'' to unequip." },
                    "ammo_slot": { "type": "integer", "minimum": 1, "maximum": 3, "description": "Ammo slot index (1..3, default matches weapon_slot / selected slot)." },
                    "ammo_count": { "type": "integer", "minimum": 1, "description": "Optional max ammo items to load (default fills up to 1 stack from backpack)." },
                    "grid_add": {
                        "type": "array",
                        "description": "Equipment items in backpack to insert into equipped armor's grid: strings or `{name, position?: {x, y}, count?: N}`.",
                        "items": {}
                    },
                    "grid_remove": {
                        "description": "Equipment modules to remove from armor grid back to backpack: `'all'` or array of names / `{name, position}`."
                    },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"auto_equip": true}"#,
        },
        ToolSpec {
            name: "ai_use_item",
            title: "Use consumable or throw combat capsule from backpack",
            category: ToolCategory::Agent,
            description: "Fair-play consumable & capsule use: strictly consumes 1 real item from the AI Engineer's backpack and \
                          obeys Factorio's real prototype range, cooldown, and fog-of-war. Supports self-healing (`raw-fish`) \
                          and thrown capsules (`grenade`, `cluster-grenade`, `poison-capsule`, `slowdown-capsule`, \
                          `defender-capsule`, `distractor-capsule`, `destroyer-capsule`, `cliff-explosives`) at a charted target `(x, y)` or `target_unit_number`.",
            input_schema: json!({
                "type": "object",
                "required": ["item"],
                "properties": {
                    "item": { "type": "string", "description": "Consumable or capsule item in backpack (e.g. 'raw-fish', 'grenade', 'poison-capsule', 'defender-capsule')." },
                    "x": { "type": "number", "description": "Charted target X coordinate for thrown capsules." },
                    "y": { "type": "number", "description": "Charted target Y coordinate for thrown capsules." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "target_unit_number": { "type": "integer", "description": "Optional visible entity unit_number to target." },
                    "allow_at_full_health": { "type": "boolean", "default": false, "description": "Allow consuming healing items even at full health (default false)." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"item": "grenade", "x": 12.5, "y": -8.5}"#,
        },
        ToolSpec {
            name: "ai_shoot",
            title: "Fire equipped weapon at enemies (native shooting_state)",
            category: ToolCategory::Agent,
            description: "Fair-play native character combat: engages Factorio's real `character.shooting_state` using the AI Engineer's \
                          equipped weapon and ammo (auto-reloads compatible ammo from backpack by default). Targets `target_unit_number`, \
                          charted `(x, y)`, or automatically locks onto the nearest visible enemy within weapon range. \
                          Includes built-in `retreat_hp` / `min_hp_ratio` safety stop so the AI Engineer never face-tanks lethal damage!",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target_unit_number": { "type": "integer", "description": "Optional visible enemy entity unit_number." },
                    "x": { "type": "number", "description": "Optional charted target X coordinate." },
                    "y": { "type": "number", "description": "Optional charted target Y coordinate." },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "duration_secs": { "type": "number", "default": 2.5, "description": "Max burst duration in seconds (0.25..15.0)." },
                    "until_dead": { "type": "boolean", "default": true, "description": "Stop immediately once the locked target entity dies." },
                    "auto_retarget": { "type": "boolean", "default": false, "description": "Automatically switch to the next visible enemy in weapon range when current target dies." },
                    "auto_reload": { "type": "boolean", "default": true, "description": "Automatically reload compatible ammo from backpack if magazine empties." },
                    "retreat_hp": { "type": "number", "description": "Abort firing immediately if character HP drops to or below this value." },
                    "min_hp_ratio": { "type": "number", "default": 0.55, "description": "Fallback safety ratio of max_health when `retreat_hp` is omitted (default 0.55)." },
                    "force_fire": { "type": "boolean", "default": false, "description": "Use `shooting_selected` (allows shooting rocks/trees/positions; default false uses safe `shooting_enemies`)." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"duration_secs": 3.0, "retreat_hp": 160, "auto_retarget": true}"#,
        },
        ToolSpec {
            name: "ai_clear_area",
            title: "Fair-play single-pass area obstacle clearing (robots + TSP mine)",
            category: ToolCategory::Agent,
            description: "Clear natural trees and rocks across an `area` (expanded outward by `padding` tiles, default 6) \
                          in ONE uninterrupted fair-play pass — eliminating slow pause-think-mine loops through forests! \
                          Hybrid zero-cheat execution: (1) inside construction roboport coverage (when `use_robots=true` and bots exist), \
                          marks all matching obstacles via native `order_deconstruction` (Alt+D) in 1 tick; \
                          (2) outside robot coverage, runs ONE continuous TSP walk+mine sweep using real walking and real pickaxe \
                          mining (`ai_mine`), automatically stopping cleanly if the backpack fills (`stop_on_inventory_full=true`), \
                          combat danger triggers (`enemy_guard=true`), or `timeout_secs` is reached.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "area": {
                        "type": "object",
                        "properties": {
                            "left_top": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                            "right_bottom": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } }
                        }
                    },
                    "position": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } } },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "radius": { "type": "number", "default": 16, "description": "Radius when using position instead of area." },
                    "padding": { "type": "number", "default": 6, "description": "Extra clearance margin added to all 4 sides (0..24, default 6)." },
                    "include": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["tree", "rock"] },
                        "description": "Minable natural obstacles to clear (default ['tree', 'rock'])."
                    },
                    "use_robots": { "type": "boolean", "default": true, "description": "Issue native Alt+D deconstruction orders for obstacles covered by construction roboports with available bots." },
                    "order_even_without_bots": { "type": "boolean", "default": false, "description": "If true, still mark roboport-covered obstacles with Alt+D even when construction_robots == 0." },
                    "max_entities": { "type": "integer", "default": 120, "description": "Max manual obstacles to clear in this sweep (1..300)." },
                    "stop_on_inventory_full": { "type": "boolean", "default": true, "description": "Stop cleanly when AI Engineer backpack has 0 empty slots." },
                    "enemy_guard": { "type": "boolean", "default": true, "description": "Abort immediately if walking encounters enemy proximity brake or combat damage." },
                    "timeout_secs": { "type": "number", "default": 90.0, "description": "Overall sweep time budget in seconds (5..180)." },
                    "max_duration_ms": { "type": "integer", "description": "Optional millisecond time-slice budget (1000..180000; overrides timeout_secs when set) so dense forest clearing can yield cleanly with `completed=false` and `remaining_count`." },
                    "hud": { "type": "string", "description": "Optional short overhead HUD caption." },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"area": {"left_top": {"x": -40, "y": -20}, "right_bottom": {"x": 0, "y": 10}}, "padding": 6, "include": ["tree", "rock"]}"#,
        },
        ToolSpec {
            name: "ai_personal_logistics",
            title: "Configure AI Engineer personal logistic requests & auto-trash",
            category: ToolCategory::Agent,
            description: "100% Fair-Play Factorio 2.1 native personal logistic requests and auto-trash (`character.get_requester_point()` / `LuaLogisticSection` / `character_trash`). \
                          Zero cheats: real logistic robots fly all deliveries from passive-provider/storage chests and pick up trashed items; mutations require `logistic-robotics` researched. \
                          Eliminates 95% of manual mall `ai_fetch_items` trips once logistic robots are online! \
                          Actions: `get` (read requests, enabled, trash_not_requested & trash inventory), `set` (upsert `requests: [{name, min, max?, quality?, comparator?}]` — setting `min=0, max=0` enables native auto-trash for wood/ores/legacy items!), \
                          `remove` (`names: [...]`), `clear` (clear section), `trash_items` (`items: [{name, count}]` or `{item: count}` moving real backpack items into logistic trash slots).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["get", "set", "remove", "clear", "trash_items"],
                        "default": "get",
                        "description": "Personal logistics operation."
                    },
                    "enabled": { "type": "boolean", "description": "Enable/disable personal logistics on `set` (default true)." },
                    "trash_not_requested": { "type": "boolean", "description": "Enable/disable auto-trashing unrequested items on `set`." },
                    "section_index": { "type": "integer", "minimum": 1, "description": "Target logistic section index (1-based; default 1 on set, or all sections on remove/clear when omitted)." },
                    "section_group": { "type": "string", "description": "Optional named logistic group for the section." },
                    "active": { "type": "boolean", "description": "Optional section active flag on `set`." },
                    "requests": {
                        "description": "For `set`: array `[{name, min, max?, quality?, comparator?}]` or map `{item_name: min | {min, max}}`. Set `min=0, max=0` for native auto-trash!",
                        "oneOf": [
                            {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "required": ["name"],
                                    "properties": {
                                        "name": { "type": "string" },
                                        "min": { "type": "integer", "minimum": 0 },
                                        "max": { "type": "integer", "minimum": 0 },
                                        "quality": { "type": "string", "default": "normal" },
                                        "comparator": { "type": "string", "default": "=" }
                                    }
                                }
                            },
                            { "type": "object" }
                        ]
                    },
                    "names": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "For `remove`: item prototype names to remove from personal logistic requests."
                    },
                    "name": { "type": "string", "description": "Single-item shorthand for `remove`." },
                    "items": {
                        "description": "For `trash_items`: array `[{name, count?, quality?}]` or map `{item_name: count}` (count <= 0 moves all of that item) to move from main backpack into logistic trash slots."
                    },
                    "agent_id": { "type": "string", "default": "ai" }
                }
            }),
            write: true,
            read_only_hint: false,
            destructive_hint: false,
            example_args: r#"{"action": "set", "requests": [{"name": "transport-belt", "min": 200, "max": 400}, {"name": "wood", "min": 0, "max": 0}]}"#,
        },
    ]
}

struct NativePath {
    start: Option<(f64, f64)>,
    waypoints: Vec<(f64, f64)>,
    straight_distance: f64,
    path_length: f64,
    farthest_waypoint: Option<Value>,
    enemy_warning: Option<Value>,
    belt_free: bool,
}

impl NativePath {
    fn safety_rejection(&self, max_detour_ratio: f64, avoid_enemy_detour: bool) -> Option<Value> {
        let pos_val = self
            .start
            .map(|(sx, sy)| json!({ "x": sx, "y": sy }))
            .unwrap_or(Value::Null);
        if avoid_enemy_detour && let Some(ref ew) = self.enemy_warning {
            let mut out = json!({
                "ok": false,
                "arrived": false,
                "reason": "unsafe_enemy_detour",
                "straight_distance": self.straight_distance,
                "path_length": self.path_length,
                "enemy_warning": ew,
                "farthest_waypoint": self.farthest_waypoint,
                "hint": "Native pathfinder detoured near a charted enemy nest/worm; pass safe corridor `waypoints: [{x, y}, ...]` in ONE ai_walk_to call or pass avoid_enemy_detour=false to override.",
            });
            if !pos_val.is_null() && let Some(obj) = out.as_object_mut() {
                obj.insert("position".into(), pos_val);
            }
            return Some(out);
        }
        if max_detour_ratio > 0.0 {
            let max_allowed = (self.straight_distance * max_detour_ratio + 60.0).max(120.0);
            if self.path_length > max_allowed {
                let mut out = json!({
                    "ok": false,
                    "arrived": false,
                    "reason": "detour_too_long",
                    "straight_distance": self.straight_distance,
                    "path_length": self.path_length,
                    "max_allowed_length": (max_allowed * 100.0).round() / 100.0,
                    "farthest_waypoint": self.farthest_waypoint,
                    "hint": "Native pathfinder planned an excessively long detour; pass corridor `waypoints: [{x, y}, ...]` in ONE ai_walk_to call or pass max_detour_ratio=0 to override.",
                });
                if !pos_val.is_null() && let Some(obj) = out.as_object_mut() {
                    obj.insert("position".into(), pos_val);
                }
                return Some(out);
            }
        }
        None
    }
}

enum PathProbe {
    Found(NativePath),
    UnwalkableTarget(Value),
    NotFound,
}

#[allow(clippy::too_many_arguments)]
async fn request_native_path_mode(
    svc: &FactorioService,
    agent_id: &str,
    start_override: Option<(f64, f64)>,
    tx: f64,
    ty: f64,
    radius: f64,
    avoid_belts: bool,
    no_cache: bool,
) -> PathProbe {
    // Retry up to 2 times when Factorio's pathfinder queue returns `try_again_later=true`.
    for attempt in 0..3 {
        let mut req_args = Map::new();
        req_args.insert("action".into(), json!("path_request"));
        req_args.insert("agent_id".into(), json!(agent_id));
        if let Some((sx, sy)) = start_override {
            req_args.insert("start_x".into(), json!(sx));
            req_args.insert("start_y".into(), json!(sy));
        }
        req_args.insert("x".into(), json!(tx));
        req_args.insert("y".into(), json!(ty));
        req_args.insert("radius".into(), json!(radius));
        if avoid_belts {
            req_args.insert("avoid_belts".into(), json!(true));
        }
        if no_cache || attempt > 0 {
            req_args.insert("no_cache".into(), json!(true));
        }

        let Ok(req) = svc.snip("ai_agent", req_args, None).await else {
            return PathProbe::NotFound;
        };
        if req.get("unwalkable_target").and_then(Value::as_bool) == Some(true) {
            return PathProbe::UnwalkableTarget(req);
        }
        if req.get("immediate_unfound").and_then(Value::as_bool) == Some(true) {
            return PathProbe::NotFound;
        }
        let req_start_pos = req
            .pointer("/start/x")
            .and_then(Value::as_f64)
            .zip(req.pointer("/start/y").and_then(Value::as_f64))
            .or(start_override);
        let Some(req_id) = req.get("request_id").and_then(Value::as_u64) else {
            return PathProbe::NotFound;
        };
        if req_id == 0 {
            return PathProbe::NotFound;
        }

        let mut try_again = false;
        for poll_i in 0..24 {
            let poll_sleep_ms = if poll_i < 3 { 25 } else if poll_i < 6 { 40 } else { 60 };
            tokio::time::sleep(Duration::from_millis(poll_sleep_ms)).await;
            let mut poll_args = Map::new();
            poll_args.insert("action".into(), json!("path_poll"));
            poll_args.insert("agent_id".into(), json!(agent_id));
            poll_args.insert("request_id".into(), json!(req_id));
            if let Some((sx, sy)) = start_override {
                poll_args.insert("start_x".into(), json!(sx));
                poll_args.insert("start_y".into(), json!(sy));
            }
            poll_args.insert("x".into(), json!(tx));
            poll_args.insert("y".into(), json!(ty));
            let Ok(poll) = svc.snip("ai_agent", poll_args, None).await else {
                return PathProbe::NotFound;
            };
            if poll.get("done").and_then(Value::as_bool) == Some(true) {
                if poll.get("found").and_then(Value::as_bool) == Some(true) {
                    let pts: Vec<(f64, f64)> = poll
                        .get("waypoints")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|p| Some((p.get("x")?.as_f64()?, p.get("y")?.as_f64()?)))
                                .collect()
                        })
                        .unwrap_or_default();
                    if !pts.is_empty() {
                        return PathProbe::Found(NativePath {
                            start: req_start_pos,
                            waypoints: pts,
                            straight_distance: poll.get("straight_distance").and_then(Value::as_f64).unwrap_or(0.0),
                            path_length: poll.get("path_length").and_then(Value::as_f64).unwrap_or(0.0),
                            farthest_waypoint: poll.get("farthest_waypoint").cloned(),
                            enemy_warning: poll.get("enemy_warning").filter(|v| !v.is_null()).cloned(),
                            belt_free: avoid_belts,
                        });
                    }
                }
                if poll.get("try_again_later").and_then(Value::as_bool) == Some(true) && attempt < 2 {
                    try_again = true;
                }
                break;
            }
        }
        if try_again {
            tokio::time::sleep(Duration::from_millis(120)).await;
            continue;
        }
        return PathProbe::NotFound;
    }
    PathProbe::NotFound
}

async fn request_native_path(
    svc: &FactorioService,
    agent_id: &str,
    tx: f64,
    ty: f64,
    radius: f64,
    avoid_belts: bool,
) -> Option<NativePath> {
    match request_native_path_from(svc, agent_id, None, tx, ty, radius, avoid_belts, false).await {
        PathProbe::Found(np) => Some(np),
        _ => None,
    }
}

async fn request_native_path_ex(
    svc: &FactorioService,
    agent_id: &str,
    tx: f64,
    ty: f64,
    radius: f64,
    avoid_belts: bool,
    no_cache: bool,
) -> Option<NativePath> {
    match request_native_path_from(svc, agent_id, None, tx, ty, radius, avoid_belts, no_cache).await {
        PathProbe::Found(np) => Some(np),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
async fn request_native_path_from(
    svc: &FactorioService,
    agent_id: &str,
    start_override: Option<(f64, f64)>,
    tx: f64,
    ty: f64,
    radius: f64,
    avoid_belts: bool,
    no_cache: bool,
) -> PathProbe {
    // Pass 1: standard cached native pathfinder (crosses belts cleanly with 60Hz drift comp & step-off-belt)
    let normal_probe = request_native_path_mode(svc, agent_id, start_override, tx, ty, radius, false, no_cache).await;
    if let PathProbe::UnwalkableTarget(info) = normal_probe {
        return PathProbe::UnwalkableTarget(info);
    }
    if avoid_belts {
        // Opt-in belt-free pass: ONLY accept when detour stays small (<= +25% and <= +8 tiles vs normal path,
        // with a small 4.5-tile slack for tiny short sidesteps) — NEVER force huge factory-wing detours!
        if let PathProbe::Found(bf) = request_native_path_mode(svc, agent_id, start_override, tx, ty, radius, true, no_cache).await
            && bf.enemy_warning.is_none()
        {
            match &normal_probe {
                PathProbe::Found(norm) => {
                    let max_belt_len = (norm.path_length + 8.0)
                        .min((norm.path_length * 1.25).max(norm.path_length + 6.5));
                    if bf.path_length <= max_belt_len {
                        return PathProbe::Found(bf);
                    }
                }
                _ => return PathProbe::Found(bf),
            }
        }
    }
    if let PathProbe::Found(np) = normal_probe {
        return PathProbe::Found(np);
    }
    // Pass 3: expanded-radius resilience if target sits inside a dense building/pipe footprint
    if radius < 6.5 {
        let expanded = (radius + 2.5).clamp(4.0, 6.5);
        return request_native_path_mode(svc, agent_id, start_override, tx, ty, expanded, false, true).await;
    }
    PathProbe::NotFound
}

struct PlannedRoute {
    waypoints: Vec<(f64, f64)>,
    path_length: f64,
    used_native: bool,
    belt_free: bool,
    legs_planned: usize,
}

async fn plan_legs_native(
    svc: &FactorioService,
    agent_id: &str,
    legs: &[(f64, f64)],
    stop_dist: f64,
    max_detour_ratio: f64,
    avoid_enemy_detour: bool,
    avoid_belts: bool,
) -> std::result::Result<PlannedRoute, Value> {
    let mut combined: Vec<(f64, f64)> = Vec::new();
    let mut total_len = 0.0;
    let mut all_native = !legs.is_empty();
    let mut all_belt_free = avoid_belts && !legs.is_empty();
    let mut cur_start: Option<(f64, f64)> = None;

    for (idx, &(lx, ly)) in legs.iter().enumerate() {
        let is_last = idx + 1 == legs.len();
        let leg_rad = if is_last { stop_dist.max(1.2) } else { 2.0 };
        let mut probe = request_native_path_from(svc, agent_id, cur_start, lx, ly, leg_rad, avoid_belts, false).await;
        // If an intermediate waypoint accidentally landed on water/impassable tile, snap it cleanly to the nearest shoreline!
        if !is_last
            && let PathProbe::UnwalkableTarget(ref info) = probe
            && let (Some(nx), Some(ny)) = (
                info.pointer("/nearest_walkable_position/x").and_then(Value::as_f64),
                info.pointer("/nearest_walkable_position/y").and_then(Value::as_f64),
            )
        {
            probe = request_native_path_from(svc, agent_id, cur_start, nx, ny, 2.0, avoid_belts, false).await;
        }
        match probe {
            PathProbe::Found(p) => {
                if let Some(rej) = p.safety_rejection(max_detour_ratio, avoid_enemy_detour) {
                    return Err(rej);
                }
                total_len += p.path_length;
                all_belt_free &= p.belt_free;
                for &(wx, wy) in &p.waypoints {
                    if let Some(&(px, py)) = combined.last()
                        && ((wx - px).powi(2) + (wy - py).powi(2)).sqrt() < 0.25
                    {
                        continue;
                    }
                    combined.push((wx, wy));
                }
                cur_start = combined.last().copied().or(Some((lx, ly)));
            }
            PathProbe::UnwalkableTarget(info) => {
                let tile = info.get("tile").and_then(Value::as_str).unwrap_or("water");
                let shore = info.get("nearest_walkable_position").cloned().unwrap_or(Value::Null);
                let d_shore = info.get("distance_to_shore").cloned().unwrap_or(Value::Null);
                return Err(json!({
                    "ok": false,
                    "arrived": false,
                    "reason": "target_in_water",
                    "tile": tile,
                    "target": { "x": lx, "y": ly },
                    "position": info.get("start").cloned().unwrap_or(Value::Null),
                    "nearest_walkable_position": shore,
                    "distance_to_shore": d_shore,
                    "native_pathfinder": false,
                    "path_visible": false,
                    "hint": format!(
                        "Destination ({lx:.1}, {ly:.1}) is on impassable tile '{tile}' (cannot arrive within stop_distance={stop_dist:.1}). Walk to `nearest_walkable_position` or pass land `waypoints` around the water."
                    ),
                }));
            }
            PathProbe::NotFound => {
                all_native = false;
                all_belt_free = false;
                if let Some((sx, sy)) = cur_start {
                    total_len += ((lx - sx).powi(2) + (ly - sy).powi(2)).sqrt();
                }
                combined.push((lx, ly));
                cur_start = Some((lx, ly));
            }
        }
    }

    Ok(PlannedRoute {
        waypoints: combined,
        path_length: total_len,
        used_native: all_native,
        belt_free: all_belt_free,
        legs_planned: legs.len(),
    })
}

fn point_to_segment_dist(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let abx = bx - ax;
    let aby = by - ay;
    let len2 = abx * abx + aby * aby;
    if len2 <= 1e-9 {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len2).clamp(0.0, 1.0);
    let cx = ax + t * abx;
    let cy = ay + t * aby;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

async fn walk_loop(
    svc: &FactorioService,
    agent_id: &str,
    tx: f64,
    ty: f64,
    stop_dist: f64,
    timeout_secs: f64,
    hud_note: Option<&str>,
) -> Result<Value> {
    walk_loop_opts(svc, agent_id, tx, ty, stop_dist, timeout_secs, hud_note, 4.0, true, true, false, true).await
}

fn auto_walk_timeout_for(res: &Value) -> f64 {
    let dist = res.get("distance").and_then(Value::as_f64).unwrap_or(30.0);
    (dist / 5.0 + 12.0).clamp(18.0, 45.0)
}

fn walk_safety_abort(res: &Value) -> Option<Value> {
    let wf = res.get("walk_failure")?;
    let wreason = wf.get("reason").and_then(Value::as_str).unwrap_or("");
    if matches!(
        wreason,
        "took_damage" | "enemy_proximity_brake" | "unsafe_enemy_detour" | "off_course_brake" | "diverging_from_target" | "no_walkable_path_found" | "target_in_water"
    ) {
        Some(wf.clone())
    } else {
        None
    }
}

fn attach_walk_failure(res: &mut Value, walk_res: &Value) {
    let ok = res.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let arrived = walk_res.get("arrived").and_then(Value::as_bool).unwrap_or(false);
    if !ok && !arrived && let Some(obj) = res.as_object_mut() {
        obj.insert("walk_failure".into(), walk_res.clone());
    }
    attach_auto_walk_cost(res, walk_res);
}

fn attach_auto_walk_cost(res: &mut Value, walk_res: &Value) {
    let actual_secs = walk_res.get("actual_walk_secs").and_then(Value::as_f64).unwrap_or(0.0);
    let walk_tiles = walk_res.get("walk_distance_tiles").and_then(Value::as_f64).unwrap_or(0.0);
    let has_warn = walk_res
        .pointer("/commute/warning")
        .and_then(Value::as_str)
        .is_some();
    if actual_secs < 1.8 && walk_tiles < 15.0 && !has_warn {
        return;
    }
    if let Some(obj) = res.as_object_mut() {
        let mut cost = Map::new();
        if let Some(v) = walk_res.get("walk_distance_tiles") {
            cost.insert("walk_distance_tiles".into(), v.clone());
        }
        if let Some(v) = walk_res.get("est_walk_secs") {
            cost.insert("est_walk_secs".into(), v.clone());
        }
        if let Some(v) = walk_res.get("actual_walk_secs") {
            cost.insert("actual_walk_secs".into(), v.clone());
        }
        if let Some(v) = walk_res.get("run_speed_tiles_per_sec") {
            cost.insert("run_speed_tiles_per_sec".into(), v.clone());
        }
        if let Some(c) = walk_res.get("commute") {
            if let Some(r) = c.get("commute_ratio_pct_5m") {
                cost.insert("commute_ratio_pct_5m".into(), r.clone());
            }
            if let Some(s) = c.get("recent_walk_secs_5m") {
                cost.insert("recent_walk_secs_5m".into(), s.clone());
            }
            if let Some(w) = c.get("warning") {
                cost.insert("warning".into(), w.clone());
            }
        }
        obj.insert("auto_walk_cost".into(), Value::Object(cost));
    }
}

fn blocker_hint(blockers: Option<&Value>) -> String {
    if let Some(arr) = blockers.and_then(Value::as_array) {
        let names: Vec<&str> = arr
            .iter()
            .filter_map(|b| b.get("name").and_then(Value::as_str))
            .collect();
        if names.iter().any(|n| *n == "pipe") {
            return "Character is blocked by pipe(s) (cannot walk over above-ground pipes); walk around the pipe line or replace crossing segments with pipe-to-ground.".into();
        }
        if !names.is_empty() {
            return format!(
                "Character made no progress and appears blocked by {:?}; walk around via an intermediate waypoint or clear the obstacle.",
                names
            );
        }
    }
    "Character made no progress for >4.5s (stuck against an obstacle/pipe/water); walk around via an intermediate waypoint.".into()
}

#[allow(clippy::too_many_arguments)]
async fn walk_loop_opts(
    svc: &FactorioService,
    agent_id: &str,
    tx: f64,
    ty: f64,
    stop_dist: f64,
    timeout_secs: f64,
    hud_note: Option<&str>,
    max_detour_ratio: f64,
    avoid_enemy_detour: bool,
    abort_on_damage: bool,
    avoid_belts: bool,
    step_off_belt: bool,
) -> Result<Value> {
    walk_loop_legs(
        svc,
        agent_id,
        &[(tx, ty)],
        stop_dist,
        timeout_secs,
        hud_note,
        max_detour_ratio,
        avoid_enemy_detour,
        abort_on_damage,
        avoid_belts,
        step_off_belt,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn walk_loop_legs(
    svc: &FactorioService,
    agent_id: &str,
    legs: &[(f64, f64)],
    stop_dist: f64,
    timeout_secs: f64,
    hud_note: Option<&str>,
    max_detour_ratio: f64,
    avoid_enemy_detour: bool,
    abort_on_damage: bool,
    avoid_belts: bool,
    step_off_belt: bool,
) -> Result<Value> {
    let &(tx, ty) = legs.last().ok_or_else(|| Error::Tool("walk requires at least one destination".into()))?;
    let explicit_timeout = timeout_secs > 0.0;

    // 1. Ask Factorio's native C++ pathfinder (`surface.request_path`) for collision-free (and belt-free!) waypoints
    let plan = match plan_legs_native(
        svc,
        agent_id,
        legs,
        stop_dist,
        max_detour_ratio,
        avoid_enemy_detour,
        avoid_belts,
    )
    .await
    {
        Ok(p) => p,
        Err(rej) => return Ok(rej),
    };
    let belt_free_path = plan.belt_free;
    let planned_path_len = plan.path_length;
    let used_native = plan.used_native;
    let legs_planned = plan.legs_planned;
    let clamped_timeout = if explicit_timeout {
        timeout_secs.clamp(1.0, 120.0)
    } else {
        (planned_path_len / 7.5 + 10.0).clamp(20.0, 90.0)
    };
    let deadline = Instant::now() + Duration::from_secs_f64(clamped_timeout);
    let mut waypoints = plan.waypoints;
    let total_waypoints = waypoints.len();
    if waypoints.is_empty() {
        waypoints.push((tx, ty));
    }

    let wp_json: Vec<Value> = waypoints
        .iter()
        .map(|(x, y)| json!({ "x": x, "y": y }))
        .collect();

    // 2. Start 60-Hz in-game waypoint pilot (stops on the exact tick dist <= stop_dist -> ZERO overshoot!)
    let mut start_args = Map::new();
    start_args.insert("action".into(), json!("walk_start"));
    start_args.insert("agent_id".into(), json!(agent_id));
    start_args.insert("x".into(), json!(tx));
    start_args.insert("y".into(), json!(ty));
    start_args.insert("stop_distance".into(), json!(stop_dist));
    start_args.insert("timeout_secs".into(), json!(clamped_timeout));
    start_args.insert("abort_on_damage".into(), json!(abort_on_damage));
    start_args.insert("avoid_enemy_detour".into(), json!(avoid_enemy_detour));
    start_args.insert("avoid_belts".into(), json!(avoid_belts));
    start_args.insert("step_off_belt".into(), json!(step_off_belt));
    start_args.insert("used_native".into(), json!(used_native));
    start_args.insert("tight_wps".into(), json!(belt_free_path));
    if planned_path_len > 0.0 {
        start_args.insert("path_length".into(), json!(planned_path_len));
    }
    if max_detour_ratio <= 0.0 {
        start_args.insert("max_excursion".into(), json!(0.0));
    } else if legs_planned > 1 {
        start_args.insert("max_excursion".into(), json!((planned_path_len * 1.6 + 60.0).max(90.0)));
    }
    start_args.insert("waypoints".into(), Value::Array(wp_json));
    start_args.insert("show_marker".into(), json!(true));
    if let Some(h) = hud_note {
        start_args.insert("hud".into(), json!(h));
    }

    let mut res = svc.snip("ai_agent", start_args, None).await?;
    if res.get("ok").and_then(Value::as_bool) == Some(false) {
        if let Some(obj) = res.as_object_mut() {
            obj.insert("native_pathfinder".into(), json!(used_native));
            obj.insert("belt_free_path".into(), json!(belt_free_path));
            obj.insert("waypoints".into(), json!(total_waypoints));
            if legs_planned > 1 {
                obj.insert("legs".into(), json!(legs_planned));
            }
        }
        return Ok(res);
    }
    if res.get("arrived").and_then(Value::as_bool) == Some(true) {
        if let Some(obj) = res.as_object_mut() {
            obj.insert("native_pathfinder".into(), json!(used_native));
            obj.insert("belt_free_path".into(), json!(belt_free_path));
            obj.insert("waypoints".into(), json!(total_waypoints));
            if legs_planned > 1 {
                obj.insert("legs".into(), json!(legs_planned));
            }
        }
        return Ok(res);
    }

    // 3. Poll progress + bounded side-step wall-following (max ±90°, NEVER backwards!) / native replan
    //    if a dynamic obstacle blocks the route, plus segment closest-approach, combat-damage abort, and stuck watchdog.
    let steer_pattern: [i64; 5] = [0, 2, 4, -2, -4];
    let mut steer_idx: usize = 0;
    let mut steer_hold: usize = 0;
    let mut stuck_ticks: usize = 0;
    let mut replans: usize = 0;
    let mut best_dist = f64::MAX;
    let mut prev_pos: Option<(f64, f64)> = res
        .pointer("/position/x")
        .and_then(Value::as_f64)
        .zip(res.pointer("/position/y").and_then(Value::as_f64));
    let mut progress_anchor_pos = prev_pos;
    let mut progress_anchor_time = Instant::now();

    loop {
        let t_poll = Instant::now();
        let mut poll_args = Map::new();
        poll_args.insert("action".into(), json!("walk_poll"));
        poll_args.insert("agent_id".into(), json!(agent_id));
        // Always send steer_offset explicitly (including 0) so Lua can never keep a stale wall-slide angle latched!
        poll_args.insert("steer_offset".into(), json!(steer_pattern[steer_idx]));
        let mut poll = svc.snip("ai_agent", poll_args, None).await?;
        let rcon_ms = t_poll.elapsed().as_millis() as f64;

        let arrived = poll.get("arrived").and_then(Value::as_bool).unwrap_or(false);
        let active = poll.get("active").and_then(Value::as_bool).unwrap_or(false);
        if arrived {
            if let Some(obj) = poll.as_object_mut() {
                obj.insert("native_pathfinder".into(), json!(used_native));
                obj.insert("belt_free_path".into(), json!(belt_free_path));
                obj.insert("waypoints".into(), json!(total_waypoints));
                if legs_planned > 1 {
                    obj.insert("legs".into(), json!(legs_planned));
                }
            }
            return Ok(poll);
        }

        if !active
            && let Some(ab_reason) = poll.get("aborted_reason").and_then(Value::as_str).map(ToOwned::to_owned)
        {
            if ab_reason != "timed_out" {
                let hint = match ab_reason.as_str() {
                    "took_damage" => "AI Engineer took combat damage while walking; aborted immediately to avoid walking deeper into enemies.".to_owned(),
                    "enemy_proximity_brake" => "AI Engineer approached within danger range of a charted enemy nest/worm/unit while walking; aborted immediately. Walk to `retreat_position` or safer base waypoints, or pass avoid_enemy_detour=false for intentional combat.".to_owned(),
                    "off_course_brake" => "AI Engineer drifted too far off the start-to-goal corridor; aborted by safety brake. Pass corridor `waypoints: [{x, y}, ...]` in ONE ai_walk_to call to route smoothly around obstacles.".to_owned(),
                    "diverging_from_target" => "AI Engineer was moving away from the destination; aborted immediately by divergence safety brake. Re-plan via clear land `waypoints` around obstacles/lakes.".to_owned(),
                    "stuck_blocked" => blocker_hint(poll.get("blocking_entities")),
                    _ => format!("Walk aborted: {ab_reason}"),
                };
                if let Some(obj) = poll.as_object_mut() {
                    obj.insert("ok".into(), json!(false));
                    obj.insert("reason".into(), json!(ab_reason));
                    obj.insert("hint".into(), json!(hint));
                    obj.insert("native_pathfinder".into(), json!(used_native));
                    obj.insert("waypoints".into(), json!(total_waypoints));
                }
                return Ok(poll);
            }
        }

        let cur_pos = poll
            .pointer("/position/x")
            .and_then(Value::as_f64)
            .zip(poll.pointer("/position/y").and_then(Value::as_f64));
        let cur_dist = poll
            .get("distance")
            .and_then(Value::as_f64)
            .unwrap_or(f64::MAX);

        if let (Some((ax, ay)), Some((px, py))) = (progress_anchor_pos, cur_pos) {
            let net_moved = ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
            if net_moved >= 0.85 {
                progress_anchor_pos = Some((px, py));
                progress_anchor_time = Instant::now();
            } else if replans >= 1 && progress_anchor_time.elapsed() >= Duration::from_millis(4500) {
                let mut stop_args = Map::new();
                stop_args.insert("action".into(), json!("walk_stop"));
                stop_args.insert("agent_id".into(), json!(agent_id));
                stop_args.insert("inspect_blockers".into(), json!(true));
                stop_args.insert("x".into(), json!(tx));
                stop_args.insert("y".into(), json!(ty));
                let stopped = svc.snip("ai_agent", stop_args, None).await.unwrap_or(json!({}));
                let blockers = stopped.get("blocking_entities").cloned();
                let hint = blocker_hint(blockers.as_ref());
                return Ok(json!({
                    "ok": false,
                    "active": false,
                    "arrived": false,
                    "reason": "stuck_blocked",
                    "position": { "x": px, "y": py },
                    "distance": (cur_dist * 100.0).round() / 100.0,
                    "blocking_entities": blockers,
                    "hint": hint,
                    "native_pathfinder": used_native,
                    "waypoints": total_waypoints,
                }));
            }
        } else if cur_pos.is_some() {
            progress_anchor_pos = cur_pos;
            progress_anchor_time = Instant::now();
        }

        let on_belt_now = poll.get("on_belt").and_then(Value::as_bool).unwrap_or(false);
        let stepping_off_belt = poll.get("stepping_off_belt").and_then(Value::as_bool).unwrap_or(false);
        if let (Some((ox, oy)), Some((px, py))) = (prev_pos, cur_pos) {
            // Segment closest-approach guard: if character crossed within stop_dist between polls, stop immediately
            // (never cut short while stepping off a belt onto solid ground!)
            let seg_dist = point_to_segment_dist(tx, ty, ox, oy, px, py);
            if !stepping_off_belt && !(step_off_belt && on_belt_now) && seg_dist <= stop_dist.max(1.2) {
                let mut stop_args = Map::new();
                stop_args.insert("action".into(), json!("walk_stop"));
                stop_args.insert("agent_id".into(), json!(agent_id));
                let stopped = svc.snip("ai_agent", stop_args, None).await.unwrap_or(json!({}));
                let mut out = json!({
                    "arrived": true,
                    "position": { "x": px, "y": py },
                    "distance": (seg_dist * 100.0).round() / 100.0,
                    "native_pathfinder": used_native,
                    "belt_free_path": belt_free_path,
                    "waypoints": total_waypoints,
                });
                if let Some(obj) = out.as_object_mut() {
                    for k in ["walk_distance_tiles", "est_walk_secs", "actual_walk_secs", "run_speed_tiles_per_sec", "commute"] {
                        if let Some(v) = stopped.get(k) && !v.is_null() {
                            obj.insert(k.into(), v.clone());
                        }
                    }
                }
                return Ok(out);
            }

            let moved = ((px - ox).powi(2) + (py - oy).powi(2)).sqrt();
            if cur_dist + 1.5 < best_dist {
                best_dist = cur_dist;
                if steer_idx > 0 && steer_hold == 0 {
                    steer_idx = 0;
                }
            }
            if moved < 0.14 {
                stuck_ticks += 1;
                if stuck_ticks >= 2 && replans < 2 {
                    replans += 1;
                    stuck_ticks = 0;
                    if let Some(fresh) = request_native_path_ex(svc, agent_id, tx, ty, stop_dist.max(1.2), avoid_belts, true).await {
                        if let Some(rej) = fresh.safety_rejection(max_detour_ratio, avoid_enemy_detour) {
                            let mut stop_args = Map::new();
                            stop_args.insert("action".into(), json!("walk_stop"));
                            stop_args.insert("agent_id".into(), json!(agent_id));
                            let _ = svc.snip("ai_agent", stop_args, None).await;
                            return Ok(rej);
                        }
                        let fw: Vec<Value> = fresh.waypoints.iter().map(|(x, y)| json!({ "x": x, "y": y })).collect();
                        let rem_secs = deadline.saturating_duration_since(Instant::now()).as_secs_f64().max(1.0);
                        let mut re_args = Map::new();
                        re_args.insert("action".into(), json!("walk_start"));
                        re_args.insert("agent_id".into(), json!(agent_id));
                        re_args.insert("x".into(), json!(tx));
                        re_args.insert("y".into(), json!(ty));
                        re_args.insert("stop_distance".into(), json!(stop_dist));
                        re_args.insert("timeout_secs".into(), json!(rem_secs));
                        re_args.insert("abort_on_damage".into(), json!(abort_on_damage));
                        re_args.insert("avoid_enemy_detour".into(), json!(avoid_enemy_detour));
                        re_args.insert("avoid_belts".into(), json!(avoid_belts));
                        re_args.insert("step_off_belt".into(), json!(step_off_belt));
                        re_args.insert("tight_wps".into(), json!(fresh.belt_free));
                        if max_detour_ratio <= 0.0 {
                            re_args.insert("max_excursion".into(), json!(0.0));
                        }
                        re_args.insert("waypoints".into(), Value::Array(fw));
                        let _ = svc.snip("ai_agent", re_args, None).await;
                        steer_idx = 0;
                        steer_hold = 0;
                        prev_pos = cur_pos;
                        continue;
                    }
                }
                if stuck_ticks >= 2 {
                    steer_idx = (steer_idx + 1) % steer_pattern.len();
                    steer_hold = 4;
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
        prev_pos = cur_pos;

        if !active || Instant::now() >= deadline {
            let timed_out = Instant::now() >= deadline;
            let mut stop_args = Map::new();
            stop_args.insert("action".into(), json!("walk_stop"));
            stop_args.insert("agent_id".into(), json!(agent_id));
            stop_args.insert("inspect_blockers".into(), json!(true));
            stop_args.insert("x".into(), json!(tx));
            stop_args.insert("y".into(), json!(ty));
            let stopped = svc.snip("ai_agent", stop_args, None).await.unwrap_or(json!({}));
            let blockers = stopped.get("blocking_entities").cloned();
            let has_blockers = blockers.as_ref().and_then(Value::as_array).is_some_and(|a| !a.is_empty());
            let reason = poll
                .get("aborted_reason")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| {
                    if has_blockers && stuck_ticks > 0 {
                        "blocked_by".into()
                    } else if timed_out {
                        "timeout".into()
                    } else {
                        "stalled".into()
                    }
                });
            let hint = if has_blockers {
                blocker_hint(blockers.as_ref())
            } else if reason == "timeout" {
                format!("Walk timed out {:.1} tiles short — re-issue ai_walk_to or increase timeout_secs", cur_dist)
            } else {
                format!("Walk stopped early ({reason}) {:.1} tiles short", cur_dist)
            };
            if let Some(obj) = poll.as_object_mut() {
                obj.insert("timed_out".into(), json!(timed_out));
                obj.insert("reason".into(), json!(reason));
                if has_blockers {
                    obj.insert("blocking_entities".into(), blockers.unwrap_or(Value::Null));
                }
                obj.insert("hint".into(), json!(hint));
                obj.insert("native_pathfinder".into(), json!(used_native));
                obj.insert("waypoints".into(), json!(total_waypoints));
            }
            return Ok(poll);
        }

        // Adaptive sleep: short cadence when close to target, calm 180ms poll when far (60-Hz pilot steers in-game)
        let sleep_ms = if cur_dist < stop_dist + 5.0 {
            let eta_ms = ((cur_dist - stop_dist).max(0.0) / 9.0) * 1000.0;
            (eta_ms - rcon_ms * 0.5).clamp(30.0, 90.0) as u64
        } else {
            180
        };
        tokio::time::sleep(Duration::from_millis(sleep_ms)).await;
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
    let agent_id = str_opt(&args, "agent_id")
        .unwrap_or(&svc.default_agent_id)
        .to_owned();
    let val = match name {
        "ai_spawn" => {
            let dismiss = bool_or(&args, "dismiss", false);
            args.insert(
                "action".into(),
                json!(if dismiss { "dismiss" } else { "spawn" }),
            );
            args.insert("agent_id".into(), json!(agent_id));
            let res = svc.snip("ai_agent", args, None).await?;
            svc.ai_agent_active.store(!dismiss, Ordering::Relaxed);
            res
        }
        "ai_status" => {
            args.insert("agent_id".into(), json!(agent_id));
            let res = svc.snip("ai_status", args, None).await?;
            if let Some(act) = res.get("active").and_then(Value::as_bool) {
                svc.ai_agent_active.store(act, Ordering::Relaxed);
            }
            res
        }
        "ai_hud" => {
            // Preserve optional high-level mission fields for livestream Mission Board telemetry
            let mission = args
                .remove("mission")
                .or_else(|| args.remove("objective"))
                .and_then(|v| v.as_str().map(ToOwned::to_owned));
            let mission_category = args
                .remove("category")
                .and_then(|v| v.as_str().map(ToOwned::to_owned));
            let mission_status = args
                .remove("mission_status")
                .and_then(|v| v.as_str().map(ToOwned::to_owned));
            let mission_progress = args.remove("progress").and_then(|v| v.as_f64());
            let mission_detail = args
                .remove("detail")
                .and_then(|v| v.as_str().map(ToOwned::to_owned));
            let mission_tasks = args.remove("tasks");
            // If controller set `mission` without `text`, mirror short caption onto overhead HUD too
            if !args.contains_key("text")
                && let Some(ref m) = mission
            {
                args.insert("text".into(), json!(m));
            }
            args.insert("action".into(), json!("hud"));
            args.insert("agent_id".into(), json!(agent_id));
            args.entry("state").or_insert_with(|| json!("thinking"));
            let mut res = svc.snip("ai_agent", args, None).await?;
            if let Some(act) = res.get("active").and_then(Value::as_bool) {
                svc.ai_agent_active.store(act, Ordering::Relaxed);
            }
            if let Some(obj) = res.as_object_mut() {
                if let Some(m) = mission {
                    obj.insert("mission".into(), json!(m));
                }
                if let Some(c) = mission_category {
                    obj.insert("category".into(), json!(c));
                }
                if let Some(s) = mission_status {
                    obj.insert("mission_status".into(), json!(s));
                }
                if let Some(p) = mission_progress {
                    obj.insert("progress".into(), json!(p));
                }
                if let Some(d) = mission_detail {
                    obj.insert("detail".into(), json!(d));
                }
                if let Some(t) = mission_tasks {
                    obj.insert("tasks".into(), t);
                }
            }
            res
        }
        "ai_camera" => {
            args.insert("action".into(), json!("camera"));
            args.insert("agent_id".into(), json!(agent_id));
            svc.snip("ai_agent", args, None).await?
        }
        "ai_walk_to" => {
            let mut legs: Vec<(f64, f64)> = Vec::new();
            if let Some(arr) = args.get("waypoints").and_then(Value::as_array) {
                if arr.len() > 16 {
                    return Err(Error::Tool("ai_walk_to supports at most 16 waypoints".into()));
                }
                for wp in arr {
                    let wx = wp.get("x").and_then(Value::as_f64)
                        .or_else(|| wp.get(0).and_then(Value::as_f64))
                        .ok_or_else(|| Error::Tool("each waypoint requires numeric x and y".into()))?;
                    let wy = wp.get("y").and_then(Value::as_f64)
                        .or_else(|| wp.get(1).and_then(Value::as_f64))
                        .ok_or_else(|| Error::Tool("each waypoint requires numeric x and y".into()))?;
                    legs.push((wx, wy));
                }
            }
            if let (Some(tx), Some(ty)) = (
                args.get("x").and_then(Value::as_f64),
                args.get("y").and_then(Value::as_f64),
            ) {
                let dup_last = legs
                    .last()
                    .is_some_and(|&(lx, ly)| ((lx - tx).powi(2) + (ly - ty).powi(2)).sqrt() < 0.25);
                if !dup_last {
                    legs.push((tx, ty));
                }
            }
            if legs.is_empty() {
                return Err(Error::Tool("ai_walk_to requires numeric x and y (or non-empty waypoints)".into()));
            }
            let &(tx, ty) = legs.last().unwrap();
            let stop_dist = f64_or(&args, "stop_distance", 1.5).max(0.4);
            let explicit_timeout = args.get("timeout_secs").and_then(Value::as_f64);
            let timeout_arg = explicit_timeout.map(|t| t.clamp(1.0, 120.0)).unwrap_or(0.0);
            let max_detour_ratio = f64_or(&args, "max_detour_ratio", 4.0);
            let avoid_enemy_detour = bool_or(&args, "avoid_enemy_detour", true);
            let avoid_belts = bool_or(&args, "avoid_belts", false);
            let step_off_belt = bool_or(&args, "step_off_belt", true);
            let abort_on_damage = bool_or(&args, "abort_on_damage", true);
            let wait = bool_or(&args, "wait", true);
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            svc.ai_agent_active.store(true, Ordering::Relaxed);
            if !wait {
                // Non-blocking background walk: request native A* path (or stitched multi-leg polyline), launch 60-Hz in-game pilot, return immediately!
                let plan = match plan_legs_native(
                    svc,
                    &agent_id,
                    &legs,
                    stop_dist,
                    max_detour_ratio,
                    avoid_enemy_detour,
                    avoid_belts,
                )
                .await
                {
                    Ok(p) => p,
                    Err(rej) => return Ok(ToolOutput::Json(rej)),
                };
                let belt_free_path = plan.belt_free;
                let planned_path_len = plan.path_length;
                let used_native = plan.used_native;
                let legs_planned = plan.legs_planned;
                let bg_timeout = explicit_timeout
                    .map(|t| t.clamp(1.0, 120.0))
                    .unwrap_or_else(|| (planned_path_len / 7.5 + 10.0).clamp(20.0, 90.0));
                let mut waypoints = plan.waypoints;
                let total_waypoints = waypoints.len();
                if waypoints.is_empty() {
                    waypoints.push((tx, ty));
                }
                let wp_json: Vec<Value> = waypoints.iter().map(|(x, y)| json!({ "x": x, "y": y })).collect();
                let mut start_args = Map::new();
                start_args.insert("action".into(), json!("walk_start"));
                start_args.insert("agent_id".into(), json!(agent_id));
                start_args.insert("x".into(), json!(tx));
                start_args.insert("y".into(), json!(ty));
                start_args.insert("stop_distance".into(), json!(stop_dist));
                start_args.insert("timeout_secs".into(), json!(bg_timeout));
                start_args.insert("abort_on_damage".into(), json!(abort_on_damage));
                start_args.insert("avoid_enemy_detour".into(), json!(avoid_enemy_detour));
                start_args.insert("avoid_belts".into(), json!(avoid_belts));
                start_args.insert("step_off_belt".into(), json!(step_off_belt));
                start_args.insert("used_native".into(), json!(used_native));
                start_args.insert("tight_wps".into(), json!(belt_free_path));
                if planned_path_len > 0.0 {
                    start_args.insert("path_length".into(), json!(planned_path_len));
                }
                if max_detour_ratio <= 0.0 {
                    start_args.insert("max_excursion".into(), json!(0.0));
                } else if legs_planned > 1 {
                    start_args.insert("max_excursion".into(), json!((planned_path_len * 1.6 + 60.0).max(90.0)));
                }
                start_args.insert("waypoints".into(), Value::Array(wp_json));
                start_args.insert("show_marker".into(), json!(true));
                if let Some(ref h) = hud_note {
                    start_args.insert("hud".into(), json!(h));
                }
                let mut res = svc.snip("ai_agent", start_args, None).await?;
                if res.get("ok").and_then(Value::as_bool) == Some(false) {
                    if let Some(obj) = res.as_object_mut() {
                        obj.insert("native_pathfinder".into(), json!(used_native));
                        obj.insert("belt_free_path".into(), json!(belt_free_path));
                        obj.insert("waypoints".into(), json!(total_waypoints));
                    }
                    return Ok(ToolOutput::Json(res));
                }
                let est_secs = res.get("est_walk_secs").and_then(Value::as_f64).unwrap_or(0.0);
                let walk_tiles = res.get("walk_distance_tiles").and_then(Value::as_f64).unwrap_or(0.0);
                let run_tps = res.get("run_speed_tiles_per_sec").and_then(Value::as_f64).unwrap_or(9.0);
                let already_arrived = res.get("arrived").and_then(Value::as_bool).unwrap_or(false);
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("started".into(), json!(true));
                    obj.insert("background".into(), json!(true));
                    obj.insert("walking".into(), json!(!already_arrived));
                    obj.insert("status".into(), json!(if already_arrived { "arrived" } else { "walking" }));
                    obj.insert("target".into(), json!({ "x": tx, "y": ty }));
                    obj.insert("native_pathfinder".into(), json!(used_native));
                    obj.insert("belt_free_path".into(), json!(belt_free_path));
                    obj.insert("waypoints".into(), json!(total_waypoints));
                    if legs_planned > 1 {
                        obj.insert("legs".into(), json!(legs_planned));
                    }
                    if est_secs >= 3.0 {
                        obj.insert(
                            "transit_tip".into(),
                            json!(format!(
                                "Estimated ~{est_secs:.1}s walk ({walk_tiles:.0} tiles @ {run_tps:.1} tiles/s) — queue ai_craft(wait=false) or plan/inspect next build while en route, and batch nearby work so you don't walk back!"
                            )),
                        );
                    }
                }
                res
            } else {
                walk_loop_legs(
                    svc,
                    &agent_id,
                    &legs,
                    stop_dist,
                    timeout_arg,
                    hud_note.as_deref(),
                    max_detour_ratio,
                    avoid_enemy_detour,
                    abort_on_damage,
                    avoid_belts,
                    step_off_belt,
                )
                .await?
            }
        }
        "ai_mine" => {
            let is_batch = args.get("targets").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
                || args.get("area").is_some();
            if is_batch {
                let auto_walk = bool_or(&args, "auto_walk", true);
                let total_timeout = f64_or(&args, "timeout_secs", 45.0).clamp(5.0, 90.0);
                let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
                svc.ai_agent_active.store(true, Ordering::Relaxed);

                let mut plan_args = args.clone();
                plan_args.insert("action".into(), json!("mine_batch_plan"));
                plan_args.insert("agent_id".into(), json!(agent_id.clone()));
                let plan = svc.snip("ai_agent", plan_args, None).await?;
                if plan.get("ok").and_then(Value::as_bool) != Some(true) {
                    return Ok(ToolOutput::Json(plan));
                }
                let planned = plan
                    .get("targets")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let planned_count = planned.len();
                let mut mined_count: usize = 0;
                let mut failed: Vec<Value> = Vec::new();
                let mut agg_gained: BTreeMap<String, i64> = BTreeMap::new();
                let mut total_gained: i64 = 0;
                let mut last_pos = plan.get("agent_position").cloned().unwrap_or(Value::Null);
                let mut last_inv = Value::Null;
                let mut stopped_reason: Option<String> = None;
                let batch_deadline = Instant::now() + Duration::from_secs_f64(total_timeout);

                for tgt in &planned {
                    if Instant::now() >= batch_deadline {
                        stopped_reason = Some("timeout".into());
                        break;
                    }
                    let mut s_args = Map::new();
                    s_args.insert("action".into(), json!("mine_start"));
                    s_args.insert("agent_id".into(), json!(agent_id.clone()));
                    s_args.insert("exact".into(), json!(true));
                    s_args.insert("_count_explicit".into(), json!(false));
                    if let Some(un) = tgt.get("unit_number").and_then(Value::as_u64) {
                        s_args.insert("unit_number".into(), json!(un));
                    }
                    if let Some(x) = tgt.get("x").and_then(Value::as_f64) {
                        s_args.insert("x".into(), json!(x));
                    }
                    if let Some(y) = tgt.get("y").and_then(Value::as_f64) {
                        s_args.insert("y".into(), json!(y));
                    }
                    if let Some(nm) = tgt.get("name").and_then(Value::as_str) {
                        s_args.insert("name".into(), json!(nm));
                    }
                    if let Some(ref h) = hud_note {
                        s_args.insert("hud".into(), json!(h));
                    }
                    let mut start = svc.snip("ai_agent", s_args.clone(), None).await?;
                    if start.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                        if let (Some(tx), Some(ty)) = (
                            start.pointer("/target_position/x").and_then(Value::as_f64),
                            start.pointer("/target_position/y").and_then(Value::as_f64),
                        ) {
                            let rem = batch_deadline
                                .saturating_duration_since(Instant::now())
                                .as_secs_f64()
                                .clamp(2.0, 25.0);
                            let wres = walk_loop(svc, &agent_id, tx, ty, 3.0, rem, hud_note.as_deref()).await?;
                            if let Some(pos) = wres.get("position") {
                                last_pos = pos.clone();
                            }
                            if walk_safety_abort(&wres).is_some() {
                                stopped_reason = wres.get("reason").and_then(Value::as_str).map(ToOwned::to_owned);
                                failed.push(json!({"target": tgt, "walk_abort": wres}));
                                break;
                            }
                            start = svc.snip("ai_agent", s_args, None).await?;
                        }
                    }
                    if start.get("ok").and_then(Value::as_bool) != Some(true) {
                        failed.push(json!({"target": tgt, "reason": start.get("reason")}));
                        continue;
                    }
                    let t_un = start.get("target_unit_number").and_then(Value::as_u64);
                    let t_nm = start.get("target_name").and_then(Value::as_str).map(ToOwned::to_owned);
                    let tx = start.pointer("/target_position/x").and_then(Value::as_f64);
                    let ty = start.pointer("/target_position/y").and_then(Value::as_f64);
                    let before_inv = start.get("inventory").cloned().unwrap_or(json!({}));
                    let before_total = sum_inventory_counts(&before_inv);
                    let item_deadline = (Instant::now() + Duration::from_secs(6)).min(batch_deadline);
                    let mut cur_inv = before_inv.clone();
                    loop {
                        tokio::time::sleep(Duration::from_millis(140)).await;
                        let mut p_args = Map::new();
                        p_args.insert("action".into(), json!("mine_poll"));
                        p_args.insert("agent_id".into(), json!(agent_id.clone()));
                        p_args.insert("single_entity".into(), json!(true));
                        if let Some(un) = t_un {
                            p_args.insert("unit_number".into(), json!(un));
                        }
                        if let Some(x) = tx {
                            p_args.insert("x".into(), json!(x));
                        }
                        if let Some(y) = ty {
                            p_args.insert("y".into(), json!(y));
                        }
                        if let Some(ref nm) = t_nm {
                            p_args.insert("target_name".into(), json!(nm));
                        }
                        let poll = svc.snip("ai_agent", p_args, None).await?;
                        cur_inv = poll.get("inventory").cloned().unwrap_or(cur_inv);
                        let still_mining = poll.get("mining").and_then(Value::as_bool).unwrap_or(false);
                        let single_done = poll.get("single_entity_done").and_then(Value::as_bool).unwrap_or(false);
                        if poll.get("interrupted_reason").is_some() || single_done || !still_mining || Instant::now() >= item_deadline {
                            break;
                        }
                    }
                    let mut st_args = Map::new();
                    st_args.insert("action".into(), json!("mine_stop"));
                    st_args.insert("agent_id".into(), json!(agent_id.clone()));
                    st_args.insert("single_entity".into(), json!(true));
                    if let Some(un) = t_un {
                        st_args.insert("unit_number".into(), json!(un));
                    }
                    if let Some(x) = tx {
                        st_args.insert("x".into(), json!(x));
                    }
                    if let Some(y) = ty {
                        st_args.insert("y".into(), json!(y));
                    }
                    if let Some(ref nm) = t_nm {
                        st_args.insert("target_name".into(), json!(nm));
                    }
                    let stopped = svc.snip("ai_agent", st_args, None).await?;
                    if let Some(pos) = stopped.get("position") {
                        last_pos = pos.clone();
                    }
                    let final_inv = stopped.get("inventory").cloned().unwrap_or(cur_inv);
                    if let Some(fm) = final_inv.as_object() {
                        let bm = before_inv.as_object();
                        for (k, v) in fm {
                            let after = v.as_i64().unwrap_or(0);
                            let before = bm.and_then(|m| m.get(k)).and_then(Value::as_i64).unwrap_or(0);
                            if after > before {
                                *agg_gained.entry(k.clone()).or_insert(0) += after - before;
                            }
                        }
                    }
                    total_gained += (sum_inventory_counts(&final_inv) - before_total).max(0);
                    last_inv = final_inv;
                    if stopped.get("target_removed").and_then(Value::as_bool) == Some(true) {
                        mined_count += 1;
                    } else if stopped.get("free_slots").and_then(Value::as_u64) == Some(0) {
                        stopped_reason = Some("backpack_full".into());
                        failed.push(json!({"target": tgt, "reason": "backpack_full"}));
                        break;
                    } else {
                        failed.push(json!({"target": tgt, "reason": "not_removed"}));
                    }
                }
                let mut out = json!({
                    "ok": mined_count > 0 || planned_count == 0,
                    "batch": true,
                    "planned_count": planned_count,
                    "total_found": plan.get("total_found"),
                    "truncated": plan.get("truncated"),
                    "mined_count": mined_count,
                    "failed_count": failed.len(),
                    "gained": agg_gained,
                    "total_gained": total_gained,
                    "position": last_pos,
                });
                if let Some(obj) = out.as_object_mut() {
                    if let Some(sr) = stopped_reason {
                        obj.insert("stopped_reason".into(), json!(sr));
                    }
                    if !failed.is_empty() {
                        obj.insert("failed".into(), Value::Array(failed));
                    }
                    if !last_inv.is_null() {
                        obj.insert("inventory".into(), last_inv);
                    }
                }
                return Ok(ToolOutput::Json(out));
            }
            let count_explicit = args.get("count").is_some();
            let target_count = args
                .get("count")
                .and_then(Value::as_i64)
                .unwrap_or(5)
                .clamp(1, 50);
            let auto_walk = bool_or(&args, "auto_walk", true);
            let wait = bool_or(&args, "wait", true);
            let timeout = f64_or(&args, "timeout_secs", 25.0).clamp(2.0, 60.0);
            svc.ai_agent_active.store(true, Ordering::Relaxed);

            if !wait {
                // Non-blocking background walk+mine driven completely inside Factorio on_tick!
                let mut bg_args = args.clone();
                bg_args.insert("action".into(), json!("mine_bg"));
                bg_args.insert("agent_id".into(), json!(agent_id.clone()));
                bg_args.insert("count".into(), json!(target_count));
                bg_args.insert("_count_explicit".into(), json!(count_explicit));
                bg_args.insert("timeout_secs".into(), json!(timeout));
                if auto_walk
                    && let (Some(tx), Some(ty)) = (
                        args.get("x").and_then(Value::as_f64),
                        args.get("y").and_then(Value::as_f64),
                    )
                    && let Some(np) = request_native_path(svc, &agent_id, tx, ty, 2.0, false).await
                {
                    if let Some(rej) = np.safety_rejection(4.0, true) {
                        return Ok(ToolOutput::Json(rej));
                    }
                    let wp_json: Vec<Value> = np.waypoints.iter().map(|(x, y)| json!({ "x": x, "y": y })).collect();
                    bg_args.insert("waypoints".into(), Value::Array(wp_json));
                }
                svc.snip("ai_agent", bg_args, None).await?
            } else {
                let mut start_args = args.clone();
                start_args.insert("action".into(), json!("mine_start"));
                start_args.insert("agent_id".into(), json!(agent_id.clone()));
                start_args.insert("_count_explicit".into(), json!(count_explicit));
                let mut start = svc.snip("ai_agent", start_args.clone(), None).await?;

                // If out of reach and auto_walk is enabled, physically walk into reach first!
                let mut walk_failure: Option<Value> = None;
                if start.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                    if let (Some(tx), Some(ty)) = (
                        start.pointer("/target_position/x").and_then(Value::as_f64),
                        start.pointer("/target_position/y").and_then(Value::as_f64),
                    ) {
                        let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
                        let wres = walk_loop(svc, &agent_id, tx, ty, 2.0, timeout * 0.6, hud_note.as_deref()).await?;
                        if wres.get("ok").and_then(Value::as_bool) == Some(false)
                            || wres.get("timed_out").and_then(Value::as_bool) == Some(true)
                        {
                            walk_failure = Some(wres);
                        }
                        start = svc.snip("ai_agent", start_args, None).await?;
                    }
                }
                if start.get("ok").and_then(Value::as_bool) != Some(true) {
                    if let Some(wf) = walk_failure
                        && let Some(obj) = start.as_object_mut()
                    {
                        obj.insert("walk_failure".into(), wf);
                    }
                    return Ok(ToolOutput::Json(start));
                }

                let target_name = start
                    .get("target_name")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                let target_unit_number = start.get("target_unit_number").and_then(Value::as_u64);
                let single_entity = start
                    .get("single_entity")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let effective_target_count = if single_entity { 1 } else { target_count };
                let tx = start.pointer("/target_position/x").and_then(Value::as_f64);
                let ty = start.pointer("/target_position/y").and_then(Value::as_f64);
                let search_radius = args.get("radius").and_then(Value::as_f64);
                let before_inv = start.get("inventory").cloned().unwrap_or(json!({}));
                let before_total = sum_inventory_counts(&before_inv);
                let deadline = Instant::now() + Duration::from_secs_f64(timeout);
                let mut last_inv = before_inv.clone();
                let mut timed_out = false;
                let mut interrupted_reason: Option<String> = None;
                let mut interrupted_dist: Option<f64> = None;

                loop {
                    tokio::time::sleep(Duration::from_millis(220)).await;
                    let mut poll_args = Map::new();
                    poll_args.insert("action".into(), json!("mine_poll"));
                    poll_args.insert("agent_id".into(), json!(agent_id.clone()));
                    if single_entity {
                        poll_args.insert("single_entity".into(), json!(true));
                        if let Some(un) = target_unit_number {
                            poll_args.insert("unit_number".into(), json!(un));
                        }
                    }
                    if let Some(x) = tx {
                        poll_args.insert("x".into(), json!(x));
                    }
                    if let Some(y) = ty {
                        poll_args.insert("y".into(), json!(y));
                    }
                    if let Some(ref tn) = target_name {
                        poll_args.insert("target_name".into(), json!(tn));
                    }
                    if let Some(r) = search_radius {
                        poll_args.insert("radius".into(), json!(r));
                    }
                    let poll = svc.snip("ai_agent", poll_args, None).await?;
                    last_inv = poll.get("inventory").cloned().unwrap_or(last_inv);
                    let gained = sum_inventory_counts(&last_inv) - before_total;
                    let still_mining = poll.get("mining").and_then(Value::as_bool).unwrap_or(false);
                    let single_done = poll.get("single_entity_done").and_then(Value::as_bool).unwrap_or(false);
                    if let Some(ir) = poll.get("interrupted_reason").and_then(Value::as_str) {
                        interrupted_reason = Some(ir.to_owned());
                        interrupted_dist = poll.get("distance").and_then(Value::as_f64);
                        break;
                    }
                    if single_done || (!single_entity && gained >= effective_target_count) || !still_mining {
                        break;
                    }
                    if Instant::now() >= deadline {
                        timed_out = true;
                        break;
                    }
                }

                let gained_est = (sum_inventory_counts(&last_inv) - before_total).max(0);
                let mut stop_args = Map::new();
                stop_args.insert("action".into(), json!("mine_stop"));
                stop_args.insert("agent_id".into(), json!(agent_id));
                stop_args.insert("single_entity".into(), json!(single_entity));
                if let Some(un) = target_unit_number {
                    stop_args.insert("unit_number".into(), json!(un));
                }
                if let Some(x) = tx {
                    stop_args.insert("x".into(), json!(x));
                }
                if let Some(y) = ty {
                    stop_args.insert("y".into(), json!(y));
                }
                if let Some(ref tn) = target_name {
                    stop_args.insert("target_name".into(), json!(tn));
                    stop_args.insert("gained".into(), json!(gained_est));
                }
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
                let total_gained = sum_inventory_counts(&final_inv) - before_total;
                let target_removed = stopped.get("target_removed").and_then(Value::as_bool);
                let free_slots = stopped.get("free_slots").and_then(Value::as_u64);
                let mined_ok = if single_entity {
                    target_removed == Some(true)
                } else {
                    total_gained > 0 || target_removed == Some(true)
                };
                let mut out = json!({
                    "ok": mined_ok,
                    "target": target_name,
                    "target_unit_number": target_unit_number,
                    "single_entity": single_entity,
                    "target_removed": target_removed,
                    "gained": delta,
                    "total_gained": total_gained,
                    "position": stopped.get("position"),
                    "inventory": final_inv,
                });
                if !mined_ok
                    && let Some(obj) = out.as_object_mut()
                {
                    let reason = if let Some(ref ir) = interrupted_reason {
                        ir.as_str()
                    } else if timed_out {
                        "timed_out"
                    } else if free_slots == Some(0) {
                        "backpack_full"
                    } else {
                        "nothing_mined"
                    };
                    obj.insert("reason".into(), json!(reason));
                    if timed_out {
                        obj.insert("timed_out".into(), json!(true));
                    }
                    if let Some(d) = interrupted_dist {
                        obj.insert("distance".into(), json!(d));
                    }
                    let hint = match reason {
                        "interrupted_by_walk" | "interrupted_out_of_reach" => {
                            "Mining was interrupted because the AI Engineer moved away or out of reach (check if another concurrent controller/daemon issued ai_walk_to)."
                        }
                        "backpack_full" => {
                            "AI Engineer backpack has 0 empty slots; deposit items into a chest with ai_transfer before mining."
                        }
                        "timed_out" => {
                            "Mining timed out before target was removed; ensure the character stays in reach and increase timeout_secs if mining a slow obstacle."
                        }
                        _ => {
                            "Target entity was not removed and 0 items were harvested; verify reach, backpack space, and that no other controller interrupted mining."
                        }
                    };
                    obj.insert("hint".into(), json!(hint));
                } else if target_removed == Some(true)
                    && total_gained == 0
                    && let Some(obj) = out.as_object_mut()
                {
                    obj.insert(
                        "note".into(),
                        json!("Target entity was removed (yielded 0 items, e.g. crash-site wreck or remnant)."),
                    );
                }
                if mined_ok
                    && let Some(dang) = stopped.get("dangling_inserters").filter(|v| v.as_array().is_some_and(|a| !a.is_empty()))
                    && let Some(obj) = out.as_object_mut()
                {
                    let n = dang.as_array().map(|a| a.len()).unwrap_or(0);
                    obj.insert("dangling_inserters".into(), dang.clone());
                    obj.insert(
                        "dangling_inserters_hint".into(),
                        json!(format!(
                            "{n} adjacent inserter(s) are now dangling after removing this entity; pick them up with ai_mine(unit_number=...) if no longer needed."
                        )),
                    );
                }
                out
            }
        }
        "ai_wait" => {
            let watch_items: Vec<String> = args
                .get("watch_items")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let watch_entities: Vec<u64> = args
                .get("watch_entities")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(Value::as_u64).collect())
                .unwrap_or_default();
            let until_events: Vec<String> = args
                .get("until_events")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                        .collect()
                })
                .unwrap_or_default();

            if !until_events.is_empty() && watch_items.is_empty() && watch_entities.is_empty() {
                let default_t = if args.get("timeout_secs").is_some() { 25.0 } else { 20.0 };
                let timeout = f64_or(&args, "timeout_secs", default_t).clamp(1.0, 60.0);
                let t0 = Instant::now();
                let deadline = t0 + Duration::from_secs_f64(timeout);
                let mut probe_args = Map::new();
                probe_args.insert("action".into(), json!("event_probe"));
                probe_args.insert("agent_id".into(), json!(agent_id.clone()));
                probe_args.insert("events".into(), json!(until_events));
                let base = svc.snip("ai_sweeps", probe_args.clone(), None).await?;
                let base_res_count = base.get("researched_count").and_then(Value::as_u64).unwrap_or(0);
                let base_res_name = base.get("current_research").and_then(Value::as_str).map(ToOwned::to_owned);
                let want_res_done = until_events.iter().any(|e| e.eq_ignore_ascii_case("research_done"));

                let mut triggered = Map::new();
                if let Some(ev_obj) = base.get("events").and_then(Value::as_object) {
                    for (k, v) in ev_obj {
                        triggered.insert(k.clone(), v.clone());
                    }
                }
                while triggered.is_empty() && Instant::now() < deadline {
                    tokio::time::sleep(Duration::from_millis(800)).await;
                    let cur = svc.snip("ai_sweeps", probe_args.clone(), None).await?;
                    if let Some(ev_obj) = cur.get("events").and_then(Value::as_object) {
                        for (k, v) in ev_obj {
                            triggered.insert(k.clone(), v.clone());
                        }
                    }
                    if want_res_done {
                        let cur_cnt = cur.get("researched_count").and_then(Value::as_u64).unwrap_or(0);
                        let cur_name = cur.get("current_research").and_then(Value::as_str).map(ToOwned::to_owned);
                        if cur_cnt > base_res_count || (base_res_name.is_some() && cur_name != base_res_name) {
                            triggered.insert(
                                "research_done".into(),
                                json!({
                                    "previous_research": base_res_name,
                                    "current_research": cur_name,
                                    "researched_count": cur_cnt,
                                }),
                            );
                        }
                    }
                }
                let elapsed_round = (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                let woke = !triggered.is_empty();
                json!({
                    "ok": true,
                    "mode": "events",
                    "triggered": woke,
                    "timed_out": !woke,
                    "elapsed_secs": elapsed_round,
                    "events": triggered,
                    "hint": if woke {
                        "Subscribed factory event triggered immediately — handle it now (e.g. ai_maintenance_sweep or ai_research)!"
                    } else {
                        "No subscribed alert fired during wait window — continue executing top optimization_queue tasks."
                    },
                })
            } else if !watch_items.is_empty() || !watch_entities.is_empty() {
                let default_t = if args.get("timeout_secs").is_some() { 25.0 } else { 15.0 };
                let timeout = f64_or(&args, "timeout_secs", default_t).clamp(1.0, 60.0);
                let fail_fast = f64_or(&args, "fail_fast_secs", 3.0).clamp(1.0, 15.0);
                let t0 = Instant::now();
                let deadline = t0 + Duration::from_secs_f64(timeout);

                let make_probe = |include_diag: bool| -> Map<String, Value> {
                    let mut p = Map::new();
                    p.insert("action".into(), json!("verify_probe"));
                    p.insert("agent_id".into(), json!(agent_id.clone()));
                    if !watch_items.is_empty() {
                        p.insert("watch_items".into(), json!(watch_items));
                    }
                    if !watch_entities.is_empty() {
                        p.insert("watch_entities".into(), json!(watch_entities));
                    }
                    if include_diag {
                        p.insert("include_diagnosis".into(), json!(true));
                    }
                    p
                };

                let base = svc.snip("ai_agent", make_probe(false), None).await?;
                let base_items: BTreeMap<String, f64> = base
                    .get("item_totals")
                    .and_then(Value::as_object)
                    .map(|m| {
                        m.iter()
                            .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
                            .collect()
                    })
                    .unwrap_or_default();
                let base_ents: BTreeMap<u64, (i64, f64)> = base
                    .get("entities")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|e| {
                                let u = e.get("unit_number")?.as_u64()?;
                                let pf = e.get("products_finished").and_then(Value::as_i64).unwrap_or(0);
                                let cp = e.get("crafting_progress").and_then(Value::as_f64).unwrap_or(0.0);
                                Some((u, (pf, cp)))
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                let mut last_probe;
                let mut verified = false;
                let mut stalled_immediately = false;
                let mut produced_delta: BTreeMap<String, f64> = BTreeMap::new();

                loop {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let elapsed = t0.elapsed().as_secs_f64();
                    let need_diag = elapsed >= fail_fast || Instant::now() >= deadline;
                    let cur = svc.snip("ai_agent", make_probe(need_diag), None).await?;

                    produced_delta.clear();
                    if let Some(m) = cur.get("item_totals").and_then(Value::as_object) {
                        for (k, v) in m {
                            if let Some(now_v) = v.as_f64() {
                                let prev_v = base_items.get(k).copied().unwrap_or(0.0);
                                let d = ((now_v - prev_v) * 100.0).round() / 100.0;
                                if d > 0.0 {
                                    produced_delta.insert(k.clone(), d);
                                }
                            }
                        }
                    }

                    let mut any_ent_progressed = false;
                    let mut all_ents_stalled = !watch_entities.is_empty();
                    if let Some(arr) = cur.get("entities").and_then(Value::as_array) {
                        for e in arr {
                            let u = e.get("unit_number").and_then(Value::as_u64).unwrap_or(0);
                            let pf = e.get("products_finished").and_then(Value::as_i64).unwrap_or(0);
                            let cp = e.get("crafting_progress").and_then(Value::as_f64).unwrap_or(0.0);
                            let working = e.get("working").and_then(Value::as_bool).unwrap_or(false);
                            let (b_pf, b_cp) = base_ents.get(&u).copied().unwrap_or((0, 0.0));
                            if pf > b_pf || (working && cp > b_cp + 0.001) {
                                any_ent_progressed = true;
                            }
                            if working {
                                all_ents_stalled = false;
                            }
                        }
                    }

                    last_probe = cur;
                    if !produced_delta.is_empty() || any_ent_progressed {
                        verified = true;
                        break;
                    }
                    if elapsed >= fail_fast && all_ents_stalled {
                        stalled_immediately = true;
                        break;
                    }
                    if Instant::now() >= deadline {
                        break;
                    }
                }

                let elapsed_round = (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                let hint = if verified {
                    "Production verified immediately — move on to the next optimization task without sleeping."
                } else if stalled_immediately {
                    "Watched machine(s) are stalled (early-exited instead of sleeping) — inspect entities[*].status / diagnosis / overlapping_entities and fix the root cause now!"
                } else {
                    "No watched output produced within timeout_secs — inspect upstream belts/inserters with inspect_entity(trace_upstream=true) or factory_health_check instead of sleeping."
                };
                json!({
                    "ok": true,
                    "mode": "verify",
                    "verified": verified,
                    "stalled_immediately": stalled_immediately,
                    "timed_out": !verified && !stalled_immediately,
                    "elapsed_secs": elapsed_round,
                    "produced_delta": produced_delta,
                    "item_totals": last_probe.get("item_totals"),
                    "entities": last_probe.get("entities"),
                    "hint": hint,
                })
            } else {
                let timeout = f64_or(&args, "timeout_secs", 25.0).clamp(0.5, 60.0);
                let mode = str_opt(&args, "mode").unwrap_or("all");
                let wanted: Vec<String> = args
                    .get("until")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                            .collect()
                    })
                    .filter(|v: &Vec<String>| !v.is_empty())
                    .unwrap_or_else(|| vec!["walk".into(), "mine".into(), "craft".into()]);

                let deadline = Instant::now() + Duration::from_secs_f64(timeout);
                let mut last_status;
                loop {
                    let mut js_args = Map::new();
                    js_args.insert("action".into(), json!("job_status"));
                    js_args.insert("agent_id".into(), json!(agent_id.clone()));
                    let st = svc.snip("ai_agent", js_args, None).await?;
                    let is_active = |k: &str| -> bool {
                        match k {
                            "walk" => st.pointer("/active_jobs/walking").and_then(Value::as_bool).unwrap_or(false),
                            "mine" => st.pointer("/active_jobs/mining").and_then(Value::as_bool).unwrap_or(false),
                            "craft" => st.pointer("/active_jobs/crafting").and_then(Value::as_bool).unwrap_or(false),
                            _ => false,
                        }
                    };
                    let done = if mode == "any" {
                        wanted.iter().any(|k| !is_active(k))
                    } else {
                        wanted.iter().all(|k| !is_active(k))
                    };
                    last_status = st;
                    if done || Instant::now() >= deadline {
                        if let Some(obj) = last_status.as_object_mut() {
                            obj.insert("completed".into(), json!(done));
                            obj.insert("timed_out".into(), json!(!done));
                        }
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(120)).await;
                }
                last_status
            }
        }
        "ai_cancel" => {
            args.insert("action".into(), json!("cancel"));
            args.insert("agent_id".into(), json!(agent_id));
            svc.snip("ai_agent", args, None).await?
        }
        "ai_craft" => {
            let wait = bool_or(&args, "wait", true);
            let timeout = f64_or(&args, "timeout_secs", 25.0).clamp(1.0, 60.0);
            args.insert("action".into(), json!("craft"));
            args.insert("agent_id".into(), json!(agent_id.clone()));
            let mut res = svc.snip("ai_agent", args, None).await?;
            if res.get("ok").and_then(Value::as_bool) == Some(true) && wait {
                let post_queue_inv = res.get("inventory").cloned().unwrap_or(json!({}));
                let deadline = Instant::now() + Duration::from_secs_f64(timeout);
                loop {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    let mut st_args = Map::new();
                    st_args.insert("agent_id".into(), json!(agent_id.clone()));
                    let st = svc.snip("ai_status", st_args, None).await?;
                    let qsz = st
                        .get("crafting_queue_size")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    if qsz == 0 || Instant::now() >= deadline {
                        if let Some(obj) = res.as_object_mut() {
                            obj.insert("completed".into(), json!(qsz == 0));
                            obj.insert("crafting_queue_size".into(), json!(qsz));
                            if let Some(cq) = st.get("crafting_queue") {
                                obj.insert("crafting_queue".into(), cq.clone());
                            }
                            if let Some(inv) = st.get("inventory") {
                                let mut produced: BTreeMap<String, i64> = BTreeMap::new();
                                if let Some(after_m) = inv.as_object() {
                                    let before_m = post_queue_inv.as_object();
                                    for (k, v) in after_m {
                                        let a = v.as_i64().unwrap_or(0);
                                        let b = before_m.and_then(|m| m.get(k)).and_then(Value::as_i64).unwrap_or(0);
                                        if a > b {
                                            produced.insert(k.clone(), a - b);
                                        }
                                    }
                                }
                                if !produced.is_empty() {
                                    obj.insert("produced".into(), json!(produced));
                                }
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
            let extract_xy = |obj: &Value| -> Option<(f64, f64)> {
                if let (Some(x), Some(y)) = (
                    obj.get("x").and_then(Value::as_f64),
                    obj.get("y").and_then(Value::as_f64),
                ) {
                    return Some((x, y));
                }
                if let Some(pos) = obj.get("position") {
                    if let (Some(x), Some(y)) = (
                        pos.get("x").and_then(Value::as_f64),
                        pos.get("y").and_then(Value::as_f64),
                    ) {
                        return Some((x, y));
                    }
                    if let Some(arr) = pos.as_array() {
                        if let (Some(x), Some(y)) = (
                            arr.first().and_then(Value::as_f64),
                            arr.get(1).and_then(Value::as_f64),
                        ) {
                            return Some((x, y));
                        }
                    }
                }
                None
            };

            let entities: Vec<Value> = if let Some(arr) = args.get("entities").and_then(Value::as_array) {
                if arr.is_empty() {
                    return Err(Error::Tool("entities array cannot be empty".into()));
                }
                if arr.len() > MAX_BATCH_PLACE {
                    return Err(Error::Tool(format!("maximum {MAX_BATCH_PLACE} entities per ai_place call")));
                }
                arr.clone()
            } else if args.get("name").is_some()
                && ((args.get("x").is_some() && args.get("y").is_some()) || args.get("position").is_some())
            {
                let mut single = Map::new();
                for k in [
                    "name",
                    "x",
                    "y",
                    "position",
                    "direction",
                    "type",
                    "belt_to_ground_type",
                    "underground_type",
                    "loader_type",
                    "recipe",
                    "quality",
                    "bar",
                    "filters",
                    "filter_mode",
                    "override_stack_size",
                    "input_priority",
                    "output_priority",
                    "splitter_filter",
                    "filter",
                    "default_quality",
                    "default_comparator",
                    "replace_existing",
                    "replace_belt",
                    "rotate_in_place",
                    "clear_obstacles",
                    "auto_load_ammo",
                    "ammo_item",
                ] {
                    if let Some(v) = args.get(k) {
                        single.insert(k.into(), v.clone());
                    }
                }
                vec![Value::Object(single)]
            } else {
                return Err(Error::Tool("provide `entities: [...]` or top-level `{name, x, y}` (or `{name, position: {x, y}}`)".into()));
            };

            let auto_walk = bool_or(&args, "auto_walk", true);
            let stop_on_error = bool_or(&args, "stop_on_error", false);
            let top_replace = bool_or(&args, "replace_existing", false);
            let top_replace_belt = args.get("replace_belt").cloned();
            let top_rotate_in_place = bool_or(&args, "rotate_in_place", false);
            let top_clear_obstacles = bool_or(&args, "clear_obstacles", false);
            let top_auto_load_ammo = args.get("auto_load_ammo").cloned();
            let top_ammo_item = args.get("ammo_item").cloned();
            let top_default_quality = args.get("default_quality").cloned();
            let top_default_comparator = args.get("default_comparator").cloned();
            let step_delay_ms = if svc.stream_pacing_ms == 0 {
                0
            } else {
                (svc.stream_pacing_ms / 3).clamp(120, 260)
            };

            let mut placed = Vec::new();
            let mut failed = Vec::new();
            let mut consumed: BTreeMap<String, u64> = BTreeMap::new();
            let mut missing_req: BTreeMap<String, u64> = BTreeMap::new();
            let mut missing_avail: BTreeMap<String, u64> = BTreeMap::new();
            let mut unpowered_count: usize = 0;
            let mut unpowered_island_nets: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
            let mut bridge_hints: Vec<String> = Vec::new();
            let mut dangling_inserter_count: usize = 0;
            let mut mixed_belt_warning_count: usize = 0;
            let mut mixed_belt_warning_samples: Vec<String> = Vec::new();
            let mut spatial_memos_seen: std::collections::BTreeMap<String, Value> =
                std::collections::BTreeMap::new();
            let mut unloaded_turrets_count: usize = 0;
            let mut obstacles_cleared_count: usize = 0;
            let mut no_recipe_count: usize = 0;
            let mut recipe_mismatch_count: usize = 0;
            let mut already_placed_count: usize = 0;
            let mut unpaired_ug_pipes: BTreeMap<u64, Option<String>> = BTreeMap::new();

            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            for (idx, ent) in entities.iter().enumerate() {
                let want_clear_obs = top_clear_obstacles
                    || ent.get("clear_obstacles").and_then(Value::as_bool).unwrap_or(false);
                let mut call_args = Map::new();
                call_args.insert("action".into(), json!("place"));
                call_args.insert("agent_id".into(), json!(agent_id.clone()));
                call_args.insert("entity".into(), ent.clone());
                call_args.insert("prevent_entrapment".into(), json!(auto_walk));
                if top_replace {
                    call_args.insert("replace_existing".into(), json!(true));
                }
                if let Some(ref rb) = top_replace_belt {
                    call_args.insert("replace_belt".into(), rb.clone());
                }
                if top_rotate_in_place {
                    call_args.insert("rotate_in_place".into(), json!(true));
                }
                if let Some(ref al) = top_auto_load_ammo {
                    call_args.insert("auto_load_ammo".into(), al.clone());
                }
                if let Some(ref ai_item) = top_ammo_item {
                    call_args.insert("ammo_item".into(), ai_item.clone());
                }
                if let Some(ref dq) = top_default_quality {
                    call_args.insert("default_quality".into(), dq.clone());
                }
                if let Some(ref dc) = top_default_comparator {
                    call_args.insert("default_comparator".into(), dc.clone());
                }
                if let Some(ref h) = hud_note {
                    call_args.insert("hud".into(), json!(h));
                }
                let mut res = svc.snip("ai_agent", call_args.clone(), None).await?;

                if res.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                    if let Some((tx, ty)) = extract_xy(ent) {
                        let wk = walk_loop(svc, &agent_id, tx, ty, 5.5, auto_walk_timeout_for(&res), hud_note.as_deref()).await?;
                        res = svc.snip("ai_agent", call_args.clone(), None).await?;
                        attach_walk_failure(&mut res, &wk);
                    }
                }

                // Fair-play natural obstacle auto-clear: if placement is blocked ONLY by minable trees/rocks
                // and `clear_obstacles=true`, physically mine them via real ai_mine (real ticks & yield!) then retry.
                if want_clear_obs
                    && res.get("reason").and_then(Value::as_str) == Some("placement_blocked")
                    && let Some(blockers) = res.get("blocked_by").and_then(Value::as_array)
                    && !blockers.is_empty()
                    && blockers.iter().all(|b| {
                        b.get("natural_obstacle").and_then(Value::as_bool) == Some(true)
                            && b.get("can_mine").and_then(Value::as_bool) == Some(true)
                    })
                {
                    let mut cleared_any = false;
                    for b in blockers.iter().take(4) {
                        let Some(bx) = b.pointer("/position/x").and_then(Value::as_f64) else { continue };
                        let Some(by) = b.pointer("/position/y").and_then(Value::as_f64) else { continue };
                        let mut m_args = Map::new();
                        m_args.insert("agent_id".into(), json!(agent_id.clone()));
                        m_args.insert("x".into(), json!(bx));
                        m_args.insert("y".into(), json!(by));
                        if let Some(bn) = b.get("name").and_then(Value::as_str) {
                            m_args.insert("name".into(), json!(bn));
                        }
                        m_args.insert("exact".into(), json!(true));
                        m_args.insert("count".into(), json!(1));
                        m_args.insert("auto_walk".into(), json!(auto_walk));
                        m_args.insert("timeout_secs".into(), json!(12.0));
                        if let Ok(ToolOutput::Json(mr)) = Box::pin(dispatch(svc, "ai_mine", m_args)).await
                            && mr.get("ok").and_then(Value::as_bool) == Some(true)
                        {
                            cleared_any = true;
                            obstacles_cleared_count += 1;
                        }
                    }
                    if cleared_any {
                        res = svc.snip("ai_agent", call_args.clone(), None).await?;
                    }
                }

                // Fair-play self-sidestep (standing on target tile OR pre-placement self-entrapment guard):
                // physically walk aside / out of the pocket and retry placement once (zero teleporting!).
                if res.get("reason").and_then(Value::as_str) == Some("placement_blocked")
                    && res.get("blocked_by_self").and_then(Value::as_bool) == Some(true)
                    && auto_walk
                {
                    if let (Some(sx), Some(sy)) = (
                        res.pointer("/sidestep_position/x").and_then(Value::as_f64),
                        res.pointer("/sidestep_position/y").and_then(Value::as_f64),
                    ) {
                        let _ = walk_loop(svc, &agent_id, sx, sy, 0.8, 8.0, hud_note.as_deref()).await?;
                        let mut retry_args = call_args.clone();
                        retry_args.insert("prevent_entrapment".into(), json!(false));
                        res = svc.snip("ai_agent", retry_args, None).await?;
                    }
                }

                if res.get("ok").and_then(Value::as_bool) == Some(true) {
                    if let Some(item) = res.pointer("/consumed/item").and_then(Value::as_str) {
                        let cnt = res.pointer("/consumed/count").and_then(Value::as_u64).unwrap_or(1);
                        *consumed.entry(item.to_owned()).or_insert(0) += cnt;
                    }
                    if let Some(aitem) = res.pointer("/auto_loaded_ammo/item").and_then(Value::as_str) {
                        let acnt = res.pointer("/auto_loaded_ammo/count").and_then(Value::as_u64).unwrap_or(0);
                        if acnt > 0 {
                            *consumed.entry(aitem.to_owned()).or_insert(0) += acnt;
                        }
                    }
                    if res.pointer("/entity/turret_ammo_warning").is_some() {
                        unloaded_turrets_count += 1;
                    }
                    if res.pointer("/entity/powered").and_then(Value::as_bool) == Some(false) {
                        unpowered_count += 1;
                    }
                    if res.pointer("/entity/grid_warning").and_then(Value::as_str) == Some("unpowered_island")
                        && let Some(nid) = res.pointer("/entity/electric_network_id").and_then(Value::as_u64)
                    {
                        unpowered_island_nets.insert(nid);
                        if let Some(gh) = res.pointer("/entity/grid_hint").and_then(Value::as_str)
                            && bridge_hints.len() < 3
                        {
                            bridge_hints.push(gh.to_owned());
                        }
                    }
                    if res.pointer("/entity/inserter_warning").and_then(Value::as_str).is_some() {
                        dangling_inserter_count += 1;
                    }
                    if let Some(mbw) = res.pointer("/entity/mixed_belt_warning") {
                        mixed_belt_warning_count += 1;
                        if mixed_belt_warning_samples.len() < 3
                            && let Some(h) = mbw.get("hint").and_then(Value::as_str)
                        {
                            mixed_belt_warning_samples.push(h.to_owned());
                        }
                    }
                    if let Some(memos) = res.get("spatial_memos").and_then(Value::as_array) {
                        for m in memos {
                            if let Some(id) = m.get("id").and_then(Value::as_str) {
                                spatial_memos_seen.entry(id.to_owned()).or_insert_with(|| m.clone());
                            }
                        }
                    }
                    if let Some(rw) = res.get("recipe_warning").and_then(Value::as_str) {
                        if rw == "no_recipe_set" {
                            no_recipe_count += 1;
                        } else {
                            recipe_mismatch_count += 1;
                        }
                    }
                    if let Some(ptg) = res.pointer("/entity/pipe_to_ground") {
                        let paired = ptg.get("paired").and_then(Value::as_bool).unwrap_or(false);
                        if paired {
                            if let Some(pu) = ptg.pointer("/partner/unit_number").and_then(Value::as_u64) {
                                unpaired_ug_pipes.remove(&pu);
                            }
                        } else if ptg.get("warning").is_some()
                            && let Some(u) = res.pointer("/entity/unit_number").and_then(Value::as_u64)
                        {
                            let h = ptg.get("hint").and_then(Value::as_str).map(ToOwned::to_owned);
                            unpaired_ug_pipes.insert(u, h);
                        }
                    }
                    placed.push(res);
                    if step_delay_ms > 0 && idx + 1 < entities.len() {
                        tokio::time::sleep(Duration::from_millis(step_delay_ms)).await;
                    }
                } else {
                    if res.get("reason").and_then(Value::as_str) == Some("already_placed") {
                        already_placed_count += 1;
                    }
                    if res.get("reason").and_then(Value::as_str) == Some("missing_item")
                        && let Some(item) = res.get("item").and_then(Value::as_str)
                    {
                        let req = res.get("required").and_then(Value::as_u64).unwrap_or(1);
                        let avail = res.get("available").and_then(Value::as_u64).unwrap_or(0);
                        *missing_req.entry(item.to_owned()).or_insert(0) += req;
                        let entry = missing_avail.entry(item.to_owned()).or_insert(0);
                        if avail > *entry {
                            *entry = avail;
                        }
                    }
                    if let Some(obj) = res.as_object_mut() {
                        obj.insert("index".into(), json!(idx));
                    }
                    failed.push(res);
                    if stop_on_error {
                        break;
                    }
                }
            }
            let mut summary = json!({
                "ok": failed.is_empty(),
                "agent_id": agent_id,
                "requested": entities.len(),
                "placed_count": placed.len(),
                "failed_count": failed.len(),
                "consumed": consumed,
                "placed": placed,
                "failed": failed,
            });
            if already_placed_count > 0
                && let Some(obj) = summary.as_object_mut()
            {
                obj.insert("already_placed_count".into(), json!(already_placed_count));
                obj.insert(
                    "already_placed_hint".into(),
                    json!(format!(
                        "{already_placed_count} entity/entities already existed at the exact target position & direction (skipped without consuming items); use ai_configure to update recipe/filters in-place."
                    )),
                );
            }
            if !missing_req.is_empty()
                && let Some(obj) = summary.as_object_mut()
            {
                let mut missing_items: BTreeMap<String, u64> = BTreeMap::new();
                let mut parts: Vec<String> = Vec::new();
                for (item, req) in missing_req {
                    let avail = missing_avail.get(&item).copied().unwrap_or(0);
                    let shortfall = req.saturating_sub(avail).max(1);
                    parts.push(format!("{item}×{shortfall}"));
                    missing_items.insert(item, shortfall);
                }
                obj.insert("missing_items".into(), json!(missing_items));
                obj.insert(
                    "missing_items_hint".into(),
                    json!(format!(
                        "Missing items in inventory: {}; craft with ai_craft or fetch from chests before retrying.",
                        parts.join(", ")
                    )),
                );
            }
            if unpowered_count > 0
                && let Some(obj) = summary.as_object_mut()
            {
                obj.insert("unpowered_count".into(), json!(unpowered_count));
                obj.insert(
                    "power_hint".into(),
                    json!(format!(
                        "{unpowered_count} placed electric entity/entities have no electric pole coverage; place electric poles nearby."
                    )),
                );
            }
            if !unpowered_island_nets.is_empty()
                && let Some(obj) = summary.as_object_mut()
            {
                let nets: Vec<u64> = unpowered_island_nets.into_iter().collect();
                obj.insert("unpowered_island_networks".into(), json!(nets));
                let hint_msg = if bridge_hints.is_empty() {
                    format!(
                        "Placed entity/entities sit on unpowered island grid(s) {nets:?} with no generators/power; connect poles to your main power grid."
                    )
                } else {
                    format!(
                        "Placed entity/entities sit on unpowered island grid(s) {nets:?}: {}",
                        bridge_hints.join(" | ")
                    )
                };
                obj.insert("grid_hint".into(), json!(hint_msg));
            }
            if dangling_inserter_count > 0
                && let Some(obj) = summary.as_object_mut()
            {
                obj.insert("dangling_inserter_count".into(), json!(dangling_inserter_count));
                obj.insert(
                    "inserter_hint".into(),
                    json!(format!(
                        "{dangling_inserter_count} placed inserter(s) have no pickup or drop target (pointing at empty ground); verify 1-tile alignment or place the adjacent belt/machine next."
                    )),
                );
            }
            if mixed_belt_warning_count > 0
                && let Some(obj) = summary.as_object_mut()
            {
                obj.insert("mixed_belt_warning_count".into(), json!(mixed_belt_warning_count));
                let detail = if mixed_belt_warning_samples.is_empty() {
                    format!(
                        "MIXED-BELT WARNING: {mixed_belt_warning_count} placed entity/entities risk mixing items on the same belt lane — NEVER mix different items in one lane; re-route, add filters, or flush with ai_flush_belt!"
                    )
                } else {
                    format!(
                        "MIXED-BELT WARNING ({mixed_belt_warning_count} risk(s)): {}",
                        mixed_belt_warning_samples.join(" | ")
                    )
                };
                obj.insert("mixed_belt_hint".into(), json!(detail));
            }
            if !spatial_memos_seen.is_empty()
                && let Some(obj) = summary.as_object_mut()
            {
                let memos: Vec<Value> = spatial_memos_seen.into_values().collect();
                obj.insert("spatial_memos".into(), json!(memos));
            }
            if obstacles_cleared_count > 0
                && let Some(obj) = summary.as_object_mut()
            {
                obj.insert("obstacles_cleared".into(), json!(obstacles_cleared_count));
            }
            if unloaded_turrets_count > 0
                && let Some(obj) = summary.as_object_mut()
            {
                obj.insert("unloaded_turrets_count".into(), json!(unloaded_turrets_count));
                obj.insert(
                    "turret_ammo_hint".into(),
                    json!(format!(
                        "{unloaded_turrets_count} placed ammo-turret(s) have 0 ammo (no compatible magazines in backpack) — restock immediately via ai_transfer or ai_maintenance_sweep!"
                    )),
                );
            }
            if (no_recipe_count > 0 || recipe_mismatch_count > 0)
                && let Some(obj) = summary.as_object_mut()
            {
                if no_recipe_count > 0 {
                    obj.insert("no_recipe_count".into(), json!(no_recipe_count));
                }
                if recipe_mismatch_count > 0 {
                    obj.insert("recipe_mismatch_count".into(), json!(recipe_mismatch_count));
                }
                let mut msg = Vec::new();
                if no_recipe_count > 0 {
                    msg.push(format!("{no_recipe_count} placed crafting machine(s) have no recipe set; pass `recipe` in ai_place or set in-place with ai_configure."));
                }
                if recipe_mismatch_count > 0 {
                    msg.push(format!("{recipe_mismatch_count} placed machine(s) rejected the requested recipe; check crafting category or connected fluid pipes."));
                }
                obj.insert("recipe_hint".into(), json!(msg.join(" ")));
            }
            if !unpaired_ug_pipes.is_empty()
                && let Some(obj) = summary.as_object_mut()
            {
                let cnt = unpaired_ug_pipes.len();
                let hints: Vec<String> = unpaired_ug_pipes
                    .into_values()
                    .flatten()
                    .take(2)
                    .collect();
                obj.insert("unpaired_pipe_count".into(), json!(cnt));
                obj.insert(
                    "pipe_to_ground_hint".into(),
                    json!(if hints.is_empty() {
                        format!("{cnt} placed pipe-to-ground entity/entities did not pair with an aligned underground partner; remember `direction` is the ABOVE-GROUND stub and the underground tunnel extends OPPOSITE (max 10 tiles).")
                    } else {
                        hints.join(" | ")
                    }),
                );
            }
            summary
        }
        "ai_rotate" => {
            let auto_walk = bool_or(&args, "auto_walk", true);
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            svc.ai_agent_active.store(true, Ordering::Relaxed);

            if let Some(arr) = args.get("targets").and_then(Value::as_array) {
                if arr.is_empty() {
                    return Err(Error::Tool("targets array cannot be empty".into()));
                }
                if arr.len() > 32 {
                    return Err(Error::Tool("maximum 32 targets per ai_rotate call".into()));
                }
                let mut rotated_list = Vec::new();
                let mut failed_list = Vec::new();
                for (idx, item) in arr.iter().enumerate() {
                    let mut call_args = match item {
                        Value::Object(m) => m.clone(),
                        _ => Map::new(),
                    };
                    call_args.insert("action".into(), json!("rotate"));
                    call_args.insert("agent_id".into(), json!(agent_id.clone()));
                    if let Some(ref h) = hud_note {
                        call_args.entry("hud").or_insert_with(|| json!(h));
                    }
                    let mut res = svc.snip("ai_agent", call_args.clone(), None).await?;
                    if res.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                        if let (Some(tx), Some(ty)) = (
                            res.pointer("/target_position/x").and_then(Value::as_f64),
                            res.pointer("/target_position/y").and_then(Value::as_f64),
                        ) {
                            let wk = walk_loop(svc, &agent_id, tx, ty, 6.0, auto_walk_timeout_for(&res), hud_note.as_deref()).await?;
                            res = svc.snip("ai_agent", call_args, None).await?;
                            attach_walk_failure(&mut res, &wk);
                        }
                    }
                    if res.get("ok").and_then(Value::as_bool) == Some(true) {
                        rotated_list.push(res);
                    } else {
                        if let Some(obj) = res.as_object_mut() {
                            obj.insert("index".into(), json!(idx));
                        }
                        failed_list.push(res);
                    }
                }
                json!({
                    "ok": failed_list.is_empty(),
                    "agent_id": agent_id,
                    "requested": arr.len(),
                    "rotated_count": rotated_list.len(),
                    "failed_count": failed_list.len(),
                    "results": rotated_list,
                    "failed": failed_list,
                })
            } else {
                args.insert("action".into(), json!("rotate"));
                args.insert("agent_id".into(), json!(agent_id.clone()));
                let mut res = svc.snip("ai_agent", args.clone(), None).await?;
                if res.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                    if let (Some(tx), Some(ty)) = (
                        res.pointer("/target_position/x").and_then(Value::as_f64),
                        res.pointer("/target_position/y").and_then(Value::as_f64),
                    ) {
                        let wk = walk_loop(svc, &agent_id, tx, ty, 6.0, auto_walk_timeout_for(&res), hud_note.as_deref()).await?;
                        res = svc.snip("ai_agent", args, None).await?;
                        attach_walk_failure(&mut res, &wk);
                    }
                }
                res
            }
        }
        "ai_configure" => {
            let auto_walk = bool_or(&args, "auto_walk", true);
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            svc.ai_agent_active.store(true, Ordering::Relaxed);

            if let Some(arr) = args.get("targets").and_then(Value::as_array) {
                if arr.is_empty() {
                    return Err(Error::Tool("targets array cannot be empty".into()));
                }
                if arr.len() > 32 {
                    return Err(Error::Tool("maximum 32 targets per ai_configure call".into()));
                }
                let mut ok_list = Vec::new();
                let mut failed_list = Vec::new();
                for (idx, item) in arr.iter().enumerate() {
                    let mut call_args = match item {
                        Value::Object(m) => m.clone(),
                        _ => Map::new(),
                    };
                    call_args.insert("action".into(), json!("configure"));
                    call_args.insert("agent_id".into(), json!(agent_id.clone()));
                    if let Some(ref h) = hud_note {
                        call_args.entry("hud").or_insert_with(|| json!(h));
                    }
                    let mut res = svc.snip("ai_agent", call_args.clone(), None).await?;
                    if res.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                        if let (Some(tx), Some(ty)) = (
                            res.pointer("/target_position/x").and_then(Value::as_f64),
                            res.pointer("/target_position/y").and_then(Value::as_f64),
                        ) {
                            let wk = walk_loop(svc, &agent_id, tx, ty, 6.0, auto_walk_timeout_for(&res), hud_note.as_deref()).await?;
                            res = svc.snip("ai_agent", call_args, None).await?;
                            attach_walk_failure(&mut res, &wk);
                        }
                    }
                    if res.get("ok").and_then(Value::as_bool) == Some(true) {
                        ok_list.push(res);
                    } else {
                        if let Some(obj) = res.as_object_mut() {
                            obj.insert("index".into(), json!(idx));
                        }
                        failed_list.push(res);
                    }
                }
                json!({
                    "ok": failed_list.is_empty(),
                    "agent_id": agent_id,
                    "requested": arr.len(),
                    "configured_count": ok_list.len(),
                    "failed_count": failed_list.len(),
                    "results": ok_list,
                    "failed": failed_list,
                })
            } else {
                args.insert("action".into(), json!("configure"));
                args.insert("agent_id".into(), json!(agent_id.clone()));
                let mut res = svc.snip("ai_agent", args.clone(), None).await?;
                if res.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                    if let (Some(tx), Some(ty)) = (
                        res.pointer("/target_position/x").and_then(Value::as_f64),
                        res.pointer("/target_position/y").and_then(Value::as_f64),
                    ) {
                        let wk = walk_loop(svc, &agent_id, tx, ty, 6.0, auto_walk_timeout_for(&res), hud_note.as_deref()).await?;
                        res = svc.snip("ai_agent", args, None).await?;
                        attach_walk_failure(&mut res, &wk);
                    }
                }
                res
            }
        }
        "ai_repair" => {
            let auto_walk = bool_or(&args, "auto_walk", true);
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            svc.ai_agent_active.store(true, Ordering::Relaxed);

            let has_targets = args
                .get("targets")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            let has_single = args.get("unit_number").is_some()
                || (args.get("x").is_some() && args.get("y").is_some())
                || args.get("position").is_some();
            let has_radius = args.get("radius").and_then(Value::as_f64).is_some()
                || (!has_targets && !has_single);

            if has_targets || has_radius {
                let mut pending: Vec<Value> = if has_targets {
                    args.get("targets")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .take(64)
                        .collect()
                } else {
                    let mut plan_args = args.clone();
                    plan_args.insert("action".into(), json!("repair_plan"));
                    plan_args.insert("agent_id".into(), json!(agent_id.clone()));
                    plan_args.entry("radius").or_insert_with(|| json!(10.0));
                    let plan = svc.snip("ai_agent", plan_args, None).await?;
                    let planned = plan
                        .get("targets")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if planned.is_empty() {
                        return Ok(ToolOutput::Json(json!({
                            "ok": true,
                            "mode": "area",
                            "repaired_count": 0,
                            "total_hp_repaired": 0.0,
                            "repair_packs_remaining": plan.get("repair_packs").cloned().unwrap_or(json!(0)),
                            "repair_durability_remaining": plan.get("repair_durability").cloned().unwrap_or(json!(0)),
                            "agent_position": plan.get("agent_position").cloned().unwrap_or(Value::Null),
                            "note": "No damaged own-force entities found in radius.",
                        })));
                    }
                    // Fail fast before walking if AI Engineer has 0 repair packs (and surface recipe_locked/required_tech!)
                    if plan.get("repair_packs").and_then(Value::as_u64).unwrap_or(0) == 0 {
                        let mut early = json!({
                            "ok": false,
                            "mode": "area",
                            "reason": "missing_repair_pack",
                            "repaired_count": 0,
                            "damaged_in_radius": planned.len(),
                            "total_hp_repaired": 0.0,
                            "durability_used": 0.0,
                            "stops_walked": 0,
                            "out_of_repair_packs": true,
                            "repair_packs_remaining": 0,
                            "repair_durability_remaining": 0,
                            "results": [],
                            "agent_position": plan.get("agent_position").cloned().unwrap_or(Value::Null),
                            "inventory": plan.get("inventory").cloned().unwrap_or(Value::Null),
                            "hint": plan.get("hint").cloned().unwrap_or_else(|| json!("No repair-pack in AI Engineer backpack; craft repair-pack first.")),
                        });
                        if let Some(obj) = early.as_object_mut() {
                            for k in ["recipe_locked", "required_tech", "prerequisites_met", "missing_prerequisites", "in_crafting_queue", "crafting_queue_index"] {
                                if let Some(v) = plan.get(k).filter(|v| !v.is_null()) {
                                    obj.insert(k.into(), v.clone());
                                }
                            }
                        }
                        return Ok(ToolOutput::Json(early));
                    }
                    planned
                        .into_iter()
                        .map(|t| {
                            let mut spec = Map::new();
                            if let Some(u) = t.get("unit_number") {
                                spec.insert("unit_number".into(), u.clone());
                            }
                            if let Some(x) = t.get("x") {
                                spec.insert("x".into(), x.clone());
                            }
                            if let Some(y) = t.get("y") {
                                spec.insert("y".into(), y.clone());
                            }
                            Value::Object(spec)
                        })
                        .collect()
                };

                let mut all_results: Vec<Value> = Vec::new();
                let mut total_hp: f64 = 0.0;
                let mut total_dur: f64 = 0.0;
                let mut stops_walked: usize = 0;
                let mut out_of_packs = false;
                let mut packs_rem = Value::Null;
                let mut dur_rem = Value::Null;
                let mut last_pos = Value::Null;
                let mut last_inv = Value::Null;
                let mut pack_diag_src: Option<Value> = None;
                let mut remaining_oor: Vec<Value> = Vec::new();

                for _ in 0..24 {
                    if pending.is_empty() {
                        break;
                    }
                    let mut b_args = Map::new();
                    b_args.insert("action".into(), json!("repair_batch"));
                    b_args.insert("agent_id".into(), json!(agent_id.clone()));
                    b_args.insert("targets".into(), Value::Array(pending.clone()));
                    if let Some(ref h) = hud_note {
                        b_args.insert("hud".into(), json!(h));
                    }
                    let res = svc.snip("ai_agent", b_args, None).await?;
                    total_hp += res.get("total_hp_repaired").and_then(Value::as_f64).unwrap_or(0.0);
                    total_dur += res.get("durability_used").and_then(Value::as_f64).unwrap_or(0.0);
                    if res.get("out_of_repair_packs").and_then(Value::as_bool) == Some(true)
                        || res.get("reason").and_then(Value::as_str) == Some("missing_repair_pack")
                    {
                        out_of_packs = true;
                        pack_diag_src = Some(res.clone());
                    }
                    if let Some(p) = res.get("repair_packs_remaining") {
                        packs_rem = p.clone();
                    }
                    if let Some(d) = res.get("repair_durability_remaining") {
                        dur_rem = d.clone();
                    }
                    if let Some(arr) = res.get("results").and_then(Value::as_array) {
                        all_results.extend(arr.iter().cloned());
                    }
                    if let Some(pos) = res.get("agent_position") {
                        last_pos = pos.clone();
                    }
                    if let Some(inv) = res.get("inventory") {
                        last_inv = inv.clone();
                    }
                    if out_of_packs {
                        remaining_oor = res
                            .get("out_of_reach")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        break;
                    }

                    let oor = res
                        .get("out_of_reach")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if oor.is_empty() || !auto_walk {
                        remaining_oor = oor;
                        break;
                    }
                    let next_x = oor[0].get("x").and_then(Value::as_f64);
                    let next_y = oor[0].get("y").and_then(Value::as_f64);
                    if let (Some(tx), Some(ty)) = (next_x, next_y) {
                        stops_walked += 1;
                        let wk = walk_loop(svc, &agent_id, tx, ty, 7.0, 18.0, hud_note.as_deref()).await?;
                        if wk.get("timed_out").and_then(Value::as_bool) == Some(true)
                            || wk.get("ok").and_then(Value::as_bool) == Some(false)
                        {
                            remaining_oor = oor;
                            break;
                        }
                        pending = oor
                            .into_iter()
                            .filter_map(|item| item.get("spec").cloned())
                            .collect();
                    } else {
                        remaining_oor = oor;
                        break;
                    }
                }

                let ok_final = !(out_of_packs && all_results.is_empty());
                let mut out = json!({
                    "ok": ok_final,
                    "mode": if has_targets { "batch" } else { "area" },
                    "repaired_count": all_results.len(),
                    "total_hp_repaired": (total_hp * 10.0).round() / 10.0,
                    "durability_used": (total_dur * 10.0).round() / 10.0,
                    "stops_walked": stops_walked,
                    "out_of_repair_packs": out_of_packs,
                    "repair_packs_remaining": packs_rem,
                    "repair_durability_remaining": dur_rem,
                    "remaining_out_of_reach": remaining_oor.len(),
                    "results": all_results,
                    "agent_position": last_pos,
                    "inventory": last_inv,
                });
                if !ok_final
                    && let Some(obj) = out.as_object_mut()
                {
                    obj.insert("reason".into(), json!("missing_repair_pack"));
                    let mut has_hint = false;
                    if let Some(ref diag) = pack_diag_src {
                        for k in ["recipe_locked", "required_tech", "prerequisites_met", "missing_prerequisites", "in_crafting_queue", "crafting_queue_index", "hint"] {
                            if let Some(v) = diag.get(k).filter(|v| !v.is_null()) {
                                obj.insert(k.into(), v.clone());
                                if k == "hint" {
                                    has_hint = true;
                                }
                            }
                        }
                    }
                    if !has_hint {
                        obj.insert(
                            "hint".into(),
                            json!("No repair-pack in AI Engineer backpack; craft repair-pack (2 electronic-circuit + 2 iron-gear-wheel) first."),
                        );
                    }
                }
                out
            } else {
                args.insert("action".into(), json!("repair"));
                args.insert("agent_id".into(), json!(agent_id.clone()));
                let mut res = svc.snip("ai_agent", args.clone(), None).await?;
                if res.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                    if let (Some(tx), Some(ty)) = (
                        res.pointer("/target_position/x").and_then(Value::as_f64),
                        res.pointer("/target_position/y").and_then(Value::as_f64),
                    ) {
                        let _ = walk_loop(svc, &agent_id, tx, ty, 7.0, 18.0, hud_note.as_deref()).await?;
                        res = svc.snip("ai_agent", args, None).await?;
                    }
                }
                res
            }
        }
        "ai_transfer" => {
            let auto_walk = bool_or(&args, "auto_walk", true);
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);

            // Sanitize `put`/`take` maps: reject negative/non-numeric counts, strip 0-count items
            // (which occur when agents compute `max(0, need - have)` from stale inventory), and track
            // whether every entry was 0 so we can return a clean `zero_transfer_amount` JSON instead
            // of a hard tool error.
            let sanitize_transfer_map = |m: &mut Map<String, Value>, field: &str, skipped_zeros: &mut Vec<String>| -> Result<bool> {
                let Some(val) = m.get(field) else {
                    return Ok(false);
                };
                if val.is_null() {
                    return Ok(false);
                }
                let Some(obj) = val.as_object() else {
                    return Err(Error::Tool(format!(
                        "ai_transfer `{field}` must be an object mapping item names to counts, e.g. {{\"iron-plate\": 100}} (use `items: [\"iron-plate\"]` or `take_all: true` for lists)"
                    )));
                };
                if obj.is_empty() {
                    return Err(Error::Tool(format!(
                        "ai_transfer `{field}` cannot be empty; pass e.g. {{\"iron-plate\": 100}}"
                    )));
                }
                let mut kept = Map::new();
                for (k, v) in obj {
                    let Some(n) = v.as_f64() else {
                        return Err(Error::Tool(format!(
                            "ai_transfer `{field}.{k}` must be a positive number (got {v})"
                        )));
                    };
                    if n < 0.0 || !n.is_finite() {
                        return Err(Error::Tool(format!(
                            "ai_transfer `{field}.{k}` must be a positive number (got {v})"
                        )));
                    }
                    if n == 0.0 {
                        skipped_zeros.push(format!("{field}.{k}"));
                    } else {
                        kept.insert(k.clone(), v.clone());
                    }
                }
                if kept.is_empty() {
                    m.remove(field);
                    Ok(false)
                } else {
                    m.insert(field.to_owned(), Value::Object(kept));
                    Ok(true)
                }
            };
            let sanitize_directive = |m: &mut Map<String, Value>, skipped_zeros: &mut Vec<String>| -> Result<bool> {
                let mut any = false;
                if sanitize_transfer_map(m, "put", skipped_zeros)? {
                    any = true;
                }
                if sanitize_transfer_map(m, "take", skipped_zeros)? {
                    any = true;
                }
                if m.get("take_all").and_then(Value::as_bool) == Some(true) {
                    any = true;
                }
                if let Some(v) = m.get("items").filter(|v| !v.is_null()) {
                    let Some(arr) = v.as_array() else {
                        return Err(Error::Tool(
                            "ai_transfer `items` must be an array of item names, e.g. [\"iron-plate\"]".into(),
                        ));
                    };
                    if !arr.is_empty() {
                        any = true;
                    }
                }
                if let Some(v) = m.get("refuel").filter(|v| !v.is_null()) {
                    if !v.is_object() {
                        return Err(Error::Tool(
                            "ai_transfer `refuel` must be an object, e.g. {\"item\": \"coal\", \"min_fuel\": 5, \"put_each\": 10}".into(),
                        ));
                    }
                    any = true;
                }
                if let Some(v) = m.get("restock").filter(|v| !v.is_null()) {
                    if !v.is_object() {
                        return Err(Error::Tool(
                            "ai_transfer `restock` must be an object keyed by entity name/type".into(),
                        ));
                    }
                    any = true;
                }
                Ok(any)
            };

            let has_targets = args
                .get("targets")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            let has_radius = args.get("radius").and_then(Value::as_f64).is_some();

            let mut skipped_zeros = Vec::new();
            if !has_targets {
                let any = sanitize_directive(&mut args, &mut skipped_zeros)?;
                if !any {
                    if !skipped_zeros.is_empty() {
                        return Ok(ToolOutput::Json(json!({
                            "ok": false,
                            "reason": "zero_transfer_amount",
                            "skipped_zero_items": skipped_zeros,
                            "hint": "All requested put/take quantities were 0 — call ai_status() to refresh live backpack counts before calling ai_transfer."
                        })));
                    }
                    return Err(Error::Tool(
                        "ai_transfer requires at least one transfer directive: `put: {\"item\": count}`, `take: {\"item\": count}`, `take_all: true`, `items: [\"item\"]`, `refuel: {...}`, or `restock: {...}`".into(),
                    ));
                }
            }
            if has_targets
                && let Some(arr) = args.get_mut("targets").and_then(Value::as_array_mut)
            {
                let mut valid_targets = Vec::with_capacity(arr.len());
                for (i, item) in arr.drain(..).enumerate() {
                    let Some(mut m) = item.as_object().cloned() else {
                        return Err(Error::Tool(format!("ai_transfer `targets[{i}]` must be an object")));
                    };
                    let mut target_zeros = Vec::new();
                    let any = sanitize_directive(&mut m, &mut target_zeros)?;
                    if any {
                        skipped_zeros.extend(target_zeros);
                        valid_targets.push(Value::Object(m));
                    } else if !target_zeros.is_empty() {
                        skipped_zeros.extend(target_zeros);
                    } else {
                        return Err(Error::Tool(format!(
                            "ai_transfer `targets[{i}]` must include at least one of put/take/take_all/items/refuel/restock"
                        )));
                    }
                }
                if valid_targets.is_empty() {
                    return Ok(ToolOutput::Json(json!({
                        "ok": false,
                        "reason": "zero_transfer_amount",
                        "skipped_zero_items": skipped_zeros,
                        "hint": "All requested put/take quantities across targets were 0 — call ai_status() to refresh live backpack counts before calling ai_transfer."
                    })));
                }
                *arr = valid_targets;
            }
            svc.ai_agent_active.store(true, Ordering::Relaxed);

            if has_targets || has_radius {
                // Batch / Area sweep mode (equivalent to holding Ctrl+Click down a smelter row!)
                let mut pending: Vec<Value> = if has_targets {
                    args.get("targets")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .take(64)
                        .collect()
                } else {
                    let mut plan_args = args.clone();
                    plan_args.insert("action".into(), json!("transfer_plan"));
                    plan_args.insert("agent_id".into(), json!(agent_id.clone()));
                    let plan = svc.snip("ai_agent", plan_args, None).await?;
                    let planned = plan
                        .get("targets")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    planned
                        .into_iter()
                        .map(|t| {
                            let mut spec = Map::new();
                            if let Some(u) = t.get("unit_number") {
                                spec.insert("unit_number".into(), u.clone());
                            }
                            if let Some(v) = args.get("put") {
                                spec.insert("put".into(), v.clone());
                            }
                            if let Some(v) = args.get("take") {
                                spec.insert("take".into(), v.clone());
                            }
                            if let Some(v) = args.get("take_all") {
                                spec.insert("take_all".into(), v.clone());
                            }
                            if let Some(v) = args.get("items") {
                                spec.insert("items".into(), v.clone());
                            }
                            if let Some(v) = args.get("lane") {
                                spec.insert("lane".into(), v.clone());
                            }
                            if let Some(v) = args.get("refuel") {
                                spec.insert("refuel".into(), v.clone());
                            }
                            if let Some(v) = args.get("restock") {
                                spec.insert("restock".into(), v.clone());
                            }
                            Value::Object(spec)
                        })
                        .collect()
                };

                let mut total_put: BTreeMap<String, i64> = BTreeMap::new();
                let mut total_taken: BTreeMap<String, i64> = BTreeMap::new();
                let mut all_results: Vec<Value> = Vec::new();
                let mut all_shortfalls: Vec<Value> = Vec::new();
                let mut stops_walked: usize = 0;
                let mut backpack_full = false;
                let mut player_free_slots = Value::Null;
                let mut last_pos = Value::Null;
                let mut last_inv = Value::Null;
                let mut remaining_oor: Vec<Value> = Vec::new();
                let mut missing_preflight: Option<Value> = None;

                for _ in 0..24 {
                    if pending.is_empty() {
                        break;
                    }
                    let mut b_args = Map::new();
                    b_args.insert("action".into(), json!("transfer_batch"));
                    b_args.insert("agent_id".into(), json!(agent_id.clone()));
                    b_args.insert("targets".into(), Value::Array(pending.clone()));
                    if let Some(ref h) = hud_note {
                        b_args.insert("hud".into(), json!(h));
                    }
                    let res = svc.snip("ai_agent", b_args, None).await?;
                    if res.get("ok").and_then(Value::as_bool) == Some(false)
                        && res.get("reason").and_then(Value::as_str) == Some("not_in_backpack")
                    {
                        if let Some(pos) = res.get("agent_position") {
                            last_pos = pos.clone();
                        }
                        if let Some(inv) = res.get("inventory") {
                            last_inv = inv.clone();
                        }
                        missing_preflight = Some(res);
                        remaining_oor = pending.clone();
                        break;
                    }
                    if let Some(p) = res.get("put").and_then(Value::as_object) {
                        for (k, v) in p {
                            *total_put.entry(k.clone()).or_insert(0) += v.as_i64().unwrap_or(0);
                        }
                    }
                    if let Some(t) = res.get("taken").and_then(Value::as_object) {
                        for (k, v) in t {
                            *total_taken.entry(k.clone()).or_insert(0) += v.as_i64().unwrap_or(0);
                        }
                    }
                    if res.get("backpack_full").and_then(Value::as_bool) == Some(true) {
                        backpack_full = true;
                    }
                    if let Some(fs) = res.get("player_free_slots").filter(|v| !v.is_null()) {
                        player_free_slots = fs.clone();
                    }
                    if let Some(arr) = res.get("results").and_then(Value::as_array) {
                        for item in arr {
                            if let Some(sfs) = item.get("put_shortfalls").and_then(Value::as_array) {
                                for sf in sfs {
                                    if all_shortfalls.len() < 16 {
                                        all_shortfalls.push(sf.clone());
                                    }
                                }
                            }
                        }
                        all_results.extend(arr.iter().cloned());
                    }
                    if let Some(pos) = res.get("agent_position") {
                        last_pos = pos.clone();
                    }
                    if let Some(inv) = res.get("inventory") {
                        last_inv = inv.clone();
                    }

                    let oor = res
                        .get("out_of_reach")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if oor.is_empty() || !auto_walk {
                        remaining_oor = oor;
                        break;
                    }
                    // Walk to within 7.0 tiles of the next cluster (comfortably inside 10-tile reach_distance!)
                    let next_x = oor[0].get("x").and_then(Value::as_f64);
                    let next_y = oor[0].get("y").and_then(Value::as_f64);
                    if let (Some(tx), Some(ty)) = (next_x, next_y) {
                        stops_walked += 1;
                        let wk = walk_loop(svc, &agent_id, tx, ty, 7.0, 18.0, hud_note.as_deref()).await?;
                        if wk.get("timed_out").and_then(Value::as_bool) == Some(true)
                            || wk.get("ok").and_then(Value::as_bool) == Some(false)
                        {
                            remaining_oor = oor;
                            break;
                        }
                        pending = oor
                            .into_iter()
                            .filter_map(|item| item.get("spec").cloned())
                            .collect();
                    } else {
                        remaining_oor = oor;
                        break;
                    }
                }

                let put_zero_failed = total_put.is_empty()
                    && total_taken.is_empty()
                    && (missing_preflight.is_some() || !all_shortfalls.is_empty());
                let mut out = json!({
                    "ok": !put_zero_failed,
                    "mode": "sweep",
                    "processed": all_results.len(),
                    "stops_walked": stops_walked,
                    "put": total_put,
                    "taken": total_taken,
                    "backpack_full": backpack_full,
                    "player_free_slots": player_free_slots,
                    "results": all_results,
                    "remaining_out_of_reach": remaining_oor.len(),
                    "agent_position": last_pos,
                    "inventory": last_inv,
                });
                if let Some(obj) = out.as_object_mut() {
                    if !all_shortfalls.is_empty() {
                        obj.insert("put_shortfalls".into(), Value::Array(all_shortfalls));
                    }
                    if let Some(mp) = missing_preflight {
                        obj.insert("reason".into(), json!("not_in_backpack"));
                        for k in ["missing_items", "put_shortfalls", "nearest_sources", "hint"] {
                            if let Some(v) = mp.get(k).filter(|v| !v.is_null()) {
                                obj.insert(k.into(), v.clone());
                            }
                        }
                    } else if put_zero_failed {
                        obj.insert("reason".into(), json!("transfer_put_failed"));
                        obj.insert(
                            "hint".into(),
                            json!("0 requested items were inserted across sweep targets; inspect `put_shortfalls` (backpack empty or target inventories full)."),
                        );
                    }
                }
                out
            } else {
                args.insert("action".into(), json!("transfer"));
                args.insert("agent_id".into(), json!(agent_id.clone()));
                let mut res = svc.snip("ai_agent", args.clone(), None).await?;
                if res.get("reason").and_then(Value::as_str) == Some("out_of_reach") && auto_walk {
                    if let (Some(tx), Some(ty)) = (
                        res.pointer("/target_position/x").and_then(Value::as_f64),
                        res.pointer("/target_position/y").and_then(Value::as_f64),
                    ) {
                        let wk = walk_loop(svc, &agent_id, tx, ty, 6.0, auto_walk_timeout_for(&res), hud_note.as_deref()).await?;
                        res = svc.snip("ai_agent", args, None).await?;
                        attach_walk_failure(&mut res, &wk);
                    }
                }
                res
            }
        }
        "ai_pickup" => {
            let auto_walk = bool_or(&args, "auto_walk", true);
            let dur = f64_or(&args, "duration_secs", 0.8).clamp(0.2, 4.0);
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            svc.ai_agent_active.store(true, Ordering::Relaxed);
            if auto_walk
                && let (Some(tx), Some(ty)) = (
                    args.get("x").and_then(Value::as_f64),
                    args.get("y").and_then(Value::as_f64),
                )
            {
                let _ = walk_loop(svc, &agent_id, tx, ty, 1.5, 18.0, hud_note.as_deref()).await?;
            }
            let mut on_args = Map::new();
            on_args.insert("action".into(), json!("pickup_step"));
            on_args.insert("agent_id".into(), json!(agent_id.clone()));
            on_args.insert("enable".into(), json!(true));
            if let Some(ref h) = hud_note {
                on_args.insert("hud".into(), json!(h));
            }
            let before = svc.snip("ai_agent", on_args, None).await?;
            let before_inv = before.get("inventory").cloned().unwrap_or(json!({}));
            tokio::time::sleep(Duration::from_secs_f64(dur)).await;
            let mut off_args = Map::new();
            off_args.insert("action".into(), json!("pickup_step"));
            off_args.insert("agent_id".into(), json!(agent_id));
            off_args.insert("enable".into(), json!(false));
            let after = svc.snip("ai_agent", off_args, None).await?;
            let after_inv = after.get("inventory").cloned().unwrap_or(json!({}));

            let mut picked: BTreeMap<String, i64> = BTreeMap::new();
            let mut total_picked: i64 = 0;
            if let Some(am) = after_inv.as_object() {
                let bm = before_inv.as_object();
                for (k, v) in am {
                    let a = v.as_i64().unwrap_or(0);
                    let b = bm.and_then(|m| m.get(k)).and_then(Value::as_i64).unwrap_or(0);
                    if a > b {
                        picked.insert(k.clone(), a - b);
                        total_picked += a - b;
                    }
                }
            }
            json!({
                "ok": true,
                "picked_up": picked,
                "total_picked": total_picked,
                "position": after.get("position"),
                "inventory": after_inv,
            })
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
        "ai_order_deconstruct" => {
            args.insert("action".into(), json!("deconstruct"));
            svc.snip("ai_robot_orders", args, None).await?
        }
        "ai_order_upgrade" => {
            args.insert("action".into(), json!("upgrade"));
            svc.snip("ai_robot_orders", args, None).await?
        }
        "ai_wire" => {
            let auto_walk = bool_or(&args, "auto_walk", true);
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            svc.ai_agent_active.store(true, Ordering::Relaxed);

            async fn exec_one_wire(
                svc: &FactorioService,
                agent_id: &str,
                mut call_args: Map<String, Value>,
                auto_walk: bool,
                hud_note: Option<&str>,
            ) -> Result<Value> {
                let mut res = svc.snip("ai_agent", call_args.clone(), None).await?;
                if !auto_walk {
                    return Ok(res);
                }
                match res.get("reason").and_then(Value::as_str) {
                    Some("out_of_reach") => {
                        if let (Some(tx), Some(ty)) = (
                            res.pointer("/target_position/x").and_then(Value::as_f64),
                            res.pointer("/target_position/y").and_then(Value::as_f64),
                        ) {
                            let wk = walk_loop(
                                svc,
                                agent_id,
                                tx,
                                ty,
                                6.0,
                                auto_walk_timeout_for(&res),
                                hud_note,
                            )
                            .await?;
                            res = svc.snip("ai_agent", call_args, None).await?;
                            attach_walk_failure(&mut res, &wk);
                        }
                    }
                    Some("out_of_reach_two_leg") => {
                        // Fair-play two-leg walk for long-span electric poles (e.g. big-electric-pole
                        // up to 32 tiles apart): physically visit pole 1, then walk to pole 2 and finish wire!
                        if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                            res.pointer("/first_position/x").and_then(Value::as_f64),
                            res.pointer("/first_position/y").and_then(Value::as_f64),
                            res.pointer("/second_position/x").and_then(Value::as_f64),
                            res.pointer("/second_position/y").and_then(Value::as_f64),
                        ) {
                            let t_budget = auto_walk_timeout_for(&res);
                            let wk1 = walk_loop(svc, agent_id, x1, y1, 7.5, t_budget, hud_note).await?;
                            let leg1_ok = wk1.get("arrived").and_then(Value::as_bool) == Some(true);
                            if !leg1_ok {
                                attach_walk_failure(&mut res, &wk1);
                                return Ok(res);
                            }
                            let span = res.get("span_tiles").and_then(Value::as_f64).unwrap_or(32.0);
                            let t_leg2 = ((span / 4.0) + 12.0).clamp(15.0, 45.0);
                            let wk2 = walk_loop(svc, agent_id, x2, y2, 7.5, t_leg2, hud_note).await?;
                            call_args.insert("touched_first_end".into(), json!(true));
                            res = svc.snip("ai_agent", call_args, None).await?;
                            attach_walk_failure(&mut res, &wk2);
                        }
                    }
                    _ => {}
                }
                Ok(res)
            }

            if let Some(arr) = args.get("connections").and_then(Value::as_array) {
                if arr.is_empty() {
                    return Err(Error::Tool("connections array cannot be empty".into()));
                }
                if arr.len() > 32 {
                    return Err(Error::Tool("maximum 32 connections per ai_wire call".into()));
                }
                let mut ok_list = Vec::new();
                let mut fail_list = Vec::new();
                for (idx, item) in arr.iter().enumerate() {
                    let mut call_args = match item {
                        Value::Object(m) => m.clone(),
                        _ => Map::new(),
                    };
                    call_args.insert("action".into(), json!("wire"));
                    call_args.insert("agent_id".into(), json!(agent_id.clone()));
                    if let Some(ref h) = hud_note {
                        call_args.entry("hud").or_insert_with(|| json!(h));
                    }
                    let mut res = exec_one_wire(svc, &agent_id, call_args, auto_walk, hud_note.as_deref()).await?;
                    if res.get("ok").and_then(Value::as_bool) == Some(true) {
                        ok_list.push(res);
                    } else {
                        if let Some(obj) = res.as_object_mut() {
                            obj.insert("index".into(), json!(idx));
                        }
                        fail_list.push(res);
                    }
                }
                json!({
                    "ok": fail_list.is_empty(),
                    "agent_id": agent_id,
                    "requested": arr.len(),
                    "connected_count": ok_list.len(),
                    "failed_count": fail_list.len(),
                    "results": ok_list,
                    "failed": fail_list,
                })
            } else {
                args.insert("action".into(), json!("wire"));
                args.insert("agent_id".into(), json!(agent_id.clone()));
                exec_one_wire(svc, &agent_id, args, auto_walk, hud_note.as_deref()).await?
            }
        }
        "ai_build_blueprint" => {
            let mode = str_opt(&args, "mode").unwrap_or("auto");
            let fire_and_forget = bool_or(&args, "fire_and_forget", false);
            let clear_obstacles = bool_or(&args, "clear_obstacles", true);
            let replace_existing = bool_or(&args, "replace_existing", false);
            let max_entities = args.get("max_entities").and_then(Value::as_u64).unwrap_or(64).clamp(1, 200) as usize;
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            let upgrade_map: BTreeMap<String, String> = args
                .get("upgrade_map")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                        .collect()
                })
                .unwrap_or_default();

            let anchor_x = args
                .get("x")
                .and_then(Value::as_f64)
                .or_else(|| args.get("position").and_then(|p| p.get("x")).and_then(Value::as_f64));
            let anchor_y = args
                .get("y")
                .and_then(Value::as_f64)
                .or_else(|| args.get("position").and_then(|p| p.get("y")).and_then(Value::as_f64));

            // Resolve either raw entities OR decoded blueprint_string/library_path
            let mut bp_str_opt: Option<String> = None;
            let mut bp_wire_conns: Vec<Value> = Vec::new();
            let mut raw_entities: Vec<Value> = if let Some(arr) = args.get("entities").and_then(Value::as_array) {
                arr.clone()
            } else {
                let mut bp_str = svc.resolve_bp(
                    str_opt(&args, "blueprint_string"),
                    str_opt(&args, "library_path"),
                )?;
                let mut decoded = crate::blueprint::decode(&bp_str)?;
                if !upgrade_map.is_empty()
                    && let Some(ents) = decoded.pointer_mut("/blueprint/entities").and_then(Value::as_array_mut)
                {
                    for e in ents.iter_mut() {
                        if let Some(nm) = e.get("name").and_then(Value::as_str)
                            && let Some(up) = upgrade_map.get(nm)
                            && let Some(obj) = e.as_object_mut()
                        {
                            obj.insert("name".into(), json!(up));
                        }
                    }
                    bp_str = crate::blueprint::encode(&decoded)?;
                }
                bp_str_opt = Some(bp_str);
                let ax = anchor_x.ok_or_else(|| Error::Tool("ai_build_blueprint with blueprint_string requires anchor x, y (or position)".into()))?;
                let ay = anchor_y.ok_or_else(|| Error::Tool("ai_build_blueprint with blueprint_string requires anchor x, y (or position)".into()))?;
                let rot_steps: i32 = match args.get("direction") {
                    Some(Value::Number(n)) => ((n.as_i64().unwrap_or(0) / 4).rem_euclid(4)) as i32,
                    Some(Value::String(s)) => match s.to_ascii_lowercase().as_str() {
                        "east" => 1,
                        "south" => 2,
                        "west" => 3,
                        _ => 0,
                    },
                    _ => 0,
                };
                let mut ent_pos_by_num: BTreeMap<i64, (String, f64, f64)> = BTreeMap::new();
                let ents_vec: Vec<Value> = decoded
                    .pointer("/blueprint/entities")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|e| {
                        let name = e.get("name")?.as_str()?.to_owned();
                        let px = e.pointer("/position/x")?.as_f64()?;
                        let py = e.pointer("/position/y")?.as_f64()?;
                        let (rx, ry) = match rot_steps {
                            1 => (-py, px),
                            2 => (-px, -py),
                            3 => (py, -px),
                            _ => (px, py),
                        };
                        let wx = ax + rx;
                        let wy = ay + ry;
                        if let Some(enum_id) = e.get("entity_number").and_then(Value::as_i64) {
                            ent_pos_by_num.insert(enum_id, (name.clone(), wx, wy));
                        }
                        let mut out = Map::new();
                        out.insert("name".into(), json!(name));
                        out.insert("x".into(), json!(wx));
                        out.insert("y".into(), json!(wy));
                        if let Some(d) = e.get("direction").and_then(Value::as_i64) {
                            out.insert("direction".into(), json!((d + (rot_steps as i64) * 4).rem_euclid(16)));
                        } else if rot_steps != 0 {
                            out.insert("direction".into(), json!((rot_steps as i64) * 4));
                        }
                        for k in [
                            "type",
                            "belt_to_ground_type",
                            "recipe",
                            "quality",
                            "bar",
                            "filters",
                            "filter_mode",
                            "override_stack_size",
                            "input_priority",
                            "output_priority",
                            "splitter_filter",
                            "filter",
                            "default_quality",
                            "default_comparator",
                        ] {
                            if let Some(v) = e.get(k) {
                                out.insert(k.into(), v.clone());
                            }
                        }
                        Some(Value::Object(out))
                    })
                    .collect();
                // Extract Factorio 2.0 blueprint wire tuples `[from_ent_num, from_conn_id, to_ent_num, to_conn_id]`
                // so hand-build mode also applies blueprint wires fairly via `ai_wire` instead of silently skipping them!
                if let Some(wires) = decoded.pointer("/blueprint/wires").and_then(Value::as_array) {
                    for w in wires.iter().take(32) {
                        if let Some(tup) = w.as_array()
                            && tup.len() >= 4
                            && let (Some(e1), Some(c1), Some(e2), Some(c2)) = (
                                tup[0].as_i64(),
                                tup[1].as_i64(),
                                tup[2].as_i64(),
                                tup[3].as_i64(),
                            )
                            && let (Some((n1, x1, y1)), Some((n2, x2, y2))) =
                                (ent_pos_by_num.get(&e1), ent_pos_by_num.get(&e2))
                        {
                            let wire_kind = match c1 {
                                1 | 3 => "red",
                                2 | 4 => "green",
                                5 => "copper",
                                _ => continue,
                            };
                            let mut conn = Map::new();
                            conn.insert("wire".into(), json!(wire_kind));
                            conn.insert("op".into(), json!("connect"));
                            conn.insert("from_x".into(), json!(x1));
                            conn.insert("from_y".into(), json!(y1));
                            conn.insert("from_name".into(), json!(n1));
                            conn.insert("to_x".into(), json!(x2));
                            conn.insert("to_y".into(), json!(y2));
                            conn.insert("to_name".into(), json!(n2));
                            if c1 == 3 || c1 == 4 {
                                conn.insert("from_connector".into(), json!("output"));
                            } else if c1 == 1 || c1 == 2 {
                                conn.insert("from_connector".into(), json!("input"));
                            }
                            if c2 == 3 || c2 == 4 {
                                conn.insert("to_connector".into(), json!("output"));
                            } else if c2 == 1 || c2 == 2 {
                                conn.insert("to_connector".into(), json!("input"));
                            }
                            bp_wire_conns.push(Value::Object(conn));
                        }
                    }
                }
                ents_vec
            };

            // Apply upgrade_map to raw entities as well
            if !upgrade_map.is_empty() {
                for e in raw_entities.iter_mut() {
                    if let Some(nm) = e.get("name").and_then(Value::as_str).map(ToOwned::to_owned)
                        && let Some(up) = upgrade_map.get(&nm)
                        && let Some(obj) = e.as_object_mut()
                    {
                        obj.insert("name".into(), json!(up));
                    }
                }
            }
            if raw_entities.is_empty() {
                return Err(Error::Tool("blueprint/entities list is empty".into()));
            }
            if raw_entities.len() > max_entities {
                raw_entities.truncate(max_entities);
            }

            // Pre-plan in Lua: coverage check, idempotent already-built filter, TSP order, obstacles, BOM
            let mut plan_args = Map::new();
            plan_args.insert("action".into(), json!("blueprint_plan"));
            plan_args.insert("agent_id".into(), json!(agent_id.clone()));
            plan_args.insert("entities".into(), Value::Array(raw_entities.clone()));
            let plan = svc.snip("ai_robot_orders", plan_args, None).await?;
            if plan.get("ok").and_then(Value::as_bool) != Some(true) {
                return Ok(ToolOutput::Json(plan));
            }
            let covered = plan.pointer("/construction_coverage/covered").and_then(Value::as_bool).unwrap_or(false);
            let bots = plan.pointer("/construction_coverage/construction_robots").and_then(Value::as_u64).unwrap_or(0);

            if mode == "ghosts" || (mode == "auto" && covered && (bots > 0 || fire_and_forget)) {
                // Delegate cleanly to construction robots via fair-play ghosts only!
                let has_bp_str = bp_str_opt.is_some();
                let final_bp = if let Some(s) = bp_str_opt {
                    s
                } else {
                    // Build a temporary blueprint from raw_entities anchored at their bounding center
                    let cx = plan.pointer("/center/x").and_then(Value::as_f64).unwrap_or(0.0);
                    let cy = plan.pointer("/center/y").and_then(Value::as_f64).unwrap_or(0.0);
                    let rel_ents: Vec<Value> = raw_entities
                        .iter()
                        .filter_map(|e| {
                            let mut obj = e.as_object()?.clone();
                            let x = obj.get("x")?.as_f64()?;
                            let y = obj.get("y")?.as_f64()?;
                            obj.insert("x".into(), json!(x - cx));
                            obj.insert("y".into(), json!(y - cy));
                            Some(Value::Object(obj))
                        })
                        .collect();
                    let ver = svc.blueprint_version(None)?;
                    let bp_obj = crate::blueprint::create_blueprint(
                        &rel_ents,
                        crate::blueprint::CreateBlueprintOpts {
                            label: Some("AI Blueprint"),
                            version: ver,
                            check_overlap: false,
                            ..Default::default()
                        },
                    )?;
                    crate::blueprint::encode(&bp_obj)?
                };
                let (gx, gy) = if has_bp_str {
                    (
                        anchor_x.or_else(|| plan.pointer("/center/x").and_then(Value::as_f64)).unwrap_or(0.0),
                        anchor_y.or_else(|| plan.pointer("/center/y").and_then(Value::as_f64)).unwrap_or(0.0),
                    )
                } else {
                    (
                        plan.pointer("/center/x").and_then(Value::as_f64).unwrap_or(0.0),
                        plan.pointer("/center/y").and_then(Value::as_f64).unwrap_or(0.0),
                    )
                };
                let mut gh_args = Map::new();
                gh_args.insert("action".into(), json!("place_ghosts"));
                gh_args.insert("blueprint_string".into(), json!(final_bp));
                gh_args.insert("x".into(), json!(gx));
                gh_args.insert("y".into(), json!(gy));
                if clear_obstacles {
                    gh_args.insert("clear_obstacles".into(), json!(true));
                }
                if let Some(rb) = args.get("replace_belt") {
                    gh_args.insert("replace_belt".into(), rb.clone());
                }
                let belt_mods: Vec<Value> = raw_entities
                    .iter()
                    .filter(|e| {
                        e.get("name").and_then(Value::as_str).is_some_and(|n| {
                            n.contains("splitter") || n.contains("underground-belt")
                        })
                    })
                    .cloned()
                    .collect();
                if !belt_mods.is_empty() {
                    gh_args.insert("belt_modifier_targets".into(), Value::Array(belt_mods));
                }
                if let Some(d) = args.get("direction") {
                    gh_args.insert("direction".into(), d.clone());
                }
                let gh = svc.snip("ai_agent", gh_args, None).await?;
                let placed_gh = gh.get("ghosts_placed").and_then(Value::as_u64).unwrap_or(0);
                let decon_belts = gh.get("deconstruct_belts_ordered").and_then(Value::as_u64).unwrap_or(0);
                let wires_conn = gh.get("wires_connected").and_then(Value::as_u64).unwrap_or(0);
                let total_req = plan.get("total_requested").and_then(Value::as_u64).unwrap_or(0);
                let already_b = plan.get("already_built").and_then(Value::as_u64).unwrap_or(0);
                let already_g = plan.get("already_ghosted").and_then(Value::as_u64).unwrap_or(0);
                let blocked_cnt = total_req.saturating_sub(already_b.saturating_add(already_g).saturating_add(placed_gh));
                let is_fully_blocked = blocked_cnt > 0 && placed_gh == 0 && wires_conn == 0;
                let area_val = plan.get("area").cloned();
                let order_id = if (fire_and_forget || placed_gh > 0 || already_g > 0)
                    && let Some(ref av) = area_val
                    && let (Some(lx), Some(ly), Some(rx), Some(ry)) = (
                        av.pointer("/left_top/x").and_then(Value::as_f64),
                        av.pointer("/left_top/y").and_then(Value::as_f64),
                        av.pointer("/right_bottom/x").and_then(Value::as_f64),
                        av.pointer("/right_bottom/y").and_then(Value::as_f64),
                    )
                {
                    let surf = args
                        .get("surface")
                        .and_then(Value::as_str)
                        .unwrap_or("nauvis")
                        .to_owned();
                    Some(svc.record_ghost_order(
                        surf,
                        (lx, ly),
                        (rx, ry),
                        total_req,
                        placed_gh,
                        already_b,
                    ))
                } else {
                    None
                };
                let mode_used = if fire_and_forget {
                    "ghosts_fire_and_forget"
                } else if clear_obstacles {
                    "ghosts_forced_for_construction_robots"
                } else {
                    "ghosts_for_construction_robots"
                };
                let mut out = json!({
                    "ok": gh.get("ok").and_then(Value::as_bool).unwrap_or(false) && !is_fully_blocked,
                    "mode_used": mode_used,
                    "total_requested": plan.get("total_requested"),
                    "ghosts_placed": gh.get("ghosts_placed"),
                    "already_built": plan.get("already_built"),
                    "already_ghosted": already_g,
                    "bom": plan.get("bom"),
                    "construction_coverage": plan.get("construction_coverage"),
                });
                if let Some(ref av) = area_val && let Some(obj) = out.as_object_mut() {
                    obj.insert("area".into(), av.clone());
                }
                if let Some(ref oid) = order_id && let Some(obj) = out.as_object_mut() {
                    obj.insert("order_id".into(), json!(oid));
                    if fire_and_forget {
                        obj.insert("fire_and_forget".into(), json!(true));
                        obj.insert(
                            "verify_hint".into(),
                            json!(format!(
                                "Ghosts stamped asynchronously — move straight to the next module and call get_ghost_progress(order_id='{oid}') later to verify completion."
                            )),
                        );
                    }
                }
                if decon_belts > 0 && let Some(obj) = out.as_object_mut() {
                    obj.insert("deconstruct_belts_ordered".into(), json!(decon_belts));
                }
                if is_fully_blocked && let Some(obj) = out.as_object_mut() {
                    obj.insert("reason".into(), json!("blueprint_blocked"));
                    obj.insert("blocked_count".into(), json!(blocked_cnt));
                    if let Some(obs) = plan.get("obstacles").filter(|v| v.as_array().is_some_and(|a| !a.is_empty())) {
                        obj.insert("obstacles".into(), obs.clone());
                    }
                    if let Some(blks) = plan.get("blocking_entities").filter(|v| v.as_array().is_some_and(|a| !a.is_empty())) {
                        obj.insert("blocking_entities".into(), blks.clone());
                    }
                    obj.insert(
                        "action_nudge".into(),
                        json!(format!(
                            "BLOCKED BLUEPRINT: 0 ghosts placed ({blocked_cnt}/{total_req} entities blocked by trees, rocks, colliding entities, or unbuildable tiles) — pass clear_obstacles=true (vanilla Shift+Click forced ghost mode to auto-mark trees/rocks for deconstruction), or inspect `obstacles`/`blocking_entities` and clear/relocate via ai_order_deconstruct/find_build_site; do NOT retry the exact same blocked call!"
                        )),
                    );
                }
                if (wires_conn > 0 || !bp_wire_conns.is_empty())
                    && let Some(obj) = out.as_object_mut()
                {
                    if !bp_wire_conns.is_empty() {
                        obj.insert("wires_in_blueprint".into(), json!(bp_wire_conns.len()));
                    }
                    if wires_conn > 0 {
                        obj.insert("wires_connected".into(), json!(wires_conn));
                    }
                }
                if bots == 0 && placed_gh > 0 && let Some(obj) = out.as_object_mut() {
                    obj.insert("empty_roboport_warning".into(), json!(true));
                    obj.insert(
                        "action_nudge".into(),
                        json!(format!(
                            "WARNING: Placed {placed_gh} ghost(s) in a roboport network with 0 construction-robots! Ghosts will sit unbuilt until you insert construction-robot(s) into a roboport via ai_transfer (or call ai_build_blueprint with mode='auto'/'hand' to build physically from backpack)."
                        )),
                    );
                }
                out
            } else {
                svc.ai_agent_active.store(true, Ordering::Relaxed);
                let mut cleared_obs: usize = 0;
                if clear_obstacles
                    && let Some(obs_arr) = plan.get("obstacles").and_then(Value::as_array)
                {
                    for ob in obs_arr.iter().take(16) {
                        if let (Some(ox), Some(oy)) = (ob.get("x").and_then(Value::as_f64), ob.get("y").and_then(Value::as_f64)) {
                            let mut m_args = Map::new();
                            m_args.insert("agent_id".into(), json!(agent_id.clone()));
                            m_args.insert("x".into(), json!(ox));
                            m_args.insert("y".into(), json!(oy));
                            if let Some(on) = ob.get("name").and_then(Value::as_str) {
                                m_args.insert("name".into(), json!(on));
                            }
                            m_args.insert("count".into(), json!(1));
                            m_args.insert("auto_walk".into(), json!(true));
                            m_args.insert("timeout_secs".into(), json!(12.0));
                            if let Ok(ToolOutput::Json(mr)) = Box::pin(dispatch(svc, "ai_mine", m_args)).await
                                && mr.get("ok").and_then(Value::as_bool) == Some(true)
                            {
                                cleared_obs += 1;
                            }
                        }
                    }
                }
                let pending = plan.get("ordered_entities").and_then(Value::as_array).cloned().unwrap_or_default();
                let mut placed_total = 0u64;
                let mut already_extra = 0u64;
                let mut failed_samples: Vec<Value> = Vec::new();
                let mut consumed_total: BTreeMap<String, u64> = BTreeMap::new();
                let mut missing_items: BTreeMap<String, u64> = BTreeMap::new();

                for chunk in pending.chunks(MAX_BATCH_PLACE) {
                    let mut p_args = Map::new();
                    p_args.insert("agent_id".into(), json!(agent_id.clone()));
                    p_args.insert("entities".into(), Value::Array(chunk.to_vec()));
                    p_args.insert("auto_walk".into(), json!(true));
                    if replace_existing {
                        p_args.insert("replace_existing".into(), json!(true));
                    }
                    if let Some(ref h) = hud_note {
                        p_args.insert("hud".into(), json!(h));
                    }
                    let ToolOutput::Json(pr) = Box::pin(dispatch(svc, "ai_place", p_args)).await? else {
                        continue;
                    };
                    placed_total += pr.get("placed_count").and_then(Value::as_u64).unwrap_or(0);
                    already_extra += pr.get("already_placed_count").and_then(Value::as_u64).unwrap_or(0);
                    if let Some(cons) = pr.get("consumed").and_then(Value::as_object) {
                        for (k, v) in cons {
                            *consumed_total.entry(k.clone()).or_insert(0) += v.as_u64().unwrap_or(0);
                        }
                    }
                    if let Some(farr) = pr.get("failed").and_then(Value::as_array) {
                        for f in farr {
                            if f.get("reason").and_then(Value::as_str) == Some("missing_item") {
                                if let Some(it) = f.get("item").and_then(Value::as_str) {
                                    let req = f.get("required").and_then(Value::as_u64).unwrap_or(1);
                                    *missing_items.entry(it.to_owned()).or_insert(0) += req;
                                }
                            } else if f.get("reason").and_then(Value::as_str) != Some("already_placed") && failed_samples.len() < 12 {
                                failed_samples.push(f.clone());
                            }
                        }
                    }
                }

                // Apply Factorio 2.0 blueprint wires in hand mode via fair-play `ai_wire`
                // (respects real character reach + auto_walk + native max wire distance; idempotent!).
                let mut wires_connected = 0u64;
                let mut wires_already = 0u64;
                let mut wires_failed: Vec<Value> = Vec::new();
                if !bp_wire_conns.is_empty() {
                    let mut w_args = Map::new();
                    w_args.insert("agent_id".into(), json!(agent_id.clone()));
                    w_args.insert("connections".into(), Value::Array(bp_wire_conns.clone()));
                    w_args.insert("auto_walk".into(), json!(true));
                    if let Some(ref h) = hud_note {
                        w_args.insert("hud".into(), json!(h));
                    }
                    if let Ok(ToolOutput::Json(wr)) = Box::pin(dispatch(svc, "ai_wire", w_args)).await {
                        if let Some(rarr) = wr.get("results").and_then(Value::as_array) {
                            for r in rarr {
                                if r.get("already_connected").and_then(Value::as_bool) == Some(true) {
                                    wires_already += 1;
                                } else {
                                    wires_connected += 1;
                                }
                            }
                        }
                        if let Some(farr) = wr.get("failed").and_then(Value::as_array) {
                            for f in farr.iter().take(8) {
                                wires_failed.push(f.clone());
                            }
                        }
                    }
                }

                let already_total = plan.get("already_built").and_then(Value::as_u64).unwrap_or(0) + already_extra;
                let ok_all = missing_items.is_empty() && failed_samples.is_empty() && wires_failed.is_empty();
                let mut out = json!({
                    "ok": ok_all,
                    "mode_used": "hand_tsp",
                    "total_requested": plan.get("total_requested"),
                    "already_built": already_total,
                    "placed_count": placed_total,
                    "obstacles_cleared": cleared_obs,
                    "consumed": consumed_total,
                    "missing_items": missing_items,
                    "failed_count": failed_samples.len(),
                    "failed_samples": failed_samples,
                    "construction_coverage": plan.get("construction_coverage"),
                    "hint": if !missing_items.is_empty() {
                        Some("Missing items in backpack — call ai_fetch_items(items=missing_items) to pull from mall chests or ai_craft them, then re-run ai_build_blueprint (idempotent resume!).")
                    } else {
                        None
                    },
                });
                if !bp_wire_conns.is_empty()
                    && let Some(obj) = out.as_object_mut()
                {
                    obj.insert("wires_in_blueprint".into(), json!(bp_wire_conns.len()));
                    obj.insert("wires_connected".into(), json!(wires_connected));
                    if wires_already > 0 {
                        obj.insert("wires_already_connected".into(), json!(wires_already));
                    }
                    if !wires_failed.is_empty() {
                        obj.insert("wires_failed_count".into(), json!(wires_failed.len()));
                        obj.insert("wires_failed".into(), Value::Array(wires_failed));
                    }
                }
                out
            }
        }
        "ai_fetch_items" => {
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            svc.ai_agent_active.store(true, Ordering::Relaxed);
            let mut items_map: Map<String, Value> = Map::new();
            let mut auto_round_to_stacks = false;
            match args.get("items") {
                Some(Value::Object(obj)) => {
                    for (k, v) in obj {
                        if v.is_null() {
                            items_map.insert(k.clone(), json!(1));
                            auto_round_to_stacks = true;
                        } else {
                            items_map.insert(k.clone(), v.clone());
                        }
                    }
                }
                Some(Value::Array(arr)) => {
                    for el in arr {
                        if let Some(nm) = el.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            items_map.insert(nm.to_owned(), json!(1));
                            auto_round_to_stacks = true;
                        }
                    }
                }
                _ => {}
            }
            if items_map.is_empty() && (args.get("blueprint_string").is_some() || args.get("library_path").is_some()) {
                let bp_str = svc.resolve_bp(
                    str_opt(&args, "blueprint_string"),
                    str_opt(&args, "library_path"),
                )?;
                let decoded = crate::blueprint::decode(&bp_str)?;
                let upgrade_map: BTreeMap<String, String> = args
                    .get("upgrade_map")
                    .and_then(Value::as_object)
                    .map(|m| {
                        m.iter()
                            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut bom: BTreeMap<String, u64> = BTreeMap::new();
                if let Some(ents) = decoded.pointer("/blueprint/entities").and_then(Value::as_array) {
                    for e in ents {
                        if let Some(nm) = e.get("name").and_then(Value::as_str) {
                            let target = upgrade_map.get(nm).map(String::as_str).unwrap_or(nm);
                            *bom.entry(target.to_owned()).or_insert(0) += 1;
                        }
                    }
                }
                for (k, v) in bom {
                    items_map.insert(k, json!(v));
                }
            }
            if items_map.is_empty() {
                return Err(Error::Tool("ai_fetch_items requires `items: {name: count}` or `items: [\"name\", ...]` or `blueprint_string` / `library_path`".into()));
            }
            let mut plan_args = Map::new();
            plan_args.insert("action".into(), json!("fetch_plan"));
            plan_args.insert("agent_id".into(), json!(agent_id.clone()));
            plan_args.insert("items".into(), Value::Object(items_map));
            if let Some(r) = args.get("radius") {
                plan_args.insert("radius".into(), r.clone());
            }
            for k in ["skip_feeder_chests", "allow_assembler_output_fallback", "exclude_unit_numbers", "exclude_positions", "round_to_stacks", "min_stacks", "extra_stacks"] {
                if let Some(v) = args.get(k) {
                    plan_args.insert(k.into(), v.clone());
                }
            }
            if auto_round_to_stacks && !plan_args.contains_key("round_to_stacks") {
                plan_args.insert("round_to_stacks".into(), json!(true));
            }
            let plan = svc.snip("ai_sweeps", plan_args, None).await?;
            let stops = plan.get("stops").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut fetched: BTreeMap<String, i64> = BTreeMap::new();
            let mut stops_walked = 0usize;
            let mut backpack_full = false;
            let mut last_inv = Value::Null;
            let mut aborted_walk: Option<Value> = None;

            for st in &stops {
                let mut t_args = Map::new();
                t_args.insert("agent_id".into(), json!(agent_id.clone()));
                if let Some(u) = st.get("unit_number") {
                    t_args.insert("unit_number".into(), u.clone());
                }
                if let Some(tk) = st.get("take") {
                    t_args.insert("take".into(), tk.clone());
                }
                t_args.insert("auto_walk".into(), json!(true));
                if let Some(ref h) = hud_note {
                    t_args.insert("hud".into(), json!(h));
                }
                if let Ok(ToolOutput::Json(tr)) = Box::pin(dispatch(svc, "ai_transfer", t_args)).await {
                    if let Some(wf) = tr.get("walk_failure") {
                        let wreason = wf.get("reason").and_then(Value::as_str).unwrap_or("walk_failed");
                        if matches!(
                            wreason,
                            "took_damage" | "enemy_proximity_brake" | "unsafe_enemy_detour" | "off_course_brake" | "no_walkable_path_found"
                        ) {
                            aborted_walk = Some(wf.clone());
                            if let Some(inv) = tr.get("inventory") {
                                last_inv = inv.clone();
                            }
                            break;
                        }
                    }
                    stops_walked += 1;
                    if let Some(taken) = tr.get("taken").and_then(Value::as_object) {
                        for (k, v) in taken {
                            *fetched.entry(k.clone()).or_insert(0) += v.as_i64().unwrap_or(0);
                        }
                    }
                    if tr.get("backpack_full").and_then(Value::as_bool) == Some(true) {
                        backpack_full = true;
                        if let Some(inv) = tr.get("inventory") {
                            last_inv = inv.clone();
                        }
                        break;
                    }
                    if let Some(inv) = tr.get("inventory") {
                        last_inv = inv.clone();
                    }
                }
            }
            if last_inv.is_null() {
                let mut st_args = Map::new();
                st_args.insert("agent_id".into(), json!(agent_id));
                if let Ok(s_res) = svc.snip("ai_status", st_args, None).await {
                    last_inv = s_res.get("inventory").cloned().unwrap_or(Value::Null);
                }
            }
            let mut out = json!({
                "ok": aborted_walk.is_none(),
                "already_satisfied": plan.get("already_satisfied"),
                "already_had": plan.get("already_had"),
                "fetched": fetched,
                "still_missing": plan.get("still_missing"),
                "stops_walked": stops_walked,
                "backpack_full": backpack_full,
                "inventory": last_inv,
            });
            if let Some(obj) = out.as_object_mut() {
                for k in ["rounded_up", "machine_output_stops", "skipped_unsafe_chests", "skipped_feeder_chests", "skipped_excluded_chests"] {
                    if let Some(skip) = plan.get(k).filter(|v| !v.is_null()) {
                        obj.insert(k.into(), skip.clone());
                    }
                }
                if let Some(wf) = aborted_walk {
                    if let Some(r) = wf.get("reason") {
                        obj.insert("reason".into(), r.clone());
                    }
                    obj.insert("walk_failure".into(), wf);
                    obj.insert(
                        "hint".into(),
                        json!("ai_fetch_items aborted immediately due to walk safety guard (enemy proximity / damage / unsafe detour). Inspect `walk_failure` and walk via safe base waypoints."),
                    );
                }
            }
            out
        }
        "ai_maintenance_sweep" => {
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            svc.ai_agent_active.store(true, Ordering::Relaxed);
            args.insert("action".into(), json!("maint_plan"));
            args.insert("agent_id".into(), json!(agent_id.clone()));
            let plan = svc.snip("ai_sweeps", args, None).await?;
            let tasks = plan.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();

            let mut boilers_refueled = 0usize;
            let mut turrets_restocked = 0usize;
            let mut entities_repaired = 0usize;
            let mut inserters_unjammed = 0usize;
            let mut belts_flushed = 0usize;
            let mut executed = 0usize;
            let mut aborted_walk: Option<Value> = None;

            for tk in &tasks {
                let kind = tk.get("kind").and_then(Value::as_str).unwrap_or("");
                let Some(un) = tk.get("unit_number") else { continue };
                match kind {
                    "refuel_boiler" | "restock_turret" => {
                        let mut t_args = Map::new();
                        t_args.insert("agent_id".into(), json!(agent_id.clone()));
                        t_args.insert("unit_number".into(), un.clone());
                        if let Some(put) = tk.get("put") {
                            t_args.insert("put".into(), put.clone());
                        }
                        t_args.insert("auto_walk".into(), json!(true));
                        if let Some(ref h) = hud_note {
                            t_args.insert("hud".into(), json!(h));
                        }
                        if let Ok(ToolOutput::Json(r)) = Box::pin(dispatch(svc, "ai_transfer", t_args)).await {
                            if let Some(wf) = walk_safety_abort(&r) {
                                aborted_walk = Some(wf);
                                break;
                            }
                            if r.get("ok").and_then(Value::as_bool) == Some(true) {
                                executed += 1;
                                if kind == "refuel_boiler" {
                                    boilers_refueled += 1;
                                } else {
                                    turrets_restocked += 1;
                                }
                            }
                        }
                    }
                    "repair" => {
                        let mut r_args = Map::new();
                        r_args.insert("agent_id".into(), json!(agent_id.clone()));
                        r_args.insert("unit_number".into(), un.clone());
                        r_args.insert("auto_walk".into(), json!(true));
                        if let Some(ref h) = hud_note {
                            r_args.insert("hud".into(), json!(h));
                        }
                        if let Ok(ToolOutput::Json(r)) = Box::pin(dispatch(svc, "ai_repair", r_args)).await {
                            if let Some(wf) = walk_safety_abort(&r) {
                                aborted_walk = Some(wf);
                                break;
                            }
                            if r.get("ok").and_then(Value::as_bool) == Some(true) {
                                executed += 1;
                                entities_repaired += 1;
                            }
                        }
                    }
                    "unjam_inserter" => {
                        let mut t_args = Map::new();
                        t_args.insert("agent_id".into(), json!(agent_id.clone()));
                        t_args.insert("unit_number".into(), un.clone());
                        t_args.insert("take_all".into(), json!(true));
                        t_args.insert("auto_walk".into(), json!(true));
                        if let Ok(ToolOutput::Json(r)) = Box::pin(dispatch(svc, "ai_transfer", t_args)).await {
                            if let Some(wf) = walk_safety_abort(&r) {
                                aborted_walk = Some(wf);
                                break;
                            }
                            if r.get("ok").and_then(Value::as_bool) == Some(true) {
                                executed += 1;
                                inserters_unjammed += 1;
                            }
                        }
                    }
                    "flush_belt" => {
                        let mut t_args = Map::new();
                        t_args.insert("agent_id".into(), json!(agent_id.clone()));
                        t_args.insert("unit_number".into(), un.clone());
                        if let Some(items) = tk.get("items") {
                            t_args.insert("items".into(), items.clone());
                        }
                        t_args.insert("auto_walk".into(), json!(true));
                        if let Ok(ToolOutput::Json(r)) = Box::pin(dispatch(svc, "ai_transfer", t_args)).await {
                            if let Some(wf) = walk_safety_abort(&r) {
                                aborted_walk = Some(wf);
                                break;
                            }
                            if r.get("ok").and_then(Value::as_bool) == Some(true) {
                                executed += 1;
                                belts_flushed += 1;
                            }
                        }
                    }
                    _ => {}
                }
            }

            let mut out = json!({
                "ok": aborted_walk.is_none(),
                "total_issues_found": plan.get("total_found"),
                "executed_count": executed,
                "boilers_refueled": boilers_refueled,
                "turrets_restocked": turrets_restocked,
                "entities_repaired": entities_repaired,
                "inserters_unjammed": inserters_unjammed,
                "belts_flushed": belts_flushed,
                "skipped_missing_supplies": plan.get("skipped_missing_supplies"),
            });
            if let Some(obj) = out.as_object_mut() {
                for key in [
                    "skipped_bot_covered_repairs",
                    "skipped_low_value_far_repairs",
                    "bot_network_repair_gaps",
                ] {
                    if let Some(v) = plan.get(key)
                        && !v.is_null()
                    {
                        obj.insert(key.into(), v.clone());
                    }
                }
            }
            if let Some(wf) = aborted_walk
                && let Some(obj) = out.as_object_mut()
            {
                if let Some(r) = wf.get("reason") {
                    obj.insert("reason".into(), r.clone());
                }
                obj.insert("walk_failure".into(), wf);
            }
            out
        }
        "ai_flush_belt" => {
            svc.ai_agent_active.store(true, Ordering::Relaxed);
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            let remove_items = args.get("remove_items").cloned();
            let keep_items = args.get("keep_items").cloned();
            let lane = args.get("lane").cloned();
            args.insert("action".into(), json!("flush_plan"));
            args.insert("agent_id".into(), json!(agent_id.clone()));
            let plan = svc.snip("ai_sweeps", args, None).await?;
            if plan.get("ok").and_then(Value::as_bool) != Some(true) {
                return Ok(ToolOutput::Json(plan));
            }
            let mut remaining = plan.get("targets").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut total_removed: BTreeMap<String, i64> = BTreeMap::new();
            let mut belts_cleaned = 0usize;
            let mut backpack_full = false;
            let mut cur_x = plan.pointer("/agent_position/x").and_then(Value::as_f64);
            let mut cur_y = plan.pointer("/agent_position/y").and_then(Value::as_f64);
            let mut reach_d = plan.get("reach_distance").and_then(Value::as_f64).unwrap_or(10.0);

            // Cluster dirty belts into reach-sized batches so 15 adjacent dirty belts execute in
            // ONE O(1)-lookup Lua call instead of 15 separate full-map RCON round-trips!
            let mut safety_iters = 0usize;
            while !remaining.is_empty() && !backpack_full && safety_iters < 40 {
                safety_iters += 1;
                let (mut in_reach, mut far): (Vec<Value>, Vec<Value>) = match (cur_x, cur_y) {
                    (Some(cx), Some(cy)) => {
                        let r2 = (reach_d + 0.75) * (reach_d + 0.75);
                        remaining.into_iter().partition(|t| {
                            if let (Some(tx), Some(ty)) = (t.get("x").and_then(Value::as_f64), t.get("y").and_then(Value::as_f64)) {
                                (tx - cx).powi(2) + (ty - cy).powi(2) <= r2
                            } else {
                                true
                            }
                        })
                    }
                    _ => (remaining, Vec::new()),
                };

                if in_reach.is_empty() {
                    // Walk once to the nearest remaining dirty belt, then partition again for a batched flush.
                    let Some(first_far) = far.first() else { break };
                    let Some(tx) = first_far.get("x").and_then(Value::as_f64) else { break };
                    let Some(ty) = first_far.get("y").and_then(Value::as_f64) else { break };
                    let dist = match (cur_x, cur_y) {
                        (Some(cx), Some(cy)) => ((tx - cx).powi(2) + (ty - cy).powi(2)).sqrt(),
                        _ => 25.0,
                    };
                    let wres = walk_loop(
                        svc,
                        &agent_id,
                        tx,
                        ty,
                        6.5,
                        ((dist / 4.5) + 12.0).clamp(15.0, 90.0),
                        hud_note.as_deref(),
                    )
                    .await?;
                    if let (Some(nx), Some(ny)) = (
                        wres.pointer("/position/x").and_then(Value::as_f64),
                        wres.pointer("/position/y").and_then(Value::as_f64),
                    ) {
                        cur_x = Some(nx);
                        cur_y = Some(ny);
                    }
                    let (now_in, still_far): (Vec<Value>, Vec<Value>) = match (cur_x, cur_y) {
                        (Some(cx), Some(cy)) => {
                            let r2 = (reach_d + 0.9) * (reach_d + 0.9);
                            far.into_iter().partition(|t| {
                                if let (Some(bx), Some(by)) = (t.get("x").and_then(Value::as_f64), t.get("y").and_then(Value::as_f64)) {
                                    (bx - cx).powi(2) + (by - cy).powi(2) <= r2
                                } else {
                                    true
                                }
                            })
                        }
                        _ => (far, Vec::new()),
                    };
                    if now_in.is_empty() {
                        // Walk stopped short (e.g. obstacle or enemy safety brake); stop cleanly without spinning.
                        break;
                    }
                    in_reach = now_in;
                    far = still_far;
                }

                let mut f_args = Map::new();
                f_args.insert("action".into(), json!("flush_batch"));
                f_args.insert("agent_id".into(), json!(agent_id.clone()));
                f_args.insert("targets".into(), Value::Array(in_reach));
                if let Some(ref ri) = remove_items {
                    f_args.insert("remove_items".into(), ri.clone());
                }
                if let Some(ref ki) = keep_items {
                    f_args.insert("keep_items".into(), ki.clone());
                }
                if let Some(ref ln) = lane {
                    f_args.insert("lane".into(), ln.clone());
                }
                let res = svc.snip("ai_sweeps", f_args, None).await?;
                if let (Some(nx), Some(ny)) = (
                    res.pointer("/agent_position/x").and_then(Value::as_f64),
                    res.pointer("/agent_position/y").and_then(Value::as_f64),
                ) {
                    cur_x = Some(nx);
                    cur_y = Some(ny);
                }
                if let Some(rd) = res.get("reach_distance").and_then(Value::as_f64) {
                    reach_d = rd;
                }
                if res.get("ok").and_then(Value::as_bool) == Some(true) {
                    belts_cleaned += res.get("belts_cleaned").and_then(Value::as_u64).unwrap_or(0) as usize;
                    if let Some(tm) = res.get("taken").and_then(Value::as_object) {
                        for (k, v) in tm {
                            *total_removed.entry(k.clone()).or_insert(0) += v.as_i64().unwrap_or(0);
                        }
                    }
                    if res.get("backpack_full").and_then(Value::as_bool) == Some(true) {
                        backpack_full = true;
                        break;
                    }
                }
                remaining = far;
            }

            json!({
                "ok": true,
                "scanned_belts": plan.get("scanned_belts"),
                "dirty_belts_found": plan.get("dirty_belts_count"),
                "belts_cleaned": belts_cleaned,
                "removed_to_backpack": total_removed,
                "backpack_full": backpack_full,
                "est_walk_secs": plan.get("est_walk_secs"),
            })
        }
        "ai_equip" => {
            svc.ai_agent_active.store(true, Ordering::Relaxed);
            args.insert("action".into(), json!("equip"));
            args.insert("agent_id".into(), json!(agent_id));
            svc.snip("ai_combat", args, None).await?
        }
        "ai_use_item" => {
            svc.ai_agent_active.store(true, Ordering::Relaxed);
            args.insert("action".into(), json!("use_item"));
            args.insert("agent_id".into(), json!(agent_id));
            svc.snip("ai_combat", args, None).await?
        }
        "ai_shoot" => {
            svc.ai_agent_active.store(true, Ordering::Relaxed);
            let max_dur = f64_or(&args, "duration_secs", 2.5).clamp(0.25, 15.0);
            args.insert("action".into(), json!("shoot_start"));
            args.insert("agent_id".into(), json!(agent_id.clone()));
            let start = svc.snip("ai_combat", args, None).await?;
            if start.get("ok").and_then(Value::as_bool) != Some(true) {
                return Ok(ToolOutput::Json(start));
            }
            let deadline = Instant::now() + Duration::from_secs_f64(max_dur + 1.5);
            let mut final_res;
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let mut p_args = Map::new();
                p_args.insert("action".into(), json!("shoot_poll"));
                p_args.insert("agent_id".into(), json!(agent_id.clone()));
                let poll = svc.snip("ai_combat", p_args, None).await?;
                if poll.get("done").and_then(Value::as_bool) == Some(true) {
                    final_res = poll;
                    break;
                }
                if Instant::now() >= deadline {
                    let mut s_args = Map::new();
                    s_args.insert("action".into(), json!("shoot_stop"));
                    s_args.insert("agent_id".into(), json!(agent_id.clone()));
                    let _ = svc.snip("ai_combat", s_args, None).await;
                    final_res = poll;
                    if let Some(obj) = final_res.as_object_mut() {
                        obj.insert("done".into(), json!(true));
                        obj.insert("stopped_reason".into(), json!("duration_complete"));
                    }
                    break;
                }
            }
            final_res
        }
        "ai_clear_area" => {
            svc.ai_agent_active.store(true, Ordering::Relaxed);
            let hud_note = str_opt(&args, "hud").map(ToOwned::to_owned);
            let stop_on_full = bool_or(&args, "stop_on_inventory_full", true);
            let enemy_guard = bool_or(&args, "enemy_guard", true);
            let overall_timeout = if let Some(ms) = args.get("max_duration_ms").and_then(Value::as_f64) {
                (ms / 1000.0).clamp(1.0, 180.0)
            } else {
                f64_or(&args, "timeout_secs", 90.0).clamp(5.0, 180.0)
            };
            let t0 = Instant::now();
            let deadline = t0 + Duration::from_secs_f64(overall_timeout);

            let mut plan_args = args.clone();
            plan_args.insert("action".into(), json!("clear_plan"));
            plan_args.insert("agent_id".into(), json!(agent_id.clone()));
            let plan = svc.snip("obstacles", plan_args, None).await?;
            if plan.get("ok").and_then(Value::as_bool) != Some(true) {
                return Ok(ToolOutput::Json(plan));
            }

            let manual_targets = plan
                .get("manual_targets")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let robot_marked = plan.get("robot_marked_count").and_then(Value::as_u64).unwrap_or(0);
            let already_marked = plan.get("already_marked_count").and_then(Value::as_u64).unwrap_or(0);
            let agent_active = plan.get("agent_active").and_then(Value::as_bool).unwrap_or(false);

            if !manual_targets.is_empty() && !agent_active {
                return Ok(ToolOutput::Json(json!({
                    "ok": false,
                    "reason": "ai_engineer_not_spawned",
                    "robot_marked_count": robot_marked,
                    "already_marked_count": already_marked,
                    "remaining_count": manual_targets.len(),
                    "hint": "Call ai_spawn first before manually clearing obstacles outside construction roboport coverage.",
                })));
            }

            if stop_on_full
                && !manual_targets.is_empty()
                && plan.get("player_free_slots").and_then(Value::as_u64) == Some(0)
            {
                return Ok(ToolOutput::Json(json!({
                    "ok": false,
                    "reason": "backpack_full",
                    "padded_area": plan.get("padded_area"),
                    "scanned_total": plan.get("scanned_total"),
                    "robot_marked_count": robot_marked,
                    "already_marked_count": already_marked,
                    "mined_count": 0,
                    "remaining_count": manual_targets.len(),
                    "backpack_full": true,
                    "stopped_reason": "backpack_full",
                    "hint": "AI Engineer backpack has 0 empty slots; deposit wood/stone into a chest before clearing obstacles.",
                })));
            }

            let mut mined_count = 0usize;
            let mut failed_count = 0usize;
            let mut gained: BTreeMap<String, i64> = BTreeMap::new();
            let mut backpack_full = false;
            let mut stopped_reason: Option<String> = None;
            let mut walk_failure: Option<Value> = None;
            let mut processed_idx = 0usize;

            for (idx, tgt) in manual_targets.iter().enumerate() {
                if Instant::now() >= deadline {
                    stopped_reason = Some("timeout_reached".into());
                    break;
                }
                processed_idx = idx + 1;
                let Some(tx) = tgt.get("x").and_then(Value::as_f64) else { continue };
                let Some(ty) = tgt.get("y").and_then(Value::as_f64) else { continue };
                let rem_secs = deadline
                    .saturating_duration_since(Instant::now())
                    .as_secs_f64()
                    .clamp(3.0, 20.0);
                let mut m_args = Map::new();
                m_args.insert("agent_id".into(), json!(agent_id.clone()));
                m_args.insert("x".into(), json!(tx));
                m_args.insert("y".into(), json!(ty));
                if let Some(nm) = tgt.get("name").and_then(Value::as_str) {
                    m_args.insert("name".into(), json!(nm));
                }
                m_args.insert("exact".into(), json!(true));
                m_args.insert("count".into(), json!(1));
                m_args.insert("auto_walk".into(), json!(true));
                m_args.insert("timeout_secs".into(), json!(rem_secs));
                if let Some(ref h) = hud_note {
                    m_args.insert("hud".into(), json!(h));
                }

                match Box::pin(dispatch(svc, "ai_mine", m_args)).await {
                    Ok(ToolOutput::Json(mr)) => {
                        if enemy_guard
                            && let Some(wf) = walk_safety_abort(&mr)
                        {
                            stopped_reason = wf
                                .get("reason")
                                .and_then(Value::as_str)
                                .map(ToOwned::to_owned)
                                .or_else(|| Some("enemy_guard_abort".into()));
                            walk_failure = Some(wf);
                            break;
                        }
                        if mr.get("ok").and_then(Value::as_bool) == Some(true) {
                            mined_count += 1;
                            if let Some(gm) = mr.get("gained").and_then(Value::as_object) {
                                for (k, v) in gm {
                                    *gained.entry(k.clone()).or_insert(0) += v.as_i64().unwrap_or(0);
                                }
                            }
                        } else {
                            failed_count += 1;
                            let r = mr.get("reason").and_then(Value::as_str).unwrap_or("");
                            if r == "backpack_full" {
                                backpack_full = true;
                                if stop_on_full {
                                    stopped_reason = Some("backpack_full".into());
                                    break;
                                }
                            }
                        }
                        if stop_on_full
                            && mr.get("player_free_slots").and_then(Value::as_u64) == Some(0)
                        {
                            backpack_full = true;
                            stopped_reason = Some("backpack_full".into());
                            break;
                        }
                    }
                    _ => {
                        failed_count += 1;
                    }
                }
            }

            let manual_total = plan
                .get("manual_total")
                .and_then(Value::as_u64)
                .unwrap_or(manual_targets.len() as u64) as usize;
            let remaining_manual = manual_targets.len().saturating_sub(processed_idx)
                + manual_total.saturating_sub(manual_targets.len());
            let elapsed_secs = (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0;
            let wood_gained = gained.get("wood").copied().unwrap_or(0);
            let stone_gained = gained.get("stone").copied().unwrap_or(0);
            let ok = walk_failure.is_none() && (!backpack_full || mined_count > 0);
            let mut out = json!({
                "ok": ok,
                "padded_area": plan.get("padded_area"),
                "padding": plan.get("padding"),
                "scanned_total": plan.get("scanned_total"),
                "robot_marked_count": robot_marked,
                "already_marked_count": already_marked,
                "mined_count": mined_count,
                "failed_count": failed_count,
                "remaining_count": remaining_manual,
                "gained": gained,
                "wood_gained": wood_gained,
                "stone_gained": stone_gained,
                "cliff_count": plan.get("cliff_count"),
                "cliff_explosives_needed": plan.get("cliff_explosives_needed"),
                "backpack_full": backpack_full,
                "completed": remaining_manual == 0 && walk_failure.is_none(),
                "stopped_reason": stopped_reason.unwrap_or_else(|| "completed".into()),
                "elapsed_secs": elapsed_secs,
                "est_walk_secs": plan.get("est_walk_secs"),
            });
            if let Some(wf) = walk_failure
                && let Some(obj) = out.as_object_mut()
            {
                obj.insert("walk_failure".into(), wf);
                obj.insert(
                    "hint".into(),
                    json!("ai_clear_area aborted immediately by enemy_guard; clear nearby nests or re-run with safe corridor bounds."),
                );
            }
            out
        }
        "ai_personal_logistics" => {
            args.insert("agent_id".into(), json!(agent_id));
            svc.snip("ai_personal_logistics", args, None).await?
        }
        _ => return Err(Error::Tool(format!("unknown agent tool '{name}'"))),
    };
    Ok(ToolOutput::Json(val))
}
