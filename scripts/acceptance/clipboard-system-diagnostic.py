"""Explicitly diagnose file URL representations on the system pasteboard."""
import argparse
import importlib.util, json, os, pathlib, re, secrets, subprocess, tempfile

def adopt_direct_count(previous, current, confirm, urls, marker, encode):
    """Require ordered random identities and accept only known URL representations."""
    expected_count = previous + 1
    if (current.get('count') != expected_count or confirm != current
            or not isinstance(current.get('items'), list)):
        raise RuntimeError('clipboard changed unexpectedly; current clipboard retained')
    remaining = list(current['items'])
    all_urls_present = True
    for index, url in enumerate(urls):
        file_row = [['public.file-url', encode(url)]]
        if remaining and remaining[0] == file_row:
            remaining.pop(0)
        else:
            all_urls_present = False
            if remaining and remaining[0] == []:
                remaining.pop(0)
        identity = [['dev.xcast.acceptance-marker', encode(marker + ':' + str(index))]]
        if not remaining or remaining.pop(0) != identity:
            raise RuntimeError('clipboard identity differs; current clipboard retained')
    sentinel = [['dev.xcast.acceptance-marker', encode(marker)]]
    if remaining != [sentinel]:
        raise RuntimeError('clipboard contains unexpected data; current clipboard retained')
    return expected_count, all_urls_present


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--diagnose-system-pasteboard', action='store_true', required=True,
                        help='temporarily replace the system pasteboard, then restore it if ownership is verified')
    parser.add_argument('--mode', choices=['data', 'string', 'native', 'direct'], action='append',
                        help='limit the comparison to one or more selected writers')
    parser.add_argument('--files', choices=['mixed', 'reverse', 'ascii'], default='mixed',
                        help='choose synthetic filenames for the comparison')
    args = parser.parse_args()
    repo = pathlib.Path(__file__).resolve().parents[2]
    spec = importlib.util.spec_from_file_location('fixture', repo/'scripts/acceptance/clipboard-formats.py')
    f = importlib.util.module_from_spec(spec); spec.loader.exec_module(f)
    f.check_unlocked_session()
    processes = subprocess.run(['ps', '-axo', 'comm='], capture_output=True, text=True, check=True).stdout.splitlines()
    if any('xcast-clipboard-watcher' in path or re.search(r'/clipboard-[0-9a-f]{64}$', path)
           for path in processes):
        raise RuntimeError('XCast clipboard watcher running; no clipboard changes made')
    with tempfile.TemporaryDirectory(prefix='xcast-general-matrix-', dir='/tmp') as d:
        root = pathlib.Path(d).resolve()
        helper = root/'writer'
        subprocess.run(['swiftc', str(pathlib.Path(__file__).with_suffix('.swift')), '-framework', 'AppKit',
                        '-o', str(helper)], check=True)
        names = {'mixed': ['first file.txt', 'second 中文.txt'],
                 'reverse': ['first 中文.txt', 'second file.txt'],
                 'ascii': ['first file.txt', 'second file.txt']}[args.files]
        paths = [root/name for name in names]
        for path in paths: path.write_text('fixture')
        backup = f.board({'op':'read'})
        directory = f.durable_backup(backup)
        print('Private backup:',directory,flush=True)
        owned = backup['count']; attempted = False; complete = False; failures = []
        expected_current = backup['items']
        try:
            for mode in args.mode or ['data','string','native','direct']:
                now=f.board({'op':'read'})
                if now['count'] != owned or now['items'] != expected_current:
                    raise RuntimeError('intervening change; current clipboard retained')
                marker=secrets.token_hex(32)
                expected=[]
                for path in paths:
                    value=f.encoded(path.as_uri())
                    row=[['public.file-url',value]]
                    row.append(['dev.xcast.file-url',value])
                    expected.append(row)
                expected.append([['dev.xcast.acceptance-marker', f.encoded(marker)]])
                attempted=True
                proc=subprocess.run([str(helper), mode, str(owned), marker, 'general', *map(str,paths)], capture_output=True, text=True, check=True)
                if int(proc.stdout.strip()) != owned+1: raise RuntimeError('unexpected writer count')
                current=f.board({'op':'read'})
                # Save only after the stable read at the expected change count.
                if current['count'] != owned+1: raise RuntimeError('intervening change; current clipboard retained')
                fd=os.open(directory/(mode+'.json'), os.O_WRONLY|os.O_CREAT|os.O_EXCL, 0o600)
                with os.fdopen(fd,'w') as output: json.dump(current,output,separators=(',',':'))
                confirm=f.board({'op':'read'})
                fixture={'count': current['count'], 'countAfter': current['count'], 'items': current['items']}
                if mode == 'direct':
                    owned, formats_present = adopt_direct_count(
                        owned, current, confirm, [path.as_uri() for path in paths], marker, f.encoded)
                else:
                    owned=f.adopt_paste_count(owned, fixture, confirm, expected, 'public.file-url')
                    formats_present = current['items'] == expected
                expected_current=current['items']
                if not formats_present:
                    failures.append(mode)
                    print(mode, 'standard URL missing', flush=True)
                else:
                    print(mode, 'both public URLs present', flush=True)
            complete=not failures
        finally:
            if attempted:
                current=f.board({'op':'read'})
                if current['count'] != owned or current['items'] != expected_current:
                    print('Current clipboard retained; inspect private backup',directory,flush=True)
                else:
                    restored=f.board({'op':'write','expected':owned,'items':backup['items']})
                    check=f.board({'op':'read'})
                    if check['count']!=restored['count'] or check['items']!=backup['items']:
                        raise RuntimeError('restored clipboard did not match backup')
                    print('Original pasteboard restored and verified',flush=True)
            if complete:
                import shutil; shutil.rmtree(directory)
            else:
                print('Private evidence retained:',directory,flush=True)
        if failures:
            raise SystemExit('Standard file URLs missing: ' + ', '.join(failures))


if __name__ == '__main__':
    main()
