//! What a level's preparing says to whoever is showing a loading screen, on the thread that
//! prepares: that it is still at work, so the window can answer the system, and, while the
//! level's map is being made for the first time, how far that is.

use std::cell::Cell;

/// What is told: none for "still at work", or how far a map's making is, out of 100
pub type Listener = fn(Option<u8>);

/// How far a map's making is once its mesh stands and the probes are still to walk: the mesh
/// is nearly all of the making
pub const BUILT: u8 = 90;

thread_local! {
    static LISTENER: Cell<Option<Listener>> = const { Cell::new(None) };
}

/// Who is told from here on, on this thread; none to stop
pub fn listen(listener: Option<Listener>) {
    LISTENER.set(listener);
}

fn tell(at: Option<u8>) {
    if let Some(listener) = LISTENER.get() {
        listener(at);
    }
}

/// Still at work
pub fn alive() {
    tell(None);
}

/// A map's making is this far, out of 100
pub fn percent(done: u8) {
    tell(Some(done));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        pub(crate) static HEARD: RefCell<Vec<Option<u8>>> = const { RefCell::new(Vec::new()) };
    }

    fn hear(at: Option<u8>) {
        HEARD.with_borrow_mut(|h| h.push(at));
    }

    #[test]
    fn a_listener_hears_the_work_and_nobody_once_it_stops() {
        alive();
        listen(Some(hear));
        alive();
        percent(40);
        listen(None);
        percent(90);
        assert_eq!(HEARD.take(), [None, Some(40)]);
    }

    #[test]
    fn a_maps_making_says_how_far_it_is_and_a_map_read_back_says_nothing() {
        let path = "data/map/m01/m01.map";
        if !std::path::Path::new(path).exists() {
            eprintln!("SKIPPED: no {path}");
            return;
        }
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        sim.use_live_ladders(&[]);
        listen(Some(hear));
        let grid = crate::net::tactics::Navigation::for_squad(&sim, path, None).grid;
        let flood = HEARD.take();
        assert!(flood.len() > 1 && flood.iter().all(Option::is_none), "the flood says it is at work, with no figure: {}", flood.len());
        let dir = tempfile::tempdir().unwrap();
        crate::sim::tactical::Tactical::build_in(&sim, &grid, Some(dir.path()));
        let made: Vec<u8> = HEARD.take().into_iter().flatten().collect();
        assert_eq!(made, [0, BUILT, 100]);
        crate::sim::tactical::Tactical::build_in(&sim, &grid, Some(dir.path()));
        assert!(HEARD.take().iter().all(Option::is_none), "read back: no figure");
        listen(None);
    }
}
