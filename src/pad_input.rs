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
    // The pad as read by the last `poll`, for a user that wants the stick values themselves
    state: Option<rogue_reborn::pad::PadState>,
    last: Option<std::time::Instant>,
    // Whether the open pad's left stick has been read centred once (`pad::settle_stick`)
    #[cfg(feature = "pad")]
    settled: bool,
    // Whether the stick's reading before it was centred has been printed for this pad
    #[cfg(feature = "pad")]
    noted: bool,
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

    /// Modern handling: the aim blend the stick's slowing is eased in with (none: it is whole at the press)
    pub fn set_aim_ease(&mut self, blend: Option<f32>) {
        self.mapper.aim_ease = blend;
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
                Some(mut state) => {
                    let (was, read) = (self.settled, (state.lx, state.ly));
                    rogue_reborn::pad::settle_stick(&mut state, &mut self.settled, self.mapper.cfg.move_dead_zone);
                    if !self.settled && !self.noted {
                        self.noted = true;
                        eprintln!("[pad] the left stick reads ({:.2}, {:.2}) before it was centred: not taken until it is", read.0, read.1);
                    }
                    if !was && self.settled && self.noted {
                        eprintln!("[pad] the left stick is centred");
                    }
                    let out = self.mapper.update(&state, dt, aiming);
                    self.state = Some(state);
                    return out;
                }
                None => {
                    eprintln!("[pad] the pad is gone");
                    self.reader = None;
                    self.state = None;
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

    /// The pad as the last `poll` read it; none with no pad open
    pub fn state(&self) -> Option<&rogue_reborn::pad::PadState> {
        self.state.as_ref()
    }

    /// The pad tuning in use
    pub fn cfg(&self) -> &MapperCfg {
        &self.mapper.cfg
    }

    /// How far the left stick is pushed (see `Mapper::walk_push`)
    pub fn walk_push(&self) -> u8 {
        self.mapper.walk_push()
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
                self.settled = false;
                self.noted = false;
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

    /// How the pad in use prints its buttons: a Steam Controller (or Steam's virtual pad) has its
    /// own, a DualSense names its face buttons cross, circle, and any other pad is an Xbox's
    pub fn labels(&self) -> rogue_reborn::testrun_keys::PadLabels {
        use rogue_reborn::testrun_keys::PadLabels;
        #[cfg(feature = "pad")]
        {
            use rogue_reborn::pad::detect::Kind;
            match self.reader.as_ref().map(|r| r.kind) {
                Some(Kind::DualSense) => PadLabels::PlayStation,
                Some(k) if k.is_steam_controller() || k == Kind::SteamVirtual => PadLabels::Steam,
                _ => PadLabels::Xbox,
            }
        }
        #[cfg(not(feature = "pad"))]
        {
            PadLabels::Xbox
        }
    }

    /// The keys went to a new owner (the console, the lobby): the pad's held inputs are
    /// let go; a button still held counts again only once it is let go and pressed anew
    pub fn let_go(&mut self) {
        self.mapper.release_all();
    }
}
