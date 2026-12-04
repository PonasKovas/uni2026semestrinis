//! 8-bit runner: a pixel-art pig runs along and jumps over a resistor, a capacitor, an inductor
//! and an LED. Take-off and landing are both relay clicks.

use embedded_graphics::{
    mono_font::{MonoTextStyle, iso_8859_7::FONT_6X10},
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{Circle, PrimitiveStyle, Rectangle},
    text::{Baseline, Text, TextStyleBuilder},
};

use super::Anim;
use crate::gfx::{H, Strip, W, put, rgb};

const BPM: f32 = 120.0;
const STEP: f32 = 60.0 / BPM / 4.0;
/// jumps take off on beats 1 and 3 and land 4 steps later
const JUMP: f32 = 4.0 * STEP;
const JUMP_EVERY: f32 = 8.0 * STEP;
const SPEED: f32 = 130.0; // px/s the world scrolls by
const GROUND: i32 = 110;
const PIG_X: i32 = 40;
const PX: i32 = 3; // one sprite pixel = 3 x 3 screen pixels

pub const ANIM: Anim = Anim {
    name: "8-BIT RUN",
    bpm: BPM,
    pattern: &[b"x...x...x...x...", b"x...x...x...x..."],
    scene,
};

const BODY: [&[u8; 16]; 9] = [
    b".........d..d...",
    b"........dpddpd..",
    b"...ppppppppppp..",
    b"..pppppppppwkp..",
    b".ppppppppppppnnn",
    b"dpppppppppppnknk",
    b".ppppppppppppnnn",
    b"..ppppppppppppp.",
    b"...ppppppppppp..",
];
const LEGS: [[&[u8; 16]; 3]; 3] = [
    [b"...pp..pp.pp..pp", b"...pp..pp.pp..pp", b"...dd..dd.dd..dd"],
    [b"....pp.pp..pp.pp", b"....pp.pp..pp.pp", b"....dd.dd..dd.dd"],
    // in the air: tucked
    [b"....pppp..pppp..", b"....dddd..dddd..", b"................"],
];

fn color(c: u8) -> Option<Rgb565> {
    match c {
        b'p' => Some(rgb(255, 150, 185)),
        b'd' => Some(rgb(200, 80, 125)),
        b'n' => Some(rgb(255, 110, 150)),
        b'k' => Some(rgb(30, 20, 30)),
        b'w' => Some(Rgb565::WHITE),
        _ => None,
    }
}

fn scene(s: &mut Strip, t: f32) {
    let block = |s: &mut Strip, x: i32, y: i32, w: i32, h: i32, c: Rgb565| {
        put(s, Rectangle::new(Point::new(x, y), Size::new(w as u32, h as u32)).into_styled(PrimitiveStyle::with_fill(c)));
    };
    let scroll = (t * SPEED) as i32;

    // sky in flat 8-bit bands
    for (i, c) in [rgb(92, 148, 252), rgb(110, 165, 255), rgb(130, 185, 255)].into_iter().enumerate() {
        block(s, 0, i as i32 * 36, W, 36, c);
    }
    block(s, 0, 108, W, 2, rgb(130, 185, 255));

    // blocky clouds, slow
    for k in 0..3 {
        let x = (k * 100 - scroll / 6).rem_euclid(W + 60) - 30;
        let y = 18 + k * 14;
        block(s, x, y, 30, 6, Rgb565::WHITE);
        block(s, x + 6, y - 6, 15, 6, Rgb565::WHITE);
    }

    // ground: grass strip and dirt with scrolling bricks
    block(s, 0, GROUND, W, 5, rgb(60, 190, 60));
    block(s, 0, GROUND + 5, W, H - GROUND - 5, rgb(170, 100, 50));
    for row in 0..3 {
        let off = (scroll + row * 6) % 16;
        for x in (-16..W + 16).step_by(16) {
            block(s, x - off, GROUND + 9 + row * 9, 12, 5, rgb(140, 78, 36));
        }
    }

    // obstacles: each is right under the pig at the top of its jump
    for k in 0..4 {
        let apex = k as f32 * JUMP_EVERY + JUMP / 2.0;
        let x = PIG_X + 24 + ((apex - t) * SPEED) as i32;
        if (-30..W + 30).contains(&x) {
            obstacle(s, k, x);
        }
    }

    // the pig: in the air for 4 steps after every other beat, running in between
    let since = t % JUMP_EVERY;
    let (lift, legs) = if since < JUMP {
        let u = since / JUMP;
        ((4.0 * 40.0 * u * (1.0 - u)) as i32, 2)
    } else {
        (0, ((t / 0.08) as usize) % 2)
    };
    let top = GROUND - 12 * PX - lift;
    for (row, line) in BODY.iter().chain(LEGS[legs].iter()).enumerate() {
        for (col, &c) in line.iter().enumerate() {
            if let Some(c) = color(c) {
                block(s, PIG_X + col as i32 * PX, top + row as i32 * PX, PX, PX, c);
            }
        }
    }

    // score
    let score = (t * 250.0) as u32;
    let mut text = *b"SCORE 00000";
    let mut n = score;
    for i in (6..11).rev() {
        text[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    let top_left = TextStyleBuilder::new().baseline(Baseline::Top).build();
    put(
        s,
        Text::with_text_style(core::str::from_utf8(&text).unwrap_or(""), Point::new(W - 70, 4), MonoTextStyle::new(&FONT_6X10, Rgb565::WHITE), top_left),
    );
}

/// A big through-hole part standing on the ground, centred on `x`.
fn obstacle(s: &mut Strip, kind: usize, x: i32) {
    let block = |s: &mut Strip, x: i32, y: i32, w: i32, h: i32, c: Rgb565| {
        put(s, Rectangle::new(Point::new(x, y), Size::new(w as u32, h as u32)).into_styled(PrimitiveStyle::with_fill(c)));
    };
    let lead = rgb(190, 190, 200);
    match kind {
        // resistor, standing up: brown black red gold
        0 => {
            block(s, x - 1, GROUND - 30, 3, 30, lead);
            block(s, x - 6, GROUND - 26, 12, 20, rgb(225, 195, 140));
            for (i, c) in [rgb(130, 70, 30), rgb(20, 20, 20), rgb(220, 30, 30), rgb(210, 170, 50)].into_iter().enumerate() {
                block(s, x - 6, GROUND - 24 + i as i32 * 4, 12, 2, c);
            }
        }
        // electrolytic capacitor
        1 => {
            block(s, x - 4, GROUND - 6, 2, 6, lead);
            block(s, x + 2, GROUND - 6, 2, 6, lead);
            block(s, x - 8, GROUND - 30, 16, 24, rgb(40, 70, 170));
            block(s, x + 3, GROUND - 30, 3, 24, rgb(180, 190, 230));
            block(s, x - 8, GROUND - 32, 16, 3, rgb(190, 190, 200));
        }
        // toroidal inductor
        2 => {
            put(
                s,
                Circle::with_center(Point::new(x, GROUND - 13), 26).into_styled(PrimitiveStyle::with_stroke(rgb(200, 110, 40), 7)),
            );
            for i in 0..8 {
                block(s, x - 13 + i * 3, GROUND - 26 + (i % 2) * 2, 2, 3, rgb(240, 160, 80));
            }
        }
        // red LED
        _ => {
            block(s, x - 3, GROUND - 8, 2, 8, lead);
            block(s, x + 2, GROUND - 8, 2, 8, lead);
            block(s, x - 7, GROUND - 12, 14, 4, rgb(200, 30, 30));
            block(s, x - 6, GROUND - 26, 12, 14, rgb(240, 40, 40));
            put(s, Circle::with_center(Point::new(x, GROUND - 26), 12).into_styled(PrimitiveStyle::with_fill(rgb(240, 40, 40))));
            block(s, x - 3, GROUND - 28, 2, 6, rgb(255, 170, 170));
        }
    }
}
