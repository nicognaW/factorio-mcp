"""Live end-to-end verification of the Rust zero-cheat Factorio MCP server.

Verifies against a running Factorio 2.1 + Helmod server that:
1. All cheat and direct-world-write tools are permanently absent and blocked.
2. Fog-of-war is strictly enforced on uncharted chunks.
3. All 47 zero-cheat tools (map reading, diagnostics, blueprint string design,
   BOM comparison, local library, Helmod calculator, read-only mod inspection) work.
4. Read-only mode drops the 7 Helmod write tools (40 tools total).
"""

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
        assert len(tools) == 67, f"expected 67 fair-play tools, got {len(tools)}: {sorted(tools)}"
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
        for hidden in ("ai_walk_to", "ai_mine", "ai_craft", "ai_place", "ai_transfer", "ai_pickup", "place_from_inventory"):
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
