//! Windows' console window: the launcher and the game are console programs, so that what they say can be read in a terminal.
//! Opened from the desktop, the launcher got a window of its own for it, which stood behind everything and showed when a game
//! started. The launcher gives such a window back, and what it starts then gets none either.

/// Whether the console was made for this program alone: nobody else is in it (`inside`: how many programs are)
#[cfg(any(windows, test))]
fn made_for_us(inside: u32) -> bool {
    inside == 1
}

#[cfg(windows)]
mod windows {
    use std::os::windows::process::CommandExt;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleProcessList(list: *mut u32, most: u32) -> u32;
        fn FreeConsole() -> i32;
        fn GetStdHandle(which: u32) -> isize;
        fn SetStdHandle(which: u32, handle: isize) -> i32;
        fn GetConsoleMode(handle: isize, mode: *mut u32) -> i32;
    }

    static LEFT: AtomicBool = AtomicBool::new(false);
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// The standard input, output and error, as Windows numbers them
    const STANDARD: [u32; 3] = [-10i32 as u32, -11i32 as u32, -12i32 as u32];

    pub fn leave() {
        // Those that are the console's go with it: a program started later would be handed one that is no more, and Windows
        // then refuses to start it. One sent to a file or a pipe stays
        let mut mode = 0;
        // SAFETY: asks about this program's own handles, and `mode` is written at most
        let gone = STANDARD.map(|which| unsafe { GetConsoleMode(GetStdHandle(which), &mut mode) } != 0);
        let mut list = [0u32; 2];
        // SAFETY: the list holds as many numbers as is said
        let inside = unsafe { GetConsoleProcessList(list.as_mut_ptr(), list.len() as u32) };
        // SAFETY: takes nothing
        if super::made_for_us(inside) && unsafe { FreeConsole() } != 0 {
            LEFT.store(true, Ordering::Relaxed);
            for (which, _) in STANDARD.into_iter().zip(gone).filter(|(_, gone)| *gone) {
                // SAFETY: none at all is a value Windows takes
                unsafe { SetStdHandle(which, 0) };
            }
        }
    }

    pub fn quiet(command: &mut std::process::Command) {
        if LEFT.load(Ordering::Relaxed) {
            command.creation_flags(CREATE_NO_WINDOW);
        }
    }
}

/// Gives back a console window made for this program alone. One it was started in, a terminal's, stays its own
pub fn leave() {
    #[cfg(windows)]
    windows::leave();
}

/// A program started after `leave` gave the window back opens none of its own, and hands that on to what it starts
pub fn quiet(command: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    windows::quiet(command);
    command
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_console_nobody_else_is_in_is_given_back() {
        assert!(super::made_for_us(1));
        // No console, and a terminal's with its shell in it
        assert!(!super::made_for_us(0) && !super::made_for_us(2));
    }
}
