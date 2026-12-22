"""RCON client + Lua runtime tests against an in-process fake Factorio RCON server."""

import asyncio
import json
import struct

import pytest

from factorio_mcp.rcon import RconAuthError, RconClient
from factorio_mcp.runtime import Factorio, FactorioError, lua_long_string


class FakeFactorio:
    """Speaks Source RCON like Factorio. `handler(cmd) -> str` produces responses."""

    def __init__(self, password="pw", handler=None):
        self.password = password
        self.handler = handler or (lambda cmd: "")
        self.commands: list[str] = []
        self.server = None
        self.writers = []

    async def start(self):
        self.server = await asyncio.start_server(self._client, "127.0.0.1", 0)
        return self.server.sockets[0].getsockname()[1]

    async def stop(self):
        self.server.close()
        for w in self.writers:
            w.close()
        await asyncio.wait_for(self.server.wait_closed(), 5)

    @staticmethod
    def _pack(pid, ptype, body: bytes) -> bytes:
        payload = struct.pack("<ii", pid, ptype) + body + b"\x00\x00"
        return struct.pack("<i", len(payload)) + payload

    async def _client(self, reader, writer):
        self.writers.append(writer)
        try:
            while True:
                size = struct.unpack("<i", await reader.readexactly(4))[0]
                data = await reader.readexactly(size)
                pid, ptype = struct.unpack("<ii", data[:8])
                body = data[8:-2].decode()
                if ptype == 3:
                    ok = body == self.password
                    writer.write(self._pack(pid, 0, b""))  # empty RESPONSE_VALUE first (like srcds)
                    writer.write(self._pack(pid if ok else -1, 2, b""))
                elif ptype == 2:
                    self.commands.append(body)
                    writer.write(self._pack(pid, 0, self.handler(body).encode()))
                await writer.drain()
        except (asyncio.IncompleteReadError, ConnectionResetError):
            pass
        finally:
            writer.close()


@pytest.fixture
def anyio_backend():
    return "asyncio"


@pytest.mark.anyio
async def test_auth_and_execute():
    fake = FakeFactorio(handler=lambda c: f"echo:{c}\n")
    port = await fake.start()
    try:
        async with RconClient("127.0.0.1", port, "pw") as rc:
            assert await rc.execute("/time") == "echo:/time\n"
            big = "x" * 300_000
            assert (await rc.execute(big)).startswith("echo:xxx")
    finally:
        await fake.stop()


@pytest.mark.anyio
async def test_bad_password():
    fake = FakeFactorio()
    port = await fake.start()
    try:
        with pytest.raises(RconAuthError):
            await RconClient("127.0.0.1", port, "wrong").connect()
    finally:
        await fake.stop()


@pytest.mark.anyio
async def test_runtime_retries_achievement_guard_and_parses_envelope():
    calls = {"n": 0}

    def handler(cmd):
        calls["n"] += 1
        if calls["n"] == 1:
            return ""  # first Lua command is swallowed by the achievements warning
        return 'some chatter\n{"ok":true,"result":{"a":1,"nested":{"ok":true}}}\n'

    fake = FakeFactorio(handler=handler)
    port = await fake.start()
    try:
        f = Factorio(RconClient("127.0.0.1", port, "pw"))
        assert await f.run("return 1") == {"a": 1, "nested": {"ok": True}}
        assert len(fake.commands) == 2 and fake.commands[0] == fake.commands[1]
        assert fake.commands[0].startswith("/sc local MCP = {}")
    finally:
        await fake.stop()


@pytest.mark.anyio
async def test_runtime_errors_and_mod_prefix():
    fake = FakeFactorio(handler=lambda c: '{"ok":false,"error":"boom"}')
    port = await fake.start()
    try:
        f = Factorio(RconClient("127.0.0.1", port, "pw"))
        with pytest.raises(FactorioError, match="boom"):
            await f.run("error('boom')", mod="helmod")
        assert fake.commands[-1].startswith("/sc __helmod__ ")
        with pytest.raises(ValueError):
            f.build_command("return 1", mod="bad mod; rm")
    finally:
        await fake.stop()


@pytest.mark.anyio
async def test_unexpected_output_raises():
    fake = FakeFactorio(handler=lambda c: "Cannot execute command. Error: syntax")
    port = await fake.start()
    try:
        f = Factorio(RconClient("127.0.0.1", port, "pw"))
        with pytest.raises(FactorioError, match="Cannot execute"):
            await f.run("return")
    finally:
        await fake.stop()


def test_lua_long_string_escapes_closing_brackets():
    s = lua_long_string("a]]b]=]c")
    assert s.startswith("[==[") and s.endswith("]==]")
    assert "]==]" not in s[4:-4]
    # trailing ] / ]= must not merge with the closing delimiter
    s2 = lua_long_string("foo]")
    assert s2 == "[=[\nfoo]]=]"
    s3 = lua_long_string("]]foo]=")
    assert s3 == "[==[\n]]foo]=]==]"


@pytest.mark.anyio
async def test_cancelled_execute_drops_socket():
    started = asyncio.Event()
    release = asyncio.Event()

    async def slow_client(reader, writer):
        try:
            while True:
                size = struct.unpack("<i", await reader.readexactly(4))[0]
                data = await reader.readexactly(size)
                pid, ptype = struct.unpack("<ii", data[:8])
                if ptype == 3:
                    writer.write(FakeFactorio._pack(pid, 2, b""))
                    await writer.drain()
                elif ptype == 2:
                    started.set()
                    await release.wait()
                    writer.write(FakeFactorio._pack(pid, 0, b"stale"))
                    await writer.drain()
        except Exception:
            pass
        finally:
            writer.close()

    srv = await asyncio.start_server(slow_client, "127.0.0.1", 0)
    port = srv.sockets[0].getsockname()[1]
    try:
        rc = RconClient("127.0.0.1", port, "pw", timeout=10)
        task = asyncio.create_task(rc.execute("/slow"))
        await started.wait()
        task.cancel()
        with pytest.raises(asyncio.CancelledError):
            await task
        # socket must have been dropped so subsequent commands cannot read stale bytes
        assert not rc.connected
    finally:
        release.set()
        srv.close()
        await asyncio.wait_for(srv.wait_closed(), 5)


@pytest.mark.anyio
async def test_clean_float_preserves_large_precision():
    from factorio_mcp.runtime import _clean_float

    assert _clean_float("0.23400000000000004") == 0.234
    assert _clean_float("-0.30000000000000004") == -0.3
    assert _clean_float("5.62949953421312e+14") == 5.62949953421312e+14


@pytest.mark.anyio
async def test_empty_reply_not_retried_after_unlock():
    calls = {"n": 0}

    def handler(cmd):
        calls["n"] += 1
        if calls["n"] == 1:
            return '{"ok":true,"result":1}'
        return ""  # subsequent empty reply should NOT auto-resend

    fake = FakeFactorio(handler=handler)
    port = await fake.start()
    try:
        f = Factorio(RconClient("127.0.0.1", port, "pw"))
        assert await f.run("return 1") == 1
        with pytest.raises(FactorioError, match="empty response"):
            await f.run("return 2")
        assert calls["n"] == 2
        await f.rcon.close()
    finally:
        await fake.stop()


def test_command_embeds_args_as_json():
    f = Factorio(RconClient("127.0.0.1", 1, "pw"))
    cmd = f.build_command("return args", {"text": "]]", "n": 1})
    payload = cmd.split("helpers.json_to_table(", 1)[1].split(") or {}", 1)[0]
    level = payload.index("[", 1)
    inner = payload[level + 2: -(level + 1)]
    assert json.loads(inner) == {"text": "]]", "n": 1}


def test_snippets_load_and_strip():
    from factorio_mcp.runtime import _load

    for name in ["server_info", "find_entities", "bp_build", "helmod_edit", "helmod_model"]:
        src = _load(name)
        assert "--#include" not in src
        assert src.strip()


@pytest.mark.anyio
async def test_reconnects_after_server_side_close_without_resending():
    fake = FakeFactorio(handler=lambda c: "ok")
    port = await fake.start()
    try:
        rc = RconClient("127.0.0.1", port, "pw")
        assert await rc.execute("/a") == "ok"
        for w in fake.writers:  # server drops the connection (e.g. restart)
            w.close()
        await asyncio.sleep(0.1)
        assert await rc.execute("/b") == "ok"
        assert fake.commands == ["/a", "/b"]  # nothing sent twice
        await rc.close()
    finally:
        await fake.stop()


def test_all_snippets_compile_with_luajit(tmp_path):
    import shutil
    import subprocess
    from importlib import resources

    from factorio_mcp.runtime import Factorio, _load

    if not shutil.which("luajit"):
        pytest.skip("luajit not installed")
    f = Factorio(RconClient("127.0.0.1", 1, "pw"))
    names = [p.name[:-4] for p in resources.files("factorio_mcp").joinpath("lua").iterdir()
             if p.name.endswith(".lua") and not p.name.startswith("_")]
    assert len(names) > 20
    for name in names:
        src = f.build_command(_load(name), {"x": 1}, mod="helmod" if name.startswith("helmod") else None)
        chunk = src.split(" ", 2)[2] if name.startswith("helmod") else src[4:]
        path = tmp_path / f"{name}.lua"
        path.write_text(chunk)
        res = subprocess.run(["luajit", "-bl", str(path)], capture_output=True, text=True)
        assert res.returncode == 0, f"{name}: {res.stderr}"
        assert "GSET" not in res.stdout, f"{name} writes a global"
