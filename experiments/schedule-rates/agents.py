import json,glob,os,sys
from datetime import datetime
import os
D=os.path.join(os.environ['SESSION'],'subagents','')  # the session's transcript folder
def P(t): return datetime.fromisoformat(t.replace('Z','+00:00'))
rows=[]
for p in glob.glob(D+'*.jsonl'):
    first=None;ts=[];out=set();outtok=0;desc=None
    for line in open(p,encoding='utf-8'):
        try: d=json.loads(line)
        except: continue
        t=d.get('timestamp')
        if t: ts.append(P(t))
        if d.get('type')=='user' and first is None:
            c=d.get('message',{}).get('content')
            if isinstance(c,list): c=' '.join(x.get('text','') for x in c if isinstance(x,dict))
            first=c
        if d.get('type')=='assistant':
            m=d.get('message',{}); mid=m.get('id')
            if mid not in out:
                out.add(mid); outtok+=(m.get('usage') or {}).get('output_tokens',0)
    if not ts: continue
    ts.sort()
    # active: sum of gaps <5 min
    act=sum(min((b-a).total_seconds(),300) for a,b in zip(ts,ts[1:]) if (b-a).total_seconds()<300)/60
    idle=sum((b-a).total_seconds() for a,b in zip(ts,ts[1:]) if (b-a).total_seconds()>=300)/60
    rows.append(dict(id=os.path.basename(p)[:20],start=ts[0].isoformat()[5:16],end=ts[-1].isoformat()[5:16],span=round((ts[-1]-ts[0]).total_seconds()/60),act=round(act),idle=round(idle),out=outtok//1000,first=(first or '')[:160].replace('\n',' ')))
rows.sort(key=lambda r:r['start'])
json.dump(rows,open(sys.argv[1],'w',encoding='utf-8'),ensure_ascii=False)
for i,r in enumerate(rows): print(i,r['id'],r['start'],r['end'],r['span'],r['act'],r['idle'],r['out'],'|',r['first'])
