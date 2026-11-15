#!/usr/bin/env python3
"""Exercise the actual snippet CLI in disposable profiles; no GUI or clipboard."""
import argparse
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile


def check(binary):
    passed = 0
    with tempfile.TemporaryDirectory(prefix="xcast-snippet-json-") as directory:
        root = Path(directory)
        profile = root / "profile"
        env = dict(os.environ, XCAST_DATA_DIR=str(profile))

        def run(*args, success=True):
            result = subprocess.run(
                [str(binary), "snippets", *map(str, args)],
                env=env, capture_output=True, text=True, timeout=30,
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
                    for table in (
                        "entries", "sync_items", "snippet_keywords",
                        "deferred_snippet_keywords", "content_tags",
                        "text_expansion_settings",
                    )
                }

        empty = root / "empty.json"
        run("export", empty)
        assert json.loads(empty.read_text()) == []
        report("empty-profile export initializes no content")

        items = [
            {"name": "Greeting", "text": "Hello 👋\n你好", "keyword": ";greet"},
            {"name": "Greeting", "text": "Second\nline", "keyword": ";greet"},
            {"name": "Literal", "text": '{uuid} {clipboard} {argument name="Name"}'},
            {"name": "Empty keyword", "text": "", "keyword": ""},
        ]
        source = root / "source.json"
        source.write_text(json.dumps(items, ensure_ascii=False))
        result = run("import", source)
        state = snapshot()
        assert len(state["entries"]) == 4
        assert len(state["snippet_keywords"]) == 1
        assert len(state["deferred_snippet_keywords"]) == 1
        assert len(state["sync_items"]) == 4
        assert all(row[3] == 1 for row in state["sync_items"])
        assert "inactive" in (result.stdout + result.stderr).lower()
        report("Unicode, multiline, literal tokens, duplicate names and inactive keyword import")

        exported = root / "exported.json"
        run("export", exported)
        output = json.loads(exported.read_text())
        canonical = lambda values: sorted(
            (item["name"], item["text"], item.get("keyword") or "") for item in values
        )
        assert canonical(output) == canonical(items)
        assert all(set(item) <= {"name", "text", "keyword"} for item in output)
        if os.name == "posix":
            assert exported.stat().st_mode & 0o777 == 0o600
        report("plain interchange export preserves requested fields and uses private Unix mode")

        before = exported.read_bytes()
        run("export", exported, success=False)
        assert exported.read_bytes() == before
        report("export refuses to overwrite an existing file")

        unchanged = snapshot()
        for index, invalid in enumerate([
            [items[0], {"name": "Invalid", "text": "x", "tags": ["Work"]}],
            [items[0], {"name": "Missing text"}],
            [items[0], {"name": "Null keyword", "text": "x", "keyword": None}],
            [items[0], {"name": "Bad keyword", "text": "x", "keyword": "a b"}],
            {"snippets": items},
        ]):
            path = root / f"invalid-{index}.json"
            path.write_text(json.dumps(invalid))
            run("import", path, success=False)
            assert snapshot() == unchanged
        report("malformed, future-field, wrong-root and invalid-keyword files mutate nothing")

        large = root / "large.json"
        with large.open("wb") as stream:
            stream.truncate(8 * 1024 * 1024 + 1)
        run("import", large, success=False)
        assert snapshot() == unchanged
        report("oversized file rejected without changes")

        with sqlite3.connect(profile / "xcast.sqlite") as db:
            db.execute("""CREATE TRIGGER reject_fixture BEFORE INSERT ON entries
                WHEN NEW.title='Reject fixture' BEGIN SELECT RAISE(ABORT,'fixture'); END""")
        rejected = root / "rejected.json"
        rejected.write_text(json.dumps([
            {"name": "First would save", "text": "first", "keyword": ";new"},
            {"name": "Reject fixture", "text": "second"},
        ]))
        run("import", rejected, success=False)
        assert snapshot() == unchanged
        report("late database failure rolls back entries, metadata and sync pending changes")

        run("import", exported)
        repeated = snapshot()
        assert len(repeated["entries"]) == 8
        assert len({row[0] for row in repeated["entries"]}) == 8
        assert len(repeated["snippet_keywords"]) == 1
        assert len(repeated["deferred_snippet_keywords"]) == 3
        assert repeated["text_expansion_settings"] == unchanged["text_expansion_settings"]
        report("re-import creates distinct entries without stealing keywords or enabling observation")

        with sqlite3.connect(profile / "xcast.sqlite") as db:
            entry_id = repeated["entries"][0][0]
            db.execute("INSERT INTO content_tags(id,tags) VALUES(?,?)", (entry_id, '["Work"]'))
        tagged = root / "tagged.json"
        unchanged = snapshot()
        run("export", tagged, success=False)
        assert not tagged.exists()
        assert snapshot() == unchanged
        report("tagged content export fails before creating a lossy file")

    return passed


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", nargs="+", type=Path)
    args = parser.parse_args()
    total = sum(check(path.resolve(strict=True)) for path in args.binaries)
    print(f"{total} CLI integration checks passed.")
