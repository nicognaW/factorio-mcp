<div align="center">

# factorio-mcp

**Fair-play, zero-cheat MCP server & GPU-accelerated Rune desktop studio for Factorio 2.x**

[![Release](https://img.shields.io/github/v/release/nicognaW/factorio-mcp?style=flat-square&color=e58e26)](https://github.com/nicognaW/factorio-mcp/releases)
[![Factorio](https://img.shields.io/badge/Factorio-2.x%20%2F%20Space%20Age-2b6cb0?style=flat-square)](https://factorio.com/)
[![Built with](https://img.shields.io/badge/Built%20with-Rust%20%2B%20Rune-b7410e?style=flat-square)](https://github.com/anomalyco/rune)
[![Zero Cheat](https://img.shields.io/badge/Mode-Strict%20Zero--Cheat-27ae60?style=flat-square)](#fair-play--zero-cheat-design)
[![License: MIT](https://img.shields.io/badge/License-MIT-555555?style=flat-square)](LICENSE)

**English** · [简体中文](README.zh-CN.md)

[Features](#highlights) · [Screenshots](#desktop-gui--livestream-stage) · [Quick Start](#quick-start) · [Tools (104)](#tool-reference-104-tools) · [Architecture](#architecture) · [Development](#development)

<br />

<img src="docs/screenshots/stream-stage.png" alt="Factorio MCP Livestream Stage with 2D Blueprint CAD Canvas" width="920" />

</div>

---

## Highlights

- **Strict Zero-Cheat Fair Play** — Enforces fog-of-war on every map query, restricts visibility to your own force, and permanently excludes all world-editing, instant-building, item-spawning, and arbitrary Lua execution tools.
- **Blueprints as Exchange Strings** — AI designs, rotates, mirrors, validates prototypes in memory, compares Bills of Materials against live logistic stock, and outputs standard `0...` blueprint strings for **you** to copy and paste (`Ctrl+V`) in-game.
- **Zero Helper Mods Required** — Connects over Factorio's built-in RCON using stateless read-only `/sc` queries (plus Helmod calculator integration). Drop nothing into your `mods/` folder.
- **Autonomous AI Engineer Companion & Multitasking (`ai_spawn` → `ai_walk_to` / `ai_mine` / `ai_craft` / `ai_wait` / `ai_cancel` / `ai_place` / `ai_transfer` / `ai_research` / `ai_place_ghosts` / `ai_hud`)** — Spawn a real independent `character` entity in the same world (cyan suit + live micro-HUD + persistent A* pathfinding route, zero mods!) so **you can purely spectate** while the AI walks and hand-crafts in the background (`wait=false`) and plans simultaneously via `factory_snapshot`, `find_build_site`, and `craft_plan` — with a 45×–107× multiplayer-desync-safe Lua cache (`~16 ms`/call) and concurrent MCP `stdio`/batch dispatch.
- **Fair-Play Backpack Placement (`place_from_inventory`)** — Take 1–64 buildings directly from your own inventory and place them one by one in a single call, strictly deducting real items, respecting real `build_distance` reach, manual collisions, and unlocked recipes (with `-1` flying text, build sound & highlight rings).
- **Sandboxed Code Mode (`code_mode`)** — Built-in pure-Rust Rhai SDK script engine so AI can scout, compute layouts with loops/math, narrate live (`say(...)`), generate blueprints, and call `place_batch(...)` in **one LLM turn** with zero raw Lua or cheat escapes.
- **Native Rust + Rune Desktop Studio** — Ships with a 5-step beginner onboarding wizard, automatic `config.ini` patching, one-click Claude Desktop / Cursor configuration, an interactive 49-tool debugger, and an embedded Streamable HTTP MCP server.
- **Single-Source Rune GPU Broadcast Overlay & Native OBS Browser Source (`--obs-port` / `--transparent`)** — One shared Rust Rune UI + `rune-fx` WGSL GPU shader engine compiled both natively (`factorio-mcp-gui`) and to WebAssembly (WebGPU + WebGL2 fallback) for OBS Browser Source: Radar Pulse beacon, Electric Power Core arc, Tri-Color Mission Aura, Holographic Shimmer, 5-Lane AI Execution Swimlane (`FX_SWIM_GLOW`), 5-Axis Tactical Radar, Dual-Series Power/Active trend curves, Live Production bars, and Latency ECG waveform. **Recommended for livestreaming or playing-while-watching**: use the default **Livestream Overlay Mode** (`http://127.0.0.1:<port>/obs` or `factorio-mcp-gui --transparent --always-on-top`), which renders true `alpha=0` floating glass telemetry wings with >80% unobstructed center gameplay (`?layout=dock` for a single slim bottom bar, `?bg=solid&layout=stage` for a full-screen studio deck).
- **Deep Helmod Integration** — Read, plan, balance, and optimize Helmod production sheets directly from your AI assistant (or disable Helmod writes completely with `--read-only`).

---

## Fair-Play & Zero-Cheat Design

`factorio-mcp` is built so an AI copilot plays by the same rules as a human player looking over your shoulder.

| Permitted (Fair Play) | Permanently Removed (Blocked) |
| :--- | :--- |
| Read charted chunks (`is_chunk_charted`) & radar-visible enemies (`is_chunk_visible`) | Fog-of-war peeking, unscouted ore scanning, enemy force inspection |
| Hand-place buildings via `place_from_inventory` (real inventory deduction + real `build_distance` reach + unlocked recipes only) | Free item spawning, teleport/remote building, ghost revival, deconstruction or upgrades |
| Orchestrate multi-step scouting/math/placement in one turn via sandboxed `code_mode` SDK | Arbitrary `run_lua`, `call_remote_interface`, and `level` scenario state reads |
| Pure-cosmetic `LuaRendering` scan overlays for livestream visual feedback | Any gameplay-affecting world mutation |

> [!NOTE]
> Factorio disables Steam achievements on any save that executes an RCON `/sc` command, even in `--read-only` mode. If you want **100% achievement-safe** offline blueprint design, CAD visualization, and local `zh-CN`/`en` locale lookup with **guaranteed 0 RCON / 0 `/sc`**, launch with `--offline` (or `FACTORIO_MCP_OFFLINE=1`).

---

## Desktop GUI & Livestream Stage

`factorio-mcp-gui` is rendered natively on the GPU with [Rune](https://github.com/anomalyco/rune) — zero Electron overhead, zero external DLLs on Windows 10/11 — and the exact same Rune command deck compiles to WebAssembly (WebGPU with WebGL2 fallback) to power the built-in `--obs-port` OBS Browser Source.

> [!TIP]
> **Livestreaming or playing while watching AI?** Use **Livestream Overlay Mode** (enabled by default at `http://127.0.0.1:<port>/obs?layout=overlay`, or natively via `factorio-mcp-gui --transparent --always-on-top` / `--transparent --layout dock --size 1260x396` for native Vulkan/OpenGL `rune-fx` WGSL shaders via OBS PipeWire/Window Capture). It keeps **>80% of the center Factorio gameplay unobstructed (`alpha=0`)** while framing the open margins with GPU WGSL shaders (Mission Aura, Electric Power Core, 5-Axis Tactical Radar, Dual Trend Curves, Production Bars, Latency ECG, and the 5-Lane AI Execution Swimlane). On Linux/NixOS OBS CEF where WebGPU/WebGL2 is unavailable, `/obs` probes adapters and falls back automatically to the built-in **Zero-GPU Canvas 2D Procedural Shader Engine** (also directly selectable via `/obs/widget?mode=ticker&shader=2d`). Switch to `?layout=dock` for a single slim bottom dock or `?bg=solid&layout=stage` for a full-screen second-monitor / intermission studio deck.

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/stream-obs-map.png" alt="OBS Compact Mode with 2D Tactical Minimap" />
      <br />
      <sub><b>OBS Compact Mode · 2D Tactical Radar Minimap</b><br />Authentic Factorio ore, water, belt, building & fog-of-war colors</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/blueprint-cad.png" alt="Offline 2D Blueprint CAD Workbench" />
      <br />
      <sub><b>Offline 2D Blueprint CAD Workbench</b><br />Color-coded entity footprints, directional arrows, BOM swatches & transforms</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/debugger.png" alt="47-Tool Interactive Debugger" />
      <br />
      <sub><b>47-Tool Zero-Cheat Debugger</b><br />Categorized search, preset payloads, latency timing & formatted output</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/onboarding-verify.png" alt="5-Step Onboarding Connection Check" />
      <br />
      <sub><b>5-Step Beginner Onboarding</b><br />Auto-detects <code>config.ini</code>, verifies RCON + Helmod & installs AI configs</sub>
    </td>
  </tr>
</table>

---

## Quick Start

### 1. Download or Build

**Windows 10 / 11 Portable (Recommended)**

Download the latest Windows portable package from [GitHub Releases](https://github.com/nicognaW/factorio-mcp/releases) (or build from source with `cargo build --release`), extract anywhere, and double-click `factorio-mcp-gui.exe`. No Python, Node.js, or runtime DLLs required.

**Build from Source (macOS / Linux / Windows)**

```bash
cargo build --release --workspace

# Launch the Rune desktop GUI (recommended for first-time setup)
./target/release/factorio-mcp-gui

# Or verify RCON connectivity from the CLI
./target/release/factorio-mcp --host 127.0.0.1 --port 27015 --password secret --test-rcon
```

### 2. Enable RCON in Factorio

<details open>
<summary><b>Option A — Local Game Client (Private Multiplayer)</b></summary>

Plain single-player games do not open an RCON socket. Use the GUI's **one-click `config.ini` writer** (with automatic backup), or edit Factorio's `config.ini` under `[other]`:

```ini
[other]
local-rcon-socket=127.0.0.1:27015
local-rcon-password=your-local-password
```

Restart Factorio and load your save via **Multiplayer → Host saved game** (you can leave it private/unlisted).

</details>

<details>
<summary><b>Option B — Dedicated / Headless Server</b></summary>

Make sure `server-settings.json` sets `"allow_commands": "true"` (a **quoted string**, not JSON boolean `true` — Factorio 2.1 aborts on boolean `true`), then start the server:

```bash
factorio --start-server my-save.zip --rcon-port 27015 --rcon-password 'your-local-password'
```

</details>

### 3. Connect Your AI Client

The Rune GUI can automatically merge and install configurations for **Claude Desktop** and **Cursor** with one click (backing up your existing file first). For manual setup:

**Claude Code (CLI)**

```bash
claude mcp add factorio \
  -e FACTORIO_RCON_HOST=127.0.0.1 \
  -e FACTORIO_RCON_PORT=27015 \
  -e FACTORIO_RCON_PASSWORD=your-local-password \
  -- /path/to/factorio-mcp
```

**Claude Desktop / Cursor (`mcp.json`)**

```json
{
  "mcpServers": {
    "factorio": {
      "command": "/path/to/factorio-mcp",
      "args": [],
      "env": {
        "FACTORIO_RCON_HOST": "127.0.0.1",
        "FACTORIO_RCON_PORT": "27015",
        "FACTORIO_RCON_PASSWORD": "your-local-password"
      }
    }
  }
}
```

<details>
<summary><b>Environment Variables & CLI Flags</b></summary>

| Variable / Flag | Default | Description |
| :--- | :--- | :--- |
| `FACTORIO_RCON_HOST` / `--host` | `127.0.0.1` | RCON host address |
| `FACTORIO_RCON_PORT` / `--port` | `27015` | RCON TCP port |
| `FACTORIO_RCON_PASSWORD` / `--password` | — | RCON password (omit to run offline blueprint & library tools only) |
| `FACTORIO_MCP_READ_ONLY=1` / `--read-only` | `off` | Disables write tools (`place_from_inventory` & Helmod edits; 42 tools; still uses `/sc` for live reads) |
| `FACTORIO_MCP_OFFLINE=1` / `--offline` | `off` | **Achievement-safe offline mode**: guarantees 0 RCON / 0 `/sc` (11 pure-offline blueprint, library, locale & `code_mode` tools) |
| `FACTORIO_DATA_DIR` / `--factorio-data` | auto-detect | Local Factorio `data/` directory for zero-RCON `lookup_locale` (`.cfg`) translations |
| `FACTORIO_MCP_LIBRARY` / `--library` | `~/.factorio-mcp/blueprints` | Local file-based blueprint library directory |
| `FACTORIO_RCON_TIMEOUT` / `--timeout` | `30` | Per-command timeout in seconds |
| `FACTORIO_SCRIPT_OUTPUT` | OS default | Factorio `script-output` directory (for `take_screenshot`) |
| `--transport` | `stdio` | `stdio` or `streamable-http` (`--http-host`, `--http-port`) |

</details>

---

## Example Prompts

- *"Run a factory health check, tell me which assemblers are stalled and why, and check if we have any power brownouts."*
- *"Scout the explored area around `(0, 0)` and suggest where a 12-furnace steel smelting column fits."*
- *"Capture my green circuit build into a blueprint, rotate it 90°, compare its BOM against my logistic network stock, and give me the blueprint string to paste."*
- *"In Helmod, plan 2 blue circuits/sec using Assembling Machine 3 with 4 Productivity Module 3s, treat plates as inputs, and summarize machine counts and total power."*
- *"List my in-game blueprint library and export the 'Rail World' book to my local library."*

Built-in MCP workflow prompts: `autonomous_playthrough(goal, constraints)`, `factory_overview`, `helmod_plan(product, rate, inputs)`, and `blueprint_design(description, near_x, near_y)`.

---

## Agent Skill & Playbook

To teach AI agents (Claude Code, Cursor, Codex, OpenCode, Pi, etc.) the exact fair-play workflow — using `ai_*` + `code_mode`, avoiding pixel-scraping/OS keyboard hacks, and getting Factorio 2.x inserter orientation right on the first try — this repository ships a ready-to-install Agent Skill:

- **Skill path**: [`skills/factorio-autonomous-engineer/SKILL.md`](skills/factorio-autonomous-engineer/SKILL.md) (plus [`code-mode-sdk.md`](skills/factorio-autonomous-engineer/references/code-mode-sdk.md))
- **Built-in MCP Resources (zero install)**: `factorio://guide/autonomous-engineer` and `factorio://guide/code-mode-sdk`
- **Built-in MCP Prompt**: `autonomous_playthrough`

```bash
# Install the Skill into Claude Code / Codex / OpenCode
cp -r skills/factorio-autonomous-engineer ~/.claude/skills/
# Or copy into your workspace's .agents/skills/ or .cursor/skills/
```

---

## Tool Reference (104 Tools)

Tools marked `✏️` perform fair-play writes (AI Engineer actions, player backpack placement, or Helmod sheets) and are omitted in `--read-only` (65 tools). Use `--offline` for 13 guaranteed zero-RCON achievement-safe tools (blueprints, built-in black-box catalog, local library, `lookup_locale`, offline `code_mode`).

<details open>
<summary><b>AI Engineer Companion — Autonomous Spectator Mode (41 tools)</b></summary>

| Tool | Description |
| :--- | :--- |
| `✏️ ai_spawn` | Spawn (or dismiss) an independent real `character` entity in the same world (zero mods, empty backpack by default or fair item handover from player) |
| `ai_status` | Read AI Engineer position, health, walking/mining/crafting state, live HUD, reach & real backpack inventory |
| `ai_hud` | Update the AI Engineer's compact overhead status icon (thinking/script/working/idle) and short next-step caption |
| `ai_camera` | Toggle smooth Remote View overnight broadcast camera tracking of the AI Engineer (also `/follow-ai` in-game chat command) |
| `ai_wait` / `ai_cancel` | Wait for background `walk`/`mine`/`craft` jobs, fail-fast verify production (`watch_items`/`watch_entities`), subscribe to instant factory alerts (`until_events`), or cancel jobs |
| `ai_pickup` | Fair-play `F`-key pickup from belts & ground into the AI Engineer's real backpack |
| `factory_snapshot` | 1-tick executive decision briefing (AI + jobs + stalled machines with fuel/output + economy + research triggers + nearest ores/water) |
| `find_build_site` | Fair-play geometric build solver (`area` / `offshore_pump` / `mining_drill` with `drop_position` / `check` dry-run) |
| `craft_plan` | Recursive crafting BOM + real backpack deficit + topological prerequisite tech chain |
| `✏️ ai_walk_to` | Physically walk to `(x, y)` using real `walking_state` with 4-layer anti-belt-sweep protection (`avoid_belts=true`: native `transport_belt` avoidance, 60Hz belt-drift counter-steering, step-off-belt on arrival & idle escape), `est_walk_secs`, and rolling 5m `commute` telemetry |
| `✏️ ai_mine` | Walk into reach and hand-mine ore, trees, rocks, or own buildings using real `mining_state` |
| `✏️ ai_craft` | Hand-craft unlocked recipes in the AI Engineer's real crafting queue using its own backpack ingredients |
| `✏️ ai_place` | Auto-walk into `build_distance` (with belt-free auto-sidestep if self-blocked) and place 1–64 buildings from the AI Engineer's real backpack, supporting underground-belt/loader `type` (`input`/`output`), ghost inheritance, auto `replace_belt` for splitters/undergrounds & fair `replace_existing` |
| `✏️ ai_rotate` | Fair-play `R` / `Shift+R` rotation of own-force buildings within `reach_distance` (CW/CCW, target `direction`, underground-belt `input`/`output` flip, plus live `carried_by_lane` inspection & optional `guard_loaded_lanes` protection) |
| `✏️ ai_configure` | Fair-play in-place GUI configuration of own-force buildings & rolling stock within `reach_distance` (chest/wagon `bar`, unlocked `recipe` with `recipe_ingredients`/`missing_ingredients` readback, inserter filters, splitter priority/filter, circuit conditions, `roboport` `read_robot_stats`/`read_logistics`/output signals, Factorio 2.0 `train-stop` name/limit/priority/circuits, locomotive `schedule`/`train_group`/`interrupts`/`manual_mode`/`couple`, and `cargo-wagon` `slot_filters`) |
| `✏️ ai_wire` | Fair-play `Alt+R` / `Alt+G` / copper wire connect & disconnect between own-force entities within `reach_distance` (essential for advanced oil cracking & mall caps) |
| `✏️ ai_repair` | Fair-play repair of damaged own-force entities within `reach_distance` consuming real `repair-pack` durability from the AI backpack (single target, batch, or nearest-neighbor area sweep) |
| `✏️ ai_transfer` | Load fuel/ingredients into friendly machines or collect outputs/chest items within real `reach_distance` |
| `✏️ ai_research` | Start, queue, insert right after active research (`op="insert_next"`), or clear technology research — supports `auto_prereqs=true` topological prerequisite chaining & batch `technologies` (strictly fair play; real labs & science packs still do all research) |
| `✏️ ai_place_ghosts` | Stamp a blueprint as entity GHOSTS ONLY on charted terrain (zero instant build; bots or `ai_place` must supply real items) |
| `✏️ ai_order_deconstruct` | Fair-play `Alt+D` deconstruction planner marking own-force buildings or charted trees/rocks/cliffs for real construction robots (supports `only_depleted_drills` + `include_dead_tails`, `only_redundant_interior`, `only_dangling_inserters`, `cancel`) |
| `✏️ ai_order_upgrade` | Fair-play `Alt+U` upgrade planner marking own-force buildings for real construction robot upgrades (`from`/`to` or multi-rule `mapping`/`upgrade_map`) |
| `✏️ ai_build_blueprint` | Hybrid whole-blueprint builder: stamps ghosts when covered by construction robots (supports `fire_and_forget=true` returning `order_id`), or executes idempotent TSP hand-building with optional `upgrade_map` and obstacle clearing |
| `check_bot_coverage` | Read-only zero-RCON cached roboport coverage index (`60s` TTL, invalidated on roboport/bot edits) answering `area` / `position` construction & logistic coverage checks in `<1ms` |
| `get_ghost_progress` | Read-only decoupled ghost verifier (`order_id` or `area`) reporting `remaining_ghosts`, `built_pct`, `missing_materials_in_network`, obstacles, and stall alerts |
| `✏️ ai_fetch_items` | Fair-play mall auto-procurement: scans charted chests (automatically protecting dedicated production/defense feeder chests via `skip_feeder_chests=true` + optional `exclude_unit_numbers`/`exclude_positions`) for an item list or blueprint BOM and walks a shortest TSP route to pull real items into the AI backpack |
| `✏️ ai_personal_logistics` | Fair-play Factorio 2.1 character personal logistic requests & auto-trash (`get`/`set`/`remove`/`clear`/`trash_items`, gated on `logistic-robotics` researched; real logistic robots fly deliveries and auto-trash pickups) |
| `✏️ ai_maintenance_sweep` | Single-call fair-play P0/P1 patrol: refuels starving boilers, restocks empty ammo turrets, repairs damaged buildings, unjams inserters, and flushes contaminated belts |
| `✏️ ai_flush_belt` | Fair-play connected belt-segment cleaner: traverses up to 200 connected belt tiles and picks up only unwanted items (`remove_items` or outside `keep_items`, per lane) into the AI backpack without dismantling any belt |
| `✏️ ai_equip` | Fair-play character equipment manager: equips/unequips armor, weapons, ammo (`auto_equip=true`), selects weapon slots, and inserts/removes armor equipment-grid modules strictly from the AI backpack |
| `✏️ ai_use_item` | Fair-play consumable & capsule use: eats `raw-fish` or throws `grenade`/`poison-capsule`/`slowdown-capsule`/`defender-capsule`/`cliff-explosives` from the AI backpack obeying real range, cooldown, and fog-of-war |
| `✏️ ai_shoot` | Fair-play native combat: fires the AI Engineer's equipped weapon via `character.shooting_state` at visible enemies in range with auto-reload and `retreat_hp` safety stop |
| `scan_area_obstacles` | Read-only widened single-pass obstacle survey (`padding=6` default) returning TSP-ordered charted trees & rocks, `cliff_count` / `cliff_explosives_needed`, water tiles, and construction robot coverage |
| `✏️ ai_clear_area` | Fair-play single-pass area obstacle clearing: issues native `Alt+D` robot deconstruction inside construction coverage and runs one uninterrupted TSP walk+mine sweep outside (with backpack-full & enemy safety guards) |
| `plan_belt_route` | Read-only A* belt route compiler on charted tiles with automatic `underground-belt` obstacle jumps & optional `walkway_gap_every` pedestrian tunnels, returning ready-to-build `entities` & `bom` |
| `plan_pipe_route` | Read-only A* pipe route compiler on charted tiles with automatic `pipe-to-ground` compression & obstacle jumps, returning ready-to-build `entities` & `bom` |
| `plan_pole_route` | Read-only electric-pole coverage & main-grid bridge planner for explicit targets or auto-discovered unpowered machines |
| `plan_mining_outpost` | Read-only mining & fluid-well outpost compiler: double-row drill arrays with `exclude_mixed_ore_tiles`, incremental packing + `patch_coverage_pct`, plus `pumpjack` + pipe-manifold layouts for `crude-oil` & Space Age fluid vents |
| `diagnose_product` | Read-only end-to-end recursive supply-chain bottleneck tracer with exact per-ingredient `feed_status` (`no_feed_connected` + `nearest_source`, `inserter_misoriented_or_unpowered`, `same_lane_contamination`, `empty_supply_lane`) in 1 tick |
| `diagnose_stalled_machines` | Read-only 1-call stalled/starved producer & mall health check listing `[machine, recipe, position, missing_ingredients, feed_status, nearest_source, upstream_cause]` sorted by severity |

</details>

<details open>
<summary><b>Fair-Play Backpack Placement & Code Mode (2 tools)</b></summary>

| Tool | Description |
| :--- | :--- |
| `✏️ place_from_inventory` | Place 1–64 buildings one-by-one from the player's real inventory/cursor within real `build_distance`, enforcing manual collisions & unlocked recipes |
| `code_mode` | Sandboxed pure-Rust Rhai SDK script engine: chain scouting, loops, math, live `say()` narration, blueprints & `place_batch()` in a single turn |

</details>

<details open>
<summary><b>Map & Factory Intelligence (26 tools)</b></summary>

| Tool | Description |
| :--- | :--- |
| `factorio_status` | Version, tick, active mods, players, surfaces, forces, research & remote interfaces |
| `factory_health_check` | One-shot bottleneck scan: stalled machines by reason, brownouts, unpaired underground belts, active ore-patch reserve TTL alerts, ghost backlog, damaged entities & stuck trains |
| `audit_belt_network` | 1-tick graph-level belt topology & lane-homogeneity audit (head-on collisions, unpaired undergrounds, single-lane contamination, gaps, dead-ends), plus lightweight `only_mixed_lanes=true` fast path returning exact `(x, y, lane, items, flush_pos)` |
| `scan_belt_lines` | 1-tick whole-line connected belt graph scanner (seed `position`, `area`, or surface): traces connected belts/undergrounds/splitters end-to-end with `upstream_producers`, `downstream_consumers`, per-lane `observed_items`, and anomaly flags (`stray_or_orphan_item`, `miswired_consumer`, `dead_feeder_line`) |
| `audit_pipe_network` | 1-tick fluid-segment pipe topology, safe straight-run `pipe-to-ground` compression planner (`compressible_runs` + walkable tiles freed without severing branches), compact ASCII overlay & unpaired/misoriented-hood/overextended diagnostics |
| `audit_pollution` | Fair-play chunk-level pollution/spore cloud bounds, emission vs absorption statistics, enemy evolution factor breakdown & ranked charted spawner raid threats |
| `inspect_rail_network` | 1-tick rail-network & signal inspector complementing `trains`: Factorio 2.1 track counts, live signal colors (`green`/`red`/`yellow`/`blue`/`flashing`/`disconnected`), disconnected stops, and `no_path`/`wait_signal` deadlock diagnosis |
| `trace_item_flow` | 1-tick physical logistics graph tracer for one item: producers -> output inserters -> multi-hop belts/splitters/undergrounds & hijacking inserters -> inventory hotspots & exact `target_pos` breakpoints |
| `render_map` | Explored-area tile map & legend with optional spatial `overlay` (`power`, `logistic`, `construction`, `pollution`) — rendered as a 2D Tactical Radar Minimap in the Rune GUI |
| `list_surfaces` | Planets and space platforms: daytime, seed, size, pollution & chunk/entity counts |
| `list_players` | Player position, surface, controller, selection, cursor & inventory |
| `find_entities` | Filtered entity search inside charted chunks (single area, batched `areas`, name/type, optional compact `fields` projection) |
| `verify_entities` | High-speed chunk-grouped bulk verification of up to 2,000 expected placements (existence, direction, recipe, underground belt type) in one call — eliminates scan storms |
| `count_entities` | Entity and ghost counts by name and type across charted chunks |
| `inspect_entity` | Deep entity view: status, recipe, progress, inventories, fluids, power, fuel, modules, wires & train schedule |
| `find_resources` | Clustered ore patches inside charted chunks (total amount, center & bounding box) |
| `production_stats` | Per-minute item and fluid production/consumption rates, totals, kills & pollution |
| `power_networks` | Per-network power generation, demand by entity type, accumulator charge & optional spatial pole layout / disconnected-grid bridges (`include_layout=true`) |
| `research_status` | Active research, queue, available technologies & tech prerequisites |
| `trains` | Train stops (limits, counts) and trains (state, schedule, cargo) |
| `logistic_networks` | Construction/logistic robots, roboports & stored item totals |
| `alerts` | Active game alerts (damage, missing materials, low turret ammo, trains, speakers) |
| `circuit_signals` | Live red and green circuit network signals on an entity or across a charted area |
| `search_prototypes` | Look up internal prototype names and properties across any installed mod set |
| `recipe_info` | Recipe details & item usage — supports batch `recipes: [...]` / `items: [...]` (up to 32) with 30s cache |
| `lookup_locale` | Zero-RCON achievement-safe lookup of `zh-CN` / `en` names directly from local Factorio `data/*/locale/*.cfg` |

</details>

<details>
<summary><b>Blueprints & Local Library (17 tools)</b></summary>

| Tool | Description |
| :--- | :--- |
| `blueprint_catalog` | Browse 22 built-in, engine-verified, port-annotated black-box blueprints (smelting, steam/solar power, 3:2 green/red/blue circuits, anti-deadlock circuit oil cracking, red+green/blue science, 4x4 balancer, 4-lane bus tap, starter mall, zero-chew flamethrower dragon's teeth wall & ready-to-feed rocket silo pad) |
| `blueprint_instantiate` | Instantiate any built-in black-box blueprint at world `(x, y)` and `direction` with optional `upgrade_map`, returning `blueprint_string`, recalculated `bom`, `entities`, and world-space `inputs[]`/`outputs[]` ports |
| `blueprint_create` | Build a blueprint offline from compact tile coordinates with overlap checks & optional in-game validation |
| `blueprint_decode` | Decode a blueprint or book into summary, BOM, recipes, tree or full JSON |
| `blueprint_encode` | Encode blueprint JSON back into a Factorio exchange string (`0...`) |
| `blueprint_transform` | Rotate (90°/180°/270°) or mirror blueprints offline (handles splitters & asymmetric entities) |
| `blueprint_book_create` | Bundle multiple blueprint strings or `lib:` paths into a blueprint book |
| `blueprint_validate` | Validate prototypes and real build cost inside Factorio's memory without placing anything |
| `blueprint_bom_compare` | Compare a blueprint's BOM against live logistic network storage to report exact shortages |
| `blueprint_capture` | Capture an explored area of the live map into a blueprint exchange string |
| `game_blueprint_library` | List records in the game shelf or a player's personal blueprint shelf |
| `game_blueprint_export` | Export an in-game blueprint record as a string (optionally save to local library) |
| `player_blueprint` | Export the blueprint or book currently held by a player |
| `library_list` / `library_get` / `library_save` / `library_delete` | Git-friendly local `.txt` blueprint library (`~/.factorio-mcp/blueprints`) |

</details>

<details>
<summary><b>Helmod Production Planner (10 tools)</b></summary>

| Tool | Description |
| :--- | :--- |
| `helmod_list_models` | List Helmod sheets with owner, time unit, products, inputs, power & building counts |
| `helmod_get_model` | Expand full block & recipe tree with machine counts, modules, beacons & rates |
| `helmod_export_model` | Export a Helmod sheet as a Helmod share string |
| `✏️ helmod_create_model` | Create a new Helmod production model with initial recipes and target rate |
| `✏️ helmod_add_recipe` | Add a crafting, mining, pumping, or energy recipe (or sub-block) |
| `✏️ helmod_set_objective` | Set or clear a block's production target |
| `✏️ helmod_configure_recipe` | Configure machine tier, quality, fuel, modules, beacons, or fixed count (`recipe_id="all"` supported) |
| `✏️ helmod_build_chain` | Auto-expand upstream producer recipes down to raw/excluded resources (planet-aware) |
| `✏️ helmod_modify` | Change time unit, solver mode (including matrix solver), reorder, delete, or recompute |
| `✏️ helmod_import_model` | Import a Helmod share string into a player's Helmod sheets |

> Changes write directly to Helmod's sheet data. If the Helmod window is open in-game, press its refresh button (or reopen it) to see updates.

</details>

<details>
<summary><b>Mods, Map Tags, Spatial Memos, Screenshots &amp; MP Control (8 tools)</b></summary>

| Tool | Description |
| :--- | :--- |
| `list_mods` | List active mods, registered remote interfaces, and optional mod settings |
| `read_mod_storage` | Read an installed mod's `storage` table (scenario `level` internals are blocked) |
| `map_tags` | Read-only listing of chart tags/pins on a surface |
| `memo_query` | Query persistent spatial engineering memos stored in save `storage` (filter by area/tag/query) |
| `✏️ memo_write` | Persist a spatial engineering note (e.g. `tag="intentional_sushi"`, `"do_not_merge"`) that auto-attaches `spatial_memos` whenever `ai_place` or `ai_rotate` touches the zone |
| `✏️ memo_delete` | Delete a persistent spatial memo by `id` |
| `take_screenshot` | Capture a screenshot of an explored area at actual in-game daytime (client only) |
| `✏️ prepare_mp_rejoin` | Cleanly detach dynamic `/sc` event hooks (`on_tick`, `on_script_path_request_finished`) on headless MP servers so rendering/spectator clients can rejoin without `multiplayer.script-event-mismatch` |

</details>

---

## Architecture

```mermaid
flowchart LR
  A["AI Client (Claude / Cursor / Codex)"] -- "MCP (stdio / Streamable HTTP)" --> S["factorio-mcp (Rust)"]
  S -. "live-events.jsonl" .-> G["factorio-mcp-gui (Rune GPU Studio)"]
  G -- "Config / Debugger / 2D CAD / HTTP" --> S
  S -- "RCON /sc (Read-Only + Fog-of-War)" --> F["Factorio 2.x"]
  S -- "RCON /sc __helmod__" --> H["Helmod Calculator"]
  S -- "Files" --> L["Local Blueprint Library"]
```

- **Stateless Lua Execution**: Every live query runs as a single self-contained `/sc` snippet using `local` variables only, returning structured JSON via `rcon.print(helpers.table_to_json(...))`.
- **Large Payload Safe**: Arguments are embedded in Lua long strings; payloads over 4 MB are uploaded in UTF-8-safe chunks.
- **Cross-Process Livestream Sync**: Headless `stdio` calls launched by Claude Desktop or Cursor emit structured events (`BlueprintVisual`, `MapVisual`, `HealthVisual`, `BomVisual`, `HelmodVisual`) to `live-events.jsonl`, driving the Rune GUI's 2D Livestream Stage in real time.

```text
crates/
├── factorio-mcp/       # Rust core library, RCON client, 47 tools, stdio & HTTP MCP server
└── factorio-mcp-gui/   # Rune GPU desktop app (onboarding, 2D CAD/minimap stage, debugger)
lua/                    # Embedded Factorio 2.x Lua snippets (_prelude, _helmod, _bp_records, ...)
packaging/windows/      # Cross-compile script for standalone Windows 10/11 x64 portable zip
tests/                  # Rust unit tests + live Factorio 2.1 + Helmod integration test suite
dev/                    # Docker Compose setup for local headless Factorio + Helmod testing
```

---

## Development

```bash
# Run Rust workspace unit & GUI layout tests
cargo test --workspace

# Cross-compile standalone Windows 10 x64 portable zip (requires x86_64-pc-windows-gnu)
bash packaging/windows/build-win10.sh

# Live integration tests against Factorio 2.1 headless + Helmod in Docker
docker compose -f dev/docker-compose.yml up -d --build
FACTORIO_MCP_BIN="$PWD/target/debug/factorio-mcp" \
FACTORIO_TEST_RCON=127.0.0.1:27115:factorio-mcp-dev \
  uv run pytest tests/test_zero_cheat_rust.py -v
```

---

## License

Released under the [MIT License](LICENSE).
