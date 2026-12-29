# use.py SECONDS NAME=PID...: CPU (percent of a core) and memory (PSS, MB) of these processes. NAME=PID+ counts everything it started too
import os,sys,time,subprocess
T=os.sysconf('SC_CLK_TCK');groups=[g.split('=') for g in sys.argv[2:]]
def scan():
    r={};up={};used={}
    for p in filter(str.isdigit,os.listdir('/proc')):
        try: f=open(f'/proc/{p}/stat').read().rsplit(')',1)[1].split()
        except Exception: continue
        up[p]=f[1];used[p]=int(f[11])+int(f[12])
    for p in used:
        for i,(_,w) in enumerate(groups):
            q=p
            if w.endswith('+'):
                while q in up and q!=w[:-1]: q=up[q]
            if q==w.rstrip('+'): r[p]=(i,used[p])
    return r
def gpu():
    try:
        r=subprocess.run(['nvidia-smi','--query-gpu=utilization.gpu,utilization.encoder,utilization.decoder,memory.used','--format=csv,noheader,nounits'],capture_output=True,text=True,timeout=3)
        return [int(x) if x.strip().isdigit() else 0 for x in r.stdout.split(',')] if r.returncode==0 else None
    except Exception: return None
a=scan();t=time.time();end=t+float(sys.argv[1]);g=[]
while gpu() and time.time()<end-1: g.append(gpu());time.sleep(.5)
time.sleep(max(0,end-time.time()));b=scan();d=time.time()-t;out=[]
for i,names in enumerate(groups):
    c=m=0
    for p,(k,x) in b.items():
        if k!=i: continue
        c+=x-a.get(p,(i,x))[1]
        try: m+=int(next(l for l in open(f'/proc/{p}/smaps_rollup') if l.startswith('Pss:')).split()[1])
        except Exception: # not allowed to look closer: what it doesn't share
            try: f=open(f'/proc/{p}/statm').read().split();m+=(int(f[1])-int(f[2]))*4
            except Exception: pass
    out.append(f"{names[0]} {c/T/d*100:.0f}% {m//1024}MB")
g=[x for x in g if x]
print(', '.join(out)+(' | gpu %d%% enc %d%% dec %d%% vram %dMB'%tuple(sum(x)/len(g) for x in zip(*g)) if g else ''))
