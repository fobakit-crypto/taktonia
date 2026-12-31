//! Плагин VST3 для самопроверки: простой синтезатор и эффект, который задерживает звук.
//! Он следит, правильно ли программа с ним обращается, и записывает каждое нарушение.
//! Если файл назвать Crash, Hang или Broken, он ведёт себя как сломанный плагин.
#[path = "../../src/vst3.rs"]
mod vst3;

use std::cell::{Cell, UnsafeCell};
use std::ffi::{CStr, c_char};
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::*};
use vst3::*;
use windows::Win32::Foundation::{COLORREF, HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GetModuleFileNameW, GetModuleHandleExW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

static FAULTS: Mutex<Vec<String>> = Mutex::new(vec![]);
static ALIVE: AtomicI32 = AtomicI32::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static UI: AtomicU32 = AtomicU32::new(0);

fn fault(s: impl Into<String>) {
    let (s, mut f) = (s.into(), FAULTS.lock().unwrap());
    if !f.contains(&s) {
        f.push(s);
    }
}

fn ui(what: &str) {
    let now = unsafe { GetCurrentThreadId() };
    let main = UI.compare_exchange(0, now, Relaxed, Relaxed).unwrap_or(now);
    if main != 0 && main != now {
        fault(format!("{what} не из потока окна"));
    }
}

/// Список нарушений через точку с запятой. Прочитанное забывается.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Faults(out: *mut u8, room: i32) -> i32 {
    let t = std::mem::take(&mut *FAULTS.lock().unwrap()).join("; ");
    let n = t.len().min(room.max(0) as usize);
    unsafe { std::ptr::copy_nonoverlapping(t.as_ptr(), out, n) };
    n as i32
}

/// Сколько объектов плагина ещё живо.
#[unsafe(no_mangle)]
pub extern "system" fn Alive() -> i32 {
    ALIVE.load(Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn InitDll() -> bool {
    READY.store(true, Relaxed);
    true
}

fn me() -> HMODULE {
    let mut h = HMODULE::default();
    unsafe {
        let _ = GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, PCWSTR(Alive as *const () as *const u16), &mut h);
    }
    h
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPluginFactory() -> Ptr {
    let mut t = [0u16; 512];
    let n = unsafe { GetModuleFileNameW(Some(me()), &mut t) } as usize;
    let name = String::from_utf16_lossy(&t[..n]);
    let name = name.rsplit('\\').next().unwrap_or("");
    if name.starts_with("Crash") {
        unsafe { std::ptr::write_volatile(std::ptr::without_provenance_mut::<u32>(8), 1) };
    }
    if name.starts_with("Hang") {
        std::thread::sleep(std::time::Duration::from_secs(600));
    }
    if name.starts_with("Broken") {
        return null_mut();
    }
    if !READY.load(Relaxed) {
        fault("не вызван InitDll");
    }
    &FACTORY_OBJ as *const _ as Ptr
}

// ---------- Список ----------

const SYNTH: Uid = *b"TaktoniaTestSynt";
const KNOBS: Uid = *b"TaktoniaTestKnob";
const DELAY: Uid = *b"TaktoniaTestDely";

#[repr(C)]
struct Factory(&'static FactoryV);
static FACTORY_OBJ: Factory = Factory(&FACTORY_V);
static FACTORY_V: FactoryV = FactoryV {
    base: UnknownV { query: f_query, add: f_ref, release: f_ref },
    info: f_info,
    count: f_count,
    class: f_class,
    create: f_create,
    class2: f_class2,
    class_w: f_class_w,
    set_host: f_host,
};

fn put<const L: usize>(s: &str) -> [u8; L] {
    let mut o = [0; L];
    o[..s.len()].copy_from_slice(s.as_bytes());
    o
}
fn put_w<const L: usize>(s: &str) -> [u16; L] {
    let mut o = [0; L];
    o.iter_mut().zip(s.encode_utf16()).for_each(|(a, b)| *a = b);
    o
}

unsafe extern "system" fn f_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe {
        let yes = [UNKNOWN, FACTORY, FACTORY2, FACTORY3].contains(&*id);
        *out = if yes { p } else { null_mut() };
        if yes { OK } else { NO_INTERFACE }
    }
}
unsafe extern "system" fn f_ref(_: Ptr) -> u32 {
    1
}
unsafe extern "system" fn f_info(_: Ptr, o: *mut FactoryInfo) -> i32 {
    unsafe { *o = FactoryInfo { vendor: put("Factory maker"), url: put(""), email: put(""), flags: 16 } };
    OK
}
unsafe extern "system" fn f_count(_: Ptr) -> i32 {
    3
}
/// Номер, вид, имя, подвид.
fn class(i: i32) -> Option<(Uid, &'static str, &'static str, &'static str)> {
    Some(match i {
        0 => (SYNTH, "Audio Module Class", "Test Synth", "Instrument|Synth"),
        1 => (KNOBS, "Component Controller Class", "Test Synth Controller", ""),
        2 => (DELAY, "Audio Module Class", "Test Delay", "Fx|Delay"),
        _ => return None,
    })
}
unsafe extern "system" fn f_class(_: Ptr, i: i32, o: *mut ClassInfo) -> i32 {
    let Some((cid, cat, name, _)) = class(i) else { return BAD_ARGUMENT };
    unsafe { *o = ClassInfo { cid, cardinality: i32::MAX, category: put(cat), name: put(name) } };
    OK
}
unsafe extern "system" fn f_class2(_: Ptr, i: i32, o: *mut ClassInfo2) -> i32 {
    let Some((cid, cat, name, sub)) = class(i) else { return BAD_ARGUMENT };
    unsafe {
        *o = ClassInfo2 { cid, cardinality: i32::MAX, category: put(cat), name: put(name), flags: 0, sub: put(sub), vendor: put("Narrow maker"), version: put("1.0"), sdk: put("VST 3.7") };
    }
    OK
}
unsafe extern "system" fn f_class_w(_: Ptr, i: i32, o: *mut ClassInfoW) -> i32 {
    let Some((cid, cat, name, sub)) = class(i) else { return BAD_ARGUMENT };
    unsafe {
        *o = ClassInfoW { cid, cardinality: i32::MAX, category: put(cat), name: put_w(name), flags: 0, sub: put(sub), vendor: put_w("Тест Taktonia"), version: put_w("1.0"), sdk: put_w("VST 3.7") };
    }
    OK
}
unsafe extern "system" fn f_host(_: Ptr, h: Ptr) -> i32 {
    if h.is_null() {
        fault("пустая программа в фабрике");
    }
    OK
}
unsafe extern "system" fn f_create(_: Ptr, cid: *const Uid, iid: *const Uid, out: *mut Ptr) -> i32 {
    ui("создание");
    unsafe {
        let kind = match *cid {
            SYNTH => Kind::Synth,
            KNOBS => Kind::Knobs,
            DELAY => Kind::Delay,
            _ => return NO_INTERFACE,
        };
        let p = Obj::make(kind);
        let r = query::<0>(p, iid, out);
        release::<0>(p);
        r
    }
}

// ---------- Плагин ----------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Synth,
    Knobs,
    Delay,
}

#[derive(Clone, Copy)]
struct Voice {
    id: i32,
    hz: f64,
    ph: f64,
    amp: f64,
    /// Сколько осталось затухать. Отрицательное, пока клавиша нажата.
    out: i32,
}

const SLOTS: usize = 16;
const COUNT: usize = 4 + SLOTS;

struct Data {
    vals: [f64; COUNT],
    shown: [f64; COUNT],
    skin: u8,
    host: Ptr,
    handler: Ptr,
    other: Ptr,
    greeted: bool,
    active: bool,
    processing: bool,
    setup: Option<Setup>,
    voices: Vec<Voice>,
    line: Vec<[f32; 2]>,
    w: usize,
}

#[repr(C)]
struct Obj {
    c: &'static ComponentV,
    p: &'static ProcessorV,
    e: &'static ControllerV,
    n: &'static PointV,
    refs: AtomicU32,
    kind: Kind,
    d: UnsafeCell<Data>,
}

const fn base<const K: usize>() -> UnknownV {
    UnknownV { query: query::<K>, add: add::<K>, release: release::<K> }
}

static COMP_V: ComponentV = ComponentV {
    base: base::<0>(),
    initialize: initialize::<0>,
    terminate: terminate::<0>,
    controller_id,
    io_mode,
    bus_count,
    bus_info,
    routing,
    activate_bus,
    set_active,
    set_state: c_set_state,
    get_state: c_get_state,
};
static PROC_V: ProcessorV = ProcessorV { base: base::<1>(), set_arrangements, arrangement, can_sample_size, latency, setup, set_processing, process, tail };
static CTRL_V: ControllerV = ControllerV {
    base: base::<2>(),
    initialize: initialize::<2>,
    terminate: terminate::<2>,
    set_component_state,
    set_state: e_set_state,
    get_state: e_get_state,
    count: e_count,
    info: e_info,
    text: e_text,
    parse: e_parse,
    to_plain: e_plain,
    from_plain: e_plain,
    get: e_get,
    set: e_set,
    set_handler,
    create_view,
};
static POINT_V: PointV = PointV { base: base::<3>(), connect, disconnect, notify };

impl Obj {
    fn make(kind: Kind) -> Ptr {
        ALIVE.fetch_add(1, Relaxed);
        let mut vals = [0.0; COUNT];
        vals[..2].copy_from_slice(if kind == Kind::Delay { &[0.5, 0.2] } else { &[0.5, 0.5] });
        let d = Data {
            vals,
            shown: vals,
            skin: 1,
            host: null_mut(),
            handler: null_mut(),
            other: null_mut(),
            greeted: kind != Kind::Synth,
            active: false,
            processing: false,
            setup: None,
            voices: Vec::with_capacity(256),
            line: vec![],
            w: 0,
        };
        Box::into_raw(Box::new(Obj { c: &COMP_V, p: &PROC_V, e: &CTRL_V, n: &POINT_V, refs: AtomicU32::new(1), kind, d: UnsafeCell::new(d) })) as Ptr
    }
    fn params(&self) -> usize {
        if self.kind == Kind::Delay { 2 } else { COUNT }
    }
    fn index(&self, id: u32) -> Option<usize> {
        let i = id.checked_sub(100)? as usize;
        (i < self.params()).then_some(i)
    }
}

unsafe fn at<'a, const K: usize>(p: Ptr) -> (&'a Obj, &'a mut Data) {
    unsafe {
        let o = &*(p.byte_sub(K * 8) as *const Obj);
        (o, &mut *o.d.get())
    }
}

unsafe extern "system" fn query<const K: usize>(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe {
        let (o, _) = at::<K>(p);
        let first = p.byte_sub(K * 8);
        let sound = o.kind != Kind::Knobs;
        let knobs = o.kind != Kind::Synth;
        let slot = match *id {
            UNKNOWN => 0,
            BASE => if sound { 0 } else { 2 },
            COMPONENT if sound => 0,
            PROCESSOR if sound => 1,
            CONTROLLER if knobs => 2,
            POINT if o.kind != Kind::Delay => 3,
            _ => {
                *out = null_mut();
                return NO_INTERFACE;
            }
        };
        o.refs.fetch_add(1, Relaxed);
        *out = first.byte_add(slot * 8);
        OK
    }
}
unsafe extern "system" fn add<const K: usize>(p: Ptr) -> u32 {
    unsafe { at::<K>(p).0.refs.fetch_add(1, Relaxed) + 1 }
}
unsafe extern "system" fn release<const K: usize>(p: Ptr) -> u32 {
    unsafe {
        let (o, d) = at::<K>(p);
        let left = o.refs.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            if !d.host.is_null() {
                fault(format!("{:?} удалён без terminate", o.kind));
            }
            ALIVE.fetch_sub(1, Relaxed);
            drop(Box::from_raw(p.byte_sub(K * 8) as *mut Obj));
        }
        left
    }
}

unsafe extern "system" fn initialize<const K: usize>(p: Ptr, host: Ptr) -> i32 {
    ui("initialize");
    unsafe {
        let (o, d) = at::<K>(p);
        if host.is_null() || !d.host.is_null() {
            fault(format!("{:?}: лишний или пустой initialize", o.kind));
        }
        d.host = host;
        let v = &**(host as *const *const HostV);
        let mut t: Text = [0; 128];
        if (v.name)(host, &mut t) != OK || wide(&t) != "Taktonia" {
            fault("программа не назвала себя");
        }
        OK
    }
}
unsafe extern "system" fn terminate<const K: usize>(p: Ptr) -> i32 {
    ui("terminate");
    unsafe {
        let (o, d) = at::<K>(p);
        if d.host.is_null() || d.active || !d.other.is_null() {
            fault(format!("{:?}: terminate не вовремя", o.kind));
        }
        d.host = null_mut();
        OK
    }
}
unsafe extern "system" fn controller_id(p: Ptr, out: *mut Uid) -> i32 {
    unsafe {
        *out = KNOBS;
        if at::<0>(p).0.kind == Kind::Synth { OK } else { NO }
    }
}
unsafe extern "system" fn io_mode(_: Ptr, _: i32) -> i32 {
    NOT_IMPLEMENTED
}
/// У каждого есть лишняя шина: программа не должна путать её с главной.
unsafe extern "system" fn bus_count(p: Ptr, media: i32, side: i32) -> i32 {
    match (unsafe { at::<0>(p).0.kind }, media, side) {
        (Kind::Synth, AUDIO, OUTPUT) | (Kind::Delay, AUDIO, INPUT) => 2,
        (Kind::Synth, EVENT, INPUT) | (Kind::Delay, AUDIO, OUTPUT) => 1,
        _ => 0,
    }
}
unsafe extern "system" fn bus_info(p: Ptr, media: i32, side: i32, i: i32, o: *mut BusInfo) -> i32 {
    unsafe {
        if i < 0 || i >= bus_count(p, media, side) {
            fault("нет такой шины");
            return BAD_ARGUMENT;
        }
        *o = BusInfo { media, direction: side, channels: if media == EVENT { 16 } else { 2 }, name: put_w("Bus"), kind: i, flags: (i == 0) as u32 };
        OK
    }
}
unsafe extern "system" fn routing(_: Ptr, _: Ptr, _: Ptr) -> i32 {
    NOT_IMPLEMENTED
}
unsafe extern "system" fn activate_bus(p: Ptr, media: i32, side: i32, i: i32, _: u8) -> i32 {
    unsafe {
        if at::<0>(p).1.active {
            fault("activateBus у включённого плагина");
        }
        if i < bus_count(p, media, side) { OK } else { BAD_ARGUMENT }
    }
}
unsafe extern "system" fn set_active(p: Ptr, on: u8) -> i32 {
    unsafe {
        let (_, d) = at::<0>(p);
        if d.processing {
            fault("setActive во время работы");
        }
        if on != 0 && d.setup.is_none() {
            fault("включён без настройки звука");
        }
        d.active = on != 0;
        d.voices.clear();
        d.line = vec![[0.0; 2]; (d.vals[1] * 4800.0).round() as usize];
        d.w = 0;
        OK
    }
}

unsafe fn write(s: Ptr, b: &[u8]) -> i32 {
    unsafe {
        let v = &**(s as *const *const StreamV);
        let mut n = 0;
        // Настройки пишутся по кускам, как это делают настоящие плагины.
        for c in b.chunks(5) {
            if (v.write)(s, c.as_ptr() as Ptr, c.len() as i32, &mut n) != OK || n != c.len() as i32 {
                fault("поток не принял настройки");
            }
        }
        OK
    }
}
unsafe fn read(s: Ptr) -> Vec<u8> {
    unsafe {
        let v = &**(s as *const *const StreamV);
        let (mut end, mut now) = (0i64, 9i64);
        (v.seek)(s, 0, 2, &mut end);
        (v.seek)(s, 0, 0, &mut now);
        let mut b = vec![0u8; end as usize];
        let mut n = 0;
        (v.read)(s, b.as_mut_ptr() as Ptr, b.len() as i32, &mut n);
        let mut one = 0u8;
        let mut more = 9;
        (v.read)(s, &mut one as *mut u8 as Ptr, 1, &mut more);
        if now != 0 || n as usize != b.len() || more != 0 {
            fault("поток читается неверно");
        }
        b
    }
}
fn parse(b: &[u8]) -> Option<[f64; COUNT]> {
    let b = b.strip_prefix(b"TSTP")?;
    let mut v = [0.0; COUNT];
    for (x, c) in v.iter_mut().zip(b.chunks_exact(8)) {
        *x = f64::from_le_bytes(c.try_into().ok()?);
    }
    Some(v)
}
unsafe extern "system" fn c_get_state(p: Ptr, s: Ptr) -> i32 {
    ui("getState");
    unsafe {
        let mut b = b"TSTP".to_vec();
        at::<0>(p).1.vals.iter().for_each(|v| b.extend(v.to_le_bytes()));
        write(s, &b)
    }
}
unsafe extern "system" fn c_set_state(p: Ptr, s: Ptr) -> i32 {
    ui("setState");
    unsafe {
        match parse(&read(s)) {
            Some(v) => at::<0>(p).1.vals = v,
            None => fault("чужие настройки"),
        }
        OK
    }
}

// ---------- Звук ----------

unsafe extern "system" fn set_arrangements(p: Ptr, i: *mut u64, ni: i32, o: *mut u64, no: i32) -> i32 {
    unsafe {
        let c = p.byte_sub(8);
        if at::<1>(p).1.active {
            fault("setBusArrangements у включённого плагина");
        }
        if ni != bus_count(c, AUDIO, INPUT) || no != bus_count(c, AUDIO, OUTPUT) {
            fault("не то число шин");
        }
        let all = (0..ni as usize).map(|k| *i.add(k)).chain((0..no as usize).map(|k| *o.add(k))).all(|x| x == STEREO);
        if all { OK } else { NO }
    }
}
unsafe extern "system" fn arrangement(p: Ptr, side: i32, i: i32, out: *mut u64) -> i32 {
    unsafe {
        *out = STEREO;
        if i < bus_count(p.byte_sub(8), AUDIO, side) { OK } else { BAD_ARGUMENT }
    }
}
unsafe extern "system" fn can_sample_size(_: Ptr, s: i32) -> i32 {
    if s == 0 { OK } else { NO }
}
unsafe extern "system" fn latency(p: Ptr) -> u32 {
    unsafe {
        let (o, d) = at::<1>(p);
        if o.kind == Kind::Delay { d.line.len() as u32 } else { 0 }
    }
}
unsafe extern "system" fn setup(p: Ptr, s: *mut Setup) -> i32 {
    unsafe {
        let (_, d) = at::<1>(p);
        if d.active {
            fault("setupProcessing у включённого плагина");
        }
        d.setup = Some(*s);
        OK
    }
}
unsafe extern "system" fn set_processing(p: Ptr, on: u8) -> i32 {
    unsafe {
        let (_, d) = at::<1>(p);
        if on != 0 && !d.active {
            fault("setProcessing до setActive");
        }
        d.processing = on != 0;
        OK
    }
}
unsafe extern "system" fn tail(_: Ptr) -> u32 {
    0
}

unsafe extern "system" fn process(p: Ptr, x: *mut ProcessData) -> i32 {
    unsafe {
        let (o, d) = at::<1>(p);
        let x = &mut *x;
        let c = p.byte_sub(8);
        let n = x.frames.max(0) as usize;
        let Some(s) = d.setup.filter(|_| d.active && d.processing) else {
            fault("process у выключенного плагина");
            return NO;
        };
        if x.frames < 0 || x.frames > s.most || x.sample_size != 0 || x.mode != s.mode {
            fault("блок не того размера");
        }
        if x.n_in != bus_count(c, AUDIO, INPUT) || x.n_out != bus_count(c, AUDIO, OUTPUT) {
            fault("process: не то число шин");
            return NO;
        }
        if !d.greeted {
            fault("половины плагина не познакомились");
        }
        let t = &*x.context;
        if t.state & TIME_VALID != TIME_VALID || t.sr != s.sr || !(5.0..1000.0).contains(&t.tempo) || t.bar > t.quarters + 1e-9 || t.count < 1 || t.unit < 1 {
            fault(format!("часы: темп {}, такт {} из {}, размер {}/{}", t.tempo, t.bar, t.quarters, t.count, t.unit));
        }
        // Ручки.
        let ch = &**(x.changes as *const *const ChangesV);
        for i in 0..(ch.count)(x.changes) {
            let q = (ch.get)(x.changes, i);
            let v = &**(q as *const *const QueueV);
            let k = (v.count)(q);
            let (mut a, mut val) = (0, 0.0);
            if k < 1 || (v.point)(q, k - 1, &mut a, &mut val) != OK || !(0.0..=1.0).contains(&val) {
                fault("пустая очередь ручки");
                continue;
            }
            match o.index((v.id)(q)) {
                Some(i) => d.vals[i] = val,
                None => fault("чужая ручка"),
            }
        }
        if n == 0 {
            return OK;
        }
        let bus = |b: *mut BusBuffers, k: usize| {
            let b = &*b.add(k);
            if b.channels != 2 {
                fault("не стерео");
            }
            (std::slice::from_raw_parts_mut(*b.data, n), std::slice::from_raw_parts_mut(*b.data.add(1), n))
        };
        let (l, r) = bus(x.outs, 0);
        if o.kind == Kind::Delay {
            let (il, ir) = bus(x.ins, 0);
            let g = (d.vals[0] * 2.0) as f32;
            for i in 0..n {
                let mut v = [il[i], ir[i]];
                if !d.line.is_empty() {
                    std::mem::swap(&mut v, &mut d.line[d.w]);
                    d.w = (d.w + 1) % d.line.len();
                }
                (l[i], r[i]) = (v[0] * g, v[1] * g);
            }
            return OK;
        }
        // Лишний выход громкий: если он попадёт в трек, это сразу видно.
        let (al, ar) = bus(x.outs, 1);
        al.fill(0.9);
        ar.fill(0.9);
        l.fill(0.0);
        r.fill(0.0);
        let ev = &**(x.events as *const *const EventsV);
        let total = (ev.count)(x.events);
        let (mut from, mut k) = (0usize, 0);
        loop {
            let mut e: Event = std::mem::zeroed();
            let to = if k < total && (ev.get)(x.events, k, &mut e) == OK { e.at.max(0) as usize } else { n };
            if to < from || to > n || (k < total && to >= n) {
                fault("ноты не по порядку");
            }
            let to = to.clamp(from, n);
            for v in d.voices.iter_mut() {
                for i in from..to {
                    let fade = if v.out < 0 { 1.0 } else { v.out as f64 / 240.0 };
                    let y = (v.ph.cos() * v.amp * fade * d.vals[0]) as f32;
                    l[i] += y;
                    r[i] += y;
                    v.ph += v.hz * std::f64::consts::TAU / s.sr;
                    if v.out > 0 {
                        v.out -= 1;
                    }
                }
            }
            d.voices.retain(|v| v.out != 0);
            from = to;
            if k >= total {
                break;
            }
            k += 1;
            match e.kind {
                NOTE_ON => {
                    let a = e.body.on;
                    let oct = (d.vals[1] * 2.0).round() - 1.0;
                    let hz = 440.0 * 2f64.powf((a.pitch as f64 - 69.0 + a.tuning as f64 / 100.0) / 12.0 + oct);
                    if d.voices.iter().any(|v| v.id == a.id && v.out < 0) {
                        fault("две ноты с одним номером");
                    }
                    d.voices.push(Voice { id: a.id, hz, ph: 0.0, amp: a.velocity as f64, out: -1 });
                }
                NOTE_OFF => {
                    let a = e.body.off;
                    match d.voices.iter_mut().find(|v| v.id == a.id && v.out < 0) {
                        Some(v) => v.out = 240,
                        None => fault("отпущена нота, которой не было"),
                    }
                }
                _ => fault("незнакомое событие"),
            }
        }
        // Показание: пик выхода.
        let pk = l.iter().fold(0.0f32, |m, x| m.max(x.abs())).min(1.0) as f64;
        let oc = &**(x.out_changes as *const *const ChangesV);
        let (id, mut i) = (102u32, 0);
        let q = (oc.push)(x.out_changes, &id, &mut i);
        if q.is_null() {
            fault("некуда писать показания");
        } else {
            ((**(q as *const *const QueueV)).push)(q, 0, pk, &mut i);
        }
        if d.vals[3] > 0.5 {
            l[n / 2] = f32::NAN;
        }
        OK
    }
}

// ---------- Ручки ----------

unsafe extern "system" fn set_component_state(p: Ptr, s: Ptr) -> i32 {
    ui("setComponentState");
    unsafe {
        match parse(&read(s)) {
            Some(v) => at::<2>(p).1.shown = v,
            None => fault("чужие настройки в окне"),
        }
        OK
    }
}
unsafe extern "system" fn e_set_state(p: Ptr, s: Ptr) -> i32 {
    ui("setState окна");
    unsafe {
        at::<2>(p).1.skin = read(s).first().copied().unwrap_or(0);
        OK
    }
}
unsafe extern "system" fn e_get_state(p: Ptr, s: Ptr) -> i32 {
    ui("getState окна");
    unsafe {
        let k = at::<2>(p).1.skin;
        write(s, &[k])
    }
}
unsafe extern "system" fn e_count(p: Ptr) -> i32 {
    unsafe { at::<2>(p).0.params() as i32 }
}
unsafe extern "system" fn e_info(p: Ptr, i: i32, out: *mut ParamInfo) -> i32 {
    unsafe {
        let (o, _) = at::<2>(p);
        let delay = o.kind == Kind::Delay;
        let (name, steps, def, flags) = match i {
            0 if delay => ("Gain".to_string(), 0, 0.5, CAN_AUTOMATE),
            1 if delay => ("Lookahead".into(), 0, 0.2, CAN_AUTOMATE),
            0 => ("Level".into(), 0, 0.5, CAN_AUTOMATE),
            1 => ("Octave".into(), 2, 0.5, CAN_AUTOMATE),
            2 => ("Peak".into(), 0, 0.0, READ_ONLY),
            3 => ("Break the sound".into(), 1, 0.0, HIDDEN),
            _ => (format!("Slot {}", i - 3), 0, 0.0, CAN_AUTOMATE),
        };
        *out = ParamInfo { id: 100 + i as u32, title: put_w(&name), short: put_w(&name), units: put_w(""), steps, def, unit: 0, flags };
        if (i as usize) < o.params() { OK } else { BAD_ARGUMENT }
    }
}
unsafe extern "system" fn e_text(p: Ptr, id: u32, v: f64, out: *mut Text) -> i32 {
    unsafe {
        let (o, _) = at::<2>(p);
        let t = match (o.kind, id) {
            (Kind::Delay, 101) => format!("{} samples", (v * 4800.0).round()),
            (Kind::Knobs, 101) => format!("{:+}", (v * 2.0).round() - 1.0),
            _ => format!("{:.0} %", v * 100.0),
        };
        *out = put_w(&t);
        OK
    }
}
unsafe extern "system" fn e_parse(_: Ptr, _: u32, _: *mut u16, _: *mut f64) -> i32 {
    NOT_IMPLEMENTED
}
unsafe extern "system" fn e_plain(_: Ptr, _: u32, v: f64) -> f64 {
    v
}
unsafe extern "system" fn e_get(p: Ptr, id: u32) -> f64 {
    unsafe {
        let (o, d) = at::<2>(p);
        o.index(id).map_or(0.0, |i| d.shown[i])
    }
}
unsafe extern "system" fn e_set(p: Ptr, id: u32, v: f64) -> i32 {
    ui("setParamNormalized");
    unsafe {
        let (o, d) = at::<2>(p);
        let Some(i) = o.index(id) else { return BAD_ARGUMENT };
        let moved = d.shown[i] != v;
        d.shown[i] = v;
        if moved && o.kind == Kind::Delay && i == 1 && !d.handler.is_null() {
            let h = d.handler;
            ((**(h as *const *const HandlerV)).restart)(h, LATENCY_CHANGED);
        }
        OK
    }
}
unsafe extern "system" fn set_handler(p: Ptr, h: Ptr) -> i32 {
    ui("setComponentHandler");
    unsafe {
        at::<2>(p).1.handler = h;
        OK
    }
}

// ---------- Знакомство половин ----------

unsafe extern "system" fn connect(p: Ptr, other: Ptr) -> i32 {
    ui("connect");
    unsafe {
        let (o, d) = at::<3>(p);
        d.other = other;
        if o.kind == Kind::Knobs {
            // Окно посылает звуку сообщение со всеми видами значений.
            let h = &**(d.host as *const *const HostV);
            let mut m = null_mut();
            if (h.create)(d.host, &MESSAGE, &MESSAGE, &mut m) != OK {
                fault("нет сообщений");
                return OK;
            }
            let mv = &**(m as *const *const MessageV);
            (mv.set_id)(m, c"hello".as_ptr());
            let a = (mv.attributes)(m);
            let av = &**(a as *const *const AttributesV);
            let text: Vec<u16> = "привет".encode_utf16().chain([0]).collect();
            (av.set_int)(a, c"int".as_ptr(), -7);
            (av.set_float)(a, c"float".as_ptr(), 0.25);
            (av.set_string)(a, c"text".as_ptr(), text.as_ptr());
            (av.set_binary)(a, c"bytes".as_ptr(), [1u8, 2, 3].as_ptr() as Ptr, 3);
            ((**(other as *const *const PointV)).notify)(other, m);
            (mv.base.release)(m);
        }
        OK
    }
}
unsafe extern "system" fn disconnect(p: Ptr, _: Ptr) -> i32 {
    unsafe {
        at::<3>(p).1.other = null_mut();
        OK
    }
}
unsafe extern "system" fn notify(p: Ptr, m: Ptr) -> i32 {
    unsafe {
        let mv = &**(m as *const *const MessageV);
        let a = (mv.attributes)(m);
        let av = &**(a as *const *const AttributesV);
        let (mut i, mut f, mut t, mut b, mut n) = (0i64, 0.0f64, [9u16; 16], std::ptr::null(), 0u32);
        let ok = CStr::from_ptr((mv.id)(m)) == c"hello"
            && (av.get_int)(a, c"int".as_ptr(), &mut i) == OK
            && (av.get_float)(a, c"float".as_ptr(), &mut f) == OK
            && (av.get_string)(a, c"text".as_ptr(), t.as_mut_ptr(), 32) == OK
            && (av.get_binary)(a, c"bytes".as_ptr(), &mut b, &mut n) == OK
            && (av.get_int)(a, c"nothing".as_ptr(), &mut i) != OK;
        if ok && i == -7 && f == 0.25 && wide(&t) == "привет" && std::slice::from_raw_parts(b as *const u8, n as usize) == [1, 2, 3] {
            at::<3>(p).1.greeted = true;
        } else {
            fault("сообщение дошло с ошибкой");
        }
        OK
    }
}

// ---------- Окно ----------

#[repr(C)]
struct View {
    v: &'static ViewV,
    s: &'static ScaleV,
    refs: AtomicU32,
    owner: Ptr,
    frame: Cell<Ptr>,
    hwnd: Cell<HWND>,
    size: Cell<(i32, i32)>,
    scaled: Cell<bool>,
}

static VIEW_V: ViewV = ViewV {
    base: UnknownV { query: v_query::<0>, add: v_add::<0>, release: v_release::<0> },
    supports: v_supports,
    attached: v_attached,
    removed: v_removed,
    wheel: v_wheel,
    key_down: v_key,
    key_up: v_key,
    size: v_size,
    on_size: v_on_size,
    focus: v_focus,
    set_frame: v_frame,
    can_resize: v_can,
    check_size: v_check,
};
static SCALE_V: ScaleV = ScaleV { base: UnknownV { query: v_query::<1>, add: v_add::<1>, release: v_release::<1> }, set_scale: v_scale };

unsafe extern "system" fn create_view(p: Ptr, name: *const c_char) -> Ptr {
    ui("createView");
    unsafe {
        // У эффекта своего окна нет: такие плагины тоже бывают.
        if CStr::from_ptr(name) != c"editor" || at::<2>(p).0.kind == Kind::Delay {
            return null_mut();
        }
        add::<2>(p);
        ALIVE.fetch_add(1, Relaxed);
        let v = View { v: &VIEW_V, s: &SCALE_V, refs: AtomicU32::new(1), owner: p, frame: Cell::new(null_mut()), hwnd: Cell::default(), size: Cell::new((480, 200)), scaled: Cell::new(false) };
        Box::into_raw(Box::new(v)) as Ptr
    }
}
unsafe fn view<'a, const K: usize>(p: Ptr) -> &'a View {
    unsafe { &*(p.byte_sub(K * 8) as *const View) }
}
unsafe extern "system" fn v_query<const K: usize>(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe {
        let first = p.byte_sub(K * 8);
        *out = match *id {
            UNKNOWN | VIEW => first,
            SCALE => first.byte_add(8),
            _ => {
                *out = null_mut();
                return NO_INTERFACE;
            }
        };
        v_add::<K>(p);
        OK
    }
}
unsafe extern "system" fn v_add<const K: usize>(p: Ptr) -> u32 {
    unsafe { view::<K>(p).refs.fetch_add(1, Relaxed) + 1 }
}
unsafe extern "system" fn v_release<const K: usize>(p: Ptr) -> u32 {
    unsafe {
        let v = view::<K>(p);
        let left = v.refs.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            if !v.hwnd.get().is_invalid() || !v.frame.get().is_null() {
                fault("окно удалено без removed");
            }
            release::<2>(v.owner);
            ALIVE.fetch_sub(1, Relaxed);
            drop(Box::from_raw(p.byte_sub(K * 8) as *mut View));
        }
        left
    }
}
unsafe extern "system" fn v_supports(_: Ptr, t: *const c_char) -> i32 {
    if unsafe { CStr::from_ptr(t) } == c"HWND" { OK } else { NO }
}
unsafe extern "system" fn v_wheel(_: Ptr, _: f32) -> i32 {
    NO
}
unsafe extern "system" fn v_key(_: Ptr, _: u16, _: i16, _: i16) -> i32 {
    NO
}
unsafe extern "system" fn v_focus(_: Ptr, _: u8) -> i32 {
    OK
}
unsafe extern "system" fn v_can(_: Ptr) -> i32 {
    OK
}
unsafe extern "system" fn v_check(_: Ptr, _: *mut Rect) -> i32 {
    OK
}
unsafe extern "system" fn v_scale(p: Ptr, k: f32) -> i32 {
    unsafe {
        let v = view::<1>(p);
        if v.hwnd.get().is_invalid() && !v.scaled.replace(true) {
            v.size.set(((480.0 * k) as i32, (200.0 * k) as i32));
        }
        OK
    }
}
unsafe extern "system" fn v_size(p: Ptr, r: *mut Rect) -> i32 {
    unsafe {
        let (right, bottom) = view::<0>(p).size.get();
        *r = Rect { left: 0, top: 0, right, bottom };
        OK
    }
}
unsafe extern "system" fn v_on_size(p: Ptr, r: *mut Rect) -> i32 {
    ui("onSize");
    unsafe {
        let v = view::<0>(p);
        let r = *r;
        v.size.set((r.right - r.left, r.bottom - r.top));
        if !v.hwnd.get().is_invalid() {
            let _ = MoveWindow(v.hwnd.get(), 0, 0, r.right - r.left, r.bottom - r.top, true);
        }
        OK
    }
}
unsafe extern "system" fn v_frame(p: Ptr, f: Ptr) -> i32 {
    unsafe {
        view::<0>(p).frame.set(f);
        OK
    }
}
unsafe extern "system" fn v_attached(p: Ptr, parent: Ptr, _: *const c_char) -> i32 {
    ui("attached");
    unsafe {
        let v = view::<0>(p);
        if v.frame.get().is_null() {
            fault("окно открыто без рамки");
        }
        let h = me();
        let c = WNDCLASSW { lpfnWndProc: Some(paint), hInstance: h.into(), lpszClassName: w!("TaktoniaTestView"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&c);
        let (wide_, tall) = v.size.get();
        let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("TaktoniaTestView"), w!(""), WS_CHILD | WS_VISIBLE, 0, 0, wide_, tall, Some(HWND(parent)), None, Some(h.into()), None) else { return NO };
        v.hwnd.set(hwnd);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, p as isize);
        SetTimer(Some(hwnd), 1, 50, None);
        OK
    }
}
unsafe extern "system" fn v_removed(p: Ptr) -> i32 {
    ui("removed");
    unsafe {
        let h = view::<0>(p).hwnd.replace(HWND::default());
        if h.is_invalid() || !IsWindow(Some(h)).as_bool() {
            fault("removed после того, как окно уже уничтожено");
        }
        SetWindowLongPtrW(h, GWLP_USERDATA, 0);
        let _ = DestroyWindow(h);
        OK
    }
}

unsafe extern "system" fn paint(h: HWND, m: u32, wp: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let p = GetWindowLongPtrW(h, GWLP_USERDATA) as Ptr;
        if p.is_null() {
            return DefWindowProcW(h, m, wp, l);
        }
        let v = view::<0>(p);
        let (o, d) = at::<2>(v.owner);
        let (wide_, tall) = v.size.get();
        let rows = o.params().min(3) as i32;
        match m {
            WM_TIMER => {
                let _ = InvalidateRect(Some(h), None, false);
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let fill = |r: RECT, c: u32| {
                    let b = CreateSolidBrush(COLORREF(c));
                    FillRect(dc, &r, b);
                    let _ = DeleteObject(b.into());
                };
                for i in 0..rows {
                    let (a, b) = (tall * i / rows, tall * (i + 1) / rows);
                    let x = (wide_ as f64 * d.shown[i as usize]) as i32;
                    fill(RECT { left: 0, top: a, right: x, bottom: b - 4 }, 0x00C0_9040 + 0x30 * i as u32);
                    fill(RECT { left: x, top: a, right: wide_, bottom: b - 4 }, 0x0040_4040);
                    fill(RECT { left: 0, top: b - 4, right: wide_, bottom: b }, 0x0020_2020);
                }
                let _ = EndPaint(h, &ps);
            }
            // Щелчок ставит ручку, правая кнопка просит окно побольше.
            WM_LBUTTONDOWN => {
                let (x, y) = ((l.0 & 0xFFFF) as i32, (l.0 >> 16 & 0xFFFF) as i32);
                let i = (y * rows / tall.max(1)).clamp(0, rows - 1) as u32;
                let val = (x as f64 / wide_.max(1) as f64).clamp(0.0, 1.0);
                let hp = d.handler;
                let hv = &**(hp as *const *const HandlerV);
                (hv.begin)(hp, 100 + i);
                e_set(v.owner, 100 + i, val);
                (hv.perform)(hp, 100 + i, val);
                (hv.end)(hp, 100 + i);
            }
            WM_RBUTTONDOWN => {
                let f = v.frame.get();
                let want = (wide_ + 160, tall + 100);
                let mut r = Rect { left: 0, top: 0, right: want.0, bottom: want.1 };
                if ((**(f as *const *const FrameV)).resize)(f, p, &mut r) != OK || v.size.get() != want {
                    fault("окно не выросло");
                }
            }
            _ => return DefWindowProcW(h, m, wp, l),
        }
        LRESULT(0)
    }
}
