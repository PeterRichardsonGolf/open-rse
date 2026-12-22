//! Dev checks of where a character stands, for the debug dump and the campaign runner: how far it
//! has gone from where it was put, the solid faces its body cuts (a character left inside a prop,
//! out of every team's sight), and which operatives have a clear chest ray to it now. Nothing in
//! the game reads them.

use super::terrorist::kneels;

impl super::Sim {
    /// Dev lines about character `i` (none for a dead one): how far it is from where it was put
    /// and that from its mission's start point, the solid faces its body cuts (as it stands or
    /// kneels), and which operatives have a clear ray to its chest now. The ray is only a line of
    /// sight: whether a team has seen it goes by the team's own rules (facing, reach, alertness)
    pub fn stuck_lines(&self, i: usize) -> Vec<String> {
        let Some(n) = self.npcs.get(i) else { return Vec::new() };
        if n.health.is_dead() {
            return Vec::new();
        }
        let params = self.world.params();
        let low = kneels(n.stance);
        let feet = [n.pos[0], n.floor, n.pos[2]];
        let flat = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        let mut out = Vec::new();
        if let (Some(start), Some(put)) = (n.mission_start, n.placed_at) {
            out.push(format!("    {:.0} units across and {:.0} up or down from where it was put, which is {:.0} across from its start point ({:.0}, {:.0}, {:.0})",
                flat(feet, put), feet[1] - put[1], flat(put, start), start[0], start[1], start[2]));
        }
        let faces = self.world.body_overlap(feet, params.body_height(low), params.radius);
        if !faces.is_empty() {
            let mut names: Vec<String> = faces.iter().map(|f| {
                let m = f.material.and_then(|m| self.level.materials.materials.get(m)).map_or("?", |m| m.filename.as_str());
                format!("{m} (room {}{})", f.room.map_or("none".to_string(), |r| r.to_string()), if f.culled { ", culled now" } else { "" })
            }).collect();
            names.sort();
            names.dedup();
            let deepest = faces.iter().map(|f| f.gap).fold(f32::INFINITY, f32::min);
            out.push(format!("    BODY CUTS SOLID: {} faces, axis {deepest:.0} units from the nearest: {}", faces.len(), names.join(", ")));
        }
        let chest = [feet[0], feet[1] + CHEST * params.body_height(low), feet[2]];
        let seeing: Vec<String> = self.players.iter().enumerate()
            .filter(|(_, p)| p.active && p.respawn_at.is_none() && p.hp > 0.0)
            .filter(|&(slot, _)| {
                let eye = self.eye(slot);
                self.bot_sight_reach(eye, chest) >= crate::util::dist3(eye, chest) - crate::sim::tactical::planner::LINE_SLACK
            })
            .map(|(slot, _)| format!("p{slot}"))
            .collect();
        out.push(format!("    clear chest ray from an operative now: {}", if seeing.is_empty() { "none".to_string() } else { seeing.join(", ") }));
        out
    }
}

/// The chest the ray is checked to, as a share of the body's height (the point `terrorist_report` uses)
const CHEST: f32 = 0.65;
/// How far above the feet the dev camera stands for its view from above: a dev-camera setting, no game rule
const TOP_HEIGHT: f32 = 600.0;
/// How far behind the eyes the dev camera stands, so the body does not fill the picture: a dev-camera setting, no game rule
const BEHIND: f32 = 80.0;
/// ... and how far short of a wall behind it, when one is nearer: a dev-camera setting, no game rule
const SHORT_OF_WALL: f32 = 10.0;

impl super::Sim {
    /// A dev camera at character `i` (`npc`) or player `i`: its place, yaw and pitch as
    /// `--view-fixed` takes them, and the feet to start the view's rooms from. `top`: above it,
    /// looking straight down; else behind its eyes (as it stands or kneels), looking the way it
    /// faces, pulled in short of a wall behind it
    pub fn actor_camera(&self, npc: bool, i: usize, top: bool) -> Option<([f32; 5], [f32; 3])> {
        let params = self.world.params();
        let (feet, yaw, low) = if npc {
            let n = self.npcs.get(i)?;
            ([n.pos[0], n.floor, n.pos[2]], -n.yaw, kneels(n.stance))
        } else {
            let p = self.players.get(i).filter(|p| p.active)?;
            (p.player.pos, super::dequantize(p.look.0), p.player.crouched)
        };
        if top {
            return Some(([feet[0], feet[1] + TOP_HEIGHT, feet[2], yaw, -89.0], feet));
        }
        let f = super::movement::forward(yaw, 0.0);
        // `forward` is in camera space (z flipped): back along it in map space
        let back = [-f[0], 0.0, f[2]];
        let head = [feet[0], feet[1] + params.eye(low), feet[2]];
        let room = self.world.raycast(head, back, BEHIND + SHORT_OF_WALL).map_or(BEHIND, |d| (d - SHORT_OF_WALL).clamp(0.0, BEHIND));
        Some(([head[0] + back[0] * room, head[1], head[2] + back[2] * room, yaw, 0.0], feet))
    }
}

#[cfg(test)]
mod tests {
    use crate::collision::{CollisionWorld, Params};
    use crate::sim::characters::Npc;
    use std::rc::Rc;

    /// The demo level's sim, its collision a floor with one crate, a character at `feet` put at `put`
    fn crate_sim(feet: [f32; 3], put: [f32; 3]) -> crate::sim::Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::floor_with_boxes(0.0, 4000.0, &[([-150.0, 0.0, -150.0], [150.0, 300.0, 150.0])]);
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let npc = Npc { pos: feet, floor: feet[1], mission_start: Some([put[0] - 100.0, put[1], put[2]]), placed_at: Some(put), ..Npc::default() };
        let mut sim = crate::sim::Sim::new(level, world, config, None, vec![npc]);
        sim.add_player([0.0, 0.0, -1200.0]);
        sim
    }

    // A character 2 units inside the crate's front face is named as inside it, with how far it
    // went from where it was put; one standing clear is not
    #[test]
    fn a_character_inside_a_crate_is_named_with_how_far_it_moved() {
        let sim = crate_sim([0.0, 0.0, 148.0], [0.0, 0.0, 400.0]);
        let lines = sim.stuck_lines(0).join("\n");
        assert!(lines.contains("BODY CUTS SOLID"), "{lines}");
        assert!(lines.contains("252 units across and 0 up or down from where it was put"), "{lines}");
        assert!(lines.contains("100 across from its start point"), "{lines}");
        let clear = crate_sim([0.0, 0.0, 400.0], [0.0, 0.0, 400.0]).stuck_lines(0).join("\n");
        assert!(!clear.contains("INSIDE SOLID"), "{clear}");
        assert!(clear.contains("0 units across and 0 up or down from where it was put"), "{clear}");
    }

    // Which operatives could see it now: the crate stands between the operative and a character
    // behind it, and nothing between it and one beside it
    #[test]
    fn the_operatives_with_a_clear_line_are_listed() {
        let hidden = crate_sim([0.0, 0.0, 400.0], [0.0, 0.0, 400.0]).stuck_lines(0).join("\n");
        assert!(hidden.contains("clear chest ray from an operative now: none"), "{hidden}");
        let seen = crate_sim([800.0, 0.0, 0.0], [800.0, 0.0, 0.0]).stuck_lines(0).join("\n");
        assert!(seen.contains("clear chest ray from an operative now: p0"), "{seen}");
    }

    // A dead character, or one placed by no mission, has no lines
    #[test]
    fn a_dead_or_unplaced_character_has_no_lines() {
        let mut sim = crate_sim([0.0, 0.0, 148.0], [0.0, 0.0, 400.0]);
        sim.npcs[0].health.hp = 0.0;
        sim.npcs[0].health.state = crate::combat::NpcState::Dead { motion: "x", start: 0.0 };
        assert!(sim.stuck_lines(0).is_empty());
        let mut sim = crate_sim([0.0, 0.0, 400.0], [0.0, 0.0, 400.0]);
        sim.npcs[0].placed_at = None;
        sim.npcs[0].mission_start = None;
        assert!(!sim.stuck_lines(0).join("\n").contains("units from"));
    }

    // The F2 dump's terrorist lines carry them
    #[test]
    fn the_dump_lines_of_a_terrorist_say_it_is_inside_a_crate() {
        let mut sim = crate_sim([0.0, 0.0, 148.0], [0.0, 0.0, 400.0]);
        sim.npcs[0].mind = Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3));
        let report = sim.terrorist_report(0);
        assert!(report[0].contains("BODY CUTS SOLID"), "{}", report[0]);
    }

    // A dev camera at a character: from above, looking straight down at its feet; or behind its
    // eyes, looking the way it faces (map yaw a is the camera's -a)
    #[test]
    fn a_camera_is_put_above_or_behind_a_character() {
        let mut sim = crate_sim([0.0, 0.0, 400.0], [0.0, 0.0, 400.0]);
        sim.npcs[0].yaw = 90.0;
        let (top, feet) = sim.actor_camera(true, 0, true).unwrap();
        assert_eq!(feet, [0.0, 0.0, 400.0]);
        assert_eq!([top[0], top[2], top[4]], [0.0, 400.0, -89.0]);
        assert!(top[1] > 400.0, "{top:?}");
        let (eye, _) = sim.actor_camera(true, 0, false).unwrap();
        // Facing +x, so the camera stands back toward -x, looking along it
        assert!(eye[0] < 0.0 && (eye[2] - 400.0).abs() < 1e-3, "{eye:?}");
        assert_eq!(eye[3], -90.0);
        let f = crate::sim::movement::forward(eye[3], eye[4]);
        assert!(f[0] > 0.9, "the camera looks the way the character faces: {f:?}");
        assert!(sim.actor_camera(true, 5, false).is_none());
        assert!(sim.actor_camera(false, 0, true).is_some());
    }

    // A kneeling character is measured as kneeling: a screen at standing chest height that leaves
    // the kneeling chest open does not hide it, and its camera stands at its kneeling eyes (review I2)
    #[test]
    fn a_kneeling_character_is_measured_kneeling() {
        let mut sim = crate_sim([800.0, 0.0, 0.0], [800.0, 0.0, 0.0]);
        sim.npcs[0].stance = Some(crate::mission::Stance::Kneel);
        let params = *sim.world.params();
        let (cam, _) = sim.actor_camera(true, 0, false).unwrap();
        assert_eq!(cam[1], params.eye(true));
        assert!(sim.stuck_lines(0).join("\n").contains("p0"));
    }

    // The character's view from behind is pulled in short of a wall behind it (review I4)
    #[test]
    fn the_camera_behind_a_character_stops_short_of_a_wall() {
        // Facing +z with the crate's far face 40 units behind it
        let mut sim = crate_sim([0.0, 0.0, 190.0], [0.0, 0.0, 190.0]);
        sim.npcs[0].yaw = 0.0;
        let (cam, _) = sim.actor_camera(true, 0, false).unwrap();
        assert!(cam[2] > 150.0, "the camera stays in front of the crate's face: {cam:?}");
    }
}
