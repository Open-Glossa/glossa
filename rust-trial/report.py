import json,statistics,sys
def load(f):
    out=[];peak=None
    for l in open(f):
        p=l.rstrip('\n').split('\t')
        if p[0]=='peak': peak=int(p[1])/1024
        else: out.append((p[0],float(p[1]),json.loads(p[2])))
    return out,peak
names=['the','grace','faith hope','phrase','zarephathite','beleive']
for impl in ['gobench','gotuned','gocsq','rust']:
    a,pa=load(impl+'.add'); i,pi=load(impl+'.index'); s,ps=load(impl+'.search')
    st=i[1][2]
    print(impl,'add %.1fs added=%s peak %.0f'%(a[0][1]/1000,a[0][2]['added'],pa),'| index %.0fs passages=%d failed=%d peak %.0f MB'%(i[0][1]/1000,sum(x['passages'] for x in st),sum(x['failed'] for x in st),pi),'| search peak %.0f'%ps, '|',open(impl+'.size').read().replace('\n',' '))
    k=0
    for n in names+['refs','items']:
        g=s[k:k+5];k+=5
        r=g[0][2]; cnt=len(r.get('hits',r.get('items',[])))
        print('   %-13s median %7.1f ms  first %7.1f  hits %d %s'%(n,statistics.median(x[1] for x in g),g[0][1],cnt,r.get('error','')))
