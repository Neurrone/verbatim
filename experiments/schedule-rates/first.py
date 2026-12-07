import json,glob,os,sys,re
import os
D=os.path.join(os.environ['SESSION'],'subagents','')  # the session's transcript folder
for p in sorted(glob.glob(D+'*.jsonl')):
    for line in open(p,encoding='utf-8'):
        d=json.loads(line)
        if d.get('type')=='user':
            c=d['message']['content']
            if isinstance(c,list): c=' '.join(x.get('text','') for x in c if isinstance(x,dict))
            m=re.search(r'## The task and its end condition(.{0,500})',c,re.S)
            print(os.path.basename(p)[:20],'|',(m.group(1) if m else c[150:650]).replace('\n',' ')[:500]);print()
            break
