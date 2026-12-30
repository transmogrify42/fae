# use.py SECONDS [CONTAINER ID]: CPU (percent of a core) and memory (PSS, MB) of the program that shows the virtual desktop, in the
# container, and of its viewer beside it. Leaves out the desktop's own programs. Also the load of an NVIDIA GPU, for both together.
import collections, os, subprocess, sys, time
seconds, container = float(sys.argv[1]), sys.argv[2]
tick = os.sysconf('SC_CLK_TCK')
SERVERS = ('fae', 'selkies', 'Xwayland', 'Xvfb', 'Xkasm', 'Xtiger')
VIEWERS = ('chrome', 'fae', 'cat', 'xtigervnc')
def scan():
    found, parents, others = {}, {}, {}
    for p in filter(str.isdigit, os.listdir('/proc')):
        try:
            stat = open(f'/proc/{p}/stat').read()
            name = stat[stat.index('(') + 1:stat.rindex(')')]
            f = stat[stat.rindex(')') + 2:].split()
            used = int(f[11]) + int(f[12])
            parents[p] = f[1]
            if container in open(f'/proc/{p}/cgroup').read():
                if name.startswith(SERVERS): found[p] = ('server', used)
            else: others[p] = (name, used)
        except (OSError, ValueError): continue
    def is_ours(p):
        try:
            # Newer versions of Chrome overwrite their variables, but view.sh gives them a folder of their own.
            if b'viewer-profile.' in open(f'/proc/{p}/cmdline', 'rb').read(): return True
            return b'\0FAE_COMPARE=1\0' in b'\0' + open(f'/proc/{p}/environ', 'rb').read()
        except OSError: return False
    # Chrome hides the variables of its parts, but not those of the program that started them.
    ours = {p for p, (name, _) in others.items() if name.startswith(VIEWERS) and is_ours(p)}
    for p, (_, used) in others.items():
        q = p
        while q in parents and q not in ours: q = parents[q]
        if q in ours: found[p] = ('viewer', used)
    return found
def gpu():
    try:
        r = subprocess.run(['nvidia-smi', '--query-gpu=utilization.gpu,utilization.encoder,utilization.decoder,memory.used',
            '--format=csv,noheader,nounits'], capture_output=True, text=True, timeout=3)
        return [int(x) if x.strip().isdigit() else 0 for x in r.stdout.split(',')] if r.returncode == 0 else None
    except (OSError, subprocess.TimeoutExpired): return None
def memory(p):
    try: return int(next(l for l in open(f'/proc/{p}/smaps_rollup') if l.startswith('Pss:')).split()[1])
    except (OSError, StopIteration): pass
    try: # Not allowed to look closer, so only what it doesn't share.
        f = open(f'/proc/{p}/statm').read().split()
        return (int(f[1]) - int(f[2])) * 4
    except OSError: return 0
before, start, loads = scan(), time.time(), []
while time.time() < start + seconds - 1 and (g := gpu()):
    loads.append(g); time.sleep(.5)
time.sleep(max(0, start + seconds - time.time()))
after, took = scan(), time.time() - start
cpu, kept = collections.Counter(), collections.Counter()
for p, (side, used) in after.items():
    cpu[side] += used - before.get(p, (side, used))[1]
    kept[side] += memory(p)
print(' '.join(f'{side} cpu {cpu[side] / tick / took * 100:.0f}% mem {kept[side] // 1024} MB' for side in ('server', 'viewer')), end='')
print(' gpu %d%% enc %d%% dec %d%% vram %d MB' % tuple(sum(x) / len(loads) for x in zip(*loads)) if loads else '')
