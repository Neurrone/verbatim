"""Extracts every test in scope into tests.jsonl.

Usage: python -I list.py <repository> <tests.jsonl>

Three kinds are found: functions marked `#[test]`, the `(name, function)`
entries that mockapp's test binaries pass to `harness::run_isolated` (their
Cargo.toml entries set `harness = false`), and Rust code blocks in doc
comments. Each test's assertion lines come from its own body and from the
helpers it calls whose names start with `assert` or `expect`.
"""
import json, re, subprocess, sys
from pathlib import Path

repo, out = Path(sys.argv[1]), Path(sys.argv[2])
CRATES = ["verbatim-core", "verbatim-outpost", "verbatim-outpost-logic",
          "verbatim-listener", "verbatim-listener-logic", "verbatim-supervisor",
          "verbatim-reader-rules", "verbatim-replay"]
FN = re.compile(r'^(\s*)(?:pub(?:\([^)]*\))?\s+)?(?:const\s+|async\s+|unsafe\s+)*fn\s+(\w+)')
ASSERT = re.compile(r'\b(assert\w*|debug_assert\w*|panic|unreachable|expect\w*|check\w*|said|spoken|matches)\s*!?\s*[(\[]|\.(expect_\w+|assert_\w+)\(')
ENTRY = re.compile(r'\(\s*"(\w+)",\s*([\w:]+),?\s*\)')

def body(lines, start):
    """The lines of the item starting at `start`: rustfmt closes it at its own indent."""
    indent = re.match(r'\s*', lines[start]).group()
    for i in range(start, len(lines)):
        if lines[i].rstrip() == indent + '}' or (i == start and lines[i].rstrip().endswith('}')):
            return lines[start:i + 1]
    raise SystemExit(f'no end for the item at line {start + 1}')

def comment_above(lines, at):
    """The doc or plain comment directly above line `at`, past any attributes."""
    i, text = at - 1, []
    while i >= 0:
        s = lines[i].strip()
        if s.startswith('//') and not s.startswith('//!'):
            text.insert(0, s.lstrip('/').strip())
        elif s.startswith('#[') or s.startswith(')]') or s.startswith('reason ='):
            pass
        else:
            break
        i -= 1
    return ' '.join(text)

def assertions(lines):
    """Each assertion statement, joined to one line."""
    found, i = [], 0
    while i < len(lines):
        s = lines[i]
        if ASSERT.search(s) and not s.strip().startswith('//'):
            depth, joined = 0, []
            j = i
            while j < len(lines):
                t = lines[j].strip()
                joined.append(t)
                depth += sum(t.count(c) for c in '([{') - sum(t.count(c) for c in ')]}')
                if depth <= 0 or j - i > 40:
                    break
                j += 1
            found.append(re.sub(r'\s+', ' ', ' '.join(joined)))
            i = j
        i += 1
    return found

def record(path, line, name, kind, lines, at):
    b = body(lines, at)
    return dict(file=path, line=line, name=name, kind=kind,
                comment=comment_above(lines, at), asserts=assertions(b[1:]),
                body='\n'.join(b))

tests = []
for crate in CRATES:
    for f in sorted((repo / 'crates' / crate).rglob('*.rs')):
        rel = f.relative_to(repo).as_posix()
        lines = f.read_text(encoding='utf-8').splitlines()
        for i, l in enumerate(lines):
            if l.strip() == '#[test]':
                j = i + 1
                while not FN.match(lines[j]):
                    j += 1
                tests.append(record(rel, j + 1, FN.match(lines[j]).group(2), 'test', lines, j))
        # Doc code blocks that rustdoc runs: no tag, or rust, should_panic, compile_fail, no_run.
        i = 0
        while i < len(lines):
            m = re.match(r'\s*//[/!]\s*```(.*)$', lines[i])
            if m:
                start, tag = i, m.group(1).strip()
                i += 1
                while not re.match(r'\s*//[/!]\s*```\s*$', lines[i]):
                    i += 1
                if not re.search(r'text|ignore|toml|json|console|sh\b', tag):
                    code = [re.sub(r'^\s*//[/!] ?', '', l) for l in lines[start + 1:i]]
                    tests.append(dict(file=rel, line=start + 1, name=f'doctest at line {start + 1}',
                                      kind='doctest', comment=tag, asserts=code, body='\n'.join(code)))
            i += 1

for f in sorted((repo / 'crates/mockapp/tests').rglob('*.rs')):
    text = f.read_text(encoding='utf-8')
    lines = text.splitlines()
    rel = f.relative_to(repo).as_posix()
    for i, l in enumerate(lines):
        if l.strip() == '#[test]':
            j = i + 1
            while not FN.match(lines[j]):
                j += 1
            tests.append(record(rel, j + 1, FN.match(lines[j]).group(2), 'test', lines, j))
    main = re.search(r'^fn main\(\).*', text, re.M | re.S)
    if not main:
        continue
    found = ENTRY.findall(main.group())
    # Every quoted name in the list must have been read as an entry.
    quoted = re.findall(r'^\s*\(?\[?\(?\s*"(\w+)",', main.group(), re.M)
    if len(quoted) > len(found):
        raise SystemExit(f'{rel}: {len(quoted)} names but {len(found)} entries')
    for name, path in found:
        parts = path.split('::')
        alias = dict((a, m) for m, a in re.findall(r'^use (\w+) as (\w+);', text, re.M))
        src = f if len(parts) == 1 else f.parent / (alias.get(parts[0], parts[0]) + '.rs')
        slines = src.read_text(encoding='utf-8').splitlines()
        at = next(i for i, l in enumerate(slines) if (m := FN.match(l)) and m.group(2) == parts[-1])
        srel = src.relative_to(repo).as_posix()
        tests.append(record(srel, at + 1, name, 'mockapp', slines, at))

keys = {}
for t in tests:
    k = (t['file'], t['name'])
    if k in keys:
        raise SystemExit(f'duplicate key {k}')
    keys[k] = t
with open(out, 'w', encoding='utf-8', newline='\n') as o:
    for t in tests:
        o.write(json.dumps(t, ensure_ascii=False) + '\n')
by = {}
for t in tests:
    c = t['file'].split('/')[1]
    by[c] = by.get(c, 0) + 1
print(len(tests), by)
