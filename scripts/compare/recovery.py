# Adds how many seconds it took after each kind of trouble in link.sh until frames came as in the first seconds again.
import re, sys
line = sys.stdin.read().strip()
each = [int(n) for n in line.split('each_second')[1].split()]
usual = sum(each[2:8]) / 6
found = []
for kind, end in (('loss', 12), ('slow', 22), ('out', 28)):
    took = []
    for start in range(end, len(each), 30):
        took.append(next((i for i, n in enumerate(each[start:]) if n >= .9 * usual), len(each) - start))
    found.append(f'after_{kind}_s ' + '/'.join(map(str, took)))
print(line.split(' each_second')[0], *found, 'each_second', *each)
