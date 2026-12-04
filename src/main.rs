//! Impedance analyzer firmware (STM32G431RB).
//!
//! Boot: title and credits on the LCD, then the main screen.
//! BUT0 + BUT1 held for 2 s: switch to the secret game and back.
//! Single buttons do nothing in analyzer mode for now.

#![no_std]
#![no_main]

use defmt::{info, unwrap, warn};
use embassy_executor::Spawner;
use embassy_stm32::{
    Config, bind_interrupts,
    gpio::{Input, Level, Output, Pull, Speed},
    pac::{
        self,
        vrefbuf::vals::{Hiz, Vrs},
    },
    peripherals::{DMA1_CH1, USB},
    rcc::{Hse, HseMode, Hsi48Config, Pll, PllMul, PllPreDiv, PllRDiv, PllSource, Sysclk, mux},
    spi::{self, Spi},
    time::mhz,
    vrefbuf::VoltageReferenceBuffer,
};
use embassy_time::{Duration, Instant};

use {defmt_rtt as _, panic_probe as _};

mod buttons;
mod game;
mod generator;
mod gfx;
mod intro;
mod leds;
mod st7789;
mod ui;
mod usb;

use buttons::{EVENTS, Event};
use generator::Generator;
use gfx::Display;
use st7789::St7789;

bind_interrupts!(pub struct Irqs {
    USB_LP => embassy_stm32::usb::InterruptHandler<USB>;
    DMA1_CHANNEL1 => embassy_stm32::dma::InterruptHandler<DMA1_CH1>;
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
    unwrap!(spawner.spawn(generator::generator_task(Generator::new(
        p.DAC3, p.DMA1_CH1, p.TIM6, p.OPAMP1, p.PA2
    ))));

    // shunt relays, one at a time
    let mut relays = [
        Output::new(p.PC6, Level::Low, Speed::Low),
        Output::new(p.PC7, Level::Low, Speed::Low),
        Output::new(p.PC8, Level::Low, Speed::Low),
        Output::new(p.PC9, Level::Low, Speed::Low),
    ];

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
    let mut display = Display::new(lcd);
    display
        .frame(|s| {
            let _ = embedded_graphics::draw_target::DrawTarget::clear(s, gfx::rgb(0, 0, 0));
        })
        .await;
    backlight.set_low();

    intro::play(&mut display).await;
    ui::draw_main(&mut display).await;

    loop {
        match EVENTS.receive().await {
            Event::Toggle => {
                info!("[game] hello");
                game::run(&mut display, &mut relays).await;
                info!("[game] bye");
                ui::draw_main(&mut display).await;
            }
            Event::B0 => {}
        }
    }
}
