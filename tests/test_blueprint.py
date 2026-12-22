import json

import pytest

from factorio_mcp import blueprint as bp

# A real 2.1 blueprint captured from the game: chest -> inserter -> assembler (gears)
SAMPLE = None


def make_sample():
    return bp.create_blueprint(
        [
            {"name": "iron-chest", "x": 0, "y": 1},
            {"name": "fast-inserter", "x": 1, "y": 1, "direction": "west"},
            {"name": "assembling-machine-2", "x": 2, "y": 0, "recipe": "iron-gear-wheel"},
            {"name": "fast-inserter", "x": 5, "y": 1, "direction": "west"},
            {"name": "iron-chest", "x": 6, "y": 1},
            {"name": "medium-electric-pole", "x": 1, "y": 0},
        ],
        label="gears",
        position_mode="tile",
    )


def test_roundtrip_encode_decode():
    obj = make_sample()
    s = bp.encode(obj)
    assert s[0] == "0"
    assert bp.decode(s) == obj
    # whitespace / line wrapping is tolerated
    wrapped = "\n".join(s[i:i + 60] for i in range(0, len(s), 60))
    assert bp.decode(wrapped) == obj
    # raw JSON is accepted too
    assert bp.decode(json.dumps(obj)) == obj


def test_decode_errors():
    with pytest.raises(bp.BlueprintError):
        bp.decode("")
    with pytest.raises(bp.BlueprintError):
        bp.decode("1abc")
    with pytest.raises(bp.BlueprintError):
        bp.decode("0not-base64!!")


def test_tile_mode_centers_entities():
    obj = make_sample()
    ents = {(e["name"], e["position"]["x"], e["position"]["y"]) for e in obj["blueprint"]["entities"]}
    assert ("assembling-machine-2", 3.5, 1.5) in ents  # 3x3 at top-left (2,0)
    assert ("iron-chest", 0.5, 1.5) in ents
    inserter = next(e for e in obj["blueprint"]["entities"] if e["name"] == "fast-inserter")
    assert inserter["direction"] == 12
    assert obj["blueprint"]["icons"][0]["signal"]["name"] in ("iron-chest", "fast-inserter")


def test_rotated_footprint_uses_swapped_size():
    obj = bp.create_blueprint([{"name": "steam-engine", "x": 0, "y": 0, "direction": "east"}], position_mode="tile")
    e = obj["blueprint"]["entities"][0]
    assert (e["position"]["x"], e["position"]["y"]) == (2.5, 1.5)  # 5x3 when facing east


def test_overlap_detection():
    with pytest.raises(bp.BlueprintError, match="overlaps"):
        bp.create_blueprint([
            {"name": "assembling-machine-1", "x": 0, "y": 0},
            {"name": "inserter", "x": 2, "y": 2},
        ], position_mode="tile")


def test_custom_sizes_override():
    obj = bp.create_blueprint([{"name": "modded-machine", "x": 0, "y": 0}], position_mode="tile",
                              sizes={"modded-machine": (4, 4)})
    assert obj["blueprint"]["entities"][0]["position"] == {"x": 2.0, "y": 2.0}


def test_summarize_blueprint():
    s = bp.summarize(make_sample())
    assert s["type"] == "blueprint"
    assert s["label"] == "gears"
    assert s["entity_count"] == 6
    assert s["entities"]["iron-chest"] == 2
    assert s["recipes"] == {"iron-gear-wheel": 1}
    assert s["size"] == {"width": 7, "height": 3}


def test_module_items_2x_format_in_bom():
    obj = make_sample()
    am = next(e for e in obj["blueprint"]["entities"] if e["name"] == "assembling-machine-2")
    am["items"] = [{"id": {"name": "speed-module"}, "items": {"in_inventory": [{"inventory": 4, "stack": 0}, {"inventory": 4, "stack": 1}]}}]
    assert bp.summarize(obj)["bill_of_materials_approx"]["speed-module"] == 2


def test_book_create_navigate_and_summarize():
    a = make_sample()
    b = bp.create_blueprint([{"name": "small-lamp", "x": 0, "y": 0}], label="lamp", position_mode="tile")
    book = bp.create_book([a, b], label="book")
    s = bp.summarize(book)
    assert s["type"] == "blueprint_book" and s["count"] == 2
    assert [c["label"] for c in s["contents"]] == ["gears", "lamp"]
    child = bp.get_book_child(book, [1])
    assert child["blueprint"]["label"] == "lamp"
    paths = [p for p, _ in bp.iter_blueprints(book)]
    assert paths == ["book", "book/gears", "book/lamp"]
    with pytest.raises(bp.BlueprintError):
        bp.get_book_child(book, [5])


def test_transform_rotation_and_mirror():
    obj = bp.create_blueprint([
        {"name": "transport-belt", "x": 0, "y": 0, "direction": "east"},
        {"name": "transport-belt", "x": 1, "y": 0, "direction": "east"},
    ], position_mode="tile")
    rot = bp.transform(obj, rotate=1)
    ents = rot["blueprint"]["entities"]
    assert all(e["direction"] == 8 for e in ents)  # east -> south
    xs = {e["position"]["x"] for e in ents}
    assert len(xs) == 1  # now vertical
    mir = bp.transform(obj, flip_x=True)
    assert all(e["direction"] == 12 for e in mir["blueprint"]["entities"])  # east -> west
    back = bp.transform(bp.transform(bp.transform(bp.transform(obj, rotate=1), rotate=1), rotate=1), rotate=1)
    assert sorted((e["position"]["x"], e["position"]["y"], e.get("direction", 0)) for e in back["blueprint"]["entities"]) == \
        sorted((e["position"]["x"], e["position"]["y"], e.get("direction", 0)) for e in obj["blueprint"]["entities"])


def test_ascii_preview():
    txt = bp.ascii_preview(make_sample())
    lines = txt.splitlines()
    assert lines[0].startswith("origin(top-left) = (0,0), size 7x3")
    assert lines[1][2:5] == "AAA"  # the 3x3 assembler occupies columns 2-4 (largest entity gets 'A')
    assert lines[2][0] != "." and lines[2][6] != "."  # chests at both ends of row y=1
    assert "assembling-machine-2" in txt
    assert "<" in txt  # west facing inserters


def test_version_packing():
    v = bp.version_to_int("2.1.28")
    assert bp.int_to_version(v) == "2.1.28"
    assert v == (2 << 48) | (1 << 32) | (28 << 16)


def test_signals_and_tiles():
    obj = bp.create_blueprint([], tiles=[{"name": "refined-concrete", "x": 0, "y": 0}],
                              icons=["virtual:signal-A", "fluid:water", "iron-plate"])
    icons = obj["blueprint"]["icons"]
    assert icons[0]["signal"] == {"type": "virtual", "name": "signal-A"}
    assert icons[2]["signal"] == {"name": "iron-plate"}
    assert bp.summarize(obj)["tiles"] == {"refined-concrete": 1}
    with pytest.raises(bp.BlueprintError):
        bp.create_blueprint([])


def test_planner_summaries():
    up = {"upgrade_planner": {"item": "upgrade-planner", "settings": {"mappers": [
        {"from": {"type": "entity", "name": "transport-belt"}, "to": {"type": "entity", "name": "fast-transport-belt"}, "index": 0},
        {"from": None, "to": {"type": "entity", "name": "express-transport-belt"}, "index": 1},
    ]}}}
    s = bp.summarize(bp.decode(bp.encode(up)))
    assert s["mappers"] == [
        {"from": "transport-belt", "to": "fast-transport-belt"},
        {"from": None, "to": "express-transport-belt"},
    ]
    # settings=None must not crash
    up2 = {"upgrade_planner": {"item": "upgrade-planner", "settings": None}}
    assert bp.summarize(up2)["mappers"] == []


def test_module_items_counts_stack_quantities():
    obj = make_sample()
    am = next(e for e in obj["blueprint"]["entities"] if e["name"] == "assembling-machine-2")
    am["items"] = [
        {"id": {"name": "coal"}, "items": {"in_inventory": [{"inventory": 1, "stack": 0, "count": 50}]}},
        {"id": {"name": "battery-equipment"}, "items": {"grid_count": 3}},
    ]
    bom = bp.summarize(obj)["bill_of_materials_approx"]
    assert bom["coal"] == 50
    assert bom["battery-equipment"] == 3


def test_transform_splitter_storage_tank_and_snap():
    obj = bp.create_blueprint([
        {"name": "splitter", "x": 0, "y": 0, "direction": "north", "input_priority": "left", "output_priority": "right"},
        {"name": "storage-tank", "x": 3, "y": 0, "direction": "north"},
        {"name": "oil-refinery", "x": 6, "y": 0, "direction": "north"},
        {"name": "transport-belt", "x": 0, "y": 2, "direction": "east"},
    ], position_mode="tile", snap_to_grid=(12, 6))
    mir = bp.transform(obj, flip_x=True)
    ents = {e["name"]: e for e in mir["blueprint"]["entities"]}
    assert ents["splitter"]["input_priority"] == "right"
    assert ents["splitter"]["output_priority"] == "left"
    assert "mirror" not in ents["splitter"]
    assert "mirror" not in ents["transport-belt"]
    assert ents["oil-refinery"]["mirror"] is True
    assert ents["storage-tank"]["direction"] == 4
    rot = bp.transform(obj, rotate=1)
    assert rot["blueprint"]["snap-to-grid"] == {"x": 6, "y": 12}


def test_railgun_overlap_not_exempt():
    with pytest.raises(bp.BlueprintError, match="overlaps"):
        bp.create_blueprint([
            {"name": "railgun-turret", "x": 0, "y": 0},
            {"name": "small-lamp", "x": 1, "y": 1},
        ], position_mode="tile")
    with pytest.raises(bp.BlueprintError, match="0..15"):
        bp.create_blueprint([{"name": "transport-belt", "x": 0, "y": 0, "direction": 99}], position_mode="tile")
