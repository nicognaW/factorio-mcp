"""A local, file based blueprint library.

Blueprints are stored as plain exchange strings in ``<root>/<path>.txt`` so the
library is easy to version with git, share, or edit by hand.  Sub-directories
act as folders.  A blueprint book is stored as a single file.
"""

from __future__ import annotations

import os
import re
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
        d = {k: v for k, v in self.__dict__.items() if v is not None}
        return d


class Library:
    def __init__(self, root: Path | str | None = None) -> None:
        self.root = Path(root).expanduser() if root else default_root()

    # ------------------------------------------------------------- helpers
    def _file(self, path: str) -> Path:
        parts = [p for p in re.split(r"[\\/]+", path.strip()) if p not in ("", ".", "..")]
        if not parts:
            raise ValueError("empty library path")
        parts = [_SAFE.sub("_", p).strip() or "_" for p in parts]
        if parts[-1].endswith(".txt"):
            parts[-1] = parts[-1][:-4]
        f = self.root.joinpath(*parts[:-1], parts[-1] + ".txt")
        root = self.root.resolve()
        if root not in f.resolve().parents and f.resolve() != root:
            raise ValueError("path escapes the library root")
        return f

    def _rel(self, f: Path) -> str:
        return f.relative_to(self.root).with_suffix("").as_posix()

    def _entry(self, f: Path) -> Entry:
        text = f.read_text("utf-8").strip()
        try:
            obj = bp.decode(text)
            kind = bp.kind_of(obj)
            body = obj[kind]
            count = len(body.get("entities") or []) if kind == "blueprint" else (
                len(body.get("blueprints") or []) if kind == "blueprint_book" else None)
            return Entry(self._rel(f), kind, body.get("label"), (body.get("description") or None), count, len(text))
        except Exception as e:  # noqa: BLE001
            return Entry(self._rel(f), "invalid", None, None, None, len(text), error=str(e))

    # ----------------------------------------------------------------- api
    def list(self, query: str | None = None, folder: str | None = None) -> list[dict[str, Any]]:
        base = self.root
        if folder:
            base = self._file(folder + "/x").parent
        if not base.exists():
            return []
        q = (query or "").lower()
        out = []
        for f in sorted(base.rglob("*.txt")):
            e = self._entry(f)
            if q:
                hay = " ".join(filter(None, [e.path, e.label, e.description])).lower()
                if q not in hay:
                    # search entity names too
                    try:
                        s = bp.summarize(bp.decode(f.read_text("utf-8")))
                        hay += " " + " ".join(s.get("entities", {}).keys())
                    except Exception:  # noqa: BLE001
                        pass
                    if q not in hay:
                        continue
            out.append(e.as_dict())
        return out

    def get(self, path: str) -> str:
        f = self._file(path)
        if not f.exists():
            raise FileNotFoundError(f"no blueprint '{path}' in library {self.root}")
        return f.read_text("utf-8").strip()

    def save(self, path: str, blueprint_string: str, overwrite: bool = False) -> dict[str, Any]:
        obj = bp.decode(blueprint_string)  # validate
        bp.kind_of(obj)
        f = self._file(path)
        if f.exists() and not overwrite:
            raise FileExistsError(f"'{path}' already exists (pass overwrite=true)")
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_text(blueprint_string.strip() + "\n", "utf-8")
        return self._entry(f).as_dict()

    def delete(self, path: str) -> bool:
        f = self._file(path)
        if not f.exists():
            raise FileNotFoundError(f"no blueprint '{path}'")
        f.unlink()
        # prune empty folders
        p = f.parent
        while p != self.root and p.exists() and not any(p.iterdir()):
            p.rmdir()
            p = p.parent
        return True
