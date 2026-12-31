//! Готовые стили для старта и генератор идей: биты, мелодии, аккорды, бас.
use crate::dsp::Rng;
use crate::model::*;
use crate::params::{DRUMS, FxKind, InstKind};
use crate::{banners, pieces, undertow};

pub struct Style {
    pub name: &'static str,
    pub about: &'static str,
    pub bpm: f32,
    swing: f32,
    root: u8,
    scale: usize,
    /// X громко, x обычно, o тихо, точка = пауза. Один символ = 1/16.
    kick: &'static str,
    snare: &'static str,
    hat: &'static str,
    open: &'static str,
    perc: &'static str,
    /// Номер барабана для второй, третьей и пятой строки.
    snare_kind: f32,
    hat_kind: f32,
    perc_kind: f32,
    /// Установка: 0 студийная, 1 плотная, 2 драм-машина.
    kit: f32,
    /// Ступени аккордов по тактам.
    prog: [i32; 4],
    /// 1 тоника, 3 терция, 5 квинта, 8 октава, дефис тянет ноту.
    bass: &'static str,
    bass_inst: (InstKind, &'static str),
    chord_inst: (InstKind, &'static str),
    lead_inst: (InstKind, &'static str),
    /// Средняя нота мелодии: у каждого инструмента свой удобный регистр.
    lead_key: u8,
    /// Нот в аккорде. 0 значит квинтаккорд для гитары с перегрузом.
    voices: usize,
    /// Ритм аккордов, те же обозначения.
    stab: &'static str,
    pump: bool,
    lofi: bool,
    /// Перегруз, голосовые нарезки и эффекты на стыках частей.
    dirt: bool,
    /// Готовая мелодия: шестнадцатая от начала, ступень лада, длина. Пустая значит придумать.
    riff: &'static [(u32, i32, u32)],
    seed: u32,
}

/// Ковбелл для Phonk: рисунок 3-3-2, в конце каждой четвёрки спуск к низкой второй ступени.
const COWBELL: &[(u32, i32, u32)] = &[
    (0, 0, 3), (3, 0, 3), (6, 2, 2), (8, 1, 3), (11, 0, 3), (14, -1, 2),
    (16, 0, 3), (19, 0, 3), (22, 4, 2), (24, 3, 3), (27, 2, 3), (30, 1, 2),
    (32, 0, 3), (35, 0, 3), (38, 2, 2), (40, 1, 3), (43, 0, 3), (46, -1, 2),
    (48, -2, 3), (51, -1, 3), (54, 0, 2), (56, 5, 2), (58, 4, 2), (60, 2, 2), (62, 1, 2),
];

pub const STYLES: [Style; 10] = [
    Style {
        name: "Lo-fi",
        about: "Slow beat, felt piano, vinyl crackle",
        bpm: 78.0,
        swing: 0.55,
        root: 2,
        scale: 5,
        kick: "X.....x...x.....",
        snare: "....X.......X...",
        hat: "x.o.x.o.x.o.x.oo",
        open: "................",
        perc: "..........o....o",
        snare_kind: 1.0,
        hat_kind: 3.0,
        perc_kind: 7.0,
        kit: 1.0,
        prog: [0, 3, 4, 2],
        bass: "1-----.5--1---..",
        bass_inst: (InstKind::Real, "Upright bass"),
        chord_inst: (InstKind::Real, "Felt piano"),
        lead_inst: (InstKind::Real, "Rhodes"),
        lead_key: 74,
        voices: 4,
        stab: "x------.o-------",
        pump: false,
        lofi: true,
        dirt: false,
        riff: &[],
        seed: 11,
    },
    Style {
        name: "Trap",
        about: "Deep 808, fast hats, dark melody",
        bpm: 142.0,
        swing: 0.0,
        root: 5,
        scale: 4,
        kick: "X.....x...X.....",
        snare: "........X.......",
        hat: "x.x.x.xxx.x.xoxo",
        open: "..............x.",
        perc: "...o......o.....",
        snare_kind: 2.0,
        hat_kind: 3.0,
        perc_kind: 7.0,
        kit: 2.0,
        prog: [0, 0, 5, 4],
        bass: "1-----1---8---..",
        bass_inst: (InstKind::Sub, "Classic 808"),
        chord_inst: (InstKind::Real, "Choir ooh"),
        lead_inst: (InstKind::Real, "Music box"),
        lead_key: 77,
        voices: 4,
        stab: "x---------------",
        pump: false,
        lofi: false,
        dirt: false,
        riff: &[],
        seed: 23,
    },
    Style {
        name: "House",
        about: "Steady kick, pumping piano chords",
        bpm: 124.0,
        swing: 0.12,
        root: 9,
        scale: 0,
        kick: "X...X...X...X...",
        snare: "....X.......X...",
        hat: "o.oxo.oxo.oxo.ox",
        open: "..x...x...x...x.",
        perc: "x..x..o...x..o..",
        snare_kind: 2.0,
        hat_kind: 3.0,
        perc_kind: 6.0,
        kit: 2.0,
        prog: [0, 5, 2, 6],
        bass: "..1-..1-..1-..58",
        bass_inst: (InstKind::Wave, "Saw bass"),
        chord_inst: (InstKind::Real, "Electric grand"),
        lead_inst: (InstKind::Wave, "Pluck"),
        lead_key: 74,
        voices: 4,
        stab: "x--..x--..x-..x-",
        pump: true,
        lofi: false,
        dirt: false,
        riff: &[],
        seed: 37,
    },
    Style {
        name: "Night drive",
        about: "Eighties synths over a steady bass",
        bpm: 104.0,
        swing: 0.0,
        root: 4,
        scale: 0,
        kick: "X...x...X...x...",
        snare: "....X.......X...",
        hat: "x.x.x.x.x.x.x.x.",
        open: "..............x.",
        perc: "............x.xx",
        snare_kind: 1.0,
        hat_kind: 3.0,
        perc_kind: 5.0,
        kit: 2.0,
        prog: [0, 5, 3, 6],
        bass: "1.1.1.1.1.1.8.1.",
        bass_inst: (InstKind::Wave, "Saw bass"),
        chord_inst: (InstKind::Wave, "Warm pad"),
        lead_inst: (InstKind::Wave, "Bright lead"),
        lead_key: 74,
        voices: 4,
        stab: "x---------------",
        pump: true,
        lofi: false,
        dirt: false,
        riff: &[],
        seed: 41,
    },
    Style {
        name: "Drum and bass",
        about: "Fast broken beat, wide bass",
        bpm: 174.0,
        swing: 0.0,
        root: 7,
        scale: 0,
        kick: "X.........X.....",
        snare: "....X..o.o..X..o",
        hat: "x.x.x.x.x.x.x.x.",
        open: "......x.........",
        perc: "x.xxx.xxx.xxx.xx",
        snare_kind: 1.0,
        hat_kind: 3.0,
        perc_kind: 8.0,
        kit: 1.0,
        prog: [0, 5, 2, 4],
        bass: "1-------1---5---",
        bass_inst: (InstKind::Wave, "Wobble bass"),
        chord_inst: (InstKind::Wave, "Frost pad"),
        lead_inst: (InstKind::Real, "Vibraphone"),
        lead_key: 74,
        voices: 4,
        stab: "x---------------",
        pump: false,
        lofi: false,
        dirt: false,
        riff: &[],
        seed: 59,
    },
    Style {
        name: "Pop",
        about: "Piano, guitar, a bright hook",
        bpm: 112.0,
        swing: 0.0,
        root: 0,
        scale: 1,
        kick: "X.....x.X.......",
        snare: "....X.......X...",
        hat: "x.x.x.x.x.x.x.x.",
        open: "..............o.",
        perc: "o.oxo.oxo.oxo.ox",
        snare_kind: 1.0,
        hat_kind: 3.0,
        perc_kind: 12.0,
        kit: 1.0,
        prog: [0, 4, 5, 3],
        bass: "1-----1-1---5---",
        bass_inst: (InstKind::Real, "Finger bass"),
        chord_inst: (InstKind::Real, "Concert grand"),
        lead_inst: (InstKind::Real, "Steel guitar"),
        lead_key: 69,
        voices: 4,
        stab: "x-------x-----x-",
        pump: false,
        lofi: false,
        dirt: false,
        riff: &[],
        seed: 73,
    },
    Style {
        name: "Rock",
        about: "Distorted guitar, organ, live drums",
        bpm: 128.0,
        swing: 0.0,
        root: 4,
        scale: 0,
        kick: "X.....x.X.x.....",
        snare: "....X.......X...",
        hat: "X.x.X.x.X.x.X.x.",
        open: "................",
        perc: "............o.xX",
        snare_kind: 1.0,
        hat_kind: 3.0,
        perc_kind: 18.0,
        kit: 0.0,
        prog: [0, 5, 2, 6],
        bass: "1.1.1.1.1.1.5.8.",
        bass_inst: (InstKind::Real, "Growl bass"),
        chord_inst: (InstKind::Real, "Distorted guitar"),
        lead_inst: (InstKind::Real, "Rock organ"),
        lead_key: 72,
        voices: 0,
        stab: "x-----x-x---x-x-",
        pump: false,
        lofi: false,
        dirt: false,
        riff: &[],
        seed: 88,
    },
    Style {
        name: "Jazz",
        about: "Walking double bass, piano, saxophone",
        bpm: 104.0,
        swing: 0.62,
        root: 5,
        scale: 5,
        kick: "o.......o.....o.",
        snare: "......o........o",
        hat: "x...x.oox...x.oo",
        open: "................",
        perc: "....x.......x...",
        snare_kind: 7.0,
        hat_kind: 11.0,
        perc_kind: 3.0,
        kit: 0.0,
        prog: [0, 3, 1, 4],
        bass: "1---3---5---8---",
        bass_inst: (InstKind::Real, "Upright bass"),
        chord_inst: (InstKind::Real, "Concert grand"),
        lead_inst: (InstKind::Real, "Tenor sax"),
        lead_key: 62,
        voices: 4,
        stab: "..x-......x--...",
        pump: false,
        lofi: false,
        dirt: false,
        riff: &[],
        seed: 97,
    },
    Style {
        name: "Orchestra",
        about: "Strings, French horn, timpani and harp",
        bpm: 88.0,
        swing: 0.0,
        root: 2,
        scale: 4,
        kick: "X.......x.....x.",
        snare: "................",
        hat: "................",
        open: "................",
        perc: "x...............",
        snare_kind: 1.0,
        hat_kind: 12.0,
        perc_kind: 15.0,
        kit: 0.0,
        prog: [0, 5, 3, 4],
        bass: "1-------5---8---",
        bass_inst: (InstKind::Real, "Cellos"),
        chord_inst: (InstKind::Real, "String section"),
        lead_inst: (InstKind::Real, "French horn"),
        lead_key: 62,
        voices: 4,
        stab: "x---------------",
        pump: false,
        lofi: false,
        dirt: false,
        riff: &[],
        seed: 104,
    },
    Style {
        name: "Phonk",
        about: "Cowbell melody, hard 808, vocal chops",
        bpm: 130.0,
        swing: 0.0,
        root: 1,
        scale: 6,
        kick: "X..x..X...X..x..",
        snare: "....X.......X...",
        hat: "x.x.x.xxx.x.x.xx",
        open: "..x...x...x...x.",
        perc: "x.oxx.oxx.oxx.ox",
        snare_kind: 2.0,
        hat_kind: 3.0,
        perc_kind: 8.0,
        kit: 2.0,
        prog: [0, 0, 0, 5],
        bass: "1--1--^---1--5--",
        bass_inst: (InstKind::Sub, "Hard 808"),
        chord_inst: (InstKind::Real, "Choir ah"),
        lead_inst: (InstKind::Bell, "Phonk cowbell"),
        lead_key: 73,
        voices: 3,
        stab: "x---------------",
        pump: true,
        lofi: false,
        dirt: true,
        riff: COWBELL,
        seed: 666,
    },
];

/// Карточка на стартовом экране: стиль или готовая пьеса.
pub struct Card {
    pub name: &'static str,
    pub about: &'static str,
    pub bpm: f32,
    /// Рисунок одного такта: удары бочки или ноты мелодии.
    pub cells: Vec<bool>,
}

pub fn cards() -> Vec<Card> {
    let mut v: Vec<Card> = STYLES.iter().map(|s| Card { name: s.name, about: s.about, bpm: s.bpm, cells: s.kick.chars().map(|c| c != '.').collect() }).collect();
    let cells = (0..16).map(|i| [0, 6, 8, 12, 14].contains(&i)).collect();
    v.push(Card { name: pieces::NAME, about: pieces::ABOUT, bpm: pieces::BPM, cells });
    let cells = (0..16).map(|i| ![5, 9, 15].contains(&i)).collect();
    v.push(Card { name: undertow::NAME, about: undertow::ABOUT, bpm: undertow::BPM, cells });
    v
}

/// С чего открывается программа: ключ настройки, имя и описание.
pub const START: [(&str, &str, &str); 4] = [
    ("undertow", undertow::NAME, undertow::ABOUT),
    ("guitar", "Undertow for guitar", "The same runs on a guitar"),
    ("banners", banners::NAME, "A heroic piece for strings alone"),
    ("tide", pieces::NAME, pieces::ABOUT),
];

pub fn start(key: &str) -> Project {
    match key {
        "guitar" => undertow::guitar(),
        "banners" => banners::banners(),
        "tide" => pieces::low_tide(),
        _ => undertow::undertow(undertow::Cut::Next),
    }
}

/// Проект карточки номер `i`.
pub fn template(i: usize) -> Project {
    match STYLES.get(i) {
        Some(s) => build(s),
        None if i == STYLES.len() => pieces::low_tide(),
        None if i == STYLES.len() + 1 => undertow::undertow(undertow::Cut::Rest),
        // Версии той же пьесы без пауз и для гитары. Карточек у них нет.
        None if i == STYLES.len() + 2 => undertow::undertow(undertow::Cut::Next),
        None if i == STYLES.len() + 3 => undertow::guitar(),
        // Героическая пьеса для струнных, тоже без карточки.
        None => banners::banners(),
    }
}

pub fn preset(kind: InstKind, name: &str) -> Instrument {
    if kind == InstKind::Real {
        return crate::catalog::by_name(name).map_or_else(|| Instrument::new(kind), |s| s.make());
    }
    let mut i = Instrument::new(kind);
    if let Some((_, set)) = kind.presets().iter().find(|p| p.0 == name) {
        for (k, v) in *set {
            i.p[*k] = *v;
        }
    }
    i
}

pub fn drum(kind: f32) -> Instrument {
    let mut i = Instrument::new(InstKind::Drum);
    i.p[0] = kind;
    i
}

/// Барабан из нужной установки.
pub fn hit(kind: f32, kit: f32) -> Instrument {
    let mut i = if kind == 0.0 && kit > 1.5 { preset(InstKind::Drum, "Tight kick") } else { drum(kind) };
    i.p[5] = kit;
    i
}

/// Новый пустой проект: набор барабанов, бас, клавиши и лид, одна часть.
pub fn blank() -> Project {
    let mut p = Project::default();
    for (n, k) in [("Kick", 0.0), ("Snare", 1.0), ("Clap", 2.0), ("Hi-hat", 3.0), ("Open hat", 4.0)] {
        p.add_track(n, drum(k));
    }
    p.add_track("Bass", preset(InstKind::Real, "Finger bass"));
    p.add_track("Piano", preset(InstKind::Real, "Concert grand"));
    p.add_track("Guitar", preset(InstKind::Real, "Steel guitar"));
    p.add_track("Strings", preset(InstKind::Real, "String section"));
    p.add_part("Beat", 1);
    p.ready();
    p
}

fn vel(c: char) -> Option<f32> {
    match c {
        'X' => Some(1.0),
        'x' => Some(0.78),
        'o' => Some(0.45),
        _ => None,
    }
}

fn steps(pat: &str, bars: u32) -> Vec<Note> {
    (0..bars)
        .flat_map(|b| {
            pat.chars().enumerate().filter_map(move |(i, c)| {
                vel(c).map(|v| Note { t: b * BAR + i as u32 * STEP, len: STEP, key: 60, vel: v, ..Note::default() })
            })
        })
        .collect()
}

/// Нота лада: ступень `deg` от тоники рядом с `near`.
fn degree(p: &Project, near: u8, deg: i32) -> u8 {
    let base = near as i32 + (p.root as i32 - near as i32).rem_euclid(12);
    let base = if base - near as i32 > 6 { base - 12 } else { base };
    p.scale_step(base.clamp(0, 127) as u8, deg)
}

/// Трезвучие (или больше) терциями по ладу.
pub fn chord_from(p: &Project, root: u8, count: usize) -> Vec<u8> {
    (0..count).map(|i| p.scale_step(root, i as i32 * 2)).collect()
}

fn runs(pat: &str) -> Vec<(char, u32, u32)> {
    let c: Vec<char> = pat.chars().collect();
    let mut v = vec![];
    for i in 0..c.len() {
        if c[i] != '.' && c[i] != '-' {
            let n = c[i + 1..].iter().take_while(|x| **x == '-').count();
            v.push((c[i], i as u32 * STEP, (n as u32 + 1) * STEP));
        }
    }
    v
}

fn chords(p: &Project, prog: &[i32; 4], stab: &str, bars: u32, voices: usize) -> Vec<Note> {
    let (mut v, bar) = (vec![], p.bar());
    for b in 0..bars {
        let root = degree(p, 57, prog[b as usize % 4]);
        let mut keys = if voices == 0 {
            let low = if root > 52 { root - 12 } else { root };
            vec![low, low + 7, low + 12]
        } else {
            chord_from(p, root, voices)
        };
        // Обращение: держим аккорды в одном регистре, чтобы они не прыгали.
        for k in &mut keys {
            while *k > 71 {
                *k -= 12;
            }
        }
        keys.sort_unstable();
        keys.dedup();
        for (c, t, len) in runs(stab) {
            for (i, k) in keys.iter().enumerate() {
                let hum = 0.04 * i as f32;
                v.push(Note { t: b * bar + t, len, key: *k, vel: vel(c).unwrap_or(0.7) * (0.82 - hum), ..Note::default() });
            }
        }
    }
    v
}

fn bass(p: &Project, prog: &[i32; 4], pat: &str, bars: u32) -> Vec<Note> {
    let (mut v, bar) = (vec![], p.bar());
    for b in 0..bars {
        let root = degree(p, 36, prog[b as usize % 4]);
        let root = if root > 43 { root - 12 } else { root };
        for (c, t, len) in runs(pat) {
            let key = match c {
                '3' => p.scale_step(root, 2),
                '5' => p.scale_step(root, 4),
                '8' | '^' => root + 12,
                _ => root,
            };
            // «^» через такт съезжает на октаву вверх без нового удара.
            let slide = (c == '^' && b % 2 == 1) as u8;
            v.push(Note { t: b * bar + t, len, key, vel: 0.85, slide, ..Note::default() });
        }
    }
    v
}

/// Придумывает мелодию: короткий мотив повторяется со сдвигом под аккорд, в конце ответ.
pub fn melody(p: &Project, prog: &[i32; 4], bars: u32, center: u8, rng: &mut Rng) -> Vec<Note> {
    let rhythms: [&str; 8] = match p.meter {
        0 => [
            "x--x--x-x---x-..",
            "x---x-x---x-x---",
            "..x-x-x---x-x-..",
            "x-----x-x-----x-",
            "x-x-..x-x-..x---",
            "...x--x--x--x---",
            "x---....x-x-x---",
            "x--x--x--x--x-x-",
        ],
        1 => ["x---x---x-x-", "x-------x---", "x-----x-x---", "x-x-x---x---", "x---x-x-x---", "..x-x-x-x-..", "x-------x-x-", "x---x-----x-"],
        _ => ["x---x-x---x-", "x-----x---x-", "x-x-x-x-----", "x---x-x-----", "x-x-x-x---x-", "x-----x-x-x-", "..x-x-x---x-", "x---x-x-x-x-"],
    };
    let (bar, beat) = (p.bar(), p.meter().beat());
    let motif = runs(rhythms[rng.below(8)]);
    let answer = runs(rhythms[rng.below(8)]);
    let line = |n: usize, rng: &mut Rng| -> Vec<i32> {
        let mut d = [0, 2, 4][rng.below(3)];
        (0..n)
            .map(|_| {
                let now = d;
                d += if rng.chance(0.72) { [-1, 1][rng.below(2)] } else { [-3, -2, 2, 3][rng.below(4)] };
                d = d.clamp(-2, 7);
                now
            })
            .collect()
    };
    let (la, lb) = (line(motif.len(), rng), line(answer.len(), rng));
    let mut v = vec![];
    for b in 0..bars {
        let last = b % 4 == 3;
        let (pat, deg) = if last { (&answer, &lb) } else { (&motif, &la) };
        let shift = prog[b as usize % 4];
        // Сдвиг берём ближайший, чтобы мелодия не улетала вверх.
        let shift = if shift > 3 { shift - 7 } else { shift };
        for (i, (_, t, len)) in pat.iter().enumerate() {
            let strong = t % beat == 0;
            let mut d = deg[i] + shift;
            if strong && (deg[i]).rem_euclid(2) == 1 {
                d -= 1;
            }
            if last && i + 1 == pat.len() {
                d = shift;
            }
            v.push(Note {
                t: b * bar + t,
                len: *len,
                key: degree(p, center, d),
                vel: if strong { 0.85 } else { 0.62 + rng.unit() * 0.12 },
                ..Note::default()
            });
        }
    }
    v
}

/// Придумывает рисунок для барабана по его роли.
pub fn beat(kind: usize, bars: u32, meter: u8, rng: &mut Rng) -> Vec<Note> {
    let mut v = vec![];
    let m = &METERS[(meter as usize).min(METERS.len() - 1)];
    // Вероятность удара на каждой шестнадцатой.
    let w: &[f32] = match (meter, kind) {
        (0, 0) => &[1.0, 0.0, 0.05, 0.12, 0.15, 0.05, 0.4, 0.15, 0.55, 0.08, 0.45, 0.1, 0.05, 0.08, 0.2, 0.1],
        (0, 1 | 2) => &[0.0, 0.0, 0.0, 0.04, 1.0, 0.0, 0.0, 0.14, 0.0, 0.12, 0.0, 0.0, 1.0, 0.0, 0.08, 0.14],
        (0, 3 | 8 | 11 | 12) => &[0.95, 0.25, 0.9, 0.3, 0.95, 0.25, 0.9, 0.35, 0.95, 0.25, 0.9, 0.3, 0.95, 0.35, 0.9, 0.45],
        (0, 4) => &[0.0, 0.0, 0.35, 0.0, 0.0, 0.0, 0.4, 0.0, 0.0, 0.0, 0.3, 0.0, 0.0, 0.0, 0.7, 0.0],
        (0, 10) => &[0.9, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        (0, _) => &[0.1, 0.1, 0.25, 0.4, 0.1, 0.2, 0.35, 0.25, 0.1, 0.3, 0.4, 0.2, 0.1, 0.35, 0.35, 0.25],
        // Вальс: бочка на раз, малый на два и три.
        (1, 0) => &[1.0, 0.0, 0.05, 0.05, 0.05, 0.0, 0.2, 0.08, 0.1, 0.05, 0.35, 0.1],
        (1, 1 | 2) => &[0.0, 0.0, 0.0, 0.05, 0.9, 0.0, 0.05, 0.08, 0.9, 0.0, 0.12, 0.1],
        // Две волны: бочка на раз, малый на четыре.
        (_, 0) => &[1.0, 0.0, 0.1, 0.0, 0.35, 0.05, 0.1, 0.0, 0.2, 0.0, 0.45, 0.05],
        (_, 1 | 2) => &[0.0, 0.0, 0.0, 0.0, 0.06, 0.08, 1.0, 0.0, 0.0, 0.0, 0.12, 0.12],
        (_, 3 | 8 | 11 | 12) => &[0.95, 0.12, 0.9, 0.15, 0.9, 0.2, 0.95, 0.12, 0.9, 0.15, 0.9, 0.3],
        (_, 4) => &[0.0, 0.0, 0.0, 0.0, 0.3, 0.0, 0.0, 0.0, 0.0, 0.0, 0.6, 0.0],
        (_, 10) => &[0.9, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        _ => &[0.1, 0.1, 0.3, 0.2, 0.35, 0.15, 0.1, 0.2, 0.35, 0.2, 0.35, 0.2],
    };
    let mut first = vec![];
    for b in 0..bars {
        // Такты похожи друг на друга, меняется только каждый второй.
        if b % 2 == 0 || first.is_empty() || rng.chance(0.4) {
            first = (0..w.len()).filter(|i| rng.chance(w[*i])).collect::<Vec<usize>>();
        }
        if kind == 10 && b % 4 != 0 {
            continue;
        }
        for i in &first {
            let strong = (*i as u32 * STEP).is_multiple_of(m.beat());
            let vel = if strong { 0.95 } else if w[*i] < 0.5 { 0.5 } else { 0.7 };
            v.push(Note { t: b * m.bar() + *i as u32 * STEP, len: STEP, key: 60, vel, ..Note::default() });
        }
    }
    v
}

/// Аккорды одной кнопкой: случайная, но проверенная последовательность.
pub fn random_prog(p: &Project, rng: &mut Rng) -> [i32; 4] {
    let minor = [[0, 5, 2, 6], [0, 3, 5, 4], [0, 6, 5, 6], [0, 2, 6, 3], [0, 5, 3, 4]];
    let major = [[0, 4, 5, 3], [0, 5, 3, 4], [3, 4, 2, 5], [0, 2, 3, 4], [5, 3, 0, 4]];
    if p.scale == 1 { major[rng.below(5)] } else { minor[rng.below(5)] }
}

pub fn random_chords(p: &Project, bars: u32, rng: &mut Rng) -> Vec<Note> {
    let prog = random_prog(p, rng);
    let stabs = match p.meter {
        0 => ["x---------------", "x-------x-------", "x-----x---x-----", "x--..x--..x-..x-"],
        1 => ["x-----------", "x---x---x---", "....x---x---", "x-------x---"],
        _ => ["x-----------", "x-----x-----", "x---x-x---x-", "x-x-x-x-x-x-"],
    };
    chords(p, &prog, stabs[rng.below(4)], bars, 4)
}

pub fn random_bass(p: &Project, bars: u32, rng: &mut Rng) -> Vec<Note> {
    let prog = random_prog(p, rng);
    let pats = match p.meter {
        0 => ["1-----1---1---..", "1.1.1.1.1.1.8.1.", "1--1--1-..5-8-..", "..1-..1-..1-..5-"],
        1 => ["1-----------", "1-------5---", "1---5---8---", "1-----1-5---"],
        _ => ["1-----5-----", "1---1-5---5-", "1-5-8-5-8-5-", "1-----1---5-"],
    };
    bass(p, &prog, pats[rng.below(4)], bars)
}

pub fn build(s: &Style) -> Project {
    let mut p = Project { bpm: s.bpm, swing: s.swing, root: s.root, scale: s.scale, name: s.name.into(), ..Default::default() };
    let mut rng = Rng(s.seed);
    let kick = p.add_track("Kick", hit(0.0, s.kit));
    let snare = p.add_track(DRUMS[s.snare_kind as usize], hit(s.snare_kind, s.kit));
    let hat = p.add_track(DRUMS[s.hat_kind as usize], hit(s.hat_kind, s.kit));
    let open = p.add_track("Open hat", hit(4.0, s.kit));
    let perc = p.add_track(DRUMS[s.perc_kind as usize], hit(s.perc_kind, s.kit));
    let crash = p.add_track("Crash", hit(10.0, s.kit));
    let bs = p.add_track("Bass", preset(s.bass_inst.0, s.bass_inst.1));
    let ch = p.add_track("Chords", preset(s.chord_inst.0, s.chord_inst.1));
    let ld = p.add_track("Melody", preset(s.lead_inst.0, s.lead_inst.1));
    let set = |p: &mut Project, i: usize, vol: f32, pan: f32| {
        p.tracks[i].vol = vol;
        p.tracks[i].pan = pan;
    };
    set(&mut p, kick, 0.82, 0.0);
    set(&mut p, snare, 0.7, 0.0);
    set(&mut p, hat, 0.46, 0.15);
    set(&mut p, open, 0.42, -0.12);
    set(&mut p, perc, 0.42, -0.3);
    set(&mut p, crash, 0.45, 0.1);
    // Записи живых инструментов тише синтезаторов: у них больше запас на громкие ноты.
    let lift = |kind: InstKind| if kind == InstKind::Real { 1.16 } else { 1.0 };
    set(&mut p, bs, 0.72 * lift(s.bass_inst.0), 0.0);
    set(&mut p, ch, 0.56 * lift(s.chord_inst.0), 0.0);
    set(&mut p, ld, 0.56 * lift(s.lead_inst.0), 0.0);
    let add = |p: &mut Project, i: usize, k: FxKind, vals: &[(usize, f32)]| {
        let mut f = p.make_fx(k);
        for (a, b) in vals {
            f.p[*a] = *b;
        }
        p.tracks[i].fx.push(f);
    };
    add(&mut p, snare, FxKind::Reverb, &[(0, 0.3), (1, 0.8), (4, 0.14)]);
    if s.pump {
        add(&mut p, bs, FxKind::Pump, &[(0, 0.75)]);
        add(&mut p, ch, FxKind::Pump, &[(0, 0.65)]);
    }
    if s.lofi {
        add(&mut p, ch, FxKind::Lofi, &[(0, 11.0), (1, 15000.0), (2, 0.4), (3, 0.35)]);
        add(&mut p, ch, FxKind::Filter, &[(1, 3200.0), (2, 0.05)]);
    }
    if s.dirt {
        add(&mut p, bs, FxKind::Drive, &[(0, 1.0), (1, 0.22), (2, 5000.0)]);
        add(&mut p, ch, FxKind::Lofi, &[(0, 10.0), (1, 9000.0), (2, 0.5), (3, 0.2)]);
        add(&mut p, ld, FxKind::Drive, &[(1, 0.3), (2, 7000.0)]);
        // В фонке впереди ковбелл, бочка ему уступает.
        set(&mut p, ld, 0.88, 0.0);
        set(&mut p, kick, 0.7, 0.0);
        set(&mut p, snare, 0.84, 0.0);
        set(&mut p, hat, 0.54, 0.15);
    }
    add(&mut p, ch, FxKind::Eq, &[(0, 140.0)]);
    add(&mut p, ch, FxKind::Reverb, &[(1, 2.6), (4, 0.24)]);
    add(&mut p, ld, FxKind::Eq, &[(0, 180.0)]);
    add(&mut p, ld, FxKind::Echo, &[(4, 0.24)]);
    add(&mut p, ld, FxKind::Reverb, &[(1, 2.0), (4, 0.2)]);
    let glue = p.make_fx(FxKind::Comp);
    p.master_fx.push(glue);
    p.master_fx[0].p = if s.kit > 1.5 { vec![-14.0, 2.0, 0.02, 0.18, 2.0] } else { vec![-20.0, 2.0, 0.03, 0.22, 5.0] };

    let ids: Vec<u32> = p.tracks.iter().map(|t| t.id).collect();
    let chord_notes = chords(&p, &s.prog, s.stab, 4, s.voices);
    let bass_notes = bass(&p, &s.prog, s.bass, 4);
    let lead = if s.riff.is_empty() {
        melody(&p, &s.prog, 4, s.lead_key, &mut rng)
    } else {
        let one = |x: &(u32, i32, u32)| Note { t: x.0 * STEP, len: x.2 * STEP, key: degree(&p, s.lead_key, x.1), vel: if x.0 % 8 == 0 { 0.95 } else { 0.78 }, ..Note::default() };
        s.riff.iter().map(one).collect()
    };
    let boom = vec![Note { t: 0, len: STEP, key: 60, vel: 0.8, ..Note::default() }];

    let a = p.add_part("Intro", 4);
    let b = p.add_part("Verse", 4);
    let c = p.add_part("Hook", 4);
    let n = &mut p.parts[a].notes;
    n.insert(ids[ch], chord_notes.clone());
    n.insert(ids[hat], steps(s.hat, 4));
    let n = &mut p.parts[b].notes;
    n.insert(ids[kick], steps(s.kick, 4));
    n.insert(ids[snare], steps(s.snare, 4));
    n.insert(ids[hat], steps(s.hat, 4));
    n.insert(ids[bs], bass_notes.clone());
    n.insert(ids[ch], chord_notes.clone());
    let n = &mut p.parts[c].notes;
    n.insert(ids[kick], steps(s.kick, 4));
    n.insert(ids[snare], steps(s.snare, 4));
    n.insert(ids[hat], steps(s.hat, 4));
    n.insert(ids[open], steps(s.open, 4));
    n.insert(ids[perc], steps(s.perc, 4));
    n.insert(ids[crash], boom);
    n.insert(ids[bs], bass_notes);
    n.insert(ids[ch], chord_notes);
    n.insert(ids[ld], lead.clone());
    if s.dirt {
        extras(&mut p, [a, b, c], ids[ld], lead);
    }
    for part in &mut p.parts {
        part.notes.retain(|_, v| !v.is_empty());
    }
    // Барабаны, которым в этом стиле нечего играть, только занимают место.
    for i in (0..p.tracks.len()).rev() {
        let id = p.tracks[i].id;
        if !p.parts.iter().any(|x| x.notes.contains_key(&id)) {
            p.remove_track(i);
        }
    }
    arrange(&mut p);
    p.ready();
    p
}


/// Сэмплы вокруг бита: винил, нарастание перед битом, удар на припеве, нарезки голоса между ударами.
fn extras(p: &mut Project, [intro, verse, hook]: [usize; 3], bell: u32, lead: Vec<Note>) {
    let note = |t: u32, len: u32, key: u8, vel: f32| Note { t, len, key, vel, ..Note::default() };
    let put = |p: &mut Project, name: &str, vol: f32, pan: f32, at: &[(usize, Vec<Note>)]| {
        let i = p.add_track(name, preset(InstKind::Real, name));
        (p.tracks[i].vol, p.tracks[i].pan) = (vol, pan);
        let id = p.tracks[i].id;
        for (part, v) in at {
            p.parts[*part].notes.insert(id, v.clone());
        }
        i
    };
    let home = degree(p, 61, 0);
    let chops = |bars: [u32; 4]| bars.iter().flat_map(|b| [(6, 0), (9, 0), (12, -5)].map(|(s, k)| note(b * BAR + s * STEP, STEP * 2, (home as i32 + k) as u8, 0.8))).collect::<Vec<_>>();
    let vox = put(p, "Vocal chop", 0.68, 0.0, &[(hook, chops([0, 1, 2, 3])), (verse, chops([1, 3, 3, 3])[..6].to_vec())]);
    let mut echo = p.make_fx(FxKind::Echo);
    echo.p[4] = 0.3;
    p.tracks[vox].fx.push(echo);
    put(p, "Vinyl crackle", 0.6, 0.0, &[(intro, vec![note(0, BAR * 4, 60, 0.8)]), (verse, vec![note(0, BAR * 4, 60, 0.8)])]);
    put(p, "Noise riser", 0.74, 0.0, &[(intro, vec![note(BAR * 2, BAR * 2, 60, 0.8)])]);
    put(p, "Impact", 0.84, 0.0, &[(hook, vec![note(0, BAR, 60, 0.9)])]);
    // Вступление держится на одном ковбелле, приглушённом силой нажатия.
    p.parts[intro].notes.insert(bell, lead.into_iter().map(|n| Note { vel: n.vel * 0.7, ..n }).collect());
}

/// «Собрать трек за меня»: раскладывает части по знакомой схеме песни.
pub fn arrange(p: &mut Project) {
    let weight = |x: &Part| x.notes.values().filter(|n| !n.is_empty()).count();
    let mut order: Vec<usize> = (0..p.parts.len()).filter(|&i| weight(&p.parts[i]) > 0).collect();
    if order.is_empty() {
        return;
    }
    // Чем больше инструментов играет, тем ближе часть к припеву.
    order.sort_by_key(|&i| weight(&p.parts[i]));
    for x in &mut p.parts {
        x.clips.clear();
    }
    let n = order.len();
    let (intro, main) = (order[0], order[n - 1]);
    let verse = order[n / 2];
    let plan: Vec<(usize, u32)> = match n {
        1 => vec![(main, 16)],
        2 => vec![(intro, 8), (main, 16), (intro, 4), (main, 8)],
        _ => vec![(intro, 4), (verse, 8), (main, 8), (verse, 8), (main, 8), (intro, 4)],
    };
    let mut bar = 0;
    for (i, len) in plan {
        let whole = len.next_multiple_of(p.parts[i].bars.max(1));
        p.parts[i].clips.push(Clip { bar, len: whole, off: 0 });
        bar += whole;
    }
}
