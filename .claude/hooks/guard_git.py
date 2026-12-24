"""PreToolUse hook: refuse git commands that discard work another agent may hold.

Several agents can share one tree, and the stash stack is shared by every
worktree, so `git reset --hard`, `git checkout --`, `git clean`, `git stash`
(other than `list` and `show`) and a `git restore` that discards working-tree
changes are blocked for Bash and PowerShell. Exit code 2 refuses the call and
shows the message on stderr to the agent.

A `git push` is refused unless `cargo xtask ci` passed on the tree of every
commit it pushes: ci lists each tree it passed on in `verbatim-ci-passed`
under git's common directory (`xtask/src/passed_trees.rs`), since a builder
once pushed a red commit when its shell line reported an `echo`'s exit code
in place of ci's. For a change of documents alone, `cargo xtask check` lists
its passed tree there too (`xtask/src/check.rs`).
"""

import json
import os
import re
import shlex
import subprocess
import sys

SAFE = (
    "Set work aside with a WIP commit (`git add -A && git commit -m WIP`) "
    "and undo it later with `git reset --soft HEAD~1`; unstage with "
    "`git restore --staged <path>`."
)

# Global options of git that take a separate value.
VALUED = {"-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path"}


def segments(command):
    """Split a shell line into simple commands at ;, &&, ||, | and newlines."""
    for part in re.split(r"&&|\|\||[;|\n]", command):
        # Windows paths keep their separators, which POSIX quoting would eat.
        part = part.replace("\\", "/")
        try:
            words = shlex.split(part, posix=True)
        except ValueError:
            words = part.split()
        if words:
            yield words


def git_args(words):
    """The words after `git` and its global options, or None if not git."""
    # The command word, after PowerShell's call operator or a plain prefix.
    start = 1 if words[0] in ("&", "command", "exec") else 0
    for i, word in enumerate(words[start : start + 1], start):
        name = word.replace("\\", "/").rsplit("/", 1)[-1].lower()
        if name in ("git", "git.exe"):
            rest = words[i + 1 :]
            j = 0
            while j < len(rest) and rest[j].startswith("-"):
                j += 2 if rest[j] in VALUED else 1
            return rest[j:]
    return None


# The file the passed trees are listed in (xtask/src/passed_trees.rs).
PASSED = "verbatim-ci-passed"

# Options of `git push` that take a separate value.
PUSH_VALUED = {"-o", "--push-option", "--repo", "--receive-pack", "--exec"}


def joined(cwd, path):
    """`path` from `cwd`, with Git Bash's /c/ drive form made C:/."""
    path = re.sub(r"^/([a-zA-Z])(/|$)", r"\1:/", os.path.expanduser(path))
    return os.path.join(cwd, path)


def git_directory(words, cwd):
    """Where git runs for `words`: `cwd`, then each `-C` before the subcommand."""
    start = 1 if words[0] in ("&", "command", "exec") else 0
    i = start + 1
    while i < len(words) and words[i].startswith("-"):
        if words[i] == "-C" and i + 1 < len(words):
            cwd = joined(cwd, words[i + 1])
        i += 2 if words[i] in VALUED else 1
    return cwd


def pushed_sources(opts):
    """The local revisions a `git push` with `opts` sends, or None when it
    pushes refs the guard cannot name (`--all`, `--mirror`). A refspec with
    an empty source deletes and sends nothing."""
    if {"--all", "--mirror", "--branches"} & set(opts):
        return None
    words = []
    i = 0
    while i < len(opts):
        word = opts[i]
        if word in PUSH_VALUED:
            i += 2
            continue
        # A shell redirection such as 2>&1 is not git's.
        if not word.startswith("-") and not re.match(r"^\d*[<>]", word):
            words.append(word)
        i += 1
    refspecs = words[1:]
    if not refspecs:
        return [] if {"--tags", "--delete", "-d"} & set(opts) else ["HEAD"]
    if {"--delete", "-d"} & set(opts):
        return []
    sources = []
    for refspec in refspecs:
        source = refspec.lstrip("+").split(":", 1)[0]
        if source:
            sources.append(source)
    return sources


def run_git(directory, *args):
    """What git printed for `args` in `directory`, or None if it failed."""
    try:
        done = subprocess.run(
            ["git", *args], cwd=directory, capture_output=True, text=True, timeout=30
        )
    except (OSError, subprocess.SubprocessError):
        return None
    return done.stdout.strip() if done.returncode == 0 else None


def unpassed_push(opts, directory, read_passed):
    """Why a push of `opts` from `directory` is refused, or None. `read_passed`
    gives the passed trees, for git's common directory."""
    sources = pushed_sources(opts)
    if sources is None:
        return "a push of --all or --mirror (push each ref by name)"
    if not sources:
        return None
    common = run_git(directory, "rev-parse", "--git-common-dir")
    if common is None:
        return f"a push from {directory}, which git cannot read"
    passed = read_passed(os.path.join(directory, common))
    for source in sources:
        tree = run_git(directory, "rev-parse", "--verify", f"{source}^{{tree}}")
        if tree is None:
            return f"a push of {source}, whose tree git cannot name"
        if tree not in passed:
            return f"a push of {source}, whose tree {tree} is not recorded as passed"
    return None


def read_passed_file(common):
    try:
        with open(os.path.join(common, PASSED), encoding="utf-8") as file:
            return {line.strip() for line in file if line.strip()}
    except OSError:
        return set()


def refusal(args):
    if not args:
        return None
    sub, opts = args[0], args[1:]
    if sub == "reset" and "--hard" in opts:
        return "git reset --hard"
    if sub == "checkout" and "--" in opts:
        return "git checkout --"
    if sub == "clean" and not ({"-n", "--dry-run"} & set(opts)):
        return "git clean"
    if sub == "stash" and not (opts and opts[0] in ("list", "show")):
        return "git stash"
    if sub == "restore":
        staged = {"--staged", "-S"} & set(opts)
        worktree = {"--worktree", "-W"} & set(opts)
        if worktree or not staged:
            return "git restore of the working tree"
    return None


def main():
    event = json.load(sys.stdin)
    command = (event.get("tool_input") or {}).get("command") or ""
    cwd = event.get("cwd") or os.getcwd()
    for words in segments(command):
        # A `cd` earlier on the line moves where a later git runs.
        if words[0].lower() in ("cd", "set-location", "pushd", "sl") and len(words) > 1:
            cwd = joined(cwd, words[-1])
            continue
        # A push is found anywhere on the line, as inside PowerShell's braces.
        for at in range(len(words)):
            pushing = [w for w in words[at:] if w not in ("{", "}", "(", ")")]
            args = git_args(pushing) if pushing else None
            if args and args[0] == "push":
                found = unpassed_push(args[1:], git_directory(pushing, cwd), read_passed_file)
                if found:
                    print(
                        f"Blocked: {found}. Run `cargo xtask ci` on exactly the "
                        "tree being pushed, or `cargo xtask check` when only "
                        "documents changed, and push once it passes.",
                        file=sys.stderr,
                    )
                    return 2
                break
        args = git_args(words) or []
        found = refusal(args)
        if found:
            print(
                f"Blocked: {found} can destroy work of other agents sharing "
                f"this tree or the stash stack. {SAFE}",
                file=sys.stderr,
            )
            return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
