#!/usr/bin/env python3
"""Validate immutable updater configuration before signing the bundle."""
import base64
import os
from pathlib import Path
import plistlib
import re
import sys
from urllib.parse import urlsplit


def configure(plist, env):
    feed, key = env.get('XCAST_UPDATE_FEED_URL', ''), env.get('XCAST_UPDATE_PUBLIC_KEY', '')
    if bool(feed) != bool(key):
        raise ValueError('Set both XCAST_UPDATE_FEED_URL and XCAST_UPDATE_PUBLIC_KEY')
    version = env.get('XCAST_BUILD_VERSION', plist['CFBundleVersion'])
    if not re.fullmatch(r'[1-9][0-9]*', version):
        raise ValueError('XCAST_BUILD_VERSION must be a positive, monotonically increasing integer')
    plist['CFBundleVersion'] = version
    if not feed:
        return False
    url = urlsplit(feed)
    local = url.hostname in ('127.0.0.1', 'localhost', '::1')
    if (url.scheme != 'https' and not (url.scheme == 'http' and local)) or not url.hostname or url.username or url.password or url.fragment:
        raise ValueError('Update feed requires HTTPS (HTTP allowed only for loopback acceptance)')
    if len(base64.b64decode(key, validate=True)) != 32:
        raise ValueError('Update public key must be a base64 Ed25519 public key')
    plist.update(SUFeedURL=feed, SUPublicEDKey=key, SUEnableAutomaticChecks=False,
                 SUAutomaticallyUpdate=False, SUScheduledCheckInterval=86400,
                 SURequireSignedFeed=True, SUVerifyUpdateBeforeExtraction=True,
                 SUEnableInstallerLauncherService=False, SUEnableDownloaderService=False)
    if url.scheme == 'http':
        plist['NSAppTransportSecurity'] = {'NSAllowsLocalNetworking': True}
    return True


if __name__ == '__main__':
    path = Path(sys.argv[1])
    data = plistlib.loads(path.read_bytes())
    enabled = configure(data, os.environ)
    path.write_bytes(plistlib.dumps(data))
    print('configured' if enabled else 'disabled')
