//! Сборка: находит файлы, готовит их, раскладывает по клавиатуре и пишет банк.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::bank::*;
use crate::list::{From, LIST, Part};
use crate::prep::{self, Done, Shape};
use crate::read::{self, Pcm, Res, Sf};

/// Желаемая громкость одной ноты на слух.
const LOUD: f32 = 0.085;
/// Точность сжатия, дБ.
const SMR: f32 = 36.0;

struct Item {
    src: Src,
    /// Нота из имени, ещё без поправки на октаву.
    name: Option<f32>,
    /// Имени можно верить без проверки октавы.
    sure: bool,
    rank: i32,
    shape: Shape,
    short: bool,
    part: usize,
    lp: Option<Loop>,
}

/// Петля из самой библиотеки и то, как под ней затухает звук.
#[derive(Clone, Copy)]
struct Loop {
    a: usize,
    b: usize,
    hold: f32,
    fall: f32,
    floor: f32,
}

enum Src {
    File(PathBuf),
    /// Левый и правый канал лежат в разных файлах.
    Pair(PathBuf, PathBuf),
    Sf(usize),
    Made(&'static str),
}

fn walk(d: &Path, out: &mut Vec<PathBuf>) {
    let Ok(r) = std::fs::read_dir(d) else { return };
    let mut v: Vec<PathBuf> = r.flatten().map(|e| e.path()).collect();
    v.sort();
    for p in v {
        if p.is_dir() { walk(&p, out) } else { out.push(p) }
    }
}

#[derive(Default, Clone, Debug)]
struct Hit {
    note: Option<f32>,
    key: Option<f32>,
    index: Option<f32>,
    vel: String,
}

/// Разбирает имя по шаблону. Пробует все варианты длины, пока не подойдёт.
fn fit(pat: &str, s: &str, h: Hit) -> Option<Hit> {
    let Some(p) = pat.strip_prefix('{') else {
        return match pat.chars().next() {
            None => s.is_empty().then_some(h),
            Some(c) => s.strip_prefix(c).and_then(|r| fit(&pat[c.len_utf8()..], r, h)),
        };
    };
    let (name, rest) = p.split_once('}')?;
    let most = match name {
        "v1" | "r1" => 1,
        "n" => 4,
        _ => s.len(),
    };
    for n in 1..=most.min(s.len()) {
        if !s.is_char_boundary(n) {
            continue;
        }
        let (a, b) = s.split_at(n);
        let mut g = h.clone();
        let ok = match name {
            "n" => {
                g.note = note(a);
                g.note.is_some()
            }
            "k" => {
                g.key = a.parse().ok();
                g.key.is_some()
            }
            "i" => {
                g.index = a.parse().ok();
                g.index.is_some()
            }
            "v" | "v1" => {
                g.vel = a.to_lowercase();
                a.chars().all(|c| c.is_ascii_digit()) || a.chars().all(|c| c.is_ascii_alphabetic())
            }
            "r" | "r1" => a.chars().all(|c| c.is_ascii_alphanumeric()),
            _ => true,
        };
        if ok {
            if let Some(x) = fit(rest, b, g) {
                return Some(x);
            }
        }
    }
    None
}

fn note(s: &str) -> Option<f32> {
    let mut c = s.chars();
    let base = [9.0, 11.0, 0.0, 2.0, 4.0, 5.0, 7.0][(c.next()?.to_ascii_lowercase() as usize).checked_sub('a' as usize).filter(|i| *i < 7)?];
    let r = c.as_str();
    let (add, r) = if let Some(r) = r.strip_prefix('#') {
        (1.0, r)
    } else if let Some(r) = r.strip_prefix('b') {
        (-1.0, r)
    } else {
        (0.0, r)
    };
    (r.len() == 1 || r.len() == 2 && r.starts_with('-')).then_some(())?;
    Some(base + add + 12.0 * (r.parse::<f32>().ok()? + 1.0))
}

fn rank(v: &str) -> i32 {
    const W: [&str; 8] = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff"];
    v.parse().ok().or(W.iter().position(|w| *w == v).map(|i| i as i32)).unwrap_or(match v {
        "soft" => 1,
        "med" | "medium" | "m" => 3,
        "loud" => 5,
        _ => 0,
    })
}

fn collect(lib: &Path, part: &Part, idx: usize, sf: &Sf) -> Res<Vec<Item>> {
    let item = |src, name, sure, rank, lp| Item { src, name, sure, rank, shape: part.shape, short: part.short, part: idx, lp };
    let mut v = vec![];
    match part.from {
        From::Files(dir, pat) => {
            let mut all = vec![];
            walk(&lib.join(dir), &mut all);
            for f in all {
                let Some(h) = f.file_name().and_then(|n| n.to_str()).and_then(|n| fit(pat, n, Hit::default())) else { continue };
                let sure = h.key.is_some();
                v.push(item(Src::File(f), h.key.or(h.index).or(h.note), sure, rank(&h.vel), None));
            }
        }
        From::Sfz(p) => {
            let mut path = lib.join(p);
            if path.is_dir() {
                let mut all = vec![];
                walk(&path, &mut all);
                path = all.into_iter().find(|f| f.extension().is_some_and(|e| e == "sfz")).ok_or(format!("нет карты в {p}"))?;
            }
            for r in read::sfz(&path)? {
                // Шумы отпускания и связки между нотами играются отдельно, для обычных нот они не нужны.
                if r.ops.get("trigger").is_some_and(|t| t.starts_with("release") || t == "legato") {
                    continue;
                }
                let name = r.file.to_string_lossy().to_string();
                if name.ends_with("R.wav") {
                    continue;
                }
                let num = |k: &str| r.ops.get(k).and_then(|x| x.parse::<f32>().ok());
                let given = num("loop_start").zip(num("loop_end")).map(|(a, b)| (a as usize, b as usize + 1));
                let hold = num("ampeg_hold");
                let lp = given.or_else(|| hold.and_then(|_| read::wav_loop(&r.file))).map(|(a, b)| Loop {
                    a,
                    b,
                    hold: hold.unwrap_or(0.0),
                    fall: 90.0 / num("ampeg_decay").unwrap_or(20.0),
                    floor: 90.0,
                });
                let (src, lp) = match name.strip_suffix("L.wav") {
                    Some(b) => (Src::Pair(r.file, PathBuf::from(format!("{b}R.wav"))), None),
                    None => (Src::File(r.file), lp),
                };
                v.push(item(src, Some(r.root), true, r.vlo, lp));
            }
        }
        From::Sf3(n) => {
            let mut seen: Vec<(i32, usize)> = vec![];
            for z in sf.zones(0, n) {
                let k = (z.root.round() as i32, z.sample);
                if !seen.contains(&k) {
                    seen.push(k);
                    let lp = Loop { a: 0, b: 0, hold: z.hold, fall: z.fall, floor: z.floor };
                    v.push(item(Src::Sf(z.sample), Some(z.root), true, z.vlo, Some(lp)));
                }
            }
        }
        From::Kit(keys) => {
            for z in sf.zones(128, 0).iter().filter(|z| keys.contains(&z.lo)) {
                v.push(item(Src::Sf(z.sample), Some(z.root), true, 0, None));
            }
        }
        From::Made(n) => {
            let (_, lp) = crate::made::make(n).ok_or(format!("нет эффекта {n}"))?;
            v.push(item(Src::Made(n), Some(60.0), true, 0, lp.map(|(a, b)| Loop { a, b, hold: 0.0, fall: 0.0, floor: 0.0 })));
        }
    }
    if v.is_empty() {
        return Err(format!("часть {idx}: ничего не найдено"));
    }
    if part.raw {
        v.iter_mut().for_each(|i| (i.name, i.rank) = (Some(60.0), 0));
    }
    Ok(v)
}

fn load(s: &Src, sf: &Sf) -> Res<Pcm> {
    match s {
        Src::File(p) => read::audio(p),
        Src::Pair(a, b) => {
            let (mut x, y) = (read::audio(a)?, read::audio(b)?);
            let n = x.len().min(y.len());
            x.ch.truncate(1);
            x.ch.push(y.ch[0].clone());
            x.ch.iter_mut().for_each(|c| c.truncate(n));
            Ok(x)
        }
        Src::Sf(i) => sf.sample(*i).map(|x| x.0),
        Src::Made(n) => crate::made::make(n).map(|x| x.0).ok_or("нет эффекта".into()),
    }
}

/// Разворачивает начало записи задом наперёд: звук нарастает и обрывается ударом.
fn reverse(p: &mut Pcm, secs: f32) {
    let pk = p.ch.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
    let first = p.ch.iter().filter_map(|c| c.iter().position(|v| v.abs() > pk * 0.02)).min().unwrap_or(0);
    let end = (first + (secs * p.sr) as usize).min(p.len());
    let ease = (p.sr * 0.6) as usize;
    for c in &mut p.ch {
        c.truncate(end);
        c.drain(..first);
        c.reverse();
        for (i, v) in c.iter_mut().take(ease).enumerate() {
            let x = i as f32 / ease as f32;
            *v *= x * x * (3.0 - 2.0 * x);
        }
    }
}

/// Выполняет работу на нескольких ядрах, оставляя пару свободными.
fn spread<T: Sync, R: Send>(v: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<R>>> = Mutex::new((0..v.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while let Some((i, x)) = Some(next.fetch_add(1, Relaxed)).and_then(|i| v.get(i).map(|x| (i, x))) {
                    let r = f(x);
                    if let Ok(mut o) = out.lock() {
                        o[i] = Some(r);
                    }
                }
            });
        }
    });
    out.into_inner().map(|v| v.into_iter().flatten().collect()).unwrap_or_default()
}

struct Ready {
    root: f32,
    rank: i32,
    short: bool,
    done: Done,
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

pub fn build(lib: &Path, cache: &Path, only: &[String]) -> Res<()> {
    std::fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    let sf = Sf::open(&lib.join("other/MuseScore_General.sf3"))?;
    for (id, parts) in LIST {
        if !only.is_empty() && !only.iter().any(|o| o == id || (o.ends_with('.') && id.starts_with(o.as_str()))) {
            continue;
        }
        let t = std::time::Instant::now();
        match one(lib, id, parts, &sf) {
            Ok((data, zones, clips, note)) => {
                let head = serde_json::to_vec(&(Entry { id: id.to_string(), zones }, clips)).map_err(|e| e.to_string())?;
                let mut o = (head.len() as u32).to_le_bytes().to_vec();
                o.extend(head);
                o.extend(&data);
                std::fs::write(cache.join(format!("{id}.set")), o).map_err(|e| e.to_string())?;
                println!("{id}: {note}, {:.2} МБ, {:.1} с", data.len() as f32 / 1e6, t.elapsed().as_secs_f32());
            }
            Err(e) => println!("{id}: ОШИБКА {e}"),
        }
    }
    Ok(())
}

type Built = (Vec<u8>, Vec<Zone>, Vec<Clip>, String);

fn one(lib: &Path, id: &str, parts: &[Part], sf: &Sf) -> Res<Built> {
    let drum = id.contains('.');
    let mut ready: Vec<Ready> = vec![];
    let mut report = String::new();
    let (mut cents, mut fits) = (vec![], vec![]);
    for (pi, part) in parts.iter().enumerate() {
        let items = collect(lib, part, pi, sf)?;
        // Слои нужны до подготовки: лишние повторы нет смысла даже открывать.
        let mut by: BTreeMap<(i32, i32), Vec<Item>> = BTreeMap::new();
        for i in items {
            by.entry((i.name.map_or(0, |n| n.round() as i32), i.rank)).or_default().push(i);
        }
        let mut items: Vec<Item> = by
            .into_values()
            .flat_map(|mut v| {
                if part.bins == 0 {
                    v.truncate(part.rr);
                }
                v
            })
            .collect();
        if part.every > 1 {
            let mut names: Vec<i32> = items.iter().filter_map(|i| i.name).map(|n| n.round() as i32).collect();
            names.sort_unstable();
            names.dedup();
            let keep: Vec<i32> = names.iter().copied().step_by(part.every).chain(names.last().copied()).collect();
            items.retain(|i| i.name.is_some_and(|n| keep.contains(&(n.round() as i32))));
        }
        let opened = spread(&items, |i| -> Res<(Pcm, Option<f32>, Option<(usize, usize)>)> {
            let mut p = load(&i.src, sf)?;
            let mut lp = i.lp;
            if let (Src::Sf(n), Some(l)) = (&i.src, &mut lp) {
                (_, l.a, l.b) = sf.sample(*n)?;
            }
            if let (Shape::Ring(max), Some(l)) = (i.shape, lp) {
                prep::unroll(&mut p, (l.a, l.b), l.hold, l.fall, l.floor, max + 0.4);
            }
            if p.len() < 400 {
                return Err("слишком короткий файл".into());
            }
            if let Some(secs) = part.back {
                reverse(&mut p, secs);
            }
            let off = prep::clean(&mut p, i.shape, if drum { 22.0 } else { 26.0 });
            let ring = lp.filter(|l| i.shape == Shape::Hold && l.a >= off && l.a + 64 < l.b && l.b - off <= p.len()).map(|l| (l.a - off, l.b - off));
            // Чужую петлю пересчёт частоты сдвинул бы на доли отсчёта, поэтому такой файл не трогаем.
            if ring.is_none() {
                prep::resample(&mut p, 44100.0);
            }
            let g = if drum { None } else if part.free && matches!(part.from, From::Files(_, n) if n.contains("{i}")) { prep::strongest(&p, 70.0, 230.0) } else { prep::guess(&p, i.shape) };
            Ok((p, g, ring))
        });
        let mut got = vec![];
        let mut rings = vec![];
        for (i, o) in items.into_iter().zip(opened) {
            match o {
                Ok((p, g, r)) => {
                    rings.push(r);
                    got.push((i, (p, g)));
                }
                Err(e) => report += &format!("[пропуск: {e}] "),
            }
        }
        if got.iter().any(|x| x.0.sure) && !drum {
            let d: Vec<f32> = got.iter().filter_map(|(i, (_, g))| Some((*g)? - i.name?)).collect();
            report += &format!("сверка {}/{}: {:+.0} ", d.iter().filter(|x| x.abs() < 0.8).count(), d.len(), median(d.clone()));
        }
        let mut got: Vec<(Item, (Pcm, Option<f32>))> = got.into_iter().zip(rings).map(|((i, x), r)| (Item { lp: r.map(|(a, b)| Loop { a, b, hold: 0.0, fall: 0.0, floor: 0.0 }), ..i }, x)).collect();
        // Библиотеки по-разному нумеруют октавы: сверяем имена с тем, что слышно.
        let mut shift = 0.0;
        if !drum && !part.free && !got.iter().all(|(i, _)| i.sure) {
            let index = matches!(part.from, From::Files(_, p) if p.contains("{i}"));
            let d: Vec<f32> = got.iter().filter_map(|(i, (_, g))| Some((*g)? - i.name?)).collect();
            shift = if index { median(d.iter().map(|x| x.round()).collect()) } else { median(d.iter().map(|x| (x / 12.0).round() * 12.0).collect()) };
            shift = part.shift.unwrap_or(shift);
            let agree = d.iter().filter(|x| (**x - shift).abs() < 0.7).count();
            report += &format!("сдвиг {shift:+.0} ({agree}/{}) ", got.len());
        }
        if part.free {
            // Удары по одному и тому же инструменту должны сойтись на одной ноте.
            let of: Vec<(Option<f32>, Option<f32>)> = got.iter().map(|(i, (_, g))| (i.name, *g)).collect();
            for (i, (_, g)) in &mut got {
                *g = Some(median(of.iter().filter(|x| x.0 == i.name).filter_map(|x| x.1).collect()));
                report += &format!("{:.0}={:.1} ", i.name.unwrap_or(0.0), g.unwrap_or(0.0));
            }
        }
        got.retain(|(i, (_, g))| {
            let r = if part.free { g.unwrap_or(0.0) } else { i.name.unwrap_or(60.0) + shift };
            drum || r >= part.keys.0 && r <= part.keys.1
        });
        let done = spread(&got, |(i, (p, g))| {
            let mut p = p.clone();
            if let Some(kick) = part.pop {
                prep::punch(&mut p, kick);
            }
            let name = if part.free { *g } else { i.name.map(|n| n + shift) }.unwrap_or(60.0);
            // Строй банка SF3 уже записан в нём самом, у барабанов и литавр он приблизительный.
            let known = drum || part.free || part.back.is_some() || matches!(i.src, Src::Sf(_)) || matches!(i.shape, Shape::Ring(_)) && !(34.0..=94.0).contains(&name);
            let off = if known { 0.0 } else { prep::tune(&p, name, i.shape).filter(|o| o.abs() < if id == "kalimba" { 0.95 } else { 0.5 }).unwrap_or(0.0) };
            // Два способа измерения должны сойтись. Иначе запись считаем настроенной верно.
            let heard = g.map(|g| g - name).filter(|d| d.abs() < 0.8);
            if std::env::var_os("TUNES").is_some() {
                eprintln!("{id} {name} {}: точно {off:+.2}, на слух {:?}", i.rank, g.map(|g| g - name));
            }
            let off = match heard {
                // Ниже до большой октавы обертоны обманчивы, период волны надёжнее.
                Some(d) if name < 34.0 && d.abs() < 0.5 && (d - off).abs() > 0.22 => d,
                // Язычок шкатулки звучит почти чистым тоном: самый громкий тон и есть нота. Две записи подписаны не своей октавой.
                _ if id == "musicbox" => prep::strongest(&p, 200.0, 4000.0).map(|x| x - name).filter(|d| (d.abs() - 12.0).abs() < 0.3).unwrap_or(0.0),
                _ if off.abs() > 0.15 && heard.is_none_or(|d| (d - off).abs() > 0.22) => 0.0,
                _ => off,
            };
            // Нарастающий звук кончается ударом, долгое затухание его бы смазало.
            let tail = if part.back.is_some() || matches!(i.src, Src::Made(_)) { 0.012 } else { 0.08 };
            (name, off, prep::finish(p, i.shape, i.lp.map(|l| (l.a, l.b)), tail))
        });
        // Разные слои одной ноты сыграны на одной струне: строй у них общий.
        let offs: Vec<(f32, f32)> = done.iter().map(|d| (d.0, d.1)).collect();
        let common = |n: f32| median(offs.iter().filter(|o| o.0 == n).map(|o| o.1).collect());
        let mut list: Vec<Ready> = vec![];
        for ((i, _), (name, off, done)) in got.into_iter().zip(done) {
            let off = if matches!(i.shape, Shape::Ring(_)) { common(name) } else { off };
            let root = name + off;
            cents.push(off.abs() * 100.0);
            if i.shape == Shape::Hold {
                fits.push(done.fit);
            }
            debug_assert_eq!(i.part, pi);
            list.push(Ready { root, rank: i.rank, short: i.short, done });
        }
        if part.bins > 0 {
            list.sort_by(|a, b| a.done.loud.total_cmp(&b.done.loud));
            let n = list.len();
            for (k, r) in list.iter_mut().enumerate() {
                r.rank = (k * part.bins / n) as i32;
            }
            let mut out = vec![];
            for b in 0..part.bins as i32 {
                let mut g: Vec<Ready> = vec![];
                let all: Vec<Ready> = list.extract_if(.., |r| r.rank == b).collect();
                let step = (all.len() as f32 / part.rr as f32).max(1.0);
                for (k, r) in all.into_iter().enumerate() {
                    if g.len() < part.rr && k as f32 >= g.len() as f32 * step {
                        g.push(r);
                    }
                }
                out.extend(g);
            }
            list = out;
        }
        ready.extend(list);
    }
    // Громкость: каждая нота подтягивается к ровной линии, лёгкий наклон инструмента сохраняется.
    let mut gain = vec![0.0f32; ready.len()];
    for short in [false, true] {
        let idx: Vec<usize> = (0..ready.len()).filter(|i| ready[*i].short == short).collect();
        if idx.is_empty() {
            continue;
        }
        let db: Vec<f32> = idx.iter().map(|i| 20.0 * ready[*i].done.loud.max(1e-6).log10()).collect();
        let key: Vec<f32> = idx.iter().map(|i| ready[*i].root).collect();
        let n = idx.len() as f32;
        let mk = key.iter().sum::<f32>() / n;
        let md = db.iter().sum::<f32>() / n;
        let (mut a, mut b) = (0.0, 1e-3);
        for (k, d) in key.iter().zip(&db) {
            a += (k - mk) * (d - md);
            b += (k - mk) * (k - mk);
        }
        let tilt = (a / b * 0.4).clamp(-0.12, 0.12);
        for (i, d) in idx.iter().zip(&db) {
            let want = 20.0 * LOUD.log10() + tilt * (ready[*i].root - mk);
            // Очень резкие ноты не поднимаем до перегруза.
            let pk = ready[*i].done.pcm.ch.iter().flatten().fold(1e-9f32, |m, v| m.max(v.abs()));
            gain[*i] = 10f32.powf((want - d) / 20.0).min(1.0 / pk);
            if let Some(top) = parts[0].peak {
                gain[*i] = top / pk;
            }
        }
    }
    // Раскладка: для каждой высоты свои слои по силе, внутри слоя повторы.
    let mut zones = vec![];
    for short in [false, true] {
        let mut roots: Vec<i32> = ready.iter().filter(|r| r.short == short).map(|r| r.root.round() as i32).collect();
        roots.sort_unstable();
        roots.dedup();
        for (k, r) in roots.iter().enumerate() {
            let lo = if k == 0 { r - 7 } else { (roots[k - 1] + r).div_euclid(2) + 1 };
            let hi = if k + 1 == roots.len() { r + 6 } else { (r + roots[k + 1]).div_euclid(2) };
            let (lo, hi) = if drum { (0, 127) } else { (lo.clamp(0, 127), hi.clamp(0, 127)) };
            let here: Vec<usize> = (0..ready.len()).filter(|i| ready[*i].short == short && ready[*i].root.round() as i32 == *r).collect();
            let mut ranks: Vec<i32> = here.iter().map(|i| ready[*i].rank).collect();
            ranks.sort_unstable();
            ranks.dedup();
            let edge = |i: usize| (127.0 * (i as f32 / ranks.len() as f32).powf(0.8)).round() as u8;
            for (q, rk) in ranks.iter().enumerate() {
                for (rr, i) in here.iter().filter(|i| ready[**i].rank == *rk).enumerate() {
                    let d = &ready[*i].done;
                    zones.push(Zone {
                        clip: *i as u32,
                        root: ready[*i].root,
                        lo: lo as u8,
                        hi: hi as u8,
                        vlo: if q == 0 { 0 } else { edge(q) + 1 },
                        vhi: edge(q + 1),
                        rr: rr as u8,
                        short,
                        gain: gain[*i],
                        a: d.a as u32,
                        b: d.b as u32,
                    });
                }
            }
        }
    }
    let layers = zones.iter().map(|z| (z.vlo, z.short)).collect::<std::collections::BTreeSet<_>>().len();
    let (lo, hi) = (ready.iter().map(|r| r.root).fold(200.0, f32::min), ready.iter().map(|r| r.root).fold(0.0, f32::max));
    let packed = spread(&ready, |r| {
        let pk = r.done.pcm.ch.iter().flatten().fold(1e-9f32, |m, v| m.max(v.abs()));
        let ch: Vec<Vec<f32>> = r.done.pcm.ch.iter().map(|c| c.iter().map(|v| v * 0.89 / pk).collect()).collect();
        (crate::enc::encode(&ch, r.done.pcm.sr, SMR), pk / 0.89)
    });
    for z in &mut zones {
        z.gain *= packed[z.clip as usize].1;
    }
    let (mut data, mut clips) = (vec![], vec![]);
    let mut secs = 0.0;
    for (r, (d, _)) in ready.iter().zip(&packed) {
        let p = &r.done.pcm;
        secs += p.len() as f32 / p.sr;
        clips.push(Clip { at: data.len() as u64, len: d.len() as u32, frames: p.len() as u32, ch: p.ch.len() as u8, sr: p.sr as u32 });
        data.extend_from_slice(d);
    }
    let peak = zones.iter().map(|z| z.gain * 0.89).fold(0.0, f32::max);
    report += &format!("{} записей, ноты {lo:.0}-{hi:.0}, слоёв {layers}, {secs:.0} с, поправка строя до {:.0} (обычно {:.0}) центов, пик {peak:.2}", clips.len(), cents.iter().cloned().fold(0.0, f32::max), median(cents.clone()));
    if !fits.is_empty() {
        let bad = fits.iter().filter(|f| **f < 0.7).count();
        report += &format!(", петли {:.2} (худшая {:.2}, слабых {bad})", median(fits.clone()), fits.iter().cloned().fold(1.0, f32::min));
    }
    Ok((data, zones, clips, report))
}

/// Склеивает готовые наборы в один файл: звук, оглавление, метка.
pub fn pack(cache: &Path, out: &Path) -> Res<()> {
    let mut ix = Index::default();
    let mut body: Vec<u8> = vec![];
    // Секции составлены из записей отдельных инструментов: одинаковое храним один раз.
    let mut known: std::collections::HashMap<Vec<u8>, u32> = Default::default();
    for (id, _) in LIST {
        let d = std::fs::read(cache.join(format!("{id}.set"))).map_err(|e| format!("{id}: {e}"))?;
        let n = u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize;
        let (mut e, clips): (Entry, Vec<Clip>) = serde_json::from_slice(&d[4..4 + n]).map_err(|e| e.to_string())?;
        let data = &d[4 + n..];
        let to: Vec<u32> = clips
            .into_iter()
            .map(|mut c| {
                let b = &data[c.at as usize..c.at as usize + c.len as usize];
                *known.entry(b.to_vec()).or_insert_with(|| {
                    c.at = body.len() as u64;
                    body.extend_from_slice(b);
                    ix.clips.push(c);
                    ix.clips.len() as u32 - 1
                })
            })
            .collect();
        for z in &mut e.zones {
            z.clip = to[z.clip as usize];
        }
        ix.sets.push(e);
    }
    let head = serde_json::to_vec(&ix).map_err(|e| e.to_string())?;
    let total = body.len() as u64;
    body.extend_from_slice(&head);
    body.extend_from_slice(&total.to_le_bytes());
    body.extend_from_slice(&(head.len() as u64).to_le_bytes());
    body.extend_from_slice(MAGIC);
    println!("{} инструментов, {} записей, {:.1} МБ", ix.sets.len(), ix.clips.len(), body.len() as f32 / 1e6);
    std::fs::write(out, body).map_err(|e| e.to_string())
}
