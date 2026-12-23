"""Live end-to-end verification of the Rust zero-cheat Factorio MCP server.

Verifies against a running Factorio 2.1 + Helmod server that:
1. All cheat and direct-world-write tools are permanently absent and blocked.
2. Fog-of-war is strictly enforced on uncharted chunks.
3. All 47 zero-cheat tools (map reading, diagnostics, blueprint string design,
   BOM comparison, local library, Helmod calculator, read-only mod inspection) work.
4. Read-only mode drops the 7 Helmod write tools (40 tools total).
"""

import asyncio
import json
import os
from pathlib import Path

import pytest

TARGET = os.environ.get("FACTORIO_TEST_RCON")
BIN = os.environ.get("FACTORIO_MCP_BIN")
pytestmark = pytest.mark.skipif(
    not (TARGET and BIN),
    reason="set FACTORIO_TEST_RCON=host:port:password and FACTORIO_MCP_BIN=/path/to/factorio-mcp",
)


@pytest.fixture(scope="module")
def anyio_backend():
    return "asyncio"


def _params(tmp_library: Path, read_only: bool = False, offline: bool = False, extra_env: dict | None = None):
    from mcp.client.stdio import StdioServerParameters

    host, port, password = TARGET.split(":", 2)
    env = dict(os.environ)
    env.update(
        FACTORIO_RCON_HOST=host,
        FACTORIO_RCON_PORT=port,
        FACTORIO_RCON_PASSWORD=password,
        FACTORIO_MCP_LIBRARY=str(tmp_library),
    )
    if read_only:
        env["FACTORIO_MCP_READ_ONLY"] = "1"
    else:
        env.pop("FACTORIO_MCP_READ_ONLY", None)
    if offline:
        env["FACTORIO_MCP_OFFLINE"] = "1"
    else:
        env.pop("FACTORIO_MCP_OFFLINE", None)
    if extra_env:
        env.update(extra_env)
    return StdioServerParameters(command=BIN, args=[], env=env)


class Session:
    def __init__(self, client):
        self.c = client

    async def call(self, _tool: str, **args):
        res = await self.c.call_tool(_tool, args)
        text = "".join(getattr(b, "text", "") for b in res.content)
        if res.is_error:
            raise AssertionError(f"{_tool} failed: {text}")
        return json.loads(text)

    async def call_error(self, _tool: str, **args) -> str:
        res = await self.c.call_tool(_tool, args)
        text = "".join(getattr(b, "text", "") for b in res.content)
        assert res.is_error, f"{_tool} unexpectedly succeeded: {text[:300]}"
        return text


FORBIDDEN_TOOLS = {
    "run_lua",
    "call_remote_interface",
    "blueprint_build",
    "give_blueprint_to_player",
    "deconstruct_area",
    "upgrade_area",
    "research_queue",
    "game_print",
}


@pytest.mark.anyio
async def test_zero_cheat_tool_surface_and_guards(tmp_path):
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        tool_list = (await client.list_tools()).tools
        assert tool_list[0].name == "code_mode", f"expected code_mode first, got {tool_list[0].name}"
        tools = {t.name for t in tool_list}
        assert len(tools) == 69, f"expected 69 fair-play tools, got {len(tools)}: {sorted(tools)}"
        assert {
            "factory_snapshot",
            "find_build_site",
            "craft_plan",
            "ai_spawn",
            "ai_status",
            "ai_hud",
            "ai_camera",
            "ai_walk_to",
            "ai_mine",
            "ai_craft",
            "ai_wait",
            "ai_cancel",
            "ai_place",
            "ai_rotate",
            "ai_configure",
            "ai_transfer",
            "ai_pickup",
            "ai_research",
            "ai_place_ghosts",
        } <= tools
        assert "place_from_inventory" in tools
        assert "code_mode" in tools
        assert "lookup_locale" in tools
        assert not (FORBIDDEN_TOOLS & tools), f"forbidden tools leaked: {FORBIDDEN_TOOLS & tools}"

        s = Session(client)
        for bad in FORBIDDEN_TOOLS:
            err = await s.call_error(bad)
            assert "unknown tool" in err.lower()

        # map_tags write actions blocked
        err = await s.call_error("map_tags", action="add", x=0, y=0, text="cheat")
        assert "read-only" in err.lower() or "zero-cheat" in err.lower()
        tags = await s.call("map_tags")
        assert "tags" in tags

        # Issue #1 fixes: find_resources(name="water"), legacy 1.1 tech alias hints, and >512-key map in code_mode
        water = await s.call("find_resources", name="water", position={"x": 0, "y": 0}, radius=64)
        assert water.get("tile_resource") is True
        assert "patches" in water

        legacy_err = await s.call_error("research_status", technology="advanced-electronics")
        assert "advanced-circuit" in legacy_err

        big_map = await s.call(
            "code_mode",
            title="test large object map",
            script='let m = #{}; for i in 0..700 { m["k" + i] = i; } m.len()',
        )
        assert big_map["ok"] is True and big_map["result"] == 700

        # scenario 'level' storage blocked, installed mod 'helmod' allowed
        err = await s.call_error("read_mod_storage", mod="level", keys_only=True)
        assert "zero-cheat" in err.lower()
        hm_st = await s.call("read_mod_storage", mod="helmod", keys_only=True)
        assert "keys" in hm_st

        # Built-in Agent Skill MCP resources & autonomous_playthrough prompt are exposed
        res_list = await client.list_resources()
        uris = {str(r.uri) for r in res_list.resources}
        assert "factorio://guide/autonomous-engineer" in uris
        assert "factorio://guide/code-mode-sdk" in uris
        guide = await client.read_resource("factorio://guide/autonomous-engineer")
        assert "factorio-autonomous-engineer" in guide.contents[0].text
        pr = await client.get_prompt("autonomous_playthrough", {"goal": "automate red science"})
        assert "ai_spawn" in pr.messages[0].content.text


@pytest.mark.anyio
async def test_fog_of_war_blocks_uncharted_peeking(tmp_path):
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        # Far coordinates (10000, 10000) are guaranteed uncharted
        m = await s.call("render_map", position={"x": 10000, "y": 10000}, radius=6)
        assert set(m["map"].replace("\n", "")) == {"?"}
        assert any("fog of war" in line for line in m["legend"])

        res = await s.call("find_resources", position={"x": 10000, "y": 10000}, radius=32)
        assert res["patch_count"] == 0 and res["patches"] == []

        err = await s.call_error("blueprint_capture", position={"x": 10000, "y": 10000}, radius=8)
        assert "unexplored" in err.lower() or "fog of war" in err.lower()


@pytest.mark.anyio
async def test_legit_status_blueprints_and_helmod(tmp_path):
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        st = await s.call("factorio_status")
        assert st["game_version"].startswith("2.")
        assert "helmod" in st["mods"]

        hc = await s.call("factory_health_check")
        assert hc["surface"] == "nauvis"
        assert "machines" in hc

        al = await s.call("alerts")
        assert "alerts" in al

        # AI designs & outputs blueprint string (never stamps it directly)
        bp = await s.call(
            "blueprint_create",
            label="Zero-Cheat Gear Cell",
            entities=[
                {"name": "assembling-machine-2", "x": 0, "y": 0, "recipe": "iron-gear-wheel"},
                {"name": "fast-inserter", "x": 3, "y": 1, "direction": "east"},
                {"name": "transport-belt", "x": 4, "y": 1, "direction": "north"},
            ],
            validate_in_game=True,
            save_to_library="demo/gear",
        )
        assert bp["blueprint_string"].startswith("0")
        assert bp["validation"]["import_ok"] is True
        assert bp["validation"].get("unknown_entities", []) == []
        assert "AAA>^" in bp["ascii"]

        cmp = await s.call("blueprint_bom_compare", library_path="demo/gear")
        assert "missing" in cmp and "sufficient" in cmp

        # Batch recipe_info works & diagonal blueprint direction is cleanly rejected
        batch = await s.call("recipe_info", recipes=["iron-gear-wheel", "electronic-circuit"])
        assert "iron-gear-wheel" in batch["recipes"]
        assert "electronic-circuit" in batch["recipes"]

        diag_err = await s.call_error(
            "blueprint_create",
            entities=[{"name": "assembling-machine-2", "x": 0, "y": 0, "direction": 2}],
        )
        assert "diagonal" in diag_err.lower()

        # Helmod calculator planning works cleanly
        m = await s.call(
            "helmod_create_model",
            recipes=["electronic-circuit"],
            objective_product="electronic-circuit",
            objective_amount=60,
            time="minute",
        )
        mid = m["model_id"]
        chain = await s.call("helmod_build_chain", model_id=mid, exclude=["iron-plate", "copper-plate"])
        assert "copper-cable" in [a["recipe"] for a in chain["added"]]
        await s.call("helmod_modify", model_id=mid, action="remove_model")


@pytest.mark.anyio
async def test_code_mode_and_place_from_inventory_guards(tmp_path):
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)

        # Code Mode runs multi-step SDK logic + loops + blueprint creation in ONE call
        cm = await s.call(
            "code_mode",
            title="单次脚本体检与蓝图设计",
            script="""
            let st = status();
            say("脚本模式：检查版本并生成 2 个传送带蓝图");
            let ents = [];
            for i in 0..2 {
                ents.push(#{ name: "transport-belt", x: i, y: 0, direction: "east" });
            }
            let bp = blueprint_create(ents, "CodeMode Belts");
            #{
                version: st.game_version,
                bp_ok: bp.blueprint_string.starts_with("0"),
                count: ents.len()
            }
            """,
        )
        assert cm["ok"] is True
        assert cm["sdk_calls"] == 2
        assert cm["result"]["version"].startswith("2.")
        assert cm["result"]["bp_ok"] is True
        assert cm["result"]["count"] == 2

        # Nested code_mode and forbidden tools inside code_mode are strictly blocked
        err = await s.call_error("code_mode", script='tool("code_mode", #{ script: "1+1" })')
        assert "nested" in err.lower()
        err2 = await s.call_error("code_mode", script='tool("run_lua", #{ code: "return 1" })')
        assert "unknown tool" in err2.lower()

        # place_from_inventory strictly requires a real player with real items (no free spawning!)
        players_res = await s.call("list_players")
        if players_res:
            # Far coordinate must be rejected as out_of_reach or fog_of_war
            far = await s.call(
                "place_from_inventory",
                entities=[{"name": "transport-belt", "x": 500, "y": 500, "direction": "east"}],
                dry_run=True,
            )
            assert far["placed_count"] == 0 and far["failed_count"] == 1
            assert far["failed"][0]["reason"] in {"out_of_reach", "unexplored_fog_of_war"}

            # Locked recipe or missing item near player must be rejected
            near = await s.call(
                "place_from_inventory",
                entities=[{"name": "rocket-silo", "x": 2, "y": 2}],
                dry_run=True,
            )
            assert near["placed_count"] == 0 and near["failed_count"] == 1
            assert near["failed"][0]["reason"] in {"missing_item", "placement_blocked", "out_of_reach"}
        else:
            # Headless server with 0 players: cleanly returns "no player in the game"
            err_np = await s.call_error(
                "place_from_inventory",
                entities=[{"name": "transport-belt", "x": 2, "y": 2}],
                dry_run=True,
            )
            assert "no player" in err_np.lower()


@pytest.mark.anyio
async def test_offline_achievement_safe_mode_and_locale(tmp_path):
    from mcp import Client

    fake_data = tmp_path / "factorio-data"
    loc = fake_data / "base" / "locale" / "zh-CN"
    loc.mkdir(parents=True)
    (loc / "base.cfg").write_text(
        "[entity-name]\nassembling-machine-2=组装机2型\n[recipe-name]\nelectronic-circuit=电子电路\n",
        encoding="utf-8",
    )

    async with Client(
        _params(tmp_path / "lib", offline=True, extra_env={"FACTORIO_DATA_DIR": str(fake_data)})
    ) as client:
        tools = {t.name for t in (await client.list_tools()).tools}
        assert len(tools) == 11, f"expected 11 offline tools, got {sorted(tools)}"
        assert "blueprint_create" in tools
        assert "lookup_locale" in tools
        assert "factorio_status" not in tools
        assert "place_from_inventory" not in tools

        s = Session(client)
        # Online tools are strictly rejected (0 RCON / 0 /sc)
        err = await s.call_error("factorio_status")
        assert "offline" in err.lower()

        # Offline blueprint creation with explicit 2.1.28 version header works with 0 RCON
        bp = await s.call(
            "blueprint_create",
            label="Offline 2.1.28",
            version="2.1.28",
            entities=[{"name": "transport-belt", "x": 0, "y": 0, "direction": "east"}],
        )
        assert bp["blueprint_string"].startswith("0")
        assert bp["summary"]["game_version"] == "2.1.28"

        # Offline locale lookup works with 0 RCON
        tr = await s.call("lookup_locale", lang="zh-CN", keys=["assembling-machine-2", "electronic-circuit"])
        assert tr["resolved"]["assembling-machine-2"] == "组装机2型"
        assert tr["resolved"]["electronic-circuit"] == "电子电路"


@pytest.mark.anyio
async def test_ai_engineer_companion_live_walk_mine_craft_and_guards(tmp_path):
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        try:
            # 1. Spawn independent AI Engineer character (starts empty — zero free items!)
            sp = await s.call("ai_spawn", agent_id="test_ai", name="测试AI工程师", position={"x": 0, "y": 0})
            assert sp["unit_number"] > 0
            assert sp["inventory"] == {}

            st = await s.call("ai_status", agent_id="test_ai")
            assert st["active"] is True

            # 2. Physical walking via Factorio native pathfinder + 60-Hz tick pilot (zero teleporting & zero overshoot!)
            wk = await s.call("ai_walk_to", agent_id="test_ai", x=12, y=4, stop_distance=1.5, timeout_secs=12)
            assert wk["arrived"] is True
            assert wk.get("native_pathfinder") is True
            assert abs(wk["position"]["x"] - 12.0) <= 2.0 and abs(wk["position"]["y"] - 4.0) <= 2.0
            # Short 2.5-tile micro-step regression test (Issue #1 overshoot oscillation bug)
            wk2 = await s.call(
                "ai_walk_to",
                agent_id="test_ai",
                x=wk["position"]["x"] + 2.5,
                y=wk["position"]["y"],
                stop_distance=1.2,
                timeout_secs=6,
                hud="测试微步寻路",
            )
            assert wk2["arrived"] is True and not wk2.get("timed_out")
            assert wk2.get("path_visible") is False

            # 2b. Overhead micro-HUD: explicit state + short next-step caption + ai_status visibility
            hud_res = await s.call(
                "ai_hud",
                agent_id="test_ai",
                state="thinking",
                text="准备采集矿石建石炉",
            )
            assert hud_res["ok"] is True
            assert hud_res["hud"]["state"] == "thinking"
            assert hud_res["hud"]["text"] == "准备采集矿石建石炉"
            assert "[img=item/lab]" in hud_res["hud"]["rendered"]
            st_hud = await s.call("ai_status", agent_id="test_ai")
            assert st_hud["hud"]["text"] == "准备采集矿石建石炉"

            # 2c. 1-shot decision briefing + geometric site solver + recursive craft planner
            snap = await s.call("factory_snapshot", agent_id="test_ai")
            assert snap["agent"]["active"] is True
            assert "factory" in snap and "economy" in snap and "research" in snap and "nearest_resources" in snap

            site_area = await s.call("find_build_site", mode="area", x=0, y=0, width=6, height=6, radius=48)
            assert site_area["mode"] == "area" and site_area["found"] is True

            # Verify mining-drill ore coverage check inside find_build_site(mode="check") + ai_camera toggle!
            chk = await s.call(
                "find_build_site",
                mode="check",
                entities=[{"name": "burner-mining-drill", "x": site_area["center"]["x"], "y": site_area["center"]["y"]}],
            )
            assert chk["mode"] == "check" and chk["total"] == 1
            if chk["results"][0]["ok"]:
                assert "has_ore" in chk["results"][0] and "covered_resources" in chk["results"][0]
            cam = await s.call("ai_camera", agent_id="test_ai", follow=True)
            assert cam["ok"] is True and cam["chat_command"] == "/follow-ai [on|off|zoom]"
            await s.call("ai_camera", agent_id="test_ai", follow=False)

            plan = await s.call("craft_plan", item="stone-furnace", count=2, agent_id="test_ai")
            assert plan["recipe"] == "stone-furnace" and plan["count"] == 2
            assert "missing_from_backpack" in plan and "steps" in plan

            # 2d. True multitasking: start non-blocking walk (wait=false), run factory_snapshot in parallel while walking, then ai_wait!
            bg_tx = wk2["position"]["x"] + 6.0
            bg_ty = wk2["position"]["y"]
            bg_walk = await s.call(
                "ai_walk_to",
                agent_id="test_ai",
                x=bg_tx,
                y=bg_ty,
                stop_distance=1.5,
                timeout_secs=10,
                wait=False,
                hud="后台并行寻路中",
            )
            assert bg_walk.get("background") is True and bg_walk.get("started") is True
            # Run a read query while the AI Engineer is physically walking in-game!
            mid_snap = await s.call("factory_snapshot", agent_id="test_ai")
            assert mid_snap["agent"]["active"] is True
            waited = await s.call("ai_wait", agent_id="test_ai", until=["walk"], timeout_secs=12)
            assert waited["completed"] is True and waited["active_jobs"]["walking"] is False

            # 3. Real hand-mining from a charted resource patch (or nearby tree if seed has no ore within 24 tiles)
            res = await s.call("find_resources", position={"x": 0, "y": 0}, radius=80)
            if res["patches"]:
                stone_patches = [p for p in res["patches"] if p["name"] == "stone"]
                patch = stone_patches[0] if stone_patches else res["patches"][0]
                mn = await s.call(
                    "ai_mine",
                    agent_id="test_ai",
                    x=patch["center"]["x"],
                    y=patch["center"]["y"],
                    name=patch["name"],
                    count=5 if patch["name"] == "stone" else 2,
                    auto_walk=True,
                    timeout_secs=25,
                )
            else:
                trees = await s.call("find_entities", position={"x": 6, "y": 0}, radius=24, type="tree", limit=5)
                assert trees["entities"], "expected at least one charted ore patch or tree near spawn"
                t0 = trees["entities"][0]
                mn = await s.call(
                    "ai_mine",
                    agent_id="test_ai",
                    x=t0["position"]["x"],
                    y=t0["position"]["y"],
                    name=t0["name"],
                    count=2,
                    auto_walk=True,
                    timeout_secs=20,
                )
            assert mn["ok"] is True
            assert mn["total_gained"] >= 1, f"expected mined items, got {mn}"

            # 4. Fair-play place guard: refuses building not in AI backpack (zero free items!)
            bad_place = await s.call(
                "ai_place",
                agent_id="test_ai",
                entities=[{"name": "rocket-silo", "x": mn["position"]["x"] + 2, "y": mn["position"]["y"]}],
                auto_walk=False,
            )
            assert bad_place["placed_count"] == 0 and bad_place["failed_count"] == 1
            assert bad_place["failed"][0]["reason"] in {"missing_item", "placement_blocked"}

            # 5. Test real hand-crafting + real placing + Factorio 2.1 crafter_output/chest ai_transfer take_all!
            if mn["inventory"].get("stone", 0) >= 5:
                cr = await s.call("ai_craft", agent_id="test_ai", recipe="stone-furnace", count=1, wait=True)
                assert cr["ok"] is True and cr["completed"] is True
                assert cr["inventory"].get("stone-furnace", 0) >= 1
                # Place stone-furnace and verify Factorio 2.1 ai_transfer put + take_all works!
                free_site = await s.call(
                    "find_build_site",
                    mode="area",
                    x=mn["position"]["x"],
                    y=mn["position"]["y"],
                    width=4,
                    height=4,
                    radius=24,
                    allow_trees=False,
                )
                if free_site.get("found"):
                    pl = await s.call(
                        "ai_place",
                        agent_id="test_ai",
                        name="stone-furnace",
                        x=free_site["center"]["x"],
                        y=free_site["center"]["y"],
                        auto_walk=True,
                    )
                    assert pl["placed_count"] == 1, f"expected stone-furnace placement, got {pl}"
                    u = pl["placed"][0]["entity"]["unit_number"]
                    # Regression test: put wood/coal fuel into furnace, then take_all=True MUST NOT steal fuel!
                    if pl["placed"][0].get("remaining_in_inventory") is not None:
                        st_now = await s.call("ai_status", agent_id="test_ai")
                        fuel_item = "coal" if st_now["inventory"].get("coal", 0) >= 1 else ("wood" if st_now["inventory"].get("wood", 0) >= 1 else None)
                        if fuel_item:
                            tr_fuel = await s.call("ai_transfer", agent_id="test_ai", unit_number=u, put={fuel_item: 1})
                            assert tr_fuel["ok"] is True and tr_fuel["put"].get(fuel_item) == 1
                            tr_take = await s.call("ai_transfer", agent_id="test_ai", unit_number=u, take_all=True)
                            assert tr_take["ok"] is True
                            assert tr_take["taken"].get(fuel_item, 0) == 0, f"BUG: take_all stole fuel from furnace! {tr_take}"
                    # Also verify area sweep mode + ai_pickup work cleanly
                    sw = await s.call("ai_transfer", agent_id="test_ai", radius=20, take_all=True)
                    assert sw["ok"] is True and sw["mode"] == "sweep"
                    pk = await s.call("ai_pickup", agent_id="test_ai", duration_secs=0.25)
                    assert pk["ok"] is True
            elif mn["inventory"].get("wood", 0) >= 2:
                cr = await s.call("ai_craft", agent_id="test_ai", recipe="wooden-chest", count=1, wait=True)
                assert cr["ok"] is True and cr["completed"] is True
                assert cr["inventory"].get("wooden-chest", 0) >= 1
                pl = await s.call(
                    "ai_place",
                    agent_id="test_ai",
                    name="wooden-chest",
                    x=round(mn["position"]["x"]) + 2.5,
                    y=round(mn["position"]["y"]) + 0.5,
                    auto_walk=True,
                )
                assert pl["placed_count"] == 1
                assert pl["consumed"].get("wooden-chest") == 1
                u = pl["placed"][0]["entity"]["unit_number"]
                # Put 1 item into chest then take_all back -> verifies Factorio 2.1 ai_transfer bug fix!
                any_item = next((k for k, v in cr["inventory"].items() if v >= 1 and k != "wooden-chest"), None)
                if any_item:
                    tr_put = await s.call("ai_transfer", agent_id="test_ai", unit_number=u, put={any_item: 1})
                    assert tr_put["ok"] is True and tr_put["put"].get(any_item) == 1
                    tr_take = await s.call("ai_transfer", agent_id="test_ai", unit_number=u, take_all=True)
                    assert tr_take["ok"] is True and tr_take["taken"].get(any_item) == 1

            # 6. Fair-play research guard (rejects locked or already-researched tech; allows legal researchable tech)
            locked = await s.call("ai_research", technology="rocket-silo", op="start")
            assert locked["ok"] is False and locked["reason"] in {"prerequisites_not_met", "already_researched"}
            rs = await s.call("research_status")
            if rs.get("researchable"):
                tname = rs["researchable"][0]["name"]
                ok_tech = await s.call("ai_research", technology=tname, op="start")
                assert ok_tech["ok"] is True and ok_tech["current_research"] == tname
                await s.call("ai_research", op="clear")

            # 7. Fair-play ghost blueprint planning (zero free real entities!)
            bp = await s.call(
                "blueprint_create",
                label="Ghost Belt",
                entities=[{"name": "transport-belt", "x": 0, "y": 0, "direction": "east"}],
            )
            gh = await s.call(
                "ai_place_ghosts",
                blueprint_string=bp["blueprint_string"],
                x=round(mn["position"]["x"]) + 4.5,
                y=round(mn["position"]["y"]) + 4.5,
            )
            assert gh["ok"] is True
        finally:
            await s.call("ai_spawn", agent_id="test_ai", dismiss=True)


@pytest.mark.anyio
async def test_read_only_mode_drops_helmod_writes(tmp_path):
    from mcp import Client

    async with Client(_params(tmp_path, read_only=True)) as client:
        tools = {t.name for t in (await client.list_tools()).tools}
        assert len(tools) == 46
        assert "helmod_list_models" in tools
        assert "factory_snapshot" in tools
        assert "find_build_site" in tools
        assert "craft_plan" in tools
        assert "ai_status" in tools
        assert "ai_spawn" not in tools
        assert "ai_walk_to" not in tools
        assert "ai_wait" not in tools
        assert "code_mode" in tools
        assert "lookup_locale" in tools
        assert "helmod_create_model" not in tools
        assert "place_from_inventory" not in tools
        assert not (FORBIDDEN_TOOLS & tools)

        # Even inside code_mode, write tools remain strictly blocked in read-only mode
        s = Session(client)
        err = await s.call_error("code_mode", script='place("transport-belt", 1, 1)')
        assert "read-only" in err.lower()


@pytest.mark.anyio
async def test_strict_code_mode_enforces_script_batching(tmp_path):
    from mcp import Client

    async with Client(
        _params(tmp_path, read_only=False, extra_env={"FACTORIO_MCP_STRICT_CODE_MODE": "1"})
    ) as client:
        tool_list = (await client.list_tools()).tools
        assert tool_list[0].name == "code_mode"
        tools = {t.name for t in tool_list}
        assert len(tools) == 60, f"expected 60 tools in strict-code-mode, got {len(tools)}"
        for hidden in ("ai_walk_to", "ai_mine", "ai_craft", "ai_place", "ai_rotate", "ai_configure", "ai_transfer", "ai_pickup", "place_from_inventory"):
            assert hidden not in tools
        assert {"code_mode", "factory_snapshot", "find_build_site", "craft_plan", "ai_spawn", "ai_status", "ai_hud"} <= tools

        s = Session(client)
        # Direct top-level call to a hidden single-step action tool is cleanly rejected with guidance
        err = await s.call_error("ai_walk_to", x=2, y=2)
        assert "strict-code-mode" in err.lower() and "code_mode" in err.lower()

        # Inside code_mode, physical SDK calls work seamlessly!
        cm = await s.call(
            "code_mode",
            title="strict-code-mode batch test",
            script='let snap = snapshot(); #{ tick: snap.tick, has_agent: snap.agent != () }',
        )
        assert cm["ok"] is True and cm["result"]["tick"] >= 0


def _raw_rcon_exec(cmd: str) -> str:
    import socket
    import struct

    host, port_s, password = TARGET.split(":", 2)
    sock = socket.create_connection((host, int(port_s)), timeout=10)
    try:
        def _send(rid: int, rtype: int, body: str) -> None:
            payload = struct.pack("<ii", rid, rtype) + body.encode("utf-8") + b"\x00\x00"
            sock.sendall(struct.pack("<i", len(payload)) + payload)

        def _recv() -> str:
            hdr = b""
            while len(hdr) < 4:
                chunk = sock.recv(4 - len(hdr))
                assert chunk, "RCON closed"
                hdr += chunk
            sz = struct.unpack("<i", hdr)[0]
            buf = b""
            while len(buf) < sz:
                chunk = sock.recv(sz - len(buf))
                assert chunk, "RCON closed mid-packet"
                buf += chunk
            return buf[8:-2].decode("utf-8", "replace")

        _send(1, 3, password)
        _recv()
        _send(2, 2, cmd)
        return _recv()
    finally:
        sock.close()


@pytest.mark.anyio
async def test_power_networks_multi_grid_and_fluid_diagnosis(tmp_path):
    """Regression test for v0.7.2 live fixes:
    1) Factorio 2.1 power_networks must not drop consecutive-ID electric networks
       (1-based electric_network_id vs 0-based LuaElectricSubNetwork.id collision).
    2) Factorio 2.1 factory_health_check & factory_snapshot must report real fluids
       and distinguish disconnected boilers from pipe-connected empty boilers.
    3) Repeated factory_health_check calls with stream FX enabled must not error.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        before_nets = await s.call("power_networks")
        base_ids = {n["network_id"] for n in before_nets["networks"]}

        setup_lua = """/silent-command local s = game.surfaces[1]
local p1_pos = s.find_non_colliding_position("small-electric-pole", {80, 80}, 40, 1)
local p1 = s.create_entity{name="small-electric-pole", position=p1_pos, force="player"}
local p2_pos = s.find_non_colliding_position("small-electric-pole", {p1_pos.x + 20, p1_pos.y}, 40, 1)
local p2 = s.create_entity{name="small-electric-pole", position=p2_pos, force="player"}
local b1_pos = s.find_non_colliding_position("boiler", {80, 110}, 40, 1)
local b1 = s.create_entity{name="boiler", position=b1_pos, force="player"}
b1.insert{name="coal", count=5}
local b2_pos = s.find_non_colliding_position("boiler", {b1_pos.x + 12, b1_pos.y}, 40, 1)
local b2 = s.create_entity{name="boiler", position=b2_pos, force="player"}
b2.insert{name="coal", count=5}
local pp = s.create_entity{name="pipe", position={b2_pos.x + 2, b2_pos.y + 0.5}, force="player"}
local a1_pos = s.find_non_colliding_position("assembling-machine-1", {b1_pos.x, b1_pos.y + 12}, 40, 1)
local a1 = s.create_entity{name="assembling-machine-1", position=a1_pos, force="player", recipe="iron-gear-wheel"}
local a2_pos = s.find_non_colliding_position("assembling-machine-1", {a1_pos.x + 3.5, a1_pos.y}, 40, 1)
local a2 = s.create_entity{name="assembling-machine-1", position=a2_pos, force="player", recipe="iron-gear-wheel"}
storage.__mcp_test_v072 = {p1, p2, b1, b2, pp, a1, a2}
rcon.print(helpers.table_to_json({
  p1_nid = p1.electric_network_id,
  p2_nid = p2.electric_network_id,
  b1_u = b1.unit_number,
  b2_u = b2.unit_number,
  has_pipe = (pp ~= nil),
  has_unpowered = (a1 ~= nil and a2 ~= nil)
}))"""
        info = json.loads(_raw_rcon_exec(setup_lua))
        try:
            assert info["has_pipe"] is True
            assert info["has_unpowered"] is True
            assert info["p1_nid"] != info["p2_nid"]

            # 1) power_networks MUST report BOTH new isolated networks (never drop consecutive IDs)
            after_nets = await s.call("power_networks")
            after_ids = {n["network_id"] for n in after_nets["networks"]}
            assert info["p1_nid"] in after_ids, f"dropped network {info['p1_nid']}: {after_nets}"
            assert info["p2_nid"] in after_ids, f"dropped network {info['p2_nid']}: {after_nets}"
            assert len(after_ids - base_ids) >= 2

            # 2) factory_health_check (run twice to exercise FX clustering + dedup/replacement) + fluid_diagnosis
            fh1 = await s.call("factory_health_check", sample_limit=20)
            fh2 = await s.call("factory_health_check", sample_limit=20)
            by_issue = {row["status"]: row["samples"] for row in fh2["machines"]["by_issue"]}
            nif_samples = {e["unit_number"]: e for e in by_issue.get("no_input_fluid", [])}
            assert info["b1_u"] in nif_samples and info["b2_u"] in nif_samples, f"missing boilers in {fh1}"

            unpiped = nif_samples[info["b1_u"]]
            piped = nif_samples[info["b2_u"]]
            assert unpiped["fluids"] == {}, f"expected empty dict fluids in 2.1, got {unpiped}"
            assert unpiped["fluid_diagnosis"]["likely_cause"] == "disconnected_no_pipe_attached"
            assert "water" in unpiped["fluid_diagnosis"]["missing_fluids"]
            assert piped["fluid_diagnosis"]["likely_cause"] == "connected_but_upstream_empty"
            assert "pipe" in piped["fluid_diagnosis"]["connected_neighbors"]

            # 3) factory_snapshot also includes fluid_diagnosis & actionable hints (fluid + no_power)
            snap = await s.call("factory_snapshot", sample_limit=20)
            stalled_by_u = {e["unit_number"]: e for e in snap["factory"]["actionable_stalled"]}
            if info["b1_u"] in stalled_by_u:
                assert stalled_by_u[info["b1_u"]]["fluid_diagnosis"]["likely_cause"] == "disconnected_no_pipe_attached"
            assert any("no_input_fluid" in h for h in snap["hints"])
            assert any("no_power" in h for h in snap["hints"]), f"expected no_power hint, got {snap['hints']}"
        finally:
            _raw_rcon_exec(
                "/silent-command if storage.__mcp_test_v072 then "
                "for _, e in pairs(storage.__mcp_test_v072) do if e and e.valid then e.destroy() end end "
                "storage.__mcp_test_v072 = nil end"
            )


@pytest.mark.anyio
async def test_v073_hud_localization_aliases_and_replace_existing(tmp_path):
    """Regression test for v0.7.3 live fixes:
    1) recipe_info accepts common LLM parameter aliases (name, names, recipe_name, array recipe).
    2) render_map oversized area cleanly errors with max radius hint and zero stray FX crash.
    3) Micro-HUD localizes leaked English prototype/zone tokens (coal/iron/copper, gun-turret, tree-07).
    4) ai_place accepts nested position:{x,y} and fair-play replace_existing=True (own-force pickup + item conservation).
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)

        # 1) recipe_info aliases (eliminates Issue #1 #1 error spike)
        r_name = await s.call("recipe_info", name="iron-gear-wheel")
        assert r_name["recipe"]["name"] == "iron-gear-wheel"
        r_names = await s.call("recipe_info", names=["iron-gear-wheel", "iron-plate"])
        assert "iron-gear-wheel" in r_names["recipes"]
        assert "iron-plate" in r_names["recipes"]
        r_arr = await s.call("recipe_info", recipe=["electronic-circuit"])
        assert "electronic-circuit" in r_arr["recipes"]

        # 2) render_map oversized area returns actionable radius guidance
        rm_err = await s.call_error("render_map", position={"x": 0, "y": 0}, radius=120)
        assert "radius <=" in rm_err

        # 3) Micro-HUD localization + ai_place nested position & fair-play replace_existing
        try:
            await s.call("ai_spawn", agent_id="test_v073", name="测试AI", position={"x": 0, "y": 0})
            h1 = await s.call("ai_hud", agent_id="test_v073", state="working", text="巡检 coal/iron/copper")
            assert h1["hud"]["text"] == "巡检 煤矿/铁矿/铜矿", f"unexpected hud: {h1}"
            h2 = await s.call("ai_hud", agent_id="test_v073", state="working", text="手搓 gun-turret ×4")
            assert h2["hud"]["text"] == "手搓 机枪炮塔 ×4", f"unexpected hud: {h2}"
            h3 = await s.call("ai_hud", agent_id="test_v073", state="working", text="清理 tree-07")
            assert h3["hud"]["text"] == "清理 树木", f"unexpected hud: {h3}"

            # Give test agent 2 transport-belts + 1 underground-belt in controlled test harness to test replace_existing
            # (strictly test-only RCON setup; verifies zero-cheat item conservation in ai_place)
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local rec = storage.__factorio_mcp_agents["test_v073"] '
                    "local c = rec.entity local s = c.surface "
                    'local p = s.find_non_colliding_position("transport-belt", {c.position.x + 2, c.position.y}, 8, 1) '
                    'c.get_main_inventory().insert{name="transport-belt", count=1} '
                    'c.get_main_inventory().insert{name="underground-belt", count=1} '
                    "rcon.print(helpers.table_to_json({x=p.x, y=p.y}))"
                )
            )
            tx, ty = setup["x"], setup["y"]

            # Place belt using nested position: {x, y}
            p1 = await s.call(
                "ai_place",
                agent_id="test_v073",
                name="transport-belt",
                position={"x": tx, "y": ty},
                direction="east",
                auto_walk=True,
            )
            assert p1["placed_count"] == 1, f"nested position place failed: {p1}"

            # Without replace_existing, placing underground-belt at same tile is blocked
            p_blocked = await s.call(
                "ai_place",
                agent_id="test_v073",
                entities=[{"name": "underground-belt", "position": {"x": tx, "y": ty}, "direction": "east"}],
                auto_walk=False,
            )
            assert p_blocked["placed_count"] == 0 and p_blocked["failed"][0]["reason"] == "placement_blocked"

            # With replace_existing=True, AI Engineer fairly picks up the belt into its backpack & places underground-belt
            p_rep = await s.call(
                "ai_place",
                agent_id="test_v073",
                entities=[
                    {
                        "name": "underground-belt",
                        "position": {"x": tx, "y": ty},
                        "direction": "east",
                        "replace_existing": True,
                    }
                ],
                auto_walk=False,
            )
            assert p_rep["placed_count"] == 1, f"replace_existing failed: {p_rep}"
            assert p_rep["placed"][0]["replaced"][0]["name"] == "transport-belt"
            # Item conservation check: the replaced transport-belt MUST be back in the AI Engineer's backpack!
            st_after = await s.call("ai_status", agent_id="test_v073")
            assert st_after["inventory"].get("transport-belt", 0) == 1, f"belt not conserved in backpack: {st_after}"
            assert st_after["inventory"].get("underground-belt", 0) == 0

            # Clean up the placed test underground-belt
            u = p_rep["placed"][0]["entity"]["unit_number"]
            _raw_rcon_exec(
                f"/silent-command for _, e in pairs(game.surfaces[1].find_entities_filtered{{force='player'}}) "
                f"do if e.valid and e.unit_number == {u} then e.destroy() break end end"
            )
        finally:
            await s.call("ai_spawn", agent_id="test_v073", dismiss=True)


@pytest.mark.anyio
async def test_v074_underground_type_ghost_inherit_rotate_and_sidestep(tmp_path):
    """Regression test for v0.7.4 P0 zero-cheat fixes:
    1) ai_place natively supports `type` ('input'|'output') + aliases for underground-belt and reports pairing.
    2) ai_place over a same-tile blueprint ghost inherits `direction` and `type='output'` (no silent reset to input).
    3) ai_rotate fairly rotates belts/inserters (CW/CCW/target direction) and flips underground belts via native R-key,
       including via code_mode, and enforces own-force/reach guards.
    4) ai_place auto-sidesteps cleanly when blocked solely by the AI Engineer's own character.
    5) find_entities & render_map surface underground belt `type` and pairing; count_entities handles item names cleanly.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)

        # 5b) count_entities with an item prototype (not an entity) returns 0 cleanly without Lua error
        ce = await s.call("count_entities", name="firearm-magazine")
        assert ce["total"] == 0 and "note" in ce

        placed_units: list[int] = []
        try:
            # Find a clear area and spawn test agent with real test items in backpack
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("assembling-machine-1", {95, 95}, 40, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
                )
            )
            bx, by = setup["bx"], setup["by"]

            await s.call("ai_spawn", agent_id="test_v074", name="测试AI", position={"x": bx, "y": by - 3.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v074"].entity '
                'local inv = c.get_main_inventory() '
                'inv.insert{name="underground-belt", count=4} '
                'inv.insert{name="transport-belt", count=2} '
                'inv.insert{name="wooden-chest", count=1} '
                'inv.insert{name="inserter", count=2} '
                'inv.insert{name="small-electric-pole", count=1} '
                f'c.surface.create_entity{{name="entity-ghost", inner_name="underground-belt", position={{{bx + 3}, {by + 2}}}, direction=defines.direction.east, type="output", force="player"}} '
            )

            # 1) Place paired underground-belt input + output using explicit type & alias
            p_pair = await s.call(
                "ai_place",
                agent_id="test_v074",
                entities=[
                    {"name": "underground-belt", "x": bx, "y": by, "direction": "east", "type": "input"},
                    {"name": "underground-belt", "x": bx + 3, "y": by, "direction": "east", "underground_type": "output"},
                ],
                auto_walk=True,
            )
            assert p_pair["placed_count"] == 2, f"underground pair failed: {p_pair}"
            e_in = p_pair["placed"][0]["entity"]
            e_out = p_pair["placed"][1]["entity"]
            placed_units.extend([e_in["unit_number"], e_out["unit_number"]])
            assert e_in["belt_to_ground_type"] == "input" and e_in["direction"] == "east"
            assert e_out["belt_to_ground_type"] == "output" and e_out["direction"] == "east"
            assert e_out.get("underground_neighbour", {}).get("unit_number") == e_in["unit_number"]

            # 5a) find_entities & render_map expose belt_to_ground_type and pairing!
            fe = await s.call(
                "find_entities",
                name="underground-belt",
                position={"x": bx + 1.5, "y": by},
                radius=4,
                details=True,
            )
            by_u = {e["unit_number"]: e for e in fe["entities"]}
            assert by_u[e_out["unit_number"]]["belt_to_ground_type"] == "output"
            assert by_u[e_out["unit_number"]]["underground_neighbour"]["unit_number"] == e_in["unit_number"]

            rm = await s.call("render_map", position={"x": bx + 1.5, "y": by}, radius=5)
            ug_list = {u["unit_number"]: u for u in rm.get("underground_belts", [])}
            assert ug_list[e_out["unit_number"]]["type"] == "output"
            assert ug_list[e_out["unit_number"]]["paired"] is True

            # 2) Build over an `output` blueprint ghost WITHOUT specifying direction/type -> must inherit BOTH!
            p_ghost = await s.call(
                "ai_place",
                agent_id="test_v074",
                name="underground-belt",
                x=bx + 3,
                y=by + 2,
                auto_walk=True,
            )
            assert p_ghost["placed_count"] == 1, f"ghost inherit place failed: {p_ghost}"
            eg = p_ghost["placed"][0]["entity"]
            placed_units.append(eg["unit_number"])
            assert p_ghost["placed"][0].get("inherited_from_ghost") is True
            assert eg["direction"] == "east" and eg["belt_to_ground_type"] == "output", f"ghost type lost: {p_ghost}"

            # 3) ai_rotate: flip underground-belt pair (R key) + rotate transport-belt to target direction + code_mode
            rot_ug = await s.call("ai_rotate", agent_id="test_v074", unit_number=e_out["unit_number"])
            assert rot_ug["ok"] is True and rot_ug["rotated"] is True
            assert rot_ug["entity"]["before_belt_to_ground_type"] == "output"
            assert rot_ug["entity"]["belt_to_ground_type"] == "input"
            assert rot_ug["entity"]["direction"] == "west"

            p_belt = await s.call(
                "ai_place",
                agent_id="test_v074",
                name="transport-belt",
                x=bx,
                y=by + 2,
                direction="north",
                auto_walk=True,
            )
            assert p_belt["placed_count"] == 1
            bu = p_belt["placed"][0]["entity"]["unit_number"]
            placed_units.append(bu)

            # Rotate transport-belt north -> west using target direction
            rot_b = await s.call("ai_rotate", agent_id="test_v074", unit_number=bu, direction="west")
            assert rot_b["ok"] is True and rot_b["entity"]["direction"] == "west"

            # Rotate transport-belt CCW (Shift+R): west -> south via code_mode `ai_rotate`
            cm_rot = await s.call(
                "code_mode",
                title="v0.7.4 ai_rotate code_mode test",
                script=f'ai_rotate({bu}, #{{ agent_id: "test_v074", reverse: true }})',
            )
            assert cm_rot["ok"] is True and cm_rot["result"]["entity"]["direction"] == "south"

            # 4) Self-character sidestep: walk onto (bx + 1.5, by + 4.5), then place wooden-chest right on own feet!
            await s.call("ai_walk_to", agent_id="test_v074", x=bx + 1.0, y=by + 4.0, stop_distance=0.4)
            st_self = await s.call("ai_status", agent_id="test_v074")
            cx, cy = st_self["position"]["x"], st_self["position"]["y"]
            tx_self, ty_self = round(cx - 0.5) + 0.5, round(cy - 0.5) + 0.5
            p_self = await s.call(
                "ai_place",
                agent_id="test_v074",
                name="wooden-chest",
                x=tx_self,
                y=ty_self,
                auto_walk=True,
            )
            assert p_self["placed_count"] == 1, f"self-sidestep place failed: {p_self}"
            placed_units.append(p_self["placed"][0]["entity"]["unit_number"])

            # 6) Electric pole coverage warning on ai_place: unpowered inserter -> powered=False + unpowered_count=1;
            #    after placing a nearby pole, a second inserter reports powered=True with no unpowered_count.
            p_unpow = await s.call(
                "ai_place",
                agent_id="test_v074",
                name="inserter",
                x=bx - 2,
                y=by + 2,
                direction="east",
                auto_walk=True,
            )
            assert p_unpow["placed_count"] == 1, f"unpowered inserter place failed: {p_unpow}"
            e_unpow = p_unpow["placed"][0]["entity"]
            placed_units.append(e_unpow["unit_number"])
            assert e_unpow.get("powered") is False, f"expected powered=False: {p_unpow}"
            assert e_unpow.get("power_warning") == "no_electric_pole_coverage"
            assert p_unpow.get("unpowered_count") == 1 and "power_hint" in p_unpow

            p_pole = await s.call(
                "ai_place",
                agent_id="test_v074",
                name="small-electric-pole",
                x=bx - 2,
                y=by + 1,
                auto_walk=True,
            )
            assert p_pole["placed_count"] == 1, f"pole place failed: {p_pole}"
            placed_units.append(p_pole["placed"][0]["entity"]["unit_number"])
            assert "powered" not in p_pole["placed"][0]["entity"]

            p_pow = await s.call(
                "ai_place",
                agent_id="test_v074",
                name="inserter",
                x=bx - 2,
                y=by,
                direction="east",
                auto_walk=True,
            )
            assert p_pow["placed_count"] == 1, f"powered inserter place failed: {p_pow}"
            e_pow = p_pow["placed"][0]["entity"]
            placed_units.append(e_pow["unit_number"])
            assert e_pow.get("powered") is True, f"expected powered=True near pole: {p_pow}"
            assert "power_warning" not in e_pow and "unpowered_count" not in p_pow
        finally:
            if placed_units:
                id_set = ",".join(f"[{u}]=true" for u in placed_units)
                _raw_rcon_exec(
                    f"/silent-command local kill = {{{id_set}}} "
                    "for _, e in pairs(game.surfaces[1].find_entities_filtered{force='player'}) "
                    "do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end"
                )
            await s.call("ai_spawn", agent_id="test_v074", dismiss=True)


@pytest.mark.anyio
async def test_v075_ai_configure_and_power_island_warnings(tmp_path):
    """Live server verification of v0.7.5 features:
    1) ai_configure sets/clears chest bar in-place WITHOUT mining or losing chest contents,
    2) ai_configure changes assembler recipe in-place with 100% ingredient refund to AI backpack & rejects locked recipes,
    3) ai_configure sets inserter filters/mode/stack override & splitter priorities/filter (plus batch & code_mode),
    4) ai_place same-name collision returns ai_configure hint; blocked_by returns structured force/status/ammo_count/minable,
    5) ai_mine on a single own-force belt (even without count=1) removes ONLY that belt and leaves adjacent belts untouched,
    6) ai_place, factory_health_check & factory_snapshot detect isolated unpowered pole islands (while ignoring bare poles in health_check).
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        placed_units = []
        extra_units = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {95, 95}, 60, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'local bp = s.find_non_colliding_position("small-electric-pole", {bx - 16, by - 12}, 20, 1) '
                    'local tp = s.find_non_colliding_position("gun-turret", {bx + 1, by + 2}, 12, 1) '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, bare_x=math.floor(bp.x)+0.5, bare_y=math.floor(bp.y)+0.5, tur_x=math.floor(tp.x), tur_y=math.floor(tp.y)}))'
                )
            )
            bx, by = float(setup["bx"]), float(setup["by"])
            bare_x, bare_y = float(setup["bare_x"]), float(setup["bare_y"])
            tur_x, tur_y = float(setup["tur_x"]), float(setup["tur_y"])

            await s.call("ai_spawn", agent_id="test_v075", name="测试配置AI", position={"x": bx, "y": by - 3.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v075"].entity '
                'c.insert{name="wooden-chest",count=4} '
                'c.insert{name="assembling-machine-1",count=2} '
                'c.insert{name="inserter",count=2} '
                'c.insert{name="splitter",count=2} '
                'c.insert{name="small-electric-pole",count=4} '
                'c.insert{name="transport-belt",count=4} '
                'c.insert{name="gun-turret",count=2} '
                'c.insert{name="stone-furnace",count=2} '
                'c.insert{name="iron-plate",count=10}'
            )

            # 1) Place a wooden chest, put real iron plates inside, then set bar=4 in-place (zero mining!)
            p_ch = await s.call("ai_place", agent_id="test_v075", name="wooden-chest", x=bx, y=by, auto_walk=True)
            assert p_ch["placed_count"] == 1, f"chest place failed: {p_ch}"
            ch_u = p_ch["placed"][0]["entity"]["unit_number"]
            placed_units.append(ch_u)

            await s.call("ai_transfer", agent_id="test_v075", unit_number=ch_u, put={"iron-plate": 6})
            cfg_bar = await s.call("ai_configure", agent_id="test_v075", unit_number=ch_u, bar=4)
            assert cfg_bar.get("ok") is True, f"ai_configure bar=4 failed: {cfg_bar}"
            assert cfg_bar["entity"]["bar"] == 4 and cfg_bar["entity"]["unit_number"] == ch_u
            # Verify the 6 iron plates stayed untouched inside the chest!
            det_ch = await s.call("inspect_entity", unit_number=ch_u)
            assert det_ch["inventories"]["chest"]["iron-plate"] == 6, f"chest contents altered: {det_ch}"

            # Same-name ai_place collision should suggest ai_configure
            p_dup = await s.call("ai_place", agent_id="test_v075", name="wooden-chest", x=bx, y=by, bar=2, auto_walk=True)
            assert p_dup["failed_count"] == 1 and "ai_configure" in (p_dup["failed"][0].get("hint") or "")

            # Clear bar back to uncapped
            cfg_unbar = await s.call("ai_configure", agent_id="test_v075", unit_number=ch_u, clear_bar=True)
            assert cfg_unbar.get("ok") is True and cfg_unbar["entity"].get("bar") is None

            # 2) Assembler in-place recipe swap refunds loaded ingredients to AI backpack & blocks locked recipes
            p_asm = await s.call(
                "ai_place",
                agent_id="test_v075",
                name="assembling-machine-1",
                x=bx + 4,
                y=by,
                recipe="iron-gear-wheel",
                auto_walk=True,
            )
            assert p_asm["placed_count"] == 1, f"assembler place failed: {p_asm}"
            asm_u = p_asm["placed"][0]["entity"]["unit_number"]
            placed_units.append(asm_u)
            await s.call("ai_transfer", agent_id="test_v075", unit_number=asm_u, put={"iron-plate": 4})

            st_before = await s.call("ai_status", agent_id="test_v075")
            iron_before = st_before["inventory"].get("iron-plate", 0)
            cfg_rec = await s.call("ai_configure", agent_id="test_v075", unit_number=asm_u, recipe="copper-cable")
            assert cfg_rec.get("ok") is True and cfg_rec["entity"]["recipe"] == "copper-cable", f"recipe swap failed: {cfg_rec}"
            assert (cfg_rec.get("refunded_items") or {}).get("iron-plate") == 4, f"expected 4 iron-plate refunded: {cfg_rec}"
            st_after = await s.call("ai_status", agent_id="test_v075")
            assert st_after["inventory"].get("iron-plate", 0) == iron_before + 4

            # Reject locked/disabled recipe cleanly (vanilla `loader` is always disabled)
            cfg_locked = await s.call("ai_configure", agent_id="test_v075", unit_number=asm_u, recipe="loader")
            assert cfg_locked.get("ok") is False and cfg_locked.get("reason") == "recipe_locked"

            # 3) Inserter filters + splitter priorities via batch ai_configure and code_mode helper
            p_batch = await s.call(
                "ai_place",
                agent_id="test_v075",
                entities=[
                    {"name": "inserter", "x": bx - 3, "y": by, "direction": "east"},
                    {"name": "splitter", "x": bx - 3, "y": by + 3, "direction": "north"},
                ],
                auto_walk=True,
            )
            assert p_batch["placed_count"] == 2, f"inserter/splitter place failed: {p_batch}"
            ins_u = p_batch["placed"][0]["entity"]["unit_number"]
            sp_u = p_batch["placed"][1]["entity"]["unit_number"]
            placed_units.extend([ins_u, sp_u])

            cfg_batch = await s.call(
                "ai_configure",
                agent_id="test_v075",
                targets=[
                    {"unit_number": ins_u, "filters": ["coal"], "filter_mode": "blacklist", "override_stack_size": 1},
                    {"unit_number": sp_u, "input_priority": "left", "output_priority": "right", "splitter_filter": "iron-plate"},
                ],
            )
            assert cfg_batch.get("ok") is True and cfg_batch.get("configured_count") == 2, f"batch configure failed: {cfg_batch}"
            e_ins = cfg_batch["results"][0]["entity"]
            e_sp = cfg_batch["results"][1]["entity"]
            assert e_ins["use_filters"] is True and e_ins["filter_mode"] == "blacklist" and e_ins["override_stack_size"] == 1
            assert e_ins["filters"] == ["coal"]
            assert e_sp["input_priority"] == "left" and e_sp["output_priority"] == "right" and e_sp["splitter_filter"] == "iron-plate"

            cm_cfg = await s.call(
                "code_mode",
                title="v0.7.5 ai_configure code_mode test",
                script=f'ai_configure({ch_u}, #{{ agent_id: "test_v075", bar: 2 }})',
            )
            assert cm_cfg["ok"] is True and cm_cfg["result"]["entity"]["bar"] == 2, f"code_mode ai_configure failed: {cm_cfg}"

            # 4) ai_mine precision: place 3 adjacent belts and mine ONLY the middle belt (default count=5 must NOT touch neighbors!)
            p_belts = await s.call(
                "ai_place",
                agent_id="test_v075",
                entities=[
                    {"name": "transport-belt", "x": bx - 1, "y": by + 5, "direction": "east"},
                    {"name": "transport-belt", "x": bx, "y": by + 5, "direction": "east"},
                    {"name": "transport-belt", "x": bx + 1, "y": by + 5, "direction": "east"},
                ],
                auto_walk=True,
            )
            assert p_belts["placed_count"] == 3, f"belt row place failed: {p_belts}"
            b_left = p_belts["placed"][0]["entity"]["unit_number"]
            b_mid = p_belts["placed"][1]["entity"]["unit_number"]
            b_right = p_belts["placed"][2]["entity"]["unit_number"]
            placed_units.extend([b_left, b_mid, b_right])

            mined_mid = await s.call("ai_mine", agent_id="test_v075", x=bx, y=by + 5, auto_walk=True)
            assert mined_mid.get("ok") is True and mined_mid.get("single_entity") is True, f"exact belt mine failed: {mined_mid}"
            assert mined_mid.get("total_gained") == 1 and mined_mid["gained"].get("transport-belt") == 1, f"mined neighbors!: {mined_mid}"
            rem_belts = await s.call(
                "find_entities",
                name="transport-belt",
                area={"left_top": {"x": bx - 2, "y": by + 4}, "right_bottom": {"x": bx + 2, "y": by + 6}},
            )
            rem_units = {e["unit_number"] for e in rem_belts.get("entities") or []}
            assert b_left in rem_units and b_right in rem_units and b_mid not in rem_units, f"adjacent belts damaged: {rem_belts}"

            # 5) Structured blocked_by details on ai_place (e.g. empty gun-turret blocking a stone-furnace)
            p_tur = await s.call("ai_place", agent_id="test_v075", name="gun-turret", x=tur_x, y=tur_y, auto_walk=True)
            assert p_tur["placed_count"] == 1, f"turret place failed: {p_tur}"
            tur_u = p_tur["placed"][0]["entity"]["unit_number"]
            placed_units.append(tur_u)

            p_blk = await s.call("ai_place", agent_id="test_v075", name="stone-furnace", x=tur_x, y=tur_y, auto_walk=True)
            assert p_blk["failed_count"] == 1, f"expected blocked furnace: {p_blk}"
            blk0 = (p_blk["failed"][0].get("blocked_by") or [{}])[0]
            assert blk0.get("name") == "gun-turret" and blk0.get("ammo_count") == 0 and blk0.get("minable") is True, (
                f"expected structured turret blocker details, got: {p_blk['failed'][0]}"
            )
            assert blk0.get("force") == "player" and blk0.get("status") == "no_ammo", f"missing force/status: {blk0}"
            assert "ai_mine" in (p_blk["failed"][0].get("hint") or ""), f"missing cleanup hint: {p_blk['failed'][0]}"

            # 6) Power island warning: place an isolated pole next to our assembler (unpowered) and a bare pole far away
            p_isl = await s.call("ai_place", agent_id="test_v075", name="small-electric-pole", x=bx + 4, y=by + 2, auto_walk=True)
            assert p_isl["placed_count"] == 1
            isl_ent = p_isl["placed"][0]["entity"]
            isl_u = isl_ent["unit_number"]
            placed_units.append(isl_u)
            assert isl_ent.get("grid_has_power") is False and isl_ent.get("grid_warning") == "unpowered_island", (
                f"expected unpowered_island grid_warning on isolated pole: {p_isl}"
            )
            assert isl_ent["electric_network_id"] in (p_isl.get("unpowered_island_networks") or []), (
                f"expected unpowered_island_networks summary: {p_isl}"
            )
            assert "grid_hint" in p_isl, f"expected grid_hint in summary: {p_isl}"

            p_bare = await s.call("ai_place", agent_id="test_v075", name="small-electric-pole", x=bare_x, y=bare_y, auto_walk=True)
            assert p_bare["placed_count"] == 1
            bare_u = p_bare["placed"][0]["entity"]["unit_number"]
            bare_pos = p_bare["placed"][0]["entity"]["position"]
            placed_units.append(bare_u)

            # Check factory_health_check detects the unpowered island (and does NOT flag the bare pole!)
            await asyncio.sleep(0.15)
            health = await s.call("factory_health_check")
            pw = health.get("power_warnings") or []
            isl_warns = [w for w in pw if w.get("reason") == "unpowered_island" and w.get("stalled_consumers", 0) >= 1]
            assert len(isl_warns) >= 1, f"expected unpowered_island power_warning, got: {pw}"
            assert isl_warns[0]["satisfaction_pct"] == 0.0
            for w in pw:
                wp = w.get("position") or {}
                assert not (abs(wp.get("x", 9999) - bare_pos["x"]) < 1.0 and abs(wp.get("y", 9999) - bare_pos["y"]) < 1.0), (
                    f"bare pole should not trigger power_warning: {w}"
                )

            snap = await s.call("factory_snapshot")
            epow = snap["economy"]["power"]
            assert epow.get("unpowered_islands", 0) >= 1 and epow["min_satisfaction"] == 0.0, f"snapshot power missed unpowered island: {epow}"
        finally:
            all_kill = placed_units + extra_units
            if all_kill:
                id_set = ",".join(f"[{u}]=true" for u in all_kill)
                _raw_rcon_exec(
                    f"/silent-command local kill = {{{id_set}}} "
                    "for _, e in pairs(game.surfaces[1].find_entities_filtered{force='player'}) "
                    "do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end"
                )
            await s.call("ai_spawn", agent_id="test_v075", dismiss=True)

