#!/usr/bin/env python3
"""Generate the offline Unicode 17 catalog from verified upstream text files."""
import argparse
import io
import hashlib
import json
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
LOCALIZED_CLDR_FILES = {
    "zh": ("92389f71659998736530c72d4dcc86e453fe0be170cde5c5ad27094cab2a2de8", "657a839c04b1f9dd8a6de69fb716bb40eab57d60cde4e903818a19e09abd4885"),
    "zh_Hant": ("1aa9491be56437a69b1b9833dc84ec65a38fcce093810bf60ed64f179e5dfcd9", "4f4352976216414cce16621bd18ea5180a956857139b5c70db014508a5996277"),
    "ja": ("27b1009d4ca4cb61b68a9e8c52f974629d76d00b95711bd984783bc0f58d3da4", "40d8eedb99359c05606458a1ee91d2ea0a544148b9647786823efd873f2b8033"),
}
ROOT = pathlib.Path(__file__).resolve().parent.parent

# Add only characters with an observed exact-query selection in Raycast.
OBSERVED_SYMBOLS = ROOT / "docs/evidence/2026-11-14-r2-symbol-coverage/reference-exact-matches.json"

def read_source(name, directory):
    url, expected = SOURCES[name]
    data = (directory / name).read_bytes() if directory else urllib.request.urlopen(url, timeout=60).read()
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError(f"SHA-256 mismatch for {name}")
    return data.decode("utf-8")

def annotations(directory, archive):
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

def localized_annotations(directory, locale, archive):
    result = {}
    for kind, expected in zip(("annotations", "annotationsDerived"), LOCALIZED_CLDR_FILES[locale]):
        name = f"common/{kind}/{locale}.xml"
        data = (directory / name.replace("/", "-")).read_bytes() if directory else archive.read(name)
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for {name}")
        for node in ET.fromstring(data).iter("annotation"):
            value = node.text or ""
            if not value or value == "↑↑↑":
                continue
            if any(ord(char) < 32 or 127 <= ord(char) < 160 for char in value):
                raise ValueError(f"control character in {name}")
            key = node.get("cp", "").replace("\ufe0f", "")
            field = node.get("type", "keywords")
            if field not in ("tts", "keywords"):
                continue
            fields = result.setdefault(key, {})
            if field in fields and fields[field] != value:
                raise ValueError(f"conflicting {field} annotation for {key!r} in {locale}")
            fields[field] = value
    return result


def localized_rows(rows, annotations):
    output = []
    for value, english, _, _ in rows:
        fields = annotations.get(value.replace("\ufe0f", ""), {})
        name = fields.get("tts", english)
        keywords = " ".join(word.strip() for word in fields.get("keywords", "").split("|") if word.strip())
        output.append(f"{value}\t{name}\t{keywords}\n")
    return "".join(output)


def append_extra_symbols(rows, seen, unicode_data, observed, aliases):
    remaining = set(observed) - seen
    for line in unicode_data.splitlines():
        fields = line.split(";")
        value = chr(int(fields[0], 16))
        if value not in remaining:
            continue
        category = "Letters" if fields[2].startswith("L") else "Punctuation"
        name = observed[value].lower()
        source_name = fields[1].lower()
        rows.append((value, name, category, category))
        if source_name != name:
            words = aliases.setdefault(value, [])
            if source_name not in words:
                words.append(source_name)
        seen.add(value)
        remaining.remove(value)
    if remaining:
        raise ValueError(f"missing UnicodeData entries for extra symbols: {sorted(remaining)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-dir", type=pathlib.Path, help="read pinned files locally instead of downloading")
    args = parser.parse_args()
    emoji = read_source("emoji-test.txt", args.source_dir)
    unicode_data = read_source("UnicodeData.txt", args.source_dir)
    archive = None if args.source_dir else zipfile.ZipFile(io.BytesIO(urllib.request.urlopen(CLDR_URL, timeout=180).read()))
    aliases = annotations(args.source_dir, archive)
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
    observed = json.loads(OBSERVED_SYMBOLS.read_text(encoding="utf-8"))["exact_query_selected"]
    if len({item["character"] for item in observed}) != len(observed):
        raise ValueError("duplicate observed symbol")
    append_extra_symbols(rows, seen, unicode_data,
                         {item["character"]: item["label"] for item in observed}, aliases)
    rows = [(value, name, " ".join([keywords, *aliases.get(value.replace("\ufe0f", ""), [])]), category)
            for value, name, keywords, category in rows]
    output = ROOT / "crates/xcast-core/data/emoji-symbols-17.0.tsv"
    output.write_text("".join("\t".join(row) + "\n" for row in rows), encoding="utf-8")
    print(f"Wrote {len(rows)} entries to {output}")
    for locale in LOCALIZED_CLDR_FILES:
        locale_data = localized_rows(rows, localized_annotations(args.source_dir, locale, archive))
        localized_output = ROOT / f"crates/xcast-core/data/emoji-symbols-17.0-{locale}.tsv"
        localized_output.write_text(locale_data, encoding="utf-8")
        print(f"Wrote {len(rows)} entries to {localized_output}")

if __name__ == "__main__":
    main()
