"""End-to-end tests: real Factorio server + the MCP server over stdio.

Needs a running Factorio with Helmod, e.g. the dev container:

    docker compose -f dev/docker-compose.yml up -d --build
    FACTORIO_TEST_RCON=127.0.0.1:27115:factorio-mcp-dev uv run pytest tests/test_integration.py -v
"""

import json
import os
import sys
from pathlib import Path

import pytest

TARGET = os.environ.get("FACTORIO_TEST_RCON")
pytestmark = pytest.mark.skipif(not TARGET, reason="set FACTORIO_TEST_RCON=host:port:password to run")

ROOT = Path(__file__).resolve().parent.parent


@pytest.fixture(scope="module")
def anyio_backend():
    return "asyncio"


def _params(tmp_library: Path, read_only: bool = False):
    from mcp.client.stdio import StdioServerParameters

    host, port, password = TARGET.split(":", 2)
    env = dict(os.environ)
    env.update(FACTORIO_RCON_HOST=host, FACTORIO_RCON_PORT=port, FACTORIO_RCON_PASSWORD=password,
               FACTORIO_MCP_LIBRARY=str(tmp_library), PYTHONPATH=str(ROOT / "src"))
    if read_only:
        env["FACTORIO_MCP_READ_ONLY"] = "1"
    bin_override = os.environ.get("FACTORIO_MCP_BIN")
    if bin_override:
        return StdioServerParameters(command=bin_override, args=[], env=env)
    return StdioServerParameters(command=sys.executable, args=["-m", "factorio_mcp"], env=env)


class Session:
    def __init__(self, client):
        self.c = client

    async def call(self, _tool: str, **args):
        res = await self.c.call_tool(_tool, args)
        text = "".join(getattr(b, "text", "") for b in res.content)
        if res.is_error:
            raise AssertionError(f"{_tool} failed: {text}")
        try:
            return json.loads(text)
        except json.JSONDecodeError:
            return text

    async def call_error(self, _tool: str, **args) -> str:
        res = await self.c.call_tool(_tool, args)
        text = "".join(getattr(b, "text", "") for b in res.content)
        assert res.is_error, f"{_tool} unexpectedly succeeded: {text[:300]}"
        return text


@pytest.fixture(scope="module")
async def mcp(tmp_path_factory):
    from mcp import Client

    lib = tmp_path_factory.mktemp("library")
    async with Client(_params(lib)) as client:
        s = Session(client)
        fixture = (ROOT / "tests" / "fixtures" / "setup_base.lua").read_text()
        s.base = await s.call("run_lua", code=fixture)
        yield s


@pytest.mark.anyio
async def test_status_and_surfaces(mcp):
    st = await mcp.call("factorio_status")
    assert st["game_version"].startswith("2.")
    assert "helmod" in st["mods"]
    assert "helmod_interface" in st["remote_interfaces"]
    surfaces = await mcp.call("list_surfaces", count_entities=True)
    assert surfaces[0]["name"] == "nauvis"
    assert surfaces[0]["entity_count"] > 50


@pytest.mark.anyio
async def test_map_reading(mcp):
    found = await mcp.call("find_entities", position={"x": 3.5, "y": 0.5}, radius=3, type="assembling-machine", details=True)
    names = {e["name"] for e in found["entities"]}
    assert {"assembling-machine-2", "assembling-machine-3"} <= names
    am = next(e for e in found["entities"] if e["name"] == "assembling-machine-2")
    assert am["recipe"] == "iron-gear-wheel"

    det = await mcp.call("inspect_entity", unit_number=am["unit_number"])
    assert det["recipe"]["name"] == "iron-gear-wheel"
    det3 = await mcp.call("inspect_entity", x=3.5, y=4.5)
    assert det3["inventories"]["crafter_modules"] == {"speed-module": 2}

    counts = await mcp.call("count_entities")
    by = {r["name"]: r["count"] for r in counts["by_name"]}
    assert by["solar-panel"] >= 20

    res = await mcp.call("find_resources", position={"x": 53, "y": 3}, radius=10, name="iron-ore")
    assert res["patches"][0]["tiles"] == 49

    m = await mcp.call("render_map", position={"x": 3, "y": 2}, radius=6)
    assert "assembling-machine-2" in " ".join(m["legend"])
    assert len(m["map"].splitlines()) == 12

    stats = await mcp.call("production_stats", precision="ten_minutes")
    assert "items" in stats
    power = await mcp.call("power_networks", precision="five_seconds")
    assert power["network_count"] >= 1
    research = await mcp.call("research_status", technology="automation-2")
    assert research["researched"] is True
    trains = await mcp.call("trains")
    assert any(s["name"] == "MCP Test Stop" for s in trains["stops"])
    logi = await mcp.call("logistic_networks")
    assert logi["networks"][0]["robots"]["construction_total"] == 10
    protos = await mcp.call("search_prototypes", kind="recipe", query="gear", details=True)
    gear = next(r for r in protos["results"] if r["name"] == "iron-gear-wheel")
    assert gear["ingredients"][0]["name"] == "iron-plate"
    ri = await mcp.call("recipe_info", recipe="electronic-circuit", item="copper-cable")
    assert any(mm["name"] == "assembling-machine-2" for mm in ri["machines"])
    players = await mcp.call("list_players")
    assert isinstance(players, (list, dict))


@pytest.mark.anyio
async def test_blueprint_roundtrip(mcp):
    cap = await mcp.call("blueprint_capture", area={"left_top": {"x": -1, "y": -1}, "right_bottom": {"x": 8, "y": 7}},
                         label="gear line", save_to_library="tests/gear-line")
    assert cap["entity_count"] >= 6
    assert cap["summary"]["label"] == "gear line"
    s = cap["blueprint_string"]

    dec = await mcp.call("blueprint_decode", blueprint_string=s, include_json=True)
    assert dec["summary"]["recipes"]["iron-gear-wheel"] == 1
    enc = await mcp.call("blueprint_encode", blueprint_json=dec["json"])
    assert enc["summary"]["entity_count"] == dec["summary"]["entity_count"]

    lib = await mcp.call("library_list", query="gear")
    assert lib["entries"][0]["path"] == "tests/gear-line"
    got = await mcp.call("library_get", path="tests/gear-line", format="summary")
    assert got["summary"]["type"] == "blueprint"

    val = await mcp.call("blueprint_validate", library_path="tests/gear-line")
    assert val["import_ok"] and not val["unknown_prototypes"]

    built = await mcp.call("blueprint_build", library_path="tests/gear-line", x=200, y=200, revive=True)
    assert built["revived"] == built["ghosts_created"] > 0
    again = await mcp.call("find_entities", position={"x": 200, "y": 200}, radius=8)
    assert again["total"] >= built["revived"]

    ghosts = await mcp.call("blueprint_build", blueprint_string=s, x=200, y=230, direction="east")
    assert ghosts["ghosts_created"] > 0
    cnt = await mcp.call("count_entities", position={"x": 200, "y": 230}, radius=10)
    assert any(r["name"].startswith("ghost:") for r in cnt["by_name"])


@pytest.mark.anyio
async def test_blueprint_create_and_book(mcp):
    created = await mcp.call("blueprint_create", label="smelter", validate_in_game=True, entities=[
        {"name": "stone-furnace", "x": 0, "y": 0},
        {"name": "burner-inserter", "x": 2, "y": 0, "direction": "west"},
        {"name": "transport-belt", "x": 3, "y": 0, "direction": "south"},
        {"name": "transport-belt", "x": 3, "y": 1, "direction": "south"},
    ])
    assert created["validation"]["import_ok"]
    assert created["validation"]["cost_to_build"]["stone-furnace"] == 1
    book = await mcp.call("blueprint_book_create", blueprint_strings=[created["blueprint_string"], "lib:tests/gear-line"], label="my book")
    assert book["summary"]["count"] == 2
    child = await mcp.call("blueprint_decode", blueprint_string=book["blueprint_string"], book_path=[1])
    assert child["summary"]["label"] == "gear line"
    built = await mcp.call("blueprint_build", blueprint_string=book["blueprint_string"], x=300, y=300, book_index=[1], revive=True)
    assert built["revived"] > 0
    rot = await mcp.call("blueprint_transform", blueprint_string=created["blueprint_string"], rotate=1)
    assert "ascii" in rot
    err = await mcp.call_error("blueprint_create", entities=[{"name": "stone-furnace", "x": 0, "y": 0}, {"name": "stone-furnace", "x": 1, "y": 1}])
    assert "overlaps" in err


@pytest.mark.anyio
async def test_game_library_and_players(mcp):
    lib = await mcp.call("game_blueprint_library", shelf="game")
    assert lib["shelf"] == "game"
    err = await mcp.call_error("player_blueprint")
    assert "player" in err


@pytest.mark.anyio
async def test_mods_generic(mcp):
    mods = await mcp.call("list_mods", include_settings=True, mod="helmod")
    assert "get_models" in mods["interfaces"]["helmod_interface"]
    assert any(k.startswith("helmod") for k in mods["settings"]["global"]) or mods["settings"]["startup"]
    keys = await mcp.call("read_mod_storage", mod="helmod", keys_only=True)
    assert "count" in keys
    lvl = await mcp.call("read_mod_storage", mod="level", keys_only=True)
    assert "count" in lvl
    lua = await mcp.call("run_lua", code="return {n = #game.connected_players, tick = game.tick}")
    assert lua["tick"] > 0
    hm = await mcp.call("run_lua", mod="helmod", code="return type(ModelCompute)")
    assert hm == "table"


@pytest.mark.anyio
async def test_helmod_workflow(mcp):
    created = await mcp.call("helmod_create_model", recipes=["electronic-circuit"], objective_product="electronic-circuit",
                             objective_amount=10, time="second")
    mid = created["model_id"]
    chain = await mcp.call("helmod_build_chain", model_id=mid, exclude=["iron-plate", "copper-plate"])
    assert [a["item"] for a in chain["added"]] == ["copper-cable"]
    cfg = await mcp.call("helmod_configure_recipe", model_id=mid, recipe_id="R1", factory="assembling-machine-3",
                         modules=[{"name": "speed-module", "count": 4}], beacon="beacon",
                         beacon_modules=[{"name": "speed-module-3", "count": 2}], beacon_combo=4, beacon_per_factory=0.5)
    assert cfg["recipe"]["factory"]["name"] == "assembling-machine-3"
    detail = await mcp.call("helmod_get_model", model_id=mid)
    root = detail["root"]
    assert root["products"][0]["name"] == "electronic-circuit" and root["products"][0]["amount"] == 10
    circuits = next(c for c in root["children"] if c["name"] == "electronic-circuit")
    assert circuits["factory"]["modules"][0]["name"] == "speed-module"
    cable = next(c for c in root["children"] if c["name"] == "copper-cable")
    # 10 circuits/s need 30 cables/s -> 15 crafts/s * 0.5 s / 0.5 speed (assembling-machine-1) = 15 machines
    assert abs(cable["factory"]["count"] - 15) < 1e-6

    blk = await mcp.call("helmod_add_recipe", model_id=mid, recipe="iron-gear-wheel", new_block=True, factory="assembling-machine-2")
    assert blk["block_id"].startswith("block_")
    obj = await mcp.call("helmod_set_objective", model_id=mid, block_id=blk["block_id"], product="iron-gear-wheel", amount=3)
    assert obj.get("warning") is None
    t = await mcp.call("helmod_modify", model_id=mid, action="set_time", time="minute")
    assert t["time_unit"] == "per minute"

    lst = await mcp.call("helmod_list_models")
    assert any(m["id"] == mid for m in lst["models"])
    exp = await mcp.call("helmod_export_model", model_id=mid)
    imp = await mcp.call("helmod_import_model", helmod_string=exp["helmod_string"])
    assert imp["model_id"] != mid
    remote = await mcp.call("call_remote_interface", interface="helmod_interface", function="get_models")
    assert imp["model_id"] in remote["result"]
    await mcp.call("helmod_modify", model_id=imp["model_id"], action="remove_model")
    lst2 = await mcp.call("helmod_list_models")
    assert all(m["id"] != imp["model_id"] for m in lst2["models"])
    err = await mcp.call_error("helmod_add_recipe", model_id=mid, recipe="no-such-recipe")
    assert "could not add recipe" in err


@pytest.mark.anyio
async def test_helmod_chain_ordering_and_bulk_config(mcp):
    m = await mcp.call("helmod_create_model", recipes=["processing-unit"], objective_product="processing-unit", objective_amount=2)
    mid = m["model_id"]
    chain = await mcp.call("helmod_build_chain", model_id=mid, exclude=["iron-plate", "copper-plate"])
    added = {a["item"] for a in chain["added"]}
    assert {"electronic-circuit", "advanced-circuit", "copper-cable", "plastic-bar"} <= added
    inputs = {i["name"] for i in chain["root"]["ingredients"]}
    # intermediates must be produced inside the block, not left as inputs (needs consumer-first order)
    assert not inputs & {"electronic-circuit", "advanced-circuit", "copper-cable", "plastic-bar", "sulfuric-acid"}
    assert {"iron-plate", "copper-plate"} <= inputs
    bulk = await mcp.call("helmod_configure_recipe", model_id=mid, recipe_id="all", factory="assembling-machine-3",
                          modules=[{"name": "productivity-module-3", "count": 4}])
    assert any("processing-unit" in c for c in bulk["changed"])
    assert any("plastic-bar" in c for c in bulk["skipped_incompatible"])  # chemistry can't go into an assembler
    detail = await mcp.call("helmod_get_model", model_id=mid, with_flows=False)
    pu = next(c for c in detail["root"]["children"] if c["name"] == "processing-unit")
    f = pu["factory"]
    prod = f["effects"]["productivity"]
    assert prod >= 0.4 - 1e-9  # 4x productivity-module-3 (+ research bonuses on Space Age)
    # machines = crafts/s * recipe time / effective speed; base game: 2/1.4 * 10 / 0.5 = 28.57
    assert abs(f["count"] - 2 / (1 + prod) * 10 / f["speed"]) < 0.01
    await mcp.call("helmod_modify", model_id=mid, action="remove_model")


@pytest.mark.anyio
async def test_chunked_upload_path():
    from factorio_mcp import blueprint as bp
    from factorio_mcp.rcon import RconClient
    from factorio_mcp.runtime import Factorio

    host, port, password = TARGET.split(":", 2)
    f = Factorio(RconClient(host, int(port), password))
    s = bp.encode(bp.create_blueprint([{"name": "small-lamp", "x": i, "y": 0} for i in range(40)], position_mode="tile"))
    import factorio_mcp.runtime as rt
    old = rt.UPLOAD_CHUNK
    rt.UPLOAD_CHUNK = 97  # force many chunks
    try:
        args = await f.pass_text(s, inline_limit=10)
    finally:
        rt.UPLOAD_CHUNK = old
    assert "upload_key" in args
    res = await f.snippet("bp_inspect_ingame", args)
    assert res["import_ok"] and res["entity_count"] == 40
    await f.rcon.close()


@pytest.mark.anyio
async def test_control_tools(mcp):
    assert (await mcp.call("game_print", message="[factorio-mcp] integration test"))["printed"]
    err = await mcp.call_error("research_queue", action="add", technology="automation")
    assert "already researched" in err
    q = await mcp.call("research_queue", action="clear_queue")
    assert isinstance(q["queue"], list)
    players = await mcp.call("list_players", player="1")
    assert players == []
    # deconstruct_area refuses missing area/position
    err = await mcp.call_error("deconstruct_area", radius=5)
    assert "explicit" in err
    marked = await mcp.call("deconstruct_area", position={"x": 200, "y": 200}, radius=8, name="iron-chest")
    assert marked["affected"] >= 1
    cnt = await mcp.call("run_lua", code="return #game.surfaces.nauvis.find_entities_filtered({area={{192,192},{208,208}}, to_be_deconstructed=true})")
    assert cnt == marked["affected"]
    un = await mcp.call("deconstruct_area", position={"x": 200, "y": 200}, radius=8, name="iron-chest", cancel=True)
    assert un["affected"] == marked["affected"]
    # upgrade_area: mark transport-belts -> fast-transport-belt, then cancel
    upg = await mcp.call("upgrade_area", position={"x": -6, "y": 6.5}, radius=6, from_name="transport-belt", to_name="fast-transport-belt")
    assert upg["affected"] == 8
    unupg = await mcp.call("upgrade_area", position={"x": -6, "y": 6.5}, radius=6, cancel=True)
    assert unupg["affected"] == 8
    err = await mcp.call_error("take_screenshot", wait_seconds=1)
    assert "player" in err or "screenshot" in err


@pytest.mark.anyio
async def test_21_fixes_fluids_combinators_helmod_multimodule_and_force_filter(mcp):
    # 1. find_entities(force="player") must NOT return neutral ores/trees
    fe = await mcp.call("find_entities", position={"x": 53, "y": 3}, radius=10, force="player")
    assert all(e["type"] != "resource" and e["type"] != "tree" for e in fe["entities"])
    assert isinstance(fe["entities"], list)

    # 2. inspect_entity on fluid storage-tank, splitter, underground-belt, and wired combinator
    await mcp.call("run_lua", code="""
local s, f = game.surfaces.nauvis, game.forces.player
for _, e in pairs(s.find_entities_filtered({area={{-35, 18}, {-20, 28}}})) do if e.valid then e.destroy() end end
local tank = s.create_entity({name="storage-tank", position={-30.5, 22.5}, force=f})
tank.insert_fluid({name="water", amount=12345, temperature=15})
local sp = s.create_entity({name="splitter", position={-25, 22.5}, direction=defines.direction.north, force=f})
sp.splitter_input_priority = "left"
sp.splitter_output_priority = "right"
local cc = s.create_entity({name="constant-combinator", position={-22.5, 22.5}, force=f})
local ac = s.create_entity({name="arithmetic-combinator", position={-22.5, 24}, force=f})
cc.get_or_create_control_behavior().get_section(1).set_slot(1, {value={type="item", name="iron-plate", quality="normal"}, min=42})
cc.get_wire_connector(defines.wire_connector_id.circuit_red, true).connect_to(
  ac.get_wire_connector(defines.wire_connector_id.combinator_input_red, true))
""")
    det_tank = await mcp.call("inspect_entity", x=-30.5, y=22.5)
    assert det_tank["fluids"][0]["name"] == "water"
    assert abs(det_tank["fluids"][0]["amount"] - 12345) < 1
    assert det_tank["fluids"][0]["capacity"] == 25000

    det_sp = await mcp.call("inspect_entity", x=-25, y=22.5)
    assert det_sp["splitter"]["input_priority"] == "left"
    assert det_sp["splitter"]["output_priority"] == "right"

    det_ac = await mcp.call("inspect_entity", x=-22.5, y=24)
    assert "combinator_input_red" in det_ac["circuit_connected"]
    assert any(sig["signal"] == "iron-plate" and sig["count"] == 42 for sig in det_ac["circuit_signals"])

    # 3. count_entities(surface="all") fast O(1) path
    all_cnt = await mcp.call("count_entities", surface="all")
    assert all_cnt["surface"] == "all" and all_cnt["total"] > 50

    # 4. power_networks includes real-time last_tick satisfaction
    pw = await mcp.call("power_networks", precision="five_seconds")
    assert "last_tick" in pw["networks"][0]
    assert "consumption_satisfaction" in pw["networks"][0]["last_tick"]

    # 5. Helmod: >=2 distinct modules (formerly crashed in appendModuleModel) + standalone factory_quality
    m = await mcp.call("helmod_create_model", recipes=["electronic-circuit"], objective_product="electronic-circuit", objective_amount=10)
    mid = m["model_id"]
    cfg = await mcp.call("helmod_configure_recipe", model_id=mid, recipe_id="R1", factory="assembling-machine-3",
                         modules=[{"name": "productivity-module-3", "count": 2}, {"name": "speed-module-3", "count": 2}])
    mods = {x["name"]: x["amount"] for x in cfg["recipe"]["factory"]["modules"]}
    assert mods == {"productivity-module-3": 2, "speed-module-3": 2}
    cfg2 = await mcp.call("helmod_configure_recipe", model_id=mid, recipe_id="R1", factory_quality="normal")
    assert cfg2["recipe"]["factory"]["name"] == "assembling-machine-3"
    await mcp.call("helmod_modify", model_id=mid, action="remove_model")


@pytest.mark.anyio
async def test_read_only_mode(tmp_path):
    from mcp import Client

    async with Client(_params(tmp_path, read_only=True)) as client:
        listed = (await client.list_tools()).tools
        tools = {t.name for t in listed}
        assert "find_entities" in tools and "helmod_list_models" in tools
        assert not {"run_lua", "blueprint_build", "helmod_create_model", "call_remote_interface", "upgrade_area"} & tools
        by_name = {t.name: t for t in listed}
        assert by_name["library_delete"].annotations.read_only_hint is False
        assert by_name["library_delete"].annotations.destructive_hint is True
        if os.environ.get("FACTORIO_MCP_BIN"):
            s = Session(client)
            err = await s.call_error("map_tags", action="add", x=0, y=0, text="blocked")
            assert "read-only" in err.lower()


@pytest.mark.anyio
async def test_power_user_tools(mcp):
    if not os.environ.get("FACTORIO_MCP_BIN"):
        pytest.skip("Rust power-user tools test")

    # 1. factory_health_check
    hc = await mcp.call("factory_health_check")
    assert hc["surface"] == "nauvis"
    assert hc["machines"]["total"] > 0
    assert "construction_backlog" in hc and "power_warnings" in hc

    # 2. map_tags add -> list -> delete
    added = await mcp.call("map_tags", action="add", x=12, y=14, text="MCP Copper Hub", icon="copper-plate")
    tnum = added["added"]["tag_number"]
    listed = await mcp.call("map_tags", action="list", query="Copper Hub")
    assert any(t["tag_number"] == tnum for t in listed["tags"])
    deleted = await mcp.call("map_tags", action="delete", tag_number=tnum)
    assert deleted["removed"] == 1

    # 3. alerts
    al = await mcp.call("alerts")
    assert "total" in al and "alerts" in al

    # 4. circuit_signals (scans the test base's combinators/wired entities)
    sig = await mcp.call("circuit_signals", position={"x": 0, "y": 0}, radius=30)
    assert sig["surface"] == "nauvis"
    assert isinstance(sig["entities"], list)

    # 5. blueprint_bom_compare
    bp = await mcp.call("blueprint_create", entities=[
        {"name": "assembling-machine-2", "x": 0, "y": 0, "recipe": "iron-gear-wheel"},
        {"name": "transport-belt", "x": 3, "y": 0},
    ])
    cmp = await mcp.call("blueprint_bom_compare", blueprint_string=bp["blueprint_string"])
    assert cmp["surface"] == "nauvis"
    assert "missing" in cmp and "sufficient" in cmp and "ready" in cmp
