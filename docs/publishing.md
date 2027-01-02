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
        cargo build --release --no-default-features --features pad,launcher
    strip target/release/rr target/release/rrlab target/release/rrlaunch target/release/rrsrv
    tools/check_public.sh --binary target/release/rr    # and rrlab, rrlaunch, rrsrv
    python3 -I tools/package.py lay linux VERSION target/release dist
    python3 -I tools/package.py archive dist/open-rse-VERSION-linux-x64

The package is portable: the launcher `open-rse` on top, the other programs in `bin/`, and
`portable.txt`, which makes everything be written to a `userdata` folder beside it. Add-on pictures
go in `addons/` on top, added between the two steps. On Windows: `windows` and the built folder of
`x86_64-pc-windows-gnu`, which gives a `.zip`.

## CI

`.github/workflows/ci.yml` builds on Linux and makes a Windows release build. The same file runs
in the private repository and in the public fork.

- Triggers: nightly at 09:30 UTC (skipped when the commit is the one the last successful nightly
  already ran), the Run workflow button, and a push to `master` or `public-export`. A push to any
  other branch runs it only when a file under `.github/workflows/` changes
  (`ci-workflow-edit.yml` calls `ci.yml` for that). One run per ref; a newer push cancels the older.
- Free minutes: standard runners only, no larger runners, no macOS, artifacts kept 7 days. The
  private repository has 2000 free minutes a month and Windows minutes count double, so never add
  a trigger on every push there. The account has no payment method: if Actions says "Usage
  blocked", stop and use the public fork's runs.
- Linux: `cargo build --all-targets` and `tools/ci-test.sh` with the `pad-static` feature (SDL3
  built from source, since Ubuntu 24.04 has no SDL3 package). There is no game data and no
  display on CI: a test that needs `data/` skips with a `SKIPPED` line. The job fails only on
  failures not listed in `tools/ci-baseline.txt`.
- Release builds, for Windows (`x86_64-pc-windows-gnu`) and Linux (built on Ubuntu 22.04, so older
  systems can run it): the build above with `pad-static,launcher` (SDL3 is linked in), then
  `rr --help`. Tests do not run there. The artifacts `rr-windows-x64` and `rr-linux-x64` hold
  `open-rse-<commit>-windows-x64.zip` and `open-rse-<commit>-linux-x64.tar.gz`, laid out by
  `tools/package.py` as above: the launcher, `bin/` with the game `rr`, `rrlab` and `rrsrv`,
  `portable.txt`, the licence files (`LIBRARY_LICENSES.txt`, made by `tools/licences.py`, has those of every linked library) and, on Windows, any DLL they import from the MinGW
  folder.
- A release: `.github/workflows/release.yml` is started by its Run workflow button on `main` with a version such as
  `v0.1.0-pre.1` (the tag is then made when the draft is published), or by a pushed tag `v<VERSION>`. Start it when
  no other CI run on `main` is going: one cancels the other. It runs `ci.yml` with that version, adds the pictures (`tools/release-addons.sh`: a zip on the release `addons-1`, checked by
  its checksum, as pictures never go into git), makes the Arch package (`tools/arch/make.sh`) and puts the
  files, their `SHA256SUMS` and `docs/release-notes/<version>.md` on a draft release. CI never publishes it: the
  owner looks at the draft and does.
- Before any upload, download both and run `tools/check_public.sh --binary` on every program: the
  private denylist is not on CI, so the job only checks the binary for the runner's own paths.
