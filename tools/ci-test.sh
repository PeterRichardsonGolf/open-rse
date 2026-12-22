#!/bin/sh
# Runs `cargo test` with the arguments given and fails only on tests that are not in
# tools/ci-baseline.txt (the known failures of a build without the game's data). Used by the CI
# job; also runs by hand:  tools/ci-test.sh --features pad
#
#   RR_CI_LOG  where the full cargo output goes (default ci-test.log)
set -u

baseline=$(dirname "$0")/ci-baseline.txt
log=${RR_CI_LOG:-ci-test.log}

cargo test "$@" --no-fail-fast > "$log" 2>&1
code=$?
grep -E '^(test result:|error)' "$log" || true

if ! grep -q -E '^test result:' "$log"; then
    echo "NO TEST RESULTS: cargo did not run the tests (full log: $log)"
    tail -n 40 "$log"
    exit 1
fi

# Each target prints its failed tests under a "failures:" heading, four spaces in
failed=$(sed -n '/^failures:$/,/^test result:/p' "$log" | grep -E '^    [A-Za-z_]' | sed 's/^ *//' | sort -u)
known=$(grep -v -E '^\s*(#|$)' "$baseline" 2>/dev/null | sort -u || true)
new=$(printf '%s\n' "$failed" | grep . | grep -v -x -F "$known" || true)
fixed=$(printf '%s\n' "$known" | grep . | grep -v -x -F "$failed" || true)

if [ -n "$fixed" ]; then
    printf 'known failures that now pass (update tools/ci-baseline.txt):\n%s\n' "$fixed"
fi
if [ -n "$new" ]; then
    printf 'NEW FAILURES:\n%s\n(full log: %s)\n' "$new" "$log"
    exit 1
fi
if [ "$code" -ne 0 ] && [ -z "$failed" ]; then
    echo "cargo test failed without a failed test (full log: $log)"
    tail -n 40 "$log"
    exit 1
fi
echo "no new failures (log: $log)"
