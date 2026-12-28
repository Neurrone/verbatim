import json,re
exec(open("seg.py").read().split("if __name__")[0])
def st(a,lo=None,hi=None):
    ev=load(a)
    if lo: ev=[e for e in ev if e[0]>=P(lo)]
    if hi: ev=[e for e in ev if e[0]<P(hi)]
    act=0; wb=0; wd=0; idle=0; last=None
    for i in range(1,len(ev)):
        g=(ev[i][0]-ev[i-1][0]).total_seconds()
        d=ev[i-1][1]; c=d.get('message',{}).get('content')
        if d.get('type')=='assistant' and isinstance(c,list):
            for x in c:
                if isinstance(x,dict) and x.get('type')=='tool_use': last=json.dumps(x.get('input'))
        if g<300: act+=g; continue
        if last and '"message"' in last[:12]: idle+=g
        elif last and re.search(r'wait_runs|e2e|desktop|matrix.*ignored|--ignored|record',last): wd+=g
        else: wb+=g
    sp=(ev[-1][0]-ev[0][0]).total_seconds() if ev else 0
    return [act/60,wb/60,wd/60,idle/60,sp/60,ev[0][0] if ev else None,ev[-1][0] if ev else None]
S='2026-12-06T'; T='2026-12-07T'
pieces={
 'Kept-crate checks':[('agent-a807',),('agent-ade6',)],
 'Shells design+review':[('agent-ae1e',),('agent-a82e',),('agent-a93c',)],
 'Shells steps 1-5 build':[('agent-a98',None,S+'20:13:00Z')],
 'Shells review+fixes+landing':[('agent-a081',),('agent-a98',S+'20:13:00Z',S+'22:31:00Z')],
 'Tooling: audit, matrix file, capture plugin, experiment, recordings':[('agent-a6fa',),('agent-afc7',),('agent-aeb2',)],
 'Tooling: parity, markers, temp folders, mockapp fixture':[('agent-afb6',),('agent-a913',)],
 'Light recorder: study, design, review':[('agent-aa4e',),('agent-adfd',),('agent-a99b',)],
 'Light recorder: build, recordings, experiment, review, fixes':[('agent-a9b9',),('agent-ad8c',)],
 'Light recorder: rulings, held-step amendment and measurement':[('agent-ad47',),('agent-a2ac',)],
 'Provider-fact fix':[('agent-aab6',),('agent-a347',),('agent-a98',S+'22:31:00Z',None)],
}
tot=[0]*4
out=[]
for k,v in pieces.items():
    s=[0]*5; lo=None; hi=None
    for t in v:
        r=st(*t)
        for i in range(5): s[i]+=r[i]
        lo=min(lo,r[5]) if lo else r[5]; hi=max(hi,r[6]) if hi else r[6]
    span=(hi-lo).total_seconds()/60
    for i in range(4): tot[i]+=s[i]
    out.append((k,round(s[0]),round(s[1]),round(s[2]),round(s[3]),round(span),lo.strftime('%H:%M'),hi.strftime('%H:%M')))
    print(out[-1])
print('total act,wait_build,wait_desktop,idle_handed_back',[round(x) for x in tot])
print('--- old unit: sum of agent spans')
for k,v in pieces.items():
    s=0
    for t in v: s+=st(*t)[4]
    print(k, round(s))
