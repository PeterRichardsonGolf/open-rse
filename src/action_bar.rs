//! The action bar: the original's completion bar. While the player's own actor has a timed
//! action (a reload, a grenade wound up, a lock being picked, a charge going down, one of the
//! objective objects' jobs) a small bar says what it is and how far along it is. This is the
//! pure part: the twenty actions and their words, and where the bar's rectangles go in both HUD
//! styles. What fills it is the sim's (`Sim::action_bar`), and the drawing is the binary's.
//!
//! The original style is the original's own: an opaque black box, the lowercase label of the
//! string table in amber, a 5 px teal track under it that fills in amber, all at a whole multiple
//! of the font's pixels. The modern style is a box of its own in the bottom centre slot, where
//! the context icon goes: the label in the HUD's tracked capitals and a bar with a white fill.

use crate::hud_modern::{CAP_P, PAD, VIRTUAL_HEIGHT};

/// The actions the original's bar shows, by the number its actor keeps (1 to 20)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionId {
    Reload = 1,
    StunGrenade,
    FragGrenade,
    Door,
    Lock,
    Charge,
    Climb,
    Security,
    Files,
    Camera,
    Explosives,
    Bug,
    Bomb,
    Gun,
    Switch,
    C4,
    Sensor,
    Jammer,
    Decoy,
    SmokeGrenade,
}

/// What the bar shows: which action and how far along it is (0 to 1)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActionBar {
    pub id: ActionId,
    pub fill: f32,
}

/// The keys of the string table, as the data spells them (two are misspelt there), and the words
/// of the English table, with the spaces it has round them
const TABLE: [(&str, &str); 20] = [
    ("ACTION_CHANGING_MAGAZINE", " reloading weapon "),
    ("ACTION_FLASHBANG", " throwing stun grenade "),
    ("ACTION_GRENADE", " throwing frag grenade "),
    ("ACTION_OPERATING_DOOR", " operating door "),
    ("ACTION_PICKING_LOCK", " picking lock "),
    ("ACTION_PLACING_CHARGE", " placing charge "),
    ("ACTION_CLIMBING", " climbing "),
    ("ACTION_DEACTIVATING_SECURITY", " deactivating security "),
    ("ACTION_DOWNLOWDING_FILES", " downloading files "),
    ("ACTION_PLACING_CAMERA", " placing camera "),
    ("ACTION_PLACING_EXPLOSIVES", " placing explosives "),
    ("ACTION_PLACING_BUG", " placing bug "),
    ("ACTION_DISARMING_BOMB", " disarming bomb "),
    ("ACTION_DISARMING_GUN", " disarming gun "),
    ("ACTION_SWITCH", " toggling switch "),
    ("ACTION_PLACING_C4", " placing charge "),
    ("ACTION_PLACING_SENSOR", " placing sensor "),
    ("ACTION_PLACING_JAMMER", " placing jammer "),
    ("ACTION_PLACING_PUCK", " placing decoy "),
    ("ACTION_SMOKE_GRENDADE", " throwing smoke grenade "),
];

impl ActionId {
    /// The actor's number for it, 1 to 20
    pub fn number(self) -> u8 {
        self as u8
    }

    pub fn from_number(n: u8) -> Option<ActionId> {
        use ActionId::*;
        const ALL: [ActionId; 20] = [Reload, StunGrenade, FragGrenade, Door, Lock, Charge, Climb, Security, Files, Camera, Explosives, Bug, Bomb, Gun, Switch, C4, Sensor, Jammer, Decoy, SmokeGrenade];
        ALL.get((n as usize).checked_sub(1)?).copied()
    }

    /// Its key in the string table
    pub fn key(self) -> &'static str {
        TABLE[self as usize - 1].0
    }

    /// Its words in the English table: lowercase, a space each side
    pub fn english(self) -> &'static str {
        TABLE[self as usize - 1].1
    }

    /// What the grenade named `name` (the sim's name: "Flashbang", "FragGrenade", "SmokeGrenade") is
    /// thrown as
    pub fn of_grenade(name: &str) -> ActionId {
        let n = name.to_ascii_lowercase();
        if n.contains("flash") {
            ActionId::StunGrenade
        } else if n.contains("smoke") {
            ActionId::SmokeGrenade
        } else {
            ActionId::FragGrenade
        }
    }

    /// What a mission object's action (the difficulty file's words, "disarm bomb") is, if it is one
    pub fn of_object(action: &str) -> ActionId {
        match action.to_ascii_lowercase().as_str() {
            "deactivate security" => ActionId::Security,
            "download files" => ActionId::Files,
            "place camera" => ActionId::Camera,
            "place explosives" => ActionId::Explosives,
            "plant bug" => ActionId::Bug,
            "disarm bomb" => ActionId::Bomb,
            "disarm gun" => ActionId::Gun,
            _ => ActionId::Switch,
        }
    }

    /// Whether it is a grenade's throw, whose bar is the throw's power and has the switch tick in the
    /// modern style
    pub fn is_grenade(self) -> bool {
        matches!(self, ActionId::StunGrenade | ActionId::FragGrenade | ActionId::SmokeGrenade)
    }

    /// Its label as the string table has it (untrimmed), the English words when the table has none
    pub fn label(self, texts: &std::collections::HashMap<String, String>) -> String {
        texts.get(self.key()).cloned().unwrap_or_else(|| self.english().to_string())
    }
}

/// The modern style's label: the table's words without their spaces, in capitals one letter at a time
pub fn modern_label(s: &str) -> String {
    s.trim().chars().map(|c| c.to_uppercase().next().unwrap_or(c)).collect()
}

// ---- the original's bar (pixels of the font, times `m`)

/// The label's top is this far above the view's bottom, in the strip's units (a unit is one pixel
/// of the original's video mode)
pub const PAR_ABOVE_VIEW: f32 = 30.0;
/// The box's margin, the gap between label and track, the track's height, the font's height
pub const PAR_PAD: i32 = 4;
pub const PAR_GAP: i32 = 4;
pub const PAR_BAR_H: i32 = 5;
pub const PAR_FONT_H: i32 = 14;

/// The colours of the original's bar, each by its key in the data's colour table
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParColours {
    pub boxed: [u8; 3],
    pub text: [u8; 3],
    pub track: [u8; 3],
    pub fill: [u8; 3],
}

impl ParColours {
    /// The box (RSC_BLACK), the label (RSC_ACB_TEXT), the empty track (RSC_CB_BACKGROUND) and the
    /// fill (RSC_CB_BAR) from a colour table's lines; a key the table lacks is white, as the shell's
    /// lookup has it
    pub fn from_table(colours: &std::collections::HashMap<String, [u8; 3]>) -> ParColours {
        let get = |key: &str| colours.get(key).copied().unwrap_or([255, 255, 255]);
        ParColours { boxed: get("RSC_BLACK"), text: get("RSC_ACB_TEXT"), track: get("RSC_CB_BACKGROUND"), fill: get("RSC_CB_BAR") }
    }

    /// The colour table of the files in use, read again when the install, the mods or the campaign change
    pub fn game() -> ParColours {
        static COLOURS: crate::gamedata::ByChanges<ParColours> = crate::gamedata::ByChanges::new();
        *COLOURS.get(|| ParColours::from_table(&Self::layered_table(crate::gamedata::read_every("data/text/r6_color_table.txt"))))
    }

    /// The colour tables of every layer, the most important first, with a later layer replacing
    /// single keys only, as the shell reads them
    pub fn layered_table(tables: Vec<Vec<u8>>) -> std::collections::HashMap<String, [u8; 3]> {
        let mut colours = std::collections::HashMap::new();
        for bytes in tables.iter().rev() {
            colours.extend(crate::shell::tables::parse_colours(&String::from_utf8_lossy(bytes)));
        }
        colours
    }
}

/// The whole multiple of the font's pixels the original's bar is drawn at: the nearest to the
/// window's height over 480 (times the HUD's scale), at least 1
pub fn par_scale(h: f32, hud_scale: f32) -> u32 {
    ((h as f64 / 480.0 * hud_scale as f64 + 0.5 - 1e-9).floor() as i64).max(1) as u32
}

/// The original's bar in window pixels: rectangles as [left, top, right, bottom], the right and the
/// bottom just past the last pixel
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParRects {
    pub boxed: [i32; 4],
    /// Where the label is drawn from (left, top)
    pub label: [i32; 2],
    pub track: [i32; 4],
}

/// Where the original's bar goes in a window `w` wide: centred, its label's top `PAR_ABOVE_VIEW`
/// units above `view_bottom` (the 3D view's bottom edge, in pixels from the window's top), a unit
/// being `unit` pixels (the strip's), the label `label_w` font pixels wide at `m` times
pub fn par_geometry(w: i32, label_w: i32, m: i32, view_bottom: f32, unit: f32) -> ParRects {
    par_geometry_sized(w, i32::MAX, label_w, m, view_bottom, unit, 1.0)
}

/// The original's bar in a `w` by `h` window at the HUD's size `size` (`hud_scale`): `m` grows with
/// the size, so the label's top stands `PAR_ABOVE_VIEW` units times the size above `view_bottom`
/// (it keeps its place against the view's bottom as it grows), and never so low that the box
/// passes the window's bottom (`m`, a whole multiple, can round up past the size)
pub fn par_geometry_sized(w: i32, h: i32, label_w: i32, m: i32, view_bottom: f32, unit: f32, size: f32) -> ParRects {
    let lowest = h.saturating_sub((PAR_FONT_H + PAR_GAP + PAR_BAR_H + PAR_PAD) * m);
    let top = ((view_bottom - PAR_ABOVE_VIEW * unit * size).round_ties_even() as i32).min(lowest);
    let lw = label_w * m;
    let x0 = (w as f32 / 2.0 - lw as f32 / 2.0).round_ties_even() as i32;
    let (pad, gap, bar, font) = (PAR_PAD * m, PAR_GAP * m, PAR_BAR_H * m, PAR_FONT_H * m);
    ParRects {
        boxed: [x0 - pad, top - pad, x0 + lw + pad, top + font + gap + bar + pad],
        label: [x0, top],
        track: [x0, top + font + gap, x0 + lw, top + font + gap + bar],
    }
}

/// The strip's unit in the window's own coordinates: `unit` is framebuffer pixels a unit, and the
/// window may be fewer coordinates across than the framebuffer (a display that draws twice as many
/// pixels as the window has points), while the bar's geometry is in the window's
pub fn window_unit(unit: f32, window_w: i32, framebuffer_w: i32) -> f32 {
    unit * window_w as f32 / framebuffer_w.max(1) as f32
}

/// How many pixels of a track `width` wide the fill covers: the original truncates
pub fn par_fill_px(width: i32, fill: f32) -> i32 {
    ((width as f32 * fill.clamp(0.0, 1.0)) as i32).clamp(0, width)
}

// ---- the modern bar (units of the 600-high layout)

/// The box's height: its padding, the capitals, the gap, the bar and the padding
pub const ACT_H: f32 = 36.0;
pub const ACT_BAR_H: f32 = 5.0;
/// A short label still gets a readable bar
pub const ACT_MIN_W: f32 = 120.0;
/// The grenades' tick: where the original's second throw begins, as a share of the track
pub const ACT_TICK: f32 = 0.6;
/// How far the tick stands out above and below the track, in units
pub const ACT_TICK_OUT: f32 = 2.0;
/// How long the full bar is held when the action completes, in seconds
pub const ACT_HOLD: f32 = 0.15;
/// The empty track: black at this alpha; the cut a tick leaves in a fill that has passed it
pub const ACT_WELL: u8 = 160;
pub const ACT_CUT: [u8; 3] = [20, 20, 20];

/// The modern bar's rectangles in units: the box, the label's baseline and the track
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModernRects {
    pub boxed: [f32; 4],
    pub baseline: f32,
    pub track: [f32; 4],
}

/// Where the modern bar goes, centred on `centre` (the anchor area's middle), for a label
/// `label_w` units wide: flush to the bottom, never narrower than `ACT_MIN_W`
pub fn modern_geometry(centre: f32, label_w: f32) -> ModernRects {
    modern_geometry_at(centre, VIRTUAL_HEIGHT, label_w)
}

/// The modern bar on a window whose bottom edge is `bottom` units down (the layout's `bottom()`,
/// which the HUD's size sets)
pub fn modern_geometry_at(centre: f32, bottom: f32, label_w: f32) -> ModernRects {
    let w = ACT_MIN_W.max(label_w + 2.0 * PAD);
    let top = bottom - ACT_H;
    ModernRects {
        boxed: [centre - w / 2.0, top, centre + w / 2.0, bottom],
        baseline: top + PAD + CAP_P,
        track: [centre - w / 2.0 + PAD, bottom - PAD - ACT_BAR_H, centre + w / 2.0 - PAD, bottom - PAD],
    }
}

/// The modern track in pixels: the outline's rectangle, the room inside it, the fill's width, and the
/// tick (none for an action without one)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModernBar {
    /// The track with its outline [left, top, right, bottom]
    pub outer: [i32; 4],
    /// Inside the outline
    pub inner: [i32; 4],
    pub fill_w: i32,
    /// The tick: its left edge, its width, and the rows above and below the track it covers
    pub tick: Option<Tick>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    pub x: i32,
    pub width: i32,
    pub above: [i32; 2],
    pub below: [i32; 2],
    /// The fill has passed it: a dark cut goes through the fill
    pub passed: bool,
}

/// The track `outer` (pixels) with an outline of `d` pixels, filled to `fill`; `unit` is the pixels
/// to a unit, and `tick` whether the action has the grenade tick
pub fn modern_bar(outer: [i32; 4], d: i32, unit: f32, fill: f32, tick: bool) -> ModernBar {
    let inner = [outer[0] + d, outer[1] + d, outer[2] - d, outer[3] - d];
    let room = (inner[2] - inner[0]).max(0);
    let fill = fill.clamp(0.0, 1.0);
    let fill_w = (room as f32 * fill).round() as i32;
    let tick = tick.then(|| {
        let x = (inner[0] as f32 + room as f32 * ACT_TICK - d as f32 / 2.0).round() as i32;
        let out = (ACT_TICK_OUT * unit).round() as i32;
        Tick { x, width: d, above: [outer[1] - out, outer[1]], below: [outer[3], outer[3] + out], passed: fill >= ACT_TICK }
    });
    ModernBar { outer, inner, fill_w, tick }
}

/// The text of the dump's line: `action: 5 PICKING LOCK 0.40 hold`, or `action: none`
pub fn dump_line(bar: Option<(ActionBar, &str)>, texts: &std::collections::HashMap<String, String>) -> String {
    match bar {
        Some((b, source)) => format!("action: {} {} {:.2} {}", b.id.number(), modern_label(&b.id.label(texts)), b.fill, source),
        None => "action: none".to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn on_a_display_with_twice_the_pixels_the_bar_keeps_its_distance_above_the_view() {
        use super::*;
        // A 1280 x 720 window on a 2560 x 1440 framebuffer: the strip's unit is 2 pixels of it
        let (window, framebuffer, unit_fb) = ([1280, 720], [2560, 1440], 2.0f32);
        let unit = window_unit(unit_fb, window[0], framebuffer[0]);
        assert_eq!(unit, 1.0, "a unit is one coordinate of the window");
        let view_bottom_fb = 1300.0f32;
        let view_bottom = view_bottom_fb * window[1] as f32 / framebuffer[1] as f32;
        let r = par_geometry(window[0], 145, 1, view_bottom, unit);
        // The label's top is PAR_ABOVE_VIEW units above the view's bottom: 30 framebuffer-unit
        // lengths, which is 60 framebuffer pixels
        assert_eq!(r.label[1] as f32 * framebuffer[1] as f32 / window[1] as f32, view_bottom_fb - PAR_ABOVE_VIEW * unit_fb);
        // Not the framebuffer's unit in the window's coordinates, which put it twice as far up
        let wrong = par_geometry(window[0], 145, 1, view_bottom, unit_fb);
        assert_eq!(wrong.label[1], r.label[1] - PAR_ABOVE_VIEW as i32);
        // The same display at one pixel a point changes nothing
        assert_eq!(window_unit(1.5, 1920, 1920), 1.5);
    }

    use super::*;
    use crate::hud_modern::B0;

    #[test]
    fn the_twenty_actions_have_the_data_keys_and_words() {
        assert_eq!(ActionId::from_number(0), None);
        assert_eq!(ActionId::from_number(21), None);
        for n in 1..=20u8 {
            let id = ActionId::from_number(n).unwrap();
            assert_eq!(id.number(), n);
            assert!(id.key().starts_with("ACTION_"));
            assert!(id.english().starts_with(' ') && id.english().ends_with(' '));
        }
        assert_eq!(ActionId::Lock.key(), "ACTION_PICKING_LOCK");
        assert_eq!(ActionId::Files.key(), "ACTION_DOWNLOWDING_FILES");
        assert_eq!(ActionId::SmokeGrenade.key(), "ACTION_SMOKE_GRENDADE");
        assert_eq!(ActionId::FragGrenade.number(), 3);
        assert_eq!(ActionId::SmokeGrenade.number(), 20);
    }

    #[test]
    fn a_label_is_the_tables_untrimmed_or_the_english_words() {
        let mut texts = std::collections::HashMap::new();
        assert_eq!(ActionId::Lock.label(&texts), " picking lock ");
        texts.insert("ACTION_PICKING_LOCK".to_string(), " crochetage ".to_string());
        assert_eq!(ActionId::Lock.label(&texts), " crochetage ");
        assert_eq!(modern_label(" throwing frag grenade "), "THROWING FRAG GRENADE");
    }

    #[test]
    fn grenades_and_objects_name_their_actions() {
        assert_eq!(ActionId::of_grenade("Flashbang"), ActionId::StunGrenade);
        assert_eq!(ActionId::of_grenade("FragGrenade"), ActionId::FragGrenade);
        assert_eq!(ActionId::of_grenade("SmokeGrenade"), ActionId::SmokeGrenade);
        assert_eq!(ActionId::of_object("Disarm Bomb"), ActionId::Bomb);
        assert_eq!(ActionId::of_object("deactivate security").number(), 8);
        assert_eq!(ActionId::of_object("switch").number(), 15);
        assert!(ActionId::StunGrenade.is_grenade() && !ActionId::Lock.is_grenade());
    }

    #[test]
    fn the_original_scales_by_whole_multiples_of_its_font() {
        let m = |h| par_scale(h, 1.0);
        assert_eq!((m(600.0), m(1080.0), m(1024.0), m(1440.0), m(2160.0)), (1, 2, 2, 3, 4));
        assert_eq!(m(100.0), 1, "never below one");
        assert_eq!(par_scale(1080.0, 2.0), 4);
    }

    #[test]
    fn the_par_bar_sits_30_units_above_the_view_bottom_on_the_strips_unit() {
        // 640 by 480 in a 640 by 480 mode: a unit is a pixel, the view is 358 high, the label 145 wide
        let r = par_geometry(640, 145, 1, 358.0, 1.0);
        assert_eq!(r.boxed, [244, 324, 397, 355]);
        assert_eq!(r.label, [248, 328]);
        assert_eq!(r.track, [248, 346, 393, 351]);
        // 1920 by 1080 in a 1920 by 1080 mode (a unit a pixel): the view ends at 958, the label 30 above it
        let r = par_geometry(1920, 145, 1, 958.0, 1.0);
        assert_eq!(r.label[1], 928);
        // At a unit of 2.25 pixels (a 640 by 480 mode on a 1080 display), the full-window view
        let r = par_geometry(1920, 145, 2, 1080.0, 2.25);
        assert_eq!(r.label[1], 1012);
        assert_eq!(r.boxed, [807, 1004, 1113, 1066]);
        assert!(r.boxed[3] < 1080);
    }

    #[test]
    fn the_par_bar_stays_on_the_screen_and_holds_to_the_view_bottom_at_every_hud_size() {
        let (lo, hi) = crate::hud_modern::HUD_SIZES;
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1080), (3840, 2160), (1024, 768), (1280, 1024), (2560, 1440), (800, 600)] {
            // The strip's unit for a 640 by 480 mode on this display, and for a mode of the display's own size;
            // the view to the window's bottom (no strip) and above the strip's 122 rows
            for unit in [h as f32 / 480.0, 1.0] {
                for view_bottom in [h as f32, h as f32 - 122.0 * unit] {
                    let mut last_gap = f32::MIN;
                    for n in 0..=20 {
                        let size = lo + (hi - lo) * n as f32 / 20.0;
                        let ctx = format!("{w}x{h} unit {unit} view bottom {view_bottom} size {size}");
                        let m = par_scale(h as f32, size) as i32;
                        // The longest label the table has, about 150 font pixels
                        let r = par_geometry_sized(w, h, 150, m, view_bottom, unit, size);
                        assert!(r.boxed[0] >= 0 && r.boxed[1] >= 0 && r.boxed[2] <= w && r.boxed[3] <= h, "{:?} off the window at {ctx}", r.boxed);
                        assert!(r.label[0] >= r.boxed[0] && r.label[1] >= r.boxed[1] && r.track[2] <= r.boxed[2] && r.track[3] <= r.boxed[3], "{ctx}");
                        // Held to the view's bottom: the room under the label grows with the size, never shrinks
                        let gap = view_bottom - r.label[1] as f32;
                        assert!(gap >= last_gap, "the bar moves down as the HUD grows at {ctx}");
                        last_gap = gap;
                    }
                }
            }
        }
        // At the default size it is where it always was
        for (view_bottom, unit, m) in [(358.0, 1.0, 1), (958.0, 1.0, 1), (1080.0, 2.25, 2)] {
            assert_eq!(par_geometry_sized(1920, 1080, 145, m, view_bottom, unit, 1.0), par_geometry(1920, 145, m, view_bottom, unit));
        }
    }

    #[test]
    fn par_bar_colours_merge_every_layer_of_the_table() {
        let base = b"RSC_BLACK 1 2 3\nRSC_CB_BAR 10 11 12\n".to_vec();
        let top = b"RSC_CB_BAR 20 21 22\n".to_vec();
        let c = ParColours::from_table(&ParColours::layered_table(vec![top, base]));
        assert_eq!((c.boxed, c.fill), ([1, 2, 3], [20, 21, 22]));
    }

    #[test]
    fn par_bar_colours_come_from_the_table() {
        let table = "RSC_BLACK 1 2 3
RSC_ACB_TEXT 4 5 6
RSC_CB_BACKGROUND 7 8 9
RSC_CB_BAR 10 11 12
";
        let c = ParColours::from_table(&crate::shell::tables::parse_colours(table));
        assert_eq!((c.boxed, c.text, c.track, c.fill), ([1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12]));
        // A key the table lacks is white, not a colour of ours
        assert_eq!(ParColours::from_table(&Default::default()).fill, [255, 255, 255]);
    }

    #[test]
    fn the_original_fill_truncates_like_the_exe() {
        assert_eq!(par_fill_px(145, 0.0), 0);
        assert_eq!(par_fill_px(145, 0.5), 72);
        assert_eq!(par_fill_px(145, 1.0), 145);
        assert_eq!(par_fill_px(145, 2.0), 145);
    }

    #[test]
    fn the_modern_track_ends_on_the_weapon_boxs_baseline_and_the_box_never_narrows() {
        let r = modern_geometry(400.0, 20.0);
        assert_eq!(r.track[3], B0);
        assert_eq!(r.track[1], 587.0);
        assert_eq!(r.boxed[3], VIRTUAL_HEIGHT);
        assert_eq!(r.boxed[2] - r.boxed[0], ACT_MIN_W);
        assert!((r.baseline - 581.44).abs() < 0.01);
        let wide = modern_geometry(400.0, 190.0);
        assert_eq!(wide.boxed[2] - wide.boxed[0], 190.0 + 2.0 * PAD);
        assert_eq!(wide.track[0], wide.boxed[0] + PAD);
        assert_eq!((wide.boxed[0] + wide.boxed[2]) / 2.0, 400.0);
    }

    #[test]
    fn the_tick_stands_at_sixty_percent_and_cuts_the_fill_once_passed() {
        // 1080: 1.8 pixels to a unit, a 1 px edge, a track 200 px wide with its outline
        let outer = [100, 1000, 300, 1009];
        let before = modern_bar(outer, 1, 1.8, 0.5, true);
        let t = before.tick.unwrap();
        assert_eq!(before.inner, [101, 1001, 299, 1008]);
        assert_eq!(t.x, (101.0 + 198.0 * 0.6 - 0.5f32).round() as i32);
        assert!(!t.passed);
        assert_eq!(t.above, [1000 - 4, 1000]);
        assert_eq!(t.below, [1009, 1013]);
        assert_eq!(before.fill_w, 99);
        assert!(modern_bar(outer, 1, 1.8, 0.6, true).tick.unwrap().passed);
        assert_eq!(modern_bar(outer, 1, 1.8, 0.9, false).tick, None, "no tick but on a grenade");
        assert_eq!(modern_bar(outer, 1, 1.8, 2.0, false).fill_w, 198);
        assert_eq!(modern_bar(outer, 1, 1.8, 0.0, false).fill_w, 0);
    }

    #[test]
    fn the_dump_line_names_the_action_its_fill_and_its_source() {
        let texts = Default::default();
        let line = dump_line(Some((ActionBar { id: ActionId::Lock, fill: 0.4 }, "hold")), &texts);
        assert_eq!(line, "action: 5 PICKING LOCK 0.40 hold");
        assert_eq!(dump_line(None, &texts), "action: none");
    }
}
