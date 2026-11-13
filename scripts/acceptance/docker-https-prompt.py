#!/usr/bin/env python3
"""Test the native HTTPS permission prompt without opening any URL.

Requires an unlocked macOS GUI session. The script drives only its own prompt.
"""
import json
from pathlib import Path
import re
import subprocess
import tempfile

root = Path(__file__).resolve().parents[2]
source = (root / 'crates/xcast-desktop/src/remote_extensions.rs').read_text()
section = source.split('fn confirm_host_access(', 1)[1].split('fn remote_host_call(', 1)[0]
script = re.search(r'let script = r#"(.*?)"#;', section, re.S).group(1)
assert 'Duration::from_secs(35)' in section and 'child.kill()' in section
assert "alert.addButtonWithTitle('Deny')" in script
assert 'view.editable = false' in script and 'view.selectable = true' in script
assert 'scroll.hasVerticalScroller = true' in script

details = ('Connection: Test Runtime (test-id)\nhttps://runtime.example.invalid/\n'
           'Extension: test-extension\n\nOpen this URL?\nhttps://example.invalid/'
           + 'long-segment-' * 250 + 'END-MARKER\n\nThe browser may follow redirects.')
# A timer on the modal run loop measures the real view after AppKit has laid it out,
# moves to the end and back, then presses Deny. It never invokes the Open button.
probe = r'''
    ObjC.registerSubclass({name: 'XCastAcceptanceProbe', superclass: 'NSObject', methods: {
        'probe:': {types: ['void', ['id']], implementation: function(timer) {
            const clip = scroll.contentView;
            const initial = ObjC.deepUnwrap(clip.bounds).origin.y;
            const complete = ObjC.unwrap(view.string) === argv[0];
            const editable = ObjC.unwrap(view.editable);
            const selectable = ObjC.unwrap(view.selectable);
            const deny = alert.buttons.objectAtIndex(0);
            const defaultKey = ObjC.unwrap(deny.keyEquivalent);
            view.scrollRangeToVisible($.NSMakeRange(ObjC.unwrap(view.string).length - 1, 1));
            const end = ObjC.deepUnwrap(clip.bounds).origin.y;
            view.scrollRangeToVisible($.NSMakeRange(0, 1));
            const start = ObjC.deepUnwrap(clip.bounds).origin.y;
            $(JSON.stringify({initial, complete, editable, selectable, defaultKey, end, start}))
                .writeToFileAtomicallyEncodingError(argv[3], true, $.NSUTF8StringEncoding, null);
            alert.buttons.objectAtIndex(argv[4] === 'Share' ? 1 : 0).performClick(null);
        }}
    }});
    const acceptanceObserver = $.XCastAcceptanceProbe.alloc.init;
    const acceptanceTimer = $.NSTimer.timerWithTimeIntervalTargetSelectorUserInfoRepeats(1, acceptanceObserver, 'probe:', null, false);
    $.NSRunLoop.currentRunLoop.addTimerForMode(acceptanceTimer, $.NSRunLoopCommonModes);
'''
needle = '    app.activateIgnoringOtherApps(true);'
assert needle in script
script = script.replace(needle, probe + needle, 1)
with tempfile.TemporaryDirectory(prefix='xcast-https-prompt-') as tmp:
    result_path = Path(tmp) / 'result.json'
    for purpose, allow, response in [('Open URL', 'Open', 'Deny'),
                                     ('Share Clipboard Text', 'Share', 'Share')]:
        run = subprocess.run(['/usr/bin/osascript', '-l', 'JavaScript', '-e', script,
                              details, purpose, allow, str(result_path), response],
                             capture_output=True, text=True, timeout=12)
        assert run.returncode == 0 and run.stdout.strip() == response, (run.stdout, run.stderr)
        result = json.loads(result_path.read_text())
        assert result['complete'] and result['selectable'] and not result['editable'], result
        assert result['initial'] == 0 and result['start'] == 0 and result['end'] > 0, result
        assert result['defaultKey'] in ('\r', '\n'), result
    print('PASS: full text, scroll bounds, read-only selection, default Deny and Share response')
