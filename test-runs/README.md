# Test lists (TEST RUN)

One TOML file per feature: the scenes the game stages one after another while the tester looks
and gives a verdict. Write a list with the feature and commit it with the code; the tester plays
it; read the results from the data folder (`~/.local/share/rogue-reborn/test-runs/`).

```toml
id = "ai-teammates"        # the results file's name
feature = "AI teammates"   # shown on the card

[[test]]
id = "follow-corridor"     # unique in the list: lowercase letters, digits, dashes
rev = 1                    # raise it when the feature changes: a passed test is played again
title = "Team follows you down a narrow ditch"            # 50 characters at most
check = ["They come along in single file", "Nobody is stuck"]   # 1 to 3 lines, 60 characters at most
level = "rm05"             # as --level
steps = ["terrorists none", "pos 42060,31967,37460 180", "team 3", "wait 1", "walk 8 W"]
# optional: difficulty = "medium" (easy, medium, hard), team = 3 (0 to 7 teammates),
#   free_play = true (the tester stages the scene: no steps needed),
#   keep_level = true (the same level, difficulty, team and terrorists as the test before: no reload),
#   mission = "cl01_hrc" (play the level as that mission: its kind, victory conditions, hostages and extraction; as --mission),
#   terrorists = 12 (how many terrorists a hunt mission places, 1 to 30; as --terrorists),
#   plan_teams = true (the mission's plan gives the teams: yours with its own members, and the others walking their plans; the player starts at the plan's insertion point),
#   card = "top-left" | "bottom-left" | "bottom-right" (the card's corner),
#   expect = ["no_stuck", "team_within 600 after 8"] (auto-checks, below),
#   seed = 7 (a number from 0; a list may have one too, at its top, and a test's own wins),
#   fps = 60 (the frame rate the scene should keep, 1 to 1000)
```

The card's font has letters, digits and `. , : ; ' ! ? ( ) % / + = _ < > -`. Anything else is a
lint error.

## Steps

They run in game time, one after the other, once the level is in play. Positions are the feet
in map space, as the F2 dump gives them; a yaw is the dump's too (0 faces +z, 90 faces -x, 180
faces -z).

| Step | What it does |
|---|---|
| `wait <seconds>` | waits |
| `pos x,y,z yaw` | the player to a spot, facing yaw |
| `team <n>` | the team beside the player, behind them where there is room |
| `member <n> x,y,z` | member n (from 1) to a spot |
| `down <n>` | member n is shot dead |
| `terrorists none` | no terrorists but the ones set down below (`keep`, the default, leaves the mission's own) |
| `terrorist x,y,z yaw [aware\|idle]` | one armed terrorist, from the level's mission, facing yaw (as `pos`'s yaw) |
| `hostage x,y,z` | one hostage from the level's mission |
| `order hold\|regroup\|go` | an order to the team (`go` goes where the player looks) |
| `look x,y,z` | the player turns toward a point |
| `key <NAME> down\|up` | a key, by its bind name (`SPACE`, `LEFTCTRL`) |
| `walk <seconds> <keys>` | holds keys: `W A S D` move, `R` aims (+walk), `N` walks slowly, `C` crouches; the step runs unless `N` or `R` |
| `console <line>` | a console line |
| `god on\|off` | the player takes no harm |
| `last-terrorist x,y,z yaw` | the mission's terrorists but one are shot dead where they stand, and that one is put at the spot facing yaw; the mission's rules stay on, so killing it completes a "kill all terrorists" mission (`terrorists none` turns the rules off) |

`order`, `team`, `member` and `key` read where the player faces (a NumPad room order aims where
the crosshair is), so they wait a moment after a `pos` or a `look`.

## Shell cards: the original's menus

A card with `shell = "main_menu"` (or `custom_mission`, `training`, `options`, `credits`) plays the
menus (data/menus.toml, see tools/menus_extract.py) instead of a level: it has no `level`, and it is
played hidden, not in a tester's game (`rr --testrun` leaves it out of its queue):
`rr --testrun-check menus <id>` prints PASS or FAIL for each expect line, and
`rr --testrun-setup menus <id> --screenshot f.png --window-size 1920x1080` takes the picture; with
`--clip DIR` it also writes a frame after each step, so a focus moving step by step can be looked at.

| Step | What it does |
|---|---|
| `pad up\|down\|left\|right\|a\|b\|lb\|rb` | a pad button pressed (the d-pad, A or CROSS, B or CIRCLE, the bumpers) |
| `click x,y` | the mouse's button pressed and let go at a point of the 640x480 grid |
| `key <NAME> down` | a key, as a game card's (UPARROW, ENTER, ESCAPE...) |
| `console <line>`, `wait <seconds>` | as a game card's |

| Line | Kind | Holds when |
|---|---|---|
| `screen <name>` | state | the shell shows that screen (`options` while its window is open) |
| `focus <key or id>` | state | that widget has the focus: its text key (`mmw_training`) or, for a list, its id |
| `starts <words>` | reaching | the shell asked to start the game with these words (`--terrorists 21`) |

## Setup: waiting, skipping and reporting

A scene's steps run while the card says SETTING UP. A wait of 20 s or more is run through at 8 ticks a
frame (the game ticks the same fixed steps, so a scripted run is the same scene for its seed) except for
its last 2 s, and the card counts down the scripted seconds left: `SETTING UP: FAST FORWARD, 42 S LEFT`.
During setup the keys work: RCTRL + NumPad 5 (pad: View+Menu, then Y) skips the card, recorded as a skip
with the note `skipped during setup`; RCTRL + NumPad 8 (pad: B) reports it: a fail with a mark (F2 dump and
events) and the note `stuck in setup, at step <step>`, then the note box. If setup takes 20 s longer than its
script the card says `SETUP STUCK? 5 SKIP, 8 REPORT`. The control file's `skip` does the same as the skip key.
A step that finds no floor retries for 90 frames before the scene is abandoned (it logs `waiting for a floor`).

A test run never writes the player's config file, and the settings a card changes with `console` are put back
when the next card is staged in the same game.

## Checking and playing

`rr --testrun lint` checks every list: ids, revs, check lines, levels (with the game's data in
`data/`), steps, and that a scene is staged. `rr --testrun-setup <list> <test> --screenshot f.png`
sets one scene up without a window on screen and prints what it staged (the team, the
terrorists, the order's caption); add `--third-person --view-orbit 180` to see the team behind
the player. `rr --testrun` plays every list with a test not done, `rr --testrun <file or folder>`
plays those.

### Keys

Hold Right Ctrl and press a NumPad key: 7 pass, 8 fail, 9 note, 5 skip, 6 redo, Delete back, and the
NumPad period (held) hides the card. Without Right Ctrl those keys go to the game (the team orders
and Center View use the NumPad). The note box needs no modifier: type, Enter saves, Escape drops,
NumPad 6 redoes. The pad's View+Menu chord, then A/B/X/Y, is unchanged. Losing window focus
clears the held modifier.

The NumPad's team orders need Num Lock on: with it off, NumPad 9 and 3 are Page Up and Page Down (team
prev and next). Right Ctrl chords are not affected.

## Results

`results/<list>.jsonl` has a line for each verdict: `list`, `test`, `rev`, `verdict` (`pass`,
`fail`, `skip`, `note`), `note`, `mark`, `build`, `time`, and when the scene ran, `seed`, `checks` and `perf` (below). A fail's note follows as a second
record (`verdict` `note`) with the same `mark`. A test is done when its last pass, fail or skip
at its current `rev` is a pass. A fail or a note has a mark in `marks/<n>-<list>-<test>/`: the
F2 dump (`mark.png`, `mark.txt`) and `events.jsonl`, the last 30 seconds of the AI's events.

Every game writes `sessions/<time>-<pid>/events.jsonl` (a hidden run, `--screenshot` or `--dump`,
only with `--telemetry`; `--no-telemetry` turns it off): the AI's events (`member_death`,
`first_contact`, `member_stuck`, `order`, `member_gap`), every shot, hit and kill, the mission's
start and end, and a roster of every actor each second. See docs/telemetry.md.

## Keys on the card

A card names a key as `{key:command}`: `{key:squad hold}`, `{key:use}`, `{key:togglecrouch}`. The
game fills in what is bound to that command now (the first key, in key order); when the player is on
a pad, the pad's button with the name printed on it (`A` or `CROSS`, `DPAD UP`, `L1`...). A command
with no key shows `UNBOUND`. The lint rejects a key written out (`F`, `TAB`, `SPACE`: a word of
capitals that is a key's name), a command no key can run, and a command the default bindings leave
unbound. A placeholder counts as 11 characters for the width of a line.

## Auto-checks: `expect`

`expect = ["order hold", "team_within 400 after 6", "terrorists_down 1 within 10"]`, at most 6 lines.
They are measured live while the scene plays. The card shows `OK`, `NO` or `..` (not yet) beside each,
and the results keep the standing at the moment of the verdict in `checks`
(`line=pass;line=fail;line=pending`) beside the tester's verdict: they do not decide it. Time `t` is
in seconds since the scene's steps began to run the game (its first `wait`, `walk`, `order` or fall).
`after N` is when a line starts to count; `within N` (the reaching lines only) is when it must be met.

| Line | Kind | Holds when |
|---|---|---|
| `team_within <units>` | state | every living member is that close to the player |
| `team_still` | state | every living member moves less than 5 units a second |
| `team_crouched` | state | there are members and all are crouched |
| `members_alive <n>` | state | exactly n members are up |
| `no_stuck`, `no_deaths`, `no_gaps` | steady | no `member_stuck`, `member_death`, `member_gap` event yet; fails for good at the first |
| `order follow\|hold\|go` | reaching | the squad's order is that (met for good) |
| `terrorists_down <n>` | reaching | n or more armed terrorists are dead |
| `hostages_out <n>` | reaching | n or more hostages have been rescued (reached the extraction zone) |
| `mission complete\|failed` | reaching | the mission's victory conditions have ended it that way |
| `grenades_thrown <n>` | reaching | n or more grenades have been thrown by terrorists |
| `terrorists_aware <n>` | reaching | n or more living terrorists have noticed the players (suspicious or aware: they saw or heard them) |
| `voice <file> [<file> ...]` | reaching | the team's radio started these voice files in this order (`tm_stat tm_blue`, the `.wav` is optional); others may come between; `a/b` for either of two. Needs the sound on (a hidden run has `RR_SOUND_NULL=1`) |
| `music <file> [<file> ...]` | reaching | the music started these files in this order (`track31/track32/track33` for any of the three stings; `track05` is the won debrief's, the `.wav`/`.ogg` is optional). Needs the sound on |
| `no_music` | steady | no music file was started in the scene |
| `room_door_open` | state | the door of the player's last room order (flashbang, frag, breach: the doorway its step found) is open |
| `team_inside` | state | every living member stands past that doorway, more than 30 units into the room |
| `bang_inside <units>` | reaching | a grenade went off at least that far past that doorway, into the room (not at the door or the thrower's feet) |
| `stack_both_sides` | reaching | when that door began to open, members stood beside the doorway on both of its sides on the team's side, and none in front of it (the original's stack) |
| `no_team_hurt` | steady | no member has lost health yet; fails for good at the first |
| `caption <words>` | reaching | the player's caption has those words (any case) |
| `team_action <n> <caption>` | reaching | team n (the plan's number) shows that status: `wait-a`, `assaulting`, `holding`, `flashbang`, `covering`... |
| `terrorists_left <n>` | state | the mission has exactly n terrorists still up (needs mission rules: a `mission` card that keeps its terrorists); `terrorists_left 12` checks a hunt placed twelve |
| `hostages_total <n>` | state | the mission has exactly n hostages |
| `grenade_visible <n>` | reaching | a thrown grenade was drawn inside the view (projected into the frustum) on n consecutive frames: the renderer notes each grenade it draws and where it lands on the screen (`drawn.rs`) |
| `player_hurt_by_frag` | reaching | a frag blast shook the player and their health is below what it was when the scene began (the facts `hp_before` and `hp_after`, the lowest since); use it with `god off` |
| `smoke_cloud` | reaching | a smoke cloud is in the air (needs `console smoke_cloud 1`) |
| `action_bar <action> [<fill>]` | reaching | the player's action bar shows that action (1 reload, 2 stun, 3 frag, 4 door, 5 lock, 6 charge, 7 climb, 8-15 the objective objects, 16 C4, 20 smoke), filled to at least the fill given (0 to 1; any without one) |
| `waypoint <n>` | reaching | the HUD's waypoint was point n of the route (from 1: the number the dump's waypoint line gives) |
| `hand gun1\|gun2\|grenade\|gadget` | reaching | the player held that: the first or the second gun, a grenade, or a gadget |
| `facing_ladder [<degrees>]` | steady | every body drawn climbing a ladder faces its rungs within that many degrees (30 without a number), by the yaw the renderer drew it with; pending until one is drawn climbing, then fails for good at the first that is not. The player's own body is drawn only in third person, so the climbers measured are teammates |
| `menu quick_menu\|prompt\|options\|results\|select\|none` | state | the in-game quick menu (Esc, or the pad's Menu) or the debriefing shows that now: the quick menu, a yes/no prompt, the options window, the mission's results, their selection window, or nothing |
| `menu_shown quick_menu\|prompt\|options\|results\|select` | reaching | the quick menu or the debriefing has shown that in the scene |
| `paused <seconds>` | reaching | the game stood still under the quick menu for that long. The scene's clock (its waits, `after`, its end) goes on through the pause |
| `leaves <words>` | reaching | the quick menu asked the game to leave with these words: the shell's (`--shell-return main_menu`), `restart` (the results' RETRY ACTION) or `quit`. A test run stays in its scene to be judged |
| `drawn_every_frame` | steady | no character in view is left undrawn: each frame, every character whose chest is inside the frustum with a clear line from the eye must have been drawn; pending until one is in view, fails for good at the first miss (a character skipped or flickering) |

`team_within` and `team_still` need members: a team that is gone fails them. A count to reach (`terrorists_down`,
`hostages_out`, `grenades_thrown`, `terrorists_aware`) must be above 0, since "0 or more" is true of everything; the lint
rejects it. A state is what it is now (pending before its `after`). A steady line is pending before its `after`,
then passes until its event fails it for good. A reaching line is met for good at the first moment it
is true after its `after`; with `within` it fails for good once that time passes first or it is met
too late; without it, it waits.

## Seeds and the frame budget

A scene runs with a fixed seed: the test's `seed`, else its list's, else one made from the test's id.
The results' `seed` says which. Each scene's frame times (after 30 warm-up frames, from the first
step that runs the game) give a median, a 95th percentile and a worst; the record's `perf` is
`median 8.1ms p95 9.0ms worst 14.2ms fps 123 budget 60 ok`. A scene whose median rate is under its
`fps` budget (with 5% to spare for a window that keeps to the display) says `SLOW` there and on the
card.

## Replay and clip on a fail or a note

A mark (a fail or a note) writes, in `marks/<n>-<list>-<test>/`, beside `mark.png`, `mark.txt` and
`events.jsonl`:
- `replay.txt`: the scene's recording. The recording system of recording.rs holds one player's inputs
  alone, so a scene with a team and steps has its own: the steps that took no game time, the orders
  to the team, and the player's input for each tick (runs of equal ticks are one line), plus the
  sim's checksum at the end. Play it again without anyone playing it:
  `rr --testrun-replay <mark folder or replay.txt> --screenshot out.png` stages the same scene
  (the test's level, team and the recorded seed), feeds the log, and says `replayed N of N ticks:
  the game matched the recording` or `DIFFERS` (and exits 1). The test is read from the lists
  as they are now, so run it from where `test-runs/` is (or give `--testrun FILE`). A scene that
  carried on the level the test before it left (`keep_level`) is marked `exact no` and cannot be
  replayed from the level's beginning.
- `clip/0001.png`...: the last 10 seconds as small pictures, a frame every half second of game
  time at half size, and `clip/clip.txt` giving each frame's game time.

## Notes on a pad

The note box's quick tags, picked with the D-pad left and right: `LOOKS WRONG`, `STUCK`,
`SHOOTS WRONG`, `WRONG KEY`, `WRONG NUMBER`, `SOUND`, `CRASH / FREEZE`, `NO NOTE`. Y opens an
on-screen keyboard (A to Z, 0 to 9, `. , ? !`, and SPACE, DEL, SAVE, TAGS): the D-pad or the left
stick moves its cursor (shown in brackets), A presses the key, X deletes, B closes the keyboard
(a second B drops the note), Y again goes back to the tags. SAVE saves what was typed (or the tag,
if nothing was typed).

## Regression tests from a fixed scene

`rr --testrun regress <list> <test>` (run from the folder that has `test-runs/`, or with
`RR_TEST_RUNS`) writes `test-runs/regress/<list>-<test>.toml`: a list `regress` with that one test,
its steps, expect lines, level, team, difficulty, check text and the seed it ran with. The test must
have expect lines and be staged by its own steps. `cargo test` (tests/regress.rs) plays each one
without anyone looking, `rr --testrun FILE --testrun-check regress <id>`, and fails if any expect line
is not met; it says SKIPPED without the game's data or a display. The play is fast: it steps one tick
a frame, and ends when the steps and the longest `after` or `within` are over, plus 2 seconds.

## For agents: clips, builds and the QA list

- `rr --testrun-check LIST TEST --clip DIR [--clip-every SECONDS]` plays the scene as a check does and
  keeps a picture every 0.1 s of game time (half size, `0001.png`...) over the whole scene, with `clip.txt`
  (each picture's game time) and `sheet.png`, a contact sheet of up to 40 of them spread over the scene.
  QA agents judge motion from these, not from one still.
- Every build says which code it is: `build` in the results records, `build:` in the F2 dump and `build` in
  live.json. `tools/remote.sh` passes the source checkout's `git describe --always --dirty` plus a hash of
  its changes as `RR_BUILD_ID`; without it, `build.rs` stamps HEAD plus a hash of the tree's changes, never
  just the HEAD of a clone that holds our changes as a patch.
- `qa.toml` stages the view model, a frag thrown and seen in flight, a frag at your feet, smoke, and a team
  climbing a ladder, on bt10's plaza steps in daylight (a bright, even scene) and cl01 for the ladder.
- `cargo test` (tests/scenes.rs) stages every card's scene hidden, with waits cut short, and fails on a card
  that cannot be staged ("no floor at", a missing mission); it says SKIPPED without data or a display.

## For agents: state, checks and control

- `rr --testrun-setup LIST TEST --screenshot f.png --json` prints, besides the usual lines, one line
  of JSON that begins `{"testrun":`: `{"testrun":{"list","test","mode":"setup","pass":null,"seed","t",
  "checks":[{"line","state"}],"perf"},"state":<the live.json object>}`.
- `rr --testrun FILE --testrun-check LIST TEST [--json]` plays the scene through hidden, prints
  `check LIST/TEST: PASS|FAIL`, one line per expect line (`pass`, `fail`, `pending`) and the perf, then
  exits 0 if every line is met, else 1. With `--json` the same `{"testrun":...,"mode":"check","pass":bool}`
  line follows.
- While any game runs, `<data>/rogue-reborn/current/live.json` (written aside and renamed, about once a
  second, removed when the game ends): `schema`, `pid`, `updated` (UTC `yyyymmdd-hhmmss`), `running`,
  `level`, `mission` (file or null), `difficulty`, `time` (sim seconds), `fps`,
  `player` {`slot`,`pos`,`yaw`,`pitch`,`hp`,`crouched`,`alive`,`caption`}, `squad` (null or
  {`order`, `members`: [{`slot`,`pos`,`dist`,`doing`,`hp`,`crouched`,`speed`}]}), `terrorists`
  [{`id`,`pos`,`dist`,`alertness`,`dead`}], `hostages`, `roster` (every actor, as in docs/telemetry.md), `events` (the last 12 AI events, as in
  events.jsonl), and `test` (null, or {`list`,`test`,`rev`,`seed`,`phase`,`t`,`checks`,`perf`}).
- `<data>/rogue-reborn/current/control`: one command a line, `mark`, `dump` or `quit`; read about once
  a second and removed. `skip` skips the card as the tester's skip key does, setup included; `mark` is a note by the tester's key (`marked by the control file`, with a
  replay and clip) once the card asks its question, or, outside a test run, a dump in `debug/mark-<time>`;
  `dump` is the F2 dump; `quit` ends the game. Write with `echo mark >> control`.
