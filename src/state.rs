//! The last sweep and its fit, shared by the screen and the USB drive.
//!
//! Thread mode only (all tasks run on one executor), so the lock never disables interrupts.
//! Nobody holds it across an `await`: the screen reads it inside each strip it draws, the USB
//! drive inside each sector it makes.

use core::{cell::RefCell, mem::MaybeUninit};

use embassy_sync::blocking_mutex::{Mutex, raw::ThreadModeRawMutex};

use crate::{
    fit::Fit,
    measure::{POINTS, Point},
};

pub struct Sweep {
    pub points: [Point; POINTS],
    /// how many of `points` the last (or running) sweep has
    pub measured: usize,
    pub fit: Option<Fit>,
    /// a sweep is running (the USB drive reports "no medium" meanwhile)
    pub busy: bool,
    /// +1 when a sweep is done: the USB drive tells the PC its files changed
    pub version: u32,
}

// Filled in by `init` at boot. A plain initial value would sit in flash as well: `None` of
// an `Option<Fit>` isn't all zero bytes, so it couldn't go in .bss (3 KB of flash).
static SWEEP: Mutex<ThreadModeRawMutex, RefCell<MaybeUninit<Sweep>>> =
    Mutex::new(RefCell::new(MaybeUninit::uninit()));

/// Before anything uses [`with`].
pub fn init() {
    SWEEP.lock(|s| {
        s.borrow_mut().write(Sweep {
            points: [Point::ZERO; POINTS],
            measured: 0,
            fit: None,
            busy: false,
            version: 0,
        });
    });
}

pub fn with<R>(f: impl FnOnce(&mut Sweep) -> R) -> R {
    // init() ran first thing in main
    SWEEP.lock(|s| {
        let mut sweep = s.borrow_mut();
        f(unsafe { sweep.assume_init_mut() })
    })
}
