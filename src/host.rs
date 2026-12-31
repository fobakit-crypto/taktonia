//! Объекты, которые программа даёт плагину: потоки байтов, списки нот и ручек, сообщения.
use std::cell::{Cell, UnsafeCell};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::vst3::*;

/// Отвечает на вопрос «умеешь ли ты это?».
unsafe fn answer(this: Ptr, id: *const Uid, out: *mut Ptr, own: &Uid) -> i32 {
    unsafe {
        if id.is_null() || out.is_null() {
            return BAD_ARGUMENT;
        }
        let yes = *id == UNKNOWN || *id == *own;
        *out = if yes { this } else { null_mut() };
        if yes { OK } else { NO_INTERFACE }
    }
}

// Объекты, которые живут дольше плагина, ссылок не считают.
unsafe extern "system" fn stay(_: Ptr) -> u32 {
    1
}

/// Объект, который живёт, пока на него ссылаются.
#[repr(C)]
struct Shared<V: 'static, T> {
    v: &'static V,
    refs: AtomicU32,
    data: T,
}

impl<V: 'static, T> Shared<V, T> {
    fn make(v: &'static V, data: T) -> Ptr {
        Box::into_raw(Box::new(Self { v, refs: AtomicU32::new(1), data })) as Ptr
    }
    unsafe fn at<'a>(p: Ptr) -> &'a T {
        unsafe { &(*(p as *const Self)).data }
    }
}

unsafe extern "system" fn add<V: 'static, T>(p: Ptr) -> u32 {
    unsafe { (*(p as *const Shared<V, T>)).refs.fetch_add(1, Relaxed) + 1 }
}

unsafe extern "system" fn drop_ref<V: 'static, T>(p: Ptr) -> u32 {
    unsafe {
        let left = (*(p as *const Shared<V, T>)).refs.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(p as *mut Shared<V, T>));
        }
        left
    }
}

// ---------- Байты настроек ----------

type Bytes = UnsafeCell<(Vec<u8>, usize)>;

/// Поток байтов, в который плагин пишет настройки и из которого читает.
pub struct Stream(Com<StreamV>);

static STREAM_V: StreamV = StreamV {
    base: UnknownV { query: stream_query, add: add::<StreamV, Bytes>, release: drop_ref::<StreamV, Bytes> },
    read: stream_read,
    write: stream_write,
    seek: stream_seek,
    tell: stream_tell,
};

impl Stream {
    pub fn new(d: Vec<u8>) -> Self {
        unsafe { Self(Com::own(Shared::make(&STREAM_V, Bytes::new((d, 0)))).expect("новый объект")) }
    }
    pub fn raw(&self) -> Ptr {
        self.0.raw()
    }
    pub fn take(self) -> Vec<u8> {
        unsafe { std::mem::take(&mut (*Shared::<StreamV, Bytes>::at(self.0.raw()).get()).0) }
    }
}

unsafe extern "system" fn stream_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe {
        let r = answer(p, id, out, &STREAM);
        if r == OK {
            add::<StreamV, Bytes>(p);
        }
        r
    }
}

unsafe extern "system" fn stream_read(p: Ptr, to: Ptr, n: i32, done: *mut i32) -> i32 {
    unsafe {
        let (d, at) = &mut *Shared::<StreamV, Bytes>::at(p).get();
        let k = d.len().saturating_sub(*at).min(n.max(0) as usize);
        if k > 0 {
            std::ptr::copy_nonoverlapping(d.as_ptr().add(*at), to as *mut u8, k);
        }
        *at += k;
        if !done.is_null() {
            *done = k as i32;
        }
        OK
    }
}

unsafe extern "system" fn stream_write(p: Ptr, from: Ptr, n: i32, done: *mut i32) -> i32 {
    unsafe {
        let (d, at) = &mut *Shared::<StreamV, Bytes>::at(p).get();
        let n = n.max(0) as usize;
        if d.len() < *at + n {
            d.resize(*at + n, 0);
        }
        if n > 0 {
            std::ptr::copy_nonoverlapping(from as *const u8, d.as_mut_ptr().add(*at), n);
        }
        *at += n;
        if !done.is_null() {
            *done = n as i32;
        }
        OK
    }
}

unsafe extern "system" fn stream_seek(p: Ptr, to: i64, mode: i32, now: *mut i64) -> i32 {
    unsafe {
        let (d, at) = &mut *Shared::<StreamV, Bytes>::at(p).get();
        let base = match mode {
            0 => 0,
            1 => *at as i64,
            2 => d.len() as i64,
            _ => return BAD_ARGUMENT,
        };
        let Some(x) = base.checked_add(to).filter(|x| (0..1 << 32).contains(x)) else { return BAD_ARGUMENT };
        *at = x as usize;
        if !now.is_null() {
            *now = x;
        }
        OK
    }
}

unsafe extern "system" fn stream_tell(p: Ptr, now: *mut i64) -> i32 {
    unsafe {
        if now.is_null() {
            return BAD_ARGUMENT;
        }
        *now = (*Shared::<StreamV, Bytes>::at(p).get()).1 as i64;
        OK
    }
}

// ---------- Сообщения между половинами плагина ----------

enum Value {
    Int(i64),
    Float(f64),
    Text(Vec<u16>),
    Bytes(Vec<u8>),
}

type Values = Mutex<HashMap<CString, Value>>;

static ATTRIBUTES_V: AttributesV = AttributesV {
    base: UnknownV { query: attr_query, add: add::<AttributesV, Values>, release: drop_ref::<AttributesV, Values> },
    set_int: attr_set_int,
    get_int: attr_get_int,
    set_float: attr_set_float,
    get_float: attr_get_float,
    set_string: attr_set_string,
    get_string: attr_get_string,
    set_binary: attr_set_binary,
    get_binary: attr_get_binary,
};

unsafe extern "system" fn attr_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe {
        let r = answer(p, id, out, &ATTRIBUTES);
        if r == OK {
            add::<AttributesV, Values>(p);
        }
        r
    }
}

unsafe fn put(p: Ptr, id: *const c_char, v: Value) -> i32 {
    unsafe {
        if id.is_null() {
            return BAD_ARGUMENT;
        }
        let Ok(mut m) = Shared::<AttributesV, Values>::at(p).lock() else { return NO };
        m.insert(CStr::from_ptr(id).to_owned(), v);
        OK
    }
}

unsafe fn look(p: Ptr, id: *const c_char, f: &mut dyn FnMut(&Value) -> bool) -> i32 {
    unsafe {
        if id.is_null() {
            return BAD_ARGUMENT;
        }
        let Ok(m) = Shared::<AttributesV, Values>::at(p).lock() else { return NO };
        if m.get(CStr::from_ptr(id)).is_some_and(f) { OK } else { NO }
    }
}

unsafe extern "system" fn attr_set_int(p: Ptr, id: *const c_char, v: i64) -> i32 {
    unsafe { put(p, id, Value::Int(v)) }
}
unsafe extern "system" fn attr_get_int(p: Ptr, id: *const c_char, out: *mut i64) -> i32 {
    unsafe {
        look(p, id, &mut |v| match v {
            Value::Int(x) => {
                *out = *x;
                true
            }
            _ => false,
        })
    }
}
unsafe extern "system" fn attr_set_float(p: Ptr, id: *const c_char, v: f64) -> i32 {
    unsafe { put(p, id, Value::Float(v)) }
}
unsafe extern "system" fn attr_get_float(p: Ptr, id: *const c_char, out: *mut f64) -> i32 {
    unsafe {
        look(p, id, &mut |v| match v {
            Value::Float(x) => {
                *out = *x;
                true
            }
            _ => false,
        })
    }
}
unsafe extern "system" fn attr_set_string(p: Ptr, id: *const c_char, v: *const u16) -> i32 {
    unsafe {
        if v.is_null() {
            return BAD_ARGUMENT;
        }
        let n = (0..1 << 20).find(|i| *v.add(*i) == 0).unwrap_or(0);
        put(p, id, Value::Text(std::slice::from_raw_parts(v, n).to_vec()))
    }
}
unsafe extern "system" fn attr_get_string(p: Ptr, id: *const c_char, out: *mut u16, size: u32) -> i32 {
    unsafe {
        let room = size as usize / 2;
        if out.is_null() || room == 0 {
            return BAD_ARGUMENT;
        }
        look(p, id, &mut |v| match v {
            Value::Text(x) => {
                let n = x.len().min(room - 1);
                std::ptr::copy_nonoverlapping(x.as_ptr(), out, n);
                *out.add(n) = 0;
                true
            }
            _ => false,
        })
    }
}
unsafe extern "system" fn attr_set_binary(p: Ptr, id: *const c_char, d: Ptr, n: u32) -> i32 {
    unsafe {
        let v = if d.is_null() || n == 0 { vec![] } else { std::slice::from_raw_parts(d as *const u8, n as usize).to_vec() };
        put(p, id, Value::Bytes(v))
    }
}
unsafe extern "system" fn attr_get_binary(p: Ptr, id: *const c_char, out: *mut *const c_void, n: *mut u32) -> i32 {
    unsafe {
        look(p, id, &mut |v| match v {
            // Байты остаются на месте, пока живо сообщение.
            Value::Bytes(x) => {
                *out = x.as_ptr() as *const c_void;
                *n = x.len() as u32;
                true
            }
            _ => false,
        })
    }
}

struct Letter {
    id: Mutex<CString>,
    attributes: Ptr,
}

impl Drop for Letter {
    fn drop(&mut self) {
        unsafe {
            drop_ref::<AttributesV, Values>(self.attributes);
        }
    }
}

static MESSAGE_V: MessageV = MessageV {
    base: UnknownV { query: msg_query, add: add::<MessageV, Letter>, release: drop_ref::<MessageV, Letter> },
    id: msg_id,
    set_id: msg_set_id,
    attributes: msg_attributes,
};

unsafe extern "system" fn msg_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe {
        let r = answer(p, id, out, &MESSAGE);
        if r == OK {
            add::<MessageV, Letter>(p);
        }
        r
    }
}
unsafe extern "system" fn msg_id(p: Ptr) -> *const c_char {
    unsafe { Shared::<MessageV, Letter>::at(p).id.lock().map_or(c"".as_ptr(), |s| s.as_ptr()) }
}
unsafe extern "system" fn msg_set_id(p: Ptr, id: *const c_char) {
    unsafe {
        if let (false, Ok(mut s)) = (id.is_null(), Shared::<MessageV, Letter>::at(p).id.lock()) {
            *s = CStr::from_ptr(id).to_owned();
        }
    }
}
unsafe extern "system" fn msg_attributes(p: Ptr) -> Ptr {
    unsafe { Shared::<MessageV, Letter>::at(p).attributes }
}

// ---------- Сама программа ----------

#[repr(C)]
struct HostObj {
    v: &'static HostV,
}

static HOST_V: HostV = HostV { base: UnknownV { query: host_query, add: stay, release: stay }, name: host_name, create: host_create };
static HOST_OBJ: HostObj = HostObj { v: &HOST_V };

/// То, чем программа представляется плагину.
pub fn host() -> Ptr {
    &HOST_OBJ as *const HostObj as Ptr
}

unsafe extern "system" fn host_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe { answer(p, id, out, &HOST) }
}
unsafe extern "system" fn host_name(_: Ptr, out: *mut Text) -> i32 {
    unsafe {
        if out.is_null() {
            return BAD_ARGUMENT;
        }
        let mut t: Text = [0; 128];
        for (a, b) in t.iter_mut().zip("Taktonia".encode_utf16()) {
            *a = b;
        }
        *out = t;
        OK
    }
}
unsafe extern "system" fn host_create(_: Ptr, cid: *const Uid, _iid: *const Uid, out: *mut Ptr) -> i32 {
    unsafe {
        if cid.is_null() || out.is_null() {
            return BAD_ARGUMENT;
        }
        let attributes = || Shared::make(&ATTRIBUTES_V, Values::default());
        *out = match *cid {
            MESSAGE => Shared::make(&MESSAGE_V, Letter { id: Mutex::default(), attributes: attributes() }),
            ATTRIBUTES => attributes(),
            _ => {
                *out = null_mut();
                return NO_INTERFACE;
            }
        };
        OK
    }
}

// ---------- Что плагин рассказывает о своих ручках ----------

/// Будит интерфейс, когда в окне плагина что-то изменилось.
pub static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
static BORN: OnceLock<Instant> = OnceLock::new();

pub fn millis() -> u64 {
    BORN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn wake() {
    if let Some(w) = WAKE.get() {
        w();
    }
}

/// Почтовый ящик между окном плагина, звуковым потоком и программой.
#[derive(Default)]
pub struct Wire {
    /// Ручки, которые покрутили в окне: их ждёт звуковая половина.
    pub edits: Mutex<Vec<(u32, f64)>>,
    /// Значения, которые сообщила звуковая половина: их покажет окно.
    pub shown: Mutex<Vec<(u32, f64)>>,
    /// Последняя тронутая ручка, номер плюс один.
    pub touched: AtomicU64,
    pub changed: AtomicBool,
    pub restart: AtomicI32,
    /// Когда в последний раз что-то меняли.
    pub at: AtomicU64,
}

impl Wire {
    pub fn edit(&self, id: u32, v: f64) {
        if let Ok(mut e) = self.edits.lock() {
            match e.iter_mut().find(|x| x.0 == id) {
                Some(x) => x.1 = v,
                None => e.push((id, v)),
            }
        }
        self.touched.store(id as u64 + 1, Relaxed);
        self.dirty();
    }
    pub fn dirty(&self) {
        self.at.store(millis(), Relaxed);
        self.changed.store(true, Relaxed);
    }
}

#[repr(C)]
pub struct Handler {
    v: &'static HandlerV,
    v2: &'static Handler2V,
    pub wire: Wire,
}

static HANDLER_V: HandlerV =
    HandlerV { base: UnknownV { query: handler_query, add: stay, release: stay }, begin: handler_begin, perform: handler_perform, end: handler_end, restart: handler_restart };
static HANDLER2_V: Handler2V =
    Handler2V { base: UnknownV { query: handler2_query, add: stay, release: stay }, dirty: handler_dirty, open_editor: handler_open, start_group: handler_group, finish_group: handler_group };

impl Handler {
    /// Плагин может вспомнить об этом объекте когда угодно, поэтому он не удаляется.
    pub fn forever() -> &'static Self {
        Box::leak(Box::new(Self { v: &HANDLER_V, v2: &HANDLER2_V, wire: Wire::default() }))
    }
    pub fn raw(&self) -> Ptr {
        self as *const Self as Ptr
    }
    unsafe fn first<'a>(p: Ptr) -> &'a Self {
        unsafe { &*(p as *const Self) }
    }
    unsafe fn second<'a>(p: Ptr) -> &'a Self {
        unsafe { &*(p.byte_sub(std::mem::offset_of!(Self, v2)) as *const Self) }
    }
    unsafe fn query(&self, id: *const Uid, out: *mut Ptr) -> i32 {
        unsafe {
            if !id.is_null() && !out.is_null() && *id == HANDLER2 {
                *out = &self.v2 as *const _ as Ptr;
                return OK;
            }
            answer(self.raw(), id, out, &HANDLER)
        }
    }
}

unsafe extern "system" fn handler_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe { Handler::first(p).query(id, out) }
}
unsafe extern "system" fn handler2_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe { Handler::second(p).query(id, out) }
}
unsafe extern "system" fn handler_begin(p: Ptr, id: u32) -> i32 {
    unsafe {
        Handler::first(p).wire.touched.store(id as u64 + 1, Relaxed);
        OK
    }
}
unsafe extern "system" fn handler_perform(p: Ptr, id: u32, v: f64) -> i32 {
    unsafe {
        Handler::first(p).wire.edit(id, v);
        wake();
        OK
    }
}
unsafe extern "system" fn handler_end(p: Ptr, _: u32) -> i32 {
    unsafe {
        Handler::first(p).wire.at.store(millis(), Relaxed);
        OK
    }
}
unsafe extern "system" fn handler_restart(p: Ptr, flags: i32) -> i32 {
    unsafe {
        Handler::first(p).wire.restart.fetch_or(flags, Relaxed);
        wake();
        OK
    }
}
unsafe extern "system" fn handler_dirty(p: Ptr, on: u8) -> i32 {
    unsafe {
        if on != 0 {
            Handler::second(p).wire.dirty();
            wake();
        }
        OK
    }
}
unsafe extern "system" fn handler_open(_: Ptr, _: *const c_char) -> i32 {
    NOT_IMPLEMENTED
}
unsafe extern "system" fn handler_group(_: Ptr) -> i32 {
    OK
}

// ---------- Ноты одного блока ----------

#[repr(C)]
pub struct Events {
    v: &'static EventsV,
    list: UnsafeCell<Vec<Event>>,
}

static EVENTS_V: EventsV = EventsV { base: UnknownV { query: events_query, add: stay, release: stay }, count: events_count, get: events_get, push: events_push };

impl Events {
    pub fn new(room: usize) -> Box<Self> {
        Box::new(Self { v: &EVENTS_V, list: UnsafeCell::new(Vec::with_capacity(room)) })
    }
    pub fn list(&mut self) -> &mut Vec<Event> {
        self.list.get_mut()
    }
}

unsafe extern "system" fn events_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe { answer(p, id, out, &EVENTS) }
}
unsafe extern "system" fn events_count(p: Ptr) -> i32 {
    unsafe { (*(*(p as *const Events)).list.get()).len() as i32 }
}
unsafe extern "system" fn events_get(p: Ptr, i: i32, out: *mut Event) -> i32 {
    unsafe {
        let v = &*(*(p as *const Events)).list.get();
        match v.get(i as usize) {
            Some(e) if !out.is_null() => {
                *out = *e;
                OK
            }
            _ => BAD_ARGUMENT,
        }
    }
}
unsafe extern "system" fn events_push(p: Ptr, e: *mut Event) -> i32 {
    unsafe {
        let v = &mut *(*(p as *const Events)).list.get();
        if e.is_null() || v.len() == v.capacity() {
            return NO;
        }
        v.push(*e);
        OK
    }
}

// ---------- Движения ручек внутри блока ----------

const POINTS: usize = 8;

#[repr(C)]
pub struct Queue {
    v: &'static QueueV,
    id: Cell<u32>,
    n: Cell<usize>,
    pts: UnsafeCell<[(i32, f64); POINTS]>,
}

#[repr(C)]
pub struct Changes {
    v: &'static ChangesV,
    used: Cell<usize>,
    all: Vec<Queue>,
}

static QUEUE_V: QueueV = QueueV { base: UnknownV { query: queue_query, add: stay, release: stay }, id: queue_id, count: queue_count, point: queue_point, push: queue_push };
static CHANGES_V: ChangesV = ChangesV { base: UnknownV { query: changes_query, add: stay, release: stay }, count: changes_count, get: changes_get, push: changes_push };

impl Changes {
    pub fn new(room: usize) -> Box<Self> {
        let all = (0..room.max(1)).map(|_| Queue { v: &QUEUE_V, id: Cell::new(0), n: Cell::new(0), pts: UnsafeCell::new([(0, 0.0); POINTS]) }).collect();
        Box::new(Self { v: &CHANGES_V, used: Cell::new(0), all })
    }
    pub fn clear(&self) {
        self.used.set(0);
    }
    pub fn is_empty(&self) -> bool {
        self.used.get() == 0
    }
    pub fn full(&self) -> bool {
        self.used.get() == self.all.len()
    }
    fn open(&self, id: u32) -> (usize, &Queue) {
        let n = self.used.get();
        if let Some(i) = self.all[..n].iter().position(|q| q.id.get() == id) {
            return (i, &self.all[i]);
        }
        // Когда места нет, последняя очередь занимает чужое: лучше потерять показание, чем уронить плагин.
        let i = n.min(self.all.len() - 1);
        self.used.set((n + 1).min(self.all.len()));
        self.all[i].id.set(id);
        self.all[i].n.set(0);
        (i, &self.all[i])
    }
    pub fn set(&self, id: u32, v: f64) {
        self.open(id).1.push(0, v);
    }
    /// Последнее значение каждой ручки.
    pub fn last(&self) -> impl Iterator<Item = (u32, f64)> {
        self.all[..self.used.get()].iter().filter(|q| q.n.get() > 0).map(|q| (q.id.get(), unsafe { (*q.pts.get())[q.n.get() - 1].1 }))
    }
}

impl Queue {
    fn push(&self, at: i32, v: f64) -> usize {
        let i = self.n.get().min(POINTS - 1);
        unsafe {
            (*self.pts.get())[i] = (at, v);
        }
        self.n.set(i + 1);
        i
    }
}

unsafe extern "system" fn queue_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe { answer(p, id, out, &QUEUE) }
}
unsafe extern "system" fn queue_id(p: Ptr) -> u32 {
    unsafe { (*(p as *const Queue)).id.get() }
}
unsafe extern "system" fn queue_count(p: Ptr) -> i32 {
    unsafe { (*(p as *const Queue)).n.get() as i32 }
}
unsafe extern "system" fn queue_point(p: Ptr, i: i32, at: *mut i32, v: *mut f64) -> i32 {
    unsafe {
        let q = &*(p as *const Queue);
        if i < 0 || i as usize >= q.n.get() || at.is_null() || v.is_null() {
            return BAD_ARGUMENT;
        }
        (*at, *v) = (*q.pts.get())[i as usize];
        OK
    }
}
unsafe extern "system" fn queue_push(p: Ptr, at: i32, v: f64, i: *mut i32) -> i32 {
    unsafe {
        let k = (*(p as *const Queue)).push(at, v);
        if !i.is_null() {
            *i = k as i32;
        }
        OK
    }
}
unsafe extern "system" fn changes_query(p: Ptr, id: *const Uid, out: *mut Ptr) -> i32 {
    unsafe { answer(p, id, out, &CHANGES) }
}
unsafe extern "system" fn changes_count(p: Ptr) -> i32 {
    unsafe { (*(p as *const Changes)).used.get() as i32 }
}
unsafe extern "system" fn changes_get(p: Ptr, i: i32) -> Ptr {
    unsafe {
        let c = &*(p as *const Changes);
        if i < 0 || i as usize >= c.used.get() { null_mut() } else { &c.all[i as usize] as *const Queue as Ptr }
    }
}
unsafe extern "system" fn changes_push(p: Ptr, id: *const u32, i: *mut i32) -> Ptr {
    unsafe {
        if id.is_null() {
            return null_mut();
        }
        let (k, q) = (*(p as *const Changes)).open(*id);
        if !i.is_null() {
            *i = k as i32;
        }
        q as *const Queue as Ptr
    }
}
