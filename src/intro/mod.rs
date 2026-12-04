//! Boot intro: a pig animation, then the title bouncing in, then the team names scrolling by.
//!
//! There are several pig animations in [`ANIMS`], each in its own file, each with its own relay
//! sound that lines up with the picture. [`BOOT_ANIM`] picks the one played at boot,
//! [`preview`] plays any one of them with its number and name in the corner.

mod bank;
mod disco;
mod farm;
mod flying;
mod runner;
mod surf;

use embassy_futures::join::join;
use embassy_stm32::gpio::Output;
use embassy_time::{Duration, Instant, Timer};
use embedded_graphics::{
    mono_font::{
        MonoTextStyle,
        iso_8859_7::{FONT_6X10, FONT_9X15_BOLD, FONT_10X20},
    },
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{Arc, Circle, Ellipse, PrimitiveStyle, PrimitiveStyleBuilder, Rectangle, Triangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};
use libm::{expf, fabsf, sinf};

use crate::{
    gfx::{Display, H, Scaled, Strip, W, hash, hue, put, rgb},
    leds,
};

pub struct Anim {
    pub name: &'static str,
    bpm: f32,
    /// Relay clicks, one bar of 16th notes per string, `x` = one click. Every click flips a
    /// relay (close, then open), so the total number of hits must be even to end with all open.
    pattern: &'static [&'static [u8; 16]],
    /// Draws the scene at `t` seconds. It has to match the pattern's timing itself.
    scene: fn(&mut Strip, f32),
}

impl Anim {
    fn step_secs(&self) -> f32 {
        60.0 / self.bpm / 4.0
    }

    fn secs(&self) -> f32 {
        self.pattern.len() as f32 * 16.0 * self.step_secs()
    }
}

pub const ANIMS: [Anim; 6] = [disco::ANIM, farm::ANIM, flying::ANIM, bank::ANIM, surf::ANIM, runner::ANIM];

/// The one played at boot, index into [`ANIMS`].
pub const BOOT_ANIM: usize = 0;

const TITLE_SECS: f32 = 3.0;
const NAMES_SECS: f32 = 2.0;

const TITLE: [&str; 2] = ["IMPEDANCO", "ANALYZATORIUS"];
const NAMES: [&str; 3] = ["Mykolas P", "Tomas V", "Dovydas J"];

pub async fn play(display: &mut Display, relays: &mut [Output<'static>; 4]) {
    pig(display, relays, &ANIMS[BOOT_ANIM], None).await;
    run(display, Instant::now(), TITLE_SECS, title_scene, None).await;
    run(display, Instant::now(), NAMES_SECS, names_scene, None).await;
}

/// Just one pig animation, numbered, to pick a favourite.
pub async fn preview(display: &mut Display, relays: &mut [Output<'static>; 4], i: usize) {
    pig(display, relays, &ANIMS[i], Some(i)).await;
}

async fn pig(display: &mut Display, relays: &mut [Output<'static>; 4], anim: &Anim, label: Option<usize>) {
    // picture and relays share one clock, so the moves land on the clicks
    leds::PARTY.store(true, core::sync::atomic::Ordering::Relaxed);
    let start = Instant::now();
    join(
        run(display, start, anim.secs(), anim.scene, label),
        rhythm(relays, start, anim),
    )
    .await;
    leds::PARTY.store(false, core::sync::atomic::Ordering::Relaxed);
}

/// Draws `scene(time)` as fast as the SPI allows (~30 fps) for `secs`.
async fn run(display: &mut Display, start: Instant, secs: f32, scene: fn(&mut Strip, f32), label: Option<usize>) {
    loop {
        let t = start.elapsed().as_micros() as f32 / 1e6;
        if t > secs {
            break;
        }
        display
            .frame(|s| {
                scene(s, t);
                if let Some(i) = label {
                    tag(s, i);
                }
            })
            .await;
    }
}

/// "2/6 FARM" in the bottom left corner.
fn tag(s: &mut Strip, i: usize) {
    let num = [b'1' + i as u8, b'/', b'0' + ANIMS.len() as u8];
    let num = core::str::from_utf8(&num).unwrap_or("?");
    let name = ANIMS[i].name;
    let w = (4 + name.len() as u32) * 6 + 6;
    put(
        s,
        Rectangle::new(Point::new(0, H - 13), Size::new(w, 13)).into_styled(PrimitiveStyle::with_fill(rgb(0, 0, 0))),
    );
    let top = TextStyleBuilder::new().baseline(Baseline::Top).build();
    put(
        s,
        Text::with_text_style(num, Point::new(3, H - 11), MonoTextStyle::new(&FONT_6X10, rgb(255, 220, 80)), top),
    );
    put(
        s,
        Text::with_text_style(name, Point::new(27, H - 11), MonoTextStyle::new(&FONT_6X10, Rgb565::WHITE), top),
    );
}

/// Plays the pattern on the relays. Only one relay is ever closed: a hit closes the next relay
/// if none is closed, otherwise opens the closed one. Both make a click.
/// Yellow LED flashes on each beat, red LED is on while a relay is closed.
async fn rhythm(relays: &mut [Output<'static>; 4], start: Instant, anim: &Anim) {
    let step = anim.step_secs();
    let at = |n: usize| start + Duration::from_micros((n as f32 * step * 1e6) as u64);
    let mut closed: Option<usize> = None;
    let mut next = 0;
    for (bar, pattern) in anim.pattern.iter().enumerate() {
        for (i, &hit) in pattern.iter().enumerate() {
            Timer::at(at(bar * 16 + i)).await;
            leds::yellow(i % 4 == 0);
            if hit == b'x' {
                match closed.take() {
                    Some(r) => relays[r].set_low(),
                    None => {
                        relays[next].set_high();
                        closed = Some(next);
                        next = (next + 1) % relays.len();
                    }
                }
            }
            leds::red(closed.is_some());
        }
    }
    Timer::at(at(anim.pattern.len() * 16)).await;
    for relay in relays.iter_mut() {
        relay.set_low();
    }
    leds::yellow(false);
    leds::red(false);
}

/// Times (seconds) of every hit in a pattern, for scenes that animate around the clicks.
fn hits(anim_pattern: &'static [&'static [u8; 16]], step: f32) -> impl Iterator<Item = f32> {
    anim_pattern
        .iter()
        .enumerate()
        .flat_map(move |(bar, p)| {
            p.iter()
                .enumerate()
                .filter(|(_, c)| **c == b'x')
                .map(move |(i, _)| (bar * 16 + i) as f32 * step)
        })
}

// ------------------------------------------------------------------------ shared cartoon pig

const PINK: Rgb565 = rgb(255, 160, 190);
const PINK_DARK: Rgb565 = rgb(210, 90, 130);
const PINK_LIGHT: Rgb565 = rgb(255, 200, 215);
const SNOUT: Rgb565 = rgb(255, 125, 165);
const INK: Rgb565 = rgb(60, 20, 40);

/// Cartoon pig seen from the side, facing right, legs tucked (flying, sitting).
/// `b` is the middle of the body. Returns the middle of the head, for hats and glasses.
fn side_pig(s: &mut Strip, b: Point, t: f32) -> Point {
    let fill = PrimitiveStyle::with_fill;
    let outlined = |c| {
        PrimitiveStyleBuilder::new()
            .fill_color(c)
            .stroke_color(PINK_DARK)
            .stroke_width(1)
            .build()
    };

    // curly tail, wiggling
    put(
        s,
        Arc::with_center(b + Point::new(-25, -5), 9, (180.0 + sinf(t * 12.0) * 40.0).deg(), 290.0.deg())
            .into_styled(PrimitiveStyle::with_stroke(PINK_DARK, 2)),
    );
    // little legs
    for (dx, dy) in [(-15, 11), (-7, 13), (6, 13), (14, 11)] {
        let p = b + Point::new(dx, dy);
        put(s, Rectangle::new(p, Size::new(5, 7)).into_styled(fill(PINK)));
        put(s, Rectangle::new(p + Point::new(0, 5), Size::new(5, 2)).into_styled(fill(INK)));
    }
    put(s, Ellipse::with_center(b, Size::new(48, 32)).into_styled(outlined(PINK)));
    put(s, Ellipse::with_center(b + Point::new(-2, 7), Size::new(30, 12)).into_styled(fill(PINK_LIGHT)));

    let h = b + Point::new(22, -8);
    put(
        s,
        Triangle::new(h + Point::new(-8, -8), h + Point::new(2, -13), h + Point::new(-6, -21))
            .into_styled(outlined(PINK)),
    );
    put(s, Circle::with_center(h, 26).into_styled(outlined(PINK)));
    put(s, Ellipse::with_center(h + Point::new(13, 3), Size::new(8, 12)).into_styled(outlined(SNOUT)));
    put(s, Rectangle::new(h + Point::new(14, 0), Size::new(2, 2)).into_styled(fill(INK)));
    put(s, Rectangle::new(h + Point::new(14, 4), Size::new(2, 2)).into_styled(fill(INK)));
    put(s, Circle::with_center(h + Point::new(4, -3), 4).into_styled(fill(INK)));
    put(s, Circle::with_center(h + Point::new(2, 5), 5).into_styled(fill(rgb(255, 120, 160))));
    h
}

// ------------------------------------------------------------------------ title

fn title_scene(s: &mut Strip, t: f32) {
    let _ = s.clear(rgb(8, 4, 20));

    // twinkling stars
    for k in 0..60u32 {
        let r = hash(k);
        let p = Point::new((r % W as u32) as i32, ((r >> 9) % H as u32) as i32);
        let tw = 0.5 + 0.5 * sinf(t * 6.0 + k as f32 * 1.7);
        let v = (tw * 200.0) as u8 + 30;
        let _ = Pixel(p, rgb(v, v, v)).draw(s);
    }

    // letters drop in one by one, bounce, then keep dancing in a rainbow wave
    let cw = 9 * 2;
    let mut k = 0;
    for (line, text) in TITLE.iter().enumerate() {
        let x0 = (W - text.len() as i32 * cw) / 2;
        let y_rest = 22 + line as i32 * 48;
        for (i, c) in text.char_indices() {
            let local = t - k as f32 * 0.06;
            k += 1;
            if local < 0.0 {
                continue;
            }
            let drop = if local < 0.35 {
                let p = 1.0 - local / 0.35;
                -(170.0 * p * p)
            } else {
                -14.0 * expf(-6.0 * (local - 0.35)) * fabsf(sinf((local - 0.35) * 14.0))
            };
            let wave = sinf(t * 7.0 - k as f32 * 0.55) * 3.0;
            let y = y_rest + (drop + wave) as i32;
            let x = x0 + i as i32 * cw;
            let color = hue(k as f32 * 22.0 - t * 260.0);

            let glyph = &text[i..i + c.len_utf8()];
            let style = TextStyleBuilder::new().baseline(Baseline::Top).build();
            let shadow = MonoTextStyle::new(&FONT_9X15_BOLD, rgb(40, 0, 60));
            let _ = Text::with_text_style(glyph, Point::zero(), shadow, style).draw(&mut Scaled {
                target: s,
                origin: Point::new(x + 3, y + 3),
                scale: 2,
            });
            let _ = Text::with_text_style(glyph, Point::zero(), MonoTextStyle::new(&FONT_9X15_BOLD, color), style)
                .draw(&mut Scaled {
                    target: s,
                    origin: Point::new(x, y),
                    scale: 2,
                });
        }
    }

    // rainbow underline growing out from the middle once the letters landed
    let grow = ((t - 1.6) / 0.5).clamp(0.0, 1.0);
    let half = (grow * 110.0) as i32;
    for x in -half..half {
        let c = hue(x as f32 * 3.0 + t * 300.0);
        let _ = s.fill_solid(&Rectangle::new(Point::new(W / 2 + x, 116), Size::new(1, 3)), c);
    }
}

// ------------------------------------------------------------------------ names

fn names_scene(s: &mut Strip, t: f32) {
    for y in s.rows() {
        let k = y as f32 / H as f32;
        let c = rgb(10, (10.0 + 20.0 * k) as u8, (40.0 + 30.0 * k) as u8);
        let _ = s.fill_solid(&Rectangle::new(Point::new(0, y), Size::new(W as u32, 1)), c);
    }

    let gap = 36.0;
    let travel = H as f32 + gap * NAMES.len() as f32 + 20.0;
    let y_first = H as f32 + 10.0 - t / NAMES_SECS * travel;
    let center = TextStyleBuilder::new().alignment(Alignment::Center).baseline(Baseline::Middle).build();
    for (i, name) in NAMES.iter().enumerate() {
        let y = (y_first + i as f32 * gap) as i32;
        let color = hue(i as f32 * 110.0 + t * 120.0);
        let style = MonoTextStyle::new(&FONT_10X20, color);
        let _ = Text::with_text_style(name, Point::new(W / 2, y), style, center).draw(s);
        let half = 50;
        let _ = s.fill_solid(&Rectangle::new(Point::new(W / 2 - half, y + 13), Size::new(2 * half as u32, 1)), color);
    }
}
