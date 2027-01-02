//! After a flash, after night vision and over a fallen man the picture comes back from black: the faces of the rooms, the
//! sky, the models and the marks are drawn at `b` of their colours, and what gives off its own light is not. Each corner's
//! red, green and blue are multiplied by `b` and its opacity is left, by a further texture unit, so the draw calls need
//! no change of their own.

use std::cell::Cell;

use crate::opengl::*;

/// Every pass of the frame's drawing, and whether it is dark at `b`. A blood pool, a spark, a chip, smoke, a burst, a rain
/// drop, a snow flake and a lamp's glow keep their own brightness, as do the pictures that go with the HUD.
pub const PASSES: [(&str, bool); 24] = [
    ("draw_world", true),
    ("draw_characters", true),
    ("draw_blast_lights", true),
    ("draw_door_lights", true),
    ("draw_holes", true),
    ("draw_pools", false),
    ("draw_effects", false),
    ("breach_model", true),
    ("draw_sprays", false),
    ("draw_panes", true),
    ("draw_hit_bits", false),
    ("draw_casings", true),
    ("footprints", true),
    ("rain_drops", false),
    ("rain_splashes", true),
    ("snow_flakes", false),
    ("draw_flashes", true),
    ("draw_outlines", false),
    ("draw_vehicles", true),
    ("draw_gadgets", true),
    ("draw_debris", true),
    ("draw_see_through_leaves", true),
    ("draw_halos", false),
    ("draw_view_model", true),
];

#[derive(Clone, Copy)]
struct State {
    b: f32,
    dark_pass: bool,
    lit: bool,
    // The unit is switched on
    on: bool,
    // The plain white picture the unit needs to run, once made
    white: u32,
}

const CLEAR: State = State { b: 1.0, dark_pass: false, lit: false, on: false, white: 0 };

thread_local! {
    static STATE: Cell<State> = const { Cell::new(CLEAR) };
}

/// The unit the dark goes on: the first is the picture's and the second the baked light's
const UNIT: u32 = gl::TEXTURE2;

/// The brightness of the picture being drawn, 1 in an ordinary one
pub fn level() -> f32 {
    STATE.get().b
}

/// Starts a picture drawn at `b`. At 1 nothing of the drawing changes. False where the driver has no unit for it, and
/// the picture stays at full brightness.
pub fn frame(b: f32) -> bool {
    let mut s = STATE.get();
    (s.b, s.dark_pass, s.lit) = (1.0, false, false);
    if b >= 1.0 {
        STATE.set(s);
        return true;
    }
    let mut units = 0;
    unsafe { glGetIntegerv(GL_MAX_TEXTURE_UNITS, &mut units) };
    if units < 3 {
        STATE.set(s);
        return false;
    }
    if s.white == 0 {
        s.white = crate::opengl::upload_rgba_to_gl(1, 1, &[255; 4]).unwrap_or(0);
    }
    if s.white == 0 {
        STATE.set(s);
        return false;
    }
    unsafe {
        gl::ActiveTexture(UNIT);
        glBindTexture(GL_TEXTURE_2D, s.white);
        for (name, value) in [
            (GL_TEXTURE_ENV_MODE, GL_COMBINE),
            (GL_COMBINE_RGB, GL_MODULATE),
            (GL_SOURCE0_RGB, GL_PREVIOUS),
            (GL_SOURCE1_RGB, GL_CONSTANT),
            (GL_COMBINE_ALPHA, gl::REPLACE),
            (GL_SOURCE0_ALPHA, GL_PREVIOUS),
        ] {
            glTexEnvi(GL_TEXTURE_ENV, name, value as i32);
        }
        glTexEnvfv(GL_TEXTURE_ENV, GL_TEXTURE_ENV_COLOR, [b, b, b, 1.0].as_ptr());
        gl::ActiveTexture(gl::TEXTURE0);
    }
    s.b = b;
    STATE.set(s);
    true
}

/// What is drawn next is the pass `name` of `PASSES`
pub fn pass(name: &str) {
    let mut s = STATE.get();
    s.dark_pass = PASSES.iter().any(|&(n, dark)| n == name && dark);
    apply(s);
}

/// What is drawn next is lit by lights that have the dark in them already, or is no longer
pub fn lit(lit: bool) {
    let mut s = STATE.get();
    s.lit = lit;
    apply(s);
}

/// The scene is drawn: what follows keeps its own brightness
pub fn end() {
    let mut s = STATE.get();
    (s.dark_pass, s.lit) = (false, false);
    apply(s);
    s = STATE.get();
    s.b = 1.0;
    STATE.set(s);
}

fn apply(mut s: State) {
    let want = wants(s.b, s.dark_pass, s.lit);
    if want != s.on {
        unsafe {
            gl::ActiveTexture(UNIT);
            if want { glEnable(GL_TEXTURE_2D) } else { glDisable(GL_TEXTURE_2D) }
            gl::ActiveTexture(gl::TEXTURE0);
        }
        s.on = want;
    }
    STATE.set(s);
}

/// A fog's colour at `b`; its distances stay
pub fn dim_fog((color, start, end): ([f32; 3], f32, f32), b: f32) -> ([f32; 3], f32, f32) {
    (color.map(|c| c * b), start, end)
}

/// Whether the texture unit that darkens is on: at a brightness under 1, in a pass that is dark, for what is not lit by
/// lights that have the dark in them already
fn wants(b: f32, dark_pass: bool, lit: bool) -> bool {
    b < 1.0 && dark_pass && !lit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_has_every_pass_dark_or_not() {
        let dark = ["draw_world", "draw_characters", "draw_blast_lights", "draw_door_lights", "draw_holes", "breach_model", "draw_panes", "draw_casings", "footprints",
            "rain_splashes", "draw_flashes", "draw_vehicles", "draw_gadgets", "draw_debris", "draw_see_through_leaves", "draw_view_model"];
        let not = ["draw_pools", "draw_effects", "draw_sprays", "draw_hit_bits", "rain_drops", "snow_flakes", "draw_halos", "draw_outlines"];
        let want: std::collections::BTreeMap<&str, bool> = dark.iter().map(|&n| (n, true)).chain(not.iter().map(|&n| (n, false))).collect();
        assert_eq!(PASSES.into_iter().collect::<std::collections::BTreeMap<_, _>>(), want);
        assert_eq!(PASSES.len(), want.len(), "each named once");
    }

    #[test]
    fn nothing_changes_in_a_picture_at_full_brightness() {
        assert!(wants(0.5, true, false));
        assert!(!wants(1.0, true, false), "b = 1");
        assert!(!wants(0.5, false, false), "a pass that is not dark");
        assert!(!wants(0.5, true, true), "lit by lights that have the dark in them");
    }

    #[test]
    fn a_rooms_fog_goes_toward_black_with_the_picture() {
        let (color, start, end) = dim_fog(([0.4, 0.5, 0.6], 100.0, 900.0), 0.5);
        assert!((color[0] - 0.2).abs() < 1e-6 && (color[1] - 0.25).abs() < 1e-6 && (color[2] - 0.3).abs() < 1e-6, "{color:?}");
        assert_eq!((start, end), (100.0, 900.0));
    }

    /// The calls of `source` from `from` to `to` that draw, each with the pass set last before it
    fn passes_of(source: &str, from: &str, to: &str) -> Vec<(String, String)> {
        let frame = &source[source.find(from).expect("start")..];
        let frame = &frame[..frame.find(to).expect("end")];
        let mut pass = String::new();
        let mut out = Vec::new();
        for line in frame.lines().filter(|l| !l.trim_start().starts_with("//")) {
            if let Some(name) = line.split("dark::pass(\"").nth(1).and_then(|r| r.split('"').next()) {
                pass = name.to_string();
            }
            for (at, _) in line.match_indices('(') {
                let head = &line[..at];
                let name = &head[head.rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':')).map_or(0, |i| i + 1)..];
                let last = name.rsplit("::").next().unwrap_or(name);
                if last.starts_with("draw_") || name.ends_with("footprints::draw") {
                    out.push((name.trim_start_matches("crate::render::").to_string(), pass.clone()));
                }
            }
        }
        out
    }

    // Each call that draws in the frame comes after its pass is set; a new one fails here until it is in the table
    #[test]
    fn every_pass_of_the_frame_sets_whether_it_is_dark() {
        // These two set a pass of their own for each part, as `draw_door_holes` and `draw_front_effects` do by what they call
        let mixed = ["draw_marks", "weather::draw_weather", "effects::draw_door_holes", "effects::draw_front_effects"];
        let calls = passes_of(include_str!("../main.rs"), "dark::frame(", "dark::end();");
        let pass_for = |call: &str| match call {
            "world::draw_see_through_leaves" => "draw_see_through_leaves",
            "gadgets::draw_vehicles" => "draw_vehicles",
            "gadgets::draw_world" => "draw_gadgets",
            "gadgets::draw_debris" => "draw_debris",
            "footprints::draw" => "footprints",
            other => other,
        }.to_string();
        assert!(calls.len() > 15, "{calls:?}");
        for (call, pass) in &calls {
            if !mixed.contains(&call.as_str()) {
                assert_eq!(pass, &pass_for(call), "{call}");
                assert!(PASSES.iter().any(|(n, _)| n == pass), "{pass}");
            }
        }
        let effects = include_str!("effects.rs");
        for f in ["draw_holes", "draw_pools", "draw_effects", "draw_sprays"] {
            let body = &effects[effects.find(&format!("\nfn {f}(")).unwrap_or_else(|| panic!("{f}"))..];
            assert!(body[..body.find("\n}\n").unwrap()].contains(&format!("dark::pass(\"{f}\")")), "{f}");
        }
        assert!(effects.contains("dark::pass(\"breach_model\")"), "the breaching charge's blast model is dark among effects that are not");
        let weather = include_str!("weather.rs");
        let at = |what: &str| weather.find(what).unwrap_or_else(|| panic!("{what}"));
        // The drops or the flakes, then in the rain's branch the splashes' models
        let first = at("dark::pass(if w.rain { \"rain_drops\" } else { \"snow_flakes\" })");
        let splashes = at("dark::pass(\"rain_splashes\")");
        assert!(first < splashes && splashes < at("draw_model_here(model, &spot, &shade)"));
    }
}
