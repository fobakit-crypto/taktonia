//! Эффекты микшера.
use crate::dsp::*;
use crate::params::{FxKind, RATE_TICKS};

/// Что эффекту нужно знать о треке.
#[derive(Clone, Copy)]
pub struct Ctx {
    pub sr: f32,
    pub bpm: f32,
    pub tick: f64,
    pub playing: bool,
    /// Битовая маска нот лада, бит 0 = До.
    pub scale: u16,
}

impl Ctx {
    fn ticks_per_sample(&self) -> f64 {
        self.bpm as f64 / 60.0 * crate::model::PPQ as f64 / self.sr as f64
    }
}

const LINES: [f32; 8] = [0.0297, 0.0371, 0.0411, 0.0437, 0.0533, 0.0617, 0.0683, 0.0797];
/// Окно поиска высоты голоса и максимальный период (в прореженных сэмплах).
const YIN_WIN: usize = 480;
const YIN_LAG: usize = 330;

pub struct FxRt {
    pub uid: u32,
    pub kind: FxKind,
    pub p: Vec<f32>,
    bq: [Biquad; 10],
    svf: [Svf; 6],
    dl: Vec<f32>,
    dr: Vec<f32>,
    lines: Vec<Vec<f32>>,
    lw: [usize; 8],
    lp: [f32; 8],
    w: usize,
    ph: f32,
    ph2: f32,
    env: f32,
    hold: [f32; 3],
    ap: [[f32; 2]; 6],
    fb: [f32; 2],
    time: f32,
    rng: Rng,
    // Автотюн.
    det: Vec<f32>,
    det_w: usize,
    det_n: usize,
    period: f32,
    ratio: f32,
    want: f32,
    grain: f32,
    /// Сколько сэмплов подряд тишина и на входе, и на выходе.
    quiet: u32,
}

impl FxRt {
    pub fn new(uid: u32, kind: FxKind, sr: f32) -> Self {
        let secs = match kind {
            FxKind::Echo => 3.2,
            FxKind::Chorus | FxKind::Lofi => 0.08,
            FxKind::Reverb => 0.25,
            FxKind::Tune => 0.12,
            _ => 0.0,
        };
        let n = if secs > 0.0 { (secs * sr) as usize + 8 } else { 0 };
        let lines = if kind == FxKind::Reverb {
            LINES.iter().map(|t| vec![0.0; (t * 1.6 * sr) as usize + 64]).collect()
        } else {
            vec![]
        };
        Self {
            uid,
            kind,
            p: Vec::with_capacity(8),
            bq: [Biquad::default(); 10],
            svf: [Svf::default(); 6],
            dl: vec![0.0; n],
            dr: vec![0.0; n],
            lines,
            lw: [0; 8],
            lp: [0.0; 8],
            w: 0,
            ph: 0.0,
            ph2: 0.0,
            env: 0.0,
            hold: [0.0; 3],
            ap: [[0.0; 2]; 6],
            fb: [0.0; 2],
            time: -1.0,
            rng: Rng(uid.wrapping_mul(7919) | 1),
            det: if kind == FxKind::Tune { vec![0.0; YIN_WIN + YIN_LAG + 8] } else { vec![] },
            det_w: 0,
            det_n: 0,
            period: 0.0,
            ratio: 1.0,
            want: 1.0,
            grain: 0.0,
            quiet: 0,
        }
    }

    /// Забывает всё, что звучало. Память остаётся на месте, поэтому можно и в звуковом потоке.
    pub fn clear(&mut self) {
        self.dl.fill(0.0);
        self.dr.fill(0.0);
        self.det.fill(0.0);
        self.lines.iter_mut().for_each(|v| v.fill(0.0));
        self.bq = [Biquad::default(); 10];
        self.svf = [Svf::default(); 6];
        (self.lp, self.ap, self.fb, self.hold) = ([0.0; 8], [[0.0; 2]; 6], [0.0; 2], [0.0; 3]);
        (self.env, self.quiet) = (0.0, u32::MAX / 2);
    }

    /// Эффект спит, если звука давно нет. Возвращает false, если он ничего не делал.
    pub fn go(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) -> bool {
        let silent = peak(l, r) < 1e-6;
        // Эхо может молчать между повторами дольше трёх секунд.
        let limit = if self.kind == FxKind::Echo { 4.0 } else { 0.5 } * c.sr;
        if silent && self.quiet as f32 > limit {
            return false;
        }
        self.run(l, r, c);
        self.quiet = if silent && peak(l, r) < 1e-5 { self.quiet.saturating_add(l.len() as u32) } else { 0 };
        true
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        match self.kind {
            FxKind::Eq => self.eq(l, r, c),
            FxKind::Comp => self.comp(l, r, c),
            FxKind::Drive => self.drive(l, r, c),
            FxKind::Filter => self.filter(l, r, c),
            FxKind::Chorus => self.chorus(l, r, c),
            FxKind::Phaser => self.phaser(l, r, c),
            FxKind::Echo => self.echo(l, r, c),
            FxKind::Reverb => self.reverb(l, r, c),
            FxKind::Lofi => self.lofi(l, r, c),
            FxKind::Pump => self.pump(l, c, r),
            FxKind::Width => self.width(l, r, c),
            FxKind::Tune => self.tune(l, r, c),
            FxKind::Plugin => {}
        }
    }

    fn eq(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let (lo, low, mid, mf, high) = (self.p[0], self.p[1], self.p[2], self.p[3], self.p[4]);
        for s in 0..2 {
            let b = &mut self.bq[s * 4..s * 4 + 4];
            b[0].highpass(lo, c.sr);
            b[1].shelf(140.0, low, false, c.sr);
            b[2].peak(mf, 0.9, mid, c.sr);
            b[3].shelf(6500.0, high, true, c.sr);
        }
        let cut = lo > 21.0;
        for i in 0..l.len() {
            for (s, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                let mut y = *x;
                if cut {
                    y = self.bq[s * 4].run(y);
                }
                for q in 1..4 {
                    y = self.bq[s * 4 + q].run(y);
                }
                *x = y;
            }
        }
    }

    fn comp(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let (th, ratio) = (self.p[0], self.p[1].max(1.0));
        // Решение принимается раз в 8 сэмплов, между ними громкость меняется плавно.
        const N: usize = 8;
        let at = pole(self.p[2], c.sr / N as f32);
        let rl = pole(self.p[3], c.sr / N as f32);
        let mk = 10f32.powf(self.p[4] / 20.0);
        for (l, r) in l.chunks_mut(N).zip(r.chunks_mut(N)) {
            let x = peak(l, r).max(1e-6);
            let over = 20.0 * x.log10() - th;
            // Мягкое колено шириной 6 дБ.
            let gr = if over <= -3.0 {
                0.0
            } else if over < 3.0 {
                (over + 3.0).powi(2) / 12.0
            } else {
                over
            } * (1.0 - 1.0 / ratio);
            let k = if gr > self.env { at } else { rl };
            self.env = gr + (self.env - gr) * k;
            let g = 10f32.powf(-self.env / 20.0) * mk;
            let from = if self.time < 0.0 { g } else { self.time };
            let d = (g - from) / l.len() as f32;
            for i in 0..l.len() {
                let q = from + d * (i + 1) as f32;
                l[i] *= q;
                r[i] *= q;
            }
            self.time = g;
        }
    }

    fn drive(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let kind = self.p[0].round() as u32;
        let g = 1.0 + self.p[1] * self.p[1] * 30.0;
        let mk = 1.0 / soft(g * 0.5).max(0.45) * 0.55;
        let mix = self.p[3];
        let fg = svf_g(self.p[2], c.sr);
        for i in 0..l.len() {
            for (s, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                let d = *x * g;
                let y = match kind {
                    0 => soft(d + 0.15 * d.abs().min(1.0)),
                    1 => d.clamp(-0.8, 0.8) * 1.1,
                    _ => sin1(d * 0.25),
                };
                // Убираем постоянную составляющую от несимметричной лампы.
                self.fb[s] += (y - self.fb[s]) * 0.0008;
                let (y, _, _) = self.svf[s].run(y - self.fb[s], fg, 1.41);
                *x += (y * mk - *x) * mix;
            }
        }
    }

    fn filter(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let kind = self.p[0].round() as u32;
        let rate = RATE_TICKS[(self.p[4].round() as usize).min(6)];
        let k = 2.0 - 1.85 * self.p[2].powf(0.6);
        let tps = c.ticks_per_sample();
        let mut g = 0.0;
        for i in 0..l.len() {
            if i % 16 == 0 {
                let ph = if c.playing { ((c.tick + i as f64 * tps) / rate).fract() as f32 } else { self.ph };
                self.ph = (ph + (16.0 * tps / rate) as f32).fract();
                g = svf_g(self.p[1] * 2f32.powf(-sin1(ph + 0.25) * self.p[3] * 2.5), c.sr);
            }
            for (s, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                let (lo, b, h) = self.svf[s].run(*x, g, k);
                *x = match kind {
                    0 => self.svf[s + 2].run(lo, g, 1.6).0,
                    1 => h,
                    _ => b * 1.3,
                };
            }
        }
    }

    fn chorus(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let n = self.dl.len();
        let depth = self.p[1] * 0.006 * c.sr;
        let base = 0.009 * c.sr;
        let mix = self.p[2];
        for i in 0..l.len() {
            self.w = (self.w + 1) % n;
            self.dl[self.w] = l[i];
            self.dr[self.w] = r[i];
            self.ph = (self.ph + self.p[0] / c.sr).fract();
            let m = |o: f32| base + depth * (1.0 + sin1(self.ph + o));
            let a = tap(&self.dl, self.w, m(0.0)) + tap(&self.dr, self.w, m(0.33) * 1.3) * 0.6;
            let b = tap(&self.dr, self.w, m(0.5)) + tap(&self.dl, self.w, m(0.83) * 1.3) * 0.6;
            l[i] = l[i] * (1.0 - mix * 0.4) + a * mix * 0.65;
            r[i] = r[i] * (1.0 - mix * 0.4) + b * mix * 0.65;
        }
    }

    fn phaser(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let (depth, fb, mix) = (self.p[1], self.p[2], self.p[3]);
        let mut a = [0.0f32; 2];
        for i in 0..l.len() {
            if i % 8 == 0 {
                self.ph = (self.ph + self.p[0] * 8.0 / c.sr).fract();
                for (s, a) in a.iter_mut().enumerate() {
                    let f = 700.0 * 2f32.powf(sin1(self.ph + s as f32 * 0.2) * depth * 2.0);
                    let g = svf_g(f, c.sr);
                    *a = (g - 1.0) / (g + 1.0);
                }
            }
            for (s, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                let mut y = *x + self.fb[s] * fb;
                for st in &mut self.ap {
                    let o = a[s] * y + st[s];
                    st[s] = y - a[s] * o;
                    y = o;
                }
                self.fb[s] = soft(y);
                *x = *x * (1.0 - mix * 0.5) + y * mix * 0.6;
            }
        }
    }

    fn echo(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let n = self.dl.len();
        let ticks = RATE_TICKS[(self.p[0].round() as usize).min(6)];
        let want = ((ticks / c.ticks_per_sample()) as f32).min(n as f32 - 4.0);
        if self.time < 0.0 {
            self.time = want;
        }
        let (fb, cross, mix) = (self.p[1], self.p[3], self.p[4]);
        let g = svf_g(self.p[2], c.sr);
        let hp = svf_g(120.0, c.sr);
        let slide = pole(0.08, c.sr);
        for i in 0..l.len() {
            self.time = want + (self.time - want) * slide;
            let a = tap(&self.dl, self.w, self.time);
            let b = tap(&self.dr, self.w, self.time);
            let la = self.svf[0].run(a, g, 1.41).0;
            let fa = self.svf[2].run(la, hp, 1.41).2;
            let lb = self.svf[1].run(b, g, 1.41).0;
            let fbk = self.svf[3].run(lb, hp, 1.41).2;
            let mono = (l[i] + r[i]) * 0.5;
            self.w = (self.w + 1) % n;
            self.dl[self.w] = l[i] * (1.0 - cross) + mono * cross + soft(fa * (1.0 - cross) + fbk * cross) * fb;
            self.dr[self.w] = r[i] * (1.0 - cross) + soft(fbk * (1.0 - cross) + fa * cross) * if cross > 0.5 { 1.0 } else { fb };
            l[i] += a * mix * 1.2;
            r[i] += b * mix * 1.2;
        }
    }

    fn reverb(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let size = 0.35 + self.p[0] * 1.15;
        if self.time < 0.0 {
            self.time = size;
        }
        let damp = 0.12 + 0.8 * (1.0 - self.p[2]).powi(2);
        let pre = self.p[3] * c.sr;
        let mix = self.p[4];
        self.time = size + (self.time - size) * pole(0.15, c.sr / l.len() as f32);
        self.ph = (self.ph + 0.37 * l.len() as f32 / c.sr).fract();
        // Длины линий плывут очень медленно, хватает одного расчёта на блок.
        let mut rd = [(0usize, 0.0f32); 8];
        for (q, x) in rd.iter_mut().enumerate() {
            let d = LINES[q] * self.time * c.sr + sin1(self.ph + q as f32 * 0.125) * 7.0;
            let d = d.clamp(1.0, (self.lines[q].len() - 3) as f32);
            *x = (d as usize, d.fract());
        }
        let mut fb = [0.0f32; 8];
        for (q, f) in fb.iter_mut().enumerate() {
            *f = 0.001f32.powf(LINES[q] * size / self.p[1].max(0.1));
        }
        let hp = svf_g(150.0, c.sr);
        let n = self.dl.len();
        for i in 0..l.len() {
            self.w = if self.w + 1 >= n { 0 } else { self.w + 1 };
            self.dl[self.w] = l[i];
            self.dr[self.w] = r[i];
            let mut a = self.svf[0].run(tap(&self.dl, self.w, pre), hp, 1.41).2;
            let mut b = self.svf[1].run(tap(&self.dr, self.w, pre), hp, 1.41).2;
            // Ранние отражения из той же линии.
            let ea = tap(&self.dr, self.w, pre + 0.0113 * size * c.sr) + tap(&self.dl, self.w, pre + 0.0231 * size * c.sr);
            let eb = tap(&self.dl, self.w, pre + 0.0137 * size * c.sr) + tap(&self.dr, self.w, pre + 0.0197 * size * c.sr);
            a += ea * 0.35;
            b += eb * 0.35;
            let mut v = [0.0f32; 8];
            for q in 0..8 {
                let line = &self.lines[q];
                let (d, f) = rd[q];
                let at = self.lw[q] + line.len() - d;
                let at = if at >= line.len() { at - line.len() } else { at };
                let x0 = line[at];
                let x1 = line[if at == 0 { line.len() - 1 } else { at - 1 }];
                let x = x0 + (x1 - x0) * f;
                self.lp[q] += (x - self.lp[q]) * damp;
                v[q] = self.lp[q] * fb[q];
            }
            let (oa, ob) = (v[0] - v[2] + v[4] - v[6], v[1] - v[3] + v[5] - v[7]);
            // Смешивание Адамара: каждая линия питает все остальные.
            let mut step = 1;
            while step < 8 {
                for q in 0..8 {
                    if q & step == 0 {
                        let (x, y) = (v[q], v[q | step]);
                        v[q] = x + y;
                        v[q | step] = x - y;
                    }
                }
                step *= 2;
            }
            for q in 0..8 {
                self.lw[q] = if self.lw[q] + 1 >= self.lines[q].len() { 0 } else { self.lw[q] + 1 };
                let input = if q % 2 == 0 { a } else { b };
                let w = self.lw[q];
                self.lines[q][w] = v[q] * 0.353_553 + input * 0.4 + 1e-20;
            }
            l[i] = l[i] * (1.0 - mix * 0.5) + (oa * 1.1 + ea * 0.25) * mix;
            r[i] = r[i] * (1.0 - mix * 0.5) + (ob * 1.1 + eb * 0.25) * mix;
        }
    }

    fn lofi(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let n = self.dl.len();
        let q = 2f32.powf(self.p[0] - 1.0);
        let step = (self.p[1] / c.sr).min(1.0);
        let wow = self.p[2] * self.p[2] * 0.0035 * c.sr;
        let mix = self.p[4];
        let crackle = self.p[3];
        for i in 0..l.len() {
            self.w = (self.w + 1) % n;
            self.dl[self.w] = l[i];
            self.dr[self.w] = r[i];
            self.ph = (self.ph + 0.55 / c.sr).fract();
            self.ph2 = (self.ph2 + 6.3 / c.sr).fract();
            let d = 4.0 + wow * (1.0 + sin1(self.ph)) + wow * 0.12 * (1.0 + sin1(self.ph2));
            self.time += step;
            if self.time >= 1.0 || step >= 1.0 {
                self.time = self.time.fract().max(0.0);
                self.hold[0] = (tap(&self.dl, self.w, d) * q).round() / q;
                self.hold[1] = (tap(&self.dr, self.w, d) * q).round() / q;
            }
            // Треск появляется только вместе с музыкой, в тишине его нет.
            self.env = (self.env * 0.99995).max(l[i].abs());
            let pop = if self.rng.unit() < 9.0 / c.sr { self.rng.bi() } else { 0.0 };
            self.hold[2] = self.hold[2] * 0.72 + pop;
            let nz = (self.hold[2] * 0.35 + self.rng.bi() * 0.012) * crackle * (self.env * 3.0).min(1.0);
            l[i] += (self.hold[0] + nz - l[i]) * mix;
            r[i] += (self.hold[1] + nz * 0.8 - r[i]) * mix;
        }
    }

    fn pump(&mut self, l: &mut [f32], c: &Ctx, r: &mut [f32]) {
        let rate = RATE_TICKS[(self.p[1].round() as usize).min(6)];
        let tps = c.ticks_per_sample();
        let k = pole(0.004, c.sr);
        let mut g = 1.0;
        for i in 0..l.len() {
            if c.playing && i % 16 == 0 {
                let ph = ((c.tick + i as f64 * tps) / rate).fract() as f32;
                g = 1.0 - self.p[0] * (1.0 - ph).powf(self.p[2]);
            }
            self.env = g + (self.env - g) * k;
            l[i] *= self.env;
            r[i] *= self.env;
        }
    }

    fn width(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let g = svf_g(self.p[1], c.sr);
        for i in 0..l.len() {
            let m = (l[i] + r[i]) * 0.5;
            let s = (l[i] - r[i]) * 0.5;
            let s = self.svf[0].run(s, g, 1.41).2 * self.p[0];
            l[i] = m + s;
            r[i] = m - s;
        }
    }

    fn tune(&mut self, l: &mut [f32], r: &mut [f32], c: &Ctx) {
        let n = self.dl.len();
        let glide = pole(self.p[0], c.sr);
        let mix = self.p[2];
        for i in 0..l.len() {
            let x = (l[i] + r[i]) * 0.5;
            self.w = (self.w + 1) % n;
            self.dl[self.w] = x;
            // Поиск высоты на вдвое меньшей частоте.
            self.hold[0] += (x - self.hold[0]) * 0.35;
            self.det_n += 1;
            if self.det_n % 2 == 0 {
                let m = self.det.len();
                self.det_w = (self.det_w + 1) % m;
                self.det[self.det_w] = self.hold[0];
            }
            if self.det_n >= 768 {
                self.det_n = 0;
                self.detect(c);
            }
            self.ratio = self.want + (self.ratio - self.want) * glide;
            // Два «зерна» с перекрёстным затуханием. Окно кратно периоду, поэтому стык не слышен.
            let per = if self.period > 0.0 { self.period } else { c.sr / 150.0 };
            let win = per * 2.0 * (0.018 * c.sr / (per * 2.0)).ceil().max(1.0);
            self.grain += (1.0 - self.ratio) / win;
            self.grain -= self.grain.floor();
            let g2 = (self.grain + 0.5).fract();
            let a = tap(&self.dl, self.w, 2.0 + self.grain * win);
            let b = tap(&self.dl, self.w, 2.0 + g2 * win);
            let w = 0.5 - 0.5 * sin1(self.grain + 0.25);
            let y = a * w + b * (1.0 - w);
            l[i] += (y - l[i]) * mix;
            r[i] += (y - r[i]) * mix;
        }
    }

    /// Метод YIN: ищет период, при котором сигнал повторяет сам себя.
    fn detect(&mut self, c: &Ctx) {
        let sr = c.sr / 2.0;
        let m = self.det.len();
        let at = |i: usize| self.det[(self.det_w + 1 + i) % m];
        let energy: f32 = (0..YIN_WIN).map(|i| at(i) * at(i)).sum::<f32>() / YIN_WIN as f32;
        let shift = 2f32.powf(self.p[1] / 12.0);
        if energy < 1e-6 {
            self.want = shift;
            return;
        }
        let lo = (sr / 900.0) as usize;
        let mut acc = 0.0;
        let mut d = [1.0f32; YIN_LAG + 1];
        for lag in 1..=YIN_LAG {
            let mut s = 0.0;
            for i in (0..YIN_WIN).step_by(2) {
                let q = at(i) - at(i + lag);
                s += q * q;
            }
            acc += s;
            d[lag] = if acc > 0.0 { s * lag as f32 / acc } else { 1.0 };
        }
        let mut lag = lo.max(2);
        while lag < YIN_LAG && d[lag] > 0.16 {
            lag += 1;
        }
        while lag + 1 < YIN_LAG && d[lag + 1] < d[lag] {
            lag += 1;
        }
        if lag >= YIN_LAG - 1 {
            // Согласная или шум: ничего не подтягиваем.
            self.want = shift;
            return;
        }
        let (a, b, e) = (d[lag - 1], d[lag], d[lag + 1]);
        let den = a - 2.0 * b + e;
        let off = if den.abs() > 1e-9 { 0.5 * (a - e) / den } else { 0.0 };
        let per = lag as f32 + off.clamp(-1.0, 1.0);
        self.period = per * 2.0;
        let key = 69.0 + 12.0 * (sr / per / 440.0).log2();
        let mut best = key.round();
        let mut dist = f32::MAX;
        for k in (key.floor() as i32 - 6)..=(key.floor() as i32 + 7) {
            let q = (k as f32 - key).abs();
            if c.scale >> k.rem_euclid(12) & 1 == 1 && q < dist {
                dist = q;
                best = k as f32;
            }
        }
        self.want = 2f32.powf((best - key) / 12.0) * shift;
    }
}
