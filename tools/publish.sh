#!/bin/sh
# The one publish path. Builds (or refreshes) the local branch `public-export` from the current
# working tree, with the first-person rig left out (tools/public-strip.py): one commit on
# upstream's master, authored by this repository's own (local) git identity. Then it runs the full
# guard over that branch (tree, commit, identities, refs) and shows a summary. Only after you type
# PUBLISH does it push, to the URL in RR_PUBLIC_URL and nowhere else.
#
#   RR_PUBLIC_URL        where to push (required)
#   RR_PUBLISH_MESSAGE   a file holding the commit message (required; plain words, no tracing talk,
#                        ending with any Co-Authored-By line)
#   RR_UPSTREAM_REF      the commit the export sits on (default upstream/master)
#   RR_PUBLIC_BRANCH     the branch name on the remote (default public-export)
#   RR_PUBLISH_DRY       set to stop after the guard and the summary, before any question
#
# Also set, once, so a plain `git push origin` cannot go around this script:
#   git config remote.origin.pushurl DISABLED-use-tools-publish.sh
#
# It never touches the denylist, the remotes' configuration or your working tree.
set -eu

top=$(git rev-parse --show-toplevel)
cd "$top"
url=${RR_PUBLIC_URL:?set RR_PUBLIC_URL to the URL to push to}
msg=${RR_PUBLISH_MESSAGE:?set RR_PUBLISH_MESSAGE to a file with the commit message}
[ -r "$msg" ] || { echo "publish: cannot read $msg" >&2; exit 1; }
base=$(git rev-parse --verify "${RR_UPSTREAM_REF:-upstream/master}^{commit}")
branch=public-export
remote_branch=${RR_PUBLIC_BRANCH:-public-export}
guard=tools/check_public.sh

# The identity is the repository's own, never the global one
name=$(git config --local user.name || true)
email=$(git config --local user.email || true)
if [ -z "$name" ] || [ -z "$email" ]; then
    echo "publish: set user.name and user.email in this repository's own config (git config --local)" >&2
    exit 1
fi
if [ "$(git symbolic-ref -q HEAD || true)" = "refs/heads/$branch" ]; then
    echo "publish: $branch is checked out; switch to another branch first" >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/tree"
git ls-files -z --cached --others --exclude-standard | tar --null --ignore-failed-read -T - -cf - 2>/dev/null | tar -xf - -C "$work/tree"
python3 -I tools/public-strip.py "$work/tree"

tree=$(GIT_INDEX_FILE="$work/index" git --work-tree="$work/tree" add -A && GIT_INDEX_FILE="$work/index" git write-tree)
when=$(date -u +'%Y-%m-%dT%H:%M:%S +0000')
commit=$(env GIT_AUTHOR_NAME="$name" GIT_AUTHOR_EMAIL="$email" GIT_COMMITTER_NAME="$name" GIT_COMMITTER_EMAIL="$email" \
    GIT_AUTHOR_DATE="$when" GIT_COMMITTER_DATE="$when" git commit-tree "$tree" -p "$base" -F "$msg")
git branch -f "$branch" "$commit"
echo "publish: $branch is now $commit"

echo "publish: running the guard"
"$guard" --tree "$branch"
"$guard" --range "$base..$branch"

printf 'refs/heads/%s %s refs/heads/%s %s\n' "$branch" "$commit" "$remote_branch" "$base" | "$guard" --prepush "$url" "$url"

echo
git log -1 --format='commit  %H%nauthor  %an <%ae>%ndate    %ad' "$branch"
git diff --stat "$base" "$branch" | tail -1
echo "push to $url as $remote_branch"
if [ -n "${RR_PUBLISH_DRY:-}" ]; then
    echo "publish: dry run; nothing pushed"
    exit 0
fi
if [ ! -t 0 ]; then
    echo "publish: not a terminal; nothing pushed" >&2
    exit 1
fi
printf 'Type PUBLISH to push: '
read -r answer
if [ "$answer" != PUBLISH ]; then
    echo "publish: not confirmed; nothing pushed"
    exit 1
fi
git push "$url" "$branch:refs/heads/$remote_branch"
