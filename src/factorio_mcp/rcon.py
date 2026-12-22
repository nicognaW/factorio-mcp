"""Minimal asyncio Source-RCON client tuned for Factorio.

Factorio implements the Valve Source RCON protocol:

    int32 size | int32 id | int32 type | body (ASCII/UTF-8) | 0x00 0x00

* type 3 = SERVERDATA_AUTH, type 2 = SERVERDATA_EXECCOMMAND / AUTH_RESPONSE,
  type 0 = SERVERDATA_RESPONSE_VALUE.
* Factorio answers every command with exactly one RESPONSE_VALUE packet that
  carries the full output (it does not split large outputs), so we read one
  packet per request, but we still match ids and skip stray packets.
"""

from __future__ import annotations

import asyncio
import itertools
import struct
from dataclasses import dataclass

AUTH = 3
EXEC = 2
AUTH_RESPONSE = 2
RESPONSE = 0

# Max send / receive packet size (64 MiB).
MAX_PACKET = 64 * 1024 * 1024


class RconError(RuntimeError):
    pass


class RconAuthError(RconError):
    pass


@dataclass
class Packet:
    id: int
    type: int
    body: bytes

    def encode(self) -> bytes:
        payload = struct.pack("<ii", self.id, self.type) + self.body + b"\x00\x00"
        return struct.pack("<i", len(payload)) + payload


class RconClient:
    def __init__(
        self,
        host: str,
        port: int,
        password: str,
        *,
        timeout: float = 30.0,
        connect_timeout: float = 5.0,
    ) -> None:
        self.host = host
        self.port = port
        self.password = password
        self.timeout = timeout
        self.connect_timeout = connect_timeout
        self._reader: asyncio.StreamReader | None = None
        self._writer: asyncio.StreamWriter | None = None
        self._lock = asyncio.Lock()
        self._ids = itertools.count(1)
        self.connect_count = 0

    def _next_id(self) -> int:
        # keep positive signed 32-bit int
        return ((next(self._ids) - 1) % 0x7FFF_FFFE) + 1

    # ------------------------------------------------------------------ io
    async def _read_packet(self) -> Packet:
        assert self._reader is not None
        header = await self._reader.readexactly(4)
        (size,) = struct.unpack("<i", header)
        if size < 10 or size > MAX_PACKET:
            raise RconError(f"invalid RCON packet size {size}")
        data = await self._reader.readexactly(size)
        pid, ptype = struct.unpack("<ii", data[:8])
        body = data[8:-2]
        return Packet(pid, ptype, body)

    async def _send(self, packet: Packet) -> None:
        assert self._writer is not None
        raw = packet.encode()
        if len(raw) > MAX_PACKET:
            raise RconError(
                f"RCON command too large ({len(raw)} bytes > {MAX_PACKET}); "
                "use chunked upload"
            )
        self._writer.write(raw)
        await self._writer.drain()

    # ------------------------------------------------------------- session
    @property
    def connected(self) -> bool:
        return self._writer is not None and not self._writer.is_closing()

    def _drop(self) -> None:
        """Synchronously drop the socket (safe inside CancelledError handlers)."""
        writer = self._writer
        self._reader = None
        self._writer = None
        if writer is not None:
            try:
                writer.close()
            except Exception:
                pass

    async def connect(self) -> None:
        await self.close()
        loop = asyncio.get_running_loop()
        deadline = loop.time() + self.connect_timeout
        try:
            self._reader, self._writer = await asyncio.wait_for(
                asyncio.open_connection(self.host, self.port), self.connect_timeout
            )
        except (OSError, asyncio.TimeoutError) as e:
            self._drop()
            raise RconError(
                f"cannot connect to Factorio RCON at {self.host}:{self.port}: {e!r}. "
                "Start Factorio with --rcon-port/--rcon-password (headless server, or "
                "a client hosting a multiplayer game)."
            ) from e
        try:
            auth_id = self._next_id()
            await self._send(Packet(auth_id, AUTH, self.password.encode("utf-8")))
            while True:
                remaining = max(0.0, deadline - loop.time())
                pkt = await asyncio.wait_for(self._read_packet(), remaining)
                if pkt.type == AUTH_RESPONSE:
                    if pkt.id == -1:
                        await self.close()
                        raise RconAuthError("RCON authentication failed (wrong password)")
                    if pkt.id == auth_id:
                        self.connect_count += 1
                        return
                # some servers send an empty RESPONSE_VALUE first; ignore it
        except RconAuthError:
            raise
        except (OSError, asyncio.IncompleteReadError, asyncio.TimeoutError) as e:
            self._drop()
            raise RconError(f"RCON auth failed at {self.host}:{self.port}: {e!r}") from e
        except BaseException:
            self._drop()
            raise

    async def close(self) -> None:
        writer = self._writer
        self._reader = None
        self._writer = None
        if writer is not None:
            try:
                writer.close()
                await writer.wait_closed()
            except Exception:
                pass

    async def execute(self, command: str, *, timeout: float | None = None) -> str:
        """Run a console command (e.g. ``/sc rcon.print(1)``) and return its output."""
        effective_timeout = self.timeout if timeout is None else timeout
        async with self._lock:
            # a server restart leaves an EOF'd socket behind: reconnect *before* sending,
            # never re-send after a failure (the command may already have run)
            if self.connected and self._reader is not None and self._reader.at_eof():
                await self.close()
            if not self.connected:
                await self.connect()
            try:
                return await self._execute_locked(command, effective_timeout)
            except (ConnectionError, asyncio.IncompleteReadError, OSError) as e:
                await self.close()
                raise RconError(
                    f"RCON connection lost: {e!r}. The command may or may not have run; check before retrying."
                ) from e
            except asyncio.TimeoutError as e:
                # the connection state is unknown after a timeout -> drop it
                await self.close()
                raise RconError(f"RCON command timed out after {effective_timeout}s") from e
            except BaseException:
                # CancelledError or invalid packet framing: drop the socket so the next
                # command cannot read stale/half-consumed bytes from the stream.
                self._drop()
                raise

    async def _execute_locked(self, command: str, timeout: float) -> str:
        cid = self._next_id()
        loop = asyncio.get_running_loop()
        deadline = loop.time() + timeout
        await self._send(Packet(cid, EXEC, command.encode("utf-8")))
        while True:
            remaining = max(0.0, deadline - loop.time())
            pkt = await asyncio.wait_for(self._read_packet(), remaining)
            if pkt.id == cid and pkt.type == RESPONSE:
                return pkt.body.decode("utf-8", errors="replace")
            # stale response from a previous request: skip it

    async def __aenter__(self) -> "RconClient":
        await self.connect()
        return self

    async def __aexit__(self, *exc) -> None:
        await self.close()
