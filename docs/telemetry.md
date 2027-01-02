# Telemetry

Every game keeps a record of what happened in it, so that "who killed my last man" can be answered
after the fact. The record is one file of JSON lines, `events.jsonl`, in a folder of its own for the
session. The roster (every actor, one row each) is in that file once a second, in `live.json`, and in
every F2 dump. The round's whole kill feed is in the F2 dump.

## Where it is written

```
<data>/rogue-reborn/sessions/<yyyymmdd-hhmmss>-<pid>/events.jsonl      (newest part)
                                                      events.1.jsonl   (older parts, up to events.3.jsonl)
```

`<data>` is `$XDG_DATA_HOME`, or `~/.local/share`. The time is UTC.

- **Always on** in a game. A hidden run (`--screenshot` or `--dump`) writes a file only with
  `--telemetry`. `--no-telemetry` writes none, and stops the sim noting shots, hits and kills (so no kill
  feed in the dump either).
- **A background thread writes it.** The game queues each line (16384 at most) and goes on; the thread
  writes them and flushes about once a second. If the disk is stuck and the queue fills, lines are dropped,
  never waited for, and the next line written is `{"event":"dropped","lines":N}`. A game that ends the
  normal way, or a scene check, flushes at the end; a crash loses up to a second.
- **Size is bounded.** A part is rotated at 8 MiB: `events.jsonl` becomes `events.1.jsonl`, and so on, and
  the oldest of 4 parts is deleted (32 MiB a session at most). Each part after the first begins with
  `{"event":"segment","n":N,"of":{...session header...}}`.
- **Old sessions are pruned.** When a game starts, the oldest session folders beyond the last 20 are removed.
  Sessions kept across restarts are exactly these folders; nothing is wiped on start.
- Test runs write the same file (their folder is the same `sessions/`).

All lengths are map units (the level's own; a metre is 100 of them). `t` is game seconds since the level began (it keeps counting across a round's
restart). Positions are rounded to whole units; directions to 3 places.

## Actors and ids

| id | what |
| --- | --- |
| `p<slot>` | an operative: the human, or a teammate, in player slot `<slot>` |
| `n<index>` | a character of the level (a terrorist, hostage or a corpse), by its number in the level |

## The lines

Every line is one JSON object with `"event"`. Those with a time have `"t"`.

### `session` and `mission_start` (the first lines)

```json
{"event":"session","schema":1,"info":{"build":"ceecb3b-dirty.ab5aab","pid":2428924,"started":"20261207-070844"}}
{"t":0.07,"event":"mission_start","level":"cl01","mission":"cl01_hrcMed.mdf","difficulty":"medium","terrorists":9,"hostages":2,"team":0}
```

### `shot`: every bullet fired (a shotgun's pellets each)

`from` is the eye the bullet left, `dir` a unit vector. `hits` is what it met, in order of flight: a pane
of glass it broke and went through (`glass`), a door's leaf it went through (`door`, with the door's name, the
leaf's material and the energy it kept, `left`), then the end of it: the level (`wall`, with the material file
and the surface the effects use), a person (`actor`, with the body part), or nothing in range (`miss`, the only entry).
Every `dist` is from `from`, through any doors; only the last entry is where the bullet stopped. A shot through a
door also lists that doorway in its line's `passed`, shut (`open` 0.00).

```json
{"t":1.40,"event":"shot","shooter":"p0","from":[24140,32833,31925],"dir":[-0.002,-0.103,0.995],"weapon":"pw_mp10sd","hits":[{"kind":"actor","id":"n2","part":"Abdomen","dist":694}]}
{"t":1.88,"event":"shot","shooter":"p0","from":[24140,32833,31925],"dir":[0.003,0.002,1.000],"weapon":"pw_mp10sd","hits":[{"kind":"wall","at":[24154,32843,36087],"material":"brickwall2.bmp","surface":"Concrete","dist":4162}]}
{"t":4.10,"event":"shot","shooter":"n4","from":[...],"dir":[...],"weapon":"tw_uzi","hits":[{"kind":"glass","pane":"glass_12","at":[...]},{"kind":"wall","at":[...],"material":"brickwall2.bmp","surface":"Concrete","dist":850}]}
{"t":1.60,"event":"shot","shooter":"p0","from":[35482,32884,32889],"dir":[1.000,0.000,0.000],"weapon":"pw_m4","hits":[{"kind":"door","name":"415_door04","at":[35626,32884,32889],"material":"sp10f_door_pagode.tga","left":340,"dist":144},{"kind":"actor","id":"n0","part":"Torso","dist":220}]}
```

### `hit`: a bullet (or a blast) struck a person

`effect` is what the kill chart (`data/kit/gfcm.txt`) rolled for that ammunition, part and distance
(`Nothing`, `Wounded`, `Incapacitated`, `Dead`; null when the chart is not there); `result` what it did
(`Injured`, `Killed`, `Ignored`); `hp` what the victim has left. A blast's `part` is `blast`, and `weapon` is the explosion's record.

```json
{"t":1.40,"event":"hit","shooter":"p0","victim":"n2","weapon":"pw_mp10sd","distance":694,"part":"Abdomen","effect":"Wounded","result":"Injured","hp":67}
```

### `kill`: a person died

`killer` is null for one who did it to themselves, or a terrorist's grenade. `cause` is `Shot`, `HeadShot`,
`Grenade` or `Terrorist` (a terrorist's bullet; the killer is then its `n` id).

```json
{"t":1.65,"event":"kill","killer":"p0","victim":"n2","weapon":"pw_mp10sd","distance":697,"part":"Abdomen","effect":"Incapacitated","cause":"Shot"}
```

### The line a bullet was fired along (`shot`, `hit`, `kill`)

A bullet's `shot`, and the `hit` and `kill` it makes, end with the line it was fired along and how its
shooter came to fire it, so that "how did he see me" can be answered from the record. A blast's `hit` and
`kill` have none of these. They are worked out only when the record is kept (none with `--no-telemetry`).

| field | what |
| --- | --- |
| `eye` | the shooter's eye, where the bullet left (a `shot`'s `from`) |
| `aimed_at` | whom a terrorist was after: its target (`p` id) or the hostage it hunts (`n` id); null for an operative, or a terrorist with none |
| `chest` | the chest of `aimed_at` (a `shot`), or of the victim (a `hit`, a `kill`); null when there is none |
| `alertness`, `awareness` | a terrorist's alertness (`Bored`, `Ready`, `Alert`) and awareness (0 to 2); null for an operative |
| `knows` | how a terrorist had `aimed_at`: `seen` or `glimpsed`, what its own sight test said of them that tick; else, from what it knows of them, `remembered` (seen or shot at before) or `heard`. That last mapping is ours, for the record, not the original's. Null for an operative. A terrorist fires only on one it sees, so a shot says `seen` |
| `sight` | with `sight_test` `ai`: a terrorist's own sight test of `aimed_at` that tick, carried over, not made again (its view cone and range, then the line to the chest or the head, with each one's rooms): `clear`, `blocked` (in view, but a face, a door leaf, smoke or for a bullet unbroken glass is in the way), or `out of view`. A hit or a kill on someone else (one standing in the line) still gives the test of `aimed_at`. With `sight_test` `chest`: for a player's bullet, which no sight test fires, the record tests the line from `eye` to the victim's chest the terrorists' way, without cone or range: `clear`, `blocked` or `smoke`. Null when neither ran |
| `sight_test` | whose test `sight` is: `ai` or `chest` (above) |
| `passed` | what the bullet went through before it stopped, nearest first: a face bullets pass (`{"kind":"face","material":...,"dist":...}`, a chain fence or foliage) or the doorway of a door (`{"kind":"door","name":...,"open":0..1,"dist":...}`, 1 open). A door is listed whenever the line crosses its doorway before the bullet stopped, a shut one too (`open` 0.00): listed is not passed through; what stopped the bullet is in `hits`. Panes it broke are in `hits` |
| `end` | where it stopped: the face or the body it struck; null when it met nothing |

```json
{"t":463.50,"event":"shot","shooter":"n16","from":[32663,32835,31294],"dir":[0.992,-0.005,0.125],"weapon":"tw_ak47","hits":[{"kind":"actor","id":"p1","part":"Torso","dist":4577}],"eye":[32663,32835,31294],"aimed_at":"p1","chest":[37227,32784,31847],"alertness":"Alert","awareness":2,"knows":"seen","sight":"clear","sight_test":"ai","passed":[{"kind":"door","name":"11_doorGate02","open":1.00,"dist":4054}],"end":[37204,32812,31866]}
```

### `roster`: every actor, once a second of game time

```json
{"t":0.27,"event":"roster","full":true,"me":"p0","actors":[ {row}, {row}, ... ]}
{"t":1.27,"event":"roster","me":"p0","actors":[{"id":"n4","pos":[26952,32767,33010]},{"id":"p2","pos":[24036,32668,31865],"target":null}],"gone":["n9"]}
```

A `"full":true` event holds every row whole: the first one, one every 30 seconds of game time, and the
first after the clock goes back (a restart). In the others a row holds `id`, `pos` and only the fields
that changed since that actor's last row; a field that stopped applying is `null`; `gone` lists actors
no longer there. To rebuild a full row, lay each event's fields over the actor's last ones. `live.json`,
the F2 dump and logs from older builds have whole rows every time.

A full row of a living actor:

```json
{"id":"n4","kind":"terrorist","team":4,"side":"enemy","ai":"plan","state":"alive","pos":[26940,32767,32991],"room":102,"hp":100,
 "plan":"main","step":"4:Move","order":"hold","stance":"stand","weapon":"tw_uzi","ammo":[32,96],"target":null,"alertness":"Bored","awareness":0,"mode":"defend"}
{"id":"p2","kind":"operative","team":0,"side":"friend","ai":"squad","state":"alive","pos":[24036,32668,31865],"room":0,"hp":100,
 "plan":"team 0","step":"hold","order":"hold Waiting","stance":"stand","weapon":"pw_mp10sd","ammo":[30,150],"target":"n5","alertness":null,"awareness":null}
```

A dead actor's row is short: `id`, `kind`, `team`, `side`, `ai`, `state:"dead"`, `pos`, `room`, `hp`,
`weapon`.

| field | meaning |
| --- | --- |
| `kind` | `operative`, `terrorist`, `hostage`, or `corpse` (a character the plan has lying dead from the start) |
| `team` | the plan's team number; null for hostages, corpses and a game with no teams |
| `side` | `blue` / `gold` in a team game; otherwise `friend` (operatives), `enemy` (terrorists), `neutral` (hostages) |
| `ai` | what drives the actor: `player` (a human), `squad` (a teammate the squad's code drives), `plan` (a terrorist following its plan), `hostage` (a hostage's own following), `none` |
| `plan`, `step` | an operative: `team N` and the team's step under way (`follow`, `hold`, `MoveTo`, `WaitFor`, ...). A terrorist: its plan (`main`, or the name of the trigger plan it turned to) and its step, `index:Name` |
| `order` | an operative: the squad order (`follow`, `hold`, `go`, `stack`) and what the member is doing; a terrorist: what it is doing (`hold`, `walk`, `aim`, `reload`, `cover`, `stunned`, `throw`, `work`, `radio`); a hostage: `waiting`, `following`, `staying`, `out` |
| `pos`, `room` | feet in map space; the first room whose volume holds the feet |
| `stance` | an operative: `stand` or `crouch`; a character: its stance (`stand`, `kneel`, `squat`, `cower`, ...) |
| `state`, `hp` | `alive` or `dead`; health points left |
| `weapon`, `ammo` | the weapon file's name; `[rounds in the magazine, rounds in reserve]` |
| `target` | the actor it is fighting or following: a teammate's terrorist, a terrorist's player (or the hostage it fires on), a following hostage's operative |
| `alertness`, `awareness` | a terrorist's: `Bored`/`Ready`/`Alert`, and 0 none, 1 suspicious, 2 aware |
| `mode` | a terrorist's ROE mode, by its word: `investigate`, `defend`, `advance`, `terroristescort` (a hunt's terrorist: its team's drawn `defend` or `investigate`). Only on a living terrorist's row, last |

### The AI events

These were there before and are still written: `member_death`, `first_contact`, `member_stuck`, `order`,
`member_gap`, `team_step`, `lb_tap`, and `takeover`.

- `death_view` is the view of a man who is down, played or watched, once as his fall begins and once as he lies:
  `{"t":..,"event":"death_view","member":0,"motion":"thdu_1","room":310,"view":"first_person","by":"played","lies":false}`.
  `motion` is the fall he plays, `room` the room the view is drawn from.
- `takeover` is a team switch or a takeover: `{"t":..,"event":"takeover","from":0,"to":1,"why":"death","team":1}`.
  `why` is `death` (the player fell and the next living operative took over) or `switch` (the player
  chose to); `team` is the team the player is on afterwards. A switch to another team has `from` and `to`
  in different teams (the roster says which).
- `contact`, only with the console setting `tactical_maps` on: a change in a team's record of what its
  members sensed. `{"t":..,"event":"contact","team":1,"what":"new","contact":3,"npc":"n4","by":"p2","how":"seen","at":[..]}`.
  `what` is `new` (a contact first sensed, or sensed again after it was lost), `lost` (unsensed for half a
  second), `shot_at` (`by` was shot at from `at`'s direction), `man_down` (`by` fell at `at`) or `forgot`
  (too old, or pushed out by a newer one; `at` where it was last). `npc` is the terrorist only for a
  contact a member saw (one heard or shot from is never named), `by` the operative, `how` `seen`, `heard`
  or `shot_from` for `new`; the rest are `null` where they do not apply. `at` is a floor point: a seen
  terrorist's feet; a sound at the middle of the 4 m (400-unit) square it came from, on the floor under the
  sound (only a hint: the square's middle may be in another room or a wall; the record keeps the room);
  a shot at the floor under where the line back toward it meets a wall. A team hears only sounds no
  operative made (no operative's shot, door, grenade, broken pane or a cry their bullet caused).
- `behaviour`, only with the console setting `rainbow_ai elite`: an elite operative's legs changed what
  they do. `{"t":..,"event":"behaviour","slot":"p2","what":"take_cover"}`. `what` is `follow` (his place in
  the file, or the team's order), `entry` (a room entry), `take_cover`, `evade` (out of a line of fire or
  away from a grenade) or `cover_mate` (covering a teammate who is down or crossing). His gun is not in it:
  it fights over whatever his legs do.
- `round`: `{"t":..,"event":"round","what":"new"}`, a round restarted (`new`), opened to count (`open`), or
  decided (`close`). A game played alone has none.
- `mission_end`: `{"t":..,"event":"mission_end","outcome":"complete","seconds":1,"terrorists_left":0,"hostages_out":0,"hostages_dead":0,"failure":null}`;
  `outcome` is `complete` or `failed`, and `failure` is the string-table id of the condition that failed it.

### Sounds, doors, repeats and marks

```json
{"t":12.40,"event":"sound","name":"data/sound/door_open.wav","by":"n4","state":"start","distance":812,"loop":false}
{"t":12.55,"event":"sound","name":"data/sound/mp10.wav","by":"p2","state":"refused","why":"no free voice","distance":300,"loop":false,"count":6}
{"t":13.02,"event":"door","name":"415_door04","by":"terrorist n4","action":"open","before":"shut"}
{"t":14.10,"event":"repeating","what":"door","name":"300_door5","by":"terrorist n55","count":11}
{"t":20.00,"event":"mark","stem":"debug/dump-1766300000"}
{"t":20.02,"event":"mark_saved","stem":"debug/dump-1766300000","ok":["png","txt"],"failed":[]}
```

- `sound`: a sound's `state` is `start`, `stop` (a loop's end) or `refused`, with `why`: `out of reach`,
  `no free voice`, `file missing`, `sound off` (or `voice taken` on a stop). `by` is `pN`, `nN`,
  `object K`, `room`, `radio`, `menu`, `music` or `bullet`. `distance` is from the listener. Gunfire and
  footsteps too far to hear are folded into one name, `out of reach gunfire and footsteps`.
- `door`: a door was told to `open`, `close`, `stop`, `unlock` or `aim` (a turn to a chosen angle).
  `by` is `player pN`, `operative pN`, `terrorist nN`, `hostage nN`, `plate NAME` (with `on`, who stands
  on it) or `blast` (`blast pN` for a player's breach); `before` is `shut`, `open`, `opening` or `closing`.
- The same `sound` or `door` line again within a second is one line with `count`; `t` is the first.
- `repeating`: the same thing from the same source more than 10 times in 2 seconds, said once, and again
  only after 5 quiet seconds. Gunfire and footsteps never raise it. `rrlab`'s campaign run watches doors
  and the game's sound requests the same way and lists what repeated in each mission.
- `mark`: a mark or an F2 dump was asked for; `stem` is the dump's file name without its ending. Two in
  one second get `-2`, `-3`. `mark_saved` says which of its files were written and which failed. The
  dump's `session:` line names the folder that holds `events.jsonl`, and its `sounds:` section the voices
  playing and the sounds of the last 10 seconds.

## The F2 dump and `live.json`

- The F2 dump (`debug/dump-<time>.txt`, and a test run's mark) has two sections added: `roster`, a line per
  actor, and `kill feed (this round)`, a line per kill, oldest first (the feed starts again on a round
  restart; 400 kills are kept).
- `live.json` has `"roster":[ {row}, ... ]`, the same rows as the `roster` event.

## Our names and the original's

The data and the original say **actor** (`data/actor/*.act`, `TargetActor`, `FollowActor`), **team** and
**plan** (the `.pln` files: steps such as `MoveTo`, `FollowActor`, `WaitFor`), and **ROE** (rules of
engagement: mode and speed). The original's debug map colours alertness, awareness, threat
awareness, psychological state, behaviour, combat state, ROE and panicked. The original has no single word
we know for what drives an actor, so the roster says `ai`.

| the original's word | ours in code | in the roster |
| --- | --- | --- |
| actor | a player (`PlayerState`, `Sim::players`, by slot) or an npc (`Npc`, `Sim::npcs`, by index) | a row, with `id` `p<slot>` / `n<index>` |
| operative, rainbow team member | a player: a human, or a teammate played by a bot (`Squad`, `Member`) | `kind":"operative"`, `ai` `player` or `squad` |
| terrorist | an npc with a `Mind` | `kind":"terrorist"`, `ai":"plan"` |
| hostage | an npc without a mind, role `Hostage` (`Care` says what it is doing) | `kind":"hostage"`, `ai":"hostage"` |
| team (a plan's team number) | `Squad` (the player's team, and `others`), `Mind::team` | `team` |
| plan, plan step | `TeamState::plan` / `Running` (operatives); `Mind::plan()` / `Mind::step` (terrorists) | `plan`, `step` |
| ROE (mode, speed) | `TeamState::mode`, `speed`; the plan's `roe`; a terrorist's `Mind::roe` | a terrorist's `mode`; the operatives' in the `teams` lines of live.json |
| alertness | `Mind::alertness` | `alertness` |
| awareness (0 to 2) | `Mind::awareness` | `awareness` |
| TargetActor / FollowActor | `Mind::target`, `prey`; `Member::target()`; a hostage's `Care::Following` | `target` |
| gfcm kill chart result | `gfcm::Effect` | `effect` of `hit` and `kill` |

"Controller" (what drives an actor) is used in this document only. In the data the field is `ai` with
the values `player`, `squad`, `plan`, `hostage`.

## The split screen's server

The hidden server of a split screen keeps its own record of each hunt beside its log, in the player's data folder:
`split-logs/split-<seconds since 1970>.log` (what the server says) and `.jsonl` (this record). `rrsrv --events FILE`
writes one for any server. The same writer as above: a thread of its own, 8 MiB a part, 4 parts. The record goes when
its log does (the last 20 hunts are kept).

Lines of its own, besides `shot`'s cousins and the teams' events above:

- `{"t":..,"man":"p3","at":[x,y,z],"face":deg,"hp":..,"gun":"..","rounds":..}`: every living man of ours and every living terrorist, once a second.
- `burst`: `by`, `gun`, `rounds`, `at` (whom the AI meant, else null), `from`, `to` (time of the last round). In place of `shot`.
- `hit` (without the line it was fired along), `kill` (with it), `grenade`, `blast`, `stun`, `round`, and the door lines.
- `noise`: a sound that woke terrorists who had heard nothing: `by` (null when not known: a blast, a door), `kind`, `at`, `woke`.
  The first `noise` of a file is the first that woke anyone.
- `team_orders`: a team's step, mode, speed, follow, search, order and where to, waypoint `n` of `m`, its men: when any changes.
- `behaviour` (what an elite man's legs do now), `team_step`, `order`, `contact` and the rest of the teams' events.
- `log_cost`: once a minute, how long writing the record took of each tick, in microseconds.

