"""Lines now in the tree that a feature's commits wrote: those no list holds, by item, and the tests'."""
import importlib.util,subprocess,re
from pathlib import Path
HERE=Path(__file__).resolve().parent
sp=importlib.util.spec_from_file_location('c',HERE/'count.py');c=importlib.util.module_from_spec(sp);sp.loader.exec_module(c)
def git(*a):return subprocess.run(['git','-C',c.REPO,*a],capture_output=True,check=True).stdout.decode('utf-8','replace')
F={'1':'f211873dd','2':'86c8268bd d8e6ab266 8e8a461f5 8c537dcd5 0cfc5f197 8f29460c7 1117631f7 7c612e032','3':'c29aad53c 6afd4f41c 85c6530ab 8cd521331'}
T=re.compile(r'(^|/)tests?(/|\.rs)|_tests?(/|\.rs)|verbatim-api-matrix|mockapp|scripted|fixtures|verbatim-e2e|/examples/')
for k,cs in F.items():
    cs=cs.split();held=set()
    for r in open(HERE/f'v{k}.txt',encoding='utf-8'):
        if r[0]=='#' or not r.strip():continue
        f=[x.strip() for x in r.split('|')]
        for s in f[2].split(';'):held|={(f[1],l) for l in c.lines_of(f[1],s.strip())}
    files=sorted({x for h in cs for x in git('show','--name-only','--format=',h,'--','crates').split() if x.endswith('.rs')})
    tests=0;tf=set();miss={}
    for p in files:
        try:bl=git('blame','-s','--abbrev=8',c.REV,'--',p)
        except subprocess.CalledProcessError:continue
        b,d,items=c.load(p);test=bool(T.search(p))
        tm=[(a,e) for n,a,e in items if n=='tests' and e-a>2]
        for n,l in enumerate(bl.split('\n'),1):
            if not any(l.startswith(h[:8]) for h in cs) or n>len(b) or not b[n-1].strip():continue
            if test or any(a<=n<=e for a,e in tm):tests+=1;tf.add(p);continue
            if (p,n) in held or b[n-1].lstrip().startswith(('use ','pub use')):continue
            own=[x for x in items if x[1]<=n<=x[2]]
            nm=min(own,key=lambda x:x[2]-x[1])[0] if own else '-'
            miss.setdefault((p,nm),[]).append(n)
    print('feature',k,'test lines written by its commits and still there',tests,'in',len(tf),'files; uncounted product lines',sum(map(len,miss.values())))
    for (p,nm),v in miss.items():print('  ',p.replace('crates/',''),nm,len(v),v[0])
