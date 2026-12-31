//! Сжатие записей живых инструментов: MDCT, шаг квантования по полосам, адаптивное двоичное кодирование.
//! Здесь всё, что нужно для чтения. Кодировщик живёт отдельно, в `tools/soundbank`.
use std::f32::consts::PI;

/// Отсчётов в кадре. Кадр состоит из одного длинного блока или восьми коротких.
pub const FRAME: usize = 1024;
pub const SHORT: usize = 128;

pub const LONG_BANDS: [usize; 50] = [
    0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 48, 56, 64, 72, 80, 88, 96, 108, 120, 132, 144, 160, 176, 196, 216, 240, 264, 292, 320, 352, 384,
    416, 448, 480, 512, 544, 576, 608, 640, 672, 704, 736, 768, 800, 832, 864, 896, 928, 1024,
];
pub const SHORT_BANDS: [usize; 15] = [0, 4, 8, 12, 16, 20, 28, 36, 44, 56, 68, 80, 96, 112, 128];

pub fn bands(m: usize) -> &'static [usize] {
    if m == FRAME { &LONG_BANDS } else { &SHORT_BANDS }
}

/// Полоса пустая, её шаг не важен: пишется самое короткое значение.
pub const SAME: i32 = i32::MIN;

/// Шаг квантования: каждая единица меняет его на 1,5 дБ.
pub fn step(sf: i32) -> f32 {
    2f32.powf(sf as f32 * 0.25)
}

/// Преобразование между звуком и спектром (DCT-IV через быстрое преобразование Фурье).
pub struct Dct {
    m: usize,
    tw: Vec<(f32, f32)>,
    fft: Vec<(f32, f32)>,
    buf: Vec<(f32, f32)>,
}

impl Dct {
    pub fn new(m: usize) -> Self {
        let h = m / 2;
        let unit = |a: f32| (a.cos(), a.sin());
        Self {
            m,
            tw: (0..h).map(|n| unit(-PI * (4 * n + 1) as f32 / (4 * m) as f32)).collect(),
            fft: (0..h / 2).map(|n| unit(-2.0 * PI * n as f32 / h as f32)).collect(),
            buf: vec![(0.0, 0.0); h],
        }
    }

    /// Обратно само себе: два вызова подряд возвращают исходные данные.
    pub fn run(&mut self, x: &mut [f32]) {
        let (m, h) = (self.m, self.m / 2);
        let mul = |a: (f32, f32), b: (f32, f32)| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
        let bits = h.trailing_zeros();
        for n in 0..h {
            let j = n.reverse_bits() >> (usize::BITS - bits);
            self.buf[j] = mul((x[2 * n], x[m - 1 - 2 * n]), self.tw[n]);
        }
        let mut len = 2;
        while len <= h {
            let (half, stride) = (len / 2, h / len);
            for block in self.buf.chunks_exact_mut(len) {
                let (a, b) = block.split_at_mut(half);
                for k in 0..half {
                    let t = mul(b[k], self.fft[k * stride]);
                    let u = a[k];
                    a[k] = (u.0 + t.0, u.1 + t.1);
                    b[k] = (u.0 - t.0, u.1 - t.1);
                }
            }
            len *= 2;
        }
        let g = (2.0 / m as f32).sqrt();
        for k in 0..h {
            let y = mul(self.buf[k], self.tw[k]);
            x[2 * k] = y.0 * g;
            x[m - 1 - 2 * k] = -y.1 * g;
        }
    }
}

/// Нарастающая половина окна длиной `2 * h`.
pub fn slope(h: usize) -> Vec<f32> {
    (0..2 * h)
        .map(|i| {
            let s = ((i as f32 + 0.5) / (4 * h) as f32 * PI).sin();
            (PI * 0.5 * s * s).sin()
        })
        .collect()
}

/// Вероятность нуля: среднее быстрой и медленной оценки.
#[derive(Clone, Copy)]
pub struct Prob(u16, u16);

impl Prob {
    const NEW: Prob = Prob(1 << 14, 1 << 14);
    pub fn get(&self) -> u32 {
        ((self.0 as u32 + self.1 as u32) >> 1).clamp(64, 32768 - 64)
    }
    pub fn learn(&mut self, bit: bool) {
        if bit {
            self.0 -= self.0 >> 4;
            self.1 -= self.1 >> 7;
        } else {
            self.0 += (32767 - self.0) >> 4;
            self.1 += (32767 - self.1) >> 7;
        }
    }
}

/// Одно и то же описание формата работает и на запись, и на чтение:
/// при записи `bit` кладёт переданный бит, при чтении возвращает прочитанный.
pub trait Coder {
    fn bit(&mut self, p: &mut Prob, bit: bool) -> bool;
    fn raw(&mut self, bit: bool) -> bool;
}

/// Читающая сторона.
pub struct Reader<'a> {
    d: &'a [u8],
    at: usize,
    range: u32,
    code: u32,
}

impl<'a> Reader<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        let mut r = Self { d, at: 0, range: u32::MAX, code: 0 };
        for _ in 0..5 {
            r.code = r.code << 8 | r.next();
        }
        r
    }
    fn next(&mut self) -> u32 {
        let b = self.d.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        b as u32
    }
    fn norm(&mut self) {
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.code = self.code << 8 | self.next();
        }
    }
}

impl Coder for Reader<'_> {
    #[inline]
    fn bit(&mut self, p: &mut Prob, _: bool) -> bool {
        let bound = (self.range >> 15) * p.get();
        let bit = self.code >= bound;
        if bit {
            self.code -= bound;
            self.range -= bound;
        } else {
            self.range = bound;
        }
        p.learn(bit);
        self.norm();
        bit
    }
    #[inline]
    fn raw(&mut self, _: bool) -> bool {
        self.range >>= 1;
        let bit = self.code >= self.range;
        if bit {
            self.code -= self.range;
        }
        self.norm();
        bit
    }
}

const CLASSES: usize = 13;
const UNARY: usize = 15;
/// Сколько младших бит числа пишется отдельно: крупные числа иначе были бы слишком длинными.
const SHIFT: [u32; CLASSES] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 3, 4];

fn class(n: u32) -> usize {
    match n {
        0..=4 => n as usize,
        5..=6 => 5,
        7..=9 => 6,
        10..=14 => 7,
        15..=24 => 8,
        25..=44 => 9,
        45..=90 => 10,
        91..=200 => 11,
        _ => 12,
    }
}

/// Память одного канала: что было в прошлом блоке и чему научились вероятности.
pub struct Channel {
    long: Hist,
    short: Hist,
    mag: Vec<[Prob; UNARY]>,
    low: [Prob; CLASSES],
    sf: [[Prob; 3]; 3],
    sf_len: [Prob; 24],
    top: [Prob; 64],
    top_same: Prob,
}

struct Hist {
    mag: Vec<u32>,
    sf: Vec<i32>,
    top: usize,
}

impl Hist {
    fn new(m: usize) -> Self {
        Self { mag: vec![0; m + 2], sf: vec![-30; bands(m).len() - 1], top: 0 }
    }
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            long: Hist::new(FRAME),
            short: Hist::new(SHORT),
            mag: vec![[Prob::NEW; UNARY]; CLASSES * 3],
            low: [Prob::NEW; CLASSES],
            sf: [[Prob::NEW; 3]; 3],
            sf_len: [Prob::NEW; 24],
            top: [Prob::NEW; 64],
            top_same: Prob::NEW,
        }
    }
}

impl Channel {
    /// Один блок: сколько полос занято, шаги полос, сами числа. `q.len()` задаёт размер блока.
    pub fn block<C: Coder>(&mut self, c: &mut C, top: &mut usize, sf: &mut [i32], q: &mut [i32]) {
        let m = q.len();
        let b = bands(m);
        let h = if m == FRAME { &mut self.long } else { &mut self.short };
        if !c.bit(&mut self.top_same, *top != h.top) {
            *top = h.top;
        } else {
            let mut node = 1;
            for i in (0..6).rev() {
                node = node << 1 | c.bit(&mut self.top[node], *top >> i & 1 == 1) as usize;
            }
            *top = (node - 64).min(b.len() - 1);
        }
        h.top = *top;
        let mut last = 0;
        for i in 0..*top {
            // Полоса обычно меняется так же, как соседняя, поэтому пишется только поправка.
            let want = h.sf[i] + last / 2;
            let d = if sf[i] == SAME { 0 } else { sf[i] - want };
            let ctx = &mut self.sf[(last.unsigned_abs() as usize).min(2)];
            let mut v = 0;
            if c.bit(&mut ctx[0], d != 0) {
                let neg = c.bit(&mut ctx[1], d < 0);
                v = 1;
                while v < 120 && c.bit(&mut self.sf_len[(v as usize - 1).min(23)], v < d.abs()) {
                    v += 1;
                }
                if neg {
                    v = -v;
                }
            }
            sf[i] = want + v;
            last = sf[i] - h.sf[i];
            h.sf[i] = sf[i];
        }
        let end = b[*top];
        let (mut a1, mut a2) = (0u32, 0u32);
        // Старые значения нужны соседу справа, поэтому запись идёт с задержкой.
        let mut left = 0;
        let zone = if m == FRAME { [24, 200] } else { [6, 40] };
        for k in 0..end {
            let n = 2 * a1 + a2 + 2 * h.mag[k] + left + h.mag[k + 1];
            let cl = class(n);
            let z = (k >= zone[0]) as usize + (k >= zone[1]) as usize;
            let sh = SHIFT[cl];
            let mag = q[k].unsigned_abs();
            let want = (mag >> sh) as usize;
            let p = &mut self.mag[cl * 3 + z];
            let mut u = 0;
            while u < UNARY && c.bit(&mut p[u], u < want) {
                u += 1;
            }
            let mut hi = u as u32;
            if u == UNARY {
                hi += golomb(c, (want as u32).wrapping_sub(UNARY as u32));
            }
            let mut lo = 0;
            for i in (0..sh).rev() {
                let bit = mag >> i & 1 == 1;
                let got = if i + 1 == sh { c.bit(&mut self.low[cl], bit) } else { c.raw(bit) };
                lo = lo << 1 | got as u32;
            }
            let mag = hi << sh | lo;
            let neg = mag != 0 && c.raw(q[k] < 0);
            q[k] = if neg { -(mag as i32) } else { mag as i32 };
            left = h.mag[k];
            h.mag[k] = mag;
            a2 = a1;
            a1 = mag;
        }
        for v in &mut q[end..] {
            *v = 0;
        }
        for v in &mut h.mag[end..] {
            *v = 0;
        }
    }
}

fn golomb<C: Coder>(c: &mut C, v: u32) -> u32 {
    let v = v.wrapping_add(1);
    let len = 31 - v.max(1).leading_zeros();
    let mut n = 0;
    while n < 20 && c.raw(n < len) {
        n += 1;
    }
    let mut out = 1u32;
    for i in (0..n).rev() {
        out = out << 1 | c.raw(v >> i & 1 == 1) as u32;
    }
    out - 1
}

/// Собирает звук из блоков: каждый накладывается на соседей плавным краем.
pub struct Synth {
    long: Dct,
    short: Dct,
    wide: Vec<f32>,
    narrow: Vec<f32>,
}

impl Synth {
    pub fn new() -> Self {
        Self { long: Dct::new(FRAME), short: Dct::new(SHORT), wide: slope(FRAME / 2), narrow: slope(SHORT / 2) }
    }

    /// Прибавляет блок, который начинается в `at`. `hl` и `hr`: половина ширины краёв слева и справа.
    fn add(&mut self, x: &mut [f32], out: &mut [f32], at: usize, hl: usize, hr: usize) {
        let m = x.len();
        if m == FRAME { self.long.run(x) } else { self.short.run(x) }
        let (v1, v2) = x.split_at(m / 2);
        let w = |h: usize| if h == FRAME / 2 { &self.wide } else { &self.narrow };
        // Левый край: от at - hl до at + hl.
        let wl = w(hl);
        for i in 0..2 * hl {
            let p = m / 2 - hl + i;
            let y = if p < m / 2 { v2[p] } else { -v2[m - 1 - p] };
            out[at + i - hl] += y * wl[i];
        }
        let raw = |p: usize| {
            if p < m {
                -v2[m - 1 - p]
            } else if p < m + m / 2 {
                -v1[m + m / 2 - 1 - p]
            } else {
                -v1[p - m - m / 2]
            }
        };
        for p in m / 2 + hl..m + m / 2 - hr {
            out[at + p - m / 2] += raw(p);
        }
        let wr = w(hr);
        for i in 0..2 * hr {
            let p = m + m / 2 - hr + i;
            out[at + p - m / 2] += raw(p) * wr[2 * hr - 1 - i];
        }
    }
}

/// Половина ширины края между двумя кадрами.
pub fn overlap(a_short: bool, b_short: bool) -> usize {
    if a_short || b_short { SHORT / 2 } else { FRAME / 2 }
}

/// Читает сжатую запись. Каналы чередуются: левый, правый, левый...
pub fn decode(d: &[u8], frames: usize, ch: usize) -> Vec<i16> {
    let count = frames.div_ceil(FRAME);
    let mut r = Reader::new(d);
    let mut chans: Vec<Channel> = (0..ch).map(|_| Channel::default()).collect();
    let mut flag = [Prob::NEW; 2];
    // Звук сдвинут на половину края, чтобы первому блоку было куда лечь.
    let pad = FRAME / 2;
    let mut pcm = vec![vec![0.0f32; count * FRAME + 2 * pad]; ch];
    let mut syn = Synth::new();
    let mut q = [0i32; FRAME];
    let mut x = [0f32; FRAME];
    let (mut was, mut now) = (false, r.bit(&mut flag[0], false));
    for f in 0..count {
        // О размере следующего кадра надо знать заранее: от него зависит правый край.
        let next = f + 1 < count && r.bit(&mut flag[now as usize], false);
        let m = if now { SHORT } else { FRAME };
        for b in 0..FRAME / m {
            let hl = if b > 0 { SHORT / 2 } else { overlap(was, now) };
            let hr = if (b + 1) * m < FRAME { SHORT / 2 } else { overlap(now, next) };
            for (c, out) in chans.iter_mut().zip(&mut pcm) {
                let (mut top, mut sf) = (0, [0i32; 50]);
                c.block(&mut r, &mut top, &mut sf, &mut q[..m]);
                let e = bands(m);
                x[..m].fill(0.0);
                for i in 0..top {
                    let s = step(sf[i]);
                    for k in e[i]..e[i + 1] {
                        x[k] = q[k] as f32 * s;
                    }
                }
                if top > 0 {
                    syn.add(&mut x[..m], out, pad + f * FRAME + b * m, hl, hr);
                }
            }
        }
        (was, now) = (now, next);
    }
    let mut out = Vec::with_capacity(frames * ch);
    let int = |v: f32| (v * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
    for i in pad..pad + frames {
        if ch == 2 {
            let (m, s) = (pcm[0][i], pcm[1][i]);
            out.push(int(m + s));
            out.push(int(m - s));
        } else {
            out.push(int(pcm[0][i]));
        }
    }
    out
}

pub const FLAG_START: [Prob; 2] = [Prob::NEW; 2];
