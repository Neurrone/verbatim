"""Prints every figure of this folder's readme, from its lists and patches, with git and Python alone:

    python -I count.py            the figures
    python -I count.py -v change  the lines a list counts, with their text (change, selection or cell)

A list's line is:  class | used or unused | group | path | lines
  own      only this behaviour uses it
  shared   added with this behaviour, for later features of its kind to use as it is
  beyond   does something NVDA does not
  absent   NVDA's lines for what Verbatim does not do; never in a ratio
  unused   nothing in the product calls it yet
A line counts when it holds something after comments and docs are taken out.
"""
import ast, collections, io, re, subprocess, sys, tempfile, tokenize
from pathlib import Path

HERE = Path(__file__).resolve().parent
COMMITS = ("69c73a00a", "fa16f3b9e")
NVDA = "732d1ce2f"
FEATURES = {"change": "A change on a focused classic control",
            "selection": "A selection's changes in an edit field",
            "cell": "The table and headers of a focused cell"}


def git(*args, cwd=HERE):
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, check=True).stdout.decode("utf-8")


# The main checkout holds the nvda submodule; a worktree's is empty.
MAIN = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir").strip()).parent
# Python and Rust text of a commit, each file read once.
texts = {}


def text(commit, path):
    if (commit, path) not in texts:
        if path.startswith("nvda/"):
            found = git("show", f"{NVDA}:{path[5:]}", cwd=MAIN / "nvda").removeprefix("\ufeff")
        else:
            found = git("show", f"{commit}:{path}")
        texts[commit, path] = found.replace("\r\n", "\n")
    return texts[commit, path]


def without_comments(source):
    """Rust's lines with comments emptied and the insides of strings made x."""
    out, i, end = list(source), 0, len(source)

    def wipe(a, b, by=" "):
        for k in range(a, b):
            if out[k] != "\n":
                out[k] = by

    while i < end:
        if source.startswith("//", i):
            j = source.find("\n", i)
            j = end if j < 0 else j
            wipe(i, j)
        elif source.startswith("/*", i):
            j = source.find("*/", i)
            j = end if j < 0 else j + 2
            wipe(i, j)
        elif (raw := re.compile(r'b?r(#*)"').match(source, i)) and not re.match(r"\w", source[i - 1:i]):
            j = source.find('"' + raw[1], raw.end()) + 1 + len(raw[1])
            wipe(i, j, "x")
        elif source[i] == '"':
            j = i + 1
            while source[j] != '"':
                j += 2 if source[j] == "\\" else 1
            j += 1
            wipe(i, j, "x")
        elif char := re.compile(r"'(\\u\{[0-9a-fA-F]+\}|\\x..|\\.|[^\\'])'").match(source, i):
            j = char.end()
            wipe(i, j, "x")
        else:
            j = i + 1
        i = j
    return "".join(out).split("\n")


def without_docstrings(source):
    """Python's lines with comments and docstrings emptied."""
    lines = [list(line) for line in source.split("\n")]
    for token in tokenize.generate_tokens(io.StringIO(source).readline):
        if token.type == tokenize.COMMENT:
            row, column = token.start
            lines[row - 1][column:] = []
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, ast.Expr) and isinstance(node.value, ast.Constant) and isinstance(node.value.value, str):
            for row in range(node.lineno, node.end_lineno + 1):
                lines[row - 1] = []
    return ["".join(line) for line in lines]


stripped = {}


def code(commit, path):
    if (commit, path) not in stripped:
        of = {".py": without_docstrings, ".rs": without_comments}.get(Path(path).suffix, lambda s: s.split("\n"))
        stripped[commit, path] = of(text(commit, path))
    return stripped[commit, path]


def bracket(line):
    return re.fullmatch(r"[\s(){}\[\];,?]*", line) is not None


def read(name, commit):
    """Each line a list counts: (path, number), with its class, use and group."""
    counted = {}
    for row in (HERE / f"{name}.txt").read_text(encoding="utf-8").splitlines():
        if not row or row.startswith("#"):
            continue
        kind, use, group, path, ranges = (part.strip() for part in row.split("|"))
        for part in ranges.split(","):
            first, _, last = part.partition("-")
            for number in range(int(first), int(last or first) + 1):
                if code(commit, path)[number - 1].strip():
                    if (path, number) in counted:
                        raise SystemExit(f"{name}: {path} {number} is listed twice")
                    counted[path, number] = (kind, use, group)
    return counted


def tally(counted, commit, kinds, use=None):
    """The lines of `kinds`, and how many of them are lone brackets."""
    lines = [at for at, (kind, used, _) in counted.items() if kind in kinds and use in (None, used)]
    return len(lines), sum(bracket(code(commit, path)[number - 1]) for path, number in lines)


def files(counted):
    paths = {path for (path, _), (kind, *_) in counted.items() if kind in ("own", "shared")}
    crates = {path.split("/")[1] for path in paths if path.startswith("crates/")}
    return f"{len(paths)} files" + (f" of {len(crates)} crates" if crates else "")


def features():
    for name, title in FEATURES.items():
        print(f"\n{title}")
        nvda = read(f"{name}-nvda", NVDA)
        whole, whole_brackets = tally(nvda, NVDA, ("own", "shared"))
        alone, absent = tally(nvda, NVDA, ("own",))[0], tally(nvda, NVDA, ("absent",))[0]
        print(f"  NVDA {whole} in {files(nvda)}, of them a mechanism shared by its features {whole - alone}; not done by Verbatim, not counted, {absent}")
        for commit in COMMITS:
            counted = read(f"{name}-{commit}", commit)
            both, brackets = tally(counted, commit, ("own", "shared"))
            own, own_brackets = tally(counted, commit, ("own",))
            unused = tally(counted, commit, ("own", "shared"), "unused")[0]
            own_unused = tally(counted, commit, ("own",), "unused")[0]
            print(f"  {commit}: added {both} in {files(counted)}, {both / whole:.1f} times"
                  f"; without lone brackets {both - brackets}, {(both - brackets) / (whole - whole_brackets):.1f} times"
                  f"; nothing calls {unused} yet; beyond NVDA {tally(counted, commit, ('beyond',))[0]}")
            print(f"    shared with later features {both - own}; own {own}, {own / whole:.1f} times"
                  f" ({own / alone:.1f} times with NVDA's shared mechanism out too)"
                  f"; without lone brackets {(own - own_brackets) / (whole - whole_brackets):.1f} times; nothing calls {own_unused} of the own yet")
        groups = collections.Counter()
        for (path, number), (kind, _, group) in counted.items():
            if kind in ("own", "shared"):
                group = "form: lone brackets" if bracket(code(commit, path)[number - 1]) else group
                groups[group, kind] += 1
        print(f"  What the {both} lines at {commit} are for, own and shared")
        for mark in ("logic", "form", "declare", "record", "ask", "fail"):
            rows = sorted({g for g, _ in groups if g.startswith(mark)}, key=lambda g: -groups[g, "own"] - groups[g, "shared"])
            print(f"    {mark}: {sum(groups[g, k] for g in rows for k in ('own', 'shared'))}, own {sum(groups[g, 'own'] for g in rows)}")
            for g in rows:
                print(f"      {g.partition(': ')[2]}: {groups[g, 'own']} own, {groups[g, 'shared']} shared")


def product(source):
    """The code lines of a Rust file outside its test items, and how many of them import or export names."""
    lines = without_comments(source)
    tests, row = set(), 0
    while row < len(lines):
        if re.match(r"\s*#\[cfg\(test\)\]", lines[row]):
            depth, last, done = 0, row + 1, False
            while not done:
                for char in lines[last]:
                    if char in "([{":
                        depth += 1
                    elif char in ")]}":
                        depth -= 1
                        done |= depth < 0 or (depth == 0 and char == "}")
                    elif char in ",;" and depth == 0:
                        done = True
                last += not done
            tests.update(range(row, last + 1))
            row = last
        row += 1
    names, inside = set(), False
    for row, line in enumerate(lines):
        inside |= re.match(r"\s*(pub(\([^)]*\))?\s+)?use\b", line) is not None
        if inside:
            names.add(row)
            inside = ";" not in line
    kept = [row for row, line in enumerate(lines) if line.strip() and row not in tests]
    return len(kept), sum(row in names for row in kept)


def additions():
    print("\nWhat one more adds, in lines")
    for name, title in (("property", "a property's change"), ("event", "an event that carries nothing")):
        for commit in COMMITS:
            patch = (HERE / f"{name}-{commit}.patch").read_text(encoding="utf-8")
            paths = re.findall(r"^\+\+\+ b/(.*)$", patch, re.M)
            with tempfile.TemporaryDirectory() as scratch:
                for path in paths:
                    file = Path(scratch, path)
                    file.parent.mkdir(parents=True, exist_ok=True)
                    file.write_bytes(text(commit, path).encode())
                subprocess.run(["git", "apply", "-"], cwd=scratch, input=patch.encode(), check=True)
                lines = names = 0
                for path in paths:
                    before, after = product(text(commit, path)), product(Path(scratch, path).read_text(encoding="utf-8"))
                    lines += after[0] - before[0]
                    names += after[1] - before[1]
            print(f"  {title}, {commit}: {lines}, of them imports and exports of names {names}; files {len(paths)}")
    for commit in COMMITS:
        groups = collections.Counter(group for _, _, group in read(f"command-{commit}", commit).values())
        print(f"  the first global command of a new home, {commit}: {sum(groups.values())}, "
              + ", ".join(f"{group} {count}" for group, count in groups.items()))


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    if sys.argv[1:2] == ["-v"]:
        for part, commit in (("nvda", NVDA), *((c, c) for c in COMMITS)):
            print(f"# {part}")
            for (path, number), (kind, use, group) in read(f"{sys.argv[2]}-{part}", commit).items():
                print(f"{path}:{number} | {kind} | {use} | {group} | {text(commit, path).split(chr(10))[number - 1]}")
    else:
        features()
        additions()
