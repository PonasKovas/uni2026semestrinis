//! Minimal ST7789V2 driver (M5Stack A174, 1.14" IPS), used in landscape: 240 x 135.

use embassy_stm32::{gpio::Output, mode::Blocking, spi::Spi};
use embassy_time::Timer;

pub const W: u16 = 240;
pub const H: u16 = 135;

/// Set if the picture is upside down: the two landscape modes are 180° apart.
const FLIP: bool = false;
// MADCTL: row/column exchange (MV) plus one mirror. The 135 x 240 panel sits inside the
// controller's 240 x 320 memory: 40 px either side along the long edge, and 52 / 53 px along
// the short edge (52 checked in portrait). Mirroring that edge moves its offset to 53.
const MADCTL: u8 = if FLIP { 0x60 } else { 0xA0 };
const X_OFF: u16 = 40;
const Y_OFF: u16 = if FLIP { 53 } else { 52 };

pub struct St7789 {
    spi: Spi<'static, Blocking, embassy_stm32::spi::mode::Master>,
    cs: Output<'static>,
    dc: Output<'static>,
    rst: Output<'static>,
}

impl St7789 {
    pub fn new(
        spi: Spi<'static, Blocking, embassy_stm32::spi::mode::Master>,
        cs: Output<'static>,
        dc: Output<'static>,
        rst: Output<'static>,
    ) -> Self {
        Self { spi, cs, dc, rst }
    }

    pub async fn init(&mut self) {
        self.cs.set_high();
        self.rst.set_low();
        Timer::after_millis(10).await;
        self.rst.set_high();
        Timer::after_millis(120).await;

        self.cmd(0x01, &[]); // SWRESET
        Timer::after_millis(150).await;
        self.cmd(0x11, &[]); // SLPOUT
        Timer::after_millis(120).await;
        self.cmd(0x3A, &[0x55]); // COLMOD: 16-bit RGB565
        self.cmd(0x36, &[MADCTL]); // landscape
        self.cmd(0x21, &[]); // INVON (IPS panels need it)
        self.cmd(0x13, &[]); // NORON
        self.cmd(0x29, &[]); // DISPON
        Timer::after_millis(20).await;
    }

    fn cmd(&mut self, cmd: u8, data: &[u8]) {
        self.cs.set_low();
        self.dc.set_low();
        let _ = self.spi.blocking_write(&[cmd]);
        if !data.is_empty() {
            self.dc.set_high();
            let _ = self.spi.blocking_write(data);
        }
        self.cs.set_high();
    }

    fn set_window(&mut self, x: u16, y: u16, w: u16, h: u16) {
        let (x0, y0) = (x + X_OFF, y + Y_OFF);
        let (x1, y1) = (x0 + w - 1, y0 + h - 1);
        // CASET, RASET: the columns and rows the next pixels go to
        self.cmd(
            0x2A,
            &[(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8],
        );
        self.cmd(
            0x2B,
            &[(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8],
        );
    }

    /// `data` is w * h big-endian RGB565 pixels, row by row.
    pub fn write_area(&mut self, x: u16, y: u16, w: u16, h: u16, data: &[u8]) {
        if w == 0 || h == 0 {
            return;
        }
        self.set_window(x, y, w, h);
        self.cs.set_low();
        self.dc.set_low();
        let _ = self.spi.blocking_write(&[0x2Cu8]); // RAMWR
        self.dc.set_high();
        let _ = self.spi.blocking_write(data);
        self.cs.set_high();
    }
}
