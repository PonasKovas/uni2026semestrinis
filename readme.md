Chip: **STM32G431RBT3**. Pins and peripheral setup: [firmware_pinmap.md](firmware_pinmap.md)

## Flash (SWD, probe-rs)

```
cargo run --release
```

## Use

- At boot: title and credits on the LCD, then the main screen.
- BUT0: frequency sweep, 128 points 10 Hz .. 2 MHz, logged over defmt (uncalibrated for now).
- BUT1 / BUT2: cursor right / left over the curve, hold for fast. Values at the cursor on the right.
- After each sweep: resistor / capacitor / inductor, its value and parasitics (unresolved ones as bounds), the fit dashed over the curve.
- Yellow LED blinks at 2 Hz.

## Code

| File | What |
|---|---|
| `main.rs` | clocks, VREFBUF, peripherals, the main loop |
| `generator.rs` | sine of any frequency: DAC3 → OPAMP1 → PA2, TIM6 + DMA |
| `measure.rs` | ADC1+ADC2 dual sampling, DFT, Z, auto-ranging, sweep |
| `fit.rs` | which kind of part, and its real equivalent circuit with parasitics |
| `st7789.rs`, `gfx.rs` | LCD driver, strip renderer for embedded-graphics |
| `ui.rs` | main screen |
| `intro.rs` | boot title and credits |
| `buttons.rs`, `leds.rs` | button events, LEDs |
| `usb.rs` | USB CDC device |
