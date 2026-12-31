//! «Banners at Dawn»: героическая пьеса для одних струнных, сочинённая для Taktonia.
//! Галоп виолончелей, широкая тема, а в кульминации ре минор становится ре мажором.
use crate::dsp::Rng;
use crate::model::*;
use crate::params::{FxKind, InstKind, ch};
use crate::pieces::{key, tune};
use crate::styles::preset;

pub const NAME: &str = "Banners at Dawn";
pub const BPM: f32 = 138.0;

/// Мелодия такта «нота.длина» и аккорд. Черта делит такт пополам, после дроби бас.
type Bar = (&'static str, &'static str);

/// Что играют низкие струны под мелодией.
#[derive(Clone, Copy, PartialEq)]
enum Under {
    /// Галоп одних виолончелей.
    Ride,
    /// Галоп виолончелей и альтов.
    Charge,
    /// Широкие переборы, тема дышит.
    Flow,
    /// Все вместе бьют в ритме мелодии.
    Hits,
}

struct Scene {
    name: &'static str,
    under: Under,
    /// Сдвиг мелодии: первые скрипки, вторые, виолончели. Пусто: не играют мелодию.
    lead: [Option<i32>; 3],
    /// Вторые скрипки идут вторым голосом под первыми.
    pair: bool,
    bars: &'static [Bar],
}

const SCENES: [Scene; 7] = [
    Scene {
        name: "Intro",
        under: Under::Ride,
        lead: [None, Some(0), None],
        pair: false,
        bars: &[("", "Dm"), ("", "Dm"), ("D4.4 F4.4 Bb4.8", "Bb"), ("C5.8 E5.4 C#5.4", "C | A")],
    },
    Scene {
        name: "Theme",
        under: Under::Ride,
        lead: [None, Some(0), Some(-12)],
        pair: false,
        bars: &[
            ("D4.6 A4.2 D5.6 E5.2", "Dm"),
            ("F5.6 E5.2 D5.4 Bb4.4", "Bb"),
            ("C5.6 A4.2 F4.4 A4.4", "F"),
            ("G4.6 A4.2 C5.4 E5.4", "C"),
            ("D5.6 Bb4.2 G5.6 F5.2", "Gm"),
            ("F5.4 E5.2 D5.2 A4.8", "Dm/F"),
            ("Bb4.6 D5.2 F5.4 G5.4", "Bb"),
            ("A5.8 E5.4 C#5.4", "A"),
        ],
    },
    Scene {
        name: "Chorus",
        under: Under::Charge,
        lead: [Some(0), None, Some(-12)],
        pair: true,
        bars: &[
            ("D5.6 A5.2 D6.6 E6.2", "Dm"),
            ("F6.6 E6.2 D6.4 Bb5.4", "Bb"),
            ("C6.6 A5.2 F5.4 A5.4", "F"),
            ("G5.6 A5.2 C6.4 E6.4", "C"),
            ("D6.6 Bb5.2 G6.6 F6.2", "Gm"),
            ("F6.4 E6.2 D6.2 A5.8", "Dm/F"),
            ("Bb5.6 D6.2 F6.4 E6.4", "Bb | C"),
            ("D6.12 -.4", "Dm"),
        ],
    },
    Scene {
        name: "Second theme",
        under: Under::Flow,
        lead: [Some(0), None, None],
        pair: true,
        bars: &[
            ("D5.8 F5.4 A5.4", "Bb"),
            ("G5.12 E5.4", "C"),
            ("C5.8 E5.4 G5.4", "Am"),
            ("F5.12 D5.4", "Dm"),
            ("Bb4.4 D5.4 G5.4 Bb5.4", "Gm"),
            ("A5.6 G5.2 E5.8", "C"),
            ("F5.4 A5.4 C6.8", "F"),
            ("C#6.8 A5.4 E5.4", "A"),
        ],
    },
    Scene {
        name: "Build",
        under: Under::Charge,
        lead: [Some(0), Some(-12), None],
        pair: false,
        bars: &[
            ("D5.1 F5.1 Bb5.1 F5.1 D5.1 F5.1 Bb5.1 F5.1 D5.1 F5.1 Bb5.1 F5.1 D5.1 F5.1 Bb5.1 C6.1", "Bb"),
            ("E5.1 G5.1 C6.1 G5.1 E5.1 G5.1 C6.1 G5.1 E5.1 G5.1 C6.1 G5.1 E5.1 G5.1 C6.1 D6.1", "C"),
            ("F5.1 A5.1 D6.1 A5.1 F5.1 A5.1 D6.1 A5.1 G5.1 Bb5.1 D6.1 Bb5.1 G5.1 Bb5.1 D6.1 E6.1", "Dm | Gm"),
            ("A5.1 C#6.1 E6.1 C#6.1 A5.1 C#6.1 E6.1 C#6.1 A4.1 C#5.1 E5.1 A5.1 E6.2 -.2", "A"),
        ],
    },
    Scene {
        name: "Climax",
        under: Under::Charge,
        lead: [Some(0), Some(-12), None],
        pair: false,
        bars: &[
            ("D5.6 A5.2 D6.6 E6.2", "D"),
            ("F#6.6 E6.2 D6.4 A5.4", "D/F#"),
            ("B5.6 D6.2 G6.4 F#6.4", "G"),
            ("E6.6 D6.2 C#6.4 E6.4", "A"),
            ("D6.6 B5.2 F#6.6 E6.2", "Bm"),
            ("D6.4 C#6.2 B5.2 D6.8", "G"),
            ("F6.4 D6.4 E6.4 G6.4", "Bb | C"),
            ("F#6.16", "D"),
        ],
    },
    Scene {
        name: "Outro",
        under: Under::Charge,
        lead: [Some(0), Some(-12), None],
        pair: false,
        bars: &[
            ("D6.3 A5.3 D6.2 F#6.8", "D"),
            ("D6.6 F6.2 G6.6 E6.2", "Bb | C"),
            ("F#6.16", "D"),
            ("D6.2 -.2 A5.2 -.2 D6.4 -.4", "D"),
            ("D6.14 -.2", "D"),
        ],
    },
];

/// Сила игры по тактам: от приглушённого галопа до полного состава.
const LEVEL: [(f32, f32); 13] = [
    (0.0, 0.46),
    (3.9, 0.68),
    (4.0, 0.66),
    (11.9, 0.78),
    (12.0, 0.82),
    (19.9, 0.86),
    (20.0, 0.58),
    (24.0, 0.66),
    (27.9, 0.82),
    (28.0, 0.7),
    (31.7, 0.97),
    (32.0, 0.94),
    (45.0, 0.98),
];

struct Tap {
    t: f32,
    len: f32,
    key: u8,
    vel: f32,
}

fn level(bar: f32) -> f32 {
    let i = LEVEL.iter().rposition(|x| x.0 <= bar).unwrap_or(0);
    let (a, z) = (LEVEL[i], LEVEL[(i + 1).min(LEVEL.len() - 1)]);
    a.1 + (z.1 - a.1) * ((bar - a.0) / (z.0 - a.0).max(1e-3)).clamp(0.0, 1.0)
}

/// Аккорд: бас виолончелей и четыре звука для альтов, начиная с соль малой октавы.
fn chord(s: &str) -> (u8, Vec<u8>) {
    let (name, low) = s.trim().split_once('/').unwrap_or((s.trim(), ""));
    let minor = name.ends_with('m');
    let root = key(&format!("{}4", name.trim_end_matches('m'))) % 12;
    let tones = [root, (root + if minor { 3 } else { 4 }) % 12, (root + 7) % 12];
    let low = if low.is_empty() { root } else { key(&format!("{low}4")) % 12 };
    let bass = (38..50).find(|k| k % 12 == low).unwrap_or(38);
    (bass, (55..80).filter(|k| tones.contains(&(k % 12))).take(4).collect())
}

const V1: usize = 0;
const V2: usize = 1;
const VA: usize = 2;
const VC: usize = 3;
const DB: usize = 4;
const TR: usize = 5;
/// Короткие удары смычком вместе с началом долгих нот: без них мелодия вступает вяло.
const AC: usize = 6;

fn score() -> [Vec<Tap>; 7] {
    let mut out: [Vec<Tap>; 7] = Default::default();
    let mut bar = 0;
    for s in &SCENES {
        for (b, (line, chords)) in s.bars.iter().enumerate() {
            let t0 = bar as f32 * 16.0;
            let last = s.name == "Outro" && b >= 3;
            let under = if last { Under::Hits } else { s.under };
            let half: Vec<(u8, Vec<u8>)> = chords.split('|').map(chord).collect();
            let at = |t: f32| &half[(t as usize * half.len() / 16).min(half.len() - 1)];
            let loud = |t: f32| level((t0 + t) / 16.0);
            let song = tune(line);
            for (t, len, k) in &song {
                let (t, len) = (*t, *len);
                let quick = len < 1.5;
                let vel = loud(t) + if t % 8.0 == 0.0 { 0.04 } else if len <= 2.0 { -0.04 } else { 0.0 };
                // Долгие ноты связаны, короткие отрывисты.
                let hold = if quick { 0.85 } else { len + 0.35 };
                let mut say = |who: usize, key: u8, vel: f32| out[who].push(Tap { t: t0 + t, len: hold, key, vel });
                let up = |d: i32| (*k as i32 + d) as u8;
                if let Some(d) = s.lead[0] {
                    say(V1, up(d), vel);
                }
                if let Some(d) = s.lead[1] {
                    say(V2, up(d), vel - 0.03);
                }
                if let Some(d) = s.lead[2] {
                    say(VC, up(d), vel + 0.02);
                }
                if s.pair {
                    let tones = &at(t).1;
                    if let Some(x) = (50..=k - 3).rev().find(|x| tones.iter().any(|y| y % 12 == x % 12)) {
                        say(V2, x, vel - 0.08);
                    }
                }
                if !quick {
                    for d in s.lead.iter().flatten().take(2) {
                        out[AC].push(Tap { t: t0 + t, len: 0.8, key: up(*d), vel: vel - 0.04 });
                    }
                }
            }
            let part = 16.0 / half.len() as f32;
            for (h, (low, tones)) in half.iter().enumerate() {
                let t = h as f32 * part;
                let mut put = |who: usize, t: f32, len: f32, key: u8, vel: f32| out[who].push(Tap { t: t0 + t, len, key, vel });
                match under {
                    Under::Ride | Under::Charge => {
                        // Галоп: восьмая и две шестнадцатых на каждую долю.
                        for beat in 0..part as usize / 4 {
                            let q = t + beat as f32 * 4.0;
                            let v = loud(q);
                            let cello = if beat % 2 == 0 { [*low, low + 12, low + 12] } else { [low + 7, low + 12, low + 12] };
                            let viola = [[0, 1, 1], [0, 2, 2], [1, 3, 3], [1, 2, 2]][beat % 4].map(|i| tones[i]);
                            for (i, (d, soft)) in [(0.0, 0.0), (2.0, 0.13), (3.0, 0.07)].into_iter().enumerate() {
                                put(VC, q + d, if i == 0 { 1.4 } else { 0.8 }, cello[i], v - soft);
                                if under == Under::Charge {
                                    put(VA, q + d, if i == 0 { 1.4 } else { 0.8 }, viola[i], v - soft - 0.04);
                                }
                            }
                        }
                        put(DB, t, part - 0.5, low - 12, loud(t));
                    }
                    Under::Flow => {
                        for i in 0..part as usize / 2 {
                            let q = t + i as f32 * 2.0;
                            put(VA, q, 2.3, tones[[0, 1, 2, 3, 2, 1, 2, 1][i % 8]], loud(q) - 0.12);
                        }
                        put(VC, t, part * 0.5 + 0.3, *low, loud(t) - 0.02);
                        put(VC, t + part * 0.5, part * 0.5 + 0.3, low + 7, loud(t) - 0.06);
                        put(DB, t, part, low - 12, loud(t) - 0.06);
                    }
                    Under::Hits => {
                        for (q, len, _) in song.iter().filter(|x| x.0 >= t && x.0 < t + part) {
                            let long = if *len < 4.0 { 1.4 } else { *len };
                            tones.iter().for_each(|k| put(VA, *q, long, *k, loud(*q)));
                            put(VC, *q, long, *low, loud(*q) + 0.02);
                            put(VC, *q, long, low + 12, loud(*q));
                            put(DB, *q, long, low - 12, loud(*q) + 0.02);
                        }
                    }
                }
                // Тремоло держит гармонию, пока низ скачет.
                if !matches!(under, Under::Flow) && !(last && b == 3) {
                    let end = if s.name == "Build" && b == 3 { part - 2.0 } else { part + 0.2 };
                    tones.iter().skip(1).for_each(|k| put(TR, t, end, *k, loud(t) - 0.08));
                }
            }
            bar += 1;
        }
    }
    out
}

pub fn banners() -> Project {
    let mut p = Project { bpm: BPM, root: 2, scale: 0, name: NAME.into(), ..Default::default() };
    let bow = |name: &str, tone: f32, attack: f32, release: f32| {
        let mut i = preset(InstKind::Real, name);
        (i.p[0], i.p[4], i.p[5]) = (tone, attack, release);
        i
    };
    let set = [
        ("Violins 1", bow("String section", 0.6, 0.02, 0.35), 1.0, -0.3),
        ("Violins 2", bow("String section", 0.54, 0.02, 0.35), 0.92, -0.12),
        ("Violas", bow("String section", 0.5, 0.004, 0.3), 0.6, 0.14),
        ("Cellos", bow("Cellos", 0.54, 0.004, 0.32), 0.76, 0.32),
        ("Double basses", bow("Cellos", 0.4, 0.01, 0.35), 0.74, 0.12),
        ("Tremolo", bow("Tremolo strings", 0.46, 0.08, 0.5), 0.6, 0.0),
        ("Bow accents", bow("String section", 0.6, 0.001, 0.25), 0.76, -0.2),
    ];
    let ids: Vec<usize> = set
        .into_iter()
        .map(|(name, inst, vol, pan)| {
            let i = p.add_track(name, inst);
            (p.tracks[i].vol, p.tracks[i].pan) = (vol, pan);
            p.tracks[i].ch[ch::SEND] = 0.34;
            i
        })
        .collect();
    p.ready();
    // Большой зал: оркестру нужен воздух.
    p.buses[0].fx[0].p = vec![0.78, 2.4, 0.45, 0.022, 1.0];
    let mut glue = p.make_fx(FxKind::Comp);
    glue.p = vec![-20.0, 2.0, 0.015, 0.25, 5.0];
    p.master_fx.push(glue);
    // Тремоло само нарастает во вступлении и перед кульминацией.
    let swell = [(0, 0.3), (4 * BAR, 0.5), (28 * BAR, 0.42), (32 * BAR - PPQ, 0.78), (32 * BAR, 0.58)];
    p.autos.push(AutoLane { target: Target::TrackVol(p.tracks[ids[TR]].id), on: true, pts: swell.to_vec() });

    let mut rng = Rng(41);
    let step = STEP as f32;
    let mut at = 0;
    let lines: Vec<Vec<Note>> = score()
        .iter()
        .map(|v| {
            let mut v: Vec<Note> = v
                .iter()
                .map(|x| {
                    // Долгий смычок раскачивается, поэтому вступает на волосок раньше удара.
                    let early = if x.len > 1.6 { 0.35 } else { 0.0 };
                    let from = ((x.t - early + rng.bi() * 0.03) * step).max(0.0);
                    let end = (x.t + x.len) * step;
                    let vel = (x.vel + rng.bi() * 0.03).clamp(0.15, 1.0);
                    Note { t: from.round() as u32, len: (end - from).max(6.0).round() as u32, key: x.key, vel, ..Note::default() }
                })
                .collect();
            v.sort_by_key(|n| (n.t, n.key));
            v
        })
        .collect();
    for s in &SCENES {
        let room = s.bars.len() as u32;
        let i = p.add_part(s.name, room);
        p.parts[i].clips.push(Clip { bar: at, len: room, off: 0 });
        let (from, to) = (at * BAR, (at + room) * BAR);
        for (line, track) in lines.iter().zip(&ids) {
            let mine = |n: &&Note| (from..to).contains(&(n.t + 11));
            let v: Vec<Note> = line.iter().filter(mine).map(|n| Note { t: n.t.saturating_sub(from), ..*n }).collect();
            if !v.is_empty() {
                let id = p.tracks[*track].id;
                p.parts[i].notes.insert(id, v);
            }
        }
        at += room;
    }
    p
}

/// Проверка записи: такты полные, каждый голос в своём диапазоне.
pub fn tests() -> Vec<(bool, String)> {
    let mut wrong = vec![];
    for s in &SCENES {
        for (i, (line, _)) in s.bars.iter().enumerate().filter(|(_, x)| !x.0.is_empty()) {
            let sum: f32 = line.split_whitespace().filter_map(|w| w.split_once('.')?.1.parse::<f32>().ok()).sum();
            if sum != 16.0 {
                wrong.push(format!("{} {}: {sum}", s.name, i + 1));
            }
        }
    }
    let all = score();
    let range = [(55, 96), (50, 93), (48, 84), (36, 81), (24, 45), (55, 88), (50, 96)];
    let out: usize = all.iter().zip(range).map(|(v, (a, z))| v.iter().filter(|n| n.key < a || n.key > z).count()).sum();
    let count: usize = all.iter().map(Vec::len).sum();
    let p = banners();
    let kept: usize = p.parts.iter().flat_map(|x| x.notes.values()).map(Vec::len).sum();
    vec![(
        wrong.is_empty() && out == 0 && kept == count && p.song_bars() == 45,
        format!("Пьеса {NAME}: {kept} нот из {count}, вне диапазона {out}, тактов {}, неполные {wrong:?}", p.song_bars()),
    )]
}
