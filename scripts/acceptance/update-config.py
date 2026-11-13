#!/usr/bin/env python3
"""Configuration must fail closed before any bundle is signed."""
import importlib.util
from pathlib import Path
import base64

spec = importlib.util.spec_from_file_location('config', Path(__file__).parents[1] / 'configure-updates.py')
config = importlib.util.module_from_spec(spec)
spec.loader.exec_module(config)
key = base64.b64encode(bytes(range(32))).decode()
for url in ('https://updates.example.invalid/appcast.xml', 'http://127.0.0.1:8766/appcast.xml', 'http://[::1]:8766/appcast.xml'):
    plist = {'CFBundleVersion': '1'}
    assert config.configure(plist, {'XCAST_UPDATE_FEED_URL': url, 'XCAST_UPDATE_PUBLIC_KEY': key})
    assert plist['SURequireSignedFeed'] and plist['SUVerifyUpdateBeforeExtraction']
    assert not plist['SUEnableAutomaticChecks'] and not plist['SUAutomaticallyUpdate']
for env in (
    {'XCAST_UPDATE_FEED_URL': 'https://updates.example.invalid'},
    {'XCAST_UPDATE_PUBLIC_KEY': key},
    *({'XCAST_UPDATE_FEED_URL': url, 'XCAST_UPDATE_PUBLIC_KEY': key} for url in (
        'http://updates.example.invalid/feed', 'file:///tmp/feed', 'https://u:p@example.invalid/feed',
        'https://example.invalid/feed#fragment', 'ftp://localhost/feed')),
    {'XCAST_UPDATE_FEED_URL': 'https://example.invalid/feed', 'XCAST_UPDATE_PUBLIC_KEY': 'invalid'},
    *({'XCAST_BUILD_VERSION': version} for version in ('0', '-1', '1.2', 'abc')),
):
    try:
        config.configure({'CFBundleVersion': '1'}, env)
    except ValueError:
        pass
    else:
        raise AssertionError(env)
assert not config.configure({'CFBundleVersion': '1'}, {})
print('update configuration acceptance passed')
