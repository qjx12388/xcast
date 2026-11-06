"""Exercise the cross-Space harness report/cleanup paths without native UI."""
import ast
import contextlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parents[3]
source = ast.parse((ROOT/'scripts/acceptance/window-management.py').read_text())
function = next(n for n in source.body if isinstance(n, ast.FunctionDef) and n.name == 'run_cross_space_sdk_fixture')
for outcome, cleanup_fails in [('skipped', False), ('skipped', True), ('passed-membership-and-restore', False), ('passed-membership-and-restore', True), ('failed', False)]:
    with tempfile.TemporaryDirectory(prefix='xcast-cleanup-check-') as tmp:
        artifacts = Path(tmp)
        storage = artifacts/'cross-space-data/storage.json'
        storage.parent.mkdir()
        pending = {'id':'owned', 'sourceDesktop':'space:1', 'targetDesktop':'space:2'}
        result = {'skipped':'one desktop'} if outcome == 'skipped' else {'restored':{'id':'owned','desktopId':'space:1'}}
        storage.write_text(json.dumps({'window-management-cross-space':json.dumps(result),'window-management-cross-space-pending':json.dumps(pending)}))
        events=[]
        class GUI:
            def terminate(self): events.append('terminate')
            def wait(self, timeout): events.append('wait')
        def call(operation, payload=None):
            events.append(operation)
            if operation=='desktops' and outcome=='failed':raise AssertionError('desktop query failed')
            if operation=='set' and cleanup_fails:raise AssertionError('restore failed')
            return {'desktopIds':['space:1','space:2']} if operation=='membership' else []
        namespace = dict(ROOT=ROOT, ARTIFACTS=artifacts, os=os, shutil=shutil, json=json, time=time,
            subprocess=SimpleNamespace(run=lambda *a,**kw:None,Popen=lambda *a,**kw:GUI(),TimeoutExpired=subprocess.TimeoutExpired,SubprocessError=subprocess.SubprocessError),
            wait_for_owned_window=lambda:{'id':'owned','desktopId':'space:1','bounds':{}},capture_owned=lambda *a:None,call=call)
        exec(compile(ast.Module(body=[function],type_ignores=[]),'<cross-space-cleanup-check>','exec'),namespace)
        output=io.StringIO()
        raised=False
        with contextlib.redirect_stdout(output):
            try:namespace['run_cross_space_sdk_fixture']()
            except AssertionError:raised=True
        report=json.loads((artifacts/'cross-space-result.json').read_text())
        assert report['status']==('failed-cleanup' if cleanup_fails else outcome),report
        assert raised == (cleanup_fails or outcome=='failed')
        assert events.index('wait')<events.index('set'),events
        assert ('PASS SDK' in output.getvalue()) == (outcome.startswith('passed') and not cleanup_fails),output.getvalue()
print('PASS 5 cross-Space harness outcome/cleanup cases; no native GUI used')
