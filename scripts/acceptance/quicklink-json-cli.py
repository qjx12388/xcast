#!/usr/bin/env python3
"""Check actual Quicklink CLI transfer in disposable profiles; no GUI or clipboard."""
import argparse
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile


def check(binary):
    passed = 0
    with tempfile.TemporaryDirectory(prefix="xcast-quicklink-json-") as directory:
        root = Path(directory)
        profile = root / "profile"
        env = dict(os.environ, XCAST_DATA_DIR=str(profile))

        def run(*args, success=True):
            result = subprocess.run(
                [str(binary), "quicklinks", *map(str, args)], env=env,
                capture_output=True, text=True, timeout=30,
            )
            assert (result.returncode == 0) == success, (
                args[0], result.returncode, result.stdout, result.stderr
            )
            return result

        def report(message):
            nonlocal passed
            passed += 1
            print(f"PASS {binary.name}: {message}", flush=True)

        def snapshot():
            with sqlite3.connect(profile / "xcast.sqlite") as db:
                return {
                    table: db.execute(f"SELECT * FROM {table} ORDER BY 1").fetchall()
                    for table in ("entries", "sync_items", "quicklink_metadata", "content_tags")
                }

        empty = root / "empty.json"
        run("export", empty)
        assert json.loads(empty.read_text()) == []
        report("empty-profile export initializes no content")

        items = [
            {"name": "Search 雪", "link": 'https://example.com/?q={argument name="Query"}'},
            {"name": "Downloads", "link": "~/Downloads", "iconName": "folder-16", "openWith": "Finder"},
            {"name": "Application", "link": "example-app://open/a", "iconName": "star-16"},
            {"name": "Search 雪", "link": "https://example.com/other"},
            {"name": "Empty optional", "link": "https://example.com", "iconName": "", "openWith": ""},
        ]
        source = root / "source.json"
        source.write_text(json.dumps(items, ensure_ascii=False))
        result = run("import", source)
        state = snapshot()
        assert len(state["entries"]) == len(items)
        assert len({row[0] for row in state["entries"]}) == len(items)
        assert len(state["sync_items"]) == len(items)
        assert all(row[3] == 1 for row in state["sync_items"])
        assert "import" in (result.stdout + result.stderr).lower()
        report("Unicode, literal templates, paths, deeplinks and optional metadata import atomically")

        exported = root / "exported.json"
        run("export", exported)
        output = json.loads(exported.read_text())

        def canonical(values):
            return sorted((v["name"], v["link"], v.get("iconName") or "", v.get("openWith") or "") for v in values)

        assert canonical(output) == canonical(items)
        assert all(set(v) <= {"name", "link", "iconName", "openWith"} for v in output)
        if os.name == "posix":
            assert exported.stat().st_mode & 0o777 == 0o600
        report("plain export retains metadata and literal values with private Unix permissions")

        unchanged = snapshot()
        run("import", exported)
        assert snapshot() == unchanged
        conflict = root / "conflict.json"
        conflict.write_text(json.dumps([dict(items[1], openWith="Other", iconName="other-16")]))
        run("import", conflict)
        assert snapshot() == unchanged
        report("same name/link duplicates skip without replacing original metadata or sync state")

        batch = root / "batch.json"
        batch.write_text(json.dumps([
            {"name": "Within batch", "link": "https://example.com/batch", "openWith": "First"},
            {"name": "Within batch", "link": "https://example.com/batch", "openWith": "Second"},
        ]))
        run("import", batch)
        repeated = snapshot()
        assert len(repeated["entries"]) == len(items) + 1
        entry_id = next(row[0] for row in repeated["entries"] if row[2] == "Within batch")
        with sqlite3.connect(profile / "xcast.sqlite") as db:
            assert db.execute("SELECT application FROM quicklink_metadata WHERE id=?", (entry_id,)).fetchone() == ("First",)
        report("in-batch duplicate keeps the first metadata")

        before = exported.read_bytes()
        run("export", exported, success=False)
        assert exported.read_bytes() == before
        report("existing export destination is never overwritten")

        unchanged = snapshot()
        for index, invalid in enumerate([
            [items[0], {"name": "Future", "link": "https://example.com", "tags": ["Work"]}],
            [items[0], {"name": "Missing link"}],
            [items[0], {"name": "Null application", "link": "https://example.com", "openWith": None}],
            [items[0], {"name": "Bad application", "link": "https://example.com", "openWith": "a\u0000b"}],
            [items[0], {"name": "Bad target", "link": "https://example.com/\n"}],
            {"quicklinks": items},
        ]):
            path = root / f"invalid-{index}.json"
            path.write_text(json.dumps(invalid))
            run("import", path, success=False)
            assert snapshot() == unchanged
        report("invalid input and unsupported fields mutate nothing")

        large = root / "large.json"
        with large.open("wb") as stream:
            stream.truncate(8 * 1024 * 1024 + 1)
        run("import", large, success=False)
        assert snapshot() == unchanged
        report("oversized file fails before any content changes")

        with sqlite3.connect(profile / "xcast.sqlite") as db:
            db.execute("""CREATE TRIGGER reject_fixture BEFORE INSERT ON entries
                WHEN NEW.title='Reject fixture' BEGIN SELECT RAISE(ABORT,'fixture'); END""")
        rejected = root / "rejected.json"
        rejected.write_text(json.dumps([
            {"name": "First would save", "link": "https://example.com/new", "openWith": "Fixture"},
            {"name": "Reject fixture", "link": "https://example.com/rejected"},
        ]))
        run("import", rejected, success=False)
        assert snapshot() == unchanged
        report("late database failure rolls back entries, icon/application metadata and pending sync")

        with sqlite3.connect(profile / "xcast.sqlite") as db:
            db.execute("UPDATE entries SET subtitle=target WHERE id=?", (entry_id,))
        derived = root / "derived.json"
        run("export", derived)
        assert len(json.loads(derived.read_text())) == len(items) + 1
        report("normal target-derived subtitle does not prevent export")

        with sqlite3.connect(profile / "xcast.sqlite") as db:
            db.execute("INSERT INTO content_tags(id,tags) VALUES(?,?)", (entry_id, '["Work"]'))
        tagged = root / "tagged.json"
        unchanged = snapshot()
        run("export", tagged, success=False)
        assert not tagged.exists() and snapshot() == unchanged
        report("tagged export fails without writing a lossy file")

        with sqlite3.connect(profile / "xcast.sqlite") as db:
            db.execute("DELETE FROM content_tags WHERE id=?", (entry_id,))
            db.execute("UPDATE entries SET subtitle='Keep me' WHERE id=?", (entry_id,))
        subtitled = root / "subtitled.json"
        unchanged = snapshot()
        run("export", subtitled, success=False)
        assert not subtitled.exists() and snapshot() == unchanged
        report("subtitled export fails without discarding local content")

    return passed


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", nargs="+", type=Path)
    args = parser.parse_args()
    total = sum(check(path.resolve(strict=True)) for path in args.binaries)
    print(f"{total} CLI integration checks passed.")
