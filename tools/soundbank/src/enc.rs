//! Кодировщик к `src/codec.rs`: решает, сколько точности нужно каждой полосе, и пишет биты.
use crate::codec::*;

struct Writer {
    low: u64,
    range: u32,
    cache: u8,
    pending: u64,
    out: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self { low: 0, range: u32::MAX, cache: 0, pending: 1, out: vec![] }
    }
    fn shift(&mut self) {
        if (self.low as u32) < 0xFF00_0000 || self.low >> 32 != 0 {
            let carry = (self.low >> 32) as u8;
            let mut b = self.cache;
            while self.pending > 0 {
                self.out.push(b.wrapping_add(carry));
                b = 0xFF;
                self.pending -= 1;
            }
            self.cache = (self.low >> 24) as u8;
        }
        self.pending += 1;
        self.low = (self.low & 0x00FF_FFFF) << 8;
    }
    fn norm(&mut self) {
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.shift();
        }
    }
    fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift();
        }
        while self.out.last() == Some(&0) {
            self.out.pop();
        }
        self.out
    }
}

impl Coder for Writer {
    fn bit(&mut self, p: &mut Prob, bit: bool) -> bool {
        let bound = (self.range >> 15) * p.get();
        if bit {
            self.low += bound as u64;
            self.range -= bound;
        } else {
            self.range = bound;
        }
        p.learn(bit);
        self.norm();
        bit
    }
    fn raw(&mut self, bit: bool) -> bool {
        self.range >>= 1;
        if bit {
            self.low += self.range as u64;
        }
        self.norm();
        bit
    }
}

fn bark(hz: f32) -> f32 {
    13.0 * (0.00076 * hz).atan() + 3.5 * (hz / 7500.0).powi(2).atan()
}

/// Порог слышимости в тишине, дБ относительно полной шкалы.
fn quiet(hz: f32) -> f32 {
    let f = (hz / 1000.0).max(0.05);
    let spl = 3.64 * f.powf(-0.8) - 6.5 * (-0.6 * (f - 3.3).powi(2)).exp() + 0.001 * f.powi(4);
    spl.min(90.0) - 106.0
}

/// Сколько шума можно спрятать в каждой полосе.
struct Ear {
    m: usize,
    quiet: Vec<f32>,
    /// Как энергия полосы j маскирует полосу i.
    spread: Vec<Vec<f32>>,
    smr: f32,
}

impl Ear {
    fn new(m: usize, sr: f32, smr_db: f32) -> Self {
        let b = bands(m);
        let hz = |k: usize| k as f32 * sr / 2.0 / m as f32;
        let mid: Vec<f32> = b.windows(2).map(|w| bark((hz(w[0]) + hz(w[1])) / 2.0)).collect();
        let floor = b
            .windows(2)
            .map(|w| {
                let q = (w[0]..w[1]).map(|k| quiet(hz(k) + hz(1) / 2.0)).fold(f32::MAX, f32::min);
                10f32.powf(q / 10.0) * 0.5 * m as f32
            })
            .collect();
        let spread = mid
            .iter()
            .map(|i| mid.iter().map(|j| 10f32.powf(-(if i > j { 11.0 * (i - j) } else { 26.0 * (j - i) }) / 10.0)).collect())
            .collect();
        Self { m, quiet: floor, spread, smr: 10f32.powf(-smr_db / 10.0) }
    }

    fn steps(&self, x: &[f32]) -> Vec<i32> {
        let b = bands(self.m);
        let e: Vec<f32> = b.windows(2).map(|w| x[w[0]..w[1]].iter().map(|v| v * v).sum()).collect();
        (0..e.len())
            .map(|i| {
                let near = self.spread[i].iter().zip(&e).map(|(s, e)| s * e).fold(0.0, f32::max);
                let allowed = (near * self.smr).max(self.quiet[i]);
                let step = (12.0 * allowed / (b[i + 1] - b[i]) as f32).sqrt();
                (4.0 * step.log2()).floor() as i32
            })
            .collect()
    }
}

/// Какие кадры писать короткими блоками: те, где звук резко начинается.
fn attacks(pcm: &[Vec<f32>], count: usize) -> Vec<bool> {
    let hops = count * 8;
    let mut e = vec![0.0f32; hops];
    for c in pcm {
        for (h, v) in e.iter_mut().enumerate() {
            let a = FRAME / 2 + h * SHORT;
            *v += (a..a + SHORT).map(|i| (c[i] - c[i - 1]).powi(2)).sum::<f32>();
        }
    }
    (0..count)
        .map(|f| {
            (f * 8..f * 8 + 8).any(|h| {
                let old = (1..=6).map(|k| if h >= k { e[h - k] } else { 0.0 }).fold(0.0, f32::max);
                e[h] > 2e-5 && e[h] > old * 6.0
            })
        })
        .collect()
}

fn forward(dct: &mut Dct, x: &[f32], at: usize, (hl, sl): (usize, &[f32]), (hr, sr): (usize, &[f32]), u: &mut [f32]) {
    let m = u.len();
    let win = |p: usize| -> f32 {
        let (a, b) = (m / 2 - hl, m + m / 2 - hr);
        if p < a {
            0.0
        } else if p < a + 2 * hl {
            sl[p - a]
        } else if p < b {
            1.0
        } else if p < b + 2 * hr {
            sr[2 * hr - 1 - (p - b)]
        } else {
            0.0
        }
    };
    let w: Vec<f32> = (0..2 * m)
        .map(|p| {
            let g = win(p);
            if g == 0.0 { 0.0 } else { x[at + p - m / 2] * g }
        })
        .collect();
    let h = m / 2;
    for n in 0..h {
        u[n] = -w[3 * h - 1 - n] - w[3 * h + n];
        u[h + n] = w[n] - w[m - 1 - n];
    }
    dct.run(u);
}

/// `pcm`: один или два канала. `smr` в децибелах: чем больше, тем точнее (24 почти не отличить).
pub fn encode(pcm: &[Vec<f32>], sr: f32, smr: f32) -> Vec<u8> {
    let frames = pcm[0].len();
    let count = frames.div_ceil(FRAME);
    let pad = FRAME / 2;
    let place = |f: &dyn Fn(usize) -> f32| {
        let mut v = vec![0.0f32; count * FRAME + 2 * pad];
        for i in 0..frames {
            v[pad + i] = f(i);
        }
        v
    };
    let x: Vec<Vec<f32>> = if pcm.len() == 2 {
        vec![place(&|i| (pcm[0][i] + pcm[1][i]) * 0.5), place(&|i| (pcm[0][i] - pcm[1][i]) * 0.5)]
    } else {
        vec![place(&|i| pcm[0][i])]
    };
    let short = attacks(&x, count);
    let mut w = Writer::new();
    let mut flag = FLAG_START;
    let mut chans: Vec<Channel> = x.iter().map(|_| Channel::default()).collect();
    let (mut long, mut small) = (Dct::new(FRAME), Dct::new(SHORT));
    let (wide, thin) = (slope(FRAME / 2), slope(SHORT / 2));
    let edge = |h: usize| (h, if h == FRAME / 2 { &wide[..] } else { &thin[..] });
    let ears = [Ear::new(FRAME, sr, smr), Ear::new(SHORT, sr, smr)];
    let mut u = [0.0f32; FRAME];
    let mut q = [0i32; FRAME];
    w.bit(&mut flag[0], short[0]);
    for f in 0..count {
        let now = short[f];
        let next = f + 1 < count && w.bit(&mut flag[now as usize], short[f + 1]);
        let was = f > 0 && short[f - 1];
        let m = if now { SHORT } else { FRAME };
        for b in 0..FRAME / m {
            let hl = if b > 0 { SHORT / 2 } else { overlap(was, now) };
            let hr = if (b + 1) * m < FRAME { SHORT / 2 } else { overlap(now, next) };
            let specs: Vec<Vec<f32>> = x
                .iter()
                .map(|c| {
                    forward(if now { &mut small } else { &mut long }, c, pad + f * FRAME + b * m, edge(hl), edge(hr), &mut u[..m]);
                    u[..m].to_vec()
                })
                .collect();
            let ear = &ears[now as usize];
            let mut steps: Vec<Vec<i32>> = specs.iter().map(|s| ear.steps(s)).collect();
            if steps.len() == 2 {
                // Шум одного канала на 18 дБ ниже шума другого уже ничего не меняет: точнее писать незачем.
                for i in 0..steps[0].len() {
                    let (a, b) = (steps[0][i], steps[1][i]);
                    steps[0][i] = a.max(b - 12);
                    steps[1][i] = b.max(a - 12);
                }
            }
            for (c, ch) in chans.iter_mut().enumerate() {
                let e = bands(m);
                let mut sf = [SAME; 50];
                let mut top = 0;
                for i in 0..e.len() - 1 {
                    let s = 1.0 / step(steps[c][i]);
                    let mut any = false;
                    for k in e[i]..e[i + 1] {
                        let v = specs[c][k] * s;
                        q[k] = (v.abs() + 0.44).floor() as i32 * if v < 0.0 { -1 } else { 1 };
                        any |= q[k] != 0;
                    }
                    if any {
                        sf[i] = steps[c][i];
                        top = i + 1;
                    }
                }
                ch.block(&mut w, &mut top, &mut sf, &mut q[..m]);
            }
        }
    }
    w.finish()
}
