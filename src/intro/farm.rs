//! Farm: a realistic, shaded pig walks across a meadow in the sun, each hoofstep is a relay
//! click. It stops in the middle, snorts twice ("OINK!") and flicks an ear.

use core::f32::consts::PI;

use embedded_graphics::{
    mono_font::{MonoTextStyle, iso_8859_7::FONT_6X13_BOLD},
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{Arc, Circle, Ellipse, Line, PrimitiveStyle, PrimitiveStyleBuilder, Rectangle, RoundedRectangle, Triangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};
use libm::{cosf, fabsf, sinf};

use super::Anim;
use crate::gfx::{H, Strip, W, hash, put, rgb, vgradient};

const BPM: f32 = 120.0;
const STEP: f32 = 60.0 / BPM / 4.0;
/// a hoof lands every 2 steps (0.25 s) while walking
const WALK_STEPS: f32 = 20.0;
/// the two snorts
const SNORT: f32 = 24.0 * STEP;

pub const ANIM: Anim = Anim {
    name: "FARM",
    bpm: BPM,
    // walk: a hoof every 8th note, then stop, then a double snort
    pattern: &[b"x.x.x.x.x.x.x.x.", b"x.x.....xx......"],
    scene,
};

const SKIN: Rgb565 = rgb(238, 176, 168);
const SKIN_HI: Rgb565 = rgb(248, 198, 190);
const SKIN_HI2: Rgb565 = rgb(253, 218, 210);
const SKIN_SH: Rgb565 = rgb(214, 144, 140);
const SKIN_DARK: Rgb565 = rgb(178, 108, 110);
const HOOF: Rgb565 = rgb(92, 62, 56);

fn scene(s: &mut Strip, t: f32) {
    // sky, sun, clouds
    vgradient(s, 0, 86, (110, 170, 235), (205, 230, 250));
    for (d, c) in [(38, rgb(255, 245, 200)), (30, rgb(255, 232, 140)), (22, rgb(255, 215, 90))] {
        put(s, Circle::with_center(Point::new(204, 24), d).into_styled(PrimitiveStyle::with_fill(c)));
    }
    for k in 0..3 {
        let x = ((k * 90 + (t * 6.0) as i32) % (W + 60)) - 30;
        let y = 14 + k * 9;
        for (dx, dy, w) in [(0, 0, 30), (14, -4, 24), (-12, 2, 22), (8, 4, 28)] {
            put(
                s,
                Ellipse::with_center(Point::new(x + dx, y + dy), Size::new(w, 10))
                    .into_styled(PrimitiveStyle::with_fill(rgb(250, 252, 255))),
            );
        }
    }

    // hills
    put(
        s,
        Ellipse::with_center(Point::new(50, 96), Size::new(200, 56)).into_styled(PrimitiveStyle::with_fill(rgb(126, 176, 112))),
    );
    put(
        s,
        Ellipse::with_center(Point::new(200, 100), Size::new(220, 64)).into_styled(PrimitiveStyle::with_fill(rgb(106, 160, 98))),
    );

    // meadow
    vgradient(s, 86, H, (104, 168, 76), (62, 122, 50));

    // fence
    let wood = PrimitiveStyle::with_fill(rgb(150, 112, 74));
    for x in (6..W).step_by(32) {
        put(s, Rectangle::new(Point::new(x, 66), Size::new(4, 28)).into_styled(wood));
    }
    for y in [72, 82] {
        put(s, Rectangle::new(Point::new(0, y), Size::new(W as u32, 3)).into_styled(wood));
    }

    // grass tufts and flowers
    for k in 0..40u32 {
        let r = hash(k + 77);
        let p = Point::new((r % W as u32) as i32, 98 + ((r >> 10) % 36) as i32);
        let c = rgb(50, 110, 40);
        put(s, Line::new(p, p + Point::new(-2, -4)).into_styled(PrimitiveStyle::with_stroke(c, 1)));
        put(s, Line::new(p, p + Point::new(1, -5)).into_styled(PrimitiveStyle::with_stroke(c, 1)));
        if k % 6 == 0 {
            let fc = if k % 12 == 0 { rgb(255, 255, 255) } else { rgb(255, 220, 70) };
            put(s, Circle::with_center(p + Point::new(0, -6), 3).into_styled(PrimitiveStyle::with_fill(fc)));
        }
    }

    // walk in from the left, a hoof lands every 2 steps
    let walk_end = WALK_STEPS * STEP;
    let tw = t.min(walk_end);
    let x = -70.0 + tw / walk_end * 175.0;
    let phase = PI * tw / (2.0 * STEP);
    let walking = t < walk_end;
    let bob = if walking { fabsf(sinf(phase)) * 1.5 } else { 0.0 };
    let b = Point::new(x as i32, 92 - bob as i32);

    // shadow
    put(
        s,
        Ellipse::with_center(Point::new(b.x + 8, 121), Size::new(100, 10)).into_styled(PrimitiveStyle::with_fill(rgb(58, 108, 44))),
    );

    let swing = if walking { sinf(phase) * 24.0 } else { 0.0 };
    let since_snort = t - SNORT;
    pig(s, b, swing, t, since_snort);

    // speech bubble after the snorts
    if (0.0..1.0).contains(&since_snort) {
        let at = Point::new(b.x + 58, 34);
        let style = PrimitiveStyleBuilder::new()
            .fill_color(Rgb565::WHITE)
            .stroke_color(rgb(60, 60, 60))
            .stroke_width(1)
            .build();
        put(
            s,
            Triangle::new(at + Point::new(4, 16), at + Point::new(14, 16), at + Point::new(0, 26)).into_styled(style),
        );
        put(
            s,
            RoundedRectangle::with_equal_corners(Rectangle::new(at, Size::new(46, 18)), Size::new(6, 6)).into_styled(style),
        );
        let center = TextStyleBuilder::new().alignment(Alignment::Center).baseline(Baseline::Middle).build();
        put(
            s,
            Text::with_text_style("OINK!", at + Point::new(23, 9), MonoTextStyle::new(&FONT_6X13_BOLD, rgb(200, 60, 90)), center),
        );
    }
}

/// One leg: thigh from the hip, then the shin, then the hoof. `angle` in degrees, 0 = straight
/// down, positive = swung forward.
fn leg(s: &mut Strip, hip: Point, angle: f32, skin: Rgb565) {
    let a = angle * PI / 180.0;
    let knee = hip + Point::new((sinf(a) * 13.0) as i32, (cosf(a) * 13.0) as i32);
    // the shin trails a bit behind the thigh
    let b = a - 0.25 * fabsf(a) - 0.05;
    let foot = knee + Point::new((sinf(b) * 11.0) as i32, (cosf(b) * 11.0) as i32);
    put(s, Line::new(hip, knee).into_styled(PrimitiveStyle::with_stroke(skin, 9)));
    put(s, Line::new(knee, foot).into_styled(PrimitiveStyle::with_stroke(skin, 6)));
    put(s, Rectangle::new(foot + Point::new(-3, -1), Size::new(7, 4)).into_styled(PrimitiveStyle::with_fill(HOOF)));
}

/// Realistic-ish pig facing right, `b` is the middle of the body.
fn pig(s: &mut Strip, b: Point, swing: f32, t: f32, since_snort: f32) {
    let fill = PrimitiveStyle::with_fill;

    // far legs, in shade (trot: far back goes with near front)
    leg(s, b + Point::new(-26, 12), swing, SKIN_DARK);
    leg(s, b + Point::new(24, 12), -swing, SKIN_DARK);

    // tail, curling and twitching
    put(
        s,
        Arc::with_center(b + Point::new(-46, -10), 9, (150.0 + sinf(t * 9.0) * 50.0).deg(), 300.0.deg())
            .into_styled(PrimitiveStyle::with_stroke(SKIN_DARK, 2)),
    );

    // body: shade layer, mid tone, highlights along the back, darker belly
    put(s, Ellipse::with_center(b, Size::new(90, 48)).into_styled(fill(SKIN_SH)));
    put(s, Circle::with_center(b + Point::new(-28, -1), 46).into_styled(fill(SKIN_SH)));
    put(s, Circle::with_center(b + Point::new(22, -2), 44).into_styled(fill(SKIN_SH)));
    put(s, Ellipse::with_center(b + Point::new(0, -3), Size::new(84, 40)).into_styled(fill(SKIN)));
    put(s, Circle::with_center(b + Point::new(-28, -3), 41).into_styled(fill(SKIN)));
    put(s, Circle::with_center(b + Point::new(22, -4), 39).into_styled(fill(SKIN)));
    put(s, Ellipse::with_center(b + Point::new(-4, -13), Size::new(72, 14)).into_styled(fill(SKIN_HI)));
    put(s, Ellipse::with_center(b + Point::new(-10, -16), Size::new(42, 6)).into_styled(fill(SKIN_HI2)));
    put(s, Ellipse::with_center(b + Point::new(0, 17), Size::new(56, 9)).into_styled(fill(SKIN_SH)));

    // bristles along the back
    for dx in (-34..34).step_by(7) {
        let p = b + Point::new(dx, -21 - (fabsf(dx as f32) < 20.0) as i32);
        put(s, Line::new(p, p + Point::new(-1, -2)).into_styled(PrimitiveStyle::with_stroke(SKIN_DARK, 1)));
    }

    // near legs
    leg(s, b + Point::new(-28, 13), -swing, SKIN);
    leg(s, b + Point::new(22, 13), swing, SKIN);

    // head: jowl, skull, the snout tapering to a flat disc
    let h = b + Point::new(48, -6);
    let wiggle = if (0.0..0.375).contains(&since_snort) {
        (sinf(since_snort * 80.0) * 2.0) as i32
    } else {
        0
    };
    put(s, Ellipse::with_center(h + Point::new(-4, 10), Size::new(30, 26)).into_styled(fill(SKIN_SH)));
    put(s, Ellipse::with_center(h, Size::new(34, 30)).into_styled(fill(SKIN)));
    put(s, Ellipse::with_center(h + Point::new(-2, -8), Size::new(22, 8)).into_styled(fill(SKIN_HI)));
    put(
        s,
        Triangle::new(h + Point::new(8, -10), h + Point::new(8, 12), h + Point::new(24 + wiggle, 2)).into_styled(fill(SKIN)),
    );
    put(
        s,
        Triangle::new(h + Point::new(10, 4), h + Point::new(8, 12), h + Point::new(24 + wiggle, 4)).into_styled(fill(SKIN_SH)),
    );
    let snout = h + Point::new(24 + wiggle, 1);
    put(s, Ellipse::with_center(snout, Size::new(8, 17)).into_styled(fill(SKIN_DARK)));
    put(s, Ellipse::with_center(snout + Point::new(1, 0), Size::new(5, 14)).into_styled(fill(rgb(226, 150, 150))));
    for dy in [-4, 3] {
        put(s, Ellipse::with_center(snout + Point::new(1, dy), Size::new(2, 4)).into_styled(fill(rgb(90, 40, 40))));
    }
    put(
        s,
        Line::new(h + Point::new(10, 10), h + Point::new(20 + wiggle, 8)).into_styled(PrimitiveStyle::with_stroke(SKIN_DARK, 1)),
    );

    // eye with a glint and a heavy lid
    let e = h + Point::new(6, -5);
    put(s, Circle::with_center(e, 5).into_styled(fill(rgb(30, 18, 18))));
    put(s, Rectangle::new(e + Point::new(1, -1), Size::new(1, 1)).into_styled(fill(Rgb565::WHITE)));
    put(s, Line::new(e + Point::new(-4, -3), e + Point::new(3, -4)).into_styled(PrimitiveStyle::with_stroke(SKIN_DARK, 1)));

    // floppy ear hanging forward over the eye, flicks once after the snort
    let flick = if (0.4..0.6).contains(&since_snort) { -6 } else { 0 };
    put(
        s,
        Triangle::new(h + Point::new(-10, -12), h + Point::new(2, -16), h + Point::new(14, -2 + flick))
            .into_styled(fill(SKIN_SH)),
    );
    put(
        s,
        Line::new(h + Point::new(2, -16), h + Point::new(14, -2 + flick)).into_styled(PrimitiveStyle::with_stroke(SKIN_HI, 1)),
    );

    // neck wrinkles
    for dy in [0, 5] {
        put(
            s,
            Arc::with_center(h + Point::new(-14, 4 + dy), 10, 300.0.deg(), 80.0.deg())
                .into_styled(PrimitiveStyle::with_stroke(SKIN_SH, 1)),
        );
    }
}
