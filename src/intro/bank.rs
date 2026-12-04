//! Piggy bank: spinning gold coins drop into a shiny piggy bank, each one lands with a relay
//! click, the bank squashes and a "+1" pops out. Ends in a jackpot roll.

use embedded_graphics::{
    mono_font::{MonoTextStyle, iso_8859_7::{FONT_6X10, FONT_10X20}},
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{Arc, Circle, Ellipse, Line, PrimitiveStyle, PrimitiveStyleBuilder, Rectangle, RoundedRectangle, Triangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};
use libm::{cosf, expf, fabsf, sinf};

use super::{Anim, hits};
use crate::gfx::{H, Strip, W, put, rgb, vgradient};

const BPM: f32 = 120.0;
const STEP: f32 = 60.0 / BPM / 4.0;
const PATTERN: &[&[u8; 16]] = &[b"....x...x...x..x", b"..x...x.x.x.xxxx"];
/// how long a coin falls before it hits the slot (and clicks)
const FALL: f32 = 0.45;

pub const ANIM: Anim = Anim {
    name: "PIGGY BANK",
    bpm: BPM,
    pattern: PATTERN,
    scene,
};

const GOLD: Rgb565 = rgb(255, 205, 50);
const GOLD_DARK: Rgb565 = rgb(200, 140, 20);
const GOLD_HI: Rgb565 = rgb(255, 235, 140);
const BANK: Rgb565 = rgb(255, 140, 185);
const BANK_SH: Rgb565 = rgb(220, 95, 145);
const BANK_DARK: Rgb565 = rgb(160, 50, 95);

const SLOT: Point = Point::new(118, 40);

fn scene(s: &mut Strip, t: f32) {
    vgradient(s, 0, 112, (18, 60, 72), (8, 28, 40));
    // wooden shelf
    vgradient(s, 112, H, (150, 100, 60), (100, 62, 36));
    put(s, Rectangle::new(Point::new(0, 112), Size::new(W as u32, 2)).into_styled(PrimitiveStyle::with_fill(rgb(190, 140, 90))));

    // squash from the latest coin
    let mut count = 0;
    let mut last = -10.0;
    for th in hits(PATTERN, STEP) {
        if th <= t {
            count += 1;
            last = th;
        }
    }
    let e = expf(-(t - last) * 12.0) * cosf((t - last) * 30.0);
    bank(s, e, t);

    // coins in the air
    for (i, th) in hits(PATTERN, STEP).enumerate() {
        let u = (t - (th - FALL)) / FALL;
        if (0.0..1.0).contains(&u) {
            let y = -12.0 + (SLOT.y as f32 + 2.0) * u * u; // falling, speeding up
            coin(s, Point::new(SLOT.x + 13, y as i32), t * 9.0 + i as f32);
        }
        // "+1" floating up and a burst of sparkles after each landing
        let a = t - th;
        if (0.0..0.5).contains(&a) {
            let p = Point::new(SLOT.x + 22, SLOT.y - 8 - (a * 50.0) as i32);
            let center = TextStyleBuilder::new().alignment(Alignment::Center).baseline(Baseline::Middle).build();
            put(s, Text::with_text_style("+1", p, MonoTextStyle::new(&FONT_6X10, GOLD_HI), center));
            for k in 0..8 {
                let ang = k as f32 * 0.785 + i as f32;
                let r0 = 6.0 + a * 40.0;
                let c = SLOT + Point::new(13, 0);
                let p0 = c + Point::new((cosf(ang) * r0) as i32, (sinf(ang) * r0 * 0.6) as i32);
                let p1 = c + Point::new((cosf(ang) * (r0 + 4.0)) as i32, (sinf(ang) * (r0 + 4.0) * 0.6) as i32);
                put(s, Line::new(p0, p1).into_styled(PrimitiveStyle::with_stroke(GOLD_HI, 1)));
            }
        }
    }

    // counter
    coin(s, Point::new(W - 46, 14), 0.0);
    let num = [b'x', b' ', b'0' + (count / 10) as u8, b'0' + (count % 10) as u8];
    let top = TextStyleBuilder::new().baseline(Baseline::Middle).build();
    put(
        s,
        Text::with_text_style(core::str::from_utf8(&num).unwrap_or(""), Point::new(W - 36, 15), MonoTextStyle::new(&FONT_10X20, GOLD), top),
    );
}

/// Spinning coin seen edge-on now and then.
fn coin(s: &mut Strip, c: Point, spin: f32) {
    let w = (16.0 * fabsf(cosf(spin))).max(2.0) as u32;
    put(s, Ellipse::with_center(c, Size::new(w, 16)).into_styled(PrimitiveStyle::with_fill(GOLD_DARK)));
    if w > 5 {
        put(s, Ellipse::with_center(c, Size::new(w - 3, 13)).into_styled(PrimitiveStyle::with_fill(GOLD)));
        put(s, Ellipse::with_center(c + Point::new(-(w as i32) / 6, -3), Size::new(w / 3 + 1, 4)).into_styled(PrimitiveStyle::with_fill(GOLD_HI)));
    }
}

/// Glossy piggy bank, `e` is the squash from the last coin (0 = rest).
fn bank(s: &mut Strip, e: f32, t: f32) {
    let fill = PrimitiveStyle::with_fill;
    let w = (100.0 * (1.0 + 0.06 * e)) as u32;
    let h = (66.0 * (1.0 - 0.08 * e)) as u32;
    let c = Point::new(120, 112 - 8 - h as i32 / 2);
    let top = c.y - h as i32 / 2;

    // shadow and legs
    put(s, Ellipse::with_center(Point::new(122, 114), Size::new(96, 8)).into_styled(fill(rgb(80, 50, 30))));
    for dx in [-30, -14, 14, 30] {
        put(s, RoundedRectangle::with_equal_corners(Rectangle::new(Point::new(c.x + dx - 6, 100), Size::new(12, 12)), Size::new(3, 3)).into_styled(fill(BANK_SH)));
    }

    // curly tail
    put(
        s,
        Arc::with_center(Point::new(c.x - w as i32 / 2 - 2, c.y - 2), 10, (180.0 + sinf(t * 8.0) * 30.0).deg(), 290.0.deg())
            .into_styled(PrimitiveStyle::with_stroke(BANK_DARK, 2)),
    );

    // body with a darker belly and a glossy shine
    put(s, Ellipse::with_center(c, Size::new(w, h)).into_styled(fill(BANK_SH)));
    put(s, Ellipse::with_center(c + Point::new(0, -4), Size::new(w - 6, h - 12)).into_styled(fill(BANK)));
    put(s, Ellipse::with_center(Point::new(c.x - 22, top + 12), Size::new(30, 10)).into_styled(fill(rgb(255, 215, 235))));
    put(s, Circle::with_center(Point::new(c.x - 38, top + 20), 5).into_styled(fill(Rgb565::WHITE)));

    // ear, eye, snout
    let outline = PrimitiveStyleBuilder::new().fill_color(BANK).stroke_color(BANK_DARK).stroke_width(1).build();
    put(
        s,
        Triangle::new(Point::new(c.x + 26, top + 6), Point::new(c.x + 34, top - 10), Point::new(c.x + 42, top + 10)).into_styled(outline),
    );
    put(s, Circle::with_center(Point::new(c.x + 30, c.y - 8), 7).into_styled(fill(rgb(40, 20, 30))));
    put(s, Rectangle::new(Point::new(c.x + 31, c.y - 10), Size::new(2, 2)).into_styled(fill(Rgb565::WHITE)));
    let snout = Point::new(c.x + w as i32 / 2 - 2, c.y + 4);
    put(s, Ellipse::with_center(snout, Size::new(16, 24)).into_styled(PrimitiveStyleBuilder::new().fill_color(rgb(255, 120, 170)).stroke_color(BANK_DARK).stroke_width(1).build()));
    for dy in [-5, 5] {
        put(s, Ellipse::with_center(snout + Point::new(1, dy), Size::new(4, 6)).into_styled(fill(BANK_DARK)));
    }

    // coin slot
    put(
        s,
        RoundedRectangle::with_equal_corners(Rectangle::new(Point::new(SLOT.x, top + 2), Size::new(26, 5)), Size::new(2, 2))
            .into_styled(fill(rgb(70, 20, 45))),
    );
}
