import json,glob,os,sys
from datetime import datetime,timedelta
def P(t): return datetime.fromisoformat(t.replace('Z','+00:00'))
B=os.path.join(os.path.dirname(os.environ['SESSION']),'')  # every session's transcripts
H=float(sys.argv[1])  # the hours the days are counted in are ahead of UTC
mins={}  # minute buckets, in local time, where any transcript (main or subagent) has an event
for p in glob.glob(B+'*.jsonl')+glob.glob(B+'*/subagents/*.jsonl'):
    if os.path.getmtime(p)<datetime(2026,12,1).timestamp(): continue
    for line in open(p,encoding='utf-8',errors='ignore'):
        i=line.find('"timestamp":"')
        if i<0: continue
        t=line[i+13:i+37]
        try: d=P(t.split('"')[0])+timedelta(hours=H)
        except: continue
        if d<datetime(2026,12,1,tzinfo=d.tzinfo): continue
        mins.setdefault(d.strftime('%m-%d'),set()).add(d.strftime('%H:%M'))
for k in sorted(mins):
    # busy hours: count 10-minute buckets with any event
    b=len({m[:4] for m in mins[k]})
    print(k,'minutes with events',len(mins[k]),'10-min buckets',b,'=> hours ~',round(b/6,1))
