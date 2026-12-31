//! The inventory window: the gun in hand (its fire mode, its picture, its name, its rounds and its
//! magazines) and the four slots of what is carried, drawn in the window's own 158 x 113 units.

use crate::shell::tables::Tables;
use crate::shell::Draw;

use crate::weapon::Mode;

use super::{centred, frame_at, part_rect, Measure, Part, StripFacts, NUMBER_FONT, WORD_FONT};

/// The window's boxes, each (left, top, right, bottom) with the right and bottom included, in the
/// window's own units: the window's outline, the fire mode's strip, the picture, the two number
/// cells, the name, the line under it, and the four slots
const BOXES: [[i32; 4]; 11] = [
    [0, 0, 157, 112],
    [0, 0, 12, 63],
    [12, 0, 157, 63],
    [0, 63, 29, 89],
    [0, 89, 29, 112],
    [29, 63, 157, 76],
    [29, 76, 157, 89],
    [29, 89, 61, 112],
    [61, 89, 93, 112],
    [93, 89, 125, 112],
    [125, 89, 157, 112],
];

/// Which boxes hold the words and the numbers, and the first of the four slots
const ROUNDS_BOX: usize = 3;
const COUNT_BOX: usize = 4;
const NAME_BOX: usize = 5;
const CLASS_BOX: usize = 6;
const SLOT_BOXES: usize = 7;

/// Where the window's art goes in it: the fire mode's icon, the weapon's picture, and a slot's
/// icon from its box's corner
const FIRE_MODE_AT: [f32; 2] = [2.0, 2.0];
const PICTURE_AT: [f32; 2] = [13.0, 1.0];
/// What is inside the picture's box
const PICTURE_CELL: [f32; 2] = [144.0, 62.0];
const SLOT_ICON_FROM_BOX: f32 = 2.0;

/// The frames of the strips of art
const FIRE_MODE_ART: (&str, u32) = ("act_shot_select", 5);
const SLOT_ART_FRAMES: u32 = 2;
const EMPTY_SLOT_ART: &str = "act_inv_empty";

/// The window's draws in the window's own units (its top left is 0, 0)
pub fn iw_in_window(f: &StripFacts, t: &Tables, m: &dyn Measure) -> Vec<Draw> {
    let line = t.colour(Some("RSC_IW_LINE"));
    let words = t.colour(Some("RSC_IW_ROUNDS"));
    let mut out = vec![Draw::Fill { rect: [0.0, 0.0, 158.0, 113.0], colour: t.colour(Some("RSC_IW_FILL")) }];
    // Each box's right and bottom edges are inside it
    out.extend(BOXES.iter().map(|[l, t, r, b]| Draw::Outline { rect: [*l as f32, *t as f32, (r - l + 1) as f32, (b - t + 1) as f32], colour: line }));
    if let Some(item) = &f.item {
        // How a gun fires, or the checker for anything that is not a gun
        let frame = match item.fire {
            Some(Mode::Auto) => 0,
            Some(Mode::Burst) => 1,
            Some(Mode::Single) => 2,
            Some(Mode::Safety) => 3,
            None => 4,
        };
        out.push(frame_at(FIRE_MODE_ART.0, FIRE_MODE_ART.1, frame, FIRE_MODE_AT[0], FIRE_MODE_AT[1]));
        if let Some(picture) = &item.picture {
            // Inside its box: a picture larger than the box is cut
            out.push(Draw::Clip(Some([PICTURE_AT[0], PICTURE_AT[1], PICTURE_CELL[0], PICTURE_CELL[1]])));
            out.push(frame_at(picture, 1, 0, PICTURE_AT[0], PICTURE_AT[1]));
            out.push(Draw::Clip(None));
        }
        let mut say = |font: &str, text: &str, cell: usize| {
            if !text.is_empty() {
                let [x, y] = centred(m, font, text, BOXES[cell], [0.0, 0.0]);
                out.push(Draw::Text { font: font.to_string(), gap: None, text: text.to_string(), x, y, colour: words });
            }
        };
        say(WORD_FONT, &item.name, NAME_BOX);
        if let Some(class) = &item.class {
            say(WORD_FONT, &t.text(class), CLASS_BOX);
        }
        if let Some(rounds) = &item.rounds {
            say(NUMBER_FONT, rounds, ROUNDS_BOX);
        }
        if let Some(count) = &item.count {
            say(NUMBER_FONT, count, COUNT_BOX);
        }
    }
    for (k, slot) in f.slots.iter().enumerate() {
        let [l, t, ..] = BOXES[SLOT_BOXES + k];
        let (art, frame) = match slot {
            Some(s) => (s.icon.as_deref().unwrap_or(EMPTY_SLOT_ART), s.selected as u32),
            None => (EMPTY_SLOT_ART, 0),
        };
        out.push(frame_at(art, SLOT_ART_FRAMES, frame, l as f32 + SLOT_ICON_FROM_BOX, t as f32 + SLOT_ICON_FROM_BOX));
    }
    out
}

/// The window's draws in the panel's units
pub fn iw_draws(f: &StripFacts, t: &Tables, m: &dyn Measure) -> Vec<Draw> {
    let [x, y, ..] = part_rect(Part::Inventory);
    super::shifted(iw_in_window(f, t, m), [x, y])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strip::fakes::{tables, Fixed};
    use crate::strip::{ItemFacts, SlotFacts};
    use crate::weapon::Mode;

    fn outlines(d: &[Draw]) -> Vec<([f32; 4], [u8; 3])> {
        d.iter().filter_map(|d| match d { Draw::Outline { rect, colour } => Some((*rect, *colour)), _ => None }).collect()
    }

    fn bitmaps<'a>(d: &'a [Draw], name: &str) -> Vec<(u32, f32, f32)> {
        d.iter().filter_map(|d| match d { Draw::Bitmap { name: n, frame, x, y, .. } if n == name => Some((*frame, *x, *y)), _ => None }).collect()
    }

    fn texts(d: &[Draw]) -> Vec<(String, String, f32, f32, [u8; 3])> {
        d.iter().filter_map(|d| match d { Draw::Text { font, text, x, y, colour, .. } => Some((font.clone(), text.clone(), *x, *y, *colour)), _ => None }).collect()
    }

    fn gun(fire: Option<Mode>) -> StripFacts {
        let item = ItemFacts { name: "P90".into(), fire, rounds: Some("50".into()), count: Some("3".into()), picture: Some("pw_p90_inv".into()), ..ItemFacts::default() };
        StripFacts { item: Some(item), ..StripFacts::default() }
    }

    #[test]
    fn iw_draws_the_eleven_boxes_in_the_line_colour() {
        let d = iw_in_window(&gun(Some(Mode::Auto)), &tables(), &Fixed(7.0, 10.0));
        let boxes = outlines(&d);
        assert_eq!(boxes.len(), 11);
        assert!(boxes.iter().all(|(_, c)| *c == [59, 212, 248]));
        assert_eq!(boxes[0].0, [0.0, 0.0, 158.0, 113.0]);
        // The right and bottom of a box are inside it: the first slot is 33 wide
        assert_eq!(boxes[7].0, [29.0, 89.0, 33.0, 24.0]);
        // The panel's units put the window at its place
        let d = iw_draws(&gun(Some(Mode::Auto)), &tables(), &Fixed(7.0, 10.0));
        assert_eq!(outlines(&d)[0].0, [160.0, 4.0, 158.0, 113.0]);
    }

    #[test]
    fn the_fire_mode_frame_follows_the_mode() {
        let frame = |f: &StripFacts| bitmaps(&iw_in_window(f, &tables(), &Fixed(7.0, 10.0)), "act_shot_select");
        assert_eq!(frame(&gun(Some(Mode::Auto))), vec![(0, 2.0, 2.0)]);
        assert_eq!(frame(&gun(Some(Mode::Burst))), vec![(1, 2.0, 2.0)]);
        assert_eq!(frame(&gun(Some(Mode::Single))), vec![(2, 2.0, 2.0)]);
        // The safety is the struck-out bullet
        assert_eq!(frame(&gun(Some(Mode::Safety))), vec![(3, 2.0, 2.0)]);
        // Something that is not a gun in hand: the grey checker
        assert_eq!(frame(&gun(None)), vec![(4, 2.0, 2.0)]);
        // Nothing in hand: nothing
        assert!(frame(&StripFacts::default()).is_empty());
    }

    #[test]
    fn rounds_and_magazines_are_centred_in_their_cells() {
        let d = iw_in_window(&gun(Some(Mode::Auto)), &tables(), &Fixed(7.0, 10.0));
        let t = texts(&d);
        // "50" is 14 wide in a cell 30 wide and 27 tall from y 63; "3" is 7 wide in one 24 tall from y 89
        assert!(t.contains(&("IMPACT14".to_string(), "50".to_string(), 8.0, 71.0, [230, 230, 230])), "{t:?}");
        assert!(t.contains(&("IMPACT14".to_string(), "3".to_string(), 11.0, 96.0, [230, 230, 230])), "{t:?}");
    }

    #[test]
    fn the_whole_windows_counter_stands_in_its_bottom_right_corner() {
        let mut t = tables();
        t.colours.insert("RSC_CW_AMMO".to_string(), [230, 230, 230]);
        t.colours.insert("RSC_CW_LOWAMMO".to_string(), [248, 0, 0]);
        let of = |rounds: &str, fire| {
            let item = ItemFacts { rounds: Some(rounds.into()), count: Some("4".into()), fire, ..ItemFacts::default() };
            super::super::corner_draws(Some(&item), 0, &t, &Fixed(7.0, 20.0), [640.0, 480.0])
        };
        let d = of("30", Some(Mode::Auto));
        assert_eq!(bitmaps(&d, "fullscreenammo"), vec![(0, 540.0, 413.0)]);
        let words = |d: &[Draw]| texts(d);
        assert_eq!(words(&d), vec![
            ("IMPACT24_A".to_string(), "4".to_string(), 592.0, 450.0, [230, 230, 230]),
            ("IMPACT24_A".to_string(), "30".to_string(), 592.0, 430.0, [230, 230, 230]),
        ]);
        assert_eq!(words(&of("3", Some(Mode::Auto)))[1].4, [230, 230, 230]);
        assert_eq!(words(&of("2", Some(Mode::Auto)))[1].4, [248, 0, 0], "fewer than three");
        assert_eq!(words(&of("2", Some(Mode::Auto)))[0].4, [230, 230, 230], "the magazines keep their colour");
        assert!(of("30", None).is_empty(), "no gun in hand");
    }

    #[test]
    fn the_name_is_centred_in_its_box_in_the_words_font() {
        let d = iw_in_window(&gun(Some(Mode::Auto)), &tables(), &Fixed(7.0, 10.0));
        // 21 wide in 129, 14 tall box from (29, 63)
        assert!(texts(&d).contains(&("OCRB10".to_string(), "P90".to_string(), 29.0 + 54.0, 63.0 + 2.0, [230, 230, 230])));
    }

    #[test]
    fn the_ammunitions_word_stands_under_the_name_as_the_string_table_words_it() {
        let mut t = tables();
        t.strings.insert("5.7x28mm(FMJ)".into(), "5.7x28mm (FMJ)".into());
        let said = |class: &str| {
            let mut f = gun(Some(Mode::Auto));
            f.item.as_mut().unwrap().class = Some(class.into());
            texts(&iw_in_window(&f, &t, &Fixed(2.0, 10.0))).into_iter().find(|w| w.3 >= 76.0 && w.3 < 89.0)
        };
        // 14 letters 2 wide in the box 129 wide and 14 tall from (29, 76)
        assert_eq!(said("5.7x28mm(FMJ)"), Some(("OCRB10".to_string(), "5.7x28mm (FMJ)".to_string(), 29.0 + 50.0, 76.0 + 2.0, [230, 230, 230])));
        assert_eq!(said("40mm").unwrap().1, "40mm", "no entry: its own word");
    }

    #[test]
    fn the_weapons_picture_is_drawn_inside_its_box() {
        let d = iw_in_window(&gun(Some(Mode::Auto)), &tables(), &Fixed(7.0, 10.0));
        assert_eq!(bitmaps(&d, "pw_p90_inv"), vec![(0, 13.0, 1.0)]);
        // A picture bigger than the box is cut to it
        let at = d.iter().position(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pw_p90_inv")).unwrap();
        assert_eq!(d[at - 1], Draw::Clip(Some([13.0, 1.0, 144.0, 62.0])));
        assert_eq!(d[at + 1], Draw::Clip(None));
    }

    #[test]
    fn the_selected_slot_shows_frame_one() {
        let mut f = gun(Some(Mode::Auto));
        f.slots[0] = Some(SlotFacts { key: None, icon: Some("act_inv_assault".into()), selected: true });
        f.slots[1] = Some(SlotFacts { key: None, icon: Some("act_inv_secondary".into()), selected: false });
        let d = iw_in_window(&f, &tables(), &Fixed(7.0, 10.0));
        assert_eq!(bitmaps(&d, "act_inv_assault"), vec![(1, 31.0, 91.0)]);
        assert_eq!(bitmaps(&d, "act_inv_secondary"), vec![(0, 63.0, 91.0)]);
        // An empty slot has the empty art, as the first frame
        assert_eq!(bitmaps(&d, "act_inv_empty"), vec![(0, 95.0, 91.0), (0, 127.0, 91.0)]);
    }

    #[test]
    fn an_unsettled_cell_draws_blank() {
        // An item with no ammunition says nothing under its name (29, 76 to 157, 89)
        let d = iw_in_window(&gun(Some(Mode::Auto)), &tables(), &Fixed(7.0, 10.0));
        assert!(texts(&d).iter().all(|(_, _, x, y, _)| !(*x >= 29.0 && *y >= 76.0 && *y < 89.0)));
        // A gadget with no count has no number in its cell
        let item = ItemFacts { name: "BINOCULARS".into(), ..ItemFacts::default() };
        let d = iw_in_window(&StripFacts { item: Some(item), ..StripFacts::default() }, &tables(), &Fixed(7.0, 10.0));
        assert_eq!(texts(&d).len(), 1, "only its name");
    }

    #[test]
    fn colours_come_from_the_table() {
        let mut t = tables();
        t.colours.insert("RSC_IW_LINE".into(), [1, 2, 3]);
        t.colours.insert("RSC_IW_ROUNDS".into(), [4, 5, 6]);
        t.colours.insert("RSC_IW_FILL".into(), [7, 8, 9]);
        let d = iw_in_window(&gun(Some(Mode::Auto)), &t, &Fixed(7.0, 10.0));
        assert!(outlines(&d).iter().all(|(_, c)| *c == [1, 2, 3]));
        assert!(texts(&d).iter().all(|(.., c)| *c == [4, 5, 6]));
        assert!(d.contains(&Draw::Fill { rect: [0.0, 0.0, 158.0, 113.0], colour: [7, 8, 9] }));
    }
}
