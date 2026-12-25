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
            description: "Search entities in an area, multiple batched `areas` (up to 32 in 1 call), or the whole surface. Supports optional `fields` projection to shrink payloads. Without name/type filters, trees, resources, ghosts and enemies are excluded. To verify hundreds of expected blueprint placements at once without scan storms, prefer `verify_entities`.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "half size of the square area around position, in tiles" },
                    "area": area_prop(),
                    "areas": {
                        "type": "array",
                        "description": "batch up to 32 bounding areas in ONE call (each entry: {left_top, right_bottom}, {position, radius}, or [x1, y1, x2, y2]); deduplicated by entity",
                        "items": {}
                    },
                    "name": { "description": "entity prototype name(s)" },
                    "type": { "description": "entity type(s), e.g. assembling-machine, inserter, resource" },
                    "force": { "type": "string", "description": "force filter (e.g. 'player', 'enemy', 'neutral'). In fair-play mode, 'enemy' and 'neutral' are supported and strictly gated by charted/visible fog-of-war (force='enemy' automatically includes enemy units/spawners/worms)." },
                    "limit": { "type": "integer", "default": 200, "description": "max entities returned (1..2000; when truncated=true, check `total`, `next_offset`, and `truncation_warning` — unlisted entities are NOT missing)" },
                    "offset": { "type": "integer", "default": 0, "description": "pagination offset into matched entities (use `next_offset` from a truncated response)" },
                    "details": { "type": "boolean", "default": false, "description": "add recipe/status/amount/health per entity" },
                    "fields": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "optional projection of keys to include per entity (e.g. ['name','position','direction','recipe','unit_number']) to drastically shrink payload size"
                    },
                    "include_enemies": { "type": "boolean", "default": false, "description": "include visible/charted biters, spawners, and worms when no name/type filter is set" },
                    "include_obstacles": { "type": "boolean", "default": false, "description": "include natural obstacles (trees, rocks/simple-entity, cliffs) when no name/type filter is set" },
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
            name: "verify_entities",
            title: "Verify expected entities in bulk",
            category: ToolCategory::Map,
            description: "High-speed chunk-grouped bulk verification of up to 2,000 expected blueprint/stage entities in ONE call — eliminates per-stage `find_entities` scan storms! Returns exact counts (`present_count`, `missing_count`, `misdirected_count`, `wrong_recipe_count`, `wrong_belt_type_count`, `uncharted_count`) plus only mismatches (`missing`, `misdirected`, `wrong_recipe`, `wrong_belt_type`) so payloads stay tiny. Strictly zero-cheat: own force in charted chunks only.",
            input_schema: obj_schema(
                json!({
                    "expected": {
                        "type": "array",
                        "description": "list of up to 2,000 expected entities: [{name, x, y, direction?, recipe?, belt_to_ground_type?, tolerance?}] (also accepts position:{x,y} and type:'input'|'output' for underground belts)",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "x": { "type": "number" },
                                "y": { "type": "number" },
                                "position": pos_prop(),
                                "direction": { "description": "optional expected direction ('north'/'east'/'south'/'west' or numeric 0..15)" },
                                "recipe": { "type": "string", "description": "optional expected recipe name" },
                                "belt_to_ground_type": { "type": "string", "enum": ["input", "output"] },
                                "type": { "type": "string", "description": "alias for belt_to_ground_type ('input'|'output') on underground belts" },
                                "tolerance": { "type": "number", "description": "per-entity position tolerance in tiles (default 0.5)" }
                            },
                            "required": ["name"]
                        }
                    },
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "tolerance": { "type": "number", "default": 0.5, "description": "default position match tolerance in tiles (0.05..2.0)" },
                    "include_present": { "type": "boolean", "default": false, "description": "include matched entities in response (keep false for tiny payloads)" },
                    "max_mismatches": { "type": "integer", "default": 200, "description": "max entries per mismatch list (exact *_count totals are always returned)" }
                }),
                &["expected"],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"expected": [{"name": "transport-belt", "x": 0.5, "y": 0.5, "direction": "east"}]}"#,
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
            description: "Deep inspection of one entity (or up to 128 via `targets`): status, recipe & progress, inventories, fluids (with capacity/filter/segment_id), energy, fuel, modules, beacons/effects, splitters, underground belts & pipe-to-ground pairing, transport belt lanes (with mixed_lanes & optional upstream/downstream belt tracers), circuit wires/signals, train info, inserter targets & jams.",
            input_schema: obj_schema(
                json!({
                    "unit_number": { "type": "integer", "description": "entity unit_number (from find_entities)" },
                    "x": { "type": "number", "description": "entity x coordinate (pair with y)" },
                    "y": { "type": "number", "description": "entity y coordinate (pair with x)" },
                    "position": { "type": "object", "description": "alternative to x, y: {x, y}" },
                    "name": { "type": "string", "description": "prototype name to disambiguate at a position" },
                    "trace_upstream": { "type": "boolean", "default": false, "description": "for transport-belt/underground-belt/splitter: walk upstream belt inputs to find mixed_lane_belts and suspected inserter/drill/splitter sources" },
                    "trace_downstream": { "type": "boolean", "default": false, "description": "for transport-belt/underground-belt/splitter: walk downstream belt outputs (including paired underground belts) to locate true terminal_belts, backed_up ends, downstream_consumers, and unpaired_underground_inputs" },
                    "trace_items": { "type": "array", "items": { "type": "string" }, "description": "optional item names to follow when trace_upstream/trace_downstream=true (defaults to all items on the belt)" },
                    "max_steps": { "type": "integer", "default": 32, "description": "max belt tiles to walk when trace_upstream=true (1..64) or trace_downstream=true (1..256, defaults 96 for downstream)" },
                    "targets": {
                        "type": "array",
                        "description": "batch inspect up to 128 entities in one call; each entry accepts {unit_number?, x?, y?, position?, name?, radius?, allow_missing?, surface?} (defaults allow_missing=true)",
                        "items": { "type": "object" }
                    },
                    "positions": {
                        "type": "array",
                        "description": "alias for `targets`: list of {x, y, name?} or [x, y] coordinates to inspect in one call (up to 128)",
                        "items": {}
                    },
                    "allow_missing": { "type": "boolean", "default": true, "description": "when true (default), return structured {ok: false, found: false, error: 'entity_not_found'} instead of throwing a Lua error if no entity exists at the requested coordinates/unit_number; pass false to force an error" },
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
            description: "Render an area as a character grid (one char per tile by default, or pass step=2..16 for a downsampled wide-area overview) with a legend: buildings as letters, belts/splitters/inserters as arrows, ores as lowercase, water '~', lava '!'. Optional `overlay` renders spatial coverage/heat ('power' -> '+' powered ground, 'logistic' -> 'L' orange zone, 'construction' -> 'L'/'C' green zone, 'pollution' -> '1..9/#' charted chunk pollution heat). Best tool for spatial reasoning before building.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "default": 16, "description": "half size in tiles (area cells at chosen step must be <= max_cells)" },
                    "area": area_prop(),
                    "step": { "type": "integer", "default": 1, "minimum": 1, "maximum": 16, "description": "tile downsample factor (1 = 1 char per tile; 2..16 = NxN tiles per char for large corridor/region overviews)" },
                    "overlay": { "type": "string", "enum": ["power", "logistic", "construction", "pollution"], "description": "Optional spatial overlay on empty ground: 'power' ('+' powered), 'logistic' ('L' orange roboport zone), 'construction' ('L'/'C' green roboport zone), or 'pollution' ('1..9/#' charted chunk heat)." },
                    "trees": { "type": "boolean", "default": true, "description": "show trees/rocks/cliffs" },
                    "show_floor": { "type": "boolean", "default": false, "description": "mark concrete/stone path/platform floor tiles as '_'" },
                    "max_cells": { "type": "integer", "default": 10000, "description": "max rendered cell count (ceil(width/step)*ceil(height/step))" }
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
            title: "Production, combat & build statistics",
            category: ToolCategory::Map,
            description: "Quality-aware item and fluid production/consumption per minute (over the chosen window) and all-time totals for a force on a surface. Set `include_kills=true`, `include_builds=true`, and/or `include_pollution=true` for combat kill/loss stats, entity build/mined stats, and pollution emission/absorption rates.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "precision": { "type": "string", "enum": PRECISION_ENUM, "default": "one_minute" },
                    "names": { "type": "array", "items": { "type": "string" }, "description": "only these items/fluids (supports 'name@quality')" },
                    "sort": { "type": "string", "enum": ["produced_per_min", "consumed_per_min", "net_per_min", "deficit", "produced_total", "consumed_total"], "default": "produced_per_min" },
                    "limit": { "type": "integer", "default": 40 },
                    "include_kills": { "type": "boolean", "default": false, "description": "Include kill_count_statistics (kills/losses totals and windowed per-minute rates)." },
                    "include_builds": { "type": "boolean", "default": false, "description": "Include entity_build_count_statistics (built/mined-or-lost totals and windowed build rates)." },
                    "include_pollution": { "type": "boolean", "default": false, "description": "Include pollution_statistics (produced_by/absorbed_by totals and windowed emission/absorption/net rates)." }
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
            title: "Power networks & optional spatial pole layout",
            category: ToolCategory::Map,
            description: "Electric networks (including space platforms' global network): quality-aware average watts per entity, accumulator storage (joules), real-time last-tick satisfaction & generator load %, plus stalled generator/boiler visibility. Pass `include_layout=true` (or `area`/`position`+`radius`) to also return per-network spatial bounding boxes, pole counts/positions/supply radii/copper neighbours, nearest bridge candidates across disconnected island grids, and unpowered entities in the area.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "precision": { "type": "string", "enum": PRECISION_ENUM, "default": "one_minute" },
                    "limit": { "type": "integer", "default": 20 },
                    "entity_limit": { "type": "integer", "default": 50 },
                    "include_layout": { "type": "boolean", "default": false, "description": "Include spatial pole layout, bounding boxes, and disconnected-grid bridge candidates (auto-enabled when area/position+radius is given)." },
                    "area": area_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "Optional spatial scan radius around `position`." },
                    "pole_limit": { "type": "integer", "default": 64, "description": "Max poles returned per network in spatial_layout (8..200)." }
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
            description: "Current research, queue, progress, researchable technologies, or full details (including transitive `prerequisite_chain`, `required_science_packs`, `trigger_prerequisites`, and `queueable_now`) for one or more technologies.",
            input_schema: obj_schema(
                json!({
                    "force": force_prop(),
                    "technology": { "type": "string", "description": "Give a technology name for its full details, transitive prerequisite_chain, required_science_packs, triggers, and effects." },
                    "technologies": { "type": "array", "items": { "type": "string" }, "description": "Optional batch list (up to 24) of technology names to inspect in one call." },
                    "summary_only": { "type": "boolean", "default": false, "description": "Ultra-fast summary path (<5ms): returns current_research, progress, queue, and cached researched_count without iterating all 200+ tech prototypes & prerequisites." },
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
            title: "Logistic networks & optional roboport spatial coverage",
            category: ToolCategory::Map,
            description: "Logistic networks: robot counts, roboports and stored item contents. Pass `include_coverage=true` (or `area`/`position`+`radius`) to also return every roboport cell's exact orange logistic rectangle, green construction rectangle, charging queue, connected neighbours, disconnected-network bridge coordinates, and uncovered entity ghosts with a suggested next roboport anchor.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "limit": { "type": "integer", "default": 50 },
                    "network_limit": { "type": "integer", "default": 25 },
                    "include_coverage": { "type": "boolean", "default": false, "description": "Include per-roboport spatial coverage zones, disconnected network bridges, and uncovered ghosts (auto-enabled when area/position+radius is given)." },
                    "area": area_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "Optional spatial scan radius around `position`." },
                    "roboport_limit": { "type": "integer", "default": 80, "description": "Max roboport cells returned in coverage (8..200)." }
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
            title: "Search prototypes (live Factoriopedia)",
            category: ToolCategory::Map,
            description: "Live Factorio 2.1 Factoriopedia prototype inspector (works with any mod set). Pass `details=true` (and optional `names: [...]` for exact batch lookup up to 32) for game-truth specs: entity footprint/collision_box, crafting/mining speeds, energy & emissions_per_minute, exact fluid_boxes pipe ports, belt_speed/underground distance, pole/roboport radii, item spoil_ticks & rocket_lift_weight, quality multipliers, technology prereqs/triggers/unlocks, and space_location gravity/solar/surface_properties.",
            input_schema: obj_schema(
                json!({
                    "kind": {
                        "type": "string",
                        "enum": ["item", "fluid", "recipe", "entity", "technology", "tile", "quality", "space_location", "recipe_category", "module_category"],
                        "default": "item"
                    },
                    "query": { "type": "string", "description": "substring of the internal name" },
                    "names": { "type": "array", "items": { "type": "string" }, "maxItems": 32, "description": "Optional exact prototype names for single-call batch lookup (up to 32)." },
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
            example_args: r#"{"kind": "entity", "names": ["assembling-machine-2", "chemical-plant"], "details": true}"#,
        },
        ToolSpec {
            name: "recipe_info",
            title: "Recipe info (single or batch)",
            category: ToolCategory::Map,
            description: "Recipe details (ingredients, products, probabilities, catalyst/temperature, compatible machines, unlocking tech) and item usage (produced_by / used_by). Supports batch queries via `recipes: [...]` and `items: [...]` (up to 32 per call; also accepts `name` / `names` aliases) and is cached for 30s.",
            input_schema: obj_schema(
                json!({
                    "recipe": { "type": "string", "description": "single recipe name" },
                    "recipes": { "type": "array", "items": { "type": "string" }, "maxItems": 32, "description": "batch list of recipe names (preferred over many single calls)" },
                    "item": { "type": "string", "description": "single item/fluid name: which recipes produce / consume it" },
                    "items": { "type": "array", "items": { "type": "string" }, "maxItems": 32, "description": "batch list of item/fluid names" },
                    "name": { "type": "string", "description": "alias: lookup by recipe or item name" },
                    "names": { "type": "array", "items": { "type": "string" }, "maxItems": 32, "description": "alias: batch lookup by recipe or item names" },
                    "force": force_prop(),
                    "limit": { "type": "integer", "default": 30 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"recipes": ["iron-gear-wheel", "electronic-circuit"]}"#,
        },
        ToolSpec {
            name: "lookup_locale",
            title: "Offline locale lookup (zh-CN / en)",
            category: ToolCategory::Meta,
            description: "Zero-RCON, achievement-safe lookup of localized Factorio names (e.g. zh-CN / en) directly from local Factorio data/*/locale/*.cfg files. Pass `keys` to translate prototype IDs or `query` to reverse-search localized text.",
            input_schema: obj_schema(
                json!({
                    "lang": { "type": "string", "default": "zh-CN", "description": "locale directory name (e.g. 'zh-CN', 'en')" },
                    "keys": { "type": "array", "items": { "type": "string" }, "description": "exact prototype IDs to translate" },
                    "query": { "type": "string", "description": "substring search across prototype IDs and localized names" },
                    "section": { "type": "string", "description": "optional .cfg section (e.g. 'entity-name', 'item-name', 'recipe-name', 'technology-name')" },
                    "limit": { "type": "integer", "default": 30 }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"lang": "zh-CN", "keys": ["assembling-machine-2", "electronic-circuit"]}"#,
        },
        ToolSpec {
            name: "factory_snapshot",
            title: "1-Call Factory & AI Decision Briefing",
            category: ToolCategory::Map,
            description: "One-shot executive decision briefing in a single tick: returns AI Engineer status, active background jobs, \
                          backpack inventory + items craftable right now, stalled machines sorted by distance (with exact unit_number, \
                          fuel_count & output_items), top 1m production/consumption, power summary, research progress + next 8 available \
                          technologies (with Factorio 2.1 research_trigger requirements), and nearest charted resources + water. \
                          Prefer this over calling 6-10 separate read tools!",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "agent_id": { "type": "string", "description": "AI Engineer agent_id (defaults to server default)." },
                    "area": area_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "Optional spatial scan radius around `position` to scope machine/inserter/turret scans." },
                    "sample_limit": { "type": "integer", "default": 8, "description": "Max stalled machine samples." },
                    "resource_radius": { "type": "number", "default": 160, "description": "Search radius for nearest charted ore & water." }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: "{}",
        },
        ToolSpec {
            name: "find_build_site",
            title: "Fair-Play Geometric Build Site Solver",
            category: ToolCategory::Map,
            description: "Find exact valid build coordinates on charted chunks using Factorio's native collision checks (zero guesswork!). \
                          Modes: \
                          'area' (nearest clear WxH buildable rectangle + trees to clear), \
                          'offshore_pump' (exact shoreline {x, y, direction} + boiler space hint), \
                          'mining_drill' (non-overlapping drill spots on an ore patch + exact drop_position & direct_furnace_position), \
                          'check' (dry-run batch validator returning ok / blocked_by / nearest_free_position, electric-pole grid connectivity & bridge hints, and pipe-to-ground underground pairing checks for `entities`).",
            input_schema: obj_schema(
                json!({
                    "mode": { "type": "string", "enum": ["area", "offshore_pump", "mining_drill", "check"], "default": "area" },
                    "position": pos_prop(),
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "width": { "type": "integer", "default": 8, "description": "Rectangle width for mode='area'." },
                    "height": { "type": "integer", "default": 8, "description": "Rectangle height for mode='area'." },
                    "radius": { "type": "number", "default": 64 },
                    "allow_trees": { "type": "boolean", "default": true },
                    "entity": { "type": "string", "default": "burner-mining-drill", "description": "Drill name for mode='mining_drill'." },
                    "resource": { "type": "string", "default": "iron-ore", "description": "Ore name for mode='mining_drill'." },
                    "direction": { "description": "Optional preferred direction for mode='mining_drill'." },
                    "count": { "type": "integer", "default": 4 },
                    "limit": { "type": "integer", "default": 5 },
                    "entities": { "type": "array", "items": { "type": "object" }, "description": "Entity list [{name, x, y, direction?}] for mode='check'." },
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "agent_id": { "type": "string" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"mode": "mining_drill", "resource": "iron-ore", "count": 3}"#,
        },
        ToolSpec {
            name: "craft_plan",
            title: "Recursive Craft BOM & Tech Chain Planner",
            category: ToolCategory::Map,
            description: "One-call recursive crafting & tech planner: expands `item`/`recipe` × `count` down to raw materials, \
                          subtracts real items already in the AI Engineer's backpack to report exact `missing_from_backpack`, \
                          lists exact hand-crafting `steps`, and computes the topological prerequisite `tech_chain` (including \
                          Factorio 2.1 research_trigger requirements) if any recipe or `technology` is still locked.",
            input_schema: obj_schema(
                json!({
                    "item": { "type": "string", "description": "Target item name (e.g. 'lab', 'stone-furnace')." },
                    "recipe": { "type": "string", "description": "Or explicit recipe name." },
                    "count": { "type": "integer", "default": 1 },
                    "technology": { "type": "string", "description": "Optional target technology to compute prerequisite chain." },
                    "force": force_prop(),
                    "agent_id": { "type": "string" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"item": "lab", "count": 1}"#,
        },
        ToolSpec {
            name: "factory_health_check",
            title: "Factory health check",
            category: ToolCategory::Map,
            description: "One-shot factory diagnostic scan: finds stalled/idle machines grouped by reason (no_ingredients, output_full, no_power...), power brownouts/isolated fragments, ghost/deconstruction/upgrade backlog, damaged buildings, destroyed remnants, empty & low-ammo turrets, and stalled trains.",
            input_schema: obj_schema(
                json!({
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "optional search radius (omit for whole surface)" },
                    "area": area_prop(),
                    "sample_limit": { "type": "integer", "default": 8, "description": "max sample entities per issue category" },
                    "low_ammo_threshold": { "type": "integer", "default": 10, "description": "flag ammo turrets with 0 < ammo < threshold as low_ammo_turrets (default 10)" }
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
        ToolSpec {
            name: "plan_belt_route",
            title: "A* belt route compiler (auto underground jumps)",
            category: ToolCategory::Map,
            description: "Read-only fair-play A* transport-belt route planner on charted tiles. Automatically inserts valid \
                          `underground-belt` input/output pairs to jump over orthogonal belts, pipes, or buildings (respecting \
                          exact max underground span), returning ready-to-build `entities`, `bom`, and `obstacles_to_clear` \
                          that can be passed directly to `ai_place`, `ai_build_blueprint`, or `blueprint_create`.",
            input_schema: obj_schema(
                json!({
                    "from": pos_prop(),
                    "to": pos_prop(),
                    "from_x": { "type": "number" },
                    "from_y": { "type": "number" },
                    "to_x": { "type": "number" },
                    "to_y": { "type": "number" },
                    "belt_name": { "type": "string", "default": "transport-belt", "description": "Belt prototype (transport-belt / fast-transport-belt / express-transport-belt / turbo-transport-belt)." },
                    "underground_name": { "type": "string", "description": "Optional matching underground-belt prototype (auto-inferred from belt_name)." },
                    "allow_underground": { "type": "boolean", "default": true },
                    "walkway_gap_every": { "type": "integer", "default": 0, "description": "Optional walkable underground-belt gap interval on long straight runs (e.g. 16 tiles; 0 disables) so long belts never wall off the factory." },
                    "avoid_trees": { "type": "boolean", "default": false, "description": "If false, may route through minable trees/rocks and report them in obstacles_to_clear." },
                    "margin": { "type": "integer", "default": 14 },
                    "max_nodes": { "type": "integer", "default": 6000 },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"from": {"x": 0, "y": 0}, "to": {"x": 20, "y": 8}}"#,
        },
        ToolSpec {
            name: "plan_pipe_route",
            title: "A* pipe route compiler (auto pipe-to-ground)",
            category: ToolCategory::Map,
            description: "Read-only fair-play A* fluid-pipe route planner on charted tiles. Automatically compresses straight runs \
                          and jumps obstacles with properly oriented `pipe-to-ground` pairs (up to 9-tile underground span), \
                          returning ready-to-build `entities`, `bom`, and `obstacles_to_clear`.",
            input_schema: obj_schema(
                json!({
                    "from": pos_prop(),
                    "to": pos_prop(),
                    "from_x": { "type": "number" },
                    "from_y": { "type": "number" },
                    "to_x": { "type": "number" },
                    "to_y": { "type": "number" },
                    "pipe_name": { "type": "string", "default": "pipe" },
                    "underground_name": { "type": "string", "default": "pipe-to-ground" },
                    "allow_underground": { "type": "boolean", "default": true },
                    "compress_straight_pipes": { "type": "boolean", "default": true, "description": "Compress straight runs >=3 tiles into pipe-to-ground pairs to keep factory walkable." },
                    "avoid_trees": { "type": "boolean", "default": false },
                    "margin": { "type": "integer", "default": 14 },
                    "max_nodes": { "type": "integer", "default": 6000 },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"from": {"x": 0, "y": 0}, "to": {"x": 24, "y": 6}}"#,
        },
        ToolSpec {
            name: "plan_pole_route",
            title: "Electric pole coverage & grid-bridge planner",
            category: ToolCategory::Map,
            description: "Read-only fair-play electric-pole planner on charted tiles: computes near-minimal valid pole placements \
                          covering explicit `targets` OR all auto-discovered unpowered own-force machines/inserters in an area, \
                          and automatically chains bridge poles to the nearest powered main-grid pole (<5 copper connections).",
            input_schema: obj_schema(
                json!({
                    "targets": { "type": "array", "items": pos_prop(), "description": "Optional explicit target coordinates to power; omit to auto-discover unpowered machines in area/radius." },
                    "position": pos_prop(),
                    "radius": { "type": "number", "default": 64 },
                    "area": area_prop(),
                    "only_unpowered": { "type": "boolean", "default": true },
                    "pole_name": { "type": "string", "default": "small-electric-pole" },
                    "connect_to_main_grid": { "type": "boolean", "default": true },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"only_unpowered": true, "radius": 64}"#,
        },
        ToolSpec {
            name: "plan_mining_outpost",
            title: "Compact mining & fluid-well outpost layout compiler",
            category: ToolCategory::Map,
            description: "Read-only fair-play mining & fluid-well outpost compiler: scans a charted solid ore patch OR fluid-well cluster \
                          (`crude-oil`, `sulfuric-acid-geyser`, `lithium-brine`, `fluorine-vent`). For solid ores, generates a high-density \
                          double-row drill array + underground-belt pole gaps with `exclude_mixed_ore_tiles` (default true) to prevent mixed-ore \
                          belt contamination, incremental remaining-patch packing around existing drills/belts, and exact `patch_coverage_pct`. \
                          For fluid wells, auto-places `pumpjack`s + routes a `pipe`/`pipe-to-ground` collector manifold + electric poles to `output_pipe_end`.",
            input_schema: obj_schema(
                json!({
                    "resource": { "type": "string", "default": "iron-ore", "description": "Resource prototype name (solid: iron-ore/copper-ore/coal/stone/uranium-ore; fluid: crude-oil/sulfuric-acid-geyser/lithium-brine/fluorine-vent)." },
                    "position": pos_prop(),
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "radius": { "type": "number", "default": 120 },
                    "drill_name": { "type": "string", "description": "Extractor prototype (defaults to 'electric-mining-drill' for solid ores, 'pumpjack' for fluid wells)." },
                    "belt_name": { "type": "string", "default": "transport-belt" },
                    "pole_name": { "type": "string", "default": "small-electric-pole" },
                    "pipe_name": { "type": "string", "default": "pipe", "description": "Pipe prototype for fluid-well collector manifolds." },
                    "pipe_ug_name": { "type": "string", "default": "pipe-to-ground", "description": "Underground pipe prototype for fluid-well collector manifolds." },
                    "output_direction": { "type": "string", "enum": ["north", "east", "south", "west"], "default": "south" },
                    "max_drills": { "type": "integer", "default": 24 },
                    "exclude_mixed_ore_tiles": { "type": "boolean", "default": true, "description": "Skip drill placements whose mining area straddles a different resource type (prevents mixed-ore belt contamination)." },
                    "incremental": { "type": "boolean", "description": "Pack new drills onto uncovered remainder around existing drills/belts (auto-enabled when existing drills sit on the patch)." },
                    "surface": surface_prop(),
                    "force": force_prop(),
                    "agent_id": { "type": "string" }
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"resource": "iron-ore", "output_direction": "south", "max_drills": 16, "exclude_mixed_ore_tiles": true}"#,
        },
        ToolSpec {
            name: "diagnose_product",
            title: "End-to-end supply chain bottleneck tracer",
            category: ToolCategory::Map,
            description: "Read-only fair-play recursive supply-chain diagnoser: given a target item or fluid (e.g. \
                          'chemical-science-pack', 'automation-science-pack', 'processing-unit', 'assembling-machine-2'), traces backwards across \
                          live own-force producers, classifying each missing ingredient with exact `feed_status` \
                          (`no_feed_connected` + `nearest_source` hint within 30 tiles, `inserter_misoriented_or_unpowered`, \
                          `same_lane_contamination`, or `empty_supply_lane`), fluid pipes, power, fuel, and stacked entities to pinpoint the #1 `root_cause` in ONE call.",
            input_schema: obj_schema(
                json!({
                    "item": { "type": "string", "description": "Target item or fluid prototype name to diagnose." },
                    "product": { "type": "string", "description": "Alias for `item`." },
                    "max_depth": { "type": "integer", "default": 4, "description": "Max recursive upstream layers (1..6)." },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"item": "chemical-science-pack", "max_depth": 4}"#,
        },
        ToolSpec {
            name: "diagnose_stalled_machines",
            title: "1-call stalled/starved producer & mall health check",
            category: ToolCategory::Map,
            description: "Read-only 1-call summary of ALL stalled/starved producers (especially 0/min mall & intermediate assemblers) \
                          across charted chunks or a bounded `area`/`position`+`radius`. Returns compact `[machine, recipe, position, \
                          missing_ingredients, feed_status, ingredient_feeds, upstream_cause]` sorted by severity \
                          (`same_lane_contamination`, `inserter_misoriented_or_unpowered`, `no_feed_connected` + `nearest_source`, \
                          `no_power`, `no_fuel`, `empty_supply_lane`) so agents immediately spot dead links instead of polling empty output chests.",
            input_schema: obj_schema(
                json!({
                    "area": area_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "Optional scan radius around `position`." },
                    "types": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Entity types to scan (default: ['assembling-machine', 'furnace', 'rocket-silo', 'lab'])."
                    },
                    "include_full_output": { "type": "boolean", "default": false, "description": "Also include full_output/waiting_for_space machines in `stalled_machines`." },
                    "include_nearest_source": { "type": "boolean", "default": true, "description": "Include charted `nearest_source` belt/chest/producer hint for `no_feed_connected` ingredients." },
                    "nearest_source_radius": { "type": "integer", "default": 30, "description": "Search radius (5..48) for `nearest_source` hints." },
                    "limit": { "type": "integer", "default": 40, "description": "Max stalled machines returned (1..100)." },
                    "fresh": { "type": "boolean", "default": false, "description": "Bypass short server-side full-map scan cache." },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"position": {"x": 0, "y": 0}, "radius": 60}"#,
        },
        ToolSpec {
            name: "audit_belt_network",
            title: "Graph-level belt network & lane-homogeneity audit",
            category: ToolCategory::Map,
            description: "Read-only 1-tick belt topology audit across all charted own-force belts (or an area). Detects ALL 5 lethal belt defects \
                          BEFORE downstream machines starve: (1) head-on colliding belts, (2) unpaired underground belts, \
                          (3) single-lane contamination (>=2 item types in one lane), (4) rock/tree-blocked belt ends & 1-tile missing gaps, \
                          and (5) loaded dead-end belts with no downstream belt/inserter. \
                          Pass `only_mixed_lanes=true` (with optional `area` and `max_results`) for an ultra-lightweight single-lane contamination sweep returning exact `(x, y, lane, items, flush_pos)` while skipping inserter/topology graph work.",
            input_schema: obj_schema(
                json!({
                    "area": area_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "Optional scan radius (omit for entire charted surface)." },
                    "only_mixed_lanes": { "type": "boolean", "default": false, "description": "Fast path: scan ONLY single-lane mixed belts (skips inserter & topology graph scans) and return exact (x, y, lane, items, flush_pos)." },
                    "max_results": { "type": "integer", "description": "Max results returned (1..200; stops early in `only_mixed_lanes` fast path). Alias/override for `sample_limit`." },
                    "sample_limit": { "type": "integer", "default": 16 },
                    "fresh": { "type": "boolean", "default": false, "description": "Bypass the short 5s server-side full-map scan cache." },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"only_mixed_lanes": true, "max_results": 20}"#,
        },
        ToolSpec {
            name: "scan_belt_lines",
            title: "Whole-line connected belt graph, source/sink identity & miswired-consumer scanner",
            category: ToolCategory::Map,
            description: "Read-only 1-tick whole-line belt topology scanner across connected `transport-belt` + `underground-belt` + `splitter` components \
                          (pass `position` to trace ONLY the full connected line(s) touching that tile, `area` for a bounded zone, or omit both for the whole charted surface). \
                          For each connected belt line, reports `upstream_producers` (mining drills, furnaces, assemblers, chests, loaders with active/depleted status), \
                          `downstream_consumers` (expected recipe ingredients/fuel/lab inputs & starved status), `observed_items` (per-lane counts), and 3 topological anomaly flags: \
                          `stray_or_orphan_item` (items sitting on a belt with 0 active upstream producers — leftover contamination, NOT a live trunk), \
                          `miswired_consumer` (downstream machine expects X while the belt's producers only output Y), and \
                          `dead_feeder_line` (0 active producers or 0 consumers, returning `bbox`/`deconstruct_area`/`tiles` for safe robot cleanup).",
            input_schema: obj_schema(
                json!({
                    "position": pos_prop(),
                    "radius": { "type": "number", "default": 1.5, "description": "Seed lookup radius around `position` when tracing specific belt line(s) end-to-end." },
                    "area": area_prop(),
                    "max_lines": { "type": "integer", "default": 25, "description": "Max connected belt lines returned (1..100; anomalous lines are ranked first)." },
                    "anomalies_only": { "type": "boolean", "default": false, "description": "Return only belt lines with stray_or_orphan_item, miswired_consumer, or dead_feeder_line." },
                    "include_tiles": { "type": "boolean", "default": false, "description": "Include per-tile coordinates (auto-included for dead_feeder_line <= 64 tiles)." },
                    "sample_limit": { "type": "integer", "default": 8, "description": "Max producer/consumer samples per belt line (1..32)." },
                    "fresh": { "type": "boolean", "default": false, "description": "Bypass the short server-side full-map scan cache." },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"anomalies_only": true, "max_lines": 15}"#,
        },
        ToolSpec {
            name: "audit_pipe_network",
            title: "Fluid-segment pipe topology, safe underground-compression & port audit",
            category: ToolCategory::Map,
            description: "Read-only 1-tick pipe-network topology audit & safe `pipe-to-ground` refactor planner across a bounded area/radius or the charted surface. \
                          Returns: (1) fluid segments (`fluid_name`, `fluid_amount`/`fluid_capacity`, connected machines/tanks/pumps, T-junctions, optional compact `ascii_map` overlay), \
                          (2) `compressible_runs`: straight surface `pipe` runs (`len >= min_run_length`, default 3) with ZERO perpendicular branches/ports that can be safely replaced with exact `(from, to, direction)` `pipe-to-ground` pairs + `walkable_tiles_freed` without breaking any branch or mixing fluids, and \
                          (3) fluid-port diagnostics: `unpaired_undergrounds`, `misoriented_underground_hoods` blocking adjacent machine fluid ports, `disconnected_machines`, `isolated_pipes`, and Factorio 2.x `overextended_pipelines`.",
            input_schema: obj_schema(
                json!({
                    "area": area_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "Optional scan radius around `position` (recommended for refinery/chemical zones)." },
                    "min_run_length": { "type": "integer", "default": 3, "description": "Minimum straight surface pipe run length (3..11) to suggest pipe-to-ground compression." },
                    "include_ascii": { "type": "boolean", "description": "Include compact ASCII pipe overlay (auto-enabled for bounded areas <= 64x64)." },
                    "sample_limit": { "type": "integer", "default": 24 },
                    "fresh": { "type": "boolean", "default": false, "description": "Bypass the short server-side full-map scan cache." },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"position": {"x": 20, "y": -30}, "radius": 24, "include_ascii": true}"#,
        },
        ToolSpec {
            name: "inspect_rail_network",
            title: "Rail network, signal states/flashing & deadlock inspector",
            category: ToolCategory::Map,
            description: "Read-only 1-tick rail-network inspector complementing `trains`. Reports rail track counts (including Factorio 2.1 half-diagonal/curved/elevated rails), \
                          live rail & chain signal states/colors (`green`/`red`/`yellow`/`blue`/`red_circuit`/`flashing`/`disconnected`), `flashing_signals` (cannot divide blocks), \
                          `disconnected_stops` (stops missing an attached rail), and train path/deadlock diagnostics (`no_path_trains`, `destination_full_trains`, `waiting_at_signal_trains` with blocking signal coordinates).",
            input_schema: obj_schema(
                json!({
                    "area": area_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "Optional scan radius around `position` (omit for full charted surface)." },
                    "sample_limit": { "type": "integer", "default": 32 },
                    "fresh": { "type": "boolean", "default": false, "description": "Bypass the short server-side full-map scan cache." },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{}"#,
        },
        ToolSpec {
            name: "audit_pollution",
            title: "Pollution/spore cloud, evolution & charted spawner threat audit",
            category: ToolCategory::Map,
            description: "Read-only fair-play pollution/spore & biter-threat intelligence (strictly charted chunks & visible spawners — zero fog-of-war leaks). \
                          Returns chunk-level pollution cloud bounds and top polluted chunks, emission vs tile/tree/spawner absorption rates (`pollution_statistics`), \
                          enemy `evolution` factor breakdown (`total`, `by_time`, `by_pollution`, `by_spawner_kills`), and ranked `threatened_spawners` inside or within `threat_margin_chunks` of the active pollution cloud so defenses can be fortified before raids.",
            input_schema: obj_schema(
                json!({
                    "area": area_prop(),
                    "position": pos_prop(),
                    "radius": { "type": "number", "description": "Optional scan radius around `position` (omit for all charted chunks on surface)." },
                    "threat_margin_chunks": { "type": "integer", "default": 2, "minimum": 0, "maximum": 6, "description": "Flag charted spawners within this many 32-tile chunks of any polluted chunk." },
                    "top_chunks": { "type": "integer", "default": 15, "minimum": 1, "maximum": 50 },
                    "spawner_limit": { "type": "integer", "default": 24, "minimum": 1, "maximum": 64 },
                    "precision": { "type": "string", "enum": PRECISION_ENUM, "default": "one_minute" },
                    "fresh": { "type": "boolean", "default": false, "description": "Bypass the short server-side full-map scan cache." },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{}"#,
        },
        ToolSpec {
            name: "trace_item_flow",
            title: "End-to-end physical item-flow graph & breakpoint tracer",
            category: ToolCategory::Map,
            description: "Read-only fair-play physical logistics graph tracer for ONE item (producer -> output inserters -> multi-hop belts/splitters/undergrounds AND stealing/transfer inserters -> actual sinks, inventory hotspots & exact breakpoints). \
                          Flags dropped-on-ground outputs, unpowered/jammed/filtered inserters, belt-to-belt hijacks/diversions, blocked splitter filters, unpaired undergrounds, and chests/dead-ends accumulating stock. \
                          Pass `target_pos` (or `target_unit_number`) to verify reachability or pinpoint the exact first broken hop (`gap_pos`, `reversed_belt`, `blocked_splitter_filter`, `diverted_by_inserter_at`, `unconnected_underground`, `missing_input_inserter`, `missing_output_inserter`) in ONE call.",
            input_schema: obj_schema(
                json!({
                    "item": { "type": "string", "description": "Solid item prototype name to trace (e.g. 'inserter', 'electronic-circuit')." },
                    "product": { "type": "string", "description": "Alias for `item`." },
                    "target_pos": {
                        "type": "object",
                        "description": "Optional target chest/machine/belt coordinates {x, y} to verify reachability and pinpoint the exact first broken hop.",
                        "properties": { "x": { "type": "number" }, "y": { "type": "number" } }
                    },
                    "target_unit_number": { "type": "integer", "description": "Optional target entity unit_number to check reachability and breakpoint." },
                    "max_steps": { "type": "integer", "default": 160, "description": "Max belt tiles to traverse (16..320)." },
                    "max_hops": { "type": "integer", "default": 4, "description": "Max multi-hop inserter/chest belt-transfer hops (1..8)." },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"item": "inserter", "target_pos": {"x": 20.5, "y": 14.5}}"#,
        },
        ToolSpec {
            name: "scan_area_obstacles",
            title: "Single-pass widened obstacle scan (TSP-sorted)",
            category: ToolCategory::Map,
            description: "Scan a blueprint or belt/rail corridor `area` (expanded outward by `padding` tiles, default 6) \
                          in ONE read-only call and return ALL charted `tree`, `rock` (`simple-entity`), `cliff`, and `water` blockers \
                          pre-sorted in nearest-neighbor TSP sweep order from the AI Engineer's position (plus `cliff_count`, \
                          `cliff_explosives_needed`, `construction_coverage`, and `est_walk_secs`). Zero-cheat fog-of-war enforced. \
                          Follow up with `ai_clear_area` to clear trees/rocks in a single uninterrupted pass.",
            input_schema: obj_schema(
                json!({
                    "area": area_prop(),
                    "position": pos_prop(),
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "radius": { "type": "number", "default": 16, "description": "Radius when using position instead of area." },
                    "padding": { "type": "number", "default": 6, "description": "Extra clearance margin in tiles added to all 4 sides (0..24, default 6)." },
                    "include": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["tree", "rock", "cliff", "water"] },
                        "description": "Obstacle categories to include (default ['tree', 'rock', 'cliff', 'water'])."
                    },
                    "start_pos": pos_prop(),
                    "limit": { "type": "integer", "default": 200, "description": "Max minable obstacles returned (1..500)." },
                    "agent_id": { "type": "string", "default": "ai" },
                    "surface": surface_prop(),
                    "force": force_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"area": {"left_top": {"x": -40, "y": -20}, "right_bottom": {"x": 0, "y": 10}}, "padding": 6}"#,
        },
        ToolSpec {
            name: "check_bot_coverage",
            title: "Zero-RCON cached roboport coverage check",
            category: ToolCategory::Map,
            description: "Fast read-only construction & logistic roboport coverage check backed by an in-memory 60s \
                          roboport cell index (auto-invalidated on roboport/bot edits; pass `fresh=true` to bypass). \
                          After first populate, answers `area` or `position` checks in <1ms with ZERO RCON calls!",
            input_schema: obj_schema(
                json!({
                    "area": area_prop(),
                    "position": pos_prop(),
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "radius": { "type": "number", "default": 0, "description": "Optional half-size around position." },
                    "fresh": { "type": "boolean", "default": false, "description": "Force live RCON refresh of roboport cells." },
                    "surface": surface_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"area": {"left_top": {"x": -20, "y": -20}, "right_bottom": {"x": 20, "y": 20}}}"#,
        },
        ToolSpec {
            name: "get_ghost_progress",
            title: "Decoupled async ghost construction progress check",
            category: ToolCategory::Map,
            description: "Lightweight read-only verifier paired with `ai_build_blueprint(mode='ghosts', fire_and_forget=true)`: \
                          pass `order_id` OR explicit `area`/`position`+`radius` to inspect `{remaining_ghosts, built_pct, completed, \
                          stalled, missing_materials_in_network, obstacles_count, construction_coverage}` and only raise `alert` if \
                          ghosts are stalled on missing logistic stock, 0 construction bots, or obstacles.",
            input_schema: obj_schema(
                json!({
                    "order_id": { "type": "string", "description": "Order ID returned by `ai_build_blueprint(..., fire_and_forget=true)`." },
                    "area": area_prop(),
                    "position": pos_prop(),
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "radius": { "type": "number", "default": 24 },
                    "expected_total": { "type": "integer", "description": "Optional total entity count for `built_pct` when querying by raw area." },
                    "surface": surface_prop()
                }),
                &[],
            ),
            write: false,
            read_only_hint: true,
            destructive_hint: false,
            example_args: r#"{"order_id": "gh-1"}"#,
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
        "verify_entities" => svc.snip("verify_entities", args, None).await?,
        "count_entities" => svc.snip("entity_counts", args, None).await?,
        "inspect_entity" => {
            let batch_val = args
                .remove("targets")
                .or_else(|| args.remove("positions"))
                .filter(|v| !v.is_null());
            if let Some(bv) = batch_val {
                let arr = bv.as_array().ok_or_else(|| {
                    Error::Tool("targets/positions must be a non-empty array of up to 128 entries".into())
                })?;
                if arr.is_empty() {
                    return Ok(ToolOutput::Json(json!({
                        "ok": true,
                        "count": 0,
                        "found_count": 0,
                        "results": []
                    })));
                }
                if arr.len() > 128 {
                    return Err(Error::Tool("maximum 128 targets per inspect_entity call".into()));
                }
                let mut normalized = Vec::with_capacity(arr.len());
                for item in arr {
                    let mut entry = match item {
                        Value::Object(m) => m.clone(),
                        Value::Number(n) if n.is_u64() || n.is_i64() => {
                            let mut m = Map::new();
                            m.insert("unit_number".into(), Value::Number(n.clone()));
                            m
                        }
                        Value::Array(pair) if pair.len() >= 2 => {
                            let mut m = Map::new();
                            if let (Some(x), Some(y)) = (pair[0].as_f64(), pair[1].as_f64()) {
                                m.insert("position".into(), json!({ "x": x, "y": y }));
                            }
                            m
                        }
                        _ => {
                            return Err(Error::Tool(
                                "each entry in targets/positions must be a unit_number integer, an object {unit_number | x,y | position}, or [x, y]".into(),
                            ));
                        }
                    };
                    let has_un = entry.get("unit_number").is_some_and(|v| !v.is_null());
                    let mut pos = entry.remove("position").filter(|v| !v.is_null());
                    if pos.is_none()
                        && let (Some(x), Some(y)) = (
                            entry.get("x").and_then(Value::as_f64),
                            entry.get("y").and_then(Value::as_f64),
                        )
                    {
                        pos = Some(json!({ "x": x, "y": y }));
                    }
                    if !has_un && pos.is_none() {
                        return Err(Error::Tool(
                            "each target must specify unit_number or position (x and y)".into(),
                        ));
                    }
                    if let Some(p) = pos {
                        entry.insert("position".into(), p);
                    }
                    entry.remove("x");
                    entry.remove("y");
                    normalized.push(Value::Object(entry));
                }
                args.insert("targets".into(), Value::Array(normalized));
                svc.snip("entity_detail", args, None).await?
            } else {
                let has_un = args.get("unit_number").is_some_and(|v| !v.is_null());
                let mut pos = args.remove("position").filter(|v| !v.is_null());
                if pos.is_none()
                    && let (Some(x), Some(y)) = (args.get("x").and_then(Value::as_f64), args.get("y").and_then(Value::as_f64))
                {
                    pos = Some(json!({ "x": x, "y": y }));
                }
                if !has_un && pos.is_none() {
                    return Err(Error::Tool(
                        "give unit_number, position (x and y), or targets array".into(),
                    ));
                }
                if let Some(p) = pos {
                    args.insert("position".into(), p);
                }
                args.remove("x");
                args.remove("y");
                svc.snip("entity_detail", args, None).await?
            }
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
            // Normalize common LLM parameter aliases (name / recipe_name / names / item_name,
            // or string passed to recipes/items, or array passed to recipe/item) so calls don't
            // fail unnecessarily on minor schema slips.
            if let Some(Value::Array(arr)) = args.get("recipe").cloned() {
                args.remove("recipe");
                args.entry("recipes").or_insert(Value::Array(arr));
            }
            if let Some(Value::String(s)) = args.get("recipes").cloned() {
                args.remove("recipes");
                args.entry("recipe").or_insert(Value::String(s));
            }
            if let Some(Value::Array(arr)) = args.get("item").cloned() {
                args.remove("item");
                args.entry("items").or_insert(Value::Array(arr));
            }
            if let Some(Value::String(s)) = args.get("items").cloned() {
                args.remove("items");
                args.entry("item").or_insert(Value::String(s));
            }
            if let Some(rn) = str_opt(&args, "recipe_name").map(ToOwned::to_owned) {
                args.entry("recipe").or_insert(Value::String(rn));
            }
            if let Some(inm) = str_opt(&args, "item_name").map(ToOwned::to_owned) {
                args.entry("item").or_insert(Value::String(inm));
            }
            if let Some(nm) = str_opt(&args, "name")
                .or_else(|| str_opt(&args, "query"))
                .map(ToOwned::to_owned)
            {
                if !nm.is_empty() {
                    args.entry("lookup").or_insert(Value::String(nm));
                }
            }
            if let Some(Value::Array(arr)) = args.get("names").cloned() {
                if !arr.is_empty() {
                    args.entry("lookups").or_insert(Value::Array(arr));
                }
            }

            let has_r = str_opt(&args, "recipe").is_some_and(|s| !s.is_empty());
            let has_rs = args
                .get("recipes")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            let has_i = str_opt(&args, "item").is_some_and(|s| !s.is_empty());
            let has_is = args
                .get("items")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            let has_l = str_opt(&args, "lookup").is_some_and(|s| !s.is_empty());
            let has_ls = args
                .get("lookups")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            if !has_r && !has_rs && !has_i && !has_is && !has_l && !has_ls {
                return Err(Error::Tool(
                    "give recipe (e.g. {\"recipe\": \"iron-gear-wheel\"}), recipes (array), item, or items".into(),
                ));
            }
            args.entry("limit").or_insert_with(|| json!(30));
            svc.snip("recipe_info", args, None).await?
        }
        "lookup_locale" => {
            let data_dir = svc.factorio_data.as_deref().ok_or_else(|| {
                Error::Tool(
                    "Factorio data directory not configured or auto-detected. Pass --factorio-data <path> or set FACTORIO_DATA_DIR."
                        .into(),
                )
            })?;
            let lang = str_opt(&args, "lang").unwrap_or("zh-CN");
            let keys: Option<Vec<String>> = args.get("keys").and_then(Value::as_array).map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                    .collect()
            });
            let query = str_opt(&args, "query");
            let section = str_opt(&args, "section");
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(30)
                .clamp(1, 200) as usize;
            crate::offline_data::lookup_locale(
                data_dir,
                lang,
                keys.as_deref(),
                query,
                section,
                limit,
            )?
        }
        "factory_snapshot" => {
            args.entry("agent_id")
                .or_insert_with(|| json!(svc.default_agent_id));
            svc.snip("factory_snapshot", args, None).await?
        }
        "find_build_site" => {
            args.entry("agent_id")
                .or_insert_with(|| json!(svc.default_agent_id));
            svc.snip("find_build_site", args, None).await?
        }
        "craft_plan" => {
            args.entry("agent_id")
                .or_insert_with(|| json!(svc.default_agent_id));
            svc.snip("craft_plan", args, None).await?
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
        "plan_belt_route" => {
            args.insert("mode".into(), json!("belt"));
            svc.snip("plan_routes", args, None).await?
        }
        "plan_pipe_route" => {
            args.insert("mode".into(), json!("pipe"));
            svc.snip("plan_routes", args, None).await?
        }
        "plan_pole_route" => {
            args.insert("mode".into(), json!("pole"));
            svc.snip("plan_routes", args, None).await?
        }
        "plan_mining_outpost" => {
            args.entry("agent_id")
                .or_insert_with(|| json!(svc.default_agent_id));
            svc.snip("plan_outpost", args, None).await?
        }
        "diagnose_product" => svc.snip("diagnose_product", args, None).await?,
        "diagnose_stalled_machines" => svc.snip("diagnose_stalled", args, None).await?,
        "audit_belt_network" => svc.snip("audit_belts", args, None).await?,
        "scan_belt_lines" => svc.snip("scan_belt_lines", args, None).await?,
        "audit_pipe_network" => svc.snip("audit_pipes", args, None).await?,
        "audit_pollution" => svc.snip("audit_pollution", args, None).await?,
        "inspect_rail_network" => svc.snip("inspect_rails", args, None).await?,
        "trace_item_flow" => svc.snip("trace_item_flow", args, None).await?,
        "scan_area_obstacles" => {
            args.insert("action".into(), json!("scan"));
            args.entry("agent_id")
                .or_insert_with(|| json!(svc.default_agent_id));
            svc.snip("obstacles", args, None).await?
        }
        "check_bot_coverage" => svc.check_bot_coverage_cached(args).await?,
        "get_ghost_progress" => {
            let mut order_meta: Option<(String, f64, u64, u64)> = None;
            if let Some(oid) = args
                .get("order_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
            {
                if let Some(rec) = svc.get_ghost_order(&oid) {
                    args.entry("surface").or_insert_with(|| json!(rec.surface));
                    args.entry("area").or_insert_with(|| {
                        json!({
                            "left_top": { "x": rec.left_top.0, "y": rec.left_top.1 },
                            "right_bottom": { "x": rec.right_bottom.0, "y": rec.right_bottom.1 },
                        })
                    });
                    args.entry("expected_total")
                        .or_insert_with(|| json!(rec.expected_total));
                    let elapsed = (rec.created_at.elapsed().as_secs_f64() * 10.0).round() / 10.0;
                    order_meta = Some((oid, elapsed, rec.ghosts_placed, rec.already_built));
                } else {
                    return Ok(ToolOutput::Json(json!({
                        "ok": false,
                        "reason": "unknown_order_id",
                        "order_id": oid,
                        "hint": "Unknown or expired order_id — pass an explicit `area` or `position`+`radius`, or a valid `order_id` from `ai_build_blueprint`."
                    })));
                }
            }
            args.insert("action".into(), json!("ghost_progress"));
            let mut res = svc.snip("ai_robot_orders", args, None).await?;
            if let Some((oid, elapsed, placed, already_b)) = order_meta
                && let Some(obj) = res.as_object_mut()
            {
                obj.insert("order_id".into(), json!(oid));
                obj.insert("elapsed_secs".into(), json!(elapsed));
                obj.insert("initial_ghosts_placed".into(), json!(placed));
                obj.insert("initial_already_built".into(), json!(already_b));
            }
            res
        }
        _ => return Err(Error::Tool(format!("unknown map tool '{name}'"))),
    };
    Ok(ToolOutput::Json(val))
}
