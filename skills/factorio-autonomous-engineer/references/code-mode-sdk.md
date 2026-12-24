# `code_mode` Sandboxed Rhai SDK Quick Reference

`code_mode` executes a pure-Rust sandboxed Rhai script inside `factorio-mcp` (max 64 SDK calls, 50,000 ops, 120s timeout; no raw Lua, filesystem, or OS access). All calls inherit fair-play rules, fog-of-war, inventory checks, and `--read-only` / `--offline`.

## Rhai Syntax Essentials

```rhai
// Map literals ALWAYS start with `#`
let pos = #{ x: 10.0, y: -4.0 };
// Arrays & loops
let ents = [];
for i in 0..4 {
  ents.push(#{ name: "transport-belt", x: i, y: 0, direction: "east" });
}
// Generic tool call (NEVER use `call(...)`, it is a Rhai reserved keyword!)
let tags = tool("map_tags", #{});
```

## Available SDK Functions

### 1-Shot Decision Intelligence & Diagnostics
| Function | Equivalent MCP Tool |
| :--- | :--- |
| `snapshot()` | `factory_snapshot` (1-tick executive briefing: AI + jobs + bottlenecks + economy + research + nearest ores/water) |
| `diagnose_product(item)` | `diagnose_product` (end-to-end 1-tick supply-chain root-cause tracer) |
| `trace_item_flow(item)` / `trace_item_flow(item, #{target_pos})` | `trace_item_flow` (1-tick physical item-flow graph, hijack/diversion detector, inventory hotspots & exact breakpoint tracer) |
| `plan_belt_route(opts)` / `plan_pipe_route(opts)` | A* belt/pipe route compilers with auto underground jumps & straight pipe compression |
| `plan_pole_route(opts)` / `plan_mining_outpost(opts)` | Electric-pole coverage/grid-bridge & mining/fluid-well outpost compilers (`exclude_mixed_ore_tiles`, incremental packing + `patch_coverage_pct`, `crude-oil` pumpjack manifolds) |
| `find_build_site(opts)` | `find_build_site` (`mode`: `"area"` / `"offshore_pump"` / `"mining_drill"` / `"check"`) |
| `verify_entities(expected)` / `verify_entities_opts(expected, opts)` | `verify_entities` (chunk-grouped bulk verification of up to 2,000 placements) |
| `craft_plan(item)` / `craft_plan(item, count)` | `craft_plan` (recursive BOM + real backpack deficit + tech chain) |
| `status()` | `factorio_status` |
| `players()` | `list_players` (returns array `[...]`) |
| `surfaces()` | `list_surfaces` |
| `health()` / `health_area(x, y, r)` | `factory_health_check` |
| `render_map(x, y, r)` | `render_map` |
| `find_entities(opts)` | `find_entities` |
| `find_resources()` / `find_resources(opts)` | `find_resources` |
| `inspect(unit_number)` | `inspect_entity` |
| `production()` / `production(opts)` | `production_stats` |
| `power()` | `power_networks` |
| `logistics()` | `logistic_networks` |
| `recipe(name)` / `recipes(name_list)` | `recipe_info` (30s cached, batch up to 32) |

### AI Engineer Companion (Pure Spectator Mode)
| Function | Equivalent MCP Tool |
| :--- | :--- |
| `ai_spawn()` / `ai_spawn(opts)` | `ai_spawn` (`#{ name, handover_from_player, dismiss }`) |
| `ai_status()` | `ai_status` (includes live `hud` state) |
| `ai_hud(text)` / `ai_hud(state, text)` | `ai_hud` (update AI Engineer overhead icon + short next-step caption) |
| `ai_walk_to(x, y)` / `ai_walk_async(x, y)` | `ai_walk_to` (native C++ pathfinder + 60Hz pilot; `_async` returns immediately for multitasking!) |
| `ai_mine(x, y, count)` / `ai_mine_async(x, y, count)` | `ai_mine` (auto-walks + real `mining_state`; `_async` runs walk+mine in `on_tick`) |
| `ai_craft(recipe, count)` / `ai_craft_async(recipe, count)` | `ai_craft` (real hand-crafting queue; `_async` crafts while walking!) |
| `ai_wait(timeout_secs)` / `ai_wait_for(until, timeout_secs)` | `ai_wait` (wait for background `["walk", "mine", "craft"]` jobs to finish) |
| `ai_verify(items, timeout_secs)` / `ai_verify_entities(unit_numbers, timeout_secs)` | `ai_wait` fail-fast production / machine-status verifier |
| `ai_wait_events(events, timeout_secs)` | `ai_wait(until_events=...)` instant alert wakeup (`any_p0`, `turret_empty`, `entity_damaged`, `power_brownout`, `boiler_no_fuel`, `no_power`, `research_done`) |
| `ai_cancel()` | `ai_cancel` (cancel active background walk/mine/craft cleanly) |
| `ai_place(name, x, y)` / `ai_place_opts(name, x, y, opts)` | `ai_place` (single from AI backpack, auto-walks) |
| `ai_place_batch(entities)` | `ai_place` (up to 64 buildings from AI backpack) |
| `ai_rotate(unit_number)` / `ai_rotate(unit_number, opts)` / `ai_rotate_at(x, y, opts)` | `ai_rotate` (fair-play `R`/`Shift+R` rotation & underground flip) |
| `ai_configure(unit_number, opts)` / `ai_configure_at(x, y, opts)` | `ai_configure` (chest `bar`, `recipe`, inserter `filters`, splitter priority/filter, `circuit_condition`/`read_contents`) |
| `ai_wire(from_unit, to_unit, wire)` / `ai_wire_opts(opts)` | `ai_wire` (fair-play `Alt+R`/`Alt+G`/copper wire connect & disconnect) |
| `ai_repair(unit_number)` / `ai_repair_area(radius)` | `ai_repair` (fair-play repair consuming real `repair-pack` durability) |
| `ai_transfer(unit_number, opts)` | `ai_transfer` (`#{ put: #{ coal: 5 }, take_all: true }`, never steals fuel!) |
| `ai_sweep(radius, opts)` | `ai_transfer` area sweep (`#{ take_all: true, items: [...], refuel: #{ item: "coal", min_fuel: 5, put_each: 10 } }`) |
| `ai_fetch_items(items_map)` / `ai_fetch_blueprint(bp_str)` | `ai_fetch_items` (fair-play TSP mall chest procurement) |
| `ai_maintenance_sweep(radius)` | `ai_maintenance_sweep` (single-call P0/P1 boiler/turret/repair/unjam/belt-flush sweep) |
| `ai_order_deconstruct(opts)` / `ai_order_upgrade(opts)` | Fair-play `Alt+D` / `Alt+U` construction-robot planner orders |
| `ai_build_blueprint(opts)` | Hybrid whole-blueprint builder (ghosts under bots, or idempotent TSP hand-build with `upgrade_map`) |
| `ai_pickup(x, y)` | `ai_pickup` (fair-play `F` key pickup from belts / ground) |
| `ai_research(tech)` | `ai_research` (start legal researchable technology) |
| `ai_place_ghosts(bp_str, x, y)` | `ai_place_ghosts` (ghosts only, zero instant build) |

### Human Player Backpack Assist & Blueprints / Helmod
| Function | Equivalent MCP Tool |
| :--- | :--- |
| `place(name, x, y)` / `place_opts(name, x, y, opts)` / `place_batch(entities)` | `place_from_inventory` (human player's backpack) |
| `blueprint_create(entities, label)` | `blueprint_create` (returns `0...` exchange string) |
| `blueprint_bom(bp_string)` | `blueprint_bom_compare` |
| `helmod_list()` / `helmod_get(model_id)` | `helmod_list_models` / `helmod_get_model` |
| `tool(name)` / `tool(name, args_map)` | Invoke any registered fair-play MCP tool |
| `say(text)` | Push live narration to Rune GUI Livestream Stage **and** AI Engineer overhead HUD |
| `blueprint_create(entities, label)` | Build & return a standard `0...` blueprint string offline |
| `blueprint_bom(bp_str)` | Compare blueprint BOM vs live logistic storage |
| `blueprint_catalog()` / `blueprint_catalog(category)` | List 21 built-in engine-verified black-box blueprints with footprints, ports & BOMs |
| `blueprint_instantiate(id, x, y)` / `blueprint_instantiate_opts(id, #{x, y, direction, upgrade_map})` | Instantiate built-in black-box blueprint with world-space `inputs[]`/`outputs[]` & `entities` |
| `audit_belt_network()` / `audit_belt_network(#{area, radius})` | 1-tick graph-level belt audit (head-on, unpaired undergrounds, lane contamination, gaps, dead-ends) |
| `audit_pipe_network()` / `audit_pipe_network(#{position, radius, include_ascii})` | 1-tick fluid-segment pipe topology, safe straight-run `pipe-to-ground` compression plan & misoriented/unpaired underground diagnostics |
| `audit_pollution()` / `audit_pollution(#{area, radius, threat_margin_chunks})` | Fair-play charted pollution/spore cloud, emission vs absorption stats, enemy evolution breakdown & threatened spawner ranking |
| `diagnose_stalled_machines()` / `diagnose_stalled_machines(#{area, position, radius, limit})` | 1-call stalled/starved producer & mall health check with exact per-ingredient `feed_status`, `nearest_source` & `upstream_cause` |
| `inspect_rail_network()` / `inspect_rail_network(#{position, radius})` | 1-tick rail-network & signal color/flashing/disconnected-stop/no-path deadlock inspector |
| `trace_item_flow(item)` / `trace_item_flow(item, #{target_pos})` | 1-tick end-to-end physical item logistics graph & exact breakpoint tracer |
| `ai_flush_belt(#{x, y, remove_items, keep_items, lane})` | Fair-play in-place selective flush along a connected belt segment into backpack |
| `ai_equip(#{auto_equip, armor, weapon, ammo, grid_add, grid_remove})` | Fair-play armor/weapon/ammo/equipment-grid manager using backpack items |
| `ai_use_item(item)` / `ai_use_item(item, x, y)` / `ai_use_item(opts)` | Fair-play consumable (`raw-fish`) or thrown combat capsule (`grenade`, `defender-capsule`, etc.) |
| `ai_shoot()` / `ai_shoot(#{target_unit_number, duration_secs, retreat_hp})` | Fair-play native `shooting_state` weapon engagement with low-HP retreat guard |
| `scan_area_obstacles(#{area, padding, include})` | Read-only widened single-pass obstacle scan returning TSP-ordered charted trees/rocks, `cliff_count`, water tiles & construction robot coverage |
| `ai_clear_area(#{area, padding, include, use_robots})` | Fair-play single-pass obstacle clearing (native `Alt+D` robot deconstruction in coverage + continuous TSP walk+mine outside) |
| `prepare_mp_rejoin()` | Cleanly detach runtime `/sc` event hooks (`on_tick`, `on_script_path_request_finished`) on headless MP servers so spectator/rendering clients can rejoin without `script-event-mismatch` |
| `log(val)` / `sleep_ms(ms)` | Append debug log / bounded pacing pause (max 2000ms) |
