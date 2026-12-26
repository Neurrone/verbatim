"""Tests of check_rules.py: a valid case for each action, and a broken case for each check.

    python -I check_rules_test.py

prints the message each broken case gets. A broken case must get its own check's message, on its
own key, and no other. Every check in the script must have a case.
"""

import ast
import copy
import importlib.util
import pathlib
import sys
import tomllib
import unittest

HERE = pathlib.Path(__file__).resolve().parent
SCRIPT = HERE / "check_rules.py"
# `python -I` leaves this folder off the import path, so the script is loaded by its path.
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("check_rules", SCRIPT)
check = importlib.util.module_from_spec(spec)
sys.modules["check_rules"] = check
spec.loader.exec_module(check)

NOTEPAD = 'applications = ["notepad"]\n'
ANY = 'applications = "any"\n'


def rule(match, action, backend="", head=NOTEPAD):
    """A file with one rule. `action` is one word in quotes, or the lines of its table."""
    word = action.startswith('"')
    return "\n".join([
        head, "[[rules]]", 'id = "a"',
        f'backend = "{backend}"' if backend else "",
        f"action = {action}" if word else "",
        "[rules.match]", match,
        "" if word else f"[rules.action]\n{action}",
    ])


def control(match, action='clear = "name"', backend=""):
    return rule(match, action, backend)


ROLE = 'role = "pane"'
FOCUS = 'kind = "focus"\n'

VALID = {
    "read-with": rule('window-class = "SysListView32"\nwindows-version.at-least = 22000', 'read-with = "msaa"'),
    "read-class-as, a fixed name for a raw class": rule('raw-window-class = "TEdit"\ncontrol-id = 3', 'read-class-as = "Edit"', head=ANY),
    "read-class-as, a fixed name for an unwrapped class": rule('unwrapped-window-class = ["TEdit", "TMemo"]', 'read-class-as = "Edit"', head=ANY),
    "read-class-as, a part": rule('raw-window-class.prefix = "WindowsForms"', 'read-class-as = { after = ".", before = ".app." }', head=ANY),
    "refuse, a focus": rule(FOCUS + ROLE + '\nfocus-inside = false\nnot.current-focus.states = "focused"\nancestor.role = "list"', '"refuse"', "msaa"),
    "refuse, every kind": rule('kind = "any"\nwindow-class = "x"', '"refuse"'),
    "refuse, a change": rule('kind = ["name-change", "value-change"]\nproperty = ["name", "range-value"]\nname.prefix = ["a", "b"]\nname.contains = "c"\nprevious.previous.role = "tab"', '"refuse"', "uia"),
    "silent": rule('kind = ["focus", "foreground", "menu-start"]\nrole = "pane"\nname.missing = true', '"silent"', "msaa"),
    "silent-in-speech, both backends": rule('kind = ["focus", "foreground"]\nname.blank = true\nparent.role = "list"', '"silent-in-speech"'),
    "use-inner-window": rule(FOCUS + 'window-class.prefix = "bosa_sdm"\nobject-id = [-4, 21]\nstates = "focused"', '"use-inner-window"', "msaa", ANY),
    "accept, a kind of one backend": rule('kind = "show"\nis-window-content = true', '"accept"', "msaa"),
    "refuse, by an object the program numbers": rule('kind = "show"\nobject-id = [-4, 21]\nchild-id = 0', '"refuse"', "msaa"),
    "refuse, by a name a UI Automation focus carries": rule(FOCUS + 'name = "a"\nsupports = "text"', '"refuse"', "uia"),
    "accept": rule('kind = "notification"\nactivity = "a"', '"accept"', "uia", ANY),
    "accept, both backends": rule('kind = "alert"\nwindow-class = "a"', '"accept"'),
    "trust-focus": rule(FOCUS + ROLE + '\nchild.states.any-of = ["focused", "selected"]', '"trust-focus"', "msaa"),
    "allow-repeat": rule(FOCUS + ROLE, '"allow-repeat"'),
    "set": control(ROLE, 'set.role = "editable-text"\nset.name = { from = "automation-id" }\nset.value = "x"\nset.description = "y"\nset.presentation = "content"', "uia"),
    "set, a text of the module and of another control": control(ROLE, 'set.name = { message = "a" }\nset.value = { from = "first-child.value" }\nset.level = 2\nset.announced-as-container = false'),
    "set, a level from a text": control(ROLE, 'set.level = { from = "value" }\nclear = "value"'),
    "set, a level beside a cleared position": control(ROLE, 'set.level = 2\nclear = "position"'),
    "set and transform of one property": control(ROLE, 'set.value = { from = "description" }\ntransform.value = "strip-ampersand"'),
    "attributes": control('attributes.tag = ["ul", "ol"]\nattributes.xml-roles.has-word = "treegrid"', backend="msaa"),
    "clear": control(ROLE, 'clear = ["name", "value", "description", "position"]'),
    "transform": control(ROLE, 'transform.name = "strip-ampersand"\ntransform.value = "strip-ampersand"\ntransform.description = "trim"'),
    "add-states and remove-states": control(ROLE, 'add-states = "checked"\nremove-states = ["busy", "offscreen"]'),
    "add-behaviours and remove-behaviours": control(ROLE, 'add-behaviours = "row-navigation"\nremove-behaviours = ["progress-bar"]'),
    "three of not and any-of, and all-of between them": control(ROLE + '\nnot.any-of = [{ all-of = [{ name = "a" }, { not.all-of = [{ value = "b" }] }] }, { name = "c" }]'),
    "redirect-focus": control(ROLE, 'redirect-focus = "active-child"'),
    "redirect-focus, the first child": control(ROLE, 'redirect-focus = "first-child"'),
    "child-count, of the control and of relatives": control(ROLE + "\nchild-count = 0\nparent.child-count = 999\nparent.not.child-count = 1"),
    "child-count of a focus before it is accepted": rule(FOCUS + ROLE + '\nchild-count = 1\nancestor.child-count = 1\ncurrent-focus.role = "list"\ncurrent-focus.child-count = 2', '"refuse"', "msaa"),
    "three steps to a relative, the last of them missing or not": control(ROLE + '\nany-of = [{ first-child.next.first-child.role = "scroll-bar" }, { parent.parent.parent.missing = false }]'),
    "three steps from a control at an event's turn": rule('kind = "name-change"\nrole = "pane"\nparent.parent.parent.role = "list"', '"refuse"', "uia"),
    "what only looks like a brace after a relative": control('role = "pane" # parent = { role = "list" }\nname = "child = { a }"\nany-of = [{ states.any-of = ["busy"] }, { name = "not = { a }" }]\ndescription = \'next = { a }\''),
    "redirect-focus, an ancestor": control(ROLE + '\nancestor.role = "menu"\nancestor.not.any-of = [{ states = "invisible" }, { name.blank = true }]', 'redirect-focus = "ancestor"'),
    "redirect-focus, an ancestor by facts of one backend": control(ROLE + '\nancestor.control-type = "Menu"\nancestor.supports = "selection"', 'redirect-focus = "ancestor"', "uia"),
    "a read named beside what identifies the control": control('any-of = [{ role = "pane", last-child.role = "list" }, { value = "b" }]'),
    "a read inside a denial that says which controls": control('window-class = "a"\nnot.all-of = [{ role = "cell" }, { previous.role = "cell" }]'),
    "a denied fact of a relative that the other interface may read": control(ROLE + '\nnot.parent.automation-id = "a"', backend="uia"),
    "no child, and no first child": control(ROLE + '\nany-of = [{ child-count = 0 }, { first-child.missing = true }]', backend="uia"),
    "groups": control('any-of = [{ role = "pane" }, { all-of = [{ name = "a" }, { not.value = "b" }] }]'),
    "patterns": control('role = "list"\nsupports.all-of = ["value", "text"]\nnot.supports = "selection"', backend="uia"),
    "missing": control('role = "pane"\nany-of = [{ value.missing = true }, { next.missing = true }]\nparent.parent.missing = true'),
    "any application, found in each branch": rule('any-of = [{ window-class = "a" }, { framework = "WPF" }]', 'clear = "name"', "uia", ANY),
    "declarations alone": NOTEPAD + "sleep-mode = true\ntyping-echo = false",
    "a collection": f'[[file]]\n{NOTEPAD}[[file.rules]]\nid = "a"\nmatch.role = "pane"\naction.clear = "name"\n'
                    '[[file]]\napplications = ["calc"]\n[[file.rules]]\nid = "a"\nmatch.role = "pane"\naction.clear = "name"\n',
}

# What it shows, the check, the key it must name, the file.
BROKEN = [
    # The file
    ("not TOML", "toml", "", "rules = ["),
    ("the same action key twice", "toml", "", control(ROLE, 'clear = "name"\nclear = "value"')),
    ("unknown key of the file", "unknown-file-key", "component", 'component = "a"\n' + control(ROLE)),
    ("a key of the browse phase", "unknown-file-key", "browse-mode", 'browse-mode = "off"\n' + control(ROLE)),
    ("no applications", "applications", "applications", rule(ROLE, 'clear = "name"', head="")),
    ("one program not in a list", "applications", "applications", rule(ROLE, 'clear = "name"', head='applications = "notepad"')),
    ("no program in the list", "applications", "applications", rule(ROLE, 'clear = "name"', head="applications = []")),
    ("a program with .exe", "applications", "applications", rule(ROLE, 'clear = "name"', head='applications = ["Notepad.EXE"]')),
    ("any in a list", "applications", "applications", rule(ROLE, 'clear = "name"', head='applications = ["any"]')),
    ("a program that is no text", "applications", "applications", rule(ROLE, 'clear = "name"', head="applications = [1]")),
    ("sleep mode that is not true or false", "declaration", "sleep-mode", NOTEPAD + 'sleep-mode = "on"'),
    ("typing echo that is not true or false", "declaration", "typing-echo", NOTEPAD + "typing-echo = 1"),
    ("sleep mode for every program", "declaration", "sleep-mode", ANY + "sleep-mode = true"),
    ("rules as one table", "rules-form", "rules", NOTEPAD + '[rules]\nid = "a"'),
    ("a collection with keys beside its files", "collection", "file", 'x = 1\n[[file]]\napplications = "any"'),
    ("a collection written as one table", "collection", "file", '[file]\napplications = "any"'),
    # The rule
    ("no id", "no-id", "id", control(ROLE).replace('id = "a"', "")),
    ("an empty id", "no-id", "id", control(ROLE).replace('id = "a"', 'id = ""')),
    ("an id twice", "same-id", "id", control(ROLE) + "\n" + control(ROLE).replace(NOTEPAD, "")),
    ("unknown key of a rule", "unknown-rule-key", "reason", control(ROLE).replace('id = "a"', 'id = "a"\nreason = "b"')),
    ("a fact beside the match", "unknown-rule-key", "role", control(ROLE).replace('id = "a"', 'id = "a"\nrole = "pane"')),
    ("unknown backend", "unknown-backend", "backend", control(ROLE, backend="java")),
    ("a backend on a window rule", "window-backend", "backend", rule('window-class = "a"', 'read-with = "uia"', "uia")),
    ("no match", "no-match", "match", NOTEPAD + '[[rules]]\nid = "a"\naction.clear = "name"'),
    ("no action", "no-action", "action", NOTEPAD + '[[rules]]\nid = "a"\nmatch.role = "pane"'),
    ("an action below the match", "below-match", "match.action", NOTEPAD + '[[rules]]\nid = "a"\n[rules.match]\nrole = "pane"\naction = "refuse"'),
    ("a backend below the match", "below-match", "match.backend", control(ROLE + '\nbackend = "uia"')),
    ("an id below the match", "below-match", "match.id", control(ROLE + '\nid = "a"').replace('id = "a"', "", 1)),
    ("a backend below the action", "below-match", "action.backend", control(ROLE, 'clear = "name"\nbackend = "uia"')),
    ("an any-application rule that names no class", "not-findable", "match", rule(ROLE, 'clear = "name"', head=ANY)),
    ("... only on a relative", "not-findable", "match", rule(ROLE + '\nparent.window-class = "a"', 'clear = "name"', head=ANY)),
    ("... only in a denial", "not-findable", "match", rule('not.window-class = "a"', 'clear = "name"', head=ANY)),
    ("... only in one of two branches", "not-findable", "match", rule('any-of = [{ window-class = "a" }, { role = "pane" }]', 'clear = "name"', head=ANY)),
    ("... only as missing", "not-findable", "match", rule('parent-window-class.missing = true', 'clear = "name"', head=ANY)),
    # The kind
    ("no kind", "no-kind", "match.kind", rule(ROLE, '"refuse"')),
    ("a kind only inside a group", "no-kind", "match.kind", rule('any-of = [{ kind = "focus" }, { kind = "alert" }]', '"refuse"')),
    ("silent on another event", "action-kind", "match.kind", rule('kind = ["focus", "name-change"]', '"silent"')),
    ("silent on every event", "action-kind", "match.kind", rule('kind = "any"', '"silent"')),
    ("trust-focus on another event", "action-kind", "match.kind", rule('kind = "alert"', '"trust-focus"')),
    ("allow-repeat on another event", "action-kind", "match.kind", rule('kind = "value-change"', '"allow-repeat"')),
    ("silent-in-speech on another event", "action-kind", "match.kind", rule('kind = "value-change"', '"silent-in-speech"')),
    ("use-inner-window on another event", "action-kind", "match.kind", rule('kind = "foreground"', '"use-inner-window"', "msaa")),
    ("use-inner-window in both backends", "inner-window", "backend", rule(FOCUS + ROLE, '"use-inner-window"')),
    ("a kind of one backend with none written", "kind-backend", "match.kind", rule('kind = "show"', '"accept"')),
    ("a kind the backend never sends", "kind-backend", "match.kind", rule('kind = "notification"', '"refuse"', "msaa")),
    ("a property of another kind", "property-kind", "match.property", rule('kind = "name-change"\nproperty = ["name", "value"]', '"refuse"', "uia")),
    ("a kind none of whose properties is named", "property-kind", "match.property", rule('kind = ["name-change", "state-change"]\nproperty = "name"', '"refuse"', "uia")),
    # Names
    ("unknown fact", "unknown-fact", "match.roll", control('roll = "pane"')),
    ("unknown fact in a relative in a group", "unknown-fact", "match.any-of[2].parent.klass", control('any-of = [{ role = "pane" }, { role = "list", parent.klass = "a" }]')),
    ("unknown role", "unknown-value", "match.role", control('role = "client"')),
    ("unknown state", "unknown-value", "match.states", control('states = "ticked"')),
    ("unknown event kind", "unknown-value", "match.kind", rule('kind = ["focus", "focused"]', '"refuse"')),
    ("a caret event", "unknown-value", "match.kind", rule('kind = ["focus", "caret-move"]', '"refuse"')),
    ("unknown property", "unknown-value", "match.property", rule('kind = "name-change"\nproperty = "title"', '"refuse"', "uia")),
    ("unknown presentation", "unknown-value", "match.presentation", control('presentation = "table"')),
    ("unknown control type", "unknown-value", "match.control-type", control('control-type = "combo-box"', backend="uia")),
    ("unknown pattern", "unknown-value", "match.supports", control('supports = "grid"', backend="uia")),
    ("unknown name in missing", "unknown-fact", "match.names", control('names.missing = true')),
    ("missing on a fact that is true or false", "missing-name", "match.focus-inside.missing", rule(FOCUS + ROLE + '\nfocus-inside.missing = true', '"refuse"', "msaa")),
    # The matchers' forms
    ("a match that is no table", "match-not-table", "match.parent", control(ROLE + '\nparent = "pane"')),
    ("an empty match", "empty-match", "match", control("")),
    ("an empty relative", "empty-match", "match.parent", control(ROLE + "\nparent = {}")),
    ("a plain list of states", "plain-list", "match.states", control('states = ["focused", "selected"]')),
    ("a plain list of patterns", "plain-list", "match.supports", control('supports = ["value", "text"]', backend="uia")),
    ("a group that is no list", "group-not-list", "match.any-of", control('any-of = { role = "pane" }')),
    ("a list of names that is no list", "group-not-list", "match.states.any-of", control('states.any-of = "focused"')),
    ("an empty list", "empty-list", "match.role", control("role = []")),
    ("a regular expression", "unknown-test", "match.name.regex", control('name.regex = "a.*"')),
    ("not after what it denies", "not-after", "match.states.not", control('states.not = "focused"')),
    ("all-of on a fact with one value", "all-of-single", "match.role.all-of", control('role.all-of = ["pane", "list"]')),
    ("prefix on a number", "test-type", "match.control-id.prefix", control('control-id.prefix = "1"')),
    ("prefix on a role", "test-type", "match.role.prefix", control('role.prefix = "tab"')),
    ("below on a text", "test-type", "match.name.below", control("name.below = 3")),
    ("a number for a text", "wrong-type", "match.name", control("name = 3")),
    ("a text for a number", "wrong-type", "match.control-id", control('control-id = "10021"')),
    ("a fraction for a version", "wrong-type", "match.windows-version.below", control("windows-version.below = 10.10")),
    ("a number for a program's version", "wrong-type", "match.application-version.at-least", control("application-version.at-least = 16")),
    ("a text for Windows' version", "wrong-type", "match.windows-version", control('windows-version = "10.0.26100"')),
    ("attributes that are no table", "wrong-type", "match.attributes", control('attributes = "tag"', backend="msaa")),
    ("a number for an attribute", "wrong-type", "match.attributes.level", control("attributes.level = 1", backend="msaa")),
    ("an empty prefix", "text-test", "match.name.prefix", control('name.prefix = ""')),
    ("two words for one", "text-test", "match.attributes.class.has-word", control('attributes.class.has-word = "a b"', backend="msaa")),
    ("a missing name in both backends", "never-missing", "match.name.missing", control('name.missing = true')),
    ("a missing class name in UI Automation", "never-missing", "match.uia-class-name.missing", control('uia-class-name.missing = true', backend="uia")),
    ("a missing role", "missing-name", "match.role.missing", control('role.missing = true')),
    ("a blank role", "blank-type", "match.role.blank", control('role.blank = true')),
    ("a blank current focus", "absence-first", "match.current-focus.blank", control('current-focus.blank = true')),
    ("a fact that not every kind has", "fact-action", "match.uia-class-name", rule('kind = "any"\nuia-class-name = "a"', '"refuse"', "uia")),
    ("children read of every control in a window", "costly", "match.child", control('window-class = "EXCEL7"\nchild.role = "data-grid"', backend="uia")),
    ("... of every control but some", "costly", "match.child", control('not.role = "cell"\nchild.role = "table"')),
    ("... in one entry that does not say which controls", "costly", "match.any-of[2].next", control('any-of = [{ role = "pane" }, { next.role = "pane" }]')),
    ("... by a pattern read on demand", "costly", "match.supports", control('supports = "table"', backend="uia")),
    ("... said only inside a denial beside the read", "costly", "match.next", control('not.role = "cell"\nnext.role = "pane"')),
    ("... before a focus is accepted", "costly", "match.child", rule(FOCUS + 'window-class = "a"\nchild.role = "pane"', '"refuse"', "msaa")),
    ("... by a copied text", "costly", "action.set", control('window-class = "a"', 'set.name = { from = "next.name" }')),
    ("the window's content by its ids", "content-by-ids", "match.object-id", rule('kind = "show"\nobject-id = -4\nchild-id = 0', '"refuse"', "msaa")),
    ("a runtime id", "unknown-fact", "match.runtime-id", control('runtime-id = "1"', backend="uia")),
    ("a text for true", "wrong-type", "match.focus-inside", rule(FOCUS + ROLE + '\nfocus-inside = "yes"', '"refuse"', "msaa")),
    ("a list for true", "wrong-type", "match.focus-inside", rule(FOCUS + ROLE + "\nfocus-inside = [true, false]", '"refuse"', "msaa")),
    ("four steps of relatives", "too-deep", "match.parent.parent.parent.parent", control(ROLE + '\nparent.parent.parent.parent.role = "pane"')),
    ("a fourth step in missing", "too-deep", "match.parent.next.first-child.next", control(ROLE + '\nparent.next.first-child.next.missing = true')),
    ("a wrong name three steps away, in a list", "unknown-value", "match.any-of[2].first-child.next.first-child.role", control(ROLE + '\nany-of = [{ child-count = 1 }, { first-child.next.first-child.role = "scrollbar" }]')),
    ("a name with a dot, which is one name and no relative", "unknown-fact", 'match."parent.role"', control(ROLE + '\n"parent.role" = "list"')),
    ("an attribute with a dot in its name", "wrong-type", 'match.attributes."a.b"', control('attributes."a.b" = 1', backend="msaa")),
    ("a relative with a brace", "braces", "parent", control(ROLE + '\nparent = { role = "list" }')),
    ("a relative with a brace after dots, in a list", "braces", "next", control(ROLE + '\nany-of = [{ parent.next={role = "list"} }]')),
    ("a count beside nothing that says which controls", "costly", "match.child-count", control('window-class = "QWidget"\nchild-count = 1')),
    ("a count of an ancestor beside nothing that says which", "costly", "match.ancestor.child-count", rule(FOCUS + 'ancestor.child-count = 1', '"refuse"', "msaa")),
    ("a count that is no number", "wrong-count", "match.child-count", control(ROLE + '\nchild-count = "1"')),
    ("a count below nothing", "wrong-count", "match.child-count", control(ROLE + "\nchild-count = -1")),
    ("a count of as many children as are looked at", "wrong-count", "match.child-count", control(ROLE + "\nchild-count = 1000")),
    ("a count that is not exact", "wrong-count", "match.child-count", control(ROLE + "\nchild-count.at-least = 2")),
    ("several counts", "wrong-count", "match.child-count", control(ROLE + "\nchild-count = [1, 2]")),
    ("a missing count", "missing-name", "match.child-count.missing", control(ROLE + '\nchild-count.missing = true')),
    ("a count on a UI Automation focus", "fact-action", "match.child-count", rule(FOCUS + ROLE + "\nchild-count = 1", '"refuse"', "uia")),
    ("a count in a window rule", "fact-action", "match.child-count", rule("child-count = 1", 'read-with = "uia"')),
    ("an event's fact in a relative", "fact-in-relative", "match.parent.kind", rule('kind = "alert"\nrole = "pane"\nparent.kind = "alert"', '"refuse"')),
    ("a focus's fact in a relative", "fact-in-relative", "match.ancestor.focus-inside", rule(FOCUS + "ancestor.focus-inside = true", '"refuse"', "msaa")),
    # The backend
    ("a UI Automation fact in both backends", "fact-not-shared", "match.automation-id", control('automation-id = "a"')),
    ("... on a relative", "fact-not-shared", "match.parent.framework", control(ROLE + '\nparent.framework = "WPF"')),
    ("... in missing", "fact-not-shared", "match.automation-id", control('automation-id.missing = true')),
    ("a focus fact in both backends", "fact-not-shared", "match.is-current-focus", rule(FOCUS + "is-current-focus = true", '"refuse"')),
    ("a UI Automation fact in MSAA", "fact-backend", "match.uia-class-name", control('uia-class-name = "a"', backend="msaa")),
    ("an MSAA fact in UI Automation", "fact-backend", "match.object-id", rule('kind = "alert"\nobject-id = -4', '"refuse"', "uia")),
    # The action and its moment
    ("a control's fact in a window rule", "fact-action", "match.role", rule('window-class = "a"\nrole = "pane"', 'read-with = "uia"')),
    ("a relative in a window rule", "fact-action", "match.parent", rule('parent.window-class = "a"', 'read-with = "uia"')),
    ("a kind in a control rule", "fact-action", "match.kind", control(FOCUS + ROLE)),
    ("a property on a focus", "fact-action", "match.property", rule('kind = ["focus", "name-change"]\nproperty = "name"', '"refuse"', "uia")),
    ("an activity on a change", "fact-action", "match.activity", rule('kind = "name-change"\nactivity = "a"', '"refuse"', "uia")),
    ("a focus fact on another event", "fact-action", "match.focus-inside", rule('kind = "show"\nrole = "pane"\nfocus-inside = true', '"refuse"', "msaa")),
    ("an accept by what only a read tells", "fact-action", "match.role", rule(FOCUS + ROLE, '"accept"', "msaa")),
    ("a relative of the current focus", "relative-of-focus", "match.current-focus.parent", rule(FOCUS + ROLE + '\ncurrent-focus.parent.role = "pane"', '"refuse"', "msaa")),
    ("... that is missing", "relative-of-focus", "match.current-focus.parent", rule(FOCUS + ROLE + '\ncurrent-focus.parent.missing = true', '"refuse"', "msaa")),
    ("a focus fact after acceptance", "fact-action", "match.is-current-focus", rule(FOCUS + "is-current-focus = true", '"silent"', "msaa")),
    ("a name before acceptance", "fact-action", "match.name", rule(FOCUS + 'name = "a"', '"refuse"', "msaa")),
    ("a description on a UI Automation focus", "fact-action", "match.description", rule(FOCUS + 'description = "a"', '"refuse"', "uia")),
    ("a state on a UI Automation focus", "fact-action", "match.states", rule(FOCUS + 'states = "busy"', '"refuse"', "uia")),
    ("a role on a UI Automation foreground", "fact-action", "match.role", rule('kind = "foreground"\nrole = "pane"', '"refuse"', "uia")),
    ("... on an ancestor", "fact-action", "match.ancestor.value", rule(FOCUS + 'ancestor.value = "a"', '"trust-focus"', "msaa")),
    ("a relative on a UI Automation focus", "fact-action", "match.ancestor", rule(FOCUS + 'ancestor.role = "list"', '"refuse"', "uia")),
    ("... with no backend", "fact-action", "match.ancestor", rule(FOCUS + 'ancestor.role = "list"', '"refuse"')),
    ("the committed focus on a UI Automation focus", "fact-action", "match.current-focus", rule(FOCUS + 'current-focus.role = "list"', '"refuse"')),
    ("a parent on an MSAA focus", "fact-action", "match.parent", rule(FOCUS + 'parent.role = "list"', '"refuse"', "msaa")),
    ("accept, with a role on an MSAA alert", "fact-action", "match.role", rule('kind = "alert"\nrole = "pane"', '"accept"')),
    ("a fourth of not and any-of", "too-nested", "match.not.any-of[1].not.any-of", control(ROLE + '\nnot.any-of = [{ not.any-of = [{ name = "a" }, { name = "b" }] }]')),
    ("a fourth of them inside a relative", "too-nested", "match.not.any-of[1].not.parent.not", control(ROLE + '\nnot.any-of = [{ not.parent.not.role = "list" }]')),
    ("accept, with a state on a UI Automation selection", "fact-action", "match.states", rule('kind = "selection"\nstates = "selected"', '"accept"', "uia")),
    ("the selection pattern on a focus", "pattern-at-join", "match.supports", rule(FOCUS + ROLE + '\nsupports = "selection"', '"refuse"', "uia")),
    # The class
    ("the unwrapped class in a control rule", "unwrapped-class", "match.unwrapped-window-class", control('unwrapped-window-class = "a"')),
    ("the unwrapped class where a part is taken", "unwrapped-class", "match.unwrapped-window-class", rule('raw-window-class = "a"\nunwrapped-window-class = "b"', 'read-class-as = { after = ":" }')),
    ("another fact where a part is taken", "part-needs-raw", "match.windows-version", rule('raw-window-class = "a"\nwindows-version = 1', 'read-class-as = { after = ":" }')),
    ("the class while it is decided", "class-of-itself", "match.window-class", rule('raw-window-class = "a"\nwindow-class = "b"', 'read-class-as = "Edit"')),
    ("the parent's class while classes are decided", "class-of-itself", "match.parent-window-class", rule('raw-window-class = "a"\nparent-window-class = "b"', 'read-class-as = "Edit"')),
    ("a class rename that names no class", "class-step", "match", rule("control-id = 1", 'read-class-as = "Edit"')),
    ("a class rename at two steps", "class-step", "match", rule('raw-window-class = "a"\nunwrapped-window-class = "b"', 'read-class-as = "Edit"')),
    # The action's form
    ("unknown action", "unknown-action", "action", rule(FOCUS, '"ignore"')),
    ("unknown change", "unknown-action", "action.rename", control(ROLE, 'rename = "a"')),
    ("two actions on an event", "several-actions", "action", rule(FOCUS, "").replace("[rules.match]", 'action = ["refuse", "silent"]\n[rules.match]').replace("[rules.action]", "")),
    ("two actions on a window", "several-actions", "action", rule('raw-window-class = "a"', 'read-with = "uia"\nread-class-as = "Edit"')),
    ("a window's and a control's action", "mixed-actions", "action", rule('window-class = "a"', 'read-with = "uia"\nclear = "name"')),
    ("an event's action as a table", "action-form", "action.refuse", rule(FOCUS, "refuse = true")),
    ("a control's action as one word", "action-form", "action", rule(ROLE, '"clear"')),
    ("an empty action", "action-form", "action", control(ROLE, "")),
    ("read-with another interface", "action-value", "action.read-with", rule('window-class = "a"', 'read-with = "java"')),
    ("a class part with an unknown mark", "action-value", "action.read-class-as.until", rule('raw-window-class = "a"', 'read-class-as = { after = ":", until = "." }')),
    ("an empty mark", "action-value", "action.read-class-as.after", rule('raw-window-class = "a"', 'read-class-as = { after = "" }')),
    ("an empty class", "action-value", "action.read-class-as", rule('raw-window-class = "a"', 'read-class-as = ""')),
    ("set, an unknown property", "unknown-property", "action.set.states", control(ROLE, 'set.states = "busy"')),
    ("transform, a property it cannot change", "unknown-property", "action.transform.role", control(ROLE, 'transform.role = "trim"')),
    ("set, an unknown role", "action-value", "action.set.role", control(ROLE, 'set.role = "edit"')),
    ("set, an unknown presentation", "action-value", "action.set.presentation", control(ROLE, 'set.presentation = "none"')),
    ("set, a number for a name", "action-value", "action.set.name", control(ROLE, "set.name = 1")),
    ("an unknown transform", "action-value", "action.transform.name", control(ROLE, 'transform.name = "upper-case"')),
    ("clear, an unknown property", "action-value", "action.clear", control(ROLE, 'clear = "role"')),
    ("an unknown state to add", "action-value", "action.add-states", control(ROLE, 'add-states = "ticked"')),
    ("an unknown behaviour", "action-value", "action.add-behaviours", control(ROLE, 'add-behaviours = "list"')),
    ("an unknown target", "control-path", "action.redirect-focus", control(ROLE, 'redirect-focus = "nxt"')),
    ("an ancestor the match does not look for", "not-found", "action.redirect-focus", control(ROLE, 'redirect-focus = "ancestor"')),
    ("a kind in a group beside the one at the top", "kind-in-group", "match.not.kind", rule('kind = "any"\nnot.kind = "alert"', '"refuse"')),
    ("a file of comments alone", "applications", "applications", "# Nothing here is a rule."),
    ("missing before what it tests", "absence-first", "match.missing", control(ROLE + '\nmissing = "next"')),
    ("a missing child", "missing-twin", "match.child.missing", control(ROLE + '\nchild.missing = true')),
    ("not over two facts", "not-several", "match.not", control('not.role = "pane"\nnot.name = "a"')),
    ("not over two facts of a parent, a line for each", "not-several", "match.not.parent", control(ROLE + '\nnot.parent.role = "pane"\nnot.parent.name = "a"')),
    ("not over two tests of a text", "not-several", "match.not", control('not.name.prefix = "a"\nnot.name.contains = "b"')),
    ("not after an attribute", "not-after", "match.attributes.tag.not", control('attributes.tag.not = "ul"', backend="msaa")),
    ("a text's test in a brace", "braces", "name", control('name = { prefix = "a" }')),
    ("a denial with a brace, in a list", "braces", "not", control('any-of = [{ not = { role = "pane" } }, { name = "a" }]')),
    ("an attribute with a brace", "braces", "attributes", control('attributes = { tag = "ul" }', backend="msaa")),
    ("a section in a match", "section", "match.parent", control(ROLE + '\n[rules.match.parent]\nrole = "list"')),
    ("a path written as a text", "path-as-text", "action.set.name", control(ROLE, 'set.name = "previous.name"')),
    ("a redirect that names nothing", "action-value", "action.redirect-focus", control(ROLE, "redirect-focus = {}")),
    ("a copy of an unknown fact", "copy-source", "action.set.name", control(ROLE, 'set.name = { from = "help-text" }')),
    ("a copy of itself", "copy-source", "action.set.name", control(ROLE, 'set.name = { from = "name" }')),
    ("a copy of a fact not shared", "copy-source", "action.set.name", control(ROLE, 'set.name = { from = "automation-id" }')),
    ("one property set and cleared", "changed-twice", "action.clear", control(ROLE, 'set.name = "a"\nclear = "name"')),
    ("both kinds of edit field", "two-editable", "action.add-behaviours", control(ROLE, 'add-behaviours = ["editable-text", "editable-text-without-selection-events"]')),
    ("a program with .bin", "applications", "applications", rule(ROLE, 'clear = "name"', head='applications = ["soffice.bin"]')),
    ("an empty name", "action-value", "action.set.name", control(ROLE, 'set.name = ""')),
    ("an empty message", "action-value", "action.set.name", control(ROLE, 'set.name = { message = "" }')),
    ("a level below 1", "action-value", "action.set.level", control(ROLE, "set.level = 0")),
    ("a level from a description", "copy-source", "action.set.level", control(ROLE, 'set.level = { from = "description" }')),
    ("a container that is not true or false", "action-value", "action.set.announced-as-container", control(ROLE, 'set.announced-as-container = "no"')),
    ("a copy from any ancestor", "not-found", "action.set.name", control(ROLE, 'set.name = { from = "ancestor.name" }')),
    ("two texts joined", "action-value", "action.set.name", control(ROLE, 'set.name = { from = "name", and = "value" }')),
    ("one state added and removed", "changed-twice", "action.remove-states", control(ROLE, 'add-states = "busy"\nremove-states = "busy"')),
    ("one name twice in a list", "changed-twice", "action.clear", control(ROLE, 'clear = ["name", "name"]')),
]

def mistakes(text):
    return [each for each in check.check_text("test", text)[0] if not each.warning]


class Tests(unittest.TestCase):
    def test_valid(self):
        for title, text in VALID.items():
            with self.subTest(title):
                self.assertEqual([str(each) for each in check.check_text("test", text)[0]], [])

    def test_every_action_has_a_valid_case(self):
        used = set()
        for text in VALID.values():
            data = tomllib.loads(text)
            for each in [r for f in data.get("file", [data]) for r in f.get("rules", [])]:
                used |= {each["action"]} if isinstance(each["action"], str) else set(each["action"])
        self.assertEqual(used, {*check.WINDOW_ACTIONS, *check.EVENT_ACTIONS, *check.CONTROL_ACTIONS})

    def test_broken(self):
        for title, code, key, text in BROKEN:
            with self.subTest(title):
                found = mistakes(text)
                print(f"{title}:")
                for each in found:
                    print(f"  {each}")
                self.assertEqual([(each.code, each.key) for each in found], [(code, key)])

    def test_every_check_has_a_broken_case(self):
        codes = set()
        for node in ast.walk(ast.parse(SCRIPT.read_text(encoding="utf-8"))):
            if not isinstance(node, ast.Call):
                continue
            called = getattr(node.func, "attr", getattr(node.func, "id", ""))
            place = {"add": 0, "Problem": 3}.get(called)
            if place is not None and len(node.args) > place and isinstance(node.args[place], ast.Constant):
                codes.add(node.args[place].value)
        self.assertGreater(len(codes), 40)
        elsewhere = {"built-in-only", "renamed-class", "unreadable", "markdown"}
        self.assertEqual(codes - elsewhere, {code for _, code, _, _ in BROKEN})

    def test_the_parser_and_this_check_agree(self):
        """On every case of the parser: whether the file loads, and what is said of its one mistake."""
        folder = HERE.parents[2] / "crates/verbatim-extension-rules/tests/integration/cases"
        for name in ("valid.txt", "broken.txt"):
            for case in (folder / name).read_text(encoding="utf-8").strip().split("\n\n"):
                title, line, *refusal = case.split("\n")
                kind, match, *action = [part.strip().replace(" ; ", "\n") for part in line.split(" |")]
                if kind != "file":
                    head = ANY if kind.startswith("any ") else NOTEPAD
                    backend = kind.removeprefix("any ")
                    text = rule(match, action[0] if action else 'clear = "name"', "" if backend == "both" else backend, head)
                else:
                    text = match
                if refusal and refusal[0].endswith("is not supported by this version of Verbatim yet"):
                    continue  # Verbatim lacks it, and the format does not.
                text = text.replace("\n# ", " # ")
                found = [each for each in check.check_tables("case", text, True, False, False)[0] if not each.warning]
                found += check.check_sections("case", text)
                said = [f"{each.key}: {each.text}" for each in found]
                # Verbatim has no texts of a module yet, so the parser does not offer them.
                said = [each.replace(', { message = "a name in locale" }', "").replace(", { message = ... }", "") for each in said]
                with self.subTest(title):
                    self.assertEqual(bool(found), bool(refusal), found)
                    if refusal and "is not valid TOML" not in refusal[0] and title != "# the tables of a collection, which only the porting files are":
                        self.assertIn(refusal[0].removeprefix("rule number 1: "), said)

    def test_an_action_only_for_built_in_rules(self):
        text = VALID["use-inner-window"]
        for installed, codes in ((False, []), (True, [("built-in-only", "action")])):
            found = check.check_text("test", text, installed=installed)[0]
            self.assertEqual([(each.code, each.key) for each in found], codes)
            block = "```toml\n" + text + "\n```\n"
            self.assertEqual([(each.code, each.key) for each in check.check_markdown("m", block, installed)[0]], codes)
        for each in VALID.values():
            if "use-inner-window" not in each:
                self.assertEqual(check.check_text("test", each, installed=True)[0], [])

    def test_braces_are_a_mistake_only_in_our_own_files(self):
        text = control(ROLE + '\nparent = { role = "list" }')
        found = check.check_text("test", text)[0]
        self.assertEqual([(each.code, each.place) for each in found], [("braces", "test, line 9")])
        self.assertEqual(check.check_text("test", text, installed=True)[0], [])

    def test_every_mistake_is_reported(self):
        text = rule('roll = "a"\nstates = ["busy", "ticked"]', 'set.role = "edit"\nclear = "role"', "java")
        self.assertEqual(
            [each.code for each in mistakes(text)],
            ["unknown-backend", "action-value", "action-value", "unknown-fact", "plain-list", "unknown-value"],
        )

    def test_a_renamed_class_is_a_warning(self):
        for name, seen in {
            "RichEdit20A": "RichEdit20", "WindowsForms10.EDIT.app.0": "Edit", "ATL:Foo": "Foo",
        }.items():
            found = check.check_text("test", control(f'window-class = "{name}"'))[0]
            self.assertEqual([(each.code, each.warning) for each in found], [("renamed-class", True)])
            self.assertIn(f'"{seen}"', found[0].text)
            self.assertEqual(check.check_text("test", control(f'window-class = "{name}"'), installed=True)[0], [])
        for name in ("WindowsForms10.app.0", "WindowsForms10..app.0", "ATL:", "WindowsForms10.EDIT", "windowsforms10.EDIT.app.0"):
            self.assertEqual(check.seen_class(name), name)
        self.assertEqual(check.seen_class("ATL:WindowsForms10.EDIT.app.0"), "WindowsForms10.EDIT.app.0")

    def test_every_kind_is_judged_for_each_backend(self):
        judged = {(each.backend, each.kind) for each in check.moments("refuse", "", ["any"])}
        self.assertEqual(judged, {(one, kind) for one, kinds in check.BACKEND_KINDS.items() for kind in kinds})

    def test_markdown(self):
        block = '```toml\n[[rules]]\nid = "a"\nmatch.role = "pane"\naction.clear = "name"\n```\n'
        self.assertEqual(check.check_markdown("m", "# A\n" + block), ([], 1))
        found = check.check_markdown("m", "# A\n\nIt is `any`.\n\n" + block)[0]
        self.assertEqual([(each.code, each.place) for each in found], [("not-findable", "m, block at line 6")])
        self.assertEqual(check.check_markdown("m", '```toml\n[[hooks]]\nhook = "a"\n```\n'), ([], 0))
        self.assertEqual([each.code for each in check.check_markdown("m", "```toml\n[[rules]]")[0]], ["markdown"])

    def test_an_unreadable_path(self):
        self.assertEqual([each.code for each in check.check_path(str(HERE / "no such file.toml"))[0]], ["unreadable"])

    def test_no_value_of_a_wrong_type_stops_the_checker(self):
        def places(value, path=()):
            yield path
            if isinstance(value, (dict, list)):
                for key, each in value.items() if isinstance(value, dict) else enumerate(value):
                    yield from places(each, (*path, key))

        for text in [*VALID.values(), *(text for _, code, _, text in BROKEN if code != "toml")]:
            data = tomllib.loads(text)
            for path in places(data):
                for wrong in (1, 1.5, True, "", "x", [], [[]], [{}], {}, {"x": {}}):
                    if path:
                        changed = copy.deepcopy(data)
                        inner = changed
                        for key in path[:-1]:
                            inner = inner[key]
                        inner[path[-1]] = wrong
                        for each in changed["file"] if isinstance(changed.get("file"), list) else [changed]:
                            if isinstance(each, dict):
                                check.check_file(check.Report("test"), each)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    unittest.main()
