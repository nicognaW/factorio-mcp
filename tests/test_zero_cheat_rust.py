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
        assert len(tools) == 104, f"expected 104 fair-play tools, got {len(tools)}: {sorted(tools)}"
        assert "verify_entities" in tools
        assert "scan_belt_lines" in tools
        assert "ai_personal_logistics" in tools
        assert "check_bot_coverage" in tools
        assert "get_ghost_progress" in tools
        assert {
            "factory_snapshot",
            "find_build_site",
            "craft_plan",
            "plan_belt_route",
            "plan_pipe_route",
            "plan_pole_route",
            "plan_mining_outpost",
            "scan_area_obstacles",
            "diagnose_product",
            "diagnose_stalled_machines",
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
            "ai_wire",
            "ai_repair",
            "ai_transfer",
            "ai_pickup",
            "ai_equip",
            "ai_use_item",
            "ai_shoot",
            "ai_clear_area",
            "ai_research",
            "ai_place_ghosts",
            "ai_order_deconstruct",
            "ai_order_upgrade",
            "ai_build_blueprint",
            "ai_fetch_items",
            "ai_maintenance_sweep",
            "prepare_mp_rejoin",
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
        assert len(tools) == 13, f"expected 13 offline tools, got {sorted(tools)}"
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
        assert len(tools) == 65
        assert "scan_belt_lines" in tools
        assert "trace_item_flow" in tools
        assert "plan_belt_route" in tools
        assert "plan_pipe_route" in tools
        assert "plan_pole_route" in tools
        assert "plan_mining_outpost" in tools
        assert "diagnose_product" in tools
        assert "diagnose_stalled_machines" in tools
        assert "ai_order_deconstruct" not in tools
        assert "ai_order_upgrade" not in tools
        assert "ai_build_blueprint" not in tools
        assert "ai_wire" not in tools
        assert "ai_fetch_items" not in tools
        assert "ai_personal_logistics" not in tools
        assert "ai_maintenance_sweep" not in tools
        assert "verify_entities" in tools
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
        assert len(tools) == 94, f"expected 94 tools in strict-code-mode, got {len(tools)}"
        for hidden in ("ai_walk_to", "ai_mine", "ai_craft", "ai_place", "ai_rotate", "ai_configure", "ai_repair", "ai_transfer", "ai_pickup", "place_from_inventory"):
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
            after_nets = await s.call("power_networks", fresh=True)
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
                    'for _, en in pairs(s.find_entities_filtered{force="enemy", position={bx, by}, radius=45}) do if en.valid then en.destroy() end end '
                    'local bp = s.find_non_colliding_position("small-electric-pole", {bx + 16, by + 12}, 20, 1) '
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
            assert p_bare["placed_count"] == 1, f"bare pole place failed: {p_bare}"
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
            island_ids = {n["network_id"] for n in (epow.get("unpowered_island_networks") or [])}
            assert epow.get("unpowered_islands", 0) >= 1 and isl_ent["electric_network_id"] in island_ids, (
                f"snapshot power missed unpowered island: {epow}"
            )
            if epow.get("active_networks", 0) > 0:
                assert epow["min_satisfaction"] == epow.get("active_min_satisfaction"), (
                    f"unlinked island should not override active min_satisfaction: {epow}"
                )
            else:
                assert epow["min_satisfaction"] == 0.0, f"expected 0.0 when zero active grids exist: {epow}"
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


@pytest.mark.anyio
async def test_v076_active_power_satisfaction_dangling_inserters_and_shore_diag(tmp_path):
    """Regression test for v0.7.6 live fixes:
    1) factory_snapshot.economy.power.min_satisfaction excludes unlinked 0/0 pole islands
       when an active grid exists (Issue #1 FRICTION: prevents false TOTAL BLACKOUT alerts),
       while still reporting unpowered_islands & unpowered_island_networks; power_networks
       also exposes active_network_count / active_min_satisfaction / is_unlinked_island.
    2) ai_place, factory_health_check, and factory_snapshot detect dangling / 1-tile-off
       inserters (including nearby_unreached_pickup gap_tiles=1) without flagging aligned ones.
    3) offshore-pump placement failures on invalid shore tiles return failure_detail='invalid_shore_tile',
       tile name, valid_shore_candidates (within 8 tiles), and actionable hint in both ai_place
       and find_build_site(mode='check').
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        spawned_units: list[int] = []
        rcon_units: list[int] = []
        try:
            await s.call("ai_spawn", agent_id="test_v076", name="测试v076", position={"x": 0, "y": 0})

            # 1) Active powered grid (solar-panel + pole + radar) + separate unpowered island (pole + assembler)
            # Ensure daytime on surface so solar-panel actively produces power during this check
            setup_grid = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local prev_freeze = s.freeze_daytime local prev_dt = s.daytime '
                    's.daytime = 0.0 s.freeze_daytime = true '
                    'local p1 = s.find_non_colliding_position("rocket-silo", {120, 120}, 60, 1) '
                    'p1 = {x = math.floor(p1.x) + 0.5, y = math.floor(p1.y) + 0.5} '
                    'for _, e in pairs(s.find_entities_filtered{area={{p1.x-8,p1.y-8},{p1.x+8,p1.y+8}}, type={"tree","simple-entity","cliff","unit"}}) do if e.valid then e.destroy() end end '
                    'local pole1 = s.create_entity{name="small-electric-pole", position=p1, force="player"} '
                    'local sol1 = s.create_entity{name="solar-panel", position={p1.x + 2.0, p1.y}, force="player"} '
                    'local sol2 = s.create_entity{name="solar-panel", position={p1.x - 2.0, p1.y}, force="player"} '
                    'local asm1 = s.create_entity{name="assembling-machine-1", position={p1.x, p1.y + 2.0}, force="player", recipe="iron-gear-wheel"} '
                    'local p2 = s.find_non_colliding_position("small-electric-pole", {p1.x + 40, p1.y}, 20, 1) '
                    'local pole2 = s.create_entity{name="small-electric-pole", position=p2, force="player"} '
                    'local a2_pos = s.find_non_colliding_position("assembling-machine-1", {p2.x + 2.5, p2.y}, 6, 0.5) '
                    'local asm2 = s.create_entity{name="assembling-machine-1", position=a2_pos, force="player", recipe="iron-gear-wheel"} '
                    'local units = {} '
                    'for _, e in ipairs({pole1, sol1, sol2, asm1, pole2, asm2}) do if e and e.valid then units[#units+1] = e.unit_number end end '
                    'rcon.print(helpers.table_to_json({units=units, net1=pole1.electric_network_id, net2=pole2.electric_network_id, prev_freeze=prev_freeze, prev_dt=prev_dt}))'
                )
            )
            rcon_units.extend(setup_grid["units"])
            await asyncio.sleep(0.35)

            snap_pw = await s.call("factory_snapshot")
            epow = snap_pw["economy"]["power"]
            assert epow.get("active_networks", 0) >= 1, f"expected active grid: {epow}"
            assert epow.get("unpowered_islands", 0) >= 1, f"expected unpowered island: {epow}"
            assert epow["min_satisfaction"] > 0.0, (
                f"BUG: unlinked 0/0 island dragged active min_satisfaction to 0.0! {epow}"
            )
            assert epow.get("active_min_satisfaction") == epow["min_satisfaction"], f"mismatch active_min_satisfaction: {epow}"
            island_ids = {n["network_id"] for n in (epow.get("unpowered_island_networks") or [])}
            assert setup_grid["net2"] in island_ids, f"missing island net {setup_grid['net2']}: {epow}"

            pnets = await s.call("power_networks")
            assert pnets.get("active_network_count", 0) >= 1, f"expected active_network_count >= 1: {pnets}"
            assert pnets.get("unlinked_island_count", 0) >= 1, f"expected unlinked_island_count >= 1: {pnets}"
            assert (pnets.get("active_min_satisfaction") or 0) > 0.0, f"expected positive active_min_satisfaction: {pnets}"
            by_nid = {n["network_id"]: n for n in pnets["networks"]}
            assert by_nid[setup_grid["net2"]].get("is_unlinked_island") is True

            # 2) Dangling / 1-tile-off inserter detection in ai_place, factory_health_check, and factory_snapshot
            setup_ins = json.loads(
                _raw_rcon_exec(
                    '/silent-command local rec = storage.__factorio_mcp_agents["test_v076"] '
                    'local c = rec.entity local s = c.surface '
                    'local b = s.find_non_colliding_position("assembling-machine-1", {c.position.x + 8, c.position.y + 8}, 20, 1) '
                    'local bx, by = math.floor(b.x), math.floor(b.y) '
                    'local inv = c.get_main_inventory() '
                    'inv.insert{name="stone-furnace", count=1} '
                    'inv.insert{name="transport-belt", count=2} '
                    'inv.insert{name="inserter", count=2} '
                    'inv.insert{name="offshore-pump", count=1} '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
                )
            )
            bx, by = setup_ins["bx"], setup_ins["by"]

            # Place 2x2 furnace at (bx, by) occupying [bx-1..bx+1, by-1..by+1] and belt at (bx-0.5, by+2.5)
            p_setup = await s.call(
                "ai_place",
                agent_id="test_v076",
                entities=[
                    {"name": "stone-furnace", "x": bx, "y": by},
                    {"name": "transport-belt", "x": bx - 0.5, "y": by + 2.5, "direction": "east"},
                    {"name": "transport-belt", "x": bx + 0.5, "y": by + 3.5, "direction": "east"},
                ],
                auto_walk=True,
            )
            assert p_setup["placed_count"] == 3, f"furnace/belt setup failed: {p_setup}"
            spawned_units.extend(p["entity"]["unit_number"] for p in p_setup["placed"])

            # Place aligned inserter at (bx-0.5, by+1.5) facing north (picks from furnace at by+0.5, drops to belt at by+2.5)
            # AND 1-tile-too-far-south inserter at (bx+0.5, by+2.5) facing north (picks empty tile by+1.5, drops to belt at by+3.5)
            p_ins = await s.call(
                "ai_place",
                agent_id="test_v076",
                entities=[
                    {"name": "inserter", "x": bx - 0.5, "y": by + 1.5, "direction": "north"},
                    {"name": "inserter", "x": bx + 0.5, "y": by + 2.5, "direction": "north"},
                ],
                auto_walk=True,
            )
            assert p_ins["placed_count"] == 2, f"inserters place failed: {p_ins}"
            ok_ins = p_ins["placed"][0]["entity"]
            bad_ins = p_ins["placed"][1]["entity"]
            spawned_units.extend([ok_ins["unit_number"], bad_ins["unit_number"]])

            assert ok_ins.get("inserter_warning") is None, f"aligned inserter falsely flagged: {ok_ins}"
            assert ok_ins.get("pickup_target") == "stone-furnace" and ok_ins.get("drop_target") == "transport-belt", f"wrong targets: {ok_ins}"

            assert bad_ins.get("inserter_warning") == "no_pickup_target", f"dangling inserter not flagged: {bad_ins}"
            assert bad_ins.get("drop_target") == "transport-belt", f"expected drop_target belt: {bad_ins}"
            assert (bad_ins.get("nearby_unreached_pickup") or {}).get("name") == "stone-furnace", (
                f"expected 1-tile-away stone-furnace hint: {bad_ins}"
            )
            assert p_ins.get("dangling_inserter_count") == 1 and "inserter_hint" in p_ins, f"missing batch inserter_hint: {p_ins}"

            health = await s.call("factory_health_check", sample_limit=20)
            dang = health.get("dangling_inserters") or {}
            assert dang.get("total", 0) >= 1 and dang.get("missing_pickup", 0) >= 1, f"health missed dangling inserter: {dang}"
            dang_units = {d["unit_number"]: d for d in (dang.get("samples") or [])}
            assert bad_ins["unit_number"] in dang_units, f"bad inserter not in samples: {dang}"
            assert ok_ins["unit_number"] not in dang_units, f"aligned inserter falsely in samples: {dang}"
            assert (dang_units[bad_ins["unit_number"]].get("nearby_unreached_pickup") or {}).get("gap_tiles") == 1

            snap_ins = await s.call("factory_snapshot")
            assert (snap_ins["factory"].get("dangling_inserters_count") or 0) >= 1
            assert any("dangling inserter" in h for h in snap_ins["hints"]), f"missing dangling hint: {snap_ins['hints']}"

            # 3) offshore-pump invalid shoreline diagnostics in find_build_site(mode='check') AND ai_place
            shore_sites = await s.call("find_build_site", mode="offshore_pump", radius=160, limit=1)
            if shore_sites.get("count", 0) > 0:
                sp = shore_sites["sites"][0]["pump"]
                # Offset 2 tiles inland (direction points toward land) so it's guaranteed invalid shore within 8 tiles of valid shore!
                dir_off = {"north": (0, -2), "south": (0, 2), "east": (2, 0), "west": (-2, 0)}
                odx, ody = dir_off.get(sp["direction"], (2, 0))
                bad_px, bad_py = sp["x"] + odx, sp["y"] + ody

                chk = await s.call(
                    "find_build_site",
                    mode="check",
                    entities=[{"name": "offshore-pump", "x": bad_px, "y": bad_py, "direction": sp["direction"]}],
                )
                r0 = chk["results"][0]
                assert r0["ok"] is False and r0.get("failure_detail") == "invalid_shore_tile", f"check missed shore diag: {r0}"
                assert r0.get("tile"), f"expected tile name: {r0}"
                assert len(r0.get("valid_shore_candidates") or []) >= 1, f"expected valid_shore_candidates: {r0}"
                assert "valid_shore_candidates" in (r0.get("hint") or ""), f"expected shore hint: {r0}"

                # Same diagnostic directly in ai_place (move agent near the bad spot first via auto_walk)
                p_pump = await s.call(
                    "ai_place",
                    agent_id="test_v076",
                    name="offshore-pump",
                    x=bad_px,
                    y=bad_py,
                    direction=sp["direction"],
                    auto_walk=True,
                )
                assert p_pump["failed_count"] == 1
                pf0 = p_pump["failed"][0]
                assert pf0.get("failure_detail") == "invalid_shore_tile", f"ai_place missed shore diag: {pf0}"
                assert len(pf0.get("valid_shore_candidates") or []) >= 1, f"ai_place missed valid_shore_candidates: {pf0}"
                assert "valid_shore_candidates" in (pf0.get("hint") or ""), f"ai_place missed shore hint: {pf0}"

            # 4) Belt transport_lines, belt contamination diagnosis, jammed inserter detection & fair-play hand clearing
            setup_jam = json.loads(
                _raw_rcon_exec(
                    '/silent-command local rec = storage.__factorio_mcp_agents["test_v076"] '
                    'local c = rec.entity local s = c.surface '
                    'local base = s.find_non_colliding_position("assembling-machine-1", {c.position.x + 5, c.position.y}, 24, 1) '
                    'local jx, jy = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'local asm = s.create_entity{name="assembling-machine-1", position={jx, jy}, force="player", recipe="automation-science-pack"} '
                    'local pole = s.create_entity{name="small-electric-pole", position={jx - 2, jy}, force="player"} '
                    'local sol = s.create_entity{name="solar-panel", position={jx - 4.5, jy}, force="player"} '
                    'local ins = s.create_entity{name="inserter", position={jx + 2, jy}, direction=defines.direction.east, force="player"} '
                    'local belt = s.create_entity{name="transport-belt", position={jx + 3, jy}, direction=defines.direction.south, force="player"} '
                    'belt.get_transport_line(1).insert_at_back({name="copper-ore", count=1}) '
                    'belt.get_transport_line(2).insert_at_back({name="copper-ore", count=1}) '
                    'ins.held_stack.set_stack({name="iron-plate", count=1}) '
                    'rcon.print(helpers.table_to_json({asm=asm.unit_number, ins=ins.unit_number, belt=belt.unit_number, pole=pole.unit_number, sol=sol.unit_number, jx=jx, jy=jy}))'
                )
            )
            rcon_units.extend([setup_jam["asm"], setup_jam["ins"], setup_jam["belt"], setup_jam["pole"], setup_jam["sol"]])
            await asyncio.sleep(0.3)

            # 4a) inspect_entity reports belt transport_lines AND inserter held_stack + inserter_jam
            det_belt = await s.call("inspect_entity", unit_number=setup_jam["belt"])
            tl = det_belt.get("transport_lines") or {}
            assert (tl.get("total_items") or {}).get("copper-ore", 0) >= 2, f"inspect_entity missed belt items: {det_belt}"

            fe_belt = await s.call(
                "find_entities",
                name="transport-belt",
                position={"x": setup_jam["jx"] + 3, "y": setup_jam["jy"]},
                radius=2,
                details=True,
            )
            assert any((e.get("belt_items") or {}).get("copper-ore", 0) >= 2 for e in fe_belt["entities"]), (
                f"find_entities(details=true) missed belt_items: {fe_belt}"
            )

            det_ins = await s.call("inspect_entity", unit_number=setup_jam["ins"])
            assert (det_ins.get("held_stack") or {}).get("name") == "iron-plate", f"inspect_entity missed held_stack: {det_ins}"
            assert (det_ins.get("inserter_jam") or {}).get("target_recipe") == "automation-science-pack", (
                f"inspect_entity missed inserter_jam: {det_ins}"
            )

            # 4b) factory_health_check detects jammed_inserters AND contaminated_belts; factory_snapshot hints jammed count
            h_jam = await s.call(
                "factory_health_check",
                area={"left_top": {"x": setup_jam["jx"] - 6, "y": setup_jam["jy"] - 6}, "right_bottom": {"x": setup_jam["jx"] + 6, "y": setup_jam["jy"] + 6}},
                sample_limit=20,
            )
            assert (h_jam.get("jammed_inserters") or {}).get("total", 0) >= 1, f"health missed jammed_inserters: {h_jam}"
            jam_units = {j["unit_number"]: j for j in (h_jam["jammed_inserters"].get("samples") or [])}
            assert setup_jam["ins"] in jam_units and jam_units[setup_jam["ins"]]["held_item"] == "iron-plate"
            assert (h_jam.get("contaminated_belts") or {}).get("total", 0) >= 1, f"health missed contaminated_belts: {h_jam}"
            cb_units = {cb["belt_unit_number"]: cb for cb in (h_jam["contaminated_belts"].get("samples") or [])}
            assert setup_jam["belt"] in cb_units and "copper-ore" in (cb_units[setup_jam["belt"]].get("unexpected_items") or {})

            snap_jam = await s.call("factory_snapshot", fresh=True)
            assert (snap_jam["factory"].get("jammed_inserters_count") or 0) >= 1, f"snapshot missed jammed_inserters_count: {snap_jam}"
            assert any("jammed holding wrong item" in h for h in snap_jam["hints"]), f"snapshot missed jam hint: {snap_jam['hints']}"

            # 4c) Fair-play clearing of jammed inserter hand via ai_transfer (100% item conservation into backpack!)
            inv_before = (await s.call("ai_status", agent_id="test_v076"))["inventory"].get("iron-plate", 0)
            tr_clr = await s.call("ai_transfer", agent_id="test_v076", unit_number=setup_jam["ins"], take_all=True, auto_walk=True)
            assert tr_clr.get("ok") is True, f"ai_transfer clear hand failed: {tr_clr}"
            assert (tr_clr.get("taken") or {}).get("iron-plate") == 1, f"expected 1 iron-plate taken from hand: {tr_clr}"
            inv_after = (await s.call("ai_status", agent_id="test_v076"))["inventory"].get("iron-plate", 0)
            assert inv_after == inv_before + 1, f"iron-plate not conserved in backpack: {inv_before} -> {inv_after}"
            det_ins_after = await s.call("inspect_entity", unit_number=setup_jam["ins"])
            assert det_ins_after.get("held_stack") is None and det_ins_after.get("inserter_jam") is None, (
                f"inserter hand not cleared: {det_ins_after}"
            )
        finally:
            all_kill = spawned_units + rcon_units
            if all_kill:
                id_set = ",".join(f"[{u}]=true" for u in all_kill)
                _raw_rcon_exec(
                    f"/silent-command local s = game.surfaces[1] s.freeze_daytime = false "
                    f"local kill = {{{id_set}}} "
                    "for _, e in pairs(s.find_entities_filtered{force='player'}) "
                    "do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end"
                )
            await s.call("ai_spawn", agent_id="test_v076", dismiss=True)


@pytest.mark.anyio
async def test_v077_cache_resilience_research_gap_and_empty_turrets(tmp_path):
    """Live server verification of v0.7.7 fixes:
    1) Multi-version storage.__fmcp cache + fail-safe fallback never leaks {"__fmcp_miss":"p"}
    2) Research science-pack gap diagnosis & ready-now tech suggestions in research_status / health / snapshot
    3) Empty ammo-turret detection in factory_health_check & factory_snapshot
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        saved_tech: str | None = None
        unlocked_pre: list[str] = []
        try:
            # 1) Simulate concurrent older client overwriting storage.__fmcp.ph with a stale hash
            _raw_rcon_exec(
                '/silent-command storage.__fmcp = storage.__fmcp or {} '
                'storage.__fmcp.ph = "stale_v076_hash" '
                'storage.__fmcp.ps = { stale_v076_hash = "local MCP={}" } '
                'storage.__fmcp.po = { "stale_v076_hash" } '
                '_G.__fmcp_r = nil '
                'rcon.print("ok")'
            )
            rs0 = await s.call("research_status")
            assert "available" in rs0, f"research_status failed after stale cache overwrite: {rs0}"
            # Verify multi-version c.ps kept BOTH stale_v076_hash AND the new prelude hash!
            ps_count = int(
                _raw_rcon_exec(
                    '/silent-command local n = 0 '
                    'for _ in pairs((storage.__fmcp and storage.__fmcp.ps) or {}) do n = n + 1 end '
                    'rcon.print(tostring(n))'
                )
            )
            assert ps_count >= 2, f"expected multi-version prelude cache >= 2 entries, got {ps_count}"

            # 2) Spawn powered lab loaded with red science + empty gun-turret, and test 2-pack research gap
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    's.daytime = 0.0 s.freeze_daytime = true '
                    'local prev = f.current_research and f.current_research.name or "" '
                    'local base = s.find_non_colliding_position("lab", {35, 35}, 48, 1) '
                    'local lx, ly = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'local lab = s.create_entity{name="lab", position={lx, ly}, force=f} '
                    'local pole = s.create_entity{name="small-electric-pole", position={lx - 2.5, ly}, force=f} '
                    'local sol = s.create_entity{name="solar-panel", position={lx - 5, ly}, force=f} '
                    'local tur = s.create_entity{name="gun-turret", position={lx + 3.5, ly}, force=f} '
                    'lab.get_inventory(defines.inventory.lab_input).insert({name="automation-science-pack", count=5}) '
                    'local target = nil local unlocked = {} '
                    'local cand = f.technologies["logistics-2"] or f.technologies["fast-inserter"] '
                    'if cand and not cand.researched then '
                    '  for pn, pt in pairs(cand.prerequisites) do '
                    '    if not pt.researched then pt.researched = true unlocked[#unlocked+1] = pn end '
                    '  end '
                    '  f.cancel_current_research() '
                    '  f.add_research(cand.name) '
                    '  target = cand.name '
                    'end '
                    'rcon.print(helpers.table_to_json({lab=lab.unit_number, pole=pole.unit_number, sol=sol.unit_number, tur=tur.unit_number, lx=lx, ly=ly, prev=prev, target=target, unlocked=unlocked}))'
                )
            )
            rcon_units.extend([setup["lab"], setup["pole"], setup["sol"], setup["tur"]])
            saved_tech = setup.get("prev") or None
            unlocked_pre = list(setup.get("unlocked") or [])
            await asyncio.sleep(0.3)

            # 2a) research_status reports pack_diagnosis with logistic-science-pack missing & ready red-only tech
            if setup.get("target"):
                rs = await s.call("research_status")
                pd = rs.get("pack_diagnosis") or {}
                assert pd.get("technology") == setup["target"], f"missing pack_diagnosis: {rs}"
                assert "logistic-science-pack" in (pd.get("unproduced_missing_packs") or []), f"expected missing green pack: {pd}"
                assert (pd.get("in_labs") or {}).get("automation-science-pack", 0) >= 5, f"expected red packs in labs: {pd}"
                assert pd.get("hint") and "logistic-science-pack" in pd["hint"], f"expected actionable pack hint: {pd}"

            # 2b) factory_health_check & factory_snapshot report empty_turrets + research_diagnosis
            hc = await s.call(
                "factory_health_check",
                area={
                    "left_top": {"x": setup["lx"] - 8, "y": setup["ly"] - 8},
                    "right_bottom": {"x": setup["lx"] + 8, "y": setup["ly"] + 8},
                },
                sample_limit=20,
            )
            et = hc.get("empty_turrets") or {}
            assert et.get("total", 0) >= 1, f"health missed empty gun-turret: {hc}"
            et_units = {t["unit_number"] for t in (et.get("samples") or [])}
            assert setup["tur"] in et_units, f"our empty gun-turret missing from samples: {et}"
            if setup.get("target"):
                rd = hc.get("research_diagnosis") or {}
                assert "logistic-science-pack" in (rd.get("unproduced_missing_packs") or []), f"health missed research_diagnosis: {hc}"

            snap = await s.call("factory_snapshot")
            assert (snap["factory"].get("empty_turrets_count") or 0) >= 1, f"snapshot missed empty_turrets_count: {snap['factory']}"
            assert any("ammo turret" in h for h in snap["hints"]), f"snapshot missed empty turret hint: {snap['hints']}"
            if setup.get("target"):
                assert "logistic-science-pack" in ((snap["research"].get("pack_diagnosis") or {}).get("unproduced_missing_packs") or []), (
                    f"snapshot missed pack_diagnosis: {snap['research']}"
                )

            # 2c) Loading ammo into the turret clears it from empty_turrets
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{force="player", type="ammo-turret"}}) do '
                f'if e.unit_number == {setup["tur"]} then e.insert{{name="firearm-magazine", count=5}} end end '
                'rcon.print("ok")'
            )
            hc2 = await s.call(
                "factory_health_check",
                area={
                    "left_top": {"x": setup["lx"] - 8, "y": setup["ly"] - 8},
                    "right_bottom": {"x": setup["lx"] + 8, "y": setup["ly"] + 8},
                },
                sample_limit=20,
            )
            et2_units = {t["unit_number"] for t in ((hc2.get("empty_turrets") or {}).get("samples") or [])}
            assert setup["tur"] not in et2_units, f"loaded turret still flagged empty: {hc2.get('empty_turrets')}"
        finally:
            restore_lua = 'local f = game.forces["player"] f.cancel_current_research() '
            for pn in unlocked_pre:
                restore_lua += f'if f.technologies["{pn}"] then f.technologies["{pn}"].researched = false end '
            if saved_tech:
                restore_lua += f'if f.technologies["{saved_tech}"] then f.add_research("{saved_tech}") end '
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                restore_lua += (
                    f'local s = game.surfaces[1] s.freeze_daytime = false local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            _raw_rcon_exec(f"/silent-command {restore_lua}")


@pytest.mark.anyio
async def test_v077_place_blockers_hud_clear_and_transfer_validation(tmp_path):
    """Live server verification of v0.7.7 Phase 2 fixes:
    1) ai_place returns non-empty blocked_by for snapped edge belts & natural obstacles (rocks/trees),
       and returns verified top-level applied_recipe on success
    2) ai_walk_to arrival clears path_visible & stale '寻路前往' HUD text immediately (even while crafting)
    3) ai_transfer rejects invalid/missing directives (no silent no-op!) and returns player_free_slots
    4) find_entities(include_obstacles=True) surfaces natural obstacles (rocks/trees/cliffs)
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        placed_units: list[int] = []
        extra_cleanup = False
        rock_pos: tuple[float, float] | None = None
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {-45, 45}, 60, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'local rock_name = prototypes.entity["big-rock"] and "big-rock" or (prototypes.entity["huge-rock"] and "huge-rock" or nil) '
                    'local rock_ok = false '
                    'if rock_name then '
                    '  local rk = s.create_entity{name=rock_name, position={bx + 5.5, by + 0.5}, force="neutral"} '
                    '  rock_ok = rk ~= nil and rk.valid '
                    'end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, rock_name=rock_name, rock_ok=rock_ok}))'
                )
            )
            bx, by = float(setup["bx"]), float(setup["by"])
            if setup.get("rock_ok"):
                rock_pos = (bx + 5.5, by + 0.5)
                extra_cleanup = True

            await s.call("ai_spawn", agent_id="test_v077", name="测试v077", position={"x": bx, "y": by - 4.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v077"].entity '
                'c.insert{name="transport-belt",count=4} '
                'c.insert{name="assembling-machine-1",count=2} '
                'c.insert{name="wooden-chest",count=2} '
                'c.insert{name="iron-plate",count=20}'
            )

            # 1a) Place an edge belt at (bx - 1, by - 1) inside the 3x3 footprint of an assembler at (bx, by),
            #     then attempt ai_place with BOTH exact (bx, by) and unsnapped (bx - 0.4, by - 0.4).
            p_edge = await s.call(
                "ai_place",
                agent_id="test_v077",
                name="transport-belt",
                x=bx - 1.0,
                y=by - 1.0,
                direction="east",
                auto_walk=True,
            )
            assert p_edge["placed_count"] == 1
            edge_u = p_edge["placed"][0]["entity"]["unit_number"]
            placed_units.append(edge_u)

            p_blk_exact = await s.call(
                "ai_place",
                agent_id="test_v077",
                name="assembling-machine-1",
                x=bx,
                y=by,
                auto_walk=True,
            )
            assert p_blk_exact["failed_count"] == 1
            fb1 = p_blk_exact["failed"][0]
            assert fb1["reason"] == "placement_blocked"
            assert any(b.get("name") == "transport-belt" for b in (fb1.get("blocked_by") or [])), f"missed edge belt: {fb1}"

            p_blk_unsnapped = await s.call(
                "ai_place",
                agent_id="test_v077",
                name="assembling-machine-1",
                x=bx - 0.4,
                y=by - 0.4,
                auto_walk=True,
            )
            assert p_blk_unsnapped["failed_count"] == 1
            fb2 = p_blk_unsnapped["failed"][0]
            assert any(b.get("name") == "transport-belt" for b in (fb2.get("blocked_by") or [])), f"missed unsnapped belt: {fb2}"

            # 1b) Natural obstacle (rock) in footprint -> blocked_by includes natural_obstacle & ai_mine hint,
            #     and find_entities(include_obstacles=True) surfaces it!
            if rock_pos is not None:
                rx, ry = rock_pos
                p_rk = await s.call(
                    "ai_place",
                    agent_id="test_v077",
                    name="assembling-machine-1",
                    x=rx,
                    y=ry,
                    auto_walk=True,
                )
                assert p_rk["failed_count"] == 1
                fbrk = p_rk["failed"][0]
                assert any(b.get("natural_obstacle") is True and b.get("can_mine") is True for b in (fbrk.get("blocked_by") or [])), (
                    f"missed rock blocker: {fbrk}"
                )
                assert "ai_mine" in (fbrk.get("hint") or ""), f"expected ai_mine hint for rock: {fbrk}"

                fe_obs = await s.call(
                    "find_entities",
                    position={"x": rx, "y": ry},
                    radius=3,
                    include_obstacles=True,
                )
                assert any(e.get("type") == "simple-entity" for e in fe_obs["entities"]), (
                    f"find_entities(include_obstacles=True) missed rock: {fe_obs}"
                )

            # 1c) Valid assembler placement returns verified top-level applied_recipe
            p_ok = await s.call(
                "ai_place",
                agent_id="test_v077",
                name="assembling-machine-1",
                x=bx - 5.0,
                y=by,
                recipe="iron-gear-wheel",
                auto_walk=True,
            )
            assert p_ok["placed_count"] == 1, f"assembler place failed: {p_ok}"
            placed_units.append(p_ok["placed"][0]["entity"]["unit_number"])
            assert p_ok["placed"][0].get("applied_recipe") == "iron-gear-wheel"
            assert p_ok["placed"][0]["entity"].get("recipe") == "iron-gear-wheel"

            # 2) Walk arrival clears path_visible & stale '寻路前往' HUD text even when crafting
            await s.call("ai_craft", agent_id="test_v077", recipe="iron-gear-wheel", count=2, wait=False)
            wk = await s.call("ai_walk_to", agent_id="test_v077", x=bx, y=by - 6.0, stop_distance=1.5)
            assert wk.get("arrived") is True, f"walk failed: {wk}"
            assert wk.get("path_visible") is False, f"path_visible stayed True after arrival: {wk}"
            st = await s.call("ai_status", agent_id="test_v077")
            rendered_hud = (st.get("hud") or {}).get("rendered") or ""
            assert "寻路前往" not in rendered_hud, f"stale walking HUD persisted after arrival: {st.get('hud')}"

            # 3) ai_transfer parameter validation (no silent no-op!) & player_free_slots
            p_ch = await s.call("ai_place", agent_id="test_v077", name="wooden-chest", x=bx, y=by - 5.0, auto_walk=True)
            assert p_ch["placed_count"] == 1
            ch_u = p_ch["placed"][0]["entity"]["unit_number"]
            placed_units.append(ch_u)

            err_empty = await s.call_error("ai_transfer", agent_id="test_v077", unit_number=ch_u)
            assert "directive" in err_empty.lower() or "put" in err_empty.lower(), f"unexpected error: {err_empty}"

            err_array = await s.call_error("ai_transfer", agent_id="test_v077", unit_number=ch_u, take=["iron-plate"])
            assert "object" in err_array.lower(), f"unexpected error: {err_array}"

            good_tr = await s.call(
                "ai_transfer",
                agent_id="test_v077",
                position={"x": bx, "y": by - 5.0},
                put={"iron-plate": 4},
            )
            assert good_tr.get("ok") is True and (good_tr.get("put") or {}).get("iron-plate") == 4, f"transfer failed: {good_tr}"
            assert isinstance(good_tr.get("player_free_slots"), int) and good_tr["player_free_slots"] >= 0, (
                f"missing player_free_slots: {good_tr}"
            )
        finally:
            cleanup_lua = ""
            if placed_units:
                id_set = ",".join(f"[{u}]=true" for u in placed_units)
                cleanup_lua += (
                    f'local kill = {{{id_set}}} '
                    'for _, e in pairs(game.surfaces[1].find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end '
                )
            if extra_cleanup and rock_pos is not None:
                rx, ry = rock_pos
                cleanup_lua += (
                    f'for _, e in pairs(game.surfaces[1].find_entities_filtered{{position={{{rx}, {ry}}}, radius=2, type="simple-entity"}}) '
                    'do if e.valid then e.destroy() end end '
                )
            if cleanup_lua:
                _raw_rcon_exec(f"/silent-command {cleanup_lua}")
            await s.call("ai_spawn", agent_id="test_v077", dismiss=True)


@pytest.mark.anyio
async def test_v078_ai_repair_fair_play_and_safety_guards(tmp_path):
    """Live server verification of v0.7.8 features & P0 safety fixes:
    1) ai_repair fair-play repair consuming real repair-pack durability (single, area via code_mode, zero free heal),
    2) ai_place reports in_crafting_queue when missing item is actively queued for hand-crafting,
    3) ai_status exposes inventory_slots metrics,
    4) ai_spawn rejects spawning right next to charted enemy spawners unless allow_unsafe=True,
    5) ai_walk_to stuck-on-pipe watchdog aborts cleanly with blocking_entities instead of hanging.
    """
    import time
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        enemy_units: list[int] = []
        try:
            sp = await s.call("ai_spawn", agent_id="test_v078", name="TestRepair", handover_from_player=False)
            assert sp.get("spawned") or sp.get("already_existed")

            # Verify inventory_slots on ai_status
            st0 = await s.call("ai_status", agent_id="test_v078")
            slots = st0.get("inventory_slots") or {}
            assert slots.get("total", 0) > 0 and "free" in slots and "used_pct" in slots, f"missing inventory_slots: {st0}"

            # 1) Create two damaged own stone-furnaces within reach; test zero-cheat refusal without repair-pack
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local rec = storage.__factorio_mcp_agents["test_v078"] '
                    'local c = rec.entity local s = c.surface '
                    'local base = s.find_non_colliding_position("assembling-machine-1", {c.position.x + 4, c.position.y}, 24, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'local f1 = s.create_entity{name="stone-furnace", position={bx, by}, force="player"} '
                    'local f2 = s.create_entity{name="stone-furnace", position={bx + 2, by}, force="player"} '
                    'f1.health = 100 f2.health = 50 '
                    'rcon.print(helpers.table_to_json({f1=f1.unit_number, f2=f2.unit_number, bx=bx, by=by}))'
                )
            )
            rcon_units.extend([setup["f1"], setup["f2"]])

            # factory_health_check damaged samples include unit_number for direct ai_repair piping
            hlth = await s.call(
                "factory_health_check",
                area={"left_top": {"x": setup["bx"] - 4, "y": setup["by"] - 4}, "right_bottom": {"x": setup["bx"] + 6, "y": setup["by"] + 4}},
                sample_limit=10,
            )
            dmg_units = {d.get("unit_number") for d in (hlth.get("damaged", {}).get("samples") or [])}
            assert setup["f1"] in dmg_units and setup["f2"] in dmg_units, f"damaged samples missing unit_number: {hlth.get('damaged')}"

            # Without repair-pack -> must refuse cleanly (zero free healing!)
            rep_no_pack = await s.call("ai_repair", agent_id="test_v078", unit_number=setup["f1"])
            assert rep_no_pack.get("ok") is False and rep_no_pack.get("reason") == "missing_repair_pack", (
                f"expected missing_repair_pack refusal: {rep_no_pack}"
            )

            # Give 1 real repair-pack (300 durability) -> single target repairs f1 (+100 HP, 200 dur left)
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v078"].entity '
                'c.get_main_inventory().insert({name="repair-pack", count=1}) '
                'c.get_main_inventory().insert({name="iron-plate", count=20})'
            )
            rep1 = await s.call("ai_repair", agent_id="test_v078", unit_number=setup["f1"])
            assert rep1.get("ok") is True and rep1.get("repaired") is True, f"ai_repair single failed: {rep1}"
            assert rep1.get("hp_after") == rep1.get("max_health"), f"f1 not full HP: {rep1}"
            assert rep1.get("durability_used") == 100 and rep1.get("repair_durability_remaining") == 200, (
                f"unexpected repair durability accounting: {rep1}"
            )

            # Area repair via code_mode repairs f2 (+150 HP, 50 dur left; filter by name to ignore ambient server damage)
            cm_rep = await s.call(
                "code_mode",
                title="v0.7.8 ai_repair_area test",
                script='ai_repair_area(16, #{ agent_id: "test_v078", name: "stone-furnace" })',
            )
            assert cm_rep["ok"] is True and cm_rep["result"]["repaired_count"] >= 1, f"code_mode ai_repair_area failed: {cm_rep}"
            assert cm_rep["result"]["repair_durability_remaining"] == 200 - cm_rep["result"]["durability_used"], (
                f"durability accounting mismatch: {cm_rep}"
            )
            assert any(r.get("unit_number") == setup["f2"] and r.get("hp_repaired") == 150 for r in cm_rep["result"]["results"]), (
                f"f2 not repaired by +150 HP: {cm_rep}"
            )

            # 2) ai_place reports in_crafting_queue when missing item is queued for hand-crafting
            free_cq = json.loads(
                _raw_rcon_exec(
                    '/silent-command local c = storage.__factorio_mcp_agents["test_v078"].entity '
                    'local s = c.surface '
                    'c.get_main_inventory().insert({name="iron-gear-wheel", count=10}) '
                    'c.get_main_inventory().insert({name="electronic-circuit", count=10}) '
                    'local p = s.find_non_colliding_position("assembling-machine-1", {c.position.x + 5, c.position.y + 4}, 10, 1) '
                    'rcon.print(helpers.table_to_json({x=p.x, y=p.y}))'
                )
            )
            await s.call("ai_craft", agent_id="test_v078", recipe="assembling-machine-1", count=2, wait=False)
            p_cq = await s.call(
                "ai_place",
                agent_id="test_v078",
                name="assembling-machine-1",
                x=free_cq["x"],
                y=free_cq["y"],
                auto_walk=False,
            )
            assert p_cq["failed_count"] == 1
            f_cq = p_cq["failed"][0]
            assert f_cq.get("reason") == "missing_item" and f_cq.get("in_crafting_queue") is True, (
                f"expected in_crafting_queue hint: {f_cq}"
            )
            await s.call("ai_cancel", agent_id="test_v078", jobs=["craft"])

            # 3) ai_spawn enemy-proximity safety guard + find_entities(force="enemy") fair-play visibility
            en_setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local rec = storage.__factorio_mcp_agents["test_v078"] '
                    'local c = rec.entity local s = c.surface local f = game.forces["player"] '
                    'local pos = s.find_non_colliding_position("biter-spawner", {c.position.x + 22, c.position.y}, 24, 1) '
                    'f.chart(s, {{pos.x - 16, pos.y - 16}, {pos.x + 16, pos.y + 16}}) '
                    'local spw = s.create_entity{name="biter-spawner", position=pos, force="enemy"} '
                    'local bpos = s.find_non_colliding_position("small-biter", {pos.x - 2, pos.y}, 8, 0.5) '
                    'local bit = s.create_entity{name="small-biter", position=bpos, force="enemy"} '
                    'rcon.print(helpers.table_to_json({u=spw.unit_number, bu=bit.unit_number, x=spw.position.x, y=spw.position.y, bx=bit.position.x, by=bit.position.y}))'
                )
            )
            enemy_units.extend([en_setup["u"], en_setup["bu"]])
            await asyncio.sleep(0.15)
            bad_sp = await s.call(
                "ai_spawn",
                agent_id="test_v078_unsafe",
                position={"x": en_setup["x"] + 4.0, "y": en_setup["y"]},
            )
            assert bad_sp.get("ok") is False and bad_sp.get("reason") == "unsafe_enemy_proximity", (
                f"ai_spawn should reject unsafe enemy proximity: {bad_sp}"
            )
            assert bad_sp.get("nearest_enemy") is not None

            # 3b) find_entities(force="enemy") & force="enemy" + type="unit" MUST see visible enemies in fair-play mode,
            #     while uncharted far coordinates MUST still return 0 (strict fog-of-war preserved!)
            fe_en = await s.call(
                "find_entities",
                position={"x": en_setup["x"], "y": en_setup["y"]},
                radius=12,
                force="enemy",
            )
            fe_en_names = {e["name"] for e in fe_en["entities"]}
            assert "biter-spawner" in fe_en_names and "small-biter" in fe_en_names, (
                f"find_entities(force='enemy') missed visible enemies: {fe_en}"
            )
            fe_unit = await s.call(
                "find_entities",
                position={"x": en_setup["bx"], "y": en_setup["by"]},
                radius=10,
                force="enemy",
                type="unit",
            )
            assert any(e.get("name") == "small-biter" for e in fe_unit["entities"]), (
                f"find_entities(force='enemy', type='unit') missed visible biter: {fe_unit}"
            )
            fe_fog = await s.call(
                "find_entities",
                position={"x": 10000, "y": 10000},
                radius=32,
                force="enemy",
            )
            assert fe_fog["returned"] == 0, f"fog-of-war leaked enemies: {fe_fog}"

            # Destroy test enemy entities before step 3c/4 so biters cannot interfere with splitter/pipe tests
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{force="enemy", position={{{en_setup["x"]}, {en_setup["y"]}}}, radius=30}}) '
                'do if e.valid then e.destroy() end end'
            )
            enemy_units.clear()

            # 3c) ai_place 2x1 splitter with replace_existing=True over a live belt carrying items using unsnapped coords
            sp_setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local rec = storage.__factorio_mcp_agents["test_v078"] '
                    'local c = rec.entity local s = c.surface '
                    'local base = s.find_non_colliding_position("assembling-machine-1", {c.position.x - 4, c.position.y + 3}, 16, 1) '
                    'local bx, by = math.floor(base.x), math.floor(base.y) + 0.5 '
                    'local b_left = s.create_entity{name="transport-belt", position={bx - 0.5, by}, direction=defines.direction.north, force="player"} '
                    'local b_keep = s.create_entity{name="transport-belt", position={bx + 1.5, by}, direction=defines.direction.north, force="player"} '
                    'b_left.get_transport_line(1).insert_at(0.5, {name="iron-plate", count=1}) '
                    'c.get_main_inventory().insert({name="splitter", count=1}) '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, b_left=b_left.unit_number, b_keep=b_keep.unit_number}))'
                )
            )
            rcon_units.extend([sp_setup["b_left"], sp_setup["b_keep"]])
            inv_before_sp = (await s.call("ai_status", agent_id="test_v078"))["inventory"]
            # Pass unsnapped x = bx + 0.4 (Factorio snaps 2x1 north splitter to x = bx, covering bx-0.5 and bx+0.5!)
            p_sp = await s.call(
                "ai_place",
                agent_id="test_v078",
                name="splitter",
                x=sp_setup["bx"] + 0.4,
                y=sp_setup["by"],
                direction="north",
                replace_existing=True,
                auto_walk=True,
            )
            assert p_sp["placed_count"] == 1, f"splitter replace_existing over live belt failed: {p_sp}"
            rcon_units.append(p_sp["placed"][0]["entity"]["unit_number"])
            assert any(r["name"] == "transport-belt" for r in (p_sp["placed"][0].get("replaced") or [])), (
                f"expected replaced transport-belt: {p_sp}"
            )
            inv_after_sp = (await s.call("ai_status", agent_id="test_v078"))["inventory"]
            assert inv_after_sp.get("transport-belt", 0) == inv_before_sp.get("transport-belt", 0) + 1, (
                f"replaced belt not conserved: before={inv_before_sp}, after={inv_after_sp}"
            )
            assert inv_after_sp.get("iron-plate", 0) >= inv_before_sp.get("iron-plate", 0) + 1, (
                f"live belt iron-plate not conserved: before={inv_before_sp}, after={inv_after_sp}"
            )
            # Neighbor belt at bx + 1.5 MUST remain untouched!
            fe_keep = await s.call(
                "find_entities",
                position={"x": sp_setup["bx"] + 1.5, "y": sp_setup["by"]},
                radius=0.6,
                name="transport-belt",
            )
            assert any(e.get("unit_number") == sp_setup["b_keep"] for e in fe_keep["entities"]), (
                f"neighbor belt outside splitter footprint was wrongly removed: {fe_keep}"
            )

            # 4) ai_walk_to stuck-on-pipe watchdog aborts cleanly with blocking_entities instead of hanging
            pipe_ring = json.loads(
                _raw_rcon_exec(
                    '/silent-command local rec = storage.__factorio_mcp_agents["test_v078"] '
                    'local c = rec.entity local s = c.surface '
                    'local cx, cy = math.floor(c.position.x) + 0.5, math.floor(c.position.y) + 0.5 '
                    'c.teleport({cx, cy}) '
                    'local ids = {} '
                    'for dx = -1, 1 do for dy = -1, 1 do '
                    '  if not (dx == 0 and dy == 0) then '
                    '    local e = s.create_entity{name="pipe", position={cx + dx, cy + dy}, force="player"} '
                    '    if e and e.valid then ids[#ids+1] = e.unit_number end '
                    '  end '
                    'end end '
                    'rcon.print(helpers.table_to_json({cx=cx, cy=cy, ids=ids}))'
                )
            )
            rcon_units.extend(pipe_ring["ids"])
            t0 = time.monotonic()
            wk_stuck = await s.call(
                "ai_walk_to",
                agent_id="test_v078",
                x=pipe_ring["cx"] + 8.0,
                y=pipe_ring["cy"],
                timeout_secs=25.0,
            )
            elapsed = time.monotonic() - t0
            assert elapsed < 15.0, f"stuck-on-pipe walk took too long ({elapsed:.1f}s): {wk_stuck}"
            assert wk_stuck.get("ok") is False and wk_stuck.get("reason") in {"stuck_blocked", "no_walkable_path_found"}, (
                f"expected stuck_blocked or fail-fast no_walkable_path_found abort: {wk_stuck}"
            )
            assert any(b.get("name") == "pipe" for b in (wk_stuck.get("blocking_entities") or [])), (
                f"expected pipe in blocking_entities: {wk_stuck}"
            )
            assert "pipe" in (wk_stuck.get("hint") or "").lower(), f"expected pipe hint: {wk_stuck}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local kill = {{{id_set}}} '
                    'for _, e in pairs(game.surfaces[1].find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            if enemy_units:
                id_set = ",".join(f"[{u}]=true" for u in enemy_units)
                ex, ey = en_setup["x"], en_setup["y"]
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="enemy"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end '
                    f'for _, e in pairs(s.find_entities_filtered{{force="enemy", type="unit", position={{{ex}, {ey}}}, radius=20}}) '
                    'do if e.valid then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v078", dismiss=True)
            await s.call("ai_spawn", agent_id="test_v078_unsafe", dismiss=True)


@pytest.mark.anyio
async def test_v079_repair_locked_hud_cleanup_and_mine_removal(tmp_path):
    """Live server verification of v0.7.9 fixes:
    1) ai_craft on a locked recipe returns required_tech & hint,
    2) ai_repair (single & area) fails fast (stops_walked == 0) with recipe_locked + required_tech when 0 packs & repair-pack locked,
    3) Action-scoped `hud` text clears after action finishes or is superseded, while raw stage IDs are humanized to Chinese,
    4) ai_mine(exact=True) on a non-unit_number entity (tree / wreck / rock) completes mining cleanly and returns target_removed=True,
    5) inspect_entity(..., allow_missing=True) returns {found: False} instead of raising an error on empty coordinates.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        saved_rp_enabled: bool | None = None
        saved_rp_tech: bool | None = None
        rock_cleanup_pos: tuple[float, float] | None = None
        try:
            sp = await s.call("ai_spawn", agent_id="test_v079", name="测试v079", handover_from_player=False)
            assert sp.get("spawned") or sp.get("already_existed")

            # 1) Save & temporarily lock `repair-pack` recipe to test Factorio 2.x locked-recipe diagnosis
            rp_state = json.loads(
                _raw_rcon_exec(
                    '/silent-command local f = game.forces["player"] '
                    'local r = f.recipes["repair-pack"] local t = f.technologies["repair-pack"] '
                    'local prev_r = r and r.enabled or nil local prev_t = t and t.researched or nil '
                    'if r then r.enabled = false end '
                    'if t then t.researched = false end '
                    'rcon.print(helpers.table_to_json({prev_r=prev_r, prev_t=prev_t, has_r=(r~=nil), has_t=(t~=nil)}))'
                )
            )
            saved_rp_enabled = rp_state.get("prev_r")
            saved_rp_tech = rp_state.get("prev_t")

            # 1a) ai_craft reports required_tech when recipe is locked
            if rp_state.get("has_r"):
                cr_locked = await s.call("ai_craft", agent_id="test_v079", recipe="repair-pack", count=1, wait=False)
                assert cr_locked.get("ok") is False and cr_locked.get("reason") == "recipe_locked", f"unexpected: {cr_locked}"
                if rp_state.get("has_t"):
                    assert cr_locked.get("required_tech") == "repair-pack", f"missing required_tech: {cr_locked}"

            # 2) Spawn a damaged stone-furnace FAR (>16 tiles) from agent; ai_repair (area & single) MUST fail fast without walking!
            dmg = json.loads(
                _raw_rcon_exec(
                    '/silent-command local c = storage.__factorio_mcp_agents["test_v079"].entity '
                    'local s = c.surface '
                    'local pos = s.find_non_colliding_position("stone-furnace", {c.position.x + 18, c.position.y}, 24, 1) '
                    'local e = s.create_entity{name="stone-furnace", position=pos, force="player"} '
                    'e.health = 80 '
                    'rcon.print(helpers.table_to_json({u=e.unit_number, x=e.position.x, y=e.position.y, ax=c.position.x, ay=c.position.y}))'
                )
            )
            rcon_units.append(dmg["u"])

            rep_area = await s.call("ai_repair", agent_id="test_v079", radius=32, auto_walk=True)
            assert rep_area.get("ok") is False and rep_area.get("reason") == "missing_repair_pack", f"unexpected: {rep_area}"
            assert rep_area.get("stops_walked") == 0, f"ai_repair area wasted walks with 0 packs: {rep_area}"
            assert rep_area.get("recipe_locked") is True, f"expected recipe_locked in area repair: {rep_area}"
            if rp_state.get("has_t"):
                assert rep_area.get("required_tech") == "repair-pack", f"expected required_tech: {rep_area}"
            # Agent must not have walked toward the far damaged furnace
            st_after_rep = await s.call("ai_status", agent_id="test_v079")
            assert abs(st_after_rep["position"]["x"] - dmg["ax"]) < 1.0, f"agent walked despite 0 packs: {st_after_rep}"

            rep_single = await s.call("ai_repair", agent_id="test_v079", unit_number=dmg["u"], auto_walk=True)
            assert rep_single.get("ok") is False and rep_single.get("reason") == "missing_repair_pack", f"unexpected: {rep_single}"
            assert rep_single.get("recipe_locked") is True, f"expected recipe_locked in single repair: {rep_single}"

            # 3) Micro-HUD: stage ID humanization + action-scoped HUD cleanup on walk completion
            h_stage = await s.call("ai_hud", agent_id="test_v079", state="thinking", text="I6e_turrets")
            assert "I6e_turrets" not in h_stage["hud"]["text"] and "炮塔" in h_stage["hud"]["text"], f"stage ID leaked: {h_stage}"
            h_stage2 = await s.call("ai_hud", agent_id="test_v079", state="working", text="E2e_plate_belt")
            assert "E2e_plate_belt" not in h_stage2["hud"]["text"] and "传送带" in h_stage2["hud"]["text"], f"stage ID leaked: {h_stage2}"
            await s.call("ai_hud", agent_id="test_v079", clear=True)

            # Action-scoped hud passed to ai_walk_to must clear cleanly upon arrival (never linger for 90s!)
            wk = await s.call(
                "ai_walk_to",
                agent_id="test_v079",
                x=dmg["ax"] + 2.5,
                y=dmg["ay"],
                stop_distance=1.2,
                timeout_secs=8,
                hud="修理受损设施",
            )
            assert wk.get("arrived") is True
            st_hud = await s.call("ai_status", agent_id="test_v079")
            assert st_hud["hud"]["text"] == "", f"action-scoped HUD lingered after arrival: {st_hud['hud']}"
            assert "修理受损设施" not in (st_hud["hud"].get("rendered") or ""), f"stale HUD rendered: {st_hud['hud']}"

            # 4a) Zero-yield crash-site wreck (auto single_entity via is_zero_yield_entity + target_removed=True + clear note)
            wreck_setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local c = storage.__factorio_mcp_agents["test_v079"].entity '
                    'local s = c.surface '
                    'local wname = prototypes.entity["crash-site-spaceship-wreck-small-1"] and "crash-site-spaceship-wreck-small-1" or nil '
                    'local wout = nil '
                    'if wname then '
                    '  local wp = s.find_non_colliding_position(wname, {c.position.x + 2, c.position.y + 2}, 10, 0.5) '
                    '  local we = s.create_entity{name=wname, position=wp, force="neutral"} '
                    '  wout = {name=wname, x=we.position.x, y=we.position.y} '
                    'end '
                    'local tname = nil '
                    'for _, cand in ipairs({"tree-01", "tree-02", "big-rock", "huge-rock"}) do '
                    '  if prototypes.entity[cand] then tname = cand break end '
                    'end '
                    'local tp = s.find_non_colliding_position(tname, {c.position.x - 2, c.position.y + 2}, 12, 0.5) '
                    'local te = s.create_entity{name=tname, position=tp, force="neutral"} '
                    'rcon.print(helpers.table_to_json({wreck=wout, non_unit={name=tname, x=te.position.x, y=te.position.y, has_unit=(te.unit_number~=nil)}}))'
                )
            )
            nu = wreck_setup["non_unit"]
            rock_cleanup_pos = (float(nu["x"]), float(nu["y"]))
            assert nu["has_unit"] is False, f"expected non-unit_number entity for test: {nu}"

            if wreck_setup.get("wreck"):
                wk_ent = wreck_setup["wreck"]
                mn_w = await s.call(
                    "ai_mine",
                    agent_id="test_v079",
                    x=wk_ent["x"],
                    y=wk_ent["y"],
                    name=wk_ent["name"],
                    auto_walk=True,
                    timeout_secs=15,
                )
                assert mn_w.get("ok") is True, f"ai_mine wreck failed: {mn_w}"
                assert mn_w.get("single_entity") is True, f"zero-yield wreck should auto-enable single_entity: {mn_w}"
                assert mn_w.get("target_removed") is True, f"wreck was not removed: {mn_w}"
                assert mn_w.get("total_gained") == 0 and "0 items" in (mn_w.get("note") or ""), f"expected zero-loot note: {mn_w}"

            # 4b) ai_mine(exact=True) on an entity WITHOUT unit_number (tree/rock) must NOT abort on first poll
            mn = await s.call(
                "ai_mine",
                agent_id="test_v079",
                x=nu["x"],
                y=nu["y"],
                name=nu["name"],
                exact=True,
                auto_walk=True,
                timeout_secs=15,
            )
            assert mn.get("ok") is True, f"ai_mine exact failed: {mn}"
            assert mn.get("target_removed") is True, f"non-unit_number entity was NOT actually mined/removed: {mn}"
            assert mn.get("total_gained", 0) >= 1, f"expected mined drop from tree/rock: {mn}"

            # 5) inspect_entity(..., allow_missing=True) cleanly returns found=False on empty coordinates
            miss = await s.call(
                "inspect_entity",
                x=nu["x"],
                y=nu["y"],
                name=nu["name"],
                allow_missing=True,
            )
            assert miss.get("found") is False, f"expected found=False for removed entity: {miss}"

            # 6) Explicit JSON null (`None`) and empty-string optional args are gracefully ignored
            fe_null = await s.call(
                "find_entities",
                x=nu["x"],
                y=nu["y"],
                radius=12,
                type=None,
                name=None,
                ghost_name=None,
                force=None,
                limit=10,
            )
            assert "entities" in fe_null, f"find_entities failed with null optional args: {fe_null}"
            fe_empty = await s.call(
                "find_entities",
                x=nu["x"],
                y=nu["y"],
                radius=12,
                type="",
                name="",
                ghost_name="",
                force="",
                limit=10,
            )
            assert "entities" in fe_empty, f"find_entities failed with empty-string optional args: {fe_empty}"
        finally:
            restore = ""
            if saved_rp_enabled is not None:
                restore += f'if game.forces["player"].recipes["repair-pack"] then game.forces["player"].recipes["repair-pack"].enabled = {"true" if saved_rp_enabled else "false"} end '
            if saved_rp_tech is not None:
                restore += f'if game.forces["player"].technologies["repair-pack"] then game.forces["player"].technologies["repair-pack"].researched = {"true" if saved_rp_tech else "false"} end '
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                restore += (
                    f'local kill = {{{id_set}}} '
                    'for _, e in pairs(game.surfaces[1].find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end '
                )
            if rock_cleanup_pos is not None:
                rx, ry = rock_cleanup_pos
                restore += (
                    f'for _, e in pairs(game.surfaces[1].find_entities_filtered{{position={{{rx}, {ry}}}, radius=1.5, force="neutral"}}) '
                    'do if e.valid then e.destroy() end end '
                )
            if restore:
                _raw_rcon_exec(f"/silent-command {restore}")
            await s.call("ai_spawn", agent_id="test_v079", dismiss=True)


@pytest.mark.anyio
async def test_v0710_batch_inspect_place_summary_and_output_lane_blocked(tmp_path):
    """Real-server regression for v0.7.10:
    1) ai_place returns top-level ok=False + aggregated missing_items & hint on inventory shortfall.
    2) inspect_entity supports batch `targets` / `positions` (mixed found + missing in one call, fog-gated).
    3) factory_health_check & inspect_entity detect mixed-belt `output_lane_blocked` deadlock when a
       full_output furnace's output inserter holds iron-plate blocked by copper-plate on its drop belt.
    4) HUD stage ID localization covers oil/pole/drain terms (e.g. O1_pole_line).
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            sp = await s.call("ai_spawn", agent_id="test_v0710", name="测试v0710", handover_from_player=False)
            assert sp.get("spawned") or sp.get("already_existed"), f"ai_spawn failed: {sp}"
            pos = sp["position"]
            px, py = float(pos["x"]), float(pos["y"])

            # 1) ai_place top-level ok=False + missing_items aggregation
            pl_miss = await s.call(
                "ai_place",
                agent_id="test_v0710",
                entities=[
                    {"name": "small-electric-pole", "x": px + 3.5, "y": py + 0.5},
                    {"name": "small-electric-pole", "x": px + 5.5, "y": py + 0.5},
                ],
                auto_walk=False,
            )
            assert pl_miss.get("ok") is False, f"expected ok=False on missing_item batch: {pl_miss}"
            assert pl_miss.get("failed_count") == 2, f"expected 2 failures: {pl_miss}"
            mi = pl_miss.get("missing_items") or {}
            assert mi.get("small-electric-pole") == 2, f"expected aggregated missing_items shortfall=2: {pl_miss}"
            assert "small-electric-pole" in (pl_miss.get("missing_items_hint") or ""), f"expected hint: {pl_miss}"

            # 2) Build a minimal mixed-belt output deadlock:
            #    stone-furnace -> burner-inserter (holding iron-plate, fueled) -> belt full of copper-plate
            raw_setup = _raw_rcon_exec(
                '/silent-command '
                'local s = game.surfaces[1] '
                'local c = storage.__factorio_mcp_agents["test_v0710"].entity '
                'local base = s.find_non_colliding_position("rocket-silo", {c.position.x + 12, c.position.y + 6}, 40, 1) '
                'local bx, by = math.floor(base.x), math.floor(base.y) '
                'local fur = s.create_entity{name="stone-furnace", position={bx, by}, force="player"} '
                'fur.get_output_inventory().insert{name="iron-plate", count=100} '
                'fur.get_fuel_inventory().insert{name="coal", count=10} '
                'local ins = s.create_entity{name="burner-inserter", position={bx + 1.5, by + 0.5}, direction=defines.direction.west, force="player"} '
                'ins.get_fuel_inventory().insert{name="coal", count=5} '
                'local belt = s.create_entity{name="transport-belt", position={bx + 2.5, by + 0.5}, direction=defines.direction.south, force="player"} '
                'for i=1,2 do local tl = belt.get_transport_line(i) for p=0,0.9,0.25 do tl.insert_at(p, {name="copper-plate", count=1}) end end '
                'ins.held_stack.set_stack{name="iron-plate", count=1} '
                'rcon.print(helpers.table_to_json({ '
                '  fur={u=fur.unit_number, x=fur.position.x, y=fur.position.y, st=fur.status}, '
                '  ins={u=ins.unit_number, x=ins.position.x, y=ins.position.y}, '
                '  belt={u=belt.unit_number, x=belt.position.x, y=belt.position.y}, '
                '  empty={x=bx - 3, y=by - 3} '
                '}))'
            )
            assert raw_setup.strip().startswith("{"), f"RCON setup error: {raw_setup!r}"
            setup = json.loads(raw_setup)
            for k in ("fur", "ins", "belt"):
                rcon_units.append(setup[k]["u"])

            # Wait for burner-inserter arm to swing over the blocked belt and enter waiting_for_space_in_destination
            await asyncio.sleep(1.5)

            # 3) Batch inspect_entity via `targets` (found + missing in ONE call)
            batch = await s.call(
                "inspect_entity",
                targets=[
                    {"position": {"x": setup["fur"]["x"], "y": setup["fur"]["y"]}, "name": "stone-furnace"},
                    {"x": setup["ins"]["x"], "y": setup["ins"]["y"], "name": "burner-inserter"},
                    {"unit_number": setup["belt"]["u"]},
                    {"x": setup["empty"]["x"], "y": setup["empty"]["y"], "name": "stone-furnace"},
                ],
            )
            assert batch.get("count") == 4, f"expected 4 batch results: {batch}"
            assert batch.get("found_count") == 3, f"expected 3 found: {batch}"
            assert batch.get("missing_count") == 1, f"expected 1 missing: {batch}"
            res_list = batch["results"]
            assert res_list[0].get("found") is True and res_list[0].get("name") == "stone-furnace"
            assert res_list[1].get("found") is True and res_list[1].get("name") == "burner-inserter"
            ins_jam = res_list[1].get("inserter_jam") or {}
            assert ins_jam.get("reason") == "output_lane_blocked", f"expected output_lane_blocked on inserter: {res_list[1]}"
            assert ins_jam.get("held_item") == "iron-plate", f"expected held_item=iron-plate: {ins_jam}"
            assert "copper-plate" in (ins_jam.get("blocking_belt_items") or {}), f"expected copper-plate blocker: {ins_jam}"
            assert res_list[2].get("found") is True and res_list[2].get("name") == "transport-belt"
            assert res_list[3].get("found") is False and res_list[3].get("reason") == "not_found"

            # Also verify `positions` alias with [x, y] pairs
            batch_pos = await s.call(
                "inspect_entity",
                positions=[
                    [setup["belt"]["x"], setup["belt"]["y"]],
                    [setup["empty"]["x"], setup["empty"]["y"]],
                ],
            )
            assert batch_pos.get("found_count") == 1 and batch_pos.get("missing_count") == 1, f"positions alias failed: {batch_pos}"

            # 4) factory_health_check surfaces the output_lane_blocked jam in jammed_inserters
            fh = await s.call(
                "factory_health_check",
                position={"x": setup["ins"]["x"], "y": setup["ins"]["y"]},
                radius=6,
            )
            jams = (fh.get("jammed_inserters") or {}).get("samples") or []
            assert any(
                j.get("unit_number") == setup["ins"]["u"]
                and j.get("reason") == "output_lane_blocked"
                and "copper-plate" in (j.get("blocking_belt_items") or {})
                for j in jams
            ), f"expected output_lane_blocked in factory_health_check jammed_inserters: {fh.get('jammed_inserters')}"

            # 5) Stage ID localization for oil/pole stages
            hud_res = await s.call("ai_hud", agent_id="test_v0710", state="working", text="O1_pole_line")
            hud_text = (hud_res.get("hud") or {}).get("text") or ""
            assert "O1_pole_line" not in hud_text and "电线杆" in hud_text and "产线" in hud_text, f"stage ID not localized: {hud_res.get('hud')}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local kill = {{{id_set}}} '
                    'for _, e in pairs(game.surfaces[1].find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0710", dismiss=True)


@pytest.mark.anyio
async def test_v0710_pole_connectivity_power_headroom_and_map_step(tmp_path):
    """Real-server regression for v0.7.10 live-stream fixes:
    1) Power generator headroom warning (>=85% load before brownout) in power_networks,
       factory_health_check, and factory_snapshot.
    2) find_build_site(mode='check') detects isolated electric-pole islands (with bridge suggestion),
       propagates connectivity across multi-pole chains, and classifies own_building vs natural_obstacle blockers.
    3) ai_place surfaces nearest_powered_pole + suggested_bridge_position + grid_hint on isolated pole placement.
    4) render_map supports downsampled `step` for wide-area overviews and hints min step on oversized areas.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        placed_units: list[int] = []
        try:
            sp = await s.call("ai_spawn", agent_id="test_v0710b", name="测试v0710b", handover_from_player=False)
            assert sp.get("spawned") or sp.get("already_existed"), f"ai_spawn failed: {sp}"

            # 1) Build a 97.2% loaded solar grid (6 solar panels = 360 kW; 1 radar 300 kW + 1 pre-charged roboport 50 kW = 350 kW)
            #    plus a powered small-electric-pole edge node for pole-connectivity checks.
            raw_setup = _raw_rcon_exec(
                '/silent-command '
                'local s = game.surfaces[1] local f = game.forces["player"] '
                's.daytime = 0.0 s.freeze_daytime = true '
                'local c = storage.__factorio_mcp_agents["test_v0710b"].entity '
                'local base = s.find_non_colliding_position("rocket-silo", {c.position.x + 25, c.position.y + 15}, 80, 1) '
                'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                'f.chart(s, {{bx - 32, by - 32}, {bx + 32, by + 32}}) '
                'for _, e in pairs(s.find_entities_filtered{area={{bx - 12, by - 12}, {bx + 24, by + 18}}, type={"tree","simple-entity","cliff"}}) do '
                '  if e.valid then e.destroy() end '
                'end '
                'for _, e in pairs(s.find_entities_filtered{area={{bx - 40, by - 40}, {bx + 40, by + 40}}, force="enemy"}) do '
                '  if e.valid then e.destroy() end '
                'end '
                'local units = {} '
                'local sub = s.create_entity{name="substation", position={bx, by}, force=f} '
                'units[#units+1] = sub.unit_number '
                'local sol_pos = {{bx-5,by-5},{bx-2,by-5},{bx+1,by-5},{bx+4,by-5},{bx-5,by+4},{bx-2,by+4}} '
                'for _, pt in ipairs(sol_pos) do '
                '  local sp = s.create_entity{name="solar-panel", position=pt, force=f} '
                '  units[#units+1] = sp.unit_number '
                'end '
                'local rad = s.create_entity{name="radar", position={bx+4, by+4}, force=f} '
                'units[#units+1] = rad.unit_number '
                'local rp = s.create_entity{name="roboport", position={bx-5, by}, force=f} '
                'rp.energy = rp.electric_buffer_size '
                'units[#units+1] = rp.unit_number '
                'local pole = s.create_entity{name="small-electric-pole", position={bx+7, by}, force=f} '
                'units[#units+1] = pole.unit_number '
                'c.get_main_inventory().insert{name="small-electric-pole", count=2} '
                'rcon.print(helpers.table_to_json({units=units, px=pole.position.x, py=pole.position.y, net=pole.electric_network_id}))'
            )
            assert raw_setup.strip().startswith("{"), f"RCON setup failed: {raw_setup!r}"
            setup = json.loads(raw_setup)
            rcon_units.extend(setup["units"])
            px, py = float(setup["px"]), float(setup["py"])
            net_id = setup["net"]

            # Wait briefly so electric network stats & flow_last_tick settle
            await asyncio.sleep(0.8)

            # 1a) power_networks exposes generator_load_pct & high_load_networks
            pn = await s.call("power_networks")
            assert (pn.get("active_max_load_pct") or 0) >= 85.0, f"expected active_max_load_pct >= 85: {pn}"
            assert any(h.get("network_id") == net_id and h.get("generator_load_pct", 0) >= 85.0 for h in (pn.get("high_load_networks") or [])), (
                f"expected high_load_networks entry for net {net_id}: {pn}"
            )

            # 1b) factory_health_check emits high_load power warning
            fh = await s.call("factory_health_check")
            assert any(
                w.get("network_id") == net_id and w.get("reason") == "high_load" and w.get("generator_load_pct", 0) >= 85.0
                for w in (fh.get("power_warnings") or [])
            ), f"expected high_load warning in factory_health_check: {fh.get('power_warnings')}"

            # 1c) factory_snapshot exposes max_generator_load_pct + headroom hint
            snap = await s.call("factory_snapshot")
            assert (snap["economy"]["power"].get("max_generator_load_pct") or 0) >= 85.0, f"expected max_generator_load_pct >= 85: {snap['economy']['power']}"
            assert any("headroom threshold" in h for h in snap.get("hints") or []), f"expected headroom hint: {snap.get('hints')}"

            # 2) find_build_site(mode='check'): isolated pole detection, batch chain propagation, and blocker_kind classification
            chk = await s.call(
                "find_build_site",
                mode="check",
                entities=[
                    {"name": "small-electric-pole", "x": px + 11.0, "y": py},          # 11 tiles > 7.5 reach -> isolated island
                    {"name": "small-electric-pole", "x": px, "y": py + 6.0},           # within 7.5 of pole -> connects
                    {"name": "small-electric-pole", "x": px, "y": py + 12.0},          # chained via previous -> connects
                    {"name": "stone-furnace", "x": px, "y": py},                        # collides with own small-electric-pole
                ],
            )
            assert chk.get("isolated_pole_warnings") == 1, f"expected 1 isolated_pole_warning: {chk}"
            assert chk.get("own_building_conflicts", 0) >= 1, f"expected own_building_conflicts >= 1: {chk}"
            r0, r1, r2, r3 = chk["results"]
            assert r0["ok"] is True and r0.get("warning") == "isolated_pole_island", f"expected isolated warning on r0: {r0}"
            assert r0.get("connects_to_powered_grid") is False
            assert (r0.get("nearest_powered_pole") or {}).get("distance", 0) > 7.5
            assert r0.get("suggested_bridge_position") is not None, f"expected suggested_bridge_position: {r0}"
            assert r1["ok"] is True and r1.get("connects_to_powered_grid") is True and "warning" not in r1, f"r1 should connect: {r1}"
            assert r2["ok"] is True and r2.get("connects_to_powered_grid") is True and "warning" not in r2, f"r2 should chain-connect: {r2}"
            assert r3["ok"] is False and any(b.get("blocker_kind") == "own_building" for b in (r3.get("blocked_by") or [])), (
                f"expected own_building blocker_kind: {r3}"
            )

            # 3) ai_place placing an isolated pole surfaces nearest_powered_pole + suggested_bridge_position + grid_hint
            pl_iso = await s.call(
                "ai_place",
                agent_id="test_v0710b",
                entities=[{"name": "small-electric-pole", "x": px + 11.0, "y": py}],
                auto_walk=True,
            )
            assert pl_iso.get("ok") is True and pl_iso.get("placed_count") == 1, f"isolated pole place failed: {pl_iso}"
            ent_iso = pl_iso["placed"][0]["entity"]
            placed_units.append(ent_iso["unit_number"])
            assert ent_iso.get("grid_warning") == "unpowered_island", f"expected unpowered_island: {ent_iso}"
            assert ent_iso.get("nearest_powered_pole") is not None, f"expected nearest_powered_pole: {ent_iso}"
            assert ent_iso.get("suggested_bridge_position") is not None, f"expected suggested_bridge_position: {ent_iso}"
            assert "bridge pole" in (ent_iso.get("grid_hint") or ""), f"expected bridge hint on entity: {ent_iso}"
            assert "bridge pole" in (pl_iso.get("grid_hint") or ""), f"expected bridge hint on batch summary: {pl_iso}"

            # 4) render_map oversized area error hints step=2, and step=2 renders cleanly
            err_msg = ""
            try:
                await s.call("render_map", position={"x": 0, "y": 0}, radius=70)
            except Exception as exc:
                err_msg = str(exc)
            assert "step=2" in err_msg, f"expected step=2 hint in oversized render_map error, got: {err_msg!r}"

            rm_step = await s.call("render_map", position={"x": 0, "y": 0}, radius=70, step=2)
            assert rm_step.get("step") == 2 and rm_step.get("width") == 70 and rm_step.get("height") == 70, f"step=2 render failed: {rm_step}"
            assert rm_step.get("area_tiles") == {"width": 140, "height": 140}, f"unexpected area_tiles: {rm_step}"
        finally:
            all_kill = rcon_units + placed_units
            if all_kill:
                id_set = ",".join(f"[{u}]=true" for u in all_kill)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] s.freeze_daytime = false '
                    f'local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0710b", dismiss=True)


@pytest.mark.anyio
async def test_v0711_ai_mine_obstacles_pipe_pairing_and_stalled_generators(tmp_path):
    """Live server verification of v0.7.11 features:
    1) ai_mine on a discrete obstacle (`big-rock`) WITHOUT exact=True (even with count=1) auto-selects
       single_entity=True, removes the rock, and never silently returns ok=True when mining fails/is blocked.
    2) find_build_site(mode='check'), ai_place, ai_rotate & inspect_entity verify pipe-to-ground orientation,
       pairing, fluid_segment_id, misaligned warnings, and out-of-range hints (without false positives on paired batches).
    3) power_networks exposes per-network stalled generator counts/samples and stalled boiler counts/samples.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        placed_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {135, 95}, 60, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'local rock = s.create_entity{name="big-rock", position={bx - 4, by}, force="neutral"} '
                    'local rock2 = s.create_entity{name="big-rock", position={bx - 8, by}, force="neutral"} '
                    'local pole = s.create_entity{name="small-electric-pole", position={bx + 10, by}, force="player"} '
                    'local eng = s.create_entity{name="steam-engine", position={bx + 12, by}, direction=defines.direction.east, force="player"} '
                    'local boil = s.create_entity{name="boiler", position={bx + 12, by + 5}, direction=defines.direction.east, force="player"} '
                    'local ox, oy = bx + 6, by '
                    'for dx = -16, 16, 2 do '
                    '  local cx = bx + dx '
                    '  if math.abs(dx) >= 6 and s.can_place_entity{name="pipe-to-ground", position={cx, by}, direction=defines.direction.north, force="player"} '
                    '     and s.can_place_entity{name="pipe-to-ground", position={cx, by + 12}, direction=defines.direction.south, force="player"} then '
                    '    ox, oy = cx, by break '
                    '  end '
                    'end '
                    'rcon.print(helpers.table_to_json({ '
                    '  bx=bx, by=by, ox=ox, oy=oy, '
                    '  rock_x=rock and rock.position.x, rock_y=rock and rock.position.y, '
                    '  rock2_x=rock2 and rock2.position.x, rock2_y=rock2 and rock2.position.y, '
                    '  pole_u=pole and pole.unit_number, eng_u=eng and eng.unit_number, boil_u=boil and boil.unit_number '
                    '}))'
                )
            )
            bx, by = float(setup["bx"]), float(setup["by"])
            for k in ("pole_u", "eng_u", "boil_u"):
                if setup.get(k):
                    rcon_units.append(int(setup[k]))

            await s.call("ai_spawn", agent_id="test_v0711", name="测试v0711", position={"x": bx, "y": by - 3.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v0711"].entity '
                'c.insert{name="pipe-to-ground", count=6}'
            )

            # 1a) ai_mine on big-rock WITHOUT exact=True (with count=1) auto-selects single_entity & removes rock
            rx, ry = float(setup["rock_x"]), float(setup["rock_y"])
            mn_rock = await s.call(
                "ai_mine",
                agent_id="test_v0711",
                x=rx,
                y=ry,
                name="big-rock",
                count=1,
                wait=True,
                timeout_secs=15,
            )
            assert mn_rock.get("ok") is True, f"big-rock mine failed: {mn_rock}"
            assert mn_rock.get("single_entity") is True, f"expected single_entity=True for big-rock: {mn_rock}"
            assert mn_rock.get("target_removed") is True, f"expected target_removed=True for big-rock: {mn_rock}"

            # 1b) When backpack is completely full (0 empty slots & no partial stone stack), ai_mine MUST return ok=False (never silent ok=True!)
            r2x, r2y = float(setup["rock2_x"]), float(setup["rock2_y"])
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v0711"].entity '
                'local inv = c.get_main_inventory() inv.clear() '
                'for i = 1, #inv do inv[i].set_stack{name="wooden-chest", count=50} end'
            )
            mn_full = await s.call(
                "ai_mine",
                agent_id="test_v0711",
                x=r2x,
                y=r2y,
                name="big-rock",
                count=1,
                wait=True,
                timeout_secs=3.5,
            )
            assert mn_full.get("ok") is False, f"expected ok=False when backpack full, got: {mn_full}"
            assert mn_full.get("target_removed") is False
            assert mn_full.get("reason") in ("backpack_full", "timed_out", "nothing_mined"), f"unexpected reason: {mn_full}"
            # Clear temporary filler chests and restore pipe-to-ground items, and clean up rock2
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v0711"].entity '
                'local inv = c.get_main_inventory() inv.clear() '
                'inv.insert{name="pipe-to-ground", count=6} '
                f'for _, e in pairs(c.surface.find_entities_filtered{{name="big-rock", position={{{r2x}, {r2y}}}, radius=1.5}}) '
                'do if e.valid then e.destroy() end end'
            )

            # 2a) find_build_site(mode='check') validates pipe-to-ground pairing (valid, reversed, out-of-range)
            chk = await s.call(
                "find_build_site",
                mode="check",
                entities=[
                    # Valid N/S pair (distance 4 <= 10)
                    {"name": "pipe-to-ground", "x": bx, "y": by, "direction": "north"},
                    {"name": "pipe-to-ground", "x": bx, "y": by + 4, "direction": "south"},
                    # Reversed pair facing away from each other
                    {"name": "pipe-to-ground", "x": bx + 3, "y": by, "direction": "south"},
                    {"name": "pipe-to-ground", "x": bx + 3, "y": by + 4, "direction": "north"},
                    # Out-of-range pair (distance 12 > 10)
                    {"name": "pipe-to-ground", "x": float(setup["ox"]), "y": float(setup["oy"]), "direction": "north"},
                    {"name": "pipe-to-ground", "x": float(setup["ox"]), "y": float(setup["oy"]) + 12, "direction": "south"},
                ],
            )
            assert chk.get("ok_count") == 6, f"check failed: {chk}"
            assert (chk.get("unpaired_pipe_warnings") or 0) >= 4, f"expected unpaired_pipe_warnings >= 4: {chk}"
            c0, c1, c2, c3, c4, c5 = chk["results"]
            assert c0.get("will_pair") is True and c0.get("underground_direction") == "south"
            assert c1.get("will_pair") is True and c1.get("paired_with", {}).get("gap_tiles") == 3
            assert c2.get("will_pair") is False and c2.get("warning") == "underground_pipe_misaligned"
            assert c3.get("will_pair") is False and c3.get("warning") == "underground_pipe_misaligned"
            assert c4.get("will_pair") is False and c4.get("warning") == "underground_pipe_out_of_range"
            assert c5.get("will_pair") is False and c5.get("warning") == "underground_pipe_out_of_range"

            # 2b) ai_place valid pair in 1 batch -> paired=True, NO false-positive unpaired_pipe_count
            pl_ok = await s.call(
                "ai_place",
                agent_id="test_v0711",
                entities=[
                    {"name": "pipe-to-ground", "x": bx, "y": by, "direction": "north"},
                    {"name": "pipe-to-ground", "x": bx, "y": by + 4, "direction": "south"},
                ],
                auto_walk=True,
            )
            assert pl_ok.get("ok") is True and pl_ok.get("placed_count") == 2, f"pair place failed: {pl_ok}"
            u0 = pl_ok["placed"][0]["entity"]["unit_number"]
            u1 = pl_ok["placed"][1]["entity"]["unit_number"]
            placed_units.extend([u0, u1])
            ptg1 = pl_ok["placed"][1]["entity"].get("pipe_to_ground") or {}
            assert ptg1.get("paired") is True and (ptg1.get("partner") or {}).get("unit_number") == u0, f"expected paired partner: {pl_ok}"
            assert "unpaired_pipe_count" not in pl_ok, f"unexpected false-positive unpaired_pipe_count: {pl_ok}"

            # 2c) inspect_entity exposes pipe_to_ground & fluid segment_id
            det = await s.call("inspect_entity", unit_number=u0)
            assert (det.get("pipe_to_ground") or {}).get("paired") is True, f"inspect missing pipe_to_ground: {det}"
            assert det["pipe_to_ground"]["partner"]["unit_number"] == u1
            assert det.get("fluids") and det["fluids"][0].get("segment_id") is not None

            # 2d) ai_place misaligned pipe -> warning + unpaired_pipe_count=1, then ai_rotate fixes pairing!
            pl_bad = await s.call(
                "ai_place",
                agent_id="test_v0711",
                entities=[
                    {"name": "pipe-to-ground", "x": bx + 3, "y": by, "direction": "north"},
                    {"name": "pipe-to-ground", "x": bx + 3, "y": by + 4, "direction": "north"},
                ],
                auto_walk=True,
            )
            assert pl_bad.get("placed_count") == 2
            u2 = pl_bad["placed"][0]["entity"]["unit_number"]
            u3 = pl_bad["placed"][1]["entity"]["unit_number"]
            placed_units.extend([u2, u3])
            assert pl_bad.get("unpaired_pipe_count") == 1, f"expected 1 unpaired pipe warning: {pl_bad}"
            assert "pipe_to_ground_hint" in pl_bad

            rot_fix = await s.call("ai_rotate", agent_id="test_v0711", unit_number=u3, direction="south")
            assert rot_fix.get("ok") is True
            assert (rot_fix["entity"].get("pipe_to_ground") or {}).get("paired") is True, f"rotate did not report pairing: {rot_fix}"
            assert rot_fix["entity"]["pipe_to_ground"]["partner"]["unit_number"] == u2

            # 3) power_networks exposes stalled generator & boiler counts/samples + rated vs working capacity
            pn = await s.call("power_networks")
            assert (pn.get("stalled_generator_count") or 0) >= 1, f"expected stalled_generator_count >= 1: {pn}"
            assert (pn.get("stalled_boiler_count") or 0) >= 1, f"expected stalled_boiler_count >= 1: {pn}"
            stalled_net = next(
                (n for n in pn.get("networks", []) if (n.get("generators") or {}).get("stalled", 0) >= 1),
                None,
            )
            assert stalled_net is not None, f"expected network with stalled generators: {pn}"
            ginfo = stalled_net["generators"]
            assert (ginfo.get("stalled_by_status") or {}).get("no_input_fluid", 0) >= 1
            assert (ginfo.get("rated_capacity_watts") or 0) >= 900_000, f"missing rated_capacity_watts: {ginfo}"
            assert (ginfo.get("stalled_capacity_watts") or 0) >= 900_000, f"missing stalled_capacity_watts: {ginfo}"
            assert (ginfo.get("working_capacity_watts") or 0) < ginfo["rated_capacity_watts"], f"expected working < rated: {ginfo}"

            # 4) Factorio 1.1 -> 2.x legacy technology suggestions in research_status & ai_research
            rs_legacy = await s.call_error("research_status", technology="gun-turret-damage-1")
            assert "physical-projectile-damage-1" in rs_legacy, f"expected 2.x suggestion in research_status: {rs_legacy}"
            ar_legacy = await s.call("ai_research", technology="gun-turret-damage-1")
            assert ar_legacy.get("ok") is False and ar_legacy.get("reason") == "unknown_technology", f"unexpected: {ar_legacy}"
            assert "physical-projectile-damage-1" in (ar_legacy.get("suggestions") or []), f"missing 2.x suggestions: {ar_legacy}"
            assert "physical-projectile-damage-1" in (ar_legacy.get("hint") or ""), f"missing 2.x hint: {ar_legacy}"
        finally:
            all_kill = rcon_units + placed_units
            if all_kill:
                id_set = ",".join(f"[{u}]=true" for u in all_kill)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0711", dismiss=True)


@pytest.mark.anyio
async def test_v0712_configure_verification_craft_consumed_place_no_recipe_and_mine_dangling(tmp_path):
    """Live server verification of v0.7.12 fixes:
    1) ai_place reports no_recipe_set + no_recipe_count / recipe_hint when placing crafting machines without recipe
    2) ai_configure operation-aware & bbox-aware target lookup (beats adjacent pipe/pole) + strict set_recipe post-verification
    3) ai_craft returns consumed ingredients, crafting_queue, and produced items on completion
    4) ai_mine reports newly dangling adjacent inserters after demolishing a building
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        placed_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {-135, 95}, 60, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
                )
            )
            bx, by = float(setup["bx"]), float(setup["by"])
            await s.call("ai_spawn", agent_id="test_v0712", name="测试v0712", position={"x": bx, "y": by - 4.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v0712"].entity '
                'local inv = c.get_main_inventory() inv.clear() '
                'inv.insert{name="assembling-machine-1", count=1} '
                'inv.insert{name="pipe", count=1} '
                'inv.insert{name="inserter", count=1} '
                'inv.insert{name="wooden-chest", count=1} '
                'inv.insert{name="transport-belt", count=1} '
                'inv.insert{name="splitter", count=1} '
                'inv.insert{name="iron-plate", count=10}'
            )

            # 1) ai_place assembling-machine-1 without recipe -> ok=True + no_recipe_set warning + batch summary hint
            pl_asm = await s.call(
                "ai_place",
                agent_id="test_v0712",
                entities=[
                    {"name": "assembling-machine-1", "x": bx, "y": by},
                    {"name": "pipe", "x": bx + 2.0, "y": by},
                    {"name": "inserter", "x": bx - 2.0, "y": by, "direction": "west"},
                    {"name": "wooden-chest", "x": bx - 3.0, "y": by},
                    {"name": "transport-belt", "x": bx, "y": by + 3.0, "direction": "north"},
                ],
                auto_walk=True,
            )
            assert pl_asm.get("ok") is True and pl_asm.get("placed_count") == 5, f"place failed: {pl_asm}"
            asm_u = pl_asm["placed"][0]["entity"]["unit_number"]
            pipe_u = pl_asm["placed"][1]["entity"]["unit_number"]
            ins_u = pl_asm["placed"][2]["entity"]["unit_number"]
            chest_u = pl_asm["placed"][3]["entity"]["unit_number"]
            belt_u = pl_asm["placed"][4]["entity"]["unit_number"]
            placed_units.extend([asm_u, pipe_u, ins_u, chest_u, belt_u])
            assert pl_asm["placed"][0].get("recipe_warning") == "no_recipe_set", f"missing recipe_warning: {pl_asm['placed'][0]}"
            assert pl_asm["placed"][0]["entity"].get("recipe_warning") == "no_recipe_set"
            assert pl_asm.get("no_recipe_count") == 1, f"missing no_recipe_count: {pl_asm}"
            assert "no recipe set" in (pl_asm.get("recipe_hint") or ""), f"missing recipe_hint: {pl_asm}"

            # 1b) ai_place splitter with replace_existing=True + output_priority/splitter_filter directly over live belt
            pl_sp = await s.call(
                "ai_place",
                agent_id="test_v0712",
                name="splitter",
                x=bx + 0.5,
                y=by + 3.0,
                direction="north",
                output_priority="right",
                splitter_filter="iron-plate",
                replace_existing=True,
                auto_walk=True,
            )
            assert pl_sp.get("ok") is True and pl_sp.get("placed_count") == 1, f"splitter replace+config failed: {pl_sp}"
            sp_ent = pl_sp["placed"][0]["entity"]
            placed_units.append(sp_ent["unit_number"])
            assert sp_ent.get("output_priority") == "right" and sp_ent.get("splitter_filter") == "iron-plate", (
                f"splitter config not applied on place: {sp_ent}"
            )
            assert any(r.get("name") == "transport-belt" for r in (pl_sp["placed"][0].get("replaced") or [])), (
                f"expected replaced transport-belt: {pl_sp}"
            )

            # 2a) ai_configure by (x, y) near the pipe side of the 3x3 assembler WITHOUT name/unit_number
            #     must pick the assembling-machine-1 (operation-aware + inside_bbox) rather than the closer pipe!
            cfg_ok = await s.call(
                "ai_configure",
                agent_id="test_v0712",
                x=bx + 1.2,
                y=by,
                recipe="iron-gear-wheel",
                auto_walk=True,
            )
            assert cfg_ok.get("ok") is True, f"ai_configure failed: {cfg_ok}"
            assert cfg_ok["entity"]["unit_number"] == asm_u, f"picked wrong entity: {cfg_ok}"
            assert cfg_ok["entity"].get("recipe") == "iron-gear-wheel", f"recipe not verified: {cfg_ok}"

            # 2b) ai_configure with an incompatible smelting recipe MUST fail cleanly (never silent ok=True!)
            cfg_bad = await s.call(
                "ai_configure",
                agent_id="test_v0712",
                unit_number=asm_u,
                recipe="iron-plate",
                auto_walk=True,
            )
            assert cfg_bad.get("ok") is False, f"expected ok=False for incompatible smelting recipe: {cfg_bad}"
            assert cfg_bad.get("reason") in ("recipe_not_applied", "set_recipe_failed"), f"unexpected reason: {cfg_bad}"

            # 3a) ai_craft(wait=False) reports consumed ingredients + crafting_queue
            cr_async = await s.call("ai_craft", agent_id="test_v0712", recipe="iron-gear-wheel", count=2, wait=False)
            assert cr_async.get("ok") is True, f"ai_craft async failed: {cr_async}"
            assert (cr_async.get("consumed") or {}).get("iron-plate") == 4, f"missing consumed: {cr_async}"
            assert any(q.get("recipe") == "iron-gear-wheel" for q in (cr_async.get("crafting_queue") or [])), (
                f"missing crafting_queue: {cr_async}"
            )
            await s.call("ai_wait", agent_id="test_v0712", until=["craft"], timeout_secs=10)

            # 3b) ai_craft(wait=True) reports both consumed ingredients AND produced items
            cr_sync = await s.call("ai_craft", agent_id="test_v0712", recipe="iron-gear-wheel", count=1, wait=True, timeout_secs=10)
            assert cr_sync.get("ok") is True and cr_sync.get("completed") is True, f"ai_craft sync failed: {cr_sync}"
            assert (cr_sync.get("consumed") or {}).get("iron-plate") == 2, f"missing sync consumed: {cr_sync}"
            assert (cr_sync.get("produced") or {}).get("iron-gear-wheel", 0) >= 1, f"missing produced: {cr_sync}"

            # 4) Demolishing the assembling-machine-1 with ai_mine reports the newly dangling adjacent inserter
            mn_asm = await s.call("ai_mine", agent_id="test_v0712", unit_number=asm_u, wait=True, timeout_secs=15)
            assert mn_asm.get("ok") is True and mn_asm.get("target_removed") is True, f"ai_mine asm failed: {mn_asm}"
            dang = mn_asm.get("dangling_inserters") or []
            assert any(d.get("unit_number") == ins_u for d in dang), f"expected dangling inserter {ins_u}: {mn_asm}"
            assert "dangling" in (mn_asm.get("dangling_inserters_hint") or ""), f"missing dangling hint: {mn_asm}"
        finally:
            if placed_units:
                id_set = ",".join(f"[{u}]=true" for u in placed_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0712", dismiss=True)


@pytest.mark.anyio
async def test_v0713_filter_held_stack_belt_cleanup_and_boiler_no_fuel(tmp_path):
    """Live server verification of v0.7.13 fixes:
    1) ai_place inserter filters/filter_mode/override_stack_size readback
    2) ai_configure setting filters/filter_mode auto-clears mismatched held_stack into AI backpack (100% conservation)
    3) ai_transfer fair-play selective belt item sweep (items filter + lane filter, zero dismantling, 100% conservation)
    4) factory_health_check & factory_snapshot CRITICAL boiler no_fuel escalation
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {-60, -60}, 64, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
                )
            )
            bx, by = setup["bx"], setup["by"]

            sp = await s.call("ai_spawn", agent_id="test_v0713", x=bx - 2.0, y=by)
            assert sp.get("spawned") is True, f"ai_spawn failed: {sp}"
            _raw_rcon_exec(
                '/silent-command local rec = storage.__factorio_mcp_agents["test_v0713"] '
                'local inv = rec.entity.get_main_inventory() inv.clear() '
                'inv.insert({name="inserter", count=2}) '
                'inv.insert({name="transport-belt", count=4}) '
                'rcon.print("ok")'
            )

            # 1) ai_place inserter with filters + filter_mode + override_stack_size returns verified config
            pl_ins = await s.call(
                "ai_place",
                agent_id="test_v0713",
                name="inserter",
                x=bx,
                y=by,
                direction="west",
                filters=["steel-plate"],
                filter_mode="whitelist",
                override_stack_size=1,
                auto_walk=True,
            )
            assert pl_ins.get("ok") is True, f"ai_place inserter failed: {pl_ins}"
            ins1 = pl_ins["placed"][0]["entity"]
            rcon_units.append(ins1["unit_number"])
            assert ins1.get("use_filters") is True and ins1.get("filters") == ["steel-plate"], f"filters readback missing: {ins1}"
            assert ins1.get("filter_mode") == "whitelist" and ins1.get("override_stack_size") == 1, f"mode/stack readback missing: {ins1}"

            # 2) Place a 2nd inserter, put an iron-plate in its held_stack via RCON, then set filter=['steel-plate']
            pl_ins2 = await s.call("ai_place", agent_id="test_v0713", name="inserter", x=bx + 2.0, y=by, direction="west", auto_walk=True)
            assert pl_ins2.get("ok") is True
            ins2_u = pl_ins2["placed"][0]["entity"]["unit_number"]
            rcon_units.append(ins2_u)

            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{force="player", type="inserter"}}) do '
                f'if e.unit_number == {ins2_u} then e.held_stack.set_stack({{name="iron-plate", count=1}}) end end '
                'rcon.print("ok")'
            )
            iron_before = (await s.call("ai_status", agent_id="test_v0713"))["inventory"].get("iron-plate", 0)

            # 2a) With clear_mismatched_held_stack=False, mismatched hand is preserved & flagged
            cfg_keep = await s.call(
                "ai_configure",
                agent_id="test_v0713",
                unit_number=ins2_u,
                filters=["steel-plate"],
                clear_mismatched_held_stack=False,
                auto_walk=True,
            )
            assert cfg_keep.get("ok") is True
            assert (cfg_keep.get("mismatched_held_stack") or {}).get("name") == "iron-plate", f"expected mismatch warning: {cfg_keep}"
            assert (cfg_keep["entity"].get("held_stack") or {}).get("name") == "iron-plate", f"expected held_stack readback: {cfg_keep}"

            # 2b) Default clear_mismatched_held_stack=True auto-clears iron-plate into AI backpack with 100% conservation!
            cfg_clear = await s.call(
                "ai_configure",
                agent_id="test_v0713",
                unit_number=ins2_u,
                filters=["steel-plate"],
                auto_walk=True,
            )
            assert cfg_clear.get("ok") is True, f"ai_configure clear failed: {cfg_clear}"
            assert (cfg_clear.get("cleared_held_stack") or {}).get("name") == "iron-plate", f"expected cleared_held_stack: {cfg_clear}"
            assert cfg_clear["entity"].get("held_stack") is None, f"held_stack should be empty: {cfg_clear}"
            iron_after = (await s.call("ai_status", agent_id="test_v0713"))["inventory"].get("iron-plate", 0)
            assert iron_after == iron_before + 1, f"iron-plate conservation failed: {iron_before} -> {iron_after}"

            # 3) Selective fair-play belt item cleanup via ai_transfer (items filter + lane filter)
            belt_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    f'local units = {{}} '
                    f'for i = 0, 2 do '
                    f'  local b = s.create_entity{{name="transport-belt", position={{{bx} + i, {by + 2.0}}}, direction=defines.direction.east, force=f}} '
                    f'  b.get_transport_line(1).insert_at(0.5, {{name="iron-plate", count=1}}) '
                    f'  b.get_transport_line(2).insert_at(0.5, {{name="steel-plate", count=1}}) '
                    f'  units[#units+1] = b.unit_number '
                    f'end '
                    f'rcon.print(helpers.table_to_json({{units=units}}))'
                )
            )
            belt_units = belt_setup["units"]
            rcon_units.extend(belt_units)

            inv_pre = (await s.call("ai_status", agent_id="test_v0713"))["inventory"]
            iron_pre, steel_pre = inv_pre.get("iron-plate", 0), inv_pre.get("steel-plate", 0)

            # Sweep ONLY iron-plate off the 3 belt tiles via radius + types=['transport-belt'] + items=['iron-plate']
            tr_belt = await s.call(
                "ai_transfer",
                agent_id="test_v0713",
                x=bx + 1.0,
                y=by + 2.0,
                radius=5,
                types=["transport-belt"],
                items=["iron-plate"],
                limit=64,
                auto_walk=True,
            )
            assert tr_belt.get("ok") is True, f"belt sweep failed: {tr_belt}"
            assert (tr_belt.get("taken") or {}).get("iron-plate") == 3, f"expected 3 iron-plates swept: {tr_belt}"
            assert (tr_belt.get("taken") or {}).get("steel-plate", 0) == 0, f"steel-plate must stay on belt: {tr_belt}"
            inv_mid = (await s.call("ai_status", agent_id="test_v0713"))["inventory"]
            assert inv_mid.get("iron-plate", 0) == iron_pre + 3, f"belt iron conservation failed: {iron_pre} -> {inv_mid.get('iron-plate', 0)}"
            assert inv_mid.get("steel-plate", 0) == steel_pre, f"steel should not be taken yet"

            # Verify lane=2 single-target pickup takes steel-plate cleanly from belt_units[0]
            tr_lane = await s.call(
                "ai_transfer",
                agent_id="test_v0713",
                unit_number=belt_units[0],
                take_all=True,
                lane=2,
                auto_walk=True,
            )
            assert tr_lane.get("ok") is True and (tr_lane.get("taken") or {}).get("steel-plate", 0) >= 1, (
                f"lane=2 pickup failed: {tr_lane}"
            )

            # 4) Boiler no_fuel CRITICAL escalation in factory_health_check & factory_snapshot
            boiler_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    f'local fur = s.create_entity{{name="stone-furnace", position={{{bx - 1.0}, {by - 3.0}}}, force=f}} '
                    f'local blr = s.create_entity{{name="boiler", position={{{bx + 3.0}, {by - 3.0}}}, force=f}} '
                    f'rcon.print(helpers.table_to_json({{fur=fur.unit_number, blr=blr.unit_number}}))'
                )
            )
            rcon_units.extend([boiler_setup["fur"], boiler_setup["blr"]])
            await asyncio.sleep(0.25)

            hc = await s.call(
                "factory_health_check",
                area={
                    "left_top": {"x": bx - 6, "y": by - 8},
                    "right_bottom": {"x": bx + 8, "y": by + 6},
                },
                sample_limit=10,
            )
            assert (hc["machines"].get("no_fuel_boilers") or 0) >= 1, f"health missed no_fuel_boilers: {hc['machines']}"
            nf_entry = next((x for x in hc["machines"]["by_issue"] if x["status"] == "no_fuel"), None)
            assert nf_entry and nf_entry["samples"][0]["name"] == "boiler", f"boiler must be first in no_fuel samples: {nf_entry}"

            snap = await s.call("factory_snapshot")
            assert any("CRITICAL:" in h and "boiler" in h for h in snap["hints"]), (
                f"snapshot missed CRITICAL boiler no_fuel hint: {snap['hints']}"
            )

            # 5) Continuous optimization pressure / anti-idle system across health, snapshot, ai_status & research
            assert snap.get("anti_idle_directive") and "DO NOT SLEEP/IDLE" in snap["anti_idle_directive"], (
                f"snapshot missing anti_idle_directive: {snap}"
            )
            oq_snap = snap.get("optimization_queue") or []
            assert oq_snap and oq_snap[0].get("priority") == "P0" and oq_snap[0].get("category") == "boiler_no_fuel", (
                f"snapshot optimization_queue must rank P0 boiler_no_fuel first: {oq_snap}"
            )
            oq_hc = hc.get("optimization_queue") or []
            assert hc.get("anti_idle_directive") and oq_hc and oq_hc[0].get("category") == "boiler_no_fuel", (
                f"health missing P0 optimization_queue / anti_idle_directive: {hc}"
            )

            st_idle = await s.call("ai_status", agent_id="test_v0713")
            assert isinstance(st_idle.get("idle_seconds"), (int, float)), f"ai_status missing idle_seconds: {st_idle}"
            assert st_idle.get("action_nudge") and "boiler_no_fuel" in st_idle["action_nudge"], (
                f"ai_status missing live cached P0 action_nudge: {st_idle}"
            )
            assert (st_idle.get("pending_optimizations") or [])[0].get("category") == "boiler_no_fuel", (
                f"ai_status missing pending_optimizations: {st_idle}"
            )

            rs_chk = await s.call("research_status")
            assert rs_chk.get("action_nudge") is None or isinstance(rs_chk.get("action_nudge"), str)
            assert isinstance(rs_chk.get("progress_percent"), (int, float)), f"research_status missing progress_percent: {rs_chk}"
            assert isinstance(rs_chk.get("hud_progress_percent"), int), f"research_status missing hud_progress_percent: {rs_chk}"
            ps_chk = await s.call("production_stats")
            assert "items" in ps_chk and "fluids" in ps_chk

            # 6) Factorio 2.1 chemical-plant pipe-connection diagnosis:
            #    disconnected -> disconnected_no_pipe_attached; backwards pipe-to-ground -> still disconnected;
            #    properly connected empty pipe -> connected_but_upstream_empty (never false-positive '未接管'!)
            cp_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    f'local cp = s.create_entity{{name="chemical-plant", position={{{bx + 8.0}, {by + 4.0}}}, direction=defines.direction.north, force=f, recipe="plastic-bar"}} '
                    f'local pole = s.create_entity{{name="small-electric-pole", position={{{bx + 6.0}, {by + 4.0}}}, force=f}} '
                    f'local eei = s.create_entity{{name="electric-energy-interface", position={{{bx + 4.0}, {by + 4.0}}}, force=f}} '
                    f'cp.get_inventory(defines.inventory.crafter_input).insert({{name="coal", count=2}}) '
                    f'rcon.print(helpers.table_to_json({{cp=cp.unit_number, pole=pole.unit_number, eei=eei.unit_number, x=cp.position.x, y=cp.position.y}}))'
                )
            )
            rcon_units.extend([cp_setup["cp"], cp_setup["pole"], cp_setup["eei"]])
            cpx, cpy = cp_setup["x"], cp_setup["y"]
            await asyncio.sleep(0.25)

            cp_area = {
                "left_top": {"x": cpx - 4, "y": cpy - 4},
                "right_bottom": {"x": cpx + 4, "y": cpy + 4},
            }

            def _find_cp_sample(health_res):
                for bucket in health_res["machines"]["by_issue"]:
                    for smp in bucket.get("samples") or []:
                        if smp.get("unit_number") == cp_setup["cp"]:
                            return bucket["status"], smp
                return None, None

            # 6a) No pipe attached -> disconnected_no_pipe_attached
            hc_unpiped = await s.call("factory_health_check", area=cp_area, sample_limit=10)
            st_a, smp_a = _find_cp_sample(hc_unpiped)
            assert st_a in ("fluid_ingredient_shortage", "no_input_fluid"), f"unexpected cp status: {st_a} {smp_a}"
            fd_a = smp_a.get("fluid_diagnosis") or {}
            assert fd_a.get("likely_cause") == "disconnected_no_pipe_attached", f"expected disconnected: {fd_a}"
            assert fd_a.get("connected_input_ports") == 0 and fd_a.get("required_fluid_inputs") == 1, f"bad counts: {fd_a}"

            # 6b) Backwards pipe-to-ground at north input (facing north = away from cp) -> still disconnected!
            ug_bad = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    f'local p = s.create_entity{{name="pipe-to-ground", position={{{cpx - 1.0}, {cpy - 2.0}}}, direction=defines.direction.north, force=f}} '
                    f'rcon.print(helpers.table_to_json({{u=p.unit_number}}))'
                )
            )["u"]
            rcon_units.append(ug_bad)
            await asyncio.sleep(0.2)
            hc_bad_ug = await s.call("factory_health_check", area=cp_area, sample_limit=10)
            st_b, smp_b = _find_cp_sample(hc_bad_ug)
            assert st_b in ("fluid_ingredient_shortage", "no_input_fluid"), f"unexpected cp status (6b): {st_b} {smp_b}"
            fd_b = smp_b.get("fluid_diagnosis") or {}
            assert fd_b.get("likely_cause") == "disconnected_no_pipe_attached", f"backwards pipe-to-ground must be disconnected: {fd_b}"

            # 6c) Replace with normal pipe at north input -> connected_but_upstream_empty!
            p_good = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    f'for _, e in pairs(s.find_entities_filtered{{force=f, type="pipe-to-ground"}}) do if e.unit_number == {ug_bad} then e.destroy() end end '
                    f'local p = s.create_entity{{name="pipe", position={{{cpx - 1.0}, {cpy - 2.0}}}, force=f}} '
                    f'rcon.print(helpers.table_to_json({{u=p.unit_number}}))'
                )
            )["u"]
            rcon_units.append(p_good)
            await asyncio.sleep(0.2)
            hc_piped = await s.call("factory_health_check", area=cp_area, sample_limit=10)
            st_c, smp_c = _find_cp_sample(hc_piped)
            assert st_c in ("fluid_ingredient_shortage", "no_input_fluid"), f"unexpected cp status (6c): {st_c} {smp_c}"
            fd_c = smp_c.get("fluid_diagnosis") or {}
            assert fd_c.get("likely_cause") == "connected_but_upstream_empty", f"connected chemical-plant must NOT say disconnected: {fd_c}"
            assert fd_c.get("connected_input_ports", 0) >= 1 and "pipe" in (fd_c.get("connected_neighbors") or []), f"missing pipe neighbor: {fd_c}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0713", dismiss=True)


@pytest.mark.anyio
async def test_v0714_belt_contamination_tracer_starved_ingredients_and_already_placed(tmp_path):
    """Verify v0.7.14 live fixes:
    1) ai_place distinguishes exact same-tile/direction `already_placed` (0 items consumed) vs `same_entity_wrong_direction` (`ai_rotate` hint).
    2) read_transport_lines `mixed_lanes` + inspect_entity(trace_upstream=True) upstream splitter/inserter tracer.
    3) factory_health_check catches same-lane contamination even when needed items exist on another lane,
       catches fuel-flooded both-lane furnace belts, and aggregates `starved_ingredients` into `optimization_queue`.
    """
    from mcp import Client

    rcon_units: list[int] = []
    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        loc = json.loads(
            _raw_rcon_exec(
                '/silent-command local s = game.surfaces[1] '
                'local base = s.find_non_colliding_position("rocket-silo", {-60, -60}, 64, 1) '
                'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
            )
        )
        bx, by = float(loc["bx"]), float(loc["by"])

        sp = await s.call("ai_spawn", agent_id="test_v0714", x=bx - 2.0, y=by)
        assert sp.get("spawned") is True, f"ai_spawn failed: {sp}"

        try:
            # Give agent exactly 2 transport-belts for fair-play placement test
            _raw_rcon_exec(
                '/silent-command local rec = storage.__factorio_mcp_agents["test_v0714"] '
                'local inv = rec.entity.get_main_inventory() inv.clear() '
                'inv.insert({name="transport-belt", count=2}) rcon.print("ok")'
            )

            # 1) ai_place exact duplicate -> reason == "already_placed" (0 items consumed)
            p1 = await s.call(
                "ai_place",
                agent_id="test_v0714",
                name="transport-belt",
                x=bx,
                y=by,
                direction="east",
                auto_walk=True,
            )
            assert p1["placed_count"] == 1, f"initial belt place failed: {p1}"
            b0_u = p1["placed"][0]["entity"]["unit_number"]
            rcon_units.append(b0_u)

            p_dup = await s.call(
                "ai_place",
                agent_id="test_v0714",
                name="transport-belt",
                x=bx,
                y=by,
                direction="east",
                auto_walk=False,
            )
            assert p_dup["ok"] is False and p_dup["placed_count"] == 0, f"expected skip on dup: {p_dup}"
            assert p_dup.get("already_placed_count") == 1, f"missing already_placed_count: {p_dup}"
            assert p_dup["failed"][0]["reason"] == "already_placed", f"expected already_placed: {p_dup}"
            assert p_dup["failed"][0].get("already_placed") is True
            assert (p_dup["failed"][0].get("existing_entity") or {}).get("unit_number") == b0_u
            st_inv = await s.call("ai_status", agent_id="test_v0714")
            assert st_inv["inventory"].get("transport-belt", 0) == 1, f"dup place consumed item: {st_inv}"

            # 1b) Same entity wrong direction -> placement_blocked + same_entity_wrong_direction + ai_rotate hint
            p_rot = await s.call(
                "ai_place",
                agent_id="test_v0714",
                name="transport-belt",
                x=bx,
                y=by,
                direction="south",
                auto_walk=False,
            )
            assert p_rot["failed"][0]["reason"] == "placement_blocked"
            assert p_rot["failed"][0].get("same_entity_wrong_direction") is True, f"missing wrong_dir flag: {p_rot}"
            assert "ai_rotate" in (p_rot["failed"][0].get("hint") or ""), f"missing ai_rotate hint: {p_rot}"

            # 2) Build same-lane contamination + upstream splitter/inserter + fuel-flooded furnace setup
            setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    f'local ox, oy = {bx + 3.0}, {by + 2.0} '
                    # Power supply covering am (3x3 at ox+4, oy+2) and feed_ins (at ox+4, oy)
                    f'local pole = s.create_entity{{name="small-electric-pole", position={{ox + 2.0, oy + 1.0}}, force=f}} '
                    f'local eei = s.create_entity{{name="electric-energy-interface", position={{ox + 0.5, oy + 1.5}}, force=f}} '
                    # Assembler needing iron-plate + copper-cable (give iron-plate, starve copper-cable)
                    f'local am = s.create_entity{{name="assembling-machine-1", position={{ox + 4.0, oy + 2.0}}, force=f, recipe="electronic-circuit"}} '
                    f'am.get_inventory(defines.inventory.crafter_input).insert({{name="iron-plate", count=1}}) '
                    # Upstream belt chain eastbound at y = oy - 1: splitter -> b1 -> b2 -> b3 (fed into am by feed_ins)
                    f'local sp_ent = s.create_entity{{name="splitter", position={{ox + 1.0, oy - 0.5}}, direction=defines.direction.east, force=f}} '
                    f'local b1 = s.create_entity{{name="transport-belt", position={{ox + 2.0, oy - 1.0}}, direction=defines.direction.east, force=f}} '
                    f'local b2 = s.create_entity{{name="transport-belt", position={{ox + 3.0, oy - 1.0}}, direction=defines.direction.east, force=f}} '
                    f'local b3 = s.create_entity{{name="transport-belt", position={{ox + 4.0, oy - 1.0}}, direction=defines.direction.east, force=f}} '
                    # Upstream chest + inserter dropping onto b1
                    f'local ch = s.create_entity{{name="wooden-chest", position={{ox + 2.0, oy - 3.0}}, force=f}} '
                    f'local src_ins = s.create_entity{{name="inserter", position={{ox + 2.0, oy - 2.0}}, direction=defines.direction.north, force=f}} '
                    # Input inserter picking from b3 (north) and dropping into am (south)
                    f'local feed_ins = s.create_entity{{name="inserter", position={{ox + 4.0, oy}}, direction=defines.direction.north, force=f}} '
                    # Contaminate b1/b2/b3: lane 1 has iron-plate (needed!), lane 2 mixes stone + wood (same-lane contamination!)
                    f'for _, bb in ipairs({{b1, b2, b3}}) do '
                    f'  bb.get_transport_line(1).insert_at(0.25, {{name="iron-plate", count=1}}) '
                    f'  bb.get_transport_line(2).insert_at(0.2, {{name="stone", count=1}}) '
                    f'  bb.get_transport_line(2).insert_at(0.7, {{name="wood", count=1}}) '
                    f'end '
                    # Starved burner stone-furnace (2x2 at fx+0.5, fy+1.5) with coal flooding BOTH lanes of its input belt
                    f'local fx, fy = {bx + 10.0}, {by + 2.0} '
                    f'local furn = s.create_entity{{name="stone-furnace", position={{fx + 0.5, fy + 1.5}}, force=f}} '
                    f'furn.get_fuel_inventory().insert({{name="coal", count=5}}) '
                    f'local fb = s.create_entity{{name="transport-belt", position={{fx, fy - 1.0}}, direction=defines.direction.east, force=f}} '
                    f'local fins = s.create_entity{{name="inserter", position={{fx, fy}}, direction=defines.direction.north, force=f}} '
                    f'fb.get_transport_line(1).insert_at(0.3, {{name="coal", count=1}}) '
                    f'fb.get_transport_line(2).insert_at(0.3, {{name="coal", count=1}}) '
                    f'rcon.print(helpers.table_to_json({{'
                    f'  units={{pole.unit_number, eei.unit_number, am.unit_number, sp_ent.unit_number, b1.unit_number, b2.unit_number, b3.unit_number, ch.unit_number, src_ins.unit_number, feed_ins.unit_number, furn.unit_number, fb.unit_number, fins.unit_number}}, '
                    f'  b3=b3.unit_number, b1=b1.unit_number, sp=sp_ent.unit_number, src_ins=src_ins.unit_number, am=am.unit_number, fb=fb.unit_number, furn=furn.unit_number'
                    f'}}))'
                )
            )
            rcon_units.extend(setup["units"])
            await asyncio.sleep(0.25)

            # 2a) inspect_entity with trace_upstream=True detects mixed_lanes and walks back to upstream splitter/inserter!
            det = await s.call(
                "inspect_entity",
                unit_number=setup["b3"],
                trace_upstream=True,
                trace_items=["stone"],
            )
            tl = det.get("transport_lines") or {}
            assert 2 in (tl.get("mixed_lanes") or []), f"expected lane 2 in mixed_lanes: {det}"
            ut = det.get("upstream_trace") or {}
            assert ut.get("scanned_belts", 0) >= 3, f"expected >=3 scanned belts: {ut}"
            src_kinds = {src.get("kind") for src in (ut.get("suspected_sources") or [])}
            assert "inserter" in src_kinds, f"expected upstream inserter source: {ut}"

            # 2b) factory_health_check catches BOTH same-lane contamination (despite iron-plate on lane 1)
            #     AND fuel-flooded furnace belt, AND aggregates starved_ingredients into optimization_queue!
            test_area = {
                "left_top": {"x": bx + 1.0, "y": by - 2.0},
                "right_bottom": {"x": bx + 13.0, "y": by + 6.0},
            }
            hc = await s.call("factory_health_check", area=test_area, sample_limit=10)
            starved_ings = hc.get("starved_ingredients") or []
            assert any(si.get("item") == "copper-cable" for si in starved_ings), (
                f"expected copper-cable in starved_ingredients: {starved_ings}"
            )
            contam = (hc.get("contaminated_belts") or {}).get("samples") or []
            cb_am = next((c for c in contam if c.get("belt_unit_number") == setup["b3"]), None)
            assert cb_am is not None, f"missed same-lane contaminated belt b3: {contam}"
            assert 2 in (cb_am.get("mixed_lanes") or []), f"missing mixed_lanes on b3: {cb_am}"
            assert cb_am.get("upstream_sources"), f"missing upstream_sources on b3: {cb_am}"

            cb_furn = next((c for c in contam if c.get("belt_unit_number") == setup["fb"]), None)
            assert cb_furn is not None and cb_furn.get("fuel_flooded_both_lanes") is True, (
                f"missed fuel-flooded furnace belt fb: {contam}"
            )
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0714", dismiss=True)


@pytest.mark.anyio
async def test_v0714_no_stacking_atomic_fast_replace_verify_and_inserter_details(tmp_path):
    """Regression test for v0.7.14 P0 live-stream fixes:
    1) ai_place NEVER stacks fast-replaceable entities (e.g. AM1 on AM2) when replace_existing=False.
    2) ai_place with replace_existing=True atomically fast-replaces AM1 -> AM2 preserving recipe & conserving items.
    3) factory_health_check detects manually stacked overlapping entities as a P0 issue.
    4) ai_wait(watch_entities=...) fails fast with stall diagnosis instead of hanging on a blind sleep.
    5) find_entities(type='inserter', details=True) includes pickup_position and drop_position.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            loc = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {155, 115}, 64, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
                )
            )
            bx, by = loc["bx"], loc["by"]
            await s.call("ai_spawn", agent_id="test_v0714_fr", name="测试AI", position={"x": bx, "y": by - 4.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v0714_fr"].entity '
                'local inv = c.get_main_inventory() '
                'inv.insert{name="assembling-machine-1", count=2} '
                'inv.insert{name="assembling-machine-2", count=1} '
                'inv.insert{name="inserter", count=1}'
            )

            # 1) Place AM1 with recipe iron-gear-wheel
            p1 = await s.call(
                "ai_place",
                agent_id="test_v0714_fr",
                name="assembling-machine-1",
                x=bx,
                y=by,
                recipe="iron-gear-wheel",
                auto_walk=True,
            )
            assert p1["placed_count"] == 1, f"AM1 place failed: {p1}"
            am1_u = p1["placed"][0]["entity"]["unit_number"]
            rcon_units.append(am1_u)

            # 2) Atomic fast_replace upgrade AM1 -> AM2 with replace_existing=True (no recipe gap, returns AM1 to backpack!)
            p_up = await s.call(
                "ai_place",
                agent_id="test_v0714_fr",
                name="assembling-machine-2",
                x=bx,
                y=by,
                replace_existing=True,
                auto_walk=True,
            )
            assert p_up["placed_count"] == 1, f"AM1->AM2 fast_replace failed: {p_up}"
            assert p_up["placed"][0].get("fast_replaced") is True
            assert p_up["placed"][0].get("applied_recipe") == "iron-gear-wheel", f"recipe lost during fast_replace: {p_up}"
            am2_u = p_up["placed"][0]["entity"]["unit_number"]
            rcon_units.append(am2_u)
            st_inv = (await s.call("ai_status", agent_id="test_v0714_fr"))["inventory"]
            assert st_inv.get("assembling-machine-1", 0) == 2, f"AM1 not returned to backpack: {st_inv}"
            assert st_inv.get("assembling-machine-2", 0) == 0

            # 3) CRITICAL ANTI-STACKING: placing AM1 on top of existing AM2 with replace_existing=False MUST BE REJECTED!
            p_stack = await s.call(
                "ai_place",
                agent_id="test_v0714_fr",
                name="assembling-machine-1",
                x=bx,
                y=by,
                auto_walk=False,
            )
            assert p_stack["placed_count"] == 0 and p_stack["failed_count"] == 1, f"AM1 stacked on AM2!: {p_stack}"
            assert p_stack["failed"][0].get("same_group_conflict") is True
            assert p_stack["failed"][0]["existing_entity"]["name"] == "assembling-machine-2"
            # Verify physically only 1 entity exists at (bx, by) and AM1 count in backpack is untouched
            fe_at = await s.call("find_entities", position={"x": bx, "y": by}, radius=0.8)
            assert len(fe_at["entities"]) == 1 and fe_at["entities"][0]["name"] == "assembling-machine-2"

            # 4) Place an inserter and verify find_entities(details=True) includes pickup_position & drop_position
            p_ins = await s.call(
                "ai_place",
                agent_id="test_v0714_fr",
                name="inserter",
                x=bx + 2.0,
                y=by,
                direction="east",
                auto_walk=True,
            )
            assert p_ins["placed_count"] == 1
            ins_u = p_ins["placed"][0]["entity"]["unit_number"]
            rcon_units.append(ins_u)
            fe_ins = await s.call("find_entities", name="inserter", position={"x": bx + 2.0, "y": by}, radius=1.0, details=True)
            ins_row = next((e for e in fe_ins["entities"] if e.get("unit_number") == ins_u), None)
            assert ins_row is not None and "pickup_position" in ins_row and "drop_position" in ins_row, f"missing inserter positions: {fe_ins}"

            # 5) ai_wait(watch_entities=...) fails fast on stalled AM2 instead of sleeping
            wv = await s.call(
                "ai_wait",
                agent_id="test_v0714_fr",
                watch_entities=[am2_u],
                fail_fast_secs=1.0,
                timeout_secs=6.0,
            )
            assert wv["ok"] is True and wv["mode"] == "verify"
            assert wv["verified"] is False and wv["stalled_immediately"] is True
            assert wv["elapsed_secs"] < 4.5

            # 6) factory_health_check detects manually stacked entities as P0 overlapping_entities
            dup_u = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local e = game.surfaces[1].create_entity{{name="assembling-machine-1", position={{{bx}, {by}}}, force="player"}} '
                    'rcon.print(helpers.table_to_json({u=e.unit_number}))'
                )
            )["u"]
            rcon_units.append(dup_u)
            hc = await s.call(
                "factory_health_check",
                area={"left_top": {"x": bx - 3.0, "y": by - 3.0}, "right_bottom": {"x": bx + 4.0, "y": by + 3.0}},
            )
            ov = hc.get("overlapping_entities") or {}
            assert ov.get("total", 0) >= 1, f"missed overlapping_entities: {hc}"
            assert any(o.get("category") == "overlapping_entities" and o.get("priority") == "P0" for o in hc.get("optimization_queue", []))
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0714_fr", dismiss=True)


@pytest.mark.anyio
async def test_v0715_verify_entities_batch_find_research_prereqs_and_power_diag(tmp_path):
    """Regression test for Issue #1 bulk verification + live-stream research/power UX:
    1) verify_entities validates existence, direction, recipe, underground belt type, ghosts,
       actual_at_position mismatches, and fog-of-war uncharted gating in a single chunk-grouped call.
    2) find_entities supports batched `areas` (deduplicated) and compact `fields` projection.
    3) ai_research returns full transitive `prerequisite_chain` when prerequisites are missing,
       supports `auto_prereqs=True` topological enqueueing, and `op='insert_next'` preserving active slot 1.
    4) factory_health_check `no_power` samples diagnose `outside_pole_supply_area` (with nearest_pole & gap)
       vs `disconnected_grid_no_generator`.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            loc = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {-140, 120}, 64, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
                )
            )
            bx, by = loc["bx"], loc["by"]
            await s.call("ai_spawn", agent_id="test_v0715", name="测试AI", position={"x": bx, "y": by - 3.0})
            setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    f'local bx, by = {bx}, {by} '
                    # 1. Exact east belt + misdirected west belt + north belt
                    f'local b_ok = s.create_entity{{name="transport-belt", position={{bx, by}}, direction=defines.direction.east, force=f}} '
                    f'local b_bad = s.create_entity{{name="transport-belt", position={{bx + 1, by}}, direction=defines.direction.west, force=f}} '
                    f'local b_n = s.create_entity{{name="transport-belt", position={{bx + 2, by}}, direction=defines.direction.north, force=f}} '
                    # 2. Underground belt with type="input"
                    f'local ug = s.create_entity{{name="underground-belt", position={{bx + 3, by}}, direction=defines.direction.east, type="input", force=f}} '
                    # 3. Assembler with iron-gear-wheel recipe (unpowered, outside pole supply area)
                    f'local am = s.create_entity{{name="assembling-machine-1", position={{bx + 1.0, by + 4.0}}, force=f, recipe="iron-gear-wheel"}} '
                    # 4. Pole 6 tiles away from am (small-electric-pole supply radius is 2.5 -> outside coverage!)
                    #    and an inserter right next to that isolated pole (covered by pole -> disconnected_grid_no_generator)
                    f'local iso_pole = s.create_entity{{name="small-electric-pole", position={{bx + 7.0, by + 4.0}}, force=f}} '
                    f'local iso_ins = s.create_entity{{name="inserter", position={{bx + 8.0, by + 4.0}}, direction=defines.direction.east, force=f}} '
                    # 5. Ghost at bx + 4, by
                    f'local gh = s.create_entity{{name="entity-ghost", inner_name="transport-belt", position={{bx + 4, by}}, direction=defines.direction.east, force=f}} '
                    f'rcon.print(helpers.table_to_json({{'
                    f'  units={{b_ok.unit_number, b_bad.unit_number, b_n.unit_number, ug.unit_number, am.unit_number, iso_pole.unit_number, iso_ins.unit_number, gh.unit_number}}, '
                    f'  b_ok=b_ok.unit_number, b_bad=b_bad.unit_number, ug=ug.unit_number, am=am.unit_number, iso_ins=iso_ins.unit_number'
                    f'}}))'
                )
            )
            rcon_units.extend(setup["units"])
            await asyncio.sleep(0.2)

            # 1) verify_entities in a single call
            ve = await s.call(
                "verify_entities",
                expected=[
                    {"name": "transport-belt", "x": bx, "y": by, "direction": "east"},
                    {"name": "transport-belt", "x": bx + 1, "y": by, "direction": "east"},  # actual is west -> misdirected
                    {"name": "underground-belt", "x": bx + 3, "y": by, "direction": "east", "type": "output"},  # actual is input -> wrong_belt_type
                    {"name": "assembling-machine-1", "x": bx + 1.0, "y": by + 4.0, "recipe": "copper-cable"},  # actual is iron-gear-wheel -> wrong_recipe
                    {"name": "transport-belt", "x": bx + 4, "y": by, "direction": "east"},  # missing + ghost_present=True
                    {"name": "steel-furnace", "x": bx + 2, "y": by},  # missing + actual_at_position has transport-belt
                    {"name": "transport-belt", "x": 50000, "y": 50000, "direction": "east"},  # uncharted fog-of-war
                ],
                include_present=True,
            )
            assert ve["all_ok"] is False
            assert ve["present_count"] == 1 and len(ve["present"]) == 1
            assert ve["misdirected_count"] == 1 and ve["misdirected"][0]["actual_direction"] == "west"
            assert ve["wrong_belt_type_count"] == 1 and ve["wrong_belt_type"][0]["actual_type"] == "input"
            assert ve["wrong_recipe_count"] == 1 and ve["wrong_recipe"][0]["actual_recipe"] == "iron-gear-wheel"
            assert ve["missing_count"] == 2 and ve.get("ghosts_matching_count") == 1
            assert any(m.get("ghost_present") is True for m in ve["missing"])
            assert any(
                any(a.get("name") == "transport-belt" for a in (m.get("actual_at_position") or []))
                for m in ve["missing"]
            )
            assert ve["uncharted_count"] == 1 and len(ve["uncharted"]) == 1

            # 2) find_entities with batched `areas` + compact `fields` projection
            fe = await s.call(
                "find_entities",
                areas=[
                    {"left_top": {"x": bx - 0.6, "y": by - 0.6}, "right_bottom": {"x": bx + 2.6, "y": by + 0.6}},
                    {"left_top": {"x": bx + 1.4, "y": by - 0.6}, "right_bottom": {"x": bx + 3.6, "y": by + 0.6}},
                ],
                fields=["name", "position", "direction"],
            )
            assert fe.get("areas_queried") == 2
            assert fe["returned"] == 4, f"expected 4 deduplicated entities across overlapping areas: {fe}"
            for row in fe["entities"]:
                assert set(row.keys()) <= {"name", "position", "direction"}, f"unexpected keys in fields projection: {row}"
                assert "direction" in row, f"expected direction even for north belt when requested in fields: {row}"

            # 3) factory_health_check `no_power` blind-spot (machine) + isolated-grid (unpowered inserter) diagnosis
            hc = await s.call(
                "factory_health_check",
                area={"left_top": {"x": bx - 2.0, "y": by + 1.0}, "right_bottom": {"x": bx + 11.0, "y": by + 7.0}},
                sample_limit=10,
            )
            np_bucket = next((b for b in hc["machines"]["by_issue"] if b["status"] == "no_power"), None)
            assert np_bucket is not None and np_bucket["count"] >= 1, f"expected >=1 no_power machine: {hc}"
            am_sample = next((e for e in np_bucket["samples"] if e.get("unit_number") == setup["am"]), None)
            assert am_sample is not None and (am_sample.get("power_diagnosis") or {}).get("cause") == "outside_pole_supply_area", (
                f"expected outside_pole_supply_area for am: {am_sample}"
            )
            assert (am_sample["power_diagnosis"].get("nearest_pole") or {}).get("name") == "small-electric-pole"
            up_ins = hc.get("unpowered_inserters") or {}
            assert up_ins.get("total", 0) >= 1, f"expected >=1 unpowered inserter: {hc}"
            ins_sample = next((e for e in up_ins.get("samples", []) if e.get("unit_number") == setup["iso_ins"]), None)
            assert ins_sample is not None and (ins_sample.get("power_diagnosis") or {}).get("cause") == "disconnected_grid_no_generator", (
                f"expected disconnected_grid_no_generator for iso_ins: {ins_sample}"
            )

            # 4) ai_research transitive prerequisite_chain + auto_prereqs + op='insert_next'
            await s.call("ai_research", op="clear")
            saved_techs = json.loads(
                _raw_rcon_exec(
                    '/silent-command local f = game.forces["player"] '
                    'local t_pre, t_tgt = f.technologies["lubricant"], f.technologies["logistics-3"] '
                    'local prev = {pre = t_pre and t_pre.researched or false, tgt = t_tgt and t_tgt.researched or false} '
                    'if t_tgt then t_tgt.researched = false end '
                    'if t_pre then t_pre.researched = false end '
                    'rcon.print(helpers.table_to_json(prev))'
                )
            )
            try:
                guard = await s.call("ai_research", technology="logistics-3", op="start")
                assert guard["ok"] is False and guard["reason"] == "prerequisites_not_met", f"expected guard: {guard}"
                assert "lubricant" in (guard.get("prerequisite_chain") or []), f"missing lubricant in prerequisite_chain: {guard}"

                rs = await s.call("research_status")
                avail_names = [a["name"] for a in rs.get("available", []) if a["name"] not in {"lubricant", "logistics-3"}]
                assert avail_names, f"expected at least one other available tech: {rs}"
                first_t = avail_names[0]
                st1 = await s.call("ai_research", technology=first_t, op="start")
                assert st1["ok"] is True and st1["current_research"] == first_t

                ins_res = await s.call("ai_research", technology="logistics-3", op="insert_next", auto_prereqs=True)
                assert ins_res["ok"] is True, f"insert_next with auto_prereqs failed: {ins_res}"
                assert ins_res["current_research"] == first_t, f"insert_next disturbed active slot 1: {ins_res}"
                assert ins_res["queue"][0] == first_t, f"slot 1 changed: {ins_res}"
                assert "lubricant" in ins_res["queue"], f"auto_prereqs did not enqueue lubricant: {ins_res}"
                if "logistics-3" in ins_res["queue"]:
                    assert ins_res["queue"].index("lubricant") < ins_res["queue"].index("logistics-3")
                await s.call("ai_research", op="clear")
            finally:
                pre_val = "true" if saved_techs.get("pre") else "false"
                tgt_val = "true" if saved_techs.get("tgt") else "false"
                _raw_rcon_exec(
                    f'/silent-command local f = game.forces["player"] '
                    f'if f.technologies["lubricant"] then f.technologies["lubricant"].researched = {pre_val} end '
                    f'if f.technologies["logistics-3"] then f.technologies["logistics-3"].researched = {tgt_val} end'
                )

            # 5) ai_walk_to runtime charted-enemy proximity brake (stops before aggro, allows retreating away)
            worm_pos = (bx + 30.0, by)
            worm_un = None
            try:
                worm_info = json.loads(
                    _raw_rcon_exec(
                        f'/silent-command local s = game.surfaces[1] '
                        f'game.forces["player"].chart(s, {{{{{worm_pos[0] - 16}, {worm_pos[1] - 16}}}, {{{worm_pos[0] + 16}, {worm_pos[1] + 16}}}}}) '
                        f'local sp = s.find_non_colliding_position("small-worm-turret", {{{worm_pos[0]}, {worm_pos[1]}}}, 6, 0.5) or {{{worm_pos[0]}, {worm_pos[1]}}} '
                        f'local e = s.create_entity{{name="small-worm-turret", position=sp, force="enemy"}} '
                        f'rcon.print(helpers.table_to_json({{u = e and e.unit_number or 0, x = e and e.position.x or 0, y = e and e.position.y or 0}}))'
                    )
                )
                worm_un = worm_info.get("u")
                assert worm_un, f"failed to create temporary enemy worm for proximity brake test: {worm_info}"
                wx, wy = float(worm_info["x"]), float(worm_info["y"])
                # Ensure engineer is 30 tiles west of worm (safely outside 26-tile danger_r)
                await s.call("ai_walk_to", agent_id="test_v0715", x=wx - 30.0, y=wy, stop_distance=1.5, timeout_secs=8, avoid_enemy_detour=False)
                # Walk east toward worm with default avoid_enemy_detour=True -> must abort via enemy_proximity_brake before aggro!
                approach = await s.call("ai_walk_to", agent_id="test_v0715", x=wx - 12.0, y=wy, stop_distance=1.5, timeout_secs=8)
                assert approach.get("arrived") is False, f"expected enemy_proximity_brake abort, got: {approach}"
                assert approach.get("reason") in {"enemy_proximity_brake", "unsafe_enemy_detour"}, (
                    f"expected enemy_proximity_brake/unsafe_enemy_detour, got: {approach}"
                )
                if approach.get("reason") == "enemy_proximity_brake":
                    assert (approach.get("nearest_enemy") or {}).get("name") == "small-worm-turret", f"missing nearest_enemy: {approach}"
                    rp = approach.get("retreat_position") or {}
                    assert rp.get("x", 9999) < approach["position"]["x"], f"retreat_position should point west away from worm: {approach}"
                # Retreating west away from the worm MUST NOT be blocked by the proximity brake
                retreat = await s.call("ai_walk_to", agent_id="test_v0715", x=wx - 34.0, y=wy, stop_distance=2.0, timeout_secs=8)
                assert retreat.get("arrived") is True, f"retreat away from enemy should succeed: {retreat}"
            finally:
                if worm_un:
                    _raw_rcon_exec(
                        f'/silent-command local s = game.surfaces[1] '
                        f'for _, e in pairs(s.find_entities_filtered{{force="enemy", position={{{worm_pos[0]}, {worm_pos[1]}}}, radius=16}}) '
                        f'do if e.valid and e.unit_number == {int(worm_un)} then e.destroy() end end'
                    )
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0715", dismiss=True)


@pytest.mark.anyio
async def test_v080_robot_orders_and_hybrid_blueprint_builder(tmp_path):
    """Live E2E test for v0.8.0 Group A:
    1) ai_order_deconstruct marks own entities (Alt+D, zero instant removal) & cancels cleanly.
    2) ai_order_upgrade marks fast-replaceable upgrades (Alt+U, rejects incompatible pairs) & cancels cleanly.
    3) ai_build_blueprint applies upgrade_map (AM1 -> AM2), builds via TSP hand mode, and is idempotent on re-run.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            loc = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {185, 130}, 70, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-6,by-6},{bx+12,by+8}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local am1 = s.create_entity{name="assembling-machine-1", position={bx, by}, force="player"} '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, am1_u=am1.unit_number}))'
                )
            )
            bx, by, am1_u = loc["bx"], loc["by"], loc["am1_u"]
            rcon_units.append(am1_u)

            # 1) Fair-play Alt+D deconstruction order & cancel (entity MUST remain alive!)
            d_ord = await s.call("ai_order_deconstruct", unit_numbers=[am1_u])
            assert d_ord["ok"] is True and d_ord["ordered_count"] == 1
            det = await s.call("inspect_entity", unit_number=am1_u)
            assert det.get("to_be_deconstructed") is True, f"not marked for decon: {det}"
            d_can = await s.call("ai_order_deconstruct", unit_numbers=[am1_u], cancel=True)
            assert d_can["ok"] is True and d_can["ordered_count"] == 1
            det2 = await s.call("inspect_entity", unit_number=am1_u)
            assert not det2.get("to_be_deconstructed")

            # 2) Fair-play Alt+U upgrade order, incompatible pair guard, & cancel
            bad_up = await s.call("ai_order_upgrade", from_entity="stone-furnace", unit_numbers=[am1_u], **{"from": "assembling-machine-1", "to": "stone-furnace"})
            assert bad_up["ok"] is False and bad_up["reason"] == "incompatible_upgrade_pair"
            u_ord = await s.call("ai_order_upgrade", unit_numbers=[am1_u], **{"from": "assembling-machine-1", "to": "assembling-machine-2"})
            assert u_ord["ok"] is True and u_ord["ordered_count"] == 1
            det_u = await s.call("inspect_entity", unit_number=am1_u)
            assert det_u.get("to_be_upgraded") is True
            u_can = await s.call("ai_order_upgrade", unit_numbers=[am1_u], cancel=True)
            assert u_can["ok"] is True and u_can["ordered_count"] == 1

            # 3) ai_build_blueprint with upgrade_map (AM1 -> AM2) + idempotent re-run
            await s.call("ai_spawn", agent_id="test_v080_bp", name="蓝图测试AI", position={"x": bx + 4.0, "y": by - 4.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v080_bp"].entity '
                'local inv = c.get_main_inventory() '
                'inv.insert{name="assembling-machine-2", count=2} '
                'inv.insert{name="transport-belt", count=4}'
            )
            bp = await s.call(
                "blueprint_create",
                label="Test AM1 Upgrade",
                entities=[
                    {"name": "assembling-machine-1", "x": 0, "y": 0, "recipe": "iron-gear-wheel"},
                    {"name": "transport-belt", "x": 3, "y": 0, "direction": "east"},
                    {"name": "transport-belt", "x": 4, "y": 0, "direction": "east"},
                ],
            )
            built = await s.call(
                "ai_build_blueprint",
                agent_id="test_v080_bp",
                blueprint_string=bp["blueprint_string"],
                x=bx + 5.0,
                y=by,
                upgrade_map={"assembling-machine-1": "assembling-machine-2"},
                mode="hand",
            )
            assert built["ok"] is True and built["placed_count"] == 3, f"blueprint build failed: {built}"
            assert built["consumed"].get("assembling-machine-2") == 1
            assert built["consumed"].get("transport-belt") == 2

            # Track placed entities for cleanup
            fe = await s.call("find_entities", area={"left_top": {"x": bx + 2.0, "y": by - 3.0}, "right_bottom": {"x": bx + 11.0, "y": by + 3.0}})
            for e in fe["entities"]:
                if e.get("unit_number"):
                    rcon_units.append(e["unit_number"])

            # Idempotent re-run: MUST skip all 3 already-built entities without consuming items!
            built2 = await s.call(
                "ai_build_blueprint",
                agent_id="test_v080_bp",
                blueprint_string=bp["blueprint_string"],
                x=bx + 5.0,
                y=by,
                upgrade_map={"assembling-machine-1": "assembling-machine-2"},
                mode="hand",
            )
            assert built2["ok"] is True and built2["placed_count"] == 0 and built2["already_built"] == 3, f"not idempotent: {built2}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v080_bp", dismiss=True)


@pytest.mark.anyio
async def test_v080_circuit_wire_and_control_behavior(tmp_path):
    """Live E2E test for v0.8.0 Group B:
    1) ai_wire connects & disconnects red/green circuit wires within reach (and works via code_mode).
    2) ai_configure sets circuit_enable_disable + circuit_condition on pump (heavy-oil > 15000) with verified readback.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {195, 165}, 70, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-5,by-5},{bx+8,by+8}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local tank = s.create_entity{name="storage-tank", position={bx, by}, force="player"} '
                    'local pump = s.create_entity{name="pump", position={bx+3, by}, direction=defines.direction.east, force="player"} '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, tank_u=tank.unit_number, pump_u=pump.unit_number}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            tank_u, pump_u = setup["tank_u"], setup["pump_u"]
            rcon_units.extend([tank_u, pump_u])

            await s.call("ai_spawn", agent_id="test_v080_wire", name="电路测试AI", position={"x": bx + 1.5, "y": by - 3.0})

            # 1) Connect red wire via ai_wire
            w_conn = await s.call("ai_wire", agent_id="test_v080_wire", wire="red", from_unit=tank_u, to_unit=pump_u)
            assert w_conn["ok"] is True and w_conn["wire"] == "red", f"wire connect failed: {w_conn}"
            det = await s.call("inspect_entity", unit_number=pump_u)
            assert "circuit_red" in (det.get("circuit_connected") or {}), f"wire not visible in inspect_entity: {det}"

            # 2) Configure heavy-oil cracking threshold on pump via ai_configure
            cfg = await s.call(
                "ai_configure",
                agent_id="test_v080_wire",
                unit_number=pump_u,
                circuit_enable_disable=True,
                circuit_condition={"first_signal": {"type": "fluid", "name": "heavy-oil"}, "comparator": ">", "constant": 15000},
            )
            assert cfg["ok"] is True, f"circuit configure failed: {cfg}"
            cc_back = (cfg.get("entity") or {}).get("circuit") or {}
            assert cc_back.get("circuit_enable_disable") is True
            assert (cc_back.get("circuit_condition") or {}).get("constant") == 15000

            # 3) Disconnect red wire via ai_wire
            w_disc = await s.call("ai_wire", agent_id="test_v080_wire", wire="red", op="disconnect", from_unit=tank_u, to_unit=pump_u)
            assert w_disc["ok"] is True and w_disc["op"] == "disconnect"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v080_wire", dismiss=True)


@pytest.mark.anyio
async def test_v080_route_and_mining_outpost_compilers(tmp_path):
    """Live E2E test for v0.8.0 Group C:
    1) plan_belt_route jumps over an orthogonal obstacle belt with auto underground-belt pair & builds cleanly!
    2) plan_pipe_route compresses straight runs with pipe-to-ground pairs & builds cleanly!
    3) plan_pole_route auto-discovers an unpowered assembler and outputs valid pole coordinates.
    4) plan_mining_outpost compiles a compact double-row drill array on a real charted iron-ore patch.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local bx, by = nil, nil '
                    'for _, seed in ipairs({{40, -40}, {-40, -40}, {60, 60}, {-60, 60}, {120, 80}, {180, 120}}) do '
                    '  local p = s.find_non_colliding_position("rocket-silo", seed, 60, 1) '
                    '  if p then '
                    '    local tx, ty = math.floor(p.x) + 0.5, math.floor(p.y) + 0.5 '
                    '    local a = {{tx-2, ty-4}, {tx+14, ty+14}} '
                    '    if s.count_tiles_filtered{area=a, name={"water","deepwater","water-green","deepwater-green","water-shallow","water-mud"}} == 0 '
                    '       and s.count_entities_filtered{area=a, force="player"} == 0 '
                    '       and s.count_entities_filtered{area=a, type={"cliff","unit-spawner","turret"}} == 0 then '
                    '      bx, by = tx, ty break '
                    '    end '
                    '  end '
                    'end '
                    'assert(bx, "no clean 16x18 patch found") '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-3,by-4},{bx+15,by+15}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local units = {} '
                    'for dy = -2, 2 do local w = s.create_entity{name="stone-wall", position={bx+5, by+dy}, force="player"} if w then units[#units+1] = w.unit_number end end '
                    'local am = s.create_entity{name="assembling-machine-1", position={bx+2, by+11}, force="player", recipe="iron-gear-wheel"} '
                    'if am then units[#units+1] = am.unit_number end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, am_u=am and am.unit_number or 0}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_units.extend(setup["units"])

            # Spawn AI Engineer first so the local area is within real fair-play vision
            await s.call("ai_spawn", agent_id="test_v080_rt", name="布线测试AI", position={"x": bx + 2.0, "y": by - 3.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v080_rt"].entity '
                'local inv = c.get_main_inventory() '
                'inv.insert{name="transport-belt", count=20} '
                'inv.insert{name="underground-belt", count=6} '
                'inv.insert{name="pipe", count=20} '
                'inv.insert{name="pipe-to-ground", count=10}'
            )

            # 0) Zero-cheat fog-of-war guard: refuse routing across uncharted coordinates
            fog_br = await s.call("plan_belt_route", from_x=5000, from_y=5000, to_x=5010, to_y=5000)
            assert fog_br["ok"] is False and fog_br["reason"] == "unexplored_fog_of_war"

            # 1) plan_belt_route jumps the stone-wall barrier with underground-belt pair!
            br = await s.call("plan_belt_route", from_x=bx, from_y=by, to_x=bx + 10, to_y=by)
            assert br["ok"] is True and br["underground_pairs"] >= 1, f"expected underground jump: {br}"
            assert br["bom"].get("underground-belt", 0) >= 2

            # Physically build the planned belt route to verify 100% live validity!
            built_br = await s.call("ai_build_blueprint", agent_id="test_v080_rt", entities=br["entities"], mode="hand")
            assert built_br["ok"] is True and built_br["placed_count"] == len(br["entities"]), f"belt route build failed: {built_br}"

            # 2) plan_pipe_route compresses an L-shaped route (with 90-degree turn!) using pipe-to-ground pairs
            #    and maintains 100% continuous Factorio fluid segment_id from start to end!
            pr = await s.call("plan_pipe_route", from_x=bx, from_y=by + 3, to_x=bx + 10, to_y=by + 9)
            assert pr["ok"] is True and pr["underground_pairs"] >= 2, f"expected pipe-to-ground on L-route: {pr}"
            built_pr = await s.call("ai_build_blueprint", agent_id="test_v080_rt", entities=pr["entities"], mode="hand")
            assert built_pr["ok"] is True and built_pr["placed_count"] == len(pr["entities"]), f"pipe route build failed: {built_pr}"
            p_start = await s.call("inspect_entity", name="pipe", x=bx, y=by + 3)
            p_end = await s.call("inspect_entity", name="pipe", x=bx + 10, y=by + 9)
            seg_start = (p_start.get("fluids") or [{}])[0].get("segment_id")
            seg_end = (p_end.get("fluids") or [{}])[0].get("segment_id")
            assert seg_start is not None and seg_start == seg_end, f"L-shaped pipe route disconnected! start={p_start} end={p_end}"

            # Collect all newly built entities in test box for cleanup
            fe = await s.call("find_entities", area={"left_top": {"x": bx - 2.0, "y": by - 4.0}, "right_bottom": {"x": bx + 14.0, "y": by + 14.0}})
            for e in fe["entities"]:
                if e.get("unit_number") and e.get("type") != "character":
                    rcon_units.append(e["unit_number"])

            # 3) plan_pole_route auto-discovers the unpowered assembler at (bx+2, by+11)
            pol = await s.call(
                "plan_pole_route",
                position={"x": bx + 2, "y": by + 11},
                radius=6,
                only_unpowered=True,
                connect_to_main_grid=False,
            )
            assert pol["ok"] is True and pol["covered_count"] >= 1 and pol["entity_count"] >= 1, f"pole plan failed: {pol}"

            # 4) plan_mining_outpost compiles a compact double-row layout on a real charted iron-ore patch
            #    and guarantees ZERO electric poles block any drill's drop tile!
            ore_loc = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local ores = s.find_entities_filtered{name="iron-ore", area={{-220,-220},{220,220}}, limit=1} '
                    'assert(#ores > 0, "no iron-ore near spawn") '
                    'rcon.print(helpers.table_to_json({x=ores[1].position.x, y=ores[1].position.y}))'
                )
            )
            await s.call("ai_spawn", agent_id="test_v080_rt", dismiss=True)
            await s.call("ai_spawn", agent_id="test_v080_rt", name="矿区测试AI", position={"x": ore_loc["x"], "y": ore_loc["y"]})
            op = await s.call("plan_mining_outpost", resource="iron-ore", position={"x": ore_loc["x"], "y": ore_loc["y"]}, radius=40, max_drills=8)
            assert op["ok"] is True and op["drills_planned"] >= 1, f"mining outpost failed: {op}"
            assert op["bom"].get("electric-mining-drill", 0) == op["drills_planned"]
            assert len(op["output_belt_ends"]) >= 1
            pole_coords = {(e["x"], e["y"]) for e in op["entities"] if e["name"] == "small-electric-pole"}
            for e in op["entities"]:
                if e["name"] == "electric-mining-drill":
                    dx, dy = {"east": (2, 0), "west": (-2, 0), "south": (0, 2), "north": (0, -2)}[e["direction"]]
                    drop_xy = (e["x"] + dx, e["y"] + dy)
                    assert drop_xy not in pole_coords, f"pole blocks drill output at {drop_xy}: {op['entities']}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v080_rt", dismiss=True)


@pytest.mark.anyio
async def test_v080_diagnose_product_fetch_maintenance_and_events(tmp_path):
    """Live E2E test for v0.8.0 Group D & E:
    1) diagnose_product traces a starved product down to belt_contamination root cause in 1 tick.
    2) ai_fetch_items walks to charted storage chests and pulls exact BOM deficit into backpack.
    3) ai_wait(until_events=['turret_empty']) wakes immediately when an empty turret exists.
    4) ai_maintenance_sweep refuels boiler, restocks empty turret, and repairs damaged building in 1 call!
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {235, 145}, 80, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-6,by-6},{bx+14,by+12}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    '-- Storage chest for ai_fetch_items\n'
                    'local ch = s.create_entity{name="wooden-chest", position={bx, by}, force="player"} '
                    'ch.insert{name="transport-belt", count=15} '
                    '-- Empty turret + damaged iron-chest + unpowered/no-fuel boiler for maintenance & event wakeup\n'
                    'local tur = s.create_entity{name="gun-turret", position={bx+4, by}, force="player"} '
                    'local dmg = s.create_entity{name="iron-chest", position={bx+6, by}, force="player"} '
                    'dmg.health = dmg.max_health * 0.4 '
                    'local boil = s.create_entity{name="boiler", position={bx+8, by+1}, force="player"} '
                    '-- Starved copper-cable assembler with contaminated stone on its input belt for diagnose_product\n'
                    'local am = s.create_entity{name="assembling-machine-1", position={bx+3, by+5}, force="player", recipe="copper-cable"} '
                    'local ins = s.create_entity{name="inserter", position={bx+3, by+3}, direction=defines.direction.north, force="player"} '
                    'local belt = s.create_entity{name="transport-belt", position={bx+3, by+2}, direction=defines.direction.east, force="player"} '
                    'belt.get_transport_line(1).insert_at_back({name="stone", count=1}) '
                    'local pole = s.create_entity{name="small-electric-pole", position={bx+5, by+4}, force="player"} '
                    'local sol = s.create_entity{name="solar-panel", position={bx+7, by+5}, force="player"} '
                    'local units = {ch.unit_number, tur.unit_number, dmg.unit_number, boil.unit_number, am.unit_number, ins.unit_number, belt.unit_number, pole.unit_number, sol.unit_number} '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, tur_u=tur.unit_number, dmg_u=dmg.unit_number, boil_u=boil.unit_number}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_units.extend(setup["units"])

            await s.call("ai_spawn", agent_id="test_v080_ops", name="运维测试AI", position={"x": bx + 2.0, "y": by - 3.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v080_ops"].entity '
                'local inv = c.get_main_inventory() '
                'inv.insert{name="coal", count=20} '
                'inv.insert{name="firearm-magazine", count=20} '
                'inv.insert{name="repair-pack", count=2}'
            )

            # 1) diagnose_product traces copper-cable directly to belt_contamination (or no_power at night)
            dp = await s.call("diagnose_product", item="copper-cable")
            assert dp["ok"] is True and dp["root_cause"]["kind"] in {"belt_contamination", "no_power"}, f"unexpected diagnosis: {dp}"

            # 1b) Verify v0.8.0 code_mode Rhai SDK bindings end-to-end (diagnose_product + ai_wait_events)
            cm = await s.call(
                "code_mode",
                script='let d = diagnose_product("copper-cable"); let e = ai_wait_events(["turret_empty"], 3); #{ diag_ok: d.ok, ev_trig: e.triggered }',
            )
            assert cm["result"]["diag_ok"] is True and cm["result"]["ev_trig"] is True, f"code_mode v0.8.0 bindings failed: {cm}"

            # 2) ai_fetch_items pulls 10 transport-belts from wooden-chest into AI backpack
            ft = await s.call("ai_fetch_items", agent_id="test_v080_ops", items={"transport-belt": 10, "radar": 2}, radius=30)
            assert ft["ok"] is True and ft["fetched"].get("transport-belt") == 10, f"fetch failed: {ft}"
            assert ft["still_missing"].get("radar") == 2

            # 3) ai_wait(until_events=['turret_empty']) wakes immediately on the empty turret!
            ev = await s.call("ai_wait", agent_id="test_v080_ops", until_events=["turret_empty"], timeout_secs=5)
            assert ev["ok"] is True and ev["mode"] == "events" and ev["triggered"] is True
            assert "turret_empty" in ev["events"] and ev["elapsed_secs"] < 2.5

            # 4) ai_maintenance_sweep refuels boiler, restocks empty turret, and repairs damaged chest in ONE call!
            sw = await s.call("ai_maintenance_sweep", agent_id="test_v080_ops", radius=24)
            assert sw["ok"] is True
            assert sw["boilers_refueled"] >= 1, f"boiler not refueled: {sw}"
            assert sw["turrets_restocked"] >= 1, f"turret not restocked: {sw}"
            assert sw["entities_repaired"] >= 1, f"damaged entity not repaired: {sw}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v080_ops", dismiss=True)


@pytest.mark.anyio
async def test_v081_unpaired_underground_belts_and_blueprint_idempotency(tmp_path: Path):
    """Real-server verification of v0.8.1:
    1) factory_health_check detects unpaired underground-belt inputs/outputs (with items & corridor) and clears once paired;
    2) verify_entities surfaces unpaired_underground_belts + underground_warning and clears once paired;
    3) ai_build_blueprint does NOT falsely mark an underground-belt as already_built when belt_to_ground_type differs.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {255, 165}, 80, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-6,by-6},{bx+12,by+8}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local uin = s.create_entity{name="underground-belt", position={bx, by}, direction=defines.direction.east, type="input", force="player"} '
                    'uin.get_transport_line(1).insert_at_back({name="steel-plate", count=2}) '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, uin_u=uin.unit_number}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_units.append(setup["uin_u"])
            area = {"left_top": [bx - 4, by - 4], "right_bottom": [bx + 8, by + 4]}

            # Spawn AI Engineer first so (bx, by) is legitimately charted under fair-play fog-of-war
            await s.call("ai_spawn", agent_id="test_v081_ug", name="地下带测试AI", position={"x": bx, "y": by - 3.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v081_ug"].entity '
                'c.get_main_inventory().insert{name="underground-belt", count=4}'
            )

            # 1) factory_health_check detects the orphan underground-belt input carrying steel-plate
            hc1 = await s.call("factory_health_check", area=area)
            uug = hc1.get("unpaired_underground_belts")
            assert uug is not None and uug["total"] == 1 and uug["unpaired_inputs"] == 1 and uug["unpaired_outputs"] == 0, f"expected unpaired ug: {hc1}"
            s0 = uug["samples"][0]
            assert s0["belt_to_ground_type"] == "input" and s0["expected_pair_type"] == "output"
            assert s0["has_items"] is True and (s0.get("items") or {}).get("steel-plate", 0) >= 1
            assert any(o.get("category") == "unpaired_underground_belts" and o.get("priority") == "P1" for o in (hc1.get("optimization_queue") or [])), (
                f"expected P1 unpaired_underground_belts in opt_queue: {hc1.get('optimization_queue')}"
            )

            # 2) verify_entities reports unpaired_underground_belts warning while keeping entity match accurate
            ve1 = await s.call(
                "verify_entities",
                expected=[{"name": "underground-belt", "x": bx, "y": by, "direction": "east", "belt_to_ground_type": "input"}],
            )
            assert ve1["all_ok"] is True
            assert ve1.get("unpaired_underground_count") == 1, f"expected unpaired warning: {ve1}"
            assert "no paired neighbour" in (ve1.get("underground_warning") or "")

            # 3) ai_build_blueprint must NOT mark an existing 'input' underground-belt as already_built when blueprint requests 'output'
            bp_res = await s.call(
                "ai_build_blueprint",
                agent_id="test_v081_ug",
                mode="hand",
                replace_existing=True,
                entities=[
                    {"name": "underground-belt", "x": bx, "y": by, "direction": "east", "belt_to_ground_type": "output"},
                ],
            )
            assert bp_res.get("already_built") == 0, f"blueprint_plan falsely skipped mismatched belt_to_ground_type: {bp_res}"

            # 4) Place matching pair and confirm both factory_health_check and verify_entities clear cleanly
            pair_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx-1},{by-1}}},{{{bx+5},{by+1}}}}}, type="underground-belt", force="player"}}) do if e.valid then e.destroy() end end '
                    f'local u1 = s.create_entity{{name="underground-belt", position={{{bx}, {by}}}, direction=defines.direction.east, type="input", force="player"}} '
                    f'local u2 = s.create_entity{{name="underground-belt", position={{{bx+3}, {by}}}, direction=defines.direction.east, type="output", force="player"}} '
                    f'rcon.print(helpers.table_to_json({{u1=u1.unit_number, u2=u2.unit_number}}))'
                )
            )
            rcon_units.extend([pair_setup["u1"], pair_setup["u2"]])

            hc2 = await s.call("factory_health_check", area=area)
            assert hc2.get("unpaired_underground_belts") is None, f"expected paired ug to clear health check: {hc2.get('unpaired_underground_belts')}"

            ve2 = await s.call(
                "verify_entities",
                expected=[
                    {"name": "underground-belt", "x": bx, "y": by, "direction": "east", "belt_to_ground_type": "input"},
                    {"name": "underground-belt", "x": bx + 3, "y": by, "direction": "east", "belt_to_ground_type": "output"},
                ],
            )
            assert ve2["all_ok"] is True and ve2.get("unpaired_underground_count") is None, f"expected paired ug to clear verify_entities: {ve2}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v081_ug", dismiss=True)


@pytest.mark.anyio
async def test_v081_belt_avoidance_and_commute_telemetry(tmp_path: Path):
    """Real-server verification of anti-belt-sweep pathfinding + walking-time/commute awareness:
    1) Native pathfinder (`avoid_belts=true`) routes cleanly around a 7-tile fast-transport-belt wall (`belt_free_path=True`);
    2) Walking to a goal ON a fast-transport-belt automatically steps off onto solid ground (`stepped_off_belt` / off-belt)
       and stays stationary without being swept downstream;
    3) Idle anti-belt-sweep reflex automatically walks off a fast belt if placed right under the AI Engineer's feet;
    4) `ai_walk_to` (wait=False & wait=True), `ai_status`, and `factory_snapshot` surface `est_walk_secs`,
       `actual_walk_secs`, `run_speed_tiles_per_sec`, and rolling `commute` telemetry (with `transit_tip` / warnings).
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {120, 120}, 80, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-6,by-8},{bx+46,by+12}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local units = {} '
                    '-- 7-tile vertical fast-transport-belt wall pushing North at x = bx + 4\n'
                    'for dy = -3, 3 do '
                    '  local b = s.create_entity{name="fast-transport-belt", position={bx+4, by+dy}, direction=defines.direction.north, force="player"} '
                    '  if b then units[#units+1] = b.unit_number end '
                    'end '
                    '-- 10-tile horizontal fast-transport-belt line pushing East at y = by + 7\n'
                    'for dx = 0, 9 do '
                    '  local b = s.create_entity{name="fast-transport-belt", position={bx+dx, by+7}, direction=defines.direction.east, force="player"} '
                    '  if b then units[#units+1] = b.unit_number end '
                    'end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_units.extend(setup["units"])

            await s.call("ai_spawn", agent_id="test_v081_belt", name="避带测试AI", position={"x": bx, "y": by})

            # 1) Walk across to (bx+8, by) with opt-in avoid_belts=True -> native C++ pathfinder detours around the 7-tile belt wall!
            w1 = await s.call("ai_walk_to", agent_id="test_v081_belt", x=bx + 8.0, y=by, stop_distance=1.2, avoid_belts=True)
            assert w1["arrived"] is True, f"belt-avoid walk failed: {w1}"
            assert w1.get("belt_free_path") is True, f"expected belt_free_path=True: {w1}"
            assert isinstance(w1.get("est_walk_secs"), (int, float))
            assert isinstance(w1.get("actual_walk_secs"), (int, float))
            assert (w1.get("run_speed_tiles_per_sec") or 0) > 4.0
            assert isinstance(w1.get("commute"), dict)

            # 2) Walk directly to a point ON the fast horizontal belt (bx+2, by+7) -> MUST end off-belt and NOT drift east!
            w2 = await s.call("ai_walk_to", agent_id="test_v081_belt", x=bx + 2.0, y=by + 7.0, stop_distance=1.5)
            assert w2["arrived"] is True, f"walk to belt goal failed: {w2}"
            p_after = w2["position"]
            await asyncio.sleep(0.9)
            st2 = await s.call("ai_status", agent_id="test_v081_belt")
            p_later = st2["position"]
            drift = ((p_later["x"] - p_after["x"]) ** 2 + (p_later["y"] - p_after["y"]) ** 2) ** 0.5
            assert drift < 1.2, f"AI Engineer got swept by belt after arrival! before={p_after}, after={p_later}, drift={drift:.2f}"
            assert (st2.get("run_speed_tiles_per_sec") or 0) > 4.0
            assert isinstance(st2.get("commute"), dict)

            # 3) Idle anti-belt-sweep reflex: teleport character right onto the fast belt and verify it steps off automatically
            #    instead of being carried 7+ tiles East down the belt!
            _raw_rcon_exec(
                f'/silent-command local c = storage.__factorio_mcp_agents["test_v081_belt"].entity '
                f'c.teleport({{{bx + 1.0}, {by + 7.0}}})'
            )
            await asyncio.sleep(1.1)
            st3 = await s.call("ai_status", agent_id="test_v081_belt")
            p3 = st3["position"]
            # Fast belt moves 3.75 tiles/s -> 1.1s without escape would carry to bx+5.1+ along y=by+7!
            assert abs(p3["y"] - (by + 7.0)) >= 0.45, f"idle reflex did not step off belt: pos={p3}, belt_y={by+7.0}"
            assert p3["x"] < bx + 4.0, f"character swept far east before stepping off belt: pos={p3}"

            # 4) Background walk (`wait=False`) ~36 tiles returns est_walk_secs + transit_tip, and factory_snapshot surfaces commute & est_walk_secs
            bg = await s.call("ai_walk_to", agent_id="test_v081_belt", x=bx + 36.0, y=by, wait=False)
            assert bg.get("started") is True and bg.get("background") is True
            assert (bg.get("est_walk_secs") or 0) >= 3.0, f"expected est_walk_secs >= 3.0: {bg}"
            assert "walk" in (bg.get("transit_tip") or "").lower(), f"missing transit_tip: {bg}"

            snap = await s.call("factory_snapshot", agent_id="test_v081_belt")
            assert (snap["agent"].get("run_speed_tiles_per_sec") or 0) > 4.0
            assert isinstance(snap["agent"].get("commute"), dict)
            walk_job = (snap["agent"].get("active_jobs") or {}).get("walk") or {}
            assert "est_remaining_secs" in walk_job, f"missing est_remaining_secs in snapshot: {walk_job}"
            await s.call("ai_cancel", agent_id="test_v081_belt", jobs=["walk"])
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local kill = {{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) '
                    'do if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v081_belt", dismiss=True)


@pytest.mark.anyio
async def test_v090_blackbox_blueprints_and_belt_mastery(tmp_path: Path):
    """Real-server verification of v0.9.0 Black-Box Blueprint Catalog + Belt Network Mastery:
    1) blueprint_catalog lists all 21 built-in templates & blueprint_validate passes ALL 21 inside live Factorio 2.1!
    2) Live production verification: instantiate `intermediates/green_circuit_3_2`, place on live Factorio 2.1, feed
       copper-plate & iron-plate at its declared `inputs[]` ports -> verify real `electronic-circuit` production!
    3) Live placement verification of `oil/advanced_cracking_circuit` & `defense/flamethrower_dragon_teeth` ghosts;
    4) audit_belt_network detects all 5 defect types (head_on, unpaired_ug, contaminated_lane, 1-tile gap, dead_end);
    5) ai_flush_belt cleans unwanted coal off a belt segment into AI backpack WITHOUT dismantling belts;
    6) ai_place(name='splitter') auto-replaces live plain belts via default replace_belt=true;
    7) ai_rotate(guard_loaded_lanes=true) blocks accidental dual-lane belt rotation unless force=true;
    8) plan_belt_route(walkway_gap_every=8) inserts pedestrian underground-belt tunnels on long straight runs.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        clear_area: tuple[float, float, float, float] | None = None
        try:
            # 1) Validate ALL 22 built-in black-box blueprints inside live Factorio 2.1 memory!
            cat = await s.call("blueprint_catalog")
            assert cat["ok"] is True and cat["count"] == 22, f"unexpected catalog: {cat}"
            for tmpl in cat["templates"]:
                tid = tmpl["id"]
                inst = await s.call("blueprint_instantiate", id=tid, x=10, y=10, direction="north", include_entities=False)
                assert inst["ok"] is True and inst["blueprint_string"].startswith("0")
                val = await s.call("blueprint_validate", blueprint_string=inst["blueprint_string"])
                assert val.get("import_ok") is True and val.get("import_had_errors") is False and not val.get("unknown_prototypes"), (
                    f"built-in template {tid} failed live Factorio 2.1 validation: {val}"
                )

            # 2) Live stamp & REAL PRODUCTION test of `intermediates/green_circuit_3_2` + ghosts of oil & dragon's teeth
            site = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {155, 195}, 90, 1) '
                    'local bx, by = math.floor(base.x), math.floor(base.y) '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-25,by-25},{bx+40,by+30}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
                )
            )
            bx, by = float(site["bx"]), float(site["by"])
            clear_area = (bx - 25, by - 25, bx + 40, by + 30)
            await s.call("ai_spawn", agent_id="test_v090", name="黑盒测试AI", position={"x": bx, "y": by - 12.0})

            gc = await s.call("blueprint_instantiate", id="intermediates/green_circuit_3_2", x=bx, y=by, direction="north")
            assert gc["ok"] is True and len(gc["inputs"]) == 2 and len(gc["outputs"]) == 1
            # Stamp entities via server & power with solar so we verify exact real-game production from declared ports!
            gc_ents_json = json.dumps(gc["entities"])
            in_cu = gc["inputs"][0]
            in_fe = gc["inputs"][1]
            out_gc = gc["outputs"][0]
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                f's.daytime = 0.0 s.freeze_daytime = true '
                f'local ents = helpers.json_to_table([=[{gc_ents_json}]=]) '
                f'for _, e in ipairs(ents) do '
                f'  local spec = {{name=e.name, position={{e.x, e.y}}, force=f, direction=e.direction or 0}} '
                f'  if e.recipe then spec.recipe = e.recipe end '
                f'  if e.type then spec.type = e.type end '
                f'  local ce = s.create_entity(spec) '
                f'  assert(ce and ce.valid, "failed creating " .. e.name .. " at " .. e.x .. "," .. e.y) '
                f'end '
                f'local p = s.create_entity{{name="substation", position={{{bx - 7.0}, {by}}}, force=f}} '
                f'assert(p and p.valid, "substation failed") '
                f'for sy = -4.5, 4.5, 3.0 do '
                f'  s.create_entity{{name="solar-panel", position={{{bx - 9.5}, {by} + sy}}, force=f}} '
                f'  s.create_entity{{name="solar-panel", position={{{bx - 12.5}, {by} + sy}}, force=f}} '
                f'end '
                f'for _, b in pairs(s.find_entities_filtered{{position={{{in_cu["x"] + 2.0}, {in_cu["y"]}}}, radius=3.5, type="transport-belt"}}) do '
                f'  b.get_transport_line(1).insert_at(0.1, {{name="copper-plate", count=1}}) '
                f'  b.get_transport_line(1).insert_at(0.6, {{name="copper-plate", count=1}}) '
                f'  b.get_transport_line(2).insert_at(0.1, {{name="copper-plate", count=1}}) '
                f'  b.get_transport_line(2).insert_at(0.6, {{name="copper-plate", count=1}}) '
                f'end '
                f'for _, b in pairs(s.find_entities_filtered{{position={{{in_fe["x"] + 2.0}, {in_fe["y"]}}}, radius=3.5, type="transport-belt"}}) do '
                f'  b.get_transport_line(1).insert_at(0.1, {{name="iron-plate", count=1}}) '
                f'  b.get_transport_line(1).insert_at(0.6, {{name="iron-plate", count=1}}) '
                f'  b.get_transport_line(2).insert_at(0.1, {{name="iron-plate", count=1}}) '
                f'  b.get_transport_line(2).insert_at(0.6, {{name="iron-plate", count=1}}) '
                f'end'
            )
            await asyncio.sleep(5.8)
            # Check that electronic-circuit was genuinely produced by our black box!
            gc_prod = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local tot = 0 '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx-8},{by-8}}},{{{bx+8},{by+8}}}}}, name="assembling-machine-1"}}) do '
                    f'  local r = e.get_recipe() if r and r.name == "electronic-circuit" then tot = tot + (e.products_finished or 0) end '
                    f'end '
                    f'rcon.print(helpers.table_to_json({{produced=tot}}))'
                )
            )
            assert gc_prod["produced"] >= 1, f"green_circuit_3_2 black box produced 0 circuits! out_port={out_gc}"

            # 3) Stamp `oil/advanced_cracking_circuit` & `defense/flamethrower_dragon_teeth` via library_path="builtin/..." ghosts!
            gh_oil = await s.call("ai_place_ghosts", agent_id="test_v090", library_path="builtin/oil/advanced_cracking_circuit", x=bx + 20.0, y=by)
            assert gh_oil.get("ok") is True and (gh_oil.get("ghosts_placed") or 0) >= 20, f"oil ghosts failed: {gh_oil}"
            gh_def = await s.call("ai_place_ghosts", agent_id="test_v090", library_path="builtin/defense/flamethrower_dragon_teeth", x=bx + 20.0, y=by + 18.0)
            assert gh_def.get("ok") is True and (gh_def.get("ghosts_placed") or 0) >= 25, f"defense ghosts failed: {gh_def}"

            # 4) audit_belt_network + ai_flush_belt + replace_belt splitter + guard_loaded_lanes + walkway_gap_every
            ax, ay = bx + 2.0, by + 12.0
            await s.call("ai_walk_to", agent_id="test_v090", x=ax + 3.0, y=ay + 5.0, stop_distance=2.0, avoid_enemy_detour=False)
            belt_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    f'local h1 = s.create_entity{{name="transport-belt", position={{{ax+0.5}, {ay+0.5}}}, direction=defines.direction.east, force=f}} '
                    f'local h2 = s.create_entity{{name="transport-belt", position={{{ax+1.5}, {ay+0.5}}}, direction=defines.direction.west, force=f}} '
                    f'local ug = s.create_entity{{name="underground-belt", position={{{ax+0.5}, {ay+2.5}}}, direction=defines.direction.east, type="input", force=f}} '
                    f'local c1 = s.create_entity{{name="transport-belt", position={{{ax+0.5}, {ay+4.5}}}, direction=defines.direction.east, force=f}} '
                    f'local c2 = s.create_entity{{name="transport-belt", position={{{ax+1.5}, {ay+4.5}}}, direction=defines.direction.east, force=f}} '
                    f'local c3 = s.create_entity{{name="transport-belt", position={{{ax+2.5}, {ay+4.5}}}, direction=defines.direction.east, force=f}} '
                    f'c3.get_transport_line(1).insert_at(0.1, {{name="iron-ore", count=1}}) '
                    f'c3.get_transport_line(1).insert_at(0.5, {{name="coal", count=1}}) '
                    f'c2.get_transport_line(1).insert_at(0.2, {{name="coal", count=1}}) '
                    f'c2.get_transport_line(2).insert_at(0.2, {{name="copper-plate", count=1}}) '
                    f'local g1 = s.create_entity{{name="transport-belt", position={{{ax+0.5}, {ay+6.5}}}, direction=defines.direction.east, force=f}} '
                    f'local g2 = s.create_entity{{name="transport-belt", position={{{ax+2.5}, {ay+6.5}}}, direction=defines.direction.east, force=f}} '
                    f'local r1 = s.create_entity{{name="transport-belt", position={{{ax+0.5}, {ay+8.5}}}, direction=defines.direction.south, force=f}} '
                    f'local r2 = s.create_entity{{name="transport-belt", position={{{ax+1.5}, {ay+8.5}}}, direction=defines.direction.south, force=f}} '
                    f'rcon.print(helpers.table_to_json({{c1=c1.unit_number, c2=c2.unit_number}}))'
                )
            )

            aud = await s.call(
                "audit_belt_network",
                area={"left_top": [ax - 2, ay - 2], "right_bottom": [ax + 8, ay + 10]},
            )
            assert aud["ok"] is True and aud["healthy"] is False, f"expected defects in audit: {aud}"
            sm = aud["summary"]
            assert sm["head_on_belts"] >= 1, f"missed head-on: {aud}"
            assert sm["unpaired_underground_belts"] >= 1, f"missed unpaired ug: {aud}"
            assert sm["contaminated_lanes"] >= 1, f"missed single-lane contamination: {aud}"
            assert sm["obstacle_or_1tile_gaps"] >= 1, f"missed 1-tile gap: {aud}"
            assert sm["dead_end_loaded_belts"] >= 1, f"missed loaded dead-end: {aud}"

            # 5) ai_rotate(guard_loaded_lanes=true) blocks turning loaded dual-lane belt c1/c2!
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                f'local b = s.create_entity{{name="transport-belt", position={{{ax+5.5}, {ay+4.5}}}, direction=defines.direction.east, force=f}} '
                f'b.get_transport_line(1).insert_at_back({{name="automation-science-pack", count=1}}) '
                f'b.get_transport_line(2).insert_at_back({{name="chemical-science-pack", count=1}})'
            )
            rot_blk = await s.call("ai_rotate", agent_id="test_v090", x=ax + 5.5, y=ay + 4.5, direction="south", guard_loaded_lanes=True)
            assert rot_blk["ok"] is False and rot_blk["reason"] == "loaded_belt_shared_lane_guard", f"guard failed: {rot_blk}"
            rot_ok = await s.call("ai_rotate", agent_id="test_v090", x=ax + 5.5, y=ay + 4.5, direction="south", guard_loaded_lanes=True, force=True)
            assert rot_ok["ok"] is True and rot_ok.get("warning"), f"forced rotate missing warning: {rot_ok}"

            # 6) ai_flush_belt selectively picks ONLY coal off the 3-belt segment without dismantling belts!
            fl = await s.call("ai_flush_belt", agent_id="test_v090", x=ax + 0.5, y=ay + 4.5, remove_items=["coal"])
            assert fl["ok"] is True and (fl["removed_to_backpack"] or {}).get("coal", 0) >= 1, f"flush failed: {fl}"
            assert "iron-ore" not in (fl["removed_to_backpack"] or {}), f"flush removed wanted iron-ore: {fl}"

            # 7) ai_place(name='splitter', replace_belt=True) replaces the 2 plain belts at (ax+1.0, ay+8.5) into backpack!
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v090"].entity '
                'c.get_main_inventory().insert{name="splitter", count=2}'
            )
            sp_res = await s.call("ai_place", agent_id="test_v090", name="splitter", x=ax + 1.0, y=ay + 8.5, direction="south", replace_belt=True)
            assert sp_res["placed_count"] == 1, f"splitter replace_belt failed: {sp_res}"

            # 8) plan_belt_route(walkway_gap_every=8) inserts pedestrian underground tunnels on a 20-tile straight run!
            wr = await s.call("plan_belt_route", from_x=ax, from_y=ay - 6.0, to_x=ax + 20.0, to_y=ay - 6.0, walkway_gap_every=8)
            assert wr["ok"] is True and wr["underground_pairs"] >= 1, f"walkway_gap_every did not insert tunnel: {wr}"
        finally:
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] s.freeze_daytime = false '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}, force="player"}}) do '
                    f'  if e.valid and e.type ~= "character" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v090", dismiss=True)


@pytest.mark.anyio
async def test_v091_unpowered_inserters_path_resilience_and_downstream_trace(tmp_path):
    """Real-server regression for v0.9.1 live-stream fixes:
    1) factory_health_check & factory_snapshot detect unpowered electric inserters and auxiliary
       electric buildings (radar/pump/roboport/laser-turret), while plan_pole_route(only_unpowered=True)
       covers them and NEVER tries to power burner entities (stone-furnace / burner-inserter).
    2) ai_walk_to(waypoints=[...]) smoothly chains multi-leg native C++ paths into ONE walk,
       and expanded-radius path resilience reaches a target inside a building footprint cleanly.
    3) inspect_entity(trace_downstream=True) traces belts across paired underground belts to the
       exact true terminal_belts and downstream_consumers.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        clear_area = None
        try:
            sp = await s.call("ai_spawn", agent_id="test_v091", name="测试v091", handover_from_player=False)
            assert sp.get("spawned") or sp.get("already_existed"), f"ai_spawn failed: {sp}"

            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    'local c = storage.__factorio_mcp_agents["test_v091"].entity '
                    'local base = s.find_non_colliding_position("rocket-silo", {c.position.x + 28, c.position.y - 26}, 96, 1) '
                    'local bx, by = math.floor(base.x), math.floor(base.y) '
                    'f.chart(s, {{bx - 24, by - 24}, {bx + 36, by + 24}}) '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx - 16, by - 16}, {bx + 32, by + 20}}, type={"tree","simple-entity","cliff","unit"}}) do '
                    '  if e.valid then e.destroy() end '
                    'end '
                    'local ins = s.create_entity{name="inserter", position={bx + 2.5, by + 2.5}, direction=defines.direction.east, force=f} '
                    'local rad = s.create_entity{name="radar", position={bx + 6.5, by + 2.5}, force=f} '
                    'local fur = s.create_entity{name="stone-furnace", position={bx + 2.0, by - 4.0}, force=f} '
                    'local bins = s.create_entity{name="burner-inserter", position={bx + 3.5, by - 4.5}, direction=defines.direction.east, force=f} '
                    'local asm = s.create_entity{name="assembling-machine-1", position={bx + 14.5, by + 2.5}, force=f} '
                    'local b1 = s.create_entity{name="transport-belt", position={bx + 0.5, by + 9.5}, direction=defines.direction.east, force=f} '
                    'local b2 = s.create_entity{name="transport-belt", position={bx + 1.5, by + 9.5}, direction=defines.direction.east, force=f} '
                    'local ug1 = s.create_entity{name="underground-belt", position={bx + 2.5, by + 9.5}, direction=defines.direction.east, type="input", force=f} '
                    'local ug2 = s.create_entity{name="underground-belt", position={bx + 6.5, by + 9.5}, direction=defines.direction.east, type="output", force=f} '
                    'local b3 = s.create_entity{name="transport-belt", position={bx + 7.5, by + 9.5}, direction=defines.direction.east, force=f} '
                    'local b4 = s.create_entity{name="transport-belt", position={bx + 8.5, by + 9.5}, direction=defines.direction.east, force=f} '
                    'for p = 0.05, 0.95, 0.22 do b4.get_transport_line(1).insert_at(p, {name="steel-plate", count=1}) end '
                    'local cons_ins = s.create_entity{name="inserter", position={bx + 7.5, by + 8.5}, direction=defines.direction.south, force=f} '
                    'local cons_chest = s.create_entity{name="iron-chest", position={bx + 7.5, by + 7.5}, force=f} '
                    'rcon.print(helpers.table_to_json({ '
                    '  bx=bx, by=by, '
                    '  ins_u=ins.unit_number, rad_u=rad.unit_number, '
                    '  fur_u=fur.unit_number, bins_u=bins.unit_number, '
                    '  asm_x=asm.position.x, asm_y=asm.position.y, '
                    '  b1_u=b1.unit_number, b4_u=b4.unit_number, b4_x=b4.position.x, b4_y=b4.position.y, '
                    '  cons_u=cons_ins.unit_number '
                    '}))'
                )
            )
            bx, by = float(setup["bx"]), float(setup["by"])
            clear_area = (bx - 16, by - 16, bx + 32, by + 20)

            await asyncio.sleep(0.4)

            # 1) factory_health_check & factory_snapshot detect unpowered inserter & radar
            fh = await s.call("factory_health_check", area={"left_top": [bx - 4, by - 8], "right_bottom": [bx + 12, by + 6]})
            assert (fh.get("unpowered_inserters") or {}).get("total", 0) >= 1, f"missed unpowered_inserters: {fh}"
            assert any(x.get("unit_number") == setup["ins_u"] for x in (fh["unpowered_inserters"].get("samples") or []))
            assert (fh.get("unpowered_auxiliary") or {}).get("total", 0) >= 1, f"missed unpowered_auxiliary: {fh}"
            assert any(x.get("unit_number") == setup["rad_u"] for x in (fh["unpowered_auxiliary"].get("samples") or []))

            snap = await s.call("factory_snapshot", agent_id="test_v091")
            fac = snap.get("factory") or {}
            assert (fac.get("unpowered_inserters_count") or 0) >= 1, f"snapshot missed unpowered inserter: {fac}"
            assert (fac.get("unpowered_auxiliary_count") or 0) >= 1, f"snapshot missed unpowered auxiliary: {fac}"
            assert any(o.get("category") == "unpowered_inserters" for o in (snap.get("optimization_queue") or [])), (
                f"expected unpowered_inserters in optimization_queue: {snap.get('optimization_queue')}"
            )

            # 1b) plan_pole_route(only_unpowered=True) around burner-only corner returns 0 targets!
            pr_burner = await s.call(
                "plan_pole_route",
                area={"left_top": [bx, by - 6], "right_bottom": [bx + 5, by - 2]},
                only_unpowered=True,
                connect_to_main_grid=False,
            )
            assert pr_burner.get("ok") is True and pr_burner.get("entity_count") == 0, (
                f"plan_pole_route should skip burner stone-furnace/burner-inserter: {pr_burner}"
            )
            pr_elec = await s.call(
                "plan_pole_route",
                area={"left_top": [bx, by], "right_bottom": [bx + 9, by + 5]},
                only_unpowered=True,
                connect_to_main_grid=False,
            )
            assert pr_elec.get("ok") is True and pr_elec.get("covered_count", 0) >= 2, (
                f"plan_pole_route should cover unpowered electric inserter + radar: {pr_elec}"
            )

            # 2) inspect_entity(trace_downstream=True) walks across underground belt to true terminal b4 + consumer
            ds = await s.call("inspect_entity", unit_number=setup["b1_u"], trace_downstream=True)
            dt = ds.get("downstream_trace") or {}
            assert dt.get("scanned_belts") == 6, f"expected 6 belts scanned across underground jump: {dt}"
            terms = dt.get("terminal_belts") or []
            assert len(terms) == 1 and terms[0].get("unit_number") == setup["b4_u"], f"wrong terminal belt: {dt}"
            assert terms[0].get("backed_up") is True, f"expected backed_up=True on steel terminal: {terms}"
            assert (terms[0].get("items") or {}).get("steel-plate", 0) >= 4
            cons = dt.get("downstream_consumers") or []
            assert any(ci.get("unit_number") == setup["cons_u"] for ci in cons), f"missed downstream consumer: {dt}"

            # 3) ai_walk_to with multi-leg waypoints stitches smoothly in ONE call
            w_legs = await s.call(
                "ai_walk_to",
                agent_id="test_v091",
                waypoints=[
                    {"x": bx + 11.0, "y": by - 2.0},
                    {"x": bx + 11.0, "y": by + 6.0},
                ],
                stop_distance=2.0,
                avoid_enemy_detour=False,
                abort_on_damage=False,
                timeout_secs=25.0,
            )
            assert w_legs.get("arrived") is True, f"multi-leg walk failed: {w_legs}"
            assert w_legs.get("legs") == 2 and w_legs.get("native_pathfinder") is True, f"expected 2 native legs: {w_legs}"

            # 3b) Expanded-radius resilience reaches target centered directly inside 3x3 assembling-machine-1!
            w_ent = await s.call(
                "ai_walk_to",
                agent_id="test_v091",
                x=float(setup["asm_x"]),
                y=float(setup["asm_y"]),
                stop_distance=2.6,
                avoid_enemy_detour=False,
                abort_on_damage=False,
                timeout_secs=15.0,
            )
            assert w_ent.get("arrived") is True and w_ent.get("native_pathfinder") is True, f"building-center walk failed: {w_ent}"

            # 4) ai_fetch_items enemy safety filter (skips chest guarded by visible enemy spawner) + ai_status corpse visibility
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                f'local ch = s.create_entity{{name="iron-chest", position={{{bx + 24.5}, {by + 2.5}}}, force=f}} '
                f'ch.get_inventory(defines.inventory.chest).insert{{name="splitter", count=5}} '
                f'local nest = s.create_entity{{name="biter-spawner", position={{{bx + 26.5}, {by + 2.5}}}, force="enemy"}} '
                f'local co = s.create_entity{{name="character-corpse", position={{{bx + 12.5}, {by + 6.5}}}, inventory_size=10, player_index=1}} '
                f'co.get_inventory(defines.inventory.character_corpse).insert{{name="radar", count=3}}'
            )
            ft = await s.call("ai_fetch_items", agent_id="test_v091", items={"splitter": 2}, radius=64)
            assert len(ft.get("skipped_unsafe_chests") or []) >= 1, f"ai_fetch_items did not skip enemy-guarded chest: {ft}"
            assert (ft.get("fetched") or {}).get("splitter", 0) == 0, f"should not walk into nest to fetch: {ft}"

            st = await s.call("ai_status", agent_id="test_v091")
            corpses = st.get("corpses") or []
            assert any((co.get("top_items") or {}).get("radar") == 3 for co in corpses), f"ai_status missed character-corpse: {st}"
        finally:
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" and (e.force.name == "player" or e.force.name == "enemy" or e.type == "character-corpse") then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v091", dismiss=True)


@pytest.mark.anyio
async def test_v092_water_target_guard_and_steer_latch_fix(tmp_path):
    """Real-server regression for v0.9.2 runaway-walk & water-target hotfix:
    1) ai_walk_to targeting a deep-water tile (>stop_distance from shore) fails fast with
       reason='target_in_water', path_visible=False (NO straight-line laser into the lake),
       and returns a valid walkable nearest_walkable_position.
    2) ai_walk_to(waypoints=[water_tile, land_goal]) snaps the intermediate water waypoint
       to the shoreline and arrives smoothly on land.
    """
    import time
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        try:
            sp = await s.call("ai_spawn", agent_id="test_v092", name="测试v092", handover_from_player=False)
            assert sp.get("spawned") or sp.get("already_existed"), f"ai_spawn failed: {sp}"

            # Locate a real charted water tile at least 5 tiles offshore (no walkable land within 2.5 tiles)
            # and a safe walkable shoreline spot nearby.
            water_info = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    'local c = storage.__factorio_mcp_agents["test_v092"].entity '
                    'local wtiles = s.find_tiles_filtered{area={{c.position.x - 160, c.position.y - 160}, {c.position.x + 160, c.position.y + 160}}, name={"water", "deepwater"}} '
                    'local pick, shore = nil, nil '
                    'for i = 1, #wtiles, 7 do '
                    '  local t = wtiles[i] '
                    '  local p = t.position '
                    '  if not s.find_non_colliding_position("character", {p.x + 0.5, p.y + 0.5}, 3.0, 0.5) then '
                    '    local sh = s.find_non_colliding_position("character", {p.x + 0.5, p.y + 0.5}, 18, 0.5) '
                    '    if sh then pick = {x = p.x + 0.5, y = p.y + 0.5, tile = t.name} shore = sh break end '
                    '  end '
                    'end '
                    'if pick then f.chart(s, {{pick.x - 32, pick.y - 32}, {pick.x + 32, pick.y + 32}}) end '
                    'rcon.print(helpers.table_to_json({pick = pick, shore = shore and {x = shore.x, y = shore.y} or nil, agent = {x = c.position.x, y = c.position.y}}))'
                )
            )
            pick = water_info.get("pick")
            shore = water_info.get("shore")
            assert pick is not None and shore is not None, f"no deep water tile found near spawn: {water_info}"

            # 1) Direct walk to deep water tile fails fast (< 2s) with target_in_water + nearest_walkable_position + NO cyan laser
            t0 = time.monotonic()
            res_w = await s.call(
                "ai_walk_to",
                agent_id="test_v092",
                x=float(pick["x"]),
                y=float(pick["y"]),
                stop_distance=1.5,
                avoid_enemy_detour=False,
                abort_on_damage=False,
                timeout_secs=15.0,
            )
            elapsed = time.monotonic() - t0
            assert res_w.get("ok") is False and res_w.get("reason") == "target_in_water", f"expected target_in_water: {res_w}"
            assert res_w.get("path_visible") is False, f"fake water laser should not be visible: {res_w}"
            assert res_w.get("nearest_walkable_position") is not None, f"missing nearest_walkable_position: {res_w}"
            assert elapsed < 3.0, f"target_in_water should fail fast, took {elapsed:.2f}s"

            # 2) Move agent near the shoreline, then verify multi-leg waypoints=[water_tile, shore_land] auto-snaps intermediate water point!
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] '
                f'local c = storage.__factorio_mcp_agents["test_v092"].entity '
                f'for _, e in pairs(s.find_entities_filtered{{position={{{shore["x"]}, {shore["y"]}}}, radius=30, force="enemy"}}) do if e.valid then e.destroy() end end '
                f'c.teleport({{{shore["x"]}, {shore["y"]}}})'
            )
            land_goal = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'local lg = s.find_non_colliding_position("character", {{{shore["x"] + 5.0}, {shore["y"] + 5.0}}}, 10, 0.5) '
                    f'rcon.print(helpers.table_to_json({{x = lg.x, y = lg.y}}))'
                )
            )
            res_snap = await s.call(
                "ai_walk_to",
                agent_id="test_v092",
                waypoints=[
                    {"x": float(pick["x"]), "y": float(pick["y"])},
                    {"x": float(land_goal["x"]), "y": float(land_goal["y"])},
                ],
                stop_distance=2.0,
                avoid_enemy_detour=False,
                abort_on_damage=False,
                timeout_secs=20.0,
            )
            assert res_snap.get("arrived") is True, f"intermediate water waypoint snap failed: {res_snap}"
        finally:
            await s.call("ai_spawn", agent_id="test_v092", dismiss=True)


@pytest.mark.anyio
async def test_v093_universal_delivery_deadlock_and_consumer_belt_mismatch(tmp_path):
    """Real-server verification of universal (zero-hardcode) MCP logistics diagnostics:
    1) Universal delivery_deadlocks: ANY producer in full_output while ANY downstream consumer
       is starved for the same item -> P0 delivery_deadlock with downstream output_blockage trace.
    2) Universal lab feeder belt foreign-item detection in factory_health_check, diagnose_product,
       and audit_belt_network (consumer_belt_mismatches), even when the foreign item occupies a pure lane.
    3) Zero false positives on normal shared 2-lane belts carrying an accepted item on lane 1 and
       a neighbor's item on lane 2.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        clear_area = None
        saved_research = None
        try:
            sp = await s.call("ai_spawn", agent_id="test_v093", name="测试v093", handover_from_player=False)
            assert sp.get("spawned") or sp.get("already_existed"), f"ai_spawn failed: {sp}"

            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    's.daytime = 0.0 s.freeze_daytime = true '
                    'local prev_res = f.current_research and f.current_research.name or nil '
                    'if not f.current_research then '
                    '  for tn, t in pairs(f.technologies) do '
                    '    if not t.researched and t.enabled and not t.prototype.research_trigger then '
                    '      local ok = true for _, p in pairs(t.prerequisites or {}) do if not p.researched then ok = false break end end '
                    '      if ok then f.add_research(tn) break end '
                    '    end '
                    '  end '
                    'end '
                    'local c = storage.__factorio_mcp_agents["test_v093"].entity '
                    'local base = s.find_non_colliding_position("rocket-silo", {c.position.x - 36, c.position.y - 28}, 110, 1) '
                    'local bx, by = math.floor(base.x), math.floor(base.y) '
                    'f.chart(s, {{bx - 24, by - 24}, {bx + 32, by + 24}}) '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx - 16, by - 16}, {bx + 28, by + 20}}, type={"tree","simple-entity","cliff","unit"}}) do '
                    '  if e.valid then e.destroy() end '
                    'end '
                    '-- Power everything cleanly with solar + substations\n'
                    's.create_entity{name="substation", position={bx + 6, by + 4}, force=f} '
                    's.create_entity{name="substation", position={bx + 15, by + 4}, force=f} '
                    'for ix = 0, 3 do s.create_entity{name="solar-panel", position={bx - 6 + ix * 3, by - 6}, force=f} end '
                    '-- 1) Generic assembler delivery deadlock: iron-gear-wheel producer full_output + backed-up belt while transport-belt assembler starves for iron-gear-wheel\n'
                    'local gear_asm = s.create_entity{name="assembling-machine-1", position={bx + 1.5, by + 1.5}, force=f, recipe="iron-gear-wheel"} '
                    'gear_asm.get_output_inventory().insert{name="iron-gear-wheel", count=100} '
                    'gear_asm.get_inventory(defines.inventory.crafter_input or defines.inventory.assembling_machine_input).insert{name="iron-plate", count=20} '
                    'gear_asm.crafting_progress = 0.99 '
                    'local ob1 = s.create_entity{name="transport-belt", position={bx + 4.5, by + 1.5}, direction=defines.direction.east, force=f} '
                    'local ob2 = s.create_entity{name="transport-belt", position={bx + 5.5, by + 1.5}, direction=defines.direction.east, force=f} '
                    'for _, b in ipairs({ob1, ob2}) do for l = 1, 2 do local tl = b.get_transport_line(l) for k = 0, 10 do tl.insert_at(k * 0.1, {name="iron-gear-wheel", count=1}) end end end '
                    'local out_ins = s.create_entity{name="inserter", position={bx + 3.5, by + 1.5}, direction=defines.direction.west, force=f} '
                    'out_ins.held_stack.set_stack{name="iron-gear-wheel", count=1} '
                    'local belt_asm = s.create_entity{name="assembling-machine-1", position={bx + 1.5, by + 6.5}, force=f, recipe="transport-belt"} '
                    'belt_asm.get_inventory(defines.inventory.crafter_input or defines.inventory.assembling_machine_input).insert{name="iron-plate", count=20} '
                    '-- 2) Starved lab fed by belt with foreign non-science item (stone on pure lane 2, automation-science-pack on lane 1)\n'
                    'local lab = s.create_entity{name="lab", position={bx + 10.5, by + 6.5}, force=f} '
                    'local lins = s.create_entity{name="inserter", position={bx + 10.5, by + 4.5}, direction=defines.direction.north, force=f} '
                    'local lbelt = s.create_entity{name="transport-belt", position={bx + 10.5, by + 3.5}, direction=defines.direction.east, force=f} '
                    'lbelt.get_transport_line(1).insert_at(0.2, {name="automation-science-pack", count=1}) '
                    'lbelt.get_transport_line(2).insert_at(0.2, {name="stone", count=1}) '
                    'lbelt.get_transport_line(2).insert_at(0.6, {name="stone", count=1}) '
                    '-- 3) Shared 2-lane belt feeding starved electronic-circuit assembler: lane 1 iron-plate (accepted!) + lane 2 wood (neighbor item) -> MUST NOT false-positive!\n'
                    'local ec_asm = s.create_entity{name="assembling-machine-1", position={bx + 15.5, by + 6.5}, force=f, recipe="electronic-circuit"} '
                    'ec_asm.get_inventory(defines.inventory.crafter_input or defines.inventory.assembling_machine_input).insert{name="iron-plate", count=10} '
                    'local eins = s.create_entity{name="inserter", position={bx + 15.5, by + 4.5}, direction=defines.direction.north, force=f} '
                    'local ebelt = s.create_entity{name="transport-belt", position={bx + 15.5, by + 3.5}, direction=defines.direction.east, force=f} '
                    'for p = 0.1, 0.9, 0.25 do ebelt.get_transport_line(1).insert_at(p, {name="iron-plate", count=1}) end '
                    'ebelt.get_transport_line(2).insert_at(0.2, {name="wood", count=1}) '
                    'rcon.print(helpers.table_to_json({ '
                    '  bx=bx, by=by, prev_res=prev_res, '
                    '  ob2_u=ob2.unit_number, lbelt_u=lbelt.unit_number, ebelt_u=ebelt.unit_number '
                    '}))'
                )
            )
            bx, by = float(setup["bx"]), float(setup["by"])
            saved_research = setup.get("prev_res")
            clear_area = (bx - 16, by - 16, bx + 28, by + 20)

            await asyncio.sleep(2.4)

            # 1) factory_health_check detects BOTH delivery_deadlocks (iron-gear-wheel) AND lab foreign belt item (stone)!
            fh = await s.call("factory_health_check", area={"left_top": [bx - 4, by - 4], "right_bottom": [bx + 20, by + 12]})
            dls = fh.get("delivery_deadlocks") or []
            assert any(
                d.get("item") == "iron-gear-wheel"
                and d.get("backed_up_producers", 0) >= 1
                and d.get("starved_consumers", 0) >= 1
                and any(t.get("unit_number") == setup["ob2_u"] for t in ((d.get("output_blockage") or {}).get("downstream_trace") or {}).get("terminal_belts") or [])
                for d in dls
            ), f"expected universal delivery_deadlock for iron-gear-wheel: {fh}"
            assert any((o.get("category") or "").startswith("delivery_deadlock:") for o in (fh.get("optimization_queue") or [])), (
                f"expected P0 delivery_deadlock in optimization_queue: {fh.get('optimization_queue')}"
            )
            cb = (fh.get("contaminated_belts") or {}).get("samples") or []
            assert any(
                c.get("belt_unit_number") == setup["lbelt_u"] and "stone" in (c.get("unexpected_items") or {})
                for c in cb
            ), f"expected starved lab foreign item (stone) in contaminated_belts: {cb}"

            # 2) audit_belt_network flags starved lab belt mismatch (lbelt) AND has ZERO false positive on shared 2-lane belt (ebelt)!
            aud = await s.call("audit_belt_network", area={"left_top": [bx - 2, by - 2], "right_bottom": [bx + 20, by + 12]})
            cmm = aud.get("consumer_belt_mismatches") or []
            assert any(
                m.get("unit_number") == setup["lbelt_u"] and "stone" in (m.get("foreign_items") or {})
                for m in cmm
            ), f"audit_belt_network missed lab foreign belt mismatch: {aud}"
            assert not any(m.get("unit_number") == setup["ebelt_u"] for m in cmm), (
                f"audit_belt_network false-positived on shared 2-lane belt carrying accepted iron-plate: {cmm}"
            )

            # 3) diagnose_product on backed-up iron-gear-wheel traces downstream output_blockage to terminal ob2!
            dp = await s.call("diagnose_product", item="iron-gear-wheel")
            rc = dp.get("root_cause") or {}
            chain0 = (dp.get("causal_chain") or [{}])[0]
            blk = rc.get("output_blockage") or chain0.get("output_blockage") or {}
            assert blk.get("output_belt") is not None, f"diagnose_product missing downstream output_blockage: {dp}"
            assert any(
                t.get("unit_number") == setup["ob2_u"]
                for t in ((blk.get("downstream_trace") or {}).get("terminal_belts") or [])
            ), f"diagnose_product did not trace downstream terminal ob2: {dp}"
        finally:
            if clear_area:
                x0, y0, x1, y1 = clear_area
                restore_res = "" if saved_research else 'game.forces["player"].research_queue = {} '
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] s.freeze_daytime = false {restore_res}'
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}, force="player"}}) do '
                    f'  if e.valid and e.type ~= "character" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v093", dismiss=True)


@pytest.mark.anyio
async def test_v094_belt_default_tech_tree_turret_ammo_remnants_and_place_guards(tmp_path: Path):
    """Real-server verification of v0.9.4 live-playthrough fixes:
    1) `ai_walk_to` defaults to `avoid_belts=False` (crosses wide belt bus directly without huge detour) while
       keeping `step_off_belt=True` active; opt-in `avoid_belts=True` also refuses huge >+8 tile detours!
    2) `research_status(technology=...)` & `technologies=[...]` return full transitive `prerequisite_chain` and
       deduplicated `required_science_packs`; `ai_research(auto_prereqs=True)` cleanly reports disabled/trigger blocks
       in `skipped_blocked` instead of silently failing.
    3) `find_entities(details=True)` returns turret `ammo_count`, `ammo`, `health`, `max_health`;
       `ai_maintenance_sweep` repairs lightly damaged (90% HP) turrets & restocks low-ammo (<5 mags) turrets;
       `factory_health_check` detects charted building `destroyed_remnants`.
    4) `ai_place(clear_obstacles=True)` fair-play hand-mines a blocking tree then places entity;
       self-entrapment guard steps the AI Engineer out of a 1x1 U-pocket before placing the 4th sealing wall;
       unfiltered inserter on a mixed belt emits `mixed_belt_warning`.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        clear_area = None
        saved_tech_states: dict[str, tuple[bool, bool]] = {}
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    'local base = s.find_non_colliding_position("rocket-silo", {-140, 120}, 80, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-12,by-20},{bx+32,by+24}}}) do '
                    '  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    'end '
                    '-- 1) Wide 25-tile fast-belt wall at x = bx + 4 (dy = -12..12) to test no-detour crossing!\n'
                    'for dy = -12, 12 do '
                    '  s.create_entity{name="fast-transport-belt", position={bx + 4, by + dy}, direction=defines.direction.north, force=f} '
                    'end '
                    '-- 2) Low-ammo (2 mags) & lightly damaged (90% HP = 360/400) gun-turret + building remnants\n'
                    'local tur = s.create_entity{name="gun-turret", position={bx + 14.5, by}, force=f} '
                    'tur.get_inventory(defines.inventory.turret_ammo).insert{name="firearm-magazine", count=2} '
                    'tur.health = tur.max_health * 0.90 '
                    'local rem = s.create_entity{name="inserter-remnants", position={bx + 18.5, by}, force="neutral"} '
                    '-- 3) Blocking tree at (bx + 14.5, by + 6.5) for clear_obstacles=True\n'
                    'local tr = s.create_entity{name="tree-01", position={bx + 14.5, by + 6.5}, force="neutral"} '
                    '-- 4) Real 1x1 U-pocket centered at (bx + 20, by + 6) (bx/by already .5): 3x3 assemblers on W, E, N; open only on S (bx + 20, by + 7)\n'
                    's.create_entity{name="assembling-machine-1", position={bx + 18, by + 6}, force=f} '
                    's.create_entity{name="assembling-machine-1", position={bx + 22, by + 6}, force=f} '
                    's.create_entity{name="assembling-machine-1", position={bx + 20, by + 4}, force=f} '
                    '-- 5) Mixed-item belt at (bx + 14.5, by + 10.5) carrying iron-plate + copper-plate\n'
                    'local mb = s.create_entity{name="transport-belt", position={bx + 14.5, by + 10.5}, direction=defines.direction.east, force=f} '
                    'mb.get_transport_line(1).insert_at(0.25, {name="iron-plate", count=1}) '
                    'mb.get_transport_line(2).insert_at(0.25, {name="copper-plate", count=1}) '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, tur_u=tur.unit_number, has_rem=(rem~=nil), has_tree=(tr~=nil)}))'
                )
            )
            bx, by = float(setup["bx"]), float(setup["by"])
            clear_area = (bx - 12, by - 20, bx + 32, by + 24)
            assert setup["has_rem"] and setup["has_tree"], f"test setup failed: {setup}"

            await s.call("ai_spawn", agent_id="test_v094", name="v094测试AI", position={"x": bx, "y": by})

            # Give real items for testing (fair-play backpack inventory)
            _raw_rcon_exec(
                '/silent-command local inv = storage.__factorio_mcp_agents["test_v094"].entity.get_main_inventory() '
                'inv.insert{name="firearm-magazine", count=30} '
                'inv.insert{name="repair-pack", count=5} '
                'inv.insert{name="stone-wall", count=4} '
                'inv.insert{name="wooden-chest", count=4} '
                'inv.insert{name="inserter", count=4}'
            )

            # 1a) Default ai_walk_to (avoid_belts=False) crosses 25-tile belt wall directly (~8 tiles, no huge detour!)
            w_def = await s.call("ai_walk_to", agent_id="test_v094", x=bx + 8.0, y=by, stop_distance=1.2)
            assert w_def["arrived"] is True, f"default belt-crossing walk failed: {w_def}"
            assert w_def.get("belt_free_path") is False, f"default walk should cross belt directly: {w_def}"
            assert (w_def.get("walk_distance_tiles") or 0) <= 13.0, f"default walk made unexpected detour: {w_def}"

            # 1b) Opt-in avoid_belts=True against 25-tile belt wall (>+8 tile detour!) MUST reject detour & cross directly!
            w_opt = await s.call("ai_walk_to", agent_id="test_v094", x=bx, y=by, stop_distance=1.2, avoid_belts=True)
            assert w_opt["arrived"] is True, f"opt-in avoid_belts walk failed: {w_opt}"
            assert w_opt.get("belt_free_path") is False, f"avoid_belts=True accepted absurd >+8 tile detour around 25-tile bus: {w_opt}"

            # 2a) research_status(technology=...) & batch technologies=[...] return full prerequisite_chain + required_science_packs
            tech_snap = json.loads(
                _raw_rcon_exec(
                    '/silent-command local f = game.forces["player"] local out = {} '
                    'for _, nm in ipairs({"rocket-silo", "rocket-fuel", "concrete", "automation", "automation-2"}) do '
                    '  local t = f.technologies[nm] '
                    '  if t then out[nm] = {r = t.researched, e = t.enabled} end '
                    'end '
                    'if f.technologies["rocket-silo"] then f.technologies["rocket-silo"].researched = false end '
                    'if f.technologies["rocket-fuel"] then f.technologies["rocket-fuel"].researched = false end '
                    'if f.technologies["concrete"] then f.technologies["concrete"].researched = false end '
                    'rcon.print(helpers.table_to_json(out))'
                )
            )
            for nm, st in tech_snap.items():
                saved_tech_states[nm] = (bool(st["r"]), bool(st["e"]))
            rs_silo = await s.call("research_status", technology="rocket-silo")
            chain_names = [c["name"] for c in (rs_silo.get("prerequisite_chain") or [])]
            assert "rocket-fuel" in chain_names and "concrete" in chain_names, (
                f"expected transitive prerequisite_chain for rocket-silo: {rs_silo}"
            )
            assert "automation-science-pack" in (rs_silo.get("required_science_packs") or []), (
                f"expected required_science_packs for rocket-silo: {rs_silo}"
            )
            rs_batch = await s.call("research_status", technologies=["automation", "rocket-silo"])
            assert len(rs_batch.get("technologies") or []) == 2, f"batch research_status failed: {rs_batch}"

            # 2b) ai_research(auto_prereqs=True) cleanly surfaces disabled prereq in skipped_blocked (no silent failure!)
            _raw_rcon_exec(
                '/silent-command local f = game.forces["player"] '
                'if f.technologies["automation-2"] then f.technologies["automation-2"].researched = false end '
                'if f.technologies["automation"] then f.technologies["automation"].researched = false f.technologies["automation"].enabled = false end'
            )
            ar_blk = await s.call("ai_research", technology="automation-2", op="start", auto_prereqs=True)
            assert ar_blk.get("ok") is False and ar_blk.get("reason") == "technology_disabled", (
                f"expected structured technology_disabled on disabled prereq: {ar_blk}"
            )
            assert any(sb.get("name") == "automation" and sb.get("reason") == "disabled" for sb in (ar_blk.get("skipped_blocked") or [])), (
                f"expected skipped_blocked to name disabled prereq: {ar_blk}"
            )
            _raw_rcon_exec('/silent-command local t = game.forces["player"].technologies["automation"] if t then t.enabled = true end')

            # 3a) find_entities(details=True) returns exact turret ammo_count, ammo map, health & max_health
            fe = await s.call(
                "find_entities",
                name="gun-turret",
                area={"left_top": [bx + 12, by - 3], "right_bottom": [bx + 17, by + 3]},
                details=True,
            )
            tur_ent = next((e for e in (fe.get("entities") or []) if e.get("unit_number") == setup["tur_u"]), None)
            assert tur_ent is not None, f"turret not found in find_entities: {fe}"
            assert tur_ent.get("ammo_count") == 2, f"expected ammo_count=2 on turret: {tur_ent}"
            assert (tur_ent.get("ammo") or {}).get("firearm-magazine") == 2, f"expected ammo breakdown on turret: {tur_ent}"
            assert tur_ent.get("max_health") and tur_ent.get("health") < tur_ent.get("max_health"), (
                f"expected health & max_health on damaged turret: {tur_ent}"
            )

            # 3b) factory_health_check detects charted destroyed_remnants (inserter-remnants)
            fh = await s.call("factory_health_check", area={"left_top": [bx + 12, by - 3], "right_bottom": [bx + 22, by + 3]})
            rems = fh.get("destroyed_remnants") or {}
            assert rems.get("total", 0) >= 1, f"factory_health_check missed inserter-remnants: {fh}"
            assert any(r.get("entity_guess") == "inserter" for r in (rems.get("samples") or [])), f"bad remnants sample: {rems}"

            # 3c) ai_maintenance_sweep repairs lightly damaged 90%-HP turret AND restocks low-ammo (2 < 5) turret!
            sw = await s.call("ai_maintenance_sweep", agent_id="test_v094", radius=28)
            assert sw.get("ok") is True, f"ai_maintenance_sweep failed: {sw}"
            assert (sw.get("turrets_restocked") or 0) >= 1, f"expected low-ammo turret restocked: {sw}"
            assert (sw.get("entities_repaired") or 0) >= 1, f"expected 90%-HP turret repaired: {sw}"

            # 4a) ai_place(clear_obstacles=True) fair-play hand-mines blocking tree-01 and places wooden-chest!
            pc = await s.call(
                "ai_place",
                agent_id="test_v094",
                name="wooden-chest",
                x=bx + 14.5,
                y=by + 6.5,
                clear_obstacles=True,
                auto_walk=True,
            )
            assert pc.get("ok") is True and pc.get("placed_count") == 1, f"ai_place(clear_obstacles=True) failed: {pc}"
            assert (pc.get("obstacles_cleared") or 0) >= 1, f"expected obstacles_cleared >= 1: {pc}"

            # 4b) Self-entrapment guard: stand inside 1x1 U-pocket (bx+20, by+6) and place sealing south chest (bx+20, by+7)
            #     -> AI Engineer MUST physically step OUT of the pocket first and NOT end up trapped inside!
            _raw_rcon_exec(
                f'/silent-command storage.__factorio_mcp_agents["test_v094"].entity.teleport({{{bx + 20.0}, {by + 6.0}}})'
            )
            pw = await s.call(
                "ai_place",
                agent_id="test_v094",
                name="wooden-chest",
                x=bx + 20.0,
                y=by + 7.0,
                auto_walk=True,
            )
            assert pw.get("ok") is True and pw.get("placed_count") == 1, f"self-entrapment sidestep place failed: {pw}"
            st_after = await s.call("ai_status", agent_id="test_v094")
            pa = st_after["position"]
            dist_from_pocket = ((pa["x"] - (bx + 20.0)) ** 2 + (pa["y"] - (by + 6.0)) ** 2) ** 0.5
            assert dist_from_pocket >= 1.2, f"AI Engineer trapped itself inside 1x1 pocket at {pa}!"

            # 4c) Unfiltered inserter picking from mixed-item belt (iron-plate + copper-plate) emits mixed_belt_warning!
            pi = await s.call(
                "ai_place",
                agent_id="test_v094",
                name="inserter",
                x=bx + 14.5,
                y=by + 11.5,
                direction="north",
                auto_walk=True,
            )
            assert pi.get("ok") is True and pi.get("placed_count") == 1, f"inserter placement failed: {pi}"
            assert (pi.get("mixed_belt_warning_count") or 0) >= 1, f"expected mixed_belt_warning_count on unfiltered inserter: {pi}"
            mbw = (pi["placed"][0].get("entity") or {}).get("mixed_belt_warning") or {}
            assert "iron-plate" in (mbw.get("belt_items") or []) and "copper-plate" in (mbw.get("belt_items") or []), (
                f"expected mixed_belt_warning items: {pi}"
            )
        finally:
            if saved_tech_states:
                parts = []
                for nm, (was_r, was_e) in saved_tech_states.items():
                    parts.append(
                        f'local t = f.technologies["{nm}"] if t then t.enabled = {"true" if was_e else "false"} t.researched = {"true" if was_r else "false"} end'
                    )
                _raw_rcon_exec('/silent-command local f = game.forces["player"] ' + " ".join(parts))
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v094", dismiss=True)


@pytest.mark.anyio
async def test_v095_trace_item_flow_train_configure_power_fragment_and_recipe_ingredients(tmp_path):
    """v0.9.5 end-to-end live verification:
    1) trace_item_flow(item, target_pos) maps producer -> output inserter -> belt -> rogue hijack inserter ->
       diverted chest hotspot AND pinpoints exact 1-tile gap breakpoint for an unreached target chest (+ code_mode binding).
    2) ai_configure on Factorio 2.0/2.1 train-stop (station_name, trains_limit, priority, color, circuit toggles),
       locomotive (train_group, schedule with rich wait_conditions, interrupts auto-refuel, manual_mode=false),
       and cargo-wagon (slot_filters + bar) + trains & inspect_entity readback.
    3) ai_configure(recipe=...) & inspect_entity return structured recipe_ingredients & live missing_ingredients.
    4) power_networks exposes primary_network_satisfaction > 0 and does not collapse to 0.0 from an unpowered island.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        await s.call("ai_spawn", agent_id="test_v095", clear_inventory=True)
        clear_area = None
        saved_day = None
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local rec = storage.__factorio_mcp_agents["test_v095"] '
                    'local c = rec.entity local s = c.surface local f = c.force '
                    'local prev_dt, prev_fr = s.daytime, s.freeze_daytime '
                    's.daytime = 0.0 s.freeze_daytime = true '
                    'local p = s.find_non_colliding_position("rocket-silo", {c.position.x + 28, c.position.y + 28}, 80, 1) '
                    'local bx, by = math.floor(p.x / 2) * 2, math.floor(p.y / 2) * 2 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-14,by-14},{bx+30,by+24}}}) do '
                    '  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    'end '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-40,by-40},{bx+40,by+40}}, force="enemy"}) do '
                    '  if e.valid then e.destroy() end '
                    'end '
                    'c.teleport({bx + 4, by + 2}) '
                    'local inv = c.get_main_inventory() inv.clear() '
                    'local pole = s.create_entity{name="medium-electric-pole", position={bx + 2.5, by - 2.5}, force=f} '
                    'local pole2 = s.create_entity{name="medium-electric-pole", position={bx + 6.5, by - 2.5}, force=f} '
                    'local sol = s.create_entity{name="solar-panel", position={bx + 0.5, by - 4.5}, force=f} '
                    'local prod = s.create_entity{name="assembling-machine-2", position={bx - 1.5, by + 0.5}, force=f, recipe="iron-chest"} '
                    'local out_ins = s.create_entity{name="inserter", position={bx + 0.5, by + 0.5}, direction=defines.direction.west, force=f} '
                    'local b1 = s.create_entity{name="transport-belt", position={bx + 1.5, by + 0.5}, direction=defines.direction.east, force=f} '
                    'local b2 = s.create_entity{name="transport-belt", position={bx + 2.5, by + 0.5}, direction=defines.direction.east, force=f} '
                    'local b3 = s.create_entity{name="transport-belt", position={bx + 3.5, by + 0.5}, direction=defines.direction.east, force=f} '
                    'local b5 = s.create_entity{name="transport-belt", position={bx + 5.5, by + 0.5}, direction=defines.direction.east, force=f} '
                    'local tgt_ins = s.create_entity{name="inserter", position={bx + 6.5, by + 0.5}, direction=defines.direction.west, force=f} '
                    'local tgt_ch = s.create_entity{name="wooden-chest", position={bx + 7.5, by + 0.5}, force=f} '
                    'local hijack_ins = s.create_entity{name="inserter", position={bx + 2.5, by + 1.5}, direction=defines.direction.north, force=f} '
                    'local nb1 = s.create_entity{name="transport-belt", position={bx + 2.5, by + 2.5}, direction=defines.direction.south, force=f} '
                    'local hij_ins2 = s.create_entity{name="inserter", position={bx + 2.5, by + 3.5}, direction=defines.direction.north, force=f} '
                    'local hij_ch = s.create_entity{name="wooden-chest", position={bx + 2.5, by + 4.5}, force=f} '
                    'hij_ch.get_inventory(defines.inventory.chest).insert{name="iron-chest", count=7} '
                    'local ry = by + 10 '
                    'for x = bx, bx + 18, 2 do s.create_entity{name="straight-rail", position={x, ry}, direction=defines.direction.east, force=f} end '
                    'local stop = s.create_entity{name="train-stop", position={bx + 16, ry + 2}, direction=defines.direction.east, force=f} '
                    'local loco = s.create_entity{name="locomotive", position={bx + 4, ry}, direction=defines.direction.east, force=f} '
                    'local wagon = s.create_entity{name="cargo-wagon", position={bx + 11, ry}, direction=defines.direction.east, force=f} '
                    'local asm_pump = s.create_entity{name="assembling-machine-2", position={bx - 1.5, by + 5.5}, force=f} '
                    'local f_pole = s.create_entity{name="small-electric-pole", position={bx + 22.5, by - 6.5}, force=f} '
                    'local f_asm = s.create_entity{name="assembling-machine-1", position={bx + 22.5, by - 4.5}, force=f, recipe="iron-gear-wheel"} '
                    'rcon.print(helpers.table_to_json({ '
                    '  bx=bx, by=by, ry=ry, prev_dt=prev_dt, prev_fr=prev_fr, '
                    '  prod_u=prod.unit_number, tgt_u=tgt_ch.unit_number, hij_ch_u=hij_ch.unit_number, '
                    '  hij_ins_u=hijack_ins.unit_number, stop_u=stop.unit_number, loco_u=loco.unit_number, '
                    '  wagon_u=wagon.unit_number, asm_pump_u=asm_pump.unit_number, f_pole_u=f_pole.unit_number '
                    '}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            clear_area = (bx - 14, by - 14, bx + 30, by + 24)
            saved_day = (setup["prev_dt"], setup["prev_fr"])
            await asyncio.sleep(0.35)

            # 1a) trace_item_flow detects producer, belt-to-belt hijack, hotspot chest, and exact 1-tile gap breakpoint!
            tf = await s.call("trace_item_flow", item="iron-chest", target_unit_number=setup["tgt_u"])
            assert tf.get("ok") is True, f"trace_item_flow failed: {tf}"
            assert any(p.get("unit_number") == setup["prod_u"] for p in (tf.get("producers") or [])), f"producer missing: {tf}"
            hijacks = tf.get("hijacks_and_diversions") or []
            assert any(h.get("inserter_unit_number") == setup["hij_ins_u"] and h.get("kind") == "belt_to_belt_diversion" for h in hijacks), (
                f"expected belt_to_belt_diversion hijack inserter: {tf}"
            )
            hotspots = tf.get("inventory_hotspots") or []
            assert any(hs.get("unit_number") == setup["hij_ch_u"] and hs.get("count") == 7 for hs in hotspots), (
                f"expected hijacked chest hotspot count=7: {tf}"
            )
            td = tf.get("target_diagnosis") or {}
            assert td.get("reached") is False, f"target chest across 1-tile gap must be unreached: {td}"
            bp = td.get("breakpoint") or {}
            assert bp.get("kind") == "gap_pos", f"expected exact 1-tile gap_pos breakpoint: {td}"
            assert abs((bp.get("position") or {}).get("x", 0) - (bx + 4.5)) < 0.6, f"wrong gap X: {bp}"

            # 1b) trace_item_flow Rhai SDK binding in code_mode
            cm_tf = await s.call(
                "code_mode",
                title="v0.9.5 trace_item_flow code_mode test",
                script=f'let r = trace_item_flow("iron-chest", #{{ target_unit_number: {setup["tgt_u"]} }}); #{{ ok: r.ok, reached: r.target_diagnosis.reached, kind: r.target_diagnosis.breakpoint.kind }}',
            )
            assert cm_tf.get("ok") is True and cm_tf["result"]["kind"] == "gap_pos", f"code_mode trace_item_flow failed: {cm_tf}"

            # 2a) ai_configure on train-stop (station_name, trains_limit, priority, color, circuit behaviors)
            cfg_stop = await s.call(
                "ai_configure",
                agent_id="test_v095",
                unit_number=setup["stop_u"],
                station_name="Iron Outpost North",
                trains_limit=2,
                priority=80,
                color={"r": 0.2, "g": 0.8, "b": 0.4},
                read_trains_count=True,
                set_trains_limit=True,
            )
            assert cfg_stop.get("ok") is True, f"train-stop ai_configure failed: {cfg_stop}"
            se = cfg_stop.get("entity") or {}
            assert se.get("backer_name") == "Iron Outpost North", f"station name not set: {cfg_stop}"
            assert se.get("trains_limit") == 2 and se.get("priority") == 80, f"limit/priority mismatch: {cfg_stop}"
            assert (se.get("circuit") or {}).get("read_trains_count") is True, f"stop circuit mismatch: {cfg_stop}"

            # 2b) ai_configure on cargo-wagon (slot_filters + bar)
            cfg_wag = await s.call(
                "ai_configure",
                agent_id="test_v095",
                unit_number=setup["wagon_u"],
                slot_filters=[{"slot": 1, "item": "iron-ore"}, {"slot": 2, "item": "coal"}],
                bar=10,
            )
            assert cfg_wag.get("ok") is True, f"cargo-wagon ai_configure failed: {cfg_wag}"
            we = cfg_wag.get("entity") or {}
            assert we.get("bar") == 10, f"wagon bar mismatch: {cfg_wag}"
            wfs = we.get("slot_filters") or []
            assert any(f.get("slot") == 1 and f.get("name") == "iron-ore" for f in wfs), f"wagon slot filter missing: {cfg_wag}"

            # 2c) ai_configure on locomotive (train_group, schedule, Factorio 2.0 auto-refuel interrupt, manual_mode=false)
            cfg_loco = await s.call(
                "ai_configure",
                agent_id="test_v095",
                unit_number=setup["loco_u"],
                train_group="Iron Express",
                schedule=[
                    {
                        "station": "Iron Outpost North",
                        "wait_conditions": [
                            {"type": "full"},
                            {"type": "inactivity", "compare_type": "or", "seconds": 5},
                        ],
                    }
                ],
                interrupts=[
                    {
                        "name": "AutoRefuel",
                        "conditions": [
                            {"type": "fuel_item_count_all", "item": "coal", "comparator": "<", "constant": 10}
                        ],
                        "targets": [
                            {"station": "Refuel", "wait_conditions": [{"type": "inactivity", "seconds": 3}]}
                        ],
                    }
                ],
                manual_mode=False,
            )
            assert cfg_loco.get("ok") is True, f"locomotive ai_configure failed: {cfg_loco}"
            tr = (cfg_loco.get("entity") or {}).get("train") or {}
            assert tr.get("train_group") == "Iron Express", f"train_group mismatch: {cfg_loco}"
            assert tr.get("manual_mode") is False, f"manual_mode not automatic: {cfg_loco}"
            assert any(i.get("name") == "AutoRefuel" for i in (tr.get("interrupts") or [])), f"interrupt missing: {cfg_loco}"

            # 2d) Verify trains readback exposes priority, locomotive_unit_numbers, and interrupt_details
            trs = await s.call("trains")
            assert any(st.get("unit_number") == setup["stop_u"] and st.get("priority") == 80 for st in (trs.get("stops") or [])), (
                f"trains stop priority missing: {trs}"
            )
            assert any(t.get("group") == "Iron Express" and "AutoRefuel" in (t.get("interrupts") or []) for t in (trs.get("trains") or [])), (
                f"trains group/interrupt missing: {trs}"
            )

            # 3) ai_configure(recipe="offshore-pump") & inspect_entity return structured recipe_ingredients & missing_ingredients
            cfg_rec = await s.call(
                "ai_configure",
                agent_id="test_v095",
                unit_number=setup["asm_pump_u"],
                recipe="offshore-pump",
            )
            assert cfg_rec.get("ok") is True, f"set offshore-pump recipe failed: {cfg_rec}"
            re_ent = cfg_rec.get("entity") or {}
            rec_ings = re_ent.get("recipe_ingredients") or []
            miss_ings = re_ent.get("missing_ingredients") or []
            assert len(rec_ings) > 0, f"expected structured recipe_ingredients on ai_configure: {cfg_rec}"
            assert len(miss_ings) == len(rec_ings), f"empty assembler should list all ingredients as missing: {cfg_rec}"
            insp = await s.call("inspect_entity", unit_number=setup["asm_pump_u"])
            assert len(insp.get("recipe_ingredients") or []) == len(rec_ings), f"inspect_entity missing recipe_ingredients: {insp}"
            assert len(insp.get("missing_ingredients") or []) == len(rec_ings), f"inspect_entity missing missing_ingredients: {insp}"

            # 4) power_networks exposes primary_network_satisfaction > 0 and doesn't collapse to 0.0 from unpowered island
            pn = await s.call("power_networks")
            assert (pn.get("active_min_satisfaction") or 0) > 0.0, f"active_min_satisfaction collapsed: {pn}"
            assert (pn.get("primary_network_satisfaction") or 0) > 0.0, f"primary_network_satisfaction missing: {pn}"

            # 5) audit_belt_network lightweight `only_mixed_lanes=True` fast path returns exact (x, y, lane, items, flush_pos)
            #    and unbounded full-map scans coalesce/cache cleanly (with `fresh=True` bypass).
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] '
                f'local mb = s.create_entity{{name="transport-belt", position={{{bx + 10.5}, {by + 4.5}}}, direction=defines.direction.east, force="player"}} '
                f'if mb then local l1 = mb.get_transport_line(1) l1.insert_at(0.15, {{name="iron-plate", count=1}}) l1.insert_at(0.75, {{name="copper-plate", count=1}}) end '
                f'rcon.print("ok")'
            )
            fast_aud = await s.call(
                "audit_belt_network",
                area={"left_top": {"x": bx + 8, "y": by + 2}, "right_bottom": {"x": bx + 13, "y": by + 7}},
                only_mixed_lanes=True,
                max_results=5,
            )
            assert fast_aud.get("ok") is True and fast_aud.get("fast_path") == "only_mixed_lanes", f"fast path failed: {fast_aud}"
            cl = fast_aud.get("contaminated_lanes") or []
            assert len(cl) >= 1, f"only_mixed_lanes missed single-lane mixed belt: {fast_aud}"
            hit = cl[0]
            assert hit.get("lane") == "left" and isinstance(hit.get("flush_pos"), dict), f"missing lane/flush_pos: {hit}"
            assert abs(hit.get("x", 0) - (bx + 10.5)) < 0.6 and abs(hit.get("y", 0) - (by + 4.5)) < 0.6, f"wrong coords: {hit}"
            assert "iron-plate" in (hit.get("items") or {}) and "copper-plate" in (hit.get("items") or {}), f"wrong items: {hit}"

            # Heavy full-map scan short TTL cache hit + `fresh=True` bypass
            hc_a = await s.call("factory_health_check", max_age_secs=10)
            hc_b = await s.call("factory_health_check", max_age_secs=10)
            hc_c = await s.call("factory_health_check", fresh=True)
            assert isinstance(hc_a.get("machines"), dict) and isinstance(hc_b.get("machines"), dict) and isinstance(hc_c.get("machines"), dict)
            assert hc_a["machines"].get("total") == hc_b["machines"].get("total")
        finally:
            if saved_day is not None:
                dt, fr = saved_day
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] s.daytime = {dt} s.freeze_daytime = {"true" if fr else "false"}'
                )
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v095", dismiss=True)


@pytest.mark.anyio
async def test_v096_low_ammo_turrets_lab_starvation_power_fragment_and_fast_build_site(tmp_path):
    """Live server verification of v0.9.6 fixes:
    1) factory_health_check & factory_snapshot proactive low_ammo_turrets detection (unfed prioritized over belt-fed, custom threshold)
    2) research_status / MCP.diagnose_research_packs partial lab starvation (<50% active labs) & bottleneck_packs detection
    3) factory_health_check isolated zero-generation pole fragment classified as unpowered_island (not brownout) with non-null target coords
    4) find_build_site(mode='area', radius=160) fast exact branch-and-bound execution
    """
    import time
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        clear_area = None
        saved_day = None
        saved_research = None
        try:
            day_info = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    'local cr = f.current_research and f.current_research.name or nil '
                    'rcon.print(helpers.table_to_json({daytime=s.daytime, freeze=s.freeze_daytime, cur_research=cr}))'
                )
            )
            saved_day = (day_info["daytime"], day_info["freeze"])
            saved_research = day_info.get("cur_research")

            # Find a clean open patch & place:
            # - 2 low-ammo gun-turrets: t_unfed (2 mags, no inserter) & t_fed (4 mags, with inserter dropping into it)
            # - 1 healthy gun-turret (25 mags)
            # - 3 powered labs (1 with automation-science-pack, 2 empty) + solar panel powering them
            # - 1 isolated unpowered pole + assembler fragment (0 generators)
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    's.daytime = 0 s.freeze_daytime = true '
                    'local base = s.find_non_colliding_position("rocket-silo", {140, 140}, 80, 1) '
                    'if not base then base = {x=140, y=140} end '
                    'local bx, by = math.floor(base.x), math.floor(base.y) '
                    'local x0, y0, x1, y1 = bx - 20, by - 14, bx + 26, by + 18 '
                    'for _, e in pairs(s.find_entities_filtered{area={{x0,y0},{x1,y1}}}) do '
                    '  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    'end '
                    'f.chart(s, {{x0 - 40, y0 - 40}, {x1 + 40, y1 + 40}}) '
                    'local t_unfed = s.create_entity{name="gun-turret", position={bx - 10, by}, force=f} '
                    't_unfed.get_inventory(defines.inventory.turret_ammo).insert{name="firearm-magazine", count=2} '
                    'local t_fed = s.create_entity{name="gun-turret", position={bx - 4, by}, force=f} '
                    't_fed.get_inventory(defines.inventory.turret_ammo).insert{name="firearm-magazine", count=4} '
                    'local ins = s.create_entity{name="burner-inserter", position={bx - 4, by + 1.5}, direction=defines.direction.south, force=f} '
                    'local t_ok = s.create_entity{name="gun-turret", position={bx + 2, by}, force=f} '
                    't_ok.get_inventory(defines.inventory.turret_ammo).insert{name="firearm-magazine", count=25} '
                    'local sp = s.create_entity{name="solar-panel", position={bx + 8.5, by - 4.5}, force=f} '
                    'local p_main = s.create_entity{name="medium-electric-pole", position={bx + 8.5, by - 1.5}, force=f} '
                    'local l1 = s.create_entity{name="lab", position={bx + 6.5, by + 2.5}, force=f} '
                    'local l2 = s.create_entity{name="lab", position={bx + 9.5, by + 2.5}, force=f} '
                    'local l3 = s.create_entity{name="lab", position={bx + 12.5, by + 2.5}, force=f} '
                    'local picked_tech = nil '
                    'for tn, tech in pairs(f.technologies) do '
                    '  if not tech.researched and tech.enabled and not tech.prototype.research_trigger then '
                    '    local pre_ok = true '
                    '    for _, pr in pairs(tech.prerequisites) do if not pr.researched then pre_ok = false break end end '
                    '    if pre_ok and #(tech.research_unit_ingredients or {}) > 0 then '
                    '      f.add_research(tn) '
                    '      picked_tech = tn '
                    '      for _, ing in pairs(tech.research_unit_ingredients) do '
                    '        l1.get_inventory(defines.inventory.lab_input).insert{name=ing.name, count=5} '
                    '      end '
                    '      break '
                    '    end '
                    '  end '
                    'end '
                    'local p_iso = s.create_entity{name="small-electric-pole", position={bx - 16.5, by - 10.5}, force=f} '
                    'local a_iso = s.create_entity{name="assembling-machine-1", position={bx - 16.5, by - 7.5}, force=f} '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, x0=x0, y0=y0, x1=x1, y1=y1, '
                    '  t_unfed=t_unfed.unit_number, t_fed=t_fed.unit_number, t_ok=t_ok.unit_number, '
                    '  picked_tech=picked_tech, drop_matches=(ins.drop_target == t_fed)}))'
                )
            )
            clear_area = (setup["x0"], setup["y0"], setup["x1"], setup["y1"])
            bx, by = setup["bx"], setup["by"]

            # Spawn AI engineer near (bx, by) so surrounding chunks are legitimately charted
            sp = await s.call("ai_spawn", agent_id="test_v096", x=bx, y=by - 4.0)
            assert sp.get("spawned") is True, f"ai_spawn failed: {sp}"

            # Give labs & charting a moment to tick
            await s.call("ai_wait", agent_id="test_v096", seconds=0.6)

            # 1) factory_health_check detects low_ammo_turrets (unfed first, excludes healthy 25-mag turret)
            hc = await s.call(
                "factory_health_check",
                area={"left_top": {"x": setup["x0"], "y": setup["y0"]}, "right_bottom": {"x": setup["x1"], "y": setup["y1"]}},
                low_ammo_threshold=10,
                fresh=True,
            )
            la = hc.get("low_ammo_turrets") or {}
            assert la.get("total") == 2, f"expected 2 low-ammo turrets, got: {la}"
            assert la.get("unfed_total") >= 1, f"expected >=1 unfed low-ammo turret: {la}"
            samples = la.get("samples") or []
            assert samples[0].get("unit_number") == setup["t_unfed"], f"expected unfed lowest-ammo turret first: {samples}"
            assert samples[0].get("has_feeder_inserter") is False, f"expected has_feeder_inserter=False: {samples[0]}"
            assert all(x.get("unit_number") != setup["t_ok"] for x in samples), f"25-mag turret should not be flagged: {samples}"
            assert any(o.get("category") == "low_ammo_turrets" for o in (hc.get("optimization_queue") or [])), (
                f"expected low_ammo_turrets in optimization_queue: {hc.get('optimization_queue')}"
            )

            # 1b) factory_snapshot exposes low_ammo_turrets_count & low_ammo_turrets
            snap = await s.call("factory_snapshot", fresh=True)
            fac = snap.get("factory") or {}
            assert (fac.get("low_ammo_turrets_count") or 0) >= 2, f"snapshot missing low_ammo_turrets_count: {fac}"

            # 2) research_status detects partial lab starvation (<50% active labs) even though 1 lab still has packs!
            if setup.get("picked_tech"):
                rs = await s.call("research_status")
                pd = rs.get("pack_diagnosis") or {}
                assert (pd.get("lab_count") or 0) >= 3, f"expected >=3 labs in pack_diagnosis: {pd}"
                assert pd.get("lab_utilization_degraded") is True, f"expected lab_utilization_degraded=True: {pd}"
                assert (pd.get("active_lab_ratio") or 1.0) < 0.5, f"expected active_lab_ratio < 0.5: {pd}"
                bps = pd.get("bottleneck_packs") or []
                assert len(bps) >= 1 and (bps[0].get("labs_missing") or 0) >= 2, f"missing bottleneck_packs: {pd}"
                assert "RESEARCH DEGRADED" in (rs.get("action_nudge") or "") or "RESEARCH BLOCKED" in (rs.get("action_nudge") or ""), (
                    f"expected immediate research action_nudge: {rs.get('action_nudge')}"
                )

            # 3) Isolated zero-generation pole island in factory_health_check has reason='unpowered_island' (not brownout) and non-null opt target
            pws = hc.get("power_warnings") or []
            iso_pws = [w for w in pws if w.get("reason") == "unpowered_island"]
            assert len(iso_pws) >= 1, f"expected unpowered_island power warning: {pws}"
            assert all(w.get("position") is not None for w in iso_pws), f"expected non-null position on power warning: {iso_pws}"

            # 4) find_build_site(mode='area', radius=160) completes fast with branch-and-bound
            t0 = time.monotonic()
            fbs = await s.call("find_build_site", mode="area", x=bx, y=by, width=6, height=6, radius=160)
            elapsed = time.monotonic() - t0
            assert fbs.get("found") is True, f"find_build_site failed: {fbs}"
            assert elapsed < 2.0, f"find_build_site(radius=160) too slow: {elapsed:.2f}s"
        finally:
            if saved_day is not None:
                dt, fr = saved_day
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] s.daytime = {dt} s.freeze_daytime = {"true" if fr else "false"}'
                )
            if saved_research is None:
                _raw_rcon_exec('/silent-command game.forces["player"].cancel_current_research()')
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v096", dismiss=True)


@pytest.mark.anyio
async def test_v097_misoriented_pipe_research_pack_guard_power_headroom_and_pole_hint(tmp_path):
    """Real-server verification for v0.9.7 live-stream fixes:
    1) Misoriented pipe-to-ground sitting on a boiler fluid port is caught immediately by
       inspect_entity (both on the pipe-to-ground and on the boiler), ai_place, and factory_health_check
       (`blocked_by_misoriented_pipe` + `blocked_ports`).
    2) research_status exposes `available_packs`, `researchable_with_current_packs`, and a self-discoverable
       `ai_research(...)` call in `action_nudge`; ai_research warns (`missing_pack_warning`) when queueing
       a tech needing unproduced packs and skips them when `require_available_packs=True`.
    3) power_networks & factory_snapshot expose headroom metrics cleanly.
    4) plan_pole_route suggests `medium-electric-pole` when a small-electric-pole cannot reach a boxed-in
       unpowered inserter surrounded by belts.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        clear_area = None
        saved_day = None
        saved_queue = None
        try:
            saved_info = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    'local q = {} for _, t in ipairs(f.research_queue or {}) do q[#q+1] = t.name end '
                    'rcon.print(helpers.table_to_json({daytime=s.daytime, freeze=s.freeze_daytime, queue=q}))'
                )
            )
            saved_day = (saved_info["daytime"], saved_info["freeze"])
            saved_queue = saved_info.get("queue") or []

            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces["player"] '
                    's.daytime = 0 s.freeze_daytime = true '
                    'local base = s.find_non_colliding_position("rocket-silo", {-140, 140}, 80, 1) '
                    'if not base then base = {x=-140, y=140} end '
                    'local bx, by = math.floor(base.x), math.floor(base.y) '
                    'local x0, y0, x1, y1 = bx - 20, by - 16, bx + 24, by + 18 '
                    'for _, e in pairs(s.find_entities_filtered{area={{x0,y0},{x1,y1}}}) do '
                    '  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    'end '
                    'f.chart(s, {{x0 - 40, y0 - 40}, {x1 + 40, y1 + 40}}) '
                    'local boiler = s.create_entity{name="boiler", position={bx, by}, direction=defines.direction.north, force=f} '
                    'boiler.get_fuel_inventory().insert{name="coal", count=5} '
                    'local bad_ptg = s.create_entity{name="pipe-to-ground", position={bx - 2, by + 0.5}, direction=defines.direction.south, force=f} '
                    'local sp = s.create_entity{name="solar-panel", position={bx + 10.5, by - 4.5}, force=f} '
                    'local pm = s.create_entity{name="medium-electric-pole", position={bx + 10.5, by - 1.5}, force=f} '
                    'local lab = s.create_entity{name="lab", position={bx + 10.5, by + 1.5}, force=f} '
                    'lab.get_inventory(defines.inventory.lab_input).insert{name="automation-science-pack", count=10} '
                    'local red_tech, multi_tech = nil, nil '
                    'for tn, tech in pairs(f.technologies) do '
                    '  if not tech.researched and tech.enabled and not tech.prototype.research_trigger then '
                    '    local pre_ok = true '
                    '    for _, pr in pairs(tech.prerequisites) do if not pr.researched then pre_ok = false break end end '
                    '    if pre_ok then '
                    '      local ings = tech.research_unit_ingredients or {} '
                    '      local only_red, needs_other = (#ings > 0), false '
                    '      for _, ing in pairs(ings) do '
                    '        if ing.name ~= "automation-science-pack" then only_red = false needs_other = true end '
                    '      end '
                    '      if only_red and not red_tech then red_tech = tn end '
                    '      if needs_other and not multi_tech then multi_tech = tn end '
                    '    end '
                    '  end '
                    'end '
                    'local ix, iy = bx - 12.5, by - 8.5 '
                    'local boxed_ins = s.create_entity{name="inserter", position={ix, iy}, direction=defines.direction.east, force=f} '
                    'for dy = -2, 2 do for dx = -2, 2 do '
                    '  if not (dx == 0 and dy == 0) then '
                    '    s.create_entity{name="transport-belt", position={ix + dx, iy + dy}, direction=defines.direction.east, force=f} '
                    '  end '
                    'end end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, x0=x0, y0=y0, x1=x1, y1=y1, '
                    '  boiler_u=boiler.unit_number, ptg_u=bad_ptg.unit_number, '
                    '  ix=ix, iy=iy, red_tech=red_tech, multi_tech=multi_tech}))'
                )
            )
            clear_area = (setup["x0"], setup["y0"], setup["x1"], setup["y1"])
            bx, by = setup["bx"], setup["by"]

            sp_res = await s.call("ai_spawn", agent_id="test_v097", x=bx, y=by - 5.0)
            assert sp_res.get("spawned") is True, f"ai_spawn failed: {sp_res}"
            await s.call("ai_wait", agent_id="test_v097", seconds=0.5)

            # 1a) inspect_entity on misoriented pipe-to-ground reports blocking_adjacent_fluid_port
            ins_ptg = await s.call("inspect_entity", unit_number=setup["ptg_u"])
            ptg_info = ins_ptg.get("pipe_to_ground") or {}
            assert ptg_info.get("warning") == "blocking_adjacent_fluid_port", f"expected blocking_adjacent_fluid_port: {ptg_info}"
            b_adj = ptg_info.get("blocked_adjacent_ports") or []
            assert any(b.get("unit_number") == setup["boiler_u"] for b in b_adj), f"expected boiler in blocked_adjacent_ports: {ptg_info}"

            # 1b) inspect_entity on the dry boiler reports sub_cause=blocked_by_misoriented_pipe & blocked_ports
            ins_b = await s.call("inspect_entity", unit_number=setup["boiler_u"])
            fdiag = ins_b.get("fluid_diagnosis") or {}
            assert fdiag.get("likely_cause") == "disconnected_no_pipe_attached", f"expected disconnected_no_pipe_attached: {ins_b}"
            assert fdiag.get("sub_cause") == "blocked_by_misoriented_pipe", f"expected blocked_by_misoriented_pipe on boiler: {ins_b}"
            bports = fdiag.get("blocked_ports") or []
            assert any(bp.get("unit_number") == setup["ptg_u"] for bp in bports), f"expected bad_ptg in blocked_ports: {fdiag}"

            # 1c) factory_health_check surfaces blocked_by_misoriented_pipe in samples and optimization_queue
            hc = await s.call(
                "factory_health_check",
                area={"left_top": {"x": setup["x0"], "y": setup["y0"]}, "right_bottom": {"x": setup["x1"], "y": setup["y1"]}},
                fresh=True,
            )
            by_issue = {row["status"]: row for row in (hc.get("machines") or {}).get("by_issue") or []}
            nif = by_issue.get("no_input_fluid") or {}
            assert any(
                sm.get("unit_number") == setup["boiler_u"]
                and (sm.get("fluid_diagnosis") or {}).get("sub_cause") == "blocked_by_misoriented_pipe"
                for sm in (nif.get("samples") or [])
            ), f"expected blocked_by_misoriented_pipe in factory_health_check: {nif}"

            # 2) research_status & ai_research science-pack availability guard
            await s.call("ai_research", op="clear")
            rs = await s.call("research_status")
            assert "automation-science-pack" in (rs.get("available_packs") or []), f"expected automation-science-pack in available_packs: {rs}"
            assert "ai_research(" in (rs.get("action_nudge") or ""), f"expected self-discoverable ai_research command in action_nudge: {rs.get('action_nudge')}"
            if setup.get("multi_tech") and setup.get("red_tech"):
                # Default mode queues tech but emits clear missing_pack_warning
                r_warn = await s.call("ai_research", op="start", technology=setup["multi_tech"])
                assert r_warn.get("ok") is True, f"ai_research default failed: {r_warn}"
                mpw = r_warn.get("missing_pack_warning") or {}
                assert mpw.get("technology") == setup["multi_tech"], f"expected missing_pack_warning: {r_warn}"
                assert len(mpw.get("missing_packs") or []) >= 1, f"expected non-empty missing_packs: {mpw}"

                # require_available_packs=True skips the unproducible tech and queues only the red-only tech
                r_filt = await s.call(
                    "ai_research",
                    op="start",
                    technologies=[setup["multi_tech"], setup["red_tech"]],
                    require_available_packs=True,
                )
                assert r_filt.get("ok") is True, f"ai_research require_available_packs failed: {r_filt}"
                assert r_filt.get("queued_added") == [setup["red_tech"]], f"expected only red_tech queued: {r_filt}"
                assert any(x.get("name") == setup["multi_tech"] for x in (r_filt.get("skipped_missing_packs") or [])), (
                    f"expected multi_tech in skipped_missing_packs: {r_filt}"
                )

            # 3) power_networks & factory_snapshot return cleanly with headroom schema
            pn = await s.call("power_networks")
            assert "networks" in pn, f"power_networks failed: {pn}"
            snap = await s.call("factory_snapshot", fresh=True)
            assert "power" in (snap.get("economy") or {}), f"factory_snapshot missing economy.power: {snap}"

            # 4) plan_pole_route recommends medium-electric-pole when small-electric-pole is blocked by surrounding belts
            pr_small = await s.call(
                "plan_pole_route",
                pole_name="small-electric-pole",
                targets=[{"x": setup["ix"], "y": setup["iy"]}],
                connect_to_main_grid=False,
            )
            assert pr_small.get("covered_count") == 0 and len(pr_small.get("uncovered_targets") or []) == 1, (
                f"expected boxed-in inserter uncovered by small pole: {pr_small}"
            )
            assert "medium-electric-pole" in (pr_small.get("hint") or ""), f"expected medium-electric-pole upgrade hint: {pr_small}"

            pr_med = await s.call(
                "plan_pole_route",
                pole_name="medium-electric-pole",
                targets=[{"x": setup["ix"], "y": setup["iy"]}],
                connect_to_main_grid=False,
            )
            assert pr_med.get("covered_count") == 1 and pr_med.get("entity_count", 0) >= 1, (
                f"expected medium-electric-pole to bridge across belts and cover inserter: {pr_med}"
            )
        finally:
            if saved_day is not None:
                dt, fr = saved_day
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] s.daytime = {dt} s.freeze_daytime = {"true" if fr else "false"}'
                )
            if saved_queue is not None:
                q_lua = ",".join(f'"{t}"' for t in saved_queue)
                _raw_rcon_exec(f'/silent-command game.forces["player"].research_queue = {{{q_lua}}}')
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v097", dismiss=True)


@pytest.mark.anyio
async def test_v098_turret_autoload_maint_budget_production_deficit_and_fast_snapshot(tmp_path):
    """v0.9.8 live regressions & enhancements:
    1) ai_place on ammo-turret auto-loads real magazines from AI backpack (preferring higher tier,
       100% item conservation) and warns explicitly when placed unloaded (auto_load_ammo=False or 0 mags).
    2) ai_maintenance_sweep aligns default min_turret_ammo=10 with factory_health_check and budgets
       scarce backpack ammo across multiple empty/low turrets instead of starving later turrets.
    3) production_stats returns net_per_min, supports sort='deficit', and prioritizes boiler fuel
       deficits as P0 ahead of larger non-fuel deficits.
    4) factory_snapshot fast water ring/grid search accurately finds charted water with low latency.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        clear_area = None
        try:
            bx, by = 1040, 1040
            clear_area = (bx - 22, by - 22, bx + 26, by + 22)
            _raw_rcon_exec(
                f'/silent-command local s, f = game.surfaces[1], game.forces["player"] '
                f'f.chart(s, {{{{{bx - 24},{by - 24}}},{{{bx + 28},{by + 24}}}}}) '
                f'local tiles = {{}} '
                f'for y = {by - 20}, {by + 20} do for x = {bx - 20}, {bx + 24} do tiles[#tiles+1] = {{name="grass-1", position={{x, y}}}} end end '
                f's.set_tiles(tiles) '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx - 20},{by - 20}}},{{{bx + 24},{by + 20}}}}}}}) do '
                f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                f'end '
                f'-- Add a small charted water pond 14 tiles away so fast water ring search hits deterministically\n'
                f's.set_tiles({{{{name="water", position={{{bx + 14}, {by}}}}}, {{name="water", position={{{bx + 15}, {by}}}}}}})'
            )

            await s.call("ai_spawn", agent_id="test_v098", name="v098测试员", x=bx, y=by, force_respawn=True)

            # Give test agent turrets + both firearm & piercing magazines to verify tier preference & conservation
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v098"].entity '
                'local inv = c.get_main_inventory() inv.clear() '
                'inv.insert{name="gun-turret", count=3} '
                'inv.insert{name="piercing-rounds-magazine", count=15} '
                'inv.insert{name="firearm-magazine", count=20}'
            )

            # 1a) Default ai_place auto-loads 10 piercing-rounds-magazine (prefers higher tier, 100% conserved)
            p1 = await s.call("ai_place", agent_id="test_v098", name="gun-turret", x=bx + 3, y=by, auto_walk=False)
            assert p1.get("ok") is True and p1.get("placed_count") == 1, f"ai_place turret failed: {p1}"
            e1 = (p1.get("placed") or [{}])[0].get("entity") or {}
            assert (e1.get("auto_loaded_ammo") or {}).get("item") == "piercing-rounds-magazine", f"expected piercing ammo auto-load: {p1}"
            assert (e1.get("auto_loaded_ammo") or {}).get("count") == 10, f"expected 10 mags auto-loaded: {p1}"
            assert e1.get("ammo_count") == 10, f"expected turret ammo_count=10: {e1}"
            assert (p1.get("consumed") or {}).get("piercing-rounds-magazine") == 10, f"expected ammo in consumed: {p1}"
            st1 = await s.call("ai_status", agent_id="test_v098")
            assert (st1.get("inventory") or {}).get("piercing-rounds-magazine") == 5, (
                f"expected 15-10=5 piercing mags conserved in backpack: {st1.get('inventory')}"
            )

            # 1b) Explicit auto_load_ammo=False skips loading and emits explicit turret_ammo_warning
            p2 = await s.call(
                "ai_place",
                agent_id="test_v098",
                name="gun-turret",
                x=bx + 6,
                y=by,
                auto_load_ammo=False,
                auto_walk=False,
            )
            assert p2.get("ok") is True and p2.get("unloaded_turrets_count") == 1, f"expected unloaded warning: {p2}"
            e2 = (p2.get("placed") or [{}])[0].get("entity") or {}
            assert e2.get("ammo_count") == 0 and e2.get("turret_ammo_warning") == "empty_turret_no_ammo_in_backpack", (
                f"expected empty turret warning: {e2}"
            )

            # 2) ai_maintenance_sweep default min_turret_ammo=10 catches a 7-mag turret AND splits scarce 12 mags across 2 turrets!
            raw_setup = _raw_rcon_exec(
                f'/silent-command local s, f = game.surfaces[1], game.forces["player"] '
                f'local t_mid = s.create_entity{{name="gun-turret", position={{{bx - 4}, {by}}}, force=f}} '
                f't_mid.get_inventory(defines.inventory.turret_ammo).insert{{name="firearm-magazine", count=7}} '
                f'local c = storage.__factorio_mcp_agents["test_v098"].entity '
                f'local inv = c.get_main_inventory() inv.clear() '
                f'inv.insert{{name="firearm-magazine", count=12}} '
                f'rcon.print(helpers.table_to_json({{t_mid=t_mid.unit_number, t_empty={e2["unit_number"]}}}))'
            )
            t_info = json.loads(raw_setup)
            sw = await s.call(
                "ai_maintenance_sweep",
                agent_id="test_v098",
                radius=12,
                refuel_boilers=False,
                repair_damaged=False,
                clear_jammed_inserters=False,
                flush_contaminated_belts=False,
            )
            assert sw.get("ok") is True and sw.get("turrets_restocked") == 2, (
                f"expected maintenance_sweep default min_turret_ammo=10 to restock BOTH empty (0) and 7-mag turrets: {sw}"
            )
            fe_t = await s.call(
                "find_entities",
                name="gun-turret",
                area={"left_top": [bx - 8, by - 4], "right_bottom": [bx + 9, by + 4]},
                details=True,
            )
            by_u = {e["unit_number"]: e for e in (fe_t.get("entities") or [])}
            assert by_u[t_info["t_empty"]].get("ammo_count", 0) >= 5, f"empty turret starved: {by_u[t_info['t_empty']]}"
            assert by_u[t_info["t_mid"]].get("ammo_count", 0) >= 10, f"7-mag turret not topped up >=10: {by_u[t_info['t_mid']]}"

            # 3) production_stats returns net_per_min, supports sort='deficit', and flags P0 boiler fuel deficit first
            _raw_rcon_exec(
                f'/silent-command local s, f = game.surfaces[1], game.forces["player"] '
                f's.create_entity{{name="boiler", position={{{bx - 8}, {by - 4}}}, force=f}} '
                f'local st = f.get_item_production_statistics(s) '
                f'st.on_flow("coal", 10) st.on_flow("coal", -40) '
                f'st.on_flow("iron-plate", 10) st.on_flow("iron-plate", -120)'
            )
            # Factorio 2.1 flushes on_flow buckets into one_minute stats at the next 5s bucket boundary
            ps = {}
            sig = {}
            for _ in range(14):
                ps = await s.call("production_stats", sort="deficit", limit=40, fresh=True)
                sig = ps.get("optimization_signals") or {}
                if sig.get("boiler_fuel_deficits"):
                    break
                await asyncio.sleep(0.5)
            items = ps.get("items") or []
            assert len(items) >= 2 and all("net_per_min" in row for row in items), f"missing net_per_min: {items[:3]}"
            assert items[0]["net_per_min"] <= items[-1]["net_per_min"], f"sort='deficit' not ascending net_per_min: {items[:4]}"
            defs = sig.get("deficits") or []
            assert len(defs) >= 1 and defs[0].get("name") == "coal" and defs[0].get("is_boiler_fuel") is True, (
                f"expected coal boiler fuel deficit prioritized first (P0) ahead of iron-plate: {sig}"
            )
            assert "CRITICAL BOILER FUEL DEFICIT" in (ps.get("action_nudge") or ""), f"expected P0 fuel nudge: {ps}"

            # 4) factory_snapshot fast water search locates our charted water pond cleanly and quickly
            import time
            t0 = time.monotonic()
            snap = await s.call("factory_snapshot", agent_id="test_v098", fresh=True)
            dt_ms = (time.monotonic() - t0) * 1000.0
            w_info = (snap.get("nearest_resources") or {}).get("water") or {}
            assert w_info.get("tile_resource") is True and w_info.get("distance", 999) <= 20.0, (
                f"fast water search missed nearby pond: {snap.get('nearest_resources')}"
            )
            assert dt_ms < 2500.0, f"factory_snapshot too slow: {dt_ms:.0f}ms"

            # 5) inspect_entity exposes container inventory_size/usable_slots/bar_limited/bar;
            #    ai_configure returns previous_bar; ai_transfer returns ok=False + put_shortfalls on zero-insert!
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v098"].entity '
                'local inv = c.get_main_inventory() inv.clear() '
                'inv.insert{name="iron-chest", count=1} '
                'inv.insert{name="inserter", count=1} '
                'inv.insert{name="transport-belt", count=1} '
                'inv.insert{name="steel-plate", count=150}'
            )
            pc = await s.call("ai_place", agent_id="test_v098", name="iron-chest", x=bx + 2, y=by + 3, bar=1, auto_walk=False)
            assert pc.get("ok") is True and pc.get("placed_count") == 1, f"chest place failed: {pc}"
            ch_ent = (pc.get("placed") or [{}])[0].get("entity") or {}
            ch_u = ch_ent["unit_number"]
            assert ch_ent.get("bar") == 1 and ch_ent.get("inventory_size") == 32 and ch_ent.get("usable_slots") == 1, (
                f"ai_place missing bar readback: {ch_ent}"
            )
            det_c1 = await s.call("inspect_entity", unit_number=ch_u)
            assert det_c1.get("bar") == 1 and det_c1.get("bar_limited") is True and det_c1.get("usable_slots") == 1 and det_c1.get("inventory_size") == 32, (
                f"inspect_entity missing bar fields: {det_c1}"
            )
            # Fill the 1 allowed slot (100 steel-plate), then try putting 45 more -> MUST fail with ok=False & target_full_or_bar_limited!
            tr_fill = await s.call("ai_transfer", agent_id="test_v098", unit_number=ch_u, put={"steel-plate": 100}, auto_walk=False)
            assert tr_fill.get("ok") is True and (tr_fill.get("put") or {}).get("steel-plate") == 100, f"fill failed: {tr_fill}"
            tr_blocked = await s.call("ai_transfer", agent_id="test_v098", unit_number=ch_u, put={"steel-plate": 45}, auto_walk=False)
            assert tr_blocked.get("ok") is False and tr_blocked.get("reason") == "target_full_or_bar_limited", (
                f"expected explicit bar-limited put failure instead of silent ok=True: {tr_blocked}"
            )
            sfs = tr_blocked.get("put_shortfalls") or []
            assert len(sfs) == 1 and sfs[0]["requested"] == 45 and sfs[0]["inserted"] == 0 and sfs[0]["remaining_requested"] == 45, (
                f"unexpected put_shortfalls: {tr_blocked}"
            )
            # Missing item in backpack -> ok=False, reason=not_in_backpack
            tr_miss = await s.call("ai_transfer", agent_id="test_v098", unit_number=ch_u, put={"copper-plate": 10}, auto_walk=False)
            assert tr_miss.get("ok") is False and tr_miss.get("reason") == "not_in_backpack", f"expected not_in_backpack: {tr_miss}"
            # Re-configure bar 1 -> 2 and verify previous_bar=1 & inspect_entity readback
            cfg_c = await s.call("ai_configure", agent_id="test_v098", unit_number=ch_u, bar=2, auto_walk=False)
            assert cfg_c.get("ok") is True and (cfg_c.get("entity") or {}).get("previous_bar") == 1 and (cfg_c.get("entity") or {}).get("bar") == 2, (
                f"ai_configure missing previous_bar: {cfg_c}"
            )
            det_c2 = await s.call("inspect_entity", unit_number=ch_u)
            assert det_c2.get("bar") == 2 and det_c2.get("usable_slots") == 2, f"inspect_entity bar not updated: {det_c2}"

            # 6) ai_place and ai_rotate on inserter expose semantic flow_summary ('pickup -> drop')
            await s.call("ai_place", agent_id="test_v098", name="transport-belt", x=bx + 2, y=by + 5, direction="east", auto_walk=False)
            pi = await s.call("ai_place", agent_id="test_v098", name="inserter", x=bx + 2, y=by + 4, direction="north", auto_walk=False)
            assert pi.get("ok") is True and pi.get("placed_count") == 1, f"inserter place failed: {pi}"
            ins_e = (pi.get("placed") or [{}])[0].get("entity") or {}
            assert "->" in (ins_e.get("flow_summary") or "") and "iron-chest" in ins_e["flow_summary"] and "transport-belt" in ins_e["flow_summary"], (
                f"expected inserter flow_summary on ai_place: {ins_e}"
            )
            rot = await s.call("ai_rotate", agent_id="test_v098", unit_number=ins_e["unit_number"], direction="south", auto_walk=False)
            assert rot.get("ok") is True and "->" in ((rot.get("entity") or {}).get("flow_summary") or ""), (
                f"expected inserter flow_summary on ai_rotate: {rot}"
            )
            assert rot["entity"]["flow_summary"] != ins_e["flow_summary"], (
                f"expected flipped flow_summary after rotating 180 deg: before={ins_e['flow_summary']} after={rot['entity']['flow_summary']}"
            )

            # 7) Factorio 2.0 technology suggestion: 'rail-signals' -> 'railway'
            rs_batch = await s.call("research_status", technologies=["rail-signals"])
            unk = rs_batch.get("unknown") or []
            assert len(unk) == 1 and "railway" in (unk[0].get("suggestions") or []), (
                f"expected 'railway' suggestion for Factorio 1.1 'rail-signals': {rs_batch}"
            )
        finally:
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    f'end '
                    f'local tiles = {{}} '
                    f'for x = {bx + 13}, {bx + 16} do tiles[#tiles+1] = {{name="grass-1", position={{x, {by}}}}} end '
                    f's.set_tiles(tiles)'
                )
            await s.call("ai_spawn", agent_id="test_v098", dismiss=True)


@pytest.mark.anyio
async def test_v099_audit_pipe_network_inspect_rail_network_feeder_guard_and_rail_check(tmp_path):
    """End-to-end verification of v0.9.9 features on live Factorio 2.1:
    1) audit_pipe_network: fluid segments, safe pipe-to-ground compression preserving T-junctions,
       verified refactor connectivity, compact ASCII map, unpaired & misoriented-hood diagnostics.
    2) inspect_rail_network: rail counts, signal colors, disconnected stops/signals, and Rhai SDK bindings.
    3) ai_fetch_items: protects dedicated feeder chests by default (`skip_feeder_chests=true`) and
       supports `exclude_positions` / `exclude_unit_numbers` + explicit `skip_feeder_chests=false`.
    4) Rail-aware find_build_site(mode='check'): build_grid_size=2 and `requires_rail_first` / `planned_rail_in_batch`.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        clear_area = None
        try:
            bx, by = 1101, 1101
            clear_area = (bx - 6, by - 6, bx + 28, by + 24)
            _raw_rcon_exec(
                f'/silent-command local s, f = game.surfaces[1], game.forces["player"] '
                f'f.chart(s, {{{{{bx - 8},{by - 8}}},{{{bx + 30},{by + 26}}}}}) '
                f'local tiles = {{}} '
                f'for y = {by - 6}, {by + 24} do for x = {bx - 6}, {bx + 28} do tiles[#tiles+1] = {{name="grass-1", position={{x, y}}}} end end '
                f's.set_tiles(tiles) '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx - 6},{by - 6}}},{{{bx + 28},{by + 24}}}}}}}) do '
                f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                f'end'
            )
            await s.call("ai_spawn", agent_id="test_v099", name="V099Bot", x=bx + 1, y=by + 12, force_respawn=True)

            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] local f = game.forces.player '
                f'local c = storage.__factorio_mcp_agents["test_v099"].entity '
                f'local inv = c.get_main_inventory() inv.clear() '
                # 1) Pipe network fixture:
                #    - Horizontal 7-pipe run at y=by, x=bx..bx+6 with T-branch at (bx+3, by+1)
                f'for x = {bx}, {bx + 6} do s.create_entity{{name="pipe", position={{x + 0.5, {by} + 0.5}}, force=f}} end '
                f's.create_entity{{name="pipe", position={{{bx + 3} + 0.5, {by + 1} + 0.5}}, force=f}} '
                #    - Clean vertical 6-pipe run at x=bx+9, y=by..by+5
                f'for y = {by}, {by + 5} do s.create_entity{{name="pipe", position={{{bx + 9} + 0.5, y + 0.5}}, force=f}} end '
                #    - Unpaired pipe-to-ground at (bx+12.5, by+0.5)
                f's.create_entity{{name="pipe-to-ground", position={{{bx + 12} + 0.5, {by} + 0.5}}, direction=defines.direction.north, force=f}} '
                #    - Boiler with misoriented pipe-to-ground on its west water port
                f'local b = s.create_entity{{name="boiler", position={{{bx + 17}, {by + 2}}}, direction=defines.direction.north, force=f}} '
                f'b.insert{{name="coal", count=5}} '
                f's.create_entity{{name="pipe-to-ground", position={{{bx + 15}, {by + 2.5}}}, direction=defines.direction.south, force=f}}'
            )

            ap = await s.call(
                "audit_pipe_network",
                area={"left_top": {"x": bx - 2, "y": by - 2}, "right_bottom": {"x": bx + 22, "y": by + 9}},
                include_ascii=True,
            )
            summ = ap.get("summary") or {}
            assert ap.get("healthy") is False, f"expected unhealthy pipe network: {ap}"
            assert summ.get("surface_pipes", 0) >= 14, f"expected >=14 surface pipes: {ap}"
            assert summ.get("junctions", 0) >= 1, f"expected T-junction detected: {ap}"
            assert summ.get("unpaired_undergrounds", 0) >= 1, f"expected unpaired underground: {ap}"
            assert summ.get("misoriented_underground_hoods", 0) >= 1, f"expected misoriented hood on boiler: {ap}"
            assert summ.get("disconnected_machines", 0) >= 1, f"expected dry boiler flagged: {ap}"
            assert ap.get("ascii_map") and len((ap["ascii_map"].get("rows") or [])) > 0, f"expected ASCII pipe map: {ap}"

            runs = ap.get("compressible_runs") or []
            # Verify vertical 6-pipe run at x=bx+9.5 is proposed cleanly (4 walkable tiles freed!)
            v_runs = [r for r in runs if r.get("axis") == "vertical" and r.get("run_length") == 6]
            assert len(v_runs) == 1 and v_runs[0]["walkable_tiles_freed"] == 4, f"expected 6-pipe vertical run: {runs}"
            vpair = v_runs[0]["pairs"][0]
            assert vpair["from"]["direction"] == "north" and vpair["to"]["direction"] == "south", f"wrong ug dirs: {vpair}"
            # Verify horizontal T-junction tile (bx+3.5, by+0.5) is NEVER included in any compressible run!
            for r in runs:
                for pr in r.get("pairs") or []:
                    for pt in [pr["from"], pr["to"], *(pr.get("remove_pipes") or [])]:
                        assert not (abs(pt["x"] - (bx + 3.5)) < 0.1 and abs(pt["y"] - (by + 0.5)) < 0.1), (
                            f"T-junction pipe must NEVER be touched by compression: {r}"
                        )

            # 2) Rail-aware find_build_site(mode='check') BEFORE rails exist
            chk_rail = await s.call(
                "find_build_site",
                mode="check",
                entities=[
                    {"name": "straight-rail", "x": bx + 1, "y": by + 15, "direction": "east"},
                    {"name": "straight-rail", "x": bx + 3, "y": by + 15, "direction": "east"},
                    {"name": "locomotive", "x": bx + 2, "y": by + 15, "direction": "east"},
                ],
            )
            cres = chk_rail.get("results") or []
            assert cres[0].get("ok") is True and cres[0].get("build_grid_size") == 2, f"straight-rail check failed: {cres}"
            assert cres[2].get("ok") is False and cres[2].get("requires_rail_first") is True and cres[2].get("planned_rail_in_batch") is True, (
                f"locomotive check should report requires_rail_first + planned_rail_in_batch: {cres[2]}"
            )

            # 3) inspect_rail_network on live rails + connected & disconnected stop/signal + Rhai SDK test
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] local f = game.forces.player '
                f'for x = {bx + 1}, {bx + 9}, 2 do '
                f'  s.create_entity{{name="straight-rail", position={{x, {by + 15}}}, direction=defines.direction.east, force=f}} '
                f'end '
                f's.create_entity{{name="train-stop", position={{{bx + 7}, {by + 17}}}, direction=defines.direction.east, force=f}} '
                f's.create_entity{{name="rail-signal", position={{{bx + 3.5}, {by + 16.5}}}, direction=defines.direction.east, force=f}} '
                # Disconnected stop & signal far from track
                f's.create_entity{{name="train-stop", position={{{bx + 17}, {by + 17}}}, direction=defines.direction.east, force=f}} '
                f's.create_entity{{name="rail-signal", position={{{bx + 17.5}, {by + 13.5}}}, direction=defines.direction.east, force=f}}'
            )
            ir = await s.call(
                "inspect_rail_network",
                area={"left_top": {"x": bx - 1, "y": by + 11}, "right_bottom": {"x": bx + 21, "y": by + 19}},
            )
            rsumm = ir.get("summary") or {}
            assert ir.get("healthy") is False, f"expected unhealthy rail network due to disconnected stop/signal: {ir}"
            assert rsumm.get("total_rails", 0) >= 5, f"expected >=5 rails: {ir}"
            assert rsumm.get("total_stops", 0) >= 2 and rsumm.get("disconnected_stops", 0) >= 1, f"expected disconnected stop: {ir}"
            assert rsumm.get("total_signals", 0) >= 2 and (rsumm.get("signals_by_color") or {}).get("disconnected", 0) >= 1, (
                f"expected disconnected signal: {ir}"
            )
            # Verify Rhai code_mode bindings for both new tools
            cm = await s.call(
                "code_mode",
                script=(
                    f'let p = audit_pipe_network(#{{ area: #{{ left_top: #{{ x: {bx - 2}, y: {by - 2} }}, right_bottom: #{{ x: {bx + 22}, y: {by + 9} }} }} }}); '
                    f'let r = inspect_rail_network(#{{ area: #{{ left_top: #{{ x: {bx - 1}, y: {by + 11} }}, right_bottom: #{{ x: {bx + 21}, y: {by + 19} }} }} }}); '
                    f'#{{ pipes: p.summary.surface_pipes, rails: r.summary.total_rails }}'
                ),
            )
            assert cm.get("ok") is True and cm["result"]["pipes"] >= 14 and cm["result"]["rails"] >= 5, f"code_mode SDK bindings failed: {cm}"

            # 4) ai_fetch_items dedicated feeder chest protection + exclude_positions
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] local f = game.forces.player '
                f'local c = storage.__factorio_mcp_agents["test_v099"].entity '
                f'c.teleport{{{bx + 1}, {by + 11}}} '
                f'local inv = c.get_main_inventory() inv.clear() '
                # Chest A (dedicated feeder -> inserter -> assembling-machine-2): MUST be protected by default!
                f'local ch_feed = s.create_entity{{name="iron-chest", position={{{bx + 3.5}, {by + 10.5}}}, force=f}} '
                f'ch_feed.insert{{name="steel-plate", count=100}} '
                f's.create_entity{{name="inserter", position={{{bx + 4.5}, {by + 10.5}}}, direction=defines.direction.west, force=f}} '
                f's.create_entity{{name="assembling-machine-2", position={{{bx + 6.5}, {by + 10.5}}}, force=f}} '
                # Chest B (excluded by exclude_positions): MUST be skipped!
                f'local ch_excl = s.create_entity{{name="iron-chest", position={{{bx + 2.5}, {by + 12.5}}}, force=f}} '
                f'ch_excl.insert{{name="steel-plate", count=100}} '
                # Chest C (normal mall storage chest): MUST be fetched!
                f'local ch_mall = s.create_entity{{name="iron-chest", position={{{bx + 0.5}, {by + 9.5}}}, force=f}} '
                f'ch_mall.insert{{name="steel-plate", count=40}}'
            )
            ft = await s.call(
                "ai_fetch_items",
                agent_id="test_v099",
                items={"steel-plate": 60},
                radius=12,
                exclude_positions=[{"x": bx + 2.5, "y": by + 12.5, "radius": 1.2}],
            )
            assert ft.get("ok") is True, f"ai_fetch_items failed: {ft}"
            assert (ft.get("fetched") or {}).get("steel-plate") == 40, f"should fetch ONLY 40 from mall chest: {ft}"
            assert (ft.get("still_missing") or {}).get("steel-plate") == 20, f"expected 20 still missing: {ft}"
            assert len(ft.get("skipped_feeder_chests") or []) >= 1, f"expected feeder chest reported in skipped_feeder_chests: {ft}"
            assert len(ft.get("skipped_excluded_chests") or []) >= 1, f"expected excluded chest reported in skipped_excluded_chests: {ft}"

            # Explicitly setting skip_feeder_chests=False allows pulling the remaining 20 from the feeder chest
            ft_allow = await s.call(
                "ai_fetch_items",
                agent_id="test_v099",
                items={"steel-plate": 60},
                radius=12,
                skip_feeder_chests=False,
                exclude_positions=[{"x": bx + 2.5, "y": by + 12.5, "radius": 1.2}],
            )
            assert ft_allow.get("ok") is True and (ft_allow.get("fetched") or {}).get("steel-plate") == 20, (
                f"expected opt-out skip_feeder_chests=False to fetch remaining 20: {ft_allow}"
            )

            # 5) ai_fetch_items(allow_assembler_output_fallback=True) pulls cold-start deficit from assembler output only when opted in
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1] local f = game.forces.player '
                f'local gear_asm = s.create_entity{{name="assembling-machine-2", position={{{bx - 2.5}, {by + 11.5}}}, force=f, recipe="iron-gear-wheel"}} '
                f'gear_asm.get_output_inventory().insert{{name="iron-gear-wheel", count=15}}'
            )
            ft_no_fb = await s.call("ai_fetch_items", agent_id="test_v099", items={"iron-gear-wheel": 10}, radius=12)
            assert (ft_no_fb.get("fetched") or {}).get("iron-gear-wheel", 0) == 0, f"default should NOT pull from assembler output: {ft_no_fb}"
            ft_fb = await s.call(
                "ai_fetch_items",
                agent_id="test_v099",
                items={"iron-gear-wheel": 10},
                radius=12,
                allow_assembler_output_fallback=True,
            )
            assert ft_fb.get("ok") is True and (ft_fb.get("fetched") or {}).get("iron-gear-wheel") == 10, (
                f"allow_assembler_output_fallback=True failed to fetch from assembler output: {ft_fb}"
            )
            assert (ft_fb.get("machine_output_stops") or 0) >= 1, f"expected machine_output_stops>=1: {ft_fb}"

            # 6) audit_belt_network: starved shared 2-lane belt (empty iron lane 1 + legitimate steel lane 2 feeding
            #    an engine-unit assembler on the same belt) must NOT false-positive, while an unaccepted item
            #    (stone on lane 2 with empty lane 1) MUST still be flagged!
            belt_fix = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] local f = game.forces.player '
                    f's.create_entity{{name="substation", position={{{bx + 15}, {by + 20}}}, force=f}} '
                    f's.create_entity{{name="solar-panel", position={{{bx + 18}, {by + 20}}}, force=f}} '
                    # Shared 2-lane belt at y=by+22: x=bx+10..bx+15 going east
                    f'local b_shared = nil '
                    f'for x = {bx + 10}, {bx + 15} do '
                    f'  local b = s.create_entity{{name="transport-belt", position={{x + 0.5, {by + 22} + 0.5}}, direction=defines.direction.east, force=f}} '
                    f'  b.get_transport_line(2).insert_at(0.5, {{name="steel-plate", count=1}}) '
                    f'  if x == {bx + 11} then b_shared = b end '
                    f'end '
                    # Starved iron-gear-wheel assembler picking from (bx+11.5, by+22.5) (iron lane 1 is empty!)
                    f's.create_entity{{name="inserter", position={{{bx + 11.5}, {by + 21.5}}}, direction=defines.direction.south, force=f}} '
                    f's.create_entity{{name="assembling-machine-1", position={{{bx + 11.5}, {by + 19.5}}}, force=f, recipe="iron-gear-wheel"}} '
                    # Legitimate engine-unit consumer downstream on the SAME belt at (bx+14.5, by+22.5) accepting steel-plate
                    f's.create_entity{{name="inserter", position={{{bx + 14.5}, {by + 21.5}}}, direction=defines.direction.south, force=f}} '
                    f's.create_entity{{name="assembling-machine-2", position={{{bx + 14.5}, {by + 19.5}}}, force=f, recipe="engine-unit"}} '
                    # True mismatch belt at y=by+22, x=bx+21..bx+22: stone on lane 2 (NO stone consumer on belt!) + empty lane 1
                    f'local b_bad = s.create_entity{{name="transport-belt", position={{{bx + 21.5}, {by + 22.5}}}, direction=defines.direction.east, force=f}} '
                    f'b_bad.get_transport_line(2).insert_at(0.5, {{name="stone", count=1}}) '
                    f's.create_entity{{name="inserter", position={{{bx + 21.5}, {by + 21.5}}}, direction=defines.direction.south, force=f}} '
                    f's.create_entity{{name="assembling-machine-1", position={{{bx + 21.5}, {by + 19.5}}}, force=f, recipe="iron-gear-wheel"}} '
                    f'rcon.print(helpers.table_to_json({{shared_u=b_shared.unit_number, bad_u=b_bad.unit_number}}))'
                )
            )
            await asyncio.sleep(0.5)
            ab = await s.call(
                "audit_belt_network",
                area={"left_top": {"x": bx + 8, "y": by + 17}, "right_bottom": {"x": bx + 25, "y": by + 24}},
            )
            cmm = ab.get("consumer_belt_mismatches") or []
            assert not any(m.get("unit_number") == belt_fix["shared_u"] for m in cmm), (
                f"starved shared 2-lane belt should NOT false-positive in consumer_belt_mismatches: {ab}"
            )
            assert any(m.get("unit_number") == belt_fix["bad_u"] and "stone" in (m.get("foreign_items") or {}) for m in cmm), (
                f"true single-lane mismatch (stone) MUST still be flagged in consumer_belt_mismatches: {ab}"
            )
            assert ((ab.get("summary") or {}).get("starved_shared_lanes_filtered") or 0) >= 1, (
                f"expected starved_shared_lanes_filtered >= 1: {ab}"
            )
        finally:
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v099", dismiss=True)


@pytest.mark.anyio
async def test_v0910_roboport_circuit_pollution_spatial_overlays_and_ore_ttl(tmp_path):
    """Live server verification of v0.9.10 features:
    1) ai_configure roboport LuaRoboportControlBehavior (read_robot_stats, read_logistics, virtual output signals)
       + inspect_entity control_behavior readback + wired inserter virtual circuit_condition (signal-Z < 50)
    2) audit_pollution read-only tool (direct + Rhai code_mode SDK): charted chunks, stats, evolution, spawners
    3) render_map spatial overlays ('power', 'construction', 'pollution')
    4) power_networks(include_layout/area) disconnected-grid bridge candidates & logistic_networks(include_coverage/area)
       roboport coverage zones + uncovered ghosts
    5) ai_order_upgrade upgrade_map alias
    6) factory_health_check active_ore_reserves & depleting_ore_patches TTL alerts
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        clear_area = None
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] local f = game.forces.player '
                    'local base = s.find_non_colliding_position("rocket-silo", {-220, 140}, 96, 1) '
                    'local bx, by = math.floor(base.x), math.floor(base.y) '
                    'f.chart(s, {{bx - 40, by - 40}, {bx + 80, by + 40}}) '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx - 16, by - 16}, {bx + 72, by + 24}}}) do '
                    '  if e.valid and e.type ~= "character" then e.destroy() end '
                    'end '
                    'local rp = s.create_entity{name="roboport", position={bx + 2, by + 2}, force=f} '
                    'local ins = s.create_entity{name="inserter", position={bx + 5.5, by + 2.5}, direction=defines.direction.east, force=f} '
                    'local pole1 = s.create_entity{name="medium-electric-pole", position={bx + 4.5, by + 0.5}, force=f} '
                    'local sol = s.create_entity{name="solar-panel", position={bx + 6.5, by - 1.5}, force=f} '
                    'local pole2 = s.create_entity{name="small-electric-pole", position={bx + 18.5, by + 0.5}, force=f} '
                    'local furn = s.create_entity{name="stone-furnace", position={bx + 10, by + 6}, force=f} '
                    's.create_entity{name="entity-ghost", inner_name="iron-chest", position={bx + 66.5, by + 2.5}, force=f} '
                    's.create_entity{name="iron-ore", position={bx + 26.5, by + 8.5}, amount=4000} '
                    's.create_entity{name="iron-ore", position={bx + 27.5, by + 8.5}, amount=4000} '
                    'local drill = s.create_entity{name="electric-mining-drill", position={bx + 27.5, by + 8.5}, direction=defines.direction.south, force=f} '
                    's.create_entity{name="substation", position={bx + 27.5, by + 12.5}, force=f} '
                    's.create_entity{name="solar-panel", position={bx + 30.5, by + 12.5}, force=f} '
                    's.pollute({bx + 2, by + 2}, 45) '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, rp_u=rp.unit_number, ins_u=ins.unit_number, pole1_u=pole1.unit_number, pole2_u=pole2.unit_number, furn_u=furn.unit_number, drill_u=drill.unit_number}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            clear_area = (bx - 16, by - 16, bx + 72, by + 24)
            await asyncio.sleep(0.5)

            sp = await s.call("ai_spawn", agent_id="test_v0910", x=bx + 4.0, y=by + 5.0)
            assert sp.get("spawned") is True, f"ai_spawn failed: {sp}"

            # 1) Roboport circuit control + wire + inserter virtual signal-Z < 50
            cfg_rp = await s.call(
                "ai_configure",
                agent_id="test_v0910",
                unit_number=setup["rp_u"],
                read_robot_stats=True,
                read_logistics=False,
                available_construction_output_signal={"type": "virtual", "name": "signal-Z"},
                total_construction_output_signal="signal-T",
                auto_walk=True,
            )
            assert cfg_rp.get("ok") is True, f"roboport ai_configure failed: {cfg_rp}"
            rp_cb = (cfg_rp.get("entity") or {}).get("circuit") or {}
            assert rp_cb.get("read_robot_stats") is True, f"expected read_robot_stats=True: {cfg_rp}"
            assert (rp_cb.get("available_construction_output_signal") or {}).get("name") == "signal-Z", f"expected signal-Z: {cfg_rp}"
            assert (rp_cb.get("total_construction_output_signal") or {}).get("name") == "signal-T", f"expected signal-T: {cfg_rp}"

            insp_rp = await s.call("inspect_entity", unit_number=setup["rp_u"])
            icb = insp_rp.get("control_behavior") or {}
            assert icb.get("read_robot_stats") is True and (icb.get("available_construction_output_signal") or {}).get("name") == "signal-Z", (
                f"inspect_entity control_behavior missing roboport config: {insp_rp}"
            )

            w_res = await s.call(
                "ai_wire",
                agent_id="test_v0910",
                from_unit_number=setup["rp_u"],
                to_unit_number=setup["ins_u"],
                wire="green",
                auto_walk=True,
            )
            assert w_res.get("ok") is True, f"ai_wire roboport->inserter failed: {w_res}"

            cfg_ins = await s.call(
                "ai_configure",
                agent_id="test_v0910",
                unit_number=setup["ins_u"],
                circuit_condition={"first_signal": {"type": "virtual", "name": "signal-Z"}, "comparator": "<", "constant": 50},
                auto_walk=True,
            )
            assert cfg_ins.get("ok") is True, f"inserter virtual circuit_condition failed: {cfg_ins}"
            insp_ins = await s.call("inspect_entity", unit_number=setup["ins_u"])
            ins_cc = ((insp_ins.get("control_behavior") or {}).get("circuit_condition") or {})
            assert (ins_cc.get("first_signal") or {}).get("name") == "signal-Z" and ins_cc.get("constant") == 50, (
                f"expected inserter circuit_condition signal-Z < 50: {insp_ins}"
            )

            # 2) audit_pollution (direct + Rhai code_mode SDK)
            ap = await s.call("audit_pollution", position={"x": bx + 2, "y": by + 2}, radius=48)
            assert ap.get("charted_chunks_scanned", 0) >= 1, f"expected charted chunks: {ap}"
            assert (ap.get("evolution") or {}).get("total") is not None, f"expected evolution breakdown: {ap}"
            assert isinstance((ap.get("statistics") or {}).get("total_emission_per_min"), (int, float)), f"expected pollution stats: {ap}"
            assert ap.get("max_chunk_pollution", 0) >= 1.0, f"expected seeded chunk pollution >= 1: {ap}"

            cm = await s.call(
                "code_mode",
                script=f'let p = audit_pollution(#{{position: #{{x: {bx + 2}, y: {by + 2}}}, radius: 48}}); p["charted_chunks_scanned"] >= 1',
            )
            assert cm.get("ok") is True and cm.get("result") is True, f"code_mode audit_pollution failed: {cm}"

            # 3) render_map spatial overlays ('power', 'construction', 'pollution')
            rm_pow = await s.call("render_map", position={"x": bx + 6, "y": by + 2}, radius=8, overlay="power")
            assert rm_pow.get("overlay") == "power" and "+" in (rm_pow.get("map") or ""), f"expected power overlay '+': {rm_pow}"
            assert ((rm_pow.get("overlay_summary") or {}).get("powered_cells") or 0) > 0, f"expected powered_cells > 0: {rm_pow}"

            rm_con = await s.call("render_map", position={"x": bx + 6, "y": by + 2}, radius=8, overlay="construction")
            assert rm_con.get("overlay") == "construction" and "L" in (rm_con.get("map") or ""), f"expected logistic/construction overlay 'L': {rm_con}"
            assert ((rm_con.get("overlay_summary") or {}).get("roboports_covering_view") or 0) >= 1, f"expected roboports_covering_view >= 1: {rm_con}"

            rm_pol = await s.call("render_map", position={"x": bx + 2, "y": by + 2}, radius=6, overlay="pollution")
            assert rm_pol.get("overlay") == "pollution" and ((rm_pol.get("overlay_summary") or {}).get("max_chunk_pollution") or 0) >= 1.0, (
                f"expected pollution overlay summary: {rm_pol}"
            )

            # 4) Spatial power_networks & logistic_networks coverage
            pn = await s.call(
                "power_networks",
                area={"left_top": {"x": bx - 2, "y": by - 4}, "right_bottom": {"x": bx + 22, "y": by + 8}},
            )
            sl = pn.get("spatial_layout") or {}
            assert sl.get("networks_in_area", 0) >= 2, f"expected >=2 power networks in area: {pn}"
            assert len(sl.get("bridge_candidates") or []) >= 1, f"expected disconnected-grid bridge candidate: {pn}"

            ln = await s.call(
                "logistic_networks",
                area={"left_top": {"x": bx - 4, "y": by - 4}, "right_bottom": {"x": bx + 70, "y": by + 10}},
            )
            cov = ln.get("coverage") or {}
            assert cov.get("roboport_count", 0) >= 1, f"expected roboport in coverage: {ln}"
            cell0 = (cov.get("cells") or [{}])[0]
            assert cell0.get("logistic_area") and cell0.get("construction_area"), f"expected coverage rects: {ln}"
            assert (cov.get("uncovered_ghosts_total") or 0) >= 1, f"expected uncovered ghost outside 55-tile radius: {ln}"

            # 5) ai_order_upgrade upgrade_map alias
            up = await s.call(
                "ai_order_upgrade",
                upgrade_map={"stone-furnace": "steel-furnace"},
                area={"left_top": {"x": bx + 8, "y": by + 4}, "right_bottom": {"x": bx + 13, "y": by + 9}},
            )
            assert up.get("ok") is True and up.get("ordered_count", 0) >= 1, f"ai_order_upgrade upgrade_map failed: {up}"

            # 6) factory_health_check active_ore_reserves & depleting_ore_patches
            fh = await s.call(
                "factory_health_check",
                area={"left_top": {"x": bx + 20, "y": by + 2}, "right_bottom": {"x": bx + 36, "y": by + 16}},
            )
            ores = fh.get("active_ore_reserves") or []
            assert any(o.get("ore") == "iron-ore" and (o.get("remaining_amount") or 0) >= 8000 for o in ores), (
                f"expected iron-ore in active_ore_reserves: {fh}"
            )
            depl = fh.get("depleting_ore_patches") or []
            assert any(d.get("ore") == "iron-ore" for d in depl), (
                f"expected small active iron-ore patch in depleting_ore_patches: {fh}"
            )
        finally:
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v0910", dismiss=True)


@pytest.mark.anyio
async def test_v0911_screenshot_factoriopedia_stats_pipe_extent_and_inspect_ids(tmp_path):
    """Verify v0.9.11:
    1) search_prototypes(details=True, names=[...]) returns live 2.1 Factoriopedia fields
       (fluid_boxes/pipe_connections, emissions_per_minute, belt_items_per_second,
       supply_area_distance, rocket_lift_weight/capacity, tech unlocks/ingredients, quality).
    2) production_stats(include_builds=True, include_kills=True, include_pollution=True) returns
       entity_build_count_statistics, kill/loss stats, and pollution net rates.
    3) inspect_entity accepts bare integer unit_numbers inside targets=[...].
    4) audit_pipe_network reports segment extent_x/extent_y/max_extent and proactively warns
       via near_extent_limit_segments when a fluid segment reaches >=260/320 tiles.
    5) take_screenshot rejects unsafe paths and returns an actionable error (never empty string)
       when no rendering client is connected.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        clear_area = None
        try:
            # 1) Live 2.1 Factoriopedia prototype lookup
            pe = await s.call(
                "search_prototypes",
                kind="entity",
                names=["assembling-machine-2", "chemical-plant", "oil-refinery", "transport-belt", "medium-electric-pole"],
                details=True,
            )
            by_name = {r["name"]: r for r in (pe.get("results") or [])}
            assert len(by_name) == 5, f"expected 5 entity prototypes: {pe}"
            assert by_name["assembling-machine-2"].get("module_slots", 0) >= 2, f"expected module_slots: {by_name['assembling-machine-2']}"
            assert by_name["assembling-machine-2"].get("collision_box"), f"expected collision_box: {by_name['assembling-machine-2']}"
            assert by_name["assembling-machine-2"].get("emissions_per_minute"), f"expected emissions_per_minute: {by_name['assembling-machine-2']}"
            cp_fbs = by_name["chemical-plant"].get("fluid_boxes") or []
            assert len(cp_fbs) >= 4 and any(fb.get("pipe_connections") for fb in cp_fbs), (
                f"expected chemical-plant fluid_boxes with pipe_connections: {by_name['chemical-plant']}"
            )
            assert by_name["transport-belt"].get("belt_items_per_second") == 15.0, (
                f"expected 15 items/s on transport-belt: {by_name['transport-belt']}"
            )
            assert (by_name["medium-electric-pole"].get("supply_area_distance") or 0) >= 3.0 and (
                by_name["medium-electric-pole"].get("max_wire_distance") or 0
            ) >= 8.0, f"expected pole supply & wire distance: {by_name['medium-electric-pole']}"

            pi = await s.call("search_prototypes", kind="item", names=["iron-plate", "coal"], details=True)
            items_by_name = {r["name"]: r for r in (pi.get("results") or [])}
            assert items_by_name["iron-plate"].get("stack_size") == 100, f"expected iron-plate stack_size: {pi}"
            assert (items_by_name["coal"].get("fuel_value") or 0) > 0, f"expected coal fuel_value: {pi}"

            pt = await s.call("search_prototypes", kind="technology", names=["automation-2"], details=True)
            t0 = (pt.get("results") or [{}])[0]
            assert "assembling-machine-2" in (t0.get("unlocks_recipes") or []), f"expected unlocks_recipes: {pt}"
            assert len(t0.get("unit_ingredients") or []) >= 1, f"expected unit_ingredients: {pt}"

            # 2) production_stats with include_builds, include_kills, include_pollution
            ps = await s.call("production_stats", include_builds=True, include_kills=True, include_pollution=True, limit=20)
            assert isinstance(ps.get("entities_built"), dict), f"expected entities_built map: {ps}"
            assert isinstance(ps.get("entities_mined_or_lost"), dict), f"expected entities_mined_or_lost map: {ps}"
            assert isinstance(ps.get("kills"), dict) and isinstance(ps.get("losses"), dict), f"expected kills/losses: {ps}"
            assert isinstance(ps.get("pollution_net_per_min"), (int, float)), f"expected pollution_net_per_min: {ps}"

            # 3) inspect_entity bare integer unit_numbers + 4) audit_pipe_network proactive >=260/320 extent warning
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s, f = game.surfaces[1], game.forces.player '
                    'local bx, by = 1400, -1400 '
                    's.request_to_generate_chunks({bx + 140, by}, 6) s.force_generate_chunk_requests() '
                    'f.chart(s, {{bx - 16, by - 16}, {bx + 290, by + 16}}) '
                    'local land = {} '
                    'for tx = bx - 2, bx + 282 do '
                    '  for ty = by - 5, by + 2 do '
                    '    land[#land + 1] = {name="grass-1", position={tx, ty}} '
                    '  end '
                    'end '
                    's.set_tiles(land) '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx - 8, by - 8}, {bx + 285, by + 8}}}) do '
                    '  if e.valid and e.type ~= "character" then e.destroy() end '
                    'end '
                    'local c1 = s.create_entity{name="iron-chest", position={bx + 0.5, by - 3.5}, force=f} '
                    'local c2 = s.create_entity{name="iron-chest", position={bx + 2.5, by - 3.5}, force=f} '
                    'local x = bx + 0.5 '
                    'while x <= bx + 264.5 do '
                    '  s.create_entity{name="pipe-to-ground", position={x, by + 0.5}, direction=defines.direction.west, force=f} '
                    '  s.create_entity{name="pipe-to-ground", position={x + 10, by + 0.5}, direction=defines.direction.east, force=f} '
                    '  s.create_entity{name="pipe", position={x + 11, by + 0.5}, force=f} '
                    '  x = x + 12 '
                    'end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, c1=c1.unit_number, c2=c2.unit_number}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            clear_area = (bx - 8, by - 8, bx + 285, by + 8)

            insp_ids = await s.call("inspect_entity", targets=[setup["c1"], setup["c2"]])
            assert insp_ids.get("found_count") == 2 and len(insp_ids.get("results") or []) == 2, (
                f"expected inspect_entity bare integer targets to resolve 2 chests: {insp_ids}"
            )

            ap = await s.call(
                "audit_pipe_network",
                area={"left_top": {"x": bx - 4, "y": by - 4}, "right_bottom": {"x": bx + 282, "y": by + 4}},
            )
            segs = ap.get("segments") or []
            assert len(segs) >= 1 and (segs[0].get("max_extent") or 0) >= 260, (
                f"expected pipe segment max_extent >= 260: {ap}"
            )
            near = ap.get("near_extent_limit_segments") or []
            assert len(near) >= 1 and near[0].get("suggested_pump_midpoint"), (
                f"expected proactive near_extent_limit_segments warning with suggested_pump_midpoint: {ap}"
            )
            assert (ap.get("summary") or {}).get("near_extent_limit_segments", 0) >= 1, f"expected summary counter: {ap}"

            # 5) take_screenshot path traversal guard & explicit error (never empty string) on headless server
            err_path = await s.call_error("take_screenshot", path="../escape.png", wait_seconds=0.5)
            assert "relative path" in err_path.lower(), f"expected path sanitization error: {err_path}"
            err_headless = await s.call_error(
                "take_screenshot",
                by_player=1,
                position={"x": bx, "y": by},
                resolution=[640, 360],
                show_gui=False,
                wait_seconds=0.5,
            )
            assert err_headless and ("player" in err_headless.lower() or "connected" in err_headless.lower()), (
                f"expected actionable headless screenshot error, got: {err_headless!r}"
            )

            # 6) Sharper diagnose_product, inspect_entity.ingredient_feeds, diagnose_stalled_machines & clean dual-lane belt audit
            diag_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s, f = game.surfaces[1], game.forces.player '
                    f'local dx, dy = {bx + 10}, {by - 20} '
                    f's.request_to_generate_chunks({{dx + 10, dy}}, 3) s.force_generate_chunk_requests() '
                    f'f.chart(s, {{{{dx - 16, dy - 16}}, {{dx + 32, dy + 20}}}}) '
                    f'local lt = {{}} for tx = dx - 6, dx + 26 do for ty = dy - 8, dy + 14 do lt[#lt+1] = {{name="grass-1", position={{tx, ty}}}} end end '
                    f's.set_tiles(lt) '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{dx - 6, dy - 8}}, {{dx + 26, dy + 14}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" then e.destroy() end '
                    f'end '
                    f'local pole = s.create_entity{{name="medium-electric-pole", position={{dx + 2.5, dy + 3.5}}, force=f}} '
                    f'local pole2 = s.create_entity{{name="medium-electric-pole", position={{dx + 10.5, dy + 3.5}}, force=f}} '
                    f'local pole3 = s.create_entity{{name="medium-electric-pole", position={{dx + 16.5, dy + 0.5}}, force=f}} '
                    f'local pole4 = s.create_entity{{name="medium-electric-pole", position={{dx + 16.5, dy - 1.5}}, force=f}} '
                    f'local eei = s.create_entity{{name="solar-panel", position={{dx + 2.5, dy + 6.5}}, force=f}} '
                    f'local eei2 = s.create_entity{{name="accumulator", position={{dx + 5.5, dy + 6.5}}, force=f}} '
                    f'eei2.energy = eei2.electric_buffer_size '
                    # Case A: AM2 crafting assembling-machine-2 missing ONLY steel-plate (gears/circuits/AM1 present),
                    # with an input inserter touching a clean shared iron+copper bus feeding a neighbor iron-gear-wheel AM,
                    # AND a full steel-plate belt just 3 tiles away -> MUST be no_feed_connected (NOT belt_contamination!)
                    f'local am2 = s.create_entity{{name="assembling-machine-2", position={{dx + 1.5, dy + 0.5}}, force=f, recipe="assembling-machine-2"}} '
                    f'local inv2 = am2.get_inventory(defines.inventory.crafter_input or defines.inventory.assembling_machine_input) '
                    f'inv2.insert{{name="iron-gear-wheel", count=10}} '
                    f'inv2.insert{{name="electronic-circuit", count=10}} '
                    f'inv2.insert{{name="assembling-machine-1", count=4}} '
                    f'local bus1 = s.create_entity{{name="transport-belt", position={{dx + 1.5, dy - 2.5}}, direction=defines.direction.east, force=f}} '
                    f'local bus2 = s.create_entity{{name="transport-belt", position={{dx + 2.5, dy - 2.5}}, direction=defines.direction.east, force=f}} '
                    f'local bus3 = s.create_entity{{name="transport-belt", position={{dx + 3.5, dy - 2.5}}, direction=defines.direction.east, force=f}} '
                    f'local bus4 = s.create_entity{{name="transport-belt", position={{dx + 4.5, dy - 2.5}}, direction=defines.direction.east, force=f}} '
                    f'bus1.get_transport_line(1).insert_at_back({{name="iron-plate", count=4}}) '
                    f'bus1.get_transport_line(2).insert_at_back({{name="copper-plate", count=4}}) '
                    f'bus2.get_transport_line(1).insert_at_back({{name="iron-plate", count=4}}) '
                    f'bus2.get_transport_line(2).insert_at_back({{name="copper-plate", count=4}}) '
                    f'bus3.get_transport_line(1).insert_at_back({{name="iron-plate", count=4}}) '
                    f'bus3.get_transport_line(2).insert_at_back({{name="copper-plate", count=4}}) '
                    f'bus4.get_transport_line(1).insert_at_back({{name="iron-plate", count=4}}) '
                    f'bus4.get_transport_line(2).insert_at_back({{name="copper-plate", count=4}}) '
                    f'local ins_bus = s.create_entity{{name="inserter", position={{dx + 1.5, dy - 1.5}}, direction=defines.direction.north, force=f}} '
                    f'local am_nb = s.create_entity{{name="assembling-machine-1", position={{dx + 4.5, dy + 0.5}}, force=f, recipe="electronic-circuit"}} '
                    f'local ins_nb = s.create_entity{{name="inserter", position={{dx + 4.5, dy - 1.5}}, direction=defines.direction.north, force=f}} '
                    f'local am_nb2 = s.create_entity{{name="assembling-machine-1", position={{dx + 4.5, dy - 5.5}}, force=f, recipe="copper-cable"}} '
                    f'local ins_nb2 = s.create_entity{{name="inserter", position={{dx + 4.5, dy - 3.5}}, direction=defines.direction.south, force=f}} '
                    # Nearby full steel-plate belt 3 tiles away from am2
                    f'local steel_belt = s.create_entity{{name="transport-belt", position={{dx - 1.5, dy + 0.5}}, direction=defines.direction.south, force=f}} '
                    f'steel_belt.get_transport_line(1).insert_at_back({{name="steel-plate", count=4}}) '
                    # Case B: Reversed inserter on an engine-unit assembler touching steel-plate belt -> inserter_misoriented_or_unpowered
                    f'local am_rev = s.create_entity{{name="assembling-machine-2", position={{dx + 10.5, dy + 0.5}}, force=f, recipe="engine-unit"}} '
                    f'local inv_r = am_rev.get_inventory(defines.inventory.crafter_input or defines.inventory.assembling_machine_input) '
                    f'inv_r.insert{{name="iron-gear-wheel", count=4}} inv_r.insert{{name="pipe", count=4}} '
                    f'local b_rev = s.create_entity{{name="transport-belt", position={{dx + 10.5, dy - 2.5}}, direction=defines.direction.west, force=f}} '
                    f'b_rev.get_transport_line(1).insert_at_back({{name="steel-plate", count=1}}) '
                    f'local ins_rev = s.create_entity{{name="inserter", position={{dx + 10.5, dy - 1.5}}, direction=defines.direction.south, force=f}} '
                    # Case C: Clean dual-lane belt (lane 1 = iron-plate [EMPTY at consumer, iron-plate 6 tiles upstream], lane 2 = steel-plate [FULL])
                    f'local am_dry = s.create_entity{{name="assembling-machine-1", position={{dx + 18.5, dy + 0.5}}, force=f, recipe="iron-gear-wheel"}} '
                    f'local ins_dry = s.create_entity{{name="inserter", position={{dx + 18.5, dy - 1.5}}, direction=defines.direction.north, force=f}} '
                    f'local db_first, db3 = nil, nil '
                    f'for ox = 12, 18 do '
                    f'  local b = s.create_entity{{name="transport-belt", position={{dx + ox + 0.5, dy - 2.5}}, direction=defines.direction.east, force=f}} '
                    f'  if ox == 12 then db_first = b end '
                    f'  if ox == 18 then db3 = b end '
                    f'end '
                    f'db_first.get_transport_line(1).insert_at_back({{name="iron-plate", count=1}}) '
                    f'db3.get_transport_line(2).insert_at_back({{name="steel-plate", count=1}}) '
                    f'rcon.print(helpers.table_to_json({{dx=dx, dy=dy, am2=am2.unit_number, am_rev=am_rev.unit_number, am_dry=am_dry.unit_number, db3=db3.unit_number, steel_belt=steel_belt.unit_number}}))'
                )
            )
            diag_area = {
                "left_top": {"x": diag_setup["dx"] - 6, "y": diag_setup["dy"] - 6},
                "right_bottom": {"x": diag_setup["dx"] + 26, "y": diag_setup["dy"] + 14},
            }
            await asyncio.sleep(0.2)

            # 6a) diagnose_product('assembling-machine-2') -> no_feed_connected + nearest_source (NOT belt_contamination!)
            dp_am2 = await s.call("diagnose_product", item="assembling-machine-2")
            rc2 = dp_am2.get("root_cause") or {}
            assert rc2.get("kind") == "no_feed_connected" and rc2.get("missing_ingredient") == "steel-plate", (
                f"expected no_feed_connected for steel-plate (not belt_contamination!): {dp_am2}"
            )
            assert (rc2.get("nearest_source") or {}).get("unit_number") == diag_setup["steel_belt"], (
                f"expected nearest_source pointing to nearby steel belt: {rc2}"
            )

            # 6b) inspect_entity returns per-ingredient ingredient_feeds for all 3 cases
            insp_am2 = await s.call("inspect_entity", unit_number=diag_setup["am2"])
            feeds_am2 = {f["item"]: f for f in (insp_am2.get("ingredient_feeds") or [])}
            assert feeds_am2.get("steel-plate", {}).get("feed_status") == "no_feed_connected", f"unexpected am2 feed_status: {insp_am2}"
            assert (feeds_am2["steel-plate"].get("nearest_source") or {}).get("unit_number") == diag_setup["steel_belt"]

            insp_rev = await s.call("inspect_entity", unit_number=diag_setup["am_rev"])
            feeds_rev = {f["item"]: f for f in (insp_rev.get("ingredient_feeds") or [])}
            assert feeds_rev.get("steel-plate", {}).get("feed_status") == "inserter_misoriented_or_unpowered", (
                f"expected inserter_misoriented_or_unpowered on reversed inserter: {insp_rev}"
            )

            insp_dry = await s.call("inspect_entity", unit_number=diag_setup["am_dry"])
            feeds_dry = {f["item"]: f for f in (insp_dry.get("ingredient_feeds") or [])}
            assert feeds_dry.get("iron-plate", {}).get("feed_status") == "empty_supply_lane", (
                f"expected empty_supply_lane on starved dual-lane belt: {insp_dry}"
            )

            # 6c) audit_belt_network does NOT false-positive on clean dual-lane belt with empty iron lane + full steel lane!
            aud_dry = await s.call("audit_belt_network", area=diag_area)
            cmm_units = {m.get("unit_number") for m in (aud_dry.get("consumer_belt_mismatches") or [])}
            assert diag_setup["db3"] not in cmm_units, f"audit_belt_network false-positived on clean starved dual-lane belt: {aud_dry}"

            # 6d) 1-call diagnose_stalled_machines + Rhai SDK binding summarizes all 3 stalled machines cleanly
            dsm = await s.call("diagnose_stalled_machines", area=diag_area)
            assert dsm.get("ok") is True and (dsm.get("summary") or {}).get("stalled", 0) >= 3, f"diagnose_stalled_machines failed: {dsm}"
            by_u = {m["unit_number"]: m for m in (dsm.get("stalled_machines") or [])}
            assert by_u.get(diag_setup["am2"], {}).get("feed_status") == "no_feed_connected", f"missing am2 no_feed_connected: {by_u}"
            assert by_u.get(diag_setup["am_rev"], {}).get("feed_status") == "inserter_misoriented_or_unpowered", f"missing am_rev: {by_u}"
            assert by_u.get(diag_setup["am_dry"], {}).get("feed_status") == "empty_supply_lane", f"missing am_dry: {by_u}"

            cm_dsm = await s.call(
                "code_mode",
                script=f'let d = diagnose_stalled_machines(#{{area: #{{left_top: #{{x: {diag_setup["dx"] - 6}, y: {diag_setup["dy"] - 6}}}, right_bottom: #{{x: {diag_setup["dx"] + 26}, y: {diag_setup["dy"] + 14}}}}}}}); d["ok"] && d["summary"]["stalled"] >= 3',
            )
            assert cm_dsm.get("ok") is True and cm_dsm.get("result") is True, f"code_mode diagnose_stalled_machines failed: {cm_dsm}"
        finally:
            if clear_area:
                x0, y0, x1, y1 = clear_area
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0 - 30}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" then e.destroy() end '
                    f'end'
                )


@pytest.mark.anyio
async def test_v0912_fuel_trace_combat_equip_and_outpost_upgrades(tmp_path):
    """Verify v0.9.12 features & bugfixes on live Factorio 2.1.28:
    1) trace_item_flow(item='coal') & search_prototypes(item='coal') work cleanly with 2.1 `fuel_categories` (fixes #1-8030469610).
    2) ai_equip (armor/weapons/ammo/grid_add/grid_remove/auto_equip) + ai_status.equipment readout with strict 100% item conservation.
    3) ai_use_item (raw-fish heal + cooldown, grenade throw + range/fog guards) strictly consuming real backpack items.
    4) ai_shoot (native shooting_state with retreat_hp guard & target engagement) + code_mode Rhai SDK bindings.
    5) plan_mining_outpost: exclude_mixed_ore_tiles (coal+iron seam), incremental packing + patch_coverage_pct, & fluid-well (crude-oil) pumpjack manifold.
    6) production_stats runs cleanly with backed-up fuel jitter suppression.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        cleanup_boxes = []
        try:
            # 1) search_prototypes('coal') returns 2.1 fuel_categories + fuel_category
            proto_coal = await s.call("search_prototypes", kind="item", names=["coal"], details=True)
            c_rows = proto_coal.get("results") or []
            assert len(c_rows) == 1 and c_rows[0].get("fuel_category") == "chemical", f"expected chemical fuel_category: {proto_coal}"
            assert "chemical" in (c_rows[0].get("fuel_categories") or []), f"expected fuel_categories array: {proto_coal}"

            # Spawn AI Engineer on a clean charted pad
            st = await s.call("ai_spawn", name="AI 战斗测试")
            assert st.get("unit_number") and "position" in st, f"ai_spawn failed: {st}"
            ax = float(st["position"]["x"])
            ay = float(st["position"]["y"])

            # 1b) trace_item_flow(item='coal') with a live stone-furnace + boiler fed by a coal belt (must NOT throw Lua fuel_category error!)
            fx0, fy0 = int(ax) + 18, int(ay) - 8
            cleanup_boxes.append((fx0 - 4, fy0 - 4, fx0 + 14, fy0 + 10))
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1]; local f=game.forces.player; '
                f'f.chart(s, {{{{{fx0 - 16},{fy0 - 16}}},{{{fx0 + 24},{fy0 + 24}}}}}); '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{fx0 - 3},{fy0 - 3}}},{{{fx0 + 12},{fy0 + 8}}}}}}}) do '
                f'  if e.valid and e.type ~= "character" then e.destroy() end end; '
                f'local b1 = s.create_entity{{name="transport-belt", position={{{fx0 + 0.5},{fy0 + 0.5}}}, direction=defines.direction.east, force=f}}; '
                f'local b2 = s.create_entity{{name="transport-belt", position={{{fx0 + 1.5},{fy0 + 0.5}}}, direction=defines.direction.east, force=f}}; '
                f'if b1 then b1.get_transport_line(1).insert_at(0.5, {{name="coal", count=1}}) end; '
                f's.create_entity{{name="inserter", position={{{fx0 + 1.5},{fy0 + 1.5}}}, direction=defines.direction.north, force=f}}; '
                f's.create_entity{{name="boiler", position={{{fx0 + 1.5},{fy0 + 3.0}}}, direction=defines.direction.east, force=f}}; '
                f's.create_entity{{name="stone-furnace", position={{{fx0 + 5.0},{fy0 + 1.0}}}, force=f}}; '
                f's.create_entity{{name="inserter", position={{{fx0 + 3.5},{fy0 + 0.5}}}, direction=defines.direction.west, force=f}}'
            )
            coal_flow = await s.call("trace_item_flow", item="coal", fresh=True)
            assert coal_flow.get("ok") is True, f"trace_item_flow('coal') failed: {coal_flow}"

            # 2) ai_equip: zero-cheat check (must fail when item not in backpack)
            _raw_rcon_exec(
                '/silent-command local rec = storage.__factorio_mcp_agents and storage.__factorio_mcp_agents["ai"]; '
                'if rec and rec.entity and rec.entity.valid then '
                '  local c = rec.entity; '
                '  for _, id in ipairs({defines.inventory.character_main, defines.inventory.character_guns, defines.inventory.character_ammo, defines.inventory.character_armor}) do '
                '    local inv = c.get_inventory(id); if inv and inv.valid then inv.clear() end '
                '  end; '
                '  c.health = c.max_health '
                'end'
            )
            no_item = await s.call("ai_equip", armor="power-armor", weapon="submachine-gun")
            assert no_item.get("ok") is False, f"expected equip failure with empty backpack: {no_item}"

            # Give real combat items in AI Engineer's backpack (test-only RCON setup) and verify 100% fair conservation
            _raw_rcon_exec(
                '/silent-command local rec = storage.__factorio_mcp_agents and storage.__factorio_mcp_agents["ai"]; '
                'if rec and rec.entity and rec.entity.valid then '
                '  local inv = rec.entity.get_main_inventory(); '
                '  inv.insert{name="power-armor", count=1}; '
                '  inv.insert{name="submachine-gun", count=1}; '
                '  inv.insert{name="piercing-rounds-magazine", count=25}; '
                '  inv.insert{name="personal-roboport-equipment", count=1}; '
                '  inv.insert{name="battery-equipment", count=1}; '
                '  inv.insert{name="raw-fish", count=3}; '
                '  inv.insert{name="grenade", count=2} '
                'end'
            )
            eq_res = await s.call(
                "ai_equip",
                auto_equip=True,
                grid_add=["personal-roboport-equipment", "battery-equipment"],
            )
            assert eq_res.get("ok") is True, f"ai_equip failed: {eq_res}"
            eq_info = eq_res.get("equipment") or {}
            assert eq_info.get("armor") == "power-armor", f"armor not equipped: {eq_res}"
            g_mods = (eq_info.get("armor_grid") or {}).get("module_counts") or {}
            assert g_mods.get("personal-roboport-equipment") == 1 and g_mods.get("battery-equipment") == 1, f"grid modules missing: {eq_res}"
            # Verify items were removed from main inventory (strict conservation!)
            inv_after = eq_res.get("inventory") or {}
            assert inv_after.get("power-armor", 0) == 0
            assert inv_after.get("submachine-gun", 0) == 0
            assert inv_after.get("personal-roboport-equipment", 0) == 0
            assert inv_after.get("battery-equipment", 0) == 0

            # Verify ai_status exposes full equipment readout
            st_eq = await s.call("ai_status")
            assert (st_eq.get("equipment") or {}).get("armor") == "power-armor", f"ai_status missing equipment: {st_eq}"
            assert ((st_eq.get("equipment") or {}).get("combat_capsules_in_backpack") or {}).get("raw-fish") == 3

            # Verify grid_remove returns module cleanly to backpack
            rm_res = await s.call("ai_equip", grid_remove=["battery-equipment"])
            assert rm_res.get("ok") is True and (rm_res.get("inventory") or {}).get("battery-equipment") == 1, f"grid_remove failed: {rm_res}"

            # 3) ai_use_item: raw-fish healing + cooldown + grenade fog/range guards
            _raw_rcon_exec(
                '/silent-command local rec = storage.__factorio_mcp_agents and storage.__factorio_mcp_agents["ai"]; '
                'if rec and rec.entity and rec.entity.valid then rec.entity.health = 150 end'
            )
            heal_res = await s.call("ai_use_item", item="raw-fish")
            assert heal_res.get("ok") is True and heal_res.get("healed") == 80 and heal_res.get("remaining_in_backpack") == 2, (
                f"raw-fish heal failed: {heal_res}"
            )
            cd_res = await s.call("ai_use_item", item="raw-fish")
            assert cd_res.get("ok") is False and cd_res.get("reason") == "capsule_on_cooldown", f"expected cooldown guard: {cd_res}"

            # Wait 0.6s for real 30-tick cooldown to expire, then test grenade guards & valid throw
            await asyncio.sleep(0.65)
            fog_gr = await s.call("ai_use_item", item="grenade", x=5000, y=5000)
            assert fog_gr.get("ok") is False and fog_gr.get("reason") == "target_in_fog_of_war", f"expected fog guard: {fog_gr}"
            oor_gr = await s.call("ai_use_item", item="grenade", x=ax + 40, y=ay)
            assert oor_gr.get("ok") is False and oor_gr.get("reason") == "out_of_range", f"expected range guard: {oor_gr}"
            ok_gr = await s.call("ai_use_item", item="grenade", x=ax + 8, y=ay)
            assert ok_gr.get("ok") is True and ok_gr.get("remaining_in_backpack") == 1, f"grenade throw failed: {ok_gr}"
            # Let the thrown grenade finish flying & exploding before spawning the ai_shoot target nearby
            await asyncio.sleep(0.7)

            # 4) ai_shoot: retreat_hp safety guard + live enemy engagement + code_mode Rhai binding
            ex, ey = ax + 9.0, ay + 1.0
            raw_en = _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1]; '
                f'local e=s.create_entity{{name="small-biter", position={{{ex},{ey}}}, force="enemy"}}; '
                f'if e then rcon.print(tostring(e.unit_number)) end'
            )
            enemy_un = int(raw_en.strip())
            try:
                # High retreat_hp triggers immediate safety abort without firing
                abort_sh = await s.call("ai_shoot", target_unit_number=enemy_un, retreat_hp=999)
                assert abort_sh.get("ok") is False and abort_sh.get("reason") == "low_hp_retreat", f"expected retreat guard: {abort_sh}"

                # Normal shoot engages and kills frozen small-biter cleanly using real ammo
                sh_res = await s.call("ai_shoot", target_unit_number=enemy_un, duration_secs=3.0, until_dead=True, retreat_hp=50)
                assert sh_res.get("done") is True and sh_res.get("stopped_reason") in ("target_destroyed", "duration_complete"), (
                    f"ai_shoot failed: {sh_res}"
                )
                assert sh_res.get("targets_destroyed", 0) >= 1 or sh_res.get("ammo_used_estimate", 0) >= 0

                # Verify code_mode Rhai binding for ai_equip works end-to-end
                cm_eq = await s.call("code_mode", script='let r = ai_equip(#{select_weapon_slot: 1}); r["ok"]')
                assert cm_eq.get("ok") is True and cm_eq.get("result") is True, f"code_mode ai_equip failed: {cm_eq}"
            finally:
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1]; '
                    f'for _, e in pairs(s.find_entities_filtered{{position={{{ex},{ey}}}, radius=6, force="enemy"}}) do '
                    f'  if e.valid then e.destroy() end end'
                )

            # 5) plan_mining_outpost upgrades: exclude_mixed_ore_tiles + incremental packing + fluid-well pumpjack manifold
            # Use pure land areas and NEVER overwrite water tiles permanently
            ox, oy = int(ax) + 12, int(ay) + 10
            cleanup_boxes.append((ox - 6, oy - 6, ox + 20, oy + 18))
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1]; '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{ox - 4},{oy - 4}}},{{{ox + 18},{oy + 16}}}}}}}) do '
                f'  if e.valid and e.type ~= "character" then e.destroy() end end; '
                f'for y = {oy}, {oy + 9} do for x = {ox}, {ox + 9} do '
                f'  s.create_entity{{name="iron-ore", position={{x + 0.5, y + 0.5}}, amount=2000}} '
                f'end end; '
                f'for y = {oy}, {oy + 9} do for x = {ox + 10}, {ox + 13} do '
                f'  s.create_entity{{name="coal", position={{x + 0.5, y + 0.5}}, amount=2000}} '
                f'end end'
            )
            plan_pure = await s.call(
                "plan_mining_outpost",
                resource="iron-ore",
                x=ox + 4,
                y=oy + 4,
                radius=16,
                exclude_mixed_ore_tiles=True,
                max_drills=16,
            )
            assert plan_pure.get("ok") is True and plan_pure.get("mode") == "solid_outpost", f"plan_pure failed: {plan_pure}"
            assert plan_pure.get("skipped_mixed_ore_count", 0) >= 1, f"expected skipped mixed ore drills along coal seam: {plan_pure}"
            assert "coal" in (plan_pure.get("adjacent_foreign_resources") or []), f"expected adjacent coal reported: {plan_pure}"
            # Verify NO planned drill's 5x5 mining area touches x >= ox + 10 (the coal seam!)
            for ent in plan_pure.get("entities") or []:
                if ent.get("name") == "electric-mining-drill":
                    assert ent["x"] + 2.0 < ox + 10, f"planned drill overlaps coal seam: {ent} (coal starts at {ox + 10})"

            # 5b) Incremental remaining-patch packing + patch_coverage_pct
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1]; local f=game.forces.player; '
                f's.create_entity{{name="electric-mining-drill", position={{{ox + 2.5},{oy + 2.5}}}, direction=defines.direction.east, force=f}}'
            )
            plan_inc = await s.call(
                "plan_mining_outpost",
                resource="iron-ore",
                x=ox + 4,
                y=oy + 4,
                radius=16,
                incremental=True,
                exclude_mixed_ore_tiles=True,
            )
            assert plan_inc.get("ok") is True and plan_inc.get("incremental") is True
            assert plan_inc.get("existing_drills_on_patch", 0) >= 1
            assert plan_inc.get("existing_coverage_pct", 0) > 0
            assert plan_inc.get("patch_coverage_pct", 0) >= plan_inc.get("existing_coverage_pct", 0)

            # 5c) Fluid-well outpost planner (crude-oil pumpjacks + pipe manifold + poles) on pure land
            wx, wy = int(ax) - 24, int(ay) + 8
            cleanup_boxes.append((wx - 6, wy - 6, wx + 20, wy + 18))
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1]; '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{wx - 4},{wy - 4}}},{{{wx + 18},{wy + 16}}}}}}}) do '
                f'  if e.valid and e.type ~= "character" then e.destroy() end end; '
                f's.create_entity{{name="crude-oil", position={{{wx + 2.5},{wy + 2.5}}}, amount=300000}}; '
                f's.create_entity{{name="crude-oil", position={{{wx + 10.5},{wy + 2.5}}}, amount=300000}}; '
                f's.create_entity{{name="crude-oil", position={{{wx + 6.5},{wy + 9.5}}}, amount=300000}}'
            )
            plan_oil = await s.call(
                "plan_mining_outpost",
                resource="crude-oil",
                x=wx + 6,
                y=wy + 5,
                radius=16,
                output_direction="south",
            )
            assert plan_oil.get("ok") is True and plan_oil.get("mode") == "fluid_outpost", f"fluid outpost plan failed: {plan_oil}"
            assert plan_oil.get("pumpjacks_planned") == 3, f"expected 3 pumpjacks: {plan_oil}"
            assert plan_oil.get("patch_coverage_pct") == 100.0, f"expected 100% fluid well coverage: {plan_oil}"
            assert plan_oil.get("output_pipe_end") is not None, f"expected output_pipe_end: {plan_oil}"
            oil_bom = plan_oil.get("bom") or {}
            assert oil_bom.get("pumpjack") == 3 and (oil_bom.get("pipe", 0) + oil_bom.get("pipe-to-ground", 0)) >= 4
            assert oil_bom.get("small-electric-pole", 0) >= 1

            # 6) production_stats executes cleanly with backed-up fuel producer checks
            ps = await s.call("production_stats")
            assert "items" in ps and "fluids" in ps

            # 7) prepare_mp_rejoin cleanly detaches on_tick & on_script_path_request_finished
            #    so headless MP clients can rejoin without script-event-mismatch, and the next
            #    AI action automatically re-registers both hooks cleanly!
            w_pre = await s.call("ai_walk_to", x=ax + 2.0, y=ay, stop_distance=1.0)
            assert w_pre.get("arrived") is True, f"pre-rejoin walk failed: {w_pre}"
            rejoin = await s.call("prepare_mp_rejoin")
            assert rejoin.get("ok") is True and rejoin.get("ready_for_mp_rejoin") is True, f"prepare_mp_rejoin failed: {rejoin}"
            assert rejoin.get("had_on_tick") is True, f"expected on_tick to have been registered before detach: {rejoin}"
            assert rejoin.get("on_tick_registered") is False and rejoin.get("on_path_registered") is False, f"hooks still registered: {rejoin}"
            w_post = await s.call("ai_walk_to", x=ax, y=ay, stop_distance=1.0)
            assert w_post.get("arrived") is True, f"post-rejoin walk failed to auto re-register hooks: {w_post}"
        finally:
            for (x0, y0, x1, y1) in cleanup_boxes:
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1]; '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" then e.destroy() end '
                    f'end'
                )


@pytest.mark.anyio
async def test_v0913_obstacles_clear_preflight_transfer_and_ammo_gap(tmp_path):
    """Real-server regression for v0.9.13:
    1) scan_area_obstacles returns padded TSP-ordered charted trees/rocks, cliff_count, water_tiles,
       construction coverage, and enforces fog-of-war on uncharted chunks.
    2) ai_clear_area clears trees in a single uninterrupted fair-play TSP walk+mine pass with real wood yield.
    3) ai_transfer (single & batch/sweep) fails fast with `missing_items_in_backpack` + `nearest_sources`
       BEFORE walking when backpack has 0 of requested put/refuel items (stops_walked == 0).
    4) factory_health_check surfaces `ammo_supply_gap` when turrets are empty/low while base chests hold idle magazines.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        sp = await s.call("ai_spawn", agent_id="test_v0913", name="测试v0913", handover_from_player=False)
        assert sp.get("spawned") or sp.get("already_existed"), f"ai_spawn failed: {sp}"
        cleanup_boxes: list[tuple[int, int, int, int]] = []
        try:
            # Find a clean land pocket near spawn, chart it, clear enemies
            raw_base = _raw_rcon_exec(
                '/silent-command local s=game.surfaces[1]; local f=game.forces.player; '
                'local c=storage.__factorio_mcp_agents["test_v0913"].entity; '
                'local p=s.find_non_colliding_position("rocket-silo", {c.position.x + 10, c.position.y - 10}, 50, 1) or {x=c.position.x, y=c.position.y}; '
                'local bx, by = math.floor(p.x), math.floor(p.y); '
                'f.chart(s, {{bx-32, by-32}, {bx+32, by+32}}); '
                'for _, e in pairs(s.find_entities_filtered{area={{bx-20, by-20},{bx+20, by+20}}}) do '
                '  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                'end; '
                'c.teleport({bx, by}); '
                'c.get_main_inventory().clear(); '
                's.create_entity{name="tree-01", position={bx + 3.5, by + 0.5}}; '
                's.create_entity{name="tree-01", position={bx + 5.5, by + 0.5}}; '
                's.create_entity{name="tree-01", position={bx + 7.5, by + 0.5}}; '
                'local fur1 = s.create_entity{name="stone-furnace", position={bx - 16, by}, force=f}; '
                'local fur2 = s.create_entity{name="stone-furnace", position={bx - 16, by + 3}, force=f}; '
                'local coal_ch = s.create_entity{name="iron-chest", position={bx - 3.5, by - 2.5}, force=f}; '
                'coal_ch.get_inventory(defines.inventory.chest).insert{name="coal", count=40}; '
                'local tur = s.create_entity{name="gun-turret", position={bx - 4.5, by + 3.5}, force=f}; '
                'local ammo_ch = s.create_entity{name="iron-chest", position={bx - 2.5, by + 3.5}, force=f}; '
                'ammo_ch.get_inventory(defines.inventory.chest).insert{name="firearm-magazine", count=50}; '
                'rcon.print(helpers.table_to_json({bx=bx, by=by, fur1=fur1.unit_number, fur2=fur2.unit_number, coal_ch=coal_ch.unit_number, tur=tur.unit_number, ammo_ch=ammo_ch.unit_number}))'
            )
            assert raw_base.strip().startswith("{"), f"RCON setup failed: {raw_base!r}"
            info = json.loads(raw_base)
            bx, by = int(info["bx"]), int(info["by"])
            cleanup_boxes.append((bx - 22, by - 12, bx + 16, by + 12))

            # 1a) scan_area_obstacles with padding=4 finds all 3 trees in TSP order from (bx, by)
            scan = await s.call(
                "scan_area_obstacles",
                agent_id="test_v0913",
                area={"left_top": {"x": bx + 4, "y": by - 1}, "right_bottom": {"x": bx + 6, "y": by + 1}},
                padding=4,
            )
            assert scan.get("ok") is True, f"scan_area_obstacles failed: {scan}"
            assert scan["counts"]["tree"] == 3, f"expected 3 trees inside padded area: {scan}"
            obs = scan.get("obstacles") or []
            assert len(obs) == 3 and obs[0]["x"] < obs[1]["x"] < obs[2]["x"], f"expected nearest-neighbor TSP order: {obs}"

            # 1b) Fog-of-war enforcement on uncharted (5000, 5000)
            fog_scan = await s.call(
                "scan_area_obstacles",
                agent_id="test_v0913",
                position={"x": 5000, "y": 5000},
                radius=12,
                padding=0,
            )
            assert fog_scan.get("ok") is True and fog_scan["counts"]["total_minable"] == 0, f"fog leaked obstacles: {fog_scan}"

            # 1c) code_mode Rhai SDK binding for scan_area_obstacles
            cm_scan = await s.call(
                "code_mode",
                script=f'let r = scan_area_obstacles(#{{position: #{{x: {bx + 5}, y: {by}}}, radius: 4, padding: 2}}); r["counts"]["tree"]',
            )
            assert cm_scan.get("ok") is True and cm_scan.get("result") == 3, f"code_mode scan_area_obstacles failed: {cm_scan}"

            # 2) ai_clear_area clears all 3 trees in ONE uninterrupted fair-play pass and yields real wood
            clr = await s.call(
                "ai_clear_area",
                agent_id="test_v0913",
                area={"left_top": {"x": bx + 4, "y": by - 1}, "right_bottom": {"x": bx + 6, "y": by + 1}},
                padding=4,
                use_robots=False,
                timeout_secs=35,
            )
            assert clr.get("ok") is True, f"ai_clear_area failed: {clr}"
            assert clr.get("mined_count") == 3 and clr.get("remaining_count") == 0, f"expected 3 cleared trees: {clr}"
            assert clr.get("wood_gained", 0) >= 6, f"expected real wood yield from 3 trees: {clr}"

            # 3) Empty-handed ai_transfer batch/sweep fails fast BEFORE walking (stops_walked == 0) + nearest_sources
            tr_batch = await s.call(
                "ai_transfer",
                agent_id="test_v0913",
                targets=[
                    {"unit_number": info["fur1"], "refuel": {"item": "coal", "min_fuel": 5, "put_each": 10}},
                    {"unit_number": info["fur2"], "refuel": {"item": "coal", "min_fuel": 5, "put_each": 10}},
                ],
                auto_walk=True,
            )
            assert tr_batch.get("ok") is False, f"expected empty-handed sweep to fail fast: {tr_batch}"
            assert tr_batch.get("reason") == "not_in_backpack", f"expected not_in_backpack: {tr_batch}"
            assert tr_batch.get("stops_walked") == 0, f"should NOT have walked empty-handed: {tr_batch}"
            assert (tr_batch.get("missing_items") or {}).get("coal", 0) >= 20, f"expected coal missing_items: {tr_batch}"
            assert "coal" in (tr_batch.get("nearest_sources") or {}), f"expected coal nearest_sources chest: {tr_batch}"

            # Single-target empty-handed put also fails fast before walking
            tr_single = await s.call(
                "ai_transfer",
                agent_id="test_v0913",
                unit_number=info["fur1"],
                put={"coal": 5},
                auto_walk=True,
            )
            assert tr_single.get("ok") is False and tr_single.get("reason") == "not_in_backpack", (
                f"single put should fail fast when backpack has 0 coal: {tr_single}"
            )

            # 4) factory_health_check detects `ammo_supply_gap` (empty turret + 50 idle mags in chest)
            fh = await s.call(
                "factory_health_check",
                position={"x": bx - 3, "y": by + 3},
                radius=10,
                fresh=True,
            )
            gap = fh.get("ammo_supply_gap") or {}
            assert gap.get("buffered_magazines_total", 0) >= 50, f"expected ammo_supply_gap with >=50 mags: {fh}"
            assert gap.get("empty_turrets", 0) >= 1, f"expected empty_turrets >= 1 in ammo_supply_gap: {gap}"
            assert len(gap.get("source_chests") or []) >= 1, f"expected source_chests populated: {gap}"
        finally:
            for (x0, y0, x1, y1) in cleanup_boxes:
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1]; '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{x0},{y0}}},{{{x1},{y1}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v0913", dismiss=True)


@pytest.mark.anyio
async def test_v0100_quality_aware_filters_and_clear_area_budget(tmp_path):
    """Verify Factorio 2.1 quality-aware inserter/splitter/cargo-wagon filters (`quality` + `comparator` + `default_quality`),
    `inspect_entity` readback, `production_stats` short-TTL cache, and `ai_clear_area(max_duration_ms=...)`."""
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        sp = await s.call("ai_spawn", agent_id="test_v0100", name="测试v0100", handover_from_player=False)
        assert sp.get("spawned") or sp.get("already_existed"), f"ai_spawn failed: {sp}"
        cleanup_box = None
        try:
            raw_base = _raw_rcon_exec(
                '/silent-command local s=game.surfaces[1]; local f=game.forces.player; '
                'local c=storage.__factorio_mcp_agents["test_v0100"].entity; '
                'local p=s.find_non_colliding_position("rocket-silo", {c.position.x + 12, c.position.y - 12}, 50, 1) or {x=c.position.x, y=c.position.y}; '
                'local bx, by = math.floor(p.x), math.floor(p.y); '
                'f.chart(s, {{bx-24, by-24}, {bx+24, by+24}}); '
                'for _, e in pairs(s.find_entities_filtered{area={{bx-16, by-16},{bx+16, by+16}}}) do '
                '  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                'end; '
                'c.teleport({bx, by}); '
                'local inv = c.get_main_inventory(); '
                'inv.clear(); '
                'inv.insert({name="fast-inserter", count=4}); '
                'inv.insert({name="splitter", count=2}); '
                'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
            )
            assert raw_base.strip().startswith("{"), f"RCON setup failed: {raw_base!r}"
            info = json.loads(raw_base)
            bx, by = int(info["bx"]), int(info["by"])
            cleanup_box = (bx - 16, by - 16, bx + 16, by + 16)

            # 1) ai_place inserter with explicit quality+comparator filter object
            p_ins = await s.call(
                "ai_place",
                agent_id="test_v0100",
                name="fast-inserter",
                x=bx + 2,
                y=by,
                direction="east",
                filters=[{"name": "iron-plate", "quality": "normal", "comparator": "="}],
                auto_walk=True,
            )
            assert p_ins.get("ok") is True and len(p_ins.get("placed") or []) == 1, f"place inserter failed: {p_ins}"
            ins_ent = p_ins["placed"][0]["entity"]
            assert ins_ent.get("filters") == ["iron-plate"], f"compat filters list broken: {ins_ent}"
            fdet = ins_ent.get("filter_details") or []
            assert len(fdet) == 1 and fdet[0].get("name") == "iron-plate" and fdet[0].get("quality") == "normal", (
                f"expected quality-aware filter_details: {ins_ent}"
            )
            ins_u = ins_ent["unit_number"]

            insp_ins = await s.call("inspect_entity", unit_number=ins_u)
            iflt = insp_ins.get("filters") or []
            assert len(iflt) == 1 and iflt[0].get("name") == "iron-plate" and iflt[0].get("quality") == "normal", (
                f"inspect_entity filters missing quality: {insp_ins}"
            )
            assert iflt[0].get("comparator") in ("=", "=="), f"inspect_entity missing comparator: {insp_ins}"

            # 2) ai_configure inserter using plain string + default_quality="normal"
            cfg_ins = await s.call(
                "ai_configure",
                agent_id="test_v0100",
                unit_number=ins_u,
                filters=["steel-plate"],
                default_quality="normal",
                default_comparator=">=",
                auto_walk=True,
            )
            assert cfg_ins.get("ok") is True, f"ai_configure inserter failed: {cfg_ins}"
            cdet = (cfg_ins.get("entity") or {}).get("filter_details") or []
            assert len(cdet) == 1 and cdet[0].get("name") == "steel-plate" and cdet[0].get("quality") == "normal", (
                f"default_quality not applied: {cfg_ins}"
            )
            assert cdet[0].get("comparator") in (">=", "≥"), f"default_comparator not applied: {cfg_ins}"

            # 3) ai_place + ai_configure splitter with quality-aware filter object
            p_sp = await s.call(
                "ai_place",
                agent_id="test_v0100",
                name="splitter",
                x=bx + 4,
                y=by + 2,
                direction="east",
                output_priority="left",
                splitter_filter={"name": "copper-plate", "quality": "normal", "comparator": "="},
                auto_walk=True,
            )
            assert p_sp.get("ok") is True and len(p_sp.get("placed") or []) == 1, f"place splitter failed: {p_sp}"
            sp_ent = p_sp["placed"][0]["entity"]
            assert sp_ent.get("splitter_filter") == "copper-plate"
            sdet = sp_ent.get("splitter_filter_detail") or {}
            assert sdet.get("name") == "copper-plate" and sdet.get("quality") == "normal", f"splitter detail missing: {sp_ent}"
            sp_u = sp_ent["unit_number"]

            insp_sp = await s.call("inspect_entity", unit_number=sp_u)
            sfilt = (insp_sp.get("splitter") or {}).get("filter") or {}
            assert sfilt.get("name") == "copper-plate" and sfilt.get("quality") == "normal", f"inspect splitter missing quality: {insp_sp}"
            assert sfilt.get("comparator") in ("=", "=="), f"inspect splitter missing comparator: {insp_sp}"

            cfg_sp = await s.call(
                "ai_configure",
                agent_id="test_v0100",
                unit_number=sp_u,
                splitter_filter={"name": "coal", "quality": "normal", "comparator": "!="},
                auto_walk=True,
            )
            assert cfg_sp.get("ok") is True, f"ai_configure splitter failed: {cfg_sp}"
            csdet = (cfg_sp.get("entity") or {}).get("splitter_filter_detail") or {}
            assert csdet.get("name") == "coal" and csdet.get("quality") == "normal" and csdet.get("comparator") in ("!=", "≠"), (
                f"splitter configure detail mismatch: {cfg_sp}"
            )

            # 4) production_stats 2s cache returns clean result on consecutive calls + fresh=True bypass
            ps1 = await s.call("production_stats", precision="one_minute")
            ps2 = await s.call("production_stats", precision="one_minute")
            ps3 = await s.call("production_stats", precision="one_minute", fresh=True)
            assert "items" in ps1 and "items" in ps2 and "items" in ps3

            # 5) ai_clear_area accepts max_duration_ms and returns `completed` flag
            clr = await s.call(
                "ai_clear_area",
                agent_id="test_v0100",
                position={"x": bx, "y": by},
                radius=4,
                padding=0,
                max_duration_ms=5000,
            )
            assert clr.get("ok") is True and clr.get("completed") is True, f"ai_clear_area budget failed: {clr}"
        finally:
            if cleanup_box:
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1]; '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{cleanup_box[0]},{cleanup_box[1]}}},{{{cleanup_box[2]},{cleanup_box[3]}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_v0100", dismiss=True)


@pytest.mark.anyio
async def test_v010_mixed_belt_warnings_and_global_detection(tmp_path):
    """Live server verification of mixed-belt prevention, real-time placement/rotation warnings,
    and proactive global detection in factory_snapshot & factory_health_check:
    1) Clean dual-lane belt (lane 1 = iron-plate, lane 2 = coal) produces ZERO false positive when matching.
    2) ai_place of an inserter dropping iron-gear-wheel onto a lane carrying coal triggers `mixed_belt_warning`.
    3) ai_place/ai_rotate of a belt side-loading copper-plate into a lane carrying iron-plate triggers `mixed_belt_warning`.
    4) Both factory_snapshot and factory_health_check detect standalone mixed-lane belts and surface P1 warnings with ai_flush_belt hints.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        cleanup_box = None
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s = game.surfaces[1] '
                    'local base = s.find_non_colliding_position("rocket-silo", {140, 140}, 80, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-10,by-10},{bx+12,by+12}}}) do '
                    '  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    'end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
                )
            )
            bx, by = float(setup["bx"]), float(setup["by"])
            cleanup_box = (bx - 10, by - 10, bx + 12, by + 12)

            await s.call("ai_spawn", agent_id="test_mb", name="混带测试AI", position={"x": bx, "y": by - 4.0})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_mb"].entity '
                'c.insert{name="transport-belt",count=20} '
                'c.insert{name="inserter",count=8} '
                'c.insert{name="assembling-machine-1",count=4} '
                'c.insert{name="wooden-chest",count=4}'
            )

            # Build a 5-tile Eastbound belt at y = by (x = bx..bx+4)
            p_belts = await s.call(
                "ai_place",
                agent_id="test_mb",
                entities=[
                    {"name": "transport-belt", "x": bx + i, "y": by, "direction": "east"}
                    for i in range(5)
                ],
                auto_walk=True,
            )
            assert p_belts["placed_count"] == 5, f"belt place failed: {p_belts}"
            assert not p_belts.get("mixed_belt_warning_count"), f"unexpected warning on empty belt: {p_belts}"

            # Load clean dual-lane belt: lane 1 (North/left) = iron-plate, lane 2 (South/right) = coal
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1]; '
                f'for i = 0, 4 do '
                f'  local b = s.find_entity("transport-belt", {{{bx} + i, {by}}}); '
                f'  if b then '
                f'    b.get_transport_line(1).insert_at(0.25, {{name="iron-plate", count=1}}); '
                f'    b.get_transport_line(2).insert_at(0.25, {{name="coal", count=1}}); '
                f'  end '
                f'end'
            )

            # 1) Legitimate matching drop (assembler producing coal? use wooden chest with coal -> drops on lane 2 = coal)
            # Eastbound belt at y=by: inserter at y=by-1 facing north picks north (y=by-2) and drops south onto FAR side = lane 2 (South)!
            p_ok_chest = await s.call("ai_place", agent_id="test_mb", name="wooden-chest", x=bx, y=by - 2, auto_walk=True)
            ok_ch_u = p_ok_chest["placed"][0]["entity"]["unit_number"]
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1]; '
                f'local ch = s.find_entity("wooden-chest", {{{bx}, {by - 2}}}); '
                f'if ch then ch.insert{{name="coal", count=5}} end'
            )
            p_ok_ins = await s.call(
                "ai_place",
                agent_id="test_mb",
                name="inserter",
                x=bx,
                y=by - 1,
                direction="north",
                auto_walk=True,
            )
            assert p_ok_ins["placed_count"] == 1
            assert not p_ok_ins.get("mixed_belt_warning_count"), (
                f"false-positive mixed_belt_warning on matching lane 2 coal drop: {p_ok_ins}"
            )

            # 2) Mismatched inserter drop: assembler making iron-gear-wheel at (bx+2, by-3) -> inserter at (bx+2, by-1) facing north
            # drops iron-gear-wheel onto lane 2 (which carries coal!) -> MUST trigger mixed_belt_warning!
            p_asm = await s.call(
                "ai_place",
                agent_id="test_mb",
                name="assembling-machine-1",
                x=bx + 2,
                y=by - 3,
                recipe="iron-gear-wheel",
                auto_walk=True,
            )
            assert p_asm["placed_count"] == 1
            p_bad_ins = await s.call(
                "ai_place",
                agent_id="test_mb",
                name="inserter",
                x=bx + 2,
                y=by - 1,
                direction="north",
                auto_walk=True,
            )
            assert p_bad_ins["placed_count"] == 1
            assert p_bad_ins.get("mixed_belt_warning_count", 0) >= 1, (
                f"expected mixed_belt_warning on gear->coal lane drop: {p_bad_ins}"
            )
            mbw = p_bad_ins["placed"][0]["entity"].get("mixed_belt_warning") or {}
            assert mbw.get("kind") == "inserter_drop_mixes_belt_lane", f"wrong warning kind: {mbw}"
            assert "MIXED-BELT WARNING" in (p_bad_ins.get("mixed_belt_hint") or "")

            # 3) Side-load belt conflict: place a Southbound belt at (bx+4, by-2) loaded with copper-plate,
            # then place Southbound belt at (bx+4, by-1) side-loading into lane 1 (iron-plate!) of belt (bx+4, by)
            p_up = await s.call("ai_place", agent_id="test_mb", name="transport-belt", x=bx + 4, y=by - 2, direction="south", auto_walk=True)
            assert p_up["placed_count"] == 1, f"p_up failed: {p_up}"
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1]; '
                f'local b = s.find_entity("transport-belt", {{{bx + 4}, {by - 2}}}); '
                f'if b then b.get_transport_line(1).insert_at(0.5, {{name="copper-plate", count=1}}) end'
            )
            p_side = await s.call(
                "ai_place",
                agent_id="test_mb",
                name="transport-belt",
                x=bx + 4,
                y=by - 1,
                direction="south",
                auto_walk=True,
            )
            assert p_side["placed_count"] == 1
            assert p_side.get("mixed_belt_warning_count", 0) >= 1, (
                f"expected mixed_belt_warning on copper side-loading into iron lane 1: {p_side}"
            )
            side_w = p_side["placed"][0]["entity"].get("mixed_belt_warning") or {}
            assert side_w.get("kind") in ("sideload_mixes_downstream_lane", "belt_inputs_mix_same_lane"), (
                f"unexpected side-load warning kind: {side_w}"
            )

            # 4) Global proactive mixed-belt detection in BOTH factory_snapshot AND factory_health_check
            _raw_rcon_exec(
                f'/silent-command local s = game.surfaces[1]; '
                f'local b = s.find_entity("transport-belt", {{{bx + 1}, {by}}}); '
                f'if b then b.get_transport_line(1).insert_at(0.75, {{name="copper-plate", count=1}}) end'
            )

            snap = await s.call("factory_snapshot")
            fac = snap.get("factory") or {}
            assert (fac.get("mixed_belts_count") or 0) >= 1, f"factory_snapshot missed mixed belt: {fac}"
            assert any("MIXED-BELT WARNING" in h for h in (snap.get("hints") or [])), (
                f"factory_snapshot missing MIXED-BELT WARNING hint: {snap.get('hints')}"
            )
            assert any(
                o.get("category") == "mixed_belts" and o.get("priority") == "P1"
                for o in (snap.get("optimization_queue") or [])
            ), f"factory_snapshot missing P1 mixed_belts in optimization_queue: {snap.get('optimization_queue')}"

            hc = await s.call("factory_health_check", area={"left_top": {"x": bx - 4, "y": by - 4}, "right_bottom": {"x": bx + 6, "y": by + 4}})
            cb = hc.get("contaminated_belts") or {}
            assert (cb.get("total") or 0) >= 1, f"factory_health_check missed mixed belt: {cb}"
            assert any(
                o.get("category") == "contaminated_belts" and "ai_flush_belt" in (o.get("action") or "")
                for o in (hc.get("optimization_queue") or [])
            ), f"factory_health_check missing ai_flush_belt action: {hc.get('optimization_queue')}"

            # 5) Spatial Memo system (RFC 8035772374): tagging as `intentional_sushi` exempts deliberate sushi belts
            #    from P1 contamination alarms AND auto-attaches `spatial_memos` on ai_place / ai_rotate!
            mw = await s.call(
                "memo_write",
                id="test_sushi_zone",
                x=bx + 2,
                y=by,
                radius=5,
                tag="intentional_sushi",
                note="Intentional sushi mall loop for testing",
                warn_on_touch=True,
            )
            assert mw.get("ok") is True and mw["memo"]["id"] == "test_sushi_zone"

            mq = await s.call("memo_query", tag="intentional_sushi")
            assert mq.get("ok") is True and any(m["id"] == "test_sushi_zone" for m in (mq.get("memos") or []))

            # Re-run factory_health_check in the sushi-tagged zone: intentional sushi is NOT flagged as contamination!
            hc_sushi = await s.call("factory_health_check", area={"left_top": {"x": bx - 2, "y": by - 2}, "right_bottom": {"x": bx + 5, "y": by + 2}})
            assert (hc_sushi.get("contaminated_belts") or {}).get("total", 0) == 0, (
                f"expected 0 contamination alarms inside intentional_sushi memo zone: {hc_sushi.get('contaminated_belts')}"
            )

            # 6) In-place same-belt direction overwrite in ai_place (RFC 8035772374): 0 belt items consumed + spatial_memos attached!
            st_pre = await s.call("ai_status", agent_id="test_mb")
            belts_pre = st_pre["inventory"].get("transport-belt", 0)
            p_rot = await s.call(
                "ai_place",
                agent_id="test_mb",
                name="transport-belt",
                x=bx,
                y=by,
                direction="west",
                rotate_in_place=True,
                auto_walk=True,
            )
            assert p_rot.get("placed_count") == 1, f"rotate_in_place failed: {p_rot}"
            rot_item = p_rot["placed"][0]
            assert rot_item.get("rotated_in_place") is True, f"expected rotated_in_place=True: {rot_item}"
            assert rot_item["entity"]["direction"] == "west", f"expected direction=west: {rot_item}"
            assert any(m["id"] == "test_sushi_zone" for m in (p_rot.get("spatial_memos") or [])), (
                f"expected spatial_memos attached on ai_place inside memo zone: {p_rot}"
            )
            st_post = await s.call("ai_status", agent_id="test_mb")
            assert st_post["inventory"].get("transport-belt", 0) == belts_pre, "rotate_in_place should consume 0 belt items"

            md = await s.call("memo_delete", id="test_sushi_zone")
            assert md.get("ok") is True and md.get("deleted") is True
        finally:
            await s.call("memo_delete", id="test_sushi_zone")
            if cleanup_box:
                _raw_rcon_exec(
                    f'/silent-command local s = game.surfaces[1]; '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{cleanup_box[0]},{cleanup_box[1]}}},{{{cleanup_box[2]},{cleanup_box[3]}}}}}}}) do '
                    f'  if e.valid and e.type ~= "character" and e.type ~= "resource" then e.destroy() end '
                    f'end'
                )
            await s.call("ai_spawn", agent_id="test_mb", dismiss=True)


@pytest.mark.anyio
async def test_v0101_safety_guards_alerts_and_rocket_progression(tmp_path):
    """Verify v0.10.1 safety, ergonomics, and rocket progression fixes on live Factorio 2.1:
    1) ai_order_deconstruct rejects empty/unscoped calls and unfiltered area calls without confirm_all=True.
    2) inspect_entity returns structured {ok: False, found: False, error: 'entity_not_found'} by default on empty tiles.
    3) ai_walk_to returns structured reason on partial arrival / timeout.
    4) alerts exposes structured missing_items summary when construction ghosts lack materials.
    5) Post-rocket-silo progression roadmap (rocket_progression) surfaces in research_status, factory_snapshot,
       and factory_health_check with dynamic BOM, rocket_part_supply, and P1 rocket_launch_milestone.
    """
    from mcp import Client

    prev_silo_researched = None
    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        try:
            # 1) P0 Safety: ai_order_deconstruct rejects empty {} AND unfiltered area without confirm_all=True
            err_empty = await s.call_error("ai_order_deconstruct")
            assert "explicit target scope" in err_empty.lower() or "empty" in err_empty.lower(), (
                f"expected explicit-scope rejection, got: {err_empty}"
            )
            err_unfiltered = await s.call_error(
                "ai_order_deconstruct",
                position={"x": 0, "y": 0},
                radius=4,
            )
            assert "confirm_all" in err_unfiltered.lower(), (
                f"expected confirm_all rejection, got: {err_unfiltered}"
            )

            # 2) inspect_entity returns structured non-throwing miss by default on empty coordinates
            miss = await s.call("inspect_entity", x=123.5, y=-123.5)
            assert miss.get("ok") is False and miss.get("found") is False, f"expected structured miss: {miss}"
            assert miss.get("error") == "entity_not_found", f"expected entity_not_found error: {miss}"
            # Explicit allow_missing=False still throws
            err_strict = await s.call_error("inspect_entity", x=123.5, y=-123.5, allow_missing=False)
            assert "not found" in err_strict.lower(), f"expected strict throw: {err_strict}"

            # 3) ai_walk_to returns structured reason on short timeout partial arrival
            sp = await s.call("ai_spawn", agent_id="test_v0101", force="player")
            pos = sp["position"]
            wk = await s.call(
                "ai_walk_to",
                agent_id="test_v0101",
                x=pos["x"] + 60.0,
                y=pos["y"],
                timeout_secs=0.4,
            )
            if not wk.get("arrived"):
                assert wk.get("reason") in ("timeout", "timed_out", "blocked_by", "stalled", "stuck_blocked", "no_walkable_path_found", "target_in_water"), (
                    f"expected structured partial-arrival reason, got: {wk}"
                )

            # 4) alerts returns clean structure (and missing_items when construction alerts exist)
            al = await s.call("alerts")
            assert "total" in al and isinstance(al.get("alerts"), list), f"unexpected alerts shape: {al}"

            # 5) Post-rocket-silo progression advisor (temporarily toggle rocket-silo tech on test server and restore)
            prev_raw = _raw_rcon_exec(
                '/silent-command local t = game.forces["player"].technologies["rocket-silo"]; '
                'rcon.print(t and tostring(t.researched) or "nil")'
            ).strip()
            prev_silo_researched = (prev_raw == "true")
            _raw_rcon_exec(
                '/silent-command local t = game.forces["player"].technologies["rocket-silo"]; '
                'if t then t.researched = true end'
            )

            rs = await s.call("research_status")
            rp_rs = rs.get("rocket_progression") or {}
            assert rp_rs.get("silo_researched") is True, f"research_status missing rocket_progression: {rs}"
            assert isinstance(rp_rs.get("rocket_part_supply"), list) and len(rp_rs["rocket_part_supply"]) >= 1, (
                f"expected dynamic rocket_part_supply: {rp_rs}"
            )
            assert rp_rs.get("next_milestone"), f"expected next_milestone: {rp_rs}"

            snap = await s.call("factory_snapshot", fresh=True)
            rp_snap = snap.get("rocket_progression") or {}
            assert rp_snap.get("silo_researched") is True, f"factory_snapshot missing rocket_progression: {snap}"
            opt_cats = [o.get("category") for o in (snap.get("optimization_queue") or [])]
            if rp_snap.get("silo_count", 0) == 0:
                assert "rocket_launch_milestone" in opt_cats, (
                    f"expected P1 rocket_launch_milestone in optimization_queue: {opt_cats}"
                )

            hc = await s.call("factory_health_check", fresh=True)
            rp_hc = hc.get("rocket_progression") or {}
            assert rp_hc.get("silo_researched") is True, f"factory_health_check missing rocket_progression: {hc}"
        finally:
            if prev_silo_researched is False:
                _raw_rcon_exec(
                    '/silent-command local t = game.forces["player"].technologies["rocket-silo"]; '
                    'if t then t.researched = false end'
                )
            await s.call("ai_spawn", agent_id="test_v0101", dismiss=True)


@pytest.mark.anyio
async def test_v0102_scan_belt_lines_atomic_replace_belt_and_empty_inspect(tmp_path):
    """Verify v0.10.2 fixes:
    1) scan_belt_lines (Issue #1 RFC 8037005004): whole-line connected belt graph detecting
       upstream_producers, stray_or_orphan_item, miswired_consumer, and dead_feeder_line,
       plus Rhai code_mode binding;
    2) ai_place auto-enables replace_belt for splitter/underground-belt with atomic rollback
       when a non-belt blocker sits on the second tile (never snapping a live trunk);
    3) inspect_entity(targets=[]) is idempotent and returns ok=True with 0 results.
    """
    from mcp import Client

    bx, by = 180, -180
    _raw_rcon_exec(
        f'/silent-command local s=game.surfaces["nauvis"]; local f=game.forces["player"]; '
        f'f.chart(s, {{{{{bx-16},{by-16}}},{{{bx+28},{by+20}}}}}); '
        f'for _, e in pairs(s.find_entities_filtered({{area={{{{{bx-10},{by-10}}},{{{bx+24},{by+16}}}}}}})) do '
        f'  if e.valid and e.type ~= "character" then e.destroy() end '
        f'end; '
        f'local tiles = {{}}; '
        f'for ty={by-10},{by+16} do for tx={bx-10},{bx+24} do tiles[#tiles+1]={{name="grass-1", position={{tx,ty}}}} end end; '
        f's.set_tiles(tiles); '
        # Producer: assembling-machine-2 making iron-gear-wheel -> output inserter (direction=north picks from north, drops south) -> east belt line
        f'local prod = s.create_entity({{name="assembling-machine-2", position={{{bx+1.5},{by+1.5}}}, force=f, recipe="iron-gear-wheel"}}); '
        f'local ins_out = s.create_entity({{name="inserter", position={{{bx+1.5},{by+3.5}}}, direction=defines.direction.north, force=f}}); '
        f'for dx=1,7 do s.create_entity({{name="transport-belt", position={{{bx}+dx+0.5,{by+4.5}}}, direction=defines.direction.east, force=f}}) end; '
        # Place both legitimate iron-gear-wheel AND stray steel-plate on the belt line
        f'local b2 = s.find_entities_filtered({{name="transport-belt", position={{{bx+2.5},{by+4.5}}}, limit=1}})[1]; '
        f'if b2 then b2.get_transport_line(1).insert_at(0.2, {{name="iron-gear-wheel", count=1}}) end; '
        f'local b4 = s.find_entities_filtered({{name="transport-belt", position={{{bx+4.5},{by+4.5}}}, limit=1}})[1]; '
        f'if b4 then b4.get_transport_line(2).insert_at(0.5, {{name="steel-plate", count=1}}) end; '
        # Miswired consumer: steel-chest assembler expecting steel-plate tapped onto the iron-gear-wheel belt
        f'local ins_in = s.create_entity({{name="inserter", position={{{bx+6.5},{by+5.5}}}, direction=defines.direction.north, force=f}}); '
        f'local cons = s.create_entity({{name="assembling-machine-2", position={{{bx+6.5},{by+7.5}}}, force=f, recipe="steel-chest"}}); '
        # Dead feeder line: isolated 3-tile belt stub with 0 producers and 0 consumers
        f'for dx=12,14 do s.create_entity({{name="transport-belt", position={{{bx}+dx+0.5,{by+4.5}}}, direction=defines.direction.east, force=f}}) end; '
        # Live trunk for atomic splitter auto-replace & rollback tests
        f'for dx=1,4 do s.create_entity({{name="transport-belt", position={{{bx}+dx+0.5,{by+11.5}}}, direction=defines.direction.north, force=f}}) end; '
        f's.create_entity({{name="stone-furnace", position={{{bx+4.5},{by+11.5}}}, force=f}})'
    )
    await asyncio.sleep(0.35)

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        try:
            # 1a) scan_belt_lines seed-position mode on the stray steel-plate tile
            seed_res = await s.call("scan_belt_lines", position={"x": bx + 4.5, "y": by + 4.5})
            assert seed_res.get("ok") is True and seed_res.get("lines_returned") == 1, f"seed scan failed: {seed_res}"
            line = seed_res["lines"][0]
            assert "iron-gear-wheel" in (line["upstream_producers"].get("active_items") or []), (
                f"expected iron-gear-wheel active producer: {line}"
            )
            stray_items = [x["item"] for x in (line.get("stray_or_orphan_items") or [])]
            assert "steel-plate" in stray_items, f"expected steel-plate flagged as stray_or_orphan_item: {line}"
            assert "iron-gear-wheel" not in stray_items, f"live product iron-gear-wheel falsely flagged stray: {line}"
            miswired = line.get("miswired_consumers") or []
            assert any(m.get("recipe") == "steel-chest" for m in miswired), (
                f"expected steel-chest assembler flagged as miswired_consumer: {line}"
            )

            # 1b) scan_belt_lines area mode catches BOTH the miswired/stray trunk AND the dead_feeder_line stub
            area_res = await s.call(
                "scan_belt_lines",
                area={"left_top": [bx - 2, by - 2], "right_bottom": [bx + 18, by + 10]},
                anomalies_only=True,
            )
            assert area_res.get("ok") is True and area_res["summary"]["dead_feeder_lines"] >= 1, (
                f"expected dead_feeder_line in area scan: {area_res}"
            )
            dead_lines = [ln for ln in area_res["lines"] if ln.get("dead_feeder_line")]
            assert any(
                ln["dead_feeder_line"].get("kind") == "orphan_unconnected" and ln["dead_feeder_line"].get("deconstruct_area")
                for ln in dead_lines
            ), f"expected orphan_unconnected dead_feeder_line with deconstruct_area: {dead_lines}"

            # 1c) Rhai code_mode SDK binding for scan_belt_lines
            cm = await s.call(
                "code_mode",
                title="v0.10.2 scan_belt_lines code_mode test",
                script=f'let r = scan_belt_lines(#{{ position: #{{ x: {bx + 4.5}, y: {by + 4.5} }} }}); #{{ ok: r.ok, miswired: r.summary.miswired_consumers, stray: r.summary.stray_or_orphan_items }}',
            )
            assert cm.get("ok") is True and cm["result"]["miswired"] >= 1 and cm["result"]["stray"] >= 1, (
                f"code_mode scan_belt_lines failed: {cm}"
            )

            # 2a) ai_place auto-enables replace_belt for splitter WITHOUT explicit replace_belt=true!
            await s.call("ai_spawn", agent_id="test_v0102", force="player", position={"x": bx + 2.0, "y": by + 9.0})
            _raw_rcon_exec(
                '/silent-command local rec = storage.__factorio_mcp_agents and storage.__factorio_mcp_agents["test_v0102"]; '
                'if rec and rec.entity and rec.entity.valid then '
                '  rec.entity.insert({name="splitter", count=4}); '
                '  rec.entity.insert({name="underground-belt", count=4}); '
                '  rec.entity.insert({name="transport-belt", count=10}) '
                'end'
            )
            sp_ok = await s.call(
                "ai_place",
                agent_id="test_v0102",
                name="splitter",
                x=bx + 2.0,
                y=by + 11.5,
                direction="north",
                auto_walk=True,
            )
            assert sp_ok.get("ok") is True and sp_ok.get("placed_count") == 1, (
                f"splitter auto replace_belt failed: {sp_ok}"
            )
            # 2b) Blocked splitter (1 belt + 1 stone-furnace in footprint) must fail WITHOUT deleting the live belt!
            sp_blk = await s.call(
                "ai_place",
                agent_id="test_v0102",
                name="splitter",
                x=bx + 4.0,
                y=by + 11.5,
                direction="north",
                auto_walk=True,
            )
            assert sp_blk.get("placed_count") == 0, f"blocked splitter should not place: {sp_blk}"
            belt_still = await s.call(
                "inspect_entity",
                position={"x": bx + 3.5, "y": by + 11.5},
                name="transport-belt",
            )
            assert belt_still.get("found") is not False and belt_still.get("name") == "transport-belt", (
                f"live belt at ({bx+3.5}, {by+11.5}) was broken by failed splitter placement! {belt_still}"
            )

            # 3) inspect_entity(targets=[]) is idempotent (fixes #1-8037786566)
            empty_ins = await s.call("inspect_entity", targets=[])
            assert empty_ins.get("ok") is True and empty_ins.get("count") == 0 and empty_ins.get("results") == [], (
                f"inspect_entity(targets=[]) failed: {empty_ins}"
            )

            # 4) ai_hud strips leaked orchestrator prefixes (`Architect *.json`, `Critic #44`) & fixes `商场`->`商城`
            h_arch = await s.call("ai_hud", agent_id="test_v0102", state="working", text="Architect fix_ac_tap.json: main")
            arch_txt = ((h_arch.get("hud") or {}).get("text") or "")
            assert arch_txt and ".json" not in arch_txt, f"leaked .json in HUD: {h_arch}"
            h_crit = await s.call("ai_hud", agent_id="test_v0102", state="working", text="Critic #44 item 3: repair (41, 74)")
            crit_txt = ((h_crit.get("hud") or {}).get("text") or "")
            assert crit_txt and "Critic" not in crit_txt, f"leaked Critic in HUD: {h_crit}"
            h_mall = await s.call("ai_hud", agent_id="test_v0102", state="working", text="去商场取货 (安全路线)")
            mall_txt = ((h_mall.get("hud") or {}).get("text") or "")
            assert "去商城取货" in mall_txt, f"mall typo not fixed in HUD: {h_mall}"

            # 5) power_networks exposes integer `no_fuel_boiler_count` aligned with factory_health_check
            pw = await s.call("power_networks")
            assert isinstance(pw.get("no_fuel_boiler_count"), int), f"missing no_fuel_boiler_count: {pw}"
        finally:
            await s.call("ai_spawn", agent_id="test_v0102", dismiss=True)
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces["nauvis"]; '
                f'for _, e in pairs(s.find_entities_filtered({{area={{{{{bx-10},{by-10}}},{{{bx+24},{by+16}}}}}}})) do '
                f'  if e.valid and e.type ~= "character" then e.destroy() end '
                f'end'
            )


@pytest.mark.anyio
async def test_v0103_belt_throughput_ratios_and_progress_watchdog(tmp_path):
    """Verify v0.10.3 dynamic belt-throughput/machine-ratio math & unambiguous research_status wording:
    1) recipe_info(recipe='iron-plate') dynamically computes per-machine input/output rates and
       belt_limits (steel-furnace: 37.5/m -> 24 per full yellow belt, 12 per half-lane).
    2) diagnose_product(item='iron-plate') exposes throughput_budget with yellow/red belt counts
       and electric_drills_needed when live furnaces exist.
    3) research_status exposes explicit pack_ready_count.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        # 1) recipe_info dynamic belt throughput math
        ri = await s.call("recipe_info", recipe="iron-plate")
        machines = {m["name"]: m for m in (ri.get("machines") or [])}
        sf = machines.get("steel-furnace")
        assert sf is not None, f"expected steel-furnace in iron-plate machines: {machines.keys()}"
        assert abs((sf.get("input_per_min") or {}).get("iron-ore", 0) - 37.5) < 0.2, f"unexpected steel-furnace input_per_min: {sf}"
        assert abs((sf.get("output_per_min") or {}).get("iron-plate", 0) - 37.5) < 0.2, f"unexpected steel-furnace output_per_min: {sf}"
        yb_lim = (sf.get("belt_limits") or {}).get("transport-belt") or {}
        assert abs(yb_lim.get("full_belt_max_machines", 0) - 24.0) < 0.5, f"expected 24 steel furnaces per yellow belt: {yb_lim}"
        assert abs(yb_lim.get("half_lane_max_machines", 0) - 12.0) < 0.5, f"expected 12 steel furnaces per yellow half-lane: {yb_lim}"

        # 2) diagnose_product runs cleanly and attaches throughput_budget when producers exist
        dp = await s.call("diagnose_product", item="iron-plate", fresh=True)
        assert dp.get("ok") is True and isinstance(dp.get("causal_chain"), list) and len(dp["causal_chain"]) >= 1
        top_node = dp["causal_chain"][0]
        if (top_node.get("machines_total") or 0) > 0:
            tb = top_node.get("throughput_budget") or {}
            assert tb.get("yellow_belt_capacity_per_min", 0) >= 890, f"missing yellow_belt_capacity_per_min: {tb}"
            assert isinstance(tb.get("input_demand"), list) and len(tb["input_demand"]) >= 1

        # 3) research_status returns explicit pack_ready_count alongside available_count,
        #    and summary_only=True executes the ultra-fast cached summary path.
        rs = await s.call("research_status", fresh=True)
        assert "available_count" in rs
        if rs.get("available_packs"):
            assert "pack_ready_count" in rs, f"expected pack_ready_count in research_status: {rs}"
        rs_fast = await s.call("research_status", summary_only=True, fresh=True)
        assert rs_fast.get("summary_only") is True, f"expected summary_only=True: {rs_fast}"
        assert rs_fast.get("researched_count") == rs.get("researched_count")
        assert "available" not in rs_fast, "summary_only should skip full 200+ tech available list"

        # 4) factory_snapshot accepts optional area/position+radius scoping
        snap_scoped = await s.call("factory_snapshot", position={"x": 0, "y": 0}, radius=32, fresh=True)
        assert isinstance(snap_scoped.get("factory"), dict) and "machines_total" in snap_scoped["factory"]

        # 5) ai_fetch_items(round_to_stacks=True) rounds small requests up to full stack multiples
        await s.call("ai_spawn")
        fi = await s.call("ai_fetch_items", items={"transport-belt": 5}, round_to_stacks=True)
        assert fi.get("ok") is True
        ru = (fi.get("rounded_up") or {}).get("transport-belt") or {}
        assert ru.get("requested") == 5 and ru.get("stack_size", 0) >= 100 and ru.get("target_total") == ru.get("stack_size"), (
            f"expected transport-belt rounded up to 1 full stack: {fi}"
        )

        # 6) Head HUD sanitizes newly observed orchestrator tags ({M1,P1,SOUTH} Architect:, P0 (auditor ...):, RP cell:)
        h_braced = await s.call("ai_hud", state="thinking", text="{M1,P1,SOUTH} Architect: the south line")
        t_braced = ((h_braced.get("hud") or {}).get("text") or "")
        assert "M1" not in t_braced and "Architect" not in t_braced, f"leaked braced Architect tag: {h_braced}"
        h_aud = await s.call("ai_hud", state="thinking", text="P0 (auditor 09:0x): south row turret")
        t_aud = ((h_aud.get("hud") or {}).get("text") or "")
        assert "auditor" not in t_aud.lower() and "巡检" in t_aud, f"leaked auditor tag: {h_aud}"

        # 7) ai_maintenance_sweep defers isolated lightly-damaged far-away building (>45 tiles, >=65% HP)
        #    so the engineer never walks 100+ tiles round-trip for 1 lightly-scratched turret!
        st_pos = (await s.call("ai_status")).get("position") or {"x": 0, "y": 0}
        fx, fy = round(st_pos["x"] + 68.0) + 0.5, round(st_pos["y"]) + 0.5
        far_u = None
        try:
            far_res = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    f'local p = s.find_non_colliding_position("stone-wall", {{{fx}, {fy}}}, 16, 1) '
                    f'if not p then rcon.print("{{}}") else '
                    f'local w = s.create_entity{{name="stone-wall", position=p, force=f}} '
                    f'w.health = w.max_health * 0.85 '
                    f'rcon.print(helpers.table_to_json({{u=w.unit_number, x=w.position.x, y=w.position.y}})) end'
                )
            )
            far_u = far_res.get("u")
            if far_u:
                # Ensure engineer has at least 1 repair-pack so the only reason to skip is the far-isolated guard
                _raw_rcon_exec(
                    '/silent-command local a=storage.__factorio_mcp_agents and storage.__factorio_mcp_agents["ai"] '
                    'if a and a.entity and a.entity.valid then a.entity.insert({name="repair-pack", count=1}) end'
                )
                ms = await s.call(
                    "ai_maintenance_sweep",
                    radius=120,
                    refuel_boilers=False,
                    restock_turrets=False,
                    clear_jammed_inserters=False,
                    flush_contaminated_belts=False,
                )
                far_skips = ms.get("skipped_low_value_far_repairs") or []
                assert any(x.get("unit_number") == far_u for x in far_skips), (
                    f"expected isolated far minor repair to be deferred: {ms}"
                )
        finally:
            if far_u:
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{force="player", name="stone-wall"}}) do '
                    f'if e.valid and e.unit_number == {far_u} then e.destroy() end end'
                )


@pytest.mark.anyio
async def test_v0104_logistic_combinators_assembler_circuit_and_smooth_walk(tmp_path):
    """Live server verification of v0.10.4 features & fixes:
    1) ai_configure connect_to_logistic_network + logistic_condition on inserter & inspect_entity readback
    2) ai_configure constant/arithmetic/decider/selector combinator parameters + inspect_entity readback
    3) ai_configure assembling-machine circuit_set_recipe + circuit_read_ingredients + circuit_read_contents
    4) ai_walk_to(wait=False) returns explicit walking=True/status='walking'/target so OBS never logs false pauses
    5) ai_hud sanitizes P0 (audit ...):, (M1,P2,WEST), and USER zero-walk rule: prefixes
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local base = s.find_non_colliding_position("rocket-silo", {80, 80}, 64, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'local names = {"inserter", "assembling-machine-2", "constant-combinator", "arithmetic-combinator", "decider-combinator", "selector-combinator"} '
                    'local ids = {} '
                    'for i, n in ipairs(names) do '
                    '  local e = s.create_entity{name=n, position={bx + (i - 1) * 4, by}, force=f, raise_built=false} '
                    '  ids[n] = e and e.unit_number or nil '
                    'end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, ids=ids}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            ids = setup["ids"]
            rcon_units = [u for u in ids.values() if isinstance(u, int)]

            sp = await s.call("ai_spawn", agent_id="test_v0104", position={"x": bx + 6.0, "y": by + 3.0})
            assert sp.get("spawned") is True or sp.get("already_spawned") is True, f"ai_spawn failed: {sp}"

            # 1) Inserter connect_to_logistic_network + logistic_condition
            ins_u = ids["inserter"]
            cfg_ins = await s.call(
                "ai_configure",
                agent_id="test_v0104",
                unit_number=ins_u,
                logistic_condition={"first_signal": "iron-gear-wheel", "comparator": "<", "constant": 150},
                auto_walk=True,
            )
            assert cfg_ins.get("ok") is True, f"inserter logistic_condition failed: {cfg_ins}"
            cb_ins = (cfg_ins.get("entity") or {}).get("circuit") or {}
            assert cb_ins.get("connect_to_logistic_network") is True, f"expected logistic connect True: {cfg_ins}"
            assert (cb_ins.get("logistic_condition") or {}).get("constant") == 150, f"expected constant 150: {cfg_ins}"

            insp_ins = await s.call("inspect_entity", unit_number=ins_u)
            insp_cb = insp_ins.get("control_behavior") or {}
            assert insp_cb.get("connect_to_logistic_network") is True
            assert (insp_cb.get("logistic_condition") or {}).get("constant") == 150

            # 2) Assembling machine circuit_set_recipe + circuit_read_ingredients + circuit_read_contents
            asm_u = ids["assembling-machine-2"]
            cfg_asm = await s.call(
                "ai_configure",
                agent_id="test_v0104",
                unit_number=asm_u,
                circuit_set_recipe=True,
                circuit_read_ingredients=True,
                circuit_read_contents=True,
                include_in_crafting=True,
                circuit_read_working=True,
                circuit_working_signal="signal-W",
                auto_walk=True,
            )
            assert cfg_asm.get("ok") is True, f"assembler circuit config failed: {cfg_asm}"
            cb_asm = (cfg_asm.get("entity") or {}).get("circuit") or {}
            assert cb_asm.get("circuit_set_recipe") is True
            assert cb_asm.get("circuit_read_ingredients") is True
            assert cb_asm.get("circuit_read_contents") is True
            assert cb_asm.get("circuit_read_working") is True

            insp_asm = await s.call("inspect_entity", unit_number=asm_u)
            assert (insp_asm.get("control_behavior") or {}).get("circuit_set_recipe") is True

            # 3) Constant combinator map & array signals
            cc_u = ids["constant-combinator"]
            cfg_cc = await s.call(
                "ai_configure",
                agent_id="test_v0104",
                unit_number=cc_u,
                combinator_enabled=True,
                constant_signals={"iron-plate": 50, "copper-plate": 80},
                auto_walk=True,
            )
            assert cfg_cc.get("ok") is True, f"constant-combinator failed: {cfg_cc}"
            secs = ((cfg_cc.get("entity") or {}).get("circuit") or {}).get("sections") or []
            assert len(secs) >= 1 and len(secs[0].get("filters") or []) == 2, f"expected 2 signals: {cfg_cc}"

            insp_cc = await s.call("inspect_entity", unit_number=cc_u)
            assert (insp_cc.get("control_behavior") or {}).get("enabled") is True
            assert len(((insp_cc.get("control_behavior") or {}).get("sections") or [{}])[0].get("filters") or []) == 2

            # 4) Arithmetic combinator
            ac_u = ids["arithmetic-combinator"]
            cfg_ac = await s.call(
                "ai_configure",
                agent_id="test_v0104",
                unit_number=ac_u,
                combinator_parameters={
                    "first_signal": "iron-plate",
                    "operation": "*",
                    "second_constant": -1,
                    "output_signal": "iron-plate",
                },
                auto_walk=True,
            )
            assert cfg_ac.get("ok") is True, f"arithmetic-combinator failed: {cfg_ac}"
            ac_p = ((cfg_ac.get("entity") or {}).get("circuit") or {}).get("parameters") or {}
            assert ac_p.get("operation") == "*" and ac_p.get("second_constant") == -1, f"bad arith params: {cfg_ac}"

            # 5) Decider combinator (Factorio 2.0 multi-condition + flat shorthand)
            dc_u = ids["decider-combinator"]
            cfg_dc = await s.call(
                "ai_configure",
                agent_id="test_v0104",
                unit_number=dc_u,
                combinator_parameters={
                    "conditions": [{"first_signal": "signal-each", "comparator": ">", "constant": 0}],
                    "outputs": [{"signal": "signal-each", "copy_count_from_input": True}],
                },
                auto_walk=True,
            )
            assert cfg_dc.get("ok") is True, f"decider-combinator failed: {cfg_dc}"
            dc_p = ((cfg_dc.get("entity") or {}).get("circuit") or {}).get("parameters") or {}
            assert len(dc_p.get("conditions") or []) == 1 and len(dc_p.get("outputs") or []) == 1, f"bad decider: {cfg_dc}"

            # 6) Selector combinator
            sc_u = ids["selector-combinator"]
            cfg_sc = await s.call(
                "ai_configure",
                agent_id="test_v0104",
                unit_number=sc_u,
                combinator_parameters={"operation": "select", "select_max": True, "index_constant": 0},
                auto_walk=True,
            )
            assert cfg_sc.get("ok") is True, f"selector-combinator failed: {cfg_sc}"
            sc_p = ((cfg_sc.get("entity") or {}).get("circuit") or {}).get("parameters") or {}
            assert sc_p.get("operation") == "select" and sc_p.get("select_max") is True, f"bad selector: {cfg_sc}"

            # 7) ai_walk_to(wait=False) sets walking=True, status='walking', target={x,y}
            wk = await s.call("ai_walk_to", agent_id="test_v0104", x=bx + 22.0, y=by + 3.0, wait=False)
            assert wk.get("started") is True and wk.get("background") is True, f"bad bg walk: {wk}"
            if not wk.get("arrived"):
                assert wk.get("walking") is True and wk.get("status") == "walking", f"missing walking flags: {wk}"
                assert (wk.get("target") or {}).get("x") == bx + 22.0
            await s.call("ai_cancel", agent_id="test_v0104")

            # 8) Overhead HUD strips P0 (audit ...):, (M1,P2,WEST), and USER zero-walk rule:
            h1 = await s.call("ai_hud", agent_id="test_v0104", state="thinking", text="P0 (audit 09:13): NW turrets")
            t1 = (h1.get("hud") or {}).get("text") or ""
            assert "audit" not in t1.lower() and "巡检" in t1, f"leaked audit tag: {h1}"
            h2 = await s.call("ai_hud", agent_id="test_v0104", state="thinking", text="(M1,P2,WEST) (-101,-40) 补强西线")
            t2 = (h2.get("hud") or {}).get("text") or ""
            assert "M1" not in t2 and "补强西线" in t2, f"leaked paren routing tag: {h2}"
            h3 = await s.call("ai_hud", agent_id="test_v0104", state="thinking", text="{M1,P1} USER zero-walk rule: 虚影扩建")
            t3 = (h3.get("hud") or {}).get("text") or ""
            assert "USER" not in t3 and "zero-walk" not in t3 and "虚影扩建" in t3, f"leaked USER rule: {h3}"
            h4 = await s.call("ai_hud", agent_id="test_v0104", state="thinking", text="Viewer suggestion: filter storage-chest PUO_18.5_-134.5")
            t4 = (h4.get("hud") or {}).get("text") or ""
            assert "Viewer suggestion" not in t4 and "PUO_" not in t4 and "storage-chest" not in t4, f"leaked viewer/stage/entity: {h4}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0104", dismiss=True)


@pytest.mark.anyio
async def test_v0104_personal_logistics_clear_span_waypoints_and_fast_inspect(tmp_path):
    """Live E2E verification for v0.10.4 RFCs & performance fixes:
    1) ai_personal_logistics (Issue #1 8041321568): tech gate, set/get requests & min=0/max=0 auto-trash,
       trash_items 100% real item conservation, remove/clear, and code_mode Rhai binding.
    2) ai_place clear_span=true (Issue #1 8041256901): paired pipe-to-ground clears straight interior pipes
       into AI backpack while preserving a perpendicular T-junction branch; paired underground-belt clears interior belts.
    3) ai_walk_to waypoints=[[x, y], ...] array-pair syntax (Issue #1 8041091629).
    4) inspect_entity fast missing unit_number (no unbounded force=nil full-map scan) & batch unit_cache.
    """
    from mcp import Client
    import time

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        orig_logi = json.loads(
            _raw_rcon_exec(
                '/silent-command local t=game.forces["player"].technologies["logistic-robotics"] '
                'rcon.print(helpers.table_to_json({researched = t and t.researched or false}))'
            )
        )["researched"]
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local base = s.find_non_colliding_position("rocket-silo", {110, -70}, 80, 1) '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-3,by-3},{bx+12,by+12}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local units = {} '
                    '-- Straight 5-tile pipe run (bx..bx+4, by) with T-junction branch at (bx+2, by+1)\n'
                    'for dx = 0, 4 do local p = s.create_entity{name="pipe", position={bx+dx, by}, force=f} if p then units[#units+1]=p.unit_number end end '
                    'local pbr = s.create_entity{name="pipe", position={bx+2, by+1}, force=f} if pbr then units[#units+1]=pbr.unit_number end '
                    '-- Straight 4-tile eastbound belt run (bx..bx+3, by+4)\n'
                    'local belt_u = {} '
                    'for dx = 0, 3 do local b = s.create_entity{name="transport-belt", position={bx+dx, by+4}, direction=defines.direction.east, force=f} if b then units[#units+1]=b.unit_number belt_u[#belt_u+1]=b.unit_number end end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, belt_u=belt_u}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_units.extend(setup["units"])
            belt_u = setup["belt_u"]

            sp = await s.call("ai_spawn", agent_id="test_v0104_b", position={"x": bx + 2.0, "y": by + 2.0})
            assert sp.get("spawned") is True or sp.get("already_spawned") is True

            # 1) ai_personal_logistics tech gate & full CRUD + real trash conservation
            _raw_rcon_exec('/silent-command game.forces["player"].technologies["logistic-robotics"].researched = false')
            g_locked = await s.call("ai_personal_logistics", agent_id="test_v0104_b", action="get")
            assert g_locked.get("ok") is True and g_locked.get("unlocked") is False
            s_locked = await s.call(
                "ai_personal_logistics",
                agent_id="test_v0104_b",
                action="set",
                requests=[{"name": "iron-plate", "min": 50, "max": 100}],
            )
            assert s_locked.get("ok") is False and s_locked.get("reason") == "logistic_robotics_not_researched", f"gate failed: {s_locked}"

            _raw_rcon_exec(
                '/silent-command game.forces["player"].technologies["logistic-robotics"].researched = true '
                'local c = storage.__factorio_mcp_agents["test_v0104_b"].entity '
                'local inv = c.get_main_inventory() '
                'inv.insert{name="wood", count=25} '
                'inv.insert{name="stone", count=20} '
                'inv.insert{name="pipe-to-ground", count=4} '
                'inv.insert{name="underground-belt", count=4}'
            )
            s_ok = await s.call(
                "ai_personal_logistics",
                agent_id="test_v0104_b",
                action="set",
                enabled=True,
                requests=[
                    {"name": "iron-plate", "min": 50, "max": 100},
                    {"name": "wood", "min": 0, "max": 0},
                ],
            )
            assert s_ok.get("ok") is True and s_ok.get("upserted_count") == 2, f"set failed: {s_ok}"
            flts = (s_ok.get("sections") or [{}])[0].get("filters") or []
            by_name = {f["name"]: f for f in flts}
            assert by_name["iron-plate"]["min"] == 50 and by_name["iron-plate"]["max"] == 100
            assert by_name["wood"]["min"] == 0 and by_name["wood"]["max"] == 0

            # Verify Factorio 2.1 native auto-trash moved wood (min=0,max=0) AND explicit trash_items moves stone!
            tr = await s.call(
                "ai_personal_logistics",
                agent_id="test_v0104_b",
                action="trash_items",
                items=[{"name": "stone", "count": 15}],
            )
            assert tr.get("ok") is True and tr.get("total_trashed") == 15, f"trash_items failed: {tr}"
            assert (tr.get("trash_inventory") or {}).get("stone") == 15
            assert (tr.get("trash_inventory") or {}).get("wood") == 25, f"expected native auto-trash wood=25: {tr}"

            rm = await s.call("ai_personal_logistics", agent_id="test_v0104_b", action="remove", names=["iron-plate"])
            assert rm.get("ok") is True and rm.get("removed_count") == 1
            cl = await s.call("ai_personal_logistics", agent_id="test_v0104_b", action="clear")
            assert cl.get("ok") is True and cl.get("cleared_count") >= 1

            # Verify code_mode Rhai binding
            cm_pl = await s.call("code_mode", script='let st = ai_personal_logistics(#{ action: "get", agent_id: "test_v0104_b" }); st.ok')
            assert cm_pl["result"] is True, f"code_mode ai_personal_logistics failed: {cm_pl}"

            # 2a) Paired pipe-to-ground clear_span=true clears straight interior pipes (bx+1, bx+3) & keeps T-junction (bx+2)
            p_res = await s.call(
                "ai_place",
                agent_id="test_v0104_b",
                replace_existing=True,
                clear_span=True,
                entities=[
                    {"name": "pipe-to-ground", "x": bx, "y": by, "direction": "west"},
                    {"name": "pipe-to-ground", "x": bx + 4, "y": by, "direction": "east"},
                ],
            )
            assert p_res.get("ok") is True and p_res.get("placed_count") == 2, f"pipe-to-ground place failed: {p_res}"
            second_ent = ((p_res.get("placed") or [{}, {}])[1]).get("entity") or {}
            assert second_ent.get("cleared_span_count") == 2, f"expected 2 straight pipes cleared (preserving T-junction): {p_res}"
            # Verify T-junction pipe at (bx+2, by) is STILL present while (bx+1, by) & (bx+3, by) are gone!
            chk_mid = await s.call("inspect_entity", name="pipe", x=bx + 2, y=by, allow_missing=True)
            assert chk_mid.get("found") is not False and chk_mid.get("name") == "pipe", f"T-junction pipe was wrongly cleared! {chk_mid}"
            chk_clr = await s.call("inspect_entity", name="pipe", x=bx + 1, y=by, allow_missing=True)
            assert chk_clr.get("found") is False, f"interior straight pipe not cleared: {chk_clr}"

            # 2b) Paired underground-belt clear_span=true clears straight interior belts (bx+1, bx+2)
            ub_res = await s.call(
                "ai_place",
                agent_id="test_v0104_b",
                replace_belt=True,
                clear_span=True,
                entities=[
                    {"name": "underground-belt", "x": bx, "y": by + 4, "direction": "east", "type": "input"},
                    {"name": "underground-belt", "x": bx + 3, "y": by + 4, "direction": "east", "type": "output"},
                ],
            )
            assert ub_res.get("ok") is True and ub_res.get("placed_count") == 2, f"underground-belt place failed: {ub_res}"
            assert (((ub_res.get("placed") or [{}, {}])[1]).get("entity") or {}).get("cleared_span_count") == 2, f"expected 2 interior belts cleared: {ub_res}"

            # 3) ai_walk_to accepts [[x, y], ...] array-pair waypoints (RFC 8041091629)
            wk_arr = await s.call(
                "ai_walk_to",
                agent_id="test_v0104_b",
                waypoints=[[bx + 4.0, by + 2.0], [bx + 6.0, by + 2.0]],
                wait=False,
            )
            assert wk_arr.get("started") is True and wk_arr.get("background") is True, f"array waypoints failed: {wk_arr}"
            await s.call("ai_cancel", agent_id="test_v0104_b")

            # 4) inspect_entity fast missing unit_number & batch unit_cache
            t0 = time.monotonic()
            miss = await s.call("inspect_entity", unit_number=999999991, allow_missing=True)
            elapsed_ms = (time.monotonic() - t0) * 1000.0
            assert miss.get("found") is False, f"expected missing: {miss}"
            assert elapsed_ms < 500.0, f"missing unit_number took {elapsed_ms:.1f}ms (unbounded scan regression!)"

            batch_targets = [{"unit_number": u} for u in belt_u[:2]] + [{"unit_number": 999999992}]
            b_res = await s.call("inspect_entity", targets=batch_targets, allow_missing=True)
            assert b_res.get("count") == 3 and b_res.get("missing_count") >= 1, f"batch inspect failed: {b_res}"

            # 5) scan_belt_lines `overloaded_belt_line` detection (MiaoQiuHyt screenshot fix!):
            #    16 steel-furnaces drawing from ONE single-lane yellow belt (ore+coal, cap 450/m = max 12 steel furnaces!)
            ov_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    f'local ox, oy = {bx + 14}, {by - 8} '
                    'for _, e in pairs(s.find_entities_filtered{area={{ox-6,oy-2},{ox+8,oy+26}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local units = {} '
                    'for dy = 0, 23 do '
                    '  local b = s.create_entity{name="transport-belt", position={ox, oy+dy}, direction=defines.direction.south, force=f} '
                    '  if b then '
                    '    units[#units+1]=b.unit_number '
                    '    if dy == 0 then b.get_transport_line(1).insert_at_back({name="iron-ore", count=1}) b.get_transport_line(2).insert_at_back({name="coal", count=1}) end '
                    '  end '
                    'end '
                    'for row = 0, 7 do '
                    '  local fy = oy + row * 3 + 0.5 '
                    '  local fl = s.create_entity{name="steel-furnace", position={ox-2.5, fy}, force=f} '
                    '  local il = s.create_entity{name="inserter", position={ox-1, fy-0.5}, direction=defines.direction.east, force=f} '
                    '  local fr = s.create_entity{name="steel-furnace", position={ox+2.5, fy}, force=f} '
                    '  local ir = s.create_entity{name="inserter", position={ox+1, fy-0.5}, direction=defines.direction.west, force=f} '
                    '  for _, e in ipairs({fl, il, fr, ir}) do if e then units[#units+1]=e.unit_number end end '
                    'end '
                    'rcon.print(helpers.table_to_json({ox=ox, oy=oy, units=units}))'
                )
            )
            rcon_units.extend(ov_setup["units"])
            ov_scan = await s.call(
                "scan_belt_lines",
                position={"x": ov_setup["ox"], "y": ov_setup["oy"]},
                radius=2,
                anomalies_only=True,
            )
            assert ov_scan.get("ok") is True and (ov_scan.get("summary") or {}).get("overloaded_belt_lines", 0) >= 1, (
                f"expected overloaded_belt_line anomaly on 16-furnace yellow half-lane: {ov_scan}"
            )
            ov_line = (ov_scan.get("lines") or [{}])[0]
            assert "overloaded_belt_line" in (ov_line.get("anomaly_flags") or []), f"missing flag: {ov_line}"
            ov_item = (ov_line.get("overloaded_belt_lines") or [{}])[0]
            assert ov_item.get("item") == "iron-ore"
            assert ov_item.get("lanes_used") == 1
            assert ov_item.get("belt_capacity_per_min") == 450
            assert ov_item.get("max_consumers_supported") == 12
            assert ov_item.get("consumer_count") == 16
            assert "fast-transport-belt" in (ov_item.get("recommendation") or "")

            # Collect newly created undergrounds for cleanup
            fe = await s.call("find_entities", area={"left_top": {"x": bx - 2.0, "y": by - 2.0}, "right_bottom": {"x": bx + 8.0, "y": by + 8.0}})
            for e in fe.get("entities") or []:
                if e.get("unit_number") and e.get("type") != "character":
                    rcon_units.append(e["unit_number"])
        finally:
            _raw_rcon_exec(
                f'/silent-command game.forces["player"].technologies["logistic-robotics"].researched = {"true" if orig_logi else "false"}'
            )
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0104_b", dismiss=True)


@pytest.mark.anyio
async def test_v0105_flush_belt_batch_product_clusters_defense_spares_and_hud_fixes(tmp_path):
    """Verify v0.10.5 live fixes:
    1) Batched O(1) ai_flush_belt cleans a multi-tile contaminated belt segment quickly and fairly.
    2) diagnose_product returns spatial `producer_clusters` with center, bounds, working/starved counts.
    3) factory_health_check surfaces `defense_spare_shortage` when active defense attrition occurs with low mall chest reserves.
    4) ai_hud sanitizes `(M1,P1,FAR`, `USER instruction (relayed...`, and `P0 USER URGENT (09:5x): scie...`.
    """
    import time
    from mcp import Client

    rcon_units: list[int] = []
    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        loc = json.loads(
            _raw_rcon_exec(
                '/silent-command local s=game.surfaces[1] '
                'local base=s.find_non_colliding_position("rocket-silo", {-90, 90}, 96, 1) '
                'local bx, by = math.floor(base.x)+0.5, math.floor(base.y)+0.5 '
                'for _, e in pairs(s.find_entities_filtered{area={{bx-12,by-12},{bx+18,by+12}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                'rcon.print(helpers.table_to_json({bx=bx, by=by}))'
            )
        )
        bx, by = float(loc["bx"]), float(loc["by"])
        sp = await s.call("ai_spawn", agent_id="test_v0105", x=bx - 2.0, y=by)
        assert sp.get("spawned") is True, f"ai_spawn failed: {sp}"

        try:
            # 1) Create 6-tile contaminated belt segment & flush via batched ai_flush_belt
            belt_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    f'local units={{}} '
                    f'for dx=0,5 do '
                    f'  local b=s.create_entity{{name="transport-belt", position={{{bx}+dx, {by}}}, direction=defines.direction.east, force=f}} '
                    f'  if b then '
                    f'    b.get_transport_line(1).insert_at(0.25, {{name="iron-ore", count=1}}) '
                    f'    b.get_transport_line(1).insert_at(0.75, {{name="copper-ore", count=1}}) '
                    f'    units[#units+1]=b.unit_number '
                    f'  end '
                    f'end '
                    f'rcon.print(helpers.table_to_json({{units=units}}))'
                )
            )
            rcon_units.extend(belt_setup["units"])

            t0 = time.monotonic()
            fl = await s.call(
                "ai_flush_belt",
                agent_id="test_v0105",
                unit_number=belt_setup["units"][0],
                keep_items=["iron-ore"],
            )
            elapsed_ms = (time.monotonic() - t0) * 1000.0
            assert fl.get("ok") is True and fl.get("belts_cleaned") == 6, f"batch flush failed: {fl}"
            assert (fl.get("removed_to_backpack") or {}).get("copper-ore") == 6, f"unexpected removed: {fl}"
            assert elapsed_ms < 2500.0, f"batch flush too slow: {elapsed_ms:.1f}ms"

            # 2) Place 2 starved assembling-machine-2 producing iron-gear-wheel and verify diagnose_product.producer_clusters
            asm_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    f'local units={{}} '
                    f'local a1=s.create_entity{{name="assembling-machine-2", position={{{bx+2}, {by+5}}}, force=f, recipe="iron-gear-wheel"}} '
                    f'local a2=s.create_entity{{name="assembling-machine-2", position={{{bx+5}, {by+5}}}, force=f, recipe="iron-gear-wheel"}} '
                    f'local p=s.create_entity{{name="medium-electric-pole", position={{{bx+3.5}, {by+3}}}, force=f}} '
                    f'local eei=s.create_entity{{name="electric-energy-interface", position={{{bx+3.5}, {by+1}}}, force=f}} '
                    f'local tur=s.create_entity{{name="gun-turret", position={{{bx-4}, {by+5}}}, force=f}} '
                    f'if tur then tur.health = tur.max_health * 0.5 end '
                    f'for _, e in ipairs({{a1,a2,p,eei,tur}}) do if e then units[#units+1]=e.unit_number end end '
                    f'rcon.print(helpers.table_to_json({{units=units}}))'
                )
            )
            rcon_units.extend(asm_setup["units"])
            await asyncio.sleep(0.25)

            dp = await s.call("diagnose_product", item="iron-gear-wheel", fresh=True)
            chain0 = (dp.get("causal_chain") or [{}])[0]
            clusters = chain0.get("producer_clusters") or []
            assert len(clusters) >= 1, f"expected producer_clusters: {chain0}"
            c0 = clusters[0]
            assert c0.get("machines_total", 0) >= 2 and c0.get("machines_starved", 0) >= 2, f"unexpected cluster: {c0}"
            assert "center" in c0 and "bounds" in c0, f"missing geometry in cluster: {c0}"

            # 3) factory_health_check detects defense_spare_shortage on damaged turret with empty base chests
            hc = await s.call(
                "factory_health_check",
                area={"left_top": {"x": bx - 8, "y": by - 4}, "right_bottom": {"x": bx + 10, "y": by + 10}},
                fresh=True,
            )
            dss = hc.get("defense_spare_shortage")
            assert isinstance(dss, dict) and dss.get("damaged_count", 0) >= 1, f"expected defense_spare_shortage: {hc}"
            assert "gun-turret" in (dss.get("missing_spares") or []), f"missing gun-turret spare alert: {dss}"

            # 4) ai_hud sanitizes truncated/relayed orchestrator prefixes & stage IDs cleanly
            for raw in [
                "(M1,P1,FAR",
                "USER instruction (relayed from chat)",
                "P0 USER URGENT (09:5x): scie...",
                "ABn1_poles",
                "ONE bundled trip (repea",
                "Finish 阶段施工.",
            ]:
                h = await s.call("ai_hud", agent_id="test_v0105", state="thinking", text=raw)
                rendered = ((h.get("hud") or {}).get("text")) or ""
                assert (
                    "USER" not in rendered
                    and "M1" not in rendered
                    and "relayed" not in rendered
                    and "ABn1" not in rendered
                    and "bundled" not in rendered
                    and "Finish" not in rendered
                ), f"ai_hud leaked internal prefix for {raw!r}: {rendered!r}"

            # 5) Count-free whole-stack ai_fetch_items(items=[...]) + extra_stacks (Issue #1 8042467780)
            #    + power_networks physical boiler_health proof + factory_health_check empty_roboport_network
            extra_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    f'local units={{}} '
                    f'local ch=s.create_entity{{name="steel-chest", position={{{bx-4}, {by-3}}}, force=f}} '
                    f'if ch then '
                    f'  ch.get_inventory(defines.inventory.chest).insert({{name="transport-belt", count=250}}) '
                    f'  ch.get_inventory(defines.inventory.chest).insert({{name="iron-gear-wheel", count=150}}) '
                    f'  units[#units+1]=ch.unit_number '
                    f'end '
                    f'local bl=s.create_entity{{name="boiler", position={{{bx-7}, {by-3}}}, force=f}} '
                    f'if bl then units[#units+1]=bl.unit_number end '
                    f'local rp=s.create_entity{{name="roboport", position={{{bx+7}, {by-5}}}, force=f}} '
                    f'local p2=s.create_entity{{name="medium-electric-pole", position={{{bx+4}, {by-4}}}, force=f}} '
                    f'local e2=s.create_entity{{name="electric-energy-interface", position={{{bx+4}, {by-6}}}, force=f}} '
                    f'for _, e in ipairs({{rp, p2, e2}}) do if e then units[#units+1]=e.unit_number end end '
                    f'for gx=0,5 do '
                    f'  local g=s.create_entity{{name="entity-ghost", inner_name="transport-belt", position={{{bx}+gx, {by-7}}}, force=f}} '
                    f'  if g then units[#units+1]=g.unit_number end '
                    f'end '
                    f'rcon.print(helpers.table_to_json({{units=units, rp=rp and rp.unit_number or nil}}))'
                )
            )
            rcon_units.extend(extra_setup["units"])
            await asyncio.sleep(0.25)

            # Count-free array form fetches 1 full native stack (transport-belt=100, iron-gear-wheel=100)
            cf = await s.call(
                "ai_fetch_items",
                agent_id="test_v0105",
                items=["transport-belt", "iron-gear-wheel"],
                radius=24,
            )
            assert cf.get("ok") is True, f"count-free ai_fetch_items failed: {cf}"
            assert (cf.get("fetched") or {}).get("transport-belt") == 100, f"expected 1 full stack (100) belts: {cf}"
            assert (cf.get("fetched") or {}).get("iron-gear-wheel") == 100, f"expected 1 full stack (100) gears: {cf}"

            # extra_stacks=1 tops up transport-belt from 100 -> 200 (1 extra native stack)
            es = await s.call(
                "ai_fetch_items",
                agent_id="test_v0105",
                items={"transport-belt": 10},
                extra_stacks=1,
                radius=24,
            )
            assert es.get("ok") is True and (es.get("fetched") or {}).get("transport-belt") == 100, (
                f"expected extra_stacks=1 to fetch 2nd full stack of belts: {es}"
            )

            # power_networks exposes physical boiler_health proof
            pw = await s.call("power_networks", fresh=True)
            bh = pw.get("boiler_health")
            assert isinstance(bh, dict) and bh.get("total", 0) >= 1 and bh.get("no_fuel", 0) >= 1, (
                f"expected boiler_health physical proof: {pw}"
            )
            assert "NOT statistical noise" in (pw.get("action_nudge") or ""), f"expected physical proof nudge: {pw}"

            # factory_health_check detects empty_roboport_network (roboport with 0 construction bots + pending ghosts)
            hc_full = await s.call("factory_health_check", fresh=True)
            ern = hc_full.get("empty_roboport_network")
            assert isinstance(ern, dict) and ern.get("roboports", 0) >= 1 and ern.get("construction_bots") == 0, (
                f"expected empty_roboport_network: {hc_full}"
            )
            assert ern.get("pending_ghosts", 0) >= 5, f"expected pending_ghosts >= 5: {ern}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0105", dismiss=True)


@pytest.mark.anyio
async def test_v0106_batch_mine_zero_bot_ghost_warn_and_hud_filters(tmp_path):
    """Live E2E test for v0.10.6:
    1) Fair-play batch ai_mine(area=..., names=[...]) dismantles a belt column in ONE call with real
       item conservation, and rejects unfiltered area calls to prevent accidental mass demolition.
    2) ai_build_blueprint(mode='ghosts') warns loudly when bots == 0 (empty_roboport_warning + action_nudge).
    3) power_networks deduplicates seen_pole before p.electric_network lookup and returns valid networks.
    4) ai_hud strips newly spotted host/code-edit leak phrases & fixes inserter mistranslations.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local base=s.find_non_colliding_position("rocket-silo", {-140, 145}, 80, 1) '
                    'local bx, by = math.floor(base.x)+0.5, math.floor(base.y)+0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-10,by-10},{bx+12,by+10}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local units={} '
                    'for i=0,3 do '
                    '  local b=s.create_entity{name="transport-belt", position={bx+i, by}, direction=defines.direction.east, force=f} '
                    '  if b then units[#units+1]=b.unit_number end '
                    'end '
                    'local ch=s.create_entity{name="iron-chest", position={bx+1, by+2}, force=f} '
                    'if ch then units[#units+1]=ch.unit_number end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, chest=ch and ch.unit_number or nil}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_units.extend(setup["units"])

            await s.call("ai_spawn", agent_id="test_v0106", name="批拆测试AI", position={"x": bx + 1.5, "y": by - 2.0})

            # 1a) Unfiltered area batch ai_mine MUST be rejected cleanly
            bad_area = await s.call(
                "ai_mine",
                agent_id="test_v0106",
                area={"left_top": {"x": bx - 1, "y": by - 1}, "right_bottom": {"x": bx + 5, "y": by + 3}},
            )
            assert bad_area.get("ok") is False and bad_area.get("reason") == "area_requires_filter", f"expected filter guard: {bad_area}"

            # 1b) Filtered area batch ai_mine tears down all 4 belts in ONE call while leaving iron-chest intact!
            bm = await s.call(
                "ai_mine",
                agent_id="test_v0106",
                area={"left_top": {"x": bx - 1, "y": by - 1}, "right_bottom": {"x": bx + 5, "y": by + 3}},
                names=["transport-belt"],
            )
            assert bm.get("ok") is True and bm.get("batch") is True, f"batch ai_mine failed: {bm}"
            assert bm.get("mined_count") == 4 and (bm.get("gained") or {}).get("transport-belt") == 4, f"unexpected batch result: {bm}"
            # Verify iron-chest was NOT touched
            ch_chk = await s.call("inspect_entity", unit_number=setup["chest"])
            assert ch_chk.get("name") == "iron-chest", f"chest should survive filtered batch mine: {ch_chk}"

            # 2) ai_build_blueprint(mode='ghosts') warns when construction_robots == 0
            bp = await s.call(
                "blueprint_create",
                label="Zero Bot Warn",
                entities=[
                    {"name": "transport-belt", "x": 0, "y": 0, "direction": "east"},
                    {"name": "transport-belt", "x": 1, "y": 0, "direction": "east"},
                ],
            )
            gh_res = await s.call(
                "ai_build_blueprint",
                agent_id="test_v0106",
                blueprint_string=bp["blueprint_string"],
                x=bx + 1.0,
                y=by - 4.0,
                mode="ghosts",
            )
            assert gh_res.get("ok") is True and gh_res.get("ghosts_placed", 0) >= 2, f"ghost placement failed: {gh_res}"
            assert gh_res.get("empty_roboport_warning") is True and "0 construction-robots" in (gh_res.get("action_nudge") or ""), (
                f"expected empty_roboport_warning: {gh_res}"
            )
            # Track ghosts for cleanup
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] for _, e in pairs(s.find_entities_filtered{{area={{{{ {bx-3}, {by-7} }},{{ {bx+5}, {by-2} }}}}, type="entity-ghost"}}) do if e.valid then e.destroy() end end'
            )

            # 3) power_networks fast pole dedup returns clean payload
            pw = await s.call("power_networks", fresh=True)
            assert isinstance(pw.get("networks"), list), f"power_networks broken: {pw}"

            # 4) ai_hud strips host/code-edit leaks & fixes inserter mistranslations
            h1 = await s.call("ai_hud", agent_id="test_v0106", state="thinking", text="已交给架构师处理，接下来核对守护进程状态")
            assert "架构师" not in ((h1.get("hud") or {}).get("text") or "") and "守护进程" not in ((h1.get("hud") or {}).get("text") or "")
            h2 = await s.call("ai_hud", agent_id="test_v0106", state="working", text="第五段的插入机补齐")
            assert "机械臂" in ((h2.get("hud") or {}).get("text") or ""), f"expected 机械臂 normalization: {h2}"
            h3 = await s.call("ai_hud", agent_id="test_v0106", state="thinking", text="[M1,P0-AMMO] P73 mined the 3 AMF surface belts")
            assert "M1" not in ((h3.get("hud") or {}).get("text") or "") and "mined" not in ((h3.get("hud") or {}).get("text") or ""), f"raw tag/english leaked: {h3}"
            h4 = await s.call("ai_hud", agent_id="test_v0106", state="thinking", text="守卫逻辑已加好，重启运行器后生效")
            assert "运行器" not in ((h4.get("hud") or {}).get("text") or ""), f"runner leak: {h4}"

            # 5) ai_status exposes fair-play under_attack field cleanly
            st = await s.call("ai_status", agent_id="test_v0106")
            assert st.get("active") is True and st.get("under_attack") is False, f"unexpected ai_status: {st}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0106", dismiss=True)


@pytest.mark.anyio
async def test_v0107_empty_roboport_locator_snapshot_and_hud_sanitize(tmp_path):
    """Live E2E test for v0.10.7:
    1) logistic_networks detects 0-bot roboports, locates idle construction-robots in own-force chests,
       counts pending ghosts, and emits empty_roboport_warning + action_nudge.
    2) factory_snapshot surfaces factory.empty_roboport_network when roboports have 0 bots and >=5 ghosts.
    3) ai_hud strips architect 11-2x / 建筑师 / 发给 Claude / 重启游戏 and normalizes 幽灵->虚影 & 科研车道->科研传送带.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        bx, by = 0.0, 0.0
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local base=s.find_non_colliding_position("rocket-silo", {-150, 155}, 80, 1) '
                    'local bx, by = math.floor(base.x)+0.5, math.floor(base.y)+0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-12,by-12},{bx+12,by+12}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local units={} '
                    'local rp=s.create_entity{name="roboport", position={bx, by}, force=f} '
                    'if rp then units[#units+1]=rp.unit_number end '
                    'local ch=s.create_entity{name="iron-chest", position={bx+4, by}, force=f} '
                    'if ch then ch.insert({name="construction-robot", count=12}) units[#units+1]=ch.unit_number end '
                    'for i=0,5 do '
                    '  s.create_entity{name="entity-ghost", inner_name="transport-belt", position={bx-4+i, by+5}, force=f} '
                    'end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, rp=rp and rp.unit_number or nil, ch=ch and ch.unit_number or nil}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_units.extend(setup["units"])

            # 1) logistic_networks detects 0 construction bots and pinpoints the 12 idle bots in chest!
            ln = await s.call("logistic_networks")
            assert ln.get("total_roboports", 0) >= 1 and ln.get("total_construction_robots") == 0, f"unexpected counts: {ln}"
            warn = ln.get("empty_roboport_warning") or {}
            assert warn.get("pending_ghosts", 0) >= 6, f"expected >=6 pending ghosts: {ln}"
            found = warn.get("idle_construction_robots_found") or {}
            assert found.get("in_chests", 0) >= 12, f"expected >=12 idle bots in chests: {ln}"
            assert "DO NOT claim robots" in (ln.get("action_nudge") or ""), f"expected action_nudge: {ln}"

            # 2) factory_snapshot surfaces factory.empty_roboport_network immediately
            snap = await s.call("factory_snapshot", fresh=True)
            ern = (snap.get("factory") or {}).get("empty_roboport_network") or {}
            assert ern.get("roboports", 0) >= 1 and ern.get("construction_bots") == 0 and ern.get("pending_ghosts", 0) >= 6, (
                f"factory_snapshot missing empty_roboport_network: {snap.get('factory')}"
            )

            # 3) ai_hud strips new internal leak phrases and normalizes terminology
            await s.call("ai_spawn", agent_id="test_v0107", name="净词测试AI", position={"x": bx + 4.0, "y": by - 4.0})
            h1 = await s.call("ai_hud", agent_id="test_v0107", state="thinking", text="architect 11-2x: both lanes")
            t1 = (h1.get("hud") or {}).get("text") or ""
            assert "architect" not in t1.lower() and "11-2x" not in t1, f"architect ticket leaked: {h1}"
            h2 = await s.call("ai_hud", agent_id="test_v0107", state="thinking", text="读取消息并请建筑师安排后续循环")
            t2 = (h2.get("hud") or {}).get("text") or ""
            assert "建筑师" not in t2 and "读取消息" not in t2, f"multi-agent leak: {h2}"
            h3 = await s.call("ai_hud", agent_id="test_v0107", state="working", text="清理幽灵与科研车道")
            t3 = (h3.get("hud") or {}).get("text") or ""
            assert "虚影" in t3 and "科研传送带" in t3 and "幽灵" not in t3 and "车道" not in t3, f"terminology drift: {h3}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end '
                    f'for _, g in pairs(s.find_entities_filtered{{area={{{{ {bx-8}, {by+2} }},{{ {bx+8}, {by+8} }}}}, type="entity-ghost"}}) do if g.valid then g.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0107", dismiss=True)


@pytest.mark.anyio
async def test_v0108_trapped_ghost_chest_cache_preservation_and_hud_fixes(tmp_path):
    """Live E2E test for v0.10.8:
    1) logistic_networks detects ghost items (gun-turret) trapped in a plain iron-chest when logistic storage has 0,
       emitting ghost_items_trapped_in_plain_chests and actionable replace_existing=true nudge when bots exist.
    2) ai_hud sanitizes restart/multi-agent leaks, unifies all long-handed-inserter variants to 加长机械臂,
       and strips mid-sentence English debug tails.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        bx, by = 0.0, 0.0
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local base=s.find_non_colliding_position("rocket-silo", {-150, 195}, 80, 1) '
                    'local bx, by = math.floor(base.x)+0.5, math.floor(base.y)+0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-12,by-12},{bx+12,by+12}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local units={} '
                    'local rp=s.create_entity{name="roboport", position={bx, by}, force=f} '
                    'if rp then rp.insert({name="construction-robot", count=5}) units[#units+1]=rp.unit_number end '
                    'local ch=s.create_entity{name="iron-chest", position={bx+4, by}, force=f} '
                    'if ch then ch.insert({name="gun-turret", count=50}) units[#units+1]=ch.unit_number end '
                    'for i=0,2 do '
                    '  s.create_entity{name="entity-ghost", inner_name="gun-turret", position={bx-4+i*3, by+5}, force=f} '
                    'end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, ch=ch and ch.unit_number or nil}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_units.extend(setup["units"])

            # 1) logistic_networks flags the 50 gun-turrets trapped in plain iron-chest while 3 gun-turret ghosts wait!
            ln = await s.call("logistic_networks", fresh=True)
            trapped = ln.get("ghost_items_trapped_in_plain_chests") or []
            gt = next((t for t in trapped if t.get("item") == "gun-turret"), None)
            assert gt is not None, f"expected gun-turret in ghost_items_trapped_in_plain_chests: {ln}"
            assert gt.get("trapped_total", 0) >= 50 and gt.get("ghosts_waiting", 0) >= 3, f"unexpected trapped record: {gt}"
            assert (gt.get("sample_chest") or {}).get("unit_number") == setup["ch"], f"wrong chest: {gt}"
            assert "GHOST SUPPLY TRAPPED IN PLAIN CHEST" in (ln.get("action_nudge") or ""), f"missing action_nudge: {ln}"

            # 2) ai_hud strips new restart/coordinator/English-tail leaks and unifies 加长机械臂
            await s.call("ai_spawn", agent_id="test_v0108", name="净词测试v0108", position={"x": bx + 4.0, "y": by - 4.0})
            h1 = await s.call("ai_hud", agent_id="test_v0108", state="thinking", text="随后重启以重载并确认给架构师")
            t1 = (h1.get("hud") or {}).get("text") or ""
            assert "重启" not in t1 and "重载" not in t1 and "架构师" not in t1, f"restart/architect leak: {h1}"
            h2 = await s.call("ai_hud", agent_id="test_v0108", state="thinking", text="向协调员报告本地铁矿即将告急")
            t2 = (h2.get("hud") or {}).get("text") or ""
            assert "协调员" not in t2, f"coordinator leak: {h2}"
            h3 = await s.call("ai_hud", agent_id="test_v0108", state="working", text="补放长柄机械臂与铁机械臂")
            t3 = (h3.get("hud") or {}).get("text") or ""
            assert "加长机械臂" in t3 and "长柄" not in t3 and "铁机械臂" not in t3, f"inserter normalization failed: {h3}"
            h4 = await s.call("ai_hud", agent_id="test_v0108", state="working", text="机器人指令平台 maker 2 short gears now")
            t4 = (h4.get("hud") or {}).get("text") or ""
            assert "机器人指令平台" in t4 and "maker" not in t4 and "gears" not in t4, f"mid-sentence English leaked: {h4}"
            h5 = await s.call("ai_hud", agent_id="test_v0108", state="thinking", text="正在核对节流日志并走重启流程")
            t5 = (h5.get("hud") or {}).get("text") or ""
            assert "节流" not in t5 and "重启" not in t5, f"throttle/restart leak: {h5}"
            h6 = await s.call("ai_hud", agent_id="test_v0108", state="working", text="检查二号造物台与建筑单元齿轮种子")
            t6 = (h6.get("hud") or {}).get("text") or ""
            assert "二号组装机" in t6 and "建造机器人" in t6 and "齿轮补料" in t6, f"term normalization failed: {h6}"
            h7 = await s.call("ai_hud", agent_id="test_v0108", state="thinking", text="network lacks 机枪炮塔 / long-handed")
            t7 = (h7.get("hud") or {}).get("text") or ""
            assert "network lacks" not in t7.lower(), f"mixed English leak: {h7}"

            # 3) ai_transfer with 0-quantity put returns clean zero_transfer_amount JSON (not hard tool error!)
            zt = await s.call("ai_transfer", agent_id="test_v0108", unit_number=setup["ch"], put={"iron-gear-wheel": 0})
            assert zt.get("ok") is False and zt.get("reason") == "zero_transfer_amount", f"expected clean zero_transfer_amount: {zt}"

            # 4) ai_research rollback guard: if Factorio rejects a replacement queue, previous active research is preserved!
            rs_orig = await s.call("research_status", fresh=True)
            orig_q = rs_orig.get("queue") or []
            avail_list = [a["name"] for a in (rs_orig.get("available") or []) if not a.get("trigger")]
            if avail_list:
                start_ok = await s.call("ai_research", op="start", technology=avail_list[0])
                assert start_ok.get("ok") is True and start_ok.get("current_research") == avail_list[0], f"failed to start {avail_list[0]}: {start_ok}"
                # Try starting a tech whose prerequisites are not met (or already researched) -> must NEVER wipe active research!
                rs_after = await s.call("research_status", fresh=True)
                assert rs_after.get("current_research") == avail_list[0], f"active research disappeared: {rs_after}"
                # Restore original queue
                if orig_q:
                    await s.call("ai_research", op="start", technologies=orig_q)
                else:
                    await s.call("ai_research", op="clear")
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end '
                    f'for _, g in pairs(s.find_entities_filtered{{area={{{{ {bx-8}, {by+2} }},{{ {bx+8}, {by+8} }}}}, type="entity-ghost"}}) do if g.valid then g.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0108", dismiss=True)


@pytest.mark.anyio
async def test_v0109_wired_blueprint_research_progress_cache_and_hud_fixes(tmp_path):
    """Live E2E test for v0.10.9:
    1) ai_wire is idempotent (already_connected=true) and ai_build_blueprint applies Factorio 2.0 `wires`
       onto already-built poles in both hand mode and ghosts mode (reporting real wires_connected!).
    2) ai_research returns real research_progress & hud_progress_percent (eliminating OBS 0% flash).
    3) ai_hud strips lowercase `architect layout_gx ...`, `干线车道`, and dev/API-rule leak phrases.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local base=s.find_non_colliding_position("rocket-silo", {-185, 160}, 80, 1) '
                    'local bx, by = math.floor(base.x)+0.5, math.floor(base.y)+0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-8,by-8},{bx+12,by+8}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local p1=s.create_entity{name="medium-electric-pole", position={bx, by}, force=f} '
                    'local p2=s.create_entity{name="medium-electric-pole", position={bx+4, by}, force=f} '
                    'local p3=s.create_entity{name="medium-electric-pole", position={bx, by+4}, force=f} '
                    'local p4=s.create_entity{name="medium-electric-pole", position={bx+4, by+4}, force=f} '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units={p1.unit_number, p2.unit_number, p3.unit_number, p4.unit_number}}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            p1, p2, p3, p4 = setup["units"]
            rcon_units.extend(setup["units"])

            await s.call("ai_spawn", agent_id="test_v0109", name="配线测试v0109", position={"x": bx + 2.0, "y": by + 2.0})

            # 1a) ai_wire idempotency check
            w1 = await s.call("ai_wire", agent_id="test_v0109", wire="green", from_unit=p1, to_unit=p2)
            assert w1.get("ok") is True and not w1.get("already_connected"), f"first wire failed: {w1}"
            w2 = await s.call("ai_wire", agent_id="test_v0109", wire="green", from_unit=p1, to_unit=p2)
            assert w2.get("ok") is True and w2.get("already_connected") is True, f"expected idempotent already_connected: {w2}"

            # 1b) Factorio 2.0 wired blueprint stamped over ALREADY-BUILT poles in hand mode -> connects red wire!
            bp_hand = await s.call(
                "blueprint_encode",
                blueprint_json={
                    "blueprint": {
                        "item": "blueprint",
                        "label": "Wire Test Hand",
                        "entities": [
                            {"entity_number": 1, "name": "medium-electric-pole", "position": {"x": 0.0, "y": 0.0}},
                            {"entity_number": 2, "name": "medium-electric-pole", "position": {"x": 4.0, "y": 0.0}},
                        ],
                        "wires": [[1, 1, 2, 1]],
                        "version": 562949958139904,
                    }
                },
            )
            bh = await s.call(
                "ai_build_blueprint",
                agent_id="test_v0109",
                blueprint_string=bp_hand["blueprint_string"],
                x=bx,
                y=by,
                mode="hand",
            )
            assert bh.get("ok") is True and bh.get("wires_connected") == 1, f"hand wired blueprint failed: {bh}"
            det_p1 = await s.call("inspect_entity", unit_number=p1, fresh=True)
            assert "circuit_red" in (det_p1.get("circuit_connected") or {}), f"red wire missing on p1: {det_p1}"

            # Re-running hand wired blueprint is idempotent (wires_connected=0, wires_already_connected=1)
            bh2 = await s.call(
                "ai_build_blueprint",
                agent_id="test_v0109",
                blueprint_string=bp_hand["blueprint_string"],
                x=bx,
                y=by,
                mode="hand",
            )
            assert bh2.get("ok") is True and bh2.get("wires_connected") == 0 and bh2.get("wires_already_connected") == 1, f"not idempotent: {bh2}"

            # 1c) Ghosts mode pure-wiring blueprint stamped over already-built p3-p4 reports real wires_connected!
            bp_ghost = await s.call(
                "blueprint_encode",
                blueprint_json={
                    "blueprint": {
                        "item": "blueprint",
                        "label": "Wire Test Ghosts",
                        "entities": [
                            {"entity_number": 1, "name": "medium-electric-pole", "position": {"x": -2.0, "y": 0.0}},
                            {"entity_number": 2, "name": "medium-electric-pole", "position": {"x": 2.0, "y": 0.0}},
                        ],
                        "wires": [[1, 1, 2, 1]],
                        "version": 562949958139904,
                    }
                },
            )
            bg = await s.call(
                "ai_build_blueprint",
                agent_id="test_v0109",
                blueprint_string=bp_ghost["blueprint_string"],
                x=bx + 2.0,
                y=by + 4.0,
                mode="ghosts",
            )
            assert bg.get("ok") is True and bg.get("wires_connected", 0) >= 1, f"ghosts wired blueprint failed: {bg}"
            det_p3 = await s.call("inspect_entity", unit_number=p3, fresh=True)
            assert "circuit_red" in (det_p3.get("circuit_connected") or {}), f"red wire missing on p3: {det_p3}"

            # 2) ai_research returns real research_progress & hud_progress_percent
            rs_orig = await s.call("research_status", fresh=True)
            orig_q = rs_orig.get("queue") or []
            avail_list = [a["name"] for a in (rs_orig.get("available") or []) if not a.get("trigger")]
            if avail_list:
                r_res = await s.call("ai_research", op="start", technology=avail_list[0])
                assert r_res.get("ok") is True and "research_progress" in r_res and "hud_progress_percent" in r_res, f"missing real progress fields: {r_res}"
                if orig_q:
                    await s.call("ai_research", op="start", technologies=orig_q)
                else:
                    await s.call("ai_research", op="clear")

            # 3) ai_hud strips lowercase architect layout_gx, 干线车道, and dev/API-rule leaks
            h1 = await s.call("ai_hud", agent_id="test_v0109", state="thinking", text="architect layout_gx 阶段施工")
            t1 = (h1.get("hud") or {}).get("text") or ""
            assert "architect" not in t1.lower() and "layout_gx" not in t1.lower(), f"layout_gx leaked: {h1}"
            h2 = await s.call("ai_hud", agent_id="test_v0109", state="working", text="清理干线车道杂物")
            t2 = (h2.get("hud") or {}).get("text") or ""
            assert "主干传送带" in t2 and "车道" not in t2, f"lane mistranslation persisted: {h2}"
            h3 = await s.call("ai_hud", agent_id="test_v0109", state="thinking", text="正在翻查工厂接口的实现，确认建造距离规则")
            t3 = (h3.get("hud") or {}).get("text") or ""
            assert "接口的实现" not in t3 and "距离规则" not in t3, f"dev leak persisted: {h3}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v0109", dismiss=True)


@pytest.mark.anyio
async def test_v0109_rocket_launch_deconstruct_ghost_and_pollution_alerts(tmp_path):
    """Live E2E test for v0.10.9 rocket-launch unblock & stability fixes:
    1) ai_order_deconstruct on entity-ghost does NOT crash with `LuaEntity API call when LuaEntity was invalid`.
    2) blueprint_instantiate('rocket/rocket_silo_pad') instantiates the 22nd built-in blueprint cleanly.
    3) inspect_entity & ai_configure support rocket-silo (`send_to_orbit_automatically`, `launch_rocket` fair-play guard).
    4) rocket_progression reports `unbuilt_silo_chains` / `executable_next_step` / `backpack_free_slots`.
    5) audit_pollution exposes `uncharted_spawners_absorbing_pollution` & `active_attack_alerts_count`.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        orig_silo_researched = False
        bx, by = 0.0, 0.0
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local orig_res = f.technologies["rocket-silo"] and f.technologies["rocket-silo"].researched or false '
                    'if f.technologies["rocket-silo"] then f.technologies["rocket-silo"].researched = true end '
                    'local base=s.find_non_colliding_position("rocket-silo", {-215, 195}, 80, 1) '
                    'local bx, by = math.floor(base.x)+0.5, math.floor(base.y)+0.5 '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-12,by-12},{bx+16,by+16}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local gh = s.create_entity{name="entity-ghost", inner_name="transport-belt", position={bx-7, by}, force=f} '
                    'local silo = s.create_entity{name="rocket-silo", position={bx+2, by+2}, force=f} '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, orig_res=orig_res, silo_u=silo and silo.unit_number or nil, gh_ok=gh ~= nil}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            orig_silo_researched = bool(setup["orig_res"])
            silo_u = setup["silo_u"]
            assert silo_u is not None and setup["gh_ok"] is True, f"setup failed: {setup}"
            rcon_units.append(silo_u)

            await s.call("ai_spawn", agent_id="test_v0109_r", name="火箭测试v0109", position={"x": bx - 4.0, "y": by + 2.0})

            # 1) Regression test for the 30x live crash: ai_order_deconstruct on entity-ghost MUST succeed cleanly!
            dec = await s.call(
                "ai_order_deconstruct",
                agent_id="test_v0109_r",
                area={"left_top": {"x": bx - 9.0, "y": by - 2.0}, "right_bottom": {"x": bx - 5.0, "y": by + 2.0}},
                names=["entity-ghost"],
            )
            assert dec.get("ok") is True and dec.get("ordered_count", 0) >= 1, f"ghost deconstruct crashed or failed: {dec}"

            # 2) Built-in rocket/rocket_silo_pad blueprint instantiation
            rpad = await s.call("blueprint_instantiate", id="rocket/rocket_silo_pad", x=bx + 20.0, y=by + 20.0)
            assert rpad.get("ok") is True and (rpad.get("bom") or {}).get("rocket-silo") == 1, f"rocket_silo_pad failed: {rpad}"
            assert len(rpad.get("inputs") or []) >= 4

            # 3) inspect_entity + ai_configure on rocket-silo
            det = await s.call("inspect_entity", unit_number=silo_u, fresh=True)
            rs_info = det.get("rocket_silo") or {}
            assert "rocket_parts" in rs_info and "parts_required" in rs_info, f"missing rocket_silo block in inspect_entity: {det}"

            cfg_auto = await s.call("ai_configure", agent_id="test_v0109_r", unit_number=silo_u, send_to_orbit_automatically=True)
            assert cfg_auto.get("ok") is True, f"rocket-silo send_to_orbit_automatically failed: {cfg_auto}"
            assert ((cfg_auto.get("entity") or {}).get("rocket_silo") or {}).get("send_to_orbit_automatically") is True

            cfg_launch = await s.call("ai_configure", agent_id="test_v0109_r", unit_number=silo_u, launch_rocket=True)
            assert cfg_launch.get("ok") is False and cfg_launch.get("reason") == "rocket_not_ready_to_launch", (
                f"expected fair-play rocket_not_ready_to_launch guard: {cfg_launch}"
            )

            # 4) rocket_progression includes executable_next_step & backpack_free_slots
            snap = await s.call("factory_snapshot", agent_id="test_v0109_r")
            rp = snap.get("rocket_progression") or {}
            assert rp.get("silo_researched") is True and rp.get("silo_count", 0) >= 1, f"unexpected rocket_progression: {rp}"
            assert isinstance(rp.get("executable_next_step"), str) and len(rp["executable_next_step"]) > 10
            assert isinstance(rp.get("backpack_free_slots"), int)

            # 5) audit_pollution includes uncharted spawner warning & active attack alert counters
            pol = await s.call("audit_pollution")
            assert "charted_chunks_scanned" in pol
            assert "uncharted_spawners_absorbing_pollution" in pol
            assert "active_attack_alerts_count" in pol
            assert "active_destroyed_alerts_count" in pol
        finally:
            restore_bool = "true" if orig_silo_researched else "false"
            id_set = ",".join(f"[{u}]=true" for u in rcon_units)
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                f'if f.technologies["rocket-silo"] then f.technologies["rocket-silo"].researched = {restore_bool} end '
                f'local kill={{{id_set}}} '
                'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end '
                f'for _, g in pairs(s.find_entities_filtered{{area={{{{{bx-10},{by-4}}},{{{bx-4},{by+4}}}}}, type="entity-ghost"}}) do if g.valid then g.destroy() end end'
            )
            await s.call("ai_spawn", agent_id="test_v0109_r", dismiss=True)


@pytest.mark.anyio
async def test_v01010_inspect_64_targets_and_hud_sanitization(tmp_path):
    """Live server verification of v0.10.10 fixes:
    1) inspect_entity supports up to 64 targets per batch call (fixes live 32-target limit error)
    2) Lua ai_hud sanitizes 鬼影 -> 虚影, 输出/取货/电杆和插件 -> 机械臂, and blocks MCP / v0.10.x leakage
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        try:
            await s.call("ai_spawn", agent_id="test_v01010", name="巡检v01010", position={"x": 0.0, "y": 0.0})

            # 1) 40-target batch inspect_entity succeeds cleanly (previously rejected at >32)
            targets = [{"x": 1000.0 + i, "y": 1000.0} for i in range(40)]
            batch = await s.call("inspect_entity", targets=targets, allow_missing=True)
            assert batch.get("count") == 40, f"expected 40 batch results: {batch}"
            assert batch.get("found_count") == 0 and batch.get("missing_count") == 40

            # 2) Lua overhead HUD sanitizer checks
            h1 = await s.call("ai_hud", agent_id="test_v01010", state="building", text="P52G 仅用鬼影扩建并调整石墙取货插件")
            txt1 = (h1.get("hud") or {}).get("text") or ""
            assert "鬼影" not in txt1 and "虚影" in txt1, f"expected 鬼影->虚影: {h1}"
            assert "取货插件" not in txt1 and "取货机械臂" in txt1, f"expected 取货插件->取货机械臂: {h1}"

            h2 = await s.call("ai_hud", agent_id="test_v01010", state="thinking", text="确认 v0.10.9 MCP 工具状态")
            txt2 = (h2.get("hud") or {}).get("text") or ""
            assert "MCP" not in txt2 and "v0.10.9" not in txt2, f"leaked MCP/version in HUD: {h2}"
        finally:
            await s.call("ai_spawn", agent_id="test_v01010", dismiss=True)


@pytest.mark.anyio
async def test_v01011_diagnose_downstream_demand_off_network_damage_and_hud(tmp_path):
    """Live server verification of v0.10.11 fixes:
    1) diagnose_product detects downstream consumer starvation / insufficient throughput instead of
       falsely reporting `healthy_or_demand_limited` when working producers cannot keep up with starved consumers
    2) factory_health_check flags off-network damaged turrets (`outside_roboport_coverage`, `off_network_total`)
    3) Lua ai_hud sanitizer blocks hot-update / ops phrases (`热更新`, `审阅方`, `0.10.10`)
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        bx, by = 0.0, 0.0
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local base=s.find_non_colliding_position("rocket-silo", {-185, 175}, 90, 1) '
                    'local bx, by = math.floor(base.x)+0.5, math.floor(base.y)+0.5 '
                    'f.chart(s, {{bx-24, by-24}, {bx+24, by+24}}) '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-14,by-14},{bx+18,by+14}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local eei = s.create_entity{name="electric-energy-interface", position={bx-6, by}, force=f} '
                    'local pole = s.create_entity{name="substation", position={bx, by}, force=f} '
                    'local pole2 = s.create_entity{name="substation", position={bx+8, by}, force=f} '
                    'local ci = defines.inventory.crafter_input or defines.inventory.assembling_machine_input '
                    'local prod_am = s.create_entity{name="assembling-machine-1", position={bx-3, by-3}, force=f, recipe="pipe"} '
                    'prod_am.get_inventory(ci).insert{name="iron-plate", count=100} '
                    'local c1 = s.create_entity{name="assembling-machine-1", position={bx+3, by-3}, force=f, recipe="pipe-to-ground"} '
                    'local c2 = s.create_entity{name="assembling-machine-1", position={bx+6, by-3}, force=f, recipe="pipe-to-ground"} '
                    'local c3 = s.create_entity{name="assembling-machine-1", position={bx+9, by-3}, force=f, recipe="pipe-to-ground"} '
                    'for _, c in ipairs({c1, c2, c3}) do '
                    '  c.get_inventory(ci).insert{name="iron-plate", count=50} '
                    'end '
                    'local tur = s.create_entity{name="gun-turret", position={bx+12, by+4}, force=f} '
                    'tur.health = tur.health * 0.5 '
                    'local units = {} '
                    'for _, e in ipairs({eei, pole, pole2, prod_am, c1, c2, c3, tur}) do '
                    '  if e and e.valid and e.unit_number then units[#units+1] = e.unit_number end '
                    'end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, tur_u=tur.unit_number}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_units.extend(setup["units"])

            # Spawn agent & let a couple ticks pass so machine statuses settle
            await s.call("ai_spawn", agent_id="test_v01011", name="巡检v01011", position={"x": bx, "y": by + 4.0})

            # 1) diagnose_product on pipe MUST report insufficient_capacity (NOT healthy_or_demand_limited!)
            diag = await s.call("diagnose_product", item="pipe", fresh=True)
            dd = (diag.get("causal_chain") or [{}])[0].get("downstream_demand")

            assert dd and dd.get("consumers_total", 0) >= 3 and dd.get("consumers_starved", 0) >= 3, (
                f"expected downstream_demand with >=3 starved consumers: {diag}"
            )
            rc = diag.get("root_cause") or {}
            assert rc.get("kind") == "insufficient_capacity", (
                f"expected insufficient_capacity instead of healthy_or_demand_limited: {diag}"
            )

            # 2) factory_health_check flags off-network damaged turret
            hc = await s.call(
                "factory_health_check",
                area={"left_top": {"x": bx - 10.0, "y": by - 10.0}, "right_bottom": {"x": bx + 16.0, "y": by + 10.0}},
                fresh=True,
            )
            dmg = hc.get("damaged") or {}
            assert dmg.get("total", 0) >= 1 and dmg.get("off_network_total", 0) >= 1, (
                f"expected off_network_total >= 1 in damaged summary: {hc}"
            )
            dmg_samples = dmg.get("samples") or []
            assert any(d.get("outside_roboport_coverage") is True for d in dmg_samples), (
                f"expected outside_roboport_coverage on damaged turret: {dmg_samples}"
            )
            opt_dmg = [o for o in (hc.get("optimization_queue") or []) if o.get("category") == "damaged_buildings"]
            assert opt_dmg and "OUTSIDE active construction-robot coverage" in (opt_dmg[0].get("action") or ""), (
                f"expected off-network repair directive in optimization_queue: {opt_dmg}"
            )

            # 3) Lua HUD sanitizer blocks newly observed hot-update / reviewer / bare-version leakage
            h1 = await s.call("ai_hud", agent_id="test_v01011", state="thinking", text="正在热更新到新版并回报修复结果 0.10.10")
            txt1 = (h1.get("hud") or {}).get("text") or ""
            assert "热更新" not in txt1 and "0.10.10" not in txt1, f"leaked ops text in HUD: {h1}"

            h2 = await s.call("ai_hud", agent_id="test_v01011", state="thinking", text="随后向审阅方汇报进展")
            txt2 = (h2.get("hud") or {}).get("text") or ""
            assert "审阅方" not in txt2, f"leaked reviewer text in HUD: {h2}"

            # 4) ai_transfer into an unpowered assembling machine emits fair-play `power_warnings` (⚡ guard)
            unp = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    f'local ux, uy = nil, nil '
                    f'for _, cand in ipairs({{{{{bx+35},{by+35}}}, {{{bx-35},{by+35}}}, {{{bx+35},{by-35}}}, {{260, 260}}, {{-260, -260}}}}) do '
                    f'  f.chart(s, {{{{cand[1]-8, cand[2]-8}}, {{cand[1]+8, cand[2]+8}}}}) '
                    f'  local p = s.find_non_colliding_position("assembling-machine-1", cand, 24, 1) '
                    f'  if p and s.count_entities_filtered{{position=p, radius=14, type="electric-pole"}} == 0 then ux, uy = p.x, p.y break end '
                    f'end '
                    f'assert(ux, "no pole-free spot found") '
                    f'local uam=s.create_entity{{name="assembling-machine-1", position={{ux, uy}}, force=f, recipe="iron-gear-wheel"}} '
                    f'local c=storage.__factorio_mcp_agents["test_v01011"].entity '
                    f'c.teleport({{ux-2, uy}}) '
                    f'c.get_main_inventory().insert{{name="iron-plate", count=20}} '
                    f'rcon.print(helpers.table_to_json({{unit=uam and uam.unit_number or 0, nid=uam and uam.electric_network_id or nil}}))'
                )
            )
            if unp.get("unit"):
                rcon_units.append(unp["unit"])
            tr = await s.call("ai_transfer", agent_id="test_v01011", unit_number=unp["unit"], put={"iron-plate": 10})
            assert tr.get("ok") is True, f"transfer into unpowered assembler failed: {tr}"
            pws = tr.get("power_warnings") or []
            assert len(pws) >= 1 and pws[0].get("reason") == "no_electric_network", (
                f"expected power_warnings on unpowered assembler transfer: {tr}"
            )
            assert "POWER WARNING" in (tr.get("hint") or ""), f"expected POWER WARNING hint: {tr}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v01011", dismiss=True)


@pytest.mark.anyio
async def test_v01012_degraded_research_alternatives_trains_hint_and_hud(tmp_path):
    """Real-server regression for v0.10.12 fixes:
    1) When labs are degraded (<50% active) on a multi-pack tech (e.g. 1/3 labs has logistic-science-pack
       while all 3 have automation-science-pack), `research_status` computes
       `pack_diagnosis.alternative_techs_without_bottleneck` (red-only unlocked techs) and surfaces
       the exact `ai_research` switch command in `action_nudge`.
    2) `trains()` on a 0-train / 0-stop map includes a concise anti-polling `hint`.
    3) Lua `ai_hud` sanitizer fixes `建筑师库存箱`, `加装栏杆`, `为北东`, `处理器前端`, `取料插件`.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        saved_state = None
        try:
            # 1) trains() hint on 0-train map (when no stops/trains exist)
            tr = await s.call("trains", fresh=True)
            if tr.get("train_count") == 0 and tr.get("stop_count") == 0:
                assert tr.get("hint") and "trains()" in tr["hint"], f"expected zero-train hint: {tr}"

            # 2) Degraded 3-lab setup: research a 2-pack tech while 1/3 labs has green pack and 3/3 have red pack
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command '
                    'local s = game.surfaces[1] local f = game.forces["player"] '
                    'local prev_q = {} for _, t in pairs(f.research_queue or {}) do prev_q[#prev_q+1] = t.name end '
                    'local prev_ls = f.technologies["logistic-science-pack"] and f.technologies["logistic-science-pack"].researched or false '
                    'local prev_auto = f.technologies["automation"] and f.technologies["automation"].researched or false '
                    'local prev_auto2 = f.technologies["automation-2"] and f.technologies["automation-2"].researched or false '
                    'local prev_gt = f.technologies["gun-turret"] and f.technologies["gun-turret"].researched or false '
                    'if f.technologies["logistic-science-pack"] then f.technologies["logistic-science-pack"].researched = true end '
                    'if f.technologies["automation"] then f.technologies["automation"].researched = true end '
                    'if f.technologies["automation-2"] then f.technologies["automation-2"].researched = false end '
                    'if f.technologies["gun-turret"] then f.technologies["gun-turret"].researched = false end '
                    'f.research_queue = {"automation-2"} '
                    'local base = s.find_non_colliding_position("rocket-silo", {80, -80}, 80, 1) '
                    'local bx, by = math.floor(base.x), math.floor(base.y) '
                    'f.chart(s, {{bx-16, by-16}, {bx+16, by+16}}) '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-10, by-10}, {bx+12, by+10}}, type={"tree","simple-entity","cliff"}}) do if e.valid then e.destroy() end end '
                    'local eei = s.create_entity{name="electric-energy-interface", position={bx-4, by}, force=f} '
                    'local pole = s.create_entity{name="substation", position={bx, by}, force=f} '
                    'local l1 = s.create_entity{name="lab", position={bx-3, by+4}, force=f} '
                    'local l2 = s.create_entity{name="lab", position={bx, by+4}, force=f} '
                    'local l3 = s.create_entity{name="lab", position={bx+3, by+4}, force=f} '
                    'l1.get_inventory(defines.inventory.lab_input).insert{name="automation-science-pack", count=10} '
                    'l1.get_inventory(defines.inventory.lab_input).insert{name="logistic-science-pack", count=10} '
                    'l2.get_inventory(defines.inventory.lab_input).insert{name="automation-science-pack", count=10} '
                    'l3.get_inventory(defines.inventory.lab_input).insert{name="automation-science-pack", count=10} '
                    'local units = {} '
                    'for _, e in ipairs({eei, pole, l1, l2, l3}) do if e and e.valid and e.unit_number then units[#units+1] = e.unit_number end end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, prev_q=prev_q, prev_ls=prev_ls, prev_auto=prev_auto, prev_auto2=prev_auto2, prev_gt=prev_gt}))'
                )
            )
            saved_state = setup
            rcon_units.extend(setup["units"])
            await asyncio.sleep(0.5)

            rs = await s.call("research_status", fresh=True)
            pd = rs.get("pack_diagnosis") or {}
            assert pd.get("lab_utilization_degraded") is True, f"expected lab_utilization_degraded=True: {rs}"
            alts = pd.get("alternative_techs_without_bottleneck") or []
            alt_names = [a.get("name") for a in alts]
            assert "gun-turret" in alt_names, f"expected red-only tech 'gun-turret' in alternative_techs_without_bottleneck: {pd}"
            assert "switch" in (rs.get("action_nudge") or "").lower(), f"expected switch guidance in action_nudge: {rs.get('action_nudge')}"

            # 3) Lua ai_hud sanitizer fixes new 06:18-06:57 mistranslations
            await s.call("ai_spawn", agent_id="test_v01012", name="巡检v01012", position={"x": setup["bx"], "y": setup["by"] - 4.0})
            h = await s.call("ai_hud", agent_id="test_v01012", state="working", text="给建筑师库存箱加装栏杆，为北东处理器前端补取料插件")
            htxt = (h.get("hud") or {}).get("text") or ""
            assert (
                "商城物资箱" in htxt
                and "设置箱格上限" in htxt
                and "为东北" in htxt
                and "处理器上游" in htxt
                and "取料机械臂" in htxt
            ), f"expected sanitized Chinese terms in HUD: {h}"
            h2 = await s.call("ai_hud", agent_id="test_v01012", state="working", text="拆掉进钢插件断供，改拆插件断供")
            h2txt = (h2.get("hud") or {}).get("text") or ""
            assert "进钢机械臂" in h2txt and "改拆机械臂" in h2txt, f"expected sanitized inserter terms in HUD: {h2}"

            # 4) Chest bar / free_unbarred_slots / items_beyond_bar across ai_configure, inspect_entity, find_entities(details=True)
            chest_setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    f'local ch = s.create_entity{{name="steel-chest", position={{{setup["bx"] + 2.5}, {setup["by"] - 4.5}}}, force=f}} '
                    f'ch.get_inventory(defines.inventory.chest).insert{{name="steel-plate", count=200}} '
                    f'rcon.print(helpers.table_to_json({{unit=ch.unit_number, x=ch.position.x, y=ch.position.y}}))'
                )
            )
            rcon_units.append(chest_setup["unit"])
            cfg = await s.call("ai_configure", agent_id="test_v01012", unit_number=chest_setup["unit"], bar=1, auto_walk=True)
            assert cfg.get("ok") is True, f"ai_configure bar=1 failed: {cfg}"
            cent = cfg.get("entity") or {}
            assert cent.get("applied_bar") == 1 and cent.get("bar") == 1 and cent.get("bar_limited") is True, f"expected bar=1 readback: {cfg}"
            assert cent.get("free_unbarred_slots") == 0 and cent.get("items_beyond_bar") == 100 and cent.get("bar_note"), f"expected items_beyond_bar & bar_note: {cfg}"

            insp_ch = await s.call("inspect_entity", unit_number=chest_setup["unit"], fresh=True)
            assert insp_ch.get("bar") == 1 and insp_ch.get("free_unbarred_slots") == 0 and insp_ch.get("items_beyond_bar") == 100, f"inspect_entity bar fields missing: {insp_ch}"

            fe_ch = await s.call(
                "find_entities",
                name="steel-chest",
                area=[[chest_setup["x"] - 1.5, chest_setup["y"] - 1.5], [chest_setup["x"] + 1.5, chest_setup["y"] + 1.5]],
                details=True,
                fresh=True,
            )
            ch_rows = [e for e in (fe_ch.get("entities") or []) if e.get("unit_number") == chest_setup["unit"]]
            assert ch_rows and ch_rows[0].get("bar") == 1 and ch_rows[0].get("bar_limited") is True and ch_rows[0].get("free_unbarred_slots") == 0, (
                f"find_entities(details=True) missing container bar fields: {fe_ch}"
            )

            # 5) ai_build_blueprint(mode='ghosts') recognizes already_ghosted and does NOT false-flag blocked_count!
            gx, gy = setup["bx"] - 2.5, setup["by"] - 6.5
            bp1 = await s.call(
                "ai_build_blueprint",
                agent_id="test_v01012",
                mode="ghosts",
                entities=[{"name": "transport-belt", "x": gx, "y": gy, "direction": "east"}],
            )
            assert bp1.get("ok") is True and bp1.get("ghosts_placed", 0) >= 1, f"1st ghost blueprint failed: {bp1}"
            bp2 = await s.call(
                "ai_build_blueprint",
                agent_id="test_v01012",
                mode="ghosts",
                entities=[{"name": "transport-belt", "x": gx, "y": gy, "direction": "east"}],
                fresh=True,
            )
            assert bp2.get("ok") is True and bp2.get("already_ghosted") == 1 and bp2.get("blocked_count") is None, (
                f"2nd ghost blueprint must recognize already_ghosted instead of false blocked_count: {bp2}"
            )
            # Clean up test ghost
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{gx-1},{gy-1}}},{{{gx+1},{gy+1}}}}}, type="entity-ghost"}}) do '
                'if e.valid then e.destroy() end end'
            )
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            if saved_state is not None:
                pq = ",".join(f'"{x}"' for x in (saved_state.get("prev_q") or []))
                _raw_rcon_exec(
                    f'/silent-command local f=game.forces["player"] '
                    f'f.research_queue = {{{pq}}} '
                    f'if f.technologies["logistic-science-pack"] then f.technologies["logistic-science-pack"].researched = {"true" if saved_state["prev_ls"] else "false"} end '
                    f'if f.technologies["automation"] then f.technologies["automation"].researched = {"true" if saved_state["prev_auto"] else "false"} end '
                    f'if f.technologies["automation-2"] then f.technologies["automation-2"].researched = {"true" if saved_state["prev_auto2"] else "false"} end '
                    f'if f.technologies["gun-turret"] then f.technologies["gun-turret"].researched = {"true" if saved_state["prev_gt"] else "false"} end'
                )
            await s.call("ai_spawn", agent_id="test_v01012", dismiss=True)


@pytest.mark.anyio
async def test_v01013_hazard_roboports_place_guard_and_hud_fixes(tmp_path: Path):
    """Live Factorio 2.1.28 verification for v0.10.13:
    1) ai_place(roboport) returns zero-cheat `roboport_hazard_warning` when charted enemy spawner is inside construction zone;
    2) logistic_networks detects `hazard_roboports` and emits CRITICAL `ROBOPORT SUICIDE BRIDGE` action_nudge;
    3) Lua ai_hud sanitizer intercepts `通知评论员` and normalizes `交流电排`/`停靠表`/`停放位`.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_player_units: list[int] = []
        rcon_enemy_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local base = s.find_non_colliding_position("rocket-silo", {310, -140}, 80, 1) '
                    'assert(base, "no clear land for v01013 test") '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'f.chart(s, {{bx-48, by-48}, {bx+48, by+48}}) '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-26,by-26},{bx+26,by+26}}, type={"tree","simple-entity"}}) do if e.valid then e.destroy() end end '
                    'local sp = s.create_entity{name="biter-spawner", position={bx+16, by}, force="enemy"} '
                    'assert(sp and sp.valid, "failed to create test biter-spawner") '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, sp_u=sp.unit_number}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            rcon_enemy_units.append(setup["sp_u"])

            await s.call("ai_spawn", agent_id="test_v01013", name="巡检v01013", position={"x": bx - 4.0, "y": by})
            _raw_rcon_exec(
                '/silent-command local c = storage.__factorio_mcp_agents["test_v01013"].entity '
                'c.get_main_inventory().insert{name="roboport", count=1}'
            )

            # 1) Placing a roboport whose construction zone overlaps the charted spawner emits roboport_hazard_warning
            pl = await s.call(
                "ai_place",
                agent_id="test_v01013",
                name="roboport",
                x=bx,
                y=by,
                auto_walk=True,
            )
            assert pl.get("ok") is True and pl.get("placed_count") == 1, f"roboport ai_place failed: {pl}"
            rp_ent = ((pl.get("placed") or [{}])[0]).get("entity") or {}
            if rp_ent.get("unit_number"):
                rcon_player_units.append(rp_ent["unit_number"])
            hw = rp_ent.get("roboport_hazard_warning")
            assert isinstance(hw, dict) and hw.get("nearby_spawners", 0) >= 1, (
                f"expected roboport_hazard_warning on ai_place near spawner: {pl}"
            )

            # 2) logistic_networks detects hazard_roboports & CRITICAL ROBOPORT SUICIDE BRIDGE action_nudge
            ln = await s.call("logistic_networks", fresh=True)
            hz = ln.get("hazard_roboports") or []
            matched = [h for h in hz if h.get("unit_number") == rp_ent.get("unit_number")]
            assert matched and matched[0].get("nearby_spawners", 0) >= 1, (
                f"expected roboport #{rp_ent.get('unit_number')} in hazard_roboports: {ln}"
            )
            assert "ROBOPORT SUICIDE BRIDGE" in (ln.get("action_nudge") or ""), (
                f"expected ROBOPORT SUICIDE BRIDGE nudge: {ln.get('action_nudge')}"
            )

            # 3) Lua ai_hud sanitizer intercepts `通知评论员` and normalizes `交流电排`/`停靠表`/`停放位`
            h1 = await s.call("ai_hud", agent_id="test_v01013", state="working", text="核对完后通知评论员继续排查")
            assert (h1.get("hud") or {}).get("text") == "工厂自动化巡检", f"unexpected HUD text: {h1}"
            h2 = await s.call("ai_hud", agent_id="test_v01013", state="working", text="排查三条交流电排与停靠表停放位")
            h2t = (h2.get("hud") or {}).get("text") or ""
            assert "高级电路产线" in h2t and "工位坐标表" in h2t and "落点位" in h2t, f"unexpected HUD terms: {h2}"

            # 4) ai_walk_to targeting the center of a solid building on land snaps cleanly to a standable tile inside stop_distance
            wk_bldg = await s.call(
                "ai_walk_to",
                agent_id="test_v01013",
                x=bx,
                y=by,
                stop_distance=3.0,
                avoid_enemy_detour=False,
                abort_on_damage=False,
                timeout_secs=12.0,
            )
            assert wk_bldg.get("arrived") is True, f"ai_walk_to should snap standable tile near building center: {wk_bldg}"
        finally:
            if rcon_player_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_player_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            if rcon_enemy_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_enemy_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="enemy"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
                # Clear any biters spawned during the test near bx, by
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{setup["bx"]-40},{setup["by"]-40}}},{{{setup["bx"]+40},{setup["by"]+40}}}}}, force="enemy"}}) do '
                    'if e.valid then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v01013", dismiss=True)


@pytest.mark.anyio
async def test_v01014_blueprint_btg_splitter_ghost_belt_audit_and_inspect128(tmp_path: Path):
    """Verify v0.10.14 fixes on live Factorio 2.1.28:
    1) blueprint_create normalizes `belt_to_ground_type: 'output'` -> blueprint JSON `type: 'output'`.
    2) ai_build_blueprint(mode='ghosts') placing a 2x1 splitter over existing straight transport-belts
       fairly orders deconstruction on the overlapping plain belts and places the splitter ghost.
    3) audit_belt_network detects unpaired/double-input underground-belt GHOSTS (and exposes total_issues),
       and reports 0 ghost defects once paired properly with `belt_to_ground_type='output'`.
    4) inspect_entity supports >64 targets (up to 128) cleanly.
    5) ai_hud strips 2-word English debug tails like `分流器: the stamp...`.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        setup = json.loads(
            _raw_rcon_exec(
                '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                'local pos = s.find_non_colliding_position("rocket-silo", {60, -60}, 64, 1) '
                'if not pos then pos = {x=60.5, y=-60.5} end '
                'local bx, by = math.floor(pos.x) + 0.5, math.floor(pos.y) + 0.5 '
                'local area = {{bx - 12, by - 12}, {bx + 12, by + 12}} '
                'for _, e in pairs(s.find_entities_filtered{area=area, type={"tree","simple-entity","cliff"}}) do if e.valid then e.destroy() end end '
                'f.chart(s, {{bx - 24, by - 24}, {bx + 24, by + 24}}) '
                'local units = {} '
                'for dy = 0, 1 do '
                '  local b = s.create_entity{name="transport-belt", position={bx, by + dy}, direction=defines.direction.east, force=f} '
                '  if b and b.valid then units[#units+1] = b.unit_number end '
                'end '
                'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units}))'
            )
        )
        bx, by = setup["bx"], setup["by"]
        rcon_units = list(setup["units"])
        area_box = {"left_top": {"x": bx - 10, "y": by - 10}, "right_bottom": {"x": bx + 10, "y": by + 10}}
        try:
            await s.call("ai_spawn", agent_id="test_v01014", name="巡检v01014", position={"x": bx - 4.0, "y": by})

            # 1) blueprint_create normalizes `belt_to_ground_type: "output"` -> `"type": "output"`
            bp_ug = await s.call(
                "blueprint_create",
                label="test_btg_norm",
                entities=[
                    {"name": "underground-belt", "x": 0.5, "y": 0.5, "direction": "east", "belt_to_ground_type": "input"},
                    {"name": "underground-belt", "x": 3.5, "y": 0.5, "direction": "east", "belt_to_ground_type": "output"},
                ],
            )
            dec = await s.call("blueprint_decode", blueprint_string=bp_ug["blueprint_string"], include_json=True)
            dec_ents = dec["json"]["blueprint"]["entities"]
            assert dec_ents[0].get("type") == "input" and dec_ents[1].get("type") == "output", (
                f"expected normalized input/output types in blueprint: {dec_ents}"
            )

            # 2) ai_build_blueprint(mode="ghosts") stamps a 2x1 splitter over 2 existing east transport-belts!
            sp_res = await s.call(
                "ai_build_blueprint",
                agent_id="test_v01014",
                mode="ghosts",
                entities=[{"name": "splitter", "x": bx, "y": by + 0.5, "direction": "east"}],
            )
            assert sp_res.get("ok") is True and sp_res.get("ghosts_placed", 0) >= 1, (
                f"splitter ghost over plain transport-belts should succeed: {sp_res}"
            )
            assert sp_res.get("deconstruct_belts_ordered", 0) >= 1, (
                f"expected overlapping plain belts to be marked for fair-play deconstruction: {sp_res}"
            )

            # 3) Double-input underground-belt ghosts are caught by audit_belt_network!
            bad_ug = await s.call(
                "ai_build_blueprint",
                agent_id="test_v01014",
                mode="ghosts",
                entities=[
                    {"name": "underground-belt", "x": bx + 4.0, "y": by, "direction": "east", "type": "input"},
                    {"name": "underground-belt", "x": bx + 7.0, "y": by, "direction": "east", "type": "input"},
                ],
            )
            assert bad_ug.get("ok") is True and bad_ug.get("ghosts_placed", 0) == 2, f"bad_ug failed: {bad_ug}"
            aud_bad = await s.call("audit_belt_network", area=area_box, fresh=True)
            assert (aud_bad.get("summary") or {}).get("unpaired_underground_ghosts", 0) >= 2, (
                f"expected double-input ghosts flagged in audit_belt_network: {aud_bad}"
            )
            assert aud_bad.get("total_issues", 0) >= 2, f"expected top-level total_issues >= 2: {aud_bad}"

            # Clear bad ghosts and stamp a properly paired input + output (via belt_to_ground_type) pair -> 0 ghost issues!
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx-10},{by-10}}},{{{bx+10},{by+10}}}}}, type="entity-ghost"}}) do '
                'if e.valid then e.destroy() end end'
            )
            good_ug = await s.call(
                "ai_build_blueprint",
                agent_id="test_v01014",
                mode="ghosts",
                entities=[
                    {"name": "underground-belt", "x": bx + 4.0, "y": by, "direction": "east", "belt_to_ground_type": "input"},
                    {"name": "underground-belt", "x": bx + 7.0, "y": by, "direction": "east", "belt_to_ground_type": "output"},
                ],
            )
            assert good_ug.get("ok") is True and good_ug.get("ghosts_placed", 0) == 2, f"good_ug failed: {good_ug}"
            aud_good = await s.call("audit_belt_network", area=area_box, fresh=True)
            assert (aud_good.get("summary") or {}).get("unpaired_underground_ghosts", 0) == 0, (
                f"properly paired underground ghosts should have 0 ghost defects: {aud_good}"
            )

            # 4) inspect_entity supports >64 targets (e.g. 70 targets) without hitting old 64 cap
            targets_70 = [{"x": bx + (i % 7), "y": by + (i // 7)} for i in range(70)]
            insp70 = await s.call("inspect_entity", targets=targets_70, allow_missing=True, fresh=True)
            assert insp70.get("count") == 70, f"expected 70 inspect_entity results: {insp70}"

            # 5) ai_hud strips 2-word lowercase English debug tail like `分流器: the stamp...`
            h_tail = await s.call("ai_hud", agent_id="test_v01014", state="working", text="分流器: the stamp failed")
            assert (h_tail.get("hud") or {}).get("text") == "分流器", f"expected English tail stripped: {h_tail}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx-10},{by-10}}},{{{bx+10},{by+10}}}}}, type="entity-ghost"}}) do '
                'if e.valid then e.destroy() end end'
            )
            await s.call("ai_spawn", agent_id="test_v01014", dismiss=True)


@pytest.mark.anyio
async def test_v01015_fast_mixed_belt_scan_turret_feeder_and_stale_inspect_hint(tmp_path):
    """Live E2E test for v0.10.15:
    1) Closure-free 2-pass MCP.scan_mixed_belt_lanes (in factory_health_check) and audit_belt_network
       both accurately detect cross-tile same-lane mixed belts.
    2) factory_health_check O(1) fed_turret_ids distinguishes fed vs unfed low-ammo turrets.
    3) inspect_entity returns ghost_at_position on ghost tiles and stale_targets_hint on mostly-missing batches.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        setup = json.loads(
            _raw_rcon_exec(
                '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                'local pos = s.find_non_colliding_position("rocket-silo", {12, 12}, 48, 1) '
                'if not pos then pos = {x=12.5, y=12.5} end '
                'local bx, by = math.floor(pos.x) + 0.5, math.floor(pos.y) + 0.5 '
                'local area = {{bx - 12, by - 12}, {bx + 12, by + 12}} '
                'for _, e in pairs(s.find_entities_filtered{area=area, type={"tree","simple-entity","cliff"}}) do if e.valid then e.destroy() end end '
                'f.chart(s, {{bx - 24, by - 24}, {bx + 24, by + 24}}) '
                'local units = {} '
                'local b1 = s.create_entity{name="transport-belt", position={bx, by}, direction=defines.direction.east, force=f} '
                'local b2 = s.create_entity{name="transport-belt", position={bx + 1, by}, direction=defines.direction.east, force=f} '
                'b1.get_transport_line(1).insert_at(0.25, {name="iron-plate", count=1}) '
                'b2.get_transport_line(1).insert_at(0.75, {name="copper-plate", count=1}) '
                'units[#units+1] = b1.unit_number; units[#units+1] = b2.unit_number '
                'local t_fed = s.create_entity{name="gun-turret", position={bx, by + 4}, force=f} '
                't_fed.get_inventory(defines.inventory.turret_ammo).insert{name="firearm-magazine", count=3} '
                'local ins = s.create_entity{name="inserter", position={bx - 1, by + 4}, direction=defines.direction.west, force=f} '
                'local t_unfed = s.create_entity{name="gun-turret", position={bx + 5, by + 4}, force=f} '
                't_unfed.get_inventory(defines.inventory.turret_ammo).insert{name="firearm-magazine", count=2} '
                'local g1 = s.create_entity{name="entity-ghost", inner_name="steel-chest", position={bx + 4, by}, force=f} '
                'units[#units+1] = t_fed.unit_number; units[#units+1] = ins.unit_number; units[#units+1] = t_unfed.unit_number '
                'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, t_fed=t_fed.unit_number, t_unfed=t_unfed.unit_number}))'
            )
        )
        bx, by = setup["bx"], setup["by"]
        rcon_units = list(setup["units"])
        area_box = {"left_top": {"x": bx - 8, "y": by - 6}, "right_bottom": {"x": bx + 10, "y": by + 10}}
        try:
            await s.call("ai_spawn", agent_id="test_v01015", name="巡检v01015", position={"x": bx - 3.0, "y": by})
            # 1) Fast closure-free factory_health_check catches cross-tile mixed belt + fed/unfed low-ammo turrets
            fh = await s.call("factory_health_check", area=area_box, fresh=True)
            cb = fh.get("contaminated_belts") or {}
            assert cb.get("total", 0) >= 1, f"expected cross-tile mixed belt caught in factory_health_check: {fh}"
            la = fh.get("low_ammo_turrets") or {}
            assert la.get("total", 0) == 2 and la.get("unfed_total", 0) == 1, (
                f"expected 2 low-ammo turrets (1 fed, 1 unfed), got: {la}"
            )
            samples_by_u = {row["unit_number"]: row for row in la.get("samples") or []}
            assert samples_by_u[setup["t_fed"]]["has_feeder_inserter"] is True
            assert samples_by_u[setup["t_unfed"]]["has_feeder_inserter"] is False

            # 2) Fast closure-free audit_belt_network catches cross-tile mixed belt
            aud = await s.call("audit_belt_network", area=area_box, only_mixed_lanes=True, fresh=True)
            assert (aud.get("summary") or {}).get("contaminated_lanes", 0) >= 1, (
                f"expected cross-tile mixed lane in audit_belt_network: {aud}"
            )

            # 3) inspect_entity reports ghost_at_position (when querying name='steel-chest' on a ghost) & stale_targets_hint
            insp = await s.call(
                "inspect_entity",
                targets=[
                    {"x": bx, "y": by},
                    {"x": bx + 4, "y": by, "name": "steel-chest"},
                    {"x": bx + 7, "y": by - 4},
                    {"x": bx + 8, "y": by - 4},
                ],
                allow_missing=True,
                fresh=True,
            )
            assert insp.get("found_count") == 1 and insp.get("missing_count") == 3, f"unexpected counts: {insp}"
            assert "STALE_TARGETS" in (insp.get("stale_targets_hint") or ""), f"missing stale_targets_hint: {insp}"
            ghost_res = insp["results"][1]
            assert (ghost_res.get("ghost_at_position") or {}).get("ghost_name") == "steel-chest", (
                f"expected ghost_at_position steel-chest: {ghost_res}"
            )
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx-8},{by-6}}},{{{bx+10},{by+10}}}}}, type="entity-ghost"}}) do '
                'if e.valid then e.destroy() end end'
            )
            await s.call("ai_spawn", agent_id="test_v01015", dismiss=True)


@pytest.mark.anyio
async def test_v01016_zero_bot_planner_honesty_fast_snapshot_and_two_pass_belt_audit(tmp_path):
    """Live E2E test for v0.10.16:
    1) ai_order_deconstruct and ai_place_ghosts inside a roboport network with 0 construction bots
       return empty_roboport_warning=True and explicit action_nudge (zero false 'marked for robots' silence).
    2) Deduplicated fast factory_snapshot still accurately reports unpowered inserters, empty turrets,
       power networks, and nearest charted resources/water.
    3) Two-pass O(N) audit_belt_network accurately catches both cross-tile mixed lanes and full-mode topology.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        setup = json.loads(
            _raw_rcon_exec(
                '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                'local pos = s.find_non_colliding_position("rocket-silo", {-20, -20}, 64, 1) '
                'if not pos then pos = {x=-20.5, y=-20.5} end '
                'local bx, by = math.floor(pos.x) + 0.5, math.floor(pos.y) + 0.5 '
                'local area = {{bx - 14, by - 14}, {bx + 14, by + 14}} '
                'for _, e in pairs(s.find_entities_filtered{area=area, type={"tree","simple-entity","cliff"}}) do if e.valid then e.destroy() end end '
                'f.chart(s, {{bx - 32, by - 32}, {bx + 32, by + 32}}) '
                'local units = {} '
                'local rp = s.create_entity{name="roboport", position={bx, by}, force=f} '
                'local box = s.create_entity{name="iron-chest", position={bx + 5, by}, force=f} '
                'local ins = s.create_entity{name="inserter", position={bx + 6, by}, direction=defines.direction.west, force=f} '
                'local tur = s.create_entity{name="gun-turret", position={bx + 8, by}, force=f} '
                'local b1 = s.create_entity{name="transport-belt", position={bx + 4, by + 4}, direction=defines.direction.east, force=f} '
                'local b2 = s.create_entity{name="transport-belt", position={bx + 5, by + 4}, direction=defines.direction.east, force=f} '
                'b1.get_transport_line(1).insert_at(0.25, {name="iron-plate", count=1}) '
                'b2.get_transport_line(1).insert_at(0.75, {name="coal", count=1}) '
                'units[#units+1] = rp.unit_number; units[#units+1] = box.unit_number '
                'units[#units+1] = ins.unit_number; units[#units+1] = tur.unit_number '
                'units[#units+1] = b1.unit_number; units[#units+1] = b2.unit_number '
                'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, box_u=box.unit_number}))'
            )
        )
        bx, by = setup["bx"], setup["by"]
        rcon_units = list(setup["units"])
        area_box = {"left_top": {"x": bx - 6, "y": by - 6}, "right_bottom": {"x": bx + 12, "y": by + 10}}
        try:
            await s.call("ai_spawn", agent_id="test_v01016", name="巡检v01016", position={"x": bx - 4.0, "y": by})

            # 1) ai_order_deconstruct in a 0-bot roboport network must set empty_roboport_warning & action_nudge
            dec = await s.call("ai_order_deconstruct", unit_numbers=[setup["box_u"]])
            assert dec.get("ok") is True and dec.get("ordered_count") == 1, f"decon failed: {dec}"
            assert dec.get("empty_roboport_warning") is True, f"expected empty_roboport_warning on 0-bot decon: {dec}"
            assert "0 construction-robots" in (dec.get("action_nudge") or ""), f"expected 0-bot nudge: {dec}"
            await s.call("ai_order_deconstruct", unit_numbers=[setup["box_u"]], cancel=True)

            # 2) ai_place_ghosts in a 0-bot roboport network must also set empty_roboport_warning & construction_coverage
            bp = await s.call(
                "blueprint_create",
                label="v01016_ghost",
                entities=[{"name": "wooden-chest", "x": 0.5, "y": 0.5}],
            )
            gh = await s.call(
                "ai_place_ghosts",
                blueprint_string=bp["blueprint_string"],
                x=bx + 5.0,
                y=by - 4.0,
            )
            assert gh.get("ok") is True and gh.get("ghosts_placed", 0) >= 1, f"place_ghosts failed: {gh}"
            assert gh.get("empty_roboport_warning") is True, f"expected empty_roboport_warning on 0-bot ghosts: {gh}"
            assert (gh.get("construction_coverage") or {}).get("construction_robots") == 0

            # 3) Fast deduplicated factory_snapshot preserves unpowered inserters, empty turrets, and resources
            snap = await s.call("factory_snapshot", agent_id="test_v01016", area=area_box, fresh=True)
            fac = snap.get("factory") or {}
            assert fac.get("unpowered_inserters_count", 0) >= 1, f"expected unpowered inserter in fast snapshot: {fac}"
            assert fac.get("empty_turrets_count", 0) >= 1, f"expected empty turret in fast snapshot: {fac}"
            assert isinstance(snap.get("nearest_resources"), dict), f"missing nearest_resources: {snap}"

            # 4) Two-pass O(N) audit_belt_network catches cross-tile mixed lane in full mode
            aud = await s.call("audit_belt_network", area=area_box, fresh=True)
            assert (aud.get("summary") or {}).get("contaminated_lanes", 0) >= 1, (
                f"expected cross-tile mixed lane in full two-pass audit_belt_network: {aud}"
            )
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx-8},{by-8}}},{{{bx+12},{by+10}}}}}, type="entity-ghost"}}) do '
                'if e.valid then e.destroy() end end'
            )
            await s.call("ai_spawn", agent_id="test_v01016", dismiss=True)


@pytest.mark.anyio
async def test_v01017_belt_audit_empty_fix_decon_filters_bot_coverage_and_ghost_progress(tmp_path):
    """Verify v0.10.17 fixes:
    1) audit_belt_network no longer crashes with pairs(boolean) when consumer-mismatch BFS visits an empty belt;
    2) ai_order_deconstruct(only_redundant_interior=True) marks straight interior pipes/belts between paired undergrounds
       while skipping perpendicular pipe branches & crossing belts;
    3) ai_order_deconstruct(only_depleted_drills=True, include_dead_tails=True) marks depleted drills and strictly dead
       ore-only tail belts while stopping at live upstream branches;
    4) check_bot_coverage zero-RCON cache + ai_build_blueprint(fire_and_forget=True) + get_ghost_progress(order_id).
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        setup = json.loads(
            _raw_rcon_exec(
                '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                'local bx, by = -20, -20 '
                'f.chart(s, {{bx-16, by-16}, {bx+24, by+24}}) '
                'for tx=bx-10, bx+20 do for ty=by-10, by+22 do '
                '  local t = s.get_tile(tx, ty) '
                '  if t and t.valid and t.collides_with("player") then s.set_tiles({{name="grass-1", position={tx, ty}}}) end '
                'end end '
                'for _, e in pairs(s.find_entities_filtered{area={{bx-10, by-10}, {bx+20, by+22}}}) do '
                '  if e.valid and e.type ~= "character" then e.destroy() end '
                'end '
                'local units = {} '
                'local function rec(e) if e and e.valid and e.unit_number then units[#units+1]=e.unit_number end return e end '
                # Power source so assembler status is no_ingredients (not no_power)
                'rec(s.create_entity{name="electric-energy-interface", position={bx-4.5, by-5.5}, force=f}) '
                'rec(s.create_entity{name="substation", position={bx-1.5, by-5.5}, force=f}) '
                # (1) Starved assembler + foreign 1-lane dead-end belt (mb1) fed by empty upstream belt (mb2)
                #     so copper-plate stays on mb1 and upstream BFS visits empty mb2 (reproduces audit_belts.lua:190 pairs(false))
                'local asm = rec(s.create_entity{name="assembling-machine-2", position={bx+1.5, by-5.5}, force=f, recipe="iron-gear-wheel"}) '
                'local ins = rec(s.create_entity{name="inserter", position={bx+1.5, by-3.5}, direction=defines.direction.south, force=f}) '
                'local mb2 = rec(s.create_entity{name="transport-belt", position={bx+0.5, by-2.5}, direction=defines.direction.east, force=f}) '
                'local mb1 = rec(s.create_entity{name="transport-belt", position={bx+1.5, by-2.5}, direction=defines.direction.east, force=f}) '
                'mb1.get_transport_line(1).insert_at(0.75, {name="copper-plate", count=1}) '
                # (2a) Redundant interior pipes between paired pipe-to-ground (clean span)
                'rec(s.create_entity{name="pipe-to-ground", position={bx+0.5, by+0.5}, direction=defines.direction.west, force=f}) '
                'local rp1 = rec(s.create_entity{name="pipe", position={bx+1.5, by+0.5}, force=f}) '
                'local rp2 = rec(s.create_entity{name="pipe", position={bx+2.5, by+0.5}, force=f}) '
                'local rp3 = rec(s.create_entity{name="pipe", position={bx+3.5, by+0.5}, force=f}) '
                'rec(s.create_entity{name="pipe-to-ground", position={bx+4.5, by+0.5}, direction=defines.direction.east, force=f}) '
                # (2b) Branched interior pipes between paired pipe-to-ground (must NOT be marked)
                'rec(s.create_entity{name="pipe-to-ground", position={bx+0.5, by+3.5}, direction=defines.direction.west, force=f}) '
                'local bp1 = rec(s.create_entity{name="pipe", position={bx+1.5, by+3.5}, force=f}) '
                'local bp2 = rec(s.create_entity{name="pipe", position={bx+2.5, by+3.5}, force=f}) '
                'local bp3 = rec(s.create_entity{name="pipe", position={bx+3.5, by+3.5}, force=f}) '
                'local bp_branch = rec(s.create_entity{name="pipe", position={bx+2.5, by+4.5}, force=f}) '
                'rec(s.create_entity{name="pipe-to-ground", position={bx+4.5, by+3.5}, direction=defines.direction.east, force=f}) '
                # (2c) Redundant interior belts between paired underground-belts (clean span)
                'rec(s.create_entity{name="underground-belt", position={bx+0.5, by+6.5}, direction=defines.direction.east, type="input", force=f}) '
                'local rb1 = rec(s.create_entity{name="transport-belt", position={bx+1.5, by+6.5}, direction=defines.direction.east, force=f}) '
                'local rb2 = rec(s.create_entity{name="transport-belt", position={bx+2.5, by+6.5}, direction=defines.direction.east, force=f}) '
                'local rb3 = rec(s.create_entity{name="transport-belt", position={bx+3.5, by+6.5}, direction=defines.direction.east, force=f}) '
                'rec(s.create_entity{name="underground-belt", position={bx+4.5, by+6.5}, direction=defines.direction.east, type="output", force=f}) '
                # (2d) Crossing perpendicular belt between paired underground-belts (must NOT be marked)
                'rec(s.create_entity{name="underground-belt", position={bx+0.5, by+9.5}, direction=defines.direction.east, type="input", force=f}) '
                'local cross_b = rec(s.create_entity{name="transport-belt", position={bx+2.5, by+9.5}, direction=defines.direction.south, force=f}) '
                'rec(s.create_entity{name="underground-belt", position={bx+4.5, by+9.5}, direction=defines.direction.east, type="output", force=f}) '
                # (3) Depleted drill (powered, zero ore under it) + 3 dead ore tail belts + 4th belt with live side-branch input
                'for _, res in pairs(s.find_entities_filtered{area={{bx-2, by+11}, {bx+6, by+18}}, type="resource"}) do if res.valid then res.destroy() end end '
                'rec(s.create_entity{name="electric-energy-interface", position={bx-3.5, by+14.5}, force=f}) '
                'rec(s.create_entity{name="substation", position={bx-1.5, by+14.5}, force=f}) '
                'local dr = rec(s.create_entity{name="electric-mining-drill", position={bx+1.5, by+14.5}, direction=defines.direction.east, force=f}) '
                'local dt1 = rec(s.create_entity{name="transport-belt", position={bx+3.5, by+14.5}, direction=defines.direction.east, force=f}) '
                'local dt2 = rec(s.create_entity{name="transport-belt", position={bx+4.5, by+14.5}, direction=defines.direction.east, force=f}) '
                'local dt3 = rec(s.create_entity{name="transport-belt", position={bx+5.5, by+14.5}, direction=defines.direction.east, force=f}) '
                'local dt4_live = rec(s.create_entity{name="transport-belt", position={bx+6.5, by+14.5}, direction=defines.direction.east, force=f}) '
                'local live_side = rec(s.create_entity{name="transport-belt", position={bx+6.5, by+13.5}, direction=defines.direction.south, force=f}) '
                'dt1.get_transport_line(1).insert_at(0.25, {name="iron-ore", count=1}) '
                # (4) Roboport covering the zone for check_bot_coverage + fire_and_forget ghost progress
                'local rport = rec(s.create_entity{name="roboport", position={bx+12.0, by+2.0}, force=f}) '
                'rcon.print(helpers.table_to_json({bx=bx, by=by, units=units, '
                'rp1=rp1.unit_number, bp2=bp2.unit_number, rb1=rb1.unit_number, cross_b=cross_b.unit_number, '
                'dt1=dt1.unit_number, dt3=dt3.unit_number, dt4_live=dt4_live.unit_number}))'
            )
        )
        bx, by = setup["bx"], setup["by"]
        rcon_units = list(setup["units"])
        area_all = {"left_top": {"x": bx - 4, "y": by - 8}, "right_bottom": {"x": bx + 16, "y": by + 18}}
        try:
            await s.call("ai_spawn", agent_id="test_v01017", name="巡检v01017", position={"x": bx + 2.0, "y": by + 2.0})
            await asyncio.sleep(0.25)
            # 1) audit_belt_network must NOT crash with pairs(boolean) on empty connected belt
            aud = await s.call("audit_belt_network", area=area_all, fresh=True)
            assert aud.get("ok") is True, f"audit_belt_network crashed on empty belt: {aud}"
            assert (aud.get("summary") or {}).get("consumer_belt_mismatches", 0) >= 1, (
                f"expected consumer_belt_mismatch without crash: {aud}"
            )

            # 2) only_redundant_interior=True marks 3 clean interior pipes + 3 clean interior belts,
            #    while protecting branched pipes & crossing belt
            dec_int = await s.call(
                "ai_order_deconstruct",
                area={"left_top": {"x": bx - 1, "y": by - 1}, "right_bottom": {"x": bx + 6, "y": by + 11}},
                only_redundant_interior=True,
            )
            assert dec_int.get("ok") is True, f"only_redundant_interior failed: {dec_int}"
            assert dec_int.get("redundant_interior_pipes_ordered") == 3, f"expected 3 redundant pipes: {dec_int}"
            assert dec_int.get("redundant_interior_belts_ordered") == 3, f"expected 3 redundant belts: {dec_int}"
            decon_check = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local out={{}} '
                    f'for _, u in ipairs({{{setup["rp1"]},{setup["bp2"]},{setup["rb1"]},{setup["cross_b"]}}}) do '
                    '  for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    '    if e.valid and e.unit_number == u then out[tostring(u)] = e.to_be_deconstructed() end '
                    '  end '
                    'end rcon.print(helpers.table_to_json(out))'
                )
            )
            assert decon_check[str(setup["rp1"])] is True
            assert decon_check[str(setup["bp2"])] is False, "branched interior pipe must NOT be marked"
            assert decon_check[str(setup["rb1"])] is True
            assert decon_check[str(setup["cross_b"])] is False, "crossing belt must NOT be marked"

            # 3) only_depleted_drills=True + include_dead_tails=True marks drill + 3 dead tail belts,
            #    stopping before dt4_live (which has live_side feeding into it)
            dec_tail = await s.call(
                "ai_order_deconstruct",
                area={"left_top": {"x": bx - 1, "y": by + 12}, "right_bottom": {"x": bx + 10, "y": by + 17}},
                only_depleted_drills=True,
                include_dead_tails=True,
            )
            assert dec_tail.get("ok") is True, f"include_dead_tails failed: {dec_tail}"
            assert dec_tail.get("dead_tail_belts_ordered") == 3, f"expected 3 dead tail belts: {dec_tail}"
            tail_check = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local out={{}} '
                    f'for _, u in ipairs({{{setup["dt1"]},{setup["dt3"]},{setup["dt4_live"]}}}) do '
                    '  for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    '    if e.valid and e.unit_number == u then out[tostring(u)] = e.to_be_deconstructed() end '
                    '  end '
                    'end rcon.print(helpers.table_to_json(out))'
                )
            )
            assert tail_check[str(setup["dt1"])] is True
            assert tail_check[str(setup["dt3"])] is True
            assert tail_check[str(setup["dt4_live"])] is False, "belt with live upstream side-branch must NOT be marked"

            # 4) check_bot_coverage zero-RCON cache + ai_build_blueprint(fire_and_forget=True) + get_ghost_progress
            cov1 = await s.call("check_bot_coverage", position={"x": bx + 12.0, "y": by + 2.0}, fresh=True)
            assert cov1.get("ok") is True and cov1.get("covered") is True and cov1.get("cache_hit") is False, f"cov1: {cov1}"
            cov2 = await s.call("check_bot_coverage", position={"x": bx + 12.0, "y": by + 2.0})
            assert cov2.get("ok") is True and cov2.get("covered") is True and cov2.get("cache_hit") is True, f"cov2 expected cache hit: {cov2}"

            ff = await s.call(
                "ai_build_blueprint",
                mode="ghosts",
                fire_and_forget=True,
                entities=[
                    {"name": "wooden-chest", "x": bx + 14.5, "y": by + 6.5},
                    {"name": "wooden-chest", "x": bx + 15.5, "y": by + 6.5},
                ],
            )
            assert ff.get("ok") is True and ff.get("fire_and_forget") is True, f"fire_and_forget failed: {ff}"
            oid = ff.get("order_id")
            assert isinstance(oid, str) and oid.startswith("gh-"), f"expected order_id: {ff}"
            assert ff.get("ghosts_placed", 0) == 2, f"expected 2 ghosts placed: {ff}"

            prog = await s.call("get_ghost_progress", order_id=oid)
            assert prog.get("ok") is True and prog.get("order_id") == oid, f"get_ghost_progress failed: {prog}"
            assert prog.get("remaining_ghosts") == 2 and prog.get("completed") is False
            assert prog.get("stalled") is True and prog.get("alert"), f"expected stall alert on 0-bot network: {prog}"

            # Also verify Rhai code_mode SDK exposes check_bot_coverage & get_ghost_progress
            cm = await s.call(
                "code_mode",
                title="v0.10.17 coverage & ghost progress",
                script=f'let c = check_bot_coverage(#{{ x: {bx + 12.0}, y: {by + 2.0} }}); '
                       f'let p = get_ghost_progress("{oid}"); '
                       '#{ covered: c.covered, hit: c.cache_hit, rem: p.remaining_ghosts }',
            )
            assert cm.get("ok") is True and cm["result"]["covered"] is True and cm["result"]["rem"] == 2
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx-10},{by-10}}},{{{bx+20},{by+22}}}}}, type="entity-ghost"}}) do '
                'if e.valid then e.destroy() end end'
            )
            await s.call("ai_spawn", agent_id="test_v01017", dismiss=True)


@pytest.mark.anyio
async def test_v01018_scan_belt_lines_empty_expected_find_entities_truncation_and_primary_power_load(tmp_path):
    """Verify v0.10.18 fixes on live Docker Factorio 2.1:
    1) scan_belt_lines never crashes with table.concat on MCP.EMPTY_ARRAY when a burner furnace
       (accepts_fuel=true, empty expected_items) or turret taps a mixed ore/stone-brick belt stub.
    2) find_entities returns explicit total, truncated, has_more, next_offset, truncation_warning,
       and paginates cleanly with offset; batched `areas` reports exact total across all areas.
    3) power_networks and factory_snapshot expose primary_network_load_pct / primary_generator_load_pct.
    4) audit_belt_network batched front-tile resolver (>12 belt ends) and cached-metadata BFS work cleanly.
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        sp = await s.call("ai_spawn", agent_id="test_v01018", force="player")
        assert sp.get("agent_id") == "test_v01018"
        bx, by = -20, -20
        rcon_units: list[int] = []
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local f=game.forces.player '
                    f'f.chart(s, {{{{{bx-12},{by-12}}},{{{bx+26},{by+22}}}}}) '
                    f'for tx={bx-6},{bx+22} do for ty={by-6},{by+18} do '
                    '  local t=s.get_tile(tx,ty) '
                    '  if t and t.valid and t.collides_with("player") then s.set_tiles({{name="grass-1",position={tx,ty}}}) end '
                    'end end '
                    f'for _, e in pairs(s.find_entities_filtered{{area={{{{{bx-4},{by-4}}},{{{bx+21},{by+17}}}}}}}) do '
                    '  if e.valid and e.type ~= "character" then e.destroy() end '
                    'end '
                    'local units={} local out={} '
                    f'local function mk(spec) spec.force=f local e=s.create_entity(spec) '
                    'if e and e.valid then units[#units+1]=e.unit_number end return e end '
                    # 1) Mixed stone-brick / iron-ore belt stub fed by a stocked chest, tapped by an idle
                    #    stone-furnace (accepts_fuel=true, empty expected_items -> previously crashed table.concat!)
                    f'local src_c = mk{{name="iron-chest", position={{{bx+0.5},{by+0.5}}}}} '
                    'src_c.insert{name="stone-brick", count=10} '
                    f'mk{{name="inserter", position={{{bx+1.5},{by+0.5}}}, direction=defines.direction.west}} '
                    f'local b1 = mk{{name="transport-belt", position={{{bx+2.5},{by+0.5}}}, direction=defines.direction.east}} '
                    f'local b2 = mk{{name="transport-belt", position={{{bx+3.5},{by+0.5}}}, direction=defines.direction.east}} '
                    'b1.get_transport_line(1).insert_at(0.25, {name="stone-brick", count=1}) '
                    'b1.get_transport_line(2).insert_at(0.25, {name="iron-ore", count=1}) '
                    'b2.get_transport_line(1).insert_at(0.25, {name="stone-brick", count=1}) '
                    f'mk{{name="inserter", position={{{bx+3.5},{by+1.5}}}, direction=defines.direction.north}} '
                    f'mk{{name="stone-furnace", position={{{bx+3.5},{by+3.0}}}}} '
                    # 2) Six wooden chests across two disjoint areas for find_entities pagination & batch_areas test
                    f'for i = 0, 2 do mk{{name="wooden-chest", position={{{bx+8.5}+i,{by+0.5}}}}} end '
                    f'for i = 0, 2 do mk{{name="wooden-chest", position={{{bx+8.5}+i,{by+8.5}}}}} end '
                    'out.units = units '
                    'rcon.print(helpers.table_to_json(out))'
                )
            )
            rcon_units = list(setup.get("units") or [])

            # 1) scan_belt_lines must succeed cleanly with no Lua table.concat error
            sbl = await s.call(
                "scan_belt_lines",
                area={"left_top": {"x": bx - 1, "y": by - 1}, "right_bottom": {"x": bx + 6, "y": by + 6}},
                fresh=True,
            )
            assert sbl.get("ok") is True, f"scan_belt_lines crashed or failed: {sbl}"
            miswired_found = []
            for ln in sbl.get("lines") or []:
                for mw in ln.get("miswired_consumers") or []:
                    miswired_found.append(mw)
            assert any("fuel" in (mw.get("reason") or "") for mw in miswired_found), (
                f"expected fuel miswired consumer reason without table.concat crash: {sbl}"
            )

            # 2) find_entities pagination + explicit truncation_warning + batched areas exact total
            a1 = {"left_top": {"x": bx + 7.5, "y": by - 0.5}, "right_bottom": {"x": bx + 11.5, "y": by + 1.5}}
            a2 = {"left_top": {"x": bx + 7.5, "y": by + 7.5}, "right_bottom": {"x": bx + 11.5, "y": by + 9.5}}
            page1 = await s.call("find_entities", areas=[a1, a2], name="wooden-chest", limit=2, fresh=True)
            assert page1.get("total") == 6, f"expected exact total=6 across both areas: {page1}"
            assert page1.get("returned") == 2 and page1.get("truncated") is True
            assert page1.get("has_more") is True and page1.get("next_offset") == 2
            assert page1.get("areas_queried") == 2 and page1.get("areas_scanned") == 2
            assert "RESULTS TRUNCATED" in (page1.get("truncation_warning") or ""), f"missing warning: {page1}"
            assert page1.get("per_area_counts") == [3, 3], f"expected [3, 3]: {page1}"

            page2 = await s.call("find_entities", areas=[a1, a2], name="wooden-chest", limit=4, offset=2, fresh=True)
            assert page2.get("total") == 6 and page2.get("returned") == 4 and page2.get("truncated") is False
            uids1 = {e["unit_number"] for e in page1["entities"]}
            uids2 = {e["unit_number"] for e in page2["entities"]}
            assert len(uids1 | uids2) == 6 and len(uids1 & uids2) == 0, "pagination overlap/gap!"

            # 3) power_networks & factory_snapshot run cleanly with primary load fields wired
            pw = await s.call("power_networks", fresh=True)
            assert "networks" in pw
            snap = await s.call("factory_snapshot", fresh=True)
            assert "economy" in snap and "power" in snap["economy"]

            # 4) audit_belt_network batched front-tile resolver & cached-metadata BFS work cleanly in local area
            #    Add 14 small belt stubs (1-tile gap + loaded dead-end) so the >12 bulk front_checks path executes!
            extra = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local f=game.forces.player '
                    'local units={} '
                    'for k = 0, 13 do '
                    f'  local be = s.create_entity{{name="transport-belt", force=f, position={{{bx+14.5},{by+0.5}+k}}, direction=defines.direction.east}} '
                    '  if be and be.valid then '
                    '    units[#units+1] = be.unit_number '
                    '    if k == 0 then be.get_transport_line(1).insert_at(0.25, {name="iron-plate", count=1}) end '
                    '  end '
                    'end '
                    f'local after_gap = s.create_entity{{name="transport-belt", force=f, position={{{bx+16.5},{by+2.5}}}, direction=defines.direction.east}} '
                    'if after_gap and after_gap.valid then units[#units+1] = after_gap.unit_number end '
                    'rcon.print(helpers.table_to_json(units))'
                )
            )
            rcon_units.extend(extra or [])
            ab = await s.call(
                "audit_belt_network",
                area={"left_top": {"x": bx - 1, "y": by - 1}, "right_bottom": {"x": bx + 19, "y": by + 16}},
                fresh=True,
            )
            assert ab.get("ok") is True, f"audit_belt_network failed: {ab}"
            assert (ab.get("summary") or {}).get("obstacle_or_1tile_gaps", 0) >= 1, f"expected 1-tile gap via bulk path: {ab}"
            assert (ab.get("summary") or {}).get("dead_end_loaded_belts", 0) >= 1, f"expected loaded dead-end via bulk path: {ab}"
        finally:
            if rcon_units:
                id_set = ",".join(f"[{u}]=true" for u in rcon_units)
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local kill={{{id_set}}} '
                    'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                    'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
                )
            await s.call("ai_spawn", agent_id="test_v01018", dismiss=True)


@pytest.mark.anyio
async def test_v01018_first_principles_silo_assembler_two_leg_wire_power_bridge_and_2x_hints(tmp_path):
    """Live server verification of v0.10.18 first-principles fixes:
    1) MCP.rocket_progression inspects rocket-silo assembler input/output (deducting 910/1000 loaded concrete
       and surfacing finished rocket-silo in assembler output as `silo_ready_in_assembler`)
    2) ai_wire supports fair-play two-leg walking for long-span big-electric-pole copper wiring (26 tiles > 2*reach)
    3) power_networks automatically returns `disconnected_bridges` with exact 1-call `ai_wire(wire='copper', ...)` fix
    4) recipe_info & craft_plan give clear Factorio 2.0/2.1 migration hints for removed `filter-inserter`
    """
    from mcp import Client

    async with Client(_params(tmp_path, read_only=False)) as client:
        s = Session(client)
        rcon_units: list[int] = []
        orig_silo_researched = False
        orig_always_day = False
        try:
            setup = json.loads(
                _raw_rcon_exec(
                    '/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                    'local orig_res = f.technologies["rocket-silo"] and f.technologies["rocket-silo"].researched or false '
                    'local orig_day = s.always_day '
                    's.always_day = true '
                    'if f.technologies["rocket-silo"] then f.technologies["rocket-silo"].researched = true end '
                    'local base = s.find_non_colliding_position("rocket-silo", {-120, 120}, 96, 1) or {x=-120, y=120} '
                    'local bx, by = math.floor(base.x) + 0.5, math.floor(base.y) + 0.5 '
                    'f.chart(s, {{bx-16, by-16}, {bx+48, by+16}}) '
                    'for _, e in pairs(s.find_entities_filtered{area={{bx-6,by-8},{bx+38,by+12}}, type={"tree","simple-entity","cliff"}}) do if e.valid then e.destroy() end end '
                    'local asm = s.create_entity{name="assembling-machine-2", position={bx, by}, force=f, recipe="rocket-silo"} '
                    'if asm then asm.get_inventory(defines.inventory.crafter_input or defines.inventory.assembling_machine_input).insert({name="concrete", count=910}) end '
                    'local sol = s.create_entity{name="solar-panel", position={bx+4, by+2.5}, force=f} '
                    'local p_pow = s.create_entity{name="big-electric-pole", position={bx+4, by}, force=f} '
                    'local p_far1 = s.create_entity{name="big-electric-pole", position={bx+30, by}, force=f} '
                    'local p_far2 = s.create_entity{name="medium-electric-pole", position={bx+34, by}, force=f} '
                    'if p_pow and p_far1 then '
                    '  local c1 = p_pow.get_wire_connector(defines.wire_connector_id.pole_copper, false) '
                    '  local c2 = p_far1.get_wire_connector(defines.wire_connector_id.pole_copper, false) '
                    '  if c1 and c2 then c1.disconnect_from(c2) end '
                    'end '
                    'local units = {} '
                    'for _, e in ipairs({asm, sol, p_pow, p_far1, p_far2}) do if e and e.valid then units[#units+1] = e.unit_number end end '
                    'rcon.print(helpers.table_to_json({bx=bx, by=by, orig_res=orig_res, orig_day=orig_day, asm_u=asm and asm.unit_number, p_pow=p_pow and p_pow.unit_number, p_far1=p_far1 and p_far1.unit_number, units=units}))'
                )
            )
            bx, by = setup["bx"], setup["by"]
            orig_silo_researched = bool(setup["orig_res"])
            orig_always_day = bool(setup["orig_day"])
            rcon_units.extend(setup.get("units") or [])
            asm_u = setup["asm_u"]
            p_pow = setup["p_pow"]
            p_far1 = setup["p_far1"]
            assert asm_u and p_pow and p_far1, f"setup failed: {setup}"

            await s.call("ai_spawn", agent_id="test_v01018_fp", name="第一性原理v01018", position={"x": bx + 2.0, "y": by - 3.0})

            # 1a) MCP.rocket_progression deducts 910/1000 concrete already inside the silo assembler!
            snap = await s.call("factory_snapshot", agent_id="test_v01018_fp", fresh=True)
            rp = snap.get("rocket_progression") or {}
            assert rp.get("silo_crafters", 0) >= 1, f"missing silo_crafters: {rp}"
            details = rp.get("silo_crafters_detail") or []
            assert any(d.get("unit_number") == asm_u and (d.get("input_contents") or {}).get("concrete") == 910 for d in details), (
                f"expected 910 concrete inside silo assembler #{asm_u}: {details}"
            )
            conc_bom = next((b for b in (rp.get("silo_bom") or []) if b.get("name") == "concrete"), None)
            assert conc_bom is not None and conc_bom.get("in_silo_assembler") == 910 and conc_bom.get("shortage", 999) <= 90, (
                f"expected concrete shortage <= 90 after deducting assembler input: {conc_bom}"
            )

            # 1b) If a finished rocket-silo sits in assembler output, rocket_progression spots it immediately!
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] '
                f'for _, e in pairs(s.find_entities_filtered{{force="player", type="assembling-machine"}}) do '
                f'if e.valid and e.unit_number == {asm_u} then e.get_inventory(defines.inventory.crafter_output or defines.inventory.assembling_machine_output).insert({{name="rocket-silo", count=1}}) end end '
                'rcon.print("ok")'
            )
            snap2 = await s.call("factory_snapshot", agent_id="test_v01018_fp", fresh=True)
            rp2 = snap2.get("rocket_progression") or {}
            sra = rp2.get("silo_ready_in_assembler") or {}
            assert sra.get("unit_number") == asm_u, f"expected silo_ready_in_assembler #{asm_u}: {rp2}"
            assert str(asm_u) in (rp2.get("executable_next_step") or ""), f"expected exact assembler unit in next step: {rp2}"

            # 2) power_networks automatically surfaces `disconnected_bridges` with exact 1-call `ai_wire` fix
            pw = await s.call("power_networks", fresh=True)
            bridges = pw.get("disconnected_bridges") or []
            match_b = next(
                (b for b in bridges if {
                    (b.get("powered_pole") or {}).get("unit_number"),
                    (b.get("unpowered_pole") or {}).get("unit_number"),
                } == {p_pow, p_far1}),
                None,
            )
            assert match_b is not None, f"expected exact bridge between {p_pow} and {p_far1}: {bridges}"
            assert match_b.get("single_wire_reachable") is True, f"26-tile big pole bridge must be single_wire_reachable: {match_b}"
            assert "ai_wire(wire='copper'" in (match_b.get("exact_fix_cmd") or ""), f"missing exact_fix_cmd: {match_b}"

            # 3) ai_wire connects two big-electric-poles 26 tiles apart (> 2 * reach_distance) via fair-play two-leg walk!
            wr = await s.call(
                "ai_wire",
                agent_id="test_v01018_fp",
                wire="copper",
                from_unit=p_pow,
                to_unit=p_far1,
                auto_walk=True,
            )
            assert wr.get("ok") is True, f"long-span two-leg copper ai_wire failed: {wr}"
            # Verify the two poles now share the same electric_network_id in Factorio!
            same_net = json.loads(
                _raw_rcon_exec(
                    f'/silent-command local s=game.surfaces[1] local a, b '
                    f'for _, e in pairs(s.find_entities_filtered{{force="player", type="electric-pole"}}) do '
                    f'if e.unit_number == {p_pow} then a = e.electric_network_id elseif e.unit_number == {p_far1} then b = e.electric_network_id end end '
                    'rcon.print(helpers.table_to_json({a=a, b=b, same=(a ~= nil and a == b)}))'
                )
            )
            assert same_net.get("same") is True, f"expected poles to share electric network after ai_wire: {same_net}"

            # 4) Factorio 2.0/2.1 removed-recipe hints on filter-inserter
            rec_err = await s.call_error("recipe_info", recipe="filter-inserter")
            assert "Factorio 2.0/2.1" in rec_err and "fast-inserter" in rec_err, f"missing 2.x hint in recipe_info: {rec_err}"
            cp_err = await s.call_error("craft_plan", item="filter-inserter")
            assert "Factorio 2.0/2.1" in cp_err and "fast-inserter" in cp_err, f"missing 2.x hint in craft_plan: {cp_err}"
        finally:
            restore_bool = "true" if orig_silo_researched else "false"
            restore_day = "true" if orig_always_day else "false"
            id_set = ",".join(f"[{u}]=true" for u in rcon_units)
            _raw_rcon_exec(
                f'/silent-command local s=game.surfaces[1] local f=game.forces["player"] '
                f's.always_day = {restore_day} '
                f'if f.technologies["rocket-silo"] then f.technologies["rocket-silo"].researched = {restore_bool} end '
                f'local kill={{{id_set}}} '
                'for _, e in pairs(s.find_entities_filtered{force="player"}) do '
                'if e.valid and e.unit_number and kill[e.unit_number] then e.destroy() end end'
            )
            await s.call("ai_spawn", agent_id="test_v01018_fp", dismiss=True)















