Chip: **STM32G431RBT3**. Pins and peripheral setup: [firmware_pinmap.md](firmware_pinmap.md)

## Flash (SWD, probe-rs)

```
cargo run --release
```

## Bring-up test

At boot each block checks itself once and logs an `ok` or `FAIL` line
(clocks, VREFBUF, buttons, VREF+, DAC + OPAMP, generator, channel A).
The LCD (intro, then main screen) is checked by eye, the relays by ear (they play along with the intro).

- BUT0 + BUT2 together: play the next pig animation (6 of them, relays click along).
  The one at boot is `BOOT_ANIM` in `src/intro/mod.rs`.
  Single buttons do nothing for now. The DUT test code (`Dut::test`) is kept but not on a button.
- Yellow LED blinks at 2 Hz. During the intro both LEDs blink to the beat.
- USB serial echo:

```
socat READLINE /dev/ttyACM0,raw,echo=0
```
