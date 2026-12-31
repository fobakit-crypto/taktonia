//! Плагины VST3: загрузка, звук, ручки, настройки и поиск по компьютеру.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_BAD_EXE_FORMAT, ERROR_MOD_NOT_FOUND, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
use windows::core::{PCWSTR, s};

use crate::engine::BLK;
use crate::host::*;
use crate::vst3::*;

/// Плагины проекта по номеру дорожки или эффекта.
pub type Rack = HashMap<u32, Arc<Plug>>;

// ---------- То, что лежит в проекте ----------

/// Настройки плагина. Что внутри, знает только он сам. В файле проекта это строка base64.
#[derive(Clone, Default)]
pub struct Blob(Arc<Vec<u8>>);

impl Blob {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl PartialEq for Blob {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0) || self.0 == o.0
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode(d: &[u8]) -> String {
    let mut s = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            s.push(if k <= c.len() { B64[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

fn decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut n, mut bits) = (0u32, 0);
    for c in s.bytes().take_while(|c| *c != b'=') {
        n = n << 6 | B64.iter().position(|x| *x == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    Some(out)
}

impl Serialize for Blob {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Blob {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Испорченные настройки не повод терять весь проект: плагин откроется со своими обычными.
        Ok(Self(Arc::new(decode(&String::deserialize(d)?).unwrap_or_default())))
    }
}

/// Плагин, который стоит в проекте.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Vst {
    pub path: String,
    pub cid: String,
    pub name: String,
    #[serde(default)]
    pub maker: String,
    #[serde(default)]
    pub state: Blob,
}

impl Vst {
    pub fn same(&self, o: &Vst) -> bool {
        self.path == o.path && self.cid == o.cid
    }
}

// ---------- Файл плагина ----------

pub const BITS: &str = "This is a 32-bit plugin. Taktonia needs the 64-bit version";
pub const LACKS: &str = "The plugin file is there, but something it needs is missing. Installing it again usually helps";
pub const GONE: &str = "The plugin file is not on this computer";
pub const BROKEN: &str = "The plugin does not open";

struct Module {
    factory: Com<FactoryV>,
    /// Какая версия таблицы у этого файла: 1, 2 или 3.
    level: u8,
}

/// Открытые файлы. Они остаются в памяти до выхода: плагины не любят, когда их выгружают.
static MODULES: Mutex<Vec<(PathBuf, &'static Module)>> = Mutex::new(vec![]);

/// У плагина в виде папки сама программа лежит внутри.
fn dll(p: &Path) -> PathBuf {
    match p.file_name() {
        Some(n) if p.is_dir() => p.join("Contents").join("x86_64-win").join(n),
        _ => p.to_path_buf(),
    }
}

fn module(path: &Path) -> Result<&'static Module, &'static str> {
    let file = dll(path);
    let mut all = MODULES.lock().map_err(|_| BROKEN)?;
    if let Some(m) = all.iter().find(|m| m.0 == file) {
        return Ok(m.1);
    }
    if !file.exists() {
        let old = path.is_dir() && path.join("Contents").join("x86-win").is_dir();
        return Err(if old { BITS } else { GONE });
    }
    let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let h: HMODULE = LoadLibraryExW(PCWSTR(name.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH).map_err(|e| match e.code() {
            c if c == ERROR_BAD_EXE_FORMAT.to_hresult() => BITS,
            c if c == ERROR_MOD_NOT_FOUND.to_hresult() => LACKS,
            _ => BROKEN,
        })?;
        if let Some(f) = GetProcAddress(h, s!("InitDll")) {
            let f: unsafe extern "system" fn() -> bool = std::mem::transmute(f);
            if !f() {
                return Err(BROKEN);
            }
        }
        let get = GetProcAddress(h, s!("GetPluginFactory")).ok_or(BROKEN)?;
        let get: unsafe extern "system" fn() -> Ptr = std::mem::transmute(get);
        let base: Com<FactoryV> = Com::own(get()).ok_or(BROKEN)?;
        let (factory, level) = match (base.cast::<FactoryV>(&FACTORY3), base.cast::<FactoryV>(&FACTORY2)) {
            (Some(f), _) => {
                (f.v().set_host)(f.raw(), host());
                (f, 3)
            }
            (None, Some(f)) => (f, 2),
            _ => (base, 1),
        };
        let m: &'static Module = Box::leak(Box::new(Module { factory, level }));
        all.push((file, m));
        Ok(m)
    }
}

/// Один инструмент или эффект внутри файла.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Class {
    pub cid: String,
    pub name: String,
    pub maker: String,
    pub synth: bool,
}

pub fn classes(path: &Path) -> Result<Vec<Class>, &'static str> {
    let m = module(path)?;
    let f = m.factory.v();
    let p = m.factory.raw();
    let mut out = vec![];
    unsafe {
        let mut own: FactoryInfo = std::mem::zeroed();
        (f.info)(p, &mut own);
        for i in 0..(f.count)(p).clamp(0, 4096) {
            let mut one: ClassInfo = std::mem::zeroed();
            if (f.class)(p, i, &mut one) != OK || narrow(&one.category).as_bytes() != AUDIO_CLASS {
                continue;
            }
            let mut c = Class { cid: hex(&one.cid), name: narrow(&one.name), maker: narrow(&own.vendor), synth: false };
            if m.level >= 2 {
                let mut x: ClassInfo2 = std::mem::zeroed();
                if (f.class2)(p, i, &mut x) == OK {
                    c.synth = narrow(&x.sub).split('|').any(|s| s == "Instrument");
                    if x.vendor[0] != 0 {
                        c.maker = narrow(&x.vendor);
                    }
                }
            }
            if m.level >= 3 {
                let mut x: ClassInfoW = std::mem::zeroed();
                if (f.class_w)(p, i, &mut x) == OK && x.name[0] != 0 {
                    c.name = wide(&x.name);
                    if x.vendor[0] != 0 {
                        c.maker = wide(&x.vendor);
                    }
                }
            }
            out.push(c);
        }
    }
    Ok(out)
}

// ---------- Работающий плагин ----------

/// Нота для плагина. Время в отсчётах от начала блока.
#[derive(Clone, Copy)]
pub struct Tap {
    pub at: u32,
    pub on: bool,
    pub key: u8,
    pub vel: f32,
    /// Отклонение от клавиши в центах.
    pub cents: f32,
    pub id: i32,
}

/// Место в треке, которое плагин видит на своих часах.
#[derive(Clone, Copy, Default)]
pub struct Beat {
    pub playing: bool,
    pub samples: i64,
    pub quarters: f64,
    /// Начало текущего такта, тоже в четвертях.
    pub bar: f64,
    pub bpm: f64,
    pub count: i32,
    pub unit: i32,
}

/// Ручка плагина.
#[derive(Clone)]
pub struct Param {
    pub id: u32,
    pub name: String,
    pub steps: i32,
    pub def: f64,
    pub flags: i32,
}

impl Param {
    /// Можно ли её показать человеку.
    pub fn open(&self) -> bool {
        self.flags & CAN_AUTOMATE != 0 && self.flags & (READ_ONLY | HIDDEN | PROGRAM | BYPASS) == 0 && !self.name.is_empty()
    }
}

struct Lane {
    data: Vec<Vec<f32>>,
    heads: Vec<*mut f32>,
}

impl Lane {
    fn new(channels: usize) -> Self {
        let mut data = vec![vec![0.0f32; BLK]; channels];
        let heads = data.iter_mut().map(|v| v.as_mut_ptr()).collect();
        Self { data, heads }
    }
}

/// Всё, чего касается звуковой поток.
struct Audio {
    ready: bool,
    sr: f32,
    ins: Vec<Lane>,
    outs: Vec<Lane>,
    in_b: Vec<BusBuffers>,
    out_b: Vec<BusBuffers>,
    events: Box<Events>,
    out_events: Box<Events>,
    changes: Box<Changes>,
    out_changes: Box<Changes>,
    /// Значения, которые в последний раз прислала автоматизация.
    lanes: Vec<(u32, f64)>,
    moves: Vec<(u32, f64)>,
    context: Context,
    steady: i64,
    used: bool,
}

/// Части плагина. Закрывать их можно только из потока окна.
struct Body {
    comp: Com<ComponentV>,
    proc: Com<ProcessorV>,
    ctrl: Option<Com<ControllerV>>,
    /// Окно и звук это два разных объекта, а не один.
    apart: bool,
    points: Option<(Com<PointV>, Com<PointV>)>,
}

/// Закрытые плагины, которые ещё надо разобрать.
static GRAVE: Mutex<Vec<Body>> = Mutex::new(vec![]);

/// Разбирает закрытые плагины. Звать из потока окна.
pub fn bury() {
    let v = GRAVE.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default();
    v.into_iter().for_each(Body::close);
}

impl Body {
    fn close(self) {
        unsafe {
            (self.proc.v().set_processing)(self.proc.raw(), 0);
            (self.comp.v().set_active)(self.comp.raw(), 0);
            if let Some((a, b)) = &self.points {
                (a.v().disconnect)(a.raw(), b.raw());
                (b.v().disconnect)(b.raw(), a.raw());
            }
            if let Some(c) = &self.ctrl {
                (c.v().set_handler)(c.raw(), null_mut());
            }
            (self.comp.v().terminate)(self.comp.raw());
            if let Some(c) = self.ctrl.as_ref().filter(|_| self.apart) {
                (c.v().terminate)(c.raw());
            }
        }
    }
}

pub struct Plug {
    body: Option<Body>,
    handler: &'static Handler,
    audio: Mutex<Audio>,
    late: AtomicU32,
    offline: bool,
    /// Настройки, с которыми плагин открылся впервые, и те, что сейчас записаны в проекте.
    fresh: Blob,
    /// Плагин отвечает о своих настройках каждый раз по-разному. Верим только его прямым сообщениям.
    noisy: bool,
    known: Mutex<Blob>,
    params: Mutex<Option<Arc<Vec<Param>>>>,
    path: String,
    cid: String,
}

unsafe impl Send for Plug {}
unsafe impl Sync for Plug {}
unsafe impl Send for Module {}
unsafe impl Sync for Module {}
unsafe impl Send for Body {}

impl Drop for Plug {
    fn drop(&mut self) {
        if let (Some(b), Ok(mut g)) = (self.body.take(), GRAVE.lock()) {
            g.push(b);
        }
    }
}

impl Plug {
    pub fn open(x: &Vst, sr: f32, offline: bool) -> Result<Arc<Self>, &'static str> {
        let m = module(Path::new(&x.path))?;
        let cid = unhex(&x.cid).ok_or(BROKEN)?;
        let make = |cid: &Uid, iid: &Uid| unsafe {
            let mut p = null_mut();
            let r = (m.factory.v().create)(m.factory.raw(), cid, iid, &mut p);
            if r == OK { p } else { null_mut() }
        };
        unsafe {
            let comp: Com<ComponentV> = Com::own(make(&cid, &COMPONENT)).ok_or(BROKEN)?;
            if (comp.v().initialize)(comp.raw(), host()) != OK {
                return Err(BROKEN);
            }
            let Some(proc) = comp.cast::<ProcessorV>(&PROCESSOR) else {
                (comp.v().terminate)(comp.raw());
                return Err(BROKEN);
            };
            let mut apart = false;
            let ctrl = comp.cast::<ControllerV>(&CONTROLLER).or_else(|| {
                let mut id = [0u8; 16];
                if (comp.v().controller_id)(comp.raw(), &mut id) != OK {
                    return None;
                }
                let c: Com<ControllerV> = Com::own(make(&id, &CONTROLLER))?;
                apart = (c.v().initialize)(c.raw(), host()) == OK;
                apart.then_some(c)
            });
            let handler = Handler::forever();
            let mut points = None;
            if let Some(c) = &ctrl {
                (c.v().set_handler)(c.raw(), handler.raw());
                if let (true, Some(a), Some(b)) = (apart, comp.cast::<PointV>(&POINT), c.cast::<PointV>(&POINT)) {
                    (a.v().connect)(a.raw(), b.raw());
                    (b.v().connect)(b.raw(), a.raw());
                    points = Some((a, b));
                }
            }
            let audio = Audio {
                ready: false,
                sr,
                ins: vec![],
                outs: vec![],
                in_b: vec![],
                out_b: vec![],
                events: Events::new(512),
                out_events: Events::new(64),
                changes: Changes::new(256),
                out_changes: Changes::new(256),
                lanes: Vec::with_capacity(64),
                moves: Vec::with_capacity(64),
                context: Context::default(),
                steady: 0,
                used: false,
            };
            let mut plug = Self {
                body: Some(Body { comp, proc, ctrl, apart, points }),
                handler,
                audio: Mutex::new(audio),
                late: AtomicU32::new(0),
                offline,
                fresh: Blob::default(),
                noisy: false,
                known: Mutex::default(),
                params: Mutex::new(None),
                path: x.path.clone(),
                cid: x.cid.clone(),
            };
            // Окно должно узнать, с чего начинает звук.
            let s = plug.half(true);
            plug.tell_controller(&s);
            plug.fresh = plug.state();
            plug.noisy = plug.state() != plug.fresh;
            if !x.state.is_empty() {
                plug.load(&x.state);
            }
            // Звук включаем последним: от настроек зависит задержка.
            plug.prepare(sr);
            plug.wire().changed.store(false, Relaxed);
            Ok(Arc::new(plug))
        }
    }

    /// Тот ли это плагин, что стоит в проекте.
    pub fn same(&self, v: &Vst) -> bool {
        self.path == v.path && self.cid == v.cid
    }

    fn body(&self) -> &Body {
        self.body.as_ref().expect("плагин ещё открыт")
    }

    pub fn wire(&self) -> &Wire {
        &self.handler.wire
    }

    fn lock(&self) -> MutexGuard<'_, Audio> {
        self.audio.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Готовит плагин к звуку на частоте `sr`. Звуковой поток в это время его пропускает.
    pub fn prepare(&self, sr: f32) {
        let mut g = self.lock();
        let a = &mut *g;
        let b = self.body();
        let (c, p) = (&b.comp, &b.proc);
        unsafe {
            if a.ready {
                a.ready = false;
                (p.v().set_processing)(p.raw(), 0);
                (c.v().set_active)(c.raw(), 0);
            }
            let count = |media: i32, side: i32| (c.v().bus_count)(c.raw(), media, side).clamp(0, 64);
            // Просим обычное стерео на главных шинах, остальные оставляем как есть.
            let ask = |side: i32| -> Vec<u64> {
                (0..count(AUDIO, side))
                    .map(|i| {
                        let mut s = 0u64;
                        (p.v().arrangement)(p.raw(), side, i, &mut s);
                        if i == 0 { STEREO } else { s }
                    })
                    .collect()
            };
            let (mut i, mut o) = (ask(INPUT), ask(OUTPUT));
            (p.v().set_arrangements)(p.raw(), i.as_mut_ptr(), i.len() as i32, o.as_mut_ptr(), o.len() as i32);
            let lanes = |side: i32| -> Vec<Lane> {
                (0..count(AUDIO, side))
                    .map(|i| {
                        let mut s = 0u64;
                        let known = (p.v().arrangement)(p.raw(), side, i, &mut s) == OK && s != 0;
                        let mut info: BusInfo = std::mem::zeroed();
                        (c.v().bus_info)(c.raw(), AUDIO, side, i, &mut info);
                        Lane::new(if known { s.count_ones() as usize } else { info.channels.clamp(0, 64) as usize })
                    })
                    .collect()
            };
            a.ins = lanes(INPUT);
            a.outs = lanes(OUTPUT);
            let heads = |v: &mut Vec<Lane>| v.iter_mut().map(|l| BusBuffers { channels: l.heads.len() as i32, silence: 0, data: l.heads.as_mut_ptr() }).collect();
            a.in_b = heads(&mut a.ins);
            a.out_b = heads(&mut a.outs);
            let mut setup = Setup { mode: if self.offline { OFFLINE } else { REALTIME }, sample_size: 0, most: BLK as i32, sr: sr as f64 };
            (p.v().setup)(p.raw(), &mut setup);
            for side in [INPUT, OUTPUT] {
                for media in [AUDIO, EVENT] {
                    for i in 0..count(media, side) {
                        (c.v().activate_bus)(c.raw(), media, side, i, (i == 0) as u8);
                    }
                }
            }
            (c.v().set_active)(c.raw(), 1);
            (p.v().set_processing)(p.raw(), 1);
            // Больше двух секунд задержки не бывает: такое число значит, что плагин ошибся.
            self.late.store((p.v().latency)(p.raw()).min(sr as u32 * 2), Relaxed);
        }
        a.sr = sr;
        a.steady = 0;
        a.used = false;
        a.lanes.clear();
        a.ready = true;
    }

    /// Начинает с тишины: хвосты прошлого прогона не должны попасть в новый.
    pub fn restart(&self, sr: f32) {
        let (used, now) = {
            let a = self.lock();
            (a.used, a.sr)
        };
        if used || (now - sr).abs() > 0.5 {
            self.prepare(sr);
        }
    }

    /// На сколько отсчётов плагин задерживает звук.
    pub fn late(&self) -> u32 {
        self.late.load(Relaxed)
    }

    /// Автоматизация поставила ручку на место. Зовёт звуковой поток.
    pub fn turn(&self, id: u32, v: f64) {
        let Ok(mut a) = self.audio.try_lock() else { return };
        match a.lanes.iter_mut().find(|x| x.0 == id) {
            Some(x) if (x.1 - v).abs() < 1e-6 => return,
            Some(x) => x.1 = v,
            None => a.lanes.push((id, v)),
        }
        a.moves.push((id, v));
    }

    /// Проводит блок через плагин. Возвращает false, если плагин сейчас занят и звук не тронут.
    pub fn run(&self, taps: &[Tap], l: &mut [f32], r: &mut [f32], t: &Beat) -> bool {
        let Ok(mut g) = self.audio.try_lock() else { return false };
        if !g.ready {
            return false;
        }
        self.call(&mut g, taps, l, r, t);
        true
    }

    fn call(&self, a: &mut Audio, taps: &[Tap], l: &mut [f32], r: &mut [f32], t: &Beat) {
        let n = l.len().min(BLK);
        let live = !t.playing;
        a.changes.clear();
        if let Ok(mut e) = self.wire().edits.try_lock() {
            while !a.changes.full() {
                let Some((id, v)) = e.pop() else { break };
                a.changes.set(id, v);
                a.lanes.retain(|x| x.0 != id);
            }
        }
        while !a.changes.full() {
            let Some((id, v)) = a.moves.pop() else { break };
            a.changes.set(id, v);
        }
        a.out_changes.clear();
        a.out_events.list().clear();
        let ev = a.events.list();
        ev.clear();
        for x in taps.iter().take(ev.capacity()) {
            let (at, id, pitch) = (x.at.min(n.saturating_sub(1) as u32) as i32, x.id, x.key as i16);
            let quarters = t.quarters + x.at as f64 / a.sr as f64 * t.bpm / 60.0;
            let (kind, body) = if x.on {
                (NOTE_ON, crate::vst3::Body { on: NoteOn { channel: 0, pitch, tuning: x.cents, velocity: x.vel, length: 0, id } })
            } else {
                (NOTE_OFF, crate::vst3::Body { off: NoteOff { channel: 0, pitch, velocity: 0.0, id, tuning: 0.0 } })
            };
            ev.push(Event { bus: 0, at, quarters, flags: if live { LIVE } else { 0 }, kind, body });
        }
        for (k, bus) in a.ins.iter_mut().enumerate() {
            let mono = bus.data.len() == 1;
            for (c, d) in bus.data.iter_mut().enumerate() {
                match (k, c) {
                    (0, 0) if mono => d.iter_mut().zip(l.iter().zip(r.iter())).for_each(|(d, (x, y))| *d = (x + y) * 0.5),
                    (0, 0) => d[..n].copy_from_slice(&l[..n]),
                    (0, 1) => d[..n].copy_from_slice(&r[..n]),
                    _ => d[..n].fill(0.0),
                }
            }
            a.in_b[k].silence = 0;
        }
        for (k, bus) in a.outs.iter_mut().enumerate() {
            bus.data.iter_mut().for_each(|d| d[..n].fill(0.0));
            a.out_b[k].silence = 0;
        }
        a.context = Context {
            state: TIME_VALID | if t.playing { PLAYING } else { 0 },
            sr: a.sr as f64,
            samples: t.samples,
            steady: a.steady,
            quarters: t.quarters,
            bar: t.bar,
            tempo: t.bpm,
            count: t.count,
            unit: t.unit,
            ..Context::default()
        };
        let ptr = |p: *const u8| p as Ptr;
        let mut d = ProcessData {
            mode: if self.offline { OFFLINE } else { REALTIME },
            sample_size: 0,
            frames: n as i32,
            n_in: a.in_b.len() as i32,
            n_out: a.out_b.len() as i32,
            ins: a.in_b.as_mut_ptr(),
            outs: a.out_b.as_mut_ptr(),
            changes: ptr(&*a.changes as *const Changes as *const u8),
            out_changes: ptr(&*a.out_changes as *const Changes as *const u8),
            events: ptr(&*a.events as *const Events as *const u8),
            out_events: ptr(&*a.out_events as *const Events as *const u8),
            context: &mut a.context,
        };
        let p = &self.body().proc;
        unsafe {
            (p.v().process)(p.raw(), &mut d);
        }
        a.used = true;
        a.steady += n as i64;
        if n > 0 {
            match a.outs.first().map(|b| b.data.as_slice()) {
                Some([x]) => {
                    l[..n].copy_from_slice(&x[..n]);
                    r[..n].copy_from_slice(&x[..n]);
                }
                Some([x, y, ..]) => {
                    l[..n].copy_from_slice(&x[..n]);
                    r[..n].copy_from_slice(&y[..n]);
                }
                _ => {}
            }
            // Одно испорченное число навсегда отравило бы эффекты после плагина.
            if l.iter().chain(r.iter()).any(|x| !x.is_finite() || x.abs() > 64.0) {
                l.fill(0.0);
                r.fill(0.0);
            }
        }
        if !a.out_changes.is_empty() {
            if let Ok(mut s) = self.wire().shown.try_lock() {
                for (id, v) in a.out_changes.last() {
                    if let Some(x) = s.iter_mut().find(|x| x.0 == id) {
                        x.1 = v;
                    } else if s.len() < 512 {
                        s.push((id, v));
                    }
                }
            }
        }
    }

    // ---------- Настройки ----------

    /// Настройки одной половины плагина: звука или окна.
    fn half(&self, sound: bool) -> Vec<u8> {
        let b = self.body();
        let s = Stream::new(vec![]);
        unsafe {
            match (&b.ctrl, sound) {
                (_, true) => (b.comp.v().get_state)(b.comp.raw(), s.raw()),
                (Some(c), false) => (c.v().get_state)(c.raw(), s.raw()),
                (None, false) => NO,
            };
        }
        s.take()
    }

    fn tell_controller(&self, d: &[u8]) {
        if let Some(c) = &self.body().ctrl {
            unsafe {
                (c.v().set_component_state)(c.raw(), Stream::new(d.to_vec()).raw());
            }
        }
    }

    /// Повёрнутые ручки могли ещё не дойти до звука, например в выключенном эффекте. Доносит их пустым блоком.
    fn flush(&self) {
        let mut a = self.lock();
        for _ in 0..64 {
            if !a.ready || self.wire().edits.lock().map_or(true, |e| e.is_empty()) {
                return;
            }
            self.call(&mut a, &[], &mut [], &mut [], &Beat { bpm: 120.0, count: 4, unit: 4, ..Beat::default() });
        }
    }

    pub fn state(&self) -> Blob {
        self.flush();
        let (a, b) = (self.half(true), self.half(false));
        let mut v = Vec::with_capacity(a.len() + b.len() + 4);
        v.extend((a.len() as u32).to_le_bytes());
        v.extend(a);
        v.extend(b);
        Blob(Arc::new(v))
    }

    pub fn load(&self, x: &Blob) {
        let d = if x.is_empty() { &self.fresh } else { x };
        if let Some((n, rest)) = d.0.split_first_chunk::<4>() {
            let (a, b) = rest.split_at((u32::from_le_bytes(*n) as usize).min(rest.len()));
            let body = self.body();
            // Пока плагин читает настройки, звук его не трогает.
            let g = self.lock();
            unsafe {
                (body.comp.v().set_state)(body.comp.raw(), Stream::new(a.to_vec()).raw());
            }
            if g.ready {
                // От настроек зависит задержка, а сообщают о ней не все. Перечитаем её при первой возможности.
                self.wire().restart.fetch_or(LATENCY_CHANGED, Relaxed);
            }
            drop(g);
            self.tell_controller(a);
            if let (Some(c), false) = (&body.ctrl, b.is_empty()) {
                unsafe {
                    (c.v().set_state)(c.raw(), Stream::new(b.to_vec()).raw());
                }
            }
        }
        if let Ok(mut e) = self.wire().edits.lock() {
            e.clear();
        }
        self.know(x.clone());
        self.wire().changed.store(false, Relaxed);
    }

    /// Настройки, которые записаны в проекте.
    pub fn known(&self) -> Blob {
        self.known.lock().map(|k| k.clone()).unwrap_or_default()
    }

    pub fn know(&self, b: Blob) {
        if let Ok(mut k) = self.known.lock() {
            *k = b;
        }
    }

    /// Ручки крутили и уже отпустили.
    pub fn settled(&self) -> bool {
        self.wire().changed.load(Relaxed) && millis().saturating_sub(self.wire().at.load(Relaxed)) > 400
    }

    /// Новые настройки, если они отличаются от записанных.
    pub fn news(&self) -> Option<Blob> {
        let told = self.wire().changed.swap(false, Relaxed);
        // Ручку, которую двигала автоматизация, человек не менял.
        if !told && (self.noisy || !self.lock().lanes.is_empty()) {
            return None;
        }
        let s = self.state();
        let old = self.known();
        // Нетронутый плагин не должен считаться изменением проекта.
        if s == old || (old.is_empty() && s == self.fresh) {
            return None;
        }
        self.know(s.clone());
        Some(s)
    }

    // ---------- Ручки ----------

    pub fn params(&self) -> Arc<Vec<Param>> {
        let Ok(mut g) = self.params.lock() else { return Arc::default() };
        g.get_or_insert_with(|| {
            let Some(c) = &self.body().ctrl else { return Arc::default() };
            let mut v = vec![];
            unsafe {
                for i in 0..(c.v().count)(c.raw()).clamp(0, 20_000) {
                    let mut x: ParamInfo = std::mem::zeroed();
                    if (c.v().info)(c.raw(), i, &mut x) == OK {
                        v.push(Param { id: x.id, name: wide(&x.title), steps: x.steps, def: x.def, flags: x.flags });
                    }
                }
            }
            Arc::new(v)
        })
        .clone()
    }

    pub fn param(&self, id: u32) -> Option<Param> {
        self.params().iter().find(|p| p.id == id).cloned()
    }

    /// Ручка, которую трогали последней.
    pub fn touched(&self) -> Option<Param> {
        let t = self.wire().touched.load(Relaxed);
        if t == 0 { None } else { self.param((t - 1) as u32) }
    }

    pub fn get(&self, id: u32) -> f64 {
        self.body().ctrl.as_ref().map_or(0.0, |c| unsafe { (c.v().get)(c.raw(), id) })
    }

    /// Показывает значение в окне плагина, не меняя звук.
    pub fn show(&self, id: u32, v: f64) {
        if let Some(c) = &self.body().ctrl {
            unsafe {
                (c.v().set)(c.raw(), id, v);
            }
        }
    }

    /// Крутит ручку из программы: меняются и окно, и звук.
    pub fn set(&self, id: u32, v: f64) {
        self.show(id, v);
        self.wire().edit(id, v);
    }

    /// Значение словами самого плагина, например «440 Hz».
    pub fn text(&self, id: u32, v: f64) -> String {
        let Some(c) = &self.body().ctrl else { return String::new() };
        let mut t: Text = [0; 128];
        unsafe {
            if (c.v().text)(c.raw(), id, v, &mut t) == OK { wide(&t) } else { format!("{:.0}%", v * 100.0) }
        }
    }

    /// Раздаёт почту. Звать из потока окна. Возвращает true, если изменилась задержка.
    pub fn post(&self) -> bool {
        let shown = self.wire().shown.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default();
        for (id, v) in shown {
            self.show(id, v);
        }
        let flags = self.wire().restart.swap(0, Relaxed);
        if flags & (TITLES_CHANGED | RELOAD | IO_CHANGED) != 0 {
            if let Ok(mut p) = self.params.lock() {
                *p = None;
            }
        }
        if flags & (VALUES_CHANGED | RELOAD) != 0 {
            self.wire().dirty();
        }
        if flags & (LATENCY_CHANGED | IO_CHANGED | RELOAD) != 0 {
            self.flush();
            let old = self.late();
            let sr = self.lock().sr;
            self.prepare(sr);
            return old != self.late();
        }
        false
    }

    /// Окно плагина, если оно у него есть.
    pub fn view(&self) -> Option<Com<ViewV>> {
        let c = self.body().ctrl.as_ref()?;
        unsafe {
            let v: Com<ViewV> = Com::own((c.v().create_view)(c.raw(), EDITOR.as_ptr()))?;
            ((v.v().supports)(v.raw(), HWND_TYPE.as_ptr()) == OK).then_some(v)
        }
    }
}

// ---------- Поиск ----------

/// Файл с плагинами и что о нём известно.
#[derive(Clone, Serialize, Deserialize)]
pub struct Found {
    pub path: String,
    /// Размер и дата: если изменились, файл проверяется заново.
    stamp: u64,
    pub classes: Vec<Class>,
    /// Почему им нельзя пользоваться.
    #[serde(default)]
    pub bad: Option<String>,
}

pub const CRASHED: &str = "The plugin crashed when Taktonia tried it, so it stays off";
pub const SUSPECT: &str = "Taktonia closed suddenly while this plugin was open, so it stays off until you turn it on";
pub const SLOW: &str = "The plugin did not answer in time";
/// Сколько секунд ждать ответа от плагина при проверке.
pub static PATIENCE: AtomicU64 = AtomicU64::new(40);

/// Папки, куда плагины ставятся сами.
pub fn places() -> Vec<PathBuf> {
    if let Some(p) = std::env::var_os("TAKTONIA_VST") {
        return vec![p.into()];
    }
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    [env("CommonProgramFiles").map(|p| p.join("VST3")), env("LOCALAPPDATA").map(|p| p.join("Programs").join("Common").join("VST3"))].into_iter().flatten().collect()
}

fn walk(p: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("vst3")) {
        if !out.iter().any(|x| x == p) {
            out.push(p.to_path_buf());
        }
        return;
    }
    if depth == 0 {
        return;
    }
    let mut v: Vec<PathBuf> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir() || p.extension().is_some()).collect();
    v.sort();
    for x in v {
        if x.is_dir() || x.extension().is_some_and(|e| e.eq_ignore_ascii_case("vst3")) {
            walk(&x, depth - 1, out);
        }
    }
}

fn stamp(p: &Path) -> u64 {
    let Ok(m) = std::fs::metadata(dll(p)) else { return 0 };
    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    t.wrapping_mul(1_000_003) ^ m.len()
}

/// Проверка одного файла в отдельном процессе: `taktonia --probe файл`. Если плагин упадёт, пострадает только она.
pub fn probe(path: &Path) {
    use std::io::Write;
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode};
        // Если плагин упадёт, Windows не должна показывать об этом окно.
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let say = |s: String| {
        println!("{s}");
        let _ = std::io::stdout().flush();
    };
    let list = match classes(path) {
        Ok(v) => v,
        Err(e) => return say(format!("bad {e}")),
    };
    say(serde_json::to_string(&list).unwrap_or_default());
    for c in list.iter().take(3) {
        let v = Vst { path: path.to_string_lossy().into(), cid: c.cid.clone(), name: String::new(), maker: String::new(), state: Blob::default() };
        match Plug::open(&v, 48000.0, false) {
            Ok(p) => {
                let (mut l, mut r) = ([0.0f32; BLK], [0.0f32; BLK]);
                for i in 0..200 {
                    let t = Beat { playing: true, samples: i * BLK as i64, bpm: 120.0, count: 4, unit: 4, ..Beat::default() };
                    let tap = Tap { at: 0, on: i == 10, key: 60, vel: 0.8, cents: 0.0, id: 1 };
                    p.run(if c.synth && (i == 10 || i == 100) { std::slice::from_ref(&tap) } else { &[] }, &mut l, &mut r, &t);
                }
                p.load(&p.state());
            }
            Err(e) => return say(format!("bad {e}")),
        }
        bury();
    }
    say("ok".into());
    // Не ждём, пока плагин уберёт за собой: некоторые при выходе зависают.
    std::process::exit(0);
}

/// Спрашивает о файле отдельный процесс.
fn ask(path: &Path, stop: &AtomicBool) -> Option<Found> {
    let mut f = Found { path: path.to_string_lossy().into(), stamp: stamp(path), classes: vec![], bad: Some(BROKEN.into()) };
    let Ok(exe) = std::env::current_exe() else { return Some(f) };
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--probe").arg(path).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).creation_flags(NO_WINDOW);
    let Ok(mut child) = cmd.spawn() else { return Some(f) };
    let mut pipe = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = vec![];
        let _ = std::io::Read::read_to_end(&mut pipe, &mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let t0 = Instant::now();
    let mut slow = false;
    while let Ok(None) = child.try_wait() {
        if stop.load(Relaxed) || t0.elapsed() > Duration::from_secs(PATIENCE.load(Relaxed)) {
            slow = true;
            let _ = child.kill();
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.wait();
    if stop.load(Relaxed) {
        return None;
    }
    // Плагин может сам что-нибудь напечатать, поэтому строки ищем, а не считаем.
    let text = reader.join().unwrap_or_default();
    let mut done = false;
    let mut why = None;
    for l in text.lines() {
        if let Ok(v) = serde_json::from_str::<Vec<Class>>(l) {
            f.classes = v;
        } else if l == "ok" {
            done = true;
        } else if let Some(e) = l.strip_prefix("bad ") {
            why = Some(e.to_string());
        }
    }
    f.bad = match why {
        Some(e) => Some(e),
        None if done => None,
        None => Some(if slow { SLOW } else { CRASHED }.into()),
    };
    Some(f)
}

/// Список работающих плагинов на диске. После чистого выхода он пропадает.
/// Если он остался, программа упала, и в этом, возможно, виноват кто-то из списка.
#[derive(Default)]
pub struct InUse {
    file: Option<(std::fs::File, PathBuf)>,
    text: String,
}

const IN_USE: &str = "plugins in use ";

impl InUse {
    /// Плагины, с которыми программа в прошлый раз не закрылась: файл и номер внутри него.
    pub fn suspects(home: &Path) -> Vec<(String, String)> {
        use std::os::windows::fs::OpenOptionsExt;
        let mut v = vec![];
        for e in std::fs::read_dir(home).into_iter().flatten().flatten() {
            if !e.file_name().to_string_lossy().starts_with(IN_USE) {
                continue;
            }
            // Файл работающей рядом программы занят, его не трогаем.
            let Ok(mut f) = std::fs::OpenOptions::new().read(true).share_mode(0).open(e.path()) else { continue };
            let mut s = String::new();
            let _ = std::io::Read::read_to_string(&mut f, &mut s);
            drop(f);
            v.extend(s.lines().filter_map(|l| l.split_once('|')).map(|(c, p)| (p.to_string(), c.to_string())));
            let _ = std::fs::remove_file(e.path());
        }
        v
    }

    /// Записывает, что сейчас работает.
    pub fn write(&mut self, home: &Path, list: &[(&str, &str)]) {
        use std::io::{Seek, Write};
        use std::os::windows::fs::OpenOptionsExt;
        let text: String = list.iter().map(|(p, c)| format!("{c}|{p}\n")).collect();
        if text == self.text {
            return;
        }
        if text.is_empty() {
            return self.clear();
        }
        if self.file.is_none() {
            let p = home.join(format!("{IN_USE}{}.txt", std::process::id()));
            self.file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(&p).ok().map(|f| (f, p));
        }
        if let Some((f, _)) = &mut self.file {
            let _ = f.set_len(0).and_then(|_| f.rewind()).and_then(|_| f.write_all(text.as_bytes())).and_then(|_| f.sync_data());
        }
        self.text = text;
    }

    pub fn clear(&mut self) {
        self.text.clear();
        if let Some((f, p)) = self.file.take() {
            drop(f);
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Идущий поиск.
pub struct Scan {
    pub rx: Receiver<Found>,
    pub total: usize,
    pub done: usize,
    stop: Arc<AtomicBool>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Ищет плагины в папках. Уже проверенные файлы заново не открывает, если не просили.
pub fn scan(dirs: &[PathBuf], old: &[Found], again: bool) -> Scan {
    let mut files = vec![];
    dirs.iter().for_each(|d| walk(d, 5, &mut files));
    let (tx, rx) = channel();
    let mut left = vec![];
    let total = files.len();
    for f in files {
        match old.iter().find(|o| Path::new(&o.path) == f && o.stamp == stamp(&f) && !(again && o.bad.is_some())) {
            Some(o) => {
                let _ = tx.send(o.clone());
            }
            None => left.push(f),
        }
    }
    let jobs = 3.min(left.len());
    let stop = Arc::new(AtomicBool::new(false));
    let (left, next) = (Arc::new(left), Arc::new(AtomicUsize::new(0)));
    for _ in 0..jobs {
        let (tx, left, next, stop) = (tx.clone(), left.clone(), next.clone(), stop.clone());
        std::thread::spawn(move || {
            while let Some(f) = left.get(next.fetch_add(1, Relaxed)) {
                let Some(x) = ask(f, &stop) else { return };
                if tx.send(x).is_err() {
                    return;
                }
                wake();
            }
        });
    }
    Scan { rx, total, done: 0, stop }
}
