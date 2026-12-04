//! The three buttons (pressed = low), turned into events.
//!
//! - BUT0 alone, on release: [`Event::B0Click`] (start a sweep). On release, so that holding
//!   BUT0 + BUT1 for the game doesn't also start a sweep.
//! - BUT0 down: [`Event::B0Down`] right away (the game flaps on it).
//! - BUT1 / BUT2: cursor right / left, once on press, repeating while held (faster after a
//!   while). Steps add up in [`CURSOR`]; [`Event::Cursor`] says there are some.
//! - BUT0 + BUT1 held for 2 s: [`Event::Toggle`] (analyzer <-> game).
//! - BUT1 + BUT2 held for 2 s: [`Event::Calibrate`].
//! - BUT2 down: [`Event::B2Down`] right away (cancels a calibration).

use core::sync::atomic::{AtomicI32, Ordering};

use embassy_stm32::gpio::Input;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::Timer;

#[derive(Clone, Copy, PartialEq, Eq, defmt::Format)]
pub enum Event {
    B0Down,
    B0Click,
    /// [`CURSOR`] has steps waiting
    Cursor,
    Toggle,
    B2Down,
    Calibrate,
}

/// Events nobody reads get dropped when this is full, so the buttons never block.
pub static EVENTS: Channel<CriticalSectionRawMutex, Event, 4> = Channel::new();

/// Cursor steps not handled yet, + = right. Taking them all at once keeps a fast hold smooth
/// even when a redraw is slower than the repeat.
pub static CURSOR: AtomicI32 = AtomicI32::new(0);

const POLL_MS: u32 = 20; // also the debounce
const HOLD_MS: u32 = 2000;
const REPEAT_AFTER_MS: u32 = 400;
const FAST_AFTER_MS: u32 = 1400;
const REPEAT_MS: u32 = 60;
const FAST_REPEAT_MS: u32 = 20;

#[embassy_executor::task]
pub async fn buttons_task(buttons: [Input<'static>; 3]) -> ! {
    let mut prev = [false; 3];
    let mut b0_alone = false;
    let mut toggle_ms = 0;
    let mut cal_ms = 0;
    // per cursor button (BUT1, BUT2): how long held alone, time since the last repeat
    let mut held = [(0u32, 0u32); 2];
    loop {
        Timer::after_millis(POLL_MS as u64).await;
        let now = [
            buttons[0].is_low(),
            buttons[1].is_low(),
            buttons[2].is_low(),
        ];

        if now[0] && !prev[0] {
            let _ = EVENTS.try_send(Event::B0Down);
            b0_alone = true;
        }
        if now[0] && (now[1] || now[2]) {
            b0_alone = false;
        }
        if !now[0] && prev[0] && b0_alone {
            let _ = EVENTS.try_send(Event::B0Click);
        }

        for (k, (button, step)) in [(1, 1), (2, -1)].into_iter().enumerate() {
            let other = 3 - button;
            let alone = now[button] && !now[0] && !now[other];
            if alone && !prev[button] {
                cursor(step);
                held[k] = (0, 0);
            } else if alone {
                let (ms, since) = &mut held[k];
                *ms += POLL_MS;
                if *ms >= REPEAT_AFTER_MS {
                    *since += POLL_MS;
                    let every = if *ms < FAST_AFTER_MS {
                        REPEAT_MS
                    } else {
                        FAST_REPEAT_MS
                    };
                    if *since >= every {
                        *since = 0;
                        cursor(step);
                    }
                }
            } else {
                held[k] = (0, 0);
            }
        }

        if now[2] && !prev[2] {
            let _ = EVENTS.try_send(Event::B2Down);
        }
        hold(now[0] && now[1], &mut toggle_ms, Event::Toggle);
        hold(now[1] && now[2], &mut cal_ms, Event::Calibrate);
        prev = now;
    }
}

/// Sends `event` once when `down` has lasted [`HOLD_MS`].
fn hold(down: bool, ms: &mut u32, event: Event) {
    if down {
        *ms += POLL_MS;
        if *ms == HOLD_MS {
            let _ = EVENTS.try_send(event);
        }
    } else {
        *ms = 0;
    }
}

fn cursor(step: i32) {
    if CURSOR.fetch_add(step, Ordering::Relaxed) == 0 {
        let _ = EVENTS.try_send(Event::Cursor);
    }
}
