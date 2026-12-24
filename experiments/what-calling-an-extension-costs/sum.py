import csv,math
R=[]
for r in (1,2):
    d={}
    for row in csv.reader(open(f'results{r}.csv')):
        v=sorted(map(float,row[4:])); n=len(v); q=lambda p:v[math.ceil(n*p/100)-1]
        d[tuple(row[:3])]=(row[3],n,q(50),q(90),v[-1])
    R.append(d)
for k in R[0]:
    print(' | '.join(k),'|','  /  '.join(f"{x[1]}: {x[2]:.4f} {x[3]:.4f} {x[4]:.4f} first {x[0] or '-'}" for x in (R[0][k],R[1][k])))
