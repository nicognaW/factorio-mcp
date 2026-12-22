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
from contextlib import asynccontextmanager
from functools import lru_cache
from importlib import resources
from typing import Any, AsyncIterator

from .rcon import MAX_PACKET, RconClient, RconError

# Factorio accepts multi-megabyte RCON packets (tested 8 MB on 2.1), so text is
# normally inlined; only really large payloads are uploaded in chunks (bytes).
UPLOAD_CHUNK = 1_000_000
INLINE_LIMIT = 4_000_000


def _restore_empty_arrays(val: Any) -> Any:
    if val == "__MCP_EMPTY_ARRAY__":
        return []
    if isinstance(val, list):
        return [_restore_empty_arrays(x) for x in val]
    if isinstance(val, dict):
        return {k: _restore_empty_arrays(v) for k, v in val.items()}
    return val


def _clean_float(s: str) -> float:
    # Factorio prints doubles with 17 significant digits (0.234 -> 0.23400000000000004).
    # 15 significant digits preserves full double precision for large numbers while
    # stripping IEEE-754 representation tails.
    return float(f"{float(s):.15g}")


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
    """Quote arbitrary text as a Lua long string ``[==[...]==]``.

    Handles both embedded closing delimiters and trailing ``]`` / ``]=...``
    that would otherwise merge with the closing delimiter.
    """
    level = 0
    while True:
        closer = f"]{'=' * level}]"
        if closer not in text and not text.endswith(closer[:-1]):
            break
        level += 1
    eq = "=" * level
    # a leading newline inside a long string is dropped by Lua -> pad it
    return f"[{eq}[\n{text}]{eq}]"


def _iter_utf8_chunks(text: str, max_bytes: int) -> list[str]:
    """Split text into chunks each encoding to at most ``max_bytes`` UTF-8 bytes."""
    raw = text.encode("utf-8")
    if len(raw) <= max_bytes:
        return [text]
    chunks: list[str] = []
    pos = 0
    n = len(raw)
    while pos < n:
        end = min(pos + max_bytes, n)
        # do not split in the middle of a multi-byte UTF-8 sequence (10xxxxxx)
        while end > pos and end < n and (raw[end] & 0xC0) == 0x80:
            end -= 1
        if end == pos:
            end = min(pos + 4, n)
        chunks.append(raw[pos:end].decode("utf-8"))
        pos = end
    return chunks


_MOD_RE = re.compile(r"^[A-Za-z0-9_\-]+$")


class Factorio:
    def __init__(self, rcon: RconClient, *, read_only: bool = False) -> None:
        self.rcon = rcon
        self.read_only = read_only
        self._version: str | None = None
        # connect_count for which we already observed a non-empty Lua reply
        self._unlocked_conn: int = -1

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
        cmd_bytes = len(cmd.encode("utf-8"))
        if cmd_bytes > MAX_PACKET - 64:
            raise RconError(f"Lua command too large ({cmd_bytes} bytes)")
        raw = await self.rcon.execute(cmd, timeout=timeout)
        if not raw.strip() and self._unlocked_conn != self.rcon.connect_count:
            # The very first Lua command on a save is swallowed by Factorio's
            # "Using Lua console commands will disable achievements. Please
            # repeat the command to proceed." guard.  Repeat once per connection.
            raw = await self.rcon.execute(cmd, timeout=timeout)
        try:
            res = self._parse(raw)
        except FactorioError as e:
            raise FactorioError(_fix_lines(str(e), offset)) from None
        self._unlocked_conn = self.rcon.connect_count
        return res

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
                    data = json.loads(line, parse_float=_clean_float)
                    break
                except json.JSONDecodeError:
                    continue
        if not isinstance(data, dict) or "ok" not in data:
            raise FactorioError(f"unexpected response from Factorio: {text[:2000]}")
        if not data["ok"]:
            raise FactorioError(str(data.get("error")))
        return _restore_empty_arrays(data.get("result"))

    # -------------------------------------------------------------- upload
    async def upload(self, text: str, *, mod: str | None = None) -> str:
        """Store a large string in ``storage`` in chunks; returns a key for ``MCP.take_upload``."""
        key = uuid.uuid4().hex[:12]
        chunks = _iter_utf8_chunks(text, UPLOAD_CHUNK)
        body = (
            "storage.__factorio_mcp_upload = storage.__factorio_mcp_upload or {}\n"
            "local t = storage.__factorio_mcp_upload[args.k] or {}\n"
            "storage.__factorio_mcp_upload[args.k] = t\n"
            "t[args.n] = args.c\n"
            "return #t"
        )
        try:
            for n, chunk in enumerate(chunks, start=1):
                await self.run(body, {"k": key, "n": n, "c": chunk}, mod=mod)
        except BaseException:
            await self.cleanup_upload(key, mod=mod)
            raise
        return key

    async def cleanup_upload(self, key: str, *, mod: str | None = None) -> None:
        """Best-effort delete an unconsumed upload from ``storage``."""
        try:
            await self.run(
                "local st = storage.__factorio_mcp_upload\n"
                "if st then st[args.k] = nil if next(st) == nil then storage.__factorio_mcp_upload = nil end end\n"
                "return true",
                {"k": key},
                mod=mod,
                timeout=5.0,
            )
        except Exception:
            pass

    async def pass_text(self, text: str, *, mod: str | None = None, inline_limit: int = INLINE_LIMIT) -> dict[str, str]:
        """Return an args fragment carrying ``text`` inline or via upload key."""
        if len(text.encode("utf-8")) <= inline_limit:
            return {"text": text}
        return {"upload_key": await self.upload(text, mod=mod)}

    @asynccontextmanager
    async def text_args(
        self, text: str, *, mod: str | None = None, inline_limit: int = INLINE_LIMIT
    ) -> AsyncIterator[dict[str, str]]:
        """Like ``pass_text``, but cleans up any uploaded chunks if the caller fails."""
        frag = await self.pass_text(text, mod=mod, inline_limit=inline_limit)
        try:
            yield frag
        except BaseException:
            if "upload_key" in frag:
                await self.cleanup_upload(frag["upload_key"], mod=mod)
            raise

    # --------------------------------------------------------------- utils
    async def raw_command(self, command: str) -> str:
        return await self.rcon.execute(command)
