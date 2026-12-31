//! Модель проекта: треки, части, ноты, аранжировка. Только данные, без звука и интерфейса.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::chords::Chord;
use crate::ring::Zone;
use crate::takes::Take;
use crate::groups::{FLAT, GROUPS, Group};
use crate::lang::tr;
use crate::params::{CHANNEL, FxKind, InstKind};
use crate::plug::Vst;
use crate::tape::Cut;
use crate::tempo::Clock;

/// Тиков в одной четверти.
pub const PPQ: u32 = 96;
/// Один шаг (1/16).
pub const STEP: u32 = PPQ / 4;
/// На сколько полутонов можно увести высоту одной ноты.
pub const BEND: f32 = 12.0;
/// Один такт 4/4.
pub const BAR: u32 = PPQ * 4;
/// Размер такта.
pub struct Meter {
    pub name: &'static str,
    /// Сколько счётов в такте.
    pub count: u32,
    /// Длина одного счёта в тиках.
    pub unit: u32,
    /// Сколько счётов в одной волне: в 6/8 их две по три.
    pub group: u32,
}

pub const METERS: [Meter; 3] = [
    Meter { name: "4/4", count: 4, unit: PPQ, group: 1 },
    Meter { name: "3/4", count: 3, unit: PPQ, group: 1 },
    Meter { name: "6/8", count: 6, unit: PPQ / 2, group: 3 },
];

impl Meter {
    /// Длина такта в тиках.
    pub const fn bar(&self) -> u32 {
        self.count * self.unit
    }

    /// Длина доли, на которую качает ногу слушатель.
    pub const fn beat(&self) -> u32 {
        self.unit * self.group
    }
}

/// Самый длинный паттерн, в тактах.
pub const MAX_BARS: u32 = 64;

fn zero(v: &f32) -> bool {
    *v == 0.0
}

fn none(v: &u8) -> bool {
    *v == 0
}

fn nil(v: &u32) -> bool {
    *v == 0
}

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Note {
    pub t: u32,
    pub len: u32,
    pub key: u8,
    pub vel: f32,
    /// Панорама одной ноты, -1..1.
    #[serde(default, skip_serializing_if = "zero")]
    pub pan: f32,
    /// Сдвиг высоты одной ноты в полутонах.
    #[serde(default, skip_serializing_if = "zero")]
    pub bend: f32,
    /// Нота видна, но молчит.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mute: bool,
    /// Слайд: 0 нет, 1 быстрый, 2 на всю длину ноты.
    #[serde(default, skip_serializing_if = "none")]
    pub slide: u8,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Instrument {
    pub kind: InstKind,
    pub p: Vec<f32>,
    /// Путь к звуковому файлу для сэмплера, имя в банке для живого инструмента.
    #[serde(default)]
    pub sample: String,
    /// Плагин, если звучит он.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vst: Option<Box<Vst>>,
}

impl Instrument {
    pub fn new(kind: InstKind) -> Self {
        Self { kind, p: kind.defs().iter().map(|d| d.def).collect(), sample: String::new(), vst: None }
    }

    pub fn plugin(v: Vst) -> Self {
        Self { vst: Some(Box::new(v)), ..Self::new(InstKind::Plugin) }
    }

    /// Какие записи нужны инструменту.
    pub fn patch(&self) -> Option<String> {
        match self.kind {
            InstKind::Real => Some(self.sample.clone()).filter(|s| !s.is_empty()),
            InstKind::Drum if self.p[5] < 1.5 => {
                let n = self.p[0].round();
                let first = if self.p[5] < 0.5 { "studio" } else { "pop" };
                [first, "studio", "perc"].iter().map(|k| format!("{k}.{n}")).find(|id| crate::library::has(id))
            }
            _ => None,
        }
    }

    /// Нота, на которой инструмент показывает себя.
    pub fn home_key(&self) -> u8 {
        match self.kind {
            InstKind::Sub => 36,
            InstKind::Real => crate::catalog::by_id(&self.sample).map_or(60, |s| s.home),
            _ => 60,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub uid: u32,
    pub kind: FxKind,
    pub on: bool,
    pub p: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vst: Option<Box<Vst>>,
}

impl Effect {
    /// Как называется эффект: имя плагина или английское название, которое ещё надо перевести.
    pub fn title(&self) -> &str {
        self.vst.as_ref().map_or(self.kind.title(), |v| &v.name)
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: u32,
    pub name: String,
    pub color: usize,
    pub inst: Instrument,
    pub vol: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub fx: Vec<Effect>,
    /// Настройки канала по таблице `CHANNEL`.
    #[serde(default)]
    pub ch: Vec<f32>,
    /// Дорожка, под удары которой эта становится тише. 0 означает никакая.
    #[serde(default)]
    pub duck: u32,
    /// Куски записи, которые лежат прямо в треке.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<Cut>,
    /// Группа микшера, через которую идёт звук. 0 означает прямо в общий микс.
    #[serde(default, skip_serializing_if = "nil")]
    pub group: u32,
    /// Дорожка заморожена: в треке звучит заранее посчитанный звук.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub frozen: bool,
    /// Дубли голоса. Всё, что звучит, собрано из них в `cuts`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<Take>,
    /// Ноты подстраиваются под дорожку аккордов.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
}

/// Сколько шин-посылов есть в микшере.
pub const BUSES: usize = 2;

/// Шина: на неё дорожки отправляют часть звука, чтобы делить один эффект на всех.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Bus {
    pub name: String,
    pub vol: f32,
    pub mute: bool,
    pub fx: Vec<Effect>,
}

/// Блок части на дорожке трека. Если он длиннее части, она повторяется.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Clip {
    pub bar: u32,
    pub len: u32,
    /// С какого такта паттерна начинать. Не ноль у правой половины разрезанного блока.
    #[serde(default)]
    pub off: u32,
}

/// «Часть»: кусочек музыки (бит, куплет, припев) со своими нотами для каждого инструмента.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: u32,
    pub name: String,
    pub color: usize,
    pub bars: u32,
    pub mute: bool,
    pub notes: BTreeMap<u32, Vec<Note>>,
    pub clips: Vec<Clip>,
}

impl Part {
    /// Длина паттерна, если такт длится `bar` тиков.
    pub fn ticks(&self, bar: u32) -> u32 {
        self.bars.max(1) * bar
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Target {
    TrackVol(u32),
    TrackPan(u32),
    /// Трек, номер ручки инструмента.
    Inst(u32, usize),
    /// Эффект по uid, номер ручки.
    Fx(u32, usize),
    MasterVol,
    /// Трек, номер настройки канала.
    Chan(u32, usize),
    /// Темп всего трека.
    Tempo,
    /// Дорожка или эффект с плагином, номер ручки у самого плагина.
    Plug(u32, u32),
    GroupVol(u32),
}

/// Линия автоматизации: ручка сама крутится по ходу трека.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoLane {
    pub target: Target,
    pub on: bool,
    /// (тик, значение 0..1), отсортировано по времени.
    pub pts: Vec<(u32, f32)>,
}

impl AutoLane {
    pub fn at(&self, tick: f64) -> Option<f32> {
        let first = self.pts.first()?;
        if tick <= first.0 as f64 {
            return Some(first.1);
        }
        for w in self.pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if tick < b.0 as f64 {
                let k = (tick - a.0 as f64) / (b.0 - a.0).max(1) as f64;
                return Some(a.1 + (b.1 - a.1) * k as f32);
            }
        }
        self.pts.last().map(|p| p.1)
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub bpm: f32,
    /// Номер размера в `METERS`.
    #[serde(default, skip_serializing_if = "none")]
    pub meter: u8,
    pub swing: f32,
    /// Тоника 0..11 (0 = До).
    pub root: u8,
    pub scale: usize,
    pub tracks: Vec<Track>,
    pub parts: Vec<Part>,
    pub autos: Vec<AutoLane>,
    pub master_vol: f32,
    pub master_fx: Vec<Effect>,
    #[serde(default)]
    pub buses: Vec<Bus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// Гармония трека по порядку.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chords: Vec<Chord>,
    /// Кусок, который играет по кругу.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<Zone>,
    pub next_id: u32,
}

pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

pub const SCALES: [(&str, &[u8]); 9] = [
    ("minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("major", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor pentatonic", &[0, 3, 5, 7, 10]),
    ("major pentatonic", &[0, 2, 4, 7, 9]),
    ("harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("blues", &[0, 3, 5, 6, 7, 10]),
    ("chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

pub fn key_name(key: u8) -> String {
    format!("{}{}", tr(NOTE_NAMES[key as usize % 12]), key as i32 / 12 - 1)
}
impl Default for Project {
    fn default() -> Self {
        Self {
            name: "Untitled".into(),
            bpm: 120.0,
            meter: 0,
            swing: 0.0,
            root: 9,
            scale: 0,
            tracks: vec![],
            parts: vec![],
            autos: vec![],
            master_vol: 0.8,
            master_fx: vec![],
            buses: vec![],
            groups: vec![],
            chords: vec![],
            zone: None,
            next_id: 1,
        }
    }
}

impl Project {
    pub fn meter(&self) -> &'static Meter {
        &METERS[(self.meter as usize).min(METERS.len() - 1)]
    }

    /// Длина такта в тиках.
    pub fn bar(&self) -> u32 {
        self.meter().bar()
    }

    pub fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    pub fn add_track(&mut self, name: &str, inst: Instrument) -> usize {
        let id = self.new_id();
        // Ударные одного цвета, у каждого мелодического инструмента свой.
        let tonal = self.tracks.iter().filter(|t| t.inst.kind != InstKind::Drum).count();
        let color = if inst.kind == InstKind::Drum { 0 } else { 1 + tonal % 9 };
        // В треке с аккордами новый инструмент сразу играет вместе со всеми.
        let follow = !self.chords.is_empty() && !matches!(inst.kind, InstKind::Drum | InstKind::Sampler);
        self.tracks.push(Track {
            id,
            name: name.into(),
            color,
            inst,
            vol: 0.75,
            pan: 0.0,
            mute: false,
            solo: false,
            fx: vec![],
            ch: CHANNEL.iter().map(|d| d.def).collect(),
            duck: 0,
            cuts: vec![],
            group: 0,
            frozen: false,
            takes: vec![],
            follow,
        });
        self.tracks.len() - 1
    }

    /// Заводит шины, если их ещё нет: на первой реверберация, на второй эхо.
    pub fn ready(&mut self) {
        while self.buses.len() < BUSES {
            let (name, kind) = [("Reverb bus", FxKind::Reverb), ("Delay bus", FxKind::Echo)][self.buses.len()];
            let mut f = self.make_fx(kind);
            // На шине нужен только сам эффект, сухой звук идёт мимо неё.
            f.p[4] = 1.0;
            self.buses.push(Bus { name: name.into(), vol: 0.8, mute: false, fx: vec![f] });
        }
        self.buses.truncate(BUSES);
    }

    pub fn make_fx(&mut self, kind: FxKind) -> Effect {
        Effect { uid: self.new_id(), kind, on: true, p: kind.defs().iter().map(|d| d.def).collect(), vst: None }
    }

    /// Все плагины проекта: номер дорожки или эффекта и сам плагин.
    pub fn plugs(&self) -> impl Iterator<Item = (u32, &Vst)> {
        let fx = self.tracks.iter().flat_map(|t| &t.fx).chain(self.shared_fx());
        let own = self.tracks.iter().filter_map(|t| Some((t.id, t.inst.vst.as_deref()?)));
        own.chain(fx.filter_map(|f| Some((f.uid, f.vst.as_deref()?))))
    }

    /// Эффекты групп, шин и мастера.
    pub fn shared_fx(&self) -> impl Iterator<Item = &Effect> {
        self.groups.iter().flat_map(|g| &g.fx).chain(self.buses.iter().flat_map(|b| &b.fx)).chain(&self.master_fx)
    }

    pub fn plug_mut(&mut self, id: u32) -> Option<&mut Vst> {
        let mut found = None;
        for t in &mut self.tracks {
            if t.id == id {
                found = found.or(t.inst.vst.as_deref_mut());
            }
            for f in t.fx.iter_mut().filter(|f| f.uid == id) {
                found = found.or(f.vst.as_deref_mut());
            }
        }
        let groups = self.groups.iter_mut().flat_map(|g| &mut g.fx);
        let rest = groups.chain(self.buses.iter_mut().flat_map(|b| &mut b.fx)).chain(&mut self.master_fx).filter(|f| f.uid == id);
        found.or(rest.filter_map(|f| f.vst.as_deref_mut()).next())
    }

    pub fn add_part(&mut self, name: &str, bars: u32) -> usize {
        let id = self.new_id();
        let color = [9, 1, 3, 2, 4, 5, 6, 7, 8][self.parts.len() % 9];
        self.parts.push(Part {
            id,
            name: name.into(),
            color,
            bars,
            mute: false,
            notes: BTreeMap::new(),
            clips: vec![],
        });
        self.parts.len() - 1
    }

    pub fn remove_track(&mut self, idx: usize) {
        let t = self.tracks.remove(idx);
        for p in &mut self.parts {
            p.notes.remove(&t.id);
        }
        for x in self.tracks.iter_mut().filter(|x| x.duck == t.id) {
            x.duck = 0;
        }
        self.autos.retain(|a| match a.target {
            Target::TrackVol(i) | Target::TrackPan(i) | Target::Inst(i, _) | Target::Chan(i, _) => i != t.id,
            Target::Fx(u, _) => !t.fx.iter().any(|f| f.uid == u),
            Target::Plug(u, _) => u != t.id && !t.fx.iter().any(|f| f.uid == u),
            Target::MasterVol | Target::Tempo | Target::GroupVol(_) => true,
        });
    }

    pub fn song_bars(&self) -> u32 {
        let blocks = self.parts.iter().flat_map(|p| p.clips.iter()).map(|c| c.bar + c.len).max().unwrap_or(0);
        let taped = || self.tracks.iter().filter(|t| t.inst.kind == InstKind::Sampler).flat_map(|t| &t.cuts);
        if taped().next().is_none() {
            return blocks;
        }
        // Звук может кончиться посреди такта, такт всё равно доигрывает до конца.
        let c = Clock::new(self);
        let end = taped().map(|x| x.end(&c)).fold(0.0, f64::max);
        blocks.max(((end - 1.0) / self.bar() as f64).ceil().max(0.0) as u32)
    }

    /// Нет ни одной ноты и ни одного звука.
    pub fn silent(&self) -> bool {
        self.parts.iter().all(|x| x.notes.values().all(Vec::is_empty)) && self.tracks.iter().all(|t| t.cuts.is_empty())
    }

    pub fn in_scale(&self, key: u8) -> bool {
        let d = (key as i32 - self.root as i32).rem_euclid(12) as u8;
        SCALES[self.scale.min(SCALES.len() - 1)].1.contains(&d)
    }

    /// Ближайшая нота лада (сначала ищет вниз).
    pub fn snap_key(&self, key: u8) -> u8 {
        for d in 0..6u8 {
            if key >= d && self.in_scale(key - d) {
                return key - d;
            }
            if key + d < 128 && self.in_scale(key + d) {
                return key + d;
            }
        }
        key
    }

    /// Сколько ступеней лада от одной клавиши до другой.
    pub fn steps_between(&self, a: u8, b: u8) -> i32 {
        let (a, b) = (self.snap_key(a), self.snap_key(b));
        let n = (a.min(b)..a.max(b)).filter(|k| self.in_scale(*k)).count() as i32;
        if b < a { -n } else { n }
    }

    /// Нота через `n` ступеней лада от `key`.
    pub fn scale_step(&self, key: u8, n: i32) -> u8 {
        let mut k = self.snap_key(key) as i32;
        let dir = n.signum();
        let mut left = n.abs();
        while left > 0 {
            k += dir;
            if !(0..128).contains(&k) {
                return key;
            }
            if self.in_scale(k as u8) {
                left -= 1;
            }
        }
        k as u8
    }

    /// Чинит данные после загрузки: старые или повреждённые файлы не должны ронять программу.
    pub fn sanitize(&mut self) {
        let fix = |p: &mut Vec<f32>, defs: &[crate::params::PDef]| {
            p.resize(defs.len(), f32::NAN);
            for (v, d) in p.iter_mut().zip(defs) {
                *v = if v.is_finite() { v.clamp(d.min, d.max) } else { d.def };
            }
        };
        let unit = |v: f32, def: f32| if v.is_finite() { v.clamp(0.0, 1.25) } else { def };
        self.bpm = if self.bpm.is_finite() { self.bpm.clamp(40.0, 240.0) } else { 120.0 };
        self.meter = self.meter.min(METERS.len() as u8 - 1);
        self.tracks.iter_mut().for_each(|t| t.cuts.retain_mut(Cut::sanitize));
        self.swing = unit(self.swing, 0.0).min(1.0);
        self.master_vol = unit(self.master_vol, 0.8);
        self.root %= 12;
        self.scale = self.scale.min(SCALES.len() - 1);
        let mut top = self.next_id;
        let ids: Vec<u32> = self.tracks.iter().map(|t| t.id).collect();
        self.fix_chords();
        self.fix_zone();
        self.tracks.iter_mut().for_each(|t| t.takes.retain_mut(Take::sanitize));
        self.groups.truncate(GROUPS);
        for g in &mut self.groups {
            g.vol = unit(g.vol, FLAT);
            top = top.max(g.id);
        }
        let groups: Vec<u32> = self.groups.iter().map(|g| g.id).collect();
        for t in &mut self.tracks {
            fix(&mut t.ch, &CHANNEL);
            if !groups.contains(&t.group) {
                t.group = 0;
            }
            if t.duck == t.id || !ids.contains(&t.duck) {
                t.duck = 0;
            }
            if t.inst.kind == InstKind::Drum && t.inst.p.len() == 5 {
                // Проект из прошлой версии: барабаны были синтезированные, пусть так и звучат.
                t.inst.p.push(2.0);
            }
            fix(&mut t.inst.p, t.inst.kind.defs());
            t.vol = unit(t.vol, 0.75);
            t.pan = if t.pan.is_finite() { t.pan.clamp(-1.0, 1.0) } else { 0.0 };
            top = top.max(t.id);
            for f in &mut t.fx {
                fix(&mut f.p, f.kind.defs());
                top = top.max(f.uid);
            }
        }
        for b in &mut self.buses {
            b.vol = unit(b.vol, 0.8);
        }
        for f in self.master_fx.iter_mut().chain(self.buses.iter_mut().flat_map(|b| &mut b.fx)).chain(self.groups.iter_mut().flat_map(|g| &mut g.fx)) {
            fix(&mut f.p, f.kind.defs());
            top = top.max(f.uid);
        }
        for p in &mut self.parts {
            p.bars = p.bars.clamp(1, MAX_BARS);
            p.notes.retain(|_, v| !v.is_empty());
            top = top.max(p.id);
            for n in p.notes.values_mut().flatten() {
                n.key = n.key.min(127);
                n.slide = n.slide.min(2);
                n.len = n.len.clamp(1, MAX_BARS * BAR);
                n.t = n.t.min(MAX_BARS * BAR);
                n.vel = if n.vel.is_finite() { n.vel.clamp(0.05, 1.0) } else { 0.8 };
                n.pan = if n.pan.is_finite() { n.pan.clamp(-1.0, 1.0) } else { 0.0 };
                n.bend = if n.bend.is_finite() { n.bend.clamp(-BEND, BEND) } else { 0.0 };
            }
            for c in &mut p.clips {
                c.bar = c.bar.min(2000);
                c.len = c.len.clamp(1, 1000);
                c.off %= p.bars;
            }
        }
        for a in &mut self.autos {
            a.pts.retain(|p| p.1.is_finite());
            for p in &mut a.pts {
                p.1 = p.1.clamp(0.0, 1.0);
            }
            a.pts.sort_by_key(|p| p.0);
        }
        self.next_id = top;
        self.ready();
    }
}
