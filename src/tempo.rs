//! Ход темпа: переводит тики в секунды и обратно, даже когда темп меняется посреди трека.
use crate::model::*;

/// Линия темпа идёт от половины до полутора основного темпа, середина это сам темп.
pub fn ratio(v: f32) -> f64 {
    0.5 + v.clamp(0.0, 1.0) as f64
}

pub fn value(ratio: f64) -> f32 {
    (ratio - 0.5).clamp(0.0, 1.0) as f32
}

/// Точка линии: с этого тика темп `rate` тиков в секунду, дальше он меняется на `slope` за каждый тик.
struct Knot {
    tick: f64,
    sec: f64,
    rate: f64,
    slope: f64,
}

impl Knot {
    fn sec_at(&self, tick: f64) -> f64 {
        let d = tick - self.tick;
        let x = self.slope * d / self.rate;
        // Почти ровный темп: логарифм потерял бы точность.
        self.sec + if x.abs() < 1e-7 { d / self.rate } else { x.ln_1p() / self.slope }
    }

    fn tick_at(&self, sec: f64) -> f64 {
        let d = sec - self.sec;
        let x = self.slope * d;
        self.tick + if x.abs() < 1e-7 { d * self.rate } else { self.rate * x.exp_m1() / self.slope }
    }
}

pub struct Clock {
    bpm: f32,
    /// Пусто, если темп один на весь трек.
    knots: Vec<Knot>,
}

impl Clock {
    pub fn flat(bpm: f32) -> Self {
        Self { bpm, knots: vec![] }
    }

    /// Темп всего трека вместе с линией темпа.
    pub fn new(p: &Project) -> Self {
        let mut c = Self::flat(p.bpm);
        let Some(a) = p.autos.iter().find(|a| a.on && a.target == Target::Tempo) else { return c };
        if a.pts.iter().all(|q| q.1 == 0.5) {
            return c;
        }
        let rate = |i: usize| c.base() * ratio(a.pts[i].1);
        let mut knots = vec![Knot { tick: 0.0, sec: 0.0, rate: rate(0), slope: 0.0 }];
        for (i, q) in a.pts.iter().enumerate() {
            let tick = q.0 as f64;
            let sec = knots[knots.len() - 1].sec_at(tick);
            let slope = a.pts.get(i + 1).filter(|n| n.0 > q.0).map_or(0.0, |n| (rate(i + 1) - rate(i)) / (n.0 - q.0) as f64);
            knots.push(Knot { tick, sec, rate: rate(i), slope });
        }
        c.knots = knots;
        c
    }

    /// Тиков в секунду при основном темпе.
    fn base(&self) -> f64 {
        self.bpm as f64 / 60.0 * PPQ as f64
    }

    pub fn moves(&self) -> bool {
        !self.knots.is_empty()
    }

    fn at(&self, tick: f64) -> &Knot {
        &self.knots[self.knots.partition_point(|k| k.tick <= tick).saturating_sub(1)]
    }

    /// Темп в этом месте, ударов в минуту.
    pub fn bpm(&self, tick: f64) -> f32 {
        if self.knots.is_empty() {
            return self.bpm;
        }
        let k = self.at(tick);
        ((k.rate + k.slope * (tick - k.tick)) * 60.0 / PPQ as f64) as f32
    }

    pub fn sec(&self, tick: f64) -> f64 {
        if self.knots.is_empty() { tick / self.base() } else { self.at(tick).sec_at(tick) }
    }

    pub fn tick(&self, sec: f64) -> f64 {
        if self.knots.is_empty() {
            return sec * self.base();
        }
        self.knots[self.knots.partition_point(|k| k.sec <= sec).saturating_sub(1)].tick_at(sec)
    }

    /// Сколько отсчётов звука от тика `a` до тика `b`.
    pub fn frames(&self, a: f64, b: f64, sr: f32) -> f64 {
        if self.knots.is_empty() { (b - a) / (self.base() / sr as f64) } else { (self.sec(b) - self.sec(a)) * sr as f64 }
    }

    /// Тик, до которого музыка дойдёт за `n` отсчётов.
    pub fn after(&self, a: f64, n: usize, sr: f32) -> f64 {
        if self.knots.is_empty() { a + n as f64 * (self.base() / sr as f64) } else { self.tick(self.sec(a) + n as f64 / sr as f64) }
    }
}

/// Линия темпа проекта. Если её ещё нет, появляется ровная.
fn lane(p: &mut Project) -> &mut AutoLane {
    let k = p.autos.iter().position(|a| a.target == Target::Tempo).unwrap_or_else(|| {
        p.autos.push(AutoLane { target: Target::Tempo, on: true, pts: vec![(0, 0.5)] });
        p.autos.len() - 1
    });
    &mut p.autos[k]
}

/// Плавное замедление на последних двух тактах.
pub fn slow_end(p: &mut Project) -> bool {
    let (end, bar) = (p.song_bars() * p.bar(), p.bar());
    if end == 0 {
        return false;
    }
    let a = lane(p);
    a.on = true;
    let from = end - (bar * 2).min(end / 2);
    let now = a.at(from as f64).unwrap_or(0.5);
    a.pts.retain(|q| q.0 < from);
    a.pts.extend([(from, now), (end, value(ratio(now) * 0.7))]);
    true
}

/// Темп из MIDI-файла: каждое число держится до следующего.
pub fn from_steps(p: &mut Project, steps: &[(u32, f32)]) {
    let Some(first) = steps.first().map(|s| s.1) else { return };
    let (lo, hi) = steps.iter().fold((first, first), |m, s| (m.0.min(s.1), m.1.max(s.1)));
    // Основной темп берётся из начала, а если размах слишком большой, то из середины.
    let base = if hi <= first * 1.5 && lo >= first * 0.5 { first } else { (lo + hi) / 2.0 };
    p.bpm = base.clamp(40.0, 240.0);
    if hi - lo < 0.5 {
        return;
    }
    let v = |bpm: f32| value(bpm as f64 / p.bpm as f64);
    let mut pts: Vec<(u32, f32)> = vec![(0, v(first))];
    for w in steps.windows(2) {
        pts.extend([(w[1].0, v(w[0].1)), (w[1].0, v(w[1].1))]);
    }
    *lane(p) = AutoLane { target: Target::Tempo, on: true, pts };
}
