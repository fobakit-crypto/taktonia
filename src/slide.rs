//! Слайды. Нота с пометкой не ударяет заново: в неё плавно съезжает та, что уже звучит.
use crate::model::*;
use std::collections::HashMap;

/// Обычный слайд занимает не больше восьмой, дальше нота просто держится.
pub const QUICK: u32 = PPQ / 2;
/// Сколько слайдов подряд помещается в одну звучащую ноту.
pub const STEPS: usize = 8;
/// Маленькая щель между нотами слайду не мешает.
const GAP: u32 = STEP;

/// Один поворот: когда начинается, сколько длится и на какой клавише кончается.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Turn {
    pub t: u32,
    pub dur: u32,
    pub to: u8,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Role {
    /// Обычная нота.
    #[default]
    Plain,
    /// Звучит и по пути меняет высоту. `end`: где замолчит с учётом всех слайдов.
    Host { turns: [Turn; STEPS], n: usize, end: u32 },
    /// Сама не звучит: в неё съезжает нота `host`, перед этим она была на клавише `from`.
    Rider { host: usize, from: u8 },
}

/// Роли всех нот одной дорожки в одном паттерне, по порядку.
pub type Slides = HashMap<(u32, u32), Vec<Role>>;

/// Кому из звучащих нот ехать в какой слайд. Обе строки по возрастанию, поэтому голоса аккорда
/// не перекрещиваются, а общий путь выходит самым коротким.
fn pair(riders: &[u8], hosts: &[u8]) -> Vec<Option<usize>> {
    const ALONE: u32 = 1000;
    let far = |i: usize, j: usize| riders[i].abs_diff(hosts[j]) as u32;
    let (m, n) = (riders.len(), hosts.len());
    let mut best = vec![vec![0u32; n + 1]; m + 1];
    for i in 1..=m {
        best[i][0] = i as u32 * ALONE;
        for j in 1..=n {
            best[i][j] = (best[i - 1][j - 1] + far(i - 1, j - 1)).min(best[i][j - 1]).min(best[i - 1][j] + ALONE);
        }
    }
    let mut out = vec![None; m];
    let (mut i, mut j) = (m, n);
    while i > 0 && j > 0 {
        if best[i][j] == best[i - 1][j - 1] + far(i - 1, j - 1) {
            (i, j) = (i - 1, j - 1);
            out[i] = Some(j);
        } else if best[i][j] == best[i][j - 1] {
            j -= 1;
        } else {
            i -= 1;
        }
    }
    out
}

/// Роли нот. Пусто, если слайдов нет.
pub fn roles(notes: &[Note], ticks: u32) -> Vec<Role> {
    if notes.iter().all(|n| n.slide == 0) {
        return vec![];
    }
    struct Live {
        id: usize,
        key: u8,
        end: u32,
        last: u32,
        turns: [Turn; STEPS],
        n: usize,
    }
    let mut out = vec![Role::Plain; notes.len()];
    let mut order: Vec<usize> = (0..notes.len()).filter(|i| !notes[*i].mute && notes[*i].t < ticks).collect();
    order.sort_by_key(|i| (notes[*i].t, notes[*i].slide > 0, notes[*i].key));
    let mut live: Vec<Live> = vec![];
    for group in order.chunk_by(|a, b| notes[*a].t == notes[*b].t) {
        let t = notes[group[0]].t;
        let plain = group.iter().take_while(|i| notes[**i].slide == 0).count();
        let riders = &group[plain..];
        let mut hosts: Vec<usize> = (0..live.len()).filter(|k| live[*k].last < t && live[*k].end + GAP >= t && live[*k].n < STEPS).collect();
        hosts.sort_by_key(|k| live[*k].key);
        let pairs = pair(&riders.iter().map(|i| notes[*i].key).collect::<Vec<_>>(), &hosts.iter().map(|k| live[*k].key).collect::<Vec<_>>());
        for (i, host) in group[..plain].iter().map(|i| (*i, None)).chain(riders.iter().copied().zip(pairs)) {
            let x = notes[i];
            let Some(a) = host.map(|k: usize| &mut live[hosts[k]]) else {
                // Обычная нота или слайд, которому съезжать не из чего: звучит сама.
                live.push(Live { id: i, key: x.key, end: x.t + x.len, last: x.t, turns: Default::default(), n: 0 });
                continue;
            };
            a.turns[a.n] = Turn { t: x.t, dur: if x.slide == 1 { x.len.min(QUICK) } else { x.len }, to: x.key };
            a.n += 1;
            out[i] = Role::Rider { host: a.id, from: a.key };
            (a.key, a.last, a.end) = (x.key, x.t, a.end.max(x.t + x.len));
        }
    }
    for a in live.iter().filter(|a| a.n > 0) {
        out[a.id] = Role::Host { turns: a.turns, n: a.n, end: a.end };
    }
    out
}

pub fn all(p: &Project) -> Slides {
    let mut out = Slides::new();
    for x in &p.parts {
        for (id, v) in &x.notes {
            let r = roles(v, x.ticks(p.bar()));
            if !r.is_empty() {
                out.insert((x.id, *id), r);
            }
        }
    }
    out
}
