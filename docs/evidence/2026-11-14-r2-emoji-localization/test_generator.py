"""Run with python3 -m unittest discover -s docs/evidence/2026-11-14-r2-emoji-localization."""
import hashlib
import importlib.util
from pathlib import Path
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[3]
spec = importlib.util.spec_from_file_location("emoji_generator", ROOT / "scripts/generate-emoji-symbols.py")
generator = importlib.util.module_from_spec(spec)
spec.loader.exec_module(generator)


class GeneratorTests(unittest.TestCase):
    def test_fallback_variation_identity_and_marker(self):
        rows = [("❤️", "red heart", "", ""), ("❤", "heart", "", ""), ("¦", "broken bar", "", "")]
        data = generator.localized_rows(rows, {"❤": {"tts": "愛心", "keywords": "心 | 愛"}})
        self.assertEqual(data, "❤️\t愛心\t心 愛\n❤\t愛心\t心 愛\n¦\tbroken bar\t\n")

    def test_bundled_rows_keep_exact_ids_and_expected_samples(self):
        data = ROOT / "crates/xcast-core/data"
        catalog = [line.split("\t") for line in (data / "emoji-symbols-17.0.tsv").read_text().splitlines()]
        for locale, expected in (("zh", "嘿嘿"), ("zh_Hant", "笑臉"), ("ja", "にっこり笑う")):
            rows = [line.split("\t") for line in (data / f"emoji-symbols-17.0-{locale}.tsv").read_text().splitlines()]
            self.assertEqual(len(rows), 11377)
            self.assertEqual([r[0] for r in rows], [r[0] for r in catalog])
            self.assertEqual(sum(bool(r[2]) for r in rows), 4448)
            names = {r[0]: r[1] for r in rows}
            self.assertEqual(names["😀"], expected)
            self.assertEqual(names["¦"], "broken bar")
            self.assertTrue(all(len(r) == 3 for r in rows))

    def test_hashes_conflicts_and_control_characters(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            def load(base, derived):
                payloads = (base.encode(), derived.encode())
                for kind, data in zip(("annotations", "annotationsDerived"), payloads):
                    (root / f"common-{kind}-test.xml").write_bytes(data)
                generator.LOCALIZED_CLDR_FILES["test"] = tuple(hashlib.sha256(data).hexdigest() for data in payloads)
                return generator.localized_annotations(root, "test", None)
            empty = '<ldml><annotations/></ldml>'
            self.assertEqual(load('<ldml><annotations><annotation cp="❤" type="tts">↑↑↑</annotation></annotations></ldml>', empty), {})
            with self.assertRaisesRegex(ValueError, "conflicting"):
                load('<ldml><annotations><annotation cp="❤" type="tts">one</annotation><annotation cp="❤️" type="tts">two</annotation></annotations></ldml>', empty)
            with self.assertRaisesRegex(ValueError, "control character"):
                load('<ldml><annotations><annotation cp="❤">one&#9;two</annotation></annotations></ldml>', empty)
            (root / "common-annotations-test.xml").write_text(empty)
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                generator.localized_annotations(root, "test", None)


if __name__ == "__main__":
    unittest.main()
