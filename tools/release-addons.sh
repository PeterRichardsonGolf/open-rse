#!/bin/sh
# Puts the add-on pictures into a laid out package: tools/release-addons.sh FOLDER
#
# Pictures never go into git, so they are kept as one zip on a release of this repository, named here
# with its checksum. To change them: publish a new addons-N release and change these two lines. Publish it as a
# PRE-RELEASE: as a full release it becomes the repository's "Latest", which launchers install instead of
# the game. It must be published, not a draft: the job's token cannot read a draft.
set -eu
tag=addons-1
sum=dc8d04d599cff1922c9baf95a026a4ee373ff47a47b92e15b6d222b73c851aff
folder=${1:?which package folder?}
python=$(command -v python3 || command -v python)
work=$(mktemp -d)
gh release download "$tag" --repo "$GITHUB_REPOSITORY" --pattern open-rse-addons.zip --dir "$work"
printf '%s  %s\n' "$sum" "$work/open-rse-addons.zip" | sha256sum -c -
"$python" -m zipfile -e "$work/open-rse-addons.zip" "$folder"
test -f "$folder/addons/CREDITS.txt"
