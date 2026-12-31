# wild_told.py: reads what a wild run tells, gives every id the number of its first sight, and tells a digest of each line
import sys,re,hashlib,collections
ids={}; kinds=collections.Counter(); whole=hashlib.sha256(); out=open(sys.argv[1],'w'); ends=collections.Counter(); act=''
for l in sys.stdin:
    if not re.match(r'(ACT|END|OPEN|LOG|RECEIPT|MET) ',l) and 'test result' not in l and 'panicked' not in l: continue
    l=re.sub(r'"([0-9A-Za-z]{16})"',lambda m:'"#%d"'%ids.setdefault(m[1],len(ids)),l)
    kind=l.split(' ')[0]
    if kind=='ACT': act=re.sub(r'\(WorkoutId[^)]*\)+, ','',l[4:40]); 
    if kind=='END': ends[re.sub(r'["#0-9]+','_',l.strip())[:70]]+=1
    whole.update(l.encode()); out.write((l[:400] if kind in('ACT','END') else kind+' '+hashlib.sha256(l.encode()).hexdigest()[:16]+f' {len(l)}\n')); 
    if not l.endswith('\n'): out.write('\n')
print('digest',whole.hexdigest()[:24],'ids',len(ids))
for k,n in ends.most_common(): print(n,k)
