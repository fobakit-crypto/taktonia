//! Группы микшера: несколько дорожек звучат через одну полосу с общей громкостью и эффектами.
use serde::{Deserialize, Serialize};

use crate::model::*;

/// Сколько групп помещается в микшере.
pub const GROUPS: usize = 8;
/// Положение фейдера, при котором громкость не меняется.
pub const FLAT: f32 = 0.894_427_2;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: u32,
    pub name: String,
    pub color: usize,
    pub vol: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub fx: Vec<Effect>,
}

impl Project {
    /// Номер группы, в которой стоит дорожка.
    pub fn group_at(&self, t: &Track) -> Option<usize> {
        if t.group == 0 { None } else { self.groups.iter().position(|g| g.id == t.group) }
    }

    pub fn any_solo(&self) -> bool {
        self.tracks.iter().any(|t| t.solo) || self.groups.iter().any(|g| g.solo)
    }

    /// Слышна ли дорожка с учётом Mute и Solo, своих и группы. `solo` это ответ `any_solo`.
    pub fn heard(&self, t: &Track, solo: bool) -> bool {
        let g = self.group_at(t).map(|g| &self.groups[g]);
        !t.mute && !g.is_some_and(|g| g.mute) && (!solo || t.solo || g.is_some_and(|g| g.solo))
    }

    /// Собирает дорожки в новую группу. Пока её не трогали, звук остаётся прежним.
    pub fn add_group(&mut self, name: &str, color: usize, tracks: &[usize]) -> Option<usize> {
        if self.groups.len() >= GROUPS || tracks.is_empty() {
            return None;
        }
        let id = self.new_id();
        self.groups.push(Group { id, name: name.into(), color, vol: FLAT, mute: false, solo: false, fx: vec![] });
        for i in tracks {
            if let Some(t) = self.tracks.get_mut(*i) {
                t.group = id;
            }
        }
        Some(self.groups.len() - 1)
    }

    /// Убирает группы, из которых ушли все дорожки. Возвращает, изменилось ли что-то.
    pub fn tidy_groups(&mut self) -> bool {
        let (empty, kept): (Vec<Group>, Vec<Group>) = std::mem::take(&mut self.groups).into_iter().partition(|g| !self.tracks.iter().any(|t| t.group == g.id));
        self.groups = kept;
        for g in &empty {
            let own = |u: u32| g.fx.iter().any(|f| f.uid == u);
            self.autos.retain(|a| !matches!(a.target, Target::GroupVol(i) if i == g.id) && !matches!(a.target, Target::Fx(u, _) | Target::Plug(u, _) if own(u)));
        }
        !empty.is_empty()
    }
}

/// Проверка для `--check`: группа не меняет звук, пока её не трогали, а потом делает ровно то, что обещает.
pub fn tests() -> Vec<(bool, String)> {
    use crate::engine::*;
    use crate::params::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32};
    const SR: f32 = 48000.0;
    let snap = |p: &Project| Snapshot::new(p.clone(), Arc::new(Bank::new()), Arc::default());
    let play = |p: &Project| render(snap(p), SR, &AtomicU32::new(0), &AtomicBool::new(false)).unwrap_or_default();
    let diff = |a: &[f32], b: &[f32], k: f32| {
        let at = |v: &[f32], i: usize| v.get(i).copied().unwrap_or(0.0);
        (0..a.len().max(b.len())).map(|i| (at(a, i) - at(b, i) * k).abs()).fold(0.0, f32::max)
    };
    let peak = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    // Два такта в темпе 120. Дальше файл обрезан там, где стало тихо, и сравнивать нечего.
    let body = |v: &[f32]| v[..SR as usize * 8].to_vec();
    let mut out = vec![];

    // Бас, бочка и хэт, у каждой своя посылка на шину. Тихо, чтобы лимитер не вмешивался.
    let song = || {
        let mut p = Project { bpm: 120.0, master_vol: 0.4, ..Default::default() };
        p.ready();
        let x = p.add_part("p", 1);
        p.parts[x].clips.push(Clip { bar: 0, len: 2, off: 0 });
        for (k, kind) in [0.0, 3.0, -1.0].into_iter().enumerate() {
            let mut inst = Instrument::new(if kind < 0.0 { InstKind::Sub } else { InstKind::Drum });
            if kind >= 0.0 {
                (inst.p[0], inst.p[5]) = (kind, 2.0);
            }
            let i = p.add_track("t", inst);
            p.tracks[i].vol = 0.5;
            p.tracks[i].ch[ch::SEND] = 0.5;
            let id = p.tracks[i].id;
            let v = (0..4).map(|n| Note { t: n * PPQ + k as u32 * STEP, len: STEP * 2, key: 40, vel: 0.8, ..Note::default() }).collect();
            p.parts[x].notes.insert(id, v);
        }
        p
    };
    let plain = song();
    let base = play(&plain);
    let mut p = plain.clone();
    let g = p.add_group("g", 1, &[0, 1]).unwrap_or(9);
    let d = diff(&play(&p), &base, 1.0);
    out.push((g == 0 && peak(&base) > 0.05 && d < 1e-5, format!("Группа без эффектов не меняет звук: разница {d:.7}")));

    // Фейдер группы ведёт и сухой звук, и её долю на шинах.
    let mut all = plain.clone();
    all.add_group("g", 1, &[0, 1, 2]);
    all.groups[0].vol = FLAT * 0.5f32.sqrt();
    let d = diff(&body(&play(&all)), &body(&base), 0.5);
    out.push((d < 1e-4, format!("Группа вдвое тише вместе с реверберацией: разница {d:.6}")));

    // Эффект на группе из одной дорожки звучит так же, как на самой дорожке.
    let mut own = plain.clone();
    own.tracks[2].vol = FLAT;
    own.tracks[2].ch[ch::SEND] = 0.0;
    own.master_vol = 0.2;
    let mut via = own.clone();
    let f = own.make_fx(FxKind::Echo);
    own.tracks[2].fx.push(f.clone());
    via.add_group("g", 1, &[2]);
    via.groups[0].fx.push(f);
    let d = diff(&play(&own), &play(&via), 1.0);
    out.push((d < 1e-4, format!("Эхо на группе как на дорожке: разница {d:.6}")));

    // Mute и Solo.
    let mut only = plain.clone();
    only.tracks.truncate(2);
    let two = play(&only);
    let mut q = plain.clone();
    q.add_group("g", 1, &[2]);
    q.groups[0].mute = true;
    let d = diff(&play(&q), &two, 1.0);
    out.push((d < 1e-5, format!("Заглушённая группа молчит вместе с посылами: {d:.7}")));
    let mut q = plain.clone();
    q.add_group("g", 1, &[0, 1]);
    q.groups[0].solo = true;
    let d = diff(&play(&q), &two, 1.0);
    out.push((d < 1e-5, format!("Solo группы оставляет только её дорожки: {d:.7}")));
    q.tracks[0].mute = true;
    out.push((!q.heard(&q.tracks[0], true) && q.heard(&q.tracks[1], true) && !q.heard(&q.tracks[2], true), "Mute дорожки сильнее Solo группы".into()));

    // Живой звук и экспорт совпадают.
    let mut live = via.clone();
    live.autos.push(AutoLane { target: Target::GroupVol(live.groups[0].id), on: true, pts: vec![(0, 0.9), (BAR * 2, 0.3)] });
    let file = play(&live);
    let mut e = Engine::new(SR, snap(&live));
    e.loop_song = false;
    e.cmd(Cmd::Play(Mode::Song, 0.0));
    let mut v = vec![0.0; SR as usize * 9];
    v.chunks_mut(1024).for_each(|c| e.process(c, None));
    let n = SR as usize * 8 - BLK * 2;
    let d = diff(&v[BLK * 2..BLK * 2 + n], &file[..n], 1.0);
    let end = (3.6 * SR) as usize * 2;
    out.push((d < 1e-4 && diff(&file, &play(&via), 1.0) > 1e-3, format!("Группа с автоматизацией: живой звук и файл расходятся на {d:.6}, к концу {:.3}", peak(&file[end..n]))));

    // Файл проекта и порядок в списке групп.
    let text = serde_json::to_string(&live).unwrap_or_default();
    let mut back: Project = serde_json::from_str(&text).unwrap_or_default();
    back.sanitize();
    let old = serde_json::to_string(&plain).unwrap_or_default();
    out.push((back == live && !old.contains("group"), "Группы сохраняются, а в проекте без них нет лишних строк".into()));
    back.tracks[2].group = 0;
    out.push((back.tidy_groups() && back.groups.is_empty() && back.autos.is_empty() && !back.tidy_groups(), "Пустая группа исчезает вместе со своей автоматизацией".into()));
    back.tracks[0].group = 777;
    back.sanitize();
    out.push((back.tracks[0].group == 0, "Дорожка из несуществующей группы становится обычной".into()));
    out
}