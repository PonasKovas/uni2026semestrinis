//! What kind of part is on the terminals, and its equivalent circuit.
//!
//! Every real part has all three: a resistor has some inductance and stray capacitance, a
//! capacitor has ESR, ESL and leakage, an inductor has winding resistance and capacitance.
//! So each kind gets its real model:
//! - resistor, inductor: (R + L) || C
//! - capacitor:          (ESR + ESL + C) || Rp
//!
//! A series branch inside a parallel one is nonlinear in Z and in Y = 1/Z, so the fit is
//! Levenberg-Marquardt, started from plain linear least-squares fits.
//!
//! A parasitic far below what 10 Hz .. 2 MHz and the noise can show would come out as noise
//! dressed up as a value. So each one is tested: refit without it, and if the error barely
//! changes, it's shown as a bound ("< 2nH") instead, the largest value that would still not
//! show in the data.
//!
//! Errors are relative (|Z_fit - Z| / |Z|), so a 1 ohm point counts as much as a 1 Mohm one.

use crate::measure::{Complex, POINTS, Point};

#[derive(Clone, Copy, PartialEq, Eq, defmt::Format)]
pub enum Kind {
    Resistor,
    Inductor,
    Capacitor,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Resistor => "REZISTORIUS",
            Kind::Inductor => "RITĖ",
            Kind::Capacitor => "KONDENSATORIUS",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Value {
    Measured(f32),
    /// not resolved: smaller than this
    Below(f32),
    /// not resolved: bigger than this
    Above(f32),
}

#[derive(Clone, Copy)]
pub struct Part {
    pub label: &'static str,
    pub unit: &'static str,
    pub value: Value,
}

#[derive(Clone, Copy)]
pub struct Fit {
    pub kind: Kind,
    /// the main value first, then the parasitics
    pub parts: [Option<Part>; 4],
    /// RMS of |Z_fit - Z| / |Z|
    pub err: f32,
    topology: Topology,
    /// see [`Topology`]; unresolved parasitics sit at their "absent" value
    p: [f64; 4],
}

impl Fit {
    /// Self-resonant frequency, Hz: where the part's main reactance and its parasitic one cancel.
    /// Only when both were resolved (a capacitor's ESL, an inductor's C).
    pub fn srf(&self) -> Option<f32> {
        let measured = |k: usize| match self.parts[k]?.value {
            Value::Measured(v) => Some(v),
            _ => None,
        };
        let (l, c) = match self.kind {
            Kind::Capacitor => (measured(2)?, measured(0)?), // ESL, C
            Kind::Inductor => (measured(0)?, measured(2)?),  // L, C
            Kind::Resistor => return None,
        };
        Some(1.0 / (2.0 * core::f32::consts::PI * libm::sqrtf(l * c)))
    }

    /// The fitted circuit's impedance at `f` Hz (unresolved parasitics left out).
    pub fn z(&self, f: f32) -> Complex {
        let (re, im) = self
            .topology
            .z(&self.p, 2.0 * core::f64::consts::PI * f as f64);
        Complex::new(re as f32, im as f32)
    }
}

#[derive(Clone, Copy)]
enum Topology {
    /// p = [R, L, Cp, -]: (R + jωL) || Cp
    Rl,
    /// p = [ESR, ESL, C, Rp]: (ESR + jωESL + 1/(jωC)) || Rp
    Cap,
}

impl Topology {
    /// Values that make a parasitic vanish (it can't be 0 or infinity: fitted in log space).
    const ABSENT_RL: [f64; 4] = [1e-9, 1e-15, 1e-21, 1.0];
    const ABSENT_CAP: [f64; 4] = [1e-9, 1e-15, 1.0, 1e15];

    fn absent(self, k: usize) -> f64 {
        match self {
            Topology::Rl => Self::ABSENT_RL[k],
            Topology::Cap => Self::ABSENT_CAP[k],
        }
    }

    fn params(self) -> usize {
        match self {
            Topology::Rl => 3,
            Topology::Cap => 4,
        }
    }

    fn z(self, p: &[f64; 4], w: f64) -> (f64, f64) {
        match self {
            Topology::Rl => {
                // (r + jwl) / ((1 - w²lc) + jwcr)
                let (r, l, c) = (p[0], p[1], p[2]);
                div((r, w * l), (1.0 - w * w * l * c, w * c * r))
            }
            Topology::Cap => {
                // zs || rp = zs rp / (zs + rp)
                let zs = (p[0], w * p[1] - 1.0 / (w * p[2]));
                let rp = p[3];
                div((zs.0 * rp, zs.1 * rp), (zs.0 + rp, zs.1))
            }
        }
    }
}

/// B/A below this is an open: the point is noise, leave it out.
const MIN_RATIO: f32 = 0.002;
/// Above this |Z| a point is too close to an open to mean anything (after calibration the
/// open's stray capacitance is gone, so an open reads as huge noise): left out too.
const MAX_Z: f32 = 2e6;
/// Fewer usable points than this share of the sweep: it's an open, nothing to fit.
const MIN_SHARE: usize = 4;
/// A reactive stretch has to be this many points in a row, and this much of the sweep in all,
/// to make the part an inductor or a capacitor.
const RUN: usize = 5;
const REACTIVE_SHARE: f32 = 0.15;
/// Leaving a parasitic out may raise the error by this much (relative, plus absolute) and it
/// still counts as not visible.
const RESOLVE_REL: f32 = 1.15;
const RESOLVE_ABS: f32 = 0.0005;
/// Smallest noise level assumed for the bounds.
const NOISE_FLOOR: f32 = 0.002;

/// The part and its circuit, or `None` when there's nothing to fit (an open).
pub fn fit(points: &[Point]) -> Option<Fit> {
    let data = Data::new(points);
    if data.n < 5 || data.n < points.len() / MIN_SHARE {
        return None;
    }
    let kind = data.classify();
    let (topology, main, parasitics): (Topology, usize, &[usize]) = match kind {
        Kind::Resistor => (Topology::Rl, 0, &[1, 2]),
        Kind::Inductor => (Topology::Rl, 1, &[0, 2]),
        Kind::Capacitor => (Topology::Cap, 2, &[0, 1, 3]),
    };

    let mut active = [false; 4];
    for a in active.iter_mut().take(topology.params()) {
        *a = true;
    }
    let (mut p, mut cost) = data.lm(topology, data.start(topology), active);

    // drop the parasitics the data can't see
    let mut resolved = [true; 4];
    for &k in parasitics {
        let mut q = p;
        q[k] = topology.absent(k);
        let mut without = active;
        without[k] = false;
        let (q, c) = data.lm(topology, q, without);
        if data.err(c) <= data.err(cost) * RESOLVE_REL + RESOLVE_ABS {
            (p, cost, active) = (q, c, without);
            resolved[k] = false;
        }
    }

    let err = data.err(cost);
    let sigma = 2.0 * err.max(NOISE_FLOOR);
    let labels: &[(&str, &str)] = match kind {
        // resistor and inductor have one of each, so plain letters; the capacitor has two Rs
        Kind::Resistor => &[("R", "Ω"), ("L", "H"), ("C", "F")],
        Kind::Inductor => &[("L", "H"), ("R", "Ω"), ("C", "F")],
        Kind::Capacitor => &[("C", "F"), ("ESR", "Ω"), ("ESL", "H"), ("Rp", "Ω")],
    };
    let mut parts = [None; 4];
    let order = core::iter::once(&main).chain(parasitics);
    for (slot, (&k, &(label, unit))) in parts.iter_mut().zip(order.zip(labels)) {
        let value = if resolved[k] {
            Value::Measured(p[k] as f32)
        } else {
            data.bound(topology, k, sigma)
        };
        *slot = Some(Part { label, unit, value });
    }

    Some(Fit {
        kind,
        parts,
        err,
        topology,
        p,
    })
}

/// The usable points.
struct Data {
    w: [f32; POINTS],
    z: [Complex; POINTS],
    n: usize,
}

impl Data {
    fn new(points: &[Point]) -> Self {
        let mut d = Data {
            w: [0.0; POINTS],
            z: [Complex::default(); POINTS],
            n: 0,
        };
        for p in points
            .iter()
            .filter(|p| p.ratio >= MIN_RATIO && p.z.abs() > 0.0 && p.z.abs() <= MAX_Z)
        {
            d.w[d.n] = 2.0 * core::f32::consts::PI * p.f;
            d.z[d.n] = p.z;
            d.n += 1;
        }
        d
    }

    fn err(&self, cost: f64) -> f32 {
        libm::sqrtf((cost / self.n as f64) as f32)
    }

    /// Going up in frequency, the first clear reactive stretch decides: a capacitor whose ESR
    /// takes over at the top stays a capacitor, an inductor past its self-resonance stays an
    /// inductor.
    fn classify(&self) -> Kind {
        let quarter = core::f32::consts::FRAC_PI_4;
        let reactive = (0..self.n)
            .filter(|&i| libm::fabsf(self.z[i].arg()) > quarter)
            .count();
        if (reactive as f32) < REACTIVE_SHARE * self.n as f32 {
            return Kind::Resistor;
        }
        let (mut run, mut last) = (0, 0i8);
        for z in &self.z[..self.n] {
            let a = z.arg();
            let s = if a > quarter {
                1
            } else if a < -quarter {
                -1
            } else {
                0
            };
            run = if s != 0 && s == last {
                run + 1
            } else {
                (s != 0) as usize
            };
            last = s;
            if run >= RUN {
                return if s > 0 {
                    Kind::Inductor
                } else {
                    Kind::Capacitor
                };
            }
        }
        Kind::Resistor
    }

    /// Starting point for the fit, from linear least squares. A parasitic the linear fits
    /// can't give starts where it would just begin to show, so the fit can move it either way.
    fn start(&self, topology: Topology) -> [f64; 4] {
        let n = self.n;
        let (w, z) = (&self.w[..n], &self.z[..n]);
        let weight = |i: usize| 1.0 / (z[i].re * z[i].re + z[i].im * z[i].im);
        let zmin = (0..n).map(|i| z[i].abs()).fold(f32::MAX, f32::min);
        let (lo, hi) = (0, n - 1);
        // where a series L / parallel C / parallel R would start to show
        let edge = 0.01;
        let l_edge = edge * z[hi].abs() / w[hi];
        let c_edge = edge / (w[hi] * z[hi].abs());
        let rp_edge = z[lo].abs() / edge;

        let (mut sw, mut sr) = (0.0, 0.0);
        for (i, zi) in z.iter().enumerate() {
            sw += weight(i);
            sr += weight(i) * zi.re;
        }
        let r_series = (sr / sw).max(zmin * 1e-3);

        match topology {
            Topology::Rl => {
                // a |Z| peak inside the range is the parallel resonance: L only from the points
                // below it (above it the part is capacitive), C from where it is
                let peak = (0..n)
                    .max_by(|&a, &b| z[a].abs().total_cmp(&z[b].abs()))
                    .unwrap_or(0);
                let resonance = peak > 0 && peak < hi;
                let below = if resonance { peak } else { n };
                let l = lsq1(below, |i| w[i], |i| z[i].im, weight)
                    .filter(|&l| l > 0.0)
                    .unwrap_or(l_edge);
                let c = if resonance {
                    1.0 / (w[peak] * w[peak] * l)
                } else {
                    c_edge
                };
                [r_series as f64, l as f64, c as f64, 1.0]
            }
            Topology::Cap => {
                let (esl, c) = match lsq2(n, |i| w[i], |i| -1.0 / w[i], |i| z[i].im, weight) {
                    Some((esl, inv_c)) if esl > 0.0 && inv_c > 0.0 => (esl, 1.0 / inv_c),
                    _ => {
                        let inv_c = lsq1(n, |i| -1.0 / w[i], |i| z[i].im, weight)
                            .filter(|&k| k > 0.0)
                            .unwrap_or(w[lo] * z[lo].abs());
                        (l_edge, 1.0 / inv_c)
                    }
                };
                [r_series as f64, esl as f64, c as f64, rp_edge as f64]
            }
        }
    }

    /// Levenberg-Marquardt on the logs of the `active` parameters (keeps them positive).
    /// Returns the parameters and the cost (sum of squared relative errors).
    ///
    /// In f64: near a sharp resonance 1 - ω²LC almost cancels and f32 isn't enough for the
    /// Jacobian. The logs and exps are f32: plenty for the values, and the f64 versions would
    /// cost flash.
    fn lm(&self, topology: Topology, mut p: [f64; 4], active: [bool; 4]) -> ([f64; 4], f64) {
        // the active parameters' indices
        let mut at = [0usize; 4];
        let mut m = 0;
        for (k, _) in active.iter().enumerate().filter(|(_, a)| **a) {
            at[m] = k;
            m += 1;
        }
        let mut current = self.cost(topology, &p);
        if m == 0 {
            return (p, current);
        }
        let mut lambda = 1e-3;
        for _ in 0..40 {
            let mut jtj = [[0.0f64; 4]; 4];
            let mut jtr = [0.0f64; 4];
            for i in 0..self.n {
                let w = self.w[i] as f64;
                let (zr, zi) = (self.z[i].re as f64, self.z[i].im as f64);
                let scale = 1.0 / self.z[i].abs() as f64;
                let base = topology.z(&p, w);
                let rv = [(base.0 - zr) * scale, (base.1 - zi) * scale];
                // derivative by each log parameter, by finite differences
                let mut d = [[0.0f64; 2]; 4];
                for a in 0..m {
                    let h = 1e-6;
                    let mut q = p;
                    q[at[a]] *= 1.0 + h;
                    let zq = topology.z(&q, w);
                    d[a] = [(zq.0 - base.0) / h * scale, (zq.1 - base.1) / h * scale];
                }
                for a in 0..m {
                    for b in 0..m {
                        jtj[a][b] += d[a][0] * d[b][0] + d[a][1] * d[b][1];
                    }
                    jtr[a] += d[a][0] * rv[0] + d[a][1] * rv[1];
                }
            }
            let mut mat = jtj;
            let mut rhs = [0.0; 4];
            for a in 0..m {
                mat[a][a] *= 1.0 + lambda;
                rhs[a] = -jtr[a];
            }
            let Some(step) = solve(mat, rhs, m) else {
                break;
            };
            let mut trial = p;
            for a in 0..m {
                let k = at[a];
                trial[k] = exp(log(p[k]) + step[a].clamp(-5.0, 5.0));
            }
            let next = self.cost(topology, &trial);
            if next < current {
                let done = current - next < current * 1e-6;
                p = trial;
                current = next;
                lambda = (lambda / 3.0).max(1e-9);
                if done {
                    break;
                }
            } else {
                lambda *= 4.0;
                if lambda > 1e9 {
                    break;
                }
            }
        }
        (p, current)
    }

    fn cost(&self, topology: Topology, p: &[f64; 4]) -> f64 {
        (0..self.n)
            .map(|i| {
                let (mr, mi) = topology.z(p, self.w[i] as f64);
                let (zr, zi) = (self.z[i].re as f64, self.z[i].im as f64);
                ((mr - zr) * (mr - zr) + (mi - zi) * (mi - zi)) / (zr * zr + zi * zi)
            })
            .sum()
    }

    /// The largest (or smallest) value parasitic `k` could have and still change |Z| by less
    /// than `sigma` everywhere in the sweep.
    fn bound(&self, topology: Topology, k: usize, sigma: f32) -> Value {
        let n = self.n;
        let (lo, hi) = (0, n - 1);
        let (w, z) = (&self.w[..n], &self.z[..n]);
        let zmin = (0..n).map(|i| z[i].abs()).fold(f32::MAX, f32::min);
        match (topology, k) {
            // series R: would show where |Z| is smallest
            (_, 0) => Value::Below(sigma * zmin),
            // series L: at the top
            (_, 1) => Value::Below(sigma * z[hi].abs() / w[hi]),
            // parallel C: at the top
            (Topology::Rl, _) => Value::Below(sigma / (w[hi] * z[hi].abs())),
            // parallel leakage R: at the bottom, where a capacitor's |Z| is biggest
            _ => Value::Above(z[lo].abs() / sigma),
        }
    }
}

/// Weighted least squares y ≈ a·φ.
fn lsq1(
    n: usize,
    phi: impl Fn(usize) -> f32,
    y: impl Fn(usize) -> f32,
    w: impl Fn(usize) -> f32,
) -> Option<f32> {
    let (mut s11, mut s1y) = (0.0, 0.0);
    for i in 0..n {
        s11 += w(i) * phi(i) * phi(i);
        s1y += w(i) * phi(i) * y(i);
    }
    (s11 > 0.0).then_some(s1y / s11)
}

/// Weighted least squares y ≈ a·φ1 + b·φ2.
fn lsq2(
    n: usize,
    phi1: impl Fn(usize) -> f32,
    phi2: impl Fn(usize) -> f32,
    y: impl Fn(usize) -> f32,
    w: impl Fn(usize) -> f32,
) -> Option<(f32, f32)> {
    let (mut s11, mut s12, mut s22, mut s1y, mut s2y) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for i in 0..n {
        let (a, b, wi) = (phi1(i), phi2(i), w(i));
        s11 += wi * a * a;
        s12 += wi * a * b;
        s22 += wi * b * b;
        s1y += wi * a * y(i);
        s2y += wi * b * y(i);
    }
    let det = s11 * s22 - s12 * s12;
    if libm::fabsf(det) <= f32::MIN_POSITIVE {
        return None;
    }
    Some(((s1y * s22 - s2y * s12) / det, (s2y * s11 - s1y * s12) / det))
}

/// `m` x `m` linear system (m <= 4) by Gaussian elimination with pivoting.
fn solve(mut a: [[f64; 4]; 4], mut v: [f64; 4], m: usize) -> Option<[f64; 4]> {
    for col in 0..m {
        let pivot = (col..m).max_by(|&x, &y| abs(a[x][col]).total_cmp(&abs(a[y][col])))?;
        if abs(a[pivot][col]) < 1e-300 {
            return None;
        }
        a.swap(col, pivot);
        v.swap(col, pivot);
        for row in col + 1..m {
            let k = a[row][col] / a[col][col];
            for c in col..m {
                a[row][c] -= k * a[col][c];
            }
            v[row] -= k * v[col];
        }
    }
    let mut x = [0.0; 4];
    for row in (0..m).rev() {
        let mut s = v[row];
        for c in row + 1..m {
            s -= a[row][c] * x[c];
        }
        x[row] = s / a[row][row];
    }
    Some(x)
}

fn div(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let d = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / d, (a.1 * b.0 - a.0 * b.1) / d)
}

fn abs(x: f64) -> f64 {
    if x < 0.0 { -x } else { x }
}

// f32 precision is plenty for the parameters themselves, and saves the f64 versions' flash
fn exp(x: f64) -> f64 {
    libm::expf(x as f32) as f64
}

fn log(x: f64) -> f64 {
    libm::logf(x as f32) as f64
}
