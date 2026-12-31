//! «Undertow»: быстрая пьеса для фортепиано на 6/8, сочинённая для Taktonia.
//! Она держится на обрывах: разбег шестнадцатыми, педаль снята на полпути, тишина, новый разбег.
use crate::dsp::Rng;
use crate::model::*;
use crate::params::{FxKind, InstKind, ch};
use crate::pieces::key;
use crate::styles::preset;

pub const NAME: &str = "Undertow";
pub const ABOUT: &str = "A fast piano piece with runs that break off";
pub const BPM: f32 = 120.0;

/// Шестнадцатых в такте 6/8.
const SLOTS: usize = 12;

/// Правая и левая рука одного такта, по знаку на каждую шестнадцатую.
/// Точка: рука молчит. Если молчат обе, педаль снята и звук обрывается.
/// `!` акцент, `/` смена педали без тишины, `+` ноты вместе.
type Bar = [&'static str; 2];

struct Scene {
    name: &'static str,
    /// Сколько тактов 6/8 занимает на дорожке, вместе с тишиной в конце.
    room: usize,
    bars: &'static [Bar],
}

const SCENES: [Scene; 7] = [
    Scene {
        name: "Theme",
        room: 8,
        bars: &[
            [".   .   Bb3 F4  Ab4! .   .    .   C4  Eb4 Bb4! .", "Gb2 Db3 .  .  . . /Ab2 Eb3 . . . ."],
            [".   .   Ab3 .   Ab3  C4  Eb4  F4  Ab4 Bb4 C5   Db5!", "F2 C3 . . . . /Bb1 . . . . ."],
            [".   .   Bb3 F4  Db5! .   .    .   C4  Eb4 C5!  .", "Gb2 Db3 . . . . /Ab2 Eb3 . . . ."],
            [".   .   Ab3 .   C5!  Bb4 Ab4  F4  Eb4 Db4 .    .", "F2 C3 . . . . /Bb1 . . . . ."],
            [".   .   Bb3 F4  Ab4! .   .    .   C4  Eb4 Bb4! .", "Gb2 Db3 . . . . /Ab2 Eb3 . . . ."],
            [".   .   Ab3 .   Ab3  C4  Eb4  F4  Ab4 Bb4 Db5  F5!", "F2 C3 . . . . /Bb1 . . . . ."],
            [".   .   Gb3 Db4 F5!  .   .    .   Ab3 Eb4 Eb5! .", "Eb2 Bb2 . . . . /F2 C3 . . . ."],
            [".   .   .   C4  Db4  F4  C5!  .   .   F5  Db5  C5", "Bb1 F2 Db3 . . . . . . . . ."],
        ],
    },
    Scene {
        name: "Verse",
        room: 8,
        bars: &[
            [".   Bb3 F4  Ab4 Db5! .   .    C4  Eb4 .   Eb4  Bb4", "Gb2 . . . . . /Ab2 . . . . ."],
            ["C5! .   C4  Eb4 Ab4  C5  F5!  Eb5 Db5 Bb4 .    .", "F2 . . . . . /Bb1 . . . . ."],
            [".   Bb3 F4  Bb4 F5!  .   .    C4  Eb4 .   Eb4  C5", "Gb2 . . . . . /Ab2 . . . . ."],
            ["Eb5! .  C5  Ab4 Eb5  C5  Ab5! F5  Db5 C5  Ab4  F4", "F2 . . . . . /Bb1 . . . . ."],
            [".   Bb3 Db4 Gb4 F5!  .   .    C4  Eb4 Gb4 Eb5! .", "Eb2 . . . . . /Ab2 . . . . ."],
            [".   Ab3 Db4 F4  Db5! .   .    Bb3 Db4 F4  Ab4  Db5", "F2 . . . . . /Gb2 . . . . ."],
            ["F5! Eb5 C5  .   Eb5  C5  Ab4! .   C5  Ab4 Eb4  .", "Ab2 . . . . . /F2 . . . . ."],
            [".   .   .   F3  C4   Db4 F4   C5! .   .   .    .", "Bb1 F2 Db3 . . . . . . . . ."],
        ],
    },
    Scene {
        name: "Second theme",
        room: 8,
        bars: &[
            ["F4+F5!   . . Eb4+Eb5 . F4+F5   . . C4+C5   . Db4+Db5 .", "Bb1 F2 Db3 F2 Bb2 F2 Db3 F2 Bb2 F2 Db3 ."],
            ["Eb4+Eb5! . . Db4+Db5 . Eb4+Eb5 . . Ab4     . C5      .", "C2 Ab2 Eb3 Ab2 C3 . Eb3 Ab2 C3 Ab2 Eb3 ."],
            ["F4+F5!   . . Eb4+Eb5 . F4+F5   . . Ab4+Ab5 . F4+F5   .", "Db2 Ab2 F3 Ab2 Db3 Ab2 F3 Ab2 Db3 Ab2 F3 ."],
            ["Gb4+Gb5! . . F4+F5   . Eb4+Eb5 . . Db4+Db5 . Bb4     .", "Eb2 Bb2 Gb3 Bb2 Eb3 . Gb3 Bb2 Eb3 Bb2 Gb3 ."],
            ["Db4+Db5! . . Bb4     . Db4+Db5 . . F4+F5   . Gb4+Gb5 .", "Gb2 Db3 Bb3 Db3 Gb3 Db3 Bb3 Db3 Gb3 Db3 Bb3 ."],
            ["Ab4+Ab5! . . F4+F5   . Eb4+Eb5 . . C4+C5   . Eb4+Eb5 .", "F2 C3 Ab3 C3 F3 . Ab3 C3 F3 C3 Ab3 ."],
            ["Gb4+Gb5! . . F4+F5   . Db4+Db5 . . Bb4     . C5      .", "Eb2 Bb2 Gb3 Bb2 Eb3 Bb2 Gb3 Bb2 Eb3 Bb2 Gb3 ."],
            ["Eb4+Eb5! . . .  C5 Eb5 F5! . Eb5 F5 Ab5! .", "F2 C3 Eb3 Ab3 . . . . . . . ."],
        ],
    },
    Scene {
        name: "Build",
        room: 8,
        bars: &[
            ["F5!  Db5 Bb4 Eb5! Bb4 F5!  Db5 Bb4 C5!  F4  Db5! .", "Bb1 . F2 . Db3 . Bb2 . F2 . . ."],
            ["Eb5! C5  Ab4 Db5! Ab4 Eb5! C5  Eb4 Ab4! Eb4 C5!  .", "C2 . Ab2 . Eb3 . C3 . Ab2 . . ."],
            ["F5!  Db5 Ab4 Eb5! Ab4 F5!  .   F5  Ab5! Db5 F5!  .", "Db2 . Ab2 . F3 . . . Db3 . Ab2 ."],
            ["Gb5! Db5 Bb4 F5!  Bb4 Eb5! Bb4 Gb4 Db5! Gb4 Bb4! .", "Eb2 . Bb2 . Gb3 . Eb3 . Bb2 . . ."],
            ["Db5! Bb4 Gb4 .    Bb4 Db5! .   Bb4 Db5  F5  Gb5! .", "Gb2 . Db3 . Bb3 . . . Gb2 . . ."],
            ["Ab5! Eb5 C5  F5!  C5  Eb5! Ab4 F4  C5!  Ab4 Eb5! .", "F2 . C3 . Ab3 . F3 . C3 . . ."],
            ["Gb5! Eb5 Bb4 F5!  Bb4 Db5! .   Gb4 Bb4  Db5 C5!  .", "Eb2 . Bb2 . Gb3 . . . Eb3 . Bb2 ."],
            ["Eb5! C5  Ab4 .    Ab5! Eb5 C5  .   C6!  Ab5 F5   .", "F2 C3 . . F2 C3 . . F1+F2 . . ."],
        ],
    },
    Scene {
        name: "Break",
        room: 4,
        bars: &[
            ["Db6! C6  Ab5 F5  .   .   Db6! C6 Ab5 .   .    .", ". . . . . . . . . . . ."],
            ["C6!  Ab5 F5  Eb5 .   .   C6!  Ab5 .  .   F5   Eb5", ". . . . . . . . . . . ."],
            [".    .   F3  Bb3 Db4 F4! .    Db4 F4 Ab4 Bb4! .", "Gb2 Db3 . . . . . . . . . ."],
            [".    .   .   Ab3 C4  Eb4 F4   Ab4 C5 Eb5 F5!  .", "F2 C3 Eb3 . . . . . . . . ."],
        ],
    },
    Scene {
        name: "Climax",
        room: 16,
        bars: &[
            [".   .   Bb3 F4 Ab4+Ab5! .   .   .   C4  Eb4 Bb4+Bb5! .", "Gb1+Gb2 Db3 . . . . /Ab1+Ab2 Eb3 . . . ."],
            [".   .   Ab3 .  C4  Eb4 F4  Ab4 Bb4 C5  Db5 Eb5!", "F1+F2 C3 . . . . /Bb1 . . . . ."],
            [".   .   Bb3 F4 Db5+Db6! .   .   .   C4  Ab4 C5+C6! .", "Gb1+Gb2 Db3 . . . . /Ab1+Ab2 Eb3 . . . ."],
            [".   .   Ab3 .  C6! Ab5 F5  Eb5 Db5 C5  Ab4 F4", "F1+F2 C3 . . . . /Bb1+Bb2 . . . . ."],
            [".   .   Gb3 Db4 F4+F5! .  .   .   C4  Gb4 Eb5+Eb6! .", "Eb1+Eb2 Bb2 . . . . /Ab1+Ab2 Eb3 . . . ."],
            [".   .   F3  Db4 F4 Ab4 Db5! .  F4  Ab4 Db5 F5!", "Db2 Ab2 . . . . . . Db2 . . ."],
            ["Bb4+Bb5! . F5 Db5 Bb4 F4 C5+C6! . Ab5 Eb5 C5 Ab4", "Gb1+Gb2 . Db3 . . . Ab1+Ab2 . Eb3 . . ."],
            ["C5+C6! . Eb5 C5 Ab4 Eb4 . . C5 Eb5 F5 Ab5!", "F1+F2 . C3 . . . . . F2 . . ."],
            ["F5+Bb5+F6! . . Eb5+Eb6 . F5+F6 . . C5+C6 . Db5+Db6 .", "Bb1 F2 Db3 F3 Bb3 F3 Db3 F3 Bb2 F3 Db4 ."],
            ["Eb5+Ab5+Eb6! . . Db5+Db6 . Eb5+Eb6 . . Ab4+Ab5 . C5+C6 .", "C2 Ab2 Eb3 Ab3 C4 . Eb3 Ab3 C3 Ab3 Eb4 ."],
            ["F5+Ab5+F6! . . Eb5+Eb6 . F5+F6 . . Ab5+Ab6 . F5+F6 .", "Db2 Ab2 F3 Ab3 Db4 Ab3 F3 Ab3 Db3 Ab3 F4 ."],
            ["Gb5+Bb5+Gb6! . . F5+F6 . Eb5+Eb6 . . Db5+Db6 . Bb4+Bb5 .", "Eb2 Bb2 Gb3 Bb3 Eb4 . Gb3 Bb3 Eb3 Bb3 Gb4 ."],
            [".   Db5 F5  Ab5 Bb5! .   .   Eb5 Gb5 Ab5 C6! .", "Gb1+Gb2 Db4 F4 Ab4 Bb4 . Ab1+Ab2 Eb4 Gb4 Ab4 C5 ."],
            [".   C5  Eb5 .   F5  Ab5 C6! .   Eb6! Db6 Bb5 F5", "F1+F2 C4 Eb4 . F4 Ab4 C5 . Bb1+Bb2 . . ."],
            ["Gb5! F5 Db5 .   F5! Db5 Bb4 .   Db5! Bb4 Gb4 .", "Eb1+Eb2 . . . Eb1+Eb2 . . . Eb1+Eb2 . . ."],
            [".   .   .   .   .   .   F4  Ab4 C5  Eb5 F5  Ab5!", "F1+F2 C3 F3 Ab3 C4 Eb4 . . . . . ."],
        ],
    },
    Scene {
        name: "Outro",
        room: 12,
        bars: &[
            [".   .   .   .   .   .   .   .   Bb3 F4  Ab4! .", ". . . . . . Gb2 Db3 . . . ."],
            [".   .   C4  Eb4 Bb4! .  .   .   Ab3 .   .   .", "Ab2 Eb3 . . . . F2 C3 . . . ."],
            [".   .   Bb3 F4  Db5! .  .   .   C4  Eb4 C5! .", "Gb2 Db3 . . . . /Ab2 Eb3 . . . ."],
            [".   .   Ab3 .   .   .   .   .   Db4 F4  .   .", "F2 C3 . . . . Bb1 F2 . . . ."],
            [".   .   Bb3 F4  .   .   .   .   C4  .   .   .", "Gb2 Db3 . . . . Ab2 Eb3 . . . ."],
            [".   .   .   .   .   .   Ab3 C4  Eb4 F4  Ab4! .", "F2 C3 . . . . . . . . . ."],
            [".   .   Bb3 .   .   .   .   .   .   .   .   .", "Gb2 Db3 . . . . . . . . . ."],
            [".   .   .   C4  F4  C5  .   .   .   .   .   .", "Bb1 F2 Db3 . . . . . . . . ."],
        ],
    },
];

/// Громкость по тактам 6/8: сразу уверенно, провал перед кульминацией, тихий конец.
const LEVEL: [(f32, f32); 15] = [
    (0.0, 0.66),
    (7.0, 0.72),
    (8.0, 0.68),
    (15.0, 0.78),
    (16.0, 0.66),
    (23.5, 0.74),
    (24.0, 0.72),
    (31.5, 0.86),
    (32.0, 0.48),
    (34.0, 0.52),
    (35.9, 0.88),
    (36.0, 0.86),
    (51.5, 0.95),
    (52.0, 0.5),
    (59.0, 0.36),
];

/// Последний такт с нотами: его педаль держится до самого конца.
const LAST: usize = 59;

struct Tap {
    slot: usize,
    key: u8,
    vel: f32,
}

fn level(bar: f32) -> f32 {
    let i = LEVEL.iter().rposition(|x| x.0 <= bar).unwrap_or(0);
    let (a, z) = (LEVEL[i], LEVEL[(i + 1).min(LEVEL.len() - 1)]);
    a.1 + (z.1 - a.1) * ((bar - a.0) / (z.0 - a.0).max(1e-3)).clamp(0.0, 1.0)
}

/// Чем кончается разбег.
#[derive(Clone, Copy, PartialEq)]
pub enum Cut {
    /// Короткой тишиной.
    Rest,
    /// Сразу новой нотой: она и гасит старый звук, паузы нет.
    Next,
}

/// Вместо паузы: старый звук тянется до последней пустой шестнадцатой, а на ней уже новая нота.
fn fill(hands: &mut [Vec<Tap>; 2], busy: &mut [bool], fresh: &mut [bool]) {
    let mut i = 1;
    while i < LAST * SLOTS {
        if busy[i] {
            i += 1;
            continue;
        }
        let from = i;
        while i < LAST * SLOTS && !busy[i] {
            i += 1;
        }
        let slot = i - 1;
        let tops = |h: usize, a: usize, b: usize| hands[h].iter().filter(move |t| (a..b).contains(&t.slot)).map(|t| t.key);
        // Кто играл последним, тот и начинает заново. В октаве считаем от нижнего голоса.
        let hand = usize::from(tops(0, from - 1, from).next().is_none());
        let last = tops(hand, from - 1, from).min().unwrap_or(60);
        let next: Vec<u8> = tops(0, i, i + 6).chain(tops(1, i, i + 6)).collect();
        let near: Vec<u8> = tops(0, i, i + 2).chain(tops(1, i, i + 2)).collect();
        let bass = tops(1, i, i + 1).next().is_some();
        // На стыке частей звук не перетянуть: блок кончается. Там разбег падает тихим эхом вниз.
        let mut edge = 0;
        if SCENES.iter().any(|s| {
            edge += s.room * SLOTS;
            (from..i).contains(&edge)
        }) {
            let mut key = last;
            for at in from..i {
                let Some(k) = (key.saturating_sub(12)..=key.saturating_sub(2)).rev().find(|k| next.iter().any(|n| n % 12 == k % 12)) else { break };
                key = k;
                hands[0].push(Tap { slot: at, key, vel: level(at as f32 / SLOTS as f32) - 0.06 });
                busy[at] = true;
            }
            fresh[from] = true;
            fresh[i] |= bass;
            continue;
        }
        // Нота нового аккорда заметно ниже оборванной: слышно, что разбег начался с начала.
        let pick = (last.saturating_sub(12)..=last.saturating_sub(3))
            .filter(|k| next.iter().any(|n| n % 12 == k % 12) && !near.contains(k))
            .min_by_key(|k| (*k as i32 - (last as i32 - 7)).abs());
        if let Some(key) = pick {
            hands[hand].push(Tap { slot, key, vel: level(slot as f32 / SLOTS as f32) - 0.08 });
            busy[slot] = true;
            fresh[slot] = true;
            fresh[i] |= bass;
        } else {
            fresh[i] = true;
        }
    }
    hands.iter_mut().for_each(|v| v.sort_by_key(|t| t.slot));
}

/// Нажатия обеих рук и педаль: для каждой шестнадцатой, где кончится её звук.
fn score(cut: Cut) -> ([Vec<Tap>; 2], Vec<usize>) {
    let accent = if cut == Cut::Rest { 0.12 } else { 0.08 };
    let total: usize = SCENES.iter().map(|s| s.room * SLOTS).sum();
    let mut hands = [vec![], vec![]];
    // Звучит ли что-нибудь и меняется ли педаль.
    let (mut busy, mut fresh) = (vec![false; total], vec![false; total]);
    let mut at = 0;
    for s in &SCENES {
        for (b, bar) in s.bars.iter().enumerate() {
            let t0 = at + b * SLOTS;
            for (h, line) in bar.iter().enumerate() {
                for (i, w) in line.split_whitespace().enumerate().filter(|(_, w)| *w != ".") {
                    let slot = t0 + i;
                    busy[slot] = true;
                    fresh[slot] |= w.starts_with('/') || (h == 1 && i == 0);
                    let loud = level(slot as f32 / SLOTS as f32);
                    let mut vel = loud + if h == 1 { -0.08 } else { -0.02 };
                    if w.ends_with('!') {
                        vel += accent;
                    }
                    if h == 1 && i % 6 == 0 {
                        vel += 0.07;
                    }
                    let v: Vec<u8> = w.trim_matches(['!', '/']).split('+').map(key).collect();
                    // В октаве ведёт верхний голос.
                    hands[h].extend(v.iter().enumerate().map(|(k, key)| Tap { slot, key: *key, vel: vel - 0.05 * (v.len() - 1 - k) as f32 }));
                }
            }
        }
        at += s.room * SLOTS;
    }
    if cut == Cut::Next {
        fill(&mut hands, &mut busy, &mut fresh);
    }
    let mut ends = vec![total; total];
    let mut end = total;
    for i in (0..total).rev() {
        if !busy[i] && i < LAST * SLOTS && cut == Cut::Rest {
            end = i;
        }
        ends[i] = end;
        if fresh[i] {
            end = i;
        }
    }
    // Внутри разбега звук нарастает: тем резче слышно, что его оборвали.
    let mut run = vec![0usize; total];
    for i in 1..total {
        let on = busy[i] && busy[i - 1] && (cut == Cut::Rest || !fresh[i]);
        run[i] = if on { run[i - 1] + 1 } else { 0 };
    }
    for t in hands.iter_mut().flatten() {
        t.vel += (run[t.slot] as f32 * 0.012).min(0.07);
    }
    (hands, ends)
}

pub fn undertow(cut: Cut) -> Project {
    let mut p = Project { bpm: BPM, meter: 2, root: 10, scale: 0, name: NAME.into(), ..Default::default() };
    let grand = |tone: f32| {
        let mut i = preset(InstKind::Real, "Concert grand");
        // Демпферы падают сразу: без этого обрыв превратится в затухание.
        (i.p[0], i.p[5]) = (tone, if cut == Cut::Rest { 0.07 } else { 0.11 });
        i
    };
    let rh = p.add_track("Right hand", grand(0.56));
    let lh = p.add_track("Left hand", grand(0.5));
    for (i, vol, send) in [(rh, 0.88, 0.2), (lh, 0.74, 0.16)] {
        p.tracks[i].vol = vol;
        p.tracks[i].ch[ch::SEND] = send;
    }
    p.ready();
    // Небольшая комната: длинный зал замазал бы паузы.
    p.buses[0].fx[0].p = vec![0.45, 1.1, 0.5, 0.012, 1.0];
    let mut glue = p.make_fx(FxKind::Comp);
    glue.p = vec![-18.0, 1.8, 0.012, 0.18, 3.0];
    p.master_fx.push(glue);

    let (hands, ends) = score(cut);
    // Перед тишиной звук снимается чуть раньше, а новой нотой гасится точно в её начале.
    let lift = if cut == Cut::Rest { 0.12 } else { 0.0 };
    let mut rng = Rng(59);
    let step = STEP as f32;
    let notes: [Vec<Note>; 2] = hands.map(|v| {
        let mut out: Vec<Note> = v
            .iter()
            .enumerate()
            .map(|(i, x)| {
                // Та же клавиша не может звучать дважды: второй удар кончает первый.
                let again = v[i + 1..].iter().find(|y| y.key == x.key && y.slot > x.slot).map_or(usize::MAX, |y| y.slot);
                let end = ends[x.slot].min(again) as f32 - lift;
                let from = ((x.slot as f32 + rng.bi() * 0.035) * step).max(0.0);
                let vel = (x.vel + rng.bi() * 0.025).clamp(0.15, 1.0);
                Note { t: from.round() as u32, len: (end * step - from).max(6.0).round() as u32, key: x.key, vel, ..Note::default() }
            })
            .collect();
        out.sort_by_key(|n| (n.t, n.key));
        out
    });

    place(&mut p, &[(rh, &notes[0]), (lh, &notes[1])]);
    p
}

/// Раскладывает ноты дорожек по частям пьесы.
fn place(p: &mut Project, lines: &[(usize, &Vec<Note>)]) {
    let (mut at, bar) = (0, p.bar());
    for s in &SCENES {
        let room = s.room as u32;
        let i = p.add_part(s.name, room);
        p.parts[i].clips.push(Clip { bar: at, len: room, off: 0 });
        // Нота, сыгранная на волосок раньше границы, всё равно начинает новую часть.
        let (from, to) = (at * bar, (at + room) * bar);
        for &(track, all) in lines {
            let near = |n: &Note| (from..to).contains(&(n.t + 2));
            let v: Vec<Note> = all.iter().filter(|n| near(n)).map(|n| Note { t: n.t.saturating_sub(from), ..*n }).collect();
            if !v.is_empty() {
                let id = p.tracks[track].id;
                p.parts[i].notes.insert(id, v);
            }
        }
        at += room;
    }
}

/// Нижняя струна гитары и последний лад акустики.
const LOW: u8 = 40;
const HIGH: u8 = 84;

/// Та же пьеса для одной гитары: всё укладывается в её диапазон и в шесть струн.
pub fn guitar() -> Project {
    let mut p = Project { bpm: BPM, meter: 2, root: 10, scale: 0, name: NAME.into(), ..Default::default() };
    let mut i = preset(InstKind::Real, "Steel guitar");
    // Ладонь гасит струны сразу, как демпфер.
    (i.p[0], i.p[5]) = (0.56, 0.07);
    let g = p.add_track("Guitar", i);
    p.tracks[g].vol = 0.9;
    p.tracks[g].ch[ch::SEND] = 0.22;
    p.ready();
    p.buses[0].fx[0].p = vec![0.45, 1.2, 0.5, 0.012, 1.0];
    let mut glue = p.make_fx(FxKind::Comp);
    glue.p = vec![-20.0, 2.0, 0.01, 0.16, 4.0];
    p.master_fx.push(glue);

    let ([right, left], ends) = score(Cut::Next);
    // Высокие разбеги опускаются на октаву целиком, иначе мелодия сломается посередине.
    let mut slots: Vec<Vec<(u8, f32)>> = vec![vec![]; ends.len()];
    let mut at = 0;
    while at < ends.len() {
        let end = ends[at].max(at + 1);
        let run = || right.iter().filter(|t| (at..end).contains(&t.slot));
        // Октавы гитара играет одной верхней нотой, поэтому считаем по ней.
        let top = run().map(|t| t.key).max().unwrap_or(0);
        let down = if top > HIGH { 12 } else { 0 };
        for t in run() {
            slots[t.slot].push((t.key - down, t.vel));
        }
        for t in left.iter().filter(|t| (at..end).contains(&t.slot)) {
            let up = LOW.saturating_sub(t.key).div_ceil(12) * 12;
            slots[t.slot].push((t.key + up, t.vel));
        }
        at = end;
    }
    for v in &mut slots {
        v.sort_by_key(|x| x.0);
        v.dedup_by_key(|x| x.0);
        // Удвоение октавой ниже мелодии на гитаре лишнее: пальцы нужны басу.
        let top = v.last().map_or(0, |x| x.0);
        if v.len() > 1 {
            v.retain(|x| x.0 + 12 != top || x.0 < 52);
        }
        while v.len() > 4 {
            v.remove(1);
        }
    }

    let mut rng = Rng(83);
    let step = STEP as f32;
    let mut out: Vec<Note> = vec![];
    // Звучащие струны: какая нота в `out` и какая клавиша.
    let mut ring: Vec<(usize, u8)> = vec![];
    let mut till = 0;
    for (slot, v) in slots.iter().enumerate() {
        if slot >= till {
            ring.clear();
        }
        for (k, (key, vel)) in v.iter().enumerate() {
            let from = ((slot as f32 + k as f32 * 0.05 + rng.bi() * 0.03) * step).max(0.0).round() as u32;
            // Соседние ноты берутся на одной струне, а струн всего шесть.
            let mut stop = |x: &(usize, u8)| {
                let n: &mut Note = &mut out[x.0];
                n.len = n.len.min(from.saturating_sub(n.t)).max(6);
            };
            ring.retain(|x| {
                let same = x.1.abs_diff(*key) <= 2;
                if same {
                    stop(x);
                }
                !same
            });
            if ring.len() >= 6 {
                stop(&ring.remove(0));
            }
            ring.push((out.len(), *key));
            let end = (ends[slot] as f32 * step) as u32;
            let vel = (vel + rng.bi() * 0.03).clamp(0.15, 1.0);
            out.push(Note { t: from, len: end.saturating_sub(from).max(6), key: *key, vel, ..Note::default() });
            till = ends[slot];
        }
    }
    place(&mut p, &[(g, &out)]);
    p
}

/// Проверка записи: такты полные, ноты в ладу и под рукой, обрывов много.
pub fn tests() -> Vec<(bool, String)> {
    let mut wrong = vec![];
    for s in &SCENES {
        for (i, bar) in s.bars.iter().enumerate() {
            for (h, line) in bar.iter().enumerate() {
                let n = line.split_whitespace().count();
                let wide = line.split_whitespace().filter(|w| *w != ".").any(|w| {
                    let v: Vec<u8> = w.trim_matches(['!', '/']).split('+').map(key).collect();
                    v.iter().max().zip(v.iter().min()).is_some_and(|(a, b)| a - b > 12)
                });
                if n != SLOTS || wide {
                    wrong.push(format!("{} {} рука {h}: {n}", s.name, i + 1));
                }
            }
        }
    }
    let p = undertow(Cut::Rest);
    let all: Vec<&Note> = p.parts.iter().flat_map(|x| x.notes.values().flatten()).collect();
    let stray = all.iter().filter(|n| !p.in_scale(n.key)).count();
    let (hands, ends) = score(Cut::Rest);
    let mut slots: Vec<usize> = hands.iter().flatten().map(|t| t.slot).collect();
    slots.sort_unstable();
    slots.dedup();
    let cuts = slots.iter().filter(|s| ends[**s] == **s + 1 && !slots.contains(&(**s + 1))).count();
    let count: usize = hands.iter().map(Vec::len).sum();
    // Вторая версия: ни одной паузы, каждый обрыв закрыт новой нотой.
    let (flow, till) = score(Cut::Next);
    let mut on: Vec<usize> = flow.iter().flatten().map(|t| t.slot).collect();
    on.sort_unstable();
    on.dedup();
    let holes = on.windows(2).filter(|w| till[w[0]] < w[1]).count();
    let q = undertow(Cut::Next);
    // Гитара: диапазон, не больше шести струн сразу, ничего не потеряно.
    let r = guitar();
    let strings: Vec<&Note> = r.parts.iter().flat_map(|x| x.notes.values().flatten()).collect();
    let (lo, hi) = strings.iter().fold((127, 0), |m, n| (m.0.min(n.key), m.1.max(n.key)));
    let hold = r.parts.iter().flat_map(|x| x.notes.values()).flat_map(|v| v.iter().map(|n| v.iter().filter(|m| m.t <= n.t && m.t + m.len > n.t + 3).count())).max().unwrap_or(0);
    let out = strings.iter().filter(|n| !r.in_scale(n.key)).count();
    let alien = q.parts.iter().flat_map(|x| x.notes.values().flatten()).filter(|n| !q.in_scale(n.key)).count();
    vec![
        (lo >= LOW && hi <= HIGH && hold <= 6 && out == 0 && strings.len() >= on.len(), format!("Пьеса {NAME} для гитары: {} нот от {} до {}, струн сразу {hold}, чужих {out}", strings.len(), key_name(lo), key_name(hi))),
        (holes == 0 && alien == 0 && on.len() > slots.len() + 80, format!("Пьеса {NAME} без пауз: {} шестнадцатых, дыр {holes}, чужих {alien}", on.len())),
        (wrong.is_empty(), format!("Пьеса {NAME}: такты полные, аккорды под рукой {wrong:?}")),
        (stray == 0 && all.len() == count, format!("Пьеса {NAME}: {} нот из {count}, чужих {stray}", all.len())),
        (cuts > 80 && slots.first() == Some(&0) && p.song_bars() == 64, format!("Пьеса {NAME}: {} шестнадцатых, обрывов {cuts}, тактов 6/8: {}", slots.len(), p.song_bars())),
    ]
}
