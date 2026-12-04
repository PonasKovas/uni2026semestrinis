//! Boot intro: the title bouncing in, then the team names scrolling by.
//! (Six older pig animations are in the first commit.)

use embassy_time::Instant;
use embedded_graphics::{
    mono_font::{
        MonoTextStyle,
        iso_8859_7::FONT_9X15_BOLD,
        iso_8859_13::FONT_10X20,
    },
    prelude::*,
    primitives::Rectangle,
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};
use libm::{expf, fabsf, sinf};

use crate::gfx::{Display, H, Scaled, Strip, W, hash, hue, rgb};

const TITLE_SECS: f32 = 3.0;
const NAMES_SECS: f32 = 2.0;

const TITLE: [&str; 2] = ["IMPEDANCO", "ANALYZATORIUS"];
const NAMES: [&str; 3] = ["Mykolas P", "Tomas V", "Dovydas J"];

pub async fn play(display: &mut Display) {
    run(display, TITLE_SECS, title_scene).await;
    run(display, NAMES_SECS, names_scene).await;
}

/// Draws `scene(time)` as fast as the SPI allows (~30 fps) for `secs`.
async fn run(display: &mut Display, secs: f32, scene: fn(&mut Strip, f32)) {
    let start = Instant::now();
    loop {
        let t = start.elapsed().as_micros() as f32 / 1e6;
        if t > secs {
            break;
        }
        display.frame(|s| scene(s, t)).await;
    }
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
