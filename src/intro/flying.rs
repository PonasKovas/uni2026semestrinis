//! When pigs fly: a winged pig with a red scarf glides over a synthwave sunset, past parallax
//! clouds. Every wing stroke (up and down) is a relay click.

use core::f32::consts::PI;

use embedded_graphics::{
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{Circle, Ellipse, Line, PrimitiveStyle, Rectangle, Triangle},
};
use libm::{cosf, sinf};

use super::{Anim, side_pig};
use crate::gfx::{H, Strip, W, hash, put, rgb, vgradient};

const BPM: f32 = 120.0;
/// one full flap (up + down) every 4 steps = 0.5 s, a click at the top and the bottom
const FLAP_SECS: f32 = 4.0 * 60.0 / BPM / 4.0;

pub const ANIM: Anim = Anim {
    name: "FLYING",
    bpm: BPM,
    pattern: &[b"x.x.x.x.x.x.x.x.", b"x.x.x.x.x.x.x.x."],
    scene,
};

fn scene(s: &mut Strip, t: f32) {
    // sky: deep purple down to hot orange
    vgradient(s, 0, H, (40, 20, 90), (255, 140, 90));

    // stars fading out towards the horizon
    for k in 0..30u32 {
        let r = hash(k + 5);
        let p = Point::new((r % W as u32) as i32, ((r >> 8) % 50) as i32);
        if (t * 3.0 + k as f32) % 2.0 < 1.6 {
            put(s, Rectangle::new(p, Size::new(1, 1)).into_styled(PrimitiveStyle::with_fill(rgb(255, 230, 255))));
        }
    }

    // retro sun with stripes cut out of its lower half
    let sun = Point::new(170, 98);
    put(s, Circle::with_center(sun, 64).into_styled(PrimitiveStyle::with_fill(rgb(255, 210, 110))));
    put(s, Circle::with_center(sun, 56).into_styled(PrimitiveStyle::with_fill(rgb(255, 120, 150))));
    for (i, y) in (100..131).step_by(6).enumerate() {
        let k = (y - 40) as f32 / (H - 40) as f32;
        let c = rgb(255, (140.0 * k) as u8, (90.0 * k + 60.0 * (1.0 - k)) as u8);
        put(s, Rectangle::new(Point::new(130, y), Size::new(80, 1 + i as u32 / 2)).into_styled(PrimitiveStyle::with_fill(c)));
    }

    // two cloud layers, the near one faster
    for (layer, (speed, y, c)) in [(14.0, 40, rgb(200, 120, 190)), (46.0, 112, rgb(255, 180, 200))].into_iter().enumerate() {
        for k in 0..4 {
            let span = W + 80;
            let x = (k * 75 + layer as i32 * 30 - (t * speed) as i32).rem_euclid(span) - 40;
            for (dx, dy, w, h) in [(0, 0, 34, 12), (12, -5, 24, 12), (-12, 2, 22, 9)] {
                put(
                    s,
                    Ellipse::with_center(Point::new(x + dx, y + dy + k % 2 * 6), Size::new(w, h))
                        .into_styled(PrimitiveStyle::with_fill(c)),
                );
            }
        }
    }

    // the flight path: a slow figure across the screen, lifting a little on every downstroke
    let flap = cosf(2.0 * PI * t / FLAP_SECS); // 1 = wings up (click), -1 = wings down (click)
    let b = Point::new(
        (110.0 + sinf(2.0 * PI * t / 4.0) * 45.0) as i32,
        (62.0 + sinf(2.0 * PI * t * 0.35) * 10.0 + flap * 3.0) as i32,
    );

    // speed lines
    for k in 0..5 {
        let y = b.y - 10 + k * 6;
        let len = 14 + (hash(k as u32 + (t * 10.0) as u32) % 16) as i32;
        put(
            s,
            Line::new(Point::new(b.x - 34 - len, y), Point::new(b.x - 32, y))
                .into_styled(PrimitiveStyle::with_stroke(rgb(255, 240, 250), 1)),
        );
    }

    // far wing, darker, behind the body
    wing(s, b + Point::new(2, -12), flap, rgb(200, 205, 230));

    let h = side_pig(s, b, t);

    // red scarf fluttering behind the neck
    for i in 0..6 {
        let p = h + Point::new(-10 - i * 5, 8 + (sinf(t * 14.0 - i as f32) * (1.0 + i as f32 * 0.6)) as i32);
        put(s, Rectangle::new(p, Size::new(6, 3)).into_styled(PrimitiveStyle::with_fill(rgb(230, 40, 50))));
    }
    put(s, Rectangle::new(h + Point::new(-9, 7), Size::new(10, 4)).into_styled(PrimitiveStyle::with_fill(rgb(230, 40, 50))));

    // aviator goggles
    put(s, Line::new(h + Point::new(-10, -6), h + Point::new(10, -6)).into_styled(PrimitiveStyle::with_stroke(rgb(110, 70, 40), 2)));
    put(s, Circle::with_center(h + Point::new(4, -4), 8).into_styled(PrimitiveStyle::with_stroke(rgb(150, 100, 50), 2)));

    // near wing on top
    wing(s, b + Point::new(-2, -10), flap, Rgb565::WHITE);
}

/// Feathered wing from the shoulder, `flap` 1 = up, -1 = down.
fn wing(s: &mut Strip, shoulder: Point, flap: f32, c: Rgb565) {
    let tip = shoulder + Point::new(-22, (-22.0 * flap) as i32);
    let mid = shoulder + Point::new(-14, (-12.0 * flap) as i32);
    put(s, Triangle::new(shoulder, tip, shoulder + Point::new(-12, 3)).into_styled(PrimitiveStyle::with_fill(c)));
    put(s, Triangle::new(shoulder, mid, shoulder + Point::new(-18, 5 - (6.0 * flap) as i32)).into_styled(PrimitiveStyle::with_fill(c)));
    put(s, Line::new(shoulder, tip).into_styled(PrimitiveStyle::with_stroke(rgb(170, 180, 210), 1)));
}
