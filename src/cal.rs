//! Open / short / load calibration, kept in the last 2 flash pages (see `memory.x`).
//!
//! Per shunt and frequency, standard OSL: with the open measured as an admittance Yo (so the
//! noisy, huge open impedance at low frequencies can't hurt), the short Zs and the load
//! measured as Zl against its true value Zstd,
//!
//!     Z = K (Zm - Zs) / (1 - Zm Yo),   K = Zstd (1 - Zl Yo) / (Zl - Zs)
//!
//! Loads: the 100 ohm on the 10, 100 and 1k shunts, the 10 kohm on the 10k shunt. The 100 ohm
//! is taken as ideal (a few nH of leads are 0.06 % at 2 MHz). The 10 kohm is not: its stray
//! capacitance shows at the top. So it's first measured on the 1k shunt, calibrated with the
//! 100 ohm, and that (scaled to exactly 10.000 kohm at low frequencies) is its Zstd.
//!
//! Stored on a coarser grid ([`GRID`] of the sweep's points) and interpolated linearly in f:
//! exact for the ωL and ωC kind of parasitics.

use defmt::{info, warn};
use embassy_stm32::flash::{Blocking, Flash};
use static_cell::ConstStaticCell;

use crate::{
    buttons::{CURSOR, EVENTS, Event},
    gfx::Display,
    measure::{Analyzer, Complex, Fx, POINTS, Plan, sweep_freq},
    ui::{self, CalScreen},
};

pub const GRID: usize = 40;
/// right after the firmware: `memory.x` ends FLASH there
const OFFSET: u32 = 124 * 1024;
const SIZE: u32 = 4096;
const MAGIC: u32 = u32::from_le_bytes(*b"CAL1");
const VERSION: u32 = 1;
const R10K: f32 = 10_000.0;
const R100: f32 = 100.0;
/// averaging per calibration point, longer than in a sweep: its noise ends up in every
/// later measurement
const CAL_TIME: f32 = 0.06;

#[derive(Clone, Copy)]
#[repr(C)]
struct Coef {
    /// open, as an admittance
    yo: Complex,
    /// short
    zs: Complex,
    /// the load term; holds the raw load reading until computed
    k: Complex,
}

const ZERO: Complex = Complex::new(0.0, 0.0);
const ONE: Complex = Complex::new(1.0, 0.0);

/// Exactly how it sits in flash.
#[repr(C)]
pub struct Calibration {
    magic: u32,
    version: u32,
    coef: [[Coef; GRID]; 4],
    crc: u32,
    _pad: u32,
}

const _: () = assert!(size_of::<Calibration>() as u32 <= SIZE && size_of::<Calibration>() % 8 == 0);

/// Calibration in the making, plus the 10 kohm as seen on the 1k shunt.
pub struct Scratch {
    cal: Calibration,
    r10k: [Complex; GRID],
}

pub static SCRATCH: ConstStaticCell<Scratch> = ConstStaticCell::new(Scratch {
    cal: Calibration {
        magic: 0,
        version: 0,
        coef: [[Coef {
            yo: ZERO,
            zs: ZERO,
            k: ZERO,
        }; GRID]; 4],
        crc: 0,
        _pad: 0,
    },
    r10k: [ZERO; GRID],
});

/// The sweep point of grid point `k`, spread evenly over the sweep.
fn grid_point(k: usize) -> usize {
    (k * (POINTS - 1) + (GRID - 1) / 2) / (GRID - 1)
}

fn grid_freq(k: usize) -> f32 {
    Plan::new(sweep_freq(grid_point(k))).f
}

impl Calibration {
    /// The true impedance of a reading `zm` at sweep point `i` on `shunt`.
    pub fn correct(&self, shunt: usize, i: usize, zm: Complex) -> Complex {
        let mut k = 0;
        while k + 2 < GRID && grid_point(k + 1) < i {
            k += 1;
        }
        let (f0, f1) = (grid_freq(k), grid_freq(k + 1));
        let t = ((Plan::new(sweep_freq(i)).f - f0) / (f1 - f0)).clamp(0.0, 1.0);
        let (a, b) = (&self.coef[shunt][k], &self.coef[shunt][k + 1]);
        let lerp = |x: Complex, y: Complex| x + (y - x).scale(t);
        let (yo, zs, kk) = (lerp(a.yo, b.yo), lerp(a.zs, b.zs), lerp(a.k, b.k));
        kk * (zm - zs) / (ONE - zm * yo)
    }

    fn bytes(&self) -> &[u8] {
        // repr(C), plain numbers only
        unsafe { core::slice::from_raw_parts(self as *const Self as *const u8, size_of::<Self>()) }
    }

    /// FNV-1a over everything before the checksum.
    fn checksum(&self) -> u32 {
        let bytes = self.bytes();
        let mut h: u32 = 0x811c_9dc5;
        for &b in &bytes[..bytes.len() - 8] {
            h = (h ^ b as u32).wrapping_mul(0x0100_0193);
        }
        h
    }
}

/// The stored calibration, if there is a valid one.
pub fn load() -> Option<&'static Calibration> {
    let cal = unsafe { &*((0x0800_0000 + OFFSET) as *const Calibration) };
    (cal.magic == MAGIC && cal.version == VERSION && cal.crc == cal.checksum()).then_some(cal)
}

#[derive(Clone, Copy, PartialEq)]
enum Standard {
    Open,
    R10k,
    R100,
    Short,
}

/// In the order they're asked for: the open right away, then the parts.
const STEPS: [(Standard, &[usize]); 4] = [
    (Standard::Open, &[0, 1, 2, 3]),
    (Standard::R10k, &[2, 3]),
    (Standard::R100, &[0, 1, 2]),
    (Standard::Short, &[0, 1, 2, 3]),
];

impl Standard {
    /// (big line, value line in the Greek font, small line)
    fn ask(self) -> (&'static str, Option<&'static str>, Option<&'static str>) {
        match self {
            Standard::Open => ("ATJUNKITE VISKĄ", None, Some("atvira grandinė")),
            Standard::R10k => ("ĮSTATYKITE", Some("10 kΩ"), None),
            Standard::R100 => ("ĮSTATYKITE", Some("100 Ω"), None),
            Standard::Short => ("SUJUNKITE GNYBTUS", None, Some("trumpasis jungimas")),
        }
    }
}

/// Runs the whole calibration on the screen. Returns the new one once it's saved; `None` if
/// it was cancelled or couldn't be saved (the old one stays).
pub async fn run(
    analyzer: &mut Analyzer,
    display: &mut Display,
    flash: &mut Flash<'static, Blocking>,
    scratch: &mut Scratch,
) -> Option<&'static Calibration> {
    while EVENTS.try_receive().is_ok() {}
    info!("[cal] start");
    // the grid point closest to 1 kHz, for the sanity checks
    let k1k = (0..GRID)
        .min_by(|&a, &b| {
            libm::fabsf(grid_freq(a) - 1000.0).total_cmp(&libm::fabsf(grid_freq(b) - 1000.0))
        })
        .unwrap_or(0);

    for (n, &(standard, shunts)) in STEPS.iter().enumerate() {
        let (big, value, sub) = standard.ask();
        let mut screen = CalScreen {
            step: (n as u32 + 1, STEPS.len() as u32),
            big,
            value,
            sub,
            progress: None,
            message: None,
            found: None,
            hint: "B0: MATUOTI   B2: ATŠAUKTI",
        };
        // the open is measured right away, the rest waits for the part
        let mut wait = standard != Standard::Open;
        loop {
            if wait {
                ui::draw_cal(display, &screen).await;
                if !choose().await {
                    return cancel();
                }
            }
            wait = true;

            screen.progress = Some(0.0);
            screen.message = Some(("MATUOJAMA...", false));
            screen.found = None;
            screen.hint = "B2: ATŠAUKTI";
            ui::draw_cal(display, &screen).await;
            let total = (shunts.len() * GRID) as f32;
            for (si, &shunt) in shunts.iter().enumerate() {
                for k in 0..GRID {
                    if cancelled() {
                        return cancel();
                    }
                    let z = analyzer
                        .measure_fixed(grid_point(k), shunt, CAL_TIME)
                        .await
                        .z;
                    store(scratch, standard, shunt, k, z);
                    screen.progress = Some((si * GRID + k + 1) as f32 / total);
                    ui::draw_cal_progress(display, &screen).await;
                }
            }

            // does it look like what was asked for?
            let c = &scratch.cal.coef;
            let (ok, found) = match standard {
                Standard::Open => (c[3][k1k].yo.abs() < 1.0 / 500e3, 1.0 / c[3][k1k].yo.abs()),
                Standard::R10k => in_range(c[3][k1k].k.abs(), R10K),
                Standard::R100 => in_range(c[1][k1k].k.abs(), R100),
                Standard::Short => (c[0][k1k].zs.abs() < 3.0, c[0][k1k].zs.abs()),
            };
            if ok {
                break;
            }
            warn!(
                "[cal] step {} doesn't look right: {} ohm at 1 kHz",
                n + 1,
                Fx(found, 2)
            );
            screen.progress = None;
            screen.message = Some(("VERTĖ NETINKA", true));
            screen.found = Some((found, "Ω"));
            screen.hint = "B0: KARTOTI   B2: ATŠAUKTI";
        }
    }

    compute(scratch);
    let cal = &scratch.cal;
    let saved = flash
        .blocking_erase(OFFSET, OFFSET + SIZE)
        .and_then(|_| flash.blocking_write(OFFSET, cal.bytes()));
    let stored = load();
    let screen = |message| CalScreen {
        step: (4, 4),
        big: "KALIBRAVIMAS BAIGTAS",
        value: None,
        sub: None,
        progress: None,
        message: Some(message),
        found: None,
        hint: "B0: GRĮŽTI",
    };
    if saved.is_err() || stored.is_none() {
        warn!("[cal] saving failed");
        ui::draw_cal(display, &screen(("NEPAVYKO IŠSAUGOTI", true))).await;
    } else {
        info!("[cal] saved");
        ui::draw_cal(display, &screen(("IŠSAUGOTA", false))).await;
    }
    choose().await;
    CURSOR.store(0, core::sync::atomic::Ordering::Relaxed);
    stored
}

fn in_range(z: f32, nominal: f32) -> (bool, f32) {
    (z > nominal * 0.9 && z < nominal * 1.1, z)
}

/// Raw readings go into their slots; [`compute`] turns them into coefficients.
fn store(scratch: &mut Scratch, standard: Standard, shunt: usize, k: usize, z: Complex) {
    let c = &mut scratch.cal.coef[shunt][k];
    match standard {
        Standard::Open => c.yo = if z.abs() > 0.0 { ONE / z } else { ZERO },
        Standard::Short => c.zs = z,
        Standard::R10k if shunt == 2 => scratch.r10k[k] = z,
        Standard::R10k | Standard::R100 => c.k = z,
    }
}

fn compute(scratch: &mut Scratch) {
    let coef = &mut scratch.cal.coef;
    let load_term = |c: &Coef, zstd: Complex| zstd * (ONE - c.k * c.yo) / (c.k - c.zs);

    // the 100 ohm shunts first
    for row in coef.iter_mut().take(3) {
        for c in row.iter_mut() {
            c.k = load_term(c, Complex::new(R100, 0.0));
        }
    }

    // the 10 kohm as the calibrated 1k shunt sees it, scaled to exactly 10 kohm at low frequencies
    let r10k = &mut scratch.r10k;
    for k in 0..GRID {
        let c = &coef[2][k];
        r10k[k] = c.k * (r10k[k] - c.zs) / (ONE - r10k[k] * c.yo);
    }
    let low: (f32, f32) = (0..GRID)
        .filter(|&k| grid_freq(k) < 1000.0)
        .fold((0.0, 0.0), |(s, n), k| (s + r10k[k].re, n + 1.0));
    let scale = if low.1 > 0.0 {
        R10K / (low.0 / low.1)
    } else {
        1.0
    };
    for z in r10k.iter_mut() {
        *z = z.scale(scale);
    }
    let top = r10k[GRID - 1];
    let stray = (ONE / top).im / (2.0 * core::f32::consts::PI * grid_freq(GRID - 1));
    info!(
        "[cal] 10 kohm standard: {} ohm at low f (scaled by {}), about {} pF across it",
        Fx(low.0 / low.1.max(1.0) * scale, 1),
        Fx(scale, 5),
        Fx(stray * 1e12, 3)
    );

    for k in 0..GRID {
        let c = &mut coef[3][k];
        c.k = load_term(c, r10k[k]);
    }

    let cal = &mut scratch.cal;
    cal.magic = MAGIC;
    cal.version = VERSION;
    cal.crc = cal.checksum();
}

/// Waits for B0 (true, go on) or B2 (false, cancel).
async fn choose() -> bool {
    loop {
        match EVENTS.receive().await {
            Event::B0Click => return true,
            Event::B2Down => return false,
            _ => {}
        }
    }
}

/// B2 pressed since the last look?
fn cancelled() -> bool {
    while let Ok(ev) = EVENTS.try_receive() {
        if ev == Event::B2Down {
            return true;
        }
    }
    false
}

fn cancel() -> Option<&'static Calibration> {
    info!("[cal] cancelled");
    CURSOR.store(0, core::sync::atomic::Ordering::Relaxed);
    None
}
