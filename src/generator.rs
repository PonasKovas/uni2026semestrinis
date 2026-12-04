//! Signal generator: sine from DAC3_CH1 (internal only) -> OPAMP1 follower -> PA2 (DAC_OUT).
//! TIM6 TRGO paces the DAC, DMA1 channel 1 feeds it from a sine table in circular mode.
//!
//! The DMA is driven through registers: DAC3 sits on AHB, which only takes 32-bit writes, and
//! embassy's `DacChannel::write` does 16-bit ones there (bus error). It also makes changing the
//! frequency simple: stop, refill the table, new timer divider, start.

use core::f32::consts::PI;

use embassy_stm32::{
    Peri,
    dac::{self, Ch1, ChannelTrigger, DacChannel},
    mode::Blocking,
    opamp::{OpAmp, OpAmpOutput, OpAmpSpeed},
    pac::{
        self,
        bdma::vals::{Dir, Pl, Size},
        timer::vals::Mms,
    },
    peripherals::{DAC3, DMA1_CH1, OPAMP1, PA2, TIM6},
    timer::low_level::Timer,
    triggers::TIM6_TRGO,
};
use static_cell::{ConstStaticCell, StaticCell};

/// longest sine table (one period)
pub const TABLE_MAX: usize = 500;
/// ±1800 codes ≈ ±1.1 V at GEN_OUT, a bit under the ±1.25 V limit
const AMPLITUDE: f32 = 1800.0;

static TABLE: ConstStaticCell<[u32; TABLE_MAX]> = ConstStaticCell::new([0; TABLE_MAX]);
static OPAMP: StaticCell<OpAmp<'static, OPAMP1>> = StaticCell::new();

pub struct Generator {
    // only kept alive: they set things up, the rest goes through registers
    _dac: DacChannel<'static, Blocking>,
    _dma: Peri<'static, DMA1_CH1>,
    _out: OpAmpOutput<'static, OPAMP1>,
    tim: Timer<'static, TIM6>,
    table: &'static mut [u32; TABLE_MAX],
    /// length of the table playing now, 0 = not started
    n: usize,
}

impl Generator {
    pub fn new(
        dac: Peri<'static, DAC3>,
        dma: Peri<'static, DMA1_CH1>,
        tim: Peri<'static, TIM6>,
        opamp: Peri<'static, OPAMP1>,
        out: Peri<'static, PA2>,
    ) -> Self {
        let opamp = OPAMP.init(OpAmp::new(opamp, OpAmpSpeed::HighSpeed));
        opamp.calibrate();
        let out = opamp.buffer_dac(out);

        // sets the internal unbuffered mode, HFSEL and turns the channel on
        let dac = DacChannel::new_internal_blocking::<_, Ch1>(dac);

        // DMA1 channel 1 is DMAMUX channel 0
        let request = dac::Dma::<DAC3, Ch1>::request(&*dma);
        pac::DMAMUX1.ccr(0).write(|w| w.set_dmareq_id(request));

        // TSEL/TEN may only change while the channel is off.
        // Not dac.disable(): with no other channel in use, that also turns off the DAC3 clock.
        let regs = pac::DAC3;
        regs.cr().modify(|w| w.set_en(0, false));
        regs.cr().modify(|w| {
            w.set_tsel(0, ChannelTrigger::<DAC3>::signal(&TIM6_TRGO));
            w.set_ten(0, true);
        });
        regs.cr().modify(|w| {
            w.set_en(0, true);
            w.set_dmaen(0, true);
        });

        let tim = Timer::new(tim);
        tim.regs_basic().cr2().modify(|w| w.set_mms(Mms::UPDATE));

        Self {
            _dac: dac,
            _dma: dma,
            _out: out,
            tim,
            table: TABLE.take(),
            n: 0,
        }
    }

    /// One period of the sine in `n` samples, a new sample every `div` clock ticks (170 MHz),
    /// so f = 170 MHz / (n * div).
    ///
    /// Phase-continuous: the new sine starts at the phase where the old one stopped, so the
    /// output has no step, only a change of slope. A step would kick the slow coupling caps
    /// (corners around 1.6 Hz) much harder and need longer to settle.
    pub fn set(&mut self, n: usize, div: u32) {
        let n = n.min(TABLE_MAX);
        let tim = self.tim.regs_basic();
        let ch = pac::DMA1.ch(0);
        // freezes the output on its current sample
        tim.cr1().modify(|w| w.set_cen(false));

        // the DMA counts down from n: the next sample it would have sent is n_old - left
        let start = if self.n > 0 {
            let left = ch.ndtr().read().ndt() as usize;
            2.0 * PI * ((self.n - left.min(self.n)) % self.n) as f32 / self.n as f32
        } else {
            0.0
        };
        ch.cr().modify(|w| w.set_en(false));
        while ch.cr().read().en() {}

        for (i, v) in self.table[..n].iter_mut().enumerate() {
            let phase = start + 2.0 * PI * i as f32 / n as f32;
            *v = (2048.0 + AMPLITUDE * libm::sinf(phase)) as u32;
        }
        self.n = n;

        ch.par().write_value(pac::DAC3.dhr12r(0).as_ptr() as u32);
        ch.mar().write_value(self.table.as_ptr() as u32);
        ch.ndtr().write(|w| w.set_ndt(n as u16));
        ch.cr().write(|w| {
            w.set_dir(Dir::FROM_MEMORY);
            w.set_circ(true);
            w.set_minc(true);
            w.set_psize(Size::BITS32);
            w.set_msize(Size::BITS32);
            w.set_pl(Pl::HIGH);
            w.set_en(true);
        });

        tim.psc().write_value(0);
        tim.arr().write(|w| w.set_arr((div - 1) as u16));
        tim.cnt().write(|w| w.set_cnt(0));
        tim.cr1().modify(|w| w.set_cen(true));
    }
}
