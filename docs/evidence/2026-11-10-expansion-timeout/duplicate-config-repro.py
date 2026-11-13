import json, os, pathlib, plistlib, select, subprocess, sys, tempfile, time
root = pathlib.Path(__file__).resolve().parents[3]
tmp = pathlib.Path(tempfile.mkdtemp(prefix='xcast-duplicate-config-'))
contents = tmp / 'Fixture.app/Contents'
(contents / 'MacOS').mkdir(parents=True)
fixture = contents / 'MacOS/expansion-editor'
subprocess.run(['swiftc', str(root / 'scripts/acceptance/text-expansion-fixture.swift'), '-o', str(fixture)], check=True)
with (contents / 'Info.plist').open('wb') as f:
    plistlib.dump({'CFBundleIdentifier':'app.xcast.expansion-test','CFBundleExecutable':fixture.name,'CFBundleName':'Fixture','CFBundlePackageType':'APPL'}, f)
source = subprocess.check_output([str(fixture), 'source'], text=True).strip()
result = tmp / 'editor.txt'
editor = helper = typer = None

def wait(predicate, limit, label):
    end = time.monotonic() + limit
    while time.monotonic() < end:
        if predicate(): return True
        time.sleep(.0005)
    raise RuntimeError(label)

def helper_message(wanted):
    end = time.monotonic() + 5
    while time.monotonic() < end:
        ready, _, _ = select.select([helper.stdout], [], [], .1)
        if ready:
            line = helper.stdout.readline()
            if not line: break
            obj = json.loads(line)
            if wanted(obj): return
    raise RuntimeError('helper did not reach expected fixed status')

try:
    subprocess.run([str(fixture), 'source', 'com.apple.keylayout.ABC'], check=True)
    editor = subprocess.Popen([str(fixture), 'editor', str(result)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wait(result.exists, 5, 'editor did not start')
    subprocess.run(['osascript','-e', f'tell application "System Events" to set frontmost of (first application process whose unix id is {editor.pid}) to true'], check=True, stdout=subprocess.DEVNULL)
    helper = subprocess.Popen([str(root / 'target/debug/bundle/XCast.app/Contents/MacOS/xcast-text-expander')], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, bufsize=0)
    helper_message(lambda x: x.get('ready') is True)
    body = '😀' * 8192
    config = (json.dumps({'enabled':True,'excluded_apps':[],'snippets':[{'keyword':';max','text':body}]}, ensure_ascii=False) + '\n').encode()
    helper.stdin.write(config); helper.stdin.flush()
    helper_message(lambda x: x.get('status') == 'Text Expansion active · local only')
    time.sleep(.5)
    subprocess.run([str(fixture), 'type', ';max', '--session-tap'], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wait(lambda: result.exists() and result.stat().st_size == 4, 3, 'keyword not delivered')
    typer = subprocess.Popen([str(fixture), 'type', ' ', '--session-tap', '--burst'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wait(lambda: result.exists() and result.stat().st_size == 0, 3, 'deletion not observed')
    repeat = '--repeat' in sys.argv
    if repeat:
        helper.stdin.write(config); helper.stdin.flush()
    typer.wait()
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline and result.read_text() != body + ' ':
        time.sleep(.01)
    size = result.stat().st_size
    print(f'deletion_observed=true repeated_config_sent={repeat} helper_alive={helper.poll() is None} editor_alive={editor.poll() is None} final_bytes={size} expected_bytes=32769')
    if result.read_text() != body + ' ': raise SystemExit(1)
finally:
    for proc in (typer, helper, editor):
        if proc and proc.poll() is None:
            proc.terminate()
            try: proc.wait(timeout=5)
            except subprocess.TimeoutExpired: proc.kill(); proc.wait()
    subprocess.run([str(fixture), 'source', source], check=True)
