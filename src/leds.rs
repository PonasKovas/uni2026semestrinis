//! Both LEDs, shared: the heartbeat task blinks the yellow one, the game flashes the red one.

use core::cell::RefCell;

use embassy_stm32::gpio::Output;
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embassy_time::Timer;

struct Leds {
    yellow: Output<'static>,
    red: Output<'static>,
}

static LEDS: Mutex<CriticalSectionRawMutex, RefCell<Option<Leds>>> = Mutex::new(RefCell::new(None));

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

/// LED3, PB15
pub fn red(on: bool) {
    with(|l| l.red.set_level(on.into()));
}

/// 2 Hz blink: proof of life.
#[embassy_executor::task]
pub async fn heartbeat_task() -> ! {
    loop {
        Timer::after_millis(250).await;
        with(|l| l.yellow.toggle());
    }
}
