//! Measurement engine.
//!
//! The DUT sits between GEN_OUT and a shunt to ground. Channel A sees the voltage across the
//! whole thing, channel B the voltage across the shunt, so Z = Rs * (A - B) / B with A and B as
//! complex amplitudes at the drive frequency.
//!
//! - The generator plays one sine period from a table of `n` samples, a sample every `dac_div`
//!   ticks of the 170 MHz clock.
//! - ADC1 (A) and ADC2 (B) run in dual simultaneous mode, so both are sampled at the same
//!   instant. TIM7 triggers them every `adc_div = dac_div * c` ticks, with `c` coprime to `n`:
//!   `n` samples then cover exactly `c` periods, each at a different phase. For `c = 1` that is
//!   plain sampling, for `c > 1` coherent undersampling (high frequencies, where the ADCs can't
//!   keep up with several samples per period).
//! - Because each record holds whole periods, a single-bin DFT gives A and B with no leakage.
//! - The shunt is picked so that |B| is close to |A| / 2 (Rs close to |Z|).

use core::{
    f32::consts::PI,
    ops::{Add, Div, Mul, Sub},
};

use defmt::{Format, Formatter, warn};
use embassy_stm32::{
    Peri,
    adc::{Adc, AdcConfig, RxDma},
    gpio::Output,
    pac::{
        self,
        adc::vals::{Adstp, Exten, SampleTime},
        adccommon::vals::{Dmacfg, Dual, Mdma},
        bdma::vals::{Dir, Pl, Size},
        timer::vals::Mms,
    },
    peripherals::{ADC1, ADC2, DMA1_CH2, TIM7},
    timer::low_level::Timer as HwTimer,
};
use embassy_time::{Duration, Instant, Timer};
use libm::{atan2f, cosf, log10f, powf, sinf, sqrtf};
use static_cell::ConstStaticCell;

use crate::{
    cal::Calibration,
    generator::{Generator, TABLE_MAX},
};

/// one per pixel column of the plot (`ui::PW` + 1)
pub const POINTS: usize = 128;
pub const F_MIN: f32 = 10.0;
pub const F_MAX: f32 = 2_000_000.0;
/// log10(F_MAX / F_MIN)
pub const DECADES: f32 = 5.30103;

pub const SHUNTS: [f32; 4] = [10.0, 100.0, 1_000.0, 10_000.0];

const CLK: f32 = 170_000_000.0;
/// DAC update at most every 17 ticks = 10 MSPS
const DAC_MIN_DIV: u32 = 17;
/// ADC pair at most every 100 ticks = 1.7 MSPS (a conversion takes 19 ADC clocks at 42.5 MHz)
const ADC_MIN_DIV: u32 = 100;
const BUF_LEN: usize = 1024;
/// one capture lasts about this long at most, captures are repeated up to `MIN_TIME`
const CAPTURE_MAX: f32 = 0.05;
const MIN_TIME: f32 = 0.02;
const MAX_CAPTURES: u32 = 16;
/// wait after a relay switch, for the contacts and the 100 nF / 1 Mohm coupling on channel B
const RELAY_SETTLE: f32 = 0.25;
/// Ranging starts on the biggest shunt: the least current, whatever the part is.
const START_SHUNT: usize = 3;

static BUF: ConstStaticCell<[u32; BUF_LEN]> = ConstStaticCell::new([0; BUF_LEN]);

/// The `i`-th of the [`POINTS`] log-spaced sweep frequencies.
pub fn sweep_freq(i: usize) -> f32 {
    F_MIN * powf(F_MAX / F_MIN, i as f32 / (POINTS - 1) as f32)
}

/// How to make and sample one frequency.
#[derive(Clone, Copy, Format)]
pub struct Plan {
    /// what we actually get, Hz
    pub f: f32,
    /// samples per sine period in the table
    n: u32,
    dac_div: u32,
    /// periods per record
    c: u32,
    adc_div: u32,
    /// records per capture
    reps: u32,
}

impl Plan {
    pub fn new(f: f32) -> Self {
        let p = CLK / f;
        // the longest table that keeps the DAC at <= 10 MSPS, then the table length near it
        // that makes n * dac_div closest to the wanted period (TIM6 is 16-bit: div <= 65536)
        // at least 5 samples a period: the staircase images (n-1, n+1 times f) alias onto the
        // measured bin, at 4f and 6f the output filter (corner ~1.9 MHz) has cut them well down
        let n_max = ((p / DAC_MIN_DIV as f32) as u32).clamp(5, TABLE_MAX as u32);
        let mut best = (n_max, (p / n_max as f32 + 0.5) as u32);
        let mut best_err = f32::MAX;
        for n in ((n_max / 2).max(5)..=n_max).rev() {
            let div = ((p / n as f32 + 0.5) as u32).max(DAC_MIN_DIV);
            if div > 65536 {
                continue;
            }
            let err = libm::fabsf((n * div) as f32 - p);
            if err < best_err {
                best_err = err;
                best = (n, div);
            }
        }
        let (n, dac_div) = best;

        let mut c = ADC_MIN_DIV.div_ceil(dac_div).max(1);
        while gcd(c, n) != 1 {
            c += 1;
        }
        let adc_div = dac_div * c;

        let record = (n * adc_div) as f32 / CLK;
        let reps = ((CAPTURE_MAX / record) as u32)
            .max(1)
            .min(BUF_LEN as u32 / n);

        Self {
            f: CLK / (n * dac_div) as f32,
            n,
            dac_div,
            c,
            adc_div,
            reps,
        }
    }

    fn samples(&self) -> usize {
        (self.n * self.reps) as usize
    }

    fn capture_secs(&self) -> f32 {
        self.samples() as f32 * self.adc_div as f32 / CLK
    }
}

/// repr(C): calibration stores these in flash as raw bytes.
#[derive(Clone, Copy, Default, PartialEq)]
#[repr(C)]
pub struct Complex {
    pub re: f32,
    pub im: f32,
}

impl Complex {
    pub const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }

    pub fn abs(self) -> f32 {
        sqrtf(self.re * self.re + self.im * self.im)
    }

    /// radians
    pub fn arg(self) -> f32 {
        atan2f(self.im, self.re)
    }

    pub fn scale(self, k: f32) -> Self {
        Self::new(self.re * k, self.im * k)
    }
}

impl Add for Complex {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::new(self.re + o.re, self.im + o.im)
    }
}

impl Sub for Complex {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self::new(self.re - o.re, self.im - o.im)
    }
}

impl Mul for Complex {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        Self::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

impl Div for Complex {
    type Output = Self;
    fn div(self, o: Self) -> Self {
        let d = o.re * o.re + o.im * o.im;
        Self::new(
            (self.re * o.re + self.im * o.im) / d,
            (self.im * o.re - self.re * o.im) / d,
        )
    }
}

/// One measured point.
#[derive(Clone, Copy, Default)]
pub struct Point {
    /// Hz
    pub f: f32,
    /// ohms, corrected if there's a calibration
    pub z: Complex,
    pub shunt: usize,
    /// amplitude at A in ADC codes, to spot a dead generator
    pub a: f32,
    /// |B| / |A|
    pub ratio: f32,
}

impl Point {
    pub const ZERO: Point = Point {
        f: 0.0,
        z: Complex::new(0.0, 0.0),
        shunt: 0,
        a: 0.0,
        ratio: 0.0,
    };
}

pub struct Analyzer {
    generator: Generator,
    sampler: Sampler,
    pub relays: [Output<'static>; 4],
    shunt: Option<usize>,
    /// (table length, divider) the generator plays now
    playing: Option<(u32, u32)>,
    /// corrects every swept point; lives in flash
    cal: Option<&'static Calibration>,
}

impl Analyzer {
    pub fn new(generator: Generator, sampler: Sampler, relays: [Output<'static>; 4]) -> Self {
        let mut a = Self {
            generator,
            sampler,
            relays,
            shunt: None,
            playing: None,
            cal: None,
        };
        a.set_freq(&Plan::new(sweep_freq(0)));
        a
    }

    /// Returns false if the generator was already there (nothing changed, nothing to settle).
    fn set_freq(&mut self, plan: &Plan) -> bool {
        if self.playing == Some((plan.n, plan.dac_div)) {
            return false;
        }
        self.generator.set(plan.n as usize, plan.dac_div);
        self.playing = Some((plan.n, plan.dac_div));
        true
    }

    /// Break before make: only one relay on at a time. `None` = all open.
    async fn select_shunt(&mut self, shunt: Option<usize>) {
        if self.shunt == shunt {
            return;
        }
        for relay in self.relays.iter_mut() {
            relay.set_low();
        }
        Timer::after_millis(5).await;
        if let Some(i) = shunt {
            self.relays[i].set_high();
        }
        self.shunt = shunt;
    }

    pub fn set_calibration(&mut self, cal: Option<&'static Calibration>) {
        self.cal = cal;
    }

    /// Measures at the frequency already set, on the shunt already selected (uncorrected).
    pub async fn measure(&mut self, plan: &Plan) -> Point {
        self.measure_for(plan, MIN_TIME).await
    }

    /// Like [`measure`](Self::measure), averaging for at least `min_time` seconds.
    async fn measure_for(&mut self, plan: &Plan, min_time: f32) -> Point {
        let shunt = self.shunt.unwrap_or(3);
        let rs = SHUNTS[shunt];
        let k = plan.c * plan.reps;
        let mut z = Complex::default();
        let (mut a_sum, mut ratio_sum) = (0.0, 0.0);
        let mut count = 0;
        let start = Instant::now();
        while count < MAX_CAPTURES * 4 && (count == 0 || secs(start.elapsed()) < min_time) {
            let samples = self.sampler.capture(plan).await;
            let (a, b) = dft(samples, k);
            // each capture starts at a different phase, so average Z, not A and B
            z = z + ((a - b) / b).scale(rs);
            a_sum += a.abs();
            ratio_sum += b.abs() / a.abs();
            count += 1;
        }
        let n = count as f32;
        Point {
            f: plan.f,
            z: z.scale(1.0 / n),
            shunt,
            a: a_sum / n * 2.0 / plan.samples() as f32,
            ratio: ratio_sum / n,
        }
    }

    /// Measures at a frequency just set, switching to a better shunt if this one is far off.
    /// `settle` = how long the frequency change needs. If no shunt is closed yet, the relay
    /// closes on [`START_SHUNT`] and both waits run at the same time.
    async fn measure_auto(&mut self, plan: &Plan, settle: f32) -> Point {
        let wait = if self.shunt.is_none() {
            self.select_shunt(Some(START_SHUNT)).await;
            settle.max(RELAY_SETTLE)
        } else {
            settle
        };
        Timer::after(dur(wait)).await;
        let mut point = self.measure(plan).await;
        for _ in 0..3 {
            // B/A between 0.15 and 0.85 is good enough, else go to the shunt closest to |Z|
            if (0.15..0.85).contains(&point.ratio) {
                break;
            }
            let best = best_shunt(point.z.abs());
            if Some(best) == self.shunt {
                break;
            }
            self.select_shunt(Some(best)).await;
            // the generator has settled by now, only the relay and one period of the signal
            Timer::after(dur(RELAY_SETTLE + (1.0 / plan.f).min(0.4))).await;
            point = self.measure(plan).await;
        }
        point
    }

    /// Point `i` of the sweep (run them 0, 1, 2 ... in order, then [`idle`](Self::idle)).
    pub async fn sweep_point(&mut self, i: usize) -> Point {
        let plan = Plan::new(sweep_freq(i));
        let settle = if self.set_freq(&plan) {
            settle_secs(i, plan.f)
        } else {
            // already there (parked for the next sweep): just in case the part was swapped
            (1.0 / plan.f).min(0.4)
        };
        let mut point = self.measure_auto(&plan, settle).await;
        if point.a < 200.0 {
            warn!("[sweep] weak signal on channel A at {} Hz", Fx(plan.f, 1));
        }
        if let Some(cal) = self.cal {
            point.z = cal.correct(point.shunt, i, point.z);
        }
        point
    }

    /// For calibration: sweep point `i` on a fixed `shunt`, uncorrected, averaged for at least
    /// `min_time` seconds.
    pub async fn measure_fixed(&mut self, i: usize, shunt: usize, min_time: f32) -> Point {
        let plan = Plan::new(sweep_freq(i));
        let settle = if self.set_freq(&plan) {
            (1.0 / plan.f).min(0.4)
        } else {
            0.0
        };
        let relay = if self.shunt == Some(shunt) {
            0.0
        } else {
            RELAY_SETTLE
        };
        self.select_shunt(Some(shunt)).await;
        Timer::after(dur(settle.max(relay))).await;
        self.measure_for(&plan, min_time).await
    }

    /// Parks in the state the next sweep starts in: generator on the first frequency, relay
    /// on [`START_SHUNT`]. Then a new sweep has nothing to wait for.
    pub async fn idle(&mut self) {
        self.set_freq(&Plan::new(sweep_freq(0)));
        // forget the relay state: the game drives the relays directly
        self.shunt = None;
        self.select_shunt(Some(START_SHUNT)).await;
    }
}

/// One period for the coupling caps after a frequency change (the generator changes frequency
/// phase-continuously, so the disturbance is small); the first point of a sweep jumps from
/// wherever the generator was, so it gets longer.
fn settle_secs(i: usize, f: f32) -> f32 {
    if i == 0 {
        0.3
    } else {
        (1.0 / f).clamp(0.002, 0.4)
    }
}

fn best_shunt(z: f32) -> usize {
    let mut best = 0;
    for (i, rs) in SHUNTS.iter().enumerate() {
        if libm::fabsf(log10f(z / rs)) < libm::fabsf(log10f(z / SHUNTS[best])) {
            best = i;
        }
    }
    best
}

/// A and B at bin `k` of the record: `k` periods in `samples.len()` samples.
fn dft(samples: &[u32], k: u32) -> (Complex, Complex) {
    let m = samples.len() as u32;
    let (mut a, mut b) = (Complex::default(), Complex::default());
    // rotate by one step per sample, re-anchored every 32 samples to keep the error down
    let step = Complex::new(
        cosf(2.0 * PI * k as f32 / m as f32),
        -sinf(2.0 * PI * k as f32 / m as f32),
    );
    let mut w = Complex::new(1.0, 0.0);
    for (i, &v) in samples.iter().enumerate() {
        if i % 32 == 0 {
            let ph = 2.0 * PI * ((k as u64 * i as u64) % m as u64) as f32 / m as f32;
            w = Complex::new(cosf(ph), -sinf(ph));
        }
        let va = (v & 0xFFF) as f32;
        let vb = ((v >> 16) & 0xFFF) as f32;
        a = a + w.scale(va);
        b = b + w.scale(vb);
        w = w * step;
    }
    (a, b)
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn secs(d: Duration) -> f32 {
    d.as_micros() as f32 / 1e6
}

fn dur(s: f32) -> Duration {
    Duration::from_micros((s * 1e6) as u64)
}

/// ADC1 (channel A, PA3 = IN4) and ADC2 (channel B, PA6 = IN3) in dual regular simultaneous
/// mode, triggered by TIM7, read through the common data register by DMA1 channel 2.
pub struct Sampler {
    _adc1: Adc<'static, ADC1>,
    _adc2: Adc<'static, ADC2>,
    _dma: Peri<'static, DMA1_CH2>,
    tim: HwTimer<'static, TIM7>,
    buf: &'static mut [u32; BUF_LEN],
}

impl Sampler {
    pub fn new(
        adc1: Peri<'static, ADC1>,
        adc2: Peri<'static, ADC2>,
        dma: Peri<'static, DMA1_CH2>,
        tim: Peri<'static, TIM7>,
    ) -> Self {
        // powers up, calibrates and enables each ADC
        let adc1 = Adc::new(adc1, AdcConfig::default());
        let adc2 = Adc::new(adc2, AdcConfig::default());

        // dual mode can only be set with both ADCs off
        for adc in [pac::ADC1, pac::ADC2] {
            adc.cr().modify(|w| w.set_addis(true));
            while adc.cr().read().aden() {}
        }
        pac::ADC12_COMMON.ccr().modify(|w| {
            w.set_dual(Dual::DUAL_R);
            w.set_mdma(Mdma::ENABLED12B10B);
            w.set_dmacfg(Dmacfg::ONE_SHOT);
        });
        for (adc, ch) in [(pac::ADC1, 4), (pac::ADC2, 3)] {
            adc.isr().write(|w| w.set_adrdy(true));
            adc.cr().modify(|w| w.set_aden(true));
            while !adc.isr().read().adrdy() {}
            adc.sqr1().write(|w| {
                w.set_l(0);
                w.set_sq(0, ch);
            });
            adc.smpr()
                .modify(|w| w.set_smp(ch as usize, SampleTime::CYCLES6_5));
            adc.cfgr().modify(|w| w.set_cont(false));
        }
        // the master's trigger starts both
        pac::ADC1.cfgr().modify(|w| {
            w.set_exten(Exten::RISING_EDGE);
            w.set_extsel(30); // TIM7_TRGO
        });

        // DMA1 channel 2 is DMAMUX channel 1
        let request = RxDma::<ADC1>::request(&*dma);
        pac::DMAMUX1.ccr(1).write(|w| w.set_dmareq_id(request));

        let tim = HwTimer::new(tim);
        tim.regs_basic().cr2().modify(|w| w.set_mms(Mms::UPDATE));

        Self {
            _adc1: adc1,
            _adc2: adc2,
            _dma: dma,
            tim,
            buf: BUF.take(),
        }
    }

    /// One record of `plan.samples()` sample pairs: A in the low 16 bits, B in the high 16.
    async fn capture(&mut self, plan: &Plan) -> &[u32] {
        let n = plan.samples();
        let ch = pac::DMA1.ch(1);
        let tim = self.tim.regs_basic();

        ch.cr().modify(|w| w.set_en(false));
        pac::DMA1.ifcr().write(|w| w.set_gif(1, true));
        ch.par()
            .write_value(pac::ADC12_COMMON.cdr().as_ptr() as u32);
        ch.mar().write_value(self.buf.as_ptr() as u32);
        ch.ndtr().write(|w| w.set_ndt(n as u16));
        ch.cr().write(|w| {
            w.set_dir(Dir::FROM_PERIPHERAL);
            w.set_minc(true);
            w.set_psize(Size::BITS32);
            w.set_msize(Size::BITS32);
            w.set_pl(Pl::VERY_HIGH);
            w.set_en(true);
        });

        pac::ADC1.isr().write(|w| w.set_ovr(true));
        pac::ADC1.cr().modify(|w| w.set_adstart(true));

        tim.psc().write_value(0);
        tim.arr().write(|w| w.set_arr((plan.adc_div - 1) as u16));
        tim.cnt().write(|w| w.set_cnt(0));
        tim.cr1().modify(|w| w.set_cen(true));

        // long records: sleep through most of it, then poll
        let expected = plan.capture_secs();
        if expected > 0.002 {
            Timer::after(dur(expected * 0.95)).await;
        }
        let deadline = Instant::now() + dur(expected + 0.05);
        while ch.ndtr().read().ndt() != 0 && Instant::now() < deadline {
            embassy_futures::yield_now().await;
        }

        tim.cr1().modify(|w| w.set_cen(false));
        pac::ADC1.cr().modify(|w| w.set_adstp(Adstp::STOP));
        while pac::ADC1.cr().read().adstart() {}
        let left = ch.ndtr().read().ndt();
        ch.cr().modify(|w| w.set_en(false));
        if left != 0 {
            warn!("[adc] capture timed out, {} samples missing", left);
        }
        if pac::ADC1.isr().read().ovr() {
            warn!("[adc] overrun");
        }
        &self.buf[..n]
    }
}

/// Float with a fixed number of decimals (defmt has no precision for floats).
pub struct Fx(pub f32, pub u32);

impl Format for Fx {
    fn format(&self, f: Formatter) {
        let scale = 10i64.pow(self.1);
        let v = libm::round(self.0 as f64 * scale as f64) as i64;
        if v < 0 {
            defmt::write!(f, "-");
        }
        let v = v.unsigned_abs();
        defmt::write!(f, "{}", v / scale as u64);
        if self.1 > 0 {
            defmt::write!(f, ".");
            let frac = v % scale as u64;
            for k in (0..self.1).rev() {
                defmt::write!(f, "{}", frac / 10u64.pow(k) % 10);
            }
        }
    }
}
