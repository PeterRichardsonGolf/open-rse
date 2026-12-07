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
#                  (data/ is git-ignored here, so the sync leaves it empty)
#   RR_NO_DEFAULT  set to build without the default cargo features (the public tree's set)
#   RR_DISPLAY     the X display the scene tests open their hidden window on (default :1)
#
# The build is stamped with OUR code's ID (RR_BUILD_ID, read by build.rs): this checkout's
# `git describe --always --dirty`, plus a hash of its changes when it has any. The build
# machine's own clone sits at upstream's master, so its HEAD would name the wrong code.
#
#   tools/remote.sh sync           send the changes (new files included) to the build machine
#   tools/remote.sh test [FILTER]  sync, run the tests, list new failures and new passes
#   tools/remote.sh build          sync, build the game (rr)
#   tools/remote.sh fetch DEST     copy the built rr to DEST here
#   tools/remote.sh libtests DEST  sync, build the library's test binary, copy it to DEST here
set -eu

host=${RR_BUILD_HOST:?set RR_BUILD_HOST to the build machine ssh name}
dir=${RR_BUILD_DIR:-rogue-reborn}
features=${RR_FEATURES:-pad}
nodef=${RR_NO_DEFAULT:+--no-default-features}
jobs=${RR_JOBS:-6}
sdl=${RR_SDL_LIB:-}
here=$(git rev-parse --show-toplevel)
baseline="$here/tools/test-baseline.txt"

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
}

run() {
    ssh "$host" "cd $dir && $(env_line)nice -n 19 ionice -c3 $1" </dev/null
}

sync() {
    cd "$here"
    # New files must be in the patch too
    git ls-files --others --exclude-standard -z | xargs -0 -r git add -N
    git diff --binary master | ssh "$host" "cd $dir && git checkout -- . && git clean -fdq src tools examples test-runs docs tests assets scripts LICENSE THIRD_PARTY_NOTICES && git apply${RR_DATA:+ && mkdir -p data && cp -aln $RR_DATA/. data/}"
}

case "${1:-}" in
    sync)
        sync
        ;;
    test)
        sync
        log=$(mktemp)
        # The scene tests must run, not skip: RR_REQUIRE_SCENES makes a skip a failure
        run "env RR_REQUIRE_SCENES=1 cargo test --release -j $jobs $nodef --features $features --no-fail-fast ${2:-} -- --nocapture 2>&1" > "$log" || true
        grep -E '^test result:' "$log" || true
        grep -E '^(SKIPPED|scenes:)' "$log" || true
        if ! grep -q -E '^test result:' "$log"; then
            printf 'NO TEST RESULTS: cargo did not run the tests (full log: %s)\n' "$log"
            exit 1
        fi
        if grep -q -E '^error(\[E[0-9]+\])?: could not compile|^error\[E[0-9]+\]' "$log"; then
            grep -E '^error' -A3 "$log" | head -40
            printf 'BUILD FAILED: the tests did not run (full log: %s)\n' "$log"
            exit 1
        fi
        failed=$(grep -E '\.\.\. FAILED$' "$log" | sed 's/^test //; s/ \.\.\. FAILED$//' | sort -u)
        known=$(grep -v -E '^\s*(#|$)' "$baseline" 2>/dev/null | sort -u || true)
        new=$(printf '%s\n' "$failed" | grep -v -x -F "$known" | grep . || true)
        fixed=$(printf '%s\n' "$known" | grep -v -x -F "$failed" | grep . || true)
        [ -n "$fixed" ] && [ -z "${2:-}" ] && printf 'known failures that now pass (update the baseline):\n%s\n' "$fixed"
        if [ -n "$new" ]; then
            printf 'NEW FAILURES:\n%s\n(full log: %s)\n' "$new" "$log"
            exit 1
        fi
        echo "no new failures (log: $log)"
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
        sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
        exit 2
        ;;
esac
