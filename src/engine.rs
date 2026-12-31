//! Движок: играет проект. Одинаково работает и вживую, и при экспорте в файл.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use crate::dsp::*;
use crate::fx::{Ctx, FxRt};
use crate::groups::GROUPS;
use crate::ice::{Drip, Ice};
use crate::library::{self, Patch, Patches};
use crate::model::*;
use crate::params::{ARP_TICKS, CHANNEL, FxKind, InstKind, ch};
use crate::plug::{Beat, Rack, Tap};
use crate::slide::{self, Role, Slides};
use crate::tape::{Look, Now, Tape};
use crate::tempo::Clock;
use crate::voice::{Glide, Sample, Start, Voice};

/// Размер блока обработки.
pub const BLK: usize = 64;
const VOICES: usize = 32;
pub const MAX_METERS: usize = 64;
pub const SCOPE: usize = 2048;

pub type Bank = HashMap<String, Arc<Sample>>;

#[derive(Clone)]
pub struct Snapshot {
    pub project: Arc<Project>,
    pub bank: Arc<Bank>,
    /// Записи живых инструментов, по одной на дорожку.
    pub patches: Patches,
    /// Какая нота в какую съезжает. Считается заранее, чтобы звуковой поток не ждал.
    pub slides: Arc<Slides>,
    /// Темп трека с его линией и просто темп, на котором крутится отдельный паттерн.
    clocks: [Arc<Clock>; 2],
    /// Начала и концы кусков записи в тиках, по дорожкам.
    spans: Arc<Vec<Vec<(f64, f64)>>>,
    /// Длина трека в тактах. Когда дорожки считаются по одной, она остаётся общей.
    bars: u32,
    /// Работающие плагины этого проекта.
    pub plugs: Arc<Rack>,
    lags: Arc<Lags>,
    /// Готовый звук замороженных дорожек.
    ice: Arc<Vec<Option<Arc<Ice>>>>,
}

/// На сколько отсчётов плагины задерживают звук. Быстрые дорожки ждут самую медленную.
#[derive(Clone, Default)]
struct Lags {
    tracks: Vec<u32>,
    groups: Vec<u32>,
    buses: Vec<u32>,
    track: u32,
    group: u32,
    bus: u32,
    total: u32,
}

impl Lags {
    fn new(p: &Project, rack: &Rack) -> Self {
        let fx = |v: &[Effect]| v.iter().filter(|f| f.on && f.kind == FxKind::Plugin).filter_map(|f| rack.get(&f.uid)).map(|x| x.late()).sum::<u32>();
        let inst = |t: &Track| rack.get(&t.id).filter(|_| t.inst.kind == InstKind::Plugin).map_or(0, |x| x.late());
        let tracks: Vec<u32> = p.tracks.iter().map(|t| inst(t) + fx(&t.fx)).collect();
        let groups: Vec<u32> = p.groups.iter().map(|g| fx(&g.fx)).collect();
        let buses: Vec<u32> = p.buses.iter().map(|b| fx(&b.fx)).collect();
        let most = |v: &[u32]| v.iter().copied().max().unwrap_or(0);
        let (track, group, bus) = (most(&tracks), most(&groups), most(&buses));
        Self { total: track + group + bus + fx(&p.master_fx), tracks, groups, buses, track, group, bus }
    }
}

/// Линия задержки, которая выравнивает дорожки.
#[derive(Default)]
struct Lag {
    l: Vec<f32>,
    r: Vec<f32>,
    w: usize,
    left: usize,
}

impl Lag {
    fn fit(&mut self, by: u32) {
        if self.l.len() != by as usize {
            *self = Self { l: vec![0.0; by as usize], r: vec![0.0; by as usize], w: 0, left: 0 };
        }
    }

    /// Возвращает, есть ли на выходе звук.
    fn go(&mut self, l: &mut [f32], r: &mut [f32], busy: bool) -> bool {
        let by = self.l.len();
        if by == 0 {
            return busy;
        }
        if busy {
            self.left = by + l.len();
        } else if self.left == 0 {
            return false;
        }
        self.left = self.left.saturating_sub(l.len());
        for (x, y) in l.iter_mut().zip(r) {
            std::mem::swap(x, &mut self.l[self.w]);
            std::mem::swap(y, &mut self.r[self.w]);
            self.w = (self.w + 1) % by;
        }
        true
    }
}

impl Snapshot {
    pub fn new(p: Project, bank: Arc<Bank>, patches: Patches) -> Self {
        let p = crate::chords::resolve(p);
        let clocks = [Clock::new(&p), Clock::flat(p.bpm)].map(Arc::new);
        p.tracks.iter().filter(|t| !t.cuts.is_empty()).filter_map(|t| bank.get(&t.inst.sample)).for_each(|s| s.listen());
        let spans = p.tracks.iter().map(|t| t.cuts.iter().map(|x| (x.t as f64, x.end(&clocks[0]))).collect()).collect();
        Self { slides: Arc::new(slide::all(&p)), clocks, spans: Arc::new(spans), bars: p.song_bars(), project: Arc::new(p), bank, patches, plugs: Arc::default(), lags: Arc::default(), ice: Arc::default() }
    }

    /// Подключает готовый звук замороженных дорожек, по одной записи на дорожку.
    pub fn iced(self, ice: Vec<Option<Arc<Ice>>>) -> Self {
        Self { ice: Arc::new(ice), ..self }
    }

    /// Подключает плагины. Берёт только те, что стоят в этом проекте.
    pub fn with(mut self, rack: &Rack) -> Self {
        let own: Rack = self.project.plugs().filter_map(|(id, _)| Some((id, rack.get(&id)?.clone()))).collect();
        self.lags = Arc::new(Lags::new(&self.project, &own));
        self.plugs = Arc::new(own);
        self
    }

    /// Снимок куска большого проекта: длина и задержка остаются общими.
    fn part_of(self, whole: &Snapshot) -> Self {
        let s = self.with(&whole.plugs);
        let w = &whole.lags;
        Self { bars: whole.bars, lags: Arc::new(Lags { track: w.track, group: w.group, bus: w.bus, total: w.total, ..(*s.lags).clone() }), ..s }
    }

    /// Снимок для экспорта: ждёт, пока загрузятся все инструменты.
    pub fn whole(p: Project, bank: Arc<Bank>) -> Self {
        let patches = library::patches(&p, true);
        Self::new(p, bank, patches)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// Крутится одна часть (её id).
    Part(u32),
    Song,
}

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Play(Mode, f64),
    /// То же, но сначала столько-то щелчков отсчёта.
    Count(Mode, f64, u32),
    /// Одни щелчки через столько-то секунд: по ним меряют задержку микрофона.
    Taps(u32, f64),
    SetMode(Mode),
    Stop,
    Seek(f64),
    NoteOn(u32, u8, f32),
    NoteOff(u32, u8),
    Metronome(bool),
    LoopSong(bool),
}

/// Общая память движка и интерфейса. Звуковой поток никогда не ждёт интерфейс.
pub struct Shared {
    pub inbox: Mutex<Option<Snapshot>>,
    pos: AtomicU64,
    pub playing: AtomicBool,
    /// Сколько ударов отсчёта осталось, вместе с тем, что идёт сейчас.
    pub count: AtomicU32,
    /// Когда музыка после последнего старта дошла до ушей, в наносекундах по часам компьютера.
    pub start_ns: AtomicU64,
    pub meters: [AtomicU32; MAX_METERS],
    /// То же для правого канала: в Advanced уровни показаны в стерео.
    pub right: [AtomicU32; MAX_METERS],
    pub buses: [AtomicU32; BUSES],
    pub groups: [AtomicU32; GROUPS],
    pub voices: AtomicU32,
    pub master: [AtomicU32; 2],
    pub load: AtomicU32,
    pub scope: Vec<AtomicU32>,
    pub scope_w: AtomicU32,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            inbox: Mutex::new(None),
            pos: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            count: AtomicU32::new(0),
            start_ns: AtomicU64::new(0),
            meters: [const { AtomicU32::new(0) }; MAX_METERS],
            right: [const { AtomicU32::new(0) }; MAX_METERS],
            buses: [const { AtomicU32::new(0) }; BUSES],
            groups: [const { AtomicU32::new(0) }; GROUPS],
            voices: AtomicU32::new(0),
            master: [const { AtomicU32::new(0) }; 2],
            load: AtomicU32::new(0),
            scope: (0..SCOPE).map(|_| AtomicU32::new(0)).collect(),
            scope_w: AtomicU32::new(0),
        }
    }
    pub fn pos(&self) -> f64 {
        f64::from_bits(self.pos.load(Relaxed))
    }
    pub fn set_pos(&self, p: f64) {
        self.pos.store(p.to_bits(), Relaxed);
    }
    /// Забирает пик и обнуляет его.
    pub fn take(a: &AtomicU32) -> f32 {
        f32::from_bits(a.swap(0, Relaxed))
    }
    fn peak(a: &AtomicU32, v: f32) {
        if v > f32::from_bits(a.load(Relaxed)) {
            a.store(v.to_bits(), Relaxed);
        }
    }
}

struct TrackRt {
    id: u32,
    kind: InstKind,
    voices: Vec<Voice>,
    tape: Tape,
    fx: Vec<FxRt>,
    p: Vec<f32>,
    vol: f32,
    pan: f32,
    gl: f32,
    gr: f32,
    last: f32,
    patch: Option<Arc<Patch>>,
    turn: u32,
    /// Настройки канала, уже с автоматизацией.
    ch: Vec<f32>,
    sends: [f32; BUSES],
    /// Сколько секунд прошло с удара, под который дорожка приседает, и на сколько она сейчас открыта.
    duck_t: f32,
    duck_g: f32,
    /// Ноты, которые держит плагин, и что сказать ему в этом блоке.
    held: Vec<Held>,
    taps: Vec<Tap>,
    lag: Lag,
    /// Группа, в которую идёт звук.
    group: Option<usize>,
    /// Случайности каждой ноты. У дорожки они свои, поэтому живой звук и экспорт одинаковы.
    seed: u32,
    /// Готовый звук и то, что из него сейчас слышно.
    ice: Option<Arc<Ice>>,
    drip: Drip,
    /// Дорожка играет готовый звук, её ноты из трека пропускаются.
    cold: bool,
    /// Живой звук уступает место готовому: сколько его ещё осталось.
    melt: Option<f32>,
    /// Сколько отсчётов подряд живой части нечего играть.
    idle: u32,
    /// Старт с середины: длинные ноты и записи голоса должны уже звучать.
    chase: bool,
}

/// Группа дорожек: общие эффекты и громкость.
struct GroupRt {
    id: u32,
    fx: Vec<FxRt>,
    vol: f32,
    g: f32,
    lag: Lag,
}

/// Нота, которую держит плагин.
struct Held {
    /// Клавиша, которую нажали, и та, что ушла в плагин после настройки канала.
    from: u8,
    key: u8,
    id: i32,
    left: u64,
}

/// Одна нота на входе инструмента.
#[derive(Clone, Copy, Default)]
struct Hit {
    key: u8,
    vel: f32,
    pan: f32,
    bend: f32,
    delay: u32,
    gate: u64,
    /// С какой секунды звучать, если старт пришёлся на середину ноты.
    skip: f32,
    /// Слайды по пути и сколько их.
    glide: [Glide; slide::STEPS],
    glides: usize,
}

struct BusRt {
    fx: Vec<FxRt>,
    g: f32,
    lag: Lag,
}

impl TrackRt {
    fn new(id: u32, kind: InstKind) -> Self {
        Self {
            id,
            kind,
            voices: (0..VOICES).map(|_| Voice::default()).collect(),
            tape: Tape::default(),
            fx: Vec::with_capacity(16),
            p: Vec::with_capacity(32),
            vol: 0.0,
            pan: 0.0,
            gl: -1.0,
            gr: 0.0,
            last: 0.0,
            patch: None,
            turn: 0,
            ch: Vec::with_capacity(CHANNEL.len()),
            sends: [0.0; BUSES],
            duck_t: 1e6,
            duck_g: 1.0,
            held: Vec::with_capacity(HELD),
            taps: Vec::with_capacity(512),
            lag: Lag::default(),
            group: None,
            seed: id.wrapping_mul(7919),
            ice: None,
            drip: Drip::default(),
            cold: false,
            melt: None,
            idle: 0,
            chase: false,
        }
    }

    /// Живой звук отзвучал и больше не нужен.
    fn melted(&mut self) {
        self.voices.iter_mut().for_each(|v| v.on = false);
        self.tape = Tape::default();
        self.fx.iter_mut().for_each(FxRt::clear);
        (self.melt, self.idle) = (None, u32::MAX / 2);
    }

    /// Нажимает клавишу у плагина.
    fn press(&mut self, h: &Hit, tune: f32) {
        let want = h.key as f32 + tune;
        let key = want.round().clamp(0.0, 127.0);
        let at = h.delay.min(BLK as u32 - 1);
        while let Some(i) = self.held.iter().position(|x| x.key == key as u8) {
            self.lift(i, at);
        }
        let limit = Some(self.ch[ch::VOICES].round() as usize).filter(|n| *n > 0).unwrap_or(HELD).min(HELD);
        while self.held.len() >= limit {
            self.lift(0, at);
        }
        let id = (self.turn & 0x3FFF_FFFF) as i32;
        self.taps.push(Tap { at, on: true, key: key as u8, vel: h.vel, cents: (want - key).clamp(-1.0, 1.0) * 100.0, id });
        self.held.push(Held { from: h.key, key: key as u8, id, left: h.gate.saturating_add(h.delay as u64) });
    }

    /// Отпускает клавишу. Если нажатие ещё не дошло до плагина, просто забывает о нём.
    fn lift(&mut self, i: usize, at: u32) {
        let x = self.held.remove(i);
        match self.taps.iter().position(|t| t.on && t.id == x.id && t.at >= at) {
            Some(k) => {
                self.taps.remove(k);
            }
            None => self.taps.push(Tap { at, on: false, key: x.key, vel: 0.0, cents: 0.0, id: x.id }),
        }
    }

    fn lift_all(&mut self) {
        while !self.held.is_empty() {
            self.lift(0, 0);
        }
    }

    /// Отпускает ноты, которые кончаются в этом блоке, и расставляет всё по времени.
    fn count_down(&mut self, n: usize) {
        let mut i = 0;
        while i < self.held.len() {
            if self.held[i].left < n as u64 {
                self.lift(i, self.held[i].left as u32);
            } else {
                self.held[i].left -= n as u64;
                i += 1;
            }
        }
        self.taps.sort_unstable_by_key(|t| (t.at, t.on));
    }
}

/// За столько секунд готовый звук сменяет живой и обратно.
const SWAP: f32 = 0.02;
/// За сколько секунд готовый звук сменяется на стыке круга.
const TURN: f32 = 0.003;

/// Сколько нот плагин может держать сразу.
const HELD: usize = 128;

struct Limiter {
    dl: [f32; BLK],
    dr: [f32; BLK],
    w: usize,
    env: f32,
    g: f32,
}

/// Отсчёт перед записью.
struct Count {
    /// Сколько щелчков впереди, сколько отсчётов до ближайшего и между соседними.
    beats: u32,
    left: f64,
    per: f64,
    /// Сколько щелчков в такте и сколько в его группе: первый звучит сильнее.
    bar: u32,
    group: u32,
    then: Option<(Mode, f64)>,
}

pub struct Engine {
    count: Option<Count>,
    /// Старт был в этом куске звука: с какого отсчёта его слышно.
    began: Option<usize>,
    pub sr: f32,
    snap: Snapshot,
    rts: Vec<TrackRt>,
    master_fx: Vec<FxRt>,
    buses: Vec<BusRt>,
    groups: Vec<GroupRt>,
    pub playing: bool,
    pub mode: Mode,
    pub pos: f64,
    pub metronome: bool,
    pub loop_song: bool,
    /// Слушаться ли куска, выбранного на линейке. Экспорт его не замечает.
    rings: bool,
    /// Круг, по которому идёт игра: начало и конец в тиках.
    ring: Option<(f64, f64)>,
    /// Песня доиграла до конца (при выключенном повторе).
    pub ended: bool,
    lim: Limiter,
    mvol: f32,
    click: (f32, f32),
    /// Щелчок метронома, который ждёт задержанную музыку: сколько отсчётов и громкость.
    tick: Option<(i64, f32)>,
    /// Прямой звук ждёт шины, если плагин на них медленный.
    wait: Lag,
    /// Дорожки без группы и посылы ждут медленные плагины на группах.
    hold: Lag,
    hold_sends: [Lag; BUSES],
    /// Готовый звук дорожек, который осталось провести через общие эффекты (для экспорта).
    feed: Option<(Vec<f32>, usize)>,
    /// То же для посылов на шины, по `BUSES` стереопар на отсчёт.
    feed_sends: Vec<f32>,
    /// Отдавать сумму дорожек без общих эффектов и лимитера.
    raw: bool,
    /// Куда при этом складывать посылы на шины.
    tap: Option<Vec<f32>>,
}

fn sync_fx(rt: &mut Vec<FxRt>, fx: &[Effect], sr: f32) {
    let same = rt.len() == fx.len() && rt.iter().zip(fx).all(|(a, b)| a.uid == b.uid && a.kind == b.kind);
    if !same {
        let mut old = std::mem::take(rt);
        for f in fx {
            let found = old.iter().position(|o| o.uid == f.uid && o.kind == f.kind);
            rt.push(match found {
                Some(i) => old.swap_remove(i),
                None => FxRt::new(f.uid, f.kind, sr),
            });
        }
    }
    for (a, b) in rt.iter_mut().zip(fx) {
        a.p.clear();
        a.p.extend_from_slice(&b.p);
    }
}

/// На каком отсчёте блока начинается нота. Крошечная добавка снимает ошибку округления:
/// без неё та же нота в другом блоке начиналась бы на отсчёт раньше.
fn onset(clock: &Clock, a: f64, t: f64, sr: f32) -> u32 {
    (clock.frames(a, t, sr) + 1e-4) as u32
}

/// Номер тика ноты с учётом свинга: чётные шестнадцатые чуть опаздывают.
fn swung(t: u32, swing: f32) -> f64 {
    if swing > 0.0 && (t / STEP) % 2 == 1 { t as f64 + (swing * STEP as f32 * 0.5) as f64 } else { t as f64 }
}

impl Engine {
    pub fn new(sr: f32, snap: Snapshot) -> Self {
        let mut e = Self {
            count: None,
            began: None,
            sr,
            snap,
            rts: vec![],
            master_fx: vec![],
            buses: vec![],
            groups: vec![],
            playing: false,
            mode: Mode::Song,
            pos: 0.0,
            metronome: false,
            loop_song: true,
            rings: true,
            ring: None,
            ended: false,
            lim: Limiter { dl: [0.0; BLK], dr: [0.0; BLK], w: 0, env: 0.0, g: 1.0 },
            mvol: 0.0,
            click: (0.0, 0.0),
            tick: None,
            wait: Lag::default(),
            hold: Lag::default(),
            hold_sends: Default::default(),
            feed: None,
            feed_sends: vec![],
            raw: false,
            tap: None,
        };
        e.sync();
        e
    }

    pub fn load(&mut self, snap: Snapshot) {
        self.snap = snap;
        self.sync();
    }

    /// Приводит состояние движка в соответствие с проектом, не прерывая звучащие ноты.
    fn sync(&mut self) {
        let project = self.snap.project.clone();
        let same = self.rts.len() == project.tracks.len()
            && self.rts.iter().zip(&project.tracks).all(|(a, b)| a.id == b.id);
        if !same {
            let mut old = std::mem::take(&mut self.rts);
            for t in &project.tracks {
                let found = old.iter().position(|o| o.id == t.id);
                self.rts.push(match found {
                    Some(i) => old.swap_remove(i),
                    None => TrackRt::new(t.id, t.inst.kind),
                });
            }
        }
        let lags = self.snap.lags.clone();
        self.wait.fit(lags.bus);
        self.hold.fit(lags.group);
        self.hold_sends.iter_mut().for_each(|h| h.fit(lags.group));
        if self.groups.len() != project.groups.len() || self.groups.iter().zip(&project.groups).any(|(a, b)| a.id != b.id) {
            let mut old = std::mem::take(&mut self.groups);
            for g in &project.groups {
                self.groups.push(match old.iter().position(|o| o.id == g.id) {
                    Some(i) => old.swap_remove(i),
                    None => GroupRt { id: g.id, fx: Vec::with_capacity(8), vol: g.vol, g: -1.0, lag: Lag::default() },
                });
            }
        }
        for (i, (rt, g)) in self.groups.iter_mut().zip(&project.groups).enumerate() {
            rt.lag.fit(lags.group - lags.groups.get(i).copied().unwrap_or(0).min(lags.group));
            rt.vol = g.vol;
            sync_fx(&mut rt.fx, &g.fx, self.sr);
        }
        for (i, (rt, t)) in self.rts.iter_mut().zip(&project.tracks).enumerate() {
            rt.lag.fit(lags.track - lags.tracks.get(i).copied().unwrap_or(0).min(lags.track));
            let patch = self.snap.patches.get(i).cloned().flatten();
            if rt.patch.as_ref().map(Arc::as_ptr) != patch.as_ref().map(Arc::as_ptr) {
                rt.patch = patch;
                rt.voices.iter_mut().for_each(|v| v.on = false);
            }
            if rt.kind != t.inst.kind {
                rt.kind = t.inst.kind;
                rt.held.clear();
                rt.taps.clear();
                rt.voices.iter_mut().for_each(|v| v.on = false);
            }
            rt.p.clear();
            rt.p.extend_from_slice(&t.inst.p);
            rt.vol = t.vol;
            rt.pan = t.pan;
            rt.ice = self.snap.ice.get(i).cloned().flatten();
            rt.group = project.group_at(t);
            rt.ch.clear();
            rt.ch.extend(CHANNEL.iter().enumerate().map(|(k, d)| t.ch.get(k).copied().unwrap_or(d.def)));
            sync_fx(&mut rt.fx, &t.fx, self.sr);
        }
        self.buses.resize_with(project.buses.len().min(BUSES), || BusRt { fx: Vec::with_capacity(8), g: -1.0, lag: Lag::default() });
        for (i, (rt, b)) in self.buses.iter_mut().zip(&project.buses).enumerate() {
            rt.lag.fit(lags.bus - lags.buses.get(i).copied().unwrap_or(0).min(lags.bus));
            sync_fx(&mut rt.fx, &b.fx, self.sr);
        }
        sync_fx(&mut self.master_fx, &project.master_fx, self.sr);
    }

    pub fn cmd(&mut self, c: Cmd) {
        match c {
            Cmd::Count(m, at, beats) => {
                self.release_all();
                self.playing = false;
                (self.mode, self.pos) = (m, at.max(0.0));
                let meter = self.snap.project.meter();
                let per = self.clock().frames(at, at + meter.unit as f64, self.sr);
                self.count = Some(Count { beats, left: 0.0, per, bar: meter.count, group: meter.group, then: Some((m, at.max(0.0))) });
            }
            Cmd::Taps(beats, gap) => {
                self.playing = false;
                self.release_all();
                self.count = Some(Count { beats, left: 0.0, per: gap * self.sr as f64, bar: 1, group: 1, then: None });
                self.began = Some(0);
            }
            Cmd::Play(m, at) => {
                self.count = None;
                self.began = Some(0);
                self.release_all();
                self.mode = m;
                self.pos = at.max(0.0);
                self.ring = None;
                self.playing = true;
                self.ended = false;
                self.jump();
            }
            Cmd::SetMode(m) => {
                if self.mode != m {
                    self.mode = m;
                    self.ring = None;
                    self.release_all();
                }
            }
            Cmd::Stop => {
                self.count = None;
                self.playing = false;
                self.release_all();
            }
            Cmd::Seek(at) => {
                self.pos = at.max(0.0);
                self.ring = None;
                self.ended = false;
                self.release_all();
                self.jump();
            }
            Cmd::NoteOn(id, key, vel) => {
                if let Some(i) = self.rts.iter().position(|r| r.id == id) {
                    self.note_on(i, Hit { key, vel, gate: u64::MAX, ..Hit::default() });
                }
            }
            Cmd::NoteOff(id, key) => {
                if let Some(rt) = self.rts.iter_mut().find(|r| r.id == id) {
                    for v in rt.voices.iter_mut().filter(|v| v.on && v.key == key && v.gate > u64::MAX / 2) {
                        v.release();
                    }
                    while let Some(k) = rt.held.iter().position(|x| x.from == key && x.left > u64::MAX / 2) {
                        rt.lift(k, 0);
                    }
                }
            }
            Cmd::Metronome(b) => self.metronome = b,
            Cmd::LoopSong(b) => self.loop_song = b,
        }
    }

    fn release_all(&mut self) {
        for v in self.rts.iter_mut().flat_map(|r| r.voices.iter_mut()).filter(|v| v.on) {
            v.release();
            // Барабаны и сэмплы играют до конца сами, при остановке их надо погасить.
            v.choke();
        }
        self.rts.iter_mut().for_each(TrackRt::lift_all);
        let step = 1.0 / (SWAP * self.sr);
        self.rts.iter_mut().for_each(|r| r.drip.hush(step));
    }

    /// Место в треке сменилось: замороженные дорожки сразу играют готовый звук, остальные догоняют свои ноты.
    fn jump(&mut self) {
        let song = self.playing && self.mode == Mode::Song;
        for rt in &mut self.rts {
            (rt.cold, rt.melt, rt.idle, rt.chase) = (song && rt.ice.is_some(), None, 0, true);
        }
    }

    /// Дорожку заморозили или разморозили на ходу: один звук плавно сменяет другой.
    fn chill(&mut self) {
        let song = self.playing && self.mode == Mode::Song;
        for rt in &mut self.rts {
            let cold = song && rt.ice.is_some();
            if cold == rt.cold {
                continue;
            }
            rt.cold = cold;
            rt.melt = (song && cold).then_some(1.0);
            rt.chase |= song && !cold;
            if rt.melt.is_some() {
                rt.lift_all();
            }
        }
    }

    /// Закрытый хэт глушит открытый, как педаль у настоящей установки.
    fn pedal(&mut self, i: usize) {
        let p = &self.snap.project;
        if p.tracks.get(i).is_some_and(|t| t.hat(3.0) && p.heard(t, p.any_solo())) {
            for r in self.rts.iter_mut().filter(|r| r.kind == InstKind::Drum && r.p.first().is_some_and(|k| k.round() == 4.0)) {
                r.voices.iter_mut().filter(|v| v.on).for_each(Voice::choke);
            }
        }
    }

    fn note_on(&mut self, i: usize, h: Hit) {
        self.pedal(i);
        let key = h.key;
        let bank = &self.snap.bank;
        let Some(track) = self.snap.project.tracks.get(i) else { return };

        let rt = &mut self.rts[i];
        rt.turn = rt.turn.wrapping_add(1);
        rt.seed = rt.seed.wrapping_add(1);
        if rt.kind == InstKind::Plugin {
            let tune = rt.ch[ch::TUNE].round() + rt.ch[ch::CENTS] / 100.0 + h.bend;
            return rt.press(&h, tune);
        }
        let sample = bank.get(&track.inst.sample).map(|s| s.as_ref());
        let mut from = None;
        match rt.kind {
            InstKind::Sub => {
                // Бас одноголосный: новая нота подхватывает высоту старой.
                if let Some(v) = rt.voices.iter().filter(|v| v.on && !v.released).max_by_key(|v| u32::MAX - v.age) {
                    from = Some(v.freq());
                }
                rt.voices.iter_mut().filter(|v| v.on).for_each(Voice::choke);
            }
            InstKind::Drum => rt.voices.iter_mut().filter(|v| v.on && v.key == key).for_each(Voice::choke),
            _ => {
                for v in rt.voices.iter_mut().filter(|v| v.on && v.now_key() == key && !v.released) {
                    if v.once { v.choke() } else { v.release() }
                }
            }
        }
        let limit = rt.ch[ch::VOICES].round() as usize;
        if limit > 0 && rt.kind != InstKind::Drum {
            while rt.voices.iter().filter(|v| v.on && !v.released).count() >= limit {
                let Some(v) = rt.voices.iter_mut().filter(|v| v.on && !v.released).max_by_key(|v| v.age) else { break };
                v.release();
                v.choke();
            }
        }
        let slot = rt.voices.iter().position(|v| !v.on).unwrap_or_else(|| {
            let score = |v: &Voice| (v.released as u64) << 40 | v.age as u64;
            (0..VOICES).max_by_key(|&k| score(&rt.voices[k])).unwrap_or(0)
        });
        rt.voices[slot].start(Start {
            kind: rt.kind,
            p: &rt.p,
            key,
            vel: h.vel,
            tune: rt.ch[ch::TUNE].round() + rt.ch[ch::CENTS] / 100.0 + h.bend,
            pan: h.pan,
            delay: h.delay,
            gate: h.gate,
            from,
            skip: h.skip,
            glide: &h.glide[..h.glides],
            sr: self.sr,
            sample,
            patch: rt.patch.as_deref(),
            turn: rt.turn,
            seed: rt.seed,
        });
        rt.last = rt.voices[slot].freq();
    }

    fn clock(&self) -> Arc<Clock> {
        self.snap.clocks[(self.mode != Mode::Song) as usize].clone()
    }

    /// Длина того, что сейчас играет, в тиках.
    fn length(&self) -> f64 {
        let p = &self.snap.project;
        match self.mode {
            Mode::Part(id) => p.parts.iter().find(|x| x.id == id).map_or(p.bar(), |x| x.ticks(p.bar())) as f64,
            Mode::Song => (self.snap.bars.max(1) * p.bar()) as f64,
        }
    }

    /// Кусок, который играет по кругу, если игра до него дошла или стоит раньше.
    fn zone(&self) -> Option<(f64, f64)> {
        let z = self.snap.project.zone.filter(|z| z.on && self.rings && self.mode == Mode::Song)?;
        (self.pos < z.end as f64 - 1e-6).then_some((z.t as f64, z.end as f64))
    }

    /// Кусок доиграл до конца: возвращаемся к его началу.
    fn turn(&mut self) {
        let Some((_, to)) = self.ring.take() else { return };
        let Some(z) = self.snap.project.zone.filter(|z| z.on) else { return };
        if self.pos < to.max(z.end as f64) - 1e-6 {
            return;
        }
        self.pos = z.t as f64;
        let step = 1.0 / (TURN * self.sr);
        for rt in &mut self.rts {
            rt.drip.turn(step);
            // Ноты, начатые до куска, должны звучать и на новом круге.
            (rt.idle, rt.chase) = (0, true);
        }
    }

    /// Запускает ноты, начало которых попадает в отрезок [a, b).
    fn schedule(&mut self, a: f64, b: f64, clock: &Clock) {
        // За край круга ноты не тянутся.
        let edge = self.ring.map_or(f64::INFINITY, |r| r.1);
        let project = self.snap.project.clone();
        let bar = project.bar();
        for part in &project.parts {
            match self.mode {
                Mode::Part(id) if id == part.id => self.schedule_part(part, 0.0, a, b, clock, true, (0.0, part.ticks(bar) as f64)),
                Mode::Song if !part.mute => {
                    for c in &part.clips {
                        let cs = (c.bar * bar) as f64;
                        let ce = (((c.bar + c.len) * bar) as f64).min(edge);
                        if b <= cs || a >= ce {
                            continue;
                        }
                        // Часть повторяется внутри блока.
                        let len = part.ticks(bar) as f64;
                        let zero = cs - (c.off * bar) as f64;
                        let rep = ((a - zero) / len).floor().max(0.0);
                        let base = zero + rep * len;
                        self.schedule_part(part, base, a, b, clock, true, (cs, ce));
                        if b > base + len && base + len < ce {
                            self.schedule_part(part, base + len, a, b, clock, false, (cs, ce));
                        }
                    }
                }
                _ => {}
            }
        }
        self.rts.iter_mut().for_each(|r| r.chase = false);
    }

    /// `first` значит, что это повтор паттерна, в котором стоит курсор: только он догоняет начатые ноты.
    #[allow(clippy::too_many_arguments)]
    fn schedule_part(&mut self, part: &Part, base: f64, a: f64, b: f64, clock: &Clock, first: bool, (from, end): (f64, f64)) {
        let project = self.snap.project.clone();
        let slides = self.snap.slides.clone();
        let swing = project.swing;
        let (sr, whole_part) = (self.sr, part.ticks(project.bar()));
        let last = base + whole_part as f64 - 1.0;
        for i in 0..self.rts.len() {
            // Сайдчейн слушает ноты источника, а не его звук: так он одинаков вживую и при экспорте.
            let src = project.tracks.get(i).map_or(0, |t| t.duck);
            if let Some(v) = part.notes.get(&src).filter(|_| src != 0) {
                let own = slides.get(&(part.id, src));
                for (j, n) in v.iter().enumerate().filter(|(_, n)| !n.mute && n.t < whole_part) {
                    if matches!(own.and_then(|r| r.get(j)), Some(Role::Rider { .. })) {
                        continue;
                    }
                    let t = base + swung(n.t, swing);
                    if t >= a && t < b && t < end && t >= from {
                        self.rts[i].duck_t = -(clock.frames(a, t, sr) as f32 + self.snap.lags.track as f32) / sr;
                    }
                }
            }
            let Some(notes) = part.notes.get(&self.rts[i].id) else { continue };
            // Замороженный закрытый хэт сам не играет, но открытый глушит по-прежнему.
            let (cold, chase) = (self.rts[i].cold, first && self.rts[i].chase);
            if cold && !project.tracks.get(i).is_some_and(|t| t.hat(3.0)) {
                continue;
            }
            let c = &self.rts[i].ch;
            let (swing, late, gate_k) = (swing * c[ch::SWING], (c[ch::SHIFT] * STEP as f32) as f64, c[ch::GATE] as f64);
            let kind = self.rts[i].kind;
            if c[ch::ARP] > 0.5 && !matches!(kind, InstKind::Drum | InstKind::Sampler) {
                self.arpeggio(i, notes, whole_part, base, (a.max(from), b), clock, end, (swing, late));
                continue;
            }
            let own = slides.get(&(part.id, self.rts[i].id)).filter(|_| !matches!(kind, InstKind::Drum | InstKind::Plugin));
            for (j, n) in notes.iter().enumerate() {
                if n.mute || n.t >= whole_part || base + (n.t as f64) < from {
                    continue;
                }
                let role = own.and_then(|r| r.get(j)).copied().unwrap_or_default();
                // Ведущая нота могла остаться за краем блока. Тогда слайд звучит сам.
                if let Role::Rider { host, .. } = role {
                    if notes.get(host).is_some_and(|h| base + h.t as f64 >= from) {
                        continue;
                    }
                }
                let mut t = base + swung(n.t, swing);
                if late > 0.0 {
                    t = (t + late).min(last);
                }
                let stop = match role {
                    Role::Host { end: whole, .. } => (t + (whole - n.t) as f64).min(end),
                    _ => (t + n.len as f64 * gate_k).min(end),
                };
                let starts = t >= a && t < b && t < end;
                // Старт с середины: длинные ноты и записи голоса должны уже звучать.
                let sounds = chase && t < a && stop > a && kind != InstKind::Drum;
                if !starts && !sounds {
                    continue;
                }
                if cold {
                    self.pedal(i);
                    continue;
                }
                let mut h = Hit { key: n.key, vel: n.vel, pan: n.pan, bend: n.bend, ..Hit::default() };
                if let Role::Host { turns, n: count, .. } = role {
                    for (g, x) in h.glide.iter_mut().zip(&turns[..count]) {
                        let at = t + swung(x.t, swing) - swung(n.t, swing);
                        *g = Glide { at: clock.frames(t, at, sr) as u64, len: clock.frames(at, at + x.dur as f64, sr) as f32, to: x.to as f32 - n.key as f32 };
                    }
                    h.glides = count;
                }
                if starts {
                    self.note_on(i, Hit { delay: onset(clock, a, t, sr), gate: clock.frames(t, stop, sr).max(1.0) as u64, ..h });
                } else {
                    self.note_on(i, Hit { gate: clock.frames(a, stop, sr).max(1.0) as u64, skip: clock.frames(t, a, sr) as f32 / sr, ..h });
                }
            }
        }
    }

    /// Арпеджиатор: в каждый шаг сетки играет одну ноту из тех, что сейчас держатся.
    #[allow(clippy::too_many_arguments)]
    fn arpeggio(&mut self, i: usize, notes: &[Note], ticks: u32, base: f64, (a, b): (f64, f64), clock: &Clock, end: f64, (swing, late): (f32, f64)) {
        let sr = self.sr;
        let c = &self.rts[i].ch;
        let step = ARP_TICKS[(c[ch::ARP_RATE].round() as usize).min(ARP_TICKS.len() - 1)];
        let (mode, octaves, gate) = (c[ch::ARP].round() as u32, c[ch::ARP_OCT].round().max(1.0) as usize, c[ch::ARP_GATE] as f64);
        let first = ((a - base - late) / step - 1.0).floor().max(0.0) as u32;
        for k in first..=((b - base) / step).max(0.0) as u32 {
            let at = (k as f64 * step) as u32;
            let t = base + swung(at, swing) + late;
            if at >= ticks || t < a || t >= b || t >= end {
                continue;
            }
            let mut held = [Note::default(); 16];
            let mut n = 0;
            for x in notes.iter().filter(|x| !x.mute && x.t <= at && x.t + x.len > at) {
                if n < held.len() {
                    held[n] = *x;
                    n += 1;
                }
            }
            if n == 0 {
                continue;
            }
            held[..n].sort_unstable_by_key(|x| x.key);
            // Новый аккорд начинает рисунок заново.
            let from = held[..n].iter().map(|x| x.t).max().unwrap_or(0);
            let turn = ((at - from) as f64 / step).round() as usize;
            let all = n * octaves;
            let j = match mode {
                2 => all - 1 - turn % all,
                3 => {
                    let lap = (2 * all).saturating_sub(2).max(1);
                    let r = turn % lap;
                    if r < all { r } else { lap - r }
                }
                // Номер дорожки сюда не входит: при экспорте дорожки считаются по одной.
                4 => (at.wrapping_mul(2_654_435_761) >> 9) as usize % all,
                _ => turn % all,
            };
            let x = held[j % n];
            let key = (x.key as usize + 12 * (j / n)).min(127) as u8;
            let len = clock.frames(t, t + (step * gate).min(end - t), sr).max(1.0) as u64;
            self.note_on(i, Hit { key, vel: x.vel, pan: x.pan, bend: x.bend, delay: onset(clock, a, t, sr), gate: len, ..Hit::default() });
        }
    }

    fn automate(&mut self) {
        if self.mode != Mode::Song || !self.playing {
            return;
        }
        let project = self.snap.project.clone();
        for lane in project.autos.iter().filter(|l| l.on) {
            let Some(v) = lane.at(self.pos) else { continue };
            match lane.target {
                Target::TrackVol(id) => {
                    if let Some(r) = self.rts.iter_mut().find(|r| r.id == id) {
                        r.vol = v;
                    }
                }
                Target::TrackPan(id) => {
                    if let Some(r) = self.rts.iter_mut().find(|r| r.id == id) {
                        r.pan = v * 2.0 - 1.0;
                    }
                }
                Target::Inst(id, k) => {
                    if let Some(r) = self.rts.iter_mut().find(|r| r.id == id) {
                        if let (Some(d), Some(p)) = (r.kind.defs().get(k), r.p.get_mut(k)) {
                            *p = d.denorm(v);
                        }
                    }
                }
                Target::Chan(id, k) => {
                    if let Some(r) = self.rts.iter_mut().find(|r| r.id == id) {
                        if let (Some(d), Some(p)) = (CHANNEL.get(k), r.ch.get_mut(k)) {
                            *p = d.denorm(v);
                        }
                    }
                }
                Target::Fx(uid, k) => {
                    let all = self.rts.iter_mut().flat_map(|r| r.fx.iter_mut()).chain(self.master_fx.iter_mut());
                    let all = all.chain(self.buses.iter_mut().flat_map(|b| b.fx.iter_mut())).chain(self.groups.iter_mut().flat_map(|g| g.fx.iter_mut()));
                    for f in all.filter(|f| f.uid == uid) {
                        if let (Some(d), Some(p)) = (f.kind.defs().get(k), f.p.get_mut(k)) {
                            *p = d.denorm(v);
                        }
                    }
                }
                Target::Plug(id, k) => {
                    if let Some(x) = self.snap.plugs.get(&id) {
                        x.turn(k, v as f64);
                    }
                }
                Target::GroupVol(id) => {
                    if let Some(g) = self.groups.iter_mut().find(|g| g.id == id) {
                        g.vol = v;
                    }
                }
                Target::MasterVol => self.mvol = v,
                // Линия темпа уже учтена в часах.
                Target::Tempo => {}
            }
        }
    }

    /// Заполняет стерео-буфер (левый, правый, левый, ...).
    pub fn process(&mut self, out: &mut [f32], sh: Option<&Shared>) {
        let mut done = 0;
        let frames = out.len() / 2;
        while done < frames {
            let mut n = (frames - done).min(BLK);
            let clock = self.clock();
            if let Some(k) = self.count_in(done, n) {
                n = k;
            }
            if self.playing {
                let len = self.length();
                self.turn();
                self.ring = self.zone();
                if self.ring.is_none() && self.pos > len - 1e-6 {
                    self.rts.iter_mut().for_each(|r| r.drip.leave(None));
                    if self.mode == Mode::Song && !self.loop_song {
                        self.playing = false;
                        self.ended = true;
                    } else {
                        // Новый круг начинается ровно с нуля. Иначе доля отсчёта, на которую позиция
                        // перелетела конец, съедала бы самую первую ноту.
                        self.pos = if self.pos - len < 1.0 { 0.0 } else { self.pos % len };
                        self.ring = self.zone();
                    }
                }
                if self.playing {
                    let edge = self.ring.map_or(len, |r| r.1);
                    n = n.min((clock.frames(self.pos, edge, self.sr).ceil() as usize).max(1));
                }
            }
            self.block(&mut out[done * 2..(done + n) * 2], &clock, sh);
            done += n;
        }
        if let Some(s) = sh {
            s.set_pos(self.pos);
            s.playing.store(self.playing, Relaxed);
            let left = self.count.as_ref().filter(|c| c.then.is_some()).map_or(0.0, |c| c.beats as f64 + (c.left / c.per).max(0.0));
            s.count.store((left as f32).to_bits(), Relaxed);
            s.voices.store(self.rts.iter().map(|r| r.voices.iter().filter(|v| v.on).count() as u32).sum(), Relaxed);
        }
    }

    fn block(&mut self, out: &mut [f32], clock: &Clock, sh: Option<&Shared>) {
        let n = out.len() / 2;
        let start = self.pos;
        let end = clock.after(start, n, self.sr);
        let project = self.snap.project.clone();
        self.chill();
        if self.playing {
            self.schedule(start, end, clock);
            self.beat(start, end, project.meter());
        }
        self.mvol = project.master_vol;
        self.automate();
        let scale = (0..12u8).filter(|&k| project.in_scale(k + 12)).fold(0u16, |m, k| m | 1 << k);
        let ctx = Ctx { sr: self.sr, bpm: clock.bpm(start), tick: start, playing: self.playing, scale };
        let any_solo = project.any_solo();
        let (mut ml, mut mr) = ([0.0f32; BLK], [0.0f32; BLK]);
        let (mut gl, mut gr) = ([[0.0f32; BLK]; GROUPS], [[0.0f32; BLK]; GROUPS]);
        let mut fed = [false; GROUPS];
        let (mut sl, mut sr) = ([[0.0f32; BLK]; BUSES], [[0.0f32; BLK]; BUSES]);
        let mut sent = [false; BUSES];
        let bank = self.snap.bank.clone();
        let plugs = self.snap.plugs.clone();
        let (m, bar) = (project.meter(), project.bar() as f64);
        let beat = Beat {
            playing: self.playing,
            samples: (clock.sec(start) * self.sr as f64) as i64,
            quarters: start / PPQ as f64,
            bar: (start / bar).floor() * bar / PPQ as f64,
            bpm: ctx.bpm as f64,
            count: m.count as i32,
            unit: (BAR / m.unit) as i32,
        };
        // Свой эффект считается здесь же, чужой отдаёт звук плагину.
        let pass = |f: &mut FxRt, e: &Effect, l: &mut [f32], r: &mut [f32]| match e.kind {
            FxKind::Plugin => plugs.get(&e.uid).is_some_and(|x| x.run(&[], l, r, &beat)),
            _ => f.go(l, r, &ctx),
        };
        let (here, step) = ((clock.sec(start) * self.sr as f64).round() as i64, 1.0 / (SWAP * self.sr));
        for (i, rt) in self.rts.iter_mut().enumerate() {
            let t = &project.tracks[i];
            let (mut bl, mut br) = ([0.0f32; BLK], [0.0f32; BLK]);
            let (l, r) = (&mut bl[..n], &mut br[..n]);
            let sample = bank.get(&t.inst.sample).map(|s| s.as_ref());
            let mut busy = false;
            // Живая часть замороженной дорожки нужна, только пока на ней играют руками и дозвучивают эффекты.
            let used = !rt.cold || rt.melt.is_some() || rt.tape.busy() || rt.voices.iter().any(|v| v.on) || !rt.held.is_empty() || !rt.taps.is_empty();
            rt.idle = if used { 0 } else { rt.idle.saturating_add(n as u32) };
            let awake = rt.idle < self.sr as u32 * TAIL as u32;
            for v in rt.voices.iter_mut().filter(|v| v.on) {
                v.render(rt.kind, &rt.p, self.sr, sample, rt.patch.as_deref(), l, r);
                busy = true;
            }
            let taped = !rt.cold || rt.melt.is_some();
            if rt.kind == InstKind::Sampler && (taped && !t.cuts.is_empty() || rt.tape.busy()) {
                let now = Now { clock, start, end, sr: self.sr, live: self.playing && self.mode == Mode::Song && taped };
                let look = Look { pitch: rt.p[2] + rt.ch[ch::TUNE].round() + rt.ch[ch::CENTS] / 100.0, cutoff: rt.p[6], gain: rt.p[9] * 1.2 };
                rt.tape.run(&t.cuts, self.snap.spans.get(i).map_or(&[], Vec::as_slice), sample, &now, &look, (&mut *l, &mut *r));
                busy |= rt.tape.busy();
            }
            if rt.kind == InstKind::Plugin && awake {
                rt.count_down(n);
                busy |= plugs.get(&t.id).is_some_and(|x| x.run(&rt.taps, l, r, &beat));
                rt.taps.clear();
            }
            for (f, e) in rt.fx.iter_mut().zip(&t.fx).filter(|_| awake) {
                if e.on {
                    busy |= pass(f, e, l, r);
                }
            }
            if let Some(g) = &mut rt.melt {
                for (x, y) in l.iter_mut().zip(r.iter_mut()) {
                    (*x, *y) = (*x * *g, *y * *g);
                    *g = (*g - step).max(0.0);
                }
                if *g <= 0.0 {
                    rt.melted();
                }
            }
            // Готовый звук встаёт туда же, где был живой, вместе с задержкой плагинов этой дорожки.
            let late = self.snap.lags.tracks.get(i).copied().unwrap_or(0) as i64;
            busy |= rt.drip.run(rt.ice.as_ref().filter(|_| rt.cold), here - late, step, l, r);
            busy = rt.lag.go(l, r, busy);
            let g = if project.heard(t, any_solo) { rt.vol * rt.vol * 1.25 } else { 0.0 };
            let (wl, wr) = (g * (1.0 - rt.pan).min(1.0), g * (1.0 + rt.pan).min(1.0));
            if rt.gl < 0.0 {
                (rt.gl, rt.gr) = (wl, wr);
            }
            // Фейдер группы ведёт и то, что её дорожки отдают на шины.
            let whole = rt.group.and_then(|g| self.groups.get(g)).map_or(1.0, |g| g.vol * g.vol * 1.25);
            let to = [0, 1].map(|b| rt.ch[ch::SEND + b] * rt.ch[ch::SEND + b] * whole);
            // Сайдчейн: быстро вниз, плавно обратно.
            let (depth, back) = (if t.duck != 0 { rt.ch[ch::DUCK] } else { 0.0 }, rt.ch[ch::DUCK_BACK]);
            let duck = |x: f32| {
                if x < 0.0 || x >= back {
                    return 1.0;
                }
                let x = x / back;
                1.0 - depth * (1.0 - x * x * (3.0 - 2.0 * x))
            };
            if !busy {
                (rt.gl, rt.gr) = (wl, wr);
                rt.sends = to;
                rt.duck_t += n as f32 / self.sr;
                rt.duck_g = duck(rt.duck_t);
                continue;
            }
            let (width, flip) = (rt.ch[ch::WIDTH], rt.ch[ch::PHASE] > 0.5);
            if (width - 1.0).abs() > 1e-3 || flip {
                let s = if flip { -0.5 } else { 0.5 };
                for k in 0..n {
                    let (m, d) = ((l[k] + r[k]) * s, (l[k] - r[k]) * s * width);
                    (l[k], r[k]) = (m + d, m - d);
                }
            }
            if t.duck != 0 {
                let quick = 1.0 - pole(0.002, self.sr);
                for k in 0..n {
                    rt.duck_t += 1.0 / self.sr;
                    rt.duck_g += (duck(rt.duck_t) - rt.duck_g) * quick;
                    l[k] *= rt.duck_g;
                    r[k] *= rt.duck_g;
                }
            }
            let (dl, dr) = ((wl - rt.gl) / n as f32, (wr - rt.gr) / n as f32);
            let (mut pl, mut pr) = (0.0f32, 0.0f32);
            let (to_l, to_r) = match rt.group {
                Some(g) => {
                    fed[g] = true;
                    (&mut gl[g], &mut gr[g])
                }
                None => (&mut ml, &mut mr),
            };
            for k in 0..n {
                rt.gl += dl;
                rt.gr += dr;
                // Один сломанный звук не должен заглушить весь микс.
                let (x, y) = (l[k] * rt.gl, r[k] * rt.gr);
                let (x, y) = if x.is_finite() && y.is_finite() { (x, y) } else { (0.0, 0.0) };
                (l[k], r[k]) = (x, y);
                to_l[k] += x;
                to_r[k] += y;
                pl = pl.max(x.abs());
                pr = pr.max(y.abs());
            }
            for b in 0..BUSES {
                if to[b] <= 0.0 && rt.sends[b] <= 0.0 {
                    continue;
                }
                sent[b] = true;
                let d = (to[b] - rt.sends[b]) / n as f32;
                for k in 0..n {
                    rt.sends[b] += d;
                    sl[b][k] += l[k] * rt.sends[b];
                    sr[b][k] += r[k] * rt.sends[b];
                }
                rt.sends[b] = to[b];
            }
            if let (Some(s), true) = (sh, i < MAX_METERS) {
                Shared::peak(&s.meters[i], pl);
                Shared::peak(&s.right[i], pr);
            }
        }
        self.hold.go(&mut ml[..n], &mut mr[..n], true);
        for b in 0..BUSES {
            sent[b] = self.hold_sends[b].go(&mut sl[b][..n], &mut sr[b][..n], sent[b]);
        }
        for (i, (rt, g)) in self.groups.iter_mut().zip(&project.groups).enumerate().take(GROUPS) {
            let (l, r) = (&mut gl[i][..n], &mut gr[i][..n]);
            let mut busy = fed[i];
            for (f, e) in rt.fx.iter_mut().zip(&g.fx) {
                if e.on {
                    busy |= pass(f, e, l, r);
                }
            }
            busy = rt.lag.go(l, r, busy);
            // Хвост эффектов заглушённой группы тоже молчит.
            let alone = !any_solo || g.solo || project.tracks.iter().any(|t| t.solo && t.group == g.id);
            let v = if g.mute || !alone { 0.0 } else { rt.vol * rt.vol * 1.25 };
            if rt.g < 0.0 || !busy {
                rt.g = v;
            }
            if !busy {
                continue;
            }
            let d = (v - rt.g) / n as f32;
            let mut pk = 0.0f32;
            for k in 0..n {
                rt.g += d;
                let (x, y) = (l[k] * rt.g, r[k] * rt.g);
                if x.is_finite() && y.is_finite() {
                    ml[k] += x;
                    mr[k] += y;
                    pk = pk.max(x.abs()).max(y.abs());
                }
            }
            if let Some(s) = sh {
                Shared::peak(&s.groups[i], pk);
            }
        }
        if let (true, Some(v)) = (self.raw, &mut self.tap) {
            for k in 0..n {
                for b in 0..BUSES {
                    v.extend([sl[b][k], sr[b][k]]);
                }
            }
        }
        if self.raw {
            for k in 0..n {
                out[k * 2] = ml[k];
                out[k * 2 + 1] = mr[k];
            }
            if self.playing {
                self.pos = end;
            }
            return;
        }
        if let Some((v, at)) = &mut self.feed {
            if !self.feed_sends.is_empty() {
                sent = [true; BUSES];
                for k in 0..n {
                    for b in 0..BUSES {
                        let j = (*at / 2 + k) * BUSES * 2 + b * 2;
                        sl[b][k] = self.feed_sends.get(j).copied().unwrap_or(0.0);
                        sr[b][k] = self.feed_sends.get(j + 1).copied().unwrap_or(0.0);
                    }
                }
            }
            for k in 0..n {
                ml[k] = v.get(*at).copied().unwrap_or(0.0);
                mr[k] = v.get(*at + 1).copied().unwrap_or(0.0);
                *at += 2;
            }
        }
        self.wait.go(&mut ml[..n], &mut mr[..n], true);
        for (b, (rt, bus)) in self.buses.iter_mut().zip(&project.buses).enumerate() {
            let (l, r) = (&mut sl[b][..n], &mut sr[b][..n]);
            let mut busy = sent[b];
            for (f, e) in rt.fx.iter_mut().zip(&bus.fx) {
                if e.on {
                    busy |= pass(f, e, l, r);
                }
            }
            busy = rt.lag.go(l, r, busy);
            let g = if bus.mute { 0.0 } else { bus.vol * bus.vol * 1.25 };
            if rt.g < 0.0 || !busy {
                rt.g = g;
            }
            if !busy {
                continue;
            }
            let d = (g - rt.g) / n as f32;
            let mut pk = 0.0f32;
            for k in 0..n {
                rt.g += d;
                let (x, y) = (l[k] * rt.g, r[k] * rt.g);
                if x.is_finite() && y.is_finite() {
                    ml[k] += x;
                    mr[k] += y;
                    pk = pk.max(x.abs()).max(y.abs());
                }
            }
            if let Some(s) = sh {
                Shared::peak(&s.buses[b], pk);
            }
        }
        let (l, r) = (&mut ml[..n], &mut mr[..n]);
        for (f, e) in self.master_fx.iter_mut().zip(&project.master_fx) {
            if e.on {
                pass(f, e, l, r);
            }
        }
        if let Some((left, v)) = &mut self.tick {
            *left -= n as i64;
            if *left <= 0 {
                self.click = (0.0, *v);
                self.tick = None;
            }
        }
        let mg = self.mvol * self.mvol * 1.25;
        let rel = pole(0.12, self.sr);
        let (mut pl, mut pr) = (0.0f32, 0.0f32);
        for k in 0..n {
            let mut c = 0.0;
            if self.click.1 > 1e-3 {
                self.click.0 = (self.click.0 + if self.click.1 > 1.0 { 1760.0 } else { 1175.0 } / self.sr).fract();
                c = sin1(self.click.0) * self.click.1.min(1.0) * 0.3;
                self.click.1 *= pole(0.012, self.sr);
            }
            let (x, y) = (l[k] * mg + c, r[k] * mg + c);
            let (x, y) = if x.is_finite() && y.is_finite() { (x, y) } else { (0.0, 0.0) };
            // Лимитер с заглядыванием вперёд: громкие места не трещат.
            let m = &mut self.lim;
            m.env = (m.env * rel).max(x.abs().max(y.abs()));
            let want = (0.96 / m.env.max(1e-6)).min(1.0);
            m.g += (want - m.g) * if want < m.g { 0.075 } else { 0.0012 };
            let (dx, dy) = (m.dl[m.w], m.dr[m.w]);
            m.dl[m.w] = x;
            m.dr[m.w] = y;
            m.w = (m.w + 1) % BLK;
            let (a, b) = ((dx * m.g).clamp(-0.99, 0.99), (dy * m.g).clamp(-0.99, 0.99));
            out[k * 2] = a;
            out[k * 2 + 1] = b;
            pl = pl.max(a.abs());
            pr = pr.max(b.abs());
            if let Some(s) = sh {
                let w = s.scope_w.load(Relaxed) as usize;
                s.scope[w % SCOPE].store(((a + b) * 0.5).to_bits(), Relaxed);
                s.scope_w.store(((w + 1) % SCOPE) as u32, Relaxed);
            }
        }
        if let Some(s) = sh {
            Shared::peak(&s.master[0], pl);
            Shared::peak(&s.master[1], pr);
        }
        if self.playing {
            self.pos = end;
        }
    }

    /// Шаг отсчёта длиной не больше `room`. Возвращает, сколько отсчётов звука можно посчитать до следующего щелчка.
    fn count_in(&mut self, done: usize, room: usize) -> Option<usize> {
        let c = self.count.as_mut()?;
        if c.left < 1.0 {
            if c.beats == 0 {
                let then = c.then;
                self.count = None;
                if let Some((m, at)) = then {
                    // Ноты, которые уже держат руками, продолжают звучать.
                    (self.mode, self.pos, self.ring) = (m, at, None);
                    (self.playing, self.ended) = (true, false);
                    self.began = Some(done);
                    self.jump();
                }
                return None;
            }
            let k = (c.bar - c.beats % c.bar) % c.bar;
            let v = if k == 0 { 1.8 } else if k.is_multiple_of(c.group) { 0.9 } else { 0.4 };
            c.beats -= 1;
            c.left += c.per;
            match self.snap.lags.total {
                0 => self.click = (0.0, v),
                late => self.tick = Some((late as i64, v)),
            }
        }
        let c = self.count.as_mut()?;
        let n = (c.left as usize).clamp(1, room);
        c.left -= n as f64;
        Some(n)
    }

    fn beat(&mut self, a: f64, b: f64, m: &Meter) {
        if !self.metronome {
            return;
        }
        let q = m.unit as f64;
        let next = (a / q).ceil() * q;
        if next < b {
            let k = (next / q) as u64 % m.count as u64;
            let v = if k == 0 { 1.8 } else if k.is_multiple_of(m.group as u64) { 0.9 } else { 0.4 };
            match self.snap.lags.total {
                0 => self.click = (0.0, v),
                late => self.tick = Some((late as i64, v)),
            }
        }
    }

    pub fn first_part(&self) -> u32 {
        self.snap.project.parts.first().map_or(0, |p| p.id)
    }

    /// Песня закончилась: отпускаем все ноты, эффекты дозвучат сами.
    fn finish(&mut self) {
        self.playing = false;
        for v in self.rts.iter_mut().flat_map(|r| r.voices.iter_mut()).filter(|v| v.on) {
            v.release();
        }
        self.rts.iter_mut().for_each(TrackRt::lift_all);
    }
}
/// Подключает движок к звуковой карте: забирает обновления и команды, меряет нагрузку.
pub struct Live {
    pub engine: Engine,
    pub shared: Arc<Shared>,
    pub rx: Receiver<Cmd>,
}

impl Live {
    /// `at` это когда первый отсчёт куска дойдёт до ушей, в наносекундах.
    pub fn fill(&mut self, out: &mut [f32], at: i64) {
        let t0 = std::time::Instant::now();
        if let Ok(mut g) = self.shared.inbox.try_lock() {
            if let Some(s) = g.take() {
                self.engine.load(s);
            }
        }
        while let Ok(c) = self.rx.try_recv() {
            self.engine.cmd(c);
        }
        let shared = self.shared.clone();
        self.engine.process(out, Some(&shared));
        if let Some(k) = self.engine.began.take() {
            // Музыку держат медленные плагины и лимитер, который смотрит вперёд.
            let late = (k + self.engine.snap.lags.total as usize + BLK) as f64 / self.engine.sr as f64;
            shared.start_ns.store((at + (late * 1e9) as i64).max(1) as u64, Relaxed);
        }
        let used = t0.elapsed().as_secs_f32() / (out.len() as f32 / 2.0 / self.engine.sr);
        let old = f32::from_bits(shared.load.load(Relaxed));
        shared.load.store((old + (used - old) * 0.05).to_bits(), Relaxed);
    }
}

/// Самый длинный хвост после конца трека, секунды.
const TAIL: usize = 6;

/// Проигрывает проект целиком. Дорожки считаются без общих эффектов, их посылы забирает `sends`.
fn run_all(e: &mut Engine, mode: Mode, frames: usize, total: usize, tick: &(dyn Fn(usize) -> bool + Sync), sends: &dyn Fn(usize, &[f32])) -> Option<Vec<f32>> {
    e.loop_song = false;
    e.rings = false;
    e.cmd(Cmd::Play(mode, 0.0));
    let mut out = vec![0.0f32; total * 2];
    for (i, b) in out.chunks_mut(1024).enumerate() {
        if i % 32 == 0 && !tick(b.len() / 2 * 32) {
            return None;
        }
        if i * 512 < frames && (i + 1) * 512 > frames {
            // Останавливаемся ровно в конце песни, даже посреди куска.
            let (x, y) = b.split_at_mut((frames - i * 512) * 2);
            e.process(x, None);
            e.finish();
            e.process(y, None);
        } else {
            if i * 512 == frames {
                e.finish();
            }
            e.process(b, None);
        }
        if let Some(v) = &mut e.tap {
            sends(i * 512, v);
            v.clear();
        }
    }
    Some(out)
}

/// Звук проекта, в котором осталась одна дорожка: до фейдера, без общих эффектов и лимитера.
pub fn bounce(snap: Snapshot, sr: f32, cancel: &AtomicBool) -> Option<Vec<f32>> {
    if snap.bars == 0 {
        return Some(vec![]);
    }
    snap.plugs.values().for_each(|x| x.restart(sr));
    let snap = snap.clone().with(&snap.plugs);
    let late = snap.lags.total as usize;
    let mut e = Engine::new(sr, snap);
    e.raw = true;
    let frames = e.clock().frames(0.0, e.length(), sr) as usize;
    let mut v = run_all(&mut e, Mode::Song, frames, frames + sr as usize * TAIL + late, &|_| !cancel.load(Relaxed), &|_, _| {})?;
    v.truncate(v.iter().rposition(|x| x.abs() > 2e-5).map_or(0, |i| i / 2 + 1) * 2);
    v.drain(..(late * 2).min(v.len()));
    Some(v)
}

/// Отправляет ли дорожка звук на шины, хотя бы временами.
fn sends(p: &Project, t: &Track) -> bool {
    let auto = |a: &AutoLane| a.on && matches!(a.target, Target::Chan(id, k) if id == t.id && (ch::SEND..ch::SEND + BUSES).contains(&k));
    (0..BUSES).any(|b| t.ch.get(ch::SEND + b).is_some_and(|v| *v > 0.0)) || p.autos.iter().any(auto)
}

/// Рендер всего трека в память. Инструменты считаются параллельно на всех ядрах.
/// `progress` от 0 до 1000, `cancel` прерывает.
pub fn render(snap: Snapshot, sr: f32, progress: &AtomicU32, cancel: &AtomicBool) -> Option<Vec<f32>> {
    let src = snap.project.clone();
    // Если трек ещё не собран, пишем первую часть.
    let bars = snap.bars;
    let mode = if bars > 0 { Mode::Song } else { Mode::Part(src.parts.first()?.id) };
    snap.plugs.values().for_each(|x| x.restart(sr));
    let snap = snap.clone().with(&snap.plugs);
    let late = snap.lags.total as usize;
    let mut last = Engine::new(sr, Snapshot::new(Project { tracks: vec![], groups: vec![], ..(*src).clone() }, snap.bank.clone(), Patches::default()).part_of(&snap));
    last.mode = mode;
    let frames = last.clock().frames(0.0, last.length(), sr) as usize;
    let total = frames + sr as usize * TAIL + late;

    let any_solo = src.any_solo();
    // Дорожка без группы считается сама, группа целиком: у неё общие эффекты.
    let mut heard: Vec<Vec<(Track, Option<Arc<Patch>>)>> = vec![];
    for (i, t) in src.tracks.iter().enumerate().filter(|(_, t)| src.heard(t, any_solo)) {
        let one = (t.clone(), snap.patches.get(i).cloned().flatten());
        match heard.iter_mut().find(|u| src.group_at(t).is_some() && u[0].0.group == t.group) {
            Some(u) => u.push(one),
            None => heard.push(vec![one]),
        }
    }
    // Закрытый хэт глушит открытый, поэтому их считаем вместе, даже если они в разных группах.
    let hat = |u: &[(Track, Option<Arc<Patch>>)], k: f32| u.iter().any(|x| x.0.hat(k));
    if heard.iter().any(|u| hat(u, 3.0)) && heard.iter().any(|u| hat(u, 4.0)) {
        let (hats, rest): (Vec<_>, Vec<_>) = heard.into_iter().partition(|u| hat(u, 3.0) || hat(u, 4.0));
        heard = rest;
        heard.push(hats.into_iter().flatten().collect());
    }
    // Самые большие группы первыми, чтобы в конце никто их не ждал.
    heard.sort_by_key(|u| std::cmp::Reverse(u.len()));
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    let jobs = std::sync::atomic::AtomicUsize::new(0);
    let (work, done) = (total * heard.len().max(1), std::sync::atomic::AtomicUsize::new(0));
    let tick = |n: usize| {
        let d = done.fetch_add(n, Relaxed) + n;
        progress.store((d * 950 / work).min(950) as u32, Relaxed);
        !cancel.load(Relaxed)
    };
    let mut mix = vec![0.0f32; total * 2];
    // Посылы занимают вдвое больше памяти, чем сам микс, поэтому сумма у всех потоков одна.
    let wet = Mutex::new(if heard.iter().flatten().any(|(t, _)| sends(&src, t)) { vec![0.0f32; total * BUSES * 2] } else { vec![] });
    let ok = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..cores.min(heard.len()))
            .map(|_| {
                sc.spawn(|| {
                    let mut sum: Option<Vec<f32>> = None;
                    // Каждый поток берёт следующую свободную дорожку.
                    while let Some(unit) = heard.get(jobs.fetch_add(1, Relaxed)) {
                        let (tracks, patches): (Vec<Track>, Vec<_>) = unit.iter().cloned().unzip();
                        let tap = tracks.iter().any(|t| sends(&src, t));
                        let groups = src.groups.iter().filter(|g| tracks.iter().any(|t| t.group == g.id)).cloned().collect();
                        let p = Project { tracks, groups, master_fx: vec![], buses: vec![], ..(*src).clone() };
                        let mut e = Engine::new(sr, Snapshot::new(p, snap.bank.clone(), Arc::new(patches)).part_of(&snap));
                        e.raw = true;
                        e.tap = tap.then(Vec::new);
                        let v = run_all(&mut e, mode, frames, total, &tick, &|at, part| {
                            if let Ok(mut w) = wet.lock() {
                                w[at * BUSES * 2..].iter_mut().zip(part).for_each(|(a, b)| *a += b);
                            }
                        })?;
                        match &mut sum {
                            Some(s) => s.iter_mut().zip(&v).for_each(|(a, b)| *a += b),
                            None => sum = Some(v),
                        }
                    }
                    Some(sum)
                })
            })
            .collect();
        let mut ok = true;
        for h in hs {
            match h.join() {
                Ok(Some(Some(v))) => mix.iter_mut().zip(&v).for_each(|(a, b)| *a += b),
                Ok(Some(None)) => {}
                _ => ok = false,
            }
        }
        ok
    });
    if !ok || cancel.load(Relaxed) {
        return None;
    }
    last.feed = Some((mix, 0));
    last.feed_sends = wet.into_inner().unwrap_or_default();
    let mut out = run_all(&mut last, mode, frames, total, &|_| !cancel.load(Relaxed), &|_, _| {})?;
    // Хвост: оставляем реверберацию, но не тишину.
    let end = out.iter().rposition(|v| v.abs() > 2e-4).map_or(0, |i| i / 2 + sr as usize / 10).max(frames + BLK + late).min(total);
    out.truncate(end * 2);
    let fade = (sr as usize / 20).min(end);
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        let k = (end - 1 - i) * 2;
        out[k] *= g;
        out[k + 1] *= g;
    }
    // Лимитер задерживает звук на один блок, плагины на сколько скажут. Убираем эту тишину в начале.
    out.drain(..(BLK + late) * 2);
    progress.store(1000, Relaxed);
    Some(out)
}