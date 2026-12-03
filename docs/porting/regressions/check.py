"""Fails if a test in tests.jsonl has no row in rulings.tsv, or a row names no test.

Usage: python -I check.py <tests.jsonl> <rulings.tsv>
"""
import json, sys
from collections import Counter
tests = {(t['file'], t['name']) for t in map(json.loads, open(sys.argv[1], encoding='utf-8'))}
rows = [l.rstrip('\n').split('\t') for l in open(sys.argv[2], encoding='utf-8')][1:]
bad = [f'line {i}: {len(r)} columns' for i, r in enumerate(rows, 2) if len(r) != 6]
keys = Counter((r[0], r[1]) for r in rows)
bad += [f'row repeated: {k}' for k, n in keys.items() if n > 1]
bad += [f'test without a row: {k}' for k in sorted(tests - keys.keys())]
bad += [f'row without a test: {k}' for k in sorted(keys.keys() - tests)]
for r in rows:
    if len(r) != 6: continue
    if r[3] not in ('scenario', 'record-test', 'simulator', 'matrix', 'kept', 'obsolete'):
        bad.append(f'unknown ruling {r[3]}: {r[0]} {r[1]}')
    if r[4] not in ('slice', 'later'):
        bad.append(f'unknown phase {r[4]}: {r[0]} {r[1]}')
    if r[3] == 'obsolete' and not r[5]:
        bad.append(f'obsolete with no reason: {r[0]} {r[1]}')
for b in bad[:50]:
    print(b)
print(f'{len(tests)} tests, {len(rows)} rows, {len(bad)} problems')
sys.exit(1 if bad else 0)
