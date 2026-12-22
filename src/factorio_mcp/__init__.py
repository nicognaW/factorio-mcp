"""factorio-mcp - MCP server for Factorio (map data, blueprints, Helmod and other mods)."""

__all__ = ["main"]


def main() -> None:
    from .server import main as _main

    _main()
