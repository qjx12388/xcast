#!/usr/bin/env python3
"""Extract localized Gregorian quarter names from the pinned CLDR release."""

import hashlib
import json
import pathlib
import sys
import tarfile

EXPECTED = "3e194fae3317cfceb1548a223f849407d4f97c827015c1280ddd981eca4214a6"


def main():
    if len(sys.argv) != 3:
        raise SystemExit("usage: generate-quarter-names.py cldr-dates-full-49.0.0.tgz OUTPUT")
    archive, output = map(pathlib.Path, sys.argv[1:])
    if hashlib.sha256(archive.read_bytes()).hexdigest() != EXPECTED:
        raise SystemExit("unexpected CLDR archive checksum")
    names = {}
    with tarfile.open(archive, "r:gz") as tar:
        for member in tar:
            parts = member.name.split("/")
            if len(parts) != 4 or parts[:2] != ["package", "main"] or parts[3] != "ca-gregorian.json":
                continue
            locale = parts[2]
            document = json.load(tar.extractfile(member))
            quarters = document["main"][locale]["dates"]["calendars"]["gregorian"]["quarters"]
            names[locale] = [
                [[quarters[context][width][str(i)] for i in range(1, 5)]
                 for width in ("abbreviated", "wide")]
                for context in ("format", "stand-alone")
            ]
    if len(names) != 657 or "und" not in names:
        raise SystemExit("unexpected CLDR locale inventory")
    output.write_text(json.dumps(names, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
