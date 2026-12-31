//! Эффекты, которых нет в библиотеках: посчитаны здесь с нуля, чужих записей в них нет.
use crate::read::Pcm;
use std::f32::consts::TAU;

const SR: f32 = 44100.0;

struct Rng(u32);
impl Rng {
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
    fn bi(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

/// Фильтр переменного состояния: низ, полоса, верх.
#[derive(Default)]
struct Svf(f32, f32);
impl Svf {
    fn run(&mut self, x: f32, hz: f32, k: f32) -> (f32, f32, f32) {
        let g = (std::f32::consts::PI * (hz / SR).min(0.45)).tan();
        let a = 1.0 / (1.0 + g * (g + k));
        let v3 = x - self.1;
        let b = a * self.0 + g * a * v3;
        let l = self.1 + g * b;
        self.0 = 2.0 * b - self.0;
        self.1 = 2.0 * l - self.1;
        (l, b, x - k * b - l)
    }
}

/// Пила без резкого скрежета: сумма гармоник, пока они ниже предела.
fn saw(ph: f32, hz: f32, top: f32) -> f32 {
    let n = ((top / hz.max(20.0)) as usize).clamp(1, 40);
    (1..=n).map(|h| (TAU * ph * h as f32).sin() / h as f32).sum::<f32>() * 0.6
}

fn build(secs: f32, mut f: impl FnMut(usize, f32) -> [f32; 2]) -> Pcm {
    let n = (secs * SR) as usize;
    let mut ch = vec![Vec::with_capacity(n), Vec::with_capacity(n)];
    for i in 0..n {
        let [l, r] = f(i, i as f32 / SR);
        ch[0].push(l);
        ch[1].push(r);
    }
    Pcm { sr: SR, ch }
}

/// Начало петли в тянущихся эффектах.
const LEAD: usize = 22050;

/// Кольцо: `n` отсчётов, где конец переходит в начало без шва, и разгон перед ним.
fn ring(ch: [Vec<f32>; 2]) -> Pcm {
    let n = ch[0].len();
    Pcm { sr: SR, ch: ch.iter().map(|c| (0..LEAD + n + 64).map(|i| c[(i + n * 4 - LEAD) % n]).collect()).collect() }
}

/// Прогоняет фильтр по кольцу дважды: на втором круге у него уже нет памяти о старте.
fn around(n: usize, mut f: impl FnMut(usize) -> f32) -> Vec<f32> {
    (0..n).for_each(|i| {
        f(i);
    });
    (0..n).map(f).collect()
}

fn vinyl() -> Pcm {
    let n = (6.0 * SR) as usize;
    let mut rng = Rng(77);
    let mut ch = [0, 1].map(|_| {
        let hiss: Vec<f32> = (0..n).map(|_| rng.bi()).collect();
        let (mut a, mut b) = (Svf::default(), Svf::default());
        around(n, |i| a.run(hiss[i], 5200.0, 1.2).1 * 0.03 + b.run(hiss[(i * 7) % n], 70.0, 1.0).0 * 0.12)
    });
    // Щелчков много тихих и мало громких, как на настоящей пластинке.
    for _ in 0..260 {
        let at = (rng.unit() * n as f32) as usize;
        let amp = 0.05 + 0.55 * rng.unit().powi(6);
        let (hz, fall, pan) = (900.0 + 3800.0 * rng.unit(), 0.0002 + 0.0011 * rng.unit(), rng.unit());
        for i in 0..(fall * 9.0 * SR) as usize {
            let t = i as f32 / SR;
            let x = amp * (-t / fall).exp() * (TAU * hz * t).cos();
            ch[0][(at + i) % n] += x * (1.0 - 0.7 * pan);
            ch[1][(at + i) % n] += x * (0.3 + 0.7 * pan);
        }
    }
    ring(ch)
}

fn sea() -> Pcm {
    let n = (9.0 * SR) as usize;
    let mut rng = Rng(4242);
    ring([0.0f32, 0.11].map(|late| {
        let src: Vec<f32> = (0..n).map(|_| rng.bi()).collect();
        let (mut a, mut b) = (Svf::default(), Svf::default());
        around(n, |i| {
            let x = i as f32 / n as f32;
            // Две волны на круг, вторая слабее. Гребень набегает быстро, откатывает медленно.
            let wave = |at: f32, w: f32| {
                let d = (x - at - late * 0.2).rem_euclid(1.0);
                w * if d < 0.16 { (d / 0.16).powi(2) } else { (-(d - 0.16) * 7.5).exp() }
            };
            let s = (wave(-0.1, 1.0) + wave(0.4, 0.62)).min(1.0);
            a.run(src[i], 260.0 + 3400.0 * s, 1.3).0 * (0.10 + 0.9 * s) + b.run(src[(i + n / 3) % n], 6500.0, 1.0).2 * s * s * 0.16
        })
    }))
}

fn siren() -> Pcm {
    // Высота ходит по кругу, за круг набегает целое число колебаний, поэтому петля гладкая.
    let n = (3.2 * SR) as usize;
    let one = |shift: f32| {
        let mut f = Svf::default();
        around(n, |i| {
            let t = i as f32 / SR;
            let w = TAU / 1.6;
            let ph = 820.0 * t + 330.0 / w * (1.0 - (w * t).cos()) + shift;
            let hz = 820.0 + 330.0 * (w * t).sin();
            let x = saw(ph, hz, 9000.0);
            (f.run((x * 1.8).tanh(), 2300.0, 0.9).0) * 0.8
        })
    };
    ring([one(0.0), one(0.06)])
}

fn riser() -> Pcm {
    let len = 3.7;
    let mut rng = Rng(9001);
    let mut f: [Svf; 4] = Default::default();
    let mut ph = [0.0f32, 0.31, 0.62, 0.17];
    build(len, |_, t| {
        let x = t / len;
        let cut = 260.0 * 38f32.powf(x.powf(1.25));
        let hz = 82.4 * 2f32.powf(3.0 * x.powf(1.4));
        let mut out = [0.0; 2];
        for c in 0..2 {
            let nz = f[c].run(rng.bi(), cut, 0.35).1;
            let mut s = 0.0;
            for k in 0..2 {
                let q = c * 2 + k;
                let h = hz * [0.994, 1.007, 0.997, 1.004][q] * (1 + k) as f32;
                ph[q] = (ph[q] + h / SR).fract();
                s += saw(ph[q], h, 7000.0);
            }
            let s = f[2 + c].run(s, cut * 1.4, 0.8).0;
            out[c] = ((nz * 0.55 + s * 0.4) * 1.3).tanh() * (0.03 + 0.97 * x.powf(1.7));
        }
        out
    })
}

fn impact() -> Pcm {
    let mut rng = Rng(31337);
    let mut f: [Svf; 4] = Default::default();
    let mut ph = 0.0f32;
    build(4.0, |_, t| {
        let e = |d: f32| (-t / d).exp();
        ph += (37.0 + 105.0 * e(0.045)) / SR;
        let sub = ((TAU * ph).sin() * 2.2 * e(0.75)).tanh();
        let mut out = [0.0; 2];
        for c in 0..2 {
            let hit = f[c].run(rng.bi(), 180.0 + 7500.0 * e(0.16), 1.1).0 * e(0.28) * 1.4;
            let room = f[2 + c].run(rng.bi(), 300.0 + 900.0 * e(0.8), 1.2).0 * e(1.05) * 0.55 * (1.0 - e(0.02));
            out[c] = (sub * 0.8 + hit + room).tanh() * (t / 0.001).min(1.0);
        }
        out
    })
}

fn tape_stop() -> Pcm {
    let (steady, len) = (0.3, 1.75);
    let keys = [43.0f32, 55.0, 58.0, 62.0, 65.0];
    let mut ph = [[0.13f32, 0.7, 0.41, 0.92, 0.27], [0.55, 0.21, 0.83, 0.06, 0.48]];
    let mut f: [Svf; 2] = Default::default();
    build(len, |_, t| {
        // Мотор выключили: скорость падает сначала медленно, потом всё быстрее.
        let x = ((t - steady) / (len - steady)).max(0.0);
        let speed = (1.0 - x.powf(1.15)).max(0.0) * (1.0 + 0.004 * (TAU * 5.0 * t).sin());
        let mut out = [0.0; 2];
        for c in 0..2 {
            let mut s = 0.0;
            for (k, key) in keys.iter().enumerate() {
                let hz = 440.0 * 2f32.powf((key - 69.0) / 12.0) * speed * if c == k % 2 { 1.0025 } else { 0.9975 };
                ph[c][k] = (ph[c][k] + hz / SR).fract();
                s += saw(ph[c][k], hz, 6000.0);
            }
            out[c] = f[c].run(s * 0.35, 120.0 + 2600.0 * speed, 0.9).0.tanh() * speed.powf(0.5) * (t / 0.004).min(1.0);
        }
        out
    })
}

fn zap() -> Pcm {
    let mut ph = 0.0f32;
    build(0.5, |_, t| {
        let hz = 70.0 + 5200.0 * (-t / 0.045).exp();
        ph += hz / SR;
        let m = (TAU * ph * 1.5).sin() * 0.9 * (-t / 0.09).exp();
        let x = ((TAU * ph + m).sin() * 1.6).tanh() * (-t / 0.13).exp() * (t / 0.0006).min(1.0);
        [x, x]
    })
}

/// Звук по имени и его петля, если он тянется.
pub fn make(name: &str) -> Option<(Pcm, Option<(usize, usize)>)> {
    let held = |p: Pcm| {
        let end = p.len() - 64;
        Some((p, Some((LEAD, end))))
    };
    match name {
        "vinyl" => held(vinyl()),
        "sea" => held(sea()),
        "siren" => held(siren()),
        "riser" => Some((riser(), None)),
        "impact" => Some((impact(), None)),
        "tape" => Some((tape_stop(), None)),
        "zap" => Some((zap(), None)),
        _ => None,
    }
}
