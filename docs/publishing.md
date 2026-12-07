# Publishing safely

Nothing from the game, nothing personal and nothing about the machine this was built on may leave
the repository. One guard, `tools/check_public.sh`, enforces it on commits and pushes.

## What it checks

Always, for every remote:

- Game assets: by extension, by folder (`data/`, `music/`, `addons/`, `debug/`, `sessions/`), by
  magic bytes, and any binary that is not a plain picture.
- Personal data: every word or phrase of a private denylist, emails other than the noreply
  addresses, home folder paths, IP addresses, `user@host` forms, session temp paths, keys,
  tokens, `.env` files, MAC addresses, in file contents, file names, commit messages and ref names.
- Identities: the author and committer of every pushed commit, and the tagger of every pushed tag,
  must be the identity named in the denylist as `meta-ok:`. Signed commits and tags are refused
  (`RR_GUARD_ALLOW_SIGNED=1` allows them).
- Hidden data: picture metadata (EXIF, XMP, text chunks, comments; GPS tags and camera make or
  model fail), SVG document names and creators, UTF-16 and UTF-32 text, long base64 runs, compiled
  files, and names that never belong (`CLAUDE.md`, `.claude/`, `*.jsonl`, keys...).

For public pushes only: reverse-engineering notes in comments and docs, anything listed in
`tools/public-exclude.txt` (the first-person rig), submodules and LFS, any ref but
`public-export`, and any commit of the private history.

## The private denylist

It lives outside the repository: `~/.config/rogue-reborn/guard-denylist.txt`, mode 600 (override
with `RR_GUARD_DENYLIST`). Create or extend it from this machine with `tools/guard-init.sh`, then
add your real name, aliases and anything else by hand. One entry a line, `#` comments, matched
case-insensitively as a whole word or phrase (IP addresses exactly). `meta-ok:ENTRY` lines are
allowed in commit author and committer fields only. A missing file makes the guard refuse
everything. Never copy it into the repository, a test or a report; the guard's output names
"denylist entry #N", never the text.

False positives go in `tools/guard-allow.txt` as `path:pattern  # reason`.

## Using it

    tools/install-hooks.sh            # pre-commit, commit-msg, pre-push
    tools/check_public.sh --tree REF  # a whole branch
    tools/check_public.sh --range A..B  # every commit in a range
    tools/check_text.sh body.md       # before posting through gh
    tools/check_public.sh --binary rr # the strings of a release binary
    tools/check_public.sh --self-test

## Publishing

`tools/publish.sh` is the one way out: it builds `public-export` (one commit on upstream's
master, rig left out, the repository's own identity), runs the full guard, shows a summary and
pushes to `RR_PUBLIC_URL` only after you type `PUBLISH`. Set this once, so a plain push to the
fork cannot go around it:

    git config remote.origin.pushurl DISABLED-use-tools-publish.sh

## Release builds

A binary carries the paths it was built from. Build releases with the paths remapped and
stripped, then check the result:

    RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=." \
        cargo build --release --no-default-features --features pad
    strip target/release/rr
    tools/check_public.sh --binary target/release/rr
