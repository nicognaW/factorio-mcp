"""Offline Factorio blueprint string tooling (no game connection required).

Blueprint exchange strings are ``"0" + base64(zlib(json))``.  This module can
decode/encode them, summarize their contents, build new blueprints from a
simple entity list, and apply basic transforms.
"""

from __future__ import annotations

import base64
import json
import math
import zlib
from collections import Counter
from typing import Any, Iterable

# Factorio 2.x uses 16-way directions.  The 4 cardinal ones are what most
# blueprints use.
DIRECTIONS = {
    "north": 0, "n": 0, "up": 0,
    "northeast": 2, "ne": 2,
    "east": 4, "e": 4, "right": 4,
    "southeast": 6, "se": 6,
    "south": 8, "s": 8, "down": 8,
    "southwest": 10, "sw": 10,
    "west": 12, "w": 12, "left": 12,
    "northwest": 14, "nw": 14,
}
DIRECTION_NAMES = {v: k for k, v in DIRECTIONS.items() if len(k) > 2}

BLUEPRINT_KINDS = ("blueprint", "blueprint_book", "deconstruction_planner", "upgrade_planner")

# Tile footprint (width, height) of common vanilla / Space Age entities, used
# only when converting top-left tile coordinates to entity centers offline.
# When a game connection is available the server asks the game instead.
ENTITY_SIZES: dict[str, tuple[int, int]] = {
    **{n: (1, 1) for n in [
        "transport-belt", "fast-transport-belt", "express-transport-belt", "turbo-transport-belt",
        "underground-belt", "fast-underground-belt", "express-underground-belt", "turbo-underground-belt",
        "inserter", "burner-inserter", "fast-inserter", "long-handed-inserter", "bulk-inserter",
        "stack-inserter", "small-electric-pole", "medium-electric-pole", "wooden-chest", "iron-chest",
        "steel-chest", "passive-provider-chest", "active-provider-chest", "storage-chest", "buffer-chest",
        "requester-chest", "pipe", "pipe-to-ground", "stone-wall", "small-lamp", "constant-combinator",
        "programmable-speaker", "land-mine", "heat-pipe", "linked-chest", "display-panel",
        "rail-signal", "rail-chain-signal", "lightning-rod", "gate",
    ]},
    **{n: (1, 2) for n in [
        "pump", "offshore-pump", "arithmetic-combinator", "decider-combinator", "selector-combinator",
    ]},
    **{n: (2, 2) for n in [
        "stone-furnace", "steel-furnace", "big-electric-pole", "substation", "accumulator",
        "burner-mining-drill", "train-stop", "gun-turret", "laser-turret", "power-switch",
        "lightning-collector",
    ]},
    **{n: (3, 3) for n in [
        "assembling-machine-1", "assembling-machine-2", "assembling-machine-3", "electric-furnace",
        "electric-mining-drill", "solar-panel", "lab", "beacon", "chemical-plant", "storage-tank",
        "radar", "centrifuge", "pumpjack", "artillery-turret", "biochamber", "agricultural-tower",
        "heating-tower", "asteroid-collector", "rocket-turret", "tesla-turret",
    ]},
    **{n: (4, 4) for n in ["roboport", "electromagnetic-plant", "cargo-bay"]},
    **{n: (5, 5) for n in [
        "oil-refinery", "foundry", "nuclear-reactor", "cryogenic-plant", "big-mining-drill",
        "captive-biter-spawner",
    ]},
    "steam-engine": (3, 5),
    "steam-turbine": (3, 5),
    "fusion-generator": (3, 5),
    "boiler": (3, 2),
    "heat-exchanger": (3, 2),
    "flamethrower-turret": (2, 3),
    "crusher": (2, 3),
    "recycler": (2, 4),
    "thruster": (4, 5),
    "fusion-reactor": (6, 6),
    "railgun-turret": (7, 7),
    "space-platform-hub": (8, 8),
    "rocket-silo": (9, 9),
}


class BlueprintError(ValueError):
    pass


# --------------------------------------------------------------------- codec
def decode(bp_string: str) -> dict[str, Any]:
    """Decode a blueprint exchange string into its JSON object."""
    s = "".join(bp_string.split())  # tolerate wrapped/pasted strings
    if not s:
        raise BlueprintError("empty blueprint string")
    if s.startswith("{"):
        return json.loads(s)
    if s[0] != "0":
        raise BlueprintError(f"unsupported blueprint string version byte {s[0]!r} (expected '0')")
    try:
        raw = base64.b64decode(s[1:] + "=" * (-len(s[1:]) % 4))
        return json.loads(zlib.decompress(raw).decode("utf-8"))
    except Exception as e:  # noqa: BLE001
        raise BlueprintError(f"invalid blueprint string: {e}") from e


def encode(obj: dict[str, Any] | str) -> str:
    """Encode a blueprint JSON object (or JSON text) into an exchange string."""
    if isinstance(obj, str):
        obj = json.loads(obj)
    raw = json.dumps(obj, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    return "0" + base64.b64encode(zlib.compress(raw, 9)).decode("ascii")


def version_to_int(version: str) -> int:
    """'2.1.28' -> Factorio's packed 64-bit version number."""
    parts = [int(p) for p in version.split(".")] + [0, 0, 0, 0]
    major, minor, patch, build = parts[:4]
    return (major << 48) | (minor << 32) | (patch << 16) | build


def int_to_version(v: int) -> str:
    return f"{(v >> 48) & 0xFFFF}.{(v >> 32) & 0xFFFF}.{(v >> 16) & 0xFFFF}"


DEFAULT_VERSION = version_to_int("2.0.0")


def kind_of(obj: dict[str, Any]) -> str:
    for k in BLUEPRINT_KINDS:
        if k in obj:
            return k
    raise BlueprintError(f"not a blueprint object (keys: {list(obj)[:5]})")


# ------------------------------------------------------------------ analysis
def _signal_name(sig: dict[str, Any] | None) -> str | None:
    if not sig:
        return None
    t = sig.get("type", "item")
    q = sig.get("quality")
    name = sig.get("name")
    base = name if t in ("item", None) else f"{t}:{name}"
    return f"{base}@{q}" if q and q != "normal" else base


def entity_size(name: str, sizes: dict[str, tuple[int, int]] | None = None) -> tuple[int, int]:
    if sizes and name in sizes:
        return tuple(sizes[name])  # type: ignore[return-value]
    return ENTITY_SIZES.get(name, (1, 1))


def _module_items(entity: dict[str, Any]) -> Counter:
    """Items requested by an entity (modules, fuel...) for 1.1 and 2.x formats."""
    c: Counter = Counter()
    items = entity.get("items")
    if isinstance(items, dict):  # 1.1: {"speed-module": 2}
        for k, v in items.items():
            c[k] += int(v)
    elif isinstance(items, list):  # 2.x: [{"id": {"name": ..}, "items": {"in_inventory": [...]}}]
        for req in items:
            ident = req.get("id", {})
            name = ident.get("name")
            q = ident.get("quality")
            key = f"{name}@{q}" if q and q != "normal" else name
            inv = req.get("items", {})
            n = sum(len(v) for v in inv.values() if isinstance(v, list)) or 1
            c[key] += n
    return c


def bounding_box(entities: list[dict[str, Any]], tiles: list[dict[str, Any]] | None = None,
                 sizes: dict[str, tuple[int, int]] | None = None) -> dict[str, float] | None:
    xs0, ys0, xs1, ys1 = [], [], [], []
    for e in entities:
        w, h = entity_size(e["name"], sizes)
        d = e.get("direction", 0)
        if d in (4, 12):
            w, h = h, w
        x, y = e["position"]["x"], e["position"]["y"]
        xs0.append(x - w / 2); xs1.append(x + w / 2)
        ys0.append(y - h / 2); ys1.append(y + h / 2)
    for t in tiles or []:
        x, y = t["position"]["x"], t["position"]["y"]
        xs0.append(x); xs1.append(x + 1); ys0.append(y); ys1.append(y + 1)
    if not xs0:
        return None
    l, t_, r, b = min(xs0), min(ys0), max(xs1), max(ys1)
    return {"left": l, "top": t_, "right": r, "bottom": b,
            "width": math.ceil(r - l - 1e-9), "height": math.ceil(b - t_ - 1e-9)}


def summarize(obj: dict[str, Any], *, max_depth: int = 6, _depth: int = 0) -> dict[str, Any]:
    """Human/LLM friendly summary of a blueprint / book / planner object."""
    kind = kind_of(obj)
    body = obj[kind]
    out: dict[str, Any] = {"type": kind}
    for k in ("label", "description"):
        if body.get(k):
            out[k] = body[k]
    if "version" in body:
        out["game_version"] = int_to_version(body["version"])
    if body.get("icons"):
        out["icons"] = [_signal_name(i.get("signal")) for i in body["icons"]]

    if kind == "blueprint":
        ents = body.get("entities") or []
        tiles = body.get("tiles") or []
        counts = Counter(e["name"] for e in ents)
        out["entity_count"] = len(ents)
        out["entities"] = dict(counts.most_common())
        if tiles:
            out["tiles"] = dict(Counter(t["name"] for t in tiles).most_common())
        bom: Counter = Counter()
        for e in ents:
            q = e.get("quality")
            bom[f"{e['name']}@{q}" if q and q != "normal" else e["name"]] += 1
            bom.update(_module_items(e))
        for t in tiles:
            bom[t["name"]] += 1
        out["bill_of_materials_approx"] = dict(bom.most_common())
        recipes = Counter(e["recipe"] for e in ents if e.get("recipe"))
        if recipes:
            out["recipes"] = dict(recipes.most_common())
        bb = bounding_box(ents, tiles)
        if bb:
            out["size"] = {"width": bb["width"], "height": bb["height"]}
        if body.get("schedules"):
            out["train_schedules"] = len(body["schedules"])
        if body.get("wires"):
            out["wires"] = len(body["wires"])
        for k in ("snap-to-grid", "absolute-snapping", "position-relative-to-grid"):
            if k in body:
                out[k] = body[k]
        if body.get("parameters"):
            out["parameters"] = len(body["parameters"])
    elif kind == "blueprint_book":
        out["active_index"] = body.get("active_index", 0)
        children = []
        for child in body.get("blueprints") or []:
            entry: dict[str, Any] = {"index": child.get("index")}
            try:
                if _depth < max_depth:
                    entry.update(summarize(child, max_depth=max_depth, _depth=_depth + 1))
                else:
                    ck = kind_of(child)
                    entry.update({"type": ck, "label": child[ck].get("label")})
            except BlueprintError:
                entry["type"] = "unknown"
            children.append(entry)
        out["count"] = len(children)
        out["contents"] = children
    elif kind == "deconstruction_planner":
        out["settings"] = body.get("settings", {})
    elif kind == "upgrade_planner":
        out["mappers"] = [
            {"from": m.get("from", {}).get("name"), "to": m.get("to", {}).get("name")}
            for m in body.get("settings", {}).get("mappers", [])
        ]
    return out


def iter_blueprints(obj: dict[str, Any], path: str = "") -> Iterable[tuple[str, dict[str, Any]]]:
    """Yield (path, object) for every blueprint inside a (nested) book."""
    kind = kind_of(obj)
    label = obj[kind].get("label") or ""
    here = f"{path}/{label}" if path else (label or kind)
    yield here, obj
    if kind == "blueprint_book":
        for child in obj[kind].get("blueprints") or []:
            yield from iter_blueprints(child, here)


def get_book_child(obj: dict[str, Any], indices: list[int]) -> dict[str, Any]:
    """Navigate into a blueprint book by a list of slot indices (0-based, as in JSON 'index')."""
    cur = obj
    for idx in indices:
        if kind_of(cur) != "blueprint_book":
            raise BlueprintError("path goes through a non-book object")
        children = cur["blueprint_book"].get("blueprints") or []
        match = [c for c in children if c.get("index") == idx]
        if not match:
            raise BlueprintError(f"no slot with index {idx} in book (have {[c.get('index') for c in children]})")
        cur = {k: v for k, v in match[0].items() if k != "index"}
    return cur


# ------------------------------------------------------------------ building
def _norm_direction(d: Any) -> int:
    if d is None:
        return 0
    if isinstance(d, str):
        key = d.strip().lower()
        if key not in DIRECTIONS:
            raise BlueprintError(f"unknown direction {d!r}")
        return DIRECTIONS[key]
    return int(d)


def make_signal(name: str) -> dict[str, Any]:
    """'iron-plate' -> item signal, 'fluid:water' / 'virtual:signal-A' -> typed signal."""
    if ":" in name:
        t, n = name.split(":", 1)
        return {"type": t, "name": n}
    return {"name": name}


def create_blueprint(
    entities: list[dict[str, Any]],
    *,
    label: str | None = None,
    description: str | None = None,
    icons: list[str] | None = None,
    tiles: list[dict[str, Any]] | None = None,
    position_mode: str = "center",
    sizes: dict[str, tuple[int, int]] | None = None,
    version: int = DEFAULT_VERSION,
    snap_to_grid: tuple[int, int] | None = None,
    absolute_snapping: bool = False,
) -> dict[str, Any]:
    """Build a blueprint JSON object from a compact entity list.

    Each entity: ``{"name": str, "x": num, "y": num, "direction"?: int|str,
    "recipe"?: str, "quality"?: str, ...extra blueprint fields}``.  ``position``
    may also be given as ``{"x":..,"y":..}``.  With ``position_mode="tile"``
    x/y are the top-left tile of the entity footprint and are converted to the
    entity center using known prototype sizes.
    """
    if position_mode not in ("center", "tile"):
        raise BlueprintError("position_mode must be 'center' or 'tile'")
    out_entities = []
    occupied: dict[tuple[int, int], str] = {}
    for i, raw in enumerate(entities, start=1):
        e = dict(raw)
        name = e.pop("name", None)
        if not name:
            raise BlueprintError(f"entity #{i} has no name")
        pos = e.pop("position", None)
        if pos is None:
            if "x" not in e or "y" not in e:
                raise BlueprintError(f"entity #{i} ({name}) has no position")
            pos = {"x": e.pop("x"), "y": e.pop("y")}
        x, y = float(pos["x"]), float(pos["y"])
        direction = _norm_direction(e.pop("direction", 0))
        w, h = entity_size(name, sizes)
        if direction in (4, 12):
            w, h = h, w
        if position_mode == "tile":
            x, y = x + w / 2, y + h / 2
        # collision check on tile footprint (best effort, helps LLM-made layouts)
        left, top = math.floor(x - w / 2 + 1e-6), math.floor(y - h / 2 + 1e-6)
        for tx in range(left, left + w):
            for ty in range(top, top + h):
                if (tx, ty) in occupied and not name.endswith("rail") and "rail" not in occupied[(tx, ty)]:
                    raise BlueprintError(
                        f"entity #{i} {name} at ({x},{y}) overlaps {occupied[(tx, ty)]} on tile ({tx},{ty})"
                    )
                occupied[(tx, ty)] = f"#{i} {name}"
        ent: dict[str, Any] = {"entity_number": i, "name": name, "position": {"x": x, "y": y}}
        if direction:
            ent["direction"] = direction
        ent.update(e)
        out_entities.append(ent)

    bp: dict[str, Any] = {"item": "blueprint", "version": version}
    if label:
        bp["label"] = label
    if description:
        bp["description"] = description
    if out_entities:
        bp["entities"] = out_entities
    if tiles:
        bp["tiles"] = [
            {"name": t["name"], "position": t.get("position") or {"x": int(t["x"]), "y": int(t["y"])}}
            for t in tiles
        ]
    if not out_entities and not tiles:
        raise BlueprintError("a blueprint needs at least one entity or tile")
    if icons:
        bp["icons"] = [{"signal": make_signal(n), "index": k} for k, n in enumerate(icons[:4], start=1)]
    else:
        common = Counter(e["name"] for e in out_entities).most_common(1) or [(bp["tiles"][0]["name"], 1)]
        bp["icons"] = [{"signal": {"name": common[0][0]}, "index": 1}]
    if snap_to_grid:
        bp["snap-to-grid"] = {"x": int(snap_to_grid[0]), "y": int(snap_to_grid[1])}
        if absolute_snapping:
            bp["absolute-snapping"] = True
    return {"blueprint": bp}


def create_book(children: list[dict[str, Any]], *, label: str | None = None,
                description: str | None = None, version: int = DEFAULT_VERSION) -> dict[str, Any]:
    """Wrap blueprint objects (decoded JSON) into a blueprint book."""
    slots = []
    for i, child in enumerate(children):
        kind_of(child)
        slot = dict(child)
        slot["index"] = i
        slots.append(slot)
    book: dict[str, Any] = {"item": "blueprint-book", "blueprints": slots, "active_index": 0, "version": version}
    if label:
        book["label"] = label
    if description:
        book["description"] = description
    return {"blueprint_book": book}


# ---------------------------------------------------------------- transforms
def _rotate_dir(d: int, quarter_turns: int) -> int:
    return (d + 4 * quarter_turns) % 16


def transform(obj: dict[str, Any], *, rotate: int = 0, flip_x: bool = False, flip_y: bool = False,
              offset: tuple[float, float] = (0, 0), sizes: dict[str, tuple[int, int]] | None = None) -> dict[str, Any]:
    """Rotate (clockwise quarter turns), mirror and/or translate a blueprint's entities and tiles.

    Mirroring only flips positions and directions; asymmetric entities (e.g.
    oil refineries, chemical plants) also get Factorio's "mirror" flag.
    """
    obj = json.loads(json.dumps(obj))
    if kind_of(obj) != "blueprint":
        raise BlueprintError("transform only supports single blueprints")
    bp = obj["blueprint"]
    q = rotate % 4

    def rot(x: float, y: float) -> tuple[float, float]:
        for _ in range(q):
            x, y = -y, x
        if flip_x:
            x = -x
        if flip_y:
            y = -y
        return x + offset[0], y + offset[1]

    for e in bp.get("entities") or []:
        x, y = rot(e["position"]["x"], e["position"]["y"])
        d = _rotate_dir(e.get("direction", 0), q)
        if flip_x and d % 8 != 0:
            d = (16 - d) % 16
        if flip_y:
            d = (8 - d) % 16
        if flip_x != flip_y:
            if e.get("mirror"):
                e.pop("mirror")
            else:
                e["mirror"] = True
        e["position"] = {"x": x, "y": y}
        if d:
            e["direction"] = d
        else:
            e.pop("direction", None)
    for t in bp.get("tiles") or []:
        # tiles are addressed by their top-left corner -> rotate the tile center
        cx, cy = t["position"]["x"] + 0.5, t["position"]["y"] + 0.5
        nx, ny = rot(cx, cy)
        t["position"] = {"x": int(math.floor(nx - 0.5 + 1e-6)), "y": int(math.floor(ny - 0.5 + 1e-6))}
    # recentre around the origin so the blueprint stays grid aligned
    ents = bp.get("entities") or []
    if ents and offset == (0, 0):
        bb = bounding_box(ents, bp.get("tiles"), sizes)
        if bb:
            dx, dy = -math.floor(bb["left"]), -math.floor(bb["top"])
            for e in ents:
                e["position"]["x"] += dx
                e["position"]["y"] += dy
            for t in bp.get("tiles") or []:
                t["position"]["x"] += dx
                t["position"]["y"] += dy
    return obj


def ascii_preview(obj: dict[str, Any], *, max_size: int = 120,
                  sizes: dict[str, tuple[int, int]] | None = None) -> str:
    """Render a single blueprint as an ASCII grid with a legend (for LLM spatial reasoning)."""
    if kind_of(obj) != "blueprint":
        raise BlueprintError("ascii preview only supports single blueprints")
    bp = obj["blueprint"]
    ents = bp.get("entities") or []
    tiles = bp.get("tiles") or []
    bb = bounding_box(ents, tiles, sizes)
    if not bb:
        return "(empty)"
    left, top = math.floor(bb["left"]), math.floor(bb["top"])
    w = math.ceil(bb["right"]) - left
    h = math.ceil(bb["bottom"]) - top
    if w > max_size or h > max_size:
        return f"(blueprint too large for ascii preview: {w}x{h}, max {max_size})"
    grid = [["." for _ in range(w)] for _ in range(h)]
    for t in tiles:
        x, y = int(t["position"]["x"]) - left, int(t["position"]["y"]) - top
        if 0 <= x < w and 0 <= y < h:
            grid[y][x] = ","
    symbols: dict[str, str] = {}
    pool = iter("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789#$%&*+=?@")
    arrows = {0: "^", 4: ">", 8: "v", 12: "<"}
    belt_like = ("transport-belt", "inserter")
    for e in sorted(ents, key=lambda e: -(entity_size(e["name"], sizes)[0] * entity_size(e["name"], sizes)[1])):
        name = e["name"]
        if any(name.endswith(b) for b in belt_like) and e.get("direction", 0) in arrows:
            sym = arrows[e.get("direction", 0)]
            symbols.setdefault("belt/inserter facing", "^>v<")
        else:
            if name not in symbols:
                try:
                    symbols[name] = next(pool)
                except StopIteration:
                    symbols[name] = "?"
            sym = symbols[name]
        ew, eh = entity_size(name, sizes)
        if e.get("direction", 0) in (4, 12):
            ew, eh = eh, ew
        x0 = math.floor(e["position"]["x"] - ew / 2 + 1e-6) - left
        y0 = math.floor(e["position"]["y"] - eh / 2 + 1e-6) - top
        for yy in range(y0, y0 + eh):
            for xx in range(x0, x0 + ew):
                if 0 <= xx < w and 0 <= yy < h:
                    grid[yy][xx] = sym
    legend = "\n".join(f"  {s} = {n}" for n, s in symbols.items())
    header = f"origin(top-left) = ({left},{top}), size {w}x{h}; '.' empty, ',' tile"
    return header + "\n" + "\n".join("".join(r) for r in grid) + "\nlegend:\n" + legend
