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
# optional: difficulty = "medium" (easy, medium, hard), team = 3 (0 to 7 teammates; none unless the card says so, and a `team` step or an expect line that needs a team asks for it),
#   free_play = true (the tester stages the scene: no steps needed),
#   keep_level = true (carry on the scene the test before left, as it is; with the same level, difficulty, team and terrorists),
#   mission = "cl01_hrc" (play the level as that mission: its kind, victory conditions, hostages and extraction; as --mission),
#   terrorists = 12 (how many terrorists a hunt mission places, 1 to 30, or to 120 with hunt_uncapped; as --terrorists),
#   hunt_safe_distance = 20 (ours: a hunt's terrorists start at least 0, 10, 20 or 30 m from the team; 0 off; as --hunt-safe-distance),
#   hunt_uncapped = true (ours: a hunt may take more terrorists than the original's 30; as --hunt-uncapped; both off unless the card says),
#   plan_teams = true (the mission's plan gives the teams: yours with its own members, and the others walking their plans; the player starts at the plan's insertion point),
#   card = "top-left" | "bottom-left" | "bottom-right" (the card's corner),
#   expect = ["no_stuck", "team_within 600 after 8"] (auto-checks, below),
#   seed = 7 (a number from 0; a list may have one too, at its top, and a test's own wins),
#   fps = 60 (the frame rate the scene should keep, 1 to 1000),
#   judge = "eyes" | "ears" | "none" (who judges the card; a list may set it at its top, and a card's own wins),
#   covers = ["src/grenade.rs", "src/render/**"] (the source the card's feature lives in: paths inside the repo, no leading / and no ..),
#   hurt = true (the card tests the player taking damage, dying or wounds: every other card starts the player in god mode, whatever the game was started with; a `god on|off` step still wins after the start),
#   rules_off = ["fear_and_stealth"] (the sim rules this card's game plays without; every rule is on unless named; the names now are fear_and_stealth, team_search, ladder_walls (the level's ladders are its flagged wall strips, as the original has them; off, they are the transition lines' ladders, as before recording version 26), plan_execution (the plan's teams run as the original runs them: each starts in single file at its start place, facing its heading; off, they start side by side at their first place, facing their first move, as before recording version 27) and aim_at_seen_part (a terrorist or a teammate who sees only part of someone aims at that part: a terrorist at the part its skill prefers if that line is clear, else the other, a teammate at the chest, else the head; off, they aim at the preferred part or the chest whatever they see, as before recording version 28), difficulty_skills (a terrorist's Assault and Self-control are what the difficulty leaves of its file's: four fifths on Recruit, a fifth of the rest more on Elite; off, they are the file's on every difficulty, as before recording version 29) and armour_damage (the body armor of each one's kit takes its share of a bullet's or a blast's kill energy, as the gunfire chart lists it; off, everyone is hit as one in light armor, as before recording version 30) and heard_look (an operative that hears a terrorist's gunfire turns to it after a pause from its lack of Assault, ahead of what its plan faces, every hearer and not only the nearest, with a rest between looks, and a waiting operative keeps its yaw; off, only the nearest turns, at once, as before recording version 31) and spaced_starts (only in recordings made with it: new games start without it; a hunt's terrorists start at least 3 m apart; off, the original's draw, which only refuses the very same point and lets them clump, as before recording version 32) and scaled_starts (only in recordings made with it, as spaced_starts; with spaced_starts, the gap between a hunt's starts is the widest at which every terrorist still fits on the level, so a few spread across it and many still all start; off, the fixed 3 m, as before recording version 34) and steady_follow (a team member that has stopped near the one it follows starts again only when that one is 40 units further off, so a file walks on together and a search walks as one; off, it starts again the moment the gap passes its waiting distance, which made a file stop and start every tick or two, as before recording version 35) and insertion_facing (a hunt's terrorists start facing straight away from the nearest insertion zone, as the original turns them; off, a random way, as before recording version 39) and zone_box (a hunt's terrorist does not start inside an insertion zone's box grown by 10 m when it is in the zone's room or in a room the mission flags with bit value 2; off, it may start there, as before recording version 41) and smooth_turns (a teammate walking turns toward its way at a steady rate while it goes on: no stop to turn on the spot, no flip between the direct and the planned heading, the planner's pause bridged by its last heading, and the rear guard does not back up facing the other way; off, as before recording version 37) and rooms_fully_seen (a search sweeps the level's rooms, each cleared only when every point of it has been seen, and prices the four nearest sectors; off, it sweeps the grid's patches one by one, a patch swept once seen or come to, as before recording version 40), and original_hearing (terrorists hear and remember as the original's: a sound has the kinds its maker gives it, goes along the rooms through their doorways only, and each kind makes a hearer aware and leaves a threat by the original's table; off, they hear by our rules, the nearest noise only and through walls at half its reach, as before recording version 42), original_terrorists (on in every game: trigger plans in the original's order, the difficulty's share of skills, looks for bodies every 2 s, fear's inputs, and giving up with nothing left to fire; off, as before recording version 42), heard_reaction (on in every game: terrorists react to what they hear as the original's do, with a startle, a look, cover and a hold, or a walk to see, and patrol their zones from spot to spot of each room; off, as before recording version 42), fear_reactions (on in every game: the terrorists' fear check, their panic and giving up from fear, as the original's; off, as before recording version 42), and operative_sight (the player's team sees as the original's operatives do: out to the mission's sight at the team's alertness, scaled by how a member stands and moves and by how visible each terrorist is, in the alertness's cone; off, 3500 units at the alertness's share in 140 degrees a side, as in a file without bit 7 of the header's last byte), and hunt_roe (a hunt's terrorists run the rules of engagement drawn for their teams; off, every one runs Investigate, as before recording version 96. Off, it also turns off the hostage rule of version 97, a terrorist firing on a hostage only as the is-enemy test allows, so the card's game fires on hostages as before version 97 too, and the SearchAndDestroy rule of version 98, a hunt step holding the man it hunts until he is gone, down or dead, so its hunts run as before version 98 too, and the remembered-threat rule of version 99, an Advance team at Normal or Blitz pace letting its plan steps go first and an Investigate step turning to a better remembered threat, so those run as before version 99 too, and the GrenadeLocation rule of version 101, a thrower taking its grenade at its post and throwing once its power is up, so its GrenadeLocation steps run as before version 101 too, and the walk sweep's rule of version 102, a wall strip read by its floors two units along the walk, so a terrorist's sweep runs as before version 102 too, and the area floors' rule of version 103, a walking terrorist or hostage standing on its area's floors and a stuck hostage asking for a new way at once, so those run as before version 103 too); fear_and_stealth: a running operative is heard by a guard only now and then, against his Stealth. Cards that differ in it are not one game, so they never carry or restart on each other's level; it is for A/B cards, never a setting for players),
#   hold = "waiting on the new art" (why the card is held back from the run; not empty),
#   same_scene = "follow-corridor" (an earlier card of the list whose staged scene this card is shown on),
#   frame_tolerance = "1.5%" (how much of a frame may differ from its reference, a percent from 0% to 100% written as text)
```

Teammates come only when a card asks (`team = N`). When the steps are done, the run compares the scene
with the card: a member standing where the card asks for no team, another level, a `terrorist` or
`hostage` step that did not place its character, or a dead player (without a `down me` step) is a setup
fault. The card is then skipped with `card setup: <fault>` as the reason, and a precheck holds it.
A card whose plan gives the teams (`plan_teams = true`) may have members, and its `team` is only the
most a `team` step may ask for (3 when it says nothing).
`tools/testrun_team_migrate.py [--check] test-runs/*.toml test-runs/regress/*.toml` wrote `team = 3`
into the cards that needed one; it is safe to run again, and `--check` exits 1 if a card still needs it.

A `look x,y,z` step only aims the camera. When its point is not in the player's view at the start (more
than 50 degrees to the side, 35 up or down, or behind a wall) the check prints `setup warning: look point ...`
and `held.md` lists it; the card is not held.

More setup faults a precheck holds a card for (it is then a card bug, never served):
- the player is not in god mode and the card has no `hurt = true`;
- the card places one terrorist (`terrorist`, `last-terrorist` or `only-grenadier`) and more armed
  terrorists are alive;
- a card of the missions, hunts, hunt-options, elite or teams list with a `mission`, judged by a person (not `judge = "none"`), starts the player more than 15 m
  (1500 map units, flat) from the nearest objective: an objective object not yet worked, a living
  hostage, or the extraction zone's centre. The tester is never made to walk to the objective or play
  the earlier ones: start at it, or fast-forward with the steps (`last-terrorist`, `only-grenadier`,
  `pos`). The fault line names the nearest objective's place, to use in a `pos`. A card of another list that loads a mission only for its plan's teams is not measured. A mission whose objective
  the sim holds no place for (a hunt, a defend with nothing to guard) has nothing to measure.

The five newer keys are all optional, and a card without them reads as before.

`judge` rules: the default is `eyes` for every card, so a card passes by itself only when it or
its list says `judge = "none"`. That is stricter than "eyes for anything visual", on purpose: a
visual card that passed by itself is the failure to avoid. If this guess is wrong, a behaviour
card gets a `judge = "none"` line.

`same_scene` rules: a follower is shown on its head's scene, right after the head's verdict, with
its own id, rev, title, check and verdict. It takes the head's level, difficulty, team,
plan_teams, mission, terrorists, hunt keys, seed and steps. It may not set any of those, nor
`steps`, `expect`, `free_play` or `keep_level` (the lint says so), and the head carries the
behaviour checks, since a follower has no expect lines. The head is an earlier card that is not
itself a follower. If this guess is wrong, the card goes back to being its own card.

The card is set in its own face, Fira Sans, in mixed case, so the card never reads as the game's
UI. A list's text may use what every face of the card draws, down to its last fallback (below):
letters, digits and `. , : ; ' ! ? ( ) % / + = _ < > -`. Anything else is a lint error. The
lint's widths stay counts of characters; the card itself wraps a line by its measured width.

The face and the card's pictures are addon files, not in the repository. Put them in
`addons/testcard/` in the game's folder, beside `rr` (as the arms and guns addons are; the folder
the game runs in is looked at next):
- `fonts/`: `FiraSans-Regular.ttf`, `FiraSans-Medium.ttf`, `FiraSans-SemiBold.ttf` from
  https://github.com/mozilla/Fira (SIL Open Font License 1.1, its `OFL.txt` beside them). The card
  needs only U+0020-007E, U+00A0-00FF, U+2010-2027 and U+2190-2195, so a subset will do
  (`pyftsubset FILE --unicodes=U+0020-007E,U+00A0-00FF,U+2010-2027,U+2190-2195,U+2212
  --layout-features=kern`).
- `prompts/`: from Kenney's Input Prompts (https://kenney.nl/assets/input-prompts, CC0), the
  `Double` PNGs: `steam_button_a/b/x/y`, `controller_button_view`, `controller_button_options`,
  `steam_dpad`, `steam_dpad_vertical`, `steam_lb`, `steam_rb`; `xbox_button_a/b/x/y`,
  `xbox_button_view`, `xbox_button_menu`, `xbox_dpad`, `xbox_dpad_vertical`, `xbox_lb`, `xbox_rb`;
  `playstation_button_cross/circle/square/triangle`, `playstation5_button_create`,
  `playstation5_button_options`, `playstation_dpad`, `playstation_dpad_vertical`,
  `playstation_trigger_l1`, `playstation_trigger_r1`, with its `License.txt`.
- `icons/`: from Kenney's UI Pack (https://kenney.nl/assets/ui-pack, CC0), `PNG/Grey/Double/`
  `icon_checkmark.png`, `icon_cross.png`, `icon_outline_circle.png`, with its `License.txt`.

Without the face the card falls back to the game's own font (`data/font`), and without the game's
data to the HUD's dot capitals; without the pictures it names the buttons in key caps and marks
the game checks OK, NO and `..`. A fallback face shows a stand-in for what it lacks in the card's
own words: the arrows as words, the middle dot and dashes as a hyphen, an accented letter as its
plain one.

The card (`src/testrun_card.rs`) follows the approved design: a 460 px panel at 1080 lines (it
scales with the window's height, the HUD's size and the `testrun_card_size` setting: 100% by
default, or 125% and 150%), the title first, then a meta line (the feature, `7 of 18`, the level,
and at its right the freshness badge, `New`, `Changed since your pass` or `Re-check after fix`,
and the judge's badge, `Watch` for `judge = "eyes"`, `Listen` for `"ears"`, none for `"none"`), the
check lines, the game checks with an icon each (tick, cross, ring), and the controls. A pad's
buttons are pictured in that pad's printing (Kenney's Input Prompts); keys are caps with their
names. The border turns amber while the pad is on the card.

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
| `down other <t> <n>` | member n (from 1, in file) of the other team numbered t (0 blue, 1 red, 2 green, 3 gold) is shot dead; needs `plan_teams` |
| `terrorists none` | no terrorists but the ones set down below (`keep`, the default, leaves the mission's own) |
| `terrorist x,y,z yaw [aware\|idle [investigate]]` | one armed terrorist, from the level's mission (or, where the level's missions are not named for it, the card's `mission`), facing yaw (as `pos`'s yaw); `investigate` has him go and see what he hears (the rules of engagement Investigate; without it he stands his ground) |
| `hostage x,y,z` | one hostage from the level's mission |
| `order hold\|regroup\|go` | an order to the team (`go` goes where the player looks) |
| `look x,y,z` | the player turns toward a point |
| `key <NAME> down\|up` | a key, by its bind name (`SPACE`, `LEFTCTRL`); `key GRAVE down` opens or closes the console |
| `walk <seconds> <keys>` | holds keys: `W A S D` move, `R` aims (+walk), `N` walks slowly, `C` crouches; the step runs unless `N` or `R` |
| `console <line>` | a console line |
| `god on\|off` | the player takes no harm (every card starts so, unless it says `hurt = true`) |
| `only-grenadier` | the mission's terrorists but the one that carries frag grenades are shot dead where they stand; he stays where the mission put him (the rules stay on) |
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
| `point x,y` | the pointer moved to a point of the 640x480 grid, no button pressed (a pop-up tip's hover) |
| `key <NAME> down` | a key, as a game card's (UPARROW, ENTER, ESCAPE...) |
| `console <line>`, `wait <seconds>` | as a game card's |

| Line | Kind | Holds when |
|---|---|---|
| `screen <name>` | state | the shell shows that screen (`options` while its window is open) |
| `focus <key or id>` | state | that widget has the focus: its text key (`mmw_training`) or, for a list, its id |
| `starts <words>` | reaching | the shell asked to start the game with these words (`--terrorists 21`) |
| `tooltip <words>` | state | the pop-up tip showing has these words; `tooltip none`: no tip shows |
| `tooltip_shown <words>` | reaching | a tip with these words showed at some time in the card (pair it with `tooltip none` so that a tip that goes is a tip that came) |

## Setup: waiting, skipping and reporting

A scene's steps run while the card says `Setting up`. A wait of 20 s or more is run through at 8 ticks a
frame (the game ticks the same fixed steps, so a scripted run is the same scene for its seed) except for
its last 2 s, and the card counts down the scripted seconds left: `Setting up, fast forward` with `42 s left` at its right.
During setup the keys work: RCTRL + NumPad 5 (pad: in card mode, Y) skips the card, recorded as a skip
with the note `skipped during setup`; RCTRL + NumPad 8 (pad: B) reports it: a fail with a mark (F2 dump and
events), the note `stuck in setup, at step <step>` and the tag `setup` (a card bug), then the next card. If setup takes 20 s longer than its
script the card says `Setup is over its script`, `Stuck?` at its right, in amber. The control file's `skip` does the same as the skip key.
A step that finds no floor retries for 90 frames before the scene is abandoned (it logs `waiting for a floor`).

A test run never writes the player's config file, and the settings a card changes with `console` are put back
when the next card is staged in the same game. So a card never sets a setting back itself: the scene goes on
after its last step (the tester plays it, and the state lines are measured when they answer), and a setting
changed after the last `wait` or `walk` acts in the middle of the check. A test fails any card that does.

## Checking and playing

`rr --testrun lint` checks every list: ids, revs, check lines, levels (with the game's data in
`data/`), steps, and that a scene is staged. `rr --testrun-setup <list> <test> --screenshot f.png`
sets one scene up without a window on screen and prints what it staged (the team, the
terrorists, the order's caption); add `--third-person --view-orbit 180` to see the team behind
the player. `rr --testrun` plays every list with a test not done, `rr --testrun <file or folder>`
plays those.

A session plays its cards by level and setup (level, difficulty, mission, team, terrorists, the hunt
keys), and by seed for cards that keep the level's terrorists, whatever list they come from, so a
loaded level is used again:

- a card whose setup is the loaded level's starts over on it, with no reload: the level's doors,
  characters and mission as they were, the player and the team dealt again, the card's own seed.
  The level's terrorists are placed from the seed when it loads, so a card that keeps them and
  has another seed than the card before loads the level again instead;
- a `keep_level` card carries on the scene the card before it left, as it is (the lint asks for
  the same setup as that card: with another, the level loads again and nothing carries);
- a `same_scene` card comes up on its head's scene right after the head's verdict, with nothing
  staged; only the head carries the scene's auto-checks;
- any other card loads its level (the game starts again).

A card that needs another (a `keep_level` card the one before it, when it has the same setup; a
follower its head) brings it along, even when it has passed. The pack's freshness words and the
summary's counts last the whole session, also after the game starts again for another level. A card with `hold`, and a card that carries on or follows a held
card, is left out. One summary ends the session: the counts, then `auto-passed N: open the
picker's Auto filter to play one` and `held N for the coordinator` when there are any.

With no list named, `rr --testrun` plays the session pack (`pack.txt` beside the results, written by
`tools/testrun_pack.py`) when it is for this build, from where the last session left it: a served
card answered (pass, fail or skip; not a note) since the pack was made is not served again. A pack
for another build is not played: rr says `the pack is for build X: playing every list's pending
cards` and does so.

The card's head says how fresh the card is: `new`, `changed since you passed it` or `re-check after
a fix`, as the pack has it; without a pack, `new` when it has no verdict at its rev and `re-check
after a fix` when the last one was a fail.

`rr --testrun-check LIST TEST --after LIST2:TEST2` plays LIST2's TEST2 to its end first, with no
report, then the checked card follows it as it would in a session (started over on the loaded
level, carried on, or on the same scene), so a check proves how a card follows another. A
follower has no expect lines: its check says `CARRIED BY ITS HEAD <list>/<head>`, not a pass, and
its JSON line has `"pass":null` and `"carried_by"`.

### Keys

Hold either Ctrl and press a digit, on the NumPad or the top row: 7 pass, 8 fail (it opens the tags,
below), 9 note, 5 skip, 6 redo, 0 the picker, Delete back, and the period (held) hides the card.
Without Ctrl those keys go to the game (the team orders and Center View use the NumPad, the top row
picks weapons). The same Ctrl keys work in the tag panel and the note box too, and the digit they
type is not typed. Losing window focus clears the held modifiers and ends the pad's card mode.

The pad: hold View and press a button: A passes, B fails (it opens the tags), X notes, Y skips,
d-pad up redoes, d-pad left goes back and LB opens the picker. Buttons let go, and every other
button, stay the game's. The card says the chord ("Hold View: A Pass  B Fail  X Note  Y Skip") and under it "Hold View: D-pad up Redo  D-pad left Back  LB Cards" while the pad is the last thing used; after a key or the mouse it shows only the keyboard's Ctrl keys. Both always work.
View + Menu still turns card mode on (and off) for a longer look: in card mode the same buttons
work without View, X and the rest of the pad do nothing to the card, and each verdict ends card
mode. The card pictures the buttons as the pad in use has them printed, with the system buttons
named after their picture (Steam Controller: View and Options; Xbox: View and Menu; DualSense:
Create and Options) and the d-pad's way as an arrow; on the keyboard it names the keys.
`rr --testrun-setup LIST TEST --screenshot f.png --pad-labels steam|xbox|playstation` shows a pad's
pictures without one, and `--testrun-preview showing|armed|fail|keys|note|summary|picker` shows that
phase of the card (`armed`: the card in card mode; `keys`: the tag panel's on-screen keyboard;
`picker:failed` opens the picker on a filter, `picker:all:stairs` with a search too).

### Picker

The picker lists every card of every list (a shell card is played hidden, so it is not there), to
find one and play it now. Ctrl + 0 opens it from the card or the summary (the same
chord closes it); on the pad, LB opens it in card mode, and at the summary with no card mode. Typing searches (every word must be in the
card's `list/test` name or its title), and Backspace erases. Tab and Shift+Tab, or LB and RB on the
pad, go through the filters: All, Failed (the last verdict at this rev is a fail), Changed (the
pack says it changed, or it passed only at an older rev), Level (the level of the card shown) and
Auto (passed by itself). Up and Down move one card, Page Up and Page Down ten (the pad: the d-pad
or the stick, and left and right for ten; the mouse wheel moves too). Enter, or A, plays the chosen
card; Esc, or B or Menu, closes the picker. The pad has no search: the filters do the work.

Playing a card puts it where the run is now: a card queued later moves up to this place, one
queued earlier is played again from there, and one that is not queued (an auto-passed card, one the
session left out) is added. A note kept on the card is written down first. The game's keys do
nothing while the picker is open, and the game's own play is as before when it is closed.

The NumPad's team orders are the same with Num Lock on or off. A keyboard with no Page Up and Page Down keys
changes team with Fn+Up and Fn+Down where the laptop has them, with keys of its own bound in the controls, or
with the pad's d-pad held left and right.

After the head of a shared scene gets its verdict, its follower's card is up at once: a note kept
on the head goes with the head's verdict, and the follower starts with none. Redo or back on a
follower starts its scene over. At the summary any key leaves the run.

## Results

`results/<list>.jsonl` has a line for each verdict: `list`, `test`, `rev`, `verdict` (`pass`,
`fail`, `skip`, `note`), `note`, `mark`, `build`, `time`, and when the scene ran, `seed`, `checks` and `perf` (below).
Two more are written only when they have something: `tags`, the ticked tags' ids joined by commas
(`"tags":"teammates,placement"`), and `by`, who gave the verdict when it was not the tester
(`"by":"auto"`). A verdict carries its note and tags on its own line: there is no second `note`
record. A `note` record is a note left on a card without a verdict (a redo, back, the control
file's skip or mark). Files from before have a fail's note as a second record with the same
`mark`; they read and count as they did. A test is done when its last pass, fail or skip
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
| `search <team> searching\|careful\|swept\|done\|escort\|stopped\|none` | reaching | team n's search stands so: it is under way (`careful` for Search Carefully), it ended with no room left (`swept`), with every terrorist down (`done`), with a hostage found going with a member (`escort`), it was stopped with Stop Search (`stopped`), or it is not on (`none`: never begun, or ended by another order); the player's own team is 0 |
| `team_file <n>` | state | team n (the plan's number; the player's own counts him) started in file as the original lays it out: as the game's first tick began (a team moves off at once), each operative stood within 15 units across the floor of a place of the file behind the team's start point, turned by its heading (his own place in the file, or a later one where a place in another room was passed over), and faced the heading within 10 degrees. Side by side (plan_execution off) is no file and fails; so does a team the plan did not start |
| `sectors_swept <n>` | reaching | n or more of the mission's search sectors (the level's rooms in 800-unit cells) have been walked or seen by anyone |
| `search_apart` | steady | no two teams' searches have been going to the same sector at once; fails for good at the first |
| `door_open <name>` | reaching | the level's door of that name (as the F2 dump gives it, `106_door01`) is open: at least half way |
| `door_locked <name>` | state | the level's door of that name stands locked (by the lock gadget or `console lockdoor`) |
| `hostages_out <n>` | reaching | n or more hostages have been rescued (reached the extraction zone) |
| `mission complete\|failed` | reaching | the mission's victory conditions have ended it that way |
| `grenades_thrown <n>` | reaching | n or more grenades have been thrown by terrorists |
| `panes_broken <n>` | reaching | n or more panes of glass have been broken (by anyone's shot or grenade) |
| `terrorists_aware <n>` | reaching | n or more living terrorists have noticed the players (suspicious or aware: they saw or heard them) |
| `voice <file> [<file> ...]` | reaching | the team's radio started these voice files in this order (`tm_stat tm_blue`, the `.wav` is optional); others may come between; `a/b` for either of two. Needs the sound on (a hidden run has `RR_SOUND_NULL=1`) |
| `music <file> [<file> ...]` | reaching | the music started these files in this order (`track31/track32/track33` for any of the three stings; `track05` is the won debrief's, the `.wav`/`.ogg` is optional). Needs the sound on |
| `no_music` | steady | no music file was started in the scene |
| `hit_sound <file> [<file> ...]` | reaching | bullet hits on the level asked for these sound files in this order (`c_blmud c_blwod`, the `.wav` is optional); others may come between; `c_blcon/c_blric1` for either. The file is the one the map's `.stp` code gives, asked for whether or not it is in earshot, so the sound may be off |
| `room_door_open` | state | the door of the player's last room order (flashbang, frag, breach: the doorway its step found) is open |
| `team_inside` | state | every living member stands past that doorway, more than 30 units into the room |
| `bang_inside <units>` | reaching | a grenade went off at least that far past that doorway, into the room (not at the door or the thrower's feet) |
| `stack_both_sides` | reaching | when that door began to open, members stood beside the doorway on both of its sides on the team's side, and none in front of it (the original's stack) |
| `no_team_hurt` | steady | no member has lost health yet; fails for good at the first |
| `caption <words>` | reaching | the player's caption has those words (any case) |
| `feed <words>` | reaching | a line of the kill feed on screen has those words (any case): `feed shot timothy hanley`. A `down` step's death is shown there as a terrorist's shot is. Alone, the feed has lines only with `console man_down lines` |
| `no_feed` | steady | no kill feed line has been on screen; fails for good at the first |
| `team_action <n> <caption>` | reaching | team n (the plan's number) shows that status: `wait-a`, `assaulting`, `holding`, `flashbang`, `covering`... |
| `terrorists_left <n>` | state | the mission has exactly n terrorists still up (needs mission rules: a `mission` card that keeps its terrorists); `terrorists_left 12` checks a hunt placed twelve |
| `terrorists_clear <metres>` | state | every armed terrorist still up stands at least that many metres from the player, in a straight line (and there is one): `terrorists_clear 20` checks a hunt's safe distance |
| `hostages_total <n>` | state | the mission has exactly n hostages |
| `grenade_visible <n>` | reaching | a thrown grenade was drawn inside the view (projected into the frustum) on n consecutive frames: the renderer notes each grenade it draws and where it lands on the screen (`drawn.rs`) |
| `player_hurt_by_frag` | reaching | a frag blast shook the player and their health is below what it was when the scene began (the facts `hp_before` and `hp_after`, the lowest since); use it with `god off` |
| `player_hurt` | reaching | the player's health is below what it was when the scene began (by anything: a bullet, a blast); use it with `god off` |
| `player_up` | steady | the player's health has not run out since the scene began; fails for good once it has |
| `smoke_cloud` | reaching | a smoke cloud is in the air (needs `console smoke_cloud 1`) |
| `action_bar <action> [<fill>]` | reaching | the player's action bar shows that action (1 reload, 2 stun, 3 frag, 4 door, 5 lock, 6 charge, 7 climb, 8-15 the objective objects, 16 C4, 20 smoke), filled to at least the fill given (0 to 1; any without one) |
| `member_near x,y,z <radius>` | reaching | a living member of the player's team stands within that many map units (in 3D) of the point: a team over a ladder or up a stair |
| `player_near x,y,z <radius>` | reaching | the player stands within that many map units (in 3D) of the point |
| `waypoint <n>` | reaching | the HUD's waypoint was point n of the route (from 1: the number the dump's waypoint line gives) |
| `hand gun1\|gun2\|grenade\|gadget` | reaching | the player held that: the first or the second gun, a grenade, or a gadget |
| `facing_ladder [<degrees>]` | steady | every body drawn climbing a ladder faces its rungs within that many degrees (30 without a number), by the yaw the renderer drew it with; pending until one is drawn climbing, then fails for good at the first that is not. The player's own body is drawn only in third person, so the climbers measured are teammates |
| `menu quick_menu\|prompt\|options\|results\|select\|none` | state | the in-game quick menu (Esc, or the pad's Menu) or the debriefing shows that now: the quick menu, a yes/no prompt, the options window, the mission's results, their selection window, or nothing |
| `menu_shown quick_menu\|prompt\|options\|results\|select` | reaching | the quick menu or the debriefing has shown that in the scene |
| `paused <seconds>` | reaching | the game stood still under the quick menu for that long. The scene's clock (its waits, `after`, its end) goes on through the pause |
| `leaves <words>` | reaching | the quick menu asked the game to leave with these words: the shell's (`--shell-return main_menu`), `restart` (the results' RETRY ACTION) or `quit`. A test run stays in its scene to be judged |
| `setting <name> <value>` | state | a setting (a console variable) has that value now, as the console prints it: `setting start_prompt 0` (a bool is 0 or 1) |
| `drawn_every_frame` | steady | no character in view is left undrawn: each frame, every character whose chest is inside the frustum with a clear line from the eye must have been drawn; pending until one is in view, fails for good at the first miss (a character skipped or flickering) |

`team_within` and `team_still` need members: a team that is gone fails them. A count to reach (`terrorists_down`,
`hostages_out`, `grenades_thrown`, `terrorists_aware`, `panes_broken`) must be above 0, since "0 or more" is true of everything; the lint
rejects it. A state is what it is now (pending before its `after`). A steady line is pending before its `after`,
then passes until its event fails it for good. A reaching line is met for good at the first moment it
is true after its `after`; with `within` it fails for good once that time passes first or it is met
too late; without it, it waits.

## Seeds and the frame budget

A scene runs with a fixed seed: the test's `seed`, else its list's, else one made from the test's id.
The results' `seed` says which. A scene started over on the loaded level runs from its own seed, as
a new game of it would; the game's time goes on, so its recording says it is not exact (as a
`keep_level` scene's does). A follower runs on its head's scene, with the head's seed.

Each scene's frame times (after 30 warm-up frames, from the first step that runs the game) give a median, a 95th percentile and a worst; the record's `perf` is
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

## Tags and notes

A fail opens the tag panel, and the fail is recorded when it closes, in one record with the tags
ticked and the note typed. The tags, keys 1 to 9 in this order (the results keep the id):
`setup` Card setup broke, `teammates` Teammates in the way, `missing-asset` Missing texture or
model, `not-original` Not like the original, `wrong-effect` Wrong effect or sound, `placement`
Placement or spacing off, `readability` Hard to read or too small, `polish` Looks cheap or needs
polish, `idea` Idea or feature request. A fail tagged only `setup` is a fail of the card, not of
the feature.

- Keyboard: Ctrl + 8 opens the panel; 1 to 9 tick and untick tags; letters type a
  note; Ctrl + 8 again (or Enter) records the fail with what is ticked and typed, so
  8 then 8 is a fail with no tags. Escape records the fail with no tags and no note: a note typed in
  the panel is dropped. Ctrl +
  7 or 5 records a pass or a skip with them instead, and Ctrl + 6 records the
  fail and plays the scene again.
- Pad (View + B, or B in card mode): B opens the panel; the d-pad (up and left back, down and right on) or the left
  stick moves the cursor (the tag in brackets); A ticks the tag under it; B records the fail with
  what is ticked (B then B is a fail with no tags); Y adds a note on the on-screen keyboard (A to
  Z, 0 to 9, `. , ? !`, SPACE, DEL, SAVE: the d-pad or stick moves its cursor, A presses, X
  deletes, B or SAVE goes back to the tags, never to a verdict); Menu leaves the panel with a fail
  and no tags or note. X ticks nothing. View + X opens the note box on its own (below), as Ctrl + 9 does.

A note on its own: Ctrl + 9 opens the note box (it takes a mark). Digits tick tags
until something is typed, then they are text. Enter keeps the note on the card (it says `Note
kept`) and writes nothing yet; Escape drops it. The next verdict carries it: a pass, a skip, or a
fail, whose panel opens with the note already in it, so it is never asked for twice. A card left
without a verdict (redo, back, the control file's skip) writes the kept note as a `note` record.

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
  exits 0 if every line is met, else 1. A scene that is not the card's (a setup fault), cannot be staged
  (a step that cannot be done, a spot with no floor) or is skipped by the control file is held: the check
  prints `check LIST/TEST: HELD <reason>` and the scene report, and exits 3; 2 is a usage mistake. With
  `--json` the same `{"testrun":...,"mode":"check","pass":bool,"held":null|"<reason>",...,"checks_text":
  "line=pass;line=pending"}` line follows (`checks_text` is the checks as one string, for a reader that
  cannot take the array apart).
- `--ref-frame FILE` with `--testrun-check` writes the scene's last frame, without the card, to FILE
  (its folder made), as the frame the precheck compares; give `--window-size 1920x1080` so frames match.
- `rr --testrun order` prints the cards a precheck plays (from `RR_TEST_RUNS` or `./test-runs`): every
  card that is not a shell card and not held (nor carried on a held one), in a session's order, one
  line each, `list/test<TAB>after<TAB>how`. `how` is `reload` (the level is loaded again; `after` is
  `-`), `reset` (started over on the loaded level), `carry` (`keep_level`) or `same` (a follower on its
  head's scene); `after` is the card before it, which a check of it plays first (`--after`). Then each
  shell card that is not held, as `list/test<TAB>-<TAB>shell`.
- While any game runs, `<data>/rogue-reborn/current/live.json` (written aside and renamed, about once a
  second, removed when the game ends): `schema`, `pid`, `updated` (UTC `yyyymmdd-hhmmss`), `running`,
  `level`, `mission` (file or null), `difficulty`, `time` (sim seconds), `fps`,
  `player` {`slot`,`pos`,`yaw`,`pitch`,`hp`,`crouched`,`alive`,`caption`}, `squad` (null or
  {`order`, `members`: [{`slot`,`pos`,`dist`,`doing`,`hp`,`crouched`,`speed`}]}), `terrorists`
  [{`id`,`pos`,`dist`,`alertness`,`dead`}], `hostages`, `roster` (every actor, as in docs/telemetry.md), `events` (the last 12 AI events, as in
  events.jsonl), and `test` (null, or {`list`,`test`,`rev`,`seed`,`phase`,`t`,`checks`,`perf`}).
- `<data>/rogue-reborn/current/control`: one command a line, `mark`, `dump` or `quit`; read about once
  a second and removed. `skip` skips the card as the tester's skip key does, setup included; `redo` stages the scene again as the redo key does; `mark` is a mark and a `note` record (`marked by the control file`, with a
  replay and clip) at once, once the card asks its question, or, outside a test run, a dump in `debug/mark-<time>`;
  `dump` is the F2 dump; `quit` ends the game. Write with `echo mark >> control`.

## For agents: the precheck

- `tools/testrun-precheck.sh` (run here, with `RR_BUILD_HOST=<host>`, `RR_BUILD_DIR` and `RR_SDL_LIB` as for
  `tools/remote.sh`) plays every card on the build machine before a session, after `tools/remote.sh build` (with `RR_DATA`, so the build folder's `data/` is whole):
  - `precheck [-j N]`: `rr --testrun order`, then for each line a check, N at a time (3 by default), each under
    `timeout 300`, `nice` and `ionice`, with a scratch `XDG_DATA_HOME` (a held check writes a skip record, which
    must not reach anyone's results). A game card is checked `--after` the card before it whenever that card's
    scene is reused (`reset`, `carry`, `same`), as the tester gets it, with `--ref-frame` and
    `--window-size 1920x1080`; a shell card is checked too, with no frame. On the build machine it writes
    `$HOME/rr-precheck/<build>/`: `precheck.jsonl` (one line a card: `list`, `test`, `rev`, `build`, `result`
    `pass|fail|held` from the exit code, `reason`, `checks` from `checks_text`, `frame`, `seconds`; built by
    `tools/testrun_precheck.py line`), `frames/<list>/<test>.png` and `logs/<list>/<test>.txt` (the command
    on its first line, then all the check printed). It ends with the counts of pass, fail and held.
  - `frames`: `rrlab testrun-frames` compares the new frames with `$HOME/rr-refs` into `frames.tsv`, each
    card with its own `frame_tolerance` or the default share (0.0001).
  - `fetch`: copies `precheck.jsonl`, `frames.tsv` and `logs/` to `.superpowers/testrun/<build>/` here and
    writes `held.md`: each held card with its reason, the scene report from its log, its frame and the
    command that reproduces it in the build folder.
  - `promote FILE`: copies the frame of each `list/test` in FILE to `$HOME/rr-refs/<list>/<test>.png`, with
    `<test>.txt` beside it (build, rev, seed).
  - `<build>` is the ID `tools/remote.sh build` stamps (`tools/remote.sh build-id` prints it); `--build B`
    names another. The rr in the build folder must be that build, or the precheck stops.
- Frames and logs are game pictures and output: they stay on the build machine and in the git-ignored
  `.superpowers/testrun/`, never in git.
- `tests/testrun_pack_agrees.rs` checks that `tools/testrun_pack.py` (its setup key, its carried and
  follower chains, its judge rule) says what the game says of every card in `test-runs/`.

## For the coordinator: a session

Before the tester plays, for the build to be played:

1. `tools/remote.sh build` (and install it as usual).
2. `tools/testrun-precheck.sh precheck`, then `tools/testrun-precheck.sh frames`, then
   `tools/testrun-precheck.sh fetch`. Read `held.md`: each held card is a card or setup bug to fix, not a
   tester's job.
3. `python3 -I tools/testrun_stale.py --out .superpowers/testrun/<build>`.
4. `python3 -I tools/testrun_pack.py --build <build> --in .superpowers/testrun/<build> --write`: writes the
   tester's `pack.txt`, `pack.md` and the auto-passed records. A card the tester has not played yet at
   its rev (no pass, fail or skip; notes do not count) is never held for being stale: it goes through the
   usual rules (prechecked, not held, then served as new, or auto-passed). Stale only holds a card the
   tester failed or skipped, until a commit touches that card's lines; a passed card is never held for it.
5. The tester plays `rr --testrun`.

After the session:

6. `python3 -I tools/testrun_pack.py --build <build> --in .superpowers/testrun/<build> --promote`: writes
   `promote.txt`, the cards the tester passed on this build.
7. `tools/testrun-precheck.sh promote .superpowers/testrun/<build>/promote.txt`: their frames become the
   references the next precheck compares with.
