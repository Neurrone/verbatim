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
         'script', 'gesture', 'setting', 'dialog', 'message dialog', 'control', 'menu item')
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
                    'controlFieldNVDAObjectClass', 'quickNavItemClass', 'QuickNavItemClass')
GESTURE_LOOKUPS = ('getScript', 'getAlternativeScript')
OBJECT = 'NVDAObjects.NVDAObject'
# Every class made from one of these is listed, and every class with a base that cannot be resolved.
ROOTS = {OBJECT, 'textInfos.TextInfo', 'treeInterceptorHandler.TreeInterceptor', 'driverHandler.Driver'}
SETTINGS = 'config/configSpec.py'
FLAG_ENUMS = 'config.featureFlagEnums'
CHOSEN = ROOTS - {'driverHandler.Driver'}
FUNCTIONS = (ast.FunctionDef, ast.AsyncFunctionDef)
# What a wxPython class is, by its name. Text, lines and group boxes are no controls a user can change or press.
WINDOW = re.compile(r'(Dialog|Frame|Panel)$')
CONTROL = re.compile(r'(?!Static|Message)\w*(Ctrl|Button|Box|Choice|Slider|Notebook)$')
MESSAGES = re.compile(r'\w*[mM]essageBox|browseableMessage|MessageDialog|DisplayableError')
MENU_CALL = re.compile(r'(Append|Insert|Prepend)(SubMenu|CheckItem|RadioItem)?$')
TRANSLATIONS = ('_', 'gettext', 'pgettext', 'ngettext', 'npgettext')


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
    """A call's argument, given by position (None where it has none) or by name, or None."""
    for keyword in call.keywords:
        if keyword.arg == name:
            return keyword.value
    return call.args[position] if position is not None and len(call.args) > position else None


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
        self.bases, self.outside, self.unresolved = {}, {}, set()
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
                        else:
                            head, _, rest = (dotted(base) or '').partition('.')
                            outer = module.imports.get(head, head) + (f'.{rest}' if rest else '')
                            if outer.startswith('wx.'):
                                self.outside.setdefault(full, set()).add(outer.rpartition('.')[2])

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
        for module in self.source.modules.values():
            self.module, self.functions, self.fields = module, [], ({}, {})
            self.windows(module.tree, '', '')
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
        elif node.name != '__getattr__':  # which only serves a module's old names
            for value in (one for found in self.returned(node) for one in self.alternatives(found)):
                found = self.source.resolve(self.module, dotted(value))
                if found and CHOSEN & {found, *self.source.ancestors(found)}:
                    self.choose(name, 'choose', value)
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

    def alternatives(self, node):
        """The values an expression such as `Edit if obj else None` can have."""
        return [*self.alternatives(node.body), *self.alternatives(node.orelse)] \
            if isinstance(node, ast.IfExp) else [node]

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
            self.add('setting', '.'.join([*sections, name.strip()]), value, detail=self.with_options(rule.strip()),
                     line=line_number)

    def with_options(self, rule):
        """A setting's rule, a feature flag's with the values of the enum it names."""
        if not (named := re.search(r'optionsEnum="(\w+)"', rule)):
            return rule
        (_, flag), = self.source.modules[FLAG_ENUMS].classes[named.group(1)]
        options = [target.id for node in flag.body for target in assigned(node)[0] if isinstance(target, ast.Name)]
        return f'{rule.removesuffix(")")}, options=[{", ".join(options)}])'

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

    def wx_names(self, name):
        """The wxPython classes that a class, as named in this module, is made from."""
        found = self.source.resolve(self.module, name)
        if not found:
            head, _, rest = (name or '').partition('.')
            full = self.module.imports.get(head, head) + (f'.{rest}' if rest else '')
            return {full.rpartition('.')[2]} if full.startswith('wx.') else set()
        return {outside for one in (found, *self.source.ancestors(found))
                for outside in self.source.outside.get(one, ())}

    def label(self, node):
        """The text a user is shown, and whether the source states it whole."""
        if text_of(node) is not None:
            return text_of(node), True
        if isinstance(node, ast.Call) and last_name(node.func) in TRANSLATIONS and node.args:
            return self.label(node.args[{'ngettext': 0, 'npgettext': 1}.get(last_name(node.func), -1)])
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) and node.func.attr == 'format':
            return self.label(node.func.value)[0], False
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Mod):
            return self.label(node.left)[0], False
        if isinstance(node, (ast.BinOp, ast.IfExp)):
            parts = (node.left, node.right) if isinstance(node, ast.BinOp) else (node.body, node.orelse)
            (one, whole), (other, also) = map(self.label, parts)
            return one + ('' if isinstance(node, ast.BinOp) else ' or ') + other, whole and also
        if isinstance(node, ast.Name) and not self.is_given(node) and (values := self.values_before(node)):
            texts = [*map(self.label, values)]
            return ' or '.join(dict.fromkeys(text for text, _ in texts)), all(whole for _, whole in texts)
        return self.code(node), False

    def values_before(self, name):
        """What a name can hold at this use of it: its last value, and those of the other branches that set it."""
        for function in reversed(self.functions):
            found = [value for one in ast.walk(function) for targets, value in [assigned(one)]
                     if value and value.end_lineno < name.lineno
                     and any(isinstance(t, ast.Name) and t.id == name.id for t in targets)]
            if found:
                last = max(found, key=lambda value: value.lineno)
                start = min((one.lineno for one in ast.walk(function) if isinstance(one, ast.If)
                             and one.lineno <= last.lineno <= one.end_lineno < name.lineno), default=last.lineno)
                return [value for value in found if value.lineno >= start]
        return [self.module.values[name.id]] if name.id in self.module.values else []

    def is_given(self, node):
        """Whether a value is the function's own parameter, so that its caller gives the text."""
        return isinstance(node, ast.Name) and any(
            isinstance(one, ast.arg) and one.arg == node.id for f in self.functions for one in ast.walk(f.args))

    @staticmethod
    def is_text(node):
        return isinstance(node, ast.JoinedStr) or any(
            isinstance(one, ast.Call) and last_name(one.func) in TRANSLATIONS for one in ast.walk(node))

    @staticmethod
    def shown(text):
        """A label without its access key's mark and the dots that say a dialog follows."""
        return text.replace('&', '').strip().removesuffix('...')

    def windows(self, node, owner, holder):
        """Records the dialogs, what is in them and the menu items. `holder` is the class they are in."""
        for child in ast.iter_child_nodes(node):
            name = owner
            if isinstance(child, (ast.ClassDef, *FUNCTIONS)):
                name = f'{owner}.{child.name}' if owner else child.name
            if isinstance(child, ast.ClassDef):
                self.dialog(child, name)
                outer, self.fields = self.fields, self.fields_of(child)
                self.windows(child, name, name)
                self.fields = outer
            elif isinstance(child, FUNCTIONS):
                self.functions.append(child)
                self.windows(child, name, holder)
                self.functions.pop()
            else:
                targets, value = assigned(child)
                relabelled = [t for t in targets if isinstance(t, ast.Attribute) and t.attr == 'Label']
                if isinstance(child, ast.Call):
                    self.window_call(child, owner or 'module', holder or owner or 'module')
                elif relabelled:
                    call = ast.copy_location(ast.Call(relabelled[0], [value], []), child)
                    self.control(holder, call, 'Button', value)
                self.windows(child, name, holder)

    def dialog(self, node, name):
        if not any(map(WINDOW.search, self.wx_names(node.name))):
            return
        titles = [value for one in node.body for targets, value in [assigned(one)]
                  if any(last_name(t) == 'title' for t in targets)]
        titles += [value for one in ast.walk(node) if isinstance(one, ast.Call) and last_name(one.func) == '__init__'
                   for value in [argument(one, None, 'title')] if value]
        shown = [f'title: {self.shown(text)}' for text, whole in map(self.label, titles) if text and whole]
        self.add('dialog', name, node, detail='; '.join([*shown, 'bases: ' + ', '.join(map(self.code, node.bases))]))

    def fields_of(self, node):
        """The name each call in a class is assigned to, and the settings saved from each name."""
        names, settings, self.sections = {}, {}, {}
        methods = {one.name: one for one in node.body if isinstance(one, FUNCTIONS)}
        for one in ast.walk(node):
            targets, value = assigned(one)
            if any(map(last_name, targets)):
                names.update((id(inner), last_name(targets[-1])) for inner in ast.walk(value)
                             if isinstance(inner, ast.Call))
            for target in targets:  # `self.config = config.conf["remote"]`
                if dotted(target) == f'self.{last_name(target)}' and (path := self.setting_path(value)):
                    self.sections[target.attr] = path
        outer = self.functions
        for function in (one for one in ast.walk(node) if isinstance(one, FUNCTIONS)):
            self.functions = [function]
            for value, targets in self.saves(function):
                if isinstance(value, ast.Call) and last_name(value.func) == 'addItem' and any(map(last_name, targets)):
                    # `self.ask = group.addItem(checkBox)`
                    names.update((id(made), last_name(targets[-1])) for item in value.args
                                 if isinstance(item, ast.Name) for made in self.values_before(item))
                if paths := [*filter(None, map(self.setting_path, targets))]:
                    for field in self.fields_in(value, methods):
                        settings.setdefault(field, set()).update(paths)
        self.functions = outer
        return names, settings

    @staticmethod
    def saves(function):
        """Each assignment's value and targets, and the condition that chooses between two fixed values."""
        for one in ast.walk(function):
            targets, value = assigned(one)
            if value:
                yield value, targets
            for branch in [*one.body, *one.orelse] if isinstance(one, ast.If) else ():
                targets, value = assigned(branch)
                if isinstance(value, ast.Constant) or re.match(r'(?!self\.)\w+\.', dotted(value) or ''):
                    yield one.test, targets

    def fields_in(self, value, methods, seen=()):
        """The fields of `self` that a value comes from, through local names and the class's own methods."""
        for one in ast.walk(value):
            if isinstance(one, ast.Name) and isinstance(one.ctx, ast.Load):
                for before in self.values_before(one):
                    if id(before) not in seen:
                        yield from self.fields_in(before, methods, (*seen, id(before)))
            elif dotted(one) != f'self.{last_name(one)}':
                continue
            elif one.attr not in methods:
                yield one.attr
            elif one.attr not in seen:
                outer, self.functions = self.functions, [methods[one.attr]]
                for returned in self.returned(methods[one.attr]):
                    yield from self.fields_in(returned, methods, (*seen, one.attr))
                self.functions = outer

    def setting_path(self, node):
        """`general.ask` for `config.conf["general"]["ask"]`, or None. A name may hold the section."""
        parts = []
        while isinstance(node, ast.Subscript):
            parts.insert(0, text_of(node.slice) or '__many__')  # as the settings file's rules call any name
            node = node.value
        if last_name(node) == 'conf':
            return '.'.join(parts)
        held = None
        if isinstance(node, ast.Name):
            held = next(filter(None, map(self.setting_path, self.values_before(node))), None)
        elif isinstance(node, ast.Attribute) and dotted(node) == f'self.{node.attr}':
            held = self.sections.get(node.attr)
        return '.'.join([held, *parts]) if held else None

    def window_call(self, node, where, holder):
        name = last_name(node.func) or ''
        receiver = last_name(node.func.value) if isinstance(node.func, ast.Attribute) else None
        for place, later in enumerate(node.args[:-1]):  # `wx.CallAfter(gui.messageBox, text, title)`
            if self.is_message(later):
                self.message(where, last_name(later), later, node.args[place + 1:], node)
        if self.is_message(node.func):
            self.message(where, name, node.func, node.args, node)
        elif any(map(WINDOW.search, self.wx_names(dotted(node.func)))):
            # A dialog of a class listed already is listed again where it is given texts of its own.
            values = [k.value for k in node.keywords if k.arg in ('title', 'caption', 'message')] + node.args
            texts = [self.label(v) for v in values if self.is_text(v) or isinstance(v, ast.Name) and any(
                map(self.is_text, self.values_before(v)))]
            if not texts and name.endswith('ProgressDialog'):
                texts = [(self.code(node), False)]
            if texts:
                self.add('message dialog', f"{where}: {name} {': '.join(text for text, _ in texts)}", node,
                         '' if all(whole for _, whole in texts) else COMPUTED)
        elif (holder if name == '__init__' else name).endswith('ActionVM') and (
                label := argument(node, None, 'displayName')):
            text, whole = self.label(label)
            self.add('menu item', f'{where}: {self.shown(text)}', node, '' if whole else COMPUTED)
        elif re.fullmatch(r'Set\w+Labels?', name) and name != 'SetItemLabel':
            for label in node.args:
                self.control(holder, node, 'Button', label)
        elif MENU_CALL.fullmatch(name) and receiver:
            self.menu_item(where, node, receiver)
        elif name == 'SetItemLabel' and node.args:
            self.add('menu item', f'{where}: {self.shown(self.label(node.args[0])[0])}', node, RUN_TIME)
        elif name in ('addLabeledControl', 'LabeledControlHelper'):
            place = int(name == 'LabeledControlHelper')
            made = argument(node, place + 1, 'wxCtrlClass')
            self.control(holder, node, last_name(made) or self.code(made), argument(node, place, 'labelText'))
        elif name == 'PathSelectionHelper':
            self.control(holder, node, 'TextCtrl and its Button', argument(node, 1, 'buttonText'))
        elif re.fullmatch(r'add(\w+)?Button', name) or name in ('Button', '_replace') and argument(node, None, 'label'):
            self.control(holder, node, 'Button')
        elif any(map(CONTROL.match, self.wx_names(dotted(node.func)))):
            self.control(holder, node, name)

    @staticmethod
    def is_message(function):
        """Whether calling `function` shows a dialog that has no class of its own."""
        owner, _, name = (dotted(function) or '').rpartition('.')
        return bool(MESSAGES.fullmatch(name) or owner == 'wx' and re.search('(Dialog|Selector)$', name)) or (
            name in ('alert', 'confirm', 'ask') and owner.endswith('MessageDialog'))

    def message(self, where, name, function, values, node):
        """A dialog made by one call, named by its message. A helper that shows its caller's text makes none."""
        # wx's own dialogs take their parent first, and Windows' message box takes its owner.
        after = int('Dialog' in name or name == 'MessageBox' and dotted(function) != 'wx.MessageBox')
        given = {keyword.arg: keyword.value for keyword in node.keywords}
        values = dict(enumerate(values))
        message = given.get('message') or given.get('displayMessage') or values.get(after)
        title = given.get('caption') or given.get('title') or given.get('titleMessage') or values.get(after + 1)
        if not node.args and not node.keywords or self.is_given(message) and (title is None or self.is_given(title)):
            return
        text, whole = self.label(message or title) if message or title else (self.code(node), False)
        self.add('message dialog', f'{where}: {name} {text}', node, '' if whole else COMPUTED,
                 f'title: {self.label(title)[0]}' if title and message else '')

    def menu_item(self, where, node, receiver):
        """A call that adds a menu item. One that adds back an item made before has neither an identifier nor a text.

        An action's item is listed where the action is given its name."""
        given = {keyword.arg: keyword.value for keyword in node.keywords}
        values = [*node.args, *given.values()]
        if not any((dotted(v) or '').startswith('wx.ID_') for v in values) and not (
                'menu' in f'{receiver}.{node.func.attr}'.lower() and any(map(self.is_text, values))):
            return
        if last_name(given.get('item')) == 'displayName':
            return
        texts = [v for v in node.args if self.is_text(v)]
        text, whole = self.label(given.get('item') or (texts or node.args[1:])[0])
        if text.strip():
            self.add('menu item', f'{where}: {self.shown(text)}', node, '' if whole else COMPUTED,
                     'a submenu' if 'SubMenu' in node.func.attr else self.label(texts[1])[0] if texts[1:] else '')

    def control(self, holder, node, made, label=None):
        """A control, named by its label, or else by what it is assigned to."""
        given = {keyword.arg: keyword.value for keyword in node.keywords}
        label = label or given.get('label') or next(filter(self.is_text, node.args), None)
        names, settings = self.fields
        field = names.get(id(node))
        standard = any((dotted(v) or '').startswith('wx.ID_') and dotted(v) != 'wx.ID_ANY'
                       for v in [*node.args, *given.values()])
        # A button such as OK has no label of its own, and a helper passes on what its caller gives.
        if self.is_given(label) or None in given or label is None and (standard or not field):
            return
        text, whole = self.label(label) if label else (field, True)
        paths = [*settings.get(field, ())]
        if path := given.get('keyPath'):
            paths.append('.'.join(text_of(part) or '' for part in getattr(path, 'elts', ())))
        saved = [f'saves {path}' for path in sorted(set(paths)) if ('setting', SETTINGS, path) in self.items]
        self.add('control', f'{holder}: {self.shown(text)}', node, '' if whole else COMPUTED,
                 '; '.join([f'a {made}', *saved]))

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
    # A second worktree's own nvda folder can be empty, so the history all worktrees share is read.
    shared = git('rev-parse', '--path-format=absolute', '--git-common-dir').decode().strip()
    archive = git(f'--git-dir={shared}/modules/nvda', 'archive', pin, '--', ':(glob)source/**/*.py',
                  ':(glob)source/**/*.pyw', ':(glob)source/**/gestures.ini')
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
