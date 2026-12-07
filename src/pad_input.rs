//! The game pad in the client (a Steam Controller, an Xbox pad, a DualSense): reads it once a
//! frame and hands its presses and view turns to the input routing (see input.rs). Built without the `pad` feature, or with no
//! pad plugged in, it does nothing.

use rogue_reborn::pad::{Mapper, MapperCfg, PadOut};

#[cfg(feature = "pad")]
use rogue_reborn::pad::sdl::SdlPad;

/// How often to look for a pad when none is open, in seconds
#[cfg(feature = "pad")]
const RETRY_SECS: f32 = 3.0;

#[derive(Default)]
pub struct PadInput {
    enabled: bool,
    #[cfg(feature = "pad")]
    reader: Option<SdlPad>,
    // Seconds until the next look for a pad
    #[cfg(feature = "pad")]
    retry: f32,
    // Whether the advice about a pad this user cannot open has been printed
    #[cfg(feature = "pad")]
    advised: bool,
    mapper: Mapper,
    last: Option<std::time::Instant>,
}

impl PadInput {
    /// Reads a pad when one is plugged in. `RR_PAD_GYRO` (off, always, zoomed) sets the gyro;
    /// zoomed aims with it while +walk is held.
    pub fn on() -> PadInput {
        let mut cfg = MapperCfg::default();
        if let Some(mode) = std::env::var("RR_PAD_GYRO").ok().and_then(|v| rogue_reborn::pad::gyro::GyroMode::parse(&v)) {
            cfg.gyro.mode = mode;
        }
        PadInput { enabled: true, mapper: Mapper::new(cfg), ..PadInput::default() }
    }

    /// The same for the menus, where every button is plain: a d-pad press moves the focus at
    /// once, and no button waits to see whether it is a tap or a hold
    pub fn on_menus() -> PadInput {
        let mut pad = PadInput::on();
        pad.mapper.cfg.timed = false;
        pad
    }

    /// What the pad did since the last call. `aiming`: +walk is held.
    pub fn poll(&mut self, aiming: bool) -> Vec<PadOut> {
        if !self.enabled {
            return Vec::new();
        }
        // A hitch is not a long turn
        let now = std::time::Instant::now();
        let dt = self.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(0.1));
        #[cfg(feature = "pad")]
        {
            if self.reader.is_none() {
                self.retry -= dt;
                if self.retry > 0.0 {
                    return Vec::new();
                }
                self.retry = RETRY_SECS;
                self.open();
            }
            let Some(reader) = self.reader.as_mut() else { return Vec::new() };
            match reader.poll() {
                Some(state) => return self.mapper.update(&state, dt, aiming),
                None => {
                    eprintln!("[pad] the pad is gone");
                    self.reader = None;
                    return self.mapper.release_all();
                }
            }
        }
        #[cfg(not(feature = "pad"))]
        {
            let _ = (dt, aiming);
            Vec::new()
        }
    }

    /// The player runs: a lean a stick click toggled goes, and the key-ups come back
    pub fn drop_lean(&mut self) -> Vec<PadOut> {
        self.mapper.drop_lean()
    }

    #[cfg(feature = "pad")]
    fn open(&mut self) {
        match SdlPad::open() {
            Ok(Some(pad)) => {
                eprintln!("[pad] {} ({}), gyro: {}, trackpads: {}", pad.name, pad.kind.label(), pad.has_gyro, pad.touchpads);
                self.reader = Some(pad);
            }
            Ok(None) => {
                if !self.advised {
                    self.advised = true;
                    if let Some(advice) = rogue_reborn::pad::detect::advice(&rogue_reborn::pad::detect::detect()) {
                        eprintln!("[pad] {advice}");
                    }
                }
            }
            Err(e) => {
                eprintln!("[pad] SDL could not look for a pad: {e}. The pad is off.");
                self.enabled = false;
            }
        }
    }

    /// Whether the pad in use names its face buttons as a PlayStation pad does (cross, circle)
    /// rather than A and B
    pub fn playstation_labels(&self) -> bool {
        #[cfg(feature = "pad")]
        {
            self.reader.as_ref().is_some_and(|r| r.kind == rogue_reborn::pad::detect::Kind::DualSense)
        }
        #[cfg(not(feature = "pad"))]
        {
            false
        }
    }

    /// The keys went to a new owner (the console, the lobby): the pad's held inputs are
    /// forgotten, so that what it still holds is pressed again for the game
    pub fn let_go(&mut self) {
        self.mapper.release_all();
    }
}
