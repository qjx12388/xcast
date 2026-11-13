#!/usr/bin/env python3
"""Offline safety checks for the Docker clipboard acceptance protocol."""
import ast
import importlib.util
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import types
import unittest
from unittest.mock import patch

source = Path(__file__).with_name('docker-extension.py')
tree = ast.parse(source.read_text())
function = next(node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name == 'allow_clipboard')
namespace = {'__file__': str(source), 'importlib': importlib, 'Path': Path, 'os': os,
             'signal': signal, 'shutil': shutil, 'subprocess': subprocess, 'ARTIFACTS': Path('/tmp'),
             'gui': types.SimpleNamespace(pid=123, wait=lambda **kwargs: None),
             'permission_dialog': lambda: 456, 'passed': lambda name: None,
             'check_tree': lambda *args: None}
exec(compile(ast.Module(body=[function], type_ignores=[]), str(source), 'exec'), namespace)


class ClipboardSafety(unittest.TestCase):
    def run_case(self, output):
        marker = 'XCAST_DOCKER_ACCEPTANCE_' + 'a' * 32
        original = {'count': 10, 'items': [[['public.utf8-plain-text', 'original']]]}
        state = dict(original)
        writes = []
        with tempfile.TemporaryDirectory() as root:
            backup_dir = Path(root) / 'backup'
            backup_dir.mkdir()
            def board(request):
                if request['op'] == 'write':
                    writes.append(request)
                    state.update(count=state['count'] + 1, items=request['items'])
                    return {'count': state['count']}
                return dict(state) if request['op'] == 'read' else {'count': state['count']}
            fake = types.SimpleNamespace(check_unlocked_session=lambda: None, check_accessibility=lambda: None,
                                         board=board, durable_backup=lambda snapshot: backup_dir,
                                         encoded=lambda value: 'encoded-marker')
            spec = types.SimpleNamespace(loader=types.SimpleNamespace(exec_module=lambda module: None))
            def approve(*args, **kwargs):
                state.update(output)
            namespace['run'] = approve
            namespace['wait'] = lambda predicate, *args, **kwargs: self.assertTrue(predicate())
            with patch.object(importlib.util, 'spec_from_file_location', return_value=spec), \
                 patch.object(importlib.util, 'module_from_spec', return_value=fake), \
                 patch.object(os, 'killpg', side_effect=ProcessLookupError):
                if output == {'count': 11, 'items': [[['public.utf8-plain-text', 'encoded-marker']]]}:
                    namespace['allow_clipboard'](marker)
                    self.assertEqual(writes[0]['items'], original['items'])
                    self.assertFalse(backup_dir.exists())
                else:
                    with self.assertRaises(RuntimeError):
                        namespace['allow_clipboard'](marker)
                    self.assertEqual(writes, [])
                    self.assertTrue(backup_dir.exists())

    def test_restores_unique_owned_write(self):
        self.run_case({'count': 11, 'items': [[['public.utf8-plain-text', 'encoded-marker']]]})

    def test_retains_unknown_write(self):
        self.run_case({'count': 11, 'items': [[['public.utf8-plain-text', 'another-writer']]]})

    def test_retains_matching_content_after_extra_change(self):
        self.run_case({'count': 12, 'items': [[['public.utf8-plain-text', 'encoded-marker']]]})


if __name__ == '__main__':
    unittest.main()
