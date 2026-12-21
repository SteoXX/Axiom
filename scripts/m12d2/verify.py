import os,subprocess,tempfile,time
from pathlib import Path
assert os.environ['CARGO_NET_OFFLINE']=='true'
with tempfile.TemporaryDirectory(prefix="axd-",dir="/tmp") as tmp:
    env={k:v for k,v in os.environ.items() if not k.startswith(('AXIOM_', 'CODEX_', 'T3CODE_', 'DBUS_', 'DISPLAY'))}
    env.update(SQLITE_TMPDIR=tmp,TMPDIR=tmp,TEMP=tmp,TMP=tmp,HOME=tmp,XDG_CONFIG_HOME=tmp+'/cfg',XDG_CACHE_HOME=tmp+'/cache',XDG_DATA_HOME=tmp+'/data',XDG_STATE_HOME=tmp+'/state',XDG_RUNTIME_DIR=tmp)
    for command in ('cargo fmt --all -- --check','cargo clippy --workspace --all-targets --locked -- -D warnings','cargo test --workspace --locked','cargo build --workspace --locked','python3 scripts/check_docs.py'):
        then=time.monotonic()
        result=subprocess.run(command.split(),env=env,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
        print(command,result.returncode,round(time.monotonic()-then,2),flush=True)
        if result.returncode:
            print(result.stdout[-24000:].decode(errors='replace'))
            raise SystemExit(1)
        if command.startswith('cargo test'):
            import re
            print('Passed',sum(map(int,re.findall(rb'test result: ok. (\d+) passed',result.stdout))),flush=True)
