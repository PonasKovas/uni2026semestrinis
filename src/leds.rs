//! Both LEDs, shared: the heartbeat task blinks the yellow one, the intro drives both to the beat.

use core::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering},
};

use embassy_stm32::gpio::Output;
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embassy_time::Timer;

struct Leds {
    yellow: Output<'static>,
    red: Output<'static>,
}

static LEDS: Mutex<CriticalSectionRawMutex, RefCell<Option<Leds>>> = Mutex::new(RefCell::new(None));

/// While set, the heartbeat leaves the yellow LED alone (the intro blinks it to the beat).
pub static PARTY: AtomicBool = AtomicBool::new(false);

pub fn init(yellow: Output<'static>, red: Output<'static>) {
    LEDS.lock(|l| *l.borrow_mut() = Some(Leds { yellow, red }));
}

fn with(f: impl FnOnce(&mut Leds)) {
    LEDS.lock(|l| {
        if let Some(l) = l.borrow_mut().as_mut() {
            f(l)
        }
    });
}

/// LED2, PA8
pub fn yellow(on: bool) {
    with(|l| l.yellow.set_level(on.into()));
}

/// LED3, PB15
pub fn red(on: bool) {
    with(|l| l.red.set_level(on.into()));
}

/// 2 Hz blink: proof of life.
#[embassy_executor::task]
pub async fn heartbeat_task() -> ! {
    loop {
        Timer::after_millis(250).await;
        if !PARTY.load(Ordering::Relaxed) {
            with(|l| l.yellow.toggle());
        }
    }
}
