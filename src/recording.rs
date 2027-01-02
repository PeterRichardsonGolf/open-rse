//! Recorded games (demos).
//!
//! The sim is deterministic, so a game is fully described by how it began and the `Input` of
//! every tick. A recording is that, plus a checksum of the sim every second, so that playing
//! it back can tell the moment it stops matching what was recorded (a changed rule, a changed
//! data file, a different build).
//!
//! The file is binary and little-endian: a header, then the inputs, then the checksums. An input
//! is stored as what changed since the one before: a byte says which of the buttons and the two
//! look angles changed, and then come the new buttons and the angle changes, which are small
//! (the mouse moves a little each tick), so a tick with the mouse still costs one byte.

use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::bytes::{Before, Reader, Writer};
use crate::level::LevelSource;
use crate::mission::Difficulty;
use crate::sim::{Input, Sim, TICK};

/// Every this many ticks, the sim's checksum is recorded
pub const CHECK_EVERY: u32 = 60;

/// Whether a live game's ladders are the level's flagged wall strips (`Rules::ladder_walls`): on, as
/// the original has it, unless a test card turns the rule off by name (`rules_off`). Every place that
/// sets a live game's rules asks this, so that the team's grid is built with the ladders the game has.
pub fn live_ladder_walls(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "ladder_walls")
}

/// Whether a live game's team sees as the original's operatives do (`Rules::operative_sight`): on,
/// unless a test card turns the rule off by name (`rules_off`)
pub fn live_operative_sight(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "operative_sight")
}

/// Whether a live game's plan teams run as the original's (`Rules::plan_execution`): on, unless a
/// test card turns the rule off by name (`rules_off`). The start of a game played alone and the
/// rules of each of its frames both ask this, so that its teams start as its rules say.
pub fn live_plan_execution(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "plan_execution")
}

/// Whether a live game's terrorists and teammates aim at the part of someone they see
/// (`Rules::aim_at_seen_part`): on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_aim_at_seen_part(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "aim_at_seen_part")
}

/// Whether a live game's body armor takes its share of the kill energy (`Rules::armour_damage`): on,
/// unless a test card turns the rule off by name (`rules_off`)
pub fn live_armour_damage(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "armour_damage")
}

/// Whether a live game's terrorists and teammates hear and remember as the original's
/// (`Rules::original_hearing`): on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_original_hearing(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "original_hearing")
}

/// Whether a live game's terrorists react to what they hear and patrol as the original's do
/// (`Rules::heard_reaction`): on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_heard_reaction(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "heard_reaction")
}

/// Whether a live game's terrorists keep the original's other rules (`Rules::original_terrorists`):
/// their trigger plans, the difficulty's share of their skills, their looks for bodies, fear's
/// inputs and giving up with nothing left to fire. On, unless a test card turns the rule off by
/// name (`rules_off`).
pub fn live_original_terrorists(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "original_terrorists")
}

/// Whether a live game's terrorists act on their fear as the original's do
/// (`Rules::fear_reactions`): their fear check, panic and giving up from fear. On, unless a test
/// card turns the rule off by name (`rules_off`).
pub fn live_fear_reactions(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "fear_reactions")
}

/// The version this build writes: the last byte of the magic
pub const VERSION: u8 = 215;
/// The first version that can name a later game's level
const LATER_LEVEL_FROM: u8 = 121;
/// In the map's place: a later game's level follows, in a file of a version before `LATER_LEVEL_FROM`
const LATER_MARK: &str = "<later level>";

const MAGIC: &[u8; 8] = &[b'R', b'R', b'D', b'E', b'M', b'O', 0, VERSION];
const MAGIC_V5: &[u8; 8] = b"RRDEMO\0\x05";
/// The versions read besides this one (the last byte of the magic): 5 (see `cap_counts_player`),
/// 7 (before the fall speed), 8 (before the handling), 10 (before corpse_clear), 11 (before the
/// hunt's terrorist count), 12 (before our hunt settings), 13 (before the start modes), 14 (before
/// the player keeps out of bodies), 15 (before a run key speeds a ladder climb), 16 (before a door
/// could stop part open), 17 (before a grenade met the level around it, whoever stood where), 18
/// (before the team's AI was kept), 20 (before a stick's push set the walk), 21 (before a smart tap
/// picked its door and teammate by the crosshair's own line), 22 (before a terrorist opened a shut door the
/// grid did not mark on its way), 23 (before fear and the Stealth roll), 24 (before the team's
/// search order), 25 (before the ladders were the level's flagged wall strips), 26 (before the
/// plan's teams ran as the original's, and the header's byte of plan rules), 27 (before a terrorist
/// and a teammate aimed at the part of someone they see), 28 (before a terrorist's skills followed the
/// difficulty), 29 (before body armor took its share of the kill energy), 30 (before an operative looked at a shot it
/// heard as the original's does, and the header's byte of heard-look rules), 31 (before a hunt's
/// terrorists were kept apart at their starts), 32 (before the gap grew with the map and the count), 33 (kept
/// for another rule added beside it), 34 (before a follower kept walking while the one it follows walks on).
/// 35 (before teammates turned smoothly while they walk, 37), 36 (kept for another rule added beside it),
/// 37 (before a hunt's terrorists faced away from the insertion zone, 39), 38 (kept for another rule), 39
/// (before a search swept rooms seen whole and a walker went by its route's own heading, 40),
/// 40 (before the terrorists' four rules of hearing, reaction, the rest and fear, 42), 41 (before a
/// hunt's terrorists kept out of the insertion zones' boxes, 42; no build wrote 41), 42 (before the rooms a
/// player or a team's search starts from were the floor's and the rooms around the feet together, 43),
/// 43 (before a search's revisit walked its rooms again, its pick was the cheapest walk, and a stuck
/// teammate was put back only a short hop away, 44), 44 (before the terrorists' barks: the killer's
/// taunt, the shout at a grenade, the suspicious line and the mission's one alarm, 45), 45 (before a
/// hunt's terrorists stood at the height of the walking-graph point they start on, 46), 46 (before a
/// searching elite team answered fire from a shooter it does not see, 47), 47 (before
/// floors and walls were sorted by the original's slope rule, 48), 48 (before a search swept its
/// rooms in a fixed order, a floor at a time, 49), 49 (before a room's own faces held a body up
/// only where the level lists them as its floors, 50), 50 (before a terrorist dropped a target it lost at
/// once, 51), 51 (before a use press with no door or ladder in reach climbed onto a ledge ahead as the
/// original's does, 52), 52 (before the stun and the grenade escape were the original's, 53), 53 (before a team whose leader fell went on with its step as the original's does, 54), 54 (before a flashbang reached whom the original's does, 56), 55 (kept for another rule added beside it; no build wrote 55), 56 (before the hostage flash setting, 57), 57 (before a ledge was measured from 10 below the feet, 58), 58 (before a fallen body read its floor among its own room's sections, was kept off the walls by the level's wall strips and turned its limbs to the floor as the original's does, 59), 59 (before a fall played at the original's rate of one frame to each 0.03 s, 60), 60 (before a shot went only through the rooms reached through portals from the shooter's own floor room, 61), 61 (before a door made the sounds of its record and the game's: "NONE", a locked door, a picked lock, a blown door, 62).
/// 94 (before a terrorist aimed at the head only with its spread closed, 95), 95 (before a hunt's terrorists ran the rules of
/// engagement drawn for their teams, 96), 96 (before a terrorist fired on a hostage only as the is-enemy test allows, 97),
/// 97 (before a SearchAndDestroy step held the man it hunts until he was gone, down or dead, 98), 98 (before an Advance
/// team at Normal or Blitz pace let its plan steps go first and an Investigate step turned to a better remembered threat,
/// 99), 99 (before a RadioCheckIn and its answers said their radio lines and waited for them, 100), 100 (before a
/// GrenadeLocation step ran as the original's, 101), 101 (before the walk sweep read a strip by its floors two units along
/// the walk, 102), 102 (before a walking terrorist or hostage stood on its `.sht` area's floors, 103), 103 (before men
/// passed each other as the original's, 104), 104 (before a bot's sight stopped where a bullet does, 105), 105 (before
/// a mod's lists of sounds, bullets and blasts added to the game's and open leaves let bodies by, 106), 106 (before doors took
/// damage, 107), 107 (before blasts and throws went by the original's rules, 108), 108 (before the dead fell and were taken over
/// after as the original's are, 109).
/// 109 (before a walker kept its area under a link to an area with no floor there, 110), 110 (before a following
/// hostage's way went over ladders, 112), 112 (before a mission's vehicles and teams that start inactive were played,
/// 113), 113 (before play could go on after the end, 114), 114 (before a vehicle could be broken, 115), 115 (before a climb went
/// before a door out of the original's reach, 116). No build wrote 111.
/// 116 came before the charge rules of 117.
/// 117 (before a follower kept to its floor, 119), 119 (before devices broke, 120, and before what a man carried slowed him, 122).
/// 122 (before the header's rule flags were eight bytes, 123), 123 (before a gun fired the round its kit names, 124), 124 (before a mission's teams started in file, 125), 125 (before what stands on a destroyed object fell, 126), 126 (before a hunt's terrorists could start in fire teams, 127), 127 (before the footsteps could go unheard, 128), 128 (before the small rules of the AI and the voices, 129).
/// 161 (before a man walked out of a squeeze between two walls, 163).
/// 165 (before living men were kept clear of the walls, 166),
/// 166 (before an input could carry the hand on a door, 167),
/// 167 (before a blast looked for a man by the floor he stands on, 168),
/// 168 (before the header's rule flags took a second word, 169),
/// 169 (before the mission's plates were stood on, 174),
/// 174 (before a plate set off what it names, 175),
/// 175 (before the mission's placed sounds, 176),
/// 176 (before a shut door could stand against a hand frag, 177),
/// 177 (before motions played at the original's clock, 178),
/// 178 (before a fall from high hurt, 179),
/// 179 (before the last rules of the stock AI, 180),
/// 180 (before a hand frag threw fragments, 181),
/// 181 (before the hidden hunt starts, 182),
/// 182 (before a round was stopped only by the rooms it flies through, 183),
/// 183 (before the modern spread went by a man's speed, 184, and a mission's time limits were kept, 186). No file has 184 or 185,
/// 186 (before a mission was won and lost by its conditions' results, 187),
/// 187 (before the small sounds: a bounce by its face, a step onto water, a landing from high, 188),
/// 188 (before only a sprint bloomed under the spread by speed, 189),
/// 189 (before a terrorist's legs went by his wounds and panic, 190),
/// 190 (before a hostage went and climbed by the ledge strips, 191),
/// 191 (before a blast stunned and blinded by the original's times, 192),
/// 192 (before a lost enemy no longer drew a terrorist to where the fight began, and zone triggers went by the team, 193), 193 (before terrorists' ways went over ladders and up ledges, 194),
/// 194 (before a follower of a running man ran too, 195), 195 (before a hostage followed as a teammate does, 196),
/// 196 (before a door waited for the man's hand, 197),
/// 197 (before a man went by his own actor file's Stamina, Assault and Sniper, 198),
/// 198 (the original's trigger, 199), 199 (reloads and changes by their motions, 200).
/// 200 (a throw by its motion, 201).
/// 201 (a scope, water and a climb take the run or the speed away, 202),
/// 202 (a round goes on through people, 203),
/// 203 (a busy man takes no ladder, climb or door, and on them, in the air or at work begins no reload or change, 204),
/// 204 (a man stepping aside backs on his backward legs, walkers who fire have their gait's own arms and a hostage his
/// Bored, panic and backward walks, 206).
/// 209 (before a mission object did the same whoever worked it, 211),
/// 211 (before a man peeked by the original's keys, rate and way back, 213).
/// 213 (before rounds and eyes went through the gaps of the railings and barbed wire the game's list forgets, 214).
/// 214 (before a man who aims kept his gun up through a gesture, 215).
/// No build wrote 9.
const OLDER: [u8; 190] = [5, 7, 8, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, ADOORS_OPEN_FROM, GLASS_BOUNCE_FROM, THROWN_ONE_ROOM_FROM, PANE_BULLETS_FROM, PANE_BLASTS_FROM, DOOR_GLASS_FROM, EYE_ROOMS_FROM, LOCKED_DOORS_FROM, SHOT_ONE_ROOM_RESERVED, MISSION_OBJECTS_FROM, WEAPON_ZOOMS_FROM, SHOT_ONE_ROOM_FROM, ZOOM_STEPS_FROM, AUTO_DOORS_FROM, FLOOR_BOUND_FROM, HOSTAGE_LEAF_WAIT_FROM, 79, 80, 81, 82, 83, FLOOR_STAND_SAFE_FROM, HOSTAGE_FOLLOW_FROM, 86, 87, 88, 89, 91, TEAM_ZONES_FROM, NO_SURRENDER_FROM, BODY_ROOMS_FROM, CLOSED_HEAD_AIM_FROM, HUNT_ROE_FROM, HOSTAGE_ENEMY_FROM, HUNT_HOLDS_FROM, ADVANCE_RETARGET_FROM, RADIO_LINES_FROM, GRENADE_LOCATION_FROM, WALK_SWEEP_FROM, AREA_FLOORS_FROM, 104, BULLET_SIGHT_FROM, OPEN_LEAVES_FROM, DOOR_DESTROYED_FROM, BLAST_RULES_FROM, RAINBOW_DEATHS_FROM, LINK_FLOOR_FROM, HOSTAGE_LADDERS_FROM, VEHICLES_FROM, PLAY_ON_FROM, VEHICLE_DAMAGE_FROM, CLIMB_FIRST_FROM, 117, FOLLOW_FLOOR_FROM, LOAD_PACE_FROM, WIDE_FLAGS_FROM, CHOSEN_AMMO_FROM, FILE_STARTS_FROM, OBJECTS_FALL_FROM, HUNT_TEAMS_FROM, FOOTSTEPS_UNHEARD_FROM, 129, 130, 131, HOSTAGE_BACKS_OUT_FROM, CLIMB_FRONT_FROM, 137, 138, HOSTAGE_SURRENDER_FROM, 140, 141, SHARED_TARGETS_FROM, 143, 144, ELITE_BALANCE_FROM, HELD_AUTO_FROM, SPREAD_BY_GAIT_FROM, 148, 149, 150, 151, 152, 153, 154, 155, QUIET_RIFLES_FROM, 157, 158, TERRORIST_POSTS_FROM, HOSTAGE_RETURNS_FROM, TEAM_PACE_FROM, REAL_FRAGS_FROM, SQUEEZE_OUT_FROM, VIEWER_RAY_FROM, FALLS_KEEP_STOREY_FROM, BODY_CLEARANCE_FROM, 167, 168, 169, 174, 175, 176, 177, 178, 179, 180, 181, 182, 183, 186, 187, 188, 189, 190, 191, 192, 193, 194, 195, 196, 197, 198, 199, 200, 201, 202, 203, 204, 205, YIELD_LEGS_FROM, OBJECTIVE_OBJECTS_FROM, OBJECT_LINKS_FROM, PEEK_RULES_FROM, RAIL_GAPS_FROM];

/// The header's last byte, from version 27, holds the rules added after the byte before it was
/// full, the first of them how the plan's teams run. Bit 0 is `Rules::plan_execution` (from version
/// 27), bit 1 `Rules::aim_at_seen_part` (from version 28), bit 2 `Rules::difficulty_skills` (from
/// version 29), bit 3 `Rules::armour_damage` (from version 30). A rule added later takes the next bit
/// and the next version, and says so in `plan_bits_known`.
const PLAN_EXECUTION_BIT: u8 = 0;
/// The bit of the header's last byte that keeps `Rules::aim_at_seen_part`, from version 28
const AIM_AT_SEEN_PART_BIT: u8 = 1;
/// Bit 2 keeps `Rules::difficulty_skills`, from version 29
const DIFFICULTY_SKILLS_BIT: u8 = 2;
const DIFFICULTY_SKILLS_FROM: u8 = 29;

/// Bit 3 keeps `Rules::armour_damage`, from version 30
const ARMOUR_DAMAGE_BIT: u8 = 3;
const ARMOUR_DAMAGE_FROM: u8 = 30;

/// Bits 4 to 7 keep the terrorists' four rules, from version 42: `Rules::original_hearing`,
/// `heard_reaction`, `original_terrorists` and `fear_reactions`. The byte is full with them.
const ORIGINAL_HEARING_BIT: u8 = 4;
const HEARD_REACTION_BIT: u8 = 5;
const ORIGINAL_TERRORISTS_BIT: u8 = 6;
const FEAR_REACTIONS_BIT: u8 = 7;
const TERRORIST_RULES_FROM: u8 = 42;

/// The header's last byte, from version 42, holds our own ways the terrorists may play that the
/// original's rules replace, each kept as an enhanced setting (off by default), and the cover points
/// made for a level without its own. Each acts only with its parent rule on (`original_hearing`,
/// `heard_reaction`, `original_terrorists` or `fear_reactions`); with the parent off, ours runs
/// anyway. Bit 0 is `Rules::room_starts`, from version 43 (a version 42 file may not set it). Bit 7 is `Rules::operative_sight`,
/// added without a new version: a file written before it has it clear, and so replays with the
/// team's old field of view.
const STAND_INS_FROM: u8 = 42;
/// Bit 1: hearing through walls at half the reach (`Rules::hear_through_walls`)
const HEAR_THROUGH_WALLS_BIT: u8 = 1;
/// Bit 2: the walk to see any sound, given up after 10 seconds (`Rules::walk_to_any_sound`)
const WALK_TO_ANY_SOUND_BIT: u8 = 2;
/// Bit 3: the patrol to a room's centre with its pause (`Rules::room_centre_patrol`)
const ROOM_CENTRE_PATROL_BIT: u8 = 3;
/// Bit 4: a bored terrorist notices a body each tick (`Rules::bored_body_notice`)
const BORED_BODY_NOTICE_BIT: u8 = 4;
/// Bit 5: a panicking terrorist runs to the nearest cover away from the threat (`Rules::panic_to_cover`)
const PANIC_TO_COVER_BIT: u8 = 5;
/// Bit 6: a level without cover points gets points made for it (`Rules::generated_cover`)
const GENERATED_COVER_BIT: u8 = 6;
/// Bit 7: the team sees as the original's operatives do (`Rules::operative_sight`)
const OPERATIVE_SIGHT_BIT: u8 = 7;
/// Bit 7: the rooms drawing, collision and a team's search start from are the floor's and the
/// rooms around the feet together (`Rules::room_starts`), from version 43
const ROOM_STARTS_BIT: u8 = 0;
const ROOM_STARTS_FROM: u8 = 43;

/// Whether a live game starts its rooms from the floor's and the rooms around the feet together
/// (`Rules::room_starts`): on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_room_starts(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "room_starts")
}

/// `Rules::stair_floor_fix` has no bit: a file of version 50 or later has it with `room_starts`,
/// whose floors under the feet it corrects, an earlier one never
const STAIR_FLOOR_FIX_FROM: u8 = 50;

/// Whether a live game stands bodies only on the floors the level lists for each room
/// (`Rules::stair_floor_fix`): with `room_starts`
pub fn live_stair_floor_fix(rules_off: &[String]) -> bool {
    live_room_starts(rules_off)
}

/// The bits of the stand-in rules' byte a file of `version` (42 or later) may set: any other is
/// refused
fn stand_in_bits_known(version: u8) -> u8 {
    debug_assert!(version >= STAND_INS_FROM);
    1 << HEAR_THROUGH_WALLS_BIT | 1 << WALK_TO_ANY_SOUND_BIT | 1 << ROOM_CENTRE_PATROL_BIT | 1 << BORED_BODY_NOTICE_BIT
        | 1 << PANIC_TO_COVER_BIT | 1 << GENERATED_COVER_BIT | 1 << OPERATIVE_SIGHT_BIT
        | if version >= ROOM_STARTS_FROM { 1 << ROOM_STARTS_BIT } else { 0 }
}

/// The header's last byte, from version 31, holds the rules after the plan rules' byte was full.
/// Bit 0 is `Rules::heard_look`, bit 1 `Rules::spaced_starts` (from version 32). A rule added later
/// takes the next bit and the next version.
const HEARD_LOOK_BIT: u8 = 0;
const HEARD_LOOK_FROM: u8 = 31;
/// Bit 1 keeps `Rules::spaced_starts`, from version 32
const SPACED_STARTS_BIT: u8 = 1;
const SPACED_STARTS_FROM: u8 = 32;
/// Bit 3 keeps `Rules::scaled_starts`, from version 34 (bit 2 is left to version 33)
const SCALED_STARTS_BIT: u8 = 3;
const SCALED_STARTS_FROM: u8 = 34;

/// Bit 4 keeps `Rules::steady_follow`, from version 35 (bits 2 and 3 are the rules of 33 and 34)
const STEADY_FOLLOW_BIT: u8 = 4;
const STEADY_FOLLOW_FROM: u8 = 35;

/// Bit 5 keeps `Rules::smooth_turns`, from version 37
const SMOOTH_TURNS_BIT: u8 = 5;
const SMOOTH_TURNS_FROM: u8 = 37;

/// Bit 6 keeps `Rules::insertion_facing`, from version 39
const INSERTION_FACING_BIT: u8 = 6;
const INSERTION_FACING_FROM: u8 = 39;

/// Whether a live game's hunt terrorists face away from the insertion zone
/// (`Rules::insertion_facing`): on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_insertion_facing(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "insertion_facing")
}

/// Bit 7 keeps `Rules::zone_box`, from version 41
const ZONE_BOX_BIT: u8 = 7;
const ZONE_BOX_FROM: u8 = 41;

/// Whether a live game's hunt terrorists keep out of the insertion zones' boxes (`Rules::zone_box`):
/// on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_zone_box(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "zone_box")
}

/// Bit 2 keeps `Rules::rooms_fully_seen`, from version 40 (versions 33, 36 and 38 were never written).
/// `Rules::walk_by_route` has no bit: a file of version 40 or later with `smooth_turns` has it.
const ROOMS_FULLY_SEEN_BIT: u8 = 2;
const ROOMS_FULLY_SEEN_FROM: u8 = 40;
const WALK_BY_ROUTE_FROM: u8 = 40;

/// `Rules::search_mend` and `Rules::safe_put_back` have no bit: a file of version 44 or later has the
/// first with `rooms_fully_seen` and the second with `steady_follow`, an earlier one neither
const SEARCH_MEND_FROM: u8 = 44;

/// `Rules::node_height_starts` has no bit: a file of version 46 or later has it with `room_starts`, an
/// earlier one not
const NODE_HEIGHT_FROM: u8 = 46;

/// Whether a live game stands a hunt's terrorists at the height of the walking-graph point they
/// start on (`Rules::node_height_starts`): with `room_starts`, whose starts it mends, unless a test
/// card turns it off by name (`rules_off`)
pub fn live_node_height_starts(rules_off: &[String]) -> bool {
    live_room_starts(rules_off) && !rules_off.iter().any(|r| r == "node_height_starts")
}

/// `Rules::contact_return_fire` has no bit: a file of version 47 or later has it with `team_search`,
/// an earlier one never
const CONTACT_RETURN_FIRE_FROM: u8 = 47;

/// Whether a live game's searching team answers fire from a shooter it does not see, as a team on
/// no order does (`Rules::contact_return_fire`): with `team_search`, whose search it mends
pub fn live_contact_return_fire(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "team_search")
}

/// `Rules::original_slopes` has no bit: a file of version 48 or later has it, an earlier one not
const ORIGINAL_SLOPES_FROM: u8 = 48;

/// Whether a live game sorts floors and walls by the original's slope rule (`Rules::original_slopes`):
/// always, for a recording has it by its version alone and so could not keep it off
pub fn live_original_slopes() -> bool {
    true
}

/// Whether a live game's search walks its rooms again on a revisit and picks the cheapest walk
/// (`Rules::search_mend`): with `rooms_fully_seen`, whose search it mends
pub fn live_search_mend(rules_off: &[String]) -> bool {
    live_rooms_fully_seen(rules_off)
}

/// `Rules::ordered_search` has no bit: a file of version 49 or later has it with `search_mend`, an
/// earlier one never
const ORDERED_SEARCH_FROM: u8 = 49;

/// Whether a live game's search sweeps its rooms in a fixed order, a floor at a time
/// (`Rules::ordered_search`): with `search_mend`, whose search it orders
pub fn live_ordered_search(rules_off: &[String]) -> bool {
    live_search_mend(rules_off)
}

/// Whether a live game puts a stuck teammate back only a short hop away, where the player sees
/// neither the place it leaves nor the one it comes to (`Rules::safe_put_back`): with `steady_follow`,
/// the teammates' following it mends
pub fn live_safe_put_back(rules_off: &[String]) -> bool {
    live_steady_follow(rules_off)
}

/// `Rules::ledge_climb` has no bit: a file of version 52 or later has it, an earlier one not
const LEDGE_CLIMB_FROM: u8 = 52;

/// Whether a live game's use key climbs onto a ledge as the original's does (`Rules::ledge_climb`):
/// always, for a recording has it by its version alone and so could not keep it off
pub fn live_ledge_climb() -> bool {
    true
}

/// `Rules::lost_target` has no bit: a file of version 51 or later has it, an earlier one not
const LOST_TARGET_FROM: u8 = 51;

/// `Rules::stun_reaction` has no bit: a file of version 53 or later has it, an earlier one not
const STUN_REACTION_FROM: u8 = 53;

/// `Rules::leader_carries` has no bit: a file of version 54 or later has it, an earlier one not
const LEADER_CARRIES_FROM: u8 = 54;

/// `Rules::original_flash` has no bit: a file of version 56 or later has it, an earlier one not
const ORIGINAL_FLASH_FROM: u8 = 56;

/// Bit 1 of the byte that keeps `Rules::ladder_run` (bit 0) is `Rules::hostage_flash`, from version 57;
/// a file of an earlier version may not set it
const HOSTAGE_FLASH_BIT: u8 = 1;
const HOSTAGE_FLASH_FROM: u8 = 57;

/// Bit 2 of the same byte is `Rules::effective_flashes`, from version 69; a file of an earlier version
/// may not set it
const EFFECTIVE_FLASHES_BIT: u8 = 2;
const EFFECTIVE_FLASHES_FROM: u8 = 69;

/// `Rules::ledge_measure` has no bit: a file of version 58 or later has it, an earlier one not
const LEDGE_MEASURE_FROM: u8 = 58;

/// Whether a live game measures a ledge as the original does (`Rules::ledge_measure`): always, for
/// a recording has it by its version alone and so could not keep it off
pub fn live_ledge_measure() -> bool {
    true
}

/// Whether a live game's flashbangs reach people as the original's do (`Rules::original_flash`):
/// always, for a recording has it by its version alone and so could not keep it off
pub fn live_original_flash() -> bool {
    true
}

/// Whether a live game's team goes on with its step when its leader falls, as the original's does
/// (`Rules::leader_carries`): always, for a recording has it by its version alone and so could not keep it off
pub fn live_leader_carries() -> bool {
    true
}

/// Whether a live game's terrorists stun and escape grenades as the original's do
/// (`Rules::stun_reaction`): always, for a recording has it by its version alone and so could not keep it off
pub fn live_stun_reaction() -> bool {
    true
}

/// `Rules::fall_floor_room` has no bit: a file of version 59 or later has it, an earlier one not
const FALL_FLOOR_ROOM_FROM: u8 = 59;

/// Whether a live game's fallen bodies read their floor among their own room's sections as the
/// original's do (`Rules::fall_floor_room`): always, for a recording has it by its version alone
pub fn live_fall_floor_room() -> bool {
    true
}

/// `Rules::falls_keep_storey` has no bit: a file of version 165 or later has it, an earlier one not
const FALLS_KEEP_STOREY_FROM: u8 = 165;

/// Whether a live game's bodies fall on the storey they stood on (`Rules::falls_keep_storey`): always, for a recording has it by
/// its version alone
pub fn live_falls_keep_storey() -> bool {
    true
}

/// `Rules::men_by_floor` has no bit: a file of version 168 or later has it, an earlier one not
const MEN_BY_FLOOR_FROM: u8 = 168;

/// Whether a live game's blasts look for a man by the floor he stands on (`Rules::men_by_floor`): always, for a recording has it
/// by its version alone
pub fn live_men_by_floor() -> bool {
    true
}

/// `Rules::mission_plates` has no bit: a file of version 174 or later has it, an earlier one not
const MISSION_PLATES_FROM: u8 = 174;

/// Whether a live game has the mission's plates (`Rules::mission_plates`): always, for a recording has it by its version alone
pub fn live_mission_plates() -> bool {
    true
}

/// `Rules::plate_sets_off` has no bit: a file of version 175 or later has it, an earlier one not
const PLATE_SETS_OFF_FROM: u8 = 175;

/// Whether a live game's plates set off what they name (`Rules::plate_sets_off`): always, for a recording has it by its
/// version alone
pub fn live_plate_sets_off() -> bool {
    true
}

/// `Rules::mission_sounds` has no bit: a file of version 176 or later has it, an earlier one not
const MISSION_SOUNDS_FROM: u8 = 176;

/// Whether a live game has the mission's placed sounds (`Rules::mission_sounds`): always, for a recording has it by its
/// version alone
pub fn live_mission_sounds() -> bool {
    true
}

/// `Rules::fall_pace` has no bit: a file of version 60 or later has it, an earlier one not
const FALL_PACE_FROM: u8 = 60;

/// `Rules::door_sounds` has no bit: a file of version 62 or later has it, an earlier one not
const DOOR_SOUNDS_FROM: u8 = 62;

/// `Rules::adoors_open` has no bit: a file of version 63 or later has it, an earlier one not
const ADOORS_OPEN_FROM: u8 = 63;

/// `Rules::glass_bounce` has no bit: a file of version 64 or later has it, an earlier one not
const GLASS_BOUNCE_FROM: u8 = 64;

/// `Rules::pane_blasts` has no bit: a file of version 67 or later has it, an earlier one not
const PANE_BLASTS_FROM: u8 = 67;

/// Whether a live game's blasts do to panes what their kind of glass says (`Rules::pane_blasts`):
/// always, for a recording has it by its version alone
pub fn live_pane_blasts() -> bool {
    true
}

/// `Rules::eye_rooms` has no bit: a file of version 69 or later has it, an earlier one not
const EYE_ROOMS_FROM: u8 = 69;

/// `Rules::locked_doors` has no bit: a file of version 70 or later has it, an earlier one not
const LOCKED_DOORS_FROM: u8 = 70;

/// Reserved for the single-room shot start rule (version 71)
const SHOT_ONE_ROOM_RESERVED: u8 = 71;

/// `Rules::mission_objects` has no bit: a file of version 72 or later has it, an earlier one not
const MISSION_OBJECTS_FROM: u8 = 72;

/// `Rules::weapon_zooms` has no bit: a file of version 73 or later has it, an earlier one not
const WEAPON_ZOOMS_FROM: u8 = 73;

/// `Rules::shot_one_room` has no bit: a file of version 74 or later has it, an earlier one not
const SHOT_ONE_ROOM_FROM: u8 = 74;

/// Whether a live game starts every shot in a single room (`Rules::shot_one_room`): always, for
/// a recording has it by its version alone
pub fn live_shot_one_room() -> bool {
    true
}

/// `Rules::zoom_steps` has no bit: a file of version 75 or later has it, an earlier one not
const ZOOM_STEPS_FROM: u8 = 75;

/// Whether a live game has the one-step zoom in and out (`Rules::zoom_steps`): always, for a
/// recording has it by its version alone
pub fn live_zoom_steps() -> bool {
    true
}

/// `Rules::auto_doors` has no bit: a file of version 76 or later has it, an earlier one not
const AUTO_DOORS_FROM: u8 = 76;

/// Whether a live game runs automatic doors and MAP touchplates (`Rules::auto_doors`): always,
/// for a recording has it by its version alone
pub fn live_auto_doors() -> bool {
    true
}

/// `Rules::floor_bound` has no bit: a file of version 77 or later has it, an earlier one not
const FLOOR_BOUND_FROM: u8 = 77;

/// `Rules::hostage_leaf_wait` has no bit: a file of version 78 or later has it, an earlier one not
const HOSTAGE_LEAF_WAIT_FROM: u8 = 78;

/// Whether a live game has a walking hostage wait for an automatic door's leaf that is still
/// opening (`Rules::hostage_leaf_wait`): always, for a recording has it by its version alone
pub fn live_hostage_leaf_wait() -> bool {
    true
}

/// Whether a live game keeps a body on the floor it stands on (`Rules::floor_bound`): always, for a
/// recording has it by its version alone
pub fn live_floor_bound() -> bool {
    true
}

/// `Rules::floor_stand_safe` has no bit: a file of version 84 or later has it, an earlier one not
const FLOOR_STAND_SAFE_FROM: u8 = 84;

/// Whether a live game refuses to save a void `last_stand` and clears `last_stand` on observer
/// return (`Rules::floor_stand_safe`): always, for a recording has it by its version alone
pub fn live_floor_stand_safe() -> bool {
    true
}

/// `Rules::hostage_follow` has no bit: a file of version 85 or later has it, an earlier one not
const HOSTAGE_FOLLOW_FROM: u8 = 85;

/// Whether a live game has hostages follow, get up and be taken along as the rules of this version say
/// (`Rules::hostage_follow`): always, for a recording has it by its version alone
pub fn live_hostage_follow() -> bool {
    true
}

/// `Rules::track_loops` has no bit: a file of version 86 or later has it, an earlier one not
const TRACK_LOOPS_FROM: u8 = 86;

/// `Rules::plan_steps` has no bit: a file of version 88 or later has it, an earlier one not
const PLAN_STEPS_FROM: u8 = 88;

/// `Rules::animated_doors` has no bit: a file of version 87 or later has it, an earlier one not
const ANIMATED_DOORS_FROM: u8 = 87;

/// Whether a live game moves the doors and objects of the animation types
/// (`Rules::animated_doors`): always, for a recording has it by its version alone
pub fn live_animated_doors() -> bool {
    true
}

/// `Rules::plan_steps_more` has no bit: a file of version 89 or later has it, an earlier one not
const PLAN_STEPS_MORE_FROM: u8 = 89;

/// Whether a live game has a terrorist's plan run its `RadioCheckIn`, `EscortHostage`, `SetBreachingCharge` and
/// `Surrender` steps (`Rules::plan_steps_more`): always, for a recording has it by its version alone
pub fn live_plan_steps_more() -> bool {
    true
}

/// `Rules::escort_sight` has no bit: a file of version 91 or later has it, an earlier one not
pub const ESCORT_SIGHT_FROM: u8 = 91;

/// Whether the rules of recording version `version` have the escort-sight rule (a scene recording's, by its own)
pub fn escort_sight_in(version: u8) -> bool {
    version >= ESCORT_SIGHT_FROM
}

/// Whether a live game has a hostage join any operative of an Escort team it sees (`Rules::escort_sight`):
/// always, for a recording has it by its version alone
pub fn live_escort_sight() -> bool {
    true
}

/// `Rules::team_zones` has no bit: a file of version 92 or later has it, an earlier one not
pub const TEAM_ZONES_FROM: u8 = 92;

/// Whether the rules of recording version `version` have the team-zone rule (a scene recording's, by its own)
pub fn team_zones_in(version: u8) -> bool {
    version >= TEAM_ZONES_FROM
}

/// Whether a live game has a terrorist team with no zones count every room as its zone, and only its
/// brain react in Investigate (`Rules::team_zones`): always, for a recording has it by its version alone
pub fn live_team_zones() -> bool {
    true
}

/// `Rules::no_surrender` has no bit: a file of version 93 or later has it, an earlier one not
pub const NO_SURRENDER_FROM: u8 = 93;

/// Whether the rules of recording version `version` keep terrorists from giving up of their own accord (a scene recording's, by its own)
pub fn no_surrender_in(version: u8) -> bool {
    version >= NO_SURRENDER_FROM
}

/// Whether a live game keeps terrorists from giving up of their own accord (`Rules::no_surrender`):
/// only with the rule for hostages and giving up off (`live_hostage_surrender`)
pub fn live_no_surrender(rules_off: &[String]) -> bool {
    !live_hostage_surrender(rules_off)
}

/// Whether a live game has a hostage with nobody left to follow going back to his own team and to cover (`Rules::hostage_returns`)
pub fn live_hostage_returns(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && live_hostage_fright(rules_off) && !rules_off.iter().any(|r| r == "hostage_returns")
}

/// Whether a live game plays motions, and moves men by them, at the original's clock (`Rules::motion_clock`)
pub fn live_motion_clock(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "motion_clock")
}

/// Whether a live game has a man get on and off a ladder as the original does (`Rules::ladder_motions`)
pub fn live_ladder_motions(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "ladder_motions")
}

/// Whether a live game has a team keeping the pace of its slowest man (`Rules::team_pace`)
pub fn live_team_pace(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "team_pace")
}

/// Whether a live game's terrorists share out the men they see as the original's do (`Rules::shared_targets`): with the
/// area floors' rule, as its bit is in the flags
pub fn live_shared_targets(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "shared_targets")
}

/// Whether a live game's AI holds a full auto gun down as the original's does (`Rules::held_auto`)
pub fn live_held_auto(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "held_auto")
}

/// Whether a live game's AI fights on the move as the original's does (`Rules::fight_on_the_move`)
pub fn live_fight_on_the_move(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "fight_on_the_move")
}

/// Whether a live game's terrorists hit each other with their bullets (`Rules::terrorist_crossfire`)
pub fn live_terrorist_crossfire(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "terrorist_crossfire")
}

/// Whether a live game's men see nobody their own bullet would not reach (`Rules::viewer_ray`)
pub fn live_viewer_ray(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "viewer_ray")
}

/// Whether a live game plays a terrorist team following its leader (`Rules::team_follow`)
pub fn live_team_follow(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "team_follow")
}

/// Whether a live game plays a terrorist's post (`Rules::terrorist_posts`)
pub fn live_terrorist_posts(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "terrorist_posts")
}

/// Whether a live game's hand frags reach as real ones do under modern handling (`Rules::real_frags`)
pub fn live_real_frags(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "real_frags")
}

/// Whether a live game's shut doors stand against hand frags under modern handling (`Rules::frag_doors`): with the
/// real frags only
pub fn live_frag_doors(rules_off: &[String]) -> bool {
    live_real_frags(rules_off) && !rules_off.iter().any(|r| r == "frag_doors")
}

/// Whether a live game's hand frags kill near and throw fragments farther under modern handling
/// (`Rules::frag_fragments`): with the real frags only
pub fn live_frag_fragments(rules_off: &[String]) -> bool {
    live_real_frags(rules_off) && !rules_off.iter().any(|r| r == "frag_fragments")
}

/// Whether a live game's quiet rifle rounds hit as the loud ones under modern handling (`Rules::quiet_rifles`)
pub fn live_quiet_rifles(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "quiet_rifles")
}

/// Whether a live game's spread goes by the way a man moves as the original's does (`Rules::spread_by_gait`)
pub fn live_spread_by_gait(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "spread_by_gait")
}

/// Whether a live game has hostages engaged on sight and terrorists giving up as the original's do
/// (`Rules::hostage_surrender`): with the area floors' rule, as its bit is in the flags, and the hostage rule
pub fn live_hostage_surrender(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && live_hostage_enemy(rules_off) && !rules_off.iter().any(|r| r == "hostage_surrender")
}

/// `Rules::body_rooms` has no bit: a file of version 94 or later has it, an earlier one not
pub const BODY_ROOMS_FROM: u8 = 94;

/// Whether the rules of recording version `version` walk every terrorist and hostage against the walls of its own rooms (a scene recording's, by its own)
pub fn body_rooms_in(version: u8) -> bool {
    version >= BODY_ROOMS_FROM
}

/// Whether a live game walks every terrorist and hostage against the walls of its own rooms
/// (`Rules::body_rooms`): always, for a recording has it by its version alone
pub fn live_body_rooms() -> bool {
    true
}

/// `Rules::closed_head_aim` has no bit: a file of version 95 or later has it, an earlier one not
pub const CLOSED_HEAD_AIM_FROM: u8 = 95;

/// Whether the rules of recording version `version` have a terrorist aim at the head only once its spread has closed (a scene recording's, by its own)
pub fn closed_head_aim_in(version: u8) -> bool {
    version >= CLOSED_HEAD_AIM_FROM
}

/// Whether a live game has a terrorist aim at the head only once its spread has closed
/// (`Rules::closed_head_aim`): always, for a recording has it by its version alone
pub fn live_closed_head_aim() -> bool {
    true
}

/// `Rules::hunt_roe` has no bit: a file of version 96 or later has it, an earlier one not
pub const HUNT_ROE_FROM: u8 = 96;

/// Whether the rules of recording version `version` give a hunt's terrorists their teams' drawn rules of engagement (a
/// scene recording's, by its own)
pub fn hunt_roe_in(version: u8) -> bool {
    version >= HUNT_ROE_FROM
}

/// Whether a live game's hunt terrorists run their teams' drawn rules of engagement (`Rules::hunt_roe`): on, unless a
/// test card turns the rule off by name (`rules_off`). Only with the closed head aim (`live_closed_head_aim`): a file has
/// these two rules by its version alone, so one with the hunt's rule and without the head aim could not be kept
/// (see `Rules::storable`)
pub fn live_hunt_roe(rules_off: &[String]) -> bool {
    live_closed_head_aim() && !rules_off.iter().any(|r| r == "hunt_roe")
}

/// `Rules::hostage_enemy` has no bit: a file of version 97 or later has it, an earlier one not
pub const HOSTAGE_ENEMY_FROM: u8 = 97;

/// Whether the rules of recording version `version` have a terrorist fire on a hostage only as the is-enemy test allows (a
/// scene recording's, by its own)
pub fn hostage_enemy_in(version: u8) -> bool {
    version >= HOSTAGE_ENEMY_FROM
}

/// Whether a live game's terrorists fire on a hostage only as the is-enemy test allows (`Rules::hostage_enemy`): with
/// the hunt's drawn rules of engagement (`live_hunt_roe`) only, for a file has these rules by its version alone, so one
/// with this rule and without the earlier one could not be kept (see `Rules::storable`)
pub fn live_hostage_enemy(rules_off: &[String]) -> bool {
    live_hunt_roe(rules_off)
}

/// `Rules::hunt_holds` has no bit: a file of version 98 or later has it, an earlier one not
pub const HUNT_HOLDS_FROM: u8 = 98;

/// Whether the rules of recording version `version` run a terrorist's SearchAndDestroy step as the original's (a scene
/// recording's, by its own)
pub fn hunt_holds_in(version: u8) -> bool {
    version >= HUNT_HOLDS_FROM
}

/// Whether a live game runs a terrorist's SearchAndDestroy step as the original's (`Rules::hunt_holds`): with the hostage
/// rule (`live_hostage_enemy`) only, for a file has these rules by its version alone, so one with this rule and without
/// the earlier one could not be kept (see `Rules::storable`)
pub fn live_hunt_holds(rules_off: &[String]) -> bool {
    live_hostage_enemy(rules_off)
}

/// `Rules::advance_retarget` has no bit: a file of version 99 or later has it, an earlier one not
pub const ADVANCE_RETARGET_FROM: u8 = 99;

/// Whether the rules of recording version `version` have a terrorist react to what it remembers as the original's (a
/// scene recording's, by its own)
pub fn advance_retarget_in(version: u8) -> bool {
    version >= ADVANCE_RETARGET_FROM
}

/// Whether a live game has a terrorist react to what it remembers as the original's (`Rules::advance_retarget`): with the
/// hunt step's rule (`live_hunt_holds`) only, for a file has these rules by its version alone, so one with this rule and
/// without the earlier one could not be kept (see `Rules::storable`)
pub fn live_advance_retarget(rules_off: &[String]) -> bool {
    live_hunt_holds(rules_off)
}

/// `Rules::radio_lines` has no bit: a file of version 100 or later has it, an earlier one not
pub const RADIO_LINES_FROM: u8 = 100;

/// Whether the rules of recording version `version` have a RadioCheckIn and its answers say their radio lines (a scene
/// recording's, by its own)
pub fn radio_lines_in(version: u8) -> bool {
    version >= RADIO_LINES_FROM
}

/// Whether a live game has a RadioCheckIn and its answers say their radio lines and wait for them (`Rules::radio_lines`):
/// with the remembered-threat rule (`live_advance_retarget`) only, for a file has these rules by its version alone, so one with this
/// rule and without the earlier one could not be kept (see `Rules::storable`)
pub fn live_radio_lines(rules_off: &[String]) -> bool {
    live_advance_retarget(rules_off)
}

/// `Rules::grenade_location` has no bit: a file of version 101 or later has it, an earlier one not
pub const GRENADE_LOCATION_FROM: u8 = 101;

/// Whether the rules of recording version `version` run a terrorist's GrenadeLocation step as the original's (a scene
/// recording's, by its own)
pub fn grenade_location_in(version: u8) -> bool {
    version >= GRENADE_LOCATION_FROM
}

/// Whether a live game runs a terrorist's GrenadeLocation step as the original's (`Rules::grenade_location`): with the
/// radio's lines (`live_radio_lines`) only, for a file has these rules by its version alone, so one with this rule and
/// without the earlier one could not be kept (see `Rules::storable`)
pub fn live_grenade_location(rules_off: &[String]) -> bool {
    live_radio_lines(rules_off)
}

/// `Rules::walk_sweep` has no bit: a file of version 102 or later has it, an earlier one not
pub const WALK_SWEEP_FROM: u8 = 102;

/// Whether the rules of recording version `version` run the walk sweep by its floors two units along the walk (a scene
/// recording's, by its own)
pub fn walk_sweep_in(version: u8) -> bool {
    version >= WALK_SWEEP_FROM
}

/// Whether a live game runs the walk sweep by its floors two units along the walk (`Rules::walk_sweep`)
/// with the GrenadeLocation rule (`live_grenade_location`) only, for a file has these rules by its version alone, so one
/// with this rule and without the earlier one could not be kept (see `Rules::storable`)
pub fn live_walk_sweep(rules_off: &[String]) -> bool {
    live_grenade_location(rules_off)
}

/// `Rules::area_floors` has no bit: a file of version 103 or later has it, an earlier one not. It follows the walk sweep's
/// rule of version 102
pub const AREA_FLOORS_FROM: u8 = 103;

/// Whether the rules of recording version `version` have a walking terrorist or hostage stand on its `.sht` area's floors
/// and a stuck hostage ask for a new way at once (a scene recording's, by its own)
pub fn area_floors_in(version: u8) -> bool {
    version >= AREA_FLOORS_FROM
}

/// Whether a live game has a walking terrorist or hostage stand on its `.sht` area's floors and a stuck hostage ask for a new
/// way at once (`Rules::area_floors`): with the walk sweep's rule (`live_walk_sweep`) only, for a file has these rules by its
/// version alone, so one with this rule and without the earlier one could not be kept (see `Rules::storable`)
pub fn live_area_floors(rules_off: &[String]) -> bool {
    live_walk_sweep(rules_off)
}

/// The first version whose header holds the rule flags (`RuleFlags`): a file before it reads as flags 0
pub const RULE_FLAGS_FROM: u8 = 104;

/// The first version whose header keeps the rule flags in eight bytes; a file from 104 to the one before has four
pub const WIDE_FLAGS_FROM: u8 = 123;

/// The first version whose header keeps a second word of eight bytes of rule flags after the first, for bits from 64 on
pub const TWO_WORDS_FROM: u8 = 169;

/// The first version whose files may hold the bit of the shut doors against hand frags (`RuleFlags::FRAG_DOORS`)
pub const FRAG_DOORS_FROM: u8 = 177;

/// The first version whose files may hold the bit of the ladder motions (`RuleFlags::LADDER_MOTIONS`)
pub const LADDER_MOTIONS_FROM: u8 = 169;

/// The first version whose files may hold the bit of the original's motion clock (`RuleFlags::MOTION_CLOCK`)
pub const MOTION_CLOCK_FROM: u8 = 178;

/// The first version whose files may hold the sight rule's bit (`RuleFlags::BULLET_SIGHT`)
pub const BULLET_SIGHT_FROM: u8 = 105;

/// The first version whose files may hold the open leaves' bit (`RuleFlags::OPEN_LEAVES`)
pub const OPEN_LEAVES_FROM: u8 = 106;

/// The first version whose files may hold the door damage's bits (`RuleFlags::DOOR_DESTROYED`)
pub const DOOR_DESTROYED_FROM: u8 = 107;

/// The first version whose files may hold the blasts and throws bit (`RuleFlags::BLAST_RULES`)
pub const BLAST_RULES_FROM: u8 = 108;

/// The first version whose files may hold the bit of what breaks a vehicle (`RuleFlags::VEHICLE_DAMAGE`)
pub const VEHICLE_DAMAGE_FROM: u8 = 115;

/// The first version whose files may hold the bit of the climb before a far door (`RuleFlags::CLIMB_FIRST`)
pub const CLIMB_FIRST_FROM: u8 = 116;
/// The first version whose files may hold the bit of the charges set and fired as the original's (`RuleFlags::CHARGE_RULES`)
pub const CHARGE_RULES_FROM: u8 = 117;
/// The first version whose files may hold the bit of the followers' floors (`RuleFlags::FOLLOW_FLOOR`)
pub const FOLLOW_FLOOR_FROM: u8 = 119;
/// The first version whose files may hold the bit of the things that break (`RuleFlags::OBJECTS_BREAK`)
pub const OBJECTS_BREAK_FROM: u8 = 120;

/// The first version whose files may hold the bit of the load that slows (`RuleFlags::LOAD_PACE`)
pub const LOAD_PACE_FROM: u8 = 122;

/// The first version whose files may hold the bit of the kit's rounds (`RuleFlags::CHOSEN_AMMO`)
pub const CHOSEN_AMMO_FROM: u8 = 124;

/// The first version whose files may hold the bit of the start in file (`RuleFlags::FILE_STARTS`)
pub const FILE_STARTS_FROM: u8 = 125;
/// The first version whose files may hold the bit of the falling objects (`RuleFlags::OBJECTS_FALL`)
pub const OBJECTS_FALL_FROM: u8 = 126;
/// The first version whose files may hold the bit of the hunt's fire teams (`RuleFlags::HUNT_TEAMS`)
pub const HUNT_TEAMS_FROM: u8 = 127;

/// The first version whose files may hold the bit of the footsteps no terrorist hears (`RuleFlags::FOOTSTEPS_UNHEARD`)
pub const FOOTSTEPS_UNHEARD_FROM: u8 = 128;

/// The first version whose files may hold the bit of a hostage's fright at shots (`RuleFlags::HOSTAGE_FRIGHT`)
pub const HOSTAGE_FRIGHT_FROM: u8 = 130;
/// The first version whose files may hold the bit of a bullet's stun (`RuleFlags::BULLET_STUN`)
pub const BULLET_STUN_FROM: u8 = 131;
/// The first version whose files may hold the bit of a hostage that backs out of where it is stuck (`RuleFlags::HOSTAGE_BACKS_OUT`)
pub const HOSTAGE_BACKS_OUT_FROM: u8 = 132;
/// The first version whose files may hold the bit of a climb that walls stop from their front side (`RuleFlags::CLIMB_FRONT`)
pub const CLIMB_FRONT_FROM: u8 = 136;
/// The first version whose files may hold the bit of the original's rules for hostages under fire and for a terrorist giving up (`RuleFlags::HOSTAGE_SURRENDER`)
pub const HOSTAGE_SURRENDER_FROM: u8 = 139;
/// The first version whose files may hold the bit of a terrorist team sharing out the men it sees (`RuleFlags::SHARED_TARGETS`)
pub const SHARED_TARGETS_FROM: u8 = 142;
/// The first version whose files may hold the bit of a man seen by whatever part of him shows (`RuleFlags::SHOWN_PARTS`)
pub const SHOWN_PARTS_FROM: u8 = 140;
/// The idle life of the original's men (`Rules::idle_life`)
pub const IDLE_LIFE_FROM: u8 = 143;
/// The first version whose files may hold the bit and the numbers of the terrorists by difficulty (`RuleFlags::ELITE_BALANCE`)
pub const ELITE_BALANCE_FROM: u8 = 145;
/// The first version whose files may hold the bit of the double doors and the leaf a man holds (`RuleFlags::DOUBLE_DOORS`)
pub const DOUBLE_DOORS_FROM: u8 = 137;
/// The first version whose files may hold the bit of a full auto gun held down by the AI (`RuleFlags::HELD_AUTO`)
pub const HELD_AUTO_FROM: u8 = 146;
/// The first version whose files may hold the bit of the AI's fighting on the move (`RuleFlags::FIGHT_ON_THE_MOVE`)
pub const FIGHT_ON_THE_MOVE_FROM: u8 = 148;
/// The first version whose files may hold the bit of terrorists' bullets hitting terrorists (`RuleFlags::TERRORIST_CROSSFIRE`)
pub const TERRORIST_CROSSFIRE_FROM: u8 = 155;
/// The first version whose files may hold the bit of the quiet rifle rounds hitting as the loud ones (`RuleFlags::QUIET_RIFLES`)
pub const QUIET_RIFLES_FROM: u8 = 156;
/// The first version whose files may hold the bit of leaves as concealment (`RuleFlags::LEAF_CONCEALMENT`)
pub const LEAF_CONCEALMENT_FROM: u8 = 157;
/// The first version whose files may hold the bit of a terrorist's post (`RuleFlags::TERRORIST_POSTS`)
pub const TERRORIST_POSTS_FROM: u8 = 159;
/// The first version whose files may hold the bit of a terrorist team following its leader (`RuleFlags::TEAM_FOLLOW`)
pub const TEAM_FOLLOW_FROM: u8 = 158;
/// The first version whose files may hold the bit of the spread by the way a man moves (`RuleFlags::SPREAD_BY_GAIT`)
pub const SPREAD_BY_GAIT_FROM: u8 = 147;
/// The first version whose files may hold the bit of a hostage with nobody left to follow going back to his own team and to cover (`RuleFlags::HOSTAGE_RETURNS`)
pub const HOSTAGE_RETURNS_FROM: u8 = 160;
/// The first version whose files may hold the bit of a team keeping the pace of its slowest man (`RuleFlags::TEAM_PACE`)
pub const TEAM_PACE_FROM: u8 = 161;
/// The first version whose files may hold the bit of the hand frags reaching as real ones do (`RuleFlags::REAL_FRAGS`)
pub const REAL_FRAGS_FROM: u8 = 162;
/// The first version whose files may hold the bit of a hand frag's fragments (`RuleFlags::FRAG_FRAGMENTS`)
pub const FRAG_FRAGMENTS_FROM: u8 = 181;
/// The first version whose files may hold the bit of a man walking out of a squeeze (`RuleFlags::SQUEEZE_OUT`)
pub const SQUEEZE_OUT_FROM: u8 = 163;
/// The first version whose files may hold the bit of a man's sight stopping where his bullet stops (`RuleFlags::VIEWER_RAY`)
pub const VIEWER_RAY_FROM: u8 = 164;
/// The first version whose files may hold the bit of living men kept clear of the walls (`RuleFlags::BODY_CLEARANCE`)
pub const BODY_CLEARANCE_FROM: u8 = 166;
/// The first version whose files may hold the bit of the falls that hurt (`RuleFlags::FALLS_HURT`)
pub const FALLS_HURT_FROM: u8 = 179;
/// The first version whose files may hold the bit of the last rules of the stock AI (`RuleFlags::STOCK_AI_REST`)
pub const STOCK_AI_REST_FROM: u8 = 180;
/// The first version whose files may hold the bit of the mission's time limits (`RuleFlags::TIMED_GOALS`)
pub const TIMED_GOALS_FROM: u8 = 186;
/// The first version whose files may hold the bit of a mission decided by its conditions' results (`RuleFlags::MISSION_VERDICTS`)
pub const MISSION_VERDICTS_FROM: u8 = 187;

/// The first version whose files may hold the bit of the bloom of a sprint alone (`RuleFlags::BLOOM_ON_SPRINT`)
pub const BLOOM_ON_SPRINT_FROM: u8 = 189;
/// The first version whose files may hold the bit of a terrorist's legs' table (`RuleFlags::TERRORIST_LEGS`)
pub const TERRORIST_LEGS_FROM: u8 = 190;
/// The first version whose files may hold the bit of a hostage going by the ledge strips (`RuleFlags::HOSTAGE_STRIP_WAYS`)
pub const HOSTAGE_STRIP_WAYS_FROM: u8 = 191;
/// The first version whose files may hold the bit of what a blast does to a man's senses (`RuleFlags::BLAST_SENSES`)
pub const BLAST_SENSES_FROM: u8 = 192;
/// The first version whose files may hold the bit of a door waiting for the man's hand (`RuleFlags::OPERATING_DOOR`)
pub const OPERATING_DOOR_FROM: u8 = 197;
/// The first version whose files may hold the bit of the lost enemy and the zones (`RuleFlags::LOST_ENEMY_ZONES`)
pub const LOST_ENEMY_ZONES_FROM: u8 = 193;
/// The first version whose files may hold the bit of the terrorists' climbs (`RuleFlags::TERRORIST_CLIMB`)
pub const TERRORIST_CLIMB_FROM: u8 = 194;
/// The first version whose files may hold the bit of `RuleFlags::FOLLOWERS_RUN`
pub const FOLLOWERS_RUN_FROM: u8 = 195;
/// The first version whose files may hold the bit of `RuleFlags::OWN_STATS`
pub const OWN_STATS_FROM: u8 = 198;
/// The first version whose files may hold the bit of `RuleFlags::TRIGGER_RULES`
pub const TRIGGER_RULES_FROM: u8 = 199;
/// The first version whose files may hold the bit of `RuleFlags::THROW_MOTION`
pub const THROW_MOTION_FROM: u8 = 201;
/// The first version whose files may hold the bit of `RuleFlags::PACE_RULES`
pub const PACE_RULES_FROM: u8 = 202;
/// The first version whose files may hold the bit of `RuleFlags::THROUGH_PEOPLE`
pub const THROUGH_PEOPLE_FROM: u8 = 203;
/// The first version whose files may hold the bit of `RuleFlags::HANDS_BUSY`
pub const HANDS_BUSY_FROM: u8 = 204;
/// The first version whose files may hold the bit of `RuleFlags::YIELD_LEGS`
pub const YIELD_LEGS_FROM: u8 = 206;
/// The first version whose files may hold the bit of `RuleFlags::OBJECTIVE_OBJECTS`
pub const OBJECTIVE_OBJECTS_FROM: u8 = 209;
/// The first version whose files may hold the bit of `RuleFlags::OBJECT_LINKS`
pub const OBJECT_LINKS_FROM: u8 = 211;
/// The first version whose files may hold the bit of `RuleFlags::PEEK_RULES`
pub const PEEK_RULES_FROM: u8 = 213;
/// The first version whose files may hold the bit of `RuleFlags::RAIL_GAPS`
pub const RAIL_GAPS_FROM: u8 = 214;
/// The first version whose files may hold the bit of `RuleFlags::GESTURE_ARMS`
pub const GESTURE_ARMS_FROM: u8 = 215;
/// The first version whose files may hold the bit of `RuleFlags::RELOAD_RULES`
pub const RELOAD_RULES_FROM: u8 = 200;
/// The first version whose files may hold the bit of `RuleFlags::ESCORT_FOLLOW`
pub const ESCORT_FOLLOW_FROM: u8 = 196;
/// The first version whose files may hold the bit of `RuleFlags::HOSTAGES_HOLD_BACK`
pub const HOSTAGES_HOLD_BACK_FROM: u8 = 196;
/// The first version whose files may hold the bit of the small sounds (`RuleFlags::SMALL_SOUNDS`)
pub const SMALL_SOUNDS_FROM: u8 = 188;

/// The first version whose files may hold the bit of a round stopped only by the rooms it flies through (`RuleFlags::ROUND_ROOMS`)
pub const ROUND_ROOMS_FROM: u8 = 183;
/// The first version whose files may hold the bit of the modern spread that goes by a man's speed (`RuleFlags::BLOOM_BY_SPEED`)
pub const BLOOM_BY_SPEED_FROM: u8 = 184;

/// The first version whose files may hold the bit of the hidden hunt starts (`RuleFlags::HUNT_HIDDEN`)
pub const HUNT_HIDDEN_FROM: u8 = 182;

/// The first version whose files may hold the bit of the small rules of the AI and the voices (`RuleFlags::STOCK_AI_LEFTOVERS`)
pub const STOCK_AI_LEFTOVERS_FROM: u8 = 129;

/// The first version whose files may hold the bit of the deaths (`RuleFlags::RAINBOW_DEATHS`)
pub const RAINBOW_DEATHS_FROM: u8 = 109;

/// The first version whose files may hold the bit of the link with no floor (`RuleFlags::LINK_FLOOR`)
pub const LINK_FLOOR_FROM: u8 = 110;

/// The first version whose files may hold the bit of the hostages' ladders (`RuleFlags::HOSTAGE_LADDERS`)
pub const HOSTAGE_LADDERS_FROM: u8 = 112;

/// The first version whose files may hold the bit of play going on after the end (`RuleFlags::PLAY_ON`)
pub const PLAY_ON_FROM: u8 = 114;

/// The first version whose files may hold the bit of the mission vehicles (`RuleFlags::VEHICLES`)
pub const VEHICLES_FROM: u8 = 113;

/// The rules a file keeps one bit each, in one `u64` of its header (owner 2026-12-20): a later rule takes the next bit,
/// not a new version. A bit this build does not know is refused when the file is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuleFlags(u128);

impl RuleFlags {
    /// Men's bodies block each other and a junior steps aside (`Rules::human_collision`)
    pub const HUMAN_COLLISION: u128 = 1 << 0;
    /// The fire mode (`Rules::fire_select`): the safety, the key's busy states, the option's start mode on
    /// every gun, the AI's presses and the kept mode of a man taken over
    pub const FIRE_SELECTION: u128 = 1 << 1;
    /// Gun handling that holds for every man alike (`Rules::gun_handling`): a pad's aim assist is part of the recorded input
    /// and belongs to the man the player plays, an Elite man's shots obey the friendly fire setting, a gun swap starts the
    /// incoming gun's spread afresh, and the scope steps are part of the recorded input
    pub const GUN_HANDLING: u128 = 1 << 3;
    /// Every bit this build knows; the next rules take the bits after
    /// Terrorists walk at the pace of the motion they play (`Rules::terrorist_pace`)
    pub const TERRORIST_PACE: u128 = 1 << 2;
    /// A round fired on Single opens the spread by less under modern handling (`Rules::tap_growth`)
    pub const TAP_GROWTH: u128 = 1 << 4;
    /// A bot's sight stops where a bullet does (`Rules::bullet_sight`)
    pub const BULLET_SIGHT: u128 = 1 << 5;
    /// An open door's leaf stops no body (`Rules::open_leaves`)
    pub const OPEN_LEAVES: u128 = 1 << 6;
    /// A door whose record's axis points down swings the other way (`Rules::swing_axis`)
    pub const SWING_AXIS: u128 = 1 << 8;
    /// The level's wall strips stop a walking man, not its rooms' faces (`Rules::wall_strips`)
    pub const WALL_STRIPS: u128 = 1 << 9;
    /// Everyone's eyes are at the original's heights (`Rules::eye_heights`)
    pub const EYE_HEIGHTS: u128 = 1 << 13;
    /// How far each sound carries, and what bullets and blasts do, come from every `soundvol.txt`, `gfcm.txt` and
    /// `ecm.txt` of the search path (`Rules::sound_layers`)
    pub const SOUND_LAYERS: u128 = 1 << 14;
    /// The aim opens wide while a scope moves, a gun is changed or reloaded (`Rules::aim_reopens`)
    pub const AIM_REOPENS: u128 = 1 << 15;
    /// The round that breaks a pane goes on to whoever is behind it (`Rules::shot_through_glass`)
    pub const SHOT_THROUGH_GLASS: u128 = 1 << 16;
    /// A door takes damage (`Rules::door_destroyed`)
    pub const DOOR_DESTROYED: u128 = 1 << 7;
    /// The destroyed door's pieces are counted at DETAIL LEVEL low, or high (`Rules::debris_detail`); neither: medium
    pub const DEBRIS_LOW: u128 = 1 << 10;
    pub const DEBRIS_HIGH: u128 = 1 << 11;
    /// Blasts and throws as the original has them (`Rules::blast_rules`)
    pub const BLAST_RULES: u128 = 1 << 12;
    /// A grenade launcher fires rounds that fly and burst (`Rules::launched_rounds`)
    pub const LAUNCHED_ROUNDS: u128 = 1 << 18;
    /// The setting `doors_stop_blasts` (`Rules::doors_stop_blasts`)
    pub const DOORS_STOP_BLASTS: u128 = 1 << 19;
    /// Bit 17: the dead fall, and are taken over after, as the original's do (`Rules::rainbow_deaths`)
    pub const RAINBOW_DEATHS: u128 = 1 << 17;
    /// Bit 20: the use key meets a mission object by its own shape (`Rules::object_shapes`)
    pub const OBJECT_SHAPES: u128 = 1 << 20;
    /// Bit 21: a link to an area with no floor under the mover is not taken (`Rules::link_floor`)
    pub const LINK_FLOOR: u128 = 1 << 21;
    /// Bit 23: a following hostage's way goes over ladders (`Rules::hostage_ladders`)
    pub const HOSTAGE_LADDERS: u128 = 1 << 23;
    /// Bit 22: a mission's vehicles are in play (`Rules::vehicles`)
    pub const VEHICLES: u128 = 1 << 22;
    /// Bit 25: a mission vehicle can be broken (`Rules::vehicle_damage`)
    pub const VEHICLE_DAMAGE: u128 = 1 << 25;
    /// Bit 26: a climb goes before a door out of the original's reach (`Rules::climb_first`)
    pub const CLIMB_FIRST: u128 = 1 << 26;
    /// Bit 27: charges and mines are set and fired as the original's (`Rules::charge_rules`)
    pub const CHARGE_RULES: u128 = 1 << 27;
    /// Bit 28: devices put down break when shot or blown up (`Rules::objects_break`)
    pub const OBJECTS_BREAK: u128 = 1 << 28;
    /// Bit 30: the level's objects with records are in play (`Rules::map_objects`)
    pub const MAP_OBJECTS: u128 = 1 << 30;
    /// Bit 29: a follower keeps to the floors on its way to its man (`Rules::follow_floor`)
    pub const FOLLOW_FLOOR: u128 = 1 << 29;
    /// Bit 31: what a man carries slows him (`Rules::load_pace`)
    pub const LOAD_PACE: u128 = 1 << 31;
    /// A gun fires the round its kit names (`Rules::chosen_ammo`)
    pub const CHOSEN_AMMO: u128 = 1 << 32;
    /// A mission's teams start in file (`Rules::file_starts`)
    pub const FILE_STARTS: u128 = 1 << 33;
    /// What stands on a destroyed object comes down (`Rules::objects_fall`)
    pub const OBJECTS_FALL: u128 = 1 << 34;
    /// Bit 36: the terrorists do not hear footsteps (`Rules::footsteps_heard` off). Set when the rule is off, so that
    /// every file without it, of whatever version, plays with the steps heard.
    pub const FOOTSTEPS_UNHEARD: u128 = 1 << 36;
    /// A hunt's terrorists start in fire teams (`Rules::hunt_teams`)
    pub const HUNT_TEAMS: u128 = 1 << 35;
    /// The top bit, not a rule: the man played started the mission tired (`Rules::tired`), by `STOCK_AI_LEFTOVERS`
    pub const TIRED: u128 = 1 << 63;
    /// Bit 37: the small rules of the AI and the voices (`Rules::stock_ai_leftovers`)
    pub const STOCK_AI_LEFTOVERS: u128 = 1 << 37;
    /// Bit 38: a hostage takes fright at shots (`Rules::hostage_fright`)
    pub const HOSTAGE_FRIGHT: u128 = 1 << 38;
    /// Bit 39: a bullet stuns, and a stunned man is held (`Rules::bullet_stun`)
    pub const BULLET_STUN: u128 = 1 << 39;
    /// Bit 40: a hostage stuck on the same way twice backs out of the spot (`Rules::hostage_backs_out`)
    pub const HOSTAGE_BACKS_OUT: u128 = 1 << 40;
    /// Bit 45: with the elite team, a man is seen by whatever part of him shows (`Rules::shown_parts`)
    pub const SHOWN_PARTS: u128 = 1 << 45;
    /// Bit 48: the idle life of the original's men (`Rules::idle_life`)
    pub const IDLE_LIFE: u128 = 1 << 48;
    /// Bit 50: the terrorists' numbers by difficulty under the elite team (`Rules::elite_balance`)
    pub const ELITE_BALANCE: u128 = 1 << 50;
    /// Bit 44: a wall stops a ledge climb from its front side alone (`Rules::climb_front`)
    pub const CLIMB_FRONT: u128 = 1 << 44;
    /// Bit 43: the original's rules for hostages under fire and for a terrorist giving up (`Rules::hostage_surrender`)
    pub const HOSTAGE_SURRENDER: u128 = 1 << 43;
    /// Bit 47: a terrorist team sharing out the men it sees (`Rules::shared_targets`)
    pub const SHARED_TARGETS: u128 = 1 << 47;
    /// Bit 41: one use works both leaves, and a man in the way holds a swinging leaf (`Rules::double_doors`)
    pub const DOUBLE_DOORS: u128 = 1 << 41;
    /// Bit 51: a full auto gun held down by the AI (`Rules::held_auto`)
    pub const HELD_AUTO: u128 = 1 << 51;
    /// Bit 53: the AI fights on the move (`Rules::fight_on_the_move`)
    pub const FIGHT_ON_THE_MOVE: u128 = 1 << 53;
    /// Bit 42: a man between two walls closer together than his body walks out (`Rules::squeeze_out`)
    pub const SQUEEZE_OUT: u128 = 1 << 42;
    /// Bit 60: terrorists' bullets hit terrorists (`Rules::terrorist_crossfire`)
    pub const TERRORIST_CROSSFIRE: u128 = 1 << 60;
    /// Bit 64: under modern handling a shut metal door stops a hand frag's blast and a wooden one weakens it (`Rules::frag_doors`)
    pub const FRAG_DOORS: u128 = 1 << 64;
    /// Bit 68: under modern handling a hand frag kills near and throws fragments farther (`Rules::frag_fragments`)
    pub const FRAG_FRAGMENTS: u128 = 1 << 68;
    /// Bit 58: under modern handling a hand frag reaches as a real one does (`Rules::real_frags`)
    pub const REAL_FRAGS: u128 = 1 << 58;
    /// Bit 61: under modern handling the quiet rifle rounds hit as the loud ones (`Rules::quiet_rifles`)
    pub const QUIET_RIFLES: u128 = 1 << 61;
    /// Bit 59: nobody is seen whom the viewer's own bullet would not reach (`Rules::viewer_ray`)
    pub const VIEWER_RAY: u128 = 1 << 59;
    /// Bit 46: the setting `leaf_concealment` (`Rules::leaf_concealment`)
    pub const LEAF_CONCEALMENT: u128 = 1 << 46;
    /// Bit 54: a hostage with nobody left to follow going back to his own team and to cover (`Rules::hostage_returns`)
    pub const HOSTAGE_RETURNS: u128 = 1 << 54;
    /// Bit 49: getting on and off a ladder as the original does (`Rules::ladder_motions`)
    pub const LADDER_MOTIONS: u128 = 1 << 49;
    /// Bit 65: motions at the original's clock (`Rules::motion_clock`)
    pub const MOTION_CLOCK: u128 = 1 << 65;
    /// Bit 57: a team keeping the pace of its slowest man (`Rules::team_pace`)
    pub const TEAM_PACE: u128 = 1 << 57;
    /// Bit 62: the setting `body_clearance` (`Rules::body_clearance`)
    pub const BODY_CLEARANCE: u128 = 1 << 62;
    /// Bit 52: the spread by the way a man moves (`Rules::spread_by_gait`)
    pub const SPREAD_BY_GAIT: u128 = 1 << 52;
    /// Bit 66: a fall from high takes its man into the air and hurts him as he lands (`Rules::falls_hurt`)
    pub const FALLS_HURT: u128 = 1 << 66;
    /// Bit 67: the last rules of the original's AI (`Rules::stock_ai_rest`)
    pub const STOCK_AI_REST: u128 = 1 << 67;
    /// Bit 69: a hunt's fire teams take the hidden points first (`Rules::hunt_hidden`)
    pub const HUNT_HIDDEN: u128 = 1 << 69;
    /// Bit 73: a mission's time limits are kept (`Rules::timed_goals`)
    pub const TIMED_GOALS: u128 = 1 << 73;
    /// Bit 74: a mission is won and lost by its conditions' results (`Rules::mission_verdicts`)
    pub const MISSION_VERDICTS: u128 = 1 << 74;
    /// Bit 76: under the spread by speed only a sprint blooms (`Rules::bloom_on_sprint`)
    pub const BLOOM_ON_SPRINT: u128 = 1 << 76;
    /// Bit 77: a terrorist's legs and pace go by his gait, leg wounds and panic (`Rules::terrorist_legs`)
    pub const TERRORIST_LEGS: u128 = 1 << 77;
    /// Bit 78: a hostage goes and climbs by the level's ledge strips (`Rules::hostage_strip_ways`)
    pub const HOSTAGE_STRIP_WAYS: u128 = 1 << 78;
    /// Bit 79: what a blast does to a man's senses (`Rules::blast_senses`)
    pub const BLAST_SENSES: u128 = 1 << 79;
    /// Bit 80: what a terrorist does when his enemy is gone, his team's zone triggers and an area patrol's stops
    /// (`Rules::lost_enemy_zones`). Bits 78 and 79 are not in this build.
    pub const LOST_ENEMY_ZONES: u128 = 1 << 80;
    /// (`Rules::terrorist_climb`)
    pub const TERRORIST_CLIMB: u128 = 1 << 81;
    /// Bit 82: a man behind a man who runs runs too (`Rules::followers_run`)
    pub const FOLLOWERS_RUN: u128 = 1 << 82;
    /// Bit 86: a man goes by his own actor file's numbers (`Rules::own_stats`)
    pub const OWN_STATS: u128 = 1 << 86;
    /// Bit 87: the trigger's pulls, bursts and single shots as the gun files are played (`Rules::trigger_rules`)
    pub const TRIGGER_RULES: u128 = 1 << 87;
    /// Bit 88: reloads and changes of what is held by their motions, single shells and magazines (`Rules::reload_rules`)
    pub const RELOAD_RULES: u128 = 1 << 88;
    /// Bit 92: a busy man takes no ladder, climb or door, and on them, in the air or at work begins no reload or change (`Rules::hands_busy`)
    pub const HANDS_BUSY: u128 = 1 << 92;
    /// Bit 94: the legs and the arms of a man stepping aside, of a walker who fires and of a walking hostage
    /// (`Rules::yield_legs`)
    pub const YIELD_LEGS: u128 = 1 << 94;
    /// Bit 93: a mission object does the same whoever works it, and rings its linked sounds (`Rules::object_links`)
    pub const OBJECT_LINKS: u128 = 1 << 93;
    /// Bit 96: the objectives' objects are destroyed, and the fuel's explosion goes by the model
    /// (`Rules::objective_objects`)
    pub const OBJECTIVE_OBJECTS: u128 = 1 << 96;
    /// Bit 97: a man peeks by the original's keys, rate and way back (`Rules::peek_rules`)
    pub const PEEK_RULES: u128 = 1 << 97;
    /// Bit 98: rounds and eyes go through the gaps of every railing and barbed wire (`Rules::rail_gaps`)
    pub const RAIL_GAPS: u128 = 1 << 98;
    /// Bit 99: a man who aims keeps his gun up through a gesture (`Rules::gesture_arms`)
    pub const GESTURE_ARMS: u128 = 1 << 99;
    /// Bit 90: a scope, water and a climb take the run or the speed away (`Rules::pace_rules`)
    pub const PACE_RULES: u128 = 1 << 90;
    /// Bit 91: a round goes on through a man, turns after what it goes through, and a man falling still stops it (`Rules::through_people`)
    pub const THROUGH_PEOPLE: u128 = 1 << 91;
    /// Bit 89: a throw lasts by its motion, and the grenade leaves at that motion's release frame (`Rules::throw_motion`)
    pub const THROW_MOTION: u128 = 1 << 89;
    /// Bit 83: a hostage follows the man in front by the follow step's own rules (`Rules::escort_follow`)
    pub const ESCORT_FOLLOW: u128 = 1 << 83;
    /// Bit 85: a hostage who has closed up stays until the man is 225 off, moving or not (`Rules::hostages_hold_back`)
    pub const HOSTAGES_HOLD_BACK: u128 = 1 << 85;
    /// Bit 84: a use of a door waits for the motion of the man's arm (`Rules::operating_door`).
    pub const OPERATING_DOOR: u128 = 1 << 84;
    /// Bit 75: the small sounds (`Rules::small_sounds`)
    pub const SMALL_SOUNDS: u128 = 1 << 75;
    /// Bit 70: a round is stopped by the faces of the rooms it flies through alone (`Rules::round_rooms`)
    pub const ROUND_ROOMS: u128 = 1 << 70;
    /// Bit 71: the modern handling's spread goes by a man's speed (`Rules::bloom_by_speed`)
    pub const BLOOM_BY_SPEED: u128 = 1 << 71;
    /// Bit 24: the setting `unlimited_practice` (`Rules::play_on`)
    pub const PLAY_ON: u128 = 1 << 24;
    /// Bit 55: a terrorist team following its leader (`Rules::team_follow`)
    pub const TEAM_FOLLOW: u128 = 1 << 55;
    /// Bit 56: a terrorist's post (`Rules::terrorist_posts`)
    pub const TERRORIST_POSTS: u128 = 1 << 56;
    const KNOWN: u128 = Self::GESTURE_ARMS | Self::RAIL_GAPS | Self::PEEK_RULES | Self::OBJECT_LINKS | Self::OBJECTIVE_OBJECTS | Self::YIELD_LEGS | Self::HANDS_BUSY | Self::THROUGH_PEOPLE | Self::PACE_RULES | Self::THROW_MOTION | Self::RELOAD_RULES | Self::TRIGGER_RULES | Self::OWN_STATS | Self::HOSTAGES_HOLD_BACK | Self::ESCORT_FOLLOW | Self::FOLLOWERS_RUN | Self::TERRORIST_CLIMB | Self::OPERATING_DOOR | Self::LOST_ENEMY_ZONES | Self::TERRORIST_LEGS | Self::HOSTAGE_STRIP_WAYS | Self::BLAST_SENSES | Self::BLOOM_ON_SPRINT | Self::MISSION_VERDICTS | Self::SMALL_SOUNDS | Self::TIMED_GOALS | Self::FRAG_FRAGMENTS | Self::FRAG_DOORS | Self::FALLS_HURT | Self::STOCK_AI_REST | Self::HUNT_HIDDEN | Self::ROUND_ROOMS | Self::BLOOM_BY_SPEED | Self::MOTION_CLOCK | Self::BODY_CLEARANCE | Self::LADDER_MOTIONS | Self::VIEWER_RAY | Self::SQUEEZE_OUT | Self::REAL_FRAGS | Self::TERRORIST_POSTS | Self::TEAM_FOLLOW | Self::TEAM_PACE | Self::HOSTAGE_RETURNS | Self::LEAF_CONCEALMENT | Self::IDLE_LIFE | Self::FIGHT_ON_THE_MOVE | Self::TERRORIST_CROSSFIRE | Self::QUIET_RIFLES | Self::SPREAD_BY_GAIT | Self::HELD_AUTO | Self::ELITE_BALANCE | Self::DOUBLE_DOORS | Self::SHARED_TARGETS | Self::HOSTAGE_SURRENDER | Self::SHOWN_PARTS | Self::CLIMB_FRONT | Self::HOSTAGE_BACKS_OUT | Self::BULLET_STUN | Self::HOSTAGE_FRIGHT | Self::TIRED | Self::STOCK_AI_LEFTOVERS | Self::FOOTSTEPS_UNHEARD | Self::HUNT_TEAMS | Self::OBJECTS_FALL | Self::FILE_STARTS | Self::CHOSEN_AMMO | Self::LOAD_PACE | Self::MAP_OBJECTS | Self::OBJECTS_BREAK | Self::FOLLOW_FLOOR | Self::CHARGE_RULES | Self::CLIMB_FIRST | Self::VEHICLE_DAMAGE | Self::PLAY_ON | Self::VEHICLES | Self::HOSTAGE_LADDERS | Self::LINK_FLOOR | Self::OBJECT_SHAPES | Self::HUMAN_COLLISION | Self::FIRE_SELECTION | Self::TERRORIST_PACE | Self::GUN_HANDLING | Self::TAP_GROWTH | Self::BULLET_SIGHT | Self::OPEN_LEAVES | Self::SWING_AXIS | Self::WALL_STRIPS | Self::EYE_HEIGHTS | Self::SOUND_LAYERS | Self::AIM_REOPENS | Self::SHOT_THROUGH_GLASS | Self::DOOR_DESTROYED | Self::DEBRIS_LOW | Self::DEBRIS_HIGH | Self::BLAST_RULES | Self::LAUNCHED_ROUNDS | Self::DOORS_STOP_BLASTS | Self::RAINBOW_DEATHS;

    /// Writes the flags to a file in the `bytes` its format has for them: sixteen (two words of eight), eight, or the
    /// four of the oldest, which has no room for a bit above 31
    pub(crate) fn put_word(w: &mut Writer, bits: u128, bytes: usize) {
        assert!(bytes == 16 || bits >> (8 * bytes) == 0, "a rule bit that {bytes} bytes of flags cannot hold");
        for k in 0..bytes / 4 {
            w.u32((bits >> (32 * k)) as u32);
        }
    }

    pub(crate) fn take_word(r: &mut Reader, bytes: usize) -> Result<u128> {
        (0..bytes / 4).try_fold(0, |bits, k| Ok(bits | u128::from(r.u32()?) << (32 * k)))
    }

    /// How many bytes of flags the header of a file of `version` ends in
    fn len_in(version: u8) -> usize {
        match version {
            TWO_WORDS_FROM.. => 16,
            WIDE_FLAGS_FROM.. => 8,
            _ => 4,
        }
    }

    /// The flags as `bits` give them; a bit this build does not know is an error
    pub fn from_bits(bits: u128) -> Result<RuleFlags> {
        ensure!(bits & !Self::KNOWN == 0, "the rule flags {bits:#x} hold a rule this build does not know (bits {:#x})", bits & !Self::KNOWN);
        Ok(RuleFlags(bits))
    }

    pub fn bits(self) -> u128 {
        self.0
    }

    pub fn has(self, bit: u128) -> bool {
        self.0 & bit != 0
    }

    /// The doors' bits: the rule's, and with it the DETAIL LEVEL where it is not medium
    fn doors(on: bool, detail: u8) -> u128 {
        match (on, detail) {
            (false, _) => 0,
            (true, 0) => Self::DOOR_DESTROYED | Self::DEBRIS_LOW,
            (true, 2) => Self::DOOR_DESTROYED | Self::DEBRIS_HIGH,
            (true, _) => Self::DOOR_DESTROYED,
        }
    }

    /// The DETAIL LEVEL the flags count a destroyed door's pieces by
    pub fn debris_detail(self) -> u8 {
        if self.has(Self::DEBRIS_LOW) { 0 } else if self.has(Self::DEBRIS_HIGH) { 2 } else { 1 }
    }

    /// The flags of the rules a game is played by
    pub fn of(rules: &Rules) -> RuleFlags {
        RuleFlags(if rules.gesture_arms { Self::GESTURE_ARMS } else { 0 } | if rules.rail_gaps { Self::RAIL_GAPS } else { 0 } | if rules.peek_rules { Self::PEEK_RULES } else { 0 } | if rules.object_links { Self::OBJECT_LINKS } else { 0 } | if rules.objective_objects { Self::OBJECTIVE_OBJECTS } else { 0 } | if rules.yield_legs { Self::YIELD_LEGS } else { 0 } | if rules.throw_motion { Self::THROW_MOTION } else { 0 } | if rules.pace_rules { Self::PACE_RULES } else { 0 } | if rules.through_people { Self::THROUGH_PEOPLE } else { 0 } | if rules.hands_busy { Self::HANDS_BUSY } else { 0 } | if rules.reload_rules { Self::RELOAD_RULES } else { 0 } | if rules.trigger_rules { Self::TRIGGER_RULES } else { 0 } | if rules.own_stats { Self::OWN_STATS } else { 0 } | if rules.hostages_hold_back { Self::HOSTAGES_HOLD_BACK } else { 0 } | if rules.escort_follow { Self::ESCORT_FOLLOW } else { 0 } | if rules.followers_run { Self::FOLLOWERS_RUN } else { 0 } | if rules.terrorist_climb { Self::TERRORIST_CLIMB } else { 0 } | if rules.operating_door { Self::OPERATING_DOOR } else { 0 } | if rules.lost_enemy_zones { Self::LOST_ENEMY_ZONES } else { 0 } | if rules.terrorist_legs { Self::TERRORIST_LEGS } else { 0 } | if rules.hostage_strip_ways { Self::HOSTAGE_STRIP_WAYS } else { 0 } | if rules.blast_senses { Self::BLAST_SENSES } else { 0 } | if rules.bloom_on_sprint { Self::BLOOM_ON_SPRINT } else { 0 } | if rules.mission_verdicts { Self::MISSION_VERDICTS } else { 0 } | if rules.small_sounds { Self::SMALL_SOUNDS } else { 0 } | if rules.timed_goals { Self::TIMED_GOALS } else { 0 } | if rules.frag_fragments { Self::FRAG_FRAGMENTS } else { 0 } | if rules.frag_doors { Self::FRAG_DOORS } else { 0 } | if rules.falls_hurt { Self::FALLS_HURT } else { 0 } | if rules.stock_ai_rest { Self::STOCK_AI_REST } else { 0 } | if rules.round_rooms { Self::ROUND_ROOMS } else { 0 } | if rules.bloom_by_speed { Self::BLOOM_BY_SPEED } else { 0 } | if rules.motion_clock { Self::MOTION_CLOCK } else { 0 } | if rules.body_clearance { Self::BODY_CLEARANCE } else { 0 } | if rules.ladder_motions { Self::LADDER_MOTIONS } else { 0 } | if rules.viewer_ray { Self::VIEWER_RAY } else { 0 } | if rules.human_collision { Self::HUMAN_COLLISION } else { 0 } | if rules.fire_select { Self::FIRE_SELECTION } else { 0 } | if rules.gun_handling { Self::GUN_HANDLING } else { 0 } | if rules.terrorist_pace { Self::TERRORIST_PACE } else { 0 } | if rules.tap_growth { Self::TAP_GROWTH } else { 0 } | if rules.bullet_sight { Self::BULLET_SIGHT } else { 0 } | if rules.open_leaves { Self::OPEN_LEAVES } else { 0 } | if rules.swing_axis { Self::SWING_AXIS } else { 0 } | if rules.wall_strips { Self::WALL_STRIPS } else { 0 } | if rules.eye_heights { Self::EYE_HEIGHTS } else { 0 } | if rules.sound_layers { Self::SOUND_LAYERS } else { 0 } | if rules.aim_reopens { Self::AIM_REOPENS } else { 0 } | if rules.shot_through_glass { Self::SHOT_THROUGH_GLASS } else { 0 } | Self::doors(rules.door_destroyed, rules.debris_detail) | if rules.blast_rules { Self::BLAST_RULES } else { 0 } | if rules.launched_rounds { Self::LAUNCHED_ROUNDS } else { 0 } | if rules.doors_stop_blasts { Self::DOORS_STOP_BLASTS } else { 0 } | if rules.rainbow_deaths { Self::RAINBOW_DEATHS } else { 0 } | if rules.object_shapes { Self::OBJECT_SHAPES } else { 0 } | if rules.link_floor { Self::LINK_FLOOR } else { 0 } | if rules.hostage_ladders { Self::HOSTAGE_LADDERS } else { 0 } | if rules.play_on { Self::PLAY_ON } else { 0 } | if rules.vehicles { Self::VEHICLES } else { 0 } | if rules.vehicle_damage { Self::VEHICLE_DAMAGE } else { 0 } | if rules.climb_first { Self::CLIMB_FIRST } else { 0 } | if rules.charge_rules { Self::CHARGE_RULES } else { 0 } | if rules.follow_floor { Self::FOLLOW_FLOOR } else { 0 } | if rules.objects_break { Self::OBJECTS_BREAK } else { 0 } | if rules.map_objects { Self::MAP_OBJECTS } else { 0 } | if rules.load_pace { Self::LOAD_PACE } else { 0 } | if rules.chosen_ammo { Self::CHOSEN_AMMO } else { 0 } | if rules.file_starts { Self::FILE_STARTS } else { 0 } | if rules.objects_fall { Self::OBJECTS_FALL } else { 0 } | if rules.hunt_teams { Self::HUNT_TEAMS } else { 0 } | if rules.hunt_hidden { Self::HUNT_HIDDEN } else { 0 } | if rules.footsteps_heard { 0 } else { Self::FOOTSTEPS_UNHEARD } | if rules.stock_ai_leftovers { Self::STOCK_AI_LEFTOVERS } else { 0 } | if rules.tired { Self::TIRED } else { 0 } | if rules.hostage_fright { Self::HOSTAGE_FRIGHT } else { 0 } | if rules.bullet_stun { Self::BULLET_STUN } else { 0 } | if rules.hostage_backs_out { Self::HOSTAGE_BACKS_OUT } else { 0 } | if rules.climb_front { Self::CLIMB_FRONT } else { 0 } | if rules.shown_parts { Self::SHOWN_PARTS } else { 0 } | if rules.idle_life { Self::IDLE_LIFE } else { 0 } | if rules.hostage_surrender { Self::HOSTAGE_SURRENDER } else { 0 } | if rules.shared_targets { Self::SHARED_TARGETS } else { 0 } | if rules.double_doors { Self::DOUBLE_DOORS } else { 0 } | if rules.elite_balance.is_some() { Self::ELITE_BALANCE } else { 0 } | if rules.held_auto { Self::HELD_AUTO } else { 0 } | if rules.fight_on_the_move { Self::FIGHT_ON_THE_MOVE } else { 0 } | if rules.spread_by_gait { Self::SPREAD_BY_GAIT } else { 0 } | if rules.terrorist_crossfire { Self::TERRORIST_CROSSFIRE } else { 0 } | if rules.squeeze_out { Self::SQUEEZE_OUT } else { 0 } | if rules.real_frags { Self::REAL_FRAGS } else { 0 } | if rules.quiet_rifles { Self::QUIET_RIFLES } else { 0 } | if rules.terrorist_posts { Self::TERRORIST_POSTS } else { 0 } | if rules.team_follow { Self::TEAM_FOLLOW } else { 0 } | if rules.leaf_concealment { Self::LEAF_CONCEALMENT } else { 0 } | if rules.team_pace { Self::TEAM_PACE } else { 0 } | if rules.hostage_returns { Self::HOSTAGE_RETURNS } else { 0 })
    }

    /// The flags of a game whose sim is `sim`
    pub fn of_sim(sim: &crate::sim::Sim) -> RuleFlags {
        RuleFlags(if sim.gesture_arms { Self::GESTURE_ARMS } else { 0 } | if sim.world.rail_gaps { Self::RAIL_GAPS } else { 0 } | if sim.peek_rules { Self::PEEK_RULES } else { 0 } | if sim.object_links { Self::OBJECT_LINKS } else { 0 } | if sim.objective_objects { Self::OBJECTIVE_OBJECTS } else { 0 } | if sim.yield_legs { Self::YIELD_LEGS } else { 0 } | if sim.throw_motion { Self::THROW_MOTION } else { 0 } | if sim.pace_rules { Self::PACE_RULES } else { 0 } | if sim.through_people { Self::THROUGH_PEOPLE } else { 0 } | if sim.hands_busy { Self::HANDS_BUSY } else { 0 } | if sim.reload_rules { Self::RELOAD_RULES } else { 0 } | if sim.trigger_rules { Self::TRIGGER_RULES } else { 0 } | if sim.own_stats { Self::OWN_STATS } else { 0 } | if sim.hostages_hold_back { Self::HOSTAGES_HOLD_BACK } else { 0 } | if sim.escort_follow { Self::ESCORT_FOLLOW } else { 0 } | if sim.followers_run { Self::FOLLOWERS_RUN } else { 0 } | if sim.terrorist_climb { Self::TERRORIST_CLIMB } else { 0 } | if sim.operating_door { Self::OPERATING_DOOR } else { 0 } | if sim.lost_enemy_zones { Self::LOST_ENEMY_ZONES } else { 0 } | if sim.terrorist_legs { Self::TERRORIST_LEGS } else { 0 } | if sim.hostage_strip_ways { Self::HOSTAGE_STRIP_WAYS } else { 0 } | if sim.blast_senses { Self::BLAST_SENSES } else { 0 } | if sim.bloom_on_sprint { Self::BLOOM_ON_SPRINT } else { 0 } | if sim.mission_verdicts { Self::MISSION_VERDICTS } else { 0 } | if sim.small_sounds { Self::SMALL_SOUNDS } else { 0 } | if sim.timed_goals { Self::TIMED_GOALS } else { 0 } | if sim.frag_fragments { Self::FRAG_FRAGMENTS } else { 0 } | if sim.frag_doors { Self::FRAG_DOORS } else { 0 } | if sim.falls_hurt { Self::FALLS_HURT } else { 0 } | if sim.stock_ai_rest { Self::STOCK_AI_REST } else { 0 } | if sim.round_rooms { Self::ROUND_ROOMS } else { 0 } | if sim.bloom_by_speed { Self::BLOOM_BY_SPEED } else { 0 } | if sim.motion_clock { Self::MOTION_CLOCK } else { 0 } | if sim.body_clearance { Self::BODY_CLEARANCE } else { 0 } | if sim.ladder_motions { Self::LADDER_MOTIONS } else { 0 } | if sim.viewer_ray { Self::VIEWER_RAY } else { 0 } | if sim.human_collision { Self::HUMAN_COLLISION } else { 0 } | if sim.fire_select { Self::FIRE_SELECTION } else { 0 } | if sim.gun_handling { Self::GUN_HANDLING } else { 0 } | if sim.terrorist_pace { Self::TERRORIST_PACE } else { 0 } | if sim.tap_growth { Self::TAP_GROWTH } else { 0 } | if sim.bullet_sight { Self::BULLET_SIGHT } else { 0 } | if sim.open_leaves { Self::OPEN_LEAVES } else { 0 } | if sim.swing_axis() { Self::SWING_AXIS } else { 0 } | if sim.wall_strips { Self::WALL_STRIPS } else { 0 } | if sim.eye_heights() { Self::EYE_HEIGHTS } else { 0 } | if sim.sound_layers() { Self::SOUND_LAYERS } else { 0 } | if sim.aim_reopens { Self::AIM_REOPENS } else { 0 } | if sim.shot_through_glass { Self::SHOT_THROUGH_GLASS } else { 0 } | Self::doors(sim.door_destroyed, crate::debris::COUNTS.iter().position(|&c| c == sim.debris_count).map_or(1, |k| k as u8)) | if sim.blast_rules { Self::BLAST_RULES } else { 0 } | if sim.launched_rounds && sim.blast_rules { Self::LAUNCHED_ROUNDS } else { 0 } | if sim.doors_stop_blasts { Self::DOORS_STOP_BLASTS } else { 0 } | if sim.rainbow_deaths { Self::RAINBOW_DEATHS } else { 0 } | if sim.object_shapes { Self::OBJECT_SHAPES } else { 0 } | if sim.link_floor { Self::LINK_FLOOR } else { 0 } | if sim.hostage_ladders { Self::HOSTAGE_LADDERS } else { 0 } | if sim.play_on { Self::PLAY_ON } else { 0 } | if sim.vehicle_rule { Self::VEHICLES } else { 0 } | if sim.vehicle_damage_rule { Self::VEHICLE_DAMAGE } else { 0 } | if sim.climb_first { Self::CLIMB_FIRST } else { 0 } | if sim.charge_rules { Self::CHARGE_RULES } else { 0 } | if sim.follow_floor { Self::FOLLOW_FLOOR } else { 0 } | if sim.objects_break { Self::OBJECTS_BREAK } else { 0 } | if sim.map_objects { Self::MAP_OBJECTS } else { 0 } | if sim.load_pace { Self::LOAD_PACE } else { 0 } | if sim.chosen_ammo { Self::CHOSEN_AMMO } else { 0 } | if sim.file_starts { Self::FILE_STARTS } else { 0 } | if sim.objects_fall { Self::OBJECTS_FALL } else { 0 } | if sim.hunt_teams { Self::HUNT_TEAMS } else { 0 } | if sim.hunt_hidden { Self::HUNT_HIDDEN } else { 0 } | if sim.footsteps_heard { 0 } else { Self::FOOTSTEPS_UNHEARD } | if sim.stock_ai_leftovers { Self::STOCK_AI_LEFTOVERS } else { 0 } | if sim.hostage_fright { Self::HOSTAGE_FRIGHT } else { 0 } | if sim.bullet_stun { Self::BULLET_STUN } else { 0 } | if sim.hostage_backs_out { Self::HOSTAGE_BACKS_OUT } else { 0 } | if sim.climb_front { Self::CLIMB_FRONT } else { 0 } | if sim.shown_parts { Self::SHOWN_PARTS } else { 0 } | if sim.idle_life { Self::IDLE_LIFE } else { 0 } | if sim.hostage_surrender { Self::HOSTAGE_SURRENDER } else { 0 } | if sim.shared_targets { Self::SHARED_TARGETS } else { 0 } | if sim.double_doors { Self::DOUBLE_DOORS } else { 0 } | if sim.elite_balance.is_some() { Self::ELITE_BALANCE } else { 0 } | if sim.held_auto { Self::HELD_AUTO } else { 0 } | if sim.fight_on_the_move { Self::FIGHT_ON_THE_MOVE } else { 0 } | if sim.spread_by_gait { Self::SPREAD_BY_GAIT } else { 0 } | if sim.terrorist_crossfire { Self::TERRORIST_CROSSFIRE } else { 0 } | if sim.squeeze_out { Self::SQUEEZE_OUT } else { 0 } | if sim.real_frags { Self::REAL_FRAGS } else { 0 } | if sim.quiet_rifles { Self::QUIET_RIFLES } else { 0 } | if sim.terrorist_posts { Self::TERRORIST_POSTS } else { 0 } | if sim.team_follow { Self::TEAM_FOLLOW } else { 0 } | if sim.leaf_concealment() { Self::LEAF_CONCEALMENT } else { 0 } | if sim.team_pace { Self::TEAM_PACE } else { 0 } | if sim.hostage_returns { Self::HOSTAGE_RETURNS } else { 0 })
    }

    /// The flags of a live game with the rules `rules_off` turned off
    pub fn live(rules_off: &[String]) -> RuleFlags {
        RuleFlags(if live_gesture_arms(rules_off) { Self::GESTURE_ARMS } else { 0 } | if live_rail_gaps(rules_off) { Self::RAIL_GAPS } else { 0 } | if live_peek_rules(rules_off) { Self::PEEK_RULES } else { 0 } | if live_object_links(rules_off) { Self::OBJECT_LINKS } else { 0 } | if live_objective_objects(rules_off) { Self::OBJECTIVE_OBJECTS } else { 0 } | if live_yield_legs(rules_off) { Self::YIELD_LEGS } else { 0 } | if live_throw_motion(rules_off) { Self::THROW_MOTION } else { 0 } | if live_pace_rules(rules_off) { Self::PACE_RULES } else { 0 } | if live_through_people(rules_off) { Self::THROUGH_PEOPLE } else { 0 } | if live_hands_busy(rules_off) { Self::HANDS_BUSY } else { 0 } | if live_reload_rules(rules_off) { Self::RELOAD_RULES } else { 0 } | if live_trigger_rules(rules_off) { Self::TRIGGER_RULES } else { 0 } | if live_own_stats(rules_off) { Self::OWN_STATS } else { 0 } | if live_hostages_hold_back(rules_off) { Self::HOSTAGES_HOLD_BACK } else { 0 } | if live_escort_follow(rules_off) { Self::ESCORT_FOLLOW } else { 0 } | if live_followers_run(rules_off) { Self::FOLLOWERS_RUN } else { 0 } | if live_terrorist_climb(rules_off) { Self::TERRORIST_CLIMB } else { 0 } | if live_operating_door(rules_off) { Self::OPERATING_DOOR } else { 0 } | if live_lost_enemy_zones(rules_off) { Self::LOST_ENEMY_ZONES } else { 0 } | if live_terrorist_legs(rules_off) { Self::TERRORIST_LEGS } else { 0 } | if live_hostage_strip_ways(rules_off) { Self::HOSTAGE_STRIP_WAYS } else { 0 } | if live_blast_senses(rules_off) { Self::BLAST_SENSES } else { 0 } | if live_bloom_on_sprint(rules_off) { Self::BLOOM_ON_SPRINT } else { 0 } | if live_mission_verdicts(rules_off) { Self::MISSION_VERDICTS } else { 0 } | if live_small_sounds(rules_off) { Self::SMALL_SOUNDS } else { 0 } | if live_timed_goals(rules_off) { Self::TIMED_GOALS } else { 0 } | if live_frag_fragments(rules_off) { Self::FRAG_FRAGMENTS } else { 0 } | if live_frag_doors(rules_off) { Self::FRAG_DOORS } else { 0 } | if live_falls_hurt(rules_off) { Self::FALLS_HURT } else { 0 } | if live_stock_ai_rest(rules_off) { Self::STOCK_AI_REST } else { 0 } | if live_round_rooms(rules_off) { Self::ROUND_ROOMS } else { 0 } | if live_bloom_by_speed(rules_off) { Self::BLOOM_BY_SPEED } else { 0 } | if live_motion_clock(rules_off) { Self::MOTION_CLOCK } else { 0 } | if live_ladder_motions(rules_off) { Self::LADDER_MOTIONS } else { 0 } | if live_viewer_ray(rules_off) { Self::VIEWER_RAY } else { 0 } | if live_human_collision(rules_off) { Self::HUMAN_COLLISION } else { 0 } | if live_fire_select(rules_off) { Self::FIRE_SELECTION } else { 0 } | if live_gun_handling(rules_off) { Self::GUN_HANDLING } else { 0 } | if live_terrorist_pace(rules_off) { Self::TERRORIST_PACE } else { 0 } | if live_tap_growth(rules_off) { Self::TAP_GROWTH } else { 0 } | if live_bullet_sight(rules_off) { Self::BULLET_SIGHT } else { 0 } | if live_open_leaves(rules_off) { Self::OPEN_LEAVES } else { 0 } | if live_swing_axis(rules_off) { Self::SWING_AXIS } else { 0 } | if live_wall_strips(rules_off) { Self::WALL_STRIPS } else { 0 } | if live_eye_heights(rules_off) { Self::EYE_HEIGHTS } else { 0 } | if live_sound_layers(rules_off) { Self::SOUND_LAYERS } else { 0 } | if live_aim_reopens(rules_off) { Self::AIM_REOPENS } else { 0 } | if live_shot_through_glass(rules_off) { Self::SHOT_THROUGH_GLASS } else { 0 } | Self::doors(live_door_destroyed(rules_off), 1) | if live_blast_rules(rules_off) { Self::BLAST_RULES } else { 0 } | if live_launched_rounds(rules_off) { Self::LAUNCHED_ROUNDS } else { 0 } | if live_rainbow_deaths(rules_off) { Self::RAINBOW_DEATHS } else { 0 } | if live_object_shapes(rules_off) { Self::OBJECT_SHAPES } else { 0 } | if live_link_floor(rules_off) { Self::LINK_FLOOR } else { 0 } | if live_hostage_ladders(rules_off) { Self::HOSTAGE_LADDERS } else { 0 } | if live_vehicles(rules_off) { Self::VEHICLES } else { 0 } | if live_vehicle_damage(rules_off) { Self::VEHICLE_DAMAGE } else { 0 } | if live_climb_first(rules_off) { Self::CLIMB_FIRST } else { 0 } | if live_charge_rules(rules_off) { Self::CHARGE_RULES } else { 0 } | if live_follow_floor(rules_off) { Self::FOLLOW_FLOOR } else { 0 } | if live_objects_break(rules_off) { Self::OBJECTS_BREAK } else { 0 } | if live_map_objects(rules_off) { Self::MAP_OBJECTS } else { 0 } | if live_load_pace(rules_off) { Self::LOAD_PACE } else { 0 } | if live_chosen_ammo(rules_off) { Self::CHOSEN_AMMO } else { 0 } | if live_file_starts(rules_off) { Self::FILE_STARTS } else { 0 } | if live_objects_fall(rules_off) { Self::OBJECTS_FALL } else { 0 } | if live_stock_ai_leftovers(rules_off) { Self::STOCK_AI_LEFTOVERS } else { 0 } | if live_hostage_fright(rules_off) { Self::HOSTAGE_FRIGHT } else { 0 } | if live_bullet_stun(rules_off) { Self::BULLET_STUN } else { 0 } | if live_hostage_backs_out(rules_off) { Self::HOSTAGE_BACKS_OUT } else { 0 } | if live_climb_front(rules_off) { Self::CLIMB_FRONT } else { 0 } | if live_shown_parts(rules_off) { Self::SHOWN_PARTS } else { 0 } | if live_idle_life(rules_off) { Self::IDLE_LIFE } else { 0 } | if live_hostage_surrender(rules_off) { Self::HOSTAGE_SURRENDER } else { 0 } | if live_shared_targets(rules_off) { Self::SHARED_TARGETS } else { 0 } | if live_double_doors(rules_off) { Self::DOUBLE_DOORS } else { 0 } | if live_held_auto(rules_off) { Self::HELD_AUTO } else { 0 } | if live_fight_on_the_move(rules_off) { Self::FIGHT_ON_THE_MOVE } else { 0 } | if live_spread_by_gait(rules_off) { Self::SPREAD_BY_GAIT } else { 0 } | if live_terrorist_crossfire(rules_off) { Self::TERRORIST_CROSSFIRE } else { 0 } | if live_squeeze_out(rules_off) { Self::SQUEEZE_OUT } else { 0 } | if live_real_frags(rules_off) { Self::REAL_FRAGS } else { 0 } | if live_quiet_rifles(rules_off) { Self::QUIET_RIFLES } else { 0 } | if live_terrorist_posts(rules_off) { Self::TERRORIST_POSTS } else { 0 } | if live_team_follow(rules_off) { Self::TEAM_FOLLOW } else { 0 } | if live_hostage_returns(rules_off) { Self::HOSTAGE_RETURNS } else { 0 } | if live_team_pace(rules_off) { Self::TEAM_PACE } else { 0 })
    }
}

/// Whether a live game has the gun handling that holds for every man alike (`Rules::gun_handling`): with the area floors'
/// rule (`live_area_floors`) only, for a file has its flags with version 104 and these rules by that version
pub fn live_gun_handling(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game has men pass each other as the original's do (`Rules::human_collision`): with the area floors'
/// rule (`live_area_floors`) only, for a file has these rules by its version alone, so one with this rule and without
/// the earlier one could not be kept (see `Rules::storable`)
pub fn live_human_collision(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game has the fire mode as the original has it (`Rules::fire_select`): with the area floors' rule
/// (`live_area_floors`) only, so that a file with this rule and without the earlier one could not be kept (see
/// `Rules::storable`)
pub fn live_fire_select(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game has terrorists walk at the pace of the motion they play (`Rules::terrorist_pace`): with the area
/// floors' rule (`live_area_floors`) only, so that a file with this rule and without the earlier one could not be kept (see
/// `Rules::storable`)
pub fn live_terrorist_pace(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game has a single round open the spread by less under modern handling (`Rules::tap_growth`): with the area
/// floors' rule (`live_area_floors`) only, so that a file with this rule and without the earlier one could not be kept (see
/// `Rules::storable`)
pub fn live_tap_growth(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game has a bot's sight stop where a bullet does (`Rules::bullet_sight`): with the area floors' rule
/// (`live_area_floors`) only, so that a file with this rule and without the earlier one could not be kept (see
/// `Rules::storable`)
pub fn live_bullet_sight(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game's open door leaves stop no body (`Rules::open_leaves`): with the area floors' rule
/// (`live_area_floors`) only, as `live_bullet_sight`
pub fn live_open_leaves(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game's doors swing about the axis their record names (`Rules::swing_axis`): as `live_open_leaves`
pub fn live_swing_axis(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game's walking men are stopped by the level's wall strips (`Rules::wall_strips`): as `live_open_leaves`
pub fn live_wall_strips(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game has a man walk out of a squeeze (`Rules::squeeze_out`): where the level's wall strips are in force
pub fn live_squeeze_out(rules_off: &[String]) -> bool {
    live_wall_strips(rules_off) && !rules_off.iter().any(|r| r == "squeeze_out")
}

/// Whether a live game puts everyone's eyes at the original's heights (`Rules::eye_heights`): as `live_open_leaves`
pub fn live_eye_heights(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game takes how far each sound carries from every `soundvol.txt` (`Rules::sound_layers`): as `live_open_leaves`
pub fn live_sound_layers(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether in a live game the aim opens wide while a scope moves, a gun is changed or reloaded (`Rules::aim_reopens`): as `live_open_leaves`
pub fn live_aim_reopens(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether in a live game the round that breaks a pane goes on to whoever is behind it (`Rules::shot_through_glass`): as `live_open_leaves`
pub fn live_shot_through_glass(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game's doors take damage (`Rules::door_destroyed`): with the area floors' rule (`live_area_floors`)
/// only, as `live_bullet_sight`
pub fn live_door_destroyed(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game's blasts and throws follow the original's (`Rules::blast_rules`): with the area floors' rule
/// (`live_area_floors`) only, as `live_door_destroyed`
pub fn live_blast_rules(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game's grenade launchers fire rounds (`Rules::launched_rounds`): with the blasts and throws' rule only,
/// for a round flies as a thrown grenade does
pub fn live_launched_rounds(rules_off: &[String]) -> bool {
    live_blast_rules(rules_off)
}

/// Whether the dead fall, and are taken over and watched after, as the original's in games made now (`Rules::rainbow_deaths`):
/// with the area floors' rule, as `live_bullet_sight`
pub fn live_rainbow_deaths(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game has a walker keep its area under a link to an area with no floor there (`Rules::link_floor`): with
/// the area floors' rule (`live_area_floors`) only, as `live_object_shapes`
pub fn live_link_floor(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a following hostage goes over ladders in games made now (`Rules::hostage_ladders`): where the level's wall strips
/// are in force (`live_wall_strips`) and ledges are climbed, for the hostages' way is the grid that climbs them
pub fn live_hostage_ladders(rules_off: &[String]) -> bool {
    live_wall_strips(rules_off) && live_ledge_climb()
}

/// Whether a live game puts a mission's vehicles into play (`Rules::vehicles`): with the area floors'
/// rule (`live_area_floors`) only, as `live_link_floor`
pub fn live_vehicles(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "vehicles")
}

/// Whether a vehicle of a live game can be broken (`Rules::vehicle_damage`): with the vehicles' rule only
pub fn live_vehicle_damage(rules_off: &[String]) -> bool {
    live_vehicles(rules_off) && !rules_off.iter().any(|r| r == "vehicle_damage")
}

/// Whether devices break when shot or blown up in games made now (`Rules::objects_break`): with the area floors'
/// rule, as `live_bullet_sight`
pub fn live_objects_break(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "objects_break")
}

/// Whether the level's objects with records are in play in games made now (`Rules::map_objects`): with the area floors'
pub fn live_map_objects(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "map_objects")
}

/// Whether charges are set and fired as the original's in games made now (`Rules::charge_rules`): with the area floors'
/// rule, as `live_bullet_sight`
pub fn live_charge_rules(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "charge_rules")
}

/// Whether a follower keeps to the floors on its way to its man in games made now (`Rules::follow_floor`): with the area
/// floors' rule, as `live_bullet_sight`
pub fn live_follow_floor(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "follow_floor")
}

/// Whether games made now have the small rules of the original's AI and voices (`Rules::stock_ai_leftovers`): with the area
/// floors' rule, as their bit is in the rule flags
pub fn live_stock_ai_leftovers(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "stock_ai_leftovers")
}

/// Whether a hostage stuck on the same way twice backs out of the spot in games made now (`Rules::hostage_backs_out`): with the
/// area floors' rule, which finds it stuck
pub fn live_hostage_backs_out(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "hostage_backs_out")
}

/// Whether a wall stops a ledge climb from its front side alone in games made now (`Rules::climb_front`): with the area
/// floors' rule, as its bit is in the flags
pub fn live_climb_front(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "climb_front")
}

/// Whether a live game's men have the original's idle life (`Rules::idle_life`)
pub fn live_idle_life(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "idle_life")
}

/// Whether, in games made now with the elite team, a man is seen by whatever part of him shows (`Rules::shown_parts`):
/// with the area floors' rule, as its bit is in the rule flags
pub fn live_shown_parts(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "shown_parts")
}

/// Whether, in games made now with the elite team and the setting `elite_balance`, the terrorists go by the difficulty's
/// numbers (`Rules::elite_balance`): off when a test card turns it off by name
pub fn live_elite_balance(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "elite_balance")
}

/// Whether one use works both leaves and a man holds a swinging leaf in games made now (`Rules::double_doors`)
pub fn live_double_doors(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "double_doors")
}

/// Whether a fall from high hurts in games made now (`Rules::falls_hurt`): with the area floors' rule, as its bit is in
/// the rule flags
pub fn live_falls_hurt(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "falls_hurt")
}

/// Whether games made now have the last rules of the original's AI (`Rules::stock_ai_rest`): with the area floors' rule,
/// as their bit is in the rule flags
pub fn live_stock_ai_rest(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "stock_ai_rest")
}

/// Whether games made now stop a round, and the look that goes by it, at the faces of the rooms it flies through alone
/// (`Rules::round_rooms`): with the area floors' rule, as their bit is in the rule flags
pub fn live_round_rooms(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "round_rooms")
}

/// Whether games made now decide a mission by its conditions' results (`Rules::mission_verdicts`): with the area floors'
/// rule, as their bit is in the rule flags
pub fn live_mission_verdicts(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "mission_verdicts")
}

/// Whether games made now have `Rules::throw_motion`: with the floors, unless ruled out
pub fn live_throw_motion(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "throw_motion")
}

/// Whether games made now have `Rules::pace_rules`: with the floors, unless ruled out
pub fn live_pace_rules(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "pace_rules")
}

/// Whether games made now have `Rules::through_people`: with the floors, unless ruled out
pub fn live_through_people(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "through_people")
}

/// Whether games made now have `Rules::object_links`: with the floors, unless ruled out
pub fn live_object_links(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "object_links")
}

/// Whether games made now have `Rules::peek_rules`: with the floors, unless ruled out
pub fn live_peek_rules(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "peek_rules")
}

/// Whether games made now have `Rules::gesture_arms`: with the floors, unless ruled out
pub fn live_gesture_arms(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "gesture_arms")
}

/// Whether games made now have `Rules::rail_gaps`: with the floors, unless ruled out
pub fn live_rail_gaps(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "rail_gaps")
}

/// Whether games made now have `Rules::objective_objects`: with the devices that break, unless ruled out
pub fn live_objective_objects(rules_off: &[String]) -> bool {
    live_objects_break(rules_off) && !rules_off.iter().any(|r| r == "objective_objects")
}

/// Whether games made now have `Rules::yield_legs`: with the floors, unless ruled out
pub fn live_yield_legs(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "yield_legs")
}

/// Whether games made now have `Rules::hands_busy`: with the floors, unless ruled out
pub fn live_hands_busy(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "hands_busy")
}

/// Whether games made now have `Rules::reload_rules`: with the floors, unless ruled out
pub fn live_reload_rules(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "reload_rules")
}

/// Whether games made now have `Rules::trigger_rules`: with the floors, unless ruled out
pub fn live_trigger_rules(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "trigger_rules")
}

/// Whether games made now have `Rules::own_stats`: with the floors, unless ruled out
pub fn live_own_stats(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "own_stats")
}

/// Whether games made now have `Rules::followers_run`: with the floors, unless ruled out
pub fn live_followers_run(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "followers_run")
}

/// Whether games made now have `Rules::escort_follow`: with the floors, unless ruled out
pub fn live_escort_follow(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "escort_follow")
}

/// Whether games made now have `Rules::hostages_hold_back`: with the floors, unless ruled out
pub fn live_hostages_hold_back(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "hostages_hold_back")
}

/// Whether games made now have terrorists climb (`Rules::terrorist_climb`): with what a hostage's climb needs, unless
/// ruled out
pub fn live_terrorist_climb(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && live_wall_strips(rules_off) && !rules_off.iter().any(|r| r == "terrorist_climb")
}

/// Whether games made now have a door wait for the man's hand (`Rules::operating_door`): with the floors, unless
/// ruled out
pub fn live_operating_door(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "operating_door")
}

/// Whether games made now have the lost enemy and the zones (`Rules::lost_enemy_zones`): with the floors, unless ruled out
pub fn live_lost_enemy_zones(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "lost_enemy_zones")
}

/// Whether games made now have a terrorist's legs by the table (`Rules::terrorist_legs`): with their pace, unless ruled out
pub fn live_terrorist_legs(rules_off: &[String]) -> bool {
    live_terrorist_pace(rules_off) && !rules_off.iter().any(|r| r == "terrorist_legs")
}

/// Whether games made now have a hostage go by the ledge strips (`Rules::hostage_strip_ways`)
pub fn live_hostage_strip_ways(rules_off: &[String]) -> bool {
    live_wall_strips(rules_off) && !rules_off.iter().any(|r| r == "hostage_strip_ways")
}

/// Whether games made now have a blast stun, blind and ring by its own rules (`Rules::blast_senses`), unless ruled out:
/// with the blast rules and the stun it shares its levels with
pub fn live_blast_senses(rules_off: &[String]) -> bool {
    live_blast_rules(rules_off) && live_bullet_stun(rules_off) && !rules_off.iter().any(|r| r == "blast_senses" || r == "blast_rules")
}

/// Whether games made now have only a sprint bloom (`Rules::bloom_on_sprint`): with the spread by speed, unless ruled out
pub fn live_bloom_on_sprint(rules_off: &[String]) -> bool {
    live_bloom_by_speed(rules_off) && !rules_off.iter().any(|r| r == "bloom_on_sprint")
}

/// Whether games made now make the small sounds (`Rules::small_sounds`)
pub fn live_small_sounds(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "small_sounds")
}

/// Whether games made now keep a mission's time limits (`Rules::timed_goals`)
pub fn live_timed_goals(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "timed_goals")
}

/// Whether games made now have the modern handling's spread go by a man's speed (`Rules::bloom_by_speed`): with the area
/// floors' rule, as their bit is in the rule flags
pub fn live_bloom_by_speed(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "bloom_by_speed")
}

/// Whether a bullet stuns in games made now (`Rules::bullet_stun`): with the area floors' rule, as its bit is in the
/// rule flags, and with the stun's reaction, which it works through
pub fn live_bullet_stun(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && live_stun_reaction() && !rules_off.iter().any(|r| r == "bullet_stun")
}

/// Whether a hostage takes fright at shots in games made now (`Rules::hostage_fright`): with the area floors' rule, as its
/// bit is in the rule flags
pub fn live_hostage_fright(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "hostage_fright")
}

/// Whether what stands on a destroyed object comes down in games made now (`Rules::objects_fall`): with the area floors'
pub fn live_objects_fall(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "objects_fall")
}

/// Whether games made now may start a hunt's terrorists in fire teams (`Rules::hunt_teams`), when the player has the
/// setting on: with the area floors' rule, as `live_bullet_sight`
pub fn live_hunt_teams(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "hunt_teams")
}

/// Whether games made now take the hidden points first for a hunt's fire teams (`Rules::hunt_hidden`)
pub fn live_hunt_hidden(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "hunt_hidden")
}

/// Whether a mission's teams start in file in games made now (`Rules::file_starts`)
pub fn live_file_starts(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "file_starts")
}

/// Whether a gun fires the round its kit names in games made now (`Rules::chosen_ammo`)
pub fn live_chosen_ammo(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "chosen_ammo")
}

/// Whether what a man carries slows him in games made now (`Rules::load_pace`)
pub fn live_load_pace(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "load_pace")
}

/// Whether the use key climbs before it works a far door in games made now (`Rules::climb_first`): with the area floors'
/// rule, as `live_bullet_sight`
pub fn live_climb_first(rules_off: &[String]) -> bool {
    live_area_floors(rules_off) && !rules_off.iter().any(|r| r == "climb_first")
}

/// Whether the use key meets a mission object by its own shape in games made now (`Rules::object_shapes`): with the area
/// floors' rule, as `live_bullet_sight`
pub fn live_object_shapes(rules_off: &[String]) -> bool {
    live_area_floors(rules_off)
}

/// Whether a live game has a terrorist's plan run its `PlaySound`, `TargetActor`, `KillSelf` and
/// `PlayAnimation` steps (`Rules::plan_steps`): always, for a recording has it by its version alone
pub fn live_plan_steps() -> bool {
    true
}

/// Whether a live game has a terrorist's `PlanTrack` run as the original runs it, as a loop of the
/// way there and the way back (`Rules::track_loops`): always, for a recording has it by its version alone
pub fn live_track_loops() -> bool {
    true
}

/// Whether a live game uses full weapon zoom steps, ping-pong cycling, view angle lerp, shouldered
/// pose and AI Snipe zoom (`Rules::weapon_zooms`): always, for a recording has it by its version alone
pub fn live_weapon_zooms() -> bool {
    true
}

/// Whether a live game applies hold-use mission object work (`Rules::mission_objects`):
/// always, for a recording has it by its version alone
pub fn live_mission_objects() -> bool {
    true
}

/// Whether a live game applies map/mission door locks and hold-use lockpicking
/// (`Rules::locked_doors`): always, for a recording has it by its version alone
pub fn live_locked_doors() -> bool {
    true
}

/// Whether a live game's shots start in the rooms that hold the shooter's eyes too
/// (`Rules::eye_rooms`): always, for a recording has it by its version alone
pub fn live_eye_rooms() -> bool {
    true
}

/// `Rules::door_glass` has no bit: a file of version 68 or later has it, an earlier one not
const DOOR_GLASS_FROM: u8 = 68;

/// Whether a live game's glass doors carry their panes with their leaves (`Rules::door_glass`):
/// always, for a recording has it by its version alone
pub fn live_door_glass() -> bool {
    true
}

/// `Rules::pane_bullets` has no bit: a file of version 66 or later has it, an earlier one not
const PANE_BULLETS_FROM: u8 = 66;

/// Whether a live game's bullets do to panes what their kind of glass says (`Rules::pane_bullets`):
/// always, for a recording has it by its version alone
pub fn live_pane_bullets() -> bool {
    true
}

/// `Rules::thrown_one_room` has no bit: a file of version 65 or later has it, an earlier one not
const THROWN_ONE_ROOM_FROM: u8 = 65;

/// Whether a live game's grenades keep one room and change it through portals
/// (`Rules::thrown_one_room`): always, for a recording has it by its version alone
pub fn live_thrown_one_room() -> bool {
    true
}

/// Whether a live game's grenades bounce off intact panes (`Rules::glass_bounce`): always, for a
/// recording has it by its version alone
pub fn live_glass_bounce() -> bool {
    true
}

/// Whether a live game's automatic doors open when used (`Rules::adoors_open`): always, for a
/// recording has it by its version alone
pub fn live_adoors_open() -> bool {
    true
}

/// Whether a live game's doors make the sounds of their records and the game's (`Rules::door_sounds`):
/// always, for a recording has it by its version alone
pub fn live_door_sounds() -> bool {
    true
}

/// Whether a live game plays a fall at the original's rate (`Rules::fall_pace`): always, for a
/// recording has it by its version alone
pub fn live_fall_pace() -> bool {
    true
}

/// `Rules::portal_lines` has no bit: a file of version 61 or later has it, an earlier one not
const PORTAL_LINES_FROM: u8 = 61;

/// Whether a live game's shots go only through the rooms reached through portals from the
/// shooter's own room (`Rules::portal_lines`): always, for a recording has it by its version alone
pub fn live_portal_lines() -> bool {
    true
}

/// Whether a live game's terrorists drop a target they lose as the original does (`Rules::lost_target`):
/// always, for a recording has it by its version alone and so could not keep it off
pub fn live_lost_target() -> bool {
    true
}

/// `Rules::terrorist_barks` has no bit: a file of version 45 or later has it, an earlier one not
const TERRORIST_BARKS_FROM: u8 = 45;

/// Whether a live game's terrorists bark as the original's (`Rules::terrorist_barks`): always, for
/// a recording has it by its version alone and so could not keep it off
pub fn live_terrorist_barks() -> bool {
    true
}

/// Whether a live game's searches sweep rooms, each cleared once all of it is seen (`Rules::rooms_fully_seen`):
/// on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_rooms_fully_seen(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "rooms_fully_seen")
}

/// Whether a live game's teammates turn smoothly while they walk (`Rules::smooth_turns`): on,
/// unless a test card turns the rule off by name (`rules_off`)
pub fn live_smooth_turns(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "smooth_turns")
}

/// The bits of the header's last byte a file of `version` (31 or later) may set: any other is refused
fn look_bits_known(version: u8) -> u8 {
    (1 << HEARD_LOOK_BIT)
        | if version >= SPACED_STARTS_FROM { 1 << SPACED_STARTS_BIT } else { 0 }
        | if version >= SCALED_STARTS_FROM { 1 << SCALED_STARTS_BIT } else { 0 }
        | if version >= STEADY_FOLLOW_FROM { 1 << STEADY_FOLLOW_BIT } else { 0 }
        | if version >= SMOOTH_TURNS_FROM { 1 << SMOOTH_TURNS_BIT } else { 0 }
        | if version >= INSERTION_FACING_FROM { 1 << INSERTION_FACING_BIT } else { 0 }
        | if version >= ROOMS_FULLY_SEEN_FROM { 1 << ROOMS_FULLY_SEEN_BIT } else { 0 }
        | if version >= ZONE_BOX_FROM { 1 << ZONE_BOX_BIT } else { 0 }
}

/// Whether a live game's followers keep walking while the one they follow walks on
/// (`Rules::steady_follow`): on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_steady_follow(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "steady_follow")
}

/// Whether a live game keeps a hunt's terrorists apart at their starts (`Rules::spaced_starts`): off.
/// The rule is not the original's and, with `scaled_starts`, sent most of a hunt's terrorists into a
/// map's largest open room; a recording made with it still replays with it
pub fn live_spaced_starts(_rules_off: &[String]) -> bool {
    false
}

/// Whether a live game widens the gap between a hunt's starts as far as the map and the count allow
/// (`Rules::scaled_starts`): off, as `live_spaced_starts`; a recording made with it still replays with it
pub fn live_scaled_starts(_rules_off: &[String]) -> bool {
    false
}

/// Whether a live game's operatives look at a shot they hear as the original's do
/// (`Rules::heard_look`): on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_heard_look(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "heard_look")
}

/// The bits of the plan rules' byte a file of `version` (27 or later) may set: any other is
/// refused
fn plan_bits_known(version: u8) -> u8 {
    debug_assert!(version >= 27);
    (1 << PLAN_EXECUTION_BIT)
        | if version >= 28 { 1 << AIM_AT_SEEN_PART_BIT } else { 0 }
        | if version >= DIFFICULTY_SKILLS_FROM { 1 << DIFFICULTY_SKILLS_BIT } else { 0 }
        | if version >= ARMOUR_DAMAGE_FROM { 1 << ARMOUR_DAMAGE_BIT } else { 0 }
        | if version >= TERRORIST_RULES_FROM {
            1 << ORIGINAL_HEARING_BIT | 1 << HEARD_REACTION_BIT | 1 << ORIGINAL_TERRORISTS_BIT | 1 << FEAR_REACTIONS_BIT
        } else {
            0
        }
}

/// Whether a live game's terrorists have the skills the difficulty leaves them (`Rules::difficulty_skills`):
/// on, unless a test card turns the rule off by name (`rules_off`)
pub fn live_difficulty_skills(rules_off: &[String]) -> bool {
    !rules_off.iter().any(|r| r == "difficulty_skills")
}

/// The bit of the rules' byte that keeps `Rules::free_doors`, from version 17
const FREE_DOORS_BIT: u8 = 7;
/// The bit of the rules' byte that keeps `Rules::thrown_collision`, from version 18
const THROWN_COLLISION_BIT: u8 = 6;

/// The terrorists a hunt placed when none were asked for, before version 12 kept the count
pub const HUNT_DEFAULT_BEFORE_V12: u32 = 20;

/// How a game began: enough to set up the same sim again
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    /// The build that recorded it, which may not play it back the same if it differs
    pub build: String,
    /// The level's MAP file, or "demo" for the built-in box room; empty for a later game's level (`later`)
    pub map: String,
    /// A later game's level, named by its game and the map's path under that install. From version 121.
    pub later: Option<LevelSource>,
    /// The `--npcs` cap, or `u32::MAX` for none
    pub npcs: u32,
    /// Set for version 5 files, whose cap counted the player's own spawn point. Never written.
    pub cap_counts_player: bool,
    /// Which spawn point is the player's, counting from 0, so that the others hold characters
    pub own_spawn: Option<u32>,
    /// Where the view starts (camera space) and which way it looks
    pub camera: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub seed: u64,
    pub magazine: u32,
    pub ammo: u32,
    pub reserve: u32,
    pub grenades: u32,
    pub speed_scale: f32,
    pub culling: bool,
    pub doors_open: Option<f32>,
    /// The character model, or none with `no_models`
    pub model: String,
    pub no_models: bool,
    pub model_yaw: Option<f32>,
    pub actor: Option<String>,
    /// The mission whose terrorists stood in the level, placed with `seed`
    pub mission: Option<String>,
    /// Whether players took no harm (--god)
    pub god: bool,
    /// The difficulty the mission's terrorists were placed and hardened at
    pub difficulty: Difficulty,
    /// The rules the game was played under that the player's settings choose (see `Rules`)
    pub rules: Rules,
    /// How many terrorists a Terrorist Hunt or Lone Wolf was asked for (`--terrorists`), or none
    /// for the default. Files before version 12 have the default of then.
    pub terrorists: Option<u32>,
    /// Our hunt settings the terrorists were placed under (the safe distance, uncapped). Files
    /// before version 13 have them off, as every game was then.
    pub hunt: crate::mission::HuntOptions,
}

/// The rules of a game played alone that come from the player's settings rather than from how it
/// was set up: our additions to the original's rules, and friendly fire. A recording keeps them,
/// so that it plays back under them whatever the settings are when it is played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub climb: bool,
    pub lean_move: bool,
    pub smoke_cloud: bool,
    pub corpse_settle: bool,
    pub friendly_fire: bool,
    /// The team goes into the room after a bang order (the squad's `room_entry`)
    pub room_entry: bool,
    /// How many times as fast as its motion a terrorist's death fall plays (`Sim::death_fall_speed`)
    pub death_fall_speed: f32,
    /// The players' and operatives' guns handle as ours (`Sim::modern_handling`)
    pub modern_handling: bool,
    pub corpse_clear: bool,
    /// The player's walking keeps out of teammates' and hostages' bodies (`Sim::player_bodies`).
    /// Files before version 15 have it off, as every game was then; so does the default, which a
    /// game played alone sets on (see `frame`).
    pub player_bodies: bool,
    /// Holding run climbs a ladder faster (`Sim::ladder_run`). Files before version 16 have it
    /// off, as every game was then; so does the default, which every live game sets on (a game
    /// played alone in `frame`, a net game in `build_sim`).
    pub ladder_run: bool,
    /// What the player starts their guns in, per class (`Sim::start_modes`)
    pub start_modes: crate::sim::arms::StartModes,
    /// The PREFERRED RATE OF FIRE itself, which the guns of the classes with no row start in (`Sim::start_global`); kept in the first row's byte,
    /// with the fire mode's rule
    pub start_global: crate::sim::arms::StartPref,
    /// A door may be aimed to stop part open (`Sim::free_doors`). Files before version 17 have it
    /// off, as every game was then; so does the default.
    pub free_doors: bool,
    /// A grenade meets the level as it stands: the rooms around it whoever stands where, the pane
    /// it strikes, the leaves that move into it (`Sim::thrown_collision`). Files
    /// before version 18 have it off, as every game was then; so does the default, which every
    /// live game sets on.
    pub thrown_collision: bool,
    /// The team's AI is the elite one (the `rainbow_ai` setting): its members aim doors, so the
    /// sim's doors are free (`Sim::free_doors`). Files before version 19 have it off, as every
    /// game was then; so does the default. It is kept in a header byte of its own, as the
    /// rules' byte is full.
    pub rainbow_ai_elite: bool,
    /// Characters fight by the original's own rules for reaction, aim and the trigger, the
    /// terrorists and the original team alike (`Sim::original_brain`). Files before version 20
    /// have it off, as every game was then; so does the default, which every live game sets on.
    /// It shares the header byte of `rainbow_ai_elite`, as its second bit.
    pub original_brain: bool,
    /// How far a pad's stick is pushed sets how fast the player walks (`Sim::analog_walk`). Files
    /// before version 21 have it off, as every game was then; so does the default. It is the
    /// third bit of the header byte of `rainbow_ai_elite`.
    pub analog_walk: bool,
    /// A smart tap picks the door and the teammate the crosshair is on (`Sim::smart_aim`): a door
    /// seen through its open doorway is not the door, and a teammate is picked only by the line
    /// through his body. Files before version 22 have it off, as every game was then; so does the
    /// default. It is the fourth bit of the header byte of `rainbow_ai_elite`.
    pub smart_aim: bool,
    /// A terrorist whose way crosses a shut door the grid did not mark opens it
    /// (`Sim::terrorist_doors`). Files before version 23 have it off, as every game was then; so
    /// does the default. It is the fifth bit of the header byte of `rainbow_ai_elite`.
    pub terrorist_doors: bool,
    /// Characters feel fear as the original's do, and a moving operative's footsteps are heard
    /// only when its Stealth roll says so, every few steps (`Sim::fear_and_stealth`). Files before
    /// version 24 have it off, as every game was then; so does the default. It is the sixth bit
    /// of the header byte of `rainbow_ai_elite`.
    pub fear_and_stealth: bool,
    /// The player's teammates may be ordered to search (`Sim::team_search`). Files before version
    /// 25 have it off, as every game was then; so does the default. It is the seventh bit of the
    /// header byte of `rainbow_ai_elite`.
    pub team_search: bool,
    /// The level's ladders are the wall strips its `.sht` flags as ladders, of any length, mounted
    /// where a body stands along them (`Sim::ladder_walls`). Files before version 26 have it off, as
    /// every game was then (the ladders were the transition lines named for one); so does the default.
    /// It is the eighth bit of the header byte of `rainbow_ai_elite`.
    pub ladder_walls: bool,
    /// The plan's teams run as the original runs them (`Sim::plan_execution`): they start in file
    /// at their start place (`plan::StartRule::Original`). Files before version 27 have it off, as
    /// every game was then; so does the default, which every game played alone sets on. It is the
    /// first bit of the header's last byte, the plan rules' (`PLAN_EXECUTION_BIT`).
    pub plan_execution: bool,
    /// A terrorist or a teammate who sees only part of someone aims at the part it sees
    /// (`Sim::aim_at_seen_part`). Files before version 28 have it off, as every game was then; so
    /// does the default, which every game played alone sets on. It is the second bit of the
    /// header's last byte (`AIM_AT_SEEN_PART_BIT`).
    pub aim_at_seen_part: bool,
    /// A terrorist's Self-control, Assault, Stamina, Sniper and Grenades are what the difficulty
    /// leaves of its file's (`gfcm::terrorist_skill`): four fifths on Easy, a fifth of the rest more
    /// on Hard. Files before version 29 have it off, as every game was then; so does the default,
    /// which every game played alone sets on. It is the third bit of the header's last byte
    /// (`DIFFICULTY_SKILLS_BIT`).
    pub difficulty_skills: bool,
    /// Body armor takes its share of a bullet's or a blast's kill energy (`Sim::armour_damage`).
    /// Files before version 30 have it off, as every game was then (everyone was hit as one in
    /// light armor); so does the default, which every game played alone sets on. It is the fourth
    /// bit of the header's last byte (`ARMOUR_DAMAGE_BIT`).
    pub armour_damage: bool,
    /// An operative that hears a terrorist's gunfire turns to it after a pause from its lack of
    /// Assault, ahead of what its plan faces, and a waiting one keeps its yaw (`Sim::heard_look`).
    /// Files before version 31 have it off, as every game was then; so does the default, which
    /// every game played alone sets on. It is the first bit of the header's last byte, the third
    /// rules byte (`HEARD_LOOK_BIT`).
    pub heard_look: bool,
    /// A hunt's terrorists start apart: no two within `mission::HUNT_APART` of each other, where
    /// the game's own draw only refuses the very same point and lets them clump. Files before
    /// version 32 have it off, as every game was then; so does the default, which every game played
    /// alone sets on. It is the second bit of the header's last byte (`SPACED_STARTS_BIT`).
    pub spaced_starts: bool,
    /// With `spaced_starts`, the gap between a hunt's starts is the widest at which every terrorist
    /// still fits (`sim::rules::hunt_starts_scaled`) instead of `mission::HUNT_APART`. Files before
    /// version 34 have it off, as does the default; every game played alone sets it on. It is the
    /// fourth bit of the header's last byte (`SCALED_STARTS_BIT`).
    pub scaled_starts: bool,
    /// A follower that has stopped near the one it follows starts again only once that one is
    /// `FOLLOW_RESUME` further off, so it walks on while the other walks on, where it stopped and
    /// started every tick or two at the edge of its waiting distance (`Sim::steady_follow`). Files
    /// before version 35 have it off, as every game was then; so does the default, which every game
    /// played alone sets on. It is the fifth bit of the header's last byte (`STEADY_FOLLOW_BIT`).
    pub steady_follow: bool,
    /// A teammate walking turns toward its way at a steady rate while it goes on (no stopping to
    /// turn on the spot, no flip between the direct and the planned heading, the planner's pause
    /// bridged by the last heading, the rear guard not backing up facing the other way)
    /// (`Sim::smooth_turns`). Files before version 37 have it off; so does the default, which every
    /// game played alone sets on. It is the sixth bit of the header's last byte (`SMOOTH_TURNS_BIT`).
    pub smooth_turns: bool,
    /// A hunt's terrorist starts facing straight away from the nearest of the mission's insertion
    /// zones, as the original game turns them, instead of a random way (`sim::rules::hunt_starts_with`).
    /// Files before version 39 have it off; so does the default, which every game played alone sets
    /// on. It is the seventh bit of the header's last byte (`INSERTION_FACING_BIT`).
    pub insertion_facing: bool,
    /// A hunt's terrorist does not start inside an insertion zone's box grown by 10 m when it is in
    /// the zone's room or in a room the mission flags (`sim::rules::hunt_starts_with`). Files before
    /// version 41 have it off; so does the default, which every game played alone sets on. It is the
    /// eighth bit of the header's last byte (`ZONE_BOX_BIT`).
    pub zone_box: bool,
    /// A search sweeps rooms, each only when all of it is seen (`Sim::rooms_fully_seen`). Files before
    /// version 40 have it off; so does the default, which every live game overrides.
    pub rooms_fully_seen: bool,
    /// With `smooth_turns`, a member walks by its route's own heading (`Sim::walk_by_route`). Not in
    /// the header: read as `smooth_turns` on a file of version 40 or later, off on an earlier one; a
    /// live game has it with `smooth_turns`.
    pub walk_by_route: bool,
    /// With `rooms_fully_seen`, a search's revisit pass stands in every point of each room again
    /// (seen points too), and its pick is the sector cheapest to walk to, not the cheapest of the four
    /// nearest by straight line (`Sim::search_mend`). Not in the header: read as `rooms_fully_seen`
    /// on a file of version 44 or later, off on an earlier one; a live game has it with `rooms_fully_seen`.
    pub search_mend: bool,
    /// With `search_mend`, a search sweeps the rooms of the floor its team stands on in a fixed order
    /// before it goes up or down: room by room from where it stands, the rooms off its way before
    /// it goes on, the branch that reaches farthest last, back to that order after a contact
    /// (`Sim::ordered_search`). Not in the header: read as `search_mend` on a file of version 49 or
    /// later, off on an earlier one; a live game has it with `search_mend`.
    pub ordered_search: bool,
    /// A teammate stuck for a while is put back only a short hop from where it stands, with a clear
    /// line to it, on the part of the grid that leads where it is going, and only where the player
    /// sees neither the place it leaves nor the one it comes to (`Sim::safe_put_back`). Not in the
    /// header: read as `steady_follow` on a file of version 44 or later, off on an earlier one; a live
    /// game has it with `steady_follow`.
    pub safe_put_back: bool,
    /// The terrorists bark as the original's (`Sim::terrorist_barks`): the killer's taunt over an
    /// operative he shot down, the shout at a grenade he sees, "what was that" as he becomes
    /// suspicious and the mission's one alarm, each heard as speech. Not in the header: on for a file
    /// of version 45 or later, off on an earlier one; a live game always has it.
    pub terrorist_barks: bool,
    /// An elite team that its own search has on the way somewhere still answers fire from a
    /// shooter it does not see (`Sim::contact_return_fire`): it holds, looks where the shots come
    /// from, fires short bursts there and closes in to see him, as a team on no order does; and the
    /// search waits for it, as for a fight. Not in the header: read as `team_search` on a file of
    /// version 47 or later, off on an earlier one; a live game has it with `team_search`.
    pub contact_return_fire: bool,
    /// The terrorists hear and remember as the original's (`Sim::original_hearing`): five threat
    /// slots by type and level, forgotten after 40 seconds (15 for the team's, 5 for a faint one)
    /// of game time, and a Ready one calms only with nothing remembered. Files before version 42
    /// have it off, as every game was then; so do the default and, for now, every live game.
    /// The fifth bit of the plan rules' byte (`ORIGINAL_HEARING_BIT`).
    pub original_hearing: bool,
    /// The terrorists react to what they hear, and patrol, as the original's do
    /// (`Sim::heard_reaction`): kept from version 42, off before it and by default; on in a live
    /// game (`live_heard_reaction`). `HEARD_REACTION_BIT` of the plan rules' byte.
    pub heard_reaction: bool,
    /// The terrorists' other rules as the original's (`Sim::original_terrorists`): kept from
    /// version 42, off before it and by default; on in a live game (`live_original_terrorists`).
    /// `ORIGINAL_TERRORISTS_BIT` of the plan rules' byte.
    pub original_terrorists: bool,
    /// The terrorists act on their fear as the original's do (`Sim::fear_reactions`): the fear
    /// check, panic, giving up from fear, and the near misses that end a panic. Kept from version
    /// 42, off before it and by default; on in a live game (`live_fear_reactions`).
    /// `FEAR_REACTIONS_BIT` of the plan rules' byte.
    pub fear_reactions: bool,
    /// Our own ways the original's rules replace, kept as enhanced settings (each off by default and
    /// in files before version 42, and acting only with its parent rule on): a terrorist hears
    /// through walls at half the reach (`original_hearing`); walks to see any sound and gives up
    /// after 10 seconds (`heard_reaction`); patrols to a room's centre and pauses there
    /// (`heard_reaction`); notices a body each tick while bored (`original_terrorists`); runs in a
    /// panic to the nearest cover away from the threat (`fear_reactions`); and a level without
    /// cover points gets points made for it. Bits 1 to 6 of the header's last byte.
    /// (`operative_sight` has bit 7.)
    pub hear_through_walls: bool,
    pub walk_to_any_sound: bool,
    pub room_centre_patrol: bool,
    pub bored_body_notice: bool,
    pub panic_to_cover: bool,
    pub generated_cover: bool,
    /// The player's team (`original_brain`) sees as the original's operatives do: out to the
    /// mission's sight at the team's alertness, scaled by how a member stands and moves and by how
    /// visible each terrorist is, within the alertness's cone. Off, a member sees 3500 units at
    /// the alertness's share, in 140 degrees a side, whoever the terrorist is (the elite team's
    /// own sight, and every file before it). Bit 7 of the header's last byte, with no version of its
    /// own: a file written without the bit replays as before.
    pub operative_sight: bool,
    /// The rooms the player's view and collision start from, and a team's search stands in, are
    /// those whose floor is under the feet together with the rooms around the feet
    /// (`Sim::room_starts`); before, the floor's alone, which lost a hangar or a room beside it
    /// whenever another room owned the floor. Files before version 43 have it off, as every game was
    /// then; so does the default, which every game played alone sets on. Bit 0 of the header's last byte, from version 43.
    pub room_starts: bool,
    /// A hunt's terrorists stand at the height of the walking-graph point they start on
    /// (`mission::Setting::node_height_starts`); before, they were put on the highest floor within
    /// 100 units above it, which lifted some onto furniture. Not in the header: read as `room_starts`
    /// in a file of version 46 or later
    pub node_height_starts: bool,
    /// Floors and walls are sorted by the original's slope rule
    /// (`collision::CollisionWorld::set_original_slopes`): a face of the ground's collision groups
    /// is a floor however steep, any other face is a floor only where its normal points up at least
    /// 0.7754 and a wall where it is steeper than 0.7954. Before, a floor was any face no steeper than
    /// 50 degrees and a wall any steeper, which left steep ground outdoors as a wall nobody could walk
    /// over. Not in the header: on for a file of version 48 or later, off on an earlier one; a live
    /// game always has it.
    pub original_slopes: bool,
    /// A room's own faces hold a body up only where the level's `.sht` lists them among the room's
    /// floors, as the original's do (`Sim::set_stair_floor_fix`): cl04's sheet under its exterior,
    /// which spans the cellar stairs just under their top, no longer keeps the player from going
    /// down them, water stands over its listed bottom, and a body is stopped at the edge of the
    /// listed floors. Not in the header: read as `room_starts` on a file of version 50 or later, off on an
    /// earlier one; a live game has it with `room_starts`.
    pub stair_floor_fix: bool,
    /// A terrorist keeps its aim target only while it sights it (a glimpse counts) inside its aim
    /// cone, alive and not given up, and drops it at once otherwise, with no hold: its gun comes
    /// down, its reaction pause starts afresh, and what it does next is its team's reaction to
    /// where it last saw the enemy (`Sim::lost_target`). Before, it held the target 5 seconds.
    /// Not in the header: on for a file of version 51 or later, off on an earlier one; a live game
    /// always has it.
    pub lost_target: bool,
    /// A use press with no object or ladder wall in reach climbs onto a floor ahead that is higher
    /// than a step and lower than 175, as the original's does, by the motion its height gives
    /// (`Sim::ledge_climb`). Before, only our old climb, if its `climb` setting was on. Not in the
    /// header: on for a file of version 52 or later, off on an earlier one; a live game always has
    /// it.
    pub ledge_climb: bool,
    /// A terrorist stunned by a flash or a blast keeps its plan, aims and fires, with a spread eight
    /// times as wide and a sight a fifth shorter, for the original's times (a flash 3 seconds, a
    /// dazing flash 2 and then 3, a blast 0.2 and 0.4 and then 0.2), after one reaction motion; it
    /// is not frightened, blinded or deafened by it. And it notices a grenade in the air, not only
    /// one at rest, stunned or not, which makes its team look at it and then take cover from where
    /// it was seen (`Sim::stun_reaction`). Before, it cowered, blind and deaf, for 4 to 8 seconds.
    /// Not in the header: on for a file of version 53 or later, off on an earlier one; a live game
    /// always has it.
    pub stun_reaction: bool,
    /// When the leader of a plan's team falls, the member who leads next carries on with the step the
    /// team was on, where the old leader left it: its goal, its wait and the time the team set out
    /// stay, and only the clock of its headway starts again (`Sim::leader_carries`). Before, the
    /// headway was measured on from the fallen leader's and a step could be given up at the change.
    /// Not in the header: on for a file of version 54 or later, off on an earlier one; a live game
    /// always has it.
    pub leader_carries: bool,
    /// A flashbang reaches people as the original's does (`Sim::original_flash`): by the flash space of
    /// the room it went off in, through the doorways of the rooms near it only with nothing in the way,
    /// with an operative one level less stunned than a terrorist, and its afterimage only for one who
    /// faces it with nothing in the way; and its blast chart reaches only the blast radius. Before, the
    /// stunned range alone (with a look and a line test) set the level.
    /// Not in the header: on for a file of version 56 or later, off on an earlier one; a live game
    /// always has it.
    pub original_flash: bool,
    /// A flashbang also stuns a conscious hostage as it does a terrorist (`Sim::hostage_flash`), with
    /// `original_flash`: an addition behind the setting `hostage_flash`, off by default (the
    /// original's flash leaves a conscious hostage alone). Kept in bit 1 of the byte of `ladder_run`
    /// from version 57; a file of an earlier version has it off.
    pub hostage_flash: bool,
    /// A terrorist a flashbang reached neither sees, hears nor fires while its stun lasts
    /// (`Sim::effective_flashes`), with `stun_reaction`: an addition behind the setting
    /// `effective_flashes`, off by default. Kept in bit 2 of the byte of `ladder_run` from version 69; a
    /// file of an earlier version has it off.
    pub effective_flashes: bool,
    /// A ledge's height is measured from 10 units below the feet, and the bands are low end
    /// inclusive and high end exclusive (`Sim::ledge_measure`). Before, from the feet, with both
    /// ends of a band open and a band's last end 170.5. Not in the header: on for a file of
    /// version 58 or later, off on an earlier one; a live game always has it.
    pub ledge_measure: bool,
    /// A body just killed tells a stair from a flat floor by the floor sections of its own room
    /// alone, the room whose floor is under its feet, as the original does (`Sim::fall_floor_room`):
    /// on cl08's stairs, inside room 1's volume round the whole house, it takes a stair fall.
    /// Before, the sections of every room holding the point had to agree, and there the body fell
    /// flat across the steps and through the stairwell's wall. With it, a fall is kept off the walls
    /// by the level's wall strips (a stair's steps are none), the head's sweep ends where the hips'
    /// shortfall leaves it, the end bones are probed in the rooms of the level's `.sht`, the body is
    /// raised or lowered onto the floor under its hips and its limbs are turned to the floors under
    /// them, as the original's are. Not in the header: on for a file of version 59 or later, off on
    /// an earlier one; a live game always has it.
    pub fall_floor_room: bool,
    /// A body's fall is fitted to the storey it stood on (`Sim::falls_keep_storey`): by the file's version alone, from 165 on
    pub falls_keep_storey: bool,
    /// A blast and a flash look for a man in the room whose floor he stands on (`Sim::men_by_floor`): by the file's version alone,
    /// from 168 on
    pub men_by_floor: bool,
    /// The mission file's plates are stood on and speak (`Sim::mission_plates`): by the file's version alone, from 174 on
    pub mission_plates: bool,
    /// A plate also sets off what it names (`Sim::plate_sets_off`): by the file's version alone, from 175 on
    pub plate_sets_off: bool,
    /// The mission's placed sounds play (`Sim::mission_sounds`): by the file's version alone, from 176 on
    pub mission_sounds: bool,
    /// A motion plays at the original's rate, one frame to each 0.03 s of game time, and a death
    /// fall with it (`Sim::fall_clock`); before, at 30 frames a second, a tenth slow. A file of
    /// version 60 or later has it.
    pub fall_pace: bool,
    /// A shot from a man goes through the rooms reached through portals from the room whose floor
    /// he stands on, and strikes the faces of those rooms only, as the original's world ray does;
    /// before, through every room round him and whatever room's face he stood among (a wall of
    /// the yard's room in a window). A file of version 61 or later has it.
    pub portal_lines: bool,
    /// A door makes the sounds of its record and the game's (`Sim::door_sounds`): "NONE" is the
    /// wooden door's, a locked door rattles, a picked lock clicks, a blown door's opening is heard.
    /// A file of version 62 or later has it.
    pub door_sounds: bool,
    /// An automatic door ("adoor" in its name, RM15's sliding metal doors) opens when used as any
    /// door does; versions 61 and 62 kept it shut. A file of version 63 or later has it.
    pub adoors_open: bool,
    /// A thrown grenade bounces off an intact pane of any kind and leaves it whole; before version
    /// 64 it broke the pane and flew on. A file of version 64 or later has it.
    pub glass_bounce: bool,
    /// A thrown grenade keeps one room and goes into another only through a portal of it, striking
    /// what that room and its portals reach; before version 65 it struck every room round where it
    /// was. A file of version 65 or later has it.
    pub thrown_one_room: bool,
    /// A bullet does to a pane what its kind of glass and the bullet's damage say: plain glass may
    /// stay whole, safety glass takes many strikes, bullet-resistant glass stops it and never
    /// breaks; before version 66 it broke any pane and flew on. A file of version 66 or later has it.
    pub pane_bullets: bool,
    /// A blast breaks a pane in its own radius, in the open from it, as its kind of glass and the
    /// blast's damage to things say; before version 67 it broke every pane in the open within 800
    /// units. A file of version 67 or later has it.
    pub pane_blasts: bool,
    /// A glass door's panes go where its leaf goes, and stop no one while it is not shut; before
    /// version 68 they stayed in the doorway, shut. A file of version 68 or later has it.
    pub door_glass: bool,
    /// A shot walks from the rooms that hold the shooter's eyes as well as from the room of the
    /// floor he stands on, so one standing past a doorway hits who stands beyond it; before
    /// version 69 it walked from the floor's room alone. A file of version 69 or later has it.
    pub eye_rooms: bool,
    /// Map flag 0x8 and mission `DoorStates` lock/jam/open doors at the start, and any actor may
    /// pick a locked door by holding use (or fire with a lockpick kit in hand) in `4 * 100 /
    /// electronics` seconds (halved with a carried lockpick kit). Before version 70 map/mission
    /// locks are off and only the old kit-only lockpick rule runs. A file of version 70 or later
    /// has it.
    pub locked_doors: bool,
    /// Any actor works active mission objects by holding use (or fire with the matching kit in
    /// hand) within 125 units / 0.78707 rad flat, taking `100 / skill + Minimum Time` (halved with
    /// the matching kit; 0 for Switch), and AI `ManipulateObject` works them. Before version 72
    /// the old kit-only rule, reach and time run and AI skips non-door objects.
    pub mission_objects: bool,
    /// Full weapon zoom factors (including 1.25), ping-pong cycling with mid-close reversal,
    /// straight-line view angle move (`|d_angle| * 0.25 s`), shouldered gun while zoomed, and AI
    /// Snipe scope use (blending Sniper skill into spread and reaction delay). Before version 73
    /// AI never zooms and the legacy wrap-around zoom rule runs.
    pub weapon_zooms: bool,
    /// Shots start in a single room: the shooter's own floor room, or the room behind the first
    /// doorway crossed by the line from `feet + body_height` to `eye`. Off before version 74.
    pub shot_one_room: bool,
    /// The zoom steps in and out one step of the list, stopping at its ends: the wheel, the pad's
    /// d-pad with the aim trigger held. Before version 75 a recording has none.
    pub zoom_steps: bool,
    /// A body stops at the edge of the floor it stands on, as the original's does (a move onto no
    /// floor is refused), and one found with no floor anywhere under it is put back on the last
    /// floor it stood on (`Sim::floor_bound`). Before version 77 it stepped a hair off the edge
    /// and fell for ever.
    pub floor_bound: bool,
    /// A hostage walking up to an automatic door waits where it stands while a leaf that is still
    /// opening is in the way of its next step, as a man does, instead of walking into the leaf and
    /// being pushed off the touchplate and back every tick. Before version 78 it walked on into
    /// the leaf.
    pub hostage_leaf_wait: bool,
    /// `keep_on_floor` never saves a void `last_stand` and observer return clears `last_stand`
    /// (`Sim::floor_stand_safe`). Off before version 84.
    pub floor_stand_safe: bool,
    /// A hostage keeps the followers' spacing (120 along the floor, 225 once close while the one it
    /// follows moves, under 180 of height), gets up from a kneel, squat or sit with that posture's
    /// motion before it walks, is taken along only if its file says it is escortable, and a
    /// cowering start squats. Off before version 85.
    pub hostage_follow: bool,
    /// A terrorist's `PlanTrack` is a loop of its steps in file order and then reversed, in which a
    /// move and a guard put themselves at the end again (`Sim::track_loops`); before, its moves were
    /// taken once and it stood at the last. Off before version 86.
    pub track_loops: bool,
    /// A terrorist's plan runs its `PlaySound`, `TargetActor`, `KillSelf` and `PlayAnimation` steps
    /// (`Sim::plan_steps`); before, the route dropped them. Off before version 88.
    pub plan_steps: bool,
    /// Doors and objects whose record is of an animation type move, and a plate (or, for a door, a
    /// use) starts, reverses or stops them, and a man in a door's way holds its leaf
    /// (`Sim::animated_doors`). Off before version 87.
    pub animated_doors: bool,
    /// A terrorist's plan runs its `RadioCheckIn`, `EscortHostage`, `SetBreachingCharge` and `Surrender` steps
    /// (`Sim::plan_steps_more`); before, the route dropped them. Off before version 89.
    pub plan_steps_more: bool,
    /// A hostage joins an operative of a team on the Escort rule that it sees, at any distance,
    /// whichever team it is (`Sim::escort_sight`); before, the operatives' radius, widened for the
    /// player's team alone. Off before version 91.
    pub escort_sight: bool,
    /// A terrorist team with no zones counts every room with a threat in it as its zone, and in
    /// Investigate only its first man reacts (`Sim::team_zones`). Off before version 92.
    pub team_zones: bool,
    /// No terrorist gives up of its own accord; a plan's Surrender step still does (`Sim::no_surrender`). Off before version 93.
    pub no_surrender: bool,
    /// Every terrorist and hostage walks against the walls of its own rooms, whatever rooms the operatives are in
    /// (`Sim::body_rooms`). Off before version 94.
    pub body_rooms: bool,
    /// A terrorist aims at a player's head only with skill 75 or more and its spread closed, else at the middle of the
    /// body (`Sim::closed_head_aim`). Before, at the head whenever its skill was over 74. Off before version 95.
    pub closed_head_aim: bool,
    /// A hunt's terrorists run the rules of engagement drawn for their teams, Defend or Investigate
    /// (`mission::Setting::hunt_roe`). Off before version 96: every one ran Investigate.
    pub hunt_roe: bool,
    /// A terrorist fires on a hostage only when the hostage's file says it is a terrorist threat and its team's
    /// EngageHostages flag is on or its own SearchAndDestroy on a named hostage licensed it; a `TargetActor` step only
    /// turns it to its target (`Sim::hostage_enemy`). Off before version 97.
    pub hostage_enemy: bool,
    /// A terrorist's SearchAndDestroy step holds the man it hunts until he is gone, down or dead, his surrender included;
    /// in sight he is watched and aimed at, fired on only if an enemy; out of sight its way to him is made again after
    /// 20 s if he moved, at once if it ran out (`Sim::hunt_holds`). Off before version 98.
    pub hunt_holds: bool,
    /// An Advance team at Normal or Blitz pace reacts to what it remembers only once its plan has no step left, and an
    /// Investigate step turns each tick to a better remembered threat in its team's zones (`Sim::advance_retarget`). Off
    /// before version 99.
    pub advance_retarget: bool,
    /// A terrorist's RadioCheckIn and the answers to its calls say their radio lines and wait for each, the speaker hearing
    /// his own copy and every other body the far one; an answer copies the answerer's threats to every other man with a
    /// radio, and a call waits at the head of a plan while its man is sure of a deadly threat (`Sim::radio_lines`). Off
    /// before version 100.
    pub radio_lines: bool,
    /// A terrorist's GrenadeLocation step runs as the original's: it walks to the place it throws from, takes the
    /// grenade, aims at the target raised by its distance, holds fire until the power is up and the aim is on, and the
    /// step ends once the throw is over; it waits for no enemy (`Sim::grenade_location`). Off before version 101.
    pub grenade_location: bool,
    /// The walk sweep reads a wall strip by the swept area's floors two units along the walk either side of it, takes
    /// floors of equal height for one floor, passes a strip wholly overhead, and passes floors a step to 175 apart
    /// whatever the strip (`Sim::walk_sweep`). Off before version 102.
    pub walk_sweep: bool,
    /// A walking terrorist or hostage stands on the floors of the `.sht` area it is followed in, moved on by the links it
    /// crosses, else of any area of that area's room, and a step to no such floor is refused; a following hostage that is
    /// stuck asks for a new way at once (`Sim::area_floors`). Off before version 103.
    pub area_floors: bool,
    /// The fire mode as the original has it (`Sim::fire_select`): the safety, the key's busy states, the option's start mode
    /// on every gun, the AI's presses of the key and the mode a man taken over keeps. Off without its rule flag (`RuleFlags::FIRE_SELECTION`).
    pub fire_select: bool,
    /// Men pass each other as the original's do (`Sim::human_collision`): every man's body blocks another's while both
    /// have their collision on, a stuck man walks through people for a while, and a junior man walked into by a
    /// senior one steps aside. Off before version 104.
    pub human_collision: bool,
    /// Gun handling for every man alike (`Sim::gun_handling`, bit 3 of the rule flags): a pad's aim assist is taken from the
    /// recorded input and only for the man the player plays, an Elite man's bullets obey the friendly fire setting, a gun
    /// swap starts the incoming gun's spread afresh, and a scope step is part of the recorded input. Off without its flag.
    pub gun_handling: bool,
    /// Terrorists walk at the pace of the motion they play (`Sim::terrorist_pace`): a Bored one rmu_wk0's, an alerted one
    /// rmu_wk2's or rmu_wk1's. Bit 2 of the rule flags: off before version 104 and where the bit is clear.
    pub terrorist_pace: bool,
    /// A round fired on Single opens the spread by half of what a burst or auto round does under modern handling
    /// (`Sim::tap_growth`). Bit 4 of the rule flags: off before version 104 and where the bit is clear.
    pub tap_growth: bool,
    /// A bot's sight (a squad man's, an elite man's, a net bot's, the aim assist's) stops at every face a bullet stops at,
    /// not only those of the rooms about it (`Sim::bullet_sight`). Bit 5 of the rule flags: off before version 105 and
    /// where the bit is clear.
    pub bullet_sight: bool,
    /// A swinging door's leaf stops bodies only for the first part of its swing, and a sliding one until it is all the way
    /// open (`Sim::open_leaves`), and a terrorist does not try to open a part of the level that moves by itself. Bit 6 of the
    /// rule flags: off before version 106 and where the bit is clear.
    pub open_leaves: bool,
    /// A swinging door turns about the axis its record names: the other way where that points down (`Sim::set_swing_axis`).
    /// Bit 8 of the rule flags: off before version 106 and where the bit is clear.
    pub swing_axis: bool,
    /// A man on his feet is stopped by the wall strips of the level's `.sht`, each only from the side it faces, and not by its
    /// rooms' faces; a hostage held up by people walks on through them; a kneeling hostage sees who comes for it, and further than a standing one; a following hostage climbs the ledges on its way; an automatic door stays open while anyone is on any of its plates; and a glass door's pane is in its leaf (`Sim::wall_strips`). Bit 9 of the rule flags: off before version 106 and where the bit is clear.
    pub wall_strips: bool,
    /// Everyone's eyes are at the original's heights over their feet, standing, crouched and crouched on the move, and rise
    /// and sink between them (`collision::Params::step_eye`). Bit 13 of the rule flags: off before version 106 and where the
    /// bit is clear.
    pub eye_heights: bool,
    /// How far each sound carries, and what bullets and blasts do, come from every `soundvol.txt`, `gfcm.txt` and `ecm.txt`
    /// of the search path, a mod's lines over the game's (`Sim::set_sound_layers`), not from the first file alone. Bit 14
    /// of the rule flags: off before version 106 and where the bit is clear.
    pub sound_layers: bool,
    /// While his scope moves, he changes his gun or reloads, a man's spread stays open at its widest, and closes only
    /// from then on (`Sim::aim_reopens`). Bit 15 of the rule flags: off before version 106 and where `area_floors` is.
    pub aim_reopens: bool,
    /// The round that breaks a pane of glass goes on with its energy and strikes whoever is behind it
    /// (`Sim::shot_through_glass`). Bit 16 of the rule flags: off before version 106 and where `area_floors` is.
    pub shot_through_glass: bool,
    /// A door takes damage as its record says: kicked open or destroyed (`Sim::door_destroyed`). Bit 7 of the rule
    /// flags: off before version 107 and where the bit is clear.
    pub door_destroyed: bool,
    /// The DETAIL LEVEL (0 low, 1 medium, 2 high) the pieces of a destroyed door are counted by (`Sim::debris_count`).
    /// Bits 10 and 11 of the rule flags, none for medium; it matters only with `door_destroyed`.
    pub debris_detail: u8,
    /// A blast is stopped by what stops it in the original, its men are sampled and reached as there, and a grenade
    /// is thrown, flies and bounces as there (`Sim::blast_rules`). Bit 12 of the rule flags: off before version 108.
    pub blast_rules: bool,
    /// A grenade launcher fires a round that flies as a grenade does and goes off where it strikes
    /// (`Sim::launched_rounds`). Bit 18 of the rule flags: off before version 108, when no one carried such a gun.
    pub launched_rounds: bool,
    /// The setting `doors_stop_blasts`: a shut door that still stands keeps blasts and flashes from the men behind it
    /// (`Sim::doors_stop_blasts`). Bit 19 of the rule flags: off before version 108.
    pub doors_stop_blasts: bool,
    /// A man shot dead falls by his posture, his side and whether he ran, a fall that does not fit on a stair gives way to a
    /// second one, one on a ladder drops off it, no one dead falls as the wounded do, and the player takes over the next man,
    /// or watches him, by the original's times and order (`Sim::rainbow_deaths`). Bit 17 of the rule flags: off before
    /// version 109 and where the bit is clear.
    pub rainbow_deaths: bool,
    /// The use key meets a mission object by its own shape (`Sim::object_shapes`), not by a clear line to its origin. Bit 20
    /// of the rule flags: off before version 109 and where the bit is clear.
    pub object_shapes: bool,
    /// A crossed link whose other area has no floor under a walking terrorist or hostage leaves it in its own
    /// (`Sim::link_floor`). Bit 21 of the rule flags: off before version 110 and where `area_floors` is.
    pub link_floor: bool,
    /// A following hostage's way goes over the level's ladders as a team man's does, and she climbs them as he does
    /// (`Sim::hostage_ladders`). Bit 23 of the rule flags: off before version 112 and where `wall_strips` is.
    pub hostage_ladders: bool,
    /// The setting `leaf_concealment`: bullets go by leaf cards and sight by their gaps (`Sim::set_leaf_concealment`). Bit
    /// 46 of the rule flags, from version 157.
    pub leaf_concealment: bool,
    /// The setting `body_clearance`: a hit past a wall from its man's body does not count, and men stand clear
    /// par+: body_clearance
    pub body_clearance: bool,
    /// The setting `unlimited_practice`: play goes on after the mission is won or lost (`Sim::play_on`). Bit 24 of the rule
    /// flags: off before version 114.
    pub play_on: bool,
    /// Whether a mission's vehicles are put into play (`Sim::vehicle_rule`). Bit 22 of the rule flags: off before
    /// version 113.
    pub vehicles: bool,
    /// What breaks a mission vehicle: its engines and wheels, blasts, and the leader who gets out. Bit 25 of the rule
    /// flags: off before version 115.
    pub vehicle_damage: bool,
    /// Whether the use key takes the ladder wall or ledge in front before a door past the original's reach
    /// (`Sim::climb_first`). Bit 26 of the rule flags: off before version 116.
    pub climb_first: bool,
    /// Charges and mines are set and fired, and the use key picks what it works, as the original does (`Sim::charge_rules`). Bit 27 of the rule
    /// flags: off before version 117.
    pub charge_rules: bool,
    /// A following hostage goes for where its man last stood while he is on a ladder, and walking straight to him never
    /// steps off a floor on to one further down (`Sim::follow_floor`). Bit 29 of the rule flags: off before version 119.
    pub follow_floor: bool,
    /// Devices put down break when shot or blown up (`Sim::objects_break`). Bit 28 of the rule flags: off before
    /// version 120.
    pub objects_break: bool,
    /// The level's objects with records stand, stop men and rays and break (`Sim::map_objects`). Bit 30 of the rule
    /// flags: off before version 120.
    pub map_objects: bool,
    /// What a man carries slows him and a blast's lowest stun goes by the way he faces (`Sim::load_pace`). Bit 31 of
    /// the rule flags: off before version 122.
    pub load_pace: bool,
    /// A gun fires the round its kit names (`Sim::chosen_ammo`). Bit 32 of the rule flags: off before version 124.
    pub chosen_ammo: bool,
    /// A mission's teams start in file (`Sim::file_starts`). Bit 33 of the rule flags: off before version 125.
    pub file_starts: bool,
    /// Objects and put-down devices on a destroyed one come down (`Sim::objects_fall`). Bit 34 of the rule flags: off
    /// before version 126.
    pub objects_fall: bool,
    /// The setting `footsteps_heard`: the terrorists hear the operatives' footsteps (`Sim::footsteps_heard`). Bit 36 of
    /// the rule flags, set when it is off: on before version 128.
    pub footsteps_heard: bool,
    /// A hunt's terrorists start in fire teams, off the insertion zones (`sim::hunt_spawn`), in place of the game's
    /// draw. Bit 35 of the rule flags: off before version 127.
    pub hunt_teams: bool,
    /// With `hunt_teams`, the fire teams take the points nobody sees first, the zones' and the team's places, and give
    /// up sight and distance only for the men who do not fit. Bit 69 of the rule flags: off before version 182.
    pub hunt_hidden: bool,
    /// Reloads and falling bodies are heard, and cries, voices and tiredness are the original's
    /// (`Sim::stock_ai_leftovers`). Bit 37 of the rule flags: off before version 129.
    pub stock_ai_leftovers: bool,
    /// A hostage takes fright at shots as the original's does: its near misses, fear, scream, startle and panic
    /// (`Sim::hostage_fright`). Bit 38 of the rule flags: off before version 130.
    pub hostage_fright: bool,
    /// A bullet stuns as the original's does, with or without armor, and a stunned or dazed man cannot shoot, throw,
    /// reload, change gun, work a door or device or climb (`Sim::bullet_stun`). Bit 39 of the rule flags: off before
    /// version 131.
    pub bullet_stun: bool,
    /// A following hostage that is given the way it was stuck on the time before backs out to a clear spot near it and
    /// goes on from there, where it stood for good (`Sim::hostage_backs_out`). Bit 40 of the rule flags: off before version 132.
    pub hostage_backs_out: bool,
    /// A wall stops the carried move of a ledge climb from its front side alone, on the level's wall strips where it has
    /// them (`Sim::climb_front`); before, from either side, on its faces. Bit 44 of the rule flags: off before version 136.
    pub climb_front: bool,
    /// A hostage who counts as an enemy is a sighting like an operative and is engaged on sight, and a terrorist gives up of
    /// his own accord again, by nothing left to use or by fear. Bit 43 of the rule flags: off before version 139.
    pub hostage_surrender: bool,
    /// Whom a terrorist fights and whom his gun is on are two choices, his team shares out the men it sees, and a threat
    /// slot refreshed is rewritten whole. Bit 47 of the rule flags: off before version 142.
    pub shared_targets: bool,
    /// A team keeping the pace of its slowest man (`Sim::team_pace`)
    pub team_pace: bool,
    /// Getting on and off a ladder as the original does (`Sim::ladder_motions`)
    pub ladder_motions: bool,
    /// Motions at the original's clock (`Sim::motion_clock`)
    pub motion_clock: bool,
    /// A hostage with nobody left to follow going back to his own team and to cover (`Sim::hostage_returns`)
    pub hostage_returns: bool,
    /// A hostage goes and climbs by the level's ledge strips (`Sim::hostage_strip_ways`). Bit 78 of the rule flags: off
    /// before version 191. Part of `wall_strips`.
    pub hostage_strip_ways: bool,
    /// A man between two walls closer together than his body walks out along them (`Sim::squeeze_out`)
    pub squeeze_out: bool,
    /// The idle life of the original's men: fidgets, the cigarette, the flask and talk
    pub idle_life: bool,
    /// With the elite team, Rainbow and terrorists alike see a man by whatever part of him shows, the top of his head
    /// included (`Sim::shown_parts`). Bit 45 of the rule flags: off before version 140.
    pub shown_parts: bool,
    /// The terrorists' numbers for the difficulty played (`Sim::elite_balance`), the setting `elite_balance` under the elite
    /// team: none when off. Bit 50 of the rule flags, the numbers after them in the header: off before version 145.
    /// par+: elite_balance
    pub elite_balance: Option<crate::sim::brain::balance::Balance>,
    /// One use works every linked leaf, a pressed leaf is busy a while, and a man ahead of a swinging leaf holds it
    /// (`Sim::double_doors`). Bit 41 of the rule flags: off before version 137.
    pub double_doors: bool,
    pub held_auto: bool,
    /// The original's AI fights on the move: by its team's mode at the sight of an enemy, walking at him and firing as it
    /// walks, keeping a glimpsed man, and going on through a wound that does not stun
    pub fight_on_the_move: bool,
    pub spread_by_gait: bool,
    /// A terrorist's bullet hits another terrorist as anyone else (`Sim::terrorist_crossfire`)
    pub terrorist_crossfire: bool,
    /// Nobody is seen whom the viewer's own bullet would not reach (`Sim::viewer_ray`)
    pub viewer_ray: bool,
    /// Under modern handling the quiet rifle rounds hit as the loud ones (`Sim::quiet_rifles`)
    pub quiet_rifles: bool,
    /// Under modern handling a hand frag reaches as a real one does (`Sim::real_frags`)
    pub real_frags: bool,
    /// Under modern handling shut doors stand against hand frags by what they are made of (`Sim::frag_doors`)
    pub frag_doors: bool,
    /// Under modern handling a hand frag kills near and throws fragments farther (`Sim::frag_fragments`)
    pub frag_fragments: bool,
    /// A terrorist's post is held as the game has it: the leader hands its spots and looks to his team (`Sim::terrorist_posts`)
    pub terrorist_posts: bool,
    /// A terrorist team's leader alone has its plan, and each later man walks behind the man in front (`Sim::team_follow`)
    pub team_follow: bool,
    /// A drop of over 175 is a fall: in the air nothing steers him, and the landing hurts and kills, for every man
    /// alike (`Sim::falls_hurt`). Bit 66 of the rule flags: off before version 179.
    pub falls_hurt: bool,
    /// The last rules of the original's AI: who yields at a post, the walk to cover after a near miss, the noise of a
    /// man's gear, who followers behind a captive follow. Bit 67 of the rule flags: off before version 180.
    pub stock_ai_rest: bool,
    /// A round is stopped by the faces of the rooms it flies through by their doorways, and by no others; a man's look goes by it.
    /// Bit 70 of the rule flags: off before version 183.
    pub round_rooms: bool,
    /// A timed condition of the mission still not met when its time is over loses it (`Sim::timed_goals`). Bit 73 of the
    /// rule flags: off before version 186.
    pub timed_goals: bool,
    /// A mission is won when a `SUCCESS` condition is met or every `PARTIAL_SUCCESS` one is; a failing link only marks;
    /// a hostage's look counts as being seen, and only an operative's kills are the team's (`Sim::mission_verdicts`).
    /// Bit 74 of the rule flags: off before version 187.
    pub mission_verdicts: bool,
    /// A grenade bounces by the material of the face it strikes, water and the landing of a fall
    /// sound (`Sim::small_sounds`). Bit 75 of the rule flags: off before version 188.
    pub small_sounds: bool,
    /// Under the spread by speed only a sprint blooms (`Sim::bloom_on_sprint`). Bit 76 of the rule flags: off before
    /// version 189.
    pub bloom_on_sprint: bool,
    /// A terrorist's legs and pace go by his gait, leg wounds and panic (`Sim::terrorist_legs`). Bit 77 of the rule
    /// flags: off before version 190.
    pub terrorist_legs: bool,
    /// What a blast does to a man's senses (`Sim::blast_senses`). Bit 79 of the rule flags: off before version 192
    pub blast_senses: bool,
    /// What a terrorist does when his enemy is gone, his team's zone triggers and an area patrol's stops
    /// (`Sim::lost_enemy_zones`). Bit 80 of the rule flags: off before version 193.
    pub lost_enemy_zones: bool,
    /// (`Sim::terrorist_climb`). Bit 81 of the rule flags: off before version 194.
    pub terrorist_climb: bool,
    /// A man behind a man who runs runs too
    /// (`Sim::followers_run`). Bit 82 of the rule flags: off before version 195.
    pub followers_run: bool,
    /// A man goes by the Stamina, Assault and Sniper of his own actor file (`Sim::own_stats`). Bit 86 of the rule
    /// flags: off before version 198.
    pub own_stats: bool,
    /// The trigger goes by the pull, burst and single shots of `Sim::trigger_rules`. Bit 87 of the rule flags: off
    /// before version 199.
    pub trigger_rules: bool,
    /// Reloads and changes of what is held last as their motions, and each magazine keeps its rounds (`Sim::
    /// reload_rules`). Bit 88 of the rule flags: off before version 200.
    pub reload_rules: bool,
    /// A busy man takes no ladder, climb or door, and on them, in the air or at work begins no reload or change (`Sim::hands_busy`). Bit 92 of the rule flags: off before version 204.
    pub hands_busy: bool,
    /// A man stepping aside backs on his backward legs, walkers who fire have their gait's own arms and a hostage walks
    /// Bored, panicking and backward on motions of his own (`Sim::yield_legs`). Bit 94 of the rule flags: off before
    /// version 206.
    pub yield_legs: bool,
    /// An objective's object is destroyed by bullets and blasts, and a vehicle's fuel explodes by the size of its model
    /// (`Sim::objective_objects`). Bit 96 of the rule flags: off before version 209.
    pub objective_objects: bool,
    /// (`Sim::object_links`). Bit 93 of the rule flags: off before version 211.
    pub object_links: bool,
    /// A man peeks by the original's keys, rate and way back (`Sim::peek_rules`). Bit 97 of the rule flags: off before version 213.
    pub peek_rules: bool,
    /// Rounds and eyes go through the gaps of the railings and barbed wire whose entry in the game's list forgets to say so
    /// (`CollisionWorld::rail_gaps`). Bit 98 of the rule flags: off before version 214.
    pub rail_gaps: bool,
    /// A man with a target, or who has just fired, keeps his gun up through a gesture he plays where he stands
    /// (`Sim::gesture_arms`). Bit 99 of the rule flags: off before version 215.
    pub gesture_arms: bool,
    /// A scope, water and a climb take the run or the speed away (`Sim::pace_rules`). Bit 90 of the rule flags: off before version 202.
    pub pace_rules: bool,
    /// A round goes on through a man and turns after what it goes through (`Sim::through_people`). Bit 91 of the rule flags: off before version 203.
    pub through_people: bool,
    /// A throw lasts by its motion, and the grenade leaves at that motion's release frame (`Sim::throw_motion`). Bit 89 of the rule flags: off before version 201.
    pub throw_motion: bool,
    /// A hostage follows the man in front by the follow step's own rules
    /// (`Sim::escort_follow`). Bit 83 of the rule flags: off before version 196.
    pub escort_follow: bool,
    /// A hostage who has closed up stays until the man is 225 off, moving or not
    /// (`Sim::hostages_hold_back`). Bit 85 of the rule flags: off before version 196.
    pub hostages_hold_back: bool,
    /// A use of a door waits for the motion of the man's arm before the leaf turns (`Sim::operating_door`). Bit 84
    /// of the rule flags: off before version 197.
    pub operating_door: bool,
    /// Under the modern handling, a gun's spread goes by how fast a man goes over the ground and moves smoothly to it.
    /// Bit 71 of the rule flags: off before version 184.
    pub bloom_by_speed: bool,
    /// The man played starts the mission tired, as his campaign's roster has him
    pub tired: bool,
    /// Automatic doors (`flag & 0x4`) are driven by MAP touchplates, keep "NONE" sounds silent,
    /// and refuse manual use, lockpick, breach and latch shots. Off before version 76.
    pub auto_doors: bool,
}

impl Default for Rules {
    /// As the settings start: every addition off, friendly fire on as in the original
    fn default() -> Rules {
        Rules { gesture_arms: false, rail_gaps: false, peek_rules: false, hostages_hold_back: false, escort_follow: false, followers_run: false, operating_door: false, own_stats: false, trigger_rules: false, throw_motion: false, pace_rules: false, through_people: false, hands_busy: false, yield_legs: false, objective_objects: false, object_links: false, reload_rules: false, climb: false, falls_hurt: false, stock_ai_rest: false, round_rooms: false, timed_goals: false, mission_verdicts: false, small_sounds: false, bloom_by_speed: false, bloom_on_sprint: false, terrorist_legs: false, blast_senses: false, lost_enemy_zones: false, terrorist_climb: false, body_clearance: false, motion_clock: false, ladder_motions: false, men_by_floor: false, viewer_ray: false, effective_flashes: false, lean_move: false, smoke_cloud: false, corpse_settle: false, friendly_fire: true, room_entry: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, player_bodies: false, ladder_run: false, start_modes: crate::sim::arms::StartModes::default(), free_doors: false, thrown_collision: false, rainbow_ai_elite: false, original_brain: false, analog_walk: false, smart_aim: false, terrorist_doors: false, fear_and_stealth: false, team_search: false, ladder_walls: false, plan_execution: false, aim_at_seen_part: false, difficulty_skills: false, armour_damage: false, heard_look: false, spaced_starts: false, scaled_starts: false, steady_follow: false, smooth_turns: false, insertion_facing: false, zone_box: false, rooms_fully_seen: false, walk_by_route: false, search_mend: false, ordered_search: false, safe_put_back: false, terrorist_barks: false, original_hearing: false, heard_reaction: false, original_terrorists: false, fear_reactions: false, hear_through_walls: false, walk_to_any_sound: false, room_centre_patrol: false, bored_body_notice: false, panic_to_cover: false, generated_cover: false, operative_sight: false, room_starts: false, node_height_starts: false, contact_return_fire: false, original_slopes: false, stair_floor_fix: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, falls_keep_storey: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, squeeze_out: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, gun_handling: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, door_destroyed: false, blast_rules: false, launched_rounds: false, doors_stop_blasts: false, debris_detail: 1, rainbow_deaths: false, object_shapes: false, fire_select: false, start_global: crate::sim::arms::StartPref::Inherit, hostage_flash: false, ledge_measure: false, link_floor: false, hostage_ladders: false, play_on: false, vehicles: false, vehicle_damage: false, climb_first: false, leaf_concealment: false, charge_rules: false, follow_floor: false, objects_break: false, map_objects: false, load_pace: false, chosen_ammo: false, file_starts: false, objects_fall: false, footsteps_heard: true, hunt_teams: false, hunt_hidden: false, stock_ai_leftovers: false, tired: false, hostage_fright: false, bullet_stun: false, hostage_backs_out: false, climb_front: false, shown_parts: false, elite_balance: None, hostage_surrender: false, shared_targets: false, double_doors: false, held_auto: false, fight_on_the_move: false, spread_by_gait: false, terrorist_crossfire: false, quiet_rifles: false, real_frags: false, frag_doors: false, frag_fragments: false, team_follow: false, terrorist_posts: false, idle_life: false, team_pace: false, hostage_returns: false, hostage_strip_ways: false }
    }
}

/// The settings of a game played alone that its rules read (`Rules::live`). Their default is the
/// settings as they start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveSettings {
    pub lean_move: bool,
    pub smoke_cloud: bool,
    pub friendly_fire: bool,
    /// The setting `team_room_entry`
    pub room_entry: bool,
    pub death_fall_speed: f32,
    pub modern_handling: bool,
    /// The setting `pad_analog_walk`
    pub analog_walk: bool,
    pub hear_through_walls: bool,
    pub walk_to_any_sound: bool,
    pub room_centre_patrol: bool,
    pub panic_to_cover: bool,
    pub hostage_flash: bool,
    pub effective_flashes: bool,
    pub start_modes: crate::sim::arms::StartModes,
    pub start_global: crate::sim::arms::StartPref,
    /// The setting `detail_level`
    pub detail_level: u8,
    /// The setting `doors_stop_blasts`
    pub doors_stop_blasts: bool,
    /// The setting `fluid_doors`
    /// par+: fluid_doors
    pub fluid_doors: bool,
    /// The setting `leaf_concealment`
    /// par+: leaf_concealment
    pub leaf_concealment: bool,
    /// The setting `body_clearance`
    /// par+: body_clearance
    pub body_clearance: bool,
    /// The setting `unlimited_practice`
    pub unlimited_practice: bool,
    /// The setting `footsteps_heard`
    pub footsteps_heard: bool,
    /// The setting `hunt_teams`
    pub hunt_teams: bool,
    /// The setting `hostages_hold_back`
    /// par+: hostages_hold_back
    pub hostages_hold_back: bool,
}

impl Default for LiveSettings {
    /// Each setting's own start value (the cvars' defaults; a test holds them to the settings')
    fn default() -> LiveSettings {
        LiveSettings {
            lean_move: false, smoke_cloud: false, friendly_fire: true, room_entry: false, death_fall_speed: 1.0, modern_handling: false, analog_walk: false,
            hear_through_walls: false, walk_to_any_sound: false, room_centre_patrol: false, panic_to_cover: false, hostage_flash: false, effective_flashes: false,
            start_modes: crate::sim::arms::StartModes::default(), start_global: crate::sim::arms::StartPref::Inherit,
            detail_level: 2,
            doors_stop_blasts: false,
            fluid_doors: false,
            leaf_concealment: false,
            body_clearance: true,
            unlimited_practice: false,
            footsteps_heard: false,
            hunt_teams: false,
            hostages_hold_back: true,
        }
    }
}

impl Rules {

    /// The rules a game played alone goes by with the settings `s`, the elite team on or not
    /// (`elite_team`, which frees the doors) and a test card's rules turned off (`rules_off`). The
    /// game's every frame and `rrlab campaign` both take them from here.
    pub fn live(s: &LiveSettings, elite_team: bool, rules_off: &[String]) -> Rules {
        Rules {
            tired: false,
            // Our old climb is no more: the ledge climb is on in every game
            climb: false,
            ledge_climb: live_ledge_climb(),
            lean_move: s.lean_move,
            smoke_cloud: s.smoke_cloud,
            // The two corpse settings are gone from the game; a recording that has one on still replays with it
            corpse_settle: false,
            corpse_clear: false,
            friendly_fire: s.friendly_fire,
            room_entry: s.room_entry,
            death_fall_speed: s.death_fall_speed,
            modern_handling: s.modern_handling,
            player_bodies: true,
            ladder_run: true,
            analog_walk: s.analog_walk,
            smart_aim: true,
            terrorist_doors: true,
            fear_and_stealth: !rules_off.iter().any(|r| r == "fear_and_stealth"),
            team_search: !rules_off.iter().any(|r| r == "team_search"),
            ladder_walls: live_ladder_walls(rules_off),
            plan_execution: live_plan_execution(rules_off),
            aim_at_seen_part: live_aim_at_seen_part(rules_off),
            difficulty_skills: live_difficulty_skills(rules_off),
            armour_damage: live_armour_damage(rules_off),
            heard_look: live_heard_look(rules_off),
            spaced_starts: live_spaced_starts(rules_off),
            scaled_starts: live_scaled_starts(rules_off),
            steady_follow: live_steady_follow(rules_off),
            smooth_turns: live_smooth_turns(rules_off),
            insertion_facing: live_insertion_facing(rules_off),
            zone_box: live_zone_box(rules_off),
            rooms_fully_seen: live_rooms_fully_seen(rules_off),
            walk_by_route: live_smooth_turns(rules_off),
            search_mend: live_search_mend(rules_off),
            ordered_search: live_ordered_search(rules_off),
            safe_put_back: live_safe_put_back(rules_off),
            terrorist_barks: live_terrorist_barks(),
            contact_return_fire: live_contact_return_fire(rules_off),
            original_hearing: live_original_hearing(rules_off),
            heard_reaction: live_heard_reaction(rules_off),
            original_terrorists: live_original_terrorists(rules_off),
            fear_reactions: live_fear_reactions(rules_off),
            // Added ways of play, each by its setting; those still without one
            // are off
            hear_through_walls: s.hear_through_walls,
            walk_to_any_sound: s.walk_to_any_sound,
            room_centre_patrol: s.room_centre_patrol,
            bored_body_notice: false,
            panic_to_cover: s.panic_to_cover,
            generated_cover: false,
            operative_sight: live_operative_sight(rules_off),
            room_starts: live_room_starts(rules_off),
            node_height_starts: live_node_height_starts(rules_off),
            original_slopes: live_original_slopes(),
            stair_floor_fix: live_stair_floor_fix(rules_off),
            lost_target: live_lost_target(),
            stun_reaction: live_stun_reaction(),
            leader_carries: live_leader_carries(),
            original_flash: live_original_flash(),
            hostage_flash: s.hostage_flash,
            effective_flashes: s.effective_flashes,
            ledge_measure: live_ledge_measure(),
            closed_head_aim: live_closed_head_aim(),
            hunt_roe: live_hunt_roe(rules_off),
            hostage_enemy: live_hostage_enemy(rules_off),
            hunt_holds: live_hunt_holds(rules_off),
            advance_retarget: live_advance_retarget(rules_off),
            radio_lines: live_radio_lines(rules_off),
            grenade_location: live_grenade_location(rules_off),
            walk_sweep: live_walk_sweep(rules_off),
            area_floors: live_area_floors(rules_off),
            fire_select: live_fire_select(rules_off),
            human_collision: live_human_collision(rules_off),
            gun_handling: live_gun_handling(rules_off),
            terrorist_pace: live_terrorist_pace(rules_off),
            tap_growth: live_tap_growth(rules_off),
            bullet_sight: live_bullet_sight(rules_off),
            open_leaves: live_open_leaves(rules_off),
            swing_axis: live_swing_axis(rules_off),
            wall_strips: live_wall_strips(rules_off),
            eye_heights: live_eye_heights(rules_off),
            sound_layers: live_sound_layers(rules_off),
            aim_reopens: live_aim_reopens(rules_off),
            shot_through_glass: live_shot_through_glass(rules_off),
            door_destroyed: live_door_destroyed(rules_off),
            debris_detail: s.detail_level,
            blast_rules: live_blast_rules(rules_off),
            launched_rounds: live_launched_rounds(rules_off),
            doors_stop_blasts: s.doors_stop_blasts && live_blast_rules(rules_off),
            rainbow_deaths: live_rainbow_deaths(rules_off),
            object_shapes: live_object_shapes(rules_off),
            hostage_ladders: live_hostage_ladders(rules_off),
            play_on: s.unlimited_practice,
            leaf_concealment: s.leaf_concealment,
            body_clearance: s.body_clearance,
            link_floor: live_link_floor(rules_off),
            vehicles: live_vehicles(rules_off),
            vehicle_damage: live_vehicle_damage(rules_off),
            climb_first: live_climb_first(rules_off),
            charge_rules: live_charge_rules(rules_off),
            follow_floor: live_follow_floor(rules_off),
            objects_break: live_objects_break(rules_off),
            map_objects: live_map_objects(rules_off),
            load_pace: live_load_pace(rules_off),
            chosen_ammo: live_chosen_ammo(rules_off),
            file_starts: live_file_starts(rules_off),
            objects_fall: live_objects_fall(rules_off),
            stock_ai_leftovers: live_stock_ai_leftovers(rules_off),
            hostage_fright: live_hostage_fright(rules_off),
            bullet_stun: live_bullet_stun(rules_off),
            hostage_backs_out: live_hostage_backs_out(rules_off),
            climb_front: live_climb_front(rules_off),
            hostage_surrender: live_hostage_surrender(rules_off),
            shared_targets: live_shared_targets(rules_off),
            team_pace: live_team_pace(rules_off),
            ladder_motions: live_ladder_motions(rules_off),
            motion_clock: live_motion_clock(rules_off),
            hostage_returns: live_hostage_returns(rules_off),
            hostage_strip_ways: live_hostage_strip_ways(rules_off),
            squeeze_out: live_squeeze_out(rules_off),
            idle_life: live_idle_life(rules_off),
            shown_parts: elite_team && live_shown_parts(rules_off),
            // Set for a game by `with_elite_balance`, which has the difficulty
            elite_balance: None,
            double_doors: live_double_doors(rules_off),
            held_auto: live_held_auto(rules_off),
            fight_on_the_move: live_fight_on_the_move(rules_off),
            spread_by_gait: live_spread_by_gait(rules_off),
            terrorist_crossfire: live_terrorist_crossfire(rules_off),
            viewer_ray: live_viewer_ray(rules_off),
            quiet_rifles: live_quiet_rifles(rules_off),
            real_frags: live_real_frags(rules_off),
            frag_doors: live_frag_doors(rules_off),
            frag_fragments: live_frag_fragments(rules_off),
            terrorist_posts: live_terrorist_posts(rules_off),
            team_follow: live_team_follow(rules_off),
            falls_hurt: live_falls_hurt(rules_off),
            stock_ai_rest: live_stock_ai_rest(rules_off),
            round_rooms: live_round_rooms(rules_off),
            timed_goals: live_timed_goals(rules_off),
            mission_verdicts: live_mission_verdicts(rules_off),
            small_sounds: live_small_sounds(rules_off),
            bloom_on_sprint: live_bloom_on_sprint(rules_off),
            terrorist_legs: live_terrorist_legs(rules_off),
            blast_senses: live_blast_senses(rules_off),
            lost_enemy_zones: live_lost_enemy_zones(rules_off),
            terrorist_climb: live_terrorist_climb(rules_off),
            followers_run: live_followers_run(rules_off),
            own_stats: live_own_stats(rules_off),
            trigger_rules: live_trigger_rules(rules_off),
            reload_rules: live_reload_rules(rules_off),
            hands_busy: live_hands_busy(rules_off),
            yield_legs: live_yield_legs(rules_off),
            objective_objects: live_objective_objects(rules_off),
            object_links: live_object_links(rules_off),
            peek_rules: live_peek_rules(rules_off),
            gesture_arms: live_gesture_arms(rules_off),
            rail_gaps: live_rail_gaps(rules_off),
            pace_rules: live_pace_rules(rules_off),
            through_people: live_through_people(rules_off),
            throw_motion: live_throw_motion(rules_off),
            escort_follow: live_escort_follow(rules_off),
            hostages_hold_back: s.hostages_hold_back && live_hostages_hold_back(rules_off),
            operating_door: live_operating_door(rules_off),
            bloom_by_speed: live_bloom_by_speed(rules_off),
            // A file without the area floors' rule has no flags to hold the setting
            footsteps_heard: s.footsteps_heard || !live_area_floors(rules_off),
            hunt_teams: s.hunt_teams && live_hunt_teams(rules_off),
            hunt_hidden: s.hunt_teams && live_hunt_teams(rules_off) && live_hunt_hidden(rules_off),
            fall_floor_room: live_fall_floor_room(),
            falls_keep_storey: live_falls_keep_storey(),
            men_by_floor: live_men_by_floor(),
            mission_plates: live_mission_plates(),
            plate_sets_off: live_plate_sets_off(),
            mission_sounds: live_mission_sounds(),
            fall_pace: live_fall_pace(),
            portal_lines: live_portal_lines(),
            door_sounds: live_door_sounds(),
            adoors_open: live_adoors_open(),
            glass_bounce: live_glass_bounce(),
            thrown_one_room: live_thrown_one_room(),
            pane_bullets: live_pane_bullets(),
            pane_blasts: live_pane_blasts(),
            door_glass: live_door_glass(),
            eye_rooms: live_eye_rooms(),
            locked_doors: live_locked_doors(),
            mission_objects: live_mission_objects(),
            weapon_zooms: live_weapon_zooms(),
            shot_one_room: live_shot_one_room(),
            zoom_steps: live_zoom_steps(),
            floor_bound: live_floor_bound(),
            hostage_leaf_wait: live_hostage_leaf_wait(),
            floor_stand_safe: live_floor_stand_safe(),
            hostage_follow: live_hostage_follow(),
            track_loops: live_track_loops(),
            plan_steps: live_plan_steps(),
            animated_doors: live_animated_doors(),
            plan_steps_more: live_plan_steps_more(),
            escort_sight: live_escort_sight(),
            team_zones: live_team_zones(),
            no_surrender: live_no_surrender(rules_off),
            body_rooms: live_body_rooms(),
            auto_doors: live_auto_doors(),
            thrown_collision: true,
            start_modes: s.start_modes,
            start_global: s.start_global,
            // The player's hand on a door (`Input::door`); the elite team frees them too (`apply`)
            free_doors: s.fluid_doors,
            rainbow_ai_elite: elite_team,
            original_brain: true,
        }
    }

    /// Puts the rules the sim keeps into `sim` (the team's own is the squad's)
    pub fn apply(&self, sim: &mut Sim) {
        sim.climb = self.climb;
        sim.lean_move = self.lean_move;
        sim.smoke_cloud = self.smoke_cloud;
        sim.corpse_settle = self.corpse_settle;
        sim.corpse_clear = self.corpse_clear;
        sim.friendly_fire = self.friendly_fire;
        sim.death_fall_speed = self.death_fall_speed;
        sim.modern_handling = self.modern_handling;
        sim.player_bodies = self.player_bodies;
        sim.ladder_run = self.ladder_run;
        // Doors are free for the elite team, and for a file of versions 17 and 18 that said so
        sim.free_doors = self.free_doors || self.rainbow_ai_elite;
        sim.thrown_collision = self.thrown_collision;
        sim.original_brain = self.original_brain;
        sim.analog_walk = self.analog_walk;
        sim.smart_aim = self.smart_aim;
        sim.terrorist_doors = self.terrorist_doors;
        sim.fear_and_stealth = self.fear_and_stealth;
        sim.team_search = self.team_search;
        sim.set_ladder_walls(self.ladder_walls);
        sim.plan_execution = self.plan_execution;
        sim.aim_at_seen_part = self.aim_at_seen_part;
        sim.armour_damage = self.armour_damage;
        sim.heard_look = self.heard_look;
        sim.steady_follow = self.steady_follow;
        sim.smooth_turns = self.smooth_turns;
        sim.rooms_fully_seen = self.rooms_fully_seen;
        sim.walk_by_route = self.walk_by_route && self.smooth_turns;
        sim.search_mend = self.search_mend && self.rooms_fully_seen;
        sim.ordered_search = self.ordered_search && sim.search_mend;
        sim.safe_put_back = self.safe_put_back && self.steady_follow;
        sim.terrorist_barks = self.terrorist_barks;
        sim.contact_return_fire = self.contact_return_fire && self.team_search;
        sim.original_hearing = self.original_hearing;
        sim.heard_reaction = self.heard_reaction;
        sim.original_terrorists = self.original_terrorists;
        sim.fear_reactions = self.fear_reactions;
        sim.hear_through_walls = self.hear_through_walls;
        sim.walk_to_any_sound = self.walk_to_any_sound;
        sim.room_centre_patrol = self.room_centre_patrol;
        sim.bored_body_notice = self.bored_body_notice;
        sim.panic_to_cover = self.panic_to_cover;
        sim.generated_cover = self.generated_cover;
        sim.operative_sight = self.operative_sight;
        sim.room_starts = self.room_starts;
        sim.set_original_slopes(self.original_slopes);
        sim.set_stair_floor_fix(self.stair_floor_fix && self.room_starts);
        sim.lost_target = self.lost_target;
        sim.ledge_climb = self.ledge_climb;
        sim.ledge_measure = self.ledge_measure && self.ledge_climb;
        sim.stun_reaction = self.stun_reaction;
        sim.leader_carries = self.leader_carries;
        sim.original_flash = self.original_flash;
        sim.hostage_flash = self.hostage_flash && self.original_flash;
        sim.effective_flashes = self.effective_flashes && self.stun_reaction;
        sim.fall_floor_room = self.fall_floor_room;
        sim.falls_keep_storey = self.falls_keep_storey;
        sim.men_by_floor = self.men_by_floor;
        sim.mission_plates = self.mission_plates;
        sim.plate_sets_off = self.plate_sets_off;
        sim.mission_sounds = self.mission_sounds;
        sim.fall_pace = self.fall_pace;
        sim.portal_lines = self.portal_lines;
        sim.door_sounds = self.door_sounds;
        sim.adoors_open = self.adoors_open;
        sim.glass_bounce = self.glass_bounce;
        sim.thrown_one_room = self.thrown_one_room;
        sim.pane_bullets = self.pane_bullets;
        sim.pane_blasts = self.pane_blasts;
        sim.door_glass = self.door_glass;
        sim.eye_rooms = self.eye_rooms;
        sim.locked_doors = self.locked_doors;
        sim.mission_objects = self.mission_objects;
        sim.weapon_zooms = self.weapon_zooms;
        sim.shot_one_room = self.shot_one_room;
        sim.zoom_steps = self.zoom_steps;
        sim.set_floor_bound(self.floor_bound);
        sim.hostage_leaf_wait = self.hostage_leaf_wait;
        sim.floor_stand_safe = self.floor_stand_safe;
        sim.hostage_follow = self.hostage_follow;
        sim.track_loops = self.track_loops;
        sim.plan_steps = self.plan_steps;
        sim.animated_doors = self.animated_doors;
        sim.plan_steps_more = self.plan_steps_more;
        sim.escort_sight = self.escort_sight;
        sim.team_zones = self.team_zones;
        sim.no_surrender = self.no_surrender;
        sim.body_rooms = self.body_rooms;
        sim.closed_head_aim = self.closed_head_aim;
        sim.hostage_enemy = self.hostage_enemy;
        sim.hunt_holds = self.hunt_holds;
        sim.advance_retarget = self.advance_retarget;
        sim.radio_lines = self.radio_lines;
        sim.grenade_location = self.grenade_location;
        sim.walk_sweep = self.walk_sweep;
        sim.area_floors = self.area_floors;
        sim.fire_select = self.fire_select;
        sim.human_collision = self.human_collision;
        sim.gun_handling = self.gun_handling;
        sim.terrorist_pace = self.terrorist_pace;
        sim.tap_growth = self.tap_growth;
        sim.bullet_sight = self.bullet_sight;
        sim.open_leaves = self.open_leaves;
        sim.set_swing_axis(self.swing_axis);
        sim.wall_strips = self.wall_strips;
        sim.set_eye_heights(self.eye_heights);
        sim.set_sound_layers(self.sound_layers);
        sim.aim_reopens = self.aim_reopens;
        sim.shot_through_glass = self.shot_through_glass;
        sim.door_destroyed = self.door_destroyed;
        sim.blast_rules = self.blast_rules;
        sim.set_launched_rounds(self.launched_rounds && self.blast_rules);
        sim.doors_stop_blasts = self.doors_stop_blasts && self.blast_rules;
        sim.footsteps_heard = self.footsteps_heard;
        sim.stock_ai_leftovers = self.stock_ai_leftovers;
        sim.hostage_fright = self.hostage_fright;
        sim.bullet_stun = self.bullet_stun;
        sim.hostage_backs_out = self.hostage_backs_out;
        sim.climb_front = self.climb_front;
        sim.hostage_surrender = self.hostage_surrender;
        sim.shared_targets = self.shared_targets;
        sim.team_pace = self.team_pace;
        sim.ladder_motions = self.ladder_motions;
        sim.motion_clock = self.motion_clock;
        sim.hostage_returns = self.hostage_returns;
        sim.hostage_strip_ways = self.hostage_strip_ways;
        sim.squeeze_out = self.squeeze_out;
        sim.idle_life = self.idle_life;
        sim.shown_parts = self.shown_parts;
        sim.elite_balance = self.elite_balance;
        sim.double_doors = self.double_doors;
        sim.held_auto = self.held_auto;
        sim.fight_on_the_move = self.fight_on_the_move;
        sim.spread_by_gait = self.spread_by_gait;
        sim.terrorist_crossfire = self.terrorist_crossfire;
        sim.viewer_ray = self.viewer_ray;
        sim.quiet_rifles = self.quiet_rifles;
        sim.real_frags = self.real_frags;
        sim.frag_doors = self.frag_doors;
        sim.frag_fragments = self.frag_fragments;
        sim.terrorist_posts = self.terrorist_posts;
        sim.team_follow = self.team_follow;
        sim.falls_hurt = self.falls_hurt;
        sim.stock_ai_rest = self.stock_ai_rest;
        sim.round_rooms = self.round_rooms;
        sim.timed_goals = self.timed_goals;
        sim.mission_verdicts = self.mission_verdicts;
        sim.small_sounds = self.small_sounds;
        sim.bloom_on_sprint = self.bloom_on_sprint;
        sim.terrorist_legs = self.terrorist_legs;
        sim.blast_senses = self.blast_senses;
        sim.lost_enemy_zones = self.lost_enemy_zones;
        sim.terrorist_climb = self.terrorist_climb;
        sim.followers_run = self.followers_run;
        sim.own_stats = self.own_stats;
        sim.trigger_rules = self.trigger_rules;
        sim.reload_rules = self.reload_rules;
        sim.hands_busy = self.hands_busy;
        sim.yield_legs = self.yield_legs;
        sim.objective_objects = self.objective_objects;
        sim.object_links = self.object_links;
        sim.peek_rules = self.peek_rules;
        sim.gesture_arms = self.gesture_arms;
        sim.world.rail_gaps = self.rail_gaps;
        sim.pace_rules = self.pace_rules;
        sim.through_people = self.through_people;
        sim.throw_motion = self.throw_motion;
        sim.escort_follow = self.escort_follow;
        sim.hostages_hold_back = self.hostages_hold_back;
        sim.operating_door = self.operating_door;
        sim.bloom_by_speed = self.bloom_by_speed;
        sim.debris_count = crate::debris::COUNTS[usize::from(self.debris_detail.min(2))];
        sim.rainbow_deaths = self.rainbow_deaths;
        sim.object_shapes = self.object_shapes;
        sim.link_floor = self.link_floor;
        sim.hostage_ladders = self.hostage_ladders && self.wall_strips;
        sim.play_on = self.play_on;
        sim.set_leaf_concealment(self.leaf_concealment);
        sim.body_clearance = self.body_clearance;
        sim.set_vehicle_rule(self.vehicles);
        sim.set_vehicle_damage_rule(self.vehicle_damage);
        sim.climb_first = self.climb_first;
        sim.charge_rules = self.charge_rules;
        sim.follow_floor = self.follow_floor && self.area_floors;
        sim.objects_break = self.objects_break;
        sim.set_map_objects(self.map_objects);
        sim.load_pace = self.load_pace;
        sim.chosen_ammo = self.chosen_ammo;
        sim.file_starts = self.file_starts;
        sim.objects_fall = self.objects_fall;
        sim.hunt_teams = self.hunt_teams;
        sim.hunt_hidden = self.hunt_hidden;
        sim.auto_doors = self.auto_doors;
        sim.set_start_global(self.start_global);
        sim.set_start_modes(self.start_modes);
    }

    /// The switches in a byte; `free_doors` is its top bit (see `FREE_DOORS_BIT`) and
    /// `thrown_collision` the one under it
    fn bits(&self) -> u8 {
        [self.climb, self.lean_move, self.smoke_cloud, self.corpse_settle, self.friendly_fire, self.room_entry]
            .iter().enumerate().fold(0, |b, (k, &on)| b | (on as u8) << k) | (self.free_doors as u8) << FREE_DOORS_BIT
            | (self.thrown_collision as u8) << THROWN_COLLISION_BIT
    }

    /// The switches `bits` keeps but `free_doors` and `thrown_collision`, which only versions 17
    /// and 18 on have; the fall speed
    /// and the handling at their defaults
    fn from_bits(b: u8) -> Rules {
        let on = |k: u8| b & (1 << k) != 0;
        Rules { climb: on(0), lean_move: on(1), smoke_cloud: on(2), corpse_settle: on(3), friendly_fire: on(4), room_entry: on(5), player_bodies: false, ..Rules::default() }
    }

    /// The rules `for_frame` gives now, read without changing anything (a recorder that has not
    /// begun still takes the `live` ones, as its first frame will)
    pub fn in_force(playback: Option<&Playback>, recorder: Option<&Recorder>, live: Rules) -> Rules {
        match (playback, recorder) {
            (Some(p), _) => p.header().rules,
            (None, Some(r)) if r.ticks() > 0 => r.rec.header.rules,
            _ => live,
        }
    }

    /// The rules a game played alone goes by this frame: a recording's own when one plays back;
    /// while one is made, the `live` settings as they were when it began, which it keeps; else
    /// the `live` settings
    pub fn for_frame(playback: Option<&Playback>, recorder: Option<&mut Recorder>, live: Rules) -> Rules {
        match (playback, recorder) {
            (Some(p), _) => p.header().rules,
            (None, Some(r)) => {
                if r.ticks() == 0 {
                    // Whether the man played is tired is the game's, not a setting's: it was set as he was dealt
                    let tired = r.rec.header.rules.tired && live.stock_ai_leftovers;
                    r.rec.header.rules = Rules { tired, ..live };
                }
                r.rec.header.rules
            }
            (None, None) => live,
        }
    }

    /// These rules with the terrorists' numbers for `difficulty` where the setting `elite_balance`, at `setting`, has them
    pub fn with_elite_balance(self, setting: &str, difficulty: Difficulty, rules_off: &[String]) -> Rules {
        let on = self.rainbow_ai_elite && self.area_floors && live_elite_balance(rules_off);
        Rules { elite_balance: on.then(|| crate::sim::brain::balance::for_setting(setting, difficulty)).flatten(), ..self }
    }

    /// Whether a file can keep these rules. The rules that have no bit are kept by the file's version alone, each on
    /// from its own version: a game with a later one on and an earlier one off (the hunt's drawn rules of engagement
    /// without the closed head aim, the hostage rule without the hunt's, the hunt step's rule without the hostage rule, the
    /// remembered-threat rule without the hunt step's, the radio's lines without the remembered-threat rule, the
    /// GrenadeLocation rule without the radio's lines, the walk sweep's rule without the GrenadeLocation rule, the area floors'
    /// rule without the walk sweep's, the fire mode's rule without the area floors') has no
    /// version, and is never recorded.
    pub fn storable(&self) -> bool {
        !(self.hunt_roe && !self.closed_head_aim) && !(self.hostage_enemy && !self.hunt_roe) && !(self.hunt_holds && !self.hostage_enemy)
            && !(self.advance_retarget && !self.hunt_holds)
            && !(self.radio_lines && !self.advance_retarget)
            && !(self.grenade_location && !self.radio_lines)
            && !(self.walk_sweep && !self.grenade_location)
            && !(self.area_floors && !self.walk_sweep)
            && !(self.fire_select && !self.area_floors)
            && !(self.gun_handling && !self.area_floors)
            && !(self.human_collision && !self.area_floors)
            && !(self.terrorist_pace && !self.area_floors)
            && !(self.hunt_teams && !self.area_floors)
            && !(self.hunt_hidden && !self.hunt_teams)
            && !(self.tap_growth && !self.area_floors)
            && !(self.bullet_sight && !self.area_floors)
            && !(self.open_leaves && !self.area_floors)
            && !(self.swing_axis && !self.area_floors)
            && !(self.wall_strips && !self.area_floors)
            && !(self.eye_heights && !self.area_floors)
            && !(self.sound_layers && !self.area_floors)
            && !(self.aim_reopens && !self.area_floors)
            && !(self.shot_through_glass && !self.area_floors)
            && !(self.door_destroyed && !self.area_floors)
            && !(self.blast_rules && !self.area_floors)
            && !(self.launched_rounds && !self.blast_rules)
            && !(self.doors_stop_blasts && !self.blast_rules)
            && !(!self.footsteps_heard && !self.area_floors)
            && !(self.stock_ai_leftovers && !self.area_floors)
            && !(self.tired && !self.stock_ai_leftovers)
            && !(self.hostage_fright && !self.area_floors)
            && !(self.bullet_stun && !(self.area_floors && self.stun_reaction))
            && !(self.hostage_backs_out && !self.area_floors)
            && !(self.climb_front && !self.area_floors)
            && !(self.hostage_surrender && !(self.area_floors && !self.no_surrender))
            && !(self.shared_targets && !self.area_floors)
            && !(self.team_pace && !(self.area_floors))
            && !(self.ladder_motions && !self.area_floors)
            && !(self.motion_clock && !self.area_floors)
            && !(self.hostage_returns && !(self.area_floors && self.hostage_fright))
            && !(self.shown_parts && !(self.area_floors && self.rainbow_ai_elite))
            && !(self.double_doors && !self.area_floors)
            && !(self.elite_balance.is_some() && !(self.area_floors && self.rainbow_ai_elite))
            && !(self.held_auto && !self.area_floors)
            && !(self.fight_on_the_move && !self.area_floors)
            && !(self.spread_by_gait && !self.area_floors)
            && !(self.terrorist_crossfire && !self.area_floors)
            && !(self.squeeze_out && !self.wall_strips)
            && !(self.viewer_ray && !self.area_floors)
            && !(self.quiet_rifles && !self.area_floors)
            && !(self.real_frags && !self.area_floors)
            && !(self.frag_doors && !self.real_frags)
            && !(self.frag_fragments && !self.real_frags)
            && !(self.terrorist_posts && !self.area_floors)
            && !(self.team_follow && !self.area_floors)
            && !(self.falls_hurt && !self.area_floors)
            && !(self.stock_ai_rest && !self.area_floors)
            && !(self.round_rooms && !self.area_floors)
            && !(self.timed_goals && !self.area_floors)
            && !(self.mission_verdicts && !self.area_floors)
            && !(self.small_sounds && !self.area_floors)
            && !(self.bloom_on_sprint && !self.bloom_by_speed)
            && !(self.terrorist_legs && !self.terrorist_pace)
            && !(self.hostage_strip_ways && !self.wall_strips)
            && !(self.blast_senses && !(self.blast_rules && self.bullet_stun))
            && !(self.lost_enemy_zones && !self.area_floors)
            && !(self.terrorist_climb && !(self.area_floors && self.wall_strips))
            && !(self.bloom_by_speed && !self.area_floors)
            && !(self.rainbow_deaths && !self.area_floors)
            && !(self.object_shapes && !self.area_floors)
            && !(self.link_floor && !self.area_floors)
            && !(self.hostage_ladders && !self.wall_strips)
            && !(self.follow_floor && !self.area_floors)
    }
}

/// Writes the terrorists' numbers by difficulty (`Rules::elite_balance`), five floats
pub(crate) fn put_balance(w: &mut Writer, b: crate::sim::brain::balance::Balance) {
    for v in [b.notice, b.reaction, b.spread, b.near, b.settle] {
        w.f32(v);
    }
}

/// The most a file's terrorist numbers may be: a time in seconds, the first-shot spread's factor, a distance in units
const BALANCE_SECONDS: f32 = 5.0;
const BALANCE_SPREAD: f32 = 10.0;
const BALANCE_NEAR: f32 = 100_000.0;

/// Reads what `put_balance` wrote
pub(crate) fn take_balance(r: &mut Reader) -> Result<crate::sim::brain::balance::Balance> {
    let [notice, reaction, spread, near, settle] = [r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?];
    // Numbers outside these would leave a man never noticed or never fired at, or a shot with no direction
    let times = 0.0..=BALANCE_SECONDS;
    ensure!(times.contains(&notice) && times.contains(&reaction) && times.contains(&settle) && settle > 0.0
        && (1.0..=BALANCE_SPREAD).contains(&spread) && (0.0..=BALANCE_NEAR).contains(&near),
        "terrorist numbers of {notice}, {reaction}, {spread}, {near}, {settle}");
    Ok(crate::sim::brain::balance::Balance { notice, reaction, spread, near, settle })
}

fn difficulty_code(d: Difficulty) -> u8 {
    match d {
        Difficulty::Easy => 0,
        Difficulty::Medium => 1,
        Difficulty::Hard => 2,
    }
}

/// A game: how it began, what the player did each tick, and checksums to check a replay by
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    /// The version of the file it was read from (`VERSION` for one made now): it is written again as that, so that a
    /// tape's rules do not change with a round trip. Not the header's own: the rules it decoded are.
    pub version: u8,
    pub header: Header,
    pub inputs: Vec<Input>,
    /// (ticks run, checksum of the sim after them)
    pub checks: Vec<(u32, u64)>,
    /// With the radio's lines on, the hash of the lengths of the radio lines it was played with
    /// (`terrorist::more::RadioFiles::hash`): it plays back only with the same. Kept from version 100.
    pub radio: Option<u64>,
}

/// Where a replay stopped matching the recording
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desync {
    pub tick: u32,
    pub recorded: u64,
    pub found: u64,
}

impl std::fmt::Display for Desync {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the game stopped matching the recording at tick {} (checksum {:016x}, recorded {:016x})", self.tick, self.found, self.recorded)
    }
}

impl std::error::Error for Desync {}

/// Version 5 stored 8 for the demo room's default, which means no cap
fn npcs_from_v5(map: &str, npcs: u32) -> u32 {
    if map == "demo" && npcs as usize == crate::demo::MAX_NPCS { u32::MAX } else { npcs }
}

impl Recording {
    /// Play every input into a sim that was set up from the header, checking the checksums.
    /// Returns where it first stopped matching, if it did.
    pub fn replay(&self, sim: &mut Sim) -> Result<(), Desync> {
        let mut playback = Playback::new(self.clone());
        while let Some(input) = playback.next_input() {
            sim.tick(&[input], TICK);
            if let Some(d) = playback.after_tick(sim) {
                return Err(d);
            }
        }
        match playback.desync() {
            Some(d) => Err(d),
            None => Ok(()),
        }
    }

    /// The file's bytes in the version it was read in. Fails for a file of a version before 42, whose layout this does
    /// not write: writing it as a later version would change its rules.
    pub fn try_to_bytes(&self) -> Result<Vec<u8>> {
        // A cap that counts the player's point is only meaningful in version 5
        if !self.header.cap_counts_player {
            ensure!(self.version >= STAND_INS_FROM, "a version {} recording cannot be written again: its layout is no longer written", self.version);
            ensure!(self.header.rules.storable(), "a recording with a rule kept by its version on and an earlier one off has no version to be written as");
        }
        // The rules with a bit of their own are kept by the header of version 104 and after: a file written lower than that, a version 5
        // one included, would lose them
        let written = if self.header.cap_counts_player { 5 } else { self.written_version() };
        ensure!(RuleFlags::of(&self.header.rules).bits() == 0 || written >= RULE_FLAGS_FROM, "a recording with a rule that has a rule flag cannot be written as version {written}: the flags come with version {RULE_FLAGS_FROM}");
        ensure!(written >= WIDE_FLAGS_FROM || u32::try_from(RuleFlags::of(&self.header.rules).bits()).is_ok(), "a recording with a rule whose flag is above bit 31 cannot be written as version {written}: the wide flags come with version {WIDE_FLAGS_FROM}");
        ensure!(written >= TWO_WORDS_FROM || u64::try_from(RuleFlags::of(&self.header.rules).bits()).is_ok(), "a recording with a rule whose flag is in the second word cannot be written as version {written}: that comes with version {TWO_WORDS_FROM}");
        Ok(self.bytes())
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.try_to_bytes().expect("a recording of a version this writes")
    }

    /// The version a file with these rules is written as: the version it was read in (or this build's), brought down to the
    /// earliest that lacks a rule kept by its version that is off (the layout is the same). The rules with a bit of their own
    /// need the flags of version 104 and are not lowered by it.
    fn written_version(&self) -> u8 {
        let version = self.version.min(VERSION);
        let version = if self.header.rules.body_rooms { version } else { version.min(BODY_ROOMS_FROM - 1) };
        let version = if self.header.rules.closed_head_aim { version } else { version.min(CLOSED_HEAD_AIM_FROM - 1) };
        // and one without a hunt's drawn rules of engagement at most version 95, one without the hostage rule at most 96,
        // one without the hunt step's rule at most 97, one without the remembered-threat rule at most 98, one without the radio's lines at most 99,
        // one without the GrenadeLocation rule at most 100, one without the walk sweep's rule at most 101
        let version = if self.header.rules.hunt_roe { version } else { version.min(HUNT_ROE_FROM - 1) };
        let version = if self.header.rules.hostage_enemy { version } else { version.min(HOSTAGE_ENEMY_FROM - 1) };
        let version = if self.header.rules.hunt_holds { version } else { version.min(HUNT_HOLDS_FROM - 1) };
        let version = if self.header.rules.advance_retarget { version } else { version.min(ADVANCE_RETARGET_FROM - 1) };
        let version = if self.header.rules.radio_lines { version } else { version.min(RADIO_LINES_FROM - 1) };
        let version = if self.header.rules.grenade_location { version } else { version.min(GRENADE_LOCATION_FROM - 1) };
        let version = if self.header.rules.walk_sweep { version } else { version.min(WALK_SWEEP_FROM - 1) };
        // and one without the area floors' rule at most 102
        let version = if self.header.rules.area_floors { version } else { version.min(WALK_SWEEP_FROM) };
        version
    }

    fn bytes(&self) -> Vec<u8> {
        let mut w = Writer(Vec::new());
        // A file is written as the version it was read in; one whose rule of walking against a body's own rooms is off
        // is at most version 93, and one whose closed head aim is off at most 94 (the layout is the same), as it would
        // else be read with the rule on
        let magic = if self.header.cap_counts_player {
            *MAGIC_V5
        } else {
            let mut m = *MAGIC;
            m[MAGIC.len() - 1] = self.written_version();
            m
        };
        w.0.extend_from_slice(&magic);
        let h = &self.header;
        w.string(&h.build);
        // Only a header with no MAP file of its own has a later game's level after it. One written as a version from before
        // there were such levels (for a rule that is off) says so in the map's place.
        let later = h.later.as_ref().filter(|_| h.map.is_empty());
        let marked = later.is_some() && magic[MAGIC.len() - 1] < LATER_LEVEL_FROM;
        w.string(if marked { LATER_MARK } else { &h.map });
        if let Some(later) = later {
            w.string(&later.game);
            w.u32(later.mods.len() as u32);
            later.mods.iter().for_each(|m| w.string(m));
            w.string(&later.map.to_string_lossy());
        }
        w.u32(h.npcs);
        w.opt_u32(h.own_spawn);
        h.camera.iter().for_each(|&c| w.f32(c));
        w.f32(h.yaw);
        w.f32(h.pitch);
        w.u64(h.seed);
        w.u32(h.magazine);
        w.u32(h.ammo);
        w.u32(h.reserve);
        w.u32(h.grenades);
        w.f32(h.speed_scale);
        w.u8(h.culling as u8);
        w.opt_f32(h.doors_open);
        w.string(&h.model);
        w.u8(h.no_models as u8);
        w.opt_f32(h.model_yaw);
        w.string(h.actor.as_deref().unwrap_or(""));
        w.u8(h.actor.is_some() as u8);
        w.string(h.mission.as_deref().unwrap_or(""));
        w.u8(h.god as u8);
        // Version 5 files end the header there
        if !h.cap_counts_player {
            w.u8(difficulty_code(h.difficulty));
            w.u8(h.rules.bits());
            w.f32(h.rules.death_fall_speed);
            w.u8(h.rules.modern_handling as u8);
            w.u8(h.rules.corpse_clear as u8);
            w.opt_u32(h.terrorists);
            w.u32(h.hunt.safe_metres);
            w.u8(h.hunt.uncapped as u8);
            // With the rule the first byte also holds the option itself, over the row's code; without it a safety is the fastest
            // as the older builds read it
            for (k, p) in h.rules.start_modes.0.into_iter().enumerate() {
                let p = if !h.rules.fire_select && p == crate::sim::arms::StartPref::Safety { crate::sim::arms::StartPref::Inherit } else { p };
                w.u8(p as u8 | if k == 0 && h.rules.fire_select { (h.rules.start_global as u8) << 4 } else { 0 });
            }
            w.u8(h.rules.player_bodies as u8);
            w.u8(h.rules.ladder_run as u8 | (h.rules.hostage_flash as u8) << HOSTAGE_FLASH_BIT | (h.rules.effective_flashes as u8) << EFFECTIVE_FLASHES_BIT);
            w.u8(h.rules.rainbow_ai_elite as u8 | (h.rules.original_brain as u8) << 1 | (h.rules.analog_walk as u8) << 2 | (h.rules.smart_aim as u8) << 3 | (h.rules.terrorist_doors as u8) << 4 | (h.rules.fear_and_stealth as u8) << 5 | (h.rules.team_search as u8) << 6 | (h.rules.ladder_walls as u8) << 7);
            w.u8((h.rules.plan_execution as u8) << PLAN_EXECUTION_BIT | (h.rules.aim_at_seen_part as u8) << AIM_AT_SEEN_PART_BIT | (h.rules.difficulty_skills as u8) << DIFFICULTY_SKILLS_BIT | (h.rules.armour_damage as u8) << ARMOUR_DAMAGE_BIT
                | (h.rules.original_hearing as u8) << ORIGINAL_HEARING_BIT | (h.rules.heard_reaction as u8) << HEARD_REACTION_BIT
                | (h.rules.original_terrorists as u8) << ORIGINAL_TERRORISTS_BIT | (h.rules.fear_reactions as u8) << FEAR_REACTIONS_BIT);
            w.u8((h.rules.heard_look as u8) << HEARD_LOOK_BIT | (h.rules.spaced_starts as u8) << SPACED_STARTS_BIT | (h.rules.scaled_starts as u8) << SCALED_STARTS_BIT | (h.rules.steady_follow as u8) << STEADY_FOLLOW_BIT | (h.rules.smooth_turns as u8) << SMOOTH_TURNS_BIT | (h.rules.insertion_facing as u8) << INSERTION_FACING_BIT | (h.rules.zone_box as u8) << ZONE_BOX_BIT | (h.rules.rooms_fully_seen as u8) << ROOMS_FULLY_SEEN_BIT);
            let r = &h.rules;
            w.u8((r.hear_through_walls as u8) << HEAR_THROUGH_WALLS_BIT | (r.walk_to_any_sound as u8) << WALK_TO_ANY_SOUND_BIT
                | (r.room_centre_patrol as u8) << ROOM_CENTRE_PATROL_BIT | (r.bored_body_notice as u8) << BORED_BODY_NOTICE_BIT
                | (r.panic_to_cover as u8) << PANIC_TO_COVER_BIT | (r.generated_cover as u8) << GENERATED_COVER_BIT | (r.operative_sight as u8) << OPERATIVE_SIGHT_BIT
                | (r.room_starts as u8) << ROOM_STARTS_BIT);
            // From version 104 the rule flags end the header
            if magic[MAGIC.len() - 1] >= RULE_FLAGS_FROM {
                RuleFlags::put_word(&mut w, RuleFlags::of(&r).bits(), RuleFlags::len_in(magic[MAGIC.len() - 1]));
            }
            // From version 145 the numbers of the terrorists by difficulty, where their bit is set
            if let Some(balance) = r.elite_balance.filter(|_| magic[MAGIC.len() - 1] >= ELITE_BALANCE_FROM) {
                put_balance(&mut w, balance);
            }
        }

        w.u32(self.inputs.len() as u32);
        let mut before = Before::default();
        for i in &self.inputs {
            w.input(i, &mut before);
        }
        w.u32(self.checks.len() as u32);
        for &(tick, sum) in &self.checks {
            w.u32(tick);
            w.u64(sum);
        }
        // From version 100, the hash of the radio lines' lengths the game was played with, when it ran them: the file's
        // last 8 bytes
        if let Some(hash) = self.radio.filter(|_| magic != *MAGIC_V5 && magic[MAGIC.len() - 1] >= RADIO_LINES_FROM) {
            w.u64(hash);
        }
        w.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Recording> {
        let mut r = Reader { bytes, at: 0 };
        let magic = r.take(MAGIC.len())?;
        let version = magic[MAGIC.len() - 1];
        ensure!(magic[..MAGIC.len() - 1] == MAGIC[..MAGIC.len() - 1] && (magic == MAGIC || OLDER.contains(&version)), "not a recording (or one from another version)");
        let v5 = magic == MAGIC_V5;
        let build = r.string()?;
        let mut map = r.string()?;
        let marked = map == LATER_MARK;
        if marked {
            map.clear();
        }
        let later = if marked || (map.is_empty() && version >= LATER_LEVEL_FROM) {
            let game = r.string()?;
            let mods = (0..r.u32()?).map(|_| r.string()).collect::<Result<_>>()?;
            Some(LevelSource { game, mods, map: r.string()?.into() })
        } else {
            None
        };
        let mut npcs = r.u32()?;
        let own_spawn = r.opt_u32()?;
        let cap_counts_player = v5 && npcs_from_v5(&map, npcs) != u32::MAX;
        if v5 {
            npcs = npcs_from_v5(&map, npcs);
        }
        let camera = [r.f32()?, r.f32()?, r.f32()?];
        let (yaw, pitch) = (r.f32()?, r.f32()?);
        let seed = r.u64()?;
        let (magazine, ammo, reserve, grenades) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
        let speed_scale = r.f32()?;
        let culling = r.u8()? != 0;
        let doors_open = r.opt_f32()?;
        let model = r.string()?;
        let no_models = r.u8()? != 0;
        let model_yaw = r.opt_f32()?;
        let actor_name = r.string()?;
        let actor = (r.u8()? != 0).then_some(actor_name);
        let mission = Some(r.string()?).filter(|m| !m.is_empty());
        let god = r.u8()? != 0;
        // Version 5 kept neither: the game was played at the difficulty asked for and the rules
        // the settings had then, which are not known
        let (difficulty, rules) = if v5 {
            (Difficulty::Medium, Rules::default())
        } else {
            let difficulty = match r.u8()? {
                0 => Difficulty::Easy,
                1 => Difficulty::Medium,
                2 => Difficulty::Hard,
                d => anyhow::bail!("no such difficulty as {d}"),
            };
            let bits = r.u8()?;
            let mut rules = Rules::from_bits(bits);
            // Before version 17 no door stopped part open
            if version >= 17 {
                rules.free_doors = bits & (1 << FREE_DOORS_BIT) != 0;
            }
            // Before version 18 a grenade met only what was solid around the players
            if version >= 18 {
                rules.thrown_collision = bits & (1 << THROWN_COLLISION_BIT) != 0;
            }
            // Version 7 had no fall speed: terrorists fell at their motions' own pace
            if version >= 8 {
                rules.death_fall_speed = r.f32()?;
                ensure!(rules.death_fall_speed.is_finite() && rules.death_fall_speed > 0.0, "a death fall speed of {}", rules.death_fall_speed);
            }
            // Before version 10 there was no handling: guns handled as their files have them
            if version >= 10 {
                rules.modern_handling = match r.u8()? {
                    0 => false,
                    1 => true,
                    h => anyhow::bail!("no such handling as {h}"),
                };
            }
            // Before version 11 there was no corpse_clear: bodies fell as the original lays them
            if version >= 11 {
                rules.corpse_clear = match r.u8()? {
                    0 => false,
                    1 => true,
                    c => anyhow::bail!("no such corpse_clear as {c}"),
                };
            }
            (difficulty, rules)
        };
        // Before version 12 a hunt placed what it was asked for, or its default of then
        let terrorists = if !v5 && version >= 12 { r.opt_u32()? } else { Some(HUNT_DEFAULT_BEFORE_V12) };
        // Before version 13 there were no hunt settings of ours: the game's placement
        let hunt = if !v5 && version >= 13 {
            let safe_metres = r.u32()?;
            let uncapped = match r.u8()? {
                0 => false,
                1 => true,
                u => anyhow::bail!("no such hunt_uncapped as {u}"),
            };
            crate::mission::HuntOptions { safe_metres, uncapped }
        } else {
            crate::mission::HuntOptions::default()
        };
        // Before version 14 a gun started in its own first mode
        let mut rules = rules;
        if !v5 && version >= 14 {
            // The first byte holds the option itself above its row (a file of a game without the fire mode's rule has none there)
            for (k, p) in rules.start_modes.0.iter_mut().enumerate() {
                let c = r.u8()?;
                let (row, global) = if k == 0 { (c & 0x0f, c >> 4) } else { (c, 0) };
                *p = crate::sim::arms::StartPref::from_code(row).with_context(|| format!("no such start mode as {row}"))?;
                if k == 0 {
                    rules.start_global = crate::sim::arms::StartPref::from_code(global).with_context(|| format!("no such start mode as {global}"))?;
                }
            }
        }
        // Before version 15 the player walked through bodies
        if !v5 && version >= 15 {
            rules.player_bodies = match r.u8()? {
                0 => false,
                1 => true,
                b => anyhow::bail!("no such player_bodies as {b}"),
            };
        }
        // Before version 16 a run key did not speed a ladder climb
        if !v5 && version >= 16 {
            let b = r.u8()?;
            // From version 57 bit 1 is the hostage flash, from 69 bit 2 the effective flashes
            let known = 1 | if version >= HOSTAGE_FLASH_FROM { 1 << HOSTAGE_FLASH_BIT } else { 0 }
                | if version >= EFFECTIVE_FLASHES_FROM { 1 << EFFECTIVE_FLASHES_BIT } else { 0 };
            ensure!(b & !known == 0, "no such ladder_run as {b}");
            rules.ladder_run = b & 1 == 1;
            rules.hostage_flash = b & (1 << HOSTAGE_FLASH_BIT) != 0;
            rules.effective_flashes = b & (1 << EFFECTIVE_FLASHES_BIT) != 0;
        }
        // Before version 19 the teammates were always the original's. Version 19 kept only that
        // in the byte; from version 20 its second bit is the original brain
        if !v5 && version >= 19 {
            let b = r.u8()?;
            let known = if version >= 26 { 255 } else if version >= 25 { 127 } else if version >= 24 { 63 } else if version >= 23 { 31 } else if version >= 22 { 15 } else if version >= 21 { 7 } else if version >= 20 { 3 } else { 1 };
            anyhow::ensure!(b <= known, "no such rainbow_ai as {b}");
            rules.rainbow_ai_elite = b & 1 == 1;
            rules.original_brain = b & 2 == 2;
            rules.analog_walk = b & 4 == 4;
            rules.smart_aim = b & 8 == 8;
            rules.terrorist_doors = b & 16 == 16;
            rules.fear_and_stealth = b & 32 == 32;
            rules.team_search = b & 64 == 64;
            // Before version 45 a searching team on its way answered no shooter it did not see
            rules.contact_return_fire = rules.team_search && version >= CONTACT_RETURN_FIRE_FROM;
            rules.ladder_walls = version >= 26 && b & 128 == 128;
        }
        // Before version 27 the plan's teams started side by side at their first place
        if !v5 && version >= 27 {
            let b = r.u8()?;
            ensure!(b & !plan_bits_known(version) == 0, "no such plan rules as {b}");
            rules.plan_execution = b & (1 << PLAN_EXECUTION_BIT) != 0;
            // Before version 28 a terrorist and a teammate aimed where they would, whatever they saw
            rules.aim_at_seen_part = b & (1 << AIM_AT_SEEN_PART_BIT) != 0;
            rules.difficulty_skills = b & (1 << DIFFICULTY_SKILLS_BIT) != 0;
            rules.armour_damage = b & (1 << ARMOUR_DAMAGE_BIT) != 0;
            // Before version 42 the terrorists heard, remembered, reacted and feared as ours did
            rules.original_hearing = b & (1 << ORIGINAL_HEARING_BIT) != 0;
            rules.heard_reaction = b & (1 << HEARD_REACTION_BIT) != 0;
            rules.original_terrorists = b & (1 << ORIGINAL_TERRORISTS_BIT) != 0;
            rules.fear_reactions = b & (1 << FEAR_REACTIONS_BIT) != 0;
        }
        // Before version 31 an operative turned to a heard shot only as the nearest one, at once
        if !v5 && version >= HEARD_LOOK_FROM {
            let b = r.u8()?;
            ensure!(b & !look_bits_known(version) == 0, "no such look rules as {b}");
            rules.heard_look = b & (1 << HEARD_LOOK_BIT) != 0;
            // Before version 32 a hunt's terrorists started wherever the draw put them, clumped or not
            rules.spaced_starts = b & (1 << SPACED_STARTS_BIT) != 0;
            // Before version 34 the gap was always 3 m
            rules.scaled_starts = b & (1 << SCALED_STARTS_BIT) != 0;
            // Before version 35 a follower stopped and started at the edge of its waiting distance
            rules.steady_follow = b & (1 << STEADY_FOLLOW_BIT) != 0;
            // Before version 37 a teammate turned on the spot and flipped between headings
            rules.smooth_turns = b & (1 << SMOOTH_TURNS_BIT) != 0;
            // Before version 39 a hunt's terrorists faced a random way
            rules.insertion_facing = b & (1 << INSERTION_FACING_BIT) != 0;
            // Before version 41 a hunt's terrorists could start in an insertion zone's box
            rules.zone_box = b & (1 << ZONE_BOX_BIT) != 0;
            rules.rooms_fully_seen = b & (1 << ROOMS_FULLY_SEEN_BIT) != 0;
            rules.walk_by_route = rules.smooth_turns && version >= WALK_BY_ROUTE_FROM;
            rules.search_mend = rules.rooms_fully_seen && version >= SEARCH_MEND_FROM;
            // Before version 49 a search went to the cheapest sector to walk to, wherever it was
            rules.ordered_search = rules.search_mend && version >= ORDERED_SEARCH_FROM;
            // Before version 44 a stuck teammate was put back by the one it followed or the point it went to
            rules.safe_put_back = rules.steady_follow && version >= SEARCH_MEND_FROM;
        }
        // Before version 42 there were no stand-ins to keep: ours was the only way
        if !v5 && version >= STAND_INS_FROM {
            let b = r.u8()?;
            ensure!(b & !stand_in_bits_known(version) == 0, "no such stand-in rules as {b}");
            rules.hear_through_walls = b & (1 << HEAR_THROUGH_WALLS_BIT) != 0;
            rules.walk_to_any_sound = b & (1 << WALK_TO_ANY_SOUND_BIT) != 0;
            rules.room_centre_patrol = b & (1 << ROOM_CENTRE_PATROL_BIT) != 0;
            rules.bored_body_notice = b & (1 << BORED_BODY_NOTICE_BIT) != 0;
            rules.panic_to_cover = b & (1 << PANIC_TO_COVER_BIT) != 0;
            rules.generated_cover = b & (1 << GENERATED_COVER_BIT) != 0;
            rules.operative_sight = b & (1 << OPERATIVE_SIGHT_BIT) != 0;
            // Before version 43 the starts were the floor's alone
            rules.room_starts = b & (1 << ROOM_STARTS_BIT) != 0;
            // Before version 50 every face of a room that faced up was a floor
            rules.stair_floor_fix = rules.room_starts && version >= STAIR_FLOOR_FIX_FROM;
        }
        // Before version 104 the header had no rule flags: they read as none
        let flags = if !v5 && version >= RULE_FLAGS_FROM { RuleFlags::from_bits(RuleFlags::take_word(&mut r, RuleFlags::len_in(version))?)? } else { RuleFlags::default() };
        // Before version 145 the terrorists were the same on every difficulty but for their skills
        rules.elite_balance = if !v5 && version >= ELITE_BALANCE_FROM && flags.has(RuleFlags::ELITE_BALANCE) { Some(take_balance(&mut r)?) } else { None };
        // Before version 45 the terrorists had no taunt, grenade shout, suspicious line or alarm
        rules.terrorist_barks = !v5 && version >= TERRORIST_BARKS_FROM;
        // Before version 46 a hunt's terrorists were put on the highest floor within 100 units above their point
        rules.node_height_starts = !v5 && rules.room_starts && version >= NODE_HEIGHT_FROM;
        // Before version 48 floors and walls were sorted by our own slope rule
        rules.original_slopes = !v5 && version >= ORIGINAL_SLOPES_FROM;
        // Before version 51 a terrorist held a target it lost for 5 seconds
        rules.lost_target = !v5 && version >= LOST_TARGET_FROM;
        // Before version 52 only our old climb, behind its setting, pulled a body onto a ledge
        rules.ledge_climb = !v5 && version >= LEDGE_CLIMB_FROM;
        // Before version 53 a stunned terrorist cowered, and a grenade made its team look only once it lay still
        rules.stun_reaction = !v5 && version >= STUN_REACTION_FROM;
        // Before version 54 a team's step was measured for headway on from the fallen leader's
        rules.leader_carries = !v5 && version >= LEADER_CARRIES_FROM;
        // Before version 56 a flashbang's level went by the stunned range, a look and a line alone
        rules.original_flash = !v5 && version >= ORIGINAL_FLASH_FROM;
        // Before version 58 a ledge was measured from the feet, with both ends of a band open
        rules.ledge_measure = !v5 && version >= LEDGE_MEASURE_FROM;
        // Before version 59 a fallen body read its floor among every room's sections holding the point
        rules.fall_floor_room = !v5 && version >= FALL_FLOOR_ROOM_FROM;
        // Before version 165 a body under a low ceiling could be lowered through its floor
        rules.falls_keep_storey = !v5 && version >= FALLS_KEEP_STOREY_FROM;
        // Before version 168 a man was looked for in the smallest room volume round his chest
        rules.men_by_floor = !v5 && version >= MEN_BY_FLOOR_FROM;
        // Before version 174 the mission's plates did nothing
        rules.mission_plates = !v5 && version >= MISSION_PLATES_FROM;
        // Before version 175 a plate set nothing off
        rules.plate_sets_off = !v5 && version >= PLATE_SETS_OFF_FROM;
        // Before version 176 the mission's placed sounds were not there
        rules.mission_sounds = !v5 && version >= MISSION_SOUNDS_FROM;
        // Before version 60 a fall played at 30 frames a second
        rules.fall_pace = !v5 && version >= FALL_PACE_FROM;
        // Before version 61 a shot struck the faces of every room round the shooter
        rules.portal_lines = !v5 && version >= PORTAL_LINES_FROM;
        // Before version 62 a door's "NONE" sound was silence, and a locked door, a picked lock and a blown door made none
        rules.door_sounds = !v5 && version >= DOOR_SOUNDS_FROM;
        // Versions 61 and 62 kept an automatic door shut whoever used it
        rules.adoors_open = !v5 && version >= ADOORS_OPEN_FROM;
        // Before version 64 a grenade broke any pane it struck and flew on
        rules.glass_bounce = !v5 && version >= GLASS_BOUNCE_FROM;
        // Before version 65 a grenade struck every room round where it was
        rules.thrown_one_room = !v5 && version >= THROWN_ONE_ROOM_FROM;
        // Before version 66 a bullet broke any pane it struck and flew on
        rules.pane_bullets = !v5 && version >= PANE_BULLETS_FROM;
        // Before version 67 a blast broke every pane in the open within 800 units
        rules.pane_blasts = !v5 && version >= PANE_BLASTS_FROM;
        // Before version 68 a glass door's panes stayed in the doorway, shut
        rules.door_glass = !v5 && version >= DOOR_GLASS_FROM;
        // Before version 69 a shot walked from the room of the shooter's floor alone
        rules.eye_rooms = !v5 && version >= EYE_ROOMS_FROM;
        // Before version 70 map/mission door locks and hold-use picking were off
        rules.locked_doors = !v5 && version >= LOCKED_DOORS_FROM;
        // Before version 72 mission objects used the old kit-only rule and AI skipped them
        rules.mission_objects = !v5 && version >= MISSION_OBJECTS_FROM;
        // Before version 73 AI never zoomed at Snipe posts and legacy wrap-around zoom ran
        rules.weapon_zooms = !v5 && version >= WEAPON_ZOOMS_FROM;
        // Before version 74 shots used rooms_past (multi-room eye start)
        rules.shot_one_room = !v5 && version >= SHOT_ONE_ROOM_FROM;
        // Before version 75 the zoom had no one-step in and out
        rules.zoom_steps = !v5 && version >= ZOOM_STEPS_FROM;
        // Before version 77 a body could step a hair off an edge and fall for ever
        rules.floor_bound = !v5 && version >= FLOOR_BOUND_FROM;
        // Before version 78 a hostage walked on into an automatic door's opening leaf
        rules.hostage_leaf_wait = !v5 && version >= HOSTAGE_LEAF_WAIT_FROM;
        // Before version 84 `keep_on_floor` saved void `on_ground` spots and observer return kept `last_stand`
        rules.floor_stand_safe = !v5 && version >= FLOOR_STAND_SAFE_FROM;
        // Before version 85 a hostage stopped 130 away, stood at once, was taken along whatever its file said, and a cowering start stayed cowering
        rules.hostage_follow = !v5 && version >= HOSTAGE_FOLLOW_FROM;
        // Before version 86 a terrorist's track was walked once, its markers dropped
        rules.track_loops = !v5 && version >= TRACK_LOOPS_FROM;
        // Before version 88 a terrorist's plan dropped its PlaySound, TargetActor, KillSelf and PlayAnimation steps
        rules.plan_steps = !v5 && version >= PLAN_STEPS_FROM;
        // Before version 87 a door or object of an animation type stood still
        rules.animated_doors = !v5 && version >= ANIMATED_DOORS_FROM;
        // Before version 89 a terrorist's plan dropped its RadioCheckIn, EscortHostage, SetBreachingCharge and Surrender steps
        rules.plan_steps_more = !v5 && version >= PLAN_STEPS_MORE_FROM;
        // Before version 91 a hostage went only to an operative within a radius of it, wider for the player's Escort team alone
        rules.escort_sight = !v5 && version >= ESCORT_SIGHT_FROM;
        // Before version 92 a terrorist team with no zones only looked at a threat, and every man of an Investigate team looked
        rules.team_zones = !v5 && version >= TEAM_ZONES_FROM;
        // Before version 93 a terrorist gave up from fear or with nothing left to fire
        rules.no_surrender = !v5 && version >= NO_SURRENDER_FROM;
        // Before version 94 the walls of the rooms the operatives were in stopped every terrorist and hostage
        rules.body_rooms = !v5 && version >= BODY_ROOMS_FROM;
        // Before version 95 a terrorist aimed at the head whenever its skill was over 74, its spread closed or not
        rules.closed_head_aim = !v5 && version >= CLOSED_HEAD_AIM_FROM;
        // Before version 96 every hunt terrorist ran Investigate, whatever its team drew
        rules.hunt_roe = !v5 && version >= HUNT_ROE_FROM;
        // Before version 97 a terrorist's own EngageHostages step, or a TargetActor step on a hostage, had it fire on the
        // hostage it hunted, whatever the hostage's file said
        rules.hostage_enemy = !v5 && version >= HOSTAGE_ENEMY_FROM;
        // Before version 98 a SearchAndDestroy step ended on the hunted man's surrender, went where he was and looked again
        // a second after getting there, and saw him only to fire on him
        rules.hunt_holds = !v5 && version >= HUNT_HOLDS_FROM;
        // Before version 99 an Advance team at Normal or Blitz pace reacted to what it remembered only while its plan had a
        // step left, and an Investigate step kept the threat it set out for
        rules.advance_retarget = !v5 && version >= ADVANCE_RETARGET_FROM;
        // Before version 100 a RadioCheckIn and its answers said nothing and called and answered as the radio reached the ear
        rules.radio_lines = !v5 && version >= RADIO_LINES_FROM;
        // Before version 101 a GrenadeLocation step waited at its post for an enemy near the target, an alert or 4 s, and
        // lobbed the grenade onto the target after a 1 s wind-up
        rules.grenade_location = !v5 && version >= GRENADE_LOCATION_FROM;
        // Before version 102 the walk sweep looked for the floors twice a radius out along a strip and took one area for one
        // floor
        rules.walk_sweep = !v5 && version >= WALK_SWEEP_FROM;
        // Before version 103 a walking terrorist or hostage stood only on the faces of its own rooms' floors those rooms
        // keep, and a following hostage whose way was blocked stopped until the man it followed moved on
        rules.area_floors = !v5 && version >= AREA_FLOORS_FROM;
        // Without its flag the player kept out of teammates' and hostages' bodies (`Sim::keep_out_of_bodies`) and the
        // terrorists were pushed apart (`Sim::keep_apart`)
        rules.human_collision = !v5 && flags.has(RuleFlags::HUMAN_COLLISION);
        // The fire mode as the original has it (`Sim::fire_select`): safety, the key's busy states, the option's start mode on every
        // gun, the AI's presses of the key and the mode a man taken over keeps. Without its flag it is as before
        rules.fire_select = !v5 && flags.has(RuleFlags::FIRE_SELECTION);
        // The option itself is kept, in the first row's byte, only with the rule
        if !rules.fire_select {
            rules.start_global = crate::sim::arms::StartPref::Inherit;
        }
        // Without its flag a pad's assist was not recorded, an Elite man's bullets passed friends, a swap carried the spread
        // over and a scope step was no input
        rules.gun_handling = !v5 && flags.has(RuleFlags::GUN_HANDLING);
        // Without its bit the terrorists walked every Normal plan at the walk's speed
        rules.terrorist_pace = !v5 && flags.has(RuleFlags::TERRORIST_PACE);
        // Without its bit every mode opened the spread alike
        rules.tap_growth = !v5 && flags.has(RuleFlags::TAP_GROWTH);
        // Without its bit, and before version 105, a bot's sight took only the faces of the rooms about it
        rules.bullet_sight = !v5 && version >= BULLET_SIGHT_FROM && flags.has(RuleFlags::BULLET_SIGHT);
        // Without its bit, and before version 106, an open leaf stopped bodies as a shut one
        rules.open_leaves = !v5 && version >= OPEN_LEAVES_FROM && flags.has(RuleFlags::OPEN_LEAVES);
        // Likewise every door swung as if its axis pointed up
        rules.swing_axis = !v5 && version >= OPEN_LEAVES_FROM && flags.has(RuleFlags::SWING_AXIS);
        // Likewise the rooms' faces stopped a walking man, from either side
        rules.wall_strips = !v5 && version >= OPEN_LEAVES_FROM && flags.has(RuleFlags::WALL_STRIPS);
        // Likewise everyone's eyes were higher
        rules.eye_heights = !v5 && version >= OPEN_LEAVES_FROM && flags.has(RuleFlags::EYE_HEIGHTS);
        rules.sound_layers = !v5 && version >= OPEN_LEAVES_FROM && flags.has(RuleFlags::SOUND_LAYERS);
        rules.aim_reopens = !v5 && version >= OPEN_LEAVES_FROM && flags.has(RuleFlags::AIM_REOPENS);
        rules.shot_through_glass = !v5 && version >= OPEN_LEAVES_FROM && flags.has(RuleFlags::SHOT_THROUGH_GLASS);
        // Without its bit, and before version 107, a charge on a door only opened it
        rules.door_destroyed = !v5 && version >= DOOR_DESTROYED_FROM && flags.has(RuleFlags::DOOR_DESTROYED);
        rules.debris_detail = if rules.door_destroyed { flags.debris_detail() } else { 1 };
        // before version 108 blasts and throws went by the older rules
        rules.blast_rules = !v5 && version >= BLAST_RULES_FROM && flags.has(RuleFlags::BLAST_RULES);
        rules.launched_rounds = rules.blast_rules && flags.has(RuleFlags::LAUNCHED_ROUNDS);
        rules.doors_stop_blasts = rules.blast_rules && flags.has(RuleFlags::DOORS_STOP_BLASTS);
        // Likewise, before version 109, the dead fell, and the next man was taken over, by the older rules
        rules.rainbow_deaths = !v5 && version >= RAINBOW_DEATHS_FROM && flags.has(RuleFlags::RAINBOW_DEATHS);
        // and the use key took a mission object by a clear line to its origin
        rules.object_shapes = !v5 && version >= RAINBOW_DEATHS_FROM && flags.has(RuleFlags::OBJECT_SHAPES);
        // Before version 110 a walker took every link it crossed
        rules.link_floor = !v5 && version >= LINK_FLOOR_FROM && flags.has(RuleFlags::LINK_FLOOR);
        // Before version 112 a hostage's way went over no ladder
        rules.hostage_ladders = !v5 && version >= HOSTAGE_LADDERS_FROM && flags.has(RuleFlags::HOSTAGE_LADDERS) && rules.wall_strips;
        // Before version 114 the end stopped play, whatever the setting
        rules.play_on = !v5 && version >= PLAY_ON_FROM && flags.has(RuleFlags::PLAY_ON);
        // Before version 113 there were no vehicles
        rules.vehicles = !v5 && version >= VEHICLES_FROM && flags.has(RuleFlags::VEHICLES);
        // Before version 115 nothing broke a vehicle
        rules.vehicle_damage = !v5 && version >= VEHICLE_DAMAGE_FROM && flags.has(RuleFlags::VEHICLE_DAMAGE) && rules.vehicles;
        // Before version 116 a door in our reach went before every climb
        rules.climb_first = !v5 && version >= CLIMB_FIRST_FROM && flags.has(RuleFlags::CLIMB_FIRST);
        rules.charge_rules = !v5 && version >= CHARGE_RULES_FROM && flags.has(RuleFlags::CHARGE_RULES);
        // Before version 119 a follower walked straight at its man over any edge
        rules.follow_floor = !v5 && version >= FOLLOW_FLOOR_FROM && flags.has(RuleFlags::FOLLOW_FLOOR) && rules.area_floors;
        // Before version 120 nothing put down broke
        rules.objects_break = !v5 && version >= OBJECTS_BREAK_FROM && flags.has(RuleFlags::OBJECTS_BREAK);
        rules.map_objects = !v5 && version >= OBJECTS_BREAK_FROM && flags.has(RuleFlags::MAP_OBJECTS);
        // Before version 122 what a man carried slowed nobody
        rules.load_pace = !v5 && version >= LOAD_PACE_FROM && flags.has(RuleFlags::LOAD_PACE);
        // Before version 124 every gun fired its own round
        rules.chosen_ammo = !v5 && version >= CHOSEN_AMMO_FROM && flags.has(RuleFlags::CHOSEN_AMMO);
        // Before version 125 a mission's teams stood side by side
        rules.file_starts = !v5 && version >= FILE_STARTS_FROM && flags.has(RuleFlags::FILE_STARTS);
        rules.objects_fall = !v5 && version >= OBJECTS_FALL_FROM && flags.has(RuleFlags::OBJECTS_FALL);
        // Before version 128 the terrorists heard every footstep
        rules.footsteps_heard = !(!v5 && version >= FOOTSTEPS_UNHEARD_FROM && flags.has(RuleFlags::FOOTSTEPS_UNHEARD));
        // Before version 127 a hunt's terrorists started by the game's draw
        rules.hunt_teams = !v5 && version >= HUNT_TEAMS_FROM && flags.has(RuleFlags::HUNT_TEAMS);
        // Before version 182 the fire teams took what points they found, in sight or not
        rules.hunt_hidden = !v5 && version >= HUNT_HIDDEN_FROM && flags.has(RuleFlags::HUNT_HIDDEN) && rules.hunt_teams;
        // Before version 130 a hostage takes no fright
        rules.hostage_fright = !v5 && version >= HOSTAGE_FRIGHT_FROM && flags.has(RuleFlags::HOSTAGE_FRIGHT);
        rules.bullet_stun = !v5 && version >= BULLET_STUN_FROM && flags.has(RuleFlags::BULLET_STUN);
        // Before version 132 a hostage given the same way again stood for good
        rules.hostage_backs_out = !v5 && version >= HOSTAGE_BACKS_OUT_FROM && flags.has(RuleFlags::HOSTAGE_BACKS_OUT);
        // Before version 136 the walls stopped a climbing man from either side
        rules.climb_front = !v5 && version >= CLIMB_FRONT_FROM && flags.has(RuleFlags::CLIMB_FRONT);
        // From version 139 the bit has them give up again
        rules.hostage_surrender = !v5 && version >= HOSTAGE_SURRENDER_FROM && flags.has(RuleFlags::HOSTAGE_SURRENDER);
        rules.shared_targets = !v5 && version >= SHARED_TARGETS_FROM && flags.has(RuleFlags::SHARED_TARGETS);
        rules.team_pace = !v5 && version >= TEAM_PACE_FROM && flags.has(RuleFlags::TEAM_PACE);
        rules.ladder_motions = !v5 && version >= LADDER_MOTIONS_FROM && flags.has(RuleFlags::LADDER_MOTIONS);
        rules.motion_clock = !v5 && version >= MOTION_CLOCK_FROM && flags.has(RuleFlags::MOTION_CLOCK);
        rules.hostage_returns = !v5 && version >= HOSTAGE_RETURNS_FROM && flags.has(RuleFlags::HOSTAGE_RETURNS);
        rules.held_auto = !v5 && version >= HELD_AUTO_FROM && flags.has(RuleFlags::HELD_AUTO);
        rules.fight_on_the_move = !v5 && version >= FIGHT_ON_THE_MOVE_FROM && flags.has(RuleFlags::FIGHT_ON_THE_MOVE);
        rules.spread_by_gait = !v5 && version >= SPREAD_BY_GAIT_FROM && flags.has(RuleFlags::SPREAD_BY_GAIT);
        rules.terrorist_crossfire = !v5 && version >= TERRORIST_CROSSFIRE_FROM && flags.has(RuleFlags::TERRORIST_CROSSFIRE);
        rules.squeeze_out = !v5 && version >= SQUEEZE_OUT_FROM && flags.has(RuleFlags::SQUEEZE_OUT);
        rules.viewer_ray = !v5 && version >= VIEWER_RAY_FROM && flags.has(RuleFlags::VIEWER_RAY);
        rules.team_follow = !v5 && version >= TEAM_FOLLOW_FROM && flags.has(RuleFlags::TEAM_FOLLOW);
        rules.terrorist_posts = !v5 && version >= TERRORIST_POSTS_FROM && flags.has(RuleFlags::TERRORIST_POSTS);
        rules.quiet_rifles = !v5 && version >= QUIET_RIFLES_FROM && flags.has(RuleFlags::QUIET_RIFLES);
        rules.real_frags = !v5 && version >= REAL_FRAGS_FROM && flags.has(RuleFlags::REAL_FRAGS);
        rules.frag_doors = !v5 && version >= FRAG_DOORS_FROM && flags.has(RuleFlags::FRAG_DOORS) && rules.real_frags;
        rules.frag_fragments = !v5 && version >= FRAG_FRAGMENTS_FROM && flags.has(RuleFlags::FRAG_FRAGMENTS) && rules.real_frags;
        rules.leaf_concealment = !v5 && version >= LEAF_CONCEALMENT_FROM && flags.has(RuleFlags::LEAF_CONCEALMENT);
        rules.body_clearance = !v5 && version >= BODY_CLEARANCE_FROM && flags.has(RuleFlags::BODY_CLEARANCE);
        rules.no_surrender &= !rules.hostage_surrender;
        // Before version 140 the top of a head showed no one
        rules.shown_parts = !v5 && version >= SHOWN_PARTS_FROM && flags.has(RuleFlags::SHOWN_PARTS);
        // Before version 143 the men stood as they were
        rules.idle_life = !v5 && version >= IDLE_LIFE_FROM && flags.has(RuleFlags::IDLE_LIFE);
        // Before version 137 a use worked one leaf, and no man held a swinging one
        rules.double_doors = !v5 && version >= DOUBLE_DOORS_FROM && flags.has(RuleFlags::DOUBLE_DOORS);
        // Before version 138 a fall never hurt
        rules.falls_hurt = !v5 && version >= FALLS_HURT_FROM && flags.has(RuleFlags::FALLS_HURT);
        rules.stock_ai_rest = !v5 && version >= STOCK_AI_REST_FROM && flags.has(RuleFlags::STOCK_AI_REST);
        // Before version 183 a face of any room about stopped a round
        rules.round_rooms = !v5 && version >= ROUND_ROOMS_FROM && flags.has(RuleFlags::ROUND_ROOMS);
        // Before version 188 the small sounds were as they had been
        rules.small_sounds = !v5 && version >= SMALL_SOUNDS_FROM && flags.has(RuleFlags::SMALL_SOUNDS) && rules.area_floors;
        // Before version 186 no time limit of a mission ran out
        rules.timed_goals = !v5 && version >= TIMED_GOALS_FROM && flags.has(RuleFlags::TIMED_GOALS) && rules.area_floors;
        // Before version 187 a mission was won by its goals, and a failed goal lost it
        rules.mission_verdicts = !v5 && version >= MISSION_VERDICTS_FROM && flags.has(RuleFlags::MISSION_VERDICTS) && rules.area_floors;
        // Before version 184 the modern spread went by the keys held
        rules.bloom_by_speed = !v5 && version >= BLOOM_BY_SPEED_FROM && flags.has(RuleFlags::BLOOM_BY_SPEED);
        rules.bloom_on_sprint = !v5 && version >= BLOOM_ON_SPRINT_FROM && flags.has(RuleFlags::BLOOM_ON_SPRINT) && rules.bloom_by_speed;
        rules.operating_door = !v5 && version >= OPERATING_DOOR_FROM && flags.has(RuleFlags::OPERATING_DOOR);
        rules.lost_enemy_zones = !v5 && version >= LOST_ENEMY_ZONES_FROM && flags.has(RuleFlags::LOST_ENEMY_ZONES) && rules.area_floors;
        rules.terrorist_climb = !v5 && version >= TERRORIST_CLIMB_FROM && flags.has(RuleFlags::TERRORIST_CLIMB) && rules.area_floors && rules.wall_strips;
        rules.followers_run = !v5 && version >= FOLLOWERS_RUN_FROM && flags.has(RuleFlags::FOLLOWERS_RUN);
        rules.own_stats = !v5 && version >= OWN_STATS_FROM && flags.has(RuleFlags::OWN_STATS);
        rules.trigger_rules = !v5 && version >= TRIGGER_RULES_FROM && flags.has(RuleFlags::TRIGGER_RULES);
        rules.reload_rules = !v5 && version >= RELOAD_RULES_FROM && flags.has(RuleFlags::RELOAD_RULES);
        rules.hands_busy = !v5 && version >= HANDS_BUSY_FROM && flags.has(RuleFlags::HANDS_BUSY);
        rules.yield_legs = !v5 && version >= YIELD_LEGS_FROM && flags.has(RuleFlags::YIELD_LEGS);
        rules.objective_objects = !v5 && version >= OBJECTIVE_OBJECTS_FROM && flags.has(RuleFlags::OBJECTIVE_OBJECTS);
        rules.object_links = !v5 && version >= OBJECT_LINKS_FROM && flags.has(RuleFlags::OBJECT_LINKS);
        rules.peek_rules = !v5 && version >= PEEK_RULES_FROM && flags.has(RuleFlags::PEEK_RULES);
        rules.gesture_arms = !v5 && version >= GESTURE_ARMS_FROM && flags.has(RuleFlags::GESTURE_ARMS);
        rules.rail_gaps = !v5 && version >= RAIL_GAPS_FROM && flags.has(RuleFlags::RAIL_GAPS);
        rules.pace_rules = !v5 && version >= PACE_RULES_FROM && flags.has(RuleFlags::PACE_RULES);
        rules.through_people = !v5 && version >= THROUGH_PEOPLE_FROM && flags.has(RuleFlags::THROUGH_PEOPLE);
        rules.throw_motion = !v5 && version >= THROW_MOTION_FROM && flags.has(RuleFlags::THROW_MOTION);
        rules.escort_follow = !v5 && version >= ESCORT_FOLLOW_FROM && flags.has(RuleFlags::ESCORT_FOLLOW);
        rules.hostages_hold_back = !v5 && version >= HOSTAGES_HOLD_BACK_FROM && flags.has(RuleFlags::HOSTAGES_HOLD_BACK);
        rules.terrorist_legs = !v5 && version >= TERRORIST_LEGS_FROM && flags.has(RuleFlags::TERRORIST_LEGS) && rules.terrorist_pace;
        // Before version 191 a hostage's ways up took no account of the ledge strips
        rules.hostage_strip_ways = !v5 && version >= HOSTAGE_STRIP_WAYS_FROM && flags.has(RuleFlags::HOSTAGE_STRIP_WAYS) && rules.wall_strips;
        rules.blast_senses = !v5 && version >= BLAST_SENSES_FROM && flags.has(RuleFlags::BLAST_SENSES) && rules.blast_rules && rules.bullet_stun;
        // Before version 129 none of the small rules of the AI and the voices
        rules.stock_ai_leftovers = !v5 && version >= STOCK_AI_LEFTOVERS_FROM && flags.has(RuleFlags::STOCK_AI_LEFTOVERS);
        rules.tired = !v5 && version >= STOCK_AI_LEFTOVERS_FROM && flags.has(RuleFlags::TIRED);
        // Before version 76 automatic doors were treated as manual doors and touchplates were inactive
        rules.auto_doors = !v5 && version >= AUTO_DOORS_FROM;
        let header = Header {
            build, map, later, npcs, cap_counts_player, own_spawn, camera, yaw, pitch, seed, magazine, ammo, reserve, grenades,
            speed_scale, culling, doors_open, model, no_models, model_yaw, actor, mission, god, difficulty, rules, terrorists, hunt,
        };

        let n = r.u32()? as usize;
        let mut inputs = Vec::with_capacity(n.min(1 << 20));
        let mut before = Before::default();
        for _ in 0..n {
            inputs.push(r.input(&mut before)?);
        }
        let n = r.u32()? as usize;
        let mut checks = Vec::with_capacity(n.min(1 << 20));
        for _ in 0..n {
            checks.push((r.u32()?, r.u64()?));
        }
        let radio = if !v5 && version >= RADIO_LINES_FROM && bytes.len() - r.at == 8 { Some(r.u64()?) } else { None };
        ensure!(r.at == bytes.len(), "{} bytes left over after the recording", bytes.len() - r.at);
        Ok(Recording { version, header, inputs, checks, radio })
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        std::fs::write(path, self.try_to_bytes()?).with_context(|| format!("could not write {}", path.display()))
    }

    pub fn read(path: &Path) -> Result<Recording> {
        let bytes = std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
        Recording::from_bytes(&bytes).with_context(|| format!("{}", path.display()))
    }

    /// How long the game ran, in seconds
    pub fn seconds(&self) -> f32 {
        self.inputs.len() as f32 * TICK
    }
}

/// Makes a recording as a game is played
pub struct Recorder {
    rec: Recording,
}

impl Recorder {
    pub fn new(header: Header) -> Recorder {
        Recorder { rec: Recording { version: VERSION, header, inputs: Vec::new(), checks: Vec::new(), radio: None } }
    }

    /// Note a tick that has just run with `input`
    pub fn after_tick(&mut self, input: &Input, sim: &Sim) {
        self.rec.inputs.push(*input);
        let ticks = self.rec.inputs.len() as u32;
        if ticks % CHECK_EVERY == 0 {
            self.rec.checks.push((ticks, sim.checksum()));
        }
    }

    /// Whether the man played was dealt tired, for the header
    pub fn set_tired(&mut self, tired: bool) {
        self.rec.header.rules.tired = tired;
    }

    pub fn ticks(&self) -> usize {
        self.rec.inputs.len()
    }

    /// The finished recording, with a last checksum where the game ended
    pub fn finish(mut self, sim: &Sim) -> Recording {
        let ticks = self.rec.inputs.len() as u32;
        if ticks % CHECK_EVERY != 0 {
            self.rec.checks.push((ticks, sim.checksum()));
        }
        self.rec.radio = sim.radio_lines.then(|| sim.radio_files.hash());
        self.rec
    }
}

/// Feeds a recording's inputs to a sim, one a tick, checking its checksums
pub struct Playback {
    rec: Recording,
    next: usize,
    next_check: usize,
    desync: Option<Desync>,
}

impl Playback {
    pub fn new(rec: Recording) -> Playback {
        Playback { rec, next: 0, next_check: 0, desync: None }
    }

    pub fn header(&self) -> &Header {
        &self.rec.header
    }

    /// Whether `sim` has the data the recording was played with: the same radio line lengths, when it kept them
    pub fn check_data(&self, sim: &Sim) -> Result<()> {
        if let Some(kept) = self.rec.radio {
            ensure!(kept == sim.radio_files.hash(), "this recording was made with radio line files of other lengths than this game's \
                (data/sound differs, or another language is in use): it would not play back as it was played");
        }
        Ok(())
    }

    /// The input for the next tick, or none when the recording is over
    pub fn next_input(&mut self) -> Option<Input> {
        let input = self.rec.inputs.get(self.next).copied();
        self.next += input.is_some() as usize;
        input
    }

    /// Ticks run so far, and in all
    pub fn progress(&self) -> (usize, usize) {
        (self.next, self.rec.inputs.len())
    }

    pub fn finished(&self) -> bool {
        self.next >= self.rec.inputs.len()
    }

    /// Where the replay first stopped matching the recording, if it has
    pub fn desync(&self) -> Option<Desync> {
        self.desync
    }

    /// Check the sim after a tick against the recording. Returns the first mismatch, once.
    pub fn after_tick(&mut self, sim: &Sim) -> Option<Desync> {
        let ticks = self.next as u32;
        let mut found = None;
        while let Some(&(tick, sum)) = self.rec.checks.get(self.next_check) {
            if tick > ticks {
                break;
            }
            self.next_check += 1;
            if tick == ticks && sum != sim.checksum() && self.desync.is_none() {
                let d = Desync { tick, recorded: sum, found: sim.checksum() };
                self.desync = Some(d);
                found = Some(d);
            }
        }
        found
    }
}

/// The mission a recording was made on (else its level), read from the file's start alone (its header's first
/// fields, as `Recording::from_bytes` reads them): what a listing shows without reading the whole file
pub fn peek_mission(bytes: &[u8]) -> Option<String> {
    let mut r = Reader { bytes, at: 0 };
    let magic = r.take(MAGIC.len()).ok()?;
    let version = magic[MAGIC.len() - 1];
    (magic[..MAGIC.len() - 1] == MAGIC[..MAGIC.len() - 1] && (magic == MAGIC || OLDER.contains(&version))).then_some(())?;
    let _build = r.string().ok()?;
    let map = r.string().ok()?;
    r.u32().ok()?;
    r.opt_u32().ok()?;
    for _ in 0..5 {
        r.f32().ok()?;
    }
    r.u64().ok()?;
    for _ in 0..4 {
        r.u32().ok()?;
    }
    r.f32().ok()?;
    r.u8().ok()?;
    r.opt_f32().ok()?;
    r.string().ok()?;
    r.u8().ok()?;
    r.opt_f32().ok()?;
    r.string().ok()?;
    r.u8().ok()?;
    let mission = r.string().ok()?;
    Some(if mission.is_empty() { map } else { mission })
}

/// For tests elsewhere: the bytes of a recording made on `mission`
#[cfg(test)]
pub fn tests_bytes_with_mission(mission: &str) -> Vec<u8> {
    let header = Header { mission: Some(mission.to_string()), ..tests::header() };
    Recording { version: VERSION, header, inputs: vec![Input::default(); 3], checks: vec![(3, 1)], radio: None }.try_to_bytes().unwrap()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::collision::{CollisionWorld, Params};
    use crate::sim::Config;
    use std::rc::Rc;

    pub(crate) fn header() -> Header {
        Header {
            build: "abc1234".to_string(), map: "demo".to_string(), later: None, npcs: 8, cap_counts_player: false, own_spawn: Some(0),
            camera: [0.0, 165.0, 350.0], yaw: 12.5, pitch: -3.0, seed: 7, magazine: 30, ammo: 30,
            reserve: 90, grenades: 3, speed_scale: 1.0, culling: true, doors_open: Some(0.5),
            model: "data/character/team_hrt/blue_M_a.CRP".to_string(), no_models: false, model_yaw: None,
            actor: Some("ding".to_string()), mission: Some("data/mission/RM01Med.mdf".to_string()), god: true,
            // (and the barks and the original's slopes, which every file of this version has)
            difficulty: Difficulty::Hard, rules: Rules { fire_select: true, terrorist_pace: true, tap_growth: true, bullet_sight: true, open_leaves: true, swing_axis: true, wall_strips: true, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: true, corpse_settle: true, corpse_clear: true, friendly_fire: false, player_bodies: false, terrorist_barks: true, original_slopes: true, lost_target: true, ledge_climb: true, stun_reaction: true, leader_carries: true, original_flash: true, fall_floor_room: true, falls_keep_storey: true, men_by_floor: true, mission_plates: true, plate_sets_off: true, mission_sounds: true, fall_pace: true, portal_lines: true, door_sounds: true, adoors_open: true, glass_bounce: true, thrown_one_room: true, pane_bullets: true, pane_blasts: true, door_glass: true, eye_rooms: true, locked_doors: true, mission_objects: true, weapon_zooms: true, shot_one_room: true, zoom_steps: true, auto_doors: true, floor_bound: true, hostage_leaf_wait: true, floor_stand_safe: true, hostage_follow: true, animated_doors: true, track_loops: true, plan_steps: true, plan_steps_more: true, escort_sight: true, team_zones: true, no_surrender: true, body_rooms: true, closed_head_aim: true, hunt_roe: true, hostage_enemy: true, hunt_holds: true, advance_retarget: true, radio_lines: true, grenade_location: true, walk_sweep: true, area_floors: true, human_collision: true, ledge_measure: true, ..Rules::default() },
            // As files before version 12 read, so that those tests compare whole headers
            terrorists: Some(HUNT_DEFAULT_BEFORE_V12),
            // And as files before version 13 read
            hunt: crate::mission::HuntOptions::default(),
        }
    }

    #[test]
    fn a_later_games_level_is_named_by_its_game_and_map_and_reads_back() {
        let source = crate::level::LevelSource { game: "Ghost Recon".into(), mods: vec!["Mp1".into()], map: "Mods/Mp1/Map/a/a.map".into() };
        let rec = Recording { version: VERSION, header: Header { map: String::new(), later: Some(source.clone()), ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let bytes = rec.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert_eq!(Recording::from_bytes(&bytes).unwrap().header.later, Some(source));
        // A file of the version before reads as it did
        let mut old = Recording { version: VERSION, header: header(), inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        old = older_form(&old, 119);
        let old = Recording::from_bytes(&old).unwrap();
        assert_eq!((old.header.map.as_str(), old.header.later), ("demo", None));
    }

    #[test]
    fn a_later_level_recorded_with_an_older_rule_off_reads_back() {
        let source = crate::level::LevelSource { game: "Ghost Recon".into(), mods: vec![], map: "Map/a/a.map".into() };
        let header = Header { map: String::new(), later: Some(source.clone()), rules: Rules::default(), ..header() };
        let rec = Recording { version: VERSION, header: header.clone(), inputs: vec![Input::default(); 3], checks: vec![(3, 1)], radio: None };
        let bytes = rec.try_to_bytes().unwrap();
        assert!(bytes[7] < LATER_LEVEL_FROM, "written lower for its rules: {}", bytes[7]);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert_eq!((back.header.map.as_str(), back.header.later, back.header.npcs), ("", Some(source), header.npcs));
        assert_eq!((back.inputs.len(), back.checks), (3, vec![(3, 1)]));
        assert!(!back.header.rules.body_rooms);
    }

    /// As `demo_sim`, its level with a wall strip loaded among its ladders (not the rule on)
    fn demo_sim_with_strips() -> Sim {
        let mut sim = demo_sim();
        let wall = crate::sht::Wall { flags: 1, bottom: 0.0, top: 420.0, from: [-300.0, -250.0], to: [300.0, -250.0], normal: [0.0, -1.0] };
        let strip = crate::ladder::Ladder::from_wall("wall", &wall, 180.0, crate::ladder::StripMotions::fallback(), true, |_, _, _| Some(0.0)).unwrap();
        sim.set_strip_ladders(Some(vec![strip]));
        sim
    }

    fn demo_sim() -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim
    }

    /// A header as a file before version 48 reads back: without the original's slopes
    fn before_slopes(h: Header) -> Header {
        Header { rules: Rules { original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, door_destroyed: false, blast_rules: false, rainbow_deaths: false, object_shapes: false, ledge_measure: false, ..h.rules }, ..h }
    }

    /// A header as a file before version 45 reads back: without the terrorists' barks
    fn before_barks(h: Header) -> Header {
        Header { rules: Rules { terrorist_barks: false, ..h.rules }, ..h }
    }

    /// Play a made-up game, recording it
    fn play() -> (Recording, u64) {
        let mut sim = demo_sim();
        let mut recorder = Recorder::new(header());
        for tick in 0..400u32 {
            let mut input = Input {
                forward: tick % 120 < 70,
                right: tick % 50 < 10,
                run: true,
                fire: tick % 100 < 40,
                grenade: tick == 150,
                use_key: tick == 10,
                toggle_culling: tick == 200,
                observer: (tick >= 300 && tick < 330).then_some([1.0, 150.0, -100.0 - tick as f32]),
                ..Input::default()
            };
            input.set_look((tick as f32 * 0.05).sin() * 60.0, 5.0);
            sim.tick(&[input], TICK);
            recorder.after_tick(&input, &sim);
        }
        let sum = sim.checksum();
        (recorder.finish(&sim), sum)
    }

    #[test]
    fn a_recording_survives_being_written_and_read() {
        let (rec, _) = play();
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert_eq!(back, rec);
        // Seven checksums a second apart, and the last at the end
        assert_eq!(rec.checks.len(), 7);
        assert_eq!(rec.checks.last().unwrap().0, 400);
    }

    #[test]
    fn a_version_5_cap_keeps_its_old_meaning() {
        let (mut rec, _) = play();
        // Version 5 kept no difficulty or rules
        (rec.header.difficulty, rec.header.rules) = (Difficulty::Medium, Rules::default());
        // A version 5 file of a recording: the header as that version wrote it
        let v5 = |rec: &Recording| {
            let mut old = rec.clone();
            old.header.cap_counts_player = true;
            let bytes = old.to_bytes();
            assert_eq!(bytes[7], 5);
            bytes
        };
        rec.header.npcs = u32::MAX;
        assert_eq!(Recording::from_bytes(&rec.to_bytes()).unwrap().header.npcs, u32::MAX);
        // The same file as version 5, which stored 8 for the demo's default
        rec.header.npcs = 8;
        let h = Recording::from_bytes(&v5(&rec)).unwrap().header;
        assert_eq!((h.npcs, h.cap_counts_player), (u32::MAX, false));
        // A file from before the rule existed, version 5 included, plays without it
        assert!(!h.rules.player_bodies);
        assert!(!h.rules.closed_head_aim);
        // Any other version 5 cap is kept, and counts the player
        rec.header.npcs = 2;
        let h = Recording::from_bytes(&v5(&rec)).unwrap().header;
        assert_eq!((h.npcs, h.cap_counts_player), (2, true));
        rec.header.map = "data/map/rm11.MAP".to_string();
        rec.header.npcs = 8;
        let mut bytes = v5(&rec);
        let h = Recording::from_bytes(&bytes).unwrap().header;
        assert_eq!((h.npcs, h.cap_counts_player), (8, true));
        assert!(!Recording::from_bytes(&rec.to_bytes()).unwrap().header.cap_counts_player);
        // Version 4, and version 6 (before the difficulty and the rules were kept), are refused
        for old in [4, 6] {
            bytes[7] = old;
            assert!(Recording::from_bytes(&bytes).is_err(), "version {old}");
        }
        // Saving a version 5 game again keeps its meaning
        rec.header.cap_counts_player = true;
        let bytes = rec.to_bytes();
        assert_eq!(bytes[7], 5);
        assert_eq!(Recording::from_bytes(&bytes).unwrap().header, rec.header);
    }

    #[test]
    fn a_solo_game_at_hard_with_bodies_settling_plays_back_the_same_under_the_default_settings() {
        use crate::combat::NpcState;
        use crate::sim::characters::{Characters, Npc, place_terrorists};
        let (map, model) = (Path::new("data/map/cl11/cl11.map"), Path::new("data/character/team_hrt/blue_M_a.CRP"));
        let Some(mission) = crate::mission::find(map, Difficulty::Hard) else { return };
        if !map.exists() || Characters::load(model, "up_none_cyc").is_none() {
            return;
        }
        // The game as a solo game sets it up from the header: the mission's terrorists at its
        // difficulty, and bodies lying on a stair, their falls over
        let build = |h: &Header| -> Sim {
            let level = Rc::new(crate::map::read(map).unwrap());
            let world = CollisionWorld::from_map(&level, Params::default());
            let mut chars = Characters::load(model, "up_none_cyc").unwrap();
            let file = Path::new(h.mission.as_deref().unwrap());
            let setting = crate::mission::Setting { difficulty: h.difficulty, scaled_skills: h.rules.difficulty_skills, node_height_starts: h.rules.node_height_starts, ..crate::mission::setting(file) };
            let mut npcs = place_terrorists(&crate::mission::read(file).unwrap(), h.seed, &setting, &world, &mut chars);
            let (x, z) = (31217.0, 31395.0);
            let floor = world.ground_at(x, z, 33047.0 + 20.0).unwrap();
            for (k, motion) in ["thdu_1", "thdu_2", "thiu_cf", "thiu_cb"].into_iter().cycle().take(16).enumerate() {
                let mut body = Npc { pos: [x, floor, z], floor, yaw: 45.0 * (k / 2) as f32, stance: Some(crate::mission::Stance::Stand), ..Npc::default() };
                body.health.state = NpcState::Dead { motion, start: -1000.0 };
                npcs.push(body);
            }
            let config = Config { magazine: h.magazine, ammo: h.ammo, reserve: h.reserve, grenades: h.grenades, speed_scale: h.speed_scale, seed: h.seed, culling: h.culling };
            let mut sim = Sim::new(level, world, config, Some(chars), npcs);
            sim.sight = setting.sight;
            sim.add_player([x, floor, z]);
            sim.god = h.god;
            sim
        };
        let header = Header { map: map.display().to_string(), mission: Some(mission.display().to_string()), ..header() };
        assert_eq!((header.difficulty, header.rules.corpse_settle, header.rules.corpse_clear), (Difficulty::Hard, true, true));
        // Recorded with the player's settings as the header has them
        let mut sim = build(&header);
        let mut recorder = Recorder::new(header.clone());
        for _ in 0..90 {
            Rules::for_frame(None, Some(&mut recorder), header.rules).apply(&mut sim);
            sim.tick(&[Input::default()], TICK);
            recorder.after_tick(&Input::default(), &sim);
        }
        let rec = Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap();
        let settled: Vec<f32> = sim.npcs.iter().map(|n| n.floor).collect();
        // Played back with the settings at their defaults, the recording's difficulty and rules hold
        let replay = |obey: bool| -> (Sim, Option<Desync>) {
            let mut sim = build(&rec.header);
            let mut playback = Playback::new(rec.clone());
            let mut desync = None;
            loop {
                let rules = if obey { Rules::for_frame(Some(&playback), None, Rules::default()) } else { Rules::default() };
                rules.apply(&mut sim);
                let Some(input) = playback.next_input() else { break };
                sim.tick(&[input], TICK);
                desync = desync.or(playback.after_tick(&sim));
            }
            (sim, desync)
        };
        let (back, desync) = replay(true);
        assert_eq!(desync, None);
        assert_eq!(back.checksum(), sim.checksum());
        assert_eq!(back.npcs.iter().map(|n| n.health.limit).collect::<Vec<_>>(), sim.npcs.iter().map(|n| n.health.limit).collect::<Vec<_>>());
        // Under the settings alone the bodies would not have settled, and it would not match
        let (unsettled, desync) = replay(false);
        assert_ne!(unsettled.npcs.iter().map(|n| n.floor).collect::<Vec<_>>(), settled, "no body settled, so the test shows little");
        assert!(desync.is_some());
    }

    // A hunt on cl01 with the player firing: made with the drawn rules (version 96) and without (a
    // version 94 tape), each plays back exactly by its own file's rule, and the two games differ
    #[test]
    fn a_hunt_tape_replays_exactly_with_its_versions_rules_of_engagement() {
        use crate::sim::characters::{Characters, place_terrorists};
        let model = Path::new("data/character/team_hrt/blue_M_a.CRP");
        let Some(file) = crate::mission::named("cl01_tht", Difficulty::Medium) else { return };
        let map = crate::mission::map_of(&file).expect("its level");
        if Characters::load(model, "up_none_cyc").is_none() {
            return;
        }
        // The game as a solo hunt sets it up from the header: 30 terrorists drawn from its seed
        let build = |h: &Header| -> Sim {
            let level = Rc::new(crate::map::read(&map).unwrap());
            let world = CollisionWorld::from_map(&level, Params::default());
            let mut chars = Characters::load(model, "up_none_cyc").unwrap();
            let file = Path::new(h.mission.as_deref().unwrap());
            let mut teams = crate::mission::read(file).unwrap();
            crate::mission::place_hunt(&mut teams, 30, &level, h.seed).unwrap();
            let setting = crate::mission::Setting { difficulty: h.difficulty, hunt_roe: h.rules.hunt_roe, ..crate::mission::setting(file) };
            let npcs = place_terrorists(&teams, h.seed, &setting, &world, &mut chars);
            let config = Config { magazine: h.magazine, ammo: h.ammo, reserve: h.reserve, grenades: h.grenades, speed_scale: h.speed_scale, seed: h.seed, culling: h.culling };
            let mut sim = Sim::new(level, world, config, Some(chars), npcs);
            sim.sight = setting.sight;
            let start = crate::mission::insertion_of(file, crate::plan::StartRule::Before).expect("an insertion");
            let p = start.spots(|_| None)[start.place];
            let feet = [p[0], sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]), p[2]];
            sim.add_player(feet);
            sim.god = h.god;
            sim
        };
        let fire = Input { fire: true, ..Input::default() };
        let record = |closed_head_aim: bool, hunt_roe: bool| -> (Recording, Sim) {
            let rules = Rules { closed_head_aim, hunt_roe, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, original_hearing: true, heard_reaction: true, original_terrorists: true, ..header().rules };
            let header = Header { map: map.display().to_string(), mission: Some(file.display().to_string()), difficulty: Difficulty::Medium, rules, ..header() };
            let mut sim = build(&header);
            let mut recorder = Recorder::new(header.clone());
            for k in 0..(12.0 / TICK) as usize {
                let input = if k < (1.0 / TICK) as usize { fire } else { Input::default() };
                Rules::for_frame(None, Some(&mut recorder), header.rules).apply(&mut sim);
                sim.tick(&[input], TICK);
                recorder.after_tick(&input, &sim);
            }
            (Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap(), sim)
        };
        let replay = |rec: &Recording| -> (Sim, Option<Desync>) {
            let mut sim = build(&rec.header);
            let mut playback = Playback::new(rec.clone());
            let mut desync = None;
            loop {
                Rules::for_frame(Some(&playback), None, Rules::default()).apply(&mut sim);
                let Some(input) = playback.next_input() else { break };
                sim.tick(&[input], TICK);
                desync = desync.or(playback.after_tick(&sim));
            }
            (sim, desync)
        };
        let (v94, v94_sim) = record(false, false);
        let (v95, v95_sim) = record(true, false);
        let (v96, v96_sim) = record(true, true);
        assert_eq!((v94.version, v95.version, v96.version), (94, 95, 96));
        assert_eq!((v94.to_bytes()[7], v95.to_bytes()[7], v96.to_bytes()[7]), (94, 95, 96));
        assert!(!v94.header.rules.hunt_roe && !v95.header.rules.hunt_roe && v96.header.rules.hunt_roe);
        for (rec, made) in [(&v94, &v94_sim), (&v95, &v95_sim), (&v96, &v96_sim)] {
            let (back, desync) = replay(rec);
            assert_eq!(desync, None, "version {}", rec.version);
            assert_eq!(back.checksum(), made.checksum(), "version {}", rec.version);
        }
        assert_ne!(v95_sim.checksum(), v96_sim.checksum(), "the rule changed nothing in the game, so the test shows little");
    }

    #[test]
    fn the_difficulty_and_the_rules_are_kept_and_played_back_whatever_the_settings() {
        let (rec, _) = play();
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert_eq!((back.header.difficulty, back.header.rules), (Difficulty::Hard, header().rules));
        // Played back, the recording's rules hold, whatever the settings say
        let playback = Playback::new(back);
        assert_eq!(Rules::for_frame(Some(&playback), None, Rules::default()), header().rules);
        // Recording, the settings as the game began are kept, and later changes do not count
        let mut recorder = Recorder::new(header());
        let on = Rules { climb: true, ..Rules::default() };
        assert_eq!(Rules::for_frame(None, Some(&mut recorder), on), on);
        let sim = demo_sim();
        recorder.after_tick(&Input::default(), &sim);
        assert_eq!(Rules::for_frame(None, Some(&mut recorder), Rules::default()), on);
        assert_eq!(recorder.finish(&sim).header.rules, on);
        // Neither: the settings
        assert_eq!(Rules::for_frame(None, None, on), on);
    }

    #[test]
    fn a_solo_replay_follows_the_recorded_fall_speed() {
        // Recorded with terrorists falling twice as fast, played back with the setting at 1: the
        // recording's speed holds; and the other way round
        for (recorded, live) in [(2.0, 1.0), (1.0, 3.0)] {
            let recorded_header = Header { rules: Rules { death_fall_speed: recorded, ..Rules::default() }, ..header() };
            let rec = Recording { version: VERSION, header: recorded_header, inputs: Vec::new(), checks: Vec::new(), radio: None };
            let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
            assert_eq!(back.header.rules.death_fall_speed, recorded);
            let playback = Playback::new(back);
            let mut sim = demo_sim();
            sim.death_fall_speed = live;
            Rules::for_frame(Some(&playback), None, Rules { death_fall_speed: live, ..Rules::default() }).apply(&mut sim);
            assert_eq!(sim.death_fall_speed, recorded);
            // Recording, the speed the game began with is kept
            let mut recorder = Recorder::new(header());
            assert_eq!(Rules::for_frame(None, Some(&mut recorder), Rules { death_fall_speed: recorded, ..Rules::default() }).death_fall_speed, recorded);
            recorder.after_tick(&Input::default(), &sim);
            assert_eq!(Rules::for_frame(None, Some(&mut recorder), Rules { death_fall_speed: live, ..Rules::default() }).death_fall_speed, recorded);
        }
    }

    #[test]
    fn a_solo_replay_follows_the_recorded_handling() {
        // Recorded with modern handling, played back with the setting original: the recording's
        // handling holds; and the other way round
        for (recorded, live) in [(true, false), (false, true)] {
            let recorded_header = Header { rules: Rules { modern_handling: recorded, ..Rules::default() }, ..header() };
            let rec = Recording { version: VERSION, header: recorded_header, inputs: Vec::new(), checks: Vec::new(), radio: None };
            let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
            assert_eq!(back.header.rules.modern_handling, recorded);
            let playback = Playback::new(back);
            let mut sim = demo_sim();
            sim.modern_handling = live;
            Rules::for_frame(Some(&playback), None, Rules { modern_handling: live, ..Rules::default() }).apply(&mut sim);
            assert_eq!(sim.modern_handling, recorded);
            // Recording, the handling the game began with is kept
            let mut recorder = Recorder::new(header());
            assert_eq!(Rules::for_frame(None, Some(&mut recorder), Rules { modern_handling: recorded, ..Rules::default() }).modern_handling, recorded);
            recorder.after_tick(&Input::default(), &sim);
            assert_eq!(Rules::for_frame(None, Some(&mut recorder), Rules { modern_handling: live, ..Rules::default() }).modern_handling, recorded);
        }
    }

    #[test]
    fn version_8_recordings_play_back_with_the_original_handling() {
        // Version 8: the header as it was, the fall speed kept but no handling (nor corpse_clear)
        // after it. No build wrote a version 9, so none is read.
        let rules = Rules { death_fall_speed: 2.0, modern_handling: true, ..header().rules };
        let rec = Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        for (old, read) in [(8, true), (9, false)] {
            let mut bytes = as_version(&rec, 41);
            let end = bytes.len() - 8 - COUNT;
            bytes.drain(end - 2..end + COUNT);
            bytes[7] = old;
            let back = Recording::from_bytes(&bytes);
            assert_eq!(back.is_ok(), read, "version {old}");
            if let Ok(back) = back {
                assert_eq!(back.header, Header { rules: Rules { modern_handling: false, terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, door_destroyed: false, blast_rules: false, rainbow_deaths: false, object_shapes: false, ledge_measure: false, corpse_clear: false, ..rules }, ..header() }, "version {old}");
            }
        }
        // A handling that is neither is refused, and so is a version after this one
        let mut bad = as_version(&rec, 41);
        let end = bad.len() - 8 - COUNT;
        bad[end - 2] = 2;
        assert!(Recording::from_bytes(&bad).is_err());
        let mut newer = rec.to_bytes();
        newer[7] = VERSION + 1;
        assert!(Recording::from_bytes(&newer).is_err());
    }

    /// The bytes after the magic of an empty recording with `rec`'s header
    fn header_len_of(rec: &Recording) -> usize {
        Recording { version: VERSION, header: rec.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes().len() - 8
    }

    /// How many bytes of rule flags end the header of a file of `version`
    fn flag_len(version: u8) -> usize {
        match version {
            TWO_WORDS_FROM.. => 16,
            WIDE_FLAGS_FROM.. => 8,
            RULE_FLAGS_FROM.. => 4,
            _ => 0,
        }
    }

    /// The file marked as `version`, one that has rule flags, with them in that version's four bytes
    pub(crate) fn older_form(bytes: &[u8], version: u8) -> Vec<u8> {
        assert!((RULE_FLAGS_FROM..WIDE_FLAGS_FROM).contains(&version));
        let mut out = bytes.to_vec();
        if out[7] >= WIDE_FLAGS_FROM {
            let end = header_len_of(&Recording::from_bytes(bytes).unwrap());
            out.drain(end - (flag_len(out[7]) - 4)..end);
        }
        out[7] = version;
        out
    }

    /// The file marked as `version`, one that has rule flags, with as many of them as that version writes
    pub(super) fn marked(bytes: &[u8], version: u8) -> Vec<u8> {
        let end = header_len_of(&Recording::from_bytes(bytes).unwrap());
        let mut out = bytes.to_vec();
        out.drain(end - (flag_len(bytes[7]) - flag_len(version))..end);
        out[7] = version;
        out
    }

    /// The bytes of a file of this version without the rule flags that end its header (as a file of an older version has it)
    fn drop_flags(rec: &Recording, bytes: &[u8]) -> Vec<u8> {
        let end = header_len_of(rec);
        let mut out = bytes.to_vec();
        out.drain(end - flag_len(out[7])..end);
        out
    }

    /// The bytes of a file without the radio lines' hash at its end (`Recording::radio`), as a file before version 100 has
    /// them
    fn without_radio(rec: &Recording) -> Vec<u8> {
        Recording { radio: None, ..rec.clone() }.to_bytes()
    }

    /// The file as version 18 wrote it: the header without its last four bytes, the team AI byte,
    /// the plan rules' byte, the heard-look rules' byte and the stand-in rules' byte
    fn as_version_18(rec: &Recording) -> Vec<u8> {
        let header_len = header_len_of(rec);
        let mut bytes = without_radio(rec);
        // Without the rule flags (version 104), which end the header
        let flags = flag_len(bytes[7]);
        bytes.drain(header_len - flags..header_len);
        let header_len = header_len - flags;
        bytes.drain(header_len - 4..header_len);
        bytes[7] = 18;
        bytes
    }

    /// The file as a version from 19 to the one before this wrote it: before 42 the header without
    /// the stand-in rules' byte, which is its last, before 31 without the heard-look rules' byte
    /// before it, and before 27 without the plan rules' byte before that; the other bytes are this
    /// version's (the rules after the version's own are off in `rec`)
    pub(super) fn as_version(rec: &Recording, version: u8) -> Vec<u8> {
        assert!((19..VERSION).contains(&version));
        let header_len = header_len_of(rec);
        let mut bytes = without_radio(rec);
        // Without the rule flags (version 104), which end the header
        let flags = flag_len(bytes[7]);
        bytes.drain(header_len - flags..header_len);
        let header_len = header_len - flags;
        if version < STAND_INS_FROM {
            bytes.remove(header_len - 1);
        }
        if version < 31 {
            bytes.remove(header_len - 2);
        }
        if version < 27 {
            bytes.remove(header_len - 3);
        }
        bytes[7] = version;
        bytes
    }

    /// The bytes after corpse_clear at the end of a version 31 to 41 header: the hunt's count (5), our
    /// hunt settings (5), the start modes (4), player_bodies (1), ladder_run (1), the team AI (1),
    /// the plan rules (1) and the heard-look rules (1)
    const COUNT: usize = 19;

    #[test]
    fn the_rules_of_a_recording_start_the_guns_issued_before_the_first_frame() {
        use crate::sim::arms::{StartModes, StartPref};
        use crate::weapon::Mode;
        let mut sim = demo_sim();
        sim.players[0].own = true;
        let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
        sim.arm(0, &[(std::rc::Rc::new(crate::weapon::parse(text).unwrap()), 2)]);
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Auto));
        Rules { start_modes: StartModes([StartPref::Single; 4]), ..Rules::default() }.apply(&mut sim);
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Single));
    }

    #[test]
    fn a_version_13_recording_plays_back_with_every_gun_starting_as_the_original_has_it() {
        use crate::sim::arms::{StartModes, StartPref};
        let chosen = StartModes([StartPref::Single, StartPref::Burst, StartPref::Auto, StartPref::Inherit]);
        let rules = Rules { start_modes: chosen, ..header().rules };
        let rec = Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = as_version(&rec, 41);
        assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules.start_modes, chosen);
        // Version 13 ended the header before the start modes (and player_bodies, ladder_run)
        let end = bytes.len() - 9 - 4;
        bytes.drain(end - 4..end + 5);
        bytes[7] = 13;
        let back = Recording::from_bytes(&bytes).unwrap();
        assert_eq!(back.header, Header { rules: Rules { start_modes: StartModes::default(), terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, door_destroyed: false, blast_rules: false, rainbow_deaths: false, object_shapes: false, ledge_measure: false, ..rules }, ..header() });
        assert_eq!(back.header.rules.start_modes, StartModes([StartPref::Inherit; 4]));
        // A start mode that is none is refused
        let mut bad = as_version(&rec, 41);
        let end = bad.len() - 9 - 4;
        bad[end - 1] = 5;
        assert!(Recording::from_bytes(&bad).is_err());
    }

    #[test]
    fn a_version_14_recording_plays_back_with_the_player_walking_through_bodies() {
        let rec = Recording { version: VERSION, header: Header { rules: Rules { player_bodies: true, ..header().rules }, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = as_version(&rec, 41);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.player_bodies);
        // Version 14 ended the header after the start modes
        let end = bytes.len() - 9 - 2;
        bytes.drain(end - 2..end + 3);
        bytes[7] = 14;
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(!back.header.rules.player_bodies);
        assert_eq!(back.header, before_slopes(before_barks(header())));
        // Nothing but a game played alone turns it on, and a playback sets it from the file
        assert!(!Rules::default().player_bodies);
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(!sim.player_bodies);
        // A switch that is neither is refused
        let mut bad = as_version(&rec, 41);
        let end = bad.len() - 9 - 2;
        bad[end - 2] = 2;
        assert!(Recording::from_bytes(&bad).is_err());
    }

    #[test]
    fn a_recording_plays_back_with_the_start_modes_it_was_made_with() {
        use crate::sim::arms::{StartModes, StartPref};
        let recorded = StartModes([StartPref::Single; 4]);
        let rec = Recording { version: VERSION, header: Header { rules: Rules { start_modes: recorded, ..Rules::default() }, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let playback = Playback::new(Recording::from_bytes(&rec.to_bytes()).unwrap());
        let mut sim = demo_sim();
        let live = Rules { start_modes: StartModes::default(), ..Rules::default() };
        Rules::for_frame(Some(&playback), None, live).apply(&mut sim);
        assert_eq!(sim.start_modes, recorded);
    }

    #[test]
    fn a_hunt_keeps_its_terrorist_count_and_older_files_have_the_old_default() {
        // Asked for 20, or for 12, or for none (the default): each comes back as it was
        for asked in [Some(20), Some(12), None] {
            let rec = Recording { version: VERSION, header: Header { terrorists: asked, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
            let bytes = rec.to_bytes();
            assert_eq!(bytes[7], VERSION);
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.terrorists, asked);
        }
        // A version 11 file has no count: its hunts placed the default of then
        let rec = Recording { version: VERSION, header: Header { terrorists: None, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = as_version(&rec, 41);
        let end = bytes.len() - 8 - COUNT;
        bytes.drain(end..end + COUNT);
        bytes[7] = 11;
        assert_eq!(Recording::from_bytes(&bytes).unwrap().header, before_slopes(before_barks(header())));
    }

    #[test]
    fn a_hunt_keeps_our_settings_and_older_files_have_them_off() {
        use crate::mission::HuntOptions;
        // Each comes back as it was played, a count past the menu's too
        for hunt in [HuntOptions::default(), HuntOptions { safe_metres: 20, uncapped: false }, HuntOptions { safe_metres: 0, uncapped: true }, HuntOptions { safe_metres: 30, uncapped: true }] {
            let rec = Recording { version: VERSION, header: Header { terrorists: Some(60), hunt, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
            let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
            assert_eq!((back.header.hunt, back.header.terrorists), (hunt, Some(60)));
        }
        // A version 12 file has the count and nothing after it: its hunts were placed as the game's
        let played = Header { terrorists: Some(12), hunt: HuntOptions { safe_metres: 20, uncapped: true }, ..header() };
        let rec = Recording { version: VERSION, header: played.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = as_version(&rec, 41);
        let end = bytes.len() - 8 - COUNT;
        bytes.drain(end + 5..end + COUNT);
        bytes[7] = 12;
        assert_eq!(Recording::from_bytes(&bytes).unwrap().header, before_slopes(before_barks(Header { hunt: HuntOptions::default(), ..played })));
        // An uncapped switch that is neither is refused
        let mut bad = as_version(&rec, 41);
        let end = bad.len() - 9 - 2;
        bad[end - 7] = 2;
        assert!(Recording::from_bytes(&bad).is_err());
    }

    #[test]
    fn a_version_15_recording_plays_back_with_a_ladder_climbed_at_one_pace() {
        let rec = Recording { version: VERSION, header: Header { rules: Rules { ladder_run: true, ..header().rules }, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = as_version(&rec, 41);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.ladder_run);
        // Version 15 ended the header after player_bodies
        let end = bytes.len() - 9 - 2;
        bytes.drain(end - 1..end + 3);
        bytes[7] = 15;
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(!back.header.rules.ladder_run);
        assert_eq!(back.header, before_slopes(before_barks(header())));
        // Nothing but a game played alone turns it on, and a playback sets it from the file
        assert!(!Rules::default().ladder_run);
        let mut sim = demo_sim();
        sim.ladder_run = true;
        Rules::for_frame(Some(&Playback::new(back)), None, Rules { ladder_run: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.ladder_run);
        // A switch that is neither is refused
        let mut bad = as_version(&rec, 41);
        let end = bad.len() - 9 - 2;
        bad[end - 1] = 2;
        assert!(Recording::from_bytes(&bad).is_err());
    }

    #[test]
    fn a_version_10_recording_plays_back_with_bodies_falling_as_the_original_lays_them() {
        // Version 10: the handling kept but no corpse_clear after it
        let rules = Rules { modern_handling: true, corpse_clear: true, ..header().rules };
        let rec = Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = as_version(&rec, 41);
        assert_eq!(rec.to_bytes()[7], VERSION);
        assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, Rules { terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, door_destroyed: false, blast_rules: false, rainbow_deaths: false, object_shapes: false, ledge_measure: false, ..rules });
        let end = bytes.len() - 8 - COUNT;
        bytes.drain(end - 1..end + COUNT);
        bytes[7] = 10;
        let back = Recording::from_bytes(&bytes).unwrap();
        assert_eq!(back.header, Header { rules: Rules { corpse_clear: false, terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, door_destroyed: false, blast_rules: false, rainbow_deaths: false, object_shapes: false, ledge_measure: false, ..rules }, ..header() });
        // A corpse_clear that is neither is refused
        let mut bad = as_version(&rec, 41);
        let end = bad.len() - 8 - COUNT;
        bad[end - 1] = 2;
        assert!(Recording::from_bytes(&bad).is_err());
    }

    #[test]
    fn a_version_7_recording_plays_back_with_terrorists_falling_at_their_motions_pace() {
        // A version 7 file: the header as it was, without the fall speed, the handling and
        // corpse_clear after the rules
        let rec = Recording { version: VERSION, header: header(), inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = as_version(&rec, 41);
        assert_eq!(rec.to_bytes()[7], VERSION);
        // The header ends with the fall speed, the handling, corpse_clear and the hunt's count;
        // after them come no inputs and no checksums
        let end = bytes.len() - 8 - COUNT;
        bytes.drain(end - 6..end + COUNT);
        bytes[7] = 7;
        let back = Recording::from_bytes(&bytes).unwrap();
        assert_eq!(back.header, Header { rules: Rules { death_fall_speed: 1.0, terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, door_destroyed: false, blast_rules: false, rainbow_deaths: false, object_shapes: false, ledge_measure: false, modern_handling: false, corpse_clear: false, ..header().rules }, ..header() });
        // A speed that is no speed is refused
        let mut bad = as_version(&rec, 41);
        let end = bad.len() - 8 - COUNT - 2;
        bad[end - 4..end].copy_from_slice(&0.0f32.to_le_bytes());
        assert!(Recording::from_bytes(&bad).is_err());
    }

    #[test]
    fn a_recording_is_small() {
        let (rec, _) = play();
        // The mouse sweeps all the time here, and still it is a few bytes a tick
        let size = rec.to_bytes().len();
        assert!(size < 400 * 4 + 300, "{size} bytes");
    }

    #[test]
    fn a_still_mouse_and_steady_buttons_cost_a_byte_a_tick() {
        let mut rec = play().0;
        rec.inputs = vec![Input { forward: true, run: true, ..Input::default() }; 1000];
        rec.checks.clear();
        let with = rec.to_bytes().len();
        rec.inputs.clear();
        assert_eq!(with - rec.to_bytes().len(), 1000 + 2);
    }

    #[test]
    fn angles_survive_any_mouse_path_including_going_round() {
        let mut rec = play().0;
        // Spins, sudden flicks of half a turn, and rests, in both directions
        let path = [0.0, 0.01, 359.99, 0.0, 180.0, 359.0, 1.0, 270.0, 90.0, 90.0, 0.0, 359.9945, 180.0];
        rec.inputs = path.iter().flat_map(|&a| [a, -a]).map(|a| {
            let mut i = Input::default();
            i.set_look(a, (a / 4.0 - 40.0).clamp(-89.0, 89.0));
            i
        }).collect();
        rec.checks.clear();
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert_eq!(back.inputs, rec.inputs);
    }

    #[test]
    fn angles_are_kept_to_a_65536th_of_a_turn() {
        use crate::sim::{dequantize, quantize};
        for degrees in [0.0, 0.003, 12.5, 90.0, 179.99, 359.99, -1.0, -90.0, 725.0] {
            let back = dequantize(quantize(degrees));
            let off = (back - degrees.rem_euclid(360.0)).abs();
            assert!(off.min(360.0 - off) <= 0.0028, "{degrees} came back as {back}");
        }
        // Right angles are exact, and a full turn is no turn
        assert_eq!(dequantize(quantize(90.0)), 90.0);
        assert_eq!(quantize(360.0), 0);
        assert_eq!(quantize(-90.0), 49152);
        let mut i = Input::default();
        i.set_look(45.0, -45.0);
        assert_eq!(i.look(), (45.0, -45.0));
    }

    #[test]
    fn playing_it_back_gives_the_same_game_all_the_way() {
        let (rec, sum) = play();
        let mut sim = demo_sim();
        assert_eq!(rec.replay(&mut sim), Ok(()));
        assert_eq!(sim.checksum(), sum);
    }

    #[test]
    fn a_changed_input_is_caught_at_the_next_checkpoint() {
        let (mut rec, _) = play();
        // Stop firing at tick 105: the game goes its own way from there
        rec.inputs[105].fire = false;
        rec.inputs[106].fire = false;
        rec.inputs[107].fire = false;
        let mut sim = demo_sim();
        let d = rec.replay(&mut sim).unwrap_err();
        assert_eq!(d.tick, 120);
    }

    #[test]
    fn damaged_files_are_refused() {
        let (rec, _) = play();
        let bytes = rec.to_bytes();
        assert!(Recording::from_bytes(&bytes[..bytes.len() - 3]).is_err());
        assert!(Recording::from_bytes(b"not a demo at all").is_err());
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(Recording::from_bytes(&longer).is_err());
    }

    #[test]
    fn a_version_16_recording_plays_back_with_every_door_opening_all_the_way() {
        let rec = Recording { version: VERSION, header: Header { rules: Rules { free_doors: true, ..header().rules }, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = rec.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.free_doors);
        // Version 16 wrote the same bytes but the team AI's, and no door could stop part open then
        let mut bytes = as_version_18(&rec);
        bytes[7] = 16;
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(!back.header.rules.free_doors);
        assert_eq!(back.header, before_slopes(before_barks(header())));
        // Nothing turns it on yet, and a playback sets it from the file
        assert!(!Rules::default().free_doors);
        let mut sim = demo_sim();
        sim.free_doors = true;
        Rules::for_frame(Some(&Playback::new(back)), None, Rules { free_doors: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.free_doors);
        // A game recorded as version 16 plays back to the same checksums
        let (rec, _) = play();
        let mut old = as_version_18(&rec);
        old[7] = 16;
        let back = Recording::from_bytes(&old).unwrap();
        assert_eq!(back.replay(&mut demo_sim()), Ok(()));
    }

    #[test]
    fn a_version_17_recording_plays_back_with_grenades_meeting_what_is_solid_around_the_players() {
        let rec = Recording { version: VERSION, header: Header { rules: Rules { thrown_collision: true, ..header().rules }, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = rec.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.thrown_collision);
        // Version 17 wrote the same bytes but the team AI's, and its grenades met only what was solid round the players
        let mut bytes = as_version_18(&rec);
        bytes[7] = 17;
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(!back.header.rules.thrown_collision);
        assert_eq!(back.header, before_slopes(before_barks(header())));
        // A bare sim has it off; a playback sets it from the file
        assert!(!Rules::default().thrown_collision);
        let mut sim = demo_sim();
        sim.thrown_collision = true;
        Rules::for_frame(Some(&Playback::new(back)), None, Rules { thrown_collision: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.thrown_collision);
        // A game recorded as version 17 plays back to the same checksums
        let (rec, _) = play();
        let mut old = as_version_18(&rec);
        old[7] = 17;
        let back = Recording::from_bytes(&old).unwrap();
        assert_eq!(back.replay(&mut demo_sim()), Ok(()));
    }

    #[test]
    fn a_recording_header_carries_rainbow_ai() {
        for elite in [false, true] {
            let rec = Recording { version: VERSION, header: Header { rules: Rules { rainbow_ai_elite: elite, ..header().rules }, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
            let bytes = rec.to_bytes();
            assert_eq!(bytes[7], VERSION);
            let back = Recording::from_bytes(&bytes).unwrap();
            assert_eq!(back.header.rules.rainbow_ai_elite, elite);
            assert_eq!(back, rec);
        }
        // A switch that is neither is refused: versions 26 and 27 know all eight bits, version 25
        // only seven
        let rec = Recording { version: VERSION, header: header(), inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bad = rec.to_bytes();
        let end = bad.len() - 26 - 2;
        bad[end] = 128;
        assert!(Recording::from_bytes(&bad).is_ok());
        let mut bad = as_version(&rec, 26);
        let end = bad.len() - 8 - 1;
        bad[end] = 128;
        assert!(Recording::from_bytes(&bad).is_ok());
        bad[7] = 25;
        assert!(Recording::from_bytes(&bad).is_err());
        // The default is the original's team
        assert!(!Rules::default().rainbow_ai_elite);
    }

    #[test]
    fn an_old_recording_reads_as_original_ai() {
        let rec = Recording { version: VERSION, header: Header { rules: Rules { rainbow_ai_elite: true, ..header().rules }, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        // Version 18 wrote the same header without the team AI byte, which is its last
        let bytes = as_version_18(&rec);
        assert_eq!(bytes[7], 18);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(!back.header.rules.rainbow_ai_elite);
        assert_eq!(back.header, before_slopes(before_barks(header())));
        // A playback sets it from the file: the elite team's free doors are off then
        let mut sim = demo_sim();
        sim.free_doors = true;
        Rules::for_frame(Some(&Playback::new(back)), None, Rules { rainbow_ai_elite: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.free_doors);
        // A game recorded as version 18 plays back to the same checksums
        let (rec, _) = play();
        let old = as_version_18(&rec);
        let back = Recording::from_bytes(&old).unwrap();
        assert!(!back.header.rules.rainbow_ai_elite);
        assert_eq!(back.replay(&mut demo_sim()), Ok(()));
    }

    #[test]
    fn the_fluid_doors_setting_frees_the_doors_and_is_kept_from_version_167() {
        assert!(!Rules::live(&LiveSettings::default(), false, &[]).free_doors, "off until it is set");
        let on = Rules::live(&LiveSettings { fluid_doors: true, ..LiveSettings::default() }, false, &[]);
        assert!(on.free_doors);
        let mut sim = demo_sim();
        on.apply(&mut sim);
        assert!(sim.free_doors);
        let rec = |rules| Recording { version: VERSION, header: Header { rules: Rules { free_doors: rules, ..header().rules }, ..header() }, inputs: vec![Input { door: 10, ..Input::default() }], checks: Vec::new(), radio: None };
        let back = Recording::from_bytes(&rec(true).to_bytes()).unwrap();
        assert_eq!((VERSION, back.header.rules.free_doors, back.inputs[0].door), (215, true, 10));
    }

    #[test]
    fn a_version_165_recording_reads_as_before_with_and_without_the_elite_team() {
        for elite in [false, true] {
            let rules = Rules { rainbow_ai_elite: elite, ..header().rules };
            let rec = Recording { version: VERSION, header: Header { rules, ..header() }, inputs: vec![Input { forward: true, ..Input::default() }], checks: Vec::new(), radio: None };
            let bytes = marked(&rec.to_bytes(), 165);
            let back = Recording::from_bytes(&bytes).unwrap();
            assert_eq!((back.header.rules.free_doors, back.header.rules.rainbow_ai_elite, back.inputs[0].door), (false, elite, 0));
            let mut sim = demo_sim();
            Rules::for_frame(Some(&Playback::new(back)), None, Rules { free_doors: true, ..Rules::default() }).apply(&mut sim);
            assert_eq!(sim.free_doors, elite);
        }
    }

    #[test]
    fn rainbow_ai_elite_turns_the_doors_free_in_the_rules() {
        let mut sim = demo_sim();
        assert!(!sim.free_doors);
        Rules { rainbow_ai_elite: true, ..Rules::default() }.apply(&mut sim);
        assert!(sim.free_doors);
        Rules::default().apply(&mut sim);
        assert!(!sim.free_doors);
        // A file from versions 17 and 18 keeps its own say
        Rules { free_doors: true, ..Rules::default() }.apply(&mut sim);
        assert!(sim.free_doors);
    }

    #[test]
    fn a_v20_file_keeps_the_original_brain_flag() {
        for (elite, brain) in [(false, false), (true, false), (false, true), (true, true)] {
            let rules = Rules { rainbow_ai_elite: elite, original_brain: brain, ..header().rules };
            let rec = Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
            let bytes = rec.to_bytes();
            assert_eq!(bytes[7], VERSION);
            assert_eq!(bytes[bytes.len() - 26 - 2], elite as u8 | (brain as u8) << 1);
            let back = Recording::from_bytes(&bytes).unwrap();
            assert_eq!((back.header.rules.rainbow_ai_elite, back.header.rules.original_brain), (elite, brain));
            assert_eq!(back, rec);
        }
        assert!(!Rules::default().original_brain);
    }

    #[test]
    fn a_v19_file_reads_the_elite_byte_as_before_and_the_brain_off() {
        let rules = Rules { rainbow_ai_elite: true, original_brain: true, ..header().rules };
        let rec = Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let mut bytes = as_version(&rec, 19);
        let at = bytes.len() - 8 - 1;
        bytes[at] = 1;
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.rainbow_ai_elite);
        assert!(!back.header.rules.original_brain);
        // Version 19 knew only 0 and 1 there
        bytes[at] = 2;
        assert!(Recording::from_bytes(&bytes).is_err());
        bytes[at] = 0;
        assert!(!Recording::from_bytes(&bytes).unwrap().header.rules.rainbow_ai_elite);
    }

    #[test]
    fn older_files_replay_with_the_original_brain_off() {
        let live = Rules { original_brain: true, ..Rules::default() };
        let (rec, _) = play();
        // Older headers: versions 19 and 18, and the oldest kept (5, with the old cap)
        let mut files = Vec::new();
        let mut v19 = as_version(&rec, 19);
        let at = v19.len() - 9 - 1;
        v19[at] = 0;
        files.push(v19);
        files.push(as_version_18(&rec));
        let mut v5 = rec.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        files.push(v5.to_bytes());
        for bytes in files {
            let back = Recording::from_bytes(&bytes).unwrap();
            let mut sim = demo_sim();
            sim.original_brain = true;
            Rules::for_frame(Some(&Playback::new(back.clone())), None, live).apply(&mut sim);
            assert!(!sim.original_brain, "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        // A live game's own rules turn it on
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.original_brain);
    }

    /// A walk on a stick: pushed lightly and then fully, the rule as given
    fn play_on_a_stick(rule: bool) -> (Recording, u64) {
        let rules = Rules { analog_walk: rule, ..header().rules };
        let mut sim = demo_sim();
        rules.apply(&mut sim);
        let mut recorder = Recorder::new(Header { rules, ..header() });
        for tick in 0..240u32 {
            let input = Input { forward: tick < 200, stick: [0, 3, 8, 15][(tick / 40 % 4) as usize], ..Input::default() };
            sim.tick(&[input], TICK);
            recorder.after_tick(&input, &sim);
        }
        let sum = sim.checksum();
        (recorder.finish(&sim), sum)
    }

    #[test]
    fn a_v22_file_keeps_the_analog_walk_and_plays_back_exact() {
        let (rec, sum) = play_on_a_stick(true);
        let bytes = rec.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.analog_walk);
        assert_eq!(back, rec);
        let mut sim = demo_sim();
        back.header.rules.apply(&mut sim);
        assert_eq!(back.replay(&mut sim), Ok(()));
        assert_eq!(sim.checksum(), sum);
        // The same inputs with the rule off are another game, which the rule is for
        let (_, off) = play_on_a_stick(false);
        assert_ne!(off, sum);
        assert!(!Rules::default().analog_walk);
    }

    #[test]
    fn the_smart_aim_is_kept_by_version_22_and_older_files_replay_without_it() {
        let live = Rules { smart_aim: true, ..Rules::default() };
        assert!(!Rules::default().smart_aim);
        let (rec, _) = play();
        let rec = Recording { header: Header { rules: Rules { smart_aim: true, ..rec.header.rules }, ..rec.header }, ..rec };
        let bytes = rec.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.smart_aim);
        // Version 21 knew three bits there, and refuses the fourth
        let v21 = as_version(&Recording { inputs: Vec::new(), checks: Vec::new(), ..rec.clone() }, 21);
        assert!(Recording::from_bytes(&v21).is_err());
        // An older file plays with the rule off, whatever a live game would set
        let old = as_version(&Recording { header: Header { rules: Rules { smart_aim: false, ..rec.header.rules }, ..rec.header.clone() }, ..rec.clone() }, 21);
        let back = Recording::from_bytes(&old).unwrap();
        let mut sim = demo_sim();
        sim.smart_aim = true;
        Rules::for_frame(Some(&Playback::new(back)), None, live).apply(&mut sim);
        assert!(!sim.smart_aim);
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.smart_aim);
    }

    #[test]
    fn the_terrorist_doors_are_kept_by_version_23_and_older_files_replay_without_them() {
        let live = Rules { terrorist_doors: true, ..Rules::default() };
        assert!(!Rules::default().terrorist_doors);
        let (rec, _) = play();
        let rec = Recording { header: Header { rules: Rules { terrorist_doors: true, ..rec.header.rules }, ..rec.header }, ..rec };
        let bytes = rec.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.terrorist_doors);
        // Version 22 knew four bits there, and refuses the fifth
        let v22 = as_version(&Recording { inputs: Vec::new(), checks: Vec::new(), ..rec.clone() }, 22);
        assert!(Recording::from_bytes(&v22).is_err());
        // An older file plays with the rule off, whatever a live game would set
        let old = as_version(&Recording { header: Header { rules: Rules { terrorist_doors: false, ..rec.header.rules }, ..rec.header.clone() }, ..rec.clone() }, 22);
        let back = Recording::from_bytes(&old).unwrap();
        let mut sim = demo_sim();
        sim.terrorist_doors = true;
        Rules::for_frame(Some(&Playback::new(back)), None, live).apply(&mut sim);
        assert!(!sim.terrorist_doors);
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.terrorist_doors);
    }

    /// A walk about the demo room, with fear and stealth as given
    fn play_afraid(rule: bool) -> (Recording, u64) {
        let rules = Rules { fear_and_stealth: rule, ..header().rules };
        let mut sim = demo_sim();
        rules.apply(&mut sim);
        let mut recorder = Recorder::new(Header { rules, ..header() });
        for tick in 0..300u32 {
            let input = Input { forward: tick < 240, right: tick % 90 < 20, ..Input::default() };
            sim.tick(&[input], TICK);
            recorder.after_tick(&input, &sim);
        }
        let sum = sim.checksum();
        (recorder.finish(&sim), sum)
    }

    #[test]
    fn a_game_with_fear_and_stealth_plays_back_exact() {
        let (rec, sum) = play_afraid(true);
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert!(back.header.rules.fear_and_stealth);
        let mut sim = demo_sim();
        back.header.rules.apply(&mut sim);
        assert_eq!(back.replay(&mut sim), Ok(()));
        assert_eq!(sim.checksum(), sum);
        // The walk rolled for noise, which the rule's own draws show
        assert!(sim.players[0].steps.rolls > 0);
        // The same inputs without it are another game
        let (_, off) = play_afraid(false);
        assert_ne!(off, sum);
    }

    #[test]
    fn fear_and_stealth_are_kept_by_version_24_and_older_files_replay_without_them() {
        let live = Rules { fear_and_stealth: true, ..Rules::default() };
        assert!(!Rules::default().fear_and_stealth);
        let (rec, _) = play();
        let rec = Recording { header: Header { rules: Rules { fear_and_stealth: true, ..rec.header.rules }, ..rec.header }, ..rec };
        let bytes = rec.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.fear_and_stealth);
        // Version 23 knew five bits there, and refuses the sixth
        let v23 = as_version(&Recording { inputs: Vec::new(), checks: Vec::new(), ..rec.clone() }, 23);
        assert!(Recording::from_bytes(&v23).is_err());
        // Older files (23, 18, and the oldest kept, 5) play with the rule off, whatever a live
        // game would set, and to the same checksums
        let (plain, _) = play();
        let v23 = as_version(&plain, 23);
        let mut v5 = plain.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        for bytes in [v23, as_version_18(&plain), v5.to_bytes()] {
            let back = Recording::from_bytes(&bytes).unwrap();
            let mut sim = demo_sim();
            sim.fear_and_stealth = true;
            Rules::for_frame(Some(&Playback::new(back.clone())), None, live).apply(&mut sim);
            assert!(!sim.fear_and_stealth, "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.fear_and_stealth);
    }

    #[test]
    fn the_team_search_is_kept_by_version_25_and_older_files_replay_with_the_rule_off() {
        // The replays are of games with no search in them (recordings hold no orders), so they show that
        // the rule's absence leaves every old file's checksums as they were
        let live = Rules { team_search: true, ..Rules::default() };
        assert!(!Rules::default().team_search);
        let (rec, _) = play();
        let rec = Recording { header: Header { rules: Rules { team_search: true, ..rec.header.rules }, ..rec.header }, ..rec };
        let bytes = rec.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.team_search);
        // The rule is bit 6 (value 64) of the byte that holds the elite team's bit, which is last
        let empty = Recording { inputs: Vec::new(), checks: Vec::new(), ..rec.clone() }.to_bytes();
        assert_eq!(empty[empty.len() - 26 - 2] & 64, 64);
        // Version 24 knew six bits there, and refuses the seventh
        let v24 = as_version(&Recording { inputs: Vec::new(), checks: Vec::new(), ..rec.clone() }, 24);
        assert!(Recording::from_bytes(&v24).is_err());
        // Older files (24, 23, 18, and the oldest kept, 5) play with the rule off, whatever a
        // live game would set, and to the same checksums
        let (plain, _) = play();
        let (v24, v23) = (as_version(&plain, 24), as_version(&plain, 23));
        let mut v5 = plain.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        for bytes in [v24, v23, as_version_18(&plain), v5.to_bytes()] {
            let back = Recording::from_bytes(&bytes).unwrap();
            let mut sim = demo_sim();
            sim.team_search = true;
            Rules::for_frame(Some(&Playback::new(back.clone())), None, live).apply(&mut sim);
            assert!(!sim.team_search, "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.team_search);
    }

    #[test]
    fn a_game_with_the_team_search_rule_on_keeps_it_in_its_header_and_replays_exact() {
        // Orders are not in a recording, so this shows the header's round trip and that the rule being on
        // changes nothing of a game with no search ordered; a search itself is covered where a squad runs
        let rules = Rules { team_search: true, ..header().rules };
        let mut sim = demo_sim();
        rules.apply(&mut sim);
        let mut recorder = Recorder::new(Header { rules, ..header() });
        for tick in 0..300u32 {
            let input = Input { forward: tick < 200, right: tick % 90 < 20, ..Input::default() };
            sim.tick(&[input], TICK);
            recorder.after_tick(&input, &sim);
        }
        let sum = sim.checksum();
        let rec = recorder.finish(&sim);
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert!(back.header.rules.team_search);
        let mut again = demo_sim();
        back.header.rules.apply(&mut again);
        assert!(again.team_search);
        assert_eq!(back.replay(&mut again), Ok(()));
        assert_eq!(again.checksum(), sum);
    }

    #[test]
    fn a_game_replaying_a_file_from_before_the_rule_refuses_a_search_order_and_its_checksums_hold() {
        // The file holds no orders: this is the game that replays it (the rule off) being asked to search
        use crate::sim::squad::{Command, Squad};
        let (plain, sum) = play();
        let v24 = as_version(&plain, 24);
        let back = Recording::from_bytes(&v24).unwrap();
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back.clone())), None, Rules { team_search: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.team_search);
        // The order is refused where the rule is off, and changes nothing the checksum covers
        let mut squad = Squad::new(None);
        squad.enlist_at(&mut sim, 0, &[[100.0, 0.0, -350.0]], 1);
        let before = sim.checksum();
        for c in [Command::TeamSearch, Command::TeamSearchCareful] {
            assert_eq!(squad.command(&mut sim, 0, c), "Search is off");
            assert_eq!(squad.searching(), None);
        }
        assert_eq!(sim.checksum(), before);
        // The file itself still replays to the checksums it holds
        let mut again = demo_sim();
        assert_eq!(back.replay(&mut again), Ok(()));
        assert_eq!(again.checksum(), sum);
    }

    /// A walk about the demo room, with the ladders of the level's wall strips as given
    fn play_walled(rule: bool) -> (Recording, u64) {
        let rules = Rules { ladder_walls: rule, ..header().rules };
        let mut sim = demo_sim();
        rules.apply(&mut sim);
        assert_eq!(sim.ladder_walls, rule);
        let mut recorder = Recorder::new(Header { rules, ..header() });
        for tick in 0..120u32 {
            let input = Input { forward: tick < 100, ..Input::default() };
            sim.tick(&[input], TICK);
            recorder.after_tick(&input, &sim);
        }
        let sum = sim.checksum();
        (recorder.finish(&sim), sum)
    }

    #[test]
    fn a_game_with_the_ladder_walls_plays_back_exact() {
        let (rec, sum) = play_walled(true);
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert!(back.header.rules.ladder_walls);
        let mut sim = demo_sim();
        back.header.rules.apply(&mut sim);
        assert!(sim.ladder_walls);
        assert_eq!(back.replay(&mut sim), Ok(()));
        assert_eq!(sim.checksum(), sum);
    }

    #[test]
    fn the_ladder_walls_are_kept_by_version_26_and_older_files_replay_without_them() {
        let live = Rules { ladder_walls: true, ..Rules::default() };
        assert!(!Rules::default().ladder_walls);
        let (rec, _) = play();
        let rec = Recording { header: Header { rules: Rules { ladder_walls: true, ..rec.header.rules }, ..rec.header }, ..rec };
        let bytes = rec.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.ladder_walls);
        // The rule is the byte's top bit, and the bits under it are not touched
        let (plain, _) = play();
        let (a, b) = (plain.to_bytes(), Recording { header: Header { rules: Rules { ladder_walls: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() }.to_bytes());
        let differing: Vec<_> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (x ^ y, i)).collect();
        assert_eq!(differing.iter().map(|d| d.0).collect::<Vec<_>>(), vec![128], "{differing:?}");
        // A version 26 file with the search order's bit (6) and this rule's (7) both set keeps both
        let both = Recording { header: Header { rules: Rules { team_search: true, contact_return_fire: true, ladder_walls: true, ..rec.header.rules }, ..rec.header.clone() }, ..rec.clone() };
        let back = Recording::from_bytes(&both.to_bytes()).unwrap();
        assert!(back.header.rules.team_search && back.header.rules.ladder_walls);
        assert_eq!(back, both);
        // Versions 24 and 25 knew six and seven bits there, and refuse the top one
        for old in [24u8, 25] {
            let file = as_version(&Recording { inputs: Vec::new(), checks: Vec::new(), ..rec.clone() }, old);
            assert!(Recording::from_bytes(&file).is_err(), "version {old}");
        }
        // And a version 25 file with only the search order's bit reads, with this rule off
        let v25 = as_version(&Recording { header: Header { rules: Rules { team_search: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() }, 25);
        let back = Recording::from_bytes(&v25).unwrap();
        assert!(back.header.rules.team_search && !back.header.rules.ladder_walls);
        // Older files (24, 23, 18, and the oldest kept, 5) play with the rule off, whatever a live
        // game would set, and to the same checksums
        let (v24, v23) = (as_version(&plain, 24), as_version(&plain, 23));
        let mut v5 = plain.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        let v25 = as_version(&plain, 25);
        for bytes in [v25, v24, v23, as_version_18(&plain), v5.to_bytes()] {
            let back = Recording::from_bytes(&bytes).unwrap();
            let mut sim = demo_sim_with_strips();
            sim.set_ladder_walls(true);
            Rules::for_frame(Some(&Playback::new(back.clone())), None, live).apply(&mut sim);
            assert!(!sim.ladder_walls, "version {}", bytes[7]);
            // Played with a level that has wall strips loaded, as a game's replay has, and the rule off
            assert_eq!(back.replay(&mut demo_sim_with_strips()), Ok(()), "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.ladder_walls);
    }

    #[test]
    fn older_files_replay_with_the_analog_walk_off() {
        let live = Rules { analog_walk: true, ..Rules::default() };
        let (rec, _) = play();
        let v20 = as_version(&rec, 20);
        let mut files = vec![v20, as_version_18(&rec)];
        // Version 20 knew two bits there, and refuses the third
        let mut bad = as_version(&Recording { inputs: Vec::new(), checks: Vec::new(), ..rec.clone() }, 21);
        let at = bad.len() - 8 - 1;
        bad[at] = 4;
        assert!(Recording::from_bytes(&bad).is_ok(), "version 21 knows it");
        bad[7] = 20;
        assert!(Recording::from_bytes(&bad).is_err());
        let mut v5 = rec.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        files.push(v5.to_bytes());
        for bytes in files {
            let back = Recording::from_bytes(&bytes).unwrap();
            let mut sim = demo_sim();
            sim.analog_walk = true;
            Rules::for_frame(Some(&Playback::new(back.clone())), None, live).apply(&mut sim);
            assert!(!sim.analog_walk, "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.analog_walk);
    }

    #[test]
    fn the_plan_execution_rule_is_kept_by_version_27_and_older_files_replay_with_it_off() {
        // Recordings hold no team, so the replays show that the rule's absence leaves every old
        // file's checksums as they were
        let live = Rules { plan_execution: true, ..Rules::default() };
        assert!(!Rules::default().plan_execution);
        assert!(live_plan_execution(&[]) && !live_plan_execution(&["plan_execution".to_string()]));
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { plan_execution: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.plan_execution);
        assert_eq!(back, on);
        // The rule is bit 0 of a byte of its own, the header's last, after the full byte of the
        // elite team's bit; nothing else differs from the file with it off
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { plan_execution: true, ..header().rules }));
        assert_eq!(a.len(), b.len());
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 26 - 1, 1)]);
        // With every rule of the byte before it on, both bytes are whole
        let all = Rules { rainbow_ai_elite: true, original_brain: true, analog_walk: true, smart_aim: true, terrorist_doors: true, fear_and_stealth: true, team_search: true, contact_return_fire: true, ladder_walls: true, plan_execution: true, ..header().rules };
        let full = empty(all);
        assert_eq!((full[full.len() - 26 - 2], full[full.len() - 26 - 1]), (255, 1));
        assert_eq!(Recording::from_bytes(&full).unwrap().header.rules, all);
        // A bit of the byte no rule had in version 27 is refused in a file of it
        for bit in 1..8 {
            let mut bad = as_version(&Recording { version: VERSION, header: Header { rules: all, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }, 27);
            let at = bad.len() - 8 - 1;
            bad[at] |= 1 << bit;
            assert!(Recording::from_bytes(&bad).is_err(), "bit {bit}");
        }
        // In version 41's files bits 0 to 3 are rules; any other bit is refused
        for bit in 4..8 {
            let mut bad = as_version(&Recording::from_bytes(&full).unwrap(), 41);
            let at = bad.len() - 9 - 1;
            bad[at] |= 1 << bit;
            assert!(Recording::from_bytes(&bad).is_err(), "bit {bit}");
        }
        let mut newer = full.clone();
        newer[7] = VERSION + 1;
        assert!(Recording::from_bytes(&newer).is_err());
        // Older files (26, 25, 24, 23, 18, and the oldest kept, 5) play with the rule off, whatever a
        // live game would set, and to the same checksums
        let mut v5 = plain.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        for bytes in [as_version(&plain, 26), as_version(&plain, 25), as_version(&plain, 24), as_version(&plain, 23), as_version_18(&plain), v5.to_bytes()] {
            let back = Recording::from_bytes(&bytes).unwrap();
            assert!(!back.header.rules.plan_execution, "version {}", bytes[7]);
            let mut sim = demo_sim();
            sim.plan_execution = true;
            Rules::for_frame(Some(&Playback::new(back.clone())), None, live).apply(&mut sim);
            assert!(!sim.plan_execution, "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        // A live game's own rules turn it on, and a recording made then keeps it
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.plan_execution);
        let mut recorder = Recorder::new(header());
        assert!(Rules::for_frame(None, Some(&mut recorder), live).plan_execution);
        assert!(recorder.finish(&sim).header.rules.plan_execution);
    }

    #[test]
    fn the_difficulty_skills_rule_is_kept_by_version_29_and_older_files_replay_with_it_off() {
        let live = Rules { difficulty_skills: true, ..Rules::default() };
        assert!(!Rules::default().difficulty_skills);
        assert!(live_difficulty_skills(&[]) && !live_difficulty_skills(&["difficulty_skills".to_string()]));
        assert!(live_difficulty_skills(&["plan_execution".to_string()]));
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { difficulty_skills: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(VERSION >= DIFFICULTY_SKILLS_FROM);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.difficulty_skills && !back.header.rules.plan_execution);
        assert_eq!(back, on);
        // It is bit 2 of the plan rules' byte, and nothing else differs from the file with it off
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { difficulty_skills: true, ..header().rules }));
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 26 - 1, 4)]);
        // A version 27 file (its byte as now) refuses the bit, which it never had, and reads without it
        let v27_with = as_version(&on, 27);
        assert!(Recording::from_bytes(&v27_with).is_err());
        let v28_with = as_version(&on, 28);
        assert!(Recording::from_bytes(&v28_with).is_err());
        let off = Recording { header: Header { rules: Rules { difficulty_skills: false, ..on.header.rules }, ..on.header.clone() }, ..on.clone() };
        let v27 = as_version(&off, 27);
        let back = Recording::from_bytes(&v27).unwrap();
        assert!(!back.header.rules.difficulty_skills);
        assert!(!Rules::for_frame(Some(&Playback::new(back.clone())), None, live).difficulty_skills);
        assert_eq!(back.replay(&mut demo_sim()), Ok(()));
        // And a file of an older version, which has no plan byte at all
        for bytes in [as_version(&plain, 26), as_version(&plain, 23), as_version_18(&plain)] {
            let back = Recording::from_bytes(&bytes).unwrap();
            assert!(!back.header.rules.difficulty_skills, "version {}", bytes[7]);
            assert!(!Rules::for_frame(Some(&Playback::new(back)), None, live).difficulty_skills);
        }
        // A live game's own rules turn it on, and a recording made then keeps it
        let mut recorder = Recorder::new(header());
        assert!(Rules::for_frame(None, Some(&mut recorder), live).difficulty_skills);
        let sim = demo_sim();
        assert!(recorder.finish(&sim).header.rules.difficulty_skills);
    }

    #[test]
    fn the_armour_damage_rule_is_kept_by_version_30_and_older_files_replay_with_it_off() {
        let live = Rules { armour_damage: true, ..Rules::default() };
        assert!(!Rules::default().armour_damage);
        assert!(live_armour_damage(&[]) && !live_armour_damage(&["armour_damage".to_string()]));
        assert!(live_armour_damage(&["plan_execution".to_string()]));
        let (plain, _) = play();
        assert!(VERSION >= ARMOUR_DAMAGE_FROM);
        let on = Recording { header: Header { rules: Rules { armour_damage: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.armour_damage);
        assert_eq!(back, on);
        // The rule is its own bit of the header's last byte; nothing else differs from the file
        // with it off, and it sits beside plan_execution's
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { armour_damage: true, ..header().rules }));
        assert_eq!(a.len(), b.len());
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 26 - 1, 1 << ARMOUR_DAMAGE_BIT)]);
        let both = empty(Rules { armour_damage: true, plan_execution: true, ..header().rules });
        assert_eq!(both[both.len() - 26 - 1], 1 | 1 << ARMOUR_DAMAGE_BIT);
        assert_eq!(Recording::from_bytes(&both).unwrap().header.rules, Rules { armour_damage: true, plan_execution: true, ..header().rules });
        // Files of versions 27 to 29 had no such bit in that byte, and refuse it
        for old in [27, 28, 29] {
            let with = as_version(&Recording::from_bytes(&b).unwrap(), old);
            assert!(Recording::from_bytes(&with).is_err(), "version {old}");
        }
        // Older files (29, 28, 27, 26, 18, and the oldest kept, 5) play with the rule off, whatever a
        // live game would set, and to the same checksums
        let mut v5 = plain.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        for bytes in [as_version(&plain, 29), as_version(&plain, 28), as_version(&plain, 27), as_version(&plain, 26), as_version_18(&plain), v5.to_bytes()] {
            let back = Recording::from_bytes(&bytes).unwrap();
            assert!(!back.header.rules.armour_damage, "version {}", bytes[7]);
            let mut sim = demo_sim();
            sim.armour_damage = true;
            Rules::for_frame(Some(&Playback::new(back.clone())), None, live).apply(&mut sim);
            assert!(!sim.armour_damage, "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        // A live game's own rules turn it on, and a recording made then keeps it
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.armour_damage);
        let mut recorder = Recorder::new(header());
        assert!(Rules::for_frame(None, Some(&mut recorder), live).armour_damage);
        assert!(recorder.finish(&sim).header.rules.armour_damage);
    }

    #[test]
    fn the_heard_look_rule_is_kept_by_version_31_and_older_files_replay_with_it_off() {
        let live = Rules { heard_look: true, ..Rules::default() };
        assert!(!Rules::default().heard_look);
        assert!(live_heard_look(&[]) && !live_heard_look(&["heard_look".to_string()]));
        assert!(live_heard_look(&["armour_damage".to_string()]));
        let (plain, _) = play();
        assert!(VERSION >= HEARD_LOOK_FROM);
        let on = Recording { header: Header { rules: Rules { heard_look: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.heard_look);
        assert_eq!(back, on);
        // The rule is the only bit of the header's last byte, its own byte after the plan rules'
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { heard_look: true, ..header().rules }));
        assert_eq!(a.len(), b.len());
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 25 - 1, 1 << HEARD_LOOK_BIT)]);
        // A bit the version does not have is refused
        let mut bad = b.clone();
        let at = bad.len() - 25 - 1;
        bad[at] = 128;
        assert!(Recording::from_bytes(&bad).is_ok(), "bit 7 is the zone box rule's now");
        bad[7] = 40;
        assert!(Recording::from_bytes(&bad).is_err());
        // Older files (30, 29, 28, 27, 26, 18, and the oldest kept, 5) play with the rule off,
        // whatever a live game would set, and to the same checksums
        let mut v5 = plain.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        for bytes in [as_version(&plain, 30), as_version(&plain, 29), as_version(&plain, 28), as_version(&plain, 27), as_version(&plain, 26), as_version_18(&plain), v5.to_bytes()] {
            let back = Recording::from_bytes(&bytes).unwrap();
            assert!(!back.header.rules.heard_look, "version {}", bytes[7]);
            let mut sim = demo_sim();
            sim.heard_look = true;
            Rules::for_frame(Some(&Playback::new(back.clone())), None, live).apply(&mut sim);
            assert!(!sim.heard_look, "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        // A live game's own rules turn it on, and a recording made then keeps it
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.heard_look);
        let mut recorder = Recorder::new(header());
        assert!(Rules::for_frame(None, Some(&mut recorder), live).heard_look);
        assert!(recorder.finish(&sim).header.rules.heard_look);
    }

    #[test]
    fn the_steady_follow_rule_is_bit_4_of_version_35_and_older_files_replay_with_it_off() {
        assert!(!Rules::default().steady_follow);
        assert!(live_steady_follow(&[]) && !live_steady_follow(&["steady_follow".to_string()]));
        assert!(live_steady_follow(&["heard_look".to_string()]));
        assert!(VERSION >= STEADY_FOLLOW_FROM);
        assert_eq!(1 << STEADY_FOLLOW_BIT, 16);
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { steady_follow: true, safe_put_back: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.steady_follow);
        assert_eq!(back, on);
        // It is bit 4 of the same last byte as the look and start rules
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { steady_follow: true, ..header().rules }));
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 25 - 1, 1 << STEADY_FOLLOW_BIT)]);
        // A version 32 file may not carry the bit, and replays with the rule off
        let v32 = as_version(&plain, 32);
        assert!(!Recording::from_bytes(&v32).unwrap().header.rules.steady_follow);
        let mut bad = v32.clone();
        let header_len = as_version(&Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }, 32).len() - 8;
        bad[header_len - 1] |= 1 << STEADY_FOLLOW_BIT;
        assert!(Recording::from_bytes(&bad).is_err());
        let mut sim = demo_sim();
        sim.steady_follow = true;
        Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&v32).unwrap())), None, Rules { steady_follow: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.steady_follow);
        assert_eq!(Recording::from_bytes(&v32).unwrap().replay(&mut demo_sim()), Ok(()));
    }

    #[test]
    fn the_smooth_turns_rule_is_bit_5_of_version_37_and_older_files_replay_with_it_off() {
        assert!(!Rules::default().smooth_turns);
        assert!(live_smooth_turns(&[]) && !live_smooth_turns(&["smooth_turns".to_string()]));
        assert!(live_smooth_turns(&["steady_follow".to_string()]));
        assert!(VERSION >= SMOOTH_TURNS_FROM);
        assert_eq!(1 << SMOOTH_TURNS_BIT, 32);
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { smooth_turns: true, walk_by_route: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.smooth_turns);
        assert_eq!(back, on);
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { smooth_turns: true, ..header().rules }));
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 25 - 1, 1 << SMOOTH_TURNS_BIT)]);
        // A version 35 file may not carry the bit, and replays with the rule off
        let v35 = as_version(&plain, 35);
        assert!(!Recording::from_bytes(&v35).unwrap().header.rules.smooth_turns);
        let mut bad = v35.clone();
        let header_len = as_version(&Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }, 35).len() - 8;
        bad[header_len - 1] |= 1 << SMOOTH_TURNS_BIT;
        assert!(Recording::from_bytes(&bad).is_err());
        let mut sim = demo_sim();
        sim.smooth_turns = true;
        Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&v35).unwrap())), None, Rules { smooth_turns: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.smooth_turns);
        assert_eq!(Recording::from_bytes(&v35).unwrap().replay(&mut demo_sim()), Ok(()));
        // Walking by the route's own heading has no bit: version 40 and later files with the rule have it, earlier ones never
        let v39_bytes = as_version(&on, 39);
        let v39 = Recording::from_bytes(&v39_bytes).unwrap();
        assert!(v39.header.rules.smooth_turns && !v39.header.rules.walk_by_route);
        assert!(Recording::from_bytes(&on.to_bytes()).unwrap().header.rules.walk_by_route);
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(v39.clone())), None, Rules { smooth_turns: true, walk_by_route: true, ..Rules::default() }).apply(&mut sim);
        assert!(sim.smooth_turns && !sim.walk_by_route, "a version 39 file replays with the eased heading");
        assert_eq!(v39.replay(&mut demo_sim()), Ok(()));
    }

    #[test]
    fn the_four_terrorist_rules_are_kept_by_version_42_and_older_files_replay_with_them_off() {
        let four = |on: bool, base: Rules| Rules { original_hearing: on, heard_reaction: on, original_terrorists: on, fear_reactions: on, ..base };
        let named = |rules: &Rules| [rules.original_hearing, rules.heard_reaction, rules.original_terrorists, rules.fear_reactions];
        // Off by default. In a live game hearing, the reaction to it, the terrorists' other rules and
        // their fear reactions are on unless a card turns them off.
        assert_eq!(named(&Rules::default()), [false; 4]);
        for off in [Vec::new(), vec!["original_hearing".to_string(), "fear_reactions".to_string()], vec!["original_terrorists".to_string()], vec!["heard_reaction".to_string()], vec!["fear_reactions".to_string()]] {
            assert_eq!(live_original_hearing(&off), !off.contains(&"original_hearing".to_string()), "{off:?}");
            assert_eq!(live_heard_reaction(&off), !off.contains(&"heard_reaction".to_string()), "{off:?}");
            assert_eq!(live_original_terrorists(&off), !off.contains(&"original_terrorists".to_string()), "{off:?}");
            assert_eq!(live_fear_reactions(&off), !off.contains(&"fear_reactions".to_string()), "{off:?}");
        }
        assert!(VERSION >= TERRORIST_RULES_FROM);
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let plain = empty(header().rules);
        assert_eq!(plain[7], VERSION);
        // Each is a bit of the plan rules' byte, 4 to 7; nothing else differs
        let one = [
            Rules { original_hearing: true, ..header().rules },
            Rules { heard_reaction: true, ..header().rules },
            Rules { original_terrorists: true, ..header().rules },
            Rules { fear_reactions: true, ..header().rules },
        ];
        for (k, rules) in one.into_iter().enumerate() {
            let bytes = empty(rules);
            assert_eq!(bytes.len(), plain.len());
            let differing: Vec<(usize, u8)> = plain.iter().zip(&bytes).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
            assert_eq!(differing, [(plain.len() - 26 - 1, 1 << (4 + k))], "rule {k}");
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "rule {k}");
        }
        // All four beside the plan rules before them: the byte is full
        let all = four(true, Rules { plan_execution: true, aim_at_seen_part: true, difficulty_skills: true, armour_damage: true, ..header().rules });
        let full = empty(all);
        assert_eq!(full[full.len() - 26 - 1], 0xff);
        assert_eq!(Recording::from_bytes(&full).unwrap().header.rules, all);
        // A file of version 41 (or 40) knew none of them, and refuses each; a later version is refused
        for old in [40u8, 41] {
            for bit in 4..8 {
                let mut bad = as_version(&Recording { version: VERSION, header: Header { rules: Rules { plan_execution: true, ..header().rules }, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }, old);
                assert!(Recording::from_bytes(&bad).is_ok());
                let at = bad.len() - 9 - 1;
                bad[at] |= 1 << bit;
                assert!(Recording::from_bytes(&bad).is_err(), "version {old}, bit {bit}");
            }
        }
        let mut newer = full.clone();
        newer[7] = VERSION + 1;
        assert!(Recording::from_bytes(&newer).is_err());
        // A game made with them on keeps them, and plays back under them whatever the live rules
        let (game, sum) = play();
        let on = Recording { header: Header { rules: four(true, game.header.rules), ..game.header.clone() }, ..game.clone() };
        let back = Recording::from_bytes(&on.to_bytes()).unwrap();
        assert_eq!(back, on);
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back.clone())), None, Rules::default()).apply(&mut sim);
        assert_eq!([sim.original_hearing, sim.heard_reaction, sim.original_terrorists, sim.fear_reactions], [true; 4]);
        // The game recorded without them replays at this version to its own checksums
        let mut again = demo_sim();
        assert_eq!(Recording::from_bytes(&game.to_bytes()).unwrap().replay(&mut again), Ok(()));
        assert_eq!(again.checksum(), sum);
        // Older files (41, 40, 39, 31, 30, 28, 27, 26, 23, 18, and the oldest kept, 5) play with all
        // four off, whatever the live rules set, and to the same checksums
        let mut v5 = game.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        let older = [41, 40, 39, 31, 30, 28, 27, 26, 23].map(|v| as_version(&game, v)).into_iter().chain([as_version_18(&game), v5.to_bytes()]).collect::<Vec<_>>();
        assert_eq!(older.iter().map(|b| b[7]).collect::<Vec<_>>(), [41, 40, 39, 31, 30, 28, 27, 26, 23, 18, 5]);
        for bytes in older {
            let back = Recording::from_bytes(&bytes).unwrap();
            assert_eq!(named(&back.header.rules), [false; 4], "version {}", bytes[7]);
            let mut sim = demo_sim();
            (sim.original_hearing, sim.heard_reaction, sim.original_terrorists, sim.fear_reactions) = (true, true, true, true);
            Rules::for_frame(Some(&Playback::new(back.clone())), None, four(true, Rules::default())).apply(&mut sim);
            assert_eq!([sim.original_hearing, sim.heard_reaction, sim.original_terrorists, sim.fear_reactions], [false; 4], "version {}", bytes[7]);
            let mut again = demo_sim();
            assert_eq!(back.replay(&mut again), Ok(()), "version {}", bytes[7]);
            assert_eq!(again.checksum(), sum, "version {}", bytes[7]);
        }
    }

    #[test]
    fn the_stand_in_rules_are_the_last_byte_of_version_42_and_older_files_read_without_it() {
        let six = |r: &Rules| [r.hear_through_walls, r.walk_to_any_sound, r.room_centre_patrol, r.bored_body_notice, r.panic_to_cover, r.generated_cover];
        assert_eq!(six(&Rules::default()), [false; 6]);
        assert!(VERSION >= STAND_INS_FROM);
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let plain = empty(header().rules);
        // Each is its bit, 1 to 6, of the header's last byte; nothing else differs
        let one = [
            Rules { hear_through_walls: true, ..header().rules },
            Rules { walk_to_any_sound: true, ..header().rules },
            Rules { room_centre_patrol: true, ..header().rules },
            Rules { bored_body_notice: true, ..header().rules },
            Rules { panic_to_cover: true, ..header().rules },
            Rules { generated_cover: true, ..header().rules },
        ];
        for (k, rules) in one.into_iter().enumerate() {
            let bytes = empty(rules);
            assert_eq!(bytes.len(), plain.len());
            let differing: Vec<(usize, u8)> = plain.iter().zip(&bytes).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
            assert_eq!(differing, [(plain.len() - 24 - 1, 1 << (1 + k))], "rule {k}");
            let back = Recording::from_bytes(&bytes).unwrap().header.rules;
            assert_eq!(back, rules, "rule {k}");
            let mut sim = demo_sim();
            back.apply(&mut sim);
            let on = [sim.hear_through_walls, sim.walk_to_any_sound, sim.room_centre_patrol, sim.bored_body_notice, sim.panic_to_cover, sim.generated_cover];
            assert_eq!(on, six(&rules), "rule {k}");
        }
        // Bit 0 is room_starts from version 43: a version 42 file may not set it (bit 7 is the operative sight)
        for bit in [0] {
            let mut bad = plain.clone();
            bad[7] = STAND_INS_FROM;
            let at = bad.len() - 8 - 1;
            bad[at] |= 1 << bit;
            assert!(Recording::from_bytes(&bad).is_err(), "bit {bit}");
        }
        // A version 41 file has no such byte: its inputs come straight after the look rules' byte
        let (game, sum) = play();
        let rich = Recording { header: Header { rules: Rules { heard_look: true, rooms_fully_seen: true, ..game.header.rules }, ..game.header.clone() }, ..game.clone() };
        let v41 = as_version(&rich, 41);
        assert_eq!(v41.len() + 17, rich.to_bytes().len());
        let back = Recording::from_bytes(&v41).unwrap();
        assert_eq!((&back.inputs, &back.checks), (&rich.inputs, &rich.checks));
        assert_eq!(back.header.rules, Rules { terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, door_destroyed: false, blast_rules: false, rainbow_deaths: false, object_shapes: false, ledge_measure: false, ..rich.header.rules });
        assert_eq!(six(&back.header.rules), [false; 6]);
        let mut again = demo_sim();
        assert_eq!(Recording::from_bytes(&as_version(&game, 41)).unwrap().replay(&mut again), Ok(()));
        assert_eq!(again.checksum(), sum);
        // Read as a version 42 file, its input count's first byte would be taken for the stand-ins
        let mut misread = v41.clone();
        misread[7] = STAND_INS_FROM;
        assert!(Recording::from_bytes(&misread).is_err());
    }

    #[test]
    fn the_operative_sight_is_bit_7_of_the_last_byte_and_a_file_with_the_bit_clear_replays_with_the_old_field() {
        assert!(!Rules::default().operative_sight);
        assert!(live_operative_sight(&[]) && !live_operative_sight(&["operative_sight".to_string()]));
        assert!(live_operative_sight(&["team_search".to_string()]));
        // No new version: bit 7 of the version 42 file's last byte
        assert!(VERSION >= STAND_INS_FROM);
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (plain, on) = (empty(header().rules), empty(Rules { operative_sight: true, ..header().rules }));
        assert_eq!(plain.len(), on.len());
        let differing: Vec<(usize, u8)> = plain.iter().zip(&on).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(plain.len() - 24 - 1, 128)]);
        assert!(Recording::from_bytes(&on).unwrap().header.rules.operative_sight);
        assert!(!Recording::from_bytes(&plain).unwrap().header.rules.operative_sight);
        // A file with the bit clear, a live game's rules notwithstanding, plays with the old field
        let (game, sum) = play();
        assert!(!game.header.rules.operative_sight);
        let back = Recording::from_bytes(&game.to_bytes()).unwrap();
        let mut sim = demo_sim();
        sim.operative_sight = true;
        Rules::for_frame(Some(&Playback::new(back.clone())), None, Rules { operative_sight: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.operative_sight);
        let mut again = demo_sim();
        assert_eq!(back.replay(&mut again), Ok(()));
        assert_eq!(again.checksum(), sum);
        // Older versions have no such byte at all and play without it
        for bytes in [as_version(&game, 41), as_version(&game, 31)] {
            let back = Recording::from_bytes(&bytes).unwrap();
            assert!(!back.header.rules.operative_sight, "version {}", bytes[7]);
            let mut sim = demo_sim();
            sim.operative_sight = true;
            Rules::for_frame(Some(&Playback::new(back)), None, Rules { operative_sight: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.operative_sight, "version {}", bytes[7]);
        }
    }

    #[test]
    fn a_game_with_operative_sight_replays_exact() {
        let (plain, _) = play();
        let rules = Rules { operative_sight: true, ..plain.header.rules };
        let on = Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        let back = Recording::from_bytes(&on.to_bytes()).unwrap();
        assert!(back.header.rules.operative_sight);
        let (mut sim, mut off) = (demo_sim(), demo_sim());
        back.header.rules.apply(&mut sim);
        assert!(sim.operative_sight);
        assert_eq!(back.replay(&mut sim), Ok(()));
        // A game with no squad in it plays the same with the rule on or off: it changes only what a member sees
        assert_eq!(plain.replay(&mut off), Ok(()));
        assert_eq!(sim.checksum(), off.checksum());
    }

    #[test]
    fn the_node_height_starts_rule_has_no_bit_and_is_room_starts_in_a_file_of_version_46_or_later() {
        assert!(!Rules::default().node_height_starts);
        assert!(live_node_height_starts(&[]) && !live_node_height_starts(&["node_height_starts".to_string()]));
        assert!(!live_node_height_starts(&["room_starts".to_string()]));
        assert!(live_node_height_starts(&["zone_box".to_string()]));
        assert!(VERSION >= NODE_HEIGHT_FROM);
        let (plain, _) = play();
        let live = Recording { header: Header { rules: Rules { room_starts: true, node_height_starts: true, stair_floor_fix: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = live.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.node_height_starts);
        assert_eq!(back, live);
        // The header is the same with the rule on or off: the version carries it
        let off = Recording { header: Header { rules: Rules { node_height_starts: false, ..live.header.rules }, ..live.header.clone() }, ..live.clone() };
        assert_eq!(off.to_bytes(), bytes);
        // Without room_starts a file has it off
        assert!(!Recording::from_bytes(&plain.to_bytes()).unwrap().header.rules.node_height_starts);
        // Every file before 46 that may carry room_starts (43 on) replays with it off; older ones have no room_starts
        for version in (ROOM_STARTS_FROM..NODE_HEIGHT_FROM).filter(|v| OLDER.contains(v)) {
            assert!(!Recording::from_bytes(&as_version(&live, version)).unwrap().header.rules.node_height_starts, "version {version}");
        }
    }

    #[test]
    fn the_stair_floor_fix_rides_with_room_starts_from_version_50_and_older_files_replay_without_it() {
        assert!(!Rules::default().stair_floor_fix);
        assert!(live_stair_floor_fix(&[]) && !live_stair_floor_fix(&["room_starts".to_string()]));
        assert!(VERSION >= STAIR_FLOOR_FIX_FROM);
        // No bit of its own: the bytes are room_starts' alone
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        assert_eq!(empty(Rules { room_starts: true, ..header().rules }), empty(Rules { room_starts: true, stair_floor_fix: true, ..header().rules }));
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { room_starts: true, stair_floor_fix: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let back = Recording::from_bytes(&on.to_bytes()).unwrap();
        assert!(back.header.rules.stair_floor_fix);
        let mut sim = demo_sim();
        back.header.rules.apply(&mut sim);
        assert!(sim.world.floor_list());
        // Without room_starts it is off, and so is it in a file of an earlier version
        assert!(!Recording::from_bytes(&plain.to_bytes()).unwrap().header.rules.stair_floor_fix);
        for version in (ROOM_STARTS_FROM..STAIR_FLOOR_FIX_FROM).filter(|v| OLDER.contains(v)) {
            let old = Recording::from_bytes(&as_version(&on, version)).unwrap();
            assert!(old.header.rules.room_starts && !old.header.rules.stair_floor_fix, "version {version}");
            let mut sim = demo_sim();
            sim.set_stair_floor_fix(true);
            old.header.rules.apply(&mut sim);
            assert!(!sim.world.floor_list(), "version {version}");
        }
    }

    #[test]
    fn the_room_starts_rule_is_bit_0_of_the_last_byte_of_version_43_and_older_files_replay_with_it_off() {
        assert!(!Rules::default().room_starts);
        assert!(live_room_starts(&[]) && !live_room_starts(&["room_starts".to_string()]));
        assert!(live_room_starts(&["zone_box".to_string()]));
        assert!(VERSION >= 43);
        assert!(VERSION >= ROOM_STARTS_FROM);
        assert_eq!(1 << ROOM_STARTS_BIT, 1);
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { room_starts: true, ..header().rules }));
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 24 - 1, 1 << ROOM_STARTS_BIT)]);
        let (plain, sum) = play();
        // A file of this version has the hunt start heights and the stair floor fix with it
        let on = Recording { header: Header { rules: Rules { room_starts: true, node_height_starts: true, stair_floor_fix: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.room_starts);
        assert_eq!(back, on);
        let mut sim = demo_sim();
        back.header.rules.apply(&mut sim);
        assert!(sim.room_starts);
        // A version 42 file may not carry the bit, and replays with the rule off, as does every older file
        let v42 = as_version(&plain, 42);
        assert!(!Recording::from_bytes(&v42).unwrap().header.rules.room_starts);
        let mut bad = as_version(&on, 42);
        assert!(Recording::from_bytes(&bad).is_err(), "bit 0 in a version 42 file");
        bad[7] = ROOM_STARTS_FROM;
        assert!(Recording::from_bytes(&bad).unwrap().header.rules.room_starts);
        let mut sim = demo_sim();
        sim.room_starts = true;
        Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&v42).unwrap())), None, Rules { room_starts: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.room_starts);
        for version in [41, 40, 31, 26, 19] {
            let old = Recording::from_bytes(&as_version(&plain, version)).unwrap();
            assert!(!old.header.rules.room_starts, "version {version}");
            let mut again = demo_sim();
            assert_eq!(old.replay(&mut again), Ok(()), "version {version}");
            assert_eq!(again.checksum(), sum, "version {version}");
        }
    }

    #[test]
    fn the_searching_teams_return_fire_rides_with_the_team_search_from_version_47_and_older_files_replay_without_it() {
        assert!(!Rules::default().contact_return_fire);
        assert!(live_contact_return_fire(&[]) && !live_contact_return_fire(&["team_search".to_string()]));
        assert!(VERSION >= CONTACT_RETURN_FIRE_FROM);
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { team_search: true, contact_return_fire: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.contact_return_fire);
        assert_eq!(back, on);
        // No bit of its own: the same bytes as the team search alone
        assert_eq!(bytes, Recording { header: Header { rules: Rules { contact_return_fire: false, ..on.header.rules }, ..on.header.clone() }, ..on.clone() }.to_bytes());
        // A version 46 file with the team search replays without it
        let v46 = as_version(&on, 46);
        let old = Recording::from_bytes(&v46).unwrap();
        assert!(old.header.rules.team_search && !old.header.rules.contact_return_fire);
        let mut sim = demo_sim();
        sim.contact_return_fire = true;
        Rules::for_frame(Some(&Playback::new(old)), None, Rules { team_search: true, contact_return_fire: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.contact_return_fire);
        // A live game has it with the team search
        let mut sim = demo_sim();
        Rules::for_frame(None, None, Rules { team_search: true, contact_return_fire: true, ..Rules::default() }).apply(&mut sim);
        assert!(sim.contact_return_fire);
        Rules::for_frame(None, None, Rules { team_search: false, contact_return_fire: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.contact_return_fire);
    }

    #[test]
    fn the_rooms_fully_seen_rule_is_bit_2_of_version_40_and_older_files_replay_with_it_off() {
        assert!(!Rules::default().rooms_fully_seen);
        assert!(live_rooms_fully_seen(&[]) && !live_rooms_fully_seen(&["rooms_fully_seen".to_string()]));
        assert!(live_rooms_fully_seen(&["smooth_turns".to_string()]));
        assert!(VERSION >= 40);
        assert!(VERSION >= ROOMS_FULLY_SEEN_FROM);
        assert_eq!(1 << ROOMS_FULLY_SEEN_BIT, 4);
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { rooms_fully_seen: true, search_mend: true, ordered_search: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.rooms_fully_seen);
        assert_eq!(back, on);
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { rooms_fully_seen: true, ..header().rules }));
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 25 - 1, 1 << ROOMS_FULLY_SEEN_BIT)]);
        // A version 39 file may not carry the bit, and replays with the rule off
        let v39 = as_version(&plain, 39);
        assert!(!Recording::from_bytes(&v39).unwrap().header.rules.rooms_fully_seen);
        let mut bad = v39.clone();
        let header_len = as_version(&Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }, 39).len() - 8;
        bad[header_len - 1] |= 1 << ROOMS_FULLY_SEEN_BIT;
        assert!(Recording::from_bytes(&bad).is_err());
        let mut sim = demo_sim();
        sim.rooms_fully_seen = true;
        Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&v39).unwrap())), None, Rules { rooms_fully_seen: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.rooms_fully_seen);
        assert_eq!(Recording::from_bytes(&v39).unwrap().replay(&mut demo_sim()), Ok(()));
    }

    #[test]
    fn the_terrorist_barks_come_with_version_45_and_older_files_replay_without_them() {
        assert!(!Rules::default().terrorist_barks);
        assert!(live_terrorist_barks());
        assert!(VERSION >= TERRORIST_BARKS_FROM);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.terrorist_barks);
        assert_eq!(back, plain);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { terrorist_barks: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // A version 44 file has them off, and replays so
        let v44 = as_version(&plain, 44);
        assert!(!Recording::from_bytes(&v44).unwrap().header.rules.terrorist_barks);
        let mut sim = demo_sim();
        sim.terrorist_barks = true;
        Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&v44).unwrap())), None, Rules { terrorist_barks: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.terrorist_barks);
        assert_eq!(Recording::from_bytes(&v44).unwrap().replay(&mut demo_sim()), Ok(()));
    }

    #[test]
    fn the_original_slopes_come_with_version_48_and_older_files_replay_without_them() {
        assert!(!Rules::default().original_slopes);
        assert!(live_original_slopes());
        assert!(VERSION >= ORIGINAL_SLOPES_FROM);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.original_slopes);
        assert_eq!(back, plain);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { original_slopes: false, lost_target: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // A version 44 file has them off, and replays so
        let v44 = as_version(&plain, 44);
        assert!(!Recording::from_bytes(&v44).unwrap().header.rules.original_slopes);
        let mut sim = demo_sim();
        sim.set_original_slopes(true);
        Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&v44).unwrap())), None, Rules { original_slopes: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.world.original_slopes());
        assert_eq!(Recording::from_bytes(&v44).unwrap().replay(&mut demo_sim()), Ok(()));
        // And this version's file sets them for its replay
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.world.original_slopes());
    }

    #[test]
    fn the_lost_target_rule_comes_with_version_51_and_older_files_replay_without_it() {
        assert!(!Rules::default().lost_target);
        assert!(live_lost_target());
        assert!(VERSION >= LOST_TARGET_FROM);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.lost_target);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { lost_target: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // The files of versions 47 to 50 have it off, and replay so
        for old in 47..=50 {
            assert!(OLDER.contains(&old), "version {old}");
            let bytes = as_version(&plain, old);
            let rec = Recording::from_bytes(&bytes).unwrap();
            assert!(!rec.header.rules.lost_target, "version {old}");
            let mut sim = demo_sim();
            sim.lost_target = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { lost_target: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.lost_target, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // And this version's file sets it for its replay
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.lost_target);
    }

    #[test]
    fn the_ledge_climb_comes_with_version_52_and_older_files_replay_without_it() {
        assert!(!Rules::default().ledge_climb);
        assert!(live_ledge_climb());
        assert!(VERSION >= LEDGE_CLIMB_FROM && LEDGE_CLIMB_FROM == 52);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.ledge_climb);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { ledge_climb: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // The files of versions 47 to 51 have it off, and replay so (with the old climb as recorded)
        for old in 47..=51 {
            assert!(OLDER.contains(&old), "version {old}");
            let bytes = as_version(&plain, old);
            let rec = Recording::from_bytes(&bytes).unwrap();
            assert!(!rec.header.rules.ledge_climb, "version {old}");
            let mut sim = demo_sim();
            sim.ledge_climb = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { ledge_climb: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.ledge_climb, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // And this version's file sets it for its replay
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.ledge_climb);
        // The old climb's recorded bit still decides it for an old file
        let old = Rules { climb: true, ..Rules::default() };
        let mut sim = demo_sim();
        old.apply(&mut sim);
        assert!(sim.climb && !sim.ledge_climb);
    }

    #[test]
    fn the_stun_reaction_rule_comes_with_version_53_and_older_files_replay_without_it() {
        assert!(!Rules::default().stun_reaction);
        assert!(live_stun_reaction());
        assert!(VERSION >= STUN_REACTION_FROM);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.stun_reaction);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { stun_reaction: false, leader_carries: false, original_flash: false, ledge_measure: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // The oldest files the build reads, and those of versions 47 to 52, have it off and replay so
        for old in [19, 30, 40, 47, 48, 49, 50, 51, 52] {
            assert!(OLDER.contains(&old), "version {old}");
            let bytes = as_version(&plain, old);
            let rec = Recording::from_bytes(&bytes).unwrap();
            assert!(!rec.header.rules.stun_reaction, "version {old}");
            let mut sim = demo_sim();
            sim.stun_reaction = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { stun_reaction: true, leader_carries: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.stun_reaction, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // And this version's file sets it for its replay
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.stun_reaction);
    }

    #[test]
    fn the_leader_carries_rule_comes_with_version_54_and_older_files_replay_without_it() {
        assert!(!Rules::default().leader_carries);
        assert!(live_leader_carries());
        assert!(VERSION >= LEADER_CARRIES_FROM && LEADER_CARRIES_FROM == 54);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.leader_carries);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { leader_carries: false, original_flash: false, ledge_measure: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // The oldest files the build reads, and those of versions 47 to 53, have it off and replay so
        for old in [19, 40, 47, 48, 49, 50, 51, 52, 53] {
            assert!(OLDER.contains(&old), "version {old}");
            let bytes = as_version(&plain, old);
            let rec = Recording::from_bytes(&bytes).unwrap();
            assert!(!rec.header.rules.leader_carries, "version {old}");
            let mut sim = demo_sim();
            sim.leader_carries = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { leader_carries: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.leader_carries, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // And this version's file sets it for its replay
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.leader_carries);
    }

    #[test]
    fn the_original_flash_rule_comes_with_version_56_and_older_files_replay_without_it() {
        assert!(!Rules::default().original_flash);
        assert!(live_original_flash());
        assert!(VERSION >= ORIGINAL_FLASH_FROM && ORIGINAL_FLASH_FROM == 56);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.original_flash);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { original_flash: false, fall_floor_room: false, falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, ledge_measure: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // The oldest files the build reads, and the versions up to 55, have it off and replay so
        for old in [19, 40, 47, 53, 54, 55] {
            assert!(OLDER.contains(&old), "version {old}");
            let bytes = as_version(&plain, old);
            let rec = Recording::from_bytes(&bytes).unwrap();
            assert!(!rec.header.rules.original_flash, "version {old}");
            let mut sim = demo_sim();
            sim.original_flash = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { original_flash: true, ledge_measure: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.original_flash, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // And this version's file sets it for its replay
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.original_flash);
    }

    #[test]
    fn the_ledge_measure_comes_with_version_58_and_older_files_replay_without_it() {
        assert!(!Rules::default().ledge_measure);
        assert!(live_ledge_measure());
        assert!(VERSION >= LEDGE_MEASURE_FROM && LEDGE_MEASURE_FROM == 58);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.ledge_measure);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { ledge_measure: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // The oldest files the build reads, and version 57, have it off and replay so
        for old in [19, 40, 52, 56, 57] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.ledge_measure, "version {old}");
            let mut sim = demo_sim();
            sim.ledge_measure = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { ledge_measure: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.ledge_measure, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // And this version's file sets it for its replay
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.ledge_measure);
    }

    #[test]
    fn the_hostage_flash_rule_is_bit_1_of_the_ladder_run_byte_from_version_57() {
        assert!(!Rules::default().hostage_flash);
        assert!(VERSION >= HOSTAGE_FLASH_FROM && HOSTAGE_FLASH_FROM == 57);
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { hostage_flash: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        // One bit of one byte tells them apart, and the file reads back as it was written
        let (a, b) = (plain.to_bytes(), on.to_bytes());
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing.len(), 1);
        assert_eq!(differing[0].1, 1 << HOSTAGE_FLASH_BIT);
        assert!(Recording::from_bytes(&b).unwrap().header.rules.hostage_flash);
        assert!(!Recording::from_bytes(&a).unwrap().header.rules.hostage_flash);
        // It replays with the setting on, and only for a file that has it
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&b).unwrap())), None, Rules::default()).apply(&mut sim);
        assert!(sim.hostage_flash);
        let mut sim = demo_sim();
        sim.hostage_flash = true;
        Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&a).unwrap())), None, Rules { hostage_flash: true, ..Rules::default() }).apply(&mut sim);
        assert!(!sim.hostage_flash);
        // Files of 56 and before read it off and replay so; one of them with the bit set is refused
        for old in [19, 40, 47, 53, 54, 55, 56] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.hostage_flash, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
            assert!(Recording::from_bytes(&as_version(&on, old)).is_err(), "version {old}");
        }
    }

    #[test]
    fn the_effective_flashes_rule_is_bit_2_of_the_ladder_run_byte_from_version_69() {
        assert!(!Rules::default().effective_flashes);
        assert!(VERSION >= EFFECTIVE_FLASHES_FROM && EFFECTIVE_FLASHES_FROM == 69);
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { effective_flashes: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let (a, b) = (plain.to_bytes(), on.to_bytes());
        let differing: Vec<u8> = a.iter().zip(&b).filter(|(x, y)| x != y).map(|(x, y)| x ^ y).collect();
        assert_eq!(differing, [1 << EFFECTIVE_FLASHES_BIT]);
        // It replays with the setting on, and only for a file that has it, whatever the player's is
        for (bytes, want) in [(&b, true), (&a, false)] {
            let back = Recording::from_bytes(bytes).unwrap();
            assert_eq!(back.header.rules.effective_flashes, want);
            let mut sim = demo_sim();
            Rules::for_frame(Some(&Playback::new(back)), None, Rules { effective_flashes: !want, ..Rules::default() }).apply(&mut sim);
            assert_eq!(sim.effective_flashes, want);
        }
        // Files of 68 and before read it off and replay so; one of them with the bit set is refused
        for old in [19, 47, 56, 57, 62] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.effective_flashes, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
            assert!(Recording::from_bytes(&as_version(&on, old)).is_err(), "version {old}");
        }
    }

    #[test]
    fn the_fall_floor_room_rule_comes_with_version_59_and_older_files_replay_without_it() {
        assert!(!Rules::default().fall_floor_room);
        assert!(live_fall_floor_room());
        assert!(VERSION >= FALL_FLOOR_ROOM_FROM && FALL_FLOOR_ROOM_FROM == 59);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.fall_floor_room);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { fall_floor_room: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // The oldest files the build reads, and the versions up to 58, have it off and replay so
        for old in [19, 30, 40, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58] {
            assert!(OLDER.contains(&old), "version {old}");
            let bytes = as_version(&plain, old);
            let rec = Recording::from_bytes(&bytes).unwrap();
            assert!(!rec.header.rules.fall_floor_room, "version {old}");
            let mut sim = demo_sim();
            sim.fall_floor_room = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { fall_floor_room: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.fall_floor_room, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // And this version's file sets it for its replay
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.fall_floor_room);
    }

    #[test]
    fn mission_plates_speak_from_version_174_and_older_files_replay_without_them() {
        assert!(!Rules::default().mission_plates && live_mission_plates() && MISSION_PLATES_FROM == 174);
        assert!(VERSION >= MISSION_PLATES_FROM);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.mission_plates);
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.mission_plates);
        let as_169 = marked(&plain.to_bytes(), 169);
        for (what, file) in [("version 169", as_169), ("version 168", marked(&plain.to_bytes(), 168)), ("version 58", as_version(&plain, 58)), ("version 19", as_version(&plain, 19))] {
            let rec = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(!rec.header.rules.mission_plates, "{what}");
            let mut sim = demo_sim();
            sim.mission_plates = true;
            rec.header.rules.apply(&mut sim);
            assert!(!sim.mission_plates, "{what}");
        }
    }

    #[test]
    fn plates_set_off_what_they_name_from_version_175_and_older_files_replay_without_it() {
        assert!(!Rules::default().plate_sets_off && live_plate_sets_off() && PLATE_SETS_OFF_FROM == 175);
        assert!(VERSION >= PLATE_SETS_OFF_FROM);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.plate_sets_off);
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.plate_sets_off);
        let mut as_174 = plain.to_bytes();
        as_174[7] = 174;
        for (what, file, plates) in [("version 174", as_174, true), ("version 58", as_version(&plain, 58), false)] {
            let rec = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!((rec.header.rules.mission_plates, rec.header.rules.plate_sets_off), (plates, false), "{what}");
            let mut sim = demo_sim();
            sim.plate_sets_off = true;
            rec.header.rules.apply(&mut sim);
            assert!(!sim.plate_sets_off, "{what}");
        }
    }

    #[test]
    fn mission_sounds_play_from_version_176_and_older_files_replay_without_them() {
        assert!(!Rules::default().mission_sounds && live_mission_sounds() && MISSION_SOUNDS_FROM == 176);
        assert!(VERSION >= MISSION_SOUNDS_FROM);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.mission_sounds);
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.mission_sounds);
        let mut as_175 = plain.to_bytes();
        as_175[7] = 175;
        for (what, file, sets) in [("version 175", as_175, true), ("version 58", as_version(&plain, 58), false)] {
            let rec = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!((rec.header.rules.plate_sets_off, rec.header.rules.mission_sounds), (sets, false), "{what}");
            let mut sim = demo_sim();
            sim.mission_sounds = true;
            rec.header.rules.apply(&mut sim);
            assert!(!sim.mission_sounds, "{what}");
        }
    }

    #[test]
    fn a_blast_finds_men_by_their_floor_from_version_168_and_older_files_replay_without_it() {
        assert!(!Rules::default().men_by_floor && live_men_by_floor() && MEN_BY_FLOOR_FROM == 168);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.men_by_floor);
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.men_by_floor);
        let as_167 = marked(&plain.to_bytes(), 167);
        for (what, file) in [("version 167", as_167), ("version 58", as_version(&plain, 58)), ("version 19", as_version(&plain, 19))] {
            let rec = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(!rec.header.rules.men_by_floor, "{what}");
            let mut sim = demo_sim();
            sim.men_by_floor = true;
            rec.header.rules.apply(&mut sim);
            assert!(!sim.men_by_floor, "{what}");
        }
    }

    #[test]
    fn a_fall_keeps_its_storey_from_version_165_and_older_files_replay_without_it() {
        assert!(!Rules::default().falls_keep_storey && live_falls_keep_storey());
        assert!(VERSION >= FALLS_KEEP_STOREY_FROM && FALLS_KEEP_STOREY_FROM == 165);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.falls_keep_storey);
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.falls_keep_storey);
        let as_161 = marked(&plain.to_bytes(), 161);
        for (what, file) in [("version 161", as_161), ("version 58", as_version(&plain, 58)), ("version 19", as_version(&plain, 19))] {
            let rec = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(!rec.header.rules.falls_keep_storey, "{what}");
            let mut sim = demo_sim();
            sim.falls_keep_storey = true;
            rec.header.rules.apply(&mut sim);
            assert!(!sim.falls_keep_storey, "{what}");
        }
    }

    #[test]
    fn the_fall_pace_rule_comes_with_version_60_and_older_files_replay_without_it() {
        assert!(!Rules::default().fall_pace);
        assert!(live_fall_pace());
        assert!(VERSION >= FALL_PACE_FROM && FALL_PACE_FROM == 60);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.fall_pace);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // Versions up to 59 have it off, and replay so
        for old in [19, 30, 48, 58, 59] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.fall_pace, "version {old}");
            let mut sim = demo_sim();
            sim.fall_pace = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { fall_pace: true, portal_lines: true, door_sounds: true, adoors_open: true, glass_bounce: true, thrown_one_room: true, pane_bullets: true, pane_blasts: true, door_glass: true, eye_rooms: true, locked_doors: true, mission_objects: true, weapon_zooms: true, shot_one_room: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.fall_pace, "version {old}");
            assert_eq!(sim.fall_clock().fps, 30.0, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // And this version's file plays at the original's rate
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.fall_pace);
        assert!((sim.fall_clock().fps * 0.03 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_portal_lines_rule_comes_with_version_61_and_older_files_replay_without_it() {
        assert!(!Rules::default().portal_lines);
        assert!(live_portal_lines());
        assert!(VERSION >= PORTAL_LINES_FROM && PORTAL_LINES_FROM == 61);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.portal_lines);
        // No bit: a file without it of this version still has it
        let off = Recording { header: Header { rules: Rules { portal_lines: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // Versions up to 60 have it off, and replay so
        for old in [19, 30, 48, 58, 59, 60] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.portal_lines, "version {old}");
            let mut sim = demo_sim();
            sim.portal_lines = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { portal_lines: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.portal_lines, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // And this version's file has it
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.portal_lines);
    }

    #[test]
    fn the_ordered_search_rule_has_no_bit_and_comes_with_search_mend_from_version_49() {
        assert!(!Rules::default().ordered_search);
        assert!(VERSION >= ORDERED_SEARCH_FROM);
        // A live game has it with the search it orders, and only with it
        assert!(live_ordered_search(&[]));
        assert!(!live_ordered_search(&["rooms_fully_seen".to_string()]));
        // A file of this version has it with `rooms_fully_seen` (and so `search_mend`), and nothing in the
        // header says so: the bytes are those of a file without it
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { rooms_fully_seen: true, search_mend: true, ordered_search: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes, Recording { header: Header { rules: Rules { ordered_search: false, ..on.header.rules }, ..on.header.clone() }, ..on.clone() }.to_bytes());
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.search_mend && back.header.rules.ordered_search);
        assert_eq!(back, on);
        // Without rooms seen whole, no mended search to order
        let off = Recording { header: Header { rules: Rules { rooms_fully_seen: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(!Recording::from_bytes(&off.to_bytes()).unwrap().header.rules.ordered_search);
        // A file of version 44 to 48 has the mended search, unordered, and replays so
        for version in SEARCH_MEND_FROM..ORDERED_SEARCH_FROM {
            let mut old = drop_flags(&on, &bytes);
            old[7] = version;
            let rules = Recording::from_bytes(&old).unwrap().header.rules;
            assert!(rules.search_mend && !rules.ordered_search, "version {version}");
            let mut sim = demo_sim();
            sim.ordered_search = true;
            Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&old).unwrap())), None, Rules { rooms_fully_seen: true, search_mend: true, ordered_search: true, ..Rules::default() }).apply(&mut sim);
            assert!(sim.search_mend && !sim.ordered_search, "version {version}");
            assert_eq!(Recording::from_bytes(&old).unwrap().replay(&mut demo_sim()), Ok(()), "version {version}");
        }
        // And the sim has it only with the mended search
        let mut sim = demo_sim();
        Rules { ordered_search: true, ..Rules::default() }.apply(&mut sim);
        assert!(!sim.ordered_search);
        Rules { rooms_fully_seen: true, search_mend: true, ordered_search: true, ..Rules::default() }.apply(&mut sim);
        assert!(sim.ordered_search);
    }

    #[test]
    fn the_insertion_facing_rule_is_bit_6_of_version_39_and_older_files_replay_with_it_off() {
        assert!(!Rules::default().insertion_facing);
        assert!(live_insertion_facing(&[]) && !live_insertion_facing(&["insertion_facing".to_string()]));
        assert!(live_insertion_facing(&["smooth_turns".to_string()]));
        assert!(VERSION >= INSERTION_FACING_FROM);
        assert_eq!(1 << INSERTION_FACING_BIT, 64);
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { insertion_facing: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.insertion_facing);
        assert_eq!(back, on);
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { insertion_facing: true, ..header().rules }));
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 25 - 1, 1 << INSERTION_FACING_BIT)]);
        // Versions 37 and 38 are read, may not carry the bit, and replay with the rule off
        for old in [37u8, 38] {
            let file = as_version(&plain, old);
            assert!(!Recording::from_bytes(&file).unwrap().header.rules.insertion_facing);
            let header_len = as_version(&Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }, old).len() - 8;
            let mut bad = file.clone();
            bad[header_len - 1] |= 1 << INSERTION_FACING_BIT;
            assert!(Recording::from_bytes(&bad).is_err());
            let mut sim = demo_sim();
            Rules::for_frame(Some(&Playback::new(Recording::from_bytes(&file).unwrap())), None, Rules { insertion_facing: true, ..Rules::default() }).apply(&mut sim);
            assert_eq!(Recording::from_bytes(&file).unwrap().replay(&mut demo_sim()), Ok(()));
        }
    }

    #[test]
    fn the_zone_box_rule_is_bit_7_of_version_41_and_older_files_replay_with_it_off() {
        assert!(!Rules::default().zone_box);
        assert!(live_zone_box(&[]) && !live_zone_box(&["zone_box".to_string()]));
        assert!(live_zone_box(&["insertion_facing".to_string()]));
        assert!(VERSION >= 41);
        assert!(VERSION >= ZONE_BOX_FROM);
        assert_eq!(1 << ZONE_BOX_BIT, 128);
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { zone_box: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.zone_box);
        assert_eq!(back, on);
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { zone_box: true, ..header().rules }));
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        // Bit 7 of the heard-look rules' byte, the one before the stand-in rules' byte
        assert_eq!(differing, [(a.len() - 24 - 2, 1 << ZONE_BOX_BIT)]);
        // A version 40 file is read, may not carry the bit, and replays with the rule off
        let header_len = as_version(&Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }, 40).len() - 8;
        let v40 = as_version(&plain, 40);
        assert!(!Recording::from_bytes(&v40).unwrap().header.rules.zone_box);
        let mut bad = v40.clone();
        bad[header_len - 1] |= 1 << ZONE_BOX_BIT;
        assert!(Recording::from_bytes(&bad).is_err());
        assert_eq!(Recording::from_bytes(&v40).unwrap().replay(&mut demo_sim()), Ok(()));
    }

    #[test]
    fn the_spaced_starts_rule_is_bit_1_of_version_32_and_older_files_replay_with_it_off() {
        let live = Rules { spaced_starts: true, ..Rules::default() };
        assert!(!Rules::default().spaced_starts);
        // New games start without it; files made with it replay with it
        assert!(!live_spaced_starts(&[]) && !live_spaced_starts(&["spaced_starts".to_string()]));
        assert!(VERSION >= 32);
        assert!(VERSION >= SPACED_STARTS_FROM);
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { spaced_starts: true, heard_look: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.spaced_starts && back.header.rules.heard_look);
        assert_eq!(back, on);
        // It is bit 1 of the same last byte as heard_look's bit 0
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { spaced_starts: true, ..header().rules }));
        assert_eq!(a.len(), b.len());
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 25 - 1, 1 << SPACED_STARTS_BIT)]);
        assert_eq!(1 << SPACED_STARTS_BIT, 2);
        // A bit the version does not have is refused
        let mut bad = b.clone();
        let at = bad.len() - 25 - 1;
        bad[at] = 128;
        assert!(Recording::from_bytes(&bad).is_ok(), "bit 7 is the zone box rule's now");
        bad[7] = 40;
        assert!(Recording::from_bytes(&bad).is_err());
        // A version 31 file may not carry the bit, and replays with the rule off (clumped starts)
        let mut v31 = as_version(&plain, 31);
        assert_eq!(v31[7], 31);
        let back = Recording::from_bytes(&v31).unwrap();
        assert!(!back.header.rules.spaced_starts);
        let header_len = as_version(&Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }, 31).len() - 8;
        v31[header_len - 1] |= 1 << SPACED_STARTS_BIT;
        assert!(Recording::from_bytes(&v31).is_err());
        // Older files (31, 30, 29, 28, 27, 26, 18, and the oldest kept, 5) play with the rule off,
        // whatever a live game would set, and to the same checksums
        let mut v5 = plain.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        for bytes in [as_version(&plain, 31), as_version(&plain, 30), as_version(&plain, 27), as_version(&plain, 26), as_version_18(&plain), v5.to_bytes()] {
            let back = Recording::from_bytes(&bytes).unwrap();
            assert!(!back.header.rules.spaced_starts, "version {}", bytes[7]);
            let played = Rules::for_frame(Some(&Playback::new(back.clone())), None, live);
            assert!(!played.spaced_starts, "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        // Version 32's file keeps the fixed gap: spaced, not scaled; it may not carry the scaled bit
        let spaced = Recording { header: Header { rules: Rules { spaced_starts: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let v32 = as_version(&spaced, 32);
        assert_eq!(v32[7], 32);
        let back = Recording::from_bytes(&v32).unwrap();
        assert!(back.header.rules.spaced_starts && !back.header.rules.scaled_starts);
        let scaled = Recording { header: Header { rules: Rules { spaced_starts: true, scaled_starts: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(Recording::from_bytes(&as_version(&scaled, 32)).is_err());
        assert_eq!(Recording::from_bytes(&scaled.to_bytes()).unwrap(), scaled);
        assert_eq!(1 << SCALED_STARTS_BIT, 8);
        // A live game's own rules turn it on, and a recording made then keeps it
        let mut recorder = Recorder::new(header());
        assert!(Rules::for_frame(None, Some(&mut recorder), live).spaced_starts);
        assert!(recorder.finish(&demo_sim()).header.rules.spaced_starts);
    }

    #[test]
    fn a_recording_made_with_plan_execution_on_keeps_it_and_replays_under_it_whatever_the_live_rules() {
        let rules = Rules { plan_execution: true, ..header().rules };
        let mut sim = demo_sim();
        rules.apply(&mut sim);
        assert!(sim.plan_execution);
        let mut recorder = Recorder::new(Header { rules, ..header() });
        for tick in 0..300u32 {
            let input = Input { forward: tick < 200, right: tick % 90 < 20, fire: tick % 70 < 10, ..Input::default() };
            Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
            sim.tick(&[input], TICK);
            recorder.after_tick(&input, &sim);
        }
        let sum = sim.checksum();
        let rec = recorder.finish(&sim);
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert!(back.header.rules.plan_execution);
        // Played back under the file's rules, whatever the live ones say
        let mut again = demo_sim();
        let mut playback = Playback::new(back.clone());
        Rules::for_frame(Some(&playback), None, Rules::default()).apply(&mut again);
        assert!(again.plan_execution);
        while let Some(input) = playback.next_input() {
            again.tick(&[input], TICK);
            assert_eq!(playback.after_tick(&again), None);
        }
        assert_eq!(again.checksum(), sum);
    }

    #[test]
    fn a_version_26_file_has_no_plan_byte_and_reads_on_to_its_inputs() {
        // A version 26 file, as it was written: its header ends with the elite team's byte, and its
        // inputs come straight after it
        let (plain, sum) = play();
        let rec = Recording { header: Header { rules: Rules { ladder_walls: true, team_search: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let v26 = as_version(&rec, 26);
        assert_eq!(v26.len() + 19, rec.to_bytes().len(), "one byte fewer than version 27 to 30, two than 31 to 41, three than this");
        let back = Recording::from_bytes(&v26).unwrap();
        assert_eq!(back.inputs, rec.inputs, "every input read, none taken for a plan byte");
        assert_eq!(back.checks, rec.checks);
        assert_eq!(back.header.rules, Rules { plan_execution: false, terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, door_destroyed: false, blast_rules: false, rainbow_deaths: false, object_shapes: false, ledge_measure: false, ..rec.header.rules });
        let mut sim = demo_sim();
        back.header.rules.apply(&mut sim);
        assert_eq!(back.replay(&mut sim), Ok(()));
        assert_eq!(sim.checksum(), sum);
        // Read as a version 27 file, its input count would be taken for the plan byte: so the
        // version decides whether the byte is there
        let mut misread = v26.clone();
        misread[7] = 27;
        // (the count's lowest byte, 400's 144, is no plan rule, so the file is refused)
        assert!(Recording::from_bytes(&misread).is_err());
    }

    #[test]
    fn the_aim_at_seen_part_rule_is_kept_by_version_28_and_older_files_replay_with_it_off() {
        let live = Rules { aim_at_seen_part: true, plan_execution: true, ..Rules::default() };
        assert!(!Rules::default().aim_at_seen_part);
        assert!(live_aim_at_seen_part(&[]) && !live_aim_at_seen_part(&["aim_at_seen_part".to_string()]));
        assert!(live_aim_at_seen_part(&["plan_execution".to_string()]));
        let (plain, _) = play();
        let on = Recording { header: Header { rules: Rules { aim_at_seen_part: true, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let bytes = on.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let back = Recording::from_bytes(&bytes).unwrap();
        assert!(back.header.rules.aim_at_seen_part);
        assert_eq!(back, on);
        // The rule is bit 1 of the header's last byte, beside plan_execution's bit 0; nothing
        // else differs from the file with it off
        let empty = |rules: Rules| Recording { version: VERSION, header: Header { rules, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        let (a, b) = (empty(header().rules), empty(Rules { aim_at_seen_part: true, ..header().rules }));
        assert_eq!(a.len(), b.len());
        let differing: Vec<(usize, u8)> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, x ^ y)).collect();
        assert_eq!(differing, [(a.len() - 26 - 1, 2)]);
        let both = empty(Rules { aim_at_seen_part: true, plan_execution: true, ..header().rules });
        assert_eq!(both[both.len() - 26 - 1], 3);
        let back = Recording::from_bytes(&both).unwrap();
        assert!(back.header.rules.aim_at_seen_part && back.header.rules.plan_execution);
        // A bit of the byte no rule had in version 41 (bits 0 to 3 were rules) is refused in a file
        // of it, and so is a version after this one
        for bit in 4..8 {
            let mut bad = as_version(&Recording::from_bytes(&both).unwrap(), 41);
            let at = bad.len() - 9 - 1;
            bad[at] |= 1 << bit;
            assert!(Recording::from_bytes(&bad).is_err(), "bit {bit}");
        }
        let mut newer = both.clone();
        newer[7] = VERSION + 1;
        assert!(Recording::from_bytes(&newer).is_err());
        // A version 27 file knew only plan_execution's bit there, and refuses this one
        let mut v27 = both.clone();
        v27[7] = 27;
        assert!(Recording::from_bytes(&v27).is_err());
        let v27 = as_version(&Recording { version: VERSION, header: Header { rules: Rules { plan_execution: true, ..header().rules }, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }, 27);
        let back = Recording::from_bytes(&v27).unwrap();
        assert!(back.header.rules.plan_execution && !back.header.rules.aim_at_seen_part);
        // Older files (27, 26, 25, 24, 23, 18, and the oldest kept, 5) play with the rule off,
        // whatever a live game would set, and to the same checksums
        let mut v5 = plain.clone();
        (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
        let older = [as_version(&plain, 27), as_version(&plain, 26), as_version(&plain, 25), as_version(&plain, 24), as_version(&plain, 23), as_version_18(&plain), v5.to_bytes()];
        assert_eq!(older.iter().map(|b| b[7]).collect::<Vec<_>>(), [27, 26, 25, 24, 23, 18, 5]);
        for bytes in older {
            let back = Recording::from_bytes(&bytes).unwrap();
            assert!(!back.header.rules.aim_at_seen_part, "version {}", bytes[7]);
            let mut sim = demo_sim();
            sim.aim_at_seen_part = true;
            Rules::for_frame(Some(&Playback::new(back.clone())), None, live).apply(&mut sim);
            assert!(!sim.aim_at_seen_part, "version {}", bytes[7]);
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {}", bytes[7]);
        }
        // A live game's own rules turn it on, and a recording made then keeps it
        let mut sim = demo_sim();
        Rules::for_frame(None, None, live).apply(&mut sim);
        assert!(sim.aim_at_seen_part);
        let mut recorder = Recorder::new(header());
        assert!(Rules::for_frame(None, Some(&mut recorder), live).aim_at_seen_part);
        assert!(recorder.finish(&sim).header.rules.aim_at_seen_part);
    }

    /// cl01: a terrorist in the upper hall fires down the stairs at a player whose head alone shows
    /// over the hall's floor. A game of it recorded with `aim_at_seen_part` on, and one with it off,
    /// each replays exact under its own file's rules, whatever the live rules say.
    #[test]
    fn a_fight_recorded_with_aim_at_seen_part_on_or_off_replays_exact_under_its_files_rule() {
        use crate::mission::{Alertness, Stance};
        use crate::sim::terrorist::Mind;
        let Ok(map) = crate::map::read(Path::new("data/map/cl01/cl01.map")) else { return };
        let stairs = |rules: Rules| {
            let level = Rc::new(map.clone());
            let world = CollisionWorld::from_map(&level, Params::default());
            let at = [26262.0, 33677.0, 32058.0];
            let npc = crate::sim::characters::Npc {
                pos: at, floor: at[1], yaw: 268.0, stance: Some(Stance::Stand),
                mind: Some(Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 32, 3)),
                ..Default::default()
            };
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = Sim::new(level, world, config, None, vec![npc]);
            rules.apply(&mut sim);
            sim.god = true;
            sim.add_player([24845.0, 33477.0, 32019.0]);
            sim
        };
        for rule in [true, false] {
            // Without the closed head aim, under which this poor shot does not fire at a head alone (a file of version 94)
            let rules = Rules { aim_at_seen_part: rule, original_brain: true, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..header().rules };
            let mut sim = stairs(rules);
            let mut recorder = Recorder::new(Header { rules, ..header() });
            let mut shots = 0;
            for _ in 0..240 {
                let input = Input { run: true, ..Input::default() };
                Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
                shots += sim.tick(&[input], TICK).iter().filter(|e| matches!(e, crate::sim::Event::CharacterShot { .. })).count();
                recorder.after_tick(&input, &sim);
            }
            assert!(shots > 0, "rule {rule}: no shot");
            let sum = sim.checksum();
            let back = Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap();
            assert_eq!(back.header.rules.aim_at_seen_part, rule);
            // Played back under the file's rules, the live ones the other way
            let live = Rules { aim_at_seen_part: !rule, ..rules };
            let mut playback = Playback::new(back.clone());
            let mut again = stairs(live);
            Rules::for_frame(Some(&playback), None, live).apply(&mut again);
            assert_eq!(again.aim_at_seen_part, rule);
            while let Some(input) = playback.next_input() {
                again.tick(&[input], TICK);
                assert_eq!(playback.after_tick(&again), None, "rule {rule}");
            }
            assert_eq!(again.checksum(), sum, "rule {rule}");
        }
    }

    /// The demo room: a terrorist with one short magazine and no sidearm faces the player 650
    /// away, who cannot be hurt. With the terrorists' other rules on he fires it empty and gives up.
    /// The game recorded so replays exact under its file's rules, whatever the live rules say.
    #[test]
    fn a_game_with_original_terrorists_replays_exact() {
        use crate::mission::{Alertness, Stance};
        use crate::sim::terrorist::{Mind, Spent};
        let standoff = |rules: Rules| {
            let level = Rc::new(crate::demo::map());
            let world = CollisionWorld::from_map(&level, Params::default());
            let npc = crate::sim::characters::Npc {
                pos: [0.0, 0.0, 300.0], floor: 0.0, yaw: 180.0, stance: Some(Stance::Stand),
                mind: Some(Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 3, 1)),
                ..Default::default()
            };
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = Sim::new(level, world, config, None, vec![npc]);
            rules.apply(&mut sim);
            sim.god = true;
            sim.add_player([0.0, 0.0, -350.0]);
            sim
        };
        let rules = Rules { original_terrorists: true, original_brain: true, fear_and_stealth: true, no_surrender: false, body_rooms: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..header().rules };
        let mut sim = standoff(rules);
        let mut recorder = Recorder::new(Header { rules, ..header() });
        let mut shots = 0;
        for _ in 0..240 {
            let input = Input { run: true, ..Input::default() };
            Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
            shots += sim.tick(&[input], TICK).iter().filter(|e| matches!(e, crate::sim::Event::CharacterShot { .. })).count();
            recorder.after_tick(&input, &sim);
        }
        assert_eq!(shots, 3);
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().spent, Some(Spent::Surrendered));
        let sum = sim.checksum();
        // A file of version 93 on keeps terrorists from giving up of their own accord, so this game is one of version 92
        let back = Recording::from_bytes(&as_version(&recorder.finish(&sim), 92)).unwrap();
        assert!(back.header.rules.original_terrorists && !back.header.rules.no_surrender);
        // Played back under the file's rules, the live ones without them
        let live = Rules { original_terrorists: false, ..rules };
        let mut playback = Playback::new(back.clone());
        let mut again = standoff(live);
        Rules::for_frame(Some(&playback), None, live).apply(&mut again);
        assert!(again.original_terrorists);
        while let Some(input) = playback.next_input() {
            again.tick(&[input], TICK);
            assert_eq!(playback.after_tick(&again), None);
        }
        assert_eq!(again.checksum(), sum);
        assert!(again.npcs[0].surrendered());
        // The same game without the rule is another: he holds his ground
        let mut old = standoff(live);
        for _ in 0..240 {
            old.tick(&[Input { run: true, ..Input::default() }], TICK);
        }
        assert_eq!(old.npcs[0].mind.as_ref().unwrap().spent, Some(Spent::Holding));
        assert_ne!(old.checksum(), sum);
    }

    /// The demo room: a good shot (skill 90, Self-control 30) faces the player 650 away, who cannot be hurt. His
    /// trigger held, his spread stays open after a shot, so with the closed head aim his second shot is at the chest,
    /// and without it (a file of version 94) at the head. Each game recorded replays exact from its file.
    #[test]
    fn a_good_shots_game_replays_exact_with_the_closed_head_aim_and_without_it() {
        use crate::mission::{Alertness, Stance};
        use crate::sim::terrorist::Mind;
        let standoff = |rules: Rules| {
            let level = Rc::new(crate::demo::map());
            let world = CollisionWorld::from_map(&level, Params::default());
            let npc = crate::sim::characters::Npc {
                pos: [0.0, 0.0, 300.0], floor: 0.0, yaw: 180.0, stance: Some(Stance::Stand),
                mind: Some(Mind::new(Alertness::Alert, 0.9, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 1)),
                ..Default::default()
            };
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = Sim::new(level, world, config, None, vec![npc]);
            rules.apply(&mut sim);
            sim.god = true;
            sim.add_player([0.0, 0.0, -350.0]);
            sim
        };
        let mut second_heights = Vec::new();
        for closed in [true, false] {
            let rules = Rules { original_terrorists: true, original_brain: true, closed_head_aim: closed, hunt_roe: closed, hostage_enemy: closed, hunt_holds: closed, advance_retarget: closed, radio_lines: closed, grenade_location: closed, walk_sweep: closed, area_floors: closed, human_collision: closed, fire_select: closed, terrorist_pace: closed, tap_growth: closed, bullet_sight: closed, open_leaves: closed, swing_axis: closed, wall_strips: closed, eye_heights: closed, sound_layers: closed, rainbow_deaths: closed, ..header().rules };
            let mut sim = standoff(rules);
            let mut recorder = Recorder::new(Header { rules, ..header() });
            let mut heights = Vec::new();
            for _ in 0..240 {
                let input = Input { run: true, ..Input::default() };
                Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
                let shot = sim.tick(&[input], TICK).iter().any(|e| matches!(e, crate::sim::Event::CharacterShot { .. }));
                if shot {
                    heights.extend(sim.npcs[0].mind.as_ref().unwrap().aim_point.map(|p| p[1]));
                }
                recorder.after_tick(&input, &sim);
            }
            assert!(heights.len() >= 2, "closed {closed}: he fired {heights:?}");
            second_heights.push(heights[1]);
            let sum = sim.checksum();
            let bytes = recorder.finish(&sim).to_bytes();
            assert_eq!(bytes[7], if closed { VERSION } else { CLOSED_HEAD_AIM_FROM - 1 });
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules.hunt_roe, closed);
            let back = Recording::from_bytes(&bytes).unwrap();
            assert_eq!(back.header.rules.closed_head_aim, closed);
            // Played back under the file's rules, the live ones with the rule on
            let live = Rules { closed_head_aim: true, ..rules };
            let mut playback = Playback::new(back.clone());
            let mut again = standoff(live);
            Rules::for_frame(Some(&playback), None, live).apply(&mut again);
            assert_eq!(again.closed_head_aim, closed);
            while let Some(input) = playback.next_input() {
                again.tick(&[input], TICK);
                assert_eq!(playback.after_tick(&again), None, "closed {closed}");
            }
            assert_eq!(again.checksum(), sum, "closed {closed}");
        }
        // The chest with the rule, the head without
        assert!(second_heights[0] < second_heights[1] - 20.0, "{second_heights:?}");
    }

    /// The demo room on a flat test level whose panic point is in a corner: a terrorist whose fear
    /// is 30 over his Self-control faces the player, who cannot be hurt. With the fear reactions on
    /// he panics and runs to the panic point. The game recorded so replays exact under its file's
    /// rules, whatever the live rules say; without the rule he stands and fights.
    #[test]
    fn a_game_with_fear_reactions_replays_exact() {
        use crate::mission::{Alertness, Stance};
        use crate::sim::terrorist::Mind;
        let spot = [-300.0, 0.0, -300.0];
        let standoff = |rules: Rules| {
            let level = Rc::new(crate::demo::map());
            let world = CollisionWorld::from_map(&level, Params::default());
            let mut mind = Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
            mind.fear.amount = 60.5;
            let npc = crate::sim::characters::Npc { pos: [0.0, 0.0, 300.0], floor: 0.0, yaw: 180.0, stance: Some(Stance::Stand), mind: Some(mind), ..Default::default() };
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = Sim::new(level, world, config, None, vec![npc]);
            let panic = crate::sht::CoverPoint { at: spot, d1: [-1.0, 1.0], d2: [1.0, 1.0], crouch: false };
            sim.sht = Some(crate::sht::tests::flat_level(500.0, Vec::new(), vec![panic]));
            rules.apply(&mut sim);
            sim.god = true;
            sim.add_player([0.0, 0.0, -350.0]);
            sim
        };
        let near = |sim: &Sim| (sim.npcs[0].pos[0] - spot[0]).hypot(sim.npcs[0].pos[2] - spot[2]) < 40.0;
        let rules = Rules { original_terrorists: true, original_brain: true, fear_and_stealth: true, fear_reactions: true, ..header().rules };
        let mut sim = standoff(rules);
        let mut recorder = Recorder::new(Header { rules, ..header() });
        for _ in 0..120 {
            let input = Input { run: true, ..Input::default() };
            Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
            sim.tick(&[input], TICK);
            recorder.after_tick(&input, &sim);
        }
        assert!(sim.npcs[0].mind.as_ref().unwrap().fear_checked);
        assert!(near(&sim), "he ran to the panic point: {:?}", sim.npcs[0].pos);
        let sum = sim.checksum();
        let back = Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap();
        assert!(back.header.rules.fear_reactions);
        // Played back under the file's rules, the live ones without it
        let live = Rules { fear_reactions: false, ..rules };
        let mut playback = Playback::new(back.clone());
        let mut again = standoff(live);
        Rules::for_frame(Some(&playback), None, live).apply(&mut again);
        assert!(again.fear_reactions);
        while let Some(input) = playback.next_input() {
            again.tick(&[input], TICK);
            assert_eq!(playback.after_tick(&again), None);
        }
        assert_eq!(again.checksum(), sum);
        assert!(near(&again));
        // The same game without the rule is another: he stays and fights
        let mut old = standoff(live);
        for _ in 0..120 {
            old.tick(&[Input { run: true, ..Input::default() }], TICK);
        }
        assert!(!near(&old) && !old.npcs[0].mind.as_ref().unwrap().fear_checked);
        assert_ne!(old.checksum(), sum);
    }

    /// The demo room: a terrorist of a team set to Defend stands with his back to the player, who
    /// fires three shots into the wall behind himself. With the reaction rule (and the original's
    /// hearing) the terrorist hears them and reacts. The game recorded so replays exact under its
    /// file's rules, whatever the live rules say; without the rule it is another game.
    #[test]
    fn a_game_with_heard_reaction_replays_exact() {
        use crate::mission::{Alertness, Plan, Stance};
        use crate::sim::terrorist::{Mind, Orders};
        let room = |rules: Rules| {
            let level = Rc::new(crate::demo::map());
            let world = CollisionWorld::from_map(&level, Params::default());
            let orders = Rc::new(Orders { plan: Plan { mode: Some(5), ..Plan::default() }, ..Orders::default() });
            let npc = crate::sim::characters::Npc {
                pos: [0.0, 0.0, 300.0], floor: 0.0, yaw: 0.0, stance: Some(Stance::Stand),
                mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3).with_orders(0, orders)),
                ..Default::default()
            };
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = Sim::new(level, world, config, None, vec![npc]);
            rules.apply(&mut sim);
            sim.god = true;
            sim.add_player([0.0, 0.0, -350.0]);
            sim
        };
        // Facing the wall behind him (-z), firing the first three ticks
        let input = |tick: u32| {
            let mut input = Input { fire: tick < 3, ..Input::default() };
            input.set_look(180.0, 0.0);
            input
        };
        let reacting = |sim: &Sim| !sim.npcs[0].mind.as_ref().unwrap().heard_steps.is_empty();
        let rules = Rules { original_hearing: true, heard_reaction: true, original_brain: true, ..header().rules };
        let mut sim = room(rules);
        let mut recorder = Recorder::new(Header { rules, ..header() });
        let mut reacted = false;
        for tick in 0..240 {
            let input = input(tick);
            Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
            sim.tick(&[input], TICK);
            reacted |= reacting(&sim);
            recorder.after_tick(&input, &sim);
        }
        assert!(reacted, "he never reacted to the shots");
        let sum = sim.checksum();
        let back = Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap();
        assert!(back.header.rules.heard_reaction);
        // Played back under the file's rules, the live ones without it
        let live = Rules { heard_reaction: false, ..rules };
        let mut playback = Playback::new(back.clone());
        let mut again = room(live);
        Rules::for_frame(Some(&playback), None, live).apply(&mut again);
        assert!(again.heard_reaction);
        while let Some(input) = playback.next_input() {
            again.tick(&[input], TICK);
            assert_eq!(playback.after_tick(&again), None);
        }
        assert_eq!(again.checksum(), sum);
        // The same game without the rule is another: he never reacts so
        let mut old = room(live);
        let mut reacted = false;
        for tick in 0..240 {
            old.tick(&[input(tick)], TICK);
            reacted |= reacting(&old);
        }
        assert!(!reacted);
        assert_ne!(old.checksum(), sum);
    }

    #[test]
    fn the_locked_doors_rule_comes_with_version_70_and_version_69_is_unchanged() {
        assert!(!Rules::default().locked_doors);
        assert!(live_locked_doors());
        assert!(VERSION >= LOCKED_DOORS_FROM && LOCKED_DOORS_FROM == 70);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.locked_doors);
        let off = Recording { header: Header { rules: Rules { locked_doors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // Version 69 (and earlier) has locked_doors off and replays unchanged
        for old in [62, 68, 69] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.locked_doors, "version {old}");
            let mut sim = demo_sim();
            sim.locked_doors = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { locked_doors: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.locked_doors, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.locked_doors);
    }

    #[test]
    fn the_mission_objects_rule_comes_with_version_72_and_version_69_is_unchanged() {
        assert!(!Rules::default().mission_objects);
        assert!(live_mission_objects());
        assert!(VERSION >= MISSION_OBJECTS_FROM && MISSION_OBJECTS_FROM == 72);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.mission_objects);
        let off = Recording { header: Header { rules: Rules { mission_objects: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        for old in [69, 70, 71] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.mission_objects, "version {old}");
            let mut sim = demo_sim();
            sim.mission_objects = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { mission_objects: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.mission_objects, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.mission_objects);
    }

    #[test]
    fn the_weapon_zooms_rule_comes_with_version_73_and_version_69_is_unchanged() {
        assert!(!Rules::default().weapon_zooms);
        assert!(live_weapon_zooms());
        assert!(VERSION >= WEAPON_ZOOMS_FROM && WEAPON_ZOOMS_FROM == 73);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.weapon_zooms);
        let off = Recording { header: Header { rules: Rules { weapon_zooms: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        for old in [69, 70, 71, 72] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.weapon_zooms, "version {old}");
            let mut sim = demo_sim();
            sim.weapon_zooms = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { weapon_zooms: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.weapon_zooms, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.weapon_zooms);
    }

    #[test]
    fn the_shot_one_room_rule_comes_with_version_74_and_earlier_versions_are_unchanged() {
        assert!(!Rules::default().shot_one_room);
        assert!(live_shot_one_room());
        assert!(VERSION >= SHOT_ONE_ROOM_FROM && SHOT_ONE_ROOM_FROM == 74);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.shot_one_room);
        let off = Recording { header: Header { rules: Rules { shot_one_room: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes());
        // Versions 69, 70, 71, 72, 73 all have shot_one_room off and replay unchanged
        for old in [69, 70, 71, 72, 73] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.shot_one_room, "version {old}");
            let mut sim = demo_sim();
            sim.shot_one_room = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { shot_one_room: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.shot_one_room, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.shot_one_room);
    }

    #[test]
    fn the_zoom_steps_rule_comes_with_version_75_and_older_files_are_unchanged() {
        assert!(!Rules::default().zoom_steps);
        assert!(live_zoom_steps());
        assert!(VERSION >= ZOOM_STEPS_FROM && ZOOM_STEPS_FROM == 75);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.zoom_steps);
        let off = Recording { header: Header { rules: Rules { zoom_steps: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        for old in [69, 70, 71, 72, 73, 74] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.zoom_steps, "version {old}");
            let mut sim = demo_sim();
            sim.zoom_steps = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { zoom_steps: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.zoom_steps, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.zoom_steps);
    }

    #[test]
    fn the_floor_bound_rule_comes_with_version_77_and_older_files_are_unchanged() {
        assert!(!Rules::default().floor_bound);
        assert!(live_floor_bound());
        assert!(VERSION >= FLOOR_BOUND_FROM && FLOOR_BOUND_FROM == 77);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.floor_bound);
        let off = Recording { header: Header { rules: Rules { floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        for old in [69, 70, 71, 72, 73, 74, 75, 76] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.floor_bound, "version {old}");
            let mut sim = demo_sim();
            sim.set_floor_bound(true);
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { floor_bound: true, hostage_leaf_wait: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.floor_bound, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.floor_bound);
    }

    #[test]
    fn the_hostage_leaf_wait_rule_comes_with_version_78_and_older_files_are_unchanged() {
        assert!(!Rules::default().hostage_leaf_wait);
        assert!(live_hostage_leaf_wait());
        assert!(VERSION >= HOSTAGE_LEAF_WAIT_FROM && HOSTAGE_LEAF_WAIT_FROM == 78);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.hostage_leaf_wait);
        let off = Recording { header: Header { rules: Rules { hostage_leaf_wait: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        for old in [69, 70, 71, 72, 73, 74, 75, 76, 77] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.hostage_leaf_wait, "version {old}");
            let mut sim = demo_sim();
            sim.hostage_leaf_wait = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { hostage_leaf_wait: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.hostage_leaf_wait, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.hostage_leaf_wait);
    }

    #[test]
    fn the_auto_doors_rule_comes_with_version_76_and_older_files_are_unchanged() {
        assert!(!Rules::default().auto_doors);
        assert!(live_auto_doors());
        assert!(VERSION >= AUTO_DOORS_FROM && AUTO_DOORS_FROM == 76);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.auto_doors);
        let off = Recording { header: Header { rules: Rules { auto_doors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        for old in [69, 70, 71, 72, 73, 74, 75] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.auto_doors, "version {old}");
            let mut sim = demo_sim();
            sim.auto_doors = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { auto_doors: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.auto_doors, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.auto_doors);
    }

    #[test]
    fn the_hostage_follow_rule_comes_with_version_85_and_older_files_are_unchanged() {
        assert!(!Rules::default().hostage_follow);
        assert!(live_hostage_follow());
        assert!(VERSION >= HOSTAGE_FOLLOW_FROM && HOSTAGE_FOLLOW_FROM == 85);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.hostage_follow);
        let off = Recording { header: Header { rules: Rules { hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        // 80 and 83 were reserved by a build that never shipped: they read, and without the rule
        for old in [79, 80, 81, 82, 83, 84] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.hostage_follow, "version {old}");
            let mut sim = demo_sim();
            sim.hostage_follow = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { hostage_follow: true, animated_doors: true, track_loops: true, plan_steps: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.hostage_follow, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.hostage_follow);
    }

    #[test]
    fn the_animated_doors_rule_comes_with_version_87_and_older_files_are_unchanged() {
        assert!(!Rules::default().animated_doors);
        assert!(live_animated_doors());
        assert!(VERSION >= ANIMATED_DOORS_FROM && ANIMATED_DOORS_FROM == 87);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.animated_doors);
        let off = Recording { header: Header { rules: Rules { animated_doors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        // 79 to 86 play with the doors off, and 87 on
        for old in [79, 80, 81, 82, 83, 84, 85, 86] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.animated_doors, "version {old}");
            let mut sim = demo_sim();
            sim.animated_doors = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { animated_doors: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.animated_doors, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let rec = Recording::from_bytes(&as_version(&plain, 87)).unwrap();
        assert!(rec.header.rules.animated_doors, "version 87");
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.animated_doors);
    }

    #[test]
    fn the_plan_steps_rule_comes_with_version_88_and_older_files_are_unchanged() {
        assert!(!Rules::default().plan_steps);
        assert!(live_plan_steps());
        assert!(VERSION >= PLAN_STEPS_FROM && PLAN_STEPS_FROM == 88);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.plan_steps);
        let off = Recording { header: Header { rules: Rules { plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        // The oldest versions still read, and every one before 88 plays with the rule off: the four steps dropped
        for old in [19, 40, 62, 79, 80, 81, 82, 83, 84, 85, 86, 87] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.plan_steps, "version {old}");
            let mut sim = demo_sim();
            sim.plan_steps = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { plan_steps: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.plan_steps, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.plan_steps);
    }

    #[test]
    fn the_plan_steps_more_rule_comes_with_version_89_and_older_files_are_unchanged() {
        assert!(!Rules::default().plan_steps_more);
        assert!(live_plan_steps_more());
        assert!(VERSION >= PLAN_STEPS_MORE_FROM && PLAN_STEPS_MORE_FROM == 89);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.plan_steps_more);
        let off = Recording { header: Header { rules: Rules { plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        // Every version before 89 plays with the rule off: the four steps dropped
        for old in [19, 40, 62, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.plan_steps_more, "version {old}");
            let mut sim = demo_sim();
            sim.plan_steps_more = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { plan_steps_more: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.plan_steps_more, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // Version 88 kept its own rule
        assert!(Recording::from_bytes(&as_version(&plain, 88)).unwrap().header.rules.plan_steps);
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.plan_steps_more);
    }

    #[test]
    fn the_escort_sight_rule_comes_with_version_91_and_older_files_are_unchanged() {
        assert!(!Rules::default().escort_sight);
        assert!(live_escort_sight());
        assert!(VERSION >= ESCORT_SIGHT_FROM && ESCORT_SIGHT_FROM == 91);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.escort_sight);
        let off = Recording { header: Header { rules: Rules { escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        // Every version before 91 plays with the rule off
        for old in [19, 40, 79, 85, 88, 89] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.escort_sight, "version {old}");
            let mut sim = demo_sim();
            sim.escort_sight = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { escort_sight: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.escort_sight, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.escort_sight);
    }

    #[test]
    fn the_team_zones_rule_comes_with_version_92_and_older_files_are_unchanged() {
        assert!(!Rules::default().team_zones);
        assert!(live_team_zones());
        assert!(VERSION >= TEAM_ZONES_FROM && TEAM_ZONES_FROM == 92);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.team_zones);
        let off = Recording { header: Header { rules: Rules { team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        // Every version before 92 plays with the rule off, the oldest ones too
        for old in [19, 40, 79, 85, 88, 89, 91] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.team_zones, "version {old}");
            let mut sim = demo_sim();
            sim.team_zones = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { team_zones: true, no_surrender: true, body_rooms: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.team_zones, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.team_zones);
    }

    #[test]
    fn the_no_surrender_rule_comes_with_version_93_and_older_files_are_unchanged() {
        assert!(!Rules::default().no_surrender);
        assert!(!live_no_surrender(&[]));
        assert!(VERSION >= NO_SURRENDER_FROM && NO_SURRENDER_FROM == 93);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.no_surrender);
        let off = Recording { header: Header { rules: Rules { no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        // Every version before 93 plays with the rule off, the oldest ones too
        for old in [19, 40, 79, 85, 88, 89, 91, 92] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.no_surrender, "version {old}");
            let mut sim = demo_sim();
            sim.no_surrender = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { no_surrender: true, body_rooms: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.no_surrender, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.no_surrender);
    }

    #[test]
    fn the_body_rooms_rule_comes_with_version_94_and_older_files_are_unchanged() {
        assert!(!Rules::default().body_rooms);
        assert!(live_body_rooms());
        assert!(VERSION >= BODY_ROOMS_FROM && BODY_ROOMS_FROM == 94);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.body_rooms);
        let off = Recording { header: Header { rules: Rules { body_rooms: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        // No bit of its own: with the rule off the file is the same but for its version, 93 (one made now is this build's)
        let (off_bytes, plain_bytes) = (off.to_bytes(), plain.to_bytes());
        assert_eq!((off_bytes[7], plain_bytes[7]), (93, VERSION));
        assert_eq!(off_bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
        // Every version before 94 plays with the rule off, the oldest ones too
        for old in [19, 40, 79, 85, 88, 89, 91, 92, 93] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.body_rooms, "version {old}");
            let mut sim = demo_sim();
            sim.body_rooms = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { body_rooms: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.body_rooms, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.body_rooms);
    }

    #[test]
    fn the_closed_head_aim_rule_comes_with_version_95_and_older_files_are_unchanged() {
        assert!(!Rules::default().closed_head_aim);
        assert!(live_closed_head_aim());
        assert!(VERSION >= CLOSED_HEAD_AIM_FROM && CLOSED_HEAD_AIM_FROM == 95);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.closed_head_aim);
        // (the hunt's drawn rules of engagement, of the next version, go with it: see `Rules::storable`)
        let off = Recording { header: Header { rules: Rules { closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        // No bit of its own: with the rule off the file is the same but for its version, 94 (one made now is this build's)
        let (off_bytes, plain_bytes) = (off.to_bytes(), plain.to_bytes());
        assert_eq!((off_bytes[7], plain_bytes[7]), (94, VERSION));
        // With it on and only the hunt's rule off, 95
        let head_only = Recording { header: Header { rules: Rules { hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let head_bytes = head_only.to_bytes();
        assert_eq!(head_bytes[7], 95);
        assert_eq!(head_bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
        let rules = Recording::from_bytes(&head_bytes).unwrap().header.rules;
        assert!(rules.closed_head_aim && !rules.hunt_roe);
        assert_eq!(off_bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
        // Every version before 95 plays with the rule off, the oldest ones too
        for old in [19, 40, 79, 85, 88, 89, 91, 92, 93, 94] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.closed_head_aim, "version {old}");
            let mut sim = demo_sim();
            sim.closed_head_aim = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { closed_head_aim: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.closed_head_aim, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.closed_head_aim);
    }

    #[test]
    fn the_hunt_roe_rule_comes_with_version_96_and_older_files_are_unchanged() {
        assert!(!Rules::default().hunt_roe);
        assert!(live_hunt_roe(&[]) && !live_hunt_roe(&["hunt_roe".to_string()]));
        assert!(VERSION >= HUNT_ROE_FROM && HUNT_ROE_FROM == 96);
        // 94 and 95 are each read, once
        assert_eq!((OLDER.iter().filter(|&&v| v == 94).count(), OLDER.iter().filter(|&&v| v == 95).count()), (1, 1));
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.hunt_roe && back.header.rules.closed_head_aim);
        // No bit of its own: with the rule off the file is the same but for its version, 95, and with the closed head
        // aim off too, 94
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        let plain_bytes = plain.to_bytes();
        for (rules, version) in [(Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, 95), (Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, closed_head_aim: false, ..plain.header.rules }, 94)] {
            let bytes = off(rules).to_bytes();
            assert_eq!((bytes[7], plain_bytes[7]), (version, VERSION));
            assert_eq!(bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "version {version}");
        }
        // The hunt's rule without the closed head aim has no version: it is refused, never written as another
        let neither = off(Rules { closed_head_aim: false, ..plain.header.rules });
        assert!(!neither.header.rules.storable());
        assert!(neither.try_to_bytes().is_err());
        // Every version before 96 plays with the rule off, the oldest ones too
        for old in [19, 40, 79, 91, 93, 94, 95] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.hunt_roe, "version {old}");
            assert_eq!(rec.header.rules.closed_head_aim, old >= 95, "version {old}");
            assert_eq!(rec.version, old);
            if old >= STAND_INS_FROM {
                assert_eq!(rec.to_bytes()[7], old, "version {old} is written again as itself");
            }
        }
    }

    /// A terrorist whose plan targets a hostage across the demo room (`TargetActor`), the hostage's file saying it is a
    /// terrorist threat. None without the characters' models.
    fn targeted_hostage() -> Option<Sim> {
        use crate::sim::terrorist::{Mind, Orders};
        let mut chars = crate::sim::characters::Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?;
        let mind = Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
        let route = vec![crate::mission::Step::Target("Hostage1".into()), crate::mission::Step::Guard(10000.0)];
        let orders = Rc::new(Orders { plan: crate::mission::Plan { route, ..Default::default() }, ..Orders::default() });
        let terrorist = crate::sim::characters::Npc {
            pos: [0.0, 0.0, 300.0], stance: Some(crate::mission::Stance::Stand), mind: Some(mind.with_orders(0, orders)), ..Default::default()
        };
        let hostage = crate::sim::characters::Npc { pos: [300.0, 0.0, -300.0], stance: Some(crate::mission::Stance::Stand), name: "Hostage1".into(), terrorist_threat: true, ..Default::default() };
        let feet_to_origin = -chars.body(&hostage).0.bounds().0[1];
        let hostage = crate::sim::characters::Npc { pos: [300.0, feet_to_origin, -300.0], ..hostage };
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut npcs = vec![terrorist, hostage];
        npcs[0].weapon = chars.add_weapon("tw_ak47.wpn");
        let mut sim = Sim::new(level, world, config, Some(chars), npcs);
        sim.add_player([0.0, 0.0, -350.0]);
        Some(sim)
    }

    #[test]
    fn the_hostage_enemy_rule_comes_with_version_97_and_a_version_96_file_replays_with_the_old_rule() {
        assert!(!Rules::default().hostage_enemy);
        assert!(live_hostage_enemy(&[]) && !live_hostage_enemy(&["hunt_roe".to_string()]));
        assert!(VERSION >= HOSTAGE_ENEMY_FROM && HOSTAGE_ENEMY_FROM == 97);
        assert_eq!(OLDER.iter().filter(|&&v| v == 96).count(), 1, "96 is read, once");
        // No bit of its own: with the rule off the file is the same but for its version, 96, and lower with the rules
        // before it off
        let (plain, _) = play();
        let plain = Recording { header: Header { rules: Rules { hostage_enemy: true, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 97);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, 96), (Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, hunt_roe: false, ..plain.header.rules }, 95)] {
            let bytes = off(rules).to_bytes();
            assert_eq!(bytes[7], version);
            assert_eq!(bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "version {version}");
        }
        // The rule without the hunt's drawn rules of engagement has no version: it is refused
        let lone = off(Rules { hunt_roe: false, ..plain.header.rules });
        assert!(!lone.header.rules.storable() && lone.try_to_bytes().is_err());
        for old in [19, 79, 94, 95, 96] {
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.hostage_enemy, "version {old}");
            assert_eq!(rec.header.rules.hunt_roe, old >= 96, "version {old}");
        }
        // A game where it counts: a terrorist targets a threat hostage. Made under version 96 it fires on them, under 97 it
        // does not; each replays exactly, whatever the live rules
        let Some(_) = targeted_hostage() else { return };
        let free = Input { observer: Some([0.0, 0.0, -350.0]), ..Input::default() };
        let record = |hostage_enemy: bool| -> (Recording, Sim) {
            let mut sim = targeted_hostage().unwrap();
            let rules = Rules { hostage_enemy, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..header().rules };
            let mut recorder = Recorder::new(Header { rules, ..header() });
            for _ in 0..(8.0 / TICK) as usize {
                Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
                sim.tick(&[free], TICK);
                recorder.after_tick(&free, &sim);
            }
            (Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap(), sim)
        };
        let (v96, v96_sim) = record(false);
        let (v97, v97_sim) = record(true);
        assert_eq!((v96.version, v97.version), (96, 97));
        assert!(v96_sim.npcs[1].health.is_dead() && !v97_sim.npcs[1].health.is_dead());
        for (rec, made) in [(&v96, &v96_sim), (&v97, &v97_sim)] {
            for live in [Rules { hostage_enemy: true, ..header().rules }, Rules::default()] {
                let mut sim = targeted_hostage().unwrap();
                let mut playback = Playback::new(rec.clone());
                let mut desync = None;
                loop {
                    Rules::for_frame(Some(&playback), None, live).apply(&mut sim);
                    let Some(input) = playback.next_input() else { break };
                    sim.tick(&[input], TICK);
                    desync = desync.or(playback.after_tick(&sim));
                }
                assert_eq!(desync, None, "version {}", rec.version);
                assert_eq!(sim.checksum(), made.checksum(), "version {}", rec.version);
            }
        }
    }

    /// A terrorist on a SearchAndDestroy of a hostage across the demo room who is no enemy (the hostage's file says he is no
    /// terrorist threat, the team's flag is on). None without the characters' models.
    fn hunted_hostage() -> Option<Sim> {
        use crate::mission::Step;
        let mut sim = targeted_hostage()?;
        let route = vec![Step::EngageHostages(true), Step::Hunt("Hostage1".into()), Step::Guard(10000.0)];
        let orders = Rc::new(crate::sim::terrorist::Orders { plan: crate::mission::Plan { route, ..Default::default() }, ..Default::default() });
        let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, orders);
        sim.npcs[0].mind = Some(mind);
        sim.npcs[1].terrorist_threat = false;
        Some(sim)
    }

    #[test]
    fn the_hunt_holds_rule_comes_with_version_98_and_a_version_97_file_replays_with_the_old_hunt() {
        assert!(!Rules::default().hunt_holds);
        assert!(live_hunt_holds(&[]) && !live_hunt_holds(&["hunt_roe".to_string()]));
        assert!(VERSION >= HUNT_HOLDS_FROM && HUNT_HOLDS_FROM == 98);
        assert_eq!(OLDER.iter().filter(|&&v| v == 97).count(), 1, "97 is read, once");
        assert!(hunt_holds_in(98) && !hunt_holds_in(97));
        // No bit of its own: with the rule off the file is the same but for its version, 97, and lower with the rules
        // before it off
        let (plain, _) = play();
        assert!(plain.header.rules.hunt_holds);
        let plain = Recording { header: Header { rules: Rules { advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 98);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, 97), (Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, hostage_enemy: false, ..plain.header.rules }, 96)] {
            let bytes = off(rules).to_bytes();
            assert_eq!(bytes[7], version);
            assert_eq!(bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "version {version}");
        }
        // The rule without the hostage rule has no version: it is refused
        let lone = off(Rules { hostage_enemy: false, ..plain.header.rules });
        assert!(!lone.header.rules.storable() && lone.try_to_bytes().is_err());
        for old in [19, 79, 95, 96, 97] {
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.hunt_holds, "version {old}");
            assert_eq!(rec.header.rules.hostage_enemy, old >= 97, "version {old}");
            if old >= STAND_INS_FROM {
                assert_eq!(rec.to_bytes()[7], old, "version {old} is written again as itself");
            }
        }
        // A game where it counts: a terrorist hunts a hostage who is no enemy. Made under version 97 it walks up to him,
        // under 98 it stops where it sees him; each replays exactly, whatever the live rules
        let Some(_) = hunted_hostage() else { return };
        let free = Input { observer: Some([0.0, 0.0, -350.0]), ..Input::default() };
        let record = |hunt_holds: bool| -> (Recording, Sim) {
            let mut sim = hunted_hostage().unwrap();
            let rules = Rules { hunt_holds, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..header().rules };
            let mut recorder = Recorder::new(Header { rules, ..header() });
            for _ in 0..(8.0 / TICK) as usize {
                Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
                sim.tick(&[free], TICK);
                recorder.after_tick(&free, &sim);
            }
            (Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap(), sim)
        };
        let (v97, v97_sim) = record(false);
        let (v98, v98_sim) = record(true);
        assert_eq!((v97.version, v98.version), (97, 98));
        let near = |sim: &Sim| (sim.npcs[0].pos[0] - sim.npcs[1].pos[0]).hypot(sim.npcs[0].pos[2] - sim.npcs[1].pos[2]);
        assert!(near(&v97_sim) < 100.0 && near(&v98_sim) > 150.0, "{} {}", near(&v97_sim), near(&v98_sim));
        assert!(!v97_sim.npcs[1].health.is_dead() && !v98_sim.npcs[1].health.is_dead());
        for (rec, made) in [(&v97, &v97_sim), (&v98, &v98_sim)] {
            for live in [Rules { hunt_holds: true, ..header().rules }, Rules::default()] {
                let mut sim = hunted_hostage().unwrap();
                let mut playback = Playback::new(rec.clone());
                let mut desync = None;
                loop {
                    Rules::for_frame(Some(&playback), None, live).apply(&mut sim);
                    let Some(input) = playback.next_input() else { break };
                    sim.tick(&[input], TICK);
                    desync = desync.or(playback.after_tick(&sim));
                }
                assert_eq!(desync, None, "version {}", rec.version);
                assert_eq!(sim.checksum(), made.checksum(), "version {}", rec.version);
            }
        }
    }

    /// A terrorist of an Advance team at Normal pace standing a guard, the last step of its plan, in the demo room, who
    /// remembers a shot near it, and the player across the room
    fn remembering_advancer() -> Sim {
        use crate::sim::terrorist::{Known, Mind, Orders, Sign};
        let mind = Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
        let plan = crate::mission::Plan { mode: Some(6), pace: Some(crate::sim::original_ai::Pace::Normal), route: vec![crate::mission::Step::Guard(10000.0)], ..Default::default() };
        let mut mind = mind.with_orders(0, Rc::new(Orders { plan, ..Orders::default() }));
        mind.known.push(Known { level: 3, ..Known::of(Sign::Heard, None, [0.0, 50.0, -300.0], 0.0) });
        let terrorist = crate::sim::characters::Npc { pos: [0.0, 0.0, 300.0], stance: Some(crate::mission::Stance::Stand), mind: Some(mind), ..Default::default() };
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, vec![terrorist]);
        sim.add_player([0.0, 0.0, -350.0]);
        sim
    }

    #[test]
    fn the_advance_retarget_rule_comes_with_version_99_and_a_version_98_file_replays_without_it() {
        assert!(!Rules::default().advance_retarget);
        assert!(live_advance_retarget(&[]) && !live_advance_retarget(&["hunt_roe".to_string()]));
        assert!(VERSION >= ADVANCE_RETARGET_FROM && ADVANCE_RETARGET_FROM == 99);
        assert_eq!(OLDER.iter().filter(|&&v| v == 98).count(), 1, "98 is read, once");
        assert!(advance_retarget_in(99) && !advance_retarget_in(98));
        // No bit of its own: with the rule off the file is the same but for its version, 98, and lower with the rules
        // before it off
        let (plain, _) = play();
        assert!(plain.header.rules.advance_retarget);
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], VERSION);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, 98), (Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, hunt_holds: false, ..plain.header.rules }, 97)] {
            let bytes = off(rules).to_bytes();
            assert_eq!(bytes[7], version);
            assert_eq!(bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "version {version}");
        }
        // The rule without the hunt step's rule has no version: it is refused
        let lone = off(Rules { hunt_holds: false, ..plain.header.rules });
        assert!(!lone.header.rules.storable() && lone.try_to_bytes().is_err());
        for old in [19, 79, 96, 97, 98] {
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.advance_retarget, "version {old}");
            assert_eq!(rec.header.rules.hunt_holds, old >= 98, "version {old}");
            if old >= STAND_INS_FROM {
                assert_eq!(rec.to_bytes()[7], old, "version {old} is written again as itself");
            }
        }
        // A game where it counts: an Advance terrorist at Normal pace on its plan's guard remembers a near shot. Made
        // under version 98 it takes cover and holds; under 99 it keeps its guard; each replays exactly, whatever the live
        // rules, with the player in the room or watching
        for observer in [true, false] {
            let input = if observer { Input { observer: Some([0.0, 0.0, -350.0]), ..Input::default() } } else { Input::default() };
            let record = |advance_retarget: bool| -> (Recording, Sim) {
                let mut sim = remembering_advancer();
                let rules = Rules { advance_retarget, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, original_hearing: true, heard_reaction: true, original_terrorists: true, ..header().rules };
                let mut recorder = Recorder::new(Header { rules, ..header() });
                for _ in 0..(3.0 / TICK) as usize {
                    Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
                    sim.tick(&[input], TICK);
                    recorder.after_tick(&input, &sim);
                }
                (Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap(), sim)
            };
            let (v98, v98_sim) = record(false);
            let (v99, v99_sim) = record(true);
            assert_eq!((v98.version, v99.version), (98, 99));
            let steps = |sim: &Sim| sim.npcs[0].mind.as_ref().unwrap().heard_steps.len();
            assert!(steps(&v98_sim) > 0 && steps(&v99_sim) == 0, "observer {observer}: {} {}", steps(&v98_sim), steps(&v99_sim));
            for (rec, made) in [(&v98, &v98_sim), (&v99, &v99_sim)] {
                for live in [Rules { original_hearing: true, heard_reaction: true, original_terrorists: true, ..header().rules }, Rules::default()] {
                    let mut sim = remembering_advancer();
                    let mut playback = Playback::new(rec.clone());
                    let mut desync = None;
                    loop {
                        Rules::for_frame(Some(&playback), None, live).apply(&mut sim);
                        let Some(input) = playback.next_input() else { break };
                        sim.tick(&[input], TICK);
                        desync = desync.or(playback.after_tick(&sim));
                    }
                    assert_eq!(desync, None, "version {} observer {observer}", rec.version);
                    assert_eq!(sim.checksum(), made.checksum(), "version {} observer {observer}", rec.version);
                }
            }
        }
    }

    /// A terrorist whose plan is a RadioCheckIn at 1 s, and the leader of another team it calls, both with radios, on the
    /// demo level; each radio line is 2 s long
    fn radio_check_in() -> Sim {
        use crate::mission::{Alertness, Plan, Stance, Step};
        use crate::sim::terrorist::{Mind, Orders};
        let mut sim = demo_sim();
        for (team, at) in [(0, [0.0, 0.0, 300.0]), (1, [300.0, 0.0, 300.0])] {
            let route = if team == 0 { vec![Step::CheckIn { times: vec![1.0], interval: 30.0 }, Step::Guard(10000.0)] } else { Vec::new() };
            let mut mind = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3)
                .with_orders(team, Rc::new(Orders { plan: Plan { route, ..Plan::default() }, ..Orders::default() }));
            mind.radio = true;
            sim.npcs.push(crate::sim::characters::Npc { pos: at, floor: 0.0, stance: Some(Stance::Stand), mind: Some(mind), name: format!("T{team}"), ..Default::default() });
        }
        sim.set_radio_files(crate::sim::terrorist::more::RadioFiles::from_fn(|_, _| Some(2.0)));
        sim
    }

    #[test]
    fn the_radio_lines_rule_comes_with_version_100_and_a_version_98_file_replays_without_it() {
        assert!(!Rules::default().radio_lines);
        assert!(live_radio_lines(&[]) && !live_radio_lines(&["hunt_roe".to_string()]));
        assert!(VERSION >= RADIO_LINES_FROM && RADIO_LINES_FROM == 100);
        assert_eq!(OLDER.iter().filter(|&&v| v == 98).count(), 1, "98 is read, once");
        assert_eq!(OLDER.iter().filter(|&&v| v == ADVANCE_RETARGET_FROM).count(), 1, "99 is read, once");
        assert!(radio_lines_in(100) && !radio_lines_in(99) && !radio_lines_in(98));
        // No bit of its own: with the rule off the file is the same but for its version, 99, and lower with the rules
        // before it off (a file keeps the radio lines' hash only when its game ran the rule)
        // (with the GrenadeLocation rule of version 101 off, which goes with it: see `Rules::storable`)
        let (plain, _) = play();
        assert!(plain.header.rules.radio_lines);
        let plain = Recording { header: Header { rules: Rules { grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        // (a game whose sim ran without the rule keeps no lengths: see the game below for one that did)
        assert_eq!(plain.radio, None);
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 100);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, 99), (Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, advance_retarget: false, ..plain.header.rules }, 98)] {
            let bytes = off(rules).to_bytes();
            assert_eq!(bytes[7], version);
            assert_eq!(bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "version {version}");
        }
        // The rule without the remembered-threat rule has no version: it is refused
        let lone = off(Rules { advance_retarget: false, ..plain.header.rules });
        assert!(!lone.header.rules.storable() && lone.try_to_bytes().is_err());
        for old in [19, 79, 96, 97, 98, 99] {
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.radio_lines, "version {old}");
            assert_eq!(rec.header.rules.hunt_holds, old >= 98, "version {old}");
            if old >= STAND_INS_FROM {
                assert_eq!(rec.to_bytes()[7], old, "version {old} is written again as itself");
            }
        }
        // A game where it counts: a check-in. Made under version 98 the call comes at the ear (2 s), under 100 after the
        // line (4 s); each replays exactly, whatever the live rules
        let free = Input { observer: Some([0.0, 0.0, -350.0]), ..Input::default() };
        let record = |radio_lines: bool| -> (Recording, Sim, Vec<f32>) {
            let mut sim = radio_check_in();
            let rules = Rules { radio_lines, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..header().rules };
            let mut recorder = Recorder::new(Header { rules, ..header() });
            let mut calls = Vec::new();
            for _ in 0..(8.0 / TICK) as usize {
                Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
                let events = sim.tick(&[free], TICK);
                if events.iter().any(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("calls team 1"))) {
                    calls.push(sim.time);
                }
                recorder.after_tick(&free, &sim);
            }
            (Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap(), sim, calls)
        };
        let (v98, v98_sim, v98_calls) = record(false);
        let (v100, v100_sim, v100_calls) = record(true);
        assert_eq!((v98.version, v100.version), (99, 100));
        // The version 100 file keeps the lengths' hash, and plays back only on a game with the same lengths
        assert_eq!((v98.radio, v100.radio), (None, Some(radio_check_in().radio_files.hash())));
        // which a file written again keeps, and one without the rule is written without
        assert_eq!(Recording::from_bytes(&v100.to_bytes()).unwrap().radio, v100.radio);
        assert_eq!(Recording { radio: None, ..v100.clone() }.to_bytes().len() + 8, v100.to_bytes().len());
        assert!(Playback::new(v100.clone()).check_data(&radio_check_in()).is_ok());
        let mut other = radio_check_in();
        other.set_radio_files(crate::sim::terrorist::more::RadioFiles::from_fn(|_, _| Some(3.0)));
        let refused = Playback::new(v100.clone()).check_data(&other).unwrap_err().to_string();
        assert!(refused.contains("radio line files of other lengths"), "{refused}");
        assert!(Playback::new(v98.clone()).check_data(&other).is_ok(), "an older file keeps no lengths");
        assert!(v98_calls.first().is_some_and(|t| (t - 2.0).abs() < 0.1) && v100_calls.first().is_some_and(|t| (t - 4.0).abs() < 0.1), "{v98_calls:?} {v100_calls:?}");
        // A file of version 98 proper replays without the rule too
        let v98_proper = Recording::from_bytes(&as_version(&v98, 98)).unwrap();
        assert!(!v98_proper.header.rules.radio_lines);
        for (rec, made) in [(&v98, &v98_sim), (&v98_proper, &v98_sim), (&v100, &v100_sim)] {
            for live in [Rules { radio_lines: true, grenade_location: true, ..header().rules }, Rules::default()] {
                let mut sim = radio_check_in();
                let mut playback = Playback::new(rec.clone());
                let mut desync = None;
                let mut calls = Vec::new();
                loop {
                    Rules::for_frame(Some(&playback), None, live).apply(&mut sim);
                    let Some(input) = playback.next_input() else { break };
                    let events = sim.tick(&[input], TICK);
                    if events.iter().any(|e| matches!(e, crate::sim::Event::Log(l) if l.contains("calls team 1"))) {
                        calls.push(sim.time);
                    }
                    desync = desync.or(playback.after_tick(&sim));
                }
                assert_eq!(desync, None, "version {}", rec.version);
                assert_eq!(sim.checksum(), made.checksum(), "version {}", rec.version);
                assert_eq!(calls, if rec.version >= 100 { v100_calls.clone() } else { v98_calls.clone() }, "version {}", rec.version);
            }
        }
    }

    /// A terrorist in the demo room with a GrenadeLocation step: it walks across the room to its post and throws at the
    /// far end, by the player, then walks on. No models are needed.
    fn lobbing() -> Sim {
        use crate::mission::Step;
        use crate::sim::terrorist::{Mind, Orders};
        let route = vec![Step::Throw { grenade: crate::plan::Grenade::FragGrenade, target: [0.0, 0.0, -250.0], from: Some([0.0, 0.0, 250.0]) }, Step::Move([300.0, 0.0, 250.0])];
        let orders = Rc::new(Orders { plan: crate::mission::Plan { route, ..Default::default() }, ..Orders::default() });
        let mut mind = Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3).with_orders(0, orders);
        mind.frags = 3;
        let terrorist = crate::sim::characters::Npc { pos: [-250.0, 0.0, 250.0], stance: Some(crate::mission::Stance::Stand), mind: Some(mind), ..Default::default() };
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, vec![terrorist]);
        sim.add_player([0.0, 0.0, -350.0]);
        sim
    }

    #[test]
    fn men_passing_as_the_original_is_bit_0_of_the_rule_flags_from_version_104_and_older_files_replay_without_it() {
        assert!(!Rules::default().human_collision);
        assert!(live_human_collision(&[]) && !live_human_collision(&["hunt_roe".to_string()]));
        assert!(VERSION >= FOLLOW_FLOOR_FROM && RULE_FLAGS_FROM == 104);
        assert_eq!(OLDER.iter().filter(|&&o| o == AREA_FLOORS_FROM).count(), 1, "103 is read, once");
        assert_eq!(RuleFlags::HUMAN_COLLISION, 1);
        assert!(RuleFlags::live(&[]).has(RuleFlags::HUMAN_COLLISION) && !RuleFlags::live(&["hunt_roe".to_string()]).has(RuleFlags::HUMAN_COLLISION));
        let (plain, _) = play();
        assert!(plain.header.rules.human_collision);
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let at = header_len_of(&plain) - 16;
        assert_eq!(bytes[at..at + 4], (887u32 | 131072).to_le_bytes(), "bits 0 to 9 but 3 and 7, and 17, are set");
        // The rule off: the same file at version 104, the bit clear
        let off = Recording { header: Header { rules: Rules { human_collision: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], VERSION);
        assert_eq!(off_bytes[at..at + 8], 2u64.to_le_bytes());
        assert_eq!(off_bytes[8..at], bytes[8..at]);
        let back = Recording::from_bytes(&off_bytes).unwrap();
        assert!(!back.header.rules.human_collision && back.header.rules.area_floors);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.human_collision);
        // A version 103 file has no flags field: it reads as flags 0
        let old = Recording::from_bytes(&as_version(&plain, 103)).unwrap();
        assert!(!old.header.rules.human_collision && old.header.rules.area_floors);
        // Every bit up to the last rule's is a rule, and the top one the tired man
        assert_eq!(RuleFlags::KNOWN, (1 << 43) - 1 | RuleFlags::GESTURE_ARMS | RuleFlags::RAIL_GAPS | RuleFlags::PEEK_RULES | RuleFlags::OBJECT_LINKS | RuleFlags::OPERATING_DOOR | RuleFlags::THROW_MOTION | RuleFlags::PACE_RULES | RuleFlags::THROUGH_PEOPLE | RuleFlags::HANDS_BUSY | RuleFlags::YIELD_LEGS | RuleFlags::OBJECTIVE_OBJECTS | RuleFlags::RELOAD_RULES | RuleFlags::TRIGGER_RULES | RuleFlags::OWN_STATS | RuleFlags::HOSTAGES_HOLD_BACK | RuleFlags::ESCORT_FOLLOW | RuleFlags::FOLLOWERS_RUN | RuleFlags::BLAST_SENSES | RuleFlags::HOSTAGE_STRIP_WAYS | RuleFlags::MISSION_VERDICTS | RuleFlags::LOST_ENEMY_ZONES | RuleFlags::TERRORIST_CLIMB | RuleFlags::TERRORIST_LEGS | RuleFlags::BLOOM_ON_SPRINT | RuleFlags::SMALL_SOUNDS | RuleFlags::TIMED_GOALS | RuleFlags::FRAG_FRAGMENTS | RuleFlags::FRAG_DOORS | RuleFlags::MOTION_CLOCK | RuleFlags::FALLS_HURT | RuleFlags::STOCK_AI_REST | RuleFlags::HUNT_HIDDEN | RuleFlags::ROUND_ROOMS | RuleFlags::BLOOM_BY_SPEED | RuleFlags::BODY_CLEARANCE | RuleFlags::LADDER_MOTIONS | RuleFlags::VIEWER_RAY | RuleFlags::REAL_FRAGS | RuleFlags::TERRORIST_POSTS | RuleFlags::TEAM_FOLLOW | RuleFlags::TEAM_PACE | RuleFlags::HOSTAGE_RETURNS | RuleFlags::LEAF_CONCEALMENT | RuleFlags::IDLE_LIFE | RuleFlags::FIGHT_ON_THE_MOVE | RuleFlags::TERRORIST_CROSSFIRE | RuleFlags::QUIET_RIFLES | RuleFlags::SPREAD_BY_GAIT | RuleFlags::HELD_AUTO | RuleFlags::SHARED_TARGETS | RuleFlags::HOSTAGE_SURRENDER | RuleFlags::CLIMB_FRONT | RuleFlags::SHOWN_PARTS | RuleFlags::ELITE_BALANCE | RuleFlags::TIRED);
        // The rule without the area floors' rule has no version: it is refused
        let lone = Recording { header: Header { rules: Rules { area_floors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(!lone.header.rules.storable() && lone.try_to_bytes().is_err());
    }

    #[test]
    fn gun_handling_is_bit_3_of_the_rule_flags_and_a_file_without_it_replays_without_the_rule() {
        assert!(!Rules::default().gun_handling && live_gun_handling(&[]) && !live_gun_handling(&["hunt_roe".to_string()]));
        assert_eq!(RuleFlags::GUN_HANDLING, 8);
        assert!(RuleFlags::live(&[]).has(RuleFlags::GUN_HANDLING));
        let (base, _) = play();
        let plain = Recording { header: Header { rules: Rules { gun_handling: true, ..base.header.rules }, ..base.header.clone() }, ..base.clone() };
        let bytes = plain.to_bytes();
        let at = header_len_of(&plain) - 16;
        assert_eq!(bytes[at..at + 8], (895u64 | 131072).to_le_bytes(), "bits 0 to 6, 8, 9 and 17 are set");
        let off_bytes = base.to_bytes();
        assert_eq!(off_bytes[at..at + 8], (887u64 | 131072).to_le_bytes());
        let back = Recording::from_bytes(&off_bytes).unwrap();
        assert!(!back.header.rules.gun_handling && back.header.rules.human_collision);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.gun_handling);
        assert!(!Recording::from_bytes(&as_version(&plain, 103)).unwrap().header.rules.gun_handling);
        let mut sim = Sim::new(Rc::new(crate::demo::map()), CollisionWorld::from_map(&crate::demo::map(), Params::default()), Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, Vec::new());
        sim.gun_handling = true;
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::GUN_HANDLING));
        let mut played = Sim::new(Rc::new(crate::demo::map()), CollisionWorld::from_map(&crate::demo::map(), Params::default()), Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, Vec::new());
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut played);
        assert!(played.gun_handling);
    }

    // A solo recording keeps a pad's aim assist as part of each tick's input, so that played back each shot goes where it went
    #[test]
    fn a_recording_plays_back_the_aim_assist_it_was_played_with() {
        let standoff = || {
            let mind = crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
            let terrorist = crate::sim::characters::Npc { pos: [0.0, 0.0, 300.0], floor: 0.0, yaw: 180.0, stance: Some(crate::mission::Stance::Stand), mind: Some(mind), ..Default::default() };
            let level = Rc::new(crate::demo::map());
            let world = CollisionWorld::from_map(&level, Params::default());
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = Sim::new(level, world, config, None, vec![terrorist]);
            sim.add_player([0.0, 0.0, -350.0]);
            sim.god = true;
            sim.gun_handling = true;
            sim
        };
        let ends = |events: Vec<crate::sim::Event>| events.into_iter().filter_map(|e| match e { crate::sim::Event::Shot { end, .. } => Some(end), _ => None }).collect::<Vec<_>>();
        let assist = crate::sim::assist::quantize(crate::sim::assist::capture(3.0, 1.0));
        let mut sim = standoff();
        let eye = sim.eye(0);
        let d = [0.0 - eye[0], crate::sim::assist::CHEST - eye[1], 300.0 - eye[2]];
        let mut recorder = Recorder::new(Header { rules: Rules { gun_handling: true, ..header().rules }, ..header() });
        let mut played = Vec::new();
        for tick in 0..120u32 {
            let mut input = Input { fire: tick >= 60 && tick % 10 == 0, assist: if tick >= 60 { assist } else { 0 }, ..Input::default() };
            input.set_look(crate::net::bot::yaw_of(d) + 3.0, crate::net::bot::pitch_of(d));
            played.extend(ends(sim.tick(&[input], TICK)));
            recorder.after_tick(&input, &sim);
        }
        assert!(played.len() >= 5, "the gun fired: {played:?}");
        let back = Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap();
        assert!(back.header.rules.gun_handling);
        assert_eq!(back.inputs.iter().filter(|i| i.assist == assist).count(), 60, "the assist is kept with the input");
        // Played back from the file the shots land where they did: the playback's sim applies the rules the file kept
        let mut again = standoff();
        again.gun_handling = false;
        back.header.rules.apply(&mut again);
        let mut replayed = Vec::new();
        for input in &back.inputs {
            replayed.extend(ends(again.tick(&[*input], TICK)));
        }
        assert_eq!(replayed, played);
        // Without the assist in the input (an older file) the same looks go wide
        let mut unassisted = standoff();
        let mut wide = Vec::new();
        for input in &back.inputs {
            wide.extend(ends(unassisted.tick(&[Input { assist: 0, ..*input }], TICK)));
        }
        assert_ne!(wide, played);
    }

    // The gate on what the game does, not only on the header: under a version-103 file's rules two AI
    // teammates walking at each other pass through each other, under 104's each blocks the other
    #[test]
    fn a_version_103_file_plays_with_teammates_passing_through_each_other_and_104_with_them_blocking() {
        let (plain, _) = play();
        let bit_clear = Recording { header: Header { rules: Rules { human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        // 104 with its bit 0 clear plays it off too
        for (version, bytes, blocked) in [("103", as_version(&plain, 103), false), ("104", plain.to_bytes(), true), ("104, bit 0 clear", bit_clear.to_bytes(), false)] {
            let rules = Recording::from_bytes(&bytes).unwrap().header.rules;
            let map = Rc::new(crate::demo::map());
            let world = CollisionWorld::from_map(&map, Params::default());
            let mut sim = Sim::new(map, world, Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
            sim.add_player([600.0, 0.0, -600.0]);
            sim.players[0].own = true;
            for at in [[0.0, 0.0, -100.0], [0.0, 0.0, 100.0]] {
                let s = sim.add_player(at).unwrap();
                sim.players[s].ai_played = true;
            }
            rules.apply(&mut sim);
            // Bodies as in a single-player game
            sim.player_bodies = true;
            let walk = |yaw: f32| Input { forward: true, yaw: crate::sim::quantize(yaw), ..Input::default() };
            let mut least = f32::MAX;
            // Under a second: before either could be stuck
            for _ in 0..(1.0 / TICK) as usize {
                sim.tick(&[Input::default(), walk(0.0), walk(180.0)], TICK);
                let (a, b) = (sim.players[1].player.pos, sim.players[2].player.pos);
                least = least.min((a[0] - b[0]).hypot(a[2] - b[2]));
            }
            assert_eq!(least > 70.0, blocked, "version {version}: nearest {least}");
        }
    }

    #[test]
    fn a_version_5_layout_is_not_written_with_a_rule_that_has_a_flag() {
        let (mut rec, _) = play();
        rec.header.cap_counts_player = true;
        rec.header.difficulty = Difficulty::Medium;
        for (fire, collision, pace) in [(true, false, false), (false, true, false), (true, true, false), (false, false, true)] {
            rec.header.rules = Rules { fire_select: fire, human_collision: collision, terrorist_pace: pace, ..rec.header.rules };
            assert!(rec.try_to_bytes().is_err(), "fire {fire}, collision {collision}, pace {pace}");
        }
        rec.header.rules = Rules { fire_select: false, human_collision: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..rec.header.rules };
        assert_eq!(rec.to_bytes()[7], 5);
    }

    #[test]
    fn the_fire_mode_is_bit_1_of_the_rule_flags_and_a_file_gates_the_selector_on_it() {
        assert!(!Rules::default().fire_select);
        assert!(live_fire_select(&[]) && !live_fire_select(&["hunt_roe".to_string()]));
        assert_eq!(RuleFlags::FIRE_SELECTION, 2);
        assert!(RuleFlags::live(&[]).has(RuleFlags::FIRE_SELECTION) && !RuleFlags::live(&["hunt_roe".to_string()]).has(RuleFlags::FIRE_SELECTION));
        let (plain, _) = play();
        assert!(plain.header.rules.fire_select && plain.header.rules.human_collision);
        let bytes = plain.to_bytes();
        let at = header_len_of(&plain) - 16;
        // Bits 0 and 1 both set round-trip, with the terrorists' pace in bit 2
        assert_eq!((bytes[7], bytes[at..at + 8].to_vec()), (VERSION, (887u64 | 131072).to_le_bytes().to_vec()));
        let back = Recording::from_bytes(&bytes).unwrap().header.rules;
        assert!(back.fire_select && back.human_collision);
        // The fire mode alone is bit 1, the other alone bit 0
        let only = |fire: bool, collision: bool| Recording { header: Header { rules: Rules { fire_select: fire, human_collision: collision, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        for (fire, collision, bits) in [(true, false, 2u64), (false, true, 1), (false, false, 0)] {
            let b = only(fire, collision).to_bytes();
            assert_eq!((b[7], b[at..at + 8].to_vec()), (VERSION, bits.to_le_bytes().to_vec()), "fire {fire}, collision {collision}");
            let rules = Recording::from_bytes(&b).unwrap().header.rules;
            assert_eq!((rules.fire_select, rules.human_collision), (fire, collision));
        }
        // A file at 103 or before has no flags: it plays with the selector off
        for old in [19, 79, 97, 101, 102, 103] {
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.fire_select, "version {old}");
        }
        // The rule without the area floors' rule has no version; and a file lower than 104 with the rule would lose its bit
        let lone = Recording { header: Header { rules: Rules { area_floors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(lone.header.rules.fire_select && !lone.header.rules.storable() && lone.try_to_bytes().is_err());
        assert!(Recording { version: 103, ..plain.clone() }.try_to_bytes().is_err());
        // The game goes by the rule
        let mut sim = Sim::new(Rc::new(crate::demo::map()), CollisionWorld::from_map(&crate::demo::map(), Params::default()), Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        Rules { fire_select: true, ..header().rules }.apply(&mut sim);
        assert!(sim.fire_select);
        Rules { fire_select: false, ..header().rules }.apply(&mut sim);
        assert!(!sim.fire_select);
    }

    // The gate on what the game does: with the rule off a gun starts as it did, with it on the option's mode (safety here) reaches it
    #[test]
    fn a_103_file_and_a_104_file_without_bit_1_play_with_the_selector_off_and_one_with_it_plays_on() {
        let (plain, _) = play();
        let bit_clear = Recording { header: Header { rules: Rules { fire_select: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        for (what, bytes, on) in [("103", as_version(&plain, 103), false), ("104, bit 1 clear", bit_clear.to_bytes(), false), ("104, bit 1 set", plain.to_bytes(), true)] {
            let rules = Recording::from_bytes(&bytes).unwrap().header.rules;
            let mut sim = Sim::new(Rc::new(crate::demo::map()), CollisionWorld::from_map(&crate::demo::map(), Params::default()), Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
            sim.add_player([0.0, 0.0, -350.0]);
            rules.apply(&mut sim);
            assert_eq!(sim.fire_select, on, "{what}");
        }
    }

    #[test]
    fn the_option_itself_is_kept_in_a_file_with_the_rule_and_reaches_the_game() {
        use crate::sim::arms::{StartModes, StartPref};
        let (plain, _) = play();
        let rules = Rules { fire_select: true, start_global: StartPref::Burst, start_modes: StartModes([StartPref::Burst, StartPref::Single, StartPref::Inherit, StartPref::Safety]), ..plain.header.rules };
        let rec = Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert_eq!((back.header.rules.start_global, back.header.rules.start_modes), (rules.start_global, rules.start_modes));
        // A file of before the rule has none, whatever its rows hold
        let old = Recording::from_bytes(&as_version(&plain, 102)).unwrap();
        assert_eq!(old.header.rules.start_global, StartPref::Inherit);
        let mut sim = Sim::new(Rc::new(crate::demo::map()), CollisionWorld::from_map(&crate::demo::map(), Params::default()), Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        rules.apply(&mut sim);
        assert_eq!(sim.start_global, StartPref::Burst);
    }

    #[test]
    fn a_start_mode_of_safety_is_written_as_the_fastest_when_the_rule_is_off_so_older_builds_read_it() {
        use crate::sim::arms::{StartModes, StartPref};
        let (plain, _) = play();
        let rules = Rules { fire_select: false, start_modes: StartModes([StartPref::Safety, StartPref::Single, StartPref::Safety, StartPref::Auto]), ..plain.header.rules };
        let off = Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        let back = Recording::from_bytes(&off.to_bytes()).unwrap();
        assert_eq!(back.header.rules.start_modes, StartModes([StartPref::Inherit, StartPref::Single, StartPref::Inherit, StartPref::Auto]));
        // With the rule on it is kept
        let on = Recording { header: Header { rules: Rules { fire_select: true, ..rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(Recording::from_bytes(&on.to_bytes()).unwrap().header.rules.start_modes, rules.start_modes);
    }

    #[test]
    fn a_start_mode_of_safety_is_kept_in_the_file_and_the_rule_gives_it_to_every_gun() {
        use crate::sim::arms::{StartModes, StartPref};
        let (plain, _) = play();
        let chosen = StartModes([StartPref::Safety, StartPref::Single, StartPref::Burst, StartPref::Auto]);
        let rec = Recording { header: Header { rules: Rules { start_modes: chosen, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert_eq!(back.header.rules.start_modes, chosen);
        // Applied to a game, it reaches the guns issued before it, the operatives' too
        let mut sim = Sim::new(Rc::new(crate::demo::map()), CollisionWorld::from_map(&crate::demo::map(), Params::default()), Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        sim.add_player([0.0, 0.0, -350.0]);
        sim.add_player([50.0, 0.0, -350.0]);
        let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
        let rifle = Rc::new(crate::weapon::parse(text).unwrap());
        for slot in 0..2 {
            sim.arm(slot, &[(rifle.clone(), 2)]);
        }
        Rules { start_modes: chosen, ..header().rules }.apply(&mut sim);
        assert_eq!((sim.players[0].arms.mode(), sim.players[1].arms.mode()), (Some(crate::weapon::Mode::Safety), Some(crate::weapon::Mode::Safety)));
    }


    #[test]
    fn the_area_floors_rule_comes_with_version_103_and_an_older_file_replays_with_the_floors_before() {
        assert!(!Rules::default().area_floors);
        assert!(live_area_floors(&[]) && !live_area_floors(&["hunt_roe".to_string()]));
        assert!(VERSION >= AREA_FLOORS_FROM && AREA_FLOORS_FROM == 103);
        assert_eq!(OLDER.iter().filter(|&&o| o == WALK_SWEEP_FROM).count(), 1, "102 is read, once");
        assert!(area_floors_in(103) && !area_floors_in(102) && !area_floors_in(98));
        // No bit of its own: with the rule off the file is the same but for its version, 102, and lower with the rules before it off
        let (plain, _) = play();
        assert!(plain.header.rules.area_floors);
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], VERSION);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, 102), (Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, walk_sweep: false, ..plain.header.rules }, 101)] {
            let bytes = off(rules).to_bytes();
            assert_eq!(bytes[7], version);
            assert_eq!(bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "version {version}");
        }
        // The rule without the walk sweep's has no version: it is refused
        let lone = off(Rules { walk_sweep: false, ..plain.header.rules });
        assert!(lone.header.rules.area_floors && !lone.header.rules.storable() && lone.try_to_bytes().is_err());
        for old in [19, 79, 97, 101, 102] {
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.area_floors, "version {old}");
            assert_eq!(rec.header.rules.walk_sweep, old >= 102, "version {old}");
            if old >= STAND_INS_FROM {
                assert_eq!(rec.to_bytes()[7], old, "version {old} is written again as itself");
            }
        }
        // The game goes by the rule
        let mut sim = Sim::new(Rc::new(crate::demo::map()), CollisionWorld::from_map(&crate::demo::map(), Params::default()), Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        Rules { area_floors: true, human_collision: true, ..header().rules }.apply(&mut sim);
        assert!(sim.area_floors);
        Rules { area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, walk_sweep: false, ..header().rules }.apply(&mut sim);
        assert!(!sim.area_floors);
    }

    #[test]
    fn the_walk_sweep_rule_comes_with_version_102_and_an_older_file_replays_with_the_sweep_before() {
        assert!(!Rules::default().walk_sweep);
        assert!(live_walk_sweep(&[]) && !live_walk_sweep(&["hunt_roe".to_string()]));
        assert!(VERSION >= WALK_SWEEP_FROM && WALK_SWEEP_FROM == 102);
        assert_eq!(OLDER.iter().filter(|&&o| o == GRENADE_LOCATION_FROM).count(), 1, "101 is read, once");
        assert!(walk_sweep_in(102) && !walk_sweep_in(101) && !walk_sweep_in(98));
        // No bit of its own: with the rule off the file is the same but for its version, 101, and lower with the rules
        // before it off
        let (plain, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        assert!(plain.header.rules.walk_sweep);
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 102);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, 101), (Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, grenade_location: false, ..plain.header.rules }, 100)] {
            let bytes = off(rules).to_bytes();
            assert_eq!(bytes[7], version);
            assert_eq!(bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "version {version}");
        }
        // The rule without the GrenadeLocation rule has no version: it is refused
        let lone = off(Rules { grenade_location: false, ..plain.header.rules });
        assert!(lone.header.rules.walk_sweep && !lone.header.rules.storable() && lone.try_to_bytes().is_err());
        for old in [19, 79, 97, 100, 101] {
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.walk_sweep, "version {old}");
            assert_eq!(rec.header.rules.grenade_location, old >= 101, "version {old}");
            if old >= STAND_INS_FROM {
                assert_eq!(rec.to_bytes()[7], old, "version {old} is written again as itself");
            }
        }
        // The game's sweep goes by the rule
        let mut sim = Sim::new(Rc::new(crate::demo::map()), CollisionWorld::from_map(&crate::demo::map(), Params::default()), Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        sim.sht = Some(crate::sim::sweep::tests::stepped(0.0, 96.0, 0.0, 400.0));
        let (a, b) = ([500.0, 0.0, 200.0], [500.0, 96.0, 800.0]);
        Rules { walk_sweep: true, ..header().rules }.apply(&mut sim);
        assert_eq!(sim.walk_sweep(None, a, b, crate::sim::sweep::RADIUS), Some(crate::sim::sweep::Sweep::Ledge));
        Rules { walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..header().rules }.apply(&mut sim);
        assert_eq!(sim.walk_sweep(None, a, b, crate::sim::sweep::RADIUS), Some(crate::sim::sweep::Sweep::Blocked));
        sim.sht = None;
        assert_eq!(sim.walk_sweep(None, a, b, crate::sim::sweep::RADIUS), None);
    }

    #[test]
    fn the_grenade_location_rule_comes_with_version_101_and_a_version_98_file_replays_with_the_old_throw() {
        assert!(!Rules::default().grenade_location);
        assert!(live_grenade_location(&[]) && !live_grenade_location(&["hunt_roe".to_string()]));
        assert!(VERSION >= GRENADE_LOCATION_FROM && GRENADE_LOCATION_FROM == 101);
        for v in [98, ADVANCE_RETARGET_FROM, RADIO_LINES_FROM] {
            assert_eq!(OLDER.iter().filter(|&&o| o == v).count(), 1, "{v} is read, once");
        }
        assert!(grenade_location_in(101) && !grenade_location_in(100) && !grenade_location_in(98));
        // No bit of its own: with the rule off the file is the same but for its version, 100, and lower with the rules
        // before it off
        let (plain, _) = play();
        // (with the walk sweep's rule of version 102 off, which goes with it: see `Rules::storable`)
        let plain = Recording { header: Header { rules: Rules { walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, sound_layers: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        assert!(plain.header.rules.grenade_location);
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 101);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..plain.header.rules }, 100), (Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, radio_lines: false, ..plain.header.rules }, 99), (Rules { falls_keep_storey: false, men_by_floor: false, mission_plates: false, plate_sets_off: false, mission_sounds: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, radio_lines: false, advance_retarget: false, hunt_holds: false, ..plain.header.rules }, 97)] {
            let bytes = off(rules).to_bytes();
            assert_eq!(bytes[7], version);
            assert_eq!(bytes[8..], drop_flags(&plain, &plain_bytes)[8..]);
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "version {version}");
        }
        // The rule without the radio's lines has no version: it is refused
        let lone = off(Rules { radio_lines: false, ..plain.header.rules });
        assert!(lone.header.rules.grenade_location && !lone.header.rules.storable() && lone.try_to_bytes().is_err());
        for old in [19, 79, 97, 98, 99, 100] {
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.grenade_location, "version {old}");
            assert_eq!(rec.header.rules.radio_lines, old >= 100, "version {old}");
            if old >= STAND_INS_FROM {
                assert_eq!(rec.to_bytes()[7], old, "version {old} is written again as itself");
            }
        }
        // A game where it counts: a terrorist throws from its post with no one near its target. Made under version 98 it
        // waits there and lobs late; under 101 it throws once its power is up. Each replays exactly, whatever the live rules
        let free = Input { observer: Some([0.0, 0.0, -350.0]), ..Input::default() };
        let record = |grenade_location: bool| -> (Recording, Sim, Option<f32>) {
            let mut sim = lobbing();
            let rules = Rules { grenade_location, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, ..header().rules };
            let mut recorder = Recorder::new(Header { rules, ..header() });
            let mut thrown = None;
            for _ in 0..(8.0 / TICK) as usize {
                Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
                sim.tick(&[free], TICK);
                recorder.after_tick(&free, &sim);
                if thrown.is_none() && sim.tally.grenades > 0 {
                    thrown = Some(sim.time);
                }
            }
            (Recording::from_bytes(&recorder.finish(&sim).to_bytes()).unwrap(), sim, thrown)
        };
        let (old, old_sim, old_thrown) = record(false);
        let (new, new_sim, new_thrown) = record(true);
        assert_eq!((old.version, new.version), (100, 101));
        let (old_thrown, new_thrown) = (old_thrown.expect("the old rule threw"), new_thrown.expect("the new rule threw"));
        assert!(new_thrown < old_thrown, "{new_thrown} {old_thrown}");
        // The older file as version 98 wrote it
        let v98 = Recording::from_bytes(&as_version(&Recording { radio: None, ..old.clone() }, 98)).unwrap();
        assert_eq!(v98.version, 98);
        for (rec, made) in [(&v98, &old_sim), (&old, &old_sim), (&new, &new_sim)] {
            for live in [Rules { grenade_location: true, ..header().rules }, Rules::default()] {
                let mut sim = lobbing();
                let mut playback = Playback::new(rec.clone());
                let mut desync = None;
                loop {
                    Rules::for_frame(Some(&playback), None, live).apply(&mut sim);
                    let Some(input) = playback.next_input() else { break };
                    sim.tick(&[input], TICK);
                    desync = desync.or(playback.after_tick(&sim));
                }
                assert_eq!(desync, None, "version {}", rec.version);
                assert_eq!(sim.checksum(), made.checksum(), "version {}", rec.version);
                assert_eq!(sim.tally.grenades, 1, "version {}", rec.version);
            }
        }
    }

    #[test]
    fn a_tape_of_any_version_is_written_again_as_that_version() {
        let (plain, _) = play();
        for old in [42, 62, 79, 85, 91, 92, 93, 94, 95] {
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert_eq!(rec.version, old);
            let again = rec.to_bytes();
            assert_eq!(again[7], old, "version {old}");
            let back = Recording::from_bytes(&again).unwrap();
            // The rules it decoded are the rules it has when read again: nothing turned on by the round trip
            assert_eq!(back.header.rules, rec.header.rules, "version {old}");
            assert_eq!(back.version, old);
        }
        // A version 92 tape is read without the no-surrender rule, and still is
        let rec = Recording::from_bytes(&as_version(&plain, 92)).unwrap();
        assert!(!rec.header.rules.no_surrender && !rec.header.rules.body_rooms);
        let back = Recording::from_bytes(&rec.to_bytes()).unwrap();
        assert!(!back.header.rules.no_surrender && !back.header.rules.body_rooms);
        assert_eq!(back.replay(&mut demo_sim()), Ok(()));
        // One whose layout is not written is refused, not relabelled
        let old = Recording::from_bytes(&as_version(&plain, 30)).unwrap();
        assert!(old.try_to_bytes().is_err());
    }

    #[test]
    fn a_version_93_tape_written_again_is_still_a_version_93_tape() {
        let (plain, _) = play();
        let old = Recording::from_bytes(&as_version(&plain, 93)).unwrap();
        assert!(!old.header.rules.body_rooms);
        let again = old.to_bytes();
        assert_eq!(again[7], 93);
        assert!(!Recording::from_bytes(&again).unwrap().header.rules.body_rooms);
        assert_eq!(Recording::from_bytes(&again).unwrap().header, old.header);
        // One made now is a version 94 tape
        assert_eq!(plain.to_bytes()[7], VERSION);
    }

    #[test]
    fn the_track_loops_rule_comes_with_version_86_and_older_files_are_unchanged() {
        assert!(!Rules::default().track_loops);
        assert!(live_track_loops());
        assert!(VERSION >= TRACK_LOOPS_FROM && TRACK_LOOPS_FROM == 86);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.track_loops);
        let off = Recording { header: Header { rules: Rules { track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        // The oldest versions still read, and every one before 86 plays with the rule off: the
        // track's moves taken once
        for old in [19, 40, 62, 79, 80, 81, 82, 83, 84, 85] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.track_loops, "version {old}");
            let mut sim = demo_sim();
            sim.track_loops = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { track_loops: true, plan_steps: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.track_loops, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.track_loops);
    }

    #[test]
    fn the_floor_stand_safe_rule_comes_with_version_84_and_older_files_are_unchanged() {
        assert!(!Rules::default().floor_stand_safe);
        assert!(live_floor_stand_safe());
        assert!(VERSION >= FLOOR_STAND_SAFE_FROM && FLOOR_STAND_SAFE_FROM == 84);
        let (plain, _) = play();
        let back = Recording::from_bytes(&plain.to_bytes()).unwrap();
        assert!(back.header.rules.floor_stand_safe);
        let off = Recording { header: Header { rules: Rules { floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert_eq!(off.to_bytes(), plain.to_bytes(), "no bit of its own");
        for old in [76, 77, 78, 79, 80, 81, 82, 83] {
            assert!(OLDER.contains(&old), "version {old}");
            let rec = Recording::from_bytes(&as_version(&plain, old)).unwrap();
            assert!(!rec.header.rules.floor_stand_safe, "version {old}");
            let mut sim = demo_sim();
            sim.floor_stand_safe = true;
            Rules::for_frame(Some(&Playback::new(rec.clone())), None, Rules { floor_stand_safe: true, ..Rules::default() }).apply(&mut sim);
            assert!(!sim.floor_stand_safe, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        let mut sim = demo_sim();
        Rules::for_frame(Some(&Playback::new(back)), None, Rules::default()).apply(&mut sim);
        assert!(sim.floor_stand_safe);
    }

    // A listing reads a recording's mission (else its level) from the file's start alone, without the rest
    #[test]
    fn the_mission_reads_from_a_files_start() {
        let bytes = super::tests_bytes_with_mission("data/mission/RM01Med.mdf");
        assert_eq!(peek_mission(&bytes).as_deref(), Some("data/mission/RM01Med.mdf"));
        assert_eq!(peek_mission(&bytes[..bytes.len() - 4]).as_deref(), Some("data/mission/RM01Med.mdf"), "the start is enough");
        let none = Recording { version: VERSION, header: Header { mission: None, ..header() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.try_to_bytes().unwrap();
        assert_eq!(peek_mission(&none).as_deref(), Some("demo"), "no mission: the level");
        assert_eq!(peek_mission(b"not a recording"), None);
    }

    #[test]
    fn a_single_rounds_lesser_opening_is_bit_4_of_the_rule_flags_and_files_without_it_open_the_spread_alike() {
        assert!(!Rules::default().tap_growth);
        assert_eq!(RuleFlags::TAP_GROWTH, 16);
        assert!(live_tap_growth(&[]) && !live_tap_growth(&["hunt_roe".to_string()]));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TAP_GROWTH));
        let (plain, _) = play();
        assert!(plain.header.rules.tap_growth);
        let bytes = plain.to_bytes();
        let at = header_len_of(&plain) - 16;
        let flags = u128::from_le_bytes(bytes[at..at + 16].try_into().unwrap());
        assert_eq!(flags & RuleFlags::TAP_GROWTH, RuleFlags::TAP_GROWTH, "bit 4 is set");
        // The bit clear: the same version, and it plays without the rule
        let off = Recording { header: Header { rules: Rules { tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], VERSION);
        assert_eq!(u128::from_le_bytes(off_bytes[at..at + 16].try_into().unwrap()), flags & !RuleFlags::TAP_GROWTH & !RuleFlags::BULLET_SIGHT);
        assert!(!Recording::from_bytes(&off_bytes).unwrap().header.rules.tap_growth);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.tap_growth);
        // A file before the flags has none
        assert!(!Recording::from_bytes(&as_version(&plain, 103)).unwrap().header.rules.tap_growth);
        // The sim takes it from the rules, and a bit-clear file plays a single round's opening as before
        let map = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&map, Params::default());
        let mut sim = Sim::new(map, world, Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        plain.header.rules.apply(&mut sim);
        assert!(sim.tap_growth);
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::TAP_GROWTH));
        Recording::from_bytes(&off_bytes).unwrap().header.rules.apply(&mut sim);
        assert!(!sim.tap_growth);
        assert!(RuleFlags::of_sim(&sim).bits() & RuleFlags::TAP_GROWTH == 0);
        // Not kept without the chain it follows
        let lone = Recording { header: Header { rules: Rules { area_floors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(!lone.header.rules.storable());
    }

    #[test]
    fn the_sound_layers_are_bit_14_of_the_rule_flags_from_version_106_and_older_files_play_without_them() {
        assert!(!Rules::default().sound_layers);
        assert_eq!(RuleFlags::SOUND_LAYERS, 16384);
        assert!(RuleFlags::live(&[]).has(RuleFlags::SOUND_LAYERS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { sound_layers: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.sound_layers);
        let mut as_105 = bytes.clone();
        as_105 = older_form(&as_105, 105);
        for (what, file) in [("version 105", as_105), ("version 103", as_version(&plain, 103))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.sound_layers, "{what}");
            let mut sim = demo_sim();
            rec.header.rules.apply(&mut sim);
            assert!(!RuleFlags::of_sim(&sim).has(RuleFlags::SOUND_LAYERS), "{what}");
        }
        let mut sim = demo_sim();
        plain.header.rules.apply(&mut sim);
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::SOUND_LAYERS));
    }

    #[test]
    fn a_bots_sight_stopping_where_a_bullet_does_is_bit_5_of_the_rule_flags_from_version_105_and_older_files_play_without_it() {
        assert!(!Rules::default().bullet_sight);
        assert_eq!(RuleFlags::BULLET_SIGHT, 32);
        assert_eq!(BULLET_SIGHT_FROM, 105);
        assert!(live_bullet_sight(&[]) && !live_bullet_sight(&["hunt_roe".to_string()]));
        assert!(RuleFlags::live(&[]).has(RuleFlags::BULLET_SIGHT));
        let (plain, _) = play();
        assert!(plain.header.rules.bullet_sight);
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let at = header_len_of(&plain) - 16;
        let flags = u128::from_le_bytes(bytes[at..at + 16].try_into().unwrap());
        assert_eq!(flags & RuleFlags::BULLET_SIGHT, RuleFlags::BULLET_SIGHT, "bit 5 is set");
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.bullet_sight);
        // The bit clear: the same version, and it plays without the rule
        let off = Recording { header: Header { rules: Rules { bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], VERSION);
        assert_eq!(u128::from_le_bytes(off_bytes[at..at + 16].try_into().unwrap()), flags & !RuleFlags::BULLET_SIGHT);
        assert!(!Recording::from_bytes(&off_bytes).unwrap().header.rules.bullet_sight);
        // The last older version keeps its flags and plays without the rule, even with the bit set; one before the flags has none
        let mut as_104 = bytes.clone();
        as_104 = older_form(&as_104, 104);
        for (old, file) in [(104, as_104), (103, as_version(&plain, 103))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.bullet_sight, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // The sim takes it from the rules, and a bit-clear file plays a bot's sight as before
        let map = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&map, Params::default());
        let mut sim = Sim::new(map, world, Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        plain.header.rules.apply(&mut sim);
        assert!(sim.bullet_sight);
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::BULLET_SIGHT));
        Recording::from_bytes(&off_bytes).unwrap().header.rules.apply(&mut sim);
        assert!(!sim.bullet_sight);
        assert!(RuleFlags::of_sim(&sim).bits() & RuleFlags::BULLET_SIGHT == 0);
        // Not kept without the chain it follows
        let lone = Recording { header: Header { rules: Rules { area_floors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(!lone.header.rules.storable());
    }

    #[test]
    fn an_open_leaf_stopping_no_body_is_bit_6_of_the_rule_flags_from_version_106_and_older_files_play_without_it() {
        assert!(!Rules::default().open_leaves);
        assert_eq!(RuleFlags::OPEN_LEAVES, 64);
        assert_eq!(OPEN_LEAVES_FROM, 106);
        assert!(live_open_leaves(&[]) && !live_open_leaves(&["hunt_roe".to_string()]));
        assert!(RuleFlags::live(&[]).has(RuleFlags::OPEN_LEAVES));
        let (plain, _) = play();
        assert!(plain.header.rules.open_leaves);
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let at = header_len_of(&plain) - 16;
        let flags = u128::from_le_bytes(bytes[at..at + 16].try_into().unwrap());
        assert_eq!(flags & RuleFlags::OPEN_LEAVES, RuleFlags::OPEN_LEAVES, "bit 6 is set");
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.open_leaves);
        // The bit clear: the same version, and it plays without the rule
        let off = Recording { header: Header { rules: Rules { open_leaves: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], VERSION);
        assert_eq!(u128::from_le_bytes(off_bytes[at..at + 16].try_into().unwrap()), flags & !RuleFlags::OPEN_LEAVES);
        assert!(!Recording::from_bytes(&off_bytes).unwrap().header.rules.open_leaves);
        // The last older version keeps its flags and plays without the rule, even with the bit set; one before the flags has none
        let mut as_105 = bytes.clone();
        as_105 = older_form(&as_105, 105);
        for (old, file) in [(105, as_105), (103, as_version(&plain, 103))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.open_leaves, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // The sim takes it from the rules, and a bit-clear file plays with solid leaves as before
        let map = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&map, Params::default());
        let mut sim = Sim::new(map, world, Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        plain.header.rules.apply(&mut sim);
        assert!(sim.open_leaves);
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::OPEN_LEAVES));
        Recording::from_bytes(&off_bytes).unwrap().header.rules.apply(&mut sim);
        assert!(!sim.open_leaves);
        assert!(RuleFlags::of_sim(&sim).bits() & RuleFlags::OPEN_LEAVES == 0);
        // Not kept without the chain it follows
        let lone = Recording { header: Header { rules: Rules { area_floors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(!lone.header.rules.storable());
    }

    #[test]
    fn a_door_swinging_about_its_own_axis_is_bit_8_of_the_rule_flags_from_version_106_and_older_files_play_without_it() {
        assert!(!Rules::default().swing_axis);
        assert_eq!(RuleFlags::SWING_AXIS, 256);
        assert_eq!(OPEN_LEAVES_FROM, 106);
        assert!(live_swing_axis(&[]) && !live_swing_axis(&["hunt_roe".to_string()]));
        assert!(RuleFlags::live(&[]).has(RuleFlags::SWING_AXIS));
        let (plain, _) = play();
        assert!(plain.header.rules.swing_axis);
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let at = header_len_of(&plain) - 16;
        let flags = u128::from_le_bytes(bytes[at..at + 16].try_into().unwrap());
        assert_eq!(flags & RuleFlags::SWING_AXIS, RuleFlags::SWING_AXIS, "bit 8 is set");
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.swing_axis);
        // The bit clear: the same version, and it plays without the rule
        let off = Recording { header: Header { rules: Rules { swing_axis: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], VERSION);
        assert_eq!(u128::from_le_bytes(off_bytes[at..at + 16].try_into().unwrap()), flags & !RuleFlags::SWING_AXIS);
        assert!(!Recording::from_bytes(&off_bytes).unwrap().header.rules.swing_axis);
        // The last older version keeps its flags and plays without the rule, even with the bit set; one before the flags has none
        let mut as_105 = bytes.clone();
        as_105 = older_form(&as_105, 105);
        for (old, file) in [(105, as_105), (103, as_version(&plain, 103))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.swing_axis, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // The sim takes it from the rules, and a bit-clear file plays with every axis up as before
        let map = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&map, Params::default());
        let mut sim = Sim::new(map, world, Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        plain.header.rules.apply(&mut sim);
        assert!(sim.swing_axis());
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::SWING_AXIS));
        Recording::from_bytes(&off_bytes).unwrap().header.rules.apply(&mut sim);
        assert!(!sim.swing_axis());
        assert!(RuleFlags::of_sim(&sim).bits() & RuleFlags::SWING_AXIS == 0);
        // Not kept without the chain it follows
        let lone = Recording { header: Header { rules: Rules { area_floors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(!lone.header.rules.storable());
    }

    #[test]
    fn the_eye_heights_are_bit_13_of_the_rule_flags_from_version_106_and_older_files_play_without_them() {
        assert!(!Rules::default().eye_heights);
        assert_eq!(RuleFlags::EYE_HEIGHTS, 8192);
        assert!(RuleFlags::live(&[]).has(RuleFlags::EYE_HEIGHTS));
        // The demo's games are played without the rule
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { eye_heights: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.eye_heights);
        let at = header_len_of(&plain) - 16;
        let flags = u128::from_le_bytes(bytes[at..at + 16].try_into().unwrap());
        let mut off = bytes.clone();
        off[at..at + 16].copy_from_slice(&(flags & !RuleFlags::EYE_HEIGHTS).to_le_bytes());
        let mut as_105 = bytes.clone();
        as_105 = older_form(&as_105, 105);
        for (what, file) in [("bit clear", off), ("version 105", as_105), ("version 103", as_version(&plain, 103))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.eye_heights, "{what}");
            let mut sim = demo_sim();
            rec.header.rules.apply(&mut sim);
            assert_eq!(sim.world.params().eye(false), 165.0, "{what}");
            assert!(!RuleFlags::of_sim(&sim).has(RuleFlags::EYE_HEIGHTS), "{what}");
        }
        let mut sim = demo_sim();
        plain.header.rules.apply(&mut sim);
        assert_eq!(sim.world.params().eye(false), 150.0);
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::EYE_HEIGHTS));
    }

    /// A recording of now keeps the deaths' rule in its bit; one of version 106, one of 103 and the oldest read replay without
    /// it, and a tape's own bit says it
    #[test]
    fn the_deaths_are_bit_17_of_the_rule_flags_from_version_109_and_older_files_play_without_them() {
        assert!(!Rules::default().rainbow_deaths);
        assert_eq!(RuleFlags::RAINBOW_DEATHS, 131072);
        assert!(RuleFlags::live(&[]).has(RuleFlags::RAINBOW_DEATHS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { rainbow_deaths: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.rainbow_deaths);
        let mut as_106 = bytes.clone();
        as_106 = older_form(&as_106, 106);
        for (what, file) in [("version 106", as_106), ("version 103", as_version(&plain, 103))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.rainbow_deaths, "{what}");
            let mut sim = demo_sim();
            rec.header.rules.apply(&mut sim);
            assert!(!sim.rainbow_deaths && !RuleFlags::of_sim(&sim).has(RuleFlags::RAINBOW_DEATHS), "{what}");
        }
        let mut sim = demo_sim();
        plain.header.rules.apply(&mut sim);
        assert!(sim.rainbow_deaths && RuleFlags::of_sim(&sim).has(RuleFlags::RAINBOW_DEATHS));
    }

    /// A recording of now keeps the object shapes' rule in its bit; ones of versions 106 and 103 and the oldest read replay
    /// by the line to the object's origin, and a tape's own bit says it
    #[test]
    fn the_object_shapes_are_bit_20_of_the_rule_flags_from_version_109_and_older_files_play_without_them() {
        assert!(!Rules::default().object_shapes);
        assert_eq!(RuleFlags::OBJECT_SHAPES, 1 << 20);
        assert!(RuleFlags::live(&[]).has(RuleFlags::OBJECT_SHAPES));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { object_shapes: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.object_shapes);
        let mut as_106 = bytes.clone();
        as_106 = older_form(&as_106, 106);
        // 19: the oldest layout a test can write
        for (what, file) in [("version 106", as_106), ("version 103", as_version(&plain, 103)), ("version 19", as_version(&plain, 19))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.object_shapes, "{what}");
            let mut sim = demo_sim();
            rec.header.rules.apply(&mut sim);
            assert!(!sim.object_shapes && !RuleFlags::of_sim(&sim).has(RuleFlags::OBJECT_SHAPES), "{what}");
        }
        let mut sim = demo_sim();
        plain.header.rules.apply(&mut sim);
        assert!(sim.object_shapes && RuleFlags::of_sim(&sim).has(RuleFlags::OBJECT_SHAPES));
    }

    #[test]
    fn the_reopened_aim_is_bit_15_of_the_rule_flags_from_version_106_and_older_files_play_without_them() {
        assert!(!Rules::default().aim_reopens);
        assert_eq!(RuleFlags::AIM_REOPENS, 32768);
        assert!(RuleFlags::live(&[]).has(RuleFlags::AIM_REOPENS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { aim_reopens: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.aim_reopens);
        let mut as_105 = bytes.clone();
        as_105 = older_form(&as_105, 105);
        for (what, file) in [("version 105", as_105), ("version 103", as_version(&plain, 103))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.aim_reopens, "{what}");
            let mut sim = demo_sim();
            rec.header.rules.apply(&mut sim);
            assert!(!RuleFlags::of_sim(&sim).has(RuleFlags::AIM_REOPENS), "{what}");
        }
        let mut sim = demo_sim();
        plain.header.rules.apply(&mut sim);
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::AIM_REOPENS));
    }

    #[test]
    fn the_shot_through_glass_is_bit_16_of_the_rule_flags_from_version_106_and_older_files_play_without_them() {
        assert!(!Rules::default().shot_through_glass);
        assert_eq!(RuleFlags::SHOT_THROUGH_GLASS, 65536);
        assert!(RuleFlags::live(&[]).has(RuleFlags::SHOT_THROUGH_GLASS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { shot_through_glass: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.shot_through_glass);
        let mut as_105 = bytes.clone();
        as_105 = older_form(&as_105, 105);
        for (what, file) in [("version 105", as_105), ("version 103", as_version(&plain, 103))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.shot_through_glass, "{what}");
            let mut sim = demo_sim();
            rec.header.rules.apply(&mut sim);
            assert!(!RuleFlags::of_sim(&sim).has(RuleFlags::SHOT_THROUGH_GLASS), "{what}");
        }
        let mut sim = demo_sim();
        plain.header.rules.apply(&mut sim);
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::SHOT_THROUGH_GLASS));
    }

    #[test]
    fn the_wall_strips_that_stop_a_walking_man_are_bit_9_of_the_rule_flags_from_version_106_and_older_files_play_without_it() {
        assert!(!Rules::default().wall_strips);
        assert_eq!(RuleFlags::WALL_STRIPS, 512);
        assert_eq!(OPEN_LEAVES_FROM, 106);
        assert!(live_wall_strips(&[]) && !live_wall_strips(&["hunt_roe".to_string()]));
        assert!(RuleFlags::live(&[]).has(RuleFlags::WALL_STRIPS));
        let (plain, _) = play();
        assert!(plain.header.rules.wall_strips);
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let at = header_len_of(&plain) - 16;
        let flags = u128::from_le_bytes(bytes[at..at + 16].try_into().unwrap());
        assert_eq!(flags & RuleFlags::WALL_STRIPS, RuleFlags::WALL_STRIPS, "bit 9 is set");
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.wall_strips);
        // The bit clear: the same version, and it plays without the rule
        let off = Recording { header: Header { rules: Rules { wall_strips: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], VERSION);
        assert_eq!(u128::from_le_bytes(off_bytes[at..at + 16].try_into().unwrap()), flags & !RuleFlags::WALL_STRIPS);
        assert!(!Recording::from_bytes(&off_bytes).unwrap().header.rules.wall_strips);
        // The last older version keeps its flags and plays without the rule, even with the bit set; one before the flags has none
        let mut as_105 = bytes.clone();
        as_105 = older_form(&as_105, 105);
        for (old, file) in [(105, as_105), (103, as_version(&plain, 103))] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.wall_strips, "version {old}");
            assert_eq!(rec.replay(&mut demo_sim()), Ok(()), "version {old}");
        }
        // The sim takes it from the rules, and a bit-clear file plays with the faces as before
        let map = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&map, Params::default());
        let mut sim = Sim::new(map, world, Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        plain.header.rules.apply(&mut sim);
        assert!(sim.wall_strips);
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::WALL_STRIPS));
        Recording::from_bytes(&off_bytes).unwrap().header.rules.apply(&mut sim);
        assert!(!sim.wall_strips);
        assert!(RuleFlags::of_sim(&sim).bits() & RuleFlags::WALL_STRIPS == 0);
        // Not kept without the chain it follows
        let lone = Recording { header: Header { rules: Rules { area_floors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(!lone.header.rules.storable());
    }

    #[test]
    fn terrorists_walking_as_the_original_is_bit_2_of_the_rule_flags_and_files_without_it_keep_the_old_pace() {
        assert!(!Rules::default().terrorist_pace);
        assert_eq!(RuleFlags::TERRORIST_PACE, 4);
        assert!(live_terrorist_pace(&[]));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TERRORIST_PACE));
        let (plain, _) = play();
        assert!(plain.header.rules.terrorist_pace);
        let bytes = plain.to_bytes();
        let at = header_len_of(&plain) - 16;
        let flags = u128::from_le_bytes(bytes[at..at + 16].try_into().unwrap());
        assert_eq!(flags & RuleFlags::TERRORIST_PACE, RuleFlags::TERRORIST_PACE, "bit 2 is set");
        // The bit clear: the same file, and it plays without the rule
        let off = Recording { header: Header { rules: Rules { terrorist_pace: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], VERSION);
        assert_eq!(u128::from_le_bytes(off_bytes[at..at + 16].try_into().unwrap()), flags & !RuleFlags::TERRORIST_PACE);
        let back = Recording::from_bytes(&off_bytes).unwrap();
        assert!(!back.header.rules.terrorist_pace && back.header.rules.human_collision);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.terrorist_pace);
        // A file before the flags has none
        assert!(!Recording::from_bytes(&as_version(&plain, 103)).unwrap().header.rules.terrorist_pace);
        // The sim takes it from the rules
        let map = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&map, Params::default());
        let mut sim = Sim::new(map, world, Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        plain.header.rules.apply(&mut sim);
        assert!(sim.terrorist_pace);
        off.header.rules.apply(&mut sim);
        assert!(!sim.terrorist_pace);
        assert!(RuleFlags::of_sim(&sim).bits() & RuleFlags::TERRORIST_PACE == 0);
    }


    // A game with a rule of the legacy chain off (the hunt's drawn rules) is written as an older version, which has no flags
    // field: the pace rule is off with it, in the live game and in the file, and cannot be kept without the chain
    #[test]
    fn a_game_without_the_legacy_chain_has_no_terrorist_pace_and_is_never_written_without_the_flags_word() {
        let off = ["hunt_roe".to_string()];
        assert!(!live_terrorist_pace(&off) && live_terrorist_pace(&[]));
        assert!(!RuleFlags::live(&off).has(RuleFlags::TERRORIST_PACE));
        let rules = Rules::live(&LiveSettings::default(), false, &off);
        assert!(!rules.terrorist_pace && rules.storable());
        let (plain, _) = play();
        let lone = Recording { header: Header { rules: Rules { area_floors: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        assert!(lone.header.rules.terrorist_pace && !lone.header.rules.storable() && lone.try_to_bytes().is_err());
        // The one a live game with the card off makes is written as the older version and reads back as it was
        let with_card_off = Recording { header: Header { rules: Rules { terrorist_pace: false, tap_growth: false, bullet_sight: false, open_leaves: false, swing_axis: false, wall_strips: false, eye_heights: false, sound_layers: false, aim_reopens: false, shot_through_glass: false, rainbow_deaths: false, object_shapes: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let back = Recording::from_bytes(&with_card_off.try_to_bytes().unwrap()).unwrap();
        assert!(!back.header.rules.terrorist_pace);
    }


    /// A recording of now keeps the rule of the mission vehicles in its bit; ones of version 112 and older
    /// replay with no vehicles
    #[test]
    fn the_vehicles_rule_is_bit_22_of_the_rule_flags_from_version_113_and_older_files_play_without_them() {
        assert!(live_vehicles(&[]) && !live_vehicles(&["vehicles".to_string()]));
        assert!(!live_vehicles(&["hunt_roe".to_string()]), "it follows the area floors' rule");
        assert!(!Rules::default().vehicles);
        assert_eq!(RuleFlags::VEHICLES, 1 << 22);
        assert_eq!(VEHICLES_FROM, 113);
        assert!(RuleFlags::live(&[]).has(RuleFlags::VEHICLES));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { vehicles: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.vehicles);
        let mut as_112 = bytes.clone();
        as_112 = older_form(&as_112, 112);
        let oldest = Recording { version: VERSION, header: Header { cap_counts_player: true, rules: Rules::default(), ..plain.header.clone() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        assert_eq!(oldest[7], 5);
        for (what, file) in [("version 112", as_112), ("version 19", as_version(&plain, 19)), ("version 5", oldest)] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.vehicles, "{what}");
            let mut sim = demo_sim();
            sim.vehicle_rule = true;
            rec.header.rules.apply(&mut sim);
            assert!(!sim.vehicle_rule && !RuleFlags::of_sim(&sim).has(RuleFlags::VEHICLES), "{what}");
        }
        let mut sim = demo_sim();
        plain.header.rules.apply(&mut sim);
        assert!(sim.vehicle_rule && RuleFlags::of_sim(&sim).has(RuleFlags::VEHICLES));
    }

    /// A recording of now keeps the rule of the load in its bit; ones of version 119 and older replay without it
    #[test]
    fn the_load_that_slows_is_bit_31_of_the_rule_flags_from_version_122_and_older_files_play_without_it() {
        assert!(live_load_pace(&[]) && !live_load_pace(&["load_pace".to_string()]));
        assert!(!Rules::default().load_pace);
        assert_eq!((RuleFlags::LOAD_PACE, VERSION, LOAD_PACE_FROM), (1 << 31, 215, 122));
        assert!(RuleFlags::live(&[]).has(RuleFlags::LOAD_PACE));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { load_pace: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.load_pace && RuleFlags::of_sim(&sim).has(RuleFlags::LOAD_PACE));
        let mut as_119 = bytes.clone();
        as_119 = older_form(&as_119, 119);
        for (what, file) in [("version 119", as_119), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.load_pace = true;
            Recording::from_bytes(&file).unwrap().header.rules.apply(&mut sim);
            assert!(!sim.load_pace, "{what}");
        }
    }

    /// A recording of now keeps the rule of the kit's rounds in its bit; one of version 123 and older replays without it
    #[test]
    fn the_chosen_ammunition_is_bit_32_of_the_rule_flags_from_version_124_and_older_files_play_without_it() {
        assert!(live_chosen_ammo(&[]) && !live_chosen_ammo(&["chosen_ammo".to_string()]));
        assert!(!Rules::default().chosen_ammo);
        assert_eq!((RuleFlags::CHOSEN_AMMO, CHOSEN_AMMO_FROM), (1 << 32, 124));
        assert!(RuleFlags::live(&[]).has(RuleFlags::CHOSEN_AMMO));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { chosen_ammo: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.chosen_ammo && RuleFlags::of_sim(&sim).has(RuleFlags::CHOSEN_AMMO));
        let as_123 = marked(&bytes, 123);
        for (what, file) in [("version 123", as_123), ("version 119", older_form(&bytes, 119)), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.chosen_ammo = true;
            Recording::from_bytes(&file).unwrap().header.rules.apply(&mut sim);
            assert!(!sim.chosen_ammo, "{what}");
        }
    }

    /// A recording of now keeps the rule of the start in file in its bit; one of version 124 and older replays without it
    #[test]
    fn the_start_in_file_is_bit_33_of_the_rule_flags_from_version_125_and_older_files_play_without_it() {
        assert!(live_file_starts(&[]) && !live_file_starts(&["file_starts".to_string()]));
        assert!(!Rules::default().file_starts);
        assert_eq!((RuleFlags::FILE_STARTS, FILE_STARTS_FROM), (1 << 33, 125));
        assert!(RuleFlags::live(&[]).has(RuleFlags::FILE_STARTS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { file_starts: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.file_starts && RuleFlags::of_sim(&sim).has(RuleFlags::FILE_STARTS));
        let as_124 = marked(&bytes, 124);
        for (what, file) in [("version 124", as_124), ("version 119", older_form(&bytes, 119)), ("version 19", as_version(&plain, 19))] {
            assert!(!Recording::from_bytes(&file).unwrap().header.rules.file_starts, "{what}");
        }
    }

    /// A recording keeps the setting of the footsteps in bit 36, set when no terrorist hears them; one of version
    /// 127 and older, of whatever form, was recorded with them heard and plays so
    #[test]
    fn unheard_footsteps_are_bit_36_of_the_rule_flags_from_version_128_and_older_files_hear_them() {
        assert_eq!((RuleFlags::FOOTSTEPS_UNHEARD, VERSION, FOOTSTEPS_UNHEARD_FROM), (1 << 36, 215, 128));
        assert!(Rules::default().footsteps_heard, "as every older file");
        let live = |on, off: &[String]| Rules::live(&LiveSettings { footsteps_heard: on, ..LiveSettings::default() }, false, off);
        assert!(!LiveSettings::default().footsteps_heard && !live(false, &[]).footsteps_heard, "stock: not heard");
        assert!(live(true, &[]).footsteps_heard);
        // A file that cannot hold the flags has them heard, and is one that can be written
        let off = ["hunt_roe".to_string()];
        assert!(!live(false, &off).area_floors && live(false, &off).footsteps_heard);
        assert!(!Rules { footsteps_heard: false, ..Rules::default() }.storable());
        let (played, _) = play();
        for heard in [false, true] {
            let rec = Recording { header: Header { rules: Rules { footsteps_heard: heard, ..played.header.rules }, ..played.header.clone() }, ..played.clone() };
            let bytes = rec.to_bytes();
            assert_eq!(bytes[7], VERSION);
            let back = Recording::from_bytes(&bytes).unwrap();
            assert_eq!(back.header.rules.footsteps_heard, heard);
            assert_eq!(RuleFlags::of(&back.header.rules).has(RuleFlags::FOOTSTEPS_UNHEARD), !heard);
            let mut sim = demo_sim();
            sim.footsteps_heard = !heard;
            back.header.rules.apply(&mut sim);
            assert_eq!(sim.footsteps_heard, heard);
            assert_eq!(RuleFlags::of_sim(&sim).has(RuleFlags::FOOTSTEPS_UNHEARD), !heard);
        }
        // Recorded with them heard: the same file under each older version, the oldest among them
        let plain = Recording { header: Header { rules: Rules { footsteps_heard: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        // (127 is the hunt's fire teams' version: such a file has no bit for this rule)
        let (as_127, as_126) = (marked(&bytes, 127), marked(&bytes, 126));
        for (what, file) in [("version 127", as_127), ("version 126", as_126), ("version 119", older_form(&bytes, 119)), ("version 19", as_version(&plain, 19)), ("version 5", { let mut v5 = plain.clone(); (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true); v5.to_bytes() })] {
            assert!(Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules.footsteps_heard, "{what}");
        }
        // A bit no rule has is refused
        // (bit 62, the last free one, is the clearance's now: a file of a version before it holds it in vain)
        assert!(RuleFlags::from_bits(1 << 62).is_ok());
    }

    /// The small rules of the original's AI and voices are bit 37 from version 129, and every older file plays without them
    #[test]
    fn a_tired_man_played_is_kept_in_the_rule_flags_from_the_same_version() {
        let (played, _) = play();
        let base = Rules { area_floors: true, walk_sweep: true, stock_ai_leftovers: true, ..played.header.rules };
        for tired in [false, true] {
            let rec = Recording { header: Header { rules: Rules { tired, ..base }, ..played.header.clone() }, ..played.clone() };
            let bytes = rec.to_bytes();
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules.tired, tired);
        }
        assert!(!Rules { tired: true, ..Rules::default() }.storable(), "only with its rule");
        // The rules of the first frame keep what the man was dealt, under the rule alone
        for (rule, want) in [(true, true), (false, false)] {
            let mut recorder = Recorder::new(Header { rules: Rules { tired: true, ..base }, ..played.header.clone() });
            let live = Rules { tired: false, stock_ai_leftovers: rule, ..base };
            assert_eq!(Rules::for_frame(None, Some(&mut recorder), live).tired, want, "rule {rule}");
        }
    }

    #[test]
    fn the_stock_ai_leftovers_are_bit_37_of_the_rule_flags_from_version_129_and_older_files_play_without_them() {
        assert!(live_stock_ai_leftovers(&[]) && !live_stock_ai_leftovers(&["stock_ai_leftovers".to_string()]));
        assert!(!Rules::default().stock_ai_leftovers);
        assert_eq!((RuleFlags::STOCK_AI_LEFTOVERS, STOCK_AI_LEFTOVERS_FROM, VERSION), (1 << 37, 129, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::STOCK_AI_LEFTOVERS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { stock_ai_leftovers: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.stock_ai_leftovers && RuleFlags::of_sim(&sim).has(RuleFlags::STOCK_AI_LEFTOVERS));
        let (as_128, as_126) = (marked(&bytes, 128), marked(&bytes, 126));
        for (what, file) in [("version 128", as_128), ("version 126", as_126), ("version 19", as_version(&plain, 19)), ("version 5", { let mut v5 = plain.clone(); (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true); v5.to_bytes() })] {
            assert!(!Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules.stock_ai_leftovers, "{what}");
        }
    }

    #[test]
    fn a_hostages_fright_is_bit_38_of_the_rule_flags_from_version_130_and_older_files_play_without_it() {
        assert!(live_hostage_fright(&[]) && !live_hostage_fright(&["hostage_fright".to_string()]));
        assert!(!Rules::default().hostage_fright);
        assert_eq!((RuleFlags::HOSTAGE_FRIGHT, HOSTAGE_FRIGHT_FROM), (1 << 38, 130));
        assert!(RuleFlags::live(&[]).has(RuleFlags::HOSTAGE_FRIGHT));
        assert_eq!(OLDER.iter().filter(|&&v| v == 129).count(), 1, "129 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, hostage_fright: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.hostage_fright && RuleFlags::of_sim(&sim).has(RuleFlags::HOSTAGE_FRIGHT));
        let as_129 = marked(&bytes, 129);
        let oldest = { let mut v5 = plain.clone(); (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true); v5.to_bytes() };
        for (what, file) in [("version 129", as_129), ("version 19", as_version(&plain, 19)), ("version 5", oldest)] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.hostage_fright, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.hostage_fright, "{what}");
        }
    }

    #[test]
    fn a_bullets_stun_is_bit_39_of_the_rule_flags_from_version_131_and_older_files_play_without_it() {
        assert!(live_bullet_stun(&[]) && !live_bullet_stun(&["bullet_stun".to_string()]));
        assert!(!Rules::default().bullet_stun);
        assert_eq!((RuleFlags::BULLET_STUN, BULLET_STUN_FROM, VERSION), (1 << 39, 131, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::BULLET_STUN));
        assert_eq!(OLDER.iter().filter(|&&v| v == 130).count(), 1, "130 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, stun_reaction: true, bullet_stun: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.bullet_stun && RuleFlags::of_sim(&sim).has(RuleFlags::BULLET_STUN));
        let as_130 = marked(&bytes, 130);
        let oldest = { let mut v5 = plain.clone(); (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true); v5.to_bytes() };
        for (what, file) in [("version 130", as_130), ("version 19", as_version(&plain, 19)), ("version 5", oldest)] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.bullet_stun, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.bullet_stun, "{what}");
        }
    }

    #[test]
    fn a_man_seen_by_what_shows_is_bit_45_of_the_rule_flags_from_version_140_with_the_elite_team_only() {
        assert!(live_shown_parts(&[]) && !live_shown_parts(&["shown_parts".to_string()]));
        assert!(!Rules::default().shown_parts);
        assert_eq!((RuleFlags::SHOWN_PARTS, SHOWN_PARTS_FROM), (1 << 45, 140));
        assert_eq!(OLDER.iter().filter(|&&v| v == 132).count(), 1, "132 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, rainbow_ai_elite: true, shown_parts: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.shown_parts && RuleFlags::of_sim(&sim).has(RuleFlags::SHOWN_PARTS));
        let as_132 = marked(&bytes, 132);
        let oldest = { let mut v5 = plain.clone(); (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true); v5.to_bytes() };
        for (what, file) in [("version 132", as_132), ("version 19", as_version(&plain, 19)), ("version 5", oldest)] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.shown_parts, "{what}");
        }
    }

    #[test]
    fn a_hostage_that_backs_out_is_bit_40_of_the_rule_flags_from_version_132_and_older_files_play_without_it() {
        assert!(live_hostage_backs_out(&[]) && !live_hostage_backs_out(&["hostage_backs_out".to_string()]));
        assert!(!Rules::default().hostage_backs_out);
        assert_eq!((RuleFlags::HOSTAGE_BACKS_OUT, HOSTAGE_BACKS_OUT_FROM, VERSION), (1 << 40, 132, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::HOSTAGE_BACKS_OUT));
        assert_eq!(OLDER.iter().filter(|&&v| v == 131).count(), 1, "131 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, hostage_backs_out: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.hostage_backs_out && RuleFlags::of_sim(&sim).has(RuleFlags::HOSTAGE_BACKS_OUT));
        let as_131 = marked(&bytes, 131);
        for (what, file) in [("version 131", as_131), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.hostage_backs_out, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.hostage_backs_out, "{what}");
        }
    }

    #[test]
    fn hostages_and_giving_up_are_bit_43_of_the_rule_flags_from_version_139_and_older_files_play_without_them() {
        let off = ["hostage_surrender".to_string()];
        assert!(live_hostage_surrender(&[]) && !live_hostage_surrender(&off));
        // A game with the rule has terrorists give up; one without it does not
        assert!(!live_no_surrender(&[]) && live_no_surrender(&off));
        assert!(!Rules::default().hostage_surrender);
        assert_eq!((RuleFlags::HOSTAGE_SURRENDER, HOSTAGE_SURRENDER_FROM), (1 << 43, 139));
        assert!(RuleFlags::live(&[]).has(RuleFlags::HOSTAGE_SURRENDER));
        assert_eq!(OLDER.iter().filter(|&&v| v == 178).count(), 1, "178 is read, once");
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, hostage_surrender: true, no_surrender: false, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.hostage_surrender && !sim.no_surrender && RuleFlags::of_sim(&sim).has(RuleFlags::HOSTAGE_SURRENDER));
        // Versions 93 to 138 keep no surrender; older ones the old form
        for (version, no_surrender) in [(138, true), (93, true), (92, false), (19, false)] {
            let file = if version >= 104 {
                marked(&bytes, version)
            } else {
                as_version(&plain, version)
            };
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{version}: {e}")).header.rules;
            assert_eq!((rules.hostage_surrender, rules.no_surrender), (false, no_surrender), "version {version}");
        }
    }

    #[test]
    fn the_idle_life_is_bit_48_of_the_rule_flags_from_version_143_and_files_without_it_play_without_it() {
        assert!(live_idle_life(&[]) && !live_idle_life(&["idle_life".to_string()]));
        assert!(!Rules::default().idle_life);
        assert_eq!((RuleFlags::IDLE_LIFE, IDLE_LIFE_FROM, VERSION), (1 << 48, 143, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::IDLE_LIFE));
        let (played, _) = play();
        let with = |idle_life| {
            let rules = Rules { idle_life, ..played.header.rules };
            Recording { header: Header { rules, ..played.header.clone() }, ..played.clone() }
        };
        let mut sim = demo_sim();
        Recording::from_bytes(&with(true).to_bytes()).unwrap().header.rules.apply(&mut sim);
        assert!(sim.idle_life && RuleFlags::of_sim(&sim).has(RuleFlags::IDLE_LIFE));
        let before = marked(&with(true).to_bytes(), 142);
        // A file of this version written before the rule has no bit for it
        for (what, file) in [("no bit", with(false).to_bytes()), ("version 142", before), ("version 19", as_version(&with(true), 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.idle_life, "{what}");
        }
    }

    #[test]
    fn a_team_sharing_its_targets_is_bit_47_of_the_rule_flags_from_version_142_and_older_files_play_without_it() {
        assert!(live_shared_targets(&[]) && !live_shared_targets(&["shared_targets".to_string()]));
        assert!(!Rules::default().shared_targets);
        assert_eq!((RuleFlags::SHARED_TARGETS, SHARED_TARGETS_FROM, VERSION), (1 << 47, 142, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::SHARED_TARGETS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 139).count(), 1, "139 is read, once");
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, shared_targets: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.shared_targets && RuleFlags::of_sim(&sim).has(RuleFlags::SHARED_TARGETS));
        let as_141 = marked(&bytes, 141);
        for (what, file) in [("version 141", as_141), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.shared_targets, "{what}");
        }
    }

    #[test]
    fn a_hostage_going_back_to_his_team_is_bit_54_of_the_rule_flags_from_version_160_and_older_files_play_without_it() {
        assert!(live_hostage_returns(&[]) && !live_hostage_returns(&["hostage_returns".to_string()]));
        assert!(!Rules::default().hostage_returns);
        assert_eq!((RuleFlags::HOSTAGE_RETURNS, HOSTAGE_RETURNS_FROM), (1 << 54, 160));
        assert!(RuleFlags::live(&[]).has(RuleFlags::HOSTAGE_RETURNS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 157).count(), 1, "157 is read, once");
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, hostage_fright: true, hostage_returns: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.hostage_returns && RuleFlags::of_sim(&sim).has(RuleFlags::HOSTAGE_RETURNS));
        let as_157 = marked(&bytes, 157);
        for (what, file) in [("version 157", as_157), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.hostage_returns, "{what}");
        }
    }

    #[test]
    fn a_teams_pace_is_bit_57_of_the_rule_flags_from_version_161_and_older_files_play_without_it() {
        assert!(live_team_pace(&[]) && !live_team_pace(&["team_pace".to_string()]));
        assert!(!Rules::default().team_pace);
        assert_eq!((RuleFlags::TEAM_PACE, TEAM_PACE_FROM), (1 << 57, 161));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TEAM_PACE));
        assert_eq!(OLDER.iter().filter(|&&v| v == 160).count(), 1, "160 is read, once");
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, team_pace: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.team_pace && RuleFlags::of_sim(&sim).has(RuleFlags::TEAM_PACE));
        let as_160 = marked(&bytes, 160);
        for (what, file) in [("version 160", as_160), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.team_pace, "{what}");
        }
    }

    #[test]
    fn a_held_full_auto_is_bit_51_of_the_rule_flags_from_version_146_and_older_files_play_without_it() {
        assert!(live_held_auto(&[]) && !live_held_auto(&["held_auto".to_string()]));
        assert!(!Rules::default().held_auto);
        assert_eq!((RuleFlags::HELD_AUTO, HELD_AUTO_FROM), (1 << 51, 146));
        assert!(RuleFlags::live(&[]).has(RuleFlags::HELD_AUTO));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, held_auto: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.held_auto && RuleFlags::of_sim(&sim).has(RuleFlags::HELD_AUTO));
        let as_145 = marked(&bytes, 145);
        for (what, file) in [("version 145", as_145), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.held_auto, "{what}");
        }
    }

    #[test]
    fn fighting_on_the_move_is_bit_53_of_the_rule_flags_from_version_148_and_older_files_play_without_it() {
        assert!(live_fight_on_the_move(&[]) && !live_fight_on_the_move(&["fight_on_the_move".to_string()]));
        assert!(!Rules::default().fight_on_the_move);
        assert_eq!((RuleFlags::FIGHT_ON_THE_MOVE, FIGHT_ON_THE_MOVE_FROM), (1 << 53, 148));
        assert!(RuleFlags::live(&[]).has(RuleFlags::FIGHT_ON_THE_MOVE));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, fight_on_the_move: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.fight_on_the_move && RuleFlags::of_sim(&sim).has(RuleFlags::FIGHT_ON_THE_MOVE));
        let as_147 = marked(&bytes, 147);
        for (what, file) in [("version 147", as_147), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.fight_on_the_move, "{what}");
        }
    }

    #[test]
    fn men_kept_out_of_walls_are_bit_62_of_the_rule_flags_from_version_166_and_older_files_play_without_it() {
        assert_eq!((RuleFlags::BODY_CLEARANCE, BODY_CLEARANCE_FROM), (1 << 62, 166));
        let live = |on| Rules::live(&LiveSettings { body_clearance: on, ..LiveSettings::default() }, false, &[]);
        assert!(live(true).body_clearance && !live(false).body_clearance && !Rules::default().body_clearance);
        let (played, _) = play();
        let rules = Rules { body_clearance: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.body_clearance && RuleFlags::of_sim(&sim).has(RuleFlags::BODY_CLEARANCE));
        let as_161 = marked(&bytes, 161);
        for (what, file) in [("version 161", as_161), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.body_clearance = true;
            Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules.apply(&mut sim);
            assert!(!sim.body_clearance, "{what}");
        }
    }

    #[test]
    fn leaves_as_concealment_are_bit_46_of_the_rule_flags_from_version_157_and_older_files_play_without_them() {
        assert_eq!((RuleFlags::LEAF_CONCEALMENT, LEAF_CONCEALMENT_FROM, VERSION), (1 << 46, 157, 215));
        let live = |on| Rules::live(&LiveSettings { leaf_concealment: on, ..LiveSettings::default() }, false, &[]);
        assert!(live(true).leaf_concealment && !live(false).leaf_concealment && !Rules::default().leaf_concealment);
        let (played, _) = play();
        let rules = Rules { leaf_concealment: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.leaf_concealment() && RuleFlags::of_sim(&sim).has(RuleFlags::LEAF_CONCEALMENT));
        let as_155 = marked(&bytes, 155);
        for (what, file) in [("version 155", as_155), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.set_leaf_concealment(true);
            Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules.apply(&mut sim);
            assert!(!sim.leaf_concealment(), "{what}");
        }
    }

    #[test]
    fn a_viewers_ray_is_bit_59_of_the_rule_flags_from_version_164_and_older_files_play_without_it() {
        assert!(live_viewer_ray(&[]) && !live_viewer_ray(&["viewer_ray".to_string()]));
        assert!(!Rules::default().viewer_ray);
        assert_eq!((RuleFlags::VIEWER_RAY, VIEWER_RAY_FROM), (1 << 59, 164));
        assert!(RuleFlags::live(&[]).has(RuleFlags::VIEWER_RAY));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, viewer_ray: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.viewer_ray && RuleFlags::of_sim(&sim).has(RuleFlags::VIEWER_RAY));
        let as_161 = marked(&bytes, 161);
        for (what, file) in [("version 161", as_161), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.viewer_ray, "{what}");
        }
    }

    #[test]
    fn terrorists_crossfire_is_bit_60_of_the_rule_flags_from_version_155_and_older_files_play_without_it() {
        assert!(live_terrorist_crossfire(&[]) && !live_terrorist_crossfire(&["terrorist_crossfire".to_string()]));
        assert!(!Rules::default().terrorist_crossfire);
        assert_eq!((RuleFlags::TERRORIST_CROSSFIRE, TERRORIST_CROSSFIRE_FROM, VERSION), (1 << 60, 155, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TERRORIST_CROSSFIRE));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, terrorist_crossfire: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.terrorist_crossfire && RuleFlags::of_sim(&sim).has(RuleFlags::TERRORIST_CROSSFIRE));
        let as_154 = marked(&bytes, 154);
        for (what, file) in [("version 154", as_154), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.terrorist_crossfire, "{what}");
        }
    }

    #[test]
    fn walking_out_of_a_squeeze_is_bit_42_of_the_rule_flags_from_version_163_and_older_files_play_without_it() {
        assert!(live_squeeze_out(&[]) && !live_squeeze_out(&["squeeze_out".to_string()]));
        assert!(!Rules::default().squeeze_out);
        assert_eq!((RuleFlags::SQUEEZE_OUT, SQUEEZE_OUT_FROM), (1 << 42, 163));
        assert!(RuleFlags::live(&[]).has(RuleFlags::SQUEEZE_OUT));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, wall_strips: true, squeeze_out: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.squeeze_out && RuleFlags::of_sim(&sim).has(RuleFlags::SQUEEZE_OUT));
        let as_161 = marked(&bytes, 161);
        for (what, file) in [("version 161", as_161), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.squeeze_out, "{what}");
        }
    }

    #[test]
    fn a_team_following_its_leader_is_bit_55_of_the_rule_flags_from_version_158_and_older_files_play_without_it() {
        assert!(live_team_follow(&[]) && !live_team_follow(&["team_follow".to_string()]));
        assert!(!Rules::default().team_follow);
        assert_eq!((RuleFlags::TEAM_FOLLOW, TEAM_FOLLOW_FROM), (1 << 55, 158));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TEAM_FOLLOW));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, team_follow: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.team_follow && RuleFlags::of_sim(&sim).has(RuleFlags::TEAM_FOLLOW));
        let as_157 = marked(&bytes, 157);
        for (what, file) in [("version 157", as_157), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.team_follow, "{what}");
        }
    }

    #[test]
    fn a_terrorists_post_is_bit_56_of_the_rule_flags_from_version_159_and_older_files_play_without_it() {
        assert!(live_terrorist_posts(&[]) && !live_terrorist_posts(&["terrorist_posts".to_string()]));
        assert!(!Rules::default().terrorist_posts);
        assert_eq!((RuleFlags::TERRORIST_POSTS, TERRORIST_POSTS_FROM), (1 << 56, 159));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TERRORIST_POSTS));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, terrorist_posts: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.terrorist_posts && RuleFlags::of_sim(&sim).has(RuleFlags::TERRORIST_POSTS));
        let as_158 = marked(&bytes, 158);
        for (what, file) in [("version 158", as_158), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.terrorist_posts, "{what}");
        }
    }

    #[test]
    fn real_frags_are_bit_58_of_the_rule_flags_from_version_162_and_older_files_play_without_them() {
        assert!(live_real_frags(&[]) && !live_real_frags(&["real_frags".to_string()]));
        assert!(!Rules::default().real_frags);
        assert_eq!((RuleFlags::REAL_FRAGS, REAL_FRAGS_FROM, VERSION), (1 << 58, 162, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::REAL_FRAGS));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, real_frags: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.real_frags && RuleFlags::of_sim(&sim).has(RuleFlags::REAL_FRAGS));
        let as_161 = marked(&bytes, 161);
        for (what, file) in [("version 161", as_161), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.real_frags, "{what}");
        }
    }

    #[test]
    fn quiet_rifles_are_bit_61_of_the_rule_flags_from_version_156_and_older_files_play_without_them() {
        assert!(live_quiet_rifles(&[]) && !live_quiet_rifles(&["quiet_rifles".to_string()]));
        assert!(!Rules::default().quiet_rifles);
        assert_eq!((RuleFlags::QUIET_RIFLES, QUIET_RIFLES_FROM, VERSION), (1 << 61, 156, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::QUIET_RIFLES));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, quiet_rifles: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.quiet_rifles && RuleFlags::of_sim(&sim).has(RuleFlags::QUIET_RIFLES));
        let as_155 = marked(&bytes, 155);
        for (what, file) in [("version 155", as_155), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.quiet_rifles, "{what}");
        }
    }

    #[test]
    fn the_spread_by_gait_is_bit_52_of_the_rule_flags_from_version_147_and_older_files_play_without_it() {
        assert!(live_spread_by_gait(&[]) && !live_spread_by_gait(&["spread_by_gait".to_string()]));
        assert!(!Rules::default().spread_by_gait);
        assert_eq!((RuleFlags::SPREAD_BY_GAIT, SPREAD_BY_GAIT_FROM), (1 << 52, 147));
        assert!(RuleFlags::live(&[]).has(RuleFlags::SPREAD_BY_GAIT));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, spread_by_gait: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.spread_by_gait && RuleFlags::of_sim(&sim).has(RuleFlags::SPREAD_BY_GAIT));
        let as_146 = marked(&bytes, 146);
        for (what, file) in [("version 146", as_146), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.spread_by_gait, "{what}");
        }
    }

    #[test]
    fn a_climb_stopped_from_the_front_alone_is_bit_44_of_the_rule_flags_from_version_136_and_older_files_play_without_it() {
        assert!(live_climb_front(&[]) && !live_climb_front(&["climb_front".to_string()]));
        assert!(!Rules::default().climb_front);
        assert_eq!((RuleFlags::CLIMB_FRONT, CLIMB_FRONT_FROM, VERSION), (1 << 44, 136, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::CLIMB_FRONT));
        assert_eq!(OLDER.iter().filter(|&&v| v == 132).count(), 1, "132 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, climb_front: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.climb_front && RuleFlags::of_sim(&sim).has(RuleFlags::CLIMB_FRONT));
        let as_132 = marked(&bytes, 132);
        for (what, file) in [("version 132", as_132), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.climb_front, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.climb_front, "{what}");
        }
    }

    #[test]
    fn double_doors_are_bit_41_of_the_rule_flags_from_version_137_and_older_files_play_without_them() {
        assert!(live_double_doors(&[]) && !live_double_doors(&["double_doors".to_string()]));
        assert!(!live_double_doors(&["hunt_roe".to_string()]), "off with the hunt's rule, as the rules after it");
        assert!(!Rules::default().double_doors);
        assert_eq!((RuleFlags::DOUBLE_DOORS, DOUBLE_DOORS_FROM, VERSION), (1 << 41, 137, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::DOUBLE_DOORS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 178).count(), 1, "178 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { double_doors: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.double_doors && RuleFlags::of_sim(&sim).has(RuleFlags::DOUBLE_DOORS));
        let as_136 = marked(&bytes, 136);
        for (what, file) in [("version 136", as_136), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.double_doors, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.double_doors, "{what}");
        }
    }

    #[test]
    fn falls_that_hurt_are_bit_66_of_the_rule_flags_from_version_179_and_older_files_play_without_them() {
        assert!(live_falls_hurt(&[]) && !live_falls_hurt(&["falls_hurt".to_string()]));
        assert!(!Rules::default().falls_hurt);
        assert_eq!((RuleFlags::FALLS_HURT, FALLS_HURT_FROM, VERSION), (1 << 66, 179, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::FALLS_HURT));
        assert_eq!(OLDER.iter().filter(|&&v| v == 178).count(), 1, "178 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, falls_hurt: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.falls_hurt && RuleFlags::of_sim(&sim).has(RuleFlags::FALLS_HURT));
        let as_178 = marked(&bytes, 178);
        for (what, file) in [("version 178", as_178), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.falls_hurt, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.falls_hurt, "{what}");
        }
    }

    #[test]
    fn the_spread_by_speed_is_bit_71_of_the_rule_flags_from_version_184_and_older_files_play_without_it() {
        assert!(live_bloom_by_speed(&[]) && !live_bloom_by_speed(&["bloom_by_speed".to_string()]));
        assert!(!Rules::default().bloom_by_speed);
        assert_eq!((RuleFlags::BLOOM_BY_SPEED, BLOOM_BY_SPEED_FROM, VERSION), (1 << 71, 184, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::BLOOM_BY_SPEED));
        assert_eq!(OLDER.iter().filter(|&&v| v == 183).count(), 1, "183 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, bloom_by_speed: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.bloom_by_speed && RuleFlags::of_sim(&sim).has(RuleFlags::BLOOM_BY_SPEED));
        for (what, file) in [("version 183", marked(&bytes, 183)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.bloom_by_speed, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.bloom_by_speed, "{what}");
        }
    }

    #[test]
    fn the_rooms_a_round_flies_through_are_bit_70_of_the_rule_flags_from_version_183_and_older_files_play_without_it() {
        assert!(live_round_rooms(&[]) && !live_round_rooms(&["round_rooms".to_string()]));
        assert!(!Rules::default().round_rooms);
        assert_eq!((RuleFlags::ROUND_ROOMS, ROUND_ROOMS_FROM, VERSION), (1 << 70, 183, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::ROUND_ROOMS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 180).count(), 1, "180 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, round_rooms: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.round_rooms && RuleFlags::of_sim(&sim).has(RuleFlags::ROUND_ROOMS));
        for (what, file) in [("version 180", marked(&bytes, 180)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.round_rooms, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.round_rooms, "{what}");
        }
    }

    #[test]
    fn a_missions_verdicts_are_bit_74_of_the_rule_flags_from_version_187_and_older_files_play_without_them() {
        assert!(live_mission_verdicts(&[]) && !live_mission_verdicts(&["mission_verdicts".to_string()]));
        assert!(!Rules::default().mission_verdicts);
        assert_eq!((RuleFlags::MISSION_VERDICTS, MISSION_VERDICTS_FROM, VERSION), (1 << 74, 187, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::MISSION_VERDICTS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 186).count(), 1, "186 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, mission_verdicts: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.mission_verdicts && RuleFlags::of_sim(&sim).has(RuleFlags::MISSION_VERDICTS));
        for (what, file) in [("version 186", marked(&bytes, 186)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.mission_verdicts, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.mission_verdicts, "{what}");
        }
    }

    #[test]
    fn the_hand_on_the_door_is_bit_84_of_the_rule_flags_from_version_197_and_older_files_play_without_it() {
        assert!(live_operating_door(&[]) && !live_operating_door(&["operating_door".to_string()]));
        assert!(!Rules::default().operating_door);
        assert_eq!((RuleFlags::OPERATING_DOOR, OPERATING_DOOR_FROM, VERSION), (1 << 84, 197, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::OPERATING_DOOR));
        assert_eq!(OLDER.iter().filter(|&&v| v == 193).count(), 1, "193 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { operating_door: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.operating_door && RuleFlags::of_sim(&sim).has(RuleFlags::OPERATING_DOOR));
        for (what, file) in [("version 193", marked(&bytes, 193)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.operating_door, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.operating_door, "{what}");
        }
    }

    #[test]
    fn the_lost_enemy_and_the_zones_are_bit_80_from_version_193_and_older_files_play_without_them() {
        assert!(live_lost_enemy_zones(&[]) && !live_lost_enemy_zones(&["lost_enemy_zones".to_string()]));
        assert!(!Rules::default().lost_enemy_zones);
        assert_eq!((RuleFlags::LOST_ENEMY_ZONES, LOST_ENEMY_ZONES_FROM, VERSION), (1 << 80, 193, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::LOST_ENEMY_ZONES));
        assert_eq!(OLDER.iter().filter(|&&v| v == 190).count(), 1, "190 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, fight_on_the_move: true, lost_enemy_zones: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.lost_enemy_zones && RuleFlags::of_sim(&sim).has(RuleFlags::LOST_ENEMY_ZONES));
        // The oldest with a fight on the move, the one before the rule, and one from before the flags
        for (what, file) in [("version 148", marked(&bytes, FIGHT_ON_THE_MOVE_FROM)), ("version 190", marked(&bytes, 190)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.lost_enemy_zones, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.lost_enemy_zones, "{what}");
        }
    }

    #[test]
    fn the_hostages_follow_rules_are_bits_83_and_85_from_version_196_and_older_files_play_without_them() {
        assert!(live_escort_follow(&[]) && !live_escort_follow(&["escort_follow".to_string()]));
        assert!(!Rules::default().escort_follow && !Rules::default().hostages_hold_back);
        assert_eq!((RuleFlags::ESCORT_FOLLOW, RuleFlags::HOSTAGES_HOLD_BACK, ESCORT_FOLLOW_FROM, HOSTAGES_HOLD_BACK_FROM, VERSION), (1 << 83, 1 << 85, 196, 196, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::ESCORT_FOLLOW) && RuleFlags::live(&[]).has(RuleFlags::HOSTAGES_HOLD_BACK));
        assert!(!Rules::live(&LiveSettings { hostages_hold_back: false, ..LiveSettings::default() }, false, &[]).hostages_hold_back);
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { escort_follow: true, hostages_hold_back: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.escort_follow && sim.hostages_hold_back);
        for (what, file) in [("version 195", marked(&bytes, 195)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.escort_follow && !rules.hostages_hold_back, "{what}");
        }
    }

    #[test]
    fn the_throws_motion_is_bit_89_from_version_201_and_older_files_play_without_it() {
        assert!(live_throw_motion(&[]) && !live_throw_motion(&["throw_motion".to_string()]));
        assert!(!Rules::default().throw_motion);
        assert_eq!((RuleFlags::THROW_MOTION, THROW_MOTION_FROM), (1 << 89, 201));
        assert!(VERSION >= THROW_MOTION_FROM);
        assert!(RuleFlags::live(&[]).has(RuleFlags::THROW_MOTION));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { throw_motion: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.throw_motion && RuleFlags::of_sim(&sim).has(RuleFlags::THROW_MOTION));
        for (what, file) in [("version 200", marked(&bytes, 200)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.throw_motion, "{what}");
        }
    }

    #[test]
    fn rounds_through_people_are_bit_91_from_version_203_and_older_files_play_without_it() {
        assert!(live_through_people(&[]) && !live_through_people(&["through_people".to_string()]));
        assert!(!Rules::default().through_people);
        assert_eq!((RuleFlags::THROUGH_PEOPLE, THROUGH_PEOPLE_FROM), (1 << 91, 203));
        assert!(VERSION >= THROUGH_PEOPLE_FROM);
        assert!(RuleFlags::live(&[]).has(RuleFlags::THROUGH_PEOPLE));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { through_people: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.through_people && RuleFlags::of_sim(&sim).has(RuleFlags::THROUGH_PEOPLE));
        for (what, file) in [("version 202", marked(&bytes, 202)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.through_people, "{what}");
        }
    }

    #[test]
    fn a_scope_water_and_a_climb_are_bit_90_from_version_202_and_older_files_play_without_it() {
        assert!(live_pace_rules(&[]) && !live_pace_rules(&["pace_rules".to_string()]));
        assert!(!Rules::default().pace_rules);
        assert_eq!((RuleFlags::PACE_RULES, PACE_RULES_FROM), (1 << 90, 202));
        assert!(VERSION >= PACE_RULES_FROM);
        assert!(RuleFlags::live(&[]).has(RuleFlags::PACE_RULES));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { pace_rules: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.pace_rules && RuleFlags::of_sim(&sim).has(RuleFlags::PACE_RULES));
        for (what, file) in [("version 201", marked(&bytes, 201)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.pace_rules, "{what}");
        }
    }

    #[test]
    fn a_busy_mans_hands_are_bit_92_from_version_204_and_older_files_play_without_it() {
        assert!(live_hands_busy(&[]) && !live_hands_busy(&["hands_busy".to_string()]));
        assert!(!Rules::default().hands_busy);
        assert_eq!((RuleFlags::HANDS_BUSY, HANDS_BUSY_FROM), (1 << 92, 204));
        assert!(VERSION >= HANDS_BUSY_FROM);
        assert!(RuleFlags::live(&[]).has(RuleFlags::HANDS_BUSY));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { hands_busy: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.hands_busy && RuleFlags::of_sim(&sim).has(RuleFlags::HANDS_BUSY));
        for (what, file) in [("version 202", marked(&bytes, 202)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.hands_busy, "{what}");
        }
    }

    #[test]
    fn the_yield_legs_are_bit_94_from_version_206_and_older_files_play_without_them() {
        assert!(live_yield_legs(&[]) && !live_yield_legs(&["yield_legs".to_string()]));
        assert!(!Rules::default().yield_legs);
        assert_eq!((RuleFlags::YIELD_LEGS, YIELD_LEGS_FROM), (1 << 94, 206));
        assert!(VERSION >= YIELD_LEGS_FROM);
        assert!(RuleFlags::live(&[]).has(RuleFlags::YIELD_LEGS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { yield_legs: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.yield_legs && RuleFlags::of_sim(&sim).has(RuleFlags::YIELD_LEGS));
        for (what, file) in [("version 204", marked(&bytes, 204)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.yield_legs, "{what}");
        }
    }

    #[test]
    fn the_gesture_arms_are_bit_99_from_version_215_and_older_files_play_without_them() {
        assert!(live_gesture_arms(&[]) && !live_gesture_arms(&["gesture_arms".to_string()]));
        assert!(!Rules::default().gesture_arms);
        assert_eq!((RuleFlags::GESTURE_ARMS, GESTURE_ARMS_FROM, VERSION), (1 << 99, 215, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::GESTURE_ARMS));
        assert_eq!(OLDER.iter().filter(|&&o| o == RAIL_GAPS_FROM).count(), 1, "214 is read");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { gesture_arms: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.gesture_arms && RuleFlags::of_sim(&sim).has(RuleFlags::GESTURE_ARMS));
        for (what, file) in [("version 214", marked(&bytes, 214)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.gesture_arms, "{what}");
        }
    }

    #[test]
    fn the_rail_gaps_are_bit_98_from_version_214_and_older_files_play_without_them() {
        assert!(live_rail_gaps(&[]) && !live_rail_gaps(&["rail_gaps".to_string()]));
        assert!(!Rules::default().rail_gaps);
        assert_eq!((RuleFlags::RAIL_GAPS, RAIL_GAPS_FROM, VERSION), (1 << 98, 214, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::RAIL_GAPS));
        assert_eq!(OLDER.iter().filter(|&&o| o == PEEK_RULES_FROM).count(), 1, "213 is read");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { rail_gaps: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.world.rail_gaps && RuleFlags::of_sim(&sim).has(RuleFlags::RAIL_GAPS));
        for (what, file) in [("version 213", marked(&bytes, 213)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.rail_gaps, "{what}");
        }
    }

    #[test]
    fn the_peek_rules_are_bit_97_from_version_213_and_older_files_play_without_them() {
        assert!(live_peek_rules(&[]) && !live_peek_rules(&["peek_rules".to_string()]));
        assert!(!Rules::default().peek_rules);
        assert_eq!((RuleFlags::PEEK_RULES, PEEK_RULES_FROM, VERSION), (1 << 97, 213, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::PEEK_RULES));
        assert_eq!(OLDER.iter().filter(|&&o| o == OBJECT_LINKS_FROM).count(), 1, "211 is read");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { peek_rules: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.peek_rules && RuleFlags::of_sim(&sim).has(RuleFlags::PEEK_RULES));
        for (what, file) in [("version 211", marked(&bytes, 211)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.peek_rules, "{what}");
        }
    }

    #[test]
    fn the_object_links_are_bit_93_from_version_211_and_older_files_play_without_them() {
        assert!(live_object_links(&[]) && !live_object_links(&["object_links".to_string()]));
        assert!(!Rules::default().object_links);
        assert_eq!((RuleFlags::OBJECT_LINKS, OBJECT_LINKS_FROM, VERSION), (1 << 93, 211, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::OBJECT_LINKS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { object_links: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.object_links && RuleFlags::of_sim(&sim).has(RuleFlags::OBJECT_LINKS));
        for (what, file) in [("version 209", marked(&bytes, 209)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.object_links, "{what}");
        }
    }

    #[test]
    fn the_objective_objects_are_bit_96_from_version_209_and_older_files_play_without_them() {
        assert!(live_objective_objects(&[]) && !live_objective_objects(&["objective_objects".to_string()]) && !live_objective_objects(&["objects_break".to_string()]));
        assert!(!Rules::default().objective_objects);
        assert_eq!((RuleFlags::OBJECTIVE_OBJECTS, OBJECTIVE_OBJECTS_FROM, VERSION), (1 << 96, 209, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::OBJECTIVE_OBJECTS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { objective_objects: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.objective_objects && RuleFlags::of_sim(&sim).has(RuleFlags::OBJECTIVE_OBJECTS));
        for (what, file) in [("version 206", marked(&bytes, 206)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.objective_objects, "{what}");
        }
    }

    #[test]
    fn the_reload_rules_are_bit_88_from_version_200_and_older_files_play_without_them() {
        assert!(live_reload_rules(&[]) && !live_reload_rules(&["reload_rules".to_string()]));
        assert!(!Rules::default().reload_rules);
        assert_eq!((RuleFlags::RELOAD_RULES, RELOAD_RULES_FROM), (1 << 88, 200));
        assert!(VERSION >= RELOAD_RULES_FROM);
        assert!(RuleFlags::live(&[]).has(RuleFlags::RELOAD_RULES));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { reload_rules: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.reload_rules && RuleFlags::of_sim(&sim).has(RuleFlags::RELOAD_RULES));
        for (what, file) in [("version 199", marked(&bytes, 199)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.reload_rules, "{what}");
        }
    }

    #[test]
    fn the_originals_trigger_is_bit_87_from_version_199_and_older_files_play_without_it() {
        assert!(live_trigger_rules(&[]) && !live_trigger_rules(&["trigger_rules".to_string()]));
        assert!(!Rules::default().trigger_rules);
        assert_eq!((RuleFlags::TRIGGER_RULES, TRIGGER_RULES_FROM), (1 << 87, 199));
        assert!(VERSION >= TRIGGER_RULES_FROM);
        assert!(RuleFlags::live(&[]).has(RuleFlags::TRIGGER_RULES));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { trigger_rules: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.trigger_rules && RuleFlags::of_sim(&sim).has(RuleFlags::TRIGGER_RULES));
        for (what, file) in [("version 198", marked(&bytes, 198)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.trigger_rules, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.trigger_rules, "{what}");
        }
    }

    #[test]
    fn a_mans_own_stats_are_bit_86_from_version_198_and_older_files_play_without_them() {
        assert!(live_own_stats(&[]) && !live_own_stats(&["own_stats".to_string()]));
        assert!(!Rules::default().own_stats);
        assert_eq!((RuleFlags::OWN_STATS, OWN_STATS_FROM), (1 << 86, 198));
        assert!(VERSION >= OWN_STATS_FROM);
        assert!(RuleFlags::live(&[]).has(RuleFlags::OWN_STATS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { own_stats: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.own_stats && RuleFlags::of_sim(&sim).has(RuleFlags::OWN_STATS));
        for (what, file) in [("version 197", marked(&bytes, 197)), ("version 196", marked(&bytes, 196)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.own_stats, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.own_stats, "{what}");
        }
    }

    #[test]
    fn a_follower_of_a_running_man_is_bit_82_from_version_195_and_older_files_play_without_it() {
        assert!(live_followers_run(&[]) && !live_followers_run(&["followers_run".to_string()]));
        assert!(!Rules::default().followers_run);
        assert_eq!((RuleFlags::FOLLOWERS_RUN, FOLLOWERS_RUN_FROM, VERSION), (1 << 82, 195, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::FOLLOWERS_RUN));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { followers_run: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.followers_run && RuleFlags::of_sim(&sim).has(RuleFlags::FOLLOWERS_RUN));
        for (what, file) in [("version 194", marked(&bytes, 194)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.followers_run, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.followers_run, "{what}");
        }
    }

    #[test]
    fn a_terrorists_climbs_are_bit_81_from_version_194_and_older_files_play_without_them() {
        assert!(live_terrorist_climb(&[]) && !live_terrorist_climb(&["terrorist_climb".to_string()]));
        assert!(!Rules::default().terrorist_climb);
        assert_eq!((RuleFlags::TERRORIST_CLIMB, TERRORIST_CLIMB_FROM, VERSION), (1 << 81, 194, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TERRORIST_CLIMB));
        assert_eq!(OLDER.iter().filter(|&&v| v == 193).count(), 1, "193 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, wall_strips: true, terrorist_climb: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.terrorist_climb && RuleFlags::of_sim(&sim).has(RuleFlags::TERRORIST_CLIMB));
        for (what, file) in [("version 193", marked(&bytes, 193)), ("version 190", marked(&bytes, 190)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.terrorist_climb, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.terrorist_climb, "{what}");
        }
    }

    #[test]
    fn a_terrorists_legs_table_is_bit_77_from_version_190_and_older_files_play_without_it() {
        assert!(live_terrorist_legs(&[]) && !live_terrorist_legs(&["terrorist_legs".to_string()]));
        assert!(!Rules::default().terrorist_legs);
        assert_eq!((RuleFlags::TERRORIST_LEGS, TERRORIST_LEGS_FROM, VERSION), (1 << 77, 190, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TERRORIST_LEGS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 189).count(), 1, "189 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, terrorist_pace: true, terrorist_legs: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.terrorist_legs && RuleFlags::of_sim(&sim).has(RuleFlags::TERRORIST_LEGS));
        let rules = Recording::from_bytes(&marked(&bytes, 189)).expect("version 189").header.rules;
        assert!(!rules.terrorist_legs && rules.terrorist_pace, "a file of 189 keeps the terrorists' pace as it was");
    }

    #[test]
    fn a_hostages_strip_ways_are_bit_78_from_version_191_and_older_files_play_without_them() {
        assert!(live_hostage_strip_ways(&[]) && !live_hostage_strip_ways(&["hostage_strip_ways".to_string()]));
        assert!(!Rules::default().hostage_strip_ways);
        assert_eq!((RuleFlags::HOSTAGE_STRIP_WAYS, HOSTAGE_STRIP_WAYS_FROM, VERSION), (1 << 78, 191, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::HOSTAGE_STRIP_WAYS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 189).count(), 1, "189 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, wall_strips: true, hostage_strip_ways: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.hostage_strip_ways && RuleFlags::of_sim(&sim).has(RuleFlags::HOSTAGE_STRIP_WAYS));
        for version in [190, 189] {
            let rules = Recording::from_bytes(&marked(&bytes, version)).expect("an older version").header.rules;
            assert!(!rules.hostage_strip_ways && rules.wall_strips, "a file of {version} keeps the hostages' ways as they were");
        }
    }

    #[test]
    fn what_a_blast_does_to_a_mans_senses_is_bit_79_from_version_192_and_older_files_play_without_it() {
        assert!(live_blast_senses(&[]) && !["blast_senses", "blast_rules", "bullet_stun"].iter().any(|r| live_blast_senses(&[r.to_string()])));
        assert!(!Rules::default().blast_senses);
        assert_eq!((RuleFlags::BLAST_SENSES, BLAST_SENSES_FROM, VERSION), (1 << 79, 192, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::BLAST_SENSES));
        assert_eq!(OLDER.iter().filter(|&&v| v == 189).count(), 1, "189 is read, once");
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, blast_rules: true, bullet_stun: true, blast_senses: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.blast_senses && RuleFlags::of_sim(&sim).has(RuleFlags::BLAST_SENSES));
        let rules = Recording::from_bytes(&marked(&bytes, 189)).expect("version 189").header.rules;
        assert!(!rules.blast_senses && rules.blast_rules, "a file of 189 plays without it");
    }

    #[test]
    fn the_bloom_of_a_sprint_alone_is_bit_76_from_version_189_and_older_files_play_without_it() {
        assert!(live_bloom_on_sprint(&[]) && !live_bloom_on_sprint(&["bloom_on_sprint".to_string()]) && !live_bloom_on_sprint(&["bloom_by_speed".to_string()]));
        assert!(!Rules::default().bloom_on_sprint);
        assert_eq!((RuleFlags::BLOOM_ON_SPRINT, BLOOM_ON_SPRINT_FROM, VERSION), (1 << 76, 189, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::BLOOM_ON_SPRINT));
        assert_eq!(OLDER.iter().filter(|&&v| v == 188).count(), 1, "188 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, bloom_by_speed: true, bloom_on_sprint: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.bloom_on_sprint && RuleFlags::of_sim(&sim).has(RuleFlags::BLOOM_ON_SPRINT));
        let rules = Recording::from_bytes(&marked(&bytes, 188)).expect("version 188").header.rules;
        assert!(!rules.bloom_on_sprint && rules.bloom_by_speed, "a file of 188 keeps the spread by speed as it was");
    }

    #[test]
    fn the_small_sounds_are_bit_75_of_the_rule_flags_from_version_188_and_older_files_play_without_them() {
        assert!(live_small_sounds(&[]) && !live_small_sounds(&["small_sounds".to_string()]));
        assert!(!Rules::default().small_sounds);
        assert_eq!((RuleFlags::SMALL_SOUNDS, SMALL_SOUNDS_FROM, VERSION), (1 << 75, 188, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::SMALL_SOUNDS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 186).count(), 1, "186 is read, once");
        assert_eq!(OLDER.iter().filter(|&&v| v == 187).count(), 1, "and so is 187");
        // One of today's replays with what it was made with, the older ones without the rule
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, small_sounds: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.small_sounds && RuleFlags::of_sim(&sim).has(RuleFlags::SMALL_SOUNDS));
        for (what, file) in [("version 187", marked(&bytes, 187)), ("version 186", marked(&bytes, 186)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.small_sounds, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.small_sounds, "{what}");
        }
    }

    #[test]
    fn the_missions_time_limits_are_bit_73_of_the_rule_flags_from_version_186_and_older_files_play_without_them() {
        assert!(live_timed_goals(&[]) && !live_timed_goals(&["timed_goals".to_string()]));
        assert!(!Rules::default().timed_goals);
        assert_eq!((RuleFlags::TIMED_GOALS, TIMED_GOALS_FROM, VERSION), (1 << 73, 186, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TIMED_GOALS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 183).count(), 1, "183 is read, once");
        assert!(!OLDER.contains(&184) && !OLDER.contains(&185), "other branches' versions");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, timed_goals: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.timed_goals && RuleFlags::of_sim(&sim).has(RuleFlags::TIMED_GOALS));
        for (what, file) in [("version 183", marked(&bytes, 183)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.timed_goals, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.timed_goals, "{what}");
        }
    }

    #[test]
    fn the_last_stock_ai_rules_are_bit_67_of_the_rule_flags_from_version_180_and_older_files_play_without_them() {
        assert!(live_stock_ai_rest(&[]) && !live_stock_ai_rest(&["stock_ai_rest".to_string()]));
        assert!(!Rules::default().stock_ai_rest);
        assert_eq!((RuleFlags::STOCK_AI_REST, STOCK_AI_REST_FROM, VERSION), (1 << 67, 180, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::STOCK_AI_REST));
        assert_eq!(OLDER.iter().filter(|&&v| v == 179).count(), 1, "179 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, stock_ai_rest: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.stock_ai_rest && RuleFlags::of_sim(&sim).has(RuleFlags::STOCK_AI_REST));
        let as_179 = marked(&bytes, 179);
        for (what, file) in [("version 179", as_179), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.stock_ai_rest, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.stock_ai_rest, "{what}");
        }
    }

    #[test]
    fn hidden_hunt_starts_are_bit_69_of_the_rule_flags_from_version_182_and_older_files_play_without_them() {
        assert!(live_hunt_hidden(&[]) && !live_hunt_hidden(&["hunt_hidden".to_string()]));
        assert!(!Rules::default().hunt_hidden);
        assert_eq!((RuleFlags::HUNT_HIDDEN, HUNT_HIDDEN_FROM, VERSION), (1 << 69, 182, 215));
        // It goes with the fire teams, which are the player's setting
        let live = |on, off: &[String]| Rules::live(&LiveSettings { hunt_teams: on, ..LiveSettings::default() }, false, off).hunt_hidden;
        assert_eq!((live(false, &[]), live(true, &[]), live(true, &["hunt_hidden".to_string()])), (false, true, false));
        assert_eq!(OLDER.iter().filter(|&&v| v == 180).count(), 1, "180 is read, once");
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { area_floors: true, walk_sweep: true, hunt_teams: true, hunt_hidden: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.hunt_hidden && RuleFlags::of_sim(&sim).has(RuleFlags::HUNT_HIDDEN));
        let as_180 = marked(&bytes, 180);
        for (what, file) in [("version 180", as_180), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.hunt_hidden, "{what}");
        }
    }

    /// A recording of now keeps the rule of the falling objects in its bit; one of version 125 and older replays without it
    #[test]
    fn falling_objects_are_bit_34_of_the_rule_flags_from_version_126_and_older_files_play_without_them() {
        assert!(live_objects_fall(&[]) && !live_objects_fall(&["objects_fall".to_string()]));
        assert!(!Rules::default().objects_fall);
        assert_eq!((RuleFlags::OBJECTS_FALL, OBJECTS_FALL_FROM), (1 << 34, 126));
        assert!(RuleFlags::live(&[]).has(RuleFlags::OBJECTS_FALL));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { objects_fall: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.objects_fall && RuleFlags::of_sim(&sim).has(RuleFlags::OBJECTS_FALL));
        let as_125 = marked(&bytes, 125);
        for (what, file) in [("version 125", as_125), ("version 119", older_form(&bytes, 119)), ("version 19", as_version(&plain, 19))] {
            assert!(!Recording::from_bytes(&file).unwrap().header.rules.objects_fall, "{what}");
        }
    }

    /// A recording of now keeps the hunt's fire teams in its bit; one of version 126 and older replays with the game's own draw
    #[test]
    fn hunt_fire_teams_are_bit_35_of_the_rule_flags_from_version_127_and_older_files_play_without_them() {
        assert!(live_hunt_teams(&[]) && !live_hunt_teams(&["hunt_teams".to_string()]));
        assert!(!Rules::default().hunt_teams);
        assert_eq!((RuleFlags::HUNT_TEAMS, VERSION, HUNT_TEAMS_FROM), (1 << 35, 215, 127));
        // The setting is the player's: off as it starts, on only where he has it on and the card does not turn it off
        let live = |on, off: &[String]| Rules::live(&LiveSettings { hunt_teams: on, ..LiveSettings::default() }, false, off).hunt_teams;
        assert_eq!((live(false, &[]), live(true, &[]), live(true, &["hunt_teams".to_string()])), (false, true, false));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { hunt_teams: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.hunt_teams && RuleFlags::of_sim(&sim).has(RuleFlags::HUNT_TEAMS));
        let as_126 = marked(&bytes, 126);
        for (what, file) in [("version 126", as_126), ("version 119", older_form(&bytes, 119)), ("version 19", as_version(&plain, 19))] {
            assert!(!Recording::from_bytes(&file).unwrap().header.rules.hunt_teams, "{what}");
        }
    }

    /// From version 123 the header ends in eight bytes of rule flags; a file of 122 has four and reads as it did, and is
    /// written again in four
    #[test]
    fn the_rule_word_is_eight_bytes_from_version_123_and_four_before() {
        assert_eq!(VERSION, 215);
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { load_pace: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let word = RuleFlags::of(&plain.header.rules).bits();
        let end = 8 + Recording { inputs: Vec::new(), checks: Vec::new(), radio: None, ..plain.clone() }.to_bytes().len() - 16;
        assert_eq!(bytes[end - 16..end], word.to_le_bytes());
        // The same file as version 122 wrote it: the word's low four bytes
        let mut old = bytes.clone();
        old.drain(end - 12..end);
        old[7] = 122;
        let back = Recording::from_bytes(&old).unwrap();
        assert_eq!((back.version, RuleFlags::of(&back.header.rules).bits()), (122, word));
        assert!(back.header.rules.load_pace);
        assert_eq!(back.to_bytes(), old);
        // A bit this build does not know is refused, in the low half of the word and in the high
        let mut unknown = bytes.clone();
        unknown[end - 2] = 0x02;
        assert!(Recording::from_bytes(&unknown).unwrap_err().to_string().contains("does not know"));
    }

    /// A recording of now keeps the ladder motions in their bit; ones of 167 and older replay without them
    #[test]
    fn the_ladder_motions_are_bit_49_from_version_169_and_older_files_play_without_them() {
        assert!(live_ladder_motions(&[]) && !live_ladder_motions(&["ladder_motions".to_string()]));
        assert!(!Rules::default().ladder_motions);
        assert_eq!((RuleFlags::LADDER_MOTIONS, LADDER_MOTIONS_FROM), (1 << 49, 169));
        assert!(RuleFlags::live(&[]).has(RuleFlags::LADDER_MOTIONS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { ladder_motions: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.ladder_motions && RuleFlags::of_sim(&sim).has(RuleFlags::LADDER_MOTIONS));
        // As 168 down to 165 and 122 wrote a file: a game without the rule, its ticks' checksums matched on playback
        let (old_game, _) = play();
        assert!(!old_game.header.rules.ladder_motions && !old_game.checks.is_empty());
        for version in [168, 167, 166, 165, 122] {
            let old = marked(&old_game.to_bytes(), version);
            let back = Recording::from_bytes(&old).unwrap();
            if version >= 123 {
                assert!(!RuleFlags::of(&back.header.rules).has(RuleFlags::LADDER_MOTIONS), "version {version}");
            }
            let mut sim = demo_sim();
            back.header.rules.apply(&mut sim);
            assert!(!sim.ladder_motions, "version {version}");
            assert_eq!(back.replay(&mut demo_sim()), Ok(()), "version {version}");
        }
    }

    // A file of 166, 167 or 168 ends its header in one word of rule flags. It keeps the rules of its own time (the men
    // clear of walls from 166, the hand on a door from 167, the floor a blast finds a man by from 168) and climbs as it did
    #[test]
    fn files_of_166_to_168_keep_their_own_rules_and_climb_without_the_ladder_motions() {
        for (version, door, by_floor) in [(166, 0, false), (167, 10, false), (168, 10, true)] {
            let rules = Rules { body_clearance: true, free_doors: door != 0, ladder_motions: false, ..header().rules };
            let rec = Recording { version: VERSION, header: Header { rules, ..header() }, inputs: vec![Input { door, ..Input::default() }], checks: Vec::new(), radio: None };
            let mut bytes = rec.to_bytes();
            let end = header_len_of(&rec);
            bytes.drain(end - 8..end);
            bytes[7] = version;
            let back = Recording::from_bytes(&bytes).unwrap_or_else(|e| panic!("version {version}: {e}"));
            let read = &back.header.rules;
            assert_eq!((read.body_clearance, read.free_doors, back.inputs[0].door, read.men_by_floor, read.ladder_motions), (true, door != 0, door, by_floor, false), "version {version}");
            assert_eq!(back.to_bytes(), bytes, "version {version}");
        }
    }

    #[test]
    fn the_shut_doors_against_frags_are_bit_64_from_version_177_and_older_files_play_without_them() {
        assert!(live_frag_doors(&[]) && !live_frag_doors(&["frag_doors".to_string()]) && !live_frag_doors(&["real_frags".to_string()]));
        assert!(!Rules::default().frag_doors);
        assert_eq!((RuleFlags::FRAG_DOORS, FRAG_DOORS_FROM), (1 << 64, 177));
        assert!(RuleFlags::live(&[]).has(RuleFlags::FRAG_DOORS));
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, real_frags: true, frag_doors: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.frag_doors && RuleFlags::of_sim(&sim).has(RuleFlags::FRAG_DOORS));
        // Versions 176 and 169 have the second word and not this rule; a much older one has no flags
        for (what, file) in [("version 176", marked(&bytes, 176)), ("version 169", marked(&bytes, 169)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.frag_doors, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.frag_doors, "{what}");
        }
    }

    #[test]
    fn the_fragments_of_a_frag_are_bit_68_of_the_rule_flags_from_version_181_and_older_files_play_without_them() {
        assert!(live_frag_fragments(&[]) && !live_frag_fragments(&["frag_fragments".to_string()]) && !live_frag_fragments(&["real_frags".to_string()]));
        assert!(!Rules::default().frag_fragments);
        assert_eq!((RuleFlags::FRAG_FRAGMENTS, FRAG_FRAGMENTS_FROM, VERSION), (1 << 68, 181, 215));
        assert!(RuleFlags::live(&[]).has(RuleFlags::FRAG_FRAGMENTS));
        assert_eq!(OLDER.iter().filter(|&&v| v == 179).count(), 1, "179 is read, once");
        let (played, _) = play();
        let rules = Rules { area_floors: true, walk_sweep: true, real_frags: true, frag_fragments: true, ..played.header.rules };
        let plain = Recording { header: Header { rules, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.frag_fragments && RuleFlags::of_sim(&sim).has(RuleFlags::FRAG_FRAGMENTS));
        // A version 179 file has the second word and not this rule; the oldest with flags of their own has none
        for (what, file) in [("version 179", marked(&bytes, 179)), ("version 19", as_version(&plain, 19))] {
            let rules = Recording::from_bytes(&file).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert!(!rules.frag_fragments, "{what}");
            let mut sim = demo_sim();
            rules.apply(&mut sim);
            assert!(!sim.frag_fragments, "{what}");
        }
    }

    #[test]
    fn a_version_179_recording_of_a_frag_plays_back_as_it_was_made() {
        use crate::sim::frag_doors_tests::made_with;
        let rules = Rules { modern_handling: true, real_frags: true, frag_doors: true, blast_rules: true, area_floors: true, walk_sweep: true, ..header().rules };
        let still = Input { observer: None, ..Input::default() };
        // A frag 8 m before the man with the leaf open: the old table hurts him there and the fragments do not reach
        let game = || {
            let (mut sim, _) = made_with(crate::door::Toughness::Indestructible, "wod", 200.0)?;
            sim.door_states[0].open = 1.0;
            sim.world.set_door_open(0, 1.0);
            sim.god = false;
            let grenade = crate::grenade::Grenade { pos: [0.0, 100.0, -700.0], vel: [0.0; 3], fuse: 0.5, spin: 0.0, at_rest: true };
            let by = crate::sim::Occupant { slot: usize::MAX, joined: 0 };
            sim.thrown.push(crate::sim::Thrown { grenade, owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
            Some(sim)
        };
        let record = |rules: Rules| {
            let mut sim = game()?;
            let mut recorder = Recorder::new(Header { rules, god: false, ..header() });
            for _ in 0..(2.0 / TICK) as usize {
                Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
                sim.tick(&[still], TICK);
                recorder.after_tick(&still, &sim);
            }
            let hurt = sim.players[0].hp;
            Some((recorder.finish(&sim), sim, hurt))
        };
        let Some((made, sim, hurt)) = record(rules) else { return };
        let spared = record(Rules { frag_fragments: true, ..rules }).unwrap().2;
        assert!(hurt < spared, "the rule changes nothing in this game, so the test shows little: {hurt} {spared}");
        let old = Recording::from_bytes(&marked(&made.to_bytes(), 179)).unwrap();
        assert!(!old.header.rules.frag_fragments);
        let mut back = game().unwrap();
        let mut playback = Playback::new(old);
        let mut desync = None;
        while let Some(input) = {
            Rules::for_frame(Some(&playback), None, Rules { frag_fragments: true, ..rules }).apply(&mut back);
            playback.next_input()
        } {
            back.tick(&[input], TICK);
            desync = desync.or(playback.after_tick(&back));
        }
        assert_eq!(desync, None);
        assert_eq!(back.checksum(), sim.checksum());
    }

    #[test]
    fn a_version_176_recording_of_a_frag_beside_a_metal_door_plays_back_as_it_was_made() {
        use crate::sim::frag_doors_tests::made_with;
        let rules = Rules { modern_handling: true, real_frags: true, blast_rules: true, area_floors: true, walk_sweep: true, ..header().rules };
        let still = Input { observer: None, ..Input::default() };
        // A frag lying 3 m before the shut metal leaf, too far to break it, the man behind it
        let game = || {
            let (mut sim, _) = made_with(crate::door::Toughness::Heavy, "met", 200.0)?;
            sim.frag_doors = false;
            sim.god = false;
            let grenade = crate::grenade::Grenade { pos: [0.0, 100.0, -300.0], vel: [0.0; 3], fuse: 0.5, spin: 0.0, at_rest: true };
            let by = crate::sim::Occupant { slot: usize::MAX, joined: 0 };
            sim.thrown.push(crate::sim::Thrown { grenade, owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
            Some(sim)
        };
        let record = |rules: Rules| {
            let mut sim = game()?;
            let mut recorder = Recorder::new(Header { rules, god: false, ..header() });
            for _ in 0..(2.0 / TICK) as usize {
                Rules::for_frame(None, Some(&mut recorder), rules).apply(&mut sim);
                sim.tick(&[still], TICK);
                recorder.after_tick(&still, &sim);
            }
            let hurt = sim.players[0].hp;
            Some((recorder.finish(&sim), sim, hurt))
        };
        let Some((made, sim, hurt)) = record(rules) else { return };
        let shielded = record(Rules { frag_doors: true, ..rules }).unwrap().2;
        assert!(hurt < shielded, "the rule changes nothing in this game, so the test shows little: {hurt} {shielded}");
        let old = Recording::from_bytes(&marked(&made.to_bytes(), 176)).unwrap();
        assert!(!old.header.rules.frag_doors);
        let mut back = game().unwrap();
        let mut playback = Playback::new(old);
        let mut desync = None;
        while let Some(input) = {
            Rules::for_frame(Some(&playback), None, Rules { frag_doors: true, ..rules }).apply(&mut back);
            playback.next_input()
        } {
            back.tick(&[input], TICK);
            desync = desync.or(playback.after_tick(&back));
        }
        assert_eq!(desync, None);
        assert_eq!(back.checksum(), sim.checksum());
    }

    /// A recording of now keeps the motion clock in its bit; ones of 177 and older replay without it
    #[test]
    fn the_motion_clock_is_bit_65_from_version_178_and_older_files_play_without_it() {
        assert!(live_motion_clock(&[]) && !live_motion_clock(&["motion_clock".to_string()]));
        assert!(!Rules::default().motion_clock);
        assert_eq!((RuleFlags::MOTION_CLOCK, VERSION, MOTION_CLOCK_FROM), (1 << 65, 215, 178));
        assert!(RuleFlags::live(&[]).has(RuleFlags::MOTION_CLOCK));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { motion_clock: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.motion_clock && RuleFlags::of_sim(&sim).has(RuleFlags::MOTION_CLOCK));
        for version in [177, 169, 168, 165, 122] {
            let mut old = bytes.clone();
            old.drain(header_len_of(&plain) - (16 - flag_len(version))..header_len_of(&plain));
            old[7] = version;
            let mut sim = demo_sim();
            sim.motion_clock = true;
            Recording::from_bytes(&old).unwrap_or_else(|e| panic!("version {version}: {e}")).header.rules.apply(&mut sim);
            assert!(!sim.motion_clock, "version {version}");
        }
    }

    /// The word itself: a high bit goes round in the form that has room for it, and cannot go into a narrower one
    #[test]
    fn a_high_bit_of_the_rule_word_goes_round_only_in_a_form_that_holds_it() {
        let high: u128 = 1 << 64 | 1 << 49 | 1 << 31 | 1;
        for (bits, bytes) in [(high, 16), (1 << 49 | 1 << 31 | 1, 8), (1 << 31 | 1, 4)] {
            let mut w = Writer(Vec::new());
            RuleFlags::put_word(&mut w, bits, bytes);
            assert_eq!(w.0, bits.to_le_bytes()[..bytes]);
            assert_eq!(RuleFlags::take_word(&mut Reader::new(&w.0), bytes).unwrap(), bits);
        }
        assert!(std::panic::catch_unwind(|| RuleFlags::put_word(&mut Writer(Vec::new()), 1 << 64, 8)).is_err());
        assert!(std::panic::catch_unwind(|| RuleFlags::put_word(&mut Writer(Vec::new()), 1 << 32, 4)).is_err());
        assert!(RuleFlags::from_bits(1 << 127).is_err());
    }

    /// From version 169 the header ends in a second word of rule flags after the first; a file of 168 has the first alone
    #[test]
    fn the_rule_flags_are_two_words_from_version_169_and_one_before() {
        assert_eq!(TWO_WORDS_FROM, 169);
        assert!(OLDER.contains(&165));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { load_pace: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let end = header_len_of(&plain);
        let word = RuleFlags::of(&plain.header.rules).bits();
        assert_eq!(bytes[end - 16..end], word.to_le_bytes());
        for version in [165, 123] {
            let mut old = bytes.clone();
            old.drain(end - 8..end);
            old[7] = version;
            let back = Recording::from_bytes(&old).unwrap();
            assert_eq!((back.version, RuleFlags::of(&back.header.rules).bits()), (version, word));
            assert_eq!(back.to_bytes(), old);
        }
    }

    /// A recording of now keeps the rule of a follower's floors in its bit; ones of version 117 and older replay without it
    #[test]
    fn a_followers_floor_rule_is_bit_29_of_the_rule_flags_from_version_119_and_older_files_play_without_it() {
        assert!(live_follow_floor(&[]) && !live_follow_floor(&["follow_floor".to_string()]));
        assert!(!Rules::default().follow_floor);
        assert_eq!((RuleFlags::FOLLOW_FLOOR, VERSION, FOLLOW_FLOOR_FROM), (1 << 29, 215, 119));
        assert!(RuleFlags::live(&[]).has(RuleFlags::FOLLOW_FLOOR));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { follow_floor: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.follow_floor && RuleFlags::of_sim(&sim).has(RuleFlags::FOLLOW_FLOOR));
        let mut as_117 = bytes.clone();
        as_117 = older_form(&as_117, 117);
        for (what, file) in [("version 117", as_117), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.follow_floor = true;
            Recording::from_bytes(&file).unwrap().header.rules.apply(&mut sim);
            assert!(!sim.follow_floor, "{what}");
        }
    }

    /// A recording of now keeps the rule of the things that break in its bit; ones of version 119 and older replay
    /// without it
    #[test]
    fn things_that_break_are_bit_28_of_the_rule_flags_from_version_120_and_older_files_play_without_them() {
        assert!(live_objects_break(&[]) && !live_objects_break(&["objects_break".to_string()]));
        assert!(!Rules::default().objects_break);
        assert_eq!((RuleFlags::OBJECTS_BREAK, VERSION, OBJECTS_BREAK_FROM), (1 << 28, 215, 120));
        assert!(RuleFlags::live(&[]).has(RuleFlags::OBJECTS_BREAK));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { objects_break: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.objects_break && RuleFlags::of_sim(&sim).has(RuleFlags::OBJECTS_BREAK));
        let (mut as_119, mut as_117) = (bytes.clone(), bytes.clone());
        as_119 = older_form(&as_119, 119);
        as_117 = older_form(&as_117, 117);
        for (what, file) in [("version 119", as_119), ("version 117", as_117), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.objects_break = true;
            Recording::from_bytes(&file).unwrap().header.rules.apply(&mut sim);
            assert!(!sim.objects_break, "{what}");
        }
    }

    /// A recording of now keeps the rule of the level's objects in its bit; ones of version 119 and older replay without it
    #[test]
    fn the_levels_objects_are_bit_30_of_the_rule_flags_from_version_120_and_older_files_play_without_them() {
        assert!(live_map_objects(&[]) && !live_map_objects(&["map_objects".to_string()]));
        assert!(!Rules::default().map_objects);
        assert_eq!(RuleFlags::MAP_OBJECTS, 1 << 30);
        assert!(RuleFlags::live(&[]).has(RuleFlags::MAP_OBJECTS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { map_objects: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.map_objects && RuleFlags::of_sim(&sim).has(RuleFlags::MAP_OBJECTS));
        let (mut as_119, mut as_117) = (bytes.clone(), bytes.clone());
        as_119 = older_form(&as_119, 119);
        as_117 = older_form(&as_117, 117);
        for (what, file) in [("version 119", as_119), ("version 117", as_117), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.set_map_objects(true);
            Recording::from_bytes(&file).unwrap().header.rules.apply(&mut sim);
            assert!(!sim.map_objects, "{what}");
        }
    }

    /// A recording of now keeps the rule of the charges in its bit; ones of version 116 and older replay without it
    #[test]
    fn the_charges_as_the_originals_are_bit_27_of_the_rule_flags_from_version_117_and_older_files_play_without_them() {
        assert!(live_charge_rules(&[]) && !live_charge_rules(&["charge_rules".to_string()]));
        assert!(!Rules::default().charge_rules);
        assert_eq!((RuleFlags::CHARGE_RULES, VERSION, CHARGE_RULES_FROM), (1 << 27, 215, 117));
        assert!(RuleFlags::live(&[]).has(RuleFlags::CHARGE_RULES));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { charge_rules: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.charge_rules && RuleFlags::of_sim(&sim).has(RuleFlags::CHARGE_RULES));
        let mut as_116 = bytes.clone();
        as_116 = older_form(&as_116, 116);
        for (what, file) in [("version 116", as_116), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.charge_rules = true;
            Recording::from_bytes(&file).unwrap().header.rules.apply(&mut sim);
            assert!(!sim.charge_rules, "{what}");
        }
    }

    /// A recording of now keeps the rule of the climb before a far door in its bit; ones of version 115 and older replay
    /// without it
    #[test]
    fn a_climb_before_a_far_door_is_bit_26_of_the_rule_flags_from_version_116_and_older_files_play_without_it() {
        assert!(live_climb_first(&[]) && !live_climb_first(&["climb_first".to_string()]));
        assert!(!Rules::default().climb_first);
        assert_eq!((RuleFlags::CLIMB_FIRST, CLIMB_FIRST_FROM), (1 << 26, 116));
        assert!(RuleFlags::live(&[]).has(RuleFlags::CLIMB_FIRST));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { climb_first: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        let mut sim = demo_sim();
        Recording::from_bytes(&bytes).unwrap().header.rules.apply(&mut sim);
        assert!(sim.climb_first && RuleFlags::of_sim(&sim).has(RuleFlags::CLIMB_FIRST));
        let mut as_115 = bytes.clone();
        as_115 = older_form(&as_115, 115);
        for (what, file) in [("version 115", as_115), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.climb_first = true;
            Recording::from_bytes(&file).unwrap().header.rules.apply(&mut sim);
            assert!(!sim.climb_first, "{what}");
        }
    }

    /// A recording of now keeps the rule of what breaks a vehicle in its bit; ones of version 114 and older replay with
    /// vehicles that only bullets through them harm
    #[test]
    fn what_breaks_a_vehicle_is_bit_25_of_the_rule_flags_from_version_115_and_older_files_play_without_it() {
        assert!(live_vehicle_damage(&[]) && !live_vehicle_damage(&["vehicle_damage".to_string()]));
        assert!(!live_vehicle_damage(&["vehicles".to_string()]), "it follows the vehicles' rule");
        assert!(!Rules::default().vehicle_damage);
        assert_eq!((RuleFlags::VEHICLE_DAMAGE, VEHICLE_DAMAGE_FROM), (1 << 25, 115));
        assert!(RuleFlags::live(&[]).has(RuleFlags::VEHICLE_DAMAGE));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { vehicles: true, vehicle_damage: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let now = Recording::from_bytes(&bytes).unwrap();
        let mut sim = demo_sim();
        now.header.rules.apply(&mut sim);
        assert!(sim.vehicle_damage_rule && RuleFlags::of_sim(&sim).has(RuleFlags::VEHICLE_DAMAGE));
        let mut as_114 = bytes.clone();
        as_114 = older_form(&as_114, 114);
        for (what, file) in [("version 114", as_114), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.vehicle_damage_rule = true;
            Recording::from_bytes(&file).unwrap().header.rules.apply(&mut sim);
            assert!(!sim.vehicle_damage_rule, "{what}");
        }
    }

    /// A recording of now keeps the rule of the link with no floor under it in its bit; ones of version 109 and of the
    /// oldest layouts replay with every crossed link taken
    #[test]
    fn a_hostage_link_floor_rule_is_bit_21_of_the_rule_flags_from_version_110_and_older_files_play_without_it() {
        assert!(!Rules::default().link_floor);
        assert_eq!(RuleFlags::LINK_FLOOR, 1 << 21);
        assert!(RuleFlags::live(&[]).has(RuleFlags::LINK_FLOOR));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { link_floor: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.link_floor);
        let mut as_109 = bytes.clone();
        as_109 = older_form(&as_109, 109);
        let oldest = Recording { version: VERSION, header: Header { cap_counts_player: true, rules: Rules::default(), ..plain.header.clone() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        assert_eq!(oldest[7], 5);
        // 19: the oldest layout with today's header a test can write
        for (what, file) in [("version 109", as_109), ("version 19", as_version(&plain, 19)), ("version 5", oldest)] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.link_floor, "{what}");
            let mut sim = demo_sim();
            sim.link_floor = true;
            rec.header.rules.apply(&mut sim);
            assert!(!sim.link_floor && !RuleFlags::of_sim(&sim).has(RuleFlags::LINK_FLOOR), "{what}");
        }
        let mut sim = demo_sim();
        plain.header.rules.apply(&mut sim);
        assert!(sim.link_floor && RuleFlags::of_sim(&sim).has(RuleFlags::LINK_FLOOR));
    }

    /// A recording made with UNLIMITED PRACTICE on keeps it in its bit; ones of version 112 and of the oldest layouts replay
    /// without it, and so do ones of version 113
    #[test]
    fn play_going_on_after_the_end_is_bit_24_of_the_rule_flags_from_version_114_and_older_files_stop_at_the_end() {
        assert_eq!((RuleFlags::PLAY_ON, PLAY_ON_FROM), (1 << 24, 114));
        let live = |on| Rules::live(&LiveSettings { unlimited_practice: on, ..LiveSettings::default() }, false, &[]);
        assert!(live(true).play_on && !live(false).play_on && !Rules::default().play_on);
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { play_on: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        let now = Recording::from_bytes(&bytes).unwrap();
        let mut sim = demo_sim();
        now.header.rules.apply(&mut sim);
        assert!(sim.play_on && RuleFlags::of_sim(&sim).has(RuleFlags::PLAY_ON));
        let mut as_112 = bytes.clone();
        as_112 = older_form(&as_112, 112);
        let mut as_113 = bytes.clone();
        as_113 = older_form(&as_113, 113);
        for (what, file) in [("version 113", as_113), ("version 112", as_112), ("version 19", as_version(&plain, 19))] {
            let mut sim = demo_sim();
            sim.play_on = true;
            Recording::from_bytes(&file).unwrap().header.rules.apply(&mut sim);
            assert!(!sim.play_on, "{what}");
        }
    }

    /// A recording of now keeps the rule of the hostages' ladders in its bit; ones of version 110 and of the oldest layouts
    /// replay without it. No build wrote version 111
    #[test]
    fn a_hostage_ladder_rule_is_bit_23_of_the_rule_flags_from_version_112_and_older_files_play_without_it() {
        assert!(!Rules::default().hostage_ladders);
        assert_eq!(RuleFlags::HOSTAGE_LADDERS, 1 << 23);
        assert_eq!(HOSTAGE_LADDERS_FROM, 112);
        assert!(RuleFlags::live(&[]).has(RuleFlags::HOSTAGE_LADDERS));
        let (played, _) = play();
        let plain = Recording { header: Header { rules: Rules { hostage_ladders: true, wall_strips: true, ..played.header.rules }, ..played.header.clone() }, ..played };
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], VERSION);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.hostage_ladders);
        let mut as_111 = bytes.clone();
        as_111 = older_form(&as_111, 111);
        assert!(Recording::from_bytes(&as_111).is_err());
        let mut as_110 = bytes.clone();
        as_110 = older_form(&as_110, 110);
        let oldest = Recording { version: VERSION, header: Header { cap_counts_player: true, rules: Rules::default(), ..plain.header.clone() }, inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes();
        assert_eq!(oldest[7], 5);
        for (what, file) in [("version 110", as_110), ("version 19", as_version(&plain, 19)), ("version 5", oldest)] {
            let rec = Recording::from_bytes(&file).unwrap();
            assert!(!rec.header.rules.hostage_ladders, "{what}");
            let mut sim = demo_sim();
            sim.hostage_ladders = true;
            rec.header.rules.apply(&mut sim);
            assert!(!sim.hostage_ladders && !RuleFlags::of_sim(&sim).has(RuleFlags::HOSTAGE_LADDERS), "{what}");
        }
        let mut sim = demo_sim();
        plain.header.rules.apply(&mut sim);
        assert!(sim.hostage_ladders && RuleFlags::of_sim(&sim).has(RuleFlags::HOSTAGE_LADDERS));
    }
}

#[cfg(test)]
mod door_destroyed_rule {
    use super::*;
    use super::tests::older_form;

    #[test]
    fn doors_taking_damage_is_bit_7_of_the_rule_flags_from_version_107_and_older_files_play_without_it() {
        assert!(!Rules::default().door_destroyed);
        assert_eq!(RuleFlags::DOOR_DESTROYED, 128);
        assert_eq!(DOOR_DESTROYED_FROM, 107);
        assert!(live_door_destroyed(&[]) && !live_door_destroyed(&["hunt_roe".to_string()]));
        let on = Rules::live(&LiveSettings::default(), false, &[]);
        assert!(on.door_destroyed && RuleFlags::live(&[]).has(RuleFlags::DOOR_DESTROYED));
        let header = |rules| Recording { version: VERSION, header: Header { rules, ..tests::header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        for detail in [0u8, 1, 2] {
            let rec = header(Rules { debris_detail: detail, ..on });
            let back = Recording::from_bytes(&rec.to_bytes()).unwrap().header.rules;
            assert!(back.door_destroyed);
            assert_eq!(back.debris_detail, detail);
        }
        let bytes = header(on).to_bytes();
        let flags = RuleFlags::of(&on);
        assert!(flags.has(RuleFlags::DOOR_DESTROYED) && RuleFlags::from_bits(flags.bits()).is_ok());
        let off = header(Rules { door_destroyed: false, blast_rules: false, blast_senses: false, launched_rounds: false, ..on });
        assert!(!Recording::from_bytes(&off.to_bytes()).unwrap().header.rules.door_destroyed);
        // The last older version keeps its flags and plays without the rule, even with the bit set
        let mut as_106 = bytes.clone();
        as_106 = older_form(&as_106, 106);
        assert!(!Recording::from_bytes(&as_106).unwrap().header.rules.door_destroyed);
        // Not kept without the chain it follows
        assert!(!Rules { area_floors: false, ..on }.storable());
    }

    #[test]
    fn the_sim_takes_the_doors_rule_and_the_piece_count_from_the_rules() {
        let level = std::rc::Rc::new(crate::demo::map());
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let mut sim = crate::sim::Sim::new(level, world, crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        let on = Rules::live(&LiveSettings { detail_level: 2, ..LiveSettings::default() }, false, &[]);
        on.apply(&mut sim);
        assert!(sim.door_destroyed && sim.debris_count == 5);
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::DOOR_DESTROYED | RuleFlags::DEBRIS_HIGH));
        Rules { door_destroyed: false, blast_rules: false, blast_senses: false, launched_rounds: false, ..on }.apply(&mut sim);
        assert!(!sim.door_destroyed && RuleFlags::of_sim(&sim).bits() & RuleFlags::DOOR_DESTROYED == 0);
    }
}

#[cfg(test)]
mod blast_rules_rule {
    use super::*;
    use super::tests::older_form;

    #[test]
    fn blasts_and_throws_are_bit_12_of_the_rule_flags_from_version_108_and_older_files_play_without_them() {
        assert!(!Rules::default().blast_rules);
        assert_eq!(RuleFlags::BLAST_RULES, 4096);
        assert_eq!(BLAST_RULES_FROM, 108);
        assert!(live_blast_rules(&[]) && !live_blast_rules(&["hunt_roe".to_string()]));
        let on = Rules::live(&LiveSettings::default(), false, &[]);
        assert!(on.blast_rules && RuleFlags::live(&[]).has(RuleFlags::BLAST_RULES));
        let header = |rules| Recording { version: VERSION, header: Header { rules, ..tests::header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let bytes = header(on).to_bytes();
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.blast_rules);
        let off = header(Rules { blast_rules: false, blast_senses: false, launched_rounds: false, ..on });
        assert!(!Recording::from_bytes(&off.to_bytes()).unwrap().header.rules.blast_rules);
        // Older versions keep their flags and play without the rule, even with the bit set
        for old in [104u8, 107] {
            let mut as_old = bytes.clone();
            as_old = older_form(&as_old, old);
            assert!(!Recording::from_bytes(&as_old).unwrap().header.rules.blast_rules, "version {old}");
        }
        assert!(!Rules { area_floors: false, ..on }.storable());
    }
    #[test]
    fn a_launchers_rounds_are_bit_18_and_doors_that_stop_blasts_bit_19_from_version_108() {
        assert_eq!((RuleFlags::LAUNCHED_ROUNDS, RuleFlags::DOORS_STOP_BLASTS), (262_144, 524_288));
        assert!(!Rules::default().launched_rounds && !Rules::default().doors_stop_blasts);
        let on = Rules::live(&LiveSettings { doors_stop_blasts: true, ..LiveSettings::default() }, false, &[]);
        assert!(on.launched_rounds && on.doors_stop_blasts);
        assert!(!Rules::live(&LiveSettings::default(), false, &[]).doors_stop_blasts, "off until it is set");
        assert!(RuleFlags::live(&[]).has(RuleFlags::LAUNCHED_ROUNDS) && !RuleFlags::live(&["hunt_roe".to_string()]).has(RuleFlags::LAUNCHED_ROUNDS));
        let header = |rules| Recording { version: VERSION, header: Header { rules, ..tests::header() }, inputs: Vec::new(), checks: Vec::new(), radio: None };
        let read = |bytes: &[u8]| {
            let r = Recording::from_bytes(bytes).unwrap().header.rules;
            (r.launched_rounds, r.doors_stop_blasts)
        };
        assert_eq!(read(&header(on).to_bytes()), (true, true));
        assert_eq!(read(&header(Rules { launched_rounds: false, ..on }).to_bytes()), (false, true));
        assert_eq!(read(&header(Rules { doors_stop_blasts: false, ..on }).to_bytes()), (true, false));
        for old in [104u8, 107] {
            let mut bytes = header(on).to_bytes();
            bytes = older_form(&bytes, old);
            assert_eq!(read(&bytes), (false, false), "version {old}");
        }
        assert!(!Rules { blast_rules: false, ..on }.storable());
        let level = std::rc::Rc::new(crate::demo::map());
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let mut sim = crate::sim::Sim::new(level, world, crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, None, vec![]);
        on.apply(&mut sim);
        assert!(sim.launched_rounds && sim.doors_stop_blasts);
        assert_eq!(RuleFlags::of_sim(&sim).bits() & (3 << 18), 3 << 18);
        Rules { launched_rounds: false, doors_stop_blasts: false, ..on }.apply(&mut sim);
        assert_eq!(RuleFlags::of_sim(&sim).bits() & (3 << 18), 0);
    }
}

#[cfg(test)]
mod elite_balance_tests {
    use super::*;
    use crate::sim::brain::balance::{Balance, row};

    fn demo() -> crate::sim::Sim {
        let level = std::rc::Rc::new(crate::demo::map());
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 1, culling: true };
        crate::sim::Sim::new(level, world, config, None, Vec::new())
    }

    fn elite() -> Rules {
        Rules { rainbow_ai_elite: true, ..Rules::live(&LiveSettings::default(), false, &[]) }
    }

    fn file(rules: Rules) -> Recording {
        let header = Header { rules: Rules::default(), ..super::tests::header() };
        Recording { version: VERSION, header: Header { rules, ..header }, inputs: Vec::new(), checks: Vec::new(), radio: None }
    }

    #[test]
    fn a_game_has_the_difficultys_row_only_as_the_setting_says_under_the_elite_team() {
        for d in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
            assert_eq!(elite().with_elite_balance("all", d, &[]).elite_balance, Some(row(d)));
            assert_eq!(elite().with_elite_balance("off", d, &[]).elite_balance, None);
            let recruit = (d == Difficulty::Easy).then(|| row(d));
            assert_eq!(elite().with_elite_balance("recruit", d, &[]).elite_balance, recruit, "Recruit only: {d:?}");
            let original = Rules { rainbow_ai_elite: false, ..elite() };
            for setting in crate::sim::brain::balance::SETTINGS {
                assert_eq!(original.with_elite_balance(setting, d, &[]).elite_balance, None, "the original AI");
            }
            assert_eq!(elite().with_elite_balance("all", d, &["elite_balance".to_string()]).elite_balance, None, "a card turns it off");
        }
        assert_eq!(Rules::live(&LiveSettings::default(), true, &[]).elite_balance, None);
    }

    #[test]
    fn a_recording_keeps_the_rows_numbers_in_bit_50_from_version_145_and_older_files_play_without_them() {
        assert_eq!((RuleFlags::ELITE_BALANCE, ELITE_BALANCE_FROM, VERSION), (1 << 50, 145, 215));
        assert!(!RuleFlags::live(&[]).has(RuleFlags::ELITE_BALANCE), "a setting, not a rule of every game");
        // Numbers no row has: the file's are kept, whatever the table says by then
        let numbers = Balance { notice: 0.7, reaction: 0.2, spread: 1.4, near: 900.0, settle: 0.8 };
        let plain = file(Rules { elite_balance: Some(numbers), ..elite() });
        let bytes = plain.to_bytes();
        let back = Recording::from_bytes(&bytes).unwrap();
        assert_eq!(back.header.rules.elite_balance, Some(numbers));
        assert_eq!(back.to_bytes(), bytes);
        let mut sim = demo();
        back.header.rules.apply(&mut sim);
        assert_eq!(sim.elite_balance, Some(numbers));
        assert!(RuleFlags::of_sim(&sim).has(RuleFlags::ELITE_BALANCE));

        let off = file(elite());
        for (what, bytes) in [("version 142", { super::tests::marked(&off.to_bytes(), 142) }), ("version 19", super::tests::as_version(&file(Rules::default()), 19)), ("version 5", {
            let mut v5 = off.clone();
            (v5.header.difficulty, v5.header.rules, v5.header.cap_counts_player) = (Difficulty::Medium, Rules::default(), true);
            v5.to_bytes()
        })] {
            let rules = Recording::from_bytes(&bytes).unwrap_or_else(|e| panic!("{what}: {e}")).header.rules;
            assert_eq!(rules.elite_balance, None, "{what}");
        }
    }

    #[test]
    fn a_row_out_of_range_is_refused_from_either_file() {
        use crate::net::record::{ServerRecorder, ServerRecording};
        let good = row(Difficulty::Easy);
        let bad = [Balance { settle: 0.0, ..good }, Balance { settle: 60.0, ..good }, Balance { spread: 0.0, ..good }, Balance { spread: 0.5, ..good },
            Balance { spread: 100.0, ..good }, Balance { notice: 1e20, ..good }, Balance { reaction: 60.0, ..good }, Balance { notice: -1.0, ..good },
            Balance { near: 1e20, ..good }, Balance { reaction: f32::NAN, ..good }];
        let tape = |balance| {
            let setup = crate::net::proto::Setup { elite_balance: Some(balance), ..crate::net::lab::demo_setup() };
            let sim = crate::net::setup::build_sim(&setup).unwrap();
            ServerRecorder::new("test", setup, Vec::new(), RuleFlags::of_sim(&sim)).recording(&sim).to_bytes()
        };
        let solo = |balance| file(Rules { elite_balance: Some(balance), ..elite() }).to_bytes();
        assert!(Recording::from_bytes(&solo(good)).is_ok() && ServerRecording::from_bytes(&tape(good)).is_ok());
        for balance in bad {
            assert!(Recording::from_bytes(&solo(balance)).is_err(), "{balance:?}");
            assert!(ServerRecording::from_bytes(&tape(balance)).is_err(), "{balance:?}");
        }
    }

    #[test]
    fn only_a_game_with_the_elite_team_can_keep_the_rule() {
        let rules = Rules { elite_balance: Some(row(Difficulty::Easy)), ..elite() };
        assert!(rules.storable());
        assert!(!Rules { rainbow_ai_elite: false, ..rules }.storable());
    }
}
