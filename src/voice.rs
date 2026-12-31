//! Все инструменты. Один `Voice` = одна звучащая нота.
use crate::dsp::*;
use crate::library::Patch;
use crate::params::InstKind;
use crate::real::{self, Head, Tilt};

/// Загруженный звуковой файл, всегда стерео.
pub struct Sample {
    pub sr: f32,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// Где в записи начинаются удары, в отсчётах. Ищем один раз, когда запись легла в трек.
    hits: std::sync::OnceLock<Vec<u32>>,
}

impl Sample {
    pub fn new(sr: f32, l: Vec<f32>, r: Vec<f32>) -> Self {
        Self { sr, l, r, hits: Default::default() }
    }

    /// Находит удары заранее: звуковой поток ждать не может.
    pub fn listen(&self) {
        self.hits.get_or_init(|| crate::tape::attacks(self));
    }

    pub fn hits(&self) -> &[u32] {
        self.hits.get().map_or(&[], Vec::as_slice)
    }
}

/// Один слайд внутри ноты: через сколько отсчётов начнётся, сколько продлится и на сколько полутонов уедет от начала.
#[derive(Clone, Copy, Default)]
pub struct Glide {
    pub at: u64,
    pub len: f32,
    pub to: f32,
}

const PARTIALS: usize = 12;
/// Хватает для самой низкой струны (около 23 Гц при 48 кГц).
const STRING_MAX: usize = 2100;

pub struct Voice {
    pub on: bool,
    pub key: u8,
    pub age: u32,
    pub released: bool,
    /// Сколько сэмплов до отпускания.
    pub gate: u64,
    delay: u32,
    vel: f32,
    freq: f32,
    cur: f32,
    t: f32,
    env: Adsr,
    fenv: f32,
    ph: [f32; 18],
    svf: [Svf; 10],
    lp: [f32; 4],
    rng: Rng,
    kill: f32,
    killing: bool,
    // Пианино: вращающиеся векторы, по два на каждый обертон.
    re: [f32; PARTIALS * 2],
    im: [f32; PARTIALS * 2],
    cw: [f32; PARTIALS * 2],
    sw: [f32; PARTIALS * 2],
    amp: [f32; PARTIALS * 2],
    dec: [f32; PARTIALS * 2],
    // Струна.
    string: Vec<f32>,
    sw_pos: usize,
    // Сэмплер.
    pos: f64,
    /// Записи живых инструментов: основная и второй исполнитель.
    heads: [Head; 2],
    /// Нота после сдвига в записанный диапазон.
    play: f32,
    /// Голос играет запись, а не синтез (для барабанов).
    live: bool,
    /// Сэмпл-удар: звучит до конца и не слушает отпускание клавиши.
    pub once: bool,
    /// Сдвиг высоты от настроек канала и самой ноты, полутоны.
    tune: f32,
    pan: f32,
    glide: [Glide; crate::slide::STEPS],
    glides: usize,
    /// Сколько отсчётов нота уже идёт.
    clock: u64,
    /// На сколько полутонов она сейчас съехала и какой была её частота в прошлом блоке.
    bent: f32,
    was: f32,
    /// Углы обертонов пианино без слайда.
    ang: [f32; PARTIALS * 2],
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            on: false,
            key: 0,
            age: 0,
            released: false,
            gate: 0,
            delay: 0,
            vel: 0.0,
            freq: 440.0,
            cur: 440.0,
            t: 0.0,
            env: Adsr::default(),
            fenv: 0.0,
            ph: [0.0; 18],
            svf: [Svf::default(); 10],
            lp: [0.0; 4],
            rng: Rng(0x1234_5678),
            kill: 1.0,
            killing: false,
            re: [0.0; PARTIALS * 2],
            im: [0.0; PARTIALS * 2],
            cw: [0.0; PARTIALS * 2],
            sw: [0.0; PARTIALS * 2],
            amp: [0.0; PARTIALS * 2],
            dec: [0.0; PARTIALS * 2],
            string: vec![0.0; STRING_MAX],
            sw_pos: 0,
            pos: 0.0,
            heads: [Head::default(); 2],
            play: 60.0,
            live: false,
            once: false,
            tune: 0.0,
            pan: 0.0,
            glide: Default::default(),
            glides: 0,
            clock: 0,
            bent: 0.0,
            was: 440.0,
            ang: [0.0; PARTIALS * 2],
        }
    }
}

pub struct Start<'a> {
    pub kind: InstKind,
    pub p: &'a [f32],
    pub key: u8,
    pub vel: f32,
    pub tune: f32,
    pub pan: f32,
    pub delay: u32,
    pub gate: u64,
    /// Частота предыдущей ноты для скольжения.
    pub from: Option<f32>,
    /// С какой секунды начать (для сэмплов при старте с середины).
    pub skip: f32,
    pub glide: &'a [Glide],
    pub sr: f32,
    pub sample: Option<&'a Sample>,
    pub patch: Option<&'a Patch>,
    /// Номер ноты на дорожке: по нему чередуются записи-повторы.
    pub turn: u32,
    pub seed: u32,
}

impl Voice {
    pub fn start(&mut self, s: Start) {
        self.on = true;
        self.key = s.key;
        self.age = 0;
        self.released = false;
        self.gate = s.gate;
        self.delay = s.delay;
        self.vel = s.vel;
        self.tune = s.tune;
        self.pan = s.pan;
        self.freq = key_hz(s.key as f32 + s.tune);
        self.cur = s.from.unwrap_or(self.freq);
        self.glides = s.glide.len().min(self.glide.len());
        self.glide[..self.glides].copy_from_slice(&s.glide[..self.glides]);
        self.clock = (s.skip * s.sr) as u64;
        (self.bent, self.was) = (0.0, self.freq);
        self.t = 0.0;
        self.env = Adsr::default();
        self.fenv = 1.0;
        self.svf.iter_mut().for_each(Svf::reset);
        self.lp = [0.0; 4];
        self.rng = Rng(s.seed.wrapping_mul(2_654_435_761) ^ 0x9E37_79B9);
        for _ in 0..3 {
            self.rng.bits();
        }
        self.kill = 1.0;
        self.killing = false;
        for p in &mut self.ph {
            *p = 0.0;
        }
        self.live = false;
        self.once = false;
        match s.kind {
            InstKind::Wave | InstKind::Choir => {
                for i in 0..self.ph.len() {
                    self.ph[i] = self.rng.unit();
                }
                self.ph[0] = 0.0;
            }
            InstKind::Real => self.start_real(&s, s.key as f32 + s.p[7] + s.tune),
            InstKind::Drum if s.p[5] < 1.5 => self.start_real(&s, 60.0),
            InstKind::Piano => self.start_piano(s.p, s.sr),
            InstKind::Pluck => self.start_pluck(s.p, s.sr),
            InstKind::Sampler => {
                if let Some(smp) = s.sample {
                    let n = smp.l.len() as f64;
                    let ratio = self.sampler_ratio(s.p, smp, s.sr);
                    let skip = s.skip as f64 * s.sr as f64 * ratio;
                    self.pos = if s.p[5] > 0.5 { n * s.p[4] as f64 - skip } else { n * s.p[3] as f64 + skip };
                } else {
                    self.on = false;
                }
            }
            _ => {}
        }
    }

    pub fn release(&mut self) {
        // Сэмпл-удар доигрывает сам. Погасить его можно только через `choke`.
        if !self.released && !self.once {
            self.released = true;
            if self.env.stage != Stage::Off {
                self.env.stage = Stage::Release;
            }
        }
    }

    /// Быстро убрать голос без щелчка.
    pub fn choke(&mut self) {
        self.killing = true;
    }

    pub fn freq(&self) -> f32 {
        self.cur
    }

    /// Клавиша, на которой нота звучит сейчас.
    pub fn now_key(&self) -> u8 {
        (self.key as f32 + self.bent).round().clamp(0.0, 127.0) as u8
    }

    /// Сдвиг высоты в момент `t`. Новый слайд начинается оттуда, где его застал старый.
    fn bent_at(&self, t: u64) -> f32 {
        let v = &self.glide[..self.glides];
        let mut y = 0.0;
        for (i, g) in v.iter().enumerate().filter(|(_, g)| t > g.at) {
            let stop = v.get(i + 1).map_or(t, |q| t.min(q.at));
            y += (g.to - y) * ((stop.saturating_sub(g.at)) as f32 / g.len.max(1.0)).min(1.0);
        }
        y
    }

    fn follow(&mut self, kind: InstKind, cnt: usize) {
        self.was = self.freq;
        // Высота берётся в середине блока: тогда ход волны не зависит от размера блоков.
        let bent = self.bent_at(self.clock + cnt as u64 / 2);
        self.clock += cnt as u64;
        if bent == self.bent {
            return;
        }
        self.bent = bent;
        self.freq = key_hz(self.key as f32 + self.tune + bent);
        if kind == InstKind::Piano {
            let k = 2f32.powf(bent / 12.0);
            for i in 0..self.ang.len() {
                let w = self.ang[i] * k;
                // Обертон ушёл выше слышимого: он вернулся бы ложным призвуком.
                if w > 2.6 {
                    self.amp[i] = 0.0;
                }
                (self.sw[i], self.cw[i]) = w.min(2.6).sin_cos();
            }
        }
    }

    fn start_real(&mut self, s: &Start, key: f32) {
        let drum = s.kind == InstKind::Drum;
        let Some(p) = s.patch else {
            // Барабан без записей сыграет синтезатором, остальным играть нечем.
            self.on = drum;
            return;
        };
        let short = !drum && s.gate < (0.2 * s.sr) as u64;
        self.live = true;
        self.once = !drum && p.once;
        for (i, h) in self.heads.iter_mut().enumerate() {
            let Some((zone, key)) = real::pick(p, key, s.vel, short, s.turn.wrapping_add(i as u32)) else {
                self.on = false;
                return;
            };
            self.play = key;
            let z = &p.zones[zone as usize];
            let w = &p.waves[z.clip as usize];
            let mut pos = s.skip as f64 * w.sr as f64 * 2f64.powf((key - z.root) as f64 / 12.0);
            if z.b > 0 && pos > z.a as f64 {
                pos = z.a as f64 + (pos - z.a as f64) % (z.b - z.a) as f64;
            }
            *h = Head { zone, pos, done: false };
        }
    }

    fn sampler_ratio(&self, p: &[f32], smp: &Sample, sr: f32) -> f64 {
        2f64.powf((self.key as f64 + self.tune as f64 + self.bent as f64 - p[1] as f64 + p[2] as f64) / 12.0) * (smp.sr / sr) as f64
    }

    fn start_piano(&mut self, p: &[f32], sr: f32) {
        let f0 = self.freq;
        let bright = 0.35 + p[0] * 0.9 + (self.vel - 0.7) * 0.7;
        let inh = 0.00022 * (f0 / 262.0).powf(0.9);
        // Выше этой частоты обертоны быстро слабеют, как у настоящих струн.
        let roll = 1500.0 + 5200.0 * bright.clamp(0.1, 1.5);
        let len = 2.6 * p[3] * (262.0 / f0).powf(0.55);
        let spread = 0.0006 + p[2] * 0.008;
        for i in 0..PARTIALS {
            let n = (i + 1) as f32;
            let f = f0 * n * (1.0 + inh * n * n).sqrt();
            // Молоточек бьёт в 1/8 струны, поэтому каждый 8-й обертон тихий.
            let strike = (std::f32::consts::PI * n / 8.2).sin().abs().max(0.08);
            let a = strike * n.powf(-1.9 + bright.clamp(0.1, 1.5)) * (-(f - f0) / roll).exp();
            for s in 0..2 {
                let k = i + s * PARTIALS;
                let ff = f * if s == 0 { 1.0 - spread * 0.5 } else { 1.0 + spread * (0.5 + 0.1 * n) };
                let w = 2.0 * std::f32::consts::PI * ff / sr;
                self.re[k] = 0.0;
                self.im[k] = 1.0;
                self.ang[k] = w;
                self.cw[k] = w.cos();
                self.sw[k] = w.sin();
                self.amp[k] = if ff < sr * 0.42 { a * if s == 0 { 1.0 } else { 0.6 } } else { 0.0 };
                let d = len / (1.0 + 0.32 * (n - 1.0)) * if s == 0 { 1.0 } else { 1.9 };
                self.dec[k] = pole(d, sr);
            }
        }
    }

    fn start_pluck(&mut self, p: &[f32], sr: f32) {
        let n = ((sr / self.freq) as usize + 2).clamp(8, STRING_MAX);
        let mut lp = 0.0;
        let k = (0.12 + p[0] * 0.85) * (0.55 + 0.45 * self.vel);
        for i in 0..n {
            lp += (self.rng.bi() - lp) * k.min(1.0);
            self.string[i] = lp;
        }
        // Место щипка: гасит часть обертонов.
        let d = ((n as f32 * p[1]) as usize).max(1);
        for i in (d..n).rev() {
            self.string[i] -= self.string[i - d] * 0.85;
        }
        let mean = self.string[..n].iter().sum::<f32>() / n as f32;
        let mut peak = 1e-3f32;
        for v in &mut self.string[..n] {
            *v -= mean;
            peak = peak.max(v.abs());
        }
        for v in &mut self.string[..n] {
            *v *= 0.8 / peak;
        }
        for v in &mut self.string[n..] {
            *v = 0.0;
        }
        self.sw_pos = n - 1;
    }

    /// Прибавляет звук голоса к буферам.
    #[allow(clippy::too_many_arguments)]
    pub fn render(&mut self, kind: InstKind, p: &[f32], sr: f32, sample: Option<&Sample>, patch: Option<&Patch>, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let from = (self.delay as usize).min(n);
        self.delay -= from as u32;
        if from == n {
            return;
        }
        let cnt = n - from;
        let one_shot = kind == InstKind::Drum || (kind == InstKind::Sampler && p[0] < 0.5) || self.once;
        if !one_shot && !self.released && self.gate < cnt as u64 {
            self.release();
        }
        self.gate = self.gate.saturating_sub(cnt as u64);
        if self.glides > 0 {
            self.follow(kind, cnt);
        }
        let mut tl = [0.0f32; crate::engine::BLK];
        let mut tr = [0.0f32; crate::engine::BLK];
        let (ol, or) = (&mut tl[..cnt], &mut tr[..cnt]);
        match kind {
            InstKind::Real => self.real(p, sr, patch, ol, or),
            InstKind::Drum if self.live => self.real_drum(p, sr, patch, ol, or),
            InstKind::Drum => self.drum(p, sr, ol, or),
            InstKind::Wave => self.wave(p, sr, ol, or),
            InstKind::Fm => self.fm(p, sr, ol, or),
            InstKind::Piano => self.piano(p, sr, ol, or),
            InstKind::Pluck => self.pluck(p, sr, ol, or),
            InstKind::Sub => self.sub(p, sr, ol, or),
            InstKind::Bell => self.bell(p, sr, ol, or),
            InstKind::Organ => self.organ(p, sr, ol, or),
            InstKind::Choir => self.choir(p, sr, ol, or),
            InstKind::Sampler => self.sampler(p, sr, sample, ol, or),
            // Плагин звучит сам, голоса ему не нужны.
            InstKind::Plugin => self.on = false,
        }
        let kk = pole(0.003, sr);
        let (pl, pr) = ((1.0 - self.pan).min(1.0), (1.0 + self.pan).min(1.0));
        for i in 0..cnt {
            if self.killing {
                self.kill *= kk;
            }
            l[from + i] += ol[i] * self.kill * pl;
            r[from + i] += or[i] * self.kill * pr;
        }
        if self.kill < 1e-3 {
            self.on = false;
        }
        self.age = self.age.saturating_add(cnt as u32);
    }

    /// Живой инструмент: запись, при желании второй исполнитель, вибрато, яркость и ширина.
    fn real(&mut self, p: &[f32], sr: f32, patch: Option<&Patch>, l: &mut [f32], r: &mut [f32]) {
        let Some(pt) = patch else {
            self.on = false;
            return;
        };
        let short = pt.zones.get(self.heads[0].zone as usize).is_some_and(|z| z.short);
        let k = AdsrK::new(p[4], 1.0, 1.0, if short { p[5].max(0.35) } else { p[5] }, sr);
        let vib = if p[3] > 0.0 { sin1(self.t * 5.3) * p[3] * 0.7 * ((self.t - 0.15) / 0.5).clamp(0.0, 1.0) } else { 0.0 };
        let more = p[2];
        let apart = if more > 0.0 { 0.03 + 0.13 * more } else { 0.0 };
        let n = l.len();
        let second = (more * 2.0).min(1.0);
        let level = 10f32.powf(-(1.0 - self.vel) * p[1] * 36.0 / 20.0) * p[8] * real::LEVEL / (1.0 + second * second * 0.8).sqrt();
        for i in 0..if more > 0.0 { 2 } else { 1 } {
            let h = &mut self.heads[i];
            let Some(z) = pt.zones.get(h.zone as usize) else { continue };
            let w = &pt.waves[z.clip as usize];
            let off = if i == 0 { -0.35 * apart } else { 0.65 * apart };
            let step = 2f64.powf((self.play + self.bent - z.root + vib + off) as f64 / 12.0) * (w.sr / sr) as f64;
            if i == 0 {
                real::read(w, z, h, step, l, r);
                continue;
            }
            let mut tl = [0.0f32; crate::engine::BLK];
            let mut tr = [0.0f32; crate::engine::BLK];
            real::read(w, z, h, step, &mut tl[..n], &mut tr[..n]);
            // Два исполнителя сидят чуть в стороне друг от друга.
            for j in 0..n {
                let (a, b) = (l[j], r[j]);
                l[j] = a * (1.0 + 0.25 * second) + tr[j] * second * 0.7;
                r[j] = b * (1.0 - 0.25 * second) + tl[j] * second * 1.1;
            }
        }
        let tilt = Tilt::new(p[0], 500.0 + self.freq * 1.2, sr);
        let (mid, side) = (0.5, 0.5 * p[6]);
        for i in 0..n {
            let e = self.env.run(&k) * level;
            let (m, s) = ((l[i] + r[i]) * mid, (l[i] - r[i]) * side);
            let (mut x, mut y) = (m + s, m - s);
            if let Some(t) = &tilt {
                x = t.run(&mut self.svf[0], x);
                y = t.run(&mut self.svf[1], y);
            }
            l[i] = x * e;
            r[i] = y * e;
        }
        self.t += n as f32 / sr;
        if self.env.stage == Stage::Off || self.heads[0].done {
            self.on = false;
        }
    }

    /// Записанный барабан: высота, длина, яркость и плотность удара.
    fn real_drum(&mut self, p: &[f32], sr: f32, patch: Option<&Patch>, l: &mut [f32], r: &mut [f32]) {
        let Some((pt, z)) = patch.and_then(|pt| pt.zones.get(self.heads[0].zone as usize).map(|z| (pt, z))) else {
            self.on = false;
            return;
        };
        let w = &pt.waves[z.clip as usize];
        let step = 2f64.powf((p[1] + self.tune + self.key as f32 - 60.0) as f64 / 12.0) * (w.sr / sr) as f64;
        let h = &mut self.heads[0];
        real::read(w, z, h, step, l, r);
        let whole = (w.frames as f64 / step) as f32 / sr;
        let (cut, fall) = (whole * p[2] * 0.3, (whole * p[2] * 0.14).max(0.004));
        let grow = (1.0 - 1.0 / p[2].max(1.0)) * 7.0 / whole;
        let drive = 1.0 + p[4] * p[4] * 5.0;
        let makeup = (1.0 + p[4] * 0.35) / drive.powf(0.72);
        // Бочка, малый и томы несут ритм, тарелки и перкуссия рядом с ними тише.
        let main = match p[0].round() as u32 {
            0 | 1 | 5 | 18 => 1.5,
            4 | 10 => 1.15,
            _ => 0.95,
        };
        let vol = self.vel.powf(1.4) * real::DRUM_LEVEL * main;
        let tilt = Tilt::new(p[3], 700.0, sr);
        for i in 0..l.len() {
            let t = self.t;
            let g = if p[2] < 1.0 { ex(-(t - cut).max(0.0) / fall) } else { (t * grow).min(1.2).exp() };
            // Щелчок в начале удара слышен отчётливее.
            let snap = 1.0 + p[4] * 0.9 * ex(-t / 0.012);
            let (mut x, mut y) = (l[i] * g, r[i] * g);
            if let Some(t) = &tilt {
                x = t.run(&mut self.svf[0], x);
                y = t.run(&mut self.svf[1], y);
            }
            l[i] = soft(x * drive * snap) * makeup * vol;
            r[i] = soft(y * drive * snap) * makeup * vol;
            self.t += 1.0 / sr;
        }
        if self.heads[0].done || p[2] < 1.0 && self.t > cut + fall * 8.0 {
            self.on = false;
        }
    }

    fn drum(&mut self, p: &[f32], sr: f32, l: &mut [f32], r: &mut [f32]) {
        // Для редкой перкуссии у синтезатора своей модели нет: берём ближайшую и сдвигаем.
        let (which, shift) = match p[0].round() as u32 {
            12 => (8, 2.0),
            13 => (6, 6.0),
            14 => (7, 4.0),
            15 => (11, 9.0),
            16 => (7, -7.0),
            17 => (8, -8.0),
            18 => (5, -6.0),
            19 => (6, -9.0),
            w => (w, 0.0),
        };
        let tune = 2f32.powf((p[1] + shift + self.tune + self.key as f32 - 60.0) / 12.0);
        let len = p[2];
        let tone = p[3];
        let dt = 1.0 / sr;
        let drive = 1.0 + p[4] * 5.0;
        let makeup = 1.0 / soft(drive).max(0.5) * (1.0 + p[4] * 0.25);
        let metal = [205.3f32, 304.4, 369.6, 522.7, 540.0, 800.0];
        // Коэффициенты фильтров не меняются внутри удара, считаем их один раз.
        let (cut, metal_len, mix) = match which {
            3 => (6500.0, 0.035, 0.55),
            4 => (6000.0, 0.22, 0.5),
            10 => (3200.0, 0.75, 0.25),
            _ => (5200.0, 0.6, 0.75),
        };
        let g1 = svf_g(
            match which {
                1 => 1800.0 + 3200.0 * tone,
                2 => (900.0 + 1300.0 * tone) * tune,
                6 => 1500.0,
                7 => 2500.0,
                8 => (5000.0 + 3000.0 * tone) * tune.sqrt(),
                9 => 1100.0 + 1600.0 * tone,
                _ => cut * (0.7 + 0.6 * tone),
            },
            sr,
        );
        let g2 = svf_g(cut * 0.6, sr);
        let mut tail = 0.0;
        for i in 0..l.len() {
            let t = self.t;
            let nz = self.rng.bi();
            let e = |d: f32| ex(-t / (d * len));
            let (x, a) = match which {
                0 => {
                    let f = 47.0 * tune * (1.0 + 2.2 * ex(-t / 0.035) + (2.0 + 5.0 * tone) * ex(-t / 0.007));
                    self.ph[0] = (self.ph[0] + f * dt).fract();
                    let a = e(0.22);
                    let click = nz * ex(-t / 0.0018) * tone * 0.5;
                    (sin1(self.ph[0]) * a * 1.1 + click, a)
                }
                1 => {
                    let bend = 1.0 + 0.6 * ex(-t / 0.012);
                    self.ph[0] = (self.ph[0] + 182.0 * tune * bend * dt).fract();
                    self.ph[1] = (self.ph[1] + 331.0 * tune * bend * dt).fract();
                    let body = (sin1(self.ph[0]) * 0.7 + sin1(self.ph[1]) * 0.35) * e(0.075);
                    let (_, b, h) = self.svf[0].run(nz, g1, 1.0);
                    let a = e(0.12);
                    (body * (1.1 - 0.5 * tone) + (b * 0.7 + h * 0.45) * a * (0.5 + 0.7 * tone), a)
                }
                2 => {
                    let burst = if t < 0.03 { ex(-(t % 0.0105) / 0.0035) } else { 0.0 };
                    let a = burst.max(if t >= 0.021 { ex(-(t - 0.021) / (0.075 * len)) * 0.8 } else { 0.0 });
                    let (_, b, h) = self.svf[0].run(nz, g1, 0.6);
                    ((b * 1.2 + h * 0.18) * a, if t < 0.03 { 1.0 } else { a })
                }
                3 | 4 | 10 | 11 => {
                    let mut m = 0.0;
                    for (k, f) in metal.iter().enumerate() {
                        self.ph[k] = (self.ph[k] + f * 1.9 * tune * dt).fract();
                        m += if self.ph[k] < 0.5 { 1.0 } else { -1.0 };
                    }
                    let src = m / 6.0 * mix + nz * (1.0 - mix);
                    let (_, b, h) = self.svf[0].run(src, g1, 0.9);
                    let (_, _, h2) = self.svf[1].run(h + b * 0.3, g2, 1.4);
                    let a = e(metal_len);
                    let mut x = h2 * a * if which == 3 { 1.25 } else { 0.95 };
                    if which == 11 {
                        self.ph[7] = (self.ph[7] + 3150.0 * tune * dt).fract();
                        x = x * 0.55 + sin1(self.ph[7]) * ex(-t / 0.12) * 0.22;
                    }
                    (x, a)
                }
                5 => {
                    let f = 98.0 * tune * (1.0 + 0.9 * ex(-t / 0.03));
                    self.ph[0] = (self.ph[0] + f * dt).fract();
                    let a = e(0.2);
                    self.lp[0] += (nz - self.lp[0]) * 0.2;
                    (sin1(self.ph[0]) * a + self.lp[0] * e(0.02) * tone, a)
                }
                6 => {
                    let f = 300.0 * tune * (1.0 + 0.25 * ex(-t / 0.012));
                    self.ph[0] = (self.ph[0] + f * dt).fract();
                    let a = e(0.09);
                    let (_, b, _) = self.svf[0].run(nz, g1, 0.8);
                    (sin1(self.ph[0]) * a * 0.9 + b * ex(-t / 0.008) * tone, a)
                }
                7 => {
                    self.ph[0] = (self.ph[0] + 1720.0 * tune * dt).fract();
                    self.ph[1] = (self.ph[1] + 520.0 * tune * dt).fract();
                    let a = e(0.018);
                    let (_, _, h) = self.svf[0].run(nz, g1, 1.0);
                    ((sin1(self.ph[0]) * 0.6 + sin1(self.ph[1]) * 0.6 + h * tone * 0.6) * a, a)
                }
                8 => {
                    let a = (t / 0.018).min(1.0) * ex(-(t - 0.018).max(0.0) / (0.04 * len));
                    let (_, b, h) = self.svf[0].run(nz, g1, 0.8);
                    ((b * 0.6 + h * 0.6) * a, if t < 0.02 { 1.0 } else { a })
                }
                _ => {
                    let q = |ph: &mut f32, f: f32| osc(ph, f * tune * dt, 1);
                    let (mut a0, mut a1) = (self.ph[0], self.ph[1]);
                    let s = q(&mut a0, 562.0) + q(&mut a1, 845.0);
                    (self.ph[0], self.ph[1]) = (a0, a1);
                    let (_, b, h) = self.svf[0].run(s, g1, 0.7);
                    let a = e(0.14) * 0.6 + e(0.025) * 0.4;
                    ((b * 0.9 + h * 0.15) * a * 0.8, a)
                }
            };
            let y = soft(x * drive) * makeup * self.vel * 0.85;
            l[i] += y;
            r[i] += y;
            self.t += dt;
            tail = a;
        }
        if tail < 2e-4 && self.t > 0.05 {
            self.on = false;
        }
    }

    fn wave(&mut self, p: &[f32], sr: f32, l: &mut [f32], r: &mut [f32]) {
        let k = AdsrK::new(p[11], p[12], p[13], p[14], sr);
        let w1 = p[0].round() as u32;
        let w2 = p[1].round() as u32;
        let uni = p[3].round().clamp(1.0, 7.0) as usize;
        let lfo_t = self.t;
        let lfo = sin1(lfo_t * p[15]);
        let vib = 2f32.powf(lfo * p[16] * p[16] * 1.2 / 12.0 * (lfo_t / 0.25).min(1.0));
        let base = self.freq * vib / sr;
        let mut dts = [0.0f32; 7];
        let mut pl = [0.0f32; 7];
        let mut pr = [0.0f32; 7];
        let norm = 0.5 / (uni as f32).sqrt();
        for u in 0..uni {
            let x = if uni > 1 { u as f32 / (uni - 1) as f32 * 2.0 - 1.0 } else { 0.0 };
            dts[u] = (base * 2f32.powf(x * p[4] * p[4] * 0.9 / 12.0)).min(0.45);
            let side = if u % 2 == 0 { x } else { -x } * 0.8;
            pl[u] = norm * (1.0 - side).min(1.0);
            pr[u] = norm * (1.0 + side).min(1.0);
        }
        let dt2 = (base * 2f32.powf(p[2] / 12.0) * 1.0015).min(0.45);
        // Яркость зависит от силы удара, щипка, качания и высоты ноты.
        let track = (self.freq / 262.0).powf(0.35);
        let fd = pole(p[10] * 0.4, sr);
        let res = 2.0 - 1.93 * p[8].powf(0.6);
        let vel_b = 0.65 + 0.35 * self.vel;
        let vol = p[18] * (0.3 + 0.7 * self.vel) * 1.1;
        let comp = 1.0 - p[8] * 0.35;
        let mut g = 0.0;
        for i in 0..l.len() {
            if i % 16 == 0 {
                let oct = self.fenv * p[9] * 6.5 + lfo * p[17] * 2.2;
                g = svf_g(p[7] * track * vel_b * 2f32.powf(oct), sr);
            }
            self.fenv *= fd;
            let (mut a, mut b) = (0.0, 0.0);
            for u in 0..uni {
                let s = osc(&mut self.ph[u], dts[u], w1);
                a += s * pl[u];
                b += s * pr[u];
            }
            let mut c = 0.0;
            if w2 > 0 {
                c += osc(&mut self.ph[8], dt2, w2 - 1) * 0.35;
            }
            if p[5] > 0.0 {
                self.ph[9] = (self.ph[9] + base * 0.5).fract();
                c += sin1(self.ph[9]) * p[5] * 0.6;
            }
            if p[6] > 0.0 {
                c += self.rng.bi() * p[6] * 0.35;
            }
            let (la, _, _) = self.svf[0].run(a + c, g, res);
            let (lb, _, _) = self.svf[1].run(b + c, g, res);
            let e = self.env.run(&k) * vol * comp;
            l[i] += soft(la * 1.2) * e;
            r[i] += soft(lb * 1.2) * e;
        }
        self.t += l.len() as f32 / sr;
        if self.env.stage == Stage::Off {
            self.on = false;
        }
    }

    fn fm(&mut self, p: &[f32], sr: f32, l: &mut [f32], r: &mut [f32]) {
        let k = AdsrK::new(p[5], p[6], p[7], p[8], sr);
        let dt = self.freq / sr;
        let md = pole(p[2] * 0.4, sr);
        let hd = pole(0.045, sr);
        // Высокие ноты звенят меньше, иначе звук режет ухо.
        let depth = p[1] * p[1] * 1.6 * (262.0 / self.freq).powf(0.35).min(1.6) * (0.35 + 0.65 * self.vel);
        let vol = p[10] * (0.3 + 0.7 * self.vel) * 0.55;
        if self.age == 0 {
            self.lp[0] = 1.0;
            self.lp[1] = 1.0;
        }
        let hr = if dt * 14.0 < 0.4 { 14.0 } else { 7.0 };
        for i in 0..l.len() {
            self.ph[0] = (self.ph[0] + dt).fract();
            self.ph[1] = (self.ph[1] + dt * p[0]).fract();
            self.ph[2] = (self.ph[2] + dt * hr).fract();
            self.ph[3] = (self.ph[3] + dt * 1.002).fract();
            self.ph[4] = (self.ph[4] + 4.6 / sr).fract();
            let m = sin1(self.ph[1] + self.lp[2] * p[3] * 0.35);
            self.lp[2] = m;
            let mm = m * depth * (0.12 + 0.88 * self.lp[0]);
            let hammer = sin1(self.ph[2]) * self.lp[1] * p[4] * 0.22;
            let a = sin1(self.ph[0] + mm + hammer * 0.3) + hammer;
            let b = sin1(self.ph[3] + mm * 0.95 + hammer * 0.3) + hammer;
            self.lp[0] *= md;
            self.lp[1] *= hd;
            let e = self.env.run(&k) * vol;
            let pan = sin1(self.ph[4]) * p[9] * 0.6;
            l[i] += a * e * (1.0 - pan);
            r[i] += b * e * (1.0 + pan);
        }
        if self.env.stage == Stage::Off {
            self.on = false;
        }
    }

    fn piano(&mut self, p: &[f32], sr: f32, l: &mut [f32], r: &mut [f32]) {
        let k = AdsrK::new(0.001, 1.0, 1.0, p[4], sr);
        let vol = p[5] * (0.15 + 0.85 * self.vel * self.vel) * 0.42;
        let pan = ((self.key as f32 - 60.0) / 60.0).clamp(-0.5, 0.5);
        let g = svf_g(420.0 + self.freq * 1.5, sr);
        let mut sum = 0.0f32;
        for i in 0..l.len() {
            // Две струны по 12 обертонов. Простые циклы процессор считает пачками по 4.
            let mut o = [0.0f32; PARTIALS * 2];
            for j in 0..PARTIALS * 2 {
                let (c, d) = (self.re[j], self.im[j]);
                self.re[j] = c * self.cw[j] + d * self.sw[j];
                self.im[j] = d * self.cw[j] - c * self.sw[j];
                self.amp[j] *= self.dec[j];
                o[j] = self.re[j] * self.amp[j];
            }
            let mut acc = [0.0f32; 8];
            for q in 0..PARTIALS / 4 {
                for z in 0..4 {
                    acc[z] += o[q * 4 + z];
                    acc[z + 4] += o[PARTIALS + q * 4 + z];
                }
            }
            let x = acc[0] + acc[1] + acc[2] + acc[3];
            let y = acc[4] + acc[5] + acc[6] + acc[7];
            let (a, b) = (x + y * 0.55, x * 0.75 + y);
            let thump = ex(-self.t / 0.012);
            let (kn, _, _) = self.svf[0].run(self.rng.bi() * thump, g, 1.2);
            let kn = kn * (0.15 + p[1] * 1.6) * self.vel;
            self.t += 1.0 / sr;
            let e = self.env.run(&k) * vol;
            l[i] += (a + kn) * e * (1.0 - pan);
            r[i] += (b + kn) * e * (1.0 + pan);
            sum = a.abs().max(b.abs());
        }
        let left: f32 = self.amp.iter().sum();
        if self.env.stage == Stage::Off || (left < 2e-4 && sum < 2e-4) {
            self.on = false;
        }
    }

    fn pluck(&mut self, p: &[f32], sr: f32, l: &mut [f32], r: &mut [f32]) {
        let bright = 0.25 + 0.74 * p[0].sqrt();
        // Фильтр в петле сам задерживает звук, вычитаем это из длины струны.
        let long = |hz: f32| (sr / hz - (1.0 - bright) / bright.max(0.1) - 1.0).max(4.0);
        // При слайде струна укорачивается плавно, иначе слышны ступеньки.
        let mut period = if self.glides > 0 { long(self.was) } else { long(self.freq) };
        let turn = (long(self.freq) - period) / l.len().max(1) as f32;
        let t60 = if self.released { p[4] } else { p[3] };
        let fb = 0.001f32.powf(1.0 / (self.freq * t60.max(0.02) * 1.6)).min(0.99995);
        let g1 = svf_g(110.0, sr);
        let g2 = svf_g(235.0, sr);
        let vol = p[5] * (0.25 + 0.75 * self.vel) * 0.8;
        let n = self.string.len();
        let pan = ((self.key as f32 - 60.0) / 80.0).clamp(-0.35, 0.35);
        let mut peak = 0.0f32;
        for i in 0..l.len() {
            period += turn;
            let x = tap(&self.string, self.sw_pos, period);
            self.lp[0] += (x - self.lp[0]) * bright;
            self.sw_pos = if self.sw_pos + 1 >= n { 0 } else { self.sw_pos + 1 };
            self.string[self.sw_pos] = self.lp[0] * fb;
            let (_, b1, _) = self.svf[0].run(x, g1, 0.35);
            let (_, b2, _) = self.svf[1].run(x, g2, 0.3);
            let y = (x + (b1 * 0.5 + b2 * 0.45) * p[2]) * vol;
            l[i] += y * (1.0 - pan);
            r[i] += y * (1.0 + pan);
            peak = peak.max(x.abs());
        }
        self.t += l.len() as f32 / sr;
        // Смотрим на пик затухающей огибающей, а не на один блок: у низких нот период длиннее блока.
        self.lp[1] = (self.lp[1] * 0.97).max(peak);
        if self.lp[1] < 2e-4 && self.t > 0.05 {
            self.on = false;
        }
    }

    fn sub(&mut self, p: &[f32], sr: f32, l: &mut [f32], r: &mut [f32]) {
        let k = AdsrK::new(0.001, p[4], 0.0, p[5], sr);
        let gl = pole(p[3] * 0.35, sr);
        let g = svf_g(p[2], sr);
        let drive = 1.0 + p[1] * p[1] * 14.0;
        let mk = 1.0 / soft(drive).max(0.6);
        let vol = p[6] * (0.4 + 0.6 * self.vel) * 0.95;
        for i in 0..l.len() {
            self.cur = self.freq + (self.cur - self.freq) * gl;
            let punch = 1.0 + p[0] * 3.0 * ex(-self.t / 0.012);
            self.ph[0] = (self.ph[0] + self.cur * punch / sr).fract();
            let s = sin1(self.ph[0]);
            let e = self.env.run(&k);
            // Чуть асимметрии даёт чётные обертоны: бас слышен на маленьких колонках.
            let y = soft((s + p[1] * 0.12 * s * s) * drive * (0.35 + 0.65 * e)) * mk;
            let (y, _, _) = self.svf[0].run(y, g, 1.3);
            let y = y * e * vol;
            l[i] += y;
            r[i] += y;
            self.t += 1.0 / sr;
        }
        if self.env.stage == Stage::Off {
            self.on = false;
        }
    }

    /// Ковбелл: два меандра в отношении старой драм-машины (562 и 845 Гц), но нижний стоит точно на ноте.
    fn bell(&mut self, p: &[f32], sr: f32, l: &mut [f32], r: &mut [f32]) {
        const UPPER: f32 = 845.0 / 562.0;
        let k = AdsrK::new(0.001, p[4], 0.0, p[5], sr);
        let g = svf_g((self.freq * (1.7 + 3.6 * p[0])).clamp(300.0, sr * 0.4), sr);
        let click = pole(0.02, sr);
        let apart = p[6] * p[6] * 0.006;
        let drive = 1.0 + p[2] * p[2] * 9.0;
        let mk = 1.0 / soft(drive).max(0.6);
        let vol = p[7] * (0.3 + 0.7 * self.vel) * 0.82;
        let norm = 0.62 / (1.0 + p[1] * 0.6);
        for i in 0..l.len() {
            let bend = 2f32.powf(p[3] * ex(-self.t / 0.045));
            let dt = (self.freq * bend / sr).min(0.3);
            let e = self.env.run(&k) * 0.85 + self.fenv * 0.3;
            self.fenv *= click;
            for (c, out) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                let d = dt * if c == 0 { 1.0 - apart } else { 1.0 + apart };
                let s = osc(&mut self.ph[c * 2], d, 1) + osc(&mut self.ph[c * 2 + 1], d * UPPER, 1) * p[1];
                let (lo, b, h) = self.svf[c].run(s * norm, g, 0.75);
                *out += soft((b * 0.95 + lo * 0.45 + h * 0.12) * drive) * mk * e * vol;
            }
            self.t += 1.0 / sr;
        }
        if self.env.stage == Stage::Off {
            self.on = false;
        }
    }

    fn organ(&mut self, p: &[f32], sr: f32, l: &mut [f32], r: &mut [f32]) {
        let k = AdsrK::new(0.004, 1.0, 1.0, 0.06, sr);
        let ratio = [0.5, 1.498, 1.0, 2.0, 2.997, 4.0, 6.0];
        let gain = [p[0], p[1] * 0.7, p[2], p[3] * 0.7, p[4] * 0.4, p[4] * 0.35, p[4] * 0.22];
        let total: f32 = gain.iter().sum::<f32>().max(0.6);
        let vol = p[8] * 0.75 / total.powf(0.7);
        for i in 0..l.len() {
            let rot = self.t * p[7];
            let am = sin1(rot);
            let vib = 1.0 + sin1(rot + 0.25) * p[6] * 0.0035;
            let dt = self.freq * vib / sr;
            let mut s = 0.0;
            for h in 0..7 {
                let d = dt * ratio[h];
                if d < 0.45 && gain[h] > 0.0 {
                    self.ph[h] = (self.ph[h] + d).fract();
                    s += sin1(self.ph[h]) * gain[h];
                }
            }
            self.ph[8] = (self.ph[8] + (dt * 3.0).min(0.45)).fract();
            let click = sin1(self.ph[8]) * ex(-self.t / 0.06) * p[5];
            let e = self.env.run(&k) * vol * (0.6 + 0.4 * self.vel);
            let y = soft((s + click) * 0.8) * e;
            l[i] += y * (1.0 + am * p[6] * 0.35);
            r[i] += y * (1.0 - am * p[6] * 0.35);
            self.t += 1.0 / sr;
        }
        if self.env.stage == Stage::Off {
            self.on = false;
        }
    }

    fn choir(&mut self, p: &[f32], sr: f32, l: &mut [f32], r: &mut [f32]) {
        // Форманты: частоты и громкости четырёх резонансов рта.
        const F: [[f32; 4]; 5] = [
            [730.0, 1150.0, 2650.0, 3500.0],
            [500.0, 1750.0, 2500.0, 3450.0],
            [300.0, 2200.0, 3000.0, 3600.0],
            [450.0, 830.0, 2600.0, 3400.0],
            [320.0, 680.0, 2300.0, 3300.0],
        ];
        const A: [[f32; 4]; 5] = [
            [1.0, 0.6, 0.25, 0.14],
            [1.0, 0.45, 0.28, 0.14],
            [1.0, 0.35, 0.25, 0.14],
            [1.0, 0.45, 0.12, 0.07],
            [1.0, 0.25, 0.07, 0.04],
        ];
        let k = AdsrK::new(p[4], 1.0, 1.0, p[5], sr);
        let v = p[0].clamp(0.0, 4.0);
        let vi = (v as usize).min(3);
        let vf = v - vi as f32;
        // У высоких нот форманты чуть выше, как у женских голосов.
        let shift = (self.freq / 262.0).powf(0.12);
        let mut g = [0.0; 4];
        let mut a = [0.0; 4];
        for q in 0..4 {
            g[q] = svf_g((F[vi][q] * (F[vi + 1][q] / F[vi][q]).powf(vf)) * shift, sr);
            a[q] = A[vi][q] + (A[vi + 1][q] - A[vi][q]) * vf;
        }
        let singers = 1 + (p[2] * 4.0).round() as usize;
        let mut dts = [0.0f32; 5];
        for (s, d) in dts.iter_mut().enumerate().take(singers) {
            let sf = s as f32;
            let vib = sin1(self.t * (4.7 + sf * 0.33) + sf * 0.37) * p[3] * 0.35 * (self.t / 0.5).min(1.0);
            let drift = sin1(self.t * (0.31 + sf * 0.13) + sf * 0.21) * 0.08 + (sf - (singers - 1) as f32 * 0.5) * 0.045;
            *d = self.freq * 2f32.powf((vib + drift) / 12.0) / sr;
        }
        let vol = p[6] * (0.4 + 0.6 * self.vel) * 1.5 / (singers as f32).sqrt();
        for i in 0..l.len() {
            let (mut x, mut y) = (0.0, 0.0);
            for s in 0..singers {
                let o = osc(&mut self.ph[s], dts[s], 0) * 0.4;
                let w = if singers > 1 { s as f32 / (singers - 1) as f32 } else { 0.5 };
                x += o * (1.0 - w * 0.75);
                y += o * (0.25 + w * 0.75);
            }
            let air = self.rng.bi() * p[1] * 0.22;
            x += air;
            y += air;
            let (mut a1, mut b1) = (0.0, 0.0);
            for q in 0..4 {
                let kq = 0.16 + q as f32 * 0.02;
                a1 += self.svf[q].run(x, g[q], kq).1 * a[q] * kq * 1.6;
                b1 += self.svf[q + 4].run(y, g[q], kq).1 * a[q] * kq * 1.6;
            }
            let e = self.env.run(&k) * vol;
            l[i] += a1 * e;
            r[i] += b1 * e;
        }
        self.t += l.len() as f32 / sr;
        if self.env.stage == Stage::Off {
            self.on = false;
        }
    }

    fn sampler(&mut self, p: &[f32], sr: f32, sample: Option<&Sample>, l: &mut [f32], r: &mut [f32]) {
        let Some(s) = sample else {
            self.on = false;
            return;
        };
        let len = s.l.len();
        if len < 4 {
            self.on = false;
            return;
        }
        let k = AdsrK::new(p[7], 1.0, 1.0, p[8], sr);
        let a = (p[3] as f64 * len as f64).min(len as f64 - 3.0);
        let b = (p[4] as f64 * len as f64).clamp(a + 2.0, len as f64 - 1.0);
        let rev = p[5] > 0.5;
        let step = self.sampler_ratio(p, s, sr) * if rev { -1.0 } else { 1.0 };
        let looped = p[0] > 1.5;
        let g = svf_g(p[6], sr);
        let filt = p[6] < 19000.0;
        let vol = p[9] * (0.2 + 0.8 * self.vel) * 1.2;
        let edge = 0.003 * s.sr as f64;
        for i in 0..l.len() {
            if self.pos >= b || self.pos < a {
                if looped {
                    self.pos = a + (self.pos - a).rem_euclid(b - a);
                } else if self.pos >= b && !rev || self.pos < a && rev {
                    self.on = false;
                    break;
                }
            }
            let c = self.pos.clamp(0.0, len as f64 - 2.0);
            let j = c as usize;
            let f = (c - j as f64) as f32;
            let read = |v: &[f32]| {
                let (y0, y1, y2, y3) = (v[j.max(1) - 1], v[j], v[j + 1], v[(j + 2).min(len - 1)]);
                let c1 = 0.5 * (y2 - y0);
                let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
                let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
                ((c3 * f + c2) * f + c1) * f + y1
            };
            let (mut x, mut y) = (read(&s.l), read(&s.r));
            if filt {
                x = self.svf[0].run(x, g, 1.3).0;
                y = self.svf[1].run(y, g, 1.3).0;
            }
            // Убираем щелчок в самом конце файла.
            let left = if rev { self.pos - a } else { b - self.pos };
            let fade = if looped { 1.0 } else { (left / edge).clamp(0.0, 1.0) as f32 };
            let e = self.env.run(&k) * vol * fade;
            l[i] += x * e;
            r[i] += y * e;
            self.pos += step;
        }
        if self.env.stage == Stage::Off {
            self.on = false;
        }
    }
}
