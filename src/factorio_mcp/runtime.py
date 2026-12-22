"""Run Lua snippets inside Factorio over RCON and get JSON back.

Every call is a single self-contained ``/sc`` command:

    /sc [__mod__] <prelude> local function __main(args) <body> end <pcall+emit>

* The command never defines globals, so it cannot desync multiplayer games.
* ``mod`` runs the snippet inside another mod's Lua state (Factorio's
  ``/sc __modname__ ...`` feature) which gives full access to that mod's
  ``storage`` and functions - this is how Helmod is accessed.
* Results are emitted with ``rcon.print(helpers.table_to_json(...))``.
"""

from __future__ import annotations

import json
import re
import uuid
from functools import lru_cache
from importlib import resources
from typing import Any

from .rcon import RconClient, RconError, MAX_PACKET

# Factorio accepts multi-megabyte RCON packets (tested 8 MB on 2.1), so text is
# normally inlined; only really large payloads are uploaded in chunks.
UPLOAD_CHUNK = 1_000_000
INLINE_LIMIT = 4_000_000


def _clean_float(s: str) -> float | int:
    f = float(f"{float(s):.12g}")
    return int(f) if f.is_integer() and abs(f) < 2**53 and "e" not in s.lower() and "." not in s else f


_LINE_RE = re.compile(r'\[string "local MCP = \{\}\.\.\."\]:(\d+):')


def _fix_lines(msg: str, offset: int) -> str:
    """Map chunk line numbers to snippet/user-code line numbers."""

    def sub(m: re.Match) -> str:
        n = int(m.group(1)) - offset
        return f"[lua line {n}]:" if n > 0 else f"[prelude line {m.group(1)}]:"

    return _LINE_RE.sub(sub, msg)


class FactorioError(RuntimeError):
    """Error raised by Lua code running inside the game."""


@lru_cache(maxsize=None)
def _load(name: str) -> str:
    text = resources.files("factorio_mcp").joinpath("lua", f"{name}.lua").read_text("utf-8")
    lines = []
    for line in text.splitlines():
        if line.startswith("--#include "):
            lines.append(_load(line.split(None, 1)[1].strip()))
        else:
            lines.append(line)
    return _strip_lua("\n".join(lines))


def _strip_lua(src: str) -> str:
    """Drop full-line comments and indentation to keep RCON packets small.

    Only whole-line ``--`` comments are removed, so string literals stay intact.
    """
    out = []
    for line in src.splitlines():
        s = line.strip()
        if not s or (s.startswith("--") and not s.startswith("--[[")):
            continue
        out.append(s)
    return "\n".join(out)


def lua_long_string(text: str) -> str:
    """Quote arbitrary text as a Lua long string ``[==[...]==]``."""
    level = 0
    while f"]{'=' * level}]" in text:
        level += 1
    eq = "=" * level
    # a leading newline inside a long string is dropped by Lua -> pad it
    return f"[{eq}[\n{text}]{eq}]"


_MOD_RE = re.compile(r"^[A-Za-z0-9_\-]+$")


class Factorio:
    def __init__(self, rcon: RconClient, *, read_only: bool = False) -> None:
        self.rcon = rcon
        self.read_only = read_only
        self._version: str | None = None

    # ---------------------------------------------------------------- core
    def build_command(self, body: str, args: dict[str, Any] | None = None, mod: str | None = None) -> str:
        prefix = "/sc "
        if mod and mod != "level":
            if not _MOD_RE.match(mod):
                raise ValueError(f"invalid mod name {mod!r}")
            prefix += f"__{mod}__ "
        args_json = json.dumps(args or {}, separators=(",", ":"), ensure_ascii=False)
        return (
            prefix
            + _load("_prelude")
            + "\nlocal __args = helpers.json_to_table("
            + lua_long_string(args_json)
            + ") or {}\n"
            + "local function __main(args)\n"
            + body
            + "\nend\n"
            + "local __ok, __r = pcall(__main, __args)\n"
            + "local __e\n"
            + "if __ok then __ok, __e = pcall(function() return helpers.table_to_json({ok=true, result=MCP.S(__r, 64)}) end) "
            + "if __ok then rcon.print(__e) return end __r = 'result serialization failed: ' .. tostring(__e) end\n"
            + "if type(__r) == 'table' and __r.mcp_error then __r = __r.mcp_error end\n"
            + "rcon.print(helpers.table_to_json({ok=false, error=tostring(__r)}))"
        )

    async def run(
        self,
        body: str,
        args: dict[str, Any] | None = None,
        *,
        mod: str | None = None,
        timeout: float | None = None,
    ) -> Any:
        cmd = self.build_command(body, args, mod)
        # line number of the first body line inside the Lua chunk (for readable errors)
        offset = cmd[: cmd.index("local function __main(args)\n")].count("\n") + 1
        if len(cmd.encode("utf-8")) > MAX_PACKET - 64:
            raise RconError(f"Lua command too large ({len(cmd)} bytes)")
        raw = await self.rcon.execute(cmd, timeout=timeout)
        if not raw.strip():
            # The very first Lua command on a save is swallowed by Factorio's
            # "Using Lua console commands will disable achievements. Please
            # repeat the command to proceed." guard.  Our wrapper always prints
            # JSON, so an empty reply means the command did not run -> repeat.
            raw = await self.rcon.execute(cmd, timeout=timeout)
        try:
            return self._parse(raw)
        except FactorioError as e:
            raise FactorioError(_fix_lines(str(e), offset)) from None

    async def snippet(self, name: str, args: dict[str, Any] | None = None, *, mod: str | None = None,
                      timeout: float | None = None) -> Any:
        return await self.run(_load(name), args, mod=mod, timeout=timeout)

    @staticmethod
    def _parse(raw: str) -> Any:
        text = raw.strip()
        if not text:
            raise FactorioError("empty response from Factorio (is the command allowed for RCON?)")
        # the JSON envelope is printed last, on a single line; anything before
        # it is game chatter (warnings, game.print output, ...)
        data = None
        for line in reversed(text.splitlines()):
            line = line.strip()
            if line.startswith('{"ok":') or line.startswith('{"error":') or line.startswith('{"result":'):
                try:
                    # Factorio prints doubles with 17 significant digits (0.234 -> 0.23400000000000004)
                    data = json.loads(line, parse_float=_clean_float)
                    break
                except json.JSONDecodeError:
                    continue
        if not isinstance(data, dict) or "ok" not in data:
            raise FactorioError(f"unexpected response from Factorio: {text[:2000]}")
        if not data["ok"]:
            raise FactorioError(str(data.get("error")))
        return data.get("result")

    # -------------------------------------------------------------- upload
    async def upload(self, text: str, *, mod: str | None = None) -> str:
        """Store a large string in ``storage`` in chunks; returns a key for ``MCP.take_upload``."""
        key = uuid.uuid4().hex[:12]
        for n, i in enumerate(range(0, max(len(text), 1), UPLOAD_CHUNK), start=1):
            chunk = text[i : i + UPLOAD_CHUNK]
            body = (
                "storage.__factorio_mcp_upload = storage.__factorio_mcp_upload or {}\n"
                f"local t = storage.__factorio_mcp_upload['{key}'] or {{}}\n"
                f"storage.__factorio_mcp_upload['{key}'] = t\n"
                f"t[{n}] = {lua_long_string(chunk)}\n"
                "return #t"
            )
            await self.run(body, mod=mod)
        return key

    async def pass_text(self, text: str, *, mod: str | None = None, inline_limit: int = INLINE_LIMIT) -> dict[str, str]:
        """Return an args fragment carrying ``text`` inline or via upload key."""
        if len(text) <= inline_limit:
            return {"text": text}
        return {"upload_key": await self.upload(text, mod=mod)}

    # --------------------------------------------------------------- utils
    async def raw_command(self, command: str) -> str:
        return await self.rcon.execute(command)
