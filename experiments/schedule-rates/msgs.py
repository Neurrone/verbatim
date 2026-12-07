import json,sys
import os
D=os.path.join(os.environ['SESSION'],'subagents','')  # the session's transcript folder
import glob
p=glob.glob(D+sys.argv[1]+'*.jsonl')[0]
for line in open(p,encoding='utf-8'):
    d=json.loads(line)
    if d.get('type')=='user':
        c=d['message']['content']
        if isinstance(c,list):
            if any(isinstance(x,dict) and x.get('type')=='tool_result' for x in c): continue
            c=' '.join(x.get('text','') for x in c if isinstance(x,dict))
        print(d['timestamp'][5:19],'|',c[:300].replace('\n',' '));print()
