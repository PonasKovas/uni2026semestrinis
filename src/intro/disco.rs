//! Disco: a cartoon pig in a party hat dancing under spotlights, relays play a drum beat.

use core::f32::consts::PI;

use embedded_graphics::{
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{Arc, Circle, Ellipse, Line, PrimitiveStyle, Rectangle, Triangle},
};
use libm::{fabsf, sinf};

use super::Anim;
use crate::gfx::{H, Strip, W, hash, hsv, hue, rgb};

const BPM: f32 = 128.0;

pub const ANIM: Anim = Anim {
    name: "DISCO",
    bpm: BPM,
    // Bar 2 ends in a roll.
    pattern: &[b"x.xxx.x.x.xxx.x.", b"x.xxx.x.x.xxxxxx"],
    scene: pig_scene,
};

const PINK: Rgb565 = rgb(255, 160, 190);
const PINK_DARK: Rgb565 = rgb(210, 90, 130);
const PINK_LIGHT: Rgb565 = rgb(255, 200, 215);
const SNOUT: Rgb565 = rgb(255, 125, 165);
const BLUSH: Rgb565 = rgb(255, 105, 150);
const INK: Rgb565 = rgb(60, 20, 40);

fn pig_scene(s: &mut Strip, t: f32) {
    // quarter notes since the start: the pig lands (bob = 0) on every whole beat, right with
    // the kick, swaps legs and arms each beat, sways over two beats, flaps its ears twice a beat
    let q = t * BPM / 60.0;
    let beat = q * PI;

    // dark purple gradient
    for y in s.rows() {
        let k = y as f32 / H as f32;
        let c = rgb((50.0 * (1.0 - k)) as u8, 0, (70.0 - 40.0 * k) as u8);
        let _ = s.fill_solid(&Rectangle::new(Point::new(0, y), Size::new(W as u32, 1)), c);
    }

    // spotlight beams sweeping from the top corners
    for (i, base_x) in [10, W - 10].into_iter().enumerate() {
        let swing = sinf(t * 1.7 + i as f32 * PI) * 70.0;
        let end = Point::new(W / 2 + swing as i32, H - 20);
        let c = hsv(t * 90.0 + i as f32 * 180.0, 0.6, 0.55);
        for dx in -3..=3 {
            let _ = Line::new(Point::new(base_x, 0), end + Point::new(dx * 4, 0))
                .into_styled(PrimitiveStyle::with_stroke(c, 1))
                .draw(s);
        }
    }

    // disco floor, cells flash on the beat
    let floor_y = 112;
    let step = q as i32;
    for cy in 0..2 {
        for cx in 0..10 {
            let on = (cx + cy + step) % 2 == 0;
            let c = if on {
                hue((cx * 36 + cy * 90) as f32 + t * 200.0)
            } else {
                rgb(25, 0, 40)
            };
            let _ = s.fill_solid(
                &Rectangle::new(Point::new(cx * 24, floor_y + cy * 12), Size::new(23, 11)),
                c,
            );
        }
    }

    // music notes floating up
    for k in 0..5 {
        let rise = (t * 35.0 + k as f32 * 41.0) % 100.0;
        let x = 14 + k * 50 + (sinf(t * 3.0 + k as f32) * 6.0) as i32;
        let y = 100 - rise as i32;
        note(s, Point::new(x, y), hue(k as f32 * 70.0 + t * 150.0));
    }

    // sparkles
    for k in 0..14u32 {
        let r = hash(k + 1000 * (t * 6.0) as u32);
        let p = Point::new((r % W as u32) as i32, ((r >> 8) % 100) as i32);
        sparkle(s, p, hue((r >> 16) as f32));
    }

    pig(s, Point::new(W / 2, 88), beat, t);
}

fn note(s: &mut Strip, p: Point, c: Rgb565) {
    let _ = Ellipse::new(p, Size::new(7, 5)).into_styled(PrimitiveStyle::with_fill(c)).draw(s);
    let stem = PrimitiveStyle::with_stroke(c, 1);
    let _ = Line::new(p + Point::new(6, 2), p + Point::new(6, -9)).into_styled(stem).draw(s);
    let _ = Line::new(p + Point::new(6, -9), p + Point::new(10, -5)).into_styled(stem).draw(s);
}

fn sparkle(s: &mut Strip, p: Point, c: Rgb565) {
    let style = PrimitiveStyle::with_stroke(c, 1);
    let _ = Line::new(p - Point::new(2, 0), p + Point::new(2, 0)).into_styled(style).draw(s);
    let _ = Line::new(p - Point::new(0, 2), p + Point::new(0, 2)).into_styled(style).draw(s);
}

/// Front view pig, `body` is the middle of its belly.
fn pig(s: &mut Strip, body: Point, beat: f32, t: f32) {
    let fill = |c| PrimitiveStyle::with_fill(c);
    let outlined = |c| {
        embedded_graphics::primitives::PrimitiveStyleBuilder::new()
            .fill_color(c)
            .stroke_color(PINK_DARK)
            .stroke_width(2)
            .build()
    };

    let bob = (fabsf(sinf(beat)) * 6.0) as i32;
    let sway = (sinf(beat / 2.0) * 12.0) as i32;
    let b = body + Point::new(sway, -bob);

    // legs, one lifted at a time
    for (side, lift) in [(-1, sinf(beat).max(0.0)), (1, (-sinf(beat)).max(0.0))] {
        let lift = (lift * 7.0) as i32;
        let top = Point::new(b.x + side * 12 - 6, b.y + 12);
        let len = 16 - lift;
        let _ = Rectangle::new(top, Size::new(12, len as u32)).into_styled(fill(PINK)).draw(s);
        let _ = Rectangle::new(top + Point::new(0, len - 4), Size::new(12, 4))
            .into_styled(fill(INK))
            .draw(s);
    }

    // curly tail peeking out on the side, wiggling
    let tail_start = 200.0 + sinf(beat * 2.0) * 40.0;
    let _ = Arc::with_center(b + Point::new(31, 4), 11, tail_start.deg(), 280.0.deg())
        .into_styled(PrimitiveStyle::with_stroke(PINK_DARK, 3))
        .draw(s);

    // body + belly
    let _ = Ellipse::with_center(b, Size::new(58, 46)).into_styled(outlined(PINK)).draw(s);
    let _ = Ellipse::with_center(b + Point::new(0, 6), Size::new(34, 26))
        .into_styled(fill(PINK_LIGHT))
        .draw(s);

    // arms waving in turns
    for side in [-1i32, 1] {
        let swing = sinf(beat + if side < 0 { 0.0 } else { PI });
        let shoulder = b + Point::new(side * 24, -8);
        let ang = (-60.0 + swing * 55.0) * PI / 180.0;
        let hand = shoulder
            + Point::new(
                (side as f32 * 20.0 * libm::cosf(ang)) as i32,
                (20.0 * sinf(ang)) as i32,
            );
        let _ = Line::new(shoulder, hand)
            .into_styled(PrimitiveStyle::with_stroke(PINK, 8))
            .draw(s);
        let _ = Circle::with_center(hand, 10).into_styled(outlined(PINK)).draw(s);
    }

    // head bobs a little off-beat
    let h = b + Point::new((sinf(beat) * 3.0) as i32, -36);

    // ears, flapping
    let flap = (sinf(beat * 2.0) * 4.0) as i32;
    for side in [-1i32, 1] {
        let _ = Triangle::new(
            h + Point::new(side * 8, -16),
            h + Point::new(side * 22, -10),
            h + Point::new(side * 22, -30 + flap),
        )
        .into_styled(outlined(PINK))
        .draw(s);
    }

    let _ = Circle::with_center(h, 46).into_styled(outlined(PINK)).draw(s);

    // party hat
    let _ = Triangle::new(h + Point::new(-9, -20), h + Point::new(9, -20), h + Point::new(2, -40))
        .into_styled(fill(hue(t * 160.0)))
        .draw(s);
    let _ = Line::new(h + Point::new(-5, -27), h + Point::new(7, -27))
        .into_styled(PrimitiveStyle::with_stroke(hue(t * 160.0 + 120.0), 2))
        .draw(s);
    let _ = Circle::with_center(h + Point::new(2, -41), 7)
        .into_styled(fill(hue(t * 160.0 + 180.0)))
        .draw(s);

    // eyes, looking where it sways, blinking now and then
    let blink = t % 2.3 < 0.12;
    let look = Point::new((sinf(beat / 2.0) * 2.0) as i32, 0);
    for side in [-1i32, 1] {
        let e = h + Point::new(side * 10, -5);
        if blink {
            let _ = Line::new(e - Point::new(4, 0), e + Point::new(4, 0))
                .into_styled(PrimitiveStyle::with_stroke(INK, 2))
                .draw(s);
        } else {
            let _ = Circle::with_center(e, 10).into_styled(fill(Rgb565::WHITE)).draw(s);
            let _ = Circle::with_center(e + look, 5).into_styled(fill(INK)).draw(s);
        }
    }

    // cheeks
    for side in [-1i32, 1] {
        let _ = Circle::with_center(h + Point::new(side * 16, 7), 7).into_styled(fill(BLUSH)).draw(s);
    }

    // snout + nostrils + smile
    let _ = Ellipse::with_center(h + Point::new(0, 7), Size::new(22, 15))
        .into_styled(outlined(SNOUT))
        .draw(s);
    for side in [-1i32, 1] {
        let _ = Ellipse::with_center(h + Point::new(side * 4, 7), Size::new(4, 6))
            .into_styled(fill(INK))
            .draw(s);
    }
    let _ = Arc::with_center(h + Point::new(0, 13), 12, 30.0.deg(), 120.0.deg())
        .into_styled(PrimitiveStyle::with_stroke(INK, 2))
        .draw(s);
}
