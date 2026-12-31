import glob,os,re,resource,shutil,subprocess,sys
W=os.environ['GITHUB_WORKSPACE']+'/'
GB=1<<30
MISTAKES=[
('the proposals do not come first','apps/android/gym/src/main/kotlin/works/windmill/gym/coach/GymPart.kt',
 'return proposals +\n                listOfNotNull(GoneProposals(gone).takeIf { gone > 0 }, Routines(routines).takeIf { routines.isNotEmpty() }) +\n                others',
 'return others +\n                proposals +\n                listOfNotNull(GoneProposals(gone).takeIf { gone > 0 }, Routines(routines).takeIf { routines.isNotEmpty() })',
 ":gym:testDebugUnitTest --tests '*CoachTest'"),
('the line stays held after its turn','apps/android/app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt',
 '                    carry(turn, shown)\n                } finally {\n                    line.value = Line.Free\n                }',
 '                    carry(turn, shown)\n                } finally {\n                    shown.placed.complete(Unit)\n                }',
 ":app:testProbeUnitTest --tests '*CoachTurnsTest'"),
]
def held():
    resource.setrlimit(resource.RLIMIT_AS,(32*GB,32*GB)); resource.setrlimit(resource.RLIMIT_FSIZE,(2*GB,2*GB))
def check(tasks):
    for q in glob.glob(W+'apps/android/*/build/test-results'): shutil.rmtree(q,ignore_errors=True)
    r=subprocess.run('timeout -k 10 1200 ./gradlew -q '+tasks+' --fail-fast',shell=True,cwd=W+'apps/android',capture_output=True,text=True,errors='replace',preexec_fn=held)
    out=r.stdout+r.stderr
    said=''.join(open(q).read() for q in glob.glob(W+'apps/android/*/build/test-results/**/*.xml',recursive=True))
    failed=re.findall(r'<testcase name="([^"]+)"[^>]*>\s*<failure',said)
    if failed: return 'KILLED',failed[:3]
    if r.returncode==0: return 'SURVIVED',said.count('<testcase')
    return 'ENDED %d'%r.returncode,re.findall(r'^e: .*',out,re.M)[:2],out[-300:]
if 'CHECK' in os.environ: sys.exit(any(print(open(W+f).read().count(a),n) or open(W+f).read().count(a)!=1 for n,f,a,_,_ in MISTAKES))
for name,file,anchor,wrong,tasks in MISTAKES:
    p=W+file; s=open(p).read()
    print('CONTROL',*check(tasks),flush=True)
    if s.count(anchor)!=1: print('NO PLACE',s.count(anchor),name,flush=True); continue
    open(p,'w').write(s.replace(anchor,wrong))
    try: print(*check(tasks),'|',name,flush=True)
    finally: open(p,'w').write(s)
