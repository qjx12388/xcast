#!/usr/bin/env python3
"""Create a deterministic synthetic source database for local-performance.py."""
import argparse
import os
import sqlite3
from pathlib import Path

KINDS = ("application", "file", "quicklink", "snippet", "note", "command",
         "extension", "calculator", "script_command")
WORDS = ("Orchard", "Telescope", "Harbor", "Notebook", "Satellite", "Calendar")


def rows(count):
    for i in range(count):
        group, variant = divmod(i, 4)
        title = f"{WORDS[group % len(WORDS)]} project {group:05d}"
        title += ("", " draft", " drafts", " archive")[variant]
        title += " reference material" * (group % 5)
        yield (f"varied:{i:08d}", KINDS[i % len(KINDS)], title,
               f"Synthetic {WORDS[(group + 1) % len(WORDS)]} record", f"/fixture/{i:08d}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("database", type=Path, help="new database path; an existing file is never replaced")
    parser.add_argument("--entries", type=int, default=10000)
    args = parser.parse_args()
    if args.entries < 36:
        parser.error("--entries must be at least 36 to exercise every kind and title variant")
    fd = os.open(args.database, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    os.close(fd)
    with sqlite3.connect(args.database) as db:
        db.execute("CREATE TABLE entries (id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL, subtitle TEXT NOT NULL, target TEXT NOT NULL)")
        db.executemany("INSERT INTO entries VALUES (?, ?, ?, ?, ?)", rows(args.entries))
        total, kinds, shortest, longest = db.execute(
            "SELECT COUNT(*), COUNT(DISTINCT kind), MIN(length(title)), MAX(length(title)) FROM entries"
        ).fetchone()
        assert total == args.entries and kinds == len(KINDS) and longest > shortest
        assert db.execute("SELECT COUNT(*) FROM entries WHERE title LIKE 'Orchard project 00000%'").fetchone()[0] == 4
    print(f"Created {total} synthetic entries across {kinds} kinds; title lengths {shortest}–{longest}.")


if __name__ == "__main__":
    main()
