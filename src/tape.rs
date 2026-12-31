//! Звук прямо на дорожке: куски записи, их обрезка, растяжка под темп и сдвиг высоты.
use serde::{Deserialize, Serialize};

use crate::dsp::{Svf, svf_g};
use crate::model::PPQ;
use crate::tempo::Clock;
use crate::voice::Sample;

/// Кусок записи. Сама запись одна на всю дорожку и не меняется.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Cut {
    pub id: u32,
    /// Где стоит, в тиках.
    pub t: u32,
    /// С какой секунды записи начинается и сколько секунд берёт.
    pub from: f64,
    pub secs: f64,
    /// Собственный темп звука: кусок держит свою длину в тактах. Ноль: звучит как записан.
    #[serde(default, skip_serializing_if = "zero")]
    pub bpm: f32,
    /// Сдвиг высоты в полутонах, скорость не меняется.
    #[serde(default, skip_serializing_if = "zero")]
    pub pitch: f32,
    /// Громкость куска в децибелах.
    #[serde(default, skip_serializing_if = "zero")]
    pub db: f32,
    /// Плавное начало и конец, в секундах.
    #[serde(default, skip_serializing_if = "sharp")]
    pub fade: [f32; 2],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mute: bool,
}

fn zero(v: &f32) -> bool {
    *v == 0.0
}

fn sharp(v: &[f32; 2]) -> bool {
    *v == [0.0; 2]
}

/// Короче куска не бывает, в секундах записи.
pub const LEAST: f64 = 0.02;
/// Во сколько раз можно растянуть или сжать.
pub const REACH: f64 = 4.0;

impl Cut {
    pub fn new(id: u32, t: u32, secs: f64) -> Self {
        Self { id, t, from: 0.0, secs, bpm: 0.0, pitch: 0.0, db: 0.0, fade: [0.0; 2], mute: false }
    }

    /// Тик, на котором звучит секунда записи `s`.
    pub fn tick(&self, s: f64, c: &Clock) -> f64 {
        let d = s - self.from;
        if self.bpm > 0.0 { self.t as f64 + d / 60.0 * self.bpm as f64 * PPQ as f64 } else { c.tick(c.sec(self.t as f64) + d) }
    }

    /// Секунда записи, которая звучит на тике `at`.
    pub fn src(&self, at: f64, c: &Clock) -> f64 {
        self.from + if self.bpm > 0.0 { (at - self.t as f64) / PPQ as f64 * 60.0 / self.bpm as f64 } else { c.sec(at) - c.sec(self.t as f64) }
    }

    pub fn end(&self, c: &Clock) -> f64 {
        self.tick(self.from + self.secs, c)
    }

    /// Всё, что до тика `at`.
    fn until(&self, at: f64, c: &Clock) -> Self {
        Self { secs: self.src(at, c) - self.from, fade: [self.fade[0], 0.0], ..*self }
    }

    /// Всё, что после тика `at`.
    fn since(&self, at: u32, id: u32, c: &Clock) -> Self {
        let from = self.src(at as f64, c);
        Self { id, t: at, from, secs: self.secs - (from - self.from), fade: [0.0, self.fade[1]], ..*self }
    }

    /// Двигает левый край на тик `at`, звук под ним остаётся на месте.
    pub fn trim_left(&mut self, at: u32, c: &Clock) {
        // Раньше начала записи звука нет.
        let first = self.tick(0.0, c).max(0.0).ceil() as u32;
        let last = self.tick(self.from + self.secs - LEAST, c).floor() as u32;
        if first <= last {
            *self = Self { fade: self.fade, ..self.since(at.clamp(first, last), self.id, c) };
        }
    }

    /// Двигает правый край. `whole` это длина всей записи в секундах.
    pub fn trim_right(&mut self, at: f64, whole: f64, c: &Clock) {
        self.secs = (self.src(at, c) - self.from).min(whole - self.from).max(LEAST);
    }

    /// Растягивает или сжимает кусок так, чтобы он кончился на тике `at`. С этого момента он следит за темпом.
    pub fn stretch(&mut self, at: f64, c: &Clock) {
        let tempo = (at - self.t as f64).max(1.0) / PPQ as f64 * 60.0 / self.secs;
        let own = c.bpm(self.t as f64) as f64;
        self.bpm = tempo.clamp(own / REACH, own * REACH) as f32;
    }

    /// Скорость относительно записи: 1 как есть, 2 вдвое быстрее.
    pub fn speed(&self, c: &Clock) -> f32 {
        if self.bpm > 0.0 { c.bpm(self.t as f64) / self.bpm } else { 1.0 }
    }

    /// Чинит числа из повреждённого файла. `false` значит, что куска больше нет.
    pub fn sanitize(&mut self) -> bool {
        let fix = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
        self.bpm = if self.bpm > 0.0 { fix(self.bpm, 5.0, 2000.0) } else { 0.0 };
        self.pitch = fix(self.pitch, -24.0, 24.0);
        self.db = fix(self.db, -60.0, 12.0);
        self.fade = self.fade.map(|v| fix(v, 0.0, 600.0));
        self.from.is_finite() && self.secs.is_finite() && self.from >= 0.0 && self.secs >= LEAST * 0.5 && self.secs < 36_000.0 && self.t < 2_000_000
    }
}

/// Режет кусок под тиком `at`. Половины стоят вплотную, поэтому шов не слышен.
pub fn split(v: &mut Vec<Cut>, at: u32, id: &mut u32, c: &Clock) -> usize {
    let mut n = 0;
    for k in 0..v.len() {
        let x = v[k];
        let left = x.until(at as f64, c);
        if x.t < at && left.secs >= LEAST && x.secs - left.secs >= LEAST {
            *id += 1;
            v.push(x.since(at, *id, c));
            v[k] = left;
            n += 1;
        }
    }
    v.sort_by_key(|x| x.t);
    n
}

/// Освобождает место от `a` до `b`: куски под ним укорачиваются, режутся или исчезают.
pub fn carve(v: &mut Vec<Cut>, a: f64, b: f64, id: &mut u32, c: &Clock) {
    let mut out = vec![];
    for x in v.drain(..) {
        let (s, e) = (x.t as f64, x.end(c));
        if e <= a + 0.5 || s >= b - 0.5 {
            out.push(x);
            continue;
        }
        let left = (s < a - 0.5).then(|| x.until(a, c)).filter(|q| q.secs >= LEAST);
        let right = (e > b + 0.5).then(|| x.since(b.ceil() as u32, x.id, c)).filter(|q| q.secs >= LEAST);
        out.extend(left);
        out.extend(right.map(|q| {
            if left.is_some() {
                *id += 1;
                Cut { id: *id, ..q }
            } else {
                q
            }
        }));
    }
    out.sort_by_key(|x| x.t);
    *v = out;
}

/// Ставит кусок поверх остальных.
pub fn put(v: &mut Vec<Cut>, x: Cut, id: &mut u32, c: &Clock) {
    carve(v, x.t as f64, x.end(c), id, c);
    v.push(x);
    v.sort_by_key(|x| x.t);
}

/// Темп из имени файла: «loop 90bpm.wav», «Drums_120_BPM».
pub fn named_bpm(path: &str) -> Option<f32> {
    let name = path.rsplit(['/', '\\']).next()?.to_lowercase();
    let head = name.split("bpm").next().filter(|h| h.len() < name.len())?.trim_end_matches([' ', '_', '-']);
    let from = head.char_indices().rev().take_while(|c| c.1.is_ascii_digit()).last()?.0;
    head[from..].parse().ok().filter(|v| (40.0..=240.0).contains(v))
}

/// Волна для рисования: самое низкое и самое высокое место каждого короткого отрезка.
pub struct Peaks {
    sr: f64,
    fine: Vec<(f32, f32)>,
    rough: Vec<(f32, f32)>,
}

/// Сколько отсчётов в мелком отрезке и сколько мелких в крупном.
const SPAN: usize = 128;
const MORE: usize = 16;

impl Peaks {
    pub fn new(s: &Sample) -> Self {
        let wide = |m: (f32, f32), v: f32| (m.0.min(v), m.1.max(v));
        let fine: Vec<(f32, f32)> = s.l.chunks(SPAN).zip(s.r.chunks(SPAN)).map(|(a, b)| a.iter().chain(b).fold((0.0, 0.0), |m, v| wide(m, *v))).collect();
        let rough = fine.chunks(MORE).map(|c| c.iter().fold((0.0, 0.0), |m, v| wide(wide(m, v.0), v.1))).collect();
        Self { sr: s.sr as f64, fine, rough }
    }

    /// Размах волны между секундами `a` и `b`.
    pub fn get(&self, a: f64, b: f64) -> (f32, f32) {
        let big = SPAN * MORE;
        let (v, span) = if (b - a) * self.sr > (big * 2) as f64 { (&self.rough, big) } else { (&self.fine, SPAN) };
        let at = |t: f64| t.max(0.0) * self.sr / span as f64;
        let i = (at(a) as usize).min(v.len());
        let j = (at(b).ceil() as usize).max(i + 1).min(v.len());
        v[i..j].iter().fold((0.0, 0.0), |m, x| (m.0.min(x.0), m.1.max(x.1)))
    }
}

/// Начала ударов: места, где звук резко стал громче, чем был только что.
pub fn attacks(s: &Sample) -> Vec<u32> {
    const B: usize = 64;
    const PAST: usize = 12;
    let m = |i: usize| (s.l[i] + s.r[i]) * 0.5;
    let n = s.l.len().min(s.r.len());
    // Резкие перепады важнее громкости: так слышны и тарелки поверх баса.
    let e: Vec<f32> = (0..n / B).map(|k| (k * B..k * B + B).map(|i| { let (x, d) = (m(i), m(i) - m(i.max(1) - 1)); x * x + 4.0 * d * d }).sum()).collect();
    let floor = e.iter().fold(0.0f32, |a, b| a.max(*b)) * 1e-3;
    let rest = (s.sr * 0.04) as usize / B;
    let mut out: Vec<u32> = vec![];
    let mut last = None;
    for k in 0..e.len() {
        let past = &e[k.saturating_sub(PAST)..k];
        let before = past.iter().sum::<f32>() / past.len().max(1) as f32;
        if e[k] < floor || e[k] < before * 8.0 || e[k] <= 0.0 || last.is_some_and(|l| k - l < rest) {
            continue;
        }
        last = Some(k);
        let top = |a: usize, b: usize| (a..b.min(n)).map(|i| m(i).abs()).fold(0.0, f32::max);
        let from = k.saturating_sub(1) * B;
        let level = (top(k * B, (k + 2) * B) * 0.15).max(top(from.saturating_sub(4 * B), from) * 1.2);
        let at = (from..(k + 2) * B).find(|i| *i < n && m(*i).abs() > level).unwrap_or(k * B);
        out.push(at.saturating_sub((s.sr * 0.0007) as usize) as u32);
    }
    out
}

// ---------- Звук ----------

/// Сколько кусков одной дорожки могут звучать сразу: один играет, остальные затихают.
const HEADS: usize = 4;
/// Длина одного зерна в секундах. Соседние зёрна перекрываются целиком.
const HOP: f32 = 0.024;
/// На сколько зерно может сдвинуться, чтобы волна сошлась.
const SEEK: f64 = 0.0075;
/// Удар начинается с чистого листа: за это время старый звук уступает ему место.
const CLEAN: f32 = 0.0015;
/// Столько после удара к нему нельзя возвращаться, иначе он прозвучит дважды.
const GUARD: f64 = 0.006;
/// Край куска: за это время звук плавно появляется и уходит. На шве двух половин сумма ровная.
const EDGE: f32 = 0.002;

#[derive(Clone, Copy, Default)]
struct Head {
    on: bool,
    done: bool,
    id: u32,
    /// Места в записи, в отсчётах: уходящее зерно и приходящее. Если равны, запись играет как есть.
    a: f64,
    b: f64,
    i: u32,
    /// Место удара, на которое сейчас переходим, и сколько отсчётов перехода уже прошло.
    fresh: Option<(f64, u32)>,
    g: f32,
    /// Секунда записи, на которой остановились. Если кусок передвинули, она не сойдётся.
    at: f64,
    /// Громкость и скорость чтения в этот миг: с ними кусок и затихает.
    e: f32,
    step: f64,
}

/// Что сейчас происходит в треке.
pub struct Now<'a> {
    pub clock: &'a Clock,
    pub start: f64,
    pub end: f64,
    pub sr: f32,
    /// Играет ли трек. Отдельный паттерн звучит без кусков.
    pub live: bool,
}

/// Общие ручки дорожки.
pub struct Look {
    pub pitch: f32,
    pub cutoff: f32,
    pub gain: f32,
}

#[derive(Default)]
pub struct Tape {
    heads: [Head; HEADS],
    svf: [Svf; 2],
}

fn tap(v: &[f32], pos: f64) -> f32 {
    let j = pos.floor();
    let f = (pos - j) as f32;
    let j = j as isize;
    let at = |k: isize| if k >= 0 { v.get(k as usize).copied().unwrap_or(0.0) } else { 0.0 };
    if f == 0.0 {
        return at(j);
    }
    let (y0, y1, y2, y3) = (at(j - 1), at(j), at(j + 1), at(j + 2));
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + y1
}

/// Ищет рядом с `to` место, где волна продолжает ту, что звучит с `a`. Ответ в отсчётах записи, не дальше `lim`.
fn seek(s: &Sample, a: f64, to: f64, span: f64, lim: (f64, f64)) -> f64 {
    const N: usize = 360;
    let stride = span / N as f64;
    let mono = |p: f64| {
        let j = p as isize;
        if p >= 0.0 && (j as usize) < s.l.len() { s.l[j as usize] + s.r[j as usize] } else { 0.0 }
    };
    let mut w = [0.0f32; N];
    let mut e0 = 0.0;
    for (q, x) in w.iter_mut().enumerate() {
        *x = mono(a + q as f64 * stride);
        e0 += *x * *x;
    }
    if e0 < 1e-6 {
        return 0.0;
    }
    let reach = SEEK * s.sr as f64;
    let score = |d: f64| {
        if d < lim.0 || d > lim.1 {
            return f32::NEG_INFINITY;
        }
        let (mut c, mut e) = (0.0f32, 0.0f32);
        for (q, x) in w.iter().enumerate() {
            let y = mono(to + d + q as f64 * stride);
            c += x * y;
            e += y * y;
        }
        // Из одинаково хороших мест берём ближнее, иначе удары начнут гулять.
        c / (e0 * e).sqrt().max(1e-9) - 0.15 * (d / reach).powi(2) as f32
    };
    let best = |list: &mut dyn Iterator<Item = f64>| list.map(|d| (score(d), d)).fold((f32::NEG_INFINITY, 0.0), |m, x| if x.0 > m.0 { x } else { m }).1;
    let rough = best(&mut (0..=(reach / 3.0) as i32).flat_map(|k| [k as f64 * 6.0, k as f64 * -6.0]).filter(|d| d.abs() <= reach));
    best(&mut (-5..=5).map(|k| rough + k as f64))
}

impl Tape {
    pub fn busy(&self) -> bool {
        self.heads.iter().any(|h| h.on)
    }

    /// Прибавляет звук кусков к буферам. `spans` это начала и концы кусков в тиках.
    pub fn run(&mut self, cuts: &[Cut], spans: &[(f64, f64)], s: Option<&Sample>, now: &Now, look: &Look, out: (&mut [f32], &mut [f32])) {
        let (l, r) = out;
        let n = l.len();
        let Some(s) = s.filter(|s| s.l.len() > 4) else {
            self.heads.iter_mut().for_each(|h| h.on = false);
            return;
        };
        let filt = look.cutoff < 19_000.0;
        let g = svf_g(look.cutoff, now.sr);
        let mut mix = |k: usize, x: f32, y: f32| {
            l[k] += x;
            r[k] += y;
        };
        let (mut bl, mut br) = ([0.0f32; 256], [0.0f32; 256]);
        let mut live = [false; HEADS];
        let clock = now.clock;
        for (c, span) in cuts.iter().zip(spans).filter(|x| now.live && !x.0.mute && x.1.1 > now.start && x.1.0 < now.end) {
            let from = now.start.max(span.0);
            let at = c.src(from, clock);
            let k = self.heads.iter().position(|h| h.on && !h.done && h.id == c.id && (h.at - at).abs() < 0.02);
            let lead = if span.0 > now.start { clock.frames(now.start, span.0, now.sr) } else { 0.0 };
            let first = (lead as usize).min(n);
            let k = k.unwrap_or_else(|| {
                let k = self.heads.iter().position(|h| !h.on).unwrap_or_else(|| (0..HEADS).min_by(|a, b| self.heads[*a].g.total_cmp(&self.heads[*b].g)).unwrap_or(0));
                // Начало куска редко попадает ровно на отсчёт, эту долю возвращаем.
                let p = (at - (lead - lead.floor()) / now.sr as f64 * c.speed(clock) as f64) * s.sr as f64;
                self.heads[k] = Head { on: true, id: c.id, a: p, b: p, at, ..Head::default() };
                k
            });
            live[k] = true;
            let last = if span.1 < now.end { (clock.frames(now.start, span.1, now.sr) as usize).min(n) } else { n };
            let sec = clock.sec(now.start);
            let (x0, y0) = ((sec - clock.sec(span.0)) as f32, (clock.sec(span.1) - sec) as f32);
            let soft = |k: usize| {
                let ramp = |x: f32, len: f32| if len > 0.0 { let q = (x / len).clamp(0.0, 1.0); q * q * (3.0 - 2.0 * q) } else { 1.0 };
                let x = k as f32 / now.sr;
                ramp(x0 + x, c.fade[0]) * ramp(y0 - x, c.fade[1])
            };
            let gain = look.gain * 10f32.powf(c.db / 20.0);
            let step = 2f64.powf((c.pitch + look.pitch) as f64 / 12.0) * s.sr as f64 / now.sr as f64;
            let next = |k: usize, hop: f64| c.src(clock.after(now.start, k + hop as usize, now.sr), clock) * s.sr as f64;
            // Удар, до которого запись дойдёт внутри этого блока.
            let (d0, d1) = (at * s.sr as f64, c.src(now.end.min(span.1), clock) * s.sr as f64);
            let hits = s.hits();
            let hit = hits.get(hits.partition_point(|h| (*h as f64) < d0)).map(|h| *h as f64).filter(|h| *h < d1);
            let hit = hit.map(|h| (first + ((h - d0) / (d1 - d0).max(1e-9) * (last.max(first) - first) as f64) as usize, h));
            self.heads[k].render(s, now.sr, step, first, last, Some(&Guide { place: &next, hit }), &mut |k, x, y| {
                let e = gain * soft(k);
                bl[k] += x * e;
                br[k] += y * e;
            }, n);
            (self.heads[k].e, self.heads[k].step) = (gain * soft(n), step);
            self.heads[k].at = c.src(now.end, clock);
            self.heads[k].done |= last < n;
        }
        for (h, _) in self.heads.iter_mut().zip(live).filter(|x| x.0.on && !x.1) {
            h.done = true;
            let (e, step) = (h.e, h.step);
            h.render(s, now.sr, step, 0, 0, None, &mut |k, x, y| {
                bl[k] += x * e;
                br[k] += y * e;
            }, n);
        }
        for k in 0..n {
            let (mut x, mut y) = (bl[k], br[k]);
            if filt {
                x = self.svf[0].run(x, g, 1.3).0;
                y = self.svf[1].run(y, g, 1.3).0;
            }
            mix(k, x, y);
        }
    }
}

/// Куда вести запись: где она должна быть через столько-то отсчётов и удар внутри этого блока.
struct Guide<'a> {
    place: &'a dyn Fn(usize, f64) -> f64,
    hit: Option<(usize, f64)>,
}

impl Head {
    /// Играет с отсчёта `first`, с отсчёта `last` затихает.
    #[allow(clippy::too_many_arguments)]
    fn render(&mut self, s: &Sample, sr: f32, step: f64, first: usize, last: usize, next: Option<&Guide>, out: &mut dyn FnMut(usize, f32, f32), n: usize) {
        let hop = (HOP * sr) as u32;
        let d = 1.0 / (EDGE * sr);
        let clean = (CLEAN * sr) as u32;
        for k in first..n {
            if let Some((at, h)) = next.and_then(|g| g.hit) {
                // Запись ушла от нужного места заметно: удар играем заново, точно вовремя.
                if at == k && self.fresh.is_none() && (self.a.max(self.b) - h).abs().max((self.b - h).abs()) > 0.004 * s.sr as f64 {
                    self.fresh = Some((h, 0));
                }
            }
            if let Some((h, i)) = self.fresh.filter(|x| x.1 >= clean) {
                let p = h + i as f64 * step;
                (self.a, self.b, self.i, self.fresh) = (p, p, 0, None);
            }
            if self.i >= hop {
                self.i = 0;
                self.a = self.b;
                if let Some(g) = next {
                    let span = hop as f64 * step;
                    let to = (g.place)(k, hop as f64) - span;
                    // Запись идёт со своей скоростью: зёрна не нужны, звук остаётся нетронутым.
                    if (to - self.a).abs() >= 1.0 {
                        // Прошлый удар уже прозвучал, а следующий начнётся сам, когда придёт его время.
                        let (hits, here) = (s.hits(), (g.place)(k, 0.0));
                        let j = hits.partition_point(|h| *h as f64 <= here + 1.0);
                        let lo = if j > 0 { hits[j - 1] as f64 + GUARD * s.sr as f64 } else { f64::NEG_INFINITY };
                        let hi = hits.get(j).map_or(f64::INFINITY, |h| *h as f64 - 2.0 * span).max(lo);
                        let aim = to.clamp(lo, hi);
                        self.b = aim + seek(s, self.a, aim, span, (lo - aim, hi - aim));
                    }
                }
            }
            let open = k < last && !self.done;
            self.g = if open { (self.g + d).min(1.0) } else { self.g - d };
            if self.g <= 0.0 && !open {
                self.on = false;
                return;
            }
            let (mut x, mut y) = (tap(&s.l, self.b), tap(&s.r, self.b));
            if self.a != self.b {
                let h = 0.5 - 0.5 * (self.i as f32 / hop as f32 * std::f32::consts::PI).cos();
                x = x * h + tap(&s.l, self.a) * (1.0 - h);
                y = y * h + tap(&s.r, self.a) * (1.0 - h);
            }
            if let Some((h, i)) = &mut self.fresh {
                let (p, w) = (*h + *i as f64 * step, *i as f32 / clean as f32);
                x += (tap(&s.l, p) - x) * w;
                y += (tap(&s.r, p) - y) * w;
                *i += 1;
            }
            out(k, x * self.g, y * self.g);
            self.a += step;
            self.b += step;
            self.i += 1;
        }
    }
}
