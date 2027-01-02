#!/bin/sh
# Builds and tests this checkout on another machine over ssh: sends the working tree's changes
# against upstream's master as a patch, runs cargo there, and compares the failing tests with the
# known ones in tools/test-baseline.txt.
#
#   RR_BUILD_HOST  the build machine's ssh name (required)
#   RR_BUILD_DIR   a clone of this repository there, at upstream's master (default rogue-reborn)
#   RR_FEATURES    cargo features (default "pad")
#   RR_SDL_LIB     the folder holding libSDL3 on the build machine, for linking and running tests
#   RR_JOBS        cargo jobs (default 6)
#   RR_DATA        a folder of game data on the build machine, hard-linked into data/ after each sync
#                  (data/ is git-ignored here, so the sync leaves it empty) by tools/data_overlay.sh,
#                  which makes data/golden-tapes exactly its tapes, touches nothing when it is data/
#                  itself and stops the run when one lies inside the other; also given to the tests, whose
#                  data checks then fail instead of skipping
#   RR_NO_DEFAULT  set to build without the default cargo features (the public tree's set)
#   RR_DISPLAY     the X display the scene tests open their hidden window on (default :1)
#   RR_INIT        a shell command run there before cargo, e.g. '. ~/.cargo/env' where cargo is
#                  not on the login PATH
#   RR_WRAP        a command cargo runs under there, e.g. a resource cap on a shared machine
#                  ('systemd-run --user --scope -p MemoryMax=3G')
#
# The build is stamped with OUR code's ID (RR_BUILD_ID, read by build.rs): this checkout's
# `git describe --always --dirty`, plus a hash of its changes when it has any. The build
# machine's own clone sits at upstream's master, so its HEAD would name the wrong code.
#
#   tools/remote.sh sync           send the changes (new files included) to the build machine
#   tools/remote.sh test [FILTER]  sync, run the tests, list new failures and new passes
#   tools/remote.sh build          sync, build the game (rr)
#   tools/remote.sh build-id       print the ID a build of this checkout is stamped with (new files
#                                  are marked with `git add -N` first, as a sync does)
#   tools/remote.sh fetch DEST     copy the built rr to DEST here
#   tools/remote.sh libtests DEST  sync, build the library's test binary, copy it to DEST here
#   tools/remote.sh check-log LOG [FILTER]  give a saved test log the verdict `test` gives (no ssh)
set -eu

here=$(git rev-parse --show-toplevel)
baseline="$here/tools/test-baseline.txt"

# The verdict on a test run's log; $2 is the filter it ran with, if any. A test binary that dies
# by a signal (a crash) prints no result or FAILED line for the tests it never ran, so it is
# looked for on its own: cargo says its process "didn't exit successfully" with the signal.
check_log() {
    log=$1
    grep -E '^test result:' "$log" || true
    grep -E '^(SKIPPED|scenes:)' "$log" || true
    if grep -q -E '^error(\[E[0-9]+\])?: could not compile|^error\[E[0-9]+\]' "$log"; then
        grep -E '^error' -A3 "$log" | head -40
        printf 'BUILD FAILED: the tests did not run (full log: %s)\n' "$log"
        return 1
    fi
    crashed=$(grep -E "process didn't exit successfully: .*\(signal: " "$log" || true)
    if [ -n "$crashed" ]; then
        printf '%s\n' "$crashed" | while IFS= read -r line; do
            exe=$(printf '%s\n' "$line" | sed -E 's/^[^`]*`([^ `]+).*$/\1/')
            printf 'CRASHED: %s\n' "$(basename "$exe")"
            printf '%s\n' "$line" | sed -E 's/^.*(\(signal: [^)]*\)).*$/  \1/'
        done
        printf -- '--- the lines before each crash ---\n'
        awk '{ ring[NR % 24] = $0 } /process didn.t exit successfully: .*\(signal: / { for (i = NR - 23; i <= NR; i++) if (i > 0) print ring[i % 24]; print "---" }' "$log"
        printf 'A TEST BINARY CRASHED: the tests after the crash did not run (full log: %s)\n' "$log"
        return 1
    fi
    if ! grep -q -E '^test result:' "$log"; then
        printf 'NO TEST RESULTS: cargo did not run the tests (full log: %s)\n' "$log"
        return 1
    fi
    failed=$(grep -E '\.\.\. FAILED$' "$log" | sed -E 's/^.*test ([^ ]+) \.\.\. FAILED$/\1/' | sort -u)
    known=$(grep -v -E '^\s*(#|$)' "$baseline" 2>/dev/null | sort -u || true)
    new=$(printf '%s\n' "$failed" | grep -v -x -F "$known" | grep . || true)
    fixed=$(printf '%s\n' "$known" | grep -v -x -F "$failed" | grep . || true)
    [ -n "$fixed" ] && [ -z "${2:-}" ] && printf 'known failures that now pass (update the baseline):\n%s\n' "$fixed"
    if [ -n "$new" ]; then
        printf 'NEW FAILURES:\n%s\n(full log: %s)\n' "$new" "$log"
        return 1
    fi
    echo "no new failures (log: $log)"
}

if [ "${1:-}" = check-log ]; then
    check_log "${2:?a saved test log}" "${3:-}"
    exit $?
fi

host=${RR_BUILD_HOST:?set RR_BUILD_HOST to the build machine ssh name}
dir=${RR_BUILD_DIR:-rogue-reborn}
features=${RR_FEATURES:-pad}
nodef=${RR_NO_DEFAULT:+--no-default-features}
jobs=${RR_JOBS:-6}
sdl=${RR_SDL_LIB:-}

# Call after sync: the new files are then in the diff
build_id() {
    id=$(cd "$here" && git describe --always --dirty)
    patch=$(cd "$here" && git diff HEAD | sha1sum | cut -c1-6)
    # A tree whose only changes are new files may not say -dirty
    case "$id" in
        *-dirty) ;;
        *) [ "$patch" = "$(printf '' | sha1sum | cut -c1-6)" ] || id="$id-dirty" ;;
    esac
    case "$id" in
        *-dirty) id="$id.$patch" ;;
    esac
    printf '%s' "$id"
}

env_line() {
    printf 'RR_BUILD_ID="%s" DISPLAY="%s" ' "$(build_id)" "${RR_DISPLAY:-:1}"
    if [ -n "$sdl" ]; then
        printf 'RUSTFLAGS="-L %s" LD_LIBRARY_PATH="%s" ' "$sdl" "$sdl"
    fi
    # The tests that need the game data fail, not skip, when it was given
    if [ -n "${RR_DATA:-}" ]; then
        printf 'RR_DATA="%s" ' "$RR_DATA"
    fi
}

run() {
    ssh "$host" "${RR_INIT:+$RR_INIT && }cd $dir && $(env_line)nice -n 19 ionice -c3 ${RR_WRAP:+$RR_WRAP }$1" </dev/null
}

sync() {
    cd "$here"
    # New files must be in the patch too
    git ls-files --others --exclude-standard -z | xargs -0 -r git add -N
    # The same changes as last time are left alone: a file written again counts as changed, and all would be compiled again
    patch=$(git diff --binary master | sha1sum | cut -c1-40)
    same="s=\$(git rev-parse --git-path rr-synced) && [ \"\$(cat \"\$s\" 2>/dev/null)\" = \"$patch \$(git diff --binary HEAD | sha1sum | cut -c1-40)\" ]"
    if ssh "$host" "cd $dir && $same${RR_DATA:+ && sh tools/data_overlay.sh $RR_DATA}" </dev/null; then
        return 0
    fi
    git diff --binary master | ssh "$host" "cd $dir && rm -f \"\$(git rev-parse --git-path rr-synced)\" && git checkout -- . && git clean -fdq src tools examples test-runs docs tests assets scripts screenshots .github LICENSE THIRD_PARTY_NOTICES && git apply${RR_DATA:+ && sh tools/data_overlay.sh $RR_DATA} && echo \"$patch \$(git diff --binary HEAD | sha1sum | cut -c1-40)\" > \"\$(git rev-parse --git-path rr-synced)\""
}

case "${1:-}" in
    sync)
        sync
        ;;
    test)
        sync
        log=$(mktemp)
        # The scene tests must run, not skip: RR_REQUIRE_SCENES makes a skip a failure
        # With a filter only the parts that hold tests are built, not the example programs, and the compiler's work is kept
        # for the next run. The whole suite builds everything, from nothing kept.
        parts= keep=0
        if [ -n "${2:-}" ]; then
            keep=1
            case " $2 " in
                *" --lib "* | *" --bin "* | *" --bins "* | *" --test "* | *" --tests "* | *" --example "* | *" --examples "* | *" --all-targets "*) ;;
                *) parts="--lib --bins --test '*'" ;;
            esac
        fi
        run "env RR_REQUIRE_SCENES=1 CARGO_INCREMENTAL=$keep cargo test --release -j $jobs $nodef --features $features --no-fail-fast $parts ${2:-} -- --nocapture 2>&1" > "$log" || true
        check_log "$log" "${2:-}" || exit 1
        ;;
    build-id)
        # New files count, as in a sync
        cd "$here" && git ls-files --others --exclude-standard -z | xargs -0 -r git add -N
        build_id
        echo
        ;;
    build)
        sync
        run "cargo build --release -j $jobs $nodef --features $features --bin rr 2>&1 | grep -E '^(error|warning)|Finished' -A5"
        ;;
    fetch)
        scp -q "$host:$dir/target/release/rr" "${2:?a destination}"
        ;;
    libtests)
        sync
        exe=$(run "cargo test --release -j $jobs $nodef --features $features --lib --no-run 2>&1" | sed -n 's/.*Executable.*(\(.*\))/\1/p' | tail -1)
        scp -q "$host:$dir/$exe" "${2:?a destination}"
        ;;
    *)
        sed -n '2,25p' "$0" | sed 's/^# \{0,1\}//'
        exit 2
        ;;
esac
