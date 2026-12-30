#!/usr/bin/env bash
# Tests move-release-channel.sh against a local bare repository.
set -euo pipefail

script=$(cd "$(dirname "$0")" && pwd)/move-release-channel.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git init --quiet --bare "$work/origin.git"
git init --quiet "$work/clone"
cd "$work/clone"
git remote add origin "$work/origin.git"

move() { "$script" "$@" >"$work/out" 2>&1 || { cat "$work/out" >&2; exit 1; }; }
expect() {
	got=$(git --git-dir "$work/origin.git" show "release-channels:$1" 2>/dev/null || echo none)
	[ "$got" = "$2" ] || { echo "FAIL: $1 is $got, expected $2" >&2; exit 1; }
}
commits() { git --git-dir "$work/origin.git" rev-list --count release-channels; }

move v1.4.2-dev.9 dev
expect dev v1.4.2-dev.9
expect nightly none
move v1.4.2-dev.10 dev
expect dev v1.4.2-dev.10
echo "ok: the first move creates the branch and dev builds sort by number"

move v1.4.2-dev.9 dev
move v1.4.2-dev.10 dev
move v1.4.2 dev
expect dev v1.4.2-dev.10
[ "$(commits)" = 2 ] || { echo "FAIL: a move that changes nothing made a commit" >&2; exit 1; }
echo "ok: older and repeated releases change nothing"

move v1.4.2-dev.10 nightly
move v1.4.3-dev.1 dev
move v1.4.3 dev nightly
expect dev v1.4.3-dev.1
expect nightly v1.4.3
move v1.4.10 dev nightly
expect dev v1.4.10
expect nightly v1.4.10
echo "ok: a stable release moves only the channels behind it"

# Another run pushes between the fetch and the push of this one.
real=$(command -v git)
mkdir "$work/bin"
cat >"$work/bin/git" <<SH
#!/bin/sh
if [ "\$1" = push ] && [ ! -e "$work/raced" ]; then
	touch "$work/raced"
	PATH="$(dirname "$real"):\$PATH" "$script" v1.5.0 nightly >/dev/null
fi
exec "$real" "\$@"
SH
chmod 755 "$work/bin/git"
PATH="$work/bin:$PATH" move v1.4.10-dev.1 dev
expect dev v1.4.10-dev.1
expect nightly v1.5.0
grep -q retrying "$work/out"
echo "ok: a concurrent move is kept"
