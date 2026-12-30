#!/usr/bin/env bash
# Points release channels at a published release: move-release-channel.sh <tag> <channel>...
# Each channel is a file with one tag on the `release-channels` branch. pi and the install
# scripts read it. A channel only moves forward, so a late or repeated run changes nothing.
set -euo pipefail

tag=$1
shift
branch=release-channels
export GIT_AUTHOR_NAME="github-actions[bot]" GIT_COMMITTER_NAME="github-actions[bot]"
export GIT_AUTHOR_EMAIL="41898282+github-actions[bot]@users.noreply.github.com"
export GIT_COMMITTER_EMAIL="$GIT_AUTHOR_EMAIL"
GIT_INDEX_FILE=$(mktemp -u)
export GIT_INDEX_FILE
trap 'rm -f "$GIT_INDEX_FILE"' EXIT

# Version sort puts v1.4.2-dev.10 after v1.4.2-dev.9 and before v1.4.3.
is_newer() { [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n 1)" = "$1" ]; }

for attempt in 1 2 3 4 5; do
	rm -f "$GIT_INDEX_FILE"
	parent=
	# ls-remote exits with 2 when the branch does not exist yet; any other failure is an error.
	status=0
	git ls-remote --exit-code --heads origin "$branch" >/dev/null || status=$?
	if [ "$status" = 0 ]; then
		git fetch --quiet origin "$branch"
		parent=$(git rev-parse FETCH_HEAD)
		git read-tree "$parent"
	elif [ "$status" != 2 ]; then
		exit "$status"
	fi

	moved=()
	for channel in "$@"; do
		current=
		[ -z "$parent" ] || current=$(git show "$parent:$channel" 2>/dev/null || true)
		if [ -n "$current" ] && ! is_newer "$tag" "$current"; then
			echo "$channel stays at $current"
			continue
		fi
		blob=$(printf '%s\n' "$tag" | git hash-object -w --stdin)
		git update-index --add --cacheinfo "100644,$blob,$channel"
		moved+=("$channel")
	done
	[ "${#moved[@]}" -gt 0 ] || exit 0

	commit=$(git commit-tree "$(git write-tree)" ${parent:+-p "$parent"} -m "chore(channels): ${moved[*]} $tag")
	if git push --quiet origin "$commit:refs/heads/$branch"; then
		echo "${moved[*]} -> $tag"
		exit 0
	fi
	echo "The $branch branch moved; retrying ($attempt)" >&2
	sleep "$attempt"
done
exit 1
