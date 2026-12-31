//! Игра записями: выбор нужной записи по ноте и силе, чтение с любой высотой, петли.
use std::sync::OnceLock;

use crate::bank::Zone;
use crate::dsp::*;
use crate::library::{Patch, Wave};

/// Подгоняет записи под громкость остальных инструментов.
pub const LEVEL: f32 = 2.1;
pub const DRUM_LEVEL: f32 = 1.5;

const TAPS: usize = 8;
const PHASES: usize = 512;

/// Коэффициенты чтения «между отсчётами»: sinc в окне Кайзера, восемь точек.
fn table() -> &'static [[f32; TAPS]] {
    static T: OnceLock<Vec<[f32; TAPS]>> = OnceLock::new();
    T.get_or_init(|| {
        let bessel = |x: f64| (1..24).fold((1.0, 1.0), |(s, t): (f64, f64), k| { let t = t * (x / 2.0 / k as f64).powi(2); (s + t, t) }).0;
        (0..=PHASES)
            .map(|p| {
                let f = p as f64 / PHASES as f64;
                let mut k = [0.0f32; TAPS];
                for (i, v) in k.iter_mut().enumerate() {
                    let x = i as f64 - 3.0 - f;
                    let a = std::f64::consts::PI * x * 0.94;
                    let s = if x.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                    let w = (1.0 - (x / 4.0).powi(2)).max(0.0).sqrt();
                    *v = (s * bessel(6.5 * w) / bessel(6.5)) as f32;
                }
                let sum: f32 = k.iter().sum();
                k.map(|v| v / sum)
            })
            .collect()
    })
}

/// Место чтения одной записи.
#[derive(Clone, Copy, Default)]
pub struct Head {
    pub zone: u32,
    pub pos: f64,
    pub done: bool,
}

/// Подбирает запись. `turn` меняется с каждой нотой, поэтому повторы не звучат копиями.
pub fn pick(p: &Patch, key: f32, vel: f32, short: bool, turn: u32) -> Option<(u32, f32)> {
    // За краями диапазона играем ту же ноту в ближайшей записанной октаве.
    let mut key = key;
    while key > p.hi + 6.5 {
        key -= 12.0;
    }
    while key < p.lo - 7.5 {
        key += 12.0;
    }
    let (k, v) = (key.round().clamp(0.0, 127.0) as u8, (vel * 127.0).round().clamp(1.0, 127.0) as u8);
    let short = short && p.shorts;
    let fits = |z: &&Zone| z.short == short && (z.lo..=z.hi).contains(&k) && (z.vlo..=z.vhi).contains(&v);
    let n = p.zones.iter().filter(fits).count();
    if n > 0 {
        let i = p.zones.iter().enumerate().filter(|(_, z)| fits(z)).nth(turn as usize % n)?.0;
        return Some((i as u32, key));
    }
    let far = |z: &Zone| (z.root - key).abs() + if (z.vlo..=z.vhi).contains(&v) { 0.0 } else { 0.5 };
    let i = p.zones.iter().enumerate().filter(|(_, z)| z.short == short).min_by(|a, b| far(a.1).total_cmp(&far(b.1)))?.0;
    Some((i as u32, key))
}

/// Прибавляет `out.len()` отсчётов записи. `step` сколько отсчётов записи приходится на один наш.
pub fn read(w: &Wave, z: &Zone, h: &mut Head, step: f64, l: &mut [f32], r: &mut [f32]) {
    let t = table();
    let (a, b) = (z.a as f64, z.b as f64);
    let looped = z.b > 0;
    let end = if looped { b } else { w.frames as f64 };
    let g = z.gain / 32768.0;
    for (ol, or) in l.iter_mut().zip(r) {
        if h.pos >= end {
            if !looped {
                h.done = true;
                return;
            }
            h.pos -= b - a;
            if h.pos >= b {
                h.pos = a;
            }
        }
        let i = h.pos as usize;
        let k = &t[((h.pos - i as f64) * PHASES as f64 + 0.5) as usize];
        let (mut x, mut y) = (0.0f32, 0.0f32);
        if i >= 3 && i + 5 <= w.frames {
            if w.ch == 2 {
                let s: &[i16] = &w.d[(i - 3) * 2..(i + 5) * 2];
                for (q, c) in s.chunks_exact(2).zip(k) {
                    x += q[0] as f32 * c;
                    y += q[1] as f32 * c;
                }
            } else {
                for (q, c) in w.d[i - 3..i + 5].iter().zip(k) {
                    x += *q as f32 * c;
                }
                y = x;
            }
        } else {
            for (n, c) in k.iter().enumerate() {
                if let Some(j) = (i + n).checked_sub(3).filter(|j| *j < w.frames) {
                    x += w.d[j * w.ch] as f32 * c;
                    y += w.d[j * w.ch + w.ch - 1] as f32 * c;
                }
            }
        }
        *ol += x * g;
        *or += y * g;
        h.pos += step;
    }
}

/// Наклон яркости: 0.5 оставляет звук как есть, меньше глуше, больше ярче.
#[derive(Clone, Copy)]
pub struct Tilt {
    g: f32,
    /// Доля верхних частот: -1 убирает их, больше нуля добавляет.
    k: f32,
}

impl Tilt {
    pub fn new(tone: f32, base: f32, sr: f32) -> Option<Self> {
        let t = (tone - 0.5) * 2.0;
        if t.abs() < 0.01 {
            return None;
        }
        let hz = if t < 0.0 { 14000.0 * (base / 14000.0).powf(-t) } else { 2600.0 };
        Some(Self { g: svf_g(hz.clamp(80.0, 16000.0), sr), k: if t < 0.0 { -1.0 } else { t * 1.6 } })
    }
    pub fn run(&self, s: &mut Svf, x: f32) -> f32 {
        let (l, _, _) = s.run(x, self.g, 1.3);
        x + (x - l) * self.k
    }
}
