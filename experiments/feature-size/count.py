"""Counts source lines of named items at one commit.
  python -I count.py outline <path> [<path>...]     items of a file with their code lines
  python -I count.py lists <list file>...           totals by class of a list file
A list line:  class | path | selector [; selector...] | note
selector: a name (fn, type, const, macro; Owner.name for a method; Owner. for all an owner's own lines),
or  a-b  for lines, or  name:a-b  for lines given within an item (absolute numbers).
A code line holds code after comments, docs and docstrings are taken out. Brackets alone are also told apart.
"""
import re,subprocess,sys,io,ast,tokenize
from pathlib import Path
HERE=Path(__file__).resolve().parent
# The main checkout, whose nvda submodule is filled where a worktree's is empty.
REPO=str(Path(subprocess.run(['git','-C',str(HERE),'rev-parse','--path-format=absolute','--git-common-dir'],capture_output=True,check=True,text=True).stdout.strip()).parent)
REV='3d022c166'
cache={}
def text(p):
    if p not in cache:
        if p.startswith('nvda/'):
            t=open(REPO+'/'+p,encoding='utf-8-sig').read()
        else:
            t=subprocess.run(['git','-C',REPO,'show',f'{REV}:{p}'],capture_output=True,check=True).stdout.decode('utf-8')
        cache[p]=t.replace('\r\n','\n')
    return cache[p]
def blank_c(t,rust):
    """Same text with comments blanked, and string bodies turned to x; doc lines returned."""
    o=list(t);i=0;n=len(t);docs=set();ln=1
    def wipe(a,b,c=' '):
        for k in range(a,b):
            if o[k]!='\n':o[k]=c
    while i<n:
        c=t[i]
        if t.startswith('//',i):
            j=t.find('\n',i);j=n if j<0 else j
            docs.add(t.count('\n',0,i)+1);wipe(i,j);i=j
        elif t.startswith('/*',i):
            j=t.find('*/',i);j=n if j<0 else j+2
            a=t.count('\n',0,i)+1
            docs.update(range(a,a+t.count('\n',i,j)+1));wipe(i,j);i=j
        elif rust and (m:=re.compile(r'b?r(#*)"').match(t,i)) and not (i and (t[i-1].isalnum() or t[i-1]=='_')):
            j=t.find('"'+m[1],m.end())+1+len(m[1]);wipe(i,j,'x');i=j
        elif c=='"':
            j=i+1
            while t[j]!='"': j+=2 if t[j]=='\\' else 1
            wipe(i,j+1,'x');i=j+1
        elif c=="'":
            m=re.compile(r"'(\\u\{[0-9a-fA-F]+\}|\\x..|\\.|[^\\'])'").match(t,i)
            if m: wipe(i,m.end(),'x');i=m.end()
            else:i+=1
        else:i+=1
    return ''.join(o).split('\n'),docs
def blank_py(t):
    lines=t.split('\n');docs=set();o=[list(l) for l in lines]
    for k in tokenize.generate_tokens(io.StringIO(t).readline):
        if k.type==tokenize.COMMENT:
            r,c=k.start;docs.add(r)
            for x in range(c,len(o[r-1])):o[r-1][x]=' '
    tree=ast.parse(t)
    for nd in ast.walk(tree):
        if isinstance(nd,ast.Expr) and isinstance(nd.value,ast.Constant) and isinstance(nd.value.value,str):
            for r in range(nd.lineno,nd.end_lineno+1):docs.add(r);o[r-1]=[]
    return [''.join(x) for x in o],docs
info={}
def load(p):
    if p in info:return info[p]
    t=text(p)
    b,d=(t.split('\n'),set()) if p.endswith('.ftl') else blank_py(t) if p.endswith('.py') else blank_c(t,p.endswith('.rs'))
    items=[]
    if p.endswith('.py'):
        def rec(nd,own):
            for c in getattr(nd,'body',[]):
                if isinstance(c,(ast.FunctionDef,ast.ClassDef)):
                    a=min([c.lineno]+[x.lineno for x in c.decorator_list])
                    items.append((own+c.name,a,c.end_lineno))
                    rec(c,own+c.name+'.' if isinstance(c,ast.ClassDef) else own)
                elif isinstance(c,(ast.Assign,ast.AnnAssign)):
                    g=c.targets[0] if isinstance(c,ast.Assign) else c.target
                    items.append((own+ast.unparse(g),c.lineno,c.end_lineno))
                elif isinstance(c,(ast.If,ast.Try)):rec(c,own)
        rec(ast.parse(t),'')
    elif p.endswith('.rs'):
        items=rs(b)
    info[p]=(b,d,items);return info[p]
START=re.compile(r'^(\s*)(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:const\s+(?=fn|unsafe))?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+x+\s+)?(fn|struct|enum|trait|impl|const|static|type|mod|macro_rules!|union)\b\s*(.*)$')
CALL=re.compile(r'^(\w+)!\s*[({\[]')
def rs(b):
    items=[];stack=[]
    i=0;n=len(b);owners=[] # (name,end)
    for i,l in enumerate(b):
        m=START.match(l);mc=CALL.match(l)
        if not m and not mc:continue
        # end
        dp=0;j=i;end=None;first=True;kind=m[2] if m else 'call'
        pos=l.index(m[2]) if m else 0
        while j<n and end is None:
            s=b[j][pos:] if j==i else b[j]
            for ch in s:
                if ch in '([{':dp+=1
                elif ch in ')]}':
                    dp-=1
                    if dp==0 and ch=='}' and kind not in('const','static','type'):end=j;break
                    if dp<0:end=j;break
                elif ch==';' and dp==0:end=j;break
            j+=1
        if end is None:end=n-1
        a=i
        while a>0 and (b[a-1].strip().startswith('#[') or (b[a-1].strip() in(')]','}]'))):
            if b[a-1].strip().startswith('#['):a-=1
            else:
                k=a-1
                while k>0 and not b[k].strip().startswith('#['):k-=1
                a=k
        while owners and owners[-1][1]<i:owners.pop()
        own=''.join(o[0]+'.' for o in owners if o[0])
        if kind=='impl':
            h=' '.join(x.strip() for x in b[i:end+1])[:400].split('{')[0]
            h=re.sub(r'^.*?impl\s*','',h)
            if h.startswith('<'):
                q=0
                for x,ch in enumerate(h):
                    q+=ch=='<';q-=ch=='>' and h[x-1]!='-'
                    if q==0:h=h[x+1:].strip();break
            h=h.split(' where ')[0]
            tr=None
            if ' for ' in h:tr,h=h.split(' for ',1)
            nm=re.sub(r"<.*|&|'\w+|mut ",'',h).strip().split('::')[-1]
            if tr:nm=re.sub(r'<.*','',tr).strip().split('::')[-1]+'@'+nm
            items.append((own+'impl '+nm,a+1,end+1));owners.append((nm,end))
        elif kind=='call':
            w=re.search(r'(?:struct|enum)\s+(\w+)',' '.join(b[i:min(n,i+12)]))
            items.append((mc[1]+'!'+(w[1] if w else ''),a+1,end+1))
        else:
            nm=re.match(r'(?:mut\s+)?(\w+)',m[3]);nm=nm[1] if nm else '?'
            items.append((own+nm,a+1,end+1))
            if kind in('mod','trait'):owners.append((nm if kind=='trait' else '',end))
            if kind=='fn':owners.append(('_in',end))
    return items
def lines_of(p,sel):
    b,d,items=load(p)
    m=re.fullmatch(r'(?:([^:]*):)?(\d+)-(\d+)',sel)
    if m:return range(int(m[2]),int(m[3])+1)
    hit=[x for x in items if x[0]==sel or x[0].endswith('.'+sel) or x[0].endswith('!'+sel)]
    exact=[x for x in hit if x[0]==sel]
    hit=exact or hit
    if len(hit)!=1:raise SystemExit(f'{p}: "{sel}" names {[(h[0],h[1]) for h in hit]}')
    a=hit[0][1]
    # docs directly above
    while a>1 and (a-1) in d and not b[a-2].strip():a-=1
    return range(a,hit[0][2]+1)
BR=re.compile(r'^[\s(){}\[\];,?]*$')
def cnt(p,ls):
    b,d,_=load(p)
    c=[l for l in ls if b[l-1].strip()]
    return len(c),sum(1 for l in c if BR.match(b[l-1])),sum(1 for l in ls if l in d and not b[l-1].strip())
if __name__=='__main__':
    if sys.argv[1]=='outline':
        for p in sys.argv[2:]:
            b,d,it=load(p);w=cnt(p,range(1,len(b)+1))
            print(f'{p} code {w[0]} brackets {w[1]} docs {w[2]}')
            for nm,a,e in it:
                if '_in.' in nm or (p.endswith('.py') and e-a<2 and nm.split('.')[-1][:1] in 'abcdefghijklmnopqrstuvwxyz' and not nm.split('.')[-1].startswith(('event_','_get'))):continue
                print(f'  {nm} {a}-{e} {cnt(p,range(a,e+1))[0]}')
    else:
        verb='-v' in sys.argv
        for f in sys.argv[2:]:
            if f=='-v':continue
            tot={};seen={};files={}
            for r in open(f,encoding='utf-8'):
                r=r.rstrip('\n')
                if not r.strip() or r.startswith('#'):
                    if verb and r:print(r)
                    continue
                cl,p,ss,*note=[x.strip() for x in r.split('|')]
                got=[]
                for s in ss.split(';'):
                    s=s.strip()
                    ls=[l for l in lines_of(p,s) if (p,l) not in seen]
                    for l in ls:seen[p,l]=cl
                    k=cnt(p,ls);got.append((s,k))
                    t=tot.setdefault(cl,[0,0,0])
                    for z in range(3):t[z]+=k[z]
                files.setdefault(cl,set()).add(p)
                if verb:print(f'{cl} | {p} | '+'; '.join(f'{s} {k[0]}' for s,k in got)+(' | '+note[0] if note else ''))
            print(f)
            for cl in sorted(tot):print(f'  {cl}: code {tot[cl][0]}, of them brackets only {tot[cl][1]}, docs {tot[cl][2]}, files {len(files[cl])}')
