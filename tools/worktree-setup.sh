#!/bin/sh
# Makes a checkout build at once (books/dev/src/how-to/setup.md, "Worktrees").
# Run it by hand with no arguments, in any checkout, at any time; git's
# post-checkout hook also runs it, with git's arguments, when `git worktree add`
# checks out a new worktree. It does:
# 1. The eSpeak NG submodule, in a worktree cloned from the main tree's copy.
# 2. In a worktree whose target has no build yet, the main tree's builds of
#    third-party crates, which Cargo reuses. This repository's own crates are
#    left out: some hold their tree's path, so their tests would read the main
#    tree's files. A target that already has a build is left alone, because
#    the copies would replace its third-party crates under its own, which then
#    fail to load.
[ $# -eq 0 ] || [ "$1" = 0000000000000000000000000000000000000000 ] || exit 0
new=$(git rev-parse --show-toplevel) || exit 1
common=$(git rev-parse --path-format=absolute --git-common-dir)
main=$(dirname "$common")
# Git gives a hook its own repository in these, which would reach every command here.
unset $(git rev-parse --local-env-vars)
cd "$new" || exit 1

espeak=third_party/espeak-ng
if [ "$new" = "$main" ]; then
    git submodule --quiet update --init "$espeak"
    exit
fi
git -c protocol.file.allow=always -c "submodule.$espeak.url=$common/modules/$espeak" \
    submodule --quiet update --init "$espeak" ||
    echo "worktree-setup: run: git submodule update --init $espeak" >&2

built=target/debug/build
[ -d "$main/$built" ] || exit 0
if [ -e target/debug ]; then
    echo "worktree-setup: target/debug already has a build, so the main tree's third-party builds were not copied" >&2
    exit 0
fi
third_party=$(awk '/^name = /{gsub(/"/, "", $3); name = $3} /^source = /{print name}' Cargo.lock)
own=$(ls "$main/$built" | grep -vxF "$third_party")
MSYS_NO_PATHCONV=1 robocopy "$(cygpath -w "$main/$built")" "$(cygpath -w "$new/$built")" \
    /E /XD $own /MT:8 /R:0 /W:0 /NFL /NDL /NJH /NJS /NP >/dev/null
[ $? -lt 8 ] || echo "worktree-setup: some third-party builds were not copied; Cargo builds them" >&2
exit 0
