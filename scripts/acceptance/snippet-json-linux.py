#!/usr/bin/env python3
"""Disposable X11 snippet-transfer acceptance with a simulated portal response.

Run under dbus-run-session and Xvfb; requires cc, gio-2.0, xdotool and import.
Only the chooser response is simulated: launcher review/confirm/export are real.
"""
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time

PORTAL = r'''
#include <gio/gio.h>
#include <stdio.h>
#include <string.h>
static const char xml[] = "<node><interface name='org.freedesktop.portal.FileChooser'>"
"<method name='OpenFile'><arg type='s' direction='in'/><arg type='s' direction='in'/><arg type='a{sv}' direction='in'/><arg type='o' direction='out'/></method>"
"<method name='SaveFile'><arg type='s' direction='in'/><arg type='s' direction='in'/><arg type='a{sv}' direction='in'/><arg type='o' direction='out'/></method>"
"<property name='version' type='u' access='read'/></interface></node>";
typedef struct { GDBusConnection *conn; char *path; char *uri; } Response;
static gboolean respond(gpointer ptr) {
 Response *r=ptr; GVariantBuilder result, uris;
 g_variant_builder_init(&result,G_VARIANT_TYPE_VARDICT);
 g_variant_builder_init(&uris,G_VARIANT_TYPE("as"));
 g_variant_builder_add(&uris,"s",r->uri);
 g_variant_builder_add(&result,"{sv}","uris",g_variant_builder_end(&uris));
 g_dbus_connection_emit_signal(r->conn,NULL,r->path,"org.freedesktop.portal.Request","Response",g_variant_new("(u@a{sv})",0,g_variant_builder_end(&result)),NULL);
 g_object_unref(r->conn); g_free(r->path); g_free(r->uri); g_free(r); return G_SOURCE_REMOVE;
}
static void call(GDBusConnection *c,const gchar *sender,const gchar *path,const gchar *iface,const gchar *method,GVariant *params,GDBusMethodInvocation *inv,gpointer data) {
 const char *parent,*title,*token=NULL; GVariant *options;
 g_variant_get(params,"(&s&s@a{sv})",&parent,&title,&options);
 g_variant_lookup(options,"handle_token","&s",&token);
 if (!token) { g_dbus_method_invocation_return_dbus_error(inv,"org.freedesktop.portal.Error.Failed","missing token"); g_variant_unref(options); return; }
 gchar *safe=g_strdup(sender+1); for(char *p=safe;*p;p++) if(*p=='.') *p='_';
 gchar *request=g_strdup_printf("/org/freedesktop/portal/desktop/request/%s/%s",safe,token); g_free(safe);
 gchar *file=NULL; gsize len=0;
 if (!g_file_get_contents(g_getenv("XCAST_PORTAL_SELECTION"),&file,&len,NULL)) { g_dbus_method_invocation_return_dbus_error(inv,"org.freedesktop.portal.Error.Failed","missing fixture path"); g_free(request); g_variant_unref(options); return; }
 g_strchomp(file); gchar *uri=g_filename_to_uri(file,NULL,NULL); g_free(file);
 if(!uri) { g_dbus_method_invocation_return_dbus_error(inv,"org.freedesktop.portal.Error.Failed","invalid fixture path"); g_free(request); g_variant_unref(options); return; }
 Response *r=g_new0(Response,1); r->conn=g_object_ref(c); r->path=g_strdup(request); r->uri=uri;
 g_dbus_method_invocation_return_value(inv,g_variant_new("(o)",request));
 g_timeout_add(300,respond,r); g_free(request); g_variant_unref(options);
}
static GVariant *prop(GDBusConnection *c,const gchar *sender,const gchar *path,const gchar *iface,const gchar *name,GError **e,gpointer d) { return g_variant_new_uint32(3); }
static const GDBusInterfaceVTable vtable={call,prop,NULL};
static void acquired(GDBusConnection *c,const gchar *name,gpointer data) {
 GDBusNodeInfo *info=g_dbus_node_info_new_for_xml(xml,NULL);
 if(!g_dbus_connection_register_object(c,"/org/freedesktop/portal/desktop",info->interfaces[0],&vtable,NULL,NULL,NULL)) g_error("portal registration failed");
 g_file_set_contents(g_getenv("XCAST_PORTAL_READY"),"ready",-1,NULL);
}
int main(void) { guint owner=g_bus_own_name(G_BUS_TYPE_SESSION,"org.freedesktop.portal.Desktop",G_BUS_NAME_OWNER_FLAGS_NONE,acquired,NULL,NULL,NULL,NULL); GMainLoop *loop=g_main_loop_new(NULL,FALSE); g_main_loop_run(loop); g_bus_unown_name(owner); return 0; }
'''

binary = Path(sys.argv[1]).resolve()
evidence = Path(os.environ['XCAST_SNIPPET_JSON_EVIDENCE'])
evidence.mkdir(parents=True, exist_ok=True)

def run(*args):
    return subprocess.check_output(args, text=True).strip()

def wait(check, label, timeout=20):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if check(): return
        time.sleep(.1)
    raise AssertionError('Timed out: ' + label)

def key(value):
    run('xdotool', 'key', '--clearmodifiers', '--delay', '100', value)
    time.sleep(.5)

def search(value):
    key('ctrl+a')
    run('xdotool', 'type', '--clearmodifiers', '--delay', '10', value)
    time.sleep(.5)

with tempfile.TemporaryDirectory(prefix='xcast-snippet-json-linux-') as directory:
    root = Path(directory)
    profile = root / 'data'
    profile.mkdir()
    selected = root / 'selected-path'
    ready = root / 'portal-ready'
    source = root / 'portal.c'
    source.write_text(PORTAL)
    flags = run('pkg-config', '--cflags', '--libs', 'gio-2.0').split()
    subprocess.run(['cc', str(source), '-o', str(root / 'portal'), *flags], check=True)
    env = dict(os.environ, XCAST_DATA_DIR=str(profile), XCAST_LANGUAGE='en', XCAST_HOTKEY='ctrl+alt+k', XDG_DATA_HOME=str(root / 'xdg'), XCAST_PORTAL_SELECTION=str(selected), XCAST_PORTAL_READY=str(ready))
    fixture = [
        {'name': 'Unicode 雪', 'text': 'First line\nSecond line ❤️', 'keyword': ';same'},
        {'name': 'Duplicate keyword', 'text': 'Another body', 'keyword': ';same'},
    ]
    source_json = root / 'snippets.json'
    source_json.write_text(json.dumps(fixture, ensure_ascii=False))
    invalid = root / 'invalid.json'
    invalid.write_text('[{"name": "bad", "text": 42}]')
    output = root / 'export.json'
    portal = subprocess.Popen([str(root / 'portal')], env=env)
    process = None
    try:
        wait(ready.exists, 'simulated portal ready')
        with (evidence / 'linux-gui-launcher.log').open('w') as log:
            process = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=log)
            def find_window():
                result = subprocess.run(['xdotool', 'search', '--onlyvisible', '--pid', str(process.pid), '--name', 'XCast'], capture_output=True, text=True)
                if process.poll() is not None: raise RuntimeError('launcher exited')
                return result.stdout.splitlines()
            wait(find_window, 'launcher window')
            window = find_window()[0]
            run('xdotool', 'windowfocus', '--sync', window)
            time.sleep(1.5)
            def snapshot(name): run('import', '-window', window, str(evidence / ('linux-gui-' + name + '.png')))
            def rows():
                with sqlite3.connect(profile / 'xcast.sqlite') as db:
                    return db.execute("SELECT id,title,target FROM entries WHERE kind='snippet' ORDER BY title").fetchall()
            def choose(path, command):
                selected.write_text(str(path))
                search(command)
                key('Return')
                time.sleep(2)
            choose(source_json, 'Import Snippets')
            assert rows() == [], 'review modified database'
            snapshot('review')
            key('Escape')
            assert rows() == [], 'cancel modified database'
            snapshot('review-cancelled')
            choose(source_json, 'Import Snippets')
            snapshot('confirm-before')
            key('ctrl+Return')
            try:
                wait(lambda: len(rows()) == 2, 'confirmed import')
            except AssertionError:
                snapshot('confirm-failed')
                raise
            with sqlite3.connect(profile / 'xcast.sqlite') as db:
                active = db.execute('SELECT keyword FROM snippet_keywords').fetchall()
                deferred = db.execute('SELECT keyword FROM deferred_snippet_keywords').fetchall()
            assert active == [(';same',)], 'duplicate keyword must remain inactive'
            assert deferred == [(';same',)], 'inactive requested keyword must be retained'
            assert {r[1]: r[2] for r in rows()} == {item['name']:item['text'] for item in fixture}
            snapshot('imported')
            process.terminate()
            process.wait(timeout=10)
            process = subprocess.Popen([str(binary)], env=env, stdout=log, stderr=log)
            wait(find_window, 'launcher window after restart')
            window = find_window()[0]
            run('xdotool', 'windowfocus', '--sync', window)
            time.sleep(1.5)
            assert {r[1]: r[2] for r in rows()} == {item['name']:item['text'] for item in fixture}
            with sqlite3.connect(profile / 'xcast.sqlite') as db:
                assert db.execute('SELECT keyword FROM snippet_keywords').fetchall() == [(';same',)]
                assert db.execute('SELECT keyword FROM deferred_snippet_keywords').fetchall() == [(';same',)]
            search('Duplicate keyword')
            snapshot('search-imported')
            before = rows()
            choose(invalid, 'Import Snippets')
            assert rows() == before, 'invalid import modified database'
            snapshot('invalid')
            choose(output, 'Export Snippets')
            snapshot('disclosure')
            key('ctrl+Return')
            wait(output.exists, 'new export file')
            assert sorted(json.loads(output.read_text()), key=lambda item: item['name']) == sorted(fixture, key=lambda item: item['name'])
            assert rows() == before
            tagged_output = root / 'tagged-export.json'
            with sqlite3.connect(profile / 'xcast.sqlite') as db:
                db.execute('INSERT INTO content_tags(id,tags) VALUES(?,?)', (before[0][0], '["fixture-tag"]'))
            choose(tagged_output, 'Export Snippets')
            key('ctrl+Return')
            time.sleep(2)
            snapshot('tagged-export-error')
            assert not tagged_output.exists() and rows() == before, 'tagged export lost data or wrote a partial file'
            result = {'passed': True, 'binary_sha256': hashlib.sha256(binary.read_bytes()).hexdigest(), 'picker': 'simulated XDG portal response', 'review_cancel_without_writes': True, 'import_unicode_multiline_duplicate_keyword': True, 'invalid_no_writes': True, 'export_json_roundtrip': True, 'tagged_export_rejected_without_data_loss': True}
            (evidence / 'linux-gui-result.json').write_text(json.dumps(result, indent=2) + '\n')
            print(json.dumps(result), flush=True)
    finally:
        if process and process.poll() is None:
            process.terminate(); process.wait(timeout=10)
        portal.terminate(); portal.wait(timeout=10)
