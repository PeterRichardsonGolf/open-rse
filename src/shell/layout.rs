//! The shell's screens as `data/menus.toml` has them (written by `tools/menus_extract.py` from
//! the player's own copy of the game): widgets on the original's 640x480 grid, their bitmaps, fonts, colour
//! and text keys, and the flow the extractor decoded.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::toml::{self, Value};

/// The menus file a person had made in the cache (tools/menus_extract.py, or `rr --make-menus` when
/// the game folder cannot be written): read before the game folder's, as it is kept under its
/// program's hash
pub const CACHE_FILE: &str = "menus.toml";
/// The one the engine made there by itself: read only when there is no other
pub const OWN_CACHE_FILE: &str = "menus-auto.toml";

/// The extractor's cache folder: `open-rse` under `$XDG_CACHE_HOME`, else `~/.cache`, else
/// `%LOCALAPPDATA%` (the folder tools/menus_extract.py writes to)
pub fn menus_cache_dir() -> Option<PathBuf> {
    menus_cache_dir_for(|name| std::env::var_os(name))
}

pub fn menus_cache_dir_for(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    if let Some(base) = crate::portable::base(&var, "XDG_CACHE_HOME", "cache") {
        return Some(base.join("open-rse"));
    }
    let dir = |name: &str| var(name).map(PathBuf::from).filter(|d| d.is_absolute());
    let base = dir("XDG_CACHE_HOME").or_else(|| dir("HOME").map(|h| h.join(".cache"))).or_else(|| dir("LOCALAPPDATA"))?;
    Some(base.join("open-rse"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bitmap,
    Label,
    Button,
    /// A button made by the text button constructor (training's): drawn the same
    TextButton,
    Rect,
    Frame,
    List,
    Dropdown,
    EditBox,
    Other,
}

impl Kind {
    fn parse(s: &str) -> Kind {
        match s {
            "bitmap" => Kind::Bitmap,
            "label" => Kind::Label,
            "button" => Kind::Button,
            "text_button" => Kind::TextButton,
            "rect" => Kind::Rect,
            "frame" => Kind::Frame,
            "list" => Kind::List,
            "dropdown" => Kind::Dropdown,
            "edit_box" => Kind::EditBox,
            _ => Kind::Other,
        }
    }

    pub fn is_button(self) -> bool {
        matches!(self, Kind::Button | Kind::TextButton)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    pub kind: Kind,
    pub id: i64,
    pub x: i32,
    pub y: i32,
    /// -1 when the bitmap or the text gives it
    pub w: i32,
    pub h: i32,
    pub bitmap: Option<String>,
    pub frames: u32,
    /// The frame of its art a label shows (its window picks it)
    pub frame: u32,
    pub font: Option<String>,
    pub font_selected: Option<String>,
    pub text_key: Option<String>,
    pub text: Option<String>,
    pub tooltip_key: Option<String>,
    /// Buttons: 0 push, 1 toggle
    pub button_type: i64,
    /// Where the word of a button goes, when the menus say: a first value of 0 puts it at the left
    pub text_offset: Vec<i64>,
    pub colour: Option<String>,
    pub colour2: Option<String>,
    pub colour_normal: Option<String>,
    pub colour_pressed: Option<String>,
    pub colour_highlighted: Option<String>,
    pub char_gap: Option<usize>,
    /// Labels: bit 2 a drop shadow in colour2, bit 4 centred in w x h
    pub style: i64,
    pub sound: Option<String>,
    pub layer: i64,
    pub fade_ms: Option<i64>,
    pub list_background: Option<String>,
    pub list_highlight: Option<String>,
    pub list_highlight_args: Vec<i64>,
    pub list_text_inset: Vec<i64>,
    pub list_area: Vec<i64>,
    /// A list whose lines are each centred in its area (the original's prompt messages); else
    /// they start at its left
    pub list_centred: bool,
    pub list_scrollbar_rect: Vec<i64>,
    pub list_scroll_bitmaps: Vec<String>,
    pub rows: i64,
    pub item_keys: Vec<String>,
    pub arrow_bitmap: Option<String>,
    pub dropdown_colours: Vec<String>,
    /// An edit box's colours, its words' first
    pub colours: Vec<String>,
    pub dropdown_text_colours: Vec<String>,
    /// The options window's page the widget is on ("game", "sound", ... or "all")
    pub page: Option<String>,
    /// A widget its window shows only when asked (the prompt's "never show" box)
    pub optional: Option<String>,
    /// A text list's colours, the text's first
    pub list_colours: Vec<String>,
    /// The help line a button shows while it has the pointer or the focus, and where it shows
    pub help_key: Option<String>,
    pub help_rect: Vec<i64>,
    /// On a page with tabbed panels, the panel it belongs to ("all", "map_controls", or a tab)
    pub panel: Option<String>,
    /// How its panel shows it: "team" (the frame is the team's), "roster_kit" (placed from the
    /// roster), "recon_icons" / "recon_legend" (one of the two), "map_level" (the map level's frame)
    pub rule: Option<String>,
    /// The setting a control of the options window's tabs of ours sets (never from the toml)
    pub cvar: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub number: i64,
    pub name: String,
    pub title_key: Option<String>,
    /// The tab button's id
    pub tab: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    pub bitmap: String,
    pub ms: i64,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Screen {
    pub name: String,
    pub shell_mode: Option<i64>,
    pub overlay: bool,
    /// The CD track it loops, if it has one
    pub music: Option<(u32, bool)>,
    pub widgets: Vec<Widget>,
    /// Bitmaps the screen paints itself (training's), at their places
    pub surfaces: Vec<(String, i32, i32)>,
    /// Bitmaps it tiles over the whole display first (the quick menu's haze)
    pub tiles: Vec<String>,
    /// Its widgets and surfaces sit at offsets from its background, which it centres on the
    /// display (the quick menu and its prompt)
    pub centred: bool,
    /// The button a key stands for: escape, return (read from its handler)
    pub keys: BTreeMap<String, i64>,
    /// A page with tabbed panels: the tab open when it opens
    pub default_panel: Option<String>,
    /// The yes/no window it asks with
    pub prompt: Option<String>,
    /// Its texts by name (string-table keys), and its choice lists
    pub texts: BTreeMap<String, String>,
    pub lists: BTreeMap<String, Vec<String>>,
    /// Where the parts it paints itself sit, by name (the results' team table and operative card)
    pub places: BTreeMap<String, [i32; 2]>,
    /// Button id -> what it does, as decoded ("goto training", "open options", "quit")
    pub flow: BTreeMap<i64, String>,
    pub pages: Vec<Page>,
    pub slides_short: Vec<Slide>,
    pub slides_long: Vec<Slide>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Menus {
    pub screens: BTreeMap<String, Screen>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::str).map(str::to_string)
}

fn i(v: &Value, k: &str, or: i64) -> i64 {
    v.get(k).and_then(Value::int).unwrap_or(or)
}

fn ints(v: &Value, k: &str) -> Vec<i64> {
    v.get(k).map(|a| a.array().iter().filter_map(Value::int).collect()).unwrap_or_default()
}

fn strs(v: &Value, k: &str) -> Vec<String> {
    v.get(k).map(|a| a.array().iter().filter_map(|x| x.str().map(str::to_string)).collect()).unwrap_or_default()
}

fn widget(v: &Value) -> Widget {
    Widget {
        kind: Kind::parse(v.get("kind").and_then(Value::str).unwrap_or("")),
        id: i(v, "id", -1),
        x: i(v, "x", 0) as i32,
        y: i(v, "y", 0) as i32,
        w: i(v, "w", -1) as i32,
        h: i(v, "h", -1) as i32,
        bitmap: s(v, "bitmap"),
        frames: i(v, "frames", 1).max(1) as u32,
        frame: 0,
        font: s(v, "font"),
        font_selected: s(v, "font_selected"),
        text_key: s(v, "text_key"),
        text: s(v, "text"),
        tooltip_key: s(v, "tooltip_key"),
        button_type: i(v, "type", 0),
        text_offset: ints(v, "text_offset"),
        colour: s(v, "colour"),
        colour2: s(v, "colour2"),
        colour_normal: s(v, "colour_normal"),
        colour_pressed: s(v, "colour_pressed"),
        colour_highlighted: s(v, "colour_highlighted"),
        char_gap: v.get("char_gap").and_then(Value::int).map(|g| g.max(0) as usize),
        style: i(v, "style_d8", 0),
        sound: s(v, "sound"),
        layer: i(v, "layer", 1),
        fade_ms: v.get("fade").and_then(|f| f.get("ms")).and_then(Value::int),
        list_background: s(v, "list_background"),
        list_highlight: s(v, "list_highlight"),
        list_highlight_args: ints(v, "list_highlight_args"),
        list_text_inset: ints(v, "list_text_inset"),
        list_area: ints(v, "list_area"),
        list_centred: v.get("list_centred").and_then(Value::bool).unwrap_or(false),
        list_scrollbar_rect: ints(v, "list_scrollbar_rect"),
        list_scroll_bitmaps: strs(v, "list_scroll_bitmaps"),
        rows: i(v, "rows", 0),
        item_keys: strs(v, "item_keys"),
        arrow_bitmap: s(v, "arrow_bitmap"),
        dropdown_colours: strs(v, "dropdown_colours"),
        colours: strs(v, "colours"),
        dropdown_text_colours: strs(v, "dropdown_text_colours"),
        page: s(v, "page"),
        optional: s(v, "optional"),
        list_colours: strs(v, "list_colours"),
        help_key: s(v, "help_key"),
        panel: s(v, "panel"),
        rule: s(v, "rule"),
        help_rect: ints(v, "help_rect"),
        cvar: None,
    }
}

fn slides(v: Option<&Value>) -> Vec<Slide> {
    v.map(|a| a.array().iter().filter_map(|x| Some(Slide { bitmap: s(x, "bitmap")?, ms: i(x, "ms", 10000) })).collect()).unwrap_or_default()
}

impl Widget {
    /// How many icon rows a list's highlight strip holds (its first argument, at least one)
    pub fn highlight_icons(&self) -> u32 {
        self.list_highlight_args.first().copied().unwrap_or(1).max(1) as u32
    }
}

/// A row's height in a list's highlight strip `h` high with `icons` icon rows: the icons, then the same rows lit; one
/// icon is the whole strip
pub fn highlight_row_h(h: u32, icons: u32) -> u32 {
    if icons > 1 { h / (icons * 2) } else { h }
}

/// The strip row a list's row shows: its icon (`medal`, kept inside the `icons` the strip declares), lit rows after the
/// icons; one icon is the whole strip
pub fn highlight_src_row(medal: u32, icons: u32, lit: bool) -> u32 {
    if icons > 1 { medal.min(icons - 1) + if lit { icons } else { 0 } } else { 0 }
}

/// The custom mission screen and its difficulty list: the list whose highlight strip holds the difficulties' medals
pub const DIFFICULTY_LIST: (&str, i64) = ("custom_mission", 9);

impl Menus {
    pub fn parse(text: &str) -> Result<Menus, String> {
        let root = toml::parse(text)?;
        let mut screens = BTreeMap::new();
        for (name, v) in root.get("screens").and_then(Value::table).into_iter().flatten() {
            let music = v.get("music").and_then(|m| Some((m.get("cd_track")?.int()? as u32, m.get("loop").and_then(Value::bool).unwrap_or(false))));
            let flow = v.get("flow").and_then(Value::table).map(|t| t.iter().filter_map(|(k, a)| Some((k.parse().ok()?, a.str()?.to_string()))).collect()).unwrap_or_default();
            let pages = v.get("pages").map(|p| p.array().iter().map(|pg| Page {
                number: i(pg, "number", 0),
                name: s(pg, "name").unwrap_or_default(),
                title_key: s(pg, "title_key"),
                tab: pg.get("tab").and_then(Value::int),
            }).collect()).unwrap_or_default();
            let tiled = |x: &Value| x.get("tile").and_then(Value::bool).unwrap_or(false);
            let surfaces = v.get("surfaces").map(|a| a.array().iter().filter(|x| !tiled(x)).filter_map(|x| Some((s(x, "bitmap")?, i(x, "x", 0) as i32, i(x, "y", 0) as i32))).collect()).unwrap_or_default();
            let tiles = v.get("surfaces").map(|a| a.array().iter().filter(|x| tiled(x)).filter_map(|x| s(x, "bitmap")).collect()).unwrap_or_default();
            let keys = v.get("keys").and_then(Value::table).map(|t| t.iter().filter_map(|(k, a)| Some((k.clone(), a.int()?))).collect()).unwrap_or_default();
            screens.insert(name.clone(), Screen {
                name: name.clone(),
                shell_mode: v.get("shell_mode").and_then(Value::int),
                overlay: v.get("overlay").and_then(Value::bool).unwrap_or(false),
                music,
                widgets: v.get("widgets").map(|a| a.array().iter().map(widget).collect()).unwrap_or_default(),
                surfaces,
                tiles,
                centred: v.get("centred").and_then(Value::bool).unwrap_or(false),
                keys,
                default_panel: s(v, "default_panel"),
                prompt: s(v, "prompt"),
                texts: v.get("texts").and_then(Value::table).map(|t| t.iter().filter_map(|(k, a)| Some((k.clone(), a.str()?.to_string()))).collect()).unwrap_or_default(),
                lists: v.get("lists").and_then(Value::table).map(|t| t.iter().map(|(k, a)| (k.clone(), a.array().iter().filter_map(|x| x.str().map(str::to_string)).collect())).collect()).unwrap_or_default(),
                places: v.get("places").and_then(Value::table).map(|t| t.iter().filter_map(|(k, a)| match a.array() {
                    [x, y] => Some((k.clone(), [x.int()? as i32, y.int()? as i32])),
                    _ => None,
                }).collect()).unwrap_or_default(),
                flow,
                pages,
                slides_short: slides(v.get("slides").and_then(|x| x.get("short"))),
                slides_long: slides(v.get("slides").and_then(|x| x.get("long"))),
            });
        }
        Ok(Menus { screens })
    }

    /// The menus file of the install in `root`: the one the extractor keeps in its cache for the
    /// program file of the install (`open-rse/<sha256 of the program>/menus.toml`) when there is
    /// one, else `data/menus.toml` as before
    pub fn file_for(root: &Path) -> PathBuf {
        Menus::file_in(root, menus_cache_dir().as_deref())
    }

    /// `file_for` with the cache folder given
    pub fn file_in(root: &Path, cache: Option<&Path>) -> PathBuf {
        let cached = |name| crate::exe_tables::cached_file(root, cache, name);
        let readable = |file: &PathBuf| Menus::read(file).is_ok();
        let local = Menus::local_file(root);
        cached(CACHE_FILE)
            .filter(readable)
            .or_else(|| Some(local.clone()).filter(readable))
            .or_else(|| cached(OWN_CACHE_FILE).filter(readable))
            .unwrap_or(local)
    }

    /// The game folder's own menus file, in any letter case
    pub fn local_file(root: &Path) -> PathBuf {
        let file = Path::new("data/menus.toml");
        crate::gamedata::resolve_in(&[root.to_path_buf()], file).unwrap_or_else(|| root.join(file))
    }

    /// An empty or broken file is an error
    pub fn read(path: &Path) -> Result<Menus, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let menus = Menus::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        match menus.screens.is_empty() {
            true => Err(format!("{}: it has no screen", path.display())),
            false => Ok(menus),
        }
    }

    pub fn screen(&self, name: &str) -> Option<&Screen> {
        self.screens.get(name)
    }

    /// The custom mission's difficulty list's highlight strip and its icon count: the difficulties' medals
    pub fn difficulty_medals(&self) -> Option<(String, u32)> {
        let w = self.screen(DIFFICULTY_LIST.0)?.widgets.iter().find(|w| w.id == DIFFICULTY_LIST.1 && w.kind == Kind::List)?;
        Some((w.list_highlight.clone()?, w.highlight_icons()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_its_widgets_and_its_flow() {
        let text = "[screens.main_menu]\nshell_mode = 2\nmusic = { cd_track = 2, loop = true }\nflow = { 3 = \"goto training\", 7 = \"quit\" }\n\n[[screens.main_menu.widgets]]\nkind = \"button\"\nid = 3\nx = 430\ny = 320\ntext_key = \"MMW_TRAINING\"\nfont = \"IMPACT24_A\"\ncolour_normal = \"RSC_MM_TEXT_NORMAL\"\nchar_gap = 1\nsound = \"I_Mode.wav\"\n\n[screens.options]\noverlay = true\npages = [{ number = 0, name = \"game\", title_key = \"OMW_GAME\", tab = 83 }]\n\n[[screens.options.widgets]]\nkind = \"dropdown\"\nid = 93\nx = 461\ny = 266\nw = 142\nh = 15\nitem_keys = [\"A\", \"B\"]\npage = \"game\"\n";
        let m = Menus::parse(text).unwrap();
        let mm = m.screen("main_menu").unwrap();
        assert_eq!(mm.music, Some((2, true)));
        assert_eq!(mm.flow.get(&7).map(String::as_str), Some("quit"));
        let b = &mm.widgets[0];
        assert_eq!((b.kind, b.id, b.x, b.y, b.char_gap, b.frames), (Kind::Button, 3, 430, 320, Some(1), 1));
        let o = m.screen("options").unwrap();
        assert!(o.overlay);
        assert_eq!(o.pages[0].tab, Some(83));
        assert_eq!((o.widgets[0].kind, o.widgets[0].item_keys.len(), o.widgets[0].page.as_deref()), (Kind::Dropdown, 2, Some("game")));
    }

    #[test]
    fn the_difficulty_medals_are_the_difficulty_lists_strip_and_its_declared_icons() {
        let text = "[screens.custom_mission]\n\n[[screens.custom_mission.widgets]]\nkind = \"list\"\nid = 8\nlist_highlight = \"levels\"\nlist_highlight_args = [8, 2, 3]\n\n[[screens.custom_mission.widgets]]\nkind = \"list\"\nid = 9\nlist_highlight = \"medals\"\nlist_highlight_args = [5, 0, 1]\n";
        let m = Menus::parse(text).unwrap();
        assert_eq!(m.difficulty_medals(), Some(("medals".to_string(), 5)));
        let none = Menus::parse("[screens.custom_mission]\n").unwrap();
        assert_eq!(none.difficulty_medals(), None);
        let w = &m.screen("custom_mission").unwrap().widgets[0];
        assert_eq!(w.highlight_icons(), 8);
        assert_eq!(highlight_row_h(32, 8), 2, "icons rows, then the same rows lit");
        assert_eq!(highlight_row_h(16, 1), 16, "one icon: the whole strip");
    }

    #[test]
    fn a_centred_window_its_tiles_keys_and_prompt() {
        let text = "[screens.quick_menu]\noverlay = true\ncentred = true\nprompt = \"prompt\"\nkeys = { escape = 4 }\nsurfaces = [{ bitmap = \"haze\", tile = true }, { bitmap = \"quick_menu_bg\", x = 0, y = 0 }]\n\n[[screens.quick_menu.widgets]]\nkind = \"text_button\"\nid = 2\noptional = \"never_show_box\"\nlist_colours = [\"A\", \"B\"]\n";
        let m = Menus::parse(text).unwrap();
        let q = m.screen("quick_menu").unwrap();
        assert!(q.centred);
        assert_eq!(q.tiles, vec!["haze".to_string()]);
        assert_eq!(q.surfaces, vec![("quick_menu_bg".to_string(), 0, 0)]);
        assert_eq!(q.keys.get("escape"), Some(&4));
        assert_eq!(q.prompt.as_deref(), Some("prompt"));
        assert_eq!((q.widgets[0].optional.as_deref(), q.widgets[0].list_colours.len()), (Some("never_show_box"), 2));
    }

    #[test]
    fn the_generated_file_reads_when_it_is_there() {
        let Ok(m) = Menus::read(&Menus::file_for(Path::new("."))) else { return };
        // Rogue Spear's menus name no custom mission, and it has no such screen
        let custom = m.screen("main_menu").is_some_and(|s| s.widgets.iter().any(|w| w.text_key.as_deref() == Some("MMW_CUSTOM_MISSION")));
        let own = if custom { "custom_mission" } else { "campaign" };
        for name in ["main_menu", own, "training", "options", "credits"] {
            assert!(m.screen(name).is_some_and(|s| !s.widgets.is_empty()), "{name}");
        }
        assert_eq!(m.screen("main_menu").unwrap().widgets.iter().filter(|w| w.kind.is_button()).count(), 8);
    }

    const ONE_SCREEN: &str = "[screens.main_menu]\n";

    fn put(file: PathBuf, text: &str) -> PathBuf {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        file
    }

    #[test]
    fn the_cache_of_the_programs_menus_comes_before_the_data_folders() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Game.EXE"), b"abc").unwrap();
        // nothing cached: the data folder's file, as before
        assert_eq!(Menus::file_in(root.path(), Some(cache.path())), root.path().join("data/menus.toml"));
        assert_eq!(Menus::file_in(root.path(), None), root.path().join("data/menus.toml"));
        // another program's menus do not count
        put(cache.path().join(crate::sha256::hex(b"other")).join("menus.toml"), ONE_SCREEN);
        assert_eq!(Menus::file_in(root.path(), Some(cache.path())), root.path().join("data/menus.toml"));
        // this program's do, even with a data/menus.toml beside them
        let mine = put(cache.path().join(crate::sha256::hex(b"abc")).join("menus.toml"), ONE_SCREEN);
        put(root.path().join("data/menus.toml"), ONE_SCREEN);
        assert_eq!(Menus::file_in(root.path(), Some(cache.path())), mine);
    }

    #[test]
    fn only_the_entry_of_the_folders_own_program_counts() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("RogueSpear.exe"), b"base").unwrap();
        std::fs::write(root.path().join("UrbanOperations.exe"), b"urban").unwrap();
        for name in ["menus.toml", "menus-auto.toml"] {
            put(cache.path().join(crate::sha256::hex(b"urban")).join(name), ONE_SCREEN);
        }
        assert_eq!(Menus::file_in(root.path(), Some(cache.path())), root.path().join("data/menus.toml"));
    }

    #[test]
    fn a_file_in_the_game_folder_goes_before_the_one_the_engine_made_itself() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("game.exe"), b"abc").unwrap();
        let own = put(cache.path().join(crate::sha256::hex(b"abc")).join("menus-auto.toml"), ONE_SCREEN);
        assert_eq!(Menus::file_in(root.path(), Some(cache.path())), own);
        // an empty or broken one counts as none
        for broken in ["", "[screens.a\n"] {
            put(root.path().join("data/menus.toml"), broken);
            assert_eq!(Menus::file_in(root.path(), Some(cache.path())), own, "{broken:?}");
        }
        let there = put(root.path().join("data/menus.toml"), ONE_SCREEN);
        assert_eq!(Menus::file_in(root.path(), Some(cache.path())), there);
    }

    #[test]
    fn the_menus_file_is_found_in_any_letter_case() {
        let root = tempfile::tempdir().unwrap();
        let there = put(root.path().join("DATA/MENUS.TOML"), ONE_SCREEN);
        assert_eq!(Menus::file_in(root.path(), None), there);
    }

    #[test]
    fn a_menus_file_with_no_screen_cannot_be_read() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Menus::read(&put(dir.path().join("menus.toml"), "")).is_err());
    }

    #[test]
    fn the_cache_folder_follows_the_environment() {
        let with = |vars: &[(&str, &str)]| menus_cache_dir_for(|n| vars.iter().find(|(k, _)| *k == n).map(|(_, v)| (*v).into()));
        assert_eq!(with(&[("XDG_CACHE_HOME", "/x/cache"), ("HOME", "/h")]), Some(PathBuf::from("/x/cache/open-rse")));
        assert_eq!(with(&[("XDG_CACHE_HOME", "relative"), ("HOME", "/h")]), Some(PathBuf::from("/h/.cache/open-rse")));
        assert_eq!(with(&[]), None);
    }
}
