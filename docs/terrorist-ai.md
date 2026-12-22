# The original's terrorists

What the game's data and the original's behaviour say about how terrorists behave, and what ours does.
"data" is the game's data folder.

## What a mission gives them

Each mission's difficulty files (`data/mission/RM01Easy.mdf`, `Med`, `Hard`, 54 in all) list the
teams. A team of terrorists has:

- an actor file (`data/actor/TER_*.ter`): health, and skills out of 100: Aggression, Leadership,
  Self-control, Stamina, Sniper, Demolitions, Electronics, Assault, Grenades, Stealth;
- a kit (`data/kit/TER_*.kit`): a primary and a secondary weapon (`tw_ak47.wpn`, `sw_de357.wpn`)
  and how many magazines of each, the model they wear (a directory of `data/character` and the
  model in three levels of detail, `arab_cat1_a`..`c`), and armor;
- an initial alertness: Bored (775 teams), Ready (225) or Alert (54);
- an initial stance: Stand (951), Lean (47), Squat (23), Slouch (6), Kneel (5) (hostages Stand,
  Kneel and SitInChair);
- a radio: None, CellPhone or Earpiece;
- starting locations (x y z and a heading), of which one is picked;
- a plan, and trigger plans that take over from it.

A plan is a list of steps. Counted over every mission:

| Step | Uses | Example |
| --- | --- | --- |
| MoveTo | 7195 | `MoveTo x y z 0` (the last number is 0 or 1) |
| ROE | 3048 | two of them: `ROE Advance` / `Investigate` / `Defend` / `Cautious` / `Hostage...`, and `ROE Normal` / `Blitz` |
| GuardSpot | 343 | `GuardSpot plus 10000 1` |
| AddZone, PatrolZones, ClearZones | 232, 171, 43 | patrol the zones added |
| Cover | 124 | `Cover x y z  x y z -1`: a spot, and the spot to cover from it |
| SearchAndDestroy | 121 | `SearchAndDestroy "French Female VIP"` (a hostage, to kill) |
| PlanTrack ... EndTrack, PlanLoop ... EndLoop | 105, 97 | a patrol route, once or round and round |
| EngageHostagesOn, EscortHostage, TargetActor | 84, 33, 9 | |
| UseRadio, RadioCheckIn, PlaySound | 48, 6, 38 | |
| Snipe, Defend, ManipulateObject, KillSelf | 25, 20, 25, 33 | `Snipe x y z  x y z -1`, `Defend x y z -1` |

A trigger plan has a name, a priority (0 to 3) and the triggers that start it: DeadlyThreat (339),
ImmediateThreat (274), GloballyAware (265), ThreatInZone (212), DistantThreat (80),
GloballySuspicious (75), Sound (62), SuspiciousThreat (10). A typical guard: `ROE Advance`,
`ROE Normal`, `GuardSpot`; on ImmediateThreat or DeadlyThreat, say "Intruders", run to a spot and
`Cover` a doorway.

The original knows more steps than the missions use, which its AI makes for itself: EngageEnemy,
FindCover, EliminateThreat, InvestigateDisturbance, HoldGround, ScanForThreats, FollowActor,
FindPath, OpenDoor, ClimbLadderUp/Down, Panic, Surrender, Berserk, Hesitate, RetreatToInsertion,
GrenadeRoom, ClearRoom, BreachDoor and others. Sounds come in
kinds: Speech, Gunfire, Footstep, Explosion, Combat, BulletHit, Alarm, Environment.

No plan or mission in the data names ClimbLadder, ClimbLadderUp or ClimbLadderDown (the word
"Ladder" in TD14_THT.pln and TD15_THT.pln is a team name). The AI makes those steps itself when its
way crosses a ladder, which the MAP gives as a transition line named for one (`ladder.rs`). Our
terrorists do not climb: their grid has no ladder edges, so ways stay on one floor's side of every
ladder. Only the player's team does (`Navigation::for_squad`).

Each mission's `.mis` also sets a `Max LOS Distance`: 4000 on 74 of them, 2500 to 5000 on the rest.
The levels have AI path points and cover points (the debug map draws them); ours does not read
them yet.

## What a terrorist knows

The AI keeps several states apart, as the game's debug map colors them: alertness,
awareness, threat awareness, psychological state, behavior, combat state, ROE, and panicked.

## Waiting in a stance

The stances are numbered Kneel, Cower, Sit, Squat, Stand, Lean, SitInChair, Slouch; an
unknown one stands. Until something happens, the game plays the stance's rest, a short loop, and
now and then a fidget, picked by chance from the stance's own; after it the character rests in the
pose the fidget ends in, its `r` motion (`tib_4a` then `tib_4ar`).

| Stance | Rest | Fidgets, with the chance of each and those before it | Rest between |
| --- | --- | --- | --- |
| Stand | `tib_1r` | `tib_3` .15, `tib_2` .45 (it is in the table twice), `tib_4a` .6, `tib_5`..`tib_9` .05 each, `tib_10` the rest | 190-395 |
| Lean | `til_1r` | `til_1` .3, `til_2` .6, `til_3` | 190-395 |
| Squat | `tic_1r` | `tic_1` .33, `tic_2` .66, `tic_3` | 240-520 |
| Kneel | `hik_1r` | `hik_1` .33, `hik_2` .66, `hik_3` | 240-520 |
| Slouch | `tis_1r` | `tis_1` | |

The rest between is counted only while a rest plays, in updates of the character's
motions. Some teams' standing characters pick `tib_c1`..`c6` instead, by a table. Standing and leaning also smoke (`tib_cig1` lights up, `cig2`
puffs 5 to 8 times, `cig3` throws it away, with a `cigarette_rob` model in the hand), drink from a
`flask_sob` (`tib_11`, `til_4`) and talk in pairs (`tib_t1`..`t4`), at chances that depend on
whether they are alone. Squatting and kneeling also play `rmrc_base` and `hst_kneel_cyc`, and a squatter without a rifle or subgun plays `tmic_*` instead.

## Seeing

Every frame, each pair of characters is tested both ways. For A seeing B:

- **Close by**, within 250 units, each sees the other whichever way it faces.
- **Further**, B must be in A's field of view: the angle from A's facing to B within a cone whose
  cosine is a per-character value.
- **Range**: B is seen in full within A's sight range times how visible B is, and seen
  only partly (a glimpse) out to 1.75 times that. This holds close by as well.
- **Line of sight**: a ray from A's eye must reach B (through the faces sight passes),
  B being in A's room or in one A can see into.
- A seeing B is noted: who, where, and whether it was only a glimpse,
  up to 50 a frame. What A then does about it is its own mind's (below).
- Nothing is kept for a target A is already after: the cone and the range are the same for it as
  for anyone. Keeping after someone out of view is the brain's (its threats, below).

How visible B is: 1 standing, 0.7 crouched, 0.5 lower still, 0.4 for some kinds of character;
1.2 times that while moving or turning; and in the dark, the light on B (0.299 R + 0.587 G +
0.114 B) below 0.3 makes it that fraction of 0.3 as visible, unless A can see in the dark.

The field of view and range, from A's view angle `fov` (the full angle; a scope narrows it), the
normal view angle `F` (1.8 radians, 103 degrees) and alertness:

- `k` = 0.6 Bored, 0.8 Ready, 1 Alert;
- field of view: the cone's half-angle is `k * fov / 2`;
- range: `L * k * tan(F / 2) / tan(fov / 2)`, `L` the mission's `Max LOS Distance`; times 0.8 for
  some kinds of character, 1.2 while A crouches, 0.7 for some of its ways of moving.

So with the normal view an alert terrorist sees out to `Max LOS Distance` in a cone 103 degrees
wide; a ready one 0.8 of the distance in 0.8 of the angle, and a bored one 0.6 of each (62 degrees
wide). A glimpse goes 1.75 times as far.

Ours: terrorists see players this way, with the turning, the dark and the 0.8 kinds left out (a
turning player counts as still, everyone as lit). A terrorist's own stance and way of moving are
left out too: its range is as standing still. A terrorist's view is taken as the normal one.
Players' and teammates' sight is not this yet.

## Aiming and firing

Players and terrorists aim the same way, through a spread that closes over time, as the
original's reticle does. Ours does it for players (sim/aim.rs), with the MP5K's numbers and a
skill of 90, and `v` the yaw turned in the tick over its length (radians a second, times the view angle over the normal one); not yet the stun, or other guns.

The weapon file gives, after the ammo's name, the "Targetting" multipliers
for each way of moving, then three more. `tw_ak47.wpn`:

| Entry | AK47 | |
| --- | --- | --- |
| 1 | 0.36 | Stopped |
| 2 | 1.01 | Shuffle (a slow walk, backing up, a side step) |
| 3 | 5.55 | Walk |
| 4 | 8.80 | Walk fast |
| 5 | 16.58 | Run |
| 6 | 0.70 | Crouched (times the one for moving) |
| 7 | 1.84 | recoil: the spread's growth at the first shot |
| 8 | 2.84 | twice the time, in seconds, the spread takes to close |
| 9 | 0.40 | (not used) |

The spread's size, `m`, with `s` the shooter's skill
over 100:

- `m = (6 - 5s)` times the weapon's multiplier for how they move and Crouched if
  crouched; times 8 while a flashbang stuns them (counting down) and
  3 when wounded.
- The spread angle goes from `0.02 m` radians down to `0.00083 m`
  (`0.0276 m` stunned) as `(1 - t/T)^2`, `t` the time since it began to close and `T` half the
  weapon's entry 8 (0.5 s without a gun); times `1 + v^2`, `v` how fast they turn,
  in radians a second. Never wider than 15 degrees.
- It starts again from the widest when how they move or their stance changes, or a stun.
- Each shot widens it by the recoil: the first by entry 7, and each after by a growth that comes
  down toward 1 (`g = (g - 1) * 0.7 + 1`); then it closes again.
- A shot leaves within the spread: `r = (1 - u1 u2) * spread` off the aim, at a random
  angle round it, `u1`, `u2` uniform in 0..1. So most shots go out toward its edge (on average at
  3/4 of it), not into its middle.
- Ours, not the original's: the `handling` setting (GAMEPLAY+, original by default, the host's in
  a hosted game) at modern bends the players' and operatives' numbers, never the terrorists': the
  multipliers for how they move by 1, 0.8, 0.5, 0.45 and 0.4 (stopped to running), the recoil's
  part over 1 by half, the time to close by 0.6, the `v^2` of turning by half and the wound's 3
  to 2.

Before it fires, a terrorist takes aim. Each frame it takes as its target the nearest
player it sees in full (not a glimpse) within a fifth of its view angle either side of where its
body faces, and its aim point swings toward them from where it was, starting from
where the body faces. The swing is at most `t / T * (1.3 - s) * 10 pi` radians a second, `s` its
Assault skill, `t` how long it has been swinging at this target, up to `T`, half the weapon's
second timing value (0.5 s without one). Once the aim is on them the trigger rule below may fire.
Every pair is tested every frame (only the same side is left out), and what is seen one frame can
be the target that frame. In the game there is a clear pause before one facing you fires: raising
its weapon from waiting. From leaning and slouching the original has motions for standing up with
the rifle (`rmt_llup`, 36 frames, `rmt_slup`, 51); ours plays those and holds fire until they are
done. From standing, squatting or kneeling ours aims at once.

The gun's skill is Assault, or toward Sniper as a scope zooms in.
The trigger's `s` is Self-control. The actor's skills come in the file's order, Aggression first, with Stamina, Assault and
Grenades among them (a grenade's spread uses it).

A terrorist aims at its target's head if its skill is over 74 (and one more of its traits is
low enough), otherwise at the middle of the body (a fixed height
over the feet). It pulls the trigger when the spread, as wide as it is at the target
(the angle times the distance), is at most `15 - 7s` units, or the spread has nearly
closed (`(1 - t/T)^2` at most `0.15 - 0.14s`); and never while it is wider than 180 units there,
or while it is switching weapons. `s` there is its Self-control.

For an AK in the hands of a terrorist with an Assault of 40, standing still: the spread closes
from 1.7 degrees to 0.07 in 1.4 s, and it fires once that is 12 units wide at the target (at
10 m, 1000 units, after about half a second), or nearly closed. Running: 15 degrees down to 3.2.

A terrorist carries its kit's Secondary as well as its Primary (167 of the 330 in the missions
do). When the primary and its magazines are empty, it draws the sidearm. The original switches
weapons (it holds fire meanwhile, above), but has no motion for a terrorist doing it, so ours
takes a second (ours), then loads the sidearm's first magazine.

A weapon file names three classes just before its model: its kind, how it reloads, and how it
is held. An AK47 is "long arm", "subgun", "long arm"; an Uzi "machine pistol", "pistol",
"pistol". The original picks a terrorist's motions from tables by them, with blocks of their
own apart from the players':

| | By | Pistol | Compact | Subgun | Long arm, sniper |
| --- | --- | --- | --- | --- | --- |
| Hold, standing and kneeling | how it is held | `rwru_p1`, `rwrc_p1` | the same | `rwru_s1`, `rwrc_s1` | `rwru_l1`, `rwrc_l1` |
| Fire | its kind | `rwru_p9`, `rwrc_p9` (machine pistols too) | the same | `rwru_s9`, `twrc_s9` | `rwru_l9`, `rwrc_l9` |
| Reload | how it reloads | `ter_pis_mag_change`, `mg_w1_cr` | | `ter_mag_change`, `twm_mp3` | |

Shotguns reload with `twm_shu_loop`, and bolt actions with `twm_shu` (`twm_snc` kneeling). With
no hold the arms are `rmr_up` and `rmr_cr`. Ours plays these for each terrorist's weapon, and
its reload lasts as long as its motion: 5.6 seconds standing with a rifle (167 frames), 2.4
kneeling, and 1.7 with a pistol. The original's moving terrorists have motions of their own for
some holds; ours walk as players do.

A shotgun's file has two more things after its muzzle: how far its pellets spread, and a list of
the ammunitions it takes, each with how many pellets it fires. The pellets are those
of the ammunition it is loaded with, else one: 4 for 00 buckshot. Each shot goes off
within the spread as any other, and then each pellet goes off that by up to the pellets' spread
in 100, across and up: 2.16 for the Benelli, 3.81 for the SPAS-12. The pellets take
the four quarters round the shot in turn, so 4 pellets put one in each. Ours fires them so.

With nothing left to fire, a terrorist stops fighting. It runs from where the threat is, to the
place farthest from it within 2500 units of walking, and cowers there. This is our own rule.

A flashbang stuns a terrorist in reach with a clear line to it (`grenade::flash_strength`, ours: 1100
units, 8 seconds beside it). The original's only known effect is the spread, times 8 while stunned (above).
Ours goes further, as our own rule: a stunned terrorist sees and hears nothing, cannot aim or fire,
and crouches (Cower) where it is until the time is up, when it stands again, fully alert (`Mind::stunned_until`).
It takes no damage.

## What a bullet does

Whoever fires it, a bullet's effect comes from the gunfire combat model, `data/kit/gfcm.txt`
:

- Each kind of ammunition (a weapon file names it after the muzzle, and says after its zoom
  factors whether it is suppressed; the chart lists most kinds twice, plain and suppressed) has a
  kill energy, how far it can kill, and how it falls off: over `d` meters it loses
  `d * a + d^2 * b`. Past its reach it does nothing.
- Within its reach, the energy that reaches the target, held to the kill chart's lowest and
  highest, picks a row of the chart. For the part of the body struck (head, chest, abdomen, legs,
  arms) a roll from 1 to 100 picks what it does: no effect, wounded, incapacitated or dead, the
  higher rolls doing worse. A shot to the head from in front rolls twice as high, and one from
  either side half as high again, but for one to the legs (never above 100).
- A character's state only gets worse. A wound adds to their wounds, and when those reach their
  limit they are incapacitated: 1 for a Stamina up to 30, 2 up to 60, 3 up to 80, 4 up to 90, 5
  above, one more for an operative. Three wounds to the legs incapacitate too, and ten wounds
  kill. A terrorist's Stamina (with its other skills) is four fifths of its actor file's on Easy
  and a fifth of the way to 100 more on Hard; a hostage's is as its file has it.
- Also there, not used yet: the stun energy and its chart (dazed, stunned), armor (`TR_ARM1.eq`
  and the like), which turns a share of the kill energy into stun, and the first number per
  ammunition, how much a body slows the bullet going through.

Ours (gfcm.rs, combat.rs): health is still the 100 shown, and a wound takes its share (all of it
for a Stamina-30 terrorist on Easy or Medium, a fifth for a player, whose Stamina is taken as 85);
being incapacitated is dying. Everyone wears light armor, which the chart lists nothing for. The
difficulty is the host's: a server sends it with the game, so every player's copy and a replay
place and harden the terrorists alike.

In ours a body keeps the height of the floor it stood on, so on a stair it can float over the
lower steps. The `corpse_settle` rule (once a setting, removed from the game; only a recording or a hosted
setup that carries it on still has it) lowers it, once its fall is over, until it touches the floor
under it.

How a character flinches and falls goes by its stance (the stance is the index in the list above, Kneel 0 to Slouch 7):

| Stance | Wound | Death, resting in it | Death, roused |
| --- | --- | --- | --- |
| Stand, Lean | by the limb or side (`thwu_*`) | Lean: `rhd_ll1` from in front or the left, else `rhd_ll2` | by the limb or side, as standing |
| Kneel, Cower, Squat | by the side (`rhwc_bf`, `bl`, `bb`, `br`) | `rhd_cr1` from in front or the left, else `rhd_cr2` | in front `thdc_2` or `hw_fr_cr2`, behind `thdc_1` or `hw_bk_cr2`, the sides `hw_lf_cr2`, `hw_rt_cr2`; a blast `thdc_e2` from in front or the left, else `thdc_e1` |
| Sit | `thws_1` | as kneeling | `thds_2` from in front or the left, else `thds_1` |
| SitInChair | none | `rhd_vh3` | as standing |
| Slouch | none | `rhd_sl1` | as standing |

Which characters count as resting goes by the character's kind; ours rest while
they neither aim nor walk. Running crouched, the original falls with `thdh_1` or `thdh_2`; ours do
not run crouched. Hostages have deaths of their own (`hhd_kn*`, `hhd_cw*`), not taken yet.

A dead character drops its weapon. Ours lets go of it 0.3 seconds into the fall (ours), and it
lies on its side on the floor where the hand was then, pointing as it did.

## Hearing

The original's sounds have kinds: Environment, Alarm, BulletHit, Combat,
Door, Explosion, Footstep, Gunfire, Speech. Mission plans react to them by triggers (`Trigger
Sound Alarm`, 55 of them, and `Trigger Sound Combat`), beside the threat
triggers (GloballySuspicious, GloballyAware, SuspiciousThreat, DistantThreat, ImmediateThreat,
DeadlyThreat, ThreatInZone). `soundvol.txt` gives each sound how far it is heard: an
unsuppressed gun 10000 to 12500, a suppressed one 1000, footsteps 500 to 1500 by pace and gear
(`F_TW`/`F_TR`, walking and running; `INT`, `LEQ`, `HEQ`, no, light and heavy equipment).

Ours (sim::terrorist): every sound the game makes at a place, the players' shots and their
footsteps are heard by the terrorists within that reach, and through walls within half of it
(ours). Footsteps, four a second, are heard half as far as they sound for light gear (walking
400, running 500), never through walls, and creeping not at all: heard to the sounds' full reach,
every step made the terrorists far too sharp. One that hears something turns toward it with its
weapon up, for ten seconds (ours), so it is quicker to fire on whoever comes. How much more
alert it grows is under Threats and awareness, below.

What it does then is its team's plan's (mission.rs reads them: the plan's `ROE` lines, its steps,
and its trigger plans). With no one to fight, Investigate and Advance go to see, at a walk or, with
Blitz, at a run; Cautious creeps there; Defend stays put. When one of a trigger plan's conditions
holds, the team turns to it, once, the lowest Priority first (and `RemoveSamePriorityTriggers`
rules out the others of its priority); `Sound Combat` is having heard gunfire, and `ThreatInZone
N` a threat one of them knows of in one of zone N's rooms; `Time N` is N seconds into the game; and `Sound` of a kind (`Gunfire`, `Door`, `Explosion`, `Footstep`,
`BulletHit`, `Alarm`, `Combat` for any of the first three) is one of the team having heard that kind (see Plan steps below).

## Threats and awareness

Each character keeps two grades, which the triggers test: its threat, and its
awareness. A threat condition holds while one of the team is at just that level, not above it.
So a team that goes straight to Deadly does not set off an ImmediateThreat plan until the
threat falls back to Immediate. GloballySuspicious and GloballyAware are the same for awareness.

A character keeps track of up to five threats, each with how it learned of it, where,
and when it last noticed it. Its threat is the worst of them:

| What it knows of | Threat |
| --- | --- |
| An enemy it sees now | Deadly |
| An enemy it saw before, or one who shot it | Immediate |
| Footsteps or gunfire within 2000 units of where it stands | Immediate |
| The same further off | Distant |
| A door, or a sound heard only through a wall | Suspicious |

A quiet threat is forgotten 5 seconds after it was last noticed, and the others after 40
(15 for some kinds of character). A threat whose player
is dead or gone is forgotten at once. Noticing the same kind of threat within 50 units of one it
knows of renews that one.

Awareness is 0, 1 suspicious or 2 aware. It only rises, and it spreads to the whole team at once. It sets the alertness too: suspicious makes a bored character ready, and aware makes
it alert. Neither ever falls below what the mission gave it. After 30 seconds with nothing new, a
suspicious character is bored again, though still suspicious. An alert one stays alert.

| What happens | Awareness |
| --- | --- |
| It sees an enemy, or a dead terrorist | aware |
| It hears gunfire or a blast, not through a wall | aware |
| It glimpses an enemy, out past its sight range | suspicious |
| It hears footsteps, a door, or gunfire through a wall | suspicious |

Sounds have kinds, set by flags on the sound. Ours has two: footsteps, and any other
sound, which counts as gunfire when it carries 5000 or more. The original also marks some sounds
as heard faintly; ours takes a sound heard only through a wall as faint. The original adds a heard threat only for an enemy's sound; ours does not know
who made a sound, so a terrorist's own gunfire counts too.

Being shot is our own rule: the terrorist turns on the shooter, knows of them as a threat, and
its team becomes aware.

A plan's steps are its way (`Plan::route`): `MoveTo` places and `PatrolPath` points to go to in
turn, `PlanLoop`/`EndLoop` round and round, `PlanTrack`/`EndTrack` once, `ChangeSpeed` units a
second (under 350 a creep, under 650 a walk, else a run) and `GuardSpot`, where it stops and stays.
A terrorist with nothing else to do walks its plan's way from doorway to doorway, at its plan's
speed (a walk, or with Blitz a run); going to see what it heard takes it off it, and it walks back
to the step it left once it has stopped listening; turning to a trigger plan starts that plan's
way from the top. Ours does not use `MoveTo`'s last number (0 or 1, 1 mostly where the way climbs).
A mission's zones are sets of its rooms (the `.mis`'s `ZoneRooms`, a room and its zone a line).
`AddZone` and `ClearZones` set the zones a team patrols, and `PatrolZones` sends it from room to
room of them, to the middle of one picked at random, staying three seconds (ours) in each, on
and on.

`Cover` names two places: the one to watch, then the one to take cover at. The team
goes to cover in a wedge. The first stands at the place. The others stand 150 units back and 150
aside for each pair, on alternate sides (the second and third at 150, the fourth and fifth at
300). Once there, each faces the watched place, fanned out by a share of a half turn, and stays.
It fights whoever it sees, as it would anywhere.

`SearchAndDestroy "name"` hunts a character by name, nearly always a hostage. While
the terrorist cannot see them, it walks to where they are, and looks again in a while once it
gets there. Once it sees them, it fires on them, before anyone else, if `EngageHostagesOn` came
before in its plan; otherwise it only stands by them. When they are dead, it goes on to the next
step. The original also looks for the way again every 20 seconds, as its target may move; ours
do not move yet.

Hostages stand where their team starts, in their kit's model, with no weapon and no mind of
their own yet. A terrorist's bullets hit them; they do not hit other terrorists. Hostages pick
their starting places apart from terrorists, so terrorists start where they did before
hostages were placed. The other steps are under Plan steps below.

## Walking

Ours does not use the level's path points yet. Ours walk a grid
(sim::nav): places 40 units apart across each room's floors where a body fits among that room's
own walls (the rooms overlap, so each room's are found among its own), each joined to those beside
it a step (45 units) up or down away, and to the next room's through the doorways between. It
spreads out from where the characters and the players' spawns are, so the sea round a ship gets
none: rm02 has 17000 places, made in a fifth of a second the first time a terrorist is about. A
way is the shortest across the places, made straight where there is floor all along and a body
fits all along (checked every 10 units: a line between places can cut a wall's corner), and
stopping before each doorway. A place, and a step across a corner to the next, keeps clear of the
walls of every room whose volume holds it, not only its own: rm16's grounds hold rooms whose walls
their places once walked through. A place, and each straight leg, also needs head room: no face
that points up, such as a table's top, between a step and a body's height over it. Such a face
counts as floor, so no wall kept bodies out from under it. rm16's grid takes 0.57 seconds. A
shut door costs 400 units more (ours), so an open way is taken when it is
not much longer. Places nothing joins have no way between them, found at once without a search. A
terrorist looks for a way to what it hears at most once a second, and once in five seconds toward
much the same place (within 500 units), unless a door has opened or shut since; and only one
of them looks in a tick, the rest waiting their turn (a search on rm16 takes a few
milliseconds, and the first shot once set five searching at once); one patrolling its
zones that finds no way to a room tries another a second later. Ours, to keep them from looking
at every shot. They walk a way at a player's speed, on their feet, keeping to the floor and up
stairs.

Terrorists closer than two bodies' width (60 units) push apart, at up to 150 units a second.
Players and unarmed characters stay put and push them away. A push never takes a terrorist
nearer a wall or off its floor. A walking terrorist does not step into anyone. Held up on the
last point of its way, it counts as there; on any other point, it goes on without it after a
second. When someone stands on the next point of its way, it counts as there once it is close.
These are our own rules.

Doors on the way they open, as the original does: its MoveTo step adds an OpenDoor step when the next point of the way has a door, and OpenDoor goes to the door's
handle, works it, and waits until it is open. Ours stop where the way meets the doorway, open the
door as a player does (its sound plays), face it, and go on once it is all the way open. They do
not close doors behind them, or walk as their own weapon's hold.

## Not in ours yet

- Sight: the light on a character, a player turning on the spot, the kinds of character that see
  0.8 as far, and a terrorist's own stance and way of moving.
- Firing: the original's own bursts and rates of fire, and a sniper's skill with a sniper rifle.
- Hearing: what a sound starts without a trigger, beyond what is above.
- Moving: the path points, locked doors, and the ROE's speeds (Normal, Blitz).

## A first version

Small enough to try out on the maps we play, and grow from:

1. Terrorists from the mission files, where the mission puts them: the team's actor, kit, stance,
   alertness and one of its starting spots. Done (mission.rs, kit.rs, characters::place_terrorists,
   sim::idle): a team at one of its places, facing its heading (256ths of a turn from +z, which
   examples/mission-headings.rs settles: that way 12 of 574 face a wall within 100 units, against
   33 to 90 any other way), its members side by side, each in the model their kit names with their
   actor's textures, the kit's weapon (the primary, or else the secondary) in the right hand,
   waiting in their stance with its rests and fidgets. Still to do: smoking, drinking and
   talking.
2. Seeing, as above: field of view and range from their alertness and the mission's Max LOS
   Distance, the player's visibility (crouched, moving) and line of sight. Done (sim::terrorist),
   but for the light and a player turning on the spot. Seeing a
   player makes them alert, and so does being shot by one, who becomes their target.
3. Reacting to a player in view: turn toward them and fire. Done: they turn at 180 degrees a second
   (every character's turn), aim through the spread above with their weapon's numbers and their Assault skill,
   and pull the trigger by the rule above once they face the player, at their head if they shoot
   well and else their middle. The spread opening with each shot makes bursts of the automatics.
   Shots are as fast as the kind of weapon (ours: 600 a minute for automatics, a pistol 0.3 s,
   a sniper's rifle 0.6 s, a shotgun 0.8 s) and hurt as players' bullets do, with the weapon's own
   sound. They reload when the magazine is empty, from the magazines the kit gives them.
   They stand, or kneel when squatting or kneeling, with the gun up as a player fires.
   Bullets do what the gunfire combat model says (above).
4. Then hearing (gunfire, footsteps), the guard and patrol plans (GuardSpot, MoveTo loops),
   triggers, and moving to cover.

## Plan steps (what the data uses, and what ours does)

Every step the 571 readable terrorist plans use is typed (`src/mission/steps.rs`, counted by a
data test): MoveTo 69519, GuardSpot 6738, Cover 1731, AddZone 1620, PlanLoop 1345, PlanTrack 1197,
SearchAndDestroy 1056, EngageHostages 711, PatrolZones 1095, ClearZones 510, Defend 532,
ManipulateObject 884, UseRadio 431, Snipe 411, KillSelf 243, PlaySound 225, TargetActor 119,
GrenadeLocation 111 frag and 3 flash, EscortHostage 63, GrenadeRoom 57, PlayAnimation 42,
RadioCheckIn 39, ActivateTeam 14, SetBreachingCharge 12. (BT08_LWF.mdf runs two team names together
and is not read.) The trailing `-1` of Defend and Snipe is the same in every plan.

The places come in an order that differs from the team plans: the place to watch or hit first, the
place to stand at second. A `Snipe` starts its sniper at the second place (within 100 units of where
it starts), and a `GrenadeLocation`'s second place is the last `MoveTo` of the route (within 10 units in
many plans), so the first is what it throws at.

- `GuardSpot plus N flag`: stand N seconds where it is, then go on (4, 5, 8 s guards are patrol pauses
  in the plans; 10000 is for good). The flag is 1 on 453 of the 10000 s guards; ours does not use it.
- `Defend x y z -1`: walk to the point and hold it. Ours holds it for good, ignores sounds on its
  way and there (it still turns to them and fires on what it sees), until a trigger plan takes over.
- `Snipe watch post -1`: walk to the post, hold it facing the place to watch.
- `GrenadeLocation kind target post -1`: walk to the post and throw at the target. The data has the
  steps in order and no condition. Ours throws when a player is within 800 units of the target or one
  it knows of is, or it is aware, else after 4 s at the post, with a 1 s wind-up (ours: the original has
  no throw motion for a terrorist). It throws only what its kit carries (`ex_frag.eq`, `ex_flash.eq`), one of its team
  per step, the first to take it on; the others go on. Where the grenade lands is worked out by trying
  15 pitches through the real flight (`sim/lob.rs`). Held up three times on the way to the post, it throws
  from where it stands.
- `GrenadeRoom kind -1 x y z`: the same, from where it stands, into the room at the point.
- `ManipulateObject "name"`: walk to the object of that name in the mission's `Mission Objective
  Objects` and work it for its `.mso`'s `Minimum Time` (4 s for a switch, 1 s for a demolitions job, up to 8
  s), recorded in `Sim::tally`. Without the object it works where it stands.
- `UseRadio`: a terrorist with a radio (the character's `Radio Type` is not `None`) speaks for 2.5 s
  (ours), then the alarm is on: every terrorist is aware and `Sound Alarm` plans go off. Two calls in
  a row, as the plans write them, set it off once.
- `ROE Cautious` creeps along a plan's route. `ROE Advance` goes, when it loses a target for 5 s, to where
  it last saw it. `TerroristEscort` (8 plans) is read and does nothing yet.
- Not taken yet: `KillSelf`, `PlaySound`, `PlayAnimation`, `EscortHostage`, `TargetActor`, `RadioCheckIn`
  (check-in times and an interval a team keeps by radio), `ActivateTeam`, `SetBreachingCharge`, `Surrender`.

## Hearing (numbers)

How far a sound carries is `soundvol.txt`'s, per sound: an unsuppressed gun 10000 to 12500, a
suppressed one 750 to 1030, a grenade 15000, footsteps 500 to 1500 (ours hears a walk at 400 and a run
at 500 and not through walls). It has none for doors; ours is 1200. A sound reaches a terrorist
along the level's rooms (`sim/hearing.rs`): straight when nothing stands between, else round the
corners of the open doorways between the rooms (`Visibility::path`, shut doors count as walls), as far
as it carries. With no way along the rooms, gunfire and blasts are heard through the walls at half
their reach (ours), faintly: suspicious, not aware. A door is heard as a stir. A suppressed gun's
reach is under 2000, so it is a stir too, never `Gunfire`. A heard threat nearer than 2000 units is
Immediate, farther Distant (the original's).
