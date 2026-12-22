"""factorio-mcp: an MCP server for Factorio.

Talks to a running Factorio (headless server, or a client hosting a
multiplayer game) over RCON and executes small, self-contained Lua snippets.
Nothing has to be installed in the game: other mods (Helmod, ...) are
reached by running code inside their own Lua state (``/sc __mod__ ...``).
"""


import argparse
import asyncio
from contextlib import asynccontextmanager
import functools
import inspect
import json
import os
import sys
import time
import uuid
from pathlib import Path
from typing import Annotated, Any, Literal

from pydantic import Field

from mcp.server.mcpserver import Image, MCPServer
from mcp.server.mcpserver.exceptions import ToolError
from mcp.types import ToolAnnotations

from . import blueprint as bp
from .library import Library
from .rcon import RconClient, RconError
from .runtime import Factorio, FactorioError

INSTRUCTIONS = """\
Factorio MCP server. Reads the live game (map, entities, resources, production,
power, research, trains, logistics, prototypes), works with blueprints
(decode/encode/create offline, capture from the map, build as ghosts, the
in-game blueprint library, a local file library) and with other mods - mainly
Helmod (production planner: read, create and edit its models) - plus generic
access to any mod's storage and remote interfaces.

Conventions: positions are map tiles {x, y}; areas are
{left_top:{x,y}, right_bottom:{x,y}} or position+radius. When no player/surface
is given the first connected player (or nauvis) is used. Directions are
north/east/south/west (Factorio 2.x uses 16-way numbers: N=0 E=4 S=8 W=12).
Start with factorio_status. Prefer render_map for spatial questions.
"""


def _dump(obj: Any) -> str:
    return json.dumps(obj, ensure_ascii=False, separators=(", ", ": "))


class FactorioMCP:
    def __init__(
        self,
        *,
        host: str,
        port: int,
        password: str | None,
        read_only: bool = False,
        library_root: str | None = None,
        timeout: float = 30.0,
    ) -> None:
        self.password = password
        self.read_only = read_only
        self.rcon = RconClient(host, port, password or "", timeout=timeout)
        self.game = Factorio(self.rcon, read_only=read_only)
        self.library = Library(library_root)

        @asynccontextmanager
        async def _lifespan(_server: MCPServer[Any]):
            try:
                yield
            finally:
                await self.rcon.close()

        self.mcp = MCPServer(
            name="factorio",
            instructions=INSTRUCTIONS,
            version=_version(),
            lifespan=_lifespan,
        )
        self._register()
        self._register_prompts()

    # ------------------------------------------------------------ plumbing
    def _need_game(self) -> Factorio:
        if not self.password:
            raise ToolError(
                "No RCON password configured. Set FACTORIO_RCON_PASSWORD (and FACTORIO_RCON_HOST/PORT) "
                "and start Factorio with --rcon-port/--rcon-password. Offline blueprint/library tools still work."
            )
        return self.game

    async def _snip(self, name: str, args: dict[str, Any] | None = None, *, mod: str | None = None) -> Any:
        clean = {k: v for k, v in (args or {}).items() if v is not None}
        return await self._need_game().snippet(name, clean, mod=mod)

    def _resolve_bp(self, blueprint_string: str | None, library_path: str | None) -> str:
        if blueprint_string:
            return blueprint_string.strip()
        if library_path:
            return self.library.get(library_path)
        raise ToolError("give blueprint_string or library_path")

    async def _sizes(self, names: list[str]) -> dict[str, tuple[int, int]] | None:
        if not self.password or not names:
            return None
        try:
            res = await self.game.snippet("entity_sizes", {"names": sorted(set(names))})
            return {k: (int(v[0]), int(v[1])) for k, v in (res or {}).items()}
        except Exception:  # noqa: BLE001 - offline fallback
            return None

    def tool(
        self,
        *,
        write: bool = False,
        title: str | None = None,
        read_only_hint: bool | None = None,
        destructive_hint: bool | None = None,
    ):
        """Register a tool; game-mutating tools (write=True) are skipped in read-only mode. Known errors -> ToolError."""

        def deco(fn):
            if write and self.read_only:
                return fn

            @functools.wraps(fn)
            async def wrapper(*a, **kw):
                try:
                    res = fn(*a, **kw)
                    if inspect.isawaitable(res):
                        res = await res
                except ToolError:
                    raise
                except (
                    FactorioError,
                    RconError,
                    bp.BlueprintError,
                    ValueError,
                    KeyError,
                    FileNotFoundError,
                    FileExistsError,
                    OSError,
                    asyncio.TimeoutError,
                    json.JSONDecodeError,
                ) as e:
                    raise ToolError(f"{type(e).__name__}: {e}") from e
                if isinstance(res, (str, Image)):
                    return res
                return _dump(res)

            ro = (not write) if read_only_hint is None else read_only_hint
            dest = write if destructive_hint is None else destructive_hint
            ann = ToolAnnotations(title=title, read_only_hint=ro, destructive_hint=dest, open_world_hint=False)
            self.mcp.tool(annotations=ann, structured_output=False)(wrapper)
            return fn

        return deco

    def _register_prompts(self) -> None:
        @self.mcp.prompt(title="Factory overview")
        def factory_overview(surface: str = "nauvis") -> str:
            """Survey the factory: status, production, power, research and bottlenecks."""
            return (
                f"Give me an overview of my Factorio factory on surface '{surface}'. Use factorio_status, "
                "production_stats (one_hour window, sort by produced and by consumed), power_networks, research_status, "
                "logistic_networks and find_entities(type='assembling-machine'/'furnace'/'mining-drill', details=true) to find "
                "machines that are not 'working' (no ingredients, output full, no power...). Summarize the main production rates, "
                "power headroom, research progress and the top bottlenecks with concrete suggestions."
            )

        @self.mcp.prompt(title="Plan with Helmod")
        def helmod_plan(product: str, rate: str, inputs: str = "iron-plate, copper-plate") -> str:
            """Plan a production line in Helmod and report machines, power and raw inputs."""
            return (
                f"Plan production of {product} at {rate} using Helmod. Steps: helmod_create_model with the recipe that makes "
                f"{product} and the objective (choose the time unit that matches the rate), then helmod_build_chain with "
                f"exclude=[{inputs}] so those stay external inputs, optionally helmod_configure_recipe(recipe_id='all', ...) "
                "for machine tiers/modules, then helmod_get_model. Report the machine counts per recipe (rounded up), total "
                "power, and the required input rates. The model will show up in the player's Helmod GUI."
            )

        @self.mcp.prompt(title="Design and place a blueprint")
        def blueprint_design(description: str, near_x: float = 0, near_y: float = 0) -> str:
            """Design a blueprint from a description, check it, and place it near a position."""
            return (
                f"Design a Factorio blueprint: {description}. Look up exact prototype names with search_prototypes/recipe_info, "
                "lay it out with blueprint_create (position_mode='tile', directions north/east/south/west) and check the ASCII "
                "preview, validate it with validate_in_game=true. Then render_map around "
                f"({near_x}, {near_y}) to find free space and place it with blueprint_build (ghosts, build_mode='forced'). "
                "Report the blueprint string and where it was placed; save it to the local library if it is reusable."
            )

    def run(self, transport: str = "stdio", **kw: Any) -> None:
        self.mcp.run(transport, **kw)  # type: ignore[arg-type]

    # --------------------------------------------------------------- tools
    def _register(self) -> None:  # noqa: C901 - flat list of tool definitions
        T = self.tool
        Surface = Annotated[str | int | None, Field(description="surface name, planet/platform name, or index (default: player's surface or nauvis)")]
        Force = Annotated[str | None, Field(description="force name (default: player's force / 'player')")]
        Player = Annotated[str | int | None, Field(description="player name or index (default: first connected player)")]
        Pos = Annotated[dict[str, float] | None, Field(description="center position {x, y} (default: player position or 0,0)")]
        Radius = Annotated[float | None, Field(description="half size of the square area around position, in tiles")]
        Area = Annotated[dict[str, Any] | list[Any] | None, Field(description="explicit area {left_top:{x,y}, right_bottom:{x,y}} or [[x1,y1],[x2,y2]]; overrides position/radius")]

        # ============================================================ meta
        @T(title="Game status")
        async def factorio_status() -> Any:
            """Game overview: version, tick/play time, active mods, players, surfaces, forces, current research, remote interfaces. Call this first."""
            return await self._snip("server_info")

        @T(write=True, title="Run Lua")
        async def run_lua(
            code: Annotated[str, Field(description="Lua function body. Use `return <table>` to send data back; `args` holds the args table; prelude helpers live in `MCP` (MCP.S, MCP.surface(args), MCP.area(args), MCP.player(args)...).")],
            mod: Annotated[str | None, Field(description="run inside this mod's Lua state (e.g. 'helmod') to access its storage/functions; default is the scenario (level)")] = None,
            args: Annotated[dict[str, Any] | None, Field(description="JSON args passed to the code as `args`")] = None,
        ) -> Any:
            """Execute arbitrary Lua in the game (escape hatch for anything the other tools don't cover). The return value is converted to JSON. Runs as a /sc console command, deterministic for multiplayer; never assign globals."""
            return await self._need_game().run(code, args or {}, mod=mod)

        # ============================================================= map
        @T(title="Surfaces")
        async def list_surfaces(
            count_chunks: Annotated[bool, Field(description="also count generated/total chunks (slower)")] = False,
            count_entities: Annotated[bool, Field(description="also count the force's entities per surface")] = False,
            force: Force = None,
        ) -> Any:
            """List surfaces (planets, space platforms) with daytime, map size, seed, pollution, global electric network flag, and platform speed/weight."""
            return await self._snip("surfaces", {"count_chunks": count_chunks, "count_entities": count_entities, "force": force})

        @T(title="Players")
        async def list_players(
            player: Player = None,
            include_inventory: Annotated[bool, Field(description="include main inventory contents")] = False,
        ) -> Any:
            """Players with connection state, position, surface, controller, selection, cursor/ghost and optionally inventory."""
            return await self._snip("players", {"player": player, "inventory": include_inventory})

        @T(title="Find entities")
        async def find_entities(
            surface: Surface = None,
            position: Pos = None,
            radius: Radius = None,
            area: Area = None,
            name: Annotated[str | list[str] | None, Field(description="entity prototype name(s)")] = None,
            type: Annotated[str | list[str] | None, Field(description="entity type(s), e.g. assembling-machine, inserter, resource")] = None,
            force: Force = None,
            limit: Annotated[int, Field(description="max entities returned")] = 200,
            details: Annotated[bool, Field(description="add recipe/status/amount/health per entity")] = False,
            include_enemies: Annotated[bool, Field(description="include biters/spawners/worms when no name/type filter is set")] = False,
            count_total: Annotated[bool, Field(description="count full-surface total even when truncated (slower on huge maps)")] = False,
        ) -> Any:
            """Search entities in an area (or the whole surface if no position/radius/area). Without name/type filters, trees, resources, ghosts and enemies are excluded. Returns up to `limit` entities (and `total` unless truncated on an unbounded scan)."""
            return await self._snip("find_entities", dict(surface=surface, position=position, radius=radius, area=area, name=name, type=type, force=force, limit=limit, details=details, include_enemies=include_enemies, count_total=count_total))

        @T(title="Count entities")
        async def count_entities(
            surface: Annotated[str | int | None, Field(description="surface name/index, or 'all' for whole-force counts (instant O(1))")] = None,
            position: Pos = None, radius: Radius = None, area: Area = None,
            type: Annotated[str | list[str] | None, Field(description="limit to entity type(s)")] = None,
            name: Annotated[str | list[str] | None, Field(description="limit to prototype name(s)")] = None,
            force: Force = None,
        ) -> Any:
            """Count a force's entities by name and by type in an area or on the whole surface (ghosts counted as 'ghost:<name>'). Instant O(1) when counting whole single-surface maps or surface='all'."""
            return await self._snip("entity_counts", dict(surface=surface, position=position, radius=radius, area=area, type=type, name=name, force=force))

        @T(title="Inspect entity")
        async def inspect_entity(
            unit_number: Annotated[int | None, Field(description="entity unit_number (from find_entities)")] = None,
            x: Annotated[float | None, Field(description="entity x coordinate (fast lookup; pair with y)")] = None,
            y: Annotated[float | None, Field(description="entity y coordinate (fast lookup; pair with x)")] = None,
            position: Annotated[dict[str, float] | None, Field(description="alternative to x, y: {x, y}")] = None,
            name: Annotated[str | None, Field(description="prototype name to disambiguate at a position")] = None,
            surface: Surface = None,
        ) -> Any:
            """Deep inspection of one entity: status, recipe & progress, inventories, fluids (with capacity/filter), energy, fuel, modules, beacons/effects, splitters, underground belts, circuit wires/signals (incl. combinators), train info, inserter targets..."""
            pos = position or ({"x": x, "y": y} if x is not None and y is not None else None)
            if unit_number is None and pos is None:
                raise ToolError("give unit_number or position (x and y)")
            return await self._snip("entity_detail", dict(unit_number=unit_number, position=pos, name=name, surface=surface))

        @T(title="Find resources")
        async def find_resources(
            surface: Surface = None, position: Pos = None,
            radius: Annotated[float, Field(description="search radius in tiles (keep <= ~300)")] = 64,
            area: Area = None,
            name: Annotated[str | None, Field(description="resource name, e.g. iron-ore, crude-oil")] = None,
            limit: Annotated[int, Field(description="max patches returned")] = 50,
        ) -> Any:
            """Resource totals and connected ore patches (amount, tiles, center, bounding area) around a position."""
            return await self._snip("resources", dict(surface=surface, position=position, radius=radius, area=area, name=name, limit=limit))

        @T(title="Render ASCII map")
        async def render_map(
            surface: Surface = None, position: Pos = None,
            radius: Annotated[float, Field(description="half size in tiles (area must be <= max_cells)")] = 16,
            area: Area = None,
            trees: Annotated[bool, Field(description="show trees/rocks/cliffs")] = True,
            show_floor: Annotated[bool, Field(description="mark concrete/stone path/platform floor tiles as '_'")] = False,
            max_cells: Annotated[int, Field(description="max tile count (width*height) to render")] = 10000,
        ) -> Any:
            """Render an area as a character grid (one char per tile) with a legend: buildings as letters, belts/splitters/inserters as arrows, ores as lowercase, water/oceans '~', lava '!'. Best tool for spatial reasoning before building."""
            return await self._snip("map_ascii", dict(surface=surface, position=position, radius=radius, area=area, trees=trees, show_floor=show_floor, max_cells=max_cells))

        Precision = Literal["five_seconds", "one_minute", "ten_minutes", "one_hour", "ten_hours", "fifty_hours", "two_hundred_fifty_hours", "one_thousand_hours"]

        @T(title="Production statistics")
        async def production_stats(
            surface: Surface = None, force: Force = None,
            precision: Annotated[Precision, Field(description="time window for the rates")] = "one_minute",
            names: Annotated[list[str] | None, Field(description="only these items/fluids (supports 'name@quality')")] = None,
            sort: Annotated[Literal["produced_per_min", "consumed_per_min", "produced_total", "consumed_total"], Field(description="sort key")] = "produced_per_min",
            limit: Annotated[int, Field(description="max item/fluid rows returned")] = 40,
            include_kills: Annotated[bool, Field(description="include top kill/loss counts")] = False,
            include_pollution: Annotated[bool, Field(description="include pollution producers/absorbers")] = False,
        ) -> Any:
            """Quality-aware item and fluid production/consumption per minute (over the chosen window) and all-time totals for a force on a surface."""
            return await self._snip("production_stats", dict(surface=surface, force=force, precision=precision, names=names, sort=sort, limit=limit, include_kills=include_kills, include_pollution=include_pollution))

        @T(title="Power networks")
        async def power_networks(
            surface: Surface = None, force: Force = None,
            precision: Annotated[Precision, Field(description="averaging window")] = "one_minute",
            limit: Annotated[int, Field(description="max networks returned (sorted by consumption)")] = 20,
            entity_limit: Annotated[int, Field(description="max producer/consumer rows per network")] = 50,
        ) -> Any:
            """Electric networks (including space platforms' global network): quality-aware average watts per entity, accumulator storage (joules), and real-time last-tick satisfaction."""
            return await self._snip("power", dict(surface=surface, force=force, precision=precision, limit=limit, entity_limit=entity_limit))

        @T(title="Research")
        async def research_status(
            force: Force = None,
            technology: Annotated[str | None, Field(description="give a technology name for its details (prereqs, cost, effects)")] = None,
            list_researched: Annotated[bool, Field(description="also list researched technology names")] = False,
            limit: Annotated[int, Field(description="max available/researched entries returned")] = 100,
        ) -> Any:
            """Current research, queue, progress, researchable technologies, or details for one technology."""
            return await self._snip("research", dict(force=force, technology=technology, list_researched=list_researched, limit=limit))

        @T(title="Trains")
        async def trains(
            surface: Surface = None, force: Force = None,
            limit: Annotated[int, Field(description="max trains returned")] = 100,
            stops_limit: Annotated[int, Field(description="max train stops returned")] = 100,
        ) -> Any:
            """Train stops (name, position, trains count/limit) and trains (state, station, schedule, interrupts, cargo)."""
            return await self._snip("trains", dict(surface=surface, force=force, limit=limit, stops_limit=stops_limit))

        @T(title="Logistic networks")
        async def logistic_networks(
            surface: Surface = None, force: Force = None,
            limit: Annotated[int, Field(description="max item rows per network")] = 50,
            network_limit: Annotated[int, Field(description="max networks returned (sorted by robot count)")] = 25,
        ) -> Any:
            """Logistic networks: robot counts, roboports and stored item contents."""
            return await self._snip("logistics", dict(surface=surface, force=force, limit=limit, network_limit=network_limit))

        @T(title="Search prototypes")
        async def search_prototypes(
            kind: Annotated[Literal["item", "fluid", "recipe", "entity", "technology", "tile", "quality", "space_location", "recipe_category", "module_category"], Field(description="prototype kind")] = "item",
            query: Annotated[str | None, Field(description="substring of the internal name")] = None,
            type: Annotated[str | None, Field(description="prototype type filter, e.g. assembling-machine")] = None,
            details: Annotated[bool, Field(description="include recipe ingredients/probabilities, entity sizes/speeds, stack sizes...")] = False,
            force: Force = None,
            limit: Annotated[int, Field(description="max results returned (sorted alphabetically)")] = 100,
            hidden: Annotated[bool, Field(description="include hidden prototypes")] = False,
        ) -> Any:
            """Look up internal prototype names (works with any mod set). Use details=true for recipe ingredients/products, machine sizes, crafting speeds."""
            return await self._snip("prototypes", dict(kind=kind, query=query, type=type, details=details, force=force, limit=limit, hidden=hidden))

        @T(title="Recipe info")
        async def recipe_info(
            recipe: Annotated[str | None, Field(description="recipe name: full details, machines that can craft it, unlocking technology")] = None,
            item: Annotated[str | None, Field(description="item/fluid name: which recipes produce / consume it")] = None,
            force: Force = None,
            limit: Annotated[int, Field(description="max produced_by / used_by recipes")] = 30,
        ) -> Any:
            """Recipe details (ingredients, products, probabilities, catalyst/temperature, compatible machines, unlocking tech) and item usage (produced_by / used_by)."""
            if not recipe and not item:
                raise ToolError("give recipe and/or item")
            return await self._snip("recipe_info", dict(recipe=recipe, item=item, force=force, limit=limit))

        # ===================================================== blueprints
        @T(title="Decode blueprint")
        async def blueprint_decode(
            blueprint_string: Annotated[str | None, Field(description="blueprint exchange string (starts with 0)")] = None,
            library_path: Annotated[str | None, Field(description="or: path in the local library")] = None,
            book_path: Annotated[list[int] | None, Field(description="0-based JSON 'index' values to descend into a blueprint book (as shown in summary.contents[].index)")] = None,
            include_json: Annotated[bool, Field(description="include the full decoded JSON (can be large)")] = False,
            ascii: Annotated[bool, Field(description="include an ASCII preview of a single blueprint")] = True,
        ) -> Any:
            """Decode a blueprint / book / planner string offline: label, entity counts, size, approximate bill of materials, recipes, book tree, ASCII preview, optional full JSON. With book_path returns that child's own blueprint string."""
            s = self._resolve_bp(blueprint_string, library_path)
            obj = bp.decode(s)
            out: dict[str, Any] = {}
            if book_path:
                obj = bp.get_book_child(obj, book_path)
                out["child_blueprint_string"] = bp.encode(obj)
            sizes = None
            if bp.kind_of(obj) == "blueprint":
                ent_names = [e["name"] for e in (obj["blueprint"].get("entities") or []) if "name" in e]
                sizes = await self._sizes(ent_names)
            out["summary"] = bp.summarize(obj, sizes=sizes)
            if ascii and bp.kind_of(obj) == "blueprint":
                out["ascii"] = bp.ascii_preview(obj, sizes=sizes)
            if include_json:
                out["json"] = obj
            return out

        @T(title="Encode blueprint")
        def blueprint_encode(
            blueprint_json: Annotated[dict[str, Any] | str, Field(description="blueprint JSON object ({'blueprint': {...}} / {'blueprint_book': {...}})")],
        ) -> Any:
            """Encode blueprint JSON (e.g. an edited blueprint_decode include_json result) into an importable exchange string."""
            obj = json.loads(blueprint_json) if isinstance(blueprint_json, str) else blueprint_json
            bp.kind_of(obj)
            return {"blueprint_string": bp.encode(obj), "summary": bp.summarize(obj)}

        @T(title="Create blueprint")
        async def blueprint_create(
            entities: Annotated[list[dict[str, Any]], Field(description="[{name, x, y, direction?: north|east|south|west|0-15, recipe?, ...any other blueprint entity fields}]")],
            label: Annotated[str | None, Field(description="blueprint label")] = None,
            description: Annotated[str | None, Field(description="blueprint description")] = None,
            icons: Annotated[list[str] | None, Field(description="up to 4 signal names (items, or 'virtual:signal-A', 'fluid:water')")] = None,
            tiles: Annotated[list[dict[str, Any]] | None, Field(description="[{name, x, y}] tiles (e.g. concrete, landfill)")] = None,
            wires: Annotated[list[list[int]] | None, Field(description="Factorio 2.x blueprint wires: [[ent1, conn1, ent2, conn2], ...]")] = None,
            position_mode: Annotated[Literal["tile", "center"], Field(description="'tile': x/y are the top-left tile of the footprint (easiest); 'center': raw blueprint entity centers")] = "tile",
            snap_to_grid: Annotated[list[int] | None, Field(description="[width, height] grid snap size")] = None,
            absolute_snapping: Annotated[bool, Field(description="snap to global world grid (requires snap_to_grid)")] = False,
            check_overlap: Annotated[bool, Field(description="reject overlapping non-rail entity footprints")] = True,
            save_to_library: Annotated[str | None, Field(description="also save into the local library under this path")] = None,
            validate_in_game: Annotated[bool, Field(description="import it in the game to check prototype names and compute real cost")] = False,
        ) -> Any:
            """Build a new blueprint from a compact entity list (offline; queries the game for modded entity sizes when connected). Checks overlaps, returns the exchange string, summary and ASCII preview."""
            sizes = await self._sizes([e.get("name", "") for e in entities])
            stg = (int(snap_to_grid[0]), int(snap_to_grid[1])) if snap_to_grid and len(snap_to_grid) == 2 else None
            obj = bp.create_blueprint(
                entities, label=label, description=description, icons=icons, tiles=tiles, wires=wires,
                position_mode=position_mode, sizes=sizes, snap_to_grid=stg,
                absolute_snapping=absolute_snapping, check_overlap=check_overlap,
            )
            s = bp.encode(obj)
            out: dict[str, Any] = {"blueprint_string": s, "summary": bp.summarize(obj, sizes=sizes), "ascii": bp.ascii_preview(obj, sizes=sizes)}
            if save_to_library:
                out["saved"] = self.library.save(save_to_library, s, overwrite=True)
            if validate_in_game:
                out["validation"] = await _validate(s, obj)
            return out

        async def _validate(s: str, obj: dict[str, Any]) -> Any:
            ents, tiles_, recipes = set(), set(), set()
            for _, child in bp.iter_blueprints(obj):
                if bp.kind_of(child) == "blueprint":
                    for e in child["blueprint"].get("entities") or []:
                        ents.add(e["name"])
                        if e.get("recipe"):
                            recipes.add(e["recipe"])
                    for t in child["blueprint"].get("tiles") or []:
                        tiles_.add(t["name"])
            async with self._need_game().text_args(s) as frag:
                args = dict(frag, entity_names=sorted(ents), tile_names=sorted(tiles_), recipe_names=sorted(recipes))
                return await self._snip("bp_inspect_ingame", args)

        @T(title="Validate blueprint in game")
        async def blueprint_validate(
            blueprint_string: Annotated[str | None, Field(description="blueprint exchange string")] = None,
            library_path: Annotated[str | None, Field(description="or: local library path")] = None,
        ) -> Any:
            """Import a blueprint into the running game (scratch inventory, nothing is placed) to check it against the loaded mods: unknown entities/tiles/recipes, import errors, real cost to build."""
            s = self._resolve_bp(blueprint_string, library_path)
            return await _validate(s, bp.decode(s))

        @T(title="Transform blueprint")
        async def blueprint_transform(
            blueprint_string: Annotated[str | None, Field(description="blueprint exchange string")] = None,
            library_path: Annotated[str | None, Field(description="or: local library path")] = None,
            rotate: Annotated[int, Field(description="clockwise quarter turns (0-3)")] = 0,
            flip_x: Annotated[bool, Field(description="mirror horizontally (swaps splitter priorities & mirrors asymmetric buildings)")] = False,
            flip_y: Annotated[bool, Field(description="mirror vertically")] = False,
        ) -> Any:
            """Rotate / mirror a single blueprint offline (uses live entity sizes when connected) and return the new string with an ASCII preview."""
            obj = bp.decode(self._resolve_bp(blueprint_string, library_path))
            ent_names = [e["name"] for e in (obj.get("blueprint", {}).get("entities") or []) if "name" in e]
            sizes = await self._sizes(ent_names)
            out_obj = bp.transform(obj, rotate=rotate, flip_x=flip_x, flip_y=flip_y, sizes=sizes)
            return {"blueprint_string": bp.encode(out_obj), "ascii": bp.ascii_preview(out_obj, sizes=sizes)}

        @T(title="Create blueprint book")
        def blueprint_book_create(
            blueprint_strings: Annotated[list[str], Field(description="blueprint strings (or local library paths prefixed with 'lib:')")],
            label: Annotated[str | None, Field(description="book label")] = None,
            description: Annotated[str | None, Field(description="book description")] = None,
        ) -> Any:
            """Bundle several blueprints into a blueprint book string."""
            objs = []
            for s in blueprint_strings:
                objs.append(bp.decode(self.library.get(s[4:]) if s.startswith("lib:") else s))
            book = bp.create_book(objs, label=label, description=description)
            return {"blueprint_string": bp.encode(book), "summary": bp.summarize(book)}

        @T(title="Capture blueprint from map")
        async def blueprint_capture(
            surface: Surface = None, position: Pos = None, radius: Radius = None, area: Area = None,
            force: Force = None,
            label: Annotated[str | None, Field(description="label for the captured blueprint")] = None,
            description: Annotated[str | None, Field(description="description for the captured blueprint")] = None,
            include_entities: Annotated[bool, Field(description="include entities (default true)")] = True,
            include_tiles: Annotated[bool, Field(description="always include tiles (concrete, landfill...)")] = False,
            include_trains: Annotated[bool, Field(description="include trains on rails")] = False,
            include_modules: Annotated[bool, Field(description="include modules inside machines")] = True,
            include_fuel: Annotated[bool, Field(description="include fuel in burner machines")] = True,
            include_station_names: Annotated[bool, Field(description="include train stop names")] = True,
            snap_to_grid: Annotated[list[int] | None, Field(description="[width, height] snap-to-grid size")] = None,
            absolute_snapping: Annotated[bool, Field(description="enable absolute grid snapping")] = False,
            save_to_library: Annotated[str | None, Field(description="also save into the local library under this path")] = None,
        ) -> Any:
            """Create a blueprint string from the entities (and optionally tiles) in an area of the live map, like using the blueprint tool. Nothing in the game is changed."""
            stg = {"x": int(snap_to_grid[0]), "y": int(snap_to_grid[1])} if snap_to_grid and len(snap_to_grid) == 2 else None
            res = await self._snip("bp_capture", dict(
                surface=surface, position=position, radius=radius, area=area, force=force, label=label,
                description=description, include_entities=include_entities, include_tiles=include_tiles,
                include_trains=include_trains, include_modules=include_modules, include_fuel=include_fuel,
                include_station_names=include_station_names, snap_to_grid=stg, absolute_snapping=absolute_snapping,
            ))
            try:
                decoded = bp.decode(res["blueprint_string"])
                res["summary"] = bp.summarize(decoded)
                res["ascii"] = bp.ascii_preview(decoded)
            except bp.BlueprintError:
                pass
            if save_to_library:
                res["saved"] = self.library.save(save_to_library, res["blueprint_string"], overwrite=True)
            return res

        @T(write=True, title="Build blueprint")
        async def blueprint_build(
            x: Annotated[float, Field(description="target position x (blueprint center, like the mouse cursor)")],
            y: Annotated[float, Field(description="target position y")],
            blueprint_string: Annotated[str | None, Field(description="blueprint exchange string")] = None,
            library_path: Annotated[str | None, Field(description="or: local library path")] = None,
            game_library_path: Annotated[list[int] | None, Field(description="or: 1-based record path in the in-game blueprint library (see game_blueprint_library)")] = None,
            shelf: Annotated[Literal["game", "player"], Field(description="shelf for game_library_path")] = "game",
            player: Player = None,
            surface: Surface = None,
            force: Force = None,
            direction: Annotated[Literal["north", "east", "south", "west"] | None, Field(description="blueprint rotation")] = None,
            build_mode: Annotated[Literal["normal", "forced", "superforced"], Field(description="forced: skip blocked spots; superforced: also mark obstacles for deconstruction")] = "forced",
            book_index: Annotated[list[int] | None, Field(description="1-based book slot per book level (default: active blueprint). Note: blueprint_decode's book_path uses 0-based JSON 'index'; game_blueprint_library paths are 1-based")] = None,
            skip_fog_of_war: Annotated[bool, Field(description="skip chunks in fog of war (default false so remote building works)")] = False,
            revive: Annotated[bool, Field(description="instantly turn ghosts into real entities (cheat / sandbox use; revives tiles & rail supports first)")] = False,
            as_player: Annotated[bool, Field(description="attribute placement to the player (undo history, events)")] = False,
        ) -> Any:
            """Place a blueprint on the map as ghosts (construction robots build them), optionally instantly revived. Use render_map first to find free space."""
            args: dict[str, Any] = dict(
                position={"x": x, "y": y}, surface=surface, force=force, direction=direction,
                build_mode=build_mode, book_index=book_index, skip_fog_of_war=skip_fog_of_war, revive=revive,
            )
            if as_player:
                args["by_player"] = player if player is not None else True
            if game_library_path:
                args.update(path=game_library_path, shelf=shelf, player=player)
                return await self._snip("bp_build", args)
            s = self._resolve_bp(blueprint_string, library_path)
            async with self._need_game().text_args(s) as frag:
                args.update(frag)
                return await self._snip("bp_build", args)

        @T(title="In-game blueprint library")
        async def game_blueprint_library(
            shelf: Annotated[Literal["game", "player"], Field(description="'game' = Game blueprints tab (stored in the save); 'player' = a player's My blueprints")] = "game",
            player: Player = None,
            depth: Annotated[int, Field(description="book nesting depth to expand")] = 3,
            query: Annotated[str | None, Field(description="filter records recursively by label substring")] = None,
            limit: Annotated[int, Field(description="max total records returned across nested books")] = 200,
        ) -> Any:
            """List the in-game blueprint library (records, books, labels, entity counts). Records are addressed by a 1-based path of indices."""
            return await self._snip("bp_library_list", dict(shelf=shelf, player=player, depth=depth, query=query, limit=limit))

        @T(title="Export from in-game library")
        async def game_blueprint_export(
            path: Annotated[list[int], Field(description="1-based record path from game_blueprint_library, e.g. [3] or [3, 1]")],
            shelf: Literal["game", "player"] = "game",
            player: Player = None,
            save_to_library: Annotated[str | None, Field(description="also save into the local library under this path")] = None,
        ) -> Any:
            """Export one record of the in-game blueprint library as an exchange string (plus summary)."""
            res = await self._snip("bp_library_export", dict(path=path, shelf=shelf, player=player))
            try:
                res["summary"] = bp.summarize(bp.decode(res["blueprint_string"]))
            except bp.BlueprintError:
                pass
            if save_to_library:
                res["saved"] = self.library.save(save_to_library, res["blueprint_string"], overwrite=True)
            return res

        @T(title="Player's held blueprint")
        async def player_blueprint(player: Player = None) -> Any:
            """Export the blueprint/book/planner a player currently holds in the cursor (item or library record)."""
            res = await self._snip("bp_player", dict(player=player))
            try:
                res["summary"] = bp.summarize(bp.decode(res["blueprint_string"]))
            except bp.BlueprintError:
                pass
            return res

        @T(write=True, title="Give blueprint to player")
        async def give_blueprint_to_player(
            blueprint_string: Annotated[str | None, Field(description="blueprint exchange string")] = None,
            library_path: Annotated[str | None, Field(description="or: local library path")] = None,
            player: Player = None,
            to_inventory: Annotated[bool, Field(description="put it in the main inventory instead of the cursor")] = False,
        ) -> Any:
            """Put a blueprint into a player's cursor (or inventory). The player can then place it or press 'Add to library' - the only way to add to a personal library."""
            s = self._resolve_bp(blueprint_string, library_path)
            async with self._need_game().text_args(s) as frag:
                args = dict(frag, player=player, give=True, to_inventory=to_inventory)
                return await self._snip("bp_player", args)

        # ================================================= local library
        @T(title="Local library: list")
        def library_list(
            query: Annotated[str | None, Field(description="match path, label, description, entity names or recipes (incl. inside books)")] = None,
            folder: Annotated[str | None, Field(description="restrict to a subfolder")] = None,
            limit: Annotated[int, Field(description="max entries returned")] = 200,
        ) -> Any:
            """List blueprints stored in the local file library (FACTORIO_MCP_LIBRARY, default ~/.factorio-mcp/blueprints)."""
            return {"root": str(self.library.root), "entries": self.library.list(query, folder, limit=limit)}

        @T(title="Local library: get")
        def library_get(
            path: Annotated[str, Field(description="path from library_list")],
            format: Annotated[Literal["string", "summary", "both"], Field(description="what to return")] = "both",
        ) -> Any:
            """Read a blueprint from the local library."""
            s = self.library.get(path)
            out: dict[str, Any] = {"path": path}
            if format in ("string", "both"):
                out["blueprint_string"] = s
            if format in ("summary", "both"):
                out["summary"] = bp.summarize(bp.decode(s))
            return out

        @T(title="Local library: save", read_only_hint=False, destructive_hint=True)
        def library_save(
            path: Annotated[str, Field(description="e.g. 'smelting/steel-furnace-array'")],
            blueprint_string: Annotated[str, Field(description="blueprint exchange string")],
            overwrite: Annotated[bool, Field(description="replace if path already exists")] = False,
        ) -> Any:
            """Save a blueprint string into the local library (folders are created as needed)."""
            return self.library.save(path, blueprint_string, overwrite)

        @T(title="Local library: delete", read_only_hint=False, destructive_hint=True)
        def library_delete(path: Annotated[str, Field(description="path in the local library to delete")]) -> Any:
            """Delete a blueprint from the local library."""
            self.library.delete(path)
            return {"deleted": path}

        # ============================================================ mods
        @T(title="Mods and interfaces")
        async def list_mods(
            include_settings: Annotated[bool, Field(description="include runtime-global and startup mod settings")] = False,
            mod: Annotated[str | None, Field(description="only settings whose name contains this")] = None,
            settings_limit: Annotated[int, Field(description="max settings per section when include_settings=true")] = 200,
        ) -> Any:
            """Active mods with versions, every remote interface with its function names (callable via call_remote_interface), optionally mod settings."""
            code = """
local r = { mods = script.active_mods, interfaces = {} }
for name, fns in pairs(remote.interfaces) do
  local l = {}
  for fn, _ in pairs(fns) do l[#l + 1] = fn end
  table.sort(l)
  r.interfaces[name] = MCP.arr(l)
end
if args.include_settings then
  local lim = args.settings_limit or 200
  local function grab(src)
    local out, n = {}, 0
    for k, v in pairs(src) do
      if not args.mod or k:find(args.mod, 1, true) then
        n = n + 1
        if n <= lim then out[k] = MCP.S(v.value) end
      end
    end
    if n > lim then out["__truncated__"] = (n - lim) .. " more settings omitted" end
    return out
  end
  r.settings = { startup = grab(settings.startup), global = grab(settings.global) }
end
return r"""
            return await self._need_game().run(code, {"include_settings": include_settings, "mod": mod, "settings_limit": settings_limit})

        @T(write=True, title="Call remote interface")
        async def call_remote_interface(
            interface: Annotated[str, Field(description="remote interface name (see list_mods)")],
            function: Annotated[str, Field(description="function name on that interface")],
            arguments: Annotated[list[Any] | None, Field(description="positional arguments (JSON values)")] = None,
        ) -> Any:
            """Call a mod's remote interface function: remote.call(interface, function, ...). This is the official cross-mod API (e.g. helmod_interface.get_models). May modify game state depending on the function."""
            code = """
local fns = remote.interfaces[args.interface]
if not fns then MCP.err("no remote interface " .. args.interface) end
if not fns[args["function"]] then MCP.err("interface " .. args.interface .. " has no function " .. args["function"]) end
local a = args.arguments or {}
local vals = table.pack(remote.call(args.interface, args["function"], table.unpack(a, 1, args.n or #a)))
if vals.n <= 1 then return { result = vals[1] } end
local out = {}
for i = 1, vals.n do out[i] = vals[i] end
return { result = vals[1], results = out }"""
            arguments = arguments or []
            return await self._need_game().run(code, {"interface": interface, "function": function, "arguments": arguments, "n": len(arguments)})

        @T(title="Read mod storage")
        async def read_mod_storage(
            mod: Annotated[str, Field(description="mod name, e.g. helmod, or 'level' for the scenario")],
            path: Annotated[list[str | int] | None, Field(description="keys to descend into storage, e.g. ['models', 'model_2']")] = None,
            depth: Annotated[int, Field(description="serialization depth below the path")] = 3,
            keys_only: Annotated[bool, Field(description="only list the keys (with value types) at the path")] = False,
            max_entries: Annotated[int, Field(description="max keys/items per table when serializing")] = 200,
        ) -> Any:
            """Read any mod's persistent `storage` table (runs inside that mod's Lua state). Use keys_only first to explore big tables."""
            code = """
local cur = storage
for _, k in ipairs(args.path or {}) do
  if type(cur) ~= "table" then MCP.err("cannot descend into a " .. type(cur)) end
  local nxt = cur[k]
  if nxt == nil and type(k) == "string" and tonumber(k) then nxt = cur[tonumber(k)] end
  cur = nxt
  if cur == nil then MCP.err("no key " .. tostring(k)) end
end
if args.keys_only and type(cur) == "table" then
  local keys, n = {}, 0
  local cap = args.max_entries or 200
  for k, v in pairs(cur) do
    n = n + 1
    if n <= cap then
      local d = type(v)
      if d == "table" then d = "table(" .. table_size(v) .. ")" end
      keys[tostring(k)] = d
    end
  end
  return { count = n, truncated = n > cap or nil, keys = keys }
end
return { value = MCP.S(cur, args.depth or 3, nil, args.max_entries or 200) }"""
            return await self._need_game().run(code, {"path": path or [], "depth": depth, "keys_only": keys_only, "max_entries": max_entries}, mod=mod)

        # ======================================================= control
        @T(write=True, title="Print to game chat")
        async def game_print(
            message: Annotated[str, Field(description="text to print in game chat")],
            player: Annotated[str | int | None, Field(description="only show to this player (default: everyone)")] = None,
            color: Annotated[dict[str, float] | None, Field(description="{r, g, b} 0-1")] = None,
        ) -> Any:
            """Show a message in the in-game chat/console (e.g. to tell players what the assistant is doing)."""
            code = """
local c = args.color
if args.player ~= nil then
  local p = MCP.player(args)
  p.print(args.message, { color = c })
else
  game.print(args.message, { color = c })
end
return { printed = true }"""
            return await self._need_game().run(code, {"message": message, "player": player, "color": color})

        @T(write=True, title="Research queue")
        async def research_queue(
            action: Annotated[Literal["add", "cancel_current", "clear_queue"], Field(description="operation")],
            technology: Annotated[str | None, Field(description="technology to add (prerequisites are queued by the game when possible)")] = None,
            force: Force = None,
        ) -> Any:
            """Add a technology to the research queue, cancel the current research, or clear the queue (the current research is kept)."""
            code = """
local f = MCP.force(args)
if args.action == "add" then
  local t = f.technologies[args.technology or ""]
  if not t then MCP.err("unknown technology " .. tostring(args.technology)) end
  if t.researched then MCP.err(t.name .. " is already researched") end
  local ok = f.add_research(t)
  if not ok then MCP.err("could not queue " .. t.name .. " (disabled, missing prerequisites with queue off, or queue full)") end
elseif args.action == "cancel_current" then
  f.cancel_current_research()
elseif args.action == "clear_queue" then
  -- assigning {} would also cancel the current research; keep it
  local cur = f.current_research
  f.research_queue = cur and { cur } or {}
end
local q = {}
for _, t in pairs(f.research_queue or {}) do q[#q + 1] = t.name end
return { current_research = f.current_research and f.current_research.name, queue = MCP.arr(q) }"""
            return await self._need_game().run(code, {"action": action, "technology": technology, "force": force})

        @T(write=True, title="Mark for deconstruction")
        async def deconstruct_area(
            surface: Surface = None,
            position: Annotated[dict[str, float] | None, Field(description="center {x, y} (required if area is omitted)")] = None,
            radius: Radius = None,
            area: Area = None,
            force: Force = None,
            name: Annotated[str | list[str] | None, Field(description="only these entity names")] = None,
            type: Annotated[str | list[str] | None, Field(description="only these entity types (e.g. tree)")] = None,
            cancel: Annotated[bool, Field(description="cancel deconstruction orders instead")] = False,
        ) -> Any:
            """Order (or cancel) deconstruction of entities in an explicit area (or position+radius); construction robots do the work. With name/type only matching entities are marked."""
            if area is None and (position is None or radius is None):
                raise ToolError("explicit area or position+radius is required for deconstruct_area")
            code = """
local s = MCP.surface(args)
local f = MCP.force(args)
local area = MCP.area(args, nil)
if not area then MCP.err("area or position+radius required") end
local n, ghosts_removed = 0, 0
if args.name or args.type then
  for _, e in pairs(s.find_entities_filtered({ area = area, name = args.name, type = args.type })) do
    local is_ghost = (e.type == "entity-ghost" or e.type == "tile-ghost")
    if args.cancel then
      local was = e.to_be_deconstructed()
      e.cancel_deconstruction(f)
      if e.valid and was and not e.to_be_deconstructed() then n = n + 1 end
    else
      if e.order_deconstruction(f) then
        n = n + 1
        if is_ghost then ghosts_removed = ghosts_removed + 1 end
      end
    end
  end
else
  local before = s.count_entities_filtered({ area = area, to_be_deconstructed = true })
  local g_before = s.count_entities_filtered({ area = area, type = { "entity-ghost", "tile-ghost" }, force = f })
  if args.cancel then s.cancel_deconstruct_area({ area = area, force = f }) else s.deconstruct_area({ area = area, force = f }) end
  local after = s.count_entities_filtered({ area = area, to_be_deconstructed = true })
  local g_after = s.count_entities_filtered({ area = area, type = { "entity-ghost", "tile-ghost" }, force = f })
  ghosts_removed = math.max(0, g_before - g_after)
  n = math.abs(after - before) + ghosts_removed
end
return { surface = s.name, affected = n, ghosts_removed = (ghosts_removed > 0) and ghosts_removed or nil, cancelled = args.cancel or nil }"""
            return await self._need_game().run(code, dict(surface=surface, position=position, radius=radius, area=area,
                                                          force=force, name=name, type=type, cancel=cancel))

        @T(write=True, title="Mark for upgrade")
        async def upgrade_area(
            surface: Surface = None,
            position: Annotated[dict[str, float] | None, Field(description="center {x, y} (required if area is omitted)")] = None,
            radius: Radius = None,
            area: Area = None,
            force: Force = None,
            from_name: Annotated[str | None, Field(description="entity prototype to upgrade (omit with cancel=true to cancel all upgrades)")] = None,
            to_name: Annotated[str | None, Field(description="target entity prototype (e.g. fast-transport-belt)")] = None,
            to_quality: Annotated[str | None, Field(description="target quality name (default: keep current quality)")] = None,
            cancel: Annotated[bool, Field(description="cancel upgrade orders in the area instead")] = False,
        ) -> Any:
            """Order (or cancel) upgrades of entities in an area; construction robots perform the upgrade."""
            if area is None and (position is None or radius is None):
                raise ToolError("explicit area or position+radius is required for upgrade_area")
            if not cancel and not to_name and not to_quality:
                raise ToolError("give to_name and/or to_quality (or cancel=true)")
            code = """
local s = MCP.surface(args)
local f = MCP.force(args)
local area = MCP.area(args, nil)
local n = 0
if args.cancel then
  local flt = { area = area, force = f, to_be_upgraded = true }
  if args.from_name then flt.name = args.from_name end
  for _, e in pairs(s.find_entities_filtered(flt)) do
    if e.cancel_upgrade(f) then n = n + 1 end
  end
  return { surface = s.name, affected = n, cancelled = true }
end
if args.to_name and not prototypes.entity[args.to_name] then MCP.err("unknown target entity " .. args.to_name) end
local flt = { area = area, force = f }
if args.from_name then flt.name = args.from_name end
for _, e in pairs(s.find_entities_filtered(flt)) do
  local target = { name = args.to_name or e.name, quality = args.to_quality or (e.quality and e.quality.name) or "normal" }
  local ok, done = pcall(function() return e.order_upgrade({ force = f, target = target }) end)
  if ok and done then n = n + 1 end
end
return { surface = s.name, affected = n, target = { name = args.to_name, quality = args.to_quality } }"""
            return await self._need_game().run(code, dict(
                surface=surface, position=position, radius=radius, area=area, force=force,
                from_name=from_name, to_name=to_name, to_quality=to_quality, cancel=cancel,
            ))

        @T(title="Screenshot (rendering client only)")
        async def take_screenshot(
            player: Annotated[str | int | None, Field(description="player whose game renders it - must be the local player of a Factorio client on this machine")] = None,
            surface: Surface = None,
            x: Annotated[float | None, Field(description="center x coordinate (default: player position)")] = None,
            y: Annotated[float | None, Field(description="center y coordinate (default: player position)")] = None,
            zoom: Annotated[float, Field(description="map zoom (1 = normal, 0.25 = far out)")] = 0.5,
            width: Annotated[int, Field(description="image width in pixels (max 4096 recommended)")] = 1280,
            height: Annotated[int, Field(description="image height in pixels (max 4096 recommended)")] = 720,
            show_entity_info: Annotated[bool, Field(description="alt-mode overlay (recipes, directions)")] = True,
            daytime: Annotated[float | None, Field(description="override daytime (0 = noon)")] = 0.0,
            wait_seconds: Annotated[float, Field(description="max seconds to wait for the image file")] = 10.0,
        ) -> Any:
            """Render a screenshot and return it as an image. Only works when the game is rendered by a Factorio client running on the same machine as this MCP server (e.g. you host the game from your client); headless servers cannot render. Reads FACTORIO_SCRIPT_OUTPUT (default: the OS user-data script-output folder)."""
            rel = f"factorio-mcp/shot-{uuid.uuid4().hex[:10]}.png"
            code = """
local p = MCP.player(args)
if not p.connected then MCP.err("player " .. p.name .. " is not connected") end
local pos = (args.x ~= nil and args.y ~= nil) and { x = args.x, y = args.y } or nil
game.take_screenshot({ player = p, by_player = p, surface = args.surface and MCP.surface(args) or nil, position = pos,
  resolution = { args.width, args.height }, zoom = args.zoom, path = args.path, show_entity_info = args.show_entity_info,
  daytime = args.daytime, hide_clouds = true, force_render = true })
return { requested = args.path, player = p.name }"""
            await self._need_game().run(code, dict(player=player, surface=surface, x=x, y=y, zoom=zoom, width=width, height=height,
                                                   show_entity_info=show_entity_info, daytime=daytime, path=rel))
            target = default_script_output() / rel
            deadline = time.monotonic() + wait_seconds
            last = -1
            while time.monotonic() < deadline:
                if target.exists():
                    size = target.stat().st_size
                    if size > 0 and size == last:  # finished writing
                        data = target.read_bytes()
                        try:
                            target.unlink()
                        except OSError:
                            pass
                        return Image(data=data, format="png")
                    last = size
                await asyncio.sleep(0.3)
            raise ToolError(f"screenshot did not appear at {target} within {wait_seconds}s. It only works when a Factorio client on this machine "
                            "renders the game (not a headless server); set FACTORIO_SCRIPT_OUTPUT if the user-data folder is elsewhere.")

        # ========================================================== helmod
        H = "helmod"

        @T(title="Helmod: list models")
        async def helmod_list_models(owner: Annotated[str | None, Field(description="only models of this owner")] = None) -> Any:
            """List Helmod production models: id, owner, time unit, top-level recipes/blocks, final products & raw inputs with rates, power, building count."""
            return await self._snip("helmod_models", dict(owner=owner), mod=H)

        @T(title="Helmod: model details")
        async def helmod_get_model(
            model_id: Annotated[str, Field(description="e.g. 'model_2' (from helmod_list_models)")],
            block_id: Annotated[str | None, Field(description="start at this block instead of the root")] = None,
            depth: Annotated[int, Field(description="nested block expansion depth")] = 8,
            with_flows: Annotated[bool, Field(description="per-recipe product/ingredient rates (quality & temperature aware)")] = True,
        ) -> Any:
            """Full Helmod model tree: blocks, recipes, machines (count, modules, beacons), per-recipe rates, power, pollution, building totals."""
            return await self._snip("helmod_model", dict(model_id=model_id, block_id=block_id, depth=depth, with_flows=with_flows), mod=H)

        Time = Annotated[Literal["second", "minute", "hour"] | None, Field(description="time unit for all rates of the model")]

        @T(write=True, title="Helmod: create model")
        async def helmod_create_model(
            recipes: Annotated[list[str] | None, Field(description="recipes to add to the root block, first one = main product line")] = None,
            objective_product: Annotated[str | None, Field(description="product to set a production target for")] = None,
            objective_amount: Annotated[float | None, Field(description="target amount per time unit")] = None,
            time: Time = None,
            player: Annotated[str | int | None, Field(description="owner (default: first connected player, else 'admin')")] = None,
        ) -> Any:
            """Create a new Helmod production model (shows up in the owner's Helmod GUI) and compute it."""
            objective = {"product": objective_product, "amount": objective_amount} if objective_product and objective_amount is not None else None
            return await self._snip("helmod_edit", dict(action="create_model", recipes=recipes, objective=objective, time=time, player=player), mod=H)

        @T(write=True, title="Helmod: add recipe")
        async def helmod_add_recipe(
            model_id: Annotated[str, Field(description="Helmod model id, e.g. 'model_2'")],
            recipe: Annotated[str, Field(description="recipe name (or resource/fluid/energy name for other recipe types)")],
            recipe_type: Annotated[Literal["recipe", "resource", "fluid", "energy", "technology", "rocket", "boiler", "agricultural", "spoiling", "orbit", "recipe-burnt"], Field(description="'resource' = mining (name = resource entity), 'fluid' = offshore pump")] = "recipe",
            recipe_quality: Annotated[str | None, Field(description="recipe quality in Space Age (e.g. 'rare', 'legendary')")] = None,
            block_id: Annotated[str | None, Field(description="target block (default root)")] = None,
            new_block: Annotated[bool, Field(description="wrap the recipe in a new sub-block")] = False,
            factory: Annotated[str | None, Field(description="machine to use")] = None,
            factory_quality: Annotated[str | None, Field(description="machine quality")] = None,
            modules: Annotated[list[dict[str, Any]] | None, Field(description="[{name, count, quality?}] machine modules")] = None,
            player: Player = None,
        ) -> Any:
            """Add a recipe to a Helmod model block and recompute."""
            return await self._snip("helmod_edit", dict(
                action="add_recipe", model_id=model_id, recipe=recipe, recipe_type=recipe_type,
                recipe_quality=recipe_quality, block_id=block_id, new_block=new_block,
                factory=factory, factory_quality=factory_quality, modules=modules, player=player,
            ), mod=H)

        @T(write=True, title="Helmod: set objective")
        async def helmod_set_objective(
            model_id: Annotated[str, Field(description="Helmod model id")],
            product: Annotated[str, Field(description="product (or ingredient for by-ingredient blocks) name or Helmod key")],
            amount: Annotated[float | None, Field(description="target per model time unit; null clears the objective")],
            block_id: Annotated[str | None, Field(description="target block (default root)")] = None,
            player: Player = None,
        ) -> Any:
            """Set (or clear) a production target on a Helmod block and recompute."""
            return await self._snip("helmod_edit", dict(action="set_objective", model_id=model_id, product=product, amount=amount, block_id=block_id, player=player), mod=H)

        @T(write=True, title="Helmod: configure recipe")
        async def helmod_configure_recipe(
            model_id: Annotated[str, Field(description="Helmod model id")],
            recipe_id: Annotated[str, Field(description="recipe child id, e.g. 'R3', or 'all' = every recipe in the block (recursively) that the machine can craft; modules are only applied where allowed")],
            block_id: Annotated[str | None, Field(description="target block (default root / auto-search)")] = None,
            factory: Annotated[str | None, Field(description="machine prototype")] = None,
            factory_quality: Annotated[str | None, Field(description="machine quality (e.g. 'epic', 'legendary')")] = None,
            fuel: Annotated[str | None, Field(description="fuel item for burner machines")] = None,
            fuel_quality: Annotated[str | None, Field(description="fuel quality")] = None,
            modules: Annotated[list[dict[str, Any]] | None, Field(description="[{name, count, quality?}] machine modules ([] clears)")] = None,
            machine_count: Annotated[float | None, Field(description="force a fixed machine count (0 = automatic)")] = None,
            machine_limit: Annotated[float | None, Field(description="limit machine count (0 = none)")] = None,
            beacon: Annotated[str | None, Field(description="add a beacon line of this prototype")] = None,
            beacon_quality: Annotated[str | None, Field(description="beacon quality")] = None,
            beacon_modules: Annotated[list[dict[str, Any]] | None, Field(description="[{name, count, quality?}] modules per beacon")] = None,
            beacon_combo: Annotated[float, Field(description="beacons affecting each machine")] = 1,
            beacon_per_factory: Annotated[float, Field(description="beacons built per machine")] = 0.125,
            clear_beacons: Annotated[bool, Field(description="remove existing beacons before adding")] = False,
            player: Player = None,
        ) -> Any:
            """Change a Helmod recipe's machine, quality, modules, fuel, machine count/limit and beacons; recompute. Use recipe_id='all' to switch every compatible recipe (using Helmod's allowed machines) in one call."""
            if (beacon or clear_beacons) and recipe_id == "all":
                raise ToolError("beacons can only be configured per recipe (not with recipe_id='all')")
            res = None
            if any(v is not None for v in (factory, factory_quality, fuel, fuel_quality, modules, machine_count, machine_limit)):
                res = await self._snip("helmod_edit", dict(
                    action="set_factory", model_id=model_id, recipe_id=recipe_id, block_id=block_id,
                    factory=factory, factory_quality=factory_quality, fuel=fuel, fuel_quality=fuel_quality,
                    modules=modules, machine_count=machine_count, machine_limit=machine_limit, player=player,
                ), mod=H)
            if beacon or clear_beacons:
                res = await self._snip("helmod_edit", dict(
                    action="set_beacon", model_id=model_id, recipe_id=recipe_id, block_id=block_id,
                    beacon=beacon, quality=beacon_quality, modules=beacon_modules, combo=beacon_combo,
                    per_factory=beacon_per_factory, clear=clear_beacons, player=player,
                ), mod=H)
            if res is None:
                raise ToolError("nothing to change: give factory/factory_quality/modules/fuel/machine_count/machine_limit/beacon/clear_beacons")
            return res

        @T(write=True, title="Helmod: auto-complete chain")
        async def helmod_build_chain(
            model_id: Annotated[str, Field(description="Helmod model id")],
            block_id: Annotated[str | None, Field(description="target block (default root)")] = None,
            exclude: Annotated[list[str] | None, Field(description="items to keep as external inputs, e.g. ['iron-plate','copper-plate']")] = None,
            prefer: Annotated[dict[str, str] | None, Field(description="item -> recipe overrides, e.g. {'petroleum-gas': 'advanced-oil-processing'}")] = None,
            factories: Annotated[dict[str, str] | None, Field(description="recipe -> machine overrides")] = None,
            include_mining: Annotated[bool, Field(description="also add mining/offshore-pumping recipes for raw resources")] = False,
            planet: Annotated[str | None, Field(description="planet whose natural resources count as raw (default nauvis; e.g. vulcanus makes sulfuric acid / tungsten raw)")] = None,
            craft: Annotated[list[str] | None, Field(description="items to craft even if they are a raw resource on the planet")] = None,
            max_steps: Annotated[int, Field(description="max recipes to auto-add")] = 30,
            solver: Annotated[bool | None, Field(description="switch the block to Helmod's matrix (simplex) solver - order independent, handles by-products/loops")] = None,
            force: Force = None,
            player: Player = None,
        ) -> Any:
            """Like clicking every missing ingredient in Helmod: repeatedly add producer recipes for the block's ingredients until only raw resources / excluded items remain, then order the recipes so Helmod's solver links them. Returns what was added."""
            return await self._snip("helmod_edit", dict(
                action="build_chain", model_id=model_id, block_id=block_id, exclude=exclude, prefer=prefer,
                factories=factories, include_mining=include_mining, max_steps=max_steps, solver=solver,
                planet=planet, craft=craft, force=force, player=player,
            ), mod=H)

        @T(write=True, title="Helmod: modify model")
        async def helmod_modify(
            model_id: Annotated[str, Field(description="Helmod model id")],
            action: Annotated[Literal["set_time", "remove_child", "remove_model", "set_block_option", "reorder", "recompute"], Field(description="operation ('reorder' = topological sort for Helmod's solver)")],
            time: Time = None,
            block_id: Annotated[str | None, Field(description="target block (default root)")] = None,
            child_id: Annotated[str | None, Field(description="recipe/block id for remove_child")] = None,
            option: Annotated[Literal["by_product", "by_factory", "by_limit", "unlinked", "solver"] | None, Field(description="block option for set_block_option ('solver' = matrix solver)")] = None,
            value: Annotated[bool | None, Field(description="value for set_block_option")] = None,
            player: Player = None,
        ) -> Any:
            """Other Helmod edits: change time unit, remove a recipe/block, delete a model, toggle block options (compute by product/ingredient, by factory, unlink, matrix solver), reorder recipes, recompute."""
            return await self._snip("helmod_edit", dict(action=action, model_id=model_id, time=time, block_id=block_id, child_id=child_id,
                                                         option=option, value=value, player=player), mod=H)

        @T(title="Helmod: export model")
        async def helmod_export_model(model_id: Annotated[str, Field(description="Helmod model id")]) -> Any:
            """Export a Helmod model as Helmod's own sharing string (same as its Download/Upload dialog)."""
            return await self._snip("helmod_edit", dict(action="export", model_id=model_id), mod=H)

        @T(write=True, title="Helmod: import model")
        async def helmod_import_model(
            helmod_string: Annotated[str, Field(description="Helmod export string (model or single block)")],
            player: Player = None,
        ) -> Any:
            """Import a Helmod sharing string (model or block) as a new model. Note: Helmod strings are Lua code executed inside Helmod - only import trusted strings."""
            async with self._need_game().text_args(helmod_string, mod=H) as frag:
                args = dict(frag, action="import", player=player)
                return await self._snip("helmod_edit", args, mod=H)


def default_script_output() -> Path:
    env = os.environ.get("FACTORIO_SCRIPT_OUTPUT")
    if env:
        return Path(env).expanduser()
    if sys.platform == "darwin":
        return Path.home() / "Library/Application Support/factorio/script-output"
    if sys.platform.startswith("win"):
        return Path(os.environ.get("APPDATA", Path.home())) / "Factorio" / "script-output"
    return Path.home() / ".factorio" / "script-output"


def _version() -> str:
    try:
        from importlib.metadata import version

        return version("factorio-mcp")
    except Exception:  # noqa: BLE001
        return "0"


def _truthy(v: str | None) -> bool:
    return (v or "").strip().lower() in ("1", "true", "yes", "on")


def build_arg_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="factorio-mcp", description="MCP server for Factorio (RCON + Lua; Helmod & blueprint tools)")
    p.add_argument("--host", default=os.environ.get("FACTORIO_RCON_HOST", "127.0.0.1"))
    p.add_argument("--port", type=int, default=int(os.environ.get("FACTORIO_RCON_PORT", "27015")))
    p.add_argument("--password", default=os.environ.get("FACTORIO_RCON_PASSWORD"),
                   help="RCON password (prefer the FACTORIO_RCON_PASSWORD env var)")
    p.add_argument("--read-only", action="store_true", default=_truthy(os.environ.get("FACTORIO_MCP_READ_ONLY")),
                   help="do not register tools that modify the game")
    p.add_argument("--library", default=os.environ.get("FACTORIO_MCP_LIBRARY"), help="local blueprint library folder")
    p.add_argument("--timeout", type=float, default=float(os.environ.get("FACTORIO_RCON_TIMEOUT", "30")))
    p.add_argument("--transport", choices=["stdio", "streamable-http", "sse"], default=os.environ.get("FACTORIO_MCP_TRANSPORT", "stdio"))
    p.add_argument("--http-host", default="127.0.0.1")
    p.add_argument("--http-port", type=int, default=8765)
    return p


def main(argv: list[str] | None = None) -> None:
    a = build_arg_parser().parse_args(argv)
    server = FactorioMCP(host=a.host, port=a.port, password=a.password, read_only=a.read_only,
                         library_root=a.library, timeout=a.timeout)
    if a.transport == "stdio":
        server.run("stdio")
    else:
        server.run(a.transport, host=a.http_host, port=a.http_port)
