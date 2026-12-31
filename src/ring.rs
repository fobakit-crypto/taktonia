//! Повтор куска: какая часть трека играет по кругу.
use serde::{Deserialize, Serialize};

use crate::model::*;

/// Кусок трека от тика `t` до тика `end`. Выключенный остаётся на линейке, но не действует.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Zone {
    pub t: u32,
    pub end: u32,
    pub on: bool,
}

impl Project {
    /// Чинит кусок из файла: пустых и бесконечных не бывает.
    pub fn fix_zone(&mut self) {
        let last = 2000 * self.bar();
        self.zone = self.zone.map(|z| Zone { end: z.end.min(last), ..z }).filter(|z| z.end >= z.t + STEP);
    }

    /// Где игра с места `at` упрётся в конец круга и куда оттуда вернётся.
    pub fn lap(&self, at: u32, looped: bool) -> Option<(u32, u32)> {
        if let Some(z) = self.zone.filter(|z| z.on && at < z.end) {
            return Some((z.end, z.t));
        }
        let end = self.song_bars() * self.bar();
        (looped && end > at).then_some((end, 0))
    }

    /// Кусок переезжает вместе с музыкой, когда такты вставляют, вырезают или меняют их длину.
    pub fn move_zone(&mut self, place: impl Fn(u32) -> u32) {
        self.zone = self.zone.map(|z| Zone { t: place(z.t), end: place(z.end), ..z }).filter(|z| z.end >= z.t + STEP);
    }
}

/// Проверка для `--check`.
pub fn tests() -> Vec<(bool, String)> {
    use crate::engine::*;
    use crate::params::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32};
    const SR: f32 = 48000.0;
    // Один такт при темпе 120 длится ровно две секунды.
    const LONG: usize = 96_000;
    let mut out = vec![];
    let snap = |p: &Project| Snapshot::new(p.clone(), Arc::new(Bank::new()), Arc::default());
    // Четыре такта, в каждом своя нота, и ещё одна тянется через весь трек.
    let song = |pad: bool| {
        let mut p = Project { bpm: 120.0, master_vol: 0.5, ..Default::default() };
        p.ready();
        let x = p.add_part("p", 4);
        p.parts[x].clips.push(Clip { bar: 0, len: 4, off: 0 });
        // Для длинной ноты берём орган: он тянется ровно, и на нём слышен любой щелчок.
        let i = p.add_track("t", Instrument::new(if pad { InstKind::Organ } else { InstKind::Wave }));
        let id = p.tracks[i].id;
        let mut v: Vec<Note> = (0..4).map(|k| Note { t: k * BAR + STEP * 4, len: STEP * 4, key: 60 + k as u8 * 5, vel: 0.8, ..Note::default() }).collect();
        if pad {
            v = vec![Note { t: 0, len: BAR * 4, key: 50, vel: 0.8, ..Note::default() }];
        }
        p.parts[x].notes.insert(id, v);
        p.zone = Some(Zone { t: BAR, end: BAR * 3, on: true });
        p
    };
    let play = |s: Snapshot, from: f64, secs: usize, looped: bool| {
        let mut e = Engine::new(SR, s);
        e.loop_song = looped;
        e.cmd(Cmd::Play(Mode::Song, from));
        let mut v = vec![0.0f32; secs * 96_000];
        // Куски разной длины, как у настоящих звуковых карт.
        let mut at = 0;
        for k in 0.. {
            let n = [960, 1024, 882, 448][k % 4].min(v.len() - at);
            if n == 0 {
                break;
            }
            e.process(&mut v[at..at + n], None);
            at += n;
        }
        (v, e.pos, e.playing)
    };
    let level = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt();
    // Сила одной частоты в куске записи.
    let tone = |v: &[f32], key: u8| {
        let w = std::f32::consts::TAU * 440.0 * 2f32.powf((key as f32 - 69.0) / 12.0) / SR;
        let (mut a, mut b) = (0.0f32, 0.0f32);
        for (i, f) in v.chunks_exact(2).enumerate() {
            let (s, c) = (w * i as f32).sin_cos();
            a += f[0] * s;
            b += f[0] * c;
        }
        (a * a + b * b).sqrt() / (v.len() / 2).max(1) as f32
    };
    let bar = |v: &[f32], k: usize| v[k * LONG * 2..(k + 1) * LONG * 2].to_vec();

    let p = song(false);
    let (v, _, on) = play(snap(&p), BAR as f64, 20, false);
    // Такты по порядку: второй, третий, второй, третий...
    let order = (0..10).all(|k| {
        let (b, want) = (bar(&v, k), 65 + (k % 2) as u8 * 5);
        tone(&b, want) > 5.0 * tone(&b, 135 - want).max(tone(&b, 60)).max(tone(&b, 75))
    });
    out.push((order && on, format!("повтор куска: десять тактов по кругу, играют только второй и третий: {order}, не остановился: {on}")));
    let start = |v: &[f32]| v.chunks_exact(2).position(|f| f[0].abs() > 1e-3).unwrap_or(0) as i64;
    let slip = (start(&bar(&v, 8)) - start(&bar(&v, 0))).abs();
    out.push((slip <= 6, format!("повтор куска: за четыре круга ноты сместились на {slip} отсчётов")));

    // Старт раньше куска входит в него, старт после играет до конца трека.
    let (v, _, _) = play(snap(&p), 0.0, 12, true);
    let early = [60, 65, 70, 65, 70].iter().enumerate().all(|(k, key)| tone(&bar(&v, k), *key) > 5.0 * tone(&bar(&v, k), if *key == 60 { 65 } else { 60 }));
    let (v, _, on) = play(snap(&p), (BAR * 3) as f64, 4, false);
    let late = tone(&bar(&v, 0), 75) > 5.0 * tone(&bar(&v, 0), 65) && !on;
    out.push((early && late, format!("повтор куска: старт до него {early}, старт после него {late}")));

    // Нота, начатая до куска, звучит на каждом круге и не щёлкает на стыке.
    let (v, _, _) = play(snap(&song(true)), BAR as f64, 14, true);
    let quiet = (0..7).map(|k| level(&bar(&v, k)[LONG / 10..])).fold(f32::MAX, f32::min);
    let jump = |a: usize, b: usize| (a..b).map(|i| (v[i * 2] - v[i * 2 - 2]).abs()).fold(0.0, f32::max);
    let (seam, usual) = (jump(LONG * 4 - 200, LONG * 4 + 2000), jump(LONG * 3, LONG * 3 + 9600));
    // Конец прежней ноты и начало новой на миг звучат вместе, поэтому запас в два с лишним раза.
    out.push((quiet > 0.01 && seam < usual * 2.5, format!("повтор куска: длинная нота слышна на каждом круге ({quiet:.3}), стык {seam:.4} против обычных {usual:.4}")));

    // Замороженная дорожка ходит по тому же кругу.
    let b = crate::ice::bare(&p, 0);
    let ready = bounce(snap(&b), SR, &AtomicBool::new(false)).unwrap_or_default();
    let ice = Arc::new(crate::ice::Ice::new(b, SR, &ready));
    let (v, _, _) = play(snap(&p).iced(vec![Some(ice)]), BAR as f64, 12, true);
    let cold = (0..6).all(|k| {
        let want = 65 + (k % 2) as u8 * 5;
        tone(&bar(&v, k), want) > 5.0 * tone(&bar(&v, k), 135 - want).max(tone(&bar(&v, k), 75))
    });
    let same = (start(&bar(&v, 4)) - start(&bar(&v, 0))).abs();
    out.push((cold && same <= 4, format!("повтор куска: замороженная дорожка играет те же такты: {cold}, сдвиг {same}")));

    // Экспорт кусок не замечает, и сама дорожка из-за него не размораживается.
    let mut free = p.clone();
    free.zone = None;
    let full = |p: &Project| render(snap(p), SR, &AtomicU32::new(0), &AtomicBool::new(false)).unwrap_or_default();
    let (a, b, c) = (full(&p), full(&free), full(&free));
    let gap = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
    // Два одинаковых экспорта тоже могут отличаться последним знаком: дорожки считаются на разных ядрах.
    let (ab, bc) = (gap(&a, &b), gap(&b, &c));
    out.push((a.len() == b.len() && a.len() >= LONG * 8 && ab <= bc.max(1e-6), format!("повтор куска: экспорт весь и такой же, {} и {} отсчётов, разница {ab:.7}, у двух одинаковых {bc:.7}", a.len() / 2, b.len() / 2)));
    out.push((crate::ice::bare(&p, 0) == crate::ice::bare(&free, 0), "повтор куска: заморозка его не замечает".into()));

    // Дубли по кругу внутри куска и правка тактов.
    let c = crate::tempo::Clock::new(&p);
    let v = crate::takes::passes(9.5, BAR, &|t| p.lap(t, true), &c);
    let laps = v.len() == 3 && v.iter().all(|x| x.t == BAR) && (v[1].from - 4.0).abs() < 1e-6;
    out.push((laps, format!("повтор куска: запись голоса разбита на дубли по кругу: {:?}", v.iter().map(|x| x.secs).collect::<Vec<_>>())));
    let at = |p: &Project| p.zone.map(|z| (z.t / BAR, z.end / BAR));
    let (mut q, mut w, mut e) = (p.clone(), p.clone(), p.clone());
    crate::edit::insert_bars(&mut q, 2, 4);
    crate::edit::remove_bars(&mut w, 0, 2);
    crate::edit::remove_bars(&mut e, 1, 2);
    out.push((at(&q) == Some((1, 7)) && at(&w) == Some((0, 1)) && at(&e).is_none(), format!("повтор куска: после вставки {:?}, после вырезания {:?} и {:?}", at(&q), at(&w), at(&e))));
    out
}