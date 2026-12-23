# `code_mode` Sandboxed Rhai SDK Quick Reference

`code_mode` executes a pure-Rust sandboxed Rhai script inside `factorio-mcp` (max 32 SDK calls, 50,000 ops, 60s timeout; no raw Lua, filesystem, or OS access). All calls inherit fair-play rules, fog-of-war, inventory checks, and `--read-only` / `--offline`.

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
| `find_build_site(opts)` | `find_build_site` (`mode`: `"area"` / `"offshore_pump"` / `"mining_drill"` / `"check"`) |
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
| `ai_cancel()` | `ai_cancel` (cancel active background walk/mine/craft cleanly) |
| `ai_place(name, x, y)` / `ai_place_opts(name, x, y, opts)` | `ai_place` (single from AI backpack, auto-walks) |
| `ai_place_batch(entities)` | `ai_place` (up to 64 buildings from AI backpack) |
| `ai_transfer(unit_number, opts)` | `ai_transfer` (`#{ put: #{ coal: 5 }, take_all: true }`, never steals fuel!) |
| `ai_sweep(radius, opts)` | `ai_transfer` area sweep (`#{ take_all: true, items: [...], refuel: #{ item: "coal", min_fuel: 5, put_each: 10 } }`) |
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
| `log(val)` / `sleep_ms(ms)` | Append debug log / bounded pacing pause (max 2000ms) |
