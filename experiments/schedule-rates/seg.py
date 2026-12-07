import json,glob,re
from datetime import datetime,timezone
import os
D=os.path.join(os.environ['SESSION'],'subagents','')  # the session's transcript folder
def P(t): return datetime.fromisoformat(t.replace('Z','+00:00'))
def load(a):
    p=glob.glob(D+a+'*.jsonl')[0]; ev=[]
    for line in open(p,encoding='utf-8'):
        d=json.loads(line); t=d.get('timestamp')
        if not t: continue
        ev.append((P(t),d))
    ev.sort(key=lambda x:x[0]); return ev
def text(d):
    c=d.get('message',{}).get('content')
    if isinstance(c,str): return c
    if isinstance(c,list): return ' '.join(str(x.get('text',x.get('content','')))[:400] for x in c if isinstance(x,dict))
    return ''
def stats(a,lo=None,hi=None):
    ev=load(a)
    if lo: ev=[e for e in ev if e[0]>=P(lo)]
    if hi: ev=[e for e in ev if e[0]<P(hi)]
    if not ev: return None
    ts=[e[0] for e in ev]
    act=0;gaps=[]
    for i in range(1,len(ev)):
        g=(ev[i][0]-ev[i-1][0]).total_seconds()
        if g<300: act+=g
        else: gaps.append((g,ev[i][1]))
    # foreground cargo time: tool_use id -> start; result -> end
    starts={};cargo=0;desk=0
    for t,d in ev:
        c=d.get('message',{}).get('content')
        if d.get('type')=='assistant' and isinstance(c,list):
            for x in c:
                if isinstance(x,dict) and x.get('type')=='tool_use':
                    cmd=json.dumps(x.get('input',{}))
                    starts[x['id']]=(t,cmd)
        if d.get('type')=='user' and isinstance(c,list):
            for x in c:
                if isinstance(x,dict) and x.get('type')=='tool_result' and x.get('tool_use_id') in starts:
                    s,cmd=starts[x['tool_use_id']]; dur=(t-s).total_seconds()
                    if re.search(r'cargo|xtask',cmd) and dur<3600: cargo+=dur
    # classify gaps by what ended them
    gw={'task-notification':0,'coordinator':0,'other':0}
    for g,d in gaps:
        s=text(d)
        if 'task-notification' in s or 'background' in s.lower(): gw['task-notification']+=g
        elif 'coordinator' in s or 'sent a message' in s: gw['coordinator']+=g
        else: gw['other']+=g
    return dict(span=round((ts[-1]-ts[0]).total_seconds()/60),act=round(act/60),fg_cargo=round(cargo/60),wait_bg=round(gw['task-notification']/60),wait_msg=round(gw['coordinator']/60),wait_other=round(gw['other']/60),start=ts[0].strftime('%H:%M'),end=ts[-1].strftime('%H:%M'))
if __name__=='__main__':
    import sys
    for a in sys.argv[1:]: print(a,stats(a))
