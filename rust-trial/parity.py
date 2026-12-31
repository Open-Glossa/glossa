import json,sys
def load(f): return [json.loads(l.split('\t')[2]) for l in open(f) if not l.startswith('peak')]
a,b=load(sys.argv[1]),load(sys.argv[2])
for n,i in zip(['the','grace','faith hope','phrase','zarephathite','beleive','refs','items'],range(0,40,5)):
    k=lambda r:[h.get('passage_id',h.get('title')) for h in r.get('hits',r.get('items',[]))]
    x,y=k(a[i]),k(b[i]); print(n,'same order' if x==y else f'overlap {len(set(x)&set(y))}/{len(x)}')
