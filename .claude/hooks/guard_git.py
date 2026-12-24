"""PreToolUse hook: refuse git commands that discard work another agent may hold.

Several agents can share one tree, and the stash stack is shared by every
worktree, so `git reset --hard`, `git checkout --`, `git clean`, `git stash`
(other than `list` and `show`) and a `git restore` that discards working-tree
changes are blocked for Bash and PowerShell. Exit code 2 refuses the call and
shows the message on stderr to the agent.
"""

import json
import re
import shlex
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
    for words in segments(command):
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
