//! The three buttons (pressed = low), turned into events.

use embassy_stm32::gpio::Input;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::Timer;

#[derive(Clone, Copy, PartialEq, Eq, defmt::Format)]
pub enum Event {
    /// BUT0 went down (alone or with others)
    B0,
    /// BUT0 + BUT1 held together for 2 s: switch between analyzer and game
    Toggle,
}

/// Events nobody reads get dropped when this is full, so the buttons never block.
pub static EVENTS: Channel<CriticalSectionRawMutex, Event, 4> = Channel::new();

const POLL_MS: u64 = 20; // also the debounce
const HOLD_MS: u64 = 2000;

#[embassy_executor::task]
pub async fn buttons_task(buttons: [Input<'static>; 3]) -> ! {
    let mut prev = [false; 3];
    let mut held_ms = 0;
    loop {
        Timer::after_millis(POLL_MS).await;
        let now = [buttons[0].is_low(), buttons[1].is_low(), buttons[2].is_low()];

        if now[0] && !prev[0] {
            let _ = EVENTS.try_send(Event::B0);
        }
        if now[0] && now[1] {
            held_ms += POLL_MS;
            if held_ms == HOLD_MS {
                let _ = EVENTS.try_send(Event::Toggle);
            }
        } else {
            held_ms = 0;
        }
        prev = now;
    }
}
