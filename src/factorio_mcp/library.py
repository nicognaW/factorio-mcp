"""A local, file based blueprint library.

Blueprints are stored as plain exchange strings in ``<root>/<path>.txt`` so the
library is easy to version with git, share, or edit by hand.  Sub-directories
act as folders.  A blueprint book is stored as a single file.
"""

from __future__ import annotations

import os
import re
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from . import blueprint as bp

_SAFE = re.compile(r"[^A-Za-z0-9_\-. \u4e00-\u9fff]+")


def default_root() -> Path:
    env = os.environ.get("FACTORIO_MCP_LIBRARY")
    if env:
        return Path(env).expanduser()
    return Path.home() / ".factorio-mcp" / "blueprints"


@dataclass
class Entry:
    path: str
    type: str
    label: str | None
    description: str | None
    entity_count: int | None
    size_bytes: int
    error: str | None = None

    def as_dict(self) -> dict[str, Any]:
        return {k: v for k, v in self.__dict__.items() if v is not None}


def _search_blob(rel_path: str, obj: dict[str, Any]) -> str:
    """Flattened lowercase text (labels, descriptions, entity names) across a blueprint or book."""
    tokens = [rel_path]
    for _, child in bp.iter_blueprints(obj):
        try:
            k = bp.kind_of(child)
        except bp.BlueprintError:
            continue
        body = child[k]
        if body.get("label"):
            tokens.append(str(body["label"]))
        if body.get("description"):
            tokens.append(str(body["description"]))
        if k == "blueprint":
            tokens.extend({e["name"] for e in (body.get("entities") or []) if "name" in e})
            tokens.extend({e["recipe"] for e in (body.get("entities") or []) if e.get("recipe")})
    return " ".join(tokens).lower()


class Library:
    def __init__(self, root: Path | str | None = None) -> None:
        self.root = Path(root).expanduser() if root else default_root()
        # path -> ((mtime_ns, size_bytes), Entry, search_blob)
        self._cache: dict[Path, tuple[tuple[int, int], Entry, str]] = {}

    # ------------------------------------------------------------- helpers
    def _clean_parts(self, path: str) -> list[str]:
        parts = []
        for raw in re.split(r"[\\/]+", path.strip()):
            seg = _SAFE.sub("_", raw.strip()).strip()
            if seg in ("", ".", ".."):
                continue
            parts.append(seg)
        return parts

    def _file(self, path: str) -> Path:
        parts = self._clean_parts(path)
        if not parts:
            raise ValueError("empty library path")
        if parts[-1].endswith(".txt"):
            parts[-1] = parts[-1][:-4].strip()
        if parts[-1] in ("", ".", ".."):
            raise ValueError("empty library path")
        root = self.root.resolve()
        f = root.joinpath(*parts[:-1], parts[-1] + ".txt").resolve()
        if root not in f.parents:
            raise ValueError("path escapes the library root")
        return f

    def _rel(self, f: Path) -> str:
        return f.resolve().relative_to(self.root.resolve()).with_suffix("").as_posix()

    def _entry_from_obj(self, rel: str, obj: dict[str, Any], size_bytes: int) -> tuple[Entry, str]:
        kind = bp.kind_of(obj)
        body = obj[kind]
        count = (
            len(body.get("entities") or [])
            if kind == "blueprint"
            else (len(body.get("blueprints") or []) if kind == "blueprint_book" else None)
        )
        entry = Entry(rel, kind, body.get("label"), body.get("description") or None, count, size_bytes)
        return entry, _search_blob(rel, obj)

    def _cached_entry(self, f: Path) -> tuple[Entry, str]:
        st = f.stat()
        sig = (st.st_mtime_ns, st.st_size)
        hit = self._cache.get(f)
        if hit is not None and hit[0] == sig:
            return hit[1], hit[2]
        text = f.read_text("utf-8").strip()
        rel = self._rel(f)
        try:
            obj = bp.decode(text)
            entry, blob = self._entry_from_obj(rel, obj, len(text))
        except Exception as e:  # noqa: BLE001
            entry = Entry(rel, "invalid", None, None, None, len(text), error=str(e))
            blob = rel.lower()
        self._cache[f] = (sig, entry, blob)
        return entry, blob

    # ----------------------------------------------------------------- api
    def list(self, query: str | None = None, folder: str | None = None, *, limit: int = 200) -> list[dict[str, Any]]:
        root = self.root.resolve()
        base = root
        if folder:
            parts = self._clean_parts(folder)
            if not parts:
                return []
            base = root.joinpath(*parts).resolve()
            if base != root and root not in base.parents:
                raise ValueError("folder escapes the library root")
        if not base.exists():
            return []
        q = (query or "").lower().strip()
        out = []
        for f in sorted(base.rglob("*.txt")):
            entry, blob = self._cached_entry(f)
            if q and q not in blob:
                continue
            out.append(entry.as_dict())
            if len(out) >= limit:
                break
        return out

    def get(self, path: str) -> str:
        f = self._file(path)
        if not f.exists():
            raise FileNotFoundError(f"no blueprint '{path}' in library {self.root}")
        return f.read_text("utf-8").strip()

    def save(self, path: str, blueprint_string: str, overwrite: bool = False) -> dict[str, Any]:
        cleaned = blueprint_string.strip()
        obj = bp.decode(cleaned)  # validate once
        bp.kind_of(obj)
        f = self._file(path)
        if f.exists() and not overwrite:
            raise FileExistsError(f"'{path}' already exists (pass overwrite=true)")
        f.parent.mkdir(parents=True, exist_ok=True)
        # atomic write via temp file in same directory
        fd, tmp_name = tempfile.mkstemp(dir=f.parent, prefix=".tmp-", suffix=".txt")
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as fh:
                fh.write(cleaned + "\n")
            os.replace(tmp_name, f)
        except BaseException:
            try:
                os.unlink(tmp_name)
            except OSError:
                pass
            raise
        rel = self._rel(f)
        entry, blob = self._entry_from_obj(rel, obj, len(cleaned))
        st = f.stat()
        self._cache[f] = ((st.st_mtime_ns, st.st_size), entry, blob)
        return entry.as_dict()

    def delete(self, path: str) -> bool:
        f = self._file(path)
        if not f.exists():
            raise FileNotFoundError(f"no blueprint '{path}'")
        f.unlink()
        self._cache.pop(f, None)
        # prune empty folders strictly inside library root
        root = self.root.resolve()
        p = f.parent.resolve()
        while p != root and root in p.parents and p.exists() and not any(p.iterdir()):
            p.rmdir()
            p = p.parent
        return True
