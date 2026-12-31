//! «Напел, и получились ноты»: ищет в записи голоса мелодию и раскладывает её по клавишам и сетке.
use crate::model::*;

/// Частота, на которой слушаем, окно и шаг: восемь тысяч хватает, голос ниже тысячи герц.
const RATE: f32 = 8000.0;
const WIN: usize = 320;
const HOP: usize = 80;
/// Самый низкий и самый высокий голос, в герцах.
const LOW: f32 = 65.0;
const HIGH: f32 = 1050.0;
/// Короче этого, в секундах, ноты не поют: это вздох, согласная или щелчок метронома.
const BRIEF: f32 = 0.075;

/// Одна спетая нота: секунды от начала записи, высота в полутонах с долями и сила.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sung {
    pub t: f32,
    pub len: f32,
    pub key: f32,
    pub vel: f32,
}

/// Что слышно в один момент: высота, если это голос, и громкость.
#[derive(Clone, Copy, Default)]
struct Frame {
    key: Option<f32>,
    loud: f32,
}

/// Переводит запись на частоту `RATE` и убирает гул и шипение.
fn listen(x: &[f32], sr: f32) -> Vec<f32> {
    let k = sr / RATE;
    let half = (k * 6.0).ceil() as i64;
    // Фильтр посчитан заранее, по 64 точки на отсчёт: длинная запись разбирается без пауз.
    const FINE: f32 = 64.0;
    let table: Vec<f32> = (0..(half as f32 * FINE) as usize + 2)
        .map(|i| {
            let d = i as f32 / FINE;
            let a = std::f32::consts::PI * d / k * 0.8;
            let g = if a < 1e-6 { 1.0 } else { a.sin() / a };
            g * (0.5 + 0.5 * (std::f32::consts::PI * (d / half as f32).min(1.0)).cos())
        })
        .collect();
    let mut v: Vec<f32> = (0..(x.len() as f32 / k) as usize)
        .map(|i| {
            let p = i as f64 * k as f64;
            let (mut s, mut w) = (0.0f32, 0.0f32);
            for j in (p as i64 - half).max(0)..(p as i64 + half).min(x.len() as i64) {
                let g = table[(((j as f64 - p).abs() as f32 * FINE).round() as usize).min(table.len() - 1)];
                s += x[j as usize] * g;
                w += g;
            }
            if w.abs() > 1e-6 { s / w } else { 0.0 }
        })
        .collect();
    // Гул ниже голоса мешает искать высоту.
    let (mut a, mut b) = (0.0f32, 0.0f32);
    let c = 1.0 - (-std::f32::consts::TAU * 55.0 / RATE).exp();
    for y in &mut v {
        a += (*y - a) * c;
        let h = *y - a;
        b += (h - b) * c;
        *y = h - b;
    }
    v
}

/// Высота в одном окне. Способ YIN: ищем сдвиг, при котором волна повторяет сама себя.
fn pitch(v: &[f32]) -> Option<f32> {
    let (lo, hi) = ((RATE / HIGH) as usize, (RATE / LOW) as usize + 1);
    let mut d = vec![1.0f32; hi + 2];
    let mut sum = 0.0f32;
    for lag in 1..hi + 2 {
        let s: f32 = v[..WIN].iter().zip(&v[lag..]).map(|(a, b)| (a - b) * (a - b)).sum();
        sum += s;
        d[lag] = if sum > 0.0 { s * lag as f32 / sum } else { 1.0 };
    }
    let mut lag = (lo..hi).find(|i| d[*i] < 0.15).or_else(|| {
        let best = (lo..hi).min_by(|a, b| d[*a].total_cmp(&d[*b]))?;
        (d[best] < 0.3).then_some(best)
    })?;
    while lag + 1 < hi && d[lag + 1] < d[lag] {
        lag += 1;
    }
    let (a, b, c) = (d[lag - 1], d[lag], d[lag + 1]);
    let den = a - 2.0 * b + c;
    let off = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-1.0, 1.0) } else { 0.0 };
    Some(69.0 + 12.0 * (RATE / (lag as f32 + off) / 440.0).log2())
}

fn middle(v: &mut [f32]) -> f32 {
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// Делит запись на окна и слушает каждое.
fn frames(x: &[f32], sr: f32) -> Vec<Frame> {
    let v = listen(x, sr);
    let need = WIN + (RATE / LOW) as usize + 3;
    let mut f: Vec<Frame> = (0..v.len().saturating_sub(need) / HOP)
        .map(|i| {
            let w = &v[i * HOP..i * HOP + need];
            Frame { key: None, loud: (w[..WIN].iter().map(|x| x * x).sum::<f32>() / WIN as f32).sqrt() }
        })
        .collect();
    // Порог тишины свой у каждой записи: чуть выше шума комнаты и заметно ниже голоса.
    let mut all: Vec<f32> = f.iter().map(|x| x.loud).collect();
    if all.is_empty() {
        return f;
    }
    all.sort_by(f32::total_cmp);
    let (room, voice) = (all[all.len() / 10], all[all.len() * 95 / 100]);
    let gate = (voice * 0.08).max(room * 2.0).min(voice * 0.4).max(6e-4);
    // Высоту ищут четыре потока сразу: песня на три минуты разбирается за секунду.
    let share = f.len() / 4 + 1;
    let v = &v;
    std::thread::scope(|s| {
        for (k, part) in f.chunks_mut(share).enumerate() {
            s.spawn(move || {
                for (i, x) in part.iter_mut().enumerate().filter(|x| x.1.loud > gate) {
                    let at = (k * share + i) * HOP;
                    x.key = pitch(&v[at..at + need]);
                }
            });
        }
    });
    // Одинокие скачки на октаву это ошибки слуха, а не ноты.
    let raw: Vec<Option<f32>> = f.iter().map(|x| x.key).collect();
    for i in 0..f.len() {
        let mut near: Vec<f32> = raw[i.saturating_sub(3)..(i + 4).min(raw.len())].iter().flatten().copied().collect();
        f[i].key = raw[i].filter(|_| near.len() >= 4).map(|_| middle(&mut near));
    }
    f
}

/// Находит ноты: голос начался, высота встала на новое место или слог повторился.
pub fn sung(x: &[f32], sr: f32) -> Vec<Sung> {
    let f = frames(x, sr);
    let dt = HOP as f32 / RATE;
    let mut out: Vec<Sung> = vec![];
    let mut i = 0;
    while i < f.len() {
        if f[i].key.is_none() {
            i += 1;
            continue;
        }
        let end = (i..f.len()).find(|k| f[*k].key.is_none()).unwrap_or(f.len());
        phrase(&f, i, end, &mut out);
        i = end;
    }
    let brief = (BRIEF / dt) as usize;
    out.retain(|n| n.len / dt + 0.5 > brief as f32);
    // Сила: самая громкая нота звучит в полную, тихие тише.
    let top = out.iter().map(|n| n.vel).fold(1e-6, f32::max);
    out.iter_mut().for_each(|n| n.vel = 0.5 + 0.4 * (n.vel / top).sqrt());
    out
}

/// Режет один непрерывный кусок голоса на ноты.
fn phrase(f: &[Frame], from: usize, to: usize, out: &mut Vec<Sung>) {
    let dt = HOP as f32 / RATE;
    let key = |i: usize| f[i].key.unwrap_or(0.0);
    let mut cuts = vec![from];
    // Провал громкости между двумя слогами на одной ноте: «да-да-да».
    for i in from + 4..to.saturating_sub(4) {
        let low = f[i].loud;
        if (i - 3..=i + 3).any(|k| f[k].loud < low) {
            continue;
        }
        let side = |r: std::ops::Range<usize>| r.map(|k| f[k].loud).fold(0.0, f32::max);
        let (a, b) = (side(i.saturating_sub(12).max(from)..i), side(i..(i + 12).min(to)));
        if low < a.min(b) * 0.55 {
            cuts.push(i);
        }
    }
    // Высота ушла дальше чем на полтона с небольшим и там осталась.
    let hold = 5;
    let mut start = from;
    let mut i = from + 1;
    while i + hold <= to {
        if cuts.contains(&i) {
            start = i;
        }
        let mut own: Vec<f32> = (start.max(i.saturating_sub(25))..i).map(key).collect();
        let mut next: Vec<f32> = (i..i + hold).map(key).collect();
        let (was, now) = (middle(&mut own), middle(&mut next));
        let steady = next[hold - 1] - next[0] < 0.7;
        if (now - was).abs() > 0.62 && steady && i - start >= 3 {
            // Переезд между нотами плавный: граница там, где пройдена половина пути.
            let half = (was + now) * 0.5;
            let edge = (start + 1..i + hold).rev().find(|k| (key(*k - 1) - half) * (now - was) < 0.0).unwrap_or(i);
            cuts.push(edge);
            start = edge.max(start + 1);
            i = i.max(start) + hold;
            continue;
        }
        i += 1;
    }
    cuts.push(to);
    cuts.sort_unstable();
    cuts.dedup();
    // Вибрато режет ноту на кусочки: соседи с одной высотой без провала громкости снова становятся одной.
    let mut parts: Vec<(usize, usize, f32)> = vec![];
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b <= a {
            continue;
        }
        // Высоту берём из середины: в начале голос подъезжает, в конце падает.
        let trim = ((b - a) / 5).min(8);
        let mut v: Vec<f32> = (a + trim..b - trim).map(key).collect();
        let k = middle(&mut v);
        let dip = f[a].loud < f[a.saturating_sub(8).max(from)..(a + 8).min(to)].iter().map(|x| x.loud).fold(0.0, f32::max) * 0.55;
        match parts.last_mut() {
            Some(p) if a > from && !dip && (p.2 - k).abs() < 0.55 => {
                let (x, y) = ((p.1 - p.0) as f32, (b - a) as f32);
                *p = (p.0, b, (p.2 * x + k * y) / (x + y));
            }
            // Короткий подъезд к ноте это её начало, а не отдельная нота.
            Some(p) if !dip && ((p.1 - p.0) as f32) * dt < BRIEF => *p = (p.0, b, k),
            _ => parts.push((a, b, k)),
        }
    }
    for (a, b, k) in parts {
        let mut v: Vec<f32> = f[a..b].iter().map(|x| x.loud).collect();
        let loud = middle(&mut v);
        // Щелчок гаснет сразу, а голос держится: громкой нота должна быть хотя бы семь сотых секунды.
        let top = v.iter().copied().fold(0.0f32, f32::max);
        if (v.iter().filter(|x| **x > top * 0.35).count() as f32) * dt < 0.068 {
            continue;
        }
        // Окно слышит звук чуть раньше, чем он начался: отсчитываем от его первой трети.
        out.push(Sung { t: (a as f32 + WIN as f32 / HOP as f32 * 0.35) * dt, len: (b - a) as f32 * dt, key: k, vel: loud });
    }
}

impl Sung {
    /// Место ноты в тиках. `tick` переводит секунду записи в тик паттерна.
    pub fn place(&self, tick: impl Fn(f64) -> f64, up: f32) -> Placed {
        Placed { t: tick(self.t as f64), end: tick((self.t + self.len) as f64), key: self.key + up, vel: self.vel }
    }
}

/// Спетая нота, у которой секунды уже переведены в тики.
#[derive(Clone, Copy)]
pub struct Placed {
    pub t: f64,
    pub end: f64,
    pub key: f32,
    pub vel: f32,
}

/// Как разложить спетое по клавишам и сетке.
pub struct Fit {
    pub grid: u32,
    /// Средняя клавиша инструмента: туда переезжает октава.
    pub home: u8,
    /// Держать ли лад трека.
    pub lock: bool,
}

/// На сколько полутонов сдвинуть напетое, чтобы оно легло в лад. Ноль, если и так легло.
fn shift(v: &[(f32, f32)], p: &Project) -> i32 {
    let fits = |d: i32| {
        let all: f32 = v.iter().map(|x| x.1).sum();
        let good: f32 = v.iter().filter(|x| p.in_scale((x.0.round() as i32 + d + 24).clamp(0, 127) as u8)).map(|x| x.1).sum();
        // Далёкий сдвиг должен быть заметно лучше близкого.
        good / all.max(1e-6) - d.abs() as f32 * 0.015
    };
    (-5..=6).max_by(|a, b| fits(*a).total_cmp(&fits(*b)).then(b.abs().cmp(&a.abs()))).unwrap_or(0)
}

/// Превращает спетое в ноты паттерна.
pub fn write(list: &[Placed], p: &Project, f: &Fit) -> Vec<Note> {
    if list.is_empty() {
        return vec![];
    }
    // Поют редко точно по камертону: находим, на сколько весь голос выше или ниже клавиш.
    let (mut a, mut b) = (0.0f32, 0.0f32);
    for n in list {
        let (s, c) = (n.key * std::f32::consts::TAU).sin_cos();
        // Длинные ноты поют вернее, но одна не должна решать за всех.
        let w = (n.end - n.t).min(PPQ as f64) as f32;
        a += s * w;
        b += c * w;
    }
    let off = a.atan2(b) / std::f32::consts::TAU;
    let keys: Vec<(f32, f32)> = list.iter().map(|n| ((n.key - off).round(), (n.end - n.t).min(PPQ as f64 * 2.0) as f32)).collect();
    let d = if f.lock { shift(&keys, p) } else { 0 };
    let mut mid: Vec<f32> = keys.iter().map(|k| k.0 + d as f32).collect();
    let octave = ((f.home as f32 - middle(&mut mid)) / 12.0).round() as i32 * 12;
    let g = f.grid.max(1) as f64;
    let snap = |t: f64| (t / g).round() * g;
    let mut out: Vec<Note> = vec![];
    for (n, k) in list.iter().zip(&keys) {
        let key = (k.0 as i32 + d + octave).clamp(12, 115) as u8;
        let key = if f.lock { p.snap_key(key) } else { key };
        // Первую ноту часто берут чуть раньше доли.
        let t = snap(n.t).max(0.0) as u32;
        let end = snap(n.end).max(t as f64 + g) as u32;
        if let Some(q) = out.last_mut() {
            if q.t == t {
                // Две ноты на одной клетке: остаётся та, что длиннее.
                if end - t > q.len {
                    *q = Note { t, len: end - t, key, vel: n.vel, ..Note::default() };
                }
                continue;
            }
            // Мелодия поётся одним голосом: ноты не налезают друг на друга.
            q.len = q.len.min(t - q.t);
            // Крошечная щель между нотами это вдох, а не пауза.
            if t - (q.t + q.len) <= f.grid && f.grid <= STEP {
                q.len = t - q.t;
            }
        }
        out.push(Note { t, len: end - t, key, vel: n.vel, ..Note::default() });
    }
    out
}

/// Поёт мелодию для проверок: гармоники, вибрато, подъезды, согласные и шум комнаты.
pub fn sing(notes: &[(f32, f32, f32)], sr: f32, cents: f32, wobble: f32, noise: f32) -> Vec<f32> {
    let mut r = crate::dsp::Rng(11);
    let secs = notes.last().map_or(0.0, |n| n.0 + n.1) + 0.4;
    let mut v: Vec<f32> = (0..(secs * sr) as usize).map(|_| r.bi() * noise).collect();
    let mut last = 0.0f32;
    for (t, len, key) in notes {
        let glide = if last > 0.0 { last } else { key - 2.0 };
        last = *key;
        let mut ph = 0.0f32;
        for i in 0..(len * sr) as usize {
            let x = i as f32 / sr;
            let k = key + cents / 100.0 + (glide - key) * (-x / 0.018).exp() + wobble * (x * 5.6 * std::f32::consts::TAU).sin() * (x * 4.0).min(1.0);
            ph = (ph + 440.0 * 2f32.powf((k - 69.0) / 12.0) / sr).fract();
            let env = (x / 0.02).min(1.0) * ((len - x) / 0.04).clamp(0.0, 1.0);
            let w = ph * std::f32::consts::TAU;
            // Вторая гармоника громче первой: так поют «а», и так легко ошибиться на октаву.
            let y = 0.5 * w.sin() + 0.6 * (2.0 * w).sin() + 0.35 * (3.0 * w).sin() + 0.2 * (4.0 * w).sin() + 0.1 * (5.0 * w).sin();
            if let Some(q) = v.get_mut((t * sr) as usize + i) {
                *q += y * env * 0.2;
            }
        }
    }
    v
}

/// Проверка для `--check`.
pub fn tests() -> Vec<(bool, String)> {
    let mut out = vec![];
    let p = Project { bpm: 120.0, root: 0, scale: 1, ..Default::default() };
    let write = |v: &[Sung], home: u8, lock: bool| write(&v.iter().map(|n| n.place(|s| s * 192.0, 0.0)).collect::<Vec<_>>(), &p, &Fit { grid: STEP, home, lock });
    // Ода к радости в до мажоре: шестнадцатая при 120 длится 0,125 с.
    let ode = [(0, 4, 64), (4, 4, 64), (8, 4, 65), (12, 4, 67), (16, 4, 67), (20, 4, 65), (24, 4, 64), (28, 4, 62), (32, 4, 60), (36, 4, 60), (40, 4, 62), (44, 4, 64), (48, 6, 64), (54, 2, 62), (56, 8, 62)];
    let song = |tr: f32, late: f32| -> Vec<(f32, f32, f32)> { ode.iter().map(|(t, l, k)| (*t as f32 * 0.125 + late, *l as f32 * 0.125 - 0.045, *k as f32 + tr)).collect() };
    let hits = |got: &[Note], keys: bool| {
        let same = |a: &Note, b: &(i32, i32, i32)| a.t == b.0 as u32 * STEP && (!keys || a.key as i32 == b.2) && (a.len as i32 - b.1 * STEP as i32).abs() <= STEP as i32;
        ode.iter().filter(|b| got.iter().any(|a| same(a, b))).count()
    };
    // Низкий, высокий, расстроенный, с сильным вибрато, шумный микрофон на 44100 и телефонный на 16000.
    let cases = [("низкий голос", -24.0, 0.0, 0.15, 0.001, 48000.0), ("высокий голос", 5.0, 0.0, 0.2, 0.001, 48000.0), ("фальшь на треть тона", -12.0, 35.0, 0.2, 0.002, 44100.0), ("сильное вибрато", -12.0, -10.0, 0.45, 0.002, 48000.0), ("шумная комната", -17.0, 0.0, 0.2, 0.02, 44100.0), ("плохой микрофон", -12.0, 20.0, 0.2, 0.01, 16000.0)];
    let t0 = std::time::Instant::now();
    let mut secs = 0.0;
    for (name, tr, cents, wobble, noise, sr) in cases {
        let v = sing(&song(tr, 0.012), sr, cents, wobble, noise);
        secs += v.len() as f32 / sr;
        let list = sung(&v, sr);
        let got = write(&list, 64, true);
        let n = hits(&got, tr % 12.0 == 0.0);
        // Спетое в другом ладу целиком переезжает в лад трека, поэтому рисунок мелодии остаётся.
        let shape = got.len() == ode.len() && got.iter().zip(&ode).all(|(a, b)| a.key as i32 - got[0].key as i32 == b.2 - ode[0].2);
        out.push((n >= ode.len() - 1 && got.len() <= ode.len() + 1 && shape, format!("напеть: {name}, нот {} из {}, лишних {}, рисунок цел: {shape}", n, ode.len(), got.len().saturating_sub(n))));
    }
    let spent = t0.elapsed().as_secs_f32();
    out.push((spent < secs * 0.25, format!("напеть: {secs:.0} с голоса разобраны за {:.0} мс", spent * 1000.0)));

    // Скользящий голос без согласных и разные длины.
    let slide = [(0.0, 0.5, 57.0), (0.5, 0.5, 60.0), (1.0, 0.25, 64.0), (1.25, 0.25, 62.0), (1.5, 1.0, 57.0)];
    let mut v = sing(&slide.map(|(t, l, k)| (t, l + 0.04, k)), 48000.0, 0.0, 0.1, 0.001);
    let n = v.len();
    let got = write(&sung(&v, 48000.0), 60, false);
    let right = got.iter().map(|n| (n.t / STEP, n.key)).collect::<Vec<_>>() == vec![(0, 57), (4, 60), (8, 64), (10, 62), (12, 57)];
    out.push((right, format!("напеть: слитная мелодия {:?}", got.iter().map(|n| (n.t / STEP, n.len / STEP, n.key)).collect::<Vec<_>>())));

    // Щелчки метронома из колонок не становятся нотами.
    let c = crate::align::click(48000.0, 4800);
    for k in 0..5 {
        c.iter().enumerate().for_each(|(i, x)| if k * 24_000 + i < n { v[k * 24_000 + i] += x * 0.4 });
    }
    let with = write(&sung(&v, 48000.0), 60, false);
    let mut only = vec![0.0f32; 240_000];
    for k in 0..9 {
        c.iter().enumerate().for_each(|(i, x)| only[k * 24_000 + i] += x);
    }
    let alone = sung(&only, 48000.0).len();
    out.push((with.len() == got.len() && alone == 0, format!("напеть: со щелчками метронома нот {} из {}, из одних щелчков {alone}", with.len(), got.len())));
    // Тишина, шум и пустая запись.
    let mut r = crate::dsp::Rng(3);
    let hiss: Vec<f32> = (0..96_000).map(|_| r.bi() * 0.05).collect();
    let (a, b, c) = (sung(&[0.0; 96_000], 48000.0).len(), sung(&hiss, 48000.0).len(), sung(&[], 48000.0).len());
    out.push((a + b + c == 0, format!("напеть: из тишины, шума и пустоты нот {a}, {b}, {c}")));
    out
}