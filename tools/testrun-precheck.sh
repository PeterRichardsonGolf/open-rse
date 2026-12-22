#!/bin/sh
# Prechecks every test card on the build machine before a tester's session: each card's scene is
# played through hidden (`rr --testrun-check`), its result and its last frame kept, so the session
# pack (tools/testrun_pack.py) serves the tester only what changed and holds what is broken.
# Run it from this checkout, after `tools/remote.sh build`, with the same settings:
#
#   RR_BUILD_HOST  the build machine's ssh name (required)
#   RR_BUILD_DIR   the folder there that tools/remote.sh builds in (required)
#   RR_SDL_LIB     the folder holding libSDL3 on the build machine, for running rr and building rrlab
#   RR_DISPLAY     the X display the hidden windows open on (required: a display nobody looks at)
#
#   tools/testrun-precheck.sh precheck [-j N]   check every card (N at a time, default 3)
#   tools/testrun-precheck.sh frames            compare the new frames with the references
#   tools/testrun-precheck.sh fetch             copy the results here and write held.md
#   tools/testrun-precheck.sh promote FILE      make the frames of FILE's cards the references
#
# Each takes `--build B` for another build than this checkout's (the ID tools/remote.sh stamps).
# On the build machine: $HOME/rr-precheck/<build>/ (precheck.jsonl, frames/<list>/<test>.png,
# logs/<list>/<test>.txt, frames.tsv) and $HOME/rr-refs/<list>/<test>.png (+ .txt: build, rev,
# seed). Here: .superpowers/testrun/<build>/. Every check runs under a scratch XDG_DATA_HOME, so
# what a held card writes never reaches anyone's results.
set -eu

host=${RR_BUILD_HOST:?set RR_BUILD_HOST to the build machine ssh name}
dir=${RR_BUILD_DIR:?set RR_BUILD_DIR to the folder tools/remote.sh builds in}
sdl=${RR_SDL_LIB:-}
display=${RR_DISPLAY:?set RR_DISPLAY to the display the hidden windows open on}
here=$(git rev-parse --show-toplevel)

# ours: 3 checks at a time, so the build machine (16 cores) keeps room for 3 other test suites
jobs=3
# ours: a check that has not ended in 5 minutes is stuck (the longest cards take about a minute)
limit=300

cmd=${1:-}
[ $# -gt 0 ] && shift
file=
build=
while [ $# -gt 0 ]; do
    case "$1" in
        -j) jobs=${2:?-j expects a number}; shift 2 ;;
        --build) build=${2:?--build expects a build}; shift 2 ;;
        *) file=$1; shift ;;
    esac
done

# The build these files are of: --build, else the folder a promote file is in, else this checkout's
if [ -z "$build" ] && [ -n "$file" ] && [ -f "$file" ]; then
    case "$(cd "$(dirname "$file")" && pwd)" in
        "$here/.superpowers/testrun/"*) build=$(basename "$(cd "$(dirname "$file")" && pwd)") ;;
    esac
fi
[ -n "$build" ] || build=$("$here/tools/remote.sh" build-id)

case "$cmd" in
    precheck)
        # The rr that `tools/remote.sh build` left must be this build's
        # (RR_SDL_LIB goes in double quotes: empty it stays an argument, and $HOME in it is the build machine's)
        ssh "$host" sh -s -- "$dir" "$build" "$jobs" "$display" "\"$sdl\"" "$limit" <<'REMOTE'
set -eu
cd "$1"
build=$2 jobs=$3 display=$4 sdl=$5 limit=$6
root=$HOME/rr-precheck/$build
if [ ! -x target/release/rr ] || ! grep -q -a -F "$build" target/release/rr; then
    echo "the build folder's rr is not build $build: run tools/remote.sh build first"
    exit 1
fi
rm -rf "$root/frames" "$root/logs" "$root/scratch" "$root/precheck.jsonl" "$root/frames.tsv"
mkdir -p "$root/frames" "$root/logs" "$root/scratch" "$HOME/rr-precheck/cache"
DISPLAY=$display LD_LIBRARY_PATH=$sdl XDG_DATA_HOME=$root/scratch/order XDG_CACHE_HOME=$HOME/rr-precheck/cache \
    target/release/rr --testrun order | awk -F '\t' 'NF == 3' > "$root/order.txt"
# One card: its check (after the card before it, unless the level is loaded again), its log, and its line
cat > "$root/card.sh" <<'CARD'
name=$1 after=$2 how=$3
list=${name%%/*} test=${name#*/}
log=$PRE_ROOT/logs/$list/$test.txt
mkdir -p "$PRE_ROOT/logs/$list" "$PRE_ROOT/frames/$list"
set -- --testrun test-runs --testrun-check "$list" "$test" --json
if [ "$how" != shell ]; then
    set -- "$@" --ref-frame "$PRE_ROOT/frames/$list/$test.png" --window-size 1920x1080
    [ "$after" = - ] || set -- "$@" --after "${after%%/*}:${after#*/}"
fi
# The command as it can be run again in the build folder, with $HOME as it is written
printf '# rr %s\n' "$*" | sed "s|$HOME/|\$HOME/|g" > "$log"
began=$(date +%s.%N)
code=0
DISPLAY=$PRE_DISPLAY LD_LIBRARY_PATH=$PRE_SDL XDG_DATA_HOME=$PRE_ROOT/scratch/$list.$test XDG_CACHE_HOME=$PRE_ROOT/scratch/cache.$list.$test RR_SOUND_NULL=1 \
    nice -n 19 ionice -c3 timeout -k 10 "$PRE_LIMIT" target/release/rr "$@" >> "$log" 2>&1 || code=$?
ended=$(date +%s.%N)
frame=
[ -f "$PRE_ROOT/frames/$list/$test.png" ] && frame=frames/$list/$test.png
python3 -I tools/testrun_precheck.py line --list "$list" --test "$test" --code "$code" --log "$log" --build "$PRE_BUILD" \
    --seconds "$(awk "BEGIN { print $ended - $began }")" --frame "$frame" --limit "$PRE_LIMIT" --out "$PRE_ROOT/precheck.jsonl"
rm -rf "$PRE_ROOT/scratch/$list.$test" "$PRE_ROOT/scratch/cache.$list.$test"
echo "$code $name"
CARD
export PRE_ROOT=$root PRE_BUILD=$build PRE_DISPLAY=$display PRE_SDL=$sdl PRE_LIMIT=$limit
began=$(date +%s)
echo "precheck of build $build: $(wc -l < "$root/order.txt") cards, $jobs at a time"
xargs -P "$jobs" -n 3 sh "$root/card.sh" < "$root/order.txt"
rm -rf "$root/scratch"
count() { grep -c "\"result\":\"$1\"" "$root/precheck.jsonl" || true; }
echo "pass $(count pass), fail $(count fail), held $(count held) in $(( $(date +%s) - began )) s"
REMOTE
        ;;
    frames)
        ssh "$host" sh -s -- "$dir" "$build" "\"$sdl\"" <<'REMOTE'
set -eu
cd "$1"
build=$2 sdl=$3
root=$HOME/rr-precheck/$build
# The SDL folder only when one is given: an empty -L breaks cargo
RUSTFLAGS="${sdl:+-L $sdl}" LD_LIBRARY_PATH=$sdl nice -n 19 ionice -c3 cargo build --release --bin rrlab 2>&1 | grep -E '^error' -A5 || true
mkdir -p "$root/frames"
LD_LIBRARY_PATH=$sdl target/release/rrlab testrun-frames --refs "$HOME/rr-refs" --new "$root/frames" --lists test-runs --out "$root/frames.tsv"
cut -f3 "$root/frames.tsv" | sort | uniq -c
REMOTE
        ;;
    fetch)
        dest=$here/.superpowers/testrun/$build
        mkdir -p "$dest"
        ssh "$host" sh -s -- "$build" <<'REMOTE' | tar xf - -C "$dest"
set -eu
cd "$HOME/rr-precheck/$1"
set --
for f in precheck.jsonl frames.tsv order.txt logs; do
    [ -e "$f" ] && set -- "$@" "$f"
done
tar cf - "$@"
REMOTE
        python3 -I "$here/tools/testrun_precheck.py" held --in "$dest" --frames "\$HOME/rr-precheck/$build"
        echo "fetched into $dest (held.md)"
        ;;
    promote)
        [ -n "$file" ] && [ -f "$file" ] || { echo "promote expects the file of cards (promote.txt)"; exit 2; }
        ssh "$host" sh -s -- "$dir" "$build" <<REMOTE
set -eu
cd "\$1"
python3 -I tools/testrun_precheck.py promote --root "\$HOME/rr-precheck/\$2" --refs "\$HOME/rr-refs" --build "\$2" --lists test-runs <<'NAMES'
$(cat "$file")
NAMES
REMOTE
        ;;
    *)
        sed -n '2,21p' "$0" | sed 's/^# \{0,1\}//'
        exit 2
        ;;
esac
