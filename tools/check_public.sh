#!/bin/sh
# The public-release guard: fails, listing offenders, when the tree holds game assets or
# reverse-engineering notes. See tools/check_public.py (--tree REV, --self-test).
exec python3 -I "$(dirname "$0")/check_public.py" "$@"
