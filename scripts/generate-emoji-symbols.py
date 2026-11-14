#!/usr/bin/env python3
"""Generate the offline Unicode 17 catalog from verified upstream text files."""
import argparse
import io
import hashlib
import pathlib
import re
import urllib.request
import xml.etree.ElementTree as ET
import zipfile

SOURCES = {
    "emoji-test.txt": ("https://www.unicode.org/Public/17.0.0/emoji/emoji-test.txt", "1d8a944f88d7952f7ef7c5167fef3c67995bcae24543949710231b03a201acda"),
    "UnicodeData.txt": ("https://www.unicode.org/Public/17.0.0/ucd/UnicodeData.txt", "2e1efc1dcb59c575eedf5ccae60f95229f706ee6d031835247d843c11d96470c"),
}
CLDR_URL = "https://www.unicode.org/Public/cldr/48/core.zip"
CLDR_FILES = {
    "common/annotations/en.xml": "8511aadd046fdba2f0ffe590266ced8bbf48175ad139b2675d85d7141057b235",
    "common/annotationsDerived/en.xml": "a00ea336effd538248af6c3c705a8562133e5bdef354a94d18b206324e1f790b",
}
ROOT = pathlib.Path(__file__).resolve().parent.parent

def read_source(name, directory):
    url, expected = SOURCES[name]
    data = (directory / name).read_bytes() if directory else urllib.request.urlopen(url, timeout=60).read()
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError(f"SHA-256 mismatch for {name}")
    return data.decode("utf-8")

def annotations(directory):
    archive = None
    if directory is None:
        archive = zipfile.ZipFile(io.BytesIO(urllib.request.urlopen(CLDR_URL, timeout=180).read()))
    result = {}
    for name, expected in CLDR_FILES.items():
        data = (directory / name.replace("/", "-")).read_bytes() if directory else archive.read(name)
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for {name}")
        for node in ET.fromstring(data).iter("annotation"):
            if node.get("type") == "tts" or not node.text:
                continue
            key = node.get("cp", "").replace("\ufe0f", "")
            result.setdefault(key, []).extend(word.strip() for word in node.text.split("|") if word.strip())
    return result

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-dir", type=pathlib.Path, help="read pinned files locally instead of downloading")
    args = parser.parse_args()
    emoji = read_source("emoji-test.txt", args.source_dir)
    unicode_data = read_source("UnicodeData.txt", args.source_dir)
    aliases = annotations(args.source_dir)
    rows, seen = [], set()
    group = subgroup = ""
    for line in emoji.splitlines():
        if line.startswith("# group: "):
            group = line.removeprefix("# group: ")
        elif line.startswith("# subgroup: "):
            subgroup = line.removeprefix("# subgroup: ")
        elif "; fully-qualified" in line:
            codepoints, comment = line.split(";", 1)[0].strip(), line.split("#", 1)[1].strip()
            match = re.match(r"\S+ E[\d.]+ (.+)", comment)
            if not match:
                raise ValueError(f"unexpected emoji line: {line}")
            value = "".join(chr(int(cp, 16)) for cp in codepoints.split())
            if value not in seen:
                rows.append((value, match.group(1), f"{group} {subgroup.replace('-', ' ')}", group))
                seen.add(value)
    categories = {"Sm": "Math Symbols", "Sc": "Currency Symbols", "Sk": "Modifier Symbols", "So": "Other Symbols"}
    for line in unicode_data.splitlines():
        fields = line.split(";")
        codepoint, name, category = fields[:3]
        if category not in categories or name.startswith("<"):
            continue
        value = chr(int(codepoint, 16))
        if value not in seen:
            rows.append((value, name.lower(), categories[category], categories[category]))
            seen.add(value)
    rows = [(value, name, " ".join([keywords, *aliases.get(value.replace("\ufe0f", ""), [])]), category)
            for value, name, keywords, category in rows]
    output = ROOT / "crates/xcast-core/data/emoji-symbols-17.0.tsv"
    output.write_text("".join("\t".join(row) + "\n" for row in rows), encoding="utf-8")
    print(f"Wrote {len(rows)} entries to {output}")

if __name__ == "__main__":
    main()
