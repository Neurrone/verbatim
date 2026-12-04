#!/bin/sh
# Makes a new git worktree build at once. Git's post-checkout hook runs it
# (books/dev/src/how-to/setup.md, "Worktrees"):
# 1. The eSpeak NG submodule, cloned from the main tree's copy.
# 2. The main tree's builds of third-party crates, which Cargo reuses. This
#    repository's own crates are left out: some hold their tree's path, so
#    their tests would read the main tree's files.
[ "$1" = 0000000000000000000000000000000000000000 ] || exit 0
new=$(git rev-parse --show-toplevel)
common=$(git rev-parse --path-format=absolute --git-common-dir)
main=$(dirname "$common")
[ "$new" = "$main" ] && exit 0
# Git gives a hook its own repository in these, which would reach every command here.
unset $(git rev-parse --local-env-vars)
cd "$new" || exit 1

espeak=third_party/espeak-ng
git -c protocol.file.allow=always -c "submodule.$espeak.url=$common/modules/$espeak" \
    submodule --quiet update --init "$espeak" ||
    echo "worktree-setup: run: git submodule update --init $espeak" >&2

built=target/debug/build
[ -d "$main/$built" ] || exit 0
third_party=$(awk '/^name = /{gsub(/"/, "", $3); name = $3} /^source = /{print name}' Cargo.lock)
own=$(ls "$main/$built" | grep -vxF "$third_party")
MSYS_NO_PATHCONV=1 robocopy "$(cygpath -w "$main/$built")" "$(cygpath -w "$new/$built")" \
    /E /XD $own /MT:8 /R:0 /W:0 /NFL /NDL /NJH /NJS /NP >/dev/null
[ $? -lt 8 ] || echo "worktree-setup: some third-party builds were not copied; Cargo builds them" >&2
exit 0
