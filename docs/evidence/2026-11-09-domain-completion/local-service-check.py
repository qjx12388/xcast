from pathlib import Path
import importlib.util, json, os, shutil, subprocess, tempfile, uuid
ROOT=Path('/Users/corrin/codexProjects/xcast')
os.chdir(ROOT)
OUT=ROOT/'docs/evidence/2026-11-09-domain-completion'
module_spec=importlib.util.spec_from_file_location('registry', ROOT/'scripts/acceptance/store-registry.py')
m=importlib.util.module_from_spec(module_spec);module_spec.loader.exec_module(m)
base='http://127.0.0.1:8787'
def run(*args, data=None):
    p=subprocess.run(args,input=data,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True)
    return p.stdout

def sql(statement, db='xcast'):
    return run('docker','compose','exec','-T','postgres','psql','-v','ON_ERROR_STOP=1','-U','xcast','-d',db,'-Atc',statement).decode().strip()

unique=uuid.uuid4().hex
email='acceptance-'+unique+'@example.invalid'
restore='xcast_restore_'+unique
account=team=None
created_restore=False
results={}
key=run('docker','compose','exec','-T','server','xcast-server','store-public-key').decode().strip()
try:
    result=run('docker','compose','exec','-T','server','xcast-server','provision',email).decode()
    account=str(uuid.UUID(result.split('Account: ')[1].splitlines()[0]))
    token=result.split('Token (shown once): ')[1].strip()
    assert m.json_request(base,'/v1/account',token)[1]['id']==account
    results['authenticatedAccount']=True
    status, row=m.json_request(base,'/v1/teams',token,'POST',{'name':'Local Docker acceptance '+unique})
    assert status==201
    team=str(uuid.UUID(row['id']))
    path=f'/v1/teams/{team}/shared'
    entry={'id':'link:acceptance','kind':'quicklink','title':'Docker persistence fixture','subtitle':'Owned acceptance only','target':'https://example.invalid'}
    status, shared=m.json_request(base,path,token,'POST',entry)
    assert status==201
    assert m.json_request(base,path)[0]==401
    assert m.json_request(base,path+'/'+shared['id'],token)[1]==shared['entry']
    results['sharingAndUnauthenticatedRejection']=True
    # Real desktop sync across two isolated local data directories.
    with tempfile.TemporaryDirectory(prefix='xc-local-',dir='/tmp') as tmp:
        env={**os.environ,'XCAST_SYNC_URL':base,'XCAST_SYNC_TOKEN':token,
             'XCAST_SAAS_KEYCHAIN_SERVICE':'dev.xcast.acceptance.'+unique}
        desktop=str(ROOT/'target/debug/bundle/XCast.app/Contents/MacOS/xcast-desktop')
        for name in ['first','second']:
            e={**env,'XCAST_DATA_DIR':str(Path(tmp)/name)}
            if name=='first':
                p=subprocess.run([desktop,'add-snippet','Docker sync fixture','Owned roundtrip'],env=e,capture_output=True,text=True)
                assert p.returncode==0, p.stderr
            subprocess.run([desktop,'sync'],env=e,check=True,capture_output=True)
            entries=json.loads(subprocess.check_output([desktop,'list'],env=e))
            assert any(x['title']=='Docker sync fixture' and x['target']=='Owned roundtrip' for x in entries)
        results['twoDesktopSyncRoundtrip']=True
        e={**env,'XCAST_DATA_DIR':str(Path(tmp)/'registry'),'XCAST_STORE_URL':base,'XCAST_STORE_PUBLIC_KEY':key}
        # The existing CLI verifies the actual signed catalog bytes against the public key.
        p=subprocess.run([desktop,'extension-store','search',''],env=e,capture_output=True,text=True)
        assert p.returncode==0,p.stderr
        results['desktopSignedCatalogVerification']=True
    # Restart only this Compose project's two services and check retained records/key.
    run('docker','compose','restart','postgres','server')
    run('docker','compose','up','-d','--wait')
    assert m.json_request(base,path+'/'+shared['id'],token)[1]==shared['entry']
    assert run('docker','compose','exec','-T','server','xcast-server','store-public-key').decode().strip()==key
    results['databaseAndSigningKeySurviveRestart']=True
    dump=run('docker','compose','exec','-T','postgres','pg_dump','-U','xcast','-d','xcast','-Fc')
    run('docker','compose','exec','-T','postgres','createdb','-U','xcast',restore)
    created_restore=True
    run('docker','compose','exec','-T','postgres','pg_restore','--exit-on-error','--no-owner','-U','xcast','-d',restore,data=dump)
    assert sql(f"SELECT entry->>'title' FROM shared_items WHERE id='{uuid.UUID(shared['id'])}'",restore)==entry['title']
    assert sql('SELECT count(*) FROM _sqlx_migrations WHERE success',restore)=='4'
    results['backupRestoreIntoSeparateDatabase']=True
finally:
    if created_restore:
        run('docker','compose','exec','-T','postgres','dropdb','-U','xcast',restore)
    if team:
        sql(f"DELETE FROM teams WHERE id='{team}'")
    if account:
        sql(f"DELETE FROM accounts WHERE id='{account}'")
    assert sql(f"SELECT count(*) FROM accounts WHERE email='{email}'")=='0'
    results['ownedFixtureCleanup']=True

# Leave an initial private backup of the clean persistent deployment and the stable seed.
backups=ROOT/'secrets/backups';backups.mkdir(mode=0o700,exist_ok=True)
dump_path=backups/('initial-'+unique+'.dump')
fd=os.open(dump_path,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
with os.fdopen(fd,'wb') as f:
    f.write(run('docker','compose','exec','-T','postgres','pg_dump','-U','xcast','-d','xcast','-Fc'))
seed_path=backups/('initial-'+unique+'-store-signing-key.hex')
fd=os.open(seed_path,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
with os.fdopen(fd,'wb') as f:f.write((ROOT/'secrets/store-signing-key.hex').read_bytes())
results['initialPrivateBackup']=True
results['publicKey']=key
results['api']=base
results['postgres']='127.0.0.1:5432'
results['volume']='xcast_postgres_data'
results['credentialsArchived']=False
results['persistentAccountsCreated']=False
results['backupPath']=str(dump_path.relative_to(ROOT))
(OUT/'local-service-result.json').write_text(json.dumps(results,indent=2)+'\n')
print(json.dumps(results,indent=2))
