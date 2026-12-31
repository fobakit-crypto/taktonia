//! Инструменты пианоролла и плейлиста: чистые функции над нотами и блоками, без интерфейса.
use crate::dsp::Rng;
use crate::model::*;
use crate::params::InstKind;
use crate::tape::{self, Cut};
use crate::tempo::Clock;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    Quantize,
    Starts,
    Legato,
    Staccato,
    Chop,
    Glue,
    Stretch,
    Squeeze,
    Humanize,
    Strum,
    Arpeggiate,
    InvertUp,
    InvertDown,
    OctaveUp,
    OctaveDown,
    FlipTime,
    FlipPitch,
    Random,
    FadeIn,
    FadeOut,
    Mute,
}

pub struct Tool {
    pub op: Op,
    pub group: &'static str,
    pub name: &'static str,
    pub keys: &'static str,
}

const fn t(group: &'static str, op: Op, name: &'static str, keys: &'static str) -> Tool {
    Tool { op, group, name, keys }
}

pub const TOOLS: [Tool; 21] = [
    t("Timing", Op::Quantize, "Quantize", "Ctrl+Q"),
    t("Timing", Op::Starts, "Quantize start only", ""),
    t("Timing", Op::Legato, "Legato", "Ctrl+L"),
    t("Timing", Op::Staccato, "Staccato", ""),
    t("Timing", Op::Chop, "Chop into steps", "Ctrl+U"),
    t("Timing", Op::Glue, "Glue together", "Ctrl+G"),
    t("Timing", Op::Stretch, "Twice as long", ""),
    t("Timing", Op::Squeeze, "Twice as short", ""),
    t("Timing", Op::Humanize, "Humanize", "Alt+H"),
    t("Chords", Op::Strum, "Strum", "Alt+S"),
    t("Chords", Op::Arpeggiate, "Arpeggiate", "Alt+A"),
    t("Chords", Op::InvertUp, "Invert up", ""),
    t("Chords", Op::InvertDown, "Invert down", ""),
    t("Notes", Op::OctaveUp, "Octave up", "Shift+↑"),
    t("Notes", Op::OctaveDown, "Octave down", "Shift+↓"),
    t("Notes", Op::FlipTime, "Reverse", ""),
    t("Notes", Op::FlipPitch, "Flip upside down", "Alt+Y"),
    t("Notes", Op::Mute, "Mute or unmute", "Alt+M"),
    t("Velocity", Op::Random, "Random velocity", "Alt+R"),
    t("Velocity", Op::FadeIn, "Crescendo", ""),
    t("Velocity", Op::FadeOut, "Decrescendo", ""),
];

/// Ноты, которые начинаются вместе, то есть аккорды.
fn chords(v: &[Note]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![];
    for (i, n) in v.iter().enumerate() {
        match out.last_mut() {
            Some(g) if v[g[0]].t == n.t => g.push(i),
            _ => out.push(vec![i]),
        }
    }
    out
}

/// Применяет инструмент к отмеченным нотам. Возвращает их новые номера.
pub fn apply(op: Op, v: &mut Vec<Note>, pick: &[usize], grid: u32, end: u32, bar: u32, rng: &mut Rng) -> Vec<usize> {
    let mut a: Vec<Note> = pick.iter().filter_map(|i| v.get(*i).copied()).collect();
    if a.is_empty() || end == 0 {
        return vec![];
    }
    let mut k = 0;
    v.retain(|_| {
        k += 1;
        !pick.contains(&(k - 1))
    });
    a.sort_by_key(|n| (n.t, n.key));
    let grid = grid.max(1);
    let (lo, hi) = (a[0].t, a.iter().map(|n| n.t + n.len).max().unwrap_or(end));
    match op {
        Op::Quantize | Op::Starts => {
            for n in &mut a {
                n.t = ((n.t + grid / 2) / grid * grid).min(end.saturating_sub(grid));
                if op == Op::Quantize {
                    n.len = ((n.len + grid / 2) / grid * grid).max(grid);
                }
            }
        }
        Op::Legato => {
            let starts: Vec<u32> = a.iter().map(|n| n.t).collect();
            for n in &mut a {
                let next = starts.iter().copied().find(|t| *t > n.t).unwrap_or((n.t / bar + 1) * bar);
                n.len = next - n.t;
            }
        }
        Op::Staccato => a.iter_mut().for_each(|n| n.len = (n.len / 2).max(6)),
        Op::Chop => {
            a = a.iter().flat_map(|n| (0..n.len.div_ceil(grid)).map(move |k| Note { t: n.t + k * grid, len: grid.min(n.len - k * grid), slide: if k == 0 { n.slide } else { 0 }, ..*n })).collect();
        }
        Op::Glue => {
            a.sort_by_key(|n| (n.key, n.t));
            let mut out: Vec<Note> = vec![];
            for n in a {
                match out.last_mut() {
                    Some(x) if x.key == n.key && n.t <= x.t + x.len + grid / 2 => x.len = x.len.max(n.t + n.len - x.t),
                    _ => out.push(n),
                }
            }
            a = out;
        }
        Op::Stretch => a.iter_mut().for_each(|n| (n.t, n.len) = (lo + (n.t - lo) * 2, n.len * 2)),
        Op::Squeeze => a.iter_mut().for_each(|n| (n.t, n.len) = (lo + (n.t - lo) / 2, (n.len / 2).max(1))),
        Op::Humanize => {
            for n in &mut a {
                n.t = (n.t as i32 + (rng.bi() * 4.0).round() as i32).max(0) as u32;
                n.vel = (n.vel + rng.bi() * 0.1).clamp(0.1, 1.0);
            }
        }
        Op::Strum => {
            for g in chords(&a) {
                for (k, i) in g.into_iter().enumerate() {
                    let late = (k as u32 * 4).min(a[i].len.saturating_sub(1));
                    a[i].t += late;
                    a[i].len -= late;
                }
            }
        }
        Op::Arpeggiate => {
            let mut out = vec![];
            for g in chords(&a) {
                let stop = g.iter().map(|i| a[*i].t + a[*i].len).max().unwrap_or(0);
                let n = if g.len() > 1 { (stop - a[g[0]].t).div_ceil(grid) } else { 1 };
                for k in 0..n {
                    let x = a[g[k as usize % g.len()]];
                    let len = if g.len() > 1 { grid.min(stop - x.t - k * grid) } else { x.len };
                    out.push(Note { t: x.t + k * grid, len, slide: 0, ..x });
                }
            }
            a = out;
        }
        Op::InvertUp | Op::InvertDown => {
            for g in chords(&a) {
                let up = op == Op::InvertUp;
                let i = if up { g[0] } else { g[g.len() - 1] };
                let key = a[i].key as i32 + if up { 12 } else { -12 };
                if (0..128).contains(&key) {
                    a[i].key = key as u8;
                }
            }
        }
        Op::OctaveUp | Op::OctaveDown => {
            let d = if op == Op::OctaveUp { 12 } else { -12 };
            if a.iter().all(|n| (12..=119).contains(&(n.key as i32 + d))) {
                a.iter_mut().for_each(|n| n.key = (n.key as i32 + d) as u8);
            }
        }
        Op::FlipTime => a.iter_mut().for_each(|n| n.t = lo + hi - n.t - n.len),
        Op::FlipPitch => {
            let (x, y) = (a.iter().map(|n| n.key).min().unwrap_or(0), a.iter().map(|n| n.key).max().unwrap_or(0));
            a.iter_mut().for_each(|n| n.key = x + (y - n.key));
        }
        Op::Random => a.iter_mut().for_each(|n| n.vel = 0.45 + rng.unit() * 0.55),
        Op::FadeIn | Op::FadeOut => {
            let span = (hi - lo).max(1) as f32;
            for n in &mut a {
                let k = (n.t - lo) as f32 / span;
                n.vel = 0.3 + 0.7 * if op == Op::FadeIn { k } else { 1.0 - k };
            }
        }
        Op::Mute => {
            let on = a.iter().any(|n| !n.mute);
            a.iter_mut().for_each(|n| n.mute = on);
        }
    }
    a.retain(|n| n.t < end);
    for n in &mut a {
        n.len = n.len.clamp(1, end - n.t);
    }
    let from = v.len();
    v.extend(a);
    (from..v.len()).collect()
}

/// Через сколько тиков фрагмент естественно повторить: шаг, доля, полтакта или целые такты.
pub fn period(v: &[Note], m: &Meter) -> u32 {
    let bar = m.bar();
    let lo = v.iter().map(|n| n.t).min().unwrap_or(0);
    let hi = v.iter().map(|n| n.t + n.len).max().unwrap_or(0);
    // Хвост последней ноты может чуть заходить за границу, это не новая доля.
    let fits = |p: u32| hi <= lo / p * p + p + p / 8;
    let short = [STEP, STEP * 2, m.beat(), m.beat() * 2].into_iter().filter(|p| bar.is_multiple_of(*p)).find(|p| fits(*p));
    short.unwrap_or_else(|| (hi - lo / bar * bar).saturating_sub(bar / 8).div_ceil(bar).max(1) * bar)
}

/// Одинаковые ноты не звучат внахлёст: прежняя кончается там, где началась новая.
/// `mine` это ноты, которые только что тронули. Возвращает их новые номера.
pub fn untangle(v: &mut Vec<Note>, mine: &[usize]) -> Vec<usize> {
    let own: Vec<Note> = mine.iter().filter_map(|i| v.get(*i).copied()).collect();
    let mut keep = vec![true; v.len()];
    for (i, x) in v.iter_mut().enumerate() {
        if mine.contains(&i) {
            continue;
        }
        for n in own.iter().filter(|n| n.key == x.key) {
            if x.t == n.t {
                keep[i] = false;
            } else if x.t < n.t && x.t + x.len > n.t {
                x.len = n.t - x.t;
            }
        }
    }
    for &i in mine {
        let Some(n) = v.get(i).copied() else { continue };
        let next = v.iter().enumerate().filter(|(k, x)| *k != i && keep[*k] && x.key == n.key && x.t > n.t).map(|(_, x)| x.t).min();
        if let Some(next) = next {
            v[i].len = n.len.min(next - n.t);
        }
    }
    let now = mine.iter().filter(|i| **i < keep.len()).map(|i| keep[..*i].iter().filter(|k| **k).count()).collect();
    let mut i = 0;
    v.retain(|_| {
        i += 1;
        keep[i - 1]
    });
    now
}

/// Разрезает все ноты, которые звучат в момент `at` на клавишах от `lo` до `hi`.
pub fn slice(v: &mut Vec<Note>, at: u32, lo: u8, hi: u8) -> bool {
    let from = v.len();
    for i in 0..from {
        let n = v[i];
        if (lo..=hi).contains(&n.key) && at > n.t && at < n.t + n.len {
            v[i].len = at - n.t;
            v.push(Note { t: at, len: n.t + n.len - at, slide: 0, ..n });
        }
    }
    v.len() > from
}

/// Повторяет ноты каждые `step` тиков, пока копии начинаются раньше `end`. Возвращает номера копий.
pub fn repeat(v: &mut Vec<Note>, pick: &[usize], step: u32, end: u32, times: u32) -> Vec<usize> {
    let src: Vec<Note> = pick.iter().filter_map(|i| v.get(*i).copied()).collect();
    let from = v.len();
    for k in 1..=times {
        let next: Vec<Note> = src.iter().map(|n| Note { t: n.t + k * step.max(1), ..*n }).filter(|n| n.t < end).collect();
        if next.is_empty() {
            break;
        }
        v.extend(next);
    }
    (from..v.len()).collect()
}

/// Весь трек ещё раз: копии всех блоков и точек автоматизации встают после конца.
pub fn double_song(p: &mut Project) {
    let (end, bar) = (p.song_bars(), p.bar());
    for x in &mut p.parts {
        let copy: Vec<Clip> = x.clips.iter().map(|c| Clip { bar: c.bar + end, ..*c }).collect();
        x.clips.extend(copy);
    }
    for a in &mut p.autos {
        let copy: Vec<(u32, f32)> = a.pts.iter().filter(|q| q.0 < end * bar).map(|q| (q.0 + end * bar, q.1)).collect();
        a.pts.retain(|q| q.0 < end * bar);
        a.pts.extend(copy);
    }
    p.carve_chords(end * bar, u32::MAX);
    p.chords.extend(p.chords.clone().iter().map(|c| crate::chords::Chord { t: c.t + end * bar, ..*c }));
    for t in &mut p.tracks {
        let copy: Vec<Cut> = t.cuts.iter().zip(1..).map(|(c, k)| Cut { id: p.next_id + k, t: c.t + end * bar, ..*c }).collect();
        p.next_id += copy.len() as u32;
        t.cuts.extend(copy);
    }
}

/// Режет блоки на границе такта. Правая половина продолжает паттерн с того же места.
pub fn split(clips: &mut Vec<Clip>, bar: u32) -> bool {
    let Some(c) = clips.iter_mut().find(|c| bar > c.bar && bar < c.bar + c.len) else { return false };
    let cut = bar - c.bar;
    let right = Clip { bar, len: c.len - cut, off: c.off + cut };
    c.len = cut;
    clips.push(right);
    clips.sort_by_key(|c| c.bar);
    true
}

/// Раздвигает весь трек: с такта `bar` появляется `n` пустых тактов.
pub fn insert_bars(p: &mut Project, bar: u32, n: u32) {
    let long = p.bar();
    for x in &mut p.parts {
        split(&mut x.clips, bar);
        x.clips.iter_mut().filter(|c| c.bar >= bar).for_each(|c| c.bar += n);
    }
    p.split_chords(bar * long);
    p.chords.iter_mut().filter(|c| c.t >= bar * long).for_each(|c| c.t += n * long);
    // Пустые такты внутри круга остаются в круге, на самом его краю нет.
    let (at, first) = (bar * long, p.zone.map_or(0, |z| z.t));
    p.move_zone(|t| if t > at || t == at && first == at { t + n * long } else { t });
    let c = Clock::new(p);
    for t in &mut p.tracks {
        tape::split(&mut t.cuts, bar * long, &mut p.next_id, &c);
        t.cuts.iter_mut().filter(|x| x.t >= bar * long).for_each(|x| x.t += n * long);
        t.takes.iter_mut().filter(|x| x.t >= bar * long).for_each(|x| x.t += n * long);
    }
    for q in p.autos.iter_mut().flat_map(|a| &mut a.pts).filter(|q| q.0 >= bar * long) {
        q.0 += n * long;
    }
}

/// Вырезает `n` тактов, начиная с такта `bar`, и сдвигает остаток влево.
pub fn remove_bars(p: &mut Project, bar: u32, n: u32) {
    let long = p.bar();
    for x in &mut p.parts {
        split(&mut x.clips, bar);
        split(&mut x.clips, bar + n);
        x.clips.retain(|c| c.bar < bar || c.bar >= bar + n);
        x.clips.iter_mut().filter(|c| c.bar >= bar + n).for_each(|c| c.bar -= n);
    }
    p.carve_chords(bar * long, (bar + n) * long);
    p.chords.iter_mut().filter(|c| c.t >= (bar + n) * long).for_each(|c| c.t -= n * long);
    p.move_zone(|t| if t >= (bar + n) * long { t - n * long } else { t.min(bar * long) });
    let c = Clock::new(p);
    for t in &mut p.tracks {
        tape::carve(&mut t.cuts, (bar * long) as f64, ((bar + n) * long) as f64, &mut p.next_id, &c);
        t.cuts.iter_mut().filter(|x| x.t >= (bar + n) * long).for_each(|x| x.t -= n * long);
        t.takes.iter_mut().filter(|x| x.t >= (bar + n) * long).for_each(|x| x.t -= n * long);
    }
    for a in &mut p.autos {
        // Хотя бы одна точка остаётся, иначе линия исчезнет совсем.
        let first = a.pts.first().copied();
        a.pts.retain(|q| q.0 < bar * long || q.0 >= (bar + n) * long);
        a.pts.iter_mut().filter(|q| q.0 >= (bar + n) * long).for_each(|q| q.0 -= n * long);
        if let (true, Some(q)) = (a.pts.is_empty(), first) {
            a.pts.push((q.0.min(bar * long), q.1));
        }
    }
}

/// Меняет размер такта. Каждый такт остаётся на своём месте: в коротком пропадает его конец, в длинном появляется пауза.
/// Возвращает, сколько нот не поместилось.
pub fn set_meter(p: &mut Project, meter: u8) -> usize {
    let old = p.bar();
    p.meter = meter.min(METERS.len() as u8 - 1);
    let new = p.bar();
    if old == new {
        return 0;
    }
    let place = |t: u32| t / old * new + (t % old).min(new);
    let takes: Vec<u32> = p.tracks.iter().filter(|t| t.inst.kind == InstKind::Sampler).map(|t| t.id).collect();
    let mut lost = 0;
    for x in &mut p.parts {
        let mut need = 0;
        for (id, v) in &mut x.notes {
            let before = v.len();
            v.retain(|n| n.t % old < new);
            lost += before - v.len();
            for n in v.iter_mut() {
                let t = place(n.t);
                if takes.contains(id) && n.len > old {
                    // Запись голоса длится столько же секунд, сколько и была.
                    need = need.max(t + n.len);
                } else {
                    n.len = (place(n.t + n.len) - t).max(1);
                }
                n.t = t;
            }
        }
        let was = x.bars;
        x.bars = x.bars.max(need.div_ceil(new)).min(MAX_BARS);
        x.clips.iter_mut().filter(|c| c.len == was && c.off == 0).for_each(|c| c.len = x.bars);
    }
    for q in p.autos.iter_mut().flat_map(|a| &mut a.pts) {
        q.0 = place(q.0);
    }
    p.chords.iter_mut().for_each(|c| (c.t, c.len) = (place(c.t), place(c.end()) - place(c.t)));
    p.chords.retain(|c| c.len > 0);
    p.move_zone(place);
    // Записи не режутся: переезжает только их начало.
    for t in &mut p.tracks {
        t.cuts.iter_mut().for_each(|x| x.t = place(x.t));
        t.takes.iter_mut().for_each(|x| x.t = place(x.t));
    }
    lost
}

/// Проверка для `--check`: инструменты не портят ноты и делают то, что обещают.
pub fn tests() -> Vec<(bool, String)> {
    let mut rng = Rng(11);
    let mut bad = vec![];
    for tool in &TOOLS {
        for _ in 0..200 {
            let end = BAR * (1 + rng.below(4) as u32);
            let mut v: Vec<Note> = (0..rng.below(14))
                .map(|_| {
                    let t = rng.below(end as usize) as u32;
                    Note { t, len: 1 + rng.below((end - t) as usize) as u32, key: rng.below(128) as u8, vel: 0.7, ..Note::default() }
                })
                .collect();
            let pick: Vec<usize> = (0..v.len()).filter(|_| rng.chance(0.6)).collect();
            let rest = v.len() - pick.len();
            let grid = [96, 48, 24, 12, 32, 16][rng.below(6)];
            let now = apply(tool.op, &mut v, &pick, grid, end, BAR, &mut rng);
            let fine = v.iter().all(|n| n.t < end && n.len > 0 && n.t + n.len <= end && n.key < 128 && (0.05..=1.0).contains(&n.vel));
            if !fine || now.iter().any(|i| *i >= v.len()) || v.len() != rest + now.len() {
                bad.push(tool.name);
            }
        }
    }
    bad.dedup();
    let mut out = vec![(bad.is_empty(), format!("Инструменты пианоролла не портят ноты {bad:?}"))];
    let n = Note { t: 0, len: PPQ * 2, key: 60, vel: 0.8, ..Note::default() };
    let mut v = vec![n];
    let p = apply(Op::Chop, &mut v, &[0], STEP, BAR, BAR, &mut rng);
    let parts = v.len();
    apply(Op::Glue, &mut v, &p, STEP, BAR, BAR, &mut rng);
    out.push((parts == 8 && v == [n], format!("Нарезать и склеить возвращает ту же ноту, кусков было {parts}")));
    let mut v: Vec<Note> = [60, 64, 67].map(|key| Note { key, ..n }).to_vec();
    apply(Op::Arpeggiate, &mut v, &[0, 1, 2], PPQ / 2, BAR, BAR, &mut rng);
    out.push((v.iter().map(|n| n.key).eq([60, 64, 67, 60]), "Арпеджио раскладывает аккорд по порядку".into()));
    // Период повтора: восьмая, доля и хвост, который чуть заходит за такт.
    let at = |t: u32, len: u32| Note { t, len, key: 60, vel: 0.8, ..Note::default() };
    let periods = [
        period(&[at(STEP * 3, STEP)], &METERS[0]),
        period(&[at(0, STEP * 2)], &METERS[0]),
        period(&[at(BAR, STEP), at(BAR + PPQ - STEP, STEP)], &METERS[0]),
        period(&[at(0, PPQ), at(PPQ * 3, PPQ + 20)], &METERS[0]),
        period(&[at(0, BAR), at(BAR + PPQ, PPQ)], &METERS[0]),
    ];
    out.push((periods == [STEP, STEP * 2, PPQ, BAR, BAR * 2], format!("Фрагмент повторяется через свой период {periods:?}")));
    let mut v = vec![at(0, STEP), at(STEP * 4, STEP)];
    let now = repeat(&mut v, &[0, 1], PPQ * 2, BAR * 2, 99);
    out.push((v.len() == 8 && now.len() == 6 && v.iter().all(|n| n.t < BAR * 2), format!("Повтор до конца паттерна: {} нот", v.len())));
    let mut v = vec![at(0, BAR), at(PPQ, STEP), at(PPQ, STEP), Note { key: 62, ..at(0, BAR) }];
    let now = untangle(&mut v, &[1]);
    let ok = v.len() == 3 && now == [1] && v[0].len == PPQ && v[2].len == BAR;
    out.push((ok, "Ноты одной высоты не налезают друг на друга".into()));
    let mut v = vec![at(0, BAR), Note { key: 64, ..at(0, BAR) }, Note { key: 90, ..at(0, BAR) }];
    let cut = slice(&mut v, PPQ, 60, 70);
    out.push((cut && v.len() == 5 && v.iter().map(|n| n.len).sum::<u32>() == BAR * 3, "Нож режет ноты под чертой и не теряет длину".into()));
    let mut p = Project::default();
    let i = p.add_part("p", 4);
    p.parts[i].clips = vec![Clip { bar: 0, len: 8, off: 0 }, Clip { bar: 10, len: 2, off: 1 }];
    double_song(&mut p);
    out.push((p.song_bars() == 24 && p.parts[i].clips.len() == 4, "Удвоение трека повторяет все блоки".into()));
    p.parts[i].clips = vec![Clip { bar: 0, len: 8, off: 0 }];
    insert_bars(&mut p, 2, 4);
    let mid = p.parts[i].clips.clone();
    remove_bars(&mut p, 2, 4);
    let ok = mid == [Clip { bar: 0, len: 2, off: 0 }, Clip { bar: 6, len: 6, off: 2 }] && p.song_bars() == 8;
    out.push((ok, "Вставка и удаление тактов не сбивают паттерн".into()));
    out
}
