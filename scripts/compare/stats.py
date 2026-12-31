#!/usr/bin/env python3
# stats.py [FILE] [BASE]: what the rounds of rounds.sh show. A round is one sample: what was measured several times in one session
# is averaged first. Shows the mean with its 95% interval, and the ratio to BASE (selkies) in the same rounds with its interval.
# "yes" means that the interval of the ratio leaves out 1. With 20 such ratios, about one says so by chance.
import collections, math, os, re, sys
T = [0, 12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160, 2.145, 2.131, 2.120, 2.110, 2.101, 2.093, 2.086]
# Decided before measuring, so that nobody picks what looks best afterwards.
WANTED = {
    'video': [('fps', r'\bfps ([\d.]+)'), ('hitches/s', r'hitches_per_s ([\d.]+)'), ('frozen s', r'frozen_s ([\d.]+)')],
    'gpuvideo': [('fps', r'\bfps ([\d.]+)'), ('hitches/s', r'hitches_per_s ([\d.]+)'), ('frozen s', r'frozen_s ([\d.]+)')],
    'scroll': [('fps', r'\bfps ([\d.]+)'), ('frozen s', r'frozen_s ([\d.]+)')],
    'web': [('fps', r'\bfps ([\d.]+)'), ('frozen s', r'frozen_s ([\d.]+)')],
    'quality': [('light dB', r'\blight ([\d.]+)'), ('colors dB', r'all colors ([\d.]+)')],
    'letter': [('median ms', r'\bmedian ([\d.]+)'), ('p90 ms', r'\bp90 ([\d.]+)'), ('p99 ms', r'\bp99 ([\d.]+)'), ('lost keys', r'\blost (\d+)')],
}
LOAD = [('Mbit/s', r'([\d.]+) Mbit/s'), ('server CPU %', r'server cpu (\d+)'), ('viewer CPU %', r'viewer cpu (\d+)'),
        ('server MB', r'server cpu \d+% mem (\d+)'), ('viewer MB', r'viewer cpu \d+% mem (\d+)')]
WANTED['calc'] = WANTED['web']
WANTED['click'] = WANTED['move'] = WANTED['menu'] = WANTED['letter']
def interval(values):
    n = len(values)
    mean = sum(values) / n
    if n < 2: return mean, math.nan
    spread = math.sqrt(sum((v - mean) ** 2 for v in values) / (n - 1))
    return mean, (T[n - 1] if n <= len(T) else 1.96) * spread / math.sqrt(n)
def read(lines):
    found, round_ = collections.defaultdict(list), 0
    for line in lines:
        if m := re.match(r'# round (\d+)', line): round_ = int(m[1])
        part = line.strip().split('|')
        if len(part) < 5 or part[3] not in WANTED: continue
        for name, pattern in WANTED[part[3]] + LOAD:
            if m := re.search(pattern, line): found[part[0], part[1], part[3], name, part[2], round_].append(float(m[1]))
    table = collections.defaultdict(lambda: collections.defaultdict(dict))
    for (*test, product, round_), values in found.items(): table[tuple(test)][product][round_] = sum(values) / len(values)
    return table
def show(table, base):
    for test, products in table.items():
        print('\n' + ', '.join(test))
        for product, rounds in sorted(products.items()):
            mean, half = interval(list(rounds.values()))
            line = f'  {product:8} {mean:8.1f} ± {half:<6.1f} n={len(rounds)}'
            both = [r for r in rounds if r in products.get(base, {})]
            if product != base and len(both) > 1 and all(rounds[r] > 0 and products[base][r] > 0 for r in both):
                middle, half = interval([math.log(rounds[r] / products[base][r]) for r in both])
                low, high = math.exp(middle - half), math.exp(middle + half)
                line += f'  {math.exp(middle):.2f} of {base} ({low:.2f} to {high:.2f})  {"yes" if low > 1 or high < 1 else "not shown"}'
            print(line)
if __name__ == '__main__':
    file = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser('~/fae-tests/compare.txt')
    show(read(open(file)), sys.argv[2] if len(sys.argv) > 2 else 'selkies')
