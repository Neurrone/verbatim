import os
import json
from datetime import datetime
def P(t): return datetime.fromisoformat(t.replace('Z','+00:00'))
ts=[];users=[]
for line in open(os.environ['SESSION']+'.jsonl',encoding='utf-8'):
    try:d=json.loads(line)
    except: continue
    t=d.get('timestamp')
    if not t: continue
    ts.append(P(t))
    if d.get('type')=='user':
        c=d['message']['content']
        if isinstance(c,str) and not c.startswith('<'): users.append((t[5:16],c[:150].replace('\n',' ')))
ts.sort()
print(ts[0],ts[-1],len(ts))
act=sum((b-a).total_seconds() for a,b in zip(ts,ts[1:]) if (b-a).total_seconds()<300)/60
print('main active',round(act))
for u in users: print(u)
