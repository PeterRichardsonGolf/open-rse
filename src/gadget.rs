//! Gadgets: what a plan's kit gives besides guns and grenades (`data/kit/ex_*.eq`), and the rules
//! for using them that need no level: the inventory and what is selected, the heartbeat sensor's
//! blips, the timed actions on a mission's objects, and the zoom and night-vision settings.
//! `sim/gadgets.rs` carries them out in the game.
//!
//! What the data says: each item's type, name, encumbrance, pictures and (for a charge) its
//! model and explosion class, and the binoculars' zooms; a mission's `.mdf` lists its objective
//! objects (`"Disarm Bomb"`, `"bomb"`, its model, where it is). What it does not say, and so is
//! ours here: the sensor's range, how long each action takes, which kit does which action, and
//! that a door can be locked (nothing in the data locks one; a lockpick opens what the
//! `lockdoor` console command locked).

use std::rc::Rc;

use crate::equipment::{ChargeKind, ItemDef, ItemKind};

pub type V3 = [f32; 3];

/// How far the heartbeat sensor reaches, in map units (100 to the meter). Ours: the data has no
/// range for it.
pub const SENSOR_RANGE: f32 = 2000.0;
/// How near a player must be to an objective object to work on it, in map units
pub const OBJECT_REACH: f32 = 180.0;
/// How far a charge can be put from the player, in map units
pub const PLACE_REACH: f32 = 250.0;
/// Seconds to put a charge down
pub const PLACE_SECONDS: f32 = 1.5;
/// Seconds to pick a lock
pub const PICK_SECONDS: f32 = 4.0;
/// A claymore's reach and its half-angle in degrees, and a proximity mine's reach, in map units
pub const CLAYMORE_REACH: f32 = 500.0;
pub const CLAYMORE_HALF_ANGLE: f32 = 60.0;
pub const PROXIMITY_REACH: f32 = 250.0;

/// One kind of item carried, and how many are left (a sensor or a kit is not used up)
#[derive(Clone, Debug)]
pub struct Item {
    pub def: Rc<ItemDef>,
    pub left: u32,
}

/// What one player carries of the gadgets, which is in hand, and how they see
#[derive(Clone, Debug, Default)]
pub struct Loadout {
    pub items: Vec<Item>,
    /// The item in hand, among `items`, or none with the gun (or a grenade) out
    pub selected: Option<usize>,
    /// Night vision is on
    pub night: bool,
    /// The zoom step: 0 for none, then 1 for the first of the scope's (or the binoculars') zooms
    pub zoom: usize,
}

impl Loadout {
    pub fn new(items: &[(Rc<ItemDef>, u32)]) -> Loadout {
        Loadout { items: items.iter().map(|(def, n)| Item { def: def.clone(), left: *n }).collect(), ..Loadout::default() }
    }

    /// The item in hand
    pub fn in_hand(&self) -> Option<&Item> {
        self.items.get(self.selected?)
    }

    pub fn kind(&self) -> Option<ItemKind> {
        self.in_hand().map(|i| i.def.kind)
    }

    /// How many of a kind of item are carried
    pub fn count(&self, kind: ItemKind) -> u32 {
        self.items.iter().filter(|i| i.def.kind == kind).map(|i| i.left).sum()
    }

    /// The inventory's second item key: with nothing in hand takes out the first item that has
    /// any left; with one in hand, the next; after the last, puts it away (the gun). Returns
    /// whether something is in hand now. Binoculars start zoomed in.
    pub fn select_next(&mut self) -> bool {
        let from = self.selected.map_or(0, |s| s + 1);
        self.selected = (from..self.items.len()).find(|&k| self.items[k].left > 0);
        self.zoom = if self.kind() == Some(ItemKind::Binoculars) { 1 } else { 0 };
        self.selected.is_some()
    }

    /// Takes out the first item of a kind, if any is carried
    pub fn select_kind(&mut self, kind: ItemKind) -> bool {
        self.selected = self.items.iter().position(|i| i.def.kind == kind && i.left > 0);
        self.zoom = if self.kind() == Some(ItemKind::Binoculars) { 1 } else { 0 };
        self.selected.is_some()
    }

    /// Puts the item away
    pub fn put_away(&mut self) {
        if self.kind() == Some(ItemKind::Binoculars) {
            self.zoom = 0;
        }
        self.selected = None;
    }

    /// Uses one of the item in hand up (a charge)
    pub fn spend(&mut self) {
        if let Some(i) = self.selected.and_then(|s| self.items.get_mut(s)) {
            i.left = i.left.saturating_sub(1);
        }
    }

    /// The zoom steps in use: the binoculars' when they are in hand, else the gun's scope's
    pub fn zoom_levels(&self, scope: &[f32]) -> Vec<f32> {
        match self.in_hand() {
            Some(i) if i.def.kind == ItemKind::Binoculars => i.def.zooms.clone(),
            Some(_) => Vec::new(),
            None => scope.to_vec(),
        }
    }

    /// A tap of the zoom button: the next step, and after the last, none (the binoculars keep
    /// to their steps, going back round to the first)
    pub fn cycle_zoom(&mut self, scope: &[f32]) {
        let n = self.zoom_levels(scope).len();
        if n == 0 {
            self.zoom = 0;
        } else if self.kind() == Some(ItemKind::Binoculars) {
            self.zoom = self.zoom % n + 1;
        } else {
            self.zoom = (self.zoom + 1) % (n + 1);
        }
    }

    /// How much the view is magnified now: 1 for none
    pub fn magnification(&self, scope: &[f32]) -> f32 {
        let levels = self.zoom_levels(scope);
        match self.zoom {
            0 => 1.0,
            z => levels.get(z - 1).copied().unwrap_or(1.0),
        }
    }

    /// Night vision on or off
    pub fn toggle_night(&mut self) {
        self.night = !self.night;
    }
}

/// The field of view (degrees) after magnifying a view of `fov` by `factor`: the visible width
/// shrinks by the factor, so the tangent of the half angle does
pub fn zoomed_fov(fov: f32, factor: f32) -> f32 {
    if factor <= 1.0 {
        return fov;
    }
    2.0 * ((fov.to_radians() / 2.0).tan() / factor).atan().to_degrees()
}

/// A heartbeat on the sensor: where it is across (to the right) and ahead of the carrier, in
/// map units, and how far
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blip {
    pub right: f32,
    pub ahead: f32,
    pub dist: f32,
    /// A terrorist (shown red), else a hostage (shown green)
    pub hostile: bool,
}

/// The heartbeats among `targets` (where each is, and whether a terrorist) within `range` of
/// `origin`, as the sensor shows them to a carrier facing `forward` (a unit vector on the
/// ground, x and z) with `right` beside it. The nearest first.
pub fn blips(origin: V3, forward: [f32; 2], right: [f32; 2], targets: &[(V3, bool)], range: f32) -> Vec<Blip> {
    let mut out: Vec<Blip> = targets.iter().filter_map(|&(at, hostile)| {
        let (dx, dz) = (at[0] - origin[0], at[2] - origin[2]);
        let dist = (dx * dx + dz * dz).sqrt();
        (dist <= range).then(|| Blip { right: dx * right[0] + dz * right[1], ahead: dx * forward[0] + dz * forward[1], dist, hostile })
    }).collect();
    out.sort_by(|a, b| a.dist.total_cmp(&b.dist));
    out
}

/// An objective object of a mission (`.mdf`'s "Mission Objective Objects"), with the work done
#[derive(Clone, Debug, PartialEq)]
pub struct MissionObject {
    /// What is done to it: "Disarm Bomb", "Plant Bug", "Place Camera", "Deactivate Security",
    /// "Download Files", "Place Explosives", "Disarm Gun" or "Switch"
    pub action: String,
    /// The name the objectives and plans give it: "bomb", "Switch"
    pub name: String,
    pub model: String,
    pub pos: V3,
    /// The objects it works on (a switch's mines), by name
    pub linked: Vec<String>,
    pub done: bool,
    /// Seconds the work takes at the least, from the object's `.mso` (`Minimum Time`); none when
    /// the file is not there
    pub minimum: Option<f32>,
}

impl MissionObject {
    /// The kit this takes. Ours: bombs and charges want the demolitions kit, bugs, cameras,
    /// panels, files and switches the electronics kit.
    pub fn needs(&self) -> Option<ItemKind> {
        match self.action.to_ascii_lowercase().as_str() {
            "disarm bomb" | "disarm gun" | "place explosives" => Some(ItemKind::DemolitionsKit),
            "plant bug" | "place camera" | "deactivate security" | "download files" | "switch" => Some(ItemKind::ElectronicsKit),
            _ => None,
        }
    }

    /// How long the work takes, in seconds: the object's own `Minimum Time`, or when its `.mso`
    /// is not there, ours by the action. A time of nothing is a moment, not none.
    pub fn seconds(&self) -> f32 {
        if let Some(m) = self.minimum {
            return m.max(0.1);
        }
        match self.action.to_ascii_lowercase().as_str() {
            "disarm bomb" | "disarm gun" => 6.0,
            "place explosives" => 4.0,
            "plant bug" | "place camera" => 3.0,
            "deactivate security" => 4.0,
            "download files" => 5.0,
            _ => 2.0,
        }
    }

    /// What is said when it is done: "DISARMED"...
    pub fn done_text(&self) -> &'static str {
        match self.action.to_ascii_lowercase().as_str() {
            "disarm bomb" | "disarm gun" => "BOMB DISARMED",
            "place explosives" => "EXPLOSIVES PLANTED",
            "plant bug" => "BUG PLANTED",
            "place camera" => "CAMERA PLACED",
            "deactivate security" => "SECURITY DEACTIVATED",
            "download files" => "FILES DOWNLOADED",
            _ => "DONE",
        }
    }
}

/// The objective objects of a difficulty file (`RM13Med.mdf`): after its line "Number of mission
/// objective objects" come, for each, its action, name, model, place, orientation and a flag
pub fn parse_objects(text: &str) -> Vec<MissionObject> {
    let mut lines = text.lines().map(|l| (l, l.split("//").next().unwrap_or("").trim())).peekable();
    while let Some((raw, _)) = lines.next() {
        if !raw.to_ascii_lowercase().contains("number of mission objective objects") {
            continue;
        }
        let n: usize = raw.split("//").next().unwrap_or("").trim().parse().unwrap_or(0);
        let rest: Vec<&str> = lines.map(|(_, l)| l).filter(|l| !l.is_empty()).collect();
        let quoted = |s: &str| s.trim().trim_matches('"').to_string();
        // Each is five lines (its action, name, model, place and orientation), then how many other
        // objects it is linked to (a switch to its mines) and their names
        let mut out = Vec::new();
        let mut at = 0;
        for _ in 0..n {
            let Some([action, name, model, place, _orientation, links]) = rest.get(at..at + 6).map(|c| [c[0], c[1], c[2], c[3], c[4], c[5]]) else { break };
            let linked: usize = links.parse().unwrap_or(0);
            at += 6 + linked;
            let v: Vec<f32> = place.split_whitespace().filter_map(|w| w.parse().ok()).collect();
            let [x, y, z] = v[..] else { break };
            let linked = rest.get(at - linked..at).unwrap_or_default().iter().map(|l| quoted(l)).collect();
            out.push(MissionObject { action: quoted(action), name: quoted(name), model: quoted(model), pos: [x, y, z], linked, done: false, minimum: None });
        }
        return out;
    }
    Vec::new()
}

/// The objective objects of the difficulty file at `path`; none if it cannot be read
pub fn read_objects(path: &std::path::Path) -> Vec<MissionObject> {
    let mut objects = std::fs::read(path).map(|b| parse_objects(&String::from_utf8_lossy(&b))).unwrap_or_default();
    // Their working times are in the `.mso` files of the game's `actor` folder
    let actors = path.parent().unwrap_or(std::path::Path::new(".")).join("..").join("actor");
    for o in &mut objects {
        o.minimum = crate::util::find_named(&actors, &o.model)
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| crate::mission::mso_seconds(&String::from_utf8_lossy(&b)));
    }
    objects
}

/// What a timed action is on
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Objective object `n` of `Gadgets::objects`
    Object(usize),
    /// Door `n`'s lock
    Lock(usize),
    /// A charge going down
    Place { kind: ChargeKind, pos: V3, facing: V3, door: Option<usize>, record: String },
}

/// A timed action under way: the fire button held on a target
#[derive(Clone, Debug, PartialEq)]
pub struct Hold {
    pub target: Target,
    pub elapsed: f32,
    pub duration: f32,
}

impl Target {
    /// Whether two are the same work, so that aiming a little off does not start it over: a charge
    /// is the same on the same door, or within 30 units on a wall
    pub fn same(&self, other: &Target) -> bool {
        match (self, other) {
            (Target::Place { kind: a, pos: p, door: d, .. }, Target::Place { kind: b, pos: q, door: e, .. }) => {
                a == b && d == e && (d.is_some() || (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2) < 900.0)
            }
            _ => self == other,
        }
    }
}

impl Hold {
    /// 0 to 1
    pub fn progress(&self) -> f32 {
        (self.elapsed / self.duration.max(0.01)).clamp(0.0, 1.0)
    }

    /// Time goes by with the button held; true when it is done
    pub fn advance(&mut self, dt: f32) -> bool {
        self.elapsed += dt;
        self.elapsed >= self.duration
    }
}

/// A charge or a mine put down
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub kind: ChargeKind,
    pub pos: V3,
    /// Where it faces, on the ground (a claymore's front)
    pub facing: V3,
    pub door: Option<usize>,
    pub by: usize,
    /// The `ecm.txt` record it goes off as
    pub record: String,
}

impl Placed {
    /// Whether a character at `at` sets it off by itself: a claymore's cone, a proximity mine's
    /// ring. A breaching charge or C4 goes only when its owner says.
    pub fn trips(&self, at: V3) -> bool {
        let (dx, dy, dz) = (at[0] - self.pos[0], at[1] - self.pos[1], at[2] - self.pos[2]);
        let flat = (dx * dx + dz * dz).sqrt();
        match self.kind {
            ChargeKind::Proximity => flat <= PROXIMITY_REACH && dy.abs() < 150.0,
            ChargeKind::Claymore => {
                if flat > CLAYMORE_REACH || flat < 1.0 || dy.abs() > 200.0 {
                    return false;
                }
                let f = (self.facing[0] * self.facing[0] + self.facing[2] * self.facing[2]).sqrt().max(1e-6);
                let cos = (dx * self.facing[0] + dz * self.facing[2]) / (flat * f);
                cos >= CLAYMORE_HALF_ANGLE.to_radians().cos()
            }
            ChargeKind::Breaching | ChargeKind::C4 => false,
        }
    }
}

/// What the gadgets did, for the mission rules and the logs to read
#[derive(Clone, Debug, PartialEq)]
pub enum GadgetEvent {
    /// A player finished the work on an objective object: `object` is its name, `action` what
    /// was done ("Disarm Bomb")
    ObjectDone { object: String, action: String, by: usize },
    /// A door's lock was picked
    DoorUnlocked { door: usize, by: usize },
    /// A charge was put down
    Placed { kind: ChargeKind, pos: V3, by: usize },
    /// A charge or mine went off; for a breaching charge, the door it blew open
    Detonated { kind: ChargeKind, pos: V3, door: Option<usize> },
}

/// Everything the gadgets keep in a game
#[derive(Clone, Debug, Default)]
pub struct Gadgets {
    /// Each player's, by slot
    pub loadouts: Vec<Loadout>,
    /// The mission's objective objects
    pub objects: Vec<MissionObject>,
    /// The timed action each player has under way
    pub holds: Vec<Option<Hold>>,
    pub placed: Vec<Placed>,
    /// Doors locked (by `lockdoor`) and doors blown open
    pub locked: Vec<usize>,
    pub blown: Vec<usize>,
    /// What happened, until the reader takes it (`take_events`)
    pub events: Vec<GadgetEvent>,
    /// The last timed action to run to its end (not cancelled), for the action bar's moment of
    /// completion: the slot, the action and when. Not in the checksum.
    pub bar_done: Option<(usize, crate::action_bar::ActionId, f32)>,
}

impl Gadgets {
    pub fn loadout(&mut self, slot: usize) -> &mut Loadout {
        if self.loadouts.len() <= slot {
            self.loadouts.resize_with(slot + 1, Loadout::default);
        }
        &mut self.loadouts[slot]
    }

    pub fn loadout_of(&self, slot: usize) -> Option<&Loadout> {
        self.loadouts.get(slot)
    }

    /// The timed action of `slot`, for the progress bar
    pub fn hold_of(&self, slot: usize) -> Option<&Hold> {
        self.holds.get(slot)?.as_ref()
    }

    pub fn set_hold(&mut self, slot: usize, hold: Option<Hold>) {
        if self.holds.len() <= slot {
            self.holds.resize(slot + 1, None);
        }
        self.holds[slot] = hold;
    }

    /// The events so far, which are then forgotten
    pub fn take_events(&mut self) -> Vec<GadgetEvent> {
        std::mem::take(&mut self.events)
    }

    /// Whether item `slot` holds anything that stops the gun: a gadget in hand
    pub fn in_hand(&self, slot: usize) -> bool {
        self.loadout_of(slot).is_some_and(|l| l.selected.is_some())
    }

    pub fn night(&self, slot: usize) -> bool {
        self.loadout_of(slot).is_some_and(|l| l.night)
    }

    /// Whether every object with this name is done (for an objective that names it)
    pub fn object_done(&self, name: &str) -> bool {
        let mut any = false;
        for o in self.objects.iter().filter(|o| o.name.eq_ignore_ascii_case(name)) {
            any = true;
            if !o.done {
                return false;
            }
        }
        any
    }
}

/// What the screen shows of a player's gadgets, for the overlay
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GadgetView {
    pub night: bool,
    /// How much the view is magnified (1 for none)
    pub magnification: f32,
    /// The magnification is the binoculars' rather than a scope's
    pub binoculars: bool,
    /// The heartbeat sensor's blips, when it is out
    pub sensor: Option<Vec<Blip>>,
}

/// Gadget kits the console's `kit` hands out, to try them without a plan
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitPreset {
    Sensor,
    Demo,
    Elec,
    Lock,
    Breach,
    C4,
    Claymore,
    Mine,
    Binoc,
    /// One of each of the above
    All,
}

impl KitPreset {
    pub const ALL: [KitPreset; 10] = [KitPreset::Sensor, KitPreset::Demo, KitPreset::Elec, KitPreset::Lock, KitPreset::Breach, KitPreset::C4, KitPreset::Claymore, KitPreset::Mine, KitPreset::Binoc, KitPreset::All];

    pub fn name(self) -> &'static str {
        match self {
            KitPreset::Sensor => "sensor", KitPreset::Demo => "demo", KitPreset::Elec => "elec", KitPreset::Lock => "lock", KitPreset::Breach => "breach",
            KitPreset::C4 => "c4", KitPreset::Claymore => "claymore", KitPreset::Mine => "mine", KitPreset::Binoc => "binoc", KitPreset::All => "all",
        }
    }

    pub fn from_name(name: &str) -> Option<KitPreset> {
        KitPreset::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name))
    }

    /// The equipment files, as a plan lists them, each with its count
    pub fn kit(self) -> Vec<(String, u32)> {
        let one = |f: &str, n: u32| (f.to_string(), n);
        match self {
            KitPreset::Sensor => vec![one("ex_hbsensor.eq", 1)],
            KitPreset::Demo => vec![one("ex_demokit.eq", 1)],
            KitPreset::Elec => vec![one("ex_eleckit.eq", 1)],
            KitPreset::Lock => vec![one("ex_lockkit.eq", 1)],
            KitPreset::Breach => vec![one("ex_breach.eq", 2)],
            KitPreset::C4 => vec![one("ex_c4.eq", 2)],
            KitPreset::Claymore => vec![one("ex_claymore.eq", 2)],
            KitPreset::Mine => vec![one("ex_proximitymine.eq", 2)],
            KitPreset::Binoc => vec![one("ex_binoculars.eq", 1)],
            KitPreset::All => ["ex_hbsensor.eq", "ex_demokit.eq", "ex_eleckit.eq", "ex_lockkit.eq", "ex_binoculars.eq"].iter().map(|f| one(f, 1))
                .chain([one("ex_breach.eq", 2), one("ex_c4.eq", 2), one("ex_claymore.eq", 2), one("ex_proximitymine.eq", 2)]).collect(),
        }
    }
}

/// The night-vision picture's colour filter: the frame is multiplied by it, so only the green
/// channel is left (the original pushes a (0, g, 0, 1) colour, g the fade's progress, and its
/// retail pictures have no red or blue anywhere in the 3D view). The fade's length is a setting
/// the original reads from its options (not matched here), so the filter comes on at once.
pub const fn night_tint() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

/// What a pixel of the 3D view becomes in night vision: the lit colour's green channel alone
pub fn night_pixel(rgb: [f32; 3]) -> [f32; 3] {
    let t = night_tint();
    [rgb[0] * t[0], rgb[1] * t[1], rgb[2] * t[2]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equipment::parse_item;

    fn item(text: &str) -> Rc<ItemDef> {
        Rc::new(parse_item(text).unwrap())
    }

    const HB: &str = "ST_EQP_HBSENSOR\n\"HeartbeatSensor\"\nSpecial\n20\n\"a.rsb\"\n\"b.rsb\"\n\"original cross\"\n";
    const DEMO: &str = "ST_EQP_DEMOLITIONS_KIT\n\"Demolitions Kit\"\nSpecial\n30\n\"a.rsb\"\n\"b.rsb\"\n\"none\"\n";
    const BINOC: &str = "ST_EQP_BINOCULARS\n\"Binoculars\"\nBinocular\n20\n\"a.rsb\"\n\"b.rsb\"\n\"binocular\"\n2\n4.0\n8.0\n";
    const BREACH: &str = "ST_EQP_BREACHING_CHARGE\n\"BreachingCharge\"\n\"Remote Charge\"\n30\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"breach_charge.qob\"\n\"Breaching Charge\"";

    fn kit() -> Loadout {
        Loadout::new(&[(item(HB), 1), (item(DEMO), 1), (item(BINOC), 1), (item(BREACH), 2)])
    }

    #[test]
    fn the_item_key_steps_through_the_items_and_back_to_the_gun() {
        let mut l = kit();
        assert!(l.in_hand().is_none());
        let mut seen = Vec::new();
        while l.select_next() {
            seen.push(l.in_hand().unwrap().def.name.clone());
        }
        assert_eq!(seen, ["HeartbeatSensor", "Demolitions Kit", "Binoculars", "BreachingCharge"]);
        assert!(l.selected.is_none(), "after the last, the gun is out");
        assert!(l.select_next(), "and the key starts again");
    }

    #[test]
    fn an_item_used_up_is_skipped() {
        let mut l = Loadout::new(&[(item(BREACH), 1), (item(HB), 1)]);
        l.select_next();
        l.spend();
        assert_eq!(l.in_hand().unwrap().left, 0);
        l.put_away();
        assert!(l.select_next());
        assert_eq!(l.kind(), Some(ItemKind::HeartbeatSensor), "the spent charge is not offered");
    }

    #[test]
    fn select_kind_takes_out_the_first_of_a_kind() {
        let mut l = kit();
        assert!(l.select_kind(ItemKind::DemolitionsKit));
        assert_eq!(l.selected, Some(1));
        assert!(!l.select_kind(ItemKind::LockpickKit) && l.selected.is_none());
        assert_eq!(l.count(ItemKind::Charge(ChargeKind::Breaching)), 2);
    }

    #[test]
    fn a_scope_cycles_its_zooms_and_then_off() {
        let mut l = Loadout::default();
        let scope = [3.0, 12.0];
        assert_eq!(l.magnification(&scope), 1.0);
        l.cycle_zoom(&scope);
        assert_eq!(l.magnification(&scope), 3.0);
        l.cycle_zoom(&scope);
        assert_eq!(l.magnification(&scope), 12.0);
        l.cycle_zoom(&scope);
        assert_eq!(l.magnification(&scope), 1.0, "a third tap is back to none");
        l.cycle_zoom(&[]);
        assert_eq!(l.zoom, 0, "no scope, no zoom");
    }

    #[test]
    fn binoculars_start_zoomed_step_through_their_zooms_and_never_go_off_until_put_away() {
        let mut l = kit();
        l.select_kind(ItemKind::Binoculars);
        assert_eq!(l.magnification(&[6.0]), 4.0, "the gun's scope is not used");
        l.cycle_zoom(&[6.0]);
        assert_eq!(l.magnification(&[6.0]), 8.0);
        l.cycle_zoom(&[6.0]);
        assert_eq!(l.magnification(&[6.0]), 4.0);
        l.put_away();
        assert_eq!(l.magnification(&[6.0]), 1.0);
    }

    #[test]
    fn a_kit_in_hand_has_no_zoom() {
        let mut l = kit();
        l.select_kind(ItemKind::DemolitionsKit);
        l.cycle_zoom(&[6.0]);
        assert_eq!(l.magnification(&[6.0]), 1.0);
    }

    #[test]
    fn night_picture_keeps_only_green() {
        assert_eq!(night_pixel([0.9, 0.4, 0.7]), [0.0, 0.4, 0.0]);
        assert_eq!(night_pixel([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
        assert_eq!(night_tint(), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn night_vision_toggles() {
        let mut l = Loadout::default();
        assert!(!l.night);
        l.toggle_night();
        assert!(l.night);
        l.toggle_night();
        assert!(!l.night);
    }

    #[test]
    fn zooming_narrows_the_field_by_the_tangent() {
        assert_eq!(zoomed_fov(90.0, 1.0), 90.0);
        let z = zoomed_fov(90.0, 6.0);
        assert!((z - 2.0 * (1.0f32 / 6.0).atan().to_degrees()).abs() < 1e-3 && z < 20.0, "{z}");
        assert!(zoomed_fov(90.0, 12.0) < zoomed_fov(90.0, 6.0));
    }

    #[test]
    fn the_sensor_shows_heartbeats_within_its_range_nearest_first_in_the_carriers_frame() {
        // Facing +z (map): ahead is +z, right is +x
        let (f, r) = ([0.0, 1.0], [1.0, 0.0]);
        let targets = [([300.0, 0.0, 400.0], true), ([0.0, 0.0, 1900.0], false), ([0.0, 0.0, 2100.0], true), ([-100.0, 0.0, -100.0], true)];
        let got = blips([0.0; 3], f, r, &targets, SENSOR_RANGE);
        assert_eq!(got.len(), 3, "the one at 21 m is out of range: {got:?}");
        assert!(got.windows(2).all(|w| w[0].dist <= w[1].dist));
        assert_eq!((got[0].right, got[0].ahead, got[0].hostile), (-100.0, -100.0, true), "behind and to the left");
        assert_eq!((got[1].right, got[1].ahead, got[1].dist, got[1].hostile), (300.0, 400.0, 500.0, true));
        assert!(!got[2].hostile, "a hostage");
        assert!(blips([0.0; 3], f, r, &targets, 100.0).is_empty());
    }

    const MDF: &str = "x\n// stuff\n12\t// Number of mission objective objects\n\"Disarm Bomb\"\n\"bomb\"\n\"tm01_suit_bomb_open.mso\"\n100 200 300\n0 0 0 1\n0\n\n\"Plant Bug\"\n\"phone\"\n\"phone.mso\"\n-5.5 6 7\n0 0 0 1\n0\n\n\"Switch\"\n\"Switch\"\n\"s.mso\"\n1 2 3\n0 0 0 1\n0\n";

    #[test]
    fn a_difficulty_file_lists_its_objective_objects() {
        let text = MDF.replace("12\t//", "3\t//");
        let o = parse_objects(&text);
        assert_eq!(o.len(), 3);
        assert_eq!((o[0].action.as_str(), o[0].name.as_str(), o[0].model.as_str(), o[0].pos), ("Disarm Bomb", "bomb", "tm01_suit_bomb_open.mso", [100.0, 200.0, 300.0]));
        assert_eq!(o[1].pos, [-5.5, 6.0, 7.0]);
        assert_eq!(o[0].needs(), Some(ItemKind::DemolitionsKit));
        assert_eq!(o[1].needs(), Some(ItemKind::ElectronicsKit));
        assert!(parse_objects("0\t// Number of mission objective objects\n").is_empty());
        assert!(parse_objects("no objects here").is_empty());
    }

    #[test]
    fn a_switch_names_the_objects_it_is_linked_to() {
        let text = "3 // Number of mission objective objects\n\"Disarm Bomb\"\n\"Mine1\"\n\"landmine.mso\"\n1 2 3\n0 0 0 1\n0\n\"Switch\"\n\"Switch4\"\n\"mineswitch.mso\"\n4 5 6\n0 0.7 0 -0.7\n2\n\"Mine5\"\n\"Mine6\"\n\"Plant Bug\"\n\"Phone\"\n\"p.mso\"\n7 8 9\n0 0 0 1\n0\n";
        let o = parse_objects(text);
        assert_eq!(o.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["Mine1", "Switch4", "Phone"]);
        assert_eq!(o[1].linked, ["Mine5", "Mine6"]);
        assert_eq!(o[2].pos, [7.0, 8.0, 9.0], "the record after a linked one is read from the right line");
    }

    #[test]
    fn an_objects_work_takes_the_minimum_time_of_its_mso() {
        let mut o = parse_objects(&MDF.replace("12\t//", "1\t//")).remove(0);
        assert_eq!(o.seconds(), 6.0, "ours, with no file");
        o.minimum = Some(8.0);
        assert_eq!(o.seconds(), 8.0);
        o.minimum = Some(0.0);
        assert!(o.seconds() > 0.0 && o.seconds() < 0.5, "no time is a moment");
        // The game's own: CL15's capsule says 6, its computer 4, its alarm switch nothing
        let cl15 = std::path::Path::new("data/mission/CL15_ASLMED.mdf");
        if !cl15.exists() {
            return;
        }
        let objects = read_objects(cl15);
        let by = |name: &str| objects.iter().find(|o| o.name == name).unwrap();
        assert_eq!(by("BombB").seconds(), 6.0);
        assert_eq!(by("Computer").seconds(), 4.0);
        assert_eq!(by("Alarm1").minimum, Some(0.0));
        // Not the table's 6 s for every bomb: CL10's drum bomb takes 8, and its switch is linked to it
        let cl10 = read_objects(std::path::Path::new("data/mission/CL10_HRCMED.mdf"));
        assert_eq!(cl10.iter().find(|o| o.name == "bomb").map(|o| o.minimum), Some(Some(8.0)));
        assert_eq!(cl10.iter().find(|o| o.name == "switch").unwrap().linked, ["bomb"]);
    }

    #[test]
    fn the_data_missions_objects_read() {
        let dir = std::path::Path::new("data/mission");
        let Ok(text) = std::fs::read(dir.join("RM13Med.mdf")) else { return };
        let o = parse_objects(&String::from_utf8_lossy(&text));
        assert!(!o.is_empty());
        assert!(o.iter().any(|o| o.name == "ElectricalPanel" && o.action == "Place Explosives"), "{o:?}");
        assert!(o.iter().any(|o| o.action == "Disarm Bomb" && o.model == "landmine.mso"));
        assert_eq!(o.len(), 12, "every object of the file reads, the linked names too");
        let switch = o.iter().find(|o| o.name == "Switch4").unwrap();
        assert_eq!(switch.linked, ["Mine7", "Mine8"]);
        assert!(o.iter().all(|o| o.pos[0] > 1000.0), "{o:?}");
    }

    #[test]
    fn a_timed_action_finishes_after_its_time() {
        let mut h = Hold { target: Target::Object(0), elapsed: 0.0, duration: 6.0 };
        assert!(!h.advance(2.0));
        assert!((h.progress() - 1.0 / 3.0).abs() < 1e-6);
        assert!(!h.advance(3.9));
        assert!(h.advance(0.2));
        assert_eq!(h.progress(), 1.0);
    }

    #[test]
    fn a_claymore_trips_in_its_cone_and_a_mine_in_its_ring() {
        let clay = Placed { kind: ChargeKind::Claymore, pos: [0.0, 0.0, 0.0], facing: [0.0, 0.0, 1.0], door: None, by: 0, record: "claymore".to_string() };
        assert!(clay.trips([0.0, 0.0, 300.0]));
        assert!(clay.trips([250.0, 0.0, 300.0]), "within 60 degrees");
        assert!(!clay.trips([0.0, 0.0, -300.0]), "behind it");
        assert!(!clay.trips([0.0, 0.0, 600.0]), "out of reach");
        let mine = Placed { kind: ChargeKind::Proximity, ..clay.clone() };
        assert!(mine.trips([0.0, 0.0, -200.0]) && !mine.trips([0.0, 0.0, 300.0]));
        let c4 = Placed { kind: ChargeKind::C4, ..clay };
        assert!(!c4.trips([0.0, 0.0, 10.0]), "C4 waits for its owner");
    }

    #[test]
    fn every_kit_preset_names_files_that_read_as_gadgets() {
        let dir = std::path::Path::new("data/kit");
        for p in KitPreset::ALL {
            assert_eq!(KitPreset::from_name(p.name()), Some(p));
            if dir.join("ex_c4.eq").exists() {
                let got = crate::equipment::read_items(dir, &p.kit());
                assert_eq!(got.len(), p.kit().len(), "{}: every file is a gadget", p.name());
            }
        }
        assert_eq!(KitPreset::from_name("nothing"), None);
    }

    #[test]
    fn a_named_object_is_done_when_all_of_that_name_are() {
        let mut g = Gadgets { objects: parse_objects(&MDF.replace("12\t//", "3\t//")), ..Gadgets::default() };
        assert!(!g.object_done("bomb") && !g.object_done("nothing"));
        g.objects[0].done = true;
        assert!(g.object_done("BOMB"));
    }
}
