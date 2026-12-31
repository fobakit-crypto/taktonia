//! Библиотека живых инструментов: находит банк внутри программы и открывает записи по мере надобности.
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::bank::{Index, MAGIC, Zone};
use crate::model::Project;

/// Распакованная запись: отсчёты каналов чередуются.
pub struct Wave {
    pub d: Vec<i16>,
    pub ch: usize,
    pub sr: f32,
    pub frames: usize,
}

/// Инструмент, готовый к игре.
pub struct Patch {
    pub zones: Vec<Zone>,
    pub waves: Vec<Wave>,
    /// Самая низкая и самая высокая записанная нота.
    pub lo: f32,
    pub hi: f32,
    /// Есть ли отдельные записи для коротких нот.
    pub shorts: bool,
    /// Сэмпл звучит до конца, даже если клавишу сразу отпустили.
    pub once: bool,
}

impl Patch {
    pub fn bytes(&self) -> usize {
        self.waves.iter().map(|w| w.d.len() * 2).sum()
    }
}

enum Slot {
    Loading,
    Ready(Arc<Patch>, u32),
    Broken,
}

struct Lib {
    file: PathBuf,
    base: u64,
    index: Index,
    slots: Mutex<HashMap<String, Slot>>,
    ready: Condvar,
    queue: Mutex<Sender<String>>,
}

static LIB: OnceLock<Option<Lib>> = OnceLock::new();
/// Растёт, когда загрузился новый инструмент: интерфейс отправляет его в движок.
static LOADED: AtomicU32 = AtomicU32::new(0);
static CLOCK: AtomicU32 = AtomicU32::new(0);
type Wake = Box<dyn Fn() + Send + Sync>;
static WAKE: OnceLock<Wake> = OnceLock::new();

/// Сколько памяти держать под инструменты, которых уже нет в проекте.
const SPARE: usize = 500_000_000;

fn read_index(p: &Path) -> Option<(u64, Index)> {
    let mut f = File::open(p).ok()?;
    let size = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(size.checked_sub(24)?)).ok()?;
    let mut t = [0u8; 24];
    f.read_exact(&mut t).ok()?;
    if &t[16..] != MAGIC {
        return None;
    }
    let num = |i: usize| t[i..i + 8].iter().rev().fold(0u64, |a, b| a << 8 | *b as u64);
    let (body, head) = (num(0), num(8));
    let at = size.checked_sub(24)?.checked_sub(head)?;
    let base = at.checked_sub(body)?;
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut d = vec![0u8; usize::try_from(head).ok()?];
    f.read_exact(&mut d).ok()?;
    let ix: Index = serde_json::from_slice(&d).ok()?;
    // Оглавление не должно указывать за пределы файла.
    let ok = ix.clips.iter().all(|c| c.at + c.len as u64 <= body && (1..=2).contains(&c.ch) && c.frames < 100_000_000)
        && ix.sets.iter().flat_map(|s| &s.zones).all(|z| {
            ix.clips.get(z.clip as usize).is_some_and(|c| z.b <= c.frames && (z.b == 0 || z.a + 64 < z.b)) && z.gain.is_finite() && z.root.is_finite()
        });
    ok.then_some((base, ix))
}

fn lib() -> Option<&'static Lib> {
    LIB.get_or_init(|| {
        let env = std::env::var_os("TAKTONIA_BANK").map(PathBuf::from);
        let exe = std::env::current_exe().ok();
        let near = exe.as_ref().map(|e| e.with_file_name("taktonia.bank"));
        let (file, (base, index)) = [env, exe, near].into_iter().flatten().find_map(|p| read_index(&p).map(|x| (p, x)))?;
        let (tx, rx) = channel::<String>();
        std::thread::spawn(move || {
            while let Ok(id) = rx.recv() {
                let Some(l) = LIB.get().and_then(|l| l.as_ref()) else { continue };
                let p = l.load(&id);
                if let Ok(mut s) = l.slots.lock() {
                    s.insert(id, p.map_or(Slot::Broken, |p| Slot::Ready(Arc::new(p), CLOCK.fetch_add(1, Relaxed))));
                    tidy(&mut s);
                }
                LOADED.fetch_add(1, Relaxed);
                l.ready.notify_all();
                if let Some(w) = WAKE.get() {
                    w();
                }
            }
        });
        Some(Lib { file, base, index, slots: Mutex::new(HashMap::new()), ready: Condvar::new(), queue: Mutex::new(tx) })
    })
    .as_ref()
}

/// Забывает давно не нужные инструменты, если их набралось слишком много.
fn tidy(s: &mut HashMap<String, Slot>) {
    loop {
        let free: Vec<(&String, usize, u32)> = s
            .iter()
            .filter_map(|(k, v)| match v {
                Slot::Ready(p, t) if Arc::strong_count(p) == 1 => Some((k, p.bytes(), *t)),
                _ => None,
            })
            .collect();
        if free.len() < 2 || free.iter().map(|x| x.1).sum::<usize>() < SPARE {
            return;
        }
        let Some(old) = free.iter().min_by_key(|x| x.2).map(|x| x.0.clone()) else { return };
        s.remove(&old);
    }
}

impl Lib {
    fn load(&self, id: &str) -> Option<Patch> {
        let set = self.index.sets.iter().find(|s| s.id == id)?;
        let mut need: Vec<u32> = set.zones.iter().map(|z| z.clip).collect();
        need.sort_unstable();
        need.dedup();
        let mut f = File::open(&self.file).ok()?;
        let mut packed = vec![];
        for c in &need {
            let c = &self.index.clips[*c as usize];
            let mut d = vec![0u8; c.len as usize];
            f.seek(SeekFrom::Start(self.base + c.at)).ok()?;
            f.read_exact(&mut d).ok()?;
            packed.push((d, c));
        }
        let next = AtomicUsize::new(0);
        let out: Mutex<Vec<Option<Wave>>> = Mutex::new(packed.iter().map(|_| None).collect());
        // Два ядра оставляем звуку и окну.
        let n = std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(2).clamp(1, 6);
        std::thread::scope(|s| {
            for _ in 0..n.min(packed.len()) {
                s.spawn(|| {
                    while let Some((i, (d, c))) = Some(next.fetch_add(1, Relaxed)).and_then(|i| packed.get(i).map(|x| (i, x))) {
                        let d = crate::codec::decode(d, c.frames as usize, c.ch as usize);
                        let w = Wave { frames: d.len() / c.ch as usize, d, ch: c.ch as usize, sr: c.sr as f32 };
                        if let Ok(mut o) = out.lock() {
                            o[i] = Some(w);
                        }
                    }
                });
            }
        });
        let waves: Vec<Wave> = out.into_inner().ok()?.into_iter().collect::<Option<_>>()?;
        let mut zones = set.zones.clone();
        for z in &mut zones {
            z.clip = need.binary_search(&z.clip).ok()? as u32;
        }
        let long = || zones.iter().filter(|z| !z.short).map(|z| z.root);
        // Эффект без высоты тянется на всю клавиатуру, а не повторяется через октаву.
        let fx = id.starts_with("fx.");
        let (lo, hi) = if fx { (30.0, 90.0) } else { (long().fold(127.0, f32::min), long().fold(0.0, f32::max)) };
        let once = crate::catalog::is_sample(id) && zones.iter().all(|z| z.b == 0);
        Some(Patch { lo, hi, shorts: zones.iter().any(|z| z.short), once, waves, zones })
    }

    fn ask(&self, id: &str, s: &mut HashMap<String, Slot>) -> bool {
        if !self.index.sets.iter().any(|x| x.id == id) {
            return false;
        }
        s.insert(id.into(), Slot::Loading);
        self.queue.lock().is_ok_and(|q| q.send(id.into()).is_ok())
    }
}

/// Кого разбудить, когда инструмент загрузится.
pub fn on_ready(f: Wake) {
    let _ = WAKE.set(f);
}

/// Есть ли в программе живые инструменты.
pub fn found() -> bool {
    lib().is_some()
}

pub fn has(id: &str) -> bool {
    lib().is_some_and(|l| l.index.sets.iter().any(|s| s.id == id))
}

pub fn version() -> u32 {
    LOADED.load(Relaxed)
}

/// Инструмент, если он уже загружен. Если нет, ставит его в очередь и сразу возвращается.
pub fn get(id: &str) -> Option<Arc<Patch>> {
    let l = lib()?;
    let mut s = l.slots.lock().ok()?;
    match s.get_mut(id) {
        Some(Slot::Ready(p, t)) => {
            *t = CLOCK.fetch_add(1, Relaxed);
            Some(p.clone())
        }
        Some(_) => None,
        None => {
            l.ask(id, &mut s);
            None
        }
    }
}

pub fn loading(id: &str) -> bool {
    lib().and_then(|l| l.slots.lock().ok()).is_some_and(|s| matches!(s.get(id), Some(Slot::Loading)))
}

/// То же, но дожидается загрузки. Для экспорта и проверок.
pub fn wait(id: &str) -> Option<Arc<Patch>> {
    let l = lib()?;
    let mut s = l.slots.lock().ok()?;
    if !s.contains_key(id) && !l.ask(id, &mut s) {
        return None;
    }
    loop {
        match s.get(id)? {
            Slot::Ready(p, _) => return Some(p.clone()),
            Slot::Broken => return None,
            Slot::Loading => s = l.ready.wait(s).ok()?,
        }
    }
}

pub type Patches = Arc<Vec<Option<Arc<Patch>>>>;

/// Инструменты для всех дорожек проекта. `block` ждёт загрузки, иначе берётся то, что уже есть.
pub fn patches(p: &Project, block: bool) -> Patches {
    let one = |id: String| if block { wait(&id) } else { get(&id) };
    Arc::new(p.tracks.iter().map(|t| t.inst.patch().and_then(one)).collect())
}

/// Все инструменты банка: имя, число записей, размер в файле.
pub fn sets() -> Vec<(String, usize, u64)> {
    lib().map_or(vec![], |l| {
        l.index.sets.iter().map(|s| {
            let mut c: Vec<u32> = s.zones.iter().map(|z| z.clip).collect();
            c.sort_unstable();
            c.dedup();
            (s.id.clone(), c.len(), c.iter().map(|c| l.index.clips[*c as usize].len as u64).sum())
        }).collect()
    })
}
