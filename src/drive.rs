//! What the USB drive holds: a tiny read-only FAT12 disk, made up on the fly from the last
//! sweep. Nothing is stored anywhere: a sector is generated when the PC reads it.
//!
//! - `INFO.TXT`      the part, its values, the fit error, calibrated or not
//! - `DUOMENYS.CSV`  the sweep, one row per point
//! - `PERZIURA.HTM`  a page that plots it (|Z| and phase, the fitted model, a hover cursor);
//!   the data is inside it, so it opens anywhere, offline
//!
//! Disk: 512-byte sectors, 1 per cluster. Sector 0 boot, 1 the FAT, 2 the root directory,
//! from 3 on the files, each in one contiguous run of clusters.

use core::sync::atomic::Ordering;

use crate::{
    fit::{Fit, Value},
    measure::{Point, SHUNTS},
    state::{self, Sweep},
    ui::CALIBRATED,
};

pub const SECTOR: usize = 512;
/// 64 KB: the files are ~25 KB at most
pub const SECTORS: u32 = 128;
const DATA_START: u32 = 3;
/// 2026-12-04, FAT date format
const DATE: u16 = ((2026 - 1980) << 9) | (12 << 5) | 4;

#[derive(Clone, Copy, PartialEq)]
enum File {
    Info,
    Csv,
    Html,
}

const FILES: [(File, &[u8; 11]); 3] = [
    (File::Info, b"INFO    TXT"),
    (File::Csv, b"DUOMENYSCSV"),
    (File::Html, b"PERZIURAHTM"),
];

/// Where each file sits: (first cluster, size in bytes).
#[derive(Clone, Copy)]
pub struct Layout([(u32, usize); 3]);

impl Layout {
    /// Sizes from a dry run of each file.
    pub fn new() -> Self {
        state::with(|s| {
            let mut out = [(0, 0); 3];
            let mut cluster = 2;
            for (slot, &(file, _)) in out.iter_mut().zip(FILES.iter()) {
                let mut count = Count(0);
                write(file, s, &mut count);
                *slot = (cluster, count.0);
                cluster += count.0.div_ceil(SECTOR).max(1) as u32;
            }
            Layout(out)
        })
    }
}

/// Fills `buf` with sector `lba`.
pub fn read(lba: u32, layout: &Layout, buf: &mut [u8; SECTOR]) {
    buf.fill(0);
    match lba {
        0 => boot_sector(buf),
        1 => fat(layout, buf),
        2 => root_dir(layout, buf),
        _ => {
            let cluster = lba - DATA_START + 2;
            for (&(file, _), &(start, size)) in FILES.iter().zip(layout.0.iter()) {
                let clusters = size.div_ceil(SECTOR).max(1) as u32;
                if (start..start + clusters).contains(&cluster) {
                    let mut window = Window {
                        start: (cluster - start) as usize * SECTOR,
                        pos: 0,
                        buf,
                    };
                    state::with(|s| write(file, s, &mut window));
                    return;
                }
            }
        }
    }
}

fn boot_sector(b: &mut [u8; SECTOR]) {
    b[..11].copy_from_slice(b"\xEB\x3C\x90MSWIN4.1");
    put16(b, 11, SECTOR as u16);
    b[13] = 1; // sectors per cluster
    put16(b, 14, 1); // reserved sectors (this one)
    b[16] = 1; // FATs
    put16(b, 17, 16); // root directory entries: one sector
    put16(b, 19, SECTORS as u16);
    b[21] = 0xF8; // fixed disk
    put16(b, 22, 1); // sectors per FAT
    put16(b, 24, 1); // sectors per track
    put16(b, 26, 1); // heads
    b[36] = 0x80; // drive number
    b[38] = 0x29; // extended boot signature
    b[39..43].copy_from_slice(&0x2026_1204u32.to_le_bytes()); // volume serial
    b[43..54].copy_from_slice(b"IMPEDANSAS ");
    b[54..62].copy_from_slice(b"FAT12   ");
    b[510] = 0x55;
    b[511] = 0xAA;
}

/// FAT12: 12-bit entries, each file a chain of consecutive clusters.
fn fat(layout: &Layout, b: &mut [u8; SECTOR]) {
    let mut set = |n: u32, v: u16| {
        let i = (n * 3 / 2) as usize;
        if n % 2 == 0 {
            b[i] = v as u8;
            b[i + 1] = (b[i + 1] & 0xF0) | (v >> 8) as u8;
        } else {
            b[i] = (b[i] & 0x0F) | ((v as u8 & 0x0F) << 4);
            b[i + 1] = (v >> 4) as u8;
        }
    };
    set(0, 0xFF8);
    set(1, 0xFFF);
    for &(start, size) in layout.0.iter() {
        let clusters = size.div_ceil(SECTOR).max(1) as u32;
        for c in start..start + clusters {
            set(
                c,
                if c + 1 == start + clusters {
                    0xFFF
                } else {
                    (c + 1) as u16
                },
            );
        }
    }
}

fn root_dir(layout: &Layout, b: &mut [u8; SECTOR]) {
    // volume label
    b[..11].copy_from_slice(b"IMPEDANSAS ");
    b[11] = 0x08;
    for (i, (&(_, name), &(start, size))) in FILES.iter().zip(layout.0.iter()).enumerate() {
        let e = &mut b[(i + 1) * 32..(i + 2) * 32];
        e[..11].copy_from_slice(name);
        e[11] = 0x01; // read-only
        put16(e, 16, DATE); // created
        put16(e, 18, DATE); // accessed
        put16(e, 24, DATE); // written
        put16(e, 26, start as u16);
        e[28..32].copy_from_slice(&(size as u32).to_le_bytes());
    }
}

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

// ------------------------------------------------------------------------ file contents

/// Where generated text goes: counted (for the size) or cut to one sector.
trait Out {
    fn push(&mut self, s: &[u8]);

    fn text(&mut self, s: &str) {
        self.push(s.as_bytes());
    }
}

struct Count(usize);

impl Out for Count {
    fn push(&mut self, s: &[u8]) {
        self.0 += s.len();
    }
}

/// Keeps bytes `start .. start + SECTOR` of the file, drops the rest.
struct Window<'a> {
    start: usize,
    pos: usize,
    buf: &'a mut [u8; SECTOR],
}

impl Out for Window<'_> {
    fn push(&mut self, s: &[u8]) {
        let (from, to) = (self.pos, self.pos + s.len());
        let (lo, hi) = (from.max(self.start), to.min(self.start + SECTOR));
        if lo < hi {
            self.buf[lo - self.start..hi - self.start].copy_from_slice(&s[lo - from..hi - from]);
        }
        self.pos = to;
    }
}

fn write(file: File, s: &Sweep, o: &mut impl Out) {
    let points = &s.points[..s.measured];
    let fit = s.fit.as_ref();
    match file {
        File::Info => info(o, points, fit, false),
        File::Csv => csv(o, points),
        File::Html => {
            o.text(HTML_HEAD);
            info(o, points, fit, true);
            o.text(HTML_DATA);
            for p in points {
                o.text("[");
                num(o, p.f);
                o.text(",");
                num(o, p.z.re);
                o.text(",");
                num(o, p.z.im);
                if let Some(f) = fit {
                    let z = f.z(p.f);
                    o.text(",");
                    num(o, z.re);
                    o.text(",");
                    num(o, z.im);
                }
                o.text("],\n");
            }
            o.text(HTML_TAIL);
        }
    }
}

fn info(o: &mut impl Out, points: &[Point], fit: Option<&Fit>, html: bool) {
    if !html {
        // the page has it as its heading
        o.text("Impedanso analizatorius\n");
    }
    if points.is_empty() {
        o.text("Matavimo dar nėra: paspauskite B0.\n");
        return;
    }
    o.text("Matavimas: ");
    int(o, points.len() as i32);
    o.text(" taškų, 10 Hz - 2 MHz\nKalibruota: ");
    o.text(if CALIBRATED.load(Ordering::Relaxed) {
        "taip\n"
    } else {
        "ne\n"
    });
    let Some(f) = fit else {
        o.text("Komponentas: atvira grandinė\n");
        return;
    };
    o.text("Komponentas: ");
    o.text(f.kind.name());
    o.text("\n");
    for part in f.parts.iter().flatten() {
        o.text(part.label);
        let (sign, v, note) = match part.value {
            Value::Measured(v) => (" = ", v, ""),
            Value::Below(v) => (if html { " &lt; " } else { " < " }, v, " (neišskirta)"),
            Value::Above(v) => (if html { " &gt; " } else { " > " }, v, " (neišskirta)"),
        };
        o.text(sign);
        num(o, v);
        o.text(" ");
        o.text(part.unit);
        o.text(note);
        o.text("\n");
    }
    if let Some(srf) = f.srf() {
        o.text("SRF = ");
        num(o, srf);
        o.text(" Hz\n");
    }
    o.text("Modelio paklaida: ");
    fixed(o, f.err * 100.0, 2);
    o.text(" %\n");
}

fn csv(o: &mut impl Out, points: &[Point]) {
    o.text("f_Hz,Z_ohm,faze_deg,R_ohm,X_ohm,suntas_ohm\n");
    for p in points {
        for (i, v) in [
            p.f,
            p.z.abs(),
            p.z.arg().to_degrees(),
            p.z.re,
            p.z.im,
            SHUNTS[p.shunt],
        ]
        .into_iter()
        .enumerate()
        {
            if i > 0 {
                o.text(",");
            }
            num(o, v);
        }
        o.text("\n");
    }
}

/// 5 significant digits in scientific notation ("1.2345e-3"): what CSV and JavaScript read.
fn num(o: &mut impl Out, v: f32) {
    if !v.is_finite() {
        return o.text("NaN");
    }
    if v == 0.0 {
        return o.text("0");
    }
    if v < 0.0 {
        o.text("-");
    }
    let a = libm::fabsf(v);
    let mut e = libm::floorf(libm::log10f(a)) as i32;
    let mut digits = libm::roundf(a / libm::powf(10.0, e as f32) * 1e4) as u32;
    if digits >= 100_000 {
        digits /= 10;
        e += 1;
    }
    let mut s = [0u8; 6];
    s[0] = b'0' + (digits / 10_000) as u8;
    s[1] = b'.';
    for k in 0..4 {
        s[2 + k] = b'0' + (digits / 10u32.pow(3 - k as u32) % 10) as u8;
    }
    o.push(&s);
    o.text("e");
    int(o, e);
}

/// Plain decimal with `decimals` digits after the point ("0.42"), for a percentage.
fn fixed(o: &mut impl Out, v: f32, decimals: u32) {
    let scale = 10i32.pow(decimals);
    let n = libm::roundf(v * scale as f32) as i32;
    if n < 0 {
        o.text("-");
    }
    let n = n.abs();
    int(o, n / scale);
    o.text(".");
    let frac = n % scale;
    for k in (0..decimals).rev() {
        o.push(&[b'0' + (frac / 10i32.pow(k) % 10) as u8]);
    }
}

fn int(o: &mut impl Out, v: i32) {
    if v < 0 {
        o.text("-");
    }
    let mut digits = [0u8; 10];
    let (mut n, mut len) = (v.unsigned_abs(), 0);
    loop {
        digits[9 - len] = b'0' + (n % 10) as u8;
        len += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    o.push(&digits[10 - len..]);
}

const HTML_HEAD: &str = r#"<!DOCTYPE html><html lang=lt><meta charset=utf-8><title>Impedanso analizatorius</title>
<style>body{background:#18081a;color:#ffe4f2;font:15px sans-serif;margin:24px}pre{color:#ffaad7;font-size:14px}
canvas{background:#2a0e24;border:1px solid #7d3269;max-width:100%}#h{color:#ffaad7;height:1.4em}</style>
<h2>Impedanso analizatorius</h2><pre>"#;

const HTML_DATA: &str =
    "</pre><div id=h></div><canvas id=c width=960 height=480></canvas><script>\nD=[\n";

const HTML_TAIL: &str = r#"];
const c=document.getElementById('c'),g=c.getContext('2d'),W=c.width,H=c.height,L=64,R=48,T=16,B=36,lg=Math.log10;
const Z=(d,k)=>d[k]==null?null:Math.hypot(d[k],d[k+1]),A=(d,k)=>d[k]==null?null:Math.atan2(d[k+1],d[k])*180/Math.PI;
const zs=D.map(d=>Z(d,1)).filter(z=>z>0&&z<=1e6);
let z0=zs.length?Math.floor(lg(Math.min(...zs))):0,z1=zs.length?Math.ceil(lg(Math.max(...zs))):6;
while(z1-z0<3){z1<6?z1++:z0--}
const X=f=>L+(lg(f)-1)/(lg(2e6)-1)*(W-L-R),Y=z=>H-B-(lg(z)-z0)/(z1-z0)*(H-T-B),P=p=>T+(90-p)/180*(H-T-B);
const si=(v,u)=>{const a=Math.abs(v);for(const[k,s]of[[1e9,'G'],[1e6,'M'],[1e3,'k'],[1,''],[1e-3,'m'],[1e-6,'µ'],[1e-9,'n'],[1e-12,'p']])if(a>=k*.9995)return+(v/k).toPrecision(4)+' '+s+u;return v.toPrecision(4)+' '+u};
function curve(get,col,w,dash){g.strokeStyle=col;g.lineWidth=w;g.setLineDash(dash);g.beginPath();let on=0;
for(const d of D){const y=get(d);if(y==null){on=0;continue}on?g.lineTo(X(d[0]),y):g.moveTo(X(d[0]),y);on=1}g.stroke();g.setLineDash([])}
function draw(i){g.clearRect(0,0,W,H);g.font='12px sans-serif';g.lineWidth=1;
for(let e=1;e<=6;e++){const x=X(10**e);g.strokeStyle='#58244a';g.beginPath();g.moveTo(x,T);g.lineTo(x,H-B);g.stroke();
g.fillStyle='#aa6e96';g.fillText(si(10**e,'Hz'),x-14,H-B+16)}
for(let e=z0;e<=z1;e++){const y=Y(10**e);g.strokeStyle='#58244a';g.beginPath();g.moveTo(L,y);g.lineTo(W-R,y);g.stroke();
g.fillStyle='#ff5fb9';g.fillText(si(10**e,'Ω'),4,y+4)}
g.fillStyle='#be96ff';for(const p of[90,0,-90])g.fillText(p+'°',W-R+6,P(p)+4);
if(!D.length){g.fillStyle='#aa6e96';g.fillText('Nėra duomenų',W/2-40,H/2);return}
const zy=k=>d=>{const z=Z(d,k);return z==null||z>1e6?null:Y(z)},py=k=>d=>{const z=Z(d,k);return z==null||z>1e6?null:P(A(d,k))};
curve(py(1),'#be96ff',1,[]);curve(zy(1),'#ff5fb9',2,[]);curve(py(3),'#e6d7ff',1,[6,4]);curve(zy(3),'#ffe6f5',1,[6,4]);
if(i!=null){const d=D[i],x=X(d[0]);g.strokeStyle='#ffd7ee';g.setLineDash([3,3]);g.beginPath();g.moveTo(x,T);g.lineTo(x,H-B);g.stroke();g.setLineDash([]);
document.getElementById('h').textContent='f = '+si(d[0],'Hz')+'   |Z| = '+si(Z(d,1),'Ω')+'   θ = '+A(d,1).toFixed(2)+'°   R = '+si(d[1],'Ω')+'   X = '+si(d[2],'Ω')}}
c.onmousemove=e=>{const r=c.getBoundingClientRect(),x=(e.clientX-r.left)*W/r.width;let b=0;
D.forEach((d,i)=>{if(Math.abs(X(d[0])-x)<Math.abs(X(D[b][0])-x))b=i});if(D.length)draw(b)};
draw(null);
</script>
"#;
