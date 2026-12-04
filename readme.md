Chip: **STM32G431RBT3**. Pins and peripheral setup: [firmware_pinmap.md](firmware_pinmap.md)

## Flash (SWD, probe-rs)

```
cargo run --release
```

## Use

- At boot: title and credits on the LCD, then the main screen.
- BUT0: frequency sweep, 128 points 10 Hz .. 2 MHz.
- BUT1 / BUT2: cursor right / left over the curve, hold for fast. Values at the cursor on the right.
- BUT1 + BUT2 held 2 s: calibration. Open (right away), then 10 kΩ, 100 Ω (0.1 %) and a short
  as short as possible. Stored in the last 4 KB of flash, used for every sweep after.
- After each sweep: resistor / capacitor / inductor, its value and parasitics (unresolved ones as bounds), the fit dashed over the curve.
- USB: shows up as a small read-only drive with the last sweep: `INFO.TXT`, `DUOMENYS.CSV` and
  `PERZIURA.HTM` (open it in any browser: plots, fitted model, hover cursor). Copy the files off to
  keep them; the drive refreshes by itself after each sweep.
- Yellow LED blinks at 2 Hz.

## Code

| File | What |
|---|---|
| `main.rs` | clocks, VREFBUF, peripherals, the main loop |
| `generator.rs` | sine of any frequency: DAC3 → OPAMP1 → PA2, TIM6 + DMA |
| `measure.rs` | ADC1+ADC2 dual sampling, DFT, Z, auto-ranging, sweep |
| `fit.rs` | which kind of part, and its real equivalent circuit with parasitics |
| `cal.rs` | open / short / load calibration, 10 kΩ bootstrapped from the 100 Ω, kept in flash |
| `st7789.rs`, `gfx.rs` | LCD driver, strip renderer for embedded-graphics |
| `ui.rs` | main screen |
| `intro.rs` | boot title and credits |
| `buttons.rs`, `leds.rs` | button events, LEDs |
| `usb.rs`, `drive.rs` | USB mass storage, and the FAT12 disk made up on the fly from the last sweep |
| `state.rs` | the last sweep and fit, shared by the screen and the drive |
