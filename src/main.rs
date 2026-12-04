//! Impedance analyzer firmware (STM32G431RB).
//!
//! Boot: title and credits on the LCD, then the main screen.
//! BUT0: frequency sweep. BUT1 / BUT2: cursor right / left (hold for fast).
//! BUT1 + BUT2 held for 2 s: calibration (open, 10 kohm, 100 ohm, short), saved in flash.
//! BUT0 + BUT1 held for 2 s: switch to the secret game and back.

#![no_std]
#![no_main]

use defmt::{info, unwrap, warn};
use embassy_executor::Spawner;
use embassy_stm32::{
    Config, bind_interrupts,
    flash::Flash,
    gpio::{Input, Level, Output, Pull, Speed},
    pac::{
        self,
        vrefbuf::vals::{Hiz, Vrs},
    },
    peripherals::USB,
    rcc::{Hse, HseMode, Hsi48Config, Pll, PllMul, PllPreDiv, PllRDiv, PllSource, Sysclk, mux},
    spi::{self, Spi},
    time::mhz,
    vrefbuf::VoltageReferenceBuffer,
};
use core::sync::atomic::Ordering;

use embassy_time::{Duration, Instant};

use {defmt_rtt as _, panic_probe as _};

mod buttons;
mod cal;
mod fit;
mod game;
mod generator;
mod gfx;
mod intro;
mod leds;
mod measure;
mod st7789;
mod ui;
mod usb;

use buttons::{EVENTS, Event};
use generator::Generator;
use gfx::Display;
use measure::{Analyzer, F_MAX, F_MIN, Fx, POINTS, Point, SHUNTS, Sampler};
use ui::Status;
use st7789::St7789;

bind_interrupts!(pub struct Irqs {
    USB_LP => embassy_stm32::usb::InterruptHandler<USB>;
});

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let mut config = Config::default();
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
    config.rcc.hsi48 = Some(Hsi48Config { sync_from_usb: true });
    config.rcc.mux.clk48sel = mux::Clk48sel::HSI48;
    config.rcc.mux.adc12sel = mux::Adcsel::SYS;
    let p = embassy_stm32::init(config);

    // VREF+ = 2.5 V feeds the ADC, the DAC and the analog mid-point, so it comes first
    let _vrefbuf = VoltageReferenceBuffer::new(p.VREFBUF, Vrs::VREF1, Hiz::CONNECTED);
    // the driver doesn't wait for ready itself
    let start = Instant::now();
    while !pac::VREFBUF.csr().read().vrr() {
        if start.elapsed() > Duration::from_millis(100) {
            warn!("VREFBUF not ready");
            break;
        }
    }

    leds::init(
        Output::new(p.PA8, Level::Low, Speed::Low),
        Output::new(p.PB15, Level::Low, Speed::Low),
    );
    unwrap!(spawner.spawn(leds::heartbeat_task()));
    unwrap!(spawner.spawn(buttons::buttons_task([
        Input::new(p.PB10, Pull::Up),
        Input::new(p.PB11, Pull::Up),
        Input::new(p.PB12, Pull::Up),
    ])));
    unwrap!(spawner.spawn(usb::usb_task(p.USB, p.PA12, p.PA11)));

    let mut analyzer = Analyzer::new(
        Generator::new(p.DAC3, p.DMA1_CH1, p.TIM6, p.OPAMP1, p.PA2),
        Sampler::new(p.ADC1, p.ADC2, p.DMA1_CH2, p.TIM7),
        // shunt relays, one at a time
        [
            Output::new(p.PC6, Level::Low, Speed::Low),
            Output::new(p.PC7, Level::Low, Speed::Low),
            Output::new(p.PC8, Level::Low, Speed::Low),
            Output::new(p.PC9, Level::Low, Speed::Low),
        ],
    );

    // calibration: the stored one, and the flash and RAM to make a new one
    let mut flash = Flash::new_blocking(p.FLASH);
    let cal_scratch = cal::SCRATCH.take();
    set_calibration(&mut analyzer, cal::load());

    let mut spi_config = spi::Config::default();
    // 170 MHz / 4 = 42.5 MHz. If the picture ever shows junk, try 21 MHz (mhz(22)).
    spi_config.frequency = mhz(43);
    spi_config.mode = spi::MODE_0;
    let mut lcd = St7789::new(
        Spi::new_blocking_txonly(p.SPI3, p.PC10, p.PC12, spi_config),
        Output::new(p.PC11, Level::High, Speed::VeryHigh),
        Output::new(p.PD2, Level::High, Speed::VeryHigh),
        Output::new(p.PB5, Level::High, Speed::Low),
    );
    // backlight is active low
    let mut backlight = Output::new(p.PB7, Level::High, Speed::Low);
    lcd.init().await;
    analyzer.idle().await;
    let mut display = Display::new(lcd);
    display
        .frame(|s| {
            let _ = embedded_graphics::draw_target::DrawTarget::clear(s, gfx::rgb(0, 0, 0));
        })
        .await;
    backlight.set_low();

    intro::play(&mut display).await;
    ui::draw_main(&mut display, Status::Ready, &[], None, None).await;

    // the last sweep, `measured` points of it, and the cursor on it
    let mut points = [Point::default(); POINTS];
    let mut measured = 0;
    let mut cursor = POINTS / 2;
    let mut fitted: Option<fit::Fit> = None;
    loop {
        match EVENTS.receive().await {
            Event::Toggle => {
                info!("[game] hello");
                game::run(&mut display, &mut analyzer.relays).await;
                analyzer.idle().await;
                info!("[game] bye");
                buttons::CURSOR.store(0, Ordering::Relaxed);
                let shown = (measured > 0).then_some(cursor);
                ui::draw_main(&mut display, Status::Ready, &points[..measured], shown, fitted.as_ref()).await;
            }
            Event::B0Click => {
                measured = sweep(&mut analyzer, &mut display, &mut points).await;
                ui::draw_status(&mut display, Status::Computing).await;
                let t0 = Instant::now();
                fitted = fit::fit(&points[..measured]);
                info!("[fit] took {} ms", t0.elapsed().as_millis());
                log_fit(fitted.as_ref());
                ui::draw_main(&mut display, Status::Ready, &points[..measured], Some(cursor), fitted.as_ref()).await;
            }
            Event::Cursor => {
                // all the steps since the last redraw at once, wrapping around the ends
                let steps = buttons::CURSOR.swap(0, Ordering::Relaxed);
                if measured == POINTS && steps != 0 {
                    cursor = (cursor as i32 + steps).rem_euclid(POINTS as i32) as usize;
                    ui::draw_main(&mut display, Status::Ready, &points[..measured], Some(cursor), fitted.as_ref()).await;
                }
            }
            Event::Calibrate => {
                if let Some(new) = cal::run(&mut analyzer, &mut display, &mut flash, cal_scratch).await {
                    set_calibration(&mut analyzer, Some(new));
                    // the last sweep was corrected with the old calibration (or none)
                    measured = 0;
                    fitted = None;
                }
                analyzer.idle().await;
                let shown = (measured > 0).then_some(cursor);
                ui::draw_main(&mut display, Status::Ready, &points[..measured], shown, fitted.as_ref()).await;
            }
            Event::B0Down | Event::B2Down => {}
        }
    }
}

fn set_calibration(analyzer: &mut Analyzer, cal: Option<&'static cal::Calibration>) {
    analyzer.set_calibration(cal);
    ui::CALIBRATED.store(cal.is_some(), Ordering::Relaxed);
    if cal.is_some() {
        info!("[cal] using the stored calibration");
    } else {
        info!("[cal] no calibration stored (hold BUT1 + BUT2 for 2 s)");
    }
}

/// One sweep (corrected if calibrated), drawn and logged point by point, red LED on meanwhile.
/// Returns how many points it got.
async fn sweep(analyzer: &mut Analyzer, display: &mut Display, points: &mut [Point; POINTS]) -> usize {
    info!("[sweep] start, {} points {} Hz .. {} Hz", POINTS, Fx(F_MIN, 0), Fx(F_MAX, 0));
    let start = Instant::now();
    leds::red(true);
    ui::draw_main(display, Status::Measuring(0), &[], None, None).await;
    for i in 0..POINTS {
        let p = analyzer.sweep_point(i).await;
        info!(
            "[sweep] {} Hz  |Z| {} ohm  phase {} deg  shunt {} ohm  B/A {}",
            Fx(p.f, 1),
            Fx(p.z.abs(), 2),
            Fx(p.z.arg().to_degrees(), 2),
            Fx(SHUNTS[p.shunt], 0),
            Fx(p.ratio, 3)
        );
        points[i] = p;
        let status = Status::Measuring(((i + 1) * 100 / POINTS) as u32);
        ui::draw_new_point(display, status, &points[..=i]).await;
        ui::draw_status(display, status).await;
    }
    analyzer.idle().await;
    leds::red(false);
    info!("[sweep] done in {} s", Fx(start.elapsed().as_millis() as f32 / 1000.0, 1));
    // presses during the sweep don't count
    while EVENTS.try_receive().is_ok() {}
    buttons::CURSOR.store(0, Ordering::Relaxed);
    POINTS
}

fn log_fit(fit: Option<&fit::Fit>) {
    let Some(f) = fit else {
        info!("[fit] nothing to fit (open?)");
        return;
    };
    info!("[fit] {}, error {} %", f.kind, Fx(f.err * 100.0, 2));
    for part in f.parts.iter().flatten() {
        match part.value {
            fit::Value::Measured(v) => info!("[fit]   {} = {} {}", part.label, v, part.unit),
            fit::Value::Below(v) => info!("[fit]   {} < {} {} (not resolved)", part.label, v, part.unit),
            fit::Value::Above(v) => info!("[fit]   {} > {} {} (not resolved)", part.label, v, part.unit),
        }
    }
}
