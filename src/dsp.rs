//! Кирпичики обработки звука: шум, фильтры, огибающие, генераторы.
use std::f32::consts::PI;

#[derive(Clone, Copy)]
pub struct Rng(pub u32);

impl Rng {
    pub fn bits(&mut self) -> u32 {
        let mut x = self.0 | 1;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// 0..1
    pub fn unit(&mut self) -> f32 {
        (self.bits() >> 8) as f32 / 16_777_216.0
    }
    /// -1..1
    pub fn bi(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.bits() >> 4) as usize % n.max(1)
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }
}

/// Фильтр с переменным состоянием: стабилен при быстрых поворотах ручек.
#[derive(Clone, Copy, Default)]
pub struct Svf {
    a: f32,
    b: f32,
}

pub fn svf_g(fc: f32, sr: f32) -> f32 {
    (PI * fc.clamp(10.0, sr * 0.45) / sr).tan()
}

impl Svf {
    /// Возвращает (низ, середина, верх). `k` = 2 без подъёма, около 0.1 очень резко.
    #[inline]
    pub fn run(&mut self, x: f32, g: f32, k: f32) -> (f32, f32, f32) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let v3 = x - self.b;
        let v1 = a1 * (self.a + g * v3);
        let v2 = self.b + g * v1;
        self.a = 2.0 * v1 - self.a + 1e-20;
        self.b = 2.0 * v2 - self.b + 1e-20;
        (v2, v1, x - k * v1 - v2)
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2 + 1e-20;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
    fn set(&mut self, b: [f32; 3], a: [f32; 3]) {
        self.b0 = b[0] / a[0];
        self.b1 = b[1] / a[0];
        self.b2 = b[2] / a[0];
        self.a1 = a[1] / a[0];
        self.a2 = a[2] / a[0];
    }
    pub fn peak(&mut self, fc: f32, q: f32, db: f32, sr: f32) {
        let a = 10f32.powf(db / 40.0);
        let (s, c) = (2.0 * PI * fc.min(sr * 0.45) / sr).sin_cos();
        let al = s / (2.0 * q);
        self.set([1.0 + al * a, -2.0 * c, 1.0 - al * a], [1.0 + al / a, -2.0 * c, 1.0 - al / a]);
    }
    pub fn shelf(&mut self, fc: f32, db: f32, high: bool, sr: f32) {
        let a = 10f32.powf(db / 40.0);
        let (s, c) = (2.0 * PI * fc.min(sr * 0.45) / sr).sin_cos();
        let q = s * std::f32::consts::FRAC_1_SQRT_2 * 2.0 * a.sqrt();
        let m = if high { -1.0 } else { 1.0 };
        self.set(
            [
                a * ((a + 1.0) - m * (a - 1.0) * c + q),
                m * 2.0 * a * ((a - 1.0) - m * (a + 1.0) * c),
                a * ((a + 1.0) - m * (a - 1.0) * c - q),
            ],
            [
                (a + 1.0) + m * (a - 1.0) * c + q,
                -m * 2.0 * ((a - 1.0) + m * (a + 1.0) * c),
                (a + 1.0) + m * (a - 1.0) * c - q,
            ],
        );
    }
    pub fn highpass(&mut self, fc: f32, sr: f32) {
        let (s, c) = (2.0 * PI * fc.min(sr * 0.45) / sr).sin_cos();
        let al = s * std::f32::consts::FRAC_1_SQRT_2;
        self.set([(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al]);
    }
}

/// Коэффициент для сглаживания за время `t` секунд.
pub fn pole(t: f32, sr: f32) -> f32 {
    (-1.0 / (t.max(1e-5) * sr)).exp()
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Stage {
    #[default]
    Attack,
    Decay,
    Release,
    Off,
}

#[derive(Clone, Copy, Default)]
pub struct Adsr {
    pub level: f32,
    pub stage: Stage,
}

/// Коэффициенты огибающей, считаются один раз на блок.
#[derive(Clone, Copy)]
pub struct AdsrK {
    a: f32,
    d: f32,
    s: f32,
    r: f32,
}

impl AdsrK {
    pub fn new(a: f32, d: f32, s: f32, r: f32, sr: f32) -> Self {
        Self { a: 1.0 / (a.max(0.0005) * sr), d: pole(d * 0.3, sr), s, r: pole(r * 0.22, sr) }
    }
}

impl Adsr {
    #[inline]
    pub fn run(&mut self, k: &AdsrK) -> f32 {
        match self.stage {
            Stage::Attack => {
                self.level += k.a;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.level = k.s + (self.level - k.s) * k.d;
                if k.s < 1e-4 && self.level < 1e-4 {
                    self.stage = Stage::Off;
                }
            }
            Stage::Release => {
                self.level *= k.r;
                if self.level < 1e-4 {
                    self.level = 0.0;
                    self.stage = Stage::Off;
                }
            }
            Stage::Off => self.level = 0.0,
        }
        self.level
    }
}

#[inline]
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Генератор без цифрового призвука. Волна: 0 пила, 1 квадрат, 2 треугольник, 3 синус.
#[inline]
pub fn osc(ph: &mut f32, dt: f32, wave: u32) -> f32 {
    *ph += dt;
    if *ph >= 1.0 {
        *ph -= ph.floor();
    }
    let p = *ph;
    match wave {
        0 => 2.0 * p - 1.0 - blep(p, dt),
        1 => {
            let q = (p + 0.5).fract();
            (if p < 0.5 { 0.8 } else { -0.8 }) + 0.8 * (blep(p, dt) - blep(q, dt))
        }
        2 => 1.0 - 4.0 * (p - 0.5).abs(),
        _ => sin1(p),
    }
}

/// Быстрый синус, фаза в оборотах.
#[inline]
pub fn sin1(p: f32) -> f32 {
    let x = p - p.floor() - 0.5;
    let y = x * (8.0 - 16.0 * x.abs());
    -(y * (0.775 + 0.225 * y.abs()))
}

/// Быстрая экспонента для затуханий, x не больше нуля.
#[inline]
pub fn ex(x: f32) -> f32 {
    if x < -18.0 {
        return 0.0;
    }
    let mut y = 1.0 + x / 256.0;
    for _ in 0..8 {
        y *= y;
    }
    y
}

pub fn peak(l: &[f32], r: &[f32]) -> f32 {
    l.iter().zip(r).fold(0.0, |m, (a, b)| a.abs().max(b.abs()).max(m))
}

/// Мягкое ограничение.
#[inline]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

pub fn key_hz(key: f32) -> f32 {
    440.0 * 2f32.powf((key - 69.0) / 12.0)
}

/// Чтение из кольцевого буфера с дробной задержкой. `w` = куда писали последним.
#[inline]
pub fn tap(buf: &[f32], w: usize, delay: f32) -> f32 {
    let n = buf.len();
    let d = delay.clamp(0.0, (n - 2) as f32);
    let i = d as usize;
    let f = d - i as f32;
    // Без деления: оно в разы медленнее сравнения.
    let wrap = |k: usize| if k >= n { k - n } else { k };
    let a = buf[wrap(w + n - i)];
    let b = buf[wrap(w + n - i - 1)];
    a + (b - a) * f
}
