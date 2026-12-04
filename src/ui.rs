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
    primitives::{Circle, Line, PrimitiveStyle, PrimitiveStyleBuilder, Rectangle, RoundedRectangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};

use crate::{
    gfx::{Display, H, Strip, W, put, rgb},
    measure::{Complex, DECADES, F_MIN, POINTS, Point as MPoint},
};

const CURVE: Rgb565 = rgb(90, 220, 255);
const PHASE: Rgb565 = rgb(255, 170, 60);
const PHASE_DIM: Rgb565 = rgb(150, 100, 40);

const BG: Rgb565 = rgb(8, 12, 26);
const CARD: Rgb565 = rgb(16, 24, 44);
const BORDER: Rgb565 = rgb(50, 70, 110);
const TEXT: Rgb565 = rgb(210, 220, 235);
const DIM: Rgb565 = rgb(90, 105, 135);
const GRID: Rgb565 = rgb(40, 55, 85);
const GRID_MINOR: Rgb565 = rgb(24, 34, 58);

// plot area: 10 Hz .. 2 MHz (24 px a decade) by 6 decades of |Z| (1 ohm .. 1 Mohm)
const PX: i32 = 28;
const PY: i32 = 25;
const DECADE_X: i32 = 24;
const DECADE_Y: i32 = 15;
// 10 Hz .. 2 MHz = 5.3 decades; one pixel column per sweep point
const PW: i32 = POINTS as i32 - 1;
const PH: i32 = 6 * DECADE_Y;

/// What the top bar says on the right.
#[derive(Clone, Copy)]
pub enum Status {
    Ready,
    /// percent done
    Measuring(u32),
}

/// The whole screen, with the curve through `points` (the ones measured so far) and the
/// cursor on point `cursor`, if any.
pub async fn draw_main(display: &mut Display, status: Status, points: &[MPoint], cursor: Option<usize>) {
    display.frame(|s| main_screen(s, status, points, cursor)).await;
}

/// After a new point was added to `points`: redraws only the rows its line segment crosses.
pub async fn draw_new_point(display: &mut Display, status: Status, points: &[MPoint]) {
    let Some(last) = points.last() else { return };
    if points.len() == 1 {
        // first point: the "no data" text has to go
        return draw_main(display, status, points, None).await;
    }
    let prev = &points[points.len() - 2];
    let ys = [plot_y(prev.z.abs()), plot_y(last.z.abs()), phase_y(prev.z), phase_y(last.z)];
    let (lo, hi) = (ys.iter().min().unwrap_or(&PY), ys.iter().max().unwrap_or(&PY));
    display.frame_rows(lo - 2, hi + 3, |s| main_screen(s, status, points, None)).await;
}

fn main_screen(s: &mut Strip, status: Status, points: &[MPoint], cursor: Option<usize>) {
    let _ = s.clear(BG);
    top_bar(s, status);
    plot(s, points);
    let at = cursor.and_then(|i| points.get(i));
    if let Some(p) = at {
        cursor_marks(s, p);
    }
    readout(s, at);
}

/// Vertical line through the plot and a dot on each curve.
fn cursor_marks(s: &mut Strip, p: &MPoint) {
    let x = plot_x(p.f);
    dotted_v(s, x, PY, PH, 2, rgb(230, 230, 240));
    let outline = |c| PrimitiveStyleBuilder::new().fill_color(c).stroke_color(Rgb565::WHITE).stroke_width(1).build();
    put(s, Circle::with_center(Point::new(x, phase_y(p.z)), 5).into_styled(outline(PHASE)));
    put(s, Circle::with_center(Point::new(x, plot_y(p.z.abs())), 6).into_styled(outline(CURVE)));
}

fn plot_x(f: f32) -> i32 {
    PX + (libm::log10f(f / F_MIN) / DECADES * PW as f32 + 0.5) as i32
}

/// |Z| on the 1 ohm .. 1 Mohm axis, clamped to its ends.
fn plot_y(z: f32) -> i32 {
    let d = libm::log10f(z.max(1e-3)).clamp(0.0, 6.0);
    PY + PH - (d / 6.0 * PH as f32 + 0.5) as i32
}

/// Phase on the -90° (bottom) .. +90° (top) axis: 30° per |Z| decade line, clamped.
fn phase_y(z: Complex) -> i32 {
    let deg = z.arg().to_degrees().clamp(-90.0, 90.0);
    PY + PH / 2 - (deg / 180.0 * PH as f32) as i32
}

/// Redraws only the top bar.
pub async fn draw_status(display: &mut Display, status: Status) {
    display.frame_rows(0, 13, |s| top_bar(s, status)).await;
}

fn top_bar(s: &mut Strip, status: Status) {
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
    let mut buf = *b"MATUOJAMA 100%";
    let (text, dot, color) = match status {
        Status::Ready => ("PARUOŠTA", rgb(60, 230, 120), rgb(160, 255, 190)),
        Status::Measuring(pct) => {
            let pct = pct.min(100);
            let digits = [b' ', b'0' + (pct / 10 % 10) as u8, b'0' + (pct % 10) as u8];
            buf[10] = if pct == 100 { b'1' } else { b' ' };
            buf[11..13].copy_from_slice(&digits[1..]);
            if pct < 10 {
                buf[11] = b' ';
            }
            (core::str::from_utf8(&buf).unwrap_or(""), rgb(255, 190, 60), rgb(255, 225, 150))
        }
    };
    let x = W - 4 - text.chars().count() as i32 * 6;
    let _ = Circle::with_center(Point::new(x - 6, 6), 6).into_styled(PrimitiveStyle::with_fill(dot)).draw(s);
    let _ = Text::with_text_style(text, Point::new(x, 2), MonoTextStyle::new(&lt::FONT_6X10, color), top).draw(s);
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

fn plot(s: &mut Strip, points: &[MPoint]) {
    card(s, Rectangle::new(Point::new(2, 16), Size::new(158, H as u32 - 18)));

    let small = MonoTextStyle::new(&FONT_4X6, DIM);
    let top_left = TextStyleBuilder::new().baseline(Baseline::Top).build();
    // legend: |Z| in the curve's colour, phase in its colour
    let _ = Text::with_text_style("|Z| [Ω]", Point::new(6, 18), MonoTextStyle::new(&FONT_4X6, CURVE), top_left)
        .draw(s);
    let _ = Text::with_text_style("θ [°]", Point::new(42, 18), MonoTextStyle::new(&FONT_4X6, PHASE), top_left)
        .draw(s);
    let _ = Text::with_text_style("f [Hz]", Point::new(PX + PW - 22, 18), MonoTextStyle::new(&FONT_4X6, TEXT), top_left)
        .draw(s);
    // phase scale on the right edge, inside the plot
    let right_mid = TextStyleBuilder::new().alignment(Alignment::Right).baseline(Baseline::Middle).build();
    for (label, y) in [("90", PY + 3), ("0", PY + PH / 2 - 4), ("-90", PY + PH - 4)] {
        let _ = Text::with_text_style(label, Point::new(PX + PW - 1, y), MonoTextStyle::new(&FONT_4X6, PHASE_DIM), right_mid)
            .draw(s);
    }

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

    if points.is_empty() {
        let middle = TextStyleBuilder::new().alignment(Alignment::Center).baseline(Baseline::Middle).build();
        let _ = Text::with_text_style(
            "NĖRA DUOMENŲ",
            Point::new(PX + PW / 2, PY + PH / 2),
            MonoTextStyle::new(&lt::FONT_6X10, DIM),
            middle,
        )
        .draw(s);
        return;
    }

    // phase under the |Z| curve, thinner
    let phase = PrimitiveStyle::with_stroke(PHASE, 1);
    let at_phase = |p: &MPoint| Point::new(plot_x(p.f), phase_y(p.z));
    for pair in points.windows(2) {
        put(s, Line::new(at_phase(&pair[0]), at_phase(&pair[1])).into_styled(phase));
    }

    // |Z| curve
    let curve = PrimitiveStyle::with_stroke(CURVE, 2);
    let at = |p: &MPoint| Point::new(plot_x(p.f), plot_y(p.z.abs()));
    if points.len() == 1 {
        put(s, Rectangle::new(at(&points[0]) - Point::new(1, 1), Size::new(2, 2)).into_styled(PrimitiveStyle::with_fill(CURVE)));
    }
    for pair in points.windows(2) {
        put(s, Line::new(at(&pair[0]), at(&pair[1])).into_styled(curve));
    }
}

fn readout(s: &mut Strip, at: Option<&MPoint>) {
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

    // values at the cursor: label on the left, value right-aligned
    let right = TextStyleBuilder::new().alignment(Alignment::Right).baseline(Baseline::Top).build();
    let mut buf = Buf::new();
    let rows: [(&str, Rgb565); 3] = [("|Z|", CURVE), ("θ", PHASE), ("f", TEXT)];
    for (i, (label, color)) in rows.into_iter().enumerate() {
        let y = 90 + i as i32 * 12;
        let _ = Text::with_text_style(label, Point::new(x + 6, y), MonoTextStyle::new(&FONT_6X10, DIM), top).draw(s);
        let value = match (at, i) {
            (None, 0) => "... Ω",
            (None, 1) => "... °",
            (None, _) => "... Hz",
            (Some(p), 0) => si(&mut buf, p.z.abs(), "Ω"),
            (Some(p), 1) => {
                buf.fixed(p.z.arg().to_degrees(), 1);
                buf.push("°");
                buf.as_str()
            }
            (Some(p), _) => si(&mut buf, p.f, "Hz"),
        };
        let c = if at.is_some() { color } else { DIM };
        let _ = Text::with_text_style(value, Point::new(x + 70, y), MonoTextStyle::new(&FONT_6X10, c), right).draw(s);
        buf.clear();
    }
}

/// 4 significant digits with an SI prefix: "10.10kΩ", "1.234MHz", "470.0nF".
fn si<'a>(buf: &'a mut Buf, v: f32, unit: &str) -> &'a str {
    const PREFIXES: [(f32, &str); 8] = [
        (1e9, "G"),
        (1e6, "M"),
        (1e3, "k"),
        (1.0, ""),
        (1e-3, "m"),
        (1e-6, "μ"),
        (1e-9, "n"),
        (1e-12, "p"),
    ];
    let a = libm::fabsf(v);
    // 0.9995 so that 999.96 shows as 1.000k, not 1000.0
    let (scale, prefix) = PREFIXES
        .iter()
        .copied()
        .find(|(scale, _)| a >= scale * 0.9995)
        .unwrap_or((1e-12, "p"));
    let x = v / scale;
    let decimals = if libm::fabsf(x) >= 99.995 { 1 } else if libm::fabsf(x) >= 9.9995 { 2 } else { 3 };
    buf.fixed(x, decimals);
    buf.push(prefix);
    buf.push(unit);
    buf.as_str()
}

/// Small text buffer to format into, no allocator needed.
struct Buf {
    bytes: [u8; 24],
    len: usize,
}

impl Buf {
    fn new() -> Self {
        Self { bytes: [0; 24], len: 0 }
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Buf {
    fn push(&mut self, s: &str) {
        let end = (self.len + s.len()).min(self.bytes.len());
        self.bytes[self.len..end].copy_from_slice(&s.as_bytes()[..end - self.len]);
        self.len = end;
    }

    /// `x` with `decimals` digits after the point, by integer maths: core's float formatting
    /// would cost ~19 KB of flash.
    fn fixed(&mut self, x: f32, decimals: u32) {
        let scale = 10u64.pow(decimals);
        let v = libm::round(x as f64 * scale as f64) as i64;
        if v < 0 {
            self.push("-");
        }
        let v = v.unsigned_abs();
        let mut digits = [0u8; 20];
        let mut n = 0;
        let mut whole = v / scale;
        loop {
            digits[n] = b'0' + (whole % 10) as u8;
            n += 1;
            whole /= 10;
            if whole == 0 {
                break;
            }
        }
        for i in (0..n).rev() {
            self.push(core::str::from_utf8(&digits[i..i + 1]).unwrap_or(""));
        }
        if decimals > 0 {
            self.push(".");
            let frac = v % scale;
            for k in (0..decimals).rev() {
                let d = [b'0' + (frac / 10u64.pow(k) % 10) as u8];
                self.push(core::str::from_utf8(&d).unwrap_or(""));
            }
        }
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
