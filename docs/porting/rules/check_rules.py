"""Applies the load checks of the rule file format (docs/design/extension-rules.md).

A study tool, not product code.

    python -I check_rules.py [--installed] <paths>

Each path is a rule file, a collection of [[file]] tables, or a .md file, whose ```toml blocks
that hold rules are each checked as one file. Every mistake is reported. The exit code is 1 if
there is any. Warnings do not change it. With --installed, the files are judged as an extension's, so
an action only for Verbatim's own rules is a mistake; without it, so is a brace that opens a match's fact or
relative, which our own rules write with dots.

A block of a .md file may leave out `applications`. If the text between its heading and the block
says `any` in backticks, it is checked as an any-application file.

The design gives the reason for each form.
"""

import glob
import pathlib
import re
import sys
import tomllib
from dataclasses import dataclass, field


def words(text):
    return tuple(text.split())


# --- The design's lists ---------------------------------------------------------------------

# Those the skeleton adds are included.
ROLES = words("""
window dialog pane property-page group menu-bar menu menu-item button toggle-button check-box
radio-button combo-box list list-item slider spin-button tab-control tab static-text editable-text
link tool-bar status-bar tree tree-item split-button drop-down-button menu-button graphic
progress-bar scroll-bar table row cell column-header row-header header header-item data-grid
data-item calendar tool-tip title-bar separator document application alert hotkey-field thumb
terminal ip-address animation clock drop-list dial grip indicator border whitespace math chart
diagram column character sound tree-view-button drop-down-button-grid help-balloon caret cursor
busy-indicator unknown heading paragraph block-quote section article region landmark figure
caption footnote endnote note comment suggestion definition marked-content inserted-content
deleted-content page footer form frame internal-frame text-frame embedded-object icon desktop-icon
image-map canvas shape chart-element video audio switch label box panel filler line ruler viewport
layered-pane root-pane scroll-pane split-pane glass-pane option-pane desktop-pane directory-pane
input-window edit-bar rich-edit password-edit date-editor check-menu-item radio-menu-item
tear-off-menu color-chooser file-chooser font-chooser table-body table-footer redundant-object
""")
STATES = words("""
focused focusable selected selectable checked mixed disabled read-only expanded collapsed pressed
half-pressed has-popup offscreen busy protected required invalid-entry checkable multiline visited
linked invisible editable modal autocomplete clickable on multi-selectable indeterminate draggable
dragging drop-target sorted sorted-ascending sorted-descending has-long-description has-details
has-formula has-comment has-note obscured cropped overflowing unlocked pinned iconified defunct
internal-link has-popup-dialog has-popup-grid has-popup-list has-popup-tree
""")
# The kinds each backend sends, a closed list.
BACKEND_KINDS = {
    "msaa": words("""
        focus foreground menu-start menu-end alert name-change value-change state-change
        description-change selection selection-add selection-remove selection-within show hide
        destroy live-region-change"""),
    "uia": words("""
        focus foreground menu-start alert name-change value-change state-change description-change
        item-status-change selection selection-add selection-remove live-region-change notification
        window-open tool-tip-open text-change"""),
}
KINDS = tuple(dict.fromkeys(BACKEND_KINDS["msaa"] + BACKEND_KINDS["uia"]))
FOCUS_KINDS = words("focus foreground menu-start")
# The properties whose change each kind tells.
KIND_PROPERTIES = {
    "name-change": words("name"),
    "description-change": words("help-text"),
    "item-status-change": words("item-status"),
    "value-change": words("value range-value"),
    "state-change": words("expand-state toggle-state is-enabled"),
}
PROPERTIES = sum(KIND_PROPERTIES.values(), ())
BEHAVIOURS = words("""
editable-text editable-text-without-selection-events dialog tree-view-item progress-bar
row-navigation value-from-selection value-after-list-selection position-in-description
spoken-when-shown value-after-keys
""")
TRANSFORMS = words("strip-ampersand trim")
PRESENTATIONS = words("layout content")
PATTERNS = words("value selection text table")
MOST_NESTED = 3  # of `not` and `any-of`, inside each other
PATTERNS_ON_DEMAND = words("selection table")
# UI Automation's own control type names, from Microsoft's documentation.
CONTROL_TYPES = words("""
Button Calendar CheckBox ComboBox Edit Hyperlink Image ListItem List Menu MenuBar MenuItem
ProgressBar RadioButton ScrollBar Slider Spinner StatusBar Tab TabItem Text ToolBar ToolTip Tree
TreeItem Custom Group Thumb DataGrid DataItem Document SplitButton Window Pane Header HeaderItem
Table TitleBar Separator SemanticZoom AppBar
""")

TEXT, NUMBER, VERSION, YES_NO, TABLE, COUNT = "text", "number", "version", "yes or no", "table", "count"

# Each fact's type: one of the six above, or the names it may have.
WINDOW_FACTS = {
    "window-class": TEXT,
    "raw-window-class": TEXT,
    "unwrapped-window-class": TEXT,  # Only for read-class-as with a fixed name.
    "top-level-window-class": TEXT,
    "parent-window-class": TEXT,
    "control-id": NUMBER,
    "application-version": VERSION,
    "windows-version": NUMBER,
}
CONTROL_FACTS = {
    "role": ROLES,
    "states": STATES,
    "name": TEXT,
    "value": TEXT,
    "description": TEXT,
    "presentation": PRESENTATIONS,
    "is-window-content": YES_NO,
    "child-count": COUNT,
}
UIA_FACTS = {
    "automation-id": TEXT,
    "uia-class-name": TEXT,
    "framework": TEXT,
    "provider-description": TEXT,
    "control-type": CONTROL_TYPES,
    "supports": PATTERNS,
}
MSAA_FACTS = {"attributes": TABLE}
EVENT_FACTS = {
    "kind": KINDS + ("any",),
    "property": PROPERTIES,
    "activity": TEXT,
    "object-id": NUMBER,
    "child-id": NUMBER,
}
FOCUS_FACTS = dict.fromkeys(
    words("is-current-focus in-current-focus-window focus-inside window-focused"),
    YES_NO,
)
FACTS = WINDOW_FACTS | CONTROL_FACTS | UIA_FACTS | MSAA_FACTS | EVENT_FACTS | FOCUS_FACTS
FACT_BACKEND = (
    dict.fromkeys(UIA_FACTS, "uia")
    | dict.fromkeys(("property", "activity"), "uia")
    | dict.fromkeys(("object-id", "child-id", *MSAA_FACTS), "msaa")
    | dict.fromkeys(FOCUS_FACTS, "msaa")
)
ONE_STEP = words("parent previous next first-child last-child")
RELATIVES = ONE_STEP + words("ancestor child active-child")
GROUPS = words("any-of all-of not")
TEXT_TESTS = words("prefix contains has-word")
MANY_VALUED = ("states", "supports")
ABSENCES = words("missing blank")  # Tests that stand after a fact or a control.
# What a UI Automation focus carries, beside the window's facts and `supports` with "text".
UIA_CARRIED = words("""
role control-type name uia-class-name automation-id framework provider-description
is-window-content supports
""")
# What says which controls a rule is about, so that a fact read on demand is not asked of others.
IDENTIFYING = words("""
role states name value control-type automation-id uia-class-name is-window-content presentation attributes
""")
ON_DEMAND = (*RELATIVES, "child-count", "focus-inside")
# How many steps a rule may take to a relative, `missing` ones included.
MOST_STEPS = 3
# How many other controls a rule looks at. A control with so many children may have more.
MOST_CONTROLS = 1000
# A focus has few of these and there is one focus an event, so they need no such fact.
FEW_FOR_FOCUS = words("parent ancestor")
TEXTS = words("name value description automation-id uia-class-name framework provider-description activity")
# UI Automation answers an empty text for these when a control gives none.
NEVER_MISSING_IN_UIA = tuple(each for each in TEXTS if each != "value")
MISSABLE = (*TEXTS, "parent-window-class", "application-version")
# What makes an any-application rule findable: "a class, framework, automation id or activity".
FINDABLE = words("""
window-class raw-window-class unwrapped-window-class top-level-window-class parent-window-class
uia-class-name framework automation-id activity
""")

WINDOW_ACTIONS = words("read-with read-class-as")
# Refused in an installed file.
BUILT_IN_ACTIONS = words("use-inner-window")
EVENT_ACTIONS = words("refuse silent silent-in-speech accept trust-focus allow-repeat use-inner-window")
FOCUS_ACTIONS = words("silent silent-in-speech trust-focus allow-repeat")
SET = words("role name value description presentation level announced-as-container")
TRANSFORMED = words("name value description")
CLEARED = words("name value description position")
LISTED = {
    "clear": CLEARED,
    "add-states": STATES,
    "remove-states": STATES,
    "add-behaviours": BEHAVIOURS,
    "remove-behaviours": BEHAVIOURS,
}
CONTROL_ACTIONS = ("set", "transform", *LISTED, "redirect-focus")
COPIED = words("name value description automation-id uia-class-name framework provider-description")

FILE_KEYS = words("applications sleep-mode typing-echo rules")
RULE_KEYS = words("id match action backend")

# NVDA's windowClassMap (nvda/source/NVDAObjects/window/__init__.py), for the warning about a class
# that a built-in rule renames.
RENAMED = {
    old: new
    for new, olds in {
        "Edit": """EDIT TTntEdit.UnicodeClass TMaskEdit TTntMemo.UnicodeClass TRichViewEdit
            TInEdit.UnicodeClass TInEdit TEdit TFilenameEdit TSpinEdit ThunderRT6TextBox TMemo
            TPasswordEdit THppEdit.UnicodeClass TUnicodeTextEdit.UnicodeClass TTextEdit
            TPropInspEdit TFilterbarEdit.UnicodeClass EditControl TNavigableTntMemo.UnicodeClass
            TNavigableTntEdit.UnicodeClass TAltEdit.UnicodeClass TAltEdit TDefEdit
            TAccessibleEdit TNumEdit""",
        "RichEdit20": """TRichEdit WFMAINRE RichEdit20A RichEdit20W TChatRichEdit
            TskRichEdit.UnicodeClass RichEdit20WPT TChatRichEdit.UnicodeClass TMyRichEdit
            TExRichEdit RichTextWndClass TSRichEdit TRxRichEdit TAccessibleRichEdit""",
        "RichEdit": "RICHEDIT TRichEditViewer",
        "RICHEDIT50W": "RICHEDIT60W RICHEDIT60W_WLXPRIVATE",
        "Scintilla": "ScintillaWindowImpl",
    }.items()
    for old in olds.split()
}


# --- Reports ------------------------------------------------------------------------------------


@dataclass(frozen=True)
class Problem:
    place: str
    rule: str
    key: str
    code: str
    text: str
    warning: bool = False

    def __str__(self):
        rule = f"rule {self.rule}: " if self.rule else ""
        key = f"{self.key}: " if self.key else ""
        return f"{'warning: ' if self.warning else ''}{self.place}: {rule}{key}{self.text}"


@dataclass
class Report:
    """Where mistakes go. `rule` is the rule being checked."""

    place: str
    problems: list = field(default_factory=list)
    rule: str = ""
    installed: bool = False

    def add(self, code, key, text, warning=False):
        problem = Problem(self.place, self.rule, key, code, text, warning)
        if problem not in self.problems:
            self.problems.append(problem)


def is_number(value):
    return isinstance(value, int) and not isinstance(value, bool)


def shown(value):
    if isinstance(value, dict):
        return "{ " + ", ".join(f"{key} = {shown(each)}" for key, each in value.items()) + " }" if value else "{}"
    if isinstance(value, list):
        return f"[{', '.join(map(shown, value))}]"
    return f'"{value}"' if isinstance(value, str) else str(value).lower() if isinstance(value, bool) else str(value)


def meanings():
    """NVDA's, UI Automation's and ARIA's words with this format's for the same, which the parser lists."""
    source = pathlib.Path(__file__).resolve().parents[3] / "crates/verbatim-extension-rules/src/names.rs"
    table = source.read_text(encoding="utf-8").partition("const MEANINGS")[2].partition("];")[0]
    return re.findall(r'\("([^"]+)", "([^"]+)"\)', table)


MEANINGS = meanings()


def plain(word):
    return "".join(each for each in word if each.isalnum()).lower()


def distance(a, b):
    row = list(range(len(b) + 1))
    for above, x in enumerate(a):
        following = [above + 1]
        for up, y in enumerate(b):
            following.append(min(row[up] + (x != y), row[up + 1] + 1, following[-1] + 1))
        row = following
    return row[-1]


def near(word, known):
    """The parser's `near`: the name that means the same, or the nearest, or the first that begins with the word."""
    word = word if isinstance(word, str) else ""
    same = [each for each in known if plain(word) and plain(each) == plain(word)]
    same += [name for other, name in MEANINGS if other == plain(word) and name in known]
    close = sorted((distance(word, each), each) for each in known)
    close = [each for far, each in close if far <= max(len(word) // 3, 1)]
    begun = [each for each in known if len(word) > 2 and each.startswith(word)]
    return next((f'; did you mean "{each}"?' for each in (*same, *close, *begun)), "")


def key_path(path, key):
    """A key's place as its author would write it: in quotes if it is not bare, so that its dots are no steps."""
    return f"{path}.{key}" if re.fullmatch(r"[A-Za-z0-9_-]+", key) else f'{path}."{key}"'


def near_or_all(word, known):
    """A list as short as this is shown whole when no name of it is near."""
    return near(word, known) or (f"; there are {', '.join(known)}" if len(known) <= 5 else "")


# --- What a rule may use --------------------------------------------------------------------------


@dataclass(frozen=True)
class Moment:
    """When a rule is judged, for one backend and, for an event, one kind."""

    when: str  # "window", "join", "read" (an MSAA focus, read before it is accepted) or "turn"
    backend: str = ""
    kind: str = ""

    def __str__(self):
        if self.when == "window":
            return "when the backend is chosen"
        about = f' "{self.kind}"' if self.kind else ""
        api = "UI Automation" if self.backend == "uia" else "MSAA"
        if self.when == "read":
            return f"before an {api}{about} event is accepted"
        if self.when == "join":
            return f"when an {api}{about} event arrives" if api == "MSAA" else f"when a {api}{about} event arrives"
        return f"at the {api}{about} event's turn" if self.kind else "when a control is read"

    def refuses(self, fact, steps):
        """Why this moment lacks a fact, or None. `steps` are the relatives around the fact."""
        if self.when == "window":
            return None if fact in WINDOW_FACTS else "a rule on a window sees only facts of the window"
        if fact in EVENT_FACTS and not self.kind:
            return "a rule on a control sees no fact of an event"
        if fact == "property" and self.kind not in KIND_PROPERTIES:
            return f'a "{self.kind}" event has no property; only a change has'
        if fact == "activity" and self.kind != "notification":
            return f'a "{self.kind}" event has no activity; only a notification has'
        if fact in FOCUS_FACTS and self.when != "read":
            return "it describes a focus before it is accepted, so it is not known"
        if self.when == "turn":
            return None
        if fact in WINDOW_FACTS or fact in EVENT_FACTS or fact == "is-window-content":
            return None
        if self.backend == "uia" and self.kind == "foreground":
            return "Windows tells it of a window, so only the window's facts are known"
        if self.backend == "uia":
            if fact in UIA_CARRIED:
                return None
            return "Core makes no read there, so only what the event carries is known"
        if self.when == "read":
            if fact in ("name", "value", "description", "presentation"):
                return "name, value, description and presentation are not read before an MSAA focus is accepted"
            if fact in ONE_STEP:
                return "of other controls only `ancestor`, `child` and `active-child` are known there"
            return None
        return "it is judged before any read, so only facts of the window, `object-id`, `child-id` and `is-window-content` are known"


def moments(action, backend, kinds):
    """Every moment at which a rule is judged; None if a mistake elsewhere hides it."""
    if action in WINDOW_ACTIONS:
        return [Moment("window")]
    backends = [backend] if backend else ["uia", "msaa"]
    if action == "control":
        return [Moment("turn", each) for each in backends]
    if action not in EVENT_ACTIONS or not kinds:
        return None
    result = []
    # "any" covers what each backend sends, and the kinds of one need not be sent by the other.
    pairs = (
        [(kind, one) for one in backends for kind in BACKEND_KINDS[one]]
        if "any" in kinds
        else [(kind, one) for kind in kinds for one in backends]
    )
    for kind, one in pairs:
        # A refusal of any other event is judged at the join only if its facts allow it, and at
        # the event's turn otherwise, so the turn's facts are its limit.
        at_turn = action in ("silent", "silent-in-speech") or (action == "refuse" and kind not in FOCUS_KINDS)
        is_read = one == "msaa" and kind in FOCUS_KINDS and action != "accept"
        result.append(Moment("turn" if at_turn else "read" if is_read else "join", one, kind))
    return result


# --- Matchers -----------------------------------------------------------------------------------


class MatchCheck:
    def __init__(self, report, action, fixed_class, backend, when):
        self.report = report
        self.action = action
        self.fixed_class = fixed_class  # read-class-as with a fixed name
        self.backend = backend  # "uia", "msaa", or "" if left out; None if it is wrong
        self.when = when  # the moments, or None if unknown
        self.named = set()

    def group(self, table, path, relatives=(), inside="", identified=False, nested=0):
        """A group of facts. `inside` is the relative or `current-focus` that holds it, and
        `identified` whether what is around it says which controls the rule is about. `nested` is how
        many of `not` and `any-of` hold it."""
        if not isinstance(table, dict):
            self.report.add("match-not-table", path, "must be a table of facts")
            return
        if not table:
            self.report.add("empty-match", path, "holds no fact, so it would match everything")
            return
        identified = identified or names_directly(table, identifies)
        if holds_number(table, "object-id", -4) and holds_number(table, "child-id", 0) and not any(
            holds_number(each, "object-id", -4) and holds_number(each, "child-id", 0) for each in entries(table, "all-of")
        ):
            self.report.add("content-by-ids", f"{path}.object-id", "-4 with `child-id = 0` is written `is-window-content = true`")
        for key, value in table.items():
            here = key_path(path, key)
            if not identified and self.costs(key, value, inside):
                self.report.add(
                    "costly", here,
                    "is read on demand, so the rule must also directly say which controls it is about, "
                    + by_one_of_identifying(),
                )
            deeper = nested + (key in ("not", "any-of"))
            if deeper > MOST_NESTED:
                self.report.add(
                    "too-nested", here,
                    f"stands inside {MOST_NESTED} of `not` and `any-of`, the most there may be; split the rule into several, "
                    "or write the denial in fewer",
                )
                continue
            if key in ("any-of", "all-of"):
                if not isinstance(value, list) or not value:
                    self.report.add("group-not-list", here, "must be a list of one or more tables of facts")
                    continue
                for number, each in enumerate(value, 1):
                    self.group(each, f"{here}[{number}]", relatives, inside, identified, deeper)
            elif key == "not":
                self.denies_one(value, here)
                self.group(value, here, relatives, inside, identified, deeper)
            elif key in ABSENCES:
                self.absence_first(key, value, here)
            elif key in RELATIVES:
                self.usable(key, here, relatives, inside)
                if "missing" in plain_table(value) and not isinstance(value["missing"], (str, list, dict)):
                    self.no_relative(key, value, f"{here}.missing")
                    continue
                self.group(value, here, (*relatives, key), key, identified, nested)
            elif key == "current-focus":
                self.usable(key, here, relatives, inside)
                if len(plain_table(value)) != 1 or not isinstance(value.get("missing"), bool):
                    self.group(value, here, relatives, key, identified, nested)
            elif key in FACTS:
                self.usable(key, here, relatives, inside)
                if key == "kind" and here != "match.kind" and not inside and self.when:
                    self.report.add("kind-in-group", here, "must stand at the top of the match, not in a group")
                    continue
                self.value(key, value, here)
            elif key in ("id", "backend", "action"):
                self.report.add(
                    "below-match", here,
                    f"is not a fact; the line `{key} = ...` must stand above `[rules.match]`",
                )
            else:
                known = (*FACTS, *RELATIVES, *GROUPS, "current-focus")
                self.report.add("unknown-fact", here, f"is not a fact{near(key, known)}")

    def denies_one(self, denied, here):
        """Refuses a `not` over several facts, however many steps lead to them."""
        controls = []
        while len(plain_table(denied)) == 1:
            (key, inner), = denied.items()
            if key not in RELATIVES and key != "current-focus":
                break
            controls.append(key)
            denied = inner
        table = plain_table(denied)
        several = len(table) > 1
        for key, value in table.items():
            tests = [value, *plain_table(value).values()] if key == "attributes" else [value] if key in FACTS else []
            several = several or any(len(plain_table(each)) > 1 for each in tests)
        if several:
            path = ".".join(("not", *controls))
            self.report.add(
                "not-several", ".".join((here, *controls)),
                f"holds several facts; write `{path}.any-of = [{{ ... }}, {{ ... }}]` if none of them may be true, "
                f"or `{path}.all-of = [{{ ... }}, {{ ... }}]` if they may not all be true together",
            )

    def absence_first(self, word, value, here):
        """Refuses the old order, in which `missing` or `blank` came first."""
        if isinstance(value, bool):
            if word == "blank":
                text = "is a test of a text, as in `name.blank = true`"
            elif here.endswith("current-focus.missing"):
                text = "must stand alone: any other condition on it already needs one"
            else:
                text = "stands after the fact or control it tests, as in `next.missing = true`"
        else:
            outside = []
            for each in reversed(here.split(".")[:-1]):
                if each not in RELATIVES and each != "current-focus":
                    break
                outside.insert(0, each)
            names = [each for each in plain_names(value) if isinstance(each, str)] or ["name"]
            tests = ["child-count = 0" if (word, each) == ("missing", "child") else f"{each}.{word} = true" for each in names]
            text = "stands after what it tests: " + ", ".join(f"`{'.'.join((*outside, each))}`" for each in tests)
        self.report.add("absence-first", here, text)

    def costs(self, key, value, inside):
        """Whether this read needs a fact that says which controls the rule is about."""
        if self.action in WINDOW_ACTIONS:
            return False  # Refused for another reason.
        if (inside == "current-focus" and key in RELATIVES) or (inside and key == "focus-inside"):
            return False  # The same.
        focus = self.when and all(each.kind in FOCUS_KINDS for each in self.when)
        if focus and key in FEW_FOR_FOCUS:
            return False
        return on_demand(key, value)

    def usable(self, fact, path, relatives, inside):
        """Whether the action, the backend and the moment have this fact."""
        self.named.add(fact)
        add = self.report.add
        if fact in RELATIVES and inside == "current-focus":
            add("relative-of-focus", path, f"cannot stand in `{inside}`, which holds no relative")
            return
        if fact in RELATIVES and len(relatives) >= MOST_STEPS:
            add("too-deep", path, f"is one step too many: a rule goes at most {MOST_STEPS} steps to a relative")
        if inside and (fact in EVENT_FACTS or fact in FOCUS_FACTS or fact == "current-focus"):
            add("fact-in-relative", path, f"belongs to the event, so it cannot stand in `{inside}`")
            return
        if fact == "unwrapped-window-class":
            if self.action and not self.fixed_class:
                add("unwrapped-class", path, "is only for `read-class-as` with a fixed name")
            return
        if fact in ("window-class", "parent-window-class", "top-level-window-class") and self.action == "read-class-as":
            add("class-of-itself", path, "is what `read-class-as` rules decide; use `raw-window-class` or `unwrapped-window-class`")
            return
        if self.action == "read-class-as" and not self.fixed_class and fact != "raw-window-class":
            add("part-needs-raw", path, "is not allowed: a rule taking a part of the class names only `raw-window-class`")
            return
        needs = FACT_BACKEND.get(fact)
        on_window = self.action in WINDOW_ACTIONS
        if needs and not on_window and self.backend is not None and self.backend != needs:
            if self.backend:
                add("fact-backend", path, f'is not known with `backend = "{self.backend}"`')
            else:
                add("fact-not-shared", path, f'is not a shared fact; it needs `backend = "{needs}"`')
            return
        for moment in self.when or ():
            why = moment.refuses(fact, relatives)
            if why:
                add("fact-action", path, f"cannot be used by {self.action_shown()} {moment}: {why}")
                return

    def action_shown(self):
        return "an action on a control" if self.action == "control" else f"`{self.action}`"

    def pattern_at_join(self, value, path):
        """Of the patterns, an event carries only whether the control has text."""
        for moment in self.when or ():
            if value != "text" and moment.when == "join":
                self.report.add(
                    "pattern-at-join", path,
                    f"cannot be used by {self.action_shown()} {moment}: Core makes no read there, so only what the event carries is known",
                )
                return

    def value(self, fact, value, path):
        kind = FACTS[fact]
        if self.not_after(value, fact, path):
            return
        if kind != TABLE and set(plain_table(value)) & set(ABSENCES):
            value = self.absences(fact, value, path)
            if not value:
                return
        if fact in ("window-class", "parent-window-class", "top-level-window-class"):
            self.warn_renamed(value, path)
        if kind == COUNT:
            if not is_number(value) or not 0 <= value < MOST_CONTROLS:
                self.report.add("wrong-count", path, f"must be one whole number from 0 to {MOST_CONTROLS - 1}, not {shown(value)}")
        elif kind == TABLE:
            if not isinstance(value, dict) or not value:
                self.report.add("wrong-type", path, "must be a table of attribute names, each with a test of its text")
                return
            for name, test in value.items():
                if self.not_after(test, key_path(fact, name), key_path(path, name)):
                    continue
                if set(plain_table(test)) & set(ABSENCES):
                    test = self.absences(fact, test, key_path(path, name))
                    if not test:
                        continue
                self.tests(fact, TEXT, test, key_path(path, name)) if isinstance(test, dict) else self.items(
                    fact, TEXT, test if isinstance(test, list) else [test], key_path(path, name)
                )
        elif isinstance(value, dict):
            self.tests(fact, kind, value, path)
        elif isinstance(value, list):
            if fact in MANY_VALUED:
                self.report.add("plain-list", path, f"can hold several at once, so write `{fact}.any-of = [...]` or `{fact}.all-of = [...]`")
            self.items(fact, kind, value, path)
        else:
            self.scalar(fact, kind, value, path)

    def not_after(self, value, written, path):
        """Refuses a `not` after the fact it denies. A kind cannot be denied."""
        if written == "kind" or "not" not in plain_table(value):
            return False
        self.report.add("not-after", f"{path}.not", f"stands before what it denies: write `not.{written}`")
        return True

    def is_told(self, value, path):
        """Whether some kind of the rule tells of this property; `check_kinds` sees those at the top."""
        told = [each for moment in self.when or () for each in KIND_PROPERTIES.get(moment.kind, ())]
        if told and value not in told and path != "match.property":
            self.report.add("property-kind", path, f"{shown(value)} changes with none of the rule's kinds")

    def items(self, fact, kind, value, path):
        if kind == YES_NO:
            self.report.add("wrong-type", path, "must be true or false")
        elif not value:
            self.report.add("empty-list", path, "is an empty list, which can never match")
        else:
            for each in value:
                self.scalar(fact, kind, each, path)

    def tests(self, fact, kind, table, path):
        if kind == YES_NO:
            self.report.add("wrong-type", path, "must be true or false")
            return
        if not table:
            self.report.add("empty-list", path, "holds no test")
        for test, value in table.items():
            here = f"{path}.{test}"
            if test in ("any-of", "all-of"):
                if not isinstance(value, list):
                    self.report.add("group-not-list", here, "must be a list")
                    continue
                if test == "all-of" and fact not in MANY_VALUED:
                    self.report.add("all-of-single", here, f"can never match: `{fact}` holds one value at a time")
                self.items(fact, kind, value, here)
            elif test in (*TEXT_TESTS, "at-least", "below"):
                right = (TEXT,) if test in TEXT_TESTS else (NUMBER, VERSION)
                if kind not in right:
                    self.report.add("test-type", here, f"is a test for {'text' if TEXT in right else 'numbers'}, which `{fact}` is not")
                    continue
                self.items(fact, kind, value if isinstance(value, list) else [value], here)
                for each in value if isinstance(value, list) else [value]:
                    if test in TEXT_TESTS and (each == "" or (test == "has-word" and " " in str(each))):
                        self.report.add("text-test", here, "must be one word" if each else "must not be empty, since every text would match")
            else:
                self.report.add(
                    "unknown-test", here,
                    "is not a test of a value; there are any-of, all-of, prefix, contains, has-word, at-least, below, blank and missing; a rule cannot compare two facts",
                )

    def scalar(self, fact, kind, value, path):
        add = self.report.add
        if isinstance(kind, tuple):
            if value not in kind:
                extra = ""
                if fact == "kind" and any(word in str(value) for word in ("caret", "terminal", "console")):
                    extra = "; caret, terminal and console events are not offered"
                add("unknown-value", path, f"{shown(value)} is not one of the names for `{fact}`{extra or near(value, kind)}")
            elif fact == "supports":
                self.pattern_at_join(value, path)
            elif fact == "property":
                self.is_told(value, path)
        elif kind == TEXT and not isinstance(value, str):
            add("wrong-type", path, f"must be a text, not {shown(value)}")
        elif kind == NUMBER and not is_number(value):
            add("wrong-type", path, f"must be a whole number, not {shown(value)}")
        elif kind == VERSION and not (isinstance(value, str) and re.fullmatch(r"\d+(\.\d+)*", value)):
            add("wrong-type", path, f'must be a text of numbers and dots, such as "16" or "16.0.15000", not {shown(value)}')
        elif kind == YES_NO and not isinstance(value, bool):
            add("wrong-type", path, "must be true or false")

    def no_relative(self, relative, table, path):
        written = shown(table["missing"])
        instead = {
            "child": "child-count = 0" if table["missing"] else "not.child-count = 0",
            "ancestor": f"parent.missing = {written}",
            "last-child": f"first-child.missing = {written}",
        }
        if not isinstance(table["missing"], bool):
            self.report.add("wrong-type", path, "must be true or false")
        elif relative in instead:
            self.report.add("missing-twin", path, f"is written `{instead[relative]}`")
        elif len(table) > 1:
            self.report.add("missing-twin", path, f"must stand alone: any other condition on `{relative}` already needs one")

    def absences(self, fact, table, path):
        """Checks `missing` and `blank` in a fact's value, and returns the tests beside them."""
        for word in ABSENCES:
            if word not in table:
                continue
            here = f"{path}.{word}"
            if not isinstance(table[word], bool):
                self.report.add("wrong-type", here, "must be true or false")
            elif fact == "attributes":
                pass
            elif word == "blank" and fact not in TEXTS:
                self.report.add("blank-type", here, f"`{fact}` is not a text, so it cannot be blank")
            elif word == "missing" and fact not in MISSABLE:
                self.report.add("missing-name", here, f"`{fact}` cannot be missing")
            elif word == "missing" and fact in NEVER_MISSING_IN_UIA and (
                self.backend == "uia" or (self.backend == "" and fact not in FACT_BACKEND)
            ):
                self.report.add("never-missing", here, f"is never true of `{fact}` in UI Automation, which answers an empty text; write `{fact}.blank = {shown(table[word])}`"
                    + ("" if fact in FACT_BACKEND else ', or `backend = "msaa"`'))
        return {key: value for key, value in table.items() if key not in ABSENCES}

    def warn_renamed(self, value, path):
        """Only a whole name can be known never to match; a prefix or a part may match others.
        In an installed file the real name matches too."""
        if self.report.installed:
            return
        if isinstance(value, dict):
            value = value.get("any-of", [])
        for name in value if isinstance(value, list) else [value]:
            if not isinstance(name, str):
                continue
            seen = seen_class(name)
            if seen != name:
                self.report.add(
                    "renamed-class", path,
                    f'"{name}" never matches, since a built-in rule renames that class; use "{seen}", or `raw-window-class`',
                    warning=True,
                )


def seen_class(name):
    """The class rules see for a raw class name, by the design's three steps."""
    if name.startswith("WindowsForms") and "." in name:
        middle, mark, _ = name.partition(".")[2].rpartition(".app.")
        name = middle if mark and middle else name
    elif name.startswith("ATL:"):
        name = name[4:] or name
    return RENAMED.get(name, name)


def by_one_of_identifying():
    return f"by one of {', '.join(IDENTIFYING)}".replace("is-window-content", "is-window-content = true")


def entries(table, key):
    value = plain_table(table).get(key)
    return [each for each in value if isinstance(each, dict)] if isinstance(value, list) else []


def holds_number(table, key, number):
    """Whether a fact of this table, or of its `all-of`, must be this number."""
    value = table.get(key)
    value = value.get("any-of") if isinstance(value, dict) else value
    values = value if isinstance(value, list) else [value]
    return (bool(values) and all(is_number(each) and each == number for each in values)) or any(
        holds_number(each, key, number) for each in entries(table, "all-of")
    )


def names_directly(table, wanted):
    """Whether every way the match can succeed directly tests a fact for which `wanted` is true."""
    if not isinstance(table, dict):
        return False
    if any(wanted(key, value) for key, value in table.items()):
        return True
    all_of, any_of = table.get("all-of"), table.get("any-of")
    if isinstance(all_of, list) and any(names_directly(each, wanted) for each in all_of):
        return True
    return isinstance(any_of, list) and bool(any_of) and all(names_directly(each, wanted) for each in any_of)


def findable(key, value):
    return key in FINDABLE and not only_absence(value)


def identifies(key, value):
    return key in IDENTIFYING and value is not False and not only_absence(value)


def plain_table(value):
    return value if isinstance(value, dict) else {}


def only_absence(value):
    """Whether it asks only whether the fact is there."""
    return bool(plain_table(value)) and set(value) <= set(ABSENCES)


def on_demand(key, value):
    """Whether testing this fact costs a read that Verbatim would not make anyway."""
    return key in ON_DEMAND or (key == "supports" and any(each in PATTERNS_ON_DEMAND for each in plain_names(value)))


def plain_names(value):
    if isinstance(value, dict):
        return [each for part in value.values() if isinstance(part, list) for each in part]
    return value if isinstance(value, list) else [value]


# --- Actions --------------------------------------------------------------------------------------


def check_action(report, action, backend, match):
    """Checks the action and returns what it is about: an event action's or a window action's
    name, "control", or None if that cannot be told. The second value says whether it is a
    `read-class-as` with a fixed name."""
    add = report.add
    if isinstance(action, str):
        if action in EVENT_ACTIONS:
            return action, False
        if action in WINDOW_ACTIONS or action in CONTROL_ACTIONS:
            add("action-form", "action", f'"{action}" needs a value; write it below `[rules.action]`')
            return (action if action in WINDOW_ACTIONS else "control"), True
        add("unknown-action", "action", f'"{action}" is not an action{near(action, EVENT_ACTIONS)}')
        return None, False
    if isinstance(action, list):
        add("several-actions", "action", "is a list; a rule on an event has exactly one action")
        return None, False
    if not isinstance(action, dict) or not action:
        add("action-form", "action", "must be one word or a table with a change")
        return None, False
    on_window, on_event, on_control = [], [], []
    for key, value in action.items():
        path = f"action.{key}"
        if key in WINDOW_ACTIONS:
            on_window.append(key)
        elif key in EVENT_ACTIONS:
            on_event.append(key)
            add("action-form", path, f'is one word; write `action = "{key}"` above `[rules.match]`')
        elif key in CONTROL_ACTIONS:
            on_control.append(key)
        elif key in ("id", "backend"):
            add("below-match", path, f"is not an action; the line `{key} = ...` must stand above `[rules.match]`")
        else:
            add("unknown-action", path, f"is not an action{near(key, (*WINDOW_ACTIONS, *EVENT_ACTIONS, *CONTROL_ACTIONS))}")
    if sum(map(bool, (on_window, on_event, on_control))) > 1:
        add("mixed-actions", "action", f"mixes actions on a window, an event and a control: {', '.join(on_window + on_event + on_control)}")
    elif len(on_window) > 1 or len(on_event) > 1:
        add("several-actions", "action", f"has {' and '.join(sorted(on_window) + on_event)}; exactly one is allowed")
    if "read-with" in action and action["read-with"] not in ("uia", "msaa"):
        add("action-value", "action.read-with", f'{shown(action["read-with"])} is not "uia" or "msaa"')
    if "read-class-as" in action:
        check_class(report, action["read-class-as"])
    check_control(report, action, backend, match)
    if len(on_window) == 1 and not on_event and not on_control:
        return on_window[0], isinstance(action.get("read-class-as"), str)
    if on_control and not on_window and not on_event:
        return "control", False
    if len(on_event) == 1 and not on_window and not on_control:
        return on_event[0], False
    return None, False


def check_class(report, value):
    path = "action.read-class-as"
    if isinstance(value, dict):
        for key in value:
            if key not in ("after", "before"):
                report.add("action-value", f"{path}.{key}", "is not a part of a name; there are `after` and `before`")
            elif not isinstance(value[key], str) or not value[key]:
                report.add("action-value", f"{path}.{key}", "must be a text that is not empty")
        if not value:
            report.add("action-value", path, "needs `after`, `before` or both")
    elif not isinstance(value, str) or not value:
        report.add("action-value", path, "must be a class name, or a part of one: { after = ..., before = ... }")


def check_control(report, action, backend, match):
    add = report.add
    changed = {}  # each property, with the action that changes it

    def change(what, by):
        if what in changed:
            add("changed-twice", f"action.{by}", f"changes {what}, which `{changed[what]}` already changes")
        else:
            changed[what] = by

    if isinstance(action.get("set"), dict) and isinstance(action.get("transform"), dict):
        both = action["set"].keys() & action["transform"].keys()  # `transform` works on what `set` gave.
    else:
        both = ()
    for key in ("set", "transform"):
        if key not in action:
            continue
        table, known = action[key], SET if key == "set" else TRANSFORMED
        if not isinstance(table, dict) or not table:
            add("action-value", f"action.{key}", f"names what it changes, as in `{key}.name = ...`")
            continue
        for what, value in table.items():
            path = f"action.{key}.{what}"
            if what not in known:
                add("unknown-property", path, f"cannot be changed; there are {', '.join(known)}")
                continue
            if not (key == "transform" and what in both):
                change(f"`{what}`", f"{key}.{what}")
            if key == "transform":
                if value not in TRANSFORMS:
                    add("action-value", path, f"{shown(value)} is not a transform{near_or_all(value, TRANSFORMS)}")
            elif what in ("role", "presentation"):
                names = ROLES if what == "role" else PRESENTATIONS
                if value not in names:
                    add("action-value", path, f"{shown(value)} is not a {what}{near_or_all(value, names)}")
            elif what == "announced-as-container":
                if not isinstance(value, bool):
                    add("action-value", path, "must be true or false")
            elif isinstance(value, dict):
                check_copy(report, value, what, path, backend, match)
            elif what == "level":
                if not is_number(value) or value < 1:
                    add("action-value", path, 'must be a whole number from 1, or { from = "value" } or { from = "name" }')
            elif of_text(value):
                add("path-as-text", path, f'would be spoken as "{value}"; to copy that text, write {{ from = "{value}" }}')
            elif not isinstance(value, str) or not value:
                add("action-value", path, 'must be a text, { message = "a name in locale" } or { from = "a fact" }; `clear` empties it')
    for key, known in LISTED.items():
        if key not in action:
            continue
        path, value = f"action.{key}", action[key]
        names = value if isinstance(value, list) else [value]
        if not names:
            add("action-value", path, "is an empty list")
        for number, name in enumerate(names):
            if name not in known:
                add("action-value", path, f"{shown(name)} is not a name it takes{near_or_all(name, known)}")
            elif name in names[:number]:
                add("changed-twice", path, f'names "{name}" twice')
            else:
                group = {"states": "the state ", "behaviours": "the behaviour "}.get(key.partition("-")[2], "")
                change(f"{group}`{name}`", key)
    names = action.get("add-behaviours")
    if isinstance(names, list) and sum(str(each).startswith("editable-text") for each in names) > 1:
        add("two-editable", "action.add-behaviours", "adds both kinds of `editable-text`; a control has at most one")
    if "redirect-focus" in action:
        check_redirect(report, action["redirect-focus"], match)


def of_text(written):
    """Whether a text says where another text is, so that nobody means it to be spoken."""
    *controls, last = str(written).split(".")
    return last in COPIED and (all(each in (*RELATIVES, "current-focus") for each in controls) if controls else "-" in last)


def check_path_of(report, written, words, match, path):
    """The control these words name; `ancestor` and `child` are the ones the match found."""
    for word in words:
        if word == "current-focus":
            report.add("control-path", path, "cannot name `current-focus`, which belongs to the event")
            return
        if word not in RELATIVES:
            report.add("control-path", path, f'"{written}" is not a control: `{word}` is none of {", ".join(RELATIVES)}{near(word, RELATIVES)}')
            return
    if len(words) > MOST_STEPS:
        report.add("control-path", path, f'"{written}" is too long: a path has at most {MOST_STEPS} steps to a control')
        return
    within = [plain_table(match)]
    for number, word in enumerate(words, 1):
        within = [each[word] for table in within for each in together(table) if word in each]
        if word in ("ancestor", "child") and len(within) != 1:
            named = ".".join(words[:number])
            if within:
                why = "the match looks for several, one in each entry of its `all-of`; put their conditions together at the top of the match"
                report.add("not-found", path, f"names `{named}`, and {why}")
            else:
                why = f'the match looks for none outside `not` and `any-of`; say there which it is, as in `{named}.role = "list"`'
                or_first = ", or name `first-child`" if word == "child" else ""
                report.add("not-found", path, f"names `{named}`, the one that the match finds, and {why}{or_first}")
            return


def together(table):
    entries = plain_table(table).get("all-of")
    return [plain_table(table)] + [one for each in (entries if isinstance(entries, list) else []) for one in together(each)]


def check_redirect(report, value, match):
    path = "action.redirect-focus"
    if isinstance(value, str):
        check_path_of(report, value, value.split("."), match, path)
    else:
        named = next(iter(plain_table(value)), "ancestor")
        report.add("action-value", path, f'names one control in quotes, as in `redirect-focus = "{named}"`; its conditions stand in the match, as in `{named}.role = "menu"`')


def check_copy(report, value, what, path, backend, match):
    if set(value) == {"message"} and what != "level":
        if not isinstance(value["message"], str) or not value["message"]:
            report.add("action-value", path, "must name a message in the module's `locale/` folder")
        return
    if isinstance(value.get("from"), str) and isinstance(value.get("of"), str):
        report.add("action-value", path, f'names the control and its text in one path: {{ from = "{value["of"]}.{value["from"]}" }}')
        return
    if set(value) != {"from"} or not isinstance(value["from"], str):
        report.add("action-value", path, 'must be a value, { message = ... } or { from = ... }, a text or the path to one, as in { from = "previous.name" }')
        return
    *words_before, source = value["from"].split(".")
    before = len(report.problems)
    check_path_of(report, value["from"], words_before, match, path)
    if len(report.problems) > before:
        return
    sources = ("name", "value") if what == "level" else COPIED
    if source in RELATIVES:
        report.add("copy-source", path, f'"{value["from"]}" ends in a control; add which text it takes, as in "{value["from"]}.name"')
    elif source not in sources:
        report.add("copy-source", path, f"{shown(value['from'])} is not a text it can take{near(source, sources)}")
    elif source == what and not words_before:
        report.add("copy-source", path, "copies itself; it needs another text, or another control's, as in { from = \"previous.name\" }")
    elif FACT_BACKEND.get(source) and backend is not None and backend != "uia":
        report.add("copy-source", path, f'"{source}" is known only with `backend = "uia"`')


def copies_relative(action):
    changes = action.get("set") if isinstance(action, dict) else None
    return isinstance(changes, dict) and any(isinstance(each, dict) and "." in str(each.get("from")) for each in changes.values())


# --- Rules and files --------------------------------------------------------------------------------


def misplaced(rule, key):
    """Whether TOML put this line into the match or the action, which has its own message."""
    match, action = rule.get("match"), rule.get("action")

    def holds(table):
        return isinstance(table, dict) and (
            key in table or any(holds(each) for part in ("any-of", "all-of") for each in listed(table.get(part)))
            or any(holds(table.get(part)) for part in ("not", "current-focus", *RELATIVES))
        )

    def listed(value):
        return value if isinstance(value, list) else []

    return holds(match) or (key != "action" and isinstance(action, dict) and key in action)


def check_rule(report, rule, any_application):
    add = report.add
    for key in rule:
        if key not in RULE_KEYS:
            if key in FACTS or key in RELATIVES or key in ABSENCES or key in GROUPS or key == "current-focus":
                hint = "; it must stand below `[rules.match]`"
            elif key in EVENT_ACTIONS:
                hint = f'; write `action = "{key}"`'
            elif key in WINDOW_ACTIONS or key in CONTROL_ACTIONS:
                hint = "; it must stand below `[rules.action]`"
            else:
                hint = near(key, RULE_KEYS)
            add("unknown-rule-key", key, f"is not a key of a rule{hint}")

    backend = rule.get("backend", "")
    if "backend" in rule and backend not in ("uia", "msaa"):
        add("unknown-backend", "backend", f'{shown(backend)} is not "uia" or "msaa"')
        backend = None
    elif "backend" not in rule and misplaced(rule, "backend"):
        backend = None

    subject, fixed_class = None, False
    if "action" in rule:
        subject, fixed_class = check_action(report, rule["action"], backend, rule.get("match"))
    elif not misplaced(rule, "action"):
        add("no-action", "action", "is not written")
    if subject in WINDOW_ACTIONS and "backend" in rule:
        add("window-backend", "backend", "cannot stand in a rule on a window, such as `read-with` or `read-class-as`")

    match = rule.get("match")
    if match is None:
        add("no-match", "match", "is not written")
        return
    kinds = None
    if subject in EVENT_ACTIONS and isinstance(match, dict):
        kinds = check_kinds(report, subject, match, backend)
    if subject == "use-inner-window" and backend is not None and backend != "msaa":
        add("inner-window", "backend", '`use-inner-window` needs `backend = "msaa"`')
    if report.installed and subject in BUILT_IN_ACTIONS:
        add("built-in-only", "action", f"`{subject}` is only for Verbatim's own rules")
    check = MatchCheck(report, subject, fixed_class, backend, moments(subject, backend, kinds))
    check.group(match, "match")
    if subject == "read-class-as" and isinstance(rule["action"], dict) and rule["action"]["read-class-as"]:
        steps = check.named & {"raw-window-class", "unwrapped-window-class"}
        if fixed_class and len(steps) != 1:
            add("class-step", "match", "must name either `raw-window-class` or `unwrapped-window-class`, which says when the class is renamed")
        elif not fixed_class and "raw-window-class" not in steps:
            add("class-step", "match", "must name `raw-window-class`, whose part it takes")
    if copies_relative(rule.get("action")) and not names_directly(match, identifies):
        add("costly", "action.set", "copies a text from another control, so the match must directly say which controls the rule is about, "
            + by_one_of_identifying())
    if any_application and not names_directly(match, findable):
        add("not-findable", "match", "in an any-application file must directly name a class, framework, automation id or activity")


def check_kinds(report, action, match, backend):
    """The kinds of a rule on an event, or None. MatchCheck reports a name it does not know."""
    if "kind" not in match:
        report.add("no-kind", "match.kind", 'is not written; "any" covers every kind')
        return None
    value = match["kind"]
    if isinstance(value, dict):
        value = value.get("any-of")
    kinds = [each for each in (value if isinstance(value, list) else [value]) if each in EVENT_FACTS["kind"]]
    allowed = FOCUS_KINDS if action in FOCUS_ACTIONS else ("focus",) if action == "use-inner-window" else None
    wrong = [each for each in kinds if allowed and each not in allowed]
    if wrong:
        report.add("action-kind", "match.kind", f'`{action}` is only for {", ".join(allowed)}, not "{wrong[0]}"'
            + ('; to leave out any other event, write `action = "refuse"`' if action in ("silent", "silent-in-speech") else ""))
        kinds = [each for each in kinds if each in allowed]
    if backend is not None:
        for each in kinds:
            unsent = [one for one in BACKEND_KINDS if one in (backend or one) and each != "any" and each not in BACKEND_KINDS[one]]
            if unsent:
                other = "uia" if unsent == ["msaa"] else "msaa"
                by = f'with `backend = "{backend}"`' if backend else "by both backends, which a rule with no `backend` covers"
                report.add("kind-backend", "match.kind", f'"{each}" is never sent {by}; only with "{other}"')
        kinds = [each for each in kinds if each == "any" or all(each in BACKEND_KINDS[one] for one in ([backend] if backend else BACKEND_KINDS))]
    properties = match.get("property")
    properties = properties.get("any-of") if isinstance(properties, dict) else properties
    if isinstance(properties, (str, list)) and all(each in KIND_PROPERTIES for each in kinds):
        properties = [properties] if isinstance(properties, str) else properties
        told = [each for kind in kinds for each in KIND_PROPERTIES[kind]]
        for each in properties:
            if each in PROPERTIES and each not in told:
                report.add("property-kind", "match.property", f'"{each}" changes with none of the rule\'s kinds')
        for kind in kinds:
            if any(each in told for each in properties) and not set(KIND_PROPERTIES[kind]) & {str(each) for each in properties}:
                report.add("property-kind", "match.property", f'names no property of "{kind}", so that kind would never match')
    return kinds


def check_file(report, data, needs_applications=True, any_application=False):
    """One author's file, already parsed."""
    add = report.add
    report.rule = ""
    for key in data:
        if key not in FILE_KEYS:
            later = "comes later, with browse mode" if key == "browse-mode" else f"is not a key of a rule file{near(key, FILE_KEYS)}"
            add("unknown-file-key", key, later)
    applications = data.get("applications")
    if applications is None:
        if needs_applications:
            add("applications", "applications", "is not written")
    elif applications == "any":
        any_application = True
    elif not isinstance(applications, list) or not applications:
        add("applications", "applications", 'must be "any" or a list of one or more program names')
    else:
        for name in applications:
            if not isinstance(name, str) or not name:
                add("applications", "applications", f"{shown(name)} is not a program name")
            elif name.lower().endswith((".exe", ".bin")):
                add("applications", "applications", f'"{name}" must be written without its ending')
            elif name.lower() == "any":
                add("applications", "applications", '"any" must stand alone, not in a list')
    for key in ("sleep-mode", "typing-echo"):
        if key in data and not isinstance(data[key], bool):
            add("declaration", key, "must be true or false")
    if any_application and "sleep-mode" in data and isinstance(data["sleep-mode"], bool):
        add("declaration", "sleep-mode", "cannot stand in a file for every application, which would leave Verbatim silent everywhere")

    rules = data.get("rules", [])
    if not isinstance(rules, list) or not all(isinstance(rule, dict) for rule in rules):
        add("rules-form", "rules", "must be written as `[[rules]]` tables")
        return
    seen = set()
    for number, rule in enumerate(rules, 1):
        name = rule.get("id")
        good = isinstance(name, str) and name != ""
        report.rule = f'"{name}"' if good else f"number {number}"
        if "id" not in rule:
            if not misplaced(rule, "id"):
                add("no-id", "id", "is not written")
        elif not good:
            add("no-id", "id", "must be a text that is not empty")
        elif name in seen:
            add("same-id", "id", "is used by an earlier rule of this file")
        seen.add(name if good else None)
        check_rule(report, rule, any_application)
    report.rule = ""


# A long or short text or a comment, a bracket, or the end of a line.
TOKENS = re.compile(r'''"""(?:\\.|[^\\])*?"""+|\'{3}.*?\'{3}\'*|"(?:\\.|[^"\\\n])*"|'[^'\n]*'|#[^\n]*|[\[\]{}\n]''', re.DOTALL)


def check_sections(place, text):
    """TOML gives a section every line after it, so none may stand inside a match."""
    found, start, depth, rule = [], 0, 0, 0
    for each in TOKENS.finditer(text):
        depth += (each[0] in ("[", "{")) - (each[0] in ("]", "}"))
        if each[0] != "\n" or depth:
            continue
        line, start = text[start:each.start()], each.end()
        name = re.match(r"\s*\[+([^=]*?)\]+\s*(#.*)?$", line)
        parts = [part.strip(" \"'") for part in name[1].split(".")] if name else []
        parts = parts[1:] if parts[:1] == ["file"] else parts
        rule += parts == ["rules"]
        if parts[:2] == ["rules", "match"] and len(parts) > 2:
            inside = parts[2:]
            lists = [number for number, part in enumerate(inside, 1) if part in ("any-of", "all-of")]
            instead = (
                f"write `{'.'.join(inside[:lists[0]])} = [{{ ... }}, {{ ... }}]` below `[rules.match]`, each entry on its own line"
                if lists else f"write its lines below `[rules.match]`, as in `{'.'.join(inside)}.role = ...`"
            )
            found.append(Problem(place, f"number {rule}", ".".join(parts[1:]), "section",
                f"is a section, which takes every line after it; {instead}"))
    return found


# A text or comment, or else a key that opens an inline table with something in it.
BRACES = re.compile(
    r'"(?:\\.|[^"\\\n])*"(?![\w. \t-]*=)|\'[^\'\n]*\'|#[^\n]*'
    r'|(?P<key>(?:[\w-]+|"[^"\n]*")(?:[ \t]*\.[ \t]*(?:[\w-]+|"[^"\n]*"))*)[ \t]*=[ \t]*{(?!\s*})(?!\s*(?:from|message)\b)'
)


def check_writing(place, text):
    """Our own files write a match with dots, and a brace opens only an entry of a list. TOML reads
    both alike, so the parser takes both and only the text shows it."""
    found = []
    for each in BRACES.finditer(text):
        words = [word.strip(' \t"') for word in (each["key"] or "").split(".")]
        words = words[1:] if words[0] == "match" else words
        if words[0] in ("set", "transform", "action"):
            continue
        if words[-1] in RELATIVES or words[-1] in ("not", "current-focus"):
            instead = f"{'.'.join(words)}.role = ..."
        elif words[-1] == "attributes":
            instead = f"{'.'.join(words)}.tag = ..."
        elif words[-1] in FACTS or "attributes" in words:
            kind = FACTS.get(words[-1], TEXT)
            test = "prefix" if kind == TEXT else "at-least" if kind in (NUMBER, VERSION) else "any-of"
            instead = f"{'.'.join(words)}.{test} = ..."
        else:
            continue
        line = text.count("\n", 0, each.start()) + 1
        found.append(Problem(f"{place}, line {line}", "", words[-1], "braces", f"opens a brace; write `{instead}`, a line for each condition"))
    return found


def check_text(place, text, needs_applications=True, any_application=False, installed=False):
    """A rule file or a collection. Returns its problems and how many rules it holds."""
    writing = check_sections(place, text) + ([] if installed else check_writing(place, text))
    problems, rules = check_tables(place, text, needs_applications, any_application, installed)
    return writing + problems, rules


def check_tables(place, text, needs_applications, any_application, installed):
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        return [Problem(place, "", "", "toml", f"is not valid TOML: {error}")], 0
    if "file" not in data:
        report = Report(place, installed=installed)
        check_file(report, data, needs_applications, any_application)
        return report.problems, count_rules(data)
    problems, rules = [], 0
    if set(data) != {"file"}:
        problems.append(Problem(place, "", "file", "collection", "a collection holds nothing beside its [[file]] tables"))
    files = data["file"]
    if not isinstance(files, list) or not all(isinstance(each, dict) for each in files):
        problems.append(Problem(place, "", "file", "collection", "must be written as [[file]] tables"))
        return problems, 0
    for number, each in enumerate(files, 1):
        programs = each.get("applications", "")
        programs = " ".join(map(str, programs)) if isinstance(programs, list) else programs
        report = Report(f"{place}, file {number} ({programs})", installed=installed)
        check_file(report, each)
        problems += report.problems
        rules += count_rules(each)
    return problems, rules


def count_rules(data):
    rules = data.get("rules")
    return len(rules) if isinstance(rules, list) else 0


def check_markdown(place, text, installed=False):
    problems, rules, block, start, section = [], 0, None, 0, ""
    for number, line in enumerate(text.splitlines(), 1):
        if block is None:
            if line.strip() == "```toml":
                block, start = [], number + 1
            elif line.startswith("#"):
                section = ""
            else:
                section += line + "\n"
        elif line.strip() == "```":
            body = "\n".join(block)
            if re.search(r"^\s*\[\[(file\.)?rules\]\]|^\s*rules\s*=", body, re.MULTILINE):
                found, count = check_text(f"{place}, block at line {start}", body, False, "`any`" in section, installed)
                problems += found
                rules += count
            block = None
        else:
            block.append(line)
    if block is not None:
        problems.append(Problem(f"{place}, block at line {start}", "", "", "markdown", "never ends"))
    return problems, rules


def check_path(path, installed=False):
    try:
        with open(path, encoding="utf-8-sig") as file:
            text = file.read()
    except (OSError, UnicodeDecodeError) as error:
        return [Problem(path, "", "", "unreadable", f"cannot be read: {error}")], 0
    return check_markdown(path, text, installed) if path.lower().endswith(".md") else check_text(path, text, installed=installed)


def main(arguments):
    sys.stdout.reconfigure(encoding="utf-8")
    if not arguments:
        print("Give the paths of rule files, collections or .md files.")
        return 2
    installed = "--installed" in arguments
    mistakes = 0
    for argument in [each for each in arguments if each != "--installed"]:
        for path in sorted(glob.glob(argument)) or [argument]:
            problems, rules = check_path(path, installed)
            for problem in problems:
                print(problem)
            wrong = sum(not problem.warning for problem in problems)
            mistakes += wrong
            print(f"{path}: {rules} rules, {wrong} mistakes, {len(problems) - wrong} warnings")
    return 1 if mistakes else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
