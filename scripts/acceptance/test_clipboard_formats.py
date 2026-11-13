import copy
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import uuid

spec = importlib.util.spec_from_file_location("clipboard_formats", Path(__file__).with_name("clipboard-formats.py"))
clipboard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(clipboard)
spec = importlib.util.spec_from_file_location("clipboard_diagnostic", Path(__file__).with_name("clipboard-system-diagnostic.py"))
diagnostic = importlib.util.module_from_spec(spec)
spec.loader.exec_module(diagnostic)


class PasteOwnershipTest(unittest.TestCase):
    def test_direct_urls_require_all_ordered_markers_and_no_unknown_data(self):
        encode = clipboard.encoded
        urls = ['file:///first', 'file:///second']
        identity = lambda value: [['dev.xcast.acceptance-marker', encode(value)]]
        rows = [[['public.file-url', encode(urls[0])]], identity('token:0'),
                identity('token:1'), identity('token')]
        snapshot = {'count': 8, 'items': rows}
        self.assertEqual(diagnostic.adopt_direct_count(7, snapshot, snapshot, urls, 'token', encode), (8, False))
        for bad in (rows[:-1], rows + [[['other', 'value']]], rows[:1] + rows[2:],
                    [rows[0], identity('wrong'), *rows[2:]]):
            with self.assertRaises(RuntimeError):
                diagnostic.adopt_direct_count(7, {'count': 8, 'items': bad},
                                              {'count': 8, 'items': bad}, urls, 'token', encode)
        with self.assertRaises(RuntimeError):
            diagnostic.adopt_direct_count(7, snapshot, {'count': 9, 'items': rows}, urls, 'token', encode)

    @unittest.skipUnless(sys.platform == 'darwin', 'requires macOS pasteboard')
    def test_native_url_delegation_with_private_identity(self):
        name = 'dev.xcast.test.' + uuid.uuid4().hex
        board = "$.NSPasteboard.pasteboardWithName($('" + name + "'))"
        self.addCleanup(subprocess.run, ['osascript', '-l', 'JavaScript', '-e',
                                        "ObjC.import('AppKit'); " + board + '.releaseGlobally;'],
                        capture_output=True, check=True)
        reader = clipboard.BOARD.replace('$.NSPasteboard.generalPasteboard', board)
        def read():
            result = subprocess.run(['osascript', '-l', 'JavaScript', '-e', reader],
                                    input=json.dumps({'op': 'read'}), text=True, capture_output=True, check=True)
            return json.loads(result.stdout)
        with tempfile.TemporaryDirectory(prefix='xcast-native-clipboard-') as directory:
            root = Path(directory).resolve()
            helper = root / 'writer'
            subprocess.run(['swiftc', str(Path(__file__).with_name('clipboard-system-diagnostic.swift')),
                            '-framework', 'AppKit', '-o', str(helper)], check=True)
            paths = [root / 'first file.txt', root / 'second 中文.txt']
            for path in paths:
                path.write_text('fixture')
            count = read()['count']
            subprocess.run([str(helper), 'native', str(count), 'unique-marker', name, *map(str, paths)],
                           capture_output=True, check=True)
            result = read()
            expected = [[['public.file-url', clipboard.encoded(p.as_uri())],
                         ['dev.xcast.file-url', clipboard.encoded(p.as_uri())]] for p in paths]
            expected.append([['dev.xcast.acceptance-marker', clipboard.encoded('unique-marker')]])
            self.assertEqual(result['count'], count + 1)
            self.assertEqual(result['items'], expected)
            count = result['count']
            subprocess.run([str(helper), 'direct', str(count), 'unique-marker', name, *map(str, paths)],
                           capture_output=True, check=True)
            result = read()
            self.assertEqual(diagnostic.adopt_direct_count(count, result, result, [p.as_uri() for p in paths],
                                                           'unique-marker', clipboard.encoded), (count + 1, True))

    def test_two_unique_file_urls_and_marker_are_required_to_adopt(self):
        expected = [[['public.file-url', 'one'], ['dev.xcast.file-url', 'one']],
                    [['public.file-url', 'two'], ['dev.xcast.file-url', 'two']],
                    [['dev.xcast.acceptance-marker', 'unique']]]
        actual = [[['dev.xcast.file-url', 'one']], [['dev.xcast.file-url', 'two']],
                  [['dev.xcast.acceptance-marker', 'unique']]]
        fixture = {'count': 11, 'countAfter': 11, 'items': actual}
        current = {'count': 11, 'items': actual}
        self.assertEqual(clipboard.adopt_paste_count(10, fixture, current, expected, 'public.file-url'), 11)
        for row in range(3):
            changed = copy.deepcopy(actual)
            changed[row] = []
            with self.assertRaises(RuntimeError):
                clipboard.adopt_paste_count(10, {**fixture, 'items': changed},
                                             {**current, 'items': changed}, expected, 'public.file-url')

    def test_missing_standard_type_is_owned_but_remains_a_format_failure(self):
        expected = [[['public.file-url', 'url'], ['dev.xcast.file-url', 'url']]]
        actual = [[['dev.xcast.file-url', 'url']]]
        fixture = {'count': 8, 'countAfter': 8, 'items': actual}
        current = {'count': 8, 'items': actual}
        self.assertEqual(clipboard.adopt_paste_count(7, fixture, current, expected, 'public.file-url'), 8)
        self.assertNotEqual(actual, expected)
        for change in ('count', 'items'):
            altered = copy.deepcopy(current)
            if change == 'count':
                altered['count'] += 1
            else:
                altered['items'][0].append(['other', 'value'])
            with self.assertRaises(RuntimeError):
                clipboard.adopt_paste_count(7, fixture, altered, expected, 'public.file-url')

    @unittest.skipUnless(sys.platform == 'darwin', 'requires macOS pasteboard')
    def test_product_file_writer_on_named_pasteboard_across_processes(self):
        name = 'dev.xcast.test.' + uuid.uuid4().hex
        board = "$.NSPasteboard.pasteboardWithName($('" + name + "'))"
        self.addCleanup(subprocess.run, ['osascript', '-l', 'JavaScript', '-e',
                                        "ObjC.import('AppKit'); " + board + '.releaseGlobally;'],
                        capture_output=True, check=True)
        writer = (clipboard.ROOT / 'crates/xcast-desktop/src/clipboard.jxa').read_text().replace(
            '$.NSPasteboard.generalPasteboard', board)
        reader = clipboard.BOARD.replace('$.NSPasteboard.generalPasteboard', board)
        with tempfile.TemporaryDirectory(prefix='xcast-named-clipboard-') as directory:
            paths = [Path(directory) / 'first file.txt', Path(directory) / 'second 中文.txt']
            for path in paths:
                path.write_text('fixture')
            subprocess.run(['osascript', '-l', 'JavaScript', '-e', writer],
                           input=json.dumps({'method': 'write', 'fileUrls': [p.as_uri() for p in paths]}),
                           text=True, capture_output=True, check=True)
            result = subprocess.run(['osascript', '-l', 'JavaScript', '-e', reader],
                                    input=json.dumps({'op': 'read'}), text=True, capture_output=True, check=True)
            self.assertEqual(json.loads(result.stdout)['items'], [
                [['public.file-url', clipboard.encoded(p.as_uri())],
                 ['dev.xcast.file-url', clipboard.encoded(p.as_uri())]] for p in paths])
            subprocess.run(['osascript', '-l', 'JavaScript', '-e', writer],
                           input=json.dumps({'method': 'write', 'fileUrls': [p.as_uri() for p in paths],
                                             'concealed': True, 'transient': True}),
                           text=True, capture_output=True, check=True)
            result = subprocess.run(['osascript', '-l', 'JavaScript', '-e', reader],
                                    input=json.dumps({'op': 'read'}), text=True, capture_output=True, check=True)
            self.assertEqual(json.loads(result.stdout)['items'], [
                [['public.file-url', clipboard.encoded(p.as_uri())],
                 ['dev.xcast.file-url', clipboard.encoded(p.as_uri())],
                 ['org.nspasteboard.ConcealedType', ''],
                 ['org.nspasteboard.TransientType', '']] for p in paths])


if __name__ == '__main__':
    unittest.main()
