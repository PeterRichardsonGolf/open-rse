#!/bin/sh
# Checks a text before it is posted: an issue or PR comment, a PR body, release notes, a
# repository description. Same personal-data, denylist and reverse-engineering rules as the push
# guard. Reads FILE, or stdin:
#
#   tools/check_text.sh body.md && gh pr create --body-file body.md ...
#   printf '%s' "$text" | tools/check_text.sh
exec python3 -I "$(dirname "$0")/check_public.py" --text "$@"
