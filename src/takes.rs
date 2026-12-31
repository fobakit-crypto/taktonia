//! Дубли: несколько записей одного места подряд. Все лежат в одной записи дорожки,
//! а то, что звучит, собрано из них обычными кусками.
use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::tape::{self, Cut};
use crate::tempo::Clock;
use crate::voice::Sample;

/// Один дубль: где он стоит в треке и какую часть общей записи занимает.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Take {
    pub t: u32,
    pub from: f64,
    pub secs: f64,
}

/// Тишина между дублями в общей записи, в секундах.
const GAP: f64 = 0.1;
/// Круг короче этого, в секундах, это уже не дубль: просто не сразу нажали «Стоп».
const SHORT: f64 = 1.0;

impl Take {
    pub fn cut(&self, id: u32) -> Cut {
        Cut { from: self.from, ..Cut::new(id, self.t, self.secs) }
    }

    /// Чинит числа из файла. `false` значит, что дубля больше нет.
    pub fn sanitize(&mut self) -> bool {
        self.cut(0).sanitize()
    }
}

/// Делит запись на круги. `lap` по месту в треке отвечает, где круг кончится и куда вернётся.
pub fn passes(secs: f64, t: u32, lap: &dyn Fn(u32) -> Option<(u32, u32)>, c: &Clock) -> Vec<Take> {
    let (mut out, mut at, mut from) = (vec![], t, 0.0);
    while secs - from > 0.0 {
        let next = lap(at).filter(|x| x.0 > at);
        let len = next.map_or(f64::MAX, |x| c.sec(x.0 as f64) - c.sec(at as f64)).min(secs - from);
        if len >= SHORT || out.is_empty() && from + len >= secs {
            out.push(Take { t: at, from, secs: len });
        }
        from += len;
        at = next.map_or(at, |x| x.1);
    }
    if out.is_empty() {
        // Круг совсем короткий: вся запись остаётся одним дублем.
        out.push(Take { t, from: 0.0, secs });
    }
    out
}

/// Дописывает новую запись после старой. Возвращает общую и секунду, с которой в ней идёт новая.
pub fn join(old: &Sample, new: &Sample) -> (Sample, f64) {
    let at = old.l.len() + (GAP * old.sr as f64) as usize;
    let one = |a: &[f32], b: &[f32]| {
        let b = to_rate(b, new.sr, old.sr);
        let mut v = Vec::with_capacity(at + b.len());
        v.extend_from_slice(a);
        v.resize(at, 0.0);
        v.extend(b);
        v
    };
    (Sample::new(old.sr, one(&old.l, &new.l), one(&old.r, &new.r)), at as f64 / old.sr as f64)
}

/// Переводит запись на другую частоту: микрофон могли сменить между дублями.
fn to_rate(v: &[f32], from: f32, to: f32) -> Vec<f32> {
    if from == to {
        return v.to_vec();
    }
    let k = from as f64 / to as f64;
    let cut = (1.0 / k).min(1.0);
    let half = (16.0 / cut).ceil();
    let pi = std::f64::consts::PI;
    (0..(v.len() as f64 / k) as usize)
        .map(|i| {
            let p = i as f64 * k;
            let (a, b) = ((p - half).ceil().max(0.0) as usize, ((p + half) as usize).min(v.len().saturating_sub(1)));
            (a..=b)
                .map(|j| {
                    let d = j as f64 - p;
                    let x = pi * d * cut;
                    let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                    v[j] as f64 * sinc * cut * (0.5 + 0.5 * (pi * d / half).cos())
                })
                .sum::<f64>() as f32
        })
        .collect()
}

/// Берёт дубль `k` в трек: целиком или только между тиками `span`. Возвращает номер куска.
pub fn pick(t: &mut Track, k: usize, span: Option<(u32, u32)>, id: &mut u32, c: &Clock) -> Option<u32> {
    let take = *t.takes.get(k)?;
    let mut x = take.cut(*id + 1);
    if let Some((a, b)) = span {
        if a as f64 >= x.end(c) || b <= x.t || a >= b {
            return None;
        }
        if a > x.t {
            x.trim_left(a, c);
        }
        if (b as f64) < x.end(c) {
            x.trim_right(b as f64, take.from + take.secs, c);
        }
    }
    *id += 1;
    // Громкость и высоту наследуем у того, что звучало здесь раньше.
    if let Some(q) = t.cuts.iter().find(|q| q.end(c) > x.t as f64 && (q.t as f64) < x.end(c)) {
        (x.db, x.pitch) = (q.db, q.pitch);
    }
    tape::put(&mut t.cuts, x, id, c);
    glue(&mut t.cuts, c);
    t.cuts.iter().find(|q| q.t <= x.t && q.end(c) > x.t as f64).map(|q| q.id)
}

/// Склеивает соседние куски, если второй продолжает первый с того же места записи.
fn glue(v: &mut Vec<Cut>, c: &Clock) {
    let mut out: Vec<Cut> = vec![];
    for b in v.drain(..) {
        if let Some(a) = out.last_mut() {
            let near = (a.end(c) - b.t as f64).abs() <= 1.0 && (a.from + a.secs - b.from).abs() < 0.004;
            if near && (a.bpm, a.pitch, a.db, a.mute) == (b.bpm, b.pitch, b.db, b.mute) && a.fade[1] == 0.0 && b.fade[0] == 0.0 {
                a.secs = b.from + b.secs - a.from;
                a.fade[1] = b.fade[1];
                continue;
            }
        }
        out.push(b);
    }
    *v = out;
}

/// Какие секунды дубля `k` звучат в треке.
pub fn used(t: &Track, k: usize) -> Vec<(f64, f64)> {
    let Some(x) = t.takes.get(k) else { return vec![] };
    t.cuts.iter().filter(|c| !c.mute).map(|c| (c.from.max(x.from), (c.from + c.secs).min(x.from + x.secs))).filter(|s| s.1 - s.0 > 0.004).collect()
}

/// Убирает дубль из списка вместе с его кусками. Сама запись остаётся в файле.
pub fn drop_take(t: &mut Track, k: usize) {
    if k < t.takes.len() {
        let x = t.takes.remove(k);
        t.cuts.retain(|c| c.from + c.secs <= x.from + 0.004 || c.from >= x.from + x.secs - 0.004);
    }
}

/// Проверка для `--check`.
pub fn tests() -> Vec<(bool, String)> {
    use crate::check::cents_at;
    use crate::engine::*;
    use crate::params::InstKind;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32};
    const SR: f32 = 48000.0;
    let mut out = vec![];
    let c = Clock::flat(120.0);

    // Трек из восьми тактов по две секунды играет по кругу, запись начали с третьего такта.
    let round = |t: u32| (t < BAR * 8).then_some((BAR * 8, 0));
    let v = passes(30.0, BAR * 2, &round, &c);
    let short: Vec<(u32, f64, f64)> = v.iter().map(|x| (x.t / BAR, x.from, x.secs)).collect();
    let one = passes(30.0, BAR * 2, &|_| None, &c);
    let late = passes(12.4, BAR * 2, &round, &c);
    let tiny = passes(0.5, 0, &round, &c);
    let ok = short == [(2, 0.0, 12.0), (0, 12.0, 16.0), (0, 28.0, 2.0)] && one.len() == 1 && late.len() == 1 && tiny.len() == 1;
    out.push((ok, format!("Запись по кругу делится на дубли: {short:?}")));

    let tone = |sr: f32, hz: f32, secs: f32| {
        let v: Vec<f32> = (0..(sr * secs) as usize).map(|i| (i as f32 * hz * std::f32::consts::TAU / sr).sin() * 0.3).collect();
        Sample::new(sr, v.clone(), v)
    };
    // Второй дубль записан на другой частоте.
    let (both, at) = join(&tone(SR, 220.0, 8.0), &tone(44100.0, 330.0, 8.0));
    let from = (at * SR as f64) as usize;
    let st: Vec<f32> = both.l[from + 4800..from + 4800 + 48000].iter().flat_map(|x| [*x, *x]).collect();
    let cents = cents_at(&st, 330.0);
    let top = both.l[from + 4800..from + 52800].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let gap = both.l[(SR * 8.0) as usize + 10..from - 10].iter().all(|x| *x == 0.0);
    out.push((cents.is_some_and(|x| x.abs() < 6.0) && (top - 0.3).abs() < 0.01 && gap, format!("Дубль с другой частотой звучит на своей высоте: {cents:?} центов, громкость {top:.3}")));

    let mut p = Project { bpm: 120.0, master_vol: 0.6, ..Default::default() };
    let mut inst = Instrument::new(InstKind::Sampler);
    inst.sample = "v".into();
    let i = p.add_track("v", inst);
    p.next_id = 50;
    p.tracks[i].takes = vec![Take { t: 0, from: 0.0, secs: 8.0 }, Take { t: 0, from: at, secs: 8.0 }];
    let bank = Arc::new(Bank::from([("v".to_string(), Arc::new(both))]));
    let mut id = 50;
    let mut take = |p: &mut Project, k: usize, span: Option<(u32, u32)>| {
        pick(&mut p.tracks[i], k, span, &mut id, &c);
        p.tracks[i].cuts.iter().map(|x| (x.t / BAR, (x.secs * 10.0).round() / 10.0, x.from >= at)).collect::<Vec<_>>()
    };
    take(&mut p, 0, None);
    let a = take(&mut p, 1, Some((BAR, BAR * 2)));
    let used_ = (used(&p.tracks[i], 0).len(), used(&p.tracks[i], 1).iter().map(|x| x.1 - x.0).sum::<f64>());
    let mix = p.clone();
    let b = take(&mut p, 0, Some((BAR / 2, BAR * 3)));
    let whole = take(&mut p, 1, None);
    let none = take(&mut p, 1, Some((BAR * 5, BAR * 6)));
    let ok = a == [(0, 2.0, false), (1, 2.0, true), (2, 4.0, false)] && b == [(0, 8.0, false)] && whole == [(0, 8.0, true)] && none == whole;
    out.push((ok && used_.0 == 2 && (used_.1 - 2.0).abs() < 0.01, format!("Из дублей собирается один: {a:?}, вернули обратно: {b:?}")));

    let snap = Snapshot::new(mix, bank, Arc::default());
    let v = render(snap, SR, &AtomicU32::new(0), &AtomicBool::new(false)).unwrap_or_default();
    let bar = |b: usize, hz: f32| cents_at(&v[(b * 96000 + 9600) * 2..(b * 96000 + 57600) * 2], hz).is_some_and(|x| x.abs() < 6.0);
    // Самый резкий скачок волны рядом со швами против обычного.
    let jump = |a: usize, b: usize| (a..b).map(|i| (v[i * 2 + 2] - v[i * 2]).abs()).fold(0.0, f32::max);
    let (seam, usual) = (jump(95000, 97000).max(jump(191000, 193000)), jump(110000, 150000));
    out.push((bar(0, 220.0) && bar(1, 330.0) && bar(2, 220.0) && seam < usual * 1.5, format!("Слышен выбранный дубль, швы без щелчков: скачок {seam:.4} против обычного {usual:.4}")));

    let mut q = p.clone();
    drop_take(&mut q.tracks[i], 1);
    out.push((q.tracks[i].takes.len() == 1 && q.tracks[i].cuts.is_empty(), "Удалённый дубль уходит вместе со своими кусками".into()));
    crate::edit::insert_bars(&mut q, 0, 2);
    let moved = q.tracks[i].takes[0].t == BAR * 2;
    let json = serde_json::to_string(&p).unwrap_or_default();
    let back: Project = serde_json::from_str(&json).unwrap_or_default();
    out.push((moved && back == p, "Дубли едут вместе с тактами и сохраняются в проекте".into()));
    out
}