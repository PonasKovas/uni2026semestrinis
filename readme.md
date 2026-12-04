Chip: **STM32G431RBT3**. Pins and peripheral setup: [firmware_pinmap.md](firmware_pinmap.md)

## Flash (SWD, probe-rs)

```
cargo run --release
```

## Use

- At boot: title and credits on the LCD, then the main screen.
- Yellow LED blinks at 2 Hz.

## Code

| File | What |
|---|---|
| `main.rs` | clocks, VREFBUF, peripherals, the main loop |
| `generator.rs` | 1 kHz sine: DAC3 → OPAMP1 → PA2, TIM6 + DMA |
| `st7789.rs`, `gfx.rs` | LCD driver, strip renderer for embedded-graphics |
| `ui.rs` | main screen |
| `intro.rs` | boot title and credits |
| `buttons.rs`, `leds.rs` | button events, LEDs |
| `usb.rs` | USB CDC device |
