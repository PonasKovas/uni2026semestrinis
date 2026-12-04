//! Main screen (in Lithuanian): empty |Z| frequency response plot on the left, R / L / C
//! readout on the right.
//!
//! Two font sets: ISO-8859-13 (Baltic) has the Lithuanian letters, ISO-8859-7 (Greek) has Ω and θ.

use core::sync::atomic::{AtomicBool, Ordering};

use embedded_graphics::{
    mono_font::{
        MonoTextStyle,
        iso_8859_7::{FONT_4X6, FONT_6X10, FONT_7X13, FONT_7X13_BOLD},
        iso_8859_13 as lt,
    },
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{
        Circle, Line, PrimitiveStyle, PrimitiveStyleBuilder, Rectangle, RoundedRectangle,
    },
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};

use crate::{
    fit::{Fit, Value},
    gfx::{Display, H, Strip, W, put, rgb},
    measure::{Complex, DECADES, F_MIN, POINTS, Point as MPoint},
    state,
};

const CURVE: Rgb565 = rgb(255, 95, 185); // |Z|: hot pink
const PHASE: Rgb565 = rgb(190, 150, 255); // phase: lilac, so the two curves stay apart
const PHASE_DIM: Rgb565 = rgb(125, 100, 175);
// the fitted model, dashed under the measured curves
const FIT: Rgb565 = rgb(255, 230, 245);
const FIT_PHASE: Rgb565 = rgb(230, 215, 255);
// the fitted main value's label
const MAIN: Rgb565 = rgb(255, 170, 215);

const WARN: Rgb565 = rgb(255, 170, 90);
const GOOD: Rgb565 = rgb(140, 240, 190);
const BAD: Rgb565 = rgb(255, 90, 115);

/// Whether the measurements are calibrated: the plot says so when they aren't.
pub static CALIBRATED: AtomicBool = AtomicBool::new(false);

const BG: Rgb565 = rgb(24, 8, 20); // deep plum
const CARD: Rgb565 = rgb(42, 14, 36);
const BORDER: Rgb565 = rgb(125, 50, 105);
const TEXT: Rgb565 = rgb(255, 228, 242);
const DIM: Rgb565 = rgb(170, 110, 150);
const GRID: Rgb565 = rgb(88, 36, 72);
const GRID_MINOR: Rgb565 = rgb(54, 20, 44);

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
    /// fitting the circuit after a sweep
    Computing,
    Calibrating,
}

/// The whole screen: the last sweep's curve, the cursor on point `cursor`, the fitted circuit.
pub async fn draw_main(display: &mut Display, status: Status, cursor: Option<usize>) {
    display
        .frame(|s| {
            with_sweep(s, |s, points, fit| {
                main_screen(s, status, points, cursor, fit)
            })
        })
        .await;
}

/// During a sweep, after a point was added: redraws only the rows its line segment crosses.
pub async fn draw_new_point(display: &mut Display, status: Status) {
    let rows = state::with(|sw| {
        let points = &sw.points[..sw.measured];
        let [.., prev, last] = points else {
            return None;
        };
        let scale = Scale::SWEEP;
        let ys = [
            scale.y(prev.z.abs()),
            scale.y(last.z.abs()),
            Some(phase_y(prev.z)),
            Some(phase_y(last.z)),
        ];
        let ys = ys.iter().flatten();
        Some((*ys.clone().min().unwrap_or(&PY), *ys.max().unwrap_or(&PY)))
    });
    match rows {
        // the first point: the "no data" text has to go
        None => draw_main(display, status, None).await,
        Some((lo, hi)) => {
            display
                .frame_rows(lo - 2, hi + 3, |s| {
                    with_sweep(s, |s, points, _| main_screen(s, status, points, None, None))
                })
                .await
        }
    }
}

/// Runs `draw` with the shared sweep: the points measured so far and the fit.
fn with_sweep(s: &mut Strip, draw: impl FnOnce(&mut Strip, &[MPoint], Option<&Fit>)) {
    state::with(|sw| draw(s, &sw.points[..sw.measured], sw.fit.as_ref()));
}

fn main_screen(
    s: &mut Strip,
    status: Status,
    points: &[MPoint],
    cursor: Option<usize>,
    fit: Option<&Fit>,
) {
    let _ = s.clear(BG);
    top_bar(s, status);
    // fixed while sweeping (a new point only redraws a few rows), fitted to the curve after
    let scale = if points.len() == POINTS {
        Scale::of(points)
    } else {
        Scale::SWEEP
    };
    plot(s, points, fit, scale);
    let at = cursor.and_then(|i| points.get(i));
    if let Some(p) = at {
        cursor_marks(s, p, scale);
    }
    readout(s, at, fit, points.len() == POINTS);
}

/// The fitted model's |Z| and phase, dashed, under the measured ones.
fn fit_curves(s: &mut Strip, points: &[MPoint], fit: &Fit, scale: Scale) {
    // (|Z|, phase) at the previous point; None above the chart
    let mut prev: Option<(Point, Point)> = None;
    for (i, p) in points.iter().enumerate() {
        let z = fit.z(p.f);
        let x = plot_x(p.f);
        let now = scale
            .y(z.abs())
            .map(|y| (Point::new(x, y), Point::new(x, phase_y(z))));
        if let (Some((m, ph)), Some((m2, ph2))) = (prev, now)
            && i % 4 < 2
        {
            put(
                s,
                Line::new(ph, ph2).into_styled(PrimitiveStyle::with_stroke(FIT_PHASE, 1)),
            );
            put(
                s,
                Line::new(m, m2).into_styled(PrimitiveStyle::with_stroke(FIT, 1)),
            );
        }
        prev = now;
    }
}

/// Vertical line through the plot and a dot on each curve.
fn cursor_marks(s: &mut Strip, p: &MPoint, scale: Scale) {
    let x = plot_x(p.f);
    dotted_v(s, x, PY, PH, 2, rgb(255, 215, 238));
    let outline = |c| {
        PrimitiveStyleBuilder::new()
            .fill_color(c)
            .stroke_color(Rgb565::WHITE)
            .stroke_width(1)
            .build()
    };
    // above the chart: just the line (the values are still on the right)
    if let Some(y) = scale.y(p.z.abs()) {
        put(
            s,
            Circle::with_center(Point::new(x, phase_y(p.z)), 5).into_styled(outline(PHASE)),
        );
        put(
            s,
            Circle::with_center(Point::new(x, y), 6).into_styled(outline(CURVE)),
        );
    }
}

fn plot_x(f: f32) -> i32 {
    PX + (libm::log10f(f / F_MIN) / DECADES * PW as f32 + 0.5) as i32
}

/// Past this the measurement is noise: such points aren't drawn, as if above the chart.
const Z_MAX: f32 = 1e6;
const Z_LABELS: [&str; 10] = [
    "1m", "10m", "100m", "1", "10", "100", "1k", "10k", "100k", "1M",
];

/// The |Z| axis: 10^lo .. 10^hi ohm.
#[derive(Clone, Copy)]
struct Scale {
    lo: i32,
    hi: i32,
}

impl Scale {
    /// While sweeping: fixed, so a new point only redraws a few rows.
    const SWEEP: Scale = Scale { lo: 0, hi: 6 };
    /// lowest decade, 1 mohm (the labels start there)
    const LOWEST: i32 = -3;
    /// fewer decades would make the noise on a flat curve look like wiggles
    const MIN_SPAN: i32 = 3;

    /// Just the decades the curve uses (up to 1 Mohm), at least [`Self::MIN_SPAN`].
    fn of(points: &[MPoint]) -> Self {
        let (mut min, mut max) = (f32::MAX, 0.0f32);
        for z in points
            .iter()
            .map(|p| p.z.abs())
            .filter(|&z| z > 0.0 && z <= Z_MAX)
        {
            min = min.min(z);
            max = max.max(z);
        }
        if max == 0.0 {
            return Self::SWEEP;
        }
        let mut lo = (libm::floorf(libm::log10f(min)) as i32).max(Self::LOWEST);
        let mut hi = (libm::ceilf(libm::log10f(max)) as i32).max(lo + 1).min(6);
        // widen around the curve, alternating sides
        let mut up = true;
        while hi - lo < Self::MIN_SPAN {
            if (up && hi < 6) || lo <= Self::LOWEST {
                hi += 1;
            } else {
                lo -= 1;
            }
            up = !up;
        }
        Self { lo, hi }
    }

    fn decade_px(self) -> f32 {
        PH as f32 / (self.hi - self.lo) as f32
    }

    /// Screen y of |Z| = `z`, clamped at the bottom; `None` above the chart (over 1 Mohm).
    fn y(self, z: f32) -> Option<i32> {
        if z > Z_MAX {
            return None;
        }
        // max/min, not clamp: clamp with bounds that aren't constants can panic, and its message
        // pulls in core's float formatting (~10 KB of flash)
        let d = (libm::log10f(z.max(1e-12)) - self.lo as f32)
            .max(0.0)
            .min((self.hi - self.lo) as f32);
        Some(PY + PH - (d * self.decade_px() + 0.5) as i32)
    }
}

/// Phase on the -90° (bottom) .. +90° (top) axis, clamped.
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
        let c = rgb(
            (95.0 + 70.0 * k) as u8,
            (20.0 + 20.0 * k) as u8,
            (70.0 + 45.0 * k) as u8,
        );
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
        Status::Ready => ("PARUOŠTA", rgb(255, 130, 205), rgb(255, 205, 232)),
        Status::Computing => ("SKAIČIUOJAMA", rgb(200, 140, 255), rgb(230, 205, 255)),
        Status::Calibrating => ("KALIBRAVIMAS", rgb(170, 160, 255), rgb(215, 210, 255)),
        Status::Measuring(pct) => {
            let pct = pct.min(100);
            let digits = [b' ', b'0' + (pct / 10 % 10) as u8, b'0' + (pct % 10) as u8];
            buf[10] = if pct == 100 { b'1' } else { b' ' };
            buf[11..13].copy_from_slice(&digits[1..]);
            if pct < 10 {
                buf[11] = b' ';
            }
            (
                core::str::from_utf8(&buf).unwrap_or(""),
                rgb(255, 190, 60),
                rgb(255, 225, 150),
            )
        }
    };
    let x = W - 4 - text.chars().count() as i32 * 6;
    let _ = Circle::with_center(Point::new(x - 6, 6), 6)
        .into_styled(PrimitiveStyle::with_fill(dot))
        .draw(s);
    let _ = Text::with_text_style(
        text,
        Point::new(x, 2),
        MonoTextStyle::new(&lt::FONT_6X10, color),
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

fn plot(s: &mut Strip, points: &[MPoint], fit: Option<&Fit>, scale: Scale) {
    card(
        s,
        Rectangle::new(Point::new(2, 16), Size::new(158, H as u32 - 18)),
    );

    let small = MonoTextStyle::new(&FONT_4X6, DIM);
    let top_left = TextStyleBuilder::new().baseline(Baseline::Top).build();
    // legend: |Z| in the curve's colour, phase in its colour
    let _ = Text::with_text_style(
        "|Z| [Ω]",
        Point::new(6, 18),
        MonoTextStyle::new(&FONT_4X6, CURVE),
        top_left,
    )
    .draw(s);
    let _ = Text::with_text_style(
        "θ [°]",
        Point::new(42, 18),
        MonoTextStyle::new(&FONT_4X6, PHASE),
        top_left,
    )
    .draw(s);
    let _ = Text::with_text_style(
        "f [Hz]",
        Point::new(PX + PW - 22, 18),
        MonoTextStyle::new(&FONT_4X6, TEXT),
        top_left,
    )
    .draw(s);
    if !CALIBRATED.load(Ordering::Relaxed) {
        let _ = Text::with_text_style(
            "NEKALIBRUOTA",
            Point::new(70, 18),
            MonoTextStyle::new(&lt::FONT_4X6, WARN),
            top_left,
        )
        .draw(s);
    }
    // phase scale on the right edge, inside the plot
    let right_mid = TextStyleBuilder::new()
        .alignment(Alignment::Right)
        .baseline(Baseline::Middle)
        .build();
    for (label, y) in [("90", PY + 3), ("0", PY + PH / 2 - 4), ("-90", PY + PH - 4)] {
        let _ = Text::with_text_style(
            label,
            Point::new(PX + PW - 1, y),
            MonoTextStyle::new(&FONT_4X6, PHASE_DIM),
            right_mid,
        )
        .draw(s);
    }

    // minor grid: 2..9 inside each decade, log spaced
    for d in 0..5 {
        for m in 2..10 {
            let x = PX + d * DECADE_X + (libm::log10f(m as f32) * DECADE_X as f32) as i32;
            dotted_v(s, x, PY, PH, 4, GRID_MINOR);
        }
    }
    let dy = scale.decade_px();
    // the in-between lines only when the decades are tall enough for them
    if dy >= 12.0 {
        for d in 0..scale.hi - scale.lo {
            for m in 2..10 {
                let y = PY + PH - ((d as f32 + libm::log10f(m as f32)) * dy) as i32;
                dotted_h(s, PX, y, PW, 4, GRID_MINOR);
            }
        }
    }

    // decades
    let center = TextStyleBuilder::new()
        .alignment(Alignment::Center)
        .baseline(Baseline::Top)
        .build();
    for (d, label) in ["10", "100", "1k", "10k", "100k", "1M"].iter().enumerate() {
        let x = PX + d as i32 * DECADE_X;
        dotted_v(s, x, PY, PH, 2, GRID);
        let _ = Text::with_text_style(label, Point::new(x, PY + PH + 3), small, center).draw(s);
    }
    let right = TextStyleBuilder::new()
        .alignment(Alignment::Right)
        .baseline(Baseline::Middle)
        .build();
    for e in scale.lo..=scale.hi {
        let label = Z_LABELS[(e - Scale::LOWEST) as usize];
        let y = PY + PH - ((e - scale.lo) as f32 * dy + 0.5) as i32;
        dotted_h(s, PX, y, PW, 2, GRID);
        let _ = Text::with_text_style(label, Point::new(PX - 3, y), small, right).draw(s);
    }

    // axes
    let axis = PrimitiveStyle::with_fill(DIM);
    let _ = Rectangle::new(Point::new(PX, PY), Size::new(1, PH as u32 + 1))
        .into_styled(axis)
        .draw(s);
    let _ = Rectangle::new(Point::new(PX, PY + PH), Size::new(PW as u32 + 1, 1))
        .into_styled(axis)
        .draw(s);

    if points.is_empty() {
        let middle = TextStyleBuilder::new()
            .alignment(Alignment::Center)
            .baseline(Baseline::Middle)
            .build();
        let _ = Text::with_text_style(
            "NĖRA DUOMENŲ",
            Point::new(PX + PW / 2, PY + PH / 2),
            MonoTextStyle::new(&lt::FONT_6X10, DIM),
            middle,
        )
        .draw(s);
        return;
    }

    // the model first, so the measured curves stay on top where the two match
    if let Some(f) = fit {
        fit_curves(s, points, f, scale);
    }

    // |Z| and phase at a point; None above the chart (both left out there: the phase of a
    // point that far up is noise too)
    let at = |p: &MPoint| {
        let x = plot_x(p.f);
        scale
            .y(p.z.abs())
            .map(|y| (Point::new(x, y), Point::new(x, phase_y(p.z))))
    };

    // phase under the |Z| curve, thinner
    let phase = PrimitiveStyle::with_stroke(PHASE, 1);
    for pair in points.windows(2) {
        if let (Some(a), Some(b)) = (at(&pair[0]), at(&pair[1])) {
            put(s, Line::new(a.1, b.1).into_styled(phase));
        }
    }

    // |Z| curve
    let curve = PrimitiveStyle::with_stroke(CURVE, 2);
    if points.len() == 1
        && let Some((m, _)) = at(&points[0])
    {
        put(
            s,
            Rectangle::new(m - Point::new(1, 1), Size::new(2, 2))
                .into_styled(PrimitiveStyle::with_fill(CURVE)),
        );
    }
    for pair in points.windows(2) {
        if let (Some(a), Some(b)) = (at(&pair[0]), at(&pair[1])) {
            put(s, Line::new(a.0, b.0).into_styled(curve));
        }
    }
}

fn readout(s: &mut Strip, at: Option<&MPoint>, fit: Option<&Fit>, swept: bool) {
    let x = 164;
    card(
        s,
        Rectangle::new(
            Point::new(x, 16),
            Size::new(W as u32 - x as u32 - 2, H as u32 - 18),
        ),
    );

    // title: what kind of part it is, or what's going on
    let top = TextStyleBuilder::new().baseline(Baseline::Top).build();
    let center = TextStyleBuilder::new()
        .alignment(Alignment::Center)
        .baseline(Baseline::Top)
        .build();
    let (title, title_color) = match fit {
        Some(f) => (f.kind.name(), Rgb565::WHITE),
        None if swept => ("ATVIRA", DIM), // nothing to fit: open terminals
        None => ("KOMPONENTAS", DIM),
    };
    let _ = Text::with_text_style(
        title,
        Point::new(x + 37, 20),
        MonoTextStyle::new(&lt::FONT_5X8, title_color),
        center,
    )
    .draw(s);

    // the main value big, the parasitics under it; one the data can't resolve is shown dim, as
    // a bound ("<2.0nH")
    let right = TextStyleBuilder::new()
        .alignment(Alignment::Right)
        .baseline(Baseline::Top)
        .build();
    let mut buf = Buf::new();
    match fit {
        None => {
            let _ = Text::with_text_style(
                "...",
                Point::new(x + 70, 31),
                MonoTextStyle::new(&FONT_7X13, DIM),
                right,
            )
            .draw(s);
        }
        Some(f) => {
            for (i, part) in f.parts.iter().flatten().enumerate() {
                let (y, label_font, value_font) = if i == 0 {
                    (31, &FONT_7X13_BOLD, &FONT_7X13)
                } else {
                    (34 + i as i32 * 10, &FONT_6X10, &FONT_6X10)
                };
                let label_color = if i == 0 { MAIN } else { DIM };
                let _ = Text::with_text_style(
                    part.label,
                    Point::new(x + 6, y),
                    MonoTextStyle::new(label_font, label_color),
                    top,
                )
                .draw(s);
                let (v, color) = match part.value {
                    Value::Measured(v) => (v, if i == 0 { Rgb565::WHITE } else { TEXT }),
                    Value::Below(v) => {
                        buf.push("<");
                        (v, DIM)
                    }
                    Value::Above(v) => {
                        buf.push(">");
                        (v, DIM)
                    }
                };
                let text = si(&mut buf, v, part.unit);
                let _ = Text::with_text_style(
                    text,
                    Point::new(x + 70, y),
                    MonoTextStyle::new(value_font, color),
                    right,
                )
                .draw(s);
                buf.clear();
            }
        }
    }

    // how well the model matches the measurement, and the self-resonance if there's one
    if let Some(f) = fit {
        buf.push("PAKLAIDA ");
        buf.fixed(f.err * 100.0, 1);
        buf.push("%");
        let _ = Text::with_text_style(
            buf.as_str(),
            Point::new(x + 37, 76),
            MonoTextStyle::new(&lt::FONT_4X6, DIM),
            center,
        )
        .draw(s);
        buf.clear();
        if let Some(srf) = f.srf() {
            buf.push("SRF ");
            let text = si(&mut buf, srf, "Hz");
            let _ = Text::with_text_style(
                text,
                Point::new(x + 37, 82),
                MonoTextStyle::new(&FONT_4X6, MAIN),
                center,
            )
            .draw(s);
            buf.clear();
        }
    }

    let _ = Rectangle::new(Point::new(x + 6, 89), Size::new(62, 1))
        .into_styled(PrimitiveStyle::with_fill(BORDER))
        .draw(s);

    // values at the cursor: label on the left, value right-aligned
    let rows: [(&str, Rgb565); 3] = [("|Z|", CURVE), ("θ", PHASE), ("f", TEXT)];
    for (i, (label, color)) in rows.into_iter().enumerate() {
        let y = 92 + i as i32 * 11;
        let _ = Text::with_text_style(
            label,
            Point::new(x + 6, y),
            MonoTextStyle::new(&FONT_6X10, DIM),
            top,
        )
        .draw(s);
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
        let _ = Text::with_text_style(
            value,
            Point::new(x + 70, y),
            MonoTextStyle::new(&FONT_6X10, c),
            right,
        )
        .draw(s);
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
    let decimals = if libm::fabsf(x) >= 99.995 {
        1
    } else if libm::fabsf(x) >= 9.9995 {
        2
    } else {
        3
    };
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
        Self {
            bytes: [0; 24],
            len: 0,
        }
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

/// One screen of the calibration.
pub struct CalScreen<'a> {
    /// step n of m
    pub step: (u32, u32),
    /// the instruction, big (Lithuanian font)
    pub big: &'a str,
    /// a value under it, e.g. "10 kΩ" (Greek font: it has Ω)
    pub value: Option<&'a str>,
    /// a small line under it (Lithuanian font)
    pub sub: Option<&'a str>,
    /// 0..1, or no bar
    pub progress: Option<f32>,
    /// (text, is it an error)
    pub message: Option<(&'a str, bool)>,
    /// a measured value to show with an error: (value, unit)
    pub found: Option<(f32, &'a str)>,
    /// which button does what
    pub hint: &'a str,
}

const BAR: Rectangle = Rectangle::new(Point::new(30, 84), Size::new(180, 8));

pub async fn draw_cal(display: &mut Display, screen: &CalScreen<'_>) {
    display.frame(|s| cal_screen(s, screen)).await;
}

/// Only the progress bar's rows.
pub async fn draw_cal_progress(display: &mut Display, screen: &CalScreen<'_>) {
    let y = BAR.top_left.y;
    display
        .frame_rows(y, y + BAR.size.height as i32, |s| cal_screen(s, screen))
        .await;
}

fn cal_screen(s: &mut Strip, screen: &CalScreen<'_>) {
    let _ = s.clear(BG);
    top_bar(s, Status::Calibrating);
    card(
        s,
        Rectangle::new(Point::new(2, 16), Size::new(W as u32 - 4, H as u32 - 18)),
    );

    let center = TextStyleBuilder::new()
        .alignment(Alignment::Center)
        .baseline(Baseline::Top)
        .build();
    let mid = W / 2;
    let mut buf = Buf::new();
    buf.push("ŽINGSNIS ");
    buf.fixed(screen.step.0 as f32, 0);
    buf.push("/");
    buf.fixed(screen.step.1 as f32, 0);
    let _ = Text::with_text_style(
        buf.as_str(),
        Point::new(mid, 20),
        MonoTextStyle::new(&lt::FONT_6X10, DIM),
        center,
    )
    .draw(s);
    buf.clear();

    let _ = Text::with_text_style(
        screen.big,
        Point::new(mid, 36),
        MonoTextStyle::new(&lt::FONT_10X20, Rgb565::WHITE),
        center,
    )
    .draw(s);
    if let Some(value) = screen.value {
        let _ = Text::with_text_style(
            value,
            Point::new(mid, 60),
            MonoTextStyle::new(&FONT_7X13_BOLD, MAIN),
            center,
        )
        .draw(s);
    }
    if let Some(sub) = screen.sub {
        let _ = Text::with_text_style(
            sub,
            Point::new(mid, 62),
            MonoTextStyle::new(&lt::FONT_6X10, DIM),
            center,
        )
        .draw(s);
    }

    if let Some(p) = screen.progress {
        let _ = BAR
            .into_styled(PrimitiveStyle::with_stroke(BORDER, 1))
            .draw(s);
        let w = ((BAR.size.width - 2) as f32 * p.clamp(0.0, 1.0)) as u32;
        let _ = Rectangle::new(
            BAR.top_left + Point::new(1, 1),
            Size::new(w, BAR.size.height - 2),
        )
        .into_styled(PrimitiveStyle::with_fill(CURVE))
        .draw(s);
    }

    if let Some((text, error)) = screen.message {
        let color = if error { BAD } else { GOOD };
        let _ = Text::with_text_style(
            text,
            Point::new(mid, 96),
            MonoTextStyle::new(&lt::FONT_6X10, color),
            center,
        )
        .draw(s);
    }
    if let Some((v, unit)) = screen.found {
        buf.push("rasta ");
        let text = si(&mut buf, v, unit);
        let _ = Text::with_text_style(
            text,
            Point::new(mid, 107),
            MonoTextStyle::new(&FONT_6X10, BAD),
            center,
        )
        .draw(s);
        buf.clear();
    }

    let _ = Text::with_text_style(
        screen.hint,
        Point::new(mid, 120),
        MonoTextStyle::new(&lt::FONT_6X10, TEXT),
        center,
    )
    .draw(s);
}
