//! Finding a Steam Controller on Linux without SDL: USB ids, and whether its hidraw node can
//! be opened (it cannot without a udev rule, and SDL then falls back to a plain mouse and
//! keyboard).

use std::path::{Path, PathBuf};

pub const VALVE_VENDOR: u16 = 0x28DE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Wired,
    Bluetooth,
    /// The Puck: a wireless receiver.
    Puck,
    /// Steam Input's virtual pad. Steam owns the trackpads and gyro, and this is not the pad.
    SteamVirtual,
    /// An Xbox (XInput) pad
    Xbox,
    /// A DualSense: one touchpad, which aims, and a gyro
    DualSense,
    /// Any other pad SDL knows
    Gamepad,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Wired => "wired",
            Kind::Bluetooth => "Bluetooth",
            Kind::Puck => "Puck receiver",
            Kind::SteamVirtual => "Steam Input virtual pad",
            Kind::Xbox => "Xbox pad",
            Kind::DualSense => "DualSense",
            Kind::Gamepad => "gamepad",
        }
    }

    /// A real Steam Controller, read through its own HID device (trackpad clicks and the
    /// `...` button come as raw joystick buttons, and its keyboard-and-mouse mode is grabbed)
    pub fn is_steam_controller(self) -> bool {
        matches!(self, Kind::Wired | Kind::Bluetooth | Kind::Puck)
    }

    // Which to open when several are plugged in: lower first
    fn rank(self) -> u8 {
        match self {
            Kind::Wired | Kind::Bluetooth | Kind::Puck => 0,
            Kind::Xbox | Kind::DualSense | Kind::Gamepad => 1,
            Kind::SteamVirtual => 2,
        }
    }
}

/// The pad to open among those plugged in: a real Steam Controller, else any other pad, and
/// Steam Input's virtual pad (its buttons and sticks, without the trackpads or gyro) last
pub fn preferred(kinds: &[Kind]) -> Option<usize> {
    (0..kinds.len()).min_by_key(|&i| (kinds[i].rank(), i))
}

/// Which of a pad's touchpads stand for the left and right trackpads. The right one aims; a pad
/// with a single touchpad (a DualSense) aims with it.
pub fn touch_slots(touchpads: u16) -> (Option<u16>, Option<u16>) {
    match touchpads {
        0 => (None, None),
        1 => (None, Some(0)),
        _ => (Some(0), Some(1)),
    }
}

/// Which PlayStation pad it is, where its buttons' names differ (PS3 Select and Start, PS4 Share and Options, PS5
/// Create and Options)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayStationModel {
    Ps3,
    Ps4,
    Ps5,
}

/// The family of a pad, for the pictures its prompts show
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamepadType {
    /// An Xbox 360, One or Series pad, or another XInput pad
    Xbox,
    /// A PS3, PS4 or PS5 pad
    PlayStation,
    /// A Switch Pro pad or Joy-Cons
    Switch,
    /// Steam Input's virtual pad
    SteamVirtual,
    /// A Steam Controller read through its own device
    SteamController,
    /// The Steam Deck's built-in pad
    SteamDeck,
    Other,
}

/// The Steam Deck's built-in pad's USB product id (Valve's vendor id)
pub const STEAM_DECK: u16 = 0x1205;

/// A pad's family: Valve's own pads by their USB ids, any other by the family SDL reports (`sdl`)
pub fn gamepad_type(vendor: u16, product: u16, sdl: GamepadType) -> GamepadType {
    if vendor == VALVE_VENDOR && product == STEAM_DECK {
        return GamepadType::SteamDeck;
    }
    match classify(vendor, product) {
        Some(Kind::SteamVirtual) => GamepadType::SteamVirtual,
        Some(k) if k.is_steam_controller() => GamepadType::SteamController,
        _ => sdl,
    }
}

/// Classifies a USB vendor and product id.
pub fn classify(vendor: u16, product: u16) -> Option<Kind> {
    if vendor != VALVE_VENDOR {
        return None;
    }
    match product {
        0x1302 => Some(Kind::Wired),
        0x1303 => Some(Kind::Bluetooth),
        0x1304 | 0x1305 => Some(Kind::Puck),
        0x11FF => Some(Kind::SteamVirtual),
        _ => None,
    }
}

/// Parses a uevent `HID_ID=BBBB:VVVVVVVV:PPPPPPPP` value into (bus, vendor, product).
pub fn parse_hid_id(v: &str) -> Option<(u16, u16, u16)> {
    let mut it = v.trim().split(':');
    let bus = u32::from_str_radix(it.next()?, 16).ok()?;
    let vendor = u32::from_str_radix(it.next()?, 16).ok()?;
    let product = u32::from_str_radix(it.next()?, 16).ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((
        u16::try_from(bus).ok()?,
        u16::try_from(vendor).ok()?,
        u16::try_from(product).ok()?,
    ))
}

/// A Steam Controller hidraw node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidrawPad {
    pub node: PathBuf,
    pub kind: Kind,
}

/// Lists Steam Controller hidraw nodes: reads `<sys>/class/hidraw/*/device/uevent` and names
/// the node `<dev>/<hidrawN>`. Both roots are parameters so tests can use a fake tree.
pub fn scan_hidraw(sys: &Path, dev: &Path) -> Vec<HidrawPad> {
    let Ok(rd) = std::fs::read_dir(sys.join("class/hidraw")) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in rd.flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("device/uevent")) else {
            continue;
        };
        let Some(id) = text.lines().find_map(|l| l.strip_prefix("HID_ID=")) else {
            continue;
        };
        let Some((_, vendor, product)) = parse_hid_id(id) else {
            continue;
        };
        if let Some(kind) = classify(vendor, product) {
            found.push(HidrawPad {
                node: dev.join(entry.file_name()),
                kind,
            });
        }
    }
    found.sort_by(|a, b| a.node.cmp(&b.node));
    found
}

/// Whether the node opens read-write, as SDL's HIDAPI driver needs.
pub fn openable(node: &Path) -> bool {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(node)
        .is_ok()
}

/// What the machine offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Presence {
    None,
    /// Only Steam's virtual pad: Steam Input is driving the real one.
    SteamVirtualOnly,
    /// A real pad that this user can open.
    Ready(Kind),
    /// A real pad that this user cannot open (needs the udev rule).
    Blocked(Kind, PathBuf),
}

/// Decides from the scan, with `can_open` standing in for [`openable`].
pub fn presence(pads: &[HidrawPad], can_open: impl Fn(&Path) -> bool) -> Presence {
    let mut blocked = None;
    let mut virt = false;
    for p in pads {
        match p.kind {
            Kind::SteamVirtual => virt = true,
            kind if can_open(&p.node) => return Presence::Ready(kind),
            kind => blocked = blocked.or(Some((kind, p.node.clone()))),
        }
    }
    match (blocked, virt) {
        (Some((k, n)), _) => Presence::Blocked(k, n),
        (None, true) => Presence::SteamVirtualOnly,
        (None, false) => Presence::None,
    }
}

/// Scans the real system.
pub fn detect() -> Presence {
    presence(&scan_hidraw(Path::new("/sys"), Path::new("/dev")), openable)
}

/// The line to show the player, if there is something to tell them.
pub fn advice(p: &Presence) -> Option<String> {
    match p {
        Presence::None => None,
        Presence::Ready(_) => None,
        Presence::SteamVirtualOnly => Some(
            "Steam Controller: Steam Input is driving the pad (virtual pad only), so the \
             trackpads and gyro are Steam's. Turn Steam Input off for this game to use them."
                .into(),
        ),
        Presence::Blocked(k, n) => Some(format!(
            "Steam Controller ({}) found at {} but this user cannot open it. Install \
             tools/udev/70-steam-controller.rules into /etc/udev/rules.d, run \
             `udevadm control --reload && udevadm trigger`, and replug the pad.",
            k.label(),
            n.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A real Steam Controller first, then any other pad, and Steam Input's virtual pad last
    #[test]
    fn a_real_steam_controller_is_preferred_then_any_pad() {
        let pick = |kinds: &[Kind]| preferred(kinds);
        assert_eq!(pick(&[Kind::SteamVirtual, Kind::Xbox, Kind::Bluetooth]), Some(2));
        assert_eq!(pick(&[Kind::SteamVirtual, Kind::DualSense]), Some(1));
        assert_eq!(pick(&[Kind::Gamepad, Kind::Xbox]), Some(0), "the first of equals");
        assert_eq!(pick(&[Kind::SteamVirtual]), Some(0));
        assert_eq!(pick(&[]), None);
        assert!(Kind::Puck.is_steam_controller() && !Kind::Xbox.is_steam_controller() && !Kind::SteamVirtual.is_steam_controller());
    }

    // The right trackpad aims: a DualSense's one touchpad is it; a pad with none aims with its stick
    #[test]
    fn the_aiming_touchpad_is_the_right_one_or_the_only_one() {
        assert_eq!(touch_slots(0), (None, None));
        assert_eq!(touch_slots(1), (None, Some(0)));
        assert_eq!(touch_slots(2), (Some(0), Some(1)));
    }

    #[test]
    fn classifies_known_ids() {
        assert_eq!(classify(0x28DE, 0x1302), Some(Kind::Wired));
        assert_eq!(classify(0x28DE, 0x1303), Some(Kind::Bluetooth));
        assert_eq!(classify(0x28DE, 0x1304), Some(Kind::Puck));
        assert_eq!(classify(0x28DE, 0x1305), Some(Kind::Puck));
        assert_eq!(classify(0x28DE, 0x11FF), Some(Kind::SteamVirtual));
        assert_eq!(classify(0x28DE, 0x1142), None, "an older Valve device");
        assert_eq!(classify(0x045E, 0x1302), None, "wrong vendor");
    }

    #[test]
    fn valves_pads_are_known_by_their_usb_ids_and_the_rest_by_sdls_family() {
        assert_eq!(gamepad_type(0x28DE, 0x1205, GamepadType::Other), GamepadType::SteamDeck);
        assert_eq!(gamepad_type(0x28DE, 0x11FF, GamepadType::Xbox), GamepadType::SteamVirtual, "Steam's virtual pad says it is an Xbox pad");
        for p in [0x1302, 0x1303, 0x1304, 0x1305] {
            assert_eq!(gamepad_type(0x28DE, p, GamepadType::Other), GamepadType::SteamController);
        }
        assert_eq!(gamepad_type(0x054C, 0x0CE6, GamepadType::PlayStation), GamepadType::PlayStation);
        assert_eq!(gamepad_type(0x045E, 0x0B12, GamepadType::Xbox), GamepadType::Xbox);
        assert_eq!(gamepad_type(0x28DE, 0x1142, GamepadType::Other), GamepadType::Other, "an older Valve device");
    }

    #[test]
    fn parses_hid_ids() {
        assert_eq!(
            parse_hid_id("0005:000028DE:00001303\n"),
            Some((5, 0x28DE, 0x1303))
        );
        assert_eq!(
            parse_hid_id("0018:000004F3:000031C0"),
            Some((0x18, 0x4F3, 0x31C0))
        );
        assert_eq!(parse_hid_id("garbage"), None);
        assert_eq!(parse_hid_id("1:2"), None);
        assert_eq!(parse_hid_id("1:2:3:4"), None);
        assert_eq!(
            parse_hid_id("0005:00128DE0:00001303"),
            None,
            "id above 16 bits"
        );
    }

    fn fake_sys(entries: &[(&str, &str)]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for (node, id) in entries {
            let p = d.path().join("class/hidraw").join(node).join("device");
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(
                p.join("uevent"),
                format!("DRIVER=hid\nHID_ID={id}\nHID_NAME=x\n"),
            )
            .unwrap();
        }
        d
    }

    #[test]
    fn scan_picks_only_steam_controllers() {
        let sys = fake_sys(&[
            ("hidraw0", "0018:000004F3:000031C0"),
            ("hidraw1", "0005:000028DE:00001303"),
            ("hidraw2", "0003:000028DE:000011FF"),
        ]);
        let pads = scan_hidraw(sys.path(), Path::new("/dev"));
        assert_eq!(
            pads,
            vec![
                HidrawPad {
                    node: "/dev/hidraw1".into(),
                    kind: Kind::Bluetooth
                },
                HidrawPad {
                    node: "/dev/hidraw2".into(),
                    kind: Kind::SteamVirtual
                },
            ]
        );
    }

    #[test]
    fn scan_of_a_missing_tree_is_empty() {
        assert!(scan_hidraw(Path::new("/nonexistent-sys"), Path::new("/dev")).is_empty());
    }

    fn pad(n: &str, kind: Kind) -> HidrawPad {
        HidrawPad {
            node: n.into(),
            kind,
        }
    }

    #[test]
    fn presence_covers_each_case() {
        let yes = |_: &Path| true;
        let no = |_: &Path| false;
        assert_eq!(presence(&[], yes), Presence::None);
        assert_eq!(
            presence(&[pad("/dev/hidraw1", Kind::Wired)], yes),
            Presence::Ready(Kind::Wired)
        );
        assert_eq!(
            presence(&[pad("/dev/hidraw1", Kind::Wired)], no),
            Presence::Blocked(Kind::Wired, "/dev/hidraw1".into())
        );
        assert_eq!(
            presence(&[pad("/dev/hidraw3", Kind::SteamVirtual)], yes),
            Presence::SteamVirtualOnly
        );
        // A real pad that opens wins over a virtual one.
        assert_eq!(
            presence(
                &[
                    pad("/dev/hidraw1", Kind::SteamVirtual),
                    pad("/dev/hidraw2", Kind::Puck)
                ],
                yes
            ),
            Presence::Ready(Kind::Puck)
        );
        // Blocked beats virtual-only: the player has a real fixable problem.
        assert!(matches!(
            presence(
                &[
                    pad("/dev/hidraw1", Kind::SteamVirtual),
                    pad("/dev/hidraw2", Kind::Puck)
                ],
                no
            ),
            Presence::Blocked(Kind::Puck, _)
        ));
    }

    #[test]
    fn advice_only_when_there_is_something_to_fix() {
        assert_eq!(advice(&Presence::None), None);
        assert_eq!(advice(&Presence::Ready(Kind::Wired)), None);
        assert!(
            advice(&Presence::SteamVirtualOnly)
                .unwrap()
                .contains("Steam Input")
        );
        let a = advice(&Presence::Blocked(Kind::Wired, "/dev/hidraw4".into())).unwrap();
        assert!(a.contains("/dev/hidraw4") && a.contains("udev"));
    }

    #[test]
    fn openable_reflects_the_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("node");
        std::fs::write(&f, b"").unwrap();
        assert!(openable(&f));
        assert!(!openable(&d.path().join("missing")));
    }
}
