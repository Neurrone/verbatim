"""Writes items.tsv, everything in NVDA's pinned source that a port could miss.

Usage: python -I docs/porting/port-list/generate.py

The source is read from the commit the repository's index pins under nvda/,
whatever the submodule has checked out, and is parsed, never imported. The
tests beside this script run first, and nothing is written if one fails.
stamp.txt then names what the list was made from, which `cargo xtask docs`
compares.
"""
import ast, io, re, subprocess, sys, tarfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
# Python writes parsed code back with differences between its versions, and items are named by it.
PYTHON = (3, 14)
KINDS = ('app module', 'class', 'class choice', 'event handler', 'event source',
         'script', 'gesture', 'setting')
COLUMNS = ('kind', 'file', 'name', 'lines', 'form', 'detail')
# An item's form is empty when the source states it whole. Otherwise:
COMPUTED = 'computed'    # the name holds an expression's source, which one or more values come from
RUN_TIME = 'run time'    # code makes or changes it while NVDA runs
LITERAL = 'literal'      # a gesture's text outside every form of binding read here
DATA_FILE = 'data file'  # a file of bindings, listed whole

GESTURE = re.compile(r'(kb|br|ts|bk)(\([^)]*\))?:.')
BINDING_CALLS = ('bindGesture', 'bindGestures', 'removeGestureBinding', 'clearGestureBindings')
EVENT_CALLS = {'queueEvent': 'raises', 'executeEvent': 'raises', 'requestEvents': 'asks for'}
# The attributes an object's classes of text and of browse document are chosen by.
CLASS_ATTRIBUTES = ('treeInterceptorClass', 'TextInfo', '_TextInfo', 'InnerTextInfoClass',
                    'controlFieldNVDAObjectClass')
GESTURE_LOOKUPS = ('getScript', 'getAlternativeScript')
OBJECT = 'NVDAObjects.NVDAObject'
# Every class made from one of these is listed, and every class with a base that cannot be resolved.
ROOTS = {OBJECT, 'textInfos.TextInfo', 'treeInterceptorHandler.TreeInterceptor', 'driverHandler.Driver'}
FUNCTIONS = (ast.FunctionDef, ast.AsyncFunctionDef)


def last_name(node):
    """The last name of a dotted expression, or None."""
    return node.attr if isinstance(node, ast.Attribute) else node.id if isinstance(node, ast.Name) else None


def dotted(node):
    if isinstance(node, ast.Name):
        return node.id
    if isinstance(node, ast.Attribute) and (head := dotted(node.value)):
        return f'{head}.{node.attr}'
    return None


def text_of(node):
    return node.value if isinstance(node, ast.Constant) and isinstance(node.value, str) else None


def argument(call, position, name):
    """A call's argument, given by position or by name, or None."""
    for keyword in call.keywords:
        if keyword.arg == name:
            return keyword.value
    return call.args[position] if len(call.args) > position else None


def assigned(node):
    """The targets and the value of an assignment, or nothing."""
    if isinstance(node, ast.Assign):
        return node.targets, node.value
    if isinstance(node, ast.AnnAssign) and node.value:
        return [node.target], node.value
    return [], None


class Module:
    """One source file, its classes and the names it imports."""

    def __init__(self, path, text):
        self.path, self.text = path, text
        self.tree = ast.parse(text, path)
        self.is_package = path.endswith('__init__.py')
        self.name = re.sub(r'(/__init__)?\.pyw?$', '', path).replace('/', '.')
        self.classes, self.imports, self.stars, self.values, self.bound = {}, {}, [], {}, set()
        self._collect(self.tree, '')

    def _collect(self, node, owner):
        for child in ast.iter_child_nodes(node):
            name = owner
            if isinstance(child, (ast.ClassDef, *FUNCTIONS)):
                name = f'{owner}.{child.name}' if owner else child.name
            if isinstance(child, ast.ClassDef):
                self.classes.setdefault(child.name, []).append((name, child))
            elif isinstance(child, ast.Import):
                for alias in child.names:
                    if alias.asname:
                        self.imports.setdefault(alias.asname, alias.name)
            elif isinstance(child, ast.ImportFrom):
                base = child.module or ''
                if child.level:
                    parts = self.name.split('.')
                    parts = parts[:len(parts) - child.level + self.is_package]
                    base = '.'.join(parts + ([child.module] if child.module else []))
                for alias in child.names:
                    if alias.name == '*':
                        self.stars.append(base)
                    else:
                        self.imports.setdefault(alias.asname or alias.name, f'{base}.{alias.name}')
            if isinstance(child, ast.arg):
                self.bound.add(child.arg)
            elif isinstance(child, ast.Name) and isinstance(child.ctx, ast.Store):
                self.bound.add(child.id)
            targets, value = assigned(child)
            if not owner:
                self.values.update((t.id, value) for t in targets if isinstance(t, ast.Name))
            self._collect(child, name)


class Source:
    """Every file, with the classes joined across files by their names."""

    def __init__(self, files):
        self.modules = {m.name: m for m in (Module(p, t) for p, t in sorted(files.items())
                                            if p.endswith(('.py', '.pyw')))}
        self.bases, self.unresolved = {}, set()
        for module in self.modules.values():
            for found in module.classes.values():
                for name, node in found:
                    full = f'{module.name}.{name}'
                    bases = self.bases.setdefault(full, [])
                    for base in node.bases:
                        # `List[str]` is made from `List`.
                        base = base.value if isinstance(base, ast.Subscript) else base
                        if known := self.resolve(module, dotted(base), own=full):
                            bases.append(known)
                        elif not self.is_outside(module, base):
                            self.unresolved.add(full)

    def is_outside(self, module, base):
        """Whether a base comes from Python or another package, so is no class of NVDA's."""
        while isinstance(base, ast.Call):
            base = base.func
        head = (dotted(base) or '').partition('.')[0]
        full = module.imports.get(head, head).partition('.')[0]
        return bool(head) and head not in module.bound and (
            head in module.imports or head not in module.classes) and not any(
            name.partition('.')[0] == full for name in self.modules)

    def resolve(self, module, name, seen=(), own=None):
        """The full name of the class `name` means in `module`, or None.

        `own` is the class whose base is asked for: in `class List(List)` the
        base is the imported class."""
        if not name or (module.name, name) in seen:
            return None
        seen = (*seen, (module.name, name))
        head, _, rest = name.partition('.')
        if not rest and head in module.classes:
            found = f'{module.name}.{module.classes[head][0][0]}'
            if found != own:
                return found
        if not rest and (alias := dotted(module.values.get(head))):
            # A class can be given its base's name after its own statement.
            found = self.resolve(module, alias, seen)
            if own is None or found != own:
                return found
        full = module.imports.get(head, head) + (f'.{rest}' if rest else '')
        parts = full.split('.')
        for cut in range(len(parts) - 1, 0, -1):
            if target := self.modules.get('.'.join(parts[:cut])):
                return self.resolve(target, '.'.join(parts[cut:]), seen)
        for star in module.stars:
            if (target := self.modules.get(star)) and (found := self.resolve(target, name, seen)):
                return found
        return None

    def ancestors(self, name):
        found, left = set(), [name]
        while left:
            for base in self.bases.get(left.pop(), ()):
                if base not in found:
                    found.add(base)
                    left.append(base)
        return found

    def is_object(self, name):
        return name is not None and (name == OBJECT or OBJECT in self.ancestors(name))


class Extractor:
    def __init__(self, files):
        self.source, self.items, self.chosen = Source(files), {}, set()
        for module in self.source.modules.values():
            self.module, self.claimed = module, set()
            self.functions = []
            if module.name.startswith('appModules.'):
                self.add('app module', module.name.partition('.')[2], module.tree)
            self.visit(module.tree, '')
            self.literals(module.tree, '')
        self.add_classes()
        for path, text in files.items():
            if path.endswith('gestures.ini'):
                bindings = re.findall(r'^\s*[^#\s][^=\n]*=', text, re.M)
                self.items['gesture', path, 'gestures.ini'] = ({1}, DATA_FILE, [f'{len(bindings)} lines of bindings'])

    def code(self, node):
        """A node's code on one line, made from its parsed form, so without comments or layout."""
        return ' '.join(ast.unparse(node).split())

    def add(self, kind, name, node, form='', detail='', line=None):
        """Records an item; one named twice in a file keeps both lines."""
        lines, _, details = self.items.setdefault((kind, self.module.path, ' '.join(name.split())), (set(), form, []))
        lines.add(line or getattr(node, 'lineno', 1))
        if detail and detail not in details:
            details.append(' '.join(detail.split()))

    def visit(self, node, owner):
        for child in ast.iter_child_nodes(node):
            name = owner
            if isinstance(child, (ast.ClassDef, *FUNCTIONS)):
                name = f'{owner}.{child.name}' if owner else child.name
            if isinstance(child, FUNCTIONS):
                self.function(child, name, owner)
                self.functions.append(child)
                self.visit(child, name)
                self.functions.pop()
                continue
            self.assignment(child, owner, isinstance(node, (ast.ClassDef, ast.Module, ast.If, ast.Try)))
            if isinstance(child, ast.Call):
                self.call(child, owner)
            self.visit(child, name)

    def literals(self, node, owner):
        """Records each gesture's text that no form of binding has claimed."""
        where = owner or 'module'
        for child in ast.iter_child_nodes(node):
            if id(child) in self.claimed:
                continue
            name = owner
            if isinstance(child, (ast.ClassDef, *FUNCTIONS)):
                name = f'{owner}.{child.name}' if owner else child.name
            elif isinstance(child, ast.JoinedStr):
                # Whether an f-string is a gesture is told by the text before its first value.
                if child.values and re.match(r'(kb|br|ts|bk)[(:]', text_of(child.values[0]) or ''):
                    self.add('gesture', f'{where}: {self.code(child)}', child, COMPUTED)
                continue
            elif GESTURE.match(text_of(child) or ''):
                self.add('gesture', f'{where}: {text_of(child)}', child, LITERAL)
            self.literals(child, name)

    def function(self, node, name, owner):
        if node.name.startswith('event_'):
            self.add('event handler', name, node)
        if node.name in GESTURE_LOOKUPS:
            self.add('gesture', f'{name} chooses the script', node, RUN_TIME)
        if node.name.removeprefix('_get_') in CLASS_ATTRIBUTES:
            returned = list(self.returned(node))
            for found in returned:
                self.choose(name, 'choose', found)
            if not returned:
                self.add('class choice', f'{name}: choose nothing', node)
        if not node.name.startswith('script_'):
            return
        description = ''
        for decorator in node.decorator_list:
            if isinstance(decorator, ast.Call) and last_name(decorator.func) == 'script':
                described = argument(decorator, 0, 'description')
                if described:
                    description = self.words(described)
                for position, keyword in ((2, 'gesture'), (3, 'gestures')):
                    self.bind(name, argument(decorator, position, keyword))
        self.add('script', name, node, detail=description or (ast.get_docstring(node) or '').split('\n')[0])

    def returned(self, node):
        """What a function itself returns, without the functions inside it."""
        for child in ast.iter_child_nodes(node):
            if isinstance(child, ast.Return) and child.value:
                yield child.value
            elif not isinstance(child, (ast.Lambda, *FUNCTIONS)):
                yield from self.returned(child)

    def words(self, node):
        """The text in an expression such as `_("Reports the title")`."""
        if isinstance(node, ast.Call) and node.args:
            node = node.args[-1]
        return self.code(node) if text_of(node) is None else text_of(node)

    def bind(self, script, gestures, form=''):
        """Records what a binding's gestures name, one item for each."""
        if gestures is None or (isinstance(gestures, ast.Constant) and gestures.value is None):
            return
        if isinstance(gestures, (ast.Tuple, ast.List, ast.Set)):
            for one in gestures.elts:
                self.bind(script, one, form)
        elif isinstance(gestures, ast.BinOp) and isinstance(gestures.op, ast.Add):
            self.bind(script, gestures.left, form)
            self.bind(script, gestures.right, form)
        else:
            text = text_of(gestures)
            self.claimed.update(map(id, ast.walk(gestures)))
            self.add('gesture', f'{script}: {text or self.code(gestures)}', gestures,
                     form or ('' if text else COMPUTED))

    def assignment(self, node, owner, in_body):
        targets, value = assigned(node)
        prefix = f'{owner}.' if owner else ''
        for target in targets:
            name = last_name(target)
            if isinstance(target, ast.Subscript) and last_name(target.value) == '__gestures':
                self.add('gesture', f'{owner}: {self.code(node)}', node, RUN_TIME)
                self.claimed.update(map(id, ast.walk(node)))
            elif isinstance(target, ast.Subscript) and last_name(target.value) == 'clsList':
                self.choose(owner, 'insert', value)
            elif name and isinstance(target, ast.Name) and in_body and not self.functions:
                if name.startswith('script_'):
                    self.add('script', prefix + name, node, detail=f'the same as {self.code(value)}')
                elif name.startswith('event_'):
                    self.add('event handler', prefix + name, node, detail=f'the same as {self.code(value)}')
            if name and name.removeprefix('_get_') in CLASS_ATTRIBUTES:
                self.choose(prefix + name, 'choose', value)
            if name == '__gestures':
                self.class_gestures(owner, value)
            elif name == 'configSpecString':
                self.config_spec(value)
            elif name == 'EXECUTABLE_NAMES_TO_APP_MODS':
                for key, module in zip(value.keys, value.values):
                    self.add('app module', f'executable {text_of(key)}', key, detail=f'uses {text_of(module)}')
            elif name and name.endswith('ToNVDAEventNames'):
                self.event_names(name, value)
            elif name and isinstance(value, ast.Dict):
                self.class_map(name, value)

    def class_gestures(self, owner, value):
        if not isinstance(value, ast.Dict):
            self.add('gesture', f'{owner}: {self.code(value)}', value, COMPUTED)
            return
        for key, script in zip(value.keys, value.values):
            script = 'nothing' if script.__class__ is ast.Constant and script.value is None \
                else f'script_{text_of(script)}' if text_of(script) else self.code(script)
            if key is None:
                self.add('gesture', f'{owner}: the bindings of {script}', value, COMPUTED)
            else:
                self.bind(f'{owner}.{script}', key)

    def event_names(self, name, value):
        if isinstance(value, ast.Dict):
            for key, event in zip(value.keys, value.values):
                source = self.code(key) if key else 'another map'
                self.add('event source', f'{name}: {source}', key or event,
                         '' if key and text_of(event) else COMPUTED, f'raises event_{text_of(event) or self.code(event)}')

    def class_map(self, name, value):
        """A dictionary whose values name object classes, directly or as text."""
        def class_of(node):
            text = text_of(node)
            if text is None:
                return self.source.resolve(self.module, dotted(node))
            package = self.module.name + '.' if self.module.is_package else ''
            return self.source.resolve(self.module, text if '.' not in text else package + text)
        if name == 'windowClassMap':  # a window class here gets the object classes of another
            for key, node in zip(value.keys, value.values):
                self.add('class choice', f'{name}: {self.code(key)}', node,
                         detail=f'treated as window class {text_of(node)}')
            return
        classes = [class_of(v) for v in value.values]
        if any(map(self.source.is_object, classes)):
            for key, node, found in zip(value.keys, value.values, classes):
                if found:
                    self.chosen.add(found)
                self.add('class choice', f'{name}: {self.code(key) if key else "another map"}', node,
                         '' if found else COMPUTED, found or self.code(node))

    def raises(self, owner, name, node, event):
        """A call of `name`, one of EVENT_CALLS, with the expression that names its event."""
        text = text_of(event)
        self.add('event source', f'{owner}: {name} {text or self.code(event)}', node, '' if text else COMPUTED,
                 f'{EVENT_CALLS[name]} event_{text}' if text else '')

    def choose(self, owner, action, value):
        for one in value.elts if isinstance(value, (ast.Tuple, ast.List)) else [value]:
            found = self.source.resolve(self.module, dotted(one))
            if found:
                self.chosen.add(found)
            self.add('class choice', f'{owner}: {action} {self.code(one)}', one, '' if found else COMPUTED, found or '')

    def call(self, node, owner):
        where = owner or 'module'
        name = last_name(node.func)
        receiver = last_name(node.func.value) if isinstance(node.func, ast.Attribute) else None
        # A call such as `core.callLater(50, eventHandler.executeEvent, "gainFocus", obj)` makes the call later.
        for place, later in enumerate(node.args[:-1]):
            if last_name(later) in EVENT_CALLS:
                self.raises(where, last_name(later), node, node.args[place + 1])
        if name in EVENT_CALLS and (event := argument(node, 0, 'eventName')):
            self.raises(where, name, node, event)
        if receiver == 'clsList' and name in ('append', 'extend', 'insert', 'remove') and node.args:
            self.choose(where, 'remove' if name == 'remove' else 'insert', node.args[-1])
        elif receiver == '__gestures' or name in BINDING_CALLS or (
                name in ('add', 'update') and receiver and receiver.lower().endswith('gesturemap')):
            self.add('gesture', f'{where}: {self.code(node)}', node, RUN_TIME)
            self.claimed.update(map(id, ast.walk(node)))
        elif receiver and receiver.endswith('ToNVDAEventNames') and name == 'update' and node.args:
            self.event_names(receiver, node.args[0])
        elif name == 'GlobalGestureMap' and node.args:
            self.gesture_map(where, node.args[0])
        elif name == 'setattr' and self.functions and self.names_scripts(self.functions[-1]):
            self.add('script', f'{where}: {self.code(node)}', node, RUN_TIME)
        elif name == 'type' and len(node.args) == 3:
            self.add('class', f'{where}: {self.code(node)}', node, RUN_TIME)
        elif name == 'addQuickNav' or last_name(self.module.values.get(name)) == 'addQuickNav':
            self.quick_navigation(node, owner)
        elif name == 'NavCommand':
            command = argument(node, 1, 'commandName')
            text = text_of(command)
            script = f'{where}.script' + (f'_{text[0].lower()}{text[1:]}' if text else f' {self.code(command)}')
            self.add('script', script, node, '' if text else COMPUTED, self.words(argument(node, 2, 'description')))
            self.bind(script, argument(node, 0, 'gestures'))
        elif name and re.fullmatch(r'[A-Z]\w*Setting', name):
            first = argument(node, 0, 'id')
            made = text_of(first) or (name if first is None else self.code(first))
            unpacked = any(keyword.arg is None for keyword in node.keywords)
            whole = (first is None or text_of(first)) and not unpacked
            self.add('setting', f'{where}: {made}', node, '' if whole else COMPUTED, f'a {name}')

    @staticmethod
    def names_scripts(function):
        """Whether a function builds a name starting with `script_`."""
        return any((text_of(n) or '').startswith('script_') for n in ast.walk(function))

    def gesture_map(self, owner, value):
        value = self.module.values.get(value.id, value) if isinstance(value, ast.Name) else value
        if not isinstance(value, ast.Dict) or not all(isinstance(v, ast.Dict) for v in value.values):
            self.add('gesture', f'{owner}: {self.code(value)}', value, COMPUTED)
            return
        for target, scripts in zip(value.keys, value.values):
            for script, gestures in zip(scripts.keys, scripts.values):
                self.claimed.add(id(script))
                self.bind(f'{text_of(target) or self.code(target)}.{text_of(script) or self.code(script)}', gestures)

    def quick_navigation(self, node, owner):
        """`addQuickNav` makes the next and the previous script of one item type."""
        item, key = argument(node, 0, 'itemType'), argument(node, 1, 'key')
        text = text_of(item)
        owner = owner or (dotted(self.module.values.get(last_name(node.func))) or 'addQuickNav').rpartition('.')[0]
        for direction, modifier, described in (('next', '', 'nextDoc'), ('previous', 'shift+', 'prevDoc')):
            name = f'{owner}.script_{direction}' + (text[0].upper() + text[1:] if text else f' {self.code(item)}')
            self.add('script', name, node, '' if text else COMPUTED,
                     self.words(argument(node, 2 if modifier == '' else 4, described)))
            if text_of(key):
                self.add('gesture', f'{name}: kb:{modifier}{text_of(key)}', key)
            elif not (isinstance(key, ast.Constant) and key.value is None):
                self.add('gesture', f'{name}: kb:{modifier}{self.code(key)}', key, COMPUTED)

    def config_spec(self, value):
        text = ''.join(text_of(part) or '{' + self.code(part.value) + '}' for part in value.values) \
            if isinstance(value, ast.JoinedStr) else text_of(value)
        source, number, sections = self.module.text.split('\n'), value.lineno, []
        for line in map(str.strip, text.split('\n')):
            if not line or line.startswith('#'):
                continue
            # A setting may span several lines of source, so its own line is looked for.
            while not source[number - 1].strip().startswith(line.split()[0]) and number < value.end_lineno:
                number += 1
            line_number, number = number, min(number + 1, value.end_lineno)
            if section := re.match(r'(\[+)([^\]]+)\]+', line):
                depth = len(section.group(1))
                sections = [*sections[:depth - 1], section.group(2).strip()]
                continue
            name, equals, rule = line.partition('=')
            if not equals:
                raise ValueError(f'{self.module.path}:{line_number}: neither a section nor a setting: {line}')
            self.add('setting', '.'.join([*sections, name.strip()]), value, detail=rule.strip(), line=line_number)

    def add_classes(self):
        """The classes made from ROOTS, the classes chosen for objects, and what either is made of."""
        roots = ROOTS | self.source.unresolved
        wanted = {c for c in self.source.bases if roots & {c, *self.source.ancestors(c)}} | self.chosen
        wanted |= {a for c in wanted for a in self.source.ancestors(c)}
        for module in self.source.modules.values():
            self.module = module
            for found in module.classes.values():
                for name, node in found:
                    if f'{module.name}.{name}' in wanted:
                        bases = ', '.join(self.code(b) for b in node.bases)
                        form = COMPUTED if f'{module.name}.{name}' in self.source.unresolved else ''
                        self.add('class', name, node, form, f'bases: {bases}' if bases else '')

    def rows(self):
        order = sorted(self.items.items(), key=lambda i: (KINDS.index(i[0][0]), i[0][1:]))
        for (kind, path, name), (lines, form, details) in order:
            yield kind, path, name, ' '.join(map(str, sorted(lines))), form, '; '.join(details)


def extract(files):
    """The list's rows for the files of NVDA's source folder, given as text by path."""
    return list(Extractor(files).rows())


def git(*arguments):
    return subprocess.run(['git', *arguments], cwd=HERE, check=True, capture_output=True).stdout


def pinned_files():
    """NVDA's pinned commit, and the text of each file read from it."""
    pin = git('ls-files', '-s', '--', ':/nvda').split()[1].decode()
    top = git('rev-parse', '--show-toplevel').decode().strip()
    archive = git('-C', f'{top}/nvda', 'archive', pin, '--', ':(glob)source/**/*.py', ':(glob)source/**/*.pyw',
                  ':(glob)source/**/gestures.ini')
    files = {}
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        for entry in tar:
            if entry.isfile():
                files[entry.name.removeprefix('source/')] = (
                    tar.extractfile(entry).read().decode('utf-8-sig').replace('\r\n', '\n'))
    return pin, files


def main():
    if sys.version_info[:2] != PYTHON:
        sys.exit(f'Run this with Python {PYTHON[0]}.{PYTHON[1]}, or change PYTHON and check which items are renamed.')
    if subprocess.run([sys.executable, '-I', str(HERE / 'test_generate.py')]).returncode:
        sys.exit('Nothing is written, because a test of the generator failed.')
    pin, files = pinned_files()
    rows = extract(files)
    text = '\n'.join('\t'.join(row) for row in [COLUMNS, *rows]) + '\n'
    (HERE / 'items.tsv').write_text(text, encoding='utf-8', newline='\n')
    made_from = [('nvda', pin)] + [
        (name, git('hash-object', name).decode().strip()) for name in ('generate.py', 'items.tsv')]
    (HERE / 'stamp.txt').write_text(''.join(f'{n} {h}\n' for n, h in made_from), encoding='utf-8', newline='\n')
    for kind in KINDS:
        of_kind = [row for row in rows if row[0] == kind]
        print(f'{kind}: {len(of_kind)}, {sum(1 for row in of_kind if row[4])} of them not read whole')
    print(f'total: {len(rows)}')


if __name__ == '__main__':
    main()
