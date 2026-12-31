//! «Low Tide»: готовая пьеса для фортепиано, сочинённая для Taktonia.
//! Ноты записаны словами, а игра (громкость, педаль, дыхание темпа) считается здесь же.
use crate::dsp::Rng;
use crate::model::*;
use crate::params::{FxKind, InstKind, ch};
use crate::styles::preset;

pub const NAME: &str = "Low Tide";
pub const ABOUT: &str = "A sad piano piece with strings";
pub const BPM: f32 = 80.0;

/// Один такт: мелодия «нота.длина», левая рука и струнные нотами, краски аккорда.
struct Bar {
    tune: &'static str,
    left: &'static str,
    tone: &'static str,
    bows: &'static str,
}

const fn b(tune: &'static str, left: &'static str, tone: &'static str, bows: &'static str) -> Bar {
    Bar { tune, left, tone, bows }
}

/// Как правая рука играет мелодию.
#[derive(Clone, Copy, PartialEq)]
enum Hand {
    /// Одной нотой.
    Plain,
    /// С тихой второй нотой снизу.
    Pair,
    /// Мелодия сверху, под ней бегущие шестнадцатые.
    Run,
    /// Октавами с аккордом внутри.
    Wide,
}

struct Scene {
    name: &'static str,
    hand: Hand,
    bars: &'static [Bar],
    /// Сколько тактов занимает на дорожке: в конце пьесы больше, чем написано.
    room: u32,
}

const SCENES: [Scene; 6] = [
    Scene {
        name: "Intro",
        hand: Hand::Plain,
        room: 4,
        bars: &[
            b("D5.4 Bb5.4 A5.8", "Eb3 Bb3 D4 G4", "", ""),
            b("G5.6 F5.2 C5.8", "F3 C4 F4 A4", "", ""),
            b("Bb4.4 G5.4 F5.4 D5.4", "G2 D3 A3 Bb3", "", ""),
            b("C5.4 A4.8 D5.2 Bb5.2", "D3 A3 C4 F#4", "", ""),
        ],
    },
    Scene {
        name: "Theme",
        hand: Hand::Plain,
        room: 8,
        bars: &[
            b("A5.6 G5.2 D5.4 C5.2 A5.2", "Eb2 Bb2 G3 Bb3 D4 Bb3 G3 Bb2", "", ""),
            b("G5.6 F5.2 C5.4 Bb4.2 G5.2", "F2 C3 G3 A3 C4 A3 G3 C3", "", ""),
            b("F5.6 D5.2 A4.4 Bb4.2 C5.2", "D2 A2 F3 A3 C4 A3 F3 A2", "", ""),
            b("D5.6 Bb4.2 A4.6 D5.2", "G2 D3 A3 Bb3 D4 Bb3 A3 D3", "", ""),
            b("Eb5.6 D5.2 G5.8", "C2 G2 Eb3 Bb3 D4 Bb3 G3 Eb3", "", ""),
            b("F5.6 Eb5.2 Bb5.4 A5.4", "F2 C3 Eb3 Bb3 C4 Bb3 A3 Eb3", "", ""),
            b("Bb5.6 A5.2 F5.4 D5.4", "Bb1 F2 D3 F3 C4 F3 D3 F2", "", ""),
            b("G5.8 F#5.4 D5.2 Bb5.2", "D2 A2 D3 G3 C4 A3 F#3 A2", "", ""),
        ],
    },
    Scene {
        name: "Second theme",
        hand: Hand::Pair,
        room: 8,
        bars: &[
            b("A5.6 G5.2 D5.4 C5.2 A5.2", "Eb2 Bb2 Eb3 G3 Bb3 D4", "G Bb D", ""),
            b("G5.6 F5.2 C5.4 Bb4.2 G5.2", "F2 C3 F3 G3 A3 C4", "F A C", ""),
            b("F5.3 G5.1 F5.2 D5.2 A4.4 Bb4.2 C5.2", "D2 A2 D3 F3 A3 C4", "D F A", ""),
            b("D5.6 Bb4.2 A4.4 D5.2 G5.2", "G2 D3 G3 A3 Bb3 D4", "G Bb D", ""),
            b("Eb5.6 D5.2 G5.4 A5.2 Bb5.2", "C2 G2 C3 Eb3 Bb3 D4", "C Eb G", "C3 G3 Eb4"),
            b("C6.6 Bb5.2 A5.4 F5.4", "F2 C3 F3 A3 C4 Eb4", "F A C", "F3 C4 Eb4"),
            b("D6.6 C6.2 Bb5.4 F5.4", "Bb1 F2 D3 F3 Bb3 D4", "Bb D F", "Bb2 F3 D4"),
            b("G5.8 F#5.8", "Eb2 Bb2 Eb3 G3 Bb3 D4 | D2 A2 D3 F#3 A3 C4", "Bb D", "Eb3 Bb3 Eb4 | D3 A3 F#4"),
        ],
    },
    Scene {
        name: "Build",
        hand: Hand::Run,
        room: 8,
        bars: &[
            b("D6.8 Bb5.4 C6.4", "G2 D3 Bb3 D3 G3 D3 Bb3 D3", "G Bb D", "G3 D4 G4"),
            b("A5.8 D6.4 C6.4", "F#2 D3 A3 D3 C4 D3 A3 D3", "D F# A", "F#3 D4 A4"),
            b("Bb5.8 D6.4 F6.4", "F2 D3 Bb3 D3 F3 D3 Bb3 D3", "Bb D F", "F3 D4 Bb4"),
            b("E6.8 D6.4 C6.4", "E2 C3 G3 C3 Bb3 C3 G3 C3", "C E G", "E3 G4 C5"),
            b("Bb5.8 D6.4 G6.4", "Eb2 Bb2 G3 Bb2 D4 Bb3 G3 Bb2", "Eb G Bb", "Eb3 G4 Bb4"),
            b("F6.8 D6.4 Bb5.4", "D2 Bb2 F3 Bb2 D4 Bb3 F3 Bb2", "Bb D F", "D3 Bb4 D5"),
            b("Eb6.8 D6.4 C6.4", "C2 G2 Eb3 G2 Bb3 G3 Eb3 G2", "C Eb G", "C3 G4 Eb5"),
            b("D5.1 F#5.1 A5.1 C6.1 D6.1 C6.1 A5.1 F#5.1 A5.1 C6.1 D6.1 F#6.1 -.4", "D2 A2 F#3 A3 C4 A3 F#3 D3", "", "D3 A4 D5 | D3 A4 C5"),
        ],
    },
    Scene {
        name: "Climax",
        hand: Hand::Wide,
        room: 8,
        bars: &[
            b("A5.6 G5.2 D5.4 C5.2 A5.2", "Eb2 Bb2 Eb3 G3 Bb3 D4", "G Bb D", "Eb3 Bb3 G4 D5"),
            b("G5.6 F5.2 C5.4 Bb4.2 G5.2", "F2 C3 F3 G3 A3 C4", "F A C", "F3 C4 A4 C5"),
            b("F5.6 D5.2 A4.4 Bb4.2 C5.2", "D2 A2 D3 F3 A3 C4", "D F A", "D3 A3 F4 D5"),
            b("D5.6 Bb4.2 A4.4 C5.2 D5.2", "G2 D3 G3 A3 Bb3 D4", "G Bb D", "G3 D4 Bb4 D5"),
            b("Eb5.6 D5.2 G5.4 F5.2 Eb5.2", "C2 G2 C3 Eb3 Bb3 D4", "C Eb G", "C3 Bb3 G4 Eb5"),
            b("F5.6 Eb5.2 Bb5.4 A5.4", "F2 C3 F3 Bb3 C4 Eb4 C4 Bb3 F3 Bb3 C4 Eb4 C4 A3 F3 C3", "F C Eb", "F3 C4 F4 Eb5"),
            b("Bb5.6 A5.2 F5.4 D5.4", "Bb1 F2 D3 F3 Bb3 D4", "Bb D F", "Bb2 F4 Bb4 D5"),
            b("G5.8 F#5.4 -.4", "D2 A2 D3 G3 A3 C4 | D2 A2 D3 F#3 A3 C4", "D A", "D3 A3 G4 D5 | D3 A3 F#4 C5"),
        ],
    },
    Scene {
        name: "Outro",
        hand: Hand::Plain,
        room: 8,
        bars: &[
            b("A6.6 G6.2 D6.8", "Eb3 Bb3 D4 G4", "", "Eb3 Bb3 G4"),
            b("F6.6 D6.2 Bb5.8", "D3 Bb3 D4 F4", "", "D3 Bb3 F4"),
            b("Eb6.6 D6.2 G5.8", "C3 G3 Bb3 Eb4", "", "C3 G3 Eb4"),
            b("G5.8 F#5.8", "D3 A3 C4", "", ""),
            b("-.4 D5.4 Bb5.4 A5.4", "G2 D3 Bb3 D4", "", ""),
        ],
    },
];

/// Громкость по тактам: от шёпота до полного звука и обратно.
const LEVEL: [(f32, f32); 15] = [
    (0.0, 0.42),
    (3.0, 0.46),
    (4.0, 0.49),
    (11.0, 0.55),
    (12.0, 0.57),
    (17.5, 0.68),
    (19.5, 0.6),
    (20.0, 0.62),
    (27.5, 0.9),
    (28.0, 0.93),
    (33.5, 0.98),
    (35.0, 0.84),
    (35.7, 0.5),
    (36.0, 0.46),
    (44.0, 0.34),
];

/// Одно нажатие. Время и длина в шестнадцатых от начала пьесы.
#[derive(Clone, Copy)]
struct Tap {
    t: f32,
    len: f32,
    key: u8,
    vel: f32,
}

pub fn key(s: &str) -> u8 {
    let base = match s.as_bytes().first() {
        Some(b'C') => 0,
        Some(b'D') => 2,
        Some(b'E') => 4,
        Some(b'F') => 5,
        Some(b'G') => 7,
        Some(b'A') => 9,
        _ => 11,
    };
    let (by, rest) = match s.as_bytes().get(1) {
        Some(b'b') => (-1, 2),
        Some(b'#') => (1, 2),
        _ => (0, 1),
    };
    let octave: i32 = s.get(rest..).and_then(|x| x.parse().ok()).unwrap_or(4);
    (base + by + 12 * (octave + 1)).clamp(0, 127) as u8
}

fn keys(s: &str) -> Vec<u8> {
    s.split_whitespace().map(key).collect()
}

/// Мелодия такта: начало, длина, нота.
pub fn tune(s: &str) -> Vec<(f32, f32, u8)> {
    let mut t = 0.0;
    let mut v = vec![];
    for w in s.split_whitespace() {
        let (n, len) = w.split_once('.').unwrap_or((w, "4"));
        let len: f32 = len.parse().unwrap_or(4.0);
        if n != "-" {
            v.push((t, len, key(n)));
        }
        t += len;
    }
    v
}

/// Звуки аккорда ниже ноты, сверху вниз.
fn under(tone: &[u8], top: u8, gap: u8, count: usize) -> Vec<u8> {
    (0..=top.saturating_sub(gap)).rev().filter(|k| tone.contains(&(k % 12))).take(count).collect()
}

fn level(bar: f32) -> f32 {
    let i = LEVEL.iter().rposition(|x| x.0 <= bar).unwrap_or(0);
    let (a, z) = (LEVEL[i], LEVEL[(i + 1).min(LEVEL.len() - 1)]);
    a.1 + (z.1 - a.1) * ((bar - a.0) / (z.0 - a.0).max(1e-3)).clamp(0.0, 1.0)
}

/// Живой темп: фраза из четырёх тактов начинается и кончается чуть медленнее,
/// но в целом длится ровно четыре такта. Последние такты замедляются.
fn breath(t: f32) -> f32 {
    const DEPTH: [f32; 11] = [0.1, 0.06, 0.07, 0.05, 0.06, 0.03, 0.04, 0.025, 0.07, 0.06, 0.0];
    const LAST: f32 = (36 + 2) as f32 * 16.0;
    let q = t / 64.0;
    let d = DEPTH[(q as usize).min(DEPTH.len() - 1)];
    let wave = d * (std::f32::consts::TAU * q.fract()).sin() / std::f32::consts::TAU * 64.0;
    let slow = (t - LAST).max(0.0);
    t + if slow > 0.0 { 0.0 } else { wave } + slow * slow * 0.0062
}

pub fn low_tide() -> Project {
    let mut p = Project { bpm: BPM, root: 7, scale: 0, name: NAME.into(), ..Default::default() };
    let (right, left, bows) = scenes();
    let grand = |tone: f32| {
        let mut i = preset(InstKind::Real, "Concert grand");
        i.p[0] = tone;
        i
    };
    let rh = p.add_track("Right hand", grand(0.47));
    let lh = p.add_track("Left hand", grand(0.43));
    let mut strings = preset(InstKind::Real, "String section");
    (strings.p[0], strings.p[4], strings.p[5]) = (0.38, 0.35, 0.9);
    let st = p.add_track("Strings", strings);
    // Мелодия громче сопровождения, струнные за ними, как занавес.
    for (i, vol, send) in [(rh, 0.92, 0.34), (lh, 0.64, 0.28), (st, 0.6, 0.5)] {
        p.tracks[i].vol = vol;
        p.tracks[i].ch[ch::SEND] = send;
    }
    let mut eq = p.make_fx(FxKind::Eq);
    eq.p[0] = 110.0;
    p.tracks[st].fx.push(eq);
    p.ready();
    // Зал: длинный мягкий хвост, начинается чуть позже самого звука.
    p.buses[0].fx[0].p = vec![0.8, 3.4, 0.5, 0.025, 1.0];
    let mut glue = p.make_fx(FxKind::Comp);
    glue.p = vec![-24.0, 1.8, 0.03, 0.35, 5.0];
    p.master_fx.push(glue);

    let mut at = 0;
    for s in &SCENES {
        let i = p.add_part(s.name, s.room);
        p.parts[i].clips.push(Clip { bar: at, len: s.room, off: 0 });
        let (from, to) = (at * BAR, (at + s.room) * BAR);
        for (track, all) in [(rh, &right), (lh, &left), (st, &bows)] {
            let v: Vec<Note> = all.iter().filter(|n| (from..to).contains(&n.t)).map(|n| Note { t: n.t - from, ..*n }).collect();
            if !v.is_empty() {
                let id = p.tracks[track].id;
                p.parts[i].notes.insert(id, v);
            }
        }
        at += s.room;
    }
    p
}

/// Все нажатия пьесы по рукам, уже с педалью и живым темпом.
fn scenes() -> (Vec<Note>, Vec<Note>, Vec<Note>) {
    let (mut right, mut left, mut bows) = (vec![], vec![], vec![]);
    let mut pedal: Vec<f32> = vec![];
    let mut at = 0.0;
    for s in &SCENES {
        for (k, bar) in s.bars.iter().enumerate() {
            let t0 = at + k as f32 * 16.0;
            let loud = |t: f32| level(t / 16.0);
            pedal.push(t0);
            if bar.left.contains('|') {
                pedal.push(t0 + 8.0);
            }
            hand_left(&mut left, s.hand, bar, t0, &loud);
            hand_right(&mut right, s.hand, bar, t0, &loud);
            let halves: Vec<&str> = bar.bows.split('|').collect();
            let len = 16.0 / halves.len() as f32;
            for (h, x) in halves.iter().enumerate() {
                let t = t0 + h as f32 * len;
                bows.extend(keys(x).into_iter().map(|key| Tap { t, len: len + 0.6, key, vel: loud(t + len / 2.0) - 0.16 }));
            }
        }
        at += s.room as f32 * 16.0;
    }
    // Переход к кульминации: октавный затакт, а после неё тот же мотив шёпотом.
    let (top, end) = (28.0 * 16.0 - 4.0, 36.0 * 16.0 - 4.0);
    for (i, k) in [key("D5"), key("Bb5")].into_iter().enumerate() {
        let t = top + i as f32 * 2.0;
        right.extend([(k, 0.86), (k + 12, 0.88)].map(|(key, vel)| Tap { t, len: 2.0, key, vel }));
        right.push(Tap { t: end + i as f32 * 2.0, len: 2.0, key: k + 12, vel: 0.44 });
    }
    // Последняя нота левой руки, глубоко внизу.
    let close = 36.0 * 16.0 + 4.0 * 16.0;
    left.push(Tap { t: close + 12.0, len: 8.0, key: key("G1"), vel: 0.36 });

    let finish = at;
    let mut rng = Rng(77);
    let mut play = |v: Vec<Tap>, held: bool, ahead: f32| -> Vec<Note> {
        let mut out: Vec<Note> = v
            .into_iter()
            .map(|x| {
                let mut end = x.t + x.len;
                if held {
                    // Педаль: звук тянется до смены аккорда и чуть заходит за неё.
                    let next = pedal.iter().copied().find(|p| *p > x.t + 0.5).unwrap_or(finish + 16.0);
                    end = end.max(next + 0.5);
                }
                let loose = if held { rng.bi() * 0.03 } else { 0.0 };
                let from = (breath(x.t + loose - ahead) * STEP as f32).max(0.0);
                let to = (breath(end).min(finish) * STEP as f32).max(from + 6.0);
                let vel = (x.vel + if held { rng.bi() * 0.02 } else { 0.0 }).clamp(0.12, 1.0);
                Note { t: from.round() as u32, len: (to - from).round() as u32, key: x.key, vel, ..Note::default() }
            })
            .collect();
        out.sort_by_key(|n| (n.t, n.key));
        out
    };
    // Мелодия звучит на волосок раньше сопровождения: так играют пианисты.
    (play(right, true, 0.0), play(left, true, -0.05), play(bows, false, 0.0))
}

fn hand_left(out: &mut Vec<Tap>, hand: Hand, bar: &Bar, t0: f32, loud: &dyn Fn(f32) -> f32) {
    const WAVE: [usize; 16] = [0, 1, 2, 3, 4, 5, 4, 3, 2, 3, 4, 5, 4, 3, 2, 1];
    let halves: Vec<Vec<u8>> = bar.left.split('|').map(keys).collect();
    let slow = hand == Hand::Plain && halves[0].len() < 5;
    let mut line: Vec<(f32, u8)> = vec![];
    for (h, v) in halves.iter().enumerate() {
        let at = h as f32 * 16.0 / halves.len() as f32;
        match v.len() {
            // Шесть голосов раскладываются волной вверх и вниз.
            6 => line.extend(WAVE.iter().take(16 / halves.len()).enumerate().map(|(i, k)| (at + i as f32, v[*k]))),
            _ if slow => line.extend(v.iter().enumerate().map(|(i, k)| (at + i as f32 * 2.0, *k))),
            n => line.extend(v.iter().enumerate().map(|(i, k)| (at + i as f32 * 16.0 / n as f32, *k))),
        }
    }
    for (t, k) in line {
        let base = loud(t0 + t) - 0.15;
        // Бас держит такт, верх волны чуть заметнее середины.
        let accent = if t == 0.0 { 0.1 } else if t % 8.0 == 0.0 { 0.04 } else if t % 2.0 == 0.0 { 0.0 } else { -0.035 };
        out.push(Tap { t: t0 + t, len: 2.0, key: k, vel: base + accent });
        if t == 0.0 && matches!(hand, Hand::Run | Hand::Wide) {
            out.push(Tap { t: t0, len: 4.0, key: k - 12, vel: base + 0.06 });
        }
    }
}

fn hand_right(out: &mut Vec<Tap>, hand: Hand, bar: &Bar, t0: f32, loud: &dyn Fn(f32) -> f32) {
    let tone: Vec<u8> = keys(bar.tone).into_iter().map(|k| k % 12).collect();
    for (t, len, k) in tune(bar.tune) {
        let at = t0 + t;
        // Длинные ноты и сильные доли весомее, затакты легче.
        let weight = if t == 0.0 { 0.035 } else if len <= 2.0 { -0.045 } else { 0.0 };
        let vel = loud(at) + weight;
        out.push(Tap { t: at, len, key: k, vel });
        match hand {
            Hand::Plain => {}
            Hand::Pair if len >= 4.0 => out.extend(under(&tone, k, 3, 1).into_iter().map(|key| Tap { t: at, len, key, vel: vel - 0.15 })),
            Hand::Pair => {}
            Hand::Run if len < 4.0 => {}
            Hand::Run => {
                let v = under(&tone, k, 3, 4);
                let path: &[usize] = if len >= 8.0 { &[0, 1, 2, 3, 2, 1, 0] } else { &[0, 1, 0] };
                for (i, n) in path.iter().enumerate() {
                    if let Some(key) = v.get(*n) {
                        let lift = if i % 2 == 1 { 0.02 } else { 0.0 };
                        out.push(Tap { t: at + 1.0 + i as f32, len: 1.0, key: *key, vel: vel - 0.2 + lift });
                    }
                }
            }
            Hand::Wide => {
                out.push(Tap { t: at, len, key: k + 12, vel: vel - 0.02 });
                if len >= 4.0 {
                    let inner = under(&tone, k + 12, 3, 8).into_iter().filter(|x| *x >= k + 3).take(2);
                    out.extend(inner.map(|key| Tap { t: at, len, key, vel: vel - 0.13 }));
                }
            }
        }
    }
}

/// Проверка нотной записи: каждый такт ровно в шестнадцать шестнадцатых, ноты в пределах рояля.
pub fn tests() -> Vec<(bool, String)> {
    let mut wrong = vec![];
    for s in &SCENES {
        for (i, x) in s.bars.iter().enumerate() {
            let sum: f32 = x.tune.split_whitespace().filter_map(|w| w.split_once('.')?.1.parse::<f32>().ok()).sum();
            if sum != 16.0 {
                wrong.push(format!("{} {}: {sum}", s.name, i + 1));
            }
        }
    }
    let p = low_tide();
    let piano: Vec<&Note> = p.parts.iter().flat_map(|x| x.notes.values().flatten()).collect();
    let (lo, hi) = piano.iter().fold((127, 0), |m, n| (m.0.min(n.key), m.1.max(n.key)));
    // Верхний голос темы не должен выпадать из лада, кроме вводного тона.
    let stray = p.parts[1].notes[&p.tracks[0].id].iter().filter(|n| !p.in_scale(n.key) && n.key % 12 != 6).count();
    vec![
        (wrong.is_empty(), format!("Пьеса {NAME}: такты полные {wrong:?}")),
        (lo >= 21 && hi <= 108 && stray == 0, format!("Пьеса {NAME}: {} нот от {} до {}, чужих нот {stray}", piano.len(), key_name(lo), key_name(hi))),
        (p.song_bars() == 44, format!("Пьеса {NAME}: {} тактов при {BPM} ударах в минуту", p.song_bars())),
    ]
}
