"""Adds to rulings.tsv the phase of each listed item a phase file already names.

Usage: python -I docs/porting/port-list/phases.py

An item with a row in rulings.tsv is left as it is. A checklist entry under
docs/roadmap/ names an item when it cites the item's file and gives its name in
backticks, with the class it belongs to, or alone where the file has one item
of that name. An item no entry names takes the phase of the entries that cite
its line, while the list is made from the commit the phase files cite; a
setting does not, because its cited line is one too low in places. An
application module takes the phase its file is cited in, a key binding its
script's, a chosen class its class's. An item named in several phases gets none.
"""
import re
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
COLUMNS = ['kind', 'file', 'name', 'phase', 'ruling', 'reason']
# The commit the phase files' line numbers are for (docs/porting/readme.md).
CITED_COMMIT = '732d1ce2f'
CITATION = re.compile(r'nvda/source/([\w./]+\.pyw?)(?::(\d+)`?((?:, \d+\b)*))?')


def entries(roadmap):
    """Each list entry that cites NVDA: its phase, its names, and its cited lines by file."""
    for page in sorted(roadmap.glob('*.md')):
        for line in page.read_text(encoding='utf-8').split('\n'):
            cited = defaultdict(set)
            for path, number, more in CITATION.findall(line):
                cited[path].update([number, *re.findall(r'\d+', more)])
            if cited and re.match(r'\s*- (\[.\]|\*\*`)', line):
                names = set(re.findall(r'\b[A-Z]\w+_\w+', line))
                for span in re.findall(r'`([^`]+)`', line):
                    for dotted in re.findall(r'[\w.]+', '' if 'nvda/source' in span else span):
                        parts = [re.sub('^(script|event)_', '', part) for part in dotted.split('.')]
                        names.update(parts, ('.'.join(parts[:end]) for end in range(1, len(parts))))
                yield page.stem, names, cited, bool(re.match(r"- \[.\] The .* driver's gesture map", line))


def names_of(kind, name):
    """What an item is called, after the class or section it belongs to."""
    if kind == 'setting':
        return [part for part in name.rpartition('.') if part.strip('.')]
    if kind in ('class choice', 'event source'):
        name = re.sub(r'^.*?: (insert |remove )?', '', name)
    parts = [re.sub(r'^(script|event)_', '', part) for part in name.split('.')]
    return parts[-1:] if kind in ('class choice', 'event source', 'class') else parts[-2:]


def match(items, found, lines_hold):
    """The phases whose entries name each item, by the item's kind, file and name."""
    by_file = defaultdict(list)
    for entry in found:
        for path in entry[2]:
            by_file[path].append(entry)
    alone = Counter((kind, path, names_of(kind, name)[-1]) for kind, path, name, _, _ in items)
    phases = {}
    for kind, path, name, lines, _ in items:
        if kind == 'gesture' or name.startswith('executable '):
            continue
        parts, exact, named, cited_only = names_of(kind, name), set(), set(), set()
        for phase, names, cited, _ in by_file[path]:
            at_line = lines_hold and kind != 'setting' and bool(set(lines.split()) & cited[path])
            if kind == 'app module' or set(parts) <= names or (
                    parts[-1] in names and alone[kind, path, parts[-1]] == 1):
                (exact if at_line else named).add(phase)
            elif at_line:
                cited_only.add(phase)
        phases[kind, path, name] = exact or named or cited_only
    classes = {re.sub(r'(/__init__)?\.pyw?$', '', path).replace('/', '.') + f'.{name}': phases[kind, path, name]
               for kind, path, name, _, _ in items if kind == 'class'}
    for kind, path, name, _, detail in items:
        if kind == 'class choice':  # a choice no entry names goes with the class it chooses
            phases[kind, path, name] = phases[kind, path, name] or classes.get(detail, set())
        elif name.startswith('executable '):  # an executable goes where the module it uses goes
            module = detail.removeprefix('uses ')
            phases[kind, path, name] = phases.get((kind, f'appModules/{module}.py', module), set())
        elif kind == 'gesture':  # a binding goes with its script, and a driver's with its gesture map
            script = ('script', path, name.partition(': ')[0])
            phases[kind, path, name] = phases.get(script) or {
                phase for phase, _, _, is_map in by_file[path] if is_map}
    return phases


def read(name):
    return [line.split('\t') for line in (HERE / name).read_text(encoding='utf-8').splitlines()[1:]]


def main():
    items = [(kind, path, name, lines, detail) for kind, path, name, lines, _, detail in read('items.tsv')]
    rulings = {tuple(row[:3]): row for row in read('rulings.tsv')}
    lines_hold = f'nvda {CITED_COMMIT}' in (HERE / 'stamp.txt').read_text(encoding='utf-8')
    phases = match(items, list(entries(HERE.parents[1] / 'roadmap')), lines_hold)
    added, several, none = Counter(), Counter(), Counter()
    for key, found in phases.items():
        if key in rulings:
            continue
        if len(found) == 1:
            rulings[key] = [*key, *found, '', '']
        (added if len(found) == 1 else several if found else none)[key[0]] += 1
    text = ''.join('\t'.join(row) + '\n' for row in [COLUMNS, *(rulings[key] for key in sorted(rulings))])
    (HERE / 'rulings.tsv').write_text(text, encoding='utf-8', newline='\n')
    for kind in sorted({key[0] for key in phases}):
        print(f'{kind}: {added[kind]} added, {several[kind]} named in several phases, {none[kind]} in none')
    print(f'total: {added.total()} added, {several.total()} named in several phases, {none.total()} in none')


if __name__ == '__main__':
    main()
