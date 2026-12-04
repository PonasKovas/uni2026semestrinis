//! Drawing with embedded-graphics without a full framebuffer (240 x 135 x 2 B = 65 KB, the
//! chip has 32 KB). A frame is drawn strip by strip into a small buffer: the whole scene is drawn
//! for each strip, only the strip's rows land in the buffer, and the strip goes out over SPI.
//! Each strip is complete when it's sent, so nothing flickers.

use core::convert::Infallible;

use embedded_graphics::{pixelcolor::Rgb565, prelude::*, primitives::Rectangle};
use static_cell::ConstStaticCell;

use crate::st7789::{self, St7789};

pub const W: i32 = st7789::W as i32;
pub const H: i32 = st7789::H as i32;
const STRIP_H: i32 = 15;

static BUF: ConstStaticCell<[u16; (W * STRIP_H) as usize]> =
    ConstStaticCell::new([0; (W * STRIP_H) as usize]);

pub struct Display {
    lcd: St7789,
    buf: &'static mut [u16; (W * STRIP_H) as usize],
}

impl Display {
    pub fn new(lcd: St7789) -> Self {
        Self { lcd, buf: BUF.take() }
    }

    /// Draws one frame. `draw` runs once per strip and must draw the same scene every time.
    /// Yields after every strip (~2 ms), so other things (the relay rhythm) stay on time.
    pub async fn frame(&mut self, draw: impl FnMut(&mut Strip)) {
        self.frame_rows(0, H, draw).await;
    }

    /// Like [`frame`](Self::frame), but only redraws rows `y_from..y_to`, e.g. a status line.
    pub async fn frame_rows(&mut self, y_from: i32, y_to: i32, mut draw: impl FnMut(&mut Strip)) {
        let mut y0 = y_from;
        while y0 < y_to {
            let h = STRIP_H.min(y_to - y0);
            draw(&mut Strip {
                buf: &mut self.buf[..],
                y0,
                h,
            });
            let n = (W * h) as usize;
            // pixels are already stored big-endian, as the panel wants them
            let bytes = unsafe { core::slice::from_raw_parts(self.buf.as_ptr() as *const u8, n * 2) };
            self.lcd.write_area(0, y0 as u16, W as u16, h as u16, bytes);
            y0 += h;
            embassy_futures::yield_now().await;
        }
    }
}

/// Draw target for one strip of the screen. Coordinates are whole-screen ones.
pub struct Strip<'a> {
    buf: &'a mut [u16],
    y0: i32,
    h: i32,
}

impl Strip<'_> {
    /// Screen rows this strip covers, to skip work on the rest.
    pub fn rows(&self) -> core::ops::Range<i32> {
        self.y0..self.y0 + self.h
    }
}

impl OriginDimensions for Strip<'_> {
    fn size(&self) -> Size {
        Size::new(W as u32, H as u32)
    }
}

impl DrawTarget for Strip<'_> {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(&mut self, pixels: I) -> Result<(), Infallible> {
        for Pixel(p, c) in pixels {
            let y = p.y - self.y0;
            if (0..W).contains(&p.x) && (0..self.h).contains(&y) {
                self.buf[(y * W + p.x) as usize] = c.into_storage().to_be();
            }
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Rgb565) -> Result<(), Infallible> {
        let x0 = area.top_left.x.max(0);
        let x1 = (area.top_left.x + area.size.width as i32).min(W);
        let y0 = area.top_left.y.max(self.y0);
        let y1 = (area.top_left.y + area.size.height as i32).min(self.y0 + self.h);
        if x0 >= x1 || y0 >= y1 {
            return Ok(());
        }
        let c = color.into_storage().to_be();
        for y in y0..y1 {
            let row = ((y - self.y0) * W) as usize;
            self.buf[row + x0 as usize..row + x1 as usize].fill(c);
        }
        Ok(())
    }
}

/// Draws everything `scale` times bigger, with (0, 0) at `origin`. For big chunky text.
pub struct Scaled<'a, T> {
    pub target: &'a mut T,
    pub origin: Point,
    pub scale: i32,
}

impl<T: DrawTarget<Color = Rgb565>> OriginDimensions for Scaled<'_, T> {
    fn size(&self) -> Size {
        Size::new(W as u32, H as u32)
    }
}

impl<T: DrawTarget<Color = Rgb565>> DrawTarget for Scaled<'_, T> {
    type Color = Rgb565;
    type Error = T::Error;

    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(&mut self, pixels: I) -> Result<(), T::Error> {
        let s = self.scale;
        for Pixel(p, c) in pixels {
            let at = self.origin + p * s;
            self.target.fill_solid(&Rectangle::new(at, Size::new(s as u32, s as u32)), c)?;
        }
        Ok(())
    }
}

pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb565 {
    Rgb565::new(r >> 3, g >> 2, b >> 3)
}

/// Fully saturated color around the color wheel, `h` in degrees (any value).
pub fn hue(h: f32) -> Rgb565 {
    hsv(h, 1.0, 1.0)
}

pub fn hsv(h: f32, s: f32, v: f32) -> Rgb565 {
    let h = libm::fmodf(libm::fmodf(h, 360.0) + 360.0, 360.0) / 60.0;
    let i = h as i32;
    let f = h - i as f32;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

/// Cheap repeatable "random" number for sparkles and stars.
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// Draws `item` only if it reaches into this strip, so the other strips skip it for free.
pub fn put<T>(s: &mut Strip, item: T)
where
    T: Drawable<Color = Rgb565> + Dimensions,
{
    let bb = item.bounding_box();
    let rows = s.rows();
    if bb.top_left.y < rows.end && bb.top_left.y + bb.size.height as i32 > rows.start {
        let _ = item.draw(s);
    }
}

/// Vertical gradient over rows `y0..y1`, full width.
pub fn vgradient(s: &mut Strip, y0: i32, y1: i32, top: (u8, u8, u8), bottom: (u8, u8, u8)) {
    let rows = s.rows();
    for y in rows.start.max(y0)..rows.end.min(y1) {
        let k = (y - y0) as f32 / (y1 - y0 - 1).max(1) as f32;
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k) as u8;
        let c = rgb(mix(top.0, bottom.0), mix(top.1, bottom.1), mix(top.2, bottom.2));
        let _ = s.fill_solid(&Rectangle::new(Point::new(0, y), Size::new(W as u32, 1)), c);
    }
}
