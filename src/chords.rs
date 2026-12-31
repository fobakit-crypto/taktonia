//! Дорожка аккордов: мелодия, бас и аккорды сами подстраиваются под гармонию трека.
//! Ноты в паттернах при этом не меняются, подстроенные считаются для звука и для MIDI.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::model::*;
use crate::params::InstKind;

/// Аккорд на своём отрезке трека. Там, где аккордов нет, музыка звучит как написана.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Chord {
    pub t: u32,
    pub len: u32,
    /// Основной тон, 0 это до.
    pub root: u8,
    /// Номер в `KINDS`.
    pub kind: u8,
}

pub const KINDS: [(&str, &[u8]); 9] = [
    ("", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("7", &[0, 4, 7, 10]),
    ("maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("dim", &[0, 3, 6]),
    ("aug", &[0, 4, 8]),
    ("sus2", &[0, 2, 7]),
    ("sus4", &[0, 5, 7]),
];

/// Пятая ступень с мажорной терцией: в миноре она сильнее тянет домой.
const FIVE: i32 = 10;
/// Проверенные последовательности по ступеням лада.
const MINOR: [[i32; 4]; 6] = [[0, 5, 2, 6], [0, 5, 2, FIVE], [0, 6, 5, FIVE], [0, 3, 6, 2], [0, 2, 6, 3], [5, 6, 0, 0]];
const MAJOR: [[i32; 4]; 6] = [[0, 4, 5, 3], [0, 5, 3, 4], [5, 3, 0, 4], [0, 3, 4, 3], [0, 2, 3, 4], [1, 4, 0, 5]];

/// Ноты короче этого смену аккорда не замечают.
const EDGE: u32 = STEP / 2;
/// Дорожка в среднем ниже этой клавиши играет бас.
const LOW: f32 = 48.0;

impl Chord {
    pub fn end(&self) -> u32 {
        self.t + self.len
    }

    pub fn name(&self) -> String {
        format!("{}{}", NOTE_NAMES[self.root as usize % 12], self.shape().0)
    }

    fn shape(&self) -> (&'static str, &'static [u8]) {
        KINDS[(self.kind as usize).min(KINDS.len() - 1)]
    }

    /// Ступени аккорда, по биту на каждую из 12 нот.
    fn mask(&self) -> u16 {
        self.shape().1.iter().fold(0, |m, i| m | 1 << ((self.root + i) % 12))
    }

    pub fn has(&self, key: u8) -> bool {
        self.mask() >> (key % 12) & 1 == 1
    }

    /// Ближайшая нота аккорда. С `above` только та, что выше неё.
    fn near(&self, key: i32, above: Option<i32>) -> i32 {
        let ok = |k: i32| (0..128).contains(&k) && above.is_none_or(|a| k > a) && self.has(k as u8);
        (0..128).flat_map(|d| [key - d, key + d]).find(|k| ok(*k)).unwrap_or(key.clamp(0, 127))
    }

    /// Ноты для прослушивания, в среднем регистре.
    pub fn keys(&self) -> Vec<u8> {
        self.shape().1.iter().map(|i| 48 + self.root + i + if self.root < 5 { 12 } else { 0 }).collect()
    }
}

/// Может ли дорожка следовать аккордам. Ударным и записям это ни к чему.
pub fn tonal(t: &Track) -> bool {
    !matches!(t.inst.kind, InstKind::Drum | InstKind::Sampler)
}

impl Project {
    /// Освобождает место от тика `a` до тика `b`: аккорды на краях укорачиваются.
    pub fn carve_chords(&mut self, a: u32, b: u32) {
        let mut out = vec![];
        for c in std::mem::take(&mut self.chords) {
            if c.end() <= a || c.t >= b {
                out.push(c);
                continue;
            }
            if c.t < a {
                out.push(Chord { len: a - c.t, ..c });
            }
            if c.end() > b {
                out.push(Chord { t: b, len: c.end() - b, ..c });
            }
        }
        out.sort_by_key(|c| c.t);
        self.chords = out;
    }

    /// Режет аккорд, который звучит через тик `at`.
    pub fn split_chords(&mut self, at: u32) {
        self.carve_chords(at, at);
    }

    /// Ставит аккорд, соседи под ним уступают место.
    pub fn set_chord(&mut self, c: Chord) {
        self.carve_chords(c.t, c.end());
        self.chords.push(c);
        self.chords.sort_by_key(|x| x.t);
    }

    /// Чинит то, что пришло из файла: порядок, длину и наложения.
    pub fn fix_chords(&mut self) {
        for mut c in std::mem::take(&mut self.chords) {
            (c.t, c.len) = (c.t.min(2000 * BAR), c.len.min(2000 * BAR));
            (c.root, c.kind) = (c.root % 12, c.kind.min(KINDS.len() as u8 - 1));
            if c.len > 0 {
                self.set_chord(c);
            }
        }
    }

    /// Аккорды текущего лада. В миноре к ним добавляется пятая ступень с мажорной терцией.
    pub fn key_chords(&self) -> Vec<Chord> {
        let extra = (self.seven()[2] == 3).then_some(FIVE);
        (0..7).chain(extra).map(|d| self.chord_on(d)).collect()
    }

    /// Семь ступеней лада. У пентатоники и блюза берётся лад, из которого они сделаны.
    fn seven(&self) -> &'static [u8] {
        let own = SCALES[self.scale.min(SCALES.len() - 1)].1;
        match own.len() {
            7 => own,
            _ if own.contains(&3) && own.len() < 12 => SCALES[0].1,
            _ => SCALES[1].1,
        }
    }

    /// Аккорд на ступени лада. `FIVE` это пятая ступень с мажорной терцией.
    pub fn chord_on(&self, deg: i32) -> Chord {
        let s = self.seven();
        let (d, dominant) = if deg == FIVE { (4, true) } else { (deg.rem_euclid(7) as usize, false) };
        let up = |k: usize| (s[(d + k) % 7] + 12 - s[d]) % 12;
        let kind = match (up(2), up(4)) {
            _ if dominant => 0,
            (4, 7) => 0,
            (3, 7) => 1,
            (3, 6) => 5,
            (4, 8) => 6,
            (3, _) => 1,
            _ => 0,
        };
        Chord { t: 0, len: self.bar(), root: (self.root + s[d]) % 12, kind }
    }

    /// Готовые последовательности в текущем ладу.
    pub fn progressions(&self) -> Vec<[Chord; 4]> {
        let list = if self.seven()[2] == 3 { &MINOR } else { &MAJOR };
        list.iter().map(|p| p.map(|d| self.chord_on(d))).collect()
    }

    /// Раскладывает последовательность по такту на аккорд от такта `bar` до конца трека.
    pub fn fill_chords(&mut self, bar: u32, prog: &[Chord; 4]) {
        let long = self.bar();
        let end = self.song_bars().max(bar + 4);
        self.carve_chords(bar * long, u32::MAX);
        for b in bar..end {
            self.chords.push(Chord { t: b * long, len: long, ..prog[(b - bar) as usize % 4] });
        }
    }

    /// Первые аккорды: им следуют все мелодические дорожки. Возвращает, сколько их.
    pub fn follow_all(&mut self) -> usize {
        self.tracks.iter_mut().filter(|t| tonal(t)).map(|t| t.follow = true).count()
    }
}

fn at(v: &[Chord], t: u32) -> Option<Chord> {
    v[..v.partition_point(|c| c.t <= t)].last().copied().filter(|c| t < c.end())
}

/// Ближайшая нота, которая не спорит с аккордом: из лада, но без соседей тех ступеней, что аккорд изменил.
fn soft(p: &Project, c: &Chord, key: i32) -> i32 {
    let ok = |k: i32| {
        if !(0..128).contains(&k) {
            return false;
        }
        let odd = |d: i32| (0..128).contains(&(k + d)) && c.has((k + d) as u8) && !p.in_scale((k + d) as u8);
        c.has(k as u8) || p.in_scale(k as u8) && !odd(1) && !odd(-1)
    };
    (0..12).flat_map(|d| [key - d, key + d]).find(|k| ok(*k)).unwrap_or(key)
}

/// Складываются ли эти ноты в какой-нибудь аккорд, хотя бы неполный.
fn chordal(mask: u16) -> bool {
    (0..12).any(|root| (0..KINDS.len() as u8).any(|kind| mask & !Chord { t: 0, len: 1, root, kind }.mask() == 0))
}

/// Кусок ноты под одним аккордом.
struct Piece {
    note: Note,
    chord: Option<Chord>,
    /// Продолжение предыдущего куска: если высота та же, нота не ударяет заново.
    of: Option<usize>,
    key: i32,
}

/// Подстраивает ноты под аккорды. Время нот отсчитывается от тика `base`.
fn adapt(p: &Project, chords: &[Chord], notes: &[Note], base: u32, low: bool) -> Vec<Note> {
    let slides = notes.iter().any(|n| n.slide > 0);
    let mut v: Vec<Piece> = vec![];
    for n in notes {
        let (a, b) = (base + n.t, base + n.t + n.len);
        let mut cuts = vec![a];
        if !slides {
            cuts.extend(chords.iter().flat_map(|c| [c.t, c.end()]).filter(|t| *t > a + EDGE && *t + EDGE < b));
            cuts.sort_unstable();
            cuts.dedup();
        }
        for (k, from) in cuts.iter().enumerate() {
            let to = cuts.get(k + 1).copied().unwrap_or(b);
            // Нота может вступить чуть раньше своего аккорда.
            let chord = at(chords, from + EDGE.min((to - from) / 2));
            let of = (k > 0).then(|| v.len() - 1);
            v.push(Piece { note: Note { t: from - base, len: to - from, slide: if k == 0 { n.slide } else { 0 }, ..*n }, chord, of, key: n.key as i32 });
        }
    }
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by_key(|i| (v[*i].note.t, v[*i].note.key));
    let bar = p.bar();
    let place = |x: &Piece| ((base + x.note.t + EDGE) / bar, x.chord.map(|c| c.t));
    let mut last: Option<(i32, i32)> = None;
    let mut i = 0;
    while i < order.len() {
        // Такт под одним аккордом.
        let here = place(&v[order[i]]);
        let n = order[i..].iter().take_while(|k| place(&v[**k]) == here).count();
        let span = &order[i..i + n];
        i += n;
        let Some(c) = v[span[0]].chord else { continue };
        let mut keys: Vec<i32> = span.iter().map(|k| v[*k].key).collect();
        keys.sort_unstable();
        keys.dedup();
        // Рисунок сохраняется: что было выше, остаётся выше.
        let climb = |keys: &[i32], shift: i32, first: Option<i32>| {
            let mut out: Vec<(i32, i32)> = vec![];
            for k in keys {
                let to = match (out.last(), first) {
                    (None, Some(f)) => f,
                    (prev, _) => c.near(k + shift, prev.map(|x| x.1)),
                };
                out.push((*k, to));
            }
            out
        };
        let find = |m: &[(i32, i32)], k: i32| m.iter().find(|x| x.0 == k).map_or(k, |x| x.1);
        let mask = keys.iter().fold(0u16, |m, k| m | 1 << (k % 12));
        if low {
            // Бас: самая низкая нота такта становится основным тоном аккорда.
            let mut d = (c.root as i32 - keys[0]).rem_euclid(12);
            if d > 6 {
                d -= 12;
            }
            if keys[0] + d < 24 {
                d += 12;
            }
            let m = climb(&keys, d, Some(keys[0] + d));
            span.iter().for_each(|k| v[*k].key = find(&m, v[*k].key));
        } else if chordal(mask) {
            let m = climb(&keys, 0, None);
            span.iter().for_each(|k| v[*k].key = find(&m, v[*k].key));
        } else {
            let beat = p.meter().beat();
            let mut j = 0;
            while j < span.len() {
                // Ноты, взятые вместе, пусть даже перебором.
                let t0 = v[span[j]].note.t;
                let g: Vec<usize> = span[j..].iter().copied().take_while(|k| v[*k].note.t < t0 + 16).collect();
                j += g.len();
                if g.len() > 1 {
                    let mut own: Vec<i32> = g.iter().map(|k| v[*k].key).collect();
                    own.sort_unstable();
                    own.dedup();
                    let m = climb(&own, 0, None);
                    g.iter().for_each(|k| v[*k].key = find(&m, v[*k].key));
                    last = None;
                    continue;
                }
                let x = &mut v[g[0]];
                let (from, t) = (x.key, base + x.note.t);
                let strong = x.note.len >= PPQ || x.note.len >= PPQ / 2 && (t + EDGE) % beat < STEP;
                x.key = if strong { c.near(from, None) } else { soft(p, &c, from) };
                // Мелодия двигалась, пусть двигается и дальше.
                if let Some((was, now)) = last.filter(|l| strong && l.0 != from && l.1 == x.key) {
                    let next = if from > was { c.near(now + 1, Some(now)) } else { (0..now).rev().find(|k| c.has(*k as u8)).unwrap_or(now) };
                    if (next - from).abs() <= 5 {
                        x.key = next;
                    }
                }
                last = Some((from, x.key));
            }
        }
    }
    let mut out: Vec<Note> = vec![];
    let mut put: Vec<usize> = vec![];
    for x in &v {
        match x.of.map(|k| put[k]) {
            Some(k) if out[k].key as i32 == x.key => {
                out[k].len += x.note.len;
                put.push(k);
            }
            _ => {
                out.push(Note { key: x.key.clamp(0, 127) as u8, ..x.note });
                put.push(out.len() - 1);
            }
        }
    }
    out.sort_by_key(|n| (n.t, n.key));
    out.dedup_by(|a, b| a.t == b.t && a.key == b.key);
    out
}

/// Проект, каким он звучит: ноты уже подстроены, аккордов в нём нет.
/// Исходные паттерны остаются без блоков, чтобы их можно было слушать отдельно.
pub fn resolve(mut p: Project) -> Project {
    let chords = std::mem::take(&mut p.chords);
    let own: Vec<u32> = p.tracks.iter().filter(|t| t.follow && tonal(t)).map(|t| t.id).collect();
    p.tracks.iter_mut().for_each(|t| t.follow = false);
    if chords.is_empty() || own.is_empty() {
        return p;
    }
    let bar = p.bar();
    let low: BTreeMap<u32, bool> = own
        .iter()
        .map(|id| {
            let (n, sum) = p.parts.iter().filter_map(|x| x.notes.get(id)).flatten().fold((0, 0.0), |m, x| (m.0 + 1, m.1 + x.key as f32));
            (*id, n > 0 && sum / (n as f32) < LOW)
        })
        .collect();
    let mut fresh = u32::MAX;
    let mut new = |part: &Part, bars: u32, clips: Vec<Clip>, notes: BTreeMap<u32, Vec<Note>>| {
        fresh -= 1;
        Part { id: fresh, name: String::new(), color: 0, bars, mute: false, notes, clips }.shade(part)
    };
    let mut out = vec![];
    for mut part in std::mem::take(&mut p.parts) {
        let follows = |id: &u32| own.contains(id);
        if part.mute || part.clips.is_empty() || !part.notes.iter().any(|(id, v)| follows(id) && !v.is_empty()) {
            out.push(part);
            continue;
        }
        let clips = std::mem::take(&mut part.clips);
        for c in &clips {
            let laid = |v: &Vec<Note>| {
                let mut o = vec![];
                for rep in (0..c.len + c.off).step_by(part.bars.max(1) as usize) {
                    for n in v.iter().filter(|n| !n.mute && n.t < part.ticks(bar)) {
                        if let Some(t) = (rep * bar + n.t).checked_sub(c.off * bar).filter(|t| *t < c.len * bar) {
                            o.push(Note { t, len: n.len.min(c.len * bar - t), ..*n });
                        }
                    }
                }
                o
            };
            let notes = part.notes.iter().filter(|(id, _)| follows(id)).map(|(id, v)| (*id, adapt(&p, &chords, &laid(v), c.bar * bar, low[id]))).collect();
            out.push(new(&part, c.len, vec![Clip { off: 0, ..*c }], notes));
        }
        let rest: BTreeMap<u32, Vec<Note>> = part.notes.iter().filter(|(id, _)| !follows(id)).map(|(id, v)| (*id, v.clone())).collect();
        if !rest.is_empty() {
            let bars = part.bars;
            out.push(new(&part, bars, clips, rest));
        }
        out.push(part);
    }
    p.parts = out;
    p
}

impl Part {
    fn shade(self, of: &Part) -> Self {
        Self { name: of.name.clone(), color: of.color, ..self }
    }
}

/// Проверка для `--check`: подстройка не портит ритм и действительно попадает в аккорды.
pub fn tests() -> Vec<(bool, String)> {
    use crate::{edit, io, styles};
    let mut out = vec![];

    // Аккорды лада и готовые последовательности.
    let mut p = Project::default();
    let names = |v: &[Chord]| v.iter().map(Chord::name).collect::<Vec<_>>().join(" ");
    let minor: Vec<Chord> = (0..7).map(|d| p.chord_on(d)).collect();
    let (one, two) = (names(&p.progressions()[0]), names(&p.progressions()[1]));
    (p.root, p.scale) = (0, 1);
    let major: Vec<Chord> = (0..7).map(|d| p.chord_on(d)).collect();
    let ok = names(&Project::default().key_chords()) == "Am Bdim C Dm Em F G E" && names(&minor) == "Am Bdim C Dm Em F G" && names(&major) == "C Dm Em F G Am Bdim" && one == "Am F C G" && two == "Am F C E";
    out.push((ok, format!("Аккорды лада: {}; {}; {one}; {two}", names(&minor), names(&major))));
    let odd: Vec<String> = (0..SCALES.len()).filter(|s| Project { scale: *s, ..Project::default() }.progressions().len() != 6).map(|s| SCALES[s].0.to_string()).collect();
    out.push((odd.is_empty(), format!("Последовательности есть в каждом ладу {odd:?}")));

    // Все стили под чужие аккорды: сильные ноты попадают в аккорд, бас играет основной тон, ударные не тронуты.
    let (mut strong, mut miss, mut roots, mut bars, mut drums) = (0, 0, 0, 0, true);
    let mut heads = vec![];
    for i in 0..styles::STYLES.len() {
        let src = styles::build(&styles::STYLES[i]);
        let mut p = src.clone();
        if resolve(p.clone()) != src {
            heads.push(format!("{i} без аккордов другой"));
        }
        let prog = p.progressions()[2];
        p.fill_chords(0, &prog);
        p.follow_all();
        let q = resolve(p.clone());
        let bar = p.bar();
        if q.song_bars() != src.song_bars() || !q.chords.is_empty() {
            heads.push(format!("{i} другой длины"));
        }
        for t in &q.tracks {
            // Все ноты трека по порядку: было и стало.
            let flat = |p: &Project| {
                let mut v: Vec<Note> = vec![];
                for x in &p.parts {
                    for c in &x.clips {
                        for rep in (0..c.len).step_by(x.bars as usize) {
                            v.extend(x.notes.get(&t.id).into_iter().flatten().map(|n| Note { t: n.t + (c.bar + rep) * bar, ..*n }));
                        }
                    }
                }
                v.sort_by_key(|n| (n.t, n.key));
                v
            };
            let v = flat(&q);
            if !tonal(t) {
                drums &= v == flat(&src);
                continue;
            }
            let avg = v.iter().map(|n| n.key as f32).sum::<f32>() / v.len().max(1) as f32;
            for n in v.iter().filter(|n| n.len >= PPQ) {
                strong += 1;
                miss += !at(&p.chords, n.t + EDGE).is_some_and(|c| c.has(n.key)) as usize;
            }
            for b in 0..q.song_bars() {
                let own = v.iter().filter(|n| n.t / bar == b).map(|n| n.key).min();
                if let (true, Some(k), Some(c)) = (avg < 48.0, own, at(&p.chords, b * bar)) {
                    bars += 1;
                    roots += (k % 12 == c.root) as usize;
                }
            }
        }
    }
    out.push((heads.is_empty(), format!("Без аккордов проект звучит как раньше, с ними длина та же {heads:?}")));
    out.push((strong > 500 && miss == 0, format!("Долгие ноты попадают в аккорд: {} из {strong}", strong - miss)));
    out.push((bars > 50 && roots == bars, format!("Бас играет основной тон: тактов {roots} из {bars}")));
    out.push((drums, "Ударные аккордов не слышат".into()));

    // Один аккорд из трёх нот под четырьмя аккордами: голоса идут коротким путём и не сливаются.
    let mut p = Project { bpm: 120.0, ..Default::default() };
    let t = p.add_track("t", crate::model::Instrument::new(InstKind::Wave));
    let id = p.tracks[t].id;
    let x = p.add_part("p", 4);
    let pad = [57, 60, 64].map(|key| Note { t: 0, len: BAR * 4, key, vel: 0.8, ..Note::default() });
    p.parts[x].notes.insert(id, pad.to_vec());
    p.parts[x].clips.push(Clip { bar: 0, len: 4, off: 0 });
    let prog = p.progressions()[0];
    p.fill_chords(0, &prog);
    p.follow_all();
    let heard = |p: &Project| {
        let q = resolve(p.clone());
        let mut v: Vec<Note> = q.parts.iter().filter(|x| !x.clips.is_empty()).flat_map(|x| x.notes.values().flatten().map(|n| Note { t: n.t + x.clips[0].bar * p.bar(), ..*n })).collect();
        v.sort_by_key(|n| (n.t, n.key));
        v
    };
    let v = heard(&p);
    let sound_in = |v: &[Note], t: u32| {
        let mut k: Vec<u8> = v.iter().filter(|n| n.t <= t && n.t + n.len > t).map(|n| n.key).collect();
        k.sort_unstable();
        k
    };
    let sound = |t: u32| sound_in(&v, t);
    let got: Vec<Vec<u8>> = (0..4).map(|b| sound(b * BAR + 10)).collect();
    let want = [vec![57, 60, 64], vec![57, 60, 65], vec![55, 60, 64], vec![55, 59, 62]];
    out.push((got == want && v.len() == 8, format!("Долгий аккорд меняется вместе с гармонией: {got:?}, нот {}", v.len())));
    // Общая нота двух аккордов тянется и не ударяет заново.
    let held = v.iter().find(|n| n.key == 60).map(|n| n.len);
    out.push((held == Some(BAR * 3), format!("Общая нота держится: {held:?} тиков")));

    // Аккорд только на втором такте: вокруг музыка остаётся своей.
    let mut one = p.clone();
    one.chords.clear();
    one.set_chord(Chord { t: BAR, len: BAR, root: 5, kind: 0 });
    let w = heard(&one);
    let got: Vec<Vec<u8>> = (0..4).map(|b| sound_in(&w, b * BAR + 10)).collect();
    out.push((got == [vec![57, 60, 64], vec![57, 60, 65], vec![57, 60, 64], vec![57, 60, 64]], format!("Один аккорд меняет только свой такт: {got:?}")));
    one.set_chord(Chord { t: BAR + PPQ, len: PPQ, root: 0, kind: 0 });
    let list: Vec<(u32, u32)> = one.chords.iter().map(|c| (c.t / PPQ, c.len / PPQ)).collect();
    out.push((list == [(4, 1), (5, 1), (6, 2)], format!("Новый аккорд встаёт внутрь старого: {list:?}")));

    // Перебор и мелодия.
    p.parts[x].notes.insert(id, [57, 60, 64, 69].iter().cycle().take(16).enumerate().map(|(i, k)| Note { t: i as u32 * STEP, len: STEP, key: *k, vel: 0.8, ..Note::default() }).collect());
    p.parts[x].bars = 1;
    let v = heard(&p);
    let first: Vec<u8> = v.iter().filter(|n| n.t >= BAR).take(4).map(|n| n.key).collect();
    out.push((v.len() == 64 && first == [57, 60, 65, 69], format!("Перебор остаётся перебором: {first:?}")));
    p.chords = vec![Chord { t: 0, len: BAR * 4, root: 4, kind: 0 }];
    p.parts[x].notes.insert(id, [69, 67, 65, 64, 62, 60].iter().enumerate().map(|(i, k)| Note { t: i as u32 * PPQ / 2, len: PPQ / 2 - 4, key: *k, vel: 0.8, ..Note::default() }).collect());
    let line: Vec<u8> = heard(&p).iter().take(6).map(|n| n.key).collect();
    out.push((!line.iter().any(|k| k % 12 == 7) && line.windows(2).all(|w| w[1] <= w[0]), format!("Мелодия под чужой аккорд идёт вниз, как и шла, без лишних нот: {line:?}")));

    // Паттерн отдельно звучит как написан, MIDI совпадает со звуком.
    let q = resolve(p.clone());
    let kept = q.parts.iter().any(|y| y.id == p.parts[x].id && y.notes == p.parts[x].notes);
    let midi = io::parse_midi(&io::midi_bytes(&p)).map(|m| m.tracks.iter().flat_map(|t| t.notes.iter().map(|n| (n.t, n.key))).collect::<Vec<_>>()).unwrap_or_default();
    out.push((kept && midi == heard(&p).iter().map(|n| (n.t, n.key)).collect::<Vec<_>>(), format!("Паттерн не изменился, в MIDI ушло то, что слышно: нот {}", midi.len())));

    // Правка трека двигает аккорды вместе с тактами.
    let prog = p.progressions()[0];
    p.fill_chords(0, &prog);
    let mut q = p.clone();
    edit::insert_bars(&mut q, 2, 4);
    let a = (names(&q.chords), q.chords[2].t / BAR);
    edit::remove_bars(&mut q, 2, 4);
    let b = q.chords == p.chords;
    edit::remove_bars(&mut q, 1, 2);
    let c = names(&q.chords);
    let mut d = p.clone();
    edit::double_song(&mut d);
    let mut w = p.clone();
    edit::set_meter(&mut w, 1);
    let ok = a == ("Am F C G".into(), 6) && b && c == "Am G" && names(&d.chords) == "Am F C G Am F C G" && w.chords[3].t == 3 * w.bar();
    out.push((ok, format!("Аккорды едут вместе с тактами: {a:?}, {c}, {}", names(&d.chords))));
    let mut q = p.clone();
    q.chords = vec![Chord { t: 0, len: BAR * 4, root: 0, kind: 0 }];
    edit::remove_bars(&mut q, 1, 2);
    let a: u32 = q.chords.iter().map(|c| c.len).sum();
    edit::insert_bars(&mut q, 1, 1);
    let b = (at(&q.chords, BAR + 5), at(&q.chords, BAR * 2 + 5).is_some());
    out.push((a == BAR * 2 && b == (None, true), format!("Длинный аккорд режется вместе с тактами: {a}, {}", q.chords.len())));
    let mut big = styles::build(&styles::STYLES[2]);
    let prog = big.progressions()[1];
    big.fill_chords(0, &prog);
    big.follow_all();
    let t0 = std::time::Instant::now();
    (0..20).for_each(|_| drop(resolve(big.clone())));
    let ms = t0.elapsed().as_secs_f32() * 50.0;
    out.push((ms < 8.0, format!("Подстройка всего трека занимает {ms:.2} мс")));

    let json = serde_json::to_string(&p).unwrap_or_default();
    let back: Project = serde_json::from_str(&json).unwrap_or_default();
    let old = serde_json::to_string(&styles::build(&styles::STYLES[0])).unwrap_or_default();
    out.push((back == p && !old.contains("chords") && !old.contains("follow"), "Аккорды сохраняются, в проекте без них нет лишних строк".into()));
    let mut broken = p.clone();
    broken.chords = vec![Chord { t: BAR, len: BAR, root: 200, kind: 99 }, Chord { t: 0, len: BAR + 9, root: 1, kind: 1 }, Chord { t: u32::MAX, len: u32::MAX, root: 2, kind: 2 }, Chord { t: 7, len: 0, root: 0, kind: 0 }];
    broken.sanitize();
    out.push((broken.chords.len() == 3 && broken.chords.windows(2).all(|w| w[0].end() <= w[1].t) && broken.chords.iter().all(|c| c.root < 12 && (c.kind as usize) < KINDS.len()), "Повреждённые аккорды чинятся".into()));
    out
}