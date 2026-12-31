//! Языки интерфейса. Английский текст служит ключом, переводы лежат в `lang.txt` по столбцам.
//! Свой язык можно добавить файлом в папку `languages` рядом с проектами.
use std::collections::{BTreeSet, HashMap};
use std::fmt::Display;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub struct Lang {
    pub code: String,
    pub name: String,
    map: HashMap<&'static str, &'static str>,
}

static ALL: OnceLock<Vec<Lang>> = OnceLock::new();
static NOW: AtomicUsize = AtomicUsize::new(0);
/// Строки, для которых не нашлось перевода. Нужны только самопроверке.
static MISSED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

const TABLE: &str = include_str!("lang.txt");

fn rows() -> impl Iterator<Item = Vec<&'static str>> {
    TABLE.lines().map(str::trim_end).filter(|l| !l.is_empty() && !l.starts_with("//")).map(|l| l.split(" | ").collect())
}

fn folder() -> PathBuf {
    crate::io::home().join("languages")
}

pub fn all() -> &'static [Lang] {
    ALL.get_or_init(|| {
        let mut it = rows();
        // Первая строка таблицы: «код Название» для каждого столбца.
        let mut v: Vec<Lang> = it
            .next()
            .unwrap_or_default()
            .iter()
            .map(|h| {
                let (code, name) = h.split_once(' ').unwrap_or((h, h));
                Lang { code: code.into(), name: name.into(), map: HashMap::new() }
            })
            .collect();
        for r in it {
            for (l, text) in v.iter_mut().zip(&r).skip(1) {
                l.map.insert(r[0], text);
            }
        }
        for f in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
            let path = f.path();
            let (Some(name), Ok(text)) = (path.file_stem().map(|s| s.to_string_lossy().to_string()), std::fs::read_to_string(&path)) else { continue };
            // Файл читается один раз за запуск и живёт до его конца.
            let text: &'static str = Box::leak(text.into_boxed_str());
            let map: HashMap<_, _> = text
                .lines()
                .filter_map(|l| l.split_once("=="))
                .map(|(a, b)| (a.trim(), b.trim()))
                .filter(|(a, b)| !b.is_empty() && a.matches("{}").count() == b.matches("{}").count())
                .collect();
            if !map.is_empty() {
                v.push(Lang { code: name.clone(), name, map });
            }
        }
        v
    })
}

pub fn set(code: &str) {
    NOW.store(all().iter().position(|l| l.code == code).unwrap_or(0), Relaxed);
}

pub fn now() -> &'static Lang {
    &all()[NOW.load(Relaxed).min(all().len() - 1)]
}

/// Перевод строки. Если его нет, строка возвращается как есть.
pub fn tr(s: &str) -> &str {
    let i = NOW.load(Relaxed);
    if i == 0 {
        return s;
    }
    match all()[i].map.get(s) {
        Some(t) => t,
        None => {
            if s.bytes().any(|b| b.is_ascii_alphabetic()) {
                if let Ok(mut m) = MISSED.lock() {
                    m.insert(s.into());
                }
            }
            s
        }
    }
}

/// Перевод с подстановкой: каждая пара `{}` заменяется следующим значением.
pub fn fill(s: &str, args: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut args = args.iter();
    let mut parts = tr(s).split("{}");
    out.push_str(parts.next().unwrap_or_default());
    for p in parts {
        if let Some(a) = args.next() {
            out.push_str(&a.to_string());
        }
        out.push_str(p);
    }
    out
}

#[macro_export]
macro_rules! t {
    ($s:expr $(, $a:expr)+ $(,)?) => {
        $crate::lang::fill($s, &[$(&$a as &dyn std::fmt::Display),+])
    };
}

pub fn missed() -> Vec<String> {
    MISSED.lock().map(|m| m.iter().cloned().collect()).unwrap_or_default()
}

/// Кладёт рядом с проектами заготовку для нового языка и открывает папку.
pub fn template() -> Result<(), String> {
    let file = folder().join("My language.txt");
    if !file.exists() {
        let mut s = String::from("Write the translation after == and rename this file to the name of the language. Keep every {} in place.\r\n\r\n");
        for r in rows().skip(1) {
            s.push_str(r[0]);
            s.push_str(" == \r\n");
        }
        crate::io::write_safe(&file, s.as_bytes())?;
    }
    std::process::Command::new("explorer").arg(folder()).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Ошибки в таблице переводов: пустые ячейки, лишние столбцы, потерянные подстановки, повторы.
pub fn problems() -> Vec<String> {
    let n = all().iter().filter(|l| rows().next().is_some_and(|h| h.iter().any(|x| x.starts_with(&format!("{} ", l.code))))).count();
    let mut seen = BTreeSet::new();
    let mut bad = vec![];
    for r in rows().skip(1) {
        let holes = |s: &str| s.matches("{}").count();
        if r.len() != n || r.iter().any(|c| c.trim().is_empty() || holes(c) != holes(r[0])) {
            bad.push(format!("строка таблицы: {}", r[0]));
        }
        if !seen.insert(r[0]) {
            bad.push(format!("повтор: {}", r[0]));
        }
    }
    bad
}

/// Есть ли перевод строки на все встроенные языки.
pub fn known(s: &str) -> bool {
    all().iter().skip(1).filter(|l| l.code.len() == 2).all(|l| l.map.contains_key(s))
}
