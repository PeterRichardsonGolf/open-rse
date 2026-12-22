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
pub const VERSION: u8 = 106;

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
/// a mod's lists of sounds, bullets and blasts added to the game's, 106).
/// No build wrote 9.
const OLDER: [u8; 98] = [5, 7, 8, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, ADOORS_OPEN_FROM, GLASS_BOUNCE_FROM, THROWN_ONE_ROOM_FROM, PANE_BULLETS_FROM, PANE_BLASTS_FROM, DOOR_GLASS_FROM, EYE_ROOMS_FROM, LOCKED_DOORS_FROM, SHOT_ONE_ROOM_RESERVED, MISSION_OBJECTS_FROM, WEAPON_ZOOMS_FROM, SHOT_ONE_ROOM_FROM, ZOOM_STEPS_FROM, AUTO_DOORS_FROM, FLOOR_BOUND_FROM, HOSTAGE_LEAF_WAIT_FROM, 79, 80, 81, 82, 83, FLOOR_STAND_SAFE_FROM, HOSTAGE_FOLLOW_FROM, 86, 87, 88, 89, 91, TEAM_ZONES_FROM, NO_SURRENDER_FROM, BODY_ROOMS_FROM, CLOSED_HEAD_AIM_FROM, HUNT_ROE_FROM, HOSTAGE_ENEMY_FROM, HUNT_HOLDS_FROM, ADVANCE_RETARGET_FROM, RADIO_LINES_FROM, GRENADE_LOCATION_FROM, WALK_SWEEP_FROM, AREA_FLOORS_FROM, 104, BULLET_SIGHT_FROM];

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
/// always, for a recording has it by its version alone
pub fn live_no_surrender() -> bool {
    true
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

/// The first version whose files may hold the sight rule's bit (`RuleFlags::BULLET_SIGHT`)
pub const BULLET_SIGHT_FROM: u8 = 105;

/// The first version whose files may hold the bit of the mods' lists (`RuleFlags::SOUND_LAYERS`)
pub const SOUND_LAYERS_FROM: u8 = 106;

/// The rules a file keeps one bit each, in one `u32` of its header (owner 2026-12-20): a later rule takes the next bit,
/// not a new version. A bit this build does not know is refused when the file is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuleFlags(u32);

impl RuleFlags {
    /// Men's bodies block each other and a junior steps aside (`Rules::human_collision`)
    pub const HUMAN_COLLISION: u32 = 1 << 0;
    /// The fire mode (`Rules::fire_select`): the safety, the key's busy states, the option's start mode on
    /// every gun, the AI's presses and the kept mode of a man taken over
    pub const FIRE_SELECTION: u32 = 1 << 1;
    /// Gun handling that holds for every man alike (`Rules::gun_handling`): a pad's aim assist is part of the recorded input
    /// and belongs to the man the player plays, an Elite man's shots obey the friendly fire setting, a gun swap starts the
    /// incoming gun's spread afresh, and the scope steps are part of the recorded input
    pub const GUN_HANDLING: u32 = 1 << 3;
    /// Every bit this build knows; the next rules take the bits after
    /// Terrorists walk at the pace of the motion they play (`Rules::terrorist_pace`)
    pub const TERRORIST_PACE: u32 = 1 << 2;
    /// A round fired on Single opens the spread by less under modern handling (`Rules::tap_growth`)
    pub const TAP_GROWTH: u32 = 1 << 4;
    /// A bot's sight stops where a bullet does (`Rules::bullet_sight`)
    pub const BULLET_SIGHT: u32 = 1 << 5;
    /// How far each sound carries, and what bullets and blasts do, come from every `soundvol.txt`, `gfcm.txt` and
    /// `ecm.txt` of the search path (`Rules::sound_layers`)
    pub const SOUND_LAYERS: u32 = 1 << 14;
    const KNOWN: u32 = Self::HUMAN_COLLISION | Self::FIRE_SELECTION | Self::TERRORIST_PACE | Self::GUN_HANDLING | Self::TAP_GROWTH | Self::BULLET_SIGHT | Self::SOUND_LAYERS;

    /// The flags as `bits` give them; a bit this build does not know is an error
    pub fn from_bits(bits: u32) -> Result<RuleFlags> {
        ensure!(bits & !Self::KNOWN == 0, "the rule flags {bits:#x} hold a rule this build does not know (bits {:#x})", bits & !Self::KNOWN);
        Ok(RuleFlags(bits))
    }

    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }

    /// The flags of the rules a game is played by
    pub fn of(rules: &Rules) -> RuleFlags {
        RuleFlags(if rules.human_collision { Self::HUMAN_COLLISION } else { 0 } | if rules.fire_select { Self::FIRE_SELECTION } else { 0 } | if rules.gun_handling { Self::GUN_HANDLING } else { 0 } | if rules.terrorist_pace { Self::TERRORIST_PACE } else { 0 } | if rules.tap_growth { Self::TAP_GROWTH } else { 0 } | if rules.bullet_sight { Self::BULLET_SIGHT } else { 0 } | if rules.sound_layers { Self::SOUND_LAYERS } else { 0 })
    }

    /// The flags of a game whose sim is `sim`
    pub fn of_sim(sim: &crate::sim::Sim) -> RuleFlags {
        RuleFlags(if sim.human_collision { Self::HUMAN_COLLISION } else { 0 } | if sim.fire_select { Self::FIRE_SELECTION } else { 0 } | if sim.gun_handling { Self::GUN_HANDLING } else { 0 } | if sim.terrorist_pace { Self::TERRORIST_PACE } else { 0 } | if sim.tap_growth { Self::TAP_GROWTH } else { 0 } | if sim.bullet_sight { Self::BULLET_SIGHT } else { 0 } | if sim.sound_layers() { Self::SOUND_LAYERS } else { 0 })
    }

    /// The flags of a live game with the rules `rules_off` turned off
    pub fn live(rules_off: &[String]) -> RuleFlags {
        RuleFlags(if live_human_collision(rules_off) { Self::HUMAN_COLLISION } else { 0 } | if live_fire_select(rules_off) { Self::FIRE_SELECTION } else { 0 } | if live_gun_handling(rules_off) { Self::GUN_HANDLING } else { 0 } | if live_terrorist_pace(rules_off) { Self::TERRORIST_PACE } else { 0 } | if live_tap_growth(rules_off) { Self::TAP_GROWTH } else { 0 } | if live_bullet_sight(rules_off) { Self::BULLET_SIGHT } else { 0 } | if live_sound_layers(rules_off) { Self::SOUND_LAYERS } else { 0 })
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

/// Whether a live game takes how far each sound carries and what bullets and blasts do from every list of the search path
/// (`Rules::sound_layers`): with the area floors' rule, as `live_bullet_sight`
pub fn live_sound_layers(rules_off: &[String]) -> bool {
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
    /// The level's MAP file, or "demo" for the built-in box room
    pub map: String,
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
    /// How far each sound carries, and what bullets and blasts do, come from every `soundvol.txt`, `gfcm.txt` and `ecm.txt`
    /// of the search path, a mod's lines over the game's (`Sim::set_sound_layers`), not from the first file alone. Bit 14
    /// of the rule flags: off before version 106 and where the bit is clear.
    pub sound_layers: bool,
    /// Automatic doors (`flag & 0x4`) are driven by MAP touchplates, keep "NONE" sounds silent,
    /// and refuse manual use, lockpick, breach and latch shots. Off before version 76.
    pub auto_doors: bool,
}

impl Default for Rules {
    /// As the settings start: every addition off, friendly fire on as in the original
    fn default() -> Rules {
        Rules { climb: false, effective_flashes: false, lean_move: false, smoke_cloud: false, corpse_settle: false, friendly_fire: true, room_entry: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, player_bodies: false, ladder_run: false, start_modes: crate::sim::arms::StartModes::default(), free_doors: false, thrown_collision: false, rainbow_ai_elite: false, original_brain: false, analog_walk: false, smart_aim: false, terrorist_doors: false, fear_and_stealth: false, team_search: false, ladder_walls: false, plan_execution: false, aim_at_seen_part: false, difficulty_skills: false, armour_damage: false, heard_look: false, spaced_starts: false, scaled_starts: false, steady_follow: false, smooth_turns: false, insertion_facing: false, zone_box: false, rooms_fully_seen: false, walk_by_route: false, search_mend: false, ordered_search: false, safe_put_back: false, terrorist_barks: false, original_hearing: false, heard_reaction: false, original_terrorists: false, fear_reactions: false, hear_through_walls: false, walk_to_any_sound: false, room_centre_patrol: false, bored_body_notice: false, panic_to_cover: false, generated_cover: false, operative_sight: false, room_starts: false, node_height_starts: false, contact_return_fire: false, original_slopes: false, stair_floor_fix: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, gun_handling: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, fire_select: false, start_global: crate::sim::arms::StartPref::Inherit, hostage_flash: false, ledge_measure: false }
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
}

impl Default for LiveSettings {
    /// Each setting's own start value (the cvars' defaults; a test holds them to the settings')
    fn default() -> LiveSettings {
        LiveSettings {
            lean_move: false, smoke_cloud: false, friendly_fire: true, room_entry: false, death_fall_speed: 1.0, modern_handling: false, analog_walk: false,
            hear_through_walls: false, walk_to_any_sound: false, room_centre_patrol: false, panic_to_cover: false, hostage_flash: false, effective_flashes: false,
            start_modes: crate::sim::arms::StartModes::default(), start_global: crate::sim::arms::StartPref::Inherit,
        }
    }
}

impl Rules {

    /// The rules a game played alone goes by with the settings `s`, the elite team on or not
    /// (`elite_team`, which frees the doors) and a test card's rules turned off (`rules_off`). The
    /// game's every frame and `rrlab campaign` both take them from here.
    pub fn live(s: &LiveSettings, elite_team: bool, rules_off: &[String]) -> Rules {
        Rules {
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
            sound_layers: live_sound_layers(rules_off),
            fall_floor_room: live_fall_floor_room(),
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
            no_surrender: live_no_surrender(),
            body_rooms: live_body_rooms(),
            auto_doors: live_auto_doors(),
            thrown_collision: true,
            start_modes: s.start_modes,
            start_global: s.start_global,
            free_doors: false,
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
        sim.set_sound_layers(self.sound_layers);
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
                    r.rec.header.rules = live;
                }
                r.rec.header.rules
            }
            (None, None) => live,
        }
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
            && !(self.tap_growth && !self.area_floors)
            && !(self.bullet_sight && !self.area_floors)
            && !(self.sound_layers && !self.area_floors)
    }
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
        w.string(&h.map);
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
                w.u32(RuleFlags::of(&r).bits());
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
        let map = r.string()?;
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
        let flags = if !v5 && version >= RULE_FLAGS_FROM { RuleFlags::from_bits(r.u32()?)? } else { RuleFlags::default() };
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
        // Likewise, before version 106, a mod's list took the place of the game's
        rules.sound_layers = !v5 && version >= SOUND_LAYERS_FROM && flags.has(RuleFlags::SOUND_LAYERS);
        // Before version 76 automatic doors were treated as manual doors and touchplates were inactive
        rules.auto_doors = !v5 && version >= AUTO_DOORS_FROM;
        let header = Header {
            build, map, npcs, cap_counts_player, own_spawn, camera, yaw, pitch, seed, magazine, ammo, reserve, grenades,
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
mod tests {
    use super::*;
    use crate::collision::{CollisionWorld, Params};
    use crate::sim::Config;
    use std::rc::Rc;

    pub(super) fn header() -> Header {
        Header {
            build: "abc1234".to_string(), map: "demo".to_string(), npcs: 8, cap_counts_player: false, own_spawn: Some(0),
            camera: [0.0, 165.0, 350.0], yaw: 12.5, pitch: -3.0, seed: 7, magazine: 30, ammo: 30,
            reserve: 90, grenades: 3, speed_scale: 1.0, culling: true, doors_open: Some(0.5),
            model: "data/character/team_hrt/blue_M_a.CRP".to_string(), no_models: false, model_yaw: None,
            actor: Some("ding".to_string()), mission: Some("data/mission/RM01Med.mdf".to_string()), god: true,
            // (and the barks and the original's slopes, which every file of this version has)
            difficulty: Difficulty::Hard, rules: Rules { fire_select: true, terrorist_pace: true, tap_growth: true, bullet_sight: true, sound_layers: true, corpse_settle: true, corpse_clear: true, friendly_fire: false, player_bodies: false, terrorist_barks: true, original_slopes: true, lost_target: true, ledge_climb: true, stun_reaction: true, leader_carries: true, original_flash: true, fall_floor_room: true, fall_pace: true, portal_lines: true, door_sounds: true, adoors_open: true, glass_bounce: true, thrown_one_room: true, pane_bullets: true, pane_blasts: true, door_glass: true, eye_rooms: true, locked_doors: true, mission_objects: true, weapon_zooms: true, shot_one_room: true, zoom_steps: true, auto_doors: true, floor_bound: true, hostage_leaf_wait: true, floor_stand_safe: true, hostage_follow: true, animated_doors: true, track_loops: true, plan_steps: true, plan_steps_more: true, escort_sight: true, team_zones: true, no_surrender: true, body_rooms: true, closed_head_aim: true, hunt_roe: true, hostage_enemy: true, hunt_holds: true, advance_retarget: true, radio_lines: true, grenade_location: true, walk_sweep: true, area_floors: true, human_collision: true, ledge_measure: true, ..Rules::default() },
            // As files before version 12 read, so that those tests compare whole headers
            terrorists: Some(HUNT_DEFAULT_BEFORE_V12),
            // And as files before version 13 read
            hunt: crate::mission::HuntOptions::default(),
        }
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
        Header { rules: Rules { original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ledge_measure: false, ..h.rules }, ..h }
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
            crate::mission::place_hunt(&mut teams, 30, &map, level.portals.portals.len(), h.seed).unwrap();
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
            let rules = Rules { closed_head_aim, hunt_roe, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, original_hearing: true, heard_reaction: true, original_terrorists: true, ..header().rules };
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
                assert_eq!(back.header, Header { rules: Rules { modern_handling: false, terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ledge_measure: false, corpse_clear: false, ..rules }, ..header() }, "version {old}");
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

    /// The bytes of a file of this version without the rule flags that end its header (as a file of an older version has it)
    fn drop_flags(rec: &Recording, bytes: &[u8]) -> Vec<u8> {
        let end = header_len_of(rec);
        let mut out = bytes.to_vec();
        if out[7] >= RULE_FLAGS_FROM {
            out.drain(end - 4..end);
        }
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
        let header_len = if bytes[7] >= RULE_FLAGS_FROM { bytes.drain(header_len - 4..header_len); header_len - 4 } else { header_len };
        bytes.drain(header_len - 4..header_len);
        bytes[7] = 18;
        bytes
    }

    /// The file as a version from 19 to the one before this wrote it: before 42 the header without
    /// the stand-in rules' byte, which is its last, before 31 without the heard-look rules' byte
    /// before it, and before 27 without the plan rules' byte before that; the other bytes are this
    /// version's (the rules after the version's own are off in `rec`)
    fn as_version(rec: &Recording, version: u8) -> Vec<u8> {
        assert!((19..VERSION).contains(&version));
        let header_len = header_len_of(rec);
        let mut bytes = without_radio(rec);
        // Without the rule flags (version 104), which end the header
        let header_len = if bytes[7] >= RULE_FLAGS_FROM { bytes.drain(header_len - 4..header_len); header_len - 4 } else { header_len };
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
        assert_eq!(back.header, Header { rules: Rules { start_modes: StartModes::default(), terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ledge_measure: false, ..rules }, ..header() });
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
        assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, Rules { terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ledge_measure: false, ..rules });
        let end = bytes.len() - 8 - COUNT;
        bytes.drain(end - 1..end + COUNT);
        bytes[7] = 10;
        let back = Recording::from_bytes(&bytes).unwrap();
        assert_eq!(back.header, Header { rules: Rules { corpse_clear: false, terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ledge_measure: false, ..rules }, ..header() });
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
        assert_eq!(back.header, Header { rules: Rules { death_fall_speed: 1.0, terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ledge_measure: false, modern_handling: false, corpse_clear: false, ..header().rules }, ..header() });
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
        let end = bad.len() - 14 - 2;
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
            assert_eq!(bytes[bytes.len() - 14 - 2], elite as u8 | (brain as u8) << 1);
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
        assert_eq!(empty[empty.len() - 14 - 2] & 64, 64);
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
        assert_eq!(differing, [(a.len() - 14 - 1, 1)]);
        // With every rule of the byte before it on, both bytes are whole
        let all = Rules { rainbow_ai_elite: true, original_brain: true, analog_walk: true, smart_aim: true, terrorist_doors: true, fear_and_stealth: true, team_search: true, contact_return_fire: true, ladder_walls: true, plan_execution: true, ..header().rules };
        let full = empty(all);
        assert_eq!((full[full.len() - 14 - 2], full[full.len() - 14 - 1]), (255, 1));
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
        assert_eq!(differing, [(a.len() - 14 - 1, 4)]);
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
        assert_eq!(differing, [(a.len() - 14 - 1, 1 << ARMOUR_DAMAGE_BIT)]);
        let both = empty(Rules { armour_damage: true, plan_execution: true, ..header().rules });
        assert_eq!(both[both.len() - 14 - 1], 1 | 1 << ARMOUR_DAMAGE_BIT);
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
        assert_eq!(differing, [(a.len() - 13 - 1, 1 << HEARD_LOOK_BIT)]);
        // A bit the version does not have is refused
        let mut bad = b.clone();
        let at = bad.len() - 13 - 1;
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
        assert_eq!(differing, [(a.len() - 13 - 1, 1 << STEADY_FOLLOW_BIT)]);
        // A version 32 file may not carry the bit, and replays with the rule off
        let v32 = as_version(&plain, 32);
        assert!(!Recording::from_bytes(&v32).unwrap().header.rules.steady_follow);
        let mut bad = v32.clone();
        let header_len = Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes().len() - 8;
        bad[header_len - 2] |= 1 << STEADY_FOLLOW_BIT;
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
        assert_eq!(differing, [(a.len() - 13 - 1, 1 << SMOOTH_TURNS_BIT)]);
        // A version 35 file may not carry the bit, and replays with the rule off
        let v35 = as_version(&plain, 35);
        assert!(!Recording::from_bytes(&v35).unwrap().header.rules.smooth_turns);
        let mut bad = v35.clone();
        let header_len = Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes().len() - 8;
        bad[header_len - 2] |= 1 << SMOOTH_TURNS_BIT;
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
            assert_eq!(differing, [(plain.len() - 14 - 1, 1 << (4 + k))], "rule {k}");
            assert_eq!(Recording::from_bytes(&bytes).unwrap().header.rules, rules, "rule {k}");
        }
        // All four beside the plan rules before them: the byte is full
        let all = four(true, Rules { plan_execution: true, aim_at_seen_part: true, difficulty_skills: true, armour_damage: true, ..header().rules });
        let full = empty(all);
        assert_eq!(full[full.len() - 14 - 1], 0xff);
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
            assert_eq!(differing, [(plain.len() - 12 - 1, 1 << (1 + k))], "rule {k}");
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
        assert_eq!(v41.len() + 5, rich.to_bytes().len());
        let back = Recording::from_bytes(&v41).unwrap();
        assert_eq!((&back.inputs, &back.checks), (&rich.inputs, &rich.checks));
        assert_eq!(back.header.rules, Rules { terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ledge_measure: false, ..rich.header.rules });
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
        assert_eq!(differing, [(plain.len() - 12 - 1, 128)]);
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
        assert_eq!(differing, [(a.len() - 12 - 1, 1 << ROOM_STARTS_BIT)]);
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
        assert_eq!(differing, [(a.len() - 13 - 1, 1 << ROOMS_FULLY_SEEN_BIT)]);
        // A version 39 file may not carry the bit, and replays with the rule off
        let v39 = as_version(&plain, 39);
        assert!(!Recording::from_bytes(&v39).unwrap().header.rules.rooms_fully_seen);
        let mut bad = v39.clone();
        let header_len = Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes().len() - 8;
        bad[header_len - 2] |= 1 << ROOMS_FULLY_SEEN_BIT;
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
        let off = Recording { header: Header { rules: Rules { original_flash: false, fall_floor_room: false, ledge_measure: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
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
        assert_eq!(differing, [(a.len() - 13 - 1, 1 << INSERTION_FACING_BIT)]);
        // Versions 37 and 38 are read, may not carry the bit, and replay with the rule off
        let header_len = Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes().len() - 8;
        for old in [37u8, 38] {
            let file = as_version(&plain, old);
            assert!(!Recording::from_bytes(&file).unwrap().header.rules.insertion_facing);
            let mut bad = file.clone();
            bad[header_len - 2] |= 1 << INSERTION_FACING_BIT;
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
        assert_eq!(differing, [(a.len() - 12 - 2, 1 << ZONE_BOX_BIT)]);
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
        assert_eq!(differing, [(a.len() - 13 - 1, 1 << SPACED_STARTS_BIT)]);
        assert_eq!(1 << SPACED_STARTS_BIT, 2);
        // A bit the version does not have is refused
        let mut bad = b.clone();
        let at = bad.len() - 13 - 1;
        bad[at] = 128;
        assert!(Recording::from_bytes(&bad).is_ok(), "bit 7 is the zone box rule's now");
        bad[7] = 40;
        assert!(Recording::from_bytes(&bad).is_err());
        // A version 31 file may not carry the bit, and replays with the rule off (clumped starts)
        let mut v31 = as_version(&plain, 31);
        assert_eq!(v31[7], 31);
        let back = Recording::from_bytes(&v31).unwrap();
        assert!(!back.header.rules.spaced_starts);
        let header_len = Recording { version: VERSION, header: plain.header.clone(), inputs: Vec::new(), checks: Vec::new(), radio: None }.to_bytes().len() - 8;
        v31[header_len - 2] |= 1 << SPACED_STARTS_BIT;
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
        assert_eq!(v26.len() + 7, rec.to_bytes().len(), "one byte fewer than version 27 to 30, two than 31 to 41, three than this");
        let back = Recording::from_bytes(&v26).unwrap();
        assert_eq!(back.inputs, rec.inputs, "every input read, none taken for a plan byte");
        assert_eq!(back.checks, rec.checks);
        assert_eq!(back.header.rules, Rules { plan_execution: false, terrorist_barks: false, original_slopes: false, lost_target: false, ledge_climb: false, stun_reaction: false, leader_carries: false, original_flash: false, fall_floor_room: false, fall_pace: false, portal_lines: false, door_sounds: false, adoors_open: false, glass_bounce: false, thrown_one_room: false, pane_bullets: false, pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ledge_measure: false, ..rec.header.rules });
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
        assert_eq!(differing, [(a.len() - 14 - 1, 2)]);
        let both = empty(Rules { aim_at_seen_part: true, plan_execution: true, ..header().rules });
        assert_eq!(both[both.len() - 14 - 1], 3);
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
            let rules = Rules { aim_at_seen_part: rule, original_brain: true, closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..header().rules };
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
        let rules = Rules { original_terrorists: true, original_brain: true, fear_and_stealth: true, no_surrender: false, body_rooms: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..header().rules };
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
            let rules = Rules { original_terrorists: true, original_brain: true, closed_head_aim: closed, hunt_roe: closed, hostage_enemy: closed, hunt_holds: closed, advance_retarget: closed, radio_lines: closed, grenade_location: closed, walk_sweep: closed, area_floors: closed, human_collision: closed, fire_select: closed, terrorist_pace: closed, tap_growth: closed, bullet_sight: closed, sound_layers: closed, ..header().rules };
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
        assert!(live_no_surrender());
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
        let off = Recording { header: Header { rules: Rules { body_rooms: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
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
        let off = Recording { header: Header { rules: Rules { closed_head_aim: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        // No bit of its own: with the rule off the file is the same but for its version, 94 (one made now is this build's)
        let (off_bytes, plain_bytes) = (off.to_bytes(), plain.to_bytes());
        assert_eq!((off_bytes[7], plain_bytes[7]), (94, VERSION));
        // With it on and only the hunt's rule off, 95
        let head_only = Recording { header: Header { rules: Rules { hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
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
        for (rules, version) in [(Rules { hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, 95), (Rules { hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, closed_head_aim: false, ..plain.header.rules }, 94)] {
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
        let plain = Recording { header: Header { rules: Rules { hostage_enemy: true, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 97);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, 96), (Rules { hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, hunt_roe: false, ..plain.header.rules }, 95)] {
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
            let rules = Rules { hostage_enemy, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..header().rules };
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
        let plain = Recording { header: Header { rules: Rules { advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 98);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, 97), (Rules { hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, hostage_enemy: false, ..plain.header.rules }, 96)] {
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
            let rules = Rules { hunt_holds, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..header().rules };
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
        for (rules, version) in [(Rules { advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, 98), (Rules { advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, hunt_holds: false, ..plain.header.rules }, 97)] {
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
                let rules = Rules { advance_retarget, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, original_hearing: true, heard_reaction: true, original_terrorists: true, ..header().rules };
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
        let plain = Recording { header: Header { rules: Rules { grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        // (a game whose sim ran without the rule keeps no lengths: see the game below for one that did)
        assert_eq!(plain.radio, None);
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 100);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, 99), (Rules { radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, advance_retarget: false, ..plain.header.rules }, 98)] {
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
            let rules = Rules { radio_lines, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..header().rules };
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
        assert!(VERSION == SOUND_LAYERS_FROM && RULE_FLAGS_FROM == 104);
        assert_eq!(OLDER.iter().filter(|&&o| o == AREA_FLOORS_FROM).count(), 1, "103 is read, once");
        assert_eq!(RuleFlags::HUMAN_COLLISION, 1);
        assert!(RuleFlags::live(&[]).has(RuleFlags::HUMAN_COLLISION) && !RuleFlags::live(&["hunt_roe".to_string()]).has(RuleFlags::HUMAN_COLLISION));
        let (plain, _) = play();
        assert!(plain.header.rules.human_collision);
        let bytes = plain.to_bytes();
        assert_eq!(bytes[7], 106);
        let at = header_len_of(&plain) - 4;
        assert_eq!(bytes[at..at + 4], 16439u32.to_le_bytes(), "bits 0, 1, 2, 4, 5 and 14 are set");
        // The rule off: the same file at version 104, the bit clear
        let off = Recording { header: Header { rules: Rules { human_collision: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], 106);
        assert_eq!(off_bytes[at..at + 4], 2u32.to_le_bytes());
        assert_eq!(off_bytes[8..at], bytes[8..at]);
        let back = Recording::from_bytes(&off_bytes).unwrap();
        assert!(!back.header.rules.human_collision && back.header.rules.area_floors);
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.human_collision);
        // A version 103 file has no flags field: it reads as flags 0
        let old = Recording::from_bytes(&as_version(&plain, 103)).unwrap();
        assert!(!old.header.rules.human_collision && old.header.rules.area_floors);
        // A bit this build does not know is refused
        let mut unknown = bytes.clone();
        unknown[at..at + 4].copy_from_slice(&(1u32 | 1 << 20).to_le_bytes());
        let err = Recording::from_bytes(&unknown).unwrap_err().to_string();
        assert!(err.contains("rule flag"), "{err}");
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
        let at = header_len_of(&plain) - 4;
        assert_eq!(bytes[at..at + 4], 16447u32.to_le_bytes(), "bits 0, 1, 2, 3, 4, 5 and 14 are set");
        let off_bytes = base.to_bytes();
        assert_eq!(off_bytes[at..at + 4], 16439u32.to_le_bytes());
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
        let bit_clear = Recording { header: Header { rules: Rules { human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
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
        rec.header.rules = Rules { fire_select: false, human_collision: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..rec.header.rules };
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
        let at = header_len_of(&plain) - 4;
        // Bits 0 and 1 both set round-trip, with the terrorists' pace in bit 2
        assert_eq!((bytes[7], bytes[at..at + 4].to_vec()), (106, 16439u32.to_le_bytes().to_vec()));
        let back = Recording::from_bytes(&bytes).unwrap().header.rules;
        assert!(back.fire_select && back.human_collision);
        // The fire mode alone is bit 1, the other alone bit 0
        let only = |fire: bool, collision: bool| Recording { header: Header { rules: Rules { fire_select: fire, human_collision: collision, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        for (fire, collision, bits) in [(true, false, 2u32), (false, true, 1), (false, false, 0)] {
            let b = only(fire, collision).to_bytes();
            assert_eq!((b[7], b[at..at + 4].to_vec()), (106, bits.to_le_bytes().to_vec()), "fire {fire}, collision {collision}");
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
        for (rules, version) in [(Rules { area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, 102), (Rules { area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, walk_sweep: false, ..plain.header.rules }, 101)] {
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
        Rules { area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, walk_sweep: false, ..header().rules }.apply(&mut sim);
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
        let plain = Recording { header: Header { rules: Rules { area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        assert!(plain.header.rules.walk_sweep);
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 102);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, 101), (Rules { walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, grenade_location: false, ..plain.header.rules }, 100)] {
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
        Rules { walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..header().rules }.apply(&mut sim);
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
        let plain = Recording { header: Header { rules: Rules { walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain };
        assert!(plain.header.rules.grenade_location);
        let plain_bytes = plain.to_bytes();
        assert_eq!(plain_bytes[7], 101);
        let off = |rules: Rules| Recording { header: Header { rules, ..plain.header.clone() }, ..plain.clone() };
        for (rules, version) in [(Rules { grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, 100), (Rules { grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, radio_lines: false, ..plain.header.rules }, 99), (Rules { grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, radio_lines: false, advance_retarget: false, hunt_holds: false, ..plain.header.rules }, 97)] {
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
            let rules = Rules { grenade_location, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, ..header().rules };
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
        let at = header_len_of(&plain) - 4;
        let flags = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(flags & RuleFlags::TAP_GROWTH, RuleFlags::TAP_GROWTH, "bit 4 is set");
        // The bit clear: the same version, and it plays without the rule
        let off = Recording { header: Header { rules: Rules { tap_growth: false, bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], 106);
        assert_eq!(u32::from_le_bytes(off_bytes[at..at + 4].try_into().unwrap()), flags & !RuleFlags::TAP_GROWTH & !RuleFlags::BULLET_SIGHT & !RuleFlags::SOUND_LAYERS);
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
        as_105[7] = 105;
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
        assert_eq!(bytes[7], 106);
        let at = header_len_of(&plain) - 4;
        let flags = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(flags & RuleFlags::BULLET_SIGHT, RuleFlags::BULLET_SIGHT, "bit 5 is set");
        assert!(Recording::from_bytes(&bytes).unwrap().header.rules.bullet_sight);
        // The bit clear: the same version, and it plays without the rule
        let off = Recording { header: Header { rules: Rules { bullet_sight: false, sound_layers: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], 106);
        assert_eq!(u32::from_le_bytes(off_bytes[at..at + 4].try_into().unwrap()), flags & !RuleFlags::BULLET_SIGHT & !RuleFlags::SOUND_LAYERS);
        assert!(!Recording::from_bytes(&off_bytes).unwrap().header.rules.bullet_sight);
        // The last older version keeps its flags and plays without the rule, even with the bit set; one before the flags has none
        let mut as_104 = bytes.clone();
        as_104[7] = 104;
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
    fn terrorists_walking_as_the_original_is_bit_2_of_the_rule_flags_and_files_without_it_keep_the_old_pace() {
        assert!(!Rules::default().terrorist_pace);
        assert_eq!(RuleFlags::TERRORIST_PACE, 4);
        assert!(live_terrorist_pace(&[]));
        assert!(RuleFlags::live(&[]).has(RuleFlags::TERRORIST_PACE));
        let (plain, _) = play();
        assert!(plain.header.rules.terrorist_pace);
        let bytes = plain.to_bytes();
        let at = header_len_of(&plain) - 4;
        let flags = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(flags & RuleFlags::TERRORIST_PACE, RuleFlags::TERRORIST_PACE, "bit 2 is set");
        // The bit clear: the same file, and it plays without the rule
        let off = Recording { header: Header { rules: Rules { terrorist_pace: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let off_bytes = off.to_bytes();
        assert_eq!(off_bytes[7], 106);
        assert_eq!(u32::from_le_bytes(off_bytes[at..at + 4].try_into().unwrap()), flags & !RuleFlags::TERRORIST_PACE);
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
        let with_card_off = Recording { header: Header { rules: Rules { terrorist_pace: false, tap_growth: false, bullet_sight: false, sound_layers: false, hunt_roe: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, fire_select: false, ..plain.header.rules }, ..plain.header.clone() }, ..plain.clone() };
        let back = Recording::from_bytes(&with_card_off.try_to_bytes().unwrap()).unwrap();
        assert!(!back.header.rules.terrorist_pace);
    }

}
