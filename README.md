# factorio-mcp

An MCP (Model Context Protocol) server for **Factorio 2.x** (tested on 2.1.28, with and without Space Age). An AI assistant can use it to:

- **Read the map**: surfaces, players, entity search and deep inspection, ore patches, an ASCII map renderer, production / power / research / train / logistic statistics, and prototype and recipe lookup.
- **Work with blueprints**: decode, encode and create blueprints offline; capture an area of the live map; build blueprints as ghosts (or instantly); read and export the **in-game blueprint library** (game shelf + a player's personal shelf); read what a player is holding; hand a blueprint to a player; and keep a **local file-based blueprint library**.
- **Access other mods**, mainly **Helmod**: list, read, create and edit Helmod production models (recipes, objectives, machines, modules, beacons, automatic recipe chains, export/import). Any mod works the same way: read its `storage`, call its remote interfaces, or run Lua inside its Lua state.

> **Nothing has to be installed in the game.** The server connects over RCON and runs small, self-contained `/sc` Lua snippets. It reaches other mods with Factorio's `/sc __modname__ <lua>` feature, which runs code inside that mod's Lua state with full access to its data. No helper mod is needed, so your save's mod list stays unchanged.

中文简介：Factorio 2.x 的 **Rust MCP 服务器 + Rune 桌面 GUI**，覆盖三块核心需求与完整图形配置调试：
- 地图数据读取：实体、矿区、ASCII 地图、产量/电力/科研/火车/物流统计。
- 蓝图：游戏内蓝图库读取与导出、从地图截取蓝图、离线创建/编解码/旋转、放置为虚影，外加本地蓝图库。
- 访问其它 mod：主要是 Helmod，可读取、创建、编辑规划模型，也能自动补全配方链。
- **Rune 桌面 GUI (`factorio-mcp-gui`)**：内置 5 步交互式新手引导、Factorio `config.ini` 自动探测与一键写入、50 个 MCP 工具交互式调试器、Lua/Mod REPL、离线蓝图 ASCII 预览以及内置 Streamable HTTP 服务与实时日志。

通过 RCON 连接，游戏里不需要装任何 mod。

## How it works

```mermaid
flowchart LR
  A["AI client (Claude, Cursor, ...)"] -- MCP stdio/http --> S["factorio-mcp (Rust)"]
  G["factorio-mcp-gui (Rune GUI)"] -- "Config / Debugger / REPL / HTTP" --> S
  S -- "RCON: /sc lua" --> F["Factorio (headless server or client hosting MP)"]
  S -- "RCON: /sc __helmod__ lua" --> H["Helmod Lua state (storage.models, ModelBuilder, ModelCompute)"]
  S -- files --> L["local blueprint library (~/.factorio-mcp/blueprints)"]
```

- Every call is one stateless `/sc` command. Snippets only use `local`s and never define globals, so they are deterministic and safe in multiplayer. The JSON result comes back through `rcon.print(helpers.table_to_json(...))`.
- Arguments are embedded as JSON (Lua long strings), so blueprint strings of several MB work. Payloads above 4 MB are uploaded in chunks.
- Factorio swallows the first Lua command on a save with "Using Lua console commands will disable achievements, please repeat". The server detects this and repeats the command automatically.

> [!WARNING]
> Lua console commands disable achievements for that save, the same as typing `/c` yourself.

## Setup

### 1. Give Factorio an RCON port

**Dedicated / headless server:** add the RCON flags to the start command.

```sh
factorio --start-server my-save.zip --rcon-port 27015 --rcon-password 'secret'
```

**Your normal game client (single-player style):**
1. Edit `config.ini` in the [user data directory](https://wiki.factorio.com/Application_directory#User_data_directory), section `[other]`:
   ```ini
   local-rcon-socket=127.0.0.1:27015
   local-rcon-password=secret
   ```
2. Load your save with **Multiplayer → Host saved game**. You can keep it private.

Plain single-player games have no RCON.

### 2. Build & run (Rust + Rune GUI)

```sh
# Build headless MCP server + Rune desktop GUI
cargo build --release --workspace

# Launch the Rune GUI (onboarding wizard, config.ini helper, tool debugger, Lua REPL)
./target/release/factorio-mcp-gui

# Test RCON from CLI
./target/release/factorio-mcp --host 127.0.0.1 --port 27015 --password secret --test-rcon

# Cross-compile standalone Windows 10 x64 portable package (.zip)
bash packaging/windows/build-win10.sh
```

Claude Code:

```sh
claude mcp add factorio -e FACTORIO_RCON_HOST=127.0.0.1 -e FACTORIO_RCON_PORT=27015 \
  -e FACTORIO_RCON_PASSWORD=secret -- /path/to/factorio-mcp
```

Generic `mcp.json` (Claude Desktop, Cursor, ...):

```json
{
  "mcpServers": {
    "factorio": {
      "command": "/path/to/factorio-mcp",
      "args": [],
      "env": {
        "FACTORIO_RCON_HOST": "127.0.0.1",
        "FACTORIO_RCON_PORT": "27015",
        "FACTORIO_RCON_PASSWORD": "secret"
      }
    }
  }
}
```

| env var / flag | default | meaning |
|---|---|---|
| `FACTORIO_RCON_HOST` / `--host` | `127.0.0.1` | RCON host |
| `FACTORIO_RCON_PORT` / `--port` | `27015` | RCON port |
| `FACTORIO_RCON_PASSWORD` / `--password` | – | RCON password. Without it, only the offline blueprint and library tools work. |
| `FACTORIO_MCP_READ_ONLY=1` / `--read-only` | off | Leaves out every tool that can change the game: `run_lua`, building, Helmod edits, remote calls, giving blueprints. |
| `FACTORIO_MCP_LIBRARY` / `--library` | `~/.factorio-mcp/blueprints` | local blueprint library folder |
| `FACTORIO_RCON_TIMEOUT` / `--timeout` | `30` | seconds per command |
| `FACTORIO_SCRIPT_OUTPUT` | OS default | the game client's `script-output` folder (only used by `take_screenshot`) |
| `--transport` | `stdio` | or `streamable-http` (`--http-host`, `--http-port`) |

## Desktop GUI (Rune)

Built with [Rune](https://github.com/anomalyco/rune) (`factorio-mcp-gui`):
- **5-step beginner onboarding wizard** with automatic Factorio `config.ini` detection & one-click backup/write, live RCON + Helmod diagnostic check, one-click Claude Desktop / Cursor config installation, and interactive first-run trials.
- **Interactive 55-tool debugger**, **Lua / Mod REPL**, **offline blueprint decoder & ASCII previewer** with live logistic BOM shortage check, and an embedded **Streamable HTTP MCP server** with live call logs.

| Onboarding & Diagnostics | 55-Tool Interactive Debugger |
|---|---|
| ![Onboarding](docs/screenshots/onboarding-verify.png) | ![Debugger](docs/screenshots/debugger.png) |

### Windows 10/11 Portable Build

Download `factorio-mcp-0.2.0-win10-x64.zip` from [GitHub Releases](https://github.com/nicognaW/factorio-mcp/releases), extract anywhere, and double-click `factorio-mcp-gui.exe` (no Python, Node.js, or external DLLs required).

## Tools (55)

Tools marked ✏️ can change the game. They are not registered in read-only mode.

### Game and map data
| tool | what it does |
|---|---|
| `factorio_status` | version, tick, mods, players, surfaces, forces, research, remote interfaces |
| `list_surfaces` | planets and platforms, daytime, seed, map size, pollution, optional chunk and entity counts |
| `list_players` | position, surface, controller, selection, cursor, inventory |
| `find_entities` | filtered search (area/position+radius, name, type, force) with total count |
| `count_entities` | counts by name and type in an area or on a whole surface (ghosts included) |
| `inspect_entity` | status, recipe and progress, inventories, fluids, energy, fuel, modules, wires and signals, train, inserter targets |
| `find_resources` | resource totals plus clustered ore patches (amount, center, bounding box) |
| `render_map` | ASCII map with legend (letters = buildings, arrows = belt/inserter facing, lowercase = ores, `~` = water) |
| `production_stats` | items and fluids produced and consumed per minute over a chosen window, totals, kills, pollution |
| `power_networks` | per-network production and consumption in watts by entity type, accumulators |
| `research_status` | current research, queue, researchable technologies, or one technology's details |
| `trains` | stops (limit, count) and trains (state, schedule, cargo) |
| `logistic_networks` | robots, roboports, stored items |
| `search_prototypes` | internal names of items, recipes, entities, technologies… with details (works with any mod set) |
| `recipe_info` | recipe details, machines that can craft it, unlocking technology, `produced_by` / `used_by` |
| `factory_health_check` | one-shot bottleneck scan: stalled machines by reason, power brownouts, ghost/decon/upgrade backlog, damaged entities, stalled trains |
| `alerts` | active game alerts (destroyed/damaged entities, missing construction materials, turrets out of ammo, trains, speakers) |
| `circuit_signals` | live red/green circuit network signals on an entity or across an area |

### Blueprints
| tool | what it does |
|---|---|
| `blueprint_decode` | summary (counts, size, approximate bill of materials, recipes, book tree), ASCII preview, full JSON, or one child of a book |
| `blueprint_encode` | JSON → exchange string |
| `blueprint_create` | build a blueprint from a compact entity list. Tile coordinates, overlap check; uses the game for modded entity sizes when connected; optional in-game validation |
| `blueprint_transform` | rotate or mirror |
| `blueprint_book_create` | bundle blueprints (or `lib:` paths) into a book |
| `blueprint_validate` | import into the live game (nothing placed): unknown prototypes, real cost to build |
| `blueprint_bom_compare` | compare a blueprint's BOM against live logistic network storage to list available vs. missing items |
| `blueprint_capture` | blueprint an area of the live map |
| ✏️ `blueprint_build` | place a blueprint string, library entry or in-game library record as ghosts. Normal, forced or superforced mode, rotation, book slot, optional instant build (`revive`). Reports entities that could not be placed |
| `game_blueprint_library` | list the in-game library (game shelf or a player's "My blueprints") |
| `game_blueprint_export` | export a library record as a string, optionally save it locally |
| `player_blueprint` | export what a player holds (item or library record) |
| ✏️ `give_blueprint_to_player` | put a blueprint into a player's cursor so they can press **Add to library** |
| `library_list` / `library_get` / `library_save` / `library_delete` | local file library: one `.txt` exchange string per blueprint, folders allowed, git-friendly |

> [!NOTE]
> The Factorio API lets scripts read and edit existing blueprint library records but not create new ones. New blueprints therefore reach a player's library through `give_blueprint_to_player` (the player presses "Add to library") or through the local file library.

### Mods (generic)
| tool | what it does |
|---|---|
| `list_mods` | active mods, every remote interface with its function names, optionally mod settings |
| ✏️ `call_remote_interface` | `remote.call(interface, function, ...)` |
| `read_mod_storage` | read any mod's `storage` (or the scenario's via `mod="level"`) by key path, with `keys_only` exploration |
| ✏️ `run_lua` | run arbitrary Lua, optionally inside a mod's state (`mod="helmod"`). Prelude helpers are available as `MCP.*` |

### Control and visuals
| tool | what it does |
|---|---|
| ✏️ `game_print` | message in the in-game chat (everyone or one player) |
| ✏️ `research_queue` | queue a technology, cancel the current research, clear the queue |
| ✏️ `deconstruct_area` | order or cancel deconstruction in an explicit area (or position+radius), optionally only some names/types (e.g. trees) |
| ✏️ `upgrade_area` | order or cancel upgrades of entities in an explicit area (prototype and/or quality) |
| `take_screenshot` | render a screenshot and return it as an image. Only works when a Factorio client on the same machine renders the game (you host from your client); headless servers can't render. Uses `FACTORIO_SCRIPT_OUTPUT` (default: the OS user-data `script-output` folder). |
| `map_tags` | list, add, or delete Factorio map chart tags/pins on a surface (`add`/`delete` blocked in read-only mode) |

### Helmod
| tool | what it does |
|---|---|
| `helmod_list_models` | models (sheets): owner, time unit, recipes and blocks, final products and inputs with rates, power, building count |
| `helmod_get_model` | full tree: blocks → recipes → machine count, modules, beacons, per-recipe rates, power, pollution, building summary |
| ✏️ `helmod_create_model` | new model with recipes and a production target. It appears in the owner's Helmod GUI. |
| ✏️ `helmod_add_recipe` | add a recipe (or a mining/pumping/energy "recipe") to a block, optionally as a new sub-block, with machine and modules |
| ✏️ `helmod_set_objective` | set or clear a block's target amount |
| ✏️ `helmod_configure_recipe` | machine, quality, fuel, modules, fixed or limited machine count, beacons. `recipe_id="all"` sets machine and modules for every compatible recipe at once |
| ✏️ `helmod_build_chain` | automatically add producer recipes for every missing ingredient until only raw or excluded items are left (like clicking each ingredient in Helmod). Recipes are then ordered consumers-first so Helmod's default solver links them. Raw resources depend on the planet (`planet="vulcanus"`…); override with `exclude` / `craft` / `prefer`, or switch to the matrix solver |
| ✏️ `helmod_modify` | change time unit, remove a recipe or block, delete a model, change block options (incl. matrix `solver`), reorder, recompute |
| `helmod_export_model` / ✏️ `helmod_import_model` | Helmod's own share strings |

Changes are written straight into Helmod's data. If the Helmod window is already open, close and reopen it (or press its refresh button) to see them.

Helmod's internal API needs a "current player". The server uses the requested player, or the first connected one. On a dedicated server with nobody online it uses a stand-in admin, so models are created with owner `admin`; admins see them in the Helmod GUI. Helmod's own state is restored after every call.

## MCP prompts

`factory_overview`, `helmod_plan(product, rate, inputs)` and `blueprint_design(description, near_x, near_y)` are ready-made workflows for clients that support MCP prompts.

## 中文快速上手

1. **让游戏开 RCON**
   - 专用服务器：启动参数加 `--rcon-port 27015 --rcon-password 密码`。
   - 自己的客户端：在 `config.ini` 的 `[other]` 段写 `local-rcon-socket=127.0.0.1:27015` 和 `local-rcon-password=密码`，再用「多人游戏 → 创建存档游戏」打开存档。纯单机模式没有 RCON。
2. **注册 MCP**：`uv sync`，然后按上面的 `claude mcp add ...` 或 `mcp.json` 配好 `FACTORIO_RCON_*` 环境变量。
3. **常用说法**
   - 「看看我铁板每分钟产量，哪些组装机缺料」：调用 `production_stats` 和 `find_entities(details)`。
   - 「把 (0,0) 附近 20 格画成地图」：调用 `render_map`。
   - 「把这片区域做成蓝图，存到本地库 `circuits/green`，再往东 30 格放一份」：依次调用 `blueprint_capture`、`library_save`、`blueprint_build`。
   - 「用 Helmod 规划每秒 2 个蓝板，板材当输入，全部换 3 级组装机 + 3 级产能插件」：依次调用 `helmod_create_model`、`helmod_build_chain`、`helmod_configure_recipe(recipe_id="all")`。
   - 「列出游戏蓝图库，导出第 3 本书到本地」：调用 `game_blueprint_library` 和 `game_blueprint_export`。
4. **只读模式**：设 `FACTORIO_MCP_READ_ONLY=1`，所有会改动游戏的工具都不会注册。
5. **注意**：Lua 控制台命令会让这个存档不能再拿成就。Helmod 里的改动要重新打开 Helmod 窗口才看得到。

## Example prompts

- "What's my iron plate production per minute and which assemblers are starved of input?"
- "Show me the area around the main bus as a map and suggest where a 12-furnace steel line fits."
- "Make a blueprint of my red circuit build, rotate it 90°, save it as `circuits/red-v2` and stamp it 30 tiles east."
- "In Helmod, plan 2 blue circuits/s with assembling machine 3 + 4 productivity modules, treat plates as inputs, and tell me how many machines and how much power I need."
- "Export the 'Rail world' book from the game blueprint library into my local library."

## Development

```sh
uv sync
uv run pytest                         # offline unit tests (codec, library, RCON/runtime with a fake server)

# real end-to-end tests: Factorio 2.1 headless + Helmod in Docker
curl -L -o vendor/factorio-headless.tar.xz https://factorio.com/get-download/stable/headless/linux64
git clone --depth 1 --branch 2.4.3 https://github.com/Helfima/helmod vendor/helmod-src
cp -R vendor/helmod-src/src dev/mods/helmod_2.4.3
docker compose -f dev/docker-compose.yml up -d --build      # RCON 127.0.0.1:27115, password factorio-mcp-dev
FACTORIO_TEST_RCON=127.0.0.1:27115:factorio-mcp-dev uv run pytest tests/test_integration.py -v
# Space Age variant (RCON :27116): docker compose -f dev/docker-compose.yml --profile space-age up -d
```

Layout:

```
crates/
  factorio-mcp/       Rust core library & headless MCP server (stdio + Streamable HTTP)
  factorio-mcp-gui/   Rune desktop GUI (5-step onboarding, config.ini helper, 55-tool debugger, REPL)
lua/*.lua             Embedded Factorio 2.x Lua snippets (_prelude, _helmod, _bp_records)
packaging/windows/    Cross-compile build script for standalone Win10 x64 zip
tests/                Unit tests + live Factorio 2.1 + Helmod integration tests
dev/                  Dockerfile / compose for a local headless test server
```

## License

MIT — see [LICENSE](LICENSE).
