#!/bin/sh
# Hard-links a folder of game data into this checkout's data/ (git-ignored, so a sync leaves it empty), run from the
# checkout's top folder by tools/remote.sh on the build machine:
#
#   sh tools/data_overlay.sh SOURCE
#
# data/golden-tapes becomes exactly SOURCE's golden-tapes (none when SOURCE has none), so a tape missing from SOURCE is
# missing here too. SOURCE's tapes are read into a new folder inside data/ first, and only then does that folder take
# the old one's place: nothing is removed before the source has been read, and when the new folder cannot be put in
# place the old one is put back (or, when even that fails, kept beside it and named). One run at a time changes a
# checkout's tapes (a lock in data/), and a run removes only its own work folders.
# When SOURCE and data/ are the same folder (by a symlink or any other path) nothing is touched. When one lies inside the
# other the run stops with an error: that layout is not supported.
set -eu

src=$(realpath -e -- "${1:?the folder of game data}")
mkdir -p data
dst=$(realpath -e -- data)

if [ "$src" = "$dst" ]; then
    printf 'data_overlay: data/ is %s: nothing to copy, nothing touched\n' "$src" >&2
    exit 0
fi
case "$dst/" in
    "$src/"*)
        printf 'data_overlay: data/ (%s) lies inside the data folder %s: not supported, nothing touched\n' "$dst" "$src" >&2
        exit 1
        ;;
esac
case "$src/" in
    "$dst/"*)
        printf 'data_overlay: the data folder %s lies inside data/ (%s): not supported, nothing touched\n' "$src" "$dst" >&2
        exit 1
        ;;
esac

# One run at a time for this data/: the lock is held until the script ends
exec 9>"$dst/.golden-tapes.lock"
if ! flock -w 600 9; then
    printf 'data_overlay: another run has held %s for ten minutes: stopped, nothing touched\n' "$dst/.golden-tapes.lock" >&2
    exit 1
fi

live="$dst/golden-tapes"
stage=$(mktemp -d "$dst/.golden-tapes.new.XXXXXX")
aside=""
# This run's own work goes when the run ends; the old tapes go only once the new ones are in place
keep_aside=""
cleanup() {
    rm -rf -- "$stage"
    if [ -n "$aside" ] && [ -z "$keep_aside" ]; then
        rm -rf -- "$aside"
    fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

if [ -d "$src/golden-tapes" ]; then
    cp -al -- "$src/golden-tapes/." "$stage/"
fi
# The tapes read: the old folder (a folder, or a link, which is moved and never followed) steps aside, the new one
# takes its place
if [ -e "$live" ] || [ -L "$live" ]; then
    aside=$(mktemp -d "$dst/.golden-tapes.old.XXXXXX")
    keep_aside=1
    mv -T -- "$live" "$aside/golden-tapes"
fi
if [ -e "$live" ] || [ -L "$live" ] || ! mv -T -- "$stage" "$live"; then
    printf 'data_overlay: the new tapes could not be put in %s\n' "$live" >&2
    if [ -n "$aside" ]; then
        if [ ! -e "$live" ] && [ ! -L "$live" ] && mv -T -- "$aside/golden-tapes" "$live"; then
            keep_aside=""
            printf 'data_overlay: the old tapes are back in %s\n' "$live" >&2
        else
            printf 'data_overlay: the old tapes could not be put back; they are kept in %s\n' "$aside/golden-tapes" >&2
        fi
    fi
    exit 1
fi
keep_aside=""
# The rest of the data, beside what is there (the tapes are there already)
cp -aln -- "$src/." "$dst/"
