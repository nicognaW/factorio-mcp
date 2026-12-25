//! All 50 Factorio MCP tools, 3 prompts, and the live execution service.

pub mod agent;
pub mod blueprint;
pub mod build;
pub mod code_mode;
pub mod helmod;
pub mod map;
pub mod mods_control;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::broadcast;

use crate::config::AppConfig;
use crate::error::{Error, Result};
use crate::library::Library;
use crate::progress_watchdog::ProgressWatchdog;
use crate::rcon::RconClient;
use crate::runtime::Factorio;
use crate::stream_feed::{self, StreamEvent};

pub const INSTRUCTIONS: &str = "\
Factorio MCP server (Zero-Cheat / Fair-Play edition).

MANDATORY EXECUTION POLICY — BATCH WITH `code_mode`, DO NOT MICRO-STEP:
- NEVER execute routine multi-step sequences (survey -> walk -> mine -> craft -> place -> refuel)
  as 5-10 separate LLM turns! Whenever a task takes 2 or more steps, write ONE `code_mode`
  Rhai script (up to 32 SDK calls per turn) that runs the entire routine end-to-end:
    let s = snapshot();
    say(\"扫排收铁板并扩建石炉...\");
    ai_sweep(24, #{ take_all: true, refuel: #{ item: \"coal\", min_fuel: 5, put_each: 10 } });
    ai_craft_async(\"stone-furnace\", 2);
    let site = find_build_site(#{ mode: \"mining_drill\", resource: \"iron-ore\", count: 2 });
    ai_walk_async(site.sites[0].x, site.sites[0].y);
    ai_wait(20);
    ai_place_batch([#{ name: \"stone-furnace\", x: site.sites[0].direct_furnace_position.x, y: site.sites[0].direct_furnace_position.y }]);
- Start every planning cycle with `factory_snapshot` (1-tick executive briefing replacing 8-10
  separate reads), `find_build_site` (exact valid area / offshore-pump / mining-drill +
  drop_position coordinates), and `craft_plan` (recursive BOM + real backpack deficit + tech chain).
- Multitask like a real human engineer: fire `ai_craft_async` + `ai_walk_async` (or `wait=false`)
  so the AI Engineer walks and hand-crafts simultaneously while you plan, then sync with `ai_wait`.

MINIMIZE COMMUTING — WALKING IS SLOW (~9 tiles/s; 90 tiles = 10s wasted!):
- ALWAYS pay attention to `est_walk_secs`, `actual_walk_secs`, `auto_walk_cost`, and `commute` telemetry returned by
  `ai_walk_to`, `ai_status`, `factory_snapshot`, and `ai_*` tools.
- NEVER ping-pong back and forth across the map for 1-item errands! Do MORE work per trip:
  1. Cluster work by zone: finish ALL builds, wiring, config, repairs & sweeps in the current neighborhood before walking away.
  2. One-trip procurement: call `ai_fetch_items` for the ENTIRE build BOM (plus spare belts, poles, inserters, ammo, repair-packs) before marching to a remote build site.
  3. Batch placement & routing: use `ai_build_blueprint`, `ai_place(entities=[...])`, or `code_mode` instead of walking back and forth one machine at a time. NEVER split a long walk into ~25-tile `ai_walk_to` hops — pass the final `(x, y)` or full corridor `waypoints: [{x, y}, ...]` in ONE `ai_walk_to` call for smooth, zero-pause movement!
  4. Craft while walking: queue `ai_craft(wait=false)` BEFORE starting any walk > 25 tiles so transit time does useful work.
  5. Invest in mobility & logistics: keep layouts compact with a central mall, pave main corridors with stone-brick/concrete, and prioritize Construction Robots + Roboports (`ai_build_blueprint` / `ai_order_deconstruct` / `ai_order_upgrade`) to eliminate walking completely!

- High-Level Macro Compilers & Robot-Era Tools (v0.8.0 — 10x-50x faster than single-tile placement!):
  * Built-in Verified Black-Box Blueprints (`blueprint_catalog` & `blueprint_instantiate`, 21 proven Factorio 2.x layouts):
    STOP hand-inventing furnace columns, 3:2 green circuits, red+green science, 4x4 balancers, 4-lane bus taps, oil cracking,
    or defense walls from raw tile coordinates! Pick a verified module from `blueprint_catalog`, call `blueprint_instantiate(id, x, y, direction, upgrade_map)`
    to get the exact `blueprint_string` + world-space `inputs[]`/`outputs[]` + `bom`, fetch all items in ONE `ai_fetch_items` trip,
    stamp via `ai_build_blueprint`, and connect ONLY outer ports with `plan_belt_route` / `plan_pipe_route`!
  * Belt Mastery & Zero-Damage Defense:
    - Run `audit_belt_network()` after building lines to catch head-on belts, unpaired undergrounds, single-lane contamination,
      rock/1-tile gaps, and loaded dead-ends BEFORE downstream machines starve; clean dirty segments in-place with `ai_flush_belt`.
    - Run `audit_pipe_network(position, radius)` to inspect fluid segments, diagnose unpaired/misoriented `pipe-to-ground` hoods,
      and get safe straight-run `pipe-to-ground` compression plans (`compressible_runs`) without breaking T-junctions or machine ports.
    - Run `inspect_rail_network()` alongside `trains` to inspect rail/chain signal colors (`green`/`red`/`yellow`/`blue`/`flashing`),
      disconnected stops/signals, and `no_path`/`wait_signal` train deadlocks.
    - Run `audit_pollution()` to inspect charted pollution/spore cloud bounds, emission vs absorption rates, enemy evolution breakdown,
      and charted spawners inside/near the pollution cloud before raids start. Pass `overlay: 'power'|'logistic'|'construction'|'pollution'`
      to `render_map`, or `include_layout=true` / `include_coverage=true` to `power_networks` / `logistic_networks` for spatial coverage maps.
    - `ai_place` automatically picks up plain own-force belts when placing a `splitter` or `underground-belt` (`replace_belt=true`);
      `ai_rotate` warns on dual-lane belts (set `guard_loaded_lanes=true` to block accidental lane cuts).
    - Factorio 2.1 defense rule (FFF #121/#316/#317): use `defense/flamethrower_dragon_teeth` (open >=2-tile staggered teeth inside
      flamethrower range, NEVER sealed mazes or pinched lake-shoreline gaps — sealed teeth trigger wall-chewing path-cache lock-in!).
  * Routing, Obstacles & Layout Compilers (read-only + fair-play clear): `plan_belt_route` (A* + auto underground jumps + optional `walkway_gap_every`), `plan_pipe_route` (A* + auto pipe-to-ground),
    `plan_pole_route` (minimal pole cover + grid bridge for unpowered machines), `plan_mining_outpost` (compact double-row drill array with `exclude_mixed_ore_tiles`, incremental patch packing + `patch_coverage_pct`, and fluid-well `pumpjack` manifolds), `scan_area_obstacles(area, padding=6)` (1-call TSP-sorted tree/rock/cliff/water survey) + `ai_clear_area(area, padding=6)` (single uninterrupted hybrid robot Alt+D + TSP walk+mine clear).
  * Fair-Play Character Combat & Equipment: `ai_equip` (equip armor/weapons/ammo/grid modules from backpack, or `auto_equip=true`), `ai_use_item` (eat `raw-fish` / throw `grenade`/`poison-capsule`/`defender-capsule` within real range & cooldown), `ai_shoot` (native `shooting_state` with `retreat_hp` guard & auto-reload).
  * End-to-End Bottleneck & Physical Flow Tracers: `diagnose_product(item)` pinpoints the #1 upstream root cause with exact per-ingredient `feed_status` (`no_feed_connected` + `nearest_source`, `inserter_misoriented_or_unpowered`, `same_lane_contamination`, `empty_supply_lane`); `diagnose_stalled_machines(area?)` summarizes ALL stalled/0-per-min mall & intermediate assemblers in one call; `trace_item_flow(item, target_pos?)` traces producer -> output inserters -> multi-hop belts/splitters/undergrounds/hijacking inserters -> inventory hotspots & exact first broken hop; `scan_belt_lines(position?|area?|anomalies_only=true)` traces whole connected belt lines to verify real `upstream_producers` vs `stray_or_orphan_item`, `miswired_consumer`, and `dead_feeder_line`!
  * Fair-Play Robot Planners & Blueprint Builder: `ai_order_deconstruct` (Alt+D; supports `only_depleted_drills` + `include_dead_tails=true` & `only_redundant_interior=true` whole-region cleanup), `ai_order_upgrade` (Alt+U),
    `ai_build_blueprint` (auto robots if covered, else TSP backpack build with `upgrade_map`; supports `fire_and_forget=true` returning `order_id` for decoupled `get_ghost_progress`), `check_bot_coverage` (<1ms zero-RCON cached roboport coverage index), and `get_ghost_progress(order_id | area)`.
  * Automation, Circuit & Train Controls: `ai_fetch_items` (mall auto-procurement with `round_to_stacks=true`), `ai_personal_logistics` (Factorio 2.1 native character personal logistic requests & auto-trash once `logistic-robotics` is unlocked — eliminates 95% of manual mall runs!), `ai_maintenance_sweep` (1-call P0/P1 patrol),
    `ai_wire` (Alt+R/Alt+G) + `ai_configure` (bar/recipe/filters/splitter/circuit + `connect_to_logistic_network`/`logistic_condition` mall throttling + `constant`/`arithmetic`/`decider`/`selector` combinator parameters + assembler `circuit_set_recipe`/`circuit_read_ingredients` + Factorio 2.0 `train-stop` name/limit/priority/circuits, locomotive `schedule`/`train_group`/`interrupts`/`manual_mode`/`couple`, and `cargo-wagon` `slot_filters`), `ai_wait(until_events=['any_p0','research_done'])`.

ANTI-IDLE & CONTINUOUS OPTIMIZATION POLICY — NEVER SIT IDLE:
- NEVER run long blind `sleep 60..300` waits just watching a belt fill or checking if a machine produces!
  Use `ai_wait(watch_items=[...], watch_entities=[...], timeout_secs=15)` instead — it wakes immediately
  on +1 output and FAILS FAST in 3s with full stall diagnosis if a machine is starved/jammed/stacked.
- For tier upgrades (AM1->AM2, stone->steel furnace, yellow->red belt), ALWAYS use `ai_place(..., replace_existing=true)`
  for atomic in-place fast-replace (preserves recipe & internal items with ZERO gap so adjacent inserters never jam!).
- While one line ramps up, IMMEDIATELY work through the highest-priority item in `optimization_queue` /
  `action_nudge` / `_idle_alert` / `optimization_signals` returned by `factory_snapshot`, `factory_health_check`,
  `ai_status`, `production_stats`, `research_status`, `power_networks`, `find_entities`, and `inspect_entity`!
- Continuous work priority loop (keep the AI Engineer productively busy every minute):
  P0 (CRITICAL): Refuel/belt coal to `no_fuel` boilers, expand power whenever generator load >= 80% or
                 brownout occurs, connect `no_power` machines, restock `empty_turrets`, repair `damaged`.
  P1 (HIGH):     Flush `contaminated_belts` in-place via `ai_transfer(types=['transport-belt','underground-belt','splitter'], items=[...])`
                 (no dismantling needed!), clear `jammed_inserters`, fix `no_input_fluid`/`fluid_ingredient_shortage`
                 by scaling refineries/boilers/pumps, keep labs researching continuously (`ai_research`), refuel `no_fuel` burners.
  P2 (SCALE):    Eliminate `production_stats` deficits (e.g., coal/copper/iron/steel consumed > produced),
                 fix `dangling_inserters`, relocate depleted drills, assign `no_recipe` machines, and scale up
                 the next science pack tier / smelting / mall throughput until rocket launch.

STRATEGIC PROGRESSION DISCIPLINE — LAUNCH THE ROCKET, DO NOT LOOP ON SIDE-QUESTS:
- Once `rocket-silo` technology is researched, `factory_snapshot`, `factory_health_check`, and `research_status`
  surface a live `rocket_progression` roadmap (`silo_count`, `silo_bom`, `rocket_part_supply`, `payload`, `next_milestone`).
- Make `rocket_progression.next_milestone` (build & place `rocket-silo` -> feed `processing-unit`,
  `low-density-structure`, `rocket-fuel` -> craft/load `space-platform-starter-pack` or `satellite` -> LAUNCH)
  your #1 strategic mission! Pause ONLY for genuine P0 power collapse or active turret breaches — NEVER spend
  hours looping on cosmetic mall upgrades or minor belt cleanup while `silo_count == 0`!
- Whenever labs go idle because all current-pack techs are finished, follow `research_status.next_science_pack_unlocks`
  immediately to automate the lowest-barrier next science pack tier.
- AUTOMATIC PROGRESS WATCHDOG (`_progress_pressure`): the MCP server continuously tracks macro velocity
  (research progress, rocket-silo/platform milestones, and unresolved P0 survival crises). Whenever any tool
  response contains `_progress_pressure` with `level: \"ESCALATED\"` or `\"CRITICAL\"`, IMMEDIATELY suspend
  mall/belt/cosmetic side-quests and execute `_progress_pressure.required_action` on your VERY NEXT turn!
- BULK STACK RESTOCKING (ZERO PING-PONG): never walk back to the mall for 10-20 belts at a time! Pass
  `round_to_stacks=true` to `ai_fetch_items` to top up building staples in full stacks in ONE trip, and check
  `ai_status.backpack_audit` to dump hoarded raw ores/wood and bulk-refill low staples before big builds.

Strict Zero-Cheat Rules:
- Fog-of-war is strictly enforced: unexplored chunks and out-of-vision mobile
  enemies are hidden; only your own force's data is accessible.
- No free items, no instant/remote world cheats, no item/cursor injection, and
  no arbitrary Factorio Lua execution.
- Hand-placing buildings via `place_from_inventory` is allowed ONLY using real
  items deducted from the player's actual inventory within real `build_distance`
  and unlocked recipes.
- Autonomous Fair-Play AI Engineer Companion (`ai_spawn`, `ai_status`, `ai_hud`,
  `ai_walk_to`, `ai_mine`, `ai_craft`, `ai_wait`, `ai_cancel`, `ai_place`,
  `ai_rotate`, `ai_configure`, `ai_repair`, `ai_transfer`, `ai_pickup`, `ai_research`, `ai_place_ghosts`): spawns an
  independent real `character` entity in the same world so the human player can
  purely spectate while the AI Engineer plays from crash-site to rocket launch
  using real walking, mining, crafting, inventory, research queueing, and ghost
  blueprints (zero teleporting, zero free items).
- DO NOT write external pixel-analysis/screenshot-scraping scripts or OS
  keyboard/mouse automation scripts — you already have full native structured
  perception (`factory_snapshot`, `find_build_site`, `craft_plan`, `render_map`,
  `find_resources`, `find_entities`, `ai_status`) and fair-play action control
  (`code_mode` + `ai_*`).
- Read MCP resource `factorio://guide/autonomous-engineer` (and
  `factorio://guide/code-mode-sdk`) or invoke prompt `autonomous_playthrough`
  before starting an autonomous session.
- Blueprints MUST still be output as exchange strings ('0...') via
  blueprint_create / blueprint_encode / blueprint_transform.

Conventions: positions are map tiles {x, y}; areas are
{left_top:{x,y}, right_bottom:{x,y}} or position+radius. Directions are
north/east/south/west (Factorio 2.x 16-way: N=0 E=4 S=8 W=12).
Start with factorio_status or factory_health_check. Prefer render_map for spatial questions.
";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCategory {
    Meta,
    Map,
    Agent,
    Build,
    Blueprint,
    Library,
    Mods,
    Control,
    Helmod,
}

impl ToolCategory {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Meta => "状态与诊断",
            Self::Map => "地图与数据",
            Self::Agent => "AI 工程师",
            Self::Build => "建造与脚本",
            Self::Blueprint => "蓝图设计",
            Self::Library => "本地蓝图库",
            Self::Mods => "模组只读",
            Self::Control => "标注与截图",
            Self::Helmod => "Helmod 产线",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub category: ToolCategory,
    pub description: &'static str,
    pub input_schema: Value,
    pub write: bool,
    pub read_only_hint: bool,
    pub destructive_hint: bool,
    pub example_args: &'static str,
}

#[derive(Debug, Clone)]
pub enum ToolOutput {
    Text(String),
    Json(Value),
    PngImage(Vec<u8>, Option<Value>),
}

impl ToolOutput {
    pub fn to_pretty_string(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Json(v) => serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string()),
            Self::PngImage(bytes, Some(meta)) => {
                let m = serde_json::to_string_pretty(meta).unwrap_or_else(|_| meta.to_string());
                format!("{m}\n[PNG image: {} bytes]", bytes.len())
            }
            Self::PngImage(bytes, None) => format!("[PNG image: {} bytes]", bytes.len()),
        }
    }

    pub fn to_mcp_content(&self) -> Vec<Value> {
        match self {
            Self::Text(s) => vec![json!({ "type": "text", "text": s })],
            Self::Json(v) => {
                let text = serde_json::to_string(v).unwrap_or_else(|_| v.to_string());
                vec![json!({ "type": "text", "text": text })]
            }
            Self::PngImage(bytes, meta) => {
                use base64::Engine as _;
                let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
                let mut out = Vec::with_capacity(2);
                if let Some(m) = meta {
                    let text = serde_json::to_string(m).unwrap_or_else(|_| m.to_string());
                    out.push(json!({ "type": "text", "text": text }));
                }
                out.push(json!({ "type": "image", "data": b64, "mimeType": "image/png" }));
                out
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEvent {
    pub timestamp: String,
    pub source: String,
    pub tool: String,
    pub duration_ms: u64,
    pub ok: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedRoboportCell {
    pub x: f64,
    pub y: f64,
    pub name: String,
    pub unit_number: Option<u64>,
    pub logistic_radius: f64,
    pub construction_radius: f64,
    pub construction_robots: u64,
    pub logistic_robots: u64,
    pub network_id: u64,
}

#[derive(Debug, Clone)]
pub struct RoboportCellCacheEntry {
    pub fetched_at: Instant,
    pub cells: Vec<CachedRoboportCell>,
}

#[derive(Debug, Clone)]
pub struct GhostOrderRecord {
    pub order_id: String,
    pub surface: String,
    pub left_top: (f64, f64),
    pub right_bottom: (f64, f64),
    pub expected_total: u64,
    pub ghosts_placed: u64,
    pub already_built: u64,
    pub created_at: Instant,
}

pub struct FactorioService {
    pub host: String,
    pub port: u16,
    pub password: Option<String>,
    pub read_only: bool,
    pub offline: bool,
    pub factorio_data: Option<PathBuf>,
    pub stream_in_game_fx: bool,
    pub stream_pacing_ms: u64,
    pub script_output: PathBuf,
    pub rcon: Arc<RconClient>,
    pub game: Factorio,
    pub library: Library,
    pub events: broadcast::Sender<LogEvent>,
    pub stream_events: broadcast::Sender<StreamEvent>,
    cached_mods: Arc<RwLock<Option<HashSet<String>>>>,
    cached_game_version: Arc<RwLock<Option<u64>>>,
    static_cache: Arc<RwLock<HashMap<String, (Instant, Value)>>>,
    /// Zero-RCON roboport coverage index keyed by surface name (60s TTL, busted on roboport/bot edits).
    roboport_coverage_cache: Arc<RwLock<HashMap<String, RoboportCellCacheEntry>>>,
    /// Fire-and-forget ghost build orders keyed by `order_id` (keeps newest 64 orders).
    ghost_orders: Arc<RwLock<HashMap<String, GhostOrderRecord>>>,
    ghost_order_seq: Arc<AtomicU64>,
    /// Serializes & paces uncached full-map read-only scans (`factory_health_check`, `factory_snapshot`,
    /// `audit_belt_network`, `trace_item_flow`, `diagnose_product`) so concurrent agents coalesce on the
    /// short TTL cache and never pile back-to-back heavy Lua sweeps into consecutive lockstep game ticks.
    heavy_scan_gate: Arc<tokio::sync::Mutex<Option<Instant>>>,
    pub ai_agent_active: Arc<AtomicBool>,
    pub default_agent_id: String,
    pub strict_code_mode: bool,
    standalone_action_streak: Arc<AtomicUsize>,
    last_physical_action: Arc<Mutex<Instant>>,
    cached_pressure: Arc<RwLock<Option<(Instant, String)>>>,
    progress_watchdog: Arc<Mutex<ProgressWatchdog>>,
    specs: Vec<ToolSpec>,
}

impl FactorioService {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        password: Option<String>,
        read_only: bool,
        library_root: Option<PathBuf>,
        script_output: Option<PathBuf>,
        timeout_secs: f64,
    ) -> Self {
        let host = host.into();
        let pass_clean = password.filter(|p| !p.is_empty());
        let rcon = Arc::new(RconClient::new(
            host.clone(),
            port,
            pass_clean.clone().unwrap_or_default(),
            Duration::from_secs_f64(timeout_secs.max(1.0)),
        ));
        let game = Factorio::new(rcon.clone(), read_only);
        let library = Library::new(library_root);
        let script_output = script_output.unwrap_or_else(crate::config::default_script_output);
        let (events, _) = broadcast::channel(256);
        let (stream_events, _) = broadcast::channel(256);
        let mut specs = Vec::with_capacity(96);
        // Place `code_mode` FIRST so LLM clients naturally prioritize batched scripting over micro-stepping!
        specs.extend(code_mode::specs());
        specs.extend(map::specs());
        specs.extend(agent::specs());
        specs.extend(build::specs());
        specs.extend(blueprint::specs());
        specs.extend(mods_control::specs());
        specs.extend(helmod::specs());
        Self {
            host,
            port,
            password: pass_clean,
            read_only,
            offline: false,
            factorio_data: crate::offline_data::detect_factorio_data_dir(),
            stream_in_game_fx: true,
            stream_pacing_ms: 0,
            script_output,
            rcon,
            game,
            library,
            events,
            stream_events,
            cached_mods: Arc::new(RwLock::new(None)),
            cached_game_version: Arc::new(RwLock::new(None)),
            static_cache: Arc::new(RwLock::new(HashMap::new())),
            roboport_coverage_cache: Arc::new(RwLock::new(HashMap::new())),
            ghost_orders: Arc::new(RwLock::new(HashMap::new())),
            ghost_order_seq: Arc::new(AtomicU64::new(0)),
            heavy_scan_gate: Arc::new(tokio::sync::Mutex::new(None)),
            ai_agent_active: Arc::new(AtomicBool::new(false)),
            default_agent_id: "ai".to_owned(),
            strict_code_mode: false,
            standalone_action_streak: Arc::new(AtomicUsize::new(0)),
            last_physical_action: Arc::new(Mutex::new(Instant::now())),
            cached_pressure: Arc::new(RwLock::new(None)),
            progress_watchdog: Arc::new(Mutex::new(ProgressWatchdog::default())),
            specs,
        }
    }

    pub fn with_offline_options(mut self, offline: bool, factorio_data: Option<PathBuf>) -> Self {
        self.offline = offline;
        if factorio_data.is_some() {
            self.factorio_data = factorio_data;
        }
        self
    }

    pub fn with_stream_options(mut self, in_game_fx: bool, pacing_ms: u64) -> Self {
        self.stream_in_game_fx = in_game_fx;
        self.stream_pacing_ms = pacing_ms;
        self
    }

    pub fn with_default_agent_id(mut self, agent_id: impl Into<String>) -> Self {
        let s = agent_id.into();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            self.default_agent_id = trimmed.to_owned();
        }
        self
    }

    pub fn with_strict_code_mode(mut self, strict: bool) -> Self {
        self.strict_code_mode = strict;
        self
    }

    pub fn clone_for_script(&self) -> Self {
        Self {
            host: self.host.clone(),
            port: self.port,
            password: self.password.clone(),
            read_only: self.read_only,
            offline: self.offline,
            factorio_data: self.factorio_data.clone(),
            stream_in_game_fx: self.stream_in_game_fx,
            stream_pacing_ms: self.stream_pacing_ms,
            script_output: self.script_output.clone(),
            rcon: self.rcon.clone(),
            game: self.game.clone(),
            library: Library::new(Some(self.library.root().to_path_buf())),
            events: self.events.clone(),
            stream_events: self.stream_events.clone(),
            cached_mods: self.cached_mods.clone(),
            cached_game_version: self.cached_game_version.clone(),
            static_cache: self.static_cache.clone(),
            roboport_coverage_cache: self.roboport_coverage_cache.clone(),
            ghost_orders: self.ghost_orders.clone(),
            ghost_order_seq: self.ghost_order_seq.clone(),
            heavy_scan_gate: self.heavy_scan_gate.clone(),
            ai_agent_active: self.ai_agent_active.clone(),
            default_agent_id: self.default_agent_id.clone(),
            strict_code_mode: self.strict_code_mode,
            standalone_action_streak: self.standalone_action_streak.clone(),
            last_physical_action: self.last_physical_action.clone(),
            cached_pressure: self.cached_pressure.clone(),
            progress_watchdog: self.progress_watchdog.clone(),
            specs: self.specs.clone(),
        }
    }

    pub fn record_ghost_order(
        &self,
        surface: String,
        left_top: (f64, f64),
        right_bottom: (f64, f64),
        expected_total: u64,
        ghosts_placed: u64,
        already_built: u64,
    ) -> String {
        let seq = self.ghost_order_seq.fetch_add(1, Ordering::Relaxed) + 1;
        let order_id = format!("gh-{seq}");
        let rec = GhostOrderRecord {
            order_id: order_id.clone(),
            surface,
            left_top,
            right_bottom,
            expected_total,
            ghosts_placed,
            already_built,
            created_at: Instant::now(),
        };
        if let Ok(mut g) = self.ghost_orders.write() {
            if g.len() >= 64
                && let Some(oldest_key) = g
                    .iter()
                    .min_by_key(|(_, v)| v.created_at)
                    .map(|(k, _)| k.clone())
            {
                g.remove(&oldest_key);
            }
            g.insert(order_id.clone(), rec);
        }
        order_id
    }

    pub fn get_ghost_order(&self, order_id: &str) -> Option<GhostOrderRecord> {
        self.ghost_orders
            .read()
            .ok()
            .and_then(|g| g.get(order_id).cloned())
    }

    /// Zero-RCON cached roboport coverage check (`60s` TTL per surface, invalidated on roboport/bot edits).
    pub async fn check_bot_coverage_cached(&self, args: Map<String, Value>) -> Result<Value> {
        let surface = args
            .get("surface")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("nauvis")
            .to_owned();
        let fresh = args.get("fresh").and_then(Value::as_bool).unwrap_or(false);

        let (left_top, right_bottom, is_area) = if let Some(area) = args.get("area") {
            let (lt, rb) = if let Some(arr) = area.as_array()
                && arr.len() >= 2
            {
                let p0 = &arr[0];
                let p1 = &arr[1];
                let x1 = p0.get("x").or_else(|| p0.get(0)).and_then(Value::as_f64);
                let y1 = p0.get("y").or_else(|| p0.get(1)).and_then(Value::as_f64);
                let x2 = p1.get("x").or_else(|| p1.get(0)).and_then(Value::as_f64);
                let y2 = p1.get("y").or_else(|| p1.get(1)).and_then(Value::as_f64);
                match (x1, y1, x2, y2) {
                    (Some(a), Some(b), Some(c), Some(d)) => ((a.min(c), b.min(d)), (a.max(c), b.max(d))),
                    _ => return Err(Error::Tool("invalid `area` array format".into())),
                }
            } else if let (Some(lt), Some(rb)) = (area.get("left_top"), area.get("right_bottom")) {
                let x1 = lt.get("x").and_then(Value::as_f64);
                let y1 = lt.get("y").and_then(Value::as_f64);
                let x2 = rb.get("x").and_then(Value::as_f64);
                let y2 = rb.get("y").and_then(Value::as_f64);
                match (x1, y1, x2, y2) {
                    (Some(a), Some(b), Some(c), Some(d)) => ((a.min(c), b.min(d)), (a.max(c), b.max(d))),
                    _ => return Err(Error::Tool("invalid `area` object format".into())),
                }
            } else {
                return Err(Error::Tool("invalid `area` format".into()));
            };
            (lt, rb, true)
        } else {
            let px = args
                .get("position")
                .and_then(|p| p.get("x"))
                .or_else(|| args.get("x"))
                .and_then(Value::as_f64);
            let py = args
                .get("position")
                .and_then(|p| p.get("y"))
                .or_else(|| args.get("y"))
                .and_then(Value::as_f64);
            let (Some(x), Some(y)) = (px, py) else {
                return Err(Error::Tool(
                    "check_bot_coverage requires `area` or `position` (`x`+`y`)".into(),
                ));
            };
            let r = args.get("radius").and_then(Value::as_f64).unwrap_or(0.0).max(0.0);
            ((x - r, y - r), (x + r, y + r), r > 0.0)
        };

        let mut cache_hit = false;
        let mut cache_age_secs = 0.0f64;
        let cells: Vec<CachedRoboportCell> = if !fresh
            && let Ok(guard) = self.roboport_coverage_cache.read()
            && let Some(entry) = guard.get(&surface)
            && entry.fetched_at.elapsed() < Duration::from_secs(60)
        {
            cache_hit = true;
            cache_age_secs = (entry.fetched_at.elapsed().as_secs_f64() * 100.0).round() / 100.0;
            entry.cells.clone()
        } else {
            let mut lua_args = Map::new();
            lua_args.insert("action".into(), json!("roboport_cells"));
            lua_args.insert("surface".into(), json!(surface.clone()));
            let raw = self.snip("ai_robot_orders", lua_args, None).await?;
            let parsed: Vec<CachedRoboportCell> = raw
                .get("cells")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| serde_json::from_value::<CachedRoboportCell>(v.clone()).ok())
                        .collect()
                })
                .unwrap_or_default();
            if let Ok(mut guard) = self.roboport_coverage_cache.write() {
                guard.insert(
                    surface.clone(),
                    RoboportCellCacheEntry {
                        fetched_at: Instant::now(),
                        cells: parsed.clone(),
                    },
                );
            }
            parsed
        };

        let cx = (left_top.0 + right_bottom.0) * 0.5;
        let cy = (left_top.1 + right_bottom.1) * 0.5;
        let point_coverage = |px: f64, py: f64| -> (bool, bool, u64, u64, usize) {
            let mut covered = false;
            let mut logi_covered = false;
            let mut best_cbots = 0u64;
            let mut best_lbots = 0u64;
            let mut covering_cells = 0usize;
            for c in &cells {
                if c.construction_radius > 0.0
                    && (px - c.x).abs() <= c.construction_radius
                    && (py - c.y).abs() <= c.construction_radius
                {
                    covered = true;
                    covering_cells += 1;
                    if c.construction_robots > best_cbots {
                        best_cbots = c.construction_robots;
                    }
                    if c.logistic_robots > best_lbots {
                        best_lbots = c.logistic_robots;
                    }
                }
                if c.logistic_radius > 0.0
                    && (px - c.x).abs() <= c.logistic_radius
                    && (py - c.y).abs() <= c.logistic_radius
                {
                    logi_covered = true;
                }
            }
            (covered, logi_covered, best_cbots, best_lbots, covering_cells)
        };

        let (center_cov, logi_cov, cbots, lbots, cov_cells) = point_coverage(cx, cy);
        let corners_cov = if is_area {
            point_coverage(left_top.0, left_top.1).0
                && point_coverage(right_bottom.0, left_top.1).0
                && point_coverage(left_top.0, right_bottom.1).0
                && point_coverage(right_bottom.0, right_bottom.1).0
        } else {
            center_cov
        };
        let nearest = cells
            .iter()
            .min_by(|a, b| {
                let da = (a.x - cx).hypot(a.y - cy);
                let db = (b.x - cx).hypot(b.y - cy);
                da.total_cmp(&db)
            })
            .map(|c| {
                let dist = ((c.x - cx).hypot(c.y - cy) * 10.0).round() / 10.0;
                json!({
                    "name": c.name,
                    "unit_number": c.unit_number,
                    "position": { "x": c.x, "y": c.y },
                    "distance": dist,
                    "construction_radius": c.construction_radius,
                    "construction_robots": c.construction_robots,
                })
            });

        Ok(json!({
            "ok": true,
            "surface": surface,
            "covered": center_cov && corners_cov,
            "center_covered": center_cov,
            "corners_covered": corners_cov,
            "logistic_covered": logi_cov,
            "construction_robots": cbots,
            "logistic_robots": lbots,
            "covering_cells": cov_cells,
            "total_cached_cells": cells.len(),
            "nearest_roboport": nearest,
            "center": { "x": (cx * 100.0).round() / 100.0, "y": (cy * 100.0).round() / 100.0 },
            "cache_hit": cache_hit,
            "cache_age_secs": cache_age_secs,
        }))
    }

    pub fn is_offline_safe(name: &str) -> bool {
        matches!(
            name,
            "blueprint_decode"
                | "blueprint_encode"
                | "blueprint_create"
                | "blueprint_transform"
                | "blueprint_book_create"
                | "blueprint_catalog"
                | "blueprint_instantiate"
                | "library_list"
                | "library_get"
                | "library_save"
                | "library_delete"
                | "lookup_locale"
                | "code_mode"
        )
    }

    pub fn blueprint_version(&self, explicit: Option<&Value>) -> Result<u64> {
        if let Some(v) = explicit {
            if let Some(n) = v.as_u64() {
                return Ok(n);
            }
            if let Some(s) = v.as_str()
                && !s.trim().is_empty()
            {
                return crate::blueprint::version_to_int(s.trim());
            }
        }
        if let Ok(guard) = self.cached_game_version.read()
            && let Some(ver) = *guard
        {
            return Ok(ver);
        }
        Ok(crate::blueprint::DEFAULT_VERSION)
    }

    pub fn from_config(cfg: &AppConfig) -> Self {
        let lib = if cfg.library_root.trim().is_empty() {
            None
        } else {
            Some(crate::library::expand_tilde(&cfg.library_root))
        };
        let so = if cfg.script_output.trim().is_empty() {
            None
        } else {
            Some(crate::library::expand_tilde(&cfg.script_output))
        };
        let fd = if cfg.factorio_data_dir.trim().is_empty() {
            crate::offline_data::detect_factorio_data_dir()
        } else {
            Some(crate::library::expand_tilde(&cfg.factorio_data_dir))
        };
        Self::new(
            cfg.rcon_host.clone(),
            cfg.rcon_port,
            if cfg.rcon_password.is_empty() {
                None
            } else {
                Some(cfg.rcon_password.clone())
            },
            cfg.read_only,
            lib,
            so,
            cfg.rcon_timeout_secs,
        )
        .with_offline_options(cfg.offline, fd)
        .with_stream_options(cfg.stream_in_game_fx, cfg.stream_pacing_ms)
    }

    pub fn subscribe_logs(&self) -> broadcast::Receiver<LogEvent> {
        self.events.subscribe()
    }

    pub fn emit_log(&self, source: &str, tool: &str, duration_ms: u64, ok: bool, summary: String) {
        let _ = self.events.send(LogEvent {
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            source: source.to_owned(),
            tool: tool.to_owned(),
            duration_ms,
            ok,
            summary,
        });
    }

    pub fn is_single_step_action_tool(name: &str) -> bool {
        matches!(
            name,
            "ai_walk_to"
                | "ai_mine"
                | "ai_craft"
                | "ai_place"
                | "ai_rotate"
                | "ai_configure"
                | "ai_repair"
                | "ai_transfer"
                | "ai_pickup"
                | "place_from_inventory"
        )
    }

    pub fn visible_tools(&self) -> Vec<&ToolSpec> {
        self.specs
            .iter()
            .filter(|s| !(s.write && self.read_only))
            .filter(|s| !self.offline || Self::is_offline_safe(s.name))
            .filter(|s| !self.strict_code_mode || !Self::is_single_step_action_tool(s.name))
            .collect()
    }

    pub fn all_tools(&self) -> &[ToolSpec] {
        &self.specs
    }

    pub fn find_tool(&self, name: &str) -> Option<&ToolSpec> {
        self.specs.iter().find(|s| s.name == name)
    }

    pub fn need_game(&self) -> Result<&Factorio> {
        if self.offline {
            return Err(Error::Tool(
                "Running in --offline achievement-safe mode: RCON and /sc commands are disabled to preserve achievements. \
                 Only offline blueprint, local library, lookup_locale, and offline code_mode tools are available."
                    .into(),
            ));
        }
        if self.password.is_none() {
            return Err(Error::Tool(
                "No RCON password configured. Set FACTORIO_RCON_PASSWORD (and FACTORIO_RCON_HOST/PORT) \
                 and start Factorio with --rcon-port/--rcon-password. Offline blueprint/library tools still work."
                    .into(),
            ));
        }
        Ok(&self.game)
    }

    pub async fn snip(&self, name: &str, args: Map<String, Value>, mod_name: Option<&str>) -> Result<Value> {
        if let Some(m) = mod_name
            && let Ok(guard) = self.cached_mods.read()
            && let Some(mods) = guard.as_ref()
            && !mods.contains(m)
        {
            return Err(Error::Factorio(format!(
                "Mod '{m}' is not active in this save (active mods cached without '{m}')"
            )));
        }
        let mut clean: Map<String, Value> = args
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .collect();
        // Always enforce fair-play fog-of-war and own-force boundaries inside Lua snippets.
        clean.insert("_fair_play".into(), json!(true));
        if self.stream_in_game_fx {
            clean.insert("_stream_fx".into(), json!(true));
        }
        self.need_game()?
            .snippet(name, Value::Object(clean), mod_name, None)
            .await
    }

    pub async fn sync_agent_hud(
        &self,
        state: Option<&str>,
        text: Option<&str>,
        hold_secs: Option<f64>,
    ) {
        if self.offline || self.read_only || self.password.is_none() {
            return;
        }
        if !self.ai_agent_active.load(Ordering::Relaxed) {
            return;
        }
        let mut args = Map::new();
        args.insert("agent_id".into(), json!(self.default_agent_id));
        if let Some(st) = state {
            args.insert("state".into(), json!(st));
        }
        if let Some(txt) = text.map(str::trim).filter(|s| !s.is_empty()) {
            args.insert("text".into(), json!(txt));
        }
        if let Some(hs) = hold_secs {
            args.insert("hold_secs".into(), json!(hs));
        }
        let _ = self.snip("ai_hud_ping", args, None).await;
    }

    pub fn resolve_bp(
        &self,
        blueprint_string: Option<&str>,
        library_path: Option<&str>,
    ) -> Result<String> {
        if let Some(s) = blueprint_string.filter(|s| !s.trim().is_empty()) {
            return Ok(s.trim().to_owned());
        }
        if let Some(p) = library_path.filter(|s| !s.trim().is_empty()) {
            if let Some(rest) = p.trim().strip_prefix("builtin/") {
                return crate::templates::instantiate_blueprint_string(rest, &Default::default());
            }
            return self.library.get(p);
        }
        Err(Error::Tool(
            "give blueprint_string or library_path (build one via blueprint_create, use blueprint_catalog for builtin/* templates, or use ai_place for direct entities)".into(),
        ))
    }

    pub async fn query_sizes(&self, names: &[String]) -> Option<HashMap<String, (i32, i32)>> {
        if self.offline || self.password.is_none() || names.is_empty() {
            return None;
        }
        let mut uniq: Vec<String> = names.iter().filter(|n| !n.is_empty()).cloned().collect();
        uniq.sort();
        uniq.dedup();
        if uniq.is_empty() {
            return None;
        }
        let res = self
            .game
            .snippet("entity_sizes", json!({ "names": uniq }), None, None)
            .await
            .ok()?;
        let obj = res.as_object()?;
        let mut map = HashMap::with_capacity(obj.len());
        for (k, v) in obj {
            if let Some(arr) = v.as_array()
                && arr.len() >= 2
                && let (Some(w), Some(h)) = (arr[0].as_i64(), arr[1].as_i64())
            {
                map.insert(k.clone(), (w as i32, h as i32));
            }
        }
        Some(map)
    }

    pub async fn call_tool(&self, source: &str, name: &str, args: Value) -> Result<ToolOutput> {
        let Some(spec) = self.find_tool(name) else {
            return Err(Error::Tool(format!("unknown tool '{name}'")));
        };
        if spec.write && self.read_only {
            return Err(Error::Tool(format!(
                "tool '{name}' is disabled in read-only mode"
            )));
        }
        if self.offline && !Self::is_offline_safe(name) {
            return Err(Error::Tool(format!(
                "tool '{name}' is disabled in --offline achievement-safe mode (0 RCON / 0 /sc)"
            )));
        }
        if self.strict_code_mode && source != "code-mode" && Self::is_single_step_action_tool(name) {
            return Err(Error::Tool(format!(
                "tool '{name}' is hidden in --strict-code-mode: batch physical actions inside a `code_mode` Rhai script (e.g. ai_walk_async, ai_craft_async, ai_mine, ai_place_batch, ai_rotate, ai_configure, ai_repair, ai_sweep, ai_pickup, ai_wait) instead of stepping one tool per turn."
            )));
        }
        let mut map = match args {
            Value::Object(m) => m,
            Value::Null => Map::new(),
            _ => return Err(Error::Tool("tool arguments must be a JSON object".into())),
        };
        // Ignore explicit JSON `null` optional arguments (e.g. Python wrappers passing `type=None`).
        map.retain(|_, v| !v.is_null());

        let bypass_cache = map
            .remove("fresh")
            .or_else(|| map.remove("no_cache"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let explicit_max_age_secs = map
            .remove("max_age_secs")
            .and_then(|v| v.as_u64())
            .map(|s| s.min(60));

        let is_heavy_full_scan = matches!(
            name,
            "factory_health_check"
                | "factory_snapshot"
                | "audit_belt_network"
                | "scan_belt_lines"
                | "audit_pipe_network"
                | "audit_pollution"
                | "inspect_rail_network"
                | "trace_item_flow"
                | "diagnose_product"
                | "diagnose_stalled_machines"
        ) && !map.contains_key("area")
            && !map.contains_key("radius")
            && !map.contains_key("position");

        let is_bounded_belt_audit = name == "audit_belt_network"
            && (map.contains_key("area") || map.contains_key("radius") || map.contains_key("position"));

        let is_coalesced_summary = matches!(
            name,
            "research_status"
                | "production_stats"
                | "power_networks"
                | "logistic_networks"
                | "trains"
                | "find_resources"
        ) && !map.contains_key("area")
            && !map.contains_key("position");

        let is_bounded_resource_scan = name == "find_resources"
            && (map.contains_key("area") || map.contains_key("position"));
        let is_obstacle_scan = name == "scan_area_obstacles";

        let is_short_inspect = name == "inspect_entity";
        let is_large_batch_inspect = is_short_inspect
            && map
                .get("targets")
                .or_else(|| map.get("positions"))
                .and_then(Value::as_array)
                .is_some_and(|a| a.len() >= 8);
        let is_short_find_entities = name == "find_entities";
        let is_short_build_site_or_alerts = matches!(name, "find_build_site" | "alerts");
        let is_noop_blueprint_cacheable = name == "ai_build_blueprint";

        // In-process cache for repeated queries (auto-invalidated on any real world-mutating write tool):
        // - 30s TTL for static prototype/recipe lookups (`recipe_info`, `search_prototypes`)
        // - 180s TTL for `find_resources` (resource tile coordinates never move; busted on `ai_mine`/`ai_clear_area`)
        // - 60s TTL for `scan_area_obstacles` (busted on `ai_mine`/`ai_clear_area`/`ai_order_deconstruct`/`ai_place`/`ai_build_blueprint`)
        // - Adaptive TTL for unbounded full-map scans on large bases (`ms >= 100` or large entity/belt counts,
        //   or explicit `max_age_secs`): 15s for `factory_health_check`, 12s for belt/pipe/pollution/rail audits,
        //   8s for `factory_snapshot`/`trace_item_flow`/`diagnose_*` — eliminates MP lockstep frame hitches
        //   while keeping small bases instant & fresh (bypass anytime with `fresh=true`)
        // - 15–45s TTL for `research_status` (busted immediately by `ai_research`/`ai_transfer`), 30s for `trains`,
        //   and 10–15s TTL + single-flight coalescing for `production_stats`, `power_networks`, `logistic_networks`
        // - 6s short TTL (+ single-flight on >=8 batch targets) for repeated identical `inspect_entity` polls,
        //   4s short TTL for identical `find_entities` storms, and 4s cooldown cache for clean 0-op `ai_build_blueprint`.
        let default_heavy_ttl = match name {
            "factory_health_check" => 15,
            "audit_belt_network"
            | "scan_belt_lines"
            | "audit_pollution"
            | "audit_pipe_network"
            | "inspect_rail_network" => 12,
            _ => 8,
        };
        let cache_ttl_secs: Option<u64> = if bypass_cache {
            None
        } else {
            match name {
                "recipe_info" | "search_prototypes" => Some(30),
                _ if is_heavy_full_scan => Some(explicit_max_age_secs.unwrap_or(default_heavy_ttl)),
                _ if is_bounded_belt_audit => Some(explicit_max_age_secs.unwrap_or(8)),
                _ if is_obstacle_scan => Some(explicit_max_age_secs.unwrap_or(60)),
                _ if is_short_inspect => Some(explicit_max_age_secs.unwrap_or(6)),
                _ if is_short_find_entities => Some(explicit_max_age_secs.unwrap_or(4)),
                "alerts" => Some(explicit_max_age_secs.unwrap_or(4)),
                "find_build_site" => Some(explicit_max_age_secs.unwrap_or(12)),
                _ if is_noop_blueprint_cacheable => Some(explicit_max_age_secs.unwrap_or(4)),
                "research_status" => {
                    let is_tech_query = map.contains_key("technology") || map.contains_key("technologies");
                    Some(explicit_max_age_secs.unwrap_or(if is_tech_query { 45 } else { 15 }))
                }
                "trains" => Some(explicit_max_age_secs.unwrap_or(30)),
                "find_resources" => Some(explicit_max_age_secs.unwrap_or(180)),
                "logistic_networks" => {
                    let inc_cov = map.get("include_coverage").and_then(Value::as_bool) == Some(true);
                    Some(explicit_max_age_secs.unwrap_or(if inc_cov { 15 } else { 10 }))
                }
                "production_stats" | "power_networks" => Some(explicit_max_age_secs.unwrap_or(10)),
                "count_entities" => Some(explicit_max_age_secs.unwrap_or(5)),
                _ => explicit_max_age_secs,
            }
        };
        let cache_key = if cache_ttl_secs.is_some() || is_heavy_full_scan {
            Some(format!("{name}:{}", Value::Object(map.clone())))
        } else {
            None
        };
        if let (Some(ck), Some(ttl)) = (cache_key.as_ref(), cache_ttl_secs)
            && ttl > 0
            && let Ok(guard) = self.static_cache.read()
            && let Some((ts, cached_val)) = guard.get(ck)
            && ts.elapsed() < Duration::from_secs(ttl)
        {
            self.emit_log(source, name, 0, true, "[cache hit]".into());
            let mut out_val = cached_val.clone();
            if source != "gui-probe" && source != "cli"
                && let Ok(mut wd) = self.progress_watchdog.lock()
            {
                let now = Instant::now();
                wd.observe(name, &out_val, now);
                if source != "code-mode"
                    && let Value::Object(ref mut obj) = out_val
                    && let Some(pressure) = wd.maybe_pressure(name, now)
                {
                    obj.insert("_progress_pressure".into(), pressure);
                }
            }
            if source != "code-mode"
                && source != "gui-probe"
                && source != "cli"
                && !spec.write
                && self.ai_agent_active.load(Ordering::Relaxed)
                && let Ok(guard) = self.last_physical_action.lock()
            {
                let idle_s = guard.elapsed().as_secs();
                if idle_s >= 30
                    && let Value::Object(ref mut obj) = out_val
                    && !obj.contains_key("_idle_alert")
                {
                    let top_task = self
                        .cached_pressure
                        .read()
                        .ok()
                        .and_then(|g| {
                            g.as_ref()
                                .filter(|(ts, _)| ts.elapsed() < Duration::from_secs(600))
                                .map(|(_, s)| s.clone())
                        })
                        .unwrap_or_else(|| {
                            "Call factory_health_check() or factory_snapshot() and execute the top P0/P1 optimization now.".to_owned()
                        });
                    obj.insert(
                        "_idle_alert".into(),
                        json!(format!(
                            "AI Engineer has had ZERO physical actions for {idle_s}s (spinning on cached reads)! Stop re-polling -> {top_task}"
                        )),
                    );
                }
            }
            return Ok(ToolOutput::Json(out_val));
        }

        // Coalesce & pace concurrent unbounded full-map scans (and full summary / bounded belt scans) so multiple
        // agents / GUI pollers never pile heavy Lua sweeps into the same 16.7ms Factorio game tick.
        let mut heavy_guard = if is_heavy_full_scan
            || is_coalesced_summary
            || is_bounded_belt_audit
            || is_bounded_resource_scan
            || is_obstacle_scan
            || is_large_batch_inspect
            || is_short_build_site_or_alerts
        {
            let g = self.heavy_scan_gate.lock().await;
            if let (Some(ck), Some(ttl)) = (cache_key.as_ref(), cache_ttl_secs)
                && ttl > 0
                && let Ok(cguard) = self.static_cache.read()
                && let Some((ts, cached_val)) = cguard.get(ck)
                && ts.elapsed() < Duration::from_secs(ttl)
            {
                self.emit_log(source, name, 0, true, "[coalesced cache hit]".into());
                let mut out_val = cached_val.clone();
                if source != "gui-probe" && source != "cli"
                    && let Ok(mut wd) = self.progress_watchdog.lock()
                {
                    let now = Instant::now();
                    wd.observe(name, &out_val, now);
                    if source != "code-mode"
                        && let Value::Object(ref mut obj) = out_val
                        && let Some(pressure) = wd.maybe_pressure(name, now)
                    {
                        obj.insert("_progress_pressure".into(), pressure);
                    }
                }
                return Ok(ToolOutput::Json(out_val));
            }
            if is_heavy_full_scan && let Some(last_ts) = *g {
                let min_gap = Duration::from_millis(100);
                let elapsed = last_ts.elapsed();
                if elapsed < min_gap {
                    tokio::time::sleep(min_gap - elapsed).await;
                }
            }
            Some(g)
        } else {
            None
        };

        let emit_feed = source != "gui-probe" && source != "cli";
        if emit_feed {
            let start_ev = stream_feed::build_start_event(source, name, &map);
            let _ = self.stream_events.send(start_ev.clone());
            stream_feed::append_event(&start_ev);
        }
        if self.stream_pacing_ms > 0 && emit_feed {
            let pace_ms = if matches!(
                name,
                "factorio_status"
                    | "list_players"
                    | "list_surfaces"
                    | "alerts"
                    | "research_status"
                    | "count_entities"
                    | "power_networks"
                    | "production_stats"
                    | "trains"
                    | "logistic_networks"
                    | "search_prototypes"
                    | "recipe_info"
                    | "factory_snapshot"
                    | "find_build_site"
                    | "craft_plan"
                    | "ai_status"
                    | "ai_hud"
                    | "ai_camera"
                    | "ai_wait"
                    | "ai_cancel"
                    | "prepare_mp_rejoin"
                    | "memo_write"
                    | "memo_query"
                    | "memo_delete"
                    | "lookup_locale"
            ) {
                self.stream_pacing_ms.min(120)
            } else {
                self.stream_pacing_ms
            };
            if pace_ms > 0 {
                tokio::time::sleep(Duration::from_millis(pace_ms)).await;
            }
        }
        let t0 = Instant::now();
        let mut res = match spec.category {
            ToolCategory::Meta | ToolCategory::Map => map::dispatch(self, name, map.clone()).await,
            ToolCategory::Agent => agent::dispatch(self, name, map.clone()).await,
            ToolCategory::Build => {
                if name == "code_mode" {
                    code_mode::dispatch(self, name, map.clone()).await
                } else {
                    build::dispatch(self, name, map.clone()).await
                }
            }
            ToolCategory::Blueprint | ToolCategory::Library => {
                blueprint::dispatch(self, name, map.clone()).await
            }
            ToolCategory::Mods | ToolCategory::Control => {
                mods_control::dispatch(self, name, map.clone()).await
            }
            ToolCategory::Helmod => helmod::dispatch(self, name, map.clone()).await,
        };
        let ms = t0.elapsed().as_millis() as u64;

        // Update cached_mods, cached_game_version, and static_cache on success
        if let Ok(ToolOutput::Json(ref mut val)) = res {
            let mutated_world = spec.write && Self::did_mutate_world(name, val);
            let is_clean_noop_bp = is_noop_blueprint_cacheable
                && !mutated_world
                && val.get("ok").and_then(Value::as_bool) == Some(true)
                && val.get("failed_count").and_then(Value::as_u64).unwrap_or(0) == 0
                && val.get("blocked_count").and_then(Value::as_u64).unwrap_or(0) == 0
                && val
                    .get("missing_items")
                    .and_then(Value::as_object)
                    .is_none_or(|m| m.is_empty())
                && val.get("total_requested").and_then(Value::as_u64).is_none_or(|req| {
                    let already = val
                        .get("already_built")
                        .or_else(|| val.get("already_present"))
                        .or_else(|| val.get("already_placed"))
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        + val.get("already_ghosted").and_then(Value::as_u64).unwrap_or(0);
                    already >= req
                });
            if is_clean_noop_bp
                && let Value::Object(ref mut obj) = *val
                && !obj.contains_key("idempotent_noop_hint")
            {
                let already = obj
                    .get("already_built")
                    .or_else(|| obj.get("already_present"))
                    .or_else(|| obj.get("already_placed"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                obj.insert(
                    "idempotent_noop_hint".into(),
                    json!(format!(
                        "IDEMPOTENT NO-OP: all blueprint entities ({already} already present/ghosted) are in place with 0 new placements/ghosts/wires — do NOT re-call ai_build_blueprint on this same anchor; move on to the next physical task!"
                    )),
                );
            }
            if mutated_world
                && let Ok(mut guard) = self.last_physical_action.lock()
            {
                *guard = Instant::now();
            }
            if let Some(directive) = val
                .get("anti_idle_directive")
                .or_else(|| val.get("action_nudge"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                && let Ok(mut g) = self.cached_pressure.write()
            {
                *g = Some((Instant::now(), directive.to_owned()));
            }
            if mutated_world {
                let busts_roboports = match name {
                    "ai_build_blueprint" => {
                        val.get("placed_count").and_then(Value::as_u64).unwrap_or(0) > 0
                    }
                    "ai_place"
                    | "ai_mine"
                    | "ai_order_deconstruct"
                    | "ai_order_upgrade"
                    | "ai_transfer"
                    | "ai_maintenance_sweep"
                    | "place_from_inventory" => true,
                    _ => false,
                };
                if busts_roboports
                    && let Ok(mut rg) = self.roboport_coverage_cache.write()
                {
                    rg.clear();
                }
            }
            if mutated_world
                && let Ok(mut guard) = self.static_cache.write()
            {
                // Invalidate short-lived state caches whenever a real world-mutating write tool succeeds
                // (never bust caches on cosmetic `ai_hud`/`ai_camera`/`memo_*`/`ai_wait` OR 0-op blueprint/place verifications!).
                // Preserve `research_status:*` across unrelated non-research/non-transfer writes (e.g. turret/belt edits),
                // `trains:*` across non-rail edits, `find_resources:*` across non-mining edits, and `scan_area_obstacles:*`
                // across non-obstacle-changing writes (bust anytime via `fresh=true`).
                let busts_research = matches!(name, "ai_research" | "ai_transfer" | "ai_maintenance_sweep");
                let busts_trains = matches!(
                    name,
                    "ai_place"
                        | "ai_build_blueprint"
                        | "ai_place_ghosts"
                        | "ai_configure"
                        | "ai_mine"
                        | "ai_order_deconstruct"
                        | "ai_order_upgrade"
                );
                let busts_resources = matches!(name, "ai_mine" | "ai_clear_area");
                let busts_obstacles = matches!(
                    name,
                    "ai_mine"
                        | "ai_clear_area"
                        | "ai_order_deconstruct"
                        | "ai_place"
                        | "ai_build_blueprint"
                        | "ai_place_ghosts"
                        | "place_from_inventory"
                );
                guard.retain(|k, _| {
                    k.starts_with("recipe_info:")
                        || k.starts_with("search_prototypes:")
                        || (!busts_research && k.starts_with("research_status:"))
                        || (!busts_trains && k.starts_with("trains:"))
                        || (!busts_resources && k.starts_with("find_resources:"))
                        || (!busts_obstacles && k.starts_with("scan_area_obstacles:"))
                });
            }
            let should_store_cache = if is_heavy_full_scan {
                if explicit_max_age_secs.is_some() {
                    explicit_max_age_secs.unwrap_or(0) > 0
                } else {
                    // Only populate the heavy-scan cache when the factory/scan is actually heavy
                    // (>= 100ms RCON/Lua time, >= 400 belts, >= 150 machines, or >= 500 built entities)
                    // so tiny maps stay 100% real-time even across external edits while large bases never hitch!
                    let machines_total = val
                        .get("machines")
                        .and_then(|m| m.get("total"))
                        .and_then(Value::as_u64)
                        .or_else(|| {
                            val.get("factory")
                                .and_then(|f| f.get("machines"))
                                .and_then(|m| m.get("total"))
                                .and_then(Value::as_u64)
                        })
                        .unwrap_or(0);
                    let belts_total = val
                        .get("belts_total")
                        .or_else(|| val.get("belts_scanned"))
                        .or_else(|| val.get("belts_checked"))
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let entity_sum: u64 = val
                        .get("factory")
                        .and_then(|f| f.get("entity_counts"))
                        .and_then(Value::as_object)
                        .map(|m| m.values().filter_map(Value::as_u64).sum())
                        .unwrap_or(0);
                    ms >= 100
                        || machines_total >= 150
                        || belts_total >= 400
                        || entity_sum >= 500
                        || (name == "audit_belt_network" && ms >= 25)
                }
            } else if is_bounded_belt_audit {
                if explicit_max_age_secs.is_some() {
                    explicit_max_age_secs.unwrap_or(0) > 0
                } else {
                    let belts_total = val
                        .get("belts_checked")
                        .or_else(|| val.get("belts_total"))
                        .or_else(|| val.get("belts_scanned"))
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    ms >= 20 || belts_total >= 10
                }
            } else if is_bounded_resource_scan {
                if explicit_max_age_secs.is_some() {
                    explicit_max_age_secs.unwrap_or(0) > 0
                } else {
                    let patches = val.get("patch_count").and_then(Value::as_u64).unwrap_or(0);
                    ms >= 5 || patches > 0
                }
            } else if is_obstacle_scan {
                if explicit_max_age_secs.is_some() {
                    explicit_max_age_secs.unwrap_or(0) > 0
                } else {
                    let obs_cnt = val.get("total").and_then(Value::as_u64).unwrap_or(0);
                    ms >= 10 || obs_cnt > 0
                }
            } else if is_short_inspect {
                if explicit_max_age_secs.is_some() {
                    explicit_max_age_secs.unwrap_or(0) > 0
                } else {
                    // Cache repeated identical `inspect_entity` polls on large/live bases (`ms >= 20`)
                    // while keeping fast tiny test maps 100% real-time; any real write invalidates immediately.
                    ms >= 20 || is_large_batch_inspect
                }
            } else if is_short_find_entities {
                if explicit_max_age_secs.is_some() {
                    explicit_max_age_secs.unwrap_or(0) > 0
                } else {
                    // Cache repeated identical `find_entities` bursts on large/live bases (`ms >= 25`)
                    // for 4s to curb 450+/window scan storms without impacting fast test maps.
                    ms >= 25
                }
            } else if is_short_build_site_or_alerts {
                if explicit_max_age_secs.is_some() {
                    explicit_max_age_secs.unwrap_or(0) > 0
                } else {
                    ms >= 20
                }
            } else if is_noop_blueprint_cacheable {
                // Only cache clean 0-op `ai_build_blueprint` verifications on live/non-trivial runs so
                // repeated identical re-verifications (11+ consecutive no-op checks) coalesce cleanly.
                is_clean_noop_bp && ms >= 20
            } else if is_coalesced_summary {
                if explicit_max_age_secs.is_some() {
                    explicit_max_age_secs.unwrap_or(0) > 0
                } else {
                    // Populate the summary cache on real factories & all static tech/resource queries so
                    // high-frequency `research_status`, `find_resources`, `trains`, and `logistic_networks` polling coalesces cleanly.
                    let researched_cnt = val
                        .get("researched_count")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let roboports_cnt = val
                        .get("total_roboports")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let item_cnt = val
                        .get("item_count")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let patches_cnt = val.get("patch_count").and_then(Value::as_u64).unwrap_or(0);
                    let is_tech_lookup = name == "research_status"
                        && (val.get("technology").is_some() || val.get("technologies").is_some());
                    let is_trains_live = name == "trains" && ms >= 25;
                    let is_resources_live = name == "find_resources" && (ms >= 5 || patches_cnt > 0);
                    ms >= 35
                        || researched_cnt >= 15
                        || roboports_cnt >= 2
                        || item_cnt >= 10
                        || is_tech_lookup
                        || is_trains_live
                        || is_resources_live
                }
            } else {
                true
            };
            if should_store_cache
                && let Some(ref ck) = cache_key
                && let Ok(mut guard) = self.static_cache.write()
            {
                if guard.len() > 256 {
                    guard.clear();
                }
                guard.insert(ck.clone(), (Instant::now(), val.clone()));
            }
            if let Some(ref mut hg) = heavy_guard {
                **hg = Some(Instant::now());
            }
            drop(heavy_guard);
            if name == "factorio_status" || name == "list_mods" {
                if let Some(mods_obj) = val.get("mods").and_then(Value::as_object)
                    && let Ok(mut g) = self.cached_mods.write()
                {
                    *g = Some(mods_obj.keys().cloned().collect());
                }
                if let Some(ver_str) = val.get("game_version").and_then(Value::as_str)
                    && let Ok(packed) = crate::blueprint::version_to_int(ver_str)
                    && let Ok(mut g) = self.cached_game_version.write()
                {
                    *g = Some(packed);
                }
            }
        }
        if emit_feed {
            let fin_ev = stream_feed::build_finish_event(source, name, &map, ms, &res);
            let _ = self.stream_events.send(fin_ev.clone());
            stream_feed::append_event(&fin_ev);
        }
        match &res {
            Ok(out) => {
                let preview: String = out
                    .to_pretty_string()
                    .replace('\n', " ")
                    .chars()
                    .take(120)
                    .collect();
                self.emit_log(source, name, ms, true, preview);
            }
            Err(e) => {
                self.emit_log(source, name, ms, false, e.to_string());
            }
        }
        // Passive macro-progress observation (zero extra RCON)
        if source != "gui-probe" && source != "cli"
            && let Ok(ToolOutput::Json(ref val)) = res
            && let Ok(mut wd) = self.progress_watchdog.lock()
        {
            wd.observe(name, val, Instant::now());
        }

        // Smart batch nudger + active anti-idle pressure + escalating macro-progress watchdog
        if source != "code-mode" && source != "gui-probe" && source != "cli" {
            if let Ok(ToolOutput::Json(Value::Object(ref mut obj))) = res
                && let Ok(mut wd) = self.progress_watchdog.lock()
                && let Some(pressure) = wd.maybe_pressure(name, Instant::now())
            {
                // Promote ESCALATED / CRITICAL watchdog directives into `action_nudge` on key read/status tools
                // so external orchestrators that only inspect `action_nudge` (ignoring `_progress_pressure`) still see it!
                let lv = pressure.get("level").and_then(Value::as_str).unwrap_or("");
                let req = pressure.get("required_action").and_then(Value::as_str).unwrap_or("");
                if matches!(lv, "ESCALATED" | "CRITICAL")
                    && !req.is_empty()
                    && matches!(
                        name,
                        "ai_status"
                            | "find_entities"
                            | "inspect_entity"
                            | "research_status"
                            | "factory_snapshot"
                            | "factory_health_check"
                            | "power_networks"
                            | "production_stats"
                            | "logistic_networks"
                            | "alerts"
                    )
                {
                    let tag = if lv == "CRITICAL" { "[WATCHDOG CRITICAL]" } else { "[WATCHDOG]" };
                    let existing = obj
                        .get("action_nudge")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    let merged = match existing {
                        Some(ex) if ex.contains(req) => ex,
                        Some(ex) => format!("{ex} | {tag} {req}"),
                        None => format!("{tag} {req}"),
                    };
                    obj.insert("action_nudge".into(), json!(merged));
                }
                obj.insert("_progress_pressure".into(), pressure);
            }
            if name == "code_mode" {
                self.standalone_action_streak.store(0, Ordering::Relaxed);
            } else if Self::is_single_step_action_tool(name) {
                let streak = self.standalone_action_streak.fetch_add(1, Ordering::Relaxed) + 1;
                if streak >= 2
                    && let Ok(ToolOutput::Json(Value::Object(ref mut obj))) = res
                {
                    obj.insert(
                        "_batch_hint".into(),
                        json!(format!(
                            "You called {streak} single-step action tools in a row. Stop stepping 1 action per turn — combine survey, walk/craft multitasking, building, and sweeping into ONE `code_mode` Rhai script!"
                        )),
                    );
                }
            } else if !spec.write
                && self.ai_agent_active.load(Ordering::Relaxed)
                && matches!(
                    name,
                    "find_entities"
                        | "verify_entities"
                        | "inspect_entity"
                        | "production_stats"
                        | "research_status"
                        | "power_networks"
                        | "ai_status"
                        | "count_entities"
                        | "factorio_status"
                        | "alerts"
                        | "factory_health_check"
                        | "factory_snapshot"
                )
                && let Ok(guard) = self.last_physical_action.lock()
            {
                let idle_s = guard.elapsed().as_secs();
                if idle_s >= 30
                    && let Ok(ToolOutput::Json(Value::Object(ref mut obj))) = res
                {
                    let top_task = self
                        .cached_pressure
                        .read()
                        .ok()
                        .and_then(|g| {
                            g.as_ref()
                                .filter(|(ts, _)| ts.elapsed() < Duration::from_secs(600))
                                .map(|(_, s)| s.clone())
                        })
                        .unwrap_or_else(|| {
                            "Call factory_health_check() or factory_snapshot() and execute the top P0/P1 optimization now.".to_owned()
                        });
                    obj.insert(
                        "_idle_alert".into(),
                        json!(format!(
                            "AI Engineer has had ZERO physical actions for {idle_s}s! Stop polling/sleeping (use ai_wait(watch_items=[...], timeout_secs=15) for fail-fast checks, never bash sleep) -> {top_task}"
                        )),
                    );
                }
            }
        }
        res
    }

    /// Returns true only when a write tool actually changed world state (excluding cosmetic/meta
    /// tools and 0-op verifications such as `ai_build_blueprint` with 0 placements/ghosts/wires),
    /// so empty checks never bust read-only caches or mask idle spin-loops.
    pub(crate) fn did_mutate_world(name: &str, val: &Value) -> bool {
        if matches!(
            name,
            "ai_hud"
                | "ai_camera"
                | "ai_wait"
                | "ai_cancel"
                | "prepare_mp_rejoin"
                | "memo_write"
                | "memo_query"
                | "memo_delete"
        ) {
            return false;
        }
        let u = |k: &str| val.get(k).and_then(Value::as_u64).unwrap_or(0);
        match name {
            "ai_build_blueprint" | "ai_place_ghosts" => {
                u("placed_count")
                    + u("ghosts_placed")
                    + u("wires_connected")
                    + u("cleared_count")
                    + u("decon_span_count")
                    + u("deconstruct_belts_ordered")
                    > 0
            }
            "ai_place" => {
                if val.get("already_placed").and_then(Value::as_bool) == Some(true) {
                    return false;
                }
                if let Some(pc) = val.get("placed_count").and_then(Value::as_u64) {
                    return pc > 0;
                }
                val.get("ok").and_then(Value::as_bool) != Some(false)
            }
            "ai_order_deconstruct" | "ai_order_upgrade" => {
                u("ordered_count")
                    + u("cancelled_count")
                    + u("ghosts_removed")
                    + u("updated_count")
                    > 0
            }
            "ai_flush_belt" => u("picked_total") + u("belts_cleaned") > 0,
            _ => {
                if val.get("ok").and_then(Value::as_bool) == Some(false) {
                    u("placed_count")
                        + u("ghosts_placed")
                        + u("wires_connected")
                        + u("mined_count")
                        + u("repaired_count")
                        + u("transferred_count")
                        > 0
                } else {
                    true
                }
            }
        }
    }

    pub async fn close(&self) {
        self.rcon.close().await;
    }

    pub fn prompts_list() -> Value {
        json!([
            {
                "name": "autonomous_playthrough",
                "title": "Autonomous AI Engineer Playthrough (Spectator Mode)",
                "description": "Start a full fair-play autonomous playthrough using the independent AI Engineer Companion (ai_*) and code_mode while the human player spectates.",
                "arguments": [
                    { "name": "goal", "description": "target milestone (e.g. 'automate red+green science' or 'launch rocket')", "required": false },
                    { "name": "constraints", "description": "optional challenge rules (e.g. 'Logistic Network Embargo: no blue/purple/green chests')", "required": false }
                ]
            },
            {
                "name": "factory_overview",
                "title": "Factory overview",
                "description": "Survey the factory: status, production, power, research and bottlenecks.",
                "arguments": [
                    { "name": "surface", "description": "surface name (default nauvis)", "required": false }
                ]
            },
            {
                "name": "helmod_plan",
                "title": "Plan with Helmod",
                "description": "Plan a production line in Helmod and report machines, power and raw inputs.",
                "arguments": [
                    { "name": "product", "description": "target product name", "required": true },
                    { "name": "rate", "description": "target production rate (e.g. '60/min')", "required": true },
                    { "name": "inputs", "description": "comma-separated external inputs", "required": false }
                ]
            },
            {
                "name": "blueprint_design",
                "title": "Design and place a blueprint",
                "description": "Design a blueprint from a description, check it, and place it near a position.",
                "arguments": [
                    { "name": "description", "description": "what the blueprint should do", "required": true },
                    { "name": "near_x", "description": "target area x coordinate", "required": false },
                    { "name": "near_y", "description": "target area y coordinate", "required": false }
                ]
            }
        ])
    }

    pub fn get_prompt(name: &str, args: &Map<String, Value>) -> Result<Value> {
        let str_arg = |k: &str, default: &str| -> String {
            args.get(k)
                .and_then(|v| {
                    v.as_str()
                        .map(ToOwned::to_owned)
                        .or_else(|| Some(v.to_string()))
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| default.to_owned())
        };
        let (desc, text) = match name {
            "autonomous_playthrough" => {
                let goal = str_arg("goal", "progress cleanly from crash site to automated science and rocket launch");
                let constraints = str_arg("constraints", "strict fair play, zero cheats, human player purely spectating");
                (
                    "Start a full fair-play autonomous playthrough using the AI Engineer Companion (ai_*) and code_mode.",
                    format!(
                        "You are the autonomous Factorio AI Engineer. Goal: {goal}. Constraints: {constraints}.\n\n\
                         First read MCP resource `factorio://guide/autonomous-engineer` (and `factorio://guide/code-mode-sdk`).\n\
                         Operating rules:\n\
                         1. NEVER write pixel-scraping/screenshot-analysis scripts or OS keyboard/mouse automation. Use native MCP tools (`ai_*`) and `code_mode` only.\n\
                         2. Spawn your AI Engineer character via `ai_spawn(handover_from_player=true)` if not active, and scout nearby resources in ONE `code_mode` call.\n\
                         3. Batch multi-step actions (mine -> craft -> place -> refuel -> research) inside `code_mode` Rhai scripts (`#{{}}` maps, `tool(...)` not `call(...)`, `say(...)` for livestream narration).\n\
                         4. Remember Factorio 2.x inserter `direction` points toward the PICKUP side (opposite of item flow).\n\
                         5. NEVER sit idle or run long sleep loops: immediately act on `optimization_queue` / `action_nudge` from `factory_snapshot`, `factory_health_check`, `ai_status`, and `production_stats` — fix boiler fuel, power headroom, empty turrets, contaminated belts (`ai_transfer` on belts), production deficits, and keep research queued via `ai_research`."
                    ),
                )
            }
            "factory_overview" => {
                let surface = str_arg("surface", "nauvis");
                (
                    "Survey the factory: status, production, power, research and bottlenecks.",
                    format!(
                        "Give me an overview of my Factorio factory on surface '{surface}'. Use factorio_status, \
                         production_stats (one_hour window, sort by produced and by consumed), power_networks, research_status, \
                         logistic_networks and find_entities(type='assembling-machine'/'furnace'/'mining-drill', details=true) to find \
                         machines that are not 'working' (no ingredients, output full, no power...). Summarize the main production rates, \
                         power headroom, research progress and the top bottlenecks with concrete suggestions."
                    ),
                )
            }
            "helmod_plan" => {
                let product = str_arg("product", "automation-science-pack");
                let rate = str_arg("rate", "60/min");
                let inputs = str_arg("inputs", "iron-plate, copper-plate");
                (
                    "Plan a production line in Helmod and report machines, power and raw inputs.",
                    format!(
                        "Plan production of {product} at {rate} using Helmod. Steps: helmod_create_model with the recipe that makes \
                         {product} and the objective (choose the time unit that matches the rate), then helmod_build_chain with \
                         exclude=[{inputs}] so those stay external inputs, optionally helmod_configure_recipe(recipe_id='all', ...) \
                         for machine tiers/modules, then helmod_get_model. Report the machine counts per recipe (rounded up), total \
                         power, and the required input rates. The model will show up in the player's Helmod GUI."
                    ),
                )
            }
            "blueprint_design" => {
                let description = str_arg("description", "smelting array");
                let near_x = str_arg("near_x", "0");
                let near_y = str_arg("near_y", "0");
                (
                    "Design a blueprint from a description, check it, and output the exchange string for the player.",
                    format!(
                        "Design a Factorio blueprint: {description}. Look up exact prototype names with search_prototypes/recipe_info, \
                         lay it out with blueprint_create (position_mode='tile', directions north/east/south/west) and check the ASCII \
                         preview, validate it with validate_in_game=true, and check material stock with blueprint_bom_compare. \
                         Optionally inspect explored space near ({near_x}, {near_y}) with render_map. \
                         Output the full blueprint exchange string ('0...') clearly so the player can copy and paste it in-game themselves, \
                         and save it to the local library if it is reusable."
                    ),
                )
            }
            other => return Err(Error::Tool(format!("unknown prompt '{other}'"))),
        };
        Ok(json!({
            "description": desc,
            "messages": [{
                "role": "user",
                "content": { "type": "text", "text": text }
            }]
        }))
    }
}

pub(crate) fn obj_schema(props: Value, required: &[&str]) -> Value {
    let mut m = Map::new();
    m.insert("type".into(), json!("object"));
    m.insert("properties".into(), props);
    if !required.is_empty() {
        m.insert("required".into(), json!(required));
    }
    Value::Object(m)
}

pub(crate) fn str_opt<'a>(args: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    args.get(k).and_then(Value::as_str)
}

pub(crate) fn bool_or(args: &Map<String, Value>, k: &str, default: bool) -> bool {
    args.get(k).and_then(Value::as_bool).unwrap_or(default)
}

pub(crate) fn i64_or(args: &Map<String, Value>, k: &str, default: i64) -> i64 {
    args.get(k).and_then(Value::as_i64).unwrap_or(default)
}

pub(crate) fn f64_or(args: &Map<String, Value>, k: &str, default: f64) -> f64 {
    args.get(k).and_then(Value::as_f64).unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_output_with_meta_includes_text_and_image_blocks() {
        let meta = json!({
            "ok": true,
            "status": "captured",
            "path": "/tmp/factorio-mcp/shot-abc.png",
            "bytes": 4
        });
        let out = ToolOutput::PngImage(vec![137, 80, 78, 71], Some(meta));
        let blocks = out.to_mcp_content();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "text");
        let parsed: Value = serde_json::from_str(blocks[0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["path"], "/tmp/factorio-mcp/shot-abc.png");
        assert_eq!(blocks[1]["type"], "image");
        assert_eq!(blocks[1]["mimeType"], "image/png");
    }

    #[test]
    fn did_mutate_world_skips_cosmetic_and_zero_op_blueprint_checks() {
        assert!(!FactorioService::did_mutate_world("ai_hud", &json!({"ok": true})));
        assert!(!FactorioService::did_mutate_world(
            "ai_build_blueprint",
            &json!({"ok": true, "placed_count": 0, "ghosts_placed": 0, "wires_connected": 0, "already_built": 12})
        ));
        assert!(FactorioService::did_mutate_world(
            "ai_build_blueprint",
            &json!({"ok": true, "placed_count": 0, "ghosts_placed": 0, "wires_connected": 2})
        ));
        assert!(!FactorioService::did_mutate_world(
            "ai_place",
            &json!({"ok": true, "already_placed": true})
        ));
        assert!(FactorioService::did_mutate_world(
            "ai_place",
            &json!({"ok": true, "placed_count": 1})
        ));
        assert!(!FactorioService::did_mutate_world(
            "ai_order_deconstruct",
            &json!({"ok": true, "ordered_count": 0})
        ));
        assert!(FactorioService::did_mutate_world(
            "ai_rotate",
            &json!({"ok": true})
        ));
    }
}
