//! Двоичный интерфейс VST3 под Windows: идентификаторы, структуры и таблицы функций.
//! Порядок функций и полей взят из открытого заголовка vst3_c_api (Steinberg, лицензия на основе MIT).
#![allow(dead_code)]
use std::ffi::{c_char, c_void};
use std::marker::PhantomData;
use std::ptr::null_mut;

pub type Ptr = *mut c_void;
pub type Uid = [u8; 16];
pub type Text = [u16; 128];

pub const OK: i32 = 0;
pub const NO: i32 = 1;
pub const NO_INTERFACE: i32 = 0x8000_4002_u32 as i32;
pub const NOT_IMPLEMENTED: i32 = 0x8000_4001_u32 as i32;
pub const BAD_ARGUMENT: i32 = 0x8007_0057_u32 as i32;

/// Под Windows первые две части номера лежат в памяти так же, как у COM.
const fn uid(a: u32, b: u32, c: u32, d: u32) -> Uid {
    let (a, b, c, d) = (a.to_le_bytes(), b.to_be_bytes(), c.to_be_bytes(), d.to_be_bytes());
    [a[0], a[1], a[2], a[3], b[1], b[0], b[3], b[2], c[0], c[1], c[2], c[3], d[0], d[1], d[2], d[3]]
}

pub const UNKNOWN: Uid = uid(0x00000000, 0x00000000, 0xC0000000, 0x00000046);
pub const SCALE: Uid = uid(0x65ED9690, 0x8AC44525, 0x8AADEF7A, 0x72EA703F);
pub const VIEW: Uid = uid(0x5BC32507, 0xD06049EA, 0xA6151B52, 0x2B755B29);
pub const FRAME: Uid = uid(0x367FAF01, 0xAFA94693, 0x8D4DA2A0, 0xED0882A3);
pub const STREAM: Uid = uid(0xC3BF6EA2, 0x30994752, 0x9B6BF990, 0x1EE33E9B);
pub const BASE: Uid = uid(0x22888DDB, 0x156E45AE, 0x8358B348, 0x08190625);
pub const FACTORY: Uid = uid(0x7A4D811C, 0x52114A1F, 0xAED9D2EE, 0x0B43BF9F);
pub const FACTORY2: Uid = uid(0x0007B650, 0xF24B4C0B, 0xA464EDB9, 0xF00B2ABB);
pub const FACTORY3: Uid = uid(0x4555A2AB, 0xC1234E57, 0x9B122910, 0x36878931);
pub const COMPONENT: Uid = uid(0xE831FF31, 0xF2D54301, 0x928EBBEE, 0x25697802);
pub const ATTRIBUTES: Uid = uid(0x1E5F0AEB, 0xCC7F4533, 0xA2544011, 0x38AD5EE4);
pub const HANDLER: Uid = uid(0x93A0BEA3, 0x0BD045DB, 0x8E890B0C, 0xC1E46AC6);
pub const HANDLER2: Uid = uid(0xF040B4B3, 0xA36045EC, 0xABCDC045, 0xB4D5A2CC);
pub const CONTROLLER: Uid = uid(0xDCD7BBE3, 0x7742448D, 0xA874AACC, 0x979C759E);
pub const EVENTS: Uid = uid(0x3A2C4214, 0x346349FE, 0xB2C4F397, 0xB9695A44);
pub const MESSAGE: Uid = uid(0x936F033B, 0xC6C047DB, 0xBB0882F8, 0x13C1E613);
pub const POINT: Uid = uid(0x70A4156F, 0x6E6E4026, 0x989148BF, 0xAA60D8D1);
pub const PROCESSOR: Uid = uid(0x42043F99, 0xB7DA453C, 0xA569E79D, 0x9AAEC33D);
pub const HOST: Uid = uid(0x58E595CC, 0xDB2D4969, 0x8B6AAF8C, 0x36A664E5);
pub const QUEUE: Uid = uid(0x01263A18, 0xED074F6F, 0x98C9D356, 0x4686F9BA);
pub const CHANGES: Uid = uid(0xA4779663, 0x0BB64A56, 0xB44384A8, 0x466FEB9D);

pub const AUDIO_CLASS: &[u8] = b"Audio Module Class";
pub const HWND_TYPE: &std::ffi::CStr = c"HWND";
pub const EDITOR: &std::ffi::CStr = c"editor";

// Виды шин и сторон.
pub const AUDIO: i32 = 0;
pub const EVENT: i32 = 1;
pub const INPUT: i32 = 0;
pub const OUTPUT: i32 = 1;
pub const STEREO: u64 = 3;
pub const MONO: u64 = 1 << 19;
pub const REALTIME: i32 = 0;
pub const OFFLINE: i32 = 2;

// Свойства ручек.
pub const CAN_AUTOMATE: i32 = 1;
pub const READ_ONLY: i32 = 1 << 1;
pub const HIDDEN: i32 = 1 << 4;
pub const PROGRAM: i32 = 1 << 15;
pub const BYPASS: i32 = 1 << 16;

// О чём плагин сообщает программе.
pub const RELOAD: i32 = 1;
pub const IO_CHANGED: i32 = 1 << 1;
pub const VALUES_CHANGED: i32 = 1 << 2;
pub const LATENCY_CHANGED: i32 = 1 << 3;
pub const TITLES_CHANGED: i32 = 1 << 4;

// Какие поля времени заполнены.
pub const PLAYING: u32 = 1 << 1;
pub const TIME_VALID: u32 = 1 << 9 | 1 << 10 | 1 << 11 | 1 << 13 | 1 << 17;

pub const NOTE_ON: u16 = 0;
pub const NOTE_OFF: u16 = 1;
pub const LIVE: u16 = 1;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClassInfo {
    pub cid: Uid,
    pub cardinality: i32,
    pub category: [u8; 32],
    pub name: [u8; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClassInfo2 {
    pub cid: Uid,
    pub cardinality: i32,
    pub category: [u8; 32],
    pub name: [u8; 64],
    pub flags: u32,
    pub sub: [u8; 128],
    pub vendor: [u8; 64],
    pub version: [u8; 64],
    pub sdk: [u8; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClassInfoW {
    pub cid: Uid,
    pub cardinality: i32,
    pub category: [u8; 32],
    pub name: [u16; 64],
    pub flags: u32,
    pub sub: [u8; 128],
    pub vendor: [u16; 64],
    pub version: [u16; 64],
    pub sdk: [u16; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FactoryInfo {
    pub vendor: [u8; 64],
    pub url: [u8; 256],
    pub email: [u8; 128],
    pub flags: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BusInfo {
    pub media: i32,
    pub direction: i32,
    pub channels: i32,
    pub name: Text,
    pub kind: i32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParamInfo {
    pub id: u32,
    pub title: Text,
    pub short: Text,
    pub units: Text,
    pub steps: i32,
    pub def: f64,
    pub unit: i32,
    pub flags: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Setup {
    pub mode: i32,
    pub sample_size: i32,
    pub most: i32,
    pub sr: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BusBuffers {
    pub channels: i32,
    pub silence: u64,
    pub data: *mut *mut f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Context {
    pub state: u32,
    pub sr: f64,
    pub samples: i64,
    pub system: i64,
    pub steady: i64,
    pub quarters: f64,
    pub bar: f64,
    pub cycle_a: f64,
    pub cycle_b: f64,
    pub tempo: f64,
    pub count: i32,
    pub unit: i32,
    pub chord: [u8; 2],
    pub chord_mask: i16,
    pub smpte: i32,
    pub frames: [u32; 2],
    pub to_clock: i32,
}

#[repr(C)]
pub struct ProcessData {
    pub mode: i32,
    pub sample_size: i32,
    pub frames: i32,
    pub n_in: i32,
    pub n_out: i32,
    pub ins: *mut BusBuffers,
    pub outs: *mut BusBuffers,
    pub changes: Ptr,
    pub out_changes: Ptr,
    pub events: Ptr,
    pub out_events: Ptr,
    pub context: *mut Context,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NoteOn {
    pub channel: i16,
    pub pitch: i16,
    pub tuning: f32,
    pub velocity: f32,
    pub length: i32,
    pub id: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NoteOff {
    pub channel: i16,
    pub pitch: i16,
    pub velocity: f32,
    pub id: i32,
    pub tuning: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union Body {
    pub on: NoteOn,
    pub off: NoteOff,
    /// Самое большое событие занимает 24 байта и выровнено по 8.
    pub room: [u64; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Event {
    pub bus: i32,
    pub at: i32,
    pub quarters: f64,
    pub flags: u16,
    pub kind: u16,
    pub body: Body,
}

macro_rules! tables {
    ($($name:ident { $($f:ident($($t:ty),*) -> $r:ty;)* })*) => {$(
        #[repr(C)]
        pub struct $name {
            pub base: UnknownV,
            $(pub $f: unsafe extern "system" fn(Ptr $(, $t)*) -> $r,)*
        }
    )*};
}

/// Первые три функции любой таблицы.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnknownV {
    pub query: unsafe extern "system" fn(Ptr, *const Uid, *mut Ptr) -> i32,
    pub add: unsafe extern "system" fn(Ptr) -> u32,
    pub release: unsafe extern "system" fn(Ptr) -> u32,
}

tables! {
    FactoryV {
        info(*mut FactoryInfo) -> i32;
        count() -> i32;
        class(i32, *mut ClassInfo) -> i32;
        create(*const Uid, *const Uid, *mut Ptr) -> i32;
        // Дальше функции второй и третьей версий. Без них их звать нельзя.
        class2(i32, *mut ClassInfo2) -> i32;
        class_w(i32, *mut ClassInfoW) -> i32;
        set_host(Ptr) -> i32;
    }
    ComponentV {
        initialize(Ptr) -> i32;
        terminate() -> i32;
        controller_id(*mut Uid) -> i32;
        io_mode(i32) -> i32;
        bus_count(i32, i32) -> i32;
        bus_info(i32, i32, i32, *mut BusInfo) -> i32;
        routing(Ptr, Ptr) -> i32;
        activate_bus(i32, i32, i32, u8) -> i32;
        set_active(u8) -> i32;
        set_state(Ptr) -> i32;
        get_state(Ptr) -> i32;
    }
    ProcessorV {
        set_arrangements(*mut u64, i32, *mut u64, i32) -> i32;
        arrangement(i32, i32, *mut u64) -> i32;
        can_sample_size(i32) -> i32;
        latency() -> u32;
        setup(*mut Setup) -> i32;
        set_processing(u8) -> i32;
        process(*mut ProcessData) -> i32;
        tail() -> u32;
    }
    ControllerV {
        initialize(Ptr) -> i32;
        terminate() -> i32;
        set_component_state(Ptr) -> i32;
        set_state(Ptr) -> i32;
        get_state(Ptr) -> i32;
        count() -> i32;
        info(i32, *mut ParamInfo) -> i32;
        text(u32, f64, *mut Text) -> i32;
        parse(u32, *mut u16, *mut f64) -> i32;
        to_plain(u32, f64) -> f64;
        from_plain(u32, f64) -> f64;
        get(u32) -> f64;
        set(u32, f64) -> i32;
        set_handler(Ptr) -> i32;
        create_view(*const c_char) -> Ptr;
    }
    ViewV {
        supports(*const c_char) -> i32;
        attached(Ptr, *const c_char) -> i32;
        removed() -> i32;
        wheel(f32) -> i32;
        key_down(u16, i16, i16) -> i32;
        key_up(u16, i16, i16) -> i32;
        size(*mut Rect) -> i32;
        on_size(*mut Rect) -> i32;
        focus(u8) -> i32;
        set_frame(Ptr) -> i32;
        can_resize() -> i32;
        check_size(*mut Rect) -> i32;
    }
    ScaleV {
        set_scale(f32) -> i32;
    }
    FrameV {
        resize(Ptr, *mut Rect) -> i32;
    }
    StreamV {
        read(Ptr, i32, *mut i32) -> i32;
        write(Ptr, i32, *mut i32) -> i32;
        seek(i64, i32, *mut i64) -> i32;
        tell(*mut i64) -> i32;
    }
    PointV {
        connect(Ptr) -> i32;
        disconnect(Ptr) -> i32;
        notify(Ptr) -> i32;
    }
    HostV {
        name(*mut Text) -> i32;
        create(*const Uid, *const Uid, *mut Ptr) -> i32;
    }
    HandlerV {
        begin(u32) -> i32;
        perform(u32, f64) -> i32;
        end(u32) -> i32;
        restart(i32) -> i32;
    }
    Handler2V {
        dirty(u8) -> i32;
        open_editor(*const c_char) -> i32;
        start_group() -> i32;
        finish_group() -> i32;
    }
    EventsV {
        count() -> i32;
        get(i32, *mut Event) -> i32;
        push(*mut Event) -> i32;
    }
    ChangesV {
        count() -> i32;
        get(i32) -> Ptr;
        push(*const u32, *mut i32) -> Ptr;
    }
    QueueV {
        id() -> u32;
        count() -> i32;
        point(i32, *mut i32, *mut f64) -> i32;
        push(i32, f64, *mut i32) -> i32;
    }
    MessageV {
        id() -> *const c_char;
        set_id(*const c_char) -> ();
        attributes() -> Ptr;
    }
    AttributesV {
        set_int(*const c_char, i64) -> i32;
        get_int(*const c_char, *mut i64) -> i32;
        set_float(*const c_char, f64) -> i32;
        get_float(*const c_char, *mut f64) -> i32;
        set_string(*const c_char, *const u16) -> i32;
        get_string(*const c_char, *mut u16, u32) -> i32;
        set_binary(*const c_char, Ptr, u32) -> i32;
        get_binary(*const c_char, *mut *const c_void, *mut u32) -> i32;
    }
}

/// Ссылка на объект плагина. Отпускает его сама.
pub struct Com<V> {
    p: Ptr,
    _v: PhantomData<*const V>,
}

impl<V> Com<V> {
    /// Забирает уже посчитанную ссылку.
    ///
    /// # Safety
    /// `p` пустой или указывает на объект с таблицей `V`.
    pub unsafe fn own(p: Ptr) -> Option<Self> {
        // Не `then_some`: он создал бы ссылку на пустоту и тут же попытался её отпустить.
        if p.is_null() { None } else { Some(Self { p, _v: PhantomData }) }
    }

    pub fn raw(&self) -> Ptr {
        self.p
    }

    pub fn v(&self) -> &V {
        unsafe { &**(self.p as *const *const V) }
    }

    fn base(&self) -> &UnknownV {
        unsafe { &**(self.p as *const *const UnknownV) }
    }

    /// Спрашивает у объекта другой набор функций.
    pub fn cast<W>(&self, id: &Uid) -> Option<Com<W>> {
        let mut out = null_mut();
        unsafe {
            let r = (self.base().query)(self.p, id, &mut out);
            if r == OK { Com::own(out) } else { None }
        }
    }
}

impl<V> Drop for Com<V> {
    fn drop(&mut self) {
        unsafe {
            (self.base().release)(self.p);
        }
    }
}

/// Строка из поля с нулём на конце.
pub fn narrow(b: &[u8]) -> String {
    String::from_utf8_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]).trim().into()
}

pub fn wide(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]).trim().into()
}

pub fn hex(u: &Uid) -> String {
    u.iter().map(|b| format!("{b:02X}")).collect()
}

pub fn unhex(s: &str) -> Option<Uid> {
    let mut u = [0u8; 16];
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    for (i, b) in u.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(u)
}
