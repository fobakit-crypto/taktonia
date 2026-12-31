//! Главное окно: состояние программы, верхняя панель, горячие клавиши.
mod beats;
mod clips;
mod dialogs;
mod drive;
pub mod files;
mod frost;
mod groups;
mod harmony;
mod hum;
mod mic;
mod takes;
pub mod intro;
mod mixer;
mod notes;
mod plugs;
mod pro;
mod song;
mod sound;
pub mod widgets;
mod zone;

use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::audio::{self, Mic, Midi, Output};
use crate::dsp::Rng;
use crate::engine::*;
use crate::groups::GROUPS;
use crate::lang::{self, tr};
use crate::model::*;
use crate::params::*;
use crate::ring::Zone;
use crate::tempo::{self, Clock};
use crate::{catalog, edit, io, library, media, styles, t};
use widgets::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Beats,
    Notes,
    Sound,
    Song,
    Mixer,
}

const TABS: [(Tab, &str, &str); 5] = [
    (Tab::Beats, "Beat", "Step sequencer: place drum hits on the grid. F1"),
    (Tab::Notes, "Piano roll", "Draw a melody, a bass line or chords. F2"),
    (Tab::Sound, "Sound", "Choose an instrument and shape it. F3"),
    (Tab::Song, "Arrange", "Build the whole track from patterns. F4"),
    (Tab::Mixer, "Mixer", "Levels, panorama and effects. F5"),
];

/// Полоса микшера.
#[derive(Clone, Copy, PartialEq, Debug, Hash)]
pub enum Strip {
    Track(usize),
    Group(usize),
    Bus(usize),
    Master,
}

/// Действия, которые меняют состав проекта. Выполняются в конце кадра.
pub enum Act {
    AddTrack(Instrument, String),
    DelTrack(usize),
    DupTrack(usize),
    MoveTrack(usize, i32),
    AddPart,
    DelPart(usize),
    DupPart(usize),
    AddFx(Strip, FxKind),
    AddPlug(Strip, crate::plug::Vst),
    DelFx(Strip, usize),
    MoveFx(Strip, usize, i32),
    CopyFx(Strip, usize),
    Automate(Target),
    Load(Box<Project>, Option<PathBuf>),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Named {
    Track(usize),
    Part(usize),
    Group(usize),
}

#[derive(Clone, Copy, PartialEq)]
pub enum After {
    New,
    Open,
    /// Открыть файл из поля `pending`.
    File,
    Exit,
}

pub enum Done {
    Msg(String),
    Mix(Vec<(u32, f32)>),
    Err(String),
}

pub struct Job {
    pub title: &'static str,
    pub progress: Arc<AtomicU32>,
    pub cancel: Arc<AtomicBool>,
    pub rx: Receiver<Done>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Settings {
    dark: bool,
    zoom: f32,
    tour_done: bool,
    #[serde(default)]
    lang: String,
    /// Режим Advanced: всё на одном экране.
    #[serde(default)]
    advanced: bool,
    /// Недавние проекты, последний первым.
    #[serde(default)]
    recent: Vec<PathBuf>,
    /// Папки и файлы плагинов, которые добавил человек.
    #[serde(default)]
    plug_dirs: Vec<PathBuf>,
    /// Куда сохраняли в прошлый раз.
    #[serde(default)]
    save_dir: Option<PathBuf>,
    /// С чего открывается программа: ключ из `styles::START`, `last`, `file` или `none`. Пусто значит первая пьеса.
    #[serde(default)]
    start: String,
    /// Свой трек для стартового экрана.
    #[serde(default)]
    start_file: Option<PathBuf>,
    /// Имя микрофона. Пусто значит тот, что выбран в Windows.
    #[serde(default)]
    mic: Option<String>,
    /// Микрофон, который мерили последним.
    #[serde(default)]
    last_mic: Option<String>,
    /// Сколько тактов отсчёта перед записью.
    #[serde(default = "mic::one_bar")]
    count_in: u8,
    /// Измеренная задержка для каждой пары «микрофон и колонки», в секундах.
    #[serde(default)]
    lags: Vec<(String, f32)>,
}

pub struct App {
    pub mics: mic::MicUi,
    pub p: Project,
    sent: Option<Project>,
    committed: Project,
    saved: Project,
    auto_saved: Project,
    auto_at: Instant,
    undo: Vec<Project>,
    redo: Vec<Project>,
    pub tab: Tab,
    pub sel: usize,
    pub part: usize,
    /// Что выбрано в микшере.
    pub strip: Strip,
    /// Группы, дорожки которых спрятаны на пульте.
    folded: Vec<u32>,
    /// Скопированные эффекты.
    fx_clip: Vec<Effect>,
    /// Готовый звук замороженных дорожек.
    pub frost: frost::Frost,
    pub song_mode: bool,
    pub cursor: f64,
    asked: Option<(bool, Instant)>,
    shared: Arc<Shared>,
    tx: Option<Sender<Cmd>>,
    out: Option<Output>,
    audio_err: Option<String>,
    bank: Arc<Bank>,
    missing: Vec<String>,
    keep: Vec<Snapshot>,
    keys: HashMap<Key, (u32, u8)>,
    offs: Vec<(Instant, u32, u8)>,
    pub octave: i32,
    pub rec: bool,
    rec_open: HashMap<u8, (u32, f32)>,
    /// Последняя минута игры на клавишах.
    recall: crate::recall::Recall,
    born: Instant,
    pub metronome: bool,
    pub loop_song: bool,
    midi: Midi,
    midi_held: HashMap<u8, (u32, u8)>,
    pub mic: Option<takes::Rec>,
    path: Option<PathBuf>,
    /// Файл, который ждёт ответа на вопрос о сохранении.
    pub pending: Option<PathBuf>,
    toast: Option<(String, Instant, bool)>,
    set: Settings,
    pub job: Option<Job>,
    pub welcome: bool,
    /// Пьеса на стартовом экране. Есть только сразу после запуска.
    pub intro: Option<intro::Intro>,
    /// Следующая загрузка идёт под стартовым окном и не закрывает его.
    stay: Option<Option<intro::Intro>>,
    pub help: bool,
    pub ask: Option<After>,
    /// Открыто окно «Откуда звуки».
    pub credits: bool,
    /// Открыто окно «Прежние версии».
    pub versions: Option<Vec<io::Version>>,
    /// Что и когда последний раз отложили в прежние версии.
    copied: Project,
    copy_at: Instant,
    pub rename: Option<(Named, String)>,
    /// Окно со всеми проектами.
    pub shelf: files::Shelf,
    /// Окно, где трек получает имя.
    pub naming: Option<files::Naming>,
    force_exit: bool,
    pub meters: Vec<f32>,
    pub master_m: [f32; 2],
    /// Положение стрелки индикатора, 0..1 по напряжению, и когда был последний перегруз.
    pub needle: f32,
    clip_at: Option<Instant>,
    hint: String,
    pub acts: Vec<Act>,
    pub rng: Rng,
    pub roll: notes::Roll,
    pub paint: beats::Paint,
    pub song: song::SongUi,
    pub pro: pro::Pro,
    pub plugs: plugs::Plugs,
    taps: Vec<Instant>,
    /// Нота, которая ждёт загрузки записей: набор, дорожка, клавиша, сила, длина.
    later: Option<(String, u32, u8, f32, u64)>,
    /// Какую версию библиотеки уже видел движок.
    loaded: u32,
    /// Раздел каталога, который листают: дорожка и номер.
    page: Option<(u32, usize)>,
    /// Установка для новых барабанов.
    kit: f32,
    /// Темп вводят с клавиатуры.
    typing_bpm: Option<String>,
    drive: Option<drive::Drive>,
    /// Идёт самопроверка: папку пользователя не трогаем.
    testing: bool,
    done: [bool; 5],
}

/// «5 мин назад».
pub fn ago(secs: u64) -> String {
    match secs {
        0..60 => tr("just now").into(),
        60..3600 => t!("{} min ago", secs / 60),
        3600..86400 => t!("{} h ago", secs / 3600),
        _ => t!("{} d ago", secs / 86400),
    }
}

/// Полутон для клавиши компьютера. Нижний ряд от Z и верхний от Q, как два ряда пианино.
fn semitone(k: Key) -> Option<i32> {
    const LOW: [Key; 17] = [
        Key::Z, Key::S, Key::X, Key::D, Key::C, Key::V, Key::G, Key::B, Key::H, Key::N, Key::J, Key::M, Key::Comma, Key::L,
        Key::Period, Key::Semicolon, Key::Slash,
    ];
    const HIGH: [Key; 17] = [
        Key::Q, Key::Num2, Key::W, Key::Num3, Key::E, Key::R, Key::Num5, Key::T, Key::Num6, Key::Y, Key::Num7, Key::U, Key::I,
        Key::Num9, Key::O, Key::Num0, Key::P,
    ];
    LOW.iter().position(|x| *x == k).map(|i| i as i32).or_else(|| HIGH.iter().position(|x| *x == k).map(|i| i as i32 + 12))
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>, script: Option<PathBuf>) -> Self {
        let set: Settings = std::fs::read(io::home().join("settings.json"))
            .ok()
            .filter(|_| script.is_none() || std::env::var_os("TAKTONIA_HOME").is_some())
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or(Settings { dark: true, zoom: 1.0, tour_done: false, lang: String::new(), advanced: false, recent: vec![], plug_dirs: vec![], save_dir: None, start: String::new(), start_file: None, mic: None, last_mic: None, count_in: 1, lags: vec![] });
        lang::set(&set.lang);
        MARKS.store(script.is_some(), Relaxed);
        setup_fonts(&cc.egui_ctx);
        apply(&cc.egui_ctx, set.dark);
        cc.egui_ctx.options_mut(|o| {
            o.zoom_with_keyboard = false;
            // Медленное нажатие тоже щелчок: библиотека отбрасывает всё, что дольше 0,8 с.
            o.input_options.max_click_duration = 5.0;
        });
        cc.egui_ctx.set_zoom_factor(set.zoom.clamp(0.7, 2.0));
        let p = styles::blank();
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos());
        let mut a = Self {
            mics: Default::default(),
            sent: None,
            committed: p.clone(),
            saved: p.clone(),
            auto_saved: p.clone(),
            auto_at: Instant::now(),
            undo: vec![],
            redo: vec![],
            tab: Tab::Notes,
            sel: 0,
            part: 0,
            strip: Strip::Track(0),
            folded: vec![],
            fx_clip: vec![],
            frost: Default::default(),
            song_mode: false,
            cursor: 0.0,
            asked: None,
            shared: Arc::new(Shared::new()),
            tx: None,
            out: None,
            audio_err: None,
            bank: Arc::new(Bank::new()),
            missing: vec![],
            keep: vec![],
            keys: HashMap::new(),
            offs: vec![],
            octave: 0,
            rec: false,
            rec_open: HashMap::new(),
            recall: Default::default(),
            born: Instant::now(),
            metronome: false,
            loop_song: true,
            midi: audio::midi_in(cc.egui_ctx.clone()),
            midi_held: HashMap::new(),
            mic: None,
            path: None,
            pending: None,
            toast: None,
            help: false,
            set,
            job: None,
            welcome: open.is_none(),
            intro: None,
            stay: None,
            ask: None,
            credits: false,
            versions: None,
            copied: p.clone(),
            copy_at: Instant::now(),
            rename: None,
            shelf: files::Shelf::default(),
            naming: None,
            force_exit: false,
            meters: vec![0.0; MAX_METERS],
            master_m: [0.0; 2],
            needle: 0.0,
            clip_at: None,
            hint: String::new(),
            acts: vec![],
            rng: Rng(seed | 1),
            roll: notes::Roll::default(),
            paint: beats::Paint::default(),
            song: song::SongUi::default(),
            pro: pro::Pro::default(),
            plugs: plugs::Plugs::default(),
            taps: vec![],
            later: None,
            loaded: 0,
            page: None,
            kit: 1.0,
            typing_bpm: None,
            testing: script.is_some(),
            drive: script.and_then(|s| drive::Drive::load(&s)),
            done: [false; 5],
            p,
        };
        Self::wake_plugs(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        library::on_ready(Box::new(move || ctx.request_repaint()));
        if !library::found() {
            a.note(tr("The sound library is missing. Download the program again"), true);
        }
        a.recall_plugs();
        a.connect();
        match open {
            Some(f) => a.open_path(&f),
            None => a.begin(),
        }
        a
    }

    pub fn th(&self) -> Th {
        if self.set.dark { GRAPHITE } else { ALUMINIUM }
    }

    pub fn note(&mut self, text: impl Into<String>, bad: bool) {
        self.toast = Some((text.into(), Instant::now(), bad));
    }

    // ---------- Звук ----------

    fn snapshot(&self) -> Snapshot {
        Snapshot::new(self.p.clone(), self.bank.clone(), library::patches(&self.p, false)).with(&self.plugs.rack)
    }

    /// Снимок для живого звука: к проекту добавлен канал, на котором браузер показывает звуки.
    fn live_snapshot(&self) -> Snapshot {
        let inst = self.pro.audition.clone().filter(|_| self.set.advanced);
        let into = self.mic.as_ref().and_then(|r| r.into);
        let hum = self.mic.as_ref().is_some_and(|r| r.hum);
        if inst.is_none() && into.is_none() && !hum {
            return self.snapshot();
        }
        let mut p = self.p.clone();
        if hum {
            p.tracks.iter_mut().for_each(|t| t.mute = true);
        }
        // Пока пишется новый дубль, прежние молчат, но место в треке за ними остаётся.
        p.tracks.iter_mut().filter(|t| Some(t.id) == into).flat_map(|t| &mut t.cuts).for_each(|c| c.mute = true);
        if let Some(inst) = inst {
            let solo = p.any_solo();
            let i = p.add_track("", inst);
            (p.tracks[i].id, p.tracks[i].solo) = (pro::AUDITION, solo);
        }
        let patches = library::patches(&p, false);
        Snapshot::new(p, self.bank.clone(), patches).with(&self.plugs.rack)
    }

    fn connect(&mut self) {
        self.out = None;
        self.tx = None;
        let snap = self.live_snapshot();
        self.keep.push(snap.clone());
        match audio::start(self.shared.clone(), snap) {
            Ok((o, tx)) => {
                // У нового устройства может быть другая частота.
                self.plugs.rack.values().for_each(|x| x.restart(o.sr));
                self.out = Some(o);
                self.tx = Some(tx);
                self.audio_err = None;
                // Частота могла смениться: замороженному звуку нужен новый снимок.
                self.sent = Some(self.p.clone()).filter(|p| !p.tracks.iter().any(|t| t.frozen));
                self.send(Cmd::Metronome(self.metronome));
                self.send(Cmd::LoopSong(self.loop_song));
            }
            Err(e) => self.audio_err = Some(e),
        }
    }

    pub fn send(&self, c: Cmd) {
        if let Some(t) = &self.tx {
            let _ = t.send(c);
        }
    }

    pub fn pid(&self) -> u32 {
        self.p.parts.get(self.part).map_or(0, |x| x.id)
    }

    pub fn mode(&self) -> Mode {
        if self.song_mode { Mode::Song } else { Mode::Part(self.pid()) }
    }

    pub fn playing(&self) -> bool {
        match self.asked {
            Some((v, at)) if at.elapsed() < Duration::from_millis(200) => v,
            _ => self.shared.playing.load(Relaxed) || self.counting() > 0.0,
        }
    }

    pub fn play_from(&mut self, tick: f64) {
        if self.tx.is_none() {
            self.connect();
        }
        self.sync_audio();
        self.cursor = tick;
        self.shared.set_pos(tick);
        self.send(Cmd::Play(self.mode(), tick));
        self.asked = Some((true, Instant::now()));
        self.done[0] = true;
    }

    pub fn stop(&mut self) {
        self.send(Cmd::Stop);
        self.shared.count.store(0, Relaxed);
        self.asked = Some((false, Instant::now()));
        self.shared.set_pos(self.cursor);
        self.send(Cmd::Seek(self.cursor));
        self.rec = false;
        self.rec_open.clear();
        if self.mic.is_some() {
            self.finish_voice();
        }
    }

    pub fn toggle_play(&mut self) {
        if self.playing() {
            self.stop();
        } else {
            let bar = self.p.bar();
            let len = if self.song_mode { (self.p.song_bars() * bar).max(self.zone_on().map_or(0, |z| z.end)) } else { self.p.parts.get(self.part).map_or(bar, |x| x.ticks(bar)) };
            let from = if self.cursor < len as f64 { self.cursor } else { 0.0 };
            self.play_from(from);
        }
    }

    pub fn set_song_mode(&mut self, on: bool) {
        if self.song_mode == on {
            return;
        }
        self.song_mode = on;
        self.cursor = 0.0;
        if self.playing() {
            self.play_from(0.0);
        } else {
            self.send(Cmd::Seek(0.0));
            self.shared.set_pos(0.0);
        }
    }

    pub fn pick_part(&mut self, i: usize) {
        if self.part == i {
            return;
        }
        self.part = i;
        self.roll.selected.clear();
        if !self.song_mode {
            self.cursor = 0.0;
            self.send(Cmd::SetMode(self.mode()));
        }
    }

    pub fn pick_track(&mut self, i: usize) {
        if self.sel != i {
            self.sel = i;
            self.roll.selected.clear();
            self.roll.center = true;
        }
        self.strip = Strip::Track(i);
    }

    pub fn pos(&self) -> f64 {
        self.shared.pos()
    }

    /// Положение внутри открытой части, если она сейчас звучит.
    pub fn local_pos(&self) -> Option<f64> {
        let part = self.p.parts.get(self.part)?;
        if !self.playing() {
            return (!self.song_mode && self.cursor > 0.0).then_some(self.cursor);
        }
        let pos = self.pos();
        if !self.song_mode {
            return Some(pos);
        }
        let long = self.p.bar();
        let bar = pos / long as f64;
        let c = part.clips.iter().find(|c| bar >= c.bar as f64 && bar < (c.bar + c.len) as f64)?;
        Some((pos - (c.bar * long) as f64 + (c.off * long) as f64) % part.ticks(long) as f64)
    }

    /// Часы для того, что сейчас открыто: у отдельного паттерна темп ровный.
    fn clock(&self) -> Clock {
        if self.song_mode { Clock::new(&self.p) } else { Clock::flat(self.p.bpm) }
    }

    /// Длина трека в секундах.
    pub fn song_secs(&self) -> f32 {
        Clock::new(&self.p).sec((self.p.song_bars() * self.p.bar()) as f64) as f32
    }

    /// Меняет размер такта во всём треке.
    fn set_meter(&mut self, m: u8) {
        if self.p.meter == m {
            return;
        }
        let old = self.p.bar();
        let lost = edit::set_meter(&mut self.p, m);
        let new = self.p.bar();
        self.roll.selected.clear();
        self.roll.whole();
        let at = |t: f64| (t / old as f64).floor() * new as f64;
        self.cursor = at(self.cursor);
        if self.playing() {
            self.play_from(at(self.pos()));
        } else {
            self.send(Cmd::Seek(self.cursor));
            self.shared.set_pos(self.cursor);
        }
        let name = self.p.meter().name;
        let say = if lost > 0 {
            t!("Time signature {}. Bars got shorter, notes that did not fit: {}. Ctrl+Z brings them back", name, lost)
        } else if new > old {
            t!("Time signature {}. Bars got longer, there is free space at the end of each", name)
        } else {
            t!("Time signature {}", name)
        };
        self.note(say, false);
    }

    /// Коротко проиграть ноту дорожки.
    pub fn preview(&mut self, track: usize, key: u8, vel: f32) {
        self.play_note(track, key, vel, 280);
    }

    /// Показать звук: живым инструментам нужно больше времени, чтобы раскрыться.
    pub fn demo(&mut self, track: usize, key: u8, vel: f32) {
        let ms = if self.p.tracks.get(track).is_some_and(|t| t.inst.kind == InstKind::Real) { 900 } else { 280 };
        self.play_note(track, key, vel, ms);
    }

    fn play_note(&mut self, track: usize, key: u8, vel: f32, ms: u64) {
        let Some(t) = self.p.tracks.get(track) else { return };
        self.play_id(t.id, t.inst.patch(), key, vel, ms);
    }

    fn play_id(&mut self, id: u32, patch: Option<String>, key: u8, vel: f32, ms: u64) {
        if let Some(p) = patch.filter(|p| library::get(p).is_none() && library::loading(p)) {
            // Записи ещё открываются: сыграем, как только будут готовы.
            self.later = Some((p, id, key, vel, ms));
            return;
        }
        self.sync_audio();
        self.send(Cmd::NoteOn(id, key, vel));
        self.offs.push((Instant::now() + Duration::from_millis(ms), id, key));
    }

    /// Инструмент загрузился: доигрываем отложенную ноту.
    fn play_later(&mut self) {
        let Some((p, id, key, vel, ms)) = self.later.take_if(|x| !library::loading(&x.0)) else { return };
        let inst = if id == pro::AUDITION { self.pro.audition.as_ref() } else { self.p.tracks.iter().find(|t| t.id == id).map(|t| &t.inst) };
        if inst.is_some_and(|x| x.patch().as_ref() == Some(&p)) {
            self.play_id(id, Some(p), key, vel, ms);
        }
    }

    pub fn live_on(&mut self, key: u8, vel: f32) -> (u32, u8) {
        let Some(t) = self.p.tracks.get(self.sel) else { return (0, key) };
        let id = t.id;
        let key = if t.inst.kind == InstKind::Drum {
            60
        } else if self.roll.in_scale {
            self.p.snap_key(key)
        } else {
            key
        };
        self.send(Cmd::NoteOn(id, key, vel));
        // Первую ноту часто берут чуть раньше сильной доли: она тоже попадает в запись.
        if self.rec && self.playing() && self.counting() < 0.4 {
            if let Some(pos) = self.local_pos() {
                self.rec_open.insert(key, (pos as u32, vel));
            }
        } else {
            let at = self.local_pos().filter(|_| self.rolling()).map(|t| (self.pid(), t));
            self.recall.press(crate::recall::Played { track: id, key, vel, on: self.born.elapsed().as_secs_f64(), off: None, at });
        }
        (id, key)
    }

    /// Возвращает последнюю сыгранную попытку в проект.
    pub fn bring_back(&mut self) {
        let now = self.born.elapsed().as_secs_f64();
        let Some((i, fresh, n)) = self.recall.restore(&mut self.p, now, "Played") else {
            return self.note(tr("Play something on the keys first"), true);
        };
        if fresh {
            self.set_song_mode(false);
        }
        self.pick_part(i);
        self.roll.selected.clear();
        self.open_tab(Tab::Notes);
        self.note(if fresh { t!("What you played is in a new pattern. Notes: {}", n) } else { t!("What you played is added to this pattern. Notes: {}", n) }, false);
    }

    pub fn live_off(&mut self, id: u32, key: u8) {
        self.send(Cmd::NoteOff(id, key));
        self.recall.release(id, key, self.born.elapsed().as_secs_f64());
        let Some((t0, vel)) = self.rec_open.remove(&key) else { return };
        let Some(pos) = self.local_pos() else { return };
        let bar = self.p.bar();
        let Some(part) = self.p.parts.get_mut(self.part) else { return };
        let total = part.ticks(bar);
        // Подтягиваем к сетке: начало к ближайшей шестнадцатой.
        let t = (t0 + STEP / 2) / STEP * STEP % total;
        let len = ((pos as i64 - t0 as i64).rem_euclid(total as i64) as u32 + STEP / 2) / STEP * STEP;
        let notes = part.notes.entry(id).or_default();
        notes.retain(|n| !(n.t == t && n.key == key));
        notes.push(Note { t, len: len.clamp(STEP, total - t), key, vel, ..Note::default() });
    }

    /// Отправляет изменения в движок. Старые версии удаляет интерфейс, а не звуковой поток.
    fn sync_audio(&mut self) {
        let loaded = library::version();
        if self.sent.as_ref() != Some(&self.p) || self.loaded != loaded {
            self.loaded = loaded;
            self.sync_rack();
            let s = self.live_snapshot();
            let s = self.frost(s);
            self.keep.push(s.clone());
            if let Ok(mut g) = self.shared.inbox.lock() {
                *g = Some(s);
            }
            self.sent = Some(self.p.clone());
        }
        self.keep.retain(|s| Arc::strong_count(&s.project) > 1);
    }

    // ---------- Файлы ----------

    fn load_samples(&mut self) {
        let mut bank = Bank::new();
        self.missing.clear();
        for t in self.p.tracks.iter().filter(|t| t.inst.kind == InstKind::Sampler && !t.inst.sample.is_empty()) {
            let name = &t.inst.sample;
            if let Some(s) = self.bank.get(name) {
                bank.insert(name.clone(), s.clone());
                continue;
            }
            match io::read_sound(Path::new(name)) {
                Ok(s) => {
                    bank.insert(name.clone(), Arc::new(s));
                }
                Err(_) => self.missing.push(name.clone()),
            }
        }
        self.bank = Arc::new(bank);
        self.sent = None;
    }

    pub fn sample(&self, i: usize) -> Option<Arc<crate::voice::Sample>> {
        self.bank.get(&self.p.tracks.get(i)?.inst.sample).cloned()
    }

    /// Кладёт звук в сэмплер выбранной дорожки или заводит новую.
    pub fn import_wav(&mut self, path: &Path, into: Option<usize>) {
        match io::read_sound(path) {
            Ok(s) => {
                let name = path.to_string_lossy().to_string();
                let secs = s.l.len() as f64 / s.sr as f64;
                let mut b = (*self.bank).clone();
                b.insert(name.clone(), Arc::new(s));
                self.bank = Arc::new(b);
                self.sent = None;
                let title: String = path.file_stem().map(|s| s.to_string_lossy().chars().take(24).collect()).unwrap_or_default();
                match into {
                    Some(i) => {
                        self.p.tracks[i].inst.sample = name;
                        self.p.tracks[i].name = title;
                        // Новый файл может быть короче: куски за его концом исчезают.
                        self.p.tracks[i].cuts.retain_mut(|c| {
                            c.secs = c.secs.min(secs - c.from);
                            c.sanitize()
                        });
                    }
                    None if self.for_track(secs) => self.lay_sound(name, &title),
                    None => {
                        let mut inst = Instrument::new(InstKind::Sampler);
                        inst.sample = name;
                        self.acts.push(Act::AddTrack(inst, title));
                    }
                }
            }
            Err(e) => self.note(e, true),
        }
    }

    pub fn import_midi(&mut self, path: &Path) {
        let r = std::fs::read(path).map_err(|e| e.to_string()).and_then(|d| io::parse_midi(&d));
        let midi = match r {
            Ok(x) => x,
            Err(e) => return self.note(e, true),
        };
        let tracks = midi.tracks;
        let end = tracks.iter().flat_map(|t| &t.notes).map(|n| n.t + n.len).max().unwrap_or(0);
        if end == 0 {
            return self.note(tr("This MIDI file has no notes"), true);
        }
        let mut p = Project { meter: midi.meter, ..Default::default() };
        tempo::from_steps(&mut p, &midi.tempo);
        p.name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        // Длинная музыка раскладывается по нескольким паттернам, каждый не длиннее 64 тактов.
        let bar = p.bar();
        let all = end.div_ceil(bar).clamp(1, 2000);
        for at in (0..all).step_by(MAX_BARS as usize) {
            let bars = (all - at).min(MAX_BARS);
            let name = if all <= MAX_BARS { "From MIDI".into() } else { format!("{} {}", tr("From MIDI"), at / MAX_BARS + 1) };
            let part = p.add_part(&name, bars);
            p.parts[part].clips.push(Clip { bar: at, len: bars, off: 0 });
        }
        let put = |p: &mut Project, id: u32, v: Vec<Note>| {
            let room = MAX_BARS * bar;
            for (k, x) in p.parts.iter_mut().enumerate() {
                let from = k as u32 * room;
                let own: Vec<Note> = v.iter().filter(|n| n.t >= from && n.t - from < room).map(|n| Note { t: n.t - from, ..*n }).collect();
                if !own.is_empty() {
                    x.notes.insert(id, own);
                }
            }
        };
        for t in tracks.into_iter().take(40) {
            if t.drum {
                // Барабаны раскладываем по отдельным дорожкам.
                let kind = |k: u8| match k {
                    35 | 36 => 0,
                    38 | 40 => 1,
                    39 => 2,
                    42 | 44 => 3,
                    46 => 4,
                    41 | 43 | 45 => 18,
                    47 | 48 | 50 => 5,
                    37 => 7,
                    49 | 52 | 55 | 57 => 10,
                    51 | 53 | 59 => 11,
                    56 => 9,
                    54 => 12,
                    69 | 70 | 82 => 8,
                    60 | 61 => 13,
                    75 => 14,
                    80 | 81 => 15,
                    76 | 77 => 16,
                    73 | 74 => 17,
                    _ => 6,
                };
                for d in 0..DRUMS.len() {
                    let v: Vec<Note> = t.notes.iter().filter(|n| kind(n.key) == d).map(|n| Note { key: 60, ..*n }).collect();
                    if !v.is_empty() {
                        let i = p.add_track(DRUMS[d], styles::drum(d as f32));
                        let id = p.tracks[i].id;
                        put(&mut p, id, v);
                    }
                }
            } else {
                let avg = t.notes.iter().map(|n| n.key as usize).sum::<usize>() / t.notes.len().max(1);
                let inst = match t.program {
                    Some(n) => catalog::for_midi(n),
                    None if avg < 45 => styles::preset(InstKind::Real, "Finger bass"),
                    None => styles::preset(InstKind::Real, "Concert grand"),
                };
                let name = if t.name.trim().is_empty() { t!("Track {}", p.tracks.len() + 1) } else { t.name };
                let i = p.add_track(&name, inst);
                let id = p.tracks[i].id;
                put(&mut p, id, t.notes);
            }
        }
        p.sanitize();
        self.acts.push(Act::Load(Box::new(p), None));
    }

    pub fn open_path(&mut self, path: &Path) {
        match io::load_project(path) {
            Ok(p) => self.acts.push(Act::Load(Box::new(p), Some(path.to_path_buf()))),
            Err(e) => self.note(e, true),
        }
    }

    pub fn dirty(&self) -> bool {
        self.p != self.saved
    }

    pub fn save(&mut self, ask: bool) -> bool {
        match self.path.clone() {
            Some(p) if !ask => self.save_to(&p),
            _ => {
                self.ask_name(None);
                false
            }
        }
    }

    /// Пишет проект в этот файл.
    pub fn save_to(&mut self, path: &Path) -> bool {
        self.pull_plugs(true);
        let path = path.to_path_buf();
        if let Some(s) = path.file_stem() {
            self.p.name = s.to_string_lossy().into();
        }
        // Прежний файл сейчас пропадёт. Откладываем его, если с прошлой копии прошло хотя бы две минуты.
        if let (false, Some(at), Ok(mut old)) = (self.frozen(), io::saved_at(&path), io::load_project(&path)) {
            old.name = self.p.name.clone();
            let _ = io::keep_version(&io::versions_dir(), &old, at, 120);
        }
        match io::save_project(&self.p, &path) {
            Ok(()) => {
                self.saved = self.p.clone();
                self.remember(&path);
                if !self.frozen() {
                    // «Прошлый сеанс» не должен быть старее сохранённого файла.
                    let _ = io::save_project(&self.p, &Self::autosave_path());
                }
                self.note(t!("Saved: {}", path.display()), false);
                self.path = Some(path);
                true
            }
            Err(e) => {
                self.note(e, true);
                false
            }
        }
    }

    pub fn guard(&mut self, a: After) {
        self.pull_plugs(true);
        if self.dirty() { self.ask = Some(a) } else { self.go(a) }
    }

    pub fn go(&mut self, a: After) {
        match a {
            After::New => self.welcome = true,
            After::Open => {
                let f = ask_file(|d| d.add_filter(tr("Taktonia project"), &["takt"]).set_directory(io::home()).pick_file());
                if let Some(f) = f {
                    self.open_path(&f);
                }
            }
            After::File => {
                let Some(f) = self.pending.take() else { return };
                if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("takt")) { self.open_path(&f) } else { self.import_midi(&f) }
            }
            After::Exit => self.force_exit = true,
        }
    }

    /// Самопроверка без своей папки ничего не записывает.
    fn frozen(&self) -> bool {
        self.testing && std::env::var_os("TAKTONIA_HOME").is_none()
    }

    fn remember(&mut self, path: &Path) {
        self.set.recent.retain(|x| x != path);
        self.set.recent.insert(0, path.to_path_buf());
        self.set.recent.truncate(8);
        self.save_settings();
    }

    /// Недавние проекты, которые ещё на месте: файл, имя и когда его сохраняли.
    pub fn recent(&self, most: usize) -> Vec<(PathBuf, String, String)> {
        let now = io::now_secs();
        let look = |x: &PathBuf| Some((x.clone(), x.file_stem()?.to_string_lossy().into_owned(), ago(now.saturating_sub(io::saved_at(x)?))));
        self.set.recent.iter().filter_map(look).take(most).collect()
    }

    /// Откладывает то, что сейчас на экране, в прежние версии.
    pub fn keep_copy(&mut self) {
        self.copy_at = Instant::now();
        if !self.frozen() && !self.p.silent() && self.p != self.copied {
            let _ = io::keep_version(&io::versions_dir(), &self.p, io::now_secs(), 0);
            self.copied = self.p.clone();
        }
    }

    fn save_settings(&self) {
        if !self.frozen() {
            if let Ok(d) = serde_json::to_vec_pretty(&self.set) {
                let _ = io::write_safe(&io::home().join("settings.json"), &d);
            }
        }
    }

    pub fn autosave_path() -> PathBuf {
        io::home().join("last session.takt")
    }

    fn autosave(&mut self) {
        if !self.frozen() && self.p != self.auto_saved && self.p != self.saved && self.auto_at.elapsed() > Duration::from_secs(20) {
            let _ = io::save_project(&self.p, &Self::autosave_path());
            self.auto_saved = self.p.clone();
            self.auto_at = Instant::now();
        }
        if self.copy_at.elapsed() > Duration::from_secs(300) && self.dirty() {
            self.keep_copy();
        }
    }

    // ---------- Запись голоса ----------

    // ---------- Действия ----------

    fn run_acts(&mut self) {
        for a in std::mem::take(&mut self.acts) {
            match a {
                Act::AddTrack(inst, name) => {
                    let (kind, key) = (inst.kind, inst.home_key());
                    let i = self.p.add_track(&name, inst);
                    if kind == InstKind::Plugin {
                        self.plugs.show = Some(self.p.tracks[i].id);
                    }
                    if kind != InstKind::Drum {
                        self.p.tracks[i].vol = 0.65;
                    }
                    self.pick_track(i);
                    self.demo(i, key, 0.8);
                }
                Act::DelTrack(i) => {
                    let name = self.p.tracks[i].name.clone();
                    self.p.remove_track(i);
                    self.roll.selected.clear();
                    self.note(t!("Deleted: {}. Ctrl+Z brings it back", tr(&name)), false);
                }
                Act::DupTrack(i) => {
                    self.pull_plugs(true);
                    let mut t = self.p.tracks[i].clone();
                    let old = t.id;
                    t.id = self.p.new_id();
                    t.name = format!("{} 2", tr(&t.name));
                    for f in &mut t.fx {
                        self.p.next_id += 1;
                        f.uid = self.p.next_id;
                    }
                    for x in &mut self.p.parts {
                        if let Some(n) = x.notes.get(&old).cloned() {
                            x.notes.insert(t.id, n);
                        }
                    }
                    self.p.tracks.insert(i + 1, t);
                    self.pick_track(i + 1);
                }
                Act::MoveTrack(i, d) => {
                    let j = (i as i32 + d).clamp(0, self.p.tracks.len() as i32 - 1) as usize;
                    self.p.tracks.swap(i, j);
                    self.pick_track(j);
                }
                Act::AddPart => {
                    let n = self.p.parts.len() + 1;
                    let bars = self.p.parts.get(self.part).map_or(1, |x| x.bars);
                    let i = self.p.add_part(&t!("Pattern {}", n), bars);
                    self.pick_part(i);
                }
                Act::DelPart(i) => {
                    if self.p.parts.len() > 1 {
                        let x = self.p.parts.remove(i);
                        self.part = 0;
                        self.send(Cmd::SetMode(self.mode()));
                        self.note(t!("Deleted: {}. Ctrl+Z brings it back", tr(&x.name)), false);
                    } else {
                        self.note(tr("The last pattern cannot be deleted"), true);
                    }
                }
                Act::DupPart(i) => {
                    let mut x = self.p.parts[i].clone();
                    x.id = self.p.new_id();
                    x.name = format!("{} 2", tr(&x.name));
                    x.color += 1;
                    x.clips.clear();
                    self.p.parts.insert(i + 1, x);
                    self.pick_part(i + 1);
                }
                Act::AddFx(s, k) => {
                    let f = self.p.make_fx(k);
                    self.plugs.fresh = Some(f.uid);
                    self.fx_mut(s).push(f);
                    self.done[3] = true;
                }
                Act::AddPlug(s, v) => {
                    let mut f = self.p.make_fx(FxKind::Plugin);
                    f.vst = Some(Box::new(v));
                    self.plugs.show = Some(f.uid);
                    self.plugs.fresh = Some(f.uid);
                    self.fx_mut(s).push(f);
                    self.done[3] = true;
                }
                Act::DelFx(s, i) => {
                    let f = self.fx_mut(s).remove(i);
                    self.p.autos.retain(|a| !matches!(a.target, Target::Fx(u, _) | Target::Plug(u, _) if u == f.uid));
                }
                Act::MoveFx(s, i, d) => {
                    let v = self.fx_mut(s);
                    let j = (i as i32 + d).clamp(0, v.len() as i32 - 1) as usize;
                    v.swap(i, j);
                }
                Act::CopyFx(s, i) => self.copy_fx(s, Some(i)),
                Act::Automate(t) => {
                    if !self.p.autos.iter().any(|a| a.target == t) {
                        let v = self.target_value(t);
                        self.p.autos.push(AutoLane { target: t, on: true, pts: vec![(0, v)] });
                    }
                    self.tab = Tab::Song;
                    self.note(tr("A line has appeared below the patterns. Click it to add points"), false);
                }
                Act::Load(p, path) => {
                    self.send(Cmd::Stop);
                    self.recall.clear();
                    self.asked = Some((false, Instant::now()));
                    self.p = *p;
                    if self.p.parts.is_empty() {
                        self.p.add_part("Beat", 1);
                    }
                    self.sel = 0;
                    self.part = 0;
                    self.strip = Strip::Track(0);
                    self.cursor = 0.0;
                    self.song_mode = self.p.song_bars() > 0;
                    self.undo.clear();
                    self.redo.clear();
                    self.roll.selected.clear();
                    self.roll.center = true;
                    self.committed = self.p.clone();
                    // Восстановленный сеанс ещё нигде не сохранён: при выходе спросим.
                    let older = path.as_ref().is_some_and(|x| x.parent() == Some(&io::versions_dir()));
                    let restored = older || path.as_ref() == Some(&Self::autosave_path());
                    if let (false, Some(x)) = (restored, &path) {
                        self.remember(x);
                        // Файл могли переименовать: человек знает проект по имени файла.
                        if let Some(s) = x.file_stem() {
                            self.p.name = s.to_string_lossy().into();
                            self.committed = self.p.clone();
                        }
                    }
                    if self.tab == Tab::Notes {
                        self.open_tab(Tab::Notes);
                    }
                    // Сообщения о прежнем проекте к новому не относятся.
                    if self.stay.is_none() {
                        self.toast = None;
                    }
                    if older {
                        self.note(tr("An earlier version is open. Your files are unchanged until you save"), false);
                    }
                    (self.copied, self.copy_at) = (self.p.clone(), Instant::now());
                    self.saved = if restored { Project::default() } else { self.p.clone() };
                    self.path = path.filter(|_| !restored);
                    self.welcome = self.stay.is_some();
                    self.intro = self.stay.take().flatten();
                    self.load_samples();
                    self.shared.set_pos(0.0);
                    self.send(Cmd::Seek(0.0));
                    if !self.missing.is_empty() {
                        let m = t!("Sounds not found: {}", self.missing.join(", "));
                        self.note(m, true);
                    }
                }
            }
        }
        self.keep_choice();
    }

    /// Выбранное всегда существует, даже если проект только что стал другим.
    fn keep_choice(&mut self) {
        let id = |a: &Self| if let Strip::Group(g) = a.strip { a.p.groups.get(g).map(|g| g.id) } else { None };
        let chosen = id(self);
        self.p.tidy_groups();
        if let Strip::Group(_) = self.strip {
            self.strip = self.p.groups.iter().position(|g| Some(g.id) == chosen).map_or(Strip::Track(self.sel), Strip::Group);
        }
        self.sel = self.sel.min(self.p.tracks.len().saturating_sub(1));
        self.part = self.part.min(self.p.parts.len().saturating_sub(1));
        self.strip = match self.strip {
            Strip::Track(_) if self.p.tracks.is_empty() => Strip::Master,
            Strip::Track(i) => Strip::Track(i.min(self.p.tracks.len() - 1)),
            Strip::Bus(b) if b >= self.p.buses.len() => Strip::Master,
            s => s,
        };
    }

    pub fn fx_mut(&mut self, s: Strip) -> &mut Vec<Effect> {
        match s {
            Strip::Track(i) => &mut self.p.tracks[i].fx,
            Strip::Group(g) => &mut self.p.groups[g].fx,
            Strip::Bus(b) => &mut self.p.buses[b].fx,
            Strip::Master => &mut self.p.master_fx,
        }
    }

    pub fn strip_name(&self, s: Strip) -> String {
        tr(match s {
            Strip::Track(i) => &self.p.tracks[i].name,
            Strip::Group(g) => &self.p.groups[g].name,
            Strip::Bus(b) => &self.p.buses[b].name,
            Strip::Master => "Master",
        })
        .into()
    }

    /// Текущее значение ручки, 0..1.
    fn target_value(&self, t: Target) -> f32 {
        let track = |id: u32| self.p.tracks.iter().find(|x| x.id == id);
        match t {
            Target::TrackVol(id) => track(id).map_or(0.75, |x| x.vol),
            Target::TrackPan(id) => track(id).map_or(0.5, |x| x.pan * 0.5 + 0.5),
            Target::Inst(id, k) => track(id).map_or(0.5, |x| x.inst.kind.defs()[k].norm(x.inst.p[k])),
            Target::Chan(id, k) => track(id).map_or(0.5, |x| CHANNEL[k].norm(x.ch[k])),
            Target::Fx(u, k) => {
                let mut all = self.p.tracks.iter().flat_map(|x| &x.fx).chain(self.p.shared_fx());
                all.find(|f| f.uid == u).map_or(0.5, |f| f.kind.defs()[k].norm(f.p[k]))
            }
            Target::GroupVol(id) => self.p.groups.iter().find(|g| g.id == id).map_or(crate::groups::FLAT, |g| g.vol),
            Target::MasterVol => self.p.master_vol,
            Target::Tempo => 0.5,
            Target::Plug(id, k) => self.plug_value(id, k),
        }
    }

    pub fn target_name(&self, t: Target) -> (String, usize) {
        let track = |id: u32| self.p.tracks.iter().find(|x| x.id == id);
        match t {
            Target::TrackVol(id) => track(id).map_or(("?".into(), 0), |x| (t!("{}: volume", tr(&x.name)), x.color)),
            Target::TrackPan(id) => track(id).map_or(("?".into(), 0), |x| (t!("{}: pan", tr(&x.name)), x.color)),
            Target::Inst(id, k) => track(id).map_or(("?".into(), 0), |x| (format!("{}: {}", tr(&x.name), x.inst.kind.defs().get(k).map_or("", |d| tr(d.name))), x.color)),
            Target::Fx(u, k) => {
                for x in &self.p.tracks {
                    if let Some(f) = x.fx.iter().find(|f| f.uid == u) {
                        return (format!("{}: {}, {}", tr(&x.name), tr(f.kind.title()), tr(f.kind.defs()[k].name)), x.color);
                    }
                }
                let shared = self.p.groups.iter().map(|g| (&g.name, &g.fx, g.color)).chain(self.p.buses.iter().map(|b| (&b.name, &b.fx, 9)));
                for (name, fx, color) in shared {
                    if let Some(f) = fx.iter().find(|f| f.uid == u) {
                        return (format!("{}: {}, {}", tr(name), tr(f.kind.title()), tr(f.kind.defs()[k].name)), color);
                    }
                }
                let f = self.p.master_fx.iter().find(|f| f.uid == u);
                (f.map_or("?".into(), |f| format!("{}: {}, {}", tr("Master"), tr(f.kind.title()), tr(f.kind.defs()[k].name))), 9)
            }
            Target::Chan(id, k) => track(id).map_or(("?".into(), 0), |x| (format!("{}: {}", tr(&x.name), CHANNEL.get(k).map_or("", |d| tr(d.name))), x.color)),
            Target::GroupVol(id) => self.p.groups.iter().find(|g| g.id == id).map_or(("?".into(), 0), |g| (t!("{}: volume", tr(&g.name)), g.color)),
            Target::MasterVol => (tr("Master volume").into(), 9),
            Target::Tempo => (tr("Tempo").into(), 2),
            Target::Plug(id, k) => self.plug_target(id, k),
        }
    }

    fn commit(&mut self) {
        // Пустые списки нот не считаются изменением.
        for x in &mut self.p.parts {
            x.notes.retain(|_, v| !v.is_empty());
        }
        if self.p != self.committed {
            self.undo.push(std::mem::replace(&mut self.committed, self.p.clone()));
            if self.undo.len() > 300 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn do_undo(&mut self, back: bool) {
        self.commit();
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(x) = from.pop() {
            to.push(std::mem::replace(&mut self.p, x));
            self.committed = self.p.clone();
            self.roll.selected.clear();
            self.song.forget();
            // Сообщение говорило о том, чего уже нет.
            self.toast = None;
            self.load_samples();
            self.keep_choice();
        }
    }

    // ---------- Клавиатура ----------

    /// Поверх работы открыто окно: клавиши программы молчат.
    fn covered(&self) -> bool {
        self.welcome || self.mics.align.is_some() || self.shelf.open || self.naming.is_some() || self.ask.is_some() || self.job.is_some()
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let typing = ctx.egui_wants_keyboard_input() || self.rename.is_some();
        let events = ctx.input(|i| i.events.clone());
        for e in events {
            // Ctrl+C, X и V библиотека присылает отдельными событиями.
            let edit = match e {
                Event::Copy => Some(Key::C),
                Event::Cut => Some(Key::X),
                Event::Paste(_) => Some(Key::V),
                _ => None,
            };
            if let (Some(k), Tab::Notes) = (edit, self.tab) {
                if !(typing || self.covered()) {
                    if k != Key::V && !self.roll.selected.is_empty() {
                        // С пустым буфером обмена Windows событие вставки не приходит.
                        ctx.copy_text(format!("Taktonia notes: {}", self.roll.selected.len()));
                    }
                    self.roll_key(k, Modifiers::COMMAND);
                }
            }
            if let (Some(k), Tab::Song) = (edit, self.tab) {
                if !(typing || self.covered()) {
                    if k != Key::V && self.song.any() {
                        ctx.copy_text(format!("Taktonia blocks: {}", self.song.sel.len() + self.song.cuts.len()));
                    }
                    self.song_key(k, Modifiers::COMMAND);
                }
            }
            let Event::Key { key, physical_key, pressed, repeat, modifiers } = e else { continue };
            // Физическая клавиша: работает и в русской раскладке.
            let k = physical_key.unwrap_or(key);
            if !pressed {
                if let Some((id, note)) = self.keys.remove(&k) {
                    self.live_off(id, note);
                }
                continue;
            }
            if typing || self.covered() {
                continue;
            }
            if modifiers.command {
                match k {
                    Key::Z if modifiers.shift => self.do_undo(false),
                    Key::Z => self.do_undo(true),
                    Key::Y => self.do_undo(false),
                    Key::S => {
                        self.save(modifiers.shift);
                    }
                    Key::O => self.show_files(),
                    Key::B if modifiers.shift => self.bring_back(),
                    Key::N => self.guard(After::New),
                    Key::Equals | Key::Plus => self.zoom(ctx, 0.1),
                    Key::Minus => self.zoom(ctx, -0.1),
                    _ if self.pro_key(k, modifiers) => {}
                    _ if self.tab == Tab::Notes => self.roll_key(k, modifiers),
                    _ if self.tab == Tab::Song => self.song_key(k, modifiers),
                    _ => {}
                }
                continue;
            }
            if self.pro_key(k, modifiers) {
                continue;
            }
            match k {
                Key::Space if !repeat => self.toggle_play(),
                Key::F1 => self.open_tab(Tab::Beats),
                Key::F2 => self.open_tab(Tab::Notes),
                Key::F3 => self.open_tab(Tab::Sound),
                Key::F4 => self.open_tab(Tab::Song),
                Key::F5 => self.open_tab(Tab::Mixer),
                Key::Home => {
                    self.cursor = 0.0;
                    self.send(Cmd::Seek(0.0));
                    self.shared.set_pos(0.0);
                }
                Key::OpenBracket => self.octave = (self.octave - 1).max(-3),
                Key::CloseBracket => self.octave = (self.octave + 1).min(3),
                Key::Delete | Key::Backspace | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
                    if self.tab == Tab::Notes =>
                {
                    self.roll_key(k, modifiers)
                }
                Key::G if modifiers.alt && self.tab == Tab::Notes => self.roll_edit(notes::Edit::Slide),
                Key::Delete | Key::Backspace | Key::ArrowLeft | Key::ArrowRight if self.tab == Tab::Song => self.song_key(k, modifiers),
                Key::K if self.tab == Tab::Song && !repeat => self.song.knife = !self.song.knife,
                Key::Escape => {
                    self.roll.selected.clear();
                    self.song.forget();
                }
                _ => {
                    if let (Some(s), false, false) = (semitone(k), repeat, self.keys.contains_key(&k)) {
                        let base = self.p.tracks.get(self.sel).map_or(60, |t| t.inst.home_key()) as i32;
                        let note = (base + self.octave * 12 + s).clamp(0, 127) as u8;
                        let on = self.live_on(note, 0.8);
                        self.keys.insert(k, on);
                    }
                }
            }
        }
        // Окно потеряло фокус: отпускаем всё, чтобы ноты не залипали.
        if !ctx.input(|i| i.focused) && !self.keys.is_empty() && !self.testing {
            for (_, (id, n)) in std::mem::take(&mut self.keys) {
                self.live_off(id, n);
            }
        }
        while let Ok((key, vel)) = self.midi.rx.try_recv() {
            if vel > 0.0 {
                let on = self.live_on(key, vel);
                self.midi_held.insert(key, on);
            } else if let Some((id, n)) = self.midi_held.remove(&key) {
                self.live_off(id, n);
            }
        }
    }

    pub fn held(&self) -> Vec<u8> {
        self.keys.values().chain(self.midi_held.values()).map(|x| x.1).collect()
    }

    fn zoom(&mut self, ctx: &Context, d: f32) {
        self.set.zoom = ((self.set.zoom + d) * 10.0).round().clamp(7.0, 20.0) / 10.0;
        ctx.set_zoom_factor(self.set.zoom);
        self.save_settings();
        self.note(t!("Interface size: {}%", format!("{:.0}", self.set.zoom * 100.0)), false);
    }

    // ---------- Панели ----------

    fn top_bar(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            logo(ui.painter(), r, &th);
            // В узком окне прячем то, без чего можно обойтись.
            let narrow = ui.available_width() < 1130.0;
            let tiny = ui.available_width() < 990.0;
            if !narrow {
                ui.add_space(4.0);
                title(ui, "Taktonia", 15.0);
                ui.add_space(8.0);
            }
            let r = btn(ui, &th, "File", Look::Menu);
            hint(&r, "New track, open, save, export to MP3, WAV and MIDI");
            Popup::menu(&r).show(|ui| self.file_menu(ui));
            if icon_btn(ui, &th, Icon::Undo, 28.0, false, "Undo. Ctrl+Z").clicked() {
                self.do_undo(true);
            }
            // В самом узком окне шаг вперёд остаётся в меню «Файл» и на клавишах.
            if !tiny && icon_btn(ui, &th, Icon::Redo, 28.0, false, "Redo. Ctrl+Y").clicked() {
                self.do_undo(false);
            }
            ui.add_space(if tiny { 0.0 } else { 12.0 });
            let play = self.playing();
            if transport(ui, &th, Icon::Stop, 36.0, None, "Stop and return to the start").clicked() {
                self.cursor = self.zone_on().filter(|_| self.song_mode).map_or(0.0, |z| z.t as f64);
                self.stop();
            }
            if transport(ui, &th, Icon::Play, 52.0, play.then_some(th.lamp), "Play or stop. Space").clicked() {
                self.toggle_play();
            }
            if transport(ui, &th, Icon::Rec, 36.0, self.rec.then_some(th.bad), "Records what you play into the selected instrument").clicked() {
                if self.rec {
                    self.rec = false;
                } else {
                    self.set_song_mode(false);
                    self.rec = true;
                    if !self.playing() {
                        self.count_from(0.0);
                    }
                }
            }
            ui.add_space(4.0);
            let modes = [("Pattern", "Plays the open pattern in a loop"), ("Song", "Plays the whole track from start to end")];
            if let Some(i) = seg(ui, &th, self.song_mode as usize, &modes) {
                self.set_song_mode(i == 1);
            }
            ui.add_space(if tiny { 0.0 } else { 8.0 });
            self.display(ui);
            ui.add_space(if tiny { 0.0 } else { 4.0 });
            self.tempo(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_btn(ui, &th, Icon::Help, 28.0, self.help, "First steps and keyboard shortcuts").clicked() {
                    self.help = !self.help;
                }
                let r = icon_btn(ui, &th, Icon::Set, 28.0, false, "Language, theme and interface size");
                Popup::menu(&r).show(|ui| self.settings_menu(ui));
                if tiny {
                    return;
                }
                ui.add_space(8.0);
                if ui.available_width() > 116.0 {
                    let (r, resp) = ui.allocate_exact_size(vec2(104.0, 44.0), Sense::hover());
                    vu(ui.painter(), r.shrink2(vec2(2.0, 2.0)), self.needle, self.clip_lit(), false);
                    hint(&resp, "Loudness of the whole track. Peaks around 0 are fine, the red lamp means overload");
                }
                if ui.available_width() > 48.0 {
                    self.master_knob(ui);
                }
            });
        });
    }

    /// Дисплей: место в треке, темп и лад. Всё, что на пульте показывают цифрами.
    fn display(&mut self, ui: &mut Ui) {
        let th = self.th();
        let key = format!("{} {}", tr(NOTE_NAMES[self.p.root as usize]), tr(SCALES[self.p.scale].0));
        let kw = ui.painter().layout_no_wrap(key.clone(), font(15.0), th.text).size().x.clamp(70.0, 170.0);
        // В самом узком окне название лада уступает место темпу и значкам справа.
        let kw = kw.min((ui.available_width() - 490.0).max(38.0));
        let (r, _) = ui.allocate_exact_size(vec2(150.0 + kw + 24.0, 44.0), Sense::hover());
        let p = ui.painter().clone();
        p.rect(r, 5, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
        let cell = |x: f32, w: f32| Rect::from_min_size(pos2(r.left() + x, r.top()), vec2(w, r.height()));
        let head = |c: Rect, s: &str| {
            p.text(c.left_top() + vec2(12.0, 12.0), Align2::LEFT_CENTER, fit(&p, tr(s), font(10.5), c.width() - 14.0), font(10.5), th.mute);
        };
        p.vline(r.left() + 150.0, r.y_range().shrink(8.0), Stroke::new(1.0, th.line));
        let low = r.top() + 29.0;

        let pos = self.pos();
        let m = self.p.meter();
        let (bar, beat) = ((pos / m.bar() as f64) as u32 + 1, (pos / m.unit as f64) as u32 % m.count + 1);
        let sec = self.clock().sec(pos);
        let c = cell(0.0, 150.0);
        head(c, "Bar");
        p.text(pos2(c.left() + 84.0, c.top() + 12.0), Align2::LEFT_CENTER, tr("Time"), font(10.5), th.mute);
        digits(&p, pos2(c.left() + 12.0, low), &format!("{bar:03}.{beat}"), font(19.0), th.text);
        digits(&p, pos2(c.left() + 84.0, low + 1.0), &format!("{}:{:02}", sec as u32 / 60, sec as u32 % 60), font(15.0), th.dim);
        hint(&ui.interact(c, ui.scope_id().with("d-pos"), Sense::hover()), "Current bar, beat and time");
        // Размер такта: маленькая клавиша рядом со словом «Такт».
        let b = Rect::from_min_size(pos2(c.left() + 50.0, c.top() + 4.0), vec2(28.0, 16.0));
        let r = ui.interact(b, ui.scope_id().with("d-meter"), Sense::click());
        p.rect_filled(b, 3, if r.hovered() { mix(th.key, th.text, 0.12) } else { th.key });
        p.text(b.center(), Align2::CENTER_CENTER, m.name, font(11.0), if r.hovered() { th.text } else { th.dim });
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Time signature"));
        mark(ui.ctx(), "Time signature", b);
        hint(&r, "Time signature: how many beats are in a bar. 3/4 is a waltz, 6/8 rolls in threes");
        Popup::menu(&r).show(|ui| {
            ui.set_width(330.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            menu_head(ui, &th, "Time signature");
            let about = ["Pop, rap, phonk, electronic music", "Waltz: one strong beat, two light ones", "Two waves of three: ballads, fast piano"];
            for (k, (x, about)) in METERS.iter().zip(about).enumerate() {
                if row(ui, &th, None, x.name, tr(about), self.p.meter as usize == k).clicked() {
                    self.set_meter(k as u8);
                    ui.close();
                }
            }
        });

        let c = cell(150.0, kw + 24.0);
        let k = ui.interact(c, ui.scope_id().with("d-key"), Sense::click());
        head(c, "Key");
        p.text(pos2(c.left() + 12.0, low), Align2::LEFT_CENTER, fit(&p, &key, font(15.0), kw), font(15.0), th.text);
        k.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Key"));
        mark(ui.ctx(), "Key", c);
        hint(&k, "Key of the track: the set of notes that sound good together. Swing is here too");
        Popup::menu(&k).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.scale_menu(ui));
    }

    /// Темп: крупные цифры над шкалой, которая едет под янтарной риской, как шкала приёмника.
    fn tempo(&mut self, ui: &mut Ui) {
        let th = self.th();
        let (all, _) = ui.allocate_exact_size(vec2(246.0, 44.0), Sense::hover());
        let p = ui.painter().clone();
        p.rect(all, 5, th.well, Stroke::new(1.0, th.line), StrokeKind::Inside);
        let id = ui.scope_id().with("bpm");
        let set = |v: f32| (v.clamp(40.0, 240.0) * 10.0).round() / 10.0;

        // Крупные клавиши по краям: на них удобно попасть и мышью, и пальцем.
        for (k, x) in [(-1.0f32, all.left() + 3.0), (1.0, all.left() + 135.0)] {
            let b = Rect::from_min_size(pos2(x, all.top() + 3.0), vec2(28.0, 38.0));
            let name = if k < 0.0 { "Slower" } else { "Faster" };
            let r = ui.interact(b, id.with(name), Sense::click());
            let held = r.is_pointer_button_down_on();
            p.rect_filled(b, 4, if held { mix(th.key, th.text, 0.16) } else if r.hovered() { mix(th.key, th.text, 0.07) } else { th.key });
            let ink = if r.hovered() { th.text } else { th.dim };
            p.hline(Rangef::new(b.center().x - 5.0, b.center().x + 5.0), b.center().y, Stroke::new(1.5, ink));
            if k > 0.0 {
                p.vline(b.center().x, Rangef::new(b.center().y - 5.0, b.center().y + 5.0), Stroke::new(1.5, ink));
            }
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            mark(ui.ctx(), name, b);
            hint(&r, "One beat per minute slower or faster. Hold to keep going");
            // Удержание: сначала пауза, потом плавный ход.
            let t = if held { ui.input(|i| i.pointer.press_start_time().map_or(0.0, |t| i.time - t)) } else { 0.0 };
            if r.clicked() && ui.data(|d| d.get_temp::<bool>(id.with("run"))) != Some(true) {
                self.p.bpm = set((self.p.bpm + k).round());
            }
            if held {
                if t > 0.35 {
                    let v = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(self.p.bpm) + k * ui.input(|i| i.stable_dt.min(0.05)) * 14.0;
                    let v = v.clamp(40.0, 240.0);
                    ui.data_mut(|d| {
                        d.insert_temp(id, v);
                        d.insert_temp(id.with("run"), true);
                    });
                    self.p.bpm = set(v.round());
                }
                ui.ctx().request_repaint();
            } else if r.hovered() {
                ui.data_mut(|d| {
                    d.remove::<f32>(id);
                    d.remove::<bool>(id.with("run"));
                });
            }
        }

        let c = Rect::from_min_max(pos2(all.left() + 33.0, all.top() + 1.0), pos2(all.left() + 133.0, all.bottom() - 1.0));
        let r = ui.interact(c, id.with("dial"), Sense::click_and_drag());
        mark(ui.ctx(), "Tempo", c);
        hint(&r, "Tempo in beats per minute. Drag sideways or turn the wheel, double-click to type, right click for common tempos");
        if let Some(mut s) = self.typing_bpm.take() {
            let mut u = ui.new_child(UiBuilder::new().max_rect(c.shrink2(vec2(14.0, 8.0))));
            let e = u.add(TextEdit::singleline(&mut s).font(font(18.0)).align(Align2::CENTER_CENTER).desired_width(72.0));
            if !ui.data(|d| d.get_temp::<bool>(id.with("typed")).unwrap_or(false)) {
                e.request_focus();
                select_all(ui, e.id, &s);
                ui.data_mut(|d| d.insert_temp(id.with("typed"), true));
            } else if e.lost_focus() || !e.has_focus() {
                if let Ok(v) = s.trim().replace(',', ".").parse::<f32>() {
                    if v.is_finite() && !ui.input(|i| i.key_pressed(Key::Escape)) {
                        self.p.bpm = set(v);
                    }
                }
                ui.data_mut(|d| d.remove::<bool>(id.with("typed")));
                return;
            }
            self.typing_bpm = Some(s);
        } else {
            if r.dragged_by(PointerButton::Primary) {
                let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
                let v = ui.data(|d| d.get_temp::<f32>(id.with("d"))).unwrap_or(self.p.bpm) + r.drag_delta().x / 5.0 * fine;
                let v = v.clamp(40.0, 240.0);
                ui.data_mut(|d| d.insert_temp(id.with("d"), v));
                self.p.bpm = if fine < 1.0 { set(v) } else { v.round() };
            } else {
                ui.data_mut(|d| d.remove::<f32>(id.with("d")));
            }
            if r.hovered() || r.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            if r.hovered() {
                let s = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta).y);
                let sum = ui.data(|d| d.get_temp::<f32>(id.with("w"))).unwrap_or(0.0) + s / 25.0;
                self.p.bpm = set(self.p.bpm + sum.trunc());
                ui.data_mut(|d| d.insert_temp(id.with("w"), sum.fract()));
            }
            if r.double_clicked() {
                self.typing_bpm = Some(format!("{}", self.p.bpm));
            }
            let q = p.with_clip_rect(c);
            // Когда темп идёт по линии, дисплей показывает, какой он прямо сейчас.
            let live = Some(self.clock()).filter(|c| self.playing() && c.moves());
            let bpm = live.map_or(self.p.bpm, |c| c.bpm(self.pos()).round());
            let text = if bpm.fract() == 0.0 { format!("{bpm:.0}") } else { format!("{bpm:.1}") };
            // Число стоит ровно над риской, подпись висит справа и его не сдвигает.
            let w = digits_w(&q, &text, font(23.0));
            digits(&q, pos2(c.center().x - w / 2.0, c.top() + 15.0), &text, font(23.0), th.text);
            if bpm.fract() == 0.0 {
                q.text(pos2(c.center().x + w / 2.0 + 4.0, c.top() + 18.0), Align2::LEFT_CENTER, "BPM", font(9.5), th.mute);
            }
            // Шкала: длинная риска каждые десять ударов.
            let base = c.bottom() - 3.0;
            for k in (bpm - 11.0).floor() as i32..=(bpm + 11.0).ceil() as i32 {
                let x = c.center().x + (k as f32 - bpm) * 5.0;
                let far = 1.0 - ((x - c.center().x).abs() / 52.0).min(1.0);
                let h = if k % 10 == 0 { 9.0 } else if k % 5 == 0 { 6.5 } else { 4.0 };
                if (40..=240).contains(&k) {
                    q.vline(x, Rangef::new(base - h, base), Stroke::new(1.0, alpha(if k % 10 == 0 { th.text } else { th.mute }, 0.25 + 0.75 * far)));
                }
            }
            q.vline(c.center().x, Rangef::new(base - 11.0, base + 1.0), Stroke::new(2.0, th.lamp));
        }
        r.context_menu(|ui| self.tempo_menu(ui));

        // Клавиша Tap с лампой, которая мигает в такт.
        let b = Rect::from_min_size(pos2(all.left() + 168.0, all.top() + 3.0), vec2(42.0, 38.0));
        let r = ui.interact(b, id.with("tap"), Sense::click());
        let held = r.is_pointer_button_down_on();
        p.rect_filled(b, 4, if held { mix(th.key, th.text, 0.16) } else if r.hovered() { mix(th.key, th.text, 0.07) } else { th.key });
        let beat = self.pos() / self.p.meter().beat() as f64;
        let lit = if self.playing() { (1.0 - beat.fract() as f32 * 2.5).max(0.0) } else if held { 1.0 } else { 0.0 };
        p.rect_filled(Rect::from_center_size(b.center_top() + vec2(0.0, 9.0), vec2(16.0, 4.0)), 1, mix(mix(th.key, th.well, 0.7), th.lamp, lit));
        p.text(b.center() + vec2(0.0, 6.0), Align2::CENTER_CENTER, fit(&p, tr("Tap"), font(13.0), 38.0), font(13.0), if r.hovered() { th.text } else { th.dim });
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Tap"));
        mark(ui.ctx(), "Tap", b);
        hint(&r, "Press in rhythm and the tempo follows");
        if r.clicked() {
            self.tap();
        }

        let b = Rect::from_min_size(pos2(all.left() + 213.0, all.top() + 3.0), vec2(30.0, 38.0));
        let r = ui.interact(b, id.with("click"), Sense::click());
        if self.metronome || r.hovered() {
            p.rect_filled(b, 4, if self.metronome { th.key } else { mix(th.well, th.key, 0.6) });
        }
        icon(&p, Icon::Beat, b.center(), if self.metronome || r.hovered() { th.text } else { th.dim });
        if self.metronome {
            p.hline(b.x_range().shrink(8.0), b.bottom() - 3.0, Stroke::new(2.0, th.lamp));
        }
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, self.metronome, "Metronome"));
        mark(ui.ctx(), "Metronome", b);
        hint(&r, "Metronome: clicks on every beat");
        if r.clicked() {
            self.metronome = !self.metronome;
            self.send(Cmd::Metronome(self.metronome));
        }
    }

    /// Привычные темпы: новичку проще выбрать музыку, чем число.
    fn tempo_menu(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.set_width(220.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        for (name, v) in [("Ballad", 70.0), ("Lo-fi", 80.0), ("Hip-hop", 92.0), ("Pop", 112.0), ("House", 124.0), ("Trap", 140.0), ("Drum and bass", 174.0)] {
            if row(ui, &th, None, name, &format!("{v:.0}"), self.p.bpm == v).clicked() {
                self.p.bpm = v;
                ui.close();
            }
        }
        ui.separator();
        if item(ui, "Half tempo") {
            self.p.bpm = (self.p.bpm / 2.0).max(40.0);
            ui.close();
        }
        if item(ui, "Double tempo") {
            self.p.bpm = (self.p.bpm * 2.0).min(240.0);
            ui.close();
        }
        if item(ui, "Type a number") {
            self.typing_bpm = Some(format!("{}", self.p.bpm));
            ui.close();
        }
        ui.separator();
        if item(ui, "Tempo line") {
            self.acts.push(Act::Automate(Target::Tempo));
            ui.close();
        }
        if item(ui, "Slow down the ending") {
            self.slow_ending();
            ui.close();
        }
    }

    fn master_knob(&mut self, ui: &mut Ui) {
        let th = self.th();
        let (r, resp) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click_and_drag());
        let v = &mut self.p.master_vol;
        if resp.dragged() {
            let d = resp.drag_delta();
            *v = (*v + (d.x * 0.35 - d.y) / 170.0).clamp(0.0, 1.0);
        }
        if resp.double_clicked() {
            *v = 0.8;
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        let v = *v;
        cap(ui.painter(), &th, r.center(), 20.0, v, 0.0, 11, resp.hovered() || resp.dragged());
        hint(&resp, t!("Master volume: {} dB. Drag up or down", mixer::db_text(v)));
    }

    pub fn clip_lit(&self) -> bool {
        self.clip_at.is_some_and(|t| t.elapsed() < Duration::from_millis(1200))
    }

    /// Стрелка: средняя громкость с той же ленивостью, что у настоящего индикатора (около 0,3 с).
    fn move_needle(&mut self, dt: f32) {
        let sum: f32 = if self.playing() || self.master_m[0] > 1e-3 {
            self.shared.scope.iter().map(|x| f32::from_bits(x.load(Relaxed)).abs()).sum::<f32>() / SCOPE as f32
        } else {
            0.0
        };
        // Ноль шкалы стоит на -13 дБ средней громкости: обычный трек держится у нуля.
        let db = 20.0 * (sum * 1.11).max(1e-6).log10() + 13.0;
        let want = 10f32.powf((db - 3.0) / 20.0).min(1.1);
        self.needle += (want - self.needle) * (1.0 - (-dt / 0.09).exp());
        if self.master_m[0].max(self.master_m[1]) > 0.985 {
            self.clip_at = Some(Instant::now());
        }
    }

    fn settings_menu(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.set_width(250.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        menu_head(ui, &th, "Language");
        self.lang_rows(ui);
        if item(ui, "Add a language") {
            if let Err(e) = lang::template() {
                self.note(e, true);
            }
            ui.close();
        }
        ui.separator();
        menu_head(ui, &th, "Theme");
        if let Some(i) = seg(ui, &th, !self.set.dark as usize, &[("Graphite", "Dark console"), ("Aluminium", "Light console")]) {
            self.set.dark = i == 0;
            apply(ui.ctx(), self.set.dark);
            self.save_settings();
        }
        ui.add_space(4.0);
        menu_head(ui, &th, "Interface size");
        let sizes = [0.8, 1.0, 1.2, 1.5];
        let now = sizes.iter().position(|z| (z - self.set.zoom).abs() < 0.01).unwrap_or(9);
        let tip = "Ctrl with + or - changes it in smaller steps";
        if let Some(i) = seg(ui, &th, now, &[("80%", tip), ("100%", tip), ("120%", tip), ("150%", tip)]) {
            let ctx = ui.ctx().clone();
            self.zoom(&ctx, sizes[i] - self.set.zoom);
        }
        ui.separator();
        menu_head(ui, &th, "Start screen");
        self.start_rows(ui);
        ui.separator();
        if item(ui, "About the sounds") {
            self.credits = true;
            ui.close();
        }
    }

    pub fn lang_rows(&mut self, ui: &mut Ui) {
        for l in lang::all() {
            if choice(ui, &self.th(), &l.name, lang::now().code == l.code) {
                self.set_lang(&l.code);
            }
        }
    }

    pub fn set_lang(&mut self, code: &str) {
        lang::set(code);
        self.set.lang = code.into();
        self.save_settings();
    }
    fn tap(&mut self) {
        let now = Instant::now();
        if self.taps.last().is_some_and(|t| now - *t > Duration::from_secs(2)) {
            self.taps.clear();
        }
        self.taps.push(now);
        if self.taps.len() > 8 {
            self.taps.remove(0);
        }
        if self.taps.len() >= 3 {
            let span = (now - self.taps[0]).as_secs_f32() / (self.taps.len() - 1) as f32;
            self.p.bpm = (60.0 / span).round().clamp(40.0, 240.0);
        }
    }

    fn scale_menu(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.set_width(330.0);
        menu_head(ui, &th, "Root note");
        let row = |a: usize, b: usize| NOTE_NAMES[a..b].iter().map(|n| (*n, "The main note of the track")).collect::<Vec<_>>();
        for (a, b) in [(0, 6), (6, 12)] {
            if let Some(i) = seg(ui, &th, (self.p.root as usize).wrapping_sub(a), &row(a, b)) {
                self.p.root = (a + i) as u8;
            }
        }
        menu_head(ui, &th, "Scale");
        const ABOUT: [&str; 9] = [
            "sad, serious", "bright, joyful", "simple and safe", "light, folk", "eastern, dramatic", "jazz, lo-fi", "dark, trap",
            "blues and rock", "all twelve notes",
        ];
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, (n, _)) in SCALES.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
            if self.p.scale == i || resp.hovered() {
                ui.painter().rect_filled(r, 4, if self.p.scale == i { th.key } else { mix(th.card, th.key, 0.5) });
            }
            ui.painter().text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, tr(n), font(13.5), th.text);
            ui.painter().text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, tr(ABOUT[i]), font(12.0), th.mute);
            mark(ui.ctx(), n, r);
            if resp.clicked() {
                self.p.scale = i;
            }
        }
        ui.add_space(8.0);
        menu_head(ui, &th, "Swing: every second hit comes a little late");
        ui.spacing_mut().slider_width = 310.0;
        ui.add(Slider::new(&mut self.p.swing, 0.0..=1.0).show_value(false));
    }

    fn tab_bar(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (t, name, tip) in TABS {
                let on_ = self.tab == t;
                let g = ui.painter().layout_no_wrap(tr(name).into(), font(14.5), th.text);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 28.0, ui.max_rect().height()), Sense::click());
                let ink = if on_ || resp.hovered() { th.text } else { th.dim };
                if on_ {
                    ui.painter().hline(r.x_range().shrink(14.0), r.bottom() - 1.0, Stroke::new(2.0, th.text));
                }
                ui.painter().galley_with_override_text_color(r.center() - g.size() / 2.0, g, ink);
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on_, name));
                mark(ui.ctx(), name, r);
                hint(&resp, tip);
                if resp.clicked() {
                    self.open_tab(t);
                }
            }
            // Переключатель режима всегда в одном и том же месте справа.
            let sw = self.switch_w(ui);
            let bar = ui.max_rect();
            let mut side = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(bar.right() - sw, bar.top()), bar.max)).layout(Layout::right_to_left(Align::Center)));
            self.mode_switch(&mut side);
            if matches!(self.tab, Tab::Beats | Tab::Notes) {
                ui.add_space(16.0);
                let (r, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
                ui.painter().rect_filled(r, 0, th.line);
                ui.add_space(16.0);
                label(ui, "Patterns", 13.0, th.mute);
                ui.add_space(8.0);
                let room = (ui.available_width() - sw - 12.0).max(60.0);
                ScrollArea::horizontal().id_salt("parts").max_width(room).show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for i in 0..self.p.parts.len() {
                            self.part_chip(ui, i);
                        }
                        if icon_btn(ui, &th, Icon::Plus, 28.0, false, "New pattern: another beat, a hook or an ending").clicked() {
                            self.acts.push(Act::AddPart);
                        }
                    });
                });
            }
        });
    }
    pub fn open_tab(&mut self, t: Tab) {
        // В «Нотах» нужен мелодический инструмент: лучше тот, где уже есть ноты.
        if t == Tab::Notes && self.p.tracks.get(self.sel).is_some_and(|x| x.inst.kind == InstKind::Drum) {
            let tonal = |i: &usize| self.p.tracks[*i].inst.kind != InstKind::Drum;
            let full = |i: &usize| self.p.parts[self.part].notes.get(&self.p.tracks[*i].id).is_some_and(|v| !v.is_empty());
            let all: Vec<usize> = (0..self.p.tracks.len()).filter(tonal).collect();
            let tune = |i: &usize| full(i) && !catalog::is_sample(&self.p.tracks[*i].inst.sample);
            let back = || all.iter().rev().copied();
            // В пустом паттерне берём инструмент, а не дорожку с голосом.
            let plays = |i: &usize| crate::chords::tonal(&self.p.tracks[*i]);
            if let Some(i) = back().find(tune).or_else(|| back().find(full)).or_else(|| back().find(plays)).or(all.last().copied()) {
                self.pick_track(i);
            }
        }
        self.tab = t;
    }

    fn part_chip(&mut self, ui: &mut Ui, i: usize) {
        let th = self.th();
        let (name, color, on_) = (tr(&self.p.parts[i].name).to_string(), col(self.p.parts[i].color), self.part == i);
        let g = ui.painter().layout_no_wrap(name.clone(), font(13.5), th.text);
        let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 34.0, CTL), Sense::click());
        if on_ || resp.hovered() {
            ui.painter().rect(r, 5, if on_ { th.key } else { th.card }, Stroke::new(1.0, if on_ { mix(th.key, th.text, 0.12) } else { th.line }), StrokeKind::Inside);
        }
        ui.painter().rect_filled(Rect::from_center_size(r.left_center() + vec2(13.0, 0.0), vec2(6.0, 12.0)), 1, color);
        let ink = if on_ || resp.hovered() { th.text } else { th.dim };
        ui.painter().galley_with_override_text_color(pos2(r.left() + 23.0, r.center().y - g.size().y / 2.0), g, ink);
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on_, &name));
        mark(ui.ctx(), &format!("pattern {i}"), r);
        hint(&resp, "Click opens the pattern, right click shows actions");
        if resp.clicked() {
            self.pick_part(i);
        }
        if resp.double_clicked() {
            self.rename = Some((Named::Part(i), name));
        }
        resp.context_menu(|ui| self.part_menu(ui, i));
    }

    pub fn part_menu(&mut self, ui: &mut Ui, i: usize) {
        ui.set_width(220.0);
        if item(ui, "Rename") {
            self.rename = Some((Named::Part(i), tr(&self.p.parts[i].name).into()));
            ui.close();
        }
        if item(ui, "Duplicate") {
            self.acts.push(Act::DupPart(i));
            ui.close();
        }
        Self::color_row(ui, &mut self.p.parts[i].color);
        ui.separator();
        if item(ui, "Delete") {
            self.acts.push(Act::DelPart(i));
            ui.close();
        }
    }

    pub fn color_row(ui: &mut Ui, c: &mut usize) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(8.0);
            for k in 0..COLORS.len() {
                let (r, resp) = ui.allocate_exact_size(vec2(18.0, 24.0), Sense::click());
                let on_ = *c % COLORS.len() == k;
                let b = Rect::from_center_size(r.center(), if resp.hovered() || on_ { vec2(14.0, 18.0) } else { vec2(12.0, 14.0) });
                ui.painter().rect_filled(b, 2, col(k));
                if on_ {
                    ui.painter().hline(b.x_range(), r.bottom(), Stroke::new(1.5, ui.visuals().text_color()));
                }
                if resp.clicked() {
                    *c = k;
                    ui.close();
                }
            }
        });
    }

    pub fn track_menu(&mut self, ui: &mut Ui, i: usize) {
        ui.set_width(250.0);
        if item(ui, "Rename") {
            self.rename = Some((Named::Track(i), tr(&self.p.tracks[i].name).into()));
            ui.close();
        }
        if item(ui, "Edit sound") {
            self.pick_track(i);
            self.tab = Tab::Sound;
            ui.close();
        }
        if item(ui, "Duplicate") {
            self.acts.push(Act::DupTrack(i));
            ui.close();
        }
        if item(ui, "Move up") {
            self.acts.push(Act::MoveTrack(i, -1));
            ui.close();
        }
        if item(ui, "Move down") {
            self.acts.push(Act::MoveTrack(i, 1));
            ui.close();
        }
        if self.is_voice(i) {
            let shown = self.song.unfold == Some(self.p.tracks[i].id);
            if item(ui, if shown { "Hide takes" } else { "Show takes" }) {
                self.show_takes(i);
                ui.close();
            }
        }
        if !self.p.tracks[i].cuts.is_empty() && item(ui, "Turn into notes") {
            self.voice_to_notes(i);
            ui.close();
        }
        Self::color_row(ui, &mut self.p.tracks[i].color);
        ui.separator();
        self.mix_rows(ui, i);
        ui.separator();
        if item(ui, "Clear notes in this pattern") {
            let id = self.p.tracks[i].id;
            self.p.parts[self.part].notes.remove(&id);
            ui.close();
        }
        if item(ui, "Delete track") {
            self.acts.push(Act::DelTrack(i));
            ui.close();
        }
    }

    pub fn add_button(&mut self, ui: &mut Ui) {
        let th = self.th();
        let r = btn(ui, &th, "Add instrument", Look::Menu);
        hint(&r, "Pianos, guitars, brass, strings, drums, synthesizers or your own sound");
        Popup::menu(&r).show(|ui| self.add_menu(ui));
    }

    /// Меню «Add instrument».
    pub fn add_menu(&mut self, ui: &mut Ui) {
        let th = self.th();
        ui.set_width(216.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        for k in 0..catalog::PAGES {
            let (name, about, icon) = catalog::page(k);
            let r = row(ui, &th, Some(icon), name, "", false);
            hint(&r, about);
            ui.painter().text(r.rect.right_center() - vec2(12.0, 0.0), Align2::CENTER_CENTER, "›", font(16.0), th.dim);
            eframe::egui::containers::menu::SubMenu::default().show(ui, &r, |ui| {
                ui.set_width(240.0);
                ScrollArea::vertical().max_height(440.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    self.page_rows(ui, k, None);
                });
            });
        }
    }

    /// Табличка дорожки: метка цвета, знак инструмента, имя, «M», «S» и уровень.
    pub fn track_head(&mut self, ui: &mut Ui, i: usize, rect: Rect) {
        let th = self.th();
        let r = ui.interact(rect, ui.scope_id().with(("head", i)), Sense::click());
        let t = &self.p.tracks[i];
        let p = ui.painter_at(rect);
        plaque(&p, &th, rect, col(t.color), self.sel == i, r.hovered());
        // Дорожку могла заглушить и её группа.
        let quiet = t.mute || self.p.group_at(t).is_some_and(|g| self.p.groups[g].mute);
        if !self.snow(&p, i, rect.left_center() + vec2(24.0, 0.0)) {
            pic(&p, catalog::pic(&t.inst), rect.left_center() + vec2(24.0, 0.0), 8.0, if quiet { alpha(th.mute, 0.6) } else { th.dim });
        }
        let name = fit(&p, tr(&t.name), font(13.5), rect.width() - 104.0);
        p.text(rect.left_center() + vec2(42.0, 0.0), Align2::LEFT_CENTER, name, font(13.5), if quiet { th.mute } else { th.text });
        let lv = self.meters.get(i).copied().unwrap_or(0.0).min(1.0).sqrt();
        if lv > 0.02 {
            p.hline(Rangef::new(rect.left() + 42.0, rect.left() + 42.0 + (rect.width() - 104.0) * lv), rect.bottom() - 4.0, Stroke::new(1.5, if lv > 0.97 { th.bad } else { th.dim }));
        }
        let (mute, solo) = (t.mute, t.solo);
        mark(ui.ctx(), &format!("track {i}"), Rect::from_min_size(rect.min, vec2(rect.width() - 60.0, rect.height())));
        hint(&r, "Click selects the track and plays it, right click shows actions");
        if r.clicked() {
            self.pick_track(i);
            let k = self.p.tracks[i].inst.home_key();
            self.preview(i, k, 0.85);
        }
        if r.double_clicked() {
            self.rename = Some((Named::Track(i), tr(&self.p.tracks[i].name).into()));
        }
        r.context_menu(|ui| self.track_menu(ui, i));
        let b = |k: f32| Rect::from_center_size(rect.right_center() - vec2(17.0 + k * 24.0, 0.0), vec2(21.0, 21.0));
        if mini(ui, &th, b(1.0), ui.scope_id().with(("m", i)), "M", mute.then_some(th.bad), "Mute: silences this track") {
            self.p.tracks[i].mute = !mute;
        }
        if mini(ui, &th, b(0.0), ui.scope_id().with(("s", i)), "S", solo.then_some(th.lamp), "Solo: only this track is heard") {
            self.p.tracks[i].solo = !solo;
        }
    }
    /// Список дорожек слева для «Нот» и «Звука».
    fn side(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().id_salt("side").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for i in 0..self.p.tracks.len() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
                self.track_head(ui, i, rect);
            }
            self.add_button(ui);
            if self.tab == Tab::Notes {
                self.hum_button(ui);
            }
        });
    }

    fn bottom(&mut self, ui: &mut Ui) {
        let th = self.th();
        let (mut fix, mut back) = (false, false);
        ui.horizontal_centered(|ui| {
            if let Some(e) = self.audio_err.clone() {
                label(ui, &e, 12.5, th.bad);
                fix = btn(ui, &th, "Try again", Look::Key).clicked();
            } else if let Some((t, at, bad)) = self.toast.clone().filter(|t| t.1.elapsed() < Duration::from_secs(if t.2 { 9 } else { 5 })) {
                let _ = at;
                label(ui, &t, 12.5, if bad { th.bad } else { th.good });
            } else if !self.hint.is_empty() {
                label(ui, &self.hint.clone(), 12.5, th.dim);
            } else {
                label(ui, "Point at any control to see what it does", 12.5, th.mute);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.recall.phrase().len() >= 4 && self.toast.as_ref().is_none_or(|t| t.1.elapsed() > Duration::from_secs(1)) {
                    let name = "Bring back what I played";
                    let r = btn_h(ui, &th, tr(name), name, Look::Key, 22.0);
                    hint(&r, "Taktonia remembers the last minute you played on the keys, even without recording. Ctrl+Shift+B");
                    back = r.clicked();
                    ui.add_space(8.0);
                }
                let load = f32::from_bits(self.shared.load.load(Relaxed));
                let c = if load > 0.7 { th.bad } else { th.mute };
                label(ui, &t!("CPU {}%", format!("{:.0}", load * 100.0)), 12.0, c);
                self.cool_button(ui);
                if !self.midi.names.is_empty() {
                    label(ui, &format!("MIDI: {}", self.midi.names.join(", ")), 12.0, th.dim);
                }
            });
        });
        if back {
            self.bring_back();
        }
        if fix {
            self.connect();
        }
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &Context, raw: &mut RawInput) {
        if let Some(mut d) = self.drive.take() {
            d.step(self, ctx, raw);
            self.drive = Some(d);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let th = self.th();
        let hint = ctx.data_mut(|d| d.remove_temp::<String>(Id::unique("hint"))).unwrap_or_default();
        if hint != self.hint {
            self.hint = hint;
            ctx.request_repaint();
        }
        if self.out.as_ref().is_some_and(|o| o.broken.load(Relaxed)) {
            // Наушники выдернули: переходим на новое устройство сами.
            self.connect();
            if self.audio_err.is_none() {
                self.note(tr("Audio moved to another device"), false);
            }
        }
        self.shortcuts(&ctx);
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            self.drop_file(f.path());
        }
        for i in 0..MAX_METERS {
            let now = [Shared::take(&self.shared.meters[i]), Shared::take(&self.shared.right[i])];
            let old = self.pro.lr[i];
            self.pro.lr[i] = [now[0].max(old[0] * 0.86), now[1].max(old[1] * 0.86)];
            self.meters[i] = self.pro.lr[i][0].max(self.pro.lr[i][1]);
        }
        for i in 0..BUSES {
            self.pro.bus[i] = Shared::take(&self.shared.buses[i]).max(self.pro.bus[i] * 0.86);
        }
        for i in 0..GROUPS {
            self.pro.group[i] = Shared::take(&self.shared.groups[i]).max(self.pro.group[i] * 0.86);
        }
        for i in 0..2 {
            let now = Shared::take(&self.shared.master[i]);
            self.master_m[i] = now.max(self.master_m[i] * 0.86);
        }
        self.move_needle(ctx.input(|i| i.stable_dt).min(0.1));
        self.follow_song();

        let flat = |x: i8, y: i8| Frame::new().fill(th.panel).inner_margin(Margin::symmetric(x, y));
        Panel::top("top").exact_size(60.0).frame(flat(12, 8)).show(ui, |ui| self.top_bar(ui));
        let adv = self.set.advanced;
        Panel::top("tabs").exact_size(40.0).frame(flat(12, 0)).show(ui, |ui| if adv { self.pro_bar(ui) } else { self.tab_bar(ui) });
        Panel::bottom("hints").exact_size(28.0).frame(flat(12, 2)).show(ui, |ui| self.bottom(ui));
        if self.help {
            Panel::right("help").exact_size(312.0).frame(flat(16, 16)).show(ui, |ui| self.help_panel(ui));
        }
        if !adv && matches!(self.tab, Tab::Notes | Tab::Sound) {
            Panel::left("side").exact_size(232.0).frame(Frame::new().fill(th.panel).inner_margin(Margin { left: 12, right: 0, top: 12, bottom: 8 })).show_separator_line(false).show(ui, |ui| self.side(ui));
        }
        let margin = if adv { Margin { left: 6, right: 6, top: 6, bottom: 4 } } else { Margin { left: 12, right: 12, top: 12, bottom: 8 } };
        CentralPanel::default().frame(Frame::new().fill(th.panel).inner_margin(margin)).show(ui, |ui| match self.tab {
            _ if adv => self.workspace(ui),
            Tab::Beats => self.beats_tab(ui),
            Tab::Notes => self.notes_tab(ui),
            Tab::Sound => self.sound_tab(ui),
            Tab::Song => self.song_tab(ui),
            Tab::Mixer => self.mixer_tab(ui),
        });
        self.dialogs(&ctx);
        self.mic_frame(&ctx);
        self.run_acts();

        let now = Instant::now();
        for (_, id, key) in self.offs.extract_if(.., |o| o.0 <= now).collect::<Vec<_>>() {
            self.send(Cmd::NoteOff(id, key));
        }
        self.check_tour();
        self.plug_frame(&ctx);
        self.sync_audio();
        self.freeze_frame();
        if let Some(id) = self.plugs.show.take() {
            self.open_plug(id);
        }
        self.play_later();
        if !ctx.input(|i| i.pointer.any_down()) {
            self.commit();
        }
        self.autosave();
        if ctx.input(|i| i.viewport().close_requested()) && !self.force_exit && self.dirty() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.ask = Some(After::Exit);
        }
        if self.force_exit {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let live = self.playing() || self.freezing() || self.mic.is_some() || self.job.is_some() || self.master_m[0] > 1e-3 || self.needle > 2e-3 || !self.offs.is_empty();
        if live || self.testing {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.close_plugs();
    }
}

impl App {
    fn drop_file(&mut self, p: &Path) {
        match p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
            Some(e) if io::SOUNDS.contains(&e) => self.import_wav(p, None),
            Some("vst3") => {
                self.add_plug_dir(p.to_path_buf());
                self.note(tr("Checking the plugin. It will appear in the Plugins list"), false);
            }
            Some("mid" | "midi" | "takt") => {
                self.pending = Some(p.to_path_buf());
                self.guard(After::File);
            }
            _ => self.note(tr("Drop a sound, a MIDI file or a .takt project here"), true),
        }
    }

    fn check_tour(&mut self) {
        // Ноты готовой пьесы человек ещё не писал сам.
        if self.p == self.saved {
            return;
        }
        let notes = |k: bool| {
            self.p.parts.iter().any(|x| {
                self.p.tracks.iter().any(|t| (t.inst.kind == InstKind::Drum) == k && x.notes.get(&t.id).is_some_and(|n| n.len() >= 4))
            })
        };
        self.done[1] |= notes(true);
        self.done[2] |= notes(false);
        self.done[3] |= self.p.song_bars() >= 8;
        if self.done.iter().all(|d| *d) && !self.set.tour_done {
            self.set.tour_done = true;
            self.save_settings();
            self.note(tr("All first steps are done"), false);
        }
    }

    /// Запускает долгую работу в отдельном потоке.
    pub fn spawn(&mut self, title: &'static str, f: impl FnOnce(Snapshot, &AtomicU32, &AtomicBool) -> Done + Send + 'static) {
        let (tx, rx) = channel();
        let (progress, cancel) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let rack = self.offline_rack();
        let (a, b, s) = (progress.clone(), cancel.clone(), self.snapshot().with(&rack));
        drop(rack);
        std::thread::spawn(move || {
            // Инструменты могли ещё не загрузиться: здесь можно и подождать.
            let s = Snapshot::whole((*s.project).clone(), s.bank.clone()).with(&s.plugs);
            let _ = tx.send(f(s, &a, &b));
        });
        self.job = Some(Job { title, progress, cancel, rx });
    }
}

pub fn run(open: Option<PathBuf>, script: Option<PathBuf>) -> eframe::Result {
    let mut viewport = ViewportBuilder::default().with_title("Taktonia").with_inner_size([1360.0, 820.0]).with_min_inner_size([980.0, 600.0]).with_icon(app_icon());
    if script.is_some() {
        crate::QUIET.store(true, std::sync::atomic::Ordering::Relaxed);
        viewport = viewport.with_position([-9000.0, 0.0]).with_active(false).with_taskbar(false);
    }
    let opts = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("Taktonia", opts, Box::new(|cc| Ok(Box::new(App::new(cc, open, script)))))
}

/// Знак программы точками: шкала и янтарная стрелка на графитовой пластине.
pub fn app_icon() -> IconData {
    let n = 256usize;
    let mut rgba = vec![0u8; n * n * 4];
    let s = n as f32;
    let seg = |p: Vec2, a: Vec2, b: Vec2, w: f32| {
        let k = ((p - a).dot(b - a) / (b - a).length_sq()).clamp(0.0, 1.0);
        (w - (p - (a + (b - a) * k)).length() + 0.5).clamp(0.0, 1.0)
    };
    let axis = vec2(s * 0.5, s * 0.74);
    let dir = |k: f32| {
        let a = (k - 0.5) * 2.0;
        vec2(a.sin(), -a.cos())
    };
    for y in 0..n {
        for x in 0..n {
            let p = vec2(x as f32 + 0.5, y as f32 + 0.5);
            // Пластина со скруглёнными углами.
            let q = (p - vec2(s, s) * 0.5).abs() - vec2(s, s) * (0.5 - 0.2);
            let edge = vec2(q.x.max(0.0), q.y.max(0.0)).length() + q.x.max(q.y).min(0.0) - s * 0.2 + s * 0.01;
            let mut c = mix(Color32::from_rgb(52, 52, 56), Color32::from_rgb(28, 28, 30), y as f32 / s);
            for i in 0..5 {
                let d = dir(i as f32 / 4.0) * s;
                c = mix(c, GRAPHITE.text, seg(p, axis + d * 0.40, axis + d * 0.52, s * 0.018));
            }
            c = mix(c, GRAPHITE.lamp, seg(p, axis, axis + dir(0.66) * s * 0.5, s * 0.022));
            c = mix(c, GRAPHITE.text, seg(p, axis, axis + vec2(0.01, 0.0), s * 0.055));
            let i = (y * n + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[c.r(), c.g(), c.b(), ((0.5 - edge).clamp(0.0, 1.0) * 255.0) as u8]);
        }
    }
    IconData { rgba, width: n as u32, height: n as u32 }
}