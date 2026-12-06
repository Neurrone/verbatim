"""Adds to rulings.tsv the phase of each listed item a phase file already names.

Usage: python -I docs/porting/port-list/phases.py

An item with a row in rulings.tsv is left as it is. A checklist entry under
docs/roadmap/ names an item when it cites the item's file and gives its name in
backticks, with the class it belongs to, or alone where the file has one item
of that name. An item no entry names takes the phase of the entries that cite
its line, while the list is made from the commit the phase files cite; a
setting does not, because its cited line is one too low in places. An
application module takes the phase its file is cited in, a key binding its
script's, an event the script's or class's that raises it, a chosen class the
application module's that chooses it, or else the class's own. A control takes
the phase of the setting it saves, or its dialog's where it saves none. A panel,
a menu item or a message dialog takes the phase of the class or script it is in,
or else of its file's dialogs or its package, where all are in one. An item named
in several phases gets none.
"""
import re, subprocess, sys
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
RAISES = re.compile(r': (queueEvent|executeEvent|requestEvents) ')
MENU_ITEM = re.compile(r'Menu item (?:"([^"]+)"|`([^`]+)`)')
# NVDA's main window opens every feature's dialogs, so its own phase says nothing of them.
MAIN_WINDOW = 'MainFrame'
COLUMNS = ['kind', 'file', 'name', 'phase', 'ruling', 'reason']
# The commit the phase files' line numbers are for (docs/porting/readme.md).
CITED_COMMIT = '732d1ce2f'
CITATION = re.compile(r'nvda/source/([\w./]+\.pyw?)(?::(\d+)`?((?:, \d+\b)*))?')


def entries(roadmap):
    """Each list entry that cites NVDA: its phase, its names, and its cited lines by file.

    Which lines are entries is the rule in readme.md, "A phase file's NVDA entries",
    which `cargo xtask parity` counts by too.
    """
    for page in sorted(roadmap.glob('*.md')):
        for line in page.read_text(encoding='utf-8').split('\n'):
            cited = defaultdict(set)
            for path, number, more in CITATION.findall(line):
                cited[path].update([number, *re.findall(r'\d+', more)])
            if cited and re.match(r'\s*- (\[.\]|\*\*(`|Dialog|Menu item))', line):
                names = set(re.findall(r'\b[A-Z]\w+_\w+', line))
                for span in re.findall(r'`([^`]+)`', line):
                    for dotted in re.findall(r'[\w.]+', '' if 'nvda/source' in span else span):
                        parts = [re.sub('^(script|event)_', '', part) for part in dotted.split('.')]
                        names.update(parts, ('.'.join(parts[:end]) for end in range(1, len(parts))))
                names.update(''.join(label).removesuffix('...') for label in MENU_ITEM.findall(line))
                yield page.stem, names, cited, bool(re.match(r"- \[.\] The .* driver's gesture map", line))


def names_of(kind, name):
    """What an item is called, after the class or section it belongs to."""
    if kind == 'setting':
        return [part for part in name.rpartition('.') if part.strip('.')]
    if kind == 'menu item':
        return [name.partition(': ')[2].replace('...', '')]
    if kind in ('class choice', 'event source'):
        name = re.sub(r'^.*?: (insert |remove |choose )?', '', name)
    parts = [re.sub(r'^(script|event)_', '', part) for part in name.split('.')]
    return parts[-1:] if kind in ('class choice', 'event source', 'class', 'dialog') else parts[-2:]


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
            # An entry naming an event names none of the many places that raise it, and a text names no place.
            if RAISES.search(name) or kind in ('control', 'message dialog'):
                (cited_only if at_line else set()).add(phase)
            elif kind == 'app module' or set(parts) <= names or (
                    parts[-1] in names and alone[kind, path, parts[-1]] == 1):
                (exact if at_line else named).add(phase)
            elif at_line:
                cited_only.add(phase)
        phases[kind, path, name] = exact or named or cited_only
    classes = {re.sub(r'(/__init__)?\.pyw?$', '', path).replace('/', '.') + f'.{name}': phases[kind, path, name]
               for kind, path, name, _, _ in items if kind == 'class'}

    def around(path, owner):
        """The phases of the script, handler or class that `owner` is in, or of its application module."""
        while owner:
            for kind in ('script', 'event handler', 'class', 'dialog'):
                if found := phases.get((kind, path, owner)):
                    return found
            owner = owner.rpartition('.')[0]
        return phases.get(('app module', path, re.sub(r'^appModules/|\.py$', '', path)), set())

    def beside(path):
        """The phase of a file's dialogs, or else of all its package holds, where they are all in one."""
        package = path.rpartition('/')[0]
        found = set().union(*(phases[item] for item in phases if item[:2] == ('dialog', path))) or set().union(
            *(phases[item] for item in phases if package and item[1].startswith(f'{package}/')))
        return found if len(found) == 1 else set()

    for item in [item for item in phases if item[0] == 'dialog' and item[2].endswith('Panel')]:
        phases[item] = phases[item] or beside(item[1])  # a panel is part of another dialog
    for kind, path, name, _, detail in items:
        owner, _, done = name.partition(': ')
        if kind == 'class choice':
            # A choice no entry names goes with the application module or the class that makes it,
            # and one of NVDA's own lists of choices with the class it chooses.
            own = detail.startswith(re.sub(r'(/__init__)?\.pyw?$', '', path).replace('/', '.') + '.')
            by_class = classes.get(detail, set())
            made_here = path.startswith('appModules/') or done.startswith('choose ')
            phases[kind, path, name] = phases[kind, path, name] or (
                (own and by_class or around(path, owner)) if made_here else by_class)
        elif kind == 'event source' and RAISES.search(name):
            phases[kind, path, name] = phases[kind, path, name] or around(path, owner)
        elif kind == 'control':  # a control goes with the setting it saves, or else with its dialog
            saved = [phases.get(('setting', 'config/configSpec.py', path), set())
                     for path in re.findall(r'saves ([\w.]+)', detail)]
            phases[kind, path, name] = phases[kind, path, name] or (
                set().union(*saved) if saved else around(path, owner))
        elif kind in ('menu item', 'message dialog') and owner.partition('.')[0] != MAIN_WINDOW:
            phases[kind, path, name] = phases[kind, path, name] or around(path, owner) or beside(path)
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


def rulings_by_item(lines):
    """The rows of rulings.tsv by their kind, file and name. An item ruled on twice is refused."""
    rulings, places = {}, {}
    for number, line in enumerate(lines[1:], 2):
        row = line.split('\t')
        key = tuple(row[:3])
        if key in rulings:
            sys.exit(f'rulings.tsv, lines {places[key]} and {number} rule on one item, {" ".join(key)}: '
                     'keep the right one. Nothing is written.')
        rulings[key], places[key] = row, number
    return rulings


def main():
    if subprocess.run([sys.executable, '-I', str(HERE / 'test_phases.py')]).returncode:
        sys.exit('Nothing is written, because a test of this script failed.')
    items = [(kind, path, name, lines, detail) for kind, path, name, lines, _, detail in read('items.tsv')]
    rulings = rulings_by_item((HERE / 'rulings.tsv').read_text(encoding='utf-8').splitlines())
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
