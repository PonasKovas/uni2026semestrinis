# Impedance analyzer: firmware cheatsheet

MCU: **STM32G431RBT3** (LQFP64). Checked against Netlist_PCB1-V2_2026-12-04.

## Clocks

| Item | Setting |
|---|---|
| HSE | 25 MHz **active oscillator** (ECS-5032MV) into PF0-OSC_IN through 33 Ω. Use **HSE BYPASS** mode. PF1 is unused. |
| SYSCLK | 170 MHz: PLL source HSE, M=5, N=68, R=2 (VCO 340 MHz). Voltage scaling Range 1 **boost**, flash 4 wait states. |
| USB 48 MHz | HSI48 + CRS synced to USB SOF (25 MHz HSE cannot make 48 MHz from the PLL cleanly). |
| LSE | None (PC14/PC15 unused). |

## Pin map

| Pin | Port | Net | Function | Notes |
|---|---|---|---|---|
| 5 | PF0 | HSE_CLK | RCC_OSC_IN | HSE bypass |
| 7 | PG10 | MCU_NRST | NRST | to SWD header |
| 14 | PA2 | DAC_OUT | **OPAMP1_VOUT** | generator output to filter |
| 17 | PA3 | A_ADC | **ADC1_IN4** | channel A (DUT drive voltage) |
| 20 | PA6 | B_ADC | **ADC2_IN3** | channel B (shunt voltage = current) |
| 28 | VREF+ | VREF_2V5 | VREFBUF_OUT | enable VREFBUF at **2.5 V** |
| 30 | PB10 | BUT0 | GPIO in | button to GND, **needs internal pull-up** |
| 33 | PB11 | BUT1 | GPIO in | button to GND, **needs internal pull-up** |
| 34 | PB12 | BUT2 | GPIO in | button to GND, **needs internal pull-up** |
| 37 | PB15 | LED_STATUS | GPIO out | LED3 (red), active high |
| 38 | PC6 | RELAY1 | GPIO out | **10 Ω** shunt (K2), active high |
| 39 | PC7 | RELAY2 | GPIO out | **100 Ω** shunt (K3), active high |
| 40 | PC8 | RELAY3 | GPIO out | **1 kΩ** shunt (K1), active high |
| 41 | PC9 | RELAY4 | GPIO out | **10 kΩ** shunt (K4), active high |
| 42 | PA8 | LED_HEARTBEAT | GPIO out | LED2 (yellow), active high |
| 45 | PA11 | USB_D- | USB FS | device only |
| 46 | PA12 | USB_D+ | USB FS | device only |
| 49 | PA13 | MCU_SWDIO | SWD | |
| 50 | PA14 | MCU_SWCLK | SWD | |
| 52 | PC10 | LCD_SCK | **SPI3_SCK** | through 33 Ω |
| 53 | PC11 | LCD_CS | GPIO out (software CS) | active low |
| 54 | PC12 | LCD_MOSI | **SPI3_MOSI** | no MISO, write only |
| 55 | PD2 | LCD_DC | GPIO out | low = command, high = data |
| 58 | PB5 | LCD_RST | GPIO out | active low |
| 60 | PB7 | LCD_BACKLIGHT_PWM | GPIO out or PWM (TIM4_CH2 or TIM3_CH4) | LCD backlight P-MOSFET (Q1) gate, **active LOW** (10k pull-up, off at reset). For PWM dimming use inverted polarity: lower duty on the pin = brighter. |
| 61 | PB8-BOOT0 | BOOT0 | BOOT0 | 10k pull-down + pad. Keep option bytes default. |

All other GPIOs are not connected. Set them to analog mode.

LED polarity (active high) assumes the resistor side of LED2/LED3 goes to GND, which is what the netlist shows.

## Relays (shunt select)

- GPIO high turns the N-MOSFET on and closes the relay. 100k gate pull-downs, so all relays are off at reset.
- **Turn on exactly one relay at a time.** With none on, SH_BUS floats (no shunt).
- Break before make: turn the old relay off, wait about 5 ms, turn the new one on, then wait about 10 ms more for bounce before measuring. (G6K: about 3 ms operate and release.)
- Relays run from +5 V. Each coil draws about 30 mA.

| GPIO | Relay | Shunt Rs | Good for (rough) |
|---|---|---|---|
| PC6 RELAY1 | K2 | 10 Ω (0.1%) | low Z |
| PC7 RELAY2 | K3 | 100 Ω (0.1%) | |
| PC8 RELAY3 | K1 | 1 kΩ (0.1%) | |
| PC9 RELAY4 | K4 | 10 kΩ (0.1%) | high Z |

Auto-range: choose the shunt that makes |V_B| closest to |V_A| / 2 (that is, Rs close to |Z|).

## Signal chain

```
DAC3_CH1 (internal) -> OPAMP1 follower -> PA2 -> 4th-order Sallen-Key LPF (~1.9 MHz)
  -> AC coupled (10 uF / 22k) -> OPA1655 follower -> 10 ohm -> GEN_OUT (DUT pin 1, centered on 0 V)
DUT pin 2 = SH_BUS -> selected shunt Rs -> GND

GEN_OUT -> 100 nF / 1M to VCM_A -> OPA2365 follower -> 33 ohm/330 pF -> PA3 (ADC1_IN4) = A
SH_BUS  -> 100 nF / 1M to VCM_B -> OPA2365 follower -> 33 ohm/330 pF -> PA6 (ADC2_IN3) = B
```

- Gain from DAC to GEN_OUT is 1 in the passband, with the DC level removed. GEN_OUT max is about **±1.25 V peak**. Keep sine amplitude a bit under that (for example ±1.1 V, DAC codes 2048 ± 1800).
- Both ADC inputs sit at **VCM ≈ 1.25 V** (VREF/2 through a 10k/10k divider and OPA2320 followers), gain 1, not inverted.
  - ADC code = 4096 × (1.25 V + v_signal) / 2.5 V
- Channel high-pass corner is about 1.6 Hz (100 nF × 1 MΩ). After a relay change or power-up, wait about 0.5 to 1 s for the coupling caps to settle at low frequency. Frequencies under about 20 Hz will have phase error from this; calibration fixes it.
- Anti-alias pole at the ADC pin is about 14.6 MHz, so it does almost nothing. Avoid aliasing with coherent sampling (below).

## Impedance math

With complex phasors A (DUT drive voltage) and B (voltage across shunt), after subtracting VCM:

```
I = B / Rs
Z = Rs * (A - B) / B
```

Use open and short calibration per shunt and per frequency (standard 3-term or open/short correction). Use the two THT precision calibration resistors as a load check.

## Peripheral setup

### VREFBUF (do this first)
- Enable VREFBUF, VRS = 2.5 V, HIZ = 0. Wait for VRR (ready).
- VREF+ feeds the ADC, the DAC, and the VCM divider. If VREFBUF is off, the channel bias is wrong and every measurement is wrong.

### DAC3 + OPAMP1 (generator)
- DAC3 channel 1, mode "connected to on-chip peripherals", output buffer off (needed for the fast update rate). High-frequency interface mode on (HCLK above 160 MHz).
- Max update rate is about 15 MSPS. Feed it with DMA in circular mode from a sine table, triggered by a timer (for example TIM6 or TIM7 TRGO, or another timer the DAC trigger list allows).
- OPAMP1: non-inverting input = DAC3_CH1 (internal), follower mode, **high-speed mode on**, output on PA2.
- Do not set PA2 as a GPIO.

### ADC1 + ADC2 (measurement)
- **Dual regular simultaneous mode.** ADC1 = IN4 (PA3), ADC2 = IN3 (PA6). Single-ended.
- 12-bit, up to about 4 MSPS each (60 MHz ADC clock max, 2.5-cycle sample time + 12.5 cycles conversion). The 33 Ω source plus 330 pF is fine for a short sample time.
- DMA reads ADC12 common data register (32-bit: ADC1 in low half, ADC2 in high half).
- Trigger the ADC from a timer that runs from the same clock as the DAC timer. That way samples are locked to the sine wave.
- Run ADC calibration (single-ended) once at startup, before enabling the ADCs.
- Hardware oversampling is available if you want more bits at lower rates.

### Coherent sampling (recommended)
- Pick the DAC table length and timer periods so that the ADC record holds a whole number of sine cycles. Then a single-bin DFT (or Goertzel) at the drive frequency gives A and B with no leakage. Same idea for the DAC: the table should hold a whole number of cycles.

### LCD
- Part: M5Stack A174, 1.14 inch IPS, **ST7789V2**, 135 × 240 pixels. Wired to both FPC1 and FPC2 (same signals, either connector works).
- SPI3, mode 0, master, transmit only, 8-bit. ST7789 handles up to about 60 to 80 MHz, but start lower (about 20 MHz) and raise it if the picture stays clean.
- Typical init: hardware reset (RST low 10 ms, high, wait 120 ms), SWRESET, SLPOUT, COLMOD 0x55 (16-bit RGB565), MADCTL for rotation, INVON (IPS panels usually need inversion on), DISPON.
- The 135 × 240 panel sits inside the ST7789's 240 × 320 memory, so there's an address offset. Common values are column offset 52, row offset 40 in portrait (they swap when rotated). Check on the hardware.
- Backlight: PB7 **LOW = on.**
- DMA for SPI3 TX is a good idea for full-screen fills.

### USB
- USB FS device on PA11/PA12, USB-C with 5.1k CC pull-downs (sink only). CDC (virtual COM port) is the easy choice for sending results to a PC.
- 48 MHz from HSI48 with CRS on USB SOF.
- UCPD is not wired. The CC lines don't go to the MCU.

### Buttons
- BUT0 (PB10), BUT1 (PB11), BUT2 (PB12): pressed = LOW. Enable internal pull-ups. Debounce in software (about 20 ms).

### SWD header (H1)
1 NRST, 2 SWCLK, 3 GND, 4 SWDIO, 5 VTref (+3V3 through 1k).

## Power rails (no MCU control)

All rails turn on by themselves. No enable pins go to the MCU.

| Rail | Source | Feeds |
|---|---|---|
| +5V | USB VBUS through load switch (TPS22918) | relays, analog 5 V, LDOs |
| +3V3_D | AP2112K | MCU digital, LCD |
| +3V3_A | TPS7A20 | VDDA, OPA2365, OPA2320 |
| -3V8_A | LM2776 charge pump → TPS72301 | OPA1655 negative rail |

## Test points

TP13 = DAC_OUT (PA2), TP1 = LPF_OUT, TP2 = GEN_OUT, TP16 = VCM_A, TP17 = A_ADC, TP18 = VCM_B, TP19 = B_ADC.
