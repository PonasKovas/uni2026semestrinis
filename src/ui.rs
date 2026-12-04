//! Main screen (in Lithuanian): empty |Z| frequency response plot on the left, R / L / C
//! readout on the right.
//!
//! Two font sets: ISO-8859-13 (Baltic) has the Lithuanian letters, ISO-8859-7 (Greek) has Ω and θ.

use embedded_graphics::{
    mono_font::{
        MonoTextStyle, iso_8859_13 as lt,
        iso_8859_7::{FONT_4X6, FONT_6X10, FONT_7X13, FONT_7X13_BOLD},
    },
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{Circle, PrimitiveStyle, PrimitiveStyleBuilder, Rectangle, RoundedRectangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};

use crate::gfx::{Display, H, Strip, W, rgb};

const BG: Rgb565 = rgb(8, 12, 26);
const CARD: Rgb565 = rgb(16, 24, 44);
const BORDER: Rgb565 = rgb(50, 70, 110);
const TEXT: Rgb565 = rgb(210, 220, 235);
const DIM: Rgb565 = rgb(90, 105, 135);
const GRID: Rgb565 = rgb(40, 55, 85);
const GRID_MINOR: Rgb565 = rgb(24, 34, 58);

// plot area: 5 decades of frequency (10 Hz .. 1 MHz) by 6 decades of |Z| (1 ohm .. 1 Mohm)
const PX: i32 = 28;
const PY: i32 = 25;
const DECADE_X: i32 = 26;
const DECADE_Y: i32 = 15;
const PW: i32 = 5 * DECADE_X;
const PH: i32 = 6 * DECADE_Y;

pub async fn draw_main(display: &mut Display) {
    display.frame(main_screen).await;
}

fn main_screen(s: &mut Strip) {
    let _ = s.clear(BG);
    top_bar(s);
    plot(s);
    readout(s);
}

fn top_bar(s: &mut Strip) {
    for y in 0..13 {
        let k = y as f32 / 13.0;
        let c = rgb((20.0 + 20.0 * k) as u8, (40.0 + 30.0 * k) as u8, (80.0 + 40.0 * k) as u8);
        let _ = s.fill_solid(&Rectangle::new(Point::new(0, y), Size::new(W as u32, 1)), c);
    }
    let top = TextStyleBuilder::new().baseline(Baseline::Top).build();
    let _ = Text::with_text_style(
        "IMPEDANSO ANALIZATORIUS",
        Point::new(4, 2),
        MonoTextStyle::new(&lt::FONT_6X10, Rgb565::WHITE),
        top,
    )
    .draw(s);
    let _ = Circle::with_center(Point::new(W - 56, 6), 6)
        .into_styled(PrimitiveStyle::with_fill(rgb(60, 230, 120)))
        .draw(s);
    let _ = Text::with_text_style(
        "PARUOŠTA",
        Point::new(W - 51, 2),
        MonoTextStyle::new(&lt::FONT_6X10, rgb(160, 255, 190)),
        top,
    )
    .draw(s);
}

fn card(s: &mut Strip, area: Rectangle) {
    let style = PrimitiveStyleBuilder::new()
        .fill_color(CARD)
        .stroke_color(BORDER)
        .stroke_width(1)
        .build();
    let _ = RoundedRectangle::with_equal_corners(area, Size::new(5, 5))
        .into_styled(style)
        .draw(s);
}

fn plot(s: &mut Strip) {
    card(s, Rectangle::new(Point::new(2, 16), Size::new(158, H as u32 - 18)));

    let small = MonoTextStyle::new(&FONT_4X6, DIM);
    let top_left = TextStyleBuilder::new().baseline(Baseline::Top).build();
    let _ = Text::with_text_style("|Z| [Ω]", Point::new(6, 18), MonoTextStyle::new(&FONT_4X6, TEXT), top_left)
        .draw(s);
    let _ = Text::with_text_style("f [Hz]", Point::new(PX + PW - 22, 18), MonoTextStyle::new(&FONT_4X6, TEXT), top_left)
        .draw(s);

    // minor grid: 2..9 inside each decade, log spaced
    for d in 0..5 {
        for m in 2..10 {
            let x = PX + d * DECADE_X + (libm::log10f(m as f32) * DECADE_X as f32) as i32;
            dotted_v(s, x, PY, PH, 4, GRID_MINOR);
        }
    }
    for d in 0..6 {
        for m in 2..10 {
            let y = PY + PH - d * DECADE_Y - (libm::log10f(m as f32) * DECADE_Y as f32) as i32;
            dotted_h(s, PX, y, PW, 4, GRID_MINOR);
        }
    }

    // decades
    let center = TextStyleBuilder::new().alignment(Alignment::Center).baseline(Baseline::Top).build();
    for (d, label) in ["10", "100", "1k", "10k", "100k", "1M"].iter().enumerate() {
        let x = PX + d as i32 * DECADE_X;
        dotted_v(s, x, PY, PH, 2, GRID);
        let _ = Text::with_text_style(label, Point::new(x, PY + PH + 3), small, center).draw(s);
    }
    let right = TextStyleBuilder::new().alignment(Alignment::Right).baseline(Baseline::Middle).build();
    for (d, label) in ["1", "10", "100", "1k", "10k", "100k", "1M"].iter().enumerate() {
        let y = PY + PH - d as i32 * DECADE_Y;
        dotted_h(s, PX, y, PW, 2, GRID);
        let _ = Text::with_text_style(label, Point::new(PX - 3, y), small, right).draw(s);
    }

    // axes
    let axis = PrimitiveStyle::with_fill(DIM);
    let _ = Rectangle::new(Point::new(PX, PY), Size::new(1, PH as u32 + 1)).into_styled(axis).draw(s);
    let _ = Rectangle::new(Point::new(PX, PY + PH), Size::new(PW as u32 + 1, 1)).into_styled(axis).draw(s);

    let middle = TextStyleBuilder::new().alignment(Alignment::Center).baseline(Baseline::Middle).build();
    let _ = Text::with_text_style(
        "NĖRA DUOMENŲ",
        Point::new(PX + PW / 2, PY + PH / 2),
        MonoTextStyle::new(&lt::FONT_6X10, DIM),
        middle,
    )
    .draw(s);
}

fn readout(s: &mut Strip) {
    let x = 164;
    card(s, Rectangle::new(Point::new(x, 16), Size::new(W as u32 - x as u32 - 2, H as u32 - 18)));

    let top = TextStyleBuilder::new().baseline(Baseline::Top).build();
    let _ = Text::with_text_style("KOMPONENTAS", Point::new(x + 4, 20), MonoTextStyle::new(&lt::FONT_6X10, DIM), top)
        .draw(s);

    let rows = [
        ("R:", "...", "Ω", rgb(255, 110, 110)),
        ("L:", "...", "H", rgb(110, 230, 140)),
        ("C:", "...", "F", rgb(110, 170, 255)),
    ];
    for (i, (label, value, unit, color)) in rows.iter().enumerate() {
        let y = 34 + i as i32 * 16;
        let _ = Text::with_text_style(label, Point::new(x + 6, y), MonoTextStyle::new(&FONT_7X13_BOLD, *color), top)
            .draw(s);
        let _ = Text::with_text_style(value, Point::new(x + 27, y), MonoTextStyle::new(&FONT_7X13, TEXT), top)
            .draw(s);
        let _ = Text::with_text_style(unit, Point::new(x + 55, y), MonoTextStyle::new(&FONT_7X13, *color), top)
            .draw(s);
    }

    let _ = Rectangle::new(Point::new(x + 6, 85), Size::new(62, 1))
        .into_styled(PrimitiveStyle::with_fill(BORDER))
        .draw(s);

    let small = MonoTextStyle::new(&FONT_6X10, DIM);
    for (i, line) in ["|Z| ... Ω", "θ   ... °", "f   ... Hz"].iter().enumerate() {
        let _ = Text::with_text_style(line, Point::new(x + 6, 90 + i as i32 * 12), small, top).draw(s);
    }
}

fn dotted_v(s: &mut Strip, x: i32, y: i32, len: i32, every: i32, c: Rgb565) {
    if !(s.rows().start <= y + len && y < s.rows().end) {
        return;
    }
    for yy in (y..=y + len).step_by(every as usize) {
        let _ = Pixel(Point::new(x, yy), c).draw(s);
    }
}

fn dotted_h(s: &mut Strip, x: i32, y: i32, len: i32, every: i32, c: Rgb565) {
    if !s.rows().contains(&y) {
        return;
    }
    for xx in (x..=x + len).step_by(every as usize) {
        let _ = Pixel(Point::new(xx, y), c).draw(s);
    }
}
