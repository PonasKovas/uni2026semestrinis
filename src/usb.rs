//! USB CDC (virtual COM port). The device enumerates; the PC interface goes on top of it.

use defmt::info;
use embassy_stm32::{
    Peri,
    peripherals::{PA11, PA12, USB},
    usb::Driver,
};
use embassy_usb::{
    Builder, Handler,
    class::cdc_acm::{CdcAcmClass, State},
};
use static_cell::{ConstStaticCell, StaticCell};

use crate::Irqs;

struct LogHandler;

impl Handler for LogHandler {
    fn configured(&mut self, configured: bool) {
        if configured {
            info!("[usb] connected to a PC");
        }
    }
}

#[embassy_executor::task]
pub async fn usb_task(usb: Peri<'static, USB>, dp: Peri<'static, PA12>, dm: Peri<'static, PA11>) {
    let driver = Driver::new(usb, Irqs, dp, dm);

    let mut config = embassy_usb::Config::new(0xc0de, 0xcafe);
    config.manufacturer = Some("semestrinis");
    config.product = Some("Impedanso analizatorius");
    config.serial_number = Some("0001");
    config.max_power = 100;
    config.max_packet_size_0 = 64;

    // the builder ties every buffer to the driver lifetime, so they all have to be static
    static CONFIG_DESCRIPTOR: ConstStaticCell<[u8; 256]> = ConstStaticCell::new([0; 256]);
    static BOS_DESCRIPTOR: ConstStaticCell<[u8; 256]> = ConstStaticCell::new([0; 256]);
    static CONTROL_BUF: ConstStaticCell<[u8; 64]> = ConstStaticCell::new([0; 64]);
    static STATE: StaticCell<State> = StaticCell::new();
    static HANDLER: StaticCell<LogHandler> = StaticCell::new();

    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESCRIPTOR.take(),
        BOS_DESCRIPTOR.take(),
        &mut [],
        CONTROL_BUF.take(),
    );
    builder.handler(HANDLER.init(LogHandler));
    let _class = CdcAcmClass::new(&mut builder, STATE.init(State::new()), 64);
    builder.build().run().await;
}
