import pytest

from factorio_mcp import blueprint as bp
from factorio_mcp.library import Library


def sample(label="x"):
    return bp.encode(bp.create_blueprint([{"name": "small-lamp", "x": 0, "y": 0}], label=label, position_mode="tile"))


def test_save_list_get_delete(tmp_path):
    lib = Library(tmp_path)
    assert lib.list() == []
    e = lib.save("lighting/lamp", sample("Lamp"))
    assert e["path"] == "lighting/lamp" and e["label"] == "Lamp" and e["entity_count"] == 1
    assert (tmp_path / "lighting" / "lamp.txt").exists()
    with pytest.raises(FileExistsError):
        lib.save("lighting/lamp", sample())
    lib.save("lighting/lamp", sample("Lamp2"), overwrite=True)
    assert lib.list()[0]["label"] == "Lamp2"
    assert lib.get("lighting/lamp").startswith("0")
    assert lib.list(query="lamp2")[0]["path"] == "lighting/lamp"
    assert lib.list(query="small-lamp")  # entity name search
    assert lib.list(query="nothing") == []
    assert lib.list(folder="lighting")[0]["path"] == "lighting/lamp"
    lib.delete("lighting/lamp")
    assert not (tmp_path / "lighting").exists()
    with pytest.raises(FileNotFoundError):
        lib.get("lighting/lamp")


def test_rejects_invalid_and_escaping_paths(tmp_path):
    lib = Library(tmp_path / "lib")
    with pytest.raises(bp.BlueprintError):
        lib.save("bad", "0garbage")
    e = lib.save("../../etc/evil", sample())
    assert e["path"] == "etc/evil"  # '..' components are dropped
    assert (tmp_path / "lib" / "etc" / "evil.txt").exists()


def test_invalid_files_are_listed_with_error(tmp_path):
    (tmp_path / "broken.txt").write_text("not a blueprint")
    lib = Library(tmp_path)
    [entry] = lib.list()
    assert entry["type"] == "invalid" and "error" in entry
