//! Secret game: Flappy Pig (SKRAIDANTI KIAULĖ). Hold BUT0 + BUT1 for 2 s to get here, and again
//! to go back to the analyzer. BUT0 flaps. A relay clicks for every point, two for a crash.

use core::sync::atomic::{AtomicU32, Ordering};

use embassy_stm32::gpio::Output;
use embassy_time::{Duration, Instant};
use embedded_graphics::{
    mono_font::{
        MonoTextStyle,
        iso_8859_13::{FONT_6X10, FONT_10X20},
    },
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{PrimitiveStyle, PrimitiveStyleBuilder, Rectangle, RoundedRectangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};
use libm::sinf;

use crate::{
    buttons::{EVENTS, Event},
    gfx::{Display, H, Strip, W, hash, put, rgb, vgradient},
    leds,
};

const GRAVITY: f32 = 580.0; // px/s²
const FLAP: f32 = -195.0; // px/s
const MAX_FALL: f32 = 320.0;
const SPEED: f32 = 72.0; // px/s the pipes come at you
const PIPE_W: i32 = 26;
const PIPE_GAP: f32 = 60.0;
const PIPE_EVERY: f32 = 115.0; // px between pipes
const GROUND: i32 = 118;
const PIG_X: i32 = 56;
const PX: i32 = 2; // sprite pixel size

static BEST: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, PartialEq)]
enum State {
    Ready,
    Playing,
    /// since when
    Dead(f32),
}

#[derive(Clone, Copy)]
struct Pipe {
    x: f32,
    gap_y: f32,
    scored: bool,
}

struct Game {
    state: State,
    t: f32,
    y: f32,
    vy: f32,
    flap_t: f32,
    pipes: [Pipe; 3],
    score: u32,
    seed: u32,
    scroll: f32,
}

impl Game {
    fn new(seed: u32) -> Self {
        let mut g = Self {
            state: State::Ready,
            t: 0.0,
            y: 55.0,
            vy: 0.0,
            flap_t: -1.0,
            pipes: [Pipe {
                x: 0.0,
                gap_y: 0.0,
                scored: false,
            }; 3],
            score: 0,
            seed,
            scroll: 0.0,
        };
        for i in 0..3 {
            g.pipes[i] = g.new_pipe(W as f32 + 40.0 + i as f32 * PIPE_EVERY);
        }
        g
    }

    fn new_pipe(&mut self, x: f32) -> Pipe {
        self.seed = self.seed.wrapping_add(1);
        let span = (GROUND as f32 - 2.0 * 24.0 - PIPE_GAP) as u32;
        Pipe {
            x,
            gap_y: 24.0 + PIPE_GAP / 2.0 + (hash(self.seed) % span) as f32,
            scored: false,
        }
    }

    fn flap(&mut self) {
        match self.state {
            State::Ready => {
                self.state = State::Playing;
                self.vy = FLAP;
                self.flap_t = self.t;
            }
            State::Playing => {
                self.vy = FLAP;
                self.flap_t = self.t;
            }
            State::Dead(at) if self.t - at > 0.8 => *self = Game::new(self.seed.wrapping_mul(7)),
            State::Dead(_) => {}
        }
    }

    /// Advances by `dt`, returns what happened for the relays.
    fn update(&mut self, dt: f32) -> Option<Sound> {
        self.t += dt;
        match self.state {
            State::Ready => {
                self.y = 55.0 + sinf(self.t * 4.0) * 5.0;
                self.scroll += SPEED * dt;
                None
            }
            State::Playing => {
                self.scroll += SPEED * dt;
                self.vy = (self.vy + GRAVITY * dt).min(MAX_FALL);
                self.y = (self.y + self.vy * dt).max(0.0);
                let mut sound = None;
                for i in 0..3 {
                    self.pipes[i].x -= SPEED * dt;
                    if self.pipes[i].x < -(PIPE_W as f32) {
                        let last = self.pipes.iter().map(|p| p.x).fold(f32::MIN, f32::max);
                        self.pipes[i] = self.new_pipe(last + PIPE_EVERY);
                    }
                    let p = self.pipes[i];
                    if !p.scored && p.x + (PIPE_W as f32) < PIG_X as f32 {
                        self.pipes[i].scored = true;
                        self.score += 1;
                        sound = Some(Sound::Point);
                    }
                }
                if self.hit() {
                    self.state = State::Dead(self.t);
                    BEST.fetch_max(self.score, Ordering::Relaxed);
                    sound = Some(Sound::Crash);
                }
                sound
            }
            State::Dead(_) => {
                // tumble down to the ground
                self.vy = (self.vy + GRAVITY * dt).min(MAX_FALL);
                self.y = (self.y + self.vy * dt).min((GROUND - 12 * PX) as f32);
                None
            }
        }
    }

    fn hit(&self) -> bool {
        // a little forgiving: the box is smaller than the sprite
        let (x0, x1) = (PIG_X + 4, PIG_X + 16 * PX - 4);
        let (y0, y1) = (self.y as i32 + 4, self.y as i32 + 12 * PX - 3);
        if y1 >= GROUND {
            return true;
        }
        self.pipes.iter().any(|p| {
            let (px0, px1) = (p.x as i32, p.x as i32 + PIPE_W);
            let (gap0, gap1) = (
                (p.gap_y - PIPE_GAP / 2.0) as i32,
                (p.gap_y + PIPE_GAP / 2.0) as i32,
            );
            x1 > px0 && x0 < px1 && (y0 < gap0 || y1 > gap1)
        })
    }
}

enum Sound {
    Point,
    Crash,
}

/// Plays until BUT0 + BUT1 are held again.
pub async fn run(display: &mut Display, relays: &mut [Output<'static>; 4]) {
    let mut game = Game::new(Instant::now().as_ticks() as u32);
    let mut clicks = Clicks::default();
    let mut last = Instant::now();
    loop {
        while let Ok(ev) = EVENTS.try_receive() {
            match ev {
                Event::Toggle => {
                    clicks.stop(relays);
                    return;
                }
                Event::B0Down => game.flap(),
                Event::B0Click | Event::Cursor | Event::B2Down | Event::Calibrate => {}
            }
        }

        let now = Instant::now();
        let dt = ((now - last).as_micros() as f32 / 1e6).min(0.05);
        last = now;
        match game.update(dt) {
            Some(Sound::Point) => clicks.play(now, &[0]),
            Some(Sound::Crash) => clicks.play(now, &[0, 130]),
            None => {}
        }
        clicks.update(now, relays);

        display.frame(|s| draw(s, &game)).await;
    }
}

/// Relay "tick" = close, then open 45 ms later: two clicks close together.
#[derive(Default)]
struct Clicks {
    /// (when, relay, close?)
    queue: [Option<(Instant, usize, bool)>; 4],
    next: usize,
}

impl Clicks {
    fn play(&mut self, now: Instant, delays_ms: &[u64]) {
        for &d in delays_ms {
            let r = self.next;
            self.next = (self.next + 1) % 4;
            let at = now + Duration::from_millis(d);
            self.push((at, r, true));
            self.push((at + Duration::from_millis(45), r, false));
        }
    }

    fn push(&mut self, item: (Instant, usize, bool)) {
        if let Some(slot) = self.queue.iter_mut().find(|q| q.is_none()) {
            *slot = Some(item);
        }
    }

    fn update(&mut self, now: Instant, relays: &mut [Output<'static>; 4]) {
        for q in self.queue.iter_mut() {
            if let Some((at, r, close)) = *q
                && at <= now
            {
                relays[r].set_level(close.into());
                leds::red(close);
                *q = None;
            }
        }
    }

    fn stop(&mut self, relays: &mut [Output<'static>; 4]) {
        self.queue = [None; 4];
        for r in relays.iter_mut() {
            r.set_low();
        }
        leds::red(false);
    }
}

// ------------------------------------------------------------------------ drawing

const BODY: [&[u8; 16]; 12] = [
    b".........d..d...",
    b"........dpddpd..",
    b"...ppppppppppp..",
    b"..pppppppppwkp..",
    b".ppppppppppppnnn",
    b"dpppppppppppnknk",
    b".ppppppppppppnnn",
    b"..ppppppppppppp.",
    b"...ppppppppppp..",
    b"....pppp..pppp..",
    b"....dddd..dddd..",
    b"................",
];
/// wing pixels (column, row), up and down
const WING_UP: [(i32, i32); 9] = [
    (5, 0),
    (6, 0),
    (4, 1),
    (5, 1),
    (6, 1),
    (7, 1),
    (5, 2),
    (6, 2),
    (7, 2),
];
const WING_DOWN: [(i32, i32); 9] = [
    (4, 5),
    (5, 5),
    (6, 5),
    (7, 5),
    (4, 6),
    (5, 6),
    (6, 6),
    (5, 7),
    (6, 7),
];

fn draw(s: &mut Strip, g: &Game) {
    let block = |s: &mut Strip, x: i32, y: i32, w: i32, h: i32, c: Rgb565| {
        put(
            s,
            Rectangle::new(
                Point::new(x, y),
                Size::new(w.max(0) as u32, h.max(0) as u32),
            )
            .into_styled(PrimitiveStyle::with_fill(c)),
        );
    };
    let scroll = g.scroll as i32;

    vgradient(s, 0, GROUND, (90, 160, 240), (190, 225, 250));
    for k in 0..3 {
        let x = (k * 95 - scroll / 5).rem_euclid(W + 60) - 30;
        let y = 16 + k * 16;
        block(s, x, y, 32, 7, Rgb565::WHITE);
        block(s, x + 7, y - 6, 16, 6, Rgb565::WHITE);
    }

    // pipes
    for p in g.pipes.iter() {
        let x = p.x as i32;
        let (gap0, gap1) = (
            (p.gap_y - PIPE_GAP / 2.0) as i32,
            (p.gap_y + PIPE_GAP / 2.0) as i32,
        );
        for (y0, y1, cap_y) in [(0, gap0, gap0 - 9), (gap1, GROUND, gap1)] {
            block(s, x, y0, PIPE_W, y1 - y0, rgb(80, 190, 60));
            block(s, x + 4, y0, 5, y1 - y0, rgb(150, 230, 110));
            block(s, x + PIPE_W - 4, y0, 4, y1 - y0, rgb(40, 120, 40));
            block(s, x - 3, cap_y, PIPE_W + 6, 9, rgb(80, 190, 60));
            block(s, x - 3, cap_y, PIPE_W + 6, 2, rgb(150, 230, 110));
            block(s, x - 3, cap_y + 7, PIPE_W + 6, 2, rgb(40, 120, 40));
        }
    }

    // ground
    block(s, 0, GROUND, W, 4, rgb(60, 190, 60));
    block(s, 0, GROUND + 4, W, H - GROUND - 4, rgb(170, 100, 50));
    let off = scroll % 14;
    for x in (-14..W + 14).step_by(14) {
        block(s, x - off, GROUND + 8, 10, 4, rgb(140, 78, 36));
    }

    // pig: wings down for a moment after each flap, upside down legs-up when dead
    let wing_down =
        g.t - g.flap_t < 0.12 || (g.state == State::Ready && (g.t * 6.0) as i32 % 2 == 0);
    let dead = matches!(g.state, State::Dead(_));
    let top = g.y as i32;
    for (row, line) in BODY.iter().enumerate() {
        let r = if dead { 11 - row } else { row };
        for (col, &c) in line.iter().enumerate() {
            let color = match c {
                b'p' => rgb(255, 150, 185),
                b'd' => rgb(200, 80, 125),
                b'n' => rgb(255, 110, 150),
                b'k' => rgb(30, 20, 30),
                b'w' => Rgb565::WHITE,
                _ => continue,
            };
            block(
                s,
                PIG_X + col as i32 * PX,
                top + r as i32 * PX,
                PX,
                PX,
                color,
            );
        }
    }
    if !dead {
        for &(c, r) in if wing_down { &WING_DOWN } else { &WING_UP } {
            block(s, PIG_X + c * PX, top + r * PX, PX, PX, Rgb565::WHITE);
        }
    }

    // text
    let center = TextStyleBuilder::new()
        .alignment(Alignment::Center)
        .baseline(Baseline::Middle)
        .build();
    let shadowed = |s: &mut Strip, text: &str, p: Point, c: Rgb565| {
        put(
            s,
            Text::with_text_style(
                text,
                p + Point::new(2, 2),
                MonoTextStyle::new(&FONT_10X20, rgb(0, 0, 0)),
                center,
            ),
        );
        put(
            s,
            Text::with_text_style(text, p, MonoTextStyle::new(&FONT_10X20, c), center),
        );
    };
    let mut buf = [0u8; 16];
    match g.state {
        State::Ready => {
            shadowed(
                s,
                "SKRAIDANTI KIAULĖ",
                Point::new(W / 2, 24),
                rgb(255, 220, 80),
            );
            if (g.t * 2.0) as i32 % 2 == 0 {
                shadowed(s, "SPAUSK B0", Point::new(W / 2, 96), Rgb565::WHITE);
            }
        }
        State::Playing => shadowed(
            s,
            num(&mut buf, "", g.score),
            Point::new(W / 2, 16),
            Rgb565::WHITE,
        ),
        State::Dead(_) => {
            let panel = PrimitiveStyleBuilder::new()
                .fill_color(rgb(250, 235, 190))
                .stroke_color(rgb(120, 80, 40))
                .stroke_width(2)
                .build();
            put(
                s,
                RoundedRectangle::with_equal_corners(
                    Rectangle::new(Point::new(W / 2 - 70, 22), Size::new(140, 74)),
                    Size::new(8, 8),
                )
                .into_styled(panel),
            );
            let small = |s: &mut Strip, text: &str, y: i32, c: Rgb565| {
                put(
                    s,
                    Text::with_text_style(
                        text,
                        Point::new(W / 2, y),
                        MonoTextStyle::new(&FONT_6X10, c),
                        center,
                    ),
                );
            };
            small(s, "ŽAIDIMAS BAIGTAS", 34, rgb(200, 50, 60));
            small(s, num(&mut buf, "TAŠKAI: ", g.score), 54, rgb(60, 40, 20));
            small(
                s,
                num(&mut buf, "REKORDAS: ", BEST.load(Ordering::Relaxed)),
                70,
                rgb(60, 40, 20),
            );
            small(s, "B0: DAR KARTĄ", 86, rgb(120, 90, 60));
        }
    }
}

/// `prefix` + `n` in `buf`. The prefix may have Lithuanian letters (2 bytes each in UTF-8).
fn num<'a>(buf: &'a mut [u8; 16], prefix: &str, n: u32) -> &'a str {
    let p = prefix.len().min(buf.len() - 3);
    buf[..p].copy_from_slice(&prefix.as_bytes()[..p]);
    let mut digits = [0u8; 3];
    let mut v = n.min(999);
    let mut len = 0;
    loop {
        digits[len] = b'0' + (v % 10) as u8;
        len += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for i in 0..len {
        buf[p + i] = digits[len - 1 - i];
    }
    core::str::from_utf8(&buf[..p + len]).unwrap_or("")
}
