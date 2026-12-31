//! Подготовка записей: обрезка, строй, петли, громкость.
use crate::read::Pcm;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    /// Звук сам затухает (пианино, гитара). Число: предел длины в секундах.
    Ring(f32),
    /// Звук тянется, пока держат клавишу: нужна петля.
    Hold,
    /// Короткий удар или отрывистая нота.
    Hit(f32),
}

pub struct Done {
    pub pcm: Pcm,
    pub a: usize,
    pub b: usize,
    /// Громкость на слух, линейная.
    pub loud: f32,
    /// Насколько хорошо сошлась петля, 1 = идеально.
    pub fit: f32,
}

/// Фильтр второго порядка.
struct Biquad([f32; 5], [f32; 4]);

impl Biquad {
    fn new(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Self([b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0], [0.0; 4])
    }
    fn high_pass(f: f32, sr: f32) -> Self {
        let (s, c) = (TAU * f / sr).sin_cos();
        let al = s / 1.414;
        Self::new((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al)
    }
    fn low_pass(f: f32, sr: f32) -> Self {
        let (s, c) = (TAU * (f / sr).min(0.45)).sin_cos();
        let al = s / 1.414;
        Self::new((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al)
    }
    fn peak(f: f32, db: f32, q: f32, sr: f32) -> Self {
        let (s, c) = (TAU * f / sr).sin_cos();
        let (al, a) = (s / (2.0 * q), 10f32.powf(db / 40.0));
        Self::new(1.0 + al * a, -2.0 * c, 1.0 - al * a, 1.0 + al / a, -2.0 * c, 1.0 - al / a)
    }
    fn run(&mut self, x: f32) -> f32 {
        let (k, z) = (&self.0, &mut self.1);
        let y = k[0] * x + k[1] * z[0] + k[2] * z[1] - k[3] * z[2] - k[4] * z[3];
        *z = [x, z[0], y, z[2]];
        y
    }
    fn all(mut self, v: &[f32]) -> Vec<f32> {
        v.iter().map(|x| self.run(*x)).collect()
    }
}

pub fn mono(p: &Pcm) -> Vec<f32> {
    if p.ch.len() == 1 { p.ch[0].clone() } else { p.ch[0].iter().zip(&p.ch[1]).map(|(a, b)| (a + b) * 0.5).collect() }
}

/// Громкость кусочками по 10 мс, окно 50 мс.
fn envelope(p: &Pcm) -> (Vec<f32>, usize) {
    let hop = (p.sr * 0.01) as usize;
    let n = p.len() / hop;
    let e: Vec<f32> = (0..n).map(|i| p.ch.iter().map(|c| c[i * hop..(i + 1) * hop].iter().map(|v| v * v).sum::<f32>()).sum::<f32>()).collect();
    let k = (hop * p.ch.len()) as f32;
    let v = (0..n)
        .map(|i| {
            let w = &e[i.saturating_sub(2)..(i + 3).min(n)];
            (w.iter().sum::<f32>() / (w.len() as f32 * k)).sqrt()
        })
        .collect();
    (v, hop)
}

fn cut(p: &mut Pcm, from: usize, to: usize) {
    for c in &mut p.ch {
        c.truncate(to);
        c.drain(..from.min(c.len()));
    }
}

/// Убирает тишину в начале, гул ниже слышимого и лишнюю стереопару у моно-записей.
pub fn clean(p: &mut Pcm, shape: Shape, low: f32) -> usize {
    if p.ch.len() == 2 {
        let pk = p.ch[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let diff = p.ch[0].iter().zip(&p.ch[1]).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        if diff < pk * 0.002 {
            p.ch.pop();
        }
    }
    let sr = p.sr;
    for c in &mut p.ch {
        *c = Biquad::high_pass(low, sr).all(c);
    }
    let pk = p.ch.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
    let level = pk * if shape == Shape::Hold { 0.03 } else { 0.012 };
    let first = p.ch.iter().filter_map(|c| c.iter().position(|v| v.abs() > level)).min().unwrap_or(0);
    let lead = (sr * 0.002) as usize;
    let len = p.len();
    // Всё, что дальше предела, в банк не попадёт: незачем и пересчитывать.
    let len = match shape {
        Shape::Ring(max) | Shape::Hit(max) => len.min(first + ((max + 0.3) * sr) as usize),
        Shape::Hold => len.min(first + (12.0 * sr) as usize),
    };
    cut(p, first.saturating_sub(lead), len);
    for c in &mut p.ch {
        for (i, v) in c.iter_mut().take(lead).enumerate() {
            *v *= 0.5 - 0.5 * (PI * i as f32 / lead as f32).cos();
        }
    }
    first.saturating_sub(lead)
}

/// Продлевает затухающую ноту: повторяет петлю авторов и приглушает её, как задумано.
pub fn unroll(p: &mut Pcm, (a, b): (usize, usize), hold: f32, fall: f32, floor: f32, max: f32) {
    let n = (max * p.sr) as usize;
    if b <= a + 8 || b > p.len() || p.len() >= n {
        return;
    }
    for c in &mut p.ch {
        c.truncate(b);
        while c.len() < n {
            c.push(c[c.len() - (b - a)]);
        }
        for (i, v) in c.iter_mut().enumerate() {
            let db = ((i as f32 / p.sr - hold).max(0.0) * fall).min(floor);
            *v *= 10f32.powf(-db / 20.0);
        }
    }
}

/// Насколько звук повторяет сам себя со сдвигом `lag`.
fn repeat(x: &[f32], at: usize, n: usize, lag: usize) -> f32 {
    let (a, b) = (&x[at..at + n], &x[at + lag..at + lag + n]);
    let (mut s, mut e) = (0.0f32, 1e-12f32);
    for (p, q) in a.iter().zip(b) {
        s += p * q;
        e += p * p + q * q;
    }
    2.0 * s / e
}

/// Высота ноты вслепую, в полутонах MIDI.
pub fn guess(p: &Pcm, shape: Shape) -> Option<f32> {
    let m = Biquad::low_pass(2500.0, p.sr).all(&mono(p));
    let at = (p.sr * if shape == Shape::Hold { 0.5 } else { 0.08 }) as usize;
    let (lo, hi) = ((p.sr / 2400.0) as usize, (p.sr / 26.0) as usize);
    let at = at.min(m.len().saturating_sub(hi * 2 + 8));
    let n = 4096.min(m.len().saturating_sub(at + hi + 2));
    if n < 1000 {
        return None;
    }
    let c: Vec<f32> = (lo..=hi).map(|l| repeat(&m, at, n, l)).collect();
    // Пропускаем спад у нулевого сдвига, потом берём первый сильный пик.
    let start = c.iter().position(|v| *v < 0.3)?;
    let top = c[start..].iter().cloned().fold(0.0, f32::max);
    if top < 0.5 {
        return None;
    }
    let i = (start.max(1)..c.len() - 1).find(|&i| c[i] > top * 0.92 && c[i] >= c[i - 1] && c[i] >= c[i + 1])?;
    Some(69.0 + 12.0 * (p.sr / (lo + i) as f32 / 440.0).log2())
}

/// Самый громкий тон в полосе частот. Нужен литаврам: у них нет ровного ряда обертонов.
pub fn strongest(p: &Pcm, lo: f32, hi: f32) -> Option<f32> {
    let m = mono(p);
    let at = ((p.sr * 0.12) as usize).min(m.len() / 3);
    let x = &m[at..(at + (p.sr * 1.2) as usize).min(m.len())];
    let power = |hz: f32| {
        let k = 2.0 * (TAU * hz / p.sr).cos();
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for (i, v) in x.iter().enumerate() {
            let win = (PI * i as f32 / x.len() as f32).sin();
            (a, b) = (v * win + k * a - b, a);
        }
        (a * a + b * b - k * a * b, hz)
    };
    let scan = |lo: f32, hi: f32| (0..((hi / lo).ln() / 0.003) as usize).map(|i| power(lo * (0.003 * i as f32).exp())).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, lo));
    let mut best = scan(lo, hi);
    // Квинта над основным тоном у литавр часто громче его самого.
    if best.1 / 1.5 > lo {
        let under = scan(best.1 / 1.56, best.1 / 1.44);
        if under.0 > best.0 * 0.06 {
            best = under;
        }
    }
    (best.0 > 0.0).then(|| 69.0 + 12.0 * (best.1 / 440.0).log2())
}

/// Точное отклонение от ноты `key` в полутонах. Смотрит на много периодов сразу.
pub fn tune(p: &Pcm, key: f32, shape: Shape) -> Option<f32> {
    let hz = 440.0 * 2f32.powf((key - 69.0) / 12.0);
    let period = p.sr / hz;
    let m = Biquad::low_pass(hz * 5.0, p.sr).all(&mono(p));
    let m = Biquad::high_pass(hz * 0.6, p.sr).all(&m);
    let many = (1800.0 / period).ceil().max(2.0);
    let n = 4096.max((period * 3.0) as usize);
    let reach = (period * many * 1.06) as usize + 4;
    let (from, to) = match shape {
        Shape::Hold => (0.4, 2.4),
        _ => (0.06, 0.9),
    };
    let mut got = vec![];
    for w in 0..8 {
        let at = ((from + (to - from) * w as f32 / 8.0) * p.sr) as usize;
        if at + n + reach + 2 > m.len() {
            break;
        }
        // Сначала один период, чтобы не ошибиться на целое колебание, потом много.
        let mut best = period;
        for k in [1.0, (many / 6.0).ceil().max(1.0), many] {
            let mid = best * k;
            let wide = if k == 1.0 { mid * 0.035 } else { best * 0.45 }.max(1.5);
            let r: Vec<usize> = ((mid - wide).max(2.0) as usize..=(mid + wide) as usize + 1).collect();
            let v: Vec<f32> = r.iter().map(|l| repeat(&m, at, n, *l)).collect();
            let i = (0..v.len()).max_by(|a, b| v[*a].total_cmp(&v[*b])).unwrap_or(0);
            if v[i] < 0.4 {
                break;
            }
            let off = if i > 0 && i + 1 < v.len() {
                (0.5 * (v[i - 1] - v[i + 1]) / (v[i - 1] - 2.0 * v[i] + v[i + 1] - 1e-12)).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            best = (r[i] as f32 + off) / k;
            if k == many {
                got.push(12.0 * (period / best).log2());
            }
        }
    }
    if got.is_empty() {
        return None;
    }
    got.sort_by(f32::total_cmp);
    Some(got[got.len() / 2])
}

/// Уменьшает частоту до 44,1 кГц: выше 20 кГц всё равно никто не слышит.
pub fn resample(p: &mut Pcm, to: f32) {
    if (p.sr - to).abs() < 1.0 {
        return;
    }
    let ratio = (p.sr / to) as f64;
    let cut = (1.0 / ratio).min(1.0) as f32 * 0.96;
    let n = (p.len() as f64 / ratio) as usize;
    const HALF: usize = 24;
    const FINE: usize = 1024;
    // Таблица фильтра: 1024 положения между отсчётами, между ними прямая.
    let table: Vec<[f32; HALF * 2]> = (0..=FINE)
        .map(|f| {
            std::array::from_fn(|k| {
                let d = k as f32 + 1.0 - HALF as f32 - f as f32 / FINE as f32;
                let sinc = if d.abs() < 1e-6 { cut } else { (PI * d * cut).sin() / (PI * d) };
                sinc * (0.5 * PI * d / HALF as f32).cos().powi(2)
            })
        })
        .collect();
    for c in &mut p.ch {
        let mut x = vec![0.0f32; HALF];
        x.append(c);
        x.resize(x.len() + HALF + 2, 0.0);
        *c = (0..n)
            .map(|i| {
                let at = i as f64 * ratio;
                let j = at as usize;
                let q = (at - j as f64) as f32 * FINE as f32;
                let (a, b) = (&table[q as usize], &table[(q as usize + 1).min(FINE)]);
                let m = q.fract();
                let w = &x[j + 1..j + 1 + HALF * 2];
                let (mut s, mut e) = (0.0f32, 0.0f32);
                for ((v, a), b) in w.iter().zip(a).zip(b) {
                    s += v * a;
                    e += v * b;
                }
                s + (e - s) * m
            })
            .collect();
    }    p.sr = to;
}

/// Делает удар плотным: как барабан на поп-записи, а не в комнате.
pub fn punch(p: &mut Pcm, kick: bool) {
    let sr = p.sr;
    for c in &mut p.ch {
        let eq = if kick { [(62.0, 7.0, 1.1), (330.0, -9.0, 0.8), (3800.0, 10.0, 0.7)] } else { [(190.0, 4.0, 1.0), (520.0, -5.0, 0.9), (5200.0, 6.0, 0.7)] };
        for (f, db, q) in eq {
            *c = Biquad::peak(f, db, q, sr).all(c);
        }
        let pk = c.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
        let tail = if kick { 0.11 } else { 0.16 };
        for (i, v) in c.iter_mut().enumerate() {
            let t = i as f32 / sr;
            let g = if t < 0.05 { 1.0 } else { (-(t - 0.05) / tail).exp() };
            *v = (*v / pk * 2.6).tanh() * g;
        }
    }
}

pub fn finish(mut p: Pcm, shape: Shape, fixed: Option<(usize, usize)>, tail: f32) -> Done {
    let (env, hop) = envelope(&p);
    let top = env.iter().cloned().fold(1e-9, f32::max);
    let (mut a, mut b, mut fit) = (0, 0, 1.0);
    let span;
    match shape {
        Shape::Ring(max) | Shape::Hit(max) => {
            let floor = top * if matches!(shape, Shape::Hit(_)) { 0.0012 } else { 0.0016 };
            let last = env.iter().rposition(|v| *v > floor).map_or(env.len(), |i| i + 1) * hop;
            let cap = (max * p.sr) as usize;
            let end = last.min(cap).min(p.len());
            let len = p.len();
            cut(&mut p, 0, end.min(len));
            let fade = if last > cap { end * 2 / 5 } else { (end / 6).min((p.sr * tail) as usize) }.max(8).min(end);
            for c in &mut p.ch {
                for i in 0..fade {
                    let x = i as f32 / fade as f32;
                    c[end - 1 - i] *= x * x * (3.0 - 2.0 * x);
                }
            }
            span = (0, ((p.sr * if matches!(shape, Shape::Hit(_)) { 0.12 } else { 0.4 }) as usize).min(end));
        }
        Shape::Hold => {
            match fixed.filter(|(a, b)| a + 64 < *b && *b <= p.len()) {
                Some((s, e)) => {
                    (a, b) = (s, e);
                    for c in &mut p.ch {
                        c.truncate(e);
                        for i in 0..32 {
                            c.push(c[s + i]);
                        }
                    }
                }
                None => (a, b, fit) = make_loop(&mut p, &env, hop),
            }
            span = (a.saturating_sub((p.sr * 0.15) as usize), b);
        }
    }
    // Громкость на слух: низ слышен слабее, поэтому весит меньше.
    let loud = {
        let mut s = 0.0f64;
        for c in &p.ch {
            let f = Biquad::high_pass(180.0, p.sr).all(c);
            let body: f64 = c[span.0..span.1].iter().map(|v| (v * v) as f64).sum();
            let ear: f64 = f[span.0..span.1].iter().map(|v| (v * v) as f64).sum();
            s += ear * 0.8 + body * 0.2;
        }
        (s / ((span.1 - span.0).max(1) * p.ch.len()) as f64).sqrt() as f32
    };
    Done { pcm: p, a, b, loud, fit }
}

/// Находит место, где звук можно незаметно замкнуть в кольцо, и сшивает его.
fn make_loop(p: &mut Pcm, env: &[f32], hop: usize) -> (usize, usize, f32) {
    let sr = p.sr;
    let mut mid: Vec<f32> = env[env.len() / 6..(env.len() * 4 / 5).max(env.len() / 6 + 1)].to_vec();
    mid.sort_by(f32::total_cmp);
    let level = mid[mid.len() / 2];
    let rise = env.iter().position(|v| *v > level * 0.75).unwrap_or(0) * hop;
    let mut s1 = env.iter().rposition(|v| *v > level * 0.55).map_or(p.len(), |i| i * hop);
    let mut s0 = rise + (sr * 0.28) as usize;
    s1 = s1.saturating_sub((sr * 0.06) as usize).min(p.len() - 2048.min(p.len() / 4));
    if s1 < s0 + (sr * 0.5) as usize {
        // Очень короткая запись: берём всё, что есть после атаки.
        s0 = rise + (sr * 0.08) as usize;
        s1 = s1.max(s0 + (sr * 0.3) as usize).min(p.len().saturating_sub(64));
    }
    // Выравниваем громкость там, где будет кольцо, иначе оно «дышит».
    let n = env.len();
    let smooth: Vec<f32> = (0..n)
        .map(|i| {
            let w = &env[i.saturating_sub(12)..(i + 13).min(n)];
            w.iter().sum::<f32>() / w.len() as f32
        })
        .collect();
    let goal = smooth[(s0 / hop).min(n - 1)].max(level * 0.6);
    let ramp = sr * 0.2;
    let gains: Vec<f32> = (0..p.len())
        .map(|i| {
            let k = ((i as f32 - (s0 as f32 - ramp)) / ramp).clamp(0.0, 1.0);
            if k == 0.0 {
                return 1.0;
            }
            let x = i as f32 / hop as f32 - 0.5;
            let j = (x.max(0.0) as usize).min(n - 1);
            let e = smooth[j] + (smooth[(j + 1).min(n - 1)] - smooth[j]) * (x - j as f32).clamp(0.0, 1.0);
            ((goal / e.max(1e-6)).clamp(0.4, 2.5)).powf(0.85 * k)
        })
        .collect();
    for c in &mut p.ch {
        c.iter_mut().zip(&gains).for_each(|(v, g)| *v *= g);
    }
    let m = mono(p);
    let d = 4;
    let small: Vec<f32> = m.chunks_exact(d).map(|c| c.iter().sum::<f32>() / d as f32).collect();
    let w = 1100.min((s1 - s0) / d / 4);
    let least = ((sr * 0.8) as usize).min((s1 - s0) * 45 / 100) / d;
    let mut pre = vec![0.0f64; small.len() + 1];
    for (i, v) in small.iter().enumerate() {
        pre[i + 1] = pre[i] + (v * v) as f64;
    }
    let (mut best, mut at) = (f32::MIN, (s0, s1));
    let last = (s1 / d).min(small.len() - 1);
    for q in 0..8 {
        let Some(e) = last.checked_sub(q * (sr * 0.045) as usize / d).filter(|e| *e > s0 / d + w + least) else { break };
        let ew = &small[e - w..e];
        let ee = pre[e] - pre[e - w];
        for s in s0 / d + w..e - least {
            let es = pre[s] - pre[s - w];
            let c: f32 = small[s - w..s].iter().zip(ew).map(|(a, b)| a * b).sum();
            let c = c / ((ee * es).sqrt() as f32 + 1e-9);
            // При равном сходстве длинное кольцо лучше короткого.
            let score = c + 0.06 * (e - s) as f32 / (last - s0 / d) as f32;
            if score > best {
                best = score;
                at = (s * d, e * d);
            }
        }
    }
    // Точная подгонка на полной частоте.
    let (s, e) = at;
    let w = 2400.min(s);
    let same = |s: usize| {
        let (a, b) = (&m[s - w..s], &m[e - w..e]);
        let (mut c, mut x, mut y) = (0.0f32, 1e-12f32, 1e-12f32);
        for (p, q) in a.iter().zip(b) {
            c += p * q;
            x += p * p;
            y += q * q;
        }
        c / (x * y).sqrt()
    };
    let s = (s.saturating_sub(6).max(w)..=s + 6).max_by(|a, b| same(*a).total_cmp(&same(*b))).unwrap_or(s);
    let fit = same(s);
    let want = if fit > 0.9 { 0.07 } else if fit > 0.7 { 0.16 } else { 0.35 };
    let xf = ((want * sr) as usize).min((e - s) * 6 / 10).min(s.saturating_sub(rise + 64)).max(16);
    let rho = fit.clamp(0.0, 1.0);
    for c in &mut p.ch {
        for i in 0..xf {
            let t = (i as f32 + 0.5) / xf as f32;
            let t = 0.5 - 0.5 * (PI * t).cos();
            let g = 1.0 / ((1.0 - t).powi(2) + t * t + 2.0 * rho * t * (1.0 - t)).sqrt();
            c[e - xf + i] = (c[e - xf + i] * (1.0 - t) + c[s - xf + i] * t) * g;
        }
        // Хвост для чтения через край кольца.
        c.truncate(e);
        for i in 0..32 {
            let v = c[s + i];
            c.push(v);
        }
    }
    (s, e, fit)
}
