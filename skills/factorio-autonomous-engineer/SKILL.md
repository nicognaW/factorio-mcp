---
name: factorio-autonomous-engineer
description: Operational playbook for AI agents playing or assisting Factorio 2.x (vanilla & Space Age) through `factorio-mcp`. Teaches fair-play autonomous gameplay via the AI Engineer Companion (`ai_*`), single-turn `code_mode` Rhai scripts, zero-cheat blueprint/Helmod workflows, and how to avoid pixel-scraping, keyboard/mouse hacks, and inserter orientation bugs.
---

# Factorio Autonomous Engineer Playbook (`factorio-mcp`)

Use this skill whenever you are connected to `factorio-mcp` to diagnose a factory, design blueprints, plan Helmod production lines, or autonomously play Factorio 2.x while the human player spectates.

---

## 1. Golden Rules (Read First)

1. **MANDATORY — Script-First Execution (`code_mode`), NEVER Micro-Step One Tool Per Turn!**
   - Any routine with **2 or more steps** (e.g., survey → craft → walk → place → fuel, or sweep → expand → research) **MUST** be executed inside **ONE `code_mode` Rhai script** (up to 32 SDK calls per turn) instead of pausing to think between every single walk/mine/craft/place!
   - When running under `--strict-code-mode` (`FACTORIO_MCP_STRICT_CODE_MODE=1`), single-step physical tools are hidden completely and MUST be invoked inside `code_mode`.
2. **NEVER write screenshot/pixel-analysis or OS keyboard/mouse scripts** (`/dev/uinput`, `xdotool`, `pyautogui`, `SendInput`, PIL pixel parsers). You already have full native structured perception (`factory_snapshot`, `find_build_site`, `craft_plan`, `render_map`, `find_resources`, `find_entities`, `ai_status`) and fair-play physical character control (`code_mode` + `ai_*`).
3. **Start every planning cycle with 1-shot decision tools (`factory_snapshot`, `find_build_site`, `craft_plan`)**:
   - Call **`factory_snapshot()`** instead of 8 separate read calls — it returns AI status, active background jobs, craftable items, distance-sorted stalled machines (with exact `fuel_count` & `output_items`), 1m production/power, research + Factorio 2.1 `research_trigger`s, and nearest charted ores + water in **1 single tick**.
   - Call **`find_build_site`** (`mode="offshore_pump"`, `mode="mining_drill"`, `mode="area"`, or `mode="check"`) to get guaranteed-valid build coordinates & exact drill `drop_position` / `direct_furnace_position` on the first try — never guess coordinates blindly!
   - Call **`craft_plan(item, count)`** to compute the full recursive BOM, exact `missing_from_backpack` deficit, and topological prerequisite tech chain in one shot.
3. **Multitask like a real human engineer (`wait: false` + `ai_wait`)**:
   - Fire **`ai_craft(recipe, count, wait=false)`** AND **`ai_walk_to(x, y, wait=false)`** together so the AI Engineer physically walks along its glowing cyan A* route **while hand-crafting simultaneously**, and while in transit run `factory_snapshot`, `find_build_site`, `blueprint_create`, `helmod_*`, or `ai_research` in parallel! Then synchronize with **`ai_wait(until=["walk", "craft"])`** right before placing.
4. **Batch work with `code_mode` instead of 15 separate turns.** Combine `snapshot()`, `find_build_site(...)`, coordinate math, loops, live livestream narration (`say("...")`), non-blocking `ai_craft_async` + `ai_walk_async` + `ai_wait`, placing, and refueling into ONE sandboxed Rhai script call.
5. **Never sleep blindly or spam polling tools.**
   - **NEVER run `sleep 60..300`** to check if a production line started producing! Use **`ai_wait(watch_items=["..."], watch_entities=[...], timeout_secs=15)`** (or `ai_verify` / `ai_verify_entities` in `code_mode`) — it wakes immediately on `+1` output and **fails fast in 3s** with full stall diagnosis if a machine is starved, jammed, or stacked.
   - For in-place machine/belt/inserter upgrades (e.g. `assembling-machine-1` → `assembling-machine-2`), ALWAYS use **`ai_place(..., replace_existing=true)`** so Factorio performs an atomic `fast_replace` (preserving recipe & internal items with ZERO gap so adjacent inserters never jam).
   - While one line ramps up, immediately execute the top item in `optimization_queue` / `_idle_alert` / `action_nudge`.
   - Use `recipe_info(recipes=[...])` to fetch up to 32 recipes in one call, or `craft_plan` for recursive trees.
6. **Respect Strict Fair-Play Constraints:**
   - Zero free items: `ai_place` and `place_from_inventory` deduct real items from real backpacks.
   - Zero teleporting: `ai_walk_to` physically walks using Factorio's `walking_state`.
   - Zero fog-of-war peeking: explore organically by walking the AI Engineer or checking charted areas.
   - If the player requested achievements such as **Logistic Network Embargo**, NEVER research `logistic-system` and NEVER craft/place `requester-chest`, `active-provider-chest`, or `buffer-chest` (only `passive-provider-chest` & `storage-chest` are allowed).

---

## 2. Critical Factorio 2.x Geometry & Orientation Rules

- **Coordinate system**: `+X` = East, `-X` = West, `+Y` = South, `-Y` = North.
- **Cardinal directions** (16-way enum): `north = 0`, `east = 4`, `south = 8`, `west = 12`. Non-rail entities MUST use cardinal `0 / 4 / 8 / 12` only (diagonals are rejected).
- **CRITICAL — Inserter Direction Pitfall**:
  In Factorio 2.x, an inserter's `direction` points toward its **PICKUP** side (**opposite** of item movement!):

  | Desired Item Flow | `direction` String | `direction` Int |
  | :--- | :--- | ---: |
  | Pick from **West** → Drop **East** | `"west"` | `12` |
  | Pick from **East** → Drop **West** | `"east"` | `4` |
  | Pick from **North** → Drop **South** | `"north"` | `0` |
  | Pick from **South** → Drop **North** | `"south"` | `8` |

- **Belt / Mining Drill Direction**: points toward the **output / travel** side (normal intuition: belt moving East = `"east"` / `4`).

---

## 3. Recommended Spectator-Mode Workflow (Crash Site → Rocket)

### Step 0 — Spawn Your AI Engineer & Survey Once

At the start of a spectator playthrough, spawn your independent AI Engineer character (`ai_spawn`). If the human player is purely spectating and wants to hand over starting items (burner drill, stone furnace, iron plates), pass `handover_from_player: true`:

```rhai
// Single code_mode call to bootstrap and survey starting ores!
say("AI 工程师就位，开始勘察出生点周围矿脉...");
let me = ai_spawn(#{ name: "AI 工程师", handover_from_player: true });
let ores = find_resources(#{ position: me.position, radius: 96 });
let status_now = status();
#{
  agent: me,
  version: status_now.game_version,
  mods: status_now.mods,
  ore_patches: ores.patches
}
```

> **Rhai Syntax Reminders (`code_mode`)**:
> - Map/object literals MUST start with `#`: `#{ x: 1, y: 2 }` (NOT `{ x: 1, y: 2 }`).
> - To invoke any arbitrary MCP tool by name, use `tool("tool_name", #{ ... })` — **never** `call(...)` (`call` is a Rhai reserved keyword).
> - Call `say("中文或英文解说")` before major actions so the Rune GUI Livestream Stage **and** the AI Engineer's overhead HUD narrate your plan to viewers in real time.
> - Use `ai_hud(state="thinking", text="下一步计划...")` (or the optional `hud: "去挖煤建石炉"` parameter on `ai_walk_to` / `ai_mine` / `ai_craft` / `ai_place` / `ai_transfer` / `code_mode`) to keep a crisp ~10-char next-step caption above the AI Engineer's head alongside its live status icon (思考 / 脚本 / 行动 / 待机).

### Phase 1 — Self-Fueling, Low-Maintenance Automation First (Coal + Iron + Stone)

> **Low-Maintenance Rule**: NEVER trap yourself in long manual patrol/refuel loops! Transition to self-feeding coal drills and coal+ore belts as early as possible so machines run continuously with minimal babysitting.

1. Walk to the nearest **coal** patch and **stone** patch (`ai_mine` auto-walks into reach).
2. Place 2 `burner-mining-drill`s facing each other on coal (a **zero-maintenance self-fueling coal loop**!) and feed 1 coal into one drill via `ai_transfer(unit_number, #{ put: #{ coal: 2 } })`. When expanding to a coal belt, use `burner-inserter`s to self-feed the coal drills and boilers directly from the coal belt.
3. Place `burner-mining-drill` → `stone-furnace` directly face-to-face on **iron-ore** and **copper-ore**, and as soon as you have ~40 iron plates, transition to a **coal + ore mixed belt** feeding a smelter row with inserters instead of hand-carrying ore!
4. Whenever `factory_health_check` or `factory_snapshot` shows `no_fuel`, `missing_science_packs`, or full furnace outputs, use **area sweep** in ONE call instead of 10 individual calls: `ai_transfer(radius=24, take_all=true, refuel={"item": "coal", "min_fuel": 5, "put_each": 10}, restock={"lab": {"automation-science-pack": 10}})` (or `ai_sweep(24, #{ take_all: true, refuel: #{ item: "coal", min_fuel: 5, put_each: 10 }, restock: #{ lab: #{ "automation-science-pack": 10 } } })` in `code_mode`). It strictly uses `get_output_inventory()` (never steals coal fuel from furnaces!) and walks along a nearest-neighbor route covering all in-reach machines per stop. Use `ai_pickup(x, y)` to hold `F` and scoop items off belts or ground.

```rhai
// Example: mine stone, hand-craft a stone furnace, place it, and load coal + iron ore
say("采集石矿并手搓石炉...");
let res = find_resources(#{ name: "stone", radius: 80 });
let p = res.patches[0].center;
ai_mine(p.x, p.y, 5);
ai_craft("stone-furnace", 1);
let me = ai_status();
let placed = ai_place("stone-furnace", me.position.x + 2.0, me.position.y);
if placed.placed_count == 1 {
  let u = placed.placed[0].entity.unit_number;
  ai_transfer(u, #{ put: #{ coal: 5, "iron-ore": 10 } });
}
placed
```

### Phase 2 — Steam Power, Labs & Red/Green Science

1. Scout water (`render_map`) for an `offshore-pump` → `boiler` → 2× `steam-engine` + `small-electric-pole` power plant.
2. Fuel boilers (`ai_transfer` or belt from electric coal drills).
3. Place `lab`s, load `automation-science-pack`, and start research with `ai_research("automation")` (followed by `"logistics"`, `"logistic-science-pack"`, `"steel-processing"`).
4. Always verify prerequisites via `research_status` before calling `ai_research`.

### Phase 3 — Scaling with Helmod, Blueprints & Ghosts

1. **Plan ratios first**: If Helmod is installed (check `status().mods`), use `helmod_create_model` + `helmod_build_chain` + `helmod_get_model` to calculate exact machine counts and power.
2. **Design reusable layouts**: Use `blueprint_create(position_mode="tile", check_overlap=true)` and inspect the layout.
3. **Check materials**: Run `blueprint_bom_compare` against live logistic storage before scaling.
4. **Place ghosts for bots (or build from backpack)**:
   - Early game (no bots): use `ai_place` (or `place_from_inventory` when assisting the human player).
   - Mid/late game (construction bots unlocked): stamp layouts as ghosts with `ai_place_ghosts(bp_str, x, y)` so construction bots build them from real logistic chests!
   - When the human player asks for a blueprint to paste manually, ALWAYS output the `0...` exchange string cleanly.

### Phase 4 — Space Age 2.1 Progression Notes

- When `space-age` is active in `status().mods`:
  - `rocket-silo` only requires Red + Green + Blue science (50 `rocket-part`s; each part = `1 processing-unit + 1 low-density-structure + 1 rocket-fuel`).
  - Rocket launches use `space-platform-starter-pack` (satellite is removed in Space Age).

---

## 4. High-Level Compilers, Construction Robots & Maintenance (`v0.8.0+`)

Stop hand-calculating belt/pipe/pole coordinates or chasing symptoms across 20 tool calls:
- **End-to-end root-cause & physical item-flow tracers**: run `diagnose_product("chemical-science-pack")` to pinpoint the #1 upstream bottleneck in 1 tick, or `trace_item_flow("inserter", #{ target_pos: #{ x: 20.5, y: 14.5 } })` to map the complete producer -> output inserter -> multi-hop belt/splitter/underground/hijacking-inserter flow graph, find inventory hotspots, and pinpoint the exact first broken tile (`gap_pos`, `reversed_belt`, `blocked_splitter_filter`, `diverted_by_inserter_at`, `unconnected_underground`).
- **Factorio 2.0/2.1 Rail & Train Automation (`ai_configure`)**: configure `train-stop` (`station_name`, `trains_limit`, `priority`, `color`, circuit toggles), `locomotive` (`train_group`, `schedule` with rich `wait_conditions`, Factorio 2.0 `interrupts` for auto-refuel, `manual_mode: false`, `couple`/`uncouple`), and `cargo-wagon` (`slot_filters`, `bar`) in-place within reach!
- **Auto-routing & outpost compilers** (read-only, charted tiles only):
  - `plan_belt_route(from, to)` / `plan_pipe_route(from, to)` — A* routing with automatic `underground-belt` / `pipe-to-ground` obstacle jumps & straight-pipe compression, returning ready-to-build `entities` + `bom`.
  - `plan_pole_route(only_unpowered=true)` — minimal electric pole coverage + main-grid bridge poles.
  - `plan_mining_outpost(resource, position)` — compact double-row drill array + shared central belts + inline poles (never blocking drill drop tiles) + `bom` + `output_belt_ends`.
- **Whole-blueprint & robot planners**:
  - `ai_build_blueprint(blueprint_string/entities, upgrade_map={"assembling-machine-1": "assembling-machine-2"})` — stamps ghosts automatically inside construction-robot coverage, or executes idempotent TSP hand-building with obstacle clearing outside coverage.
  - `ai_order_deconstruct` (`Alt+D`, supports `only_depleted_drills`, `only_dangling_inserters`) & `ai_order_upgrade` (`Alt+U`, supports `mapping`) for real construction bots.
- **Circuit control for advanced oil cracking & mall caps**:
  - `ai_wire(from_unit, to_unit, wire="red"|"green"|"copper")` + `ai_configure(unit_number, circuit_enable_disable=true, circuit_condition={first_signal: "heavy-oil", comparator: ">", constant: 15000})`.
- **Single-call ops & event-driven waits**:
  - `ai_fetch_items(items=bom)` — walks shortest TSP path across charted mall chests to pull exact missing BOM items.
  - `ai_maintenance_sweep(radius=160)` — single-call P0/P1 sweep (refuel starving boilers → restock empty ammo turrets → repair damaged buildings → unjam inserters → flush contaminated belts).
  - `ai_wait(until_events=["any_p0", "research_done"], timeout_secs=30)` — event-driven wakeup instead of blind `sleep`.

---

## 5. Black-Box Blueprints, Belt Mastery, Commute Discipline & Factorio 2.1 Defense (`v0.9.0+`)

### 5.1 Stamp Verified Black-Box Blueprints Instead of Hand-Inventing Spaghetti
- **STOP designing smelting columns, 3:2 green circuits, red/green/blue science, 4x4 balancers, 4-lane bus taps, oil cracking, or perimeter walls from raw tile coordinates!**
- Follow the 5-step Black-Box Engineering Workflow:
  1. `blueprint_catalog(category=...)` — browse 21 built-in engine-verified Factorio 2.1 black-box templates (`smelting/column_12`, `power/steam_5_10_block`, `intermediates/green_circuit_3_2`, `oil/advanced_cracking_circuit`, `science/red_green_combo`, `science/lab_array_8`, `belts/balancer_4x4`, `belts/bus_tap_4lane`, `belts/lane_merge_t`, `mall/starter_essentials`, `defense/flamethrower_dragon_teeth`, etc.).
  2. `find_build_site(width=footprint.width, height=footprint.height)` — reserve a clean flat rectangle.
  3. `blueprint_instantiate(id, x, y, direction, upgrade_map)` — returns the exact `blueprint_string`, recalculated `bom`, rotated `tileable_step`, AND exact world-space `inputs[]` & `outputs[]` port coordinates!
  4. `ai_fetch_items(blueprint_string=...)` — pull the ENTIRE BOM from mall chests in ONE trip.
  5. `ai_build_blueprint(entities=... or blueprint_string=..., x=..., y=...)` — stamp via bots (if covered) or TSP hand build, then connect ONLY the clean outer `outputs[]` → `inputs[]` ports using `plan_belt_route` / `plan_pipe_route`!

### 5.2 Belt Network Hygiene (Zero Head-On / Zero Lane Contamination / Zero Wall-Off)
- Run `audit_belt_network()` after building or editing major lines to catch ALL 5 lethal defects BEFORE machines starve:
  1. `head_on_belts` (two belts pointing into each other)
  2. `unpaired_underground_belts` (orphan input/output causing silent back-up or side-spill)
  3. `contaminated_lanes` (2+ item types sharing ONE lane)
  4. `obstacle_gaps` (belt aimed into a rock/tree or missing 1-tile bridge)
  5. `dead_end_loaded_belts` (loaded belt with no receiver)
- Clean dirty belt segments **in-place without dismantling belts** via `ai_flush_belt(x, y, remove_items=[...])` (or `keep_items=[...]`).
- Inserting a 2x1 `splitter` or `underground-belt` over live straight belts works in 1 call (`ai_place` auto-picks up own-force plain belts under the footprint via `replace_belt=true`).
- Before rotating a loaded dual-lane belt, check `carried_by_lane` or pass `guard_loaded_lanes=true` on `ai_rotate` so you NEVER cut off another product riding the opposite lane (use `belts/bus_tap_4lane` or a splitter instead!).
- On long belt runs (`>= 16` tiles), pass `walkway_gap_every=16` to `plan_belt_route` so long lines stay walkable and never wall off the factory.

### 5.3 Minimize Commuting — Walking Is Slow (~9 tiles/s!)
- Watch `est_walk_secs`, `actual_walk_secs`, `auto_walk_cost`, and `commute` telemetry returned by `ai_walk_to`, `ai_status`, and `factory_snapshot`.
- **Anti-belt-sweep is built-in**: `ai_walk_to` routes around belts natively (`avoid_belts=true`), counter-steers belt drift when crossing buses, steps off belts before stopping, and automatically steps off belts if idle.
- **Do MORE per trip**: finish ALL builds, wiring, repairs & sweeps in one neighborhood before leaving; fetch the complete BOM in ONE `ai_fetch_items` trip; carry spare belts/poles/inserters/ammo/repair-packs; queue `ai_craft(wait=false)` BEFORE walking >25 tiles; pave main corridors with stone-brick/concrete; and rush Construction Robots + Roboports!

### 5.4 Factorio 2.1 Biter Pathfinding & Zero-Damage Defense Engineering (FFF #121 / #316 / #317)
Understanding Factorio 2.1's enemy pathfinding & path-cache engine lets you build **near-zero wall-damage defenses** without any cheats:
1. **Why Dragon's Teeth ("梅花桩") prevent wall-chewing**: Biters use hierarchical A* (FFF #317) and are non-colliding with each other in attack mode (FFF #316). When outer `stone-wall` teeth have **open ≥2-tile staggered weave gaps** inside Flamethrower + Gun Turret range, biters path through the open weave instead of chewing walls — and burn to death in flamethrower fire with **0 wall damage**! Use built-in `defense/flamethrower_dragon_teeth`.
2. **Beware the Path Cache Trap (FFF #121 `use_path_cache` & Path Snapping)**: Factorio caches paths (including wall-breaking paths!) and snaps later waves onto cached routes. Once ANY sealed maze, narrow 1-tile choke, or pinched corner forces a wave to chew a wall tile, **subsequent waves snap onto that same wall-chewing path repeatedly**!
   - **Rule A**: NEVER build enclosed/sealed Dragon's Teeth mazes — always keep ≥2-tile open weave corridors.
   - **Rule B**: NEVER pinch Dragon's Teeth tight against a lake shoreline or cliff edge — shoreline pinch points trap pathing and cause biters to chew the wall/lake junction! Leave clean fire coverage or an open killzone lane at lake transitions.
   - **Rule C**: Keep ALL outer Dragon's Teeth well inside Flamethrower Turret range (`6..30` tiles; optimal `10..20` tiles) AND Gun/Laser Turret range (`18..24` tiles) so spitters cannot park outside turret range and chip outer walls uncontested.
   - **Rule D**: Maintain at least a **2-tile gap** between the main inner wall and turrets so Behemoth biters/spitters cannot splash turrets behind the wall.
3. **Artillery Retaliation**: Artillery counter-attack waves target the artillery gun directly and indiscriminately attack blocking structures (including walls). Place artillery behind deep Flamethrower + Laser coverage (or isolated fortified firebases), never behind thin gun-only walls.
4. **Protect Construction Robots from Active Fire**: Keep defensive roboports set back slightly behind turrets (so outer Dragon's Teeth sit near the edge or wait until fire subsides) to avoid waves of bots flying straight into active flamethrower flames/spitter acid mid-raid (which loses bots AND triggers biter aggro right onto the wall!).

---

## 6. Health & Recovery Loop

Run `factory_health_check` periodically (once every few minutes, NOT every second):
- `no_fuel` / `empty_turrets` / `damaged` → run `ai_maintenance_sweep()` in 1 call (or `ai_transfer` / `ai_repair`).
- `no_ingredients` → run `diagnose_product("<item>")` to pinpoint the #1 root cause in 1 tick.
- `output_full` → collect via `ai_transfer(unit, #{ take_all: true })` or expand downstream consumption.
- `power_warnings` / `no_power` → run `plan_pole_route(only_unpowered=true)` or check `power_networks` to expand boilers/steam/solar.
- `out_of_reach` → `ai_mine` / `ai_place` / `ai_transfer` have `auto_walk: true` by default, or call `ai_walk_to(x, y)` directly.
- `missing_item` → run `ai_fetch_items(items=...)` to pull from mall chests, or `ai_mine` + `ai_craft`.

See `references/code-mode-sdk.md` (or MCP resource `factorio://guide/code-mode-sdk`) for the complete `code_mode` function reference.
