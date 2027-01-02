//! Runs console commands, and holds the key bindings and settings.
//!
//! Each line is parsed once into what it does. A binding stores that parsed form, so a key
//! press is just a match. Commands that act on the game, such as reload or restart, come back
//! as a `ClientCommand` for the game to carry out.

use std::fmt::Write;

use crate::binds::{Action, DEFAULT_BINDS, Holds, Input, PLAN_KEYS, PRESETS};
use crate::command::{quote, tokenize};
use crate::cvar::{Cvar, CvarId, Cvars, Value};
use crate::sim::squad::Command as SquadCommand;

/// A command the game carries out, not the console
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientCommand {
    ToggleCrouch,
    Use,
    Reload,
    Gun,
    Grenade,
    FireMode,
    Arm(crate::sim::arms::Preset),
    /// The same kit for each of the player's teammates
    ArmTeam(crate::sim::arms::Preset),
    /// Grenades from the kit files, for the player or (true) for each of the player's teammates
    Gear(crate::sim::arms::GearPreset, bool),
    /// Gadgets from the kit files (see `gadget.rs`), for the player or (true) for each of the
    /// player's teammates
    Kit(crate::gadget::KitPreset, bool),
    /// Take out the next gadget (the inventory's second item), or put it away
    Item,
    Primary,
    Secondary,
    Item1,
    Item2,
    NextItem,
    /// Night vision on or off
    Night,
    AutoAim,
    /// The sniper mode button: a scope's or the binoculars' next zoom step
    Zoom,
    /// One step up the zoom list, stopping at its last (`zoom in`)
    ZoomIn,
    /// One step down the zoom list, stopping at its first (`zoom out`)
    ZoomOut,
    /// Set off the charges put down
    Detonate,
    /// Lock the door ahead, for the lockpick to open
    LockDoor,
    /// Put a remote heartbeat sensor down where the player stands
    Puck,
    /// Hide the room the player stands in from heartbeat sensors
    QuietRoom,
    Cull,
    View,
    FreeFly,
    Dump,
    /// Stops the game, or starts it again
    Pause,
    /// The game's speed: twice as fast, half as fast, or its own again
    Speed(SpeedStep),
    /// STATUS DISPLAY: the results so far
    Status,
    /// Hides the reticle, or shows it again
    Reticle,
    Restart,
    Clip,
    Mark,
    WriteConfig,
    /// An order to the player's teammates
    Squad(SquadCommand),
    /// The point the nav mesh's debug view finds a way to from the player's feet, in map units;
    /// None clears it
    NavGoal(Option<[i32; 3]>),
    /// The map windows: the full-screen map, the scale, the member each watches
    Map(crate::map_view::MapOrder),
    /// The cheat words, typed alone (see `cheats`)
    Cheats(crate::cheats::Line),
}

/// A step of the game's speed, as `speed` takes it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeedStep {
    Double,
    Half,
    Normal,
}

impl SpeedStep {
    const ALL: [(SpeedStep, &'static str, &'static str); 3] = [(SpeedStep::Double, "double", "speed double"), (SpeedStep::Half, "half", "speed half"), (SpeedStep::Normal, "normal", "speed normal")];

    fn from_word(word: &str) -> Option<SpeedStep> {
        Self::ALL.iter().find(|s| s.1.eq_ignore_ascii_case(word)).map(|s| s.0)
    }

    fn line(self) -> &'static str {
        Self::ALL.iter().find(|s| s.0 == self).map_or("speed normal", |s| s.2)
    }
}

/// What a key does. It is resolved when the key is bound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Hold(Action),
    Client(ClientCommand),
    Toggle(CvarId),
    Set(CvarId, Value),
    Query(CvarId),
    /// A step of the 3D view's size level, taken when the key is pressed
    ViewSize(crate::viewport::Step),
    /// A page of the strip, taken when the key is pressed
    ActionBar(crate::strip::page::BarPage),
    BindList,
    CvarList,
    Help,
}

#[derive(Clone, PartialEq)]
pub struct Bindings {
    keys: [Option<Target>; Input::COUNT],
    // The planning map's keys, a table of their own: each key's place in PLAN_KEYS
    plan: [Option<u8>; Input::COUNT],
}

impl Default for Bindings {
    fn default() -> Self {
        Bindings { keys: [None; Input::COUNT], plan: [None; Input::COUNT] }
    }
}

impl Bindings {
    /// The planning map's keys
    pub fn plan_keys(&self) -> Vec<(Input, u8)> {
        Input::ALL.iter().filter_map(|&i| self.plan[i as usize].map(|n| (i, n))).collect()
    }

    pub fn get(&self, input: Input) -> Option<Target> {
        self.keys[input as usize]
    }

    // In key order
    pub fn iter(&self) -> impl Iterator<Item = (Input, Target)> {
        Input::ALL.iter().filter_map(|&i| self.keys[i as usize].map(|t| (i, t)))
    }

    fn set(&mut self, input: Input, target: Target) -> Result<(), String> {
        if let Some(why) = input.reserved() {
            return Err(why.to_string());
        }
        if input.is_wheel() && matches!(target, Target::Hold(_)) {
            return Err(format!("{} cannot hold an action: a wheel has no release", input.name()));
        }
        self.keys[input as usize] = Some(target);
        Ok(())
    }

    // Returns whether the key was bound
    fn remove(&mut self, input: Input) -> Result<bool, String> {
        if let Some(why) = input.reserved() {
            return Err(why.to_string());
        }
        Ok(self.keys[input as usize].take().is_some())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Does {
    Bind,
    Unbind,
    BindDefaults,
    BindPreset,
    BindList,
    CvarList,
    Help,
    PlanBind,
    Toggle,
    Squad,
    Team,
    GoCode,
    Arm,
    Gear,
    Kit,
    NavGoal,
    ViewSize,
    Speed,
    ActionBar,
    Map,
    Client(ClientCommand),
}

struct Command {
    name: &'static str,
    usage: &'static str,
    about: &'static str,
    does: Does,
}

const fn local(name: &'static str, usage: &'static str, about: &'static str, does: Does) -> Command {
    Command { name, usage, about, does }
}

const fn client(name: &'static str, about: &'static str, which: ClientCommand) -> Command {
    Command { name, usage: name, about, does: Does::Client(which) }
}

const COMMANDS: &[Command] = &[
    local("bind", "bind KEY [TARGET]", "bind a key to a held action or a command, or show its binding", Does::Bind),
    local("unbind", "unbind KEY", "remove a key's binding", Does::Unbind),
    local("planbind", "planbind KEY ACTION|none", "give a key of the planning map an action of its own: turnleft, turnright, forward, back, left, right, zoomin, zoomout, up, down, tiltup, tiltdown, view3d or delete", Does::PlanBind),
    local("bindlist", "bindlist", "list the bindings", Does::BindList),
    local("binddefaults", "binddefaults", "restore the built-in bindings and leave the settings alone", Does::BindDefaults),
    local("bindpreset", "bindpreset [NAME]", "list the binding presets, or restore the built-in bindings and then set a preset's keys over them (the settings are left alone; the bindings are saved as the changes from the built-in ones)", Does::BindPreset),
    local("help", "help [NAME]", "list what there is, or describe one thing", Does::Help),
    local("cvarlist", "cvarlist", "list the settings and their values", Does::CvarList),
    local("toggle", "toggle NAME", "flip a 0/1 setting, or step a choice to the next value", Does::Toggle),
    local("arm", "arm [team] mp5|shotgun|sniper|pistol|file <weapon>", "give yourself a kit: a primary and a secondary, the first in the hand (file: one weapon file of data/kit, as in arm file pw_m4; arm team ...: give it to each of your teammates instead)", Does::Arm),
    local("navgoal", "navgoal x,y,z|off", "set the point the nav mesh view (r_navmesh 2, with tactical_maps) finds a way to from your feet, in map units as the F2 dump gives them, or clear it", Does::NavGoal),
    local("gear", "gear [team] flash|frag|smoke|mixed", "give yourself grenades from the kit files: the first type is taken out by the grenade key, which steps on to the next (gear team ...: give them to each of your teammates instead)", Does::Gear),
    local("squad", "squad hold|regroup|go|next|smart|fallin|select", "order the teammates: hold or move on, fall in on you, or go to where you look; take over the next living one; or the smart command (what the crosshair is on decides: select a teammate, stack up at a door, go to a floor point, or fall in), fall in, or select the teammate it is on", Does::Squad),
    local("team", "team hold|follow|roe|speed|flash|frag|breach|snipe|cover|defend|deactivate|download|camera|explosives|bug|disarmbomb|disarmgun|next|prev|status|holdcontrol|snipercontrol|skip|search|searchcareful|searchstop [blue|red|green|gold|others|all]", "give your team its orders: hold in place or move on, keep to you or run its plan, cycle its mode (assault, infiltrate, recon, escort) or its speed (blitz, normal, cautious); flashbang or frag the room, breach the door, snipe, cover or defend the point where you look; work the nearest mission object of that kind within 5 m of the team's leader (deactivate security, download files, place camera, explosives, plant bug, disarm bomb or gun); take over the next or previous team's leader; report what each team is doing; flip hold control or sniper control (the snipers' hold fire / fire at will); skip the waypoint being gone to; or have your teammates search the level room by room (the first leads, and they say when none is left), carefully (the same for now), or stop and hold; a search order followed by a team's colour, others (every team but yours) or all is for those teams instead, which share the level between them", Does::Team),
    local("gocode", "gocode a|b|c|d", "give go code Alpha, Bravo, Charlie or Delta: the teams that wait for it go on", Does::GoCode),
    local("viewsize", "viewsize bigger|smaller|1..10", "make the 3D view one size level bigger or smaller (the original's Expand and Shrink Cinema Window), or set its level, 1 to 10: level 9 is the whole window with the map and the ammo in its corners, level 10 the whole window alone", Does::ViewSize),
    local("map", "map [zoomin|zoomout|watchnext|close]", "open the map on the whole screen, or close it (the original's Toggle Map Fullscreen); zoom every map window in or out (Map Zoom In, Map Zoom Out); each map window watches the next member of its team (Watch Next Member in Map); or close the full map", Does::Map),
    local("actionbar", "actionbar maps|orders", "show the strip's page of the teams' maps (the original's Toggle Action Bar Maps Mode), or its orders page (Orders Mode): again, back to the member page", Does::ActionBar),
    client("writeconfig", "save the bindings and saved settings", ClientCommand::WriteConfig),
    client("togglecrouch", "crouch, or stand if crouched", ClientCommand::ToggleCrouch),
    client("use", "use the door or item in front", ClientCommand::Use),
    client("reload", "reload the weapon", ClientCommand::Reload),
    client("gun", "take out the gun, or with it out, the other gun", ClientCommand::Gun),
    client("primary", "select the primary weapon", ClientCommand::Primary),
    client("secondary", "select the secondary weapon", ClientCommand::Secondary),
    client("item1", "select inventory item 1", ClientCommand::Item1),
    client("item2", "select inventory item 2", ClientCommand::Item2),
    client("nextitem", "select the next weapon or item carried", ClientCommand::NextItem),
    client("firemode", "set the gun to its next way of firing: single, burst or auto", ClientCommand::FireMode),
    client("grenade", "take out the grenade, or with one out, the next kind", ClientCommand::Grenade),
    client("item", "take out the next gadget (sensor, kit, charge, binoculars), or put it away", ClientCommand::Item),
    client("nightvision", "night vision on or off", ClientCommand::Night),
    client("autoaim", "auto-targeting on or off for the man you play (the original's Toggle Auto Aim); the saved option stays", ClientCommand::AutoAim),
    Command { name: "zoom", usage: "zoom [in|out]", about: "a scope's or the binoculars' next zoom step; zoom in and zoom out go one step up or down the list and stop at its ends", does: Does::Client(ClientCommand::Zoom) },
    client("detonate", "set off the charges you put down", ClientCommand::Detonate),
    client("lockdoor", "lock the door ahead (the data has no locks: for the lockpick)", ClientCommand::LockDoor),
    local("kit", "kit [team] sensor|demo|elec|lock|breach|c4|claymore|mine|remote|jammer|decoy|binoc|all", "give yourself gadgets from the kit files: the item key takes them out (kit team ...: give them to each of your teammates instead)", Does::Kit),
    client("puck", "put a remote heartbeat sensor down where you stand (a lab command: it takes none from what he carries)", ClientCommand::Puck),
    client("quietroom", "hide the room you stand in from heartbeat sensors, as a mission's room flags do (a lab command)", ClientCommand::QuietRoom),
    client("cull", "turn visibility culling on or off", ClientCommand::Cull),
    client("view", "change the view: third person, or the watch view; in a replay on to a camera left standing", ClientCommand::View),
    client("freefly", "switch between playing and free-fly", ClientCommand::FreeFly),
    client("dump", "dump debug state", ClientCommand::Dump),
    client("pause", "stop the game, or start it again (alone only)", ClientCommand::Pause),
    local("speed", "speed double|half|normal", "make the game run twice as fast, half as fast, or at its own speed again (alone only)", Does::Speed),
    client("status", "open STATUS DISPLAY, the results so far (alone only)", ClientCommand::Status),
    client("reticle", "hide the reticle, or show it again", ClientCommand::Reticle),
    client("restart", "restart the client", ClientCommand::Restart),
    client("clip", "capture a clip", ClientCommand::Clip),
    client("mark", "mark the recording", ClientCommand::Mark),
];

fn find_command(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name.eq_ignore_ascii_case(name))
}

/// Whether `text` is a command a key can be bound to, as a bind line writes it: a held action
/// (`+forward`), a command of the game (`use`, `reload`), or an order (`squad hold`)
pub fn is_bindable(text: &str) -> bool {
    match text.split_whitespace().collect::<Vec<_>>()[..] {
        ["squad", what] => SquadCommand::from_name(what).is_some(),
        ["team", what] => SquadCommand::of_team(what).is_some_and(|c| !matches!(c, SquadCommand::GoCode(_))),
        ["team", what, who] => SquadCommand::of_team_for(what, who).is_some(),
        ["gocode", what] => SquadCommand::of_go_code(what).is_some(),
        ["toggle", _] => true,
        ["viewsize", what] => view_step(what).is_some(),
        ["speed", what] => SpeedStep::from_word(what).is_some(),
        ["actionbar", what] => crate::strip::page::BarPage::from_name(what).is_some(),
        ["map"] => true,
        ["zoom", what] => zoom_word(what).is_some(),
        ["map", what] => crate::map_view::MapOrder::from_word(Some(what)).is_some(),
        [one] => Action::from_name(one).is_some() || find_command(one).is_some_and(|c| matches!(c.does, Does::Client(_))),
        _ => false,
    }
}

/// What `zoom` takes after it: `in` or `out`, one step up or down the zoom list
fn zoom_word(word: &str) -> Option<ClientCommand> {
    match word.to_ascii_lowercase().as_str() {
        "in" => Some(ClientCommand::ZoomIn),
        "out" => Some(ClientCommand::ZoomOut),
        _ => None,
    }
}

/// What `viewsize` takes: bigger, smaller, or a level from 1 to 10
fn view_step(what: &str) -> Option<crate::viewport::Step> {
    use crate::viewport::{Step, MAX_LEVEL, MIN_LEVEL};
    match what.to_ascii_lowercase().as_str() {
        "bigger" => Some(Step::Bigger),
        "smaller" => Some(Step::Smaller),
        n => n.parse::<u8>().ok().filter(|l| (MIN_LEVEL..=MAX_LEVEL).contains(l)).map(Step::To),
    }
}

/// A point written `x,y,z` in map units, each rounded to the unit
fn nav_point(text: &str) -> Option<[i32; 3]> {
    let parts: Vec<f32> = text.split(',').map(|v| v.trim().parse::<f32>().ok().filter(|v| v.is_finite())).collect::<Option<_>>()?;
    let [x, y, z] = parts[..] else { return None };
    Some([x, y, z].map(|v| v.round() as i32))
}

fn client_name(which: ClientCommand) -> &'static str {
    match which {
        ClientCommand::ZoomIn => return "zoom in",
        ClientCommand::ZoomOut => return "zoom out",
        _ => {}
    }
    if let ClientCommand::Squad(order) = which {
        return order.line();
    }
    if let ClientCommand::Arm(kit) | ClientCommand::ArmTeam(kit) = which {
        return kit.line();
    }
    if let ClientCommand::NavGoal(_) = which {
        return "navgoal";
    }
    if let ClientCommand::Map(order) = which {
        return order.line();
    }
    if let ClientCommand::Speed(step) = which {
        return step.line();
    }
    COMMANDS.iter().find(|c| c.does == Does::Client(which)).expect("every client command is in the table").name
}

// A parsed console line
enum Line<'a> {
    PlanBind(Input, Option<u8>),
    Run(Target),
    Bind(Input, Target),
    ShowBind(Input),
    Unbind(Input),
    BindDefaults,
    BindPreset(Option<&'a str>),
    HelpOn(&'a str),
}

// The first lines of a saved config
// Settings an older config may still name: their lines load without a word
const RETIRED_SETTINGS: &[&str] = &["death_tint", "start_mode_rifle", "start_mode_smg", "start_mode_shotgun", "start_mode_pistol"];

const CONFIG_HEADER: &str = "// The bindings and settings that differ from the defaults.\n\
    // Saving rewrites this file, so comments added here are lost.\n";

pub struct Console<T> {
    cvars: Cvars<T>,
    binds: Bindings,
    // The bindings install_defaults made, to save only what differs from them
    defaults: Bindings,
    holds: Holds,
    // The keys that are down. A key only acts when freshly pressed.
    down: [bool; Input::COUNT],
}

impl<T> Default for Console<T> {
    fn default() -> Self {
        Console { cvars: Cvars::default(), binds: Bindings::default(), defaults: Bindings::default(), holds: Holds::default(), down: [false; Input::COUNT] }
    }
}

impl<T> Console<T> {
    // Panics if the name is already a command or an action
    pub fn add_cvar(&mut self, cvar: Cvar<T>) -> CvarId {
        assert!(find_command(cvar.name).is_none() && Action::from_name(cvar.name).is_none(), "cvar {:?} clashes with a command", cvar.name);
        self.cvars.register(cvar)
    }

    pub fn cvars(&self) -> &Cvars<T> {
        &self.cvars
    }

    pub fn bindings(&self) -> &Bindings {
        &self.binds
    }

    // The keys and buttons bound to a command, as a bind line writes it ("squad hold", "use",
    // "+forward"), in key order
    pub fn inputs_for(&self, command: &str) -> Vec<Input> {
        let want = command.split_whitespace().collect::<Vec<_>>().join(" ");
        self.binds.iter().filter(|(_, target)| self.target_text(*target).eq_ignore_ascii_case(&want)).map(|(input, _)| input).collect()
    }

    // Installs the default bindings. Register the cvars first, since some bindings use them.
    pub fn install_defaults(&mut self, t: &mut T, out: &mut Vec<String>) {
        self.binds = Bindings::default();
        self.holds.release_inputs();
        for (n, (_, input)) in PLAN_KEYS.iter().enumerate() {
            self.binds.plan[*input as usize] = Some(n as u8);
        }
        for line in DEFAULT_BINDS {
            let tokens = tokenize(line).expect("default binding lines are well formed");
            if let Err(e) = self.parse(t, &tokens).and_then(|l| self.perform(t, l, out)) {
                out.push(format!("default {line:?}: {e}"));
            }
        }
        self.defaults = self.binds.clone();
    }

    // Writes the bindings and saved settings that differ from their defaults, as lines that
    // load back to the same state. Bindings come in key order, then settings in the order they
    // were added.
    pub fn config(&self, t: &mut T) -> String {
        let mut text = String::from(CONFIG_HEADER);
        for &input in Input::ALL {
            let now = self.binds.get(input);
            if now == self.defaults.get(input) {
                continue;
            }
            // Writing to a String cannot fail
            let _ = match now {
                Some(target) => writeln!(text, "{}", self.bind_line(input, target)),
                None => writeln!(text, "unbind {}", input.name()),
            };
        }
        for &input in Input::ALL {
            let now = self.binds.plan[input as usize];
            if now != self.defaults.plan[input as usize] {
                let act = now.and_then(|n| PLAN_KEYS.get(n as usize)).map_or("none", |(name, _)| name);
                // Writing to a String cannot fail
                let _ = writeln!(text, "planbind {} {act}", input.name());
            }
        }
        for c in self.cvars.iter().filter(|c| c.archived) {
            let now = c.current(t);
            if now != c.default() {
                let _ = writeln!(text, "{} {}", c.name, quote(&now.to_string()));
            }
        }
        text
    }

    // Every setting's value now, to put them back with `restore`: a test run keeps what a card changes
    // from reaching the next card, or the player's config file
    pub fn snapshot(&self, t: &mut T) -> Vec<(CvarId, Value)> {
        let ids: Vec<CvarId> = self.cvars.iter().filter_map(|c| self.cvars.find(c.name)).collect();
        ids.into_iter().map(|id| (id, self.cvars.get(id).current(t))).collect()
    }

    // The bindings now, to put back with `restore_bindings`: a test run keeps what a card binds
    // from reaching the next card, or the player's config file
    pub fn bindings_snapshot(&self) -> Bindings {
        self.binds.clone()
    }

    // Puts the bindings back as `bindings_snapshot` had them. Returns whether any had changed; the
    // keys held then are let go, so each needs a fresh press.
    pub fn restore_bindings(&mut self, saved: &Bindings) -> bool {
        if self.binds == *saved {
            return false;
        }
        self.binds = saved.clone();
        self.let_go();
        true
    }

    // Puts the settings back as `snapshot` had them. Returns the names of those that had changed.
    pub fn restore(&self, t: &mut T, saved: &[(CvarId, Value)], out: &mut Vec<String>) -> Vec<&'static str> {
        let mut changed = Vec::new();
        for &(id, value) in saved {
            if self.cvars.get(id).current(t) != value && self.cvars.set(id, t, value, out).is_ok() {
                changed.push(self.cvars.get(id).name);
            }
        }
        changed
    }

    // Runs a line typed at the prompt. Its output goes to out.
    pub fn run(&mut self, t: &mut T, line: &str, out: &mut Vec<String>) -> Option<ClientCommand> {
        let tokens = match tokenize(line) {
            Ok(tokens) if tokens.is_empty() => return None,
            Ok(tokens) => tokens,
            Err(e) => {
                out.push(e);
                return None;
            }
        };
        // A line that starts with a cheat word is a line of them: every
        // cheat word in it counts, whatever else it holds
        if tokens.first().is_some_and(|w| crate::cheats::Code::of_word(w).is_some()) {
            return Some(ClientCommand::Cheats(crate::cheats::Line::of_words(tokens.iter().map(|w| w.as_str()))));
        }
        match self.parse(t, &tokens).and_then(|l| self.perform(t, l, out)) {
            Ok(client) => client,
            Err(e) => {
                out.push(e);
                None
            }
        }
    }

    // Runs a config file. It may only bind keys and set values. Each error goes to out with its
    // file and line. Loading goes on after an error.
    pub fn load(&mut self, t: &mut T, text: &str, file_name: &str, out: &mut Vec<String>) {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        // Settings that became another are read as that one
        let text = crate::config::take_over(text);
        for (i, line) in text.lines().enumerate() {
            let result = tokenize(line).and_then(|tokens| {
                if tokens.is_empty() {
                    return Ok(());
                }
                // A setting dropped since an older save: its line is skipped, with no complaint
                if RETIRED_SETTINGS.contains(&tokens[0].as_str()) {
                    return Ok(());
                }
                match self.parse(t, &tokens)? {
                    l @ (Line::Bind(..) | Line::Unbind(_) | Line::PlanBind(..) | Line::BindDefaults | Line::Run(Target::Set(..))) => self.perform(t, l, out).map(|_| ()),
                    Line::ShowBind(_) => Err("bind needs a target in a config file".to_string()),
                    Line::Run(Target::Query(id)) => Err(format!("\"{}\" needs a value in a config file", self.cvars.get(id).name)),
                    Line::Run(Target::Hold(a)) => Err(format!("{} is a held action: use bind KEY {}", a.name(), a.name())),
                    _ => Err(format!("\"{}\" cannot be used in a config file", tokens[0])),
                }
            });
            if let Err(e) = result {
                out.push(format!("{file_name}:{}: {e}", i + 1));
            }
        }
    }

    // Runs the binding of a key that went down. A key already down does nothing. So a key
    // rebound while held needs a fresh press. Each wheel step counts, since the wheel has no
    // release.
    pub fn press(&mut self, t: &mut T, input: Input, out: &mut Vec<String>) -> Option<ClientCommand> {
        if !input.is_wheel() {
            if self.down[input as usize] {
                return None;
            }
            self.down[input as usize] = true;
        }
        match self.binds.get(input)? {
            Target::Hold(action) => {
                self.holds.press(input, action);
                None
            }
            target => self.run_target(t, target, out).unwrap_or_else(|e| {
                out.push(e);
                None
            }),
        }
    }

    /// Whether `input` is down as far as the console knows: a press of it does nothing until it is let go
    pub fn held(&self, input: Input) -> bool {
        !input.is_wheel() && self.down[input as usize]
    }

    pub fn release(&mut self, input: Input) {
        self.down[input as usize] = false;
        self.holds.release(input);
    }

    // Releases every key, as when the window loses focus. Each key then needs a fresh press.
    // Script holds stay.
    pub fn let_go(&mut self) {
        self.down = [false; Input::COUNT];
        self.holds.release_inputs();
    }

    pub fn down(&self, action: Action) -> bool {
        self.holds.down(action)
    }

    pub fn script(&mut self, action: Action, on: bool) {
        self.holds.script(action, on);
    }

    // The target as written in a bind line
    pub fn target_text(&self, target: Target) -> String {
        match target {
            Target::Hold(a) => a.name().to_string(),
            Target::Client(ClientCommand::Arm(crate::sim::arms::Preset::File(stem))) => format!("arm file {}", stem.as_str()),
            Target::Client(ClientCommand::NavGoal(Some([x, y, z]))) => format!("navgoal {x},{y},{z}"),
            Target::Client(ClientCommand::NavGoal(None)) => "navgoal off".to_string(),
            Target::Client(which) => client_name(which).to_string(),
            Target::Toggle(id) => format!("toggle {}", self.cvars.get(id).name),
            Target::Set(id, value) => format!("{} {value}", self.cvars.get(id).name),
            Target::Query(id) => self.cvars.get(id).name.to_string(),
            Target::ViewSize(crate::viewport::Step::Bigger) => "viewsize bigger".to_string(),
            Target::ViewSize(crate::viewport::Step::Smaller) => "viewsize smaller".to_string(),
            Target::ViewSize(crate::viewport::Step::To(level)) => format!("viewsize {level}"),
            Target::ActionBar(page) => format!("actionbar {}", page.name()),
            Target::BindList => "bindlist".to_string(),
            Target::CvarList => "cvarlist".to_string(),
            Target::Help => "help".to_string(),
        }
    }

    pub fn bind_line(&self, input: Input, target: Target) -> String {
        format!("bind {} {}", input.name(), quote(&self.target_text(target)))
    }

    // Parses and checks a line without changing anything
    fn parse<'a>(&self, t: &T, tokens: &'a [String]) -> Result<Line<'a>, String> {
        let (first, args) = (tokens[0].as_str(), &tokens[1..]);
        if let Some(cmd) = find_command(first) {
            let key = |text: &str| Input::from_name(text).ok_or_else(|| format!("unknown key \"{text}\": see help for the key names"));
            return Ok(match (cmd.does, args) {
                (Does::Bind, [k]) => Line::ShowBind(key(k)?),
                (Does::Bind, [k, target]) => Line::Bind(key(k)?, self.parse_target(t, target)?),
                (Does::Bind, [_, _, _, ..]) => return Err("too many arguments: put the command in quotes, as in bind K \"toggle r_sky\"".to_string()),
                (Does::Unbind, [k]) => Line::Unbind(key(k)?),
                (Does::BindDefaults, []) => Line::BindDefaults,
                (Does::PlanBind, [k, act]) => {
                    let n = PLAN_KEYS.iter().position(|(name, _)| name.eq_ignore_ascii_case(act));
                    if n.is_none() && !act.eq_ignore_ascii_case("none") {
                        return Err(format!("no planning key \"{act}\""));
                    }
                    Line::PlanBind(key(k)?, n.map(|n| n as u8))
                }
                (Does::BindPreset, []) => Line::BindPreset(None),
                (Does::BindPreset, [name]) => Line::BindPreset(Some(name)),
                (Does::BindList, []) => Line::Run(Target::BindList),
                (Does::CvarList, []) => Line::Run(Target::CvarList),
                (Does::Help, []) => Line::Run(Target::Help),
                (Does::Help, [name]) => Line::HelpOn(name),
                (Does::Toggle, [name]) => {
                    let id = self.cvars.find(name).ok_or_else(|| format!("unknown cvar \"{name}\""))?;
                    self.cvars.check_toggle(id)?;
                    Line::Run(Target::Toggle(id))
                }
                (Does::ViewSize, [what]) => match view_step(what) {
                    Some(step) => Line::Run(Target::ViewSize(step)),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Speed, [what]) => match SpeedStep::from_word(what) {
                    Some(step) => Line::Run(Target::Client(ClientCommand::Speed(step))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::ActionBar, [what]) => match crate::strip::page::BarPage::from_name(what) {
                    Some(page) => Line::Run(Target::ActionBar(page)),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Map, []) => Line::Run(Target::Client(ClientCommand::Map(crate::map_view::MapOrder::Toggle))),
                (Does::Map, [word]) => match crate::map_view::MapOrder::from_word(Some(word)) {
                    Some(order) => Line::Run(Target::Client(ClientCommand::Map(order))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Client(which), []) => Line::Run(Target::Client(which)),
                (Does::Client(ClientCommand::Zoom), [word]) => match zoom_word(word) {
                    Some(step) => Line::Run(Target::Client(step)),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Arm, [word, name]) if word == "file" => match crate::sim::arms::Stem::new(name) {
                    Some(stem) => Line::Run(Target::Client(ClientCommand::Arm(crate::sim::arms::Preset::File(stem)))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Arm, [kit]) => match crate::sim::arms::Preset::from_name(kit) {
                    Some(kit) => Line::Run(Target::Client(ClientCommand::Arm(kit))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Arm, [team, kit]) if team == "team" => match crate::sim::arms::Preset::from_name(kit).filter(|k| !matches!(k, crate::sim::arms::Preset::File(_))) {
                    Some(kit) => Line::Run(Target::Client(ClientCommand::ArmTeam(kit))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::NavGoal, [word]) if word.eq_ignore_ascii_case("off") => Line::Run(Target::Client(ClientCommand::NavGoal(None))),
                (Does::NavGoal, [point]) => match nav_point(point) {
                    Some(at) => Line::Run(Target::Client(ClientCommand::NavGoal(Some(at)))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Gear, [kit]) => match crate::sim::arms::GearPreset::from_name(kit) {
                    Some(kit) => Line::Run(Target::Client(ClientCommand::Gear(kit, false))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Gear, [team, kit]) if team == "team" => match crate::sim::arms::GearPreset::from_name(kit) {
                    Some(kit) => Line::Run(Target::Client(ClientCommand::Gear(kit, true))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Kit, [kit]) => match crate::gadget::KitPreset::from_name(kit) {
                    Some(kit) => Line::Run(Target::Client(ClientCommand::Kit(kit, false))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Kit, [team, kit]) if team == "team" => match crate::gadget::KitPreset::from_name(kit) {
                    Some(kit) => Line::Run(Target::Client(ClientCommand::Kit(kit, true))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Squad, [order]) => match SquadCommand::from_name(order) {
                    Some(order) => Line::Run(Target::Client(ClientCommand::Squad(order))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::Team, [order]) => match SquadCommand::of_team(order).filter(|c| !matches!(c, SquadCommand::GoCode(_))) {
                    Some(order) => Line::Run(Target::Client(ClientCommand::Squad(order))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                // A search order for a team named by its colour, the other teams, or all
                (Does::Team, [order, who]) => match SquadCommand::of_team_for(order, who) {
                    Some(order) => Line::Run(Target::Client(ClientCommand::Squad(order))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                (Does::GoCode, [code]) => match SquadCommand::of_go_code(code) {
                    Some(order) => Line::Run(Target::Client(ClientCommand::Squad(order))),
                    None => return Err(format!("usage: {}", cmd.usage)),
                },
                _ => return Err(format!("usage: {}", cmd.usage)),
            });
        }
        if let Some(id) = self.cvars.find(first) {
            return match args {
                [] => Ok(Line::Run(Target::Query(id))),
                [value] => Ok(Line::Run(Target::Set(id, self.cvars.parse(id, t, value)?))),
                _ => Err(format!("usage: {} [VALUE]", self.cvars.get(id).name)),
            };
        }
        match Action::from_name(first) {
            Some(a) if args.is_empty() => Ok(Line::Run(Target::Hold(a))),
            Some(a) => Err(format!("{} takes no arguments", a.name())),
            None => Err(format!("unknown command \"{first}\"")),
        }
    }

    // A key can run any line except one that changes the bindings
    fn parse_target(&self, t: &T, text: &str) -> Result<Target, String> {
        let tokens = tokenize(text)?;
        if tokens.is_empty() {
            return Err("the target is empty".to_string());
        }
        match self.parse(t, &tokens)? {
            Line::Run(target) => Ok(target),
            _ => Err(format!("\"{}\" cannot be bound to a key", tokens[0])),
        }
    }

    fn perform(&mut self, t: &mut T, line: Line, out: &mut Vec<String>) -> Result<Option<ClientCommand>, String> {
        match line {
            Line::Run(target) => return self.run_target(t, target, out),
            Line::Bind(input, target) => {
                self.binds.set(input, target)?;
                // A held key's old action ends now. The new binding starts on the next press.
                self.holds.release(input);
            }
            Line::ShowBind(input) => out.push(match self.binds.get(input) {
                Some(target) => self.bind_line(input, target),
                None => format!("{} is not bound", input.name()),
            }),
            Line::Unbind(input) => {
                if !self.binds.remove(input)? {
                    out.push(format!("{} is not bound", input.name()));
                }
                self.holds.release(input);
            }
            Line::BindDefaults => self.install_defaults(t, out),
            Line::PlanBind(input, act) => {
                if let Some(why) = input.reserved() {
                    return Err(why.to_string());
                }
                self.binds.plan[input as usize] = act;
            }
            Line::BindPreset(None) => {
                out.extend(PRESETS.iter().map(|p| format!("{} - {}", p.name, p.about)));
            }
            Line::BindPreset(Some(name)) => {
                let preset = PRESETS.iter().find(|p| p.name.eq_ignore_ascii_case(name)).ok_or_else(|| format!("no preset \"{name}\": {}", PRESETS.iter().map(|p| p.name).collect::<Vec<_>>().join(", ")))?;
                self.install_defaults(t, out);
                for line in preset.lines {
                    let tokens = tokenize(line).expect("preset lines are well formed");
                    if let Err(e) = self.parse(t, &tokens).and_then(|l| self.perform(t, l, out)) {
                        out.push(format!("preset {line:?}: {e}"));
                    }
                }
                out.push(format!("bindings: {}", preset.name));
            }
            Line::HelpOn(name) => self.help_on(t, name, out)?,
        }
        Ok(None)
    }

    fn run_target(&self, t: &mut T, target: Target, out: &mut Vec<String>) -> Result<Option<ClientCommand>, String> {
        match target {
            Target::Hold(a) => out.push(format!("{} is held while a key is down, so it needs a key: bind UPARROW {}", a.name(), a.name())),
            Target::Client(which) => return Ok(Some(which)),
            Target::Toggle(id) => self.cvars.toggle(id, t, out)?,
            Target::Set(id, value) => self.cvars.set(id, t, value, out)?,
            Target::Query(id) => out.push(self.cvars.query(id, t)),
            Target::ViewSize(step) => {
                let id = self.cvars.find("view_level").ok_or_else(|| "there is no view_level setting".to_string())?;
                let Value::Int(stored) = self.cvars.get(id).current(t) else { return Ok(None) };
                let level = crate::viewport::step_level(crate::viewport::level_of_setting(stored), step);
                self.cvars.set(id, t, Value::Int(crate::viewport::setting_of_level(level)), out)?;
            }
            Target::ActionBar(page) => {
                let id = self.cvars.find("action_page").ok_or_else(|| "there is no action_page setting".to_string())?;
                let Value::Int(shown) = self.cvars.get(id).current(t) else { return Ok(None) };
                if let Some(next) = page.press(shown) {
                    self.cvars.set(id, t, Value::Int(next), out)?;
                }
            }
            Target::BindList => out.extend(self.binds.iter().map(|(i, tg)| self.bind_line(i, tg))),
            Target::CvarList => self.cvar_lines(t, "", out),
            Target::Help => self.help(t, out),
        }
        Ok(None)
    }

    fn cvar_lines(&self, t: &mut T, indent: &str, out: &mut Vec<String>) {
        for c in self.cvars.iter() {
            let saved = if c.archived { " (saved)" } else { "" };
            out.push(format!("{indent}{} \"{}\"{saved} - {}", c.name, c.current(t), c.description));
        }
    }

    fn help(&self, t: &mut T, out: &mut Vec<String>) {
        out.push("Commands:".to_string());
        out.extend(COMMANDS.iter().map(|c| format!("  {} - {}", c.usage, c.about)));
        out.push("Held actions, as in bind UPARROW +forward:".to_string());
        out.push(Action::ALL.iter().fold(String::from(" "), |line, a| line + " " + a.name()));
        out.push("Keys, in any case:".to_string());
        out.extend(Input::ALL.chunks(12).map(|keys| keys.iter().fold(String::from(" "), |line, i| line + " " + i.name())));
        out.push("Settings: NAME shows one, NAME VALUE changes it.".to_string());
        self.cvar_lines(t, "  ", out);
    }

    fn help_on(&self, t: &mut T, name: &str, out: &mut Vec<String>) -> Result<(), String> {
        if let Some(c) = find_command(name) {
            out.push(format!("{} - {}", c.usage, c.about));
        } else if let Some(a) = Action::from_name(name) {
            out.push(format!("{} - held while its key is down. Use bind KEY {}", a.name(), a.name()));
        } else if let Some(id) = self.cvars.find(name) {
            let c = self.cvars.get(id);
            let saved = if c.archived { ", saved" } else { "" };
            let now = c.current(t);
            out.push(format!("{} [VALUE] - {}", c.name, c.description));
            out.push(format!("  now \"{now}\", default \"{}\", accepts {}{saved}", c.default(), c.accepts(t)));
        } else if let Some(i) = Input::from_name(name) {
            let bound = self.binds.get(i).map_or_else(|| "nothing".to_string(), |tg| quote(&self.target_text(tg)));
            out.push(format!("{} is a key, bound to {bound}", i.name()));
        } else {
            return Err(format!("no help for \"{name}\""));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Game {
        textured: bool,
        sky: bool,
        lagmeter: bool,
        portals: bool,
        spritemode: usize,
        rooms: bool,
        collisions: bool,
        cam3p_left: bool,
        hitboxes: bool,
        blink: bool,
        sensitivity: f32,
        levels: usize,
        planlevel: usize,
        rooms_cleared: u32,
    }

    fn flag(c: &mut Console<Game>, name: &'static str, get: fn(&mut Game) -> &mut bool) {
        c.add_cvar(Cvar::bool(name, "a debug toggle", false, get));
    }

    #[test]
    fn the_planning_maps_keys_are_bound_saved_and_restored_apart_from_the_games() {
        let (mut c, mut g) = console();
        let mut out = Vec::new();
        c.run(&mut g, "planbind I forward", &mut out);
        c.run(&mut g, "planbind W none", &mut out);
        assert_eq!(out, Vec::<String>::new());
        let saved = c.config(&mut g);
        assert!(saved.contains("planbind I forward\n") && saved.contains("planbind W none\n"), "{saved}");
        let (mut again, mut g2) = console();
        again.load(&mut g2, &saved, "config.cfg", &mut out);
        assert_eq!(out, Vec::<String>::new());
        assert_eq!(again.bindings().plan_keys(), c.bindings().plan_keys());
        again.run(&mut g2, "binddefaults", &mut out);
        assert!(!again.config(&mut g2).contains("planbind"));
    }

    #[test]
    fn a_line_of_the_originals_cheat_words_comes_back_as_one_command() {
        use crate::cheats::{Code, Line as Words};
        let (mut c, mut g) = console();
        let mut out = Vec::new();
        let said = c.run(&mut g, "TeamGod nonsense 1-900", &mut out);
        assert_eq!(said, Some(ClientCommand::Cheats(Words::of_words(["teamgod", "1-900"]))));
        assert!(out.is_empty(), "the game prints their messages");
        let Some(ClientCommand::Cheats(line)) = said else { unreachable!() };
        assert!(line.has(Code::TeamGod) && line.has(Code::HeavyBreathing));
        // A command that merely mentions a word is still that command
        assert_eq!(c.run(&mut g, "bind F1 reload", &mut out), None);
        assert!(c.run(&mut g, "help", &mut out).is_none());
    }

    #[test]
    fn a_snapshot_puts_every_changed_setting_back() {
        let (mut c, mut g) = console();
        let mut out = Vec::new();
        let saved = c.snapshot(&mut g);
        let before = c.config(&mut g);
        c.run(&mut g, "r_textured 1", &mut out);
        c.run(&mut g, "r_spritemode 2", &mut out);
        assert!(g.textured && g.spritemode == 2);
        let changed = c.restore(&mut g, &saved, &mut out);
        assert!(!g.textured && g.spritemode == 0, "both back as they were");
        assert_eq!(changed.len(), 2);
        assert!(c.restore(&mut g, &saved, &mut out).is_empty(), "nothing left to put back");
        // What the config would save is what it was: nothing from the card
        assert_eq!(c.config(&mut g), before);
    }

    #[test]
    fn a_bindings_snapshot_puts_a_cards_binds_back() {
        let (mut c, mut g) = console();
        let mut out = Vec::new();
        let saved = c.bindings_snapshot();
        let before = c.config(&mut g);
        c.run(&mut g, "bind KPSTAR \"map zoomin\"", &mut out);
        c.run(&mut g, "unbind W", &mut out);
        assert!(c.bindings().get(Input::KpStar).is_some() && c.bindings().get(Input::W).is_none(), "{out:?}");
        assert!(c.restore_bindings(&saved), "they had changed");
        assert!(c.bindings().get(Input::KpStar).is_none() && c.bindings().get(Input::W).is_some(), "both back as they were");
        assert!(!c.restore_bindings(&saved), "nothing left to put back");
        // What the config would save is what it was: nothing from the card
        assert_eq!(c.config(&mut g), before);
    }

    fn console() -> (Console<Game>, Game) {
        let mut c = Console::default();
        flag(&mut c, "r_textured", |g| &mut g.textured);
        flag(&mut c, "r_sky", |g| &mut g.sky);
        flag(&mut c, "cl_lagmeter", |g| &mut g.lagmeter);
        flag(&mut c, "r_portals", |g| &mut g.portals);
        c.add_cvar(Cvar::int("r_spritemode", "how sprites draw", 0, |_| 3, |g: &mut Game| &mut g.spritemode).on_change(|g| Some(format!("sprite mode {}", g.spritemode))));
        c.add_cvar(Cvar::bool("r_rooms", "room debug", false, |g: &mut Game| &mut g.rooms).on_change(|g| {
            g.rooms_cleared += 1;
            None
        }));
        flag(&mut c, "r_collisions", |g| &mut g.collisions);
        flag(&mut c, "cam3p_left", |g| &mut g.cam3p_left);
        flag(&mut c, "r_hitboxes", |g| &mut g.hitboxes);
        flag(&mut c, "r_blink", |g| &mut g.blink);
        c.add_cvar(Cvar::float("sensitivity", "degrees per cursor unit", 0.1, (0.0, 10.0), true, |g: &mut Game| &mut g.sensitivity).archived().original());
        c.add_cvar(Cvar::int("r_planlevel", "the planning level", 0, |g: &Game| g.levels, |g: &mut Game| &mut g.planlevel));
        let mut g = Game { sensitivity: 0.1, ..Game::default() };
        let mut out = Vec::new();
        c.install_defaults(&mut g, &mut out);
        assert!(out.is_empty(), "{out:?}");
        (c, g)
    }

    fn run(c: &mut Console<Game>, g: &mut Game, line: &str) -> (Vec<String>, Option<ClientCommand>) {
        let mut out = Vec::new();
        let client = c.run(g, line, &mut out);
        (out, client)
    }

    fn say(c: &mut Console<Game>, g: &mut Game, line: &str) -> String {
        run(c, g, line).0.join("\n")
    }

    fn press(c: &mut Console<Game>, g: &mut Game, input: Input) -> Option<ClientCommand> {
        c.press(g, input, &mut Vec::new())
    }

    fn load(c: &mut Console<Game>, g: &mut Game, text: &str, file_name: &str) -> Vec<String> {
        let mut out = Vec::new();
        c.load(g, text, file_name, &mut out);
        out
    }

    fn bound(c: &Console<Game>, key: Input) -> Option<String> {
        c.bindings().get(key).map(|t| c.target_text(t))
    }

    #[test]
    fn every_default_binding_validates() {
        let (c, _) = console();
        assert_eq!(c.bindings().iter().count(), DEFAULT_BINDS.len());
        assert_eq!(bound(&c, Input::W).as_deref(), Some("+forward"));
        assert_eq!(bound(&c, Input::F10).as_deref(), Some("toggle r_textured"));
        assert_eq!(bound(&c, Input::F6).as_deref(), Some("restart"));
    }

    #[test]
    fn names_ignore_case_and_print_canonical() {
        let (mut c, mut g) = console();
        assert!(run(&mut c, &mut g, "bind uparrow +FORWARD").0.is_empty());
        assert_eq!(bound(&c, Input::UpArrow).as_deref(), Some("+forward"));
        run(&mut c, &mut g, "BIND f9 \"TOGGLE R_SKY\"");
        assert_eq!(bound(&c, Input::F9).as_deref(), Some("toggle r_sky"));
        run(&mut c, &mut g, "SENSITIVITY 0.5");
        assert_eq!(g.sensitivity, 0.5);
        run(&mut c, &mut g, "bind f8 \"sensitivity 0.25\"");
        assert_eq!(bound(&c, Input::F8).as_deref(), Some("sensitivity 0.25"));
        assert_eq!(run(&mut c, &mut g, "MARK").1, Some(ClientCommand::Mark));
    }

    #[test]
    fn bind_shows_and_unbind_removes() {
        let (mut c, mut g) = console();
        assert_eq!(say(&mut c, &mut g, "bind w"), "bind W +forward");
        assert_eq!(say(&mut c, &mut g, "bind F10"), "bind F10 \"toggle r_textured\"");
        assert_eq!(say(&mut c, &mut g, "bind F12"), "F12 is not bound");
        assert!(run(&mut c, &mut g, "unbind w").0.is_empty());
        assert_eq!(bound(&c, Input::W), None);
        assert_eq!(say(&mut c, &mut g, "unbind w"), "W is not bound");
    }

    #[test]
    fn bindlist_is_stable_and_binddefaults_leaves_cvars() {
        let (mut c, mut g) = console();
        let first = run(&mut c, &mut g, "bindlist").0;
        assert_eq!(first.len(), DEFAULT_BINDS.len());
        assert_eq!(first[0], "bind A +moveleft");
        assert_eq!(first, run(&mut c, &mut g, "bindlist").0);
        run(&mut c, &mut g, "unbind w");
        run(&mut c, &mut g, "bind F9 use");
        run(&mut c, &mut g, "sensitivity 2");
        run(&mut c, &mut g, "r_sky 1");
        assert!(run(&mut c, &mut g, "binddefaults").0.is_empty());
        assert_eq!(run(&mut c, &mut g, "bindlist").0, first);
        assert_eq!(g.sensitivity, 2.0);
        assert!(g.sky);
    }

    #[test]
    fn help_and_cvarlist() {
        let (mut c, mut g) = console();
        let all = say(&mut c, &mut g, "help");
        for word in ["bind KEY [TARGET]", "+forward", "UPARROW", "sensitivity", "writeconfig"] {
            assert!(all.contains(word), "{word}");
        }
        assert!(say(&mut c, &mut g, "help bind").contains("bind KEY"));
        assert!(say(&mut c, &mut g, "help +attack").contains("held"));
        assert!(say(&mut c, &mut g, "help sensitivity").contains("degrees per cursor unit"));
        assert!(say(&mut c, &mut g, "help w").contains("+forward"));
        assert!(say(&mut c, &mut g, "help nonsense").contains("no help"));
        let list = run(&mut c, &mut g, "cvarlist").0;
        assert_eq!(list.len(), 12);
        assert!(list.iter().any(|l| l.starts_with("sensitivity \"0.1\" (saved)")));
    }

    #[test]
    fn query_and_set_cvars() {
        let (mut c, mut g) = console();
        let q = say(&mut c, &mut g, "sensitivity");
        assert!(q.contains("\"0.1\"") && q.contains("default") && q.contains("degrees"));
        run(&mut c, &mut g, "sensitivity 0.25");
        assert_eq!(g.sensitivity, 0.25);
        run(&mut c, &mut g, "r_rooms 1");
        assert_eq!(g.rooms_cleared, 1);
    }

    #[test]
    fn toggle_flips_and_wraps() {
        let (mut c, mut g) = console();
        run(&mut c, &mut g, "toggle r_sky");
        assert!(g.sky);
        run(&mut c, &mut g, "toggle r_sky");
        assert!(!g.sky);
        for expect in [1, 2, 0] {
            let said = say(&mut c, &mut g, "toggle r_spritemode");
            assert_eq!(g.spritemode, expect);
            assert_eq!(said, format!("sprite mode {expect}"));
        }
        assert!(say(&mut c, &mut g, "toggle sensitivity").contains("cannot be toggled"));
        assert_eq!(g.sensitivity, 0.1);
    }

    #[test]
    fn int_with_no_choices_refuses() {
        let (mut c, mut g) = console();
        assert!(say(&mut c, &mut g, "r_planlevel 0").contains("nothing"));
        assert!(say(&mut c, &mut g, "toggle r_planlevel").contains("nothing"));
        g.levels = 2;
        run(&mut c, &mut g, "toggle r_planlevel");
        run(&mut c, &mut g, "toggle r_planlevel");
        assert_eq!(g.planlevel, 0);
        assert!(run(&mut c, &mut g, "bind F9 \"toggle r_planlevel\"").0.is_empty());
        // The bound value was valid when bound, but not anymore
        run(&mut c, &mut g, "bind F10 \"r_planlevel 1\"");
        g.levels = 1;
        let mut out = Vec::new();
        c.press(&mut g, Input::F10, &mut out);
        assert_eq!(g.planlevel, 0);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn a_binding_to_a_planning_level_loads_on_a_map_without_it() {
        let (mut c, mut g) = console();
        assert!(load(&mut c, &mut g, "bind F10 \"r_planlevel 1\"\n", "config.cfg").is_empty());
        assert!(c.config(&mut g).contains("bind F10 \"r_planlevel 1\""));
        let mut out = Vec::new();
        c.press(&mut g, Input::F10, &mut out);
        assert!(out[0].contains("cannot be"), "{out:?}");
        // On a map with two levels the same key works
        g.levels = 2;
        c.release(Input::F10);
        c.press(&mut g, Input::F10, &mut out);
        assert_eq!(g.planlevel, 1);
    }

    #[test]
    fn bad_input_changes_nothing() {
        let (mut c, mut g) = console();
        let before = run(&mut c, &mut g, "bindlist").0;
        let cases = [
            "bind",
            "bind W +forward extra",
            "bind F9 toggle r_sky",
            "bind NOSUCHKEY use",
            "bind F9 nosuchcommand",
            "bind F9 \"toggle nosuchcvar\"",
            "bind F9 \"toggle sensitivity\"",
            "bind F9 \"toggle\"",
            "bind F9 \"use now\"",
            "bind F9 \"sensitivity NaN\"",
            "bind F9 \"sensitivity 20\"",
            "bind F9 \"bind F10 use\"",
            "bind F9 \"unbind W\"",
            "bind F9 \"binddefaults\"",
            "bind F9 \"help bind\"",
            "bind F9 \"+forward 1\"",
            "bind F9 \"\"",
            "bind F9 \"unterminated",
            "bind ESCAPE use",
            "bind GRAVE +forward",
            "unbind ESCAPE",
            "unbind GRAVE",
            "unbind",
            "unbind NOSUCHKEY",
            "bind MWHEELUP +attack",
            "bind MWHEELDOWN +forward",
            "sensitivity NaN",
            "sensitivity inf",
            "sensitivity -inf",
            "sensitivity 1e999",
            "sensitivity 0",
            "sensitivity 11",
            "sensitivity 1 2",
            "r_sky maybe",
            "r_spritemode 3",
            "toggle",
            "toggle r_sky r_sky",
            "toggle nosuch",
            "use now",
            "help a b",
            "bindlist x",
            "nosuchcommand",
            "\"unterminated",
        ];
        for case in cases {
            let (out, client) = run(&mut c, &mut g, case);
            assert!(client.is_none() && !out.is_empty(), "{case}");
        }
        assert_eq!(run(&mut c, &mut g, "bindlist").0, before);
        assert_eq!(g.sensitivity, 0.1);
        assert!(!g.sky && g.spritemode == 0 && !g.rooms);
        assert_eq!(g.rooms_cleared, 0);
    }

    #[test]
    fn wheel_takes_commands() {
        let (mut c, mut g) = console();
        assert!(run(&mut c, &mut g, "bind MWHEELUP \"toggle r_sky\"").0.is_empty());
        press(&mut c, &mut g, Input::WheelUp);
        assert!(g.sky);
    }

    #[test]
    fn two_keys_hold_one_action() {
        let (mut c, mut g) = console();
        run(&mut c, &mut g, "bind UPARROW +forward");
        press(&mut c, &mut g, Input::W);
        press(&mut c, &mut g, Input::UpArrow);
        assert!(c.down(Action::Forward));
        c.release(Input::W);
        assert!(c.down(Action::Forward));
        c.release(Input::UpArrow);
        assert!(!c.down(Action::Forward));
    }

    #[test]
    fn rebinding_a_held_key_ends_its_hold() {
        let (mut c, mut g) = console();
        run(&mut c, &mut g, "bind UPARROW +forward");
        press(&mut c, &mut g, Input::W);
        press(&mut c, &mut g, Input::UpArrow);
        run(&mut c, &mut g, "bind W +back");
        // Rebinding ended W's hold. Only the arrow still holds forward.
        assert!(c.down(Action::Forward));
        c.release(Input::UpArrow);
        assert!(!c.down(Action::Forward));
        // Releasing W does nothing now. The next press uses the new binding.
        c.release(Input::W);
        assert!(!c.down(Action::Back));
        press(&mut c, &mut g, Input::W);
        assert!(c.down(Action::Back));
        run(&mut c, &mut g, "unbind W");
        assert!(!c.down(Action::Back));
    }

    #[test]
    fn other_keys_survive_a_rebind() {
        let (mut c, mut g) = console();
        run(&mut c, &mut g, "bind UPARROW +forward");
        press(&mut c, &mut g, Input::W);
        press(&mut c, &mut g, Input::UpArrow);
        run(&mut c, &mut g, "unbind W");
        assert!(c.down(Action::Forward));
        run(&mut c, &mut g, "unbind UPARROW");
        assert!(!c.down(Action::Forward));
    }

    #[test]
    fn pressing_a_command_runs_it() {
        let (mut c, mut g) = console();
        assert_eq!(press(&mut c, &mut g, Input::R), Some(ClientCommand::Reload));
        press(&mut c, &mut g, Input::F10);
        assert!(g.textured);
        run(&mut c, &mut g, "bind F8 \"sensitivity 0.15\"");
        press(&mut c, &mut g, Input::F8);
        assert_eq!(g.sensitivity, 0.15);
        let mut out = Vec::new();
        assert_eq!(c.press(&mut g, Input::F12, &mut out), None);
        assert!(out.is_empty());
    }

    #[test]
    fn a_key_acts_on_a_fresh_press_only() {
        let (mut c, mut g) = console();
        press(&mut c, &mut g, Input::F10);
        press(&mut c, &mut g, Input::F10);
        assert!(g.textured);
        c.release(Input::F10);
        press(&mut c, &mut g, Input::F10);
        assert!(!g.textured);
        // W was rebound while held, so the new binding waits for a fresh press
        press(&mut c, &mut g, Input::W);
        run(&mut c, &mut g, "bind W +back");
        press(&mut c, &mut g, Input::W);
        assert!(!c.down(Action::Back));
        c.release(Input::W);
        press(&mut c, &mut g, Input::W);
        assert!(c.down(Action::Back));
        // A wheel has no release, so each step counts
        run(&mut c, &mut g, "bind MWHEELUP \"toggle r_sky\"");
        press(&mut c, &mut g, Input::WheelUp);
        press(&mut c, &mut g, Input::WheelUp);
        assert!(!g.sky);
    }

    #[test]
    fn let_go_needs_a_fresh_press() {
        let (mut c, mut g) = console();
        press(&mut c, &mut g, Input::W);
        c.script(Action::Attack, true);
        c.let_go();
        assert!(!c.down(Action::Forward) && c.down(Action::Attack));
        // Even if the release never arrives, the next press counts
        press(&mut c, &mut g, Input::W);
        assert!(c.down(Action::Forward));
    }

    #[test]
    fn load_skips_a_byte_order_mark() {
        let (mut c, mut g) = console();
        assert!(load(&mut c, &mut g, "\u{feff}sensitivity 0.3\n", "config.cfg").is_empty());
        assert_eq!(g.sensitivity, 0.3);
    }

    #[test]
    fn bare_held_action_needs_a_key() {
        let (mut c, mut g) = console();
        let (out, client) = run(&mut c, &mut g, "+forward");
        let said = out.join("\n");
        assert!(said.contains("needs a key") && said.contains("bind UPARROW +forward"));
        assert!(!c.down(Action::Forward));
        assert!(client.is_none());
    }

    #[test]
    fn client_commands_come_back() {
        let (mut c, mut g) = console();
        assert_eq!(run(&mut c, &mut g, "restart"), (vec![], Some(ClientCommand::Restart)));
        assert_eq!(run(&mut c, &mut g, "writeconfig").1, Some(ClientCommand::WriteConfig));
        assert!(run(&mut c, &mut g, "restart now").1.is_none());
    }

    #[test]
    fn load_applies_bindings_and_values() {
        let (mut c, mut g) = console();
        let errors = load(&mut c, &mut g, "// my config\nunbind W\nbind UPARROW +forward\nsensitivity 0.3\n\nbind F12 \"toggle r_sky\"\nbinddefaults\nbind X use\n", "config.cfg");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(g.sensitivity, 0.3);
        assert_eq!(bound(&c, Input::W).as_deref(), Some("+forward"));
        assert_eq!(bound(&c, Input::X).as_deref(), Some("use"));
        assert_eq!(bound(&c, Input::F12), None);
    }

    #[test]
    fn load_skips_a_retired_setting_quietly() {
        let (mut c, mut g) = console();
        let errors = load(&mut c, &mut g, "death_tint 1\nsensitivity 0.4\n", "config.cfg");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(g.sensitivity, 0.4);
        // Typed in the console it is still unknown
        assert_eq!(run(&mut c, &mut g, "death_tint 1").0, vec!["unknown command \"death_tint\"".to_string()]);
    }

    #[test]
    fn load_refuses_interactive_commands() {
        let (mut c, mut g) = console();
        let errors = load(&mut c, &mut g, "sensitivity 0.2\nwriteconfig\nrestart\nhelp\ntoggle r_sky\nsensitivity\nuse\nbind W\n+forward\nfoo\n", "config.cfg");
        assert_eq!(errors.len(), 9, "{errors:?}");
        assert!(errors[0].starts_with("config.cfg:2: ") && errors[0].contains("writeconfig"));
        assert!(errors[1].starts_with("config.cfg:3: ") && errors[1].contains("restart"));
        assert_eq!(errors[8], "config.cfg:10: unknown command \"foo\"");
        assert_eq!(g.sensitivity, 0.2);
        assert!(!g.sky);
    }

    #[test]
    fn a_bad_line_does_not_stop_the_others() {
        let (mut c, mut g) = console();
        let errors = load(&mut c, &mut g, "bind F9 use\nbind F10 nosuchcommand\nbind F11 reload\n", "c.cfg");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("c.cfg:2: "));
        assert_eq!(bound(&c, Input::F9).as_deref(), Some("use"));
        assert_eq!(bound(&c, Input::F11).as_deref(), Some("reload"));
        let errors = load(&mut c, &mut g, "bind F9 \"oops\nsensitivity NaN\nbind F8 use\n", "c.cfg");
        assert_eq!(errors.len(), 2);
        assert_eq!(bound(&c, Input::F8).as_deref(), Some("use"));
    }

    #[test]
    #[should_panic]
    fn cvar_clashing_with_a_command_is_a_bug() {
        let (mut c, _) = console();
        c.add_cvar(Cvar::bool("restart", "clash", false, |g: &mut Game| &mut g.blink));
    }

    #[test]
    fn a_config_holds_only_the_changes_and_loads_back() {
        let (mut c, mut g) = console();
        assert_eq!(c.config(&mut g), CONFIG_HEADER);
        run(&mut c, &mut g, "bind UPARROW +forward");
        run(&mut c, &mut g, "unbind R");
        run(&mut c, &mut g, "bind K \"sensitivity 0.25\"");
        run(&mut c, &mut g, "bind W +forward");
        run(&mut c, &mut g, "sensitivity 0.2");
        // Only saved settings are written
        run(&mut c, &mut g, "r_sky 1");
        let text = c.config(&mut g);
        assert_eq!(text, format!("{CONFIG_HEADER}bind K \"sensitivity 0.25\"\nunbind R\nbind UPARROW +forward\nsensitivity 0.2\n"));
        let (mut d, mut h) = console();
        assert!(load(&mut d, &mut h, &text, "config.cfg").is_empty());
        assert_eq!(run(&mut d, &mut h, "bindlist").0, run(&mut c, &mut g, "bindlist").0);
        assert_eq!(h.sensitivity, 0.2);
        assert_eq!(d.config(&mut h), text);
        run(&mut c, &mut g, "binddefaults");
        assert_eq!(c.config(&mut g), format!("{CONFIG_HEADER}sensitivity 0.2\n"));
    }

    #[test]
    fn saved_lines_load_back() {
        let (mut c, mut g) = console();
        run(&mut c, &mut g, "bind F9 \"sensitivity 0.25\"");
        run(&mut c, &mut g, "bind F10 sensitivity");
        let lines = run(&mut c, &mut g, "bindlist").0;
        let (mut d, mut h) = console();
        run(&mut d, &mut h, "unbind W");
        run(&mut d, &mut h, "binddefaults");
        assert!(load(&mut d, &mut h, &lines.join("\n"), "x").is_empty());
        assert_eq!(run(&mut d, &mut h, "bindlist").0, lines);
    }
    #[test]
    fn squad_orders_come_back_as_client_commands_and_can_be_bound() {
        let (mut c, mut g) = console();
        for (line, order) in [("squad hold", SquadCommand::Hold), ("SQUAD Regroup", SquadCommand::Regroup), ("squad go", SquadCommand::Go), ("squad next", SquadCommand::Next),
            ("squad smart", SquadCommand::Smart), ("squad fallin", SquadCommand::FallIn), ("squad select", SquadCommand::Select)] {
            assert_eq!(run(&mut c, &mut g, line), (vec![], Some(ClientCommand::Squad(order))));
        }
        assert_eq!(say(&mut c, &mut g, "squad"), "usage: squad hold|regroup|go|next|smart|fallin|select");
        assert_eq!(say(&mut c, &mut g, "squad dance"), "usage: squad hold|regroup|go|next|smart|fallin|select");
        run(&mut c, &mut g, "bind F9 \"squad go\"");
        assert_eq!(bound(&c, Input::F9).as_deref(), Some("squad go"));
        assert_eq!(press(&mut c, &mut g, Input::F9), Some(ClientCommand::Squad(SquadCommand::Go)));
        // It is saved and loaded as the line that was typed
        let text = c.config(&mut g);
        assert!(text.contains("bind F9 \"squad go\"\n"), "{text}");
    }

    #[test]
    fn team_and_go_code_commands_come_back_as_squad_commands_and_can_be_bound() {
        let (mut c, mut g) = console();
        for (line, order) in [("team flash", SquadCommand::TeamFlash), ("team frag", SquadCommand::TeamFrag), ("team breach", SquadCommand::TeamBreach), ("team snipe", SquadCommand::TeamSnipe), ("team snipehere", SquadCommand::TeamSnipeHere),
            ("team cover", SquadCommand::TeamCover), ("team defend", SquadCommand::TeamDefend), ("team deactivate", SquadCommand::TeamObject(1)), ("team download", SquadCommand::TeamObject(2)), ("team camera", SquadCommand::TeamObject(3)),
            ("team explosives", SquadCommand::TeamObject(4)), ("team bug", SquadCommand::TeamObject(5)), ("team disarmbomb", SquadCommand::TeamObject(6)), ("team disarmgun", SquadCommand::TeamObject(7)), ("team hold", SquadCommand::Hold), ("team follow", SquadCommand::TeamFollow), ("team observe", SquadCommand::Observe),
            ("team roe", SquadCommand::TeamRoe), ("team speed", SquadCommand::TeamSpeed), ("team next", SquadCommand::TeamNext), ("team prev", SquadCommand::TeamPrev),
            ("team status", SquadCommand::TeamStatus), ("team holdcontrol", SquadCommand::TeamHoldControl), ("team snipercontrol", SquadCommand::TeamSniperControl), ("gocode a", SquadCommand::GoCode(0)), ("gocode D", SquadCommand::GoCode(3))] {
            assert_eq!(run(&mut c, &mut g, line), (vec![], Some(ClientCommand::Squad(order))), "{line}");
        }
        assert!(say(&mut c, &mut g, "team dance").starts_with("usage: team"));
        assert!(say(&mut c, &mut g, "team a").starts_with("usage: team"));
        assert_eq!(say(&mut c, &mut g, "gocode e"), "usage: gocode a|b|c|d");
        assert!(is_bindable("team flash") && is_bindable("gocode b") && !is_bindable("team dance"));
    }

    #[test]
    fn team_search_words_are_bindable() {
        let (mut c, mut g) = console();
        for (line, order) in [("team search", SquadCommand::TeamSearch), ("team searchcareful", SquadCommand::TeamSearchCareful), ("team searchstop", SquadCommand::TeamSearchStop)] {
            assert_eq!(run(&mut c, &mut g, line), (vec![], Some(ClientCommand::Squad(order))), "{line}");
            assert!(is_bindable(line), "{line}");
            assert_eq!(SquadCommand::from_name(order.name()), Some(order), "{line}");
            assert_eq!(order.line(), line);
        }
        assert!(!is_bindable("team searching"));
    }

    #[test]
    fn a_search_order_names_a_team_by_its_colour_the_others_or_all() {
        use crate::sim::squad::SearchScope;
        let (mut c, mut g) = console();
        for (line, order) in [("team search all", SquadCommand::TeamsSearch(SearchScope::All, false)), ("team search red", SquadCommand::TeamsSearch(SearchScope::Team(1), false)),
            ("team searchcareful others", SquadCommand::TeamsSearch(SearchScope::AllAi, true)), ("team searchstop all", SquadCommand::TeamsSearchStop(SearchScope::All)),
            ("team searchstop gold", SquadCommand::TeamsSearchStop(SearchScope::Team(3))), ("team search blue", SquadCommand::TeamsSearch(SearchScope::Team(0), false))] {
            assert_eq!(run(&mut c, &mut g, line), (vec![], Some(ClientCommand::Squad(order))), "{line}");
            assert!(is_bindable(line), "{line}");
            // Its name is one word, as a scene's replay writes and reads it, and its line is the one typed
            assert_eq!(SquadCommand::from_name(order.name()), Some(order), "{line}");
            assert!(!order.name().contains(' '));
            assert_eq!(order.line(), line);
        }
        // Only the search orders take a team, and only a team the console knows
        assert!(say(&mut c, &mut g, "team search purple").starts_with("usage: team"));
        assert!(say(&mut c, &mut g, "team flash red").starts_with("usage: team"));
        assert!(!is_bindable("team flash all") && !is_bindable("team search purple"));
        // A key bound to it shows the line
        run(&mut c, &mut g, "bind F9 \"team searchstop all\"");
        assert_eq!(bound(&c, Input::F9).as_deref(), Some("team searchstop all"));
    }

    #[test]
    fn all_teams_search_is_on_the_numpad_plus_which_no_bind_set_uses() {
        let (mut c, mut g) = console();
        assert_eq!(press(&mut c, &mut g, Input::KpPlus), Some(ClientCommand::Squad(SquadCommand::TeamsSearch(crate::sim::squad::SearchScope::All, false))));
        c.release(Input::KpPlus);
        // No other line of the built-in bindings, nor of any preset, is on it
        for lines in std::iter::once(crate::binds::DEFAULT_BINDS).chain(crate::binds::PRESETS.iter().map(|p| p.lines)) {
            let on: Vec<&&str> = lines.iter().filter(|l| l.split_whitespace().nth(1).is_some_and(|k| k.eq_ignore_ascii_case("KPPLUS"))).collect();
            assert!(on.len() <= 1 && on.iter().all(|l| l.contains("team search all")), "{on:?}");
        }
    }

    #[test]
    fn the_search_keys_are_bound() {
        let (mut c, mut g) = console();
        // Keys the original's map leaves free: 4 searches, 6 searches carefully, 0 stops
        for (key, order) in [(Input::Kp4, SquadCommand::TeamSearch), (Input::Kp6, SquadCommand::TeamSearchCareful), (Input::Kp0, SquadCommand::TeamSearchStop)] {
            assert_eq!(press(&mut c, &mut g, key), Some(ClientCommand::Squad(order)), "{key:?}");
            c.release(key);
        }
        // The pad's stopgap until the command list has a row: the upper left grip searches
        assert_eq!(press(&mut c, &mut g, Input::PadLGrip1), Some(ClientCommand::Squad(SquadCommand::TeamSearch)));
        c.release(Input::PadLGrip1);
        // and on every pad both shoulder buttons together send every team
        assert_eq!(press(&mut c, &mut g, Input::PadLbRb), Some(ClientCommand::Squad(SquadCommand::TeamsSearch(crate::sim::squad::SearchScope::All, false))));
        c.release(Input::PadLbRb);
        // The keys the original's map uses keep what they were
        assert_eq!(bound(&c, Input::Kp1).as_deref(), Some("team flash"));
        assert_eq!(bound(&c, Input::Kp9).as_deref(), Some("team defend"));
    }

    #[test]
    fn the_smart_command_is_on_the_gestures_of_lb_and_the_forward_mouse_button_and_neither_peeks() {
        let (mut c, mut g) = console();
        for (key, order) in [(Input::PadLbTap, SquadCommand::Smart), (Input::PadLbDouble, SquadCommand::FallIn),
            (Input::Mouse5Tap, SquadCommand::Smart), (Input::Mouse5Double, SquadCommand::FallIn)] {
            assert_eq!(press(&mut c, &mut g, key), Some(ClientCommand::Squad(order)), "{key:?}");
            c.release(key);
        }
        // A hold is for the command list, which is not here yet; and LB and RB no longer peek
        for key in [Input::PadLbHold, Input::Mouse5Hold, Input::PadLb, Input::Mouse5] {
            assert_eq!(bound(&c, key), None, "{key:?}");
        }
        // Peeking is the lean toggle, which holds the peek actions
        assert_eq!(bound(&c, Input::PadLeanL).as_deref(), Some("+peekleft"));
        assert_eq!(bound(&c, Input::PadLeanR).as_deref(), Some("+peekright"));
    }

    #[test]
    fn the_default_keys_and_pad_buttons_give_the_squad_its_orders() {
        let (mut c, mut g) = console();
        // As the original's key map has them: F team hold, / the observer mode; X sends the team where the
        // player looks (not in the original). The pad's d-pad: down holds the team and, held,
        // opens the map; right skips the waypoint and, held, goes to the next team; left is sniper
        // control and, held, the previous team; up is the rules of engagement.
        let orders = [(Input::F, SquadCommand::Hold), (Input::Slash, SquadCommand::Observe), (Input::X, SquadCommand::Go),
            (Input::PadDDown, SquadCommand::Hold),
            (Input::PadDRight, SquadCommand::TeamSkip), (Input::PadDRightHold, SquadCommand::TeamNext),
            (Input::PadDLeft, SquadCommand::TeamSniperControl), (Input::PadDLeftHold, SquadCommand::TeamPrev),
            (Input::PadDUp, SquadCommand::TeamRoe),
            // Taking over the next living member: Tab, and the pad's lower grips
            (Input::Tab, SquadCommand::Next), (Input::PadLGrip2, SquadCommand::Next), (Input::PadRGrip2, SquadCommand::Next)];
        for (key, order) in orders {
            assert_eq!(press(&mut c, &mut g, key), Some(ClientCommand::Squad(order)), "{key:?}");
            c.release(key);
        }
        // Holding the d-pad down opens the map
        assert_eq!(press(&mut c, &mut g, Input::PadDDownHold), Some(ClientCommand::Map(crate::map_view::MapOrder::Toggle)));
        c.release(Input::PadDDownHold);
        // The pad's `...` marks as F2 does
        assert_eq!(press(&mut c, &mut g, Input::PadMisc), Some(ClientCommand::Dump));
        c.release(Input::PadMisc);
        // The debug toggles are on F-keys the original's map leaves free
        assert_eq!(press(&mut c, &mut g, Input::F11), None);
        assert!(g.collisions);
    }

    #[test]
    fn the_five_keys_for_weapons_and_items_have_the_original_keymaps_defaults() {
        let (mut c, mut g) = console();
        let keys = [
            (Input::Num1, ClientCommand::Primary), (Input::Num2, ClientCommand::Secondary), (Input::Num3, ClientCommand::Item1),
            (Input::Num4, ClientCommand::Item2), (Input::N, ClientCommand::NextItem),
        ];
        for (key, command) in keys {
            assert_eq!(press(&mut c, &mut g, key), Some(command), "{key:?}");
            c.release(key);
        }
        // A config saved before holds no old default, so the keys move; a line the player wrote stays
        assert!(!c.config(&mut g).contains("bind "));
        run(&mut c, &mut g, "bind 1 gun");
        assert!(c.config(&mut g).contains("bind 1 gun\n"));
    }

    #[test]
    fn the_default_keys_resolve_to_the_original_keymaps_team_commands() {
        let (mut c, mut g) = console();
        let keys = [
            (Input::PageUp, SquadCommand::TeamPrev), (Input::PageDown, SquadCommand::TeamNext), (Input::F, SquadCommand::Hold),
            (Input::Z, SquadCommand::TeamRoe), (Input::V, SquadCommand::TeamSpeed), (Input::Num7, SquadCommand::TeamStatus),
            (Input::J, SquadCommand::GoCode(0)), (Input::K, SquadCommand::GoCode(1)), (Input::L, SquadCommand::GoCode(2)), (Input::M, SquadCommand::GoCode(3)),
            (Input::Slash, SquadCommand::Observe), (Input::Period, SquadCommand::TeamFollow), (Input::H, SquadCommand::TeamHoldControl), (Input::Y, SquadCommand::TeamSniperControl),
            (Input::Kp1, SquadCommand::TeamFlash), (Input::Kp2, SquadCommand::TeamFrag), (Input::Kp3, SquadCommand::TeamBreach),
            (Input::Kp7, SquadCommand::TeamSnipe), (Input::KpMinus, SquadCommand::TeamSnipeHere), (Input::Kp8, SquadCommand::TeamCover), (Input::Kp9, SquadCommand::TeamDefend),
        ];
        for (key, order) in keys {
            assert_eq!(press(&mut c, &mut g, key), Some(ClientCommand::Squad(order)), "{key:?}");
            c.release(key);
        }
        // Regroup is still there: as fall in, and the pad's down button
        assert_eq!(run(&mut c, &mut g, "squad fallin").1, Some(ClientCommand::Squad(SquadCommand::FallIn)));
        // No default key is bound twice, so no team key takes another's place
        let mut seen = std::collections::HashSet::new();
        for line in crate::binds::DEFAULT_BINDS {
            if let Some(key) = line.strip_prefix("bind ").and_then(|l| l.split_whitespace().next()) {
                assert!(seen.insert(key.to_ascii_uppercase()), "{key} is bound twice");
            }
        }
    }

    #[test]
    fn the_tactical_preset_sets_its_keys_over_the_defaults_and_original_puts_them_back() {
        let (mut c, mut g) = console();
        let before = c.bindings().clone();
        // Listed by name
        let listed = run(&mut c, &mut g, "bindpreset").0;
        assert!(listed.iter().any(|l| l.starts_with("original - ")) && listed.iter().any(|l| l.starts_with("tactical - ")), "{listed:?}");
        let (said, _) = run(&mut c, &mut g, "bindpreset tactical");
        assert_eq!(said, ["bindings: tactical"], "every line of the preset runs");
        // What each key of the layout does here
        for (key, want) in [
            (Input::W, "+forward"), (Input::A, "+moveleft"), (Input::S, "+back"), (Input::D, "+moveright"), (Input::UpArrow, "+forward"),
            (Input::Q, "+peekleft"), (Input::E, "+peekright"), (Input::Mouse1, "+attack"), (Input::Mouse2, "+speed"), (Input::LeftShift, "+walk"),
            (Input::Z, "reload"), (Input::R, "squad hold"), (Input::B, "firemode"), (Input::C, "togglecrouch"), (Input::X, "togglecrouch"),
            (Input::F, "team roe"), (Input::T, "team snipercontrol"), (Input::N, "team skip"), (Input::Space, "use"),
            (Input::J, "gocode a"), (Input::K, "gocode b"), (Input::L, "gocode c"), (Input::Num5, "nightvision"),
            (Input::PageUp, "team next"), (Input::PageDown, "team prev"), (Input::End, "squad next"), (Input::Num7, "squad next"), (Input::Num8, "team status"),
            // What was on keys the layout uses moved to keys it leaves empty
            (Input::Insert, "detonate"), (Input::I, "team speed"), (Input::P, "team holdcontrol"), (Input::Kp5, "squad go"),
        ] {
            assert_eq!(bound(&c, key).as_deref(), Some(want), "{key:?}");
        }
        // Keys the layout gives to what the game has not are quiet
        for key in [Input::Tab, Input::G, Input::H, Input::Y, Input::V] {
            assert_eq!(bound(&c, key), None, "{key:?}");
        }
        // A preset changes the bindings and is saved as the changes from the built-in ones
        let text = c.config(&mut g);
        assert!(text.contains("bind MOUSE2 +speed\n") && text.contains("bind R \"squad hold\"\n") && text.contains("unbind TAB\n"), "{text}");
        // A key it leaves alone is not in the file; the built-in map comes back whole
        assert!(!text.contains("bind W "), "{text}");
        assert_eq!(say(&mut c, &mut g, "bindpreset nothing"), "no preset \"nothing\": original, tactical");
        assert_eq!(run(&mut c, &mut g, "bindpreset original").0, ["bindings: original"]);
        assert_eq!(c.bindings().iter().collect::<Vec<_>>(), before.iter().collect::<Vec<_>>());
        assert!(!c.config(&mut g).contains("bind "));
        // A preset is not a key's job, and not a config file's
        assert!(say(&mut c, &mut g, "bind K bindpreset").contains("cannot be bound"));
    }

    #[test]
    fn the_built_in_bindings_have_the_waypoint_skip_on_the_pad_and_the_mouses_forward_button_has_the_smart_command() {
        let (mut c, mut g) = console();
        // N is the original's key for the next weapon or item
        assert_eq!(bound(&c, Input::PadDRight).as_deref(), Some("team skip"));
        assert_eq!(bound(&c, Input::Mouse5Tap).as_deref(), Some("squad smart"));
    }

    #[test]
    fn the_mouse_wheel_zooms_in_and_out_in_every_layout_and_can_be_rebound() {
        for preset in ["original", "tactical"] {
            let (mut c, mut g) = console();
            run(&mut c, &mut g, &format!("bindpreset {preset}"));
            assert_eq!(press(&mut c, &mut g, Input::WheelUp), Some(ClientCommand::ZoomIn), "{preset}");
            c.release(Input::WheelUp);
            assert_eq!(press(&mut c, &mut g, Input::WheelDown), Some(ClientCommand::ZoomOut), "{preset}");
            c.release(Input::WheelDown);
        }
        let (mut c, mut g) = console();
        run(&mut c, &mut g, "bind MWHEELUP zoom");
        assert_eq!(press(&mut c, &mut g, Input::WheelUp), Some(ClientCommand::Zoom), "rebindable");
        assert_eq!(run(&mut c, &mut g, "zoom in").1, Some(ClientCommand::ZoomIn));
        assert_eq!(run(&mut c, &mut g, "zoom out").1, Some(ClientCommand::ZoomOut));
    }

    #[test]
    fn the_pads_guns_and_equipment_are_on_y_and_the_right_bumper() {
        let (mut c, mut g) = console();
        for (key, want) in [(Input::PadY, ClientCommand::Gun), (Input::PadYHold, ClientCommand::Item), (Input::PadRb, ClientCommand::Grenade), (Input::PadRGrip1, ClientCommand::Grenade), (Input::PadDUpHold, ClientCommand::Night)] {
            assert_eq!(press(&mut c, &mut g, key), Some(want), "{key:?}");
            c.release(key);
        }
    }

    #[test]
    fn arm_file_gives_one_weapon_file_of_the_kit_and_a_bind_keeps_its_name() {
        use crate::sim::arms::{Preset, Stem};
        let (mut c, mut g) = console();
        let want = Preset::File(Stem::new("pw_m4").unwrap());
        assert_eq!(run(&mut c, &mut g, "arm file pw_m4"), (vec![], Some(ClientCommand::Arm(want))));
        assert_eq!(want.kit()[0].0, "pw_m4.wpn");
        assert_eq!(want.kit()[1].0, "sw_45.wpn", "a spare sidearm");
        assert_eq!(Preset::File(Stem::new("sw_9mm").unwrap()).kit()[1].0, "pw_mp5.wpn", "a spare primary");
        // Not a file name: refused, with the usage, and no command
        for bad in ["arm file", "arm file ../x", "arm file pw m4", "arm file a_name_much_too_long_to_be_one"] {
            let (out, client) = run(&mut c, &mut g, bad);
            assert!(client.is_none() && !out.is_empty(), "{bad}: {out:?}");
        }
        // The old presets still work, and a bound line says which weapon
        assert_eq!(run(&mut c, &mut g, "arm mp5").1, Some(ClientCommand::Arm(Preset::Mp5)));
        run(&mut c, &mut g, "bind F9 \"arm file pw_ak47\"");
        assert_eq!(bound(&c, Input::F9).as_deref(), Some("arm file pw_ak47"));
    }
}
