import json, os, pathlib, plistlib, select, subprocess, sys, tempfile, time
root = pathlib.Path(__file__).resolve().parents[3]
if '--repeat' in sys.argv:
    index = sys.argv.index('--repeat')
    count = int(sys.argv[index + 1])
    if not 1 <= count <= 5: raise SystemExit('--repeat must be between 1 and 5')
    child_args = sys.argv[1:index] + sys.argv[index + 2:]
    for iteration in range(count):
        print(f'iteration={iteration + 1}/{count}', flush=True)
        subprocess.run([sys.executable, __file__, *child_args], check=True)
    raise SystemExit(0)
if '--tab' in sys.argv and '--space' in sys.argv:
    raise SystemExit('choose at most one delimiter')
tmp = pathlib.Path(tempfile.mkdtemp(prefix='xcast-duplicate-config-'))
source_code = (root / 'crates/xcast-desktop/src/text_expander.swift').read_text()
if '--one-second-deadline' in sys.argv:
    before = 'Date().timeIntervalSince(focusFailureSince!) >= 5'
    assert source_code.count(before) == 1
    source_code = source_code.replace(before, 'Date().timeIntervalSince(focusFailureSince!) >= 1', 1)
if '--old-focus' in sys.argv:
    before = '    if insertion == nil { matcher.reset(); focused = nil; return }'
    after = '    matcher.reset()\n    if insertion == nil { focused = nil; return }'
    assert before in source_code
    source_code = source_code.replace(before, after, 1)
source_code = source_code.replace(
    'func cancelInsertion() { insertion = nil; matcher.reset(); focusFailureSince = nil }',
    'func cancelInsertion(reason: Int) { fputs("PROBE cancel source_line=\\(reason) deferred=\\(insertion?.deferred.count ?? -1) offset=\\(insertion?.offset ?? -1)\\n", stderr); insertion = nil; matcher.reset(); focusFailureSince = nil }')
source_code = '\n'.join(line.replace('cancelInsertion()', f'cancelInsertion(reason: {number})')
                        for number, line in enumerate(source_code.split('\n'), 1))
source_code = source_code.replace('func focusUnavailable() {\n    blocked', 'func focusUnavailable() {\n    var pid: pid_t = 0; if let field = focused { AXUIElementGetPid(field, &pid) }\n    fputs("PROBE focus-unavailable insertion=\\(insertion != nil) sameApp=\\(NSWorkspace.shared.frontmostApplication?.processIdentifier == pid)\\n", stderr)\n    blocked')
source_code = source_code.replace('if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {\n', 'if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {\n        fputs("PROBE tap-disabled\\n", stderr)\n')
source_code = source_code.replace('if IsSecureEventInputEnabled() { cancelInteractive();', 'if IsSecureEventInputEnabled() { fputs("PROBE secure-input\\n", stderr); cancelInteractive();')
source_code = source_code.replace('    for _ in 0..<count { postKey(51, true, proxy: proxy);', '    fputs("PROBE deletion-request count=\\(count)\\n", stderr)\n    for _ in 0..<count { postKey(51, true, proxy: proxy);')
source_code = source_code.replace('        pending.offset = end\n', '        fputs("PROBE body-post start=\\(pending.offset) end=\\(end) total=\\(pending.units.count)\\n", stderr)\n        pending.offset = end\n')
source_code = source_code.replace('    if insertion != nil {\n        // The delimiter down event', '    fputs("PROBE captured type=\\(type == .keyDown ? "down" : "up") insertion=\\(insertion != nil)\\n", stderr)\n    if insertion != nil {\n        // The delimiter down event', 1)
source_code = source_code.replace('insertion!.deferred.append(copy)\n', 'insertion!.deferred.append(copy)\n            fputs("PROBE enqueue count=\\(insertion!.deferred.count) type=\\(type == .keyDown ? \"down\" : \"up\")\\n", stderr)\n')
source_code = source_code.replace('let next = pending.deferred.removeFirst()\n', 'let next = pending.deferred.removeFirst()\n        fputs("PROBE replay remaining=\\(pending.deferred.count) type=\\(next.type == .keyDown ? \"down\" : \"up\")\\n", stderr)\n')
source_code = source_code.replace('PROBE ', r'PROBE t=\(ProcessInfo.processInfo.systemUptime) ')
probe_source = tmp / 'probe.swift'
probe_source.write_text(source_code)
probe_binary = tmp / 'probe-helper'
subprocess.run(['swiftc', str(probe_source), '-o', str(probe_binary)], check=True)
contents = tmp / 'Fixture.app/Contents'
(contents / 'MacOS').mkdir(parents=True)
fixture = contents / 'MacOS/expansion-editor'
subprocess.run(['swiftc', str(root / 'scripts/acceptance/text-expansion-fixture.swift'), '-o', str(fixture)], check=True)
def check_input():
    output = subprocess.check_output([str(fixture), 'input-check'], text=True, timeout=5).strip()
    if 'AXIsProcessTrusted=true' not in output or 'postEventAccess=true' not in output or 'secureInput=false' not in output:
        raise RuntimeError(f'input prerequisites unavailable: {output}')

check_input()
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

def editor_is_frontmost():
    result = subprocess.run(['osascript', '-e', 'tell application "System Events" to get unix id of first application process whose frontmost is true'], capture_output=True, text=True, timeout=5)
    return result.returncode == 0 and result.stdout.strip() == str(editor.pid)

try:
    subprocess.run([str(fixture), 'source', 'com.apple.keylayout.ABC'], check=True)
    editor_log = open(tmp / 'editor.log', 'w')
    editor = subprocess.Popen([str(fixture), 'editor', str(result), '--diagnostic', *(['--stall-first-body'] if '--stall-first-body' in sys.argv else [])], stdout=subprocess.DEVNULL, stderr=editor_log)
    wait(result.exists, 5, 'editor did not start')
    subprocess.run(['osascript','-e', f'tell application "System Events" to set frontmost of (first application process whose unix id is {editor.pid}) to true'], check=True, stdout=subprocess.DEVNULL)
    wait(editor_is_frontmost, 5, 'editor did not become frontmost')
    probe_log = open(tmp / 'probe.log', 'w')
    helper = subprocess.Popen([str(probe_binary)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=probe_log, bufsize=0)
    if '--no-ready-wait' not in sys.argv:
        helper_message(lambda x: x.get('ready') is True)
    body = '😀' * 8192
    config = (json.dumps({'enabled':True,'excluded_apps':[],'snippets':[{'keyword':';max','text':body}]}, ensure_ascii=False) + '\n').encode()
    helper.stdin.write(config); helper.stdin.flush()
    if '--no-ready-wait' not in sys.argv:
        helper_message(lambda x: x.get('status') == 'Text Expansion active · local only')
        time.sleep(.5)
    delimiter = '\t' if '--tab' in sys.argv else ' '
    if '--consecutive' in sys.argv:
        typed = ';max' + delimiter + ';max' + delimiter
        expected = (body + delimiter) * 2
    elif '--tab' in sys.argv or '--space' in sys.argv:
        typed = ';max' + delimiter
        expected = body + delimiter
    else:
        typed = ';max xyz'
        expected = body + ' xyz'
    check_input()
    wait(editor_is_frontmost, 5, 'editor lost frontmost status before input')
    subprocess.run([str(fixture), 'type', typed, '--session-tap', '--burst'], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline and result.read_text() != expected:
        time.sleep(.01)
    passed = result.read_text() == expected
    editor_log.flush()
    received = (tmp / 'editor.log').read_text().count('owned-editor key event:')
    print(f'passed={passed} observed_bytes={result.stat().st_size} expected_bytes={len(expected.encode())} editor_key_events={received} helper_alive={helper.poll() is None} editor_alive={editor.poll() is None} probe={tmp / "probe.log"}')
    if not passed: raise SystemExit(1)

finally:
    for proc in (typer, helper, editor):
        if proc and proc.poll() is None:
            proc.terminate()
            try: proc.wait(timeout=5)
            except subprocess.TimeoutExpired: proc.kill(); proc.wait()
    subprocess.run([str(fixture), 'source', source], check=True)
