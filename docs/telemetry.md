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
of glass it broke and went through (`glass`), then the end of it: the level (`wall`, with the material file
and the surface the effects use), a person (`actor`, with the body part), or nothing in range (`miss`, the only entry).

```json
{"t":1.40,"event":"shot","shooter":"p0","from":[24140,32833,31925],"dir":[-0.002,-0.103,0.995],"weapon":"pw_mp10sd","hits":[{"kind":"actor","id":"n2","part":"Abdomen","dist":694}]}
{"t":1.88,"event":"shot","shooter":"p0","from":[24140,32833,31925],"dir":[0.003,0.002,1.000],"weapon":"pw_mp10sd","hits":[{"kind":"wall","at":[24154,32843,36087],"material":"brickwall2.bmp","surface":"Concrete","dist":4162}]}
{"t":4.10,"event":"shot","shooter":"n4","from":[...],"dir":[...],"weapon":"tw_uzi","hits":[{"kind":"glass","pane":"glass_12","at":[...]},{"kind":"wall","at":[...],"material":"brickwall2.bmp","surface":"Concrete","dist":850}]}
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

### `roster`: every actor, once a second of game time

```json
{"t":0.27,"event":"roster","me":"p0","actors":[ {row}, {row}, ... ]}
```

A row of a living actor:

```json
{"id":"n4","kind":"terrorist","team":4,"side":"enemy","ai":"plan","state":"alive","pos":[26940,32767,32991],"room":102,"hp":100,
 "plan":"main","step":"4:Move","order":"hold","stance":"stand","weapon":"tw_uzi","ammo":[32,96],"target":null,"alertness":"Bored","awareness":0}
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

### The AI events

These were there before and are still written: `member_death`, `first_contact`, `member_stuck`, `order`,
`member_gap`, `team_step`, `lb_tap`, and `takeover`.

- `takeover` is a team switch or a takeover: `{"t":..,"event":"takeover","from":0,"to":1,"why":"death","team":1}`.
  `why` is `death` (the player fell and the next living operative took over) or `switch` (the player
  chose to); `team` is the team the player is on afterwards. A switch to another team has `from` and `to`
  in different teams (the roster says which).
- `round`: `{"t":..,"event":"round","what":"new"}`, a round restarted (`new`), opened to count (`open`), or
  decided (`close`). A game played alone has none.
- `mission_end`: `{"t":..,"event":"mission_end","outcome":"complete","seconds":1,"terrorists_left":0,"hostages_out":0,"hostages_dead":0,"failure":null}`;
  `outcome` is `complete` or `failed`, and `failure` is the string-table id of the condition that failed it.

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
| ROE (mode, speed) | `TeamState::mode`, `speed`; the plan's `roe` | not in the roster; the `teams` lines of live.json |
| alertness | `Mind::alertness` | `alertness` |
| awareness (0 to 2) | `Mind::awareness` | `awareness` |
| TargetActor / FollowActor | `Mind::target`, `prey`; `Member::target()`; a hostage's `Care::Following` | `target` |
| gfcm kill chart result | `gfcm::Effect` | `effect` of `hit` and `kill` |

"Controller" (what drives an actor) is used in this document only. In the data the field is `ai` with
the values `player`, `squad`, `plan`, `hostage`.
