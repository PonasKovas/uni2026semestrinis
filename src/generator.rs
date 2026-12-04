//! Test signal: 1 kHz sine from DAC3_CH1 (internal only) -> OPAMP1 follower -> PA2 (DAC_OUT).
//! TIM6 TRGO paces the DAC, DMA feeds it from a sine table in circular mode.
//!
//! Until [`generator_task`] starts, triggering is off and [`Generator::set`] puts a value out
//! right away, for a static check of the DAC + OPAMP before the sine starts.
//!
//! DAC3 sits on AHB, which only takes 32-bit writes. embassy's `DacChannel::write` does 16-bit
//! DMA writes there (bus error), so the DMA is set up here by hand with 32-bit words.

use core::f32::consts::PI;

use defmt::info;
use embassy_stm32::{
    Peri,
    dac::{self, Ch1, ChannelTrigger, DacChannel, Value},
    dma::{self, TransferOptions},
    mode::Blocking,
    opamp::{OpAmp, OpAmpOutput, OpAmpSpeed},
    pac::{self, timer::vals::Mms},
    peripherals::{DAC3, DMA1_CH1, OPAMP1, PA2, TIM6},
    time::Hertz,
    timer::low_level::{RoundTo, Timer},
    triggers::TIM6_TRGO,
};
use static_cell::{ConstStaticCell, StaticCell};

use crate::Irqs;

const TABLE_LEN: usize = 100;
const SAMPLE_RATE: u32 = 100_000;
pub const SINE_HZ: u32 = SAMPLE_RATE / TABLE_LEN as u32;
/// ±1800 codes ≈ ±1.1 V at GEN_OUT, a bit under the ±1.25 V limit
const AMPLITUDE: f32 = 1800.0;

static TABLE: ConstStaticCell<[u32; TABLE_LEN]> = ConstStaticCell::new([0; TABLE_LEN]);
static OPAMP: StaticCell<OpAmp<'static, OPAMP1>> = StaticCell::new();

pub struct Generator {
    dac: DacChannel<'static, Blocking>,
    dma: dma::Channel<'static>,
    request: dma::Request,
    _out: OpAmpOutput<'static, OPAMP1>,
    _tim: Timer<'static, TIM6>,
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

        let request = dac::Dma::<DAC3, Ch1>::request(&*dma);
        dac::Dma::<DAC3, Ch1>::remap(&*dma);
        let dma = dma::Channel::new(dma, Irqs);

        let tim = Timer::new(tim);
        tim.set_frequency(Hertz(SAMPLE_RATE), RoundTo::Slower);
        tim.regs_basic().cr2().modify(|w| w.set_mms(Mms::UPDATE));
        tim.start();

        Self {
            dac,
            dma,
            request,
            _out: out,
            _tim: tim,
        }
    }

    /// Only works before [`generator_task`] takes over.
    pub fn set(&mut self, code: u16) {
        self.dac.set(Value::Bit12Right(code));
    }
}

#[embassy_executor::task]
pub async fn generator_task(mut generator: Generator) -> ! {
    let table = TABLE.take();
    for (i, v) in table.iter_mut().enumerate() {
        let phase = 2.0 * PI * i as f32 / TABLE_LEN as f32;
        *v = (2048.0 + AMPLITUDE * libm::sinf(phase)) as u32;
    }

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

    let mut options = TransferOptions::default();
    options.circular = true;
    options.half_transfer_ir = false;
    options.complete_transfer_ir = false;
    let transfer = unsafe {
        generator.dma.write(
            generator.request,
            table,
            regs.dhr12r(0).as_ptr() as *mut u32,
            options,
        )
    };

    info!(
        "[generator] {} Hz sine on PA2 (TP13), ±1.1 V expected at GEN_OUT (TP2)",
        SINE_HZ
    );

    // circular DMA never completes; dropping the transfer would stop it
    transfer.await;
    core::future::pending().await
}
