//! Boot screen: the title and the team names, shown for a few seconds.
//! (Older animated intros are in the git history.)

use embassy_time::{Duration, Timer};
use embedded_graphics::{
    mono_font::{MonoTextStyle, iso_8859_13 as lt},
    pixelcolor::Rgb565,
    prelude::*,
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};

use crate::gfx::{Display, Strip, W, rgb};

const SECS: u64 = 3;

const TITLE: [&str; 2] = ["IMPEDANSO", "ANALIZATORIUS"];
const NAMES: [&str; 3] = ["Mykolas P", "Tomas V", "Dovydas J"];

pub async fn play(display: &mut Display) {
    display.frame(screen).await;
    Timer::after(Duration::from_secs(SECS)).await;
}

fn screen(s: &mut Strip) {
    let _ = s.clear(Rgb565::BLACK);
    let center = TextStyleBuilder::new()
        .alignment(Alignment::Center)
        .baseline(Baseline::Top)
        .build();
    let title = MonoTextStyle::new(&lt::FONT_10X20, Rgb565::WHITE);
    for (i, line) in TITLE.iter().enumerate() {
        let _ = Text::with_text_style(line, Point::new(W / 2, 14 + i as i32 * 22), title, center)
            .draw(s);
    }
    let names = MonoTextStyle::new(&lt::FONT_6X10, rgb(160, 160, 160));
    for (i, name) in NAMES.iter().enumerate() {
        let _ = Text::with_text_style(name, Point::new(W / 2, 74 + i as i32 * 14), names, center)
            .draw(s);
    }
}
