import sys,json
exec(open("seg.py").read().split("if __name__")[0])
ev=load(sys.argv[1])
def prev_cmd(i):
    for j in range(i-1,max(0,i-6),-1):
        d=ev[j][1];c=d.get('message',{}).get('content')
        if d.get('type')=='assistant' and isinstance(c,list):
            for x in c:
                if isinstance(x,dict) and x.get('type')=='tool_use': return json.dumps(x.get('input'))[:110]
    return ''
for i in range(1,len(ev)):
    g=(ev[i][0]-ev[i-1][0]).total_seconds()
    if g>=300: print(ev[i-1][0].strftime('%H:%M'),round(g/60),'| before:',prev_cmd(i),'| ends:',text(ev[i][1])[:110].replace('\n',' '))
