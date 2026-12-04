//! Board bring-up test.
//!
//! At boot every block checks itself once and logs one `ok` or `FAIL` line: clocks, VREFBUF,
//! buttons, LCD, relays, VREF+, DAC + OPAMP, generator chain. USB logs when a PC enumerates it.
//!
//! Buttons: only BUT0 + BUT2 together does something for now: play the next pig animation.
//! (The DUT test in [`Dut::test`] is kept, but not on a button at the moment.)

#![no_std]
#![no_main]

use defmt::{Format, Formatter, info, unwrap, warn};
use embassy_executor::Spawner;
use embassy_stm32::{
    Config, Peri,
    adc::{Adc, AdcChannel, AdcConfig, Instance as AdcInstance, SampleTime},
    bind_interrupts,
    gpio::{Input, Level, Output, Pull, Speed},
    pac::{
        self,
        vrefbuf::vals::{Hiz, Vrs},
    },
    peripherals::{ADC1, ADC2, DMA1_CH1, PA3, PA6, USB},
    rcc::{Hse, HseMode, Hsi48Config, Pll, PllMul, PllPreDiv, PllRDiv, PllSource, Sysclk, mux},
    spi::{self, Spi},
    time::mhz,
    vrefbuf::VoltageReferenceBuffer,
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::{Duration, Instant, Timer};

use {defmt_rtt as _, panic_probe as _};

mod generator;
mod gfx;
mod intro;
mod leds;
mod st7789;
mod ui;
mod usb;

use generator::Generator;
use gfx::Display;
use st7789::St7789;

bind_interrupts!(pub struct Irqs {
    USB_LP => embassy_stm32::usb::InterruptHandler<USB>;
    DMA1_CHANNEL1 => embassy_stm32::dma::InterruptHandler<DMA1_CH1>;
});

/// Set to false if nothing at all shows up in the logs: then the 25 MHz HSE oscillator is
/// probably dead and init hangs waiting for it. With false the board runs from HSI16 instead
/// (USB still works, it uses HSI48).
const USE_HSE: bool = true;

// The DUT test is off the buttons for now, so its parts are unused until it's wired back.
#[allow(dead_code)]
const SHUNTS: [&str; 4] = ["10 ohm", "100 ohm", "1 kohm", "10 kohm"];
#[allow(dead_code)]
const SHUNT_OHMS: [f32; 4] = [10.0, 100.0, 1_000.0, 10_000.0];
#[allow(dead_code)]
const CAL_RESISTORS: [(&str, f32); 2] = [("100 ohm", 100.0), ("10 kohm", 10_000.0)];
/// a cal resistor counts as found within this much
#[allow(dead_code)]
const CAL_TOLERANCE: f32 = 0.03;

/// Sine amplitude at GEN_OUT: ±1800 DAC codes, as RMS.
const EXPECTED_RMS: f32 = 1800.0 * 2.5 / 4096.0 / core::f32::consts::SQRT_2;

/// One message per BUT0 + BUT2 combo press.
static COMBO: Channel<CriticalSectionRawMutex, (), 2> = Channel::new();

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let mut config = Config::default();
    if USE_HSE {
        config.rcc.hse = Some(Hse {
            freq: mhz(25),
            mode: HseMode::Bypass,
        });
        // 25 MHz / 5 * 68 / 2 = 170 MHz
        config.rcc.pll = Some(Pll {
            source: PllSource::HSE,
            prediv: PllPreDiv::DIV5,
            mul: PllMul::MUL68,
            divp: None,
            divq: None,
            divr: Some(PllRDiv::DIV2),
        });
        config.rcc.sys = Sysclk::PLL1_R;
        config.rcc.boost = true;
    }
    config.rcc.hsi48 = Some(Hsi48Config {
        sync_from_usb: true,
    });
    config.rcc.mux.clk48sel = mux::Clk48sel::HSI48;
    config.rcc.mux.adc12sel = mux::Adcsel::SYS;
    let p = embassy_stm32::init(config);

    if USE_HSE {
        info!("[clocks] ok: HSE 25 MHz bypass, SYSCLK 170 MHz");
    } else {
        warn!("[clocks] running from HSI16, HSE not tested");
    }

    // ---------------------------------------------------------------- VREFBUF
    let _vrefbuf = VoltageReferenceBuffer::new(p.VREFBUF, Vrs::VREF1, Hiz::CONNECTED);
    // the driver doesn't wait for ready itself
    let start = Instant::now();
    while !pac::VREFBUF.csr().read().vrr() && start.elapsed() < Duration::from_millis(100) {}
    check(
        "vrefbuf",
        pac::VREFBUF.csr().read().vrr(),
        "2.5 V buffer ready",
    );

    // ---------------------------------------------------------------- LEDs + buttons
    let heartbeat = Output::new(p.PA8, Level::Low, Speed::Low);
    let mut status_led = Output::new(p.PB15, Level::Low, Speed::Low);

    let buttons = [
        Input::new(p.PB10, Pull::Up),
        Input::new(p.PB11, Pull::Up),
        Input::new(p.PB12, Pull::Up),
    ];
    // nothing pressed, so all must read high, with PB15 (its neighbour, was bridged) high and low
    let mut buttons_ok = true;
    for level in [Level::High, Level::Low] {
        status_led.set_level(level);
        Timer::after_millis(2).await;
        for (i, b) in buttons.iter().enumerate() {
            if b.is_low() {
                warn!(
                    "[buttons] BUT{} reads pressed (PB15 {}): stuck, or bridged to a neighbour",
                    i,
                    level == Level::High
                );
                buttons_ok = false;
            }
        }
    }
    check("buttons", buttons_ok, "all released, not following PB15");
    unwrap!(spawner.spawn(buttons_task(buttons)));
    status_led.set_low();
    leds::init(heartbeat, status_led);
    unwrap!(spawner.spawn(leds::heartbeat_task()));

    let mut relays = [
        Output::new(p.PC6, Level::Low, Speed::Low),
        Output::new(p.PC7, Level::Low, Speed::Low),
        Output::new(p.PC8, Level::Low, Speed::Low),
        Output::new(p.PC9, Level::Low, Speed::Low),
    ];

    // ---------------------------------------------------------------- USB + generator
    unwrap!(spawner.spawn(usb::usb_task(p.USB, p.PA12, p.PA11)));

    // PA2 is also ADC1_IN3: lets us see the OPAMP1 output directly, before the analog chain.
    // Reading it only puts the pin in analog mode, which the opamp output already uses.
    let mut ch_dac_out = unsafe { p.PA2.clone_unchecked() };
    let mut generator = Generator::new(p.DAC3, p.DMA1_CH1, p.TIM6, p.OPAMP1, p.PA2);

    // ---------------------------------------------------------------- LCD
    let mut spi_config = spi::Config::default();
    // 170 MHz / 4 = 42.5 MHz. If the picture ever shows junk, try 21 MHz (mhz(22)).
    spi_config.frequency = mhz(43);
    spi_config.mode = spi::MODE_0;
    let spi = Spi::new_blocking_txonly(p.SPI3, p.PC10, p.PC12, spi_config);
    let mut lcd = St7789::new(
        spi,
        Output::new(p.PC11, Level::High, Speed::VeryHigh),
        Output::new(p.PD2, Level::High, Speed::VeryHigh),
        Output::new(p.PB5, Level::High, Speed::Low),
    );
    let mut backlight = Output::new(p.PB7, Level::High, Speed::Low); // active low: off for now
    lcd.init().await;
    let mut display = Display::new(lcd);
    display
        .frame(|s| {
            let _ = embedded_graphics::draw_target::DrawTarget::clear(s, gfx::rgb(0, 0, 0));
        })
        .await;
    backlight.set_low();
    intro::play(&mut display, &mut relays).await;
    ui::draw_main(&mut display).await;
    info!("[lcd] check by eye: intro played, main screen fills the whole display with no cut-off edges");

    // ---------------------------------------------------------------- ADCs
    let mut adc1 = Adc::new(p.ADC1, AdcConfig::default());
    let adc2 = Adc::new(p.ADC2, AdcConfig::default());
    let mut vrefint = adc1.enable_vrefint();
    let mut ch_a = p.PA3;
    let ch_b = p.PA6;

    // VREFINT_CAL: raw reading at VREF+ = 3.0 V, 30 °C
    let vrefint_cal = unsafe { core::ptr::read_volatile(0x1FFF_75AA as *const u16) };
    let raw = adc1.blocking_read(&mut vrefint, SampleTime::CYCLES247_5);
    let vref = 3.0 * vrefint_cal as f32 / raw as f32;
    check_v("vref+", (vref - 2.5).abs() < 0.03, "VREF+", vref, 2.5);

    // ---------------------------------------------------------------- DAC + OPAMP, static
    let mut worst: f32 = 0.0;
    for code in [0u16, 1024, 2048, 3072, 4095] {
        generator.set(code);
        Timer::after_millis(2).await;
        let (mean, _) = measure(&mut adc1, &mut ch_dac_out);
        let err = mean - code as f32 * 2.5 / 4096.0;
        if err.abs() > worst.abs() {
            worst = err;
        }
    }
    check_v(
        "dac+opamp",
        worst.abs() < 0.02,
        "worst static error on PA2",
        worst,
        0.0,
    );

    // ---------------------------------------------------------------- generator chain
    unwrap!(spawner.spawn(generator::generator_task(generator)));
    Timer::after_millis(300).await; // AC coupling caps settle
    let (_, dac_rms) = measure(&mut adc1, &mut ch_dac_out);
    let (_, a_rms) = measure(&mut adc1, &mut ch_a);
    check_v(
        "generator",
        (dac_rms / EXPECTED_RMS - 1.0).abs() < 0.05,
        "1 kHz sine at DAC_OUT (PA2), Vrms",
        dac_rms,
        EXPECTED_RMS,
    );
    check_v(
        "channel A",
        (a_rms / EXPECTED_RMS - 1.0).abs() < 0.05,
        "sine through filter + output stage + buffer, Vrms",
        a_rms,
        EXPECTED_RMS,
    );

    info!("[ready] BUT0 + BUT2 together = next pig animation, single buttons do nothing for now");

    let mut dut = Dut {
        relays,
        adc1,
        adc2,
        ch_a,
        ch_b,
    };
    // each combo press shows the next pig animation, to pick one for BOOT_ANIM in intro/mod.rs
    let mut next = 0;
    loop {
        COMBO.receive().await;
        info!(
            "[intro] {}/{}: {} (to boot with it: BOOT_ANIM = {} in src/intro/mod.rs)",
            next + 1,
            intro::ANIMS.len(),
            intro::ANIMS[next].name,
            next
        );
        intro::preview(&mut display, &mut dut.relays, next).await;
        ui::draw_main(&mut display).await;
        next = (next + 1) % intro::ANIMS.len();
    }
}

#[allow(dead_code)]
struct Dut {
    relays: [Output<'static>; 4],
    adc1: Adc<'static, ADC1>,
    adc2: Adc<'static, ADC2>,
    ch_a: Peri<'static, PA3>,
    ch_b: Peri<'static, PA6>,
}

#[allow(dead_code)]
impl Dut {
    /// Measures on every shunt from 10 kohm down, then reports the shunt where B is closest
    /// to A / 2 (Rs closest to |Z|), which gives the best reading.
    async fn test(&mut self) {
        info!("[dut] measuring on each shunt...");
        let mut results: [Option<(f32, f32, f32)>; 4] = [None; 4]; // (A rms, B rms, |Z|)

        for i in (0..4).rev() {
            // a short on the 10 ohm shunt would ask ~55 mA peak of the output stage
            if i == 0
                && let Some((_, _, z)) = results[1]
                && z < 10.0
            {
                info!("[dut]   10 ohm shunt skipped, DUT is under 10 ohm");
                continue;
            }
            self.select_shunt(Some(i)).await;
            // relay bounce + the 100 nF / 1 Mohm coupling on channel B settling
            Timer::after_millis(500).await;
            let (a, b, diff) = measure_pair(
                &mut self.adc1,
                &mut self.adc2,
                &mut self.ch_a,
                &mut self.ch_b,
            );
            // resistor DUT, so A and B are in phase: |Z| = Rs * |A - B| / |B|
            let z = SHUNT_OHMS[i] * diff / b;
            info!(
                "[dut]   shunt {}: A {} Vrms, B {} Vrms, |Z| {} ohm",
                SHUNTS[i],
                Fx(a, 3),
                Fx(b, 4),
                Fx(z, 1)
            );
            results[i] = Some((a, b, z));
        }
        self.select_shunt(None).await;

        let Some((a, b_10k, _)) = results[3] else {
            return;
        };
        if a < 0.5 * EXPECTED_RMS {
            warn!(
                "[dut] FAIL: no generator signal on channel A ({} Vrms)",
                Fx(a, 3)
            );
            return;
        }
        if b_10k < 0.01 * a {
            info!("[dut] open: nothing connected, or above ~1 Mohm");
            return;
        }

        let (mut best, _) = results
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.map(|r| (i, r)))
            .min_by(|(_, x), (_, y)| {
                let off = |r: &(f32, f32, f32)| libm::fabsf(libm::logf(r.1 / r.0 / 0.5));
                off(x).total_cmp(&off(y))
            })
            .unwrap();
        // B close to A even there: |Z| is far below that shunt, so the lowest measured one
        // reads best (on a short B/A is ~1 everywhere and the pick above is just noise)
        if let Some((a, b, _)) = results[best]
            && b > 0.9 * a
        {
            best = unwrap!((0..4).find(|&i| results[i].is_some()));
        }
        let Some((_, _, z)) = results[best] else { return };

        if z < 1.0 {
            info!("[dut] short: |Z| {} ohm (shunt {})", Fx(z, 2), SHUNTS[best]);
            return;
        }
        match CAL_RESISTORS
            .iter()
            .find(|(_, r)| libm::fabsf(z / r - 1.0) < CAL_TOLERANCE)
        {
            Some((name, r)) => info!(
                "[dut] PASS: |Z| {} ohm on the {} shunt, matches the {} cal resistor ({}%)",
                Fx(z, 1),
                SHUNTS[best],
                name,
                Fx((z / r - 1.0) * 100.0, 2)
            ),
            None => info!(
                "[dut] |Z| {} ohm on the {} shunt (not a 100 ohm / 10 kohm cal resistor, within {}%)",
                Fx(z, 1),
                SHUNTS[best],
                Fx(CAL_TOLERANCE * 100.0, 0)
            ),
        }
    }

    /// Break before make: only one relay on at a time.
    async fn select_shunt(&mut self, shunt: Option<usize>) {
        for relay in self.relays.iter_mut() {
            relay.set_low();
        }
        Timer::after_millis(5).await;
        if let Some(i) = shunt {
            self.relays[i].set_high();
        }
    }
}

fn check(block: &str, ok: bool, what: &str) {
    if ok {
        info!("[{}] ok: {}", block, what);
    } else {
        warn!("[{}] FAIL: {}", block, what);
    }
}

fn check_v(block: &str, ok: bool, what: &str, got: f32, want: f32) {
    if ok {
        info!(
            "[{}] ok: {} = {} V (want {})",
            block,
            what,
            Fx(got, 3),
            Fx(want, 3)
        );
    } else {
        warn!(
            "[{}] FAIL: {} = {} V (want {})",
            block,
            what,
            Fx(got, 3),
            Fx(want, 3)
        );
    }
}

/// Mean and RMS (around the mean) of one channel, in volts.
fn measure<T: AdcInstance<Regs = pac::adc::Adc>>(
    adc: &mut Adc<'_, T>,
    ch: &mut impl AdcChannel<T>,
) -> (f32, f32) {
    const N: i64 = 4000;
    let (mut sum, mut sum_sq) = (0i64, 0i64);
    for _ in 0..N {
        let v = adc.blocking_read(ch, SampleTime::CYCLES12_5) as i64;
        sum += v;
        sum_sq += v * v;
    }
    let mean = sum as f64 / N as f64;
    let var = sum_sq as f64 / N as f64 - mean * mean;
    (volts(mean), volts(libm::sqrt(var)))
}

/// RMS of A, B and A - B (each around its mean), in volts.
///
/// A and B come from two reads one after the other, a few us apart. On a short (B = A) that
/// skew alone would look like a few % of A - B, so the reads go A B A B A ... and each B is
/// paired with the mean of the A before and after it: A at the same moment as B.
/// The record isn't a whole number of sine periods, but that error is the same for A and B,
/// so it cancels in the |A - B| / |B| ratio.
#[allow(dead_code)]
fn measure_pair(
    adc1: &mut Adc<'_, ADC1>,
    adc2: &mut Adc<'_, ADC2>,
    ch_a: &mut impl AdcChannel<ADC1>,
    ch_b: &mut impl AdcChannel<ADC2>,
) -> (f32, f32, f32) {
    const N: i64 = 8000;
    let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0i64, 0i64, 0i64, 0i64, 0i64);
    let mut a_prev = adc1.blocking_read(ch_a, SampleTime::CYCLES12_5) as i64;
    for _ in 0..N {
        let b = adc2.blocking_read(ch_b, SampleTime::CYCLES12_5) as i64;
        let a_next = adc1.blocking_read(ch_a, SampleTime::CYCLES12_5) as i64;
        // both doubled to stay in integers, halved again at the end
        let a = a_prev + a_next;
        let b = 2 * b;
        a_prev = a_next;
        sa += a;
        sb += b;
        saa += a * a;
        sbb += b * b;
        sab += a * b;
    }
    let n = N as f64;
    let (ma, mb) = (sa as f64 / n, sb as f64 / n);
    let var_a = saa as f64 / n - ma * ma;
    let var_b = sbb as f64 / n - mb * mb;
    let cov = sab as f64 / n - ma * mb;
    let var_diff = (var_a + var_b - 2.0 * cov).max(0.0);
    (
        volts(libm::sqrt(var_a) / 2.0),
        volts(libm::sqrt(var_b) / 2.0),
        volts(libm::sqrt(var_diff) / 2.0),
    )
}

fn volts(code: f64) -> f32 {
    (code * 2.5 / 4096.0) as f32
}

/// Float with a fixed number of decimals (defmt has no precision for floats).
struct Fx(f32, u32);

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

/// Sampling every 20 ms is the debounce. Sends once when BUT0 and BUT2 are both down,
/// and again only after one of them was let go.
#[embassy_executor::task]
async fn buttons_task(buttons: [Input<'static>; 3]) -> ! {
    let mut combo = false;
    loop {
        Timer::after_millis(20).await;
        let both = buttons[0].is_low() && buttons[2].is_low();
        if both && !combo {
            COMBO.send(()).await;
        }
        combo = both;
    }
}
