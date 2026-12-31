import fnmatch,os,pathlib,re,sys
ROOT=pathlib.Path(os.environ.get('GITHUB_WORKSPACE','.'))
said=''.join(p.read_text() for p in [ROOT/'.github/workflows/trial.yml',*sorted((ROOT/'.github').glob('*.py')),*sorted((ROOT/'.github/trial').glob('*'))] if p.is_file() and p.name!='filters.py')
missed=0
for task in re.finditer(r":(\w+):test\w+UnitTest((?:\s+--tests '[^']+')+)",said):
    module=task.group(1); tests=[]
    for p in (ROOT/'apps/android'/module/'src').glob('test*/**/*.kt'):
        body=p.read_text(); package=re.search(r'^package (\S+)',body,re.M)
        if '@Test' in body: tests+=[(package.group(1)+'.' if package else '')+c for c in re.findall(r'^(?:internal |private )?class (\w+)',body,re.M)]
    for one in re.findall(r"--tests '([^']+)'",task.group(2)):
        if not any(fnmatch.fnmatchcase(t,one) for t in tests): missed+=1; print(f'{one} names no test class of :{module}')
for crate,names in re.findall(r"cargo test[^\n'\"]*?-p (\w+)[^\n'\"]*?--test (\w+)",said):
    if not any(re.search(rf'^name = "{crate}"',p.read_text(),re.M) and (p.parent/'tests'/(names+'.rs')).exists() or (p.parent/'tests'/names/'main.rs').exists() for p in ROOT.glob('**/crates/*/Cargo.toml')): missed+=1; print(f'{names} is no test of {crate}')
sys.exit(f'{missed} filters find nothing' if missed else 0)
