//! Scope surfer: a pig in sunglasses surfs the analyzer's own sine wave on an oscilloscope
//! screen. Every wave crest under the board is a relay click.

use core::f32::consts::PI;

use embedded_graphics::{
    mono_font::{MonoTextStyle, iso_8859_7::FONT_6X10},
    prelude::*,
    primitives::{Line, PrimitiveStyle, Rectangle, Triangle},
    text::{Baseline, Text, TextStyleBuilder},
};
use libm::{cosf, sinf};

use super::{Anim, side_pig};
use crate::gfx::{H, Strip, W, put, rgb};

const BPM: f32 = 120.0;
/// a crest passes the pig every 4 steps = 0.5 s
const PERIOD: f32 = 4.0 * 60.0 / BPM / 4.0;
const WAVELENGTH: f32 = 110.0;
const PIG_X: i32 = 92;
const MID: i32 = 76;

pub const ANIM: Anim = Anim {
    name: "SCOPE SURF",
    bpm: BPM,
    pattern: &[b"x...x...x...x...", b"x...x...x...x..."],
    scene,
};

/// Screen y of the trace at `x`. Travels left; at the pig the crest comes at t = 0, 0.5, 1 ...
fn wave(x: f32, t: f32, amp: f32) -> f32 {
    let theta = 2.0 * PI * ((x - PIG_X as f32) / WAVELENGTH + t / PERIOD);
    MID as f32 - amp * cosf(theta)
}

fn scene(s: &mut Strip, t: f32) {
    let green = rgb(110, 255, 150);
    let dim = rgb(20, 70, 40);
    let _ = s.clear(rgb(2, 12, 6));

    // graticule: 10 x 6 divisions, dotted, with ticks on the centre lines
    for gx in 0..=10 {
        let x = gx * 24;
        for y in (14..H).step_by(3) {
            put(s, Rectangle::new(Point::new(x, y), Size::new(1, 1)).into_styled(PrimitiveStyle::with_fill(dim)));
        }
    }
    for gy in 0..=5 {
        let y = 14 + gy * 24;
        for x in (0..W).step_by(3) {
            put(s, Rectangle::new(Point::new(x, y), Size::new(1, 1)).into_styled(PrimitiveStyle::with_fill(dim)));
        }
    }
    for x in (0..W).step_by(5) {
        put(s, Line::new(Point::new(x, MID - 2), Point::new(x, MID + 2)).into_styled(PrimitiveStyle::with_stroke(dim, 1)));
    }

    // readouts
    let top = TextStyleBuilder::new().baseline(Baseline::Top).build();
    put(s, Text::with_text_style("CH1 500mV", Point::new(3, 2), MonoTextStyle::new(&FONT_6X10, green), top));
    put(s, Text::with_text_style("1.000 kHz", Point::new(W - 57, 2), MonoTextStyle::new(&FONT_6X10, rgb(255, 220, 90)), top));
    if (t * 2.0) % 1.0 < 0.6 {
        put(s, Text::with_text_style("PIG", Point::new(W / 2 - 9, 2), MonoTextStyle::new(&FONT_6X10, rgb(255, 120, 170)), top));
    }

    // the trace, with a soft glow under it; amplitude swells in at the start
    let amp = 28.0 * (t / 0.6).min(1.0);
    let mut prev = Point::new(0, wave(0.0, t, amp) as i32);
    for x in (3..=W).step_by(3) {
        let p = Point::new(x, wave(x as f32, t, amp) as i32);
        put(s, Line::new(prev, p).into_styled(PrimitiveStyle::with_stroke(rgb(30, 110, 60), 5)));
        prev = p;
    }
    let mut prev = Point::new(0, wave(0.0, t, amp) as i32);
    for x in (3..=W).step_by(3) {
        let p = Point::new(x, wave(x as f32, t, amp) as i32);
        put(s, Line::new(prev, p).into_styled(PrimitiveStyle::with_stroke(green, 2)));
        prev = p;
    }

    // surfboard along the slope of the wave
    let y0 = wave(PIG_X as f32, t, amp);
    let slope = (wave(PIG_X as f32 + 1.0, t, amp) - wave(PIG_X as f32 - 1.0, t, amp)) / 2.0;
    let end = |dx: f32| Point::new(PIG_X + dx as i32, (y0 - 3.0 + slope * dx) as i32);
    put(s, Line::new(end(-18.0), end(18.0)).into_styled(PrimitiveStyle::with_stroke(rgb(255, 140, 40), 4)));
    put(s, Line::new(end(-14.0), end(14.0)).into_styled(PrimitiveStyle::with_stroke(rgb(255, 230, 120), 1)));
    put(
        s,
        Triangle::new(end(-12.0), end(-6.0), end(-10.0) + Point::new(0, 5)).into_styled(PrimitiveStyle::with_fill(rgb(255, 140, 40))),
    );

    // spray coming off the back of the board
    for k in 0..12 {
        let age = (t * 2.5 + k as f32 * 0.083) % 1.0;
        let p = end(-16.0) + Point::new(-(age * 34.0) as i32 - k % 3, -(sinf(age * PI) * 16.0) as i32 + k % 4);
        put(s, Rectangle::new(p, Size::new(2, 2)).into_styled(PrimitiveStyle::with_fill(rgb(180, 255, 230))));
    }

    // the pig, leaning into the slope, arms out for balance
    let b = Point::new(PIG_X, (y0 - 21.0) as i32 + (slope * 3.0) as i32);
    let arm = sinf(t * 7.0) * 5.0;
    let h = side_pig(s, b, t);
    put(
        s,
        Line::new(b + Point::new(-4, -6), b + Point::new(-18, -16 + arm as i32)).into_styled(PrimitiveStyle::with_stroke(rgb(255, 160, 190), 4)),
    );
    // sunglasses
    let shades = PrimitiveStyle::with_fill(rgb(10, 10, 20));
    put(s, Rectangle::new(h + Point::new(-2, -6), Size::new(10, 5)).into_styled(shades));
    put(s, Rectangle::new(h + Point::new(-8, -5), Size::new(7, 2)).into_styled(shades));
    put(s, Rectangle::new(h + Point::new(0, -5), Size::new(3, 1)).into_styled(PrimitiveStyle::with_fill(rgb(120, 200, 255))));
}
