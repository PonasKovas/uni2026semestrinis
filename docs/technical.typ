// Technical notes for the impedance analyzer firmware. Build: typst compile technical.typ
#let accent = rgb("#c2185b")
#let soft = rgb("#fce4ec")
#let mute = rgb("#7a5468")

#set document(title: "Impedance analyzer: technical notes")
#set page(paper: "a4", margin: (x: 2.2cm, y: 2cm), numbering: "1")
#set text(size: 10.5pt, lang: "en")
#set par(justify: false, spacing: 1em, leading: 0.7em)
#set heading(numbering: "1.1")
#show heading.where(level: 1): it => {
  v(0.8em)
  text(fill: accent, size: 14pt, it)
  v(0.2em)
}
#show heading.where(level: 2): it => {
  v(0.5em)
  text(fill: accent.darken(20%), size: 11.5pt, it)
}
#set table(stroke: 0.5pt + mute.lighten(40%), inset: 5pt)
#show table.cell.where(y: 0): set text(weight: "bold")

#let kw(..words) = block(
  fill: soft,
  inset: (x: 8pt, y: 5pt),
  radius: 3pt,
  width: 100%,
  text(size: 9pt, fill: mute)[*Keywords:* #words.pos().join(", ")],
)
// One question and its answer, kept on one page when it fits.
#let qa(title, body) = block(breakable: false, width: 100%)[
  #heading(level: 2, title)
  #body
]
#let box-node(body) = box(stroke: 0.8pt + accent, inset: 5pt, radius: 3pt, text(size: 9pt, body))
#let arrow = text(fill: accent)[ #sym.arrow.r ]

#align(center)[
  #text(size: 20pt, fill: accent, weight: "bold")[Impedance analyzer]
  #v(-0.4em)
  #text(size: 12pt)[Technical notes: how, what and why]
  #v(0.2em)
  #text(size: 9pt, fill: mute)[STM32G431RB · 10 Hz – 2 MHz · Q&A for the team]
]

#v(0.5em)
#outline(title: [Contents], indent: auto, depth: 2)

#pagebreak()

= Overview

#qa[What does one measurement point consist of?][
#align(center)[
  #box-node[DAC3 sine table] #arrow #box-node[OPAMP1] #arrow #box-node[4th order LPF, \~1.9 MHz] #arrow
  #box-node[AC coupling + OPA1655] #arrow #box-node[GEN_OUT]
  #v(0.3em)
  #box-node[GEN_OUT] #arrow #box-node[DUT] #arrow #box-node[SH_BUS] #arrow #box-node[shunt $R_s$ (relay)] #arrow #box-node[GND]
  #v(0.3em)
  #box-node[A = GEN_OUT, B = SH_BUS] #arrow #box-node[ADC1 + ADC2, simultaneous] #arrow
  #box-node[single-bin DFT] #arrow #box-node[$Z = R_s (A-B)\/B$] #arrow #box-node[calibration]
]

The generator plays a sine at one frequency. Both channels are sampled at the same instants, and
a DFT gives the complex amplitudes $A$ and $B$ at the drive frequency.

The DUT and the shunt form a voltage divider with the same current through both. Since $R_s$ is
known, $Z$ follows directly from $A$ and $B$.

A sweep repeats this for 128 frequencies, and then the equivalent circuit is fitted.

#kw("I-V method impedance measurement", "voltage divider", "phasor", "auto-balancing bridge (for comparison)")
]

#qa[How does a sweep run, step by step?][
+ *Idle:* the generator is already parked at 10 Hz with the 10 kΩ relay closed, so nothing needs setting up when BUT0 is pressed.
+ *For each of the 128 log-spaced frequencies from 10 Hz to 2 MHz:*
  + Build the plan: table length $n$, DAC divider and ADC divider (see undersampling).
  + Retune the generator phase-continuously.
  + Wait for the signal to settle (table below).
  + Capture: TIM7 triggers ADC1 and ADC2 together, and DMA fills up to 1024 sample pairs.
  + Run the DFT at the drive bin to get $A$ and $B$, then $Z$. Repeat captures until there are at least 20 ms of data, and average $Z$.
  + Auto-range: if $|B|\/|A|$ is outside 0.15 … 0.85, switch to a better shunt and measure again (at most 3 times).
  + Apply the calibration, store the point and draw it.
+ *After the last point:* park again, fit the equivalent circuit (\~0.4 s) and refresh the USB drive.

#table(
  columns: (auto, auto, 1fr),
  [Wait], [Value], [Why],
  [first point], [0.3 s], [the generator may have jumped from anywhere],
  [frequency step], [1 period (2 ms … 0.4 s)], [the coupling capacitors settle after a small change],
  [relay switch], [0.25 s + 1 period], [contact bounce (\~3 ms), and the 100 nF / 1 MΩ input coupling has to recharge],
  [break-before-make], [5 ms], [two shunts are never connected at once],
)

A whole sweep takes about 6–9 s. Most of that is the 10–100 Hz decade, where a single period is
already 10–100 ms.

#kw("settling time", "RC time constant", "relay bounce", "break-before-make")
]

= Signal generation

#qa[Why change frequency phase-continuously?][
When the frequency changes, the new table starts at the phase where the old one stopped. The
firmware reads that phase from the DMA counter.

If the phase jumped instead, the output would contain a step. A step has a $1\/f$ spectrum, so a
lot of its energy sits at very low frequencies, near the \~1.6 Hz corners of the AC coupling.
Those capacitors would then need many time constants to settle.

With a phase-continuous switch only the slope of the signal changes. That kink has a $1\/f^2$
spectrum, so much less energy reaches the coupling capacitors. This is why waiting one period
is enough.

#kw("phase-continuous frequency switching", "spectrum of a step vs. a kink", "AC coupling transient")
]

#qa[Why at least 5 samples per period?][
The DAC holds each sample until the next one (zero-order hold). Because of that, the output
contains images at $k n f plus.minus f$, where $n$ is the number of samples per period.

With coherent undersampling (next chapter), the first images at $(n plus.minus 1) f$ fold exactly
onto the DFT bin we measure. So whatever is left of them after the filter becomes measurement
error. More samples per period push the images higher, where the filter and the sinc roll-off
suppress them more:

#table(
  columns: (auto, auto, auto, auto, auto),
  [$n$], [first image at 2 MHz], [LPF], [ZOH sinc], [total],
  [3], [4 MHz], [−26 dB], [−6 dB], [−32 dB (2.5 %)],
  [4], [6 MHz], [−40 dB], [−10 dB], [−50 dB (0.3 %)],
  [5], [8 MHz], [−50 dB], [−12 dB], [*−62 dB (0.08 %)*],
)

The DAC is limited to 10 MSPS (divider ≥ 17 at 170 MHz), so at 2 MHz $n = 5$ is also the
maximum. At lower frequencies the table is much longer, up to 500 samples.

#kw("zero-order hold", "DAC images", "sinc roll-off", "reconstruction filter", "Nyquist")
]

#qa[Why ±1.1 V amplitude?][
The DAC swings 0 … 2.5 V, so after AC coupling GEN_OUT can reach ±1.25 V. The ADC inputs are
biased at VCM = 1.25 V, so they also have ±1.25 V of room.

We use ±1800 codes around mid-scale, which gives ±1.1 V. That is as large as possible for SNR,
with some margin so nothing clips. With $R_s ≈ |Z|$ the DUT itself sees about half of it.

#kw("headroom", "ADC full scale", "mid-scale bias (VCM)", "SNR")
]

= Measurement

#qa[Why coherent sampling and a single-bin DFT?][
Each record holds an exact whole number of periods. Then all the signal falls into the DFT bin
of the drive frequency, and none of it leaks into other bins.

This means no window function is needed, and we only have to compute that one bin instead of a
full FFT. Harmonics and DC land in other bins and simply drop out.

Each capture starts at a random phase relative to the generator. That is why $Z$ is averaged
over captures and not $A$ and $B$: $Z$ is a ratio, so it doesn't depend on the starting phase.

#kw("coherent sampling", "spectral leakage", "Goertzel / single-bin DFT", "window function", "lock-in detection")
]

#qa[How and why undersampling?][
The ADC pair can be triggered at most every 100 clock ticks, which is about 1.7 MSPS. At high
frequencies that is too few samples per period.

The waveform repeats exactly, so we don't need all samples from one period. Instead the ADC
samples every $c$-th DAC step:

$ T_"ADC" = c dot T_"DAC", quad gcd(c, n) = 1 $

With $c$ and $n$ coprime, $n$ samples span exactly $c$ periods and land on all $n$ different
phases of the waveform. This is equivalent-time sampling. The drive frequency then appears in
bin $k = c dot "reps"$.

Coprime also means that only harmonics with $h ≡ ±1 space (mod n)$ alias onto that bin. Those
are exactly the DAC images from the previous section, which the filter takes care of.

#table(
  columns: (auto, auto, auto, auto, auto, auto),
  [$f$], [$n$], [DAC div], [$c$], [ADC rate], [samples],
  [10 Hz], [500], [34 000], [1], [5 kS/s], [500 (1 period)],
  [1 kHz], [500], [340], [1], [500 kS/s], [1000],
  [100 kHz], [85], [20], [6], [1.42 MS/s], [1020],
  [1 MHz], [10], [17], [7], [1.43 MS/s], [1020],
  [2 MHz], [5], [17], [6], [1.67 MS/s], [1020],
)

#kw("equivalent-time sampling", "coherent undersampling", "coprime", "aliasing", "bandpass sampling")
]

#qa[How is noise handled?][
The single-bin DFT is already a narrow-band filter, so noise outside that bin is rejected.

On top of that, captures are repeated until there are at least 20 ms of data (at most 16
captures, each up to 50 ms and 1024 samples), and $Z$ is averaged.

Calibration uses 60 ms per point. Its noise ends up in every later measurement, so it's worth
spending more time there.

#kw("averaging", "noise bandwidth", "processing gain of a DFT")
]

#qa[What limits the ADC timing?][
The ADC clock is 170 MHz / 4 = 42.5 MHz. One conversion is 6.5 cycles of sampling plus 12.5
cycles of conversion, so 19 cycles or 447 ns. That is 76 CPU ticks, and we keep the trigger
interval at 100 ticks or more for margin. 6.5 sampling cycles are enough for the 33 Ω / 330 pF
source at the pins.

ADC1 and ADC2 run in dual regular-simultaneous mode, so they sample at exactly the same
instant. DMA reads both from the common data register: A in the low half-word, B in the high.

#kw("SAR ADC", "sample time", "dual ADC mode", "DMA", "STM32 ADC common data register")
]

= Ranges and limits

#qa[What impedance range can it measure?][
#table(
  columns: (auto, 1fr),
  [Limit], [Set by],
  [low, \~0.1 Ω], [On the 10 Ω shunt $A ≈ B$, so $A - B$ is small and noisy. At high frequencies the quality of the calibration short (its inductance and contact resistance) sets the floor.],
  [high, \~1–2 MΩ], [On the 10 kΩ shunt $B\/A ≈ 10 "kΩ" \/ |Z|$. At 1 MΩ that is 1 %, about 18 ADC codes, which is fine after the DFT. At 10 MΩ it's \~1.8 codes and the phase is random. Above \~1 MΩ the stray capacitance across the terminals (\~0.3 pF) also starts to dominate at high f.],
)

Points above 1 MΩ are not drawn. Points above 2 MΩ, or with $B\/A < 0.002$, are left out of the
fit. If fewer than a quarter of the points are usable, the result is "open".

#kw("dynamic range", "quantization", "stray capacitance", "measurement uncertainty")
]

#qa[Why 10 Hz – 2 MHz?][
*10 Hz:* the signal path is AC-coupled, with corners at \~1.6 Hz at the inputs and \~0.7 Hz at
the output. Close to those corners the phase error and settling time grow. 10 Hz is a decade
above them. Going lower would make sweeps much slower for little gain, since one period at 10 Hz
is already 100 ms.

*2 MHz:* the reconstruction filter's corner is at \~1.9 MHz, and the DAC only manages 5 samples
per period there. Above that the signal drops off fast and the DAC images get closer.

#kw("AC coupling high-pass corner", "reconstruction filter", "bandwidth")
]

#qa[What limits the accuracy after calibration?][
#table(
  columns: (auto, 1fr),
  [Source], [Effect],
  [standards (0.1 %)], [absolute scale of $|Z|$],
  [short's inductance], [error of $omega L_"short"$: 2 nH is 25 mΩ at 2 MHz, so 3 % on a 0.8 Ω part],
  [noise], [mostly at the range ends: very low or very high $|Z|$],
  [interpolation], [the 40-point grid is interpolated linearly in $f$, which is exact for $omega L$ and $omega C$ terms],
)

We simulated the calibration on a PC with deliberate errors of up to 125 % on every shunt. With
ideal standards everything corrected back to 0.0000 %. With a realistic 2 nH short, resistors
stayed within 0.002 %. Only small low-impedance parts at the top end picked up the short's
inductance.

#kw("error budget", "calibration standard uncertainty", "residual error")
]

#qa[Is it safe for electrolytic capacitors?][
The DUT only sees AC: ±1.1 V at most, and about ±0.55 V when $R_s ≈ |Z|$. There is no DC, since
GEN_OUT is AC-coupled and the shunt goes to ground.

Aluminium electrolytics tolerate about 1 V in reverse, so polarity doesn't matter. Tantalum and
polymer caps only tolerate about 10 % of their rating in reverse, so small ones are borderline.

*Always discharge a capacitor before connecting it.* A charged one dumps straight into GEN_OUT
and the ADC input.

Also note that we measure without DC bias, so $C$ can differ a bit from a datasheet value that
was measured with bias.

#kw("reverse voltage", "DC bias", "capacitor discharge")
]

= Auto-ranging

#qa[How and why is the shunt chosen?][
The error is lowest when $|B| ≈ |A| \/ 2$, i.e. when $R_s ≈ |Z|$. Then both $B$ and $A - B$ are
large.

If $|B|\/|A|$ falls outside 0.15 … 0.85, the firmware switches to the shunt closest to $|Z|$ on
a log scale and measures again, at most 3 times per point. The window is wide on purpose, so the
relay doesn't chatter near a boundary.

#table(
  columns: (auto, auto, auto, auto, auto),
  [Shunt], [10 Ω], [100 Ω], [1 kΩ], [10 kΩ],
  [best for $|Z|$], [≲ 30 Ω], [30 Ω – 300 Ω], [300 Ω – 3 kΩ], [≳ 3 kΩ],
)

Every sweep starts on 10 kΩ, because that gives the least current whatever the part is. Even a
short only draws about 0.1 mA. After that, each point starts from the previous point's shunt, so
switches are rare. Switching is break-before-make with 5 ms in between.

#kw("autoranging", "shunt resistor", "hysteresis", "measurement sensitivity")
]

= Calibration

#qa[What does each standard fix?][
#table(
  columns: (auto, auto, 1fr),
  [Standard], [Measured on], [Captures],
  [open], [all 4 shunts], [stray admittance across the terminals (\~0.3 pF) and leakage],
  [short], [all 4 shunts], [series impedance in the path: traces, relay contacts, wiring],
  [100 Ω load], [10 Ω, 100 Ω, 1 kΩ], [each shunt path's gain and phase error: shunt tolerance, its stray C (\~18 pF), channel mismatch],
  [10 kΩ load], [10 kΩ (and 1 kΩ)], [the same for the 10 kΩ shunt],
)

Together these correct every shunt path at every frequency. This is open-short-load (OSL)
calibration:

$ Z = K (Z_m - Z_s) / (1 - Z_m Y_o), quad K = Z_"std" (1 - Z_l Y_o) / (Z_l - Z_s) $

Here $Z_m$ is the raw reading, $Z_s$ the short reading, $Z_l$ the load reading, and $Z_"std"$ the
load's true value.

#kw("open-short-load (OSL) calibration", "error model", "bilinear transform", "two-port error correction")
]

#qa[Why store the open as an admittance?][
At low frequencies the open's impedance is huge and is mostly noise, tens to hundreds of MΩ with
a random phase. Storing it as an impedance and dividing by it would amplify that noise.

As an admittance, $Y_o = 1\/Z_o$ is just a tiny number near zero, and the formula stays well
behaved. It's the same standard OSL formula, only rewritten with $Y_o$ instead of $Z_o$.

#kw("admittance", "numerical stability", "Y-parameters")
]

#qa[How is the calibration stored?][
We store 40 grid frequencies spread over the 128 sweep points. For each shunt and grid point
there are three complex `f32` coefficients: $Y_o$, $Z_s$ and $K$.

Between grid points they are interpolated linearly in $f$. That is exact for $omega L$ and
$omega C$ parasitics, since those are linear in $omega$.

It all takes 3.9 KB in the last two flash pages, with a magic number, a version and an FNV-1a
checksum. If the data is invalid or missing, the device shows "not calibrated".

#kw("interpolation", "non-volatile storage", "checksum", "FNV-1a")
]

#qa[What are the practical rules?][
Connect the standards exactly the way you will connect the parts you measure: same terminals,
same clips or leads. And make the short as short as possible.

Whatever the short has is subtracted from every later measurement. We saw this in practice: a
calibration short made with \~30 cm of wire (\~400 nH) showed up as "negative inductance" on a
capacitor plugged in directly. $|Z|$ was rising at the top end while the phase stayed capacitive.

#kw("reference plane", "fixture compensation", "de-embedding")
]

= Curve fitting

#qa[How is the kind of part decided?][
The firmware goes up in frequency and looks for the first run of at least 5 consecutive points
beyond ±45°. Beyond +45° it's an inductor, beyond −45° a capacitor. If fewer than 15 % of all
points go beyond ±45°, it's a resistor.

The first run decides. So a capacitor whose ESR or ESL takes over at the top end stays a
capacitor, and an inductor past its self-resonance stays an inductor.

#kw("impedance phase", "reactance", "classification")
]

#qa[Which models, and why are they nonlinear?][
#table(
  columns: (auto, auto, auto),
  [Kind], [Model], [Main value · parasitics],
  [resistor], [$(R + L) parallel C$], [R · L, C],
  [inductor], [$(R + L) parallel C$], [L · R (winding), C (winding)],
  [capacitor], [$(R_"ESR" + L_"ESL" + C) parallel R_p$], [C · ESR, ESL, Rp (leakage)],
)

A purely series circuit is linear in $Z$, since $Z = R + j omega L + 1\/(j omega C)$. A purely
parallel one is linear in $Y$.

Real parts mix both: a series branch with something in parallel. So the parameters end up
inside a division whether you write it in $Z$ or in $Y$, and the fit is nonlinear either way.

#kw("equivalent circuit", "ESR", "ESL", "self-resonance", "linear vs. nonlinear least squares")
]

#qa[How does the fit work?][
The fit uses Levenberg–Marquardt on the logarithms of the parameters. Working in logs keeps
them positive and handles values that span many decades.

The cost is the sum of squared relative errors $|Z_"fit" - Z|\/|Z|$, so a 1 Ω point counts as
much as a 1 MΩ one.

Start values come from simple estimates. R is a weighted mean of Re Z. L is the slope of Im Z
against $omega$. C comes from the $|Z|$ peak via $omega_0 = 1\/sqrt(L C)$. A parasitic with no
start value starts where it would just begin to show (a 1 % effect). That way its gradient isn't
zero and the fit can move it either way.

The Jacobian is computed in `f64`. Near a sharp resonance $1 - omega^2 L C$ almost cancels, and
with `f32` the fit fell apart.

#kw("Levenberg-Marquardt", "nonlinear least squares", "Jacobian", "log parametrization", "catastrophic cancellation")
]

#qa[How do you know a parasitic is real?][
Each parasitic is tested by refitting without it. If the error rises by less than 15 %
(+0.05 %), the data can't really see that parasitic. In that case it is shown as a bound
instead of a value.

The bound is the largest (or smallest) value that would still change $|Z|$ by less than the
noise level $sigma = 2 dot max("error", 0.2 %)$ anywhere in the sweep:

#table(
  columns: (auto, auto, auto),
  [Parasitic], [Shows most at], [Bound],
  [series R (ESR, winding R)], [smallest $|Z|$], [$R < sigma |Z|_"min"$],
  [series L (L, ESL)], [top frequency], [$L < sigma |Z(f_"max")| \/ omega_"max"$],
  [parallel C], [top frequency], [$C < sigma \/ (omega_"max" |Z(f_"max")|)$],
  [parallel R (Rp)], [bottom frequency], [$R_p > |Z(f_"min")| \/ sigma$],
)

Example: a 1 kΩ resistor with 5 nH of leads shows "L < 420 nH". At 2 MHz, 5 nH is only 0.006 %
of 1 kΩ, far below the noise. A fitted number there would just be noise.

#kw("model selection", "Occam's razor", "parameter identifiability", "detection limit")
]

#qa[How is the SRF found?][
It's computed from the fitted values, and only when both of the needed parts were resolved:

$ f_"SRF" = 1 / (2 pi sqrt(L C)) $

For a capacitor that's ESL with C. For an inductor it's L with its winding C. The SRF can lie
above 2 MHz, because the start of the bend below the resonance is already enough to estimate it.

#kw("self-resonant frequency", "series / parallel resonance")
]

#qa[What does the fit error mean, and when is it large?][
It's the RMS relative error between the model and the measurement over all usable points. Real
parts usually fit to about 0.2–0.5 %.

A large error means the data doesn't match any physical model of that kind. Common causes are a
bad calibration (like the "negative inductance" from a long short), a nonlinear part, or
something that isn't a single component.

Points that are close to an open ($B\/A < 0.002$ or $|Z| > 2$ MΩ) are left out.

#kw("residual", "goodness of fit", "RMS error")
]
